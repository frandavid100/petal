//! Ortografía. `review.spelling` del motor calcula las sugerencias a la vez que busca, y cada una
//! tarda alrededor de un segundo: aquí se busca primero y se sugiere después, palabra a palabra.
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use deckcraft_engine::{
    model::{Paragraph, Presentation, ShapeKind, walk},
    spell,
};
use gtk::glib;
use serde_json::{Value, json};

/// Las sugerencias ya calculadas, por idioma y palabra.
static KNOWN: LazyLock<Mutex<HashMap<Key, Vec<String>>>> = LazyLock::new(Default::default);

type Key = (String, String);

/// El idioma del texto que no dice el suyo: el del sistema.
fn language() -> String {
    let names = glib::language_names();
    let name = names.first().map_or("", |name| name.as_str());
    match name.split(['.', '@']).next() {
        None | Some("" | "C") => "en-US".into(),
        Some(name) => name.replace('_', "-"),
    }
}

/// Las faltas y las palabras repetidas, con su sitio. Tienen los campos de `review.spelling`,
/// menos las sugerencias.
pub fn find(doc: &Presentation, ignored: &[String]) -> Vec<Value> {
    let language = language();
    let mut dictionaries = HashMap::new();
    let mut found = vec![];
    let mut check = |paragraph: &Paragraph, place: Value| {
        let mut add = |word: &spell::Word| {
            let mut value = place.clone();
            value["start"] = word.start.into();
            value["end"] = word.end.into();
            value["word"] = word.text.as_str().into();
            value["lang"] = word.lang.as_str().into();
            if let Some(from) = word.repeated {
                value["repeated"] = true.into();
                value["deleteFrom"] = from.into();
            }
            found.push(value);
        };
        let repeated = spell::repeated(paragraph, &language);
        repeated.iter().for_each(&mut add);
        for word in spell::paragraph_words(paragraph, &language) {
            if ignored.contains(&word.text.to_lowercase())
                || repeated.iter().any(|r| r.start == word.start)
            {
                continue;
            }
            let dictionary = dictionaries
                .entry(word.lang.clone())
                .or_insert_with(|| spell::dictionary(&word.lang));
            if let Some(dictionary) = dictionary
                && !spell::word_is_correct(dictionary, &word)
            {
                add(&word);
            }
        }
    };
    for (i, slide) in doc.slides.iter().enumerate() {
        walk(&slide.shapes, &mut |shape, _| {
            for (p, paragraph) in shape.text.iter().flat_map(|t| &t.paragraphs).enumerate() {
                check(paragraph, json!({"slide": i, "shape": shape.id, "para": p}));
            }
            let ShapeKind::Table(table) = &shape.kind else {
                return;
            };
            for (r, row) in table.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    if cell.is_covered() {
                        continue;
                    }
                    for (p, paragraph) in cell.text.paragraphs.iter().enumerate() {
                        let place =
                            json!({"slide": i, "shape": shape.id, "row": r, "col": c, "para": p});
                        check(paragraph, place);
                    }
                }
            }
        });
        for (p, paragraph) in slide.notes.paragraphs.iter().enumerate() {
            check(paragraph, json!({"slide": i, "notes": true, "para": p}));
        }
    }
    found
}

fn key(word: &Value) -> Key {
    let text = |key: &str| word[key].as_str().unwrap_or_default().to_string();
    (text("lang"), text("word"))
}

/// Las sugerencias de una palabra, o nada si aún no se han calculado.
pub fn suggestions(word: &Value) -> Vec<String> {
    let known = KNOWN.lock().unwrap();
    known.get(&key(word)).cloned().unwrap_or_default()
}

/// Calcula las sugerencias de las siguientes palabras que no las tienen. Dice si quedaba alguna.
/// Es lento: hay que llamarlo fuera del hilo de la interfaz.
pub fn suggest_more(words: &[Value]) -> bool {
    let mut next: Vec<Key> = vec![];
    // La mitad de los procesadores, para no frenar lo demás.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2));
    {
        let known = KNOWN.lock().unwrap();
        for word in words.iter().filter(|w| w["repeated"] != true) {
            let key = key(word);
            if next.len() < threads && !known.contains_key(&key) && !next.contains(&key) {
                next.push(key);
            }
        }
    }
    let more = !next.is_empty();
    std::thread::scope(|scope| {
        for (language, word) in next {
            scope.spawn(move || {
                let dictionary = spell::dictionary(&language);
                let list = dictionary.map_or(vec![], |d| d.suggest(&word, 5));
                KNOWN.lock().unwrap().insert((language, word), list);
            });
        }
    });
    more
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_engine::Session;

    #[test]
    fn repeated_words_have_their_place() {
        let mut session = Session::new();
        session.execute("file.new", &json!({})).unwrap();
        let shape = session.active().unwrap().shapes()[0].id;
        let text = json!({"text": "Para las las abejas"});
        session.execute("text.edit", &json!({"id": shape})).unwrap();
        session.execute("text.insert", &text).unwrap();
        let found = find(&session.active().unwrap().doc, &[]);
        let word = found.iter().find(|w| w["repeated"] == true).unwrap();
        assert_eq!(word["word"], "las");
        assert_eq!(
            [&word["deleteFrom"], &word["start"], &word["end"]],
            [8, 9, 12]
        );
        assert_eq!(word["shape"], json!(shape));
    }
}
