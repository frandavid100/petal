//! Los diseños de diapositiva y el patrón: lo que se repite en todas.
//!
//! El motor edita un diseño o el patrón como si fuera una diapositiva (`selection.target`): el
//! lienzo, la barra y los menús son los mismos. Aquí está la lista que ocupa el sitio de las
//! diapositivas mientras tanto, y lo que el motor no hace: duplicar un diseño, y que quitarle un
//! hueco no mueva lo que las diapositivas ya tenían escrito en él.
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    sync::Arc,
};

use adw::prelude::*;
use deckcraft_engine::{
    DocState, Target,
    geom::Xfrm,
    model::{
        Animation, Layout, LayoutId, Master, PhType, Presentation, Shape, ShapeId, ShapeKind,
        Slide,
        resolve::{self, Ctx},
        text::{LevelStyle, TextBody},
        walk,
    },
    shapes_mut,
};
use gtk::{gdk, gio, glib};
use serde_json::{Value, json};

use crate::{
    drawing::{self, Lane},
    engine, layout_name, t,
    tab::Tab,
};

/// Lo que se está cambiando: un patrón o uno de sus diseños.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub master: usize,
    pub layout: Option<usize>,
}

pub fn place(target: Target) -> Option<Place> {
    match target {
        Target::Master { master } => Some(Place {
            master,
            layout: None,
        }),
        Target::Layout { master, layout } => Some(Place {
            master,
            layout: Some(layout),
        }),
        _ => None,
    }
}

/// Qué se está cambiando, si no son las diapositivas.
pub fn current(uid: u64) -> Option<Place> {
    engine::read(uid, |d| place(d.selection.target)).flatten()
}

pub fn is_open(uid: u64) -> bool {
    current(uid).is_some()
}

/// Va a un diseño o a un patrón.
pub fn go(uid: u64, place: Place) {
    let mut params = json!({"master": place.master});
    if let Some(layout) = place.layout {
        params["layout"] = layout.into();
    }
    if let Err(error) = engine::run(uid, "view.slideMaster", params) {
        eprintln!("petal: {error}");
    }
}

/// Empieza por lo que se repite en todas: el patrón de la diapositiva a la vista.
pub fn open(uid: u64) {
    let master = engine::read(uid, |d| {
        let slide = d.doc.slides.get(d.selection.slide)?;
        d.doc
            .masters
            .iter()
            .position(|m| m.layout(slide.layout).is_some())
    });
    go(
        uid,
        Place {
            master: master.flatten().unwrap_or(0),
            layout: None,
        },
    );
}

pub fn close(uid: u64) {
    let _ = engine::run(uid, "view.closeMaster", json!({}));
}

fn places(doc: &Presentation) -> Vec<Place> {
    let of = |(master, m): (usize, &Arc<Master>)| {
        let layouts = (0..m.layouts.len()).map(Some);
        std::iter::once(None)
            .chain(layouts)
            .map(move |layout| Place { master, layout })
    };
    doc.masters.iter().enumerate().flat_map(of).collect()
}

#[derive(Clone, Copy)]
pub enum Step {
    Previous,
    Next,
    First,
    Last,
}

/// Va a otro de la lista, si lo hay.
pub fn step(uid: u64, to: Step) {
    let next = engine::read(uid, |d| {
        let (all, now) = (places(&d.doc), place(d.selection.target)?);
        let at = all.iter().position(|p| *p == now)?;
        let at = match to {
            Step::Previous => at.checked_sub(1)?,
            Step::Next => at + 1,
            Step::First => 0,
            Step::Last => all.len() - 1,
        };
        all.get(at).copied()
    });
    if let Some(next) = next.flatten() {
        go(uid, next);
    }
}

fn layout_at(doc: &Presentation, place: Place) -> Option<&Layout> {
    doc.masters.get(place.master)?.layouts.get(place.layout?)
}

pub fn name(doc: &Presentation, place: Place) -> &str {
    match layout_at(doc, place) {
        Some(layout) => layout_name(&layout.name),
        None if doc.masters.len() == 1 => t!("All Slides"),
        // Con varios patrones, el nombre de su tema los distingue.
        None => doc.masters.get(place.master).map_or("", |m| &m.theme.name),
    }
}

