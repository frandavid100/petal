//! Una jornada de trabajo con la app de verdad: ventanas, teclado y ratón. La prepara, la repite y
//! la corta a la fuerza `tools/workday.py`; aquí se trabaja y se comprueba.
//!
//! Abre presentaciones, escribe con el teclado, arrastra, cambia, deshace, guarda, presenta y
//! cierra, al azar. Tras cada paso mira que lo que enseña la ventana sea lo que tiene el motor, y
//! tras cada guardado, que el archivo diga lo mismo. Al arrancar tras un cierre forzado, abre lo que
//! se ofrece recuperar y lo compara con lo que había.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering::Relaxed},
    },
    time::Duration,
};

use adw::prelude::*;
use deckcraft_engine::{cmd::file, model::Presentation};
use gtk::{gio, glib};
use posy_ui::{Stamp, View, start::Choice};
use serde_json::{Value, json};

use crate::{
    drawing, engine, files, recovery,
    sessions::{self, Dice, doc},
    start,
    tab::Tab,
    window::Window,
};

/// Lo que se tarda, como mucho, en copiar por si acaso lo que no está guardado, con margen.
const RECOVERY: i64 = 45_000;

/// Cuándo ha respondido la interfaz por última vez, y a qué estaba.
static BEAT: AtomicI64 = AtomicI64::new(0);
static STEP: Mutex<String> = Mutex::new(String::new());

fn ms() -> i64 {
    glib::monotonic_time() / 1000
}

