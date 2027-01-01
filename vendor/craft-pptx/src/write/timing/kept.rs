//! Writing back the timing tree a slide was read from, as far as its animations still match it.

use std::collections::HashMap;

use craft_drawingml::xmlx::is_rel_attr;
use craft_xml::{El, Local, Node, value};

use super::super::shapes::IdMap;
use super::super::{Exp, Out};
use super::{Eff, Ids};
use crate::anim::{AnimClass, AnimStart, Animation, TextBuild};
use crate::read::timing::effects;
use crate::text::Action;
use crate::{KeptTiming, MediaClip, Shape, ShapeId, ShapeKind, walk};

/// Lists that go when nothing in them can be written; anything else goes with what it needs.
const LISTS: [&str; 8] = ["childTnLst", "subTnLst", "stCondLst", "endCondLst", "prevCondLst", "nextCondLst", "tnLst", "bldLst"];

/// One effect of the kept tree.
struct Node0 {
    anim: Animation,
    spid: u32,
    grp: u32,
    /// Its time node.
    ctn: El,
    used: bool,
}

/// A slide's kept timing, its ids still the ones it was read with.
pub struct Kept {
    root: El,
    nodes: Vec<Node0>,
    shapes: HashMap<u32, u32>,
    media: HashMap<String, String>,
}

impl Kept {
    pub fn open(k: &KeptTiming, x: &mut Exp, o: &mut Out, ids: &IdMap) -> Option<Kept> {
        let root = crate::package::parse(k.xml.as_bytes()).ok()?.root;
        let model: HashMap<u32, ShapeId> = k.shapes.iter().copied().collect();
        let nodes = effects(&|id| model.get(&id).copied(), &root)
            .into_iter()
            .map(|e| Node0 { anim: e.anim, spid: e.spid, grp: e.grp.trim().parse().unwrap_or(0), ctn: e.ctn.clone(), used: false })
            .collect();
        let shapes = k.shapes.iter().filter_map(|(f, s)| ids.get(*s).map(|w| (*f, w))).collect();
        let media = k.media.iter().filter_map(|(id, kind, m)| x.media_rel(o, *m, kind).map(|r| (id.clone(), r))).collect();
        Some(Kept { root, nodes, shapes, media })
    }

    /// Does the tree play exactly these effects?
    pub fn plays(&self, effs: &[Eff]) -> bool {
        self.nodes.len() == effs.len() && self.nodes.iter().zip(effs).all(|(n, e)| n.anim == played(e))
    }

    /// The whole tree.
    pub fn whole(&self, shapes: &[Shape], anims: &[Animation], ids: &IdMap) -> Option<El> {
        let mut el = self.root.clone();
        if !self.adopt(&mut el, 0) {
            return None;
        }
        let mut next = Ids(max_id(&el));
        let missing = media_nodes(&mut el, shapes, anims, ids, &mut next);
        if let Some(list) = child_path(&mut el, &["tnLst", "par", "cTn", "childTnLst"]) {
            missing.into_iter().for_each(|n| list.push(n));
        }
        Some(el)
    }

    /// Give each effect the time node it was read from, changed where the effect was.
    pub fn claim(&mut self, effs: &mut [Eff]) {
        let settings = |a: &Animation| Animation {
            start: AnimStart::OnClick,
            trigger: None,
            delay_ms: 0,
            duration_ms: 0,
            repeat: 1,
            rewind: false,
            auto_reverse: false,
            smooth_start: 0.0,
            smooth_end: 0.0,
            ..a.clone()
        };
        let place = |a: &Animation| Animation { start: AnimStart::OnClick, trigger: None, ..a.clone() };
        let rules: [&dyn Fn(&Animation) -> Animation; 3] = [&|a| a.clone(), &place, &settings];
        for same in rules {
            // By shape, so a slide with thousands of effects stays quick.
            let mut open: HashMap<ShapeId, Vec<usize>> = HashMap::new();
            for (i, n) in self.nodes.iter().enumerate().filter(|(_, n)| !n.used) {
                open.entry(n.anim.shape).or_default().push(i);
            }
            for e in effs.iter_mut().filter(|e| e.kept.is_none()) {
                let want = played(e);
                let Some(list) = open.get_mut(&want.shape) else { continue };
                let key = same(&want);
                let Some(at) = list.iter().position(|i| self.nodes.get(*i).is_some_and(|n| same(&n.anim) == key)) else { continue };
                let Some(n) = self.nodes.get_mut(list.remove(at)) else { continue };
                n.used = true;
                e.kept = Some((edited(&n.ctn, &n.anim, &want), n.grp));
            }
        }
        for e in effs.iter_mut() {
            if e.kept.as_mut().is_some_and(|(ctn, _)| !self.adopt(ctn, 0)) {
                e.kept = None;
            }
        }
    }

