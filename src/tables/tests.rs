use super::*;
use crate::files;
use deckcraft_engine::model::{Presentation, Shape};
use serde_json::json;

const CUSTOM: &str = "{11111111-2222-3333-4444-555555555555}";

/// Una tabla de 3 × 3 recién insertada, sin nada elegido dentro.
fn open() -> u64 {
    let uid = files::new().unwrap();
    engine::run(uid, "insert.table", json!({"rows": 3, "cols": 3})).unwrap();
    uid
}

fn table(uid: u64) -> Table {
    engine::read(uid, |d| chosen(d).unwrap().1.clone()).unwrap()
}

fn saved(doc: &Presentation) -> &Table {
    let shapes = &doc.slides[0].shapes;
    let found = shapes.iter().find_map(|s| match &s.kind {
        ShapeKind::Table(table) => Some(table),
        _ => None,
    });
    found.unwrap()
}

fn select(uid: u64, from: Cell, to: Cell) {
    let cells = json!({"from": [from.0, from.1], "to": [to.0, to.1]});
    engine::run(uid, "table.selectCells", cells).unwrap();
}

fn borders_of(table: &Table, r: usize, c: usize) -> [Option<Line>; 4] {
    table.cell(r, c).unwrap().borders.clone()
}

#[test]
fn a_border_changes_only_what_was_asked() {
    let uid = open();
    // El estilo pone líneas blancas: al cambiar el grosor siguen siendo blancas.
    engine::run(uid, "table.borders", json!({"which": "all", "width": 4.5})).unwrap();
    let wide = borders_of(&table(uid), 1, 1)[TOP].clone().unwrap();
    assert_eq!(wide.width, Some(4.5));
    assert_eq!(
        wide.fill,
        Some(Fill::solid(ColorRef::scheme(SchemeSlot::Lt1)))
    );
    // Y al cambiar el color sigue el grosor, también en otro programa.
    let outside = json!({"which": "outside", "color": "accent2"});
    engine::run(uid, "table.borders", outside).unwrap();
    let doc = files::reread(uid);
    let after = saved(&doc);
    let edge = borders_of(after, 0, 0)[LEFT].clone().unwrap();
    assert_eq!(edge.width, Some(4.5));
    assert_eq!(
        edge.fill,
        Some(Fill::solid(ColorRef::scheme(SchemeSlot::Accent2)))
    );
    assert_eq!(borders_of(after, 1, 1)[TOP], Some(wide));
    assert_eq!(after.style, "medium2-accent1");
    engine::close(uid);
}

#[test]
fn borders_go_on_both_cells_and_around_merged_ones() {
    let uid = open();
    select(uid, (0, 0), (1, 1));
    engine::run(uid, "table.merge", json!({})).unwrap();
    select(uid, (0, 0), (1, 1));
    let red = json!({"which": "outside", "color": "#FF0000"});
    engine::run(uid, "table.borders", red).unwrap();
    let t = table(uid);
    let red = Some(Fill::solid(ColorRef::rgb(Rgba::rgb(255, 0, 0))));
    let has = |r, c, side: usize| {
        borders_of(&t, r, c)[side]
            .as_ref()
            .and_then(|l| l.fill.clone())
            == red
    };
    for (r, c, side) in [
        (0, 0, LEFT),
        (0, 0, RIGHT),
        (0, 0, TOP),
        (0, 0, BOTTOM),
        (1, 1, RIGHT),
        (1, 1, BOTTOM),
        (0, 2, LEFT),
        (1, 2, LEFT),
        (2, 0, TOP),
        (2, 1, TOP),
    ] {
        assert!(has(r, c, side), "{r} {c} {side}");
    }
    // Ni por dentro de la combinada ni en lo que no la toca.
    for (r, c, side) in [(0, 1, LEFT), (1, 0, TOP), (0, 2, RIGHT), (2, 2, TOP)] {
        assert!(!has(r, c, side), "{r} {c} {side}");
    }
    engine::close(uid);
}

