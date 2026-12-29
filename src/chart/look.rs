//! El tipo y las partes de un gráfico (título, leyenda, etiquetas, líneas), cambiados sobre su XML
//! para que lo demás siga como estaba.
use super::{
    data::{SERIES, series},
    xml::{Document, Node, Patch, all, child, drawing, elements, escape, path, prefix, text, val},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Column,
        Kind::Bar,
        Kind::Line,
        Kind::Area,
        Kind::Pie,
        Kind::Doughnut,
        Kind::Scatter,
    ];

    /// Su nombre en las acciones.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Column => "column",
            Kind::Bar => "bar",
            Kind::Line => "line",
            Kind::Area => "area",
            Kind::Pie => "pie",
            Kind::Doughnut => "doughnut",
            Kind::Scatter => "scatter",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    fn group(self) -> &'static str {
        match self {
            Kind::Column | Kind::Bar => "barChart",
            Kind::Line => "lineChart",
            Kind::Area => "areaChart",
            Kind::Pie => "pieChart",
            Kind::Doughnut => "doughnutChart",
            Kind::Scatter => "scatterChart",
        }
    }

    /// Los que se dibujan con una línea en lugar de un relleno.
    fn stroked(self) -> bool {
        matches!(self, Kind::Line | Kind::Scatter)
    }

    fn round(self) -> bool {
        matches!(self, Kind::Pie | Kind::Doughnut)
    }
}

const CHART: [&str; 13] = [
    "title",
    "autoTitleDeleted",
    "pivotFmts",
    "view3D",
    "floor",
    "sideWall",
    "backWall",
    "plotArea",
    "legend",
    "plotVisOnly",
    "dispBlanksAs",
    "showDLblsOverMax",
    "extLst",
];
const AXIS: [&str; 24] = [
    "axId",
    "scaling",
    "delete",
    "axPos",
    "majorGridlines",
    "minorGridlines",
    "title",
    "numFmt",
    "majorTickMark",
    "minorTickMark",
    "tickLblPos",
    "spPr",
    "txPr",
    "crossAx",
    "crosses",
    "crossesAt",
    "crossBetween",
    "auto",
    "lblAlgn",
    "lblOffset",
    "noMultiLvlLbl",
    "majorUnit",
    "minorUnit",
    "extLst",
];
/// Un grupo de series, de cualquier tipo.
const GROUP: [&str; 14] = [
    "barDir",
    "grouping",
    "varyColors",
    "ser",
    "dLbls",
    "gapWidth",
    "gapDepth",
    "overlap",
    "serLines",
    "dropLines",
    "hiLowLines",
    "upDownBars",
    "marker",
    "axId",
];

fn groups<'a, 'i>(root: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    path(root, &["chart", "plotArea"])
        .into_iter()
        .flat_map(elements)
        .filter(|g| g.tag_name().name().ends_with("Chart"))
        .collect()
}

/// El tipo de un gráfico, si es uno de los del menú y solo ese.
pub fn kind(raw: &str) -> Option<Kind> {
    let doc = Document::parse(raw).ok()?;
    let groups = groups(doc.root_element());
    let kinds: Vec<Kind> = groups
        .iter()
        .map(|g| {
            Some(match g.tag_name().name() {
                "barChart" | "bar3DChart" if val(*g, "barDir") == Some("bar") => Kind::Bar,
                "barChart" | "bar3DChart" => Kind::Column,
                "lineChart" | "line3DChart" => Kind::Line,
                "areaChart" | "area3DChart" => Kind::Area,
                "pieChart" | "pie3DChart" | "ofPieChart" => Kind::Pie,
                "doughnutChart" => Kind::Doughnut,
                "scatterChart" => Kind::Scatter,
                _ => return None,
            })
        })
        .collect::<Option<_>>()?;
    let first = *kinds.first()?;
    kinds.iter().all(|k| *k == first).then_some(first)
}

fn slice<'a>(raw: &'a str, node: Option<Node>) -> &'a str {
    node.map_or("", |n| &raw[n.range()])
}

