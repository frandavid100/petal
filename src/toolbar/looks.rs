//! El espacio entre párrafos, los bordes y estilos de tabla y la sombra, en el menú de cada
//! elemento. Se crean la primera vez que se abre su menú y solo se ponen al día con él abierto.
use super::*;
use crate::{shadow, spacing, tables};
use gtk::cairo::Context;

/// Pone unos controles como está el documento.
type Sync = Box<dyn Fn(&Toolbar, u64)>;

pub(super) struct Late {
    popover: gtk::Popover,
    sync: OnceCell<Sync>,
}

impl Toolbar {
    fn late(
        self: &Rc<Self>,
        menu: &ElementMenu,
        page: &Page,
        build: impl Fn(&Rc<Self>, &Page) -> Sync + 'static,
    ) {
        let late = Rc::new(Late {
            popover: menu.popover.clone(),
            sync: OnceCell::new(),
        });
        self.late.borrow_mut().push(late.clone());
        let page = page.clone();
        // Este menú se llena al abrirlo: `connect_show` no llegaría a tiempo la primera vez.
        menu.connect_opening(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            late,
            move || {
                if late.sync.get().is_none() {
                    this.syncing.set(true);
                    let _ = late.sync.set(build(&this, &page));
                    this.syncing.set(false);
                }
                this.sync();
            }
        ));
    }

    pub(super) fn sync_late(&self) {
        let uid = self.uid.get();
        self.syncing.set(true);
        for late in self.late.borrow().iter() {
            if late.popover.is_visible()
                && let Some(sync) = late.sync.get()
            {
                sync(self, uid);
            }
        }
        self.syncing.set(false);
    }

    /// Los grosores de una línea.
    pub(super) fn widths(self: &Rc<Self>, pick: impl Fn(&Toolbar, f64) + 'static) -> gtk::Box {
        let row = even_row();
        let pick = Rc::new(pick);
        for width in WIDTHS {
            let area = drawing(28, 20, move |cr, w, h| {
                cr.set_line_width(width);
                cr.move_to(2.0, h / 2.0);
                cr.line_to(w - 2.0, h / 2.0);
                let _ = cr.stroke();
            });
            let button = gtk::Button::new();
            button.set_child(Some(&area));
            button.add_css_class("flat");
            name(
                &button,
                &format!("{} pt", width.to_string().replace('.', decimal())),
            );
            let pick = pick.clone();
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| pick(&this, width)
            ));
            row.append(&button);
        }
        row
    }

    pub(super) fn paragraph_spacing(self: &Rc<Self>, menu: &ElementMenu) {
        self.late(menu, menu.home(), |this, page| {
            page.heading(t!("Paragraph Spacing"));
            let spin = |text: &str, key: &'static str| {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let label = gtk::Label::new(Some(text));
                label.set_hexpand(true);
                label.set_xalign(0.0);
                label.set_margin_start(10);
                let spin = gtk::SpinButton::with_range(0.0, 200.0, 1.0);
                spin.set_width_chars(3);
                spin.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
                    label.upcast_ref()
                ])]);
                row.append(&label);
                row.append(&spin);
                page.widget(&row);
                spin.connect_value_changed(glib::clone!(
                    #[weak]
                    this,
                    move |spin| this.send("format.paragraph", json!({key: spin.value()}))
                ));
                this.gate(&row, "format.paragraph");
                spin
            };
            let before = spin(t!("Before"), "spaceBefore");
            let after = spin(t!("After"), "spaceAfter");
            Box::new(move |_, uid| {
                let (top, bottom) = engine::read(uid, spacing::current)
                    .flatten()
                    .unwrap_or_default();
                for (spin, value) in [(&before, top), (&after, bottom)] {
                    spin.set_digits(u32::from(value.fract() != 0.0));
                    spin.set_value(value);
                }
            })
        });
    }

    pub(super) fn borders_page(self: &Rc<Self>, menu: &ElementMenu) {
        let page = menu.submenu(t!("Borders"));
        let popover = menu.popover.clone();
        self.late(menu, &page, move |this, page| {
            let which = Rc::new(Cell::new(tables::EDGES[0]));
            let row = even_row();
            let mut group: Option<gtk::ToggleButton> = None;
            let labels = [
                t!("All Borders"),
                t!("Outside Borders"),
                t!("Inside Borders"),
                t!("Top Border"),
                t!("Bottom Border"),
            ];
            for (edge, label) in tables::EDGES.into_iter().zip(labels) {
                let button = gtk::ToggleButton::new();
                button.set_child(Some(&drawing(20, 20, move |cr, _, _| edge_icon(cr, edge))));
                button.add_css_class("flat");
                name(&button, label);
                button.set_group(group.as_ref());
                button.set_active(edge == which.get());
                button.connect_toggled(glib::clone!(
                    #[weak]
                    this,
                    #[strong]
                    which,
                    move |button| {
                        if button.is_active() {
                            which.set(edge);
                            this.sync_late();
                        }
                    }
                ));
                row.append(&button);
                group.get_or_insert(button);
            }
            // Cada vez se empieza por todos: lo que se eligió para otra tabla no se recuerda.
            // Al abrir y no al cerrar: la paleta cierra el menú antes de decir el color.
            if let Some(all) = group {
                popover.connect_show(move |_| all.set_active(true));
            }
            page.widget(&row);
            let weak = Rc::downgrade(this);
            let edge = which.clone();
            let palette = Palette::new(t!("No Border"), move |color| {
                if let Some(this) = weak.upgrade() {
                    let mut params = json!({"which": edge.get()});
                    match colors::name(color) {
                        Some(color) => params["color"] = color.into(),
                        None => params["none"] = true.into(),
                    }
                    this.send("table.borders", params);
                }
            });
            page.widget(&palette.root);
            let edge = which.clone();
            let widths = this.widths(move |this, width| {
                this.send(
                    "table.borders",
                    json!({"which": edge.get(), "width": width}),
                );
            });
            page.widget(&widths);
            let parts = [row.upcast::<gtk::Widget>(), palette.root.clone().upcast()];
            Box::new(move |_, uid| {
                let on = engine::enabled(uid, "table.borders");
                for part in parts.iter().chain([widths.upcast_ref()]) {
                    part.set_sensitive(on);
                }
                if let Some(theme) = engine::read(uid, colors::theme).flatten() {
                    palette.set_theme(&theme);
                }
                let now = engine::read(uid, |d| tables::current(d, which.get()));
                let (color, width) = now.unwrap_or_default();
                palette.set_current(color);
                mark(&widths, WIDTHS.iter().position(|w| Some(*w) == width));
            })
        });
    }

    pub(super) fn styles_page(self: &Rc<Self>, menu: &ElementMenu) {
        let page = menu.submenu(t!("Style"));
        self.late(menu, &page, |this, page| {
            let first = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let others = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let grid = gtk::Grid::new();
            let tiles = Rc::new(RefCell::new(vec![]));
            for (i, (id, label)) in tables::styles().into_iter().enumerate() {
                let tile = this.style_tile(id, &label);
                match i.checked_sub(2) {
                    None => first.append(&tile),
                    Some(i) => grid.attach(&tile, i as i32 % 7, i as i32 / 7, 1, 1),
                }
                tiles.borrow_mut().push((id.to_owned(), tile));
            }
            let fixed = tiles.borrow().len();
            first.append(&others);
            page.widget(&first);
            page.widget(&grid);
            let clear = this.order(page, t!("Clear Cell Formatting"), |this| {
                this.send("table.style", json!({"clear": true}));
            });
            let listed = RefCell::new(vec![]);
            let weak = Rc::downgrade(this);
            Box::new(move |_, uid| {
                let on = engine::enabled(uid, "table.style");
                first.set_sensitive(on);
                grid.set_sensitive(on);
                let own = on && engine::read(uid, tables::has_own) == Some(true);
                clear.set_sensitive(own);
                let mut extra = engine::read(uid, tables::file_styles).unwrap_or_default();
                // Los que caben en la fila.
                extra.truncate(5);
                if let Some(this) = weak.upgrade()
                    && *listed.borrow() != extra
                {
                    let mut tiles = tiles.borrow_mut();
                    for (_, tile) in tiles.drain(fixed..) {
                        others.remove(&tile);
                    }
                    for (id, label) in &extra {
                        let tile = this.style_tile(id, label);
                        others.append(&tile);
                        tiles.push((id.clone(), tile));
                    }
                    listed.replace(extra);
                }
                let now = engine::read(uid, tables::style).flatten();
                for (id, tile) in tiles.borrow().iter() {
                    set_current(tile, Some(id) == now.as_ref());
                    // Con los colores y las filas destacadas de ahora.
                    if let Some(area) = tile.child() {
                        area.queue_draw();
                    }
                }
            })
        });
    }

    fn style_tile(self: &Rc<Self>, id: &str, label: &str) -> gtk::Button {
        let area = gtk::DrawingArea::new();
        area.set_content_width(35);
        area.set_content_height(28);
        let (weak, style) = (Rc::downgrade(self), id.to_owned());
        area.set_draw_func(move |_, cr, w, h| {
            let uid = weak.upgrade().map(|this| this.uid.get());
            let look = uid.and_then(|uid| {
                engine::read(uid, |d| {
                    Some((tables::sample(d, &style)?, colors::theme(d)?))
                })
            });
            if let Some((sample, theme)) = look.flatten() {
                draw_sample(cr, (f64::from(w), f64::from(h)), &sample, &theme[0]);
            }
        });
        let button = gtk::Button::new();
        button.set_child(Some(&area));
        button.add_css_class("flat");
        button.add_css_class("shape-cell");
        name(&button, label);
        let style = id.to_owned();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.send("table.style", json!({"style": style}))
        ));
        button
    }

    pub(super) fn shadow_page(self: &Rc<Self>, menu: &ElementMenu) {
        let page = menu.submenu(t!("Shadow"));
        self.late(menu, &page, |this, page| {
            let row = even_row();
            let labels = [
                t!("No Shadow"),
                t!("Around"),
                t!("Below"),
                t!("Below and Right"),
                t!("Inside"),
            ];
            for (kind, label) in shadow::SHADOWS.into_iter().zip(labels) {
                let button = gtk::Button::new();
                button.set_child(Some(&drawing(36, 36, move |cr, _, _| {
                    shadow_icon(cr, kind)
                })));
                button.add_css_class("flat");
                name(&button, label);
                button.connect_clicked(glib::clone!(
                    #[weak]
                    this,
                    move |_| this.send("shape.effects", json!({"shadow": kind}))
                ));
                row.append(&button);
            }
            page.widget(&row);
            Box::new(move |_, uid| {
                row.set_sensitive(engine::enabled(uid, "shape.effects"));
                let now = engine::read(uid, shadow::current).flatten();
                mark(&row, shadow::SHADOWS.iter().position(|k| Some(*k) == now));
            })
        });
    }
}

