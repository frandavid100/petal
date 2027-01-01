//! El espacio antes y después de un párrafo, en puntos como el tamaño de la letra.
use deckcraft_engine::{
    DocState,
    cmd::text::body_of,
    model::{
        ShapeKind, edit,
        resolve::{self, Ctx},
        text::Spacing,
    },
};

/// El espacio antes y después del párrafo del cursor, o del primero de lo elegido. El que un diseño
/// pone en tanto por ciento de la línea se dice en los puntos que ocupa.
pub fn current(doc: &DocState) -> Option<(f64, f64)> {
    let ctx = Ctx::for_slide(&doc.doc, doc.doc.slides.get(doc.selection.slide)?)?;
    let text = doc.selection.text.as_ref();
    let shape = match text {
        Some(text) => doc.shape(text.shape)?,
        None => doc.shape(*doc.selection.shapes.first()?)?,
    };
    let (body, at) = match (text, &shape.kind) {
        (Some(text), _) => (body_of(doc, text), text.ordered().0.0),
        (None, ShapeKind::Table(table)) => {
            let first = doc.selection.cells.filter(|c| c.0 == shape.id);
            let (r, c) = first.map_or((0, 0), |(_, a, b)| (a.0.min(b.0), a.1.min(b.1)));
            (table.cell(r, c).map(|cell| &cell.text), 0)
        }
        (None, _) => (shape.text.as_ref(), 0),
    };
    let body = body?;
    let empty = Default::default();
    let paragraph = body.paragraphs.get(at).unwrap_or(&empty);
    let props = resolve::para(&ctx, shape, paragraph);
    let points = |space: Option<Spacing>| match space {
        Some(Spacing::Pts(points)) => points,
        Some(Spacing::Pct(part)) => {
            let first = edit::props_at(body, (at, 1));
            let size = resolve::run(&ctx, shape, paragraph, &first).size;
            // La línea que usa el motor para medirlo: 1,2 veces la letra.
            part * size.unwrap_or(18.0) * 1.2
        }
        None => 0.0,
    };
    let round = |v: f64| (v * 10.0).round() / 10.0;
    Some((
        round(points(props.space_before)),
        round(points(props.space_after)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine, files};
    use serde_json::json;

    #[test]
    fn each_space_changes_alone_and_survives_saving() {
        let uid = files::new().unwrap();
        let new = json!({"rect": [10, 10, 300, 200], "text": "Abejas\nFlores\nMiel"});
        engine::run(uid, "insert.textBox", new).unwrap();
        for (key, value) in [("spaceBefore", 12.0), ("spaceAfter", 4.5)] {
            engine::run(uid, "format.paragraph", json!({key: value})).unwrap();
        }
        assert_eq!(engine::read(uid, current).flatten(), Some((12.0, 4.5)));
        let doc = files::reread(uid);
        let body = doc.slides[0].shapes.last().unwrap().text.as_ref().unwrap();
        assert_eq!(body.paragraphs.len(), 3);
        for paragraph in &body.paragraphs {
            assert_eq!(paragraph.props.space_before, Some(Spacing::Pts(12.0)));
            assert_eq!(paragraph.props.space_after, Some(Spacing::Pts(4.5)));
            assert_eq!(paragraph.props.line_spacing, None);
        }
        engine::close(uid);
    }
}
