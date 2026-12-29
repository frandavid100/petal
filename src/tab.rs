//! Una presentación abierta: panel de diapositivas, lienzo, notas y barra inferior.
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::{Value, json};

use crate::{
    canvas::Canvas,
    engine, files,
    sidebar::{self, Sidebar},
    t,
    toolbar::{self, Run, Toolbar},
    ui,
    window::Window,
};

pub struct Tab {
    pub uid: Cell<u64>,
    pub root: adw::BreakpointBin,
    pub split: adw::OverlaySplitView,
    pub page: OnceCell<adw::TabPage>,
    pub canvas: Canvas,
    pub group: gio::SimpleActionGroup,
    /// El archivo del que viene, mientras no se haya guardado una copia. Nunca se escribe en él.
    pub original: RefCell<Option<PathBuf>>,
    window: std::rc::Weak<Window>,
    sidebar: Rc<Sidebar>,
    toolbar: Rc<Toolbar>,
    title: adw::WindowTitle,
    toasts: adw::ToastOverlay,
    toast: RefCell<Option<adw::Toast>>,
    gates: Vec<(gio::SimpleAction, &'static str)>,
    image: gio::SimpleAction,
    alt: gio::SimpleAction,
    notes: gtk::TextView,
    notes_area: gtk::Box,
    search: gtk::SearchBar,
    entry: gtk::SearchEntry,
    count: gtk::Label,
    found: RefCell<(Vec<Value>, usize)>,
    zoom: gtk::Button,
    syncing: Cell<bool>,
    pending: Cell<bool>,
}

impl Tab {
    pub fn new(window: &Rc<Window>, uid: u64) -> Rc<Self> {
        Rc::new_cyclic(|weak: &std::rc::Weak<Tab>| {
            let run: Run = Rc::new({
                let weak = weak.clone();
                move |command, params| {
                    if let Some(tab) = weak.upgrade() {
                        tab.command(command, params);
                    }
                }
            });
            let changed: Rc<dyn Fn()> = Rc::new({
                let weak = weak.clone();
                move || {
                    if let Some(tab) = weak.upgrade() {
                        tab.changed();
                    }
                }
            });
            let canvas = Canvas::new(uid);
            let sidebar = Sidebar::new(uid, changed.clone());
            let toolbar = Toolbar::new(uid, run.clone());
            canvas.connect_changed({
                let changed = changed.clone();
                move || changed()
            });
            canvas.connect_failed({
                let weak = weak.clone();
                move |error| {
                    if let Some(tab) = weak.upgrade() {
                        tab.refuse(error);
                    }
                }
            });
            canvas.connect_context({
                let weak = weak.clone();
                move |x, y| {
                    if let Some(tab) = weak.upgrade() {
                        tab.context_menu(x, y);
                    }
                }
            });
            let (group, gates) = toolbar::actions(run);
            let action = |name: &str, f: fn(&Rc<Tab>)| {
                let action = gio::SimpleAction::new(name, None);
                let weak = weak.clone();
                action.connect_activate(move |_, _| {
                    if let Some(tab) = weak.upgrade() {
                        f(&tab);
                    }
                });
                group.add_action(&action);
                action
            };
            action("image-add", |t| t.choose_image("insert.picture"));
            let image = action("image-replace", |t| t.choose_image("picture.change"));
            let alt = action("alt-text", Tab::alt_text);
            action("cut", |t| t.copy(true));
            action("copy", |t| t.copy(false));
            action("paste", Tab::paste);

            // Contenido: búsqueda, lienzo y notas.
            let scroll = gtk::ScrolledWindow::new();
            scroll.set_child(Some(&canvas));
            scroll.set_vexpand(true);
            let notes = gtk::TextView::new();
            notes.set_wrap_mode(gtk::WrapMode::WordChar);
            notes.set_left_margin(12);
            notes.set_right_margin(12);
            notes.set_top_margin(6);
            notes.set_bottom_margin(6);
            notes.buffer().set_enable_undo(false);
            notes.update_property(&[gtk::accessible::Property::Label(t!("Speaker Notes"))]);
            let notes_scroll = gtk::ScrolledWindow::new();
            notes_scroll.set_child(Some(&notes));
            notes_scroll.set_vexpand(true);
            let notes_area = ui::column(0);
            notes_area.set_height_request(96);
            let caption = gtk::Label::new(Some(t!("Speaker Notes")));
            caption.set_xalign(0.0);
            caption.set_margin_start(12);
            caption.set_margin_top(6);
            caption.add_css_class("caption-heading");
            caption.add_css_class("dim-label");
            notes_area.append(&caption);
            notes_area.append(&notes_scroll);
            notes_area.add_css_class("view");
            notes_area.set_visible(false);
            let paned = gtk::Paned::new(gtk::Orientation::Vertical);
            paned.set_start_child(Some(&scroll));
            paned.set_end_child(Some(&notes_area));
            paned.set_resize_end_child(false);
            paned.set_shrink_start_child(false);
            paned.set_shrink_end_child(false);

            let entry = gtk::SearchEntry::new();
            entry.set_hexpand(true);
            entry.set_placeholder_text(Some(t!("Search in slides")));
            let count = gtk::Label::new(None);
            count.add_css_class("dim-label");
            count.add_css_class("numeric");
            let previous = ui::icon_button("go-up-symbolic", t!("Previous Result"));
            let next = ui::icon_button("go-down-symbolic", t!("Next Result"));
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.append(&entry);
            line.append(&count);
            line.append(&previous);
            line.append(&next);
            let clamp = adw::Clamp::new();
            clamp.set_maximum_size(480);
            clamp.set_child(Some(&line));
            clamp.set_hexpand(true);
            let search = gtk::SearchBar::new();
            search.set_child(Some(&clamp));
            search.connect_entry(&entry);

            // Cabecera del documento.
            let title = adw::WindowTitle::new("", "");
            let header = adw::HeaderBar::new();
            header.set_title_widget(Some(&title));
            let side = ui::icon_toggle("sidebar-show-symbolic", t!("Slides"));
            header.pack_start(&side);
            for (icon, label, name) in [
                ("edit-undo-symbolic", t!("Undo"), "deck.undo"),
                ("edit-redo-symbolic", t!("Redo"), "deck.redo"),
            ] {
                let button = ui::icon_button(icon, label);
                button.set_action_name(Some(name));
                header.pack_start(&button);
            }
            let (menu, zoom) = document_menu();
            header.pack_end(&menu);
            let present = ui::icon_button("petal-present-symbolic", t!("Present"));
            present.set_action_name(Some("win.present"));
            header.pack_end(&present);

            let bars = ui::column(0);
            bars.append(&header);
            let tabs = adw::TabBar::new();
            tabs.set_view(Some(&window.tabs));
            tabs.set_autohide(true);
            bars.append(&tabs);
            bars.append(&search);
            let toasts = adw::ToastOverlay::new();
            toasts.set_child(Some(&paned));
            let content = adw::ToolbarView::new();
            content.add_top_bar(&bars);
            content.set_content(Some(&toasts));
            content.add_bottom_bar(&toolbar.root);
            content.set_top_bar_style(adw::ToolbarStyle::Raised);
            content.set_bottom_bar_style(adw::ToolbarStyle::Raised);

            // Panel de diapositivas.
            let side_header = adw::HeaderBar::new();
            side_header.set_show_end_title_buttons(false);
            side_header.set_title_widget(Some(&adw::WindowTitle::new(t!("Slides"), "")));
            let find = ui::icon_toggle("system-search-symbolic", t!("Search"));
            find.bind_property("active", &search, "search-mode-enabled")
                .bidirectional()
                .sync_create()
                .build();
            side_header.pack_start(&find);
            let main = gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .tooltip_text(t!("Main Menu"))
                .primary(true)
                .menu_model(&main_menu())
                .build();
            side_header.pack_end(&main);
            let slides = gtk::ScrolledWindow::new();
            slides.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
            slides.set_child(Some(&sidebar.list));
            let layouts = gtk::Popover::new();
            layouts.set_position(gtk::PositionType::Top);
            layouts.connect_show({
                let weak = weak.clone();
                move |popover| {
                    let Some(tab) = weak.upgrade() else { return };
                    let weak = weak.clone();
                    popover.set_child(Some(&sidebar::layouts(
                        tab.uid.get(),
                        Rc::new(move |name| {
                            if let Some(tab) = weak.upgrade() {
                                tab.command("slide.new", json!({"layout": name}));
                            }
                        }),
                    )));
                }
            });
            let add = adw::SplitButton::builder()
                .label(t!("New Slide"))
                .action_name("deck.slide-new")
                .popover(&layouts)
                .direction(gtk::ArrowType::Up)
                .dropdown_tooltip(t!("Choose a Layout"))
                .margin_start(12)
                .margin_end(12)
                .margin_top(8)
                .margin_bottom(8)
                .hexpand(true)
                .build();
            add.add_css_class("new-slide");
            let panel = adw::ToolbarView::new();
            panel.add_top_bar(&side_header);
            panel.set_content(Some(&slides));
            panel.add_bottom_bar(&add);

            let split = adw::OverlaySplitView::new();
            split.set_sidebar(Some(&panel));
            split.set_content(Some(&content));
            split.set_min_sidebar_width(240.0);
            split.set_max_sidebar_width(240.0);
            split
                .bind_property("show-sidebar", &side, "active")
                .bidirectional()
                .sync_create()
                .build();
            let root = adw::BreakpointBin::new();
            root.set_size_request(360, 320);
            root.set_child(Some(&split));
            let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                760.0,
                adw::LengthUnit::Sp,
            ));
            narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
            root.add_breakpoint(narrow);

            let on = |f: fn(&Rc<Tab>)| {
                let weak = weak.clone();
                move || {
                    if let Some(tab) = weak.upgrade() {
                        f(&tab);
                    }
                }
            };
            let f = on(Tab::find);
            entry.connect_search_changed(move |_| f());
            let f = on(|t| t.step_result(1));
            entry.connect_activate(move |_| f());
            let f = on(|t| t.step_result(1));
            next.connect_clicked(move |_| f());
            let f = on(|t| t.step_result(-1));
            previous.connect_clicked(move |_| f());
            entry.connect_stop_search({
                let canvas = canvas.clone();
                move |_| {
                    canvas.grab_focus();
                }
            });
            let f = on(Tab::write_notes);
            notes.buffer().connect_changed(move |_| f());
            connect_clipboard_keys(weak, canvas.upcast_ref(), false);
            connect_clipboard_keys(weak, sidebar.list.upcast_ref(), true);
            connect_drop(weak, &canvas);

            Self {
                uid: Cell::new(uid),
                root,
                split,
                page: OnceCell::new(),
                canvas,
                group,
                original: RefCell::new(None),
                window: Rc::downgrade(window),
                sidebar,
                toolbar,
                title,
                toasts,
                toast: RefCell::default(),
                gates,
                image,
                alt,
                notes,
                notes_area,
                search,
                entry,
                count,
                found: RefCell::default(),
                zoom,
                syncing: Cell::new(false),
                pending: Cell::new(false),
            }
        })
    }

    /// Pone otra presentación en esta pestaña, en lugar de una en blanco sin tocar.
    pub fn set_document(self: &Rc<Self>, uid: u64) {
        let old = self.uid.replace(uid);
        self.sidebar.set_document(uid);
        self.toolbar.set_document(uid);
        self.canvas.set_document(uid);
        engine::close(old);
        self.update();
    }

    pub fn is_untouched(&self) -> bool {
        self.original.borrow().is_none()
            && engine::read(self.uid.get(), |d| d.path.is_none() && !d.is_dirty()) == Some(true)
    }

    pub fn is_dirty(&self) -> bool {
        engine::read(self.uid.get(), |d| d.is_dirty()) == Some(true)
    }

    pub fn name(&self) -> String {
        if let Some(original) = self.original.borrow().as_ref() {
            return original
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        let path = engine::read(self.uid.get(), |d| d.path.clone()).flatten();
        match path {
            Some(path) => PathBuf::from(path)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            None => t!("New Presentation").into(),
        }
    }

    pub fn toast(&self, text: &str) {
        let toast = adw::Toast::builder()
            .title(text)
            .use_markup(false)
            .timeout(4)
            .build();
        if let Some(old) = self.toast.replace(Some(toast.clone())) {
            old.dismiss();
        }
        self.toasts.add_toast(toast);
    }

    /// El motor contesta en inglés y con detalles suyos: van a la salida de errores.
    fn refuse(&self, error: &str) {
        eprintln!("petal: {error}");
        self.toast(t!("That can’t be done here."));
    }

    pub fn command(self: &Rc<Self>, command: &str, params: Value) {
        if command.is_empty() {
            self.canvas.grab_focus();
        } else {
            match engine::run(self.uid.get(), command, params) {
                Err(error) => self.refuse(&error),
                // Una tabla nueva queda lista para escribir en su primera celda.
                Ok(new) if command == "insert.table" => {
                    let _ = engine::run(
                        self.uid.get(),
                        "text.edit",
                        json!({"id": new["id"], "cell": [0, 0]}),
                    );
                }
                Ok(_) => {}
            }
        }
        self.changed();
    }

    /// El lienzo se pone al día en el acto; lo demás, una vez por vuelta del bucle.
    pub fn changed(self: &Rc<Self>) {
        self.canvas.refresh();
        if self.pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(tab) = weak.upgrade() {
                tab.update();
            }
        });
    }

    pub fn update(self: &Rc<Self>) {
        self.pending.set(false);
        let uid = self.uid.get();
        self.canvas.refresh();
        self.sidebar.sync();
        self.toolbar.sync();
        for (action, command) in &self.gates {
            action.set_enabled(engine::enabled(uid, command));
        }
        self.image
            .set_enabled(engine::enabled(uid, "picture.change"));
        self.alt
            .set_enabled(engine::read(uid, |d| d.selection.shapes.len() == 1) == Some(true));
        let (name, dirty) = (self.name(), self.is_dirty());
        let shown = if dirty {
            format!("● {name}")
        } else {
            name.clone()
        };
        self.title.set_title(&shown);
        if let Some(page) = self.page.get() {
            page.set_title(&shown);
        }
        if let Some(window) = self.window.upgrade() {
            window.retitle();
        }
        let notes = engine::read(uid, |d| {
            d.doc.slides.get(d.selection.slide).map(|s| s.notes_text())
        })
        .flatten()
        .unwrap_or_default();
        let buffer = self.notes.buffer();
        if buffer.text(&buffer.start_iter(), &buffer.end_iter(), true) != notes {
            self.syncing.set(true);
            buffer.set_text(&notes);
            self.syncing.set(false);
        }
        self.zoom
            .set_label(&format!("{:.0} %", self.canvas.zoom() * 100.0));
    }

    // --- Zoom y notas ---------------------------------------------------------------------

    pub fn step_zoom(self: &Rc<Self>, up: bool) {
        self.canvas.step_zoom(up);
        self.changed();
    }
    pub fn fit(self: &Rc<Self>) {
        self.canvas.set_zoom(None);
        self.changed();
    }

    pub fn show_notes(&self, on: bool) {
        self.notes_area.set_visible(on);
    }

    fn write_notes(self: &Rc<Self>) {
        if self.syncing.get() {
            return;
        }
        let buffer = self.notes.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
        self.command(
            "slide.notes",
            json!({"text": text.as_str(), "coalesce": true}),
        );
    }

    // --- Búsqueda -------------------------------------------------------------------------

    pub fn start_search(&self) {
        self.search.set_search_mode(true);
        self.entry.grab_focus();
    }

    fn find(self: &Rc<Self>) {
        let text = self.entry.text();
        let hits = if text.is_empty() {
            vec![]
        } else {
            engine::run(self.uid.get(), "text.find", json!({"text": text.as_str()}))
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
        };
        self.count
            .set_label(if text.is_empty() || !hits.is_empty() {
                ""
            } else {
                t!("No results")
            });
        let some = !hits.is_empty();
        self.found.replace((hits, 0));
        if some {
            self.step_result(0);
        }
    }

    fn step_result(self: &Rc<Self>, by: isize) {
        let (hit, at, total) = {
            let mut found = self.found.borrow_mut();
            let n = found.0.len();
            if n == 0 {
                return;
            }
            found.1 = (found.1 as isize + by).rem_euclid(n as isize) as usize;
            (found.0[found.1].clone(), found.1 + 1, n)
        };
        self.count.set_label(&format!("{at}/{total}"));
        let uid = self.uid.get();
        let _ = engine::run(uid, "slide.go", json!({"index": hit["slide"]}));
        if hit["shape"].is_null() {
            if let Some(window) = self.window.upgrade() {
                window.set_notes(true);
            }
        } else {
            let mut place = json!({"id": hit["shape"], "at": [hit["para"], hit["start"]]});
            if !hit["cell"].is_null() {
                place["cell"] = hit["cell"].clone();
            }
            let _ = engine::run(uid, "text.edit", place);
            let _ = engine::run(
                uid,
                "text.select",
                json!({"anchor": [hit["para"], hit["start"]], "caret": [hit["para"], hit["end"]]}),
            );
        }
        self.changed();
    }

    // --- Portapapeles, imágenes y menú contextual -----------------------------------------

    fn copy(self: &Rc<Self>, cut: bool) {
        self.copy_from(cut, false);
    }

    fn copy_from(self: &Rc<Self>, cut: bool, slides: bool) {
        let params = if slides {
            json!({"scope": "slides"})
        } else {
            json!({})
        };
        match engine::run(
            self.uid.get(),
            if cut { "edit.cut" } else { "edit.copy" },
            params,
        ) {
            Ok(copied) => {
                let mut parts = vec![];
                if let Some(html) = copied["html"].as_str().filter(|h| !h.is_empty()) {
                    parts.push(gdk::ContentProvider::for_bytes(
                        "text/html",
                        &glib::Bytes::from(html.as_bytes()),
                    ));
                }
                let text = copied["text"].as_str().unwrap_or_default();
                parts.push(gdk::ContentProvider::for_value(&text.to_value()));
                let _ = self
                    .canvas
                    .clipboard()
                    .set_content(Some(&gdk::ContentProvider::new_union(&parts)));
            }
            Err(error) => self.refuse(&error),
        }
        self.changed();
    }

    fn paste(self: &Rc<Self>) {
        let clipboard = self.canvas.clipboard();
        // Lo copiado en Petal lo guarda el motor entero, con objetos y formato.
        if clipboard.is_local() {
            self.command("edit.paste", json!({}));
            return;
        }
        let tab = self.clone();
        glib::spawn_future_local(async move {
            let formats = clipboard.formats();
            if formats.contains_type(glib::Type::STRING) {
                let Ok(Some(text)) = clipboard.read_text_future().await else {
                    return;
                };
                let mut params = json!({"text": text.as_str()});
                if formats.contain_mime_type("text/html")
                    && let Ok((stream, _)) = clipboard
                        .read_future(&["text/html"], glib::Priority::DEFAULT)
                        .await
                    && let Ok(bytes) = stream
                        .read_bytes_future(4 << 20, glib::Priority::DEFAULT)
                        .await
                {
                    params["html"] = String::from_utf8_lossy(&bytes).into();
                }
                tab.command("edit.paste", params);
            } else if let Ok(Some(texture)) = clipboard.read_texture_future().await {
                let data = glib::base64_encode(&texture.save_to_png_bytes());
                tab.command(
                    "insert.picture",
                    json!({"data": data.as_str(), "name": "image.png"}),
                );
            }
        });
    }

    fn choose_image(self: &Rc<Self>, command: &'static str) {
        let tab = self.clone();
        glib::spawn_future_local(async move {
            let dialog = gtk::FileDialog::builder()
                .title(t!("Choose an Image"))
                .filters(&files::images())
                .build();
            let window = tab.window.upgrade().map(|w| w.window.clone());
            if let Ok(file) = dialog.open_future(window.as_ref()).await
                && let Some(path) = file.path()
            {
                tab.command(command, json!({"path": path.to_string_lossy()}));
                tab.canvas.grab_focus();
            }
        });
    }

    fn alt_text(self: &Rc<Self>) {
        let old = engine::read(self.uid.get(), |d| {
            d.selection
                .shapes
                .first()
                .and_then(|id| d.shape(*id))
                .map(|s| s.descr.clone())
        })
        .flatten()
        .unwrap_or_default();
        let dialog = adw::AlertDialog::new(
            Some(t!("Alternative Text")),
            Some(t!("Describe the object for people who can’t see it.")),
        );
        let entry = gtk::Entry::new();
        entry.set_text(&old);
        entry.set_activates_default(true);
        dialog.set_extra_child(Some(&entry));
        dialog.add_responses(&[("cancel", t!("Cancel")), ("save", t!("Save"))]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("save"),
            glib::clone!(
                #[weak(rename_to = tab)]
                self,
                move |_, _| tab.command("shape.altText", json!({"text": entry.text().as_str()}))
            ),
        );
        dialog.present(Some(&self.root));
    }

    fn context_menu(self: &Rc<Self>, x: f64, y: f64) {
        let object = engine::read(self.uid.get(), |d| !d.selection.shapes.is_empty()) == Some(true);
        let menu = gio::Menu::new();
        let clip = gio::Menu::new();
        if object {
            clip.append(Some(t!("Cut")), Some("deck.cut"));
            clip.append(Some(t!("Copy")), Some("deck.copy"));
        }
        clip.append(Some(t!("Paste")), Some("deck.paste"));
        menu.append_section(None, &clip);
        if object {
            let own = gio::Menu::new();
            own.append(Some(t!("Duplicate")), Some("deck.duplicate"));
            own.append(Some(t!("Alternative Text…")), Some("deck.alt-text"));
            own.append(Some(t!("Delete")), Some("deck.delete"));
            menu.append_section(None, &own);
        }
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_parent(&self.canvas);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    }
}

