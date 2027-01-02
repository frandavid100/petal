//! Revisión: comentarios, ortografía, accesibilidad y comparación con otra versión.
//! El motor busca; aquí se traduce y se lleva cada tarjeta a su sitio.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    sync::Arc,
    time::Duration,
};

use adw::prelude::*;
use deckcraft_engine::{
    DocState, Session,
    compare::{self, Change, ChangeKey, ChangeKind, Compare},
    model::{Comment, Presentation, Slide},
};
use gtk::{gio, glib};
use posy_ui::{
    View, icons,
    review::{Act, Finding, Kind, Reply},
};
use serde_json::{Value, json};

use crate::{engine, files, memory, passwords, search, t, tab::Tab};

const COMMENT: usize = 0;
const SPELLING: usize = 1;
const ACCESSIBILITY: usize = 2;
const DIFFERENCE: usize = 3;

/// Más tarjetas del mismo tipo tardan en dibujarse y no se leen.
const SHOWN: usize = 100;

/// Las otras sugerencias, en el menú de cada palabra.
const OTHERS: [&str; 4] = ["other-1", "other-2", "other-3", "other-4"];

/// Adónde lleva una tarjeta y con qué trabaja.
enum Place {
    /// `{slide, index, shape}`
    Comment(Value),
    /// Lo que dio el motor, con el sitio exacto de la palabra.
    Word(Value),
    /// `{slide, shape}`
    Object(Value),
    Change(ChangeKey, usize),
}

/// Lo que se busca fuera del hilo de la interfaz.
struct Found {
    words: Vec<Value>,
    issues: Vec<Value>,
    changes: Vec<(ChangeKey, Change)>,
}

pub struct Reviewer {
    tab: Weak<Tab>,
    places: RefCell<HashMap<String, Place>>,
    /// Palabras que no se quieren corregir en esta presentación.
    ignored: RefCell<Vec<String>>,
    /// El documento que se está revisando o ya se ha revisado.
    seen: RefCell<Option<Arc<Presentation>>>,
    turn: Cell<u64>,
    comparing: Cell<bool>,
    /// La tarjeta que hay que enseñar cuando se llene la lista.
    wanted: RefCell<Option<String>>,
}

impl Reviewer {
    pub fn new(tab: Weak<Tab>) -> Self {
        Self {
            tab,
            places: RefCell::default(),
            ignored: RefCell::default(),
            seen: RefCell::default(),
            turn: Cell::default(),
            comparing: Cell::default(),
            wanted: RefCell::default(),
        }
    }

    pub fn prepare(&self, tab: &Rc<Tab>) {
        let review = &tab.panel.review;
        review.set_kinds(kinds(false));
        review.set_can_compare(true);
        let weak = self.tab.clone();
        review.connect_act(move |act| {
            if let Some(tab) = weak.upgrade() {
                tab.reviewer.act(&tab, act);
            }
        });
    }

    /// Olvida lo revisado: otra presentación, otra palabra que ignorar, otra comparación…
    pub fn restart(&self) {
        self.seen.take();
        self.sync();
    }

    pub fn forget(&self) {
        self.ignored.take();
        self.restart();
    }

    /// Revisa el documento si ha cambiado y se está viendo Revisión.
    pub fn sync(&self) {
        let Some(tab) = self.tab.upgrade() else {
            return;
        };
        if tab.panel.view() != View::Review {
            return;
        }
        let uid = tab.uid.get();
        let Some((doc, compared)) = engine::read(uid, |d| (d.doc.clone(), d.compare.clone()))
        else {
            return;
        };
        let old = self.seen.replace(Some(doc.clone()));
        if old.as_ref().is_some_and(|old| Arc::ptr_eq(old, &doc)) {
            return;
        }
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let ignored = self.ignored.borrow().clone();
        let weak = self.tab.clone();
        glib::spawn_future_local(async move {
            if old.is_some() {
                // Mientras se escribe, se espera a una pausa.
                glib::timeout_future(Duration::from_millis(300)).await;
            }
            let current = |tab: &Rc<Tab>| tab.reviewer.turn.get() == turn;
            if !weak.upgrade().is_some_and(|tab| current(&tab)) {
                return;
            }
            let (job, other) = (doc.clone(), compared.clone());
            let found = gio::spawn_blocking(move || search_all(job, other, ignored)).await;
            release_later(weak.clone());
            let (Ok(found), Some(tab)) = (found, weak.upgrade()) else {
                return;
            };
            if !current(&tab) {
                return;
            }
            tab.reviewer.show(&tab, &doc, compared.as_ref(), &found);
        });
    }

