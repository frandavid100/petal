//! What the model does not use of a file, and a save has to write back all the same.

use super::common;

use common::{deck, export, import, part, rewrite};
use craft_pptx::ShapeKind;

const NS: &str = r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const XFRM: &str = r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm>"#;
const SLIDE: &str = "ppt/slides/slide1.xml";
const LAYOUT: &str = "ppt/slideLayouts/slideLayout1.xml";
const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";

/// A two-slide deck with each `(part, from, to)` replaced once.
fn changed(edits: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut p = deck();
    common::add_slide(&mut p);
    rewrite(
        &export(&p),
        |name, data| {
            let mut s = String::from_utf8_lossy(data).into_owned();
            for (_, from, to) in edits.iter().filter(|(part, ..)| *part == name) {
                assert!(s.contains(from), "no {from} in {name}: {s}");
                s = s.replacen(from, to, 1);
            }
            Some(s.into_bytes())
        },
        &[],
    )
}

fn shape(id: u32, locks: &str, props: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Shape {id}">{props}</p:cNvPr><p:cNvSpPr>{locks}</p:cNvSpPr><p:nvPr/></p:nvSpPr><p:spPr>{XFRM}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:sp></p:spTree>"#
    )
}

/// A fade of shape `id`, as PowerPoint writes it.
fn fade(id: u32) -> String {
    format!(
        r#"<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst><p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst><p:par><p:cTn id="3" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="4" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="5" presetID="10" presetClass="entr" presetSubtype="0" fill="hold" nodeType="clickEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id="6" dur="1" fill="hold"/><p:tgtEl><p:spTgt spid="{id}"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val="visible"/></p:to></p:set><p:animEffect transition="in" filter="fade"><p:cBhvr><p:cTn id="7" dur="500"/><p:tgtEl><p:spTgt spid="{id}"/></p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#
    )
}

