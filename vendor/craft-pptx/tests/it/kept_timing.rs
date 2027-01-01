//! A slide's timing tree, written back as it was read where its animations still say the same.

use std::sync::Arc;

use craft_pptx::anim::{AnimClass, AnimStart, Animation};
use craft_pptx::{MediaClip, MediaId, MediaItem, Shape, ShapeId, ShapeKind, Slide, TextBody, Xfrm};
use craft_xml::{El, Local};

use crate::common;

/// Text by letters with a sound, an effect the list has no name for, one with a bounce, and the
/// node that says how the video plays.
const TIMING: &str = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" Requires="p14"><p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst><p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst>
<p:par><p:cTn id="3" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="4" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>
<p:par><p:cTn id="5" presetID="10" presetClass="entr" presetSubtype="0" fill="hold" grpId="0" nodeType="clickEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:iterate type="lt"><p:tmPct val="10000"/></p:iterate><p:childTnLst><p:set><p:cBhvr><p:cTn id="6" dur="1" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid="A"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val="visible"/></p:to></p:set><p:animEffect transition="in" filter="fade"><p:cBhvr><p:cTn id="7" dur="500"/><p:tgtEl><p:spTgt spid="A"/></p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst><p:subTnLst><p:audio><p:cMediaNode><p:cTn display="0" masterRel="sameClick"><p:stCondLst><p:cond evt="begin" delay="0"><p:tn val="5"/></p:cond></p:stCondLst></p:cTn><p:tgtEl><p:sndTgt r:embed="rIdSnd" name="ding.wav"/></p:tgtEl></p:cMediaNode></p:audio></p:subTnLst></p:cTn></p:par>
</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>
<p:par><p:cTn id="8" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="9" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>
<p:par><p:cTn id="10" presetID="25" presetClass="entr" presetSubtype="0" fill="hold" nodeType="clickEffect" p14:presetBounceEnd="50000"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:anim calcmode="lin" valueType="num"><p:cBhvr><p:cTn id="11" dur="1000" fill="hold" p14:bounceEnd="50000"/><p:tgtEl><p:spTgt spid="B"/></p:tgtEl><p:attrNameLst><p:attrName>style.rotation</p:attrName></p:attrNameLst></p:cBhvr><p:tavLst><p:tav tm="0"><p:val><p:fltVal val="90"/></p:val></p:tav><p:tav tm="100000"><p:val><p:fltVal val="0"/></p:val></p:tav></p:tavLst></p:anim></p:childTnLst></p:cTn></p:par>
</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>
</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt="onPrev" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt="onNext" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>
<p:video><p:cMediaNode vol="80000"><p:cTn id="12" repeatCount="indefinite" fill="hold" display="0"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid="V"/></p:tgtEl></p:cMediaNode></p:video>
</p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:bldP spid="A" grpId="0" animBg="1"/></p:bldLst></p:timing></mc:Choice><mc:Fallback/></mc:AlternateContent>"#;

struct Deck {
    pptx: Vec<u8>,
    text: ShapeId,
    other: ShapeId,
    video: ShapeId,
}

/// A slide with a text, a shape and a video, and the timing above.
fn deck() -> Deck {
    let mut p = common::deck();
    let media = MediaId(p.alloc_id().unwrap());
    p.media.push(MediaItem { id: media, name: "a.mp4".into(), content_type: "video/mp4".into(), data: Arc::new(vec![1; 64]), link: None });
    let [text, other, video] = [(); 3].map(|()| ShapeId(p.alloc_id().unwrap()));
    let s = Arc::make_mut(&mut p.slides[0]);
    let at = Some(Xfrm::new(10.0, 10.0, 200.0, 100.0));
    s.shapes.push(Shape { id: text, xfrm: at, text: Some(TextBody::from_text("One")), ..Default::default() });
    s.shapes.push(Shape { id: other, xfrm: at, ..Default::default() });
    let clip = MediaClip { media, video: true, volume: 1.0, ..Default::default() };
    s.shapes.push(Shape { id: video, xfrm: at, kind: ShapeKind::Media(clip), ..Default::default() });
    let timing = [("A", text), ("B", other), ("V", video)]
        .iter()
        .fold(TIMING.to_string(), |t, (name, id)| t.replace(&format!("spid=\"{name}\""), &format!("spid=\"{}\"", id.0)));
    let pptx = common::rewrite(
        &common::export(&p),
        |n, d| {
            let s = String::from_utf8_lossy(d);
            Some(match n {
                "ppt/slides/slide1.xml" => s.replace("</p:sld>", &format!("{timing}</p:sld>")).into_bytes(),
                "ppt/slides/_rels/slide1.xml.rels" => s
                    .replace(
                        "</Relationships>",
                        "<Relationship Id=\"rIdSnd\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/audio\" Target=\"../media/ding.wav\"/></Relationships>",
                    )
                    .into_bytes(),
                "[Content_Types].xml" => s.replace("<Default ", "<Default Extension=\"wav\" ContentType=\"audio/wav\"/><Default ").replacen("<Default ", "<Default ", 1).into_bytes(),
                _ => d.to_vec(),
            })
        },
        &[("ppt/media/ding.wav", "RIFF")],
    );
    Deck { pptx, text, other, video }
}

