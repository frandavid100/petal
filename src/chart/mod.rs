//! Gráficos: insertarlos y cambiar sus datos, su tipo y sus partes.
//!
//! Las órdenes de gráficos del motor escriben el gráfico de nuevo con lo que entienden de él, y lo
//! demás se pierde. Aquí se cambia el XML original y se le da al motor el resultado, que guarda
//! tal cual mientras nadie lo toque.
mod actions;
pub mod data;
mod dates;
pub mod editor;
pub mod look;
mod workbook;
mod xml;

use deckcraft_engine::{
    HistoryEntry,
    geom::Xfrm,
    model::{
        Presentation, Shape, ShapeId, ShapeKind,
        chart::{Chart, ChartKept, ChartPart, ChartRel},
        find_shape_mut,
    },
    shapes_mut, undo_cost,
};
use std::sync::Arc;

pub use actions::{Actions, label};

use crate::{engine, t};
use data::Grid;
use look::Kind;
use xml::{Document, Patch, child};

const PACKAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package";
const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const NEW_PART: &str = "ppt/embeddings/Microsoft_Excel_Sheet_data.xlsx";

/// El gráfico elegido, si es lo único elegido.
pub fn selected(uid: u64) -> Option<(ShapeId, Chart)> {
    engine::read(uid, |d| {
        let [id] = d.selection.shapes[..] else {
            return None;
        };
        match &d.shape(id)?.kind {
            ShapeKind::Chart(chart) => Some((id, (**chart).clone())),
            _ => None,
        }
    })
    .flatten()
}

/// ¿Se puede cambiar? No los de Office 2016 (cascada, embudo…), que se guardan de otra manera, ni
/// los que el motor no ha leído por ser enormes.
pub fn editable(chart: &Chart) -> bool {
    !chart.verbatim && !chart.kind.is_chartex() && chart.raw.as_deref().is_none_or(is_classic)
}

fn is_classic(raw: &str) -> bool {
    !raw.contains("schemas.microsoft.com/office/drawing/2014/chartex")
}

/// El XML del gráfico. El de uno creado por el motor se escribe ahora.
fn source(chart: &Chart) -> Option<(String, ChartKept)> {
    if let Some(raw) = &chart.raw {
        return Some((raw.clone(), chart.kept.clone()));
    }
    let written = through_file(chart.clone())?;
    Some((written.raw?, written.kept))
}

/// Guarda el gráfico en una presentación y lo vuelve a leer: así el motor lo entiende justo como
/// al abrir el archivo, y al guardar reconoce que no ha cambiado.
fn through_file(chart: Chart) -> Option<Chart> {
    let mut deck = Presentation::default();
    let slide = Arc::make_mut(deck.slides.first_mut()?);
    slide.shapes = vec![Shape {
        id: ShapeId(9000),
        xfrm: Some(Xfrm::new(0.0, 0.0, 400.0, 300.0)),
        kind: ShapeKind::Chart(Box::new(chart)),
        ..Default::default()
    }];
    let bytes = deckcraft_pptx::export(&deck).ok()?;
    let deck = deckcraft_pptx::import(&bytes).ok()?;
    let shapes = &deck.slides.first()?.shapes;
    shapes.iter().find_map(|s| match &s.kind {
        ShapeKind::Chart(chart) => Some((**chart).clone()),
        _ => None,
    })
}

fn read_back(raw: String, kept: ChartKept) -> Option<Chart> {
    let chart = Chart {
        raw: Some(raw.clone()),
        verbatim: true,
        kept,
        ..Default::default()
    };
    let chart = through_file(chart)?;
    // Los enlaces a la hoja y a los estilos tienen que haber sobrevivido.
    chart.raw.is_some().then_some(chart)
}

/// Un cambio de aspecto: el tipo, el título…
pub fn restyle(chart: &Chart, change: impl Fn(&str) -> Option<String>) -> Option<Chart> {
    let (raw, kept) = source(chart)?;
    let new = change(&raw)?;
    read_back(new, kept)
}

pub fn grid(chart: &Chart) -> Option<Grid> {
    if !editable(chart) {
        return None;
    }
    data::read(&source(chart)?.0, decimal())
}

