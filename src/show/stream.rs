//! Un vídeo o un sonido abierto con GStreamer. No usa el reproductor de GTK: el que lleva la
//! plataforma de GNOME 50 cierra la aplicación al abrir algunos MP3 (una aserción de decodebin3).
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use crate::graphics;
use gstreamer as gst;
use gstreamer::{ClockTime, MessageView, SeekFlags, State, prelude::*};
use gstreamer_app::{AppSink, AppSrc, AppSrcCallbacks, AppStreamType};
use gstreamer_video::{VideoCapsBuilder, VideoFormat, VideoFrameRef, VideoInfo, prelude::*};
use gtk::{gdk, glib};

/// De dónde se lee.
pub enum Origin {
    /// Un archivo enlazado.
    File(PathBuf),
    /// Lo que está dentro de la presentación. No se copia ni pasa por el disco: puede ser de una con
    /// contraseña.
    Memory(Arc<Vec<u8>>),
}

/// Lo que se entrega de una vez si no pide una cantidad.
const CHUNK: usize = 1 << 20;

/// Da `data` a GStreamer según lo pide, desde el punto que pida.
fn serve(source: &AppSrc, data: Arc<Vec<u8>>) {
    struct Shared(Arc<Vec<u8>>);
    impl AsRef<[u8]> for Shared {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }
    let size = data.len();
    source.set_format(gst::Format::Bytes);
    source.set_stream_type(AppStreamType::RandomAccess);
    source.set_size(size as i64);
    let whole = gst::Buffer::from_slice(Shared(data));
    let at = Arc::new(AtomicUsize::new(0));
    let next = at.clone();
    source.set_callbacks(
        AppSrcCallbacks::builder()
            .need_data(move |source, wanted| {
                let start = at.load(Relaxed);
                // Ni más ni menos de lo que pide: si falta algo, lo da por cortado. `u32::MAX` es
                // que le da igual.
                let wanted = match wanted {
                    0 | u32::MAX => CHUNK,
                    wanted => wanted as usize,
                };
                let end = size.min(start.saturating_add(wanted));
                if start >= end {
                    let _ = source.end_of_stream();
                    return;
                }
                // Un trozo del mismo bloque de memoria.
                if let Ok(mut part) = whole.copy_region(gst::BufferCopyFlags::MEMORY, start..end) {
                    if let Some(part) = part.get_mut() {
                        part.set_offset(start as u64);
                        part.set_offset_end(end as u64);
                    }
                    at.store(end, Relaxed);
                    let _ = source.push_buffer(part);
                }
            })
            .seek_data(move |_, to| {
                next.store(usize::try_from(to).unwrap_or(size).min(size), Relaxed);
                true
            })
            .build(),
    );
}

pub struct Stream {
    playbin: gst::Element,
    sink: Option<AppSink>,
    frame: RefCell<Option<gdk::Texture>>,
    ready: Cell<bool>,
    seeking: Cell<bool>,
    ended: Cell<bool>,
    broken: Cell<bool>,
}

impl Stream {
    /// Lo abre parado en el principio. Nada si aquí no se puede reproducir ninguno.
    pub fn open(from: Origin, video: bool) -> Option<Self> {
        static STARTED: OnceLock<bool> = OnceLock::new();
        if !STARTED.get_or_init(|| gst::init().is_ok()) {
            return None;
        }
        let uri = match &from {
            Origin::File(path) => glib::filename_to_uri(path, None).ok()?,
            Origin::Memory(_) => "appsrc://".into(),
        };
        let playbin = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .build()
            .ok()?;
        if let Origin::Memory(data) = from {
            playbin.connect("source-setup", false, move |values| {
                if let Ok(source) = values[1].get::<AppSrc>() {
                    serve(&source, data.clone());
                }
                None
            });
        }
        let sink = video.then(|| {
            let caps = VideoCapsBuilder::new()
                .format(if graphics::without_card() {
                    VideoFormat::Bgra
                } else {
                    VideoFormat::Rgba
                })
                .pixel_aspect_ratio(gst::Fraction::new(1, 1))
                .build();
            // Si no se llega a tiempo de enseñar un fotograma, se salta.
            AppSink::builder()
                .caps(&caps)
                .max_buffers(1)
                .drop(true)
                .build()
        });
        match &sink {
            Some(sink) => {
                playbin.set_property("video-sink", sink);
                // Los móviles graban de lado y apuntan en el archivo cuánto hay que girar la
                // imagen. Sin el complemento que la gira, se ve de lado.
                let flip = gst::ElementFactory::make("videoflip")
                    .property_from_str("video-direction", "auto")
                    .build();
                if let Ok(flip) = flip {
                    playbin.set_property("video-filter", &flip);
                }
            }
            // La carátula de una canción no se enseña.
            None => playbin.set_property_from_str("flags", "audio+soft-volume"),
        }
        let stream = Self {
            playbin,
            sink,
            frame: RefCell::default(),
            ready: Cell::new(false),
            seeking: Cell::new(false),
            ended: Cell::new(false),
            broken: Cell::new(false),
        };
        stream.set(State::Paused);
        Some(stream)
    }

