# Arreglos propios del motor

DeckCraft lee y escribe los PPTX con `craft-pptx`, una pieza de
[craft-libs](https://github.com/storytold/craft-libs). `vendor/craft-pptx` es su copia en la
revisión `c7f3ca30` con los arreglos de esta tabla que van a craft-libs. Los que van a deckcraft
están en la rama `petal` de [nuestra copia](https://github.com/frandavid100/deckcraft/tree/petal),
que es la revisión `28d8cb94` de los autores más esos cambios; `Cargo.toml` apunta a ella.

| Rama de la propuesta | Qué arregla | Se propone a |
| --- | --- | --- |
| `fix/pptx-object-parts` | Los SmartArt con imágenes o enlaces y los objetos vinculados a otro archivo | craft-libs |
| `fix/pptx-chart-workbook` | La hoja de datos al editar un gráfico | craft-libs |
| `fix/pptx-chart-theme` | Los colores propios de un gráfico (va encima de la anterior) | craft-libs |
| `fix/pptx-chart-link-apostrophe` | Las hojas de datos enlazadas cuyo nombre lleva apóstrofo | craft-libs |
| `fix/pptx-app-version` | La marca de PowerPoint 2007: LibreOffice lee sus gráficos según ella | craft-libs |
| `fix/theme-window-colour` | El blanco y el negro del sistema: no los de la última pantalla que guardó | craft-libs |
| `fix/theme-system-colours` | Los colores del sistema del tema, sin fijarlos | deckcraft |
| `fix/pptx-slide-ids` | El número interno de cada diapositiva, que se renumeraba al guardar | craft-libs |
| `fix/spelling-suggestions` | Las sugerencias de ortografía: de un segundo por falta a milésimas | deckcraft |
| `fix/compare-pptx` | Comparar con otro .pptx: empareja por contenido, no por números internos | deckcraft |
| espera a craft-libs 4280 y 2890 | Las animaciones tal como estaban: sonidos, texto por letras, efectos sin nombre propio y ajustes de vídeo | craft-libs y deckcraft |
| `fix/pptx-new-effects` | Las animaciones nuevas como las escribe PowerPoint: barrido, pulso, zoom y salidas | craft-libs |
| craft-libs 10758, de otra persona | El texto centrado de los SmartArt, que subía al guardar | craft-libs |
| `fix/pptx-notes-page` | La página de notas entera: número, encabezado, pie, imágenes y ajustes del texto | craft-libs y deckcraft |
| `fix/pptx-media-placeholder` | El vídeo en su marcador | craft-libs |
| `fix/pptx-transition-duration` | La duración de una transición sin efecto | craft-libs |
| `fix/pptx-picture-fill` | La imagen que hay detrás de otra | craft-libs |
| `fix/pptx-moved-objects` | El sitio, el nombre y el texto alternativo de un objeto incrustado, que al guardar volvían a los de antes | craft-libs |
| `fix/pptx-diagram-layout` | Los SmartArt que el archivo trae sin dibujo (PowerPoint 2007), que salían en blanco: se dibujan con su diseño | craft-libs y deckcraft |
| `fix/symbol-text` | Las letras y los signos de Symbol y Wingdings, que en Linux no están: el carácter equivalente | deckcraft |
| espera a craft-libs 10534 | Las ecuaciones, con la imagen que guarda PowerPoint mientras no se editen | craft-libs y deckcraft |
| `fix/new-table-style` | Las tablas nuevas, con la definición del estilo que trae el archivo | deckcraft |
| `fix/placeholder-outline` | Los marcadores de una diapositiva nueva, con la forma que tienen en su diseño | deckcraft |
| `fix/unchanged-chart` | Los gráficos sin tocar, que a veces se escribían de nuevo sin sus degradados o su idioma | deckcraft |

Qué se puede proponer ya y qué coincide con propuestas de otras personas está en los issues 11 a
17 de este repositorio.

Las diferencias de cada propuesta están en `craft-pptx/` y `deckcraft/`, sobre las ramas
principales del 29/12/2026. `fix/theme-window-colour` toca una pieza que aquí no copiamos
(`craft-drawingml`): en Petal hace su papel `vendor/craft-pptx/src/theme_sys.rs`, que no se propone.

Pendiente de proponer cuando acepten `fix/pptx-chart-workbook`: que las órdenes de gráficos de
`deckcraft-engine` no borren `raw`. Hoy, al cambiar solo el título, la hoja de datos se escribe
de nuevo con los números del gráfico y se pierden las demás hojas del libro original.

## Probar

```
cargo test --manifest-path vendor/craft-pptx/Cargo.toml
```

## Retirar un arreglo

Cuando los autores lo acepten, sube la revisión de `craft-libs` y de `deckcraft`, vuelve a copiar
`crates/pptx` y aplica solo los que falten; en deckcraft, rehaz la rama `petal` con los suyos. Con
todos aceptados, borra `vendor/craft-pptx` y su `[patch]` y vuelve a apuntar a storytold/deckcraft.

## Lo que aún cambia al guardar

- Fondo y borde de algunas ecuaciones incrustadas (objetos OLE).
- La posición del texto en el dibujo de algún SmartArt y el espaciado de algún texto que se ajusta solo.
- Las iniciales y la fecha de un comentario que no las tenía.
- El tipo de algunos campos de fecha que escribe un complemento (think-cell); el texto se queda.
