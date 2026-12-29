//! Empareja las diapositivas y los objetos de dos archivos antes de compararlos.
//!
//! El motor los empareja por su número interno, pero al abrir un archivo lo reparte por orden de
//! lectura: en dos archivos distintos solo coincide por casualidad. Aquí se da a la otra versión
//! los números de la abierta, según el contenido.
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use deckcraft_engine::model::{
    LayoutId, Presentation, Shape, ShapeId, ShapeKind, Slide, SlideId, TextBody,
    text::{Action, Hyperlink},
    walk,
};

/// Por debajo de este parecido son dos diapositivas distintas.
const ALIKE: f64 = 0.5;

/// Hueco para los números nuevos, lejos de los que dará la presentación abierta al editarla.
const GAP: u32 = 100_000;

pub fn align(open: &Presentation, other: &mut Presentation) {
    let mut last = open.next_id.max(other.next_id).saturating_add(GAP);
    let mut fresh = || {
        last = last.saturating_add(1);
        last
    };

    let mut layouts = HashMap::new();
    for master in &mut other.masters {
        for layout in &mut Arc::make_mut(master).layouts {
            let mut all = open.masters.iter().flat_map(|m| &m.layouts);
            let same = all.find(|l| l.name == layout.name && !layouts.values().any(|v| *v == l.id));
            let id = same.map_or_else(|| LayoutId(fresh()), |l| l.id);
            layouts.insert(layout.id, id);
            layout.id = id;
        }
    }

    let pairs = pairs(open, other);
    let mut slides: HashMap<SlideId, SlideId> = HashMap::new();
    for (i, slide) in other.slides.iter().enumerate() {
        let id = pairs.get(&i).map(|j| open.slides[*j].id);
        slides.insert(slide.id, id.unwrap_or_else(|| SlideId(fresh())));
    }
    for (i, slide) in other.slides.iter_mut().enumerate() {
        let slide = Arc::make_mut(slide);
        slide.id = slides[&slide.id];
        slide.layout = layouts.get(&slide.layout).copied().unwrap_or(slide.layout);
        let mut shapes = HashMap::new();
        if let Some(j) = pairs.get(&i) {
            pair_shapes(&open.slides[*j].shapes, &slide.shapes, &mut shapes);
        }
        walk(&slide.shapes, &mut |shape, _| {
            shapes.entry(shape.id).or_insert_with(|| ShapeId(fresh()));
        });
        rename(&mut slide.shapes, &shapes, &slides);
        for animation in &mut slide.animations {
            follow(&mut animation.shape, &shapes);
            if let Some(trigger) = &mut animation.trigger {
                follow(trigger, &shapes);
            }
        }
        for shape in slide.comments.iter_mut().filter_map(|c| c.shape.as_mut()) {
            follow(shape, &shapes);
        }
    }
    let groups = other.sections.iter_mut().map(|s| &mut s.slides);
    let shows = other.custom_shows.iter_mut().map(|s| &mut s.slides);
    for id in groups.chain(shows).flatten() {
        follow(id, &slides);
    }
    other.next_id = last;
}

fn follow<T: Copy + Eq + std::hash::Hash>(id: &mut T, map: &HashMap<T, T>) {
    *id = map.get(id).copied().unwrap_or(*id);
}

