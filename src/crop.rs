//! Recortar una imagen sobre la diapositiva. La imagen entera se queda en el archivo: el recorte
//! solo dice qué parte se ve, y se puede cambiar o quitar después. Aquí están las cuentas y los
//! dibujos; el ratón y el teclado los lleva el lienzo.
use std::sync::Arc;

use deckcraft_engine::{
    DocState, cmd,
    geom::{Affine, Point, Rect, Vec2, Xfrm},
    model::{
        Fill, Geom, Presentation, Shape, ShapeId, ShapeKind,
        style::{PictureFill, PictureMode},
    },
    render::{Image, RenderOpts, crop_dest, render_slide},
    shapes_mut,
};
use gtk::{cairo, gdk, graphene, gsk, prelude::*};

use crate::{drawing, engine};

/// El lado más pequeño que se puede dejar, en puntos.
const LEAST: f64 = 8.0;
/// A cuántos píxeles de un borde se coge.
const REACH: f64 = 9.0;
/// El candado `noCrop` del archivo, por su sitio en `craft_pptx::LOCKS`.
const NO_CROP: u16 = 1 << 13;
/// El dibujo de la imagen entera no pasa de este lado.
const LARGEST: f64 = 4096.0;

/// La imagen elegida, si se puede recortar.
#[derive(Clone)]
pub struct Picture {
    pub id: ShapeId,
    /// El recuadro de lo que se ve, en la diapositiva.
    frame: Xfrm,
    /// La imagen entera, en las medidas del recuadro: sin recorte, las dos cosas coinciden.
    whole: Rect,
    shape: Shape,
}

/// Por dónde se ha cogido: los bordes que se mueven, o la imagen entera por detrás del recuadro.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// −1, el primer borde; 1, el segundo; 0, ninguno. En horizontal y en vertical.
    Edges(i8, i8),
    Image,
}

struct Drag {
    grip: Grip,
    start: Point,
    part: Rect,
    whole: Rect,
}

/// Con qué se hizo el dibujo de la imagen entera.
#[derive(PartialEq)]
struct Key {
    fill: PictureFill,
    size: (u32, u32),
}

/// El recorte en marcha.
pub struct Crop {
    pub picture: Picture,
    /// Lo que se ve, en las medidas del recuadro.
    part: Rect,
    drag: Option<Drag>,
    /// Al terminar, la imagen sigue a la vista hasta que llega el dibujo de la diapositiva.
    pub active: bool,
    key: Option<Key>,
    pub texture: Option<gdk::Texture>,
}

impl Picture {
    pub fn contains(&self, p: Point) -> bool {
        let p = self.frame.affine().inverse() * p;
        Rect::new(0.0, 0.0, self.frame.w, self.frame.h).contains(p)
    }
}

/// Dónde cae la imagen entera respecto a un recuadro de `w` × `h`. Nada, si se repite en mosaico o
/// si el archivo no deja a la vista ninguna parte.
fn whole(fill: &PictureFill, w: f64, h: f64) -> Option<Rect> {
    let PictureMode::Stretch {
        fill_rect: [l, t, r, b],
    } = fill.mode
    else {
        return None;
    };
    let [cl, ct, cr, cb] = fill.crop;
    let whole = crop_dest(
        Rect::new(l * w, t * h, w - r * w, h - b * h),
        [cl, ct, cr, cb],
    );
    let seen = cl + cr < 0.999 && ct + cb < 0.999;
    (seen && w > 0.0 && h > 0.0 && whole.width() > 0.0 && whole.height() > 0.0).then_some(whole)
}

fn of(d: &DocState, shape: &Shape) -> Option<Picture> {
    let ShapeKind::Picture { fill } = &shape.kind else {
        return None;
    };
    let frame = cmd::xfrm_of(&d.doc, &d.selection, shape);
    Some(Picture {
        id: shape.id,
        frame,
        whole: whole(fill, frame.w, frame.h)?,
        shape: shape.clone(),
    })
}

/// La imagen elegida. Las de dentro de un grupo se recortan después de separarlo.
pub fn chosen(d: &DocState) -> Option<Picture> {
    let [id] = d.selection.shapes[..] else {
        return None;
    };
    let shape = d.shapes().iter().find(|s| s.id == id)?;
    if shape.locked || shape.kept_locks & NO_CROP != 0 || d.selection.text.is_some() {
        return None;
    }
    of(d, shape)
}

