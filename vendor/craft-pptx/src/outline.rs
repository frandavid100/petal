//! The outline of a diagram (the list of items its author writes), read from its data part and
//! changed there: what its author gave each item stays, and so does everything the change doesn't
//! touch. The points that say how it is drawn are made again as the layout definition has them.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use craft_xml::{El, Local, Node, value};

use crate::package::parse;
use crate::read::diagram::{Room, expand};

/// A line break inside a paragraph, in [`Item::text`]; paragraphs are separated by `\n`.
pub const BREAK: char = '\u{b}';
/// Something in the text that is not letters, such as an equation.
const OBJECT: char = '\u{fffc}';
/// Items deeper than this are left out of the outline, and the diagram can't be changed.
const MAX_LEVEL: usize = 60;

/// An item of a diagram.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// Its identifier in the data part; empty in a new one.
    pub id: String,
    /// 0 for those of the first level.
    pub level: usize,
    pub text: String,
    /// An assistant, in an organisation chart.
    pub assistant: bool,
}

/// The items of a diagram's data part, from top to bottom; `None` if it can't be understood.
pub fn outline(data: &[u8]) -> Option<Vec<Item>> {
    let root = parse(data).ok()?.root;
    let tree = Tree::read(&root)?;
    Some(tree.items.iter().map(|(level, pt)| item(pt, *level)).collect())
}

fn item(pt: &El, level: usize) -> Item {
    Item {
        id: pt.attr_local("modelId").unwrap_or("").into(),
        level,
        text: pt.child(Local("t")).map(|t| letters(t).iter().map(|l| l.0).collect()).unwrap_or_default(),
        assistant: pt.attr_local("type") == Some("asst"),
    }
}

/// The data part with `items` instead of the ones it has, and the drawing points that `layout`
/// (the layout definition part) gives for them. `None` if it can't be done without spoiling it.
pub fn set_outline(data: &[u8], layout: &[u8], items: &[Item]) -> Option<Vec<u8>> {
    let mut root = parse(data).ok()?.root;
    let layout = parse(layout).ok()?.root;
    let changed = {
        let tree = Tree::read(&root)?;
        let old: Vec<(usize, &str)> = tree.items.iter().map(|(l, p)| (*l, p.attr_local("modelId").unwrap_or(""))).collect();
        old != items.iter().map(|i| (i.level, i.id.as_str())).collect::<Vec<_>>()
    };
    let p = root.prefix().to_string();
    let mut ids = Ids::of(&root, items);
    if changed {
        rebuild(&mut root, items, &p, &mut ids)?;
    }
    for pt in root.child_mut(Local("ptLst"))?.elements_mut() {
        let Some(item) = items.iter().find(|i| !i.id.is_empty() && pt.attr_local("modelId") == Some(&i.id)) else { continue };
        if let Some(t) = pt.child_mut(Local("t")) {
            set_text(t, &item.text);
        }
        unprompt(pt);
    }
    if changed {
        draw(&mut root, &layout, &p, &mut ids)?;
    }
    Some(written(&root))
}

/// What an author's hand leaves on a drawing point whose shape was moved.
const MOVES: [&str; 6] = ["custLinFactX", "custLinFactY", "custLinFactNeighborX", "custLinFactNeighborY", "custRadScaleRad", "custRadScaleInc"];

const TURNS: [&str; 5] = ["custAng", "custFlipHor", "custFlipVert", "custScaleX", "custScaleY"];

/// The data part with every shape where the layout puts it; `None` if none was moved by hand.
pub fn unmoved(data: &[u8]) -> Option<Vec<u8>> {
    let mut root = parse(data).ok()?.root;
    let points = root.child_mut(Local("ptLst"))?;
    let links: HashSet<String> = points
        .elements()
        .filter(|p| matches!(kind(p), "parTrans" | "sibTrans"))
        .filter_map(|p| p.attr_local("modelId"))
        .map(str::to_string)
        .collect();
    let mut moved = false;
    for pt in points.elements_mut() {
        let Some(set) = pt.child_mut(Local("prSet")) else { continue };
        // An arrow was turned and stretched for the place it had.
        let arrow = set.attr_local("presAssocID").is_some_and(|d| links.contains(d));
        let had = set.attrs.len();
        set.attrs.retain(|a| !(MOVES.contains(&a.0.as_str()) || arrow && TURNS.contains(&a.0.as_str())));
        moved |= set.attrs.len() != had;
    }
    moved.then(|| written(&root))
}

