//! Lo que un lector de pantalla lee en el lienzo: el texto que se está escribiendo o, si no se
//! escribe, lo que hay en la diapositiva. Solo se lee; escribir sigue siendo cosa del motor.
use std::ops::Range;

use deckcraft_engine::{
    DocState,
    cmd::text,
    model::{Geom, PhType, Presentation, Shape, ShapeKind, SlideId},
};
use deckcraft_text::Pos;
use gtk::AccessibleTextGranularity as Granularity;
use unicode_segmentation::UnicodeSegmentation;

use crate::{layouts, t, toolbar};

/// Las posiciones se cuentan en caracteres, como hacen el motor y los lectores de pantalla.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    text: Vec<char>,
    pub caret: u32,
    pub selection: Option<Range<u32>>,
    pub editing: bool,
    /// La diapositiva a la vista y lo elegido en ella, para anunciarlo cuando cambia.
    place: Option<SlideId>,
    summary: String,
    /// El nombre del lienzo: qué diapositiva es.
    pub name: String,
}

/// Un trozo de texto que cambia por otro.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub old: Range<u32>,
    pub new: Range<u32>,
}

impl Reading {
    pub fn new(st: &DocState) -> Self {
        let slide = st.doc.slides.get(st.selection.slide);
        let number = (st.selection.slide + 1).to_string();
        let design = layouts::place(st.selection.target);
        let mut reading = Self {
            name: match design {
                Some(place) => layouts::name(&st.doc, place).into(),
                None => t!("Slide {number}").replace("{number}", &number),
            },
            place: slide.filter(|_| design.is_none()).map(|slide| slide.id),
            ..Default::default()
        };
        let writing = st.selection.text.as_ref().filter(|t| !t.notes);
        if let Some((target, body)) = writing.and_then(|t| Some((t, text::body_of(st, t)?))) {
            let lines: Vec<String> = body.paragraphs.iter().map(|p| p.text()).collect();
            reading.set_text(&lines.join("\n"));
            reading.editing = true;
            reading.caret = reading.offset(target.caret);
            if target.is_range() {
                let (a, b) = target.ordered();
                reading.selection = Some(reading.offset(a)..reading.offset(b));
            }
            return reading;
        }
        if slide.is_none() && design.is_none() {
            return reading;
        }
        let all: Vec<String> = st.shapes().iter().filter_map(describe).collect();
        reading.set_text(&all.join("\n"));
        let chosen = st.selection.shapes.iter().filter_map(|id| st.shape(*id));
        let chosen: Vec<String> = chosen
            .map(|shape| describe(shape).unwrap_or_else(|| label(shape).into()))
            .collect();
        reading.summary = if chosen.is_empty() {
            let title = slide
                .filter(|_| design.is_none())
                .map(|slide| slide.title());
            format!("{}. {}", reading.name, title.unwrap_or_default())
        } else {
            chosen.join("\n")
        };
        reading
    }

    fn set_text(&mut self, text: &str) {
        // Un carácter nulo cortaría el texto, y los saltos de línea del motor no son legibles.
        let readable = |c| match c {
            '\0' => '\u{fffd}',
            '\u{b}' | '\u{c}' => '\n',
            c => c,
        };
        self.text = text.chars().map(readable).collect();
    }

    /// El comienzo de cada párrafo.
    fn starts(&self) -> impl Iterator<Item = usize> {
        let breaks = self.text.iter().enumerate().filter(|(_, c)| **c == '\n');
        std::iter::once(0).chain(breaks.map(|(i, _)| i + 1))
    }

