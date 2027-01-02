//! Los nombres de los pasos que se pueden deshacer y rehacer, y las órdenes que se pueden repetir.
//! Los botones son de posy-ui.
use std::cell::RefCell;

use serde_json::{Value, json};

use crate::{engine, t};

/// Las órdenes de formato, que valen para cualquier texto u objeto. En las que quitan lo que ya
/// está puesto, dónde dice el motor cómo han quedado: repetir negrita la pone, no la alterna.
const REPEATABLE: [(&str, Option<&str>); 25] = [
    ("format.bold", Some("bold")),
    ("format.italic", Some("italic")),
    ("format.underline", Some("underline")),
    ("format.strikethrough", Some("strike")),
    ("format.superscript", Some("superscript")),
    ("format.subscript", Some("subscript")),
    ("format.bullets", Some("bullets")),
    ("format.numbering", Some("numbering")),
    ("format.font", None),
    ("format.size", None),
    ("format.color", None),
    ("format.highlight", None),
    ("format.clear", None),
    ("format.align", None),
    ("format.anchor", None),
    ("format.lineSpacing", None),
    ("format.paragraph", None),
    ("format.indent", None),
    ("format.outdent", None),
    ("shape.fill", None),
    ("shape.line", None),
    ("shape.effects", None),
    ("table.cellFill", None),
    ("table.borders", None),
    ("table.style", None),
];

/// Más no se enseñan en la lista.
const KEPT: usize = 20;

/// Las últimas órdenes de formato de una pestaña.
#[derive(Default)]
pub struct Repeat {
    orders: RefCell<Vec<(&'static str, Value)>>,
}

impl Repeat {
    /// Apunta una orden que se acaba de hacer.
    pub fn record(&self, uid: u64, command: &str, mut params: Value) {
        let Some((command, state)) = REPEATABLE.iter().find(|(id, _)| *id == command) else {
            return;
        };
        if let Some(key) = state {
            let format = engine::run(uid, "format.state", json!({})).unwrap_or_default();
            params["on"] = (format[key] == true).into();
        }
        let mut orders = self.orders.borrow_mut();
        // Al cambiar un número paso a paso solo cuenta el último.
        let steps = |last: &Value| match *command {
            "format.size" => true,
            "format.paragraph" => last
                .as_object()
                .zip(params.as_object())
                .is_some_and(|(a, b)| a.keys().eq(b.keys())),
            _ => false,
        };
        if orders
            .last()
            .is_some_and(|last| last.0 == *command && (last.1 == params || steps(&last.1)))
        {
            orders.pop();
        }
        orders.push((command, params));
        if orders.len() > KEPT {
            orders.remove(0);
        }
    }

    pub fn clear(&self) {
        self.orders.borrow_mut().clear();
    }

    /// La última orden.
    pub fn last(&self) -> Option<&'static str> {
        self.orders.borrow().last().map(|(command, _)| *command)
    }

    /// Los nombres para la lista, con la más reciente primero.
    pub fn names(&self) -> Vec<String> {
        let orders = self.orders.borrow();
        let label = |command: &str| {
            deckcraft_engine::find_command(command).map_or("", |command| command.label)
        };
        orders
            .iter()
            .rev()
            .map(|(command, _)| match *command {
                "format.align" => t!("Align Text").into(),
                command => description(label(command)).to_owned(),
            })
            .collect()
    }

    /// Repite las últimas `count`, en el orden en que se hicieron.
    pub fn run(&self, uid: u64, count: usize) -> Result<(), String> {
        let orders = self.orders.borrow().clone();
        for (command, params) in &orders[orders.len().saturating_sub(count)..] {
            engine::run(uid, command, params.clone())?;
        }
        Ok(())
    }
}

