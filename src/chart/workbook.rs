//! La hoja de datos de un gráfico: un libro de Excel dentro de la presentación. Se cambian solo las
//! celdas que cambian en el gráfico; fórmulas, formatos y las demás hojas quedan como estaban.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{Cursor, Read, Write},
};

use super::xml::{Document, Node, Patch, all, child, elements, escape, prefix, text};

const SHEET_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELS_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_NS: &str = "http://schemas.openxmlformats.org/package/2006";
/// Lo que se está dispuesto a descomprimir de una parte.
const MAX_PART: u64 = 256 * 1024 * 1024;
const MAX_COLS: usize = 16_384;
const MAX_ROWS: usize = 1_048_576;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Blank,
    Text(String),
    /// Un número tal como se escribe en el archivo.
    Number(String),
}

/// Lo que va en una celda. Si ya estaba en el libro, `from` dice dónde: columna de
/// [`Plan::old`] y fila de datos, o `None` para el encabezado.
#[derive(Clone, Debug)]
pub struct Put {
    pub value: Value,
    pub from: Option<(usize, Option<usize>)>,
}

/// Una columna de datos: su encabezado, si lo lleva, y sus celdas.
#[derive(Clone, Debug)]
pub struct Column {
    pub head: Option<Put>,
    pub cells: Vec<Put>,
}

/// Dónde estaba una columna: la fórmula de su encabezado y la de sus datos. Las etiquetas de
/// varios niveles comparten una fórmula, y `part` dice cuál es esta y de cuántas.
#[derive(Clone, Debug)]
pub struct Old {
    pub name: Option<String>,
    pub data: Option<String>,
    pub part: (usize, usize),
}

#[derive(Clone, Debug)]
pub struct Plan {
    /// Las primeras columnas que son etiquetas.
    pub labels: usize,
    pub columns: Vec<Column>,
    pub old_labels: usize,
    pub old: Vec<Old>,
    pub old_rows: usize,
    /// No se puede escribir donde estaba.
    pub elsewhere: bool,
}

/// Las fórmulas de una columna ya colocada.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub name: String,
    pub data: String,
}

type Cell = (usize, usize);

/// Una zona de una hoja, contada desde cero y con los dos extremos dentro.
#[derive(Clone, Debug, PartialEq)]
struct Area {
    sheet: String,
    from: Cell,
    to: Cell,
}

fn letters(mut col: usize) -> String {
    let mut out = vec![];
    loop {
        out.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn address((row, col): Cell) -> String {
    format!("{}{}", letters(col), row + 1)
}

fn cell(text: &str) -> Option<Cell> {
    let text = text.replace('$', "");
    let split = text.find(|c: char| c.is_ascii_digit())?;
    let (col, row) = text.split_at(split);
    if col.is_empty() || col.len() > 3 || !col.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let col = col.bytes().fold(0, |n, b| {
        n * 26 + usize::from(b.to_ascii_uppercase() - b'A') + 1
    });
    let row: usize = row.parse().ok()?;
    (row > 0 && row <= MAX_ROWS && col <= MAX_COLS).then(|| (row - 1, col - 1))
}

fn span(text: &str) -> Option<(Cell, Cell)> {
    let (from, to) = text.split_once(':').unwrap_or((text, text));
    let (a, b) = (cell(from)?, cell(to)?);
    Some(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))))
}

/// `Hoja1!$B$2:$B$5`. No se entienden nombres, varias zonas ni otros libros.
fn area(formula: &str) -> Option<Area> {
    let formula = formula.trim().trim_start_matches('=');
    let (sheet, cells) = formula.rsplit_once('!')?;
    let sheet = match sheet.strip_prefix('\'') {
        Some(rest) => rest.strip_suffix('\'')?.replace("''", "'"),
        None if sheet.contains([',', '(', '!', ':']) => return None,
        None => sheet.into(),
    };
    if sheet.contains('[') {
        return None;
    }
    let (from, to) = span(cells)?;
    Some(Area { sheet, from, to })
}

fn formula(sheet: &str, from: Cell, to: Cell) -> String {
    let abs = |(row, col): Cell| format!("${}${}", letters(col), row + 1);
    let plain = sheet.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !sheet.starts_with(|c: char| c.is_ascii_digit())
        && cell(sheet).is_none()
        && !sheet.is_empty();
    let sheet = if plain {
        sheet.to_owned()
    } else {
        format!("'{}'", sheet.replace('\'', "''"))
    };
    if from == to {
        format!("{sheet}!{}", abs(from))
    } else {
        format!("{sheet}!{}:{}", abs(from), abs(to))
    }
}

