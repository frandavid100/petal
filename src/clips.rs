//! Añadir vídeos y sonidos y cambiar cómo se reproducen.
//!
//! El motor sabe insertarlos, pero lee el archivo en el hilo de la interfaz y solo saca la portada
//! de lo que él descodifica. Aquí el archivo se abre con lo mismo que lo reproducirá al presentar
//! (`show/stream.rs`), y nada de eso se carga hasta que se añade uno.
use std::{
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

use deckcraft_engine::{
    Selection,
    geom::Xfrm,
    model::{
        AnimClass, AnimStart, Animation, MediaClip, MediaId, PhType, Presentation, Shape, ShapeId,
        ShapeKind, find_shape_mut,
        text::{Action, Hyperlink},
    },
    shapes_mut,
};
use gtk::{cairo, gdk, gdk_pixbuf, gio, glib, prelude::*};

use crate::{
    engine, files, placeholder,
    show::stream::{Origin, Stream},
    t,
    tab::Tab,
};

/// Lo que cabe en un archivo. El motor no vuelve a leer una pieza de más de 512 MiB ni una
/// presentación de más de 2 GiB: lo que pase de ahí se perdería al abrirla.
const LARGEST: u64 = 500 << 20;
const LARGEST_DECK: u64 = 1900 << 20;

/// Lo que se espera a que un archivo se abra o llegue a otro punto.
const PATIENCE: Duration = Duration::from_secs(8);

/// El lado mayor de la portada, en píxeles.
const COVER: i32 = 1280;

/// El volumen con el que PowerPoint añade un vídeo. Al no ser el que se da por supuesto, el archivo
/// lleva el apartado que dice cómo se reproduce, sin el que PowerPoint no enseña los controles.
const VOLUME: f64 = 0.8;

/// La extensión, el tipo y si lo reproduce el PowerPoint de hoy, según la ayuda de Microsoft: WMV,
/// AVI, MPEG, WMA y AIFF están en retirada, y de MKV, OGG y FLAC no dice nada.
const VIDEOS: [(&str, &str, bool); 14] = [
    ("mp4", "video/mp4", true),
    ("m4v", "video/mp4", true),
    ("mov", "video/quicktime", true),
    ("webm", "video/webm", true),
    ("mkv", "video/x-matroska", false),
    ("wmv", "video/x-ms-wmv", false),
    ("asf", "video/x-ms-wmv", false),
    ("avi", "video/x-msvideo", false),
    ("mpg", "video/mpeg", false),
    ("mpeg", "video/mpeg", false),
    ("ogv", "video/ogg", false),
    ("3gp", "video/3gpp", false),
    ("ts", "video/mp2t", false),
    ("mts", "video/mp2t", false),
];
const SOUNDS: [(&str, &str, bool); 11] = [
    ("mp3", "audio/mpeg", true),
    ("m4a", "audio/mp4", true),
    ("aac", "audio/aac", true),
    ("wav", "audio/wav", true),
    ("wma", "audio/x-ms-wma", false),
    ("ogg", "audio/ogg", false),
    ("oga", "audio/ogg", false),
    ("opus", "audio/ogg", false),
    ("flac", "audio/flac", false),
    ("aif", "audio/aiff", false),
    ("aiff", "audio/aiff", false),
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Format {
    video: bool,
    mime: &'static str,
    powerpoint: bool,
}

fn format(path: &Path) -> Option<Format> {
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    let find = |list: &[(&str, &'static str, bool)], video| {
        let (_, mime, powerpoint) = list.iter().find(|(e, ..)| *e == extension)?;
        Some(Format {
            video,
            mime,
            powerpoint: *powerpoint,
        })
    };
    find(&VIDEOS, true).or_else(|| find(&SOUNDS, false))
}

/// ¿Es un vídeo o un sonido que se pueda añadir?
pub fn is_clip(path: &Path) -> bool {
    format(path).is_some()
}

fn filters(video: bool) -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(if video { t!("Videos") } else { t!("Sounds") }));
    let list: &[(&str, &str, bool)] = if video { &VIDEOS } else { &SOUNDS };
    for (extension, ..) in list {
        filter.add_suffix(extension);
    }
    files::list(filter)
}

/// Lo que se sabe de un archivo después de abrirlo.
#[derive(Default)]
struct Look {
    plays: bool,
    /// La portada en PNG y las medidas del vídeo. Nada si no se ve.
    cover: Option<(Vec<u8>, i32, i32)>,
    duration_ms: u32,
}

async fn wait(stream: &Stream) -> bool {
    let start = Instant::now();
    while start.elapsed() < PATIENCE && !stream.broken() {
        stream.tick();
        if stream.ready() {
            return true;
        }
        glib::timeout_future(Duration::from_millis(15)).await;
    }
    false
}

async fn look(path: &Path, video: bool) -> Look {
    let Some(stream) = Stream::open(Origin::File(path.to_owned()), video) else {
        return Look::default();
    };
    if !wait(&stream).await {
        return Look::default();
    }
    let duration = stream.duration().unwrap_or_default();
    let mut look = Look {
        plays: true,
        cover: None,
        duration_ms: duration.mseconds().try_into().unwrap_or(0),
    };
    // Muchos vídeos empiezan en negro: la portada es el primer fotograma en el que se vea algo.
    let mut best: Option<(f64, Frame)> = None;
    let second = gstreamer::ClockTime::SECOND;
    let places = [second, duration / 10, duration * 3 / 10, duration / 2];
    for at in [None].into_iter().chain(places.map(Some)) {
        if let Some(at) = at {
            if at.is_zero() || at >= duration {
                continue;
            }
            stream.seek(at);
            if !wait(&stream).await {
                break;
            }
        }
        let Some(frame) = stream.frame().map(|texture| Frame::new(&texture)) else {
            break;
        };
        let detail = frame.detail();
        if best.as_ref().is_none_or(|(most, _)| detail > *most) {
            best = Some((detail, frame));
        }
        if detail > PLAIN {
            break;
        }
    }
    if let Some((_, frame)) = best {
        let (width, height) = (frame.width, frame.height);
        let cover = gio::spawn_blocking(move || frame.png())
            .await
            .ok()
            .flatten();
        look.cover = cover.map(|png| (png, width, height));
    }
    look
}

/// Por debajo, el fotograma es casi de un solo color.
const PLAIN: f64 = 12.0;

struct Frame {
    data: glib::Bytes,
    stride: usize,
    width: i32,
    height: i32,
}

impl Frame {
    fn new(texture: &gdk::Texture) -> Self {
        let mut loader = gdk::TextureDownloader::new(texture);
        loader.set_format(gdk::MemoryFormat::R8g8b8);
        let (data, stride) = loader.download_bytes();
        Self {
            data,
            stride,
            width: texture.width(),
            height: texture.height(),
        }
    }

    /// Cuánto cambia la claridad de un punto a otro (desviación típica, de 0 a 128).
    fn detail(&self) -> f64 {
        let (width, height) = (self.width as usize, self.height as usize);
        let (mut n, mut sum, mut squares) = (0.0, 0.0, 0.0);
        for y in (0..height).step_by((height / 60).max(1)) {
            for x in (0..width).step_by((width / 60).max(1)) {
                let at = y * self.stride + x * 3;
                let Some([r, g, b]) = self.data.get(at..at + 3) else {
                    continue;
                };
                let light = 0.3 * f64::from(*r) + 0.59 * f64::from(*g) + 0.11 * f64::from(*b);
                n += 1.0;
                sum += light;
                squares += light * light;
            }
        }
        let n = f64::max(n, 1.0);
        (squares / n - (sum / n).powi(2)).max(0.0).sqrt()
    }

    fn png(&self) -> Option<Vec<u8>> {
        let whole = gdk_pixbuf::Pixbuf::from_bytes(
            &self.data,
            gdk_pixbuf::Colorspace::Rgb,
            false,
            8,
            self.width,
            self.height,
            self.stride as i32,
        );
        let scale = f64::from(COVER) / f64::from(self.width.max(self.height));
        let side = |n: i32| ((f64::from(n) * scale).round() as i32).max(1);
        let small = if scale < 1.0 {
            let smooth = gdk_pixbuf::InterpType::Bilinear;
            whole.scale_simple(side(self.width), side(self.height), smooth)?
        } else {
            whole
        };
        small.save_to_bufferv("png", &[]).ok()
    }
}

/// La imagen de un sonido, o la de un vídeo del que no se ve ninguna. Sin una, PowerPoint no
/// enseñaría nada en su sitio.
fn drawn_cover(video: bool) -> Option<Vec<u8>> {
    let (width, height) = if video { (1280, 720) } else { (256, 256) };
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        cr.set_source_rgb(0.16, 0.15, 0.19);
        if video {
            cr.paint().ok()?;
            cr.translate(640.0, 360.0);
            cr.scale(1.6, 1.6);
        } else {
            cr.translate(128.0, 128.0);
            cr.arc(0.0, 0.0, 124.0, 0.0, std::f64::consts::TAU);
            cr.fill().ok()?;
        }
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_width(12.0);
        if video {
            for (i, (x, y)) in [(-30.0, -42.0), (42.0, 0.0), (-30.0, 42.0)]
                .into_iter()
                .enumerate()
            {
                if i == 0 {
                    cr.move_to(x, y)
                } else {
                    cr.line_to(x, y)
                }
            }
            cr.close_path();
            cr.fill_preserve().ok()?;
            cr.stroke().ok()?;
        } else {
            let speaker = [
                (-62.0, -20.0),
                (-36.0, -20.0),
                (-4.0, -48.0),
                (-4.0, 48.0),
                (-36.0, 20.0),
                (-62.0, 20.0),
            ];
            for (x, y) in speaker {
                cr.line_to(x, y);
            }
            cr.close_path();
            cr.fill_preserve().ok()?;
            cr.stroke().ok()?;
            for radius in [30.0, 58.0] {
                cr.new_sub_path();
                cr.arc(4.0, 0.0, radius, -0.8, 0.8);
                cr.stroke().ok()?;
            }
        }
    }
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let texture = gdk::MemoryTexture::new(
        width,
        height,
        if cfg!(target_endian = "little") {
            gdk::MemoryFormat::B8g8r8a8Premultiplied
        } else {
            gdk::MemoryFormat::A8r8g8b8Premultiplied
        },
        &glib::Bytes::from(&*data),
        stride,
    );
    Some(texture.save_to_png_bytes().to_vec())
}

