//! Los datos de un vídeo o un sonido puestos en un archivo, que es lo que abre GStreamer.
use std::{fs::File, io::Write, path::PathBuf};

use gtk::glib;

/// En Linux no tiene nombre, así que no queda nada suelto aunque Petal se cierre de golpe.
#[cfg(target_os = "linux")]
pub struct Loose(File);

/// Se borra al soltarlo. Lo que quede de un cierre brusco se borra al presentar otro día.
#[cfg(not(target_os = "linux"))]
pub struct Loose(PathBuf);

impl Loose {
    pub fn new(data: &[u8]) -> std::io::Result<Self> {
        let folder = glib::user_cache_dir();
        std::fs::create_dir_all(&folder)?;
        #[cfg(not(target_os = "linux"))]
        clean(&folder);
        let path = folder.join(format!("{PREFIX}{}", glib::uuid_string_random()));
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        #[cfg(target_os = "linux")]
        let loose = {
            std::fs::remove_file(&path)?;
            Self(file.try_clone()?)
        };
        // Si escribir falla, soltarlo lo borra.
        #[cfg(not(target_os = "linux"))]
        let loose = Self(path);
        file.write_all(data)?;
        Ok(loose)
    }

    #[cfg(target_os = "linux")]
    pub fn path(&self) -> PathBuf {
        use std::os::fd::AsRawFd;
        format!("/proc/self/fd/{}", self.0.as_raw_fd()).into()
    }

    #[cfg(not(target_os = "linux"))]
    pub fn path(&self) -> PathBuf {
        self.0.clone()
    }
}

const PREFIX: &str = "petal-media-";

#[cfg(not(target_os = "linux"))]
impl Drop for Loose {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(not(target_os = "linux"))]
fn clean(folder: &std::path::Path) {
    const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let ours = file.file_name().to_string_lossy().starts_with(PREFIX);
        let age = file.metadata().and_then(|m| m.modified());
        if ours && age.is_ok_and(|t| t.elapsed().is_ok_and(|t| t > DAY)) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_can_be_read_until_it_is_dropped() {
        let loose = Loose::new(b"datos").unwrap();
        let path = loose.path();
        assert_eq!(std::fs::read(&path).unwrap(), b"datos");
        drop(loose);
        // En Linux, otra prueba a la vez puede haber abierto ya algo con el mismo número.
        assert_ne!(std::fs::read(&path).unwrap_or_default(), b"datos");
    }
}