/// Dónde está cada columna de datos. En una hoja puede ir de arriba abajo o de lado a lado:
/// `line` es la columna (o la fila) de cada una y `head` y `start` sus posiciones a lo largo.
struct Layout {
    sheet: String,
    across: bool,
    lines: Vec<usize>,
    head: Option<usize>,
    start: usize,
}

impl Layout {
    fn cell(&self, line: usize, at: usize) -> Cell {
        if self.across { (line, at) } else { (at, line) }
    }

    /// La disposición de un gráfico tal como está, si es una tabla corriente.
    fn read(plan: &Plan) -> Option<Self> {
        if plan.old.is_empty() || plan.old_rows == 0 {
            return None;
        }
        let areas: Vec<(Area, Option<Area>)> = plan
            .old
            .iter()
            .map(|old| {
                let name = match &old.name {
                    Some(name) => Some(area(name)?),
                    None => None,
                };
                Some((area(old.data.as_deref()?)?, name))
            })
            .collect::<Option<_>>()?;
        let sheet = areas[0].0.sheet.clone();
        if areas.iter().any(|(data, name)| {
            data.sheet != sheet
                || name
                    .as_ref()
                    .is_some_and(|n| n.sheet != sheet || n.from != n.to)
        }) {
            return None;
        }
        // Con una sola fila de datos solo el encabezado dice en qué dirección va.
        let across = if plan.old_rows > 1 {
            let data = &areas[plan.old_labels.min(areas.len() - 1)].0;
            data.from.0 == data.to.0
        } else {
            areas
                .iter()
                .find_map(|(data, name)| name.as_ref().map(|n| n.from.0 == data.from.0))
                .unwrap_or(false)
        };
        let turn = |(row, col): Cell| if across { (col, row) } else { (row, col) };
        let mut lines = vec![];
        let (mut start, mut head) = (None, None);
        for ((data, name), old) in areas.iter().zip(&plan.old) {
            let (from, to) = (turn(data.from), turn(data.to));
            if to.0 + 1 - from.0 != plan.old_rows || to.1 + 1 - from.1 != old.part.1 {
                return None;
            }
            let line = from.1 + old.part.0;
            if lines.contains(&line) || *start.get_or_insert(from.0) != from.0 {
                return None;
            }
            if let Some(name) = name {
                let name = turn(name.from);
                if name.1 != line || name.0 >= from.0 || *head.get_or_insert(name.0) != name.0 {
                    return None;
                }
            }
            lines.push(line);
        }
        Some(Self {
            sheet,
            across,
            lines,
            head,
            start: start?,
        })
    }

    fn placed(&self, plan: &Plan) -> Vec<Placed> {
        let rows = plan.columns.first().map_or(1, |c| c.cells.len().max(1));
        self.lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let (first, last) = if i < plan.labels {
                    (self.lines[0], self.lines[plan.labels - 1])
                } else {
                    (*line, *line)
                };
                let head = self.cell(*line, self.head.unwrap_or(0));
                Placed {
                    name: formula(&self.sheet, head, head),
                    data: formula(
                        &self.sheet,
                        self.cell(first, self.start),
                        self.cell(last, self.start + rows - 1),
                    ),
                }
            })
            .collect()
    }

    fn fits(&self, rows: usize) -> bool {
        let (line, at) = (
            self.lines.iter().max().copied().unwrap_or(0),
            self.start + rows,
        );
        let (row, col) = self.cell(line, at);
        row < MAX_ROWS && col < MAX_COLS
    }
}

/// Un libro abierto, con las partes que se van a cambiar.
struct Book {
    bytes: Vec<u8>,
    changed: BTreeMap<String, String>,
    removed: BTreeSet<String>,
}

