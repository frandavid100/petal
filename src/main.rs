//! Petal: presentaciones para GNOME sobre el motor de DeckCraft.
// En Windows, sin una ventana de terminal detrás.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod animations;
mod bring;
mod canvas;
mod chart;
mod check;
mod clips;
mod colors;
mod crop;
mod diagram;
mod drawing;
mod engine;
mod files;
mod footers;
mod graphics;
mod history;
mod hits;
mod i18n;
mod icons;
mod layouts;
mod links;
mod looks;
mod losses;
mod memory;
mod motion;
mod passwords;
mod pins;
mod placeholder;
mod platform;
mod preferences;
mod print;
mod reader;
mod recent;
mod recovery;
mod review;
mod search;
mod sections;
#[cfg(test)]
mod sessions;
mod shadow;
mod show;
mod shows;
mod sidebar;
mod slide_size;
mod spacing;
mod start;
mod structure;
mod tab;
mod tables;
mod theme;
mod toolbar;
mod ui;
mod updates;
mod window;
#[cfg(test)]
mod workday;

use std::path::PathBuf;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

const APP_ID: &str = "io.github.frandavid100.petal";
const DEVEL_ID: &str = "io.github.frandavid100.petal.Devel";

/// ¿Es el Flatpak de prueba, que se instala junto a la versión publicada? Es el mismo ejecutable.
pub fn is_devel() -> bool {
    std::env::var("FLATPAK_ID").is_ok_and(|id| id == DEVEL_ID)
}

pub fn app_id() -> &'static str {
    if is_devel() { DEVEL_ID } else { APP_ID }
}

/// Los textos de los marcadores vacíos, que el motor da en inglés.
pub fn prompt(text: &str) -> String {
    match text {
        "Click to add title" => t!("Click to add title"),
        "Click to add subtitle" => t!("Click to add subtitle"),
        "Click to add text" => t!("Click to add text"),
        "Click to add picture" | "Click icon to add picture" => t!("Click to add picture"),
        "Click to add content" => t!("Click to add content"),
        "Click icon to add table" => t!("Click to add a table"),
        "Click icon to add chart" => t!("Click to add a chart"),
        other => return other.to_string(),
    }
    .to_string()
}

/// Los textos de muestra de los diseños, que casi todos los archivos traen en inglés.
pub fn sample(text: &str) -> Option<&'static str> {
    Some(match text {
        "Click to edit Master title style" => t!("Click to add title"),
        "Click to edit Master subtitle style" => t!("Click to add subtitle"),
        "Click to edit Master text styles" => t!("Click to add text"),
        "Second level" => t!("Second level"),
        "Third level" => t!("Third level"),
        "Fourth level" => t!("Fourth level"),
        "Fifth level" => t!("Fifth level"),
        _ => return None,
    })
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
    let installed = platform::share().map(|share| share.join("icons"));
    let source = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
    let theme = gtk::IconTheme::for_display(display);
    for folder in installed.into_iter().chain([source]).filter(|p| p.is_dir()) {
        theme.add_search_path(folder);
    }
}

fn main() -> glib::ExitCode {
    graphics::choose();
    memory::start();
    platform::prepare();
    if cfg!(target_os = "macos") && gtk::init().is_ok() {
        // Al arrancar, GTK crea la barra de menús de macOS: ya tiene que saber traducirla.
        platform::translate();
    }
    let app = application();
    // Lo usan las pruebas de los paquetes.
    let args: Vec<_> = std::env::args_os().collect();
    if let [_, flag, folder, media @ ..] = args.as_slice()
        && flag == "--check-package"
    {
        let media = media.iter().map(PathBuf::from).collect();
        return check::run(&app, folder.into(), media);
    }
    let code = app.run();
    recovery::finish();
    code
}

fn application() -> adw::Application {
    glib::set_application_name("Petal");
    let app = adw::Application::builder()
        .application_id(app_id())
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_startup(|app| {
        let Some(display) = gdk::Display::default() else {
            return;
        };
        load_icons(&display);
        icons::keep(&display);
        platform::translate();
        let css = gtk::CssProvider::new();
        css.load_from_string(concat!(
            include_str!("style.css"),
            include_str!("theme-selector.css")
        ));
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        if graphics::without_card() {
            let css = gtk::CssProvider::new();
            css.load_from_string(graphics::STYLE);
            // Por encima del de posy-ui, que se carga después.
            gtk::style_context_add_provider_for_display(
                &display,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
        // Con alto contraste, las miniaturas llevan un borde que se ve. Por encima de los otros dos estilos.
        let contrast = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &display,
            &contrast,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2,
        );
        let style = adw::StyleManager::default();
        let update = move |style: &adw::StyleManager| {
            contrast.load_from_string(if style.is_high_contrast() {
                include_str!("high-contrast.css")
            } else {
                ""
            });
        };
        update(&style);
        style.connect_high_contrast_notify(update);
        gtk::Window::set_default_icon_name(app_id());
        posy_ui::access::show_spin_rows();
        theme::restore();
        recovery::start();
        #[cfg(not(target_os = "linux"))]
        gio::spawn_blocking(show::media::clean);
        updates::start(app);
        start::watch();
        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(|_, _| {
            glib::spawn_future_local(window::Window::quit());
            platform::wake();
        });
        app.add_action(&quit);
        if cfg!(target_os = "macos") {
            // La entrada que GTK pone en el menú de la aplicación.
            let about = gio::SimpleAction::new("about", None);
            about.connect_activate(glib::clone!(
                #[weak]
                app,
                move |_, _| {
                    let window = window::Window::active(&app).window.clone();
                    window.present();
                    let _ = gtk::prelude::WidgetExt::activate_action(&window, "win.about", None);
                }
            ));
            app.add_action(&about);
        }
    });
    app.connect_activate(|app| window::Window::active(app).window.present());
    app.connect_open(|app, list, _| {
        let window = window::Window::active(app);
        window.window.present();
        window.open(list.iter().filter_map(|f| f.path()).collect());
        platform::wake();
    });
    app
}
