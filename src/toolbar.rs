//! Las herramientas de la barra inferior. La barra y los menús son las piezas comunes de posy-ui;
//! aquí se dice qué llevan en Petal y se ponen al día con el documento.
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

use deckcraft_engine::{
    ToolKind,
    geom::{PathEl, preset},
    model::ShapeKind,
};
use gtk::{gio, glib, prelude::*};
use posy_ui::{
    ElementMenu, Group, LazyMenu, Page, Palette, Placement, Tool, Toolbar as Bar, icons,
};
use serde_json::{Value, json};

use crate::{
    animations::Animations,
    chart::{self, look::Kind},
    clips, colors, diagram, engine, layouts, preferences, sidebar, slide_size, t, ui,
};

mod looks;

pub type Run = Rc<dyn Fn(&str, Value)>;

const SHAPES: [&str; 16] = [
    "rect",
    "roundRect",
    "ellipse",
    "triangle",
    "diamond",
    "hexagon",
    "star5",
    "heart",
    "line",
    "straightConnector1",
    "rightArrow",
    "leftRightArrow",
    "chevron",
    "wedgeRoundRectCallout",
    "cloud",
    "can",
];
const WIDTHS: [f64; 5] = [0.5, 1.0, 2.25, 4.5, 6.0];
const SPACINGS: [f64; 4] = [1.0, 1.15, 1.5, 2.0];

/// Los temas del motor y el nombre que se les da en el menú.
fn theme_names() -> [(&'static str, &'static str); 8] {
    [
        ("DeckCraft", t!("Basic")),
        ("Harbor", t!("Harbor")),
        ("Ember", t!("Ember")),
        ("Meadow", t!("Meadow")),
        ("Nocturne", t!("Nocturne")),
        ("Paper", t!("Paper")),
        ("Coral Reef", t!("Coral Reef")),
        ("Slate", t!("Slate")),
    ]
}

fn transitions() -> [(&'static str, &'static str); 11] {
    [
        ("none", t!("None")),
        ("morph", t!("Morph")),
        ("fade", t!("Fade")),
        ("push", t!("Push")),
        ("wipe", t!("Wipe")),
        ("split", t!("Split")),
        ("reveal", t!("Reveal")),
        ("cover", t!("Cover")),
        ("uncover", t!("Uncover")),
        ("dissolve", t!("Dissolve")),
        ("clock", t!("Clock")),
    ]
}

fn shape_label(preset: &str) -> &'static str {
    match preset {
        "rect" => t!("Rectangle"),
        "roundRect" => t!("Rounded Rectangle"),
        "ellipse" => t!("Ellipse"),
        "triangle" => t!("Triangle"),
        "diamond" => t!("Diamond"),
        "hexagon" => t!("Hexagon"),
        "star5" => t!("Star"),
        "heart" => t!("Heart"),
        "line" => t!("Line"),
        "straightConnector1" => t!("Arrow Line"),
        "rightArrow" => t!("Arrow"),
        "leftRightArrow" => t!("Double Arrow"),
        "chevron" => t!("Chevron"),
        "wedgeRoundRectCallout" => t!("Speech Bubble"),
        "cloud" => t!("Cloud"),
        _ => t!("Cylinder"),
    }
}

/// El nombre de una forma, si es de las que se ofrecen.
pub fn known_shape(preset: &str) -> Option<&'static str> {
    SHAPES.contains(&preset).then(|| shape_label(preset))
}

/// Un botón de estado que refleja el documento: pulsarlo manda la orden, y el documento
/// decide si queda pulsado.
struct Toggle {
    button: gtk::ToggleButton,
    on: Box<dyn Fn(&State) -> bool>,
    command: &'static str,
}

struct State {
    format: Value,
    /// El elemento elegido, si tiene herramientas propias en la barra.
    subject: Option<&'static str>,
    header: bool,
    banded: bool,
    transition: String,
    seconds: f64,
    wait: f64,
    anchor: String,
}

