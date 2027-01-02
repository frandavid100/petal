//! El lienzo: dibuja la diapositiva y pasa al motor el ratón, el teclado y el método de
//! entrada. No decide nada sobre el documento; cada gesto es una orden del motor.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use adw::subclass::prelude::*;
use deckcraft_engine::{
    DocState, Mods, PointerEvent, PointerKind, Selection, Session, Target, ToolKind,
    cmd::{self, text},
    geom::{Affine, Point, Rect, Vec2},
    model::{Presentation, ShapeId, ShapeKind},
    render::{RenderOpts, render_layout, render_slide},
    tools::{Hit, box_handles},
};
use deckcraft_text::Pos;
use glib::translate::{ToGlibPtr, from_glib_full};
use gtk::{gdk, glib, graphene, gsk, prelude::*};
use posy_ui::keys;

use crate::{
    crop::{self, Crop},
    drawing::{self, Lane},
    engine, layouts,
    motion::{self, Motion},
    pins::{self, Pin},
    reader::Reading,
    t,
};

/// Espacio alrededor de la diapositiva, donde se ven los objetos que se salen de ella.
const MARGIN: f64 = 28.0;
/// Radio de las esquinas de la diapositiva, igual con cualquier zoom: el de las páginas de Leaf.
const CORNER: f64 = 6.0;
pub const ZOOMS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
/// Puntos por píxel a tamaño real: la diapositiva mide en puntos de 1/72 de pulgada.
const ACTUAL: f64 = 96.0 / 72.0;

/// Lo que determina el dibujo de la diapositiva.
#[derive(Clone)]
struct Frame {
    doc: Arc<Presentation>,
    slide: usize,
    /// La diapositiva, o el diseño o el patrón que se cambia.
    target: Target,
    editing: Option<ShapeId>,
    /// La imagen que se está recortando: la dibuja el lienzo.
    cropping: Option<ShapeId>,
    scale: f64,
}

impl Frame {
    fn same(&self, other: &Frame) -> bool {
        Arc::ptr_eq(&self.doc, &other.doc)
            && self.slide == other.slide
            && self.target == other.target
            && self.editing == other.editing
            && self.cropping == other.cropping
            && self.scale == other.scale
    }
}

/// Dónde está el cursor: solo se desliza dentro del mismo objeto.
type Place = (usize, ShapeId);

/// Con qué medidas y color se dibujó lo que va encima de la diapositiva.
type Seen = (i32, i32, (f64, f64), f64, gdk::RGBA);

#[derive(Default)]
pub struct Inner {
    uid: Cell<u64>,
    zoom: Cell<Option<f64>>,
    /// Dónde quedó el cursor tras la última letra, y si fue un espacio.
    typed: RefCell<Option<(Selection, bool)>>,
    scale: Cell<f64>,
    /// El tamaño de la diapositiva con el que se ha colocado.
    page: Cell<(f64, f64)>,
    origin: Cell<(f64, f64)>,
    drawn: RefCell<Option<(Frame, gdk::Texture)>>,
    crop: RefCell<Option<Crop>>,
    /// Lo que el motor no ha podido dibujar, para no intentarlo sin parar.
    undrawable: RefCell<Option<Frame>>,
    busy: Cell<bool>,
    changed: RefCell<Option<Rc<dyn Fn()>>>,
    failed: RefCell<Option<Rc<dyn Fn(&str)>>>,
    context: RefCell<Option<Rc<dyn Fn(f64, f64)>>>,
    input: RefCell<Option<gtk::IMMulticontext>>,
    caret: RefCell<Motion<Place, 2>>,
    cell: RefCell<Motion<Place, 4>>,
    /// Cuándo empezó a parpadear el cursor; nada, si tiene que empezar de nuevo.
    blink: Cell<Option<i64>>,
    /// Lo que va encima de la diapositiva menos el cursor, para no repetirlo mientras solo se
    /// mueva o parpadee el cursor.
    above: RefCell<Option<(Seen, gsk::RenderNode)>>,
    line: RefCell<Option<(Place, [Point; 2])>>,
    shown: Cell<bool>,
    ticking: Cell<bool>,
    pins: RefCell<Vec<(Pin, gtk::Button)>>,
    pointer: Cell<(f64, f64)>,
    click: Cell<(u32, f64, f64, u32)>,
    reading: RefCell<Reading>,
}

#[glib::object_subclass]
impl ObjectSubclass for Inner {
    const NAME: &'static str = "PetalCanvas";
    type Type = Canvas;
    type ParentType = gtk::Widget;
    type Interfaces = (gtk::AccessibleText,);

    fn class_init(class: &mut Self::Class) {
        class.set_css_name("petal-canvas");
        class.set_accessible_role(gtk::AccessibleRole::TextBox);
    }
}

impl AccessibleTextImpl for Inner {
    fn contents(&self, start: u32, end: u32) -> Option<glib::Bytes> {
        // Sin contenido, GTK leería lo que no hay: fuera de sus límites, el texto está vacío.
        let text = self.reading.borrow().contents(start..end);
        let mut text = text.unwrap_or_default();
        // GTK espera el carácter nulo del final.
        text.push('\0');
        Some(glib::Bytes::from_owned(text.into_bytes()))
    }

    fn contents_at(
        &self,
        offset: u32,
        granularity: gtk::AccessibleTextGranularity,
    ) -> Option<(u32, u32, glib::Bytes)> {
        let reading = self.reading.borrow();
        let range = if granularity == gtk::AccessibleTextGranularity::Line {
            engine::read(self.uid.get(), |d| reading.line(d, offset))?
        } else {
            reading.around(offset, granularity)
        }?;
        Some((
            range.start,
            range.end,
            self.contents(range.start, range.end)?,
        ))
    }

    fn caret_position(&self) -> u32 {
        self.reading.borrow().caret
    }

    fn selection(&self) -> Vec<gtk::AccessibleTextRange> {
        let selection = self.reading.borrow().selection.clone();
        let range =
            |r: std::ops::Range<u32>| gtk::AccessibleTextRange::new(r.start as usize, r.len());
        selection.map(range).into_iter().collect()
    }

    // Ninguna de las dos listas puede estar vacía: GTK (4.24) no lo comprueba y la app se cierra al
    // pedirlas un lector de pantalla.
    fn attributes(
        &self,
        _offset: u32,
    ) -> Vec<(gtk::AccessibleTextRange, glib::GString, glib::GString)> {
        let whole = gtk::AccessibleTextRange::new(0, self.reading.borrow().len());
        let attributes = self.default_attributes().into_iter();
        attributes
            .map(|(name, value)| (whole, name, value))
            .collect()
    }

    fn default_attributes(&self) -> Vec<(glib::GString, glib::GString)> {
        let editing = self.reading.borrow().editing;
        vec![("editable".into(), editing.to_string().into())]
    }
}

impl ObjectImpl for Inner {
    fn constructed(&self) {
        self.parent_constructed();
        self.scale.set(1.0);
        let widget = self.obj();
        widget.set_focusable(true);
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        widget.connect_pointer();
        widget.connect_keyboard();
    }

    fn dispose(&self) {
        for (_, button) in self.pins.take() {
            button.unparent();
        }
        if let Some(input) = self.input.take() {
            input.set_client_widget(None::<&gtk::Widget>);
        }
    }
}

