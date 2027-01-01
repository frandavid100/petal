//! El número, la fecha y el pie en todas las diapositivas.
//!
//! Solo se toca lo que se pide: poner el pie no quita los números que ya había ni les cambia el
//! formato. La orden `design.headerFooter` del motor aplica los tres a la vez, y no ve los números
//! que no son un marcador; por eso no se usa.
use std::{cell::Cell, collections::BTreeSet, rc::Rc, sync::Arc};

use adw::prelude::*;
use deckcraft_engine::{
    geom::Xfrm,
    model::{
        Layout, LayoutType, Master, Paragraph, PhType, Placeholder, Presentation, Shape, ShapeId,
        ShapeKind, Slide,
        text::{Align, Anchor, Run, RunKind, RunProps, TextBody},
    },
};
use deckcraft_text::datetime::{DateTime, field_text};
use gtk::glib;

use crate::{engine, review::language, t, tab::Tab};

const KINDS: [PhType; 3] = [PhType::SlideNum, PhType::Date, PhType::Footer];

/// Un atributo de la presentación: con «0», la portada no lleva nada de esto.
const ON_TITLE: &str = "showSpecialPlsOnTitleSld";

/// El `idx` de un marcador que no está en el diseño de su diapositiva, como lo escribe PowerPoint.
const LOOSE: u32 = u32::MAX;

/// La fecha de hoy en cifras, que se pone al día sola.
const DATE: &str = "datetime1";

/// Cómo está la presentación.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub number: bool,
    pub date: bool,
    /// El texto del pie, si es el mismo en todas las que lo llevan.
    pub footer: String,
    /// Unas llevan un pie y otras otro.
    pub varied: bool,
    /// La portada se queda sin nada de esto.
    pub bare_title: bool,
    pub has_title: bool,
    /// El número o la fecha son parte del diseño: desde aquí no se quitan.
    pub number_fixed: bool,
    pub date_fixed: bool,
}

/// Cuáles son portadas: las que lo son por su diseño o, si no hay ninguna, la primera.
fn titles(doc: &Presentation) -> Vec<bool> {
    let by_design = |slide: &Arc<Slide>| {
        let layout = doc.layout(slide.layout);
        layout.is_some_and(|(_, l)| l.kind == LayoutType::Title)
    };
    let mut titles: Vec<bool> = doc.slides.iter().map(by_design).collect();
    if !titles.contains(&true)
        && let Some(first) = titles.first_mut()
    {
        *first = true;
    }
    titles
}

/// ¿Es un campo de ese tipo?
fn is_field(run: &Run, kind: PhType) -> bool {
    match &run.kind {
        RunKind::Field { field } => match kind {
            PhType::SlideNum => field == "slidenum",
            PhType::Date => field.starts_with("datetime"),
            _ => false,
        },
        _ => false,
    }
}

/// ¿Lleva el número o la fecha escritos en un cuadro de texto normal?
fn holds_field(shape: &Shape, kind: PhType) -> bool {
    if shape.hidden || shape.ph_type().is_some_and(PhType::is_footer_kind) {
        return false;
    }
    if let ShapeKind::Group { children, .. } = &shape.kind {
        return children.iter().any(|s| holds_field(s, kind));
    }
    let runs = shape.text.iter().flat_map(|t| &t.paragraphs);
    runs.flat_map(|p| &p.runs).any(|r| is_field(r, kind))
}

fn is_shown(shape: &Shape, kind: PhType) -> bool {
    shape.ph_type() == Some(kind)
        && !shape.hidden
        && shape.text.as_ref().is_some_and(|t| !t.is_empty())
}

/// ¿Sale en la diapositiva porque lo lleva su diseño o su patrón?
fn is_inherited(slide: &Slide, design: Option<(&Master, &Layout)>, kind: PhType) -> bool {
    let Some((master, layout)) = design.filter(|_| slide.show_master_shapes) else {
        return false;
    };
    let above = layout.show_master_shapes.then_some(&master.shapes);
    let shapes = layout.shapes.iter().chain(above.into_iter().flatten());
    shapes.into_iter().any(|s| holds_field(s, kind))
}

fn shows(doc: &Presentation, slide: &Slide, kind: PhType) -> bool {
    slide
        .shapes
        .iter()
        .any(|s| is_shown(s, kind) || holds_field(s, kind))
        || is_inherited(slide, doc.layout(slide.layout), kind)
}

