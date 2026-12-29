//! La presentación a pantalla completa. El orden, los pasos y las animaciones los lleva
//! `deckcraft-anim`; aquí se dibuja cada fotograma y se atienden el teclado y el ratón.
mod presenter;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use adw::subclass::prelude::*;
use deckcraft_anim::{
    Click, Layer, ShowAction, ShowState, Source, Timeline, transition_frame, uses_slide_parts,
};
use deckcraft_engine::{
    geom::Point,
    model::{Presentation, ShapeId},
    render::{
        Image, ParaState, Placed, RenderOpts, ShapeState, SlidePart, SlideParts,
        composite_transition, place_slide, render_slide, render_slide_part, render_transition,
    },
};
use gtk::{gdk, glib, graphene, prelude::*};
use presenter::Presenter;

use crate::{
    drawing::{self, Lane},
    hits::{self, Pick, Triggers},
    t,
};

/// Ancho de los fotogramas que hay que componer punto a punto (Transformación, giros).
const COMPOSED: f64 = 960.0;
/// No se espera a ninguna diapositiva.
const LOADED: usize = usize::MAX;

struct Transition {
    from: Option<usize>,
    kind: String,
    option: String,
    /// Al retroceder se deshace la transición con la que entró la diapositiva que se deja.
    reverse: bool,
    seconds: f64,
    start: Option<f64>,
    old: Option<gdk::Texture>,
    parts: [Option<gdk::Texture>; 4],
    composed: Option<(Option<Image>, Image, Option<SlideParts>)>,
}

#[derive(Clone, Default)]
enum Picture {
    #[default]
    Black,
    /// Imágenes a toda la diapositiva, una sobre otra.
    Stack(Vec<gdk::Texture>),
    /// Las capas de una transición: textura, origen, destino y opacidad.
    Layers(Vec<(Option<gdk::Texture>, Layer)>),
}

#[derive(Default)]
pub struct Inner {
    picture: RefCell<Picture>,
    ratio: Cell<f64>,
}

#[glib::object_subclass]
impl ObjectSubclass for Inner {
    const NAME: &'static str = "PetalStage";
    type Type = Stage;
    type ParentType = gtk::Widget;
}
impl ObjectImpl for Inner {}
impl WidgetImpl for Inner {
    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        let widget = self.obj();
        let full = graphene::Rect::new(0.0, 0.0, widget.width() as f32, widget.height() as f32);
        snapshot.append_color(&gdk::RGBA::BLACK, &full);
        let page = widget.page();
        let (x, y, w, h) = (page.x(), page.y(), page.width(), page.height());
        match &*self.picture.borrow() {
            Picture::Black => {}
            Picture::Stack(textures) => {
                for texture in textures {
                    snapshot.append_texture(texture, &page);
                }
            }
            Picture::Layers(layers) => {
                snapshot.push_clip(&page);
                for (texture, layer) in layers {
                    let (a, b) = (layer.quad[0], layer.quad[2]);
                    let target = graphene::Rect::new(
                        x + a[0] as f32 * w,
                        y + a[1] as f32 * h,
                        (b[0] - a[0]) as f32 * w,
                        (b[1] - a[1]) as f32 * h,
                    );
                    if target.width() <= 0.0 || target.height() <= 0.0 {
                        continue;
                    }
                    snapshot.push_opacity(layer.alpha * layer.fade[0]);
                    match texture {
                        Some(texture) => {
                            let (u, v) = (layer.uv[0], layer.uv[2]);
                            let (uw, uh) = (
                                (v[0] - u[0]).max(1e-6) as f32,
                                (v[1] - u[1]).max(1e-6) as f32,
                            );
                            let (sw, sh) = (target.width() / uw, target.height() / uh);
                            snapshot.push_clip(&target);
                            snapshot.append_texture(
                                texture,
                                &graphene::Rect::new(
                                    target.x() - u[0] as f32 * sw,
                                    target.y() - u[1] as f32 * sh,
                                    sw,
                                    sh,
                                ),
                            );
                            snapshot.pop();
                        }
                        None => {
                            let c = if layer.source == Source::White {
                                gdk::RGBA::WHITE
                            } else {
                                gdk::RGBA::BLACK
                            };
                            snapshot.append_color(&c, &target);
                        }
                    }
                    snapshot.pop();
                }
                snapshot.pop();
            }
        }
    }
}

