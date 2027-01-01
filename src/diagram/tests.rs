use super::*;

/// Cambia el texto, añade y quita un elemento en todos los diagramas de una carpeta, guarda y vuelve
/// a abrir: `PETAL_DIAGRAMS=<lista> cargo test diagrams_from_real -- --ignored --nocapture`.
#[test]
#[ignore]
fn diagrams_from_real() {
    let Ok(list) = std::env::var("PETAL_DIAGRAMS") else {
        return;
    };
    let list = std::fs::read_to_string(list).unwrap();
    for path in list.lines() {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(doc) = deckcraft_pptx::import(&bytes) else {
            println!("ZZ {path} no se abre");
            continue;
        };
        for (n, slide) in doc.slides.iter().enumerate() {
            let mut found = vec![];
            fn look(shapes: &[Shape], out: &mut Vec<ShapeId>) {
                for s in shapes {
                    if is_diagram(s) {
                        out.push(s.id);
                    } else if let ShapeKind::Group { children, .. } = &s.kind {
                        look(children, out);
                    }
                }
            }
            look(&slide.shapes, &mut found);
            for id in found {
                let name = path.rsplit('/').next().unwrap();
                let shape = find_shape(&slide.shapes, id).unwrap();
                let kind = if shape.diagram.is_some() {
                    "grupo"
                } else {
                    "opaco"
                };
                let Some(items) = items(&doc, n, id) else {
                    println!("AA {name} {n} {kind} sin elementos");
                    continue;
                };
                let layout = shape
                    .diagram
                    .as_ref()
                    .map(|d| d.layout_id.rsplit('/').next().unwrap_or("").to_owned())
                    .unwrap_or_default();
                if let ShapeKind::Group { children, .. } = &shape.kind {
                    let p = parts(&slide.shapes, id).unwrap();
                    let (data, lo) = p.bytes(&doc).unwrap();
                    let boxes = outline::boxes(&data, &lo).unwrap();
                    let pairs = text::pair(children, &boxes, &items);
                    let lost = pairs.iter().filter(|p| p.is_none()).count();
                    println!(
                        "PP {name} {n} {layout} casillas {} sin forma {lost}",
                        boxes.len()
                    );
                }
                println!("OK {name} {n} {kind} {}", items.len());
                if items.is_empty() {
                    continue;
                }
                let drawn = |d: &Presentation, what: &str| {
                    if let Ok(out) = std::env::var("PETAL_OUT") {
                        let (png, ..) = deckcraft_engine::cmd::file::render_png(
                            &std::sync::Arc::new(d.clone()),
                            n,
                            0.5,
                            true,
                        );
                        std::fs::write(format!("{out}/{name}-{n}-{}-{what}.png", id.0), png)
                            .unwrap();
                    }
                };
                drawn(&doc, "0");
                // Sin escribir nada, los datos no cambian; al escribir en una forma, la siguen.
                let whole = Arc::new(doc.clone());
                let now = super::items(&settle(&whole), n, id);
                if now.as_ref() != Some(&items) {
                    println!(
                        "SS {name} {n} {layout} cambia sin tocarlo {:?} {:?}",
                        items.iter().map(|i| &i.text).collect::<Vec<_>>(),
                        now.map(|v| v.into_iter().map(|i| i.text).collect::<Vec<_>>())
                    );
                }
                let mut typed = doc.clone();
                let mut done = false;
                if let Some(ShapeKind::Group { children, .. }) =
                    find_shape_mut(&mut Arc::make_mut(&mut typed.slides[n]).shapes, id)
                        .map(|s| &mut s.kind)
                {
                    for c in children.iter_mut() {
                        if let Some(run) = c.text.as_mut().and_then(|t| {
                            t.paragraphs
                                .iter_mut()
                                .flat_map(|p| p.runs.iter_mut())
                                .find(|r| !r.text.trim().is_empty())
                        }) {
                            run.text.insert_str(0, "Escrito ");
                            done = true;
                            break;
                        }
                    }
                }
                if done {
                    let after = super::items(&settle(&Arc::new(typed)), n, id).unwrap();
                    let differ = after.iter().zip(&items).filter(|(a, b)| a != b).count();
                    let good = differ == 1 && after.iter().any(|i| i.text.contains("Escrito "));
                    println!(
                        "TT {name} {n} {layout} {}",
                        if good { "sigue" } else { "no sigue" }
                    );
                }
                let mut text = items.clone();
                text[items.len() / 2].text += " y más";
                let mut more = items.clone();
                more.insert(
                    1,
                    Item {
                        level: items.get(1).map_or(0, |i| i.level),
                        text: "Elemento nuevo".into(),
                        ..Default::default()
                    },
                );
                let mut less = items.clone();
                less.pop();
                for (what, want) in [("texto", text), ("más", more), ("menos", less)] {
                    if want.is_empty() {
                        continue;
                    }
                    let mut new = doc.clone();
                    if !set_items(&mut new, n, id, &want) {
                        println!("EE {name} {n} {kind} {layout} {what} no se puede");
                        continue;
                    }
                    let now = find_shape(&new.slides[n].shapes, id).unwrap();
                    drawn(
                        &new,
                        match what {
                            "texto" => "1",
                            "más" => "2",
                            _ => "3",
                        },
                    );
                    let count = |s: &Shape| match (&s.kind, &s.drawing) {
                        (ShapeKind::Group { children, .. }, _) => children.len(),
                        (_, Some(d)) => match &d.kind {
                            ShapeKind::Group { children, .. } => children.len(),
                            _ => 0,
                        },
                        _ => 0,
                    };
                    let same = match (&now.kind, &shape.kind) {
                        (
                            ShapeKind::Group { children: a, .. },
                            ShapeKind::Group { children: b, .. },
                        ) => kept_size(a, b),
                        _ => false,
                    };
                    println!(
                        "CC {name} {n} {kind} {layout} {what} {} {} {}",
                        if same { "conservado" } else { "nuevo" },
                        count(shape),
                        count(now)
                    );
                    let back =
                        deckcraft_pptx::import(&deckcraft_pptx::export(&new).unwrap()).unwrap();
                    let mut all = vec![];
                    look(&back.slides[n].shapes, &mut all);
                    let k = {
                        let mut v = vec![];
                        look(&new.slides[n].shapes, &mut v);
                        v.iter().position(|i| *i == id).unwrap()
                    };
                    let read = all
                        .get(k)
                        .and_then(|id| super::items(&back, n, *id))
                        .map(|v| v.into_iter().map(|i| (i.level, i.text)).collect::<Vec<_>>());
                    if read != Some(want.iter().map(|i| (i.level, i.text.clone())).collect()) {
                        println!("EE {name} {n} {kind} {layout} {what} no vuelve igual");
                    }
                }
            }
        }
    }
}
