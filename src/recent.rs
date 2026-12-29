//! Presentaciones recientes, en la lista de GTK de cada persona.
use gtk::{gio, prelude::*};
use std::path::Path;

use crate::t;

const APP_NAME: &str = "Petal";
const LIMIT: usize = 10;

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

pub fn remember(path: &Path) {
    let (kind, _) = gio::content_type_guess(Some(path), None::<&[u8]>);
    let kind =
        gio::content_type_get_mime_type(&kind).unwrap_or_else(|| "application/octet-stream".into());
    let data = gtk::RecentData::new(None, None, &kind, APP_NAME, "petal %u", &[], false);
    gtk::RecentManager::default().add_full(&gio::File::for_path(path).uri(), &data);
}

pub fn clear() {
    for item in own() {
        let _ = gtk::RecentManager::default().remove_item(&item.uri());
    }
}