/// El gráfico con otros datos, en él y en su hoja.
pub fn with_data(chart: &Chart, grid: &Grid) -> Option<Chart> {
    let (raw, mut kept) = source(chart)?;
    let doc = Document::parse(&raw).ok()?;
    let root = doc.root_element();
    let link = child(root, "externalData");
    let id = link.and_then(|l| {
        l.attributes()
            .find(|a| a.name() == "id")
            .map(|a| a.value().to_owned())
    });
    let part = kept
        .rels
        .iter()
        .find(|r| Some(&r.id) == id.as_ref() && !r.external)
        .and_then(|r| kept.parts.iter().position(|p| same_part(&p.name, &r.part)));

    let mut grid = grid.clone();
    let updated = part.and_then(|at| {
        let plan = grid.plan(data::hidden(&raw));
        Some((at, workbook::update(&kept.parts[at].bytes, &plan)?))
    });
    if let Some((at, (bytes, placed))) = updated {
        kept.parts[at].bytes = bytes;
        return read_back(data::write(&raw, &grid, &placed)?, kept);
    }

    // Sin una hoja que se pueda cambiar (no la hay, está en otro archivo o es de un formato
    // antiguo) se pone una nueva: con la vieja, «Editar datos» desharía el cambio en PowerPoint.
    grid.fresh = true;
    let (bytes, placed) = workbook::create(&grid.plan(true))?;
    let new = data::write(&raw, &grid, &placed)?;
    kept.rels.retain(|r| Some(&r.id) != id.as_ref());
    if let Some(at) = part {
        kept.parts.remove(at);
    }
    let id = (1..)
        .map(|n| format!("rId{n}"))
        .find(|id| kept.rels.iter().all(|r| r.id != *id))?;
    let mut name = NEW_PART.to_owned();
    while kept.parts.iter().any(|p| same_part(&p.name, &name)) {
        name = name.replace(".xlsx", "_.xlsx");
    }
    kept.parts.push(ChartPart {
        name: name.clone(),
        content_type: XLSX.into(),
        bytes,
        native_entry: None,
    });
    kept.rels.push(ChartRel {
        id: id.clone(),
        rel_type: PACKAGE.into(),
        target: format!("../{}", name.trim_start_matches("ppt/")),
        part: name,
        external: false,
    });
    let doc = Document::parse(&new).ok()?;
    let root = doc.root_element();
    let p = xml::prefix(&new, root);
    let mut patch = Patch::new(&new);
    let link = format!(
        "<{p}externalData r:id=\"{id}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><{p}autoUpdate val=\"0\"/></{p}externalData>"
    );
    let order = [
        "chart",
        "spPr",
        "txPr",
        "externalData",
        "printSettings",
        "userShapes",
        "extLst",
    ];
    patch.put(root, "externalData", &order, &link);
    read_back(patch.finish(), kept)
}

fn same_part(a: &str, b: &str) -> bool {
    a.trim_start_matches('/')
        .eq_ignore_ascii_case(b.trim_start_matches('/'))
}

/// Pone el gráfico cambiado en lugar del que había, como un paso que se puede deshacer.
pub fn replace(uid: u64, id: ShapeId, label: &str, chart: Chart) {
    let result = engine::with(uid, |s| {
        let before = s.doc()?;
        let (doc, selection) = (before.doc.clone(), before.selection.clone());
        s.edit(|doc, selection| {
            if let Some(shape) =
                shapes_mut(doc, selection).and_then(|shapes| find_shape_mut(shapes, id))
            {
                shape.kind = ShapeKind::Chart(Box::new(chart));
            }
            Ok(())
        })?;
        let state = s.doc_mut()?;
        let cost = undo_cost(&doc, &state.doc);
        let history = &mut state.history;
        history.costs.insert(Arc::as_ptr(&doc) as usize, cost);
        history.redo.clear();
        history.undo.push(HistoryEntry {
            label: label.into(),
            doc,
            selection,
            vertex_kind: None,
        });
        Ok::<_, deckcraft_engine::EngineError>(())
    });
    if let Err(error) = result {
        eprintln!("petal: {error}");
    }
}

