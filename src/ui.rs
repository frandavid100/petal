//! Piezas pequeñas de la interfaz: botones y filas de menú.
use adw::prelude::*;

use crate::t;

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

/// Pide un nombre, que no puede quedar vacío.
pub fn ask_name(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    old: &str,
    done: impl Fn(String) + 'static,
) {
    let dialog = adw::AlertDialog::new(Some(title), None);
    let entry = gtk::Entry::new();
    entry.set_text(old);
    entry.set_activates_default(true);
    entry.update_property(&[gtk::accessible::Property::Label(t!("Name"))]);
    dialog.set_extra_child(Some(&entry));
    dialog.set_focus(Some(&entry));
    dialog.add_responses(&[("cancel", t!("Cancel")), ("save", t!("Save"))]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    let check = {
        let dialog = dialog.downgrade();
        move |entry: &gtk::Entry| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_response_enabled("save", !entry.text().trim().is_empty());
            }
        }
    };
    check(&entry);
    entry.connect_changed(check);
    dialog.connect_response(Some("save"), move |_, _| {
        done(entry.text().trim().to_owned());
    });
    dialog.present(Some(parent));
}
