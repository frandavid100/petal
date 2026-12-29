use super::*;
use data::Role;
use std::{collections::BTreeMap, path::Path};

/// Lo que se ve de un gráfico sin contar sus datos.
fn look_of(raw: &str) -> String {
    fn walk(node: xml::Node, out: &mut String) {
        let name = node.tag_name().name();
        out.push_str(name);
        for a in node.attributes() {
            out.push_str(&format!(" {}={}", a.name(), a.value()));
        }
        if matches!(name, "tx" | "cat" | "val" | "xVal" | "yVal" | "bubbleSize")
            && node.parent().is_some_and(|p| p.tag_name().name() == "ser")
        {
            return;
        }
        out.push('(');
        for c in node.children() {
            if c.is_element() {
                walk(c, out);
            } else if let Some(text) = c.text() {
                out.push_str(text);
            }
        }
        out.push(')');
    }
    let mut out = String::new();
    walk(Document::parse(raw).unwrap().root_element(), &mut out);
    out
}

fn cells(grid: &Grid) -> Vec<(Role, String, Vec<String>)> {
    let column = |c: &data::Column| (c.role, c.name.clone(), c.cells.clone());
    grid.columns.iter().map(column).collect()
}

/// Las partes de la hoja de datos de un gráfico.
fn book(chart: &Chart) -> BTreeMap<String, String> {
    let Some(part) = chart.kept.parts.iter().find(|p| p.name.ends_with(".xlsx")) else {
        return BTreeMap::new();
    };
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(&part.bytes)) else {
        return BTreeMap::new();
    };
    (0..zip.len())
        .map(|i| {
            let mut file = zip.by_index(i).unwrap();
            let mut bytes = vec![];
            std::io::Read::read_to_end(&mut file, &mut bytes).unwrap();
            let name = file.name().unwrap().into_owned();
            (name, String::from_utf8_lossy(&bytes).into_owned())
        })
        .collect()
}

#[test]
fn a_new_chart_of_each_kind() {
    for kind in Kind::ALL {
        let chart = sample(kind).unwrap();
        let raw = chart.raw.clone().unwrap();
        assert_eq!(look::kind(&raw), Some(kind));
        assert!(raw.contains("Sheet1!$B$2:$B$5"), "{kind:?}: {raw}");
        assert!(book(&chart)["xl/worksheets/sheet1.xml"].contains("<v>4.3</v>"));
        // Guardar y volver a abrir no lo cambia.
        assert_eq!(through_file(chart.clone()).unwrap().raw, Some(raw));
        let grid = grid(&chart).unwrap();
        assert_eq!(grid.rows(), 4);
    }
}

#[test]
fn only_what_changes_is_written() {
    let chart = sample(Kind::Column).unwrap();
    let raw = chart.raw.clone().unwrap();
    let mut grid = grid(&chart).unwrap();
    assert_eq!(with_data(&chart, &grid).unwrap().raw, Some(raw.clone()));
    grid.columns[1].cells[0] = "9".into();
    let new = with_data(&chart, &grid).unwrap();
    assert_eq!(new.raw.as_ref().unwrap(), &raw.replace("4.3", "9"));
    let (old, new) = (book(&chart), book(&new));
    let sheet = "xl/worksheets/sheet1.xml";
    assert_eq!(new[sheet], old[sheet].replace("4.3", "9"));
}

#[test]
fn rows_and_series_come_and_go() {
    let chart = sample(Kind::Column).unwrap();
    let mut grid = grid(&chart).unwrap();
    grid.remove_row(1);
    grid.remove_series(1);
    grid.add_series();
    grid.columns.last_mut().unwrap().name = "Otra".into();
    grid.add_row();
    for column in &mut grid.columns {
        let last = column.cells.len() - 1;
        column.cells[last] = "7".into();
    }
    grid.add_row();
    grid.trim();
    let new = with_data(&chart, &grid).unwrap();
    assert_eq!(cells(&super::grid(&new).unwrap()), cells(&grid));
    let raw = new.raw.unwrap();
    // La serie nueva sigue con el énfasis del tema que le toca, y los datos quedan seguidos.
    assert!(
        raw.contains("\"accent4\"") && !raw.contains("\"accent1\""),
        "{raw}"
    );
    assert!(raw.contains("Sheet1!$D$2:$D$5"));
}

