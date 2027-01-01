//! Copias de recuperación. El motor les da forma y las borra al guardar o cerrar; aquí se decide
//! cuándo se escriben, fuera del hilo de la interfaz.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs::{File, TryLockError},
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};

use deckcraft_engine::{DocState, Session, cmd::file, model::Presentation, recovery};
use gtk::{gio, glib};
use posy_ui::Stamp;
use serde_json::json;
use zeroize::Zeroizing;

use crate::{
    engine, files,
    passwords::{self, Error, Password},
    window::Window,
};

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

impl Copy {
    /// Cómo se cree que estaba el archivo de la presentación: como ahora, si no lo ha cambiado nadie
    /// después de escribir la copia.
    pub fn stamp(&self) -> Stamp {
        let path = self.path.as_deref().unwrap_or(Path::new(""));
        let saved = UNIX_EPOCH + Duration::from_secs(self.saved.max(0) as u64 + 1);
        let modified = path.metadata().and_then(|m| m.modified());
        // De la ruta vacía sale la marca de un archivo que no estaba.
        Stamp::of(match modified {
            Ok(modified) if modified > saved => Path::new(""),
            _ => path,
        })
    }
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

/// Rehace la copia de una presentación a la que se le ha cambiado la contraseña.
pub fn renew(uid: u64) {
    WRITTEN.with_borrow_mut(|written| written.remove(&uid));
    recovery::discard(&folder(), uid);
    save();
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
            due.push((uid, doc, tab.path(), Rc::downgrade(&tab)));
        }
    });
    if due.is_empty() {
        return;
    }
    BUSY.set(true);
    let mut changed = false;
    glib::spawn_future_local(async move {
        for (uid, doc, path, tab) in due {
            let password = || tab.upgrade().and_then(|tab| tab.recovery_password());
            let used = password();
            let secret = used.as_ref().map(|p| (**p).clone());
            let result = gio::spawn_blocking(move || {
                let password = secret.as_ref().map(|p| p.as_str());
                write(&folder(), uid, doc, path, password)
            })
            .await;
            let kept = matches!(result, Ok(Ok(())));
            if let Some(tab) = tab.upgrade() {
                tab.set_kept(kept);
            }
            if !kept {
                eprintln!("petal: copia de recuperación: {result:?}");
                WRITTEN.with_borrow_mut(|written| written.remove(&uid));
            }
            // Mientras se escribía, se pudo guardar o cerrar.
            if engine::read(uid, |d| d.is_dirty()) != Some(true) {
                recovery::discard(&folder(), uid);
            } else if password() != used {
                // O cambiar la contraseña: esta copia ya no vale.
                changed = true;
                WRITTEN.with_borrow_mut(|written| written.remove(&uid));
                recovery::discard(&folder(), uid);
            }
        }
        BUSY.set(false);
        if changed {
            save();
        }
    });
}

/// La copia que se deja antes de escribir dentro del propio archivo, aunque no haya cambios: si Petal
/// se cierra a mitad, queda incompleto y la presentación solo está en la copia.
#[derive(Clone)]
pub struct Before {
    uid: u64,
    doc: Arc<Presentation>,
    path: PathBuf,
    password: Option<Zeroizing<String>>,
    written: Arc<AtomicBool>,
}

impl Before {
    pub fn new(uid: u64, doc: Arc<Presentation>, path: &Path, password: Option<Password>) -> Self {
        Self {
            uid,
            doc,
            path: path.into(),
            password: password.map(|p| (*p).clone()),
            written: Arc::default(),
        }
    }

    /// Escribe la copia. En el hilo que guarda.
    pub fn write(self) {
        let password = self.password.as_ref().map(|p| p.as_str());
        match write(&folder(), self.uid, self.doc, Some(self.path), password) {
            Ok(()) => self.written.store(true, Ordering::Relaxed),
            Err(error) => eprintln!("petal: copia de recuperación: {error}"),
        }
    }

    /// Ya se ha guardado, o no se ha podido. En el hilo de la interfaz.
    pub fn done(self) {
        if self.written.load(Ordering::Relaxed) {
            WRITTEN.with_borrow_mut(|written| written.insert(self.uid, self.doc));
        }
    }
}

