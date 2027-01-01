//! Secciones: grupos de diapositivas seguidas con un nombre, que se ve encima de sus miniaturas.
//!
//! Las órdenes del motor no cambian de sección una diapositiva que no se mueve, ni siguen a la
//! actual al mover una sección entera. Aquí se hace cada cambio en un solo paso.
use std::{
    collections::HashMap,
    rc::{Rc, Weak},
    sync::Arc,
};

use deckcraft_engine::{
    Selection,
    model::{Presentation, Section, SlideId},
};
use gtk::{gio, glib, prelude::*};

use crate::{engine, t, tab::Tab, ui};

/// Dónde empieza una sección y cuántas diapositivas tiene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub start: usize,
    pub count: usize,
}

/// Las secciones como se guardan: cada diapositiva en una y todas en orden, aunque el archivo se
/// deje alguna fuera. Es el mismo reparto que hace el motor al escribir.
pub fn groups(doc: &Presentation) -> Vec<Group> {
    let mut first: HashMap<SlideId, usize> = HashMap::new();
    for (i, section) in doc.sections.iter().enumerate() {
        for id in &section.slides {
            first.entry(*id).or_insert(i);
        }
    }
    let mut groups: Vec<Group> = doc
        .sections
        .iter()
        .map(|s| Group {
            name: s.name.clone(),
            start: 0,
            count: 0,
        })
        .collect();
    if groups.is_empty() {
        return groups;
    }
    let mut now = 0;
    for slide in &doc.slides {
        now = first.get(&slide.id).copied().unwrap_or(now).max(now);
        groups[now].count += 1;
    }
    let mut start = 0;
    for group in &mut groups {
        group.start = start;
        start += group.count;
    }
    groups
}

/// La sección de la diapositiva que está en `index`.
pub fn at(groups: &[Group], index: usize) -> Option<usize> {
    groups
        .iter()
        .position(|g| (g.start..g.start + g.count).contains(&index))
}

/// Deja escrito en el documento el reparto de `groups`.
fn settle(doc: &mut Presentation) {
    let ids: Vec<SlideId> = doc.slides.iter().map(|s| s.id).collect();
    for (group, section) in groups(doc).iter().zip(&mut doc.sections) {
        section.slides = ids[group.start..group.start + group.count].to_vec();
    }
}

/// Parte en dos la sección de la diapositiva `index`: desde ella empieza otra.
fn add(doc: &mut Presentation, index: usize, name: &str) {
    if doc.sections.is_empty() {
        doc.sections.push(Section {
            name: t!("Start").into(),
            slides: vec![],
        });
        settle(doc);
        if index == 0 {
            doc.sections[0].name = name.into();
            return;
        }
    }
    settle(doc);
    let groups = groups(doc);
    let Some(i) = at(&groups, index) else { return };
    let slides = doc.sections[i].slides.split_off(index - groups[i].start);
    let name = name.into();
    doc.sections.insert(i + 1, Section { name, slides });
}

/// Quita una sección. Sus diapositivas pasan a la anterior o, si es la primera, a la siguiente.
fn remove(doc: &mut Presentation, i: usize) {
    settle(doc);
    if i >= doc.sections.len() {
        return;
    }
    let slides = doc.sections.remove(i).slides;
    match i.checked_sub(1) {
        Some(before) => doc.sections[before].slides.extend(slides),
        None => {
            if let Some(next) = doc.sections.first_mut() {
                next.slides.splice(0..0, slides);
            }
        }
    }
}

/// Cambia una sección de sitio con la de al lado, con sus diapositivas.
fn swap(doc: &mut Presentation, selection: &mut Selection, i: usize, j: usize) {
    settle(doc);
    if i.max(j) >= doc.sections.len() {
        return;
    }
    let current = doc.slides.get(selection.slide).map(|s| s.id);
    doc.sections.swap(i, j);
    let order: HashMap<SlideId, usize> = doc
        .sections
        .iter()
        .flat_map(|s| &s.slides)
        .enumerate()
        .map(|(i, id)| (*id, i))
        .collect();
    doc.slides.sort_by_key(|s| order.get(&s.id).copied());
    if let Some(at) = current.and_then(|id| doc.slide_index(id)) {
        selection.slide = at;
    }
}