pub struct Toolbar {
    uid: Cell<u64>,
    bar: OnceCell<Rc<Bar>>,
    run: Run,
    pub animations: Rc<Animations>,
    syncing: Rc<Cell<bool>>,
    toggles: RefCell<Vec<Toggle>>,
    /// Lo que solo se puede usar cuando la orden lo está.
    gates: RefCell<Vec<(gtk::Widget, &'static str)>>,
    /// Los interruptores del menú de tabla.
    pub header: gio::SimpleAction,
    pub banded: gio::SimpleAction,
    pub theme: gio::SimpleAction,
    pub slide_size: gio::SimpleAction,
    pub chart: chart::Actions,
    pub clip: clips::Actions,
    /// El tipo de letra y la duración de la transición están en menús: no existen hasta abrirlos.
    font: OnceCell<gtk::DropDown>,
    fonts: gtk::StringList,
    size: gtk::SpinButton,
    duration: OnceCell<gtk::SpinButton>,
    /// Los segundos tras los que pasa sola a la siguiente, o 0.
    wait: OnceCell<gtk::SpinButton>,
    transitions: RefCell<Vec<(String, gtk::Image)>>,
    spacings: RefCell<Vec<(f64, gtk::ToggleButton)>>,
    textbox: gtk::ToggleButton,
    /// El primer botón de la barra, con el menú de la diapositiva o, mientras se cambia un diseño,
    /// con el del diseño, que no se hace hasta entonces.
    slide: OnceCell<(gtk::MenuButton, gtk::Label, LazyMenu)>,
    layout: OnceCell<LazyMenu>,
    gaps: RefCell<Vec<(gtk::Button, &'static str)>>,
    /// Si el diseño lleva también lo que se repite en todas.
    pub shared: gio::SimpleAction,
    /// Cada paleta con la orden que da: así se sabe qué color marcar.
    palettes: RefCell<Vec<(Palette, &'static str)>>,
    /// Lo que solo se pone al día con su menú abierto.
    late: RefCell<Vec<Rc<looks::Late>>>,
}

impl Toolbar {
    pub fn new(uid: u64, run: Run) -> Rc<Self> {
        let switch = |name| gio::SimpleAction::new_stateful(name, None, &false.to_variant());
        let this = Rc::new(Self {
            uid: Cell::new(uid),
            bar: OnceCell::new(),
            animations: Animations::new(uid, run.clone()),
            run,
            syncing: Rc::default(),
            toggles: RefCell::default(),
            gates: RefCell::default(),
            header: switch("table-header"),
            banded: switch("table-banded"),
            theme: gio::SimpleAction::new_stateful(
                "theme",
                Some(glib::VariantTy::STRING),
                &"".to_variant(),
            ),
            slide_size: gio::SimpleAction::new_stateful(
                "slide-size",
                Some(glib::VariantTy::STRING),
                &"".to_variant(),
            ),
            chart: chart::Actions::new(),
            clip: clips::Actions::new(),
            font: OnceCell::new(),
            fonts: gtk::StringList::new(&[]),
            size: gtk::SpinButton::with_range(1.0, 400.0, 1.0),
            duration: OnceCell::new(),
            wait: OnceCell::new(),
            transitions: RefCell::default(),
            spacings: RefCell::default(),
            textbox: ui::icon_toggle("petal-textbox-symbolic", t!("Text Box")),
            slide: OnceCell::new(),
            layout: OnceCell::new(),
            gaps: RefCell::default(),
            shared: switch("layout-shared"),
            palettes: RefCell::default(),
            late: RefCell::default(),
        });
        for (action, key) in [(&this.header, "headerRow"), (&this.banded, "bandedRows")] {
            action.connect_activate(glib::clone!(
                #[weak]
                this,
                move |action, _| {
                    let on = action.state().and_then(|s| s.get()) == Some(true);
                    this.send("table.options", json!({key: !on}));
                }
            ));
        }
        this.shared.connect_activate(glib::clone!(
            #[weak]
            this,
            move |action, _| {
                let on = action.state().and_then(|s| s.get()) == Some(true);
                this.change(layouts::show_master(this.uid.get(), !on));
            }
        ));
        this.theme.connect_activate(glib::clone!(
            #[weak]
            this,
            move |_, name| {
                if let Some(name) = name.and_then(|n| n.str()) {
                    this.send("design.theme", json!({"name": name}));
                }
            }
        ));
        this.slide_size.connect_activate(glib::clone!(
            #[weak]
            this,
            move |_, id| {
                if let Some(id) = id.and_then(|id| id.str()) {
                    slide_size::set(this.uid.get(), id);
                    (this.run)("", Value::Null);
                }
            }
        ));
        let bar = Bar::new(this.groups(), None);
        // Al cerrar «Más opciones» también se sigue escribiendo donde se estaba.
        let run = this.run.clone();
        bar.connect_more_closed(move || {
            let run = run.clone();
            glib::idle_add_local_once(move || run("", Value::Null));
        });
        bar.set_customizable(&preferences::read("toolbar"), |now| {
            preferences::write("toolbar", now)
        });
        let _ = this.bar.set(bar);
        this
    }

    pub fn root(&self) -> Option<&gtk::Widget> {
        self.bar.get().map(|bar| &bar.root)
    }

    fn send(&self, command: &str, params: Value) {
        if !self.syncing.get() {
            (self.run)(command, params);
        }
    }

    fn toggle(
        self: &Rc<Self>,
        icon: &str,
        label: &str,
        command: &'static str,
        params: Value,
        on: impl Fn(&State) -> bool + 'static,
    ) -> gtk::ToggleButton {
        let button = ui::icon_toggle(icon, label);
        button.set_focus_on_click(false);
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.send(command, params.clone())
        ));
        self.toggles.borrow_mut().push(Toggle {
            button: button.clone(),
            on: Box::new(on),
            command,
        });
        button
    }

    fn gate(&self, widget: &impl IsA<gtk::Widget>, command: &'static str) {
        self.gates
            .borrow_mut()
            .push((widget.clone().upcast(), command));
    }

    /// La paleta común. `none` es la opción sin color, si la hay.
    fn palette(
        self: &Rc<Self>,
        page: &Page,
        command: &'static str,
        none: Option<&str>,
        pick: impl Fn(&Toolbar, Option<String>) + 'static,
    ) -> gtk::Box {
        let weak = Rc::downgrade(self);
        let palette = Palette::new(none, move |color| {
            if let Some(this) = weak.upgrade() {
                pick(&this, colors::name(color));
            }
        });
        page.widget(&palette.root);
        self.palettes.borrow_mut().push((palette.clone(), command));
        palette.root
    }

    fn colors(self: &Rc<Self>, page: &Page, command: &'static str, none: Option<&str>) {
        let palette = self.palette(page, command, none, move |this, color| {
            let params = match color {
                Some(color) => json!({"color": color}),
                // El resaltado se quita sin decir color; lo demás, diciendo que no lleva.
                None if command == "format.highlight" => json!({}),
                None => json!({"none": true}),
            };
            this.send(command, params);
        });
        self.gate(&palette, command);
    }

    fn order(
        self: &Rc<Self>,
        page: &Page,
        text: &str,
        f: impl Fn(&Toolbar) + 'static,
    ) -> gtk::Button {
        let weak = Rc::downgrade(self);
        page.callback(text, move || {
            if let Some(this) = weak.upgrade() {
                f(&this);
            }
        })
    }

    /// Un menú que se crea al abrirlo. Sus controles se apuntan entonces en las listas que lee `sync`.
    fn lazy(self: &Rc<Self>, title: &str, fill: fn(&Rc<Self>, &ElementMenu)) -> LazyMenu {
        let weak = Rc::downgrade(self);
        LazyMenu::new(title, move |menu| {
            if let Some(this) = weak.upgrade() {
                fill(&this, menu);
                this.sync();
            }
        })
    }

    /// El menú como herramienta de la barra. Con `gate`, entero en gris si la orden no se puede usar.
    fn menu(
        self: &Rc<Self>,
        id: &'static str,
        icon: &'static str,
        menu: &LazyMenu,
        gate: Option<&'static str>,
    ) -> Tool {
        self.return_focus(&menu.popover);
        let button = menu.button(icon);
        if let Some(command) = gate {
            self.gate(&button, command);
        }
        Tool::new(id, icon, menu.title(), &button)
    }

    fn action(id: &'static str, icon: &'static str, label: &str, action: &str) -> Tool {
        let button = ui::icon_button(icon, label);
        button.set_focus_on_click(false);
        button.set_action_name(Some(action));
        Tool::new(id, icon, label, &button)
    }

    fn groups(self: &Rc<Self>) -> Vec<Group> {
        // El primer botón lleva fondo y su nombre escrito.
        let slide = self.lazy(t!("Slide"), Self::fill_slide);
        self.return_focus(&slide.popover);
        let button = slide.button("");
        let name = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let label = gtk::Label::new(Some(slide.title()));
        name.append(&label);
        name.append(&gtk::Image::from_icon_name("pan-up-symbolic"));
        button.set_child(Some(&name));
        button.remove_css_class("flat");
        let mut text = vec![
            Tool::new(
                "slide",
                "x-office-presentation-symbolic",
                slide.title(),
                &button,
            )
            .placed(Placement::Always),
        ];
        let _ = self.slide.set((button, label, slide));
        for (key, icon, label, command) in [
            (
                "bold",
                "format-text-bold-symbolic",
                t!("Bold"),
                "format.bold",
            ),
            (
                "italic",
                "format-text-italic-symbolic",
                t!("Italic"),
                "format.italic",
            ),
            (
                "underline",
                "format-text-underline-symbolic",
                t!("Underline"),
                "format.underline",
            ),
        ] {
            let button = self.toggle(icon, label, command, json!({}), move |s| {
                s.format[key] == true
            });
            text.push(Tool::new(key, icon, label, &button).placed(Placement::Always));
        }
        self.size.set_width_chars(3);
        self.size.connect_value_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |size| this.send("format.size", json!({"size": size.value()}))
        ));
        self.size.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| (this.run)("", Value::Null)
        ));
        self.gate(&self.size, "format.size");
        text.push(Tool::new(
            "size",
            icons::FONT_SIZE,
            t!("Font Size"),
            &self.size,
        ));
        text.push(self.menu(
            "text",
            icons::TEXT,
            &self.lazy(t!("Text"), Self::fill_text),
            Some("format.bold"),
        ));

        let paragraph = vec![
            self.menu(
                "align",
                "format-justify-left-symbolic",
                &self.lazy(t!("Alignment"), Self::fill_align),
                Some("format.align"),
            ),
            self.menu(
                "lists",
                "view-list-bullet-symbolic",
                &self.lazy(t!("Lists"), Self::fill_list),
                Some("format.bullets"),
            ),
        ];

        self.textbox.set_focus_on_click(false);
        self.textbox.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                if !this.syncing.get() {
                    let tool = if button.is_active() {
                        ToolKind::TextBox
                    } else {
                        ToolKind::Select
                    };
                    this.tool(tool);
                }
            }
        ));
        let fill = self.lazy(t!("Fill"), |this, menu| {
            this.colors(menu.home(), "shape.fill", Some(t!("No Fill")));
        });
        let cell = self.lazy(t!("Cell Color"), |this, menu| {
            this.colors(menu.home(), "table.cellFill", Some(t!("No Fill")));
        });
        let elements = vec![
            Tool::new(
                "textbox",
                "petal-textbox-symbolic",
                t!("Text Box"),
                &self.textbox,
            ),
            self.menu(
                "image",
                icons::IMAGE,
                &self.lazy(t!("Image"), Self::fill_image),
                None,
            )
            .of("image"),
            Self::action(
                "image-delete",
                "user-trash-symbolic",
                t!("Delete Image"),
                "deck.delete",
            )
            .only_of("image"),
            self.menu(
                "shape",
                icons::SHAPE,
                &self.lazy(t!("Shape"), Self::fill_shape),
                None,
            )
            .of("shape"),
            self.menu("shape-fill", icons::FILL, &fill, None)
                .only_of("shape"),
            self.menu(
                "table",
                icons::TABLE,
                &self.lazy(t!("Table"), Self::fill_table),
                None,
            )
            .of("table"),
            self.menu("cell-color", icons::FILL, &cell, None)
                .only_of("table"),
            Self::action(
                "cells-merge",
                icons::MERGE,
                t!("Merge Cells"),
                "deck.cells-merge",
            )
            .only_of("table"),
            self.menu(
                "chart",
                icons::CHART,
                &self.lazy(t!("Chart"), Self::fill_chart),
                None,
            )
            .of("chart"),
            Self::action(
                "chart-data",
                "document-edit-symbolic",
                t!("Edit Chart Data"),
                "deck.chart-data",
            )
            .only_of("chart"),
            Self::action(
                "diagram-items",
                "document-edit-symbolic",
                t!("Edit Diagram Items"),
                "deck.diagram-items",
            )
            .only_of("diagram"),
            self.menu(
                "arrange",
                "petal-arrange-symbolic",
                &self.lazy(t!("Arrange"), Self::fill_arrange),
                Some("arrange.align"),
            ),
            self.menu(
                "animation",
                "petal-animation-symbolic",
                &self.animations.menu,
                None,
            ),
            self.menu(
                "clip",
                "video-x-generic-symbolic",
                &self.lazy(t!("Video and Sound"), Self::fill_clip),
                None,
            )
            .placed(Placement::More)
            .of("clip"),
            Self::action("comment", icons::COMMENT, t!("Comment…"), "deck.comment")
                .placed(Placement::More),
        ];
        vec![
            Group::new(t!("Text"), text),
            Group::new(t!("Paragraph"), paragraph),
            Group::new(t!("Elements"), elements),
        ]
    }

    fn tool(&self, tool: ToolKind) {
        engine::with(self.uid.get(), |s| s.set_tool(tool));
        (self.run)("", Value::Null);
    }

    /// Al cerrar un menú se sigue escribiendo donde se estaba. La orden vacía pone al día la
    /// pestaña y devuelve el foco al lienzo.
    fn return_focus(self: &Rc<Self>, popover: &gtk::Popover) {
        let run = self.run.clone();
        popover.connect_closed(move |_| {
            let run = run.clone();
            glib::idle_add_local_once(move || run("", Value::Null));
        });
    }

    /// Un cambio hecho sin una orden del motor.
    fn change(&self, result: Result<(), String>) {
        if let Err(error) = result {
            eprintln!("petal: {error}");
        }
        (self.run)("", Value::Null);
    }

    /// Lo que se le puede hacer a un diseño o al patrón, en el sitio del menú de la diapositiva.
    fn fill_layout(self: &Rc<Self>, menu: &ElementMenu) {
        let page = menu.submenu(t!("Background"));
        self.palette(
            &page,
            "design.background",
            Some(t!("Use the Background of All Slides")),
            |this, color| {
                let params = match color {
                    Some(color) => json!({"color": color}),
                    None => json!({"reset": true}),
                };
                this.send("design.background", params);
            },
        );
        menu.home()
            .switch(t!("Include What’s on All Slides"), "deck.layout-shared");
        menu.insert().heading(t!("Add a Gap"));
        for (kind, label) in layouts::gaps() {
            let button = self.order(menu.insert(), label, move |this| {
                this.change(layouts::add_gap(this.uid.get(), kind));
            });
            self.gaps.borrow_mut().push((button, kind));
        }
    }

    /// Cambia el menú de la diapositiva por el del diseño, o al revés.
    fn follow_layout(self: &Rc<Self>) {
        let Some((button, label, slide)) = self.slide.get() else {
            return;
        };
        let uid = self.uid.get();
        let open = layouts::is_open(uid);
        let menu = if open {
            self.layout.get_or_init(|| {
                let menu = self.lazy(t!("Layout"), Self::fill_layout);
                self.return_focus(&menu.popover);
                menu
            })
        } else {
            slide
        };
        if button.popover().as_ref() != Some(&menu.popover) {
            button.set_popover(Some(&menu.popover));
            button.set_tooltip_text(Some(menu.title()));
            button.update_property(&[gtk::accessible::Property::Label(menu.title())]);
            label.set_label(menu.title());
        }
        if open {
            for (button, kind) in self.gaps.borrow().iter() {
                let can = engine::read(uid, |d| layouts::can_add_gap(d, kind));
                button.set_sensitive(can == Some(true));
            }
        }
        let shared = engine::read(uid, layouts::shows_master).flatten();
        self.shared.set_enabled(shared.is_some());
        self.shared.set_state(&(shared != Some(false)).to_variant());
    }

    fn fill_slide(self: &Rc<Self>, menu: &ElementMenu) {
        let layout = ui::column(0);
        menu.submenu(t!("Layout")).widget(&layout);
        menu.connect_opening(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            layout,
            move || {
                while let Some(child) = layout.first_child() {
                    layout.remove(&child);
                }
                let weak = Rc::downgrade(&this);
                let pick = Rc::new(move |name: &str| {
                    if let Some(this) = weak.upgrade() {
                        this.send("slide.layout", json!({"layout": name}));
                    }
                });
                layout.append(&sidebar::layouts(this.uid.get(), pick));
            }
        ));

        let page = menu.submenu(t!("Background"));
        let all = gtk::CheckButton::with_label(t!("On all slides"));
        let every = all.downgrade();
        self.palette(
            &page,
            "design.background",
            Some(t!("Use Theme Background")),
            move |this, color| {
                let mut params = json!({"all": every.upgrade().is_some_and(|c| c.is_active())});
                match color {
                    Some(color) => params["color"] = color.into(),
                    None => params["reset"] = true.into(),
                }
                this.send("design.background", params);
            },
        );
        page.widget(&all);

        let page = menu.submenu(t!("Transition"));
        for (id, label) in transitions() {
            let row = ui::row(label);
            let check = gtk::Image::from_icon_name("object-select-symbolic");
            if let Some(content) = row.child().and_downcast::<gtk::Box>() {
                content.append(&check);
            }
            row.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.send("transition.set", json!({"kind": id}))
            ));
            self.transitions.borrow_mut().push((id.into(), check));
            page.widget(&row);
        }
        let seconds = |text: &str, spin: &gtk::SpinButton| {
            let time = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let label = gtk::Label::new(Some(text));
            label.set_hexpand(true);
            label.set_xalign(0.0);
            label.set_margin_start(10);
            time.append(&label);
            spin.set_width_chars(5);
            spin.update_property(&[gtk::accessible::Property::Label(text)]);
            time.append(spin);
            page.widget(&time);
        };
        let duration = self
            .duration
            .get_or_init(|| gtk::SpinButton::with_range(0.1, 20.0, 0.1));
        duration.set_digits(1);
        seconds(t!("Duration (s)"), duration);
        let wait = self
            .wait
            .get_or_init(|| gtk::SpinButton::with_range(0.0, 86_400.0, 1.0));
        seconds(t!("Next slide after (s)"), wait);
        // Sin tiempo se ve una raya, que no estorba al escribir un número a su lado.
        wait.set_numeric(false);
        wait.connect_input(|spin| {
            let text = spin.text().replace(',', ".").replace('—', "");
            Some(match text.trim() {
                "" => Ok(0.0),
                text => text.parse().map_err(|_| ()),
            })
        });
        wait.connect_output(|spin| {
            let on = spin.value() > 0.0;
            if !on {
                spin.set_text("—");
            }
            (!on).into()
        });
        wait.connect_value_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |spin| {
                let after = milliseconds(spin.value());
                let after = if after > 0 { json!(after) } else { Value::Null };
                let unused = engine::read(this.uid.get(), |d| !d.doc.show.use_timings);
                if unused == Some(true) && !after.is_null() {
                    // El archivo decía que no se hiciera caso de los tiempos.
                    this.send("show.setup", json!({"useTimings": true}));
                }
                this.send("transition.timing", json!({"after": after}));
            }
        ));
        duration.connect_value_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |spin| this.send(
                "transition.timing",
                json!({"duration": milliseconds(spin.value())})
            )
        ));
        self.order(&page, t!("Use on All Slides"), |this| {
            this.send("transition.applyAll", json!({}));
        });
    }

    fn fill_text(self: &Rc<Self>, menu: &ElementMenu) {
        let font = self.font.get_or_init(|| {
            gtk::DropDown::new(
                Some(self.fonts.clone()),
                Some(gtk::PropertyExpression::new(
                    gtk::StringObject::static_type(),
                    None::<&gtk::Expression>,
                    "string",
                )),
            )
        });
        font.set_enable_search(true);
        font.set_hexpand(true);
        font.update_property(&[gtk::accessible::Property::Label(t!("Font"))]);
        font.connect_selected_item_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |font| {
                if let Some(name) = font.selected_item().and_downcast::<gtk::StringObject>() {
                    this.send("format.font", json!({"family": name.string().as_str()}));
                }
            }
        ));
        menu.home().widget(font);
        let flags = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        flags.set_margin_top(4);
        flags.set_margin_bottom(4);
        for (icon, label, command, key) in [
            (
                "format-text-strikethrough-symbolic",
                t!("Strikethrough"),
                "format.strikethrough",
                "strike",
            ),
            (
                "petal-superscript-symbolic",
                t!("Superscript"),
                "format.superscript",
                "superscript",
            ),
            (
                "petal-subscript-symbolic",
                t!("Subscript"),
                "format.subscript",
                "subscript",
            ),
        ] {
            flags.append(&self.toggle(icon, label, command, json!({}), move |s| {
                s.format[key] == true
            }));
        }
        menu.home().widget(&flags);
        let page = menu.submenu(t!("Text Color"));
        self.colors(&page, "format.color", None);
        let page = menu.submenu(t!("Highlight"));
        self.colors(&page, "format.highlight", Some(t!("No Highlight")));
        menu.home().command(t!("Link…"), "deck.link");
        self.order(menu.home(), t!("Clear Formatting"), |this| {
            this.send("format.clear", json!({}))
        });

        // La lista de tipos de letra se lee la primera vez que hace falta.
        menu.connect_opening(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            font,
            move || {
                if this.fonts.n_items() < 2 {
                    this.syncing.set(true);
                    let context = font.pango_context();
                    crate::platform::add_fonts(&context);
                    let mut names: Vec<String> = context
                        .list_families()
                        .iter()
                        .map(|f| f.name().to_string())
                        .collect();
                    names.sort_by_key(|n| n.to_lowercase());
                    names.dedup();
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    this.fonts.splice(0, this.fonts.n_items(), &names);
                    this.syncing.set(false);
                    this.sync();
                }
            }
        ));
    }

    fn fill_align(self: &Rc<Self>, menu: &ElementMenu) {
        let row = even_row();
        for (icon, label, value, xml) in [
            ("format-justify-left-symbolic", t!("Left"), "left", "l"),
            (
                "format-justify-center-symbolic",
                t!("Center"),
                "center",
                "ctr",
            ),
            ("format-justify-right-symbolic", t!("Right"), "right", "r"),
            (
                "format-justify-fill-symbolic",
                t!("Justified"),
                "justify",
                "just",
            ),
        ] {
            row.append(&self.toggle(
                icon,
                label,
                "format.align",
                json!({"align": value}),
                move |s| s.format["align"].as_str().unwrap_or("l") == xml,
            ));
        }
        menu.home().widget(&row);
        let row = even_row();
        for (icon, label, value) in [
            (icons::ALIGN_TOP, t!("Top"), "top"),
            (icons::ALIGN_MIDDLE, t!("Middle"), "middle"),
            (icons::ALIGN_BOTTOM, t!("Bottom"), "bottom"),
        ] {
            row.append(&self.toggle(
                icon,
                label,
                "format.anchor",
                json!({"anchor": value}),
                move |s| s.anchor == value,
            ));
        }
        menu.home().widget(&row);
        menu.home().separator();
        menu.home().heading(t!("Line Spacing"));
        let row = even_row();
        for lines in SPACINGS {
            let text = lines.to_string().replace('.', decimal());
            let button = gtk::ToggleButton::with_label(&text);
            button.add_css_class("flat");
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.send("format.lineSpacing", json!({"lines": lines}))
            ));
            self.spacings.borrow_mut().push((lines, button.clone()));
            row.append(&button);
        }
        menu.home().widget(&row);
        self.paragraph_spacing(menu);
    }

    fn fill_list(self: &Rc<Self>, menu: &ElementMenu) {
        let row = even_row();
        for (icon, label, command, key) in [
            (
                "view-list-bullet-symbolic",
                t!("Bulleted List"),
                "format.bullets",
                "bullets",
            ),
            (
                "view-list-ordered-symbolic",
                t!("Numbered List"),
                "format.numbering",
                "numbering",
            ),
        ] {
            row.append(&self.toggle(icon, label, command, json!({}), move |s| {
                s.format[key] == true
            }));
        }
        for (icon, label, command) in [
            (
                "format-indent-less-symbolic",
                t!("Decrease Indent"),
                "format.outdent",
            ),
            (
                "format-indent-more-symbolic",
                t!("Increase Indent"),
                "format.indent",
            ),
        ] {
            let button = ui::icon_button(icon, label);
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.send(command, json!({}))
            ));
            self.gate(&button, command);
            row.append(&button);
        }
        menu.home().widget(&row);
    }

    fn fill_image(self: &Rc<Self>, menu: &ElementMenu) {
        let home = menu.home();
        home.command(t!("Crop"), "deck.image-crop");
        home.command(t!("Replace…"), "deck.image-replace");
        home.command(t!("Alternative Text…"), "deck.alt-text");
        self.shadow_page(menu);
        home.command(t!("Link…"), "deck.link-object");
        home.command(t!("Restore Original"), "deck.image-reset");
        menu.insert().command(t!("Insert Image…"), "deck.image-add");
    }

    fn fill_clip(self: &Rc<Self>, menu: &ElementMenu) {
        let home = menu.home();
        home.switch(t!("Play Automatically"), "deck.clip-auto");
        home.switch(t!("Repeat"), "deck.clip-repeat");
        home.switch(t!("Background Music"), "deck.clip-background");
        home.command(t!("Cover Image…"), "deck.clip-cover");
        home.command(t!("Alternative Text…"), "deck.clip-alt-text");
        menu.insert().command(t!("Insert Video…"), "deck.video-add");
        menu.insert().command(t!("Insert Sound…"), "deck.sound-add");
    }

    fn fill_shape(self: &Rc<Self>, menu: &ElementMenu) {
        let page = menu.submenu(t!("Fill"));
        self.colors(&page, "shape.fill", Some(t!("No Fill")));
        let page = menu.submenu(t!("Outline"));
        self.colors(&page, "shape.line", Some(t!("No Outline")));
        let widths = self.widths(|this, width| this.send("shape.line", json!({"width": width})));
        page.widget(&widths);
        self.gate(&widths, "shape.line");
        self.shadow_page(menu);
        menu.home().command(t!("Link…"), "deck.link-object");
        menu.insert().heading(t!("Insert Shape"));
        let grid = gtk::Grid::new();
        grid.set_halign(gtk::Align::Center);
        for (i, name) in SHAPES.into_iter().enumerate() {
            let button = gtk::Button::new();
            button.set_child(Some(&shape_icon(name)));
            button.add_css_class("flat");
            button.add_css_class("shape-cell");
            button.set_tooltip_text(Some(shape_label(name)));
            button.update_property(&[gtk::accessible::Property::Label(shape_label(name))]);
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[weak(rename_to = popover)]
                menu.popover,
                move |_| {
                    popover.popdown();
                    this.tool(ToolKind::Shape {
                        preset: name.into(),
                    });
                }
            ));
            grid.attach(&button, (i % 8) as i32, (i / 8) as i32, 1, 1);
        }
        menu.insert().widget(&grid);
        menu.insert().heading(t!("Insert Diagram"));
        let row = even_row();
        for kind in diagram::Kind::ALL {
            let button = gtk::Button::new();
            button.set_child(Some(&diagram_icon(kind, 28)));
            button.add_css_class("flat");
            button.add_css_class("shape-cell");
            let label = kind.label();
            button.set_tooltip_text(Some(label));
            button.update_property(&[gtk::accessible::Property::Label(label)]);
            button.set_action_target_value(Some(&kind.id().to_variant()));
            button.set_action_name(Some("deck.diagram-insert"));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = popover)]
                menu.popover,
                move |_| popover.popdown()
            ));
            row.append(&button);
        }
        menu.insert().widget(&row);
    }

    fn fill_table(self: &Rc<Self>, menu: &ElementMenu) {
        let rows = menu.submenu(t!("Rows and Columns"));
        for (text, action) in [
            (t!("Insert Row Above"), "deck.row-above"),
            (t!("Insert Row Below"), "deck.row-below"),
            (t!("Insert Column Left"), "deck.column-left"),
            (t!("Insert Column Right"), "deck.column-right"),
            (t!("Delete Row"), "deck.row-delete"),
            (t!("Delete Column"), "deck.column-delete"),
        ] {
            rows.command(text, action);
        }
        let page = menu.submenu(t!("Cell Color"));
        self.colors(&page, "table.cellFill", Some(t!("No Fill")));
        self.borders_page(menu);
        self.styles_page(menu);
        let home = menu.home();
        home.switch(t!("Header Row"), "deck.table-header");
        home.switch(t!("Alternating Rows"), "deck.table-banded");
        home.command(t!("Merge Cells"), "deck.cells-merge");
        home.command(t!("Split Cell"), "deck.cells-split");
        menu.insert().heading(t!("Insert Table"));
        menu.insert().widget(&self.table_grid(&menu.popover));
    }

    fn fill_chart(self: &Rc<Self>, menu: &ElementMenu) {
        menu.home().command(t!("Edit Data…"), "deck.chart-data");
        let page = menu.submenu(t!("Type"));
        for kind in Kind::ALL {
            let row = page.command_with(
                chart::label(kind),
                "deck.chart-kind",
                Some(&kind.id().to_variant()),
            );
            if let Some(content) = row.child().and_downcast::<gtk::Box>() {
                content.prepend(&chart_icon(kind, 18));
                let check = gtk::Image::from_icon_name("object-select-symbolic");
                content.append(&check);
                self.chart.kind.connect_state_notify(glib::clone!(
                    #[weak]
                    check,
                    move |action| check.set_visible(kind_is(action, kind))
                ));
                check.set_visible(kind_is(&self.chart.kind, kind));
            }
        }
        let page = menu.submenu(t!("Elements"));
        page.command(t!("Title…"), "deck.chart-title");
        page.switch(t!("Legend"), "deck.chart-legend");
        page.switch(t!("Data Labels"), "deck.chart-labels");
        page.switch(t!("Grid Lines"), "deck.chart-grid");
        menu.home()
            .command(t!("Alternative Text…"), "deck.chart-alt-text");
        menu.insert().heading(t!("Insert Chart"));
        let row = even_row();
        for kind in Kind::ALL {
            let button = gtk::Button::new();
            button.set_child(Some(&chart_icon(kind, 22)));
            button.add_css_class("flat");
            button.add_css_class("shape-cell");
            let label = chart::label(kind);
            button.set_tooltip_text(Some(label));
            button.update_property(&[gtk::accessible::Property::Label(label)]);
            button.set_action_target_value(Some(&kind.id().to_variant()));
            button.set_action_name(Some("deck.chart-insert"));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = popover)]
                menu.popover,
                move |_| popover.popdown()
            ));
            row.append(&button);
        }
        menu.insert().widget(&row);
    }

    /// Cuadrícula para elegir el tamaño de la tabla nueva.
    fn table_grid(self: &Rc<Self>, popover: &gtk::Popover) -> gtk::Box {
        const COLS: i32 = 7;
        const ROWS: i32 = 5;
        let body = ui::column(4);
        let label = gtk::Label::new(Some("3 × 3"));
        label.add_css_class("caption");
        let grid = gtk::Grid::new();
        grid.set_halign(gtk::Align::Center);
        let cells: Rc<Vec<gtk::Button>> =
            Rc::new((0..ROWS * COLS).map(|_| gtk::Button::new()).collect());
        let mark = {
            let (cells, label) = (cells.clone(), label.clone());
            Rc::new(move |cols: i32, rows: i32| {
                for (i, cell) in cells.iter().enumerate() {
                    let i = i as i32;
                    if i % COLS < cols && i / COLS < rows {
                        cell.add_css_class("marked");
                    } else {
                        cell.remove_css_class("marked");
                    }
                }
                label.set_label(&format!("{cols} × {rows}"));
            })
        };
        for (i, cell) in cells.iter().enumerate() {
            let (col, row) = (i as i32 % COLS, i as i32 / COLS);
            cell.add_css_class("table-cell");
            let name = format!("{} × {}", col + 1, row + 1);
            cell.update_property(&[gtk::accessible::Property::Label(&name)]);
            let motion = gtk::EventControllerMotion::new();
            let (hover, focus) = (mark.clone(), mark.clone());
            motion.connect_enter(move |_, _, _| hover(col + 1, row + 1));
            cell.add_controller(motion);
            cell.connect_has_focus_notify(move |c| {
                if c.has_focus() {
                    focus(col + 1, row + 1);
                }
            });
            cell.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[weak]
                popover,
                move |_| {
                    popover.popdown();
                    this.send("insert.table", json!({"rows": row + 1, "cols": col + 1}));
                }
            ));
            grid.attach(cell, col, row, 1, 1);
        }
        mark(3, 3);
        body.append(&grid);
        body.append(&label);
        body
    }

    fn fill_arrange(self: &Rc<Self>, menu: &ElementMenu) {
        let home = menu.home();
        for (text, action) in [
            (t!("Bring to Front"), "deck.front"),
            (t!("Bring Forward"), "deck.forward"),
            (t!("Send Backward"), "deck.backward"),
            (t!("Send to Back"), "deck.back"),
        ] {
            home.command(text, action);
        }
        home.separator();
        let page = menu.submenu(t!("Align"));
        for (text, action) in [
            (t!("Left"), "deck.align-left"),
            (t!("Center"), "deck.align-center"),
            (t!("Right"), "deck.align-right"),
            (t!("Top"), "deck.align-top"),
            (t!("Middle"), "deck.align-middle"),
            (t!("Bottom"), "deck.align-bottom"),
            (t!("Distribute Horizontally"), "deck.spread-horizontal"),
            (t!("Distribute Vertically"), "deck.spread-vertical"),
        ] {
            page.command(text, action);
        }
        let page = menu.submenu(t!("Rotate and Flip"));
        for (text, action) in [
            (t!("Rotate Left"), "deck.rotate-left"),
            (t!("Rotate Right"), "deck.rotate-right"),
            (t!("Flip Horizontally"), "deck.flip-horizontal"),
            (t!("Flip Vertically"), "deck.flip-vertical"),
        ] {
            page.command(text, action);
        }
        home.separator();
        home.command(t!("Group"), "deck.group");
        home.command(t!("Ungroup"), "deck.ungroup");
    }

    pub fn set_document(&self, uid: u64) {
        self.uid.set(uid);
        self.animations.set_document(uid);
    }

    /// Pone cada control como está el documento, sin mandar nada.
    pub fn sync(self: &Rc<Self>) {
        let uid = self.uid.get();
        let format = engine::run(uid, "format.state", json!({})).unwrap_or(Value::Null);
        let Some(state) = engine::read(uid, |d| {
            let shape = d.selection.shapes.first().and_then(|id| d.shape(*id));
            let table = match shape.map(|s| &s.kind) {
                Some(ShapeKind::Table(t)) => Some(t),
                _ => None,
            };
            let transition = d
                .doc
                .slides
                .get(d.selection.slide)
                .and_then(|s| s.transition.as_ref());
            let anchor = shape
                .and_then(|s| s.text.as_ref())
                .and_then(|t| serde_json::to_value(&t.body).ok())
                .and_then(|p| p["anchor"].as_str().map(str::to_lowercase))
                .unwrap_or_default();
            let subject = match shape.map(|s| (&s.kind, s.text_box || s.ph.is_some())) {
                Some((ShapeKind::Table(_), _)) => Some("table"),
                Some((ShapeKind::Picture { .. }, _)) => Some("image"),
                Some((ShapeKind::Chart(_), _)) => Some("chart"),
                Some((ShapeKind::Media(_), _)) => Some("clip"),
                // Con una forma de dentro elegida, las herramientas son las de la forma.
                _ if diagram::selected_in(d) == d.selection.shapes.first().copied()
                    && shape.is_some() =>
                {
                    Some("diagram")
                }
                Some((ShapeKind::Shape, false)) => Some("shape"),
                _ => None,
            };
            State {
                format,
                subject,
                header: table.is_some_and(|t| t.first_row),
                banded: table.is_some_and(|t| t.band_row),
                transition: transition.map_or("none".into(), |t| t.kind.clone()),
                seconds: transition.map_or(0.7, |t| f64::from(t.duration_ms) / 1000.0),
                wait: transition
                    .and_then(|t| t.advance_after_ms)
                    .map_or(0.0, |ms| f64::from(ms) / 1000.0),
                anchor,
            }
        }) else {
            return;
        };
        // El motor deja dar formato al texto de una imagen, de un gráfico o de un vídeo, que no se ve.
        let enabled = |command: &str| {
            engine::enabled(uid, command)
                && (!matches!(state.subject, Some("image" | "chart" | "clip"))
                    || !command.starts_with("format."))
        };
        self.follow_layout();
        let theme = engine::read(uid, colors::theme).flatten();
        for (palette, command) in self.palettes.borrow().iter() {
            if let Some(theme) = &theme {
                palette.set_theme(theme);
            }
            palette.set_current(engine::read(uid, |d| colors::current(d, command)).flatten());
        }
        self.syncing.set(true);
        for toggle in self.toggles.borrow().iter() {
            let enabled = enabled(toggle.command);
            toggle.button.set_sensitive(enabled);
            toggle.button.set_active(enabled && (toggle.on)(&state));
        }
        for (widget, command) in self.gates.borrow().iter() {
            widget.set_sensitive(enabled(command));
        }
        for (action, on) in [(&self.header, state.header), (&self.banded, state.banded)] {
            action.set_enabled(engine::enabled(uid, "table.options"));
            action.set_state(&on.to_variant());
        }
        let name = engine::read(uid, colors::theme_name).flatten();
        self.theme.set_state(&name.unwrap_or_default().to_variant());
        let size = engine::read(uid, |d| slide_size::current(&d.doc)).flatten();
        self.slide_size
            .set_state(&size.unwrap_or_default().to_variant());
        self.chart.sync(uid);
        self.clip.sync(uid);
        if let Some(bar) = self.bar.get() {
            bar.follow(state.subject);
        }
        if let Some(font) = self.font.get()
            && let Some(family) = state.format["font"].as_str().filter(|f| !f.is_empty())
        {
            let at = (0..self.fonts.n_items())
                .find(|i| self.fonts.string(*i).as_deref() == Some(family));
            let at = at.unwrap_or_else(|| {
                self.fonts.append(family);
                self.fonts.n_items() - 1
            });
            if font.selected() != at {
                font.set_selected(at);
            }
        }
        if let Some(size) = state.format["size"].as_f64() {
            self.size.set_digits(u32::from(size.fract() != 0.0));
            self.size.set_value(size);
        }
        if let Some(duration) = self.duration.get() {
            duration.set_value(state.seconds.max(0.1));
            duration.set_sensitive(state.transition != "none");
        }
        if let Some(wait) = self.wait.get()
            && (wait.value() - state.wait).abs() > 1e-6
        {
            wait.set_digits(u32::from(state.wait.fract() != 0.0));
            wait.set_value(state.wait);
        }
        for (id, check) in self.transitions.borrow().iter() {
            check.set_visible(*id == state.transition);
        }
        let spacing = line_spacing(&state.format["lineSpacing"]);
        for (lines, button) in self.spacings.borrow().iter() {
            button.set_active((lines - spacing).abs() < 0.01);
        }
        self.textbox
            .set_active(engine::session(|s| s.tool.kind == ToolKind::TextBox));
        self.syncing.set(false);
        self.sync_late();
        self.animations.sync();
    }
}

