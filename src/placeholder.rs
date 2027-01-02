//! Lo que se inserta ocupa un marcador vacío de la diapositiva, si hay uno que lo admita, como en
//! PowerPoint. Se usa en dos pasos: `find` antes de insertar y `fill` después.
use std::sync::Arc;

use deckcraft_engine::{
    Target, cmd,
    geom::Xfrm,
    model::{PhType, Shape, ShapeId, ShapeKind, Slide},
    shapes_mut,
};

use crate::engine;

/// El marcador vacío donde cabe algo de tipo `kind` y su recuadro. Tiene preferencia el elegido;
/// si no, el primero de la diapositiva. Quita la selección, porque el motor también rellena a su
/// manera el marcador elegido.
pub fn find(uid: u64, kind: PhType) -> Option<(ShapeId, Xfrm)> {
    engine::with(uid, |s| {
        let d = s.doc_mut().ok()?;
        // En un diseño los huecos son para las diapositivas: lo que se inserta va aparte.
        if d.selection.target != Target::Slides {
            d.selection.shapes.clear();
            d.selection.text = None;
            return None;
        }
        let empty = |shape: &&Shape| {
            let text = shape.text.as_ref();
            matches!(shape.kind, ShapeKind::Shape)
                && shape
                    .ph_type()
                    .is_some_and(|t| t == PhType::Obj || t == kind)
                && text.is_none_or(|t| t.is_empty())
        };
        let mut free: Vec<&Shape> = d.shapes().iter().filter(empty).collect();
        free.sort_by_key(|shape| {
            let chosen = d.selection.shapes.contains(&shape.id);
            (!chosen, shape.ph.as_ref().map(|ph| ph.idx))
        });
        let shape = free.first()?;
        let found = (shape.id, cmd::xfrm_of(&d.doc, &d.selection, shape));
        d.selection.shapes.clear();
        d.selection.text = None;
        Some(found)
    })
}

/// Pone el objeto recién insertado en lugar del marcador. Es parte del mismo paso de deshacer.
pub fn fill(uid: u64, (id, frame): (ShapeId, Xfrm), new: ShapeId) {
    let result = engine::with(uid, |s| {
        s.edit(|doc, selection| {
            let Some(shapes) = shapes_mut(doc, selection) else {
                return Ok(());
            };
            let Some(from) = shapes.iter().position(|s| s.id == new) else {
                return Ok(());
            };
            let mut shape = shapes.remove(from);
            if let Some(to) = shapes.iter().position(|s| s.id == id) {
                shape.ph = shapes[to].ph.take();
                fit(&mut shape, frame);
                shapes[to] = shape;
                // Lo que se anima ahora es lo que ocupa el sitio del marcador.
                let animated = |s: &Slide| s.animations.iter().any(|a| a.shape == id);
                let slide = doc.slides.get_mut(selection.slide);
                if let Some(slide) = slide.filter(|s| animated(s)) {
                    let all = &mut Arc::make_mut(slide).animations;
                    for a in all.iter_mut().filter(|a| a.shape == id) {
                        a.shape = new;
                    }
                }
            } else {
                shapes.insert(from, shape);
            }
            Ok(())
        })
    });
    if let Err(error) = result {
        eprintln!("petal: {error}");
    }
}

/// Una imagen o un vídeo caben enteros, menos una imagen en su marcador, que llena recortándola. Una tabla toma
/// el ancho. Lo demás, todo el recuadro.
fn fit(shape: &mut Shape, frame: Xfrm) {
    let crop = shape.ph_type() == Some(PhType::Picture);
    let old = shape.xfrm.unwrap_or(frame);
    let mut new = frame;
    match &mut shape.kind {
        ShapeKind::Picture { fill } => {
            let (x, y) = (frame.w / old.w, frame.h / old.h);
            if crop {
                let side = |part: f64| (1.0 - part / x.max(y)) / 2.0;
                fill.crop = [side(x), side(y), side(x), side(y)];
            } else {
                (new.w, new.h) = (old.w * x.min(y), old.h * x.min(y));
                new.x += (frame.w - new.w) / 2.0;
                new.y += (frame.h - new.h) / 2.0;
            }
        }
        ShapeKind::Media(_) => {
            let (x, y) = (frame.w / old.w, frame.h / old.h);
            (new.w, new.h) = (old.w * x.min(y), old.h * x.min(y));
            new.x += (frame.w - new.w) / 2.0;
            new.y += (frame.h - new.h) / 2.0;
        }
        ShapeKind::Chart(_) => new = upright(frame),
        ShapeKind::Table(table) => {
            new = upright(frame);
            for column in &mut table.cols {
                *column *= new.w / old.w;
            }
            new.h = old.h;
        }
        _ => {}
    }
    shape.xfrm = Some(new);
}

