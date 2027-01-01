//! Abrir, guardar y exportar. Leer y escribir se hace fuera del hilo de la interfaz.
use std::{
    fs::File,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use deckcraft_engine::{
    cmd::file::{self, LoadedFile},
    model::Presentation,
};
use gtk::{gio, glib, prelude::*};
use posy_ui::Stamp;
use serde_json::json;

use crate::{
    engine, memory,
    passwords::{self, Error, Password},
    t,
};

/// Lo que hay que contar tras abrir un archivo.
pub struct Opened {
    pub uid: u64,
    /// Diapositivas que no se pudieron leer.
    pub lost: usize,
    pub damaged: bool,
}

/// Lee una presentación, descifrada si hace falta. Lee el disco.
pub fn read(path: &Path, password: Option<&str>) -> Result<LoadedFile, Error> {
    let mut refused = None;
    let loaded = file::read_presentation_file_with(
        &path.to_string_lossy(),
        |path| {
            let about = std::fs::metadata(path).map_err(|e| e.to_string())?;
            Ok((about.is_file(), about.len()))
        },
        |path| {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            passwords::open(bytes, password).map_err(|error| {
                let text = format!("{error:?}");
                refused = Some(error);
                text
            })
        },
    );
    loaded.map_err(|e| refused.unwrap_or_else(|| e.to_string().into()))
}

/// Como `read`, fuera del hilo de la interfaz.
pub async fn load(path: PathBuf, password: Option<Password>) -> Result<LoadedFile, Error> {
    let password = password.map(|p| (*p).clone());
    gio::spawn_blocking(move || read(&path, password.as_ref().map(|p| p.as_str())))
        .await
        .map_err(|_| "se interrumpió la lectura".to_string())?
}

pub async fn open(path: PathBuf, password: Option<Password>) -> Result<Opened, Error> {
    let name = path.to_string_lossy().into_owned();
    let _opening = memory::opening();
    let loaded = load(path, password).await?;
    let opened: Result<Opened, String> = engine::session(|s| {
        let token = s.stage_loaded(loaded);
        let reply = s
            .execute("file.adopt", &json!({"path": name, "token": token}))
            .map_err(|e| e.to_string());
        s.ui_requests.clear();
        let reply = reply?;
        let count = |key: &str| reply[key].as_array().map_or(0, Vec::len);
        let uid = s.active().map(|d| d.uid).ok_or("no hay documento")?;
        Ok(Opened {
            uid,
            lost: count("lostSlides"),
            damaged: count("lostSlides") + count("damagedMedia") + count("importWarnings") > 0,
        })
    });
    Ok(opened?)
}

/// Abre un archivo como presentación nueva, sin su ruta: sirve para las plantillas.
pub async fn open_copy(path: PathBuf, password: Option<Password>) -> Result<u64, Error> {
    let opened = open(path, password).await?;
    engine::with(opened.uid, |s| {
        if let Ok(doc) = s.doc_mut() {
            doc.path = None;
        }
    });
    Ok(opened.uid)
}

pub fn new() -> Result<u64, String> {
    engine::session(|s| {
        s.execute("file.new", &json!({}))
            .map_err(|e| e.to_string())?;
        s.active().map(|d| d.uid).ok_or("no hay documento".into())
    })
}

/// Añade `.pptx` si el nombre no trae una extensión que Petal sepa escribir.
pub fn with_extension(path: PathBuf, extension: &str, known: &[&str]) -> PathBuf {
    if has_extension(&path, known) {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(extension);
    name.into()
}

pub const WRITABLE: [&str; 3] = ["pptx", "potx", "ppsx"];

/// Guarda y dice si se ha escrito. `before` es cómo estaba el archivo: si otro programa lo cambia
/// mientras se prepara lo que se va a escribir, no se toca.
pub async fn save(
    uid: u64,
    path: PathBuf,
    password: Option<Password>,
    before: Option<Stamp>,
) -> Result<bool, String> {
    let doc = engine::read(uid, |d| d.doc.clone()).ok_or("la presentación está cerrada")?;
    let format = path
        .extension()
        .map_or("pptx".into(), |e| e.to_string_lossy().to_lowercase());
    let snapshot = doc.clone();
    let password = password.map(|p| (*p).clone());
    let target = path.clone();
    let written = write(path.clone(), move || {
        let bytes = file::save_bytes(&doc, &format).map_err(|e| e.to_string())?;
        let bytes = passwords::seal(bytes, password.as_ref().map(|p| p.as_str()))?;
        Ok(before.is_none_or(|b| !b.changed(&target)).then_some(bytes))
    })
    .await?;
    if !written {
        return Ok(false);
    }
    engine::session(|s| {
        file::mark_saved_snapshot(s, uid, snapshot, Some(path.to_string_lossy().into_owned()))
            .map_err(|e| e.to_string())
    })?;
    Ok(true)
}

pub async fn export_pdf(doc: Arc<Presentation>, path: PathBuf) -> Result<(), String> {
    let options = json!({"layout": "slides", "frame": false});
    write(path, move || {
        file::pdf_bytes(&doc, &options)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .await
    .map(|_| ())
}

/// Escribe el resultado de `make`, si da alguno, y dice si lo ha hecho. El archivo anterior sigue
/// entero si algo falla.
async fn write(
    path: PathBuf,
    make: impl FnOnce() -> Result<Option<Vec<u8>>, String> + Send + 'static,
) -> Result<bool, String> {
    gio::spawn_blocking(move || {
        let Some(bytes) = make()? else {
            return Ok(false);
        };
        // Se escribe en el archivo de verdad: a través de un enlace, GIO lo vacía antes de
        // escribir y un fallo a medias lo estropearía.
        let path = path.canonicalize().map_or(path, plain);
        if only_in_place(&path) {
            overwrite(&path, &bytes).map_err(|e| e.to_string())?;
        } else {
            replace(&path, &bytes, gio::FileCreateFlags::NONE)
                .map_err(|e| e.message().to_string())?;
        }
        Ok(true)
    })
    .await
    .map_err(|_| "se interrumpió la escritura".to_string())?
}

/// Windows da las rutas completas con un prefijo (`\\?\`) que GIO no entiende.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_str().and_then(|p| p.strip_prefix(r"\\?\"));
    match text {
        Some(text) => match text.strip_prefix(r"UNC\") {
            Some(shared) => format!(r"\\{shared}").into(),
            None => text.into(),
        },
        None => path,
    }
}

/// Escribe en un archivo aparte, que ocupa el sitio del anterior solo si está completo.
/// `replace_contents` no sirve: si falla a medias, pone el incompleto en lugar del bueno.
pub fn replace(path: &Path, bytes: &[u8], flags: gio::FileCreateFlags) -> Result<(), glib::Error> {
    let file = gio::File::for_path(path);
    let none = gio::Cancellable::NONE;
    let stream = file.replace(None, false, flags, none)?;
    match stream.write_all(bytes, none) {
        Ok((_, None)) => stream.close(none),
        Ok((_, Some(error))) | Err(error) => {
            // Cerrar con la operación cancelada descarta lo escrito.
            let stop = gio::Cancellable::new();
            stop.cancel();
            let _ = stream.close(Some(&stop));
            Err(error)
        }
    }
}

/// ¿Hay que escribir dentro del propio archivo? Pasa si no se puede poner otro en su sitio: la
/// carpeta no lo permite, no quedaría del mismo dueño o grupo (carpetas compartidas), o el archivo
/// tiene otro nombre más (un enlace duro). GIO lo vacía entonces antes de escribir, y con el disco
/// lleno se pierde. Mira el disco.
#[cfg(unix)]
pub fn only_in_place(path: &Path) -> bool {
    use std::os::unix::fs::{MetadataExt, fchown};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let Ok((path, old)) = path
        .canonicalize()
        .and_then(|p| Ok((p.clone(), p.metadata()?)))
    else {
        return false;
    };
    if old.nlink() > 1 {
        return true;
    }
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let trial = path.with_file_name(format!(".petal-{}-{next}", std::process::id()));
    let Ok(file) = File::create_new(&trial) else {
        return true;
    };
    let same = fchown(&file, Some(old.uid()), Some(old.gid()))
        .and_then(|()| file.set_permissions(old.permissions()))
        .and_then(|()| file.metadata())
        .is_ok_and(|new| (new.uid(), new.gid(), new.mode()) == (old.uid(), old.gid(), old.mode()));
    let _ = std::fs::remove_file(&trial);
    !same
}

/// Fuera de Unix no se conocen esos casos.
#[cfg(not(unix))]
pub fn only_in_place(_: &Path) -> bool {
    false
}

/// Escribe dentro del archivo. Primero, y detrás de lo que hay, lo que ocupa de más: si no cabe, el
/// archivo queda como estaba. Si falla después, se le devuelve lo que tenía. Y la fecha, para que no
/// parezca que lo ha cambiado otro programa.
fn overwrite(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let date = file.metadata()?.modified()?;
    let mut old = vec![];
    file.read_to_end(&mut old)?;
    let more = bytes.get(old.len()..).unwrap_or_default();
    if let Err(error) = file.write_all(more).and_then(|()| file.sync_all()) {
        let _ = file
            .set_len(old.len() as u64)
            .and_then(|()| file.set_modified(date));
        return Err(error);
    }
    let fill = |bytes: &[u8]| {
        let mut file = &file;
        file.rewind()?;
        file.write_all(bytes)?;
        file.set_len(bytes.len() as u64)?;
        file.sync_all()
    };
    fill(bytes).inspect_err(|_| {
        let _ = fill(&old).and_then(|()| file.set_modified(date));
    })
}

pub fn presentations() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(t!("Presentations")));
    for suffix in ["pptx", "ppt", "potx", "ppsx", "pptm", "pot", "pps"] {
        filter.add_suffix(suffix);
    }
    list(filter)
}

pub fn images() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(t!("Images")));
    if cfg!(any(windows, target_os = "macos")) {
        // Sus diálogos eligen por la extensión.
        for suffix in [
            "png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp", "svg", "emf", "wmf", "ico",
        ] {
            filter.add_suffix(suffix);
        }
    } else {
        filter.add_mime_type("image/*");
    }
    list(filter)
}

