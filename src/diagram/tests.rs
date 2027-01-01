use super::*;

const SPACES: &str = concat!(
    r#"xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" "#,
    r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#
);

/// Una diapositiva con una fila de casillas: `one` y `two`.
fn row(one: &str, two: &str) -> (Presentation, ShapeId) {
    let layout = format!(
        r#"<dgm:layoutDef {SPACES} uniqueId="urn:row"><dgm:layoutNode name="row"><dgm:alg type="lin"/><dgm:shape/><dgm:constrLst><dgm:constr type="w" for="ch" forName="box" refType="w"/></dgm:constrLst><dgm:forEach axis="ch" ptType="node"><dgm:layoutNode name="box"><dgm:alg type="tx"/><dgm:shape type="rect"/><dgm:presOf axis="desOrSelf" ptType="node"/><dgm:constrLst><dgm:constr type="h" refType="w" fact="0.5"/></dgm:constrLst><dgm:ruleLst><dgm:rule type="primFontSz" val="5"/></dgm:ruleLst></dgm:layoutNode></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"#
    );
    let data = format!(
        r#"<dgm:dataModel {SPACES}><dgm:ptLst><dgm:pt modelId="doc" type="doc"/></dgm:ptLst><dgm:cxnLst/></dgm:dataModel>"#
    );
    let mut doc = defaults::new_presentation(None);
    let id = doc.next_id;
    doc.next_id += 1;
    let mut parts = vec![];
    for (rel, kind, xml) in [
        ("dm", "Data", data),
        ("lo", "Layout", layout),
        ("qs", "QuickStyle", format!("<dgm:styleDef {SPACES}/>")),
        ("cs", "Colors", format!("<dgm:colorsDef {SPACES}/>")),
    ] {
        let media = add_part(&mut doc, kind, xml.into_bytes()).unwrap();
        parts.push((rel.into(), format!("{OFFICE}/diagram{kind}"), media));
    }
    let shape = Shape {
        id: ShapeId(id),
        xfrm: Some(deckcraft_engine::model::Xfrm {
            x: 10.0,
            y: 10.0,
            w: 600.0,
            h: 300.0,
            ..Default::default()
        }),
        kind: ShapeKind::Opaque {
            xml: FRAME.into(),
            preview: None,
            label: "SmartArt".into(),
            parts,
        },
        ..Default::default()
    };
    Arc::make_mut(&mut doc.slides[0]).shapes = vec![shape];
    let new = [one, two].map(|text| Item {
        text: text.into(),
        ..Default::default()
    });
    assert!(set_items(&mut doc, 0, ShapeId(id), &new));
    again(&doc)
}

/// Como queda al guardarla y volver a abrirla.
fn again(doc: &Presentation) -> (Presentation, ShapeId) {
    let doc = deckcraft_pptx::import(&deckcraft_pptx::export(doc).unwrap()).unwrap();
    let id = diagrams(&doc.slides[0].shapes)[0];
    (doc, id)
}

fn texts(doc: &Presentation, id: ShapeId) -> Vec<String> {
    let items = items(doc, 0, id).unwrap();
    items.into_iter().map(|i| i.text).collect()
}

/// Los diagramas, también los de dentro de un grupo.
fn diagrams(shapes: &[Shape]) -> Vec<ShapeId> {
    let inside = |s: &Shape| match &s.kind {
        _ if is_diagram(s) => vec![s.id],
        ShapeKind::Group { children, .. } => diagrams(children),
        _ => vec![],
    };
    shapes.iter().flat_map(inside).collect()
}

