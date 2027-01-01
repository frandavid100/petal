//! La presentación a pantalla completa. El orden, los pasos y las animaciones los lleva
//! `deckcraft-anim`; aquí se dibuja cada fotograma y se atienden el teclado y el ratón.
mod controls;
mod loose;
pub mod media;
mod presenter;
pub mod stream;

use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use adw::subclass::prelude::*;
use controls::Controls;
use deckcraft_anim::{
    AnimState, Click, Layer, ShowAction, ShowState, Source, Timeline, looping, transition_frame,
    uses_slide_parts,
};
use deckcraft_engine::{
    geom::Point,
    model::{AnimClass, Presentation, ShapeId, Slide},
    render::{
        Image, ParaState, Placed, RenderOpts, ShapeState, SlidePart, SlideParts,
        composite_transition, place_slide, render_slide, render_slide_part, render_transition,
    },
};
use gtk::{gdk, glib, graphene, gsk, prelude::*};
pub use media::Look;
use media::{Cues, Player};
use posy_ui::access::SpokenName;
use presenter::Presenter;

use crate::{
    drawing::{self, Lane},
    hits::{self, Pick, Triggers},
    memory, reader, t,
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

#[derive(Clone, PartialEq)]
enum Sheet {
    /// Una imagen a toda la diapositiva.
    Whole(gdk::Texture),
    Video(Video),
}

/// El fotograma de un vídeo en su sitio. Las medidas son fracciones de la diapositiva.
#[derive(Clone, PartialEq)]
struct Video {
    frame: gdk::Texture,
    center: (f64, f64),
    size: (f64, f64),
    angle: f64,
    opacity: f64,
    /// Lo que se recorta por la izquierda, arriba, la derecha y abajo, en fracciones del vídeo.
    crop: [f64; 4],
    /// Ocupa toda la diapositiva, con sus proporciones y lo demás en negro.
    full: bool,
}

impl Video {
    fn snapshot(&self, snapshot: &gtk::Snapshot, page: &graphene::Rect) {
        let (mut w, mut h) = (page.width(), page.height());
        let (mut center, mut angle) = (page.center(), 0.0);
        if self.full {
            snapshot.append_color(&gdk::RGBA::BLACK, page);
            let ratio = self.frame.intrinsic_aspect_ratio() as f32;
            if ratio > 0.0 {
                (w, h) = (w.min(h * ratio), h.min(w / ratio));
            }
        } else {
            center = graphene::Point::new(
                page.x() + self.center.0 as f32 * w,
                page.y() + self.center.1 as f32 * h,
            );
            (w, h) = (self.size.0 as f32 * w, self.size.1 as f32 * h);
            angle = self.angle as f32;
        }
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let [left, top, right, bottom] = if self.full { [0.0; 4] } else { self.crop };
        let (seen_w, seen_h) = (
            (1.0 - left - right).max(0.01),
            (1.0 - top - bottom).max(0.01),
        );
        let (all_w, all_h) = (f64::from(w) / seen_w, f64::from(h) / seen_h);
        snapshot.save();
        snapshot.translate(&center);
        snapshot.rotate(angle);
        snapshot.translate(&graphene::Point::new(-w / 2.0, -h / 2.0));
        snapshot.push_opacity(self.opacity);
        snapshot.push_clip(&graphene::Rect::new(0.0, 0.0, w, h));
        snapshot.translate(&graphene::Point::new(
            (-left * all_w) as f32,
            (-top * all_h) as f32,
        ));
        self.frame.snapshot(snapshot, all_w, all_h);
        snapshot.pop();
        snapshot.pop();
        snapshot.restore();
    }
}

#[derive(Clone, Default)]
enum Picture {
    #[default]
    Black,
    /// Una cosa sobre otra.
    Stack(Vec<Sheet>),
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
        self.picture.borrow().snapshot(snapshot, &widget.page());
    }
}

impl Picture {
    fn whole(texture: gdk::Texture) -> Self {
        Self::Stack(vec![Sheet::Whole(texture)])
    }