/// El motor solo entiende duraciones enteras y no hace caso de las demás.
fn milliseconds(seconds: f64) -> u32 {
    (seconds * 1000.0).round() as u32
}

/// Los temas, para el menú del documento: cambian la presentación entera.
pub fn themes() -> gio::Menu {
    let menu = gio::Menu::new();
    for (name, label) in theme_names() {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some("deck.theme"), Some(&name.to_variant()));
        menu.append_item(&item);
    }
    menu
}

/// Los tamaños de diapositiva, también para el menú del documento.
pub fn sizes() -> gio::Menu {
    let menu = gio::Menu::new();
    for (id, label) in slide_size::names() {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some("deck.slide-size"), Some(&id.to_variant()));
        menu.append_item(&item);
    }
    menu
}

/// El motor da el interlineado como `{"percent": 0.9}` o parecido; aquí solo importa el número.
fn line_spacing(value: &Value) -> f64 {
    match value {
        Value::Object(map) => map.values().find_map(Value::as_f64).unwrap_or(0.0),
        other => other.as_f64().unwrap_or(0.0),
    }
}

fn even_row() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.set_homogeneous(true);
    row
}

fn decimal() -> &'static str {
    if t!("Back") == "Back" { "." } else { "," }
}

fn kind_is(action: &gio::SimpleAction, kind: Kind) -> bool {
    action.state().and_then(|s| s.get::<String>()).as_deref() == Some(kind.id())
}

