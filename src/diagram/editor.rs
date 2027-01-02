//! La ventana con los elementos de un diagrama: una línea por elemento, con sangría los que dependen
//! de otro. Intro añade uno, como en el panel de texto de PowerPoint.
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

use adw::prelude::*;
use gtk::{gdk, glib};

use super::{BREAK, Item, Outcome};
use crate::t;

/// En la ventana, el salto dentro de un párrafo se ve como tal con este carácter.
const LINE: char = '\u{2028}';
const INDENT: i32 = 24;

type Foresee = Box<dyn Fn(&[Item]) -> Outcome>;

pub struct Editor {
    dialog: adw::Dialog,
    list: gtk::ListBox,
    items: RefCell<Vec<Item>>,
    views: RefCell<Vec<gtk::TextView>>,
    at: Cell<usize>,
    /// Los textos de muestra, que se eligen enteros para escribir encima.
    samples: Vec<String>,
    /// Cuáles no caben en el diseño del diagrama.
    foresee: Foresee,
    notes: [gtk::Revealer; 2],
    buttons: [gtk::Button; 6],
}

/// Abre la ventana. `done` recibe los elementos si se aceptan. Con `fresh`, sus textos son de
/// muestra.
pub fn open(
    parent: &impl IsA<gtk::Widget>,
    mut items: Vec<Item>,
    fresh: bool,
    foresee: impl Fn(&[Item]) -> Outcome + 'static,
    done: impl Fn(Vec<Item>) + 'static,
) -> Rc<Editor> {
    if items.is_empty() {
        items.push(Item::default());
    }
    let button = |icon: &str, label: &str| {
        let button = gtk::Button::from_icon_name(icon);
        button.set_tooltip_text(Some(label));
        button.update_property(&[gtk::accessible::Property::Label(label)]);
        button.add_css_class("flat");
        button.set_focus_on_click(false);
        button
    };
    let hint = |text: &str| {
        let label = gtk::Label::builder()
            .label(text)
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(12)
            .margin_end(12)
            .build();
        gtk::Revealer::builder().child(&label).build()
    };
    let this = Rc::new(Editor {
        dialog: adw::Dialog::builder()
            .title(t!("Diagram Items"))
            .content_width(520)
            .content_height(480)
            .build(),
        list: gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["diagram-items"])
            .margin_top(6)
            .margin_bottom(12)
            .build(),
        samples: items
            .iter()
            .filter(|_| fresh)
            .map(|i| i.text.clone())
            .collect(),
        items: RefCell::new(items),
        views: RefCell::default(),
        at: Cell::new(0),
        foresee: Box::new(foresee),
        notes: [
            hint(t!(
                "Dimmed items don’t fit in this kind of diagram and won’t be shown."
            )),
            hint(t!(
                "With this change, items that were moved by hand will go back to their usual place."
            )),
        ],
        buttons: [
            button("list-add-symbolic", t!("Add Item")),
            button("list-remove-symbolic", t!("Delete Item")),
            button("format-indent-less-symbolic", t!("Decrease Indent")),
            button("format-indent-more-symbolic", t!("Increase Indent")),
            button("go-up-symbolic", t!("Move Up")),
            button("go-down-symbolic", t!("Move Down")),
        ],
    });

    let cancel = gtk::Button::with_label(t!("Cancel"));
    let apply = gtk::Button::builder()
        .label(t!("Apply"))
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    header.pack_end(&apply);
    let bar = gtk::ActionBar::new();
    for (k, button) in this.buttons.iter().enumerate() {
        if k < 4 {
            bar.pack_start(button);
        } else {
            // Se van poniendo desde el final.
            bar.pack_end(&this.buttons[9 - k]);
        }
        button.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| this.act(k)
        ));
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&this.list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .css_classes(["view"])
        .build();
    let body = adw::ToolbarView::new();
    body.add_top_bar(&header);
    body.set_content(Some(&scroll));
    for note in &this.notes {
        body.add_bottom_bar(note);
    }
    body.add_bottom_bar(&bar);
    this.dialog.set_child(Some(&body));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        this,
        move |_| {
            this.dialog.close();
        }
    ));
    apply.connect_clicked(glib::clone!(
        #[weak]
        this,
        move |_| {
            this.dialog.close();
            done(this.items.borrow().clone());
        }
    ));
    this.fill();
    // La ventana vive mientras esté abierta.
    this.dialog.connect_closed({
        let keep = RefCell::new(Some(this.clone()));
        move |_| {
            keep.take();
        }
    });
    this.dialog.present(Some(parent));
    this.focus(0);
    this
}