/// El marcador del que sale: el del diseño o, si este no lo tiene, el del patrón. Hay patrones sin
/// ellos: ahí va donde lo pone PowerPoint en los suyos.
fn model(doc: &Presentation, slide: &Slide, kind: PhType) -> Shape {
    let of = |shapes: &[Shape]| shapes.iter().find(|s| s.ph_type() == Some(kind)).cloned();
    let design = doc.layout(slide.layout);
    if let Some(mut shape) = design.and_then(|(_, layout)| of(&layout.shapes)) {
        shape.xfrm = None;
        shape.text = None;
        return shape;
    }
    let ph = Some(Placeholder {
        kind,
        idx: LOOSE,
        ..Default::default()
    });
    if let Some(shape) = design.and_then(|(master, _)| of(&master.shapes)) {
        return Shape {
            ph,
            text: None,
            ..shape
        };
    }
    let (name, left, width, align) = match kind {
        PhType::SlideNum => ("Slide Number Placeholder", 0.70625, 0.225, Align::Right),
        PhType::Date => ("Date Placeholder", 0.06875, 0.225, Align::Left),
        _ => ("Footer Placeholder", 0.33125, 0.3375, Align::Center),
    };
    let (w, h) = (doc.slide_size.width, doc.slide_size.height);
    let mut text = TextBody::default();
    text.body.anchor = Some(Anchor::Middle);
    let mut paragraph = Paragraph::default();
    paragraph.props.align = Some(align);
    paragraph.end_props.size = Some((w.min(h) / 45.0).round().max(8.0));
    text.paragraphs.push(paragraph);
    Shape {
        name: name.into(),
        ph,
        xfrm: Some(Xfrm::new(w * left, h * 0.927, w * width, h * 0.053)),
        text: Some(text),
        ..Default::default()
    }
}

pub fn state(doc: &Presentation) -> State {
    let titles = titles(doc);
    // La portada no cuenta, salvo que no haya otra cosa.
    let others = titles.contains(&false);
    let counted = || {
        let slides = doc.slides.iter().zip(&titles);
        slides.filter(|(_, title)| !others || !**title)
    };
    let everywhere = |kind| {
        let able: Vec<bool> = counted().map(|(s, _)| shows(doc, s, kind)).collect();
        !able.is_empty() && able.iter().all(|shown| *shown)
    };
    let texts: BTreeSet<String> = doc
        .slides
        .iter()
        .flat_map(|s| &s.shapes)
        .filter(|s| is_shown(s, PhType::Footer))
        .filter_map(|s| s.text.as_ref().map(TextBody::text))
        .collect();
    let bare = |(slide, title): (&Arc<Slide>, &bool)| {
        *title && !KINDS.iter().any(|kind| shows(doc, slide, *kind))
    };
    let some = counted().any(|(s, _)| KINDS.iter().any(|kind| shows(doc, s, *kind)));
    let said = doc.settings.iter().find(|(name, _)| name == ON_TITLE);
    let fixed = |kind| {
        let mut slides = doc.slides.iter();
        slides.any(|s| is_inherited(s, doc.layout(s.layout), kind))
    };
    State {
        number_fixed: fixed(PhType::SlideNum),
        date_fixed: fixed(PhType::Date),
        number: everywhere(PhType::SlideNum),
        date: everywhere(PhType::Date),
        varied: texts.len() > 1,
        footer: match texts.first() {
            Some(text) if texts.len() == 1 => text.clone(),
            _ => String::new(),
        },
        bare_title: others
            && (said.is_some_and(|(_, value)| matches!(value.as_str(), "0" | "false"))
                || some && doc.slides.iter().zip(&titles).any(bare)),
        has_title: others && titles.contains(&true),
    }
}

/// Lo que lleva escrito uno nuevo.
fn body(kind: PhType, footer: &str) -> TextBody {
    let field = |field: &str, text: String| {
        let run = Run {
            text,
            // El orden de la fecha es el del idioma del texto.
            props: RunProps {
                lang: Some(language()),
                ..Default::default()
            },
            kind: RunKind::Field {
                field: field.into(),
            },
        };
        TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![run],
                ..Default::default()
            }],
            ..Default::default()
        }
    };
    match kind {
        PhType::SlideNum => field("slidenum", "‹#›".into()),
        PhType::Date => {
            let now = DateTime::now_local();
            let text = now.and_then(|now| field_text(DATE, Some(&language()), now));
            field(DATE, text.unwrap_or_default())
        }
        _ => TextBody::from_text(footer),
    }
}

