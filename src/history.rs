//! Deshacer y rehacer, cada uno con la lista de sus pasos.
use adw::prelude::*;
use gtk::gio;

use crate::{engine, t};

const SHOWN: usize = 20;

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

fn fill(menu: &gio::Menu, uid: u64, redo: bool) {
    menu.remove_all();
    let steps = engine::read(uid, |d| {
        let steps = if redo {
            &d.history.redo
        } else {
            &d.history.undo
        };
        let recent = steps.iter().rev().take(SHOWN);
        recent.map(|e| e.label.clone()).collect::<Vec<_>>()
    });
    let steps = steps.unwrap_or_default();
    for (i, label) in steps.iter().enumerate() {
        // Lo escrito de seguido sale en una sola fila.
        if label == "Type Text" && steps.get(i + 1) == Some(label) {
            continue;
        }
        let mut text = description(label).replace('_', "__");
        if i > 0 {
            text = t!("{action} ({count} steps)")
                .replace("{action}", &text)
                .replace("{count}", &(i + 1).to_string());
        }
        let item = gio::MenuItem::new(Some(&text), None);
        item.set_action_and_target_value(
            Some("deck.travel"),
            Some(&(redo, i as u32 + 1).to_variant()),
        );
        menu.append_item(&item);
    }
}

/// Los dos botones y las piezas de sus flechas, que se esconden en ventanas estrechas.
/// `uid` dice qué documento está en la pestaña cuando se abre la lista.
pub fn buttons(uid: impl Fn() -> u64 + Clone + 'static) -> (gtk::Box, Vec<gtk::Widget>) {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let mut arrows = vec![];
    for (redo, icon, action, name, list) in [
        (
            false,
            "edit-undo-symbolic",
            "deck.undo",
            t!("Undo"),
            t!("Undo History"),
        ),
        (
            true,
            "edit-redo-symbolic",
            "deck.redo",
            t!("Redo"),
            t!("Redo History"),
        ),
    ] {
        let menu = gio::Menu::new();
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        let uid = uid.clone();
        let button = adw::SplitButton::builder()
            .icon_name(icon)
            .action_name(action)
            .tooltip_text(name)
            .dropdown_tooltip(list)
            .popover(&popover)
            .build();
        button.add_css_class("flat");
        root.append(&button);
        let (Some(body), Some(arrow)) = (button.first_child(), button.last_child()) else {
            continue;
        };
        body.update_property(&[gtk::accessible::Property::Label(name)]);
        body.bind_property("sensitive", &arrow, "sensitive")
            .sync_create()
            .build();
        // Se llena antes de abrirse, para que el desplegable nazca con su tamaño.
        if let Some(arrow) = arrow.downcast_ref::<gtk::MenuButton>() {
            arrow.connect_active_notify(move |b| {
                if b.is_active() {
                    fill(&menu, uid(), redo);
                }
            });
        }
        arrows.extend(arrow.prev_sibling());
        arrows.push(arrow);
    }
    (root, arrows)
}
