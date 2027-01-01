//! Escribir un archivo sin que el que había corra peligro. No se hace con GIO porque lo vacía antes
//! de escribir en las carpetas protegidas y en las compartidas, y con el disco lleno se pierde. En
//! las de red a veces ni siquiera puede, o pone el incompleto en su sitio.
use std::{
    fs::{File, Metadata},
    io::{Error, ErrorKind, Result, Write},
    os::unix::fs::{MetadataExt, fchown},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

/// Escribe el archivo entero, o lo deja como estaba. `path` no puede ser un enlace.
pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let Ok(old) = path.metadata() else {
        return write(File::create(path)?, bytes)
            .and_then(|()| check(path, bytes.len()))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(path);
            });
    };
    // La carpeta deja cambiar por otro un archivo de solo lectura: aquí no.
    File::options().append(true).open(path)?;
    let Ok((new, file)) = beside(path, &old) else {
        return overwrite(path, bytes);
    };
    write(file, bytes)
        .and_then(|()| check(&new, bytes.len()))
        .and_then(|()| std::fs::rename(&new, path))
        .map(|()| {
            // Para que el cambio de archivo también aguante un corte de luz.
            if let Some(folder) = path.parent().and_then(|p| File::open(p).ok()) {
                let _ = folder.sync_all();
            }
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })
}

/// ¿Hay que escribir dentro del propio archivo? Pasa si no se puede poner otro en su sitio: la
/// carpeta no lo permite, no quedaría del mismo dueño o grupo (carpetas compartidas), o el archivo
/// tiene otro nombre más (un enlace duro). Mira el disco.
pub fn only_in_place(path: &Path) -> bool {
    let Ok((path, old)) = path
        .canonicalize()
        .and_then(|p| Ok((p.clone(), p.metadata()?)))
    else {
        return false;
    };
    match beside(&path, &old) {
        Ok((new, _)) => std::fs::remove_file(new).is_err(),
        Err(_) => true,
    }
}

/// Crea un archivo vacío que pueda ocupar el sitio de otro: del mismo dueño, grupo y permisos.
fn beside(path: &Path, old: &Metadata) -> Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if old.nlink() > 1 || is_remote_through_portal(path) {
        return Err(ErrorKind::Unsupported.into());
    }
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = path.with_file_name(format!(".petal-{}-{next}", std::process::id()));
    let file = File::create_new(&new)?;
    // Las carpetas de red no admiten estos cambios, pero en ellas todos tienen lo mismo.
    let _ = fchown(&file, Some(old.uid()), Some(old.gid()));
    let _ = file.set_permissions(old.permissions());
    let owner = |m: &Metadata| (m.uid(), m.gid(), m.mode());
    if !file.metadata().is_ok_and(|m| owner(&m) == owner(old)) {
        let _ = std::fs::remove_file(&new);
        return Err(ErrorKind::Unsupported.into());
    }
    Ok((new, file))
}

/// Un archivo de una carpeta de red, abierto dentro de Flatpak con el portal. Ahí no se pueden crear
/// otros, y cada intento deja uno vacío en la carpeta.
fn is_remote_through_portal(path: &Path) -> bool {
    path.starts_with(gtk::glib::user_runtime_dir().join("doc"))
        && File::options()
            .write(true)
            .open(path)
            .is_err_and(|e| e.kind() == ErrorKind::Unsupported)
}

/// Escribe dentro del archivo. Primero, y detrás de lo que hay, lo que ocupa de más: si no cabe, se
/// quita. Si falla después, se le devuelve lo que tenía.
fn overwrite(path: &Path, bytes: &[u8]) -> Result<()> {
    let old = std::fs::read(path)?;
    let date = path.metadata()?.modified()?;
    let more = bytes.get(old.len()..).unwrap_or_default();
    write(File::options().append(true).open(path)?, more)
        .and_then(|()| check(path, old.len() + more.len()))
        .and_then(|()| fill(path, bytes))
        .inspect_err(|_| restore(path, &old, date))
}

/// Devuelve al archivo lo que tenía. Y la fecha, para que no parezca que lo ha cambiado otro
/// programa.
fn restore(path: &Path, old: &[u8], date: SystemTime) {
    let open = || File::options().append(true).open(path);
    let _ = open().and_then(|file| file.set_len(old.len() as u64));
    if std::fs::read(path).is_ok_and(|now| now == old) || fill(path, old).is_ok() {
        let _ = open().and_then(|file| file.set_modified(date));
    }
}

/// Cambia todo lo que hay en un archivo, sin vaciarlo antes si se puede.
fn fill(path: &Path, bytes: &[u8]) -> Result<()> {
    match File::options().write(true).open(path) {
        // Las carpetas de red solo dejan añadir o empezar de cero.
        Err(error) if error.kind() == ErrorKind::Unsupported => write(File::create(path)?, bytes)?,
        file => {
            let file = file?;
            write(file.try_clone()?, bytes)?;
            file.set_len(bytes.len() as u64)?;
            sync(&file)?;
        }
    }
    check(path, bytes.len())
}

/// Escribe y cierra: en las carpetas de red no llega todo hasta cerrar.
fn write(mut file: File, bytes: &[u8]) -> Result<()> {
    file.write_all(bytes)?;
    sync(&file)
}

/// Algunas carpetas no saben hacerlo, y no por eso ha fallado la escritura.
fn sync(file: &File) -> Result<()> {
    file.sync_all().or_else(|error| match error.kind() {
        ErrorKind::Unsupported | ErrorKind::InvalidInput => Ok(()),
        // En macOS, lo que contestan muchas carpetas de red: ENOTTY y ENOTSUP.
        _ if cfg!(target_os = "macos") && matches!(error.raw_os_error(), Some(25 | 45)) => Ok(()),
        _ => Err(error),
    })
}

/// Al cerrar, un fallo no se sabe: se ve en lo que ocupa.
fn check(path: &Path, length: usize) -> Result<()> {
    match path.metadata()?.len() == length as u64 {
        true => Ok(()),
        false => Err(Error::other("el archivo ha quedado incompleto")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use posy_ui::Stamp;

    /// Un archivo con dos nombres, en su carpeta.
    fn linked(name: &str, text: &str) -> (PathBuf, PathBuf) {
        let folder = std::env::temp_dir().join(format!("petal-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.pptx");
        std::fs::write(&path, text).unwrap();
        std::fs::hard_link(&path, folder.join("b.pptx")).unwrap();
        (folder, path)
    }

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
        save(&path, b"otra").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "otra");
        assert!(!only_in_place(&folder.join("nuevo.pptx")));
        // La prueba no deja nada en la carpeta.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Como con el disco lleno: el sistema no deja a esta prueba escribir más que unos KB, lanzada aparte.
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
                "disk::tests::a_file_that_does_not_fit_stays_as_it_was",
            ])
            .env(INSIDE, &path)
            .output()
            .unwrap();
        assert!(test.status.success(), "{test:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        assert!(!before.changed(&path));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