/// Pregunta qué archivo añadir.
pub fn choose(tab: &Rc<Tab>, video: bool) {
    let tab = tab.clone();
    glib::spawn_future_local(async move {
        let dialog = gtk::FileDialog::builder()
            .title(if video {
                t!("Choose a Video")
            } else {
                t!("Choose a Sound")
            })
            .filters(&filters(video))
            .build();
        let window = tab.window().map(|w| w.window.clone());
        if let Ok(file) = dialog.open_future(window.as_ref()).await
            && let Some(path) = file.path()
        {
            add(&tab, path).await;
            tab.canvas.grab_focus();
        }
    });
}

/// Añade un vídeo o un sonido a la diapositiva a la vista, y dice lo que convenga saber de él.
pub async fn add(tab: &Rc<Tab>, path: PathBuf) {
    let uid = tab.uid.get();
    match insert(uid, path).await {
        Ok(Some(note)) => tab.toast(note),
        Ok(None) => {}
        Err(note) => tab.toast(note),
    }
    if tab.uid.get() == uid {
        tab.changed();
    }
}

/// Devuelve lo que hay que contar, tanto si se ha añadido como si no.
async fn insert(uid: u64, path: PathBuf) -> Result<Option<&'static str>, &'static str> {
    let Some(format) = format(&path) else {
        return Err(t!("This file isn’t a video or a sound that Petal knows."));
    };
    let unreadable = || t!("The file couldn’t be read.");
    let size = path.metadata().map_err(|_| unreadable())?.len();
    let used = |d: &deckcraft_engine::DocState| -> u64 {
        d.doc.media.iter().map(|m| m.data.len() as u64).sum()
    };
    let used = engine::read(uid, used).ok_or_else(unreadable)?;
    if size > LARGEST || used + size > LARGEST_DECK {
        return Err(t!(
            "It’s too large. A video or a sound can take up to 500 MB."
        ));
    }
    let look = look(&path, format.video).await;
    let plays = look.plays && (look.cover.is_some() || !format.video);
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let data = gio::spawn_blocking(move || std::fs::read(path)).await;
    let data = data.ok().and_then(Result::ok).filter(|d| !d.is_empty());
    let data = data.ok_or_else(unreadable)?;
    let found = look.cover.as_ref().map(|(_, w, h)| (*w, *h));
    let cover = match look.cover {
        Some((png, ..)) => Some(png),
        None => drawn_cover(format.video),
    };
    let clip = MediaClip {
        video: format.video,
        volume: VOLUME,
        duration_ms: look.duration_ms,
        width: found.map_or(0, |(w, _)| w as u32),
        height: found.map_or(0, |(_, h)| h as u32),
        ..Default::default()
    };
    put(uid, clip, (&name, format.mime, data), cover)
        .ok_or_else(|| t!("That can’t be done here."))?;
    Ok(match (plays, format.powerpoint) {
        (false, _) => Some(t!("Added, but it can’t be played on this computer.")),
        (true, false) if format.video => Some(t!(
            "PowerPoint may not play this kind of video. MP4 is the safest."
        )),
        (true, false) => Some(t!(
            "PowerPoint may not play this kind of sound. MP3 is the safest."
        )),
        (true, true) => None,
    })
}

