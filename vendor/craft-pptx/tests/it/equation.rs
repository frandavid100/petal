//! The picture a file has of a shape with an equation, for programs that can't lay it out.

use super::common;

use common::{deck, export, import, part, rewrite};
use craft_pptx::Shape;
use craft_pptx::style::Fill;

const PNG: &str = "not a real picture";
const OFF: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A slide with an equation as PowerPoint writes it, in a group when `grouped`.
fn pptx(grouped: bool) -> Vec<u8> {
    let name = r#"<p:nvSpPr><p:cNvPr id="9" name="Rate"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>"#;
    let at = r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#;
    let math = r#"<a14:m><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f></m:oMath></a14:m>"#;
    let shape = format!(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main"><mc:Choice Requires="a14"><p:sp>{name}<p:spPr>{at}<a:noFill/></p:spPr><p:txBody><a:bodyPr/><a:p>{math}</a:p></p:txBody></p:sp></mc:Choice><mc:Fallback><p:sp>{name}<p:spPr>{at}<a:blipFill><a:blip r:embed="rId90"/><a:stretch><a:fillRect l="-10000"/></a:stretch></a:blipFill></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t> </a:t></a:r></a:p></p:txBody></p:sp></mc:Fallback></mc:AlternateContent>"#
    );
    let shape = if grouped {
        format!(r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="8" name="G"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shape}</p:grpSp>"#)
    } else {
        shape
    };
    rewrite(
        &export(&deck()),
        |name, data| {
            let s = String::from_utf8_lossy(data);
            Some(match name {
                "ppt/slides/slide1.xml" => s.replace("</p:spTree>", &format!("{shape}</p:spTree>")).into_bytes(),
                "ppt/slides/_rels/slide1.xml.rels" => s
                    .replace(
                        "</Relationships>",
                        &format!(r#"<Relationship Id="rId90" Type="{OFF}/image" Target="../media/eq.png"/></Relationships>"#),
                    )
                    .into_bytes(),
                "[Content_Types].xml" => s.replacen("<Override", r#"<Default Extension="png" ContentType="image/png"/><Override"#, 1).into_bytes(),
                _ => data.to_vec(),
            })
        },
        &[("ppt/media/eq.png", PNG)],
    )
}

fn find<'a>(shapes: &'a [Shape], name: &str) -> &'a Shape {
    let mut found = None;
    craft_pptx::walk(shapes, &mut |s, _| {
        if s.name == name {
            found = Some(s);
        }
    });
    found.unwrap()
}

#[test]
fn an_equation_comes_with_the_picture_of_it() {
    for grouped in [false, true] {
        let p = import(&pptx(grouped));
        let s = find(&p.slides[0].shapes, "Rate");
        assert!(!matches!(s.fill, Some(Fill::Picture(_))), "the shape itself has no picture");
        let d = s.drawing.as_ref().expect("a picture of it");
        let Some(Fill::Picture(f)) = &d.fill else { panic!("a picture fill") };
        let m = p.media.iter().find(|m| m.id == f.media).unwrap();
        assert_eq!(m.data.as_slice(), PNG.as_bytes());
        // It is up to date: what it shows is what the shape has.
        assert!(s.text.is_some());
        assert_eq!((&d.text, d.xfrm), (&s.text, s.xfrm));
    }
}

#[test]
fn a_save_keeps_the_picture_while_it_is_up_to_date() {
    let first = import(&pptx(false));
    let saved = export(&first);
    let xml = part(&saved, "ppt/slides/slide1.xml");
    let (choice, fallback) = xml.split_once("<mc:Fallback>").unwrap();
    assert!(choice.contains("<m:num>") && !choice.contains("<a:blip "), "{choice}");
    assert!(fallback.contains("<a:blip ") && !fallback.contains("<a:t>ab</a:t>"), "{fallback}");
    assert!(!xml.contains("equationPicture"), "{xml}");
    let again = import(&saved);
    assert!(find(&again.slides[0].shapes, "Rate").equation_picture().is_some(), "and once more");

    let mut edited = first;
    let slide = std::sync::Arc::make_mut(&mut edited.slides[0]);
    let s = slide.shapes.iter_mut().find(|s| s.name == "Rate").unwrap();
    s.text.as_mut().unwrap().paragraphs[0].runs.push(craft_pptx::Run::new("!"));
    let xml = part(&export(&edited), "ppt/slides/slide1.xml");
    let (_, fallback) = xml.split_once("<mc:Fallback>").unwrap();
    assert!(!fallback.contains("<a:blip ") && fallback.contains("!"), "{fallback}");
}
