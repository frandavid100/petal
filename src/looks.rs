//! Otra combinación de colores u otras letras para toda la presentación.
//!
//! Solo cambia el tema: lo que alguien coloreó a mano, o escribió con una letra concreta, se queda
//! como está. No se usan `design.colors` ni `design.fonts`, las órdenes del motor: cambian solo el
//! patrón de la diapositiva a la vista, y las letras con nombre pierden las de otras escrituras.
use std::{rc::Weak, sync::Arc};

use adw::prelude::*;
use deckcraft_engine::{
    DocState, Target,
    model::{
        Master, Presentation, SchemeSlot, ShapeKind, TextBody, resolve,
        theme::{FontScheme, builtin_color_schemes},
        walk,
    },
};
use gtk::{cairo, gio, glib};

use crate::{colors, engine, t, tab::Tab};

/// Las combinaciones del motor que se ofrecen, con su nombre en él. Las demás se parecen mucho a
/// alguna de estas.
const COLORS: [&str; 11] = [
    "DeckCraft",
    "Slate",
    "Ocean",
    "Harbor",
    "Meadow",
    "Ember",
    "Sunset",
    "Coral Reef",
    "Berry",
    "Grayscale",
    "Nocturne",
];

/// Las letras de los títulos y las del texto. Todas están en PowerPoint, y aquí se ven iguales con
/// las libres que miden lo mismo, que son las que Petal lleva consigo.
const FONTS: [(&str, &str); 5] = [
    ("Calibri", "Calibri"),
    ("Cambria", "Calibri"),
    ("Arial", "Arial"),
    ("Times New Roman", "Arial"),
    ("Times New Roman", "Times New Roman"),
];

const COLORS_STEP: &str = "Theme Colors";
const FONTS_STEP: &str = "Theme Fonts";

type Scheme = deckcraft_engine::model::ColorScheme;

/// Los colores y las letras que trae el archivo en cada patrón. Los de ahora, si no se sabe.
fn originals(uid: u64) -> Vec<(Scheme, FontScheme)> {
    engine::with(uid, |s| {
        let Ok(d) = s.doc_mut() else { return vec![] };
        // El motor solo dice los del patrón que se está viendo.
        let target = d.selection.target;
        let found = (0..d.doc.masters.len()).map(|master| {
            d.selection.target = Target::Master { master };
            match d.opened_design_schemes() {
                Some((colors, fonts)) => (colors.clone(), fonts.clone()),
                None => {
                    let theme = &d.doc.masters[master].theme;
                    (theme.colors.clone(), theme.fonts.clone())
                }
            }
        });
        let found = found.collect();
        d.selection.target = target;
        found
    })
}

fn scheme(name: &str) -> Option<Scheme> {
    builtin_color_schemes().into_iter().find(|c| c.name == name)
}

/// Cambia todos los patrones en un paso. Al probar varios seguidos, deshacer vuelve a como estaba
/// antes del primero.
fn change(uid: u64, step: &str, set: impl Fn(usize, &mut Master)) -> Result<(), String> {
    let changed = |d: &DocState| {
        let masters = d.doc.masters.iter().enumerate();
        masters.into_iter().any(|(i, master)| {
            let mut new = (**master).clone();
            set(i, &mut new);
            new.theme != master.theme
        })
    };
    if engine::read(uid, changed) != Some(true) {
        return Ok(());
    }
    let last = engine::read(uid, |d| d.history.undo.last().map(|h| h.label == step)).flatten();
    if last == Some(true) {
        engine::run(uid, "edit.undo", serde_json::json!({}))?;
        // Puede que con eso ya esté como se pide.
        if engine::read(uid, changed) != Some(true) {
            return Ok(());
        }
    }
    engine::change(uid, step, |doc, _| {
        for (i, master) in doc.masters.iter_mut().enumerate() {
            set(i, Arc::make_mut(master));
        }
    });
    Ok(())
}

