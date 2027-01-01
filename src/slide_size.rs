//! Cambiar el tamaño de las diapositivas de toda la presentación.
//!
//! Como en PowerPoint, el contenido cabe siempre: encoge en proporción y queda centrado, también
//! la letra. Los patrones y los diseños se estiran para llenar el tamaño nuevo, pero sus imágenes
//! no se deforman. La orden `design.slideSize` del motor deja sin escalar la letra heredada, los
//! márgenes y los grupos, y deforma los logotipos; por eso no se usa.
use std::{collections::HashMap, sync::Arc};

use deckcraft_engine::{
    geom::{Size, Xfrm},
    model::{
        Background, Fill, Geom, PhType, Presentation, Shape, ShapeId, ShapeKind,
        resolve::{self, Ctx},
        style::PictureMode,
        text::{LevelStyle, ListStyle, ParaProps, RunProps, Spacing, TextBody},
    },
};

use crate::{chart, engine, t};

/// Los tamaños que se ofrecen, con las medidas de PowerPoint.
const SIZES: [(&str, f64, f64); 3] = [
    ("4:3", 720.0, 540.0),
    ("16:9", 960.0, 540.0),
    ("9:16", 540.0, 960.0),
];

/// Lo que cada tamaño se llama en el menú.
pub fn names() -> [(&'static str, &'static str); 3] {
    [
        ("16:9", t!("Widescreen (16:9)")),
        ("4:3", t!("Standard (4:3)")),
        ("9:16", t!("Vertical (9:16)")),
    ]
}

/// El tamaño de la presentación, si tiene las proporciones de uno de los que se ofrecen.
pub fn current(doc: &Presentation) -> Option<&'static str> {
    let ratio = doc.slide_size.width / doc.slide_size.height.max(1.0);
    SIZES
        .iter()
        .find(|(_, w, h)| (ratio / (w / h) - 1.0).abs() < 0.01)
        .map(|(id, ..)| *id)
}

const STEP: &str = "Slide Size";

/// Pone ese tamaño, como un paso que se puede deshacer. Al probar varios seguidos se parte siempre
/// de como estaba antes del primero: si no, el contenido encogería con cada uno.
pub fn set(uid: u64, id: &str) -> Result<(), String> {
    let Some((_, w, h)) = SIZES.iter().find(|(name, ..)| *name == id) else {
        return Ok(());
    };
    let found = engine::read(uid, |d| {
        let steps = d.history.undo.iter().rev();
        let first = steps.take_while(|step| step.label == STEP).last();
        let start = first.map_or(&d.doc, |step| &step.doc).clone();
        (current(&d.doc) == Some(id), start)
    });
    let Some((false, start)) = found else {
        return Ok(());
    };
    engine::step(uid, STEP, |doc| {
        *doc = (*start).clone();
        if current(doc) != Some(id) {
            resize(doc, Size::new(*w, *h));
        }
    })
}

/// De un tamaño a otro.
#[derive(Clone, Copy)]
struct Change {
    old: Size,
    new: Size,
    /// Cuánto se estira cada lado.
    x: f64,
    y: f64,
    /// Cuánto encoge o crece lo que guarda sus proporciones.
    k: f64,
}

impl Change {
    fn swaps(x: &Xfrm) -> bool {
        (45.0..135.0).contains(&x.rot.rem_euclid(180.0))
    }

    /// El hueco que ocupa un objeto, contando si está de lado: izquierda, arriba, ancho y alto.
    fn place(x: &Xfrm) -> [f64; 4] {
        let (w, h) = if Self::swaps(x) {
            (x.h, x.w)
        } else {
            (x.w, x.h)
        };
        [x.x + (x.w - w) / 2.0, x.y + (x.h - h) / 2.0, w, h]
    }

