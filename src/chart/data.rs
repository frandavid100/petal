//! Los datos de un gráfico como una tabla que se puede editar, y cómo vuelven a su XML sin tocar
//! nada más: colores, etiquetas, ejes, líneas de tendencia y lo que ponga cada extensión.
use std::collections::HashMap;

use super::{
    dates,
    workbook::{Column as Sheet, Old, Placed, Plan, Put, Value},
    xml::{Document, Node, Patch, all, child, elements, escape, path, prefix, text, val},
};

/// El orden de los hijos de una serie en el esquema, que vale para todos los tipos.
pub const SERIES: [&str; 21] = [
    "idx",
    "order",
    "tx",
    "spPr",
    "invertIfNegative",
    "pictureOptions",
    "marker",
    "explosion",
    "dPt",
    "dLbls",
    "trendline",
    "errBars",
    "cat",
    "xVal",
    "val",
    "yVal",
    "bubbleSize",
    "bubble3D",
    "shape",
    "smooth",
    "extLst",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// Categorías. Con varios niveles, el de fuera va primero.
    Label,
    /// Valores horizontales de un gráfico de dispersión.
    X,
    Value,
    /// Tamaño de las burbujas.
    Size,
}

/// Un punto guardado en el gráfico.
#[derive(Clone, Debug, Default, PartialEq)]
struct Point {
    raw: String,
    format: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Column {
    pub role: Role,
    /// La serie de la que es, contada desde cero. `None` en lo que comparten todas.
    pub series: Option<usize>,
    pub name: String,
    /// Lo escrito en cada fila, con los decimales de la app.
    pub cells: Vec<String>,
    /// Sus números se enseñan como porcentajes.
    percent: bool,
    source: Option<usize>,
}

/// La tabla que se edita.
#[derive(Clone, Debug)]
pub struct Grid {
    pub columns: Vec<Column>,
    /// De qué fila del original viene cada una.
    rows: Vec<Option<usize>>,
    pub decimal: char,
    /// Las categorías son fechas; `true` si se cuentan desde 1904.
    pub dates: Option<bool>,
    original: Vec<Origin>,
    original_rows: usize,
    /// Si admite otra serie.
    pub more: bool,
    /// La hoja de datos se hace de nuevo, con todos los nombres en ella.
    pub fresh: bool,
}

/// Una columna tal como está en el gráfico.
#[derive(Clone, Debug)]
struct Origin {
    role: Role,
    name: String,
    cells: Vec<String>,
    points: Vec<Point>,
    percent: bool,
    name_ref: Option<String>,
    data_ref: Option<String>,
    part: (usize, usize),
}

/// Las series de un gráfico, en el orden en que están escritas.
pub fn series<'a, 'i>(root: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    path(root, &["chart", "plotArea"])
        .into_iter()
        .flat_map(elements)
        .filter(|g| g.tag_name().name().ends_with("Chart"))
        .flat_map(|g| all(g, "ser"))
        .collect()
}

/// Los datos guardados en un `c:cat`, `c:val`…
fn cache<'a, 'i>(source: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    source.descendants().find(|n| {
        matches!(
            n.tag_name().name(),
            "strCache" | "numCache" | "strLit" | "numLit" | "multiLvlStrCache"
        )
    })
}

fn points(cache: Node, len: usize) -> Vec<Point> {
    let mut out = vec![Point::default(); len];
    for pt in all(cache, "pt") {
        let at = pt.attribute("idx").and_then(|i| i.parse::<usize>().ok());
        if let Some(point) = at.and_then(|i| out.get_mut(i)) {
            point.raw = child(pt, "v").map(text).unwrap_or_default();
            point.format = pt.attribute("formatCode").map(str::to_owned);
        }
    }
    out
}

fn count(cache: Node) -> usize {
    let said = val(cache, "ptCount").and_then(|n| n.parse().ok());
    let seen = cache
        .descendants()
        .filter(|n| n.tag_name().name() == "pt")
        .filter_map(|p| p.attribute("idx")?.parse::<usize>().ok())
        .map(|i| i + 1)
        .max();
    said.unwrap_or(0).max(seen.unwrap_or(0)).min(100_000)
}

fn reference(source: Node) -> Option<String> {
    let formula = elements(source).find_map(|r| child(r, "f"))?;
    Some(text(formula).trim().to_owned()).filter(|f| !f.is_empty())
}

/// ¿Son porcentajes? Cada punto puede llevar su formato; cuenta el de la mayoría.
fn percent(cache: Node) -> bool {
    let general = child(cache, "formatCode").is_some_and(|f| text(f).contains('%'));
    let points = all(cache, "pt").count();
    let percents = all(cache, "pt")
        .filter(|p| {
            p.attribute("formatCode")
                .map_or(general, |f| f.contains('%'))
        })
        .count();
    if points == 0 {
        general
    } else {
        percents * 2 > points
    }
}

/// Un número como se enseña: sin el ruido de los decimales binarios. La celda que no se toca
/// conserva todos los suyos.
pub fn number(raw: &str, decimal: char) -> String {
    let Ok(value) = raw.trim().parse::<f64>() else {
        return String::new();
    };
    if !value.is_finite() {
        return String::new();
    }
    let digits = value.abs().log10().floor();
    let places = if value == 0.0 {
        0
    } else {
        (11.0 - digits).clamp(0.0, 300.0) as usize
    };
    let mut out = format!("{value:.places$}");
    if out.contains('.') {
        out.truncate(out.trim_end_matches('0').trim_end_matches('.').len());
    }
    if out == "-0" {
        out = "0".into();
    }
    out.replace('.', &decimal.to_string())
}

/// Un número en una columna de porcentajes.
fn percentage(raw: &str, decimal: char) -> String {
    let value = raw.trim().parse::<f64>().map_or(f64::NAN, |v| v * 100.0);
    let mut out = number(&value.to_string(), decimal);
    if !out.is_empty() {
        out.push('%');
    }
    out
}

/// Lo que se ha escrito como número: con coma o punto, separador de miles, `%` o euros.
/// `None` si no es un número; una celda vacía no lo es.
pub fn parse(typed: &str, decimal: char) -> Option<f64> {
    let mut clean: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '€' | '$' | '£' | '\'' | '\u{a0}'))
        .collect();
    let percent = clean.ends_with('%');
    if percent {
        clean.pop();
    }
    clean = clean.replace('\u{2212}', "-");
    let thousands = if decimal == ',' { '.' } else { ',' };
    if clean.contains(thousands) {
        // «1.234.567» o «1.234,5» son miles; un solo separador es el decimal de otro idioma,
        // salvo que detrás haya justo tres cifras.
        let whole = clean.split(decimal).next().unwrap_or("");
        let mut groups = whole.trim_start_matches(['-', '+']).split(thousands);
        let first = groups.next().unwrap_or("");
        let rest: Vec<&str> = groups.collect();
        let grouped = !rest.is_empty()
            && (1..=3).contains(&first.len())
            && first != "0"
            && rest.iter().all(|g| g.len() == 3);
        if grouped {
            clean = clean.replace(thousands, "");
        } else if clean.contains(decimal) || clean.matches(thousands).count() > 1 {
            return None;
        } else {
            clean = clean.replace(thousands, ".");
        }
    }
    let clean = clean.replace(decimal, ".");
    if !clean
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
    {
        return None;
    }
    let value: f64 = clean.parse().ok()?;
    let value = if percent { value / 100.0 } else { value };
    value.is_finite().then_some(value)
}