impl Book {
    fn read(&self, name: &str) -> Option<String> {
        if let Some(text) = self.changed.get(name) {
            return Some(text.clone());
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(&self.bytes)).ok()?;
        let real = zip
            .file_names()
            .filter_map(Result::ok)
            .find(|n| n.trim_start_matches('/').eq_ignore_ascii_case(name))?
            .into_owned();
        let mut out = vec![];
        zip.by_name(&real)
            .ok()?
            .take(MAX_PART + 1)
            .read_to_end(&mut out)
            .ok()?;
        if out.len() as u64 > MAX_PART {
            return None;
        }
        let text = String::from_utf8(out).ok()?;
        Some(text.trim_start_matches('\u{feff}').to_owned())
    }

    fn relations(&self, part: &str) -> Vec<(String, String, String)> {
        let Some(xml) = self.read(&rels(part)) else {
            return vec![];
        };
        let Ok(doc) = Document::parse(&xml) else {
            return vec![];
        };
        all(doc.root_element(), "Relationship")
            .filter(|r| r.attribute("TargetMode") != Some("External"))
            .filter_map(|r| {
                let kind = r.attribute("Type")?.rsplit('/').next()?;
                Some((
                    r.attribute("Id")?.to_owned(),
                    kind.to_owned(),
                    resolve(part, r.attribute("Target")?),
                ))
            })
            .collect()
    }

    /// Quita una parte y lo que la nombra desde `owner`.
    fn drop(&mut self, owner: &str, part: &str) -> Option<()> {
        let types = "[Content_Types].xml";
        let xml = self.read(types)?;
        let edited = {
            let doc = Document::parse(&xml).ok()?;
            let mut patch = Patch::new(&xml);
            all(doc.root_element(), "Override")
                .filter(|o| {
                    o.attribute("PartName")
                        .is_some_and(|n| n.trim_start_matches('/').eq_ignore_ascii_case(part))
                })
                .for_each(|o| patch.remove(o));
            patch.finish()
        };
        self.changed.insert(types.into(), edited);
        let name = rels(owner);
        let xml = self.read(&name)?;
        let edited = {
            let doc = Document::parse(&xml).ok()?;
            let mut patch = Patch::new(&xml);
            all(doc.root_element(), "Relationship")
                .filter(|r| {
                    r.attribute("Target")
                        .is_some_and(|t| resolve(owner, t).eq_ignore_ascii_case(part))
                })
                .for_each(|r| patch.remove(r));
            patch.finish()
        };
        self.changed.insert(name, edited);
        self.removed.insert(part.to_ascii_lowercase());
        self.removed.insert(rels(part).to_ascii_lowercase());
        Some(())
    }

    fn finish(self) -> Option<Vec<u8>> {
        let mut zip = zip::ZipArchive::new(Cursor::new(&self.bytes)).ok()?;
        let mut out = zip::ZipWriter::new(Cursor::new(vec![]));
        for i in 0..zip.len() {
            let file = zip.by_index_raw(i).ok()?;
            let name = file.name().ok()?.into_owned();
            let key = name.trim_start_matches('/');
            if self.removed.contains(&key.to_ascii_lowercase()) {
                continue;
            }
            match self
                .changed
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(key))
            {
                Some((_, text)) => {
                    drop(file);
                    out.start_file(name, options()).ok()?;
                    out.write_all(text.as_bytes()).ok()?;
                }
                None => out.raw_copy_file(file).ok()?,
            }
        }
        Some(out.finish().ok()?.into_inner())
    }
}

fn options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)
}

fn rels(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

fn resolve(part: &str, target: &str) -> String {
    if let Some(root) = target.strip_prefix('/') {
        return root.into();
    }
    let mut path: Vec<&str> = part.split('/').collect();
    path.pop();
    for step in target.split('/') {
        match step {
            ".." => {
                path.pop();
            }
            "." | "" => {}
            step => path.push(step),
        }
    }
    path.join("/")
}

/// Las celdas de una hoja. Una celda sin dirección va a continuación de la anterior.
struct Sheet<'a, 'i> {
    data: Node<'a, 'i>,
    rows: BTreeMap<usize, Node<'a, 'i>>,
    cells: BTreeMap<Cell, Node<'a, 'i>>,
}

impl<'a, 'i> Sheet<'a, 'i> {
    fn read(doc: &'a Document<'i>) -> Option<Self> {
        let data = child(doc.root_element(), "sheetData")?;
        let (mut rows, mut cells) = (BTreeMap::new(), BTreeMap::new());
        let mut row = 0;
        for r in all(data, "row") {
            row = r
                .attribute("r")
                .and_then(|r| r.parse().ok())
                .filter(|r| *r > 0)
                .unwrap_or(row + 1);
            rows.insert(row - 1, r);
            let mut col = 0;
            for c in all(r, "c") {
                col = c.attribute("r").and_then(cell).map_or(col, |(_, c)| c);
                cells.insert((row - 1, col), c);
                col += 1;
            }
        }
        Some(Self { data, rows, cells })
    }

    fn filled(&self, at: Cell) -> bool {
        self.cells.get(&at).is_some_and(|c| {
            child(*c, "f").is_some()
                || child(*c, "v").is_some_and(|v| !text(v).is_empty())
                || child(*c, "is").is_some()
        })
    }

    fn style(&self, at: Cell) -> Option<&'a str> {
        self.cells.get(&at)?.attribute("s")
    }
}