/// Copiar, cortar y pegar solo valen con el foco en el lienzo o en las diapositivas; en las
/// notas y en la búsqueda, esas teclas son del campo de texto.
fn connect_clipboard_keys(tab: &std::rc::Weak<Tab>, widget: &gtk::Widget, slides: bool) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let tab = tab.clone();
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(tab) = tab.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let held = state
            & (gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::SHIFT_MASK
                | gdk::ModifierType::ALT_MASK);
        if held != gdk::ModifierType::CONTROL_MASK {
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::c => tab.copy_from(false, slides),
            gdk::Key::x => tab.copy_from(true, slides),
            gdk::Key::v => tab.paste(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    widget.add_controller(keys);
}

fn connect_drop(tab: &std::rc::Weak<Tab>, canvas: &Canvas) {
    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    let tab = tab.clone();
    drop.connect_drop(move |_, value, _, _| {
        let (Some(tab), Ok(list)) = (tab.upgrade(), value.get::<gdk::FileList>()) else {
            return false;
        };
        let paths: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
        let (decks, images): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(|p| files::is_presentation(p));
        for path in images {
            tab.command("insert.picture", json!({"path": path.to_string_lossy()}));
        }
        if let Some(window) = tab.window.upgrade() {
            window.open(decks);
        }
        true
    });
    canvas.add_controller(drop);
}

fn main_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let file = gio::Menu::new();
    file.append(Some(t!("New")), Some("win.new"));
    file.append(Some(t!("Open…")), Some("win.open"));
    menu.append_section(None, &file);
    let help = gio::Menu::new();
    help.append(Some(t!("Keyboard Shortcuts")), Some("win.shortcuts"));
    help.append(Some(t!("About Petal")), Some("win.about"));
    menu.append_section(None, &help);
    menu
}