fn name(button: &impl IsA<gtk::Widget>, label: &str) {
    button.set_tooltip_text(Some(label));
    button
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(label)]);
}

fn set_current(button: &impl IsA<gtk::Widget>, on: bool) {
    if on {
        button.add_css_class("current");
    } else {
        button.remove_css_class("current");
    }
}

/// Señala el botón de una fila que está puesto.
fn mark(row: &gtk::Box, at: Option<usize>) {
    let buttons = std::iter::successors(row.first_child(), |b| b.next_sibling());
    for (i, button) in buttons.enumerate() {
        set_current(&button, Some(i) == at);
    }
}

/// Un dibujo del color del texto.
fn drawing(w: i32, h: i32, draw: impl Fn(&Context, f64, f64) + 'static) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(w);
    area.set_content_height(h);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.set_draw_func(move |area, cr, w, h| {
        let c = area.color();
        cr.set_source_rgba(
            c.red().into(),
            c.green().into(),
            c.blue().into(),
            c.alpha().into(),
        );
        draw(cr, f64::from(w), f64::from(h));
    });
    area
}

/// Una tabla de 2 × 2 en un cuadro de 20: los bordes que se cambian, enteros; los demás, a puntos.
fn edge_icon(cr: &Context, edge: &str) {
    let (a, m, b) = (3.0, 10.0, 17.0);
    for (from, to, on) in [
        ((a, a), (b, a), matches!(edge, "all" | "outside" | "top")),
        ((a, b), (b, b), matches!(edge, "all" | "outside" | "bottom")),
        ((a, a), (a, b), matches!(edge, "all" | "outside")),
        ((b, a), (b, b), matches!(edge, "all" | "outside")),
        ((a, m), (b, m), matches!(edge, "all" | "inside")),
        ((m, a), (m, b), matches!(edge, "all" | "inside")),
    ] {
        cr.set_line_width(if on { 2.0 } else { 1.0 });
        cr.set_dash(if on { &[] } else { &[1.0, 2.0] }, 0.0);
        cr.move_to(from.0, from.1);
        cr.line_to(to.0, to.1);
        let _ = cr.stroke();
    }
}