/// Escribe delante de la primera forma con texto del diagrama, como al escribir en el lienzo.
fn write(doc: &mut Presentation, slide: usize, id: ShapeId, new: &str) -> bool {
    let shapes = &mut Arc::make_mut(&mut doc.slides[slide]).shapes;
    let Some(ShapeKind::Group { children, .. }) = find_shape_mut(shapes, id).map(|s| &mut s.kind)
    else {
        return false;
    };
    let bodies = children.iter_mut().filter_map(|c| c.text.as_mut());
    let mut runs = bodies
        .flat_map(|t| &mut t.paragraphs)
        .flat_map(|p| &mut p.runs);
    let run = runs.find(|r| !r.text.trim().is_empty());
    run.map(|r| r.text.insert_str(0, new)).is_some()
}

/// El diagrama de la primera diapositiva, como el de un archivo que trae su dibujo: con sus formas
/// sueltas.
fn with_drawing(doc: &mut Presentation) {
    let layout = match &parts(&doc.slides[0].shapes, doc.slides[0].shapes[0].id) {
        Some(Parts {
            layout: Layout::Part(id),
            ..
        }) => String::from_utf8(doc.media(*id).unwrap().data.to_vec()).unwrap(),
        _ => unreachable!(),
    };
    let shape = &mut Arc::make_mut(&mut doc.slides[0]).shapes[0];
    let drawing = shape.drawing.take().unwrap();
    let ShapeKind::Opaque { parts, .. } = std::mem::replace(&mut shape.kind, drawing.kind) else {
        unreachable!()
    };
    let data = parts.into_iter().find(|p| p.1.ends_with("/diagramData"));
    let (_, kind, media) = data.unwrap();
    shape.diagram = Some(Diagram {
        layout_xml: Some(layout),
        data: vec![("data".into(), kind, media)],
        ..Default::default()
    });
}

#[test]
fn items_are_added_and_come_back() {
    let (mut doc, id) = row("Sembrar", "Regar");
    assert_eq!(texts(&doc, id), ["Sembrar", "Regar"]);
    let mut more = items(&doc, 0, id).unwrap();
    more.insert(
        1,
        Item {
            text: "Abonar".into(),
            ..Default::default()
        },
    );
    assert!(set_items(&mut doc, 0, id, &more));
    let (doc, id) = again(&doc);
    assert_eq!(texts(&doc, id), ["Sembrar", "Abonar", "Regar"]);
}

#[test]
fn what_is_written_on_a_shape_gets_to_the_items() {
    let (mut doc, id) = row("Sembrar", "Regar");
    with_drawing(&mut doc);
    let whole = Arc::new(doc.clone());
    assert!(Arc::ptr_eq(&settle(&whole), &whole), "sin escribir, igual");
    assert!(write(&mut doc, 0, id, "Volver a "));
    let doc = settle(&Arc::new(doc));
    assert_eq!(texts(&doc, id), ["Volver a Sembrar", "Regar"]);
}

