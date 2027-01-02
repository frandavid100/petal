//! Los bordes y los estilos de una tabla. Un borde es de la celda y manda sobre el estilo de la
//! tabla, que no se toca: las órdenes del motor ponen la línea negra y de un punto si solo se
//! cambia su grosor o su color, y se saltan el lado derecho y el de abajo de las celdas combinadas.
use std::collections::BTreeSet;

use deckcraft_engine::{
    DocState,
    cmd::table::cell_block,
    model::{
        ColorRef, Fill, Line, Rgba, SchemeSlot, ShapeId, ShapeKind, Table, find_shape_mut,
        resolve::Ctx,
        table::{
            TableBorder, TablePart, TablePartStyle, TableStyleDef, builtin_style, file_style_id,
            table_styles,
        },
    },
    shapes_mut,
};
use serde_json::Value;

use crate::{colors, engine, t};

/// Los bordes que se cambian a la vez.
pub const EDGES: [&str; 5] = ["all", "outside", "inside", "top", "bottom"];

/// Los estilos sin color, con y sin cuadrícula.
const PLAIN: [&str; 2] = [
    "{2D5ABB26-0587-4C30-8999-92F81FD0307C}",
    "{5940675A-B579-460E-94D1-54222C63F5DA}",
];
/// Una fila por aspecto y una columna por color: el del texto y los seis énfasis. Son estilos de
/// PowerPoint (Claro 1, Claro 3, Medio 1 y Medio 2), con su identificador: el archivo los nombra y
/// cada programa los dibuja con los colores del tema.
const COLOURED: [[&str; 7]; 4] = [
    [
        "{9D7B26C5-4107-4FEC-AEDC-1716B250A1EF}",
        "{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}",
        "{0E3FDE45-AF77-4B5C-9715-49D594BDF05E}",
        "{C083E6E3-FA7D-4D7B-A595-EF9225AFEA82}",
        "{D27102A9-8310-4765-A935-A1911B00CA55}",
        "{5FD0F851-EC5A-4D38-B0AD-8093EC10F338}",
        "{68D230F3-CF80-4859-8CE7-A43EE81993B5}",
    ],
    [
        "{616DA210-FB5B-4158-B5E0-FEB733F419BA}",
        "{BC89EF96-8CEA-46FF-86C4-4CE0E7609802}",
        "{5DA37D80-6434-44D0-A028-1B22A696006F}",
        "{8799B23B-EC83-4686-B30A-512413B5E67A}",
        "{ED083AE6-46FA-4A59-8FB0-9F97EB10719F}",
        "{BDBED569-4797-4DF1-A0F4-6AAB3CD982D8}",
        "{E8B1032C-EA38-4F05-BA0D-38AFFFC7BED3}",
    ],
    [
        "{793D81CF-94F2-401A-BA57-92F5A7B2D0C5}",
        "{B301B821-A1FF-4177-AEE7-76D212191A09}",
        "{9DCAF9ED-07DC-4A11-8D7F-57B35C25682E}",
        "{1FECB4D8-DB02-4DC6-A0A2-4F2EBAE1DC90}",
        "{1E171933-4619-4E11-9A3F-F7608DF75F80}",
        "{FABFCF23-3B69-468F-B69F-88F6DE6A72F2}",
        "{10A1B5D5-9B99-4C35-A422-299274C87663}",
    ],
    [
        "{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}",
        "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}",
        "{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}",
        "{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}",
        "{00A15C55-8517-42AA-B614-E9B94910E393}",
        "{7DF18680-E054-41AD-8BC1-D1AEF772440D}",
        "{93296810-A885-4BE3-A3E7-6D5BEEA58F35}",
    ],
];

const LEFT: usize = 0;
const RIGHT: usize = 1;
const TOP: usize = 2;
const BOTTOM: usize = 3;

type Cell = (usize, usize);
/// Una celda y uno de sus lados.
type Side = (usize, usize, usize);

/// La tabla elegida y las celdas que se cambian: las elegidas, la del cursor o todas.
fn chosen(doc: &DocState) -> Option<(ShapeId, &Table, (Cell, Cell))> {
    let text = doc.selection.text.as_ref().filter(|t| !t.notes);
    let id = text
        .map(|t| t.shape)
        .or_else(|| doc.selection.shapes.first().copied())?;
    let ShapeKind::Table(table) = &doc.shape(id)?.kind else {
        return None;
    };
    let cells = doc.selection.cells.filter(|c| c.0 == id);
    let (from, to) = match (cells, text.and_then(|t| t.cell)) {
        (Some((_, from, to)), _) => (from, to),
        (None, Some(cell)) => (cell, cell),
        (None, None) => (
            (0, 0),
            (
                table.n_rows().saturating_sub(1),
                table.n_cols().saturating_sub(1),
            ),
        ),
    };
    let (a, b) = cell_block(table, from, to);
    let block = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
    Some((id, table, block))
}

