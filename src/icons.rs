//! Los iconos de la app se conservan mientras está abierta. GTK (4.14 a 4.24) recuerda los cien
//! últimos y los carga en otros hilos. Si uno de ellos suelta el más antiguo, que nadie usa, justo
//! cuando se vuelve a pedir, GTK lo da ya borrado y la app se cierra (`icon_cache_lookup`).
use std::cell::RefCell;

use adw::prelude::*;
use gtk::{IconLookupFlags, gdk, gio};

thread_local! {
    static KEPT: RefCell<Vec<gtk::IconPaintable>> = const { RefCell::new(Vec::new()) };
}

/// Antes de la primera ventana, cuando aún no los carga nadie.
pub fn keep(display: &gdk::Display) {
    let theme = gtk::IconTheme::for_display(display);
    let monitors = display.monitors();
    let monitors = monitors.iter::<gdk::Monitor>().flatten();
    let mut scales: Vec<i32> = monitors.map(|m| m.scale_factor()).collect();
    scales.push(1);
    scales.sort_unstable();
    scales.dedup();
    let direction = gtk::Widget::default_direction();
    let mut kept = vec![];
    let drawing = gtk::Snapshot::new();
    for name in NAMES {
        // Lo mismo que piden los botones y las imágenes, para que sea el mismo icono.
        let icon = gio::ThemedIcon::new(name);
        for scale in &scales {
            let find = |flags| theme.lookup_by_gicon(&icon, 16, *scale, direction, flags);
            let loading = find(IconLookupFlags::PRELOAD);
            // Espera a que se cargue: GTK 4.24 no siempre aguanta varios a la vez.
            loading.snapshot(&drawing, 16.0, 16.0);
            kept.extend([loading, find(IconLookupFlags::empty())]);
        }
    }
    KEPT.set(kept);
}

/// Los de Petal, los de posy-ui y los que pone libadwaita en las ventanas.
const NAMES: &[&str] = &[
    "adw-external-link-symbolic",
    "dialog-warning-symbolic",
    "document-edit-symbolic",
    "edit-clear-symbolic",
    "edit-find-replace-symbolic",
    "edit-find-symbolic",
    "edit-redo-symbolic",
    "edit-undo-symbolic",
    "emblem-system-symbolic",
    "format-indent-less-symbolic",
    "format-indent-more-symbolic",
    "format-justify-center-symbolic",
    "format-justify-fill-symbolic",
    "format-justify-left-symbolic",
    "format-justify-right-symbolic",
    "format-text-bold-symbolic",
    "format-text-italic-symbolic",
    "format-text-strikethrough-symbolic",
    "format-text-underline-symbolic",
    "go-down-symbolic",
    "go-next-symbolic",
    "go-previous-symbolic",
    "go-up-symbolic",
    "list-add-symbolic",
    "list-drag-handle-symbolic",
    "list-remove-symbolic",
    "media-playback-pause-symbolic",
    "media-playback-start-symbolic",
    "media-playback-stop-symbolic",
    "object-select-symbolic",
    "open-menu-symbolic",
    "pan-down-symbolic",
    "pan-end-symbolic",
    "pan-start-symbolic",
    "pan-up-symbolic",
    "petal-animation-symbolic",
    "petal-arrange-symbolic",
    "petal-notes-symbolic",
    "petal-present-symbolic",
    "petal-subscript-symbolic",
    "petal-superscript-symbolic",
    "petal-textbox-symbolic",
    "sidebar-show-symbolic",
    "system-lock-screen-symbolic",
    "tools-check-spelling-symbolic",
    "user-trash-symbolic",
    "video-x-generic-symbolic",
    "view-list-bullet-symbolic",
    "view-list-ordered-symbolic",
    "view-more-symbolic",
    "view-refresh-symbolic",
    "video-x-generic-symbolic",
    "window-close-symbolic",
    "window-maximize-symbolic",
    "window-minimize-symbolic",
    "window-restore-symbolic",
    "x-office-presentation-symbolic",
    "zoom-in-symbolic",
    "zoom-out-symbolic",
];

#[cfg(test)]
mod tests {
    use super::NAMES;

    /// Los iconos que se nombran en el código están en la lista.
    #[test]
    fn every_icon_is_kept() {
        fn read(folder: &std::path::Path, missing: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    read(&path, missing);
                } else if let Ok(text) = std::fs::read_to_string(&path) {
                    let names = text.split('"').filter(|t| t.ends_with("-symbolic"));
                    let named =
                        |t: &&str| t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
                    let new = names
                        .filter(named)
                        .filter(|t| t.len() > 9 && !NAMES.contains(t));
                    missing.extend(new.map(String::from));
                }
            }
        }
        let mut missing = vec![];
        read(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut missing,
        );
        assert!(missing.is_empty(), "añade a NAMES: {missing:?}");
    }
}
