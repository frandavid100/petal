//! El menú de animaciones: la lista de la diapositiva, los ajustes de la elegida y, abajo, añadir
//! otra. Ofrece las más usadas; las demás se ven en la lista y se conservan, pero no se retocan.
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
};

use deckcraft_anim::{Sequence, Timeline};
use deckcraft_engine::model::{
    AnimClass, AnimStart, Animation, Shape, ShapeId, ShapeKind, Slide, anim,
};
use gtk::{gio, glib, prelude::*};
use posy_ui::{ElementMenu, LazyMenu};
use serde_json::{Value, json};

use crate::{
    clips, engine, t,
    toolbar::{self, Run},
    ui,
};

/// Más filas se desplazan.
const LIST_HEIGHT: i32 = 200;

/// Hacia dónde se mueve el efecto. El motor guarda el lado, que cambia de sentido en cada uno.
const UP: usize = 0;
const DOWN: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;

/// Los efectos que se ofrecen de cada clase.
fn effects(class: AnimClass) -> Vec<(&'static str, &'static str)> {
    match class {
        AnimClass::Entrance => vec![
            ("appear", t!("Appear")),
            ("fade", t!("Fade")),
            ("fly", t!("Fly In")),
            ("float", t!("Float In")),
            ("wipe", t!("Wipe")),
            ("zoom", t!("Zoom")),
        ],
        AnimClass::Emphasis => vec![
            ("pulse", t!("Pulse")),
            ("spin", t!("Spin")),
            ("growShrink", t!("Grow")),
        ],
        AnimClass::Exit => vec![
            ("disappear", t!("Disappear")),
            ("fadeOut", t!("Fade")),
            ("flyOut", t!("Fly Out")),
            ("floatOut", t!("Float Out")),
            ("wipeOut", t!("Wipe")),
            ("zoomOut", t!("Zoom")),
        ],
        AnimClass::Path | AnimClass::Media => vec![],
    }
}

/// La opción del motor que mueve el efecto hacia arriba, abajo, la izquierda y la derecha.
fn directions(effect: &str) -> [Option<&'static str>; 4] {
    match effect {
        "fly" | "wipe" | "wipeOut" => [Some("b"), Some("t"), Some("r"), Some("l")],
        "flyOut" => [Some("t"), Some("b"), Some("l"), Some("r")],
        "float" | "floatOut" => [Some("u"), Some("d"), None, None],
        _ => [None; 4],
    }
}

/// ¿Es de los que se ofrecen, tal como los escribe PowerPoint?
fn known(a: &Animation) -> bool {
    anim::animation_known(a) && effects(a.class).iter().any(|(id, _)| *id == a.effect)
}

fn class_name(class: AnimClass) -> &'static str {
    match class {
        AnimClass::Entrance => t!("Entrance"),
        AnimClass::Emphasis => t!("Emphasis"),
        AnimClass::Exit => t!("Exit"),
        AnimClass::Path => t!("Motion Path"),
        AnimClass::Media => t!("Playback"),
    }
}

fn effect_name(a: &Animation) -> &'static str {
    match a.class {
        AnimClass::Media => match a.effect.as_str() {
            "pause" => t!("Pause"),
            "stop" => t!("Stop"),
            _ => t!("Play"),
        },
        _ if known(a) => effects(a.class)
            .into_iter()
            .find(|(id, _)| *id == a.effect)
            .map_or("", |(_, name)| name),
        _ => t!("Other Effect"),
    }
}

fn caption(a: &Animation) -> String {
    if a.class == AnimClass::Path {
        return class_name(a.class).into();
    }
    format!("{} · {}", class_name(a.class), effect_name(a))
}

/// Cómo se llama un objeto en la lista: por su texto, o por lo que es.
fn object_name(slide: &Slide, id: ShapeId, paragraph: Option<u32>) -> String {
    let Some(shape) = slide.shape(id) else {
        return t!("Object").into();
    };
    let text = shape.text.as_ref().and_then(|text| {
        let mut lines = text
            .paragraphs
            .iter()
            .skip(paragraph.unwrap_or(0) as usize)
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>());
        lines.find(|line| !line.trim().is_empty())
    });
    if let Some(text) = text {
        return text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let descr = shape.descr.trim().lines().next().unwrap_or_default();
    if !descr.is_empty() {
        return descr.into();
    }
    kind_name(shape).into()
}