glib::wrapper! {
    pub struct Stage(ObjectSubclass<Inner>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Stage {
    fn new(ratio: f64) -> Self {
        let stage: Self = glib::Object::new();
        stage.imp().ratio.set(ratio);
        stage
    }

    fn picture(&self) -> Picture {
        self.imp().picture.borrow().clone()
    }

    fn set_picture(&self, picture: Picture) {
        self.imp().picture.replace(picture);
        self.queue_draw();
    }

    /// Los puntos de ancho con que hay que dibujar la diapositiva.
    fn pixels(&self) -> u32 {
        (f64::from(self.page().width()) * f64::from(self.scale_factor()))
            .round()
            .max(1.0) as u32
    }

    /// Dónde queda la diapositiva dentro de la pantalla.
    fn page(&self) -> graphene::Rect {
        let (w, h) = (f64::from(self.width()), f64::from(self.height()));
        let ratio = self.imp().ratio.get().max(0.01);
        let width = w.min(h * ratio);
        let height = width / ratio;
        graphene::Rect::new(
            ((w - width) / 2.0) as f32,
            ((h - height) / 2.0) as f32,
            width as f32,
            height as f32,
        )
    }
}

pub struct Show {
    window: gtk::Window,
    stage: Stage,
    ending: gtk::Label,
    doc: Arc<Presentation>,
    state: RefCell<ShowState>,
    timeline: RefCell<Timeline>,
    placed: RefCell<Placed>,
    transition: RefCell<Option<Transition>>,
    settled: RefCell<Option<((usize, usize, u32), gdk::Texture)>>,
    ready: RefCell<Option<((usize, usize, u32), gdk::Texture)>>,
    backdrop: RefCell<Option<((usize, u32), gdk::Texture)>>,
    /// La diapositiva a la que se va, mientras se leen sus imágenes. Entretanto se ve la anterior.
    loading: Arc<AtomicUsize>,
    /// El ancho con que se leyeron: el motor las recuerda a cada tamaño.
    width: Cell<u32>,
    step_start: Cell<f64>,
    idle_since: Cell<f64>,
    blank: Cell<bool>,
    last: Cell<Option<usize>>,
    moved: Cell<(f64, f64, f64)>,
    presenter: RefCell<Option<Rc<Presenter>>>,
    /// Cuándo se empezó a contar el tiempo del orador.
    began: Cell<f64>,
    swapped: Cell<bool>,
    /// Cómo estaban las pantallas al repartirlas.
    arranged: RefCell<Vec<gdk::Rectangle>>,
}

/// Empieza a presentar. `done` avisa de que se ha terminado.
pub fn start(
    parent: &impl IsA<gtk::Window>,
    doc: Arc<Presentation>,
    from: Option<usize>,
    done: impl Fn() + 'static,
) {
    let state = match from {
        Some(i) => ShowState::start_at(&doc, i),
        None => ShowState::new(&doc),
    };
    if state.ended {
        return;
    }
    let stage = Stage::new(doc.slide_size.width / doc.slide_size.height.max(1.0));
    stage.set_focusable(true);
    let ending = gtk::Label::new(Some(t!("End of the presentation. Click to exit.")));
    ending.add_css_class("show-end");
    ending.set_valign(gtk::Align::Start);
    ending.set_margin_top(24);
    ending.set_visible(false);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stage));
    overlay.add_overlay(&ending);
    let window = gtk::Window::builder()
        .title(t!("Presentation"))
        .transient_for(parent)
        .modal(true)
        .child(&overlay)
        .build();
    window.add_css_class("show-window");
    let show = Rc::new(Show {
        window: window.clone(),
        stage,
        ending,
        doc,
        state: RefCell::new(state),
        timeline: RefCell::default(),
        placed: RefCell::default(),
        transition: RefCell::default(),
        settled: RefCell::default(),
        ready: RefCell::default(),
        backdrop: RefCell::default(),
        loading: Arc::new(AtomicUsize::new(LOADED)),
        width: Cell::new(0),
        step_start: Cell::new(0.0),
        idle_since: Cell::new(0.0),
        blank: Cell::new(false),
        last: Cell::new(None),
        moved: Cell::new((0.0, 0.0, 0.0)),
        presenter: RefCell::default(),
        began: Cell::new(now()),
        swapped: Cell::new(false),
        arranged: RefCell::default(),
    });
    let awake = parent.application().and_then(|app| {
        let cookie = app.inhibit(
            Some(&window),
            gtk::ApplicationInhibitFlags::IDLE,
            Some(t!("Presentation")),
        );
        (cookie > 0).then_some((app, cookie))
    });
    show.connect_input(&show.window, &show.stage);
    show.enter(show.state.borrow().slide, None, now());
    // El reloj de los fotogramas es el dueño de la presentación mientras la ventana existe.
    let clock = show.clone();
    let ticking = show.stage.add_tick_callback(move |_, _| {
        clock.tick(now());
        glib::ControlFlow::Continue
    });
    // Se puede conectar, quitar o duplicar una pantalla a media presentación. GDK lo cuenta con
    // varias señales y en momentos distintos: es más seguro mirar cómo han quedado.
    let weak = Rc::downgrade(&show);
    glib::timeout_add_local(Duration::from_millis(500), move || {
        let Some(show) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if show.places() != *show.arranged.borrow() {
            show.arrange();
        }
        glib::ControlFlow::Continue
    });
    let weak = Rc::downgrade(&show);
    let ticking = Cell::new(Some(ticking));
    window.connect_close_request(move |_| {
        if let Some(presenter) = weak.upgrade().and_then(|show| show.presenter.take()) {
            presenter.window.destroy();
        }
        // El reloj y el lienzo se retienen el uno al otro: sin esto no se liberaría nada.
        if let Some(ticking) = ticking.take() {
            ticking.remove();
        }
        if let Some((app, cookie)) = &awake {
            app.uninhibit(*cookie);
        }
        done();
        glib::Propagation::Proceed
    });
    window.set_default_size(960, 540);
    show.arrange();
}

