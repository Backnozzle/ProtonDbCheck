# ProtonDbCheck

CLI personal en Rust para consultar la compatibilidad Linux de juegos y leer reportes comunitarios de ProtonDB desde la terminal.

## Qué muestra

- El nivel agregado, confianza, cantidad de reportes y puntuación publicados por ProtonDB.
- Los reportes recientes de usuarios: comentarios, variante (nativa/Proton), opciones de lanzamiento y, cuando existen, distribución, kernel y hardware.
- Los reportes son experiencias individuales; no garantizan el mismo resultado en otro equipo.

Los reportes individuales se leen del [export público de datos de ProtonDB](https://github.com/bdefore/protondb-data), no de Steam ni del mirror comunitario antiguo. La descarga es un archivo comprimido grande (aprox. 70 MB en el export consultado). En la primera consulta de cada juego se recorre el export y se guardan en caché sus reportes más recientes; consultas posteriores de ese juego son rápidas. La herramienta comprueba una vez al día si hay un export más reciente. Los datos se guardan en `$XDG_CACHE_HOME/protoncheck` o `~/.cache/protoncheck`.

## Uso

```sh
protoncheck "Left 4 Dead 2"
protoncheck 550
protoncheck "Hades" --reports 10
protoncheck "Hades" --reports 0
```

La búsqueda por nombre usa el buscador público de Steam únicamente para obtener el AppID y el nombre del juego. Los reportes mostrados son de ProtonDB. Si Steam devuelve varias coincidencias, elige una de la lista. Se muestran como máximo 50 reportes por consulta.

## Instalar desde una release

La [release más reciente](https://github.com/BackNozzle/ProtonDbCheck/releases/latest) incluye binarios Linux para Intel/AMD de 64 bits (`x86_64`) y ARM64 (`aarch64`). Comprueba tu arquitectura con `uname -m` y descarga el binario correspondiente junto con `SHA256SUMS` desde la sección **Assets** de la release.

Opcionalmente, desde la carpeta donde descargaste ambos archivos, verifica el binario. Usa la línea que corresponda a tu arquitectura:

```sh
cd ~/Downloads
grep ' protoncheck-linux-x86_64$' SHA256SUMS | sha256sum --check
```

Para ARM64, sustituye `x86_64` por `aarch64` en el comando. La salida debe indicar `OK`.

Instala el binario en tu usuario, sin `sudo`:

```sh
mkdir -p ~/.local/bin
install -m 755 ~/Downloads/protoncheck-linux-x86_64 ~/.local/bin/protoncheck
```

En ARM64, sustituye el nombre del archivo por `protoncheck-linux-aarch64`. Si el comando no se encuentra, añade `~/.local/bin` al `PATH`. Para desinstalarlo, elimina `~/.local/bin/protoncheck`.

La primera consulta de reportes puede descargar el export periódico de ProtonDB (aprox. 70 MB) y guardarlo en caché. Usa `--reports 0` si solo quieres consultar el resumen y no descargar reportes.

## Instalación desde el código fuente

La herramienta funciona en Linux y no depende de Arch Linux/CachyOS. Para compilarla desde el código necesitas Rust y Cargo; el procesamiento de los exports está integrado y no requiere instalar `jq` ni `tar`:

1. Instala Rust y Cargo usando el método recomendado por tu distribución o [rustup](https://rustup.rs/).
2. Desde la raíz del proyecto, ejecuta:

```sh
cargo install --path .
```

Cargo instala el ejecutable en `~/.cargo/bin`. Añade ese directorio al `PATH` si `protoncheck` no se encuentra. Para quitarlo:

```sh
cargo uninstall protoncheck
```

Esta modalidad requiere Rust para compilar. Para la mayoría de usuarios, se recomienda instalar el binario de una release cuando esté disponible.

## Licencias y atribución de datos

El código de este programa está bajo MIT (ver [LICENSE](LICENSE)). Los datos exportados de ProtonDB tienen sus propias condiciones: la base bajo [ODbL 1.0](https://opendatacommons.org/licenses/odbl/) y el contenido bajo [DbCL 1.0](https://opendatacommons.org/licenses/dbcl/). La herramienta muestra la atribución y las licencias al consultar reportes. La caché está pensada para uso personal; no se redistribuye aquí el archivo de datos. Revisa las licencias antes de publicar o compartir una base derivada.

## Limitaciones

- La API JSON de ProtonDB usada para el resumen no está documentada como API pública estable.
- Los reportes individuales vienen de exports periódicos; pueden no incluir envíos más nuevos que ya aparecen en el sitio. La primera búsqueda de un juego nuevo puede tardar mientras se recorre el export.
- Los datos de los reportes pueden cambiar de estructura. Si ProtonDB cambia sus exports, podría ser necesario actualizar el importador.
- Se necesita Internet para buscar juegos, consultar el resumen y actualizar la caché.

## Desarrollo

```sh
cargo fmt --all -- --check
cargo test
cargo clippy --all-targets -- -D warnings
```
