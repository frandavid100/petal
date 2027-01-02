//! La única sesión del motor, compartida por todas las pestañas para que se pueda
//! copiar de una presentación a otra. El documento, el historial y la selección son suyos.
use std::{cell::RefCell, sync::Arc};

use deckcraft_engine::{
    DocState, HistoryEntry, Selection, Session, Target, UiRequest,
    model::{Presentation, ShapeKind},
    undo_cost,
};
use serde_json::Value;

use crate::{shadow, tables};

thread_local! {
    static SESSION: RefCell<Session> = RefCell::new(new_session());
}

fn new_session() -> Session {
    let mut session = Session::new();
    session.prefs.author = gtk::glib::real_name().to_string_lossy().into_owned();
    session.prefs.units = deckcraft_engine::geom::Unit::Centimeters;
    session
}

/// Usa la sesión sin cambiar de documento.
pub fn session<T>(f: impl FnOnce(&mut Session) -> T) -> T {
    SESSION.with(|s| f(&mut s.borrow_mut()))
}

/// Usa la sesión con el documento `uid` activo.
pub fn with<T>(uid: u64, f: impl FnOnce(&mut Session) -> T) -> T {
    session(|s| {
        if let Some(i) = s.documents().iter().position(|d| d.uid == uid)
            && s.active_index() != Some(i)
        {
            s.set_active(i);
        }
        f(s)
    })
}

/// Lee el estado del documento `uid` sin activarlo.
pub fn read<T>(uid: u64, f: impl FnOnce(&DocState) -> T) -> Option<T> {
    session(|s| s.documents().iter().find(|d| d.uid == uid).map(f))
}

/// Como `step`, para un cambio que siempre se puede hacer.
pub fn edit(uid: u64, label: &str, change: impl FnOnce(&mut Presentation, &Selection)) {
    step(uid, label, |doc, selection| {
        change(doc, selection);
        Some(())
    });
}

/// Ejecuta una orden sobre el documento `uid`.
pub fn run(uid: u64, command: &str, params: Value) -> Result<Value, String> {
    // Estas las hace Petal: las del motor cambian más de lo que se pide.
    match command {
        "table.borders" => return tables::set_borders(uid, &params).map(|()| Value::Null),
        "table.style" => return tables::set_style(uid, &params).map(|()| Value::Null),
        "shape.effects" => return shadow::set(uid, &params).map(|()| Value::Null),
        _ => {}
    }
    let (result, requests) = with(uid, |s| {
        let result = s.execute(command, &params).map_err(|e| e.to_string());
        (result, std::mem::take(&mut s.ui_requests))
    });
    // Una orden puede contestar con un aviso para la interfaz; sus diálogos no existen aquí.
    for request in requests {
        if let UiRequest::Message { text } = request
            && result.is_ok()
        {
            return Err(text);
        }
    }
    result
}

/// Un cambio que el motor no tiene como orden, en un paso que se puede deshacer. Nada, y sin
/// cambiar nada, si `change` no devuelve nada.
pub fn step<T>(
    uid: u64,
    label: &str,
    change: impl FnOnce(&mut Presentation, &mut Selection) -> Option<T>,
) -> Option<T> {
    with(uid, |s| {
        let before = s.doc().ok()?;
        let (doc, selection) = (before.doc.clone(), before.selection.clone());
        let mut done = None;
        let edited = s.edit(|doc, selection| {
            done = change(doc, selection);
            Ok(())
        });
        if let Err(error) = edited {
            eprintln!("petal: {error}");
        }
        let state = s.doc_mut().ok()?;
        if done.is_none() {
            (state.doc, state.selection) = (doc, selection);
            return None;
        }
        let cost = undo_cost(&doc, &state.doc);
        let history = &mut state.history;
        history.costs.insert(Arc::as_ptr(&doc) as usize, cost);
        history.redo.clear();
        history.undo.push(HistoryEntry {
            label: label.into(),
            doc,
            selection,
            vertex_kind: None,
        });
        done
    })
}

/// Como `step`, para un cambio que siempre se hace.
pub fn change(
    uid: u64,
    label: &str,
    run: impl FnOnce(&mut Presentation, &mut Selection),
) -> Option<()> {
    step(uid, label, |doc, selection| {
        run(doc, selection);
        Some(())
    })
}

/// ¿Se puede ejecutar ahora la orden? El motor acepta las de tablas y de imágenes con cualquier
/// objeto elegido y falla después; aquí se exige que lo elegido sea lo que dicen.
pub fn enabled(uid: u64, command: &str) -> bool {
    let kind = read(uid, |d| {
        // Mientras se cambia un diseño, estas irían a la diapositiva que no se ve.
        let of_slide = ["slide.", "transition.", "animation."];
        if d.selection.target != Target::Slides && of_slide.iter().any(|c| command.starts_with(c)) {
            return false;
        }
        let mut kinds = d
            .selection
            .shapes
            .iter()
            .filter_map(|id| d.shape(*id))
            .map(|s| &s.kind);
        match command.split('.').next() {
            Some("table") => kinds.any(|k| matches!(k, ShapeKind::Table(_))),
            Some("picture") => kinds.any(|k| matches!(k, ShapeKind::Picture { .. })),
            _ if command == "shape.effects" => shadow::can(d),
            // No tienen relleno ni borde suyos: se verían en pantalla y no se guardarían.
            _ if matches!(command, "shape.fill" | "shape.line") => !kinds.any(holds_foreign),
            _ => true,
        }
    });
    if kind != Some(true) {
        return false;
    }
    with(uid, |s| {
        deckcraft_engine::find_command(command).is_some_and(|c| (c.enabled)(s).is_ok())
    })
}

/// ¿Es, o contiene, una tabla, un gráfico o un objeto incrustado?
fn holds_foreign(kind: &ShapeKind) -> bool {
    match kind {
        ShapeKind::Table(_) | ShapeKind::Chart(_) | ShapeKind::Opaque { .. } => true,
        ShapeKind::Group { children, .. } => children.iter().any(|s| holds_foreign(&s.kind)),
        _ => false,
    }
}

/// Da la presentación por no guardada.
pub fn forget_saved(uid: u64) {
    session(|s| {
        let nothing = std::sync::Arc::default();
        let _ = deckcraft_engine::cmd::file::mark_saved_snapshot(s, uid, nothing, None);
    });
}

pub fn close_now(uid: u64) {
    session(|s| {
        if let Some(i) = s.documents().iter().position(|d| d.uid == uid) {
            s.close_document(i);
        }
    });
}

pub fn close(uid: u64) {
    close_now(uid);
    crate::recovery::discard(uid);
    // Las imágenes de una presentación grande dejan cientos de MB sin devolver al sistema. Se espera
    // a que la pestaña haya desaparecido.
    gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(1), || {
        deckcraft_engine::render::forget_unused_images();
        crate::memory::used();
    });
}
