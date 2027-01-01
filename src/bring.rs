//! Pegar en una presentación diapositivas copiadas en otra.
//!
//! La orden de pegar del motor solo vale dentro de la misma: en otra busca el diseño por un número
//! que allí es de cualquier otro. Aquí se usa `slide.reuse`, que lleva consigo diseños, estilos de
//! tabla y enlaces, y convierte el tamaño. Esa orden lee un archivo: se le da uno con solo lo
//! copiado y con los archivos de dentro vacíos, que se ponen después sin copiarlos.
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use deckcraft_engine::{
    cmd::file,
    media_refs,
    model::{
        LayoutId, LayoutType, Master, MasterId, MediaId, Presentation, Shape, ShapeKind, Slide,
        SlideId, TextBody,
        resolve::{self, Ctx},
        text::{Bullet, LevelStyle, Spacing},
    },
};
use gtk::glib;
use serde_json::json;

use crate::engine;

struct Copied {
    /// La presentación de donde salen.
    uid: u64,
    /// Una presentación con solo las diapositivas copiadas, sus patrones y sus archivos.
    doc: Arc<Presentation>,
    /// Los patrones que ya se han llevado: en qué presentación, cuál era y cuál es allí.
    brought: Vec<(u64, MasterId, MasterId)>,
}

thread_local! {
    static COPIED: RefCell<Option<Copied>> = const { RefCell::new(None) };
}

/// Lo que se guarda antes de copiar o cortar, por si se pega en otra presentación.
pub fn chosen(uid: u64) -> Option<Presentation> {
    engine::read(uid, |d| {
        let current = d.doc.slides.get(d.selection.slide).map(|s| s.id);
        let ids = match d.selection.slides.as_slice() {
            [] => current.into_iter().collect(),
            ids => ids.to_vec(),
        };
        only(&d.doc, &ids)
    })
}

/// Tras copiar: si lo copiado son diapositivas, se recuerdan; si no, ya no vale lo anterior.
pub fn remember(uid: u64, chosen: Option<Presentation>) {
    let slides = engine::session(|s| !s.clipboard.slides.is_empty());
    let copied = chosen.filter(|_| slides).map(|doc| Copied {
        uid,
        doc: Arc::new(doc),
        brought: vec![],
    });
    COPIED.with(|c| c.replace(copied));
}

fn only(doc: &Presentation, ids: &[SlideId]) -> Presentation {
    let mut new = doc.clone();
    new.slides = ids
        .iter()
        .filter_map(|id| doc.slides.iter().find(|s| s.id == *id).cloned())
        .collect();
    let layouts: HashSet<LayoutId> = new.slides.iter().map(|s| s.layout).collect();
    if new
        .masters
        .iter()
        .any(|m| m.layouts.iter().any(|l| layouts.contains(&l.id)))
    {
        new.masters
            .retain(|m| m.layouts.iter().any(|l| layouts.contains(&l.id)));
    }
    // En el orden en que los lleva `slide.reuse`, que es el de las diapositivas.
    new.masters.sort_by_key(|m| {
        new.slides
            .iter()
            .position(|s| m.layouts.iter().any(|l| l.id == s.layout))
    });
    new.notes_master = None;
    new.handout_master = None;
    new.sections.clear();
    new.custom_shows.clear();
    new.embedded_fonts.clear();
    let used: HashSet<MediaId> = media_refs::presentation_media(&new).into_iter().collect();
    new.media.retain(|m| used.contains(&m.id));
    new
}

/// ¿Lo copiado son diapositivas de otra presentación?
pub fn is_foreign(uid: u64) -> bool {
    let editing = engine::read(uid, |d| d.selection.text.is_some()) == Some(true);
    !editing
        && engine::session(|s| !s.clipboard.slides.is_empty())
        && COPIED.with_borrow(|c| c.as_ref().is_some_and(|c| c.uid != uid))
}

