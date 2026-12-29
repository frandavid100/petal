# Arreglos propios del motor

DeckCraft lee y escribe los PPTX con `craft-pptx`, una pieza de
[craft-libs](https://github.com/storytold/craft-libs). `vendor/craft-pptx` es su copia en la
revisión `c7f3ca30` con los arreglos de esta tabla. Todos evitan que se pierda contenido al
guardar una presentación abierta.

| Rama de la propuesta | Qué conserva | Se propone a |
| --- | --- | --- |
| `fix/pptx-object-parts` | Los SmartArt con imágenes o enlaces y los objetos vinculados a otro archivo | craft-libs |
| `fix/pptx-chart-workbook` | La hoja de datos al editar un gráfico | craft-libs |
| `fix/pptx-chart-theme` | Los colores propios de un gráfico (va encima de la anterior) | craft-libs |
| `fix/pptx-chart-link-apostrophe` | Las hojas de datos enlazadas cuyo nombre lleva apóstrofo | craft-libs |
| `fix/pptx-app-version` | La marca de PowerPoint 2007: LibreOffice lee sus gráficos según ella | craft-libs |
| `fix/theme-window-colour` | El blanco y el negro del sistema: no los de la última pantalla que guardó | craft-libs |
| `fix/theme-system-colours` | Los colores del sistema del tema, sin fijarlos | deckcraft |

Las diferencias de cada propuesta están en `craft-pptx/`, sobre las ramas principales del
29/12/2026. Las dos últimas tocan piezas que aquí no copiamos (`craft-drawingml` y
`deckcraft-model`): en Petal hace su papel `vendor/craft-pptx/src/theme_sys.rs`, que no se propone.

Pendiente de proponer cuando acepten `fix/pptx-chart-workbook`: que las órdenes de gráficos de
`deckcraft-engine` no borren `raw`. Hoy, al cambiar solo el título, la hoja de datos se escribe
de nuevo con los números del gráfico y se pierden las demás hojas del libro original.

## Probar

```
cargo test --manifest-path vendor/craft-pptx/Cargo.toml
```

## Retirar un arreglo

Cuando los autores lo acepten, sube la revisión de `craft-libs` y de `deckcraft`, vuelve a copiar
`crates/pptx` y aplica solo los que falten. Con todos aceptados, borra `vendor/craft-pptx` y el
`[patch]` de `Cargo.toml`.

## Lo que aún cambia al guardar

- Fondo y borde de algunas ecuaciones incrustadas (objetos OLE).
- La posición del texto en el dibujo de algún SmartArt y el espaciado de algún texto que se ajusta solo.
- Los marcadores de las páginas de notas.
- 6 de 1.177 gráficos, en 3 archivos, se escriben de nuevo aunque no se toquen.
