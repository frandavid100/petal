//! La barra inferior. Cada elemento tiene un solo menú, con el que se cambia el que está
//! elegido y, abajo del todo, se añade otro. Lo que no se puede usar se ve en gris.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use deckcraft_engine::{
    ToolKind,
    geom::{PathEl, preset},
    model::ShapeKind,
};
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};

use crate::{
    engine, sidebar, t,
    ui::{self, Pages},
};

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
const THEMES: [&str; 8] = [
    "DeckCraft",
    "Harbor",
    "Ember",
    "Meadow",
    "Nocturne",
    "Paper",
    "Coral Reef",
    "Slate",
];
const WIDTHS: [f64; 5] = [0.5, 1.0, 2.25, 4.5, 6.0];
const SPACINGS: [f64; 4] = [1.0, 1.15, 1.5, 2.0];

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

/// Un botón de estado que refleja el documento: pulsarlo manda la orden, y el documento
/// decide si queda pulsado.
struct Toggle {
    button: gtk::ToggleButton,
    on: Box<dyn Fn(&State) -> bool>,
    command: &'static str,
}

struct State {
    format: Value,
    header: bool,
    banded: bool,
    transition: String,
    seconds: f64,
    anchor: String,
}

pub struct Toolbar {
    uid: Cell<u64>,
    pub root: gtk::Widget,
    run: Run,
    syncing: Rc<Cell<bool>>,
    toggles: RefCell<Vec<Toggle>>,
    /// Lo que solo se puede usar cuando la orden lo está.
    gates: RefCell<Vec<(gtk::Widget, &'static str)>>,
    font: gtk::DropDown,
    fonts: gtk::StringList,
    size: gtk::SpinButton,
    duration: gtk::SpinButton,
    transitions: RefCell<Vec<(String, gtk::Image)>>,
    spacings: RefCell<Vec<(f64, gtk::ToggleButton)>>,
    textbox: gtk::ToggleButton,
}

impl Toolbar {
    pub fn new(uid: u64, run: Run) -> Rc<Self> {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        bar.set_halign(gtk::Align::Center);
        bar.set_margin_start(6);
        bar.set_margin_end(6);
        bar.set_margin_top(6);
        bar.set_margin_bottom(6);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        scroll.set_propagate_natural_width(true);
        scroll.set_child(Some(&bar));
        let fonts = gtk::StringList::new(&[]);
        let font = gtk::DropDown::new(
            Some(fonts.clone()),
            Some(gtk::PropertyExpression::new(
                gtk::StringObject::static_type(),
                None::<&gtk::Expression>,
                "string",
            )),
        );
        font.set_enable_search(true);
        font.set_hexpand(true);
        let textbox = ui::icon_toggle("petal-textbox-symbolic", t!("Text Box"));
        let this = Rc::new(Self {
            uid: Cell::new(uid),
            root: scroll.upcast(),
            run,
            syncing: Rc::default(),
            toggles: RefCell::default(),
            gates: RefCell::default(),
            font,
            fonts,
            size: gtk::SpinButton::with_range(1.0, 400.0, 1.0),
            duration: gtk::SpinButton::with_range(0.1, 20.0, 0.1),
            transitions: RefCell::default(),
            spacings: RefCell::default(),
            textbox,
        });
        this.build(&bar);
        this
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

    fn palette(
        self: &Rc<Self>,
        popover: &gtk::Popover,
        pick: impl Fn(&Toolbar, &str) + 'static,
    ) -> gtk::Box {
        let weak = Rc::downgrade(self);
        let popover = popover.downgrade();
        ui::palette(
            self.uid.get(),
            Rc::new(move |color| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                if let Some(this) = weak.upgrade() {
                    pick(&this, color);
                }
            }),
        )
    }

