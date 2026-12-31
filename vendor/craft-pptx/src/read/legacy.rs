//! Draws the diagrams of PowerPoint 2003 and before (organisation charts, cycles, radial, pyramid,
//! Venn and target diagrams). Later versions keep one as a VML drawing (`com:legacyDrawing`) whose
//! texts are records of the old binary format, one part each.

use craft_drawingml::Xfrm;
use craft_drawingml::color::{ColorTransform, Rgba, SchemeSlot};
use craft_drawingml::custgeom::CustomPath;
use craft_xml::{El, Local};

use super::Imp;
use crate::style::{ColorRef, Dash, Fill, Gradient, GradientShape, GradientStop, Line, LineEnd};
use crate::text::{Align, Anchor, AutoFit, BodyProps, ParaProps, Paragraph, Run, RunKind, RunProps, TextBody};
use crate::{Geom, Shape, ShapeKind};

/// Most shapes drawn of one diagram.
const MAX_SHAPES: usize = 5000;
/// The side of the box VML draws its shape types in.
const SIDE: f64 = 21600.0;

/// The names of the fonts the texts give by number, from the part they are all kept in.
fn fonts(bytes: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut open = vec![Bytes(bytes)];
    while let Some(records) = open.last_mut() {
        match records.record() {
            Some((TEXT_INFO | ENVIRONMENT | FONT_COLLECTION, inside)) if open.len() < 5 => open.push(Bytes(inside)),
            Some((FONT_ENTITY, data)) if out.len() < 1000 => {
                let name = data.as_chunks::<2>().0.iter().take(32).map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0);
                out.push(char::decode_utf16(name).flatten().collect());
            }
            Some(_) => {}
            None => drop(open.pop()),
        }
    }
    out
}

/// The diagram `spid` of the VML drawing `vml`, as a group in the place of `frame`.
pub fn drawing(imp: &mut Imp, vml: &str, spid: &str, frame: &Shape) -> Option<Shape> {
    let place = frame.xfrm?;
    if !imp.drawn.parse(imp.pkg.get(vml)?.len()) {
        return None;
    }
    let doc = imp.pkg.xml(vml)?;
    let group = doc.root.elements().find(|e| e.local() == "group" && (attr(e, "o:spid") == Some(spid) || attr(e, "id") == Some(spid)))?;
    let (x, y) = pair(attr(group, "coordorigin").unwrap_or("0,0"))?;
    let (w, h) = pair(attr(group, "coordsize").unwrap_or("1000,1000"))?;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let map = Map { x, y, sx: place.w / w, sy: place.h / h };
    let size = group.child(Local("diagram")).and_then(|d| attr(d, "dgmfontsize")).and_then(|s| s.parse().ok()).filter(|s| (1.0..=4000.0).contains(s));
    let rels = imp.pkg.rels(vml);
    let names =
        imp.old_text_info.as_ref().and_then(|r| imp.pkg.get(&r.target)).filter(|b| imp.drawn.show_bytes(b.len())).map(fonts).unwrap_or_default();
    let mut children = vec![];
    for e in group.elements().take(MAX_SHAPES) {
        let Some(mut s) = shape(e, &map) else { continue };
        let text = e
            .child(Local("textdata"))
            .and_then(|t| attr(t, "id"))
            .and_then(|id| rels.by_id(id))
            .filter(|r| !r.external)
            .and_then(|r| imp.pkg.get(&r.target))
            .filter(|b| imp.drawn.show_bytes(b.len()));
        if let Some(bytes) = text {
            s.text = text_body(e, bytes, size.unwrap_or(18.0), &names);
        }
        children.push(s);
    }
    if children.is_empty() {
        return None;
    }
    let kind = ShapeKind::Group { children, child: Xfrm::new(0.0, 0.0, place.w, place.h) };
    Some(Shape { name: frame.name.clone(), xfrm: frame.xfrm, kind, ..Default::default() })
}