fn now() -> f64 {
    glib::monotonic_time() as f64 / 1e6
}

impl Show {
    /// Las pantallas. Dos que muestran lo mismo cuentan como una.
    fn monitors(&self) -> Vec<gdk::Monitor> {
        let display = gtk::prelude::WidgetExt::display(&self.window);
        let list = display.monitors();
        let mut monitors: Vec<_> = list.iter::<gdk::Monitor>().flatten().collect();
        monitors.dedup_by_key(|m| m.geometry());
        monitors
    }

    fn places(&self) -> Vec<gdk::Rectangle> {
        self.monitors().iter().map(|m| m.geometry()).collect()
    }

    /// Reparte las pantallas: con dos, una es para el público y la otra para el orador.
    fn arrange(self: &Rc<Self>) {
        let monitors = self.monitors();
        self.arranged.replace(self.places());
        let home = self.window.transient_for().and_then(|parent| {
            gtk::prelude::WidgetExt::display(&parent).monitor_at_surface(&parent.surface()?)
        });
        let known: Vec<_> = monitors
            .iter()
            .map(|m| {
                let name = m.connector().unwrap_or_default();
                let built_in = ["eDP", "LVDS", "DSI"].iter().any(|k| name.starts_with(k));
                (built_in, Some(m) == home.as_ref())
            })
            .collect();
        let Some((own, audience)) = presenter::screens(&known, self.swapped.get()) else {
            if let Some(presenter) = self.presenter.take() {
                presenter.window.destroy();
            }
            self.window.fullscreen();
            self.window.present();
            return;
        };
        self.window.fullscreen_on_monitor(&monitors[audience]);
        self.window.present();
        let presenter = self.presenter.borrow().clone();
        let presenter = presenter.unwrap_or_else(|| Presenter::new(self));
        presenter.window.fullscreen_on_monitor(&monitors[own]);
        presenter.window.present();
        self.presenter.replace(Some(presenter));
    }

    fn swap(self: &Rc<Self>) {
        self.swapped.set(!self.swapped.get());
        self.arrange();
    }

