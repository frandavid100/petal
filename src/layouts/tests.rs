use std::{collections::BTreeSet, path::PathBuf};

use deckcraft_engine::cmd::file;
use serde_json::{Value, json};

use super::*;

fn open_bytes(bytes: &[u8]) -> Option<u64> {
    engine::session(|s| {
        let token = s.stage_loaded(file::loaded_file("a.pptx", bytes).ok()?);
        s.execute("file.adopt", &json!({"path": "a.pptx", "token": token}))
            .ok()?;
        Some(s.active()?.uid)
    })
}

fn fresh() -> u64 {
    engine::session(|s| {
        s.execute("file.new", &json!({})).unwrap();
        s.execute("slide.new", &json!({"layout": "Title and Content"}))
            .unwrap();
        s.active().unwrap().uid
    })
}

fn doc(uid: u64) -> Arc<Presentation> {
    engine::read(uid, |d| d.doc.clone()).unwrap()
}

fn steps(uid: u64) -> usize {
    engine::read(uid, |d| d.history.undo.len()).unwrap()
}

/// Dónde se ve cada objeto de las diapositivas, y con qué letra.
fn seen(doc: &Presentation) -> Vec<(ShapeId, Xfrm, Vec<Option<f64>>)> {
    let mut seen = vec![];
    for slide in &doc.slides {
        let Some(ctx) = resolve::Ctx::for_slide(doc, slide) else {
            continue;
        };
        for shape in &slide.shapes {
            let paragraphs = shape.text.iter().flat_map(|t| &t.paragraphs);
            let sizes = paragraphs
                .flat_map(|p| p.runs.iter().map(move |r| (p, r)))
                .map(|(p, r)| resolve::run(&ctx, shape, p, &r.props).size);
            seen.push((shape.id, resolve::xfrm(&ctx, shape), sizes.collect()));
        }
    }
    seen
}

#[test]
fn the_list_has_the_master_first() {
    let uid = fresh();
    open(uid);
    assert_eq!(
        current(uid),
        Some(Place {
            master: 0,
            layout: None
        })
    );
    step(uid, Step::Previous);
    assert_eq!(current(uid).unwrap().layout, None);
    step(uid, Step::Next);
    assert_eq!(current(uid).unwrap().layout, Some(0));
    step(uid, Step::First);
    assert_eq!(current(uid).unwrap().layout, None);
    let last = places(&doc(uid)).pop();
    step(uid, Step::Last);
    assert_eq!(current(uid), last);
    step(uid, Step::Next);
    assert_eq!(current(uid), last);
    close(uid);
    assert!(!is_open(uid));
    assert_eq!(engine::read(uid, |d| d.selection.slide), Some(1));
}

#[test]
fn a_copy_is_apart_from_its_original() {
    let uid = fresh();
    let place = Place {
        master: 0,
        layout: Some(1),
    };
    go(uid, place);
    let before = doc(uid);
    duplicate(uid, place).unwrap();
    let after = doc(uid);
    let (old, new) = (&after.masters[0].layouts[1], &after.masters[0].layouts[2]);
    assert_eq!(old, &before.masters[0].layouts[1]);
    assert_eq!(current(uid).unwrap().layout, Some(2));
    assert_ne!(old.name, new.name);
    let ids = |l: &Layout| l.shapes.iter().map(|s| s.id).collect::<HashSet<_>>();
    assert!(ids(old).is_disjoint(&ids(new)));
    assert!(can_delete(&after, current(uid).unwrap()) && !can_delete(&after, place));
    duplicate(uid, current(uid).unwrap()).unwrap();
    let names: HashSet<String> = doc(uid).masters[0]
        .layouts
        .iter()
        .map(|l| l.name.clone())
        .collect();
    assert_eq!(names.len(), after.masters[0].layouts.len() + 1);
}

