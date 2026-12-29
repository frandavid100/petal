//! Buscar y reemplazar con el motor. El panel de la búsqueda es de posy-ui.
use deckcraft_engine::model::{Presentation, ShapeId, ShapeKind, TextBody, find_shape};
use posy_ui::search::{Hit, Query};
use serde_json::{Value, json};

use crate::{engine, t};

fn order(query: &Query) -> Value {
    json!({
        "text": query.text,
        "matchCase": query.match_case,
        "wholeWords": query.whole,
    })
}

/// Los sitios como los da el motor, con las posiciones en caracteres.
pub fn find(uid: u64, query: &Query) -> Vec<Value> {
    let found = engine::run(uid, "text.find", order(query));
    found
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

/// Reemplaza uno de los sitios, o todos, y dice cuántos.
pub fn replace(uid: u64, query: &Query, with: &str, at: Option<&Value>) -> Result<u64, String> {
    let mut order = order(query);
    order["with"] = with.into();
    if let Some(at) = at {
        order["at"] = at.clone();
    }
    let result = engine::run(uid, "text.replace", order);
    result.map(|v| v["replaced"].as_u64().unwrap_or(0))
}

/// Un sitio como lo enseña el panel.
pub fn hit(doc: &Presentation, found: &Value) -> Hit {
    let text = paragraph(doc, found).unwrap_or_default();
    let byte = |key: &str| {
        let at = found[key].as_u64().unwrap_or(0) as usize;
        text.char_indices().nth(at).map_or(text.len(), |(i, _)| i)
    };
    let (start, end) = (byte("start"), byte("end"));
    let slide = (found["slide"].as_u64().unwrap_or(0) + 1).to_string();
    let notes = found["shape"].is_null();
    Hit {
        range: start..end,
        place_name: t!("Slide {number}").replace("{number}", &slide),
        place: slide,
        icon: notes.then(|| ("petal-notes-symbolic", t!("Speaker Notes").into())),
        group: String::new(),
        text,
    }
}

/// El texto del párrafo donde está un resultado.
pub fn paragraph(doc: &Presentation, hit: &Value) -> Option<String> {
    let number = |v: &Value| v.as_u64().map(|n| n as usize);
    let slide = doc.slides.get(number(&hit["slide"])?)?;
    let body: &TextBody = match hit["shape"].as_u64() {
        None => &slide.notes,
        Some(id) => {
            let shape = find_shape(&slide.shapes, ShapeId(id as u32))?;
            match (&shape.kind, &hit["cell"]) {
                (ShapeKind::Table(table), cell) if !cell.is_null() => {
                    &table.cell(number(&cell[0])?, number(&cell[1])?)?.text
                }
                _ => shape.text.as_ref()?,
            }
        }
    };
    let runs = &body.paragraphs.get(number(&hit["para"])?)?.runs;
    Some(runs.iter().map(|r| r.content()).collect())
}
