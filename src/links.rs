//! Enlaces: ponerlos, cambiarlos y quitarlos en un texto o en un objeto. Llevan a una página, a un
//! correo o a otra diapositiva, que se guarda por su identidad: el enlace la sigue al moverla.
use std::rc::Rc;

use adw::prelude::*;
use deckcraft_engine::{
    DocState, TextSel,
    cmd::text::{body_of, format_range},
    model::{
        ShapeId, ShapeKind, Slide, edit, find_shape_mut,
        text::{Action, Hyperlink, Paragraph, TextBody, safe_url},
    },
    shapes_mut,
};
use gtk::glib;
use serde_json::json;

use crate::{engine, t, tab::Tab, ui};

/// Dónde va el enlace.
#[derive(Clone)]
enum Place {
    /// El trozo de texto entre las dos posiciones. Si son la misma, el enlace trae su texto.
    Text(TextSel, edit::Pos, edit::Pos),
    Objects(Vec<ShapeId>),
}

/// Lo que hay ahora en ese sitio.
#[derive(Debug, PartialEq)]
enum Now {
    Nothing,
    One(Hyperlink),
    /// Enlaces distintos, o solo en una parte.
    Mixed,
}

impl Now {
    fn of(links: impl Iterator<Item = Option<Hyperlink>>) -> Self {
        let mut links = links.map(|link| {
            // El color del texto no cambia adónde lleva.
            link.map(|link| Hyperlink {
                text_color: None,
                ..link
            })
        });
        let Some(first) = links.next() else {
            return Self::Nothing;
        };
        if links.any(|link| link != first) {
            return Self::Mixed;
        }
        first.map_or(Self::Nothing, Self::One)
    }
}

/// ¿Se puede poner aquí un enlace? Con `object`, en el objeto aunque se esté escribiendo en él.
pub fn possible(uid: u64, object: bool) -> bool {
    engine::read(uid, |d| place(d, object).is_some()) == Some(true)
}

fn place(d: &DocState, object: bool) -> Option<Place> {
    if let Some(text) = d.selection.text.as_ref().filter(|_| !object) {
        let body = body_of(d, text)?;
        let (a, b) = reach(body, text.ordered()).unwrap_or_else(|| format_range(d, text));
        return Some(Place::Text(text.clone(), a, b));
    }
    let ids = &d.selection.shapes;
    // PowerPoint no pone enlaces en las tablas, los gráficos ni los grupos enteros, y en un vídeo
    // el clic ya lo pone en marcha.
    let takes = |id: &ShapeId| {
        d.shape(*id).is_some_and(|s| {
            matches!(
                s.kind,
                ShapeKind::Shape | ShapeKind::Picture { .. } | ShapeKind::Connector { .. }
            )
        })
    };
    (!ids.is_empty() && ids.iter().all(takes)).then(|| Place::Objects(ids.clone()))
}

/// El enlace entero en el que está el cursor o lo elegido, aunque su formato cambie a mitad.
fn reach(body: &TextBody, (a, b): (edit::Pos, edit::Pos)) -> Option<(edit::Pos, edit::Pos)> {
    if a.0 != b.0 {
        return None;
    }
    let mut links: Vec<(usize, usize, Option<Hyperlink>)> = vec![];
    for (from, to, link) in spans(body.paragraphs.get(a.0)?) {
        let link = link.map(|link| Hyperlink {
            text_color: None,
            ..link.clone()
        });
        match links.last_mut().filter(|last| last.2 == link) {
            Some(last) => last.1 = to,
            None => links.push((from, to, link)),
        }
    }
    let (from, to, _) = links
        .iter()
        .find(|(from, to, link)| link.is_some() && *from <= a.1 && b.1 <= *to)?;
    Some(((a.0, *from), (a.0, *to)))
}

/// Los trozos de un párrafo: dónde empieza y acaba cada uno, y su enlace.
fn spans(paragraph: &Paragraph) -> impl Iterator<Item = (usize, usize, Option<&Hyperlink>)> {
    let mut at = 0;
    paragraph.runs.iter().map(move |run| {
        let from = at;
        at += run.char_len();
        (from, at, run.props.link.as_ref())
    })
}

