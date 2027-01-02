//! El panel de diapositivas: miniaturas, orden, y el botón de diapositiva nueva.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
};

use deckcraft_engine::model::{Master, Presentation, Slide, SlideId};
use gtk::{gdk, gio, glib, prelude::*};
use serde_json::json;

use crate::{
    drawing::{self, Lane},
    engine, footers, sections, t,
};

const WIDTH: f64 = 172.0;

/// La miniatura vale mientras la diapositiva, su número y sus patrones sean los mismos.
struct Drawn {
    slide: Arc<Slide>,
    masters: Vec<Arc<Master>>,
    index: usize,
}

struct Row {
    id: SlideId,
    row: gtk::ListBoxRow,
    picture: gtk::Picture,
    number: gtk::Label,
    drawn: RefCell<Option<Drawn>>,
    /// Con qué se puso al día: la diapositiva, su sitio y su alto.
    shown: RefCell<Option<(Arc<Slide>, usize, i32)>>,
}

pub struct Sidebar {
    uid: Cell<u64>,
    pub list: gtk::ListBox,
    rows: RefCell<Vec<Rc<Row>>>,
    /// El documento cuyas secciones se ven, y su última fila: las que no tienen diapositivas detrás.
    headed: RefCell<Option<Arc<Presentation>>>,
    end: RefCell<Option<gtk::ListBoxRow>>,
    syncing: Cell<bool>,
    drawing: Cell<bool>,
    changed: Rc<dyn Fn()>,
}

impl Sidebar {
    pub fn new(uid: u64, changed: Rc<dyn Fn()>) -> Rc<Self> {
        let list = gtk::ListBox::new();
        list.add_css_class("slides");
        list.set_selection_mode(gtk::SelectionMode::Browse);
        list.update_property(&[gtk::accessible::Property::Label(t!("Slides"))]);
        let this = Rc::new(Self {
            uid: Cell::new(uid),
            list,
            rows: RefCell::default(),
            headed: RefCell::default(),
            end: RefCell::default(),
            syncing: Cell::new(false),
            drawing: Cell::new(false),
            changed,
        });
        this.list.connect_row_selected(glib::clone!(
            #[weak]
            this,
            move |_, row| {
                let Some(row) = row.filter(|_| !this.syncing.get()) else {
                    return;
                };
                let _ = engine::run(this.uid.get(), "slide.go", json!({"index": row.index()}));
                (this.changed)();
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                if state.contains(gdk::ModifierType::ALT_MASK) {
                    return match key {
                        gdk::Key::Up | gdk::Key::KP_Up => this.shift(false),
                        gdk::Key::Down | gdk::Key::KP_Down => this.shift(true),
                        _ => glib::Propagation::Proceed,
                    };
                }
                let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
                if key == gdk::Key::Menu || (key == gdk::Key::F10 && shift) {
                    if let Some(row) = this.list.selected_row() {
                        open_menu(&row, row.width() / 2, row.height() / 2);
                    }
                    return glib::Propagation::Stop;
                }
                let command = match key {
                    gdk::Key::Delete | gdk::Key::BackSpace => "slide.delete",
                    gdk::Key::Return | gdk::Key::KP_Enter => "slide.new",
                    gdk::Key::d
                        if posy_ui::keys::state(key, state)
                            .contains(gdk::ModifierType::CONTROL_MASK) =>
                    {
                        "slide.duplicate"
                    }
                    _ => return glib::Propagation::Proceed,
                };
                this.run(command, json!({}));
                glib::Propagation::Stop
            }
        ));
        this.list.add_controller(keys);
        this
    }

    pub fn set_document(&self, uid: u64) {
        self.uid.set(uid);
    }

    /// Las miniaturas, para enseñarlas también en otro sitio.
    pub fn pictures(&self) -> HashMap<SlideId, gtk::Picture> {
        let rows = self.rows.borrow();
        rows.iter().map(|r| (r.id, r.picture.clone())).collect()
    }

