//! Sesiones largas de edición con presentaciones de verdad, como en Leaf:
//! `PETAL_SESSIONS=<carpeta> cargo test long_sessions -- --ignored --nocapture`.
//! Con `PETAL_OUT` deja lo que ha salido distinto. Con `PETAL_SEED` son otras; con `PETAL_ROUNDS`, más largas; con `PETAL_EVERY=10`, uno de cada
//! diez archivos; con `PETAL_TRACE=1` cuenta cada orden y mira tras
//! cada una si la diapositiva se guarda igual.
//!
//! Cada ronda hace 20 cambios al azar con las órdenes que da la interfaz. Después los deshace de
//! uno en uno comparando la presentación con la que había en cada paso, los rehace, guarda, vuelve
//! a abrir y compara el texto y el dibujo de las diapositivas tocadas.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use deckcraft_engine::{
    cmd::file,
    geom::Point,
    model::{
        PhType, Presentation, ShapeId, ShapeKind, Slide,
        anim::TextBuild,
        text::{Action, RunKind},
        walk,
    },
    render::Image,
};
use serde_json::{Value, json};

use crate::{
    chart::{self, look::Kind},
    clips, crop, drawing, engine, files, footers, links, placeholder, shadow, slide_size, tables,
};

const EDITS: usize = 20;

/// Números al azar que se pueden repetir (xorshift64*).
pub struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as usize % n.max(1)
    }
    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

pub fn doc(uid: u64) -> Arc<Presentation> {
    engine::read(uid, |d| d.doc.clone()).unwrap()
}

/// Lo que se puede elegir en la diapositiva: su número, si tiene texto y si es una tabla.
/// Su número, si lleva texto y, en las tablas, sus filas y columnas.
pub type Object = (u32, bool, Option<(usize, usize)>);

pub fn objects(uid: u64) -> Vec<Object> {
    engine::read(uid, |d| {
        let each = d.shapes().iter().map(|s| {
            let table = match &s.kind {
                ShapeKind::Table(t) => Some((t.rows.len(), t.cols.len())),
                _ => None,
            };
            (s.id.0, s.text.is_some(), table)
        });
        each.collect()
    })
    .unwrap()
}