    fn show(&self, tab: &Tab, doc: &Presentation, compared: Option<&Compare>, found: &Found) {
        let mut places = HashMap::new();
        let mut cards = vec![];
        // Los nombres no dependen del orden: la lista solo rehace las tarjetas que cambian.
        let mut times: HashMap<String, usize> = HashMap::new();
        let mut add = |mut card: Finding, place: Place| {
            let again = times.entry(card.id.clone()).or_default();
            *again += 1;
            if *again > 1 {
                card.id = format!("{} ({again})", card.id);
            }
            places.insert(card.id.clone(), place);
            cards.push(card);
        };
        let all = [
            ("review.accept", t!("Restore All")),
            ("review.reject", t!("Keep All")),
        ];
        let any = !found.changes.is_empty();
        tab.panel.review.set_all(if any { &all } else { &[] });
        for (key, change) in &found.changes {
            let place = Place::Change(*key, change.slide);
            add(difference(change), place);
        }
        let author = engine::with(tab.uid.get(), |s| s.prefs.author.clone());
        for (i, slide) in doc.slides.iter().enumerate() {
            for (index, comment) in slide.comments.iter().enumerate() {
                let reply = |r: &Comment| Reply {
                    author: r.author.clone(),
                    date: files::iso_date(&r.date),
                    text: r.text.clone(),
                    own: !author.is_empty() && r.author == author,
                };
                let head = reply(comment);
                let card = Finding {
                    id: card(slide, index),
                    kind: COMMENT,
                    title: head.author,
                    text: head.text,
                    detail: slide_name(i),
                    date: head.date,
                    own: head.own,
                    replies: comment.replies.iter().map(reply).collect(),
                    resolved: comment.resolved,
                    can_reply: true,
                    more: vec![
                        if comment.resolved {
                            ("reopen", t!("Reopen").into())
                        } else {
                            ("resolve", t!("Resolve").into())
                        },
                        ("delete", t!("Delete").into()),
                    ],
                    ..Default::default()
                };
                let place = json!({"slide": i, "index": index, "shape": comment.shape});
                add(card, Place::Comment(place));
            }
        }
        let left = found.words.len().saturating_sub(SHOWN);
        let object = |found: &Value| {
            let slide = found["slide"].as_u64().unwrap_or(0) as usize;
            let slide = doc.slides.get(slide).map_or(0, |slide| slide.id.0);
            format!("{slide}/{}", found["shape"])
        };
        for word in found.words.iter().take(SHOWN) {
            let id = format!("word {} {}", object(word), word["word"]);
            add(misspelling(id, word), Place::Word(word.clone()));
        }
        if left > 0 {
            let more = t!("{count} more words").replace("{count}", &left.to_string());
            let card = Finding {
                id: "more words".into(),
                kind: SPELLING,
                title: more,
                text: t!("They are listed as you correct these.").into(),
                ..Default::default()
            };
            add(card, Place::Object(Value::Null));
        }
        for found in &found.issues {
            let (title, describe) = issue(found["issue"].as_str().unwrap_or_default());
            let card = Finding {
                id: format!("issue {} {}", object(found), found["issue"]),
                kind: ACCESSIBILITY,
                title,
                detail: slide_name(found["slide"].as_u64().unwrap_or(0) as usize),
                actions: if describe {
                    vec![("describe", t!("Describe…").into())]
                } else {
                    vec![]
                },
                ..Default::default()
            };
            add(card, Place::Object(found.clone()));
        }
        self.places.replace(places);
        let review = &tab.panel.review;
        if self.comparing.replace(compared.is_some()) != compared.is_some() {
            review.set_kinds(kinds(compared.is_some()));
        }
        let name = compared.map(|c| std::path::Path::new(&c.name).file_name());
        let name = name.flatten().map(|n| n.to_string_lossy());
        review.set_comparison(name.as_deref());
        review.set(cards);
        if let Some(id) = self.wanted.take() {
            tab.panel.reveal(&id);
        }
    }