    /// The first build id free on each shape (as written).
    pub fn next_grp(&self) -> HashMap<u32, u32> {
        let mut out: HashMap<u32, u32> = HashMap::new();
        for n in &self.nodes {
            if let Some(w) = self.shapes.get(&n.spid) {
                let next = out.entry(*w).or_default();
                *next = (*next).max(n.grp.saturating_add(1));
            }
        }
        out
    }

    /// The builds of the effects written back: (shape, build id) as written.
    pub fn builds(&self, written: &dyn Fn(u32, u32) -> bool) -> Vec<El> {
        let list = self.root.child(Local("bldLst")).into_iter().flat_map(|b| b.elements());
        list.filter_map(|b| {
            let mut b = b.clone();
            let grp = b.attr_local("grpId").and_then(value::to_u32_lossy).unwrap_or(0);
            let spid = b.attr_local("spid").and_then(value::to_u32_lossy).and_then(|s| self.shapes.get(&s)).copied()?;
            (written(spid, grp) && self.adopt(&mut b, 0)).then_some(b)
        })
        .collect()
    }

    /// The media nodes, which say how each video and sound plays.
    pub fn media(&self) -> Vec<El> {
        // Not the sounds of an effect, which go with it.
        fn rec<'a>(e: &'a El, out: &mut Vec<&'a El>, depth: usize) {
            for c in e.elements().filter(|c| depth <= 128 && c.attr_local("presetClass").is_none()) {
                if matches!(c.local(), "video" | "audio") { out.push(c) } else { rec(c, out, depth + 1) }
            }
        }
        let mut found = vec![];
        rec(&self.root, &mut found, 0);
        found.into_iter().cloned().filter_map(|mut e| self.adopt(&mut e, 0).then_some(e)).collect()
    }

    /// The namespaces the tree declares.
    pub fn ns(&self) -> Vec<(String, String)> {
        self.root.attrs.iter().filter(|(k, _)| k.starts_with("xmlns:") && k != "xmlns:p" && k != "xmlns:a" && k != "xmlns:r").cloned().collect()
    }

    /// Change the shape and relationship ids to the ones written. False when `e` can't do without
    /// something that is gone.
    fn adopt(&self, e: &mut El, depth: usize) -> bool {
        if depth > 128 {
            return false;
        }
        if e.is(Local("spTgt")) || e.local().starts_with("bld") && e.attr_local("spid").is_some() {
            let Some(id) = e.attr_local("spid").and_then(value::to_u32_lossy).and_then(|s| self.shapes.get(&s)) else { return false };
            let id = id.to_string();
            e.attrs.iter_mut().filter(|(k, _)| k == "spid").for_each(|(_, v)| v.clone_from(&id));
        }
        for (k, v) in &mut e.attrs {
            if is_rel_attr(k, v) {
                let Some(id) = self.media.get(v.as_str()) else { return false };
                v.clone_from(id);
            }
        }
        let list = LISTS.contains(&e.local());
        let (mut ok, mut lost) = (true, false);
        e.children.retain_mut(|c| {
            let Node::El(c) = c else { return true };
            let keep = self.adopt(c, depth + 1);
            lost |= !keep;
            ok &= keep || list || (LISTS.contains(&c.local()) && !matches!(c.local(), "childTnLst" | "tnLst"));
            keep
        });
        ok && !(list && lost && e.elements().next().is_none())
    }
}