impl WidgetImpl for Inner {
    fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
        let Some(zoom) = self.zoom.get() else {
            return (0, 0, -1, -1);
        };
        let (w, h) = self.obj().slide_size();
        let side = if orientation == gtk::Orientation::Horizontal {
            w
        } else {
            h
        };
        let size = (side * zoom * ACTUAL + 2.0 * MARGIN).ceil() as i32;
        (size, size, -1, -1)
    }

    fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
        self.obj().place();
        let view = self.obj().to_widget();
        engine::read(self.uid.get(), |d| {
            for (pin, button) in self.pins.borrow().iter() {
                pins::allocate(button, pin.place(d, |p| view * p), (width, height));
            }
        });
        // El menú contextual cuelga del lienzo: GTK deja su colocación en manos de este.
        let mut child = self.obj().first_child();
        while let Some(widget) = child {
            if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
                popover.present();
            }
            child = widget.next_sibling();
        }
    }

    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        self.obj().draw(snapshot);
        for (_, button) in self.pins.borrow().iter() {
            self.obj().snapshot_child(button, snapshot);
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<Inner>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget;
}

/// ¿Se puede anunciar algo a un lector de pantalla? Sin el servicio de accesibilidad del
/// escritorio, GTK pone un contexto de pruebas que no sabe hacerlo y cierra la app.
fn can_announce(widget: &impl IsA<gtk::Accessible>) -> bool {
    // `at_context()` no admite que no haya contexto, como pasa con `GTK_A11Y=none`.
    let context: Option<gtk::ATContext> = unsafe {
        from_glib_full(gtk::ffi::gtk_accessible_get_at_context(
            widget.as_ref().to_glib_none().0,
        ))
    };
    context.is_some_and(|c| c.type_().name() != "GtkTestATContext")
}

/// ¿Pulsar en `p`, sobre el texto de `id`, sirve para escribir? El motor da por texto cualquier
/// forma, pero solo se escribe con un clic en la que ya se está editando, en los cuadros de texto
/// y en los marcadores; y el borde de estos los mueve.
fn writes(session: &Session, id: ShapeId, p: Point, tol: f64) -> bool {
    let Some(doc) = session.active() else {
        return false;
    };
    if doc.selection.text.as_ref().is_some_and(|t| t.shape == id) {
        return true;
    }
    let Some(shape) = doc.shape(id).filter(|s| s.text_box || s.ph.is_some()) else {
        return false;
    };
    let frame = cmd::xfrm_of(&doc.doc, &doc.selection, shape);
    let at = frame.affine().inverse() * p;
    let edge = tol.min(frame.w / 4.0).min(frame.h / 4.0);
    at.x > edge && at.y > edge && at.x < frame.w - edge && at.y < frame.h - edge
}

/// `command` es la tecla de los atajos tal como viene en `state`.
fn mods(state: gdk::ModifierType, command: gdk::ModifierType) -> Mods {
    Mods {
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
        cmd: state.contains(command),
    }
}

impl Canvas {
    pub fn new(uid: u64) -> Self {
        let canvas: Self = glib::Object::new();
        canvas.imp().uid.set(uid);
        canvas
    }

    pub fn set_document(&self, uid: u64) {
        self.imp().uid.set(uid);
        self.imp().drawn.take();
        self.imp().crop.take();
        self.queue_resize();
        // La presentación nueva puede tener otra proporción.
        self.place();
        self.refresh();
    }

