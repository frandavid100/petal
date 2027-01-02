//! Comprueba qué vídeos y sonidos se pueden reproducir aquí, con el mismo código que al presentar.
//! Uso: `cargo run --example media ARCHIVO...`. Falla si alguno no se oye o no se ve.
#[allow(dead_code)]
#[path = "../src/graphics.rs"]
mod graphics;
#[allow(dead_code)]
#[path = "../src/show/stream.rs"]
mod stream;

use std::{process::ExitCode, thread::sleep, time::Duration};

fn main() -> ExitCode {
    gtk::init().expect("hace falta una pantalla");
    let mut failed = false;
    for path in std::env::args().skip(1) {
        let path = std::path::absolute(&path).expect("no existe el archivo");
        let kind = path.extension().unwrap_or_default().to_string_lossy();
        let sound = ["mp3", "m4a", "wav", "wma", "ogg"].contains(&kind.as_ref());
        // Como los que van dentro de una presentación.
        let data = std::fs::read(&path).unwrap();
        let stream = stream::Stream::open(stream::Origin::Memory(data.into()), !sound);
        let mut playing = false;
        for _ in 0..200 {
            let Some(stream) = &stream else { break };
            stream.tick();
            if stream.ready() && !playing {
                playing = true;
                stream.volume(0.5);
                stream.play();
            }
            let at = stream.position().unwrap_or_default().mseconds();
            if stream.broken() || (playing && at > 500) {
                break;
            }
            sleep(Duration::from_millis(25));
        }
        let at = stream.as_ref().and_then(|s| s.position());
        let moves = at.is_some_and(|at| at.mseconds() > 500);
        let seen = sound || stream.as_ref().is_some_and(|s| s.frame().is_some());
        failed |= !moves || !seen;
        let name = path.file_name().unwrap_or_default().display();
        println!("{name}: avanza {moves}, se ve {seen}");
    }
    ExitCode::from(u8::from(failed))
}
