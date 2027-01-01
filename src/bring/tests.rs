use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use deckcraft_engine::{
    model::{MediaItem, SchemeSlot},
    render::{RenderOpts, render_slide},
};
use serde_json::Value;

use super::*;

fn open(bytes: &[u8]) -> Option<u64> {
    engine::session(|s| {
        let token = s.stage_loaded(file::loaded_file("a.pptx", bytes).ok()?);
        s.execute("file.adopt", &json!({"path": "a.pptx", "token": token}))
            .ok()?;
        Some(s.active()?.uid)
    })
}

fn doc(uid: u64) -> Arc<Presentation> {
    engine::read(uid, |d| d.doc.clone()).unwrap()
}

/// Como al pulsar Ctrl+C con esas diapositivas elegidas.
fn copy(uid: u64, slides: &[usize]) {
    engine::with(uid, |s| {
        let d = s.doc_mut().unwrap();
        d.selection.slides = slides.iter().map(|i| d.doc.slides[*i].id).collect();
        d.selection.slide = slides[0];
        d.selection.shapes.clear();
        d.selection.text = None;
    });
    let chosen = chosen(uid);
    engine::run(uid, "edit.copy", json!({"scope": "slides"})).unwrap();
    remember(uid, chosen);
}

fn fresh(theme: &str) -> u64 {
    engine::session(|s| {
        s.execute("file.new", &json!({})).unwrap();
        s.execute("design.theme", &json!({"name": theme})).unwrap();
        s.active().unwrap().uid
    })
}

/// Una presentación de dos diapositivas: la segunda con texto, imagen y un enlace a la primera.
fn full() -> u64 {
    let uid = fresh("Ember");
    engine::run(uid, "slide.new", json!({"layout": "Two Content"})).unwrap();
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    engine::run(
        uid,
        "insert.picture",
        json!({"data": png, "name": "a.png", "rect": [10, 10, 50, 50]}),
    )
    .unwrap();
    change(uid, |doc| {
        let first = doc.slides[0].id;
        let slide = Arc::make_mut(&mut doc.slides[1]);
        slide.notes = deckcraft_engine::model::TextBody::from_text("Mis notas");
        for (i, text) in ["Título", "Izquierda", "Derecha"].into_iter().enumerate() {
            slide.shapes[i].text = Some(deckcraft_engine::model::TextBody::from_text(text));
        }
        slide.shapes[0].click =
            serde_json::from_value(json!({"action": {"kind": "slide", "slide": first}})).ok();
        assert!(slide.shapes[0].click.is_some());
    });
    uid
}

fn change(uid: u64, f: impl FnOnce(&mut Presentation)) {
    engine::with(uid, |s| f(Arc::make_mut(&mut s.doc_mut().unwrap().doc)));
}

fn count_steps(uid: u64) -> usize {
    engine::read(uid, |d| d.history.undo.len()).unwrap()
}

#[test]
fn slides_take_the_look_of_where_they_are_pasted() {
    let (from, to) = (full(), fresh("Harbor"));
    let before = count_steps(to);
    copy(from, &[1]);
    assert!(is_foreign(to) && !is_foreign(from) && looks_different(to));
    paste(to, false).unwrap();
    let new = doc(to);
    assert_eq!((new.slides.len(), new.masters.len()), (2, 1));
    let slide = &new.slides[1];
    assert_eq!(new.layout(slide.layout).unwrap().1.name, "Two Content");
    assert_eq!(slide.notes.text(), "Mis notas");
    assert!(
        slide.shapes[0].click.is_none(),
        "esa diapositiva no ha venido"
    );
    let picture = media_refs::slide_media(slide);
    assert!(new.media(picture[0]).unwrap().data.starts_with(b"\x89PNG"));
    assert_eq!(count_steps(to), before + 1);
    // Otra vez: la imagen no se repite.
    paste(to, false).unwrap();
    assert_eq!(doc(to).media.len(), new.media.len());
}

