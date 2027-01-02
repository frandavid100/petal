//! La ventana: pestañas, acciones de la ventana, abrir, guardar y cerrar.
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gio, glib};
use posy_ui::{
    About, Stamp,
    dialogs::{self, Changes, Losses, Unsaved},
};
use serde_json::json;

use crate::{
    app_id, engine, files, losses,
    passwords::{self, Password},
    print, recent, show, start, steady, t,
    tab::Tab,
};

thread_local! {
    static WINDOWS: RefCell<Vec<Weak<Window>>> = const { RefCell::new(Vec::new()) };
}

pub struct Window {
    pub window: adw::ApplicationWindow,
    pub tabs: adw::TabView,
    open: RefCell<Vec<Rc<Tab>>>,
    notes: gio::SimpleAction,
    closing: Cell<bool>,
}

/// Un archivo recién leído, sin enseñar todavía.
struct OpenFile {
    opened: files::Opened,
    password: Option<Password>,
    /// Cómo estaba justo antes de leerlo.
    stamp: Stamp,
    path: PathBuf,
}

impl OpenFile {
    /// Lo demás que hay que hacer cuando la presentación ya está en su pestaña.
    fn show(self, tab: &Rc<Tab>) {
        tab.unlock(self.password);
        tab.watch.follow(Some((&self.path, self.stamp)));
        tab.set_original(Some(self.path));
        if self.opened.lost > 0 {
            tab.toast(t!("Some slides couldn’t be read and are missing."));
        } else if self.opened.damaged {
            tab.toast(t!("Part of this file is damaged and may be missing."));
        }
    }
}