    fn snapshot(&self, snapshot: &gtk::Snapshot, page: &graphene::Rect) {
        let (x, y, w, h) = (page.x(), page.y(), page.width(), page.height());
        match self {
            Picture::Black => {}
            Picture::Stack(sheets) => {
                snapshot.push_clip(page);
                for sheet in sheets {
                    match sheet {
                        Sheet::Whole(texture) => snapshot.append_texture(texture, page),
                        Sheet::Video(video) => video.snapshot(snapshot, page),
                    }
                }
                snapshot.pop();
            }
            Picture::Layers(layers) => {
                snapshot.push_clip(page);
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
        // Una diapositiva quieta, o un vídeo entre dos fotogramas, no se dibuja otra vez.
        let same = match (&*self.imp().picture.borrow(), &picture) {
            (Picture::Black, Picture::Black) => true,
            (Picture::Stack(old), Picture::Stack(new)) => old == new,
            _ => false,
        };
        if !same {
            self.imp().picture.replace(picture);
            self.queue_draw();
        }
    }

    /// Lo que se está viendo, si hay algún vídeo: la transición a otra diapositiva parte de ahí.
    fn still(&self) -> Option<gdk::Texture> {
        let picture = self.imp().picture.borrow();
        let Picture::Stack(sheets) = &*picture else {
            return None;
        };
        if !sheets.iter().any(|s| matches!(s, Sheet::Video(_))) {
            return None;
        }
        let ratio = self.imp().ratio.get().max(0.01) as f32;
        let width = self.pixels() as f32;
        let page = graphene::Rect::new(0.0, 0.0, width, (width / ratio).round());
        let snapshot = gtk::Snapshot::new();
        picture.snapshot(&snapshot, &page);
        let renderer: gsk::Renderer = self.native()?.renderer()?;
        Some(renderer.render_texture(snapshot.to_node()?, Some(&page)))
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
    player: Rc<Player>,
    controls: OnceCell<Rc<Controls>>,
    cues: RefCell<Cues>,
    /// Se ha entrado en una diapositiva y falta preparar sus vídeos y sonidos.
    entered: Cell<bool>,
    /// Falta el sonido de la transición: espera a que la diapositiva esté leída.
    unheard: Cell<bool>,
    /// Falta empezar lo que empieza solo: espera a que acabe la transición.
    unstarted: Cell<bool>,
    look: RefCell<Look>,
    /// Lo que queda por encima de los vídeos.
    above: RefCell<Option<((usize, usize, u32), gdk::Texture)>>,
    /// La diapositiva a la que se va, mientras se leen sus imágenes. Entretanto se ve la anterior.
    loading: Arc<AtomicUsize>,
    /// El ancho con que se leyeron: el motor las recuerda a cada tamaño.
    width: Cell<u32>,
    step_start: Cell<f64>,
    idle_since: Cell<f64>,
    blank: Cell<bool>,
    /// Lo que se ve, para decirlo con un lector de pantalla.
    spoken: SpokenName,
    told: Cell<Option<(usize, bool, bool)>>,
    last: Cell<Option<usize>>,
    moved: Cell<(f64, f64, f64)>,
    presenter: RefCell<Option<Rc<Presenter>>>,
    /// Cuándo se empezó a contar el tiempo del orador.
    began: Cell<f64>,
    swapped: Cell<bool>,
    /// Cómo estaban las pantallas al repartirlas.
    arranged: RefCell<Vec<gdk::Rectangle>>,
}

/// Empieza a presentar desde `from`, o desde el principio. `folder` es donde está el archivo, por si
/// enlaza vídeos. `done` avisa de que se ha terminado.
pub fn start(
    parent: &impl IsA<gtk::Window>,
    doc: Arc<Presentation>,
    (from, folder): (Option<usize>, Option<PathBuf>),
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
    // Lo que se dice al pasar de diapositiva es su nombre, y sin papel propio no se leería.
    stage.set_accessible_role(gtk::AccessibleRole::Img);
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
        player: Player::new(doc.clone(), folder),
        controls: OnceCell::new(),
        cues: RefCell::new(Cues::new(&doc, &Timeline::default(), &state)),
        entered: Cell::new(false),
        unheard: Cell::new(false),
        unstarted: Cell::new(false),
        look: RefCell::default(),
        above: RefCell::default(),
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
        spoken: SpokenName::default(),
        told: Cell::new(None),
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
    let _ = show.controls.set(Controls::new(&show, &show.stage));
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
        if let Some(show) = weak.upgrade() {
            show.player.clear();
            show.stage.set_picture(Picture::Black);
            if let Some(presenter) = show.presenter.take() {
                presenter.window.destroy();
            }
        }
        // El reloj y el lienzo se retienen el uno al otro: sin esto no se liberaría nada.
        if let Some(ticking) = ticking.take() {
            ticking.remove();
        }
        if let Some((app, cookie)) = &awake {
            app.uninhibit(*cookie);
        }
        done();
        memory::used();
        glib::Propagation::Proceed
    });
    window.set_default_size(960, 540);
    show.arrange();
    show.stage.grab_focus();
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
                gdk::Key::Home => show.jump(ShowState::first),
                gdk::Key::End => show.jump(ShowState::last),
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

    /// La diapositiva se ve y no está cambiando.
    fn still(&self) -> bool {
        !self.blank.get()
            && !self.is_loading()
            && self.transition.borrow().is_none()
            && !self.state.borrow().ended
    }

    /// El vídeo o sonido que hay en ese punto y se puede reproducir.
    fn clip_at(&self, at: Point) -> Option<ShapeId> {
        self.player.full_screen().or_else(|| {
            let top = self.under(at).top()?;
            self.look.borrow().playable.contains(&top).then_some(top)
        })
    }

    /// Lo que ocupa un vídeo o un sonido en `stage`.
    fn area(&self, stage: &Stage, id: ShapeId) -> graphene::Rect {
        let page = stage.page();
        let placed = self.placed.borrow();
        let shape = placed.shapes.iter().find(|s| s.id == id);
        let Some(shape) = shape.filter(|_| self.player.full_screen() != Some(id)) else {
            return page;
        };
        let k = f64::from(page.width()) / self.doc.slide_size.width.max(1.0);
        graphene::Rect::new(
            page.x() + (shape.rect.x0 * k) as f32,
            page.y() + (shape.rect.y0 * k) as f32,
            (shape.rect.width() * k) as f32,
            (shape.rect.height() * k) as f32,
        )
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
        hits::under(
            &self.doc,
            &placed,
            &timeline,
            &state,
            t,
            at,
            &self.look.borrow(),
        )
    }

    /// Un clic en la diapositiva: sigue un enlace, empieza la animación del objeto o avanza.
    fn click(self: &Rc<Self>, at: Point) {
        let still = self.blank.get() || self.transition.borrow().is_some() || self.is_loading();
        if still || self.state.borrow().ended {
            return self.forward();
        }
        if let Some(id) = self.player.full_screen() {
            return self.player.obey(media::What::Toggle(id), now());
        }
        let under = self.under(at);
        if let Pick::Clip(id) = under.pick {
            return self.player.obey(media::What::Toggle(id), now());
        }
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
            (None, &self.look.borrow().hidden),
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

    fn jump(self: &Rc<Self>, to: fn(&mut ShowState, &Presentation) -> ShowAction) {
        let from = self.state.borrow().slide;
        let action = to(&mut self.state.borrow_mut(), &self.doc);
        self.apply(action, from, false);
    }

    fn apply(self: &Rc<Self>, action: ShowAction, from: usize, animate: bool) {
        let time = now();
        match action {
            ShowAction::Slide(i) => {
                self.last.set(Some(from));
                if let Some(still) = self.stage.still().filter(|_| animate) {
                    let key = (from, 0, self.size());
                    self.settled.replace(Some((key, still)));
                }
                self.enter(i, animate.then_some(from), time);
            }
            ShowAction::PlayStep(_) => self.step_start.set(time),
            ShowAction::FinishStep(_) | ShowAction::StepBack(_) => self.idle_since.set(time),
            ShowAction::Exit => self.window.close(),
            ShowAction::End | ShowAction::None => {}
        }
        self.ending.set_visible(self.state.borrow().ended);
    }

    /// Dice la diapositiva a la que se llega, o que la pantalla está en negro.
    fn speak(&self) {
        let state = self.state.borrow();
        let seen = Some((state.slide, state.ended, self.blank.get()));
        if self.told.replace(seen) == seen {
            return;
        }
        let text = if state.ended {
            t!("End of the presentation. Click to exit.").into()
        } else if self.blank.get() {
            t!("Black Screen").into()
        } else {
            reader::shown(&self.doc, state.slide)
        };
        self.spoken.set(&self.stage, &text);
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
        let animates = posy_ui::animates(&self.stage);
        self.timeline.replace(timeline(&self.doc, slide, animates));
        self.entered.set(true);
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
                .filter(|_| !self.doc.show.without_animation && animates)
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
        self.speak();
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
        if ended {
            self.player.clear();
        } else if self.entered.replace(false) {
            let state = self.state.borrow();
            self.cues
                .replace(Cues::new(&self.doc, &self.timeline.borrow(), &state));
            self.player.enter(state.slide, state.backward);
            self.unheard.set(!state.backward);
            self.unstarted.set(true);
        }
        if !ended && !self.is_loading() && self.unheard.replace(false) {
            self.player.arrive(time);
        }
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
        if !ended && !self.is_loading() && self.transition.borrow().is_none() && !self.entered.get()
        {
            self.play_media(time);
        }
        self.player.tick(time);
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
        if let Some(controls) = self.controls.get() {
            controls.update(self, time);
        }
    }

    /// Empieza, pausa o detiene los vídeos y sonidos que toquen.
    fn play_media(&self, time: f64) {
        if self.unstarted.replace(false) {
            self.player.autoplay(time);
        }
        let due = {
            let state = self.state.borrow();
            let t = time - self.step_start.get();
            self.cues.borrow_mut().reach(&state, t)
        };
        for what in due {
            self.player.obey(what, time);
        }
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
            // Como en PowerPoint, lo que suena termina antes de pasar a la siguiente.
            && !(self.player.holds(time)
                && (self.doc.show.without_animation
                    || step >= ShowState::steps(&self.doc, slide)))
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
        let t = if playing {
            time - self.step_start.get()
        } else {
            0.0
        };
        let look = self.player.look();
        if *self.look.borrow() != look {
            self.settled.take();
            self.above.take();
            self.look.replace(look.clone());
        }
        // Lo que tapa a un vídeo se dibuja aparte, para que siga encima de él.
        let (below, above) = media::around(&self.doc, slide, &look.framed);
        let under: Vec<ShapeId> = [&look.hidden[..], &above].concat();
        let draw = |part, skip: &[ShapeId]| {
            drawing::texture(frame_with(
                &self.doc,
                slide,
                &self.timeline.borrow(),
                (step, t),
                &triggers,
                width,
                (part, skip),
            ))
        };
        let moving = playing || self.state.borrow().trigger_playing();
        let mut sheets = vec![];
        if moving {
            sheets.extend(self.backdrop(slide, width).map(Sheet::Whole));
            sheets.extend(draw(Some(SlidePart::Content), &under).map(Sheet::Whole));
        } else {
            let key = (slide, step, width);
            let kept = |cache: &RefCell<Option<((usize, usize, u32), gdk::Texture)>>| {
                let cache = cache.borrow();
                let kept = cache.as_ref().filter(|(k, _)| *k == key);
                kept.map(|(_, texture)| texture.clone())
            };
            let settled = kept(&self.settled);
            let fresh = settled.is_none();
            // La que se preparó antes de entrar no tiene ningún vídeo en marcha.
            let texture = settled
                .or_else(|| kept(&self.ready).filter(|_| look.framed.is_empty()))
                .or_else(|| draw(None, &under));
            let Some(texture) = texture else {
                return Picture::Black;
            };
            if fresh {
                self.settled.replace(Some((key, texture.clone())));
                self.prepare_next(width);
            }
            sheets.push(Sheet::Whole(texture));
        }
        if look.framed.is_empty() {
            return Picture::Stack(sheets);
        }
        sheets.extend(self.videos(slide, (step, t), &triggers, &look.framed));
        if !above.is_empty() {
            let key = (slide, step, width);
            let known = self.above.borrow().clone().filter(|(k, _)| *k == key);
            let texture = match known.filter(|_| !moving) {
                Some((_, texture)) => Some(texture),
                None => {
                    let skip = [&look.hidden[..], &below].concat();
                    draw(Some(SlidePart::Content), &skip)
                }
            };
            // A medio movimiento no vale para el siguiente fotograma.
            self.above
                .replace(texture.clone().filter(|_| !moving).map(|t| (key, t)));
            sheets.extend(texture.map(Sheet::Whole));
        }
        if let Some(id) = self.player.full_screen() {
            let full = self.videos(slide, (step, t), &triggers, &[id]);
            sheets.extend(full.into_iter().map(|sheet| match sheet {
                Sheet::Video(video) => Sheet::Video(Video {
                    full: true,
                    ..video
                }),
                sheet => sheet,
            }));
        }
        Picture::Stack(sheets)
    }

    /// Los fotogramas de los vídeos `ids`, donde los tengan sus animaciones.
    fn videos(
        &self,
        slide: usize,
        at: (usize, f64),
        triggers: &Triggers,
        ids: &[ShapeId],
    ) -> Vec<Sheet> {
        let (width, height) = (self.doc.slide_size.width, self.doc.slide_size.height);
        let timeline = self.timeline.borrow();
        let items = media::items(&self.doc, slide);
        let frame = |item: &media::Item| {
            let state = if self.doc.show.without_animation {
                AnimState::default()
            } else {
                triggers.state(&timeline, (item.id, None), at)
            };
            let place = &item.place;
            Some(Sheet::Video(Video {
                frame: self
                    .player
                    .frame(item.id)
                    .filter(|_| state.visible && state.opacity > 0.0)?,
                center: (
                    (place.x + place.w / 2.0 + state.offset_x) / width.max(1.0),
                    (place.y + place.h / 2.0 + state.offset_y) / height.max(1.0),
                ),
                size: (
                    place.w * state.scale_x.abs() / width.max(1.0),
                    place.h * state.scale_y.abs() / height.max(1.0),
                ),
                angle: place.rot + state.rotate,
                opacity: state.opacity,
                crop: item.clip.crop.map(|c| c.clamp(0.0, 0.99)),
                full: false,
            }))
        };
        items
            .iter()
            .filter(|i| ids.contains(&i.id))
            .filter_map(frame)
            .collect()
    }

    /// Deja dibujada la diapositiva siguiente para que el cambio sea inmediato.
    fn prepare_next(self: &Rc<Self>, width: u32) {
        let next = {
            let state = self.state.borrow();
            // Si se repite, detrás de la última va la primera.
            let again = || state.first_index(&self.doc).filter(|_| looping(&self.doc));
            state.peek_next(&self.doc).or_else(again)
        };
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
        let hidden = media::hidden(
            &self.doc,
            &tr.from.into_iter().chain([to]).collect::<Vec<_>>(),
        );
        let mut small = options(&self.doc, COMPOSED.min(f64::from(width)) as u32);
        small.skip = &hidden;
        // El motor transforma cada diapositiva desde la anterior: hacia atrás, el tiempo al revés.
        let (first, second, done) = match tr.from {
            Some(from) if tr.reverse => (Some(to), from, 1.0 - t),
            from => (from, to, t),
        };
        let picture = if tr.kind == "morph" && first.is_some_and(|f| f + 1 == second) {
            Picture::whole(drawing::texture(render_transition(
                &self.doc, second, done, &small,
            ))?)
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
                Picture::whole(drawing::texture(image)?)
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
        let hidden = media::hidden(
            &self.doc,
            &tr.from.into_iter().chain([to]).collect::<Vec<_>>(),
        );
        let mut opts = options(&self.doc, width);
        opts.skip = &hidden;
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
    let view = (part, &media::hidden(doc, &[slide])[..]);
    frame_with(doc, slide, &timeline, (step, 0.0), triggers, width, view)
}

/// Las animaciones de una diapositiva. Si no hay que moverse, son las mismas, con los mismos clics y
/// esperas, pero cada objeto pasa de golpe a como queda. Los vídeos y los sonidos no cambian.
fn timeline(doc: &Presentation, slide: usize, animates: bool) -> Timeline {
    let Some(shown) = doc.slides.get(slide).filter(|_| !animates) else {
        return ShowState::timeline(doc, slide);
    };
    let mut still = Slide::clone(shown);
    for animation in &mut still.animations {
        if animation.class != AnimClass::Media {
            animation.duration_ms = 0;
            animation.repeat = 0;
        }
    }
    Timeline::new(&still, doc.slide_size.width, doc.slide_size.height)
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
    let view = (part, &media::hidden(doc, &[slide])[..]);
    frame_with(doc, slide, timeline, (step, t), &none, width, view)
}

/// Como `frame`, con las animaciones que han empezado al pulsar un objeto y sin los objetos `skip`.
fn frame_with(
    doc: &Presentation,
    slide: usize,
    timeline: &Timeline,
    at: (usize, f64),
    triggers: &Triggers,
    width: u32,
    (part, skip): (Option<SlidePart>, &[ShapeId]),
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
    opts.skip = skip;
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

    /// Sin movimiento, cada objeto pasa de golpe a como queda, con los mismos pasos y las esperas.
    #[test]
    fn objects_jump_without_motion() {
        use deckcraft_engine::model::{AnimStart, Animation};
        let mut doc = Presentation::default();
        let (entrance, path, exit) = (ShapeId(1), ShapeId(2), ShapeId(3));
        let animation = |shape, class, effect: &str| Animation {
            shape,
            class,
            effect: effect.into(),
            duration_ms: 2000,
            ..Animation::default()
        };
        let slide = Slide {
            animations: vec![
                animation(entrance, AnimClass::Entrance, "fly"),
                Animation {
                    start: AnimStart::AfterPrevious,
                    delay_ms: 1000,
                    repeat: u32::MAX,
                    path: Some("M 0 0 L 0.5 0 E".into()),
                    ..animation(path, AnimClass::Path, "custom")
                },
                animation(exit, AnimClass::Exit, "fade"),
            ],
            ..Slide::default()
        };
        doc.slides = vec![Arc::new(slide)];
        let (moving, still) = (timeline(&doc, 0, true), timeline(&doc, 0, false));
        assert_eq!((moving.steps(), still.steps()), (2, 2));
        assert!(!still.state(entrance, None, 0, 0.0).visible);
        let (half, whole) = (
            moving.state(entrance, None, 0, 0.5),
            still.state(entrance, None, 0, 0.01),
        );
        assert!((half.offset_x, half.offset_y) != (0.0, 0.0));
        assert!(whole.visible && (whole.offset_x, whole.offset_y) == (0.0, 0.0));
        assert_eq!(still.state(path, None, 0, 0.9).offset_x, 0.0);
        let end = moving.state(path, None, 1, 0.0).offset_x;
        assert!(end > 0.0 && still.state(path, None, 0, 1.01).offset_x == end);
        assert!(!still.state(exit, None, 1, 0.01).visible);
        // Nada se queda repitiéndose hasta el siguiente clic.
        assert!(still.step_duration(0) < 1.1);
    }
}