/// Lo que se escribe en una celda, sin su formato.
#[derive(Clone)]
enum Content {
    Value(Value),
    /// Lo mismo que hay en otra celda, sin su fórmula.
    Copy(Cell),
}

/// Pone en un libro los datos de `plan` y dice dónde han quedado.
pub fn update(bytes: &[u8], plan: &Plan) -> Option<(Vec<u8>, Vec<Placed>)> {
    let mut book = Book {
        bytes: bytes.to_vec(),
        changed: BTreeMap::new(),
        removed: BTreeSet::new(),
    };
    let main = book
        .relations("")
        .into_iter()
        .find(|(_, kind, _)| kind == "officeDocument")?
        .2;
    let xml = book.read(&main)?;
    let sheets: Vec<(String, String)> = {
        let doc = Document::parse(&xml).ok()?;
        let parts = book.relations(&main);
        all(child(doc.root_element(), "sheets")?, "sheet")
            .filter_map(|s| {
                let id = s.attributes().find(|a| a.name() == "id")?.value();
                let (_, _, part) = parts
                    .iter()
                    .find(|(i, kind, _)| i == id && kind == "worksheet")?;
                Some((s.attribute("name")?.to_owned(), part.clone()))
            })
            .collect()
    };
    let old =
        Layout::read(plan).filter(|l| sheets.iter().any(|(n, _)| n.eq_ignore_ascii_case(&l.sheet)));
    let named = plan
        .old
        .iter()
        .find_map(|o| area(o.data.as_deref()?))
        .map(|a| a.sheet);
    let named = old.as_ref().map(|l| l.sheet.clone()).or(named);
    let (sheet, part) = sheets
        .iter()
        .find(|(n, _)| {
            named
                .as_ref()
                .is_some_and(|s| s.to_lowercase() == n.to_lowercase())
        })
        .or(sheets.first())?
        .clone();

    let source = book.read(&part)?;
    let doc = Document::parse(&source).ok()?;
    let cells = Sheet::read(&doc)?;
    let rows = plan.columns.iter().map(|c| c.cells.len()).max()?.max(1);

    let same = old
        .as_ref()
        .filter(|_| !plan.elsewhere)
        .and_then(|old| in_place(plan, old, rows, &cells));
    let new = match same {
        Some(new) => new,
        None => {
            let free = cells.cells.keys().map(|c| c.1 + 2).max().unwrap_or(0);
            Layout {
                sheet,
                across: false,
                lines: (free..free + plan.columns.len()).collect(),
                head: Some(0),
                start: 1,
            }
        }
    };
    if !new.fits(rows) {
        return None;
    }

    // Lo que cambia de sitio se copia de donde estaba.
    let mut writes: BTreeMap<Cell, (Content, Option<String>)> = BTreeMap::new();
    let locate = |from: Option<(usize, Option<usize>)>| {
        let (column, row) = from?;
        let old = old.as_ref()?;
        let at = match row {
            Some(row) => old.start + row,
            None => old.head?,
        };
        Some(old.cell(*old.lines.get(column)?, at))
    };
    let mut used = BTreeSet::new();
    for (column, line) in plan.columns.iter().zip(&new.lines) {
        let head = new.head.zip(column.head.as_ref());
        let body = column.cells.iter().enumerate();
        for (at, put) in head
            .into_iter()
            .chain(body.map(|(i, put)| (new.start + i, put)))
        {
            let to = new.cell(*line, at);
            used.insert(to);
            let from = locate(put.from);
            if from == Some(to) {
                continue;
            }
            let before = (at > new.start).then(|| new.cell(*line, at - 1));
            let beside = (*line > 0).then(|| new.cell(line - 1, at));
            let style = [Some(to), from, before, beside]
                .into_iter()
                .flatten()
                .find_map(|at| cells.style(at).map(str::to_owned))
                .or_else(|| {
                    // Una fila añadida lleva el formato de la última que había.
                    let old = old.as_ref().filter(|_| at >= new.start)?;
                    let last = old.start + plan.old_rows - 1;
                    cells.style(old.cell(*line, last)).map(str::to_owned)
                });
            let write = match from.filter(|f| cells.filled(*f)) {
                Some(from) => Content::Copy(from),
                None => Content::Value(put.value.clone()),
            };
            writes.insert(to, (write, style));
        }
    }
    if let Some(old) = old
        .as_ref()
        .filter(|o| o.lines.first() == new.lines.first() && o.start == new.start)
        .filter(|o| o.across == new.across)
    {
        for line in &old.lines {
            let ats = (old.start..old.start + plan.old_rows).chain(old.head);
            for at in ats.map(|at| old.cell(*line, at)) {
                // El encabezado de una columna que sigue sin tenerlo en el plan no se toca.
                let kept =
                    new.lines.contains(line) && old.head.is_some_and(|h| old.cell(*line, h) == at);
                if !used.contains(&at) && !kept && cells.filled(at) {
                    let style = cells.style(at).map(str::to_owned);
                    writes.insert(at, (Content::Value(Value::Blank), style));
                }
            }
        }
    }

    let mut formulas = false;
    let mut patch = Patch::new(&source);
    write(&mut patch, &source, &cells, &writes, &mut formulas);
    if let Some(size) = child(doc.root_element(), "dimension") {
        patch.remove(size);
    }
    tables(
        &mut book, &part, &doc, &cells, &mut patch, plan, &old, &new, &writes,
    )?;
    let edited = patch.finish();
    let has_formulas = doc
        .descendants()
        .any(|n| n.is_element() && n.tag_name().name() == "f");
    Document::parse(&edited).ok()?;
    drop(cells);
    book.changed.insert(part.clone(), edited);
    if formulas
        && let Some((_, _, chain)) = book
            .relations(&main)
            .into_iter()
            .find(|(_, kind, _)| kind == "calcChain")
    {
        book.drop(&main, &chain)?;
    }
    if has_formulas {
        // Las fórmulas que dependen de lo cambiado se calculan al abrirlo.
        let doc = Document::parse(&xml).ok()?;
        let mut patch = Patch::new(&xml);
        if let Some(calc) = child(doc.root_element(), "calcPr") {
            patch.attr(calc, "fullCalcOnLoad", Some("1"));
            book.changed.insert(main, patch.finish());
        }
    }
    let placed = new.placed(plan);
    Some((book.finish()?, placed))
}