    /// Lo mismo vale en la ventana del público y en la del orador.
    fn connect_input(self: &Rc<Self>, window: &gtk::Window, stage: &Stage) {
        let keys = gtk::EventControllerKey::new();
        let show = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(show) = show.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gdk::Key::Escape | gdk::Key::q => show.window.close(),
                gdk::Key::Right
                | gdk::Key::Down
                | gdk::Key::Page_Down
                | gdk::Key::space
                | gdk::Key::Return
                | gdk::Key::KP_Enter
                | gdk::Key::n => show.forward(),
                gdk::Key::Left
                | gdk::Key::Up
                | gdk::Key::Page_Up
                | gdk::Key::BackSpace
                | gdk::Key::p => show.back(),
                gdk::Key::Home => show.jump(|s, d| s.first_index(d)),
                gdk::Key::End => show.jump(|s, d| s.last_index(d)),
                gdk::Key::b | gdk::Key::period => show.blank.set(!show.blank.get()),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        window.add_controller(keys);

        let click = gtk::GestureClick::new();
        click.set_button(0);
        let show = Rc::downgrade(self);
        let on = stage.downgrade();
        click.connect_released(move |gesture, _, x, y| {
            let (Some(show), Some(stage)) = (show.upgrade(), on.upgrade()) else {
                return;
            };
            match gesture.current_button() {
                gdk::BUTTON_SECONDARY => show.back(),
                _ => show.click(show.place(&stage, x, y)),
            }
        });
        stage.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        let show = Rc::downgrade(self);
        let on = stage.downgrade();
        motion.connect_motion(move |_, x, y| {
            let (Some(show), Some(stage)) = (show.upgrade(), on.upgrade()) else {
                return;
            };
            let (lx, ly, _) = show.moved.get();
            if (x - lx).hypot(y - ly) > 2.0 {
                show.moved.set((x, y, now()));
                let active = !matches!(show.under(show.place(&stage, x, y)).pick, Pick::Nothing);
                stage.set_cursor_from_name(Some(if active { "pointer" } else { "default" }));
            }
        });
        stage.add_controller(motion);

        let wheel = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        let show = Rc::downgrade(self);
        wheel.connect_scroll(move |_, _, dy| {
            if let Some(show) = show.upgrade() {
                if dy > 0.0 {
                    show.forward()
                } else {
                    show.back()
                }
            }
            glib::Propagation::Stop
        });
        stage.add_controller(wheel);
    }

    /// Un punto del lienzo pulsado, en puntos de la diapositiva.
    fn place(&self, stage: &Stage, x: f64, y: f64) -> Point {
        let page = stage.page();
        let k = self.doc.slide_size.width / f64::from(page.width()).max(1.0);
        Point::new((x - f64::from(page.x())) * k, (y - f64::from(page.y())) * k)
    }

    /// Lo que hay en ese punto de la diapositiva.
    fn under(&self, at: Point) -> hits::Under {
        let state = self.state.borrow();
        let t = if state.playing {
            now() - self.step_start.get()
        } else {
            0.0
        };
        let (placed, timeline) = (self.placed.borrow(), self.timeline.borrow());
        hits::under(&self.doc, &placed, &timeline, &state, t, at)
    }

    /// Un clic en la diapositiva: sigue un enlace, empieza la animación del objeto o avanza.
    fn click(self: &Rc<Self>, at: Point) {
        let still = self.blank.get() || self.transition.borrow().is_some() || self.is_loading();
        if still || self.state.borrow().ended {
            return self.forward();
        }
        let under = self.under(at);
        if matches!(under.pick, Pick::Nothing) {
            if hits::click_advances(&self.doc, &self.state.borrow()) {
                self.forward();
            }
            return;
        }
        self.keep();
        let from = self.state.borrow().slide;
        let click = match &under.pick {
            Pick::Link(link) => {
                let mut state = self.state.borrow_mut();
                state.follow_link(&self.doc, link, self.last.get()).into()
            }
            _ => self.state.borrow_mut().click(
                &self.doc,
                &self.timeline.borrow(),
                &under.shapes,
                &|id| under.shows(id),
                now(),
                self.last.get(),
            ),
        };
        match click {
            Click::Animated => {
                self.settled.take();
                self.idle_since.set(now());
            }
            Click::Show(action) => self.apply(action, from, true),
            Click::Open(url) => gtk::UriLauncher::new(&url).launch(
                Some(&self.window),
                None::<&gtk::gio::Cancellable>,
                |_| {},
            ),
            Click::Exit => self.window.close(),
            Click::None => {}
        }
    }

    /// Guarda cómo está la diapositiva si se deja a mitad de una animación de las que empiezan al
    /// pulsar un objeto: la transición parte de ahí.
    fn keep(&self) {
        let state = self.state.borrow();
        if !state.trigger_playing() {
            return;
        }
        let width = self.size();
        let image = frame_with(
            &self.doc,
            state.slide,
            &self.timeline.borrow(),
            (state.step, 0.0),
            &Triggers::of(&state),
            width,
            None,
        );
        let key = (state.slide, state.step, width);
        self.settled
            .replace(drawing::texture(image).map(|texture| (key, texture)));
    }

    fn forward(self: &Rc<Self>) {
        if self.blank.replace(false) {
            return;
        }
        // Como en PowerPoint, avanzar durante una transición la termina.
        if self.transition.take().is_some() {
            self.idle_since.set(now());
            return;
        }
        self.keep();
        let from = self.state.borrow().slide;
        let action = self.state.borrow_mut().next(&self.doc);
        self.apply(action, from, true);
    }

