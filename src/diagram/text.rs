//! El texto de las formas de un diagrama: cuál es de cada elemento, y cambiarlo sin tocar lo demás.
use std::collections::HashMap;

use deckcraft_engine::model::{
    Shape, ShapeKind,
    text::{Paragraph, Run, RunKind, TextBody},
};

use super::{BREAK, Item};

/// Las formas del diagrama que llevan texto, en orden.
fn writings<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>) {
    for s in shapes {
        match &s.kind {
            ShapeKind::Group { children, .. } => writings(children, out),
            _ if s.text.is_some() => out.push(s),
            _ => {}
        }
    }
}

fn plain(body: &TextBody) -> Vec<String> {
    body.paragraphs.iter().map(line).collect()
}

fn line(p: &Paragraph) -> String {
    p.runs
        .iter()
        .map(|r| match r.kind {
            RunKind::Break => BREAK.to_string(),
            _ => r.text.clone(),
        })
        .collect()
}

/// Los párrafos que enseña una casilla.
fn lines(ids: &[String], items: &[Item]) -> Vec<String> {
    ids.iter()
        .filter_map(|id| items.iter().find(|i| i.id == *id))
        .flat_map(|i| i.text.split('\n').map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// La forma de cada casilla, que es la que lleva su texto: dos con el mismo van en orden.
pub(super) fn pair(shapes: &[Shape], boxes: &[Vec<String>], items: &[Item]) -> Vec<Option<usize>> {
    let mut all = vec![];
    writings(shapes, &mut all);
    let mut texts: Vec<Option<Vec<String>>> =
        all.iter().map(|s| s.text.as_ref().map(plain)).collect();
    boxes
        .iter()
        .map(|ids| {
            let text = Some(lines(ids, items));
            let at = texts.iter().position(|t| *t == text)?;
            texts[at] = None;
            Some(at)
        })
        .collect()
}

/// Los elementos con lo que se haya escrito directamente en las formas, si no coinciden. Las demás
/// casillas dicen cuál es la que ha cambiado.
pub fn typed(was: &Drawn) -> Option<Vec<Item>> {
    let mut all = vec![];
    writings(was.shapes, &mut all);
    let pairs = pair(was.shapes, was.boxes, was.items);
    let empty = |s: &&Shape| s.text.as_ref().is_none_or(TextBody::is_empty);
    let free: Vec<&Shape> = (0..all.len())
        .filter(|k| !pairs.contains(&Some(*k)))
        .map(|k| all[k])
        .collect();
    let lost: Vec<&Vec<String>> = was
        .boxes
        .iter()
        .zip(&pairs)
        .filter(|(_, at)| at.is_none())
        .map(|(b, _)| b)
        .collect();
    if lost.is_empty() {
        return None;
    }
    // Las formas vacías que sobran pueden ser solo un adorno.
    let free = if free.len() == lost.len() {
        free
    } else {
        free.into_iter().filter(|s| !empty(s)).collect()
    };
    if free.len() != lost.len() {
        return None;
    }
    let mut items = was.items.to_vec();
    for (ids, shape) in lost.iter().zip(free) {
        let now = plain(shape.text.as_ref()?);
        // Cada elemento con los párrafos que tenía; con uno solo, todos son suyos.
        let counts: Vec<usize> = match ids.len() {
            1 => vec![now.len()],
            _ => ids
                .iter()
                .map(|id| lines(std::slice::from_ref(id), was.items).len())
                .collect(),
        };
        if counts.iter().sum::<usize>() != now.len() {
            return None;
        }
        let mut rest = now.as_slice();
        for (id, count) in ids.iter().zip(counts) {
            let (own, next) = rest.split_at(count);
            rest = next;
            items.iter_mut().find(|i| i.id == *id)?.text = own.join("\n");
        }
    }
    Some(items)
}

/// El tamaño de la primera letra de una forma.
fn size(shapes: &[Shape], at: Option<usize>) -> Option<f64> {
    let mut all = vec![];
    writings(shapes, &mut all);
    let body = all.get(at?)?.text.as_ref()?;
    body.paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .find_map(|r| r.props.size)
}

fn children(s: &Shape) -> &[Shape] {
    match &s.kind {
        ShapeKind::Group { children, .. } => children,
        _ => &[],
    }
}

/// ¿Están las mismas formas en los mismos sitios?
fn alike(a: &[Shape], b: &[Shape], slack: f64) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| match (a.xfrm, b.xfrm) {
            (Some(x), Some(y)) => [x.x - y.x, x.y - y.y, x.w - y.w, x.h - y.h]
                .iter()
                .all(|d| d.abs() <= slack),
            (x, y) => x.is_none() == y.is_none(),
        })
}

