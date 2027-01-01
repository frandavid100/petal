//! Da órdenes del motor a una presentación y la guarda, para aislar un fallo:
//! `cargo run --features herramientas --example play ENTRADA SALIDA.pptx 'edit.select {"ids": [2]}' 'arrange.rotateRight {}'`.
//! Sin órdenes, enseña los objetos de cada diapositiva.
use deckcraft_engine::{Session, cmd::file};
use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, orders @ ..] = args.as_slice() else {
        panic!("faltan la entrada y la salida");
    };
    let mut session = Session::new();
    let loaded = file::read_presentation_file(input).unwrap();
    let token = session.stage_loaded(loaded);
    session
        .execute("file.adopt", &json!({"path": input, "token": token}))
        .unwrap();
    if orders.is_empty() {
        for (i, slide) in session.active().unwrap().doc.slides.iter().enumerate() {
            for shape in &slide.shapes {
                let kind = format!("{:?}", shape.kind);
                let kind: String = kind.chars().take(60).collect();
                println!(
                    "{i} {} «{}» {:?} {kind}",
                    shape.id.0, shape.name, shape.xfrm
                );
            }
        }
    }
    for order in orders {
        let (command, params) = order.split_once(' ').unwrap_or((order, "{}"));
        let params: Value = serde_json::from_str(params).unwrap();
        println!("{command}: {:?}", session.execute(command, &params));
    }
    let bytes = file::save_bytes(&session.active().unwrap().doc, "pptx").unwrap();
    std::fs::write(output, bytes).unwrap();
}