/// Pone el objeto en la diapositiva y lo deja elegido.
fn put(
    uid: u64,
    mut clip: MediaClip,
    (name, mime, data): (&str, &str, Vec<u8>),
    cover: Option<Vec<u8>>,
) -> Option<ShapeId> {
    let spot = clip
        .video
        .then(|| placeholder::find(uid, PhType::Media))
        .flatten();
    let label = if clip.video {
        "Video from File…"
    } else {
        "Audio from File…"
    };
    let id = engine::step(uid, label, |doc, selection| {
        let place = place(doc, &clip);
        clip.media = doc.add_media(name, mime, data)?;
        if let Some(png) = cover {
            clip.poster = Some(doc.add_media("cover.png", "image/png", png)?);
        }
        let id = ShapeId(doc.alloc_id()?);
        let shape = Shape {
            id,
            // Como PowerPoint. La descripción se deja por escribir: el nombre no lo es.
            name: name.into(),
            xfrm: Some(place),
            kind: ShapeKind::Media(clip),
            click: Some(Hyperlink {
                action: Action::PlayMedia,
                tooltip: String::new(),
                highlight_click: false,
                sound: None,
                stop_sound: false,
                zoom_return: None,
                text_color: None,
            }),
            ..Default::default()
        };
        shapes_mut(doc, selection)?.push(shape);
        selection.shapes = vec![id];
        selection.text = None;
        Some(id)
    })?;
    if let Some(spot) = spot {
        placeholder::fill(uid, spot, id);
    }
    Some(id)
}

