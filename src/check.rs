//! Comprueba un paquete ya instalado, con sus bibliotecas y sus archivos:
//! `petal --check-package CARPETA VIDEO [VIDEO, SONIDO O PRESENTACIÓN...]`. Deja en la carpeta una captura de la ventana.
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use deckcraft_engine::model::{Presentation, ShapeKind};
use gtk::{gio, glib, gsk, prelude::*};
use posy_ui::Stamp;
use serde_json::json;

use crate::{
    engine, files,
    show::media::{Player, What, items},
    t,
    window::Window,
};

const TEXT: &str = "Presentación con una palabrra";
const MORE: &str = "Añadido.";

pub fn run(app: &adw::Application, folder: PathBuf, media: Vec<PathBuf>) -> glib::ExitCode {
    app.set_flags(app.flags() | gio::ApplicationFlags::NON_UNIQUE);
    app.connect_activate(move |app| {
        let (app, folder, media) = (app.clone(), folder.clone(), media.clone());
        glib::spawn_future_local(async move {
            let window = Window::active(&app);
            window.window.present();
            let code = match all(&window, &folder, &media).await {
                Ok(()) if !FAILED.load(Ordering::Relaxed) => {
                    println!("PETAL_PACKAGE_OK");
                    0
                }
                result => {
                    println!("PETAL_PACKAGE_FAILED {result:?}");
                    1
                }
            };
            crate::recovery::finish();
            std::process::exit(code);
        });
    });
    app.run_with_args::<&str>(&[])
}

static FAILED: AtomicBool = AtomicBool::new(false);

/// Apunta lo que falla y sigue, para saberlo todo de una vez.
fn ensure(what: &str, good: bool) {
    println!("{what}: {}", if good { "bien" } else { "MAL" });
    if !good {
        FAILED.store(true, Ordering::Relaxed);
    }
}