/// Pone esa combinación de colores o, sin nombre, la que trae el archivo.
pub fn set_colors(uid: u64, name: Option<&str>) -> Result<(), String> {
    let originals = originals(uid);
    let chosen = name.and_then(scheme);
    change(uid, COLORS_STEP, |i, master| {
        let Some(new) = chosen.as_ref().or(originals.get(i).map(|(c, _)| c)) else {
            return;
        };
        // Los colores con nombre propio que añade el archivo no son del juego: se quedan.
        master.theme.colors.name = new.name.clone();
        master.theme.colors.colors = new.colors;
    })
}

/// Pone esas letras o, sin ellas, las que trae el archivo. Las de otras escrituras se quedan.
pub fn set_fonts(uid: u64, pair: Option<(&str, &str)>) -> Result<(), String> {
    let originals = originals(uid);
    change(uid, FONTS_STEP, |i, master| {
        let fonts = &mut master.theme.fonts;
        if let Some((titles, text)) = pair {
            fonts.name = name_of((titles, text));
            fonts.major.latin = titles.into();
            fonts.minor.latin = text.into();
        } else if let Some((_, original)) = originals.get(i) {
            *fonts = original.clone();
        }
    })
}

/// Cuántas letras de las diapositivas siguen al tema, y cuántas tienen una letra concreta.
fn written_with(doc: &Presentation) -> (usize, usize) {
    let (mut theme, mut own) = (0, 0);
    for slide in &doc.slides {
        let Some(ctx) = resolve::Ctx::for_slide(doc, slide) else {
            continue;
        };
        walk(&slide.shapes, &mut |shape, _| {
            let mut count = |body: &TextBody| {
                for paragraph in &body.paragraphs {
                    for run in &paragraph.runs {
                        let n = run.text.chars().filter(|c| !c.is_whitespace()).count();
                        let font = resolve::run(&ctx, shape, paragraph, &run.props).font;
                        if font.is_none_or(|f| f.starts_with('+')) {
                            theme += n;
                        } else {
                            own += n;
                        }
                    }
                }
            };
            if let Some(text) = &shape.text {
                count(text);
            }
            if let ShapeKind::Table(table) = &shape.kind {
                let cells = table.rows.iter().flat_map(|row| &row.cells);
                cells.for_each(|cell| count(&cell.text));
            }
        });
    }
    (theme, own)
}

/// Qué parte del texto no va a cambiar, si se nota: sin decirlo, parecería que no funciona.
fn kept(doc: &Presentation) -> Option<&'static str> {
    let (theme, own) = written_with(doc);
    match (theme, own) {
        (_, 0) => None,
        (0, _) => Some(t!("The text has its own fonts and won’t change.")),
        _ if own > theme => Some(t!("Most of the text has its own fonts and won’t change.")),
        _ if own * 10 >= theme + own => {
            Some(t!("Some of the text has its own fonts and won’t change."))
        }
        _ => None,
    }
}

fn name_of((titles, text): (&str, &str)) -> String {
    if titles == text {
        titles.into()
    } else {
        format!("{titles} + {text}")
    }
}

/// El contenido del submenú. Se crea la primera vez que se ve.
pub fn menu(tab: &Weak<Tab>) -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("looks");
    let tab = tab.clone();
    root.connect_map(move |root| {
        if let Some(tab) = tab.upgrade() {
            fill(root, &tab);
        }
    });
    root
}

pub fn submenu() -> gio::Menu {
    let menu = gio::Menu::new();
    let item = gio::MenuItem::new(None, None);
    item.set_attribute_value("custom", Some(&"looks".to_variant()));
    menu.append_item(&item);
    menu
}