/// ¿Se verían distintas con el aspecto de la presentación donde se pegan?
pub fn looks_different(uid: u64) -> bool {
    let Some(source) = COPIED.with_borrow(|c| c.as_ref().map(|c| c.doc.clone())) else {
        return false;
    };
    engine::read(uid, |d| {
        source.slides.iter().any(|slide| {
            let Some((master, Some(layout))) = source.master_for(slide) else {
                return true;
            };
            let there = match_layout(&d.doc, &layout.name, layout.kind);
            let there = there.and_then(|(id, _)| d.doc.layout(id));
            there.is_none_or(|(m, l)| {
                m.theme.colors != master.theme.colors
                    || m.theme.fonts != master.theme.fonts
                    || m.background != master.background
                    || l.background != layout.background
                    || m.shapes.len() != master.shapes.len()
                    || l.shapes.len() != layout.shapes.len()
            })
        })
    }) == Some(true)
}

/// Pega las diapositivas copiadas en otra presentación detrás de la que se ve. Toman el aspecto de
/// esta o, con `keep`, traen el suyo.
pub fn paste(uid: u64, keep: bool) -> Result<(), String> {
    let Some((source, brought)) =
        COPIED.with_borrow(|c| c.as_ref().map(|c| (c.doc.clone(), c.brought.clone())))
    else {
        return Ok(());
    };
    let mut sent = (*source).clone();
    let there = engine::read(uid, |d| d.doc.clone()).ok_or("la presentación está cerrada")?;
    let mut there = (*there).clone();
    if keep {
        there.masters = source.masters.clone();
        for master in &mut sent.masters {
            settle_master(&source, &there, Arc::make_mut(master));
        }
    }
    for slide in &mut sent.slides {
        settle(&source, &there, keep, Arc::make_mut(slide));
    }
    let mark = |id: MediaId| format!("petal:{}:{uid}", id.0).into_bytes();
    let mut contents = HashMap::new();
    for item in &mut sent.media {
        contents.insert(
            mark(item.id),
            std::mem::replace(&mut item.data, Arc::new(mark(item.id))),
        );
    }
    let bytes = file::save_bytes(&sent, "deckcraft").map_err(|e| e.to_string())?;
    let masters = engine::read(uid, |d| d.doc.masters.len()).unwrap_or(0);
    engine::run(
        uid,
        "slide.reuse",
        json!({
            "data": glib::base64_encode(&bytes).as_str(),
            "name": "copied.deckcraft",
            "keepFormatting": keep,
        }),
    )?;
    let new = engine::with(uid, |s| -> Result<Vec<MasterId>, String> {
        let d = s.doc_mut().map_err(|e| e.to_string())?;
        let ids = d.selection.slides.clone();
        let doc = Arc::make_mut(&mut d.doc);
        put_back(doc, &ids, masters, &contents);
        Ok(reuse_masters(doc, uid, &ids, masters, &source, &brought))
    })?;
    COPIED.with_borrow_mut(|c| {
        if let Some(c) = c {
            c.brought = brought;
            c.brought.extend(
                source
                    .masters
                    .iter()
                    .zip(new)
                    .map(|(old, new)| (uid, old.id, new)),
            );
        }
    });
    Ok(())
}

/// El diseño que elige `slide.reuse` para una diapositiva, y si es de verdad el que le toca.
fn match_layout(doc: &Presentation, name: &str, kind: LayoutType) -> Option<(LayoutId, bool)> {
    let all = || doc.masters.iter().flat_map(|m| m.layouts.iter());
    let same = all().find(|l| !name.is_empty() && l.name.eq_ignore_ascii_case(name));
    let same = same.or_else(|| all().find(|l| l.kind == kind));
    same.map(|l| (l.id, true))
        .or_else(|| all().next().map(|l| (l.id, false)))
}

