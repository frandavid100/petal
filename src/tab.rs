//! Una presentación abierta: panel de diapositivas, lienzo, notas y barra inferior.
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

use adw::prelude::*;
use deckcraft_engine::model::{PhType, Presentation, ShapeId};
use gtk::{gdk, gio, glib};
use posy_ui::{
    FileWatch, History, Search, Sidebar as Panel, View, Zoom,
    history::Room,
    losses::LossesButton,
    menu::fill_when_opened,
    search::{Act, Query},
};
use serde_json::{Value, json};

use crate::{
    bring,
    canvas::Canvas,
    clips, crop, diagram, engine, files, footers,
    history::{self, Repeat},
    layouts::{self, Layouts},
    links, looks, losses,
    passwords::Password,
    placeholder, recent,
    review::{self, Reviewer},
    search, sections,
    shows::Shows,
    sidebar::{self, Sidebar},
    start, structure, t, theme,
    toolbar::{self, Run, Toolbar},
    ui, updates,
    window::Window,
};

pub struct Tab {
    pub uid: Cell<u64>,
    pub root: adw::BreakpointBin,
    pub split: adw::OverlaySplitView,
    pub page: OnceCell<adw::TabPage>,
    pub canvas: Canvas,
    pub group: gio::SimpleActionGroup,
    /// El archivo del que viene, mientras no se haya guardado.
    pub original: RefCell<Option<PathBuf>>,
    /// La contraseña con la que se guardará.
    pub password: RefCell<Option<Password>>,
    /// La que tiene ahora el archivo.
    pub file_password: RefCell<Option<Password>>,
    /// Lo que se perdería al guardar encima de él. Nada mientras no se sepa.
    lost: RefCell<Option<Vec<String>>>,
    losses: LossesButton,
    /// Avisa si otro programa cambia el archivo.
    pub watch: FileWatch,
    /// Avisa si no se puede guardar la copia de recuperación.
    unkept: adw::Banner,
    pub panel: Rc<Panel>,
    pub reviewer: Reviewer,
    /// Aún enseña Inicio, porque no se ha escrito ni abierto nada.
    pub starting: Cell<bool>,
    window: RefCell<std::rc::Weak<Window>>,
    pub sidebar: Rc<Sidebar>,
    toolbar: Rc<Toolbar>,
    title: adw::WindowTitle,
    modified: gtk::Label,
    /// La ruta y su carpeta: preguntarla al portal en cada tecla sería lento.
    folder: RefCell<(Option<PathBuf>, String)>,
    pub bar: adw::TabBar,
    toasts: adw::ToastOverlay,
    toast: RefCell<Option<adw::Toast>>,
    gates: Vec<(gio::SimpleAction, &'static str)>,
    crop: gio::SimpleAction,
    image: gio::SimpleAction,
    alt: gio::SimpleAction,
    /// Poner un enlace en lo elegido, y en el objeto aunque se esté escribiendo en él.
    links: [gio::SimpleAction; 2],
    section: gio::SimpleAction,
    shows: Shows,
    pub notes: gtk::TextView,
    notes_area: gtk::Box,
    /// Los diseños ocupan el sitio de las diapositivas mientras se cambian; no se hacen hasta entonces.
    layouts: OnceCell<Rc<Layouts>>,
    layouts_shown: Cell<bool>,
    layout_actions: [gio::SimpleAction; 5],
    comment: gio::SimpleAction,
    bars: gtk::Box,
    add: adw::SplitButton,
    search: Search,
    /// Los resultados de la búsqueda, como los da el motor, y el documento en el que se buscó.
    found: RefCell<Vec<Value>>,
    searched: RefCell<Option<Arc<Presentation>>>,
    steps: Rc<History>,
    repeat: Repeat,
    repeating: gio::SimpleAction,
    find: gtk::ToggleButton,
    /// No existe hasta que se abre el menú del documento.
    zoom: Rc<OnceCell<Zoom>>,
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
            let crop = action("image-crop", |t| t.canvas.start_crop());
            let image = action("image-replace", |t| t.choose_image("picture.change"));
            let alt = action("alt-text", Tab::alt_text);
            let links = [
                action("link", |tab| links::open(tab, false)),
                action("link-object", |tab| links::open(tab, true)),
            ];
            let section = sections::install(weak, &group);
            let shows = Shows::new(weak, &group);
            let comment = action("comment", review::comment);
            action("layouts", |tab| {
                tab.leave_start();
                tab.panel.show(View::Pages);
                layouts::open(tab.uid.get());
                tab.changed();
            });
            let layout_actions = [
                action("layouts-close", |tab| {
                    layouts::close(tab.uid.get());
                    tab.changed();
                }),
                action("layout-new", |tab| {
                    tab.change_layout(|uid, _| layouts::add(uid))
                }),
                action("layout-duplicate", |tab| {
                    tab.change_layout(layouts::duplicate);
                }),
                action("layout-rename", layouts::rename_dialog),
                action("layout-delete", |tab| tab.change_layout(layouts::delete)),
            ];
            action("diagram-items", diagram::edit);
            let diagram = gio::SimpleAction::new("diagram-insert", Some(glib::VariantTy::STRING));
            diagram.connect_activate({
                let weak = weak.clone();
                move |_, id| {
                    let kind = id.and_then(|id| id.str()).and_then(diagram::Kind::from_id);
                    if let (Some(tab), Some(kind)) = (weak.upgrade(), kind) {
                        diagram::insert(&tab, kind);
                    }
                }
            });
            group.add_action(&diagram);
            action("cut", |t| t.copy(true));
            action("copy", |t| t.copy(false));
            action("slide-cut", |t| t.copy_from(true, true));
            action("slide-copy", |t| t.copy_from(false, true));
            action("paste", Tab::paste);
            let reveal = gio::SimpleAction::new("reveal", Some(glib::VariantTy::STRING));
            reveal.connect_activate({
                let weak = weak.clone();
                move |_, id| {
                    if let (Some(tab), Some(id)) = (weak.upgrade(), id.and_then(|v| v.str())) {
                        tab.reviewer.reveal(&tab, id);
                    }
                }
            });
            group.add_action(&reveal);
            group.add_action(&toolbar.header);
            group.add_action(&toolbar.banded);
            group.add_action(&toolbar.theme);
            group.add_action(&toolbar.slide_size);
            action("footers", footers::dialog);
            group.add_action(&toolbar.shared);
            toolbar.chart.install(weak, &group);
            toolbar.clip.install(weak, &group);
            // La misma acción, en gris cuando lo elegido no es un gráfico.
            group.add_action(&toolbar.chart.alt);
            group.add_action(&toolbar.animations.paragraphs);

            // Contenido: lienzo y notas.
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

            let search = Search::new(t!("Search the Presentation"), t!("Whole Words"), &[]);
            search.connect_find({
                let weak = weak.clone();
                move |query| {
                    if let Some(tab) = weak.upgrade() {
                        tab.find_text(&query);
                    }
                }
            });
            search.connect_act({
                let weak = weak.clone();
                move |act| {
                    if let Some(tab) = weak.upgrade() {
                        tab.search_act(act);
                    }
                }
            });

            // Cabecera del documento.
            let title = adw::WindowTitle::new("", "");
            let header = adw::HeaderBar::new();
            let modified = gtk::Label::new(Some("•"));
            modified.add_css_class("title");
            modified.add_css_class("unsaved-mark");
            modified.set_tooltip_text(Some(t!("Unsaved Changes")));
            modified.set_visible(false);
            let title_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            title_box.set_halign(gtk::Align::Center);
            title_box.add_css_class("document-title");
            title_box.append(&modified);
            title_box.append(&title);
            header.set_title_widget(Some(&title_box));
            let side = ui::icon_toggle("sidebar-show-symbolic", t!("Show or Hide Sidebar"));
            header.pack_start(&side);
            // Con el panel cerrado, la búsqueda y el menú principal pasan a esta cabecera.
            let compact_find = ui::icon_button("edit-find-symbolic", t!("Search"));
            compact_find.set_action_name(Some("win.find"));
            header.pack_start(&compact_find);
            let steps = History::new(
                "deck.undo",
                "deck.redo",
                {
                    let weak = weak.clone();
                    move |redo| {
                        let uid = weak.upgrade().map_or(0, |tab| tab.uid.get());
                        history::steps(uid, redo)
                    }
                },
                {
                    let weak = weak.clone();
                    move |redo, count| {
                        if let Some(tab) = weak.upgrade() {
                            tab.travel(redo, count);
                        }
                    }
                },
            );
            let repeating = action("repeat", |tab| tab.repeat(1));
            let names = weak.clone();
            let again = weak.clone();
            steps.set_repeat(
                "deck.repeat",
                move || names.upgrade().map_or(vec![], |tab| tab.repeat.names()),
                move |count| {
                    if let Some(tab) = again.upgrade() {
                        tab.repeat(count);
                    }
                },
            );
            header.pack_start(&steps.root);
            let compact_main = main_menu();
            header.pack_end(&compact_main);
            let (menu, zoom, show_menu) = document_menu(&steps.menu, weak);
            header.pack_end(&menu);
            // Ajustado a la ventana, el zoom cambia con ella: se pone al día al abrir el menú.
            menu.connect_active_notify({
                let weak = weak.clone();
                move |_| {
                    if let Some(tab) = weak.upgrade() {
                        tab.show_zoom();
                    }
                }
            });
            let ways = gio::Menu::new();
            ways.append_item(&present_here());
            ways.append_section(None, &shows.menu);
            let present = adw::SplitButton::builder()
                .icon_name("petal-present-symbolic")
                .tooltip_text(t!("Present"))
                .action_name("win.present")
                .menu_model(&ways)
                .dropdown_tooltip(t!("Presenting Options"))
                .build();
            posy_ui::access::name_split(&present, t!("Present"), t!("Presenting Options"));
            header.pack_end(&present);
            let losses = LossesButton::new("win.save-as");
            header.pack_end(&losses.root);

            let on_window = |f: fn(&Rc<Window>, Rc<Tab>)| {
                let weak = weak.clone();
                move || {
                    if let Some(tab) = weak.upgrade()
                        && let Some(window) = tab.window()
                    {
                        f(&window, tab);
                    }
                }
            };
            let dirty = weak.clone();
            let watch = FileWatch::new(
                move || dirty.upgrade().is_some_and(|tab| tab.is_dirty()),
                on_window(Window::reload),
                on_window(|window, tab| window.save_action(Some(tab), true)),
            );

            let unkept = adw::Banner::builder()
                .title(t!(
                    "The recovery copy can’t be written. Save your changes as soon as you can."
                ))
                .button_label(t!("Save"))
                .action_name("win.save")
                .build();

            let bars = ui::column(0);
            bars.append(&header);
            let bar = adw::TabBar::new();
            bar.set_view(Some(&window.tabs));
            bar.set_autohide(true);
            posy_ui::tabs::watch(&bar);
            bars.append(&bar);
            let toasts = adw::ToastOverlay::new();
            toasts.set_child(Some(&paned));
            let content = adw::ToolbarView::new();
            content.add_top_bar(&bars);
            content.add_top_bar(&watch.root);
            content.add_top_bar(&unkept);
            content.set_content(Some(&toasts));
            if let Some(bar) = toolbar.root() {
                content.add_bottom_bar(bar);
            }
            content.set_top_bar_style(adw::ToolbarStyle::Raised);
            content.set_bottom_bar_style(adw::ToolbarStyle::Raised);

            // Panel lateral.
            let panel = Rc::new(Panel::new(t!("Slides")));
            panel.header.set_show_end_title_buttons(false);
            let find = ui::icon_toggle("edit-find-symbolic", t!("Search"));
            panel.header.pack_start(&find);
            let side_main = main_menu();
            panel.header.pack_end(&side_main);
            panel.set_pages(&sidebar.list);
            panel.set_search(&search.root);
            panel.outline.set_kinds(&structure::kinds());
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
                .build();
            panel.set_add(&add);
            panel.set_starting(true);
            find.connect_toggled({
                let weak = weak.clone();
                move |find| {
                    if let Some(tab) = weak.upgrade() {
                        tab.panel.set_searching(find.is_active());
                    }
                }
            });
            find.connect_clicked({
                let weak = weak.clone();
                move |find| {
                    let Some(tab) = weak.upgrade() else { return };
                    if find.is_active() {
                        tab.search.entry.grab_focus();
                    } else {
                        tab.canvas.grab_focus();
                    }
                }
            });
            panel.connect_view({
                let (weak, find) = (weak.clone(), find.downgrade());
                move |view| {
                    if let Some(find) = find.upgrade() {
                        find.set_active(view == View::Search);
                    }
                    if let Some(tab) = weak.upgrade() {
                        tab.fill_view();
                    }
                }
            });
            panel.outline.connect_activated({
                let weak = weak.clone();
                move |id| {
                    if let (Some(tab), Some((slide, shape))) =
                        (weak.upgrade(), structure::place(id))
                    {
                        let slide = engine::read(tab.uid.get(), |d| {
                            d.doc.slides.iter().position(|s| s.id == slide)
                        });
                        tab.show(&json!({"slide": slide.flatten(), "shape": shape}));
                    }
                }
            });
            panel.start.connect_choice({
                let weak = weak.clone();
                move |choice| {
                    if let Some(tab) = weak.upgrade()
                        && let Some(window) = tab.window()
                    {
                        start::choose(window, tab, choice);
                    }
                }
            });

            let split = adw::OverlaySplitView::new();
            split.set_sidebar(Some(&panel.root));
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
            for button in [
                compact_find.upcast_ref::<gtk::Widget>(),
                compact_main.upcast_ref(),
            ] {
                split
                    .bind_property("show-sidebar", button, "visible")
                    .invert_boolean()
                    .sync_create()
                    .build();
            }
            // F10 abre el menú principal que esté a la vista.
            split
                .bind_property("show-sidebar", &side_main, "primary")
                .sync_create()
                .build();
            split
                .bind_property("show-sidebar", &compact_main, "primary")
                .invert_boolean()
                .sync_create()
                .build();
            // Vale el último que se cumple, así que cada tramo repite lo de los anteriores.
            for width in [760.0, 560.0, 480.0, 400.0] {
                let point = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
                    adw::BreakpointConditionLengthType::MaxWidth,
                    width,
                    adw::LengthUnit::Sp,
                ));
                point.add_setter(&split, "collapsed", Some(&true.to_value()));
                // Lo que ya no cabe pasa al menú: primero deshacer y rehacer, y luego presentar.
                if width <= 480.0 {
                    steps.set_room_at(&point, Room::Menu);
                } else if width <= 560.0 {
                    steps.set_room_at(&point, Room::Buttons);
                }
                if width <= 400.0 {
                    point.add_setter(&present, "visible", Some(&false.to_value()));
                    let (menu, options) = (show_menu.clone(), shows.menu.clone());
                    point.connect_apply(move |_| {
                        menu.append(Some(t!("Present")), Some("win.present"));
                        menu.append_item(&present_here());
                        menu.append_section(None, &options);
                    });
                    let menu = show_menu.clone();
                    point.connect_unapply(move |_| menu.remove_all());
                }
                root.add_breakpoint(point);
            }

            let on = |f: fn(&Rc<Tab>)| {
                let weak = weak.clone();
                move || {
                    if let Some(tab) = weak.upgrade() {
                        f(&tab);
                    }
                }
            };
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
                password: RefCell::default(),
                file_password: RefCell::default(),
                lost: RefCell::default(),
                losses,
                watch,
                unkept,
                panel,
                reviewer: Reviewer::new(weak.clone()),
                starting: Cell::new(true),
                window: RefCell::new(Rc::downgrade(window)),
                sidebar,
                toolbar,
                title,
                modified,
                folder: RefCell::default(),
                bar,
                toasts,
                toast: RefCell::default(),
                gates,
                crop,
                image,
                alt,
                links,
                section,
                shows,
                notes,
                notes_area,
                layouts: OnceCell::new(),
                layouts_shown: Cell::new(false),
                layout_actions,
                comment,
                bars,
                add,
                search,
                found: RefCell::default(),
                searched: RefCell::default(),
                steps,
                repeat: Repeat::default(),
                repeating,
                find,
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
        self.repeat.clear();
        self.unlock(None);
        self.watch.follow(None);
        engine::close(old);
        self.leave_start();
        self.reviewer.forget();
        self.update();
    }

    /// Cambia Inicio por las diapositivas.
    pub fn leave_start(&self) {
        if self.starting.replace(false) {
            self.panel.set_starting(false);
        }
    }

    /// Pone al día lo que enseña el panel. Las miniaturas van aparte: siempre hacen falta.
    fn fill_view(self: &Rc<Self>) {
        match self.panel.view() {
            View::Outline => {
                let uid = self.uid.get();
                let rows = engine::read(uid, |d| {
                    let slide = d.doc.slides.get(d.selection.slide)?;
                    Some((structure::items(&d.doc), structure::slide_id(slide.id)))
                });
                if let Some((items, here)) = rows.flatten() {
                    self.panel.outline.set(items);
                    self.panel.outline.select(Some(&here));
                }
            }
            View::Review => self.reviewer.sync(),
            View::Search => {
                let now = engine::read(self.uid.get(), |d| d.doc.clone());
                let same = match (&now, &*self.searched.borrow()) {
                    (Some(now), Some(old)) => Arc::ptr_eq(now, old),
                    _ => false,
                };
                if !same {
                    self.search.refresh();
                }
            }
            _ => {}
        }
    }

    pub fn is_untouched(&self) -> bool {
        self.starting.get()
            && self.original.borrow().is_none()
            && !self.is_dirty()
            && engine::read(self.uid.get(), |d| d.path.is_none()) == Some(true)
    }

    pub fn is_dirty(&self) -> bool {
        engine::read(self.uid.get(), |d| d.is_dirty()) == Some(true)
            || *self.password.borrow() != *self.file_password.borrow()
    }

    /// El archivo está guardado con esta contraseña, o sin ninguna.
    pub fn unlock(&self, password: Option<Password>) {
        self.password.replace(password.clone());
        self.file_password.replace(password);
    }

    /// La contraseña de las copias de recuperación. Al quitarla, el archivo sigue protegido hasta
    /// que se guarde, y sus copias también.
    pub fn recovery_password(&self) -> Option<Password> {
        let password = self.password.borrow().clone();
        password.or_else(|| self.file_password.borrow().clone())
    }

    /// El archivo que se acaba de abrir, y nada cuando ya se ha guardado. Mientras se trabaja se
    /// mira qué perdería, para avisar solo si pierde algo.
    pub fn set_original(self: &Rc<Self>, path: Option<PathBuf>) {
        self.lost.take();
        self.losses.hide();
        let checking = path.is_some();
        self.original.replace(path);
        self.update();
        if checking {
            let tab = self.clone();
            glib::spawn_future_local(async move {
                tab.lost().await;
            });
        }
    }

    /// Lo que se perdería al guardar encima del archivo abierto.
    pub async fn lost(&self) -> Vec<String> {
        let Some(path) = self.original.borrow().clone() else {
            return vec![];
        };
        let password = self.file_password.borrow().clone();
        let known = self.lost.borrow().clone();
        if let Some(lost) = known {
            return lost;
        }
        let lost = losses::lost(&path, password).await;
        // Mientras tanto se ha podido guardar, o abrir otro.
        if self.original.borrow().as_ref() == Some(&path) {
            self.lost.replace(Some(lost.clone()));
            if !lost.is_empty() {
                self.losses.show(losses::reason(), &lost);
            }
        }
        lost
    }

    /// El archivo de la presentación, sea el original o el que se guardó.
    pub fn path(&self) -> Option<PathBuf> {
        let original = self.original.borrow().clone();
        original.or_else(|| {
            engine::read(self.uid.get(), |d| d.path.clone())
                .flatten()
                .map(PathBuf::from)
        })
    }

    pub fn name(&self) -> String {
        match self.path() {
            Some(path) => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            None => t!("New Presentation").into(),
        }
    }

    /// El nombre sin extensión, para proponer otro archivo.
    pub fn stem(&self) -> String {
        match self.path() {
            Some(path) => path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            None => t!("New Presentation").into(),
        }
    }

    /// Por dónde pasa F6: en la diapositiva, Tab va de un objeto a otro y no sale de ella.
    pub fn zones(&self) -> Vec<gtk::Widget> {
        let mut zones = vec![
            self.canvas.clone().upcast::<gtk::Widget>(),
            self.notes_area.clone().upcast(),
            self.panel.root.clone().upcast(),
        ];
        zones.extend(self.toolbar.root().map(|bar| bar.clone().upcast()));
        zones.extend(self.title.ancestor(adw::HeaderBar::static_type()));
        zones
    }

    pub fn window(&self) -> Option<Rc<Window>> {
        self.window.borrow().upgrade()
    }

    /// La pestaña se ha soltado en otra ventana.
    pub fn move_to(&self, window: &Rc<Window>) {
        self.window.replace(Rc::downgrade(window));
        posy_ui::tabs::change_view(&self.bar, &window.tabs);
    }

    /// Dice si la última copia de recuperación se ha podido escribir.
    pub fn set_kept(&self, kept: bool) {
        let new = !kept && !self.unkept.is_revealed();
        self.unkept.set_revealed(!kept && self.is_dirty());
        if new && self.unkept.is_mapped() {
            let title = self.unkept.title();
            self.unkept
                .announce(&title, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    pub fn toast(&self, text: &str) {
        let toast = adw::Toast::builder()
            .title(text)
            .use_markup(false)
            .timeout(4)
            .build();
        self.show_toast(toast);
    }

    fn show_toast(&self, toast: adw::Toast) {
        if let Some(old) = self.toast.replace(Some(toast.clone())) {
            old.dismiss();
        }
        self.toasts.add_toast(toast.clone());
        // En una ventana estrecha, el aviso largo ocupa dos líneas en vez de cortarse.
        if let Some(label) =
            label_with(self.toasts.upcast_ref(), &toast.title().unwrap_or_default())
        {
            label.set_ellipsize(gtk::pango::EllipsizeMode::None);
            label.set_wrap(true);
        }
    }

    /// El motor contesta en inglés y con detalles suyos: van a la salida de errores.
    pub fn refuse(&self, error: &str) {
        // Pulsar Ctrl+Z de más no es un fallo.
        if ["nothing to undo", "nothing to redo"]
            .iter()
            .any(|e| error.ends_with(e))
        {
            return;
        }
        eprintln!("petal: {error}");
        self.toast(t!("That can’t be done here."));
    }

    pub fn command(self: &Rc<Self>, command: &str, params: Value) {
        if command.is_empty() {
            self.canvas.grab_focus();
        } else {
            let uid = self.uid.get();
            let kind = match command {
                "insert.table" => Some(PhType::Table),
                "insert.picture" => Some(PhType::Picture),
                _ => None,
            };
            let spot = kind.and_then(|kind| placeholder::find(uid, kind));
            let uncut = match command {
                "picture.reset" => crop::uncut_frames(uid),
                _ => vec![],
            };
            let order = || engine::run(uid, command, params.clone());
            let result = match command {
                // Estas ya dejan también las diapositivas como estaban.
                "edit.undo" | "edit.redo" => order(),
                _ => layouts::keep_places(uid, order),
            };
            if result.is_ok() && !uncut.is_empty() {
                crop::set_frames(uid, &uncut);
            }
            if let (Some(spot), Ok(new)) = (spot, &result) {
                let id = new["id"].as_u64().unwrap_or(0) as u32;
                placeholder::fill(uid, spot, ShapeId(id));
            }
            if let ("slide.new", Ok(new)) = (command, &result) {
                footers::follow(uid, new);
            }
            match result {
                Err(error) => self.refuse(&error),
                // Una tabla nueva queda lista para escribir en su primera celda.
                Ok(new) if command == "insert.table" => {
                    let _ = engine::run(
                        self.uid.get(),
                        "text.edit",
                        json!({"id": new["id"], "cell": [0, 0]}),
                    );
                }
                Ok(_) => self.repeat.record(self.uid.get(), command, params),
            }
        }
        self.changed();
    }

    /// El lienzo se pone al día en el acto; lo demás, una vez por vuelta del bucle.
    pub fn changed(self: &Rc<Self>) {
        self.canvas.refresh();
        // Deshacer y rehacer, ya: si se pulsan muy seguidos, la tecla llegaría antes que su permiso.
        for (action, command) in &self.gates[..2] {
            action.set_enabled(engine::enabled(self.uid.get(), command));
        }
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
        self.canvas.show_pins();
        self.canvas.update_reading();
        self.sync_layouts();
        self.sidebar.sync();
        self.toolbar.sync();
        for (action, command) in &self.gates {
            action.set_enabled(engine::enabled(uid, command));
        }
        // Sin nada que rehacer, el botón repite el último formato.
        let last = self.repeat.last();
        self.repeating
            .set_enabled(last.is_some_and(|command| engine::enabled(uid, command)));
        self.steps
            .show_repeat(last.is_some() && !engine::enabled(uid, "edit.redo"));
        self.image
            .set_enabled(engine::enabled(uid, "picture.change"));
        self.crop
            .set_enabled(engine::read(uid, |d| crop::chosen(d).is_some()) == Some(true));
        self.alt
            .set_enabled(engine::read(uid, |d| d.selection.shapes.len() == 1) == Some(true));
        for (action, object) in self.links.iter().zip([false, true]) {
            action.set_enabled(links::possible(uid, object));
        }
        self.section
            .set_enabled(sections::can_add(uid) && layouts::current(uid).is_none());
        self.shows.sync(uid);
        let (name, dirty) = (self.name(), self.is_dirty());
        if !dirty {
            self.unkept.set_revealed(false);
        }
        let path = self.path();
        if self.folder.borrow().0 != path {
            let label = path.as_deref().map(files::folder_label);
            self.folder.replace((path, label.unwrap_or_default()));
        }
        let folder = self.folder.borrow().1.clone();
        self.title.set_title(&name);
        self.title.set_subtitle(&folder);
        self.modified.set_visible(dirty);
        if let Some(page) = self.page.get() {
            page.set_title(&name);
            page.set_tooltip(&glib::markup_escape_text(&if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            }));
            let unsaved = gio::ThemedIcon::new(posy_ui::icons::UNSAVED);
            page.set_indicator_icon(dirty.then_some(&unsaved));
            page.set_indicator_tooltip(t!("Unsaved Changes"));
        }
        if let Some(window) = self.window() {
            window.retitle();
        }
        if self.starting.get() && !self.is_untouched() {
            self.leave_start();
        }
        self.fill_view();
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
        self.show_zoom();
    }

    fn change_layout(self: &Rc<Self>, f: impl FnOnce(u64, layouts::Place) -> Result<(), String>) {
        let uid = self.uid.get();
        if let Some(Err(error)) = layouts::current(uid).map(|place| f(uid, place)) {
            self.refuse(&error);
        }
        self.changed();
    }

    /// Cambia las diapositivas por los diseños en el panel, o al revés, según lo que se edite. Lo
    /// decide el documento: también al deshacer o al ir a una diapositiva desde la búsqueda.
    fn sync_layouts(self: &Rc<Self>) {
        let uid = self.uid.get();
        let place = layouts::current(uid);
        let open = place.is_some();
        if self.layouts_shown.replace(open) != open {
            if open {
                let layouts = self.layouts.get_or_init(|| {
                    let layouts = Layouts::new(self);
                    self.bars.append(&layouts.banner);
                    layouts
                });
                let new = gtk::Button::with_label(t!("New Layout"));
                new.set_action_name(Some("deck.layout-new"));
                self.panel.set_pages(&layouts.list);
                self.panel.set_pages_name(t!("Layouts"));
                self.panel.set_add(&new);
            } else {
                self.panel.set_pages(&self.sidebar.list);
                self.panel.set_pages_name(t!("Slides"));
                self.panel.set_add(&self.add);
            }
            let notes = self.window().is_some_and(|window| window.shows_notes());
            self.show_notes(notes);
        }
        if let Some(layouts) = self.layouts.get() {
            layouts.sync(uid);
        }
        self.comment.set_enabled(!open);
        let layout = place.filter(|p| p.layout.is_some());
        let deletable = layout.is_some_and(|place| {
            engine::read(uid, |d| layouts::can_delete(&d.doc, place)) == Some(true)
        });
        let [close, new, duplicate, rename, delete] = &self.layout_actions;
        close.set_enabled(open);
        new.set_enabled(open);
        duplicate.set_enabled(layout.is_some());
        rename.set_enabled(layout.is_some());
        delete.set_enabled(deletable);
    }

    pub fn show_zoom(self: &Rc<Self>) {
        if let Some(zoom) = self.zoom.get() {
            zoom.set(self.canvas.zoom() * 100.0);
        }
        // Las acciones son de la ventana: valen para la pestaña que está a la vista.
        if let Some(window) = self.window()
            && window.current().is_some_and(|tab| Rc::ptr_eq(&tab, self))
        {
            for (name, up) in [("zoom-in", true), ("zoom-out", false)] {
                window.enable(name, self.canvas.next_zoom(up).is_some());
            }
        }
    }

    // --- Zoom y notas ---------------------------------------------------------------------

    pub fn step_zoom(self: &Rc<Self>, up: bool) {
        self.canvas.step_zoom(up);
        self.changed();
    }
    /// El zoom en tanto por ciento, o 0 para ajustarlo a la ventana.
    pub fn set_zoom(self: &Rc<Self>, percent: i32) {
        self.canvas
            .set_zoom((percent > 0).then_some(f64::from(percent) / 100.0));
        self.changed();
    }

    pub fn show_notes(&self, on: bool) {
        // Un diseño no tiene notas.
        self.notes_area.set_visible(on && !self.layouts_shown.get());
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

    pub fn start_search(&self, replace: bool) {
        self.split.set_show_sidebar(true);
        self.panel.set_searching(true);
        self.search.start(replace);
    }

    fn find_text(&self, query: &Query) {
        let uid = self.uid.get();
        let Some(doc) = engine::read(uid, |d| d.doc.clone()) else {
            return;
        };
        let found = search::find(uid, query);
        let hits = found.iter().map(|found| search::hit(&doc, found)).collect();
        self.found.replace(found);
        self.searched.replace(Some(doc));
        self.search.set(hits);
    }

    fn search_act(self: &Rc<Self>, act: Act) {
        let place = |index: usize| self.found.borrow().get(index).cloned();
        let replace = |with: &str, at: Option<&Value>| {
            search::replace(self.uid.get(), &self.search.query(), with, at)
        };
        match act {
            Act::Go(index) => {
                if let Some(place) = place(index) {
                    self.go_to(&place);
                }
            }
            Act::Replace(index, with) => {
                if let Some(place) = place(index) {
                    self.replaced(replace(&with, Some(&place)));
                }
            }
            Act::ReplaceAll(with) => self.replaced(replace(&with, None)),
            Act::Close => {
                self.find.set_active(false);
                self.canvas.grab_focus();
            }
        }
    }

    /// Va a una diapositiva y elige uno de sus objetos: `{slide, shape?}`.
    pub fn show(self: &Rc<Self>, place: &Value) {
        self.uncover();
        self.show_beside(place);
    }

    /// Lo mismo, sin esconder el panel: ahí se lee y se contesta el comentario de ese sitio.
    pub fn show_beside(self: &Rc<Self>, place: &Value) {
        let uid = self.uid.get();
        let _ = engine::run(uid, "slide.go", json!({"index": place["slide"]}));
        if !place["shape"].is_null() {
            let _ = engine::run(uid, "edit.select", json!({"ids": [place["shape"]]}));
        }
        self.changed();
    }

    /// En una ventana estrecha el panel tapa la diapositiva.
    fn uncover(&self) {
        if self.split.is_collapsed() {
            self.split.set_show_sidebar(false);
        }
    }

    pub fn go_to(self: &Rc<Self>, hit: &Value) {
        let uid = self.uid.get();
        let _ = engine::run(uid, "slide.go", json!({"index": hit["slide"]}));
        if hit["shape"].is_null() {
            if let Some(window) = self.window() {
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
        self.uncover();
        self.changed();
    }

    fn replaced(self: &Rc<Self>, result: Result<u64, String>) {
        match result {
            Ok(1) => {}
            Ok(count) => {
                self.toast(&t!("{count} replaced").replace("{count}", &count.to_string()));
            }
            Err(error) => self.refuse(&error),
        }
        self.search.refresh();
        self.changed();
    }

    fn repeat(self: &Rc<Self>, count: usize) {
        if let Err(error) = self.repeat.run(self.uid.get(), count) {
            self.refuse(&error);
        }
        self.changed();
    }

    /// Deshace o rehace varios pasos de una vez.
    fn travel(self: &Rc<Self>, redo: bool, steps: usize) {
        let command = if redo { "edit.redo" } else { "edit.undo" };
        for _ in 0..steps {
            if let Err(error) = engine::run(self.uid.get(), command, json!({})) {
                self.refuse(&error);
                break;
            }
        }
        self.changed();
        self.canvas.grab_focus();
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
        let uid = self.uid.get();
        let chosen = bring::chosen(uid);
        match layouts::keep_places(uid, || {
            engine::run(uid, if cut { "edit.cut" } else { "edit.copy" }, params)
        }) {
            Ok(copied) => {
                bring::remember(uid, chosen);
                let mut parts = vec![];
                if let Some(html) = copied["html"].as_str().filter(|h| !h.is_empty()) {
                    parts.push(gdk::ContentProvider::for_bytes(
                        "text/html",
                        &glib::Bytes::from(html.as_bytes()),
                    ));
                }
                let text = copied["text"].as_str().unwrap_or_default();
                parts.push(gdk::ContentProvider::for_value(&text.to_value()));
                let content = gdk::ContentProvider::new_union(&parts);
                let _ = self.canvas.clipboard().set_content(Some(&content));
                COPIED.replace(Some(content.downgrade()));
            }
            Err(error) => self.refuse(&error),
        }
        self.changed();
    }

    fn paste(self: &Rc<Self>) {
        let clipboard = self.canvas.clipboard();
        // Lo copiado de una diapositiva lo guarda el motor entero, con objetos y formato. Lo
        // copiado en las notas o en la búsqueda también es de Petal, pero es solo texto.
        let copied = COPIED.with_borrow(|c| c.as_ref().and_then(|c| c.upgrade()));
        if copied.is_some() && clipboard.content() == copied {
            if bring::is_foreign(self.uid.get()) {
                self.paste_slides();
                return;
            }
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

    /// Pega diapositivas de otra presentación. Toman el aspecto de esta, como en PowerPoint, y un
    /// aviso deja conservar el suyo.
    fn paste_slides(self: &Rc<Self>) {
        let uid = self.uid.get();
        // Mientras se cambia un diseño, lo pegado no se vería.
        if layouts::current(uid).is_some() {
            layouts::close(uid);
        }
        let different = bring::looks_different(uid);
        if let Err(error) = bring::paste(uid, false) {
            self.refuse(&error);
        } else if different {
            let pasted = engine::read(uid, |d| d.doc.clone());
            let toast = adw::Toast::builder()
                .title(t!("Pasted with the look of this presentation"))
                .button_label(t!("Keep Original Look"))
                .timeout(8)
                .build();
            toast.connect_button_clicked(glib::clone!(
                #[weak(rename_to = tab)]
                self,
                move |_| {
                    // Si después se ha cambiado algo, deshacer quitaría otra cosa.
                    let now = engine::read(uid, |d| d.doc.clone());
                    if let (Some(a), Some(b)) = (&pasted, &now)
                        && Arc::ptr_eq(a, b)
                    {
                        let result = engine::run(uid, "edit.undo", json!({}))
                            .and_then(|_| bring::paste(uid, true));
                        if let Err(error) = result {
                            tab.refuse(&error);
                        }
                        tab.changed();
                    }
                }
            ));
            self.show_toast(toast);
        }
        self.changed();
    }

    fn choose_image(self: &Rc<Self>, command: &'static str) {
        let tab = self.clone();
        glib::spawn_future_local(async move {
            let dialog = gtk::FileDialog::builder()
                .title(t!("Choose an Image"))
                .filters(&files::images())
                .build();
            let window = tab.window().map(|w| w.window.clone());
            if let Ok(file) = dialog.open_future(window.as_ref()).await
                && let Some(path) = file.path()
            {
                tab.command(command, json!({"path": path.to_string_lossy()}));
                tab.canvas.grab_focus();
            }
        });
    }

    pub fn alt_text(self: &Rc<Self>) {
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
        dialog.set_focus(Some(&entry));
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
            if diagram::selected(self.uid.get()).is_some() {
                own.append(Some(t!("Edit Diagram Items…")), Some("deck.diagram-items"));
            }
            own.append(Some(t!("Duplicate")), Some("deck.duplicate"));
            own.append(Some(t!("Alternative Text…")), Some("deck.alt-text"));
            own.append(Some(t!("Link…")), Some("deck.link"));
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

thread_local! {
    /// Lo último que se copió de una diapositiva, en cualquier ventana.
    static COPIED: RefCell<Option<glib::WeakRef<gdk::ContentProvider>>> = const { RefCell::new(None) };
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
        let held = posy_ui::keys::state(key, state)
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
        // Las de OpenDocument no se pueden abrir, pero así se dice por qué.
        let (decks, images): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .partition(|p| files::is_presentation(p) || files::is_open_document(p));
        let (clips, images): (Vec<_>, Vec<_>) = images.into_iter().partition(|p| clips::is_clip(p));
        if !clips.is_empty() {
            let tab = tab.clone();
            glib::spawn_future_local(async move {
                for path in clips {
                    clips::add(&tab, path).await;
                }
            });
        }
        for path in images {
            tab.command("insert.picture", json!({"path": path.to_string_lossy()}));
        }
        if let Some(window) = tab.window() {
            window.open(decks);
        }
        true
    });
    canvas.add_controller(drop);
}

fn main_menu() -> gtk::MenuButton {
    let menu = gio::Menu::new();
    let theme = gio::MenuItem::new(None, None);
    theme.set_attribute_value("custom", Some(&"theme".to_variant()));
    menu.append_item(&theme);
    let file = gio::Menu::new();
    file.append(Some(t!("New")), Some("win.new"));
    file.append(Some(t!("New Window")), Some("win.new-window"));
    file.append(Some(t!("Open…")), Some("win.open"));
    file.append_submenu(Some(t!("Open Recent")), &recent::menu());
    menu.append_section(None, &file);
    if let Some(updates) = updates::section() {
        menu.append_section(None, &updates);
    }
    let help = gio::Menu::new();
    help.append(Some(t!("Keyboard Shortcuts")), Some("win.shortcuts"));
    help.append(Some(t!("About Petal")), Some("win.about"));
    menu.append_section(None, &help);
    let popover = gtk::PopoverMenu::from_model(gio::MenuModel::NONE);
    fill_when_opened(&popover, move |popover| {
        popover.set_menu_model(Some(&menu));
        popover.add_child(&theme::selector(), "theme");
    });
    gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text(t!("Main Menu"))
        .popover(&popover)
        .build()
}

fn present_here() -> gio::MenuItem {
    gio::MenuItem::new(
        Some(t!("Present from This Slide")),
        Some("win.present-here"),
    )
}

/// El menú del documento, su zoom y la sección de presentar, que cambia con el ancho.
/// `steps` es la sección de deshacer, que está vacía mientras los botones quepan en la cabecera.
fn document_menu(
    steps: &gio::Menu,
    tab: &std::rc::Weak<Tab>,
) -> (gtk::MenuButton, Rc<OnceCell<Zoom>>, gio::Menu) {
    let menu = gio::Menu::new();
    let first = gio::Menu::new();
    first.append_item(&Zoom::item());
    menu.append_section(None, &first);
    menu.append_section(None, steps);
    let file = gio::Menu::new();
    file.append(Some(t!("Save")), Some("win.save"));
    file.append(Some(t!("Save As…")), Some("win.save-as"));
    file.append(Some(t!("Export to PDF…")), Some("win.export-pdf"));
    file.append(Some(t!("Print…")), Some("win.print"));
    file.append(Some(t!("Protect with a Password…")), Some("win.protect"));
    menu.append_section(None, &file);
    let deck = gio::Menu::new();
    deck.append_submenu(Some(t!("Theme")), &toolbar::themes());
    deck.append_submenu(Some(t!("Colors and Fonts")), &looks::submenu());
    deck.append_submenu(Some(t!("Slide Size")), &toolbar::sizes());
    deck.append(Some(t!("Number, Date and Footer…")), Some("deck.footers"));
    deck.append(Some(t!("Edit Layouts")), Some("deck.layouts"));
    deck.append(Some(t!("Speaker Notes")), Some("win.notes"));
    menu.append_section(None, &deck);
    let show = gio::Menu::new();
    menu.append_section(None, &show);
    let popover = gtk::PopoverMenu::from_model(gio::MenuModel::NONE);
    let zoom = Rc::new(OnceCell::new());
    let (made, tab) = (zoom.clone(), tab.clone());
    fill_when_opened(&popover, move |popover| {
        popover.set_menu_model(Some(&menu));
        let zoom = made.get_or_init(|| {
            Zoom::new(
                "win.zoom-out",
                "win.zoom-in",
                &[(t!("Fit to Window"), "win.zoom(0)")],
                |percent| format!("win.zoom({percent})"),
            )
        });
        zoom.attach(popover);
        popover.add_child(&looks::menu(&tab), "looks");
    });
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(t!("Document Menu"))
        .popover(&popover)
        .build();
    (button, zoom, show)
}

/// El texto de un aviso recién puesto: la biblioteca no deja ajustarlo de otra forma.
fn label_with(root: &gtk::Widget, text: &str) -> Option<gtk::Label> {
    let mut child = root.last_child();
    while let Some(widget) = child {
        if widget.type_().name() == "AdwToastWidget" {
            return find_label(&widget, text);
        }
        child = widget.prev_sibling();
    }
    None
}

fn find_label(root: &gtk::Widget, text: &str) -> Option<gtk::Label> {
    if let Some(label) = root.downcast_ref::<gtk::Label>() {
        return (label.text() == text).then(|| label.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(label) = find_label(&widget, text) {
            return Some(label);
        }
        child = widget.next_sibling();
    }
    None
}