/// El recuadro y el recorte que dejan a la vista `part`.
fn cut(frame: &Xfrm, whole: Rect, part: Rect) -> (Xfrm, [f64; 4]) {
    let center = frame.affine() * part.center();
    let (w, h) = (part.width(), part.height());
    let crop = [
        (part.x0 - whole.x0) / whole.width(),
        (part.y0 - whole.y0) / whole.height(),
        (whole.x1 - part.x1) / whole.width(),
        (whole.y1 - part.y1) / whole.height(),
    ]
    // El archivo guarda cien mil partes: menos que eso es no recortar.
    .map(|v| if v.abs() < 5e-6 { 0.0 } else { v });
    let frame = Xfrm {
        x: center.x - w / 2.0,
        y: center.y - h / 2.0,
        w,
        h,
        ..*frame
    };
    (frame, crop)
}

fn put(shape: &mut Shape, frame: Xfrm, crop: [f64; 4]) {
    if let ShapeKind::Picture { fill } = &mut shape.kind {
        fill.crop = crop;
        fill.mode = PictureMode::default();
        shape.xfrm = Some(frame);
    }
}

/// Mueve los bordes sin salirse de la imagen. Si ya se salían, porque hay archivos que dejan un
/// margen alrededor, no se alejan más. Con `keep`, las esquinas guardan la proporción.
fn resize(part: Rect, whole: Rect, (ex, ey): (i8, i8), by: Vec2, keep: bool) -> Rect {
    // Cuánto puede medir cada lado, y cuánto pide el ratón.
    let side = |edge: i8, from: f64, to: f64, first: f64, last: f64, by: f64| {
        let size = to - from;
        let most = match edge {
            -1 => to - first.min(from),
            1 => last.max(to) - from,
            _ => size,
        };
        let least = if edge == 0 { size } else { LEAST.min(size) };
        (size, least, most, size + f64::from(edge) * by)
    };
    let (w, least_w, most_w, mut new_w) = side(ex, part.x0, part.x1, whole.x0, whole.x1, by.x);
    let (h, least_h, most_h, mut new_h) = side(ey, part.y0, part.y1, whole.y0, whole.y1, by.y);
    if keep && ex != 0 && ey != 0 {
        let most = (most_w / w).min(most_h / h);
        let least = (least_w / w).max(least_h / h).min(most);
        let scale = (new_w / w).max(new_h / h).clamp(least, most);
        (new_w, new_h) = (w * scale, h * scale);
    }
    let (new_w, new_h) = (new_w.clamp(least_w, most_w), new_h.clamp(least_h, most_h));
    let mut new = part;
    if ex < 0 {
        new.x0 = part.x1 - new_w;
    } else {
        new.x1 = part.x0 + new_w;
    }
    if ey < 0 {
        new.y0 = part.y1 - new_h;
    } else {
        new.y1 = part.y0 + new_h;
    }
    new
}

/// Mueve la imagen por detrás del recuadro sin dejar huecos nuevos.
fn slide(part: Rect, whole: Rect, by: Vec2) -> Rect {
    let along = |from: f64, to: f64, first: f64, last: f64, by: f64| {
        // A un lado y a otro, hasta que un borde de la imagen llegue al del recuadro.
        let (a, b) = (from - first, to - last);
        by.clamp(a.min(b).min(0.0), a.max(b).max(0.0))
    };
    whole
        + Vec2::new(
            along(part.x0, part.x1, whole.x0, whole.x1, by.x),
            along(part.y0, part.y1, whole.y0, whole.y1, by.y),
        )
}

/// Cómo queda el recuadro al quitar el recorte: la imagen entera, donde estaba. Si no cabe en la
/// diapositiva, se reduce hasta que quepa.
fn uncut(picture: &Picture, (width, height): (f64, f64)) -> Xfrm {
    let (mut frame, _) = cut(&picture.frame, picture.whole, picture.whole);
    let fit = (width / frame.w).min(height / frame.h);
    if fit < 1.0 {
        let (w, h) = (frame.w * fit, frame.h * fit);
        let center = picture.frame.center();
        frame.x = (center.x - w / 2.0).clamp(0.0, width - w);
        frame.y = (center.y - h / 2.0).clamp(0.0, height - h);
        (frame.w, frame.h) = (w, h);
    }
    frame
}