/// Los cambios que hace Petal y no el motor: recorte, tamaño, pie, enlaces, vídeo, párrafos,
/// tablas y sombra.
fn own_edit(uid: u64, dice: &mut Dice) -> Option<String> {
    let run = |command: &str, params: Value| -> Option<String> {
        let said = format!("{command} {params}");
        let can = engine::enabled(uid, command);
        can.then(|| engine::run(uid, command, params).ok())?
            .map(|_| said)
    };
    let whole = |what: PhType, on: bool| {
        engine::step(uid, "Header & Footer", |doc, _| {
            footers::apply(doc, what, on, if on { "Pie ñ" } else { "" });
            Some(())
        })
        .map(|()| format!("{what:?} {on}"))
    };
    let on = dice.below(3) > 0;
    match dice.below(12) {
        0 => {
            let (size, _) = *dice.pick(&slide_size::names());
            slide_size::set(uid, size);
            return Some(format!("tamaño {size}"));
        }
        1 => return whole(PhType::SlideNum, on),
        2 => return whole(PhType::Date, on),
        3 => return whole(PhType::Footer, on),
        4 => {
            return clips::put_any(uid, on).map(|()| format!("vídeo {on}"));
        }
        _ => {}
    }
    let all = objects(uid);
    if all.is_empty() {
        return None;
    }
    let (id, text, table) = *dice.pick(&all);
    engine::run(uid, "edit.select", json!({"ids": [id]})).ok()?;
    if let Some((rows, columns)) = table {
        let cell = [dice.below(rows), dice.below(columns)];
        let _ = engine::run(uid, "text.edit", json!({"id": id, "cell": cell}));
        let (style, _) = dice.pick(&tables::styles()).clone();
        return match dice.below(4) {
            0 => run("table.style", json!({"style": style})),
            1 => run("table.style", json!({"clear": true})),
            2 => run("table.borders", json!({"which": "all", "width": 3.0})),
            _ => run(
                "table.borders",
                json!({"which": "outside", "color": "#c01c28"}),
            ),
        };
    }
    let crop = engine::read(uid, crop::chosen).flatten();
    if let Some(picture) = crop.filter(|_| on) {
        let frame = picture.frame.affine();
        let (w, h) = (picture.frame.w, picture.frame.h);
        let mut crop = crop::Crop::new(picture);
        crop.press(frame * Point::new(w, h / 2.0), 0.1);
        crop.pull(frame * Point::new(w * 0.7, h / 2.0), false);
        if !crop.release() {
            return None;
        }
        crop.apply(uid);
        return Some("recorte".into());
    }
    let action = match dice.below(3) {
        0 => None,
        1 => Some(Action::Url {
            url: "https://example.org/ñ".into(),
        }),
        _ => {
            let doc = doc(uid);
            let slide = dice.pick(&doc.slides).id;
            Some(Action::Slide { slide })
        }
    };
    match dice.below(4) {
        0 => run(
            "shape.effects",
            json!({"shadow": dice.pick(&shadow::SHADOWS)}),
        ),
        1 if text => {
            let _ = engine::run(uid, "text.edit", json!({"id": id, "end": false}));
            run("format.paragraph", json!({"spaceBefore": dice.below(30)}))
        }
        2 if text => {
            let _ = engine::run(uid, "text.edit", json!({"id": id, "end": false}));
            let _ = engine::run(uid, "text.selectWord", json!({}));
            let said = format!("enlace de texto {action:?}");
            links::put(uid, false, action).map(|()| said)
        }
        _ => {
            let said = format!("enlace de objeto {action:?}");
            links::put(uid, true, action).map(|()| said)
        }
    }
}

