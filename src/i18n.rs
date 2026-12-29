//! Textos en inglés en el código y traducciones en `po/`. El catálogo es el común de posy-ui y va
//! dentro del ejecutable, así que no depende de dónde se instale.
use posy_ui::Catalog;

pub static TEXTS: Catalog = Catalog::new(&[("es", include_str!("../po/es.po"))]);

#[macro_export]
macro_rules! t {
    ($text:literal) => {
        $crate::i18n::TEXTS.text($text)
    };
}

#[cfg(test)]
mod tests {
    /// Todo texto de la interfaz tiene traducción al español.
    #[test]
    fn spanish_is_complete() {
        let sources = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let missing = super::TEXTS.untranslated("es", sources, "t");
        assert!(missing.is_empty(), "sin traducir: {missing:#?}");
    }
}