/// The slide after a save, its timing tree and the fallback for older versions.
fn saved(d: &Deck, edit: impl Fn(&mut Slide)) -> (Vec<u8>, El, Option<El>) {
    let mut p = common::import(&d.pptx);
    edit(Arc::make_mut(&mut p.slides[0]));
    let out = common::export(&p);
    let bytes = common::bytes_of(&out, "ppt/slides/slide1.xml");
    common::assert_prefixes_bound("slide1", &bytes);
    let root = craft_xml::Options::default().parse(&bytes).unwrap();
    let all: Vec<El> = root.find_all(Local("timing")).cloned().collect();
    let first = all.first().cloned().unwrap_or_else(|| El::new("none"));
    // Every time node has an id of its own, and references point at one.
    let ids: Vec<&str> = first.find_all(Local("cTn")).filter_map(|c| c.attr("id")).collect();
    assert_eq!(ids.len(), ids.iter().collect::<std::collections::HashSet<_>>().len(), "{ids:?}");
    assert!(first.find_all(Local("tn")).all(|t| ids.contains(&t.attr("val").unwrap())));
    (out.clone(), first, all.get(1).cloned())
}

fn effect(t: &El, preset: &str) -> Option<El> {
    t.find_all(Local("cTn")).find(|c| c.attr("presetID") == Some(preset)).cloned()
}

#[test]
fn an_untouched_timing_tree_is_written_back_whole() {
    let d = deck();
    let before = craft_xml::Options::default().parse(&common::bytes_of(&d.pptx, "ppt/slides/slide1.xml")).unwrap();
    let before = before.find(Local("timing")).unwrap().clone();
    let (out, after, older) = saved(&d, |_| {});
    let names = |e: &El| -> Vec<(String, Vec<(String, String)>)> {
        std::iter::once(e)
            .chain(e.descendants())
            .map(|e| (e.name.clone(), e.attrs.iter().filter(|(k, _)| !k.starts_with("xmlns") && !k.starts_with("r:")).cloned().collect()))
            .collect()
    };
    assert_eq!(names(&before), names(&after));
    let older = older.expect("a tree for versions without p14");
    assert_eq!((older.find_all(Local("cTn")).count(), older.to_xml().contains("p14:")), (13, false));
    // The sound came along.
    let rel = after.find(Local("sndTgt")).and_then(|s| s.attr("r:embed")).unwrap().to_string();
    let rels = common::part(&out, "ppt/slides/_rels/slide1.xml.rels");
    let target = rels.split("<Relationship ").find(|r| r.contains(&format!("Id=\"{rel}\""))).and_then(|r| r.split("Target=\"../").nth(1));
    assert_eq!(common::part(&out, &format!("ppt/{}", target.unwrap().split('"').next().unwrap())), "RIFF");
}

#[test]
fn an_edit_leaves_the_other_effects_as_they_were() {
    let d = deck();
    let new = Animation { shape: d.other, class: AnimClass::Exit, effect: "fadeOut".into(), start: AnimStart::AfterPrevious, ..Default::default() };
    let (_, t, _) = saved(&d, |s| {
        s.animations.push(new.clone());
        s.animations.swap(0, 1);
        s.animations[0].duration_ms = 500;
    });
    let order: Vec<_> = t.find_all(Local("cTn")).filter_map(|c| c.attr("presetID")).collect();
    assert_eq!(order, ["25", "10", "10"], "moved, and the new one last");
    let text = effect(&t, "10").unwrap();
    assert!(text.child(Local("iterate")).is_some() && text.find(Local("sndTgt")).is_some(), "{}", text.to_xml());
    let unknown = effect(&t, "25").unwrap();
    assert_eq!(unknown.find(Local("attrName")).map(|a| a.deep_text()).as_deref(), Some("style.rotation"), "{}", unknown.to_xml());
    assert_eq!(unknown.find(Local("cBhvr")).and_then(|b| b.child_attr(Local("cTn"), "dur")), Some("500"), "twice as fast");
    assert!(t.find(Local("video")).is_some());
    assert_eq!(t.find(Local("bldLst")).unwrap().elements().count(), 1);
}