/// Para cada hueco de la cuadrícula, la celda que lo ocupa.
fn owners(table: &Table) -> Vec<Vec<Cell>> {
    let (rows, cols) = (table.n_rows(), table.n_cols());
    let mut owners: Vec<Vec<Cell>> = (0..rows)
        .map(|r| (0..cols).map(|c| (r, c)).collect())
        .collect();
    for (r, row) in table.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate().take(cols) {
            if cell.is_covered() || (cell.row_span < 2 && cell.grid_span < 2) {
                continue;
            }
            let down = r.saturating_add(cell.row_span as usize).clamp(r + 1, rows);
            let right = c.saturating_add(cell.grid_span as usize).clamp(c + 1, cols);
            for line in &mut owners[r..down] {
                line[c..right].fill((r, c));
            }
        }
    }
    owners
}

/// Cada borde de los pedidos: los lados de las celdas que lo comparten, primero el de dentro. El de
/// una celda combinada se apunta en ella y en las que tapa, como hace PowerPoint.
fn borders(table: &Table, (from, to): (Cell, Cell), which: &str) -> Vec<Vec<Side>> {
    let owners = owners(table);
    let (rows, cols) = (table.n_rows(), table.n_cols());
    let mut all = vec![];
    for r in from.0..=to.0.min(rows.saturating_sub(1)) {
        for c in from.1..=to.1.min(cols.saturating_sub(1)) {
            for side in [LEFT, RIGHT, TOP, BOTTOM] {
                let (outer, beyond, facing) = match side {
                    LEFT => (c == from.1, c.checked_sub(1).map(|c| (r, c)), RIGHT),
                    RIGHT => (c == to.1, Some((r, c + 1)).filter(|n| n.1 < cols), LEFT),
                    TOP => (r == from.0, r.checked_sub(1).map(|r| (r, c)), BOTTOM),
                    _ => (r == to.0, Some((r + 1, c)).filter(|n| n.0 < rows), TOP),
                };
                let wanted = match which {
                    "all" => true,
                    "outside" => outer,
                    "inside" => !outer,
                    "top" => outer && side == TOP,
                    "bottom" => outer && side == BOTTOM,
                    _ => false,
                };
                let own = owners[r][c];
                if !wanted || beyond.is_some_and(|n| owners[n.0][n.1] == own) {
                    continue;
                }
                let mut sides = vec![(own.0, own.1, side), (r, c, side)];
                if let Some((r, c)) = beyond {
                    let owner = owners[r][c];
                    // Una celda combinada que sigue más allá de lo elegido conserva su lado entero.
                    let inside = match table.cell(owner.0, owner.1) {
                        Some(cell) if side == LEFT || side == RIGHT => {
                            owner.0 >= from.0
                                && owner.0 + (cell.row_span.max(1) as usize) <= to.0 + 1
                        }
                        Some(cell) => {
                            owner.1 >= from.1
                                && owner.1 + (cell.grid_span.max(1) as usize) <= to.1 + 1
                        }
                        None => false,
                    };
                    if inside {
                        sides.push((owner.0, owner.1, facing));
                    }
                    sides.push((r, c, facing));
                }
                sides.dedup();
                all.push(sides);
            }
        }
    }
    all
}

/// El estilo con ese identificador: como lo define el archivo o, si no lo hace, como es en PowerPoint.
fn definition<'a>(ctx: &'a Ctx, style: &str) -> Option<&'a TableStyleDef> {
    let find = |id: &str| {
        let mut styles = ctx.pres.table_styles.iter();
        styles.find(|d| d.id.eq_ignore_ascii_case(id))
    };
    let id = file_style_id(style);
    find(style)
        .or_else(|| find(&id))
        .or_else(|| builtin_style(&id))
}