fn add(doc: &mut Presentation, at: usize, kind: PhType, footer: &str) {
    let Some(slide) = doc.slides.get(at) else {
        return;
    };
    if kind != PhType::Footer && shows(doc, slide, kind) {
        return;
    }
    let text = body(kind, footer);
    if slide.shapes.iter().any(|s| s.ph_type() == Some(kind)) {
        let shapes = &mut Arc::make_mut(&mut doc.slides[at]).shapes;
        for shape in shapes.iter_mut().filter(|s| s.ph_type() == Some(kind)) {
            shape.hidden = false;
            rewrite(shape.text.get_or_insert_default(), text.clone());
        }
        return;
    }
    let model = model(doc, slide, kind);
    let text = match model.text {
        Some(mut like) => {
            rewrite(&mut like, text);
            like
        }
        None => text,
    };
    let Some(id) = doc.alloc_id() else { return };
    Arc::make_mut(&mut doc.slides[at]).shapes.push(Shape {
        id: ShapeId(id),
        name: model.name,
        ph: model.ph,
        xfrm: model.xfrm,
        geom: model.geom,
        text: Some(text),
        ..Default::default()
    });
}

/// Cambia lo escrito y conserva el formato que tuviera.
fn rewrite(body: &mut TextBody, new: TextBody) {
    let first = body.paragraphs.first();
    // Uno vacío guarda el formato en su final.
    let props = first.map(|p| match p.runs.first() {
        Some(run) => run.props.clone(),
        None => p.end_props.clone(),
    });
    let paragraph = first.map(|p| Paragraph {
        runs: vec![],
        ..p.clone()
    });
    body.paragraphs = new.paragraphs;
    for p in &mut body.paragraphs {
        if let Some(props) = &props {
            for run in &mut p.runs {
                let lang = run.props.lang.take();
                run.props = props.clone();
                // La fecha se escribe en el orden del suyo.
                run.props.lang = lang.or(run.props.lang.take());
            }
        }
        if let Some(like) = &paragraph {
            let runs = std::mem::take(&mut p.runs);
            *p = Paragraph {
                runs,
                ..like.clone()
            };
        }
    }
}

fn remove(slide: &mut Arc<Slide>, kind: PhType) {
    let gone = |shape: &Shape| {
        // Un cuadro de texto que no lleva nada más que el número.
        let alone = || {
            let runs = shape.text.iter().flat_map(|t| &t.paragraphs);
            matches!(shape.kind, ShapeKind::Shape)
                && holds_field(shape, kind)
                && runs
                    .flat_map(|p| &p.runs)
                    .all(|r| is_field(r, kind) || r.text.trim().is_empty())
        };
        shape.ph_type() == Some(kind) || alone()
    };
    let lost: Vec<ShapeId> = slide
        .shapes
        .iter()
        .filter(|s| gone(s))
        .map(|s| s.id)
        .collect();
    if !lost.is_empty() {
        let slide = Arc::make_mut(slide);
        slide.shapes.retain(|s| !lost.contains(&s.id));
        slide.animations.retain(|a| !lost.contains(&a.shape));
        for animation in &mut slide.animations {
            // Lo que empezaba al pulsarlo empieza con los demás.
            animation.trigger = animation.trigger.filter(|id| !lost.contains(id));
        }
    }
}

/// Pone o quita una de las tres cosas. El pie se quita con un texto vacío.
pub fn apply(doc: &mut Presentation, kind: PhType, on: bool, footer: &str) {
    let bare_title = state(doc).bare_title;
    for (at, title) in titles(doc).into_iter().enumerate() {
        // Si alguna ya lo lleva, cambia con las demás.
        let skip = bare_title && title && !shows(doc, &doc.slides[at], kind);
        if on && !skip {
            add(doc, at, kind, footer);
        } else if !on {
            remove(&mut doc.slides[at], kind);
        }
    }
    let known = &mut doc.header_footer;
    match kind {
        PhType::SlideNum => known.slide_number = on,
        PhType::Date => known.date = on,
        _ => {
            known.footer = on;
            known.footer_text = footer.into();
        }
    }
}

/// Deja la portada sin nada, o con lo mismo que las demás.
pub fn bare_title(doc: &mut Presentation, bare: bool) {
    let now = state(doc);
    doc.settings.retain(|(name, _)| name != ON_TITLE);
    if bare {
        doc.settings.push((ON_TITLE.into(), "0".into()));
    }
    doc.header_footer.hide_on_title = bare;
    for (at, title) in titles(doc).into_iter().enumerate() {
        if !title {
            continue;
        }
        for (kind, on) in [
            (PhType::SlideNum, now.number),
            (PhType::Date, now.date),
            (PhType::Footer, !now.footer.is_empty()),
        ] {
            if bare {
                remove(&mut doc.slides[at], kind);
            } else if on {
                add(doc, at, kind, &now.footer);
            }
        }
    }
}