/// Cuántas diapositivas cambian con él.
fn uses(doc: &Presentation, place: Place) -> usize {
    let Some(master) = doc.masters.get(place.master) else {
        return 0;
    };
    let layout = layout_at(doc, place).map(|l| l.id);
    let uses = |slide: &&Arc<Slide>| match layout {
        Some(id) => slide.layout == id,
        None => master.layout(slide.layout).is_some(),
    };
    doc.slides.iter().filter(uses).count()
}

/// A qué afecta lo que se cambie: es lo que más se confunde al editar un patrón.
fn reach(doc: &Presentation, place: Place) -> String {
    let count = uses(doc, place);
    let text = match (place.layout, count) {
        (_, 0) => t!("No slide uses this layout yet."),
        (None, n) if n == doc.slides.len() => t!("What you change here changes on every slide."),
        (_, 1) => t!("What you change here changes on the slide that uses this layout."),
        _ => t!("What you change here changes on the {count} slides that use this layout."),
    };
    text.replace("{count}", &count.to_string())
}

// --- Cambios ------------------------------------------------------------------------------------

/// Un nombre que no tenga otro diseño: «Título y objetos 2».
fn free_name(master: &Master, name: &str) -> String {
    let taken = |name: &str| master.layouts.iter().any(|l| layout_name(&l.name) == name);
    if !taken(name) {
        return name.into();
    }
    let digits = |c: char| c.is_ascii_digit();
    let base = match name.trim_end_matches(digits) {
        base if base.len() < name.len() && base.ends_with(' ') => base.trim_end(),
        _ => name,
    };
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// Un diseño nuevo, con el título del patrón, detrás del que está a la vista.
pub fn add(uid: u64) -> Result<(), String> {
    let name = engine::read(uid, |d| {
        let master = d.doc.masters.get(place(d.selection.target)?.master)?;
        Some(free_name(master, t!("New Layout")))
    });
    engine::run(
        uid,
        "master.insertLayout",
        json!({"name": name.flatten().unwrap_or_default()}),
    )?;
    let title = engine::read(uid, |d| {
        let mut shapes = d.shapes().iter();
        shapes.find(|s| s.ph.is_some()).map(|s| s.id)
    });
    title.flatten().map_or(Ok(()), |id| label(uid, id, "title"))
}

/// Escribe en un hueco nuevo lo que se leerá en las diapositivas mientras esté vacío, que además es
/// lo que lo hace visible aquí. Es parte del mismo paso de deshacer.
fn label(uid: u64, id: ShapeId, kind: &str) -> Result<(), String> {
    let (name, prompt) = match kind {
        "title" => ("Title", t!("Click to add title")),
        "text" => ("Text Placeholder", t!("Click to add text")),
        "picture" => ("Picture Placeholder", t!("Click to add picture")),
        "table" => ("Table Placeholder", t!("Click to add a table")),
        "chart" => ("Chart Placeholder", t!("Click to add a chart")),
        _ => ("Content Placeholder", t!("Click to add content")),
    };
    engine::with(uid, |s| {
        s.edit(|doc, selection| {
            let shapes = shapes_mut(doc, selection).into_iter().flatten();
            for shape in shapes.filter(|shape| shape.id == id) {
                shape.name = format!("{name} {}", id.0);
                let text = shape.text.get_or_insert_default();
                text.paragraphs = TextBody::from_text(prompt).paragraphs;
            }
            Ok(())
        })
    })
    .map_err(|error| error.to_string())
}

/// Para dibujarlo: los huecos sin texto, como los de la presentación en blanco, se ven con el que
/// tendrán en las diapositivas. `editing` es donde se está escribiendo.
pub fn with_prompts(
    doc: &Arc<Presentation>,
    place: Place,
    editing: Option<ShapeId>,
) -> Arc<Presentation> {
    let is_mute = |shape: &Shape| {
        matches!(shape.kind, ShapeKind::Shape)
            && shape.text.as_ref().is_none_or(TextBody::is_empty)
            && shape.ph_type().is_some_and(|t| !t.is_footer_kind())
            && editing != Some(shape.id)
    };
    if !layout_at(doc, place).is_some_and(|layout| layout.shapes.iter().any(is_mute)) {
        return doc.clone();
    }
    let mut new = doc.clone();
    let master = Arc::make_mut(&mut Arc::make_mut(&mut new).masters[place.master]);
    let layout = place.layout.and_then(|at| master.layouts.get_mut(at));
    for shape in layout.into_iter().flat_map(|layout| &mut layout.shapes) {
        if let Some(kind) = shape.ph_type().filter(|_| is_mute(shape)) {
            let text = shape.text.get_or_insert_default();
            text.paragraphs = TextBody::from_text(&crate::prompt(kind.prompt())).paragraphs;
        }
    }
    new
}

fn renumber(shapes: &mut [Shape], doc: &mut Presentation) -> Option<()> {
    for shape in shapes {
        shape.id = ShapeId(doc.alloc_id()?);
        if let ShapeKind::Group { children, .. } = &mut shape.kind {
            renumber(children, doc)?;
        }
    }
    Some(())
}

/// Otro igual detrás, y se queda a la vista. Sin las animaciones, que nombran a los objetos del
/// original.
pub fn duplicate(uid: u64, place: Place) -> Result<(), String> {
    engine::change(uid, "Duplicate Layout", |doc, _| {
        let Some(mut copy) = layout_at(doc, place).cloned() else {
            return;
        };
        let (Some(master), Some(at)) = (doc.masters.get(place.master), place.layout) else {
            return;
        };
        copy.name = free_name(master, layout_name(&copy.name));
        copy.animations.clear();
        copy.timing = None;
        let Some(id) = doc.alloc_id() else { return };
        copy.id = LayoutId(id);
        if renumber(&mut copy.shapes, doc).is_none() {
            return;
        }
        if let Some(master) = doc.masters.get_mut(place.master) {
            Arc::make_mut(master).layouts.insert(at + 1, copy);
        }
    });
    go(
        uid,
        Place {
            layout: place.layout.map(|at| at + 1),
            ..place
        },
    );
    Ok(())
}

pub fn can_delete(doc: &Presentation, place: Place) -> bool {
    let layouts = doc.masters.get(place.master).map_or(0, |m| m.layouts.len());
    place.layout.is_some() && layouts > 1 && uses(doc, place) == 0
}

fn order(uid: u64, command: &str, place: Place, mut params: Value) -> Result<(), String> {
    params["master"] = place.master.into();
    params["layout"] = place.layout.into();
    engine::run(uid, command, params).map(|_| ())
}

pub fn delete(uid: u64, place: Place) -> Result<(), String> {
    order(uid, "master.deleteLayout", place, json!({}))
}

fn rename(uid: u64, place: Place, name: &str) -> Result<(), String> {
    order(uid, "master.renameLayout", place, json!({"name": name}))
}

/// De dónde hereda su aspecto lo elegido: de la diapositiva, o del diseño o el patrón que se cambia.
pub fn context(d: &DocState) -> Option<Ctx<'_>> {
    let Some(place) = place(d.selection.target) else {
        return Ctx::for_slide(&d.doc, d.doc.slides.get(d.selection.slide)?);
    };
    let master = d.doc.masters.get(place.master)?;
    Some(match place.layout {
        None => Ctx::for_master(&d.doc, master),
        Some(at) => Ctx::for_layout(&d.doc, master, master.layouts.get(at)?),
    })
}

