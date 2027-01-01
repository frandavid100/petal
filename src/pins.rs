//! Las marcas de los comentarios sin resolver, junto al objeto al que se refieren. Al pulsar una
//! se abre Revisión, que es donde se leen y se contestan.
use deckcraft_engine::{
    DocState, Target, cmd,
    geom::Point,
    model::{Comment, ShapeId},
};
use gtk::prelude::*;
use posy_ui::icons;

use crate::{review, t};

/// Separación entre la marca y su objeto.
const GAP: f64 = 6.0;

/// Los comentarios de un mismo sitio.
#[derive(Clone, PartialEq)]
pub struct Pin {
    /// La tarjeta de Revisión del primero.
    card: String,
    shape: Option<ShapeId>,
    at: Point,
    text: String,
}

pub fn of(d: &DocState) -> Vec<Pin> {
    let mut pins: Vec<Pin> = vec![];
    let slide = d.doc.slides.get(d.selection.slide);
    let slide = slide.filter(|_| d.selection.target == Target::Slides);
    let comments = slide
        .into_iter()
        .flat_map(|s| s.comments.iter().map(move |c| (s.id, c)));
    for (index, (slide, comment)) in comments.enumerate().filter(|(_, (_, c))| !c.resolved) {
        let shape = comment.shape.filter(|id| d.shape(*id).is_some());
        // El de un objeto lo sigue a él: su punto no cuenta.
        let at = match shape {
            Some(_) => Point::ZERO,
            None => Point::new(comment.x, comment.y),
        };
        let text = summary(comment);
        match pins.iter_mut().find(|p| p.shape == shape && p.at == at) {
            Some(pin) => pin.text = format!("{}\n\n{text}", pin.text),
            None => pins.push(Pin {
                card: review::card(slide, index),
                shape,
                at,
                text,
            }),
        }
    }
    pins
}

fn summary(comment: &Comment) -> String {
    let line = |c: &Comment| format!("{}: {}", c.author, c.text);
    let mut lines = vec![line(comment)];
    lines.extend(comment.replies.iter().map(line));
    lines.join("\n")
}

impl Pin {
    /// Dónde va la marca: a la derecha del borde superior de su objeto.
    pub fn place(&self, d: &DocState, to_widget: impl Fn(Point) -> Point) -> Point {
        let Some(shape) = self.shape.and_then(|id| d.shape(id)) else {
            return to_widget(self.at);
        };
        let frame = cmd::xfrm_of(&d.doc, &d.selection, shape);
        let corners = [
            (0.0, 0.0),
            (frame.w, 0.0),
            (frame.w, frame.h),
            (0.0, frame.h),
        ]
        .map(|(x, y)| to_widget(frame.affine() * Point::new(x, y)));
        let right = corners.iter().map(|p| p.x).fold(f64::MIN, f64::max);
        let top = corners.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        Point::new(right + GAP, top)
    }

    pub fn button(&self) -> gtk::Button {
        let icon = gtk::Image::from_icon_name(icons::COMMENT);
        let button = gtk::Button::builder()
            .child(&icon)
            .css_classes(["circular", "comment-pin"])
            .focus_on_click(false)
            .action_name("deck.reveal")
            .action_target(&self.card.to_variant())
            .build();
        let mut text: String = self.text.chars().take(300).collect();
        if text.len() < self.text.len() {
            text.push('…');
        }
        button.set_tooltip_text(Some(&text));
        let label = format!("{}. {text}", t!("Comments"));
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        button.set_cursor_from_name(Some("default"));
        button
    }
}

/// Coloca una marca en ese punto del lienzo, sin que se salga de él.
pub fn allocate(button: &gtk::Button, at: Point, (width, height): (i32, i32)) {
    let (_, size, _, _) = button.measure(gtk::Orientation::Horizontal, -1);
    let inside = |v: f64, side: i32| (v.round() as i32).clamp(0, (side - size).max(0));
    let place = gtk::Allocation::new(inside(at.x, width), inside(at.y, height), size, size);
    button.size_allocate(&place, -1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::Session;
    use serde_json::json;

    #[test]
    fn one_mark_for_each_place() {
        let mut s = Session::new();
        s.prefs.author = "Marta".into();
        s.execute("file.new", &json!({})).unwrap();
        let title = s.active().unwrap().shapes()[0].id;
        let mut add = |text: &str, shape: Option<ShapeId>| {
            let ids: Vec<_> = shape.into_iter().collect();
            s.execute("edit.select", &json!({"ids": ids})).unwrap();
            s.execute("comment.add", &json!({"text": text})).unwrap();
        };
        add("Uno", None);
        add("Dos", Some(title));
        add("Tres", Some(title));
        let texts = |s: &Session| -> Vec<String> {
            let pins = of(s.active().unwrap());
            pins.into_iter().map(|p| p.text).collect()
        };
        assert_eq!(texts(&s), ["Marta: Uno", "Marta: Dos\n\nMarta: Tres"]);
        s.execute("comment.resolve", &json!({"index": 0, "resolved": true}))
            .unwrap();
        assert_eq!(texts(&s).len(), 1);
    }
}
