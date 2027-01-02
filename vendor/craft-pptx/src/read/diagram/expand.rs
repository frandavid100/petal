//! Makes a diagram's presentation points from its layout definition, as PowerPoint does when the
//! outline changes: a tree with a point for each layout node the definition gives for the data.

use std::collections::{HashMap, HashSet};

use craft_xml::{El, Local, value};

use super::{Kind, Layout, MAX_DEPTH, MAX_NODES, Node, Point, Room};

/// A presentation point to write.
pub(crate) struct Made<'a> {
    pub def: &'a El,
    pub name: &'a str,
    /// The data point it is for.
    pub data: &'a El,
    /// The one of the file it goes on being, with what its author gave it.
    pub old: Option<&'a El>,
    pub parent: Option<usize>,
    /// The data points whose text it shows.
    pub shows: Vec<&'a El>,
    /// The colours and effects it takes from the diagram's style, if it draws something.
    pub label: Option<String>,
    /// It has a shape, but only for its text or for others to go by.
    pub hidden: bool,
    /// What places it, and the shape it has, as the branches of the definition give them.
    alg: Option<&'a El>,
    shape: Option<&'a El>,
}

/// The presentation points of `data`, each after its parent; `None` if there is no layout, or too
/// many of them.
pub(crate) fn expand<'a>(data: &'a El, layout: &'a El, room: &'a Room) -> Option<Vec<Made<'a>>> {
    let (mut l, _) = Layout::read(data, layout, room)?;
    let doc = l.points.iter().position(|p| p.kind == Kind::Doc)?;
    // The old points, by what they are: the same node for the same data, in their order.
    let mut old: HashMap<(&str, usize), Vec<usize>> = HashMap::new();
    for (i, p) in l.points.iter().enumerate().rev() {
        let name = p.el.child(Local("prSet")).and_then(|s| s.attr_local("presName"));
        if let Some((name, of)) = name.zip(p.of) {
            old.entry((name, of)).or_default().push(i);
        }
    }
    let mut x = Expander { old, made: vec![], full: true };
    x.node(&mut l, layout.child(Local("layoutNode"))?, doc, None, 0);
    let mut made = x.made;
    for i in 0..made.len() {
        finish(&l, &mut made, i);
    }
    x.full.then_some(made)
}

impl Made<'_> {
    /// Is it a box for text, and not one that only has the same text as another?
    pub fn writes(&self) -> bool {
        self.by("tx")
    }

    /// Is it placed by `alg`?
    fn by(&self, alg: &str) -> bool {
        self.alg.and_then(|a| a.attr_local("type")) == Some(alg)
    }

    /// Does it have a shape of its own? Others only arrange what they have inside, or leave a gap.
    fn draws(&self) -> bool {
        self.shape.and_then(|s| s.attr_local("type")).is_some_and(|t| !t.is_empty())
    }
}

/// What is known of a node once all of them are made.
fn finish(l: &Layout<'_>, made: &mut [Made<'_>], i: usize) {
    let up = made.get(i).and_then(|m| m.parent).and_then(|p| made.get(p)).filter(|p| p.by("conn")).and_then(|p| p.label.clone());
    let Some(m) = made.get_mut(i) else { return };
    if m.parent.is_none() {
        // The first one is always for the whole document.
        if m.shows.is_empty() {
            m.shows.push(m.data);
        }
    } else if m.shape.is_some() && !m.draws() {
        // One with no shape has no text, even if its definition says so.
        m.shows.clear();
    } else if m.by("tx") && !speaks(m.def) {
        // With nothing said of its text, a box for text has its own point's.
        m.shows.push(m.data);
    }
    if !m.draws() {
        return;
    }
    m.hidden = m.shape.and_then(|s| s.attr_local("hideGeom")).and_then(value::to_bool).unwrap_or(false);
    let depth = l.nodes.get(i).and_then(|n| n.data).map_or(1, |p| l.depth(p)).clamp(1, 4);
    let flat = || {
        let dim = |p: &&El| p.attr_local("type") == Some("dim");
        m.alg.and_then(|a| a.children(Local("param")).find(dim)).and_then(|p| p.attr_local("val")) == Some("1D")
    };
    m.label = m.def.attr_local("styleLbl").filter(|s| !s.is_empty()).map(str::to_string).or_else(|| {
        // The text of a connector looks like it.
        up.filter(|_| m.by("tx")).or_else(|| {
            Some(match m.data.attr_local("type").unwrap_or("node") {
                "asst" => format!("asst{}", (depth - 1).max(1)),
                "parTrans" => format!("parChTrans1D{depth}"),
                _ if m.by("conn") => if flat() { "sibTrans1D1" } else { "sibTrans2D1" }.into(),
                "sibTrans" => if flat() { "sibTrans1D1" } else { "sibTrans2D1" }.into(),
                _ => format!("node{depth}"),
            })
        })
    });
}