/// Para las pruebas al azar: un vídeo o un sonido cualquiera, sin elegir archivo.
#[cfg(test)]
pub fn put_any(uid: u64, video: bool) -> Option<()> {
    let clip = MediaClip {
        video,
        volume: VOLUME,
        ..Default::default()
    };
    let (name, mime) = if video {
        ("prueba.mp4", "video/mp4")
    } else {
        ("prueba.mp3", "audio/mpeg")
    };
    put(uid, clip, (name, mime, vec![1, 2, 3]), drawn_cover(video)).map(|_| ())
}

/// Un vídeo, a su tamaño si cabe; un sonido, pequeño. En el centro.
fn place(doc: &Presentation, clip: &MediaClip) -> Xfrm {
    let slide = doc.slide_size;
    let (w, h) = match (clip.video, clip.width, clip.height) {
        (false, ..) => (54.0, 54.0),
        (_, 0, _) | (_, _, 0) => (slide.width * 0.6, slide.width * 0.6 * 9.0 / 16.0),
        (_, w, h) => (f64::from(w) * 0.75, f64::from(h) * 0.75),
    };
    let fit = (slide.width * 0.9 / w).min(slide.height * 0.9 / h).min(1.0);
    let (w, h) = (w * fit, h * fit);
    Xfrm::new((slide.width - w) / 2.0, (slide.height - h) / 2.0, w, h)
}