    /// Avisa de cualquier cambio del documento o de la selección hecho desde el lienzo.
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.imp().changed.replace(Some(Rc::new(f)));
    }
    pub fn connect_failed(&self, f: impl Fn(&str) + 'static) {
        self.imp().failed.replace(Some(Rc::new(f)));
    }
    /// Pide el menú contextual en ese punto del lienzo.
    pub fn connect_context(&self, f: impl Fn(f64, f64) + 'static) {
        self.imp().context.replace(Some(Rc::new(f)));
    }

    fn notify_changed(&self) {
        let changed = self.imp().changed.borrow().clone();
        match changed {
            Some(f) => f(),
            None => self.refresh(),
        }
    }

    fn fail(&self, error: &str) {
        let failed = self.imp().failed.borrow().clone();
        if let Some(f) = failed {
            f(error);
        }
    }

    fn slide_size(&self) -> (f64, f64) {
        engine::read(self.imp().uid.get(), |d| {
            (d.doc.slide_size.width, d.doc.slide_size.height)
        })
        .unwrap_or((960.0, 540.0))
    }

    // --- Zoom -----------------------------------------------------------------------------

    pub fn zoom(&self) -> f64 {
        self.imp().scale.get() / ACTUAL
    }
    pub fn is_fitted(&self) -> bool {
        self.imp().zoom.get().is_none()
    }
    /// `None` ajusta la diapositiva a la ventana.
    pub fn set_zoom(&self, zoom: Option<f64>) {
        self.imp().zoom.set(zoom.map(|z| z.clamp(0.1, 4.0)));
        self.queue_resize();
        self.place();
    }
    /// El tramo siguiente, si no se ha llegado al límite.
    pub fn next_zoom(&self, up: bool) -> Option<f64> {
        let now = self.zoom();
        if up {
            ZOOMS.iter().copied().find(|z| *z > now * 1.01)
        } else {
            ZOOMS.iter().rev().copied().find(|z| *z < now * 0.99)
        }
    }
    pub fn step_zoom(&self, up: bool) {
        if let Some(next) = self.next_zoom(up) {
            self.set_zoom(Some(next));
        }
    }

    fn place(&self) {
        let imp = self.imp();
        let (w, h) = self.slide_size();
        let (aw, ah) = (f64::from(self.width()), f64::from(self.height()));
        if aw < 1.0 || ah < 1.0 {
            return;
        }
        let scale = match imp.zoom.get() {
            Some(zoom) => zoom * ACTUAL,
            None => ((aw - 2.0 * MARGIN) / w)
                .min((ah - 2.0 * MARGIN) / h)
                .max(0.05),
        };
        imp.scale.set(scale);
        imp.page.set((w, h));
        let center = |side: f64, slide: f64| ((side - slide * scale) / 2.0).max(MARGIN).round();
        imp.origin.set((center(aw, w), center(ah, h)));
        self.refresh();
    }

    fn to_slide(&self, x: f64, y: f64) -> Point {
        let (ox, oy) = self.imp().origin.get();
        let k = self.imp().scale.get();
        Point::new((x - ox) / k, (y - oy) / k)
    }
    fn to_widget(&self) -> Affine {
        let (ox, oy) = self.imp().origin.get();
        Affine::translate(Vec2::new(ox, oy)) * Affine::scale(self.imp().scale.get())
    }

    /// El menú del botón secundario con la tecla Menú o Mayús+F10: en medio de lo elegido o, si no
    /// hay nada, de la diapositiva.
    fn menu_by_keyboard(&self) {
        let at = engine::read(self.imp().uid.get(), |d| {
            let chosen = d.selection.shapes.first().and_then(|id| d.shape(*id));
            chosen.map(|shape| {
                let frame = cmd::xfrm_of(&d.doc, &d.selection, shape);
                self.to_widget() * frame.affine() * Point::new(frame.w / 2.0, frame.h / 2.0)
            })
        });
        let (w, h) = (f64::from(self.width()), f64::from(self.height()));
        let at = at.flatten().unwrap_or(Point::new(w / 2.0, h / 2.0));
        let context = self.imp().context.borrow().clone();
        if let Some(f) = context {
            f(at.x.clamp(0.0, w), at.y.clamp(0.0, h));
        }
    }

    /// Pone al día las marcas de los comentarios.
    pub fn show_pins(&self) {
        let pins = engine::read(self.imp().uid.get(), pins::of).unwrap_or_default();
        let mut shown = self.imp().pins.borrow_mut();
        if !shown.iter().map(|(pin, _)| pin).eq(&pins) {
            for (_, button) in shown.drain(..) {
                button.unparent();
            }
            for pin in pins {
                let button = pin.button();
                button.set_parent(self);
                shown.push((pin, button));
            }
        }
        drop(shown);
        self.place_pins();
    }

    /// Pone al día lo que lee un lector de pantalla, y le cuenta lo que ha cambiado.
    pub fn update_reading(&self) {
        let Some(next) = engine::read(self.imp().uid.get(), Reading::new) else {
            return;
        };
        let reading = &self.imp().reading;
        let last = reading.borrow().clone();
        if last == next {
            return;
        }
        // Lo que se quita se avisa con el texto anterior aún a la vista; lo que se pone, después.
        let change = last.change(&next);
        let tell = |kind, range: &std::ops::Range<u32>| {
            if !range.is_empty() {
                self.update_contents(kind, range.start, range.end);
            }
        };
        if let Some(change) = &change {
            tell(gtk::AccessibleTextContentChange::Remove, &change.old);
        }
        reading.replace(next.clone());
        if let Some(change) = &change {
            tell(gtk::AccessibleTextContentChange::Insert, &change.new);
        }
        if last.caret != next.caret || last.editing != next.editing {
            self.update_caret_position();
        }
        if last.selection != next.selection {
            self.update_selection_bound();
        }
        if last.editing != next.editing || last.name != next.name {
            self.update_property(&[
                gtk::accessible::Property::Label(&next.name),
                gtk::accessible::Property::ReadOnly(!next.editing),
            ]);
        }
        if self.has_focus()
            && can_announce(self)
            && let Some(news) = last.news(&next)
        {
            self.announce(news, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    fn place_pins(&self) {
        if !self.imp().pins.borrow().is_empty() {
            self.queue_allocate();
        }
    }

    // --- Recorte --------------------------------------------------------------------------

    /// Empieza a recortar la imagen elegida.
    pub fn start_crop(&self) {
        let picture = engine::read(self.imp().uid.get(), crop::chosen).flatten();
        if let Some(picture) = picture {
            engine::session(|s| s.set_tool(ToolKind::Select));
            self.imp().crop.replace(Some(Crop::new(picture)));
            self.grab_focus();
            self.notify_changed();
        }
    }

    pub fn is_cropping(&self) -> bool {
        self.imp().crop.borrow().as_ref().is_some_and(|c| c.active)
    }

    /// Lo recortado ya está en el documento: solo queda volver a dibujar la diapositiva.
    fn end_crop(&self) {
        if let Some(crop) = self.imp().crop.borrow_mut().as_mut() {
            crop.cancel();
            crop.active = false;
        }
        self.refresh();
    }

    /// Da al recorte en marcha algo del ratón, si lo hay.
    fn with_crop<T>(
        &self,
        x: f64,
        y: f64,
        f: impl FnOnce(&mut Crop, Point, f64) -> T,
    ) -> Option<T> {
        let mut crop = self.imp().crop.borrow_mut();
        let crop = crop.as_mut().filter(|c| c.active)?;
        Some(f(crop, self.to_slide(x, y), 1.0 / self.imp().scale.get()))
    }

    /// Pone el recorte al día con el documento, y pide el dibujo de la imagen entera si falta.
    fn sync_crop(&self) {
        let imp = self.imp();
        if let Some(crop) = imp.crop.borrow_mut().as_mut().filter(|c| c.active) {
            let chosen = engine::read(imp.uid.get(), crop::chosen).flatten();
            match chosen.filter(|p| p.id == crop.picture.id) {
                Some(picture) => crop.update(picture),
                None => crop.active = false,
            }
        }
        let gone = |(frame, _): &(Frame, gdk::Texture)| frame.cropping.is_none();
        if !self.is_cropping() {
            if imp.drawn.borrow().as_ref().is_none_or(gone) {
                imp.crop.take();
            }
            return;
        }
        let scale = imp.scale.get() * f64::from(self.scale_factor());
        let now = engine::read(imp.uid.get(), |d| (d.doc.clone(), d.selection.slide));
        let job = now.and_then(|(doc, slide)| {
            let mut crop = imp.crop.borrow_mut();
            crop.as_mut()?.wanted(&doc, slide, scale)
        });
        if let Some(job) = job {
            let canvas = self.downgrade();
            glib::spawn_future_local(async move {
                let image = drawing::run(Lane::Canvas, job).await;
                let Some(canvas) = canvas.upgrade() else {
                    return;
                };
                if let Some(crop) = canvas.imp().crop.borrow_mut().as_mut()
                    && let Some(texture) = image.and_then(drawing::texture)
                {
                    crop.texture = Some(texture);
                }
                canvas.refresh();
            });
        }
    }

    // --- Dibujo ---------------------------------------------------------------------------

    /// Vuelve a dibujar también lo que va encima de la diapositiva.
    fn redraw(&self) {
        self.imp().above.take();
        self.queue_draw();
    }

    /// Vuelve a dibujar lo que haya cambiado. La imagen anterior sigue a la vista mientras tanto.
    pub fn refresh(&self) {
        self.redraw();
        self.sync_crop();
        let imp = self.imp();
        if imp.busy.get() || self.width() < 1 {
            return;
        }
        // Otro tamaño de diapositiva, también al deshacer, se coloca de nuevo.
        if imp.page.replace(self.slide_size()) != self.slide_size() {
            self.queue_resize();
            return self.place();
        }
        let device = imp.scale.get() * f64::from(self.scale_factor());
        // Hasta que se pueda dibujar aquí la imagen, sigue en la diapositiva.
        let cropping =
            imp.crop.borrow().as_ref().and_then(|crop| {
                (crop.active && crop.texture.is_some()).then_some(crop.picture.id)
            });
        let Some(frame) = engine::read(imp.uid.get(), |d| Frame {
            doc: d.doc.clone(),
            slide: d.selection.slide,
            target: d.selection.target,
            editing: d
                .selection
                .text
                .as_ref()
                .filter(|t| !t.notes)
                .map(|t| t.shape),
            cropping,
            scale: device,
        }) else {
            return;
        };
        if frame.doc.slides.is_empty() && frame.target == Target::Slides {
            imp.drawn.take();
            return;
        }
        let drawn = imp.drawn.borrow();
        let undrawable = imp.undrawable.borrow();
        let last = drawn.as_ref().map(|(drawn, _)| drawn);
        if last.into_iter().chain(&*undrawable).any(|f| f.same(&frame)) {
            return;
        }
        drop((drawn, undrawable));
        imp.busy.set(true);
        let margin = (MARGIN * f64::from(self.scale_factor())).round();
        let corner = CORNER * f64::from(self.scale_factor());
        let job = frame.clone();
        let canvas = self.downgrade();
        glib::spawn_future_local(async move {
            let image = drawing::run(Lane::Canvas, move || {
                let size = job.doc.slide_size;
                let side = |v: f64| (v * job.scale + 2.0 * margin).ceil().max(1.0) as u32;
                let prompt = |text: &str| crate::prompt(text);
                let opts = RenderOpts {
                    scale: job.scale,
                    edit: true,
                    prompt: Some(&prompt),
                    editing_text: job.editing,
                    skip: job.cropping.as_slice(),
                    offset: (margin, margin),
                    size: Some((side(size.width), side(size.height))),
                    threads: drawing::threads(),
                    ..Default::default()
                };
                let mut image = match layouts::place(job.target) {
                    Some(at) => {
                        let doc = layouts::with_prompts(&job.doc, at, job.editing);
                        render_layout(&doc, at.master, at.layout, &opts)
                    }
                    None => render_slide(&job.doc, job.slide, &opts),
                };
                let page = (size.width * job.scale, size.height * job.scale);
                drawing::round_corners(&mut image, margin, page, corner);
                image
            })
            .await;
            let Some(canvas) = canvas.upgrade() else {
                return;
            };
            let imp = canvas.imp();
            imp.busy.set(false);
            match image.and_then(drawing::texture) {
                Some(texture) => {
                    imp.drawn.replace(Some((frame, texture)));
                }
                None => {
                    // Mejor en blanco que con la diapositiva anterior.
                    imp.drawn.take();
                    imp.undrawable.replace(Some(frame));
                }
            }
            canvas.redraw();
            canvas.refresh();
        });
    }

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let (w, h) = self.slide_size();
        let ((ox, oy), k) = (imp.origin.get(), imp.scale.get());
        let page = graphene::Rect::new(ox as f32, oy as f32, (w * k) as f32, (h * k) as f32);
        let round = gsk::RoundedRect::from_rect(page, CORNER as f32);
        let shadow = gdk::RGBA::new(0.0, 0.0, 0.0, 0.18);
        snapshot.append_outset_shadow(&round, &shadow, 0.0, 1.0, 0.0, 5.0);
        if let Some((frame, texture)) = imp.drawn.borrow().as_ref() {
            // Mientras llega el dibujo nuevo, el anterior se estira a la escala actual.
            let ratio = k / frame.scale;
            let margin = (MARGIN * f64::from(self.scale_factor())).round() * ratio;
            snapshot.append_texture(
                texture,
                &graphene::Rect::new(
                    (ox - margin) as f32,
                    (oy - margin) as f32,
                    (f64::from(texture.width()) * ratio) as f32,
                    (f64::from(texture.height()) * ratio) as f32,
                ),
            );
        } else {
            snapshot.push_rounded_clip(&round);
            snapshot.append_color(&gdk::RGBA::WHITE, &page);
            snapshot.pop();
        }
        if let Some(crop) = imp.crop.borrow().as_ref() {
            crop.draw_image(snapshot, (ox, oy), k);
        }
        let style = adw::StyleManager::default();
        if style.is_high_contrast() {
            let edge = self.color();
            snapshot.append_border(&round, &[1.0; 4], &[edge; 4]);
        }
        let accent = style.accent();
        let (width, height) = (self.width(), self.height());
        let seen = (width, height, imp.origin.get(), k, accent);
        let kept = imp.above.borrow().as_ref().is_some_and(|a| a.0 == seen);
        engine::session(|s| {
            let animate = posy_ui::animates(self) && !s.tool.dragging();
            let state = s.documents().iter().find(|d| d.uid == imp.uid.get());
            if !kept || imp.cell.borrow().is_moving() {
                let above = gtk::Snapshot::new();
                let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
                let cr = above.append_cairo(&bounds);
                imp.line.take();
                if let Some(state) = state {
                    let points = s
                        .active()
                        .filter(|d| d.uid == state.uid)
                        .and_then(|d| s.tool.editing_points(d));
                    self.draw_selection(&cr, state, &accent, points);
                    self.draw_cell(&cr, state, &accent, animate);
                    self.draw_text_range(&cr, state, &accent);
                    self.draw_gesture(&cr, &s.tool, &accent);
                    imp.line.replace(self.caret_place(state));
                }
                drop(cr);
                imp.above.replace(above.to_node().map(|node| (seen, node)));
            }
            if let Some((_, node)) = imp.above.borrow().as_ref() {
                snapshot.append_node(node);
            }
            if let Some(crop) = imp.crop.borrow().as_ref() {
                let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
                crop.draw_frame(&snapshot.append_cairo(&bounds), self.to_widget(), &accent);
            }
            self.draw_caret(snapshot, animate);
        });
        self.keep_moving();
    }

    fn draw_selection(
        &self,
        cr: &gtk::cairo::Context,
        st: &DocState,
        accent: &gdk::RGBA,
        points: Option<ShapeId>,
    ) {
        if self.is_cropping() {
            return;
        }
        let view = self.to_widget();
        if layouts::place(st.selection.target).is_some() {
            // Hasta dónde llega cada hueco: su texto no lo dice.
            let gaps = st.shapes().iter().filter(|s| s.ph.is_some() && !s.hidden);
            for gap in gaps.filter(|s| !st.selection.shapes.contains(&s.id)) {
                let x = cmd::xfrm_of(&st.doc, &st.selection, gap);
                let a = view * x.affine();
                let corners = [(0.0, 0.0), (x.w, 0.0), (x.w, x.h), (0.0, x.h)];
                polygon(cr, corners.map(|(px, py)| a * Point::new(px, py)));
                color(cr, accent, 0.55);
                cr.set_line_width(1.0);
                cr.set_dash(&[3.0, 3.0], 0.0);
                let _ = cr.stroke();
                cr.set_dash(&[], 0.0);
            }
        }
        for id in &st.selection.shapes {
            let Some(shape) = st.shape(*id) else { continue };
            let x = cmd::xfrm_of(&st.doc, &st.selection, shape);
            let a = view * x.affine();
            let editing = st
                .selection
                .text
                .as_ref()
                .is_some_and(|t| t.shape == *id && !t.notes);
            if points == Some(*id) {
                for path in cmd::points::slide_vertices(&st.doc, &st.selection, shape) {
                    for vertex in path {
                        handle(cr, view * vertex, accent, false);
                    }
                }
                continue;
            }
            if shape.is_line() {
                handle(cr, a * Point::new(0.0, 0.0), accent, false);
                handle(cr, a * Point::new(x.w, x.h), accent, false);
                continue;
            }
            polygon(
                cr,
                [(0.0, 0.0), (x.w, 0.0), (x.w, x.h), (0.0, x.h)]
                    .map(|(px, py)| a * Point::new(px, py)),
            );
            color(cr, accent, 1.0);
            cr.set_line_width(if editing { 1.0 } else { 1.5 });
            if editing {
                cr.set_dash(&[4.0, 3.0], 0.0);
            }
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);
            if shape.locked || editing || st.selection.shapes.len() > 8 {
                continue;
            }
            let (corners, rotate) = box_handles(&x);
            let (top, rotate) = (view * corners[1], view * rotate);
            color(cr, accent, 1.0);
            cr.move_to(top.x, top.y);
            cr.line_to(rotate.x, rotate.y);
            let _ = cr.stroke();
            handle(cr, rotate, accent, false);
            for corner in corners {
                handle(cr, view * corner, accent, false);
            }
            let geometry = deckcraft_engine::render::shape_geometry(shape, x.w, x.h);
            for adjust in &geometry.handles {
                handle(cr, a * adjust.pos, accent, true);
            }
        }
        // Celdas elegidas de una tabla.
        if let Some((id, a, b)) = st.selection.cells
            && let Some(shape) = st.shape(id)
            && let Some(frame) = cmd::table::table_frame(st, shape)
        {
            color(cr, accent, 0.25);
            for (r, c, rect) in &frame.cells {
                if (a.0.min(b.0)..=a.0.max(b.0)).contains(r)
                    && (a.1.min(b.1)..=a.1.max(b.1)).contains(c)
                {
                    polygon(cr, quad(*rect).map(|p| view * frame.affine * p));
                    let _ = cr.fill();
                }
            }
        }
    }

    /// La celda en la que se escribe.
    fn draw_cell(
        &self,
        cr: &gtk::cairo::Context,
        st: &DocState,
        accent: &gdk::RGBA,
        animate: bool,
    ) {
        let target = st.selection.text.as_ref().and_then(|t| {
            let frame = cmd::table::table_frame(st, st.shape(t.shape)?)?;
            let (_, _, rect) = frame
                .cells
                .iter()
                .find(|(r, c, _)| t.cell == Some((*r, *c)))?;
            let corners = quad(*rect).map(|p| frame.affine * p);
            Some(((st.selection.slide, t.shape), corners))
        });
        let corners = self.imp().cell.borrow_mut().go(target, self.now(), animate);
        if let Some(corners) = corners {
            let view = self.to_widget();
            polygon(cr, corners.map(|p| view * p));
            color(cr, accent, 1.0);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        }
    }

    fn draw_text_range(&self, cr: &gtk::cairo::Context, st: &DocState, accent: &gdk::RGBA) {
        let target = st.selection.text.as_ref();
        let Some(target) = target.filter(|t| !t.notes && t.is_range()) else {
            return;
        };
        let Some((layout, transform)) = text::text_frame(st, target) else {
            return;
        };
        let view = self.to_widget();
        let (a, b) = target.ordered();
        let pos = |p: (usize, usize)| Pos { para: p.0, ch: p.1 };
        color(cr, accent, 0.3);
        for rect in layout.selection_rects(pos(a), pos(b)) {
            polygon(cr, quad(rect).map(|p| view * transform * p));
            let _ = cr.fill();
        }
    }

    /// Dónde va el cursor, si se está escribiendo.
    fn caret_place(&self, st: &DocState) -> Option<(Place, [Point; 2])> {
        let target = st.selection.text.as_ref();
        let target = target.filter(|t| !t.notes && !t.is_range() && self.has_focus())?;
        let (top, bottom) = text::caret_line(st, target)?;
        Some(((st.selection.slide, target.shape), [top, bottom]))
    }

    /// El cursor va aparte y ocupa solo su sitio: al parpadear no se vuelve a pintar el lienzo.
    fn draw_caret(&self, snapshot: &gtk::Snapshot, animate: bool) {
        let line = *self.imp().line.borrow();
        let line = self.imp().caret.borrow_mut().go(line, self.now(), animate);
        self.imp().shown.set(line.is_some());
        let Some(line) = line else { return };
        let view = self.to_widget();
        let [top, bottom] = line.map(|p| view * p);
        let (left, right) = (top.x.min(bottom.x) - 3.0, top.x.max(bottom.x) + 3.0);
        let (up, down) = (top.y.min(bottom.y) - 3.0, top.y.max(bottom.y) + 3.0);
        let (x, y) = (left.floor(), up.floor());
        let (w, h) = (right.ceil() - x, down.ceil() - y);
        let bounds = graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
        let cr = snapshot.append_cairo(&bounds);
        let opacity = self.caret_opacity();
        // Con un borde claro se ve también sobre un fondo oscuro.
        for (width, shade) in [(3.0, 1.0), (1.5, 0.0)] {
            let strength = if shade > 0.5 { 0.6 } else { 1.0 };
            cr.set_source_rgba(shade, shade, shade, strength * opacity);
            cr.set_line_width(width);
            cr.move_to(top.x, top.y);
            cr.line_to(bottom.x, bottom.y);
            let _ = cr.stroke();
        }
    }

    fn draw_gesture(
        &self,
        cr: &gtk::cairo::Context,
        tool: &deckcraft_engine::tools::ToolState,
        accent: &gdk::RGBA,
    ) {
        let view = self.to_widget();
        cr.set_line_width(1.0);
        for guide in &tool.guides {
            let (a, b) = if guide.vertical {
                (
                    Point::new(guide.pos, guide.from),
                    Point::new(guide.pos, guide.to),
                )
            } else {
                (
                    Point::new(guide.from, guide.pos),
                    Point::new(guide.to, guide.pos),
                )
            };
            let (a, b) = (view * a, view * b);
            color(cr, accent, 0.9);
            cr.move_to(a.x, a.y);
            cr.line_to(b.x, b.y);
            let _ = cr.stroke();
        }
        if let Some(rect) = tool.marquee {
            polygon(cr, quad(rect).map(|p| view * p));
            color(cr, accent, 0.15);
            let _ = cr.fill_preserve();
            color(cr, accent, 0.9);
            let _ = cr.stroke();
        }
        if let Some(x) = &tool.preview {
            let a = view * x.affine();
            let line = matches!(&tool.kind, ToolKind::Shape { preset } if deckcraft_engine::geom::preset::is_line_like(preset));
            color(cr, accent, 1.0);
            if line {
                let (from, to) = (a * Point::new(0.0, 0.0), a * Point::new(x.w, x.h));
                cr.move_to(from.x, from.y);
                cr.line_to(to.x, to.y);
            } else {
                polygon(
                    cr,
                    [(0.0, 0.0), (x.w, 0.0), (x.w, x.h), (0.0, x.h)]
                        .map(|(px, py)| a * Point::new(px, py)),
                );
            }
            let _ = cr.stroke();
        }
        for site in &tool.sites {
            handle(cr, view * *site, accent, false);
        }
    }

    // --- Ratón ----------------------------------------------------------------------------

    fn send(&self, kind: PointerKind, x: f64, y: f64, state: gdk::ModifierType) {
        let p = self.to_slide(x, y);
        let event = PointerEvent {
            kind,
            x: p.x,
            y: p.y,
            mods: mods(state, keys::COMMAND),
            tol: 4.0 / self.imp().scale.get(),
            pressure: None,
        };
        let result = engine::with(self.imp().uid.get(), |s| {
            s.ui_requests.clear();
            let drawing = kind == PointerKind::Up && matches!(s.tool.kind, ToolKind::Shape { .. });
            let result = s.pointer(event).map_err(|e| e.to_string());
            if drawing && result.is_ok() {
                center_new_shape(s);
            }
            result
        });
        if let Err(error) = result {
            self.fail(&error);
        }
    }

    fn connect_pointer(&self) {
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |gesture, x, y| {
                // Pulsar la marca de un comentario no cambia lo elegido.
                let at = canvas.pick(x, y, gtk::PickFlags::DEFAULT);
                if at.is_some_and(|widget| widget != canvas) {
                    gesture.set_state(gtk::EventSequenceState::Denied);
                    return;
                }
                canvas.grab_focus();
                let imp = canvas.imp();
                match canvas.with_crop(x, y, Crop::press) {
                    Some(true) => return canvas.show_cursor(),
                    // Pulsar fuera de la imagen termina el recorte.
                    Some(false) => canvas.end_crop(),
                    None => {}
                }
                let time = gesture.current_event_time();
                let (last, lx, ly, count) = imp.click.get();
                let limit = canvas.settings().gtk_double_click_time() as u32;
                let near = (x - lx).hypot(y - ly) < 6.0;
                let count = if near && time.wrapping_sub(last) < limit {
                    count % 3 + 1
                } else {
                    1
                };
                imp.click.set((time, x, y, count));
                canvas.send(PointerKind::Down, x, y, gesture.current_event_state());
                canvas.wake_caret();
                canvas.notify_changed();
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |gesture, dx, dy| {
                let Some((x, y)) = gesture.start_point() else {
                    return;
                };
                if canvas.is_cropping() {
                    let keep = gesture
                        .current_event_state()
                        .contains(gdk::ModifierType::SHIFT_MASK);
                    canvas.with_crop(x + dx, y + dy, |crop, p, _| crop.pull(p, keep));
                    canvas.queue_draw();
                    return;
                }
                canvas.send(
                    PointerKind::Drag,
                    x + dx,
                    y + dy,
                    gesture.current_event_state(),
                );
                // Un cuadro de texto enseña el cursor de escribir hasta que se arrastra.
                if dx.hypot(dy) > 3.0 && canvas.is_moving() {
                    canvas.set_cursor_from_name(Some("move"));
                }
                canvas.refresh();
                canvas.place_pins();
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |gesture, dx, dy| {
                let Some((x, y)) = gesture.start_point() else {
                    return;
                };
                let state = gesture.current_event_state();
                if canvas.is_cropping() {
                    return canvas.drop_crop(x + dx, y + dy);
                }
                canvas.send(PointerKind::Up, x + dx, y + dy, state);
                match canvas.imp().click.get().3 {
                    // Como en otros programas de presentaciones, dos clics en una imagen la recortan.
                    2 if canvas.is_on_picture(x + dx, y + dy) => return canvas.start_crop(),
                    2 => canvas.send(PointerKind::DoubleClick, x + dx, y + dy, state),
                    3 => canvas.send(PointerKind::TripleClick, x + dx, y + dy, state),
                    _ => {}
                }
                canvas.notify_changed();
            }
        ));
        drag.connect_cancel(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |_, _| {
                if let Some(crop) = canvas.imp().crop.borrow_mut().as_mut() {
                    crop.cancel();
                }
                engine::with(canvas.imp().uid.get(), |s| s.cancel_drag());
                canvas.notify_changed();
            }
        ));
        self.add_controller(drag);

        let secondary = gtk::GestureClick::new();
        secondary.set_button(gdk::BUTTON_SECONDARY);
        secondary.connect_pressed(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                canvas.grab_focus();
                canvas.end_crop();
                canvas.send(
                    PointerKind::ContextClick,
                    x,
                    y,
                    gesture.current_event_state(),
                );
                canvas.notify_changed();
                let context = canvas.imp().context.borrow().clone();
                if let Some(f) = context {
                    f(x, y);
                }
            }
        ));
        self.add_controller(secondary);

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |controller, x, y| {
                let imp = canvas.imp();
                imp.pointer.set((x, y));
                if engine::session(|s| s.tool.dragging()) {
                    return;
                }
                if canvas.is_cropping() {
                    return canvas.show_cursor();
                }
                canvas.send(PointerKind::Move, x, y, controller.current_event_state());
                canvas.set_cursor_from_name(Some(canvas.cursor_name()));
                if engine::session(|s| !s.tool.sites.is_empty()) {
                    canvas.redraw();
                }
            }
        ));
        self.add_controller(motion);

        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let carry = Cell::new(0.0);
        wheel.connect_scroll(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, _, dy| {
                if !controller.current_event_state().contains(keys::COMMAND) {
                    return glib::Propagation::Proceed;
                }
                let total = carry.get() + dy;
                if total.abs() >= 1.0 {
                    canvas.step_zoom(total < 0.0);
                    canvas.notify_changed();
                    carry.set(0.0);
                } else {
                    carry.set(total);
                }
                glib::Propagation::Stop
            }
        ));
        self.add_controller(wheel);
    }

    /// Al soltar, lo recortado pasa al documento.
    fn drop_crop(&self, x: f64, y: f64) {
        self.imp().pointer.set((x, y));
        let imp = self.imp();
        if let Some(crop) = imp.crop.borrow_mut().as_mut()
            && crop.release()
        {
            crop.apply(imp.uid.get());
        }
        self.show_cursor();
        self.notify_changed();
    }

    fn is_on_picture(&self, x: f64, y: f64) -> bool {
        let p = self.to_slide(x, y);
        let picture = engine::read(self.imp().uid.get(), crop::chosen).flatten();
        picture.is_some_and(|picture| picture.contains(p))
    }

    fn show_cursor(&self) {
        let (x, y) = self.imp().pointer.get();
        let name = self.with_crop(x, y, |crop, p, pixel| crop.cursor(p, pixel));
        self.set_cursor_from_name(Some(name.unwrap_or_else(|| self.cursor_name())));
    }

    /// ¿Se está arrastrando un objeto entero, y no eligiendo texto?
    fn is_moving(&self) -> bool {
        engine::session(|s| {
            matches!(s.tool.hover, Some(Hit::Shape { .. } | Hit::Frame { .. }))
                && s.tool.dragging()
                && s.active()
                    .is_some_and(|d| d.selection.text.is_none() && !d.selection.shapes.is_empty())
        })
    }

    fn cursor_name(&self) -> &'static str {
        let (x, y) = self.imp().pointer.get();
        let (p, tol) = (self.to_slide(x, y), 4.0 / self.imp().scale.get());
        engine::session(|s| match (&s.tool.kind, &s.tool.hover) {
            (ToolKind::Shape { .. } | ToolKind::Ink { .. }, _) => "crosshair",
            (ToolKind::TextBox, _) => "text",
            (_, Some(Hit::Resize { id, handle })) => {
                let turn = s
                    .active()
                    .and_then(|d| {
                        d.shape(*id)
                            .map(|sh| cmd::xfrm_of(&d.doc, &d.selection, sh).rot)
                    })
                    .unwrap_or(0.0);
                let step = (turn / 45.0).round() as i64;
                ["nwse-resize", "ns-resize", "nesw-resize", "ew-resize"]
                    [(i64::from(*handle) + step).rem_euclid(4) as usize]
            }
            (_, Some(Hit::Rotate { .. })) => "alias",
            (_, Some(Hit::TableColumn { .. })) => "col-resize",
            (_, Some(Hit::TableRow { .. })) => "row-resize",
            (_, Some(Hit::Adjust { .. } | Hit::Warp { .. } | Hit::LineEnd { .. })) => "pointer",
            (_, Some(Hit::Vertex { .. } | Hit::Handle { .. })) => "pointer",
            (_, Some(Hit::Shape { id, text: true })) if writes(s, *id, p, tol) => "text",
            (_, Some(Hit::Shape { .. } | Hit::Frame { .. })) => "move",
            _ => "default",
        })
    }

    /// El motor apunta un paso de deshacer por cada letra: aquí se juntan las de una palabra.
    fn join_typing(&self, session: &mut Session, text: &str) {
        let Some(doc) = session.active_mut() else {
            return;
        };
        let last = self.imp().typed.take();
        let steps = &mut doc.history.undo;
        if let ([.., before, new], Some((place, space))) = (steps.as_slice(), last)
            && before.label == "Type Text"
            && new.label == "Type Text"
            && new.selection == place
            && !(space && !text.starts_with(char::is_whitespace))
        {
            steps.pop();
        }
        let space = text.ends_with(char::is_whitespace);
        self.imp()
            .typed
            .replace(Some((doc.selection.clone(), space)));
    }

    // --- Teclado --------------------------------------------------------------------------

    fn connect_keyboard(&self) {
        let input = gtk::IMMulticontext::new();
        input.set_client_widget(Some(self));
        input.connect_commit(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |_, text| {
                let result = engine::with(canvas.imp().uid.get(), |s| {
                    let table = s
                        .active()
                        .filter(|d| d.selection.text.is_none())
                        .and_then(|d| {
                            let id = *d.selection.shapes.first()?;
                            matches!(d.shape(id)?.kind, ShapeKind::Table(_)).then_some(id)
                        });
                    if let Some(id) = table {
                        let _ =
                            s.execute("text.edit", &serde_json::json!({"id": id, "cell": [0, 0]}));
                    }
                    let composing = s.active().is_some_and(|d| d.composition.is_some());
                    let result = if composing {
                        s.commit_text(text)
                    } else {
                        s.type_text(text)
                    };
                    canvas.join_typing(s, text);
                    result.map_err(|e| e.to_string())
                });
                if let Err(error) = result {
                    canvas.fail(&error);
                }
                canvas.wake_caret();
                canvas.notify_changed();
            }
        ));
        input.connect_preedit_changed(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |input| {
                let (text, _, _) = input.preedit_string();
                engine::with(canvas.imp().uid.get(), |s| {
                    let composing = s.active().is_some_and(|d| d.composition.is_some());
                    if composing || !text.is_empty() {
                        let _ = s.compose_text(&text, None);
                    }
                });
                canvas.notify_changed();
            }
        ));

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            #[weak]
            input,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, key, _, state| {
                let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
                if key == gdk::Key::Menu || (key == gdk::Key::F10 && shift) {
                    canvas.menu_by_keyboard();
                    return glib::Propagation::Stop;
                }
                let typing = engine::read(canvas.imp().uid.get(), |d| {
                    d.selection.text.is_some() || d.selection.shapes.len() == 1
                });
                if typing == Some(true)
                    && !canvas.is_cropping()
                    && let Some(event) = controller.current_event()
                    && input.filter_keypress(event)
                {
                    return glib::Propagation::Stop;
                }
                canvas.press(key, state)
            }
        ));
        self.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            #[weak]
            input,
            move |_| {
                input.focus_in();
                canvas.wake_caret();
            }
        ));
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            #[weak]
            input,
            move |_| {
                input.focus_out();
                canvas.redraw();
            }
        ));
        self.add_controller(focus);
        self.imp().input.replace(Some(input));
    }

    fn press(&self, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        let name = match key {
            gdk::Key::Return | gdk::Key::KP_Enter => "Enter".into(),
            gdk::Key::Escape => "Escape".into(),
            gdk::Key::BackSpace => "Backspace".into(),
            gdk::Key::Delete | gdk::Key::KP_Delete => "Delete".into(),
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab => "Tab".into(),
            gdk::Key::Left | gdk::Key::KP_Left => "Left".into(),
            gdk::Key::Right | gdk::Key::KP_Right => "Right".into(),
            gdk::Key::Up | gdk::Key::KP_Up => "Up".into(),
            gdk::Key::Down | gdk::Key::KP_Down => "Down".into(),
            gdk::Key::Home | gdk::Key::KP_Home => "Home".into(),
            gdk::Key::End | gdk::Key::KP_End => "End".into(),
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => "PageUp".into(),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => "PageDown".into(),
            gdk::Key::F2 => "F2".into(),
            _ => match key.to_unicode() {
                Some(c) if !c.is_control() => c.to_string(),
                _ => return glib::Propagation::Proceed,
            },
        };
        if self.is_cropping() && matches!(&*name, "Enter" | "Escape") {
            self.end_crop();
            self.show_cursor();
            return glib::Propagation::Stop;
        }
        let letter = name.chars().count() == 1;
        let writes = keys::writes(state);
        // `state` y no `text`: el motor ya mueve el cursor como en cada sistema.
        let state = keys::state(key, state);
        let mut mods = mods(state, gdk::ModifierType::CONTROL_MASK);
        if letter && writes {
            // En Mac, Opción sirve para escribir.
            mods.alt = false;
        } else if letter && !mods.cmd && !mods.alt {
            return glib::Propagation::Proceed;
        }
        // Los atajos con Ctrl de Petal son acciones de la ventana. Del motor solo se usan aquí
        // los de texto y objetos, no los que abren sus propios diálogos.
        let mut switch = None;
        if (mods.cmd || mods.alt) && letter {
            let token = deckcraft_engine::keys::key_token(&name);
            let found = deckcraft_engine::command_specs().iter().find(|c| {
                c.shortcut
                    .is_some_and(|s| deckcraft_engine::keys::shortcut_matches(s, &token, mods))
            });
            let known = ["format.", "arrange.", "edit."];
            let excluded = ["format.fontDialog", "format.painter", "format.painterApply"];
            if !found.is_some_and(|c| {
                known.iter().any(|k| c.id.starts_with(k)) && !excluded.contains(&c.id)
            }) {
                return glib::Propagation::Proceed;
            }
            switch = found.and_then(|c| match c.id {
                "format.bold" => Some(("bold", t!("Bold"))),
                "format.italic" => Some(("italic", t!("Italic"))),
                "format.underline" => Some(("underline", t!("Underline"))),
                _ => None,
            });
        }
        let tool = engine::session(|s| s.tool.kind != ToolKind::Select);
        if tool && name == "Escape" {
            engine::session(|s| s.set_tool(ToolKind::Select));
            self.notify_changed();
            return glib::Propagation::Stop;
        }
        let uid = self.imp().uid.get();
        let writing = engine::read(uid, |d| d.selection.text.is_some()) == Some(true);
        // Sin nada elegido, el motor pasaría con estas teclas a otra diapositiva, o haría una nueva.
        let page = name.starts_with("Page");
        let free = engine::read(uid, |d| d.selection.shapes.is_empty()) == Some(true);
        if !writing && (page || free && !mods.cmd) && layouts::is_open(uid) {
            let moved = match &*name {
                "PageDown" | "Down" | "Right" => Some(layouts::Step::Next),
                "PageUp" | "Up" | "Left" => Some(layouts::Step::Previous),
                "Home" => Some(layouts::Step::First),
                "End" => Some(layouts::Step::Last),
                "Enter" => return glib::Propagation::Stop,
                _ => None,
            };
            if let Some(to) = moved {
                layouts::step(uid, to);
                self.notify_changed();
                return glib::Propagation::Stop;
            }
        }
        let result = layouts::keep_places(uid, || {
            engine::with(uid, |s| {
                s.ui_requests.clear();
                s.key(&name, mods).map_err(|e| e.to_string())
            })
        });
        self.wake_caret();
        match result {
            Ok(value) => {
                self.notify_changed();
                if value["handled"].as_bool() == Some(true) {
                    if let Some((key, name)) = switch {
                        self.announce_switch(key, name);
                    }
                    return glib::Propagation::Stop;
                }
            }
            Err(error) => self.fail(&error),
        }
        glib::Propagation::Proceed
    }

    /// Dice al lector de pantalla si la negrita, la cursiva o el subrayado quedan puestos.
    fn announce_switch(&self, key: &str, name: &str) {
        let uid = self.imp().uid.get();
        // El motor también se lo pone al texto de una imagen o de un gráfico, que no se ve.
        let unseen = engine::read(uid, |d| {
            let shape = d.selection.shapes.first().and_then(|id| d.shape(*id));
            matches!(
                shape.map(|s| &s.kind),
                Some(ShapeKind::Picture { .. } | ShapeKind::Chart(_))
            )
        });
        if unseen != Some(false) {
            return;
        }
        let on = engine::run(uid, "format.state", serde_json::json!({}))
            .is_ok_and(|state| state[key] == true);
        let text = if on {
            t!("{name}: on")
        } else {
            t!("{name}: off")
        };
        posy_ui::access::announce(self, &text.replace("{name}", name));
    }

    /// El cursor de texto se ve entero tras cada pulsación y luego parpadea.
    fn wake_caret(&self) {
        self.imp().blink.set(None);
        self.place_input();
        self.redraw();
    }

    fn now(&self) -> i64 {
        self.frame_clock().map_or(0, |c| c.frame_time())
    }

    /// Cuánto lleva parpadeando el cursor, si el escritorio lo pide y no ha pasado su límite.
    fn blinking(&self) -> Option<i64> {
        let settings = self.settings();
        let start = self.imp().blink.get().unwrap_or_else(|| self.now());
        self.imp().blink.set(Some(start));
        let since = self.now() - start;
        let limit = i64::from(settings.gtk_cursor_blink_timeout()) * 1_000_000;
        (self.imp().shown.get()
            && settings.is_gtk_cursor_blink()
            && settings.is_gtk_enable_animations()
            && (limit <= 0 || since < limit))
            .then_some(since)
    }

    fn caret_opacity(&self) -> f64 {
        let period = i64::from(self.settings().gtk_cursor_blink_time()) * 1000;
        self.blinking()
            .map_or(1.0, |since| motion::blink(since, period))
    }

    /// Sigue el reloj de la pantalla mientras algo se mueva o parpadee, y solo dibuja si cambia.
    fn keep_moving(&self) {
        let moving = |imp: &Inner| imp.caret.borrow().is_moving() || imp.cell.borrow().is_moving();
        if !(moving(self.imp()) || self.blinking().is_some()) || self.imp().ticking.replace(true) {
            return;
        }
        let last = Cell::new(self.caret_opacity());
        self.add_tick_callback(move |canvas, _| {
            let opacity = canvas.caret_opacity();
            let moving = moving(canvas.imp());
            if moving || last.replace(opacity) != opacity {
                canvas.queue_draw();
            }
            if moving || canvas.blinking().is_some() {
                return glib::ControlFlow::Continue;
            }
            canvas.imp().ticking.set(false);
            glib::ControlFlow::Break
        });
    }

    /// Dice al método de entrada dónde está el cursor.
    fn place_input(&self) {
        let view = self.to_widget();
        let line = engine::read(self.imp().uid.get(), |d| {
            text::caret_line(d, d.selection.text.as_ref().filter(|t| !t.notes)?)
        });
        if let Some(Some((top, bottom))) = line
            && let Some(input) = self.imp().input.borrow().as_ref()
        {
            let (top, bottom) = (view * top, view * bottom);
            input.set_cursor_location(&gdk::Rectangle::new(
                top.x as i32,
                top.y as i32,
                1,
                (bottom.y - top.y).max(1.0) as i32,
            ));
        }
    }
}