fn written(root: &El) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{}", root.to_xml()).into_bytes()
}

/// The items whose text each box of the drawing shows, in the order of the drawing: an item can be
/// in several, and one in none of them isn't seen.
pub fn boxes(data: &[u8], layout: &[u8]) -> Option<Vec<Vec<String>>> {
    let (root, layout) = (parse(data).ok()?.root, parse(layout).ok()?.root);
    let room = Room::default();
    let made = expand(&root, &layout, &room)?;
    let shown = |m: &crate::read::diagram::Made<'_>| -> Vec<String> {
        m.shows.iter().filter(|p| matches!(kind(p), "node" | "asst")).filter_map(|p| p.attr_local("modelId")).map(str::to_string).collect()
    };
    Some(made.iter().filter(|m| m.writes()).map(shown).filter(|b| !b.is_empty()).collect())
}

/// A point with text in it is no longer a prompt to write there.
fn unprompt(pt: &mut El) {
    let empty = pt.child(Local("t")).is_none_or(|t| letters(t).is_empty());
    if let Some(set) = pt.child_mut(Local("prSet")).filter(|_| !empty) {
        set.remove_attr("phldr");
    }
}

/// The points under each other.
struct Tree<'a> {
    doc: &'a str,
    items: Vec<(usize, &'a El)>,
}

fn kind(pt: &El) -> &str {
    pt.attr_local("type").unwrap_or("node")
}

fn is_parent(cxn: &El) -> bool {
    cxn.attr_local("type").unwrap_or("parOf") == "parOf"
}

impl<'a> Tree<'a> {
    fn read(root: &'a El) -> Option<Tree<'a>> {
        let points: HashMap<&str, &El> =
            root.child(Local("ptLst"))?.children(Local("pt")).filter_map(|p| Some((p.attr_local("modelId")?, p))).collect();
        let doc = root.child(Local("ptLst"))?.children(Local("pt")).find(|p| kind(p) == "doc")?.attr_local("modelId")?;
        let mut under: HashMap<&str, Vec<(u32, &El)>> = HashMap::new();
        for c in root.child(Local("cxnLst"))?.children(Local("cxn")).filter(|c| is_parent(c)) {
            let (Some(from), Some(to)) = (c.attr_local("srcId"), c.attr_local("destId").and_then(|d| points.get(d))) else { continue };
            let order = c.attr_local("srcOrd").and_then(value::to_u32_lossy).unwrap_or(0);
            under.entry(from).or_default().push((order, to));
        }
        for kids in under.values_mut() {
            kids.sort_by_key(|k| k.0);
        }
        let mut items = vec![];
        let mut seen = HashSet::from([doc]);
        let mut stack: Vec<(usize, &El)> = under.get(doc).into_iter().flatten().rev().map(|k| (0, k.1)).collect();
        while let Some((level, pt)) = stack.pop() {
            let id = pt.attr_local("modelId")?;
            // A point that hangs from two, or from itself, is nothing an outline can say.
            if !matches!(kind(pt), "node" | "asst") || !seen.insert(id) || level > MAX_LEVEL {
                return None;
            }
            items.push((level, pt));
            stack.extend(under.get(id).into_iter().flatten().rev().map(|k| (level + 1, k.1)));
        }
        Some(Tree { doc, items })
    }
}

/// New identifiers, different from all the ones there are.
struct Ids {
    used: HashSet<String>,
    seed: u64,
}

impl Ids {
    fn of(root: &El, items: &[Item]) -> Ids {
        let mut used = HashSet::new();
        let mut seed = DefaultHasher::new();
        for list in ["ptLst", "cxnLst"] {
            for e in root.child(Local(list)).into_iter().flat_map(El::elements) {
                if let Some(id) = e.attr_local("modelId") {
                    id.hash(&mut seed);
                    used.insert(id.to_string());
                }
            }
        }
        for i in items {
            i.text.hash(&mut seed);
        }
        Ids { used, seed: seed.finish() }
    }