/// Un cambio como los de la interfaz. Nada si aquí no se puede.
pub fn edit(uid: u64, dice: &mut Dice) -> Option<String> {
    let slides = doc(uid).slides.len();
    if slides > 0 && dice.below(4) == 0 {
        return own_edit(uid, dice);
    }
    let run = |command: &str, params: Value| -> Option<String> {
        // Lo que la interfaz tiene en gris no se prueba.
        let own = command.starts_with("edit.select") || command.starts_with("text.");
        if !own && !engine::enabled(uid, command) {
            return None;
        }
        let said = format!("{command} {params}");
        engine::run(uid, command, params).ok().map(|_| said)
    };
    if dice.below(3) == 0 || slides == 0 {
        run("slide.go", json!({"index": dice.below(slides)}));
    }
    let all = objects(uid);
    let select = |id: u32| engine::run(uid, "edit.select", json!({"ids": [id]})).ok();
    let color = *dice.pick(&["#c01c28", "accent2", "tx1", "#ffffff"]);
    if dice.below(3) > 0 && !all.is_empty() {
        let (id, text, table) = *dice.pick(&all);
        select(id);
        if let Some((rows, columns)) = table {
            if dice.below(6) == 0 {
                return run("shape.fill", json!({"color": color}))
                    .or_else(|| run("shape.line", json!({"color": color, "width": 2.25})));
            }
            let cell = [dice.below(rows), dice.below(columns)];
            run("text.edit", json!({"id": id, "cell": cell}));
            return match dice.below(10) {
                0 => run("table.insertRowAbove", json!({})),
                1 => run("table.insertRowBelow", json!({})),
                2 => run("table.insertColumnLeft", json!({})),
                3 => run("table.insertColumnRight", json!({})),
                4 => run("table.deleteRow", json!({})),
                5 => run("table.deleteColumn", json!({})),
                6 => run("table.cellFill", json!({"color": color})),
                7 => run("table.options", json!({"bandedRows": dice.below(2) == 0})),
                _ => run("text.insert", json!({"text": "Celda ñ"})),
            };
        }
        if let Some((id, chart)) = chart::selected(uid).filter(|(_, c)| chart::editable(c)) {
            if dice.below(6) == 0 {
                return run("shape.fill", json!({"color": color}))
                    .or_else(|| run("shape.line", json!({"color": color, "width": 2.25})));
            }
            let kind = *dice.pick(&[Kind::Column, Kind::Line, Kind::Pie]);
            let new = match dice.below(4) {
                0 => chart::restyle(&chart, |raw| chart::look::set_title(raw, "Título ñ")),
                1 => chart::restyle(&chart, |raw| {
                    chart::look::set_legend(raw, !chart::look::has_legend(raw))
                }),
                2 => chart::restyle(&chart, |raw| chart::look::set_kind(raw, kind)),
                _ => chart::grid(&chart).and_then(|mut grid| {
                    grid.add_row();
                    chart::with_data(&chart, &grid)
                }),
            }?;
            chart::replace(uid, id, "Chart Data", new);
            return Some("gráfico".into());
        }
        if text && dice.below(2) == 0 {
            run("text.edit", json!({"id": id, "end": dice.below(2) == 0}));
            return match dice.below(16) {
                0 => run("text.selectAll", json!({}))
                    .and_then(|_| run("format.size", json!({"size": 12 + dice.below(40)}))),
                1 => run("text.selectWord", json!({})).and_then(|_| run("format.bold", json!({}))),
                2 => run("text.selectWord", json!({}))
                    .and_then(|_| run("format.highlight", json!({"color": "#f9f06b"}))),
                3 => run("format.bullets", json!({})),
                4 => run("format.numbering", json!({})),
                5 => run("format.indent", json!({})),
                6 => run("format.outdent", json!({})),
                7 => run(
                    "format.align",
                    json!({"align": dice.pick(&["left", "center", "right"])}),
                ),
                8 => run("format.lineSpacing", json!({"lines": 1.5})),
                9 => run("text.selectAll", json!({}))
                    .and_then(|_| run("format.color", json!({"color": color}))),
                10 => run("text.selectWord", json!({})).and_then(|_| run("edit.cut", json!({}))),
                11 => run("edit.paste", json!({"text": "Pegado\nen dos líneas"})),
                12 => run("text.selectAll", json!({})).and_then(|_| run("format.clear", json!({}))),
                13 => engine::with(uid, |s| s.key("Enter", Default::default()).ok())
                    .map(|_| "Intro".into()),
                14 => engine::with(uid, |s| s.key("Backspace", Default::default()).ok())
                    .map(|_| "Borrar".into()),
                _ => run("text.insert", json!({"text": "Petal ñ "})),
            };
        }
        return match dice.below(26) {
            0 => run("edit.delete", json!({})),
            1 | 2 => run("edit.duplicate", json!({})),
            3 | 4 => run("arrange.nudge", json!({"dx": 12, "dy": -7})),
            5 => run("arrange.bringToFront", json!({})),
            6 => run("arrange.sendToBack", json!({})),
            7 => run("arrange.rotateRight", json!({})),
            8 => run("arrange.flipHorizontal", json!({})),
            9 => run("arrange.align", json!({"edge": "center"})),
            10 | 11 => run("shape.fill", json!({"color": color})),
            12 => run("shape.line", json!({"color": color, "width": 2.25})),
            13 => run("shape.line", json!({"none": true})),
            14 => run("shape.altText", json!({"text": "Descripción ñ"})),
            15 => {
                let ids: Vec<u32> = all.iter().take(4).map(|o| o.0).collect();
                run("edit.select", json!({"ids": ids}));
                run("arrange.group", json!({}))
            }
            16 => run("arrange.ungroup", json!({})),
            17 | 18 => run(
                "animation.add",
                json!({"effect": dice.pick(&["fade", "flyIn", "spin", "wipe"])}),
            ),
            19 => run("comment.add", json!({"text": "Un comentario ñ"})),
            20 => run("edit.copy", json!({})).and_then(|_| {
                run("slide.go", json!({"index": dice.below(slides)}));
                run("edit.paste", json!({}))
            }),
            21 => run("picture.reset", json!({})),
            22 => run("format.anchor", json!({"anchor": "middle"})),
            23 => run("edit.cut", json!({})),
            _ => run("arrange.bringForward", json!({})),
        };
    }
    let insert = |command: &str, kind: PhType, params: Value| {
        let spot = placeholder::find(uid, kind);
        let new = engine::run(uid, command, params).ok()?;
        if let Some(spot) = spot {
            placeholder::fill(uid, spot, ShapeId(new["id"].as_u64()? as u32));
        }
        Some(command.to_owned())
    };
    run("text.exit", json!({}));
    let layouts: Vec<String> = doc(uid)
        .masters
        .iter()
        .flat_map(|m| m.layouts.iter().map(|l| l.name.clone()))
        .collect();
    match dice.below(24) {
        0 | 1 => run("slide.new", json!({})),
        2 if !layouts.is_empty() => run("slide.new", json!({"layout": dice.pick(&layouts)})),
        3 if !layouts.is_empty() => run("slide.layout", json!({"layout": dice.pick(&layouts)})),
        4 => run("slide.duplicate", json!({})),
        5 if slides > 1 => run("slide.delete", json!({})),
        6 if slides > 1 => run(
            "slide.move",
            json!({"from": dice.below(slides), "to": dice.below(slides)}),
        ),
        7 => run("slide.hide", json!({})),
        8 | 9 => run(
            "slide.notes",
            json!({"text": format!("Notas ñ {}", dice.below(99))}),
        ),
        10 => insert("insert.table", PhType::Table, json!({"rows": 3, "cols": 3})),
        11 => insert(
            "insert.picture",
            PhType::Picture,
            json!({"path": concat!(env!("CARGO_MANIFEST_DIR"), "/docs/chart.png")}),
        ),
        12 => run(
            "shape.insert",
            json!({"preset": dice.pick(&["rect", "cloud", "star5", "line"])}),
        ),
        13 => run(
            "insert.textBox",
            json!({"rect": [40, 40, 300, 50], "text": "Cuadro ñ"}),
        ),
        14 => chart::insert(uid, *dice.pick(&[Kind::Column, Kind::Line, Kind::Pie]))
            .map(|_| "insertar gráfico".into()),
        15 => run(
            "transition.set",
            json!({"kind": dice.pick(&["fade", "push", "none", "morph"])}),
        ),
        16 => run(
            "transition.timing",
            json!({"duration": 700 + dice.below(2000)}),
        ),
        17 => run("transition.applyAll", json!({})),
        18 => run("design.background", json!({"color": color})),
        19 => run(
            "design.theme",
            json!({"name": dice.pick(&["Harbor", "Ember", "Paper"])}),
        ),
        20 => run("text.replace", json!({"text": "the", "with": "teh"})),
        21 => run("comment.add", json!({"text": "Otro comentario ñ"})),
        22 => run("edit.selectAll", json!({}))
            .and_then(|_| run("arrange.nudge", json!({"dx": 5, "dy": 5}))),
        _ => {
            run("edit.copy", json!({"scope": "slides"})).and_then(|_| run("edit.paste", json!({})))
        }
    }
}