/// Un dibujo del color del texto, hecho en un cuadro de 16 × 16. `draw` recibe también cómo
/// aclararlo.
fn icon(
    size: i32,
    draw: impl Fn(&gtk::cairo::Context, &dyn Fn(f64)) + 'static,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_valign(gtk::Align::Center);
    area.set_halign(gtk::Align::Center);
    area.set_draw_func(move |area, cr, w, h| {
        let c = area.color();
        let ink = |alpha: f64| {
            cr.set_source_rgba(
                c.red().into(),
                c.green().into(),
                c.blue().into(),
                f64::from(c.alpha()) * alpha,
            );
        };
        let scale = f64::from(size) / 16.0;
        cr.translate(
            (f64::from(w) - f64::from(size)) / 2.0,
            (f64::from(h) - f64::from(size)) / 2.0,
        );
        cr.scale(scale, scale);
        cr.set_line_width(1.6);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        ink(1.0);
        draw(cr, &ink);
    });
    area
}

/// El dibujo de un tipo de gráfico.
fn chart_icon(kind: Kind, size: i32) -> gtk::DrawingArea {
    icon(size, move |cr, ink| {
        let line = [(2.0, 11.0), (6.0, 6.0), (10.0, 9.0), (14.0, 3.0)];
        let tau = std::f64::consts::TAU;
        match kind {
            Kind::Column => {
                cr.rectangle(2.0, 7.0, 3.0, 7.0);
                cr.rectangle(6.5, 2.0, 3.0, 12.0);
                cr.rectangle(11.0, 5.0, 3.0, 9.0);
                let _ = cr.fill();
            }
            Kind::Bar => {
                cr.rectangle(2.0, 2.0, 7.0, 3.0);
                cr.rectangle(2.0, 6.5, 12.0, 3.0);
                cr.rectangle(2.0, 11.0, 9.0, 3.0);
                let _ = cr.fill();
            }
            Kind::Line => {
                line.iter().for_each(|(x, y)| cr.line_to(*x, *y));
                let _ = cr.stroke();
            }
            Kind::Area => {
                cr.move_to(2.0, 14.0);
                line.iter().for_each(|(x, y)| cr.line_to(*x, *y));
                cr.line_to(14.0, 14.0);
                cr.close_path();
                let _ = cr.fill();
            }
            Kind::Pie => {
                cr.move_to(7.5, 8.5);
                cr.arc(7.5, 8.5, 6.0, 0.0, tau * 0.75);
                cr.close_path();
                let _ = cr.fill();
                cr.move_to(9.0, 7.0);
                cr.arc(9.0, 7.0, 5.5, -tau / 4.0, 0.0);
                cr.close_path();
                ink(0.55);
                let _ = cr.fill();
            }
            Kind::Doughnut => {
                cr.set_line_cap(gtk::cairo::LineCap::Butt);
                cr.set_line_width(3.4);
                cr.arc(8.0, 8.0, 4.7, 0.1, tau * 0.72);
                let _ = cr.stroke();
                cr.arc(8.0, 8.0, 4.7, tau * 0.75, tau);
                ink(0.55);
                let _ = cr.stroke();
            }
            Kind::Scatter => {
                for (x, y) in [
                    (3.5, 11.5),
                    (6.0, 6.0),
                    (9.5, 9.5),
                    (12.5, 4.0),
                    (13.0, 12.0),
                ] {
                    cr.arc(x, y, 1.5, 0.0, tau);
                    let _ = cr.fill();
                }
            }
        }
    })
}

