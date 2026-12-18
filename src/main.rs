mod protondb_data;

use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Local};
use clap::Parser;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::io::{self, Write};
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Consulta compatibilidad Linux y reportes de ProtonDB"
)]
struct Args {
    /// Nombre del juego o Steam AppID
    game: String,

    /// Cantidad de reportes de ProtonDB a mostrar (0 desactiva los reportes)
    #[arg(short = 'n', long = "reports", default_value_t = 5)]
    report_count: usize,
}

#[derive(Debug, Deserialize)]
struct SteamApp {
    #[serde(deserialize_with = "deserialize_app_id")]
    appid: u64,
    name: String,
}

fn deserialize_app_id<'de, D>(deserializer: D) -> std::result::Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum AppId {
        Number(u64),
        Text(String),
    }

    match AppId::deserialize(deserializer)? {
        AppId::Number(app_id) => Ok(app_id),
        AppId::Text(app_id) => app_id.parse().map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Deserialize)]
struct ProtonSummary {
    #[serde(default)]
    tier: Option<String>,
    #[serde(rename = "bestReportedTier", default)]
    best_reported_tier: Option<String>,
    #[serde(rename = "trendingTier", default)]
    trending_tier: Option<String>,
    #[serde(default)]
    confidence: Option<String>,
    #[serde(default)]
    total: Option<u64>,
    #[serde(default)]
    score: Option<f64>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let client = Client::builder()
        .user_agent(concat!(
            env!("CARGO_PKG_NAME"),
            "/",
            env!("CARGO_PKG_VERSION")
        ))
        .timeout(Duration::from_secs(60))
        .build()
        .context("No se pudo inicializar el cliente HTTP")?;

    let (app_id, name) = resolve_game(&client, &args.game).await?;
    println!("\n{} (Steam AppID: {})", name, app_id);
    println!("{}", "─".repeat(60));

    match get_proton_summary(&client, app_id).await {
        Ok(proton) => print_proton_summary(proton.as_ref()),
        Err(error) => println!(
            "COMPATIBILIDAD EN LINUX (ProtonDB)\n  No se pudo consultar ProtonDB: {error:#}"
        ),
    }

    if args.report_count > 0 {
        match protondb_data::reports_for_game(&client, app_id, args.report_count.min(50)).await {
            Ok((reports, archive)) => print_user_reports(&reports, &archive),
            Err(error) => println!(
                "\nREPORTES DE USUARIOS DE PROTONDB\n  No se pudieron actualizar los datos: {error:#}"
            ),
        }
    }

    println!("\nFuente de compatibilidad y reportes: https://www.protondb.com/app/{app_id}");
    println!("Datos comunitarios: https://github.com/bdefore/protondb-data (ODbL 1.0 / DbCL 1.0)");
    Ok(())
}

async fn resolve_game(client: &Client, query: &str) -> Result<(u64, String)> {
    if let Ok(app_id) = query.trim().parse::<u64>() {
        let name = lookup_game_name(client, app_id)
            .await
            .unwrap_or_else(|_| query.to_owned());
        return Ok((app_id, name));
    }

    let mut search_url = Url::parse("https://steamcommunity.com/actions/SearchApps/")?;
    search_url
        .path_segments_mut()
        .map_err(|_| anyhow!("No se pudo construir la URL de búsqueda"))?
        .push(query);

    let response = client
        .get(search_url)
        .send()
        .await
        .context("No se pudo buscar el juego en Steam")?
        .error_for_status()
        .context("Steam no pudo completar la búsqueda")?;
    let results: Vec<SteamApp> = response
        .json()
        .await
        .context("Steam devolvió una respuesta de búsqueda inválida")?;

    if results.is_empty() {
        bail!("No encontré juegos con ese nombre. Prueba con el Steam AppID.");
    }

    if results.len() == 1 {
        let game = &results[0];
        return Ok((game.appid, game.name.clone()));
    }

    let exact_matches: Vec<&SteamApp> = results
        .iter()
        .filter(|game| game.name.eq_ignore_ascii_case(query.trim()))
        .collect();
    if exact_matches.len() == 1 {
        return Ok((exact_matches[0].appid, exact_matches[0].name.clone()));
    }

    let candidates: Vec<&SteamApp> = results.iter().take(10).collect();
    println!("Coincidencias encontradas:");
    for (index, game) in candidates.iter().enumerate() {
        println!("  {}) {} (AppID {})", index + 1, game.name, game.appid);
    }
    print!("Elige un número (1-{}): ", candidates.len());
    io::stdout().flush()?;

    let mut selection = String::new();
    io::stdin().read_line(&mut selection)?;
    let index = selection
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|number| (1..=candidates.len()).contains(number))
        .ok_or_else(|| anyhow!("Selección inválida"))?;
    let game = candidates[index - 1];
    Ok((game.appid, game.name.clone()))
}

