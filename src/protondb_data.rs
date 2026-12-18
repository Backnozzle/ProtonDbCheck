use anyhow::{anyhow, bail, Context, Result};
use flate2::read::GzDecoder;
use reqwest::Client;
use serde::de::{DeserializeSeed, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tar::Archive;

const GITHUB_CONTENTS_URL: &str =
    "https://api.github.com/repos/bdefore/protondb-data/contents/reports";
const REPORT_DATA_FILE: &str = "reports_piiremoved.json";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_CACHED_REPORTS: usize = 50;

#[derive(Debug, Deserialize)]
struct ArchiveFile {
    name: String,
    download_url: Option<String>,
    size: u64,
}

#[derive(Debug, Deserialize, Serialize)]
struct CacheMetadata {
    archive_name: String,
    checked_at: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct UserReport {
    pub title: String,
    pub timestamp: i64,
    pub responses: Value,
    pub system_info: Value,
}

#[derive(Debug, Deserialize, Serialize)]
struct CachedReports {
    archive_name: String,
    reports: Vec<UserReport>,
}

pub async fn reports_for_game(
    client: &Client,
    app_id: u64,
    limit: usize,
) -> Result<(Vec<UserReport>, String)> {
    let cache_dir = cache_directory()?;
    fs::create_dir_all(&cache_dir).context("No se pudo crear el directorio de caché")?;
    let (archive_path, archive_name) = ensure_archive(client, &cache_dir).await?;
    let reports_cache = cache_dir.join(format!("game-{app_id}-{archive_name}.json"));

    let reports = if reports_cache.exists() {
        let cached: CachedReports = serde_json::from_slice(
            &fs::read(&reports_cache).context("No se pudo leer la caché de reportes")?,
        )
        .context("La caché de reportes está dañada")?;
        if cached.archive_name == archive_name {
            cached.reports
        } else {
            scan_archive(&archive_path, app_id)?
        }
    } else {
        println!("Buscando reportes de este juego en el export local; la primera consulta puede tardar unos segundos...");
        let reports = scan_archive(&archive_path, app_id)?;
        let cached = CachedReports {
            archive_name: archive_name.clone(),
            reports: reports.clone(),
        };
        let bytes = serde_json::to_vec(&cached)?;
        fs::write(&reports_cache, bytes).context("No se pudo guardar la caché de reportes")?;
        reports
    };

    Ok((reports.into_iter().take(limit).collect(), archive_name))
}

async fn ensure_archive(client: &Client, cache_dir: &Path) -> Result<(PathBuf, String)> {
    let metadata_path = cache_dir.join("source.json");
    let previous = read_cache_metadata(&metadata_path);
    let now = unix_now();
    if let Some(metadata) = previous.as_ref() {
        let archive_path = cache_dir.join(&metadata.archive_name);
        if archive_path.exists()
            && now.saturating_sub(metadata.checked_at) < CHECK_INTERVAL.as_secs() as i64
        {
            return Ok((archive_path, metadata.archive_name.clone()));
        }
    }

    let latest = match latest_archive(client).await {
        Ok(archive) => archive,
        Err(error) => {
            if let Some(metadata) = previous {
                let archive_path = cache_dir.join(&metadata.archive_name);
                if archive_path.exists() {
                    eprintln!("Aviso: no se pudo comprobar si hay datos nuevos ({error:#}); usaré el export en caché.");
                    return Ok((archive_path, metadata.archive_name));
                }
            }
            return Err(error).context("No hay un export ProtonDB en la caché local");
        }
    };
    let archive_path = cache_dir.join(&latest.name);

    if !archive_path.exists() {
        println!(
            "Descargando el export ProtonDB {} ({:.1} MB)...",
            latest.name,
            latest.size as f64 / 1_000_000.0
        );
        let download_url = latest
            .download_url
            .as_deref()
            .ok_or_else(|| anyhow!("GitHub no proporcionó un enlace para el export"))?;
        let archive_bytes = client
            .get(download_url)
            .send()
            .await
            .context("No se pudo descargar el export de ProtonDB")?
            .error_for_status()
            .context("GitHub respondió con un error al descargar los datos")?
            .bytes()
            .await
            .context("No se pudo leer el export descargado")?;
        if latest.size > 0 && archive_bytes.len() as u64 != latest.size {
            bail!(
                "El tamaño descargado no coincide con GitHub (esperado {}, recibido {})",
                latest.size,
                archive_bytes.len()
            );
        }

        let temporary_path = archive_path.with_extension("tar.gz.download");
        fs::write(&temporary_path, &archive_bytes)
            .context("No se pudo guardar el export descargado")?;
        fs::rename(&temporary_path, &archive_path)
            .context("No se pudo guardar el export en la caché")?;
    }

    write_cache_metadata(
        &metadata_path,
        &CacheMetadata {
            archive_name: latest.name.clone(),
            checked_at: now,
        },
    )?;
    remove_old_cache_files(cache_dir, &latest.name);
    Ok((archive_path, latest.name))
}

async fn latest_archive(client: &Client) -> Result<ArchiveFile> {
    let mut archives = Vec::new();
    for page in 1..=5 {
        let response = client
            .get(GITHUB_CONTENTS_URL)
            .query(&[
                ("ref", "master"),
                ("per_page", "100"),
                ("page", &page.to_string()),
            ])
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .context("No se pudo consultar la lista de exports de GitHub")?
            .error_for_status()
            .context("GitHub no permitió consultar la lista de exports")?;
        let page_archives = response
            .json::<Vec<ArchiveFile>>()
            .await
            .context("GitHub devolvió una lista de exports inválida")?;
        if page_archives.is_empty() {
            break;
        }
        archives.extend(page_archives);
    }

    archives
        .into_iter()
        .filter(|archive| {
            archive.name.ends_with(".tar.gz") && archive_date(&archive.name).is_some()
        })
        .max_by_key(|archive| archive_date(&archive.name).unwrap())
        .ok_or_else(|| anyhow!("No se encontró ningún export mensual de ProtonDB"))
}

fn archive_date(name: &str) -> Option<(u32, u32, u32)> {
    let stem = name.strip_prefix("reports_")?.strip_suffix(".tar.gz")?;
    let (month_day, year) = stem.split_once('_')?;
    let month = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|candidate| month_day.starts_with(candidate))? as u32
        + 1;
    let day = month_day.get(3..)?.parse().ok()?;
    Some((year.parse().ok()?, month, day))
}

fn scan_archive(archive_path: &Path, app_id: u64) -> Result<Vec<UserReport>> {
    let archive_file = File::open(archive_path).context("No se pudo abrir el export descargado")?;
    let mut archive = Archive::new(GzDecoder::new(archive_file));
    for entry in archive
        .entries()
        .context("No se pudo leer el contenido del export")?
    {
        let mut entry = entry.context("No se pudo leer una entrada del export")?;
        if entry
            .path()
            .context("El export contiene una ruta inválida")?
            == Path::new(REPORT_DATA_FILE)
        {
            return read_reports(&mut entry, app_id);
        }
    }
    bail!("No se encontró {REPORT_DATA_FILE} dentro del export")
}

fn read_reports<R: Read>(reader: R, app_id: u64) -> Result<Vec<UserReport>> {
    let mut deserializer = serde_json::Deserializer::from_reader(reader);
    let mut reports = ReportsSeed { app_id }
        .deserialize(&mut deserializer)
        .context("El archivo de reportes tiene un formato JSON inesperado")?;
    deserializer
        .end()
        .context("Hay contenido inesperado al final del archivo de reportes")?;
    reports.sort_by_key(|report| std::cmp::Reverse(report.timestamp));
    reports.truncate(MAX_CACHED_REPORTS);
    Ok(reports)
}

struct ReportsSeed {
    app_id: u64,
}

impl<'de> DeserializeSeed<'de> for ReportsSeed {
    type Value = Vec<UserReport>;

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(ReportsVisitor {
            app_id: self.app_id,
        })
    }
}