#[test]
fn slides_can_keep_their_look_and_share_it() {
    let (from, to) = (full(), fresh("Harbor"));
    copy(from, &[0, 1]);
    paste(to, true).unwrap();
    paste(to, true).unwrap();
    let new = doc(to);
    assert_eq!((new.slides.len(), new.masters.len()), (5, 2));
    let accent = |i: usize| {
        let (master, _) = new.master_for(&new.slides[i]).unwrap();
        master.theme.colors.get(SchemeSlot::Accent1)
    };
    let source = doc(from).masters[0].theme.colors.get(SchemeSlot::Accent1);
    assert!((1..5).all(|i| accent(i) == source) && accent(0) != source);
    assert!(
        new.slides[2].shapes[0].click.is_some(),
        "el enlace sigue a la copia"
    );
    assert!(new.validate().is_empty(), "{:?}", new.validate());
}

#[test]
fn what_has_no_gap_there_stays_put() {
    let (from, to) = (full(), fresh("Harbor"));
    change(to, |doc| {
        let master = Arc::make_mut(&mut doc.masters[0]);
        master.layouts.retain(|l| l.name == "Title Only");
        let only = master.layouts[0].id;
        for slide in &mut doc.slides {
            Arc::make_mut(slide).layout = only;
        }
    });
    let source = doc(from);
    let here = Ctx::for_slide(&source, &source.slides[1]).unwrap();
    let was: Vec<_> = source.slides[1].shapes[1..3]
        .iter()
        .map(|s| resolve::xfrm(&here, s))
        .collect();
    copy(from, &[1]);
    paste(to, false).unwrap();
    let new = doc(to);
    let slide = new.slides.last().unwrap();
    let now = Ctx::for_slide(&new, slide).unwrap();
    assert!(slide.shapes[0].ph_type().is_some_and(|t| t.is_title()));
    let seen: Vec<_> = slide.shapes[1..3]
        .iter()
        .map(|s| resolve::xfrm(&now, s))
        .collect();
    assert_eq!(seen, was);
}

// --- Con archivos reales ------------------------------------------------------------------------

/// El contenido de una diapositiva sin los números que cambian al llevarla o al guardar.
fn content(doc: &Presentation, slide: &Slide) -> BTreeSet<String> {
    let mut order: HashMap<u64, usize> = HashMap::new();
    deckcraft_engine::model::walk(&slide.shapes, &mut |s, _| {
        let n = order.len();
        order.insert(s.id.0.into(), n);
    });
    let media: HashMap<u64, &MediaItem> = doc.media.iter().map(|m| (m.id.0.into(), m)).collect();
    let mut out = BTreeSet::new();
    leaves(
        &serde_json::to_value(slide).unwrap(),
        "",
        &order,
        &media,
        &mut out,
    );
    out
}

/// Dónde hay un número de archivo.
const FILES: [&str; 10] = [
    "parts", "media", "image", "svg", "pdf", "original", "poster", "sound", "picture", "preview",
];