    /// Enseña una tarjeta, ahora o cuando termine la revisión en marcha.
    pub fn reveal(&self, tab: &Tab, id: &str) {
        tab.split.set_show_sidebar(true);
        if !tab.panel.reveal(id) {
            self.wanted.replace(Some(id.into()));
        }
    }

    fn act(&self, tab: &Rc<Tab>, act: Act) {
        let id = match act {
            Act::Compare => return choose_version(tab),
            Act::EndComparison => {
                engine::with(tab.uid.get(), |s| {
                    if let Ok(doc) = s.doc_mut() {
                        doc.compare = None;
                    }
                });
                return self.restart();
            }
            Act::All(what) => {
                keep_comments(tab.uid.get());
                tab.command(what, json!({"all": true}));
                return self.restart();
            }
            Act::Go(ref id) | Act::Do(ref id, _) | Act::Reply(ref id, _) => id.clone(),
            // Petal no enseña «Comentar» ni «Preguntar», que son quienes las piden.
            Act::Comment | Act::New(_) | Act::Ask | Act::Question(_) | Act::Open(_) => return,
        };
        // Sin prestar la lista: ir al sitio puede acabar cambiándola.
        let place = self.places.borrow_mut().remove(&id);
        let Some(place) = place else { return };
        let uid = tab.uid.get();
        match (&act, &place) {
            (Act::Go(_), Place::Word(word)) => tab.go_to(&hit(word)),
            (Act::Go(_), Place::Comment(at)) => tab.show_beside(at),
            (Act::Go(_), Place::Object(at)) if !at.is_null() => tab.show(at),
            (Act::Go(_), Place::Change(_, slide)) => tab.show(&json!({"slide": slide})),
            (Act::Reply(_, text), Place::Comment(at)) => {
                let _ = engine::run(uid, "slide.go", json!({"index": at["slide"]}));
                let reply = json!({"index": at["index"], "text": text});
                tab.command("comment.reply", reply);
            }
            (Act::Do(_, what), Place::Comment(at)) => {
                let _ = engine::run(uid, "slide.go", json!({"index": at["slide"]}));
                match *what {
                    "delete" => tab.command("comment.delete", json!({"index": at["index"]})),
                    what => tab.command(
                        "comment.resolve",
                        json!({"index": at["index"], "resolved": what == "resolve"}),
                    ),
                }
            }
            (Act::Do(_, "ignore"), Place::Word(word)) => {
                let word = word["word"].as_str().unwrap_or_default().to_lowercase();
                self.ignored.borrow_mut().push(word);
                self.restart();
            }
            (Act::Do(_, "learn"), Place::Word(word)) => {
                tab.command("review.addToDictionary", json!({"word": word["word"]}));
                self.restart();
            }
            (Act::Do(_, what), Place::Word(word)) => {
                let other = OTHERS.iter().position(|o| o == what).map_or(0, |i| i + 1);
                correct(tab, word, other);
            }
            (Act::Do(_, _), Place::Object(at)) => {
                tab.show(at);
                tab.alt_text();
            }
            (Act::Do(_, what), Place::Change(key, _)) => {
                keep_comments(uid);
                // El número de una diferencia cambia al aceptar otras: se busca la misma.
                let index = engine::read(uid, |d| {
                    let changes = compare::pending(&d.doc, d.compare.as_ref()?);
                    let mut keys = changes.iter().map(|c| ChangeKey::of(&d.doc, c));
                    keys.position(|k| k == *key)
                });
                let command = if *what == "accept" {
                    "review.accept"
                } else {
                    "review.reject"
                };
                if let Some(index) = index.flatten() {
                    tab.command(command, json!({"index": index}));
                }
                self.restart();
            }
            _ => {}
        }
        self.places.borrow_mut().entry(id).or_insert(place);
    }
}