/// El dibujo de un tipo de diagrama, con el trazo de las formas.
fn diagram_icon(kind: diagram::Kind, size: i32) -> gtk::DrawingArea {
    use diagram::Kind::{Cycle, Hierarchy, List, Process};
    icon(size, move |cr, _| {
        cr.set_line_width(24.0 / f64::from(size));
        let line = |points: &[(f64, f64)]| {
            points.iter().for_each(|(x, y)| cr.line_to(*x, *y));
            let _ = cr.stroke();
        };
        let boxes: &[[f64; 4]] = match kind {
            List => &[
                [1.5, 2.0, 13.0, 3.0],
                [1.5, 6.5, 13.0, 3.0],
                [1.5, 11.0, 13.0, 3.0],
            ],
            Process => &[[1.0, 4.5, 4.5, 7.0], [10.5, 4.5, 4.5, 7.0]],
            Cycle => &[
                [5.75, 1.25, 4.5, 3.5],
                [10.5, 10.5, 4.5, 3.5],
                [1.0, 10.5, 4.5, 3.5],
            ],
            Hierarchy => &[
                [5.5, 2.0, 5.0, 4.0],
                [1.0, 10.5, 5.0, 3.5],
                [10.0, 10.5, 5.0, 3.5],
            ],
        };
        for [x, y, w, h] in boxes {
            cr.rectangle(*x, *y, *w, *h);
            let _ = cr.stroke();
        }
        match kind {
            List => {}
            Process => {
                line(&[(6.9, 8.0), (9.1, 8.0)]);
                line(&[(8.1, 7.0), (9.1, 8.0), (8.1, 9.0)]);
            }
            Cycle => {
                let tau = std::f64::consts::TAU;
                for third in 0..3 {
                    let from = tau * (f64::from(third) / 3.0 - 0.25);
                    cr.arc(8.0, 8.8, 5.6, from + 0.62, from + tau / 3.0 - 0.62);
                    let _ = cr.stroke();
                }
            }
            Hierarchy => {
                line(&[(8.0, 6.0), (8.0, 8.25)]);
                line(&[(3.5, 10.5), (3.5, 8.25), (12.5, 8.25), (12.5, 10.5)]);
            }
        }
    })
}