#[test]
fn a_new_gap_is_one_step_and_says_what_it_is_for() {
    let uid = fresh();
    open(uid);
    assert!(engine::read(uid, |d| gaps().iter().any(|(g, _)| can_add_gap(d, g))) == Some(false));
    add(uid).unwrap();
    for (kind, _) in gaps().into_iter().skip(1) {
        let before = steps(uid);
        add_gap(uid, kind).unwrap();
        assert_eq!(steps(uid), before + 1, "{kind}");
    }
    let doc = doc(uid);
    let layout = layout_at(&doc, current(uid).unwrap()).unwrap();
    assert_eq!(layout.shapes.len(), 6);
    let said = |s: &Shape| !s.text.as_ref().unwrap().is_empty() && !s.name.is_empty();
    assert!(layout.shapes.iter().all(said));
    let indexes: HashSet<u32> = layout
        .shapes
        .iter()
        .map(|s| s.ph.as_ref().unwrap().idx)
        .collect();
    assert_eq!(indexes.len(), 6);
}

#[test]
fn what_was_written_in_a_removed_gap_stays_put() {
    let uid = fresh();
    let id = doc(uid).slides[1].shapes[1].id;
    engine::run(uid, "text.edit", json!({"id": id})).unwrap();
    engine::with(uid, |s| s.type_text("Uno").unwrap());
    go(
        uid,
        Place {
            master: 0,
            layout: Some(1),
        },
    );
    let gap = engine::read(uid, |d| d.shapes()[1].id).unwrap();
    engine::run(uid, "edit.select", json!({"ids": [gap]})).unwrap();
    engine::run(uid, "format.size", json!({"size": 17})).unwrap();
    let (before, count) = (seen(&doc(uid)), steps(uid));
    keep_places(uid, || engine::run(uid, "edit.delete", json!({})).unwrap());
    assert!(engine::read(uid, |d| d.shape(gap).is_none()).unwrap());
    assert_eq!(seen(&doc(uid)), before);
    assert_eq!(steps(uid), count + 1);
    engine::run(uid, "edit.undo", json!({})).unwrap();
    assert!(doc(uid).slides[1].shapes[1].xfrm.is_none());
}

#[test]
fn slide_orders_wait_while_a_layout_is_edited() {
    let uid = fresh();
    assert!(engine::enabled(uid, "slide.new"));
    open(uid);
    assert!(!engine::enabled(uid, "slide.new") && !engine::enabled(uid, "transition.set"));
    engine::run(uid, "slide.go", json!({"index": 0})).unwrap();
    assert!(!is_open(uid) && engine::enabled(uid, "slide.new"));
}

#[test]
fn a_removed_gap_leaves_no_animations() {
    let uid = fresh();
    let at = Place {
        master: 0,
        layout: Some(1),
    };
    go(uid, at);
    let ids = engine::read(uid, |d| [d.shapes()[0].id, d.shapes()[1].id]).unwrap();
    engine::change(uid, "Animation", |doc, _| {
        let layout = &mut Arc::make_mut(&mut doc.masters[0]).layouts[1];
        layout.animations = ids
            .map(|shape| deckcraft_engine::model::anim::Animation {
                shape,
                ..Default::default()
            })
            .into();
    })
    .unwrap();
    engine::run(uid, "edit.select", json!({"ids": [ids[1]]})).unwrap();
    keep_places(uid, || engine::run(uid, "edit.delete", json!({})).unwrap());
    let doc = doc(uid);
    let left = &layout_at(&doc, at).unwrap().animations;
    assert_eq!(left.iter().map(|a| a.shape).collect::<Vec<_>>(), [ids[0]]);
}

#[test]
fn empty_gaps_are_drawn_with_their_prompt() {
    let uid = crate::files::new().unwrap();
    assert_eq!(engine::read(uid, |d| d.is_dirty()), Some(false));
    let doc = doc(uid);
    let at = Place {
        master: 0,
        layout: Some(1),
    };
    let layout = layout_at(&doc, at).unwrap();
    let drawn = with_prompts(&doc, at, Some(layout.shapes[1].id));
    let text = |i: usize| layout_at(&drawn, at).unwrap().shapes[i].text.clone();
    assert!(text(0).is_some_and(|t| !t.is_empty()));
    assert!(text(1).is_none_or(|t| t.is_empty()));
    let whole = Place { layout: None, ..at };
    assert!(Arc::ptr_eq(&doc, &with_prompts(&doc, whole, None)));
}