fn fill(root: &gtk::Box, tab: &std::rc::Rc<Tab>) {
    // Al elegir algo, lo que tiene el foco se cambia por otro igual y lo conserva.
    let focus = focused(root);
    while let Some(child) = root.first_child() {
        root.remove(&child);
    }
    let uid = tab.uid.get();
    let originals = originals(uid);
    let Some(Some((at, master))) = engine::read(uid, |d| {
        let master = colors::master(d)?;
        let at = d.doc.masters.iter().position(|m| m.id == master.id)?;
        Some((at, master.clone()))
    }) else {
        return;
    };
    let Some((own_colors, own_fonts)) = originals.get(at) else {
        return;
    };

    root.append(&caption(t!("Colors")));
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .css_classes(["looks-colors"])
        .build();
    let choices = COLORS.iter().filter_map(|name| scheme(name));
    let choices = choices.filter(|c| c.colors != own_colors.colors);
    let mut all = vec![(None, own_colors.clone())];
    all.extend(choices.map(|c| (Some(c.name.clone()), c)));
    for (i, (name, scheme)) in all.into_iter().enumerate() {
        let label = match name.as_deref() {
            None => t!("Original"),
            Some(name) => color_name(name),
        };
        let current = scheme.colors == master.theme.colors.colors;
        let seen = master.scheme_of(&scheme, &master.color_map);
        let button = choice(&swatch(seen), label, current);
        button.add_css_class("looks-color");
        button.set_tooltip_text(Some(label));
        connect(&button, root, tab, move |uid| {
            set_colors(uid, name.as_deref())
        });
        grid.attach(&button, i as i32 % 4, i as i32 / 4, 1, 1);
    }
    root.append(&grid);

    root.append(&caption(t!("Fonts")));
    if let Some(note) = engine::read(uid, |d| kept(&d.doc)).flatten() {
        let note = gtk::Label::builder()
            .label(note)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(30)
            .css_classes(["caption", "dim-label", "looks-note"])
            .build();
        root.append(&note);
    }
    let own = (&*own_fonts.major.latin, &*own_fonts.minor.latin);
    let now = &master.theme.fonts;
    let now = (&*now.major.latin, &*now.minor.latin);
    let others = FONTS.iter().filter(|pair| **pair != own);
    for (pair, (titles, text)) in
        std::iter::once((None, own)).chain(others.map(|pair| (Some(*pair), *pair)))
    {
        let sample = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        sample.append(&written(titles, true));
        if titles != text {
            sample.append(&written(text, false));
        }
        let mut label = name_of((titles, text));
        if pair.is_none() {
            let note = gtk::Label::new(Some(t!("Original")));
            note.add_css_class("dim-label");
            note.set_hexpand(true);
            note.set_halign(gtk::Align::End);
            sample.append(&note);
            label = format!("{}: {label}", t!("Original"));
        }
        let current = (titles, text) == now;
        if current {
            let check = gtk::Image::from_icon_name("object-select-symbolic");
            check.set_hexpand(pair.is_some());
            check.set_halign(gtk::Align::End);
            sample.append(&check);
        }
        let button = choice(&sample, &label, current);
        button.add_css_class("menu-row");
        connect(&button, root, tab, move |uid| set_fonts(uid, pair));
        root.append(&button);
    }
    if let Some(button) = focus.and_then(|i| buttons(root).into_iter().nth(i)) {
        button.grab_focus();
    }
}

fn buttons(root: &gtk::Box) -> Vec<gtk::Widget> {
    let mut found = vec![];
    let mut next = root.first_child();
    while let Some(child) = next {
        next = child.next_sibling();
        if child.is::<gtk::Grid>() {
            let mut cell = child.first_child();
            while let Some(button) = cell {
                cell = button.next_sibling();
                found.push(button);
            }
        } else if child.is::<gtk::Button>() {
            found.push(child);
        }
    }
    found
}

fn focused(root: &gtk::Box) -> Option<usize> {
    buttons(root).iter().position(|b| b.has_focus())
}

fn caption(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["heading", "looks-caption"])
        .build()
}

fn choice(child: &impl IsA<gtk::Widget>, label: &str, current: bool) -> gtk::Button {
    let button = gtk::Button::builder()
        .child(child)
        .accessible_role(gtk::AccessibleRole::Radio)
        .focus_on_click(false)
        .css_classes(["flat"])
        .build();
    if current {
        button.add_css_class("current");
    }
    let state = if current {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    };
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.update_state(&[gtk::accessible::State::Checked(state)]);
    button
}

