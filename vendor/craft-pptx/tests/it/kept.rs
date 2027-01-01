//! What a save must not lose: the parts behind diagrams, linked objects, charts and system colours.

use super::common;

use common::{bytes_of, deck, export, import, part, rewrite};
use craft_pptx::{Presentation, Shape, ShapeId, ShapeKind, Xfrm};

const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const OFF: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn rel(id: &str, kind: &str, target: &str, external: bool) -> String {
    let mode = if external { r#" TargetMode="External""# } else { "" };
    format!(r#"<Relationship Id="{id}" Type="{OFF}/{kind}" Target="{target}"{mode}/>"#)
}

/// A one-slide deck with `frame` on the slide, `rels` added to it and the `extra` parts.
fn with_frame(frame: &str, rels: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let base = export(&deck());
    rewrite(
        &base,
        |name, data| {
            let s = String::from_utf8_lossy(data);
            Some(match name {
                "ppt/slides/slide1.xml" => s.replace("</p:spTree>", &format!("{frame}</p:spTree>")).into_bytes(),
                "ppt/slides/_rels/slide1.xml.rels" => s.replace("</Relationships>", &format!("{rels}</Relationships>")).into_bytes(),
                "[Content_Types].xml" => s
                    .replacen(
                        "<Override",
                        r#"<Default Extension="png" ContentType="image/png"/><Default Extension="xlsx" ContentType="application/x-xlsx"/><Override"#,
                        1,
                    )
                    .into_bytes(),
                _ => data.to_vec(),
            })
        },
        extra,
    )
}

fn frame(uri: &str, inner: &str) -> String {
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="Object"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></p:xfrm><a:graphic><a:graphicData uri="{uri}">{inner}</a:graphicData></a:graphic></p:graphicFrame>"#
    )
}

fn rels_of(pptx: &[u8], name: &str) -> craft_opc::Rels {
    craft_opc::Package::open(pptx, &craft_pptx::LIMITS).unwrap().rels(name)
}

/// A diagram with no saved drawing is drawn from its data, whose pictures are parts of its own.
#[test]
fn a_diagram_without_a_drawing_keeps_its_pictures_and_links() {
    let ids = frame(DGM, &format!(r#"<dgm:relIds xmlns:dgm="{DGM}" r:dm="rId90" r:lo="rId91" r:qs="rId92" r:cs="rId93"/>"#));
    let rels = [
        ("rId90", "diagramData", "data1"),
        ("rId91", "diagramLayout", "layout1"),
        ("rId92", "diagramQuickStyle", "quickStyle1"),
        ("rId93", "diagramColors", "colors1"),
    ]
    .map(|(id, k, t)| rel(id, k, &format!("../diagrams/{t}.xml"), false))
    .concat();
    let data = format!(
        r#"<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{OFF}"><dgm:ptLst><dgm:pt modelId="1"><dgm:spPr><a:blipFill><a:blip r:embed="rId1"/></a:blipFill></dgm:spPr></dgm:pt></dgm:ptLst></dgm:dataModel>"#
    );
    let data_rels = format!(
        r#"<Relationships xmlns="{PKG}">{}{}</Relationships>"#,
        rel("rId1", "image", "../media/pic.png", false),
        rel("rId2", "hyperlink", "https://example.org/a?b=1&amp;c=2", true)
    );
    let pptx = with_frame(
        &ids,
        &rels,
        &[
            ("ppt/diagrams/data1.xml", &data),
            ("ppt/diagrams/_rels/data1.xml.rels", &data_rels),
            ("ppt/diagrams/layout1.xml", "<layout/>"),
            ("ppt/diagrams/quickStyle1.xml", "<style/>"),
            ("ppt/diagrams/colors1.xml", "<colors/>"),
            ("ppt/media/pic.png", "the picture"),
        ],
    );
    // Twice: what is written must read back the same way.
    let mut out = pptx;
    for _ in 0..2 {
        out = export(&import(&out));
        assert!(part(&out, "ppt/slides/slide1.xml").contains("relIds"));
        let slide = rels_of(&out, "ppt/slides/slide1.xml");
        let data = slide.list.iter().find(|r| r.kind() == "diagramData").expect("the diagram's data").target.clone();
        let own = rels_of(&out, &data);
        let pic = own.by_id("rId1").expect("the picture's relationship");
        assert_eq!(bytes_of(&out, &pic.target), b"the picture");
        let link = own.by_id("rId2").unwrap();
        assert!(link.external);
        assert_eq!(link.target_raw, "https://example.org/a?b=1&c=2");
    }
}

#[test]
fn a_linked_object_stays_linked() {
    let ole = frame(
        "http://schemas.openxmlformats.org/presentationml/2006/ole",
        r#"<p:oleObj name="Sheet" r:id="rId90" imgW="1" imgH="1" progId="Excel.Sheet.12"><p:link updateAutomatic="1"/><p:pic><p:nvPicPr><p:cNvPr id="0" name=""/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId91"/></p:blipFill><p:spPr/></p:pic></p:oleObj>"#,
    );
    let rels = rel("rId90", "oleObject", "file:///C:/data/book.xlsx", true) + &rel("rId91", "image", "../media/pic.png", false);
    let out = export(&import(&with_frame(&ole, &rels, &[("ppt/media/pic.png", "the picture")])));
    assert!(part(&out, "ppt/slides/slide1.xml").contains("p:link"));
    let slide = rels_of(&out, "ppt/slides/slide1.xml");
    let link = slide.list.iter().find(|r| r.kind() == "oleObject").expect("the link");
    assert!(link.external);
    assert_eq!(link.target_raw, "file:///C:/data/book.xlsx");
}

const CHART: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><c:clrMapOvr bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:tx><c:strRef><c:f>Data!$C$4</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>Sales</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:f>Data!$B$5:$B$6</c:f><c:strCache><c:ptCount val="2"/><c:pt idx="0"><c:v>North</c:v></c:pt><c:pt idx="1"><c:v>South</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Data!$C$5:$C$6</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>1</c:v></c:pt><c:pt idx="1"><c:v>2</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:crossAx val="1"/></c:valAx></c:plotArea></c:chart><c:externalData r:id="rId7"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#;

fn chart_deck() -> Presentation {
    let f = frame(
        "http://schemas.openxmlformats.org/drawingml/2006/chart",
        r#"<c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId90"/>"#,
    );
    let rels = format!(
        r#"<Relationships xmlns="{PKG}">{}{}</Relationships>"#,
        rel("rId7", "package", "../embeddings/book.xlsx", false),
        rel("rId8", "themeOverride", "../theme/themeOverride1.xml", false) + &rel("rId9", "hyperlink", "file:///C:/Children's%20data.xlsx", true)
    );
    import(&with_frame(
        &f,
        &rel("rId90", "chart", "../charts/chart1.xml", false),
        &[
            ("ppt/charts/chart1.xml", CHART),
            ("ppt/charts/_rels/chart1.xml.rels", &rels),
            ("ppt/embeddings/book.xlsx", "the workbook"),
            ("ppt/theme/themeOverride1.xml", "<a:themeOverride/>"),
        ],
    ))
}

fn edit(p: &mut Presentation, f: impl FnOnce(&mut craft_pptx::Chart)) {
    let slide = std::sync::Arc::make_mut(&mut p.slides[0]);
    let ShapeKind::Chart(c) = &mut slide.shapes[0].kind else { panic!("no chart") };
    f(c);
}

/// The chart part, and what its relationship of `kind` points at.
fn behind(out: &[u8], kind: &str) -> Vec<u8> {
    let rels = rels_of(out, "ppt/charts/chart1.xml");
    let r = rels.list.iter().find(|r| r.kind() == kind).unwrap_or_else(|| panic!("no {kind}"));
    bytes_of(out, &r.target)
}

#[test]
fn an_unchanged_chart_keeps_its_own_theme() {
    let out = export(&chart_deck());
    assert_eq!(behind(&out, "themeOverride"), b"<a:themeOverride/>");
    assert_eq!(behind(&out, "package"), b"the workbook");
    let rels = rels_of(&out, "ppt/charts/chart1.xml");
    assert!(rels.list.iter().any(|r| r.external && r.target_raw.contains("Children's")), "a link with an apostrophe");
    // And finds it again on the next save.
    assert_eq!(behind(&export(&import(&out)), "themeOverride"), b"<a:themeOverride/>");
}

#[test]
fn a_new_title_keeps_the_workbook_its_ranges_and_the_colours() {
    let mut p = chart_deck();
    edit(&mut p, |c| c.title = Some("New".into()));
    let out = export(&p);
    let xml = part(&out, "ppt/charts/chart1.xml");
    assert!(xml.contains("New") && xml.contains("Data!$C$5:$C$6") && xml.contains("Data!$B$5:$B$6"), "{xml}");
    assert!(xml.contains("clrMapOvr") && xml.contains("externalData"), "{xml}");
    assert_eq!(behind(&out, "package"), b"the workbook");
    assert_eq!(behind(&out, "themeOverride"), b"<a:themeOverride/>");
}

#[test]
fn new_numbers_get_a_workbook_that_holds_them() {
    let mut p = chart_deck();
    edit(&mut p, |c| c.series[0].values[1] = Some(37.5));
    let out = export(&p);
    let xml = part(&out, "ppt/charts/chart1.xml");
    assert!(xml.contains("Sheet1!$B$2:$B$3") && !xml.contains("Data!"), "{xml}");
    let book = behind(&out, "package");
    let sheet = part(&book, "xl/worksheets/sheet1.xml");
    for cell in [r#"r="B1" t="inlineStr"><is><t xml:space="preserve">Sales"#, r#"<c r="B3" s="0"><v>37.5</v>"#, "South"] {
        assert!(sheet.contains(cell), "{cell} not in {sheet}");
    }
    assert_eq!(craft_opc::Package::open(&out, &craft_pptx::LIMITS).unwrap().names().filter(|n| n.contains("embeddings")).count(), 1);
    // The next save finds the chart as it left it.
    let again = export(&import(&out));
    assert_eq!(behind(&again, "package"), book);
}

/// The application may forget the part the chart was read from when it edits it.
#[test]
fn a_chart_edited_without_its_original_part_keeps_its_colours_and_editable_data() {
    let mut p = chart_deck();
    edit(&mut p, |c| {
        c.title = Some("New".into());
        c.raw = None;
    });
    let out = export(&p);
    let xml = part(&out, "ppt/charts/chart1.xml");
    assert!(xml.contains("clrMapOvr") && xml.contains("Sheet1!$B$2:$B$3"), "{xml}");
    assert_eq!(behind(&out, "themeOverride"), b"<a:themeOverride/>");
    assert!(part(&behind(&out, "package"), "xl/worksheets/sheet1.xml").contains("North"));
}

/// Bubble series have columns of their own for x, y and size, so none overwrites another's.
#[test]
fn a_new_bubble_chart_gets_a_workbook_with_a_column_per_vector() {
    let mut p = deck();
    let mut c = craft_pptx::Chart::sample(craft_pptx::chart::ChartType::Bubble);
    c.series.truncate(1);
    c.series.push(c.series[0].clone());
    let s = Shape {
        id: ShapeId(p.alloc_id().unwrap()),
        xfrm: Some(Xfrm::new(0.0, 0.0, 200.0, 100.0)),
        kind: ShapeKind::Chart(Box::new(c)),
        ..Default::default()
    };
    std::sync::Arc::make_mut(&mut p.slides[0]).shapes.push(s);
    let out = export(&p);
    let xml = part(&out, "ppt/charts/chart1.xml");
    for f in ["$A$2", "$B$2", "$C$2", "$D$2", "$E$2", "$F$2"] {
        assert_eq!(xml.matches(&format!("Sheet1!{f}")).count(), 1, "{f} in {xml}");
    }
    behind(&out, "package");
}

/// `lastClr` is the colour on the computer that saved the file, not the one the slide shows.
#[test]
fn a_window_background_is_white_whatever_the_last_computer_had() {
    let base = export(&deck());
    let theme = part(&base, "ppt/theme/theme1.xml");
    let i = theme.find("<a:lt1>").unwrap();
    let j = theme.find("</a:lt1>").unwrap();
    let theme = format!(r#"{}<a:lt1><a:sysClr val="window" lastClr="B3FFFF"/>{}"#, &theme[..i], &theme[j..]);
    let pptx = rewrite(&base, |n, d| Some(if n == "ppt/theme/theme1.xml" { theme.clone().into_bytes() } else { d.to_vec() }), &[]);
    let mut p = import(&pptx);
    let m = std::sync::Arc::make_mut(&mut p.masters[0]);
    assert_eq!(m.theme.colors.get(craft_pptx::SchemeSlot::Lt1).hex(), "FFFFFF");
    // An application that has no place for system colours.
    m.theme.sys_colors.clear();
    let xml = part(&export(&p), "ppt/theme/theme1.xml");
    assert!(xml.contains(r#"<a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>"#) && !xml.contains("craftSysClr"), "{xml}");
}

/// LibreOffice reads the charts of Office 2007 by other defaults, and tells them by these two.
#[test]
fn a_file_of_office_2007_still_says_so_and_later_ones_do_not() {
    let saved = |version: &str| {
        let pptx = rewrite(
            &export(&deck()),
            |n, d| {
                Some(if n == "docProps/app.xml" {
                    format!(r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Microsoft Office PowerPoint</Application><AppVersion>{version}</AppVersion></Properties>"#).into_bytes()
                } else {
                    d.to_vec()
                })
            },
            &[],
        );
        part(&export(&import(&export(&import(&pptx)))), "docProps/app.xml")
    };
    let old = saved("12.0000");
    assert!(old.contains("<Application>Microsoft Office PowerPoint</Application>") && old.contains("<AppVersion>12.0000</AppVersion>"), "{old}");
    let new = saved("16.0000");
    assert!(!new.contains("Microsoft") && !new.contains("AppVersion"), "{new}");
}

/// An object kept as it came still goes where it is moved to.
#[test]
fn a_kept_object_is_saved_where_it_was_moved() {
    let place = r#"<a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/>"#;
    // The same, with a prefix that only these elements declare.
    let odd = r#"<q:off xmlns:q="http://schemas.openxmlformats.org/drawingml/2006/main" x="0" y="0"/><q:ext xmlns:q="http://schemas.openxmlformats.org/drawingml/2006/main" cx="1270000" cy="1270000"/>"#;
    let ole = format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="Object"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm>{odd}</p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/presentationml/2006/ole"><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:v="urn:schemas-microsoft-com:vml" Requires="v"><p:oleObj name="Sheet" r:id="rId90" imgW="1" imgH="1" progId="Excel.Sheet.12"><p:embed/></p:oleObj></mc:Choice><mc:Fallback><p:oleObj name="Sheet" r:id="rId90" imgW="1" imgH="1" progId="Excel.Sheet.12"><p:embed/><p:pic><p:nvPicPr><p:cNvPr id="0" name=""/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId91"/></p:blipFill><p:spPr><a:xfrm>{place}</a:xfrm></p:spPr></p:pic></p:oleObj></mc:Fallback></mc:AlternateContent></a:graphicData></a:graphic></p:graphicFrame>"#
    );
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels = format!(
        r#"<Relationship Id="rId90" Type="{REL}/package" Target="../embeddings/book.xlsx"/><Relationship Id="rId91" Type="{REL}/image" Target="../media/pic.png"/></Relationships>"#
    );
    let types = r#"<Default Extension="png" ContentType="image/png"/><Default Extension="xlsx" ContentType="application/x-xlsx"/><Override"#;
    let src = common::rewrite(
        &common::export(&deck()),
        |name, data| {
            let s = String::from_utf8_lossy(data);
            Some(match name {
                "ppt/slides/slide1.xml" => s.replace("</p:spTree>", &format!("{ole}</p:spTree>")).into_bytes(),
                "ppt/slides/_rels/slide1.xml.rels" => s.replace("</Relationships>", &rels).into_bytes(),
                "[Content_Types].xml" => s.replacen("<Override", types, 1).into_bytes(),
                _ => data.to_vec(),
            })
        },
        &[("ppt/embeddings/book.xlsx", "the workbook"), ("ppt/media/pic.png", "the picture")],
    );
    let mut p = common::import(&src);
    let xml = part(&common::export(&p), "ppt/slides/slide1.xml");
    assert_eq!((xml.matches(place).count(), xml.matches(odd).count()), (1, 1), "unmoved, untouched: {xml}");

    let s = &mut std::sync::Arc::make_mut(&mut p.slides[0]).shapes[0];
    s.xfrm = Some(Xfrm { rot: 90.0, ..Xfrm::new(10.0, 20.0, 200.0, 50.0) });
    s.name = "Sales".into();
    s.descr = "The \"figures\"".into();
    let moved = s.clone();
    let out = common::export(&p);
    let xml = part(&out, "ppt/slides/slide1.xml");
    common::assert_prefixes_bound("the slide", xml.as_bytes());
    for place in [r#"x="127000" y="254000"/>"#, r#"cx="2540000" cy="635000"/>"#] {
        assert_eq!(xml.matches(place).count(), 2, "the frame and its picture: {xml}");
    }
    let back = &common::import(&out).slides[0].shapes[0];
    assert!(matches!(back.kind, ShapeKind::Opaque { .. }));
    assert_eq!((&back.name, &back.descr, back.xfrm), (&moved.name, &moved.descr, moved.xfrm));
}

/// A diagram is shown by its drawing, but an app lays it out again from its data when it is edited.
#[test]
fn a_diagram_with_a_drawing_keeps_its_data() {
    const DSP: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";
    let ids = frame(DGM, &format!(r#"<dgm:relIds xmlns:dgm="{DGM}" r:dm="rId90" r:lo="rId91" r:qs="rId92" r:cs="rId93"/>"#));
    let rels = [
        ("rId90", "diagramData", "data1"),
        ("rId91", "diagramLayout", "layout1"),
        ("rId92", "diagramQuickStyle", "quickStyle1"),
        ("rId93", "diagramColors", "colors1"),
        ("rId94", "diagramDrawing", "drawing1"),
    ]
    .map(|(id, k, t)| rel(id, k, &format!("../diagrams/{t}.xml"), false))
    .concat();
    let points = r#"<dgm:ptLst><dgm:pt modelId="1" type="doc"/><dgm:pt modelId="2"><dgm:prSet custScaleX="150"/><dgm:t><a:bodyPr/><a:p><a:r><a:rPr lang="en" b="1" sz="900"><a:hlinkClick r:id="rId1"/></a:rPr><a:t>Plan</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:cxnLst><dgm:cxn modelId="3" srcId="1" destId="2" srcOrd="0"/></dgm:cxnLst>"#;
    let ns = format!(r#"xmlns:dgm="{DGM}" xmlns:dsp="{DSP}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{OFF}""#);
    let data = format!(
        r#"<dgm:dataModel {ns}>{points}<dgm:extLst><a:ext uri="{DSP}"><dsp:dataModelExt relId="rId94"/></a:ext></dgm:extLst></dgm:dataModel>"#
    );
    let drawing = format!(
        r#"<dsp:drawing {ns}><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/><dsp:sp modelId="4"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm><a:prstGeom prst="rect"/></dsp:spPr></dsp:sp></dsp:spTree></dsp:drawing>"#
    );
    let data_rels = format!(r#"<Relationships xmlns="{PKG}">{}</Relationships>"#, rel("rId1", "hyperlink", "https://example.org/", true));
    let pptx = with_frame(
        &ids,
        &rels,
        &[
            ("ppt/diagrams/data1.xml", &data),
            ("ppt/diagrams/_rels/data1.xml.rels", &data_rels),
            ("ppt/diagrams/layout1.xml", "<layout/>"),
            ("ppt/diagrams/quickStyle1.xml", "<style/>"),
            ("ppt/diagrams/colors1.xml", "<colors/>"),
            ("ppt/diagrams/drawing1.xml", &drawing),
        ],
    );
    // A copy of the slide has the same data and a drawing of its own.
    let mut p = import(&pptx);
    let mut copy = (*p.slides[0]).clone();
    copy.id = craft_pptx::SlideId(p.alloc_id().unwrap());
    p.slides.push(std::sync::Arc::new(copy));
    for p in [&p, &import(&export(&p))] {
        let out = export(p);
        let mut drawings = vec![];
        for slide in ["ppt/slides/slide1.xml", "ppt/slides/slide2.xml"] {
            let slide = rels_of(&out, slide);
            let data = slide.list.iter().find(|r| r.kind() == "diagramData").expect("the diagram's data").target.clone();
            let xml = part(&out, &data);
            assert!(xml.contains(points), "{xml}");
            assert_eq!(rels_of(&out, &data).by_id("rId1").expect("the link").target_raw, "https://example.org/");
            let of = xml.split("relId=\"").nth(1).and_then(|x| x.split('"').next()).expect("the link to the drawing");
            drawings.push(slide.by_id(of).filter(|r| r.kind() == "diagramDrawing").expect("its drawing").target.clone());
        }
        assert_ne!(drawings[0], drawings[1]);
    }
    // Another outline needs other data.
    let slide = std::sync::Arc::make_mut(&mut p.slides[0]);
    let d = slide.shapes.iter_mut().find_map(|s| s.diagram.as_mut()).expect("the diagram");
    d.data.clear();
    d.nodes[0].text = "Build".into();
    let back = import(&export(&p));
    let d = back.slides[0].shapes.iter().find_map(|s| s.diagram.as_ref()).expect("the diagram");
    assert_eq!(d.nodes[0].text, "Build");
}