/// Lee los datos de un gráfico. `None` si no los tiene o no son de los que se pueden editar.
pub fn read(raw: &str, decimal: char) -> Option<Grid> {
    let doc = Document::parse(raw).ok()?;
    let root = doc.root_element();
    let list = series(root);
    let first = *list.first()?;
    let group = first.parent()?.tag_name().name();
    let xy = child(first, "yVal").is_some() || matches!(group, "scatterChart" | "bubbleChart");
    let bubble = group == "bubbleChart";
    // Una mezcla de barras y puntos sueltos no cabe en una tabla sencilla.
    if list
        .iter()
        .any(|s| (child(*s, "yVal").is_some()) != child(first, "yVal").is_some())
    {
        return None;
    }

    let mut original = vec![];
    let mut dates = None;
    let source = |node: Option<Node>| {
        let cache = node.and_then(cache);
        let len = cache.map_or(0, count);
        (
            cache.map(|c| points(c, len)).unwrap_or_default(),
            node.and_then(reference),
            cache.is_some_and(percent),
        )
    };
    let plain = |role, (points, data_ref, percent): (Vec<Point>, _, _)| Origin {
        role,
        percent,
        name: String::new(),
        cells: vec![],
        points,
        name_ref: None,
        data_ref,
        part: (0, 1),
    };
    let mut shared = false;
    if xy {
        let xs: Vec<_> = list.iter().map(|s| source(child(*s, "xVal"))).collect();
        shared = xs.iter().all(|x| x == &xs[0]);
        if shared {
            original.push((None, plain(Role::X, xs[0].clone())));
        }
    } else if let Some(cat) = list.iter().find_map(|s| child(*s, "cat")) {
        let data_ref = reference(cat);
        match cache(cat) {
            Some(levels) if levels.tag_name().name() == "multiLvlStrCache" => {
                let len = count(levels);
                let all: Vec<Node> = all(levels, "lvl").collect();
                let many = all.len();
                for (i, level) in all.into_iter().rev().enumerate() {
                    let mut column =
                        plain(Role::Label, (points(level, len), data_ref.clone(), false));
                    column.part = (i, many);
                    original.push((None, column));
                }
            }
            Some(cache) => {
                let format = child(cache, "formatCode").map(text);
                let axis = path(root, &["chart", "plotArea"])
                    .and_then(|p| child(p, "dateAx").or(child(p, "catAx")))
                    .and_then(|a| child(a, "numFmt"))
                    .filter(|n| !matches!(n.attribute("sourceLinked"), Some("1" | "true")))
                    .and_then(|n| n.attribute("formatCode"));
                if cache.tag_name().name().starts_with("num")
                    && [format.as_deref(), axis]
                        .into_iter()
                        .flatten()
                        .any(dates::is_date)
                {
                    let old = child(root, "date1904");
                    dates = Some(
                        old.is_some_and(|d| !matches!(d.attribute("val"), Some("0" | "false"))),
                    );
                }
                let points = points(cache, count(cache));
                original.push((None, plain(Role::Label, (points, data_ref, false))));
            }
            None => {}
        }
    }
    for (i, s) in list.iter().enumerate() {
        if xy && !shared {
            let data = source(child(*s, "xVal"));
            original.push((Some(i), plain(Role::X, data)));
        }
        let data = source(child(*s, if xy { "yVal" } else { "val" }));
        let tx = child(*s, "tx");
        let name = tx.map_or(String::new(), |t| match cache(t) {
            Some(cache) => all(cache, "pt")
                .filter_map(|p| child(p, "v").map(text))
                .collect::<Vec<_>>()
                .join(" "),
            None => child(t, "v").map(text).unwrap_or_default(),
        });
        original.push((
            Some(i),
            Origin {
                name,
                name_ref: tx.and_then(reference),
                ..plain(Role::Value, data)
            },
        ));
        if bubble {
            let data = source(child(*s, "bubbleSize"));
            original.push((Some(i), plain(Role::Size, data)));
        }
    }

    let rows = original.iter().map(|(_, o)| o.points.len()).max()?;
    let mut columns = vec![];
    for (i, (series, origin)) in original.iter_mut().enumerate() {
        let mut cells: Vec<String> = origin
            .points
            .iter()
            .map(|p| match (origin.role, dates) {
                (Role::Label, Some(old)) => dates::show(&p.raw, old, decimal == ','),
                (Role::Label, None) => p.raw.clone(),
                _ if origin.percent => percentage(&p.raw, decimal),
                _ => number(&p.raw, decimal),
            })
            .collect();
        cells.resize(rows, String::new());
        origin.cells = cells.clone();
        columns.push(Column {
            role: origin.role,
            series: *series,
            name: origin.name.clone(),
            cells,
            percent: origin.percent,
            source: Some(i),
        });
    }
    // Siempre hay dónde escribir las etiquetas.
    if !xy && !columns.iter().any(|c| c.role == Role::Label) {
        columns.insert(
            0,
            Column {
                role: Role::Label,
                series: None,
                name: String::new(),
                cells: vec![String::new(); rows],
                percent: false,
                source: None,
            },
        );
    }
    Some(Grid {
        columns,
        rows: (0..rows).map(Some).collect(),
        decimal,
        dates,
        original: original.into_iter().map(|(_, o)| o).collect(),
        original_rows: rows,
        fresh: false,
        more: !bubble
            && !matches!(
                group,
                "pieChart" | "pie3DChart" | "ofPieChart" | "stockChart"
            ),
    })
}

