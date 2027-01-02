//! La ventana para cambiar los datos de un gráfico: una fila por categoría y una columna por serie,
//! con una fila y una columna de más para seguir escribiendo.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use adw::prelude::*;
use gtk::{gdk, glib};

use super::data::{Grid, Role};
use crate::t;

/// Una celda: fila de la lista (la 0 son los nombres) y columna.
type At = (u32, usize);

pub struct Editor {
    dialog: adw::Dialog,
    view: gtk::ColumnView,
    model: gtk::StringList,
    grid: RefCell<Grid>,
    /// Las celdas que se ven ahora.
    entries: RefCell<HashMap<At, gtk::Entry>>,
    at: Cell<At>,
    loading: Cell<bool>,
    apply: gtk::Button,
    drop_row: gtk::Button,
    drop_series: gtk::Button,
}

/// Abre la ventana. `done` recibe los datos si se aceptan.
pub fn open(
    parent: &impl IsA<gtk::Widget>,
    mut grid: Grid,
    linked: bool,
    done: impl Fn(Grid) + 'static,
) -> Rc<Editor> {
    grid.add_row();
    if grid.more {
        grid.add_series();
    }
    let button = |icon: &str, label: &str| {
        let content = adw::ButtonContent::builder()
            .icon_name(icon)
            .label(label)
            .build();
        gtk::Button::builder()
            .child(&content)
            .css_classes(["flat"])
            .focus_on_click(false)
            .build()
    };
    let model = gtk::StringList::new(&vec![""; grid.rows() + 1]);
    let view = gtk::ColumnView::builder()
        .model(&gtk::NoSelection::new(Some(model.clone())))
        .show_row_separators(true)
        .show_column_separators(true)
        .tab_behavior(gtk::ListTabBehavior::Item)
        .css_classes(["chart-data"])
        .build();
    // Los nombres van en la primera fila, donde se pueden escribir.
    if let Some(header) = view.first_child() {
        header.set_visible(false);
    }
    let this = Rc::new(Editor {
        dialog: adw::Dialog::builder()
            .title(t!("Chart Data"))
            .content_width(680)
            .content_height(460)
            .build(),
        view,
        model,
        grid: RefCell::new(grid),
        entries: RefCell::default(),
        at: Cell::new((1, 0)),
        loading: Cell::new(false),
        apply: gtk::Button::builder()
            .label(t!("Apply"))
            .css_classes(["suggested-action"])
            .build(),
        drop_row: button("list-remove-symbolic", t!("Delete Row")),
        drop_series: button("list-remove-symbolic", t!("Delete Series")),
    });
    this.columns();

    let cancel = gtk::Button::with_label(t!("Cancel"));
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    header.pack_end(&this.apply);
    let bar = gtk::ActionBar::new();
    bar.pack_start(&this.drop_row);
    bar.pack_start(&this.drop_series);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&this.view)
        .vexpand(true)
        .css_classes(["view"])
        .build();
    let body = adw::ToolbarView::new();
    body.add_top_bar(&header);
    if linked {
        let banner = adw::Banner::new(t!(
            "This data comes from another file. If you change it, the chart will no longer be linked to that file."
        ));
        banner.set_revealed(true);
        body.add_top_bar(&banner);
    }
    body.set_content(Some(&scroll));
    body.add_bottom_bar(&bar);
    this.dialog.set_child(Some(&body));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        this,
        move |_| {
            this.dialog.close();
        }
    ));
    this.apply.connect_clicked(glib::clone!(
        #[weak]
        this,
        move |_| {
            let mut grid = this.grid.borrow().clone();
            grid.trim();
            this.dialog.close();
            done(grid);
        }
    ));
    this.drop_row.connect_clicked(glib::clone!(
        #[weak]
        this,
        move |_| this.remove_row()
    ));
    this.drop_series.connect_clicked(glib::clone!(
        #[weak]
        this,
        move |_| this.remove_series()
    ));
    // La ventana es la dueña del editor.
    let own = RefCell::new(Some(this.clone()));
    this.dialog.connect_closed(move |_| {
        if let Some(this) = own.take() {
            this.entries.borrow_mut().clear();
        }
    });
    this.check();
    this.dialog.present(Some(parent));
    let first = this.first_value();
    glib::idle_add_local_once(glib::clone!(
        #[weak]
        this,
        move || this.go(first)
    ));
    this
}