#[test]
fn no_border_hides_the_one_of_the_style() {
    let uid = open();
    let none = json!({"which": "inside", "none": true});
    engine::run(uid, "table.borders", none).unwrap();
    let look = |which: &str| engine::read(uid, |d| current(d, which)).unwrap();
    assert_eq!(look("inside"), (Some(posy_ui::Color::None), None));
    assert_eq!(look("outside"), (Some(posy_ui::Color::Theme(0)), Some(1.0)));
    let doc = files::reread(uid);
    assert_eq!(borders_of(saved(&doc), 1, 1)[TOP], Some(Line::none()));
    engine::close(uid);
}

#[test]
fn the_style_of_the_file_stays_when_a_border_changes() {
    let uid = open();
    let raw = format!(
        r#"<a:tblStyle xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" styleId="{CUSTOM}" styleName="Colmena"><a:wholeTbl><a:tcStyle><a:tcBdr><a:insideH><a:ln w="19050"><a:solidFill><a:schemeClr val="accent4"/></a:solidFill></a:ln></a:insideH></a:tcBdr></a:tcStyle></a:wholeTbl></a:tblStyle>"#
    );
    let mut whole = TablePartStyle::default();
    whole.borders[4] = Some(TableBorder::Line {
        line: Line::solid(ColorRef::scheme(SchemeSlot::Accent4), 1.5),
    });
    engine::edit(uid, "", |doc, _| {
        doc.table_styles.push(TableStyleDef {
            id: CUSTOM.into(),
            name: "Colmena".into(),
            raw,
            parts: vec![(TablePart::WholeTbl, whole)],
            ..Default::default()
        });
    });
    engine::run(uid, "table.style", json!({"style": CUSTOM})).unwrap();
    select(uid, (1, 0), (1, 2));
    let bottom = json!({"which": "bottom", "color": "accent1"});
    engine::run(uid, "table.borders", bottom).unwrap();

    let doc = files::reread(uid);
    let after = saved(&doc);
    assert_eq!(after.style, CUSTOM);
    let kept = doc.table_styles.iter().find(|s| s.id == CUSTOM).unwrap();
    assert_eq!(kept.name, "Colmena");
    assert!(kept.part(TablePart::WholeTbl).unwrap().borders[4].is_some());
    // El grosor era el del estilo.
    let line = borders_of(after, 1, 1)[BOTTOM].clone().unwrap();
    assert_eq!(line.width, Some(1.5));
    assert_eq!(borders_of(after, 1, 1)[TOP], None);

    // Otro estilo no quita el del archivo de los que se ofrecen.
    engine::run(uid, "table.style", json!({"style": COLOURED[0][2]})).unwrap();
    let others = engine::read(uid, file_styles).unwrap();
    assert!(others.contains(&(CUSTOM.into(), "Colmena".into())));
    engine::close(uid);
}

#[test]
fn every_offered_style_is_known_and_survives_saving() {
    let uid = open();
    for (id, name) in styles() {
        assert!(
            engine::read(uid, |d| sample(d, id)).flatten().is_some(),
            "{name}"
        );
        engine::run(uid, "table.style", json!({"style": id})).unwrap();
        let doc = files::reread(uid);
        assert_eq!(file_style_id(&saved(&doc).style), id, "{name}");
        // Lo que se ve es lo mismo antes y después.
        assert_eq!(saved(&doc).style, table(uid).style, "{name}");
    }
    engine::close(uid);
}

#[test]
fn clearing_leaves_the_text_and_the_style() {
    let uid = open();
    assert!(!engine::read(uid, has_own).unwrap());
    engine::run(uid, "table.cellFill", json!({"color": "accent3"})).unwrap();
    engine::run(uid, "table.borders", json!({"color": "accent3"})).unwrap();
    assert!(engine::read(uid, has_own).unwrap());
    let before = table(uid);
    engine::run(uid, "table.style", json!({"clear": true})).unwrap();
    let after = table(uid);
    assert!(!engine::read(uid, has_own).unwrap());
    assert_eq!(after.style, before.style);
    engine::run(uid, "edit.undo", json!({})).unwrap();
    assert_eq!(table(uid), before);
    engine::close(uid);
}