/// Lleva una diapositiva a la sección `section`. `to` es su sitio en la presentación contando sin
/// ella; con `None`, el primero de la sección.
pub fn place(
    doc: &mut Presentation,
    selection: &mut Selection,
    id: SlideId,
    to: Option<usize>,
    section: usize,
) {
    settle(doc);
    let Some(from) = doc.slide_index(id).filter(|_| section < doc.sections.len()) else {
        return;
    };
    let slide = doc.slides.remove(from);
    for section in &mut doc.sections {
        section.slides.retain(|s| *s != id);
    }
    let start: usize = doc.sections[..section].iter().map(|s| s.slides.len()).sum();
    let slides = &mut doc.sections[section].slides;
    let inside = to
        .map_or(0, |to| to.saturating_sub(start))
        .min(slides.len());
    slides.insert(inside, id);
    doc.slides.insert(start + inside, slide);
    selection.slide = start + inside;
    selection.slides = vec![id];
    selection.shapes.clear();
    selection.text = None;
}

/// Lleva la diapositiva un sitio más arriba o más abajo. En el borde de su sección pasa a la de al
/// lado, que puede estar vacía, sin cambiar de orden. Falso si ya no puede ir más allá.
pub fn shift(doc: &mut Presentation, selection: &mut Selection, from: usize, down: bool) -> bool {
    let groups = groups(doc);
    let (Some(section), Some(slide)) = (at(&groups, from), doc.slides.get(from)) else {
        return false;
    };
    let (id, group) = (slide.id, &groups[section]);
    let edge = if down {
        from + 1 == group.start + group.count
    } else {
        from == group.start
    };
    let (to, section) = match (down, edge) {
        (true, false) => (Some(from + 1), section),
        (false, false) => (Some(from - 1), section),
        (true, true) if section + 1 < groups.len() => (None, section + 1),
        // La última de la anterior: el mismo sitio, sin contarla a ella.
        (false, true) if section > 0 => (Some(from), section - 1),
        _ => return false,
    };
    place(doc, selection, id, to, section);
    true
}

fn change(tab: &Rc<Tab>, label: &str, run: impl FnOnce(&mut Presentation, &mut Selection)) {
    engine::change(tab.uid.get(), label, run);
    tab.update();
    tab.sidebar.focus_current();
}

/// Las acciones de los menús. Las de una sección reciben su número.
pub fn install(tab: &Weak<Tab>, group: &gio::SimpleActionGroup) -> gio::SimpleAction {
    let add_here = gio::SimpleAction::new("section-add", None);
    add_here.connect_activate({
        let tab = tab.clone();
        move |_, _| {
            let Some(tab) = tab.upgrade() else { return };
            let Some(index) = engine::read(tab.uid.get(), |d| d.selection.slide) else {
                return;
            };
            let weak = Rc::downgrade(&tab);
            ui::ask_name(&tab.root, t!("New Section"), "", move |name| {
                if let Some(tab) = weak.upgrade() {
                    change(&tab, "Add Section", |doc, _| add(doc, index, &name));
                }
            });
        }
    });
    group.add_action(&add_here);
    let on = |name: &str, run: fn(&Rc<Tab>, usize)| {
        let action = gio::SimpleAction::new(name, Some(glib::VariantTy::UINT32));
        let tab = tab.clone();
        action.connect_activate(move |_, i| {
            if let (Some(tab), Some(i)) = (tab.upgrade(), i.and_then(|i| i.get::<u32>())) {
                run(&tab, i as usize);
            }
        });
        group.add_action(&action);
    };
    on("section-rename", |tab, i| {
        let old = engine::read(tab.uid.get(), |d| {
            d.doc.sections.get(i).map(|s| s.name.clone())
        });
        let Some(old) = old.flatten() else { return };
        let weak = Rc::downgrade(tab);
        ui::ask_name(&tab.root, t!("Rename Section"), &old, move |name| {
            if let Some(tab) = weak.upgrade() {
                change(&tab, "Rename Section", |doc, _| {
                    if let Some(section) = doc.sections.get_mut(i) {
                        section.name = name;
                    }
                });
            }
        });
    });
    on("section-up", |tab, i| {
        if let Some(j) = i.checked_sub(1) {
            change(tab, "Move Section", |doc, s| swap(doc, s, i, j));
        }
    });
    on("section-down", |tab, i| {
        change(tab, "Move Section", |doc, s| swap(doc, s, i, i + 1));
    });
    on("section-remove", |tab, i| {
        change(tab, "Remove Section", |doc, _| remove(doc, i));
    });
    add_here
}

/// ¿Puede empezar una sección en la diapositiva actual? No, si ya empieza una.
pub fn can_add(uid: u64) -> bool {
    engine::read(uid, |d| {
        let here = |g: &Group| g.count > 0 && g.start == d.selection.slide;
        !groups(&d.doc).iter().any(here)
    }) == Some(true)
}

