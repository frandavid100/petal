# Arreglos propios del motor

DeckCraft lee y escribe los PPTX con `craft-pptx`, una pieza de
[craft-libs](https://github.com/storytold/craft-libs), que se apoya en `craft-drawingml`.
`vendor/craft-pptx` y `vendor/craft-drawingml` son sus copias en la revisión `c7f3ca30` con los
arreglos de esta tabla que van a craft-libs. Los que van a deckcraft
están en la rama `petal-estable` de [nuestra copia](https://github.com/frandavid100/deckcraft/tree/petal-estable),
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
| `fix/connectors-stay` | Cambiar un color o un texto ya no recoloca los conectores que el archivo tiene en otro sitio | deckcraft |
| sin propuesta aún | Los gráficos que no dicen su letra toman la del tema, no la de los cuadros de texto | deckcraft |
| `fix/spelling-suggestions` | Las sugerencias de ortografía: de un segundo por falta a milésimas | deckcraft |
| `fix/compare-pptx` | Comparar con otro .pptx: empareja por contenido, no por números internos | deckcraft |
| espera a craft-libs 4280 y 2890 | Las animaciones tal como estaban: sonidos, texto por letras, efectos sin nombre propio y ajustes de vídeo | craft-libs y deckcraft |
| `fix/pptx-new-effects` | Las animaciones nuevas como las escribe PowerPoint: barrido, pulso, zoom y salidas | craft-libs |
| espera a craft-libs 4280 y 2890 | Poner o quitar el inicio automático de un vídeo o sonido que el archivo ya traía: se guardaba como antes | craft-libs |
| craft-libs 10758, de otra persona | El texto centrado de los SmartArt, que subía al guardar | craft-libs |
| `fix/pptx-notes-page` | La página de notas entera: número, encabezado, pie, imágenes y ajustes del texto | craft-libs y deckcraft |
| `fix/pptx-media-placeholder` | El vídeo en su marcador | craft-libs |
| `fix/pptx-transition-duration` | La duración de una transición sin efecto | craft-libs |
| `fix/pptx-picture-fill` | La imagen que hay detrás de otra | craft-libs |
| `fix/pptx-moved-objects` | El sitio, el nombre y el texto alternativo de un objeto incrustado, que al guardar volvían a los de antes | craft-libs |
| `fix/pptx-diagram-layout` | Los SmartArt que el archivo trae sin dibujo (PowerPoint 2007), que salían en blanco: se dibujan con su diseño | craft-libs y deckcraft |
| `fix/symbol-text` | Las letras y los signos de Symbol y Wingdings, que en Linux no están: el carácter equivalente | deckcraft |
| espera a craft-libs 10534 | Las ecuaciones, con la imagen que guarda PowerPoint mientras no se editen | craft-libs y deckcraft |
| `fix/pptx-ink` | Los dibujos a mano, que se quedaban en la imagen de ellos | craft-libs |
| espera a craft-libs 4445 y 7537 | Los controles de una diapositiva (ActiveX), que se quedaban en su imagen | craft-libs |
| `fix/pptx-embedded-wav` | Los sonidos WAV incrustados a la manera antigua, que se quedaban en su icono | craft-libs |
| `fix/noaction-link` | Los enlaces que solo dicen que pulsar ahí no haga nada: sin ellos, el clic avanza | craft-libs y deckcraft |
| `fix/field-type` | Los datos que un complemento (think-cell) guarda en el tipo de un campo de fecha, y el idioma vacío | craft-libs |
| `fix/custom-path-size` | Las medidas de una forma libre, que se multiplicaban sin hacer falta | craft-libs |
| `fix/pptx-media-format` | El relleno «ninguno» de un vídeo y la lista de efectos vacía de un grupo | craft-libs |
| `fix/pptx-media-click` y `fix/media-click` | La acción de reproducir, que se añadía a los vídeos que no la tenían | craft-libs y deckcraft |
| `fix/pptx-object-no-picture` | Los objetos sin imagen, a los que se ponía una transparente | craft-libs |
| espera a que acepten `fix/compare-pptx` | Comparar: los nombres internos de las imágenes de un gráfico no son un cambio | deckcraft |
| `fix/new-table-style` | Las tablas nuevas, con la definición del estilo que trae el archivo | deckcraft |
| `fix/placeholder-outline` | Los marcadores de una diapositiva nueva, con la forma que tienen en su diseño | deckcraft |
| `fix/chart-title-without-text` | El título automático de un gráfico: el nombre de su serie, no «Chart Title» | craft-libs |
| `fix/chart-category-levels` | Los nombres de las categorías en varios niveles, que se corrían de sitio si faltaba uno | craft-libs |
| `fix/pptx-chart-shapes` | Los textos y flechas puestos encima de un gráfico, que no se veían (va encima de `fix/pptx-diagram-layout`) | craft-libs y deckcraft |
| `fix/bar-series-order` | El orden de las series en las barras horizontales y en la leyenda de al lado | deckcraft |
| espera a deckcraft 255 y 2828 | Los gráficos dibujados como dice su archivo: relieve, porciones separadas, colores, sitio, letra y fuente de cada parte, etiquetas, trazos y niveles de categorías | deckcraft |
| `fix/unchanged-chart` | Los gráficos sin tocar, que a veces se escribían de nuevo sin sus degradados o su idioma | deckcraft |
| `fix/spelling-units` | La ortografía: ni letras sueltas ni unidades tras un número («20 m») son faltas, y ninguna sugerencia está vacía | deckcraft |
| `fix/colour-gamma` | Los degradados de PowerPoint 97 a 2003, que salían más claros y perdían su `gamma` al guardar | craft-libs |
| `fix/table-style-ids` | Los estilos de tabla «Medio 2», con el identificador de PowerPoint | craft-libs |
| deckcraft 923, de otra persona | Los enlaces con un color puesto a mano: PowerPoint usa el del tema salvo que el archivo diga lo contrario (`hlinkClr`), que se perdía al guardar | craft-libs y deckcraft |
| espera a que acepten `fix/pptx-diagram-layout` | El relleno, el contorno y la forma que el autor dio a los SmartArt sin dibujo guardado | craft-libs |
| `fix/built-in-table-styles` | Los estilos de tabla de PowerPoint que el archivo nombra sin definirlos | deckcraft |
| `fix/unreadable-picture-box` | El recuadro de una imagen que no se puede leer, que tapaba la diapositiva | deckcraft |
| `fix/stacked-areas` | Las áreas apiladas, que tapaban las de debajo | deckcraft |
| espera a deckcraft 255 y 2828 | En los gráficos: colores automáticos, degradados, eje de valores invertido y tamaño del título | deckcraft |
| `fix/text-shown-limit` | El texto que se dibuja: medio millón de letras por diapositiva como mucho, para que un archivo pequeño con un texto sin fin no bloquee la app. No cambia lo que se guarda | deckcraft |
| por añadir a `fix/compare-pptx` | Comparar: los saltos de línea del XML de un gráfico no son un cambio | deckcraft |
| ya en sus ramas: craft-libs 12933, 12938, 12957, 12958 y 12981; deckcraft 3365, 3381, 3395 y 3396 | Lo que pidieron los revisores el 31/12: números de las páginas de notas, tinta girada, aviso de un SmartArt cortado, bordes dobles, áreas sin valor y comparar por lo que apuntan los enlaces | craft-libs y deckcraft |
| ya en sus ramas: craft-libs 12957, 12958, 12981, 13258, 13259, 13260 y 13308; deckcraft 3365, 3381, 3395, 3396, 3408 a 3413, 3415 y 3416 | Lo que pidieron los revisores el 1/1. Lo más importante: una línea con texto enganchada a una forma lo perdía al guardar (3416). Con dos diferencias: un arco con puntos pero sin segmentos sigue siendo un arco (3408), y de una regla solo se descarta el nivel con un margen imposible (3413) | craft-libs y deckcraft |
| 42 a 47: `fix/ppt-shape-outlines`, `fix/ppt-word-art`, `fix/ppt-links`, `fix/ppt-picture-corrections`, `fix/ppt-colours` y `fix/ppt-text` | Las presentaciones de PowerPoint 97 a 2003: rellenos y contornos que no tenían, tamaños y colores del texto, dibujos libres, bocadillos y flechas con su forma, WordArt, numeración, texto girado, enlaces, retoques de imágenes, pie y fondo del patrón | deckcraft |
| `fix/pptx-legacy-diagrams` | Los organigramas y diagramas de PowerPoint 2003 dentro de un .pptx: salían en blanco y su dibujo se perdía al guardar | craft-libs |
| `fix/theme-override` | Los colores propios de una diapositiva o un diseño (`themeOverride`), que ni se usaban ni se guardaban | craft-libs y deckcraft |
| `fix/picture-layer` | Las imágenes retocadas en PowerPoint: el original y lo que se les hizo (nitidez, color, fondo quitado) | craft-libs y deckcraft |
| `fix/master-behaviour` | Las animaciones, la transición y los ajustes de pie de los patrones y los diseños | craft-libs y deckcraft |
| `fix/presentation-settings` | Los ajustes de la presentación que no se usan | craft-libs y deckcraft |
| `fix/kept-objects` | Los enlaces que no se siguen, los SmartArt con enlaces a diapositivas, los zooms de sección y de diapositiva, los bloqueos de un objeto y los gráficos de embudo | craft-libs y deckcraft |
| no se propone: los autores quieren Arial | La fuente sin nombre de un tema, que pasaba a ser Arial | craft-libs |
| `fix/loose-placeholder` | Los marcadores que no están en su diseño: su sitio es el del patrón | deckcraft |
| `fix/damaged-pictures` | Las imágenes PNG y JPEG dañadas que PowerPoint sí enseña | deckcraft |
| `fix/frame-size` | Los objetos incrustados no giran ni se voltean, y las flechas no llevan texto: el archivo no puede guardarlo | deckcraft |
| `fix/slide-number-text` | El número de una diapositiva y el de su página de notas: al mover diapositivas se guardaba el que tenían antes. PowerPoint y LibreOffice lo recalculan; quien solo lee el texto, no | craft-libs, y deckcraft con `fix/compare-pptx` |
| `fix/repeated-slide-in-show` | Una selección de diapositivas que repite alguna: al presentarla volvía a la primera de las repetidas y no llegaba al final | deckcraft |
| `fix/mac-pdf-pictures` | La copia en PDF que PowerPoint para Mac guarda de algunas imágenes: se perdía sin aviso | craft-libs, y después deckcraft |
| no se propone: craft-libs 11044, de otra persona | Los identificadores de creación de diapositivas, diseños, patrones y objetos | craft-libs y deckcraft |
| espera a craft-libs 12957 | Un SmartArt sin dibujo en el archivo se recoloca al cambiar de tamaño, en vez de verse estirado hasta volver a abrirlo | deckcraft |
| `fix/pptx-diagram-data` | Los datos de un SmartArt con dibujo, que se escribían solo con el texto: formato, medidas puestas a mano y enlaces | craft-libs, y después deckcraft |
| `fix/picture-emoji` | Los emojis en color cuando la letra del sistema los trae como imágenes (la de casi todo Linux y la de Mac): salían de un solo color. Solo se leen del disco los que aparecen. En Mac, además, «✔» salía como un recuadro si antes había un emoji | deckcraft |
| espera a craft-libs 12957 | Editar los elementos de un SmartArt (`outline.rs`), y dibujarlo mejor: el estilo elegido a mano para una forma, la sangría de las viñetas, la flecha que rodea un ciclo y las casillas que se ensanchan para su texto | craft-libs |
| `fix/closed-pictures` | Las imágenes de una presentación cerrada se quedaban en memoria hasta cerrar la app | deckcraft |
| `fix/ppt-notes` | Las notas de un .ppt cuya página lleva el número de diapositiva copiado: se leía el número en su lugar, y al guardar como .pptx se perdían | deckcraft |
| `fix/typing-format` | La negrita, el tamaño, el color o la letra elegidos sin seleccionar nada, junto a una palabra: no hacían nada, y ahora son para lo que se escriba a continuación | deckcraft |
| `fix/pptx-stretched-diagram` | Lo que un SmartArt lleva girado se deformaba al guardar si se había estirado | craft-libs |
| `fix/ungroup-stretched` | Lo mismo al desagrupar un grupo estirado | deckcraft |
| `fix/typing-in-field` | Un número de diapositiva o una fecha son una sola pieza: escribir dentro los partía, y borrar una parte dejaba el resto | deckcraft |
| `fix/ppt-properties` | El título, el autor y las fechas de un .ppt, que no se leían: al guardar como .pptx se perdían | deckcraft |
| `fix/ppt-comments` | Los comentarios de un .ppt: no se leían, y al guardar como .pptx se perdían | deckcraft |
| `fix/ppt-transitions` | Las transiciones de un .ppt y el paso automático de sus diapositivas, que no se leían | deckcraft |
| `fix/ppt-connectors` | Las líneas de un .ppt siguen unidas a sus formas; se guardaban sueltas | deckcraft |
| `fix/ppt-shows` | Cómo se presenta un .ppt (en bucle, en un quiosco, sin tiempos, solo unas diapositivas) y sus selecciones | deckcraft |
| `fix/ppt-tables` | Las tablas de un .ppt, que llegaban como un grupo de rectángulos y líneas | deckcraft |
| `fix/ppt-embedded` | Los objetos incrustados de un `.ppt` (hojas de cálculo, documentos) conservan sus datos, y no solo su imagen. | deckcraft |
| `fix/ppt-fonts` | Las letras incrustadas en un `.ppt`, que se perdían al guardarlo como `.pptx` | deckcraft |
| `fix/embedded-fonts-scope` | Las letras que trae una presentación solo valen para ella y se liberan al cerrarla; antes se quedaban para todas. Las que no permiten ir incrustadas no se usan para dibujar. | deckcraft |
| no se propone hasta que decidan sobre `crates/ppt` (deckcraft 2399) | Las imágenes PICT de un `.ppt`, del Mac antiguo, se conservan al guardar. Y el borde doble o de guiones de un objeto incrustado | deckcraft |
| 87 (craft-libs) y 89 (deckcraft, espera a la 88) | Las imágenes PICT se dibujan, en `.ppt` y en `.pptx`, con los signos de sus fórmulas | deckcraft |
| 88 | Los paréntesis, corchetes y llaves altos de las fórmulas guardadas como imagen WMF, EMF o PICT: salían como puntos | deckcraft |
| espera a craft-libs 4280 y 2890 | Las animaciones de un `.ppt`, que se perdían enteras | deckcraft |
| espera a la propuesta 65 y a craft-libs 4280 y 2890 | Los sonidos y los vídeos de un `.ppt`, que se quedaban en su imagen | deckcraft |
| `perf/shrink-pictures` | Las fotos grandes se reducen por filas antes de dibujarlas: más deprisa y con los mismos píxeles | deckcraft |
| `perf/read-slides-once` | Al abrir, cada diapositiva se lee y se copia una sola vez | deckcraft |
| no se propone: los autores solo dan una de esas pasadas | Al abrir, las partes sin contenido alternativo no se recorren buscándolo | craft-libs |
| `fix/shrunk-text-size` | El texto que se encoge para caber guardaba su tamaño redondeado hacia arriba: al volver a abrir podía saltar de línea en otro sitio | deckcraft |
| `fix/layout-animations` | Al cambiar de diseño o quitar la fecha, el pie o el número, el hueco que se quita dejaba su animación: al presentar pedía un clic que no hacía nada | deckcraft |
| `petal-dibujo` (sin proponer) | Las letras de Windows que no están instaladas (Verdana, Arial Black, Tahoma…) se dibujaban todas con la de Calibri, más estrecha: ahora, con una parecida y ocupando lo mismo | deckcraft |
| `petal-tintas` (sin proponer: deckcraft 2403, abierta por otra persona, trata esas mismas fotos) | Las fotos preparadas para imprenta (JPEG con las cuatro tintas) salían con colores chillones: ahora siguen el perfil de color que traen, como en PowerPoint | deckcraft |
| `fix/circle-gradient-focus` | Los fondos con un degradado circular que nace fuera de la diapositiva, como los de muchos temas de Office, salían oscuros por los bordes y claros en medio | deckcraft |
| `fix/saturation-past-full` | Los colores de tema a los que se sube la saturación se quedaban en el tope y salían apagados y con otro tono: PowerPoint sigue, y corta cada canal | craft-libs |
| `fix/wordart-effects` | Los títulos de WordArt con forma (ondulados, en arco, estirados) salían sin sombra, sin resplandor y con un solo color en vez del degradado | deckcraft |
| `petal-sombras` (sin proponer: la parte de craft-libs ya está en su `main`, 87ba4358; la de deckcraft espera a que suban de revisión) | Un texto que dice que no lleva sombra tomaba la de su diseño, y al guardar se perdía ese «sin sombra» | los dos |
| ya en `fix/ppt-tables` | Las tablas de un .ppt: un grupo con algo que una tabla no puede llevar sigue siendo un grupo | deckcraft |
| ya en `fix/compare-pptx`, salvo el número de la imagen | Comparar: cambiar la imagen con la que se muestra un objeto incrustado es un cambio; el número que esa imagen recibe al guardar, no | deckcraft |
| ya en `fix/text-shown-limit` | El límite del texto que se dibuja cuenta también las tablas, las sombras, los campos y el texto que se encoge | deckcraft |
| ya en la propuesta de los campos (3447) | Un campo (fecha, número) se corta, se sustituye y se escribe a su lado entero, también con los métodos de entrada | deckcraft |
| sin proponer todavía (rama `petal-beta10`) | Una diapositiva con una tabla o un SmartArt cuyo texto o dibujo lleva sombra o resplandor ya no sale en blanco al editarla. Y dos tabuladores seguidos cuentan siempre como dos | deckcraft |

Qué se puede proponer ya y qué coincide con propuestas de otras personas está en los issues 11 a
17 de este repositorio.

Las diferencias de cada propuesta están en `craft-pptx/` y `deckcraft/`, sobre las ramas
principales del 29/12/2026. En Petal hace el papel de `fix/theme-window-colour`
`vendor/craft-pptx/src/theme_sys.rs`, que no se propone.

Pendiente de proponer cuando acepten `fix/pptx-chart-workbook`: que las órdenes de gráficos de
`deckcraft-engine` no borren `raw`. Hoy, al cambiar solo el título, la hoja de datos se escribe
de nuevo con los números del gráfico y se pierden las demás hojas del libro original.

## Probar

```
cargo test --manifest-path vendor/craft-pptx/Cargo.toml
cargo test --manifest-path vendor/craft-drawingml/Cargo.toml --lib
```

## Retirar un arreglo

Cuando los autores lo acepten, sube la revisión de `craft-libs` y de `deckcraft`, vuelve a copiar
`crates/pptx` y `crates/drawingml` y aplica solo los que falten; en deckcraft, rehaz la rama `petal` con los suyos. Con
todos aceptados, borra `vendor` y sus `[patch]` y vuelve a apuntar a storytold/deckcraft.

## Lo que aún cambia al guardar

- Fondo y borde de algunas ecuaciones incrustadas (objetos OLE).
- La posición del texto en el dibujo de algún SmartArt y el espaciado de algún texto que se ajusta solo.
- Las iniciales y la fecha de un comentario que no las tenía.
- Los sonidos WAV incrustados a la manera antigua pasan a guardarse como los de ahora.
- Los identificadores de creación de las páginas de notas y de las filas y columnas de las tablas. PowerPoint los vuelve a crear.
- El nombre del sonido de una transición, y las miniaturas y los datos de impresora del archivo.

Con las 5.359 presentaciones .pptx de prueba, `src/losses.rs` solo encuentra pérdidas en 13: macros,
firmas y archivos hechos a propósito para probar otros programas. Las 2.103 .ppt se abren y se guardan.