fn list(filter: gtk::FileFilter) -> gio::ListStore {
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters
}

pub fn is_presentation(path: &Path) -> bool {
    let known = [
        "pptx",
        "ppt",
        "potx",
        "ppsx",
        "pptm",
        "pot",
        "pps",
        "deckcraft",
    ];
    has_extension(path, &known)
}

/// ¿Es una presentación de OpenDocument, como las de LibreOffice? Se mira el nombre y, por si lo
/// han cambiado, el principio del archivo, donde ese formato dice lo que es.
pub fn is_open_document(path: &Path) -> bool {
    let named = path.extension().is_some_and(|e| {
        let known = ["odp", "otp", "fodp"];
        known.iter().any(|k| e.eq_ignore_ascii_case(k))
    });
    let mut start = vec![];
    let read = File::open(path).and_then(|file| file.take(200).read_to_end(&mut start));
    let kind = b"application/vnd.oasis.opendocument.presentation";
    named || read.is_ok() && start.windows(kind.len()).any(|at| at == kind)
}

/// ¿Sabe Petal escribir este tipo de archivo?
pub fn is_writable(path: &Path) -> bool {
    has_extension(path, &WRITABLE)
}

fn has_extension(path: &Path, known: &[&str]) -> bool {
    path.extension()
        .is_some_and(|e| known.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// El nombre que se propone para la copia de un archivo abierto.
pub fn copy_name(original: &Path) -> String {
    let stem = original.file_stem().unwrap_or_default().to_string_lossy();
    format!("{stem} ({}).pptx", t!("copy"))
}

/// Una fecha corta en la hora local, desde los segundos de 1970.
pub fn date(seconds: i64) -> Option<String> {
    let date = gtk::glib::DateTime::from_unix_local(seconds).ok()?;
    date.format("%x %H:%M").ok().map(Into::into)
}

/// Lo mismo, desde una fecha ISO 8601. Si no lo es, se deja como está.
pub fn iso_date(text: &str) -> String {
    gtk::glib::DateTime::from_iso8601(text, Some(&gtk::glib::TimeZone::utc()))
        .ok()
        .and_then(|d| date(d.to_unix()))
        .unwrap_or_else(|| text.into())
}

/// La carpeta de un archivo, como se enseña bajo el título. En Flatpak, el portal da al archivo
/// una ruta propia y guarda la verdadera en un atributo. Igual que en Leaf.
pub fn folder_label(path: &Path) -> String {
    let portal = path.starts_with("/run/flatpak/doc")
        || (path.starts_with("/run/user")
            && path
                .components()
                .nth(4)
                .is_some_and(|c| c.as_os_str() == "doc"));
    let real = if portal {
        let attribute = "xattr::document-portal.host-path";
        gio::File::for_path(path)
            .query_info(
                attribute,
                gio::FileQueryInfoFlags::NONE,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|info| info.attribute_as_string(attribute))
            .map(|path| PathBuf::from(path.trim_end_matches("\\x00")))
    } else {
        Some(path.to_path_buf())
    };
    let Some(folder) = real.as_deref().and_then(Path::parent) else {
        return String::new();
    };
    if cfg!(windows) {
        return folder.display().to_string();
    }
    match folder.strip_prefix(gtk::glib::home_dir()) {
        Ok(inside) if inside.as_os_str().is_empty() => "~".into(),
        Ok(inside) => format!("~/{}", inside.display()),
        Err(_) => folder.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            with_extension("/a/b".into(), "pptx", &WRITABLE),
            PathBuf::from("/a/b.pptx")
        );
        assert_eq!(
            with_extension("/a/v1.2".into(), "pptx", &WRITABLE),
            PathBuf::from("/a/v1.2.pptx")
        );
        assert_eq!(
            with_extension("/a/b.PPTX".into(), "pptx", &WRITABLE),
            PathBuf::from("/a/b.PPTX")
        );
        assert!(copy_name(Path::new("/a/Informe.ppt")).starts_with("Informe ("));
    }

    #[test]
    fn windows_paths_lose_their_prefix() {
        let plain = |path: &str| plain(path.into()).display().to_string();
        assert_eq!(plain(r"\\?\C:\a\ñ.pptx"), r"C:\a\ñ.pptx");
        assert_eq!(plain(r"\\?\UNC\casa\a.pptx"), r"\\casa\a.pptx");
        assert_eq!(plain("/a/b.pptx"), "/a/b.pptx");
    }

    /// Un archivo con dos nombres, en su carpeta.
    #[cfg(unix)]
    fn linked(name: &str, text: &str) -> (PathBuf, PathBuf) {
        let folder = std::env::temp_dir().join(format!("petal-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.pptx");
        std::fs::write(&path, text).unwrap();
        std::fs::hard_link(&path, folder.join("b.pptx")).unwrap();
        (folder, path)
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_written_in_place() {
        let (folder, path) = linked("enlazado", "original");
        let other = folder.join("b.pptx");
        assert!(only_in_place(&path));
        for text in ["una versión más larga", "corta"] {
            overwrite(&path, text.as_bytes()).unwrap();
            assert_eq!(std::fs::read_to_string(&other).unwrap(), text);
        }
        std::fs::remove_file(other).unwrap();
        assert!(!only_in_place(&path));
        assert!(!only_in_place(&folder.join("nuevo.pptx")));
        // La prueba no deja nada en la carpeta.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Como con el disco lleno: el sistema no deja a esta prueba escribir más que unos KB, lanzada aparte.
    #[cfg(unix)]
    #[test]
    fn a_file_that_does_not_fit_stays_as_it_was() {
        const INSIDE: &str = "PETAL_TEST_FULL";
        if let Some(path) = std::env::var_os(INSIDE) {
            assert!(overwrite(Path::new(&path), &[b'n'; 9000]).is_err());
            return;
        }
        let (folder, path) = linked("lleno", "original");
        let before = Stamp::of(&path);
        let test = std::process::Command::new("sh")
            .args(["-c", "trap '' XFSZ; ulimit -f 4; exec \"$@\"", "sh"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "files::tests::a_file_that_does_not_fit_stays_as_it_was",
            ])
            .env(INSIDE, &path)
            .output()
            .unwrap();
        assert!(test.status.success(), "{test:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        assert!(!before.changed(&path));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_changed_while_saving_is_not_touched() {
        let path = std::env::temp_dir().join(format!("petal-aviso-{}.pptx", std::process::id()));
        std::fs::write(&path, "antes").unwrap();
        let before = Stamp::of(&path);
        std::fs::write(&path, "de otro programa").unwrap();
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.active().unwrap().uid
        });
        let save =
            |before| glib::MainContext::new().block_on(save(uid, path.clone(), None, Some(before)));
        assert_eq!(save(before), Ok(false));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "de otro programa");
        assert_eq!(save(Stamp::of(&path)), Ok(true));
        assert!(std::fs::read(&path).unwrap().starts_with(b"PK"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_version_is_the_same_everywhere() {
        let metainfo = include_str!("../data/io.github.frandavid100.petal.metainfo.xml");
        let first = metainfo.split("<release version=\"").nth(1).unwrap();
        assert!(first.starts_with(concat!(env!("CARGO_PKG_VERSION"), "\"")));
    }
}