    fn back(self: &Rc<Self>) {
        self.blank.set(false);
        // Retroceder durante una transición no espera a otra: así se puede ir atrás deprisa.
        let animate = self.transition.take().is_none();
        self.keep();
        let from = self.state.borrow().slide;
        let action = self.state.borrow_mut().prev(&self.doc);
        self.apply(action, from, animate);
    }

    fn jump(self: &Rc<Self>, to: impl Fn(&ShowState, &Presentation) -> Option<usize>) {
        let from = self.state.borrow().slide;
        let target = to(&self.state.borrow(), &self.doc);
        if let Some(i) = target {
            let action = self.state.borrow_mut().goto(&self.doc, i);
            self.apply(action, from, false);
        }
    }

    fn apply(self: &Rc<Self>, action: ShowAction, from: usize, animate: bool) {
        let time = now();
        match action {
            ShowAction::Slide(i) => {
                self.last.set(Some(from));
                self.enter(i, animate.then_some(from), time);
            }
            ShowAction::PlayStep(_) => self.step_start.set(time),
            ShowAction::FinishStep(_) | ShowAction::StepBack(_) => self.idle_since.set(time),
            ShowAction::Exit => self.window.close(),
            ShowAction::End | ShowAction::None => {}
        }
        self.ending.set_visible(self.state.borrow().ended);
    }

    fn is_loading(&self) -> bool {
        self.loading.load(Relaxed) != LOADED
    }