fn now(d: &DocState, place: &Place) -> Now {
    match place {
        Place::Text(text, a, b) => {
            let Some(body) = body_of(d, text) else {
                return Now::Nothing;
            };
            let paragraphs = body.paragraphs.iter().enumerate();
            Now::of(
                paragraphs
                    .filter(|(i, _)| (a.0..=b.0).contains(i))
                    .flat_map(|(i, p)| {
                        let from = if i == a.0 { a.1 } else { 0 };
                        let to = if i == b.0 { b.1 } else { usize::MAX };
                        spans(p).filter(move |s| s.0 < to && s.1 > from && s.0 < s.1)
                    })
                    .map(|(_, _, link)| link.cloned()),
            )
        }
        Place::Objects(ids) => Now::of(
            ids.iter()
                .filter_map(|id| d.shape(*id))
                .map(|s| s.click.clone()),
        ),
    }
}

/// Pone el enlace, o lo quita con `None`. Del que había se conserva lo que aquí no se cambia,
/// como su sonido. `words` es el texto que se escribe si no hay ninguno al que ponérselo.
fn set(uid: u64, place: &Place, action: Option<Action>, words: &str) -> Result<(), String> {
    if let (Place::Text(_, a, b), Some(action)) = (place, &action)
        && a == b
    {
        let mut params = json!({"text": words});
        match action {
            Action::Url { url } => params["url"] = url.as_str().into(),
            Action::Slide { slide } => {
                let at = |d: &DocState| d.doc.slides.iter().position(|s| s.id == *slide);
                params["slide"] = engine::read(uid, at).flatten().into();
            }
            _ => {}
        }
        return engine::run(uid, "insert.hyperlink", params).map(|_| ());
    }
    let change = |link: &mut Option<Hyperlink>| {
        *link = action.clone().map(|action| renew(link.take(), action));
    };
    engine::step(uid, "Link", |doc, selection| {
        let shapes = shapes_mut(doc, selection)?;
        match place {
            Place::Objects(ids) => {
                for id in ids {
                    if let Some(shape) = find_shape_mut(shapes, *id) {
                        change(&mut shape.click);
                    }
                }
            }
            Place::Text(text, a, b) => {
                let shape = find_shape_mut(shapes, text.shape)?;
                let body = match (&mut shape.kind, text.cell) {
                    (ShapeKind::Table(table), Some((row, column))) => {
                        table.cell_mut(row, column).map(|cell| &mut cell.text)
                    }
                    _ => shape.text.as_mut(),
                };
                if let Some(body) = body {
                    edit::format(body, *a, *b, &|run| change(&mut run.link));
                    // La marca de fin de párrafo no se pulsa.
                    for paragraph in body.paragraphs.get_mut(a.0..=b.0).into_iter().flatten() {
                        paragraph.end_props.link = None;
                    }
                }
            }
        }
        Some(())
    });
    Ok(())
}

/// Para las pruebas al azar: lo mismo que el diálogo, sin abrirlo.
#[cfg(test)]
pub fn put(uid: u64, object: bool, action: Option<Action>) -> Option<()> {
    let place = engine::read(uid, |d| place(d, object)).flatten()?;
    set(uid, &place, action, "Enlace ñ").ok()
}

fn renew(old: Option<Hyperlink>, action: Action) -> Hyperlink {
    let Some(mut link) = old else {
        return Hyperlink {
            action,
            tooltip: String::new(),
            highlight_click: false,
            sound: None,
            stop_sound: false,
            zoom_return: None,
            text_color: None,
        };
    };
    if link.action != action {
        // Solo vale para la diapositiva a la que llevaba.
        link.zoom_return = None;
        // Algunos programas ponen de descripción la propia dirección.
        if matches!(&link.action, Action::Url { url } if *url == link.tooltip) {
            link.tooltip.clear();
        }
        link.action = action;
    }
    link
}