async fn all(window: &Rc<Window>, folder: &Path, media: &[PathBuf]) -> Result<(), String> {
    let (decks, media): (Vec<_>, Vec<_>) = media
        .iter()
        .cloned()
        .partition(|path| files::is_presentation(path));
    println!("idiomas: {:?}, {}", glib::language_names(), t!("Blank"));
    let icons = gtk::IconTheme::for_display(&gtk::prelude::WidgetExt::display(&window.window));
    for name in [
        crate::app_id(),
        "petal-present-symbolic",
        "tools-check-spelling-symbolic",
        "window-close-symbolic",
    ] {
        ensure(name, icons.has_icon(name));
    }

    if cfg!(target_os = "macos") {
        let updates = gio::Application::default().and_then(|a| a.lookup_action("update"));
        ensure("actualizador", updates.is_some());
    }

    let path = folder.join("Presentación ñ.pptx");
    let uid = files::new()?;
    let shape = engine::run(uid, "shape.insert", json!({"preset": "rect"}))?;
    engine::run(uid, "text.edit", json!({"id": shape["id"]}))?;
    engine::run(uid, "text.insert", json!({"text": TEXT}))?;
    engine::run(uid, "text.exit", json!({}))?;
    let words = engine::run(uid, "review.spelling", json!({"lang": "es-ES"}))?;
    let found = words.as_array().is_some_and(|w| w.len() == 1);
    ensure("ortografía", found && words[0]["word"] == "palabrra");
    let context = window.window.pango_context();
    crate::platform::add_fonts(&context);
    let families = context.list_families();
    ensure("Carlito", families.iter().any(|f| f.name() == "Carlito"));
    let video = media.first().ok_or("falta un vídeo")?;
    let params = json!({"path": video.to_string_lossy()});
    engine::run(uid, "insert.video", params)?;
    // La segunda vez se escribe encima.
    files::save(uid, path.clone(), None, None, None).await?;
    files::save(uid, path.clone(), None, None, None).await?;
    window.open(vec![path.clone()]);
    glib::timeout_future(Duration::from_secs(5)).await;
    let tab = window.current().ok_or("no hay pestaña")?;
    ensure("reabrir", tab.path().as_ref() == Some(&path));
    // Editar el archivo abierto, a la vista, y guardarlo encima.
    let uid = tab.uid.get();
    tab.command("text.edit", json!({"id": shape["id"]}));
    tab.command("text.insert", json!({"text": MORE}));
    glib::timeout_future(Duration::from_secs(1)).await;
    let saving = tab.watch.saving();
    files::save(uid, path.clone(), None, None, None).await?;
    tab.watch.follow(Some((&path, Stamp::of(&path))));
    drop(saving);
    let again = files::open_copy(path.clone(), None)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let written = engine::run(again, "text.get", json!({"id": shape["id"]}))?;
    let written = written.to_string();
    ensure("editar", written.contains(MORE) && written.contains(TEXT));
    // Guardar con otro nombre y, si el archivo es de solo lectura, no tocarlo.
    let other = folder.join("Otra ñ.pptx");
    files::save(again, other.clone(), None, None, None).await?;
    engine::close(again);
    let read = || std::fs::read(&other).map_err(|e| e.to_string());
    let before = read()?;
    let kept = files::open_copy(other.clone(), None).await;
    let kept = kept.map_err(|e| format!("{e:?}"))?;
    let text = engine::run(kept, "text.get", json!({"id": shape["id"]}))?;
    ensure("guardar como", text.to_string().contains(MORE));
    let mut lock = other.metadata().map_err(|e| e.to_string())?.permissions();
    let open = lock.clone();
    lock.set_readonly(true);
    std::fs::set_permissions(&other, lock).map_err(|e| e.to_string())?;
    let refused = files::save(kept, other.clone(), None, None, None).await;
    println!("solo lectura: {refused:?}");
    ensure("solo lectura", refused.is_err() && read()? == before);
    std::fs::set_permissions(&other, open).map_err(|e| e.to_string())?;
    engine::close(kept);
    let doc = engine::read(uid, |d| d.doc.clone()).ok_or("cerrada")?;
    let pdf = folder.join("Exportación ñ.pdf");
    files::export_pdf(doc.clone(), pdf.clone()).await?;
    let bytes = std::fs::read(pdf).map_err(|e| e.to_string())?;
    ensure("PDF", bytes.starts_with(b"%PDF-"));
    picture(window, &folder.join("ventana.png"))?;
    let _ = gtk::prelude::WidgetExt::activate_action(&window.window, "win.shortcuts", None);
    glib::timeout_future(Duration::from_secs(1)).await;
    picture(window, &folder.join("atajos.png"))?;
    if let Some(dialog) = adw::prelude::AdwApplicationWindowExt::visible_dialog(&window.window) {
        adw::prelude::AdwDialogExt::force_close(&dialog);
    }
    // Con un diálogo abierto, Ctrl+Z no es del documento.
    let app = window.window.application().ok_or("no hay aplicación")?;
    let undo = || !app.accels_for_action("deck.undo").is_empty();
    let dialog = adw::Dialog::new();
    adw::prelude::AdwDialogExt::present(&dialog, Some(&window.window));
    glib::timeout_future(Duration::from_secs(1)).await;
    ensure("teclas con un diálogo", !undo());
    adw::prelude::AdwDialogExt::force_close(&dialog);
    glib::timeout_future(Duration::from_secs(1)).await;
    ensure("teclas al cerrarlo", undo());

    // El primero se reproduce tal como ha quedado en el archivo.
    let mut bad = !plays(&doc, "guardado").await;
    for path in &media {
        let doc = with_media(&doc, path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        bad |= !plays(&doc, &name).await;
    }
    ensure("vídeos y sonidos", !bad);
    // Archivos hechos a propósito para bloquear la app: si lo consiguen, no llega al final.
    for path in decks {
        let start = std::time::Instant::now();
        window.open(vec![path.clone()]);
        let mut opened = false;
        while !opened && start.elapsed() < Duration::from_secs(20) {
            glib::timeout_future(Duration::from_millis(100)).await;
            opened = window
                .current()
                .is_some_and(|tab| tab.path().as_ref() == Some(&path));
        }
        // Que también la dibuje.
        glib::timeout_future(Duration::from_secs(1)).await;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        println!("{name}: {:.1} s", start.elapsed().as_secs_f32());
        ensure(&name, opened);
    }
    Ok(())
}

/// La misma presentación con otro vídeo, o un sonido, en lugar del suyo.
fn with_media(doc: &Presentation, path: &Path) -> Result<Arc<Presentation>, String> {
    let mut doc = doc.clone();
    let slide = Arc::make_mut(&mut doc.slides[0]);
    let clip = slide.shapes.iter_mut().find_map(|s| match &mut s.kind {
        ShapeKind::Media(clip) => Some(clip),
        _ => None,
    });
    let clip = clip.ok_or("no hay vídeo")?;
    let kind = path.extension().unwrap_or_default().to_string_lossy();
    clip.video = !["mp3", "m4a", "wav", "wma", "ogg"].contains(&kind.as_ref());
    let id = clip.media;
    let item = doc.media.iter_mut().find(|m| m.id == id);
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    item.ok_or("no hay vídeo")?.data = Arc::new(data);
    Ok(Arc::new(doc))
}

/// Reproduce el vídeo o el sonido de la primera diapositiva, como al presentar.
async fn plays(doc: &Arc<Presentation>, name: &str) -> bool {
    let Some(item) = items(doc, 0).pop() else {
        println!("{name}: no se ha podido insertar");
        return false;
    };
    let player = Player::new(doc.clone(), None);
    player.enter(0, false);
    player.obey(What::Play(item.id), 0.0);
    let (mut seen, mut moves) = (false, false);
    for i in 0..300 {
        player.tick(f64::from(i) * 0.05);
        seen = !item.clip.video || player.frame(item.id).is_some();
        moves = player.status(item.id).is_some_and(|s| s.at > 0.5);
        if seen && moves {
            break;
        }
        glib::timeout_future(Duration::from_millis(50)).await;
    }
    // Y otra vez desde el principio.
    player.seek(item.id, 0.0);
    let (mut back, mut again) = (false, false);
    for i in 300..600 {
        player.tick(f64::from(i) * 0.05);
        let status = player.status(item.id);
        let at = |from: f64| status.as_ref().is_some_and(|s| s.at > from);
        back |= !at(0.4);
        again = back && at(0.5);
        if again {
            break;
        }
        glib::timeout_future(Duration::from_millis(50)).await;
    }
    println!("{name}: avanza {moves}, se ve {seen}, vuelve a empezar {again}");
    seen && moves && again
}

/// La ventana, dibujada en un PNG.
fn picture(window: &Rc<Window>, path: &Path) -> Result<(), String> {
    let window = &window.window;
    let (width, height) = (f64::from(window.width()), f64::from(window.height()));
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(window)).snapshot(&snapshot, width, height);
    let node = snapshot.to_node().ok_or("la ventana está vacía")?;
    let renderer = gsk::CairoRenderer::new();
    renderer
        .realize(None::<&gtk::gdk::Surface>)
        .map_err(|e| e.to_string())?;
    let saved = renderer.render_texture(node, None).save_to_png(path);
    renderer.unrealize();
    saved.map_err(|e| e.to_string())
}
