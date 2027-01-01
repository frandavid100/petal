//! Lo que en Linux da el sistema y en Windows y en Mac va junto al programa.
use std::path::PathBuf;

/// La carpeta `share` instalada con el ejecutable: junto a su `bin`, o en `Resources` en el
/// paquete de Mac.
pub fn share() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?.parent()?;
    let places = [root.join("Resources/share"), root.join("share")];
    places.into_iter().find(|p| p.is_dir())
}

/// Dice a las bibliotecas dónde está lo suyo. Va antes que nada: algunas lo miran una sola vez.
#[cfg(any(windows, target_os = "macos"))]
pub fn prepare() {
    use craft_font_catalog::Catalog;
    use gtk::glib;

    let set = |name: &str, value: &std::ffi::OsStr| {
        // SAFETY: es lo primero que hace `main`, cuando aún no hay otros hilos.
        unsafe { std::env::set_var(name, value) }
    };
    #[cfg(target_os = "macos")]
    if std::env::var_os("LANG").is_none() {
        // Una aplicación abierta desde el Finder no recibe el idioma en el entorno.
        let languages: Vec<_> = sys_locale::get_locales()
            .map(|name| name.replace('-', "_"))
            .collect();
        let known = |name: &&String| {
            std::path::Path::new(&format!("/usr/share/locale/{name}.UTF-8")).is_dir()
        };
        let main = languages.iter().find(known);
        let main = main.map_or("en_US", String::as_str);
        set("LANG", format!("{main}.UTF-8").as_ref());
        if std::env::var_os("LANGUAGE").is_none() {
            set("LANGUAGE", languages.join(":").as_ref());
        }
    }
    let Some(share) = share() else { return };
    set("DECKCRAFT_DICTIONARIES", share.join("hunspell").as_ref());
    Catalog::global().set_app_dirs(vec![share.join("fonts")]);
    #[cfg(target_os = "macos")]
    {
        set("XDG_DATA_DIRS", share.as_ref());
        let schemas = share.join("glib-2.0/schemas");
        set("GSETTINGS_SCHEMA_DIR", schemas.as_ref());
        register_fonts(&share.join("fonts"));
    }
    // Solo los complementos del paquete, y su lista aparte de la de otro GStreamer.
    let plugins = share.with_file_name("lib").join("gstreamer-1.0");
    set("GST_PLUGIN_SYSTEM_PATH_1_0", plugins.as_ref());
    let cache = glib::user_cache_dir().join("petal");
    let _ = std::fs::create_dir_all(&cache);
    set("GST_REGISTRY_1_0", cache.join("gstreamer.bin").as_ref());
}

/// Que cada imagen grande tenga su propia memoria y la devuelva al borrarse. glibc empieza así, pero
/// tras borrar la primera las mezcla con los datos pequeños, y el hueco se queda sin devolver: el
/// mismo archivo ocupaba unas veces 113 MiB y otras 149. Fijar el límite lo evita.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn prepare() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const M_TRIM_THRESHOLD: i32 = -1;
        const M_MMAP_THRESHOLD: i32 = -3;
        const LARGE: i32 = 256 * 1024;
        unsafe extern "C" {
            fn mallopt(param: i32, value: i32) -> i32;
        }
        // SAFETY: solo cambia dos ajustes de la memoria, con valores que admite.
        unsafe {
            mallopt(M_MMAP_THRESHOLD, LARGE);
            mallopt(M_TRIM_THRESHOLD, LARGE);
        }
    }
}

/// Pone los tipos de letra del paquete en la lista de los del sistema, que es la del menú.
#[cfg(windows)]
pub fn add_fonts(context: &gtk::pango::Context) {
    use gtk::pango::prelude::*;

    let (Some(map), Some(share)) = (context.font_map(), share()) else {
        return;
    };
    let files = std::fs::read_dir(share.join("fonts"));
    for file in files.into_iter().flatten().flatten() {
        if let Err(error) = map.add_font_file(file.path()) {
            eprintln!("petal: {}: {error}", file.path().display());
        }
    }
}

