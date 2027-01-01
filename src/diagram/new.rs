//! Diagramas nuevos. El diseño de cada uno es nuestro (`data/diagrams/`), y se guarda con el
//! archivo, como hace PowerPoint con los suyos: así cualquiera puede volver a dibujarlo.
use std::{fmt::Write, rc::Rc};

use craft_pptx::outline;
use deckcraft_engine::{
    geom::Xfrm,
    model::{Diagram, PhType, Presentation, Shape, ShapeId, ShapeKind},
    shapes_mut,
};

use super::{DIAGRAM, FRAME, Item, Layout, Parts, add_part, node, number, open};
use crate::{engine, placeholder, t, tab::Tab};

const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    List,
    Process,
    Cycle,
    Hierarchy,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::List, Kind::Process, Kind::Cycle, Kind::Hierarchy];

    pub fn id(self) -> &'static str {
        match self {
            Kind::List => "list",
            Kind::Process => "process",
            Kind::Cycle => "cycle",
            Kind::Hierarchy => "hierarchy",
        }
    }

    pub fn from_id(id: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::List => t!("List"),
            Kind::Process => t!("Process"),
            Kind::Cycle => t!("Cycle"),
            Kind::Hierarchy => t!("Hierarchy"),
        }
    }

    fn layout(self) -> &'static str {
        match self {
            Kind::List => include_str!("../../data/diagrams/list.xml"),
            Kind::Process => include_str!("../../data/diagrams/process.xml"),
            Kind::Cycle => include_str!("../../data/diagrams/cycle.xml"),
            Kind::Hierarchy => include_str!("../../data/diagrams/hierarchy.xml"),
        }
    }

    /// Unos elementos de muestra, con el nivel de cada uno.
    fn sample(self) -> Vec<Item> {
        let levels: &[usize] = match self {
            Kind::Hierarchy => &[0, 1, 1, 1],
            _ => &[0, 0, 0],
        };
        let item = |(i, level): (usize, &usize)| Item {
            level: *level,
            text: t!("Item {n}").replace("{n}", &(i + 1).to_string()),
            ..Default::default()
        };
        levels.iter().enumerate().map(item).collect()
    }
}

/// Inserta un diagrama y abre sus elementos, que son de muestra.
pub fn insert(tab: &Rc<Tab>, kind: Kind) {
    let uid = tab.uid.get();
    let spot = placeholder::find(uid, PhType::Diagram);
    let size = spot.as_ref().map(|(_, frame)| (frame.w, frame.h));
    let mut new = None;
    let change = engine::change(uid, "Insert Diagram", |doc, selection| {
        let Some(shape) = build(doc, kind, size) else {
            return;
        };
        let id = shape.id;
        if let Some(shapes) = shapes_mut(doc, selection) {
            shapes.push(shape);
            selection.shapes = vec![id];
            selection.text = None;
            new = Some(id);
        }
    });
    let Some(id) = new.filter(|_| change.is_some()) else {
        tab.refuse("el diagrama no se ha podido insertar");
        return;
    };
    if let Some(spot) = spot {
        placeholder::fill(uid, spot, id);
    }
    tab.changed();
    open(tab, true);
}

