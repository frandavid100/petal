//! Los colores entre la paleta común y el motor: los del tema, el elegido y el de la selección.
use deckcraft_engine::{
    DocState,
    cmd::text::body_of,
    model::{
        ColorRef, Fill, Master, Rgba, RunProps, SchemeSlot, Shape, ShapeKind, edit, resolve,
        resolve::Ctx, style::ColorBase,
    },
};
use gtk::gdk;
use posy_ui::{Color, palette::Theme};

use crate::layouts;

/// Los colores del tema en el orden de la paleta: su nombre en el archivo, para que sigan al tema si
/// este cambia, y su sitio en el tema del motor.
const THEME: [(&str, usize); 10] = [
    ("bg1", 1),
    ("tx1", 0),
    ("bg2", 3),
    ("tx2", 2),
    ("accent1", 4),
    ("accent2", 5),
    ("accent3", 6),
    ("accent4", 7),
    ("accent5", 8),
    ("accent6", 9),
];

/// El color elegido como lo entiende el motor, o nada para quitarlo.
pub fn name(color: Color) -> Option<String> {
    let part = |v: f32| (v * 255.0).round() as u8;
    match color {
        Color::None => None,
        Color::Theme(index) => Some(THEME[index].0.into()),
        Color::Fixed(c) => Some(format!(
            "#{:02X}{:02X}{:02X}",
            part(c.red()),
            part(c.green()),
            part(c.blue())
        )),
    }
}

/// Lo contrario de `name`: el color como va en el documento.
pub fn parse(name: &str) -> Option<ColorRef> {
    if let Some(rgb) = name.strip_prefix('#') {
        return Rgba::from_hex(rgb).map(ColorRef::rgb);
    }
    let slot = match name {
        "bg1" => SchemeSlot::Bg1,
        "tx1" => SchemeSlot::Tx1,
        "bg2" => SchemeSlot::Bg2,
        "tx2" => SchemeSlot::Tx2,
        "accent1" => SchemeSlot::Accent1,
        "accent2" => SchemeSlot::Accent2,
        "accent3" => SchemeSlot::Accent3,
        "accent4" => SchemeSlot::Accent4,
        "accent5" => SchemeSlot::Accent5,
        "accent6" => SchemeSlot::Accent6,
        _ => return None,
    };
    Some(ColorRef::scheme(slot))
}

pub fn master(doc: &DocState) -> Option<&Master> {
    if let Some(place) = layouts::place(doc.selection.target) {
        return doc.doc.masters.get(place.master).map(|m| &**m);
    }
    let slide = doc.doc.slides.get(doc.selection.slide)?;
    doc.doc
        .masters
        .iter()
        .find(|m| m.layout(slide.layout).is_some())
        .or(doc.doc.masters.first())
        .map(|m| &**m)
}

pub fn theme_name(doc: &DocState) -> Option<String> {
    Some(master(doc)?.theme.name.clone())
}

/// Los colores del tema de la diapositiva a la vista.
pub fn theme(doc: &DocState) -> Option<Theme> {
    let colors = &master(doc)?.scheme().colors;
    Some(THEME.map(|(_, slot)| {
        colors
            .get(slot)
            .and_then(|c| gdk::RGBA::parse(format!("#{}", c.hex().trim_start_matches('#'))).ok())
            .unwrap_or(gdk::RGBA::BLACK)
    }))
}