/// El dibujo que trae el archivo, con los elementos y lo que enseña cada casilla.
pub struct Drawn<'a> {
    pub shapes: &'a [Shape],
    pub items: &'a [Item],
    pub boxes: &'a [Vec<String>],
}

impl Drawn<'_> {
    /// Cuánto hay que cambiar la letra que da nuestro diseño, `before`, para que sea la del archivo.
    fn sizes(&self, before: &[Shape]) -> Vec<Option<f64>> {
        let mine = pair(self.shapes, self.boxes, self.items);
        let ours = pair(before, self.boxes, self.items);
        mine.iter()
            .zip(ours)
            .map(|(m, o)| Some(size(self.shapes, *m)? / size(before, o)?))
            .collect()
    }
}

/// El dibujo que había con los textos nuevos, si se puede conservar. `before` y `after` son los que
/// da el diseño antes y después: dicen si al cambiar el texto se mueve algo y cuánto cambia la letra.
pub fn keep(was: &Drawn, before: &Shape, after: &Shape, new: &[Item]) -> Option<Vec<Shape>> {
    let (old, boxes) = (was.items, was.boxes);
    let (then, now) = (children(before), children(after));
    let side = before.xfrm.map_or(100.0, |x| x.w.max(x.h));
    if !alike(then, now, side * 0.005) && alike(was.shapes, then, side * 0.03) {
        // El diseño lo recoloca y sabemos hacerlo como PowerPoint.
        return None;
    }
    let mine = pair(was.shapes, boxes, old);
    let changed = |ids: &[String]| lines(ids, old) != lines(ids, new);
    if boxes
        .iter()
        .zip(&mine)
        .any(|(ids, at)| changed(ids) && at.is_none())
    {
        return None;
    }
    let (theirs, next) = (pair(then, boxes, old), pair(now, boxes, new));
    let mut shapes = was.shapes.to_vec();
    for (k, ids) in boxes.iter().enumerate() {
        let Some(at) = mine[k] else { continue };
        let scale = size(then, theirs[k])
            .zip(size(now, next[k]))
            .map_or(1.0, |(a, b)| b / a);
        let body = nth(&mut shapes, &mut at.clone())?.text.as_mut()?;
        if changed(ids) {
            rewrite(body, &lines(ids, new));
        }
        rescale(body, scale, f64::round);
    }
    Some(shapes)
}