/// En Mac, Pango no admite archivos sueltos: se dan antes al sistema, solo para este programa.
#[cfg(target_os = "macos")]
fn register_fonts(folder: &std::path::Path) {
    use objc2_core_foundation::CFURL;
    use objc2_core_text::{CTFontManagerRegisterFontsForURL, CTFontManagerScope};

    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Some(url) = CFURL::from_file_path(file.path()) else {
            continue;
        };
        // SAFETY: el puntero para el error puede ser nulo.
        let done = unsafe {
            CTFontManagerRegisterFontsForURL(
                &url,
                CTFontManagerScope::Process,
                std::ptr::null_mut(),
            )
        };
        if !done {
            eprintln!("petal: {}: no se ha podido usar", file.path().display());
        }
    }
}

#[cfg(not(windows))]
pub fn add_fonts(_: &gtk::pango::Context) {}

/// Las traducciones de GTK: en el paquete de Mac no están donde GTK las busca.
#[cfg(target_os = "macos")]
pub fn translate() {
    use std::{ffi::CString, os::raw::c_char};

    #[link(name = "intl")]
    unsafe extern "C" {
        #[link_name = "libintl_bindtextdomain"]
        fn bindtextdomain(domain: *const c_char, folder: *const c_char) -> *mut c_char;
    }
    let folder = share().map(|share| share.join("locale").to_string_lossy().into_owned());
    let Some(folder) = folder.and_then(|f| CString::new(f).ok()) else {
        return;
    };
    for domain in [c"gtk40", c"libadwaita", c"glib20"] {
        // SAFETY: las dos cadenas son válidas y `bindtextdomain` las copia.
        unsafe { bindtextdomain(domain.as_ptr(), folder.as_ptr()) };
    }
}

#[cfg(not(target_os = "macos"))]
pub fn translate() {}

/// Si se maximiza desde fuera (menú de la barra de tareas, Alt+Espacio), GTK no lo apunta como
/// pedido suyo y, al cambiar el contenido, devuelve a la ventana su tamaño normal.
#[cfg(windows)]
pub fn keep_maximized(window: &adw::ApplicationWindow) {
    use adw::prelude::*;
    use gtk::{gdk, glib};

    window.connect_maximized_notify(|window| {
        let window = window.downgrade();
        // GTK avisa mientras Windows aún está cambiando la ventana.
        glib::idle_add_local_once(move || {
            let Some(window) = window.upgrade() else {
                return;
            };
            let Some(surface) = window.surface().and_downcast::<gdk::Toplevel>() else {
                return;
            };
            let busy = gdk::ToplevelState::MINIMIZED | gdk::ToplevelState::FULLSCREEN;
            if surface.state().intersects(busy) {
                return;
            }
            if window.is_maximized() {
                window.maximize();
            } else {
                window.unmaximize();
            }
        });
    });
}

#[cfg(not(windows))]
pub fn keep_maximized(_: &adw::ApplicationWindow) {}

/// En Mac, lo que piden el Dock o el Finder llega mientras GTK espera el siguiente evento. Lo que
/// se deja pendiente entonces no se haría hasta mover el ratón o pulsar una tecla.
pub fn wake() {
    if cfg!(target_os = "macos") {
        gtk::glib::MainContext::default().wakeup();
    }
}

/// En Mac, `present` pone la ventana a la vista, pero si se sale desde el Dock con otra aplicación
/// delante, las teclas le siguen llegando a esa.
#[cfg(target_os = "macos")]
pub fn come_forward() {
    use objc2::{class, msg_send, runtime::AnyObject};

    // El `activate` que lo sustituye en macOS 14 no quita de delante a otra aplicación.
    // SAFETY: GTK ya ha creado la aplicación, y esto corre en el hilo principal, como todo GTK.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn come_forward() {}