/// Recuperar una diapositiva la cambia entera: se le ponen antes los comentarios de ahora, para no
/// perderlos.
fn keep_comments(uid: u64) {
    engine::with(uid, |s| {
        let Ok(d) = s.doc_mut() else { return };
        let Some(compared) = d.compare.as_mut() else {
            return;
        };
        for change in compare::pending(&d.doc, compared) {
            if let (ChangeKind::Changed, Some(i)) = (change.kind, change.revised) {
                let other = Arc::make_mut(&mut compared.revised);
                let comments = d.doc.slides[change.slide].comments.clone();
                Arc::make_mut(&mut other.slides[i]).comments = comments;
            }
        }
    });
}

fn kinds(comparing: bool) -> Vec<Kind> {
    let kind = |name: &str, icon, none: &str, hint: &str| Kind {
        name: name.into(),
        icon,
        none: (none.into(), hint.into()),
    };
    let mut kinds = vec![
        kind(
            t!("Comments"),
            icons::COMMENT,
            t!("No Comments"),
            t!("Add them from the ⋮ menu of the bottom bar"),
        ),
        kind(
            t!("Spelling"),
            "tools-check-spelling-symbolic",
            t!("No Misspellings"),
            "",
        ),
        kind(
            t!("Accessibility"),
            "dialog-warning-symbolic",
            t!("No Accessibility Issues"),
            "",
        ),
    ];
    if comparing {
        kinds.push(kind(
            t!("Differences"),
            "document-edit-symbolic",
            t!("No Differences"),
            "",
        ));
    }
    kinds
}

fn slide_name(index: usize) -> String {
    t!("Slide {number}").replace("{number}", &(index + 1).to_string())
}

/// Lee el documento con una sesión aparte, para no parar la interfaz.
fn search_all(doc: Arc<Presentation>, compared: Option<Compare>, ignored: Vec<String>) -> Found {
    let changes = compared.map_or(vec![], |compared| {
        let changes = compare::pending(&doc, &compared);
        let key = |change: Change| (ChangeKey::of(&doc, &change), change);
        changes.into_iter().map(key).collect()
    });
    let mut state = DocState::new(Presentation::default(), None, String::new());
    state.doc = doc;
    let mut session = Session::new();
    session.add_document(state);
    let mut list = |command, params| {
        let found = session.execute(command, &params).ok();
        found
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    };
    Found {
        words: list(
            "review.spelling",
            json!({"lang": language(), "ignore": ignored}),
        ),
        issues: list("review.accessibility", json!({})),
        changes,
    }
}

/// Cada diccionario ocupa unos 20 MiB y se vuelve a leer en 20 ms.
const KEEP: u32 = 60;

thread_local! {
    /// Las pestañas que han revisado la ortografía desde que se leyeron los diccionarios.
    static REVIEWED: RefCell<Vec<Weak<Tab>>> = const { RefCell::new(vec![]) };
}

/// Suelta los diccionarios cuando pase un rato sin que ninguna pestaña enseñe Revisión.
fn release_later(tab: Weak<Tab>) {
    let waiting = REVIEWED.with_borrow_mut(|tabs| {
        let waiting = !tabs.is_empty();
        if !tabs.iter().any(|t| t.ptr_eq(&tab)) {
            tabs.push(tab);
        }
        waiting
    });
    if waiting {
        return;
    }
    let mut unused = false;
    glib::timeout_add_seconds_local(KEEP / 2, move || {
        let reviewing = |t: &Weak<Tab>| {
            t.upgrade()
                .is_some_and(|tab| tab.panel.view() == View::Review)
        };
        if REVIEWED.with_borrow(|tabs| tabs.iter().any(reviewing)) {
            unused = false;
            return glib::ControlFlow::Continue;
        }
        if !std::mem::replace(&mut unused, true) {
            return glib::ControlFlow::Continue;
        }
        REVIEWED.take();
        glib::spawn_future_local(async {
            let _ = gio::spawn_blocking(deckcraft_engine::spell::forget_dictionaries).await;
            memory::used();
        });
        glib::ControlFlow::Break
    });
}

