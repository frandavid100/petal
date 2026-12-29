# Notas para trabajar en Petal

- Leaf es la referencia de diseño: antes de decidir algo de la interfaz, mira cómo lo resolvió.
- Pocas opciones. Cada elemento tiene un solo menú: arriba se cambia el elegido y abajo se añade otro. Lo que no se puede usar se ve en gris. No repitas en un menú lo que ya hace otra herramienta.
- El documento, el historial y la selección son del motor. La interfaz manda órdenes (`engine::run`) y se redibuja con lo que el motor dice.
- Nunca se escribe sobre un archivo abierto mientras el motor pierda contenido al guardar (`Window::save`).
- `vendor/posy-ui` es una copia sin cambios de github.com/frandavid100/posy-ui (la revisión está en `Cargo.toml`). No se edita aquí: lo que no encaje se arregla en la biblioteca. Pasará a ser una dependencia git cuando la compilación de GitHub pueda leerla.
- El motor no se toca salvo en `vendor/craft-pptx`; cada arreglo se anota en `patches/README.md` y se propone a sus autores (la propuesta la abre David).
- Textos en inglés con `t!` y su traducción en `po/es.po`; una prueba comprueba que no falte ninguna.
- Una sola sesión del motor para todas las pestañas (`engine.rs`). Dibujo fuera del hilo de la interfaz (`drawing.rs`).
- `cargo run --example commands [filtro]` lista las órdenes del motor; `--example render` dibuja un archivo en PNG.
- No publiques versiones sin el visto bueno de David.

| Archivo | Qué hace |
| --- | --- |
| `window.rs`, `tab.rs` | Ventanas, pestañas, cabecera, notas, portapapeles |
| `search.rs`, `history.rs` | Buscar y reemplazar en el panel; deshacer y rehacer con lista de pasos |
| `recent.rs`, `theme.rs` | Presentaciones recientes y tema claro u oscuro |
| `canvas.rs` | Lienzo: dibujo, ratón, teclado |
| `sidebar.rs` | Diapositivas y diseños |
| `toolbar.rs`, `ui.rs` | Herramientas de la barra y sus menús, y piezas propias (paleta, filas) |
| `vendor/posy-ui` | Barra y menú de elemento comunes a Leaf, Stem y Petal |
| `show.rs` | Presentar a pantalla completa |
| `files.rs` | Abrir, guardar, PDF |
| `print.rs` | Imprimir con el diálogo del sistema |

## De otras aplicaciones

- `src/theme-selector.css`: del Editor de textos de GNOME (Christian Hergert y otros, GPL-3.0-or-later), a través de Leaf.
- `nautilus-search-filters-symbolic.svg`: de Archivos de GNOME (GPL-3.0-or-later), sin cambios.