#[test]
fn a_layout_and_a_master_keep_their_animations_transition_and_header_settings() {
    let hf = r#"<p:hf sldNum="0" hdr="0"/>"#;
    let end = format!(r#"<p:transition spd="slow"><p:push dir="u"/></p:transition>{}{hf}"#, fade(77));
    let shown = shape(77, "", "");
    let pptx = changed(&[
        (LAYOUT, "</p:spTree>", &shown),
        (LAYOUT, "</p:sldLayout>", &format!("{end}</p:sldLayout>")),
        (MASTER, "</p:spTree>", &shown),
        (MASTER, "<p:txStyles>", &format!("{end}<p:txStyles>")),
    ]);
    let mut out = pptx;
    for _ in 0..2 {
        out = export(&import(&out));
        for name in [LAYOUT, MASTER] {
            let xml = part(&out, name);
            assert!(xml.contains("p:push") && xml.contains("<p:hf"), "{name}: {xml}");
            let id = xml.split(r#"name="Shape 77""#).next().unwrap().rsplit(r#"id=""#).next().unwrap().trim_end_matches(['"', ' ']);
            assert!(xml.contains(r#"filter="fade""#) && xml.contains(&format!(r#"spid="{id}""#)), "{name}: the effect lost shape {id}: {xml}");
        }
    }
}

#[test]
fn locks_that_are_not_lock_stay() {
    let p = import(&changed(&[(SLIDE, "</p:spTree>", &shape(9, r#"<a:spLocks noChangeAspect="1" noTextEdit="1"/>"#, ""))]));
    assert!(!p.slides[0].shapes[0].locked);
    let xml = part(&export(&p), SLIDE);
    assert!(xml.contains("noChangeAspect") && xml.contains("noTextEdit") && !xml.contains("noMove"), "{xml}");
}

#[test]
fn the_settings_of_the_presentation_stay() {
    let name = "ppt/presentation.xml";
    let out = export(&import(&changed(&[(name, "<p:presentation ", r#"<p:presentation autoCompressPictures="0" removePersonalInfoOnSave="1" "#)])));
    let xml = part(&out, name);
    assert!(xml.contains(r#"autoCompressPictures="0""#) && xml.contains(r#"removePersonalInfoOnSave="1""#), "{xml}");
}

#[test]
fn a_theme_that_names_no_font_gains_none() {
    let name = "ppt/theme/theme1.xml";
    let xml = part(&export(&deck()), name);
    let latin = &xml[xml.find("<a:latin").unwrap()..];
    let latin = &latin[..=latin.find('>').unwrap()];
    let out = export(&import(&changed(&[(name, latin, r#"<a:latin typeface=""/>"#)])));
    assert!(part(&out, name).contains(r#"<a:majorFont><a:latin typeface=""/>"#));
}

/// Links that start a macro or another presentation, which nothing here runs.
#[test]
fn links_we_do_not_follow_stay() {
    let rels = "ppt/slides/_rels/slide1.xml.rels";
    let link = |a: &str, id: &str| format!(r#"<a:hlinkClick {NS} r:id="{id}" action="ppaction://{a}"/>"#);
    let out = export(&import(&changed(&[
        (SLIDE, "</p:spTree>", &shape(9, "", &link("macro?name=Next", ""))),
        (SLIDE, "</p:spTree>", &shape(10, "", &link("hlinkpres?slideindex=2", "rIdOther"))),
        (
            rels,
            "</Relationships>",
            r#"<Relationship Id="rIdOther" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="other.pptx" TargetMode="External"/></Relationships>"#,
        ),
    ])));
    let xml = part(&out, SLIDE);
    assert!(xml.contains("ppaction://macro?name=Next") && xml.contains("ppaction://hlinkpres?slideindex=2"), "{xml}");
    assert!(part(&out, rels).contains("other.pptx"));
}

/// A slide zoom: kept with its picture, and its link follows the slide it shows.
#[test]
fn a_slide_zoom_stays_with_its_slide() {
    let rels = "ppt/slides/_rels/slide1.xml.rels";
    let zoom = format!(
        r#"<mc:AlternateContent {NS} xmlns:pslz="http://schemas.microsoft.com/office/powerpoint/2016/slidezoom"><mc:Choice Requires="pslz"><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="4" name="Slide Zoom 3"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/powerpoint/2016/slidezoom"><pslz:sldZm><pslz:sldZmObj sldId="257" cId="1"><pslz:zmPr transitionDur="1000"/></pslz:sldZmObj></pslz:sldZm></a:graphicData></a:graphic></p:graphicFrame></mc:Choice><mc:Fallback><p:pic><p:nvPicPr><p:cNvPr id="4" name="Slide Zoom 3"><a:hlinkClick r:id="rIdSlide" action="ppaction://hlinksldjump"/></p:cNvPr><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rIdPic"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{XFRM}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic></mc:Fallback></mc:AlternateContent></p:spTree>"#
    );
    let base = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let p = import(&changed(&[
        (SLIDE, "</p:spTree>", &zoom),
        (
            rels,
            "</Relationships>",
            &format!(
                r#"<Relationship Id="rIdSlide" Type="{base}/slide" Target="slide2.xml"/><Relationship Id="rIdPic" Type="{base}/image" Target="../theme/theme1.xml"/></Relationships>"#
            ),
        ),
    ]));
    assert!(matches!(&p.slides[0].shapes[0].kind, ShapeKind::Opaque { .. }), "{:?}", p.slides[0].shapes[0].kind);
    let out = export(&p);
    assert!(part(&out, SLIDE).contains("sldZmObj"));
    assert!(part(&out, rels).contains("slide2.xml"));
}

/// A picture PowerPoint sharpened or cut out of its background keeps the original and what was done,
/// until another picture takes its place.
#[test]
fn a_corrected_picture_keeps_its_original() {
    let effects = r#"<a14:imgEffect><a14:backgroundRemoval t="10" b="90" l="0" r="100"><a14:foregroundMark x1="1" y1="2" x2="3" y2="4"/></a14:backgroundRemoval></a14:imgEffect><a14:imgEffect><a14:artisticBlur radius="7"/></a14:imgEffect>"#;
    let pic = format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="70" name="Cut out"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId71"><a:extLst><a:ext uri="{{BEBA8EAE-BF5A-486C-A8C5-ECC9F3942E4B}}"><a14:imgProps xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main"><a14:imgLayer r:embed="rId72">{effects}</a14:imgLayer></a14:imgProps></a:ext></a:extLst></a:blip><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{XFRM}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic></p:spTree>"#
    );
    let photo = "http://schemas.microsoft.com/office/2007/relationships/hdphoto";
    let rels = format!(
        r#"<Relationship Id="rId71" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/made.png"/><Relationship Id="rId72" Type="{photo}" Target="../media/hdphoto1.wdp"/></Relationships>"#
    );
    let types = r#"<Default Extension="wdp" ContentType="image/vnd.ms-photo"/><Default Extension="png" ContentType="image/png"/></Types>"#;
    let rels_part = "ppt/slides/_rels/slide1.xml.rels";
    let pptx = changed(&[(SLIDE, "</p:spTree>", &pic), (rels_part, "</Relationships>", &rels), ("[Content_Types].xml", "</Types>", types)]);
    let pptx = rewrite(&pptx, |_, data| Some(data.to_vec()), &[("ppt/media/made.png", "made"), ("ppt/media/hdphoto1.wdp", "original")]);
    let mut p = import(&pptx);
    let saved = export(&import(&export(&p)));
    assert!(part(&saved, SLIDE).contains(effects), "{}", part(&saved, SLIDE));
    assert!(part(&saved, rels_part).contains(photo));
    // Another prefix for the same namespace.
    let other = rewrite(
        &pptx,
        |_, data| Some(String::from_utf8(data.to_vec()).map_or(data.to_vec(), |s| s.replace("a14:", "fx:").replace(":a14=", ":fx=").into_bytes())),
        &[],
    );
    let xml = part(&export(&import(&other)), SLIDE);
    assert!(xml.contains("<fx:artisticBlur radius=\"7\"/>"), "{xml}");

    let other = p.media.iter().find(|m| m.name.ends_with(".wdp")).unwrap().id;
    let slide = std::sync::Arc::make_mut(&mut p.slides[0]);
    let Some(ShapeKind::Picture { fill }) = slide.shapes.iter_mut().find(|s| s.name == "Cut out").map(|s| &mut s.kind) else { panic!("a picture") };
    (fill.media, fill.artistic) = (other, None);
    assert!(!part(&export(&p), SLIDE).contains("imgEffect"));
}

/// PowerPoint for Mac has some pictures twice: in PDF, for itself, and in PNG, for the others.
#[test]
fn a_picture_keeps_the_pdf_of_powerpoint_for_mac() {
    let fill = |rel: &str| format!(r#"<p:blipFill><a:blip r:embed="{rel}"/><a:srcRect l="10000"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>"#);
    let pic = format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="70" name="Pasted"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:ma="http://schemas.microsoft.com/office/mac/drawingml/2008/main" Requires="ma">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent><p:spPr>{XFRM}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic></p:spTree>"#,
        fill("rId71"),
        fill("rId72")
    );
    let image = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    let rels = format!(
        r#"<Relationship Id="rId71" Type="{image}" Target="../media/image71.pdf"/><Relationship Id="rId72" Type="{image}" Target="../media/image72.png"/></Relationships>"#
    );
    let types = r#"<Default Extension="pdf" ContentType="application/pdf"/><Default Extension="png" ContentType="image/png"/></Types>"#;
    let rels_part = "ppt/slides/_rels/slide1.xml.rels";
    let pptx = changed(&[(SLIDE, "</p:spTree>", &pic), (rels_part, "</Relationships>", &rels), ("[Content_Types].xml", "</Types>", types)]);
    let pptx = rewrite(&pptx, |_, data| Some(data.to_vec()), &[("ppt/media/image71.pdf", "%PDF"), ("ppt/media/image72.png", "png")]);
    let mut p = import(&export(&import(&pptx)));
    let fill_of = |p: &mut craft_pptx::Presentation| {
        let slide = std::sync::Arc::make_mut(&mut p.slides[0]);
        let Some(ShapeKind::Picture { fill }) = slide.shapes.iter().find(|s| s.name == "Pasted").map(|s| s.kind.clone()) else { panic!("a picture") };
        fill
    };
    let fill = fill_of(&mut p);
    let copy = fill.pdf.unwrap();
    assert_eq!((copy.of, fill.crop[0]), (fill.media, 0.1));
    assert_eq!(&p.media(fill.media).unwrap().data[..], b"png");
    assert_eq!(&p.media(copy.pdf).unwrap().data[..], b"%PDF");
    let saved = export(&p);
    assert!(part(&saved, rels_part).contains(".pdf\""), "{}", part(&saved, rels_part));
    assert!(part(&saved, "[Content_Types].xml").contains("application/pdf"));
    let xml = part(&saved, SLIDE);
    assert_eq!(xml.matches(r#"<a:srcRect l="10000""#).count(), 2, "{xml}");

    // With another picture in its place, it is no longer a copy.
    let slide = std::sync::Arc::make_mut(&mut p.slides[0]);
    let Some(ShapeKind::Picture { fill }) = slide.shapes.iter_mut().find(|s| s.name == "Pasted").map(|s| &mut s.kind) else { panic!("a picture") };
    fill.media = copy.pdf;
    assert!(!part(&export(&p), SLIDE).contains("drawingml/2008/main"));
}

/// What tells each object and each slide apart is kept.
#[test]
fn objects_and_slides_keep_their_creation_id() {
    let guid = "{0D7E4C1A-5B2F-4B6E-9C3D-1F2A3B4C5D6E}";
    let shape = format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="70" name="Known"><a:extLst><a:ext uri="{{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}}"><a16:creationId xmlns:a16="http://schemas.microsoft.com/office/drawing/2014/main" id="{guid}"/></a:ext></a:extLst></p:cNvPr><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{XFRM}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:sp></p:spTree><p:extLst><p:ext uri="{{BB962C8B-B14F-4D97-AF65-F5344CB8AC3E}}"><p14:creationId xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" val="3141592653"/></p:ext></p:extLst>"#
    );
    let mut p = import(&export(&import(&changed(&[(SLIDE, "</p:spTree>", &shape)]))));
    let count = |p: &craft_pptx::Presentation, what: &str| {
        let saved = export(p);
        (1..=p.slides.len()).map(|n| part(&saved, &format!("ppt/slides/slide{n}.xml")).matches(what).count()).collect::<Vec<_>>()
    };
    p.slides.truncate(1);
    assert_eq!((count(&p, guid), count(&p, "val=\"3141592653\"")), (vec![1], vec![1]));
    let saved = part(&export(&p), SLIDE);
    assert!(saved.find("3141592653") < saved.find("</p:cSld>"), "{saved}");
}

/// Colours a slide or a layout has instead of its theme's.
#[test]
fn a_slide_keeps_its_own_theme_colours() {
    let map = r#"<p:clrMapOvr><a:overrideClrMapping bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:clrMapOvr>"#;
    let from = "<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>";
    let rel = |n: u32| {
        format!(
            r#"<Relationship Id="rId80" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/themeOverride" Target="../theme/themeOverride{n}.xml"/></Relationships>"#
        )
    };
    let colours = |accent: &str| {
        format!(
            r#"<a:themeOverride xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:clrScheme name="Own"><a:accent1><a:srgbClr val="{accent}"/></a:accent1><a:accent2><a:srgbClr val="FFFFFF"><a:shade val="0"/></a:srgbClr></a:accent2><a:accent3><a:srgbClr val="123456"><a:alpha val="50196"/></a:srgbClr></a:accent3></a:clrScheme></a:themeOverride>"#
        )
    };
    let pptx = changed(&[
        (SLIDE, from, map),
        (LAYOUT, from, map),
        ("ppt/slides/_rels/slide1.xml.rels", "</Relationships>", &rel(1)),
        ("ppt/slideLayouts/_rels/slideLayout1.xml.rels", "</Relationships>", &rel(2)),
    ]);
    let (one, two) = (colours("123456"), colours("654321"));
    let pptx = rewrite(&pptx, |_, data| Some(data.to_vec()), &[("ppt/theme/themeOverride1.xml", &one), ("ppt/theme/themeOverride2.xml", &two)]);
    for p in [import(&pptx), import(&export(&import(&pptx)))] {
        let accent = |c: &Option<craft_drawingml::color::ColorScheme>| c.as_ref().map(|c| c.get(craft_drawingml::color::SchemeSlot::Accent1).hex());
        assert_eq!(accent(&p.slides[0].theme_colors).as_deref(), Some("123456"));
        assert_eq!(accent(&p.masters[0].layouts[0].theme_colors).as_deref(), Some("654321"));
        assert_eq!(p.slides[1].theme_colors, None);
        // A colour changed by others is the colour that gives.
        let own = p.slides[0].theme_colors.as_ref().unwrap();
        let slot = |s| own.get(s);
        assert_eq!(slot(craft_drawingml::color::SchemeSlot::Accent2).hex(), "000000");
        assert_eq!(slot(craft_drawingml::color::SchemeSlot::Accent3).a, 128);
    }
}

/// Any number of slides can point at one part: what they copy from it has a limit.
#[test]
fn the_colours_of_all_the_slides_have_one_limit() {
    let mut p = deck();
    for _ in 0..299 {
        common::add_slide(&mut p);
    }
    let over = format!(
        r#"<a:themeOverride xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:clrScheme name="{}"/></a:themeOverride>"#,
        "x".repeat(250 << 10)
    );
    let rel = r#"<Relationship Id="rId80" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/themeOverride" Target="../theme/themeOverride1.xml"/></Relationships>"#;
    let pptx = rewrite(
        &export(&p),
        |name, data| {
            let slide = name.starts_with("ppt/slides/_rels/");
            Some(if slide { String::from_utf8_lossy(data).replace("</Relationships>", rel).into_bytes() } else { data.to_vec() })
        },
        &[("ppt/theme/themeOverride1.xml", &over)],
    );
    let p = import(&pptx);
    let own = p.slides.iter().filter(|s| s.theme_colors.is_some()).count();
    assert_eq!(p.slides.len(), 300);
    assert!((200..300).contains(&own), "{own}");
}

/// An attribute of an extension is not a setting, though its name without the prefix is that of one.
#[test]
fn an_extension_attribute_is_not_a_setting() {
    let name = "ppt/presentation.xml";
    let p = import(&changed(&[(name, "<p:presentation ", r#"<p:presentation xmlns:x="urn:x" x:rtl="1" "#)]));
    assert!(p.settings.is_empty(), "{:?}", p.settings);
}