/// El idioma del texto que no dice el suyo: el del sistema.
fn language() -> String {
    let names = glib::language_names();
    let name = names.first().map_or("", |name| name.as_str());
    match name.split(['.', '@']).next() {
        None | Some("" | "C") => "en-US".into(),
        Some(name) => name.replace('_', "-"),
    }
}

fn suggestions(word: &Value) -> Vec<String> {
    let list = word["suggestions"].as_array().into_iter().flatten();
    let list = list.filter_map(Value::as_str);
    // Una vacía borraría la palabra.
    list.filter(|word| !word.trim().is_empty())
        .map(String::from)
        .collect()
}

fn misspelling(id: String, word: &Value) -> Finding {
    let repeated = word["repeated"] == true;
    let options = suggestions(word);
    let mut detail = slide_name(word["slide"].as_u64().unwrap_or(0) as usize);
    if word["notes"] == true {
        detail = format!("{detail}, {}", t!("Speaker Notes"));
    }
    let mut actions = vec![];
    let mut more = vec![];
    if repeated {
        actions.push(("apply", t!("Remove").into()));
    } else {
        if let Some(first) = options.first() {
            detail = format!(
                "{}\n{detail}",
                t!("Suggestion: {word}").replace("{word}", first)
            );
            actions.push(("apply", t!("Apply").into()));
        }
        actions.push(("ignore", t!("Ignore").into()));
        for (key, option) in OTHERS.into_iter().zip(options.iter().skip(1)) {
            more.push((key, option.clone()));
        }
        more.push(("learn", t!("Add to Dictionary").into()));
    }
    Finding {
        id,
        kind: SPELLING,
        title: word["word"].as_str().unwrap_or_default().into(),
        text: if repeated {
            t!("Repeated word").into()
        } else {
            t!("It may be misspelled").into()
        },
        detail,
        actions,
        more,
        ..Default::default()
    }
}

/// El sitio de una palabra, como lo dan los resultados de la búsqueda.
fn hit(word: &Value) -> Value {
    let mut hit = word.clone();
    if !word["row"].is_null() {
        hit["cell"] = json!([word["row"], word["col"]]);
    }
    hit
}

/// Pone la sugerencia elegida, o quita la palabra repetida.
fn correct(tab: &Rc<Tab>, word: &Value, option: usize) {
    let uid = tab.uid.get();
    let number = |key: &str| word[key].as_u64().unwrap_or(0) as usize;
    let repeated = word["repeated"] == true;
    let (start, end) = (
        number(if repeated { "deleteFrom" } else { "start" }),
        number("end"),
    );
    let new = suggestions(word);
    let new = new.get(option).map_or("", String::as_str);
    let text = engine::read(uid, |d| search::paragraph(&d.doc, &hit(word))).flatten();
    let Some(text) = text else { return };
    let part = |from: usize, to: usize| -> String {
        text.chars()
            .skip(from)
            .take(to.saturating_sub(from))
            .collect()
    };
    if word["notes"] == true {
        let notes = engine::read(uid, |d| {
            let slide = d.doc.slides.get(number("slide"))?;
            let mut lines: Vec<String> = slide.notes.paragraphs.iter().map(|p| p.text()).collect();
            let line = lines.get_mut(number("para"))?;
            *line = format!("{}{new}{}", part(0, start), part(end, usize::MAX));
            Some(lines.join("\n"))
        });
        if let Some(notes) = notes.flatten() {
            let _ = engine::run(uid, "slide.go", json!({"index": word["slide"]}));
            tab.command("slide.notes", json!({"text": notes}));
        }
        return;
    }
    let mut order = json!({
        "shape": word["shape"], "para": word["para"],
        "start": start, "word": part(start, end), "to": new,
    });
    for key in ["row", "col"] {
        if !word[key].is_null() {
            order[key] = word[key].clone();
        }
    }
    let _ = engine::run(uid, "slide.go", json!({"index": word["slide"]}));
    tab.command("review.spellingChange", order);
}