/// Un gráfico nuevo de ese tipo, con unos datos de muestra y su hoja.
pub fn sample(kind: Kind) -> Option<Chart> {
    let values: &[[f64; 3]] = &[
        [4.3, 2.4, 2.0],
        [2.5, 4.4, 2.0],
        [3.5, 1.8, 3.0],
        [4.5, 2.8, 5.0],
    ];
    let (names, count) = match kind {
        Kind::Pie | Kind::Doughnut => (vec![t!("Series").to_owned()], 1),
        Kind::Scatter => (vec![format!("{} 1", t!("Series"))], 1),
        _ => (
            (1..=3).map(|i| format!("{} {i}", t!("Series"))).collect(),
            3,
        ),
    };
    let points = |cells: Vec<String>| -> String {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", xml::escape(c)))
            .collect()
    };
    let labels = if kind == Kind::Scatter {
        let xs = points([0.7, 1.8, 2.6, 3.4].iter().map(f64::to_string).collect());
        format!(
            "<c:numLit><c:formatCode>General</c:formatCode><c:ptCount val=\"4\"/>{xs}</c:numLit>"
        )
    } else {
        let names = (1..=4).map(|i| format!("{} {i}", t!("Category"))).collect();
        format!(
            "<c:strLit><c:ptCount val=\"4\"/>{}</c:strLit>",
            points(names)
        )
    };
    let series: String = names[..count]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let cells = points(values.iter().map(|row| row[i].to_string()).collect());
            format!(
                "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>{}</c:v></c:tx><c:spPr><a:solidFill><a:schemeClr val=\"accent{}\"/></a:solidFill></c:spPr><c:invertIfNegative val=\"0\"/><c:cat>{labels}</c:cat><c:val><c:numLit><c:formatCode>General</c:formatCode><c:ptCount val=\"4\"/>{cells}</c:numLit></c:val></c:ser>",
                xml::escape(name),
                i + 1
            )
        })
        .collect();
    let raw = SAMPLE.replace("{series}", &series);
    let raw = look::set_kind(&raw, kind)?;
    let raw = look::set_legend(&raw, kind != Kind::Scatter)?;
    let bare = Chart {
        raw: Some(raw.clone()),
        ..Default::default()
    };
    with_data(&bare, &data::read(&raw, decimal())?)
}

const SAMPLE: &str = concat!(
    r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    r#"<c:date1904 val="0"/><c:roundedCorners val="0"/><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>"#,
    r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>{series}<c:gapWidth val="100"/><c:axId val="111111111"/><c:axId val="111111112"/></c:barChart>"#,
    r#"<c:catAx><c:axId val="111111111"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:spPr><a:ln w="9525"><a:solidFill><a:schemeClr val="tx1"><a:lumMod val="15000"/><a:lumOff val="85000"/></a:schemeClr></a:solidFill></a:ln></c:spPr><c:crossAx val="111111112"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx>"#,
    r#"<c:valAx><c:axId val="111111112"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines><c:spPr><a:ln w="9525"><a:solidFill><a:schemeClr val="tx1"><a:lumMod val="15000"/><a:lumOff val="85000"/></a:schemeClr></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:crossAx val="111111111"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>"#,
    r#"</c:plotArea><c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart>"#,
    r#"<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1400"><a:solidFill><a:schemeClr val="tx1"><a:lumMod val="65000"/><a:lumOff val="35000"/></a:schemeClr></a:solidFill></a:defRPr></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr></c:chartSpace>"#
);

/// Inserta un gráfico y lo deja elegido.
pub fn insert(uid: u64, kind: Kind) -> Option<ShapeId> {
    let chart = sample(kind)?;
    // El motor pone el objeto, con su nombre y su paso de deshacer; el gráfico es el nuestro.
    let new = engine::run(uid, "insert.chart", serde_json::json!({})).ok()?;
    let id = ShapeId(u32::try_from(new["id"].as_u64()?).ok()?);
    engine::with(uid, |s| {
        s.edit(|doc, selection| {
            if let Some(shape) = shapes_mut(doc, selection).and_then(|v| find_shape_mut(v, id)) {
                shape.kind = ShapeKind::Chart(Box::new(chart));
            }
            Ok(())
        })
    })
    .ok()?;
    Some(id)
}

/// La coma o el punto de los decimales, según el idioma de la app.
pub fn decimal() -> char {
    if t!("Back") == "Back" { '.' } else { ',' }
}

#[cfg(test)]
mod tests;