fn kind_name(shape: &Shape) -> &'static str {
    match &shape.kind {
        ShapeKind::Table(_) => t!("Table"),
        ShapeKind::Picture { .. } => t!("Image"),
        ShapeKind::Chart(_) => t!("Chart"),
        ShapeKind::Media(clip) if clip.video => t!("Video"),
        ShapeKind::Media(_) => t!("Sound"),
        ShapeKind::Shape => shape
            .geom
            .preset_name()
            .and_then(toolbar::known_shape)
            .unwrap_or(t!("Shape")),
        _ => t!("Object"),
    }
}

/// Los clics que gasta cada una, contados como al presentar: «2», o «2–4» si va párrafo a párrafo.
/// Vacío si va con la anterior o detrás de ella.
fn clicks(slide: &Slide) -> Vec<String> {
    let timeline = Timeline::new(slide, 1.0, 1.0);
    // Lo que empieza solo al salir la diapositiva es el paso 0 y no gasta clic.
    let first = usize::from(!timeline.step_is_auto(0));
    let effects = timeline.effects();
    let numbers = |index: usize| {
        let steps = effects
            .iter()
            .filter(|e| e.anim == index && e.sequence == Sequence::Main)
            .map(|e| e.step + first);
        let (from, to) = (steps.clone().min()?, steps.max()?);
        Some(if from == to {
            from.to_string()
        } else {
            format!("{from}–{to}")
        })
    };
    let anims = slide.animations.iter().enumerate();
    anims
        .map(|(i, a)| match a.start {
            AnimStart::OnClick => numbers(i).unwrap_or_default(),
            _ => String::new(),
        })
        .collect()
}

fn start_id(start: AnimStart) -> &'static str {
    match start {
        AnimStart::OnClick => "onClick",
        AnimStart::WithPrevious => "withPrevious",
        AnimStart::AfterPrevious => "afterPrevious",
    }
}

/// Hace varias órdenes del motor como un solo paso de deshacer.
fn apply(uid: u64, orders: &[(&str, Value)]) -> Result<(), String> {
    let before = engine::read(uid, |d| d.doc.clone());
    let mut done = Ok(());
    for (command, params) in orders {
        done = engine::run(uid, command, params.clone()).map(|_| ());
        if done.is_err() {
            break;
        }
    }
    engine::with(uid, |s| {
        let (Some(state), Some(before)) = (s.active_mut(), before) else {
            return;
        };
        let slide = state.selection.slide;
        if let Some(old) = before.slides.get(slide) {
            clips::follow(&mut state.doc, slide, &old.animations);
        }
        let undo = &mut state.history.undo;
        if let Some(first) = undo.iter().rposition(|e| Arc::ptr_eq(&e.doc, &before)) {
            undo.truncate(first + 1);
            // El motor llama «Timing» a esto y también a las transiciones.
            undo[first].label = "Animation".into();
        }
    });
    done
}

/// Las órdenes que cambian el efecto de una de las `count` animaciones sin moverla de su sitio: la
/// nueva entra al final, pasa delante de la antigua y esta se quita.
fn change(index: usize, count: usize, a: &Animation, effect: &str) -> Vec<(&'static str, Value)> {
    let class = match a.class {
        AnimClass::Emphasis => "emphasis",
        AnimClass::Exit => "exit",
        _ => "entrance",
    };
    let build = serde_json::to_value(a.text_build).unwrap_or_default();
    let new = json!({
        "effect": effect, "class": class, "ids": [a.shape.0],
        "start": start_id(a.start), "delay": a.delay_ms,
    });
    let mut timing = json!({"index": index});
    if let Some(trigger) = a.trigger {
        timing["trigger"] = trigger.0.into();
    }
    vec![
        ("animation.add", new),
        ("animation.move", json!({"index": count, "to": index})),
        ("animation.remove", json!({"index": index + 1})),
        ("animation.timing", timing),
        (
            "animation.options",
            json!({"index": index, "textBuild": build}),
        ),
    ]
}