/// El vídeo o el sonido elegido, si es lo único elegido.
pub fn selected(uid: u64) -> Option<(ShapeId, MediaClip)> {
    engine::read(uid, |d| {
        let [id] = d.selection.shapes[..] else {
            return None;
        };
        match &d.shape(id)?.kind {
            ShapeKind::Media(clip) => Some((id, clip.clone())),
            _ => None,
        }
    })
    .flatten()
}

/// Cambia el elegido, y con él las animaciones de su diapositiva.
fn change(uid: u64, label: &str, run: impl FnOnce(&mut MediaClip)) -> Option<()> {
    let (id, _) = selected(uid)?;
    engine::step(uid, label, |doc, selection| {
        let shape = shapes_mut(doc, selection).and_then(|shapes| find_shape_mut(shapes, id))?;
        let ShapeKind::Media(clip) = &mut shape.kind else {
            return None;
        };
        let before = clip.autoplay;
        run(clip);
        let now = clip.autoplay;
        if before != now {
            starts(doc, selection, id, now);
        }
        Some(())
    })
}

/// ¿Es la animación que pone en marcha `id` sin que nadie pulse?
fn is_start(a: &Animation, id: ShapeId) -> bool {
    a.shape == id
        && a.class == AnimClass::Media
        && a.effect == "play"
        && a.trigger.is_none()
        && a.start != AnimStart::OnClick
}

/// PowerPoint pone en marcha un vídeo con una animación: la primera, para que empiece al salir la
/// diapositiva aunque haya otras que esperen un clic.
fn starts(doc: &mut Presentation, selection: &Selection, id: ShapeId, on: bool) {
    let Some(slide) = doc.slides.get_mut(selection.slide) else {
        return;
    };
    if slide.shape(id).is_none() {
        return;
    }
    let slide = Arc::make_mut(slide);
    slide.animations.retain(|a| !is_start(a, id));
    if on {
        let play = Animation {
            shape: id,
            class: AnimClass::Media,
            effect: "play".into(),
            start: AnimStart::WithPrevious,
            duration_ms: 1,
            preset_id: Some(1),
            preset_subtype: Some(0),
            ..Default::default()
        };
        slide.animations.insert(0, play);
    }
}

/// Después de cambiar las animaciones de una diapositiva: deja de empezar solo lo que ha perdido la
/// animación que lo ponía en marcha. `before` son las que había.
pub fn follow(doc: &mut Arc<Presentation>, slide: usize, before: &[Animation]) {
    fn walk(shapes: &mut [Shape], stopped: &[ShapeId]) {
        for shape in shapes {
            match &mut shape.kind {
                ShapeKind::Media(clip) if stopped.contains(&shape.id) => clip.autoplay = false,
                ShapeKind::Group { children, .. } => walk(children, stopped),
                _ => {}
            }
        }
    }
    let Some(now) = doc.slides.get(slide).map(|s| &s.animations) else {
        return;
    };
    let stopped: Vec<ShapeId> = before
        .iter()
        .filter(|a| is_start(a, a.shape) && !now.iter().any(|n| is_start(n, a.shape)))
        .map(|a| a.shape)
        .collect();
    if !stopped.is_empty() {
        let slide = &mut Arc::make_mut(doc).slides[slide];
        walk(&mut Arc::make_mut(slide).shapes, &stopped);
    }
}

fn is_background(clip: &MediaClip) -> bool {
    !clip.video && clip.play_across_slides && clip.hide_while_not_playing
}

/// Música de fondo, como la de PowerPoint: empieza sola, se repite, sigue en las demás diapositivas
/// y no se ve.
fn set_background(clip: &mut MediaClip, on: bool) {
    clip.autoplay = on;
    clip.loop_play = on;
    clip.play_across_slides = on;
    clip.hide_while_not_playing = on;
}

