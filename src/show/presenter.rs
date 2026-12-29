//! La vista del orador: en la otra pantalla, la diapositiva que ve el público, lo que viene
//! después, las notas y el tiempo. No lleva la presentación: enseña lo que dice `Show`.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use adw::subclass::prelude::ObjectSubclassIsExt;
use deckcraft_anim::ShowState;
use deckcraft_engine::model::{Presentation, TextBody, text::Bullet};
use gtk::{gdk, glib, pango, prelude::*};

use super::{Picture, Show, Stage, controls::Controls, frame};
use crate::{
    drawing::{self, Lane},
    preferences, t, ui,
};

/// Lo que mide la letra de las notas, en puntos.
const NOTES: (i32, i32, i32) = (12, 20, 48);
const NOTES_KEY: &str = "presenter-notes-size";

pub struct Presenter {
    pub window: gtk::Window,
    stage: Stage,
    controls: Rc<Controls>,
    ending: gtk::Label,
    next: Stage,
    next_ending: gtk::Label,
    position: gtk::Label,
    black: gtk::ToggleButton,
    elapsed: gtk::Label,
    clock: gtk::Label,
    notes: gtk::Label,
    scroll: gtk::ScrolledWindow,
    size: Cell<i32>,
    second: Cell<i64>,
    state: RefCell<Option<ShowState>>,
    /// Qué se verá al avanzar: diapositiva y paso. Nada si es el final.
    coming: Cell<Option<(usize, usize)>>,
    drawn: Cell<Option<(usize, usize, u32)>>,
}