/// An attribute's value, `None` when it is empty.
fn attr<'a>(e: &'a El, name: &str) -> Option<&'a str> {
    e.attr_local(name).map(str::trim).filter(|v| !v.is_empty())
}

fn pair(v: &str) -> Option<(f64, f64)> {
    let (a, b) = v.split_once(',')?;
    Some((number(a)?, number(b)?))
}

fn number(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// A number that `f` or `fd` after it says is in 65536ths.
fn fixed(v: &str) -> Option<f64> {
    match v.trim().trim_end_matches('d').strip_suffix('f') {
        Some(n) => number(n).map(|n| n / 65536.0),
        None => match v.trim().strip_suffix('%') {
            Some(n) => number(n).map(|n| n / 100.0),
            None => number(v),
        },
    }
}

/// A length in points. One without a unit is in EMU.
fn length(v: &str) -> Option<f64> {
    let v = v.trim();
    let at = v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len());
    let (n, unit) = v.split_at(at);
    let per = match unit {
        "pt" => 1.0,
        "px" => 0.75,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "" | "emu" => 1.0 / 12700.0,
        _ => return None,
    };
    number(n).map(|n| n * per)
}

/// The declaration `name` of a shape's `style`.
fn style<'a>(e: &'a El, name: &str) -> Option<&'a str> {
    let all = attr(e, "style")?.split(';');
    all.filter_map(|d| d.split_once(':')).find(|(k, _)| k.trim() == name).map(|(_, v)| v.trim())
}

/// From the units of the group to points in the frame.
struct Map {
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
}

impl Map {
    fn place(&self, x: f64, y: f64, w: f64, h: f64) -> Xfrm {
        Xfrm::new((x - self.x) * self.sx, (y - self.y) * self.sy, w * self.sx, h * self.sy)
    }
}

