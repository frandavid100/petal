//! Lo poco que se recuerda de una vez para otra, en `petal/preferences.ini`.
use gtk::glib;
use std::path::PathBuf;

fn file() -> PathBuf {
    glib::user_config_dir().join("petal/preferences.ini")
}

pub fn read(key: &str) -> String {
    let saved = glib::KeyFile::new();
    let value = saved
        .load_from_file(file(), glib::KeyFileFlags::NONE)
        .and_then(|_| saved.string("interface", key));
    value.map(Into::into).unwrap_or_default()
}

pub fn write(key: &str, value: &str) {
    let path = file();
    let saved = glib::KeyFile::new();
    let _ = saved.load_from_file(&path, glib::KeyFileFlags::KEEP_COMMENTS);
    saved.set_string("interface", key, value);
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    if let Err(error) = saved.save_to_file(&path) {
        eprintln!("petal: {}: {error}", path.display());
    }
}
