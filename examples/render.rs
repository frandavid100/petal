//! Dibuja las diapositivas de un archivo: `cargo run --features herramientas --example render archivo.pptx carpeta`.
use deckcraft_engine::{Session, cmd::file::render_png};
use serde_json::json;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut s = Session::new();
    if args[0] == "--new" {
        s.execute("file.new", &json!({})).unwrap();
    } else {
        s.execute("file.open", &json!({"path": args[0]})).unwrap();
    }
    let doc = s.active().unwrap().doc.clone();
    println!(
        "{:?} masters {:?}",
        doc.slide_size,
        doc.masters
            .iter()
            .map(|m| (
                m.name.clone(),
                m.layouts.iter().map(|l| l.name.clone()).collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>()
    );
    for i in 0..doc.slides.len() {
        let t = std::time::Instant::now();
        let (png, ..) = render_png(&doc, i, 1.0, true);
        println!("{i}: {:?}", t.elapsed());
        std::fs::write(format!("{}/{i:02}.png", args[1]), png).unwrap();
    }
}