/// Prepara una diapositiva para verse igual en `there`, salvo en lo que le toca seguir de allí. Lo
/// que ocupaba un marcador que en el diseño de allí no existe se queda en su sitio y con su letra,
/// como un objeto suelto.
fn settle(source: &Presentation, there: &Presentation, keep: bool, slide: &mut Slide) {
    let Some((_, Some(layout))) = source.master_for(slide) else {
        return;
    };
    let found = if keep {
        Some((layout.id, true))
    } else {
        match_layout(there, &layout.name, layout.kind)
    };
    let Some((at, matched)) = found else { return };
    let mut moved = slide.clone();
    moved.layout = at;
    let (Some(here), Some(away)) = (Ctx::for_slide(source, slide), Ctx::for_slide(there, &moved))
    else {
        return;
    };
    for shape in &mut slide.shapes {
        let empty = matches!(shape.kind, ShapeKind::Shape)
            && shape.text.as_ref().is_none_or(|t| t.is_empty());
        let title = shape.ph_type().is_some_and(|t| t.is_title());
        let (was, _) = resolve::parents(&here, shape);
        let (now, master) = resolve::parents(&away, shape);
        // Un título sigue siéndolo mientras el patrón diga cómo es.
        let fits = now.is_some() && (matched || title) || title && master.is_some();
        if was.is_some() && !fits && !empty {
            resolve::detach_placeholder(&here, shape);
        }
        keep_text(&here, &away, keep, shape);
    }
}

/// Lo mismo con lo que se repite en un patrón que se lleva entero.
fn settle_master(source: &Presentation, there: &Presentation, master: &mut Master) {
    let Some(old) = source.masters.iter().find(|m| m.id == master.id) else {
        return;
    };
    let (here, away) = (Ctx::for_master(source, old), Ctx::for_master(there, old));
    for shape in &mut master.shapes {
        keep_text(&here, &away, true, shape);
    }
    for (layout, old_layout) in master.layouts.iter_mut().zip(&old.layouts) {
        let here = Ctx::for_layout(source, old, old_layout);
        let away = Ctx::for_layout(there, old, old_layout);
        for shape in &mut layout.shapes {
            keep_text(&here, &away, true, shape);
        }
    }
}

/// Los cuadros de texto y las tablas toman la letra que no dicen de los ajustes de cada
/// presentación, que no viajan con ellos: aquí se escribe la que sería distinta.
fn keep_text(here: &Ctx, away: &Ctx, keep: bool, shape: &mut Shape) {
    if let Some(children) = shape.children_mut() {
        for child in children {
            keep_text(here, away, keep, child);
        }
    }
    let table = matches!(shape.kind, ShapeKind::Table(_));
    if shape.ph.is_some() && !table && !keep {
        return;
    }
    let changes: Vec<LevelStyle> = (0..9)
        .map(|level| {
            let was = resolve::level_style(here, shape, level);
            let now = resolve::level_style(away, shape, level);
            different(&was, &now, table)
        })
        .collect();
    if changes.iter().all(|c| *c == LevelStyle::default()) {
        return;
    }
    let write = |text: &mut TextBody, strong: bool| {
        let used: HashSet<u8> = text.paragraphs.iter().map(|p| p.level).collect();
        for level in used {
            let Some(change) = changes.get(usize::from(level)) else {
                continue;
            };
            let mut own = text.list_style.level(level).cloned().unwrap_or_default();
            let bold = own.run.bold;
            own.para.inherit(&change.para);
            own.run.inherit(&change.run);
            if strong {
                own.run.bold = bold;
            }
            text.list_style.set(level, own);
        }
    };
    if let ShapeKind::Table(table) = &mut shape.kind {
        let (rows, columns) = (table.rows.len(), table.cols.len());
        for (i, row) in table.rows.iter_mut().enumerate() {
            for (k, cell) in row.cells.iter_mut().enumerate() {
                // Estas las pone en negrita el estilo de la tabla.
                let strong = table.first_row && i == 0
                    || table.last_row && i + 1 == rows
                    || table.first_col && k == 0
                    || table.last_col && k + 1 == columns;
                write(&mut cell.text, strong);
            }
        }
    } else if let Some(text) = &mut shape.text {
        write(text, false);
    }
}