/// El aviso traducido, y si se arregla escribiendo una descripción.
fn issue(text: &str) -> (String, bool) {
    let title = match text {
        "Missing slide title" => t!("Slide without a title"),
        "Link text is not descriptive" => t!("The link text doesn’t say where it leads"),
        "Missing alternative text" => return (t!("Object without a description").into(), true),
        "Alternative text is a file name" => {
            return (t!("The description is a file name").into(), true);
        }
        "Table has no header row" => t!("Table without a header row"),
        text if text.starts_with("Check reading order") => {
            t!("The reading order may not match the slide")
        }
        text if text.starts_with("Hard-to-read text contrast") => {
            t!("Text hard to read on its background")
        }
        other => other,
    };
    (title.into(), false)
}

fn difference(change: &Change) -> Finding {
    let slide = change.details.first().map_or("", String::as_str);
    let slide = match slide {
        "Untitled slide" => t!("Slide without a title"),
        title => title,
    };
    let (title, text, accept) = match change.kind {
        ChangeKind::Inserted => (t!("Deleted Slide"), slide.to_string(), t!("Restore")),
        ChangeKind::Deleted => (t!("Added Slide"), slide.to_string(), t!("Remove")),
        ChangeKind::Changed => {
            let list: Vec<String> = change.details.iter().map(|d| detail(d)).collect();
            (t!("Changed Slide"), list.join("\n"), t!("Restore"))
        }
    };
    Finding {
        id: format!(
            "change {:?} {} {:?}",
            change.kind, change.slide, change.revised
        ),
        kind: DIFFERENCE,
        title: title.into(),
        text,
        detail: slide_name(change.slide),
        actions: vec![("accept", accept.into()), ("reject", t!("Keep").into())],
        ..Default::default()
    }
}

