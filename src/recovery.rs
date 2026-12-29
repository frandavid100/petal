//! Copias de recuperación. El motor les da forma y las borra al guardar o cerrar; aquí se decide
//! cuándo se escriben, fuera del hilo de la interfaz.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use deckcraft_engine::{DocState, Session, cmd::file, model::Presentation, recovery};
use gtk::{gio, glib};

use crate::{engine, window::Window};

/// Lo más que se puede perder, en segundos.
const EVERY: u32 = 30;

thread_local! {
    /// Lo último que se escribió de cada presentación.
    static WRITTEN: RefCell<HashMap<u64, Arc<Presentation>>> = RefCell::default();
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Lo tiene quien escribe una copia. Verdadero cuando ya no se debe escribir ninguna más.
static WRITING: Mutex<bool> = Mutex::new(false);

pub struct Copy {
    pub uid: u64,
    pub path: Option<PathBuf>,
    /// Cuándo se escribió, en segundos desde 1970.
    pub saved: i64,
}

fn folder() -> PathBuf {
    glib::user_data_dir().join("petal/recovery")
}

pub fn start() {
    engine::session(|s| s.recovery_dir = Some(folder()));
    clean_locks(&folder());
    glib::timeout_add_seconds_local(EVERY, || {
        save();
        glib::ControlFlow::Continue
    });
}

/// Borra los bloqueos de los Petal que ya no están en marcha.
fn clean_locks(folder: &Path) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        if path.extension().is_some_and(|e| e == "lock") && !is_locked(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn is_locked(path: &Path) -> bool {
    File::open(path).is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Al salir ya se ha decidido qué hacer con todos los cambios: no hace falta ninguna copia.
pub fn finish() {
    if let Ok(mut closed) = WRITING.lock() {
        *closed = true;
        for uid in WRITTEN.take().into_keys() {
            recovery::discard(&folder(), uid);
        }
    }
}

/// Escribe las presentaciones que han cambiado desde su última copia.
fn save() {
    if BUSY.get() {
        return;
    }
    let mut due = vec![];
    WRITTEN.with_borrow_mut(|written| {
        written.retain(|uid, _| engine::read(*uid, |_| ()).is_some());
        for tab in Window::every_tab() {
            let uid = tab.uid.get();
            let doc = engine::read(uid, |d| d.is_dirty().then(|| d.doc.clone())).flatten();
            let Some(doc) = doc else { continue };
            if written.get(&uid).is_some_and(|old| Arc::ptr_eq(old, &doc)) {
                continue;
            }
            written.insert(uid, doc.clone());
            due.push((uid, doc, tab.path()));
        }
    });
    if due.is_empty() {
        return;
    }
    BUSY.set(true);
    glib::spawn_future_local(async move {
        for (uid, doc, path) in due {
            let result = gio::spawn_blocking(move || write(&folder(), uid, doc, path)).await;
            if !matches!(result, Ok(Ok(()))) {
                eprintln!("petal: copia de recuperación: {result:?}");
                WRITTEN.with_borrow_mut(|written| written.remove(&uid));
            }
            // Mientras se escribía, se pudo guardar o cerrar.
            if engine::read(uid, |d| d.is_dirty()) != Some(true) {
                recovery::discard(&folder(), uid);
            }
        }
        BUSY.set(false);
    });
}

fn write(
    folder: &Path,
    uid: u64,
    doc: Arc<Presentation>,
    path: Option<PathBuf>,
) -> Result<(), String> {
    let closed = WRITING.lock().map_err(|e| e.to_string())?;
    if *closed {
        return Ok(());
    }
    // El motor escribe las copias de una sesión entera: se le da una solo con esta presentación.
    let path = path.map(|p| p.to_string_lossy().into_owned());
    let mut state = DocState::new(Presentation::default(), path, String::new());
    state.uid = uid;
    state.doc = doc;
    let mut session = Session::new();
    session.add_document(state);
    recovery::save(&session, folder)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Las copias que nadie tiene abiertas, de la más reciente a la más antigua. Lee el disco.
pub fn list(open: &[u64]) -> Vec<Copy> {
    list_in(&folder(), open)
}

fn list_in(folder: &Path, open: &[u64]) -> Vec<Copy> {
    let mut copies: Vec<Copy> = recovery::list(folder)
        .into_iter()
        .filter(|(uid, about)| {
            // Otro Petal en marcha tiene bloqueado su archivo: esas copias son suyas.
            let lock = |owner: u64| folder.join(format!("owner-{owner}.lock"));
            let busy = about["owner"].as_u64().is_some_and(|o| is_locked(&lock(o)));
            !busy && !open.contains(uid)
        })
        .map(|(uid, about)| Copy {
            uid,
            path: about["path"].as_str().map(PathBuf::from),
            saved: about["saved"].as_i64().unwrap_or(0),
        })
        .collect();
    copies.sort_by_key(|copy| std::cmp::Reverse((copy.saved, copy.uid)));
    copies
}

/// Lee una copia sin abrirla. Lee el disco.
pub fn read(uid: u64) -> Result<Presentation, String> {
    read_in(&folder(), uid)
}

fn read_in(folder: &Path, uid: u64) -> Result<Presentation, String> {
    let path = folder.join(format!("{uid}.deckcraft"));
    file::read_presentation_file(&path.to_string_lossy())
        .map(|loaded| loaded.doc)
        .map_err(|e| e.to_string())
}

/// Abre una copia como presentación sin guardar. Conserva su número, así que la copia sigue en el
/// disco hasta que se guarde o se cierre. Falso si ya estaba abierta.
pub fn adopt(copy: &Copy, doc: Presentation) -> bool {
    if engine::read(copy.uid, |_| ()).is_some() {
        return false;
    }
    let path = copy.path.as_ref().map(|p| p.to_string_lossy().into_owned());
    let mut state = DocState::new(doc, path, String::new());
    state.uid = copy.uid;
    state.saved_doc = Arc::default();
    engine::session(|s| s.add_document(state));
    true
}

pub fn discard(uid: u64) {
    recovery::discard(&folder(), uid);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_comes_back() {
        let folder = std::env::temp_dir().join(format!("petal-copias-{}", std::process::id()));
        let mut session = Session::new();
        session.execute("file.new", &serde_json::json!({})).unwrap();
        let doc = session.active().unwrap().doc.clone();
        write(&folder, 7, doc.clone(), Some("/a/Charla.pptx".into())).unwrap();
        let (uid, about) = recovery::list(&folder).remove(0);
        assert_eq!((uid, about["path"].as_str()), (7, Some("/a/Charla.pptx")));
        assert_eq!(read_in(&folder, 7).unwrap().slides.len(), doc.slides.len());
        // Es de este proceso, que sigue en marcha: no se ofrece.
        assert!(list_in(&folder, &[]).is_empty());
        // Tras un cierre inesperado, su dueño ya no existe.
        std::fs::write(folder.join("7.json"), r#"{"saved": 5, "owner": 1}"#).unwrap();
        assert_eq!(list_in(&folder, &[]).len(), 1);
        assert!(list_in(&folder, &[7]).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