    fn make(&mut self) -> String {
        loop {
            let half = |salt: u8| {
                let mut h = DefaultHasher::new();
                (self.seed, salt).hash(&mut h);
                h.finish()
            };
            let (a, b) = (half(0), half(1));
            self.seed = self.seed.wrapping_add(1);
            let id = format!(
                "{{{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}}}",
                a >> 32,
                (a >> 16) & 0xffff,
                a & 0xfff,
                0x8000 | ((b >> 48) & 0x3fff),
                b & 0xffff_ffff_ffff
            );
            if self.used.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// Leaves in the data the points of `items`, in their places.
fn rebuild(root: &mut El, items: &[Item], p: &str, ids: &mut Ids) -> Option<()> {
    let tree = Tree::read(root)?;
    let doc = tree.doc.to_string();
    let had: HashMap<String, usize> = tree.items.iter().filter_map(|(l, e)| Some((e.attr_local("modelId")?.to_string(), *l))).collect();
    let tag = |n: &str| if p.is_empty() { n.to_string() } else { format!("{p}:{n}") };

    // Where each one hangs, and in what place.
    let mut path: Vec<String> = vec![doc];
    let mut count: HashMap<String, u32> = HashMap::new();
    let mut place: HashMap<String, (String, u32)> = HashMap::new();
    let mut order: Vec<(String, Option<&Item>)> = vec![];
    for item in items {
        if item.level + 1 > path.len() || item.level > MAX_LEVEL {
            return None;
        }
        let new = item.id.is_empty();
        let id = if new { ids.make() } else { item.id.clone() };
        if !new && !had.contains_key(&id) {
            return None;
        }
        path.truncate(item.level + 1);
        let up = path.last()?.clone();
        let n = count.entry(up.clone()).or_default();
        if place.insert(id.clone(), (up, *n)).is_some() {
            return None;
        }
        *n += 1;
        path.push(id.clone());
        order.push((id, new.then_some(item)));
    }

    // The connections: those of the points that stay, with their transitions.
    let mut gone: HashSet<String> = had.keys().filter(|id| !place.contains_key(*id)).cloned().collect();
    let lost = gone.clone();
    let list = root.child_mut(Local("cxnLst"))?;
    list.children.retain(|n| {
        let Node::El(c) = n else { return true };
        if !is_parent(c) || !c.attr_local("destId").is_some_and(|d| lost.contains(d)) {
            return true;
        }
        gone.extend(["parTransId", "sibTransId"].iter().filter_map(|a| c.attr_local(a)).map(str::to_string));
        false
    });
    for c in list.elements_mut().filter(|c| is_parent(c)) {
        if let Some((up, n)) = c.attr_local("destId").and_then(|d| place.get(d)) {
            c.set_attr("srcId", up);
            c.set_attr("srcOrd", n);
        }
    }
    let list = root.child_mut(Local("ptLst"))?;
    list.children.retain(|n| !matches!(n, Node::El(e) if e.attr_local("modelId").is_some_and(|i| gone.contains(i))));

    // The new ones, each written like the one before it in its level.
    for (k, (id, new)) in order.iter().enumerate() {
        let Some(new) = new else { continue };
        let like = (0..k)
            .rev()
            .take_while(|j| items.get(*j).is_some_and(|i| i.level >= new.level))
            .find(|j| items.get(*j).is_some_and(|i| i.level == new.level));
        let like = like.or_else(|| {
            (0..items.len()).find(|j| *j != k && order.get(*j).is_some_and(|o| o.1.is_none()) && items.get(*j).is_some_and(|i| i.level == new.level))
        });
        let like = like.and_then(|j| order.get(j)).map(|o| o.0.as_str());
        let list = root.child_mut(Local("ptLst"))?;
        let at = like.and_then(|l| list.children.iter().position(|n| matches!(n, Node::El(e) if e.attr_local("modelId") == Some(l))));
        let model = at.and_then(|i| list.children.get(i)).and_then(|n| if let Node::El(e) = n { Some(e.clone()) } else { None });
        let mut set = El::new(tag("prSet"));
        if let Some(c) = model.as_ref().and_then(|m| m.child(Local("prSet"))).and_then(|s| s.attr_local("custT")) {
            set.set_attr("custT", c);
        }
        // And looking like most of them.
        let level: HashSet<&str> =
            order.iter().zip(items).filter(|(o, i)| o.1.is_none() && i.level == new.level).map(|(o, _)| o.0.as_str()).collect();
        let look = common(list.elements().filter(|e| e.attr_local("modelId").is_some_and(|i| level.contains(i))), &["style"], &[]);
        let fill = look.as_ref().and_then(|l| l.child(Local("spPr"))).cloned().unwrap_or_else(|| El::new(tag("spPr")));
        set.children.extend(look.as_ref().and_then(|l| l.child(Local("prSet"))).into_iter().flat_map(|s| s.children.clone()));
        let mut text = model.as_ref().and_then(|m| m.child(Local("t"))).cloned().unwrap_or_else(|| blank(&tag("t")));
        set_text(&mut text, &new.text);
        unlink(&mut text);
        let mut pt = El::new(tag("pt")).with_attr("modelId", id);
        if new.assistant {
            pt.set_attr("type", "asst");
        }
        let pt = pt.with_child(set).with_child(fill).with_child(text);
        let (cxn, par, sib) = (ids.make(), ids.make(), ids.make());
        let trans = |id: &str, kind: &str| {
            El::new(tag("pt"))
                .with_attr("modelId", id)
                .with_attr("type", kind)
                .with_attr("cxnId", &cxn)
                .with_child(El::new(tag("prSet")))
                .with_child(El::new(tag("spPr")))
                .with_child(blank(&tag("t")))
        };
        let end = at.map_or_else(
            || list.children.iter().position(|n| matches!(n, Node::El(e) if kind(e) == "pres")).unwrap_or(list.children.len()),
            |i| i + 1,
        );
        let three = [pt, trans(&par, "parTrans"), trans(&sib, "sibTrans")];
        list.children.splice(end..end, three.into_iter().map(Node::El));
        let (up, n) = place.get(id)?;
        let cxn = El::new(tag("cxn"))
            .with_attr("modelId", &cxn)
            .with_attr("srcId", up)
            .with_attr("destId", id)
            .with_attr("srcOrd", n)
            .with_attr("destOrd", 0)
            .with_attr("parTransId", &par)
            .with_attr("sibTransId", &sib);
        root.child_mut(Local("cxnLst"))?.children.insert(0, Node::El(cxn));
    }
    Some(())
}

/// An empty text.
fn blank(name: &str) -> El {
    let p = El::new("a:p").with_child(El::new("a:endParaRPr"));
    El::new(name).with_child(El::new("a:bodyPr")).with_child(El::new("a:lstStyle")).with_child(p)
}

/// A link is of the text it was put on, not of the one written like it.
fn unlink(el: &mut El) {
    el.children.retain(|n| !matches!(n, Node::El(e) if matches!(e.local(), "hlinkClick" | "hlinkHover")));
    el.elements_mut().for_each(unlink);
}

/// What most of these points look like: one with only that of them, which are the elements `parts`
/// and the attributes `sizes` of its properties, and its fill and line but not its picture.
fn common<'a>(points: impl Iterator<Item = &'a El>, parts: &[&str], sizes: &[&str]) -> Option<El> {
    let mut all: Vec<(String, El, usize)> = vec![];
    for p in points {
        let mut set = p.child(Local("prSet")).cloned().unwrap_or_default();
        set.attrs.retain(|a| sizes.contains(&a.0.as_str()));
        set.children.retain(|n| matches!(n, Node::El(e) if parts.contains(&e.local())));
        let mut shape = p.child(Local("spPr")).cloned();
        if let Some(s) = &mut shape {
            s.children.retain(|n| matches!(n, Node::El(e) if !matches!(e.local(), "xfrm" | "blipFill")));
        }
        let mut look = El::new("look");
        look.push(El { name: "prSet".into(), ..set });
        look.children.extend(shape.map(Node::El));
        let key = look.to_xml();
        match all.iter_mut().find(|a| a.0 == key) {
            Some(a) => a.2 += 1,
            None => all.push((key, look, 1)),
        }
    }
    let most = all.iter().map(|a| a.2).max()?;
    all.into_iter().find(|a| a.2 == most).map(|a| a.1)
}

/// Makes the drawing points again, each with what its author had given it.
fn draw(root: &mut El, layout: &El, p: &str, ids: &mut Ids) -> Option<()> {
    struct New {
        id: String,
        /// A point to add, if it was not there.
        pt: Option<El>,
        label: Option<String>,
        hidden: bool,
        parent: Option<usize>,
        shows: Vec<String>,
    }
    let tag = |n: &str| if p.is_empty() { n.to_string() } else { format!("{p}:{n}") };
    let id_of = |e: &El| e.attr_local("modelId").unwrap_or("").to_string();
    let room = Room::default();
    let made = expand(root, layout, &room)?;
    let mut new: Vec<New> = vec![];
    for m in &made {
        let id = m.old.map_or_else(|| ids.make(), id_of);
        let pt = m.old.is_none().then(|| {
            let mut set = El::new(tag("prSet")).with_attr("presAssocID", id_of(m.data)).with_attr("presName", m.name);
            let alike = made.iter().filter(|o| o.name == m.name && kind(o.data) == kind(m.data)).filter_map(|o| o.old);
            let look = common(alike, &[], &["custScaleX", "custScaleY"]);
            set.attrs.extend(look.as_ref().and_then(|l| l.child(Local("prSet"))).into_iter().flat_map(|s| s.attrs.clone()));
            if let Some(vars) = m.def.child(Local("varLst")) {
                set.push(El { name: tag("presLayoutVars"), ..renamed(vars, p) });
            }
            let fill = look.as_ref().and_then(|l| l.child(Local("spPr"))).cloned().unwrap_or_else(|| El::new(tag("spPr")));
            El::new(tag("pt")).with_attr("modelId", &id).with_attr("type", "pres").with_child(set).with_child(fill)
        });
        new.push(New { id, pt, label: m.label.clone(), hidden: m.hidden, parent: m.parent, shows: m.shows.iter().map(|e| id_of(e)).collect() });
    }
    let whose = layout.attr_local("uniqueId").unwrap_or("").to_string();

    // Those with a label are numbered in the order of the drawing; one that isn't seen goes with the
    // one before it.
    let mut total: HashMap<&str, usize> = HashMap::new();
    let mut numbers: HashMap<&str, Option<(&str, usize)>> = HashMap::new();
    for n in &new {
        let label = n.label.as_deref().map(|l| {
            let count = total.entry(l).or_default();
            if !n.hidden {
                *count += 1;
            }
            (l, count.saturating_sub(1))
        });
        numbers.insert(&n.id, label);
    }

    let list = root.child_mut(Local("ptLst"))?;
    list.children.retain(|n| !matches!(n, Node::El(e) if kind(e) == "pres" && !e.attr_local("modelId").is_some_and(|i| numbers.contains_key(i))));
    list.children.extend(new.iter().filter_map(|n| n.pt.clone()).map(Node::El));
    for pt in list.elements_mut() {
        let Some(number) = pt.attr_local("modelId").and_then(|i| numbers.get(i)) else { continue };
        let set = pt.child_mut(Local("prSet"))?;
        match number {
            Some((label, at)) => {
                set.set_attr("presStyleLbl", label);
                set.set_attr("presStyleIdx", at);
                set.set_attr("presStyleCnt", total.get(label).copied().unwrap_or(0));
            }
            None => {
                set.remove_attr("presStyleLbl");
                set.remove_attr("presStyleIdx");
                set.set_attr("presStyleCnt", 0);
            }
        }
    }

    // Who shows what, and what is under what: a connection that stays keeps its identifier.
    let mut want: HashMap<(&str, &str, &str), (usize, usize)> = HashMap::new();
    let mut order: Vec<(&str, &str, &str)> = vec![];
    let mut shown: HashMap<&str, usize> = HashMap::new();
    let mut kids: HashMap<usize, usize> = HashMap::new();
    for n in &new {
        for (k, of) in n.shows.iter().enumerate() {
            let at = shown.entry(of).or_default();
            order.push(("presOf", of, &n.id));
            want.insert(("presOf", of, &n.id), (*at, k));
            *at += 1;
        }
    }
    for n in &new {
        if let Some((k, up)) = n.parent.and_then(|k| Some((k, new.get(k)?))) {
            let at = kids.entry(k).or_default();
            order.push(("presParOf", &up.id, &n.id));
            want.insert(("presParOf", &up.id, &n.id), (*at, 0));
            *at += 1;
        }
    }
    let list = root.child_mut(Local("cxnLst"))?;
    let mut there: HashSet<(String, String, String)> = HashSet::new();
    list.children.retain_mut(|n| {
        let Node::El(c) = n else { return true };
        let key = (c.attr_local("type").unwrap_or(""), c.attr_local("srcId").unwrap_or(""), c.attr_local("destId").unwrap_or(""));
        if !key.0.starts_with("pres") {
            return true;
        }
        let Some((from, to)) = want.get(&key).copied() else { return false };
        if !there.insert((key.0.into(), key.1.into(), key.2.into())) {
            return false;
        }
        c.set_attr("srcOrd", from);
        c.set_attr("destOrd", to);
        true
    });
    for key in order {
        let (kind, from, to) = key;
        if there.contains(&(kind.to_string(), from.to_string(), to.to_string())) {
            continue;
        }
        let (a, b) = want.get(&key)?;
        list.push(
            El::new(tag("cxn"))
                .with_attr("modelId", ids.make())
                .with_attr("type", kind)
                .with_attr("srcId", from)
                .with_attr("destId", to)
                .with_attr("srcOrd", a)
                .with_attr("destOrd", b)
                .with_attr("presId", &whose),
        );
    }
    Some(())
}

/// `el` with the prefix the data part uses for its own names.
fn renamed(el: &El, p: &str) -> El {
    let mut el = el.clone();
    el.name = if p.is_empty() { el.local().to_string() } else { format!("{p}:{}", el.local()) };
    el.attrs.retain(|a| !a.0.starts_with("xmlns"));
    for n in &mut el.children {
        if let Node::El(e) = n {
            *e = renamed(e, p);
        }
    }
    el
}

/// A letter of a text, and the paragraph and the piece of it where it is (the end of a paragraph is
/// in none).
type Letter = (char, usize, Option<usize>);

/// The letters of a text, with its breaks and the ends of its paragraphs but the last.
fn letters(t: &El) -> Vec<Letter> {
    let mut out = vec![];
    for (k, p) in t.children(Local("p")).enumerate() {
        if k > 0 {
            out.push(('\n', k, None));
        }
        for (i, e) in p.elements().enumerate() {
            match e.local() {
                "pPr" | "endParaRPr" => {}
                "br" => out.push((BREAK, k, Some(i))),
                "r" | "fld" => out.extend(e.child_text(Local("t")).iter().flat_map(|t| t.chars()).map(|c| (c, k, Some(i)))),
                _ => out.push((OBJECT, k, Some(i))),
            }
        }
    }
    out
}

/// Changes the text; the letters that stay keep their format, and the new ones take that of the
/// letter before them, or of the one after at the start of a line.
fn set_text(t: &mut El, text: &str) {
    let old = letters(t);
    // What can't be written in XML is left out.
    let new: Vec<char> = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t' | &BREAK)).collect();
    if old.iter().map(|l| l.0).eq(new.iter().copied()) {
        return;
    }
    let paragraphs: Vec<El> = t.children(Local("p")).cloned().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a.0 == **b).count();
    let tail = old.iter().skip(head).rev().zip(new.iter().skip(head).rev()).take_while(|(a, b)| a.0 == **b).count();
    // The piece whose format a new letter takes: words, and not what surrounds them.
    let words = |l: &&Letter| l.2.and_then(|i| paragraphs.get(l.1)?.elements().nth(i)).is_some_and(|e| e.local() == "r");
    let (before, after) = (old.iter().take(head).rev().find(words), old.iter().skip(head).find(words));
    let first = head > 0 && old.get(head - 1).is_some_and(|l| matches!(l.0, '\n' | BREAK));
    let like = if first { after.or(before) } else { before.or(after) }.copied();
    let mut all: Vec<Letter> = old.iter().take(head).copied().collect();
    let mut at = all.last().map_or(0, |l| l.1);
    for c in new.iter().take(new.len() - tail).skip(head) {
        // The end of a paragraph starts one like the one it ends.
        all.push((*c, at, like.filter(|_| *c != '\n').and_then(|l| l.2)));
        at = all.last().map_or(0, |l| l.1);
    }
    let added = head..all.len();
    all.extend(old.iter().skip(old.len() - tail));

    let ending = paragraphs.iter().rev().find_map(|p| p.child(Local("endParaRPr")));
    let start = |k: usize| {
        let p = paragraphs.get(k);
        let mut el = El::new(p.map_or("a:p", |p| p.name.as_str()));
        el.children.extend(p.and_then(|p| p.child(Local("pPr"))).cloned().map(Node::El));
        el
    };
    let a = paragraphs.first().map_or("a", |p| p.prefix()).to_string();
    let tag = |n: &str| if a.is_empty() { n.to_string() } else { format!("{a}:{n}") };
    let mut out = vec![start(0)];
    // The piece being written, and where it came from.
    let mut piece: Option<((usize, usize), String)> = None;
    let close = |piece: &mut Option<((usize, usize), String)>, out: &mut Vec<El>| {
        let Some(((k, i), text)) = piece.take() else { return };
        let from = paragraphs.get(k).and_then(|p| p.elements().nth(i));
        let mut run = from.filter(|e| matches!(e.local(), "r" | "fld")).cloned().unwrap_or_else(|| {
            let mut run = El::new(tag("r"));
            if let Some(end) = ending {
                run.push(El { name: tag("rPr"), ..end.clone() });
            }
            run
        });
        run.children.retain(|n| !matches!(n, Node::El(e) if e.is(Local("t"))));
        run.push(El::new(tag("t")).with_text(text));
        if let Some(p) = out.last_mut() {
            p.push(run);
        }
    };
    for (n, (c, k, i)) in all.iter().enumerate() {
        let new = added.contains(&n);
        // A new letter's piece is in the paragraph of the one it is like.
        let from = match (new, like) {
            (true, Some(l)) => (l.1, l.2.unwrap_or(usize::MAX)),
            _ => (*k, i.unwrap_or(usize::MAX)),
        };
        let own = || paragraphs.get(*k).and_then(|p| p.elements().nth(i.unwrap_or(usize::MAX)));
        match *c {
            '\n' => {
                close(&mut piece, &mut out);
                out.push(start(*k));
            }
            BREAK | OBJECT if !new => {
                close(&mut piece, &mut out);
                if let (Some(p), Some(e)) = (out.last_mut(), own()) {
                    p.push(e.clone());
                }
            }
            BREAK => {
                close(&mut piece, &mut out);
                let mut br = El::new(tag("br"));
                let format = paragraphs.get(from.0).and_then(|p| p.elements().nth(from.1)).and_then(|r| r.child(Local("rPr")));
                br.children.extend(format.cloned().map(Node::El));
                if let Some(p) = out.last_mut() {
                    p.push(br);
                }
            }
            OBJECT => {}
            c => match &mut piece {
                Some((of, text)) if *of == from => text.push(c),
                _ => {
                    close(&mut piece, &mut out);
                    piece = Some((from, c.into()));
                }
            },
        }
    }
    close(&mut piece, &mut out);
    // The last paragraph ends as the last one did; an empty one keeps the format of what it had.
    let format = |e: &El| e.child(Local("rPr")).map(|r| El { name: tag("endParaRPr"), ..r.clone() });
    let end = ending.cloned().or_else(|| like.and_then(|l| paragraphs.get(l.1)?.elements().nth(l.2?)).and_then(format));
    if let Some(p) = out.last_mut() {
        p.children.extend(end.map(Node::El));
    }
    t.children.retain(|n| !matches!(n, Node::El(e) if e.is(Local("p"))));
    t.children.extend(out.into_iter().map(Node::El));
}

#[cfg(test)]
mod tests;