fn shape(e: &El, map: &Map) -> Option<Shape> {
    let adj: Vec<Option<f64>> = attr(e, "adj").map(|a| a.split(',').map(number).collect()).unwrap_or_default();
    let adj = |i: usize, usual: f64| adj.get(i).copied().flatten().unwrap_or(usual);
    let mut xfrm = if e.local() == "line" {
        let ((x1, y1), (x2, y2)) = (pair(attr(e, "from")?)?, pair(attr(e, "to")?)?);
        let mut x = map.place(x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs());
        let flip = style(e, "flip").unwrap_or("");
        (x.flip_h, x.flip_v) = ((x2 < x1) != flip.contains('x'), (y2 < y1) != flip.contains('y'));
        x
    } else {
        let side = |name| style(e, name).and_then(number);
        let mut x = map.place(side("left")?, side("top")?, side("width")?.max(0.0), side("height")?.max(0.0));
        let flip = style(e, "flip").unwrap_or("");
        (x.flip_h, x.flip_v) = (flip.contains('x'), flip.contains('y'));
        x.rot = style(e, "rotation").and_then(fixed).unwrap_or(0.0).rem_euclid(360.0);
        if (45.0..135.0).contains(&(x.rot % 180.0)) {
            // On its side, its width goes down the group and its height across.
            let (cx, cy) = (x.x + x.w / 2.0, x.y + x.h / 2.0);
            (x.w, x.h) = (x.w / map.sx * map.sy, x.h / map.sy * map.sx);
            (x.x, x.y) = (cx - x.w / 2.0, cy - x.h / 2.0);
        }
        x
    };
    let preset = |name: &str, adj: Vec<f64>| Geom::Preset { name: name.into(), adj };
    let share = |v: f64| v / SIDE * 100_000.0;
    let mut open = false;
    let geom = match e.local() {
        "rect" => preset("rect", vec![]),
        "roundrect" => preset("roundRect", vec![attr(e, "arcsize").and_then(fixed).unwrap_or(0.2).clamp(0.0, 0.5) * 100_000.0]),
        "oval" => preset("ellipse", vec![]),
        "line" => {
            open = true;
            preset("line", vec![])
        }
        "shape" => {
            let kind: u32 = attr(e, "type")?.rsplit_once("_t")?.1.parse().ok()?;
            open = matches!(kind, 20 | 32..=40);
            match kind {
                1 | 202 => preset("rect", vec![]),
                2 => preset("roundRect", vec![]),
                3 => preset("ellipse", vec![]),
                4 => preset("diamond", vec![]),
                5 => preset("triangle", vec![share(adj(0, 10800.0))]),
                8 => {
                    // The layers of a pyramid are upside down, but not their text.
                    let up = std::mem::take(&mut xfrm.flip_v);
                    trapezoid(adj(0, 5400.0).clamp(0.0, SIDE / 2.0), up)
                }
                13 => preset("rightArrow", vec![]),
                20 | 32 => preset("line", vec![]),
                23 => preset("donut", vec![share(adj(0, 5400.0).clamp(0.0, SIDE / 2.0))]),
                33 => preset("bentConnector2", vec![]),
                34 => preset("bentConnector3", vec![share(adj(0, 10800.0))]),
                37 => preset("curvedConnector2", vec![]),
                38 => preset("curvedConnector3", vec![share(adj(0, 10800.0))]),
                84 => preset("bevel", vec![share(adj(0, 2700.0))]),
                99 => round_arrow(adj(0, -11_796_480.0), adj(1, 0.0), adj(2, 5400.0)),
                185 => preset("bracketPair", vec![share(adj(0, 3600.0))]),
                // The first one, a picture frame, is the diagram's own place: it shows nothing.
                75 => return None,
                // What another shape says matters more than its outline.
                _ if e.child(Local("textdata")).is_some() => preset("rect", vec![]),
                _ => return None,
            }
        }
        _ => return None,
    };
    if !xfrm.is_finite() {
        xfrm = Xfrm::default();
    }
    Some(Shape {
        xfrm: Some(xfrm),
        geom,
        fill: Some(if open || off(e, "filled") { Fill::None } else { fill(e) }),
        line: Some(if off(e, "stroked") { Line::none() } else { line(e) }),
        ..Default::default()
    })
}

/// Wider at the top, as VML has it, unless it is turned `up`.
fn trapezoid(adj: f64, up: bool) -> Geom {
    let (wide, narrow) = if up { (SIDE, 0.0) } else { (0.0, SIDE) };
    let d = format!("M 0 {wide} L {adj} {narrow} L {} {narrow} L {SIDE} {wide} Z", SIDE - adj);
    Geom::Custom { paths: vec![CustomPath { w: SIDE, h: SIDE, d, ..Default::default() }] }
}

/// An arrow bent round a circle, from the angle `from` to `to` (65536ths of a degree, clockwise),
/// whose inner edge has the radius `inner`.
fn round_arrow(from: f64, to: f64, inner: f64) -> Geom {
    let (from, to) = (from / 65536.0, to / 65536.0);
    let turn = (to - from).rem_euclid(360.0);
    let (outer, inner) = (SIDE / 2.0, inner.clamp(0.0, SIDE / 2.0));
    let at = |angle: f64, r: f64| {
        let (sin, cos) = angle.to_radians().sin_cos();
        (SIDE / 2.0 + r * cos, SIDE / 2.0 + r * sin)
    };
    let steps = (turn / 5.0).ceil().max(1.0) as usize;
    let along = |i: usize| from + turn * i as f64 / steps as f64;
    let mut points: Vec<(f64, f64)> = (0..=steps).map(|i| at(along(i), outer)).collect();
    // The head reaches past both edges; its point is as far ahead as half its width.
    let (middle, half) = ((outer + inner) / 2.0, (outer - inner) / 2.0 + 2700.0);
    let (x, y) = at(to, middle);
    let (sin, cos) = to.to_radians().sin_cos();
    points.extend([at(to, middle + half), (x - sin * half, y + cos * half), at(to, middle - half)]);
    points.extend((0..=steps).rev().map(|i| at(along(i), inner)));
    let mut d = String::new();
    for (i, (x, y)) in points.iter().enumerate() {
        d.push_str(&format!("{} {x:.1} {y:.1} ", if i == 0 { 'M' } else { 'L' }));
    }
    d.push('Z');
    Geom::Custom { paths: vec![CustomPath { w: SIDE, h: SIDE, d, ..Default::default() }] }
}