/// Los que dependen de `at`, con él.
fn branch(items: &[Item], at: usize) -> Range<usize> {
    let level = items[at].level;
    let more = items[at + 1..].iter().take_while(|i| i.level > level);
    at..at + 1 + more.count()
}

/// El hermano de antes de `at`, si lo tiene.
fn sibling_before(items: &[Item], at: usize) -> Option<usize> {
    let level = items[at].level;
    (0..at)
        .rev()
        .find(|k| items[*k].level <= level)
        .filter(|k| items[*k].level == level)
}

/// Lo que hace cada botón de abajo con el elemento `at`; da el que queda elegido, o `None` si no se
/// puede.
fn act(items: &mut Vec<Item>, at: usize, what: usize) -> Option<usize> {
    let all = branch(items, at);
    match what {
        0 => {
            let new = Item {
                level: items[at].level,
                ..Default::default()
            };
            items.insert(all.end, new);
            Some(all.end)
        }
        1 if items.len() > 1 => {
            // Los que dependían de él suben un nivel, como en PowerPoint.
            for item in &mut items[all.start + 1..all.end] {
                item.level -= 1;
            }
            items.remove(at);
            Some(at.min(items.len() - 1))
        }
        2 if items[at].level > 0 => {
            for item in &mut items[all] {
                item.level -= 1;
            }
            Some(at)
        }
        3 => {
            sibling_before(items, at)?;
            for item in &mut items[all] {
                item.level += 1;
            }
            Some(at)
        }
        4 => {
            let before = sibling_before(items, at)?;
            items[before..all.end].rotate_left(at - before);
            Some(before)
        }
        5 => {
            let next = items.get(all.end)?;
            if next.level != items[at].level {
                return None;
            }
            let end = branch(items, all.end).end;
            items[at..end].rotate_left(all.len());
            Some(at + end - all.end)
        }
        _ => None,
    }
}

impl Editor {
    fn act(self: &Rc<Self>, what: usize) {
        let at = act(&mut self.items.borrow_mut(), self.at.get(), what);
        if let Some(at) = at {
            self.fill();
            self.focus(at);
        }
    }

    fn focus(&self, at: usize) {
        let view = self.views.borrow().get(at).cloned();
        if let Some(view) = view {
            view.grab_focus();
        }
    }

    /// Pone las líneas como están los elementos. Las que ya hay se aprovechan.
    fn fill(self: &Rc<Self>) {
        let items = self.items.borrow().clone();
        let Outcome {
            unseen: hidden,
            resets,
        } = (self.foresee)(&items);
        self.notes[0].set_reveal_child(hidden.contains(&true));
        self.notes[1].set_reveal_child(resets);
        while self.views.borrow().len() > items.len() {
            let view = self.views.borrow_mut().pop();
            if let Some(row) = view.and_then(|v| v.ancestor(gtk::ListBoxRow::static_type())) {
                self.list.remove(&row);
            }
        }
        let had = self.views.borrow().len();
        for k in had..items.len() {
            let view = self.line(k);
            self.views.borrow_mut().push(view);
        }
        let views = self.views.borrow().clone();
        for (k, (item, view)) in items.iter().zip(views).enumerate() {
            view.update_property(&[gtk::accessible::Property::Level(item.level as i32 + 1)]);
            let text = item.text.replace(BREAK, &LINE.to_string());
            let buffer = view.buffer();
            let (start, end) = buffer.bounds();
            if buffer.text(&start, &end, true) != text {
                buffer.set_text(&text);
                buffer.place_cursor(&buffer.end_iter());
            }
            let line = view.parent().and_downcast::<gtk::Box>();
            if let Some(line) = line {
                line.set_margin_start(12 + INDENT * item.level.min(8) as i32);
                if let Some(dot) = line.first_child().and_downcast::<gtk::Label>() {
                    dot.set_label(if item.level == 0 { "•" } else { "–" });
                }
                if hidden.get(k) == Some(&true) {
                    line.add_css_class("dim-label");
                } else {
                    line.remove_css_class("dim-label");
                }
            }
        }
        self.sync();
    }