    /// Lee en otro hilo las imágenes de una diapositiva que no se había preparado: las grandes
    /// tardan segundos la primera vez. Después, el motor las recuerda y dibujarla es inmediato.
    fn load(self: &Rc<Self>, slide: usize) {
        let width = self.size();
        self.width.set(width);
        let same = |known: &RefCell<Option<((usize, usize, u32), gdk::Texture)>>| {
            let known = known.borrow();
            known
                .as_ref()
                .is_some_and(|(k, _)| (k.0, k.2) == (slide, width))
        };
        if same(&self.ready) || same(&self.settled) {
            return self.loading.store(LOADED, Relaxed);
        }
        self.loading.store(slide, Relaxed);
        let (doc, loading) = (self.doc.clone(), self.loading.clone());
        let show = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let job = move || {
                // Si ya se ha pasado de largo, no hace falta.
                if loading.load(Relaxed) == slide {
                    render_slide(&doc, slide, &options(&doc, width));
                }
            };
            drawing::run(Lane::Canvas, job).await;
            if let Some(show) = show.upgrade() {
                let _ = show
                    .loading
                    .compare_exchange(slide, LOADED, Relaxed, Relaxed);
            }
        });
    }

    fn enter(self: &Rc<Self>, slide: usize, from: Option<usize>, time: f64) {
        // La que se deja sin haberla llegado a ver no hace transición.
        let from = from.filter(|_| !self.is_loading());
        self.load(slide);
        self.timeline.replace(ShowState::timeline(&self.doc, slide));
        self.placed.replace(place_slide(&self.doc, slide));
        // Si se vuelve a ella, puede que ya no esté como se preparó.
        if !self.state.borrow().trigger_plays().is_empty() {
            self.ready.take();
        }
        let reverse = self.state.borrow().backward && from.is_some_and(|f| f != slide);
        let transition = self
            .doc
            .slides
            .get(from.filter(|_| reverse).unwrap_or(slide))
            .and_then(|s| s.transition.as_ref());
        self.transition.replace(
            transition
                .filter(|t| {
                    from.is_some()
                        && !matches!(t.kind.as_str(), "none" | "cut" | "")
                        && t.duration_ms > 0
                })
                .filter(|_| {
                    !self.doc.show.without_animation
                        && self.stage.settings().is_gtk_enable_animations()
                })
                .map(|t| Transition {
                    from,
                    kind: t.kind.clone(),
                    option: t.option.clone(),
                    reverse,
                    seconds: f64::from(t.duration_ms) / 1000.0,
                    start: None,
                    old: None,
                    parts: Default::default(),
                    composed: None,
                }),
        );
        self.step_start.set(time);
        self.idle_since.set(time);
    }

    fn size(&self) -> u32 {
        self.stage.pixels()
    }

    fn tick(self: &Rc<Self>, time: f64) {
        if self.stage.width() < 2 {
            return;
        }
        // Al empezar, la ventana aún no tenía tamaño; después puede cambiar de pantalla.
        if self.width.get() != self.size() {
            let slide = self.state.borrow().slide;
            self.load(slide);
        }
        let (_, _, moved) = self.moved.get();
        if time - moved > 2.0 {
            self.stage.set_cursor_from_name(Some("none"));
        }
        let ended = self.state.borrow().ended;
        let picture = if ended || self.blank.get() {
            Picture::Black
        } else if self.is_loading() {
            self.step_start.set(time);
            self.idle_since.set(time);
            self.stage.picture()
        } else if self.transition.borrow().is_some() {
            match self.transition_picture(time) {
                Some(picture) => picture,
                None => {
                    self.transition.take();
                    self.step_start.set(time);
                    self.idle_since.set(time);
                    self.slide_picture(time)
                }
            }
        } else {
            self.advance(time);
            let click = self.state.borrow_mut().tick(&self.timeline.borrow(), time);
            if click == Click::Animated {
                self.settled.take();
                self.idle_since.set(time);
            }
            self.slide_picture(time)
        };
        let presenter = self.presenter.borrow().clone();
        if let Some(presenter) = presenter {
            // Con la pantalla en negro, el orador sigue viendo su diapositiva.
            let own = if self.blank.get() && !ended && !self.is_loading() {
                self.slide_picture(time)
            } else {
                picture.clone()
            };
            presenter.update(self, own, time);
        }
        self.stage.set_picture(picture);
    }

    /// Termina el paso en curso o pasa de diapositiva si tiene un tiempo fijado.
    fn advance(self: &Rc<Self>, time: f64) {
        let (step, playing, slide) = {
            let s = self.state.borrow();
            (s.step, s.playing, s.slide)
        };
        if playing {
            if time - self.step_start.get() >= self.timeline.borrow().step_duration(step) {
                let action = self.state.borrow_mut().step_done(&self.doc);
                self.idle_since.set(time);
                self.apply(action, slide, true);
            }
        } else if self
            .state
            .borrow()
            .auto_advance_due(&self.doc, time - self.idle_since.get())
        {
            let action = self.state.borrow_mut().next(&self.doc);
            self.apply(action, slide, true);
        }
    }

    fn slide_picture(self: &Rc<Self>, time: f64) -> Picture {
        let (slide, step, playing, triggers) = {
            let s = self.state.borrow();
            (s.slide, s.step, s.playing, Triggers::of(&s))
        };
        let width = self.size();
        if playing || self.state.borrow().trigger_playing() {
            let mut layers = vec![];
            layers.extend(self.backdrop(slide, width));
            let t = if playing {
                time - self.step_start.get()
            } else {
                0.0
            };
            let content = frame_with(
                &self.doc,
                slide,
                &self.timeline.borrow(),
                (step, t),
                &triggers,
                width,
                Some(SlidePart::Content),
            );
            layers.extend(drawing::texture(content));
            return Picture::Stack(layers);
        }
        let key = (slide, step, width);
        let known = [&self.settled, &self.ready].into_iter().find_map(|c| {
            c.borrow()
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, t)| t.clone())
        });
        let texture = match known {
            Some(texture) => Some(texture),
            None => drawing::texture(frame_with(
                &self.doc,
                slide,
                &self.timeline.borrow(),
                (step, 0.0),
                &triggers,
                width,
                None,
            )),
        };
        let Some(texture) = texture else {
            return Picture::Black;
        };
        let fresh = self
            .settled
            .borrow()
            .as_ref()
            .is_none_or(|(k, _)| *k != key);
        if fresh {
            self.settled.replace(Some((key, texture.clone())));
            self.prepare_next(width);
        }
        Picture::Stack(vec![texture])
    }

    /// Deja dibujada la diapositiva siguiente para que el cambio sea inmediato.
    fn prepare_next(self: &Rc<Self>, width: u32) {
        let next = self.state.borrow().peek_next(&self.doc);
        let Some(next) = next else { return };
        let key = (next, 0, width);
        if self.ready.borrow().as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let (doc, show) = (self.doc.clone(), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let job = move || {
                let timeline = ShowState::timeline(&doc, next);
                if timeline.steps() > 0 {
                    // Entera, para leer también las imágenes que aparecerán después.
                    render_slide(&doc, next, &options(&doc, width));
                }
                frame(&doc, next, &timeline, 0, 0.0, width, None)
            };
            let texture = drawing::run(Lane::Canvas, job)
                .await
                .and_then(drawing::texture);
            if let (Some(show), Some(texture)) = (show.upgrade(), texture) {
                show.ready.replace(Some((key, texture)));
            }
        });
    }

    fn backdrop(&self, slide: usize, width: u32) -> Option<gdk::Texture> {
        if let Some((key, texture)) = self.backdrop.borrow().as_ref()
            && *key == (slide, width)
        {
            return Some(texture.clone());
        }
        let texture = drawing::texture(render_slide_part(
            &self.doc,
            slide,
            SlidePart::Backdrop,
            &options(&self.doc, width),
        ))?;
        self.backdrop
            .replace(Some(((slide, width), texture.clone())));
        Some(texture)
    }

    fn transition_picture(&self, time: f64) -> Option<Picture> {
        let mut guard = self.transition.borrow_mut();
        let tr = guard.as_mut()?;
        let width = self.size();
        // Hacia atrás, la que entra vuelve como se dejó, con sus pasos ya dados.
        let (to, step) = {
            let s = self.state.borrow();
            (s.slide, if tr.reverse { s.step } else { 0 })
        };
        let triggers = Triggers::of(&self.state.borrow());
        let aspect = self.doc.slide_size.width / self.doc.slide_size.height.max(1.0);
        // La primera imagen puede tardar más que la propia transición: el reloj empieza después.
        let t = tr.start.map_or(0.0, |s| (time - s) / tr.seconds);
        if t >= 1.0 {
            return None;
        }
        let small = options(&self.doc, COMPOSED.min(f64::from(width)) as u32);
        // El motor transforma cada diapositiva desde la anterior: hacia atrás, el tiempo al revés.
        let (first, second, done) = match tr.from {
            Some(from) if tr.reverse => (Some(to), from, 1.0 - t),
            from => (from, to, t),
        };
        let picture = if tr.kind == "morph" && first.is_some_and(|f| f + 1 == second) {
            Picture::Stack(vec![drawing::texture(render_transition(
                &self.doc, second, done, &small,
            ))?])
        } else {
            let layers = layers(&tr.kind, &tr.option, tr.reverse, t, aspect);
            if layers.iter().all(plain) {
                Picture::Layers(self.layer_textures(tr, (to, step), width, layers))
            } else {
                let (old, new, parts) = tr.composed.get_or_insert_with(|| {
                    let parts = uses_slide_parts(&tr.kind, &tr.option);
                    (
                        tr.from.map(|i| render_slide(&self.doc, i, &small)),
                        entering(&self.doc, (to, step), &triggers, small_width(&small), None),
                        parts.then(|| SlideParts::render(&self.doc, tr.from, to, &small)),
                    )
                });
                let image = composite_transition(old.as_ref(), new, parts.as_ref(), &layers);
                Picture::Stack(vec![drawing::texture(image)?])
            }
        };
        if tr.start.is_none() {
            tr.start = Some(now());
        }
        Some(picture)
    }

    fn layer_textures(
        &self,
        tr: &mut Transition,
        (to, step): (usize, usize),
        width: u32,
        layers: Vec<Layer>,
    ) -> Vec<(Option<gdk::Texture>, Layer)> {
        let opts = options(&self.doc, width);
        let triggers = Triggers::of(&self.state.borrow());
        if tr.old.is_none() {
            // La que se va es la que ya estaba en pantalla, con sus animaciones terminadas.
            tr.old = self
                .settled
                .borrow()
                .as_ref()
                .filter(|((slide, _, w), _)| Some(*slide) == tr.from && *w == width)
                .map(|(_, texture)| texture.clone())
                .or_else(|| drawing::texture(render_slide(&self.doc, tr.from?, &opts)));
        }
        let mut out = vec![];
        for layer in layers {
            let part = |slide: usize, part| {
                drawing::texture(render_slide_part(&self.doc, slide, part, &opts))
            };
            let texture = match layer.source {
                Source::Black | Source::White => None,
                Source::Old => tr.old.clone(),
                Source::New => {
                    let key = (to, step, width);
                    let ready = self
                        .ready
                        .borrow()
                        .as_ref()
                        .filter(|(k, _)| *k == key)
                        .map(|(_, t)| t.clone());
                    match ready {
                        Some(texture) => Some(texture),
                        None => {
                            let texture = drawing::texture(entering(
                                &self.doc,
                                (to, step),
                                &triggers,
                                width,
                                None,
                            ));
                            if let Some(texture) = &texture {
                                self.ready.replace(Some((key, texture.clone())));
                            }
                            texture
                        }
                    }
                }
                source => {
                    let (slot, from, which) = match source {
                        Source::OldBack => (0, tr.from, SlidePart::Backdrop),
                        Source::OldContent => (1, tr.from, SlidePart::Content),
                        Source::NewBack => (2, Some(to), SlidePart::Backdrop),
                        _ => (3, Some(to), SlidePart::Content),
                    };
                    if tr.parts[slot].is_none() {
                        tr.parts[slot] = from.and_then(|i| {
                            if slot == 3 {
                                drawing::texture(entering(
                                    &self.doc,
                                    (i, step),
                                    &triggers,
                                    width,
                                    Some(which),
                                ))
                            } else {
                                part(i, which)
                            }
                        });
                    }
                    tr.parts[slot].clone()
                }
            };
            if texture.is_some() || matches!(layer.source, Source::Black | Source::White) {
                out.push((texture, layer));
            }
        }
        out
    }
}

