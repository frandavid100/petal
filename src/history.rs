//! Los nombres de los pasos que se pueden deshacer y rehacer. Los botones son de posy-ui.
use crate::{engine, t};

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
        "Notes" => t!("Speaker Notes"),
        "Shapes" => t!("Insert Shape"),
        "Text Box" => t!("Insert Text Box"),
        "Picture from File…" => t!("Insert Image"),
        "Table…" => t!("Insert Table"),
        "Move" | "Nudge" => t!("Move"),
        "Size" | "Position and Size" | "Size and Position…" => t!("Resize"),
        "Rotation" => t!("Rotate"),
        "Adjust Shape" => t!("Adjust Shape"),
        "Shape Fill" => t!("Fill"),
        "Shape Outline" => t!("Outline"),
        "Alt Text" => t!("Alternative Text"),
        "Change Picture" => t!("Replace Image"),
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
        "Themes" => t!("Theme"),
        "Format Background" => t!("Background"),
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
        "Replace" => t!("Replace"),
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