#[test]
fn the_kind_changes_and_comes_back() {
    let chart = sample(Kind::Column).unwrap();
    let chart = restyle(&chart, |raw| look::set_title(raw, "Ventas & más")).unwrap();
    let before = cells(&grid(&chart).unwrap());
    for kind in Kind::ALL {
        let other = restyle(&chart, |raw| look::set_kind(raw, kind)).unwrap();
        let raw = other.raw.as_deref().unwrap();
        assert_eq!(look::kind(raw), Some(kind));
        assert_eq!(look::title(raw).as_deref(), Some("Ventas & más"));
        if !matches!(kind, Kind::Pie | Kind::Doughnut) {
            assert!(raw.contains("\"accent2\""), "{kind:?} pierde el color");
        }
        let back = restyle(&other, |raw| look::set_kind(raw, Kind::Column)).unwrap();
        assert_eq!(cells(&grid(&back).unwrap()), before);
    }
}

#[test]
fn parts_come_and_go() {
    let raw = sample(Kind::Line).unwrap().raw.unwrap();
    for on in [true, false, true] {
        let new = look::set_legend(&raw, on).unwrap();
        assert_eq!(look::has_legend(&new), on);
        let new = look::set_labels(&raw, on).unwrap();
        assert_eq!(look::has_labels(&new), on);
        let new = look::set_grid(&raw, on).unwrap();
        assert_eq!(look::has_grid(&new), Some(on));
    }
    let titled = look::set_title(&raw, "Uno").unwrap();
    let titled = look::set_title(&titled, "Dos").unwrap();
    assert_eq!(look::title(&titled).as_deref(), Some("Dos"));
    assert_eq!(look::title(&look::set_title(&titled, "").unwrap()), None);
    assert_eq!(
        look::has_grid(&sample(Kind::Pie).unwrap().raw.unwrap()),
        None
    );
}

/// Un libro como los que hace Excel: tabla, fórmulas, una hoja más y un total debajo.
fn excel_like() -> Chart {
    let chart = sample(Kind::Column).unwrap();
    let files = book(&chart);
    let sheet = &files["xl/worksheets/sheet1.xml"];
    let sheet = sheet
        .replace("<v>2.4</v>", "<f>1.2*2</f><v>2.4</v>")
        .replace("</sheetData>", "</sheetData><tableParts count=\"1\"><tablePart r:id=\"rId1\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"/></tableParts>")
        .replace("<row r=\"1\">", "<row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t> </t></is></c>");
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let mut put = |name: &str, body: &str| {
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut out, body.as_bytes()).unwrap();
    };
    for (name, body) in &files {
        match name.as_str() {
            "xl/worksheets/sheet1.xml" => put(name, &sheet),
            "[Content_Types].xml" => put(name, &body.replace("</Types>", "<Override PartName=\"/xl/tables/table1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml\"/></Types>")),
            _ => put(name, body),
        }
    }
    put(
        "xl/worksheets/_rels/sheet1.xml.rels",
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/table\" Target=\"../tables/table1.xml\"/></Relationships>",
    );
    let names: Vec<String> = (1..=3).map(|i| format!("{} {i}", t!("Series"))).collect();
    put(
        "xl/tables/table1.xml",
        &format!(
            "<table xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" id=\"1\" name=\"T\" displayName=\"T\" ref=\"A1:D5\"><tableColumns count=\"4\"><tableColumn id=\"1\" name=\" \"/><tableColumn id=\"2\" name=\"{}\"/><tableColumn id=\"3\" name=\"{}\"/><tableColumn id=\"4\" name=\"{}\"/></tableColumns></table>",
            names[0], names[1], names[2]
        ),
    );
    let bytes = out.finish().unwrap().into_inner();
    let mut chart = chart;
    let part = chart
        .kept
        .parts
        .iter_mut()
        .find(|p| p.name.ends_with("xlsx"));
    part.unwrap().bytes = bytes;
    chart
}

