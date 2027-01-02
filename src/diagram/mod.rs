//! Diagramas (el SmartArt de PowerPoint): cambiar sus elementos.
//!
//! Las órdenes de diagramas del motor los dibujan con sus propios diseños y pierden el formato. Aquí
//! se cambian los datos del archivo, que es de donde PowerPoint saca el dibujo, y se dibuja otra vez
//! con el diseño que trae. Si solo cambia el texto, se conserva el dibujo que había.
mod editor;
mod new;
mod text;

use std::{collections::HashMap, rc::Rc, sync::Arc};

use adw::prelude::*;
use craft_pptx::outline;
pub use craft_pptx::outline::{BREAK, Item};
use deckcraft_engine::{
    DocState,
    media_refs::{shapes_media, visit_mut},
    model::{
        Diagram, DiagramNode, MediaId, Presentation, Shape, ShapeId, ShapeKind, defaults,
        find_shape, find_shape_mut, walk,
    },
};

pub use new::{Kind, insert};

use crate::{engine, layouts, t, tab::Tab};

const DIAGRAM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const FRAME: &str = concat!(
    r#"<p:graphicFrame xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    r#"<p:nvGraphicFramePr><p:cNvPr id="9" name="Diagram"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="1" cy="1"/></p:xfrm>"#,
    r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm="dm" r:lo="lo" r:qs="qs" r:cs="cs"/></a:graphicData></a:graphic></p:graphicFrame>"#
);

/// El diagrama elegido: el objeto entero, aunque lo elegido sea una forma de dentro.
pub fn selected(uid: u64) -> Option<ShapeId> {
    engine::read(uid, selected_in).flatten()
}

pub fn selected_in(d: &DocState) -> Option<ShapeId> {
    // En un diseño los objetos pueden llevar los mismos números que en la diapositiva que no se ve.
    if layouts::place(d.selection.target).is_some() {
        return None;
    }
    let [id] = d.selection.shapes[..] else {
        return None;
    };
    let shapes = &d.doc.slides.get(d.selection.slide)?.shapes;
    shapes.iter().find_map(|s| within(s, id))
}

/// El diagrama de `s` que es `id` o lo contiene.
fn within(s: &Shape, id: ShapeId) -> Option<ShapeId> {
    let children = match &s.kind {
        ShapeKind::Group { children, .. } => children.as_slice(),
        _ => &[],
    };
    if is_diagram(s) && (s.id == id || find_shape(children, id).is_some()) {
        return Some(s.id);
    }
    children.iter().find_map(|c| within(c, id))
}

/// Abre la ventana con los elementos del diagrama elegido.
pub fn edit(tab: &Rc<Tab>) {
    open(tab, false);
}

fn open(tab: &Rc<Tab>, fresh: bool) {
    let uid = tab.uid.get();
    let Some(id) = selected(uid) else {
        return;
    };
    let now = engine::read(uid, |d| (d.doc.clone(), d.selection.slide));
    let Some((mut doc, slide)) = now else { return };
    settle_one(&mut doc, slide, id);
    let Some(all) = items(&doc, slide, id) else {
        tab.toast(t!("This diagram can’t be edited here."));
        return;
    };
    // Al cerrarse, el foco vuelve a donde estaba: que no sea un menú que ya no está.
    tab.canvas.grab_focus();
    let weak = Rc::downgrade(tab);
    editor::open(
        &tab.root,
        all,
        fresh,
        move |items| outcome(&doc, slide, id, items),
        move |items: Vec<Item>| {
            let Some(tab) = weak.upgrade() else { return };
            let mut done = false;
            let change = engine::change(uid, "Diagram Items", |doc, _| {
                let mut now = Arc::new(std::mem::take(doc));
                settle_one(&mut now, slide, id);
                *doc = Arc::unwrap_or_clone(now);
                done = set_items(doc, slide, id, &items);
            });
            if change.is_none() || !done {
                tab.refuse("el diagrama no se ha podido cambiar");
            }
            tab.changed();
        },
    );
}

fn is_diagram(s: &Shape) -> bool {
    match &s.kind {
        ShapeKind::Group { .. } => s.diagram.as_ref().is_some_and(|d| !d.data.is_empty()),
        ShapeKind::Opaque { label, .. } => label == "SmartArt",
        _ => false,
    }
}

