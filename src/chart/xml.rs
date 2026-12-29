//! Cambios sobre un XML que dejan intacto, letra por letra, todo lo que no se toca.
use std::ops::Range;

pub use roxmltree::{Document, Node};

const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// Los cambios que se van anotando sobre un texto; se aplican todos juntos.
pub struct Patch<'a> {
    src: &'a str,
    edits: Vec<(Range<usize>, String)>,
    /// Lo que se añade al final de cada elemento, por su sitio.
    tails: Vec<(Range<usize>, String)>,
}

impl<'a> Patch<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            edits: vec![],
            tails: vec![],
        }
    }

    pub fn replace(&mut self, range: Range<usize>, text: impl Into<String>) {
        self.edits.push((range, text.into()));
    }

    pub fn swap(&mut self, node: Node, text: impl Into<String>) {
        self.replace(node.range(), text);
    }

    pub fn remove(&mut self, node: Node) {
        self.replace(node.range(), "");
    }

    pub fn before(&mut self, node: Node, text: impl Into<String>) {
        let at = node.range().start;
        self.replace(at..at, text);
    }

    pub fn append(&mut self, parent: Node, text: &str) {
        let range = parent.range();
        match self.tails.iter_mut().find(|(r, _)| *r == range) {
            Some((_, tail)) => tail.push_str(text),
            None => self.tails.push((range, text.into())),
        }
    }

    /// Cambia un atributo o lo añade. `None` lo quita.
    pub fn attr(&mut self, node: Node, name: &str, value: Option<&str>) {
        let found = node
            .attributes()
            .find(|a| a.range_qname().len() == name.len() && &self.src[a.range_qname()] == name);
        match (found, value) {
            (Some(a), Some(value)) => self.replace(a.range_value(), escape(value)),
            (Some(a), None) => self.replace(a.range(), ""),
            (None, Some(value)) => {
                let at = node.range().start + 1 + tag(self.src, node).len();
                self.replace(at..at, format!(" {name}=\"{}\"", escape(value)));
            }
            (None, None) => {}
        }
    }

    /// Pone un hijo en el sitio que le da el esquema, en lugar del que hubiera con ese nombre.
    pub fn put(&mut self, parent: Node, name: &str, order: &[&str], text: &str) {
        if let Some(old) = child(parent, name) {
            self.swap(old, text);
            return;
        }
        let rank = |n: &str| order.iter().position(|o| *o == n);
        let mine = rank(name);
        match elements(parent).find(|c| rank(c.tag_name().name()) > mine) {
            Some(next) => self.before(next, text),
            None => self.append(parent, text),
        }
    }

    pub fn finish(mut self) -> String {
        for (range, tail) in std::mem::take(&mut self.tails) {
            let text = &self.src[range.clone()];
            if let Some(open) = text.strip_suffix("/>") {
                let name: String = open[1..]
                    .chars()
                    .take_while(|c| !c.is_whitespace())
                    .collect();
                let close = range.end - 2..range.end;
                self.replace(close, format!(">{tail}</{name}>"));
            } else if let Some(at) = text.rfind("</") {
                let at = range.start + at;
                self.replace(at..at, tail);
            }
        }
        self.edits
            .sort_by_key(|(range, _)| (range.start, range.end));
        let mut out = String::with_capacity(self.src.len());
        let mut at = 0;
        // Un hueco vacío va antes que lo que empieza en él; lo que cae dentro de algo ya
        // sustituido se fue con ello.
        for (range, text) in &self.edits {
            if range.start < at {
                continue;
            }
            out.push_str(&self.src[at..range.start]);
            out.push_str(text);
            at = range.end;
        }
        out.push_str(&self.src[at..]);
        out
    }
}

/// El nombre del elemento tal como está escrito, con su prefijo.
pub fn tag<'a>(src: &'a str, node: Node) -> &'a str {
    let text = &src[node.range()];
    let end = text
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(text.len());
    &text[1..end]
}

/// El prefijo de un elemento, con sus dos puntos: `c:`, o nada.
pub fn prefix<'a>(src: &'a str, node: Node) -> &'a str {
    let tag = tag(src, node);
    &tag[..tag.find(':').map_or(0, |i| i + 1)]
}

pub fn elements<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

pub fn all<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    elements(node).filter(move |n| n.tag_name().name() == name)
}

pub fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(node).find(|n| n.tag_name().name() == name)
}

pub fn path<'a, 'i>(node: Node<'a, 'i>, names: &[&str]) -> Option<Node<'a, 'i>> {
    names.iter().try_fold(node, |node, name| child(node, name))
}

pub fn text(node: Node) -> String {
    node.descendants()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect()
}

/// El `val` de un hijo, que es como dicen casi todo los gráficos.
pub fn val<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name)?.attribute("val")
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML no admite los demás caracteres de control.
            c if c < ' ' && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Un trozo de DrawingML escrito con prefijo `a:`, válido en cualquier sitio del documento.
pub fn drawing(text: &str) -> String {
    match text.find([' ', '>', '/']) {
        Some(at) => format!("{} xmlns:a=\"{DRAWING}\"{}", &text[..at], &text[at..]),
        None => text.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_rest_as_it_was() {
        let src = "<a x='1' >\n <!-- n --><b/><c v=\"2\"/> <d>t</d></a>";
        let doc = Document::parse(src).unwrap();
        let root = doc.root_element();
        let mut patch = Patch::new(src);
        patch.append(child(root, "b").unwrap(), "<i/>");
        patch.append(root, "<z/>");
        patch.attr(child(root, "c").unwrap(), "v", Some("<3"));
        patch.attr(child(root, "d").unwrap(), "n", Some("4"));
        patch.put(root, "bb", &["b", "bb", "c"], "<bb/>");
        assert_eq!(
            patch.finish(),
            "<a x='1' >\n <!-- n --><b><i/></b><bb/><c v=\"&lt;3\"/> <d n=\"4\">t</d><z/></a>"
        );
    }
}
