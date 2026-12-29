//! Piezas comunes: filas de menú, desplegables con un nivel de submenús y paletas de color.
use std::rc::Rc;

use gtk::{gdk, glib, prelude::*};

use crate::{engine, t};

pub fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

pub fn icon_toggle(icon: &str, label: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::new();
    button.set_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Un botón de la barra inferior que abre un desplegable hacia arriba.
pub fn menu_button(icon: &str, label: &str, popover: &gtk::Popover) -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    content.append(&gtk::Image::from_icon_name(icon));
    content.append(&gtk::Image::from_icon_name("pan-up-symbolic"));
    button.set_child(Some(&content));
    button.set_direction(gtk::ArrowType::Up);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.set_popover(Some(popover));
    button
}

pub fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn heading(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("heading");
    label
}

/// Una fila de menú: texto a la izquierda y, si lleva a otra página, una flecha.
pub fn row(text: &str, icon: Option<&str>, forward: bool) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    if let Some(icon) = icon {
        content.append(&gtk::Image::from_icon_name(icon));
    }
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    content.append(&label);
    if forward {
        content.append(&gtk::Image::from_icon_name("go-next-symbolic"));
    }
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("flat");
    button.add_css_class("menu-row");
    button
}

/// Una fila que ejecuta una acción `deck.` y se ve en gris cuando no se puede usar.
pub fn command_row(text: &str, icon: Option<&str>, action: &str) -> gtk::Button {
    let button = row(text, icon, false);
    button.set_action_name(Some(action));
    button
}

/// Desplegable con una página principal y submenús de un solo nivel.
pub struct Pages {
    pub popover: gtk::Popover,
    pub home: gtk::Box,
    stack: gtk::Stack,
}

impl Pages {
    pub fn new(width: i32) -> Self {
        let popover = gtk::Popover::new();
        popover.add_css_class("petal-popover");
        popover.set_position(gtk::PositionType::Top);
        let stack = gtk::Stack::new();
        stack.set_vhomogeneous(false);
        stack.set_hhomogeneous(true);
        stack.set_interpolate_size(true);
        stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
        stack.set_transition_duration(160);
        stack.set_width_request(width);
        let home = column(2);
        stack.add_named(&home, Some("home"));
        popover.set_child(Some(&stack));
        popover.connect_closed(glib::clone!(
            #[weak]
            stack,
            move |_| {
                stack.set_visible_child_full("home", gtk::StackTransitionType::None);
            }
        ));
        Self {
            popover,
            home,
            stack,
        }
    }

    /// Añade a la página principal la entrada a un submenú y devuelve la caja de este.
    pub fn page(&self, title: &str, icon: Option<&str>) -> (gtk::Button, gtk::Box) {
        let entry = row(title, icon, true);
        self.home.append(&entry);
        let page = column(6);
        let bar = gtk::CenterBox::new();
        let back = icon_button("go-previous-symbolic", t!("Back"));
        bar.set_start_widget(Some(&back));
        bar.set_center_widget(Some(&heading(title)));
        page.append(&bar);
        let body = column(6);
        page.append(&body);
        self.stack.add_named(&page, Some(title));
        let name = title.to_string();
        entry.connect_clicked(glib::clone!(
            #[weak(rename_to = stack)]
            self.stack,
            move |_| stack.set_visible_child_name(&name)
        ));
        back.connect_clicked(glib::clone!(
            #[weak(rename_to = stack)]
            self.stack,
            move |_| stack.set_visible_child_name("home")
        ));
        (entry, body)
    }

    pub fn separator(&self) {
        let line = gtk::Separator::new(gtk::Orientation::Horizontal);
        line.set_margin_top(4);
        line.set_margin_bottom(4);
        self.home.append(&line);
    }
}