/// Los recuadros de las imágenes recortadas que hay elegidas, sin su recorte. «Restaurar original»
/// lo quita, y el motor deja el recuadro como estaba: la imagen entera saldría deformada.
pub fn uncut_frames(uid: u64) -> Vec<(ShapeId, Xfrm)> {
    engine::read(uid, |d| {
        let size = (d.doc.slide_size.width, d.doc.slide_size.height);
        let cropped = |s: &&Shape| {
            d.selection.shapes.contains(&s.id)
                && matches!(&s.kind, ShapeKind::Picture { fill } if fill.crop != [0.0; 4])
        };
        let pictures = d.shapes().iter().filter(cropped);
        pictures
            .filter_map(|s| of(d, s))
            .map(|p| (p.id, uncut(&p, size)))
            .collect()
    })
    .unwrap_or_default()
}

/// Da esos recuadros a las imágenes ya restauradas. Es parte del mismo paso de deshacer.
pub fn set_frames(uid: u64, frames: &[(ShapeId, Xfrm)]) {
    let result = engine::with(uid, |s| {
        s.edit(|doc, selection| {
            for shape in shapes_mut(doc, selection).into_iter().flatten() {
                if let Some((_, frame)) = frames.iter().find(|(id, _)| *id == shape.id) {
                    put(shape, *frame, [0.0; 4]);
                }
            }
            Ok(())
        })
    });
    if let Err(error) = result {
        eprintln!("petal: {error}");
    }
}

impl Crop {
    pub fn new(picture: Picture) -> Self {
        let mut crop = Self {
            part: Rect::ZERO,
            picture,
            drag: None,
            active: true,
            key: None,
            texture: None,
        };
        crop.part = crop.full();
        crop
    }

    fn full(&self) -> Rect {
        Rect::new(0.0, 0.0, self.picture.frame.w, self.picture.frame.h)
    }

    /// Lo que dice el documento, que ha podido cambiar al deshacer o al mover la imagen.
    pub fn update(&mut self, picture: Picture) {
        if self.drag.is_none() {
            self.picture = picture;
            self.part = self.full();
        }
    }

    fn local(&self, p: Point) -> Point {
        self.picture.frame.affine().inverse() * p
    }

    /// Qué se coge en `p`, un punto de la diapositiva. `pixel` es lo que mide un píxel.
    fn grip(&self, p: Point, pixel: f64) -> Option<Grip> {
        let (p, reach) = (self.local(p), REACH * pixel);
        let edge = |v: f64, from: f64, to: f64| {
            // En un recuadro pequeño queda sitio para coger la imagen.
            let inner = reach.min((to - from) / 4.0);
            if v < from - reach || v > to + reach {
                None
            } else if v < from + inner {
                Some(-1)
            } else if v > to - inner {
                Some(1)
            } else {
                Some(0)
            }
        };
        let part = self.part;
        match (edge(p.x, part.x0, part.x1), edge(p.y, part.y0, part.y1)) {
            (Some(0), Some(0)) => Some(Grip::Image),
            (Some(x), Some(y)) => Some(Grip::Edges(x, y)),
            _ => self.picture.whole.contains(p).then_some(Grip::Image),
        }
    }

    /// Empieza a arrastrar. Falso, si en `p` no hay nada que coger.
    pub fn press(&mut self, p: Point, pixel: f64) -> bool {
        let Some(grip) = self.grip(p, pixel) else {
            return false;
        };
        self.drag = Some(Drag {
            grip,
            start: self.local(p),
            part: self.part,
            whole: self.picture.whole,
        });
        true
    }

    pub fn pull(&mut self, p: Point, keep: bool) {
        let p = self.local(p);
        let Some(drag) = &self.drag else { return };
        let by = p - drag.start;
        match drag.grip {
            Grip::Edges(x, y) => self.part = resize(drag.part, drag.whole, (x, y), by, keep),
            Grip::Image => self.picture.whole = slide(drag.part, drag.whole, by),
        }
    }

    /// Deja de arrastrar y dice si algo ha cambiado.
    pub fn release(&mut self) -> bool {
        self.drag
            .take()
            .is_some_and(|d| d.part != self.part || d.whole != self.picture.whole)
    }

    pub fn cancel(&mut self) {
        if let Some(drag) = self.drag.take() {
            (self.part, self.picture.whole) = (drag.part, drag.whole);
        }
    }