fn off(e: &El, name: &str) -> bool {
    attr(e, name).is_some_and(|v| v.starts_with('f'))
}

/// A VML colour: `#rrggbb`, `#rgb` or a name, then the place in the colour scheme it came from
/// (`[4]`). One made from the shape's own fill is `fill darken(118)`.
fn colour(v: &str, own: Rgba) -> Option<Rgba> {
    let first = v.split_whitespace().next()?;
    if let Some(hex) = first.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some(Rgba::rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)),
            3 => Some(Rgba::rgb((n >> 8) as u8 * 17, (n >> 4 & 15) as u8 * 17, (n & 15) as u8 * 17)),
            _ => None,
        };
    }
    if first == "fill" {
        let (how, by) = v.trim_start_matches("fill").trim().split_once('(')?;
        let by = number(by.trim_end_matches(')'))?.clamp(0.0, 255.0) / 255.0;
        let f = |c: u8| match how {
            "lighten" => (255.0 - (255.0 - f64::from(c)) * by) as u8,
            _ => (f64::from(c) * by) as u8,
        };
        return Some(Rgba::rgb(f(own.r), f(own.g), f(own.b)));
    }
    let (r, g, b) = match first {
        "black" => (0, 0, 0),
        "silver" => (192, 192, 192),
        "gray" => (128, 128, 128),
        "white" => (255, 255, 255),
        "maroon" => (128, 0, 0),
        "red" => (255, 0, 0),
        "purple" => (128, 0, 128),
        "fuchsia" => (255, 0, 255),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "olive" => (128, 128, 0),
        "yellow" => (255, 255, 0),
        "navy" => (0, 0, 128),
        "blue" => (0, 0, 255),
        "teal" => (0, 128, 128),
        "aqua" => (0, 255, 255),
        _ => return None,
    };
    Some(Rgba::rgb(r, g, b))
}

fn fill(e: &El) -> Fill {
    let white = Rgba::rgb(255, 255, 255);
    let own = attr(e, "fillcolor").and_then(|c| colour(c, white)).unwrap_or(white);
    let more = e.child(Local("fill"));
    let get = |name| more.and_then(|f| attr(f, name));
    let ink = |c: Rgba, opacity: Option<&str>| {
        let c = ColorRef::rgb(c);
        match opacity.and_then(fixed).filter(|o| (0.0..1.0).contains(o)) {
            Some(o) => c.with(ColorTransform::Alpha((o * 100_000.0) as i32)),
            None => c,
        }
    };
    let first = ink(own, get("opacity"));
    let kind = get("type").unwrap_or("solid");
    if !kind.starts_with("gradient") {
        return Fill::solid(first);
    }
    let second = ink(get("color2").and_then(|c| colour(c, own)).unwrap_or(white), get("o:opacity2"));
    let stop = |pos: f64, c: &ColorRef| GradientStop { pos, color: c.clone() };
    // Where the second colour is: at the start, the end, or between two of the first.
    let focus = get("focus").and_then(fixed).unwrap_or(0.0).abs().min(1.0);
    let stops = if focus == 0.0 {
        vec![stop(0.0, &second), stop(1.0, &first)]
    } else if focus == 1.0 {
        vec![stop(0.0, &first), stop(1.0, &second)]
    } else {
        vec![stop(0.0, &first), stop(focus, &second), stop(1.0, &first)]
    };
    let shape = if kind == "gradientRadial" {
        let (x, y) =
            get("focusposition").and_then(|p| p.split_once(',')).map_or((0.5, 0.5), |(x, y)| (fixed(x).unwrap_or(0.0), fixed(y).unwrap_or(0.0)));
        GradientShape::Path { path: "circle".into(), focus: [x, y, 1.0 - x, 1.0 - y] }
    } else {
        let angle = get("angle").and_then(fixed).unwrap_or(0.0);
        GradientShape::Linear { angle: if angle == 0.0 { 90.0 } else { (270.0 - angle).rem_euclid(360.0) }, scaled: false }
    };
    Fill::Gradient(Gradient { stops, shape: Some(shape), flip: None, rotate_with_shape: Some(true), tile: [0.0; 4] })
}