impl Presenter {
    pub fn new(show: &Rc<Show>) -> Rc<Self> {
        let ratio = show.stage.imp().ratio.get();
        let button = |label: &str, run: fn(&Rc<Show>)| {
            let button = gtk::Button::with_label(label);
            on_click(&button, show, run);
            button
        };
        let icon = |icon: &str, label: &str, run: fn(&Rc<Show>)| {
            let button = ui::icon_button(icon, label);
            on_click(&button, show, run);
            button
        };

        let elapsed = gtk::Label::new(None);
        elapsed.add_css_class("presenter-time");
        elapsed.add_css_class("numeric");
        elapsed.set_tooltip_text(Some(t!("Elapsed Time")));
        let clock = gtk::Label::new(None);
        clock.add_css_class("numeric");
        clock.set_tooltip_text(Some(t!("Current Time")));
        let time = line();
        time.append(&elapsed);
        time.append(&icon(
            "view-refresh-symbolic",
            t!("Restart Elapsed Time"),
            |show| show.began.set(super::now()),
        ));
        let leave = line();
        leave.append(&button(t!("Swap Displays"), Show::swap));
        leave.append(&button(t!("End Presentation"), |show| show.window.close()));
        let top = gtk::CenterBox::new();
        top.set_start_widget(Some(&time));
        top.set_center_widget(Some(&clock));
        top.set_end_widget(Some(&leave));

        let (stage, ending, current) = slide(ratio, t!("End of the presentation. Click to exit."));
        stage.set_focusable(true);
        let position = gtk::Label::new(None);
        position.add_css_class("numeric");
        let black = gtk::ToggleButton::with_label(t!("Black Screen"));
        black.set_focus_on_click(false);
        let weak = Rc::downgrade(show);
        black.connect_clicked(move |button| {
            if let Some(show) = weak.upgrade() {
                show.blank.set(button.is_active());
            }
        });
        let moves = line();
        moves.append(&icon("go-previous-symbolic", t!("Previous"), Show::back));
        moves.append(&position);
        moves.append(&icon("go-next-symbolic", t!("Next"), Show::forward));
        let controls = gtk::CenterBox::new();
        controls.set_center_widget(Some(&moves));
        controls.set_end_widget(Some(&black));
        let left = ui::column(12);
        left.append(&current);
        left.append(&controls);

        let (next, next_ending, coming) = slide(ratio, t!("End of the presentation"));
        let upper = ui::column(6);
        upper.append(&caption(t!("Next")));
        upper.append(&coming);

        let notes = gtk::Label::new(None);
        notes.set_wrap(true);
        notes.set_wrap_mode(pango::WrapMode::WordChar);
        notes.set_xalign(0.0);
        notes.set_valign(gtk::Align::Start);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&notes));
        let smaller = ui::icon_button("zoom-out-symbolic", t!("Smaller Notes"));
        let larger = ui::icon_button("zoom-in-symbolic", t!("Larger Notes"));
        let heading = line();
        let title = caption(t!("Speaker Notes"));
        title.set_hexpand(true);
        heading.append(&title);
        heading.append(&smaller);
        heading.append(&larger);
        let lower = ui::column(6);
        lower.append(&heading);
        lower.append(&scroll);

        // Las proporciones son fijas: así no bailan al cambiar de diapositiva.
        let grid = gtk::Grid::new();
        grid.set_column_homogeneous(true);
        grid.set_row_homogeneous(true);
        grid.set_column_spacing(24);
        grid.set_row_spacing(18);
        grid.set_vexpand(true);
        grid.attach(&left, 0, 0, 5, 5);
        grid.attach(&upper, 5, 0, 3, 2);
        grid.attach(&lower, 5, 2, 3, 3);
        let content = ui::column(18);
        content.add_css_class("presenter");
        content.append(&top);
        content.append(&grid);

        let window = gtk::Window::builder()
            .title(t!("Speaker View"))
            .child(&content)
            .build();
        window.add_css_class("presenter-window");
        // Sobre la misma ventana que la presentación, para que al pulsar en una no se tape la
        // otra; y en su propio grupo, porque la presentación bloquea las demás del suyo.
        window.set_transient_for(show.window.transient_for().as_ref());
        gtk::WindowGroup::new().add_window(&window);
        window.set_default_size(960, 600);

        let size = preferences::read(NOTES_KEY).parse().unwrap_or(NOTES.1);
        let this = Rc::new(Self {
            window,
            controls: Controls::new(show, &stage),
            stage,
            ending,
            next,
            next_ending,
            position,
            black,
            elapsed,
            clock,
            notes,
            scroll,
            size: Cell::new(0),
            second: Cell::new(-1),
            state: RefCell::default(),
            coming: Cell::default(),
            drawn: Cell::default(),
        });
        this.resize(size);
        for (button, step) in [(&smaller, -4), (&larger, 4)] {
            button.set_focus_on_click(false);
            let weak = Rc::downgrade(&this);
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step_size(step);
                }
            });
        }
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(&this);
        keys.connect_key_pressed(move |_, key, _, _| {
            let step = match key {
                gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => 4,
                gdk::Key::minus | gdk::Key::KP_Subtract => -4,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(this) = weak.upgrade() {
                this.step_size(step);
            }
            glib::Propagation::Stop
        });
        this.window.add_controller(keys);
        show.connect_input(&this.window, &this.stage);
        let weak = Rc::downgrade(show);
        this.window.connect_close_request(move |_| {
            if let Some(show) = weak.upgrade() {
                show.window.close();
            }
            glib::Propagation::Stop
        });
        gtk::prelude::GtkWindowExt::set_focus(&this.window, Some(&this.stage));
        this
    }

    fn resize(&self, size: i32) {
        self.size.set(size.clamp(NOTES.0, NOTES.2));
        let attributes = pango::AttrList::new();
        attributes.insert(pango::AttrSize::new(self.size.get() * pango::SCALE));
        self.notes.set_attributes(Some(&attributes));
    }

    fn step_size(&self, step: i32) {
        self.resize(self.size.get() + step);
        preferences::write(NOTES_KEY, &self.size.get().to_string());
    }

    /// Pone la vista al día en cada fotograma. Lo que no ha cambiado no se toca.
    pub fn update(self: &Rc<Self>, show: &Show, picture: Picture, time: f64) {
        self.stage.set_picture(picture);
        self.controls.update(show, time);
        self.black.set_active(show.blank.get());
        let second = (time - show.began.get()).max(0.0) as i64;
        if self.second.replace(second) != second {
            self.elapsed.set_text(&duration(second));
            let hour = glib::DateTime::now_local().and_then(|now| now.format("%H:%M"));
            self.clock.set_text(&hour.unwrap_or_default());
        }
        let state = show.state.borrow();
        if self.state.borrow().as_ref() != Some(&*state) {
            let before = self.state.replace(Some(state.clone()));
            if before.is_none_or(|b| b.slide != state.slide) {
                self.enter(&show.doc, state.slide);
            }
            self.ending.set_visible(state.ended);
            self.coming.set(coming(&show.doc, &state));
            self.next_ending.set_visible(self.coming.get().is_none());
        }
        self.draw_next(show);
    }

    fn enter(&self, doc: &Presentation, slide: usize) {
        let position = t!("{number} of {count}")
            .replace("{number}", &(slide + 1).to_string())
            .replace("{count}", &doc.slides.len().to_string());
        self.position.set_text(&position);
        let notes = doc.slides.get(slide).map(|s| &s.notes);
        match notes.filter(|n| !n.text().trim().is_empty()) {
            Some(notes) => {
                self.notes.set_markup(&markup(notes));
                self.notes.remove_css_class("dim-label");
            }
            None => {
                self.notes.set_text(t!("This slide has no notes."));
                self.notes.add_css_class("dim-label");
            }
        }
        self.scroll.vadjustment().set_value(0.0);
    }

    fn draw_next(self: &Rc<Self>, show: &Show) {
        let Some((slide, step)) = self.coming.get() else {
            if self.drawn.take().is_some() {
                self.next.set_picture(Picture::Black);
            }
            return;
        };
        if self.next.width() < 2 {
            return;
        }
        let key = (slide, step, self.next.pixels());
        if self.drawn.replace(Some(key)) == Some(key) {
            return;
        }
        let (doc, weak) = (show.doc.clone(), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let job = move || {
                let timeline = ShowState::timeline(&doc, slide);
                frame(&doc, slide, &timeline, step, 0.0, key.2, None)
            };
            let image = drawing::run(Lane::Thumbnails, job).await;
            if let (Some(this), Some(texture)) = (weak.upgrade(), image.and_then(drawing::texture))
                // Entretanto se ha podido avanzar otra vez.
                && this.drawn.get() == Some(key)
            {
                this.next.set_picture(Picture::whole(texture));
            }
        });
    }
}

