//! Diagrams of PowerPoint 2003 and before, which newer versions keep as a VML drawing.

use super::common;

use common::{deck, export, import, part, rewrite};
use craft_pptx::{Geom, Shape, ShapeKind};

const OFF: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const TEXT: &str = "ppt/drawings/legacyDiagramText1.bin";
const INFO: &str = "ppt/legacyDocTextInfo.bin";
const MS: &str = "http://schemas.microsoft.com/office";

fn record(kind: u16, data: &[u8]) -> Vec<u8> {
    [&[0, 0][..], &kind.to_le_bytes(), &(data.len() as u32).to_le_bytes(), data].concat()
}

/// A box's words: a centred paragraph, the first four letters bold and 20 points high.
fn words() -> Vec<u8> {
    let text = record(0x0FA8, b"Boss\rand co");
    let u32s = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let u16s = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let style = [
        [u32s(&[12]), u16s(&[0]), u32s(&[1 << 11]), u16s(&[1])].concat(),
        [u32s(&[4, 1 | 1 << 16 | 1 << 17]), u16s(&[1, 0, 20])].concat(),
        [u32s(&[8, 1 << 18, 0x0500_0000])].concat(),
    ]
    .concat();
    record(0x1022, &[text, record(0x0FA1, &style)].concat())
}

/// The fonts the words name by number.
fn fonts() -> Vec<u8> {
    let mut name: Vec<u8> = "Georgia".encode_utf16().flat_map(u16::to_le_bytes).collect();
    name.resize(68, 0);
    record(0x1023, &record(0x03F2, &[record(0x0FC8, &[0; 12]), record(0x07D5, &record(0x0FB7, &name))].concat()))
}

fn pptx() -> Vec<u8> {
    let frame = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="Chart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="1270000" y="0"/><a:ext cx="2540000" cy="1270000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/compatibility"><com:legacyDrawing xmlns:com="http://schemas.openxmlformats.org/drawingml/2006/compatibility" spid="_x0000_s2050"/></a:graphicData></a:graphic></p:graphicFrame>"#;
    // Units twice as high as they are wide in the frame.
    let vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:p="urn:schemas-microsoft-com:office:powerpoint"><v:group id="Chart" o:spid="_x0000_s2050" style='left:100pt;top:0;width:200pt;height:100pt' coordorigin="1000,500" coordsize="400,100">
<v:shape type="#_x0000_t75" style='left:1000;top:500;width:400;height:100'/>
<v:roundrect style='left:1100;top:500;width:200;height:40;v-text-anchor:middle' arcsize="10923f" fillcolor="#0c9 [4]" strokecolor="red" strokeweight="2pt"><v:textbox inset="1mm,0,0,0"/><p:textdata id="rId1"/></v:roundrect>
<v:shape type="#_x0000_t34" style='left:1100;top:520;width:20;height:100;rotation:270' adj="5400" strokecolor="black [1]"/>
<v:shape type="#_x0000_t8" style='left:1000;top:560;width:100;height:40;flip:y' filled="f"/>
<v:line from="1200,540" to="1100,560"/></v:group></xml>"##;
    let slide_rel = format!(r#"<Relationship Id="rId90" Type="{OFF}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#);
    let vml_rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{MS}/2006/relationships/legacyDiagramText" Target="legacyDiagramText1.bin"/></Relationships>"#
    );
    let types = r#"<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/><Default Extension="bin" ContentType="application/vnd.ms-office.legacyDiagramText"/></Types>"#;
    let pptx = rewrite(
        &export(&deck()),
        |name, data| {
            let s = String::from_utf8_lossy(data);
            Some(match name {
                "ppt/slides/slide1.xml" => s.replace("</p:spTree>", &format!("{frame}</p:spTree>")).into_bytes(),
                "ppt/slides/_rels/slide1.xml.rels" => s.replace("</Relationships>", &format!("{slide_rel}</Relationships>")).into_bytes(),
                "ppt/_rels/presentation.xml.rels" => {
                    let rel =
                        format!(r#"<Relationship Id="rId90" Type="{MS}/2006/relationships/legacyDocTextInfo" Target="legacyDocTextInfo.bin"/>"#);
                    s.replace("</Relationships>", &format!("{rel}</Relationships>")).into_bytes()
                }
                "[Content_Types].xml" => s.replace("</Types>", types).into_bytes(),
                _ => data.to_vec(),
            })
        },
        &[("ppt/drawings/vmlDrawing1.vml", vml), ("ppt/drawings/_rels/vmlDrawing1.vml.rels", &vml_rels), (TEXT, ""), (INFO, "")],
    );
    rewrite(
        &pptx,
        |name, data| {
            Some(match name {
                TEXT => words(),
                INFO => fonts(),
                _ => data.to_vec(),
            })
        },
        &[],
    )
}

fn chart(pptx: &[u8]) -> Shape {
    import(pptx).slides[0].shapes.iter().find(|s| s.name == "Chart").unwrap().clone()
}

#[test]
fn an_old_diagram_is_drawn_from_its_vml() {
    let s = chart(&pptx());
    assert!(matches!(s.kind, ShapeKind::Opaque { .. }), "kept as it came");
    let drawing = s.drawing.as_ref().expect("a drawing");
    assert_eq!(drawing.xfrm, s.xfrm);
    let [boss, elbow, layer, line] = drawing.children() else { panic!("{:?}", drawing.children()) };
    let place = |s: &Shape| s.xfrm.map(|x| (x.x, x.y, x.w, x.h)).unwrap();

    assert_eq!(place(boss), (50.0, 0.0, 100.0, 40.0));
    let text = boss.text.as_ref().unwrap();
    let lines: Vec<_> = text.paragraphs.iter().map(|p| p.text()).collect();
    assert_eq!(lines, ["Boss", "and co"]);
    let [first, second] = [0, 1].map(|i| &text.paragraphs[i].runs[0].props);
    assert_eq!((first.bold, first.size, first.font.as_deref()), (Some(true), Some(20.0), Some("Georgia")));
    assert!(second.bold.is_none() && second.size != first.size && second.fill.is_some());

    // On its side, it is as long as it was across the group, not down it.
    let x = elbow.xfrm.unwrap();
    assert_eq!((x.rot, x.w, x.h), (270.0, 20.0, 50.0));
    assert_eq!((x.x + x.w / 2.0, x.y + x.h / 2.0), (55.0, 70.0));

    // The layers of a pyramid are upside down, narrow at the top, but their words are not.
    assert!(!layer.xfrm.unwrap().flip_v);
    assert!(matches!(layer.geom, Geom::Custom { .. }));
    let x = line.xfrm.unwrap();
    assert_eq!((x.flip_h, x.flip_v), (true, false));
}

/// A save writes the parts the diagram had, which its XML does not name, and nothing of its drawing.
/// Copies of the slide share them.
#[test]
fn a_save_keeps_an_old_diagram_as_it_was() {
    let mut p = import(&pptx());
    let mut copy = (*p.slides[0]).clone();
    copy.id = craft_pptx::SlideId(9_999);
    p.slides.push(copy.into());
    let saved = export(&import(&export(&p)));
    assert_eq!(import(&saved).slides.iter().flat_map(|s| &s.shapes).filter(|s| s.name == "Chart" && s.drawing.is_some()).count(), 2);
    assert_eq!(chart(&saved).drawing, chart(&pptx()).drawing);
    assert!(!part(&saved, "ppt/slides/slide1.xml").contains("Boss"));
}
