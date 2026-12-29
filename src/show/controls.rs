//! Los controles de un vídeo o un sonido al presentar: salen al mover el puntero sobre él y se van
//! solos. La presentación puede traerlos desactivados.
use std::{cell::Cell, rc::Rc};

use deckcraft_engine::model::ShapeId;
use gtk::{glib, graphene, prelude::*};

use super::{Show, Stage, media::What, now, presenter::duration};
use crate::{t, ui};

/// Lo que tardan en irse con el puntero quieto, en segundos.
const AWAKE: f64 = 2.0;
const WIDTH: (f64, f64) = (300.0, 480.0);
const HEIGHT: f64 = 46.0;
const GAP: f64 = 8.0;

pub struct Controls {
    stage: Stage,
    bar: gtk::Box,
    button: gtk::Button,
    scale: gtk::Scale,
    time: gtk::Label,
    clip: Cell<Option<ShapeId>>,
    playing: Cell<bool>,
    /// Dónde está el puntero y cuándo se movió.
    pointer: Cell<Option<(f64, f64, f64)>>,
    place: Cell<(i32, i32, i32)>,
}

impl Controls {
    /// Los pone sobre `stage`, que está dentro de un `GtkOverlay`.
    pub fn new(show: &Rc<Show>, stage: &Stage) -> Rc<Self> {
        let button = ui::icon_button("media-playback-start-symbolic", t!("Play"));
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.1);
        scale.set_draw_value(false);
        scale.set_hexpand(true);
        scale.update_property(&[gtk::accessible::Property::Label(t!("Playback Position"))]);
        let time = gtk::Label::new(None);
        time.add_css_class("numeric");
        time.set_margin_end(6);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        for class in ["osd", "toolbar", "media-controls"] {
            bar.add_css_class(class);
        }
        bar.set_halign(gtk::Align::Start);
        bar.set_valign(gtk::Align::Start);
        // El teclado sigue siendo de la presentación.
        bar.set_can_focus(false);
        bar.append(&button);
        bar.append(&scale);
        bar.append(&time);
        bar.set_visible(false);
        let this = Rc::new(Self {
            stage: stage.clone(),
            bar,
            button,
            scale,
            time,
            clip: Cell::default(),
            playing: Cell::new(false),
            pointer: Cell::default(),
            place: Cell::default(),
        });
        let (weak, on) = (Rc::downgrade(show), Rc::downgrade(&this));
        this.button.connect_clicked(move |_| {
            if let (Some(show), Some(this)) = (weak.upgrade(), on.upgrade())
                && let Some(id) = this.clip.get()
            {
                show.player.obey(What::Toggle(id), now());
            }
        });
        let (weak, on) = (Rc::downgrade(show), Rc::downgrade(&this));
        this.scale.connect_change_value(move |_, _, value| {
            if let (Some(show), Some(this)) = (weak.upgrade(), on.upgrade())
                && let Some(id) = this.clip.get()
            {
                show.player.seek(id, value);
            }
            glib::Propagation::Proceed
        });
        let motion = gtk::EventControllerMotion::new();
        let on = Rc::downgrade(&this);
        let moved = move |x: f64, y: f64| {
            let Some(this) = on.upgrade() else { return };
            let far = this
                .pointer
                .get()
                .is_none_or(|(a, b, _)| (x - a).hypot(y - b) > 2.0);
            if far {
                this.pointer.set(Some((x, y, now())));
            }
        };
        motion.connect_enter({
            let moved = moved.clone();
            move |_, x, y| moved(x, y)
        });
        motion.connect_motion(move |_, x, y| moved(x, y));
        let on = Rc::downgrade(&this);
        motion.connect_leave(move |_| {
            if let Some(this) = on.upgrade() {
                this.pointer.set(None);
            }
        });
        if let Some(overlay) = stage.parent().and_downcast::<gtk::Overlay>() {
            overlay.add_overlay(&this.bar);
            overlay.add_controller(motion);
        }
        this
    }

    /// Los enseña, los mueve o los quita, en cada fotograma.
    pub fn update(&self, show: &Show, time: f64) {
        let clip = self.wanted(show, time);
        self.clip.set(clip);
        let status = clip.and_then(|id| Some((id, show.player.status(id)?)));
        let Some((id, status)) = status else {
            self.bar.set_visible(false);
            return;
        };
        let place = self.beside(show.area(&self.stage, id));
        if self.place.replace(place) != place {
            self.bar.set_margin_start(place.0);
            self.bar.set_margin_top(place.1);
            self.bar.set_size_request(place.2, HEIGHT as i32);
        }
        if self.playing.replace(status.playing) != status.playing || !self.bar.is_visible() {
            let (icon, label) = if status.playing {
                ("media-playback-pause-symbolic", t!("Pause"))
            } else {
                ("media-playback-start-symbolic", t!("Play"))
            };
            self.button.set_icon_name(icon);
            self.button.set_tooltip_text(Some(label));
            self.button
                .update_property(&[gtk::accessible::Property::Label(label)]);
        }
        self.scale.set_sensitive(status.length > 0.0);
        self.scale.set_range(0.0, status.length.max(0.1));
        self.scale.set_value(status.at);
        let text = format!(
            "{} / {}",
            duration(status.at as i64),
            duration(status.length.round() as i64)
        );
        if self.time.text() != text {
            self.time.set_text(&text);
        }
        self.bar.set_visible(true);
    }

    /// El vídeo o sonido que hay bajo el puntero, o el de los controles si está en ellos.
    fn wanted(&self, show: &Show, time: f64) -> Option<ShapeId> {
        let (x, y, moved) = self.pointer.get()?;
        if !show.doc.show.show_media_controls || !show.still() {
            return None;
        }
        let (left, top, width) = self.place.get();
        let (left, top) = (f64::from(left), f64::from(top));
        let inside = self.bar.is_visible()
            && (left..left + f64::from(width)).contains(&x)
            && (top - GAP..top + HEIGHT + GAP).contains(&y);
        if inside {
            return self.clip.get();
        }
        (time - moved < AWAKE)
            .then(|| show.clip_at(show.place(&self.stage, x, y)))
            .flatten()
    }

    /// Abajo, dentro de lo que ocupa `area`, o justo debajo si es un icono.
    fn beside(&self, area: graphene::Rect) -> (i32, i32, i32) {
        let (x, y) = (f64::from(area.x()), f64::from(area.y()));
        let (w, h) = (f64::from(area.width()), f64::from(area.height()));
        let (all_w, all_h) = (
            f64::from(self.stage.width()),
            f64::from(self.stage.height()),
        );
        let width = (w - 2.0 * GAP).clamp(WIDTH.0, WIDTH.1).min(all_w);
        let left = (x + (w - width) / 2.0).clamp(0.0, (all_w - width).max(0.0));
        let room = h >= 2.0 * HEIGHT && w >= WIDTH.0;
        let top = if room {
            y + h - HEIGHT - GAP
        } else {
            y + h + 2.0
        };
        let top = top.clamp(0.0, (all_h - HEIGHT).max(0.0));
        (left as i32, top as i32, width as i32)
    }
}