/// Pone la letra de un dibujo nuevo en la proporción que tenía la del archivo con la nuestra.
pub fn fit(was: &Drawn, before: &Shape, after: &mut Shape, boxes: &[Vec<String>], items: &[Item]) {
    let scales = was.sizes(children(before));
    let level = |b: &[String], items: &[Item]| {
        let first = b.first()?;
        items.iter().find(|i| i.id == *first).map(|i| i.level)
    };
    // Para una casilla nueva, lo de las demás de su nivel.
    let usual = |at: Option<usize>| {
        let mut all: Vec<f64> = was
            .boxes
            .iter()
            .zip(&scales)
            .filter(|(b, _)| level(b, was.items) == at)
            .filter_map(|(_, s)| *s)
            .collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied()
    };
    let now = pair(children(after), boxes, items);
    let ShapeKind::Group { children, .. } = &mut after.kind else {
        return;
    };
    for (ids, at) in boxes.iter().zip(&now) {
        let Some(at) = at else { continue };
        let own = was
            .boxes
            .iter()
            .position(|b| b.iter().any(|i| ids.contains(i)))
            .and_then(|k| scales[k]);
        if let Some(body) = nth(children, &mut at.clone()).and_then(|s| s.text.as_mut()) {
            rescale(
                body,
                own.or(usual(level(ids, items))).unwrap_or(1.0),
                f64::round,
            );
        }
    }
    // Si una palabra queda más justa que las que había, las casillas de su nivel se achican con ella.
    let mut had = vec![];
    writings(was.shapes, &mut had);
    let most = had.iter().map(|s| tight(s)).fold(1.2, f64::max);
    let mut ours = vec![];
    writings(self::children(before), &mut ours);
    let (theirs, ours_at) = (
        pair(was.shapes, was.boxes, was.items),
        pair(self::children(before), was.boxes, was.items),
    );
    let mut worst: HashMap<Option<usize>, f64> = HashMap::new();
    for (ids, at) in boxes.iter().zip(&now) {
        let shape = at.and_then(|at| nth(children, &mut at.clone()));
        let Some(shape) = shape else { continue };
        // El archivo y nuestro dibujo no siempre miden igual la misma casilla: un texto girado va
        // aparte en uno de ellos.
        let same = was.boxes.iter().position(|b| b.first() == ids.first());
        let by = same.and_then(|k| {
            let (a, b) = (tight(had[theirs[k]?]), tight(ours[ours_at[k]?]));
            (b > 0.0).then(|| a / (b * scales[k].unwrap_or(1.0)))
        });
        let much = worst.entry(level(ids, items)).or_insert(most);
        *much = much.max(tight(shape) * by.unwrap_or(1.0));
    }
    for (ids, at) in boxes.iter().zip(&now) {
        let shape = at.and_then(|at| nth(children, &mut at.clone()));
        if let Some(body) = shape.and_then(|s| s.text.as_mut()) {
            rescale(body, most / worst[&level(ids, items)], f64::floor);
        }
    }
}

/// Cuánto se pisan las casillas de un dibujo entre sí o se salen de él, respecto a lo que ocupan.
pub fn mess(drawing: &Shape) -> f64 {
    let ShapeKind::Group { children, child } = &drawing.kind else {
        return 0.0;
    };
    let mut all = vec![];
    writings(children, &mut all);
    let boxes: Vec<[f64; 4]> = all
        .iter()
        .filter(|s| s.text.as_ref().is_some_and(|t| !t.is_empty()))
        .filter_map(|s| s.xfrm.as_ref())
        .map(|x| [x.x, x.y, x.x + x.w, x.y + x.h])
        .collect();
    let common = |a: &[f64; 4], b: &[f64; 4]| {
        (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0)
    };
    let frame = [child.x, child.y, child.x + child.w, child.y + child.h];
    let mut bad = 0.0;
    let mut whole = 0.0;
    for (k, a) in boxes.iter().enumerate() {
        let size = common(a, a);
        whole += size;
        bad += size - common(a, &frame);
        bad += boxes[..k].iter().map(|b| common(a, b)).sum::<f64>();
    }
    bad / whole.max(1.0)
}

/// Lo que ocupa la palabra más larga de una forma: sus letras por el tamaño, entre el ancho.
fn tight(s: &Shape) -> f64 {
    let runs = s
        .text
        .iter()
        .flat_map(|t| &t.paragraphs)
        .flat_map(|p| &p.runs);
    let words = runs.filter_map(|r| {
        let long = r.text.split_whitespace().map(|w| w.chars().count()).max()?;
        Some(long as f64 * r.props.size?)
    });
    words.fold(0.0, f64::max) / s.xfrm.as_ref().map_or(1.0, |x| x.w.max(1.0))
}

