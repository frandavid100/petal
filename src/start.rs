//! Lo que ofrece el panel en una pestaña sin tocar: copias de recuperación, plantillas y recientes.
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc};

use gtk::{gdk, gio, glib, prelude::*};
use posy_ui::{
    dialogs,
    start::{self, Card, Choice, Kind},
};

use crate::{
    drawing, engine, files,
    passwords::{self, Error},
    recent,
    recovery::{self, Copy},
    t,
    tab::Tab,
    window::Window,
};

const TEMPLATES: [&str; 4] = ["potx", "pptx", "pot", "ppt"];

thread_local! {
    /// Las miniaturas ya dibujadas, por archivo y fecha: valen para todas las pestañas.
    static PREVIEWS: RefCell<HashMap<(String, i64), gdk::Texture>> = RefCell::default();
}

/// Pone al día los recientes cuando cambian.
pub fn watch() {
    gtk::RecentManager::default().connect_changed(|_| {
        for tab in Window::every_tab().iter().filter(|tab| tab.starting.get()) {
            tab.panel.start.show_recent(recent::APP_NAME);
        }
    });
}

/// Pone al día las tarjetas de todas las pestañas que enseñan Inicio.
pub fn refresh() {
    for tab in Window::every_tab() {
        fill(&tab);
    }
}

pub fn fill(tab: &Rc<Tab>) {
    if !tab.starting.get() {
        return;
    }
    tab.panel.start.show_recent(recent::APP_NAME);
    let tab = Rc::downgrade(tab);
    glib::spawn_future_local(async move {
        let open = engine::session(|s| s.documents().iter().map(|d| d.uid).collect::<Vec<_>>());
        let found = gio::spawn_blocking(move || (recovery::list(&open), templates())).await;
        let (Ok((copies, templates)), Some(tab)) = (found, tab.upgrade()) else {
            return;
        };
        let start = &tab.panel.start;
        let mut pending = vec![];
        let cards = copies.iter().map(|copy| {
            let id = copy.uid.to_string();
            pending.push((Kind::Recovery, id.clone(), copy.saved));
            Card {
                id,
                name: name(copy),
                detail: files::date(copy.saved),
            }
        });
        start.set(Kind::Recovery, cards.collect());
        let cards = templates.iter().map(|(path, date)| {
            let id = path.to_string_lossy().into_owned();
            pending.push((Kind::Template, id.clone(), *date));
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            Card {
                id,
                name: name.into_owned(),
                detail: None,
            }
        });
        start.set(Kind::Template, cards.collect());
        // Un trabajo sin guardar tiene que verse, aunque el panel esté escondido.
        if !copies.is_empty() && !tab.split.is_collapsed() {
            tab.split.set_show_sidebar(true);
        }
        let (tab, scale) = (Rc::downgrade(&tab), f64::from(tab.root.scale_factor()));
        for (kind, id, date) in pending {
            let key = (id.clone(), date);
            let known = PREVIEWS.with_borrow(|p| p.get(&key).cloned());
            let image = match known {
                Some(image) => Some(image),
                None => match preview(kind, id.clone(), 168.0 * scale).await {
                    Err(Error::Password) => {
                        let Some(tab) = tab.upgrade() else { return };
                        tab.panel.start.set_locked(kind, &id);
                        continue;
                    }
                    image => image.ok().flatten(),
                },
            };
            let Some(tab) = tab.upgrade() else { return };
            if let Some(image) = image {
                tab.panel.start.set_preview(kind, &id, &image);
                PREVIEWS.with_borrow_mut(|p| p.insert(key, image));
            }
        }
    });
}

async fn preview(kind: Kind, id: String, width: f64) -> Result<Option<gdk::Texture>, Error> {
    let doc = match kind {
        Kind::Recovery => recovery::load(id.parse().unwrap_or(0), None).await?,
        Kind::Template => files::load(id.into(), None).await?.doc,
        // Las suyas ya están guardadas: Inicio no abre ningún archivo.
        Kind::Recent => return Ok(None),
    };
    let image = gio::spawn_blocking(move || {
        (!doc.slides.is_empty()).then(|| drawing::thumbnail(&Arc::new(doc), 0, width))
    });
    Ok(image.await.ok().flatten().and_then(drawing::texture))
}

/// Las plantillas del sistema con su fecha. Lee el disco.
fn templates() -> Vec<(PathBuf, i64)> {
    let list = start::templates_folder().map(|folder| start::templates(&folder, &TEMPLATES));
    let date = |path: &PathBuf| {
        let changed = path.metadata().ok()?.modified().ok()?;
        let since = changed.duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_nanos()).ok()
    };
    let list = list.into_iter().flatten();
    list.map(|path| (date(&path).unwrap_or(0), path))
        .map(|(date, path)| (path, date))
        .collect()
}

fn name(copy: &Copy) -> String {
    match copy.path.as_ref().and_then(|path| path.file_name()) {
        Some(name) => name.to_string_lossy().into_owned(),
        None => t!("New Presentation").into(),
    }
}

pub fn choose(window: Rc<Window>, tab: Rc<Tab>, choice: Choice) {
    glib::spawn_future_local(async move {
        match choice {
            Choice::Recover(id) => recover(&window, id).await,
            Choice::Discard(id) => {
                if let Ok(uid) = id.parse() {
                    recovery::discard(uid);
                }
                refresh();
            }
            Choice::Template(path) => {
                let path = PathBuf::from(path);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let read = |password| files::open_copy(path.clone(), password);
                match passwords::ask(&window.window, &name, read).await {
                    // Lo que sale de una plantilla protegida también queda protegido.
                    Some((Ok(uid), password)) => window.place(uid).unlock(password),
                    Some((Err(error), _)) => {
                        eprintln!("petal: {error:?}");
                        dialogs::open_failed(&window.window, &name, error.detail(&path)).await;
                        refresh();
                    }
                    None => {}
                }
            }
            Choice::Open(uri) => window.open(gio::File::for_uri(&uri).path().into_iter().collect()),
            Choice::TemplatesFolder => {
                let Some(folder) = start::templates_folder() else {
                    tab.toast(t!("There is no Templates folder."));
                    return;
                };
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(folder)));
                if let Err(error) = launcher.launch_future(Some(&window.window)).await {
                    eprintln!("petal: {error}");
                    tab.toast(t!("Could not open the Templates folder."));
                }
            }
        }
    });
}

async fn recover(window: &Rc<Window>, id: String) {
    let copies = gio::spawn_blocking(|| recovery::list(&[])).await;
    let mut copies = copies.unwrap_or_default().into_iter();
    // Si no está, otra pestaña la abrió o la descartó antes.
    if let Some(copy) = copies.find(|c| c.uid.to_string() == id) {
        let read = |password| recovery::load(copy.uid, password);
        match passwords::ask(&window.window, &name(&copy), read).await {
            Some((Ok(doc), password)) => {
                if recovery::adopt(&copy, doc) {
                    let tab = window.place(copy.uid);
                    tab.unlock(password);
                    if let Some(path) = &copy.path {
                        tab.watch.follow(Some((path, copy.stamp())));
                    }
                    tab.set_original(copy.path);
                }
            }
            Some((Err(error), _)) => {
                eprintln!("petal: {error:?}");
                let detail = t!("The recovery copy is damaged.");
                dialogs::open_failed(&window.window, &name(&copy), detail).await;
            }
            None => {}
        }
    }
    refresh();
}
