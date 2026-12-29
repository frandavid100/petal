//! Los vídeos y sonidos de una presentación en marcha. Los reproduce `stream.rs`; cuándo
//! empieza cada uno lo dicen las animaciones del archivo. Lo que no se puede reproducir, porque
//! falta el códec o el archivo enlazado, se queda en su imagen y no detiene nada.
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    fs::File,
    io::Write,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use deckcraft_anim::{Sequence, ShowState, Timeline};
use deckcraft_engine::{
    cmd::arrange::child_to_parent,
    geom::Xfrm,
    model::{AnimClass, MediaClip, MediaId, Presentation, Shape, ShapeId, ShapeKind, find_shape},
};
use gtk::{gdk, gio, glib};

use super::stream::Stream;

/// Lo que se espera a un vídeo o sonido que no avanza antes de seguir sin él, en segundos.
const STALLED: f64 = 5.0;

/// Un vídeo o sonido de una diapositiva y dónde está, aunque sea dentro de un grupo.
pub struct Item {
    pub id: ShapeId,
    pub place: Xfrm,
    pub clip: MediaClip,
}

pub fn items(doc: &Presentation, slide: usize) -> Vec<Item> {
    fn walk(shapes: &[Shape], group: Option<(Xfrm, Xfrm)>, depth: usize, out: &mut Vec<Item>) {
        for shape in shapes.iter().filter(|_| depth < 32) {
            let Some(place) = shape.xfrm else { continue };
            let place = group.map_or(place, |(at, inner)| child_to_parent(&at, &inner, &place));
            match &shape.kind {
                ShapeKind::Media(clip) => out.push(Item {
                    id: shape.id,
                    place,
                    clip: clip.clone(),
                }),
                ShapeKind::Group { children, child } => {
                    walk(children, Some((place, *child)), depth + 1, out)
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    if let Some(slide) = doc.slides.get(slide) {
        walk(&slide.shapes, None, 0, &mut out);
    }
    out
}

/// Los que no se ven mientras no suenan, en las diapositivas `slides`.
pub fn hidden(doc: &Presentation, slides: &[usize]) -> Vec<ShapeId> {
    let mut ids: Vec<ShapeId> = vec![];
    for slide in slides {
        let quiet = items(doc, *slide)
            .into_iter()
            .filter(|i| i.clip.hidden_during_show(false));
        ids.extend(quiet.map(|i| i.id));
    }
    // El mismo número puede ser otro objeto en la otra diapositiva.
    ids.retain(|id| {
        slides.iter().all(|slide| {
            let shape = doc
                .slides
                .get(*slide)
                .and_then(|s| find_shape(&s.shapes, *id));
            shape.is_none_or(
                |s| matches!(&s.kind, ShapeKind::Media(c) if c.hidden_during_show(false)),
            )
        })
    });
    ids
}

/// Los objetos que quedan por debajo y por encima del primero de `videos`. Los grupos no están en
/// ninguna de las dos listas: sin ellos no se dibujaría lo que llevan dentro.
pub fn around(
    doc: &Presentation,
    slide: usize,
    videos: &[ShapeId],
) -> (Vec<ShapeId>, Vec<ShapeId>) {
    fn walk(shapes: &[Shape], videos: &[ShapeId], out: &mut (Vec<ShapeId>, Vec<ShapeId>)) {
        for shape in shapes {
            match &shape.kind {
                ShapeKind::Group { children, .. } => walk(children, videos, out),
                _ if videos.contains(&shape.id) => out.0.push(shape.id),
                _ if out.0.iter().any(|id| videos.contains(id)) => out.1.push(shape.id),
                _ => out.0.push(shape.id),
            }
        }
    }
    let mut out = (vec![], vec![]);
    if let Some(slide) = doc.slides.get(slide).filter(|_| !videos.is_empty()) {
        walk(&slide.shapes, videos, &mut out);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Play(ShapeId),
    Toggle(ShapeId),
    Stop(ShapeId),
    /// El sonido de una animación.
    Sound(MediaId),
}

struct Cue {
    sequence: Sequence,
    step: usize,
    start: f64,
    what: What,
}

/// Lo que las animaciones de la diapositiva mandan reproducir, y hasta dónde se ha llegado.
pub struct Cues {
    list: Vec<Cue>,
    main: (usize, f64),
    /// Cuánto lleva cada paso empezado al pulsar un objeto.
    started: HashMap<(ShapeId, u64), f64>,
}

impl Cues {
    pub fn new(doc: &Presentation, timeline: &Timeline, state: &ShowState) -> Self {
        let mut list: Vec<Cue> = vec![];
        let mut sounded = None;
        let animations = doc.slides.get(state.slide).map(|s| &s.animations);
        for effect in timeline.effects() {
            let Some(animation) = animations.and_then(|a| a.get(effect.anim)) else {
                continue;
            };
            let what = match (effect.class, animation.effect.as_str(), animation.sound) {
                (AnimClass::Media, "pause", _) => What::Toggle(effect.shape),
                (AnimClass::Media, "stop", _) => What::Stop(effect.shape),
                (AnimClass::Media, ..) => What::Play(effect.shape),
                // Un texto que entra por párrafos suena una vez.
                (_, _, Some(sound)) if sounded != Some(effect.anim) => {
                    sounded = Some(effect.anim);
                    What::Sound(sound)
                }
                _ => continue,
            };
            list.push(Cue {
                sequence: effect.sequence,
                step: effect.step,
                start: effect.start,
                what,
            });
        }
        list.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut cues = Self {
            list,
            main: (state.step, f64::NEG_INFINITY),
            started: HashMap::new(),
        };
        // Lo que se pulsó en una visita anterior ya sonó.
        cues.triggered(state);
        cues
    }

    /// Lo que toca desde la última vez, a los `t` segundos del paso en curso.
    pub fn reach(&mut self, state: &ShowState, t: f64) -> Vec<What> {
        let now = (
            state.step,
            if state.playing { t } else { f64::NEG_INFINITY },
        );
        let before = std::mem::replace(&mut self.main, now);
        let main = self
            .list
            .iter()
            .filter(|c| c.sequence == Sequence::Main)
            .filter(|c| (c.step, c.start) > before && (c.step, c.start) <= now);
        // Un paso que se ha saltado de golpe suena en su orden.
        let mut main: Vec<_> = main.map(|c| (c.step, c.what)).collect();
        main.sort_by_key(|(step, _)| *step);
        let mut due: Vec<What> = main.into_iter().map(|(_, what)| what).collect();
        due.extend(self.triggered(state));
        due
    }

    fn triggered(&mut self, state: &ShowState) -> Vec<What> {
        let mut due = vec![];
        let plays = state.trigger_plays();
        for stamp in state.trigger_stamps() {
            let play = plays.iter().find(|p| p.trigger == stamp.trigger);
            let t = play.map_or(f64::INFINITY, |p| {
                if stamp.step < p.step {
                    f64::INFINITY
                } else {
                    p.t
                }
            });
            let before = self
                .started
                .insert((stamp.trigger, stamp.at), t)
                .unwrap_or(f64::NEG_INFINITY);
            due.extend(
                self.list
                    .iter()
                    .filter(|c| c.sequence == Sequence::Trigger(stamp.trigger))
                    .filter(|c| c.step == stamp.step && c.start > before && c.start <= t)
                    .map(|c| c.what),
            );
        }
        due
    }
}

/// El archivo enlazado, si existe: donde dice el enlace o junto a la presentación.
fn linked(link: &str, folder: Option<&Path>) -> Option<PathBuf> {
    let path = match link.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => {
            rest.strip_prefix("localhost").unwrap_or(rest)
        }
        Some(_) => return None,
        None => link,
    };
    let path = glib::Uri::unescape_string(path, None).map_or(path.to_owned(), String::from);
    let name = path.rsplit(['/', '\\']).next().filter(|n| !n.is_empty())?;
    let own = Path::new(&path);
    let near = folder.map(|f| [f.join(path.trim_start_matches('/')), f.join(name)]);
    own.is_absolute()
        .then(|| own.to_owned())
        .into_iter()
        .chain(near.into_iter().flatten())
        .find(|p| p.is_file())
}

/// Un archivo sin nombre con esos datos: GStreamer solo abre archivos, y así no queda nada suelto
/// aunque Petal se cierre de golpe.
fn unnamed(data: &[u8]) -> std::io::Result<File> {
    let folder = glib::user_cache_dir();
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(format!("petal-media-{}", glib::uuid_string_random()));
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    file.write_all(data)?;
    Ok(file)
}

#[derive(Clone)]
enum Source {
    Loading,
    /// Se conserva abierto mientras dure la presentación: su ruta vale mientras lo esté.
    Open(Rc<File>),
    Linked(PathBuf),
    Missing,
}

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Shape(ShapeId),
    /// El sonido de una transición o de una animación. Solo suena uno.
    Sound,
}

struct Voice {
    owner: Owner,
    clip: MediaClip,
    /// Nada hasta que está escrito su archivo.
    stream: OnceCell<Stream>,
    /// Debe estar sonando.
    wanted: Cell<bool>,
    /// Está puesto en el principio, que no es el del archivo si está recortado.
    cued: Cell<bool>,
    /// Ha empezado, y si es un vídeo se ve en lugar de su imagen.
    begun: Cell<bool>,
    running: Cell<bool>,
    /// Ha llegado al final: la próxima vez vuelve a empezar.
    over: Cell<bool>,
    missing: Cell<bool>,
    volume: Cell<f64>,
    /// A dónde se ha llevado con los controles, desde el principio.
    target: Cell<Option<f64>>,
    /// Por dónde iba y cuándo se movió por última vez.
    seen: Cell<(f64, f64)>,
}

impl Voice {
    fn broken(&self) -> bool {
        self.missing.get() || self.stream.get().is_some_and(Stream::broken)
    }

    fn first(&self) -> f64 {
        f64::from(self.clip.trim_start_ms) / 1000.0
    }

    fn play(&self, time: f64) {
        if self.over.replace(false) {
            self.cued.set(false);
        }
        self.wanted.set(true);
        self.seen.set((self.seen.get().0, time));
    }

    fn pause(&self) {
        self.wanted.set(false);
    }

    fn tick(&self, time: f64) {
        let Some(stream) = self.stream.get() else {
            return;
        };
        stream.tick();
        if !stream.ready() {
            return;
        }
        let start = seconds(self.first());
        if !self.cued.replace(true) && stream.position() != Some(start) {
            stream.seek(start);
            return;
        }
        if let Some(target) = self.target.take() {
            self.begun.set(true);
            stream.seek(seconds(self.first() + target));
            return;
        }
        if self.wanted.get() != self.running.get() {
            self.running.set(self.wanted.get());
            if self.wanted.get() {
                self.begun.set(true);
                stream.play();
            } else {
                stream.pause();
            }
        }
        if !self.running.get() {
            return;
        }
        let at = stream.position().map_or(0.0, |t| t.nseconds() as f64 / 1e9);
        if at != self.seen.get().0 {
            self.seen.set((at, time));
        }
        // Sin saber cuánto dura no se puede recortar el final.
        let last = self.last(stream);
        let trimmed = self.clip.trim_end_ms > 0 && last.is_some_and(|last| at >= last);
        if stream.ended() || trimmed {
            if self.clip.loop_play {
                self.cued.set(false);
            } else {
                self.pause();
                self.running.set(false);
                stream.pause();
                // «Rebobinar al terminar»: vuelve a verse su imagen. Si no, se queda en el final y
                // no se mueve de ahí hasta que se vuelva a pulsar.
                self.begun.set(!self.clip.rewind);
                self.over.set(true);
            }
        }
        self.loudness(gain(&self.clip, at - self.first(), last.map(|l| l - at)));
    }

    /// Dónde acaba, contando el recorte.
    fn last(&self, stream: &Stream) -> Option<f64> {
        let whole = stream.duration()?.nseconds() as f64 / 1e9;
        Some(whole - f64::from(self.clip.trim_end_ms) / 1000.0).filter(|l| *l > self.first())
    }

    fn status(&self) -> Option<Status> {
        let stream = self.stream.get().filter(|_| !self.broken())?;
        let at = || Some(stream.position()?.nseconds() as f64 / 1e9 - self.first());
        let length = self.last(stream).map_or(0.0, |last| last - self.first());
        let at = self.target.get().or_else(at).unwrap_or(0.0);
        Some(Status {
            playing: self.wanted.get(),
            at: at.clamp(0.0, length),
            length,
        })
    }

    fn loudness(&self, gain: f64) {
        if let Some(stream) = self.stream.get()
            && (gain - self.volume.replace(gain)).abs() > 1e-4
        {
            stream.volume(gain);
        }
    }

    fn sounding(&self) -> bool {
        self.wanted.get() && !self.broken()
    }

    fn frame(&self) -> Option<gdk::Texture> {
        let shown = self.clip.video && self.begun.get() && !self.broken();
        self.stream.get().filter(|_| shown)?.frame()
    }
}

fn seconds(t: f64) -> gstreamer::ClockTime {
    gstreamer::ClockTime::from_nseconds((t.max(0.0) * 1e9) as u64)
}

/// El volumen a `done` segundos del principio y `left` del final, con sus fundidos.
fn gain(clip: &MediaClip, done: f64, left: Option<f64>) -> f64 {
    let ramp = |at: f64, ms: u32| match ms {
        0 => 1.0,
        ms => (at * 1000.0 / f64::from(ms)).clamp(0.0, 1.0),
    };
    let out = left.map_or(1.0, |left| ramp(left, clip.fade_out_ms));
    clip.volume.clamp(0.0, 1.0) * ramp(done, clip.fade_in_ms) * out
}

/// Cómo va un vídeo o un sonido, en segundos y sin lo recortado.
pub struct Status {
    pub playing: bool,
    pub at: f64,
    pub length: f64,
}

/// Qué se ve de los vídeos y sonidos de la diapositiva.
#[derive(Clone, Default, PartialEq)]
pub struct Look {
    pub hidden: Vec<ShapeId>,
    /// Los vídeos que enseñan un fotograma en vez de su imagen.
    pub framed: Vec<ShapeId>,
    pub playable: Vec<ShapeId>,
}

pub struct Player {
    doc: Arc<Presentation>,
    folder: Option<PathBuf>,
    sources: RefCell<HashMap<MediaId, Source>>,
    voices: RefCell<Vec<Voice>>,
    slide: Cell<Option<usize>>,
}

impl Player {
    pub fn new(doc: Arc<Presentation>, folder: Option<PathBuf>) -> Rc<Self> {
        Rc::new(Self {
            doc,
            folder,
            sources: RefCell::default(),
            voices: RefCell::default(),
            slide: Cell::default(),
        })
    }

    /// Al entrar en una diapositiva: calla lo de la anterior, salvo lo que sigue sonando en las
    /// siguientes, y deja abierto lo de esta para que empiece sin esperar.
    pub fn enter(self: &Rc<Self>, slide: usize, backward: bool) {
        let transition = self
            .doc
            .slides
            .get(slide)
            .and_then(|s| s.transition.as_ref());
        let sound = transition.and_then(|t| t.sound).filter(|_| !backward);
        let hush = sound.is_some() || transition.is_some_and(|t| t.stop_sound);
        let items = items(&self.doc, slide);
        self.voices.borrow_mut().retain(|v| {
            v.sounding()
                && match v.owner {
                    Owner::Sound => !hush,
                    // El mismo número puede ser otro objeto en esta diapositiva.
                    Owner::Shape(id) => {
                        v.clip.play_across_slides
                            && items
                                .iter()
                                .find(|i| i.id == id)
                                .is_none_or(|i| i.clip.media == v.clip.media)
                    }
                }
        });
        self.slide.set(Some(slide));
        for item in &items {
            if self.voice(item.id, |_| ()).is_none() {
                self.open(Owner::Shape(item.id), &item.clip);
            }
        }
    }

    /// El sonido con el que entra la diapositiva.
    pub fn arrive(self: &Rc<Self>, time: f64) {
        let slide = self.slide.get().and_then(|i| self.doc.slides.get(i));
        let transition = slide.and_then(|s| s.transition.as_ref());
        if let Some((media, looped)) = transition.and_then(|t| Some((t.sound?, t.sound_loop))) {
            self.sound(media, looped, time);
        }
    }

    /// Lo que empieza solo en cuanto se ve la diapositiva.
    pub fn autoplay(&self, time: f64) {
        let Some(slide) = self.slide.get() else {
            return;
        };
        for item in items(&self.doc, slide).iter().filter(|i| i.clip.autoplay) {
            self.voice(item.id, |v| {
                if !v.sounding() {
                    v.play(time);
                }
            });
        }
    }

    pub fn obey(self: &Rc<Self>, what: What, time: f64) {
        match what {
            // Si ya suena, porque también empieza solo, no vuelve al principio.
            What::Play(id) => self.voice(id, |v| {
                if !v.sounding() {
                    v.over.set(v.begun.get());
                    v.play(time);
                }
            }),
            What::Toggle(id) => self.voice(id, |v| {
                if v.sounding() {
                    v.pause()
                } else {
                    v.play(time)
                }
            }),
            What::Stop(id) => self.voice(id, |v| {
                v.pause();
                v.over.set(v.begun.replace(false));
            }),
            What::Sound(media) => {
                self.sound(media, false, time);
                None
            }
        };
    }

    fn sound(self: &Rc<Self>, media: MediaId, looped: bool, time: f64) {
        self.voices.borrow_mut().retain(|v| v.owner != Owner::Sound);
        let clip = MediaClip {
            media,
            volume: 1.0,
            loop_play: looped,
            ..Default::default()
        };
        self.open(Owner::Sound, &clip);
        if let Some(voice) = self.voices.borrow().last() {
            voice.play(time);
        }
    }

    fn voice<T>(&self, id: ShapeId, run: impl FnOnce(&Voice) -> T) -> Option<T> {
        let voices = self.voices.borrow();
        voices.iter().find(|v| v.owner == Owner::Shape(id)).map(run)
    }

    fn open(self: &Rc<Self>, owner: Owner, clip: &MediaClip) {
        self.voices.borrow_mut().push(Voice {
            owner,
            clip: clip.clone(),
            stream: OnceCell::new(),
            wanted: Cell::new(false),
            cued: Cell::new(false),
            begun: Cell::new(false),
            running: Cell::new(false),
            over: Cell::new(false),
            missing: Cell::new(false),
            volume: Cell::new(-1.0),
            target: Cell::new(None),
            seen: Cell::new((0.0, 0.0)),
        });
        self.fetch(clip.media);
    }

    /// Prepara el archivo y se lo da a quien lo espera.
    fn fetch(self: &Rc<Self>, media: MediaId) {
        let known = self.sources.borrow().get(&media).cloned();
        if let Some(source) = known {
            return self.give(media, &source);
        }
        let item = self.doc.media(media);
        let source = match item {
            Some(item) if !item.data.is_empty() => {
                let (data, this) = (item.data.clone(), Rc::downgrade(self));
                glib::spawn_future_local(async move {
                    let file = gio::spawn_blocking(move || unnamed(&data)).await;
                    let Some(this) = this.upgrade() else { return };
                    let source = match file {
                        Ok(Ok(file)) => Source::Open(Rc::new(file)),
                        Ok(Err(error)) => {
                            eprintln!("petal: {error}");
                            Source::Missing
                        }
                        Err(_) => Source::Missing,
                    };
                    this.sources.borrow_mut().insert(media, source.clone());
                    this.give(media, &source);
                });
                Source::Loading
            }
            Some(item) => item
                .link
                .as_deref()
                .and_then(|link| linked(link, self.folder.as_deref()))
                .map_or(Source::Missing, Source::Linked),
            None => Source::Missing,
        };
        self.sources.borrow_mut().insert(media, source.clone());
        self.give(media, &source);
    }

    fn give(&self, media: MediaId, source: &Source) {
        let path = match source {
            Source::Loading => return,
            Source::Open(file) => {
                Some(PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())))
            }
            Source::Linked(path) => Some(path.clone()),
            Source::Missing => None,
        };
        let voices = self.voices.borrow();
        let waiting = voices.iter().filter(|v| v.clip.media == media);
        for voice in waiting.filter(|v| v.stream.get().is_none()) {
            let path: Option<&Path> = path.as_deref();
            match path.and_then(|path| Stream::open(path, voice.clip.video)) {
                Some(stream) => {
                    let _ = voice.stream.set(stream);
                    voice.loudness(gain(&voice.clip, 0.0, None));
                }
                None => voice.missing.set(true),
            }
        }
    }

    pub fn tick(&self, time: f64) {
        for voice in self.voices.borrow().iter().filter(|v| !v.broken()) {
            voice.tick(time);
        }
    }

    pub fn clear(&self) {
        self.slide.set(None);
        self.voices.borrow_mut().clear();
    }

    /// ¿Hay que esperar a que algo termine antes de pasar solo a la siguiente?
    pub fn holds(&self, time: f64) -> bool {
        self.voices.borrow().iter().any(|v| {
            matches!(v.owner, Owner::Shape(_))
                && v.sounding()
                && !v.clip.loop_play
                && !v.clip.play_across_slides
                && time - v.seen.get().1 < STALLED
        })
    }

    pub fn look(&self) -> Look {
        let mut look = Look::default();
        let Some(slide) = self.slide.get() else {
            return look;
        };
        for item in items(&self.doc, slide) {
            let state = self.voice(item.id, |v| {
                (v.frame().is_some(), v.sounding(), !v.broken())
            });
            let (framed, sounding, playable) = state.unwrap_or_default();
            if item.clip.hidden_during_show(framed && sounding) {
                look.hidden.push(item.id);
            } else if framed {
                look.framed.push(item.id);
            }
            if playable {
                look.playable.push(item.id);
            }
        }
        look
    }

    /// El vídeo que ocupa ahora toda la pantalla.
    pub fn full_screen(&self) -> Option<ShapeId> {
        self.voices.borrow().iter().find_map(|v| match v.owner {
            Owner::Shape(id) if v.clip.full_screen && v.sounding() && v.frame().is_some() => {
                Some(id)
            }
            _ => None,
        })
    }

    pub fn status(&self, id: ShapeId) -> Option<Status> {
        self.voice(id, Voice::status).flatten()
    }

    pub fn seek(&self, id: ShapeId, to: f64) {
        self.voice(id, |v| {
            v.over.set(false);
            v.target.set(Some(to));
        });
    }

    pub fn frame(&self, id: ShapeId) -> Option<gdk::Texture> {
        self.voice(id, Voice::frame).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::{Session, model::Animation};
    use serde_json::json;

    fn deck(
        animations: impl Fn(ShapeId, ShapeId) -> Vec<Animation>,
    ) -> (Presentation, [ShapeId; 3]) {
        let mut s = Session::with_new();
        let mut ids = [ShapeId(0); 3];
        for id in &mut ids {
            let rect = json!({"preset": "rect", "rect": [100, 400, 50, 50]});
            let shape = s.execute("shape.insert", &rect).unwrap();
            *id = ShapeId(shape["id"].as_u64().unwrap() as u32);
        }
        let mut doc = (*s.active().unwrap().doc).clone();
        let clip = MediaClip {
            video: true,
            hide_while_not_playing: true,
            ..Default::default()
        };
        let slide = Arc::make_mut(&mut doc.slides[0]);
        for shape in &mut slide.shapes {
            if shape.id == ids[1] {
                shape.kind = ShapeKind::Media(clip.clone());
            }
        }
        slide.animations = animations(ids[0], ids[1]);
        (doc, ids)
    }

    fn play(shape: ShapeId, effect: &str) -> Animation {
        Animation {
            shape,
            class: AnimClass::Media,
            effect: effect.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_click_step_plays_once_even_if_it_is_skipped() {
        let (doc, [_, video, _]) = deck(|_, video| vec![play(video, "play"), play(video, "stop")]);
        let timeline = ShowState::timeline(&doc, 0);
        let mut state = ShowState::new(&doc);
        let mut cues = Cues::new(&doc, &timeline, &state);
        assert!(cues.reach(&state, 0.0).is_empty());
        state.next(&doc);
        assert_eq!(cues.reach(&state, 0.0), [What::Play(video)]);
        assert!(cues.reach(&state, 0.5).is_empty());
        state.step_done(&doc);
        assert!(cues.reach(&state, 0.0).is_empty());
        // Dos avances entre un fotograma y otro.
        state.next(&doc);
        state.step_done(&doc);
        assert_eq!(cues.reach(&state, 0.0), [What::Stop(video)]);
        // Atrás no suena nada; al repetir el paso, sí.
        state.prev(&doc);
        assert!(cues.reach(&state, 0.0).is_empty());
        state.next(&doc);
        assert_eq!(cues.reach(&state, 0.0), [What::Stop(video)]);
    }

    #[test]
    fn a_pressed_shape_toggles_every_time() {
        let (doc, [button, video, _]) = deck(|button, video| {
            vec![Animation {
                trigger: Some(button),
                ..play(video, "pause")
            }]
        });
        let timeline = ShowState::timeline(&doc, 0);
        let mut state = ShowState::new(&doc);
        let mut cues = Cues::new(&doc, &timeline, &state);
        let under = [deckcraft_anim::HitShape {
            id: button,
            parent: None,
            is_group: false,
            link: None,
            under_pointer: true,
        }];
        for t in [1.0, 2.0, 3.0] {
            state.click(&doc, &timeline, &under, &|_| true, t, None);
            assert_eq!(cues.reach(&state, 0.0), [What::Toggle(video)]);
            state.tick(&timeline, t + 0.5);
            assert!(cues.reach(&state, 0.0).is_empty());
        }
        // Al volver a la diapositiva no se repite lo ya pulsado.
        assert!(
            Cues::new(&doc, &timeline, &state)
                .reach(&state, 0.0)
                .is_empty()
        );
    }

    #[test]
    fn a_video_leaves_the_rest_below_and_above() {
        let (doc, [first, video, last]) = deck(|_, _| vec![]);
        let (below, above) = around(&doc, 0, &[video]);
        assert!(below.ends_with(&[first, video]));
        assert_eq!(above, [last]);
        assert_eq!(around(&doc, 0, &[]), (vec![], vec![]));
        assert_eq!(hidden(&doc, &[0]), [video]);
    }

    #[test]
    fn a_linked_file_is_looked_for_next_to_the_presentation() {
        let folder = std::env::temp_dir().join(glib::uuid_string_random());
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("mi clase.wmv");
        std::fs::write(&file, "x").unwrap();
        for link in [
            r"file:///C:\Users\ana\mi%20clase.wmv",
            "mi%20clase.wmv",
            "file://localhost/Volumes/ana/mi%20clase.wmv",
        ] {
            assert_eq!(linked(link, Some(&folder)).as_ref(), Some(&file));
            assert_eq!(linked(link, None), None);
        }
        assert_eq!(
            linked("https://www.youtube.com/embed/x", Some(&folder)),
            None
        );
        assert_eq!(linked("otro.wmv", Some(&folder)), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_volume_fades_in_and_out() {
        let clip = MediaClip {
            volume: 0.8,
            fade_in_ms: 1000,
            fade_out_ms: 2000,
            ..Default::default()
        };
        let at = |done, left| gain(&clip, done, left);
        assert_eq!(at(0.0, None), 0.0);
        assert!((at(0.5, Some(9.0)) - 0.4).abs() < 1e-9);
        assert!((at(5.0, Some(1.0)) - 0.4).abs() < 1e-9);
        assert!((at(5.0, None) - 0.8).abs() < 1e-9);
    }
}