    fn put(x: &Xfrm, [left, top, w, h]: [f64; 4]) -> Xfrm {
        let (center_x, center_y) = (left + w / 2.0, top + h / 2.0);
        let (w, h) = if Self::swaps(x) { (h, w) } else { (w, h) };
        Xfrm {
            x: whole(center_x - w / 2.0),
            y: whole(center_y - h / 2.0),
            w: whole(w),
            h: whole(h),
            ..*x
        }
    }

    /// ¿Va de borde a borde, a lo ancho y a lo alto?
    fn bleeds(&self, x: &Xfrm) -> (bool, bool) {
        let [left, top, w, h] = Self::place(x);
        let spans = |at: f64, size: f64, all: f64| at < all * 0.01 && at + size > all * 0.99;
        (
            spans(left, w, self.old.width),
            spans(top, h, self.old.height),
        )
    }

    /// Llena el sitio que le tocaba, aunque cambien sus proporciones.
    fn stretch(&self, x: &Xfrm) -> Xfrm {
        let [left, top, w, h] = Self::place(x);
        Self::put(x, [left * self.x, top * self.y, w * self.x, h * self.y])
    }

    /// Guarda sus proporciones y su sitio entre los bordes: lo pegado a uno sigue pegado.
    fn anchor(&self, x: &Xfrm) -> Xfrm {
        let [left, top, w, h] = Self::place(x);
        let along = |at: f64, size: f64, old: f64, new: f64| {
            let free = old - size;
            let size = size * self.k;
            if free.abs() < 1.0 {
                (new - size) / 2.0
            } else {
                at / free * (new - size)
            }
        };
        let left = along(left, w, self.old.width, self.new.width);
        let top = along(top, h, self.old.height, self.new.height);
        Self::put(x, [left, top, w * self.k, h * self.k])
    }

    fn center_x(&self, x: f64) -> f64 {
        x * self.k + (self.new.width - self.old.width * self.k) / 2.0
    }

    fn center_y(&self, y: f64) -> f64 {
        y * self.k + (self.new.height - self.old.height * self.k) / 2.0
    }

    /// El contenido de una diapositiva: todo junto, centrado. `wide` y `tall` son los lados en los
    /// que va de borde a borde y debe seguir así.
    fn center(&self, x: &Xfrm, (wide, tall): (bool, bool)) -> Xfrm {
        let [left, top, w, h] = Self::place(x);
        let (left, w) = if wide {
            (left * self.x, w * self.x)
        } else {
            (self.center_x(left), w * self.k)
        };
        let (top, h) = if tall {
            (top * self.y, h * self.y)
        } else {
            (self.center_y(top), h * self.k)
        };
        Self::put(x, [left, top, w, h])
    }

    /// La parte de una imagen que se ve al llenar el sitio nuevo sin deformarla. Lo que antes se
    /// había recortado vuelve a salir.
    fn cover(&self, crop: &mut [f64; 4]) {
        let [left, top, right, bottom] = *crop;
        let (mut w, mut h) = (1.0 - left - right, 1.0 - top - bottom);
        if crop.iter().any(|side| *side < 0.0) || w <= 0.0 || h <= 0.0 {
            return;
        }
        let ratio = w / h * self.x / self.y;
        if self.x < self.y {
            h = (w / ratio).min(1.0);
            w = h * ratio;
        } else {
            w = (h * ratio).min(1.0);
            h = w / ratio;
        }
        let cut = |before: f64, after: f64, size: f64| {
            let (all, free) = (before + after, 1.0 - size);
            let part = if all > 0.001 { before / all } else { 0.5 };
            (free * part, free * (1.0 - part))
        };
        (crop[0], crop[2]) = cut(left, right, w);
        (crop[1], crop[3]) = cut(top, bottom, h);
        // En los archivos va en milésimas de tanto por ciento.
        for side in crop {
            *side = (*side * 100_000.0).round() / 100_000.0;
        }
    }
}