impl Grid {
    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn add_row(&mut self) {
        self.rows.push(None);
        for column in &mut self.columns {
            column.cells.push(String::new());
        }
    }

    pub fn remove_row(&mut self, row: usize) {
        if row < self.rows.len() {
            self.rows.remove(row);
            for column in &mut self.columns {
                column.cells.remove(row);
            }
        }
    }

    /// Añade una serie al final. En un gráfico de dispersión usa los valores de la primera.
    pub fn add_series(&mut self) {
        let next = self.columns.iter().filter_map(|c| c.series).max();
        // El formato de los números es el de la última, como al guardarla.
        let last = |role| {
            self.columns
                .iter()
                .rfind(|c| c.role == role)
                .is_some_and(|c| c.percent)
        };
        let percents = (last(Role::X), last(Role::Value));
        let column = |role, cells| Column {
            percent: if role == Role::X {
                percents.0
            } else {
                percents.1
            },
            role,
            series: Some(next.map_or(0, |n| n + 1)),
            name: String::new(),
            cells,
            source: None,
        };
        let own = self
            .columns
            .iter()
            .find(|c| c.role == Role::X && c.series.is_some())
            .map(|c| c.cells.clone());
        if let Some(cells) = own {
            self.columns.push(column(Role::X, cells));
        }
        let empty = vec![String::new(); self.rows.len()];
        self.columns.push(column(Role::Value, empty));
    }