fn line(e: &El) -> Line {
    let black = Rgba::rgb(0, 0, 0);
    let own = attr(e, "strokecolor").and_then(|c| colour(c, black)).unwrap_or(black);
    let width = attr(e, "strokeweight").and_then(length).unwrap_or(0.75).clamp(0.0, 1584.0);
    let mut l = Line::solid(ColorRef::rgb(own), width);
    let more = e.child(Local("stroke"));
    let get = |name| more.and_then(|s| attr(s, name));
    l.dash = get("dashstyle").map(|d| {
        let name = match d {
            "1 1" | "shortdot" => "sysDot",
            "shortdash" => "sysDash",
            "shortdashdot" => "sysDashDot",
            "shortdashdotdot" => "sysDashDotDot",
            "dot" => "dot",
            "dash" => "dash",
            "longdash" => "lgDash",
            "dashdot" => "dashDot",
            "longdashdot" => "lgDashDot",
            "longdashdotdot" => "lgDashDotDot",
            _ => "solid",
        };
        Dash::Preset { name: name.into() }
    });
    let end = |name| {
        let kind = match get(name)? {
            "block" => "triangle",
            "classic" => "stealth",
            "diamond" => "diamond",
            "oval" => "oval",
            "open" => "arrow",
            _ => return None,
        };
        Some(LineEnd { kind: kind.into(), w: "med".into(), len: "med".into() })
    };
    (l.head, l.tail) = (end("startarrow"), end("endarrow"));
    l
}

/// The box of a shape's text and what its part of the old format says.
fn text_body(e: &El, bytes: &[u8], size: f64, fonts: &[String]) -> Option<TextBody> {
    let mut insets = [7.2, 3.6, 7.2, 3.6];
    if let Some(all) = e.child(Local("textbox")).and_then(|t| attr(t, "inset")) {
        for (to, v) in insets.iter_mut().zip(all.split(',')) {
            *to = length(v).unwrap_or(*to).max(0.0);
        }
    }
    let anchor = style(e, "v-text-anchor").unwrap_or("top");
    let body = BodyProps {
        inset_l: Some(insets[0]),
        inset_t: Some(insets[1]),
        inset_r: Some(insets[2]),
        inset_b: Some(insets[3]),
        anchor: Some(match anchor {
            a if a.starts_with("middle") => Anchor::Middle,
            a if a.starts_with("bottom") => Anchor::Bottom,
            _ => Anchor::Top,
        }),
        anchor_ctr: Some(anchor.ends_with("-center")),
        wrap: Some(style(e, "mso-wrap-style") != Some("none")),
        autofit: Some(AutoFit::None),
        ..Default::default()
    };
    let paragraphs = paragraphs(bytes, size, fonts)?;
    Some(TextBody { body, paragraphs, ..Default::default() })
}

/// Bytes of the old format, read in order.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).and_then(|b| b.try_into().ok()).map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }
    /// The next record: its type and content.
    fn record(&mut self) -> Option<(u16, &'a [u8])> {
        self.u16()?;
        let kind = self.u16()?;
        let len = self.u32()? as usize;
        self.take(len.min(self.0.len())).map(|b| (kind, b))
    }
}