/// Una fila con la marca de lo que está puesto.
fn choice(text: &str) -> (gtk::Button, gtk::Image) {
    let row = ui::row(text);
    let check = gtk::Image::from_icon_name("object-select-symbolic");
    if let Some(content) = row.child().and_downcast::<gtk::Box>() {
        content.append(&check);
    }
    (row, check)
}

fn seconds(label: &str, least: f64) -> (gtk::Box, gtk::SpinButton) {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let spin = gtk::SpinButton::with_range(least, 60.0, 0.1);
    spin.set_digits(1);
    let name = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .hexpand(true)
        .margin_start(10)
        .mnemonic_widget(&spin)
        .build();
    line.append(&name);
    line.append(&spin);
    (line, spin)
}

/// Un efecto y su marca.
type Check = (&'static str, gtk::Image);

pub struct Animations {
    uid: Cell<u64>,
    run: Run,
    pub menu: LazyMenu,
    /// Lo que hay dentro del menú, desde que se abre por primera vez.
    view: OnceCell<View>,
    /// El interruptor «Párrafo a párrafo».
    pub paragraphs: gio::SimpleAction,
    /// La clase de los efectos que hay en `effects`, y la marca de cada uno.
    offered: RefCell<(Option<AnimClass>, Vec<Check>)>,
    /// La elegida, con la diapositiva a la que pertenece.
    chosen: Cell<Option<(u32, usize)>>,
    shown: RefCell<Vec<[String; 3]>>,
    syncing: Cell<bool>,
}

struct View {
    list: gtk::ListBox,
    scroll: gtk::ScrolledWindow,
    hint: gtk::Label,
    tools: gtk::Box,
    up: gtk::Button,
    down: gtk::Button,
    effects: gtk::Box,
    arrows: Vec<gtk::ToggleButton>,
    starts: Vec<(AnimStart, gtk::Button, gtk::Image)>,
    duration: (gtk::Box, gtk::SpinButton),
    delay: (gtk::Box, gtk::SpinButton),
    adds: gtk::Box,
}

impl Animations {
    pub fn new(uid: u64, run: Run) -> Rc<Self> {
        Rc::new_cyclic(|weak: &Weak<Self>| {
            let opened = weak.clone();
            let menu = LazyMenu::new(t!("Animation"), move |menu| {
                if let Some(this) = opened.upgrade() {
                    let _ = this.view.set(this.create(menu));
                    this.sync();
                }
            });
            let paragraphs =
                gio::SimpleAction::new_stateful("animation-paragraphs", None, &false.to_variant());
            let switched = weak.clone();
            paragraphs.connect_activate(move |action, _| {
                let on = action.state().and_then(|s| s.get()) == Some(true);
                if let Some(this) = switched.upgrade() {
                    let build = if on { "asOne" } else { "byParagraph" };
                    this.option("textBuild", build);
                }
            });

            Self {
                uid: Cell::new(uid),
                run,
                menu,
                view: OnceCell::new(),
                paragraphs,
                offered: RefCell::default(),
                chosen: Cell::new(None),
                shown: RefCell::default(),
                syncing: Cell::new(false),
            }
        })
    }

    fn create(self: &Rc<Self>, menu: &ElementMenu) -> View {
        let weak = Rc::downgrade(self);
        let on = |f: fn(&Self)| {
            let weak = weak.clone();
            move || {
                if let Some(this) = weak.upgrade().filter(|this| !this.syncing.get()) {
                    f(&this);
                }
            }
        };
        let home = menu.home();
        let hint = gtk::Label::builder()
            .wrap(true)
            .max_width_chars(30)
            .margin_top(12)
            .margin_bottom(12)
            .css_classes(["dim-label"])
            .build();
        home.widget(&hint);
        let list = gtk::ListBox::new();
        list.add_css_class("animations");
        list.update_property(&[gtk::accessible::Property::Label(t!(
            "Animations on This Slide"
        ))]);
        let picked = weak.clone();
        list.connect_row_selected(move |_, row| {
            if let (Some(this), Some(row)) = (picked.upgrade(), row)
                && !this.syncing.get()
            {
                this.choose(row.index() as usize);
            }
        });
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(LIST_HEIGHT)
            .build();
        home.widget(&scroll);

        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let button = |icon: &str, label: &str, f: fn(&Self)| {
            let button = ui::icon_button(icon, label);
            let f = on(f);
            button.connect_clicked(move |_| f());
            tools.append(&button);
            button
        };
        let up = button("go-up-symbolic", t!("Play Earlier"), |this| this.shift(-1));
        let down = button("go-down-symbolic", t!("Play Later"), |this| this.shift(1));
        let remove = button("user-trash-symbolic", t!("Remove Animation"), Self::remove);
        remove.set_hexpand(true);
        remove.set_halign(gtk::Align::End);
        home.widget(&tools);
        home.separator();

        let page = menu.submenu(t!("Effect"));
        let effects = ui::column(2);
        effects.set_sensitive(false);
        page.widget(&effects);
        let row = gtk::Box::builder()
            .homogeneous(true)
            .spacing(2)
            .margin_top(6)
            .build();
        let arrows = [
            ("go-up-symbolic", t!("Upwards")),
            ("go-down-symbolic", t!("Downwards")),
            ("go-previous-symbolic", t!("To the Left")),
            ("go-next-symbolic", t!("To the Right")),
        ];
        let arrows = arrows.into_iter().enumerate().map(|(way, (icon, label))| {
            let button = ui::icon_toggle(icon, label);
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.turn(way);
                }
            });
            row.append(&button);
            button
        });
        let arrows = arrows.collect();
        page.widget(&row);

        let page = menu.submenu(t!("Start and Duration"));
        let starts = [
            (AnimStart::OnClick, t!("On Click")),
            (AnimStart::WithPrevious, t!("With Previous")),
            (AnimStart::AfterPrevious, t!("After Previous")),
        ];
        let starts = starts.map(|(start, label)| {
            let (row, check) = choice(label);
            let weak = weak.clone();
            row.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.timing("start", start_id(start).into());
                }
            });
            page.widget(&row);
            (start, row, check)
        });
        let duration = seconds(t!("Duration (s)"), 0.1);
        let delay = seconds(t!("Delay (s)"), 0.0);
        for ((line, spin), key) in [(&duration, "duration"), (&delay, "delay")] {
            let weak = weak.clone();
            spin.connect_value_changed(move |spin| {
                if let Some(this) = weak.upgrade().filter(|this| !this.syncing.get()) {
                    // El motor solo hace caso de los milisegundos enteros.
                    this.timing(key, ((spin.value() * 1000.0).round() as u32).into());
                }
            });
            page.widget(line);
        }

        home.switch(t!("One Paragraph at a Time"), "deck.animation-paragraphs");

        menu.insert().heading(t!("Add Animation"));
        let adds = gtk::Box::builder().homogeneous(true).spacing(6).build();
        for (class, effect) in [
            (AnimClass::Entrance, "fade"),
            (AnimClass::Emphasis, "pulse"),
            (AnimClass::Exit, "fadeOut"),
        ] {
            let button = gtk::Button::with_label(class_name(class));
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.add(effect);
                }
            });
            adds.append(&button);
        }
        menu.insert().widget(&adds);
        // Al abrir el menú, la lista enseña la elegida. Si no hay ninguna, el foco que da GTK a
        // la primera fila la elegiría, y con ella a otro objeto.
        menu.popover.connect_map({
            let weak = weak.clone();
            move |_| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(this) = weak.upgrade()
                        && let Some(view) = this.view.get()
                    {
                        view.list.set_can_focus(true);
                        view.reveal();
                    }
                });
            }
        });

        View {
            list,
            scroll,
            hint,
            tools,
            up,
            down,
            effects,
            arrows,
            starts: starts.into(),
            duration,
            delay,
            adds,
        }
    }

    pub fn set_document(&self, uid: u64) {
        self.uid.set(uid);
        self.chosen.set(None);
    }

    fn slide(&self) -> Option<Arc<Slide>> {
        engine::read(self.uid.get(), |d| {
            d.doc.slides.get(d.selection.slide).cloned()
        })
        .flatten()
    }

    fn current(&self) -> Option<(usize, Animation)> {
        let slide = self.slide()?;
        let (id, index) = self.chosen.get()?;
        let anim = slide.animations.get(index).filter(|_| id == slide.id.0)?;
        Some((index, anim.clone()))
    }

    /// Da las órdenes, deja elegida `index` y con ella su objeto.
    fn edit(&self, orders: &[(&str, Value)], index: Option<usize>) {
        if let Err(error) = apply(self.uid.get(), orders) {
            eprintln!("petal: {error}");
        }
        match index {
            Some(index) => self.choose(index),
            None => (self.run)("edit.select", json!({"ids": self.selected()})),
        }
    }

    fn selected(&self) -> Vec<u32> {
        engine::read(self.uid.get(), |d| {
            d.selection.shapes.iter().map(|s| s.0).collect()
        })
        .unwrap_or_default()
    }

    fn choose(&self, index: usize) {
        let Some(slide) = self.slide() else { return };
        let Some(anim) = slide.animations.get(index) else {
            return;
        };
        self.chosen.set(Some((slide.id.0, index)));
        (self.run)("edit.select", json!({"ids": [anim.shape.0]}));
    }

    fn add(&self, effect: &str) {
        let Some(slide) = self.slide() else { return };
        let at = slide.animations.len();
        let order = ("animation.add", json!({"effect": effect}));
        if self.selected().len() > 1 {
            // Con varios objetos, todos siguen elegidos y se ajusta el primero.
            self.chosen.set(Some((slide.id.0, at)));
            self.edit(&[order], None);
        } else {
            self.edit(&[order], Some(at));
        }
    }

    fn remove(&self) {
        if let Some((index, _)) = self.current() {
            self.chosen.set(None);
            self.edit(&[("animation.remove", json!({"index": index}))], None);
        }
    }

    fn shift(&self, by: isize) {
        let Some((index, _)) = self.current() else {
            return;
        };
        if let Some(to) = index.checked_add_signed(by) {
            let order = ("animation.move", json!({"index": index, "to": to}));
            self.edit(&[order], Some(to));
        }
    }

    fn set_effect(&self, effect: &str) {
        let Some((index, anim)) = self
            .current()
            .filter(|(_, a)| a.effect != effect || !known(a))
        else {
            return;
        };
        let count = self.slide().map_or(0, |s| s.animations.len());
        self.edit(&change(index, count, &anim, effect), Some(index));
    }

    fn turn(&self, way: usize) {
        if let Some((_, anim)) = self.current()
            && let Some(option) = directions(&anim.effect)[way]
        {
            self.option("option", option);
        }
    }

    fn option(&self, key: &str, value: &str) {
        if let Some((index, _)) = self.current() {
            let order = ("animation.options", json!({"index": index, key: value}));
            self.edit(&[order], Some(index));
        }
    }

    fn timing(&self, key: &str, value: Value) {
        if let Some((index, _)) = self.current() {
            let order = ("animation.timing", json!({"index": index, key: value}));
            self.edit(&[order], Some(index));
        }
    }

    /// La elegida es siempre de un objeto elegido: si no lo es, la primera de ese objeto.
    fn settle(&self, slide: &Slide) -> Option<usize> {
        let selected = self.selected();
        let owns = |a: &Animation| selected.contains(&a.shape.0);
        let kept = self.chosen.get().filter(|(id, index)| {
            *id == slide.id.0 && slide.animations.get(*index).is_some_and(owns)
        });
        let index = match kept {
            Some((_, index)) => Some(index),
            None => slide.animations.iter().position(owns),
        };
        self.chosen.set(index.map(|index| (slide.id.0, index)));
        index
    }

    /// Pone el menú como está el documento, sin mandar nada.
    pub fn sync(self: &Rc<Self>) {
        let (Some(view), Some(slide)) = (self.view.get(), self.slide()) else {
            return;
        };
        let index = self.settle(&slide);
        let anims = &slide.animations;
        self.syncing.set(true);
        self.fill(view, &slide);
        match index.and_then(|i| view.list.row_at_index(i as i32)) {
            Some(row) if !row.is_selected() => {
                view.list.select_row(Some(&row));
                view.reveal();
            }
            Some(_) => {}
            None => view.list.unselect_all(),
        }
        if !self.menu.popover.is_mapped() {
            view.list.set_can_focus(index.is_some());
        }
        let anim = index.map(|i| &anims[i]);
        let can_add = engine::enabled(self.uid.get(), "animation.add");
        view.hint.set_visible(anims.is_empty());
        view.hint.set_label(if can_add {
            t!("Nothing is animated on this slide.")
        } else {
            t!("Select an object to animate it.")
        });
        view.scroll.set_visible(!anims.is_empty());
        view.tools.set_visible(!anims.is_empty());
        view.tools.set_sensitive(anim.is_some());
        view.up.set_sensitive(index.is_some_and(|i| i > 0));
        view.down
            .set_sensitive(index.is_some_and(|i| i + 1 < anims.len()));

        self.fill_effects(view, anim);
        let ways = anim
            .filter(|a| known(a))
            .map_or([None; 4], |a| directions(&a.effect));
        for (button, way) in view.arrows.iter().zip([UP, DOWN, LEFT, RIGHT]) {
            button.set_sensitive(ways[way].is_some());
            button.set_active(anim.is_some_and(|a| ways[way] == Some(a.option.as_str())));
        }
        for (start, row, check) in &view.starts {
            // Las que empiezan al pulsar otro objeto no siguen el orden de los clics.
            row.set_sensitive(anim.is_some_and(|a| a.trigger.is_none()));
            check.set_visible(anim.is_some_and(|a| a.start == *start && a.trigger.is_none()));
        }
        let known = anim.filter(|a| known(a));
        // El motor estira cualquier efecto sin escribirlo de nuevo; aparecer es instantáneo.
        let timed = anim.filter(|a| {
            let instant = matches!(a.effect.as_str(), "appear" | "disappear");
            a.class != AnimClass::Media && a.duration_ms > 0 && !instant
        });
        view.duration.0.set_sensitive(timed.is_some());
        view.delay.0.set_sensitive(anim.is_some());
        let time = |ms: Option<u32>| f64::from(ms.unwrap_or(0)) / 1000.0;
        view.duration
            .1
            .set_value(time(timed.map(|a| a.duration_ms)));
        view.delay.1.set_value(time(anim.map(|a| a.delay_ms)));

        let lines = known
            .filter(|a| a.paragraph.is_none())
            .and_then(|a| slide.shape(a.shape)?.text.as_ref())
            .map_or(0, |text| {
                text.paragraphs
                    .iter()
                    .filter(|p| anim::build_filled(p))
                    .count()
            });
        let split = anim.is_some_and(|a| a.text_build == anim::TextBuild::ByParagraph);
        self.paragraphs
            .set_enabled(lines > 1 || (split && lines > 0));
        self.paragraphs.set_state(&split.to_variant());
        view.adds.set_sensitive(can_add);
        self.syncing.set(false);
    }

    fn fill(&self, view: &View, slide: &Slide) {
        let rows: Vec<_> = slide
            .animations
            .iter()
            .zip(clicks(slide))
            .map(|(a, click)| [click, object_name(slide, a.shape, a.paragraph), caption(a)])
            .collect();
        if *self.shown.borrow() == rows {
            return;
        }
        view.list.remove_all();
        for [click, name, caption] in &rows {
            let number = gtk::Label::new(Some(click));
            number.set_width_chars(3);
            number.add_css_class("numeric");
            number.add_css_class("dim-label");
            if !click.is_empty() {
                number.set_tooltip_text(Some(t!("Click that starts it")));
            }
            let text = ui::column(0);
            for (label, class) in [(name, "body"), (caption, "caption")] {
                let label = gtk::Label::builder()
                    .label(label)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes([class])
                    .build();
                text.append(&label);
            }
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&number);
            line.append(&text);
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&line));
            view.list.append(&row);
        }
        self.shown.replace(rows);
    }

    /// Las filas solo se rehacen al cambiar de clase: así no se pierde el foco al elegir una.
    fn fill_effects(self: &Rc<Self>, view: &View, anim: Option<&Animation>) {
        let class = anim.map(|a| a.class);
        if self.offered.borrow().0 != class {
            while let Some(child) = view.effects.first_child() {
                view.effects.remove(&child);
            }
            let checks = class
                .map_or(vec![], effects)
                .into_iter()
                .map(|(id, label)| {
                    let (row, check) = choice(label);
                    row.connect_clicked(glib::clone!(
                        #[weak(rename_to = this)]
                        self,
                        move |_| this.set_effect(id)
                    ));
                    view.effects.append(&row);
                    (id, check)
                });
            let checks: Vec<_> = checks.collect();
            // Así el menú ve si el submenú tiene algo que ofrecer.
            view.effects.set_sensitive(!checks.is_empty());
            self.offered.replace((class, checks));
        }
        for (id, check) in &self.offered.borrow().1 {
            check.set_visible(anim.is_some_and(|a| known(a) && a.effect == *id));
        }
    }
}