const SHORTCUTS: [(&str, &[&str]); 25] = [
    ("win.new", &["<Control>n", "<Control>t"]),
    ("win.new-window", &["<Control><Shift>n"]),
    ("app.quit", &["<Control>q"]),
    ("win.open", &["<Control>o"]),
    ("win.save", &["<Control>s"]),
    ("win.save-as", &["<Control><Shift>s"]),
    ("win.print", &["<Control>p"]),
    ("win.close", &["<Control>w"]),
    ("win.find", &["<Control>f"]),
    ("win.replace", &["<Control>h"]),
    ("win.present", &["F5"]),
    ("win.present-here", &["<Shift>F5"]),
    (
        "win.zoom-in",
        &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
    ),
    ("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]),
    ("win.zoom(0)", &["<Control>0", "<Control>KP_0"]),
    ("win.sidebar", &["F9"]),
    ("win.shortcuts", &["<Control>question"]),
    ("win.fullscreen", &["F11"]),
    ("deck.undo", &["<Control>z"]),
    ("deck.redo", &["<Control><Shift>z", "<Control>y"]),
    ("deck.repeat", &["F4"]),
    ("deck.slide-new", &["<Control>m"]),
    ("deck.group", &["<Control>g"]),
    ("deck.ungroup", &["<Control><Shift>g"]),
    ("win.next-tab", &["<Control>Page_Down"]),
];

impl Window {
    pub fn new(app: &adw::Application) -> Rc<Self> {
        let tabs = adw::TabView::new();
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Petal")
            .default_width(1180)
            .default_height(780)
            .width_request(360)
            .height_request(320)
            .content(&tabs)
            .build();
        crate::platform::keep_maximized(&window);
        if crate::is_devel() {
            window.add_css_class("devel");
        }
        let notes = gio::SimpleAction::new_stateful("notes", None, &false.to_variant());
        let this = Rc::new(Self {
            window,
            tabs,
            open: RefCell::default(),
            notes,
            closing: Cell::new(false),
        });
        WINDOWS.with(|w| w.borrow_mut().push(Rc::downgrade(&this)));
        this.connect_actions();
        this.connect_moves();
        posy_ui::keys::free_digits(&this.tabs);
        let weak = Rc::downgrade(&this);
        posy_ui::access::cycle_zones(&this.window, move || {
            let tab = weak.upgrade().and_then(|window| window.current());
            tab.map(|tab| tab.zones()).unwrap_or_default()
        });
        for (action, keys) in SHORTCUTS {
            posy_ui::keys::set_accels(app, action, keys);
        }
        // Con una ventana de diálogo abierta, las teclas del documento son de ella: si no, Ctrl+Z
        // desharía lo que hay detrás y no lo que se escribe.
        let keys = glib::clone!(
            #[weak]
            app,
            move |window: &adw::ApplicationWindow| {
                let free = window.visible_dialog().is_none();
                for (action, keys) in SHORTCUTS {
                    if action.starts_with("deck.") {
                        posy_ui::keys::set_accels(&app, action, if free { keys } else { &[] });
                    }
                }
            }
        );
        this.window.connect_visible_dialog_notify(keys.clone());
        // Son de toda la app: al pasar a otra ventana cuenta si esa tiene un diálogo.
        this.window.connect_is_active_notify(move |window| {
            if window.is_active() {
                keys(window);
            }
        });
        this.tabs.connect_selected_page_notify(glib::clone!(
            #[weak]
            this,
            move |_| {
                if let Some(tab) = this.current() {
                    this.show_tab(&tab);
                }
            }
        ));
        this.tabs.connect_close_page(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |tabs, page| {
                let tab = this
                    .open
                    .borrow()
                    .iter()
                    .find(|t| t.page.get() == Some(page))
                    .cloned();
                let (tabs, page) = (tabs.clone(), page.clone());
                glib::spawn_future_local(async move {
                    let ok = match &tab {
                        Some(tab) => this.confirm(tab).await,
                        None => true,
                    };
                    // Puede haberse ido a otra ventana mientras se preguntaba.
                    if !(0..tabs.n_pages()).any(|n| tabs.nth_page(n) == page) {
                        return;
                    }
                    if ok {
                        this.hold_tabs();
                    }
                    tabs.close_page_finish(&page, ok);
                    if ok && let Some(tab) = tab {
                        this.open.borrow_mut().retain(|t| !Rc::ptr_eq(t, &tab));
                        engine::close(tab.uid.get());
                    }
                });
                glib::Propagation::Stop
            }
        ));
        // La ventana es dueña de su estado: se libera al cerrarse.
        let keep = RefCell::new(Some(this.clone()));
        this.window.connect_close_request(move |window| {
            let Some(this) = keep.borrow().clone() else {
                return glib::Propagation::Proceed;
            };
            if this.closing.get() || !this.open.borrow().iter().any(|t| t.is_dirty()) {
                keep.take();
                // También se borran así las copias de recuperación de lo que se ha descartado.
                for tab in this.open.take() {
                    engine::close(tab.uid.get());
                }
                return glib::Propagation::Proceed;
            }
            let window = window.clone();
            glib::spawn_future_local(async move {
                if !this.settle().await {
                    return;
                }
                this.closing.set(true);
                window.close();
            });
            glib::Propagation::Stop
        });
        this
    }

    /// Las ventanas abiertas, de la más antigua a la más reciente.
    fn all() -> Vec<Rc<Window>> {
        WINDOWS.with(|w| {
            let mut windows = w.borrow_mut();
            windows.retain(|w| w.strong_count() > 0);
            windows.iter().filter_map(Weak::upgrade).collect()
        })
    }

    /// Las pestañas de todas las ventanas.
    pub fn every_tab() -> Vec<Rc<Tab>> {
        let windows = Self::all();
        windows
            .iter()
            .flat_map(|w| w.open.borrow().clone())
            .collect()
    }

    /// La ventana en uso, o una nueva si no hay ninguna.
    pub fn active(app: &adw::Application) -> Rc<Self> {
        let front = app.active_window();
        let mut windows = Self::all();
        let at = windows
            .iter()
            .position(|w| Some(w.window.upcast_ref()) == front.as_ref());
        match at.or(windows.len().checked_sub(1)) {
            Some(at) => windows.swap_remove(at),
            None => {
                let window = Self::new(app);
                window.new_tab();
                window
            }
        }
    }

    /// Cierra todas las ventanas, si en todas se resuelven los cambios sin guardar.
    pub async fn quit() {
        for window in Self::all() {
            if !window.settle().await {
                return;
            }
        }
        for window in Self::all() {
            window.closing.set(true);
            window.window.close();
        }
    }

    /// Pregunta una sola vez por todas las pestañas con cambios. Falso si se cancela.
    async fn settle(self: &Rc<Self>) -> bool {
        let mut dirty = self.open.borrow().clone();
        dirty.retain(|t| t.is_dirty());
        if dirty.is_empty() {
            return true;
        }
        self.window.present();
        crate::platform::come_forward();
        let files: Vec<Unsaved> = dirty
            .iter()
            .map(|tab| Unsaved {
                name: tab.name(),
                place: tab.path().map(|path| files::folder_label(&path)),
            })
            .collect();
        let Some(chosen) = dialogs::ask_save_all(&self.window, &files).await else {
            return false;
        };
        for (tab, _) in dirty.iter().zip(chosen).filter(|(_, save)| *save) {
            // A la vista, para saber cuál es si hay que elegir dónde guardarla.
            if let Some(page) = tab.page.get() {
                self.tabs.set_selected_page(page);
            }
            if !self.save(tab, false).await {
                return false;
            }
        }
        true
    }

    fn show_tab(&self, tab: &Rc<Tab>) {
        self.window.insert_action_group("deck", Some(&tab.group));
        tab.show_notes(self.notes.state().and_then(|s| s.get()) == Some(true));
        tab.update();
        tab.canvas.grab_focus();
    }

    fn hold_tabs(&self) {
        // Si es el propio arrastre el que la mueve, que siga.
        if !self.tabs.is_transferring_page() {
            steady::hold(self.open.borrow().iter().map(|t| &t.bar));
        }
    }

    /// Una pestaña se puede arrastrar a otra ventana, o fuera para que tenga la suya.
    fn connect_moves(self: &Rc<Self>) {
        let app = self.window.application().and_downcast::<adw::Application>();
        self.tabs.connect_create_window(move |_| {
            let window = Window::new(app.as_ref()?);
            window.window.present();
            Some(window.tabs.clone())
        });
        self.tabs.connect_page_attached(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, page, _| {
                this.hold_tabs();
                let from = Self::all().into_iter().find_map(|window| {
                    let mut open = window.open.borrow_mut();
                    let at = open.iter().position(|t| t.page.get() == Some(page))?;
                    Some(open.remove(at))
                });
                let Some(tab) = from else { return };
                this.open.borrow_mut().push(tab.clone());
                // Su barra de pestañas aún está soltando el arrastre.
                glib::idle_add_local_once(move || {
                    tab.move_to(&this);
                    this.show_tab(&tab);
                });
            }
        ));
        // Una ventana sin pestañas se cierra, pero no mientras se arrastra la última.
        let close_empty = |this: &Rc<Self>| {
            let weak = Rc::downgrade(this);
            glib::idle_add_local_once(move || {
                if let Some(this) = weak.upgrade()
                    && this.tabs.n_pages() == 0
                    && !this.tabs.is_transferring_page()
                {
                    this.closing.set(true);
                    this.window.close();
                }
            });
        };
        self.tabs.connect_page_detached(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _| {
                this.hold_tabs();
                close_empty(&this);
            }
        ));
        self.tabs.connect_is_transferring_page_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| close_empty(&this)
        ));
    }

    fn connect_actions(self: &Rc<Self>) {
        let add = |name: &str, f: fn(&Rc<Window>, Option<Rc<Tab>>)| {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _| f(&this, this.current())
            ));
            self.window.add_action(&action);
        };
        add("new", |w, _| w.new_tab());
        add("new-window", |w, _| {
            if let Some(app) = w.window.application().and_downcast::<adw::Application>() {
                let window = Window::new(&app);
                window.new_tab();
                window.window.present();
            }
        });
        add("clear-recent", |_, _| recent::clear());
        add("open", |w, _| w.choose());
        add("save", |w, t| w.save_action(t, false));
        add("save-as", |w, t| w.save_action(t, true));
        add("export-pdf", |w, t| w.export(t));
        add("print", |w, t| {
            if let Some(t) = t {
                print::start(&w.window, &t);
            }
        });
        add("protect", |_, t| {
            if let Some(t) = t {
                glib::spawn_future_local(passwords::protect(t));
            }
        });
        add("close", |w, _| {
            // Mientras se arrastra fuera, libadwaita no admite que se cierre.
            if let Some(page) = w.tabs.selected_page()
                && !w.tabs.is_transferring_page()
            {
                w.tabs.close_page(&page);
            }
        });
        add("next-tab", |w, _| {
            w.tabs.select_next_page();
        });
        add("find", |_, t| {
            if let Some(t) = t {
                t.start_search(false);
            }
        });
        add("replace", |_, t| {
            if let Some(t) = t {
                t.start_search(true);
            }
        });
        add("present", |w, t| w.present(t, false));
        add("present-here", |w, t| w.present(t, true));
        add("zoom-in", |_, t| {
            if let Some(t) = t {
                t.step_zoom(true);
            }
        });
        add("zoom-out", |_, t| {
            if let Some(t) = t {
                t.step_zoom(false);
            }
        });
        add("sidebar", |_, t| {
            if let Some(t) = t {
                t.split.set_show_sidebar(!t.split.shows_sidebar());
            }
        });
        add("fullscreen", |w, _| {
            w.window.set_fullscreened(!w.window.is_fullscreen())
        });
        add("shortcuts", |w, _| shortcuts(&w.window));
        add("about", |w, _| about(&w.window));
        let with_value =
            |name: &str, kind: &glib::VariantTy, f: fn(&Rc<Window>, &glib::Variant)| {
                let action = gio::SimpleAction::new(name, Some(kind));
                action.connect_activate(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_, value| {
                        if let Some(value) = value {
                            f(&this, value);
                        }
                    }
                ));
                self.window.add_action(&action);
            };
        with_value("zoom", glib::VariantTy::INT32, |w, percent| {
            if let (Some(tab), Some(percent)) = (w.current(), percent.get()) {
                tab.set_zoom(percent);
            }
        });
        with_value("open-recent", glib::VariantTy::STRING, |w, uri| {
            let path = uri.str().and_then(|uri| gio::File::for_uri(uri).path());
            w.open(path.into_iter().collect());
        });
        self.notes.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, _| {
                let on = action.state().and_then(|s| s.get()) == Some(true);
                this.set_notes(!on);
            }
        ));
        self.window.add_action(&self.notes);
    }

    pub fn set_notes(&self, on: bool) {
        self.notes.set_state(&on.to_variant());
        if let Some(tab) = self.current() {
            tab.show_notes(on);
        }
    }

    pub fn enable(&self, name: &str, on: bool) {
        let action = self.window.lookup_action(name);
        if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
            action.set_enabled(on);
        }
    }

    pub fn current(&self) -> Option<Rc<Tab>> {
        let page = self.tabs.selected_page()?;
        self.open
            .borrow()
            .iter()
            .find(|t| t.page.get() == Some(&page))
            .cloned()
    }

    pub fn retitle(&self) {
        if let Some(tab) = self.current() {
            self.window
                .set_title(Some(&format!("{} — Petal", tab.name())));
        }
    }

    pub fn new_tab(self: &Rc<Self>) {
        match files::new() {
            Ok(uid) => {
                self.add(uid);
            }
            Err(error) => eprintln!("petal: {error}"),
        }
    }

    fn add(self: &Rc<Self>, uid: u64) -> Rc<Tab> {
        let tab = Tab::new(self, uid);
        self.open.borrow_mut().push(tab.clone());
        let page = self.tabs.append(&tab.root);
        let _ = tab.page.set(page.clone());
        tab.reviewer.prepare(&tab);
        tab.update();
        start::fill(&tab);
        self.tabs.set_selected_page(&page);
        self.window.insert_action_group("deck", Some(&tab.group));
        tab.canvas.grab_focus();
        tab
    }

    /// Pone una presentación en la pestaña a la vista si está sin tocar, o en una nueva.
    pub fn place(self: &Rc<Self>, uid: u64) -> Rc<Tab> {
        let tab = match self.current().filter(|t| t.is_untouched()) {
            Some(tab) => {
                tab.set_document(uid);
                tab
            }
            None => self.add(uid),
        };
        tab.leave_start();
        tab.canvas.grab_focus();
        tab
    }

    fn choose(self: &Rc<Self>) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            let dialog = gtk::FileDialog::builder()
                .title(t!("Open Presentation"))
                .filters(&files::presentations())
                .build();
            if let Ok(list) = dialog.open_multiple_future(Some(&this.window)).await {
                let paths = list
                    .iter::<gio::File>()
                    .flatten()
                    .filter_map(|f| f.path())
                    .collect();
                this.open(paths);
            }
        });
    }

    pub fn open(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            for path in paths {
                this.open_one(path).await;
            }
        });
    }

    async fn open_one(self: &Rc<Self>, path: PathBuf) {
        for window in Self::all() {
            let open = window.open.borrow();
            let same = |t: &&Rc<Tab>| t.path().is_some_and(|open| same_file(&open, &path));
            if let Some(tab) = open.iter().find(same).cloned()
                && let Some(page) = tab.page.get()
            {
                drop(open);
                window.tabs.set_selected_page(page);
                window.window.present();
                tab.watch.changed();
                return;
            }
        }
        if let Some(file) = self.read(path).await {
            let tab = self.place(file.opened.uid);
            let path = file.path.clone();
            file.show(&tab);
            recent::remember(&path, &tab);
        }
    }

    /// Lee un archivo. Si no se puede, lo cuenta.
    async fn read(self: &Rc<Self>, path: PathBuf) -> Option<OpenFile> {
        let stamp = Cell::new(Stamp::of(&path));
        let read = async |password| {
            stamp.set(Stamp::of(&path));
            files::open(path.clone(), password).await
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let (opened, password) = passwords::ask(&self.window, &name, read).await?;
        match opened {
            Ok(opened) => Some(OpenFile {
                opened,
                password,
                stamp: stamp.get(),
                path: path.clone(),
            }),
            Err(error) => {
                eprintln!("petal: {}: {error:?}", path.display());
                dialogs::open_failed(&self.window, &name, error.detail(&path)).await;
                None
            }
        }
    }

    /// Vuelve a abrir el archivo en la misma pestaña y en la misma diapositiva, sin los cambios que
    /// hubiera. Si no se puede leer, se queda como estaba.
    pub fn reload(self: &Rc<Self>, tab: Rc<Tab>) {
        let (this, Some(path)) = (self.clone(), tab.path()) else {
            return;
        };
        let uid = tab.uid.get();
        glib::spawn_future_local(async move {
            let Some(file) = this.read(path).await else {
                return;
            };
            // Mientras se leía se ha podido cerrar o abrir otra.
            let slide = engine::read(uid, |d| d.selection.slide);
            let (Some(slide), true) = (slide, tab.uid.get() == uid) else {
                engine::close(file.opened.uid);
                return;
            };
            let count = engine::read(file.opened.uid, |d| d.doc.slides.len()).unwrap_or(0);
            let index = slide.min(count.saturating_sub(1));
            let _ = engine::run(file.opened.uid, "slide.go", json!({"index": index}));
            tab.set_document(file.opened.uid);
            file.show(&tab);
        });
    }

    pub fn save_action(self: &Rc<Self>, tab: Option<Rc<Tab>>, choose: bool) {
        let (this, Some(tab)) = (self.clone(), tab) else {
            return;
        };
        glib::spawn_future_local(async move {
            this.save(&tab, choose).await;
        });
    }

    /// Guarda y dice si quedó guardada. Si el archivo abierto perdería algo, la primera vez
    /// pregunta antes de escribir encima.
    async fn save(self: &Rc<Self>, tab: &Rc<Tab>, mut choose: bool) -> bool {
        loop {
            match self.try_save(tab, choose).await {
                Some(saved) => return saved,
                None => choose = true,
            }
        }
    }

    /// Un intento de guardar. Nada si ha fallado y hay que elegir otro sitio.
    async fn try_save(self: &Rc<Self>, tab: &Rc<Tab>, choose: bool) -> Option<bool> {
        let original = tab.original.borrow().clone();
        // Sin ruta en el motor, el archivo está dañado: ese no se sobrescribe nunca.
        let current = engine::read(tab.uid.get(), |d| d.path.clone())
            .flatten()
            .map(PathBuf::from)
            .filter(|path| files::is_writable(path));
        // Un formato que Petal no escribe va a otro archivo: se dice qué no llegará a él.
        let elsewhere = original.as_ref().filter(|path| !files::is_writable(path));
        if elsewhere.is_some() && !choose {
            let lost = tab.lost().await;
            if !lost.is_empty() {
                let reason = losses::reason();
                match dialogs::ask_losses(&self.window, reason, &lost, false).await {
                    Losses::Cancel => return Some(false),
                    Losses::Copy | Losses::Overwrite => {}
                }
            }
        }
        let mut choose = choose || current.is_none();
        if original.is_some() && !choose {
            let lost = tab.lost().await;
            if !lost.is_empty() {
                let reason = losses::reason();
                match dialogs::ask_losses(&self.window, reason, &lost, true).await {
                    Losses::Cancel => return Some(false),
                    Losses::Copy => choose = true,
                    Losses::Overwrite => {}
                }
            }
        }
        if let Some(path) = current.as_ref().filter(|_| !choose) {
            match tab.watch.before_saving(&self.window, path).await {
                Losses::Cancel => return Some(false),
                Losses::Copy => choose = true,
                Losses::Overwrite => {}
            }
        }
        // Preparar lo que se va a escribir puede tardar: si entretanto cambia, se pregunta otra vez.
        let before = current.as_deref().filter(|_| !choose).map(Stamp::of);
        let path = match current.clone() {
            Some(path) if !choose => path,
            _ => {
                let name = match &original {
                    Some(original) => files::copy_name(original),
                    None => format!("{}.pptx", tab.stem()),
                };
                let dialog = gtk::FileDialog::builder()
                    .title(if original.is_some() {
                        t!("Save a Copy")
                    } else {
                        t!("Save Presentation")
                    })
                    .initial_name(name)
                    .filters(&files::presentations())
                    .build();
                let folder = original
                    .clone()
                    .or(current.clone())
                    .and_then(|p| p.parent().map(gio::File::for_path));
                dialog.set_initial_folder(folder.as_ref());
                let Ok(file) = dialog.save_future(Some(&self.window)).await else {
                    return Some(false);
                };
                let Some(path) = file.path() else {
                    return Some(false);
                };
                files::with_extension(path, "pptx", &files::WRITABLE)
            }
        };
        let same = original.as_ref().is_some_and(|o| same_file(o, &path));
        if choose && same && (current.is_none() || !tab.lost().await.is_empty()) {
            tab.toast(t!("Choose another name to keep the original intact."));
            return Some(false);
        }
        let password = tab.password.borrow().clone();
        let saving = tab.watch.saving();
        let sealed = tab.recovery_password();
        let saved = files::save(
            tab.uid.get(),
            path.clone(),
            password.clone(),
            sealed,
            before,
        )
        .await;
        if saved == Ok(true) {
            tab.watch.follow(Some((&path, Stamp::of(&path))));
        }
        drop(saving);
        match saved {
            Ok(false) => Box::pin(self.try_save(tab, choose)).await,
            Ok(true) => {
                // Mientras se guardaba se ha podido cambiar: eso queda por guardar.
                tab.file_password.replace(password);
                tab.set_original(None);
                recent::remember(&path, tab);
                Some(true)
            }
            Err(error) => {
                eprintln!("petal: {error}");
                let detail = t!("Your changes are still open. Try another folder or name.");
                let elsewhere = dialogs::save_failed(&self.window, &tab.name(), detail).await;
                (!elsewhere).then_some(false)
            }
        }
    }

    /// ¿Se puede cerrar la pestaña? Pregunta si hay cambios sin guardar.
    async fn confirm(self: &Rc<Self>, tab: &Rc<Tab>) -> bool {
        if !tab.is_dirty() {
            return true;
        }
        match dialogs::ask_save(&self.window, &tab.name()).await {
            Changes::Cancel => false,
            Changes::Discard => true,
            Changes::Save => self.save(tab, false).await,
        }
    }

    fn export(self: &Rc<Self>, tab: Option<Rc<Tab>>) {
        let (this, Some(tab)) = (self.clone(), tab) else {
            return;
        };
        // Como al imprimir: decirlo antes de pedir un nombre.
        if engine::read(tab.uid.get(), |d| print::visible(&d.doc).is_empty()) == Some(true) {
            tab.toast(t!("All the slides are hidden"));
            return;
        }
        glib::spawn_future_local(async move {
            let dialog = gtk::FileDialog::builder()
                .title(t!("Export to PDF"))
                .initial_name(format!("{}.pdf", tab.stem()))
                .build();
            let Ok(file) = dialog.save_future(Some(&this.window)).await else {
                return;
            };
            let (Some(path), Some(doc)) =
                (file.path(), engine::read(tab.uid.get(), |d| d.doc.clone()))
            else {
                return;
            };
            tab.toast(t!("Exporting…"));
            match files::export_pdf(doc, files::with_extension(path, "pdf", &["pdf"])).await {
                Ok(()) => tab.toast(t!("PDF exported")),
                Err(error) => {
                    eprintln!("petal: {error}");
                    tab.toast(t!("Could not export the PDF"));
                }
            }
        });
    }

    fn present(self: &Rc<Self>, tab: Option<Rc<Tab>>, here: bool) {
        let Some(tab) = tab else { return };
        let Some((doc, slide)) =
            engine::read(tab.uid.get(), |d| (d.doc.clone(), d.selection.slide))
        else {
            return;
        };
        let _ = engine::run(tab.uid.get(), "text.exit", json!({}));
        // Presentar no cambia la diapositiva en la que se estaba trabajando.
        let folder = tab.path().and_then(|p| Some(p.parent()?.to_owned()));
        show::start(
            &self.window,
            doc,
            (here.then_some(slide), folder),
            move || {
                tab.changed();
                tab.canvas.grab_focus();
            },
        );
    }
}