// --- Con archivos reales ------------------------------------------------------------------------

/// Los valores de un JSON con su camino. Los identificadores y las partes del archivo cambian de
/// número al guardar, y no cuentan.
fn leaves(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let skipped = [
                    "id", "trigger", "shape", "raw", "rawExt", "timing", "media", "layout",
                    "parts", "rels", "kept", "preview", "svg", "pdf", "of", "made", "original",
                    "picture", "poster", "sound",
                ];
                if !skipped.contains(&key.as_str()) {
                    leaves(value, &format!("{path}.{key}"), out);
                }
            }
        }
        // Un objeto sin texto vuelve con un párrafo vacío.
        Value::Array(list) if path.ends_with(".paragraphs") && list.len() < 2 => {
            if let Some(first) = list.first().filter(|p| p["runs"] != json!([])) {
                leaves(first, path, out);
            }
        }
        Value::Array(list) => {
            out.push(format!("{path} × {}", list.len()));
            for (i, value) in list.iter().enumerate() {
                leaves(value, &format!("{path}[{i}]"), out);
            }
        }
        // El archivo mide en enteros: una fracción de punto no es un cambio.
        Value::Number(n) => out.push(format!("{path} = {:.1}", n.as_f64().unwrap_or(0.0))),
        // Los objetos incrustados guardan dentro el número de su archivo.
        Value::String(text) if path.ends_with(".xml") => {
            let parts = text
                .split("rId")
                .map(|p| p.trim_start_matches(|c: char| c.is_ascii_digit()));
            out.push(format!("{path} = {}", parts.collect::<String>()));
        }
        other => out.push(format!("{path} = {other}")),
    }
}

/// Lo que cambia en patrones, diseños y diapositivas al guardar y volver a abrir.
fn lost(doc: &Presentation) -> BTreeSet<String> {
    let Ok(bytes) = file::save_bytes(doc, "pptx") else {
        return ["no se guarda".into()].into();
    };
    let Ok(again) = file::loaded_file("a.pptx", &bytes) else {
        return ["no se abre".into()].into();
    };
    let all = |doc: &Presentation| {
        let mut out = vec![];
        for (i, master) in doc.masters.iter().enumerate() {
            leaves(
                &serde_json::to_value(master).unwrap(),
                &format!("m{i}"),
                &mut out,
            );
        }
        for (i, slide) in doc.slides.iter().enumerate() {
            leaves(
                &serde_json::to_value(slide).unwrap(),
                &format!("s{i}"),
                &mut out,
            );
            let layout = doc.layout(slide.layout).map(|(_, l)| l.name.clone());
            out.push(format!("s{i} usa {layout:?}"));
        }
        out
    };
    let (old, new) = (all(doc), all(&again.doc));
    let (a, b): (BTreeSet<_>, BTreeSet<_>) = (old.into_iter().collect(), new.into_iter().collect());
    // Un diseño de más corre el número de los siguientes.
    let plain = |line: &String| match line.split_once(".layouts[") {
        Some((a, b)) => format!("{a}.layouts{}", b.split_once(']').map_or("", |(_, b)| b)),
        None => line.clone(),
    };
    a.symmetric_difference(&b).map(plain).collect()
}

