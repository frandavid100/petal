//! Dibujo de diapositivas fuera del hilo de la interfaz.
use crate::{
    graphics,
    layouts::{self, Place},
    memory,
};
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
    let result = receiver.recv().await.ok();
    memory::used();
    result
}

/// Ejecuta `job` en cada hilo de dibujo, cuando acabe lo que tenga pendiente.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub async fn in_each_lane(job: fn()) {
    for to in [Lane::Canvas, Lane::Thumbnails] {
        let (sender, receiver) = async_channel::bounded(1);
        let job = move || {
            job();
            let _ = sender.send_blocking(());
        };
        if lane(to).send(Box::new(job)).is_ok() {
            let _ = receiver.recv().await;
        }
    }
}

pub fn threads() -> u16 {
    thread::available_parallelism().map_or(1, |n| n.get().min(8) as u16)
}

pub fn texture(mut image: Image) -> Option<gdk::Texture> {
    use gtk::prelude::Cast;
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let stride = image.width as usize * 4;
    let format = if cfg!(target_endian = "little") && graphics::without_card() {
        graphics::in_own_order(&mut image.pixels);
        gdk::MemoryFormat::B8g8r8a8Premultiplied
    } else {
        gdk::MemoryFormat::R8g8b8a8Premultiplied
    };
    Some(
        gdk::MemoryTexture::new(
            image.width as i32,
            image.height as i32,
            format,
            &glib::Bytes::from_owned(image.pixels),
            stride,
        )
        .upcast(),
    )
}

/// Redondea las esquinas de la página dibujada con `margin` píxeles alrededor. Una esquina que
/// tapa un objeto que se sale de la diapositiva se queda como está, para no cortar el objeto.
pub fn round_corners(image: &mut Image, margin: f64, (width, height): (f64, f64), radius: f64) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    let stride = image.width as usize * 4;
    let at = |x: f64, y: f64| {
        let inside =
            x >= 0.0 && y >= 0.0 && x < f64::from(image.width) && y < f64::from(image.height);
        inside.then(|| y as usize * stride + x as usize * 4)
    };
    let (right, bottom) = (margin + width, margin + height);
    for (x, dx) in [(margin, 1.0), (right, -1.0)] {
        for (y, dy) in [(margin, 1.0), (bottom, -1.0)] {
            // Dos píxeles más allá del borde, donde ya no llega el suavizado de la página.
            let outside = [(-2.0, -2.0), (-2.0, radius), (radius, -2.0)];
            if outside.iter().any(|(ox, oy)| {
                at(x + dx * ox, y + dy * oy).is_some_and(|i| image.pixels[i + 3] > 0)
            }) {
                continue;
            }
            let center = (x + dx * radius, y + dy * radius);
            for row in 0..=radius.ceil() as i32 {
                for column in 0..=radius.ceil() as i32 {
                    let px = (x + dx * f64::from(column)).floor();
                    let py = (y + dy * f64::from(row)).floor();
                    let away = (dx * (center.0 - px - 0.5), dy * (center.1 - py - 0.5));
                    if away.0 <= 0.0 || away.1 <= 0.0 {
                        continue;
                    }
                    let cover = (radius + 0.5 - away.0.hypot(away.1)).clamp(0.0, 1.0);
                    if let Some(i) = at(px, py) {
                        for value in &mut image.pixels[i..i + 4] {
                            *value = (f64::from(*value) * cover).round() as u8;
                        }
                    }
                }
            }
        }
    }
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

/// Un diseño o, sin él, el patrón.
pub fn design(doc: &Arc<Presentation>, master: usize, layout: Option<usize>, width: f64) -> Image {
    let scale = width / doc.slide_size.width.max(1.0);
    let doc = &layouts::with_prompts(doc, Place { master, layout }, None);
    render_layout(
        doc,
        master,
        layout,
        &RenderOpts {
            scale,
            ..Default::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARGIN: usize = 10;

    /// Una página blanca de 40 × 30 con margen, y lo que se pinte encima.
    fn page(paint: impl Fn(usize, usize) -> bool) -> Image {
        let (w, h) = (40 + 2 * MARGIN, 30 + 2 * MARGIN);
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let inside =
                    (MARGIN..MARGIN + 40).contains(&x) && (MARGIN..MARGIN + 30).contains(&y);
                pixels.extend([if inside || paint(x, y) { 255 } else { 0 }; 4]);
            }
        }
        let mut image = Image {
            width: w as u32,
            height: h as u32,
            pixels,
        };
        round_corners(&mut image, MARGIN as f64, (40.0, 30.0), 6.0);
        image
    }

    fn alpha(image: &Image, x: usize, y: usize) -> u8 {
        image.pixels[(y * image.width as usize + x) * 4 + 3]
    }

    #[test]
    fn the_four_corners_are_rounded_alike() {
        let image = page(|_, _| false);
        let (w, h) = (image.width as usize, image.height as usize);
        for y in 0..h {
            for x in 0..w {
                let value = alpha(&image, x, y);
                assert_eq!(value, alpha(&image, w - 1 - x, y));
                assert_eq!(value, alpha(&image, x, h - 1 - y));
            }
        }
        assert_eq!(alpha(&image, MARGIN, MARGIN), 0);
        assert_eq!(alpha(&image, MARGIN + 6, MARGIN), 255);
        assert_eq!(alpha(&image, MARGIN + 3, MARGIN + 3), 255);
    }

    #[test]
    fn an_object_over_the_edge_is_not_cut() {
        let image = page(|x, y| x < MARGIN + 12 && y < MARGIN + 12);
        assert_eq!(alpha(&image, MARGIN, MARGIN), 255);
        assert_eq!(alpha(&image, MARGIN + 39, MARGIN), 0);
    }
}