/// Una diapositiva nueva lleva lo mismo que las demás. Es parte del mismo paso de deshacer.
pub fn follow(uid: u64, new: &serde_json::Value) {
    let at = new["index"].as_u64().unwrap_or(0) as usize;
    let result = engine::with(uid, |s| {
        let doc = &s.doc()?.doc;
        let Some(new) = doc.slides.get(at).map(|s| s.id) else {
            return Ok(());
        };
        // Cómo estaban las demás.
        let mut others = (**doc).clone();
        others.slides.retain(|s| s.id != new);
        let now = state(&others);
        if others.slides.is_empty() || now.bare_title && titles(doc)[at] {
            return Ok(());
        }
        let wanted: Vec<PhType> = [
            (PhType::SlideNum, now.number),
            (PhType::Date, now.date),
            (PhType::Footer, !now.footer.is_empty()),
        ]
        .into_iter()
        .filter_map(|(kind, on)| on.then_some(kind))
        .collect();
        if wanted.is_empty() {
            return Ok(());
        }
        s.edit(|doc, _| {
            for kind in wanted {
                add(doc, at, kind, &now.footer);
            }
            Ok(())
        })
    });
    if let Err(error) = result {
        eprintln!("petal: {error}");
    }
}

/// La ventana. Cada cosa se cambia en el acto, para verla en las diapositivas de detrás.
pub fn dialog(tab: &Rc<Tab>) {
    let uid = tab.uid.get();
    let now = engine::read(uid, |d| state(&d.doc)).unwrap_or_default();
    let group = adw::PreferencesGroup::new();
    let switch = |title: &str, on: bool, fixed: bool| {
        let row = adw::SwitchRow::builder().title(title).active(on).build();
        if fixed {
            row.set_subtitle(t!("Part of the slide design"));
            row.set_sensitive(false);
        }
        group.add(&row);
        row
    };
    let number = switch(t!("Slide Number"), now.number, now.number_fixed);
    let date = switch(t!("Today’s Date"), now.date, now.date_fixed);
    let footer = adw::EntryRow::builder()
        .title(if now.varied {
            t!("Footer (not the same on all slides)")
        } else {
            t!("Footer")
        })
        .text(&now.footer)
        .show_apply_button(true)
        .build();
    group.add(&footer);
    let title = switch(t!("Also on the Title Slide"), !now.bare_title, false);
    title.set_visible(now.has_title);

    for (row, kind) in [(&number, PhType::SlideNum), (&date, PhType::Date)] {
        row.connect_active_notify(glib::clone!(
            #[weak]
            tab,
            move |row| {
                let on = row.is_active();
                change(&tab, move |doc| apply(doc, kind, on, ""));
            }
        ));
    }
    title.connect_active_notify(glib::clone!(
        #[weak]
        tab,
        move |row| {
            let bare = !row.is_active();
            change(&tab, move |doc| bare_title(doc, bare));
        }
    ));
    // Lo escrito vale también si se cierra la ventana sin confirmarlo.
    let typed = Rc::new(Cell::new(false));
    footer.connect_changed(glib::clone!(
        #[strong]
        typed,
        move |_| typed.set(true)
    ));
    let write = glib::clone!(
        #[weak]
        tab,
        #[weak]
        footer,
        move || {
            if typed.replace(false) {
                let text = footer.text().trim().to_owned();
                change(&tab, move |doc| {
                    apply(doc, PhType::Footer, !text.is_empty(), &text);
                });
            }
        }
    );
    footer.connect_apply(glib::clone!(
        #[strong]
        write,
        move |_| write()
    ));

    let page = adw::PreferencesPage::new();
    page.add(&group);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title(t!("Number, Date and Footer"))
        .content_width(420)
        .child(&view)
        .build();
    dialog.connect_closed(move |_| write());
    dialog.present(Some(&tab.root));
}