/// Las mismas celdas de antes, y las de al lado si hacen falta y están libres.
fn in_place(plan: &Plan, old: &Layout, rows: usize, cells: &Sheet) -> Option<Layout> {
    if plan.labels != plan.old_labels || old.lines.len() != plan.old.len() {
        return None;
    }
    let (labels, values) = old.lines.split_at(plan.old_labels);
    let wanted = plan.columns.len() - plan.labels;
    let mut lines = labels.to_vec();
    lines.extend(values.iter().take(wanted));
    let mut next = old.lines.iter().max()? + 1;
    while lines.len() < plan.columns.len() {
        lines.push(next);
        next += 1;
    }
    let new = Layout {
        sheet: old.sheet.clone(),
        across: old.across,
        lines,
        head: old.head,
        start: old.start,
    };
    if new.head.is_none() && plan.columns.iter().any(|c| c.head.is_some()) {
        return None;
    }
    let owned = |line: usize, at: usize| {
        old.lines.contains(&line)
            && (at >= old.start && at < old.start + plan.old_rows || Some(at) == old.head)
    };
    for line in &new.lines {
        for at in (new.start..new.start + rows).chain(new.head) {
            if !owned(*line, at) && cells.filled(new.cell(*line, at)) {
                return None;
            }
        }
    }
    Some(new)
}