/// Las partes del estilo que tocan a una celda, de menos a más fuerte, y qué borde de cada una le
/// toca a cada lado: los de la parte son izquierdo, derecho, superior, inferior y los de dentro.
fn parts<'a>(
    style: &'a TableStyleDef,
    table: &Table,
    (r, c): Cell,
) -> Vec<(&'a TablePartStyle, [usize; 4])> {
    let (last_r, last_c) = (
        table.n_rows().saturating_sub(1),
        table.n_cols().saturating_sub(1),
    );
    let span = table.cell(r, c).map_or((1, 1), |cell| {
        (
            cell.row_span.max(1) as usize,
            cell.grid_span.max(1) as usize,
        )
    });
    let (r1, c1) = (
        (r.saturating_add(span.0) - 1).min(last_r),
        (c.saturating_add(span.1) - 1).min(last_c),
    );
    let header = table.first_row && r == 0;
    let total = table.last_row && r1 == last_r && last_r > 0;
    let first = table.first_col && c == 0;
    let last = table.last_col && c1 == last_c && last_c > 0;
    let band_r = table.band_row && !header && !total;
    let band_c = table.band_col && !first && !last;
    let even_r = r.saturating_sub(usize::from(table.first_row)) % 2 == 0;
    let even_c = c.saturating_sub(usize::from(table.first_col)) % 2 == 0;
    TablePart::ALL
        .into_iter()
        .filter_map(|part| {
            let (on, (top, bottom, left, right)) = match part {
                TablePart::WholeTbl => (true, (0, last_r, 0, last_c)),
                TablePart::Band1H => (band_r && even_r, (r, r1, 0, last_c)),
                TablePart::Band2H => (band_r && !even_r, (r, r1, 0, last_c)),
                TablePart::Band1V => (band_c && even_c, (0, last_r, c, c1)),
                TablePart::Band2V => (band_c && !even_c, (0, last_r, c, c1)),
                TablePart::LastCol => (last, (0, last_r, c, last_c)),
                TablePart::FirstCol => (first, (0, last_r, 0, c1)),
                TablePart::LastRow => (total, (r, last_r, 0, last_c)),
                TablePart::FirstRow => (header, (0, r1, 0, last_c)),
                TablePart::SeCell => (total && last, (r, r1, c, c1)),
                TablePart::SwCell => (total && first, (r, r1, c, c1)),
                TablePart::NeCell => (header && last, (r, r1, c, c1)),
                TablePart::NwCell => (header && first, (r, r1, c, c1)),
            };
            let sides = [
                if c == left { 0 } else { 5 },
                if c1 == right { 1 } else { 5 },
                if r == top { 2 } else { 4 },
                if r1 == bottom { 3 } else { 4 },
            ];
            on.then(|| style.part(part)).flatten().map(|p| (p, sides))
        })
        .collect()
}

/// La línea que el estilo pone en un lado de una celda.
fn style_line(ctx: &Ctx, style: &TableStyleDef, table: &Table, (r, c, side): Side) -> Option<Line> {
    let border = parts(style, table, (r, c))
        .into_iter()
        .rev()
        .find_map(|(part, sides)| part.borders[sides[side]].as_ref())?;
    match border {
        TableBorder::Line { line } => Some(line.clone()),
        TableBorder::Ref { idx: 0, .. } => Some(Line::none()),
        TableBorder::Ref { idx, color } => {
            let lines = &ctx.master.theme.format.lines;
            let line = lines.get(*idx as usize - 1).cloned().unwrap_or_default();
            Some(Line {
                fill: Some(Fill::solid(color.clone())),
                ..line
            })
        }
    }
}

fn seen(line: &Line) -> bool {
    line.fill.as_ref().is_some_and(|fill| !fill.is_none())
}

/// La línea que se ve en un borde, si se ve alguna.
fn visible(
    ctx: &Ctx,
    style: Option<&TableStyleDef>,
    table: &Table,
    sides: &[Side],
) -> Option<Line> {
    let own = |side: &Side| table.cell(side.0, side.1)?.borders[side.2].clone();
    let mut set = sides.iter().filter_map(own).peekable();
    if set.peek().is_some() {
        return set.find(seen);
    }
    let mut lines = sides
        .iter()
        .filter_map(|side| style_line(ctx, style?, table, *side));
    lines.find(seen)
}

/// Lo que tienen en común los bordes pedidos: el color, si es de la paleta, y el grosor.
pub fn current(doc: &DocState, which: &str) -> (Option<posy_ui::Color>, Option<f64>) {
    let look = || {
        let ctx = Ctx::for_slide(&doc.doc, doc.doc.slides.get(doc.selection.slide)?)?;
        let (_, table, block) = chosen(doc)?;
        let style = definition(&ctx, &table.style);
        let mut lines = borders(table, block, which)
            .into_iter()
            .map(|sides| visible(&ctx, style, table, &sides));
        let first = lines.next()?;
        let paint = |line: &Option<Line>| line.as_ref().and_then(|l| l.fill.clone());
        let width = |line: &Option<Line>| line.as_ref().map(|l| l.width.unwrap_or(1.0));
        let (mut same_paint, mut same_width) = (true, true);
        for line in lines {
            same_paint &= paint(&line) == paint(&first);
            same_width &= width(&line) == width(&first);
        }
        let color = same_paint
            .then(|| colors::paint(&paint(&first).unwrap_or(Fill::None), None))
            .flatten();
        Some((color, width(&first).filter(|_| same_width)))
    };
    look().unwrap_or_default()
}