pub fn resize(doc: &mut Presentation, new: Size) {
    fix_equations(doc);
    let old = doc.slide_size;
    let (x, y) = (
        new.width / old.width.max(1.0),
        new.height / old.height.max(1.0),
    );
    let k = x.min(y);
    let change = Change { old, new, x, y, k };
    let followers = followers(doc);
    // La letra que una tabla hereda es la del patrón y, si no la dice, la de la presentación.
    let sizes: [f64; 9] = std::array::from_fn(|i| {
        let level = doc.default_text_style.level(i as u8);
        level.and_then(|l| l.run.size).unwrap_or(18.0)
    });
    let same = k == 1.0;
    if !same {
        styles(&mut doc.default_text_style, k, Some(&[18.0; 9]));
    }
    for master in &mut doc.masters {
        let master = Arc::make_mut(master);
        if !same {
            styles(&mut master.title_style, k, Some(&[18.0; 9]));
            styles(&mut master.body_style, k, Some(&[18.0; 9]));
            styles(&mut master.other_style, k, Some(&sizes));
        }
        design(&mut master.shapes, change, true);
        for layout in &mut master.layouts {
            design(&mut layout.shapes, change, false);
        }
    }
    for slide in &mut doc.slides {
        let slide = Arc::make_mut(slide);
        if let Some(Background::Fill {
            fill: Fill::Picture(fill),
        }) = &mut slide.background
            && matches!(fill.mode, PictureMode::Stretch { .. })
        {
            change.cover(&mut fill.crop);
        }
        let backdrop = backdrop(&slide.shapes, change);
        for (i, shape) in slide.shapes.iter_mut().enumerate() {
            let follows = followers
                .get(&slide.id)
                .is_some_and(|f| f.contains(&shape.id));
            keep_equation(shape, |shape| {
                content(shape, change, follows, backdrop == Some(i));
            });
        }
        if x != y {
            let (x, y) = (k / x, k / y);
            for animation in &mut slide.animations {
                if let Some(path) = &mut animation.path {
                    *path = route(path, x, y);
                }
            }
            if let Some(timing) = &mut slide.timing {
                timing.xml = routes(&timing.xml, x, y);
            }
        }
        if let Some(page) = &mut slide.notes_page {
            page.shapes
                .iter_mut()
                .for_each(|s| preview(s, doc.notes_size, new));
        }
    }
    for master in doc.notes_master.iter_mut() {
        let shapes = &mut Arc::make_mut(master).shapes;
        shapes
            .iter_mut()
            .for_each(|s| preview(s, doc.notes_size, new));
    }
    for guide in &mut doc.guides {
        guide.pos = if guide.vertical {
            change.center_x(guide.pos)
        } else {
            change.center_y(guide.pos)
        };
    }
    doc.slide_size = new;
}

/// Las ecuaciones que toman el sitio de su diseño pasan a decir el suyo: la imagen que llevan se
/// deformaría si el diseño se estira.
fn fix_equations(doc: &mut Presentation) {
    for at in 0..doc.slides.len() {
        let slide = &doc.slides[at];
        let Some(ctx) = Ctx::for_slide(doc, slide) else {
            continue;
        };
        let loose = |s: &&Shape| s.xfrm.is_none() && s.equation_picture().is_some();
        let places: HashMap<ShapeId, Xfrm> = slide
            .shapes
            .iter()
            .filter(loose)
            .map(|s| (s.id, resolve::xfrm(&ctx, s)))
            .collect();
        if places.is_empty() {
            continue;
        }
        for shape in &mut Arc::make_mut(&mut doc.slides[at]).shapes {
            if let Some(place) = places.get(&shape.id) {
                keep_equation(shape, |shape| shape.xfrm = Some(*place));
            }
        }
    }
}

