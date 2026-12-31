//! Presentaciones recientes, en la lista de GTK de cada persona, y sus miniaturas.
use gtk::{gio, glib, prelude::*};
use posy_ui::thumbnails;
use std::{cell::RefCell, collections::HashMap, path::Path, rc::Rc};

use crate::{
    drawing::{self, Lane},
    engine, t,
    tab::Tab,
};

pub const APP_NAME: &str = "Petal";
const LIMIT: usize = 10;
/// El doble del ancho con que se ven.
const THUMBNAIL: f64 = 336.0;

thread_local! {
    // Todas las ventanas muestran la misma lista: comparten un solo menú.
    static MENU: gio::Menu = {
        let menu = gio::Menu::new();
        let weak = menu.downgrade();
        gtk::RecentManager::default().connect_changed(move |_| {
            if let Some(menu) = weak.upgrade() {
                fill(&menu);
            }
        });
        fill(&menu);
        menu
    };
    /// La última vez que se pidió la miniatura de cada archivo: solo vale esa.
    static ASKED: RefCell<HashMap<glib::GString, u32>> = RefCell::default();
}

pub fn menu() -> gio::Menu {
    MENU.with(Clone::clone)
}

/// Solo las que abrió Petal: la lista es de todas las aplicaciones.
fn own() -> Vec<gtk::RecentInfo> {
    let mut items: Vec<_> = gtk::RecentManager::default()
        .items()
        .into_iter()
        .filter(|item| item.has_application(APP_NAME))
        .collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.modified().to_unix()));
    items
}

fn fill(menu: &gio::Menu) {
    menu.remove_all();
    let files: Vec<_> = own()
        .into_iter()
        .filter(|item| item.exists())
        .take(LIMIT)
        .filter_map(|item| Some((item.uri(), gio::File::for_uri(&item.uri()).path()?)))
        .collect();
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let list = gio::Menu::new();
    if files.is_empty() {
        // La acción no existe: la entrada es solo un aviso en gris.
        list.append(Some(t!("No Recent Presentations")), Some("win.no-recent"));
    }
    for (uri, path) in &files {
        let mut label = name(path);
        let repeated = files.iter().filter(|(_, p)| name(p) == label).count() > 1;
        if repeated && let Some(folder) = path.parent() {
            label = format!("{label} — {}", name(folder));
        }
        // Un guion bajo suelto marcaría una tecla de acceso.
        let item = gio::MenuItem::new(Some(&label.replace('_', "__")), None);
        item.set_action_and_target_value(Some("win.open-recent"), Some(&uri.to_variant()));
        list.append_item(&item);
    }
    menu.append_section(None, &list);
    if !files.is_empty() {
        let clear = gio::Menu::new();
        clear.append(
            Some(t!("Clear Recent Presentations")),
            Some("win.clear-recent"),
        );
        menu.append_section(None, &clear);
    }
}

/// Apunta el archivo de `tab`, recién abierto o guardado, y guarda la miniatura de su primera
/// diapositiva. Si tiene contraseña no guarda ninguna, y borra la que hubiera.
pub fn remember(path: &Path, tab: &Rc<Tab>) {
    let (kind, _) = gio::content_type_guess(Some(path), None::<&[u8]>);
    let kind =
        gio::content_type_get_mime_type(&kind).unwrap_or_else(|| "application/octet-stream".into());
    let data = gtk::RecentData::new(None, None, &kind, APP_NAME, "petal %u", &[], false);
    let uri = gio::File::for_path(path).uri();
    gtk::RecentManager::default().add_full(&uri, &data);
    let turn = ASKED.with_borrow_mut(|asked| {
        let turn = asked.entry(uri.clone()).or_default();
        *turn += 1;
        *turn
    });
    if tab.file_password.borrow().is_some() {
        thumbnails::keep(APP_NAME, &uri, None);
        return;
    }
    let doc = engine::read(tab.uid.get(), |d| d.doc.clone()).filter(|d| !d.slides.is_empty());
    let Some(doc) = doc else { return };
    glib::spawn_future_local(async move {
        let job = move || drawing::thumbnail(&doc, 0, THUMBNAIL);
        let image = drawing::run(Lane::Thumbnails, job).await;
        // Mientras se dibujaba se ha podido guardar otra vez, ya con contraseña.
        let last = ASKED.with_borrow(|asked| asked.get(&uri) == Some(&turn));
        if last && let Some(image) = image.and_then(drawing::texture) {
            thumbnails::keep(APP_NAME, &uri, Some(image.upcast_ref()));
        }
    });
}

pub fn clear() {
    for item in own() {
        let _ = gtk::RecentManager::default().remove_item(&item.uri());
    }
    thumbnails::clean(APP_NAME);
}