/// Las formas nuevas llevan el texto centrado, como en PowerPoint. El motor solo lo hace si la
/// forma nace con texto. Se quita el paso de historial de más: deshacer quita la forma entera.
fn center_new_shape(s: &mut deckcraft_engine::Session) {
    let steps = |s: &deckcraft_engine::Session| s.active().map_or(0, |d| d.history.undo.len());
    let before = steps(s);
    let new = s.active().is_some_and(|d| {
        d.selection.shapes.len() == 1
            && d.shape(d.selection.shapes[0])
                .and_then(|sh| sh.text.as_ref())
                .is_some_and(|t| t.text().is_empty())
    });
    if new
        && s.execute("format.align", &serde_json::json!({"align": "center"}))
            .is_ok()
        && steps(s) == before + 1
        && let Ok(doc) = s.doc_mut()
    {
        doc.history.undo.pop();
    }
}

trait Accent {
    fn accent(&self) -> gdk::RGBA;
}
impl Accent for adw::StyleManager {
    /// El azul de Adwaita; libadwaita 1.5 aún no deja leer el color de acento elegido.
    fn accent(&self) -> gdk::RGBA {
        gdk::RGBA::new(0.208, 0.518, 0.894, 1.0)
    }
}

fn color(cr: &gtk::cairo::Context, c: &gdk::RGBA, alpha: f64) {
    cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
}