    /// Pasa el recorte al documento, como un paso que se puede deshacer.
    pub fn apply(&self, uid: u64) {
        let (frame, crop) = cut(&self.picture.frame, self.picture.whole, self.part);
        let id = self.picture.id;
        engine::edit(uid, "Crop", |doc, selection| {
            let shapes = shapes_mut(doc, selection).into_iter().flatten();
            for shape in shapes.filter(|s| s.id == id) {
                put(shape, frame, crop);
            }
        });
    }

    pub fn cursor(&self, p: Point, pixel: f64) -> &'static str {
        let grip = match &self.drag {
            Some(drag) => Some(drag.grip),
            None => self.grip(p, pixel),
        };
        match grip {
            Some(Grip::Edges(x, y)) => {
                // Hacia dónde mira el borde en la pantalla, con el giro y los volteos.
                let [a, b, c, d, ..] = self.picture.frame.affine().as_coeffs();
                let (x, y) = (f64::from(x), f64::from(y));
                let angle = (b * x + d * y).atan2(a * x + c * y).to_degrees();
                ["ew-resize", "nwse-resize", "ns-resize", "nesw-resize"]
                    [((angle / 45.0).round() as i64).rem_euclid(4) as usize]
            }
            Some(Grip::Image) if self.drag.is_some() => "grabbing",
            Some(Grip::Image) if !fits(self.part, self.picture.whole) => "grab",
            _ => "default",
        }
    }

    // --- Dibujo ---------------------------------------------------------------------------

    /// El dibujo de la imagen entera que hace falta con esta escala, si no es el que hay.
    pub fn wanted(
        &mut self,
        doc: &Arc<Presentation>,
        index: usize,
        scale: f64,
    ) -> Option<impl FnOnce() -> Image + Send + 'static + use<>> {
        let ShapeKind::Picture { fill } = &self.picture.shape.kind else {
            return None;
        };
        let (w, h) = (self.picture.whole.width(), self.picture.whole.height());
        let scale = scale.min(LARGEST / w.max(h));
        let side = |v: f64| (v * scale).round().max(1.0) as u32;
        let key = Key {
            fill: PictureFill {
                crop: [0.0; 4],
                mode: PictureMode::default(),
                ..fill.clone()
            },
            size: (side(w), side(h)),
        };
        if self.key.as_ref() == Some(&key) {
            return None;
        }
        // Una diapositiva con la imagen sola, sin borde ni efectos.
        let shape = Shape {
            id: self.picture.id,
            kind: ShapeKind::Picture {
                fill: key.fill.clone(),
            },
            xfrm: Some(Xfrm {
                w,
                h,
                ..Default::default()
            }),
            fill: Some(Fill::None),
            ..Default::default()
        };
        let size = key.size;
        self.key = Some(key);
        let doc = doc.clone();
        Some(move || {
            let mut alone = (*doc).clone();
            alone.slides.truncate(index + 1);
            alone.slides.drain(..index);
            for page in &mut alone.slides {
                let page = Arc::make_mut(page);
                page.shapes = vec![shape.clone()];
                page.show_master_shapes = false;
            }
            (alone.slide_size.width, alone.slide_size.height) = (w, h);
            render_slide(
                &alone,
                0,
                &RenderOpts {
                    scale,
                    size: Some(size),
                    transparent_background: true,
                    threads: drawing::threads(),
                    ..Default::default()
                },
            )
        })
    }

    /// La imagen: lo que se ve y, mientras se recorta, el resto más tenue.
    pub fn draw_image(&self, snapshot: &gtk::Snapshot, origin: (f64, f64), scale: f64) {
        let Some(texture) = &self.texture else { return };
        let (frame, whole) = (&self.picture.frame, graphene_rect(self.picture.whole));
        let turn = |flip: bool| if flip { -1.0 } else { 1.0 };
        let point = |x: f64, y: f64| graphene::Point::new(x as f32, y as f32);
        let center = frame.center();
        snapshot.save();
        snapshot.translate(&point(
            origin.0 + center.x * scale,
            origin.1 + center.y * scale,
        ));
        snapshot.rotate(frame.rot as f32);
        snapshot.scale(
            (turn(frame.flip_h) * scale) as f32,
            (turn(frame.flip_v) * scale) as f32,
        );
        snapshot.translate(&point(-frame.w / 2.0, -frame.h / 2.0));
        if self.active {
            snapshot.push_opacity(0.35);
            snapshot.append_texture(texture, &whole);
            snapshot.pop();
        }
        let part = graphene_rect(self.part);
        let plain = self.picture.shape.geom == Geom::default();
        if plain {
            snapshot.push_clip(&part);
        } else {
            // Recortada con una forma: se ve lo que queda dentro de ella.
            snapshot.push_mask(gsk::MaskMode::Alpha);
            let cr = snapshot.append_cairo(&part);
            let size = (self.part.width(), self.part.height());
            let shape =
                deckcraft_engine::render::shape_geometry(&self.picture.shape, size.0, size.1);
            cr.translate(self.part.x0, self.part.y0);
            trace(&cr, &shape.outline());
            let _ = cr.fill();
            snapshot.pop();
        }
        snapshot.append_texture(texture, &whole);
        snapshot.pop();
        snapshot.restore();
    }

    /// El recuadro con sus tiradores. `view` lleva de la diapositiva al lienzo.
    pub fn draw_frame(&self, cr: &cairo::Context, view: Affine, accent: &gdk::RGBA) {
        if !self.active {
            return;
        }
        let place = view * self.picture.frame.affine();
        let part = self.part;
        let at = |x: f64, y: f64| {
            place * Point::new(part.x0 + x * part.width(), part.y0 + y * part.height())
        };
        cr.new_path();
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let p = at(x, y);
            cr.line_to(p.x, p.y);
        }
        cr.close_path();
        set_color(cr, accent);
        cr.set_line_width(1.5);
        let _ = cr.stroke();

        // Escuadras en las esquinas y rayas en los lados, como al recortar en otros programas.
        let across = at(1.0, 0.0) - at(0.0, 0.0);
        let down = at(0.0, 1.0) - at(0.0, 0.0);
        let (w, h) = (across.hypot().max(0.1), down.hypot().max(0.1));
        let arm = 16.0_f64.min(w / 3.0).min(h / 3.0);
        let (right, below) = (across / w * arm, down / h * arm);
        cr.new_path();
        let line = |points: &[Point]| {
            for (i, p) in points.iter().enumerate() {
                if i == 0 {
                    cr.move_to(p.x, p.y);
                } else {
                    cr.line_to(p.x, p.y);
                }
            }
        };
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let corner = at(x, y);
            line(&[
                corner + right * (1.0 - 2.0 * x),
                corner,
                corner + below * (1.0 - 2.0 * y),
            ]);
        }
        for (x, y, along) in [
            (0.5, 0.0, right),
            (1.0, 0.5, below),
            (0.5, 1.0, right),
            (0.0, 0.5, below),
        ] {
            line(&[at(x, y) - along / 2.0, at(x, y) + along / 2.0]);
        }
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        // Con un borde blanco se ven también sobre una imagen oscura o azul.
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.set_line_width(7.0);
        let _ = cr.stroke_preserve();
        set_color(cr, accent);
        cr.set_line_width(4.0);
        let _ = cr.stroke();
        cr.set_line_cap(cairo::LineCap::Butt);
        cr.set_line_join(cairo::LineJoin::Miter);
    }
}