/// El color que `command` cambiaría en la selección, para marcarlo en su paleta. Un degradado, una
/// imagen o un color del tema aclarado no son ninguno de la paleta.
pub fn current(doc: &DocState, command: &str) -> Option<Color> {
    // La diapositiva, o el diseño o el patrón que se cambia.
    let ctx = layouts::context(doc)?;
    let (slide, own) = match layouts::place(doc.selection.target) {
        None => {
            let slide = doc.doc.slides.get(doc.selection.slide)?;
            (Some(&**slide), slide.background.is_some())
        }
        Some(place) => {
            let layouts = &doc.doc.masters.get(place.master)?.layouts;
            let own = |at: usize| layouts.get(at).is_some_and(|l| l.background.is_some());
            (None, place.layout.is_none_or(own))
        }
    };
    if command == "design.background" {
        return match own {
            false => Some(Color::None),
            true => paint(&resolve::background(&ctx, slide).0, None),
        };
    }
    let text = doc.selection.text.as_ref();
    let shape = match text {
        Some(text) => doc.shape(text.shape)?,
        None => doc.shape(*doc.selection.shapes.first()?)?,
    };
    match command {
        "shape.fill" => {
            let style = shape.style.as_ref().map(|s| &s.fill_ref.1);
            paint(&resolve::fill(&ctx, shape).0?, style)
        }
        "shape.line" => {
            let style = shape.style.as_ref().map(|s| &s.line_ref.1);
            match resolve::line(&ctx, shape).0.fill {
                None => Some(Color::None),
                Some(fill) => paint(&fill, style),
            }
        }
        "table.cellFill" => {
            let ShapeKind::Table(table) = &shape.kind else {
                return None;
            };
            let chosen = doc.selection.cells.as_ref().map(|(_, from, _)| *from);
            let (row, col) = text.and_then(|t| t.cell).or(chosen)?;
            // Sin relleno propio, el color es el del diseño de la tabla.
            paint(table.cell(row, col)?.fill.as_ref()?, None)
        }
        "format.color" => match run(doc, &ctx, shape)?.fill {
            None => Some(Color::Theme(1)),
            Some(fill) => paint(&fill, None),
        },
        "format.highlight" => match run(doc, &ctx, shape)?.highlight {
            None => Some(Color::None),
            Some(color) => solid(&color, None),
        },
        _ => None,
    }
}

/// El formato del texto en el cursor, o al principio de lo elegido.
fn run(doc: &DocState, ctx: &Ctx, shape: &Shape) -> Option<RunProps> {
    let (body, at) = match &doc.selection.text {
        Some(text) => {
            let (from, _) = text.ordered();
            let next = usize::from(text.is_range());
            (body_of(doc, text)?, (from.0, from.1 + next))
        }
        None => (shape.text.as_ref()?, (0, 1)),
    };
    let paragraph = body.paragraphs.get(at.0)?;
    Some(resolve::run(
        ctx,
        shape,
        paragraph,
        &edit::props_at(body, at),
    ))
}

/// `style` es el color del estilo de la forma, al que se refieren los rellenos del tema.
pub fn paint(fill: &Fill, style: Option<&ColorRef>) -> Option<Color> {
    match fill {
        Fill::None => Some(Color::None),
        Fill::Solid { color } => solid(color, style),
        _ => None,
    }
}

fn solid(color: &ColorRef, style: Option<&ColorRef>) -> Option<Color> {
    if !color.mods.is_empty() {
        return None;
    }
    match &color.base {
        ColorBase::Rgb { rgb } if rgb.a == 255 => {
            let part = |v: u8| f32::from(v) / 255.0;
            let color = gdk::RGBA::new(part(rgb.r), part(rgb.g), part(rgb.b), 1.0);
            Some(Color::Fixed(color))
        }
        ColorBase::Scheme { slot } => {
            let index = match slot {
                SchemeSlot::Bg1 | SchemeSlot::Lt1 => 0,
                SchemeSlot::Tx1 | SchemeSlot::Dk1 => 1,
                SchemeSlot::Bg2 | SchemeSlot::Lt2 => 2,
                SchemeSlot::Tx2 | SchemeSlot::Dk2 => 3,
                SchemeSlot::Accent1 => 4,
                SchemeSlot::Accent2 => 5,
                SchemeSlot::Accent3 => 6,
                SchemeSlot::Accent4 => 7,
                SchemeSlot::Accent5 => 8,
                SchemeSlot::Accent6 => 9,
                SchemeSlot::PhClr => return solid(style?, None),
                SchemeSlot::Hlink | SchemeSlot::FolHlink => return None,
            };
            Some(Color::Theme(index))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::Session;
    use serde_json::json;

    #[test]
    fn chosen_color_is_the_current_one() {
        let mut session = Session::new();
        session.execute("file.new", &json!({})).unwrap();
        let text = json!({"rect": [10, 10, 100, 100], "text": "Abejas"});
        session.execute("insert.textBox", &text).unwrap();
        for command in ["shape.fill", "shape.line", "format.color"] {
            for (color, index) in [("accent2", 5), ("bg1", 0)] {
                session.execute(command, &json!({"color": color})).unwrap();
                let now = current(session.active().unwrap(), command);
                assert_eq!(now, Some(Color::Theme(index)), "{command} {color}");
            }
        }
        let none = json!({"none": true});
        session.execute("shape.fill", &none).unwrap();
        let doc = session.active().unwrap();
        assert_eq!(current(doc, "shape.fill"), Some(Color::None));
        assert_eq!(current(doc, "format.highlight"), Some(Color::None));
        assert_eq!(current(doc, "design.background"), Some(Color::None));
    }
}