fn leaves(
    value: &Value,
    path: &str,
    order: &HashMap<u64, usize>,
    media: &HashMap<u64, &MediaItem>,
    out: &mut BTreeSet<String>,
) {
    let key = path.rsplit('.').next().unwrap_or_default();
    match value {
        // La letra que traía de los ajustes de su presentación se escribe en cada cuadro: se ve en
        // el dibujo.
        _ if key == "levels" && path.contains("listStyle") => {}
        // Un enlace a una diapositiva que no se ha traído se quita.
        Value::Object(map) if map.get("action").is_some_and(|a| a["kind"] == "slide") => {}
        Value::Null if ["click", "link", "hover"].contains(&key) => {}
        // El mismo estilo de tabla, con su nombre y con su número.
        Value::String(text) if text == "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}" => {
            out.insert(format!("{path} = \"medium2-accent1\""));
        }
        Value::Object(map) => {
            for (k, v) in map {
                if ![
                    "id",
                    "layout",
                    "timing",
                    "slide",
                    "zoomReturn",
                    "made",
                    "of",
                ]
                .contains(&k.as_str())
                {
                    leaves(v, &format!("{path}.{k}"), order, media, out);
                }
            }
        }
        Value::Array(list) if path.ends_with(".paragraphs") && list.len() < 2 => {
            if let Some(first) = list.first().filter(|p| p["runs"] != json!([])) {
                leaves(first, path, order, media, out);
            }
        }
        Value::Array(list) => {
            out.insert(format!("{path} × {}", list.len()));
            for (i, v) in list.iter().enumerate() {
                leaves(v, &format!("{path}[{i}]"), order, media, out);
            }
        }
        Value::Number(n) => {
            let whole = n.as_u64();
            if ["shape", "trigger", "end[0]", "start[0]"].contains(&key)
                && let Some(n) = whole.and_then(|n| order.get(&n))
            {
                out.insert(format!("{path} = objeto {n}"));
            } else if let Some(m) = whole
                .filter(|_| {
                    let name = key.split('[').next().unwrap_or_default();
                    FILES.contains(&name) || name == "data" && path.contains(".diagram.")
                })
                .and_then(|n| media.get(&n))
            {
                out.insert(format!("{path} = archivo de {}", m.data.len()));
            } else {
                out.insert(format!("{path} = {:.0}", n.as_f64().unwrap_or(0.0)));
            }
        }
        // El número de diapositiva es otro.
        Value::String(text) if text.parse::<u32>().is_ok() => {}
        Value::String(text) if text.contains("rId") || key == "xml" || path.contains(".kept.") => {
            let digits = |c: char| c.is_ascii_digit();
            let plain: Vec<_> = text.split(digits).filter(|p| !p.is_empty()).collect();
            out.insert(format!("{path} = {}", plain.concat()));
        }
        other => {
            out.insert(format!("{path} = {other}"));
        }
    }
}

fn saved(doc: &Presentation) -> Option<Presentation> {
    let bytes = file::save_bytes(doc, "pptx").ok()?;
    Some(file::loaded_file("a.pptx", &bytes).ok()?.doc)
}

/// La parte de los puntos que se ven distintos.
fn difference(a: (&Arc<Presentation>, usize), b: (&Arc<Presentation>, usize)) -> f64 {
    let draw = |(doc, i): (&Arc<Presentation>, usize)| {
        let scale = 320.0 / doc.slide_size.width;
        let size = Some((320, (doc.slide_size.height * scale).round() as u32));
        let opts = RenderOpts {
            scale,
            size,
            ..Default::default()
        };
        render_slide(doc, i, &opts)
    };
    let (a, b) = (draw(a), draw(b));
    let wrong = a.pixels.chunks(4).zip(b.pixels.chunks(4));
    let wrong = wrong.filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 40));
    wrong.count() as f64 / (a.pixels.len() / 4).max(1) as f64
}