/// Las acciones del menú. En gris cuando lo elegido no es un vídeo o un sonido.
pub struct Actions {
    auto: gio::SimpleAction,
    repeat: gio::SimpleAction,
    background: gio::SimpleAction,
    cover: gio::SimpleAction,
    alt: gio::SimpleAction,
}

impl Actions {
    pub fn new() -> Self {
        let plain = |name| gio::SimpleAction::new(name, None);
        let switch = |name| gio::SimpleAction::new_stateful(name, None, &false.to_variant());
        Self {
            auto: switch("clip-auto"),
            repeat: switch("clip-repeat"),
            background: switch("clip-background"),
            cover: plain("clip-cover"),
            alt: plain("clip-alt-text"),
        }
    }

    pub fn install(&self, tab: &Weak<Tab>, group: &gio::SimpleActionGroup) {
        let on = |action: &gio::SimpleAction, run: fn(&Rc<Tab>)| {
            let tab = tab.clone();
            action.connect_activate(move |_, _| {
                if let Some(tab) = tab.upgrade() {
                    run(&tab);
                }
            });
            group.add_action(action);
        };
        let switch = |action: &gio::SimpleAction, run: fn(&mut MediaClip)| {
            let tab = tab.clone();
            action.connect_activate(move |_, _| {
                if let Some(tab) = tab.upgrade() {
                    change(tab.uid.get(), "Playback", run);
                    tab.changed();
                }
            });
            group.add_action(action);
        };
        switch(&self.auto, |clip| clip.autoplay = !clip.autoplay);
        switch(&self.repeat, |clip| clip.loop_play = !clip.loop_play);
        switch(&self.background, |clip| {
            set_background(clip, !is_background(clip))
        });
        on(&self.cover, choose_cover);
        on(&self.alt, Tab::alt_text);
        on(&gio::SimpleAction::new("video-add", None), |tab| {
            choose(tab, true);
        });
        on(&gio::SimpleAction::new("sound-add", None), |tab| {
            choose(tab, false);
        });
    }

    pub fn sync(&self, uid: u64) {
        let clip = selected(uid).map(|(_, clip)| clip);
        let video = clip.as_ref().map(|c| c.video);
        for action in [&self.auto, &self.repeat, &self.alt] {
            action.set_enabled(clip.is_some());
        }
        self.background.set_enabled(video == Some(false));
        self.cover.set_enabled(video == Some(true));
        let set = |action: &gio::SimpleAction, on: fn(&MediaClip) -> bool| {
            action.set_state(&clip.as_ref().is_some_and(on).to_variant());
        };
        set(&self.auto, |c| c.autoplay);
        set(&self.repeat, |c| c.loop_play);
        set(&self.background, is_background);
    }
}

fn choose_cover(tab: &Rc<Tab>) {
    let Some((id, _)) = selected(tab.uid.get()) else {
        return;
    };
    let tab = tab.clone();
    glib::spawn_future_local(async move {
        let dialog = gtk::FileDialog::builder()
            .title(t!("Choose an Image"))
            .filters(&files::images())
            .build();
        let window = tab.window().map(|w| w.window.clone());
        let Ok(file) = dialog.open_future(window.as_ref()).await else {
            return;
        };
        let uid = tab.uid.get();
        // El diálogo no deja usar la ventana, pero la selección puede haber cambiado por otro lado.
        if let Some(path) = file.path()
            && selected(uid).is_some_and(|(now, _)| now == id)
            && let Err(error) = set_cover(uid, id, &path)
        {
            tab.refuse(&error);
        }
        tab.changed();
        tab.canvas.grab_focus();
    });
}

fn set_cover(uid: u64, id: ShapeId, path: &Path) -> Result<(), String> {
    let media = picture(path)?;
    engine::step(uid, "Poster Frame", |doc, selection| {
        let cover: MediaId = doc.add_media(&media.0, &media.1, media.2)?;
        let shape = shapes_mut(doc, selection).and_then(|shapes| find_shape_mut(shapes, id))?;
        let place = shape.xfrm?;
        let ShapeKind::Media(clip) = &mut shape.kind else {
            return None;
        };
        clip.poster = Some(cover);
        // El recorte era de la otra imagen. Esta llena el recuadro sin deformarse.
        clip.crop = filling(media.3, (place.w, place.h));
        Some(())
    })
    .ok_or_else(|| "no se ha podido cambiar la portada".into())
}