/// Los marcadores de texto que están donde los pone su diseño aunque lo digan ellos mismos, como
/// los escriben otros programas. Siguen al diseño.
fn followers(doc: &Presentation) -> HashMap<deckcraft_engine::model::SlideId, Vec<ShapeId>> {
    let mut all = HashMap::new();
    for slide in &doc.slides {
        let Some(ctx) = Ctx::for_slide(doc, slide) else {
            continue;
        };
        let follows = |shape: &&Shape| {
            let (Some(x), Some(_), ShapeKind::Shape) = (shape.xfrm, &shape.ph, &shape.kind) else {
                return false;
            };
            if shape.equation_picture().is_some() {
                return false;
            }
            if shape.ph_type().is_some_and(PhType::is_footer_kind) {
                return true;
            }
            let bare = Shape {
                ph: shape.ph.clone(),
                ..Default::default()
            };
            let home = resolve::xfrm(&ctx, &bare);
            let near = |a: f64, b: f64| (a - b).abs() < 3.0;
            near(x.x, home.x)
                && near(x.y, home.y)
                && near(x.w, home.w)
                && near(x.h, home.h)
                && near(x.rot, home.rot)
        };
        let ids: Vec<ShapeId> = slide.shapes.iter().filter(follows).map(|s| s.id).collect();
        if !ids.is_empty() {
            all.insert(slide.id, ids);
        }
    }
    all
}

/// Una imagen que llena la diapositiva detrás de un texto: es un fondo, y lo sigue siendo aunque
/// haya que recortarla. Si no tiene nada escrito delante, o lleva encima flechas o recuadros, como
/// las capturas de pantalla, lo que importa es verla entera y que cada cosa señale lo mismo.
fn backdrop(shapes: &[Shape], change: Change) -> Option<usize> {
    let first = shapes.iter().position(|s| !s.hidden)?;
    let shape = &shapes[first];
    let full = matches!(shape.kind, ShapeKind::Picture { .. })
        && shape
            .xfrm
            .is_some_and(|x| change.bleeds(&x) == (true, true));
    let front = &shapes[first + 1..];
    let written = |s: &Shape| s.text.as_ref().is_some_and(|t| !t.is_empty());
    let bare = |s: &Shape| {
        let nothing = matches!(s.fill, None | Some(Fill::None))
            && s.line
                .as_ref()
                .is_none_or(|line| line.fill.is_none() || line.fill == Some(Fill::None));
        match s.kind {
            ShapeKind::Shape => nothing && (s.text_box || s.ph.is_some() || s.style.is_none()),
            ShapeKind::Picture { .. } => true,
            _ => false,
        }
    };
    (full && front.iter().any(written) && front.iter().all(bare)).then_some(first)
}

/// Un objeto de un patrón o de un diseño.
fn design(shapes: &mut [Shape], change: Change, master: bool) {
    for shape in shapes {
        if let Some(x) = shape.xfrm {
            let bleeds = change.bleeds(&x);
            let small = x.w < change.old.width * 0.5 && x.h < change.old.height * 0.5;
            let plain = match &shape.kind {
                ShapeKind::Shape => {
                    let preset = match &shape.geom {
                        Geom::Preset { name, .. } => Some(name.as_str()),
                        Geom::Custom { .. } => None,
                    };
                    // Un dibujo suelto suele ser parte de un adorno mayor.
                    !small || matches!(preset, None | Some("rect" | "line" | "roundRect"))
                }
                ShapeKind::Connector { .. } => true,
                ShapeKind::Group { .. } => !small,
                // Su ancho es el de sus columnas.
                ShapeKind::Table(_) => false,
                _ => bleeds.0 || bleeds.1,
            };
            shape.xfrm = Some(if plain || shape.ph.is_some() {
                change.stretch(&x)
            } else {
                change.anchor(&x)
            });
        }
        inside(shape, change, master || shape.ph.is_none());
    }
}