/// ¿Lleva también lo que se repite en todas? Solo lo dicen los diseños.
pub fn shows_master(d: &DocState) -> Option<bool> {
    let layout = layout_at(&d.doc, place(d.selection.target)?)?;
    Some(layout.show_master_shapes)
}

pub fn show_master(uid: u64, on: bool) -> Result<(), String> {
    let Some(place) = current(uid) else {
        return Ok(());
    };
    engine::change(uid, "Include What’s on All Slides", |doc, _| {
        let master = doc.masters.get_mut(place.master).map(Arc::make_mut);
        let layout = master.and_then(|m| m.layouts.get_mut(place.layout?));
        if let Some(layout) = layout {
            layout.show_master_shapes = on;
        }
    });
    Ok(())
}

/// Los huecos que se le pueden poner a un diseño, con el nombre que les da el motor.
pub fn gaps() -> [(&'static str, &'static str); 6] {
    [
        ("title", t!("Title")),
        ("text", t!("Text")),
        ("picture", t!("Image")),
        ("table", t!("Table")),
        ("chart", t!("Chart")),
        ("content", t!("Any Content")),
    ]
}

pub fn can_add_gap(d: &DocState, kind: &str) -> bool {
    let titled = || {
        let mut shapes = d.shapes().iter();
        shapes.any(|s| s.ph_type().is_some_and(PhType::is_title))
    };
    matches!(d.selection.target, Target::Layout { .. }) && !(kind == "title" && titled())
}