/// Un papel blanco con su sombra, que se ve igual con el tema claro y con el oscuro.
fn shadow_icon(cr: &Context, kind: &str) {
    let (x, y, side) = (8.0, 8.0, 20.0);
    let paper = |grow: f64, dx: f64, dy: f64| {
        cr.rectangle(
            x - grow + dx,
            y - grow + dy,
            side + 2.0 * grow,
            side + 2.0 * grow,
        );
    };
    let steps = 7;
    let shift = match kind {
        "around" => Some((0.0, 0.0)),
        "below" => Some((0.0, 3.0)),
        "corner" => Some((3.0, 3.0)),
        _ => None,
    };
    if let Some((dx, dy)) = shift {
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.085);
        for i in 0..steps {
            paper(f64::from(i) * 0.8, dx, dy);
            let _ = cr.fill();
        }
    }
    cr.set_source_rgb(0.97, 0.97, 0.97);
    paper(0.0, 0.0, 0.0);
    let _ = cr.fill();
    if kind == "inner" {
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.11);
        for i in 1..=steps {
            let depth = f64::from(i) * 0.9;
            cr.rectangle(x, y, side, depth);
            cr.rectangle(x, y + depth, depth, side - depth);
            let _ = cr.fill();
        }
    }
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.35);
    cr.set_line_width(1.0);
    paper(-0.5, 0.0, 0.0);
    let _ = cr.stroke();
}