    fn offset(&self, (para, ch): (usize, usize)) -> u32 {
        let start = self.starts().nth(para).unwrap_or(self.text.len());
        (start + ch).min(self.text.len()) as u32
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn contents(&self, range: Range<u32>) -> Option<String> {
        let end = (range.end as usize).min(self.text.len());
        Some(self.text.get(range.start as usize..end)?.iter().collect())
    }

    /// El carácter, la palabra, la frase o el párrafo que hay en `at`.
    pub fn around(&self, at: u32, granularity: Granularity) -> Option<Range<u32>> {
        let at = at as usize;
        if at > self.text.len() {
            return None;
        }
        if granularity == Granularity::Character {
            return Some(at as u32..(at + 1).min(self.text.len()) as u32);
        }
        let start = self.starts().take_while(|s| *s <= at).last()?;
        let end = self.starts().find(|s| *s > at).unwrap_or(self.text.len());
        let paragraph: String = self.text[start..end].iter().collect();
        let count = |piece: &str| piece.chars().count();
        let pieces: Vec<usize> = match granularity {
            // Una palabra llega hasta la siguiente, con el espacio de detrás.
            Granularity::Word => {
                let words = paragraph.unicode_word_indices();
                words.map(|(i, _)| count(&paragraph[..i])).collect()
            }
            Granularity::Sentence => {
                let sentences = paragraph.split_sentence_bound_indices();
                sentences.map(|(i, _)| count(&paragraph[..i])).collect()
            }
            _ => vec![],
        };
        let before = pieces.iter().filter(|p| start + **p <= at).max();
        let after = pieces.iter().find(|p| start + **p > at);
        let from = before.map_or(start, |p| start + p);
        let to = after.map_or(end, |p| start + p);
        Some(from as u32..to as u32)
    }

    /// La línea que hay en `at`, tal como se ve al escribir.
    pub fn line(&self, st: &DocState, at: u32) -> Option<Range<u32>> {
        let paragraph = self.around(at, Granularity::Paragraph)?;
        let target = st.selection.text.as_ref().filter(|_| self.editing);
        let layout = target.and_then(|t| text::text_frame(st, t));
        let Some((layout, _)) = layout else {
            return Some(paragraph);
        };
        let para = self.starts().filter(|s| *s < paragraph.start as usize + 1);
        let para = para.count() - 1;
        let ch = (at - paragraph.start) as usize;
        let (a, b) = layout.line_bounds(Pos { para, ch });
        let end = self.offset((para, b.ch));
        // La última línea se lleva el salto de párrafo.
        let last = end + 1 >= paragraph.end;
        let end = if last { paragraph.end } else { end };
        Some(self.offset((para, a.ch))..end)
    }

    /// El menor cambio que lleva de este texto al otro.
    pub fn change(&self, next: &Self) -> Option<Change> {
        let (a, b) = (&self.text, &next.text);
        if a == b {
            return None;
        }
        let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
        let (a, b) = (&a[same..], &b[same..]);
        let tail = a.iter().rev().zip(b.iter().rev());
        let tail = tail.take_while(|(a, b)| a == b).count();
        let range = |rest: usize| same as u32..(same + rest - tail) as u32;
        Some(Change {
            old: range(a.len()),
            new: range(b.len()),
        })
    }

    /// Lo que hay que anunciar al pasar a `next`: otra diapositiva u otros objetos elegidos. Al
    /// escribir ya se anuncia el texto.
    pub fn news<'a>(&self, next: &'a Self) -> Option<&'a str> {
        let moved = self.place != next.place || self.summary != next.summary;
        (moved && !next.editing).then_some(&next.summary)
    }
}

/// Qué clase de objeto es.
fn label(shape: &Shape) -> &'static str {
    match &shape.kind {
        ShapeKind::Picture { .. } => t!("Image"),
        ShapeKind::Table(_) => t!("Table"),
        ShapeKind::Chart(_) => t!("Chart"),
        ShapeKind::Media(clip) if clip.video => t!("Video"),
        ShapeKind::Media(_) => t!("Sound"),
        ShapeKind::Group { .. } => t!("Group"),
        _ if shape.ph.as_ref().is_some_and(|ph| ph.kind.is_title()) => t!("Title"),
        _ if shape.ph.is_some() || shape.text_box => t!("Text"),
        _ => match &shape.geom {
            Geom::Preset { name, .. } => toolbar::known_shape(name),
            _ => None,
        }
        .unwrap_or(t!("Shape")),
    }
}