    /// Quita la serie de una columna, con todas las suyas.
    pub fn remove_series(&mut self, column: usize) {
        if let Some(series) = self.columns.get(column).and_then(|c| c.series) {
            self.columns.retain(|c| c.series != Some(series));
        }
    }

    pub fn series_count(&self) -> usize {
        self.columns
            .iter()
            .filter(|c| c.role == Role::Value)
            .count()
    }

    /// El número escrito. En una columna de porcentajes, «35» y «0,35» son 35 %.
    fn value(&self, column: &Column, typed: &str) -> Option<f64> {
        let value = parse(typed, self.decimal)?;
        let whole = column.percent && !typed.contains('%') && value.abs() >= 1.0;
        Some(if whole { value / 100.0 } else { value })
    }

    /// Escribe el `%` que falte en una celda, para que se vea cómo se ha entendido.
    pub fn tidy(&mut self, column: usize, row: usize) {
        let own = &self.columns[column];
        let typed = &own.cells[row];
        if !own.percent || own.role == Role::Label || typed.contains('%') {
            return;
        }
        if let Some(value) = self.value(own, typed) {
            self.columns[column].cells[row] = percentage(&value.to_string(), self.decimal);
        }
    }

    /// ¿Vale lo escrito en esa celda?
    pub fn valid(&self, column: usize, row: usize) -> bool {
        let column = &self.columns[column];
        let typed = &column.cells[row];
        match column.role {
            Role::Label => true,
            _ => {
                typed.trim().is_empty()
                    || parse(typed, self.decimal).is_some()
                    || self.kept(column, row).is_some()
            }
        }
    }

    /// El punto original, si la celda sigue como estaba.
    fn kept(&self, column: &Column, row: usize) -> Option<&Point> {
        let origin = &self.original[column.source?];
        let from = self.rows[row]?;
        (origin.cells.get(from)? == &column.cells[row])
            .then(|| origin.points.get(from))
            .flatten()
    }

    /// Las filas y las series del final que no tienen nada no cuentan.
    pub fn trim(&mut self) {
        while self.rows.len() > 1
            && self
                .columns
                .iter()
                .all(|c| c.cells.last().is_none_or(|c| c.trim().is_empty()))
            && self.emptied(self.rows.len() - 1)
        {
            self.remove_row(self.rows.len() - 1);
        }
        while let Some(at) = self.columns.iter().rposition(|c| c.role == Role::Value) {
            let c = &self.columns[at];
            let empty = c.name.trim().is_empty() && c.cells.iter().all(|c| c.trim().is_empty());
            if c.source.is_some() || !empty || self.series_count() == 1 {
                break;
            }
            self.remove_series(at);
        }
    }

    /// ¿Es una fila nueva, o una que tenía algo y se ha vaciado? Un hueco del original se queda.
    fn emptied(&self, row: usize) -> bool {
        self.rows[row].is_none_or(|from| {
            let filled = |o: &Origin| o.cells.get(from).is_some_and(|c| !c.is_empty());
            self.original.iter().any(filled)
        })
    }

    fn point(&self, column: &Column, row: usize) -> Point {
        if let Some(point) = self.kept(column, row) {
            return point.clone();
        }
        let typed = &column.cells[row];
        let raw = match (column.role, self.dates) {
            (Role::Label, Some(old)) => dates::read(typed, old)
                .map(|n| n.to_string())
                .unwrap_or_else(|| typed.clone()),
            (Role::Label, None) => typed.clone(),
            _ => self
                .value(column, typed)
                .map_or(String::new(), |n| n.to_string()),
        };
        // El formato propio de un punto sigue en su sitio aunque cambie el número.
        let format = column
            .source
            .zip(self.rows[row])
            .and_then(|(c, r)| self.original[c].points.get(r)?.format.clone())
            .or_else(|| self.usual(column));
        Point { raw, format }
    }

    /// El formato de un punto nuevo, cuando cada punto de la serie lleva el suyo.
    fn usual(&self, column: &Column) -> Option<String> {
        let mut alike = self.original.iter().filter(|o| o.role == column.role);
        let origin = match column.source {
            Some(i) => &self.original[i],
            None => alike.next_back()?,
        };
        let mut filled = origin.points.iter().filter(|p| !p.raw.is_empty());
        let format = filled.clone().next_back()?.format.clone();
        format.filter(|_| filled.all(|p| p.format.is_some()))
    }