fn write(
    folder: &Path,
    uid: u64,
    doc: Arc<Presentation>,
    path: Option<PathBuf>,
    password: Option<&str>,
) -> Result<(), String> {
    let closed = WRITING.lock().map_err(|e| e.to_string())?;
    if *closed {
        return Ok(());
    }
    if password.is_some() {
        return write_sealed(folder, uid, &doc, path, password);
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

/// Como las del motor, pero cifrada: nunca pasa por el disco sin cifrar.
fn write_sealed(
    folder: &Path,
    uid: u64,
    doc: &Presentation,
    path: Option<PathBuf>,
    password: Option<&str>,
) -> Result<(), String> {
    // Sin presentaciones, solo prepara la carpeta y la marca como de este Petal.
    recovery::save(&Session::new(), folder).map_err(|e| e.to_string())?;
    let bytes = file::save_bytes(doc, "deckcraft").map_err(|e| e.to_string())?;
    let bytes = passwords::seal(bytes, password)?;
    let saved = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
    let about = json!({"path": path, "saved": saved, "owner": recovery::instance_id()});
    for (kind, bytes) in [
        ("deckcraft", bytes),
        ("json", about.to_string().into_bytes()),
    ] {
        let file = folder.join(format!("{uid}.{kind}"));
        put(&file, &bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Escribe un archivo que solo puede leer su dueño, de una vez, como los del motor.
fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".tmp");
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    let done = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    done.and_then(|()| std::fs::rename(&new, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })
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
pub fn read(uid: u64, password: Option<&str>) -> Result<Presentation, Error> {
    read_in(&folder(), uid, password)
}

/// Como `read`, fuera del hilo de la interfaz.
pub async fn load(uid: u64, password: Option<Password>) -> Result<Presentation, Error> {
    let password = password.map(|p| (*p).clone());
    gio::spawn_blocking(move || read(uid, password.as_ref().map(|p| p.as_str())))
        .await
        .map_err(|_| "se interrumpió la lectura".to_string())?
}

fn read_in(folder: &Path, uid: u64, password: Option<&str>) -> Result<Presentation, Error> {
    let path = folder.join(format!("{uid}.deckcraft"));
    files::read(&path, password).map(|loaded| loaded.doc)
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
        session.execute("file.new", &json!({})).unwrap();
        let doc = session.active().unwrap().doc.clone();
        write(&folder, 7, doc.clone(), Some("/a/Charla.pptx".into()), None).unwrap();
        let (uid, about) = recovery::list(&folder).remove(0);
        assert_eq!((uid, about["path"].as_str()), (7, Some("/a/Charla.pptx")));
        assert_eq!(
            read_in(&folder, 7, None).unwrap().slides.len(),
            doc.slides.len()
        );
        // Es de este proceso, que sigue en marcha: no se ofrece.
        assert!(list_in(&folder, &[]).is_empty());
        // Tras un cierre inesperado, su dueño ya no existe.
        std::fs::write(folder.join("7.json"), r#"{"saved": 5, "owner": 1}"#).unwrap();
        assert_eq!(list_in(&folder, &[]).len(), 1);
        assert!(list_in(&folder, &[7]).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_changed_after_the_copy_is_noticed() {
        let path = std::env::temp_dir().join(format!("petal-cambiado-{}", std::process::id()));
        std::fs::write(&path, "de otro").unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        let now = modified.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
        let changed = |saved| {
            let copy = Copy {
                uid: 1,
                path: Some(path.clone()),
                saved,
            };
            copy.stamp().changed(&path)
        };
        assert!(changed(now - 60));
        assert!(!changed(now));
        std::fs::remove_file(&path).unwrap();
        assert!(!changed(now));
    }

    #[test]
    fn protected_copy_is_never_in_the_clear() {
        let folder = std::env::temp_dir().join(format!("petal-cifradas-{}", std::process::id()));
        let mut session = Session::new();
        session.execute("file.new", &json!({})).unwrap();
        let doc = session.active().unwrap().doc.clone();
        let path = Some("/a/Charla.pptx".into());
        write(&folder, 8, doc.clone(), path, Some("clave")).unwrap();
        let bytes = std::fs::read(folder.join("8.deckcraft")).unwrap();
        assert!(passwords::is_encrypted(&bytes));
        let about = std::fs::read_to_string(folder.join("8.json")).unwrap();
        assert!(!about.contains("clave"));
        #[cfg(unix)]
        for file in ["8.deckcraft", "8.json"] {
            use std::os::unix::fs::PermissionsExt;
            let mode = folder.join(file).metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{file}");
        }
        // Mientras este Petal sigue en marcha, es suya.
        assert!(list_in(&folder, &[]).is_empty());
        assert_eq!(read_in(&folder, 8, None).unwrap_err(), Error::Password);
        assert_eq!(
            read_in(&folder, 8, Some("no")).unwrap_err(),
            Error::Password
        );
        let back = read_in(&folder, 8, Some("clave")).unwrap();
        assert_eq!(back.slides.len(), doc.slides.len());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