/// Compara por identidad, no por nombre: así tampoco vale un enlace al original.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b
        || match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

fn about(window: &adw::ApplicationWindow) {
    let about = About {
        name: "Petal",
        id: app_id(),
        version: env!("CARGO_PKG_VERSION"),
        developer: "David Prieto",
        comments: t!("Presentations for GNOME, powered by the DeckCraft engine."),
        repository: Some("https://github.com/frandavid100/petal"),
        news: &[],
    };
    about.show(window);
}

fn shortcuts(window: &adw::ApplicationWindow) {
    let file = [
        (t!("New"), "<Control>n"),
        (t!("New Window"), "<Control><Shift>n"),
        (t!("Open…"), "<Control>o"),
        (t!("Save"), "<Control>s"),
        (t!("Save As…"), "<Control><Shift>s"),
        (t!("Print…"), "<Control>p"),
        (t!("Close"), "<Control>w"),
        (t!("Quit"), "<Control>q"),
    ];
    let show = [
        (t!("New Slide"), "<Control>m"),
        (
            t!("Move the Slide Selected in the Sidebar"),
            "<Alt>Up <Alt>Down",
        ),
        (t!("Present"), "F5"),
        (t!("Present from This Slide"), "<Shift>F5"),
        (t!("Black Screen While Presenting"), "b"),
    ];
    let edit = [
        (t!("Undo"), "<Control>z"),
        (t!("Redo"), "<Control><Shift>z"),
        (t!("Repeat Formatting"), "F4"),
        (t!("Search"), "<Control>f"),
        (t!("Replace"), "<Control>h"),
        (t!("Duplicate"), "<Control>d"),
        (t!("Group"), "<Control>g"),
        (t!("Bold"), "<Control>b"),
        (t!("Italic"), "<Control>i"),
        (t!("Underline"), "<Control>u"),
    ];
    let interface = [
        (t!("Show or Hide Sidebar"), "F9"),
        (t!("Zoom In"), "<Control>plus"),
        (t!("Zoom Out"), "<Control>minus"),
        (t!("Fit to Window"), "<Control>0"),
        (t!("Full Screen"), "F11"),
        (t!("Main Menu"), "F10"),
        (t!("Keyboard Shortcuts"), "<Control>question"),
    ];
    posy_ui::shortcuts::show(
        window,
        &[
            (t!("File"), &file[..]),
            (t!("Presentation"), &show),
            (t!("Editing"), &edit),
            (t!("Interface"), &interface),
        ],
    );
}