    /// Mueve la diapositiva un sitio, con Alt y las flechas. El teclado se queda en ella, y el lector
    /// de pantalla dice su número nuevo al volver a enfocarla.
    fn shift(self: &Rc<Self>, down: bool) -> glib::Propagation {
        let from = self.list.selected_row().map(|row| row.index() as usize);
        let uid = self.uid.get();
        let divided = engine::read(uid, |d| !d.doc.sections.is_empty());
        if let Some(from) = from.filter(|_| divided == Some(true)) {
            self.keep_focus(|| {
                engine::step(uid, "Move Slide", |doc, selection| {
                    sections::shift(doc, selection, from, down).then_some(())
                });
            });
            return glib::Propagation::Stop;
        }
        let to = from.and_then(|from| {
            if down {
                Some(from + 1).filter(|to| *to < self.rows.borrow().len())
            } else {
                from.checked_sub(1)
            }
        });
        if let (Some(from), Some(to)) = (from, to) {
            self.run("slide.move", json!({"from": from, "to": to}));
        }
        glib::Propagation::Stop
    }

    fn run(self: &Rc<Self>, command: &str, params: serde_json::Value) {
        self.keep_focus(|| {
            let result = engine::run(self.uid.get(), command, params);
            if let ("slide.new", Ok(new)) = (command, result) {
                footers::follow(self.uid.get(), &new);
            }
        });
    }

    /// Hace algo con la diapositiva elegida sin que el teclado salga de la lista. Las filas se rehacen
    /// ya, y sin el foco: si se quita la que lo tiene, GTK lo mueve después por su cuenta.
    fn keep_focus(self: &Rc<Self>, act: impl FnOnce()) {
        act();
        // Sin diapositivas, que GTK lleve el foco a lo siguiente.
        let empty = engine::read(self.uid.get(), |d| d.doc.slides.is_empty()).unwrap_or(true);
        if let Some(window) = self.list.root().and_downcast::<gtk::Window>()
            && !empty
        {
            gtk::prelude::GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
        }
        self.sync();
        (self.changed)();
        self.focus_current();
    }

    pub fn focus_current(&self) {
        if let Some(row) = self.list.selected_row() {
            row.grab_focus();
        }
    }

    /// Iguala la lista con el documento y pide solo las miniaturas que han cambiado.
    pub fn sync(self: &Rc<Self>) {
        let Some((doc, current)) =
            engine::read(self.uid.get(), |d| (d.doc.clone(), d.selection.slide))
        else {
            return;
        };
        self.syncing.set(true);
        let same = {
            let rows = self.rows.borrow();
            rows.len() == doc.slides.len()
                && rows.iter().zip(&doc.slides).all(|(r, s)| r.id == s.id)
        };
        if !same {
            let mut old = self.rows.take();
            // Quitada de la lista, una fila elegida se sigue dando por elegida y no se deja elegir.
            self.list.select_row(gtk::ListBoxRow::NONE);
            self.list.remove_all();
            let rows: Vec<Rc<Row>> = doc
                .slides
                .iter()
                .map(|slide| match old.iter().position(|r| r.id == slide.id) {
                    Some(i) => old.swap_remove(i),
                    None => self.build(slide.id),
                })
                .collect();
            for row in &rows {
                self.list.append(&row.row);
            }
            self.rows.replace(rows);
            self.headed.take();
            self.end.take();
        }
        self.head(&doc);
        let ratio = doc.slide_size.height / doc.slide_size.width.max(1.0);
        let height = (WIDTH * ratio) as i32;
        for (i, (row, slide)) in self.rows.borrow().iter().zip(&doc.slides).enumerate() {
            // Con cada letra cambia una sola: repasar todas costaba más que dibujarla.
            let same = |s: &(Arc<Slide>, usize, i32)| {
                Arc::ptr_eq(&s.0, slide) && (s.1, s.2) == (i, height)
            };
            if row.shown.borrow().as_ref().is_some_and(same) {
                continue;
            }
            row.shown.replace(Some((slide.clone(), i, height)));
            row.number.set_label(&(i + 1).to_string());
            row.picture.set_size_request(WIDTH as i32, height);
            row.picture
                .set_opacity(if slide.hidden { 0.35 } else { 1.0 });
            let tip = slide
                .hidden
                .then_some(t!("Hidden: skipped when presenting"));
            // Ponerlo pregunta a la pantalla dónde está el puntero, aunque sea el mismo.
            if row.row.tooltip_text().as_deref() != tip {
                row.row.set_tooltip_text(tip);
            }
            let number = (i + 1).to_string();
            let mut name = t!("Slide {number}").replace("{number}", &number);
            let title = slide.title();
            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            if !title.is_empty() {
                name = format!("{name}. {title}");
            }
            row.row
                .update_property(&[gtk::accessible::Property::Label(&name)]);
        }
        let selected = self.rows.borrow().get(current).map(|r| r.row.clone());
        if let Some(row) = selected
            && !row.is_selected()
        {
            self.list.select_row(Some(&row));
            reveal(&self.list, &row);
        }
        self.syncing.set(false);
        self.draw(doc);
    }