/// Aplica `set` y deja el menú abierto, para ver el resultado y probar otra.
fn connect(
    button: &gtk::Button,
    root: &gtk::Box,
    tab: &std::rc::Rc<Tab>,
    set: impl Fn(u64) -> Result<(), String> + 'static,
) {
    button.connect_clicked(glib::clone!(
        #[weak]
        root,
        #[weak]
        tab,
        move |_| {
            if let Err(error) = set(tab.uid.get()) {
                eprintln!("petal: {error}");
            }
            tab.changed();
            // El botón no se puede quitar mientras atiende su clic.
            glib::idle_add_local_once(move || fill(&root, &tab));
        }
    ));
}

fn written(family: &str, title: bool) -> gtk::Label {
    let attributes = gtk::pango::AttrList::new();
    // La que mide lo mismo, por si el sistema no sabe cuál es.
    let twin = match family {
        "Calibri" => ", Carlito",
        "Cambria" => ", Caladea",
        "Arial" => ", Liberation Sans",
        "Times New Roman" => ", Liberation Serif",
        _ => "",
    };
    attributes.insert(gtk::pango::AttrString::new_family(&format!(
        "{family}{twin}"
    )));
    if title {
        attributes.insert(gtk::pango::AttrInt::new_weight(gtk::pango::Weight::Bold));
    }
    gtk::Label::builder()
        .label(family)
        .attributes(&attributes)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

/// Una diapositiva pequeña con el fondo, el texto y los seis colores.
fn swatch(scheme: Scheme) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(56)
        .content_height(34)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let (w, h) = (f64::from(w), f64::from(h));
        let color = |slot| {
            let c = scheme.get(slot);
            cr.set_source_rgb(
                f64::from(c.r) / 255.0,
                f64::from(c.g) / 255.0,
                f64::from(c.b) / 255.0,
            );
        };
        rounded(cr, 0.5, 0.5, w - 1.0, h - 1.0, 4.0);
        color(SchemeSlot::Lt1);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.45);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        // Un título y una línea de texto.
        color(SchemeSlot::Dk2);
        rounded(cr, 7.0, 7.0, 26.0, 4.0, 2.0);
        let _ = cr.fill();
        color(SchemeSlot::Dk1);
        rounded(cr, 7.0, 14.0, 18.0, 2.0, 1.0);
        let _ = cr.fill();
        let accents = [
            SchemeSlot::Accent1,
            SchemeSlot::Accent2,
            SchemeSlot::Accent3,
            SchemeSlot::Accent4,
            SchemeSlot::Accent5,
            SchemeSlot::Accent6,
        ];
        let side = (w - 14.0) / 6.0;
        for (i, slot) in accents.into_iter().enumerate() {
            color(slot);
            cr.rectangle(7.0 + side * i as f64, h - 13.0, side, 7.0);
            let _ = cr.fill();
        }
    });
    area
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    let corners = [
        (x + w - r, y + r, -90.0_f64),
        (x + w - r, y + h - r, 0.0),
        (x + r, y + h - r, 90.0),
        (x + r, y + r, 180.0),
    ];
    for (cx, cy, from) in corners {
        cr.arc(cx, cy, r, from.to_radians(), (from + 90.0).to_radians());
    }
    cr.close_path();
}

fn color_name(name: &str) -> &'static str {
    match name {
        "DeckCraft" => t!("Basic"),
        "Slate" => t!("Slate"),
        "Ocean" => t!("Ocean"),
        "Harbor" => t!("Harbor"),
        "Meadow" => t!("Meadow"),
        "Ember" => t!("Ember"),
        "Sunset" => t!("Sunset"),
        "Coral Reef" => t!("Coral Reef"),
        "Berry" => t!("Berry"),
        "Grayscale" => t!("Grayscale"),
        _ => t!("Nocturne"),
    }
}

#[cfg(test)]
mod tests;