/// El nombre de una sección encima de sus miniaturas. Al pulsarlo se abre su menú.
pub fn heading(groups: &[Group], i: usize) -> gtk::MenuButton {
    let label = gtk::Label::builder()
        .label(&groups[i].name)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .xalign(0.0)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    content.append(&label);
    content.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
    let button = gtk::MenuButton::builder()
        .child(&content)
        .css_classes(["flat", "section-name"])
        .halign(gtk::Align::Start)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "{}: {}",
        t!("Section"),
        groups[i].name
    ))]);
    // El menú no se hace hasta que se abre.
    let last = i + 1 == groups.len();
    button.set_create_popup_func(move |button| {
        let item = |menu: &gio::Menu, label: &str, action: &str, on: bool| {
            let item = gio::MenuItem::new(Some(label), None);
            // Una acción que no existe sale en gris.
            let action = if on { action } else { "deck.none" };
            item.set_action_and_target_value(Some(action), Some(&(i as u32).to_variant()));
            menu.append_item(&item);
        };
        let menu = gio::Menu::new();
        let main = gio::Menu::new();
        item(&main, t!("Rename…"), "deck.section-rename", true);
        item(&main, t!("Move Up"), "deck.section-up", i > 0);
        item(&main, t!("Move Down"), "deck.section-down", !last);
        menu.append_section(None, &main);
        let end = gio::Menu::new();
        item(&end, t!("Remove Section"), "deck.section-remove", true);
        menu.append_section(None, &end);
        button.set_menu_model(Some(&menu));
        if let Some(popover) = button.popover() {
            popover.set_halign(gtk::Align::Start);
            popover.set_has_arrow(false);
        }
    });
    button
}