/// El nombre, el tipo, los datos y las medidas de una imagen.
type Picture = (String, String, Vec<u8>, (f64, f64));

/// Lee una imagen con el motor, en una presentación aparte: él sabe cuáles se pueden usar.
fn picture(path: &Path) -> Result<Picture, String> {
    use deckcraft_engine::Session;
    let mut aside = Session::with_new();
    let params = serde_json::json!({"path": path.to_string_lossy()});
    let new = aside.execute("insert.picture", &params);
    let new = new.map_err(|e| e.to_string())?;
    let found = || {
        let d = aside.active()?;
        let shape = d.shape(ShapeId(new["id"].as_u64()? as u32))?;
        let ShapeKind::Picture { fill } = &shape.kind else {
            return None;
        };
        let item = d.doc.media(fill.media)?;
        let size = shape.xfrm.map(|x| (x.w, x.h))?;
        let data = (*item.data).clone();
        Some((item.name.clone(), item.content_type.clone(), data, size))
    };
    found().ok_or_else(|| "no es una imagen".into())
}

/// El recorte con el que una imagen de ese tamaño llena un recuadro.
fn filling((iw, ih): (f64, f64), (w, h): (f64, f64)) -> [f64; 4] {
    let (x, y) = (w / iw.max(1e-9), h / ih.max(1e-9));
    let side = |part: f64| ((1.0 - part / x.max(y).max(1e-9)) / 2.0).max(0.0);
    [side(x), side(y), side(x), side(y)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::cmd::file;
    use serde_json::json;

    fn deck(layout: &str) -> u64 {
        engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.execute("slide.new", &json!({"layout": layout})).unwrap();
            s.active().unwrap().uid
        })
    }

    fn clip(video: bool) -> MediaClip {
        MediaClip {
            video,
            volume: VOLUME,
            width: 1920,
            height: 1080,
            ..Default::default()
        }
    }

    fn animations(uid: u64) -> Vec<Animation> {
        engine::read(uid, |d| d.doc.slides[d.selection.slide].animations.clone()).unwrap()
    }

    /// Guarda y vuelve a abrir, y exige que no cambie nada.
    fn again(uid: u64) -> MediaClip {
        let doc = engine::read(uid, |d| d.doc.clone()).unwrap();
        let bytes = file::save_bytes(&doc, "pptx").unwrap();
        let back = file::loaded_file("a.pptx", &bytes).unwrap().doc;
        let twice = file::save_bytes(&back, "pptx").unwrap();
        let slide = |bytes: &[u8]| {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
            let mut xml = String::new();
            let mut part = zip.by_name("ppt/slides/slide2.xml").unwrap();
            std::io::Read::read_to_string(&mut part, &mut xml).unwrap();
            // Lo que solo está escrito de otra manera.
            let known = " xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
            xml.replace(&format!("<p:timing{known}>"), "<p:timing>")
                .replace("<a:p></a:p>", "<a:p/>")
        };
        assert_eq!(slide(&bytes), slide(&twice));
        let slide = &back.slides[1];
        assert_eq!(slide.animations.len(), animations(uid).len());
        let found = slide.shapes.iter().find_map(|s| match &s.kind {
            ShapeKind::Media(clip) => Some(clip.clone()),
            _ => None,
        });
        let found = found.unwrap();
        assert!(back.media(found.media).is_some_and(|m| m.data.len() == 9));
        assert!(found.poster.is_some_and(|p| back.media(p).is_some()));
        found
    }

    fn add(uid: u64, video: bool) -> ShapeId {
        let (name, mime) = if video {
            ("a.mp4", "video/mp4")
        } else {
            ("a.mp3", "audio/mpeg")
        };
        let data = b"contenido"[..].to_vec();
        put(uid, clip(video), (name, mime, data), drawn_cover(video)).unwrap()
    }

    #[test]
    fn a_new_video_is_one_step_and_survives_the_file() {
        let uid = deck("Blank");
        let steps = |uid| engine::read(uid, |d| d.history.undo.len()).unwrap();
        let before = steps(uid);
        let id = add(uid, true);
        assert_eq!(steps(uid), before + 1);
        let place = engine::read(uid, |d| d.shape(id).unwrap().xfrm.unwrap()).unwrap();
        assert!((place.w / place.h - 16.0 / 9.0).abs() < 0.01);
        let back = again(uid);
        assert!(back.video && !back.autoplay && !back.loop_play);
        engine::run(uid, "edit.undo", json!({})).unwrap();
        assert!(engine::read(uid, |d| d.shape(id).is_none() && d.doc.media.is_empty()).unwrap());
    }

    #[test]
    fn a_video_takes_an_empty_placeholder_and_a_sound_does_not() {
        for (video, left) in [(true, 2), (false, 3)] {
            let uid = deck("Title and Content");
            let id = add(uid, video);
            let (count, ph) = engine::read(uid, |d| {
                (d.shapes().len(), d.shape(id).unwrap().ph.is_some())
            })
            .unwrap();
            assert_eq!((count, ph), (left, video));
            again(uid);
        }
    }

    #[test]
    fn it_starts_by_itself_or_stops_doing_so() {
        let uid = deck("Blank");
        let id = add(uid, true);
        for on in [true, false, true] {
            change(uid, "Playback", |clip| clip.autoplay = on).unwrap();
            assert_eq!(
                animations(uid).iter().filter(|a| is_start(a, id)).count(),
                usize::from(on)
            );
            assert_eq!(again(uid).autoplay, on);
        }
        // Quitar la animación a mano también lo para.
        let old = animations(uid);
        engine::with(uid, |s| {
            let state = s.active_mut().unwrap();
            let slide = state.selection.slide;
            Arc::make_mut(&mut Arc::make_mut(&mut state.doc).slides[slide])
                .animations
                .clear();
            follow(&mut state.doc, slide, &old);
        });
        assert!(!selected(uid).unwrap().1.autoplay && !again(uid).autoplay);
    }

    #[test]
    fn background_music() {
        let uid = deck("Blank");
        add(uid, false);
        change(uid, "Playback", |clip| set_background(clip, true)).unwrap();
        let back = again(uid);
        assert!(is_background(&back) && back.autoplay && back.loop_play && !back.video);
        change(uid, "Playback", |clip| set_background(clip, false)).unwrap();
        let back = again(uid);
        assert!(!back.play_across_slides && !back.hide_while_not_playing && !back.autoplay);
    }

    #[test]
    fn a_cover_fills_the_frame() {
        assert_eq!(
            filling((100.0, 100.0), (200.0, 100.0)),
            [0.0, 0.25, 0.0, 0.25]
        );
        assert_eq!(filling((160.0, 90.0), (320.0, 180.0)), [0.0; 4]);
    }

    /// Con archivos de verdad: `PETAL_CLIPS=<carpeta> cargo test clips_from_files -- --ignored`.
    /// `packaging/samples.sh` los crea. Deja las portadas junto a ellos.
    #[test]
    #[ignore]
    fn clips_from_files() {
        let folder = PathBuf::from(std::env::var("PETAL_CLIPS").unwrap());
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| is_clip(p))
            .collect();
        paths.sort();
        for path in paths {
            let uid = deck("Blank");
            let start = Instant::now();
            let context = glib::MainContext::default();
            let note = context.block_on(insert(uid, path.clone()));
            let (_, clip) = selected(uid).unwrap();
            println!(
                "{:14} {:4} ms {}x{} {} ms: {note:?}",
                path.file_name().unwrap().display(),
                start.elapsed().as_millis(),
                clip.width,
                clip.height,
                clip.duration_ms,
            );
            let cover = engine::read(uid, |d| {
                d.doc.media(clip.poster.unwrap()).unwrap().data.clone()
            });
            std::fs::write(path.with_added_extension("png"), &*cover.unwrap()).unwrap();
        }
    }
}