impl View {
    fn reveal(&self) {
        let Some(at) = self
            .list
            .selected_row()
            .and_then(|row| row.compute_bounds(&self.list))
        else {
            return;
        };
        self.scroll
            .vadjustment()
            .clamp_page(f64::from(at.y()), f64::from(at.y() + at.height()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> (u64, Vec<u32>) {
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.active().unwrap().uid
        });
        let ids = engine::read(uid, |d| d.shapes().iter().map(|s| s.id.0).collect()).unwrap();
        (uid, ids)
    }

    fn animations(uid: u64) -> Vec<Animation> {
        engine::read(uid, |d| d.doc.slides[0].animations.clone()).unwrap()
    }

    #[test]
    fn what_is_offered_exists() {
        for class in [AnimClass::Entrance, AnimClass::Emphasis, AnimClass::Exit] {
            for (effect, _) in effects(class) {
                let info = anim::animation_info(effect, class).unwrap();
                assert!(info.0 == effect && info.2 == class, "{effect}");
                for option in directions(effect).into_iter().flatten() {
                    assert!(info.5.contains(&option), "{effect} {option}");
                }
            }
        }
    }

    #[test]
    fn changing_the_effect_keeps_the_rest_and_is_one_step() {
        let (uid, ids) = document();
        for (id, effect) in [(ids[0], "fade"), (ids[1], "fly"), (ids[0], "pulse")] {
            let order =
                json!({"effect": effect, "ids": [id], "start": "afterPrevious", "delay": 300});
            engine::run(uid, "animation.add", order).unwrap();
        }
        let steps = || engine::read(uid, |d| d.history.undo.len()).unwrap();
        let (before, count) = (animations(uid), steps());
        apply(uid, &change(1, 3, &before[1], "zoom")).unwrap();
        let after = animations(uid);
        assert_eq!(after.len(), 3);
        assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
        assert_eq!(after[1].effect, "zoom");
        assert_eq!(after[1].shape, before[1].shape);
        assert_eq!(
            (after[1].start, after[1].delay_ms),
            (AnimStart::AfterPrevious, 300)
        );
        assert_eq!(steps(), count + 1);
        engine::run(uid, "edit.undo", json!({})).unwrap();
        assert_eq!(animations(uid), before);
    }

    #[test]
    fn clicks_are_counted_as_when_presenting() {
        let (uid, ids) = document();
        let text = json!({"id": ids[1], "text": "Uno\nDos\nTres"});
        engine::run(uid, "text.set", text).unwrap();
        for (id, start) in [
            (ids[0], "afterPrevious"),
            (ids[1], "onClick"),
            (ids[0], "withPrevious"),
            (ids[0], "onClick"),
        ] {
            let order = json!({"effect": "fade", "ids": [id], "start": start});
            engine::run(uid, "animation.add", order).unwrap();
        }
        let order = json!({"index": 1, "textBuild": "byParagraph"});
        engine::run(uid, "animation.options", order).unwrap();
        let slide = engine::read(uid, |d| d.doc.slides[0].clone()).unwrap();
        assert_eq!(clicks(&slide), ["", "1–3", "", "4"]);
    }

    #[test]
    fn effects_we_do_not_write_are_left_alone() {
        let known_one = Animation {
            preset_id: Some(10),
            ..Default::default()
        };
        assert!(known(&known_one));
        // El motor lee como fundido lo que no conoce.
        let strange = Animation {
            preset_id: Some(29),
            ..known_one
        };
        assert!(!known(&strange));
        assert_eq!(effect_name(&strange), t!("Other Effect"));
    }
}