    /// Añade al final una línea vacía para el elemento `k`.
    fn line(self: &Rc<Self>, k: usize) -> gtk::TextView {
        let view = gtk::TextView::builder()
            .accepts_tab(false)
            .hexpand(true)
            .build();
        view.update_property(&[gtk::accessible::Property::Label(t!("Item"))]);
        view.buffer().connect_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |buffer| {
                let (start, end) = buffer.bounds();
                let text = buffer.text(&start, &end, true);
                if let Some(item) = this.items.borrow_mut().get_mut(k) {
                    item.text = text.replace(LINE, &BREAK.to_string());
                }
            }
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            view,
            move |_| {
                this.at.set(k);
                this.sync();
                let buffer = view.buffer();
                let (start, end) = buffer.bounds();
                let text = buffer.text(&start, &end, true);
                if this.samples.iter().any(|s| *s == text) {
                    buffer.select_range(&end, &start);
                }
            }
        ));
        view.add_controller(focus);
        view.add_controller(self.keys(k, &view));
        let line = gtk::Box::builder()
            .spacing(8)
            .margin_end(12)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        let dot = gtk::Label::builder()
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(["dim-label"])
            .build();
        line.append(&dot);
        line.append(&view);
        let row = gtk::ListBoxRow::builder()
            .child(&line)
            .activatable(false)
            .focusable(false)
            .build();
        self.list.append(&row);
        // Hasta tener su ancho, una línea que se parte mediría de alto una letra por renglón.
        view.add_tick_callback(|view, _| {
            if view.width() <= 1 {
                return glib::ControlFlow::Continue;
            }
            view.set_wrap_mode(gtk::WrapMode::WordChar);
            glib::ControlFlow::Break
        });
        view
    }

    /// Los botones que no se pueden usar con este elemento, en gris.
    fn sync(&self) {
        let items = self.items.borrow();
        for (k, button) in self.buttons.iter().enumerate() {
            button.set_sensitive(act(&mut items.clone(), self.at.get(), k).is_some());
        }
    }

    fn keys(self: &Rc<Self>, k: usize, view: &gtk::TextView) -> gtk::EventControllerKey {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            view,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let buffer = view.buffer();
                let caret = buffer.iter_at_mark(&buffer.get_insert());
                let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
                let alt = state.contains(gdk::ModifierType::ALT_MASK);
                let what = match key {
                    gdk::Key::Return | gdk::Key::KP_Enter if shift => {
                        buffer.delete_selection(true, true);
                        buffer.insert_at_cursor(&LINE.to_string());
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Return | gdk::Key::KP_Enter => 0,
                    gdk::Key::BackSpace if buffer.char_count() == 0 => {
                        this.act(1);
                        if k > 0 {
                            this.focus(k - 1);
                        }
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Left if alt && shift => 2,
                    gdk::Key::Right if alt && shift => 3,
                    gdk::Key::Up if alt && shift => 4,
                    gdk::Key::Down if alt && shift => 5,
                    // En la primera y la última línea del texto se pasa al elemento de al lado.
                    gdk::Key::Up if !shift && !alt => {
                        if k > 0 && !view.backward_display_line(&mut caret.clone()) {
                            this.focus(k - 1);
                            return glib::Propagation::Stop;
                        }
                        return glib::Propagation::Proceed;
                    }
                    gdk::Key::Down if !shift && !alt => {
                        if !view.forward_display_line(&mut caret.clone()) || caret.is_end() {
                            this.focus(k + 1);
                            return glib::Propagation::Stop;
                        }
                        return glib::Propagation::Proceed;
                    }
                    _ => return glib::Propagation::Proceed,
                };
                this.act(what);
                glib::Propagation::Stop
            }
        ));
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(text: &str) -> Vec<Item> {
        text.split(' ')
            .map(|w| Item {
                level: w.chars().filter(|c| *c == '-').count(),
                text: w.trim_start_matches('-').into(),
                ..Default::default()
            })
            .collect()
    }

    fn after(text: &str, at: usize, what: usize) -> Option<(String, usize)> {
        let mut all = items(text);
        let at = act(&mut all, at, what)?;
        let lines = all.iter().map(|i| "-".repeat(i.level) + &i.text);
        Some((lines.collect::<Vec<_>>().join(" "), at))
    }

    #[test]
    fn the_buttons_move_an_item_with_what_hangs_from_it() {
        let some = |text: &str, at| Some((text.to_owned(), at));
        assert_eq!(after("a -b c", 0, 0), some("a -b  c", 2));
        assert_eq!(after("a -b --c d", 0, 1), some("b -c d", 0));
        assert_eq!(after("a", 0, 1), None);
        assert_eq!(after("a -b --c", 1, 2), some("a b -c", 1));
        assert_eq!(after("a b -c", 1, 3), some("a -b --c", 1));
        // No se puede dejar un nivel vacío entre medias.
        assert_eq!(after("a -b", 1, 3), None);
        assert_eq!(after("a -b c -d", 2, 4), some("c -d a -b", 0));
        assert_eq!(after("a -b c -d", 0, 5), some("c -d a -b", 2));
        assert_eq!(after("a -b c", 1, 5), None);
    }
}