struct ReportsVisitor {
    app_id: u64,
}

impl<'de> Visitor<'de> for ReportsVisitor {
    type Value = Vec<UserReport>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("una lista de reportes de ProtonDB")
    }

    fn visit_seq<A>(self, mut sequence: A) -> std::result::Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut reports = Vec::new();
        while let Some(record) = sequence.next_element::<Value>()? {
            if let Some(report) = report_for_game(record, self.app_id) {
                reports.push(report);
                reports.sort_by_key(|report| std::cmp::Reverse(report.timestamp));
                reports.truncate(MAX_CACHED_REPORTS);
            }
        }
        Ok(reports)
    }
}

fn report_for_game(record: Value, app_id: u64) -> Option<UserReport> {
    let record_app_id = record.pointer("/app/steam/appId")?;
    let matches_app_id = match record_app_id {
        Value::Number(value) => value.as_u64() == Some(app_id),
        Value::String(value) => value == &app_id.to_string(),
        _ => false,
    };
    if !matches_app_id {
        return None;
    }

    let app = record.get("app")?;
    Some(UserReport {
        title: app.get("title")?.as_str()?.to_owned(),
        timestamp: record.get("timestamp")?.as_i64()?,
        responses: record.get("responses").cloned().unwrap_or(Value::Null),
        system_info: record.get("systemInfo").cloned().unwrap_or(Value::Null),
    })
}