/// What the file says of one effect: a build by paragraphs is one effect for each there.
fn played(e: &Eff) -> Animation {
    let text_build = if e.a.text_build == TextBuild::ByParagraph { TextBuild::AsOne } else { e.a.text_build };
    Animation { start: e.start, paragraph: e.paragraph, text_build, after: None, sound: None, ..e.a.clone() }
}

/// `ctn`, which plays `was`, playing `now`: the same effect at another time, speed or pace.
fn edited(ctn: &El, was: &Animation, now: &Animation) -> El {
    let mut c = ctn.clone();
    let set = |c: &mut El, name: &str, v: Option<String>| match v {
        Some(v) => c.set_attr(name, v),
        None => drop(c.remove_attr(name)),
    };
    if was.start != now.start || c.attr_local("nodeType").is_none() {
        c.set_attr("nodeType", super::node_type(now.start));
    }
    if was.duration_ms != now.duration_ms && was.duration_ms > 0 {
        let ratio = f64::from(now.duration_ms.max(1)) / f64::from(was.duration_ms);
        c.elements_mut().filter(|e| e.is(Local("childTnLst"))).for_each(|e| stretch(e, ratio, 0));
    }
    if was.delay_ms != now.delay_ms
        && let Some(cond) = c.child_mut(Local("stCondLst")).and_then(|l| l.child_mut(Local("cond")))
    {
        cond.set_attr("delay", now.delay_ms.min(3_600_000));
    }
    if was.repeat != now.repeat {
        set(&mut c, "repeatCount", super::repeat_count(now.repeat));
    }
    if was.smooth_start != now.smooth_start {
        set(&mut c, "accel", super::percent(now.smooth_start).map(|n| n.to_string()));
    }
    if was.smooth_end != now.smooth_end {
        set(&mut c, "decel", super::percent(now.smooth_end).map(|n| n.to_string()));
    }
    if was.rewind != now.rewind {
        c.set_attr("fill", if now.rewind { "remove" } else { "hold" });
    }
    if was.auto_reverse != now.auto_reverse {
        if !now.auto_reverse {
            still(&mut c, 0);
        } else {
            c.set_attr("autoRev", 1);
        }
    }
    c
}

/// Multiply the durations and inner delays under `e`; the 1 ms ones only switch something.
fn stretch(e: &mut El, ratio: f64, depth: usize) {
    if depth > 64 {
        return;
    }
    for (name, least) in [("dur", 1.0), ("delay", 0.0)] {
        if (name == "dur") == e.is(Local("cTn"))
            && let Some(n) = e.attr_local(name).and_then(|v| v.trim().parse::<f64>().ok()).filter(|n| n.is_finite() && *n > least)
        {
            e.set_attr(name, (n * ratio).round().clamp(1.0, 86_400_000.0) as u32);
        }
    }
    e.elements_mut().for_each(|c| stretch(c, ratio, depth + 1));
}

fn still(e: &mut El, depth: usize) {
    if depth <= 64 {
        e.remove_attr("autoRev");
        e.elements_mut().for_each(|c| still(c, depth + 1));
    }
}

fn max_id(e: &El) -> u32 {
    e.find_all(Local("cTn")).filter_map(|c| c.attr_local("id").and_then(value::to_u32_lossy)).max().unwrap_or(0)
}