fn small_width(opts: &RenderOpts) -> u32 {
    opts.size.map_or(1, |s| s.0)
}

/// ¿Es un rectángulo recto, sin espejo y de opacidad uniforme? Esos los pinta GTK.
fn plain(layer: &Layer) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let straight = |q: &[[f64; 2]; 4]| {
        near(q[0][1], q[1][1])
            && near(q[1][0], q[2][0])
            && near(q[2][1], q[3][1])
            && near(q[3][0], q[0][0])
            && q[2][0] >= q[0][0]
            && q[2][1] >= q[0][1]
    };
    straight(&layer.quad)
        && straight(&layer.uv)
        && layer.fade.iter().all(|f| near(*f, layer.fade[0]))
}

fn options(doc: &Presentation, width: u32) -> RenderOpts<'static> {
    let scale = f64::from(width) / doc.slide_size.width.max(1.0);
    let height = (doc.slide_size.height * scale).round().max(1.0) as u32;
    RenderOpts {
        scale,
        size: Some((width, height)),
        threads: drawing::threads(),
        ..Default::default()
    }
}

/// Las capas de una transición en `t`. Hacia atrás, la que se va y la que entra cambian de papel.
fn layers(kind: &str, option: &str, reverse: bool, t: f64, aspect: f64) -> Vec<Layer> {
    if !reverse {
        return transition_frame(kind, option, t, aspect);
    }
    let mut layers = transition_frame(kind, option, 1.0 - t, aspect);
    for layer in &mut layers {
        layer.source = match layer.source {
            Source::Old => Source::New,
            Source::New => Source::Old,
            Source::OldBack => Source::NewBack,
            Source::NewBack => Source::OldBack,
            Source::OldContent => Source::NewContent,
            Source::NewContent => Source::OldContent,
            same => same,
        };
    }
    layers
}