fn digest(doc: &Presentation) -> String {
    let mut hasher = DefaultHasher::new();
    texts(doc).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Lo escrito. Las animaciones no cuentan: al reabrir se agrupan de otra forma.
fn texts(doc: &Presentation) -> Vec<String> {
    let words = sessions::words(doc);
    words
        .iter()
        .map(|w| w.rsplit_once('|').map_or("", |w| w.0).to_owned())
        .collect()
}

/// Un documento abierto y lo que se sabe de él.
#[derive(Default)]
struct Known {
    /// Lo que se leyó o se guardó por última vez.
    saved: Option<Arc<Presentation>>,
    /// Lo que se apuntó por última vez, para compararlo tras un cierre forzado.
    noted: String,
}

struct Day {
    app: adw::Application,
    files: Vec<PathBuf>,
    folder: PathBuf,
    log: RefCell<std::fs::File>,
    dice: RefCell<Dice>,
    known: RefCell<HashMap<u64, Known>>,
    opened: Cell<usize>,
    /// Cuántas veces ha avisado la lista de recientes.
    recents: Cell<usize>,
    last: RefCell<Vec<String>>,
    /// El último diálogo visto, y desde cuándo.
    asking: RefCell<(glib::WeakRef<adw::Dialog>, i64)>,
}

impl Day {
    fn below(&self, n: usize) -> usize {
        self.dice.borrow_mut().below(n)
    }

    fn line(&self, mut value: Value) {
        value["t"] = (glib::real_time() / 1000).into();
        let mut log = self.log.borrow_mut();
        let _ = writeln!(log, "{value}");
        let _ = log.flush();
    }

    /// Algo que no debía pasar, con los últimos pasos.
    fn wrong(&self, what: &str, more: String) {
        let file = self.tab().map(|t| t.name());
        let last = self.last.borrow();
        let steps = &last[last.len().saturating_sub(12)..];
        self.line(json!({"mal": what, "file": file, "more": more, "steps": steps}));
    }

    fn window(&self) -> Rc<Window> {
        Window::active(&self.app)
    }

    fn tab(&self) -> Option<Rc<Tab>> {
        self.window().current()
    }

    async fn until(&self, seconds: i64, mut done: impl FnMut() -> bool) -> bool {
        let start = ms();
        while !done() {
            if ms() - start > seconds * 1000 {
                return false;
            }
            glib::timeout_future(Duration::from_millis(6)).await;
        }
        true
    }

    async fn rest(&self, time: u64) {
        glib::timeout_future(Duration::from_millis(time)).await;
    }

    /// Espera a que se vea lo último y comprueba que la ventana y el motor digan lo mismo.
    async fn settle(&self) {
        let Some(tab) = self.tab() else { return };
        let shown = || tab.canvas.settled() || tab.canvas.width() < 1;
        if !self.until(40, shown).await {
            self.wrong("no se dibuja", String::new());
        }
        // Lo demás se pone al día en la vuelta siguiente.
        let (mut slides, mut notes) = (String::new(), String::new());
        let same = self
            .until(5, || {
                let state = engine::read(tab.uid.get(), |d| {
                    let at = d.selection.slide;
                    let notes = d.doc.slides.get(at).map(|s| s.notes_text());
                    (d.doc.slides.len(), at, notes.unwrap_or_default())
                });
                let Some((count, at, text)) = state else {
                    return true;
                };
                let side = tab.sidebar.state();
                let buffer = tab.notes.buffer();
                let shown = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
                slides = format!("{side:?} y son {count}, {at}");
                notes = format!("{shown:?} y son {text:?}");
                let row = (count > 0).then_some(at as i32);
                (side == (count, row)) && shown == text
            })
            .await;
        if !same {
            self.wrong("la ventana no está al día", format!("{slides}; {notes}"));
        }
        self.note(&tab);
    }

    /// Apunta cómo está la presentación, para compararla si se corta aquí.
    fn note(&self, tab: &Rc<Tab>) {
        let uid = tab.uid.get();
        let Some(now) = engine::read(uid, |d| d.is_dirty().then(|| d.doc.clone())) else {
            return;
        };
        let now = now.map_or(String::new(), |doc| digest(&doc));
        let mut known = self.known.borrow_mut();
        let known = known.entry(uid).or_default();
        if known.noted != now {
            self.line(json!({"uid": uid.to_string(), "is": now}));
            known.noted = now;
        }
    }

    // --- Teclado y ratón --------------------------------------------------------------------

    async fn input(&self, args: &[&str]) {
        let mut all = vec![std::ffi::OsStr::new("xdotool")];
        all.extend(args.iter().map(std::ffi::OsStr::new));
        match gio::Subprocess::newv(&all, gio::SubprocessFlags::NONE) {
            Ok(process) => {
                let _ = process.wait_future().await;
            }
            Err(error) => panic!("hace falta xdotool: {error}"),
        }
        self.rest(12).await;
    }

    fn focus(&self) -> Option<&'static str> {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window().window);
        focus.map(|w| w.type_().name())
    }

    async fn key(&self, keys: &str) {
        self.input(&["key", keys]).await;
    }

    /// Un punto del lienzo, en la pantalla. Las ventanas están maximizadas.
    fn point(&self, tab: &Rc<Tab>, (x, y): (f64, f64)) -> Option<(String, String)> {
        let root = self.window().window.clone();
        let at = gtk::graphene::Point::new(x as f32, y as f32);
        let at = tab.canvas.compute_point(&root, &at)?;
        let (x, y) = (f64::from(at.x()), f64::from(at.y()));
        let (w, h) = (f64::from(root.width()), f64::from(root.height()));
        let inside = x > 1.0 && y > 1.0 && x < w - 1.0 && y < h - 1.0;
        inside.then(|| (format!("{x:.0}"), format!("{y:.0}")))
    }

    /// Un objeto de la diapositiva y dónde está en la pantalla.
    fn target(&self, tab: &Rc<Tab>, text: bool) -> Option<(u32, (String, String))> {
        // En Inicio no hay lienzo: el ratón daría en sus botones.
        if tab.starting.get() {
            return None;
        }
        let mut all = sessions::objects(tab.uid.get());
        all.retain(|o| !text || o.1 || o.2.is_some());
        if all.is_empty() {
            return None;
        }
        let id = all[self.below(all.len())].0;
        let (x, y) = tab.canvas.center(id)?;
        // Con la vista ampliada puede quedar debajo de la barra o de las notas.
        let window = &self.window().window;
        let over = tab
            .canvas
            .compute_point(window, &gtk::graphene::Point::new(x as f32, y as f32))?;
        let under = window.pick(over.x().into(), over.y().into(), gtk::PickFlags::DEFAULT)?;
        if under != *tab.canvas.upcast_ref::<gtk::Widget>() && !under.is_ancestor(&tab.canvas) {
            return None;
        }
        Some((id, self.point(tab, (x, y))?))
    }

    /// El diálogo que haya delante se contesta pulsando un botón.
    fn press(&self, labels: &[&str]) -> Option<String> {
        let window = self.window().window.clone();
        let dialog = window.visible_dialog()?;
        // Nadie pulsa antes de verlo, y uno que aún está apareciendo no se cierra.
        let (seen, since) = self.asking.take();
        let (seen, since) = match seen.upgrade() {
            Some(old) if old == dialog => (seen, since),
            _ => (dialog.downgrade(), ms()),
        };
        self.asking.replace((seen, since));
        if ms() - since < 400 {
            return None;
        }
        let button = labels
            .iter()
            .find_map(|label| button(dialog.upcast_ref(), label))?;
        button.emit_clicked();
        button.label().map(Into::into)
    }

    fn has_dialog(&self) -> bool {
        self.window().window.visible_dialog().is_some()
    }

    // --- Abrir, guardar y cerrar -------------------------------------------------------------

    async fn open(&self, path: &Path) -> Option<Rc<Tab>> {
        let window = self.window();
        window.open(vec![path.into()]);
        let there = || self.tab().filter(|t| t.path().as_deref() == Some(path));
        self.until(90, || there().is_some() || self.has_dialog())
            .await;
        let Some(tab) = there() else {
            let asked = self.window().window.visible_dialog();
            let asked = asked.map(|dialog| labels(dialog.upcast_ref()).join(" | "));
            self.wrong("no se abre", format!("{} {asked:?}", path.display()));
            self.until(5, || {
                self.press(&["Close", "Cancel"]);
                !self.has_dialog()
            })
            .await;
            return None;
        };
        let known = Known {
            saved: Some(doc(tab.uid.get())),
            ..Default::default()
        };
        self.known.borrow_mut().insert(tab.uid.get(), known);
        Some(tab)
    }

    /// Abre la copia de una presentación cualquiera, para poder guardar encima.
    async fn open_any(&self) {
        let from = self.files[self.below(self.files.len())].clone();
        let n = self.opened.replace(self.opened.get() + 1);
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        let to = self
            .folder
            .join(format!("{}-{n}-{name}", std::process::id()));
        if std::fs::copy(&from, &to).is_ok() {
            self.line(json!({"open": to, "from": from}));
            self.open(&to).await;
        }
    }

    /// Ctrl+S, y lo que haga falta contestar. Después compara el archivo con lo que se ve.
    async fn save(&self) {
        let Some(tab) = self.tab() else { return };
        let uid = tab.uid.get();
        if !tab.is_dirty() {
            return;
        }
        let now = doc(uid);
        let old = self.known.borrow().get(&uid).and_then(|k| k.saved.clone());
        let path = tab.path();
        let before = match (&old, &path) {
            (Some(old), _) => Some(digest(old)),
            // Una recuperada: lo que tenga el archivo.
            (None, Some(path)) => files::read(path, None).ok().map(|l| digest(&l.doc)),
            _ => None,
        };
        self.line(json!({
            "saving": path,
            "before": before,
            "after": digest(&now),
        }));
        self.key("ctrl+s").await;
        let n = self.opened.replace(self.opened.get() + 1);
        let other = self
            .folder
            .join(format!("{}-{n}-guardada.pptx", std::process::id()));
        let mut asked = false;
        let start = ms();
        while tab.is_dirty() && ms() - start < 60_000 {
            if chooser().is_some() {
                if !asked {
                    asked = true;
                    self.line(json!({"saving": other, "before": null, "after": digest(&now)}));
                    self.rest(300).await;
                    self.key("ctrl+a").await;
                    self.input(&["type", "--delay", "4", &other.to_string_lossy()])
                        .await;
                    self.rest(100).await;
                    self.key("Return").await;
                }
            } else if self.has_dialog() {
                // Un archivo que perdería algo se guarda aparte; uno cambiado fuera, encima.
                if let Some(pressed) = self.press(&["Save a Copy…", "Save Elsewhere…", "Cancel"])
                {
                    self.line(json!({"asked": pressed}));
                }
            }
            self.rest(20).await;
        }
        self.until(10, || chooser().is_none() && !self.has_dialog())
            .await;
        if tab.is_dirty() {
            return self.wrong("no se guarda", format!("{path:?}"));
        }
        let written = engine::read(uid, |d| d.path.clone()).flatten();
        let Some(written) = written.map(PathBuf::from) else {
            return self.wrong("guardado sin archivo", String::new());
        };
        let back = {
            let written = written.clone();
            gio::spawn_blocking(move || files::read(&written, None).map(|l| Arc::new(l.doc))).await
        };
        let Ok(Ok(back)) = back else {
            return self.wrong("lo guardado no se abre", written.display().to_string());
        };
        self.line(json!({"saved": written}));
        self.compare("al guardar", &now, &back, old.as_ref()).await;
        let mut known = self.known.borrow_mut();
        known.entry(uid).or_default().saved = Some(now);
    }

    /// El texto de todas las diapositivas, y el dibujo de las que han cambiado desde `old`.
    async fn compare(
        &self,
        when: &str,
        a: &Arc<Presentation>,
        b: &Arc<Presentation>,
        old: Option<&Arc<Presentation>>,
    ) {
        let (one, two) = (texts(a), texts(b));
        if one != two {
            let at = one.iter().zip(&two).position(|(a, b)| a != b);
            let more = at.map(|i| format!("{i}:\n{}\n{}", one[i], two[i]));
            let more = more.unwrap_or(format!("{} diapositivas y {}", one.len(), two.len()));
            return self.wrong(&format!("texto distinto {when}"), more);
        }
        let old: Vec<_> = old
            .map(|d| d.slides.iter().map(Arc::as_ptr).collect())
            .unwrap_or_default();
        let changed = (0..a.slides.len()).filter(|i| !old.contains(&Arc::as_ptr(&a.slides[*i])));
        for i in changed.take(6) {
            let (a, b) = (a.clone(), b.clone());
            let kept = (a.clone(), b.clone());
            let points = gio::spawn_blocking(move || {
                let at = |width| {
                    sessions::different(
                        &drawing::thumbnail(&a, i, width),
                        &drawing::thumbnail(&b, i, width),
                    )
                };
                // En pequeño cambia mucho una imagen que cae en otra fracción de punto: decide la
                // grande, y solo se dibuja si hace falta.
                if at(240.0) > 12 { at(960.0) } else { 0 }
            });
            if let Ok(points) = points.await
                && points > 60
            {
                let name = format!("dibujo-{}", ms());
                self.wrong(
                    &format!("dibujo distinto {when}"),
                    format!("{i}: {points}, {name}"),
                );
                for (side, doc) in [("antes", &kept.0), ("despues", &kept.1)] {
                    let image = drawing::thumbnail(doc, i, 960.0);
                    let mut all = format!("P6 {} {} 255\n", image.width, image.height).into_bytes();
                    all.extend(image.pixels.chunks(4).flat_map(|p| &p[..3]));
                    let _ = std::fs::write(self.folder.join(format!("{name}-{side}.ppm")), all);
                }
                if let Ok(file) = file::save_bytes(&kept.0, "pptx") {
                    let _ = std::fs::write(self.folder.join(format!("{name}.pptx")), file);
                }
            }
        }
    }

    /// Ctrl+W. Lo que no se haya guardado, a veces se guarda y a veces se descarta.
    async fn close(&self) {
        let (window, Some(tab)) = (self.window(), self.tab()) else {
            return;
        };
        if window.tabs.n_pages() == 1 {
            self.key("ctrl+n").await;
            window.tabs.select_previous_page();
            self.rest(20).await;
        }
        if self.below(3) > 0 {
            self.save().await;
        }
        let uid = tab.uid.get();
        let weak = Rc::downgrade(&tab);
        let path = tab.path().filter(|p| p.starts_with(&self.folder));
        drop(tab);
        self.key("ctrl+w").await;
        let gone = self
            .until(20, || {
                self.press(&["Discard"]);
                engine::read(uid, |_| ()).is_none()
            })
            .await;
        if !gone {
            self.wrong("no se cierra", String::new());
        }
        self.until(5, || !self.has_dialog()).await;
        if let Some(path) = path {
            self.line(json!({"closed": path}));
            let _ = std::fs::remove_file(path);
        }
        self.known.borrow_mut().remove(&uid);
        self.line(json!({"uid": uid.to_string(), "is": ""}));
        if !self.until(8, || weak.strong_count() == 0).await {
            self.wrong("la pestaña cerrada sigue en memoria", String::new());
        }
    }

    // --- El trabajo --------------------------------------------------------------------------

    async fn write(&self, tab: &Rc<Tab>) -> bool {
        let Some((_, (x, y))) = self.target(tab, true) else {
            return false;
        };
        self.input(&["mousemove", &x, &y, "click", "--repeat", "2", "1"])
            .await;
        let uid = tab.uid.get();
        let writing = || engine::read(uid, |d| d.selection.text.is_some()) == Some(true);
        if !self.until(1, writing).await {
            self.key("Escape").await;
            return false;
        }
        if self.below(3) > 0 {
            self.key(if self.below(2) == 0 {
                "ctrl+End"
            } else {
                "End"
            })
            .await;
        }
        let text = format!("petal{} tulipan rosa", self.below(1_000_000));
        self.input(&["type", "--delay", "4", &text]).await;
        let found = || {
            sessions::words(&doc(uid))
                .iter()
                .any(|w| w.to_lowercase().contains(&text))
        };
        if !self.until(5, found).await {
            let picture = self.folder.join(format!("escribir-{}.png", ms()));
            let _ = gio::Subprocess::newv(
                &[
                    "import".as_ref(),
                    "-window".as_ref(),
                    "root".as_ref(),
                    picture.as_os_str(),
                ],
                gio::SubprocessFlags::NONE,
            )
            .map(|p| p.wait(gio::Cancellable::NONE));
            let at = engine::read(uid, |d| format!("{:?}", d.selection.text));
            let focus = self.focus();
            self.wrong("lo escrito no llega", format!("{text} {at:?} {focus:?}"));
        }
        for _ in 0..self.below(4) {
            let keys = ["BackSpace", "Return", "Left", "shift+Left", "ctrl+b", "Tab"];
            self.key(keys[self.below(keys.len())]).await;
        }
        self.key("Escape").await;
        true
    }

    async fn drag(&self, tab: &Rc<Tab>) -> bool {
        let Some((id, (x, y))) = self.target(tab, false) else {
            return false;
        };
        if self.below(2) == 0 {
            tab.command("edit.select", json!({"ids": [id]}));
        }
        let (dx, dy) = (self.below(160) as i32 - 80, self.below(120) as i32 - 60);
        self.input(&["mousemove", &x, &y, "mousedown", "1"]).await;
        for part in 1..=4 {
            let step = |at: &str, d: i32| {
                (at.parse::<i32>().unwrap_or(0) + d * part / 4)
                    .max(2)
                    .to_string()
            };
            self.input(&["mousemove", &step(&x, dx), &step(&y, dy)])
                .await;
        }
        self.input(&["mouseup", "1"]).await;
        if engine::session(|s| s.tool.dragging()) {
            self.wrong("se queda arrastrando", String::new());
        }
        true
    }

    /// Deshace y rehace con el teclado: tiene que quedar igual.
    async fn undo(&self, tab: &Rc<Tab>) -> bool {
        let uid = tab.uid.get();
        let depth = || {
            let sides = |d: &deckcraft_engine::DocState| {
                let history = &d.history;
                (history.undo.len(), history.redo.len())
            };
            engine::read(uid, sides).unwrap_or_default()
        };
        tab.canvas.grab_focus();
        let (undo, redo) = depth();
        let count = (1 + self.below(25)).min(undo);
        if count == 0 {
            return false;
        }
        let before = doc(uid);
        for _ in 0..count {
            self.key("ctrl+z").await;
        }
        if !self
            .until(10, || depth() == (undo - count, redo + count))
            .await
        {
            let now = depth();
            self.wrong(
                "deshacer",
                format!(
                    "{undo}, {redo} y {count}: queda {now:?}, {:?}",
                    self.focus()
                ),
            );
            return true;
        }
        self.settle().await;
        // A veces se sigue desde ahí, y lo deshecho se pierde a propósito.
        if self.below(4) == 0 {
            return true;
        }
        for _ in 0..count {
            self.key("ctrl+shift+z").await;
        }
        let back = self.until(10, || depth() == (undo, redo)).await;
        if !back || *doc(uid) != *before {
            self.wrong(
                "rehacer",
                format!("{count} pasos, {:?}, {:?}", depth(), self.focus()),
            );
        }
        true
    }

    async fn present(&self, tab: &Rc<Tab>) -> bool {
        let before = doc(tab.uid.get());
        tab.canvas.grab_focus();
        self.key(if self.below(2) == 0 { "71" } else { "shift+71" })
            .await;
        if !self.until(10, || stage().is_some()).await {
            // Con todas las diapositivas ocultas no hay nada que presentar.
            if before.slides.iter().any(|s| !s.hidden) {
                self.wrong("no se presenta", String::new());
            }
            return false;
        }
        for _ in 0..4 + self.below(30) {
            let keys = [
                "Right", "space", "Next", "Right", "Left", "b", "Home", "Right", "End",
            ];
            self.key(keys[self.below(keys.len())]).await;
            self.rest(self.below(250) as u64).await;
            if stage().is_none() {
                break;
            }
        }
        if stage().is_some() {
            self.key("Escape").await;
        }
        if !self.until(10, || stage().is_none()).await {
            self.wrong("no se sale de presentar", String::new());
            if let Some(stage) = stage() {
                stage.close();
            }
        }
        if !Arc::ptr_eq(&before, &doc(tab.uid.get())) {
            self.wrong("presentar cambia la presentación", String::new());
        }
        true
    }

    async fn step(&self) {
        let (window, Some(tab)) = (self.window(), self.tab()) else {
            return;
        };
        // Si queda detrás de otra, lo que se escribe le llega a la otra.
        if !window.window.is_active() {
            window.window.present();
            if !self.until(5, || window.window.is_active()).await {
                self.wrong("la ventana no llega delante", String::new());
            }
        }
        let uid = tab.uid.get();
        let said = match self.below(100) {
            0..=29 => {
                let mut all = vec![];
                for _ in 0..1 + self.below(5) {
                    let edit = sessions::edit(uid, &mut self.dice.borrow_mut());
                    tab.changed();
                    all.extend(edit);
                    self.rest(15).await;
                }
                all.join("; ")
            }
            30..=45 => format!("escribir {}", self.write(&tab).await),
            46..=54 => format!("arrastrar {}", self.drag(&tab).await),
            55..=62 => format!("deshacer {}", self.undo(&tab).await),
            63..=68 => {
                self.save().await;
                "guardar".into()
            }
            69..=70 => {
                self.key("ctrl+f").await;
                self.input(&["type", "--delay", "4", "pe"]).await;
                self.rest(300).await;
                self.key("Return").await;
                self.key("Escape").await;
                tab.panel.set_searching(false);
                tab.canvas.grab_focus();
                "buscar".into()
            }
            71..=73 => {
                let views = [View::Outline, View::Review, View::Pages];
                let view = self.below(3);
                tab.panel.show(views[view]);
                self.rest(200).await;
                format!("panel {view}")
            }
            74..=75 => {
                window.set_notes(true);
                tab.notes.grab_focus();
                self.rest(50).await;
                let text = format!("nota{}", self.below(1_000_000));
                self.input(&["type", "--delay", "4", &text]).await;
                let found = || {
                    let notes = doc(uid);
                    notes.slides.iter().any(|s| s.notes_text().contains(&text))
                };
                if !doc(uid).slides.is_empty() && !self.until(5, found).await {
                    self.wrong("la nota no llega", text.clone());
                }
                window.set_notes(self.below(2) == 0);
                tab.canvas.grab_focus();
                "notas".into()
            }
            76..=77 => {
                let keys = ["ctrl+plus", "ctrl+minus", "ctrl+0", "ctrl+0"];
                let key = keys[self.below(4)];
                self.key(key).await;
                key.into()
            }
            78..=80 => format!("presentar {}", self.present(&tab).await),
            81 => {
                let to = self
                    .folder
                    .join(format!("{}-copia.pdf", std::process::id()));
                let saved = files::export_pdf(doc(uid), to.clone()).await;
                let good = std::fs::read(&to).is_ok_and(|b| b.starts_with(b"%PDF-"));
                if (saved.is_err() || !good) && doc(uid).slides.iter().any(|s| !s.hidden) {
                    self.wrong("PDF", format!("{saved:?}"));
                }
                let _ = std::fs::remove_file(to);
                "PDF".into()
            }
            82..=84 => {
                let count = doc(uid).slides.len();
                let at = self.below(count);
                tab.show(&json!({"slide": at}));
                format!("ir a {at} de {count}")
            }
            85..=87 => {
                // De una presentación a otra, o a la misma.
                tab.canvas.grab_focus();
                self.key("ctrl+a").await;
                self.key("ctrl+c").await;
                self.key("ctrl+Next").await;
                self.rest(50).await;
                self.key("ctrl+v").await;
                "copiar a otra".into()
            }
            88..=89 => {
                self.key("ctrl+Next").await;
                "otra pestaña".into()
            }
            90..=93 => {
                self.open_any().await;
                "abrir".into()
            }
            94..=96 => {
                drop(tab);
                self.close().await;
                "cerrar".into()
            }
            97 => {
                // Otro programa cambia el archivo, o solo su fecha, y Petal lo vuelve a leer.
                let path = engine::read(uid, |d| d.path.clone()).flatten();
                if let Some(path) = path.filter(|_| !tab.is_dirty()).map(PathBuf::from) {
                    let bytes = std::fs::read(&path).unwrap_or_default();
                    let _ = std::fs::write(&path, bytes);
                    self.rest(300).await;
                    window.reload(tab.clone());
                    if !self.until(30, || tab.uid.get() != uid).await {
                        self.wrong("no se vuelve a leer", String::new());
                    }
                    self.known.borrow_mut().remove(&uid);
                    let known = Known {
                        saved: Some(doc(tab.uid.get())),
                        ..Default::default()
                    };
                    self.known.borrow_mut().insert(tab.uid.get(), known);
                    tab.watch.follow(Some((&path, Stamp::of(&path))));
                }
                "volver a leer".into()
            }
            98 => {
                self.key("75").await;
                self.rest(250).await;
                self.key("75").await;
                "panel lateral".into()
            }
            _ => {
                if self.below(2) == 0 {
                    self.key("ctrl+shift+n").await;
                    self.rest(300).await;
                    self.window().window.maximize();
                    self.rest(300).await;
                    "otra ventana".into()
                } else {
                    self.key("95").await;
                    self.rest(300).await;
                    self.key("95").await;
                    self.rest(300).await;
                    "pantalla completa".into()
                }
            }
        };
        self.last.borrow_mut().push(said);
        let asked = self.window().window.visible_dialog();
        let asked = asked.map(|dialog| labels(dialog.upcast_ref()).join(" | "));
        if let Some(asked) = asked {
            self.wrong("diálogo que no se esperaba", asked);
            self.until(5, || {
                self.press(&["Cancel", "Close"]);
                !self.has_dialog()
            })
            .await;
        }
        self.settle().await;
    }

    /// Fin de la jornada: se cierra todo y se mira cuánta memoria queda en uso.
    /// Con prisa: abre y cierra sin esperar a nada, para encontrar cierres inesperados.
    async fn hurry(&self) {
        if self.below(3) > 0 || Window::every_tab().len() < 2 {
            self.open_any().await;
        }
        let pause = self.below(4) * self.below(60);
        self.rest(pause as u64).await;
        if self.below(5) == 0
            && let Some(tab) = self.tab()
        {
            sessions::edit(tab.uid.get(), &mut self.dice.borrow_mut());
            tab.changed();
        }
        if self.below(4) == 0 {
            self.key("ctrl+Page_Up").await;
        }
        if self.below(5) > 0 || Window::every_tab().len() > 5 {
            self.close().await;
        }
    }

    async fn finish(&self) {
        while Window::every_tab()
            .iter()
            .any(|t| !t.is_untouched() || t.window().is_some_and(|w| w.tabs.n_pages() > 1))
        {
            let all = Window::every_tab();
            let used = all.iter().find(|t| !t.is_untouched());
            let Some(tab) = used.or(all.first()).cloned() else {
                break;
            };
            if let (Some(window), Some(page)) = (tab.window(), tab.page.get()) {
                window.tabs.set_selected_page(page);
                window.window.present();
                let front = || self.window().window == window.window;
                self.until(5, front).await;
            }
            drop((all, tab));
            self.rest(50).await;
            let before = Window::every_tab().len();
            self.close().await;
            if Window::every_tab().len() > before {
                break;
            }
        }
        // Se queda una sola ventana.
        let windows = gtk::Window::list_toplevels();
        let mut windows = windows
            .into_iter()
            .filter_map(|w| w.downcast::<adw::ApplicationWindow>().ok());
        windows.next();
        windows.for_each(|w| w.close());
        self.rest(3500).await;
        let (used, memory) = in_use();
        let open = engine::session(|s| s.documents().len());
        self.line(json!({
            "memory": memory, "used": used, "open": open, "files": self.opened.get(), "recents": self.recents.get(),
        }));
    }

    /// Lo que se ofrece recuperar tras un cierre forzado, y lo que se estaba guardando.
    async fn recover(&self, log: &str) {
        let lines: Vec<Value> = log
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        // Solo cuenta lo último: lo anterior ya se miró al arrancar entonces.
        let start = lines.iter().rposition(|l| l["start"] == true).unwrap_or(0);
        let lines = &lines[start..];
        let Some(end) = lines.last().and_then(|l| l["t"].as_i64()) else {
            return;
        };
        if lines.iter().any(|l| l["end"] == true) {
            return;
        }
        let mut written: HashMap<&str, (Value, Value)> = HashMap::new();
        for line in lines {
            if let Some(path) = line["saving"].as_str() {
                written.insert(path, (line["before"].clone(), line["after"].clone()));
            }
        }
        let gone: Vec<_> = lines.iter().filter_map(|l| l["closed"].as_str()).collect();
        // Lo que ya estaba en su archivo cuando se cortó, aunque no diera tiempo a apuntarlo.
        let mut safe = vec![];
        for (path, (before, after)) in written {
            let file = PathBuf::from(path);
            // Cerrada después, o sin llegar a escribirse.
            if !file.exists() && (before.is_null() || gone.contains(&path)) {
                continue;
            }
            match files::read(&file, None) {
                Ok(loaded) => {
                    let now = json!(digest(&loaded.doc));
                    if now == after {
                        safe.push(now.clone());
                    }
                    // Un .ppt no se toca: se guarda una copia.
                    if now != before && now != after {
                        self.wrong(
                            "archivo distinto tras cortar",
                            format!("{path} {before} {after} {now}"),
                        );
                    }
                }
                Err(error) => self.wrong("archivo roto tras cortar", format!("{path}: {error:?}")),
            }
        }
        let mut states: HashMap<String, Vec<(i64, String)>> = HashMap::new();
        for line in lines {
            if let (Some(uid), Some(is)) = (line["uid"].as_str(), line["is"].as_str()) {
                let t = line["t"].as_i64().unwrap_or(0);
                states
                    .entry(uid.into())
                    .or_default()
                    .push((t, is.to_owned()));
            }
        }
        let copies = recovery::list(&[]);
        self.line(json!({"recovering": copies.len()}));
        for copy in &copies {
            let uid = copy.uid.to_string();
            let tab = self.window().current();
            let Some(tab) = tab else { break };
            start::choose(self.window(), tab, Choice::Recover(uid.clone()));
            let there = || engine::read(copy.uid, |_| ()).is_some();
            if !self.until(60, there).await {
                self.press(&["Close", "Cancel"]);
                self.wrong("no se recupera", format!("{uid} {:?}", copy.path));
                continue;
            }
            self.settle().await;
            let is = digest(&doc(copy.uid));
            let seen = states.remove(&uid).unwrap_or_default();
            // Hasta cuándo estuvo así.
            let until = seen.iter().rposition(|s| s.1 == is).map(|at| {
                let next = seen.get(at + 1).map_or(end, |s| s.0);
                end - next
            });
            match until {
                Some(late) if late <= RECOVERY => {
                    self.line(json!({"recovered": uid, "late": late}))
                }
                // Entre dos pasos no se apunta nada: puede ser un estado intermedio.
                None => self.line(json!({"recovered": uid, "between": true})),
                late => self.wrong("se recupera algo viejo", format!("{uid}: {late:?} ms")),
            }
        }
        for (uid, seen) in states {
            let Some((_, last)) = seen.last() else {
                continue;
            };
            // Desde cuándo había algo sin guardar, sin interrupción.
            let since = seen
                .iter()
                .rposition(|s| s.1.is_empty())
                .map_or(0, |i| i + 1);
            let since = seen.get(since).map_or(end, |s| s.0);
            if !last.is_empty() && !safe.contains(&json!(last)) && end - since > RECOVERY {
                self.wrong(
                    "no hay copia que recuperar",
                    format!("{uid}: {} ms", end - since),
                );
            }
        }
    }
}

