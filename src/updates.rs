//! Actualizar Petal desde dentro, solo en Mac. En los demás sistemas no se ofrece nada: allí
//! actualiza la tienda o el instalador.
use gtk::{gio, prelude::*};
use posy_ui::updates::Updates;

use crate::t;

/// Se llama en `startup`. Sin actualizador no crea las órdenes, y el menú no las enseña.
pub fn start(app: &adw::Application) {
    let Some(updates) = Updates::start() else {
        return;
    };
    let automatic = gio::SimpleAction::new_stateful(
        "update-automatically",
        None,
        &updates.automatic().to_variant(),
    );
    let kept = updates.clone();
    automatic.connect_activate(move |action, _| {
        kept.set_automatic(!kept.automatic());
        action.set_state(&kept.automatic().to_variant());
    });
    app.add_action(&automatic);
    let check = gio::SimpleAction::new("update", None);
    check.connect_activate(move |_, _| updates.check());
    app.add_action(&check);
}

/// La sección del menú principal, si la app puede actualizarse.
pub fn section() -> Option<gio::Menu> {
    let app = gio::Application::default()?;
    app.lookup_action("update")?;
    let menu = gio::Menu::new();
    menu.append(Some(t!("Check for Updates…")), Some("app.update"));
    menu.append(
        Some(t!("Check for Updates Automatically")),
        Some("app.update-automatically"),
    );
    Some(menu)
}