/// El dibujo de una forma, con el mismo trazado que usará el motor.
fn shape_icon(name: &'static str) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(28);
    area.set_content_height(28);
    area.set_draw_func(move |area, cr, w, h| {
        let (w, h) = (f64::from(w) - 6.0, f64::from(h) - 8.0);
        // Proporciones con las que cada una se reconoce mejor.
        let flat = if matches!(name, "leftRightArrow" | "rightArrow") {
            h * 0.7
        } else {
            h
        };
        let Some(shape) = preset::build(name, w, flat, &[]) else {
            return;
        };
        let c = area.color();
        cr.set_source_rgba(
            c.red().into(),
            c.green().into(),
            c.blue().into(),
            c.alpha().into(),
        );
        cr.set_line_width(1.5);
        cr.translate(3.0, 4.0 + (h - flat) / 2.0);
        for part in &shape.paths {
            let mut last = (0.0, 0.0);
            for el in part.path.elements() {
                match *el {
                    PathEl::MoveTo(p) => {
                        cr.move_to(p.x, p.y);
                        last = (p.x, p.y);
                    }
                    PathEl::LineTo(p) => {
                        cr.line_to(p.x, p.y);
                        last = (p.x, p.y);
                    }
                    PathEl::QuadTo(a, p) => {
                        let up = |from: f64, to: f64| from + (to - from) * 2.0 / 3.0;
                        cr.curve_to(
                            up(last.0, a.x),
                            up(last.1, a.y),
                            up(p.x, a.x),
                            up(p.y, a.y),
                            p.x,
                            p.y,
                        );
                        last = (p.x, p.y);
                    }
                    PathEl::CurveTo(a, b, p) => {
                        cr.curve_to(a.x, a.y, b.x, b.y, p.x, p.y);
                        last = (p.x, p.y);
                    }
                    PathEl::ClosePath => cr.close_path(),
                }
            }
            let _ = cr.stroke();
        }
        // La punta de la línea con flecha es formato de línea, no parte del trazado.
        if name == "straightConnector1" {
            cr.move_to(w - 7.0, h);
            cr.line_to(w, h);
            cr.line_to(w, h - 7.0);
            let _ = cr.stroke();
        }
    });
    area
}