/// La dirección completa de lo escrito, o nada si no es una página ni un correo: lo demás no se
/// abre al presentar.
fn address(text: &str) -> Option<String> {
    let text = text.trim();
    let lower = text.to_lowercase();
    let web = lower.starts_with("http://") || lower.starts_with("https://");
    let full = if web || lower.starts_with("mailto:") {
        text.to_owned()
    } else if text.contains('@') && !text.contains(['/', ':']) {
        format!("mailto:{text}")
    } else {
        // Un nombre antes de los dos puntos es otro tipo de dirección; un número detrás, el puerto.
        let other = text
            .split_once(':')
            .is_some_and(|(_, rest)| !rest.starts_with(|c: char| c.is_ascii_digit()));
        let host = text.split(['/', '?', '#', ':']).next().unwrap_or_default();
        if other || !(host.trim_matches('.').contains('.') || host == "localhost") {
            return None;
        }
        format!("https://{text}")
    };
    let (_, rest) = full.split_once(':')?;
    let rest = rest.trim_start_matches('/');
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let name = &rest[..end];
    let bad = name.is_empty() || name.contains(char::is_whitespace);
    (!bad && safe_url(&full)).then(|| full.replace(char::is_whitespace, "%20"))
}

/// El título de cada diapositiva con su número, para elegir una.
fn slides(d: &DocState) -> Vec<String> {
    let name = |(i, slide): (usize, &std::sync::Arc<Slide>)| {
        let title = short(&slide.title(), 45);
        if title.is_empty() {
            slide_number(i)
        } else {
            format!("{}. {title}", i + 1)
        }
    };
    d.doc.slides.iter().enumerate().map(name).collect()
}

fn slide_number(i: usize) -> String {
    t!("Slide {number}").replace("{number}", &(i + 1).to_string())
}

/// El texto en una línea y, si es largo, cortado.
fn short(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text,
    }
}