fn document_menu() -> (gtk::MenuButton, gtk::Button) {
    let menu = gio::Menu::new();
    let view = gio::Menu::new();
    let zoom = gio::MenuItem::new(None, None);
    zoom.set_attribute_value("custom", Some(&"zoom".to_variant()));
    view.append_item(&zoom);
    menu.append_section(None, &view);
    let show = gio::Menu::new();
    show.append(Some(t!("Speaker Notes")), Some("win.notes"));
    show.append(
        Some(t!("Present from This Slide")),
        Some("win.present-here"),
    );
    menu.append_section(None, &show);
    let file = gio::Menu::new();
    file.append(Some(t!("Save")), Some("win.save"));
    file.append(Some(t!("Save As…")), Some("win.save-as"));
    file.append(Some(t!("Export as PDF…")), Some("win.export-pdf"));
    menu.append_section(None, &file);
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    controls.set_halign(gtk::Align::Center);
    let out = ui::icon_button("zoom-out-symbolic", t!("Zoom Out"));
    out.set_action_name(Some("win.zoom-out"));
    out.add_css_class("circular");
    let level = gtk::Button::with_label("100 %");
    level.add_css_class("flat");
    level.add_css_class("numeric");
    level.set_width_request(76);
    level.set_tooltip_text(Some(t!("Fit to Window")));
    level.set_action_name(Some("win.zoom-fit"));
    let more = ui::icon_button("zoom-in-symbolic", t!("Zoom In"));
    more.set_action_name(Some("win.zoom-in"));
    more.add_css_class("circular");
    controls.append(&out);
    controls.append(&level);
    controls.append(&more);
    popover.add_child(&controls, "zoom");
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(t!("Document Menu"))
        .popover(&popover)
        .build();
    (button, level)
}
