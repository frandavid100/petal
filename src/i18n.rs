//! Textos en inglés en el código y traducciones en `po/`, como en Leaf.
//! El catálogo va dentro del ejecutable, así que no depende de dónde se instale.
use std::{collections::HashMap, sync::OnceLock};

static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();

#[macro_export]
macro_rules! t {
    ($text:literal) => {
        $crate::i18n::text($text)
    };
}

pub fn text(id: &'static str) -> &'static str {
    let catalog = CATALOG.get_or_init(|| {
        let spanish = gtk::glib::language_names()
            .iter()
            .take(1)
            .any(|name| name.starts_with("es"));
        if spanish {
            parse(include_str!("../po/es.po"))
        } else {
            HashMap::new()
        }
    });
    catalog.get(id).map_or(id, String::as_str)
}

/// Lee las parejas `msgid`/`msgstr` de una línea de un archivo PO.
fn parse(po: &str) -> HashMap<String, String> {
    let unquote = |line: &str| {
        line.trim()
            .trim_start_matches('"')
            .trim_end_matches('"')
            .replace("\\n", "\n")
    };
    let mut out = HashMap::new();
    let mut id = String::new();
    for line in po.lines() {
        if let Some(rest) = line.strip_prefix("msgid ") {
            id = unquote(rest);
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            let value = unquote(rest);
            if !id.is_empty() && !value.is_empty() {
                out.insert(std::mem::take(&mut id), value);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// Todo texto de la interfaz tiene traducción al español.
    #[test]
    fn spanish_is_complete() {
        let spanish = super::parse(include_str!("../po/es.po"));
        let mut missing = vec![];
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("i18n.rs") {
                continue;
            }
            let source = std::fs::read_to_string(path).unwrap();
            let source = source.replace("format!(", "");
            for part in source.split("t!(").skip(1) {
                let part = part.trim_start();
                if let Some(text) = part.strip_prefix('"').and_then(|p| p.split('"').next())
                    && !spanish.contains_key(&text.replace("\\n", "\n"))
                {
                    missing.push(text.to_string());
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "sin traducir: {missing:#?}");
    }
}