    fn points(&self, column: &Column) -> Vec<Point> {
        (0..self.rows.len())
            .map(|r| self.point(column, r))
            .collect()
    }

    /// Las etiquetas que se van a guardar: ninguna si no las había y nadie ha escrito.
    fn has_labels(&self) -> bool {
        self.columns.iter().any(|c| {
            c.role == Role::Label && (c.source.is_some() || c.cells.iter().any(|c| !c.is_empty()))
        })
    }

    fn stored(&self) -> impl Iterator<Item = &Column> {
        let labels = self.has_labels();
        self.columns
            .iter()
            .filter(move |c| c.role != Role::Label || labels)
    }

    /// Lo que hay que escribir en la hoja de datos.
    pub fn plan(&self, elsewhere: bool) -> Plan {
        let value = |column: &Column, raw: String| {
            let numeric = column.role != Role::Label || self.dates.is_some();
            if raw.is_empty() {
                Value::Blank
            } else if raw.trim().parse::<f64>().is_ok_and(f64::is_finite) && numeric {
                Value::Number(raw.trim().into())
            } else if column.role == Role::Label {
                Value::Text(raw)
            } else {
                Value::Blank
            }
        };
        let columns: Vec<Sheet> = self
            .stored()
            .map(|column| {
                let origin = column.source.map(|i| &self.original[i]);
                let head = (column.role == Role::Value
                    && (self.fresh || origin.is_none_or(|o| o.name_ref.is_some())))
                .then(|| Put {
                    value: if column.name.is_empty() {
                        Value::Blank
                    } else {
                        Value::Text(column.name.clone())
                    },
                    from: column
                        .source
                        .filter(|i| self.original[*i].name == column.name)
                        .map(|i| (i, None)),
                });
                let cells = (0..self.rows.len())
                    .map(|row| Put {
                        value: value(column, self.point(column, row).raw),
                        from: column
                            .source
                            .zip(self.rows[row])
                            .filter(|_| self.kept(column, row).is_some())
                            .map(|(c, r)| (c, Some(r))),
                    })
                    .collect();
                Sheet { head, cells }
            })
            .collect();
        Plan {
            labels: self.stored().filter(|c| c.role == Role::Label).count(),
            columns,
            old_labels: self
                .original
                .iter()
                .filter(|o| o.role == Role::Label)
                .count(),
            old: self
                .original
                .iter()
                .map(|o| Old {
                    name: o.name_ref.clone(),
                    data: o.data_ref.clone(),
                    part: o.part,
                })
                .collect(),
            old_rows: self.original_rows,
            elsewhere,
        }
    }
}

/// Los datos de una columna, como `c:numRef` o `c:strRef`.
fn stored(p: &str, points: &[Point], formula: Option<&str>, format: Option<&str>) -> String {
    let numeric = format.is_some();
    let mut body = String::new();
    if let Some(format) = format {
        body.push_str(&format!(
            "<{p}formatCode>{}</{p}formatCode>",
            escape(format)
        ));
    }
    body.push_str(&format!("<{p}ptCount val=\"{}\"/>", points.len()));
    for (i, point) in points.iter().enumerate() {
        if point.raw.is_empty() {
            continue;
        }
        let own = point.format.as_ref().filter(|_| numeric);
        let own = own.map(|f| format!(" formatCode=\"{}\"", escape(f)));
        body.push_str(&format!(
            "<{p}pt idx=\"{i}\"{}><{p}v>{}</{p}v></{p}pt>",
            own.unwrap_or_default(),
            escape(&point.raw)
        ));
    }
    let kind = if numeric { "num" } else { "str" };
    match formula {
        Some(f) => format!(
            "<{p}{kind}Ref><{p}f>{}</{p}f><{p}{kind}Cache>{body}</{p}{kind}Cache></{p}{kind}Ref>",
            escape(f)
        ),
        None => format!("<{p}{kind}Lit>{body}</{p}{kind}Lit>"),
    }
}

fn levels(p: &str, columns: &[Vec<Point>], rows: usize, formula: Option<&str>) -> String {
    let mut body = format!("<{p}ptCount val=\"{rows}\"/>");
    for points in columns.iter().rev() {
        body.push_str(&format!("<{p}lvl>"));
        for (i, point) in points.iter().enumerate().filter(|(_, p)| !p.raw.is_empty()) {
            body.push_str(&format!(
                "<{p}pt idx=\"{i}\"><{p}v>{}</{p}v></{p}pt>",
                escape(&point.raw)
            ));
        }
        body.push_str(&format!("</{p}lvl>"));
    }
    let f = escape(formula.unwrap_or_default());
    format!(
        "<{p}multiLvlStrRef><{p}f>{f}</{p}f><{p}multiLvlStrCache>{body}</{p}multiLvlStrCache></{p}multiLvlStrRef>"
    )
}

