//! Buscar y reemplazar en el panel, con la lista de los sitios donde aparece el texto.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use deckcraft_engine::model::{Presentation, ShapeId, ShapeKind, TextBody, find_shape};
use gtk::{glib, prelude::*};
use serde_json::{Value, json};

use crate::{engine, t, ui};

/// Más filas no ayudan a encontrar nada y tardan en dibujarse.
const SHOWN: usize = 300;

pub struct Search {
    pub root: gtk::Box,
    pub entry: gtk::SearchEntry,
    uid: Cell<u64>,
    replacement: gtk::Entry,
    pub replacing: gtk::CheckButton,
    case: gtk::CheckButton,
    words: gtk::CheckButton,
    all: gtk::Button,
    list: gtk::ListBox,
    status: gtk::Label,
    hits: RefCell<Vec<Value>>,
    /// Los resultados ya visitados: Intro lleva al siguiente.
    visited: Cell<usize>,
    /// El documento en el que se buscó. Guardarlo entero asegura que no se confunda con otro.
    seen: RefCell<Option<Arc<Presentation>>>,
    go: Box<dyn Fn(&Value)>,
    /// Avisa de cuántos se han reemplazado, o del error.
    replaced: Box<dyn Fn(Result<u64, String>)>,
}

impl Search {
    pub fn new(
        uid: u64,
        go: impl Fn(&Value) + 'static,
        replaced: impl Fn(Result<u64, String>) + 'static,
    ) -> Rc<Self> {
        let root = ui::column(6);
        root.add_css_class("search-panel");
        let entry = gtk::SearchEntry::new();
        entry.set_placeholder_text(Some(t!("Search in slides")));
        entry.set_width_chars(1);
        entry.set_hexpand(true);
        entry.add_css_class("search-with-options");
        let field = gtk::Overlay::new();
        field.set_child(Some(&entry));
        let options = gtk::MenuButton::builder()
            .icon_name("nautilus-search-filters-symbolic")
            .tooltip_text(t!("Search Options"))
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .margin_end(3)
            .build();
        options.add_css_class("flat");
        options.add_css_class("search-options");
        field.add_overlay(&options);
        let choices = ui::column(8);
        choices.set_margin_top(6);
        choices.set_margin_bottom(6);
        choices.set_margin_start(6);
        choices.set_margin_end(6);
        let case = gtk::CheckButton::with_label(t!("Case Sensitive"));
        let words = gtk::CheckButton::with_label(t!("Whole Words"));
        let replacing = gtk::CheckButton::with_label(t!("Replace"));
        for choice in [&case, &words, &replacing] {
            choices.append(choice);
        }
        options.set_popover(Some(&gtk::Popover::builder().child(&choices).build()));
        root.append(&field);

        let replacement = gtk::Entry::new();
        replacement.set_placeholder_text(Some(t!("Replace With")));
        replacement.set_width_chars(1);
        replacement.set_hexpand(true);
        let all = ui::icon_button("edit-find-replace-symbolic", t!("Replace All Matches"));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.append(&replacement);
        line.append(&all);
        replacing
            .bind_property("active", &line, "visible")
            .sync_create()
            .build();
        root.append(&line);

        let status = gtk::Label::new(None);
        status.set_wrap(true);
        status.set_justify(gtk::Justification::Center);
        status.set_margin_top(12);
        status.set_margin_start(6);
        status.set_margin_end(6);
        status.add_css_class("dim-label");
        root.append(&status);
        let list = gtk::ListBox::new();
        list.add_css_class("navigation-sidebar");
        list.update_property(&[gtk::accessible::Property::Label(t!("Results"))]);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        root.append(&scroll);

        let this = Rc::new(Self {
            root,
            entry,
            uid: Cell::new(uid),
            replacement,
            replacing,
            case,
            words,
            all,
            list,
            status,
            hits: RefCell::default(),
            visited: Cell::new(0),
            seen: RefCell::default(),
            go: Box::new(go),
            replaced: Box::new(replaced),
        });
        this.connect();
        this
    }