#[test]
fn tables_and_formulas_follow() {
    let chart = excel_like();
    let mut grid = grid(&chart).unwrap();
    grid.columns[1].name = "Norte".into();
    grid.add_series();
    grid.columns[4].name = "Sur".into();
    grid.columns[4].cells[0] = "1,5".replace(',', &decimal().to_string());
    grid.add_row();
    grid.columns[0].cells[4] = "Fin".into();
    let new = with_data(&chart, &grid).unwrap();
    let files = book(&new);
    let table = &files["xl/tables/table1.xml"];
    assert!(
        table.contains("ref=\"A1:E6\"") && table.contains("count=\"5\""),
        "{table}"
    );
    assert!(table.contains("name=\"Norte\"") && table.contains("name=\"Sur\""));
    let sheet = &files["xl/worksheets/sheet1.xml"];
    assert!(sheet.contains("<f>1.2*2</f>"), "{sheet}");
    assert_eq!(cells(&super::grid(&new).unwrap()), cells(&grid));

    // Dos encabezados iguales no valen en una tabla de Excel: quedan las celdas.
    grid.columns[4].name = "Norte".into();
    let files = book(&with_data(&chart, &grid).unwrap());
    assert!(!files.contains_key("xl/tables/table1.xml"));
    assert!(!files["xl/worksheets/sheet1.xml"].contains("tablePart"));
    assert!(!files["[Content_Types].xml"].contains("table1"));
}

#[test]
fn what_is_below_the_data_is_not_overwritten() {
    let mut chart = sample(Kind::Column).unwrap();
    let mut grid = grid(&chart).unwrap();
    // Un gráfico de las tres primeras filas, con la cuarta en la hoja sin dibujar.
    grid.remove_row(3);
    let short = with_data(&chart, &grid).unwrap();
    chart.raw = short.raw.clone();
    let mut grid = super::grid(&chart).unwrap();
    assert_eq!(grid.rows(), 3);
    grid.add_row();
    grid.columns[1].cells[3] = "8".into();
    let new = with_data(&chart, &grid).unwrap();
    let files = book(&new);
    let sheet = &files["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains("<v>4.5</v>"),
        "la fila de debajo sigue: {sheet}"
    );
    assert!(new.raw.unwrap().contains("$G$2:$G$5"));
    assert_eq!(cells(&super::grid(&chart).unwrap()).len(), 4);
}

#[test]
fn a_step_that_can_be_undone() {
    let uid = engine::session(|s| {
        s.execute("file.new", &serde_json::json!({})).unwrap();
        s.active().unwrap().uid
    });
    let id = insert(uid, Kind::Pie).unwrap();
    let (found, chart) = selected(uid).unwrap();
    assert_eq!(found, id);
    let new = restyle(&chart, |raw| look::set_kind(raw, Kind::Bar)).unwrap();
    replace(uid, id, "Change Chart Type", new);
    let kind = || look::kind(selected(uid).unwrap().1.raw.as_deref().unwrap());
    assert_eq!(kind(), Some(Kind::Bar));
    engine::run(uid, "edit.undo", serde_json::json!({})).unwrap();
    assert_eq!(kind(), Some(Kind::Pie));
    engine::run(uid, "edit.redo", serde_json::json!({})).unwrap();
    assert_eq!(kind(), Some(Kind::Bar));
}