/// La muestra de un estilo de tabla, sobre el color de fondo de la presentación.
fn draw_sample(cr: &Context, (w, h): (f64, f64), sample: &tables::Sample, paper: &gtk::gdk::RGBA) {
    let (rows, cols) = tables::SAMPLE;
    cr.set_source_rgb(
        paper.red().into(),
        paper.green().into(),
        paper.blue().into(),
    );
    cr.rectangle(0.0, 0.0, w, h);
    let _ = cr.fill();
    let margin = 2.0;
    let (cw, ch) = (
        (w - 2.0 * margin) / cols as f64,
        (h - 2.0 * margin) / rows as f64,
    );
    let ink = |c: &deckcraft_engine::model::Rgba, alpha: f64| {
        let part = |v: u8| f64::from(v) / 255.0;
        cr.set_source_rgba(part(c.r), part(c.g), part(c.b), part(c.a) * alpha);
    };
    for (i, (fill, text)) in sample.fills.iter().zip(&sample.ink).enumerate() {
        let (x, y) = (
            margin + (i % cols) as f64 * cw,
            margin + (i / cols) as f64 * ch,
        );
        if let Some(fill) = fill {
            ink(fill, 1.0);
            cr.rectangle(x, y, cw, ch);
            let _ = cr.fill();
        }
        // El texto, como una raya.
        ink(text, 0.45);
        cr.rectangle(x + 2.5, (y + ch / 2.0).round() - 0.5, cw - 5.0, 1.0);
        let _ = cr.fill();
    }
    for ([x0, y0, x1, y1], color, width) in &sample.lines {
        ink(color, 1.0);
        cr.set_line_width(if *width > 1.5 { 1.6 } else { 0.8 });
        cr.move_to(margin + x0 * cw, margin + y0 * ch);
        cr.line_to(margin + x1 * cw, margin + y1 * ch);
        let _ = cr.stroke();
    }
}