/// Todo lo escrito, diapositiva por diapositiva, con las notas y los comentarios.
pub fn words(doc: &Presentation) -> Vec<String> {
    let of = |slide: &Arc<deckcraft_engine::model::Slide>| {
        let mut all = vec![];
        walk(&slide.shapes, &mut |shape, _| {
            // Un número o una fecha se escriben al guardar con su valor de ese momento.
            let mut body = shape.text.clone();
            let runs = body.iter_mut().flat_map(|b| &mut b.paragraphs);
            for run in runs.flat_map(|p| &mut p.runs) {
                if let RunKind::Field { field } = &run.kind {
                    run.text = field.clone();
                }
            }
            // Una imagen puede tener un texto vacío, que no se guarda ni se ve.
            if let Some(text) = body.as_ref().map(|t| t.text()).filter(|t| !t.is_empty()) {
                all.push(text);
            }
            if let ShapeKind::Table(table) = &shape.kind {
                all.push(format!("{} x {}", table.rows.len(), table.cols.len()));
                let cells = table.rows.iter().flat_map(|row| &row.cells);
                all.extend(cells.map(|cell| cell.text.text()).filter(|t| !t.is_empty()));
            }
        });
        // Unas notas con solo líneas vacías se guardan sin ellas.
        let notes = slide.notes_text();
        all.push(if notes.trim().is_empty() {
            String::new()
        } else {
            notes
        });
        all.extend(slide.comments.iter().map(|c| c.text.clone()));
        // Una animación por párrafos es una por cada párrafo con texto en el archivo, y así se vuelve a leer.
        let parts = slide.animations.iter().map(|a| match a.text_build {
            TextBuild::ByParagraph if a.paragraph.is_none() => {
                let text = slide.shape(a.shape).and_then(|s| s.text.as_ref());
                text.map_or(0, |t| {
                    let full = t.paragraphs.iter().filter(|p| !p.text().is_empty());
                    full.count()
                })
            }
            _ => 1,
        });
        all.push(format!("{} animaciones", parts.sum::<usize>()));
        all.join("|")
    };
    doc.slides.iter().map(of).collect()
}