    /// Cuántas filas hay y cuál está elegida.
    #[cfg(test)]
    pub fn state(&self) -> (usize, Option<i32>) {
        let row = self.list.selected_row().map(|r| r.index());
        (self.rows.borrow().len(), row)
    }

    /// Pone el nombre de cada sección encima de su primera miniatura.
    fn head(self: &Rc<Self>, doc: &Arc<Presentation>) {
        let old = self.headed.replace(Some(doc.clone()));
        if old.is_some_and(|old| sections::same(&old, doc)) {
            return;
        }
        if let Some(end) = self.end.take() {
            self.list.remove(&end);
        }
        let groups = sections::groups(doc);
        // Lo normal es no tener ninguna, y entonces no se hace nada.
        if groups.is_empty() {
            self.list.unset_header_func();
            return;
        }
        // Una sección vacía se ve delante de la siguiente; las del final necesitan una fila suya.
        if groups.last().is_some_and(|g| g.count == 0) {
            let end = gtk::ListBoxRow::builder()
                .selectable(false)
                .activatable(false)
                .can_focus(false)
                .css_classes(["sections-end"])
                .build();
            self.list.append(&end);
            self.end.replace(Some(end));
        }
        let this = Rc::downgrade(self);
        self.list.set_header_func(move |row, _| {
            let (Some(this), index) = (this.upgrade(), row.index() as usize) else {
                return;
            };
            // Delante va el hueco del número de la diapositiva: así empieza donde la miniatura.
            let number = this.rows.borrow().get(index).map(|r| r.number.clone());
            let mut header = None::<gtk::Box>;
            for (i, _) in groups.iter().enumerate().filter(|(_, g)| g.start == index) {
                let heading = sections::heading(&groups, i, WIDTH as i32);
                this.accept(&heading.button, i);
                let space = gtk::Label::builder()
                    .width_chars(2)
                    .css_classes(["caption", "numeric"])
                    .build();
                if let Some(number) = &number {
                    let same = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
                    same.add_widget(&space);
                    same.add_widget(number);
                }
                let line = gtk::Box::builder().css_classes(["section-line"]).build();
                line.append(&space);
                line.append(&heading.root);
                header
                    .get_or_insert_with(|| gtk::Box::new(gtk::Orientation::Vertical, 0))
                    .append(&line);
            }
            row.set_header(header.as_ref());
        });
    }