fn quad(r: Rect) -> [Point; 4] {
    [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| Point::new(x, y))
}

fn polygon(cr: &gtk::cairo::Context, points: [Point; 4]) {
    cr.new_path();
    for p in points {
        cr.line_to(p.x, p.y);
    }
    cr.close_path();
}

fn handle(cr: &gtk::cairo::Context, at: Point, accent: &gdk::RGBA, filled: bool) {
    cr.new_path();
    cr.arc(at.x, at.y, 4.5, 0.0, std::f64::consts::TAU);
    if filled {
        color(cr, accent, 1.0);
    } else {
        cr.set_source_rgb(1.0, 1.0, 1.0);
    }
    let _ = cr.fill_preserve();
    if filled {
        cr.set_source_rgb(1.0, 1.0, 1.0);
    } else {
        color(cr, accent, 1.0);
    }
    cr.set_line_width(1.5);
    let _ = cr.stroke();
}

#[cfg(test)]
impl Canvas {
    /// Se ve la presentación como está ahora.
    pub fn settled(&self) -> bool {
        let imp = self.imp();
        let now = engine::read(imp.uid.get(), |d| (d.doc.clone(), d.selection.slide));
        !imp.busy.get()
            && now.is_some_and(|(doc, slide)| {
                let drawn = imp.drawn.borrow();
                doc.slides.is_empty()
                    || drawn
                        .as_ref()
                        .is_some_and(|(f, _)| f.slide == slide && Arc::ptr_eq(&f.doc, &doc))
            })
    }

    /// El centro de un objeto, en puntos del lienzo, si está a la vista.
    pub fn center(&self, id: u32) -> Option<(f64, f64)> {
        let place = engine::read(self.imp().uid.get(), |d| {
            let shape = d.shape(ShapeId(id))?;
            let x = cmd::xfrm_of(&d.doc, &d.selection, shape);
            Some(x.affine() * Point::new(x.w / 2.0, x.h / 2.0))
        })??;
        let at = self.to_widget() * place;
        let inside = at.x > 0.0
            && at.y > 0.0
            && at.x < f64::from(self.width())
            && at.y < f64::from(self.height());
        inside.then_some((at.x, at.y))
    }
}
