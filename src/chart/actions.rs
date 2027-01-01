//! Las acciones del menú de gráfico. En gris cuando lo elegido no es un gráfico que se pueda cambiar.
use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use deckcraft_engine::model::{PhType, ShapeId, ShapeKind, chart::Chart};
use gtk::{gio, glib};

use super::{
    data::Grid,
    editable, editor, grid,
    look::{self, Kind},
    restyle, selected, with_data,
};
use crate::{engine, placeholder, t, tab::Tab};

pub fn label(kind: Kind) -> &'static str {
    match kind {
        Kind::Column => t!("Columns"),
        Kind::Bar => t!("Bars"),
        Kind::Line => t!("Lines"),
        Kind::Area => t!("Area"),
        Kind::Pie => t!("Pie"),
        Kind::Doughnut => t!("Doughnut"),
        Kind::Scatter => t!("Scatter"),
    }
}

pub struct Actions {
    data: gio::SimpleAction,
    pub kind: gio::SimpleAction,
    title: gio::SimpleAction,
    legend: gio::SimpleAction,
    labels: gio::SimpleAction,
    lines: gio::SimpleAction,
    pub alt: gio::SimpleAction,
    /// El documento, el cambio y el objeto que enseñan ahora las acciones.
    shown: Cell<Option<(u64, u64, Option<u32>)>>,
}

impl Actions {
    pub fn new() -> Self {
        let plain = |name| gio::SimpleAction::new(name, None);
        let switch = |name| gio::SimpleAction::new_stateful(name, None, &false.to_variant());
        Self {
            data: plain("chart-data"),
            kind: gio::SimpleAction::new_stateful(
                "chart-kind",
                Some(glib::VariantTy::STRING),
                &"".to_variant(),
            ),
            title: plain("chart-title"),
            legend: switch("chart-legend"),
            labels: switch("chart-labels"),
            lines: switch("chart-grid"),
            alt: plain("chart-alt-text"),
            shown: Cell::new(None),
        }
    }

    pub fn install(&self, tab: &Weak<Tab>, group: &gio::SimpleActionGroup) {
        let on = |action: &gio::SimpleAction, run: fn(&Rc<Tab>)| {
            let tab = tab.clone();
            action.connect_activate(move |_, _| {
                if let Some(tab) = tab.upgrade() {
                    run(&tab);
                }
            });
            group.add_action(action);
        };
        on(&self.data, edit_data);
        on(&self.title, edit_title);
        on(&self.alt, Tab::alt_text);
        on(&self.legend, |tab| {
            change(tab, "Chart Elements", |raw| {
                look::set_legend(raw, !look::has_legend(raw))
            });
        });
        on(&self.labels, |tab| {
            change(tab, "Chart Elements", |raw| {
                look::set_labels(raw, !look::has_labels(raw))
            });
        });
        on(&self.lines, |tab| {
            change(tab, "Chart Elements", |raw| {
                look::set_grid(raw, !look::has_grid(raw)?)
            });
        });
        let with_kind = |action: &gio::SimpleAction, run: fn(&Rc<Tab>, Kind)| {
            let tab = tab.clone();
            action.connect_activate(move |_, id| {
                let kind = id.and_then(|id| id.str()).and_then(Kind::from_id);
                if let (Some(tab), Some(kind)) = (tab.upgrade(), kind) {
                    run(&tab, kind);
                }
            });
            group.add_action(action);
        };
        with_kind(&self.kind, |tab, kind| {
            change(tab, "Chart Type", move |raw| look::set_kind(raw, kind));
        });
        let insert = gio::SimpleAction::new("chart-insert", Some(glib::VariantTy::STRING));
        with_kind(&insert, insert_chart);
    }