/// Con presentaciones de verdad: `PETAL_CHARTS=<carpeta> cargo test charts_from_real -- --ignored`.
/// Con `PETAL_OUT` deja los resultados para comprobarlos aparte.
#[test]
#[ignore]
fn charts_from_real_files() {
    let Ok(from) = std::env::var("PETAL_CHARTS") else {
        return;
    };
    let out = std::env::var("PETAL_OUT").ok();
    let mut files = vec![];
    let mut dirs = vec![Path::new(&from).to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "pptx") {
                files.push(path);
            }
        }
    }
    files.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let totals = std::sync::Mutex::new(BTreeMap::<String, usize>::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(file) = files.get(i) else { break };
                    let mut found = BTreeMap::new();
                    try_file(file, i, out.as_deref(), &mut found);
                    let mut totals = totals.lock().unwrap();
                    for (what, n) in found {
                        *totals.entry(what).or_default() += n;
                    }
                }
            });
        }
    });
    let totals = totals.into_inner().unwrap();
    totals.iter().for_each(|(what, n)| println!("{n:6} {what}"));
    assert!(!totals.keys().any(|k| k.starts_with("MAL")));
}

fn try_file(file: &Path, n: usize, out: Option<&str>, found: &mut BTreeMap<String, usize>) {
    let bytes = std::fs::read(file).unwrap();
    let Ok(deck) = deckcraft_pptx::import(&bytes) else {
        return;
    };
    let mut charts = vec![];
    for slide in &deck.slides {
        deckcraft_engine::model::walk(&slide.shapes, &mut |shape, _| {
            if let ShapeKind::Chart(chart) = &shape.kind {
                charts.push((**chart).clone());
            }
        });
    }
    for (c, chart) in charts.iter().enumerate() {
        let mut note = |what: &str| *found.entry(what.into()).or_default() += 1;
        let place = format!("{} #{c}", file.file_name().unwrap().to_string_lossy());
        note("gráficos");
        let Some(grid) = grid(chart) else {
            note("no editables");
            println!("no editable {:?}: {place}", chart.kind);
            continue;
        };
        let raw = chart.raw.as_deref().unwrap();
        let save = |what: &str, chart: &Chart| {
            let Some(out) = out else { return };
            let stem = format!("{out}/{n:04}-{c:03}-{what}");
            std::fs::write(format!("{stem}.xml"), chart.raw.as_deref().unwrap()).unwrap();
            for part in chart
                .kept
                .parts
                .iter()
                .filter(|p| p.name.ends_with(".xlsx"))
            {
                std::fs::write(format!("{stem}.xlsx"), &part.bytes).unwrap();
            }
        };
        save("original", chart);

        // Un número: todo lo demás igual, en el gráfico y en la hoja.
        let mut one = grid.clone();
        let place_of = one.columns.iter().enumerate().find_map(|(i, c)| {
            let row = c.cells.iter().position(|c| !c.is_empty())?;
            (c.role == Role::Value).then_some((i, row))
        });
        let Some((column, row)) = place_of else {
            note("sin números");
            continue;
        };
        one.columns[column].cells[row] = "4242".into();
        one.tidy(column, row);
        match with_data(chart, &one) {
            None => {
                note("MAL: un número");
                println!("un número: {place}");
            }
            Some(new) => {
                save("numero", &new);
                let text = new.raw.as_deref().unwrap();
                if super::grid(&new).map(|g| cells(&g)) != Some(cells(&one)) {
                    note("MAL: un número, no se relee");
                    println!("no se relee: {place}");
                }
                let strip = |raw: &str| {
                    // El enlace a la hoja cambia cuando la hoja es nueva.
                    let text = look_of(raw);
                    let end = text.find("externalData").unwrap_or(text.len());
                    text[..end].to_owned()
                };
                let (a, b) = (strip(raw), strip(text));
                if a.trim_end_matches(')') != b.trim_end_matches(')')
                    && !raw.contains("printSettings")
                {
                    note("MAL: un número cambia el aspecto");
                    println!("aspecto: {place}");
                }
                let (old, now) = (book(chart), book(&new));
                if !old.keys().any(|k| k.contains("worksheets/sheet")) {
                    note("hoja nueva");
                } else if old
                    .keys()
                    .any(|k| !now.contains_key(k) && !k.contains("calcChain"))
                {
                    note("MAL: faltan partes de la hoja");
                    println!("partes: {place}");
                } else {
                    let changed = old.iter().filter(|(k, v)| now.get(*k) != Some(*v));
                    let names: Vec<&str> = changed
                        .map(|(k, _)| k.rsplit('/').next().unwrap())
                        .collect();
                    let sheet = names.iter().filter(|n| n.starts_with("sheet")).count();
                    note(if sheet == 1 {
                        "hoja cambiada en su sitio"
                    } else {
                        "hoja: otra cosa"
                    });
                    if sheet != 1 {
                        println!("hoja {names:?}: {place}");
                    }
                    let count = |files: &BTreeMap<String, String>| -> usize {
                        files.values().map(|x| x.matches("<c r=").count()).sum()
                    };
                    if count(&now) > count(&old) + 1 {
                        note("datos llevados a otras celdas");
                    }
                }
            }
        }

        // Quitar la primera fila, añadir otra y otra serie.
        let mut more = grid.clone();
        if more.rows() > 1 {
            more.remove_row(0);
        }
        if more.more {
            more.add_series();
            more.columns.last_mut().unwrap().name = "Nueva serie".into();
        }
        more.add_row();
        for column in &mut more.columns {
            let last = column.cells.len() - 1;
            let date = more.dates.is_some() && column.role == Role::Label;
            column.cells[last] = if date { "2030-02-01" } else { "77" }.into();
        }
        for i in 0..more.columns.len() {
            more.tidy(i, more.rows() - 1);
        }
        match with_data(chart, &more) {
            None => {
                note("MAL: filas y series");
                println!("filas: {place}");
            }
            Some(new) => {
                save("filas", &new);
                let again = super::grid(&new).map(|g| cells(&g));
                // Una categoría de números pasa a texto si se escribe una palabra, y al revés no.
                if again.as_ref() != Some(&cells(&more)) {
                    note("MAL: filas y series, no se relee");
                    println!("filas no se relee: {place}");
                    if std::env::var("PETAL_CHARTS_SHOW").is_ok() {
                        println!("{:?}\n{:?}", again, cells(&more));
                    }
                }
            }
        }

        for kind in Kind::ALL {
            match restyle(chart, |raw| look::set_kind(raw, kind)) {
                Some(new) => {
                    save(&format!("{kind:?}"), &new);
                    let raw = new.raw.as_deref().unwrap();
                    if look::kind(raw) != Some(kind) {
                        note("MAL: tipo");
                    }
                    if super::grid(&new).is_none() {
                        note("MAL: tipo sin datos");
                    }
                }
                None => {
                    note("MAL: no cambia de tipo");
                    println!("tipo {kind:?}: {place}");
                }
            }
        }
        let steps: [(&str, fn(&str) -> Option<String>); 4] = [
            ("titulo", |r| look::set_title(r, "Título & prueba")),
            ("etiquetas", |r| look::set_labels(r, !look::has_labels(r))),
            ("leyenda", |r| look::set_legend(r, !look::has_legend(r))),
            ("lineas", |r| match look::has_grid(r) {
                Some(on) => look::set_grid(r, !on),
                None => Some(r.into()),
            }),
        ];
        for (what, step) in steps {
            match restyle(chart, step) {
                Some(new) => {
                    save(what, &new);
                    let new = new.raw.unwrap();
                    let good = match what {
                        "titulo" => look::title(&new).as_deref() == Some("Título & prueba"),
                        "etiquetas" => look::has_labels(&new) != look::has_labels(raw),
                        "leyenda" => look::has_legend(&new) != look::has_legend(raw),
                        _ => {
                            look::has_grid(raw).is_none()
                                || look::has_grid(&new) != look::has_grid(raw)
                        }
                    };
                    if !good {
                        note(&format!("MAL: {what} no cambia"));
                        println!("{what} no cambia: {place}");
                    }
                }
                None => note(&format!("MAL: {what}")),
            }
        }
    }
}
