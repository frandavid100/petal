//! El tema claro u oscuro: el selector del Editor de textos de GNOME, como en Leaf.
use adw::prelude::*;

use crate::{preferences, t};

/// Pone el tema elegido la última vez.
pub fn restore() {
    adw::StyleManager::default().set_color_scheme(match preferences::read("theme").as_str() {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    });
}

fn choose(scheme: adw::ColorScheme) {
    adw::StyleManager::default().set_color_scheme(scheme);
    let mode = match scheme {
        adw::ColorScheme::ForceLight => "light",
        adw::ColorScheme::ForceDark => "dark",
        _ => "system",
    };
    preferences::write("theme", mode);
}

pub fn selector() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("petal-theme-selector");
    let mut first: Option<gtk::CheckButton> = None;
    for (scheme, class, label) in [
        (adw::ColorScheme::Default, "follow", t!("Follow System")),
        (adw::ColorScheme::ForceLight, "light", t!("Light")),
        (adw::ColorScheme::ForceDark, "dark", t!("Dark")),
    ] {
        let button = gtk::CheckButton::new();
        button.add_css_class("theme-selector");
        button.add_css_class(class);
        button.set_hexpand(true);
        button.set_halign(gtk::Align::Center);
        button.set_focus_on_click(false);
        button.set_tooltip_text(Some(label));
        button.update_property(&[gtk::accessible::Property::Label(label)]);
        button.set_group(first.as_ref());
        first.get_or_insert_with(|| button.clone());
        // Cada menú tiene su selector: al mostrarse, marca el tema que hay.
        button.connect_map(move |b| {
            if adw::StyleManager::default().color_scheme() == scheme {
                b.set_active(true);
            }
        });
        button.connect_toggled(move |b| {
            if b.is_active() && adw::StyleManager::default().color_scheme() != scheme {
                choose(scheme);
            }
        });
        row.append(&button);
    }
    row
}