/// Abre el diálogo del enlace de lo elegido.
pub fn open(tab: &Rc<Tab>, object: bool) {
    let uid = tab.uid.get();
    let found = engine::read(uid, |d| {
        let place = place(d, object)?;
        let words = match &place {
            Place::Text(text, a, b) if a != b => {
                edit::text_range(body_of(d, text)?, *a, *b).replace('\u{fffc}', "")
            }
            _ => String::new(),
        };
        let ids: Vec<_> = d.doc.slides.iter().map(|s| s.id).collect();
        // Se propone la siguiente a la que se está viendo.
        let next = (d.selection.slide + 1) % ids.len().max(1);
        Some((now(d, &place), place, words, slides(d), (ids, next)))
    });
    let Some((now, place, words, names, (ids, next))) = found.flatten() else {
        return;
    };
    let old = match &now {
        Now::One(link) => Some(link.action.clone()),
        _ => None,
    };
    let target = match &old {
        Some(Action::Slide { slide }) => Some(ids.iter().position(|id| id == slide)),
        _ => None,
    };
    let note = match (&now, &old) {
        (Now::Mixed, _) => t!("Part of the selection has another link. It will be replaced."),
        (_, Some(Action::Slide { .. })) if target == Some(None) => {
            t!("The slide this link led to no longer exists.")
        }
        (_, None | Some(Action::Url { .. } | Action::Slide { .. })) => "",
        _ => t!(
            "Clicking here already does something else, such as going to the next slide. A link will replace it."
        ),
    };
    let mut body = short(&words, 80);
    if !body.is_empty() {
        body = t!("“{text}”").replace("{text}", &body);
    }
    if !note.is_empty() {
        body = format!("{body}\n\n{note}").trim().to_owned();
    }

    let dialog = adw::AlertDialog::new(Some(t!("Link")), Some(&body));
    let content = ui::column(12);
    let text = gtk::Entry::new();
    text.set_placeholder_text(Some(t!("Link Text")));
    text.update_property(&[gtk::accessible::Property::Label(t!("Link Text"))]);
    text.set_activates_default(true);
    let fresh = matches!(&place, Place::Text(_, a, b) if a == b);
    text.set_visible(fresh);
    content.append(&text);
    let kind = gtk::DropDown::from_strings(&[t!("Web Page or Email"), t!("Another Slide")]);
    kind.update_property(&[gtk::accessible::Property::Label(t!("Leads To"))]);
    content.append(&kind);
    let url = gtk::Entry::new();
    url.set_placeholder_text(Some(t!("Web or email address")));
    url.update_property(&[gtk::accessible::Property::Label(t!("Web or email address"))]);
    url.set_input_purpose(gtk::InputPurpose::Url);
    url.set_activates_default(true);
    content.append(&url);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let slide = gtk::DropDown::from_strings(&names);
    slide.update_property(&[gtk::accessible::Property::Label(t!("Another Slide"))]);
    content.append(&slide);

    // Una dirección que no es de las de aquí, como la de un archivo, se queda si no se toca.
    let (shown, kept) = match &old {
        Some(Action::Url { url }) => {
            let plain = url.strip_prefix("mailto:").unwrap_or(url);
            let same = address(plain).as_ref() == Some(url);
            (if same { plain } else { url }.to_owned(), Some(url.clone()))
        }
        _ => Default::default(),
    };
    url.set_text(&shown);
    slide.set_selected(next as u32);
    if let Some(at) = target {
        kind.set_selected(1);
        slide.set_selected(at.map_or(gtk::INVALID_LIST_POSITION, |i| i as u32));
    }
    let chosen = {
        let (kind, url, slide) = (kind.clone(), url.clone(), slide.clone());
        move || {
            if kind.selected() == 1 {
                let slide = *ids.get(slide.selected() as usize)?;
                return Some(Action::Slide { slide });
            }
            let text = url.text();
            let url = match &kept {
                Some(kept) if text == shown => kept.clone(),
                _ => address(&text)?,
            };
            Some(Action::Url { url })
        }
    };

    dialog.set_extra_child(Some(&content));
    dialog.add_response("cancel", t!("Cancel"));
    if now != Now::Nothing {
        dialog.add_response("remove", t!("Remove Link"));
        dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    }
    dialog.add_response("save", t!("Save"));
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");

    let chosen = Rc::new(chosen);
    let check: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        kind,
        #[weak]
        url,
        #[weak]
        slide,
        #[strong]
        chosen,
        move || {
            url.set_visible(kind.selected() == 0);
            slide.set_visible(kind.selected() == 1);
            dialog.set_response_enabled("save", chosen().is_some());
        }
    ));
    check();
    url.connect_changed(glib::clone!(
        #[strong]
        check,
        move |_| check()
    ));
    for list in [&kind, &slide] {
        list.connect_selected_notify(glib::clone!(
            #[strong]
            check,
            move |_| check()
        ));
    }
    let focus: &gtk::Widget = if fresh {
        text.upcast_ref()
    } else if target.is_some() {
        slide.upcast_ref()
    } else {
        url.upcast_ref()
    };
    dialog.set_focus(Some(focus));
    dialog.connect_response(
        None,
        glib::clone!(
            #[weak]
            tab,
            move |_, answer| {
                let action = match answer {
                    "save" => chosen(),
                    "remove" => None,
                    _ => return,
                };
                if answer == "save" && action.is_none() {
                    return;
                }
                // Sin un texto propio, el enlace enseña adónde lleva.
                let mut words = text.text().trim().to_owned();
                if words.is_empty() {
                    words = match &action {
                        Some(Action::Slide { .. }) => {
                            let at = slide.selected() as usize;
                            let title = engine::read(tab.uid.get(), |d| {
                                d.doc.slides.get(at).map(|s| short(&s.title(), 200))
                            });
                            let title = title.flatten().filter(|title| !title.is_empty());
                            title.unwrap_or_else(|| slide_number(at))
                        }
                        _ => url.text().trim().to_owned(),
                    };
                }
                if let Err(error) = set(tab.uid.get(), &place, action, &words) {
                    tab.refuse(&error);
                }
                tab.changed();
                tab.canvas.grab_focus();
            }
        ),
    );
    dialog.present(Some(&tab.root));
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::model::{Presentation, Shape, SlideId};

    fn web(url: &str) -> Action {
        Action::Url { url: url.into() }
    }

    /// Una presentación de tres diapositivas con un cuadro de texto en la primera.
    fn deck(words: &str) -> (u64, ShapeId) {
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.active().unwrap().uid
        });
        for _ in 0..2 {
            engine::run(uid, "slide.new", json!({})).unwrap();
        }
        engine::run(uid, "slide.go", json!({"index": 0})).unwrap();
        let rect = json!([50, 50, 400, 60]);
        let new = json!({"rect": rect, "text": words});
        let id = engine::run(uid, "insert.textBox", new).unwrap()["id"].clone();
        (uid, ShapeId(id.as_u64().unwrap() as u32))
    }

    fn choose(uid: u64, id: ShapeId, from: usize, to: usize) {
        engine::with(uid, |s| {
            let selection = &mut s.doc_mut().unwrap().selection;
            selection.shapes = vec![id];
            selection.text = Some(TextSel {
                shape: id,
                anchor: (0, from),
                caret: (0, to),
                cell: None,
                notes: false,
                line_end: None,
                typing: None,
            });
        });
    }

    /// Pone o quita el enlace de lo elegido, como el diálogo.
    fn put(uid: u64, object: bool, action: Option<Action>) {
        let place = engine::read(uid, |d| place(d, object)).flatten().unwrap();
        set(uid, &place, action, "aquí").unwrap();
    }

    fn texts(uid: u64, id: ShapeId) -> Vec<(String, Option<Action>)> {
        engine::read(uid, |d| {
            let text = d.shape(id).unwrap().text.as_ref().unwrap();
            let runs = text.paragraphs[0].runs.iter();
            runs.map(|r| (r.text.clone(), r.props.link.clone().map(|l| l.action)))
                .collect()
        })
        .unwrap()
    }

    fn document(uid: u64) -> std::sync::Arc<Presentation> {
        engine::read(uid, |d| d.doc.clone()).unwrap()
    }

    /// La presentación, guardada y vuelta a abrir.
    fn saved(uid: u64) -> Presentation {
        let bytes = deckcraft_pptx::export(&document(uid)).unwrap();
        deckcraft_pptx::import(&bytes).unwrap()
    }

    #[test]
    fn addresses_are_completed() {
        for (text, full) in [
            ("ejemplo.org", Some("https://ejemplo.org")),
            (" HTTP://ejemplo.org/a b ", Some("HTTP://ejemplo.org/a%20b")),
            ("ejemplo.org:8080/a", Some("https://ejemplo.org:8080/a")),
            ("localhost:80", Some("https://localhost:80")),
            ("ana@ejemplo.org", Some("mailto:ana@ejemplo.org")),
            ("mailto:ana@ejemplo.org", Some("mailto:ana@ejemplo.org")),
            ("https://x.org/@ana", Some("https://x.org/@ana")),
            ("hola", None),
            ("hola mundo.org", None),
            ("https://", None),
            ("mailto:", None),
            ("javascript:alert(1)", None),
            ("file:///etc/passwd", None),
            (r"C:\informe.pptx", None),
            ("", None),
        ] {
            assert_eq!(address(text).as_deref(), full, "{text}");
        }
    }

    #[test]
    fn a_text_link_is_put_changed_and_removed_whole() {
        let (uid, id) = deck("Ver el plan de riego");
        choose(uid, id, 7, 20);
        put(uid, false, Some(web("https://uno.org")));
        let plan = |link| vec![("Ver el ".into(), None), ("plan de riego".into(), link)];
        assert_eq!(texts(uid, id), plan(Some(web("https://uno.org"))));
        // Con otro formato a mitad y el cursor dentro, cambia entero.
        choose(uid, id, 7, 11);
        engine::run(uid, "format.bold", json!({})).unwrap();
        choose(uid, id, 15, 15);
        put(uid, false, Some(web("https://dos.org")));
        let links: Vec<_> = texts(uid, id).into_iter().map(|t| t.1).collect();
        let two = Some(web("https://dos.org"));
        assert_eq!(links, [None, two.clone(), two]);
        put(uid, false, None);
        assert!(texts(uid, id).iter().all(|t| t.1.is_none()));
        engine::run(uid, "edit.undo", json!({})).unwrap();
        assert!(texts(uid, id).iter().any(|t| t.1.is_some()));
        engine::close(uid);
    }

    #[test]
    fn without_text_the_link_brings_its_own() {
        let (uid, id) = deck("Ver ");
        choose(uid, id, 4, 4);
        let third = engine::read(uid, |d| d.doc.slides[2].id).unwrap();
        put(uid, false, Some(Action::Slide { slide: third }));
        let link = Some(Action::Slide { slide: third });
        assert_eq!(
            texts(uid, id),
            [("Ver ".into(), None), ("aquí".into(), link)]
        );
        engine::close(uid);
    }

    /// Los enlaces de los objetos: el número de la diapositiva a la que lleva cada uno.
    fn leads_to(doc: &Presentation) -> Vec<Option<usize>> {
        let shapes = doc.slides.iter().flat_map(|s| &s.shapes);
        let target = |action: &Action| match action {
            Action::Slide { slide } => doc.slides.iter().position(|s| s.id == *slide),
            _ => None,
        };
        shapes
            .filter_map(|s| s.click.as_ref())
            .map(|click| target(&click.action))
            .collect()
    }

    #[test]
    fn a_link_follows_its_slide() {
        let (uid, id) = deck("Ir");
        engine::run(uid, "edit.select", json!({"ids": [id.0]})).unwrap();
        let third: SlideId = document(uid).slides[2].id;
        put(uid, true, Some(Action::Slide { slide: third }));
        assert_eq!(leads_to(&document(uid)), [Some(2)]);
        engine::run(uid, "slide.move", json!({"from": 2, "to": 1})).unwrap();
        assert_eq!(leads_to(&document(uid)), [Some(1)]);
        assert_eq!(leads_to(&saved(uid)), [Some(1)]);
        // Sin su diapositiva no lleva a ninguna, y al guardar desaparece; al deshacer, vuelve.
        engine::run(uid, "slide.delete", json!({"index": 1})).unwrap();
        assert_eq!(leads_to(&document(uid)), [None]);
        assert_eq!(leads_to(&saved(uid)), []);
        engine::run(uid, "edit.undo", json!({})).unwrap();
        assert_eq!(leads_to(&document(uid)), [Some(1)]);
        engine::close(uid);
    }

    #[test]
    fn what_a_link_had_is_kept() {
        let (uid, id) = deck("Ir");
        engine::run(uid, "edit.select", json!({"ids": [id.0]})).unwrap();
        let old = json!({"url": "https://uno.org", "tooltip": "El riego", "highlightClick": true});
        engine::run(uid, "insert.hyperlink", old).unwrap();
        put(uid, true, Some(web("https://dos.org")));
        let link = engine::read(uid, |d| d.shape(id).unwrap().click.clone());
        let link = link.flatten().unwrap();
        assert_eq!(link.action, web("https://dos.org"));
        assert_eq!((&*link.tooltip, link.highlight_click), ("El riego", true));
        engine::close(uid);
    }

    /// Cada enlace de una presentación: dónde está y qué hace. Los quita del documento, para
    /// comparar lo demás.
    fn take_links(doc: &mut Presentation) -> Vec<Option<Hyperlink>> {
        let mut links = vec![];
        for slide in &mut doc.slides {
            let slide = std::sync::Arc::make_mut(slide);
            strip(&mut slide.shapes, &mut links);
        }
        links
    }

    fn strip(shapes: &mut [Shape], links: &mut Vec<Option<Hyperlink>>) {
        for shape in shapes {
            links.extend(shape.click.take().map(Some));
            let cells = match &mut shape.kind {
                ShapeKind::Group { children, .. } => {
                    strip(children, links);
                    vec![]
                }
                ShapeKind::Table(table) => {
                    let cells = table.rows.iter_mut().flat_map(|r| &mut r.cells);
                    cells.map(|cell| &mut cell.text).collect()
                }
                // Los números de sus relaciones se reparten al guardar, y con ellos su orden.
                ShapeKind::Opaque { xml, parts, .. } => {
                    *xml = xml
                        .split("rId")
                        .map(|part| part.trim_start_matches(|c: char| c.is_ascii_digit()))
                        .collect();
                    parts.iter_mut().for_each(|part| part.0.clear());
                    parts.sort_by_key(|part| part.2.0);
                    vec![]
                }
                _ => vec![],
            };
            for body in shape.text.iter_mut().chain(cells) {
                for paragraph in &mut body.paragraphs {
                    paragraph.end_props.link = None;
                    let mut last = None;
                    for run in &mut paragraph.runs {
                        let link = run.props.link.take().map(|link| Hyperlink {
                            text_color: None,
                            ..link
                        });
                        if link != last {
                            links.extend(link.clone().map(Some));
                            last = link;
                        }
                    }
                    paragraph.normalize();
                }
            }
        }
    }

    /// Los sitios con enlace de una diapositiva que se pueden cambiar.
    fn linked(d: &DocState) -> Vec<(ShapeId, Option<TextSel>)> {
        let mut found = vec![];
        deckcraft_engine::model::walk(d.shapes(), &mut |shape, _| {
            if shape.click.is_some() {
                found.push((shape.id, None));
            }
            let mut look = |body: &TextBody, cell| {
                for (i, paragraph) in body.paragraphs.iter().enumerate() {
                    for (from, to, link) in spans(paragraph) {
                        if link.is_some() && from < to {
                            let sel = TextSel {
                                shape: shape.id,
                                anchor: (i, from),
                                caret: (i, to),
                                cell,
                                notes: false,
                                line_end: None,
                                typing: None,
                            };
                            found.push((shape.id, Some(sel)));
                        }
                    }
                }
            };
            if let ShapeKind::Table(table) = &shape.kind {
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        look(&cell.text, Some((r, c)));
                    }
                }
            } else if let Some(body) = &shape.text {
                look(body, None);
            }
        });
        found
    }

    /// Con archivos reales: `PETAL_LINKS=<carpeta> cargo test links_from_real -- --ignored --nocapture`.
    /// Cambia y luego quita todos los enlaces, guarda y mira que lo demás siga igual.
    #[test]
    #[ignore = "pide una carpeta con presentaciones"]
    fn links_from_real_files_leave_the_rest_alone() {
        let folder = std::env::var("PETAL_LINKS").unwrap();
        let (mut files, mut places, mut wrong) = (0, 0, vec![]);
        let mut paths: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        paths.sort();
        for path in paths {
            let opened = engine::session(|s| {
                s.execute("file.open", &json!({"path": path})).ok()?;
                Some(s.active()?.uid)
            });
            let Some(uid) = opened else { continue };
            let mut before = saved(uid);
            let old = take_links(&mut before);
            for action in [Some(web("https://nuevo.example/")), None] {
                for slide in 0..before.slides.len() {
                    engine::run(uid, "slide.go", json!({"index": slide})).unwrap();
                    for (id, text) in engine::read(uid, linked).unwrap() {
                        engine::with(uid, |s| {
                            let selection = &mut s.doc_mut().unwrap().selection;
                            selection.shapes = vec![id];
                            selection.text = text.clone();
                        });
                        // Un vídeo, o un grupo entero: aquí no se cambian.
                        let found = engine::read(uid, |d| place(d, false)).flatten();
                        let Some(place) = found else { continue };
                        places += 1;
                        set(uid, &place, action.clone(), "").unwrap();
                    }
                }
                let mut after = saved(uid);
                let new = take_links(&mut after);
                let count = |links: &[Option<Hyperlink>]| {
                    let ours = |l: &&Option<Hyperlink>| {
                        l.as_ref().map(|l| &l.action) == Some(&web("https://nuevo.example/"))
                    };
                    (links.len(), links.iter().filter(ours).count())
                };
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if !old.is_empty() {
                    println!("{name}: {:?} {:?}", count(&old), count(&new));
                }
                for (i, (a, b)) in before.slides.iter().zip(&after.slides).enumerate() {
                    if a.shapes != b.shapes {
                        wrong.push(format!("{name}, diapositiva {}", i + 1));
                    }
                }
            }
            files += usize::from(!old.is_empty());
            engine::close(uid);
        }
        println!("{files} archivos con enlaces, {places} cambios");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
