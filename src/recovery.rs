//! Copias de recuperación, con la forma que les da el motor pero escritas y borradas aquí. El motor
//! no conoce la carpeta: tras un fallo suyo dejaría en ella, sin cifrar, también las protegidas.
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
    clean(&folder());
    glib::timeout_add_seconds_local(EVERY, || {
        save();
        glib::ControlFlow::Continue
    });
}

/// Borra lo que dejaron los Petal que ya no están en marcha: sus bloqueos y las copias a medio
/// escribir. Las copias enteras se quedan hasta que se recuperen o se descarten.
fn clean(folder: &Path) {
    let files = || std::fs::read_dir(folder).into_iter().flatten().flatten();
    let is = |path: &Path, end: &str| path.extension().is_some_and(|e| e == end);
    let mut running = false;
    for path in files().map(|f| f.path()).filter(|p| is(p, "lock")) {
        if is_locked(&path) {
            running = true;
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
    if running {
        return;
    }
    for file in files() {
        let path = file.path();
        let unfinished = is(&path, "tmp")
            || file
                .file_name()
                .as_encoded_bytes()
                .starts_with(b".goutputstream-")
            || is(&path, "json") && !path.with_extension("deckcraft").exists();
        if unfinished {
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
    // Sin presentaciones, solo prepara la carpeta y la marca como de este Petal.
    recovery::save(&Session::new(), folder).map_err(|e| e.to_string())?;
    let bytes = file::save_bytes(&doc, "deckcraft").map_err(|e| e.to_string())?;
    let bytes = passwords::seal(bytes, password)?;
    let saved = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
    let about = json!({"path": path, "saved": saved, "owner": recovery::instance_id()});
    // Primero los datos: sin ellos, la copia no diría de qué archivo es.
    for (kind, bytes) in [
        ("json", about.to_string().into_bytes()),
        ("deckcraft", bytes),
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
    use std::sync::atomic::AtomicUsize;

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
    fn only_whole_copies_stay() {
        let folder = std::env::temp_dir().join(format!("petal-restos-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let whole = ["1.deckcraft", "1.json", "2.deckcraft"];
        let rest = [
            "1.deckcraft.tmp",
            "3.json",
            "4.json.tmp",
            ".goutputstream-AB12",
            "owner-5.lock",
        ];
        for name in whole.iter().chain(&rest) {
            std::fs::write(folder.join(name), "{}").unwrap();
        }
        let names = || {
            let files = std::fs::read_dir(&folder).unwrap();
            let names = files.map(|f| f.unwrap().file_name().into_string().unwrap());
            names.collect::<std::collections::BTreeSet<_>>()
        };
        // Con otro Petal en marcha, pueden ser suyos.
        let other = File::create(folder.join("owner-6.lock")).unwrap();
        other.try_lock().unwrap();
        clean(&folder);
        assert_eq!(names().len(), whole.len() + rest.len());
        drop(other);
        clean(&folder);
        assert_eq!(names(), whole.map(String::from).into());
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

    /// Lo que tiene un `.pptx`, parte por parte.
    fn parts(bytes: Vec<u8>) -> std::collections::BTreeMap<String, Vec<u8>> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut part = zip.by_index(i).unwrap();
                let mut bytes = vec![];
                std::io::Read::read_to_end(&mut part, &mut bytes).unwrap();
                (part.name().unwrap().to_string(), bytes)
            })
            .collect()
    }

    /// Lo recuperado se guarda igual que lo que había, con todas las presentaciones de la carpeta
    /// `PETAL_COPIES`: `cargo test --release -- --ignored every_copy`.
    #[test]
    #[ignore = "necesita una carpeta con presentaciones"]
    fn every_copy_is_what_was_open() {
        let mut list = vec![PathBuf::from(std::env::var_os("PETAL_COPIES").unwrap())];
        let mut files = vec![];
        while let Some(path) = list.pop() {
            if path.is_dir() {
                list.extend(std::fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
            } else if files::is_presentation(&path) {
                files.push(path);
            }
        }
        files.sort();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let (good, bad) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|scope| {
            for worker in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
                let (files, next, good, bad) = (&files, &next, &good, &bad);
                scope.spawn(move || {
                    let name = format!("petal-todas-{}-{worker}", std::process::id());
                    let folder = std::env::temp_dir().join(name);
                    while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let loaded = match files::read(path, None) {
                            Ok(loaded) => loaded,
                            Err(error) => {
                                println!("no se abre: {} {error:?}", path.display());
                                continue;
                            }
                        };
                        let mut session = Session::new();
                        session.add_document(DocState::new(loaded.doc, None, String::new()));
                        let shape = json!({"preset": "rect"});
                        let _ = session.execute("shape.insert", &shape);
                        let doc = session.active().unwrap().doc.clone();
                        write(&folder, 7, doc.clone(), Some(path.clone()), None).unwrap();
                        let back = read_in(&folder, 7, None).unwrap();
                        let save =
                            |doc: &Presentation| parts(file::save_bytes(doc, "pptx").unwrap());
                        let (before, after) = (save(&doc), save(&back));
                        let names = before
                            .keys()
                            .chain(after.keys().filter(|k| !before.contains_key(*k)));
                        let other: Vec<_> =
                            names.filter(|k| before.get(*k) != after.get(*k)).collect();
                        if other.is_empty() {
                            good.fetch_add(1, Ordering::Relaxed);
                        } else {
                            bad.fetch_add(1, Ordering::Relaxed);
                            println!("{}: {other:?}", path.display());
                            if let Some(out) = std::env::var_os("PETAL_COPIES_OUT") {
                                let out = Path::new(&out).join(path.file_name().unwrap());
                                std::fs::create_dir_all(&out).unwrap();
                                for (kind, doc) in [("antes", &*doc), ("despues", &back)] {
                                    let bytes = file::save_bytes(doc, "pptx").unwrap();
                                    std::fs::write(out.join(kind), bytes).unwrap();
                                }
                            }
                        }
                    }
                    let _ = std::fs::remove_dir_all(folder);
                });
            }
        });
        println!("iguales: {good:?}; distintas: {bad:?}; de {}", files.len());
        assert_eq!(bad.into_inner(), 0);
    }
}
