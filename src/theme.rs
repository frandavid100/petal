//! El tema claro u oscuro: el selector del Editor de textos de GNOME, como en Leaf.
use adw::prelude::*;
use gtk::glib;
use std::path::PathBuf;

use crate::t;

fn file() -> PathBuf {
    glib::user_config_dir().join("petal/preferences.ini")
}

/// Pone el tema elegido la última vez.
pub fn restore() {
    let saved = glib::KeyFile::new();
    let mode = saved
        .load_from_file(file(), glib::KeyFileFlags::NONE)
        .and_then(|_| saved.string("interface", "theme"));
    adw::StyleManager::default().set_color_scheme(match mode.as_deref() {
        Ok("light") => adw::ColorScheme::ForceLight,
        Ok("dark") => adw::ColorScheme::ForceDark,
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
    let path = file();
    let saved = glib::KeyFile::new();
    let _ = saved.load_from_file(&path, glib::KeyFileFlags::KEEP_COMMENTS);
    saved.set_string("interface", "theme", mode);
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    if let Err(error) = saved.save_to_file(&path) {
        eprintln!("petal: {}: {error}", path.display());
    }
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