/// Cambia el texto, añade y quita un elemento en todos los diagramas de unas presentaciones, guarda y
/// vuelve a abrir: `PETAL_DIAGRAMS=<lista de archivos> cargo test diagrams_from_real -- --ignored
/// --nocapture`. Con `PETAL_OUT=<carpeta>` deja un dibujo de cada cosa.
#[test]
#[ignore]
fn diagrams_from_real() {
    let Ok(list) = std::env::var("PETAL_DIAGRAMS") else {
        return;
    };
    let out = std::env::var("PETAL_OUT").ok();
    let list = std::fs::read_to_string(list).unwrap();
    let mut wrong = 0;
    for path in list.lines() {
        let name = path.rsplit('/').next().unwrap();
        let doc = deckcraft_pptx::import(&std::fs::read(path).unwrap()).unwrap();
        for (n, slide) in doc.slides.iter().enumerate() {
            for (k, id) in diagrams(&slide.shapes).into_iter().enumerate() {
                let mut fail = |what: &str| {
                    println!("MAL {name} {n} {k}: {what}");
                    wrong += 1;
                };
                let Some(had) = items(&doc, n, id) else {
                    fail("no se puede editar");
                    continue;
                };
                println!("BIEN {name} {n} {k}: {} elementos", had.len());
                if had.is_empty() {
                    continue;
                }
                let draw = |d: &Presentation, what: &str| {
                    let Some(out) = &out else { return };
                    let doc = Arc::new(d.clone());
                    let (png, ..) = deckcraft_engine::cmd::file::render_png(&doc, n, 0.5, true);
                    std::fs::write(format!("{out}/{name}-{n}-{}-{what}.png", id.0), png).unwrap();
                };
                draw(&doc, "0");
                if items(&settle(&Arc::new(doc.clone())), n, id).as_ref() != Some(&had) {
                    fail("cambia sin tocarlo");
                }
                let mut text = had.clone();
                text[had.len() / 2].text += " y más";
                let mut more = had.clone();
                let new = Item {
                    level: had.get(1).map_or(0, |i| i.level),
                    text: "Elemento nuevo".into(),
                    ..Default::default()
                };
                more.insert(1, new);
                let mut less = had.clone();
                less.pop();
                for (step, want) in [("1", text), ("2", more), ("3", less)] {
                    let mut new = doc.clone();
                    if want.is_empty() {
                        continue;
                    }
                    if !set_items(&mut new, n, id, &want) {
                        fail("no se puede cambiar");
                        continue;
                    }
                    if outcome(&doc, n, id, &want).resets {
                        println!("SITIO {name} {n} {k}: {step}");
                    }
                    draw(&new, step);
                    let bytes = deckcraft_pptx::export(&new).unwrap();
                    let back = deckcraft_pptx::import(&bytes).unwrap();
                    let same = diagrams(&back.slides[n].shapes)
                        .get(k)
                        .and_then(|id| items(&back, n, *id));
                    let plain = |v: &[Item]| -> Vec<_> {
                        v.iter().map(|i| (i.level, i.text.clone())).collect()
                    };
                    if same.map(|v| plain(&v)) != Some(plain(&want)) {
                        fail("no vuelve igual");
                    }
                }
            }
        }
    }
    assert_eq!(wrong, 0);
}

#[test]
fn new_diagrams_come_back_whole_and_can_be_edited() {
    for kind in Kind::ALL {
        let mut doc = defaults::new_presentation(None);
        let mut shape = new::build(&mut doc, kind, None).unwrap();
        // Como cuando ocupa el hueco del contenido.
        shape.ph = Some(deckcraft_engine::model::Placeholder {
            idx: 1,
            ..Default::default()
        });
        let (id, drawn) = (shape.id, shape.clone());
        Arc::make_mut(&mut doc.slides[0]).shapes = vec![shape];
        let old = items(&doc, 0, id).unwrap();
        let mut more = old.clone();
        more.push(Item {
            text: "Podar".into(),
            level: old.last().unwrap().level,
            ..Default::default()
        });
        assert!(set_items(&mut doc, 0, id, &more));
        if let Some(out) = std::env::var_os("PETAL_OUT") {
            let mut both = doc.clone();
            let mut first = (*both.slides[0]).clone();
            first.shapes = vec![drawn];
            both.slides.insert(0, Arc::new(first));
            let to = std::path::Path::new(&out).join(format!("{}.pptx", kind.id()));
            std::fs::write(&to, deckcraft_pptx::export(&both).unwrap()).unwrap();
            for n in 0..2 {
                let (png, ..) = deckcraft_engine::cmd::file::render_png(&both, n, 0.5, true);
                std::fs::write(to.with_extension(format!("{n}.png")), png).unwrap();
            }
        }
        let (doc, id) = again(&doc);
        assert_eq!(texts(&doc, id).len(), old.len() + 1, "{kind:?}");
        assert!(doc.slides[0].shapes[0].ph.is_some());
        assert!(text::mess(find_shape(&doc.slides[0].shapes, id).unwrap()) < 0.01);
        assert!(outcome(&doc, 0, id, &more).unseen.iter().all(|u| !u));
    }
}