#[test]
fn a_deleted_shape_takes_its_effects_and_nothing_else() {
    let d = deck();
    let (_, t, _) = saved(&d, |s| {
        s.shapes.retain(|x| x.id != d.text);
        s.animations.retain(|a| a.shape != d.text);
    });
    assert!(effect(&t, "10").is_none() && effect(&t, "25").is_some() && t.find(Local("video")).is_some());
    assert!(t.child(Local("bldLst")).is_none(), "{}", t.to_xml());
}

#[test]
fn a_clip_keeps_how_it_plays_without_animations() {
    let d = deck();
    let (out, t, _) = saved(&d, |s| {
        s.animations.clear();
        let clip = s.shapes.iter_mut().find(|x| x.id == d.video).unwrap();
        let ShapeKind::Media(m) = &mut clip.kind else { panic!("a clip") };
        assert!(m.loop_play && (m.volume - 0.8).abs() < 1e-9);
        m.volume = 0.5;
        m.full_screen = true;
    });
    let v = t.find(Local("video")).unwrap();
    assert_eq!((v.attr("fullScrn"), v.child_attr(Local("cMediaNode"), "vol")), (Some("1"), Some("50000")));
    let mut p = common::import(&out);
    // A clip that had no node gets one.
    let s = Arc::make_mut(&mut p.slides[0]);
    s.timing = None;
    let again = common::import(&common::export(&p));
    let clip = |s: &Slide| s.shapes.iter().find_map(|x| if let ShapeKind::Media(m) = &x.kind { Some(m.clone()) } else { None }).unwrap();
    let c = clip(&again.slides[0]);
    assert!(c.loop_play && c.full_screen && (c.volume - 0.5).abs() < 1e-9, "{c:?}");
}

/// What the node of a clip says about when it starts.
fn delay(t: &El) -> Option<&str> {
    t.find(Local("video"))?.path(&[Local("cMediaNode"), Local("cTn"), Local("stCondLst"), Local("cond")])?.attr("delay")
}

#[test]
fn a_clip_starts_by_itself_or_stops_doing_so() {
    fn clip<'a>(s: &'a mut Slide, d: &Deck) -> &'a mut MediaClip {
        let shape = s.shapes.iter_mut().find(|x| x.id == d.video).unwrap();
        let ShapeKind::Media(m) = &mut shape.kind else { panic!("a clip") };
        m
    }
    let d = deck();
    for whole in [true, false] {
        let (out, t, _) = saved(&d, |s| {
            clip(s, &d).autoplay = true;
            if !whole {
                s.animations.clear();
            }
        });
        assert_eq!(delay(&t), Some("0"));
        let mut p = common::import(&out);
        let s = Arc::make_mut(&mut p.slides[0]);
        let m = s.shapes.iter_mut().find_map(|x| if let ShapeKind::Media(m) = &mut x.kind { Some(m) } else { None }).unwrap();
        assert!(std::mem::take(&mut m.autoplay));
        let again = common::import(&common::export(&p));
        let m = again.slides[0].shapes.iter().find_map(|x| if let ShapeKind::Media(m) = &x.kind { Some(m) } else { None }).unwrap();
        assert!(!m.autoplay);
    }
    // An effect that plays it is what starts it.
    let play = Animation { shape: d.video, class: AnimClass::Media, effect: "play".into(), start: AnimStart::WithPrevious, ..Default::default() };
    let (_, t, _) = saved(&d, |s| {
        clip(s, &d).autoplay = true;
        s.animations.insert(0, play.clone());
    });
    assert_eq!(delay(&t), Some("indefinite"));
}

#[test]
fn a_new_clip_played_by_its_click_has_a_node() {
    let d = deck();
    let plain = |click: bool| {
        let (_, t, _) = saved(&d, |s| {
            s.timing = None;
            s.animations.truncate(1);
            let shape = s.shapes.iter_mut().find(|x| x.id == d.video).unwrap();
            shape.click = click.then(|| serde_json::from_value(serde_json::json!({"action": {"kind": "playMedia"}})).unwrap());
            let ShapeKind::Media(m) = &mut shape.kind else { panic!("a clip") };
            *m = MediaClip { media: m.media, video: true, volume: 1.0, ..Default::default() };
        });
        delay(&t).map(str::to_owned)
    };
    assert_eq!(plain(true).as_deref(), Some("indefinite"));
    assert_eq!(plain(false), None);
}