fn write(
    patch: &mut Patch,
    source: &str,
    sheet: &Sheet,
    writes: &BTreeMap<Cell, (Content, Option<String>)>,
    formulas: &mut bool,
) {
    let p = prefix(source, sheet.data);
    // Al quitar la celda principal de una fórmula compartida o de matriz, las demás se quedan
    // con su último valor.
    let (mut shared, mut arrays) = (BTreeSet::new(), vec![]);
    let written = |at: &Cell| writes.contains_key(at);
    for (at, c) in &sheet.cells {
        let Some(f) = child(*c, "f") else { continue };
        if written(at) {
            *formulas = true;
            if f.attribute("t") == Some("shared") && f.attribute("ref").is_some() {
                shared.extend(f.attribute("si"));
            }
        }
        if matches!(f.attribute("t"), Some("array" | "dataTable"))
            && let Some((from, to)) = f.attribute("ref").and_then(span)
            && writes
                .keys()
                .any(|(r, c)| (from.0..=to.0).contains(r) && (from.1..=to.1).contains(c))
        {
            arrays.push(*at);
        }
    }
    for (at, c) in &sheet.cells {
        if let Some(f) = child(*c, "f")
            && !written(at)
            && (arrays.contains(at) || f.attribute("si").is_some_and(|si| shared.contains(si)))
        {
            *formulas = true;
            patch.remove(f);
        }
    }

    let mut rows: BTreeMap<usize, Vec<(Cell, String)>> = BTreeMap::new();
    for (at, (what, style)) in writes {
        let (mut kind, mut body) = (String::new(), String::new());
        match what {
            Content::Value(Value::Blank) => {}
            Content::Value(Value::Number(n)) => body = format!("<{p}v>{}</{p}v>", escape(n)),
            Content::Value(Value::Text(t)) => {
                kind = " t=\"inlineStr\"".into();
                // En una celda caben 32.767 caracteres.
                let t: String = t.chars().take(32_767).collect();
                body = format!(
                    "<{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is>",
                    escape(&t)
                );
            }
            Content::Copy(from) => {
                let c = sheet.cells[from];
                if let Some(t) = c.attribute("t") {
                    kind = format!(" t=\"{}\"", escape(t));
                }
                body = elements(c)
                    .filter(|n| matches!(n.tag_name().name(), "v" | "is"))
                    .map(|n| &source[n.range()])
                    .collect();
            }
        }
        if body.is_empty() && !sheet.cells.contains_key(at) {
            continue;
        }
        let style = style
            .as_ref()
            .map(|s| format!(" s=\"{}\"", escape(s)))
            .unwrap_or_default();
        let xml = format!("<{p}c r=\"{}\"{style}{kind}>{body}</{p}c>", address(*at));
        rows.entry(at.0).or_default().push((*at, xml));
    }
    for (row, new) in rows {
        let Some(node) = sheet.rows.get(&row) else {
            let cells: String = new.into_iter().map(|(_, xml)| xml).collect();
            let xml = format!("<{p}row r=\"{}\">{cells}</{p}row>", row + 1);
            match sheet.rows.range(row..).next() {
                Some((_, next)) => patch.before(*next, xml),
                None => patch.append(sheet.data, &xml),
            }
            continue;
        };
        patch.attr(*node, "spans", None);
        for (at, xml) in new {
            match sheet.cells.get(&at) {
                Some(old) => patch.swap(*old, xml),
                None => match sheet.cells.range(at..(row + 1, 0)).next() {
                    Some((_, next)) => patch.before(*next, xml),
                    None => patch.append(*node, &xml),
                },
            }
        }
    }
}