/// Lo que el programa tiene pedido, y lo que ocupa después de devolver lo que le sobra, en MiB.
fn in_use() -> (usize, usize) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    let used = {
        /// La `struct mallinfo2` de glibc.
        #[repr(C)]
        struct Info([usize; 10]);
        unsafe extern "C" {
            fn mallinfo2() -> Info;
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: son de glibc, no piden nada más y valen desde cualquier hilo.
        let Info(all) = unsafe {
            malloc_trim(0);
            mallinfo2()
        };
        (all[4] + all[7]) >> 20
    };
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let used = 0;
    let pages = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages = pages
        .split(' ')
        .nth(1)
        .and_then(|n| n.parse::<usize>().ok());
    (used, pages.unwrap_or(0) / 256)
}

/// Todo lo que dice.
fn labels(widget: &gtk::Widget) -> Vec<String> {
    let mut all: Vec<_> = widget
        .downcast_ref::<gtk::Label>()
        .map(|l| l.text().into())
        .into_iter()
        .collect();
    let mut child = widget.first_child();
    while let Some(next) = child {
        all.extend(labels(&next));
        child = next.next_sibling();
    }
    all
}

fn button(root: &gtk::Widget, label: &str) -> Option<gtk::Button> {
    if let Some(button) = root.downcast_ref::<gtk::Button>()
        && button.label().is_some_and(|l| l.replace('_', "") == label)
    {
        return Some(button.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = button(&widget, label) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// La ventana con la que se presenta.
fn stage() -> Option<gtk::Window> {
    let all = gtk::Window::list_toplevels();
    let mut all = all
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Window>().ok());
    all.find(|w| w.has_css_class("show-window") && w.is_visible())
}

#[allow(deprecated)]
fn chooser() -> Option<gtk::FileChooserDialog> {
    let all = gtk::Window::list_toplevels();
    let mut all = all
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::FileChooserDialog>().ok());
    all.find(|w| w.is_visible())
}

/// La llama `tools/workday.py`, que pone las variables y la pantalla.
#[test]
#[ignore]
fn a_day_of_work() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("falta {name}"));
    let list = std::fs::read_to_string(var("PETAL_DAY_FILES")).unwrap();
    let files: Vec<PathBuf> = list.lines().map(PathBuf::from).collect();
    let folder = PathBuf::from(var("PETAL_DAY_FOLDER"));
    let seed: u64 = var("PETAL_DAY_SEED").parse().unwrap();
    let end = ms() + var("PETAL_DAY_SECONDS").parse::<i64>().unwrap() * 1000;
    let log = folder.join("log.jsonl");
    let before = std::fs::read_to_string(&log).unwrap_or_default();
    crate::graphics::choose();
    let app = crate::application();
    app.set_flags(app.flags() | gio::ApplicationFlags::NON_UNIQUE);
    let day = Rc::new(Day {
        app: app.clone(),
        files,
        folder,
        log: RefCell::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
                .unwrap(),
        ),
        dice: RefCell::new(Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)),
        known: RefCell::default(),
        opened: Cell::new(0),
        recents: Cell::new(0),
        last: RefCell::default(),
        asking: RefCell::default(),
    });
    // Aunque el ratón cierre la última ventana, se sigue en otra.
    let _hold = app.hold();
    app.connect_activate(move |_| {
        let (day, before) = (day.clone(), before.clone());
        watch(&day);
        let count = day.clone();
        gtk::RecentManager::default()
            .connect_changed(move |_| count.recents.set(count.recents.get() + 1));
        glib::spawn_future_local(async move {
            day.window().window.maximize();
            day.rest(800).await;
            day.line(json!({"start": true, "seed": seed}));
            day.recover(&before).await;
            let haste = std::env::var_os("PETAL_DAY_HASTE").is_some();
            while haste && ms() < end {
                day.hurry().await;
            }
            let mut size = 0;
            while ms() < end {
                let step = day.opened.get();
                if step >= size + 20 {
                    size = step;
                    day.finish().await;
                }
                if Window::every_tab().len() < 2 {
                    day.open_any().await;
                } else if Window::every_tab().len() > 6 {
                    day.close().await;
                }
                *STEP.lock().unwrap() = format!("{:?}", day.last.borrow().last());
                day.step().await;
            }
            day.finish().await;
            day.line(json!({"end": true, "steps": day.last.borrow().len()}));
            recovery::finish();
            std::process::exit(0);
        });
    });
    app.run_with_args::<&str>(&[]);
}

/// Apunta cuándo deja de responder la interfaz, y corta si no vuelve.
fn watch(day: &Rc<Day>) {
    BEAT.store(ms(), Relaxed);
    let day = day.clone();
    glib::timeout_add_local(Duration::from_millis(20), move || {
        let now = ms();
        let gap = now - BEAT.swap(now, Relaxed);
        if gap > 1000 {
            let tab = day.tab().map(|t| t.name());
            let after = day.last.borrow().last().cloned();
            day.line(json!({"stall": gap, "file": tab, "after": after}));
        }
        glib::ControlFlow::Continue
    });
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_secs(5));
            if ms() - BEAT.load(Relaxed) > 120_000 {
                eprintln!("BLOQUEO tras {}", STEP.lock().unwrap());
                std::process::abort();
            }
        }
    });
}
