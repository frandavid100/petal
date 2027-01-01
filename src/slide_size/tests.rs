use super::*;
use crate::footers;
use deckcraft_engine::{
    cmd::file,
    compare,
    model::{
        Animation, MediaId, Paragraph,
        text::{Run, RunKind},
    },
};
use serde_json::json;
use std::path::PathBuf;

const WIDE: Size = Size::new(960.0, 540.0);
const STANDARD: Size = Size::new(720.0, 540.0);
const TALL: Size = Size::new(540.0, 960.0);

fn change(old: Size, new: Size) -> Change {
    let (x, y) = (new.width / old.width, new.height / old.height);
    Change {
        old,
        new,
        x,
        y,
        k: x.min(y),
    }
}

fn near(a: [f64; 4], b: [f64; 4]) {
    let equal = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001);
    assert!(equal, "{a:?} no es {b:?}");
}

#[test]
fn a_logo_stays_in_its_corner() {
    let logo = Xfrm::new(860.0, 20.0, 80.0, 40.0);
    near(
        Change::place(&change(WIDE, STANDARD).anchor(&logo)),
        [645.0, 500.0 * 0.0 + 20.0 / 500.0 * 510.0, 60.0, 30.0],
    );
    // De lado, lo que cuenta es lo que ocupa.
    let turned = Xfrm {
        rot: 90.0,
        ..Xfrm::new(100.0, 250.0, 540.0, 40.0)
    };
    assert_eq!(change(WIDE, TALL).bleeds(&turned), (false, true));
    let long = Change::place(&change(WIDE, TALL).stretch(&turned));
    near([0.0, long[1], 0.0, long[3]], [0.0, 0.0, 0.0, 960.0]);
}

#[test]
fn a_background_comes_back_whole() {
    let mut crop = [0.0; 4];
    change(WIDE, STANDARD).cover(&mut crop);
    near(crop, [0.125, 0.0, 0.125, 0.0]);
    change(STANDARD, WIDE).cover(&mut crop);
    near(crop, [0.0; 4]);
}

#[test]
fn routes_keep_their_shape() {
    let path = "M 0 0 C 0.25 -1.66667E-6 0.5-0.5 1 1 L 0.1 0.2 E";
    assert_eq!(
        route(path, 0.5, 2.0),
        "M 0 0 C 0.125 0 0.25-1 0.5 2 L 0.05 0.4 E"
    );
    assert_eq!(
        routes(r#"<p:animMotion path="M 0 0 L 0.5 0 E" x="1"/>"#, 0.5, 1.0),
        r#"<p:animMotion path="M 0 0 L 0.25 0 E" x="1"/>"#
    );
}

fn deck() -> Presentation {
    let uid = engine::session(|s| {
        s.execute("file.new", &json!({})).unwrap();
        s.execute("slide.new", &json!({})).unwrap();
        s.active().unwrap().uid
    });
    engine::read(uid, |d| (*d.doc).clone()).unwrap()
}

#[test]
fn everything_shrinks_together() {
    let mut doc = deck();
    let slide = Arc::make_mut(&mut doc.slides[1]);
    let words = |size| TextBody {
        paragraphs: vec![Paragraph {
            runs: vec![Run {
                text: "Hola".into(),
                props: RunProps {
                    size,
                    ..Default::default()
                },
                kind: RunKind::Text,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let shape = |id, text| Shape {
        id: ShapeId(id),
        xfrm: Some(Xfrm::new(480.0, 270.0, 96.0, 54.0)),
        text: Some(text),
        ..Default::default()
    };
    slide.shapes.push(shape(900, words(Some(20.0))));
    slide.shapes.push(shape(901, words(None)));
    slide.animations.push(Animation {
        shape: ShapeId(900),
        path: Some("M 0 0 L 0.5 0.5 E".into()),
        ..Default::default()
    });
    let before = letter_sizes(&doc);
    resize(&mut doc, STANDARD);
    let after = letter_sizes(&doc);
    for (before, after) in before.iter().zip(&after) {
        assert!((after / before - 0.75).abs() < 0.001, "{before} {after}");
    }
    let slide = &doc.slides[1];
    let placed = slide.shapes.iter().find(|s| s.id == ShapeId(900)).unwrap();
    near(
        Change::place(&placed.xfrm.unwrap()),
        [360.0, 270.0, 72.0, 40.5],
    );
    let insets = &placed.text.as_ref().unwrap().body;
    assert_eq!((insets.inset_l, insets.inset_t), (Some(5.4), Some(2.7)));
    assert_eq!(
        slide.animations.last().unwrap().path.as_deref(),
        Some("M 0 0 L 0.5 0.375 E")
    );
}

#[test]
fn trying_sizes_does_not_pile_up() {
    let uid = engine::session(|s| {
        s.execute("file.new", &json!({})).unwrap();
        s.active().unwrap().uid
    });
    let doc = || engine::read(uid, |d| d.doc.clone()).unwrap();
    let start = doc();
    for id in ["4:3", "9:16", "16:9"] {
        set(uid, id).unwrap();
        assert_eq!(current(&doc()), Some(id));
    }
    assert!(doc() == start);
    engine::run(uid, "edit.undo", json!({})).unwrap();
    assert_eq!(current(&doc()), Some("9:16"));
}

/// Solo es un fondo si hay algo escrito delante.
#[test]
fn a_lone_picture_is_seen_whole() {
    let picture = Shape {
        xfrm: Some(Xfrm::new(0.0, 0.0, 960.0, 540.0)),
        kind: ShapeKind::Picture {
            fill: deckcraft_engine::model::style::PictureFill {
                media: MediaId(1),
                ..Default::default()
            },
        },
        ..Default::default()
    };
    let words = Shape {
        text: Some(TextBody::from_text("Hola")),
        ..Default::default()
    };
    let change = change(WIDE, STANDARD);
    assert_eq!(backdrop(std::slice::from_ref(&picture), change), None);
    assert_eq!(backdrop(&[picture, words], change), Some(0));
}

/// La letra de cada tramo de las diapositivas, como se dibuja.
fn letter_sizes(doc: &Presentation) -> Vec<f64> {
    let mut sizes = vec![];
    for slide in &doc.slides {
        let Some(ctx) = Ctx::for_slide(doc, slide) else {
            continue;
        };
        for shape in &slide.shapes {
            if let Some(text) = &shape.text {
                for p in &text.paragraphs {
                    for run in &p.runs {
                        let run = resolve::run(&ctx, shape, p, &run.props);
                        sizes.push(run.size.unwrap_or(0.0));
                    }
                }
            }
        }
    }
    sizes
}

fn open(bytes: &[u8]) -> Option<Presentation> {
    Some(file::loaded_file("a.pptx", bytes).ok()?.doc)
}

/// Lo que cambia al guardar y volver a abrir. De lo que se guarda como vino cambian los nombres de
/// sus archivos y la copia de su sitio, que no cuentan.
fn lost(doc: &Presentation) -> Vec<String> {
    let Ok(bytes) = file::save_bytes(doc, "pptx") else {
        return vec!["no se guarda".into()];
    };
    let Some(mut again) = open(&bytes) else {
        return vec!["no se abre".into()];
    };
    compare::align(doc, &mut again);
    let kept: std::collections::HashSet<String> = doc
        .slides
        .iter()
        .flat_map(|s| &s.shapes)
        .filter(|s| matches!(s.kind, ShapeKind::Opaque { .. } | ShapeKind::Chart(_)))
        .map(|s| format!("{}: properties", s.name))
        .collect();
    let differences = compare::diff(doc, &again, true, &Default::default());
    differences
        .iter()
        .filter(|d| !d.details.iter().all(|detail| kept.contains(detail)))
        .map(|d| format!("{d:?}"))
        .collect()
}

/// Con archivos reales: `PETAL_DECKS=<carpeta> cargo test --bin petal decks_from_disk -- --ignored --nocapture`.
/// Con `PETAL_OUT=<carpeta>` deja ahí lo que se guardaría, para mirarlo.
/// Cada tamaño, y el número, la fecha y el pie, tienen que volver igual del archivo.
#[test]
#[ignore]
fn decks_from_disk() {
    let folder = std::env::var("PETAL_DECKS").unwrap();
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    files.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(path) = files.get(at) else { break };
                    let result = std::panic::catch_unwind(|| check(path));
                    for line in result.unwrap_or_else(|_| vec!["se cierra".into()]) {
                        println!("{}: {line}", path.file_name().unwrap().display());
                    }
                }
            });
        }
    });
}