/// Cambia el color, el grosor o la existencia de unos bordes, y deja lo demás como se veía.
/// `{which, color | width | none}`
pub fn set_borders(uid: u64, params: &Value) -> Result<(), String> {
    let which = params["which"].as_str().unwrap_or("all");
    let color = params["color"].as_str().and_then(colors::parse);
    let width = params["width"].as_f64();
    let none = params["none"] == true;
    if !none && color.is_none() && width.is_none() {
        return Err("table.borders: nothing to set".into());
    }
    let plan = engine::read(uid, |doc| {
        let ctx = Ctx::for_slide(&doc.doc, doc.doc.slides.get(doc.selection.slide)?)?;
        let (id, table, block) = chosen(doc)?;
        let style = definition(&ctx, &table.style);
        let change = |sides: Vec<Side>| {
            let line = if none {
                Line::none()
            } else {
                let ink = || Line::solid(ColorRef::scheme(SchemeSlot::Tx1), 1.0);
                let mut line = visible(&ctx, style, table, &sides).unwrap_or_else(ink);
                if let Some(color) = &color {
                    line.fill = Some(Fill::solid(color.clone()));
                }
                // Sin grosor escrito, cada programa pondría el suyo.
                line.width = width.or(line.width).or(Some(1.0));
                line
            };
            (sides, line)
        };
        let plan: Vec<_> = borders(table, block, which)
            .into_iter()
            .map(change)
            .collect();
        Some((id, plan))
    });
    let (id, plan) = plan
        .flatten()
        .ok_or("table.borders: no table is selected")?;
    edit(uid, id, "Borders", |table| {
        for (sides, line) in plan {
            for (r, c, side) in sides {
                if let Some(cell) = table.cell_mut(r, c) {
                    cell.borders[side] = Some(line.clone());
                }
            }
        }
    });
    Ok(())
}

/// `{style}` cambia el estilo; `{clear: true}` quita de las celdas el relleno, los bordes y el color de
/// la letra puestos a mano, que lo tapan.
pub fn set_style(uid: u64, params: &Value) -> Result<(), String> {
    let id = engine::read(uid, |doc| chosen(doc).map(|(id, ..)| id)).flatten();
    let id = id.ok_or("table.style: no table is selected")?;
    if params["clear"] == true {
        edit(uid, id, "Clear Table", |table| {
            for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                cell.fill = None;
                cell.borders = Default::default();
                (cell.diag_down, cell.diag_up) = (None, None);
                // El color de la letra va con el del relleno: un encabezado blanco no se leería.
                for paragraph in &mut cell.text.paragraphs {
                    paragraph.end_props.fill = None;
                    paragraph.runs.iter_mut().for_each(|r| r.props.fill = None);
                }
            }
        });
        return Ok(());
    }
    let style = params["style"]
        .as_str()
        .ok_or("table.style: missing `style`")?;
    // Con el nombre que el motor le da al abrir el archivo, si es de los que conoce.
    let known = table_styles()
        .into_iter()
        .find(|(name, _)| file_style_id(name).eq_ignore_ascii_case(style));
    let style = known.map_or(style.to_owned(), |(name, _)| name);
    edit(uid, id, "Table Styles", |table| table.style = style);
    Ok(())
}

fn edit(uid: u64, id: ShapeId, label: &str, change: impl FnOnce(&mut Table)) {
    engine::edit(uid, label, |doc, selection| {
        if let Some(shape) = shapes_mut(doc, selection).and_then(|v| find_shape_mut(v, id))
            && let ShapeKind::Table(table) = &mut shape.kind
        {
            change(table);
        }
    });
}

/// ¿Tiene la tabla elegida rellenos o bordes puestos a mano?
pub fn has_own(doc: &DocState) -> bool {
    chosen(doc).is_some_and(|(_, table, _)| {
        table.rows.iter().flat_map(|row| &row.cells).any(|cell| {
            cell.fill.is_some()
                || cell.borders.iter().any(Option::is_some)
                || cell.diag_down.is_some()
                || cell.diag_up.is_some()
        })
    })
}