    /// Pone las acciones como el gráfico elegido.
    pub fn sync(&self, uid: u64) {
        let now = engine::read(uid, |d| {
            let chart = match d.selection.shapes[..] {
                [id] => d
                    .shape(id)
                    .filter(|s| matches!(s.kind, ShapeKind::Chart(_))),
                _ => None,
            };
            (uid, d.revision, chart.map(|s| s.id.0))
        });
        if now.is_some() && self.shown.replace(now) == now {
            return;
        }
        let chart = selected(uid).map(|(_, chart)| chart);
        self.alt.set_enabled(chart.is_some());
        let chart = chart.filter(editable);
        // Un gráfico recién creado por el motor todavía no tiene su XML, pero se puede cambiar.
        let raw = chart.as_ref().and_then(|c| c.raw.as_deref());
        for action in [&self.title, &self.legend, &self.labels, &self.kind] {
            action.set_enabled(chart.is_some());
        }
        self.data
            .set_enabled(chart.as_ref().is_some_and(|c| !c.series.is_empty()));
        let lines = raw.and_then(look::has_grid);
        self.lines.set_enabled(lines.is_some());
        let set = |action: &gio::SimpleAction, on: bool| action.set_state(&on.to_variant());
        set(&self.legend, raw.is_some_and(look::has_legend));
        set(&self.labels, raw.is_some_and(look::has_labels));
        set(&self.lines, lines == Some(true));
        let kind = raw.and_then(look::kind).map_or("", Kind::id);
        self.kind.set_state(&kind.to_variant());
    }
}

/// Cambia el gráfico elegido.
fn change(tab: &Rc<Tab>, label: &str, run: impl Fn(&str) -> Option<String>) {
    let Some((id, chart)) = selected(tab.uid.get()) else {
        return;
    };
    finish(tab, id, label, restyle(&chart, run));
}

fn finish(tab: &Rc<Tab>, id: ShapeId, label: &str, chart: Option<Chart>) {
    match chart {
        Some(chart) => {
            super::replace(tab.uid.get(), id, label, chart);
            tab.changed();
        }
        None => tab.refuse("el gráfico no se ha podido cambiar"),
    }
}

fn edit_data(tab: &Rc<Tab>) {
    let Some((id, chart)) = selected(tab.uid.get()) else {
        return;
    };
    let Some(table) = grid(&chart) else {
        tab.toast(t!("This chart’s data can’t be edited here."));
        return;
    };
    let linked = editor::linked(&chart);
    // Al cerrarse, el foco vuelve a donde estaba: que no sea un menú que ya no está.
    tab.canvas.grab_focus();
    let weak = Rc::downgrade(tab);
    editor::open(&tab.root, table, linked, move |grid: Grid| {
        if let Some(tab) = weak.upgrade() {
            finish(&tab, id, "Chart Data", with_data(&chart, &grid));
        }
    });
}

fn edit_title(tab: &Rc<Tab>) {
    let Some((id, chart)) = selected(tab.uid.get()) else {
        return;
    };
    let old = chart.raw.as_deref().and_then(look::title);
    // Sin título propio, PowerPoint enseña a veces el nombre de la única serie.
    let old = old.or(chart.title.clone()).unwrap_or_default();
    let dialog = adw::AlertDialog::new(
        Some(t!("Chart Title")),
        Some(t!("Leave it empty to remove the title.")),
    );
    let entry = gtk::Entry::new();
    entry.set_text(&old);
    entry.set_activates_default(true);
    dialog.set_extra_child(Some(&entry));
    dialog.set_focus(Some(&entry));
    dialog.add_responses(&[("cancel", t!("Cancel")), ("save", t!("Save"))]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog.connect_response(
        Some("save"),
        glib::clone!(
            #[weak]
            tab,
            move |_, _| {
                let title = entry.text().trim().to_owned();
                let new = restyle(&chart, |raw| look::set_title(raw, &title));
                finish(&tab, id, "Chart Title", new);
            }
        ),
    );
    dialog.present(Some(&tab.root));
}

/// Inserta un gráfico y abre sus datos, que son de muestra.
fn insert_chart(tab: &Rc<Tab>, kind: Kind) {
    let uid = tab.uid.get();
    let spot = placeholder::find(uid, PhType::Chart);
    let Some(id) = super::insert(uid, kind) else {
        tab.refuse("el gráfico no se ha podido insertar");
        return;
    };
    if let Some(spot) = spot {
        placeholder::fill(uid, spot, id);
    }
    tab.changed();
    edit_data(tab);
}