/// Cuántos puntos se ven distintos, sin contar los que solo se han corrido uno.
pub fn different(a: &Image, b: &Image) -> usize {
    if (a.width, a.height) != (b.width, b.height) {
        return usize::MAX;
    }
    let (w, h) = (a.width as i64, a.height as i64);
    let at = |p: &[u8], x: i64, y: i64| {
        let i = ((y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) * 4) as usize;
        [p[i], p[i + 1], p[i + 2]]
    };
    let near = |p: &[u8], q: &[u8], x: i64, y: i64| {
        let c = at(p, x, y);
        (-1..=1).any(|dy| {
            (-1..=1).any(|dx| {
                let d = at(q, x + dx, y + dy);
                c.iter().zip(d).all(|(a, b)| a.abs_diff(b) <= 40)
            })
        })
    };
    let points = (0..w * h).map(|i| (i % w, i / w));
    points
        .filter(|(x, y)| !near(&a.pixels, &b.pixels, *x, *y) || !near(&b.pixels, &a.pixels, *x, *y))
        .count()
}

/// Si algo de la diapositiva lleva a otra que se ha borrado: al guardar se quita ese enlace.
fn leads_nowhere(doc: &Presentation, slide: &Slide) -> bool {
    let all = format!("{slide:?}");
    let mut ids = all.split("SlideId(").skip(1);
    ids.any(|rest| {
        let id = rest.split(')').next().and_then(|id| id.parse::<u32>().ok());
        id.is_some_and(|id| doc.slides.iter().all(|s| s.id.0 != id))
    })
}

type Notes = BTreeMap<String, usize>;

