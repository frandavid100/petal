//! Lista las órdenes del motor: `cargo run --features herramientas --example commands [filtro]`.
fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    for c in deckcraft_engine::command_specs() {
        if c.id.to_lowercase().contains(&filter) {
            println!(
                "{} «{}» [{}] {}",
                c.id,
                c.label,
                c.shortcut.unwrap_or(""),
                c.params
            );
        }
    }
}