/// Con archivos reales: cada función cambia solo lo suyo, y lo guardado vuelve a abrirse igual.
/// `PETAL_LOOKS=<carpeta> cargo test looks_from_real -- --ignored`
#[test]
#[ignore = "necesita archivos reales"]
fn looks_from_real_files() {
    let folder = std::env::var("PETAL_LOOKS").unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| files::is_presentation(p))
        .collect();
    paths.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let totals = std::sync::Mutex::new(([0; 3], vec![]));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(path) = paths.get(at) else { break };
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    let (done, wrong) = looks_of(path);
                    let mut totals = totals.lock().unwrap();
                    (0..3).for_each(|i| totals.0[i] += done[i]);
                    totals
                        .1
                        .extend(wrong.iter().map(|w| format!("{name}: {w}")));
                }
            });
        }
    });
    let (done, wrong) = totals.into_inner().unwrap();
    println!(
        "{} archivos; párrafos, tablas y sombras: {done:?}",
        paths.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn looks_of(path: &std::path::Path) -> ([usize; 3], Vec<String>) {
    let (mut done, mut wrong) = ([0; 3], vec![]);
    let Ok(loaded) = files::read(path, None) else {
        return (done, wrong);
    };
    let uid = engine::session(|s| {
        let token = s.stage_loaded(loaded);
        let params = json!({"path": path.to_string_lossy(), "token": token});
        s.execute("file.adopt", &params).unwrap();
        s.active().unwrap().uid
    });
    let plain = files::reread(uid);
    // Todas las tablas; de los párrafos y las sombras, una diapositiva de cada diez.
    for (slide, page) in plain.slides.iter().enumerate() {
        for (i, command, params) in [
            (0, "format.paragraph", json!({"spaceBefore": 7})),
            (
                1,
                "table.borders",
                json!({"which": "bottom", "color": "accent2"}),
            ),
            (2, "shape.effects", json!({"shadow": "corner"})),
        ] {
            let target = page.shapes.iter().enumerate().find(|(_, s)| match i {
                0 => s.text.as_ref().is_some_and(|t| !t.is_empty()),
                1 => matches!(s.kind, ShapeKind::Table(_)),
                _ => matches!(s.kind, ShapeKind::Shape | ShapeKind::Picture { .. }),
            });
            let Some((place, _)) = target else {
                continue;
            };
            if i != 1 && slide % 10 != 0 {
                continue;
            }
            engine::run(uid, "slide.go", json!({"index": slide})).unwrap();
            let id = engine::read(uid, |d| d.doc.slides[slide].shapes[place].id.0).unwrap();
            engine::run(uid, "edit.select", json!({"ids": [id]})).unwrap();
            if let Err(error) = engine::run(uid, command, params) {
                wrong.push(format!("{slide} {command}: {error}"));
                continue;
            }
            done[i] += 1;
            let after = files::reread(uid);
            let memory = engine::read(uid, |d| d.doc.slides[slide].shapes[place].clone()).unwrap();
            for (s, page) in plain.slides.iter().enumerate() {
                for (k, before) in page.shapes.iter().enumerate() {
                    let mut now = after.slides[s].shapes[k].clone();
                    if (s, k) != (slide, place) {
                        // El motor vuelve a unir los conectores de la diapositiva con cualquier
                        // cambio, y mueve los que el archivo traía en otro sitio.
                        if matches!(now.kind, ShapeKind::Connector { .. }) {
                            continue;
                        }
                        if now != *before && named(&after, &now) != named(&plain, before) {
                            wrong.push(format!(
                                "{slide} {command}: cambia {s}/{k}: {}",
                                difference(before, &now)
                            ));
                        }
                        continue;
                    }
                    // Lo pedido está, y sin ello queda lo de antes.
                    let asked = match (&mut now.kind, &before.kind, i) {
                        (ShapeKind::Table(t), ShapeKind::Table(old), 1) => {
                            let ShapeKind::Table(wanted) = &memory.kind else {
                                unreachable!()
                            };
                            let same = t.style == old.style
                                && t.rows.iter().zip(&wanted.rows).all(|(a, b)| {
                                    a.cells
                                        .iter()
                                        .zip(&b.cells)
                                        .all(|(a, b)| a.borders.map_ref() == b.borders.map_ref())
                                });
                            for (row, old) in t.rows.iter_mut().zip(&old.rows) {
                                for (cell, old) in row.cells.iter_mut().zip(&old.cells) {
                                    cell.borders = old.borders.clone();
                                }
                            }
                            same
                        }
                        (_, _, 0) => {
                            // Un cuadro que se ajusta al texto crece o mengua con cualquier formato.
                            now.xfrm = before.xfrm;
                            let fit = before.text.as_ref().map(|t| t.body.autofit.clone());
                            if let (Some(text), Some(fit)) = (&mut now.text, fit) {
                                text.body.autofit = fit;
                            }
                            // La imagen de una ecuación vale mientras no se edite.
                            now.drawing = before.drawing.clone();
                            let mut all = true;
                            let old = before.text.as_ref().unwrap();
                            let text = now.text.as_mut().unwrap();
                            for (p, old) in text.paragraphs.iter_mut().zip(&old.paragraphs) {
                                let space = deckcraft_engine::model::text::Spacing::Pts(7.0);
                                all &= p.props.space_before == Some(space);
                                p.props.space_before = old.props.space_before;
                            }
                            all
                        }
                        _ => {
                            let asked = now.effects.as_ref().is_some_and(|e| {
                                e.outer_shadow.as_ref().is_some_and(|s| s.dir == 45.0)
                            });
                            now.effects = before.effects.clone();
                            asked
                        }
                    };
                    if !asked {
                        wrong.push(format!("{slide} {command}: no queda puesto"));
                    }
                    if now != *before {
                        wrong.push(format!(
                            "{slide} {command}: cambia algo más del objeto: {}",
                            difference(before, &now)
                        ));
                    }
                }
            }
            if after.table_styles != plain.table_styles {
                wrong.push(format!(
                    "{slide} {command}: cambian los estilos del archivo"
                ));
            }
            engine::run(uid, "edit.undo", json!({})).unwrap();
        }
    }
    engine::close(uid);
    (done, wrong)
}

/// Un objeto con el contenido de sus imágenes en vez de su número, que cambia en todo el archivo
/// cuando una deja de hacer falta (la que otros programas enseñan en lugar de una ecuación).
fn named(doc: &Presentation, shape: &Shape) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let text = format!("{shape:?}");
    let mut parts = text.split("MediaId(");
    let mut named = parts.next().unwrap().to_owned();
    for part in parts {
        let (id, rest) = part.split_once(')').unwrap();
        let mut hash = DefaultHasher::new();
        match doc.media.iter().find(|m| m.id.0.to_string() == id) {
            Some(m) => (&m.content_type, &m.data, &m.link).hash(&mut hash),
            None => id.hash(&mut hash),
        }
        named += &format!("imagen {:x}{rest}", hash.finish());
    }
    named
}

/// El primer sitio en que dos objetos no son iguales.
fn difference(a: &Shape, b: &Shape) -> String {
    let [a, b] = [a, b].map(|s| serde_json::to_string(s).unwrap());
    let same = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
    let near = |s: &str| {
        let part = &s.as_bytes()[same.saturating_sub(60)..s.len().min(same + 80)];
        String::from_utf8_lossy(part).into_owned()
    };
    format!("{} -> {}", near(&a), near(&b))
}

/// El color y el grosor de cada lado: lo que se ve.
trait Seen {
    fn map_ref(&self) -> Vec<Option<(Option<Fill>, Option<f64>)>>;
}
impl Seen for [Option<Line>; 4] {
    fn map_ref(&self) -> Vec<Option<(Option<Fill>, Option<f64>)>> {
        self.iter()
            .map(|l| l.as_ref().map(|l| (l.fill.clone(), l.width)))
            .collect()
    }
}