impl Editor {
    /// Donde se empieza a escribir: el primer valor.
    fn first_value(&self) -> At {
        let grid = self.grid.borrow();
        let column = grid.columns.iter().position(|c| c.role != Role::Label);
        (1, column.unwrap_or(0))
    }

    /// Pone una columna de la lista por cada una de los datos.
    fn columns(self: &Rc<Self>) {
        let list = self.view.columns();
        while let Some(column) = list.item(0).and_downcast::<gtk::ColumnViewColumn>() {
            self.view.remove_column(&column);
        }
        self.entries.borrow_mut().clear();
        for i in 0..self.grid.borrow().columns.len() {
            self.append(i);
        }
    }

    fn append(self: &Rc<Self>, column: usize) {
        let label = self.grid.borrow().columns[column].role == Role::Label;
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                item.set_focusable(false);
                let entry = gtk::Entry::builder().has_frame(false).build();
                gtk::prelude::EntryExt::set_alignment(&entry, if label { 0.0 } else { 1.0 });
                this.connect(&entry, item, column);
                item.set_child(Some(&entry));
            }
        ));
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                if let Some(entry) = item.child().and_downcast::<gtk::Entry>() {
                    let at = (item.position(), column);
                    this.entries.borrow_mut().insert(at, entry.clone());
                    this.fill(&entry, at);
                }
            }
        ));
        factory.connect_unbind(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let child = item.child().and_downcast::<gtk::Entry>();
                let mut entries = this.entries.borrow_mut();
                entries.retain(|_, entry| Some(&*entry) != child.as_ref());
            }
        ));
        let view = gtk::ColumnViewColumn::new(None, Some(factory));
        // «Serie nueva» tiene que caber también con el texto grande.
        let grid = self.grid.borrow();
        let width = if label {
            170
        } else if grid.more && column + 1 == grid.columns.len() {
            let hint = self.view.create_pango_layout(Some(t!("New Series")));
            (hint.pixel_size().0 * 6 / 5 + 24).max(110)
        } else {
            110
        };
        view.set_fixed_width(width);
        view.set_expand(label);
        self.view.append_column(&view);
    }

    fn connect(self: &Rc<Self>, entry: &gtk::Entry, item: &gtk::ListItem, column: usize) {
        entry.connect_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            item,
            move |entry| {
                if !this.loading.get() {
                    this.set((item.position(), column), entry.text().as_str());
                }
            }
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            item,
            move |_| {
                this.at.set((item.position(), column));
                this.check();
            }
        ));
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            item,
            #[weak]
            entry,
            move |_| {
                entry.select_region(0, 0);
                this.tidy(&entry, (item.position(), column));
            }
        ));
        entry.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            item,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let state = posy_ui::keys::state(key, state);
                let back = state.contains(gdk::ModifierType::SHIFT_MASK);
                let row = item.position();
                if state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                    return glib::Propagation::Proceed;
                }
                let down = match key {
                    gdk::Key::Up => false,
                    gdk::Key::Down => true,
                    gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => !back,
                    _ => return glib::Propagation::Proceed,
                };
                let to = if down { row + 1 } else { row.saturating_sub(1) };
                if to < this.model.n_items() {
                    this.go((to, column));
                }
                glib::Propagation::Stop
            }
        ));
        entry.add_controller(keys);
        // Lo copiado de una hoja de cálculo se reparte por las celdas.
        if let Some(inner) = entry.delegate().and_downcast::<gtk::Text>() {
            inner.connect_paste_clipboard(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[weak]
                item,
                move |inner| {
                    glib::signal::signal_stop_emission_by_name(inner, "paste-clipboard");
                    let at = (item.position(), column);
                    glib::spawn_future_local(glib::clone!(
                        #[weak]
                        inner,
                        async move {
                            if let Ok(Some(text)) = inner.clipboard().read_text_future().await {
                                this.paste(&inner, at, &text);
                            }
                        }
                    ));
                }
            ));
        }
    }

    fn paste(self: &Rc<Self>, inner: &gtk::Text, at: At, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let block = text.strip_suffix('\n').unwrap_or(&text);
        if !block.contains(['\t', '\n']) {
            inner.delete_selection();
            let mut place = inner.position();
            inner.insert_text(block, &mut place);
            inner.set_position(place);
            return;
        }
        // Una tabla copiada con sus títulos los trae en la primera línea.
        let titles = at.0 == 1 && block.contains('\n') && {
            let grid = self.grid.borrow();
            let mut names = block
                .split('\n')
                .next()
                .unwrap_or("")
                .split('\t')
                .enumerate()
                .filter(|(i, _)| {
                    let own = grid.columns.get(at.1 + i);
                    own.is_none_or(|c| c.role != Role::Label)
                })
                .map(|(_, name)| name.trim())
                .peekable();
            names.peek().is_some()
                && names.all(|n| !n.is_empty() && super::data::parse(n, grid.decimal).is_none())
        };
        let at = (at.0 - u32::from(titles), at.1);
        for (i, line) in block.split('\n').enumerate() {
            for (j, value) in line.split('\t').enumerate() {
                let to = (at.0 as usize + i, at.1 + j);
                self.set((to.0 as u32, to.1), value.trim());
                let mut grid = self.grid.borrow_mut();
                if (1..=grid.rows()).contains(&to.0) && to.1 < grid.columns.len() {
                    grid.tidy(to.1, to.0 - 1);
                }
            }
        }
        self.reload();
        self.go((at.0.max(1), at.1));
    }

    fn text(&self, (row, column): At) -> String {
        let grid = self.grid.borrow();
        let Some(column) = grid.columns.get(column) else {
            return String::new();
        };
        match (row, column.role) {
            (0, Role::Value) => column.name.clone(),
            (0, Role::X) => t!("X Values").into(),
            (0, Role::Size) => t!("Size").into(),
            (0, Role::Label) => String::new(),
            _ => column
                .cells
                .get(row as usize - 1)
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn fill(&self, entry: &gtk::Entry, at: At) {
        let was = self.loading.replace(true);
        entry.set_text(&self.text(at));
        self.loading.set(was);
        let grid = self.grid.borrow();
        let Some(column) = grid.columns.get(at.1) else {
            return;
        };
        let head = at.0 == 0;
        entry.set_sensitive(!head || column.role == Role::Value);
        let name = match (head, column.role) {
            (true, _) => t!("Series Name").to_owned(),
            (false, Role::Label) => t!("Category").to_owned(),
            (false, Role::Value) => column.name.clone(),
            (false, Role::X) => t!("X Values").to_owned(),
            (false, Role::Size) => t!("Size").to_owned(),
        };
        entry.update_property(&[gtk::accessible::Property::Label(&name)]);
        // Dónde se puede seguir escribiendo.
        entry.set_placeholder_text(hint(&grid, at));
        for (class, on) in [("heading", head), ("error", !valid(&grid, at))] {
            if on {
                entry.add_css_class(class);
            } else {
                entry.remove_css_class(class);
            }
        }
    }

    /// Apunta lo escrito, y añade una fila o una serie más si era la última.
    fn set(self: &Rc<Self>, at: At, text: &str) {
        let (row, column) = (at.0 as usize, at.1);
        {
            let mut grid = self.grid.borrow_mut();
            while !text.is_empty() && grid.more && column >= grid.columns.len() {
                grid.add_series();
            }
            while !text.is_empty() && row > grid.rows() {
                grid.add_row();
            }
            let Some(own) = grid.columns.get_mut(column) else {
                return;
            };
            match (row, own.role) {
                (0, Role::Value) => own.name = text.into(),
                (0, _) => return,
                _ => match own.cells.get_mut(row - 1) {
                    Some(cell) => *cell = text.into(),
                    None => return,
                },
            }
            if !text.is_empty() {
                if row == grid.rows() {
                    grid.add_row();
                }
                if column + 1 == grid.columns.len() && grid.more {
                    grid.add_series();
                }
            }
        }
        self.grow();
        if let Some(entry) = self.entries.borrow().get(&at) {
            if valid(&self.grid.borrow(), at) {
                entry.remove_css_class("error");
            } else {
                entry.add_css_class("error");
            }
        }
        self.check();
    }

    /// Al salir de una celda se ve cómo se ha entendido.
    fn tidy(&self, entry: &gtk::Entry, at: At) {
        let row = at.0 as usize;
        {
            let mut grid = self.grid.borrow_mut();
            if row == 0 || row > grid.rows() || at.1 >= grid.columns.len() {
                return;
            }
            grid.tidy(at.1, row - 1);
        }
        if entry.text() != self.text(at) {
            self.fill(entry, at);
        }
    }

    /// Enseña las filas y las columnas que se hayan añadido.
    fn grow(self: &Rc<Self>) {
        let (rows, columns) = {
            let grid = self.grid.borrow();
            (grid.rows() as u32 + 1, grid.columns.len())
        };
        let more = self.model.n_items() < rows;
        while self.model.n_items() < rows {
            self.model.append("");
        }
        let shown = self.view.columns().n_items() as usize;
        for column in shown..columns {
            self.append(column);
        }
        if more || shown < columns {
            self.reload();
        }
    }

    /// Vuelve a escribir las celdas que se ven, menos la que ya dice lo que toca.
    fn reload(&self) {
        let entries: Vec<(At, gtk::Entry)> = self
            .entries
            .borrow()
            .iter()
            .map(|(at, entry)| (*at, entry.clone()))
            .collect();
        for (at, entry) in entries {
            if entry.text() == self.text(at) {
                // Sin mover el cursor de donde se escribe.
                entry.set_placeholder_text(hint(&self.grid.borrow(), at));
            } else {
                self.fill(&entry, at);
            }
        }
    }

    fn check(&self) {
        let grid = self.grid.borrow();
        let (row, column) = self.at.get();
        let good =
            (0..grid.columns.len()).all(|c| (1..=grid.rows() as u32).all(|r| valid(&grid, (r, c))));
        self.apply.set_sensitive(good);
        // Ni la última fila, que está vacía, ni la única que queda.
        let row = row as usize;
        self.drop_row
            .set_sensitive(row > 0 && row < grid.rows() && grid.rows() > 2);
        let own = grid.columns.get(column).is_some_and(|c| c.series.is_some());
        let spare = usize::from(grid.more);
        let last = grid.more && column + 1 == grid.columns.len();
        self.drop_series
            .set_sensitive(own && !last && grid.series_count() > 1 + spare);
    }

    fn remove_row(self: &Rc<Self>) {
        let (row, column) = self.at.get();
        if row == 0 {
            return;
        }
        self.grid.borrow_mut().remove_row(row as usize - 1);
        self.model.remove(self.model.n_items() - 1);
        self.reload();
        self.check();
        self.go((row, column));
    }

    fn remove_series(self: &Rc<Self>) {
        let (row, column) = self.at.get();
        self.grid.borrow_mut().remove_series(column);
        self.columns();
        self.check();
        let left = self.grid.borrow().columns.len();
        self.go((row, column.min(left.saturating_sub(1))));
    }

    /// Lleva el foco a una celda, y la vista con él.
    fn go(self: &Rc<Self>, at: At) {
        let list = self.view.columns();
        let column = list
            .item(at.1 as u32)
            .and_downcast::<gtk::ColumnViewColumn>();
        let flags = gtk::ListScrollFlags::NONE;
        self.view.scroll_to(at.0, column.as_ref(), flags, None);
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move || {
                let entry = this.entries.borrow().get(&at).cloned();
                if let Some(entry) = entry {
                    entry.grab_focus();
                }
            }
        ));
    }
}

/// Lo que dicen en gris la serie y la categoría de más.
fn hint(grid: &Grid, (row, column): At) -> Option<&'static str> {
    let own = grid.columns.get(column)?;
    if row == 0 {
        (grid.more && column + 1 == grid.columns.len()).then_some(t!("New Series"))
    } else {
        (own.role == Role::Label && row as usize == grid.rows()).then_some(t!("New Category"))
    }
}

fn valid(grid: &Grid, (row, column): At) -> bool {
    row == 0 || row as usize > grid.rows() || grid.valid(column, row as usize - 1)
}

/// ¿Vienen los datos de otro archivo?
pub fn linked(chart: &deckcraft_engine::model::chart::Chart) -> bool {
    let kind = |k: &str| matches!(k.rsplit('/').next(), Some("oleObject" | "package"));
    chart
        .kept
        .rels
        .iter()
        .any(|r| r.external && kind(&r.rel_type))
}
