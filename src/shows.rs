//! Qué se presenta y cómo acaba: todas las diapositivas o una selección con nombre, y si se repite.
//! Se guarda en el archivo, como en PowerPoint («presentación personalizada»).
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};

use adw::prelude::*;
use deckcraft_engine::model::{
    CustomShow, Presentation, Shape, ShapeKind, SlideId,
    text::{Action, Hyperlink, TextBody},
};
use gtk::{gio, glib};
use serde_json::json;

use crate::{engine, t, tab::Tab};

/// Los valores del menú que no son el número de una selección.
const ALL: i32 = -1;
const RANGE: i32 = -2;

/// Lo que enseñan los menús.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    names: Vec<String>,
    range: Option<(u32, u32)>,
    chosen: i32,
    looping: bool,
}

impl Shown {
    fn of(doc: &Presentation) -> Self {
        let show = &doc.show;
        let names: Vec<String> = doc.custom_shows.iter().map(|s| s.name.clone()).collect();
        let custom = show
            .custom_show
            .as_ref()
            .and_then(|name| names.iter().position(|n| n == name));
        Self {
            chosen: match (custom, show.range) {
                (Some(i), _) => i as i32,
                (None, Some(_)) => RANGE,
                _ => ALL,
            },
            names,
            range: show.range,
            looping: deckcraft_anim::looping(doc),
        }
    }
}

pub struct Shows {
    /// La sección de los menús de presentar.
    pub menu: gio::Menu,
    choices: gio::Menu,
    repeat: gio::SimpleAction,
    choose: gio::SimpleAction,
    edit: gio::SimpleAction,
    shown: RefCell<Option<Shown>>,
}

impl Shows {
    pub fn new(tab: &Weak<Tab>, group: &gio::SimpleActionGroup) -> Self {
        let this = Self {
            menu: gio::Menu::new(),
            choices: gio::Menu::new(),
            repeat: gio::SimpleAction::new_stateful("show-repeat", None, &false.to_variant()),
            choose: gio::SimpleAction::new_stateful(
                "show-slides",
                Some(glib::VariantTy::INT32),
                &ALL.to_variant(),
            ),
            edit: gio::SimpleAction::new("show-edit", None),
            shown: RefCell::default(),
        };
        this.menu
            .append_submenu(Some(t!("Slides to Present")), &this.choices);
        this.menu
            .append(Some(t!("Repeat Until Esc")), Some("deck.show-repeat"));
        let on = |action: &gio::SimpleAction, run: fn(&Rc<Tab>, Option<i32>)| {
            let tab = tab.clone();
            action.connect_activate(move |_, value| {
                if let Some(tab) = tab.upgrade() {
                    run(&tab, value.and_then(|v| v.get()));
                }
            });
            group.add_action(action);
        };
        on(&this.repeat, |tab, _| {
            let doc = engine::read(tab.uid.get(), |d| d.doc.clone());
            let Some(doc) = doc else { return };
            let params = if deckcraft_anim::looping(&doc) {
                // En un quiosco se repite siempre: deja de serlo.
                let kind = match doc.show.show_type.as_str() {
                    "kiosk" => "speaker",
                    other => other,
                };
                json!({"loop": false, "type": kind})
            } else {
                json!({"loop": true})
            };
            tab.command("show.setup", params);
        });
        on(&this.choose, |tab, value| {
            let names = engine::read(tab.uid.get(), |d| Shown::of(&d.doc).names);
            match (value, names) {
                (Some(ALL), _) => tab.command("show.setup", json!({"all": true})),
                (Some(i), Some(names)) => {
                    if let Some(name) = usize::try_from(i).ok().and_then(|i| names.get(i)) {
                        tab.command("show.setup", json!({"custom": name}));
                    }
                }
                _ => {}
            }
        });
        on(&this.edit, |tab, _| {
            let chosen = engine::read(tab.uid.get(), |d| Shown::of(&d.doc).chosen);
            if let Some(Ok(i)) = chosen.map(usize::try_from) {
                open(tab, Some(i));
            }
        });
        on(&gio::SimpleAction::new("show-new", None), |tab, _| {
            open(tab, None)
        });
        this
    }