/// Un objeto de una diapositiva.
fn content(shape: &mut Shape, change: Change, follows: bool, backdrop: bool) {
    if let Some(x) = shape.xfrm {
        let bleeds = change.bleeds(&x);
        let band = match &shape.kind {
            ShapeKind::Shape => {
                matches!(&shape.geom, Geom::Preset { name, .. } if matches!(name.as_str(), "rect" | "line"))
                    && !matches!(shape.fill, Some(Fill::Picture(_)))
            }
            ShapeKind::Connector { start, end } => start.is_none() && end.is_none(),
            _ => false,
        };
        shape.xfrm = Some(if follows || backdrop {
            change.stretch(&x)
        } else if band {
            change.center(&x, bleeds)
        } else {
            change.center(&x, (false, false))
        });
    }
    if backdrop && let ShapeKind::Picture { fill } = &mut shape.kind {
        change.cover(&mut fill.crop);
    }
    inside(shape, change, shape.ph.is_none());
}

/// Lo de dentro de un objeto: su letra, sus celdas… `own` dice si sus márgenes no vienen de otro.
fn inside(shape: &mut Shape, change: Change, own: bool) {
    let k = change.k;
    if let ShapeKind::Table(table) = &mut shape.kind {
        table.cols.iter_mut().for_each(|w| *w = whole(*w * k));
        for row in &mut table.rows {
            row.height = whole(row.height * k);
            if k == 1.0 {
                continue;
            }
            for cell in &mut row.cells {
                let margins = cell.margins.unwrap_or([7.2, 7.2, 3.6, 3.6]);
                cell.margins = Some(margins.map(|m| whole(m * k)));
                text(&mut cell.text, k, false);
            }
        }
    }
    if k == 1.0 {
        return;
    }
    if let Some(body) = &mut shape.text {
        text(body, k, own);
    }
    // El dibujo de un SmartArt, o el que lleva encima un gráfico, mide lo mismo que su marco.
    if shape.diagram.is_some() {
        shrink(&mut shape.kind, k);
    }
    match &mut shape.kind {
        // El grupo encoge lo que lleva dentro, menos la letra.
        ShapeKind::Group { children, .. } => children.iter_mut().for_each(|s| letters(s, k)),
        ShapeKind::Chart(chart) => chart_letters(chart, k),
        _ => {}
    }
    drawing(shape, k);
}

/// La imagen de una ecuación vale mientras su objeto tenga la letra y el tamaño que enseña, y sin
/// ella otros programas, y Petal, no sabrían dibujarla.
fn keep_equation(shape: &mut Shape, change: impl FnOnce(&mut Shape)) {
    let pictured = shape.equation_picture().is_some();
    change(shape);
    if pictured && let Some(drawing) = &mut shape.drawing {
        drawing.text.clone_from(&shape.text);
        drawing.xfrm = shape.xfrm;
    }
}

/// El dibujo de un SmartArt que no lo traía, o lo que un gráfico lleva encima.
fn drawing(shape: &mut Shape, k: f64) {
    if let Some(drawing) = &mut shape.drawing
        && !matches!(shape.kind, ShapeKind::Shape)
    {
        // La letra de un SmartArt sale de sus datos, que no cambian.
        if matches!(shape.kind, ShapeKind::Chart(_)) {
            chart_sizes(drawing, k);
        }
        drawing.xfrm = shape.xfrm;
        shrink(&mut drawing.kind, k);
    }
}

fn scaled(x: &Xfrm, k: f64) -> Xfrm {
    Xfrm {
        x: whole(x.x * k),
        y: whole(x.y * k),
        w: whole(x.w * k),
        h: whole(x.h * k),
        ..*x
    }
}

fn chart_sizes(shape: &mut Shape, k: f64) {
    if let Some(body) = &mut shape.text {
        let levels = body.list_style.levels.iter_mut().flatten();
        levels.for_each(|level| size(&mut level.run, k));
        for paragraph in &mut body.paragraphs {
            size(&mut paragraph.def_props, k);
            size(&mut paragraph.end_props, k);
            paragraph
                .runs
                .iter_mut()
                .for_each(|r| size(&mut r.props, k));
        }
    }
    if let ShapeKind::Group { children, .. } = &mut shape.kind {
        children.iter_mut().for_each(|s| chart_sizes(s, k));
    }
}