/// Las tablas de Excel que cubren los datos crecen o encogen con ellos. Excel exige que los
/// nombres de sus columnas sean los encabezados: si ya no pueden serlo, la tabla se quita y las
/// celdas se quedan.
#[allow(clippy::too_many_arguments)]
fn tables(
    book: &mut Book,
    part: &str,
    doc: &Document,
    cells: &Sheet,
    patch: &mut Patch,
    plan: &Plan,
    old: &Option<Layout>,
    new: &Layout,
    writes: &BTreeMap<Cell, (Content, Option<String>)>,
) -> Option<()> {
    let strings = shared_strings(book);
    let heading = |at: Cell| -> Option<String> {
        let read = |c: &Node| -> Option<String> {
            match c.attribute("t") {
                Some("s") => strings.get(text(child(*c, "v")?).trim().parse::<usize>().ok()?),
                _ => None,
            }
            .cloned()
            .or_else(|| {
                matches!(c.attribute("t"), Some("inlineStr" | "str"))
                    .then(|| child(*c, "is").or(child(*c, "v")).map(text))
                    .flatten()
            })
        };
        match writes.get(&at) {
            Some((Content::Value(Value::Text(t)), _)) => Some(t.clone()),
            Some((Content::Value(_), _)) => None,
            Some((Content::Copy(from), _)) => read(cells.cells.get(from)?),
            None => read(cells.cells.get(&at)?),
        }
    };
    let bounds = |l: &Layout, rows: usize| {
        let (low, high) = (*l.lines.iter().min()?, *l.lines.iter().max()?);
        let first = l.head.unwrap_or(l.start);
        Some((l.cell(low, first), l.cell(high, l.start + rows - 1)))
    };
    for (id, _, table) in book
        .relations(part)
        .into_iter()
        .filter(|(_, kind, _)| kind == "table")
    {
        let xml = book.read(&table)?;
        let edited = {
            let tdoc = Document::parse(&xml).ok()?;
            let root = tdoc.root_element();
            let (from, to) = root.attribute("ref").and_then(span)?;
            let inside =
                |(r, c): Cell| (from.0..=to.0).contains(&r) && (from.1..=to.1).contains(&c);
            if !writes.keys().any(|at| inside(*at)) {
                let grows = old
                    .as_ref()
                    .and_then(|o| bounds(o, plan.old_rows))
                    .is_some_and(|b| b == (from, to));
                if !grows || writes.is_empty() {
                    continue;
                }
            }
            table_xml(
                &xml,
                root,
                (from, to),
                old.as_ref().and_then(|o| bounds(o, plan.old_rows)),
                bounds(new, plan.columns.first()?.cells.len().max(1)),
                &heading,
            )
        };
        match edited {
            Some(edited) => {
                book.changed.insert(table, edited);
            }
            None => {
                let parts = child(doc.root_element(), "tableParts")?;
                let many = all(parts, "tablePart").count();
                if many <= 1 {
                    patch.remove(parts);
                } else {
                    all(parts, "tablePart")
                        .filter(|t| t.attributes().any(|a| a.name() == "id" && a.value() == id))
                        .for_each(|t| patch.remove(t));
                    patch.attr(parts, "count", Some(&(many - 1).to_string()));
                }
                book.drop(part, &table)?;
            }
        }
    }
    Some(())
}

/// La tabla con su sitio y sus nombres nuevos, o `None` si ya no puede serlo.
fn table_xml(
    xml: &str,
    root: Node,
    (from, to): (Cell, Cell),
    old: Option<(Cell, Cell)>,
    new: Option<(Cell, Cell)>,
    heading: &dyn Fn(Cell) -> Option<String>,
) -> Option<String> {
    let (nfrom, nto) = if old == Some((from, to)) {
        new?
    } else {
        (from, to)
    };
    let columns = child(root, "tableColumns")?;
    let mut patch = Patch::new(xml);
    if root.attribute("headerRowCount") == Some("0") {
        return ((nfrom, nto) == (from, to)).then(|| xml.to_owned());
    }
    if (nfrom, nto) != (from, to) {
        if nfrom != from || nto.0 <= nfrom.0 {
            return None;
        }
        let place = format!("{}:{}", address(nfrom), address(nto));
        patch.attr(root, "ref", Some(&place));
        if let Some(filter) = child(root, "autoFilter") {
            if elements(filter).next().is_some() {
                return None;
            }
            patch.attr(filter, "ref", Some(&place));
        }
    }
    if let Some(sort) = child(root, "sortState") {
        patch.remove(sort);
    }
    let list: Vec<Node> = all(columns, "tableColumn").collect();
    let mut names = BTreeSet::new();
    let mut id = list
        .iter()
        .filter_map(|c| c.attribute("id")?.parse::<u32>().ok())
        .max()?;
    let p = prefix(xml, columns);
    for col in nfrom.1..=nto.1 {
        let name = heading((nfrom.0, col)).filter(|n| !n.is_empty() && n.len() <= 255)?;
        if !names.insert(name.to_lowercase()) {
            return None;
        }
        // En el atributo, los saltos de línea se escriben así.
        let coded = name.replace('\r', "_x000d_").replace('\n', "_x000a_");
        match list.get(col - nfrom.1) {
            Some(column) => {
                if column.attribute("name") != Some(&coded) {
                    patch.attr(*column, "name", Some(&coded));
                }
            }
            None => {
                id += 1;
                let xml = format!("<{p}tableColumn id=\"{id}\" name=\"{}\"/>", escape(&coded));
                patch.append(columns, &xml);
            }
        }
    }
    let count = nto.1 + 1 - nfrom.1;
    list.iter().skip(count).for_each(|c| patch.remove(*c));
    patch.attr(columns, "count", Some(&count.to_string()));
    Some(patch.finish())
}