/// Cambia el tipo. Las series conservan sus datos, su color, sus etiquetas y sus líneas de
/// tendencia mientras el tipo nuevo las admita, y los ejes su título, su letra y su escala.
pub fn set_kind(raw: &str, to: Kind) -> Option<String> {
    if kind(raw) == Some(to) {
        return Some(raw.into());
    }
    let doc = Document::parse(raw).ok()?;
    let root = doc.root_element();
    let p = prefix(raw, root);
    let area = path(root, &["chart", "plotArea"])?;
    let groups = groups(root);
    let first = *groups.first()?;
    let mut patch = Patch::new(raw);

    // De columnas a barras solo cambia la dirección, también en tres dimensiones.
    if groups.len() == 1
        && matches!(first.tag_name().name(), "barChart" | "bar3DChart")
        && matches!(to, Kind::Column | Kind::Bar)
    {
        let dir = if to == Kind::Bar { "bar" } else { "col" };
        patch.put(
            first,
            "barDir",
            &GROUP,
            &format!("<{p}barDir val=\"{dir}\"/>"),
        );
        turn_axes(&mut patch, p, area, to == Kind::Bar);
        return Some(patch.finish());
    }

    let grouping = val(first, "grouping").unwrap_or("standard");
    let stacked = matches!(grouping, "stacked" | "percentStacked");
    let mut body = String::new();
    match to {
        Kind::Column | Kind::Bar => {
            let dir = if to == Kind::Bar { "bar" } else { "col" };
            let how = if stacked { grouping } else { "clustered" };
            body.push_str(&format!(
                "<{p}barDir val=\"{dir}\"/><{p}grouping val=\"{how}\"/>"
            ));
        }
        Kind::Line | Kind::Area => {
            let how = if stacked { grouping } else { "standard" };
            body.push_str(&format!("<{p}grouping val=\"{how}\"/>"));
        }
        Kind::Scatter => body.push_str(&format!("<{p}scatterStyle val=\"lineMarker\"/>")),
        Kind::Pie | Kind::Doughnut => {}
    }
    let vary = u8::from(to.round());
    body.push_str(&format!("<{p}varyColors val=\"{vary}\"/>"));
    let from_round = matches!(
        first.tag_name().name(),
        "pieChart" | "pie3DChart" | "ofPieChart" | "doughnutChart"
    );
    let from_xy = matches!(first.tag_name().name(), "scatterChart" | "bubbleChart");
    for s in series(root) {
        body.push_str(&series_as(raw, p, s, to, from_round, from_xy));
    }
    if let Some(labels) = child(first, "dLbls") {
        body.push_str(&labels_as(raw, labels));
    }
    let ids = ("111111111", "111111112");
    match to {
        Kind::Column | Kind::Bar if stacked => {
            body.push_str(&format!(
                "<{p}gapWidth val=\"150\"/><{p}overlap val=\"100\"/>"
            ));
        }
        Kind::Column | Kind::Bar => {
            body.push_str(&format!("<{p}gapWidth val=\"150\"/>"));
        }
        Kind::Line => body.push_str(&format!("<{p}marker val=\"1\"/>")),
        Kind::Pie => body.push_str(&format!("<{p}firstSliceAng val=\"0\"/>")),
        Kind::Doughnut => body.push_str(&format!(
            "<{p}firstSliceAng val=\"0\"/><{p}holeSize val=\"50\"/>"
        )),
        _ => {}
    }
    if !to.round() {
        body.push_str(&format!(
            "<{p}axId val=\"{}\"/><{p}axId val=\"{}\"/>",
            ids.0, ids.1
        ));
    }
    let group = to.group();
    let mut xml = format!("<{p}{group}>{body}</{p}{group}>");

    // Los ejes del primer grupo; los secundarios de una combinación se van con ella.
    let axes: Vec<Node> = elements(area)
        .filter(|a| a.tag_name().name().ends_with("Ax"))
        .collect();
    let used: Vec<&str> = all(first, "axId")
        .filter_map(|a| a.attribute("val"))
        .collect();
    let mine = |a: &&Node| val(**a, "axId").is_some_and(|id| used.contains(&id));
    let across = axes.iter().filter(mine).find(|a| {
        a.tag_name().name() != "valAx" || from_xy && matches!(val(**a, "axPos"), Some("b" | "t"))
    });
    let up = axes
        .iter()
        .filter(mine)
        .find(|a| a.tag_name().name() == "valAx" && Some(*a) != across);
    if !to.round() {
        xml.push_str(&axis(
            raw,
            p,
            across.copied(),
            ids.0,
            ids.1,
            to,
            false,
            from_xy,
        ));
        xml.push_str(&axis(raw, p, up.copied(), ids.1, ids.0, to, true, from_xy));
    }
    patch.swap(first, xml);
    groups[1..].iter().for_each(|g| patch.remove(*g));
    axes.iter().for_each(|a| patch.remove(*a));
    if to.round()
        && let Some(table) = child(area, "dTable")
    {
        patch.remove(table);
    }
    let chart = area.parent()?;
    for name in ["view3D", "floor", "sideWall", "backWall"] {
        if let Some(node) = child(chart, name) {
            patch.remove(node);
        }
    }
    // Las leyendas de un gráfico circular nombran porciones, y las demás series.
    if from_round != to.round()
        && let Some(legend) = child(chart, "legend")
    {
        all(legend, "legendEntry").for_each(|e| patch.remove(e));
    }
    let out = patch.finish();
    Document::parse(&out).is_ok().then_some(out)
}