/// ¿Hay algo que impida escribir los datos en sus celdas de siempre? Una serie oculta con el
/// filtro de PowerPoint usa celdas que aquí no se ven.
pub fn hidden(raw: &str) -> bool {
    raw.contains("filteredSeries") || raw.contains("fullRef") || raw.contains("formulaRef")
}

/// El XML del gráfico con los datos nuevos. `placed` son las fórmulas de cada columna guardada.
pub fn write(raw: &str, grid: &Grid, placed: &[Placed]) -> Option<String> {
    let doc = Document::parse(raw).ok()?;
    let root = doc.root_element();
    let p = prefix(raw, root);
    let list = series(root);
    let mut patch = Patch::new(raw);
    let columns: Vec<(&Column, Option<&Placed>)> = grid
        .stored()
        .enumerate()
        .map(|(i, c)| (c, placed.get(i)))
        .collect();
    let rows = grid.rows.len();
    let moved =
        grid.rows.iter().enumerate().any(|(i, r)| *r != Some(i)) || rows != grid.original_rows;
    let place: HashMap<usize, usize> = grid
        .rows
        .iter()
        .enumerate()
        .filter_map(|(new, old)| Some(((*old)?, new)))
        .collect();

    let format_of = |node: Option<Node>| {
        node.and_then(cache)
            .and_then(|c| child(c, "formatCode"))
            .map(text)
    };
    // ¿Sigue igual una columna, en el gráfico y en la hoja?
    let same = |column: &Column, placed: Option<&Placed>| {
        !moved
            && column.source.is_some_and(|i| {
                grid.original[i].cells == column.cells
                    && placed.is_none_or(|p| {
                        super::workbook::same(grid.original[i].data_ref.as_deref(), &p.data)
                    })
            })
    };

    let labels: Vec<_> = columns
        .iter()
        .filter(|(c, _)| c.role == Role::Label)
        .collect();
    let labels_same = labels.is_empty() || labels.iter().all(|(c, placed)| same(c, *placed));
    let label_xml = |format: Option<String>| {
        let formula = labels
            .first()
            .and_then(|(_, p)| *p)
            .map(|p| p.data.as_str());
        let points: Vec<Vec<Point>> = labels.iter().map(|(c, _)| grid.points(c)).collect();
        if points.len() > 1 {
            return levels(p, &points, rows, formula);
        }
        let numeric = points[0]
            .iter()
            .all(|p| p.raw.is_empty() || p.raw.trim().parse::<f64>().is_ok_and(f64::is_finite));
        // Los números escritos como texto siguen siéndolo, y las fechas, fechas.
        let format = format.filter(|_| numeric);
        stored(p, &points[0], formula, format.as_deref())
    };

    let mut removed = vec![];
    for (i, s) in list.iter().enumerate() {
        let mine: Vec<_> = columns
            .iter()
            .filter(|(c, _)| c.series == Some(i) && c.source.is_some())
            .collect();
        let Some((value, value_at)) = mine.iter().find(|(c, _)| c.role == Role::Value) else {
            removed.push(i);
            patch.remove(*s);
            continue;
        };
        rename(&mut patch, p, *s, value, *value_at, grid);
        // Una serie que no tenía categorías propias toma las de las demás.
        let own = child(*s, "cat").is_some() || labels.iter().any(|(c, _)| c.source.is_none());
        if !labels_same && own {
            let name = "cat";
            let format = format_of(child(*s, name));
            let xml = format!("<{p}{name}>{}</{p}{name}>", label_xml(format));
            patch.put(*s, name, &SERIES, &xml);
        }
        let shared = columns
            .iter()
            .find(|(c, _)| c.role == Role::X && c.series.is_none());
        for (column, at) in mine.iter().copied().chain(shared) {
            let name = match column.role {
                Role::Label => continue,
                Role::X => "xVal",
                Role::Size => "bubbleSize",
                Role::Value if child(*s, "yVal").is_some() => "yVal",
                Role::Value => "val",
            };
            if same(column, *at) {
                continue;
            }
            let old = child(*s, name);
            if old.is_none() && column.cells.iter().all(|c| c.trim().is_empty()) {
                continue;
            }
            // Un eje horizontal de palabras sigue siendo de palabras.
            let words = column.role == Role::X
                && old
                    .and_then(cache)
                    .is_some_and(|c| c.tag_name().name().starts_with("str"))
                && column
                    .source
                    .is_some_and(|i| grid.original[i].cells == column.cells);
            let format = (!words).then(|| format_of(old).unwrap_or("General".into()));
            let formula = at.map(|p| p.data.as_str());
            let data = stored(p, &grid.points(column), formula, format.as_deref());
            let xml = format!("<{p}{name}>{data}</{p}{name}>");
            patch.put(*s, name, &SERIES, &xml);
        }
        if moved {
            move_points(&mut patch, *s, &place);
        }
    }

    // Las series nuevas toman el aspecto de la última.
    let last = *list.last()?;
    let top = |name| {
        list.iter()
            .filter_map(|s| val(*s, name)?.parse::<u32>().ok())
            .max()
            .unwrap_or(0)
    };
    let (mut idx, mut order) = (top("idx"), top("order"));
    let mut added = String::new();
    for (column, at) in columns
        .iter()
        .filter(|(c, _)| c.role == Role::Value && c.source.is_none())
    {
        idx += 1;
        order += 1;
        let formula = |at: Option<&Placed>| at.map(|p| p.data.clone());
        let format = format_of(child(last, "val").or(child(last, "yVal")));
        let format = format.unwrap_or("General".into());
        let data = stored(
            p,
            &grid.points(column),
            formula(*at).as_deref(),
            Some(&format),
        );
        let x = columns
            .iter()
            .find(|(c, _)| c.role == Role::X && (c.series == column.series || c.series.is_none()));
        let (xs, tag) = match x {
            Some((x, at)) => {
                let data = stored(p, &grid.points(x), formula(*at).as_deref(), Some("General"));
                (format!("<{p}xVal>{data}</{p}xVal>"), "yVal")
            }
            None if labels.is_empty() => (String::new(), "val"),
            None => {
                let format = format_of(list.iter().find_map(|s| child(*s, "cat")));
                (format!("<{p}cat>{}</{p}cat>", label_xml(format)), "val")
            }
        };
        let look = |name: &str| child(last, name).map_or("", |n| &raw[n.range()]);
        let paint = child(last, "spPr").map(|n| next_accent(&raw[n.range()], idx));
        let marker = child(last, "marker").map(|n| next_accent(&raw[n.range()], idx));
        added.push_str(&format!(
            "<{p}ser><{p}idx val=\"{idx}\"/><{p}order val=\"{order}\"/><{p}tx>{}</{p}tx>{}{}{}{xs}<{p}{tag}>{data}</{p}{tag}>{}</{p}ser>",
            title(p, &column.name, at.map(|p| p.name.as_str())),
            paint.unwrap_or_default(),
            look("invertIfNegative"),
            marker.unwrap_or_default(),
            look("smooth"),
        ));
    }
    if !added.is_empty() {
        let end = last.range().end;
        patch.replace(end..end, added);
    }
    if !removed.is_empty()
        && let Some(legend) = path(root, &["chart", "legend"])
    {
        for entry in all(legend, "legendEntry") {
            let Some(at) = child(entry, "idx") else {
                continue;
            };
            let Some(old) = at.attribute("val").and_then(|v| v.parse::<usize>().ok()) else {
                continue;
            };
            let before = removed.iter().filter(|r| **r < old).count();
            if removed.contains(&old) {
                patch.remove(entry);
            } else if before > 0 {
                patch.attr(at, "val", Some(&(old - before).to_string()));
            }
        }
    }
    // Un grupo que se queda sin series no es válido.
    for group in path(root, &["chart", "plotArea"])
        .into_iter()
        .flat_map(elements)
        .filter(|g| g.tag_name().name().ends_with("Chart"))
    {
        let mine: Vec<Node> = all(group, "ser").collect();
        let gone = |s: &Node| {
            list.iter()
                .position(|l| l == s)
                .is_some_and(|i| removed.contains(&i))
        };
        let keeps_new = mine.contains(&last)
            && columns
                .iter()
                .any(|(c, _)| c.role == Role::Value && c.source.is_none());
        if !mine.is_empty() && mine.iter().all(gone) && !keeps_new && removed.len() < list.len() {
            patch.remove(group);
            drop_axes(&mut patch, group);
        }
    }
    let out = patch.finish();
    Document::parse(&out).is_ok().then_some(out)
}