fn check(path: &std::path::Path) -> Vec<String> {
    let Some(uid) = std::fs::read(path).ok().and_then(|b| open_bytes(&b)) else {
        return vec!["no se abre".into()];
    };
    let original = doc(uid);
    let usual = lost(&original);
    let mut out = vec![];
    let folder = std::env::var("PETAL_OUT").ok();
    let mut report = |what: &str| {
        let doc = doc(uid);
        if let Some(folder) = &folder {
            let name = path.file_stem().unwrap().display();
            let bytes = file::save_bytes(&doc, "pptx").unwrap();
            std::fs::write(format!("{folder}/{name}_{what}.pptx"), bytes).unwrap();
        }
        let new: Vec<String> = lost(&doc).difference(&usual).cloned().collect();
        if !new.is_empty() {
            out.push(format!("{what}: {} cambios: {new:?}", new.len()));
        }
        while steps(uid) > 0 {
            engine::run(uid, "edit.undo", json!({})).unwrap();
        }
    };
    let run = |command: &str, params: Value| {
        keep_places(uid, || engine::run(uid, command, params)).map(|_| ())
    };
    let mut failed = vec![];
    let mut must = |what: &str, result: Result<(), String>| {
        if let Err(error) = result {
            failed.push(format!("{what}: {error}"));
        }
    };

    // El patrón: algo nuevo en todas, otro fondo y otra letra.
    open(uid);
    must(
        "forma",
        run(
            "shape.insert",
            json!({"preset": "ellipse", "rect": [10, 10, 40, 40]}),
        ),
    );
    must(
        "fondo",
        run("design.background", json!({"color": "#FFEECC"})),
    );
    let title = engine::read(uid, |d| {
        let mut shapes = d.shapes().iter();
        shapes
            .find(|s| s.ph_type().is_some_and(PhType::is_title))
            .map(|s| s.id)
    });
    if let Some(Some(id)) = title {
        must("elegir", run("edit.select", json!({"ids": [id]})));
        must("letra", run("format.size", json!({"size": 33})));
    }
    report("patron");

    // Los diseños: duplicar, cambiar de nombre, uno nuevo con todos los huecos, y quitar.
    let slide = original.slides.first();
    let at = slide.and_then(|slide| {
        let master = original
            .masters
            .iter()
            .position(|m| m.layout(slide.layout).is_some())?;
        let layouts = &original.masters[master].layouts;
        let layout = layouts.iter().position(|l| l.id == slide.layout);
        Some(Place { master, layout })
    });
    if let Some(at) = at {
        go(uid, at);
        must("duplicar", duplicate(uid, at));
        must("nombre", rename(uid, current(uid).unwrap(), "Otro & <más>"));
        must("nuevo", add(uid));
        for (kind, _) in gaps().into_iter().skip(1) {
            must(kind, add_gap(uid, kind));
        }
        let now = doc(uid);
        let spare = |p: &Place| p.layout < at.layout && can_delete(&now, *p);
        if let Some(spare) = places(&now).into_iter().find(spare) {
            must("quitar", delete(uid, spare));
        }
        report("disenos");

        // Quitar todos los huecos del diseño que usa la primera: nada se mueve.
        go(uid, at);
        let before = seen(&doc(uid));
        let ids: Vec<ShapeId> = engine::read(uid, |d| {
            let shapes = d.shapes().iter();
            shapes.filter(|s| s.ph.is_some()).map(|s| s.id).collect()
        })
        .unwrap();
        if !ids.is_empty() {
            must("elegir", run("edit.select", json!({"ids": ids})));
            must("huecos", run("edit.delete", json!({})));
            let after = seen(&doc(uid));
            let moved: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
            if let Some(first) = moved.first() {
                failed.push(format!("se mueven {}: {first:?}", moved.len()));
            }
            report("huecos");
        }
    }
    if *doc(uid) != *original {
        failed.push("deshacer no lo deja como estaba".into());
    }
    engine::close_now(uid);
    out.extend(failed);
    out
}

/// Con archivos reales: `PETAL_DECKS=<carpeta> cargo test --bin petal layouts_from_disk -- --ignored --nocapture`.
/// Con `PETAL_OUT=<carpeta>` deja ahí lo que se guardaría, para mirarlo.
#[test]
#[ignore]
fn layouts_from_disk() {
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
                        let line: String = line.chars().take(1500).collect();
                        println!("{}: {line}", path.file_name().unwrap().display());
                    }
                }
            });
        }
    });
}
