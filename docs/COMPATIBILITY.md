# What Petal keeps and what it can’t edit yet

For the 0.1 series. [En español](#qué-conserva-petal-y-qué-no-se-puede-editar-todavía).

Petal opens `.pptx`, `.potx`, `.ppsx`, `.pptm` and the older `.ppt`, `.pot` and `.pps`. It saves as `.pptx`, `.potx` and `.ppsx`.

When you open a presentation, Petal compares it with what it would write in its place. If a part would be lost, it tells you before saving and offers to save a copy.

## You can edit

Text and its formatting, pictures, shapes, tables, charts and their data, comments, speaker notes, layouts, backgrounds, themes, transitions and animations.

## Petal keeps it, but you can’t edit it yet

- SmartArt, equations, ink, 3D models and objects from other programs, such as an Excel sheet. You can move and resize them.
- The newest kinds of chart, such as waterfall, funnel and treemap, and charts that mix bars with points.
- Links, sections, custom shows, and the slide size.
- Slide masters and the headers and footers of the whole presentation.
- The start and end points of videos and sounds. They play as the file says.

## Petal doesn’t keep it

Petal warns you about these:

- **Macros.** A presentation with macros is saved without them.
- **Digital signatures.** Any change makes them invalid.

It doesn’t warn you about these, because the slides look the same in Petal:

- The PDF copy of some pictures pasted in PowerPoint for Mac. The picture stays, but it may look less sharp there. [We want to fix it](https://github.com/frandavid100/petal/issues/73).
- Internal identifiers, the file’s thumbnail and its printer settings.

## Older presentations (.ppt)

They are always saved as a new file, so the original stays as it was. Some old Mac pictures (PICT), the shadow of WordArt and 3D effects don’t show. Rare shapes may look slightly different.

## Looks a bit different

Petal draws slides with its own engine. Text that shrinks to fit, 3D charts and some SmartArt may not match PowerPoint exactly. Without the fonts a file uses, Petal shows similar ones.

## Not tested yet

Nobody has checked the results in Microsoft PowerPoint, printed on paper, or used a real projector. The versions for Windows and Mac have only passed automatic checks. If something goes wrong, [tell us](https://github.com/frandavid100/petal/issues/new/choose).

---

# Qué conserva Petal y qué no se puede editar todavía

Para la serie 0.1.

Petal abre `.pptx`, `.potx`, `.ppsx`, `.pptm` y los antiguos `.ppt`, `.pot` y `.pps`. Guarda en `.pptx`, `.potx` y `.ppsx`.

Al abrir una presentación, Petal la compara con lo que escribiría en su lugar. Si se perdiera alguna parte, te lo dice antes de guardar y te ofrece guardar una copia.

## Se puede editar

El texto y su formato, las imágenes, las formas, las tablas, los gráficos y sus datos, los comentarios, las notas del orador, los diseños, los fondos, los temas, las transiciones y las animaciones.

## Petal lo conserva, pero no se puede editar todavía

- SmartArt, ecuaciones, dibujos a mano, modelos 3D y objetos de otros programas, como una hoja de Excel. Puedes moverlos y cambiar su tamaño.
- Los tipos de gráfico más nuevos, como cascada, embudo y rectángulos, y los que mezclan barras con puntos.
- Los enlaces, las secciones, las presentaciones personalizadas y el tamaño de las diapositivas.
- Los patrones de diapositivas y los encabezados y pies de toda la presentación.
- El principio y el final de los vídeos y sonidos. Se reproducen como dice el archivo.

## Petal no lo conserva

De esto te avisa:

- **Macros.** Una presentación con macros se guarda sin ellas.
- **Firmas digitales.** Cualquier cambio las invalida.

De esto no te avisa, porque las diapositivas se ven igual en Petal:

- La copia en PDF de algunas imágenes pegadas en PowerPoint para Mac. La imagen sigue, pero allí puede verse menos nítida. [Queremos corregirlo](https://github.com/frandavid100/petal/issues/73).
- Los identificadores internos, la miniatura del archivo y los datos de la impresora.

## Presentaciones antiguas (.ppt)

Se guardan siempre en un archivo nuevo, así que el original queda como estaba. No se ven algunas imágenes antiguas de Mac (PICT), la sombra de WordArt ni los efectos 3D. Alguna forma poco corriente puede verse algo distinta.

## Puede verse algo distinto

Petal dibuja las diapositivas con su propio motor. El texto que se encoge para caber, los gráficos 3D y algún SmartArt pueden no coincidir del todo con PowerPoint. Si te faltan los tipos de letra de un archivo, Petal usa otros parecidos.

## Sin probar todavía

Nadie ha comprobado los resultados en Microsoft PowerPoint, ni ha impreso en papel, ni ha usado un proyector de verdad. Las versiones para Windows y Mac solo han pasado pruebas automáticas. Si algo falla, [cuéntanoslo](https://github.com/frandavid100/petal/issues/new/choose).