    /// Pone los menús como el documento.
    pub fn sync(&self, uid: u64) {
        let Some(now) = engine::read(uid, |d| Shown::of(&d.doc)) else {
            return;
        };
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        self.repeat.set_state(&now.looping.to_variant());
        self.choose.set_state(&now.chosen.to_variant());
        self.edit.set_enabled(now.chosen >= 0);
        self.choices.remove_all();
        let list = gio::Menu::new();
        let item = |label: &str, value: i32| {
            let item = gio::MenuItem::new(None, None);
            // Los nombres vienen del archivo: un guion bajo no es un atajo.
            item.set_label(Some(&label.replace('_', "__")));
            item.set_action_and_target_value(Some("deck.show-slides"), Some(&value.to_variant()));
            list.append_item(&item);
        };
        item(t!("All"), ALL);
        if let Some((from, to)) = now.range {
            item(
                &t!("From {first} to {last}")
                    .replace("{first}", &from.to_string())
                    .replace("{last}", &to.to_string()),
                RANGE,
            );
        }
        for (i, name) in now.names.iter().enumerate() {
            item(name, i as i32);
        }
        self.choices.append_section(None, &list);
        let end = gio::Menu::new();
        end.append(Some(t!("New Selection…")), Some("deck.show-new"));
        end.append(Some(t!("Edit Selection…")), Some("deck.show-edit"));
        self.choices.append_section(None, &end);
        self.shown.replace(Some(now));
    }
}

/// Las diapositivas de una selección al cambiar las casillas. Se respetan el orden y las repetidas
/// que trajera; las nuevas van detrás de la que llevan delante en la presentación.
fn merge(old: &[SlideId], picked: &HashSet<SlideId>, deck: &[SlideId]) -> Vec<SlideId> {
    let mut slides: Vec<SlideId> = old.iter().copied().filter(|s| picked.contains(s)).collect();
    for (i, id) in deck.iter().enumerate() {
        if !picked.contains(id) || slides.contains(id) {
            continue;
        }
        let before = deck[..i]
            .iter()
            .rev()
            .find_map(|b| slides.iter().rposition(|s| s == b));
        slides.insert(before.map_or(0, |at| at + 1), *id);
    }
    slides
}

/// Guarda la selección `index`, o una nueva, y la deja elegida.
fn save(doc: &mut Presentation, index: Option<usize>, name: &str, picked: &HashSet<SlideId>) {
    let deck: Vec<SlideId> = doc.slides.iter().map(|s| s.id).collect();
    match index.and_then(|i| doc.custom_shows.get_mut(i)) {
        Some(show) => {
            show.slides = merge(&show.slides, picked, &deck);
            let old = std::mem::replace(&mut show.name, name.into());
            if old != name {
                rename_links(doc, &old, name);
            }
        }
        None => doc.custom_shows.push(CustomShow {
            name: name.into(),
            slides: merge(&[], picked, &deck),
        }),
    }
    doc.show.custom_show = Some(name.into());
    doc.show.range = None;
}

/// Los enlaces llevan a una selección por su nombre.
fn rename_links(doc: &mut Presentation, old: &str, new: &str) {
    fn leads(link: Option<&Hyperlink>, old: &str) -> bool {
        link.is_some_and(|l| matches!(&l.action, Action::CustomShow { name, .. } if name == old))
    }
    fn bodies(shape: &mut Shape) -> Vec<&mut TextBody> {
        let mut all: Vec<&mut TextBody> = shape.text.iter_mut().collect();
        if let ShapeKind::Table(table) = &mut shape.kind {
            let cells = table.rows.iter_mut().flat_map(|r| &mut r.cells);
            all.extend(cells.map(|c| &mut c.text));
        }
        all
    }
    fn visit(shapes: &mut [Shape], run: &mut impl FnMut(&mut Option<Hyperlink>)) {
        for shape in shapes {
            run(&mut shape.click);
            run(&mut shape.hover);
            for paragraph in bodies(shape).into_iter().flat_map(|b| &mut b.paragraphs) {
                for text in &mut paragraph.runs {
                    run(&mut text.props.link);
                    run(&mut text.props.hover);
                }
            }
            if let Some(children) = shape.children_mut() {
                visit(children, run);
            }
        }
    }
    for slide in &mut doc.slides {
        // Solo se copian las diapositivas que tienen uno de esos enlaces.
        let mut changed = (**slide).clone();
        let mut found = false;
        visit(&mut changed.shapes, &mut |link| {
            if leads(link.as_ref(), old)
                && let Some(Hyperlink {
                    action: Action::CustomShow { name, .. },
                    ..
                }) = link
            {
                *name = new.into();
                found = true;
            }
        });
        if found {
            *slide = changed.into();
        }
    }
}