    fn set(&self, state: State) {
        if self.playbin.set_state(state).is_err() {
            self.broken.set(true);
        }
    }

    /// Atiende lo que ha pasado y recoge el fotograma que toca.
    pub fn tick(&self) {
        while let Some(message) = self.playbin.bus().and_then(|bus| bus.pop()) {
            match message.view() {
                MessageView::AsyncDone(_) => {
                    self.ready.set(true);
                    self.seeking.set(false);
                }
                MessageView::Eos(_) => self.ended.set(!self.seeking.get()),
                MessageView::Error(error) => {
                    eprintln!("petal: {}", error.error());
                    self.broken.set(true);
                    let _ = self.playbin.set_state(State::Null);
                }
                _ => {}
            }
        }
        if self.broken.get() {
            return;
        }
        let Some(sink) = &self.sink else { return };
        let sample = sink
            .try_pull_preroll(ClockTime::ZERO)
            .or_else(|| sink.try_pull_sample(ClockTime::ZERO));
        // Entre los dos, el más nuevo.
        let sample = sink.try_pull_sample(ClockTime::ZERO).or(sample);
        if let Some(texture) = sample.as_ref().and_then(texture) {
            self.frame.replace(Some(texture));
        }
    }

    pub fn play(&self) {
        self.ended.set(false);
        self.set(State::Playing);
    }

    pub fn pause(&self) {
        if !self.broken.get() {
            self.set(State::Paused);
        }
    }

    pub fn seek(&self, to: ClockTime) {
        let flags = SeekFlags::FLUSH | SeekFlags::ACCURATE;
        if self.playbin.seek_simple(flags, to).is_ok() {
            self.seeking.set(true);
            self.ended.set(false);
        }
    }

    pub fn volume(&self, amplitude: f64) {
        self.playbin.set_property("volume", amplitude);
        self.playbin.set_property("mute", amplitude <= 0.0);
    }

    /// Está abierto y no se está moviendo a otro punto.
    pub fn ready(&self) -> bool {
        self.ready.get() && !self.seeking.get() && !self.broken.get()
    }

    pub fn ended(&self) -> bool {
        self.ended.get()
    }

    pub fn broken(&self) -> bool {
        self.broken.get()
    }

    pub fn position(&self) -> Option<ClockTime> {
        self.playbin.query_position()
    }

    pub fn duration(&self) -> Option<ClockTime> {
        self.playbin
            .query_duration::<ClockTime>()
            .filter(|d| !d.is_zero())
    }

    pub fn frame(&self) -> Option<gdk::Texture> {
        self.frame.borrow().clone()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.playbin.set_state(State::Null);
    }
}

fn texture(sample: &gst::Sample) -> Option<gdk::Texture> {
    let info = VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let data = frame.plane_data(0).ok()?;
    let format = if frame.format() != VideoFormat::Bgra {
        gdk::MemoryFormat::R8g8b8a8
    } else if data.chunks_exact(4).all(|pixel| pixel[3] == 255) {
        // Sin transparencia es lo mismo, y GTK no tiene que convertirlo.
        gdk::MemoryFormat::B8g8r8a8Premultiplied
    } else {
        gdk::MemoryFormat::B8g8r8a8
    };
    let texture = gdk::MemoryTexture::new(
        frame.width() as i32,
        frame.height() as i32,
        format,
        &glib::Bytes::from(data),
        *frame.plane_stride().first()? as usize,
    );
    Some(texture.upcast())
}