/// Los ejes que solo usaba un grupo se van con él.
fn drop_axes(patch: &mut Patch, group: Node) {
    let Some(area) = group.parent() else { return };
    let used = |id: Option<&str>| {
        elements(area)
            .filter(|g| *g != group && g.tag_name().name().ends_with("Chart"))
            .flat_map(|g| all(g, "axId"))
            .any(|a| a.attribute("val") == id)
    };
    for axis in elements(area).filter(|a| a.tag_name().name().ends_with("Ax")) {
        if !used(val(axis, "axId")) {
            patch.remove(axis);
        }
    }
}

fn title(p: &str, name: &str, formula: Option<&str>) -> String {
    let name = escape(name);
    match formula {
        Some(f) => format!(
            "<{p}strRef><{p}f>{}</{p}f><{p}strCache><{p}ptCount val=\"1\"/><{p}pt idx=\"0\"><{p}v>{name}</{p}v></{p}pt></{p}strCache></{p}strRef>",
            escape(f)
        ),
        None => format!("<{p}v>{name}</{p}v>"),
    }
}

fn rename(
    patch: &mut Patch,
    p: &str,
    series: Node,
    column: &Column,
    placed: Option<&Placed>,
    grid: &Grid,
) {
    let Some(origin) = column.source.map(|i| &grid.original[i]) else {
        return;
    };
    let formula = placed
        .filter(|_| origin.name_ref.is_some() || grid.fresh && !column.name.is_empty())
        .map(|p| p.name.as_str());
    let same_place = formula.is_none_or(|f| super::workbook::same(origin.name_ref.as_deref(), f));
    if origin.name == column.name && same_place {
        return;
    }
    if column.name.is_empty() && origin.name_ref.is_none() {
        if let Some(tx) = child(series, "tx") {
            patch.remove(tx);
        }
        return;
    }
    let xml = format!("<{p}tx>{}</{p}tx>", title(p, &column.name, formula));
    patch.put(series, "tx", &SERIES, &xml);
}