/// Give the time nodes of `e` new ids, and the references between them.
pub fn renumber(e: &mut El, ids: &mut Ids) {
    fn rec(e: &mut El, f: &mut dyn FnMut(&mut El), depth: usize) {
        if depth <= 128 {
            f(e);
            e.elements_mut().for_each(|c| rec(c, f, depth + 1));
        }
    }
    let mut map: HashMap<String, u32> = HashMap::new();
    let mut give = |e: &mut El| {
        if e.is(Local("cTn"))
            && let Some(old) = e.attr_local("id").map(str::to_string)
        {
            let id = ids.next();
            map.insert(old, id);
            e.set_attr("id", id);
        }
    };
    rec(e, &mut give, 0);
    // A reference out of the effect can only be to the sequence it was in: the root stands for it.
    let mut point = |e: &mut El| {
        if e.is(Local("tn")) {
            let to = e.attr_local("val").and_then(|v| map.get(v)).copied().unwrap_or(1);
            e.set_attr("val", to);
        }
    };
    rec(e, &mut point, 0);
}

fn child_path<'a>(e: &'a mut El, names: &[&str]) -> Option<&'a mut El> {
    names.iter().try_fold(e, |e, n| e.child_mut(Local(n)))
}

/// Make the `p:video` and `p:audio` nodes in `tree` say what the clips do. Returns nodes for the
/// clips without one.
pub fn media_nodes(tree: &mut El, shapes: &[Shape], anims: &[Animation], ids: &IdMap, next: &mut Ids) -> Vec<El> {
    struct Clip<'a> {
        clip: &'a MediaClip,
        /// Its click plays it: PowerPoint shows no play controls for it without a node.
        clicked: bool,
        /// An effect starts it, so the node itself doesn't.
        played: bool,
        found: bool,
    }
    // `inner`: how many time containers hold `e`. One inside the root's starts when they do.
    fn rec(e: &mut El, clips: &mut HashMap<u32, Clip>, depth: usize, inner: usize) {
        if depth > 128 {
            return;
        }
        if matches!(e.local(), "video" | "audio")
            && let Some(id) = e.path(&[Local("cMediaNode"), Local("tgtEl"), Local("spTgt")]).and_then(|t| t.attr_local("spid"))
            && let Some(clip) = value::to_u32_lossy(id).and_then(|id| clips.get_mut(&id))
        {
            clip.found = true;
            settings(e, clip.clip);
            if inner <= 1 {
                start(e, clip.clip.autoplay, clip.played);
            }
        }
        let inner = inner + usize::from(e.is(Local("cTn")));
        e.elements_mut().for_each(|c| rec(c, clips, depth + 1, inner));
    }
    let mut clips = HashMap::new();
    walk(shapes, &mut |s, _| {
        if let ShapeKind::Media(m) = &s.kind
            && let Some(id) = ids.get(s.id)
        {
            let clicked = s.click.as_ref().is_some_and(|c| c.action == Action::PlayMedia);
            let played = anims.iter().any(|a| a.shape == s.id && a.class == AnimClass::Media && a.effect == "play" && a.trigger.is_none());
            clips.insert(id, Clip { clip: m, clicked, played, found: false });
        }
    });
    rec(tree, &mut clips, 0, 0);
    let mut missing: Vec<_> = clips.into_iter().filter(|(_, c)| !c.found && (c.clicked || *c.clip != plain(c.clip))).collect();
    missing.sort_unstable_by_key(|(id, _)| *id);
    let new = missing.into_iter().map(|(id, Clip { clip, played, .. })| {
        let cond = El::new("p:cond").with_attr("delay", if clip.autoplay && !played { "0" } else { "indefinite" });
        let ctn = El::new("p:cTn").with_attr("id", next.next()).with_attr("fill", "hold").with_attr("display", 0);
        let target = El::new("p:tgtEl").with_child(El::new("p:spTgt").with_attr("spid", id));
        let mut node = El::new(if clip.video { "p:video" } else { "p:audio" }).with_child(
            El::new("p:cMediaNode").with_attr("vol", 100_000).with_child(ctn.with_child(El::new("p:stCondLst").with_child(cond))).with_child(target),
        );
        settings(&mut node, clip);
        node
    });
    new.collect()
}

