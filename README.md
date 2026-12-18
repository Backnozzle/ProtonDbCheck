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

Esta modalidad requiere Rust para compilar. Los binarios precompilados y una instalación más sencilla para usuarios que no desarrollan están pendientes de preparar.

## Licencias y atribución de datos

El código de este programa está bajo MIT. Los datos exportados de ProtonDB tienen sus propias condiciones: la base bajo [ODbL 1.0](https://opendatacommons.org/licenses/odbl/) y el contenido bajo [DbCL 1.0](https://opendatacommons.org/licenses/dbcl/). La herramienta muestra la atribución y las licencias al consultar reportes. La caché está pensada para uso personal; no se redistribuye aquí el archivo de datos. Revisa las licencias antes de publicar o compartir una base derivada.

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
