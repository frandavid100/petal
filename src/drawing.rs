//! Dibujo de diapositivas fuera del hilo de la interfaz.
use std::{
    sync::{
        Arc, OnceLock,
        mpsc::{Sender, channel},
    },
    thread,
};

use deckcraft_engine::{
    model::Presentation,
    render::{Image, RenderOpts, render_layout, render_slide},
};
use gtk::{gdk, glib};

type Job = Box<dyn FnOnce() + Send>;

/// El lienzo y las miniaturas van por separado: muchas miniaturas no frenan la edición.
#[derive(Clone, Copy)]
pub enum Lane {
    Canvas,
    Thumbnails,
}

fn lane(lane: Lane) -> &'static Sender<Job> {
    static LANES: OnceLock<[Sender<Job>; 2]> = OnceLock::new();
    let lanes = LANES.get_or_init(|| {
        ["canvas", "thumbnails"].map(|name| {
            let (sender, jobs) = channel::<Job>();
            thread::Builder::new()
                .name(name.into())
                .spawn(move || jobs.into_iter().for_each(|job| job()))
                .expect("no se pudo crear el hilo de dibujo");
            sender
        })
    });
    &lanes[lane as usize]
}

/// Ejecuta `job` en el hilo de dibujo y devuelve su resultado.
pub async fn run<T: Send + 'static>(
    to: Lane,
    job: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = async_channel::bounded(1);
    lane(to)
        .send(Box::new(move || {
            if let Ok(value) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
                let _ = sender.send_blocking(value);
            }
        }))
        .ok()?;
    receiver.recv().await.ok()
}

pub fn threads() -> u16 {
    thread::available_parallelism().map_or(1, |n| n.get().min(8) as u16)
}

pub fn texture(image: Image) -> Option<gdk::Texture> {
    use gtk::prelude::Cast;
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let stride = image.width as usize * 4;
    Some(
        gdk::MemoryTexture::new(
            image.width as i32,
            image.height as i32,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &glib::Bytes::from_owned(image.pixels),
            stride,
        )
        .upcast(),
    )
}

pub fn thumbnail(doc: &Arc<Presentation>, index: usize, width: f64) -> Image {
    let scale = width / doc.slide_size.width.max(1.0);
    render_slide(
        doc,
        index,
        &RenderOpts {
            scale,
            ..Default::default()
        },
    )
}

pub fn layout_thumbnail(
    doc: &Arc<Presentation>,
    master: usize,
    layout: usize,
    width: f64,
) -> Image {
    let scale = width / doc.slide_size.width.max(1.0);
    render_layout(
        doc,
        master,
        Some(layout),
        &RenderOpts {
            scale,
            ..Default::default()
        },
    )
}