/// Las tablas y los gráficos no se pueden girar: el hueco que ocupa el marcador en la diapositiva.
fn upright(frame: Xfrm) -> Xfrm {
    let (mut w, mut h) = (frame.w, frame.h);
    if (45.0..135.0).contains(&frame.rot.rem_euclid(180.0)) {
        (w, h) = (h, w);
    }
    Xfrm {
        x: frame.x + (frame.w - w) / 2.0,
        y: frame.y + (frame.h - h) / 2.0,
        w,
        h,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::model::anim::Animation;
    use serde_json::json;

    /// Inserta en una diapositiva de título y contenido, y devuelve los objetos y el marcador.
    fn insert(kind: PhType, command: &str, params: serde_json::Value) -> (Vec<Shape>, Xfrm) {
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.execute("slide.new", &json!({"layout": "Title and Content"}))
                .unwrap();
            s.active().unwrap().uid
        });
        let spot = find(uid, kind).unwrap();
        engine::change(uid, "Animation", |doc, selection| {
            let slide = Arc::make_mut(&mut doc.slides[selection.slide]);
            slide.animations.push(Animation {
                shape: spot.0,
                ..Default::default()
            });
        });
        let new = engine::run(uid, command, params).unwrap();
        let steps = |d: &deckcraft_engine::DocState| d.history.undo.len();
        let before = engine::read(uid, steps);
        fill(uid, spot, ShapeId(new["id"].as_u64().unwrap() as u32));
        assert_eq!(engine::read(uid, steps), before);
        assert!(find(uid, kind).is_none());
        let shapes = engine::read(uid, |d| d.shapes().to_vec()).unwrap();
        // La animación del marcador pasa a lo que lo ocupa.
        let animated = engine::read(uid, |d| d.doc.slides[d.selection.slide].animations[0].shape);
        assert_eq!(new["id"].as_u64(), animated.map(|id| id.0.into()));
        (shapes, spot.1)
    }

    #[test]
    fn a_table_takes_the_width() {
        let table = json!({"rows": 3, "cols": 2});
        let (shapes, frame) = insert(PhType::Table, "insert.table", table);
        assert_eq!(shapes.len(), 2);
        let ShapeKind::Table(table) = &shapes[1].kind else {
            panic!("{:?}", shapes[1].kind)
        };
        assert!((table.cols.iter().sum::<f64>() - frame.w).abs() < 0.01);
        let place = shapes[1].xfrm.unwrap();
        assert_eq!((place.x, place.y, place.w), (frame.x, frame.y, frame.w));
        assert_eq!(shapes[1].ph.as_ref().unwrap().idx, 1);
    }

    #[test]
    fn a_picture_fits_whole() {
        // Un punto de 1 × 1.
        let data = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let picture = json!({"data": data, "name": "a.png"});
        let (shapes, frame) = insert(PhType::Picture, "insert.picture", picture);
        let place = shapes[1].xfrm.unwrap();
        assert!((place.w - place.h).abs() < 0.01 && (place.h - frame.h).abs() < 0.01);
        assert!((place.x + place.w / 2.0 - frame.x - frame.w / 2.0).abs() < 0.01);
        assert_eq!(shapes[1].ph_type(), Some(PhType::Obj));
    }

    /// Hay diseños con un marcador de lado, para texto vertical.
    #[test]
    fn a_table_is_never_rotated() {
        let frame = Xfrm {
            x: 100.0,
            y: 50.0,
            w: 300.0,
            h: 100.0,
            rot: 90.0,
            flip_h: true,
            ..Default::default()
        };
        let place = upright(frame);
        assert_eq!(
            (place.x, place.y, place.w, place.h),
            (200.0, -50.0, 100.0, 300.0)
        );
        assert!(place.rot == 0.0 && !place.flip_h);
        let place = upright(Xfrm {
            rot: 180.0,
            ..frame
        });
        assert_eq!((place.x, place.w, place.rot), (100.0, 300.0, 0.0));
    }
}
