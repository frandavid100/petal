//! Petal: presentaciones para GNOME sobre el motor de DeckCraft.
mod canvas;
mod drawing;
mod engine;
mod files;
mod i18n;
mod show;
mod sidebar;
mod tab;
mod toolbar;
mod ui;
mod window;

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

pub const APP_ID: &str = "io.github.frandavid100.petal";

/// Los textos de los marcadores vacíos, que el motor da en inglés.
pub fn prompt(text: &str) -> String {
    match text {
        "Click to add title" => t!("Click to add title"),
        "Click to add subtitle" => t!("Click to add subtitle"),
        "Click to add text" => t!("Click to add text"),
        "Click to add picture" | "Click icon to add picture" => t!("Click to add picture"),
        "Click to add content" => t!("Click to add content"),
        other => return other.to_string(),
    }
    .to_string()
}

/// El nombre de los diseños habituales. Los propios de cada archivo se dejan como están.
pub fn layout_name(name: &str) -> &str {
    match name {
        "Title Slide" => t!("Title Slide"),
        "Title and Content" => t!("Title and Content"),
        "Section Header" => t!("Section Header"),
        "Two Content" => t!("Two Content"),
        "Comparison" => t!("Comparison"),
        "Title Only" => t!("Title Only"),
        "Blank" => t!("Blank"),
        "Content with Caption" => t!("Content with Caption"),
        "Picture with Caption" => t!("Picture with Caption"),
        "Title and Vertical Text" => t!("Title and Vertical Text"),
        "Vertical Title and Text" => t!("Vertical Title and Text"),
        other => other,
    }
}

/// Los iconos propios: junto al ejecutable si está instalado, o en el código al desarrollar.
fn load_icons(display: &gdk::Display) {
    let installed = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("share/icons")));
    let source = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
    let theme = gtk::IconTheme::for_display(display);
    for folder in installed.into_iter().chain([source]).filter(|p| p.is_dir()) {
        theme.add_search_path(folder);
    }
}

fn main() -> glib::ExitCode {
    glib::set_application_name("Petal");
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_startup(|_| {
        let Some(display) = gdk::Display::default() else {
            return;
        };
        load_icons(&display);
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        gtk::Window::set_default_icon_name(APP_ID);
    });
    let window: Rc<RefCell<Weak<window::Window>>> = Rc::default();
    let known = window.clone();
    let get = Rc::new(move |app: &adw::Application| {
        let open = known.borrow().upgrade();
        open.unwrap_or_else(|| {
            let window = window::Window::new(app);
            window.new_tab();
            known.replace(Rc::downgrade(&window));
            window
        })
    });
    let make = get.clone();
    app.connect_activate(move |app| make(app).window.present());
    app.connect_open(move |app, list, _| {
        let window = get(app);
        window.window.present();
        window.open(list.iter().filter_map(|f| f.path()).collect());
    });
    app.run()
}