/// Lo que se dice al llegar a una diapositiva presentando.
pub fn shown(doc: &Presentation, slide: usize) -> String {
    let place = t!("Slide {number} of {count}")
        .replace("{number}", &(slide + 1).to_string())
        .replace("{count}", &doc.slides.len().to_string());
    let shapes = doc.slides.get(slide).into_iter().flat_map(|s| &s.shapes);
    std::iter::once(place)
        .chain(shapes.filter_map(describe))
        .collect::<Vec<_>>()
        .join(". ")
}

/// Un objeto en palabras. Nada si no dice nada: un adorno o un marcador vacío.
fn describe(shape: &Shape) -> Option<String> {
    if shape.decorative || shape.hidden {
        return None;
    }
    let written = match &shape.kind {
        ShapeKind::Table(table) => {
            let rows = table.rows.iter().map(|row| {
                let cells = row.cells.iter().map(|cell| cell.text.text());
                let cells: Vec<String> = cells.filter(|text| !text.is_empty()).collect();
                cells.join(", ")
            });
            rows.collect::<Vec<_>>().join("\n")
        }
        ShapeKind::Chart(chart) => chart.title.clone().unwrap_or_default(),
        ShapeKind::Group { children, .. } if shape.descr.trim().is_empty() => {
            let inside: Vec<String> = children.iter().filter_map(describe).collect();
            return (!inside.is_empty()).then(|| inside.join("\n"));
        }
        _ => shape.text.as_ref().map(|t| t.text()).unwrap_or_default(),
    };
    let said = [shape.descr.trim(), written.trim()];
    let said: Vec<&str> = said.into_iter().filter(|s| !s.is_empty()).collect();
    let plain = matches!(shape.kind, ShapeKind::Shape);
    let ph = shape.ph.as_ref().map(|ph| ph.kind);
    // Los números de página, las fechas y los pies se repiten en todas.
    let footer = matches!(ph, Some(PhType::SlideNum | PhType::Date | PhType::Footer));
    match (said.is_empty(), plain) {
        _ if footer => None,
        (true, true) => None,
        (true, false) => Some(label(shape).into()),
        (false, true) if !ph.is_some_and(|ph| ph.is_title()) => Some(said.join("\n")),
        _ => Some(format!("{}: {}", label(shape), said.join("\n"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(text: &str) -> Reading {
        let mut reading = Reading::default();
        reading.set_text(text);
        reading
    }

    #[test]
    fn words_sentences_and_paragraphs() {
        let r = reading("Año nuevo. Más té.\nFin");
        let at = |i, g| r.contents(r.around(i, g).unwrap()).unwrap();
        assert_eq!(at(1, Granularity::Character), "ñ");
        assert_eq!(at(5, Granularity::Word), "nuevo. ");
        assert_eq!(at(12, Granularity::Sentence), "Más té.\n");
        assert_eq!(at(12, Granularity::Paragraph), "Año nuevo. Más té.\n");
        assert_eq!(at(22, Granularity::Word), "Fin");
        assert_eq!(r.around(23, Granularity::Word), None);
        assert_eq!(r.offset((1, 2)), 21);
    }

    #[test]
    fn only_what_changes_is_told() {
        let change = reading("un té").change(&reading("un café")).unwrap();
        assert_eq!((change.old, change.new), (3..4, 3..6));
        assert_eq!(reading("aa").change(&reading("a")).unwrap().old, 1..2);
        assert_eq!(reading("a").change(&reading("a")), None);
    }

    #[test]
    fn a_slide_is_read_and_so_is_what_is_written() {
        let mut session = deckcraft_engine::Session::new();
        let mut run = |command: &str, params: serde_json::Value| {
            session.execute(command, &params).unwrap();
            let st = session.active().unwrap();
            (Reading::new(st), st.selection.shapes.first().map(|id| id.0))
        };
        run("file.new", serde_json::json!({}));
        let (table, id) = run("insert.table", serde_json::json!({"rows": 1, "cols": 2}));
        assert_eq!(table.summary, t!("Table"));
        run("text.edit", serde_json::json!({"id": id, "cell": [0, 0]}));
        let (written, _) = run("text.insert", serde_json::json!({"text": "Hola"}));
        assert_eq!((written.editing, written.caret), (true, 4));
        assert_eq!(written.contents(0..9).unwrap(), "Hola");
    }
}