fn session(path: &Path, seed: u64, rounds: usize, notes: &mut Notes) {
    // Lo copiado de otra presentación no se pega con esta orden: lo hace `bring.rs`.
    engine::session(|s| s.clipboard = Default::default());
    let trace = std::env::var("PETAL_TRACE").is_ok();
    let mut dice = Dice(seed | 1);
    let mut note = |what: &str, more: String| {
        *notes.entry(what.into()).or_default() += 1;
        if what.starts_with("MAL") {
            println!("{what}: {} {more}", path.display());
        }
    };
    let open = |path: &Path| {
        let loaded = files::read(path, None).ok()?;
        engine::session(|s| {
            let token = s.stage_loaded(loaded);
            s.execute(
                "file.adopt",
                &json!({"path": path.to_string_lossy(), "token": token}),
            )
            .ok()?;
            s.ui_requests.clear();
            s.active().map(|d| d.uid)
        })
    };
    let Some(mut uid) = open(path) else {
        return note("no se abre", String::new());
    };
    note("archivos", String::new());
    let copy =
        std::env::temp_dir().join(format!("petal-sesion-{}-{seed}.pptx", std::process::id()));
    for round in 0..rounds {
        let first = doc(uid);
        // Cada paso de deshacer, con la presentación que tiene que devolver.
        let mut steps: Vec<(Arc<Presentation>, String)> = vec![];
        // Con presentaciones grandes, el motor olvida los pasos más antiguos.
        let mut forgotten = false;
        for _ in 0..EDITS {
            let before = doc(uid);
            let depth = engine::read(uid, |d| d.history.undo.len()).unwrap();
            let done = edit(uid, &mut dice);
            let after = doc(uid);
            let (grown, added) = engine::read(uid, |d| {
                let last = d.history.undo.last();
                let added = last.is_some_and(|step| Arc::ptr_eq(&step.doc, &before));
                (d.history.undo.len(), added)
            })
            .unwrap();
            if trace {
                println!("{done:?} {depth}->{grown}");
                let i = engine::read(uid, |d| d.selection.slide).unwrap();
                std::fs::write(&copy, file::save_bytes(&after, "pptx").unwrap()).unwrap();
                let back = Arc::new(files::read(&copy, None).unwrap().doc);
                let points = different(
                    &drawing::thumbnail(&after, i, 240.0),
                    &drawing::thumbnail(&back, i, 240.0),
                );
                if points > 12 || words(&after)[i] != words(&back)[i] {
                    let chosen = engine::read(uid, |d| {
                        let kind = |id| {
                            let kind = format!("{:?}", d.shape(id).map(|s| &s.kind));
                            kind.chars().take(40).collect::<String>()
                        };
                        d.selection
                            .shapes
                            .iter()
                            .map(|id| kind(*id))
                            .collect::<Vec<_>>()
                    });
                    if let Ok(out) = std::env::var("PETAL_OUT") {
                        std::fs::copy(&copy, format!("{out}/{seed}.pptx")).unwrap();
                        let own = file::save_bytes(&after, "deckcraft").unwrap();
                        std::fs::write(format!("{out}/{seed}.deckcraft"), own).unwrap();
                        return;
                    }
                    println!(
                        "  <<< cambia al guardar: diapositiva {i}, {points} puntos {chosen:?}"
                    );
                }
            }
            let what = done.unwrap_or("rechazada".into());
            if !Arc::ptr_eq(&before, &after) && *before != *after {
                note("cambios", String::new());
                if grown == depth && !added {
                    note("MAL cambio sin paso de deshacer", what.clone());
                }
            }
            if grown > depth || added {
                steps.push((before, what));
            }
            if steps.len() > grown {
                steps.drain(..steps.len() - grown);
                forgotten = true;
            }
            for problem in after.validate() {
                note("MAL presentación no válida", format!("{problem:?}"));
            }
        }
        let last = doc(uid);
        let count = steps.len();
        for (before, what) in steps.iter().rev() {
            let one = engine::run(uid, "edit.undo", json!({}));
            if one.is_err() || *doc(uid) != **before {
                note("MAL deshacer", format!("ronda {round}: {what} {one:?}"));
                break;
            }
        }
        if !forgotten && *doc(uid) != *first {
            note("MAL deshacer todo", format!("ronda {round}"));
        }
        for _ in 0..count {
            let _ = engine::run(uid, "edit.redo", json!({}));
        }
        if *doc(uid) != *last {
            note("MAL rehacer", format!("ronda {round}"));
        }
        let done: Vec<&str> = steps.iter().map(|s| s.1.as_str()).collect();
        let bytes = match file::save_bytes(&last, "pptx") {
            Ok(bytes) => bytes,
            Err(error) => return note("MAL guardar", error.to_string()),
        };
        std::fs::write(&copy, bytes).unwrap();
        let Some(again) = open(&copy) else {
            return note("MAL reabrir", done.join("; "));
        };
        note("guardados", String::new());
        let back = doc(again);
        let (a, b) = (words(&last), words(&back));
        for (i, (a, b)) in a.iter().zip(&b).enumerate().filter(|(_, (a, b))| a != b) {
            note(
                "MAL texto",
                format!("ronda {round}, {i}:\n  {a:?}\n  {b:?}"),
            );
        }
        if a.len() != b.len() {
            note(
                "MAL número de diapositivas",
                format!("{} {}", a.len(), b.len()),
            );
        }
        // Solo se dibujan las tocadas: las demás ya las compara el recorrido.
        let old: Vec<_> = first.slides.iter().map(Arc::as_ptr).collect();
        let touched = last
            .slides
            .iter()
            .enumerate()
            .filter(|(_, s)| !old.contains(&Arc::as_ptr(s)) && !leads_nowhere(&last, s));
        for (i, _) in touched.take(8).filter(|(i, _)| *i < back.slides.len()) {
            let (a, b) = (
                drawing::thumbnail(&last, i, 240.0),
                drawing::thumbnail(&back, i, 240.0),
            );
            note("dibujos", String::new());
            let points = different(&a, &b);
            if points > 12 {
                if let Ok(out) = std::env::var("PETAL_OUT") {
                    for (name, p) in [("a", &a), ("b", &b)] {
                        let to = format!(
                            "{out}/{seed}-{round}-{i}.{name}.{}x{}.rgba",
                            p.width, p.height
                        );
                        std::fs::write(to, &p.pixels).unwrap();
                    }
                }
                note(
                    "MAL dibujo",
                    format!(
                        "semilla {seed}, ronda {round}, {i}: {points} puntos; {}",
                        done.join("; ")
                    ),
                );
            }
        }
        // La mitad de las veces se sigue con la que se ha abierto.
        let stay = dice.below(2) == 0;
        engine::session(|s| {
            let close = if stay { again } else { uid };
            if let Some(i) = s.documents().iter().position(|d| d.uid == close) {
                s.close_document(i);
            }
        });
        if !stay {
            uid = again;
        }
    }
    engine::session(|s| {
        while !s.documents().is_empty() {
            s.close_document(0);
        }
    });
    let _ = std::fs::remove_file(copy);
}