/// Lo de `was` que en `now` es otro. Lo que `was` no decía se escribe como lo normal. En una tabla,
/// el color lo pone su estilo.
fn different(was: &LevelStyle, now: &LevelStyle, table: bool) -> LevelStyle {
    let mut new = LevelStyle::default();
    macro_rules! take {
        ($part:ident: $($field:ident $(or $usual:expr)?),*) => { $(
            if was.$part.$field != now.$part.$field {
                new.$part.$field = was.$part.$field.clone()$(.or(Some($usual)))?;
            }
        )* };
    }
    take!(para: align, margin_left, margin_right or 0.0, indent, default_tab, rtl or false,
        line_spacing or Spacing::Pct(1.0), space_before or Spacing::Pts(0.0),
        space_after or Spacing::Pts(0.0), bullet or Bullet::None, bullet_font, bullet_color,
        bullet_size, bullet_size_points, tabs);
    take!(run: font, font_ea, font_cs, size, spacing or 0.0, kern or 0.0, caps, baseline or 0.0,
        bold, italic);
    if !table {
        take!(run: underline or "none".into(), fill);
    }
    new
}

/// Un archivo que ya estaba: su número, lo que contiene y su tipo.
type Known = (MediaId, Arc<Vec<u8>>, String);

/// Pone el contenido de los archivos. Los que ya estaban en la presentación no se repiten.
fn put_back(
    doc: &mut Presentation,
    slides: &[SlideId],
    masters: usize,
    contents: &HashMap<Vec<u8>, Arc<Vec<u8>>>,
) {
    let mut same: HashMap<MediaId, MediaId> = HashMap::new();
    let mut known: HashMap<usize, Vec<Known>> = HashMap::new();
    for item in &mut doc.media {
        let Some(data) = contents.get(&*item.data) else {
            if item.link.is_none() {
                let entry = (item.id, item.data.clone(), item.content_type.clone());
                known.entry(item.data.len()).or_default().push(entry);
            }
            continue;
        };
        let twin = known
            .get(&data.len())
            .into_iter()
            .flatten()
            .find(|(_, d, kind)| *kind == item.content_type && (Arc::ptr_eq(d, data) || d == data));
        item.data = data.clone();
        // Las etiquetas de otros programas tienen que ser de un solo objeto.
        if let Some((id, ..)) = twin
            && item.link.is_none()
            && !item.content_type.contains("tags+xml")
        {
            same.insert(item.id, *id);
        }
    }
    if same.is_empty() {
        return;
    }
    let mut change = |id: &mut MediaId| {
        if let Some(twin) = same.get(id) {
            *id = *twin;
        }
    };
    for slide in &mut doc.slides {
        if slides.contains(&slide.id) {
            media_refs::visit_mut::slide(Arc::make_mut(slide), &mut change);
        }
    }
    for master in doc.masters.iter_mut().skip(masters) {
        media_refs::visit_mut::master(Arc::make_mut(master), &mut change);
    }
    doc.media.retain(|m| !same.contains_key(&m.id));
}

/// Un patrón que ya se trajo al pegar antes no se trae otra vez. Devuelve dónde ha quedado cada uno.
fn reuse_masters(
    doc: &mut Presentation,
    uid: u64,
    slides: &[SlideId],
    first: usize,
    source: &Presentation,
    brought: &[(u64, MasterId, MasterId)],
) -> Vec<MasterId> {
    let mut now = vec![];
    let mut spare = vec![];
    for (new, old) in doc.masters.iter().skip(first).zip(&source.masters) {
        let earlier = brought
            .iter()
            .filter(|(to, from, _)| *to == uid && *from == old.id)
            .find_map(|(.., id)| doc.masters.iter().take(first).find(|m| m.id == *id))
            .filter(|m| m.layouts.len() == new.layouts.len());
        now.push(earlier.map_or(new.id, |m| m.id));
        if let Some(earlier) = earlier {
            let pairs = new.layouts.iter().zip(&earlier.layouts);
            spare.push((new.id, pairs.map(|(a, b)| (a.id, b.id)).collect::<Vec<_>>()));
        }
    }
    for (_, layouts) in &spare {
        for slide in &mut doc.slides {
            if slides.contains(&slide.id)
                && let Some((_, to)) = layouts.iter().find(|(from, _)| *from == slide.layout)
            {
                Arc::make_mut(slide).layout = *to;
            }
        }
    }
    doc.masters
        .retain(|m| spare.iter().all(|(id, _)| *id != m.id));
    now
}

#[cfg(test)]
mod tests;