/// Lo que el archivo trae de un diagrama.
struct Parts {
    data: MediaId,
    layout: Layout,
    /// El objeto con sus cuatro partes y sin dibujo, como lo daría un archivo que no lo trae.
    bare: Shape,
    /// Las definiciones que el motor guarda como texto, para darlas como partes.
    loose: Vec<(&'static str, String)>,
}

enum Layout {
    Part(MediaId),
    Text(String),
}

fn parts(shapes: &[Shape], id: ShapeId) -> Option<Parts> {
    let s = find_shape(shapes, id)?;
    let bare = |kind| Shape {
        id: s.id,
        xfrm: s.xfrm,
        kind,
        ..Default::default()
    };
    match &s.kind {
        ShapeKind::Opaque { xml, parts, .. } => {
            let of = |name: &str| {
                let doc = roxmltree::Document::parse(xml).ok()?;
                let ids = doc
                    .descendants()
                    .find(|n| n.tag_name().name() == "relIds")?;
                let id = ids.attribute((OFFICE, name))?;
                parts.iter().find(|p| p.0 == id).map(|p| p.2)
            };
            Some(Parts {
                data: of("dm")?,
                layout: Layout::Part(of("lo")?),
                bare: bare(s.kind.clone()),
                loose: vec![],
            })
        }
        ShapeKind::Group { .. } => {
            let d = s.diagram.as_ref()?;
            let data = d.data.iter().find(|p| p.0 == "data")?.2;
            let layout = d.layout_xml.clone()?;
            let parts = d
                .data
                .iter()
                .map(|(id, kind, media)| (id.replacen("data", "dm", 1), kind.clone(), *media))
                .collect();
            let empty = |name: &str| format!("<dgm:{name} xmlns:dgm=\"{DIAGRAM}\"/>");
            Some(Parts {
                data,
                layout: Layout::Text(layout.clone()),
                bare: bare(ShapeKind::Opaque {
                    xml: FRAME.into(),
                    preview: None,
                    label: "SmartArt".into(),
                    parts,
                }),
                loose: vec![
                    ("Layout", layout),
                    (
                        "QuickStyle",
                        d.style_xml.clone().unwrap_or_else(|| empty("styleDef")),
                    ),
                    (
                        "Colors",
                        d.colors_xml.clone().unwrap_or_else(|| empty("colorsDef")),
                    ),
                ],
            })
        }
        _ => None,
    }
}

impl Parts {
    fn bytes(&self, doc: &Presentation) -> Option<(Vec<u8>, Vec<u8>)> {
        let part = |id: MediaId| doc.media(id).map(|m| m.data.to_vec());
        let layout = match &self.layout {
            Layout::Part(id) => part(*id)?,
            Layout::Text(xml) => xml.clone().into_bytes(),
        };
        Some((part(self.data)?, layout))
    }