    /// Una miniatura que se suelta sobre el nombre de una sección pasa a ser la primera suya.
    fn accept(self: &Rc<Self>, heading: &gtk::MenuButton, section: usize) {
        let drop = gtk::DropTarget::new(glib::Type::U32, gdk::DragAction::MOVE);
        drop.connect_drop(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let Ok(id) = value.get::<u32>() else {
                    return false;
                };
                this.place(SlideId(id), None, section)
            }
        ));
        heading.add_controller(drop);
    }

    fn place(&self, id: SlideId, to: Option<usize>, section: usize) -> bool {
        let moved = engine::change(self.uid.get(), "Move Slide", |doc, selection| {
            sections::place(doc, selection, id, to, section);
        });
        // La lista no se puede rehacer mientras suelta una de sus filas.
        let changed = self.changed.clone();
        glib::idle_add_local_once(move || changed());
        moved.is_some()
    }

    /// Dibuja de una en una, empezando por la actual, hasta que no quede ninguna pendiente.
    fn draw(self: &Rc<Self>, doc: Arc<Presentation>) {
        if self.drawing.get() {
            return;
        }
        let current = self.list.selected_row().map_or(0, |r| r.index() as usize);
        let next = {
            let rows = self.rows.borrow();
            let stale = |i: &usize| {
                let (Some(row), Some(slide)) = (rows.get(*i), doc.slides.get(*i)) else {
                    return false;
                };
                !row.drawn.borrow().as_ref().is_some_and(|d| {
                    d.index == *i
                        && Arc::ptr_eq(&d.slide, slide)
                        && d.masters.len() == doc.masters.len()
                        && d.masters
                            .iter()
                            .zip(&doc.masters)
                            .all(|(a, b)| Arc::ptr_eq(a, b))
                })
            };
            let n = doc.slides.len();
            (current..n)
                .chain(0..current.min(n))
                .find(stale)
                .map(|i| (i, rows[i].clone()))
        };
        let Some((index, row)) = next else { return };
        self.drawing.set(true);
        let this = Rc::downgrade(self);
        let scale = f64::from(self.list.scale_factor());
        glib::spawn_future_local(async move {
            let job = doc.clone();
            let image = drawing::run(Lane::Thumbnails, move || {
                drawing::thumbnail(&job, index, WIDTH * scale)
            })
            .await;
            if let Some(texture) = image.and_then(drawing::texture) {
                row.picture.set_paintable(Some(&texture));
            }
            row.drawn.replace(Some(Drawn {
                slide: doc.slides[index].clone(),
                masters: doc.masters.clone(),
                index,
            }));
            if let Some(this) = this.upgrade() {
                this.drawing.set(false);
                if let Some(doc) = engine::read(this.uid.get(), |d| d.doc.clone()) {
                    this.draw(doc);
                }
            }
        });
    }

    fn build(self: &Rc<Self>, id: SlideId) -> Rc<Row> {
        let number = gtk::Label::new(None);
        number.add_css_class("caption");
        number.add_css_class("dim-label");
        number.add_css_class("numeric");
        number.set_width_chars(2);
        number.set_xalign(1.0);
        number.set_valign(gtk::Align::Start);
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Fill);
        picture.set_can_shrink(true);
        picture.set_halign(gtk::Align::Center);
        picture.add_css_class("slide-thumbnail");
        picture.set_overflow(gtk::Overflow::Hidden);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        content.append(&number);
        content.append(&picture);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));

        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        let value = id.0;
        drag.connect_prepare(move |_, _, _| {
            Some(gdk::ContentProvider::for_value(&value.to_value()))
        });
        drag.connect_drag_begin(glib::clone!(
            #[weak]
            picture,
            move |source, _| {
                if let Some(paintable) = picture.paintable() {
                    source.set_icon(Some(&paintable), 20, 20);
                }
            }
        ));
        row.add_controller(drag);

        let drop = gtk::DropTarget::new(glib::Type::U32, gdk::DragAction::MOVE);
        let below = |row: &gtk::ListBoxRow, y: f64| y > f64::from(row.height()) / 2.0;
        let mark = move |row: &gtk::ListBoxRow, side: Option<bool>| {
            row.remove_css_class("drop-above");
            row.remove_css_class("drop-below");
            if let Some(below) = side {
                row.add_css_class(if below { "drop-below" } else { "drop-above" });
            }
        };
        drop.connect_motion(glib::clone!(
            #[weak]
            row,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |_, _, y| {
                mark(&row, Some(below(&row, y)));
                gdk::DragAction::MOVE
            }
        ));
        drop.connect_leave(glib::clone!(
            #[weak]
            row,
            move |_| mark(&row, None)
        ));
        drop.connect_drop(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            row,
            #[upgrade_or]
            false,
            move |_, value, _, y| {
                mark(&row, None);
                let Ok(moved) = value.get::<u32>() else {
                    return false;
                };
                let at = row.index() as usize + usize::from(below(&row, y));
                let from = this.rows.borrow().iter().position(|r| r.id.0 == moved);
                let Some(from) = from else { return false };
                // El motor cuenta el destino sin la diapositiva que se mueve.
                let to = if from < at { at - 1 } else { at };
                // Con secciones, va a la de la miniatura sobre la que se suelta.
                let section = engine::read(this.uid.get(), |d| {
                    sections::at(&sections::groups(&d.doc), row.index() as usize)
                });
                if let Some(section) = section.flatten() {
                    return this.place(SlideId(moved), Some(to), section);
                }
                let ok = engine::run(
                    this.uid.get(),
                    "slide.move",
                    json!({"from": from, "to": to}),
                )
                .is_ok();
                (this.changed)();
                ok
            }
        ));
        row.add_controller(drop);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            row,
            move |_, _, x, y| {
                this.list.select_row(Some(&row));
                open_menu(&row, x as i32, y as i32);
            }
        ));
        row.add_controller(click);

        Rc::new(Row {
            id,
            row,
            picture,
            number,
            drawn: RefCell::new(None),
            shown: RefCell::new(None),
        })
    }
}