/// El estilo de la tabla elegida, con su identificador en el archivo.
pub fn style(doc: &DocState) -> Option<String> {
    Some(file_style_id(&chosen(doc)?.1.style).to_ascii_uppercase())
}

/// Los que se ofrecen siempre, con su nombre: los dos sin color y después los de cada color.
pub fn styles() -> Vec<(&'static str, String)> {
    let mut all = vec![
        (PLAIN[0], t!("No Style").to_owned()),
        (PLAIN[1], t!("Grid Only").to_owned()),
    ];
    let looks = [
        t!("Lines"),
        t!("Grid"),
        t!("Header and Border"),
        t!("Bands"),
    ];
    for (ids, look) in COLOURED.iter().zip(looks) {
        for (i, id) in ids.iter().enumerate() {
            let color = match i {
                0 => t!("Text Color").to_lowercase(),
                i => format!("{} {i}", t!("accent")),
            };
            all.push((*id, format!("{look}, {color}")));
        }
    }
    all
}

/// Los demás que trae el archivo, para poder volver a ellos.
pub fn file_styles(doc: &DocState) -> Vec<(String, String)> {
    let offered: BTreeSet<&str> = PLAIN
        .iter()
        .chain(COLOURED.iter().flatten())
        .copied()
        .collect();
    let mut all: Vec<(String, String)> = vec![];
    for style in &doc.doc.table_styles {
        let id = style.id.to_ascii_uppercase();
        if !offered.contains(id.as_str()) && !all.iter().any(|(seen, _)| *seen == id) {
            all.push((id, style.name.clone()));
        }
    }
    all
}

/// Cómo se ve una tabla pequeña con ese estilo, para su muestra.
pub struct Sample {
    /// El relleno de cada celda, por filas.
    pub fills: Vec<Option<Rgba>>,
    /// Cada línea: de dónde a dónde, en celdas, con su color y su grosor.
    pub lines: Vec<([f64; 4], Rgba, f64)>,
    /// El color del texto de cada celda.
    pub ink: Vec<Rgba>,
}

pub const SAMPLE: (usize, usize) = (4, 3);

pub fn sample(doc: &DocState, id: &str) -> Option<Sample> {
    let ctx = Ctx::for_slide(&doc.doc, doc.doc.slides.get(doc.selection.slide)?)?;
    let style = definition(&ctx, id)?;
    let mut table = Table::new(SAMPLE.0, SAMPLE.1, 30.0, 10.0);
    // Con las mismas filas y columnas destacadas que la tabla elegida.
    if let Some((_, chosen, _)) = chosen(doc) {
        table.first_row = chosen.first_row;
        table.band_row = chosen.band_row;
        table.first_col = chosen.first_col;
        table.last_col = chosen.last_col;
        table.last_row = chosen.last_row;
        table.band_col = chosen.band_col;
    }
    let paint = |fill: &Fill| match fill {
        Fill::Solid { color } => Some(ctx.color(color, None)),
        Fill::Gradient(g) => g.stops.first().map(|s| ctx.color(&s.color, None)),
        _ => None,
    };
    let mut out = Sample {
        fills: vec![],
        lines: vec![],
        ink: vec![],
    };
    for r in 0..SAMPLE.0 {
        for c in 0..SAMPLE.1 {
            let parts = parts(style, &table, (r, c));
            let mut fill = None;
            let mut ink = ctx.color(&ColorRef::scheme(SchemeSlot::Tx1), None);
            for (part, _) in &parts {
                match (&part.fill_ref, &part.fill) {
                    (Some((0, _)), _) => fill = None,
                    (Some((_, color)), _) => fill = Some(ctx.color(color, None)),
                    (None, Some(own)) => fill = paint(own),
                    _ => {}
                }
                if let Some(color) = &part.text_color {
                    ink = ctx.color(color, None);
                }
            }
            out.fills.push(fill);
            out.ink.push(ink);
            let (x, y) = (c as f64, r as f64);
            for (side, ends) in [
                (LEFT, [x, y, x, y + 1.0]),
                (RIGHT, [x + 1.0, y, x + 1.0, y + 1.0]),
                (TOP, [x, y, x + 1.0, y]),
                (BOTTOM, [x, y + 1.0, x + 1.0, y + 1.0]),
            ] {
                let line = style_line(&ctx, style, &table, (r, c, side)).filter(seen);
                if let Some(line) = line
                    && let Some(color) = line.fill.as_ref().and_then(paint)
                {
                    out.lines.push((ends, color, line.width.unwrap_or(1.0)));
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
