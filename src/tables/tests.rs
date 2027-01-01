use super::*;
use crate::files;
use deckcraft_engine::model::Presentation;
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