/// Desplaza el panel hasta esa fila de la lista.
pub fn reveal(list: &gtk::ListBox, row: &gtk::ListBoxRow) {
    let row = row.downgrade();
    let placed = Cell::new(false);
    list.add_tick_callback(move |list, _| {
        // Una fila nueva no tiene sitio hasta que pasa un dibujo.
        if !placed.replace(true) {
            return glib::ControlFlow::Continue;
        }
        // Con el panel tapado esto espera, y mientras tanto puede haberse elegido otra.
        let Some(row) = row.upgrade().filter(|row| row.is_selected()) else {
            return glib::ControlFlow::Break;
        };
        // La lista está dentro del panel, que es quien la desplaza, debajo de su selector.
        let scroll = list
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>();
        let page = list
            .ancestor(gtk::Viewport::static_type())
            .and_then(|view| view.first_child());
        if let (Some(scroll), Some(at)) = (scroll, page.and_then(|p| row.compute_bounds(&p))) {
            scroll
                .vadjustment()
                .clamp_page(f64::from(at.y()), f64::from(at.y() + at.height()));
        }
        glib::ControlFlow::Break
    });
}

fn open_menu(row: &gtk::ListBoxRow, x: i32, y: i32) {
    let menu = gtk::PopoverMenu::from_model(Some(&slide_menu()));
    menu.set_parent(row);
    menu.set_has_arrow(false);
    menu.set_halign(gtk::Align::Start);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    menu.connect_closed(|menu| {
        let menu = menu.clone();
        glib::idle_add_local_once(move || menu.unparent());
    });
    menu.popup();
}

fn slide_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let main = gio::Menu::new();
    main.append(Some(t!("New Slide")), Some("deck.slide-new"));
    main.append(Some(t!("Duplicate")), Some("deck.slide-duplicate"));
    main.append(Some(t!("Hide or Show")), Some("deck.slide-hide"));
    main.append(Some(t!("New Section from Here…")), Some("deck.section-add"));
    menu.append_section(None, &main);
    let clip = gio::Menu::new();
    clip.append(Some(t!("Cut")), Some("deck.slide-cut"));
    clip.append(Some(t!("Copy")), Some("deck.slide-copy"));
    clip.append(Some(t!("Paste")), Some("deck.paste"));
    menu.append_section(None, &clip);
    let end = gio::Menu::new();
    end.append(Some(t!("Delete")), Some("deck.slide-delete"));
    menu.append_section(None, &end);
    menu
}

