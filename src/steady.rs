//! Arrastrar pestañas sin que la app se cierre. Cada pestaña lleva su propia barra, y libadwaita
//! (1.9) pierde de vista la que se arrastra si su barra deja de verse o si se abre o cierra otra.
//! Solo se arrastra la que está a la vista, como ya pasaba, y no mientras cambian. Los clics
//! funcionan igual.
use std::cell::Cell;

use adw::prelude::*;
use gtk::{PropagationPhase, StateFlags, glib};

/// Lo que dura abrir o cerrar una pestaña, con margen, en microsegundos.
const CHANGE: i64 = 600_000;

thread_local! {
    /// Hasta cuándo no se empieza a arrastrar.
    static UNTIL: Cell<i64> = const { Cell::new(0) };
}

/// Al pulsar en la barra, decide si se puede arrastrar desde ahí.
pub fn watch(bar: &adw::TabBar) {
    let press = gtk::GestureClick::new();
    press.set_propagation_phase(PropagationPhase::Capture);
    press.connect_pressed(|press, _, x, y| {
        let Some(bar) = press.widget() else { return };
        let ready = glib::monotonic_time() > UNTIL.get() && on_selected(&bar, x, y);
        let phase = if ready {
            PropagationPhase::Bubble
        } else {
            PropagationPhase::None
        };
        each_drag(&bar, &|drag| drag.set_propagation_phase(phase));
        if ready && let Some(view) = bar.downcast_ref::<adw::TabBar>().and_then(|b| b.view()) {
            forget_place(&view);
        }
    });
    bar.add_controller(press);
}

/// Se abre o se cierra una pestaña: lo que se estuviera arrastrando se suelta.
pub fn hold<'a>(bars: impl Iterator<Item = &'a adw::TabBar>) {
    UNTIL.set(glib::monotonic_time() + CHANGE);
    for bar in bars {
        each_drag(bar.upcast_ref(), &|drag| {
            drag.reset();
            drag.set_propagation_phase(PropagationPhase::None);
        });
    }
}

/// La barra recuerda en qué lugar quedó la última que se arrastró y, si la siguiente sale de un
/// tirón, la busca allí, aunque ya no haya tantas. Decirle que la primera está la primera no mueve
/// nada. (De Stem.)
fn forget_place(view: &adw::TabView) {
    let first = view.n_pinned_pages();
    if view.n_pages() > first {
        view.emit_by_name::<()>("page-reordered", &[&view.nth_page(first), &first]);
    }
}

/// ¿Cae ese punto en la pestaña a la vista?
fn on_selected(bar: &gtk::Widget, x: f64, y: f64) -> bool {
    let mut at = bar.pick(x, y, gtk::PickFlags::DEFAULT);
    while let Some(widget) = at {
        if widget.css_name() == "tab" {
            return widget.state_flags().contains(StateFlags::SELECTED);
        }
        at = widget.parent().filter(|w| w != bar);
    }
    false
}

/// Los gestos de arrastrar que trae la barra.
fn each_drag(widget: &gtk::Widget, act: &impl Fn(&gtk::GestureDrag)) {
    if widget.type_().name() == "AdwTabBox" {
        let all = widget.observe_controllers();
        for drag in all.iter::<glib::Object>().flatten() {
            if let Ok(drag) = drag.downcast::<gtk::GestureDrag>() {
                act(&drag);
            }
        }
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        each_drag(&widget, act);
        child = widget.next_sibling();
    }
}