/// The clip with the settings it has without a media node.
fn plain(c: &MediaClip) -> MediaClip {
    MediaClip {
        volume: 1.0,
        autoplay: false,
        loop_play: false,
        rewind: false,
        play_across_slides: false,
        hide_while_not_playing: false,
        full_screen: false,
        ..c.clone()
    }
}

/// Make a node start its clip by itself, or stop doing so.
fn start(node: &mut El, autoplay: bool, played: bool) {
    let Some(cond) = child_path(node, &["cMediaNode", "cTn", "stCondLst", "cond"]) else { return };
    match cond.attr_local("delay").map(str::trim) {
        _ if cond.attr_local("evt").is_some() => {}
        Some("0") if !autoplay => cond.set_attr("delay", "indefinite"),
        Some("indefinite") if autoplay && !played => cond.set_attr("delay", 0),
        _ => {}
    }
}

fn settings(node: &mut El, clip: &MediaClip) {
    let on = |v: Option<&str>| v.and_then(value::to_bool);
    if clip.video && on(node.attr_local("fullScrn")).unwrap_or(false) != clip.full_screen {
        node.set_attr("fullScrn", u32::from(clip.full_screen));
    }
    let Some(cm) = node.child_mut(Local("cMediaNode")) else { return };
    let vol = cm.attr_local("vol").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(100_000.0);
    let muted = on(cm.attr_local("mute")) == Some(true);
    let volume = clip.volume.clamp(0.0, 1.0);
    if muted && volume > 0.0 {
        cm.remove_attr("mute");
    } else if volume == 0.0 && !muted {
        cm.set_attr("mute", 1);
    }
    // A muted clip keeps the volume it goes back to.
    if (vol / 100_000.0 - volume).abs() > 1e-6 && !(muted && volume == 0.0) {
        cm.set_attr("vol", (volume * 100_000.0).round() as u32);
    }
    if (on(cm.attr_local("showWhenStopped")) == Some(false)) != clip.hide_while_not_playing {
        cm.set_attr("showWhenStopped", u32::from(!clip.hide_while_not_playing));
    }
    if cm.attr_local("numSld").and_then(value::to_u32_lossy).is_some_and(|n| n > 1) != clip.play_across_slides {
        cm.set_attr("numSld", if clip.play_across_slides { 999 } else { 1 });
    }
    let Some(ctn) = cm.child_mut(Local("cTn")) else { return };
    if (ctn.attr_local("repeatCount") == Some("indefinite")) != clip.loop_play {
        if clip.loop_play {
            ctn.set_attr("repeatCount", "indefinite");
        } else {
            ctn.remove_attr("repeatCount");
        }
    }
    if (ctn.attr_local("fill") == Some("remove")) != clip.rewind {
        ctn.set_attr("fill", if clip.rewind { "remove" } else { "hold" });
    }
}

/// Prefixes of later versions used outside extension lists: a reader that doesn't know them needs a
/// tree without them.
pub fn newer(e: &El, depth: usize, out: &mut Vec<String>) {
    if depth > 128 || e.is(Local("extLst")) {
        return;
    }
    let names = e.attrs.iter().map(|(k, _)| k.as_str()).filter(|k| !k.starts_with("xmlns"));
    for p in names.chain([e.name.as_str()]).filter_map(|n| n.split_once(':')).map(|(p, _)| p) {
        if !matches!(p, "p" | "a" | "r" | "xml") && !out.iter().any(|o| o == p) {
            out.push(p.to_string());
        }
    }
    e.elements().for_each(|c| newer(c, depth + 1, out));
}

pub fn without(e: &mut El, newer: &[String], depth: usize) {
    let known = |n: &str| n.split_once(':').is_none_or(|(p, _)| p == "xmlns" || !newer.iter().any(|x| x == p));
    if depth > 128 || e.is(Local("extLst")) {
        return;
    }
    e.attrs.retain(|(k, _)| known(k));
    e.children.retain(|c| !matches!(c, Node::El(c) if !known(&c.name)));
    e.elements_mut().for_each(|c| without(c, newer, depth + 1));
}