async fn lookup_game_name(client: &Client, app_id: u64) -> Result<String> {
    let url = format!("https://store.steampowered.com/api/appdetails?appids={app_id}");
    let response: Value = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    response[app_id.to_string()]["data"]["name"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("Steam no devolvió el nombre del juego"))
}

async fn get_proton_summary(client: &Client, app_id: u64) -> Result<Option<ProtonSummary>> {
    let url = format!("https://www.protondb.com/api/v1/reports/summaries/{app_id}.json");
    let response = client
        .get(url)
        .send()
        .await
        .context("No se pudo consultar ProtonDB")?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response
        .error_for_status()
        .context("ProtonDB respondió con un error")?;
    let summary = response
        .json::<ProtonSummary>()
        .await
        .context("ProtonDB devolvió un resumen inválido")?;
    Ok(Some(summary))
}

fn print_proton_summary(summary: Option<&ProtonSummary>) {
    println!("COMPATIBILIDAD EN LINUX (ProtonDB)");
    match summary {
        Some(summary) => {
            let tier = summary
                .tier
                .as_deref()
                .or(summary.trending_tier.as_deref())
                .unwrap_or("sin clasificación");
            println!("  Nivel actual: {}", prettify_tier(tier));
            if let Some(best) = summary.best_reported_tier.as_deref() {
                println!("  Mejor nivel reportado: {}", prettify_tier(best));
            }
            if let Some(confidence) = summary.confidence.as_deref() {
                println!("  Confianza: {confidence}");
            }
            if let Some(total) = summary.total {
                println!("  Reportes comunitarios: {total}");
            }
            if let Some(score) = summary.score {
                println!("  Puntaje agregado: {:.0}%", score * 100.0);
            }
        }
        None => println!("  Sin resumen de compatibilidad disponible en ProtonDB."),
    }
    println!(
        "  El nivel resume experiencias comunitarias; no garantiza el resultado en cada equipo."
    );
}

fn print_user_reports(reports: &[protondb_data::UserReport], archive: &str) {
    println!("\nREPORTES DE USUARIOS DE PROTONDB (export {archive})");
    if reports.is_empty() {
        println!("  No hay reportes en el export local para este juego.");
        return;
    }

    for (index, report) in reports.iter().enumerate() {
        let date = DateTime::from_timestamp(report.timestamp, 0)
            .map(|timestamp| {
                timestamp
                    .with_timezone(&Local)
                    .format("%Y-%m-%d")
                    .to_string()
            })
            .unwrap_or_else(|| "fecha desconocida".to_owned());
        let responses = &report.responses;
        println!("\n  {}. {} | {}", index + 1, report.title, date);

        if let Some(variant) = responses.get("variant").and_then(Value::as_str) {
            println!("     Versión reportada: {}", prettify_variant(variant));
        }
        if let Some(version) = responses
            .get("customProtonVersion")
            .or_else(|| responses.get("protonVersion"))
            .and_then(Value::as_str)
        {
            println!("     Proton: {version}");
        }
        if let Some(launch_options) = responses.get("launchOptions").and_then(Value::as_str) {
            if !launch_options.trim().is_empty() {
                println!(
                    "     Opciones de lanzamiento: {}",
                    sanitize_terminal(launch_options)
                );
            }
        }

        print_system_info(&report.system_info);
        let notes = collect_notes(responses);
        if notes.is_empty() {
            println!("     Sin comentario escrito en este reporte.");
        } else {
            for (label, text) in notes {
                println!(
                    "     {label}: {}",
                    sanitize_terminal(&text).replace('\n', "\n       ")
                );
            }
        }
    }
    println!("\n  Atribución: reportes de ProtonDB; datos bajo ODbL 1.0 / DbCL 1.0.");
}

