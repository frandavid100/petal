use std::path::{Path, PathBuf};

use deckcraft_engine::{cmd::file, model::Presentation};
use serde_json::json;

use super::*;

fn open(bytes: &[u8]) -> Option<u64> {
    engine::session(|s| {
        let token = s.stage_loaded(file::loaded_file("a.pptx", bytes).ok()?);
        s.execute("file.adopt", &json!({"path": "a.pptx", "token": token}))
            .ok()?;
        Some(s.active()?.uid)
    })
}

fn doc(uid: u64) -> Arc<Presentation> {
    engine::read(uid, |d| d.doc.clone()).unwrap()
}

fn steps(uid: u64) -> usize {
    engine::read(uid, |d| d.history.undo.len()).unwrap()
}

/// Un archivo con dos patrones, con colores y letras propios y una letra árabe.
fn two_masters() -> u64 {
    let new = engine::session(|s| {
        s.execute("file.new", &json!({})).unwrap();
        s.active().unwrap().doc.clone()
    });
    let mut new = (*new).clone();
    for i in 0..2 {
        let mut master = (*new.masters[0]).clone();
        if i == 1 {
            master.id.0 = new.next_id + 1;
            for (at, layout) in master.layouts.iter_mut().enumerate() {
                layout.id.0 = new.next_id + 2 + at as u32;
            }
            new.next_id += 100;
        }
        let theme = &mut master.theme;
        theme.colors = scheme(["Forest", "Paper"][i]).unwrap();
        theme.fonts.major.latin = ["Georgia", "Verdana"][i].into();
        theme.fonts.minor.cs = "Amiri".into();
        if i == 0 {
            new.masters[0] = Arc::new(master);
        } else {
            new.masters.push(Arc::new(master));
        }
    }
    open(&file::save_bytes(&new, "pptx").unwrap()).unwrap()
}

#[test]
fn every_master_changes_and_goes_back() {
    let uid = two_masters();
    let before = doc(uid);
    assert_eq!(before.masters.len(), 2);
    set_colors(uid, Some("Ocean")).unwrap();
    set_colors(uid, Some("Berry")).unwrap();
    assert_eq!(steps(uid), 1, "probar varios es un solo paso");
    set_fonts(uid, Some(("Cambria", "Calibri"))).unwrap();
    for master in &doc(uid).masters {
        assert_eq!(master.theme.colors.name, "Berry");
        let fonts = &master.theme.fonts;
        assert_eq!(
            (&*fonts.major.latin, &*fonts.minor.latin),
            ("Cambria", "Calibri")
        );
        assert_eq!(fonts.minor.cs, "Amiri");
    }
    set_fonts(uid, None).unwrap();
    set_colors(uid, None).unwrap();
    assert_eq!(doc(uid).masters, before.masters);
    while steps(uid) > 0 {
        engine::run(uid, "edit.undo", json!({})).unwrap();
    }
    assert_eq!(doc(uid).masters, before.masters);
}

#[test]
fn what_is_already_there_is_not_a_step() {
    let uid = two_masters();
    set_colors(uid, None).unwrap();
    set_fonts(uid, None).unwrap();
    assert_eq!(steps(uid), 0);
    set_colors(uid, Some("Ocean")).unwrap();
    set_colors(uid, None).unwrap();
    assert_eq!(steps(uid), 0);
}

#[test]
fn every_choice_is_in_the_engine() {
    assert!(COLORS.iter().all(|name| scheme(name).is_some()));
}

/// Guardada con otros colores y letras, ¿cambia algo más que eso?
fn check(path: &Path) -> Option<String> {
    let uid = open(&std::fs::read(path).ok()?)?;
    let result = compare(uid);
    engine::run(uid, "file.close", json!({"force": true})).unwrap();
    result
}

fn compare(uid: u64) -> Option<String> {
    let original = doc(uid);
    let saved = |doc: &Presentation| {
        let bytes = file::save_bytes(doc, "pptx").ok()?;
        Some(file::loaded_file("a.pptx", &bytes).ok()?.doc)
    };
    // Con cualquier cambio, el motor ajusta a su sitio las líneas enganchadas a otros objetos.
    engine::step(uid, "", |_| {}).ok()?;
    let usual = saved(&doc(uid));
    engine::run(uid, "edit.undo", json!({})).ok()?;
    set_colors(uid, Some("Ocean")).ok()?;
    set_fonts(uid, Some(("Cambria", "Calibri"))).ok()?;
    let Some(mut new) = saved(&doc(uid)) else {
        return Some("no se guarda o no se abre".into());
    };
    let usual = usual?;
    for (old, new) in usual.masters.iter().zip(&mut new.masters) {
        let theme = &mut Arc::make_mut(new).theme;
        if theme.colors.colors != scheme("Ocean").unwrap().colors {
            return Some("otros colores".into());
        }
        if (&*theme.fonts.major.latin, &*theme.fonts.minor.latin) != ("Cambria", "Calibri") {
            return Some("otras letras".into());
        }
        theme.colors.colors = old.theme.colors.colors;
        theme.colors.name = old.theme.colors.name.clone();
        theme.fonts.name = old.theme.fonts.name.clone();
        theme.fonts.major.latin = old.theme.fonts.major.latin.clone();
        theme.fonts.minor.latin = old.theme.fonts.minor.latin.clone();
        // Solo dice cuáles eran los del sistema, mientras no cambien.
        theme.sys_colors = old.theme.sys_colors.clone();
    }
    let parts = [
        ("patrones", usual.masters == new.masters),
        ("diapositivas", usual.slides == new.slides),
        ("estilos de tabla", usual.table_styles == new.table_styles),
        ("archivos", usual.media.len() == new.media.len()),
    ];
    let mut wrong: Vec<&str> = parts.iter().filter(|p| !p.1).map(|p| p.0).collect();
    set_colors(uid, None).ok()?;
    set_fonts(uid, None).ok()?;
    if doc(uid).masters != original.masters {
        wrong.push("no vuelve al original");
    }
    (!wrong.is_empty()).then(|| wrong.join(", "))
}

/// Con archivos reales: `PETAL_DECKS=<carpeta> cargo test --bin petal looks_from_disk -- --ignored --nocapture`.
#[test]
#[ignore]
fn looks_from_disk() {
    let folder = std::env::var("PETAL_DECKS").unwrap();
    let files: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            scope.spawn(|| {
                while let Some(path) =
                    files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let result = std::panic::catch_unwind(|| check(path));
                    if let Some(wrong) = result.unwrap_or_else(|_| Some("se cierra".into())) {
                        println!("{}: {wrong}", path.file_name().unwrap().display());
                    }
                }
            });
        }
    });
}