    fn connect(self: &Rc<Self>) {
        let on = |f: fn(&Rc<Self>)| {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(this) = weak.upgrade() {
                    f(&this);
                }
            }
        };
        let f = on(Self::restart);
        self.entry.connect_search_changed(move |_| f());
        for choice in [&self.case, &self.words, &self.replacing] {
            let f = on(Self::restart);
            choice.connect_toggled(move |_| f());
        }
        let f = on(|this| {
            let total = this.list.observe_children().n_items() as usize;
            if total > 0 {
                this.visit(this.visited.get() % total);
            }
        });
        self.entry.connect_activate(move |_| f());
        let f = on(|this| this.replace(None));
        self.all.connect_clicked(move |_| f());
        self.list.connect_row_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, row| this.visit(row.index() as usize)
        ));
    }

    pub fn set_document(self: &Rc<Self>, uid: u64) {
        self.uid.set(uid);
    }

    fn restart(self: &Rc<Self>) {
        self.visited.set(0);
        self.seen.take();
        self.sync();
    }

    /// Repite la búsqueda si se ve el panel y el documento ha cambiado.
    pub fn sync(self: &Rc<Self>) {
        let doc = engine::read(self.uid.get(), |d| d.doc.clone());
        let Some(doc) = doc.filter(|_| self.root.is_child_visible()) else {
            return;
        };
        let seen = self.seen.replace(Some(doc.clone()));
        if seen.is_some_and(|seen| Arc::ptr_eq(&seen, &doc)) {
            return;
        }
        let hits = if self.entry.text().is_empty() {
            vec![]
        } else {
            engine::run(self.uid.get(), "text.find", self.query())
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
        };
        self.list.remove_all();
        for (i, hit) in hits.iter().take(SHOWN).enumerate() {
            self.list.append(&self.row(&doc, hit, i));
        }
        let (title, text) = if self.entry.text().is_empty() {
            (
                t!("Search the Presentation"),
                t!("Every place where the text appears is listed here"),
            )
        } else {
            (t!("No Results Found"), t!("Try a different search"))
        };
        if hits.len() > SHOWN {
            let text = t!("{count} results. The first {shown} are listed.");
            self.status.set_label(
                &text
                    .replace("{count}", &hits.len().to_string())
                    .replace("{shown}", &SHOWN.to_string()),
            );
        } else {
            self.status
                .set_markup(&format!("<b>{title}</b>\n<small>{text}</small>"));
        }
        self.status
            .set_visible(hits.is_empty() || hits.len() > SHOWN);
        self.all.set_sensitive(!hits.is_empty());
        self.hits.replace(hits);
    }

    fn query(&self) -> Value {
        json!({
            "text": self.entry.text().as_str(),
            "matchCase": self.case.is_active(),
            "wholeWords": self.words.is_active(),
        })
    }

    fn row(self: &Rc<Self>, doc: &Presentation, hit: &Value, index: usize) -> gtk::ListBoxRow {
        let text: Vec<char> = paragraph(doc, hit).unwrap_or_default().chars().collect();
        let place = |key: &str| (hit[key].as_u64().unwrap_or(0) as usize).min(text.len());
        let (start, end) = (place("start"), place("end").max(place("start")));
        let part = |from: usize, to: usize| {
            let part: String = text[from..to].iter().collect();
            glib::markup_escape_text(&part.replace(['\n', '\u{b}'], " ")).to_string()
        };
        let from = start.saturating_sub(8);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let snippet = gtk::Label::new(None);
        snippet.set_markup(&format!(
            "{}{}<b>{}</b>{}",
            if from > 0 { "…" } else { "" },
            part(from, start),
            part(start, end),
            part(end, text.len())
        ));
        snippet.set_xalign(0.0);
        snippet.set_hexpand(true);
        snippet.set_ellipsize(gtk::pango::EllipsizeMode::End);
        snippet.set_max_width_chars(1);
        snippet.set_tooltip_text(Some(&text.iter().collect::<String>()));
        line.append(&snippet);
        if hit["shape"].is_null() {
            let notes = gtk::Image::from_icon_name("petal-notes-symbolic");
            notes.add_css_class("dim-label");
            notes.set_tooltip_text(Some(t!("Speaker Notes")));
            line.append(&notes);
        }
        let slide = hit["slide"].as_u64().unwrap_or(0) + 1;
        let number = gtk::Label::new(Some(&slide.to_string()));
        number.add_css_class("dim-label");
        number.add_css_class("numeric");
        number.set_tooltip_text(Some(t!("Slide")));
        line.append(&number);
        if self.replacing.is_active() {
            let button = ui::icon_button("edit-find-replace-symbolic", t!("Replace This Match"));
            button.add_css_class("search-replace");
            button.set_valign(gtk::Align::Center);
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.replace(Some(index))
            ));
            line.append(&button);
        }
        gtk::ListBoxRow::builder().child(&line).build()
    }

    fn visit(&self, index: usize) {
        let Some(hit) = self.hits.borrow().get(index).cloned() else {
            return;
        };
        self.visited.set(index + 1);
        self.list
            .select_row(self.list.row_at_index(index as i32).as_ref());
        (self.go)(&hit);
    }

    /// Reemplaza un resultado de la lista, o todos.
    fn replace(&self, index: Option<usize>) {
        let mut order = self.query();
        order["with"] = self.replacement.text().as_str().into();
        if let Some(index) = index {
            order["at"] = self.hits.borrow()[index].clone();
            self.visited.set(index);
        }
        let result = engine::run(self.uid.get(), "text.replace", order);
        (self.replaced)(result.map(|v| v["replaced"].as_u64().unwrap_or(0)));
    }
}

/// El texto del párrafo donde está un resultado.
fn paragraph(doc: &Presentation, hit: &Value) -> Option<String> {
    let number = |v: &Value| v.as_u64().map(|n| n as usize);
    let slide = doc.slides.get(number(&hit["slide"])?)?;
    let body: &TextBody = match hit["shape"].as_u64() {
        None => &slide.notes,
        Some(id) => {
            let shape = find_shape(&slide.shapes, ShapeId(id as u32))?;
            match (&shape.kind, &hit["cell"]) {
                (ShapeKind::Table(table), cell) if !cell.is_null() => {
                    &table.cell(number(&cell[0])?, number(&cell[1])?)?.text
                }
                _ => shape.text.as_ref()?,
            }
        }
    };
    let runs = &body.paragraphs.get(number(&hit["para"])?)?.runs;
    Some(runs.iter().map(|r| r.content()).collect())
}
