//! La ventana: pestañas, acciones de la ventana, abrir, guardar y cerrar.
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::json;

use crate::{APP_ID, engine, files, print, recent, show, t, tab::Tab};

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

const SHORTCUTS: [(&str, &[&str]); 24] = [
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
        for (action, keys) in SHORTCUTS {
            app.set_accels_for_action(action, keys);
        }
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

    /// Pregunta por cada pestaña con cambios. Falso si se cancela.
    async fn settle(self: &Rc<Self>) -> bool {
        let dirty: Vec<Rc<Tab>> = self
            .open
            .borrow()
            .iter()
            .filter(|t| t.is_dirty())
            .cloned()
            .collect();
        for tab in dirty {
            self.window.present();
            if let Some(page) = tab.page.get() {
                self.tabs.set_selected_page(page);
            }
            if !self.confirm(&tab).await {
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
            move |_, _, _| close_empty(&this)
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
        add("close", |w, _| {
            if let Some(page) = w.tabs.selected_page() {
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
        tab.update();
        self.tabs.set_selected_page(&page);
        self.window.insert_action_group("deck", Some(&tab.group));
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
            let same = open.iter().find(|t| t.path().as_ref() == Some(&path));
            if let Some(page) = same.and_then(|t| t.page.get()) {
                let page = page.clone();
                drop(open);
                window.tabs.set_selected_page(&page);
                window.window.present();
                return;
            }
        }
        match files::open(path.clone()).await {
            Ok(opened) => {
                let blank = self.current().filter(|t| t.is_untouched());
                let tab = match blank {
                    Some(tab) => {
                        tab.set_document(opened.uid);
                        tab
                    }
                    None => self.add(opened.uid),
                };
                recent::remember(&path);
                tab.original.replace(Some(path));
                tab.update();
                if opened.lost > 0 {
                    tab.toast(t!("Some slides couldn’t be read and are missing."));
                } else if opened.damaged {
                    tab.toast(t!("Part of this file is damaged and may be missing."));
                }
            }
            Err(error) => {
                eprintln!("petal: {}: {error}", path.display());
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let dialog =
                    adw::AlertDialog::new(Some(t!("Could Not Open the File")), Some(&name));
                dialog.add_response("ok", t!("Close"));
                dialog.present(Some(&self.window));
            }
        }
    }

    fn save_action(self: &Rc<Self>, tab: Option<Rc<Tab>>, choose: bool) {
        let (this, Some(tab)) = (self.clone(), tab) else {
            return;
        };
        glib::spawn_future_local(async move {
            this.save(&tab, choose).await;
        });
    }

    /// Guarda y dice si quedó guardada. Un archivo abierto nunca se sobrescribe: el motor
    /// todavía pierde algunas cosas al guardar, así que la primera vez se hace una copia.
    async fn save(self: &Rc<Self>, tab: &Rc<Tab>, choose: bool) -> bool {
        let original = tab.original.borrow().clone();
        let current = engine::read(tab.uid.get(), |d| d.path.clone())
            .flatten()
            .filter(|_| original.is_none());
        let path = match current {
            Some(path) if !choose => PathBuf::from(path),
            current => {
                if original.is_some() && !choose && !self.explain_copy().await {
                    return false;
                }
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
                    .or(current.map(PathBuf::from))
                    .and_then(|p| p.parent().map(gio::File::for_path));
                dialog.set_initial_folder(folder.as_ref());
                let Ok(file) = dialog.save_future(Some(&self.window)).await else {
                    return false;
                };
                let Some(path) = file.path() else {
                    return false;
                };
                files::with_extension(path, "pptx", &files::WRITABLE)
            }
        };
        if original.as_ref().is_some_and(|o| same_file(o, &path)) {
            tab.toast(t!("Choose another name to keep the original intact."));
            return false;
        }
        match files::save(tab.uid.get(), path.clone()).await {
            Ok(()) => {
                tab.original.replace(None);
                tab.update();
                recent::remember(&path);
                true
            }
            Err(error) => {
                eprintln!("petal: {error}");
                let dialog = adw::AlertDialog::new(
                    Some(t!("Could Not Save")),
                    Some(t!(
                        "Your changes are still open. Try another folder or name."
                    )),
                );
                dialog.add_response("ok", t!("Close"));
                dialog.present(Some(&self.window));
                false
            }
        }
    }

    async fn explain_copy(&self) -> bool {
        let dialog = adw::AlertDialog::new(
            Some(t!("Save a Copy")),
            Some(t!(
                "This test version can still lose some content when saving, such as certain SmartArt graphics or chart data. Petal keeps your original as it is and saves a copy."
            )),
        );
        dialog.add_responses(&[("cancel", t!("Cancel")), ("copy", t!("Save a Copy…"))]);
        dialog.set_response_appearance("copy", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("copy"));
        dialog.set_close_response("cancel");
        dialog.choose_future(Some(&self.window)).await == "copy"
    }

    /// ¿Se puede cerrar la pestaña? Pregunta si hay cambios sin guardar.
    async fn confirm(self: &Rc<Self>, tab: &Rc<Tab>) -> bool {
        if !tab.is_dirty() {
            return true;
        }
        let dialog = adw::AlertDialog::new(
            Some(&t!("Save Changes to “{name}”?").replace("{name}", &tab.name())),
            Some(t!(
                "If you continue without saving, your changes will be lost."
            )),
        );
        dialog.add_responses(&[
            ("cancel", t!("Cancel")),
            ("discard", t!("Discard")),
            ("save", t!("Save")),
        ]);
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        match dialog.choose_future(Some(&self.window)).await.as_str() {
            "discard" => true,
            "save" => self.save(tab, false).await,
            _ => false,
        }
    }

    fn export(self: &Rc<Self>, tab: Option<Rc<Tab>>) {
        let (this, Some(tab)) = (self.clone(), tab) else {
            return;
        };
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
        show::start(&self.window, doc, here.then_some(slide), move |last| {
            tab.command("slide.go", json!({"index": last}));
            tab.canvas.grab_focus();
        });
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
    let about = adw::AboutDialog::builder()
        .application_name("Petal")
        .application_icon(APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .developer_name("David Prieto")
        .license_type(gtk::License::Gpl30)
        .comments(t!(
            "Presentations for GNOME, powered by the DeckCraft engine."
        ))
        .website("https://github.com/frandavid100/petal")
        .build();
    about.present(Some(window));
}

fn shortcuts(window: &adw::ApplicationWindow) {
    let groups: [(&str, &[(&str, &str)]); 4] = [
        (
            t!("Presentation"),
            &[
                (t!("Present"), "F5"),
                (t!("Present from This Slide"), "<Shift>F5"),
                (t!("Black Screen While Presenting"), "b"),
                (t!("New Slide"), "<Control>m"),
            ],
        ),
        (
            t!("File"),
            &[
                (t!("New"), "<Control>n"),
                (t!("New Window"), "<Control><Shift>n"),
                (t!("Open…"), "<Control>o"),
                (t!("Save"), "<Control>s"),
                (t!("Save As…"), "<Control><Shift>s"),
                (t!("Print"), "<Control>p"),
                (t!("Close"), "<Control>w"),
                (t!("Quit"), "<Control>q"),
            ],
        ),
        (
            t!("Editing"),
            &[
                (t!("Undo"), "<Control>z"),
                (t!("Redo"), "<Control><Shift>z"),
                (t!("Search"), "<Control>f"),
                (t!("Replace"), "<Control>h"),
                (t!("Duplicate"), "<Control>d"),
                (t!("Group"), "<Control>g"),
                (t!("Bold"), "<Control>b"),
                (t!("Italic"), "<Control>i"),
                (t!("Underline"), "<Control>u"),
            ],
        ),
        (
            t!("View"),
            &[
                (t!("Show or Hide Sidebar"), "F9"),
                (t!("Zoom In"), "<Control>plus"),
                (t!("Zoom Out"), "<Control>minus"),
                (t!("Fit to Window"), "<Control>0"),
                (t!("Full Screen"), "F11"),
                (t!("Main Menu"), "F10"),
                (t!("Keyboard Shortcuts"), "<Control>question"),
            ],
        ),
    ];
    // Como en Leaf: el diálogo de libadwaita 1.8 si está, y si no la ventana de GTK.
    let modern = adw::minor_version() >= 8;
    let (group, item) = if modern {
        ("AdwShortcutsSection", "AdwShortcutsItem")
    } else {
        ("GtkShortcutsGroup", "GtkShortcutsShortcut")
    };
    let mut body = String::new();
    for (title, items) in groups {
        let title = glib::markup_escape_text(title);
        body +=
            &format!(r#"<child><object class="{group}"><property name="title">{title}</property>"#);
        for (title, keys) in items {
            let (title, keys) = (
                glib::markup_escape_text(title),
                glib::markup_escape_text(keys),
            );
            body += &format!(
                r#"<child><object class="{item}"><property name="title">{title}</property><property name="accelerator">{keys}</property></object></child>"#
            );
        }
        body += "</object></child>";
    }
    let (open, close) = if modern {
        (r#"<object class="AdwShortcutsDialog" id="shortcuts">"#, "")
    } else {
        (
            r#"<object class="GtkShortcutsWindow" id="shortcuts"><property name="modal">true</property><child><object class="GtkShortcutsSection"><property name="section-name">all</property><property name="max-height">14</property>"#,
            "</object></child>",
        )
    };
    let builder = gtk::Builder::new();
    if let Err(error) = builder.add_from_string(&format!(
        "<interface>{open}{body}{close}</object></interface>"
    )) {
        eprintln!("petal: {error}");
    } else if let Some(dialog) = builder.object::<adw::Dialog>("shortcuts") {
        dialog.set_title(t!("Keyboard Shortcuts"));
        dialog.present(Some(window));
    } else if let Some(dialog) = builder.object::<gtk::Window>("shortcuts") {
        dialog.set_transient_for(Some(window));
        dialog.present();
    }
}
