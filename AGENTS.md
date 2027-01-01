# Notas para trabajar en Petal

- Leaf es la referencia de diseño: antes de decidir algo de la interfaz, mira cómo lo resolvió.
- Pocas opciones. Cada elemento tiene un solo menú: arriba se cambia el elegido y abajo se añade otro. Lo que no se puede usar se ve en gris. No repitas en un menú lo que ya hace otra herramienta.
- El documento, el historial y la selección son del motor. La interfaz manda órdenes (`engine::run`) y se redibuja con lo que el motor dice.
- Antes de escribir sobre un archivo abierto se comprueba qué perdería y, si algo se pierde, se avisa (`losses.rs`, `Window::save`). Un fallo a mitad no puede dañar el original: `files::replace`, no `replace_contents`.
- La barra, los menús de elemento, la paleta, deshacer, el zoom, los diálogos de cerrar y guardar, el panel lateral y su búsqueda, los atajos, «Acerca de», la lectura de `es.po` y los iconos compartidos son de [posy-ui](https://github.com/frandavid100/posy-ui), anclado a una revisión en `Cargo.toml`. Lo que no encaje se arregla allí.
- El motor no se toca salvo en `vendor/`; cada arreglo se anota en `patches/README.md` y se propone a sus autores (la propuesta la abre David).
- Textos en inglés con `t!` y su traducción en `po/es.po`; una prueba comprueba que no falte ninguna.
- Una sola sesión del motor para todas las pestañas (`engine.rs`). Dibujo fuera del hilo de la interfaz (`drawing.rs`).
- `cargo run --features herramientas --example commands [filtro]` lista las órdenes del motor; `--example render` dibuja un archivo en PNG; `--example media` prueba si aquí se reproducen unos vídeos o sonidos; `--example play` da órdenes a un archivo y lo guarda. Todas menos `media` necesitan `--features herramientas`.
- Para que alguien pruebe una compilación sin quitar la publicada, el artefacto `petal-prueba-*`: es el mismo ejecutable con el identificador acabado en `.Devel`, otro nombre y otro icono (`packaging/devel.py`).
- Los gráficos se cambian sobre su XML y su Excel originales, tocando solo lo necesario (`src/chart/`). Las órdenes `chart.*` del motor los reescriben y pierden el formato: no las uses. Con archivos reales: `PETAL_CHARTS=<carpeta> cargo test charts_from_real -- --ignored`.
- Espacio, bordes, estilos y sombra con archivos reales: `PETAL_LOOKS=<carpeta> cargo test looks_from_real -- --ignored`.
- Los diagramas (SmartArt) se cambian en los datos del archivo, que es de donde PowerPoint saca el dibujo (`src/diagram/`, con `craft_pptx::outline`). Las órdenes `diagram.*` del motor pierden el formato: no las uses. Con archivos reales: `PETAL_DIAGRAMS=<lista> cargo test diagrams_from_real -- --ignored`.
- La versión está en `Cargo.toml` y en `data/*.metainfo.xml`; una prueba comprueba que coincidan. Se publica con `publish.yml`, a mano, sobre una compilación de `main` que haya pasado.
- Tras las betas van `0.1.0-rc.N`, `0.1.0` y sus correcciones, `0.1.N`. La candidata se publica como una beta. Para la final, `packaging/versions.py`, que pasa en la CI, dice lo que falte: su entrada en la ficha con `type="stable"`, las anteriores como `0.1.0~rc.1` (AppStream toma `0.1.0-rc.1` por más nueva que `0.1.0`), y quitar que Petal es una beta. La que se publica va siempre igual que su etiqueta. FlatPark tiene su propia lista: cuando le llegue la 0.1.0, hay que proponer allí el mismo cambio.
- Los Flatpak salen siempre para x86_64 y ARM (`aarch64`), probados los dos, y sobre una versión de GNOME con soporte: la misma en GitHub (`packaging/build-bundle.sh`) y en FlatPark. Es la política de Leaf, Stem y Petal. En las propuestas la CI solo compila x86_64; `main` compila los dos, y para probar ARM en tu rama se lanza `build.yml` a mano.
- Windows y Mac: versiones ocasionales y experimentales, como en Leaf. `windows-mac.yml` compila, empaqueta y prueba (a mano; también en tu rama si tocas los paquetes, `check.rs`, `platform.rs` o `updates.rs`, una vez y al acabar); `publish-windows-mac.yml` publica una ejecución a mano de `main` que haya pasado. Si se repite para la misma versión, sube `SEQUENCE` en `packaging/package.py`.
- Microsoft Store: `packaging/microsoft-store` envuelve el paquete de Windows y `microsoft-store.yml` lo prueba; la ficha y los pasos, en `docs/MICROSOFT_STORE.md`. Si Petal empieza a guardar o enviar algo más, actualiza `docs/PRIVACY.md`.

| Archivo | Qué hace |
| --- | --- |
| `window.rs`, `tab.rs` | Ventanas, pestañas, cabecera, notas, portapapeles |
| `steady.rs` | Evita los cierres de libadwaita al arrastrar pestañas |
| `sessions.rs` | Prueba aparte: sesiones largas al azar con archivos reales. Edita, deshace, guarda, reabre y compara. Lo que Petal hace sin el motor (recorte, tamaño, pie, enlaces, vídeo, tablas, sombra) está en `own_edit`: añade ahí lo nuevo |
| `workday.rs` | Prueba aparte: jornadas de trabajo con la app de verdad, que maneja `tools/workday.py`. Repetirla en cada beta y con la candidata, con el GTK del paquete |
| `search.rs`, `history.rs` | Buscar y reemplazar con el motor; nombres de los pasos y órdenes que se pueden repetir con F4 |
| `losses.rs` | Qué perdería un archivo al guardar encima: lo compara con lo que se escribiría |
| `losses/old.rs` | Lo que tiene un `.ppt`, leído sin el motor, para avisar también de lo que el motor no lee |
| `recent.rs`, `theme.rs`, `preferences.rs` | Presentaciones recientes, tema claro u oscuro y lo que se recuerda |
| `start.rs`, `recovery.rs` | Inicio: plantillas y copias de recuperación, que se guardan cada 30 segundos |
| `structure.rs` | Estructura: secciones, títulos, tablas, imágenes y gráficos |
| `review.rs` | Revisión: comentarios, ortografía, accesibilidad y comparar con otra versión |
| `canvas.rs` | Lienzo: dibujo, ratón, teclado |
| `pins.rs` | Marcas de los comentarios sobre la diapositiva |
| `reader.rs` | Lo que lee un lector de pantalla en el lienzo |
| `motion.rs` | Movimiento suave del cursor y de la celda, y su parpadeo |
| `crop.rs` | Recortar una imagen sobre la diapositiva. Con archivos reales: `PETAL_CROPS=<carpeta> cargo test crops_from_real -- --ignored` |
| `links.rs` | Poner, cambiar y quitar enlaces en un texto o en un objeto |
| `placeholder.rs` | Lo insertado ocupa un marcador vacío |
| `bring.rs` | Pegar diapositivas copiadas en otra presentación, con el aspecto de esta o con el suyo. Prueba con parejas reales: `PETAL_DECKS=<carpeta> cargo test --bin petal bring_from_disk -- --ignored --nocapture` |
| `chart/` | Gráficos: `data.rs` (la tabla y su XML), `workbook.rs` (el Excel de dentro), `look.rs` (tipo y elementos), `editor.rs` (ventana de datos), `actions.rs` (órdenes del menú) |
| `slide_size.rs` | Cambiar el tamaño de las diapositivas: el contenido se escala sin deformarse y los diseños se estiran. No usa `design.slideSize` del motor, que deja sin escalar letras, sangrías y grupos. Con archivos reales, también para `footers.rs`: `PETAL_DECKS=<carpeta> cargo test decks_from_disk -- --ignored` |
| `footers.rs` | Número, fecha y pie en todas las diapositivas. No usa `design.headerFooter` del motor, que cambia los tres a la vez y no ve los números puestos a mano |
| `spacing.rs`, `tables.rs`, `shadow.rs` | Espacio antes y después de un párrafo; bordes y estilos de tabla; sombra. `engine::run` les pasa `table.borders`, `table.style` y `shape.effects`: las del motor cambian más de lo que se pide |
| `toolbar/looks.rs` | Sus controles, que se crean la primera vez que se abre el menú |
| `sections.rs` | Secciones: el reparto de las diapositivas, sus cambios y su nombre encima de las miniaturas |
| `shows.rs` | Qué se presenta (todas o una selección con nombre) y si se repite |
| `layouts.rs` | Editar los diseños y lo que se repite en todas las diapositivas. Prueba con archivos reales: `PETAL_DECKS=<carpeta> cargo test --bin petal layouts_from_disk -- --ignored` |
| `looks.rs` | Otros colores u otras letras para toda la presentación. Prueba con archivos reales: `PETAL_DECKS=<carpeta> cargo test --bin petal looks_from_disk -- --ignored` |
| `diagram/` | Diagramas: `mod.rs` (cambiar los elementos y volver a dibujar), `text.rs` (conservar la letra y lo escrito en las formas), `editor.rs` (ventana de elementos) |
| `diagram/` | Diagramas: `mod.rs` (cambiar los elementos y volver a dibujar), `text.rs` (conservar la letra y lo escrito en las formas), `editor.rs` (ventana de elementos), `new.rs` (insertar; sus diseños, escritos aquí y no copiados de Microsoft, en `data/diagrams/`) |
| `sidebar.rs` | Diapositivas y diseños |
| `toolbar.rs`, `colors.rs`, `ui.rs` | Herramientas de la barra y sus menús, colores de la paleta y piezas propias |
| `clips.rs` | Añadir vídeos y sonidos: formatos, portada, menú y música de fondo |
| `animations.rs` | Menú de animaciones: lista de la diapositiva, efecto, inicio y añadir |
| `show.rs`, `hits.rs` | Presentar a pantalla completa, y qué hay debajo del puntero |
| `show/presenter.rs` | Vista del orador en la segunda pantalla |
| `show/media.rs`, `show/stream.rs` | Vídeos y sonidos al presentar: cuándo suenan y cómo se ven, y su reproducción con GStreamer |
| `show/loose.rs` | El archivo temporal de un vídeo |
| `show/controls.rs` | Controles que salen al mover el puntero sobre un vídeo o un sonido |
| `files.rs` | Abrir, guardar, PDF |
| `passwords.rs` | Abrir, proteger y desproteger archivos con contraseña. Solo está en memoria (`Tab::password`); las copias de recuperación de un archivo protegido se escriben ya cifradas |
| `platform.rs` | Lo que en Windows y en Mac va con el programa: idioma, tipos de letra, diccionarios y GStreamer |
| `memory.rs` | Cuándo devuelve glibc la memoria: al abrir y en reposo, no mientras se trabaja |
| `graphics.rs` | Sin tarjeta gráfica, dibujar sin cargar OpenGL, y el estilo que eso pide |
| `icons.rs` | Conserva los iconos de la app: GTK se cierra a veces al volver a pedir uno que ya ha soltado. Uno nuevo se añade a `NAMES` |
| `updates.rs` | Actualizar desde dentro en Mac, con Sparkle (pieza de posy-ui): órdenes y sección del menú. La lista de versiones la escribe `packaging/appcast.py` |
| `check.rs` | `petal --check-package`: prueba un paquete abriendo, editando, guardando y reproduciendo |
| `print.rs` | Imprimir con el diálogo del sistema, que ya sabe poner varias diapositivas por hoja |

## De otras aplicaciones

- `data/dictionaries`: diccionarios de español de RLA-ES (GPL-3.0-or-later), de LibreOffice y a través de Leaf. Ver `SOURCE.md`.
- `src/theme-selector.css`: del Editor de textos de GNOME (Christian Hergert y otros, GPL-3.0-or-later), a través de Leaf.