    /// El dibujo que su diseño da a estos datos, con las imágenes ya en `doc`.
    fn draw(&self, doc: &mut Presentation, data: &[u8]) -> Option<Shape> {
        let mut one = defaults::new_presentation(None);
        let mut alone = self.bare.clone();
        one.media = shapes_media(std::slice::from_ref(&alone))
            .iter()
            .filter(|id| **id != self.data)
            .filter_map(|id| doc.media(*id).cloned())
            .collect();
        one.next_id = doc.next_id;
        let new = add_part(&mut one, "Data", data.to_vec())?;
        let ShapeKind::Opaque { parts, .. } = &mut alone.kind else {
            return None;
        };
        for part in parts.iter_mut().filter(|p| p.2 == self.data) {
            part.2 = new;
        }
        for (kind, xml) in &self.loose {
            let id = match *kind {
                "Layout" => "lo",
                "QuickStyle" => "qs",
                _ => "cs",
            };
            let media = add_part(&mut one, kind, xml.clone().into_bytes())?;
            parts.push((id.into(), format!("{OFFICE}/diagram{kind}"), media));
        }
        Arc::make_mut(one.slides.first_mut()?).shapes = vec![alone];
        let bytes = deckcraft_pptx::export(&one).ok()?;
        let read = deckcraft_pptx::import(&bytes).ok()?;
        let shapes = &read.slides.first()?.shapes;
        let mut drawing = *shapes.iter().find_map(|s| s.drawing.clone())?;
        let mut ids = HashMap::new();
        for id in shapes_media(std::slice::from_ref(&drawing)) {
            let m = read.media(id)?;
            ids.insert(
                id,
                doc.add_media(&m.name, &m.content_type, m.data.to_vec())?,
            );
        }
        visit_mut::shapes(std::slice::from_mut(&mut drawing), &mut |id| {
            *id = ids.get(id).copied().unwrap_or(*id);
        });
        Some(drawing)
    }
}

fn add_part(doc: &mut Presentation, kind: &str, bytes: Vec<u8>) -> Option<MediaId> {
    let ct = format!("application/vnd.openxmlformats-officedocument.drawingml.diagram{kind}+xml");
    doc.add_media(&format!("{}1.xml", kind.to_lowercase()), &ct, bytes)
}

/// Pone al día los datos de los diagramas en cuyas formas se ha escrito directamente: si no,
/// PowerPoint volvería al texto de antes al cambiar algo en ellos.
pub fn settle(doc: &Arc<Presentation>) -> Arc<Presentation> {
    let mut new = doc.clone();
    for (slide, now) in doc.slides.iter().enumerate() {
        let mut ids = vec![];
        walk(&now.shapes, &mut |s, _| {
            if s.diagram.is_some() && is_diagram(s) {
                ids.push(s.id);
            }
        });
        for id in ids {
            settle_one(&mut new, slide, id);
        }
    }
    new
}

fn settle_one(doc: &mut Arc<Presentation>, slide: usize, id: ShapeId) -> Option<()> {
    let shapes = &doc.slides.get(slide)?.shapes;
    let shape = find_shape(shapes, id)?;
    let ShapeKind::Group { children, .. } = &shape.kind else {
        return None;
    };
    let parts = parts(shapes, id)?;
    let (data, layout) = parts.bytes(doc)?;
    let old = outline::outline(&data)?;
    let items = text::typed(&text::Drawn {
        shapes: children,
        items: &old,
        boxes: &outline::boxes(&data, &layout)?,
    })?;
    let data = outline::set_outline(&data, &layout, &items)?;
    let doc = Arc::make_mut(doc);
    let media = add_part(doc, "Data", data)?;
    let shape = find_shape_mut(&mut Arc::make_mut(doc.slides.get_mut(slide)?).shapes, id)?;
    renew(shape.diagram.as_mut()?, parts.data, media, &old, &items);
    Some(())
}

/// Pone en `d` los datos nuevos. La imagen y el cargo de cada elemento siguen con él.
fn renew(d: &mut Diagram, was: MediaId, data: MediaId, old: &[Item], items: &[Item]) {
    for part in d.data.iter_mut().filter(|p| p.2 == was) {
        part.2 = data;
    }
    let had: HashMap<&str, &DiagramNode> = old
        .iter()
        .zip(&d.nodes)
        .map(|(i, n)| (i.id.as_str(), n))
        .collect();
    d.nodes = items
        .iter()
        .map(|i| node(i, had.get(i.id.as_str()).copied()))
        .collect();
}

/// Los elementos de un diagrama, de arriba abajo.
pub fn items(doc: &Presentation, slide: usize, id: ShapeId) -> Option<Vec<Item>> {
    let shapes = &doc.slides.get(slide)?.shapes;
    let (data, layout) = parts(shapes, id)?.bytes(doc)?;
    outline::boxes(&data, &layout)?;
    outline::outline(&data)
}

/// Qué pasará con estos elementos al dibujarlos.
#[derive(Default)]
pub struct Outcome {
    /// Cuáles no caben en el diseño: PowerPoint los guarda, pero no los dibuja.
    pub unseen: Vec<bool>,
    /// Lo que el autor movió a mano vuelve a su sitio.
    pub resets: bool,
}

pub fn outcome(doc: &Presentation, slide: usize, id: ShapeId, items: &[Item]) -> Outcome {
    let seen = || {
        let shapes = &doc.slides.get(slide)?.shapes;
        let parts = parts(shapes, id)?;
        let (data, layout) = parts.bytes(doc)?;
        let old = outline::outline(&data)?;
        let new = outline::set_outline(&data, &layout, items)?;
        let resets = !same(&old, items)
            && place(
                &parts,
                &mut doc.clone(),
                find_shape(shapes, id)?,
                &data,
                &new,
            )?
            .2;
        let boxes = outline::boxes(&new, &layout)?;
        let unseen = outline::outline(&new)?
            .iter()
            .map(|i| !boxes.iter().flatten().any(|b| *b == i.id))
            .collect();
        Some(Outcome { unseen, resets })
    };
    seen().unwrap_or_default()
}

/// ¿Son los mismos elementos, aunque cambie su texto?
fn same(old: &[Item], new: &[Item]) -> bool {
    old.len() == new.len()
        && old
            .iter()
            .zip(new)
            .all(|(a, b)| a.id == b.id && a.level == b.level)
}

/// Los datos de un diagrama que cambia de elementos y su dibujo. Lo que el autor movió a mano sigue
/// movido, salvo que entonces unas casillas acaben encima de otras o fuera: la respuesta es si ha
/// habido que devolverlo a su sitio.
fn place(
    parts: &Parts,
    doc: &mut Presentation,
    shape: &Shape,
    data: &[u8],
    new: &[u8],
) -> Option<(Vec<u8>, Shape, bool)> {
    let moved = parts.draw(doc, new)?;
    let Some(tidy) = outline::unmoved(new) else {
        return Some((new.to_vec(), moved, false));
    };
    let before = match &shape.kind {
        ShapeKind::Group { .. } => text::mess(shape),
        _ => text::mess(&parts.draw(doc, data)?),
    };
    let still = parts.draw(doc, &tidy)?;
    if text::mess(&moved) > before.max(text::mess(&still)) + 0.02 {
        return Some((tidy, still, true));
    }
    Some((new.to_vec(), moved, false))
}

/// Deja el diagrama `id` con estos elementos. `false` si no se puede: entonces no cambia nada.
pub fn set_items(doc: &mut Presentation, slide: usize, id: ShapeId, items: &[Item]) -> bool {
    change(doc, slide, id, items).is_some()
}

fn change(doc: &mut Presentation, slide: usize, id: ShapeId, items: &[Item]) -> Option<()> {
    let shapes = doc.slides.get(slide)?.shapes.clone();
    let shape = find_shape(&shapes, id)?;
    let parts = parts(&shapes, id)?;
    let (data, layout) = parts.bytes(doc)?;
    let old = outline::outline(&data)?;
    if old == items {
        return Some(());
    }
    let new_data = outline::set_outline(&data, &layout, items)?;
    let same = same(&old, items);
    let (new_data, mut drawing) = if same {
        let drawing = parts.draw(doc, &new_data)?;
        (new_data, drawing)
    } else {
        let (data, drawing, _) = place(&parts, doc, shape, &data, &new_data)?;
        (data, drawing)
    };
    let mut kept = None;
    if let ShapeKind::Group { children, .. } = &shape.kind {
        // Lo que nuestro diseño daba antes dice en qué se aparta del dibujo de PowerPoint.
        let was = text::Drawn {
            shapes: children,
            items: &old,
            boxes: &outline::boxes(&data, &layout)?,
        };
        let before = parts.draw(doc, &data)?;
        if same {
            kept = text::keep(&was, &before, &drawing, items);
        }
        if kept.is_none() {
            let boxes = outline::boxes(&new_data, &layout)?;
            let new = outline::outline(&new_data)?;
            text::fit(&was, &before, &mut drawing, &boxes, &new);
        }
    }

    let media = add_part(doc, "Data", new_data)?;
    let mut kind = drawing.kind.clone();
    if let ShapeKind::Group { children, .. } = &mut kind {
        match kept {
            Some(kept) => *children = kept,
            None => number(doc, children)?,
        }
    }
    let shape = find_shape_mut(&mut Arc::make_mut(doc.slides.get_mut(slide)?).shapes, id)?;
    match &mut shape.kind {
        ShapeKind::Opaque { parts: list, .. } => {
            for part in list.iter_mut().filter(|p| p.2 == parts.data) {
                part.2 = media;
            }
            shape.drawing = Some(Box::new(drawing));
        }
        ShapeKind::Group { children, child } => {
            if let ShapeKind::Group {
                children: new,
                child: size,
            } = kind
            {
                if kept_size(children, &new) {
                    *children = new;
                } else {
                    (*children, *child) = (new, size);
                }
            }
            renew(shape.diagram.as_mut()?, parts.data, media, &old, items);
        }
        _ => return None,
    }
    Some(())
}

/// ¿Son las mismas formas, con otro texto?
fn kept_size(old: &[Shape], new: &[Shape]) -> bool {
    old.len() == new.len() && old.iter().zip(new).all(|(a, b)| a.id == b.id)
}

fn node(item: &Item, had: Option<&DiagramNode>) -> DiagramNode {
    DiagramNode {
        text: item.text.replace(BREAK, "\n"),
        level: u8::try_from(item.level).unwrap_or(u8::MAX),
        ..had.cloned().unwrap_or_default()
    }
}

/// Da un número propio a cada forma nueva.
fn number(doc: &mut Presentation, shapes: &mut [Shape]) -> Option<()> {
    for shape in shapes {
        shape.id = ShapeId(doc.alloc_id()?);
        if let ShapeKind::Group { children, .. } = &mut shape.kind {
            number(doc, children)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests;
