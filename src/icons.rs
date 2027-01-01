//! Los iconos de la app se conservan mientras está abierta. GTK (4.14 y 4.22) los carga en otro hilo
//! y, si el último en soltar uno es ese hilo justo cuando se vuelve a pedir, la app se cierra
//! (`icon_cache_lookup`). Con uno siempre en uso no pasa, y no se cargan dos veces.
use std::{cell::RefCell, collections::HashMap};

use adw::prelude::*;
use gtk::{gio, glib};

thread_local! {
    static KEPT: RefCell<HashMap<(glib::GString, i32, i32), gtk::IconPaintable>> = RefCell::default();
}

/// Conserva los de un widget y lo que lleva dentro, cuando ya se ha dibujado.
pub fn keep(root: &impl IsA<gtk::Widget>) {
    let root = root.as_ref().downgrade();
    glib::idle_add_local_once(move || {
        if let Some(root) = root.upgrade() {
            walk(&root, &gtk::IconTheme::for_display(&root.display()));
        }
    });
}

fn walk(widget: &gtk::Widget, theme: &gtk::IconTheme) {
    if let Some(image) = widget.downcast_ref::<gtk::Image>()
        && let Some(name) = image.icon_name()
    {
        let size = match (image.pixel_size(), image.icon_size()) {
            (size, _) if size > 0 => size,
            (_, gtk::IconSize::Large) => 32,
            _ => 16,
        };
        let scale = image.scale_factor();
        KEPT.with_borrow_mut(|kept| {
            kept.entry((name.clone(), size, scale)).or_insert_with(|| {
                // Lo mismo que pide la imagen, para que sea el mismo icono.
                theme.lookup_by_gicon(
                    &gio::ThemedIcon::new(&name),
                    size,
                    scale,
                    image.direction(),
                    gtk::IconLookupFlags::PRELOAD,
                )
            });
        });
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        walk(&widget, theme);
        child = widget.next_sibling();
    }
}
