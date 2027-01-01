use super::*;

const NS: &str =
    r#"xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;

/// A row of boxes with an arrow between each two, and the children of a box inside it.
fn layout() -> String {
    let node = r#"<dgm:layoutNode name="box"><dgm:varLst><dgm:bulletEnabled val="1"/></dgm:varLst><dgm:alg type="tx"/><dgm:shape type="rect"/><dgm:presOf axis="desOrSelf" ptType="node"/></dgm:layoutNode>"#;
    let arrow = r#"<dgm:layoutNode name="arrow"><dgm:alg type="conn"/><dgm:shape type="conn"/><dgm:presOf axis="self"/></dgm:layoutNode>"#;
    format!(
        r#"<dgm:layoutDef {NS} uniqueId="urn:row"><dgm:layoutNode name="row"><dgm:alg type="lin"/><dgm:shape/><dgm:forEach axis="ch" ptType="node">{node}<dgm:forEach axis="followSib" ptType="sibTrans" cnt="1">{arrow}</dgm:forEach></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"#
    )
}

/// Two boxes, the first with a child, as they come from `text` (the `a:p` of the first).
fn data(text: &str) -> Vec<u8> {
    let pt = |id: &str, more: &str, t: &str| {
        format!(r#"<dgm:pt modelId="{id}"{more}><dgm:prSet/><dgm:spPr/><dgm:t><a:bodyPr/><a:lstStyle/>{t}</dgm:t></dgm:pt>"#)
    };
    let p = |t: &str| format!(r#"<a:p><a:r><a:rPr sz="1400"/><a:t>{t}</a:t></a:r></a:p>"#);
    let trans = |n: &str, kind: &str| pt(&format!("{kind}{n}"), &format!(r#" type="{kind}Trans" cxnId="c{n}""#), "<a:p/>");
    let points: String = ["a", "b", "a1"].iter().map(|n| trans(n, "par") + &trans(n, "sib")).collect();
    let link = |n: &str, up: &str, k: u32| {
        format!(r#"<dgm:cxn modelId="c{n}" srcId="{up}" destId="{n}" srcOrd="{k}" destOrd="0" parTransId="par{n}" sibTransId="sib{n}"/>"#)
    };
    let (a, b, a1) = (pt("a", "", text), pt("b", "", &p("Two")), pt("a1", "", &p("Child")));
    let bare = format!(
        r#"<dgm:dataModel {NS}><dgm:ptLst><dgm:pt modelId="doc" type="doc"/>{a}{b}{a1}{points}</dgm:ptLst><dgm:cxnLst>{}{}{}</dgm:cxnLst><dgm:bg/></dgm:dataModel>"#,
        link("a", "doc", 0),
        link("b", "doc", 1),
        link("a1", "a", 0)
    );
    let mut root = parse(bare.as_bytes()).unwrap().root;
    let mut ids = Ids::of(&root, &[]);
    draw(&mut root, &parse(layout().as_bytes()).unwrap().root, "dgm", &mut ids).unwrap();
    root.to_xml().into_bytes()
}

fn plain() -> Vec<u8> {
    data(r#"<a:p><a:r><a:rPr sz="1400"/><a:t>One</a:t></a:r></a:p>"#)
}

/// The boxes and arrows there are, with the text each one shows.
fn drawn(data: &[u8]) -> Vec<(String, Vec<String>)> {
    let root = parse(data).unwrap().root;
    let text: HashMap<String, String> =
        root.child(Local("ptLst")).unwrap().elements().map(|p| (p.attr_local("modelId").unwrap().to_string(), item(p, 0).text)).collect();
    let links: Vec<&El> = root.child(Local("cxnLst")).unwrap().elements().collect();
    let under = |kind: &str, end: &str, of: &str, other: &str| {
        let mut v: Vec<_> = links.iter().filter(|c| c.attr_local("type") == Some(kind) && c.attr_local(end) == Some(of)).collect();
        v.sort_by_key(|c| c.attr_local(if other == "destId" { "srcOrd" } else { "destOrd" }).unwrap().parse::<u32>().unwrap());
        v.into_iter().map(|c| c.attr_local(other).unwrap().to_string()).collect::<Vec<_>>()
    };
    let name = |id: &str| {
        let p = root.child(Local("ptLst")).unwrap().elements().find(|p| p.attr_local("modelId") == Some(id)).unwrap();
        p.child(Local("prSet")).unwrap().attr_local("presName").unwrap().to_string()
    };
    let top = root.child(Local("ptLst")).unwrap().elements().find(|p| kind(p) == "pres").unwrap().attr_local("modelId").unwrap();
    under("presParOf", "srcId", top, "destId")
        .iter()
        .map(|id| (name(id), under("presOf", "destId", id, "srcId").iter().map(|t| text[t].clone()).collect()))
        .collect()
}

fn new(level: usize, text: &str) -> Item {
    Item { level, text: text.into(), ..Default::default() }
}

fn lines(data: &[u8]) -> Vec<(usize, String)> {
    outline(data).unwrap().into_iter().map(|i| (i.level, i.text)).collect()
}

fn boxed(texts: &[&str]) -> (String, Vec<String>) {
    ("box".into(), texts.iter().map(|t| t.to_string()).collect())
}

#[test]
fn an_item_is_added_and_drawn() {
    let data = plain();
    assert_eq!(drawn(&data), [boxed(&["One", "Child"]), ("arrow".into(), vec![String::new()]), boxed(&["Two"])]);
    let mut items = outline(&data).unwrap();
    items.insert(1, new(1, "First"));
    items.push(new(0, "Three"));
    let data = set_outline(&data, layout().as_bytes(), &items).unwrap();
    let arrow = || ("arrow".to_string(), vec![String::new()]);
    assert_eq!(drawn(&data), [boxed(&["One", "First", "Child"]), arrow(), boxed(&["Two"]), arrow(), boxed(&["Three"])]);
    assert_eq!(lines(&data).len(), 5);
    // Written like the ones it goes with.
    let xml = String::from_utf8(data).unwrap();
    assert!(xml.contains(r#"<a:rPr sz="1400"/><a:t>Three</a:t>"#), "{xml}");
}

#[test]
fn taking_one_out_leaves_nothing_of_it() {
    let data = plain();
    let items: Vec<Item> = outline(&data).unwrap().into_iter().filter(|i| i.id == "b").collect();
    let data = set_outline(&data, layout().as_bytes(), &items).unwrap();
    assert_eq!(drawn(&data), [boxed(&["Two"])]);
    let root = parse(&data).unwrap().root;
    let ids: HashSet<&str> = root.child(Local("ptLst")).unwrap().elements().filter_map(|p| p.attr_local("modelId")).collect();
    let ends = ["srcId", "destId", "parTransId", "sibTransId"];
    for c in root.child(Local("cxnLst")).unwrap().elements() {
        assert!(ends.iter().filter_map(|e| c.attr_local(e)).all(|i| ids.contains(i)), "{}", c.to_xml());
    }
    assert!(!ids.contains("para") && ids.contains("parb"));
}

#[test]
fn items_change_place_and_level() {
    let data = plain();
    let mut items = outline(&data).unwrap();
    items.rotate_right(1);
    items[2].level = 1;
    let data = set_outline(&data, layout().as_bytes(), &items).unwrap();
    assert_eq!(drawn(&data).len(), 3);
    assert_eq!(lines(&data), [(0, "Two".into()), (0, "One".into()), (1, "Child".into())]);
    // A level can't be skipped.
    items[1].level = 4;
    assert!(set_outline(&data, layout().as_bytes(), &items).is_none());
}

#[test]
fn a_new_item_looks_like_the_others() {
    let own = r#"<dgm:spPr><a:xfrm/><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></dgm:spPr>"#;
    let data = String::from_utf8(plain())
        .unwrap()
        .replace(r#"<dgm:pt modelId="b"><dgm:prSet/><dgm:spPr/>"#, &format!(r#"<dgm:pt modelId="b"><dgm:prSet/>{own}"#));
    let data = data.replace(r#"<dgm:pt modelId="a"><dgm:prSet/><dgm:spPr/>"#, &format!(r#"<dgm:pt modelId="a"><dgm:prSet/>{own}"#));
    assert_eq!(data.matches("00FF00").count(), 2);
    let mut items = outline(data.as_bytes()).unwrap();
    items.push(new(0, "Three"));
    items.push(new(1, "Under it"));
    let data = String::from_utf8(set_outline(data.as_bytes(), layout().as_bytes(), &items).unwrap()).unwrap();
    assert_eq!(data.matches("00FF00").count(), 3, "{data}");
}

#[test]
fn what_was_moved_by_hand_goes_back() {
    let data = String::from_utf8(plain()).unwrap();
    assert!(unmoved(data.as_bytes()).is_none());
    let hand = data.replace(r#"presName="box""#, r#"presName="box" custLinFactNeighborX="5000" custScaleX="90000""#);
    let hand = hand.replace(r#"presName="arrow""#, r#"presName="arrow" custAng="5400000""#);
    assert!(hand.contains("custLin") && hand.contains("custAng"));
    let back = String::from_utf8(unmoved(hand.as_bytes()).unwrap()).unwrap();
    assert!(!back.contains("custLin") && !back.contains("custAng") && back.contains("custScaleX"), "{back}");
}

#[test]
fn a_new_text_keeps_the_format_of_what_stays() {
    let first = r#"<a:p><a:pPr algn="l"/><a:r><a:rPr b="1"/><a:t>Bold</a:t></a:r><a:r><a:rPr i="1"/><a:t> and slanted</a:t></a:r><a:br/><a:r><a:rPr/><a:t>end</a:t></a:r><a:endParaRPr lang="es"/></a:p>"#;
    let write = |text: &str| {
        let data = data(first);
        let mut items = outline(&data).unwrap();
        assert_eq!(items[0].text, "Bold and slanted\u{b}end");
        items[0].text = text.into();
        let data = set_outline(&data, layout().as_bytes(), &items).unwrap();
        assert_eq!(outline(&data).unwrap(), items);
        let root = parse(&data).unwrap().root;
        let pt = root.child(Local("ptLst")).unwrap().elements().find(|p| p.attr_local("modelId") == Some("a")).unwrap().clone();
        pt.child(Local("t")).unwrap().children(Local("p")).map(El::to_xml).collect::<String>()
    };
    let same = write("Bold and slanted\u{b}end");
    assert_eq!(write("Bolder and slanted\u{b}end"), same.replace("<a:t>Bold<", "<a:t>Bolder<"));
    assert_eq!(write("Bold and slanted\u{b}the end"), same.replace("<a:t>end<", "<a:t>the end<"));
    let two = write("Bold\nend");
    assert_eq!(two.matches(r#"<a:pPr algn="l"/>"#).count(), 2, "{two}");
    let none = write("");
    assert!(none.contains(r#"<a:endParaRPr lang="es"/>"#) && !none.contains("<a:r>"), "{none}");
}