pub fn add_gap(uid: u64, kind: &str) -> Result<(), String> {
    if kind == "title" {
        engine::run(uid, "master.placeholders", json!({"title": true}))?;
    } else {
        engine::run(uid, "master.insertPlaceholder", json!({"kind": kind}))?;
    }
    // El nuevo es el último. Se deja elegido, para ponerlo en su sitio.
    match engine::read(uid, |d| d.shapes().last().map(|s| s.id)).flatten() {
        Some(id) => {
            label(uid, id, kind)?;
            engine::run(uid, "edit.select", json!({"ids": [id]})).map(|_| ())
        }
        None => Ok(()),
    }
}

// --- Lo escrito en un hueco que se quita --------------------------------------------------------

/// Hace un cambio sin que se mueva lo que las diapositivas tenían en los huecos que se quiten.
pub fn keep_places<T>(uid: u64, change: impl FnOnce() -> T) -> T {
    let before = engine::read(uid, |d| {
        place(d.selection.target).is_some().then(|| d.doc.clone())
    });
    let result = change();
    if let Some(before) = before.flatten()
        && let Some(after) = engine::read(uid, |d| d.doc.clone())
        && !Arc::ptr_eq(&before, &after)
    {
        let kept = orphans(&before, &after);
        let idle = idle_animations(&before, &after);
        if !kept.is_empty() || !idle.is_empty() {
            // Es parte del mismo paso de deshacer.
            let result = engine::with(uid, |s| {
                s.edit(|doc, _| {
                    for (slide, shapes) in kept {
                        let slide = doc.slides.get_mut(slide).map(Arc::make_mut);
                        for shape in slide.into_iter().flat_map(|s| &mut s.shapes) {
                            if let Some(own) = shapes.iter().find(|own| own.id == shape.id) {
                                own.give(shape);
                            }
                        }
                    }
                    for (place, gone) in idle {
                        if let Some(animations) = animations_mut(doc, place) {
                            animations.retain(|a| !gone.contains(&a.shape));
                            for animation in animations {
                                // Lo que empezaba al pulsarlo empieza con los demás.
                                animation.trigger.take_if(|id| gone.contains(id));
                            }
                        }
                    }
                    Ok(())
                })
            });
            if let Err(error) = result {
                eprintln!("petal: {error}");
            }
        }
    }
    result
}

/// Lo que un objeto heredaba de un hueco que ya no está.
struct Own {
    id: ShapeId,
    frame: Xfrm,
    text: Option<TextBody>,
}

impl Own {
    fn give(&self, shape: &mut Shape) {
        shape.xfrm.get_or_insert(self.frame);
        if let Some(text) = &self.text {
            shape.text = Some(text.clone());
        }
    }
}

/// Los huecos de un patrón y de sus diseños, cada uno con su diseño: en los archivos, los objetos de
/// uno y de otro llevan los mismos números.
fn gaps_of(master: &Master) -> HashSet<(Option<LayoutId>, ShapeId)> {
    let own = master.shapes.iter().map(|s| (None, s));
    let layouts = master.layouts.iter();
    let all = own.chain(layouts.flat_map(|l| l.shapes.iter().map(|s| (Some(l.id), s))));
    all.filter(|(_, s)| s.ph.is_some())
        .map(|(layout, s)| (layout, s.id))
        .collect()
}

