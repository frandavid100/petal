//! La estructura de la presentación: secciones, títulos y lo que hay en cada diapositiva.
use deckcraft_engine::model::{Presentation, Shape, ShapeId, ShapeKind, SlideId};
use posy_ui::{icons, outline::Item};

use crate::t;

pub fn kinds() -> [&'static str; 4] {
    [t!("Titles"), t!("Tables"), t!("Images"), t!("Charts")]
}

pub fn slide_id(slide: SlideId) -> String {
    format!("{}/", slide.0)
}

/// A qué diapositiva y a qué objeto lleva una fila. Las secciones llevan a la primera suya.
pub fn place(id: &str) -> Option<(SlideId, Option<ShapeId>)> {
    let (slide, shape) = id.trim_start_matches("section ").split_once('/')?;
    Some((
        SlideId(slide.parse().ok()?),
        shape.parse().ok().map(ShapeId),
    ))
}

pub fn items(doc: &Presentation) -> Vec<Item> {
    let mut items = vec![];
    let sectioned = !doc.sections.is_empty();
    for (i, slide) in doc.slides.iter().enumerate() {
        let section = doc
            .sections
            .iter()
            .find(|s| s.slides.first() == Some(&slide.id));
        if let Some(section) = section {
            items.push(Item {
                id: format!("section {}", slide_id(slide.id)),
                label: section.name.clone(),
                icon: None,
                level: 0,
                kind: None,
            });
        }
        let title = slide.title();
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let level = u8::from(sectioned);
        items.push(Item {
            id: slide_id(slide.id),
            kind: (!title.is_empty()).then_some(0),
            label: if title.is_empty() {
                t!("Slide {number}").replace("{number}", &(i + 1).to_string())
            } else {
                title
            },
            icon: None,
            level,
        });
        objects(&slide.shapes, &mut |shape| {
            let (icon, name, kind) = match &shape.kind {
                ShapeKind::Table(_) => (icons::TABLE, t!("Table"), 1),
                ShapeKind::Picture { .. } => (icons::IMAGE, t!("Image"), 2),
                ShapeKind::Chart(_) => ("petal-chart-symbolic", t!("Chart"), 3),
                _ => return,
            };
            // La descripción dice qué es; el nombre lo pone el programa: «Picture 4».
            let label = shape.descr.trim().lines().next().unwrap_or_default();
            items.push(Item {
                id: format!("{}{}", slide_id(slide.id), shape.id.0),
                label: if label.is_empty() { name } else { label }.into(),
                icon: Some(icon),
                level: level + 1,
                kind: Some(kind),
            });
        });
    }
    items
}

fn objects(shapes: &[Shape], run: &mut impl FnMut(&Shape)) {
    deckcraft_engine::model::walk(shapes, &mut |shape, _| run(shape));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_lead_to_their_place() {
        let mut session = deckcraft_engine::Session::new();
        let empty = serde_json::json!({});
        session.execute("file.new", &empty).unwrap();
        let table = serde_json::json!({"rows": 2, "cols": 2});
        session.execute("insert.table", &table).unwrap();
        let doc = &session.active().unwrap().doc;
        let items = items(doc);
        let levels: Vec<_> = items.iter().map(|i| (i.level, i.kind)).collect();
        assert_eq!(levels, [(0, None), (1, Some(1))]);
        let (slide, shape) = place(&items[1].id).unwrap();
        assert!(doc.slides[0].id == slide && doc.slides[0].shape(shape.unwrap()).is_some());
        assert_eq!(place("section 4/"), Some((SlideId(4), None)));
    }
}