/// El diagrama, en medio de la diapositiva y debajo del título si no se dice su tamaño.
pub fn build(doc: &mut Presentation, kind: Kind, size: Option<(f64, f64)>) -> Option<Shape> {
    let page = doc.slide_size;
    let (w, h) = size.unwrap_or((page.width * 0.7, page.height * 0.6));
    let frame = Xfrm {
        x: (page.width - w) / 2.0,
        y: page.height * 0.27,
        w,
        h,
        ..Default::default()
    };
    // Sin los saltos ni los espacios con los que se lee mejor en el repositorio.
    let layout: String = kind.layout().lines().map(str::trim).collect();
    let (style, colors) = (style(), colors());
    let data = outline::set_outline(blank(kind).as_bytes(), layout.as_bytes(), &kind.sample())?;
    let media = add_part(doc, "Data", data.clone())?;
    let part = |id: &str| (id.into(), format!("{}/diagramData", super::OFFICE), media);
    let parts = Parts {
        data: media,
        layout: Layout::Text(layout.clone()),
        bare: Shape {
            id: ShapeId(doc.alloc_id()?),
            xfrm: Some(frame),
            kind: ShapeKind::Opaque {
                xml: FRAME.into(),
                preview: None,
                label: "SmartArt".into(),
                parts: vec![part("dm")],
            },
            ..Default::default()
        },
        loose: vec![
            ("Layout", layout.clone()),
            ("QuickStyle", style.clone()),
            ("Colors", colors.clone()),
        ],
    };
    let mut kind_of = parts.draw(doc, &data)?.kind;
    if let ShapeKind::Group { children, .. } = &mut kind_of {
        number(doc, children)?;
    }
    Some(Shape {
        id: parts.bare.id,
        name: format!("{} {}", kind.label(), parts.bare.id.0),
        xfrm: Some(frame),
        kind: kind_of,
        diagram: Some(Diagram {
            nodes: outline::outline(&data)?
                .iter()
                .map(|i| node(i, None))
                .collect(),
            imported: true,
            layout_id: layout_id(kind),
            layout_xml: Some(layout),
            style_xml: Some(style),
            colors_xml: Some(colors),
            data: vec![part("data")],
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn layout_id(kind: Kind) -> String {
    format!("urn:petal/diagram/layout/{}", kind.id())
}

const STYLE: &str = "urn:petal/diagram/style/simple";
const COLORS: &str = "urn:petal/diagram/colors/accent1";
const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

/// Los datos de un diagrama sin elementos.
fn blank(kind: Kind) -> String {
    let (id, layout) = (kind.id(), layout_id(kind));
    format!(
        r#"{HEAD}
<dgm:dataModel xmlns:dgm="{DIAGRAM}" xmlns:a="{DRAWING}"><dgm:ptLst><dgm:pt modelId="{{5E1D0C52-7B0A-4C55-9A3E-6D1F2B8C4A01}}" type="doc"><dgm:prSet loTypeId="{layout}" loCatId="{id}" qsTypeId="{STYLE}" qsCatId="simple" csTypeId="{COLORS}" csCatId="accent1"/><dgm:spPr/><dgm:t><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr/></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:cxnLst/><dgm:bg/><dgm:whole/></dgm:dataModel>"#
    )
}

/// El papel de cada etiqueta que puede llevar una forma. Los diseños de los demás programas también
/// las usan, así que van todas: el diagrama se puede pasar a otro diseño sin quedarse sin colores.
const ROLES: [(Role, &[&str]); 7] = [
    (
        Role::Solid,
        &[
            "node0",
            "node1",
            "node2",
            "node3",
            "node4",
            "lnNode1",
            "alignNode1",
            "asst0",
            "asst1",
            "asst2",
            "asst3",
            "asst4",
            "parChTrans2D2",
            "parChTrans2D3",
            "parChTrans2D4",
        ],
    ),
    (Role::Clear, &["vennNode1"]),
    (
        Role::Soft,
        &[
            "sibTrans2D1",
            "fgSibTrans2D1",
            "bgSibTrans2D1",
            "parChTrans2D1",
            "fgImgPlace1",
            "alignImgPlace1",
            "bgImgPlace1",
        ],
    ),
    (
        Role::Line,
        &[
            "sibTrans1D1",
            "callout",
            "parChTrans1D1",
            "parChTrans1D2",
            "parChTrans1D3",
            "parChTrans1D4",
        ],
    ),
    (
        Role::Outline,
        &[
            "fgAcc0",
            "fgAcc1",
            "fgAcc2",
            "fgAcc3",
            "fgAcc4",
            "conFgAcc1",
            "alignAcc1",
            "trAlignAcc1",
            "bgAcc1",
            "solidFgAcc1",
            "solidAlignAcc1",
            "solidBgAcc1",
        ],
    ),
    (
        Role::Pale,
        &[
            "fgAccFollowNode1",
            "alignAccFollowNode1",
            "bgAccFollowNode1",
            "bgShp",
            "dkBgShp",
            "trBgShp",
            "fgShp",
        ],
    ),
    (Role::Text, &["revTx"]),
];

#[derive(Clone, Copy)]
enum Role {
    /// Una casilla del color del tema.
    Solid,
    /// Casillas que se ven unas a través de otras.
    Clear,
    /// Lo que va entre las casillas.
    Soft,
    Line,
    /// Una casilla del color del fondo, con borde.
    Outline,
    /// Lo que va detrás de las casillas.
    Pale,
    /// Solo el texto.
    Text,
}

impl Role {
    /// El relleno, la línea y el texto, con los colores del tema.
    fn colors(self) -> [String; 3] {
        let plain = |name: &str| format!(r#"<a:schemeClr val="{name}"/>"#);
        let but = |name: &str, how: &str, much: u32| {
            format!(r#"<a:schemeClr val="{name}"><a:{how} val="{much}"/></a:schemeClr>"#)
        };
        match self {
            Role::Solid => [plain("accent1"), plain("lt1"), plain("lt1")],
            Role::Clear => [but("accent1", "alpha", 50_000), plain("lt1"), plain("tx1")],
            Role::Soft => [
                but("accent1", "tint", 55_000),
                but("accent1", "tint", 55_000),
                plain("tx1"),
            ],
            Role::Line => [plain("accent1"), plain("accent1"), plain("tx1")],
            Role::Outline => [plain("lt1"), plain("accent1"), plain("dk1")],
            Role::Pale => [
                but("accent1", "tint", 25_000),
                but("accent1", "tint", 25_000),
                plain("dk1"),
            ],
            Role::Text => [but("lt1", "alpha", 0), but("dk1", "alpha", 0), plain("tx1")],
        }
    }

    /// Qué grosor de línea y qué relleno del tema usa, y el color de su texto.
    fn style(self) -> (u8, u8, &'static str) {
        match self {
            Role::Solid => (2, 1, "lt1"),
            Role::Clear | Role::Outline => (2, 1, "tx1"),
            Role::Soft | Role::Text => (0, 1, "tx1"),
            Role::Pale => (0, 1, "dk1"),
            Role::Line => (3, 0, "tx1"),
        }
    }
}

fn labels() -> impl Iterator<Item = (Role, &'static str)> {
    ROLES
        .into_iter()
        .flat_map(|(role, names)| names.iter().map(move |name| (role, *name)))
}

/// De qué color del tema es cada parte.
fn colors() -> String {
    let mut out = format!(
        r#"{HEAD}
<dgm:colorsDef xmlns:dgm="{DIAGRAM}" xmlns:a="{DRAWING}" uniqueId="{COLORS}"><dgm:title val=""/><dgm:desc val=""/><dgm:catLst><dgm:cat type="accent1" pri="10000"/></dgm:catLst>"#
    );
    for (role, name) in labels() {
        let [fill, line, text] = role.colors();
        let _ = write!(
            out,
            r#"<dgm:styleLbl name="{name}"><dgm:fillClrLst meth="repeat">{fill}</dgm:fillClrLst><dgm:linClrLst meth="repeat">{line}</dgm:linClrLst><dgm:effectClrLst/><dgm:txLinClrLst/><dgm:txFillClrLst meth="repeat">{text}</dgm:txFillClrLst><dgm:txEffectClrLst/></dgm:styleLbl>"#
        );
    }
    out + "</dgm:colorsDef>"
}

/// Con qué líneas, rellenos y letra del tema se dibuja cada parte.
fn style() -> String {
    const SCENE: &str = r#"<dgm:scene3d><a:camera prst="orthographicFront"/><a:lightRig rig="threePt" dir="t"/></dgm:scene3d>"#;
    const NO_COLOR: &str = r#"<a:scrgbClr r="0" g="0" b="0"/>"#;
    let mut out = format!(
        r#"{HEAD}
<dgm:styleDef xmlns:dgm="{DIAGRAM}" xmlns:a="{DRAWING}" uniqueId="{STYLE}"><dgm:title val=""/><dgm:desc val=""/><dgm:catLst><dgm:cat type="simple" pri="10000"/></dgm:catLst>{SCENE}"#
    );
    for (role, name) in labels() {
        let (line, fill, text) = role.style();
        let _ = write!(
            out,
            r#"<dgm:styleLbl name="{name}">{SCENE}<dgm:sp3d/><dgm:txPr/><dgm:style><a:lnRef idx="{line}">{NO_COLOR}</a:lnRef><a:fillRef idx="{fill}">{NO_COLOR}</a:fillRef><a:effectRef idx="0">{NO_COLOR}</a:effectRef><a:fontRef idx="minor"><a:schemeClr val="{text}"/></a:fontRef></dgm:style></dgm:styleLbl>"#
        );
    }
    out + "</dgm:styleDef>"
}