/// Las medidas de lo que hay dentro de un grupo, con las del propio grupo.
fn shrink(kind: &mut ShapeKind, k: f64) {
    let ShapeKind::Group { children, child } = kind else {
        return;
    };
    *child = scaled(child, k);
    for shape in children {
        shape.xfrm = shape.xfrm.as_ref().map(|x| scaled(x, k));
        shrink(&mut shape.kind, k);
    }
}

/// La letra de lo que va en un grupo.
fn letters(shape: &mut Shape, k: f64) {
    keep_equation(shape, |shape| {
        if let Some(body) = &mut shape.text {
            text(body, k, true);
        }
        match &mut shape.kind {
            ShapeKind::Group { children, .. } => children.iter_mut().for_each(|s| letters(s, k)),
            ShapeKind::Chart(chart) => {
                chart_letters(chart, k);
                if let Some(drawing) = &mut shape.drawing {
                    chart_sizes(drawing, k);
                }
            }
            _ => {}
        }
    });
}

fn text(body: &mut TextBody, k: f64, own: bool) {
    let props = &mut body.body;
    for (inset, usual) in [
        (&mut props.inset_l, 7.2),
        (&mut props.inset_r, 7.2),
        (&mut props.inset_t, 3.6),
        (&mut props.inset_b, 3.6),
    ] {
        if own || inset.is_some() {
            *inset = Some(whole(inset.unwrap_or(usual) * k));
        }
    }
    scale(&mut props.col_spacing, k);
    styles(&mut body.list_style, k, None);
    for paragraph in &mut body.paragraphs {
        spaces(&mut paragraph.props, k);
        size(&mut paragraph.def_props, k);
        size(&mut paragraph.end_props, k);
        paragraph
            .runs
            .iter_mut()
            .for_each(|r| size(&mut r.props, k));
    }
}

/// `usual` es la letra de los niveles que no dicen la suya: si no se escribiera, no encogería.
fn styles(list: &mut ListStyle, k: f64, usual: Option<&[f64; 9]>) {
    if let Some(usual) = usual {
        for (i, usual) in usual.iter().enumerate() {
            let mut level = list.level(i as u8).cloned().unwrap_or_default();
            level.run.size.get_or_insert(*usual);
            list.set(i as u8, level);
        }
    }
    for LevelStyle { para, run } in list.levels.iter_mut().flatten() {
        spaces(para, k);
        size(run, k);
    }
}

fn scale(value: &mut Option<f64>, k: f64) {
    if let Some(value) = value {
        *value = whole(*value * k);
    }
}

fn spaces(para: &mut ParaProps, k: f64) {
    for value in [
        &mut para.margin_left,
        &mut para.margin_right,
        &mut para.indent,
        &mut para.default_tab,
    ] {
        scale(value, k);
    }
    if let Some(points) = &mut para.bullet_size_points {
        *points = hundredths(*points * k);
    }
    for space in [
        &mut para.line_spacing,
        &mut para.space_before,
        &mut para.space_after,
    ] {
        if let Some(Spacing::Pts(points)) = space {
            *points = hundredths(*points * k);
        }
    }
    for tab in para.tabs.iter_mut().flatten() {
        tab.pos = whole(tab.pos * k);
    }
}

fn size(run: &mut RunProps, k: f64) {
    if let Some(size) = &mut run.size {
        *size = hundredths(*size * k).max(1.0);
    }
    if let Some(spacing) = &mut run.spacing {
        *spacing = hundredths(*spacing * k);
    }
}

/// Los archivos guardan las medidas en unidades enteras, 12.700 por punto.
fn whole(points: f64) -> f64 {
    (points * 12_700.0).round() / 12_700.0
}