/// El aspecto propio de un punto se va con su fila.
fn move_points(patch: &mut Patch, series: Node, place: &HashMap<usize, usize>) {
    let own = all(series, "dPt").chain(
        child(series, "dLbls")
            .into_iter()
            .flat_map(|d| all(d, "dLbl")),
    );
    for point in own {
        let Some(at) = child(point, "idx") else {
            continue;
        };
        let old = at.attribute("val").and_then(|v| v.parse::<usize>().ok());
        match old.and_then(|o| place.get(&o)) {
            Some(new) if Some(*new) != old => patch.attr(at, "val", Some(&new.to_string())),
            Some(_) => {}
            None => patch.remove(point),
        }
    }
}

/// El aspecto de una serie para la siguiente: el énfasis del tema que le toca. Un color fijo se
/// repetiría, así que se deja el que ponga el gráfico.
fn next_accent(xml: &str, idx: u32) -> String {
    if xml.contains("srgbClr") || xml.contains("blip") {
        return String::new();
    }
    let mut out = xml.to_owned();
    for i in 1..=6 {
        out = out.replace(&format!("\"accent{i}\""), "\"accent#\"");
    }
    out.replace("\"accent#\"", &format!("\"accent{}\"", idx % 6 + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_people_write_them() {
        for (typed, want) in [
            ("1,5", Some(1.5)),
            ("1.5", Some(1.5)),
            ("1.234", Some(1234.0)),
            ("1.234.567,8", Some(1_234_567.8)),
            ("0.125", Some(0.125)),
            ("25 %", Some(0.25)),
            ("−3 €", Some(-3.0)),
            ("1e3", Some(1000.0)),
            ("doce", None),
            ("inf", None),
            ("1.2.3", None),
        ] {
            assert_eq!(parse(typed, ','), want, "{typed}");
        }
        assert_eq!(parse("1,234.5", '.'), Some(1234.5));
        assert_eq!(number("0.30000000000000004", ','), "0,3");
        assert_eq!(number("1234567", ','), "1234567");
        assert_eq!(number("1e-7", '.'), "0.0000001");
        assert_eq!(number("#N/A", '.'), "");
    }

    #[test]
    fn percentages_look_like_percentages() {
        let raw = concat!(
            r#"<c:chartSpace xmlns:c="c"><c:chart><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:val><c:numLit>"#,
            r#"<c:formatCode>0.0%</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>0.66700000000000115</c:v></c:pt>"#,
            r#"<c:pt idx="1"><c:v>1.2</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
        );
        let mut grid = read(raw, ',').unwrap();
        let at = grid
            .columns
            .iter()
            .position(|c| c.role == Role::Value)
            .unwrap();
        assert_eq!(grid.columns[at].cells, ["66,7%", "120%"]);
        for (typed, seen, stored) in [
            ("35", "35%", "0.35"),
            ("0,35", "35%", "0.35"),
            ("0,5%", "0,5%", "0.005"),
        ] {
            grid.columns[at].cells[1] = typed.into();
            assert_eq!(grid.point(&grid.columns[at], 1).raw, stored);
            grid.tidy(at, 1);
            assert_eq!(grid.columns[at].cells[1], seen);
            assert_eq!(grid.point(&grid.columns[at], 1).raw, stored);
        }
        // Lo que no se toca conserva todos sus decimales.
        assert_eq!(grid.point(&grid.columns[at], 0).raw, "0.66700000000000115");
    }
}