/// The record that holds the others.
const CLIENT_TEXT: u16 = 0x1022;
/// The part with the fonts, what it holds and the list in it.
const TEXT_INFO: u16 = 0x1023;
const ENVIRONMENT: u16 = 0x03F2;
const FONT_COLLECTION: u16 = 0x07D5;
const FONT_ENTITY: u16 = 0x0FB7;
const TEXT_CHARS: u16 = 0x0FA0;
const STYLE_TEXT_PROP: u16 = 0x0FA1;
const TEXT_BYTES: u16 = 0x0FA8;

fn paragraphs(bytes: &[u8], size: f64, fonts: &[String]) -> Option<Vec<Paragraph>> {
    let mut records = match Bytes(bytes).record()? {
        (CLIENT_TEXT, inside) => Bytes(inside),
        _ => Bytes(bytes),
    };
    let (mut chars, mut styles) = (vec![], &[][..]);
    while let Some((kind, data)) = records.record() {
        match kind {
            TEXT_CHARS => chars = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect(),
            TEXT_BYTES => chars = data.iter().map(|&c| u16::from(c)).collect(),
            STYLE_TEXT_PROP => styles = data,
            _ => {}
        }
    }
    if chars.is_empty() {
        return None;
    }
    let (aligns, looks) = style_runs(styles, chars.len() + 1, size, fonts);
    let mut out = vec![];
    let mut at = 0;
    let (mut aligns, mut looks) = (Runs::new(aligns), Runs::new(looks));
    let usual = RunProps { size: Some(size), ..Default::default() };
    for text in chars.split(|&c| c == 0x0D) {
        let mut para = Paragraph {
            props: ParaProps { align: aligns.at(at).copied().flatten(), ..Default::default() },
            end_props: looks.at(at).unwrap_or(&usual).clone(),
            ..Default::default()
        };
        let mut rest = text;
        while let Some(&c) = rest.first() {
            let props = looks.at(at).unwrap_or(&usual).clone();
            let mut n = 1;
            if c == 0x0B {
                para.runs.push(Run { text: String::new(), props, kind: RunKind::Break });
            } else {
                let room = looks.left(at).min(rest.len());
                n = rest.iter().take(room).take_while(|&&c| c != 0x0B).count().max(1);
                let shown: Vec<u16> = rest.iter().take(n).copied().filter(|&c| c >= 0x20 || c == 0x09).collect();
                para.runs.push(Run::with(String::from_utf16_lossy(&shown), props));
            }
            at += n;
            rest = rest.get(n..).unwrap_or(&[]);
        }
        at += 1;
        out.push(para);
    }
    Some(out)
}

/// Stretches of text, each with something of its own, looked up from the first to the last.
struct Runs<T> {
    runs: Vec<(usize, T)>,
    next: usize,
    /// Where the run `next` starts.
    start: usize,
}

impl<T> Runs<T> {
    fn new(runs: Vec<(usize, T)>) -> Self {
        Runs { runs, next: 0, start: 0 }
    }
    fn at(&mut self, at: usize) -> Option<&T> {
        while let Some((n, _)) = self.runs.get(self.next)
            && self.start.saturating_add(*n) <= at
        {
            self.start = self.start.saturating_add(*n);
            self.next += 1;
        }
        self.runs.get(self.next).map(|r| &r.1)
    }
    /// The characters from `at` to the end of its run.
    fn left(&mut self, at: usize) -> usize {
        self.at(at);
        self.runs.get(self.next).map_or(usize::MAX, |r| self.start.saturating_add(r.0).saturating_sub(at))
    }
}

type StyleRuns<T> = Vec<(usize, T)>;