/// Los archivos guardan la letra en centésimas de punto.
fn hundredths(points: f64) -> f64 {
    (points * 100.0).round() / 100.0
}

/// La letra de un gráfico está en su XML.
fn chart_letters(chart: &mut deckcraft_engine::model::Chart, k: f64) {
    let smaller = |xml: &str| {
        numbers(xml, " sz=\"", |size| {
            let size: f64 = size.parse().ok()?;
            Some((size * k).round().max(100.0).to_string())
        })
    };
    let Some(raw) = &chart.raw else { return };
    let new = smaller(raw);
    let mut changed = new != *raw;
    // Lo que se ha dibujado encima.
    for part in &mut chart.kept.parts {
        if part.content_type.ends_with("drawingml.chartshapes+xml")
            && let Ok(xml) = std::str::from_utf8(&part.bytes)
        {
            part.bytes = smaller(xml).into_bytes();
            changed = true;
        }
    }
    if changed && let Some(new) = chart::restyle(chart, |_| Some(new.clone())) {
        *chart = new;
    }
}

/// Cambia el valor de un atributo en todo un XML.
fn numbers(xml: &str, attribute: &str, change: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(at) = rest.find(attribute) {
        let (before, value) = rest.split_at(at + attribute.len());
        out.push_str(before);
        let end = value.find('"').unwrap_or(value.len());
        out.push_str(&change(&value[..end]).unwrap_or_else(|| value[..end].to_owned()));
        rest = &value[end..];
    }
    out.push_str(rest);
    out
}

/// Los recorridos de las animaciones van en partes de la diapositiva: para que lo que se mueve
/// llegue al mismo sitio, cambian con sus proporciones.
fn routes(xml: &str, x: f64, y: f64) -> String {
    numbers(xml, " path=\"", |path| Some(route(path, x, y)))
}

/// `M 0 0 L 0.25 -1.6E-6 E`: letras y parejas de números. La última `E` es el final.
fn route(path: &str, x: f64, y: f64) -> String {
    let mut out = String::with_capacity(path.len());
    let mut across = true;
    let mut rest = path;
    while let Some(first) = rest.chars().next() {
        let Some((value, length)) = number(rest) else {
            out.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        };
        // Cinco cifras, como PowerPoint, sin ceros de sobra.
        let value = format!("{:.5}", value * if across { x } else { y });
        let value = value.trim_end_matches('0').trim_end_matches('.');
        out.push_str(if value == "-0" { "0" } else { value });
        across = !across;
        rest = &rest[length..];
    }
    out
}

/// El número con el que empieza un texto, y cuánto ocupa.
fn number(text: &str) -> Option<(f64, usize)> {
    let bytes = text.as_bytes();
    let digits = |mut at: usize| {
        while bytes
            .get(at)
            .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
        {
            at += 1;
        }
        at
    };
    let sign = |at: usize| at + usize::from(matches!(bytes.get(at), Some(b'-' | b'+')));
    let start = sign(0);
    let mut end = digits(start);
    if end == start {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let power = sign(end + 1);
        if digits(power) > power {
            end = digits(power);
        }
    }
    Some((text[..end].parse().ok()?, end))
}

/// La diapositiva en miniatura de una página de notas.
fn preview(shape: &mut Shape, page: Size, slide: Size) {
    if shape.ph_type() != Some(PhType::SlideImage) {
        return;
    }
    if let Some(x) = &mut shape.xfrm {
        let ratio = slide.width / slide.height;
        let center = x.x + x.w / 2.0;
        let mut h = x.h;
        if h * ratio > page.width * 0.9 {
            h = page.width * 0.9 / ratio;
        }
        x.w = whole(h * ratio);
        x.x = whole(center - x.w / 2.0);
        x.y = whole(x.y + (x.h - h) / 2.0);
        x.h = whole(h);
    }
}

#[cfg(test)]
mod tests;