/// Una copia para las miniaturas, con los textos de muestra en el idioma de la app.
fn translated(doc: &Arc<Presentation>, master: usize) -> Arc<Presentation> {
    let mut copy = Presentation::clone(doc);
    let Some(master) = copy.masters.get_mut(master) else {
        return doc.clone();
    };
    let master = Arc::make_mut(master);
    let layouts = master.layouts.iter_mut().flat_map(|l| &mut l.shapes);
    for shape in master.shapes.iter_mut().chain(layouts) {
        let paragraphs = shape.text.iter_mut().flat_map(|t| &mut t.paragraphs);
        for paragraph in paragraphs {
            if let [run] = paragraph.runs.as_mut_slice()
                && let Some(text) = crate::sample(&run.text)
            {
                run.text = text.to_string();
            }
        }
    }
    Arc::new(copy)
}

/// Rejilla con los diseños de la presentación. `pick` recibe el nombre del elegido.
pub fn layouts(uid: u64, pick: Rc<dyn Fn(&str)>) -> gtk::Widget {
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_min_children_per_line(2);
    flow.set_max_children_per_line(2);
    flow.set_homogeneous(true);
    // Con las flechas se elige la casilla, no el botón que lleva dentro.
    flow.connect_child_activated(|_, cell| {
        if let Some(button) = cell.child().and_downcast::<gtk::Button>() {
            button.emit_clicked();
        }
    });
    let Some((doc, current)) = engine::read(uid, |d| {
        (
            d.doc.clone(),
            d.doc.slides.get(d.selection.slide).map(|s| s.layout),
        )
    }) else {
        return flow.upcast();
    };
    let master = doc
        .masters
        .iter()
        .position(|m| current.is_some_and(|id| m.layout(id).is_some()))
        .unwrap_or(0);
    let doc = translated(&doc, master);
    let ratio = doc.slide_size.height / doc.slide_size.width.max(1.0);
    for (i, layout) in doc
        .masters
        .get(master)
        .map(|m| m.layouts.as_slice())
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        let picture = gtk::Picture::new();
        picture.set_size_request(120, (120.0 * ratio) as i32);
        picture.set_content_fit(gtk::ContentFit::Fill);
        picture.add_css_class("slide-thumbnail");
        picture.set_overflow(gtk::Overflow::Hidden);
        picture.set_halign(gtk::Align::Center);
        let label = gtk::Label::new(Some(crate::layout_name(&layout.name)));
        label.add_css_class("caption");
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(16);
        label.set_wrap(true);
        label.set_lines(2);
        label.set_justify(gtk::Justification::Center);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.append(&picture);
        content.append(&label);
        let button = gtk::Button::new();
        button.set_child(Some(&content));
        button.add_css_class("flat");
        button.set_tooltip_text(Some(crate::layout_name(&layout.name)));
        if current == Some(layout.id) {
            button.add_css_class("current");
        }
        let (name, pick) = (layout.name.clone(), pick.clone());
        button.connect_clicked(move |button| {
            if let Some(popover) = button
                .ancestor(gtk::Popover::static_type())
                .and_downcast::<gtk::Popover>()
            {
                popover.popdown();
            }
            pick(&name);
        });
        flow.append(&button);
        let doc = doc.clone();
        let scale = f64::from(picture.scale_factor());
        glib::spawn_future_local(async move {
            let job = move || drawing::design(&doc, master, Some(i), 120.0 * scale);
            if let Some(texture) = drawing::run(Lane::Thumbnails, job)
                .await
                .and_then(drawing::texture)
            {
                picture.set_paintable(Some(&texture));
            }
        });
    }
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(440);
    scroll.set_child(Some(&flow));
    scroll.upcast()
}
