//! La sombra de una forma o de una imagen. Son cinco, con las medidas de las de PowerPoint, que así
//! las reconoce; las demás que traiga un archivo se conservan mientras no se elija otra.
use deckcraft_engine::{
    DocState,
    model::{
        ColorRef, ColorTransform, Effects, Rgba, Shape, ShapeId, ShapeKind, find_shape_mut,
        resolve::{self, Ctx},
        style::Shadow,
    },
    shapes_mut,
};
use serde_json::Value;

use crate::engine;

pub const SHADOWS: [&str; 5] = ["none", "around", "below", "corner", "inner"];

fn preset(name: &str) -> Option<Shadow> {
    // Difuminado, distancia, dirección, tamaño, opacidad y el lado que se queda en su sitio.
    let (blur, dist, dir, size, alpha, align) = match name {
        "around" => (5.0, 0.0, 0.0, 1.02, 40_000, "ctr"),
        "below" => (4.0, 3.0, 90.0, 1.0, 40_000, "t"),
        "corner" => (4.0, 3.0, 45.0, 1.0, 40_000, "tl"),
        "inner" => (5.0, 4.0, 225.0, 1.0, 50_000, ""),
        _ => return None,
    };
    Some(Shadow {
        color: ColorRef::rgb(Rgba::BLACK).with(ColorTransform::Alpha(alpha)),
        blur,
        dist,
        dir,
        inner: name == "inner",
        sx: size,
        sy: size,
        kx: 0.0,
        ky: 0.0,
        align: align.into(),
        rotate_with_shape: false,
    })
}

/// Las formas y las imágenes de lo elegido. Un grupo no lleva sombra: la llevan sus objetos.
fn targets(doc: &DocState) -> Vec<&Shape> {
    fn add<'a>(shape: &'a Shape, all: &mut Vec<&'a Shape>) {
        match &shape.kind {
            ShapeKind::Group { children, .. } => children.iter().for_each(|s| add(s, all)),
            ShapeKind::Shape | ShapeKind::Picture { .. } | ShapeKind::Connector { .. } => {
                all.push(shape);
            }
            _ => {}
        }
    }
    let mut all = vec![];
    for shape in doc.selected_shapes() {
        add(shape, &mut all);
    }
    all
}

pub fn can(doc: &DocState) -> bool {
    !targets(doc).is_empty()
}

/// La sombra de lo elegido, o nada si es otra o no todas son iguales.
pub fn current(doc: &DocState) -> Option<&'static str> {
    let ctx = Ctx::for_slide(&doc.doc, doc.doc.slides.get(doc.selection.slide)?)?;
    let mut names = targets(doc).into_iter().map(|shape| {
        let effects = resolve::effects(&ctx, shape).0.unwrap_or_default();
        name(effects.outer_shadow.as_ref(), effects.inner_shadow.as_ref())
    });
    let first = names.next()??;
    names.all(|name| name == Some(first)).then_some(first)
}

fn name(outer: Option<&Shadow>, inner: Option<&Shadow>) -> Option<&'static str> {
    let shadow = match (outer, inner) {
        (None, None) => return Some("none"),
        (Some(shadow), None) | (None, Some(shadow)) => shadow,
        _ => return None,
    };
    let near = |a: f64, b: f64| (a - b).abs() < 0.05;
    SHADOWS.into_iter().find(|name| {
        preset(name).is_some_and(|p| {
            p.inner == inner.is_some()
                && near(p.blur, shadow.blur)
                && near(p.dist, shadow.dist)
                // Sin distancia, la dirección da igual.
                && (p.dist == 0.0 || near(p.dir, shadow.dir))
                && near(p.sx, shadow.sx)
                && near(p.sy, shadow.sy)
                && near(shadow.kx, 0.0)
                && near(shadow.ky, 0.0)
        })
    })
}

/// Pone una sombra, o la quita, y deja los demás efectos. `{shadow}`
pub fn set(uid: u64, params: &Value) -> Result<(), String> {
    let wanted = params["shadow"]
        .as_str()
        .filter(|name| SHADOWS.contains(name))
        .ok_or("shape.effects: unknown `shadow`")?;
    let plan: Vec<(ShapeId, Effects)> = engine::read(uid, |doc| {
        let ctx = Ctx::for_slide(&doc.doc, doc.doc.slides.get(doc.selection.slide)?)?;
        let plan = targets(doc).into_iter().map(|shape| {
            // Los efectos de la forma sustituyen a los del tema y a los de su diseño: se parte de
            // los que se ven. Los que usan el color del estilo no se pueden escribir en la forma.
            let mut effects = resolve::effects(&ctx, shape).0.unwrap_or_default();
            if shape.effects.is_none() && uses_style_colour(&effects) {
                effects = Effects::default();
            }
            let shadow = preset(wanted);
            let inner = wanted == "inner";
            effects.outer_shadow = shadow.clone().filter(|_| !inner);
            effects.inner_shadow = shadow.filter(|_| inner);
            (shape.id, effects)
        });
        Some(plan.collect())
    })
    .flatten()
    .unwrap_or_default();
    if plan.is_empty() {
        return Err("shape.effects: nothing takes a shadow".into());
    }
    engine::edit(uid, "Shape Effects", |doc, selection| {
        let Some(shapes) = shapes_mut(doc, selection) else {
            return;
        };
        for (id, effects) in plan {
            if let Some(shape) = find_shape_mut(shapes, id) {
                shape.effects = Some(effects);
            }
        }
    });
    Ok(())
}

fn uses_style_colour(effects: &Effects) -> bool {
    let rest = Effects {
        outer_shadow: None,
        inner_shadow: None,
        ..effects.clone()
    };
    serde_json::to_string(&rest).is_ok_and(|text| text.to_lowercase().contains("phclr"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;
    use serde_json::json;

    #[test]
    fn a_shadow_keeps_the_other_effects_and_survives_saving() {
        let uid = files::new().unwrap();
        let new = json!({"preset": "rect", "rect": [100, 100, 200, 100]});
        engine::run(uid, "shape.insert", new).unwrap();
        engine::with(uid, |s| {
            s.execute(
                "shape.effects",
                &json!({"glow": {"color": "accent2", "radius": 6}}),
            )
            .unwrap();
        });
        for name in SHADOWS {
            engine::run(uid, "shape.effects", json!({"shadow": name})).unwrap();
            assert_eq!(engine::read(uid, current).unwrap(), Some(name));
            let doc = files::reread(uid);
            let shape = doc.slides[0].shapes.last().unwrap();
            let effects = shape.effects.as_ref().unwrap();
            let (outer, inner) = (effects.outer_shadow.as_ref(), effects.inner_shadow.as_ref());
            assert_eq!(super::name(outer, inner), Some(name));
            assert_eq!(effects.glow.as_ref().map(|g| g.radius), Some(6.0));
        }
        engine::close(uid);
    }

    #[test]
    fn tables_take_no_shadow() {
        let uid = files::new().unwrap();
        engine::run(uid, "insert.table", json!({"rows": 2, "cols": 2})).unwrap();
        assert!(!engine::enabled(uid, "shape.effects"));
        assert!(engine::run(uid, "shape.effects", json!({"shadow": "below"})).is_err());
        engine::close(uid);
    }
}