/// Los colores del tema, por su nombre en el archivo: así siguen al tema si este cambia.
const THEME: [(&str, usize); 10] = [
    ("bg1", 1),
    ("tx1", 0),
    ("bg2", 3),
    ("tx2", 2),
    ("accent1", 4),
    ("accent2", 5),
    ("accent3", 6),
    ("accent4", 7),
    ("accent5", 8),
    ("accent6", 9),
];
const STANDARD: [&str; 10] = [
    "#C01C28", "#E66100", "#F5C211", "#2EC27E", "#1C71D8", "#1A5FB4", "#813D9C", "#865E3C",
    "#77767B", "#241F31",
];

fn swatch(paint: Rc<dyn Fn() -> gdk::RGBA>, label: &str) -> gtk::Button {
    let area = gtk::DrawingArea::new();
    area.set_content_width(24);
    area.set_content_height(24);
    area.set_draw_func(move |area, cr, w, h| {
        let c = paint();
        let r = f64::from(w.min(h)) / 2.0;
        cr.arc(
            f64::from(w) / 2.0,
            f64::from(h) / 2.0,
            r - 1.0,
            0.0,
            std::f64::consts::TAU,
        );
        cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
        let _ = cr.fill_preserve();
        let edge = area.color();
        cr.set_source_rgba(
            edge.red().into(),
            edge.green().into(),
            edge.blue().into(),
            0.25,
        );
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    });
    let button = gtk::Button::new();
    button.set_child(Some(&area));
    button.add_css_class("flat");
    button.add_css_class("swatch");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Paleta con los colores del tema, unos fijos y «Más colores». `pick` recibe el color como lo
/// entiende el motor.
pub fn palette(uid: u64, pick: Rc<dyn Fn(&str)>) -> gtk::Box {
    let body = column(6);
    let grid = gtk::Grid::new();
    grid.set_column_spacing(2);
    grid.set_row_spacing(2);
    grid.set_halign(gtk::Align::Center);
    for (i, (name, slot)) in THEME.into_iter().enumerate() {
        let paint = Rc::new(move || theme_color(uid, slot));
        let button = swatch(paint, t!("Theme color"));
        let pick = pick.clone();
        button.connect_clicked(move |_| pick(name));
        grid.attach(&button, (i % 5) as i32, (i / 5) as i32, 1, 1);
    }
    for (i, hex) in STANDARD.into_iter().enumerate() {
        let c = gdk::RGBA::parse(hex).unwrap_or(gdk::RGBA::BLACK);
        let button = swatch(Rc::new(move || c), hex);
        let pick = pick.clone();
        button.connect_clicked(move |_| pick(hex));
        grid.attach(&button, (i % 5) as i32, 3 + (i / 5) as i32, 1, 1);
    }
    let gap = gtk::Separator::new(gtk::Orientation::Horizontal);
    grid.attach(&gap, 0, 2, 5, 1);
    body.append(&grid);
    let more = row(t!("More Colors…"), None, false);
    more.connect_clicked(move |button| {
        let window = button.root().and_downcast::<gtk::Window>();
        if let Some(popover) = button
            .ancestor(gtk::Popover::static_type())
            .and_downcast::<gtk::Popover>()
        {
            popover.popdown();
        }
        let dialog = gtk::ColorDialog::builder().with_alpha(false).build();
        let pick = pick.clone();
        glib::spawn_future_local(async move {
            if let Ok(c) = dialog.choose_rgba_future(window.as_ref(), None).await {
                let part = |v: f32| (v * 255.0).round() as u8;
                pick(&format!(
                    "#{:02X}{:02X}{:02X}",
                    part(c.red()),
                    part(c.green()),
                    part(c.blue())
                ));
            }
        });
    });
    body.append(&more);
    body
}

fn theme_color(uid: u64, slot: usize) -> gdk::RGBA {
    engine::read(uid, |d| {
        let slide = d.doc.slides.get(d.selection.slide)?;
        let master = d
            .doc
            .masters
            .iter()
            .find(|m| m.layout(slide.layout).is_some())
            .or(d.doc.masters.first())?;
        let hex = master.scheme().colors.get(slot)?.hex();
        gdk::RGBA::parse(format!("#{}", hex.trim_start_matches('#'))).ok()
    })
    .flatten()
    .unwrap_or(gdk::RGBA::BLACK)
}