/// ¿Está a la vista la imagen entera?
fn fits(part: Rect, whole: Rect) -> bool {
    let near = |a: f64, b: f64| a - b > -0.01;
    near(whole.x0, part.x0)
        && near(whole.y0, part.y0)
        && near(part.x1, whole.x1)
        && near(part.y1, whole.y1)
}

fn graphene_rect(r: Rect) -> graphene::Rect {
    graphene::Rect::new(
        r.x0 as f32,
        r.y0 as f32,
        r.width() as f32,
        r.height() as f32,
    )
}

fn set_color(cr: &cairo::Context, c: &gdk::RGBA) {
    cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
}

fn trace(cr: &cairo::Context, path: &deckcraft_engine::geom::BezPath) {
    use deckcraft_engine::geom::PathEl;
    cr.new_path();
    let mut last = Point::ZERO;
    for step in path.elements() {
        match *step {
            PathEl::MoveTo(p) => {
                cr.move_to(p.x, p.y);
                last = p;
            }
            PathEl::LineTo(p) => {
                cr.line_to(p.x, p.y);
                last = p;
            }
            PathEl::QuadTo(c, p) => {
                let (a, b) = (last.lerp(c, 2.0 / 3.0), p.lerp(c, 2.0 / 3.0));
                cr.curve_to(a.x, a.y, b.x, b.y, p.x, p.y);
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                cr.curve_to(a.x, a.y, b.x, b.y, p.x, p.y);
                last = p;
            }
            PathEl::ClosePath => cr.close_path(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;
    use deckcraft_engine::model::MediaId;
    use serde_json::json;

    fn near(a: Rect, b: Rect) -> bool {
        let sides = |r: Rect| [r.x0, r.y0, r.x1, r.y1];
        let pairs = sides(a).into_iter().zip(sides(b));
        pairs.into_iter().all(|(a, b)| (a - b).abs() < 0.02)
    }

    /// Las esquinas de la imagen entera en la diapositiva.
    fn corners(picture: &Picture) -> [Point; 2] {
        let (place, whole) = (picture.frame.affine(), picture.whole);
        [whole.origin(), Point::new(whole.x1, whole.y1)].map(|p| place * p)
    }

    fn still(a: &Picture, b: &Picture) -> bool {
        let pairs = corners(a).into_iter().zip(corners(b));
        pairs.into_iter().all(|(a, b)| (a - b).hypot() < 0.05)
    }

    /// Una presentación con una imagen de 400 × 200 en (100, 100), elegida.
    fn deck() -> (u64, ShapeId) {
        let data = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.active().unwrap().uid
        });
        let picture =
            json!({"data": data, "name": "a.png", "x": 100, "y": 100, "w": 400, "h": 200});
        let new = engine::run(uid, "insert.picture", picture).unwrap();
        let id = ShapeId(new["id"].as_u64().unwrap() as u32);
        engine::edit(uid, "", |doc, selection| {
            let shape = shapes_mut(doc, selection).unwrap();
            let shape = shape.iter_mut().find(|s| s.id == id).unwrap();
            shape.xfrm = Some(Xfrm {
                x: 100.0,
                y: 100.0,
                w: 400.0,
                h: 200.0,
                ..Default::default()
            });
        });
        (uid, id)
    }

    fn picture(uid: u64) -> Picture {
        engine::read(uid, chosen).flatten().unwrap()
    }

    fn fill(picture: &Picture) -> PictureFill {
        match &picture.shape.kind {
            ShapeKind::Picture { fill } => fill.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn drag(uid: u64, from: (f64, f64), to: (f64, f64), keep: bool) -> Crop {
        let mut crop = Crop::new(picture(uid));
        assert!(crop.press(from.into(), 1.0));
        crop.pull(to.into(), keep);
        if crop.release() {
            crop.apply(uid);
        }
        crop
    }

    #[test]
    fn crops_and_comes_back() {
        let (uid, _) = deck();
        let before = picture(uid);
        drag(uid, (100.0, 200.0), (200.0, 230.0), false);
        let cropped = picture(uid);
        assert_eq!(fill(&cropped).crop, [0.25, 0.0, 0.0, 0.0]);
        let frame = cropped.frame;
        assert_eq!(
            (frame.x, frame.y, frame.w, frame.h),
            (200.0, 100.0, 300.0, 200.0)
        );
        assert!(still(&before, &cropped));

        // La imagen se mueve por detrás, y el recuadro no.
        drag(uid, (300.0, 200.0), (350.0, 260.0), false);
        let moved = picture(uid);
        assert_eq!(moved.frame, frame);
        assert_eq!(fill(&moved).crop, [0.125, 0.0, 0.125, 0.0]);

        // Cada arrastre se deshace por separado.
        engine::run(uid, "edit.undo", json!({})).unwrap();
        assert_eq!(fill(&picture(uid)).crop, [0.25, 0.0, 0.0, 0.0]);

        // Devolver el borde a su sitio quita el recorte, y no se sale de la imagen.
        drag(uid, (200.0, 200.0), (20.0, 200.0), false);
        assert_eq!(picture(uid).frame, before.frame);
        assert_eq!(fill(&picture(uid)).crop, [0.0; 4]);
    }

    #[test]
    fn a_turned_and_mirrored_picture_stays_in_place() {
        let (uid, id) = deck();
        for (rot, flip_h, flip_v) in [
            (30.0, false, false),
            (90.0, true, false),
            (200.0, true, true),
        ] {
            engine::edit(uid, "", |doc, selection| {
                let shapes = shapes_mut(doc, selection).unwrap();
                let shape = shapes.iter_mut().find(|s| s.id == id).unwrap();
                let old = shape.xfrm.unwrap();
                shape.xfrm = Some(Xfrm {
                    rot,
                    flip_h,
                    flip_v,
                    ..old
                });
            });
            let before = picture(uid);
            let place = before.frame.affine();
            let w = before.frame.w;
            // El borde derecho de la imagen, esté donde esté en la pantalla.
            let (from, to) = (
                place * Point::new(w, 90.0),
                place * Point::new(w - 50.0, 90.0),
            );
            drag(uid, (from.x, from.y), (to.x, to.y), false);
            let after = picture(uid);
            assert!((after.frame.w - (w - 50.0)).abs() < 1e-6);
            assert!(fill(&after).crop[2] > 0.0 && fill(&after).crop[0] == 0.0);
            assert!(still(&before, &after), "{rot}");
        }
    }

    #[test]
    fn corners_keep_the_proportion_with_shift() {
        let (uid, _) = deck();
        drag(uid, (500.0, 300.0), (400.0, 290.0), true);
        let frame = picture(uid).frame;
        assert!((frame.w / frame.h - 2.0).abs() < 1e-9 && frame.w < 400.0);
        // Ni aunque se arrastre más allá de la imagen o de la esquina de enfrente.
        let at = (frame.x + frame.w, frame.y + frame.h);
        drag(uid, at, (900.0, 900.0), true);
        assert!(near(picture(uid).whole, Rect::new(0.0, 0.0, 400.0, 200.0)));
        drag(uid, (500.0, 300.0), (0.0, 0.0), true);
        let frame = picture(uid).frame;
        assert!((frame.w / frame.h - 2.0).abs() < 1e-9 && frame.h >= LEAST - 1e-9);
    }

    /// Hay archivos con un recorte negativo: un margen alrededor de la imagen.
    #[test]
    fn a_margin_stays_until_it_is_moved() {
        let (uid, id) = deck();
        engine::edit(uid, "", |doc, selection| {
            let shapes = shapes_mut(doc, selection).unwrap();
            let shape = shapes.iter_mut().find(|s| s.id == id).unwrap();
            let ShapeKind::Picture { fill } = &mut shape.kind else {
                unreachable!()
            };
            fill.crop = [-0.25, 0.0, 0.0, 0.0];
        });
        let before = picture(uid);
        drag(uid, (500.0, 200.0), (400.0, 200.0), false);
        assert!(still(&before, &picture(uid)));
        assert!((fill(&picture(uid)).crop[0] + 0.25).abs() < 1e-9);
        // No se aleja más, pero se puede quitar.
        drag(uid, (100.0, 200.0), (50.0, 200.0), false);
        assert!((fill(&picture(uid)).crop[0] + 0.25).abs() < 1e-9);
        drag(uid, (100.0, 200.0), (180.0, 200.0), false);
        assert_eq!(fill(&picture(uid)).crop[0], 0.0);
    }

    #[test]
    fn restoring_does_not_stretch() {
        let (uid, _) = deck();
        let before = picture(uid);
        drag(uid, (100.0, 200.0), (300.0, 200.0), false);
        let steps = |d: &DocState| d.history.undo.len();
        let count = engine::read(uid, steps).unwrap();
        let frames = uncut_frames(uid);
        engine::run(uid, "picture.reset", json!({})).unwrap();
        set_frames(uid, &frames);
        assert_eq!(engine::read(uid, steps), Some(count + 1));
        assert_eq!(picture(uid).frame, before.frame);
        assert_eq!(fill(&picture(uid)).crop, [0.0; 4]);
        // Sin recorte no hay nada que recolocar.
        assert!(uncut_frames(uid).is_empty());
    }

    #[test]
    fn a_huge_picture_is_restored_inside_the_slide() {
        let (uid, _) = deck();
        let mut big = picture(uid);
        big.whole = Rect::new(-4000.0, -2000.0, 4000.0, 2000.0);
        let frame = uncut(&big, (960.0, 540.0));
        assert!((frame.w / frame.h - 2.0).abs() < 1e-9);
        assert!(frame.x >= 0.0 && frame.y >= 0.0);
        assert!(frame.x + frame.w <= 960.01 && frame.y + frame.h <= 540.01);
    }

    #[test]
    fn respects_what_cannot_be_cropped() {
        let (uid, id) = deck();
        let change = |f: fn(&mut Shape)| {
            engine::edit(uid, "", |doc, selection| {
                let shapes = shapes_mut(doc, selection).unwrap();
                f(shapes.iter_mut().find(|s| s.id == id).unwrap());
            });
        };
        change(|s| s.kept_locks = NO_CROP);
        assert!(engine::read(uid, chosen).flatten().is_none());
        change(|s| (s.kept_locks, s.locked) = (0, true));
        assert!(engine::read(uid, chosen).flatten().is_none());
        let empty = PictureFill {
            media: MediaId(1),
            crop: [0.5, 0.0, 0.5, 0.0],
            ..Default::default()
        };
        assert!(whole(&empty, 100.0, 100.0).is_none());
    }

    fn open(path: &std::path::Path) -> Option<u64> {
        let loaded = files::read(path, None).ok()?;
        engine::session(|s| {
            let token = s.stage_loaded(loaded);
            let params = json!({"path": path.to_string_lossy(), "token": token});
            s.execute("file.adopt", &params).ok()?;
            s.ui_requests.clear();
            s.active().map(|d| d.uid)
        })
    }

    /// Recorta un poco cada imagen de unas presentaciones reales, guarda, reabre y compara:
    /// `PETAL_CROPS=<carpeta> cargo test crops_from_real -- --ignored`.
    #[test]
    #[ignore]
    fn crops_from_real_files() {
        let folder = std::env::var("PETAL_CROPS").unwrap();
        let (mut total, mut cropped, mut margins, mut turned) = (0, 0, 0, 0);
        let mut bad = vec![];
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let Some(uid) = open(&path) else { continue };
            let mut expected = vec![];
            let slides = engine::read(uid, |d| d.doc.slides.len()).unwrap();
            for index in 0..slides {
                let ids: Vec<u32> = engine::read(uid, |d| {
                    let shapes = d.doc.slides[index].shapes.iter();
                    shapes
                        .filter(|s| matches!(s.kind, ShapeKind::Picture { .. }))
                        .map(|s| s.id.0)
                        .collect()
                })
                .unwrap();
                if ids.is_empty() {
                    continue;
                }
                engine::run(uid, "slide.go", json!({"index": index})).unwrap();
                for id in ids {
                    engine::run(uid, "edit.select", json!({"ids": [id]})).unwrap();
                    let Some(before) = engine::read(uid, chosen).flatten() else {
                        continue;
                    };
                    total += 1;
                    let crop = fill(&before).crop;
                    cropped += usize::from(crop != [0.0; 4]);
                    margins += usize::from(crop.iter().any(|v| *v < 0.0));
                    turned += usize::from(before.frame.rot != 0.0 || before.frame.flip_h);
                    let (w, h) = (before.frame.w, before.frame.h);
                    let place = before.frame.affine();
                    let mut crop = Crop::new(before.clone());
                    if w > 2.0 * LEAST && crop.press(place * Point::new(w, h / 2.0), 0.01) {
                        crop.pull(place * Point::new(w * 0.8, h / 2.0), false);
                        crop.release();
                        crop.apply(uid);
                        let after = engine::read(uid, chosen).flatten().unwrap();
                        if !still(&before, &after) || (after.frame.w - w * 0.8).abs() > 0.01 {
                            bad.push(format!("{} {index} {id}: se mueve", path.display()));
                        }
                        expected.push((index, after));
                    }
                }
            }
            let bytes = engine::read(uid, |d| {
                deckcraft_engine::cmd::file::save_bytes(&d.doc, "pptx").unwrap()
            })
            .unwrap();
            engine::close(uid);
            let copy = std::env::temp_dir().join(format!("petal-crop-{}.pptx", std::process::id()));
            std::fs::write(&copy, bytes).unwrap();
            let uid = open(&copy).unwrap();
            engine::read(uid, |d| {
                for (index, before) in &expected {
                    let shapes = d.doc.slides[*index].shapes.iter();
                    // El número del objeto puede cambiar al guardar: se busca por su sitio.
                    let found = shapes.filter_map(|s| of(d, s)).any(|after| {
                        still(before, &after)
                            && near(
                                Rect::from_origin_size(
                                    (before.frame.x, before.frame.y),
                                    (before.frame.w, before.frame.h),
                                ),
                                Rect::from_origin_size(
                                    (after.frame.x, after.frame.y),
                                    (after.frame.w, after.frame.h),
                                ),
                            )
                    });
                    if !found {
                        bad.push(format!(
                            "{} {index} {}: no vuelve igual",
                            path.display(),
                            before.id.0
                        ));
                    }
                }
            });
            engine::close(uid);
            let _ = std::fs::remove_file(copy);
        }
        println!(
            "{total} imágenes, {cropped} ya recortadas, {margins} con margen, {turned} giradas"
        );
        assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
    }
}