/// Lo que cambia al enseñarlas, para no rehacer los nombres en cada tecla.
pub fn same(a: &Arc<Presentation>, b: &Arc<Presentation>) -> bool {
    Arc::ptr_eq(a, b)
        || a.sections == b.sections
            && a.slides.len() == b.slides.len()
            && a.slides.iter().zip(&b.slides).all(|(a, b)| a.id == b.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn deck(slides: usize) -> u64 {
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.active().unwrap().uid
        });
        for _ in 1..slides {
            engine::run(uid, "slide.new", json!({})).unwrap();
        }
        uid
    }

    fn shape(uid: u64) -> Vec<(String, usize)> {
        let doc = engine::read(uid, |d| d.doc.clone()).unwrap();
        let groups = groups(&doc);
        groups.into_iter().map(|g| (g.name, g.count)).collect()
    }

    fn named(list: &[(&str, usize)]) -> Vec<(String, usize)> {
        list.iter().map(|(n, c)| ((*n).into(), *c)).collect()
    }

    /// Con el teclado, una diapositiva recorre las secciones de un extremo al otro y vuelve.
    #[test]
    fn a_slide_walks_through_the_sections() {
        let uid = deck(4);
        engine::change(uid, "Add Section", |d, _| add(d, 2, "B")).unwrap();
        engine::change(uid, "Add Section", |d, _| add(d, 3, "C")).unwrap();
        let first = engine::read(uid, |d| d.doc.slides[0].id).unwrap();
        let place = || {
            let found = engine::read(uid, |d| {
                let index = d.doc.slide_index(first).unwrap();
                (index, at(&groups(&d.doc), index).unwrap())
            });
            found.unwrap()
        };
        let walk = |down| {
            let mut seen = vec![place()];
            while engine::step(uid, "Move Slide", |d, s| {
                shift(d, s, place_of(d, first), down).then_some(())
            })
            .is_some()
            {
                seen.push(place());
            }
            seen
        };
        let down = walk(true);
        assert_eq!(down, [(0, 0), (1, 0), (1, 1), (2, 1), (2, 2), (3, 2)]);
        let mut up = walk(false);
        up.reverse();
        assert_eq!(up, down);
    }

    fn place_of(doc: &Presentation, id: SlideId) -> usize {
        doc.slide_index(id).unwrap()
    }

    #[test]
    fn sections_are_added_moved_and_removed() {
        let uid = deck(6);
        let order = || {
            engine::read(uid, |d| {
                d.doc.slides.iter().map(|s| s.id.0).collect::<Vec<_>>()
            })
            .unwrap()
        };
        let before = order();
        engine::change(uid, "Add Section", |d, _| add(d, 2, "B")).unwrap();
        assert_eq!(shape(uid), named(&[(t!("Start"), 2), ("B", 4)]));
        engine::change(uid, "Add Section", |d, _| add(d, 5, "C")).unwrap();
        assert_eq!(shape(uid), named(&[(t!("Start"), 2), ("B", 3), ("C", 1)]));
        // La diapositiva actual viaja con su sección.
        engine::run(uid, "slide.go", json!({"index": 5})).unwrap();
        engine::change(uid, "Move Section", |d, s| swap(d, s, 2, 1)).unwrap();
        assert_eq!(shape(uid), named(&[(t!("Start"), 2), ("C", 1), ("B", 3)]));
        assert_eq!(engine::read(uid, |d| d.selection.slide), Some(2));
        assert_eq!(order()[2], before[5]);
        engine::change(uid, "Remove Section", |d, _| remove(d, 0)).unwrap();
        assert_eq!(shape(uid), named(&[("C", 3), ("B", 3)]));
        for _ in 0..4 {
            engine::run(uid, "edit.undo", json!({})).unwrap();
        }
        assert!(shape(uid).is_empty() && order() == before);
    }

    #[test]
    fn a_slide_can_change_section_without_moving() {
        let uid = deck(4);
        engine::change(uid, "Add Section", |d, _| add(d, 2, "B")).unwrap();
        let id = engine::read(uid, |d| d.doc.slides[1].id).unwrap();
        engine::change(uid, "Move Slide", |d, s| place(d, s, id, None, 1)).unwrap();
        assert_eq!(shape(uid), named(&[(t!("Start"), 1), ("B", 3)]));
        assert_eq!(engine::read(uid, |d| d.doc.slide_index(id)), Some(Some(1)));
        // Y una sección se puede quedar vacía y volver a llenarse.
        let id = engine::read(uid, |d| d.doc.slides[0].id).unwrap();
        engine::change(uid, "Move Slide", |d, s| place(d, s, id, Some(3), 1)).unwrap();
        assert_eq!(shape(uid), named(&[(t!("Start"), 0), ("B", 4)]));
        assert_eq!(engine::read(uid, |d| d.doc.slide_index(id)), Some(Some(3)));
        engine::change(uid, "Move Slide", |d, s| place(d, s, id, None, 0)).unwrap();
        assert_eq!(shape(uid), named(&[(t!("Start"), 1), ("B", 3)]));
    }

    #[test]
    fn slides_left_out_join_the_section_before() {
        let uid = deck(4);
        engine::change(uid, "x", |d, _| {
            let id = d.slides[2].id;
            d.sections = ["A", "B"]
                .map(|name| Section {
                    name: name.into(),
                    slides: if name == "B" { vec![id] } else { vec![] },
                })
                .to_vec();
        })
        .unwrap();
        let seen = shape(uid);
        assert_eq!(seen, named(&[("A", 2), ("B", 2)]));
        // Guardar y abrir da lo mismo.
        let doc = engine::read(uid, |d| d.doc.clone()).unwrap();
        let bytes = deckcraft_engine::cmd::file::save_bytes(&doc, "pptx").unwrap();
        let again = deckcraft_engine::cmd::file::loaded_file("a.pptx", &bytes).unwrap();
        let again: Vec<_> = groups(&again.doc)
            .into_iter()
            .map(|g| (g.name, g.count))
            .collect();
        assert_eq!(again, seen);
    }

    /// Con archivos reales: `PETAL_SECTIONS=<carpeta> cargo test sections_from_real -- --ignored`.
    #[test]
    #[ignore]
    fn sections_from_real_files_survive_a_change() {
        use deckcraft_engine::cmd::file;
        let folder = std::env::var("PETAL_SECTIONS").unwrap();
        let mut seen = 0;
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            let Ok(loaded) = file::loaded_file("a.pptx", &bytes) else {
                continue;
            };
            let (before, mut doc) = (groups(&loaded.doc), loaded.doc.clone());
            if before.is_empty() {
                continue;
            }
            seen += 1;
            settle(&mut doc);
            assert_eq!(groups(&doc), before, "{}", path.display());
            let mut selection = Selection::default();
            let last = before.len() - 1;
            swap(&mut doc, &mut selection, 0, last);
            add(&mut doc, 1, "Nueva");
            remove(&mut doc, last);
            let now = groups(&doc);
            let bytes = file::save_bytes(&doc, "pptx").unwrap();
            let again = file::loaded_file("a.pptx", &bytes).unwrap().doc;
            assert_eq!(groups(&again), now, "{}", path.display());
            assert_eq!(again.slides.len(), loaded.doc.slides.len());
            assert_eq!(again.custom_shows.len(), loaded.doc.custom_shows.len());
        }
        println!("{seen} presentaciones con secciones");
        assert!(seen > 0);
    }
}