fn line() -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.set_valign(gtk::Align::Center);
    line
}

fn caption(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("heading");
    label.set_xalign(0.0);
    label
}

/// Un botón que no se queda con el teclado: después de pulsarlo, espacio sigue avanzando.
fn on_click(button: &gtk::Button, show: &Rc<Show>, run: fn(&Rc<Show>)) {
    button.set_focus_on_click(false);
    let weak = Rc::downgrade(show);
    button.connect_clicked(move |_| {
        if let Some(show) = weak.upgrade() {
            run(&show);
        }
    });
}

/// Una diapositiva con sus proporciones, y el aviso que se ve sobre ella al final.
fn slide(ratio: f64, ending: &str) -> (Stage, gtk::Label, gtk::AspectFrame) {
    let stage = Stage::new(ratio);
    let label = gtk::Label::new(Some(ending));
    label.add_css_class("show-end");
    label.set_wrap(true);
    label.set_justify(gtk::Justification::Center);
    label.set_can_target(false);
    label.set_visible(false);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stage));
    overlay.add_overlay(&label);
    let shape = gtk::AspectFrame::new(0.0, 0.0, ratio as f32, false);
    shape.set_child(Some(&overlay));
    shape.set_hexpand(true);
    shape.set_vexpand(true);
    (stage, label, shape)
}

pub fn duration(seconds: i64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Lo que se verá al avanzar una vez más, con la animación que toque ya terminada.
fn coming(doc: &Presentation, state: &ShowState) -> Option<(usize, usize)> {
    let mut state = state.clone();
    if state.ended {
        return None;
    }
    state.step_done(doc);
    state.next(doc);
    state.step_done(doc);
    (!state.ended).then_some((state.slide, state.step))
}

/// Las notas con su negrita, cursiva, subrayado y listas; la letra y el color son de la vista.
fn markup(notes: &TextBody) -> String {
    let mut number = None;
    let mut lines = vec![];
    for paragraph in &notes.paragraphs {
        let mut line = "    ".repeat(paragraph.level.into());
        number = match &paragraph.props.bullet {
            Some(Bullet::AutoNum { start_at, .. }) => Some(number.map_or(*start_at, |n| n + 1)),
            _ => None,
        };
        match (&paragraph.props.bullet, number) {
            (_, Some(number)) => line += &format!("{number}. "),
            (Some(Bullet::Char { .. } | Bullet::Picture { .. }), _) => line += "• ",
            _ => {}
        }
        for run in &paragraph.runs {
            let text = run.content().replace('\u{b}', "\n");
            let mut text = glib::markup_escape_text(&text).to_string();
            let underlined = run.props.underline.as_deref().is_some_and(|u| u != "none");
            for (on, tag) in [
                (run.props.bold == Some(true), "b"),
                (run.props.italic == Some(true), "i"),
                (underlined, "u"),
            ] {
                if on {
                    text = format!("<{tag}>{text}</{tag}>");
                }
            }
            line += &text;
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// Qué pantalla es para el orador y cuál para el público. De cada una se dice si es la del propio
/// ordenador y si tiene la ventana de Petal. Nada si no hay dos.
pub fn screens(monitors: &[(bool, bool)], swapped: bool) -> Option<(usize, usize)> {
    let own = monitors
        .iter()
        .position(|(built_in, _)| *built_in)
        .or_else(|| monitors.iter().position(|(_, home)| *home))
        .unwrap_or(0);
    let audience = (0..monitors.len()).find(|i| *i != own)?;
    Some(if swapped {
        (audience, own)
    } else {
        (own, audience)
    })
}

#[cfg(test)]
mod tests {
    use deckcraft_engine::model::text::{Paragraph, Run, RunProps};

    use super::*;

    #[test]
    fn the_speaker_keeps_the_laptop() {
        assert_eq!(screens(&[(false, true)], false), None);
        assert_eq!(screens(&[], false), None);
        assert_eq!(
            screens(&[(false, true), (true, false)], false),
            Some((1, 0))
        );
        assert_eq!(
            screens(&[(false, false), (false, true)], false),
            Some((1, 0))
        );
        assert_eq!(screens(&[(true, true), (false, false)], true), Some((1, 0)));
    }

    #[test]
    fn times_read_like_a_clock() {
        assert_eq!(duration(65), "1:05");
        assert_eq!(duration(3725), "1:02:05");
    }

    #[test]
    fn notes_keep_their_emphasis() {
        let bold = RunProps {
            bold: Some(true),
            ..Default::default()
        };
        let mut body = TextBody::from_text("a < b\n");
        body.paragraphs.push(Paragraph {
            runs: vec![Run::with("sí", bold), Run::new(" & no")],
            ..Default::default()
        });
        assert_eq!(markup(&body), "a &lt; b\n\n<b>sí</b> &amp; no");
    }
}