/// En barras las categorías van a la izquierda; en lo demás, abajo.
fn turn_axes(patch: &mut Patch, p: &str, area: Node, bar: bool) {
    for axis in elements(area).filter(|a| a.tag_name().name().ends_with("Ax")) {
        let far = matches!(val(axis, "axPos"), Some("r" | "t"));
        let side = (axis.tag_name().name() != "valAx") == bar;
        let to = match (side, far) {
            (true, false) => "l",
            (true, true) => "r",
            (false, false) => "b",
            (false, true) => "t",
        };
        if axis.tag_name().name() != "serAx" {
            patch.put(axis, "axPos", &AXIS, &format!("<{p}axPos val=\"{to}\"/>"));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn axis(
    raw: &str,
    p: &str,
    old: Option<Node>,
    id: &str,
    cross: &str,
    to: Kind,
    values: bool,
    from_xy: bool,
) -> String {
    let keep = |name: &str| slice(raw, old.and_then(|a| child(a, name)));
    let numeric = values || to == Kind::Scatter;
    // La escala de unas categorías no vale para unos números, ni al revés.
    let same = old.is_some_and(|a| (a.tag_name().name() == "valAx") == numeric);
    let place = if values == (to == Kind::Bar) {
        "b"
    } else {
        "l"
    };
    let line = |color: &str| {
        drawing(&format!(
            "<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"{color}000\"/><a:lumOff val=\"{}000\"/></a:schemeClr></a:solidFill></a:ln>",
            100 - color.parse::<u32>().unwrap_or(15)
        ))
    };
    let or = |found: &str, made: String| {
        if found.is_empty() { made } else { found.into() }
    };
    let mut out = format!("<{p}axId val=\"{id}\"/>");
    out.push_str(&or(
        if same { keep("scaling") } else { "" },
        format!("<{p}scaling><{p}orientation val=\"minMax\"/></{p}scaling>"),
    ));
    out.push_str(&or(keep("delete"), format!("<{p}delete val=\"0\"/>")));
    out.push_str(&format!("<{p}axPos val=\"{place}\"/>"));
    if old.is_none() && values {
        out.push_str(&format!(
            "<{p}majorGridlines><{p}spPr>{}</{p}spPr></{p}majorGridlines>",
            line("15")
        ));
    }
    out.push_str(keep("majorGridlines"));
    out.push_str(keep("minorGridlines"));
    out.push_str(keep("title"));
    let format = if same { keep("numFmt") } else { "" };
    out.push_str(&or(
        format,
        format!("<{p}numFmt formatCode=\"General\" sourceLinked=\"1\"/>"),
    ));
    out.push_str(&or(
        keep("majorTickMark"),
        format!("<{p}majorTickMark val=\"none\"/>"),
    ));
    out.push_str(&or(
        keep("minorTickMark"),
        format!("<{p}minorTickMark val=\"none\"/>"),
    ));
    out.push_str(&or(
        keep("tickLblPos"),
        format!("<{p}tickLblPos val=\"nextTo\"/>"),
    ));
    out.push_str(keep("spPr"));
    out.push_str(keep("txPr"));
    out.push_str(&format!("<{p}crossAx val=\"{cross}\"/>"));
    let crosses = or(keep("crosses"), keep("crossesAt").into());
    let crosses = if from_xy || to == Kind::Scatter {
        String::new()
    } else {
        crosses
    };
    out.push_str(&or(&crosses, format!("<{p}crosses val=\"autoZero\"/>")));
    let tag = if numeric {
        let between = if matches!(to, Kind::Area | Kind::Scatter) {
            "midCat"
        } else {
            "between"
        };
        out.push_str(&format!("<{p}crossBetween val=\"{between}\"/>"));
        if same {
            out.push_str(keep("majorUnit"));
            out.push_str(keep("minorUnit"));
            out.push_str(keep("dispUnits"));
        }
        "valAx"
    } else if old.is_some_and(|a| a.tag_name().name() == "dateAx") {
        for name in [
            "auto",
            "lblOffset",
            "baseTimeUnit",
            "majorUnit",
            "majorTimeUnit",
            "minorUnit",
            "minorTimeUnit",
        ] {
            out.push_str(keep(name));
        }
        "dateAx"
    } else {
        out.push_str(&or(
            if same { keep("auto") } else { "" },
            format!("<{p}auto val=\"1\"/>"),
        ));
        out.push_str(&or(keep("lblAlgn"), format!("<{p}lblAlgn val=\"ctr\"/>")));
        out.push_str(&or(
            if same { keep("lblOffset") } else { "" },
            format!("<{p}lblOffset val=\"100\"/>"),
        ));
        for name in ["tickLblSkip", "tickMarkSkip"] {
            out.push_str(keep(name));
        }
        out.push_str(&or(
            keep("noMultiLvlLbl"),
            format!("<{p}noMultiLvlLbl val=\"0\"/>"),
        ));
        "catAx"
    };
    format!("<{p}{tag}>{out}</{p}{tag}>")
}

/// El color de una serie: su relleno, o el de su línea si es lo que se ve.
fn color<'a>(raw: &'a str, s: Node) -> Option<&'a str> {
    let shape = child(s, "spPr")?;
    let solid = child(shape, "solidFill")
        .or_else(|| child(shape, "ln").and_then(|l| child(l, "solidFill")))
        .or_else(|| path(s, &["marker", "spPr", "solidFill"]))?;
    Some(&raw[solid.range()])
}

/// Añade a un trozo suelto los espacios de nombres que declaraba la raíz con el prefijo `a:`.
fn series_as(raw: &str, p: &str, s: Node, to: Kind, from_round: bool, from_xy: bool) -> String {
    let parent = s.parent().map_or("", |g| g.tag_name().name());
    let from_stroke = matches!(
        parent,
        "lineChart" | "line3DChart" | "scatterChart" | "radarChart" | "stockChart"
    );
    let same_family = from_round == to.round();
    let keep = |name: &str| slice(raw, child(s, name));
    let mut out = String::new();
    for name in SERIES {
        match name {
            "idx" | "order" | "tx" => out.push_str(keep(name)),
            // Una porción toma cada una su color, y una serie el suyo.
            "spPr" if to.round() || from_round => {
                if same_family {
                    out.push_str(keep(name));
                }
            }
            "spPr" if to.stroked() != from_stroke => {
                let paint = color(raw, s);
                let effects = slice(raw, path(s, &["spPr", "effectLst"]));
                let Some(paint) = paint else { continue };
                let fill = if to == Kind::Scatter {
                    let fill = drawing("<a:noFill/>");
                    format!("{}{fill}</a:ln>", drawing("<a:ln w=\"25400\">"))
                } else if to.stroked() {
                    let round = drawing("<a:round/>");
                    format!(
                        "{}{paint}{round}</a:ln>",
                        drawing("<a:ln w=\"28575\" cap=\"rnd\">")
                    )
                } else {
                    paint.into()
                };
                out.push_str(&format!("<{p}spPr>{fill}{effects}</{p}spPr>"));
            }
            "spPr" => out.push_str(keep(name)),
            "invertIfNegative" if matches!(to, Kind::Column | Kind::Bar) => {
                out.push_str(&format!("<{p}invertIfNegative val=\"0\"/>"));
            }
            "marker" if to.stroked() => {
                let kept = keep(name);
                let paint = color(raw, s).filter(|_| to == Kind::Scatter);
                match paint {
                    _ if !kept.is_empty() && !kept.contains("\"none\"") => out.push_str(kept),
                    _ if to == Kind::Line => {
                        out.push_str(&format!("<{p}marker><{p}symbol val=\"none\"/></{p}marker>"));
                    }
                    Some(paint) => out.push_str(&format!(
                        "<{p}marker><{p}symbol val=\"circle\"/><{p}size val=\"7\"/><{p}spPr>{paint}</{p}spPr></{p}marker>"
                    )),
                    None => {}
                }
            }
            "dPt" if same_family && (to.round() || from_stroke == to.stroked()) => {
                all(s, "dPt").for_each(|n| out.push_str(&raw[n.range()]));
            }
            "dLbls" => {
                if let Some(labels) = child(s, name) {
                    out.push_str(&labels_as(raw, labels));
                }
            }
            "trendline" if !to.round() => {
                all(s, "trendline").for_each(|n| out.push_str(&raw[n.range()]));
            }
            "errBars" if !to.round() && from_xy == (to == Kind::Scatter) => {
                all(s, "errBars").for_each(|n| out.push_str(&raw[n.range()]));
            }
            // El mismo dato con el nombre que le da cada tipo.
            "cat" if to != Kind::Scatter => {
                out.push_str(&data(raw, p, child(s, "cat").or(child(s, "xVal")), "cat"));
            }
            "xVal" if to == Kind::Scatter => {
                out.push_str(&data(raw, p, child(s, "xVal").or(child(s, "cat")), "xVal"));
            }
            "val" if to != Kind::Scatter => {
                out.push_str(&data(raw, p, child(s, "val").or(child(s, "yVal")), "val"));
            }
            "yVal" if to == Kind::Scatter => {
                out.push_str(&data(raw, p, child(s, "yVal").or(child(s, "val")), "yVal"));
            }
            "smooth" if to.stroked() => {
                let kept = keep(name);
                if kept.is_empty() {
                    out.push_str(&format!("<{p}smooth val=\"0\"/>"));
                } else {
                    out.push_str(kept);
                }
            }
            _ => {}
        }
    }
    format!("<{p}ser>{out}</{p}ser>")
}

fn data(raw: &str, p: &str, node: Option<Node>, name: &str) -> String {
    let Some(node) = node else {
        return String::new();
    };
    let inner: String = elements(node).map(|n| &raw[n.range()]).collect();
    format!("<{p}{name}>{inner}</{p}{name}>")
}

/// Las etiquetas sin su sitio, que cada tipo admite unos: PowerPoint no abre el archivo si no
/// casan. El automático es el que mejor queda en cada uno.
fn labels_as(raw: &str, labels: Node) -> String {
    let base = labels.range().start;
    let text = &raw[labels.range()];
    let mut out = String::new();
    let mut at = 0;
    for place in labels.descendants().filter(|n| {
        matches!(
            n.tag_name().name(),
            "dLblPos" | "leaderLines" | "showLeaderLines"
        )
    }) {
        out.push_str(&text[at..place.range().start - base]);
        at = place.range().end - base;
    }
    out.push_str(&text[at..]);
    out
}

/// Pone el título, o lo quita si no hay texto. El que ya había conserva su letra y su sitio.
pub fn set_title(raw: &str, title: &str) -> Option<String> {
    let doc = Document::parse(raw).ok()?;
    let root = doc.root_element();
    let p = prefix(raw, root);
    let chart = child(root, "chart")?;
    let old = child(chart, "title");
    let mut patch = Patch::new(raw);
    let deleted = u8::from(title.is_empty());
    let mark = format!("<{p}autoTitleDeleted val=\"{deleted}\"/>");
    // Un título nuevo va delante de esta marca.
    if old.is_none() && !title.is_empty() {
        let new = format!(
            "<{p}title>{}<{p}overlay val=\"0\"/></{p}title>",
            rich_text(p, title, "")
        );
        patch.put(chart, "title", &CHART, &new);
    }
    patch.put(chart, "autoTitleDeleted", &CHART, &mark);
    if title.is_empty() {
        if let Some(old) = old {
            patch.remove(old);
        }
        return Some(patch.finish());
    }
    let paragraphs: Vec<Node> = old
        .and_then(|t| path(t, &["tx", "rich"]))
        .map(|r| all(r, "p").collect())
        .unwrap_or_default();
    let run = paragraphs.iter().find_map(|p| child(*p, "r"));
    if let Some((run, letters)) = run.and_then(|r| Some((r, child(r, "t")?))) {
        // El texto nuevo lleva la letra del principio del que había.
        let tag = &raw[letters.range()];
        let name = tag[1..].split(['>', '/', ' ']).next()?;
        patch.swap(letters, format!("<{name}>{}</{name}>", escape(title)));
        let own = run.parent()?;
        paragraphs
            .iter()
            .filter(|p| **p != own)
            .for_each(|p| patch.remove(*p));
        elements(own)
            .filter(|n| *n != run && matches!(n.tag_name().name(), "r" | "br" | "fld"))
            .for_each(|n| patch.remove(n));
        return Some(patch.finish());
    }
    // Un título automático guarda su letra aparte: pasa al texto.
    let look = old
        .and_then(|t| child(t, "txPr"))
        .and_then(|t| child(t, "p"))
        .and_then(|p| child(p, "pPr"));
    let look = slice(raw, look);
    if let Some(old) = old {
        if let Some(auto) = child(old, "txPr") {
            patch.remove(auto);
        }
        let order = ["tx", "layout", "overlay", "spPr", "txPr", "extLst"];
        patch.put(old, "tx", &order, &rich_text(p, title, look));
    }
    Some(patch.finish())
}

fn rich_text(p: &str, title: &str, look: &str) -> String {
    format!(
        "<{p}tx><{p}rich>{}{}{}{look}<a:r><a:t>{}</a:t></a:r></a:p></{p}rich></{p}tx>",
        drawing("<a:bodyPr/>"),
        drawing("<a:lstStyle/>"),
        drawing("<a:p>"),
        escape(title)
    )
}

pub fn title(raw: &str) -> Option<String> {
    let doc = Document::parse(raw).ok()?;
    let rich = path(doc.root_element(), &["chart", "title", "tx", "rich"])?;
    let lines: Vec<String> = all(rich, "p").map(text).collect();
    Some(lines.join(" "))
}

pub fn has_legend(raw: &str) -> bool {
    Document::parse(raw).is_ok_and(|d| path(d.root_element(), &["chart", "legend"]).is_some())
}

pub fn set_legend(raw: &str, on: bool) -> Option<String> {
    let doc = Document::parse(raw).ok()?;
    let root = doc.root_element();
    let p = prefix(raw, root);
    let chart = child(root, "chart")?;
    let mut patch = Patch::new(raw);
    match (child(chart, "legend"), on) {
        (Some(old), false) => patch.remove(old),
        (None, true) => patch.put(
            chart,
            "legend",
            &CHART,
            &format!("<{p}legend><{p}legendPos val=\"b\"/><{p}overlay val=\"0\"/></{p}legend>"),
        ),
        _ => {}
    }
    Some(patch.finish())
}

/// Lo que puede enseñar una etiqueta, en el orden del esquema.
const SHOWN: [&str; 6] = [
    "showLegendKey",
    "showVal",
    "showCatName",
    "showSerName",
    "showPercent",
    "showBubbleSize",
];

fn shown(labels: Node) -> bool {
    let yes = |n: &str| {
        child(labels, n).is_some_and(|v| !matches!(v.attribute("val"), Some("0" | "false")))
    };
    !yes("delete") && SHOWN[1..].iter().any(|n| yes(n))
}

pub fn has_labels(raw: &str) -> bool {
    let Ok(doc) = Document::parse(raw) else {
        return false;
    };
    let root = doc.root_element();
    let groups = groups(root);
    groups
        .iter()
        .filter_map(|g| child(*g, "dLbls"))
        .chain(series(root).iter().filter_map(|s| child(*s, "dLbls")))
        .any(|l| shown(l) || all(l, "dLbl").any(shown))
}

/// Pone o quita las etiquetas de datos. Al quitarlas guardan su letra y su color, y al ponerlas
/// de nuevo los recuperan.
pub fn set_labels(raw: &str, on: bool) -> Option<String> {
    let doc = Document::parse(raw).ok()?;
    let root = doc.root_element();
    let p = prefix(raw, root);
    let mut patch = Patch::new(raw);
    let flags = |show: &str| -> String {
        SHOWN
            .iter()
            .map(|n| format!("<{p}{n} val=\"{}\"/>", u8::from(*n == show)))
            .collect()
    };
    let set = |patch: &mut Patch, labels: Node, show: &str| {
        if let Some(gone) = child(labels, "delete") {
            patch.swap(gone, flags(show));
            return;
        }
        let order = [
            "dLbl",
            "numFmt",
            "spPr",
            "txPr",
            "dLblPos",
            "showLegendKey",
            "showVal",
            "showCatName",
            "showSerName",
            "showPercent",
            "showBubbleSize",
            "separator",
            "showLeaderLines",
            "leaderLines",
            "extLst",
        ];
        for name in SHOWN {
            let xml = format!("<{p}{name} val=\"{}\"/>", u8::from(name == show));
            patch.put(labels, name, &order, &xml);
        }
    };
    for s in series(root) {
        match child(s, "dLbls") {
            Some(labels) if on => {
                if !shown(labels) {
                    set(&mut patch, labels, "showVal");
                }
            }
            Some(labels) => {
                all(labels, "dLbl")
                    .filter(|l| child(*l, "delete").is_none())
                    .for_each(|l| patch.remove(l));
                set(&mut patch, labels, "");
            }
            None if on => {
                let xml = format!("<{p}dLbls>{}</{p}dLbls>", flags("showVal"));
                patch.put(s, "dLbls", &SERIES, &xml);
            }
            None => {}
        }
    }
    for labels in groups(root).iter().filter_map(|g| child(*g, "dLbls")) {
        set(&mut patch, labels, if on { "showVal" } else { "" });
    }
    Some(patch.finish())
}

/// El eje de valores principal, que es el que lleva las líneas.
fn value_axis<'a, 'i>(root: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    let area = path(root, &["chart", "plotArea"])?;
    let used: Vec<&str> = all(*groups(root).first()?, "axId")
        .filter_map(|a| a.attribute("val"))
        .collect();
    let mut axes =
        all(area, "valAx").filter(|a| val(*a, "axId").is_some_and(|i| used.contains(&i)));
    let first = axes.next()?;
    // En uno de dispersión hay dos: el vertical.
    match axes.next() {
        Some(second) if matches!(val(first, "axPos"), Some("b" | "t")) => Some(second),
        _ => Some(first),
    }
}

/// `None` si el gráfico no tiene ejes.
pub fn has_grid(raw: &str) -> Option<bool> {
    let doc = Document::parse(raw).ok()?;
    let lines = child(value_axis(doc.root_element())?, "majorGridlines");
    Some(lines.is_some_and(|l| path(l, &["spPr", "ln", "noFill"]).is_none()))
}

pub fn set_grid(raw: &str, on: bool) -> Option<String> {
    let doc = Document::parse(raw).ok()?;
    let root = doc.root_element();
    let p = prefix(raw, root);
    let axis = value_axis(root)?;
    let mut patch = Patch::new(raw);
    if on {
        let look = drawing(
            "<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"15000\"/><a:lumOff val=\"85000\"/></a:schemeClr></a:solidFill></a:ln>",
        );
        let xml = format!("<{p}majorGridlines><{p}spPr>{look}</{p}spPr></{p}majorGridlines>");
        patch.put(axis, "majorGridlines", &AXIS, &xml);
    } else {
        for name in ["majorGridlines", "minorGridlines"] {
            if let Some(lines) = child(axis, name) {
                patch.remove(lines);
            }
        }
    }
    Some(patch.finish())
}