fn check(path: &std::path::Path) -> Vec<String> {
    let Some(doc) = std::fs::read(path).ok().and_then(|b| open(&b)) else {
        return vec![];
    };
    let mut out = vec![];
    let usual: std::collections::HashSet<String> = lost(&doc).into_iter().collect();
    let folder = std::env::var("PETAL_OUT").ok();
    let mut report = |what: &str, doc: &Presentation| {
        if let Some(folder) = &folder {
            let name = path.file_stem().unwrap().display();
            let what = what.replace([':', ' '], "-");
            let bytes = file::save_bytes(doc, "pptx").unwrap();
            std::fs::write(format!("{folder}/{name}_{what}.pptx"), bytes).unwrap();
        }
        let new: Vec<String> = lost(doc)
            .into_iter()
            .filter(|l| !usual.contains(l))
            .collect();
        if !new.is_empty() {
            let first: String = new[0].chars().take(600).collect();
            out.push(format!("{what}: {} cambios: {first}", new.len()));
        }
    };
    let before = letter_sizes(&doc);
    let mut wrong = vec![];
    for (name, size) in [("4:3", STANDARD), ("16:9", WIDE), ("9:16", TALL)] {
        if current(&doc) == Some(name) {
            continue;
        }
        let mut new = doc.clone();
        resize(&mut new, size);
        let k = (size.width / doc.slide_size.width).min(size.height / doc.slide_size.height);
        let after = letter_sizes(&new);
        let bad = before
            .iter()
            .zip(&after)
            .filter(|(b, a)| *b * k > 1.0 && (*a - *b * k).abs() > 0.02)
            .count();
        if bad > 0 {
            wrong.push(format!(
                "{name}: {bad} letras de {} sin escalar",
                before.len()
            ));
        }
        report(name, &new);
    }
    let was = footers::state(&doc);
    let mut new = doc.clone();
    for kind in [PhType::SlideNum, PhType::Date, PhType::Footer] {
        footers::apply(&mut new, kind, true, "Pie de prueba");
    }
    let on = footers::state(&new);
    if !(on.number && on.date && on.footer == "Pie de prueba") {
        wrong.push(format!("no se ponen: {was:?} {on:?}"));
    }
    report("pie", &new);
    for kind in [PhType::SlideNum, PhType::Date, PhType::Footer] {
        footers::apply(&mut new, kind, false, "");
    }
    let off = footers::state(&new);
    if off.number && !off.number_fixed || off.date && !off.date_fixed || !off.footer.is_empty() {
        wrong.push(format!("no se quitan: {was:?} {off:?}"));
    }
    report("sin pie", &new);
    out.extend(wrong);
    out
}