#[test]
#[ignore]
fn long_sessions() {
    let number = |name: &str, default: usize| {
        let set = std::env::var(name).ok().and_then(|v| v.parse().ok());
        set.unwrap_or(default)
    };
    let mut files = vec![];
    let mut folders = vec![PathBuf::from(std::env::var("PETAL_SESSIONS").unwrap())];
    while let Some(folder) = folders.pop() {
        if folder.is_file() {
            files.push(folder);
            continue;
        }
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() || files::is_presentation(&path) {
                folders.push(path);
            }
        }
    }
    files.sort();
    let files: Vec<_> = files
        .into_iter()
        .step_by(number("PETAL_EVERY", 1))
        .collect();
    let (seed, rounds) = (number("PETAL_SEED", 1), number("PETAL_ROUNDS", 3));
    let (next, totals) = (AtomicUsize::new(0), Mutex::new(Notes::new()));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut notes = Notes::new();
                    let name = path.file_name().unwrap().to_string_lossy();
                    let own = name.bytes().fold(seed as u64 * 1_000_003, |n, b| {
                        n.wrapping_mul(31).wrapping_add(b.into())
                    });
                    let run =
                        std::panic::AssertUnwindSafe(|| session(path, own, rounds, &mut notes));
                    if std::panic::catch_unwind(run).is_err() {
                        println!("MAL se ha parado: {name}");
                        *notes.entry("MAL se ha parado".into()).or_default() += 1;
                    }
                    let mut totals = totals.lock().unwrap();
                    for (what, n) in notes {
                        *totals.entry(what).or_default() += n;
                    }
                }
            });
        }
    });
    let totals = totals.into_inner().unwrap();
    totals.iter().for_each(|(what, n)| println!("{n:6} {what}"));
    assert!(!totals.keys().any(|what| what.starts_with("MAL")));
}