fn remove(doc: &mut Presentation, index: usize) {
    if index >= doc.custom_shows.len() {
        return;
    }
    let gone = doc.custom_shows.remove(index).name;
    if doc.show.custom_show.as_ref() == Some(&gone) {
        doc.show.custom_show = None;
    }
}

/// Las diapositivas que cabe elegir, con el texto de su fila.
fn rows(doc: &Presentation) -> Vec<(SlideId, String)> {
    let title = |i: usize| {
        let title = doc.slides[i].title();
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            t!("Slide {number}").replace("{number}", &(i + 1).to_string())
        } else {
            format!("{}. {title}", i + 1)
        }
    };
    let slides = doc.slides.iter().enumerate();
    slides.map(|(i, s)| (s.id, title(i))).collect()
}

/// La ventana para elegir las diapositivas de una selección.
fn open(tab: &Rc<Tab>, index: Option<usize>) {
    let uid = tab.uid.get();
    let Some(doc) = engine::read(uid, |d| d.doc.clone()) else {
        return;
    };
    let old = index.and_then(|i| doc.custom_shows.get(i));
    let taken: HashSet<String> = doc
        .custom_shows
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != index)
        .map(|(_, s)| s.name.clone())
        .collect();
    let name = adw::EntryRow::builder().title(t!("Name")).build();
    name.set_text(&match old {
        Some(show) => show.name.clone(),
        None => (1..)
            .map(|n| format!("{} {n}", t!("Selection")))
            .find(|name| !taken.contains(name))
            .unwrap_or_default(),
    });
    let named = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    named.append(&name);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let picked: HashSet<SlideId> = old
        .map(|s| s.slides.iter().copied().collect())
        .unwrap_or_default();
    let ratio = doc.slide_size.height / doc.slide_size.width.max(1.0);
    let pictures: HashMap<SlideId, gtk::Picture> = tab.sidebar.pictures();
    let mut checks = vec![];
    for ((id, title), slide) in rows(&doc).into_iter().zip(&doc.slides) {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Fill)
            .width_request(72)
            .height_request((72.0 * ratio) as i32)
            .valign(gtk::Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .margin_top(6)
            .margin_bottom(6)
            .css_classes(["slide-thumbnail"])
            .build();
        // La miniatura del panel, también si aún no está dibujada.
        if let Some(drawn) = pictures.get(&id) {
            drawn
                .bind_property("paintable", &picture, "paintable")
                .sync_create()
                .build();
        }
        let check = gtk::CheckButton::builder()
            .active(picked.contains(&id))
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(title)
            .title_lines(1)
            .activatable_widget(&check)
            .build();
        if slide.hidden {
            row.set_subtitle(t!("Hidden: skipped when presenting"));
            picture.set_opacity(0.35);
        }
        row.add_prefix(&picture);
        row.add_suffix(&check);
        list.append(&row);
        checks.push((id, check));
    }
    let checks = Rc::new(checks);

    let dialog = adw::Dialog::builder()
        .title(if old.is_some() {
            t!("Edit Selection")
        } else {
            t!("New Selection")
        })
        .content_width(460)
        .content_height(560)
        .build();
    let cancel = gtk::Button::with_label(t!("Cancel"));
    let accept = gtk::Button::builder()
        .label(t!("Save"))
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    header.pack_end(&accept);
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(18)
        .margin_start(12)
        .margin_end(12)
        .build();
    column.append(&named);
    column.append(&list);
    let body = adw::ToolbarView::new();
    body.add_top_bar(&header);
    body.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&column)
            .build(),
    ));
    dialog.set_child(Some(&body));

    let chosen = {
        let checks = Rc::downgrade(&checks);
        move || -> HashSet<SlideId> {
            let checks = checks.upgrade().unwrap_or_default();
            let on = checks.iter().filter(|(_, c)| c.is_active());
            on.map(|(id, _)| *id).collect()
        }
    };
    let check = Rc::new({
        let (name, accept, chosen) = (name.downgrade(), accept.downgrade(), chosen.clone());
        move || {
            if let (Some(name), Some(accept)) = (name.upgrade(), accept.upgrade()) {
                let text = name.text();
                let repeated = taken.contains(text.trim());
                if repeated {
                    name.add_css_class("error");
                } else {
                    name.remove_css_class("error");
                }
                let named = !text.trim().is_empty() && !repeated;
                accept.set_sensitive(named && !chosen().is_empty());
            }
        }
    });
    check();
    name.connect_changed({
        let check = check.clone();
        move |_| check()
    });
    for (_, button) in checks.iter() {
        let check = check.clone();
        button.connect_toggled(move |_| check());
    }
    let finish = {
        let (tab, dialog) = (Rc::downgrade(tab), dialog.downgrade());
        move |label: &str, run: &dyn Fn(&mut Presentation)| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
            let Some(tab) = tab.upgrade() else { return };
            if let Err(error) = engine::change(uid, label, |doc, _| run(doc)) {
                tab.refuse(&error);
            }
            tab.changed();
            tab.canvas.grab_focus();
        }
    };
    if let Some(index) = index.filter(|_| old.is_some()) {
        let delete = gtk::Button::builder()
            .label(t!("Delete Selection"))
            .css_classes(["destructive-action"])
            .halign(gtk::Align::Center)
            .build();
        column.append(&delete);
        let finish = finish.clone();
        delete.connect_clicked(move |_| {
            finish("Delete Custom Show", &|doc| remove(doc, index));
        });
    }
    accept.connect_clicked(glib::clone!(
        #[weak]
        name,
        #[strong]
        chosen,
        move |_| {
            let (name, picked) = (name.text().trim().to_owned(), chosen());
            finish("Custom Slide Show", &|doc| save(doc, index, &name, &picked));
        }
    ));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    // La ventana es la dueña de las casillas.
    let own = RefCell::new(Some(checks));
    dialog.connect_closed(move |_| drop(own.take()));
    dialog.present(Some(&tab.root));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[u32]) -> Vec<SlideId> {
        list.iter().map(|i| SlideId(*i)).collect()
    }

    #[test]
    fn a_selection_keeps_its_own_order() {
        let deck = ids(&[1, 2, 3, 4, 5]);
        let pick =
            |old: &[u32], new: &[u32]| merge(&ids(old), &ids(new).into_iter().collect(), &deck);
        assert_eq!(pick(&[], &[4, 2]), ids(&[2, 4]));
        // Con otro orden y una repetida: se añade la 3 y se quita la 1.
        assert_eq!(pick(&[5, 2, 1, 5], &[5, 2, 3]), ids(&[5, 2, 3, 5]));
        assert_eq!(pick(&[3], &[1, 3]), ids(&[1, 3]));
    }

    #[test]
    fn a_selection_is_saved_renamed_and_presented() {
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.active().unwrap().uid
        });
        for _ in 0..3 {
            engine::run(uid, "slide.new", json!({})).unwrap();
        }
        let doc = engine::read(uid, |d| d.doc.clone()).unwrap();
        let deck: Vec<SlideId> = doc.slides.iter().map(|s| s.id).collect();
        let picked: HashSet<SlideId> = [deck[1], deck[3]].into();
        engine::change(uid, "x", |doc, _| {
            save(doc, None, "Corta", &picked);
            let slide = std::sync::Arc::make_mut(&mut doc.slides[0]);
            slide.shapes[0].click = Some(Hyperlink {
                action: Action::CustomShow {
                    name: "Corta".into(),
                    returns: true,
                },
                tooltip: String::new(),
                sound: None,
                highlight_click: false,
                stop_sound: false,
                zoom_return: None,
                text_color: None,
            });
            save(doc, Some(0), "Breve", &picked);
        })
        .unwrap();
        engine::run(uid, "show.setup", json!({"loop": true})).unwrap();
        // Lo mismo después de guardar y abrir.
        let doc = engine::read(uid, |d| d.doc.clone()).unwrap();
        let bytes = deckcraft_engine::cmd::file::save_bytes(&doc, "pptx").unwrap();
        let doc = deckcraft_engine::cmd::file::loaded_file("a.pptx", &bytes)
            .unwrap()
            .doc;
        assert_eq!(deckcraft_anim::show_order(&doc), [1, 3]);
        let link = doc.slides[0].shapes[0].click.as_ref().unwrap();
        assert!(matches!(&link.action, Action::CustomShow { name, .. } if name == "Breve"));
        let shown = Shown::of(&doc);
        assert!(shown.looping && shown.chosen == 0 && shown.names == ["Breve"]);
        let mut doc = (*std::sync::Arc::new(doc)).clone();
        remove(&mut doc, 0);
        assert_eq!(Shown::of(&doc).chosen, ALL);
        assert_eq!(deckcraft_anim::show_order(&doc), [0, 1, 2, 3]);
    }
}