    fn plain_row(
        self: &Rc<Self>,
        pages: &Pages,
        text: &str,
        f: impl Fn(&Toolbar) + 'static,
    ) -> gtk::Button {
        let row = ui::row(text, None, false);
        let popover = pages.popover.downgrade();
        row.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                f(&this);
            }
        ));
        row
    }

    fn build(self: &Rc<Self>, bar: &gtk::Box) {
        let line = || {
            let line = gtk::Separator::new(gtk::Orientation::Vertical);
            line.set_margin_start(4);
            line.set_margin_end(4);
            line.set_margin_top(6);
            line.set_margin_bottom(6);
            line
        };
        let slide = self.slide_menu();
        let button = gtk::MenuButton::builder()
            .label(t!("Slide"))
            .direction(gtk::ArrowType::Up)
            .always_show_arrow(true)
            .popover(&slide)
            .tooltip_text(t!("Slide Design"))
            .build();
        button.add_css_class("flat");
        bar.append(&button);
        bar.append(&line());
        self.return_focus(&slide);
        let flag = |name: &'static str| move |s: &State| s.format[name] == true;
        for (icon, label, command, key) in [
            (
                "format-text-bold-symbolic",
                t!("Bold"),
                "format.bold",
                "bold",
            ),
            (
                "format-text-italic-symbolic",
                t!("Italic"),
                "format.italic",
                "italic",
            ),
            (
                "format-text-underline-symbolic",
                t!("Underline"),
                "format.underline",
                "underline",
            ),
        ] {
            bar.append(&self.toggle(icon, label, command, json!({}), flag(key)));
        }
        let add = |icon: &str, label: &str, popover: &gtk::Popover, gate: Option<&'static str>| {
            let button = ui::menu_button(icon, label, popover);
            self.return_focus(popover);
            if let Some(command) = gate {
                self.gate(&button, command);
            }
            bar.append(&button);
        };
        add(
            "font-x-generic-symbolic",
            t!("Text"),
            &self.text_menu(),
            Some("format.bold"),
        );
        add(
            "format-justify-left-symbolic",
            t!("Alignment"),
            &self.align_menu(),
            Some("format.align"),
        );
        add(
            "view-list-bullet-symbolic",
            t!("Lists"),
            &self.list_menu(),
            Some("format.bullets"),
        );
        bar.append(&line());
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
        bar.append(&self.textbox);
        add(
            "image-x-generic-symbolic",
            t!("Image"),
            &self.image_menu(),
            None,
        );
        add(
            "petal-shapes-symbolic",
            t!("Shape"),
            &self.shape_menu(),
            None,
        );
        add(
            "petal-table-symbolic",
            t!("Table"),
            &self.table_menu(),
            None,
        );
        bar.append(&line());
        add(
            "petal-arrange-symbolic",
            t!("Arrange"),
            &self.arrange_menu(),
            Some("arrange.align"),
        );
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

    fn slide_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(290);
        let (_, layout) = pages.page(t!("Layout"), None);
        let (_, background) = pages.page(t!("Background"), None);
        let (_, theme) = pages.page(t!("Theme"), None);
        let (_, transition) = pages.page(t!("Transition"), None);

        pages.popover.connect_show(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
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

        let all = gtk::CheckButton::with_label(t!("On all slides"));
        let every = all.downgrade();
        background.append(&self.palette(&pages.popover, move |this, color| {
            let all = every.upgrade().is_some_and(|c| c.is_active());
            this.send("design.background", json!({"color": color, "all": all}));
        }));
        let every = all.downgrade();
        background.append(
            &self.plain_row(&pages, t!("Use Theme Background"), move |this| {
                let all = every.upgrade().is_some_and(|c| c.is_active());
                this.send("design.background", json!({"reset": true, "all": all}));
            }),
        );
        background.append(&all);

        for name in THEMES {
            let label = if name == "DeckCraft" {
                t!("Basic")
            } else {
                name
            };
            theme.append(&self.plain_row(&pages, label, move |this| {
                this.send("design.theme", json!({"name": name}))
            }));
        }

        for (id, label) in transitions() {
            let row = ui::row(label, None, false);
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
            transition.append(&row);
        }
        let time = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let label = gtk::Label::new(Some(t!("Seconds")));
        label.set_hexpand(true);
        label.set_xalign(0.0);
        label.set_margin_start(10);
        time.append(&label);
        self.duration.set_digits(1);
        time.append(&self.duration);
        self.duration.connect_value_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |spin| this.send(
                "transition.timing",
                json!({"duration": (spin.value() * 1000.0).round()})
            )
        ));
        transition.append(&time);
        transition.append(&self.plain_row(&pages, t!("Use on All Slides"), |this| {
            this.send("transition.applyAll", json!({}));
        }));
        pages.popover
    }

    fn text_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(290);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&self.font);
        top.append(&self.size);
        self.font
            .update_property(&[gtk::accessible::Property::Label(t!("Font"))]);
        self.size
            .update_property(&[gtk::accessible::Property::Label(t!("Size"))]);
        self.size.set_width_chars(3);
        self.font.connect_selected_item_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |font| {
                if let Some(name) = font.selected_item().and_downcast::<gtk::StringObject>() {
                    this.send("format.font", json!({"family": name.string().as_str()}));
                }
            }
        ));
        self.size.connect_value_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |size| this.send("format.size", json!({"size": size.value()}))
        ));
        pages.home.append(&top);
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
        pages.home.append(&flags);
        let (_, color) = pages.page(t!("Text Color"), None);
        color.append(&self.palette(&pages.popover, |this, c| {
            this.send("format.color", json!({"color": c}))
        }));
        let (_, mark) = pages.page(t!("Highlight"), None);
        mark.append(&self.palette(&pages.popover, |this, c| {
            this.send("format.highlight", json!({"color": c}))
        }));
        mark.append(&self.plain_row(&pages, t!("No Highlight"), |this| {
            this.send("format.highlight", json!({}))
        }));
        pages.separator();
        pages
            .home
            .append(&self.plain_row(&pages, t!("Clear Formatting"), |this| {
                this.send("format.clear", json!({}))
            }));

        // La lista de tipos de letra se lee la primera vez que hace falta.
        pages.popover.connect_show(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                if this.fonts.n_items() < 2 {
                    this.syncing.set(true);
                    let mut names: Vec<String> = this
                        .font
                        .pango_context()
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
        pages.popover
    }

    fn align_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(200);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        row.set_homogeneous(true);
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
        pages.home.append(&row);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        row.set_homogeneous(true);
        for (icon, label, value) in [
            ("petal-anchor-top-symbolic", t!("Top"), "top"),
            ("petal-anchor-middle-symbolic", t!("Middle"), "middle"),
            ("petal-anchor-bottom-symbolic", t!("Bottom"), "bottom"),
        ] {
            row.append(&self.toggle(
                icon,
                label,
                "format.anchor",
                json!({"anchor": value}),
                move |s| s.anchor == value,
            ));
        }
        pages.home.append(&row);
        pages.separator();
        let title = ui::heading(t!("Line Spacing"));
        title.set_margin_start(6);
        pages.home.append(&title);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        row.set_homogeneous(true);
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
        pages.home.append(&row);
        pages.popover
    }

    fn list_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(160);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        row.set_homogeneous(true);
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
        pages.home.append(&row);
        pages.popover
    }

    fn close_on_action(pages: &Pages, row: &gtk::Button) {
        row.connect_clicked(glib::clone!(
            #[weak(rename_to = popover)]
            pages.popover,
            move |_| popover.popdown()
        ));
    }

    fn command(pages: &Pages, to: &gtk::Box, text: &str, action: &str) {
        let row = ui::command_row(text, None, action);
        Self::close_on_action(pages, &row);
        to.append(&row);
    }

    fn image_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(230);
        Self::command(&pages, &pages.home, t!("Replace…"), "deck.image-replace");
        Self::command(
            &pages,
            &pages.home,
            t!("Alternative Text…"),
            "deck.alt-text",
        );
        Self::command(
            &pages,
            &pages.home,
            t!("Restore Original"),
            "deck.image-reset",
        );
        pages.separator();
        Self::command(&pages, &pages.home, t!("Add Image…"), "deck.image-add");
        pages.popover
    }

    fn shape_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(250);
        let (entry, fill) = pages.page(t!("Fill"), None);
        self.gate(&entry, "shape.fill");
        fill.append(&self.palette(&pages.popover, |this, c| {
            this.send("shape.fill", json!({"color": c}))
        }));
        fill.append(&self.plain_row(&pages, t!("No Fill"), |this| {
            this.send("shape.fill", json!({"none": true}))
        }));
        let (entry, outline) = pages.page(t!("Outline"), None);
        self.gate(&entry, "shape.line");
        outline.append(&self.palette(&pages.popover, |this, c| {
            this.send("shape.line", json!({"color": c}))
        }));
        let widths = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        widths.set_homogeneous(true);
        for width in WIDTHS {
            let area = gtk::DrawingArea::new();
            area.set_content_width(28);
            area.set_content_height(20);
            area.set_draw_func(move |area, cr, w, h| {
                let c = area.color();
                cr.set_source_rgba(
                    c.red().into(),
                    c.green().into(),
                    c.blue().into(),
                    c.alpha().into(),
                );
                cr.set_line_width(width);
                cr.move_to(2.0, f64::from(h) / 2.0);
                cr.line_to(f64::from(w) - 2.0, f64::from(h) / 2.0);
                let _ = cr.stroke();
            });
            let button = gtk::Button::new();
            button.set_child(Some(&area));
            button.add_css_class("flat");
            let label = format!("{} pt", width.to_string().replace('.', decimal()));
            button.set_tooltip_text(Some(&label));
            button.update_property(&[gtk::accessible::Property::Label(&label)]);
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.send("shape.line", json!({"width": width}))
            ));
            widths.append(&button);
        }
        outline.append(&widths);
        outline.append(&self.plain_row(&pages, t!("No Outline"), |this| {
            this.send("shape.line", json!({"none": true}))
        }));
        pages.separator();
        let title = ui::heading(t!("Add Shape"));
        title.set_margin_start(6);
        pages.home.append(&title);
        let grid = gtk::Grid::new();
        grid.set_halign(gtk::Align::Center);
        for (i, name) in SHAPES.into_iter().enumerate() {
            let button = gtk::Button::new();
            button.set_child(Some(&shape_icon(name)));
            button.add_css_class("flat");
            button.set_tooltip_text(Some(shape_label(name)));
            button.update_property(&[gtk::accessible::Property::Label(shape_label(name))]);
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[weak(rename_to = popover)]
                pages.popover,
                move |_| {
                    popover.popdown();
                    this.tool(ToolKind::Shape {
                        preset: name.into(),
                    });
                }
            ));
            grid.attach(&button, (i % 4) as i32, (i / 4) as i32, 1, 1);
        }
        pages.home.append(&grid);
        pages.popover
    }

    fn table_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(250);
        let (entry, rows) = pages.page(t!("Rows and Columns"), None);
        self.gate(&entry, "table.insertRowAbove");
        for (text, action) in [
            (t!("Insert Row Above"), "deck.row-above"),
            (t!("Insert Row Below"), "deck.row-below"),
            (t!("Insert Column Left"), "deck.column-left"),
            (t!("Insert Column Right"), "deck.column-right"),
            (t!("Delete Row"), "deck.row-delete"),
            (t!("Delete Column"), "deck.column-delete"),
        ] {
            Self::command(&pages, &rows, text, action);
        }
        let (entry, fill) = pages.page(t!("Cell Color"), None);
        self.gate(&entry, "table.cellFill");
        fill.append(&self.palette(&pages.popover, |this, c| {
            this.send("table.cellFill", json!({"color": c}))
        }));
        fill.append(&self.plain_row(&pages, t!("No Fill"), |this| {
            this.send("table.cellFill", json!({"none": true}))
        }));
        for (text, header) in [(t!("Header Row"), true), (t!("Alternating Rows"), false)] {
            let button = gtk::ToggleButton::new();
            let label = gtk::Label::new(Some(text));
            label.set_xalign(0.0);
            button.set_child(Some(&label));
            button.add_css_class("flat");
            button.add_css_class("menu-row");
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |b| {
                    let key = if header { "headerRow" } else { "bandedRows" };
                    this.send("table.options", json!({key: b.is_active()}));
                }
            ));
            let on = move |s: &State| if header { s.header } else { s.banded };
            self.toggles.borrow_mut().push(Toggle {
                button: button.clone(),
                on: Box::new(on),
                command: "table.options",
            });
            pages.home.append(&button);
        }
        Self::command(&pages, &pages.home, t!("Merge Cells"), "deck.cells-merge");
        Self::command(&pages, &pages.home, t!("Split Cell"), "deck.cells-split");
        pages.separator();
        let title = ui::heading(t!("Add Table"));
        title.set_margin_start(6);
        pages.home.append(&title);
        pages.home.append(&self.table_grid(&pages.popover));
        pages.popover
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

    fn arrange_menu(self: &Rc<Self>) -> gtk::Popover {
        let pages = Pages::new(230);
        for (text, action) in [
            (t!("Bring to Front"), "deck.front"),
            (t!("Bring Forward"), "deck.forward"),
            (t!("Send Backward"), "deck.backward"),
            (t!("Send to Back"), "deck.back"),
        ] {
            Self::command(&pages, &pages.home, text, action);
        }
        pages.separator();
        let (_, align) = pages.page(t!("Align"), None);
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
            Self::command(&pages, &align, text, action);
        }
        let (_, turn) = pages.page(t!("Rotate and Flip"), None);
        for (text, action) in [
            (t!("Rotate Left"), "deck.rotate-left"),
            (t!("Rotate Right"), "deck.rotate-right"),
            (t!("Flip Horizontally"), "deck.flip-horizontal"),
            (t!("Flip Vertically"), "deck.flip-vertical"),
        ] {
            Self::command(&pages, &turn, text, action);
        }
        pages.separator();
        Self::command(&pages, &pages.home, t!("Group"), "deck.group");
        Self::command(&pages, &pages.home, t!("Ungroup"), "deck.ungroup");
        pages.popover
    }

    pub fn set_document(&self, uid: u64) {
        self.uid.set(uid);
    }

    /// Pone cada control como está el documento, sin mandar nada.
    pub fn sync(&self) {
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
            State {
                format,
                header: table.is_some_and(|t| t.first_row),
                banded: table.is_some_and(|t| t.band_row),
                transition: transition.map_or("none".into(), |t| t.kind.clone()),
                seconds: transition.map_or(0.7, |t| f64::from(t.duration_ms) / 1000.0),
                anchor,
            }
        }) else {
            return;
        };
        self.syncing.set(true);
        for toggle in self.toggles.borrow().iter() {
            let enabled = engine::enabled(uid, toggle.command);
            toggle.button.set_sensitive(enabled);
            toggle.button.set_active(enabled && (toggle.on)(&state));
        }
        for (widget, command) in self.gates.borrow().iter() {
            widget.set_sensitive(engine::enabled(uid, command));
        }
        if let Some(family) = state.format["font"].as_str().filter(|f| !f.is_empty()) {
            let at = (0..self.fonts.n_items())
                .find(|i| self.fonts.string(*i).as_deref() == Some(family));
            let at = at.unwrap_or_else(|| {
                self.fonts.append(family);
                self.fonts.n_items() - 1
            });
            if self.font.selected() != at {
                self.font.set_selected(at);
            }
        }
        if let Some(size) = state.format["size"].as_f64() {
            self.size.set_digits(u32::from(size.fract() != 0.0));
            self.size.set_value(size);
        }
        self.duration.set_value(state.seconds.max(0.1));
        self.duration.set_sensitive(state.transition != "none");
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
    }
}

/// El motor da el interlineado como `{"percent": 0.9}` o parecido; aquí solo importa el número.
fn line_spacing(value: &Value) -> f64 {
    match value {
        Value::Object(map) => map.values().find_map(Value::as_f64).unwrap_or(0.0),
        other => other.as_f64().unwrap_or(0.0),
    }
}

fn decimal() -> &'static str {
    if t!("Back") == "Back" { "." } else { "," }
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
