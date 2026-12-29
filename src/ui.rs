//! Piezas pequeñas de la interfaz: botones, filas de menú y los colores para la paleta.
use deckcraft_engine::DocState;
use gtk::{gdk, prelude::*};
use posy_ui::{Color, palette::Theme};

pub fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

pub fn icon_toggle(icon: &str, label: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::new();
    button.set_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

pub fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

/// Una fila de menú.
pub fn row(text: &str) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    content.append(&label);
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("flat");
    button.add_css_class("menu-row");
    button.add_css_class("posy-row");
    button
}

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
pub fn color_name(color: Color) -> Option<String> {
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

/// Los colores del tema de la diapositiva a la vista.
pub fn theme(doc: &DocState) -> Option<Theme> {
    let slide = doc.doc.slides.get(doc.selection.slide)?;
    let master = doc
        .doc
        .masters
        .iter()
        .find(|m| m.layout(slide.layout).is_some())
        .or(doc.doc.masters.first())?;
    let colors = &master.scheme().colors;
    Some(THEME.map(|(_, slot)| {
        colors
            .get(slot)
            .and_then(|c| gdk::RGBA::parse(format!("#{}", c.hex().trim_start_matches('#'))).ok())
            .unwrap_or(gdk::RGBA::BLACK)
    }))
}
