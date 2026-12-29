//! Theme slots written as system colours (`a:sysClr`).
//!
//! `lastClr` is what the colour was on the computer that saved the file; the slide shows what it
//! is now. A file saved where windows were cyan has a white background everywhere else, so `window`
//! and `windowText` are read as the colours they have today, not as the file's `lastClr`.
//!
//! An application whose own theme has no place for [`Theme::sys_colors`] would write the slots
//! back as fixed colours. They also travel in `raw_extra`, which such applications do keep, as an
//! element the writer takes out again.

use craft_drawingml::part::{Sink, Source};
use craft_drawingml::theme::{SysColor, Theme};
use craft_drawingml::{color, xmlx};
use craft_xml::{El, Local};

const TAG: &str = "craftSysClr";

pub fn read(src: &mut dyn Source, root: &El) -> Theme {
    let mut t = craft_drawingml::theme::read_theme(src, root);
    let mut mark = String::new();
    for s in &mut t.sys_colors {
        if matches!(s.name.as_str(), "window" | "windowText")
            && let Some(now) = color::system(&s.name)
            && s.last == t.colors.get(s.slot)
        {
            s.last = now;
            t.colors.set(s.slot, now);
        }
        mark.push_str(&format!(r#"<{TAG} slot="{}" name="{}" last="{}"/>"#, s.slot.xml_name(), craft_xml::esc_attr(&s.name), s.last.hex()));
    }
    if !mark.is_empty() {
        t.raw_extra.get_or_insert_default().push_str(&mark);
    }
    t
}

pub fn write(out: &mut dyn Sink, t: &Theme) -> Vec<u8> {
    let Some(at) = t.raw_extra.as_deref().and_then(|r| r.find(&format!("<{TAG} "))) else {
        return craft_drawingml::theme::theme_xml(out, t);
    };
    let mut t = t.clone();
    let mut raw = t.raw_extra.take().unwrap_or_default();
    let mark = raw.split_off(at);
    t.raw_extra = Some(raw).filter(|r| !r.is_empty());
    if t.sys_colors.is_empty()
        && let Ok(x) = xmlx::parse(format!("<x>{mark}</x>").as_bytes())
    {
        t.sys_colors = x
            .children(Local(TAG))
            .filter_map(|e| {
                Some(SysColor {
                    slot: color::SchemeSlot::from_xml(e.attr_local("slot")?)?,
                    name: e.attr_local("name")?.to_string(),
                    last: color::Rgba::from_hex(e.attr_local("last")?)?,
                })
            })
            .collect();
    }
    craft_drawingml::theme::theme_xml(out, &t)
}