fn orphans(before: &Presentation, after: &Presentation) -> Vec<(usize, Vec<Own>)> {
    let mut kept = vec![];
    for master in &before.masters {
        let now = after.masters.iter().find(|m| m.id == master.id);
        let Some(now) = now.filter(|now| !Arc::ptr_eq(now, master)) else {
            continue;
        };
        let now = gaps_of(now);
        let gone = gaps_of(master);
        let gone: HashSet<_> = gone.difference(&now).copied().collect();
        if gone.is_empty() {
            continue;
        }
        for (index, slide) in before.slides.iter().enumerate() {
            let untouched = after
                .slides
                .get(index)
                .is_some_and(|s| Arc::ptr_eq(s, slide));
            if !untouched || master.layout(slide.layout).is_none() {
                continue;
            }
            let Some(ctx) = resolve::Ctx::for_slide(before, slide) else {
                continue;
            };
            let own = |shape: &Shape| {
                let (layout, master) = resolve::parents(&ctx, shape);
                let lost = |layout, gap: Option<&Shape>| {
                    gap.is_some_and(|gap| gone.contains(&(layout, gap.id)))
                };
                (lost(Some(slide.layout), layout) || lost(None, master)).then(|| Own {
                    id: shape.id,
                    frame: resolve::xfrm(&ctx, shape),
                    text: inherit(&ctx, shape, layout, master),
                })
            };
            let own: Vec<Own> = slide.shapes.iter().filter_map(own).collect();
            if !own.is_empty() {
                kept.push((index, own));
            }
        }
    }
    kept
}

fn animations_mut(doc: &mut Presentation, place: Place) -> Option<&mut Vec<Animation>> {
    let master = Arc::make_mut(doc.masters.get_mut(place.master)?);
    match place.layout {
        Some(layout) => Some(&mut master.layouts.get_mut(layout)?.animations),
        None => Some(&mut master.animations),
    }
}

/// Los objetos que se han quitado de donde tenían animaciones. El motor solo las quita de las
/// diapositivas.
fn idle_animations(before: &Presentation, after: &Presentation) -> Vec<(Place, HashSet<ShapeId>)> {
    let content = |doc: &Presentation, place: Place| {
        let master = doc.masters.get(place.master)?;
        let (shapes, animations) = match place.layout {
            Some(layout) => {
                let layout = master.layouts.get(layout)?;
                (&layout.shapes, &layout.animations)
            }
            None => (&master.shapes, &master.animations),
        };
        let mut ids = HashSet::new();
        walk(shapes, &mut |shape, _| {
            ids.insert(shape.id);
        });
        Some((ids, !animations.is_empty()))
    };
    let places = places(after).into_iter();
    let changed = places.filter(|place| {
        let master = |doc: &Presentation| doc.masters.get(place.master).map(Arc::as_ptr);
        let layout = |doc: &Presentation| layout_at(doc, *place).map(|l| l.id);
        master(before) != master(after) && layout(before) == layout(after)
    });
    changed
        .filter_map(|place| {
            let (now, animated) = content(after, place)?;
            let (was, _) = content(before, place).filter(|_| animated)?;
            let gone: HashSet<ShapeId> = was.difference(&now).copied().collect();
            (!gone.is_empty()).then_some((place, gone))
        })
        .collect()
}

/// El texto con el formato que le daban esos huecos.
fn inherit(
    ctx: &resolve::Ctx,
    shape: &Shape,
    layout: Option<&Shape>,
    master: Option<&Shape>,
) -> Option<TextBody> {
    let mut text = shape.text.clone()?;
    text.body = resolve::body(ctx, shape);
    // Sin uno de los dos puede heredar de otro: se apunta lo que le daban ambos.
    let styles = || {
        let from = layout.into_iter().chain(master);
        from.filter_map(|s| s.text.as_ref())
    };
    for level in 0..9 {
        let mut style: Option<LevelStyle> = text.list_style.level(level).cloned();
        for given in styles().filter_map(|t| t.list_style.level(level)) {
            let style = style.get_or_insert_default();
            style.para.inherit(&given.para);
            style.run.inherit(&given.run);
        }
        if let Some(style) = style {
            text.list_style.set(level, style);
        }
    }
    Some(text)
}

// --- La lista -----------------------------------------------------------------------------------

/// El patrón se ve más grande que sus diseños, que cuelgan de él.
const MASTER_WIDTH: f64 = 196.0;
const LAYOUT_WIDTH: f64 = 164.0;

struct Row {
    place: Place,
    row: gtk::ListBoxRow,
    picture: gtk::Picture,
    label: gtk::Label,
    drawn: RefCell<Option<Arc<Master>>>,
}

pub struct Layouts {
    uid: Cell<u64>,
    pub list: gtk::ListBox,
    /// El aviso de a qué afecta lo que se cambia, y el botón de volver a las diapositivas.
    pub banner: adw::Banner,
    rows: RefCell<Vec<Rc<Row>>>,
    syncing: Cell<bool>,
    drawing: Cell<bool>,
    tab: std::rc::Weak<Tab>,
}