fn cache_directory() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("XDG_CACHE_HOME") {
        return Ok(PathBuf::from(path).join("protoncheck"));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow!("No se encontró HOME"))?;
    Ok(PathBuf::from(home).join(".cache/protoncheck"))
}

fn read_cache_metadata(path: &Path) -> Option<CacheMetadata> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

fn write_cache_metadata(path: &Path, metadata: &CacheMetadata) -> Result<()> {
    let temporary_path = path.with_extension("json.tmp");
    fs::write(&temporary_path, serde_json::to_vec(metadata)?)?;
    fs::rename(temporary_path, path).context("No se pudo actualizar la versión de la caché")
}

fn remove_old_cache_files(cache_dir: &Path, current_archive: &str) {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with("reports_") && name.ends_with(".tar.gz") && name != current_archive)
            || (name.starts_with("game-") && !name.contains(current_archive))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_reports_streams_and_filters_by_app_id() {
        let export = br#"[
            {"app":{"title":"Other game","steam":{"appId":10}},"timestamp":30,"responses":{},"systemInfo":{}},
            {"app":{"title":"Target game","steam":{"appId":"550"}},"timestamp":20,"responses":{"notes":"works"},"systemInfo":{"os":"Linux"}},
            {"app":{"title":"Target game","steam":{"appId":550}},"timestamp":40,"responses":{},"systemInfo":{}}
        ]"#;

        let reports = read_reports(export.as_slice(), 550).unwrap();

        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].timestamp, 40);
        assert_eq!(reports[1].title, "Target game");
        assert_eq!(reports[1].system_info["os"], "Linux");
    }

    #[test]
    fn archive_dates_sort_chronologically() {
        assert_eq!(
            archive_date("reports_nov1_2026.tar.gz"),
            Some((2026, 11, 1))
        );
        assert_eq!(archive_date("reports_jan2_2026.tar.gz"), Some((2026, 1, 2)));
        assert!(archive_date("reports_unknown_2026.tar.gz").is_none());
    }

    #[test]
    fn cached_reports_deserialize_with_export_mapping() {
        let cached: CachedReports = serde_json::from_str(
            r#"{"archive_name":"reports_nov1_2026.tar.gz","reports":[{"title":"Left 4 Dead 2","timestamp":1793401049,"responses":{"notes":{"verdict":"Works"}},"system_info":{"os":"CachyOS"}}]}"#,
        )
        .unwrap();
        assert_eq!(cached.reports.len(), 1);
        assert_eq!(cached.reports[0].system_info["os"], "CachyOS");
    }
}