/// El nombre de un paso. El motor los da en inglés, y algunos no dicen qué se hizo.
fn description(label: &str) -> &str {
    match label {
        "Type Text" => t!("Type Text"),
        "Delete Text" | "Delete Surrounding Text" => t!("Delete Text"),
        "Cut" => t!("Cut"),
        "Paste" => t!("Paste"),
        "Duplicate" => t!("Duplicate"),
        "Delete" => t!("Delete"),
        "New Slide" => t!("New Slide"),
        "Duplicate Slide" => t!("Duplicate Slide"),
        "Delete Slide" => t!("Delete Slide"),
        "Move Slide" => t!("Move Slide"),
        "Hide Slide" => t!("Hide or Show Slide"),
        "Layout" => t!("Slide Design"),
        "Set Up Slide Show…" | "Custom Slide Show" => t!("Presenting Options"),
        "Delete Custom Show" => t!("Delete Selection"),
        "Add Section" => t!("New Section"),
        "Rename Section" => t!("Rename Section"),
        "Move Section" => t!("Move Section"),
        "Remove Section" => t!("Remove Section"),
        "Notes" => t!("Speaker Notes"),
        "Shapes" => t!("Insert Shape"),
        "Text Box" => t!("Insert Text Box"),
        "Picture from File…" => t!("Insert Image"),
        "Video from File…" => t!("Insert Video"),
        "Audio from File…" => t!("Insert Sound"),
        "Playback" => t!("Playback"),
        "Poster Frame" => t!("Cover Image"),
        "Table…" => t!("Insert Table"),
        "Chart…" | "Chart" => t!("Insert Chart"),
        "Chart Data" => t!("Chart Data"),
        "Diagram Items" => t!("Diagram Items"),
        "Insert Diagram" => t!("Insert Diagram"),
        "Chart Type" => t!("Chart Type"),
        "Chart Title" => t!("Chart Title"),
        "Chart Elements" => t!("Chart Elements"),
        "Move" | "Nudge" => t!("Move"),
        "Size" | "Position and Size" | "Size and Position…" => t!("Resize"),
        "Rotation" => t!("Rotate"),
        "Adjust Shape" => t!("Adjust Shape"),
        "Shape Fill" => t!("Fill"),
        "Shape Outline" => t!("Outline"),
        "Link" => t!("Link"),
        "Alt Text" => t!("Alternative Text"),
        "Change Picture" => t!("Replace Image"),
        "Crop" => t!("Crop"),
        "Reset Picture" => t!("Reset Image"),
        "Bring to Front" => t!("Bring to Front"),
        "Bring Forward" => t!("Bring Forward"),
        "Send Backward" => t!("Send Backward"),
        "Send to Back" => t!("Send to Back"),
        "Group" => t!("Group"),
        "Ungroup" => t!("Ungroup"),
        "Align" => t!("Align"),
        "Distribute" => t!("Distribute"),
        "Rotate Left 90°" => t!("Rotate Left"),
        "Rotate Right 90°" => t!("Rotate Right"),
        "Flip Horizontal" => t!("Flip Horizontally"),
        "Flip Vertical" => t!("Flip Vertically"),
        "Bold" => t!("Bold"),
        "Italic" => t!("Italic"),
        "Underline" => t!("Underline"),
        "Strikethrough" => t!("Strikethrough"),
        "Superscript" => t!("Superscript"),
        "Subscript" => t!("Subscript"),
        "Font" | "Font…" => t!("Font"),
        "Font Size" => t!("Font Size"),
        "Font Color" => t!("Text Color"),
        "Text Highlight Color" => t!("Highlight"),
        "Clear All Formatting" => t!("Clear Formatting"),
        "Bullets" => t!("Bulleted List"),
        "Numbering" => t!("Numbered List"),
        "Increase List Level" => t!("Increase Indent"),
        "Decrease List Level" => t!("Decrease Indent"),
        "Line Spacing" => t!("Line Spacing"),
        "Align Text" => t!("Vertical Alignment"),
        "Paste Formatting" => t!("Copy Formatting"),
        "Theme Colors" => t!("Colors"),
        "Theme Fonts" => t!("Fonts"),
        "Reuse Slides…" => t!("Paste Slides"),
        "Themes" => t!("Theme"),
        "Slide Size" => t!("Slide Size"),
        "Header & Footer" => t!("Number, Date and Footer"),
        "Insert Layout" => t!("New Layout"),
        "Duplicate Layout" => t!("Duplicate Layout"),
        "Rename Layout" => t!("Rename Layout"),
        "Delete Layout" => t!("Delete Layout"),
        "Insert Placeholder" | "Layout Placeholders" => t!("Add a Gap"),
        "Include What’s on All Slides" => t!("Include What’s on All Slides"),
        "Format Background" => t!("Background"),
        "Animation" => t!("Animation"),
        "Transition" | "Timing" | "Apply To All" => t!("Transition"),
        "Insert Above" => t!("Insert Row Above"),
        "Insert Below" => t!("Insert Row Below"),
        "Insert Left" => t!("Insert Column Left"),
        "Insert Right" => t!("Insert Column Right"),
        "Delete Rows" => t!("Delete Row"),
        "Delete Columns" => t!("Delete Column"),
        "Merge Cells" => t!("Merge Cells"),
        "Split Cells" => t!("Split Cell"),
        "Table Style Options" => t!("Table Design"),
        "Shading" => t!("Cell Fill"),
        "Borders" => t!("Borders"),
        "Table Styles" => t!("Table Style"),
        "Clear Table" => t!("Clear Cell Formatting"),
        "Shape Effects" => t!("Shadow"),
        "Paragraph…" => t!("Paragraph Spacing"),
        "Replace" => t!("Replace"),
        "New Comment" => t!("New Comment"),
        "Delete Comment" => t!("Delete Comment"),
        "Reply" => t!("Reply"),
        "Resolve Thread" => t!("Resolve or Reopen Comment"),
        "Change Spelling" => t!("Change Spelling"),
        "Accept Revision" => t!("Restore Earlier Version"),
        "AutoCorrect" => t!("AutoCorrect"),
        other => other,
    }
}