fn shared_strings(book: &Book) -> Vec<String> {
    let read = || {
        let main = book
            .relations("")
            .into_iter()
            .find(|r| r.1 == "officeDocument")?
            .2;
        let part = book
            .relations(&main)
            .into_iter()
            .find(|r| r.1 == "sharedStrings")?
            .2;
        let xml = book.read(&part)?;
        let doc = Document::parse(&xml).ok()?;
        Some(
            all(doc.root_element(), "si")
                .map(|si| {
                    // Sin las guías de pronunciación.
                    si.descendants()
                        .filter(|n| n.is_element() && n.tag_name().name() == "t")
                        .filter(|n| !n.ancestors().any(|a| a.tag_name().name() == "rPh"))
                        .map(text)
                        .collect()
                })
                .collect(),
        )
    };
    read().unwrap_or_default()
}

/// Un libro nuevo con los datos de `plan`.
pub fn create(plan: &Plan) -> Option<(Vec<u8>, Vec<Placed>)> {
    let layout = Layout {
        sheet: "Sheet1".into(),
        across: false,
        lines: (0..plan.columns.len()).collect(),
        head: Some(0),
        start: 1,
    };
    let rows = plan.columns.iter().map(|c| c.cells.len()).max()?.max(1);
    if !layout.fits(rows) {
        return None;
    }
    let mut writes = HashMap::new();
    for (col, column) in plan.columns.iter().enumerate() {
        if let Some(head) = &column.head {
            writes.insert((0, col), &head.value);
        }
        for (row, put) in column.cells.iter().enumerate() {
            writes.insert((row + 1, col), &put.value);
        }
    }
    let mut data = String::new();
    for row in 0..=rows {
        data.push_str(&format!("<row r=\"{}\">", row + 1));
        for col in 0..plan.columns.len() {
            let at = address((row, col));
            match writes.get(&(row, col)) {
                Some(Value::Text(t)) => data.push_str(&format!(
                    "<c r=\"{at}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    escape(&t.chars().take(32_767).collect::<String>())
                )),
                Some(Value::Number(n)) => {
                    data.push_str(&format!("<c r=\"{at}\"><v>{}</v></c>", escape(n)));
                }
                _ => {}
            }
        }
        data.push_str("</row>");
    }
    let main = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                "<Types xmlns=\"{PACKAGE_NS}/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"{main}.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"{main}.worksheet+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"{main}.styles+xml\"/></Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "<Relationships xmlns=\"{PACKAGE_NS}/relationships\"><Relationship Id=\"rId1\" Type=\"{RELS_NS}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                "<workbook xmlns=\"{SHEET_NS}\" xmlns:r=\"{RELS_NS}\"><sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                "<Relationships xmlns=\"{PACKAGE_NS}/relationships\"><Relationship Id=\"rId1\" Type=\"{RELS_NS}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{RELS_NS}/styles\" Target=\"styles.xml\"/></Relationships>"
            ),
        ),
        (
            "xl/styles.xml",
            format!(
                "<styleSheet xmlns=\"{SHEET_NS}\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>"
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!("<worksheet xmlns=\"{SHEET_NS}\"><sheetData>{data}</sheetData></worksheet>"),
        ),
    ];
    let mut out = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, body) in parts {
        out.start_file(name, options()).ok()?;
        out.write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n")
            .ok()?;
        out.write_all(body.as_bytes()).ok()?;
    }
    Some((out.finish().ok()?.into_inner(), layout.placed(plan)))
}

/// ¿Dicen lo mismo dos fórmulas? `Hoja1!B2` y `Hoja1!$B$2` son la misma celda.
pub fn same(old: Option<&str>, new: &str) -> bool {
    old.is_some_and(|old| old == new || area(old).is_some_and(|a| area(new) == Some(a)))
}