/// Una diferencia dentro de una diapositiva: «Title 1: text, moved» o solo «notes». El otro
/// archivo es la versión anterior, así que lo que solo está en la abierta se ha añadido.
fn detail(text: &str) -> String {
    if let Some(name) = text.strip_suffix(" deleted (only in the deck)") {
        return format!("{name}: {}", t!("added"));
    }
    if let Some(name) = text.strip_suffix(" inserted (only in the file)") {
        return format!("{name}: {}", t!("deleted"));
    }
    match text.rsplit_once(": ") {
        Some((name, list)) => {
            let list: Vec<&str> = list.split(", ").map(aspect).collect();
            format!("{name}: {}", list.join(", "))
        }
        None => {
            let word = aspect(text);
            let mut letters = word.chars();
            let first = letters.next().map(|c| c.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str()
        }
    }
}

fn aspect(word: &str) -> &str {
    match word {
        "text" => t!("text"),
        "text formatting" => t!("text formatting"),
        "moved" => t!("moved"),
        "resized" => t!("resized"),
        "rotated" => t!("rotated"),
        "flipped" => t!("flipped"),
        "shape" => t!("shape"),
        "formatting" => t!("formatting"),
        "picture" => t!("image"),
        "properties" => t!("properties"),
        "order of objects" => t!("order of objects"),
        "layout" => t!("layout"),
        "notes" => t!("speaker notes"),
        "transition" => t!("transition"),
        "animations" => t!("animations"),
        "background" => t!("background"),
        // Lo que era en la otra versión.
        "hidden" => t!("was hidden"),
        "shown" => t!("wasn’t hidden"),
        other => other,
    }
}

fn choose_version(tab: &Rc<Tab>) {
    let tab = tab.clone();
    glib::spawn_future_local(async move {
        let dialog = gtk::FileDialog::builder()
            .title(t!("Compare with an Earlier Version"))
            .filters(&files::presentations())
            .build();
        let window = tab.window().map(|w| w.window.clone());
        let Ok(chosen) = dialog.open_future(window.as_ref()).await else {
            return;
        };
        let Some(path) = chosen.path() else { return };
        let name = path.to_string_lossy().into_owned();
        let Some(open) = engine::read(tab.uid.get(), |d| d.doc.clone()) else {
            return;
        };
        let read = |password| files::load(path.clone(), password);
        let short = path.file_name().unwrap_or_default().to_string_lossy();
        let Some((loaded, _)) = passwords::ask(&tab.root, &short, read).await else {
            return;
        };
        let aligned = match loaded {
            Ok(mut other) => gio::spawn_blocking(move || {
                compare::align(&open, &mut other.doc);
                other
            })
            .await
            .map_err(|_| "se interrumpió la comparación".to_string().into()),
            Err(error) => Err(error),
        };
        match aligned {
            Ok(loaded) => {
                engine::with(tab.uid.get(), |s| {
                    if let Ok(doc) = s.doc_mut() {
                        doc.compare = Some(Compare {
                            name,
                            by_position: false,
                            revised: Arc::new(loaded.doc),
                            rejected: Default::default(),
                            stay: Default::default(),
                        });
                    }
                });
                tab.reviewer.restart();
            }
            Err(error) => {
                eprintln!("petal: {error:?}");
                if let Some(window) = window {
                    posy_ui::dialogs::open_failed(&window, &short, error.detail(&path)).await;
                }
            }
        }
    });
}

/// Pide el texto de un comentario para la diapositiva o el objeto elegido.
pub fn comment(tab: &Rc<Tab>) {
    let dialog = adw::AlertDialog::new(Some(t!("New Comment")), None);
    let text = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .left_margin(8)
        .right_margin(8)
        .top_margin(8)
        .bottom_margin(8)
        .build();
    text.update_property(&[gtk::accessible::Property::Label(t!("New Comment"))]);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&text)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(96)
        .css_classes(["comment-text"])
        .build();
    dialog.set_extra_child(Some(&scroll));
    dialog.add_responses(&[("cancel", t!("Cancel")), ("add", t!("Add"))]);
    dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("add", false);
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(&text));
    let buffer = text.buffer();
    let read = |buffer: &gtk::TextBuffer| {
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
        text.trim().to_string()
    };
    buffer.connect_changed(glib::clone!(
        #[weak]
        dialog,
        move |buffer| dialog.set_response_enabled("add", !read(buffer).is_empty())
    ));
    let weak = Rc::downgrade(tab);
    dialog.connect_response(Some("add"), move |_, _| {
        if let Some(tab) = weak.upgrade() {
            tab.command("comment.add", json!({"text": read(&buffer)}));
            tab.split.set_show_sidebar(true);
            tab.panel.show(View::Review);
        }
    });
    dialog.present(Some(&tab.root));
}

/// La tarjeta de un comentario. No depende de su número: al borrar otro, el que está abierto en el
/// panel y lo que se le estaba respondiendo tienen que seguir siendo los suyos.
pub fn card(slide: &Slide, index: usize) -> String {
    let key = |c: &Comment| format!("{} {}: {}", c.date, c.author, c.text);
    let own = key(&slide.comments[index]);
    let same = slide.comments[..index].iter().filter(|c| key(c) == own);
    format!("comment {}/{} {own}", slide.id.0, same.count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_keeps_its_card() {
        let comment = |text: &str| Comment {
            author: "Marta".into(),
            text: text.into(),
            ..Default::default()
        };
        let mut slide = Slide {
            comments: ["Uno", "Dos", "Dos"].map(comment).into(),
            ..Default::default()
        };
        let cards = |slide: &Slide| -> Vec<String> {
            (0..slide.comments.len()).map(|i| card(slide, i)).collect()
        };
        let before = cards(&slide);
        assert_ne!(before[1], before[2], "dos iguales no comparten tarjeta");
        slide.comments.remove(0);
        slide.comments[0].resolved = true;
        slide.comments[0].replies.push(comment("Vale"));
        assert_eq!(cards(&slide), before[1..]);
    }
}