impl Layouts {
    pub fn new(tab: &Rc<Tab>) -> Rc<Self> {
        let list = gtk::ListBox::new();
        list.add_css_class("slides");
        list.set_selection_mode(gtk::SelectionMode::Browse);
        list.update_property(&[gtk::accessible::Property::Label(t!("Layouts"))]);
        let banner = adw::Banner::new("");
        banner.set_button_label(Some(t!("Back to Slides")));
        banner.set_action_name(Some("deck.layouts-close"));
        let this = Rc::new(Self {
            uid: Cell::new(tab.uid.get()),
            list,
            banner,
            rows: RefCell::default(),
            syncing: Cell::new(false),
            drawing: Cell::new(false),
            tab: Rc::downgrade(tab),
        });
        this.list.connect_row_selected(glib::clone!(
            #[weak]
            this,
            move |_, row| {
                let Some(row) = row.filter(|_| !this.syncing.get()) else {
                    return;
                };
                let place = this
                    .rows
                    .borrow()
                    .get(row.index() as usize)
                    .map(|r| r.place);
                if let Some(place) = place {
                    go(this.uid.get(), place);
                    this.changed();
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let control =
                    posy_ui::keys::state(key, state).contains(gdk::ModifierType::CONTROL_MASK);
                let action = match key {
                    gdk::Key::Delete | gdk::Key::BackSpace => "deck.layout-delete",
                    gdk::Key::Return | gdk::Key::KP_Enter => "deck.layout-new",
                    gdk::Key::F2 => "deck.layout-rename",
                    gdk::Key::Escape => "deck.layouts-close",
                    gdk::Key::d if control => "deck.layout-duplicate",
                    _ => return glib::Propagation::Proceed,
                };
                let _ = this.list.activate_action(action, None);
                glib::Propagation::Stop
            }
        ));
        this.list.add_controller(keys);
        this
    }

    fn changed(&self) {
        if let Some(tab) = self.tab.upgrade() {
            tab.changed();
        }
    }

    /// Iguala la lista con la presentación.
    pub fn sync(self: &Rc<Self>, uid: u64) {
        self.uid.set(uid);
        let Some((doc, Some(now))) =
            engine::read(uid, |d| (d.doc.clone(), place(d.selection.target)))
        else {
            self.banner.set_revealed(false);
            return;
        };
        self.banner.set_title(&reach(&doc, now));
        self.banner.set_revealed(true);
        self.syncing.set(true);
        let places = places(&doc);
        if !self
            .rows
            .borrow()
            .iter()
            .map(|r| r.place)
            .eq(places.iter().copied())
        {
            self.list.remove_all();
            let rows: Vec<Rc<Row>> = places.iter().map(|place| self.build(*place)).collect();
            for row in &rows {
                self.list.append(&row.row);
            }
            self.rows.replace(rows);
        }
        let ratio = doc.slide_size.height / doc.slide_size.width.max(1.0);
        for row in self.rows.borrow().iter() {
            let width = row.width();
            row.picture
                .set_size_request(width as i32, (width * ratio) as i32);
            let name = name(&doc, row.place);
            row.label.set_label(name);
            row.row
                .update_property(&[gtk::accessible::Property::Label(name)]);
        }
        let selected = self.rows.borrow().iter().find(|r| r.place == now).cloned();
        if let Some(row) = selected.filter(|r| !r.row.is_selected()) {
            self.list.select_row(Some(&row.row));
            crate::sidebar::reveal(&self.list, &row.row);
        }
        self.syncing.set(false);
        self.draw(doc);
    }

    /// De uno en uno, empezando por el que está a la vista.
    fn draw(self: &Rc<Self>, doc: Arc<Presentation>) {
        if self.drawing.get() {
            return;
        }
        let stale = |row: &Rc<Row>| {
            let master = doc.masters.get(row.place.master)?;
            let same = row
                .drawn
                .borrow()
                .as_ref()
                .is_some_and(|d| Arc::ptr_eq(d, master));
            (!same).then(|| (row.clone(), master.clone()))
        };
        let next = {
            let rows = self.rows.borrow();
            let current = rows.iter().find(|r| r.row.is_selected());
            current.into_iter().chain(rows.iter()).find_map(stale)
        };
        let Some((row, master)) = next else { return };
        self.drawing.set(true);
        let this = Rc::downgrade(self);
        let width = row.width() * f64::from(self.list.scale_factor());
        glib::spawn_future_local(async move {
            let Place { master: at, layout } = row.place;
            let job = move || drawing::design(&doc, at, layout, width);
            let image = drawing::run(Lane::Thumbnails, job).await;
            if let Some(texture) = image.and_then(drawing::texture) {
                row.picture.set_paintable(Some(&texture));
            }
            row.drawn.replace(Some(master));
            if let Some(this) = this.upgrade() {
                this.drawing.set(false);
                if is_open(this.uid.get())
                    && let Some(doc) = engine::read(this.uid.get(), |d| d.doc.clone())
                {
                    this.draw(doc);
                }
            }
        });
    }

    fn build(self: &Rc<Self>, place: Place) -> Rc<Row> {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Fill);
        picture.set_can_shrink(true);
        picture.add_css_class("slide-thumbnail");
        picture.set_overflow(gtk::Overflow::Hidden);
        let label = gtk::Label::new(None);
        label.add_css_class(if place.layout.is_some() {
            "caption"
        } else {
            "caption-heading"
        });
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(1);
        label.set_hexpand(true);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.set_halign(gtk::Align::End);
        content.append(&picture);
        content.append(&label);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            row,
            move |_, _, x, y| {
                this.list.select_row(Some(&row));
                // Las acciones miran qué diseño está a la vista.
                if let Some(tab) = this.tab.upgrade() {
                    tab.update();
                }
                let menu = gtk::PopoverMenu::from_model(Some(&layout_menu()));
                menu.set_parent(&row);
                menu.set_has_arrow(false);
                menu.set_halign(gtk::Align::Start);
                menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                menu.connect_closed(|menu| {
                    let menu = menu.clone();
                    glib::idle_add_local_once(move || menu.unparent());
                });
                menu.popup();
            }
        ));
        row.add_controller(click);
        Rc::new(Row {
            place,
            row,
            picture,
            label,
            drawn: RefCell::default(),
        })
    }
}