/// Las órdenes del motor que se usan desde menús, con el nombre de su acción.
pub fn actions(
    run: Run,
) -> (
    gio::SimpleActionGroup,
    Vec<(gio::SimpleAction, &'static str)>,
) {
    let group = gio::SimpleActionGroup::new();
    let mut gates = vec![];
    for (name, command, params) in [
        ("undo", "edit.undo", json!({})),
        ("redo", "edit.redo", json!({})),
        ("duplicate", "edit.duplicate", json!({})),
        ("delete", "edit.delete", json!({})),
        ("slide-new", "slide.new", json!({})),
        ("slide-duplicate", "slide.duplicate", json!({})),
        ("slide-hide", "slide.hide", json!({})),
        ("slide-delete", "slide.delete", json!({})),
        ("image-reset", "picture.reset", json!({})),
        ("row-above", "table.insertRowAbove", json!({})),
        ("row-below", "table.insertRowBelow", json!({})),
        ("column-left", "table.insertColumnLeft", json!({})),
        ("column-right", "table.insertColumnRight", json!({})),
        ("row-delete", "table.deleteRow", json!({})),
        ("column-delete", "table.deleteColumn", json!({})),
        ("cells-merge", "table.merge", json!({})),
        ("cells-split", "table.split", json!({})),
        ("front", "arrange.bringToFront", json!({})),
        ("forward", "arrange.bringForward", json!({})),
        ("backward", "arrange.sendBackward", json!({})),
        ("back", "arrange.sendToBack", json!({})),
        ("group", "arrange.group", json!({})),
        ("ungroup", "arrange.ungroup", json!({})),
        ("align-left", "arrange.align", json!({"edge": "left"})),
        ("align-center", "arrange.align", json!({"edge": "center"})),
        ("align-right", "arrange.align", json!({"edge": "right"})),
        ("align-top", "arrange.align", json!({"edge": "top"})),
        ("align-middle", "arrange.align", json!({"edge": "middle"})),
        ("align-bottom", "arrange.align", json!({"edge": "bottom"})),
        (
            "spread-horizontal",
            "arrange.distribute",
            json!({"dir": "horizontal"}),
        ),
        (
            "spread-vertical",
            "arrange.distribute",
            json!({"dir": "vertical"}),
        ),
        ("rotate-left", "arrange.rotateLeft", json!({})),
        ("rotate-right", "arrange.rotateRight", json!({})),
        ("flip-horizontal", "arrange.flipHorizontal", json!({})),
        ("flip-vertical", "arrange.flipVertical", json!({})),
    ] {
        let action = gio::SimpleAction::new(name, None);
        let run = run.clone();
        action.connect_activate(move |_, _| run(command, params.clone()));
        group.add_action(&action);
        gates.push((action, command));
    }
    (group, gates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transition_takes_the_chosen_duration() {
        let mut session = deckcraft_engine::Session::with_new();
        for (command, params) in [
            ("transition.set", json!({"kind": "fade"})),
            ("transition.timing", json!({"duration": milliseconds(2.3)})),
        ] {
            session.execute(command, &params).unwrap();
        }
        let doc = session.active().unwrap();
        let transition = doc.doc.slides[0].transition.as_ref().unwrap();
        assert_eq!(transition.duration_ms, 2300);
    }
}