fn change(tab: &Rc<Tab>, change: impl FnOnce(&mut Presentation)) {
    if let Err(error) = engine::step(tab.uid.get(), "Header & Footer", change) {
        tab.refuse(&error);
    }
    tab.changed();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Una portada y dos diapositivas.
    fn deck() -> u64 {
        engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            for _ in 0..2 {
                s.execute("slide.new", &json!({})).unwrap();
            }
            s.active().unwrap().uid
        })
    }

    fn change(uid: u64, kind: PhType, on: bool, footer: &str) {
        engine::step(uid, "Header & Footer", |doc| apply(doc, kind, on, footer)).unwrap();
    }

    fn now(uid: u64) -> State {
        engine::read(uid, |d| state(&d.doc)).unwrap()
    }

    fn texts(uid: u64, kind: PhType) -> Vec<String> {
        let of = |slide: &Arc<Slide>| {
            let shape = slide.shapes.iter().find(|s| s.ph_type() == Some(kind));
            shape.map_or(String::new(), |s| s.text.as_ref().unwrap().text())
        };
        engine::read(uid, |d| d.doc.slides.iter().map(of).collect()).unwrap()
    }

    #[test]
    fn each_one_is_apart() {
        let uid = deck();
        assert_eq!(
            now(uid),
            State {
                has_title: true,
                ..Default::default()
            }
        );
        change(uid, PhType::SlideNum, true, "");
        change(uid, PhType::Footer, true, "Pie");
        assert_eq!(texts(uid, PhType::SlideNum), ["‹#›"; 3]);
        // Otro pie no toca el formato, y quitarlo no quita los números.
        engine::with(uid, |s| {
            s.edit(|doc, _| {
                let slide = Arc::make_mut(&mut doc.slides[1]);
                let shape = slide.shapes.iter_mut();
                let text = shape
                    .filter(|s| s.ph_type() == Some(PhType::Footer))
                    .find_map(|s| s.text.as_mut())
                    .unwrap();
                text.paragraphs[0].runs[0].props.bold = Some(true);
                Ok(())
            })
            .unwrap();
        });
        change(uid, PhType::Footer, true, "Otro");
        assert_eq!(texts(uid, PhType::Footer), ["Otro"; 3]);
        let bold = engine::read(uid, |d| {
            let shape = d.doc.slides[1].shapes.last().unwrap();
            shape.text.as_ref().unwrap().paragraphs[0].runs[0]
                .props
                .bold
        });
        assert_eq!(bold, Some(Some(true)));
        change(uid, PhType::Footer, false, "");
        assert!(now(uid).number && now(uid).footer.is_empty());
        engine::run(uid, "edit.undo", json!({})).unwrap();
        assert_eq!(now(uid).footer, "Otro");
    }

    #[test]
    fn the_title_slide_can_stay_bare() {
        let uid = deck();
        change(uid, PhType::SlideNum, true, "");
        engine::step(uid, "", |doc| bare_title(doc, true)).unwrap();
        assert_eq!(texts(uid, PhType::SlideNum), ["", "‹#›", "‹#›"]);
        assert!(now(uid).bare_title && now(uid).number);
        // Sigue así al poner otra cosa, y al guardar y volver a abrir.
        change(uid, PhType::Footer, true, "Pie");
        assert_eq!(texts(uid, PhType::Footer), ["", "Pie", "Pie"]);
        let doc = engine::read(uid, |d| d.doc.clone()).unwrap();
        let saved = deckcraft_pptx::export(&doc).unwrap();
        let again = deckcraft_pptx::import(&saved).unwrap();
        assert_eq!(state(&again), now(uid));
        engine::step(uid, "", |doc| bare_title(doc, false)).unwrap();
        assert_eq!(texts(uid, PhType::Footer), ["Pie"; 3]);
    }

    #[test]
    fn a_new_slide_follows_the_others() {
        let uid = deck();
        change(uid, PhType::SlideNum, true, "");
        let new = engine::run(uid, "slide.new", json!({})).unwrap();
        follow(uid, &new);
        assert_eq!(texts(uid, PhType::SlideNum), ["‹#›"; 4]);
        engine::run(uid, "edit.undo", json!({})).unwrap();
        assert_eq!(texts(uid, PhType::SlideNum), ["‹#›"; 3]);
    }

    /// Hay quien pone el número en un cuadro de texto: no se repite, y se puede quitar.
    #[test]
    fn a_number_in_a_text_box_counts() {
        let uid = deck();
        engine::step(uid, "", |doc| {
            Arc::make_mut(&mut doc.slides[1]).shapes.push(Shape {
                id: ShapeId(900),
                text_box: true,
                text: Some(body(PhType::SlideNum, "")),
                ..Default::default()
            });
        })
        .unwrap();
        change(uid, PhType::SlideNum, true, "");
        // La portada estaba sin número en una presentación que ya los tenía, y así se queda.
        assert_eq!(texts(uid, PhType::SlideNum), ["", "", "‹#›"]);
        assert!(now(uid).number && now(uid).bare_title);
        change(uid, PhType::SlideNum, false, "");
        let doc = engine::read(uid, |d| d.doc.clone()).unwrap();
        assert!(!doc.slides.iter().any(|s| shows(&doc, s, PhType::SlideNum)));
    }
}