impl Row {
    fn width(&self) -> f64 {
        if self.place.layout.is_some() {
            LAYOUT_WIDTH
        } else {
            MASTER_WIDTH
        }
    }
}

fn layout_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let main = gio::Menu::new();
    main.append(Some(t!("New Layout")), Some("deck.layout-new"));
    main.append(Some(t!("Duplicate")), Some("deck.layout-duplicate"));
    main.append(Some(t!("Rename…")), Some("deck.layout-rename"));
    menu.append_section(None, &main);
    let end = gio::Menu::new();
    end.append(Some(t!("Delete")), Some("deck.layout-delete"));
    menu.append_section(None, &end);
    menu
}

pub fn rename_dialog(tab: &Rc<Tab>) {
    let uid = tab.uid.get();
    let Some(place) = current(uid).filter(|p| p.layout.is_some()) else {
        return;
    };
    let old = engine::read(uid, |d| {
        layout_at(&d.doc, place).map(|l| layout_name(&l.name).to_owned())
    });
    let dialog = adw::AlertDialog::new(Some(t!("Rename Layout")), None);
    let entry = gtk::Entry::new();
    entry.set_text(&old.flatten().unwrap_or_default());
    entry.set_activates_default(true);
    entry.update_property(&[gtk::accessible::Property::Label(t!("Name"))]);
    dialog.set_extra_child(Some(&entry));
    dialog.set_focus(Some(&entry));
    dialog.add_responses(&[("cancel", t!("Cancel")), ("rename", t!("Rename"))]);
    dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("rename"));
    dialog.set_close_response("cancel");
    entry.connect_changed(glib::clone!(
        #[weak]
        dialog,
        move |entry| dialog.set_response_enabled("rename", !entry.text().trim().is_empty())
    ));
    dialog.connect_response(
        Some("rename"),
        glib::clone!(
            #[weak]
            tab,
            move |_, _| {
                if let Err(error) = rename(uid, place, entry.text().trim()) {
                    tab.refuse(&error);
                }
                tab.changed();
            }
        ),
    );
    dialog.present(Some(&tab.root));
}

#[cfg(test)]
mod tests;