struct Expander<'a> {
    old: HashMap<(&'a str, usize), Vec<usize>>,
    made: Vec<Made<'a>>,
    /// Nothing has been left out.
    full: bool,
}

impl<'a> Expander<'a> {
    fn node(&mut self, l: &mut Layout<'a>, def: &'a El, ctx: usize, parent: Option<usize>, depth: usize) {
        if l.nodes.len() >= MAX_NODES || depth > MAX_DEPTH {
            self.full = false;
            return;
        }
        let Some(data) = l.points.get(ctx).map(|p| p.el) else { return };
        let name = def.attr_local("name").unwrap_or("");
        let old = self.old.get_mut(&(name, ctx)).and_then(Vec::pop);
        let point = old.unwrap_or_else(|| {
            l.points.push(Point { el: def, kind: Kind::Pres, parent: None, children: vec![], height: 0, of: Some(ctx) });
            l.points.len() - 1
        });
        let i = l.nodes.len();
        l.nodes.push(Node {
            alg: def.child(Local("alg")).and_then(|a| a.attr_local("type")).unwrap_or(""),
            ..Node::new(i, point, Some(ctx), def, parent)
        });
        let old = old.and_then(|p| l.points.get(p)).map(|p| p.el);
        self.made.push(Made { def, name, data, old, parent, shows: vec![], label: None, hidden: false, alg: None, shape: None });
        self.body(l, def, ctx, i, depth);
    }

    /// What `body` (a node, a loop or a branch) has for the point `ctx`, under node `i`.
    fn body(&mut self, l: &mut Layout<'a>, body: &'a El, ctx: usize, i: usize, depth: usize) {
        if depth > MAX_DEPTH || !self.full {
            self.full = false;
            return;
        }
        for e in body.elements() {
            match e.local() {
                "layoutNode" => self.node(l, e, ctx, Some(i), depth + 1),
                "forEach" => {
                    let to = e.attr_local("ref").filter(|r| !r.is_empty());
                    let e = to.and_then(|r| l.loops.get(r)).copied().unwrap_or(e);
                    let step = e.attr_local("step").and_then(|s| s.parse::<i32>().ok()).unwrap_or(1).unsigned_abs().max(1) as usize;
                    for q in l.axis(ctx, e).into_iter().step_by(step) {
                        self.body(l, e, q, i, depth + 1);
                    }
                }
                "choose" => {
                    if let Some(b) = l.branch(i, e, Some(ctx)) {
                        self.body(l, b, ctx, i, depth + 1);
                    }
                }
                "presOf" if e.attr_local("axis").is_some_and(|a| !a.is_empty() && a != "none") => {
                    let mut seen = HashSet::new();
                    let shows = l.axis(ctx, e).into_iter().filter(|q| seen.insert(*q)).filter_map(|q| l.points.get(q)).map(|p| p.el);
                    if let Some(m) = self.made.get_mut(i) {
                        m.shows = shows.collect();
                    }
                }
                "alg" | "shape" => {
                    if let Some(m) = self.made.get_mut(i) {
                        *(if e.local() == "alg" { &mut m.alg } else { &mut m.shape }) = Some(e);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Does the definition say what text the node has, in any case?
fn speaks(body: &El) -> bool {
    body.elements().any(|e| match e.local() {
        "presOf" => true,
        "choose" | "if" | "else" => speaks(e),
        _ => false,
    })
}