/// Qué diapositiva abierta corresponde a cada una de la otra versión: primero las más parecidas y,
/// entre iguales, las más cercanas.
fn pairs(open: &Presentation, other: &Presentation) -> HashMap<usize, usize> {
    let ours: Vec<_> = open.slides.iter().map(|s| content(open, s)).collect();
    let theirs: Vec<_> = other.slides.iter().map(|s| content(other, s)).collect();
    let mut found = vec![];
    for (i, their) in theirs.iter().enumerate() {
        for (j, our) in ours.iter().enumerate() {
            let score = alike(their, our);
            let title = other.slides[i].title();
            if score >= ALIKE || !title.is_empty() && title == open.slides[j].title() {
                found.push((score, i.abs_diff(j), i, j));
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut pairs = HashMap::new();
    let mut taken = HashSet::new();
    for (_, _, i, j) in found {
        if !pairs.contains_key(&i) && taken.insert(j) {
            pairs.insert(i, j);
        }
    }
    pairs
}

/// Las palabras y las imágenes de una diapositiva, en orden alfabético.
fn content(deck: &Presentation, slide: &Slide) -> Vec<String> {
    let mut words = vec![];
    let mut add = |text: &TextBody| {
        words.extend(text.text().split_whitespace().map(str::to_lowercase));
    };
    let mut images = vec![];
    walk(&slide.shapes, &mut |shape, _| {
        shape.text.iter().for_each(&mut add);
        match &shape.kind {
            ShapeKind::Table(table) => {
                let cells = table.rows.iter().flat_map(|r| &r.cells);
                cells.for_each(|cell| add(&cell.text));
            }
            ShapeKind::Picture { fill } => {
                let image = deck.media.iter().find(|m| m.id == fill.media);
                images.push(format!("image {}", image.map_or(0, |m| m.data.len())));
            }
            _ => {}
        }
    });
    words.extend(images);
    words.sort_unstable();
    words
}

/// De 0 a 1, cuánto comparten dos listas ordenadas.
fn alike(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let (mut i, mut j, mut common) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                (i, j, common) = (i + 1, j + 1, common + 1);
            }
        }
    }
    2.0 * f64::from(common) / (a.len() + b.len()) as f64
}

/// Los objetos se corresponden por nombre y tipo, en orden.
fn pair_shapes(open: &[Shape], other: &[Shape], map: &mut HashMap<ShapeId, ShapeId>) {
    let mut taken = HashSet::new();
    for shape in other {
        let same = open.iter().find(|s| {
            s.name == shape.name && s.kind_name() == shape.kind_name() && !taken.contains(&s.id)
        });
        if let Some(same) = same {
            taken.insert(same.id);
            map.insert(shape.id, same.id);
            pair_shapes(same.children(), shape.children(), map);
        }
    }
}

fn rename(
    shapes: &mut [Shape],
    ids: &HashMap<ShapeId, ShapeId>,
    slides: &HashMap<SlideId, SlideId>,
) {
    let link = |link: &mut Option<Hyperlink>| {
        let Some(link) = link else { return };
        if let Action::Slide { slide } = &mut link.action {
            follow(slide, slides);
        }
        if let Some(back) = &mut link.zoom_return {
            follow(back, slides);
        }
    };
    let text = |text: &mut TextBody| {
        for run in text.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
            link(&mut run.props.link);
            link(&mut run.props.hover);
        }
    };
    for shape in shapes {
        follow(&mut shape.id, ids);
        link(&mut shape.click);
        link(&mut shape.hover);
        shape.text.iter_mut().for_each(text);
        match &mut shape.kind {
            ShapeKind::Connector { start, end } => {
                for (id, _) in [start, end].into_iter().flatten() {
                    follow(id, ids);
                }
            }
            ShapeKind::Table(table) => {
                let cells = table.rows.iter_mut().flat_map(|r| &mut r.cells);
                cells.for_each(|cell| text(&mut cell.text));
            }
            ShapeKind::Group { children, .. } => rename(children, ids, slides),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::{
        Session,
        compare::{self, ChangeKind},
    };
    use serde_json::json;

    fn deck(titles: &[&str]) -> Presentation {
        let mut session = Session::new();
        session.execute("file.new", &json!({})).unwrap();
        for title in titles {
            let slide = json!({"layout": "Title Only"});
            session.execute("slide.new", &slide).unwrap();
            let id = session.active().unwrap().shapes()[0].id;
            session.execute("text.edit", &json!({"id": id})).unwrap();
            let text = json!({"text": title});
            session.execute("text.insert", &text).unwrap();
            session.execute("text.exit", &json!({})).unwrap();
        }
        let mut doc = (*session.active().unwrap().doc).clone();
        doc.slides.remove(0);
        doc
    }

    #[test]
    fn slides_pair_by_content() {
        let open = deck(&["Qué plantar en marzo", "Agua", "Calendario"]);
        // Otra numeración y una diapositiva más al principio.
        let mut other = deck(&["Portada", "Plantar en marzo", "Agua", "Calendario"]);
        align(&open, &mut other);
        let changes = compare::diff(&open, &other, false);
        let kinds: Vec<_> = changes.iter().map(|c| (c.kind, c.slide)).collect();
        assert_eq!(
            kinds,
            [(ChangeKind::Inserted, 0), (ChangeKind::Changed, 0)],
            "{changes:?}"
        );
        assert_eq!(changes[1].details, ["Title 1: text"]);
    }
}