fn collect_notes(responses: &Value) -> Vec<(String, String)> {
    let mut notes = Vec::new();
    if let Some(text) = responses.get("concludingNotes").and_then(Value::as_str) {
        if !text.trim().is_empty() {
            notes.push(("Comentarios finales".to_owned(), text.trim().to_owned()));
        }
    }

    if let Some(notes_value) = responses.get("notes") {
        if let Some(text) = notes_value.as_str() {
            if !text.trim().is_empty() {
                notes.push(("Notas".to_owned(), text.trim().to_owned()));
            }
        } else if let Some(fields) = notes_value.as_object() {
            for (key, value) in fields {
                if let Some(text) = value.as_str() {
                    if !text.trim().is_empty() {
                        notes.push((note_label(key), text.trim().to_owned()));
                    }
                }
            }
        }
    }
    notes
}

fn print_system_info(system_info: &Value) {
    let fields = [
        ("os", "Distro"),
        ("kernel", "Kernel"),
        ("gpu", "GPU"),
        ("gpuDriver", "Driver"),
        ("cpu", "CPU"),
        ("ram", "RAM"),
    ];
    let details: Vec<String> = fields
        .iter()
        .filter_map(|(key, label)| {
            system_info
                .get(*key)
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(|value| format!("{label}: {}", sanitize_terminal(value)))
        })
        .collect();
    if !details.is_empty() {
        println!("     {}", details.join(" | "));
    }
}

fn note_label(key: &str) -> String {
    match key {
        "verdict" => "Experiencia".to_owned(),
        "extra" => "Notas".to_owned(),
        "significantBugs" => "Errores importantes".to_owned(),
        "performanceFaults" => "Rendimiento".to_owned(),
        "graphicalFaults" => "Gráficos".to_owned(),
        "windowingFaults" => "Ventanas".to_owned(),
        "inputFaults" => "Controles".to_owned(),
        "stabilityFaults" => "Estabilidad".to_owned(),
        "customizationsUsed" => "Ajustes de configuración".to_owned(),
        "onlineMultiplayerAppraisal" => "Multijugador en línea".to_owned(),
        "localMultiplayerAppraisal" => "Multijugador local".to_owned(),
        _ => key.to_owned(),
    }
}

fn prettify_variant(variant: &str) -> &str {
    match variant {
        "native" => "Nativa",
        "official" => "Proton oficial",
        "experimental" => "Proton Experimental",
        "ge" => "Proton GE",
        "older" => "Versión anterior de Proton",
        "notListed" => "No especificada",
        _ => variant,
    }
}

fn prettify_tier(tier: &str) -> String {
    let normalized = tier.to_ascii_lowercase();
    match normalized.as_str() {
        "platinum" => "Platinum — funciona perfectamente (según reportes)".to_owned(),
        "gold" => "Gold — funciona bien con ajustes menores".to_owned(),
        "silver" => "Silver — jugable con ajustes".to_owned(),
        "bronze" => "Bronze — problemas o configuración necesaria".to_owned(),
        "borked" => "Borked — no funciona o tiene problemas graves".to_owned(),
        _ => tier.to_owned(),
    }
}

fn sanitize_terminal(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_labels_are_readable() {
        assert!(prettify_tier("gold").starts_with("Gold"));
        assert_eq!(prettify_tier("unknown"), "unknown");
    }

    #[test]
    fn terminal_control_sequences_are_removed() {
        assert_eq!(
            sanitize_terminal("hello\u{1b}[31mworld\nnext"),
            "hello[31mworld\nnext"
        );
    }

    #[test]
    fn protondb_notes_are_extracted() {
        let responses: Value = serde_json::from_str(
            r#"{"notes":{"verdict":"Works well","extra":"Use Vulkan"},"concludingNotes":"Some final details"}"#,
        )
        .unwrap();
        let notes = collect_notes(&responses);
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0].0, "Comentarios finales");
        assert!(notes.contains(&("Experiencia".to_owned(), "Works well".to_owned())));
    }

    #[test]
    fn steam_search_app_id_accepts_string_and_number() {
        let string_id: SteamApp =
            serde_json::from_str(r#"{"appid":"550","name":"Left 4 Dead 2"}"#).unwrap();
        let numeric_id: SteamApp =
            serde_json::from_str(r#"{"appid":550,"name":"Left 4 Dead 2"}"#).unwrap();
        assert_eq!(string_id.appid, 550);
        assert_eq!(numeric_id.appid, 550);
    }
}