/// A `StyleTextPropAtom`: the paragraphs' alignment, then the characters' look.
fn style_runs(bytes: &[u8], total: usize, size: f64, fonts: &[String]) -> (StyleRuns<Option<Align>>, StyleRuns<RunProps>) {
    let (mut aligns, mut looks) = (vec![], vec![]);
    let mut b = Bytes(bytes);
    let mut read = || -> Option<()> {
        let mut covered = 0usize;
        while covered < total {
            let n = b.u32()? as usize;
            b.u16()?;
            aligns.push((n, paragraph_style(&mut b)?));
            covered = covered.saturating_add(n.max(1));
        }
        covered = 0;
        while covered < total {
            let n = b.u32()? as usize;
            looks.push((n, character_style(&mut b, size, fonts)?));
            covered = covered.saturating_add(n.max(1));
        }
        Some(())
    };
    read();
    (aligns, looks)
}

/// A `TextPFException`: which properties it has, then each one's value.
fn paragraph_style(b: &mut Bytes) -> Option<Option<Align>> {
    let mask = b.u32()?;
    let has = |bit: u32| mask & 1 << bit != 0;
    let mut align = None;
    if mask & 0xF != 0 {
        b.u16()?;
    }
    for bit in [7, 4, 6] {
        if has(bit) {
            b.u16()?;
        }
    }
    if has(5) {
        b.u32()?;
    }
    if has(11) {
        align = Some(match b.u16()? {
            1 => Align::Center,
            2 => Align::Right,
            3 => Align::Justify,
            _ => Align::Left,
        });
    }
    for bit in [12, 13, 14, 8, 10, 15] {
        if has(bit) {
            b.u16()?;
        }
    }
    if has(20) {
        let n = usize::from(b.u16()?);
        b.take(n * 4)?;
    }
    if has(16) {
        b.u16()?;
    }
    if mask & 0x7 << 17 != 0 {
        b.u16()?;
    }
    if has(21) {
        b.u16()?;
    }
    Some(align)
}

/// A `TextCFException`.
fn character_style(b: &mut Bytes, size: f64, fonts: &[String]) -> Option<RunProps> {
    let mask = b.u32()?;
    let has = |bit: u32| mask & 1 << bit != 0;
    let mut p = RunProps { size: Some(size), ..Default::default() };
    if mask & 0x3EB7 != 0 {
        let on = b.u16()?;
        let flag = |bit: u32| has(bit).then_some(on & 1 << bit != 0);
        (p.bold, p.italic) = (flag(0), flag(1));
        p.underline = flag(2).map(|u| if u { "sng" } else { "none" }.into());
    }
    if has(16) {
        p.font = fonts.get(usize::from(b.u16()?)).filter(|f| !f.is_empty()).cloned();
    }
    for bit in [21, 22, 23] {
        if has(bit) {
            b.u16()?;
        }
    }
    if has(17) {
        p.size = Some(f64::from(b.u16()?)).filter(|s| (1.0..=4000.0).contains(s)).or(p.size);
    }
    if has(18) {
        let [red, green, blue, from] = b.u32()?.to_le_bytes();
        let slot = match from {
            0xFE => None,
            0 => Some(SchemeSlot::Bg1),
            2 => Some(SchemeSlot::Bg2),
            3 => Some(SchemeSlot::Tx2),
            4 => Some(SchemeSlot::Accent1),
            5 => Some(SchemeSlot::Accent2),
            6 => Some(SchemeSlot::Hlink),
            7 => Some(SchemeSlot::FolHlink),
            _ => Some(SchemeSlot::Tx1),
        };
        p.fill = Some(Fill::solid(slot.map_or_else(|| ColorRef::rgb(Rgba::rgb(red, green, blue)), ColorRef::scheme)));
    }
    if has(19) {
        let raised = b.u16()? as i16;
        p.baseline = Some(f64::from(raised) / 100.0).filter(|v| *v != 0.0);
    }
    for bit in [20, 24, 25, 26] {
        if has(bit) {
            b.take(if bit == 20 || bit == 26 { 4 } else { 2 })?;
        }
    }
    Some(p)
}