/// Los pasos para la lista de deshacer o de rehacer, con el más reciente primero. Lo escrito de
/// seguido se junta con el paso anterior, y así sale en una sola fila.
pub fn steps(uid: u64, redo: bool) -> Vec<Option<String>> {
    engine::read(uid, |d| {
        let steps = if redo {
            &d.history.redo
        } else {
            &d.history.undo
        };
        let mut steps = steps.iter().rev().map(|e| e.label.as_str()).peekable();
        let mut names = vec![];
        while let Some(label) = steps.next() {
            let joined = label == "Type Text" && steps.peek() == Some(&label);
            names.push((!joined).then(|| description(label).to_owned()));
        }
        names
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_what_was_set() {
        let uid = engine::session(|s| {
            s.execute("file.new", &json!({})).unwrap();
            s.active().unwrap().uid
        });
        let shapes: Vec<u32> =
            engine::read(uid, |d| d.shapes().iter().map(|s| s.id.0).collect()).unwrap();
        let select = |id: u32| engine::run(uid, "edit.select", json!({"ids": [id]})).unwrap();
        let repeat = Repeat::default();
        select(shapes[0]);
        for size in [30, 32] {
            let params = json!({"size": size});
            engine::run(uid, "format.size", params.clone()).unwrap();
            repeat.record(uid, "format.size", params);
        }
        engine::run(uid, "format.bold", json!({})).unwrap();
        repeat.record(uid, "format.bold", json!({}));
        repeat.record(uid, "edit.delete", json!({}));
        assert_eq!(repeat.names().len(), 2);

        // En un texto que ya está en negrita, repetirla no la quita.
        select(shapes[1]);
        engine::run(uid, "format.bold", json!({"on": true})).unwrap();
        repeat.run(uid, 2).unwrap();
        let format = engine::run(uid, "format.state", json!({})).unwrap();
        assert_eq!(
            (&format["bold"], &format["size"]),
            (&json!(true), &json!(32.0))
        );
    }
}