/// La diapositiva que entra, parada en el paso `step`: el primero si se avanza.
fn entering(
    doc: &Presentation,
    (slide, step): (usize, usize),
    triggers: &Triggers,
    width: u32,
    part: Option<SlidePart>,
) -> Image {
    let timeline = ShowState::timeline(doc, slide);
    frame_with(doc, slide, &timeline, (step, 0.0), triggers, width, part)
}

/// La diapositiva a los `t` segundos del paso `step`, sin haber pulsado ningún objeto.
fn frame(
    doc: &Presentation,
    slide: usize,
    timeline: &Timeline,
    step: usize,
    t: f64,
    width: u32,
    part: Option<SlidePart>,
) -> Image {
    let none = Triggers::default();
    frame_with(doc, slide, timeline, (step, t), &none, width, part)
}

/// Como `frame`, con las animaciones que han empezado al pulsar un objeto.
fn frame_with(
    doc: &Presentation,
    slide: usize,
    timeline: &Timeline,
    at: (usize, f64),
    triggers: &Triggers,
    width: u32,
    part: Option<SlidePart>,
) -> Image {
    let state = |id: ShapeId| ShapeState {
        paras: timeline
            .paragraph_targets(id)
            .into_iter()
            .map(|p| {
                (
                    p,
                    ParaState::from(triggers.state(timeline, (id, Some(p)), at)),
                )
            })
            .collect(),
        ..ShapeState::from(triggers.state(timeline, (id, None), at))
    };
    let mut opts = options(doc, width);
    if !doc.show.without_animation {
        opts.state = Some(&state);
    }
    match part {
        Some(part) => render_slide_part(doc, slide, part, &opts),
        None => render_slide(doc, slide, &opts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_back_undoes_the_transition() {
        for kind in ["push", "fade", "wipe", "cover", "uncover"] {
            let forward = layers(kind, "", false, 0.25, 1.6);
            let back = layers(kind, "", true, 0.75, 1.6);
            assert_eq!(forward.len(), back.len());
            for (a, b) in forward.iter().zip(&back) {
                assert_eq!((a.quad, a.uv, a.alpha), (b.quad, b.uv, b.alpha));
                assert_eq!(a.source == Source::Old, b.source == Source::New);
            }
        }
    }
}