fn nth<'a>(shapes: &'a mut [Shape], at: &mut usize) -> Option<&'a mut Shape> {
    shapes.iter_mut().find_map(|s| {
        if matches!(s.kind, ShapeKind::Group { .. }) {
            return match &mut s.kind {
                ShapeKind::Group { children, .. } => nth(children, at),
                _ => None,
            };
        }
        let writes = s.text.is_some();
        if writes && *at == 0 {
            return Some(s);
        }
        *at -= usize::from(writes);
        None
    })
}

fn rescale(body: &mut TextBody, by: f64, round: fn(f64) -> f64) {
    if (by - 1.0).abs() < 0.01 {
        return;
    }
    for p in &mut body.paragraphs {
        // La sangría de las viñetas va con la letra.
        for side in [&mut p.props.margin_left, &mut p.props.indent] {
            *side = side.map(|s| s * by);
        }
        let runs = p.runs.iter_mut().map(|r| &mut r.props);
        for size in runs
            .chain([&mut p.end_props, &mut p.def_props])
            .filter_map(|p| p.size.as_mut())
        {
            *size = round(*size * by).max(5.0);
        }
    }
}

/// Cambia los párrafos: lo que sigue igual conserva su formato, y lo nuevo toma el de al lado.
fn rewrite(body: &mut TextBody, new: &[String]) {
    let old = plain(body);
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let gone = head..old.len() - tail;
    let like = |k: usize| {
        let last = gone.end.max(gone.start + 1) - 1;
        body.paragraphs
            .get((head + k).min(last))
            .or(body.paragraphs.last())
            .cloned()
            .unwrap_or_default()
    };
    let fresh: Vec<Paragraph> = new[head..new.len() - tail]
        .iter()
        .enumerate()
        .map(|(k, text)| {
            let mut p = like(k);
            p.runs = runs(&p, text);
            p
        })
        .collect();
    body.paragraphs.splice(gone, fresh);
}

/// Los trozos de un párrafo con otro texto.
fn runs(p: &Paragraph, text: &str) -> Vec<Run> {
    let old: Vec<(char, usize)> = p
        .runs
        .iter()
        .enumerate()
        .flat_map(|(i, r)| {
            let text = match r.kind {
                RunKind::Break => BREAK.to_string(),
                _ => r.text.clone(),
            };
            text.chars().map(|c| (c, i)).collect::<Vec<_>>()
        })
        .collect();
    let new: Vec<char> = text.chars().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a.0 == **b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a.0 == **b)
        .count();
    let words = |l: &&(char, usize)| p.runs[l.1].kind == RunKind::Text;
    let (before, after) = (
        old[..head].iter().rev().find(words),
        old[head..].iter().find(words),
    );
    let like = match head.checked_sub(1).map(|i| old[i].0) {
        Some(BREAK) => after.or(before),
        _ => before.or(after),
    };
    let blank = Run::with("", p.end_props.clone());
    let plain = like.map_or(&blank, |l| &p.runs[l.1]);

    let mut out: Vec<(Option<usize>, Run)> = vec![];
    let mut put = |c: char, from: Option<usize>, run: &Run| match out.last_mut() {
        Some((last, r)) if *last == from && c != BREAK && r.kind != RunKind::Break => {
            r.text.push(c);
        }
        _ => {
            let kind = match &run.kind {
                _ if c == BREAK => RunKind::Break,
                RunKind::Break => RunKind::Text,
                kind => kind.clone(),
            };
            let text = if c == BREAK { String::new() } else { c.into() };
            out.push((
                from,
                Run {
                    text,
                    kind,
                    ..run.clone()
                },
            ));
        }
    };
    for (c, i) in &old[..head] {
        put(*c, Some(*i), &p.runs[*i]);
    }
    for c in &new[head..new.len() - tail] {
        put(*c, like.map(|l| l.1), plain);
    }
    for (c, i) in &old[old.len() - tail..] {
        put(*c, Some(*i), &p.runs[*i]);
    }
    out.into_iter().map(|(_, run)| run).collect()
}