/// Lleva diapositivas de `from` a `to` de las dos maneras, guarda y vuelve a abrir.
fn check(from: &Path, to: &Path) -> Vec<String> {
    let Some(from) = std::fs::read(from).ok().and_then(|b| open(&b)) else {
        return vec![];
    };
    let Some(to) = std::fs::read(to).ok().and_then(|b| open(&b)) else {
        return vec![];
    };
    let source = doc(from);
    let before = doc(to);
    let mut slides: Vec<usize> = (0..source.slides.len()).collect();
    slides.sort_by_key(|i| std::cmp::Reverse(source.slides[*i].shapes.len()));
    slides.truncate(4);
    slides.sort();
    let mut out = vec![];
    if !slides.is_empty() {
        let usual = saved(&source).unwrap();
        let usual_there = saved(&before).unwrap();
        copy(from, &slides);
        for keep in [true, false] {
            let what = if keep { "origen" } else { "destino" };
            if let Err(error) = paste(to, keep) {
                out.push(format!("{what}: {error}"));
                continue;
            }
            let new = doc(to);
            if !new.validate().is_empty() {
                out.push(format!("{what}: {:?}", new.validate()));
            }
            let Some(new) = saved(&new) else {
                out.push(format!("{what}: no se guarda o no se abre"));
                continue;
            };
            let new = Arc::new(new);
            let at = usize::from(!before.slides.is_empty());
            if new.slides.len() != before.slides.len() + slides.len() {
                out.push(format!("{what}: faltan diapositivas"));
                continue;
            }
            for (k, i) in slides.iter().enumerate() {
                let (old, now) = (
                    content(&usual, &usual.slides[*i]),
                    content(&new, &new.slides[at + k]),
                );
                let same_size = source.slide_size == before.slide_size;
                let gone: Vec<_> = old.symmetric_difference(&now).take(4).collect();
                if keep && same_size && !gone.is_empty() {
                    out.push(format!("{what} {i}: {gone:?}"));
                }
                let usual = Arc::new(usual.clone());
                let seen = difference((&usual, *i), (&new, at + k));
                if keep && seen > 0.01 && same_size {
                    if let Ok(folder) = std::env::var("PETAL_OUT") {
                        for (name, doc, i) in [("a", &usual, *i), ("b", &new, at + k)] {
                            let scale = 480.0 / doc.slide_size.width;
                            let opts = RenderOpts {
                                scale,
                                ..Default::default()
                            };
                            let png = render_slide(doc, i, &opts).to_png();
                            let _ = std::fs::write(format!("{folder}/{from}-{k}-{name}.png"), png);
                        }
                    }
                    out.push(format!(
                        "{what} {i}: se ve distinta ({:.1} %)",
                        seen * 100.0
                    ));
                }
            }
            // Las que ya estaban siguen igual.
            let rest = (0..new.slides.len()).filter(|i| !(at..at + slides.len()).contains(i));
            for (old, i) in rest.enumerate() {
                let was = content(&usual_there, &usual_there.slides[old]);
                let now = content(&new, &new.slides[i]);
                let gone: Vec<_> = was.symmetric_difference(&now).take(4).collect();
                if !gone.is_empty() {
                    out.push(format!("{what}: cambia la {old}, que ya estaba: {gone:?}"));
                }
            }
            engine::run(to, "edit.undo", json!({})).unwrap();
            if doc(to).slides != before.slides || doc(to).media.len() != before.media.len() {
                out.push(format!("{what}: deshacer no vuelve"));
            }
        }
        if !Arc::ptr_eq(&doc(from), &source) {
            out.push("cambia la de origen".into());
        }
    }
    for uid in [from, to] {
        engine::run(uid, "file.close", json!({})).unwrap();
    }
    out
}

/// Con archivos reales, por parejas: `PETAL_DECKS=<carpeta> cargo test --bin petal bring_from_disk
/// -- --ignored --nocapture`. Con `PETAL_STEP=5`, una pareja de cada cinco.
#[test]
#[ignore]
fn bring_from_disk() {
    let folder = std::env::var("PETAL_DECKS").unwrap();
    let step = std::env::var("PETAL_STEP").map_or(1, |s| s.parse().unwrap());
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
                    let i = step * next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(from) = files.get(i) else { break };
                    let to = &files[(i + files.len() / 2 + 1) % files.len()];
                    let result = std::panic::catch_unwind(|| check(from, to));
                    for line in result.unwrap_or_else(|_| vec!["se cierra".into()]) {
                        let line: String = line.chars().take(700).collect();
                        let name = |p: &Path| p.file_stem().unwrap().display().to_string();
                        println!("{} en {}: {line}", name(from), name(to));
                    }
                }
            });
        }
    });
}
