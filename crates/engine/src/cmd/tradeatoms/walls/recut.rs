//! A hosted opening owns its cut (Q6960).
//!
//! The build cuts each door's and window's opening into its wall's body: the wall is the boxes
//! between its openings, under its sills and over its heads. A door or window moved, scaled,
//! rotated or resized after the build used to leave that cut where it was built: the wall stayed
//! solid behind part of the glass (and open where the unit no longer stood), while the wall's own
//! pieces were laid round the unit as it stands. Now, after every command that changes a door or
//! window, and after a rebuild puts back the moves a person made:
//!
//! - **Every wall piece the opening overlaps is cut again**, as it stood before and as it stands
//!   now: each door and window standing in the wall's body (its frame along the wall, inside its
//!   faces) is cut to its outline as it stands now, a door from the floor.
//! - **An old opening is closed where no opening remains**: a hole in the wall that a changed
//!   door or window stood in, and that no door or window stands in now, is filled.
//! - **The wall's other holes stay as they are**: an opening that holds no door or window (a
//!   cased opening), one a unit stands beside (a frame against the face, built apart), a step in
//!   the wall's top.
//!
//! `bim.walls.recut` does the same for walls named or selected (every built wall, with none), from
//! the doors and windows that stand in them now: an edit made before this pass existed is put
//! right. The wall keeps a note of the re-cut and its rule; its trade pieces follow by the wall
//! pass ([`super::super::wallfollow`]), which sees its body changed.
//!
//! **A thing set through a wall owns its cut too (Q6989).** A through-wall unit's sleeve, a
//! louver, a vent, a scupper or overflow, a sleeve: an element made to pass through a wall (its
//! part, kind, type or name holds one of `openings.through_wall_words`; the parts
//! `openings.through_wall_not` lists, the building's own and the hosted openings, never) whose
//! body passes through a wall's or parapet's whole thickness (within
//! `openings.through_wall_face_in` of both faces) has
//! every line of that body open at its outline, closed round it. The re-cut and every command
//! that adds, moves, resizes or erases such a thing cut it as it stands now, and the cut stays
//! when the wall's doors and windows are cut again. A cut splits only the boxes of the body the
//! thing passes through, each along its own axis, and the body keeps them as they stood
//! ([`THROUGH_KEY`]): the layouts read the body with them put back whole ([`layout_mesh`]), since
//! its framing, board, sheathing and finishes are laid round the thing itself, so the cut lays
//! none of the wall's pieces or the room's finishes again, and a door's or window's opening a cut
//! runs into reads as it was. Nothing here panics; every scan is capped.

use std::collections::HashSet;
use std::sync::Arc;

use super::*;

/// Most changed objects looked at in one command; more is a build or a load, not an edit.
const MAX_CHANGED: usize = 100_000;
/// Most walls re-cut in one pass.
const MAX_RECUT: usize = 50_000;
/// How far round a changed door or window (inches) its walls are looked for.
const NEAR_IN: f64 = 24.0;
/// The prop that notes a re-cut on the wall.
pub(crate) const NOTE_KEY: &str = "openings_cut";

/// The prop that keeps the cuts of things set through a body (Q6989): `{cuts: [[ax, ay, bx, by,
/// z0, z1], …], boxes: [[ax, ay, bx, by, t, z0, z1], …]}`, each cut's ends on its line of the body
/// in plan, its bottom and top, and each box of the body a cut split as it stood (its centreline's
/// ends, thickness, bottom and top; drawing units).
pub(crate) const THROUGH_KEY: &str = "through_openings";
/// Most cuts of things one body keeps, and most things looked at in a model.
const MAX_THROUGH: usize = 2_000;
const MAX_THINGS_ALL: usize = 400_000;
/// Most boxes of one thing's body looked at one by one (more: its extents).
const MAX_THING_BOXES: usize = 64;
/// The parts whose bodies a thing set through is cut out of.
pub(crate) const BODY_PARTS: [&str; 3] = ["wall", "parapet", "roof-wall"];

/// The rule every cut of a thing set through a wall cites.
pub(crate) const THROUGH_RULE: &str = "a thing set through a wall owns its cut: a through-wall unit's sleeve, a louver, a vent, a scupper or a sleeve whose body passes through a wall's or parapet's whole thickness has the body open at its outline and closed round it, kept when the wall's other openings are cut again; its framing and layers are laid round the thing itself, so the cut is no opening the layout frames again (Q6989)";

/// The rule every re-cut cites.
pub(crate) const RULE: &str = "a hosted opening owns its cut: whenever a door or window is moved, scaled, rotated, re-typed or resized, every wall piece it stands in is cut to its outline as it stands now, and an old opening is closed where no opening remains (Q6960)";

/// What a pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recut {
    /// Walls looked at.
    pub walls: usize,
    /// Walls whose body was cut again.
    pub recut: usize,
    /// Openings cut that were not there (or not that size), and holes closed.
    pub opened: usize,
    pub closed: usize,
    /// Of those, the cuts of things set through the walls (Q6989).
    pub through_opened: usize,
    pub through_closed: usize,
    /// Walls left as they are, and why (handle, why).
    pub skipped: Vec<(Handle, &'static str)>,
}

/// A wall body cut again: the new mesh (none: it stands as it is, only its record of the cuts of
/// things through it changes), the openings it has that it did not, the holes it had that it has
/// not, and the cuts of things set through it as it keeps them now.
struct Cutting {
    mesh: Option<Mesh>,
    opened: usize,
    closed: usize,
    through: Kept,
    through_opened: usize,
    through_closed: usize,
}

/// What the rules say a thing set through a wall is (Q6989): the parts never one, and how near
/// (inches) each face of a wall its body must reach.
#[derive(Clone, Debug)]
pub(crate) struct Through {
    not: HashSet<String>,
    /// The words that name a thing made to pass through a wall, each ` word ` (normalized).
    words: Vec<String>,
    face_in: f64,
}

/// `text` lower case, every run of other characters than letters and digits one space, a space
/// each side (words are found whole).
fn normalized(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for c in text.chars().take(4_000) {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

/// What `e` is called: its build tags (part, kind, type, name) and the properties that name it.
fn names_of(e: &cadaddy_doc::Entity) -> String {
    let x = &e.common.xdata;
    let mut text = String::new();
    if let Some(at) = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::super::super::wallgen::APP)) {
        for t in x.iter().skip(at + 1).take_while(|t| t.code != 1001).take(64) {
            text.push_str(&t.value);
            text.push(' ');
        }
    }
    let ps = props::read(x);
    for k in ["kind", "type", "name", "description", "family"] {
        if let Some(p) = ps.get(k) {
            text.push_str(&p.text());
            text.push(' ');
        }
    }
    normalized(&text)
}

impl Through {
    pub(crate) fn of(r: &Rules) -> Through {
        let not = r
            .list("openings.through_wall_not")
            .iter()
            .filter_map(Value::as_str)
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .take(256)
            .collect();
        let words =
            r.list("openings.through_wall_words").iter().filter_map(Value::as_str).map(normalized).filter(|w| w.trim().len() > 1).take(256).collect();
        Through { not, words, face_in: r.num("openings.through_wall_face_in", 0.5).clamp(0.0, 12.0) }
    }

    /// The shipped rules' (for a quick look at what a command changed).
    fn shipped() -> &'static Through {
        static SHIPPED: std::sync::OnceLock<Through> = std::sync::OnceLock::new();
        SHIPPED.get_or_init(|| Through::of(&Rules::default()))
    }

    /// Whether `e` may be a thing set through a wall, by what it is: a body named by one of the
    /// rules' words, of a part the rules do not list as never one; of a run (`mep`) or a device
    /// only what the layouts set in a wall (an equipment's, a terminal's, a device's body), never
    /// a pipe, duct, conduit or wire, nor a run's piece (a box, a ring, a stick: they stand in a
    /// wall, not through it).
    fn may_be(&self, e: &cadaddy_doc::Entity) -> bool {
        if !matches!(e.kind, EntityKind::Mesh(_)) {
            return false;
        }
        let Some(part) = super::super::super::wallgen::made_as(e).map(|p| p.trim().to_ascii_lowercase()) else { return false };
        if self.not.contains(&part) || self.words.is_empty() {
            return false;
        }
        // A run and its pieces first (the most elements of a model), by their tags alone.
        if matches!(part.as_str(), "mep" | "device")
            && (super::super::super::bimlook::made_tag(e, "part").is_some_and(|p| p.starts_with("atom:")) || super::super::in_wall_thing(e).is_none())
        {
            return false;
        }
        let names = names_of(e);
        let plural = |w: &str| format!("{}s ", w.trim_end());
        self.words.iter().any(|w| names.contains(w.as_str()) || names.contains(&plural(w)))
    }
}

/// The bodies of the things set through walls among `ents` (on the levels of `only`, every one
/// with none), by level: each thing's points the 8 corners of each box of its body (a body made of
/// boxes), else its extents' corners.
fn things_of<'a>(ents: impl Iterator<Item = &'a cadaddy_doc::Entity>, rule: &Through, only: Option<&HashSet<String>>, upf: f64) -> InWallIndex {
    let mut items: Vec<(String, InWall)> = Vec::new();
    for e in ents.take(MAX_ELEMENTS) {
        if items.len() >= MAX_THINGS_ALL {
            break;
        }
        if !rule.may_be(e) {
            continue;
        }
        let level = super::super::super::bspec::made_level(e).unwrap_or_default();
        if only.is_some_and(|o| !o.contains(&level.to_ascii_lowercase())) {
            continue;
        }
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let pts = thing_corners(m);
        let Some(first) = pts.first().copied() else { continue };
        let (lo, hi) = pts.iter().fold((first, first), |(lo, hi), p| {
            (Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)), Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)))
        });
        let what = super::super::super::wallgen::made_as(e).unwrap_or_default();
        items.push((level, InWall { what, pts, lo, hi, line: None, frame: None }));
    }
    InWallIndex::new(items, upf)
}

/// A thing's body as boxes, 8 corners each: the boxes of a body made of boxes, else its extents.
fn thing_corners(m: &Mesh) -> Vec<Vec3> {
    if boxes(m).is_some_and(|b| !b.is_empty() && b.len() <= MAX_THING_BOXES) && m.vertices.iter().all(|v| v.is_finite()) {
        return m.vertices.clone();
    }
    let mut pts = m.vertices.iter().filter(|v| v.is_finite()).take(MAX_ELEMENTS);
    let Some(first) = pts.next().copied() else { return Vec::new() };
    let (lo, hi) = pts.fold((first, first), |(lo, hi), p| {
        (Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)), Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)))
    });
    (0..8u8)
        .map(|i| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z }))
        .collect()
}

/// One line of a body's boxes: its axis (origin, direction, side 1's normal), thickness and the
/// boxes on it (along it from, to; bottom, top).
struct BodyLine {
    o: Vec2,
    u: Vec2,
    n: Vec2,
    t: f64,
    rects: Vec<(f64, f64, f64, f64)>,
    /// Each rect's box (its index in the boxes read).
    idx: Vec<usize>,
}

impl BodyLine {
    fn at(&self, s: f64) -> Vec2 {
        self.o + self.u * s
    }
}

/// A body's boxes by line (boxes of one thickness on one centreline are one line); a box of no
/// length is left as it is.
fn lines_of(bx: &[WBox]) -> (Vec<BodyLine>, Vec<WBox>) {
    let mut out: Vec<BodyLine> = Vec::new();
    let mut rest = Vec::new();
    for (i, b) in bx.iter().enumerate().take(MAX_PER_WALL) {
        let d = b.b - b.a;
        let l = d.len();
        if !(l.is_finite() && l > 1e-9) {
            rest.push(*b);
            continue;
        }
        let u = d * (1.0 / l);
        let tol = (b.t * 0.05).max(1e-4);
        let on = out.iter_mut().find(|ln| {
            (ln.t - b.t).abs() <= tol
                && (u.x * ln.u.y - u.y * ln.u.x).abs() < 0.02
                && (b.a - ln.o).dot(ln.n).abs() <= tol
                && (b.b - ln.o).dot(ln.n).abs() <= tol
        });
        match on {
            Some(ln) => {
                let (sa, sb) = ((b.a - ln.o).dot(ln.u), (b.b - ln.o).dot(ln.u));
                ln.rects.push((sa.min(sb), sa.max(sb), b.z0, b.z1));
                ln.idx.push(i);
            }
            None => out.push(BodyLine { o: b.a, u, n: u.perp(), t: b.t, rects: vec![(0.0, l, b.z0, b.z1)], idx: vec![i] }),
        }
    }
    (out, rest)
}

/// The solid of a stretch of wall from `s0` to `s1`, `zf` up to `zt`, less the openings `open`:
/// along the wall between every opening's ends, solid from its floor to its top less the openings
/// over that stretch; stretches with the same openings over them are one (as the build makes it).
fn solid_rects(open: &[Hole], s0: f64, s1: f64, zf: f64, zt: f64, tol: f64) -> Vec<(f64, f64, f64, f64)> {
    let mut stops: Vec<f64> = [s0, s1].into_iter().chain(open.iter().flat_map(|h| [h.s0, h.s1])).collect();
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() <= tol);
    let solid_at = |mid: f64| {
        let over = geo::merge(open.iter().filter(|h| h.s0 < mid && h.s1 > mid).map(|h| (h.z0, h.z1)).collect());
        let mut z = zf;
        let mut out: Vec<(f64, f64)> = Vec::new();
        for (lo, hi) in over.into_iter().chain(std::iter::once((zt, zt))) {
            if lo.min(zt) - z > tol {
                out.push((z, lo.min(zt)));
            }
            z = z.max(hi);
        }
        out
    };
    let mut rects: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut run: Option<(f64, f64, Vec<(f64, f64)>)> = None;
    let same =
        |a: &[(f64, f64)], b: &[(f64, f64)]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.0 - y.0).abs() <= tol && (x.1 - y.1).abs() <= tol);
    let flush = |r: (f64, f64, Vec<(f64, f64)>), rects: &mut Vec<(f64, f64, f64, f64)>| rects.extend(r.2.iter().map(|(z0, z1)| (r.0, r.1, *z0, *z1)));
    for pair in stops.windows(2).take(MAX_PER_WALL) {
        let &[p, q] = pair else { continue };
        if q - p <= tol {
            continue;
        }
        let solid = solid_at((p + q) / 2.0);
        match &mut run {
            Some((_, end, s)) if same(s, &solid) => *end = q,
            _ => {
                if let Some(r) = run.take() {
                    flush(r, &mut rects);
                }
                run = Some((p, q, solid));
            }
        }
    }
    if let Some(r) = run {
        flush(r, &mut rects);
    }
    rects
}

/// What a body keeps of the cuts of things set through it ([`THROUGH_KEY`]): each cut (`cuts`: its
/// ends on its line in plan, its bottom and top) and each box of the body a cut split, as it stood
/// (`boxes`: its centreline's ends, its thickness, bottom and top).
#[derive(Clone, Debug, Default)]
struct Kept {
    cuts: Vec<[f64; 6]>,
    boxes: Vec<WBox>,
}

impl Kept {
    fn of(e: &cadaddy_doc::Entity) -> Kept {
        let ps = props::read(&e.common.xdata);
        let Some(v) = ps.get(THROUGH_KEY).and_then(|p| serde_json::from_str::<Value>(p.text().trim()).ok()) else { return Kept::default() };
        let nums = |x: &Value| -> Option<Vec<f64>> {
            let a = x.as_array()?;
            let n: Vec<f64> = a.iter().filter_map(Value::as_f64).filter(|v| v.is_finite()).collect();
            (n.len() == a.len()).then_some(n)
        };
        let list = |k: &str| v.get(k).and_then(Value::as_array).into_iter().flatten().take(MAX_THROUGH).filter_map(nums).collect::<Vec<_>>();
        Kept {
            cuts: list("cuts").into_iter().filter_map(|n| <[f64; 6]>::try_from(n).ok()).collect(),
            boxes: list("boxes")
                .into_iter()
                .filter_map(|n| match n.as_slice() {
                    &[ax, ay, bx, by, t, z0, z1] if t > 0.0 && z1 > z0 => Some(WBox { a: Vec2::new(ax, ay), b: Vec2::new(bx, by), t, z0, z1 }),
                    _ => None,
                })
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.cuts.is_empty() && self.boxes.is_empty()
    }

    /// The same cuts and boxes (each within `eps`).
    fn same(&self, o: &Kept, eps: f64) -> bool {
        self.cuts.len() == o.cuts.len()
            && self.boxes.len() == o.boxes.len()
            && self.cuts.iter().zip(&o.cuts).all(|(a, b)| a.iter().zip(b).all(|(x, y)| (x - y).abs() <= eps))
            && self.boxes.iter().zip(&o.boxes).all(|(a, b)| same_box(a, b, eps))
    }

    fn to_text(&self) -> String {
        let boxes: Vec<[f64; 7]> = self.boxes.iter().map(|b| [b.a.x, b.a.y, b.b.x, b.b.y, b.t, b.z0, b.z1]).collect();
        json!({"cuts": self.cuts, "boxes": boxes}).to_string()
    }
}

/// Two boxes are the same (within `eps` at every end, in thickness and height).
fn same_box(p: &WBox, q: &WBox, eps: f64) -> bool {
    p.a.dist(q.a) <= eps && p.b.dist(q.b) <= eps && (p.t - q.t).abs() <= eps && (p.z0 - q.z0).abs() <= eps && (p.z1 - q.z1).abs() <= eps
}

/// Whether the box `p` is a piece of the box `r`: on its centreline, as thick, within its length
/// and height.
fn piece_of(p: &WBox, r: &WBox) -> bool {
    let d = r.b - r.a;
    let l = d.len();
    if !(l.is_finite() && l > 1e-9) {
        return false;
    }
    let u = d * (1.0 / l);
    let n = u.perp();
    let eps = 1e-7 * (1.0 + r.a.len().max(r.b.len()) + l);
    let on = |q: Vec2| (q - r.a).dot(n).abs() <= eps && (q - r.a).dot(u) >= -eps && (q - r.a).dot(u) <= l + eps;
    (p.t - r.t).abs() <= eps && on(p.a) && on(p.b) && p.z0 >= r.z0 - eps && p.z1 <= r.z1 + eps
}

/// The boxes `bx` of a body as they stood before the cuts of things set through it (`kept`): each
/// box a cut split back in the place of its pieces. A kept box none of whose pieces stand in the
/// body (it was moved or built again since) stays out. Whether any was put back.
fn uncut(bx: &[WBox], kept: &Kept) -> (Vec<WBox>, bool) {
    if kept.boxes.is_empty() {
        return (bx.to_vec(), false);
    }
    let mut put = vec![false; kept.boxes.len()];
    let mut out = Vec::with_capacity(bx.len());
    for p in bx {
        match kept.boxes.iter().position(|r| piece_of(p, r)) {
            Some(i) => {
                if let Some(done) = put.get_mut(i)
                    && !*done
                {
                    *done = true;
                    out.extend(kept.boxes.get(i).copied());
                }
            }
            None => out.push(*p),
        }
    }
    let any = put.iter().any(|p| *p);
    (out, any)
}

/// A mesh of boxes as the build makes it.
fn mesh_of_boxes(bx: &[WBox], kind: cadaddy_doc::MeshKind) -> Mesh {
    let mut mesh = Mesh { vertices: Vec::new(), faces: Vec::new(), kind };
    for b in bx {
        super::super::super::wallgen::add_box(&mut mesh, b.a, b.b, b.t, b.z0, b.z1);
    }
    mesh
}

/// `e` (a wall) with the body its layouts read ([`layout_mesh`]): what a follow compares, before and
/// after an edit, to see how the wall moved (a cut for a thing set through it moves none of it).
pub(crate) fn layout_view(e: &Arc<cadaddy_doc::Entity>) -> Arc<cadaddy_doc::Entity> {
    match layout_mesh(e) {
        Some(m) => {
            let mut v = (**e).clone();
            v.kind = EntityKind::Mesh(m);
            Arc::new(v)
        }
        None => Arc::clone(e),
    }
}

/// The body of `e` (a wall) as its layouts read it (Q6989): as it stood before the cuts of things
/// set through it (each box a cut split back whole), so a layout reading its line, faces or boxes
/// lays what it laid before them. None: it keeps no such cut (its own body is that).
pub(crate) fn layout_mesh(e: &cadaddy_doc::Entity) -> Option<Mesh> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let kept = Kept::of(e);
    if kept.boxes.is_empty() {
        return None;
    }
    let bx = boxes(m).filter(|b| !b.is_empty())?;
    let (whole, any) = uncut(&bx, &kept);
    any.then(|| mesh_of_boxes(&whole, m.kind)).filter(|m| !m.faces.is_empty())
}

/// The cuts of things set through `ln`, a line of a body on `level`: each thing of `things` whose
/// boxes within its thickness reach, together, within `face` of both its faces (a sleeve and a
/// damper's frame, a unit's sleeve and the grille on it), inside its length: cut to those boxes'
/// outline (not a unit's part standing in the room), through its height.
fn through_on(ln: &BodyLine, level: &str, s: (f64, f64), z: (f64, f64), things: &InWallIndex, face: f64) -> Vec<Hole> {
    let tol = (ln.t * 0.05).max(1e-4);
    let half = ln.t / 2.0;
    let (p, q) = (ln.at(s.0), ln.at(s.1));
    let pad = ln.t + face;
    let lo = Vec2::new(p.x.min(q.x) - pad, p.y.min(q.y) - pad);
    let hi = Vec2::new(p.x.max(q.x) + pad, p.y.max(q.y) + pad);
    let mut out = Vec::new();
    for it in things.near(level, lo, hi).into_iter().take(MAX_THROUGH) {
        if it.hi.z <= z.0 + tol || it.lo.z >= z.1 - tol {
            continue;
        }
        // Its boxes that stand in the line's thickness: their extent along it, across it, up it.
        let (mut a, mut b, mut na, mut nb) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        let (mut z0, mut z1) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in it.pts.chunks(8).take(MAX_THING_BOXES) {
            let (mut ca, mut cb, mut cna, mut cnb) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
            let (mut cz0, mut cz1) = (f64::INFINITY, f64::NEG_INFINITY);
            for v in c {
                let d = Vec2::new(v.x, v.y) - ln.o;
                let (sv, nv) = (d.dot(ln.u), d.dot(ln.n));
                ca = ca.min(sv);
                cb = cb.max(sv);
                cna = cna.min(nv);
                cnb = cnb.max(nv);
                cz0 = cz0.min(v.z);
                cz1 = cz1.max(v.z);
            }
            if cnb <= -half + tol || cna >= half - tol || cz1 <= z.0 + tol || cz0 >= z.1 - tol {
                continue;
            }
            a = a.min(ca);
            b = b.max(cb);
            na = na.min(cna);
            nb = nb.max(cnb);
            z0 = z0.min(cz0);
            z1 = z1.max(cz1);
        }
        let through = na <= -half + face && nb >= half - face;
        // A thing at or past the line's end is no opening in it (it stops the wall, or stands by).
        if !(a.is_finite() && b.is_finite() && through && a > s.0 + tol && b < s.1 - tol) {
            continue;
        }
        let h = Hole { s0: a, s1: b, z0: z0.max(z.0), z1: z1.min(z.1) };
        if h.s1 - h.s0 > 4.0 * tol && h.z1 - h.z0 > 4.0 * tol {
            out.push(h);
        }
    }
    out.sort_by(|x, y| x.s0.total_cmp(&y.s0).then(x.z0.total_cmp(&y.z0)));
    out.dedup_by(|x, y| same_hole(x, y, tol));
    out
}

/// The body `bx` (boxes, before any thing was cut through it) on `level` cut to the things of
/// `things` set through it (Q6989): each box a thing passes through split round it along its own
/// axis, every other box left as it is. Its boxes now, the cuts (world) and the boxes split as they
/// stood.
fn cut_through(bx: &[WBox], level: &str, things: &InWallIndex, face: f64) -> (Vec<WBox>, Kept) {
    let (lines, _) = lines_of(bx);
    let mut kept = Kept::default();
    // Each box's cuts, along its line.
    let mut by_box: Vec<Vec<Hole>> = vec![Vec::new(); bx.len()];
    for ln in &lines {
        let s0 = ln.rects.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        let s1 = ln.rects.iter().map(|r| r.1).fold(f64::NEG_INFINITY, f64::max);
        let zf = ln.rects.iter().map(|r| r.2).fold(f64::INFINITY, f64::min);
        let zt = ln.rects.iter().map(|r| r.3).fold(f64::NEG_INFINITY, f64::max);
        if !(s0.is_finite() && s1 > s0 && zf.is_finite() && zt > zf) {
            continue;
        }
        let cuts = through_on(ln, level, (s0, s1), (zf, zt), things, face);
        for c in cuts.iter().take(MAX_THROUGH) {
            let (p, q) = (ln.at(c.s0), ln.at(c.s1));
            kept.cuts.push([p.x, p.y, q.x, q.y, c.z0, c.z1]);
            for (r, i) in ln.rects.iter().zip(&ln.idx) {
                let h = Hole { s0: c.s0.max(r.0), s1: c.s1.min(r.1), z0: c.z0.max(r.2), z1: c.z1.min(r.3) };
                if h.s1 > h.s0
                    && h.z1 > h.z0
                    && let Some(v) = by_box.get_mut(*i)
                {
                    v.push(h);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(bx.len());
    for (i, b) in bx.iter().enumerate() {
        let holes = by_box.get(i).map(Vec::as_slice).unwrap_or_default();
        if holes.is_empty() {
            out.push(*b);
            continue;
        }
        let Some(ln) = lines.iter().find(|ln| ln.idx.contains(&i)) else {
            out.push(*b);
            continue;
        };
        // The box along the line, and back along its own axis.
        let (sa, sb) = ((b.a - ln.o).dot(ln.u), (b.b - ln.o).dot(ln.u));
        if (sb - sa).abs() <= 1e-12 {
            out.push(*b);
            continue;
        }
        let at = |s: f64| b.a + (b.b - b.a) * ((s - sa) / (sb - sa));
        let tol = (b.t * 1e-3).max(1e-9);
        for (p, q, z0, z1) in solid_rects(holes, sa.min(sb), sa.max(sb), b.z0, b.z1, tol) {
            out.push(WBox { a: at(p), b: at(q), t: b.t, z0, z1 });
        }
        kept.boxes.push(*b);
    }
    kept.cuts.truncate(MAX_THROUGH);
    kept.boxes.truncate(MAX_THROUGH);
    (out, kept)
}

/// Two kept cuts are the same (within `tol` at each end).
fn same_cut(a: &[f64; 6], b: &[f64; 6], tol: f64) -> bool {
    let d = |i: usize, j: usize| (a[i] - b[j]).abs() <= tol;
    let ends = (d(0, 0) && d(1, 1) && d(2, 2) && d(3, 3)) || (d(0, 2) && d(1, 3) && d(2, 0) && d(3, 1));
    ends && d(4, 4) && d(5, 5)
}

/// The doors and windows of a model as the stud layout reads them, by level: those of `only` (all
/// with none).
fn units_of<'a>(ents: impl Iterator<Item = &'a cadaddy_doc::Entity>, only: Option<&HashSet<String>>, upf: f64) -> InWallIndex {
    let mut items: Vec<(String, InWall)> = Vec::new();
    for e in ents.take(MAX_ELEMENTS) {
        let Some(part) = super::super::super::wallgen::made_as(e).filter(|p| matches!(p.as_str(), "door" | "window")) else { continue };
        let level = super::super::super::bspec::made_level(e).unwrap_or_default();
        if only.is_some_and(|o| !o.contains(&level.to_ascii_lowercase())) {
            continue;
        }
        if let Some(u) = unit_of(e, &part) {
            items.push((level, u));
        }
    }
    InWallIndex::new(items, upf)
}

/// Two holes are the same (within `tol` at each edge).
fn same_hole(a: &Hole, b: &Hole, tol: f64) -> bool {
    (a.s0 - b.s0).abs() <= tol && (a.s1 - b.s1).abs() <= tol && (a.z0 - b.z0).abs() <= tol && (a.z1 - b.z1).abs() <= tol
}

/// The boxes `bx` of `e` (a built wall) cut again from the doors and windows of `units` that
/// stand in it, the holes the ones of `gone` (as they stood before) stood in closed where no unit
/// stands now (module doc): its boxes, the openings cut, the holes closed. `Ok(None)`: it is cut
/// as they stand already. `k` drawing units an inch.
fn hosted_cut(
    e: &cadaddy_doc::Entity,
    bx: &[WBox],
    units: &InWallIndex,
    gone: &InWallIndex,
    k: f64,
) -> std::result::Result<Option<(Vec<WBox>, usize, usize)>, &'static str> {
    let w = read_wall(e).ok_or("its body has no line to read")?;
    let tol = (w.t * 0.05).max(1e-4);
    // Its boxes on its line (the ones `read_wall` read it from), and the rest (a header over the
    // gap after it standing on another line), kept as they are.
    let mut off_line: Vec<WBox> = Vec::new();
    for b in bx.iter().take(MAX_PER_WALL) {
        let d = b.b - b.a;
        let l = d.len();
        let along = l < 1e-9 || (d.x * w.u.y - d.y * w.u.x).abs() / l < 0.02;
        if !(along && ((b.a - w.o).dot(w.n)).abs() < w.t.max(b.t)) {
            off_line.push(*b);
            continue;
        }
        let mid = (b.a + b.b) * 0.5;
        if (b.t - w.t).abs() > tol || (mid - w.o).dot(w.n).abs() > tol {
            return Err("its body is not one thickness on one line");
        }
    }
    let area = tol * tol;
    let at = units_on(&w, units, k);
    let clip = |h: &Hole| Hole { s0: h.s0.max(w.s0), s1: h.s1.min(w.s1), z0: h.z0.max(w.zf), z1: h.z1.min(w.zt) };
    let cuts: Vec<Hole> =
        at.iter().filter(|x| x.hosted).map(|x| clip(&x.h)).filter(|h| h.s1 - h.s0 > tol && h.z1 - h.z0 > tol).take(MAX_PER_WALL).collect();
    let was: Vec<Hole> = units_on(&w, gone, k).iter().filter(|x| x.hosted).map(|x| clip(&x.h)).take(MAX_PER_WALL).collect();
    let standing: Vec<Hole> = at.iter().filter(|x| x.hosted).map(|x| x.h).collect();
    let beside: Vec<Hole> = at.iter().filter(|x| !x.hosted).map(|x| x.h).collect();
    let hits = |h: &Hole, list: &[Hole]| list.iter().any(|x| x.overlap(h.s0, h.s1, h.z0, h.z1) > area);
    // A hole a unit stands in now is that unit's (cut to it as it stands); one only a unit beside
    // the wall stands in stays; one a changed unit stood in and none stands in now is closed.
    let kept: Vec<Hole> = w.holes.iter().copied().filter(|h| !hits(h, &standing) && (hits(h, &beside) || !hits(h, &was))).collect();
    let open: Vec<Hole> = kept.into_iter().chain(cuts).collect();
    let rects = solid_rects(&open, w.s0, w.s1, w.zf, w.zt, tol);
    // The same openings as it has: left as it is.
    let now = holes_of(&rects, w.s0, w.s1, w.zf, w.zt, w.t);
    let opened = now.iter().filter(|h| !w.holes.iter().any(|x| same_hole(h, x, tol))).count();
    let closed = w.holes.iter().filter(|h| !now.iter().any(|x| same_hole(h, x, tol))).count();
    if opened == 0 && closed == 0 {
        return Ok(None);
    }
    let mut out: Vec<WBox> = rects.iter().map(|(s0, s1, z0, z1)| WBox { a: w.at(*s0, 0.0), b: w.at(*s1, 0.0), t: w.t, z0: *z0, z1: *z1 }).collect();
    if out.is_empty() {
        return Err("its openings take out its whole body");
    }
    out.extend(off_line);
    Ok(Some((out, opened, closed)))
}

/// `e` (a built wall or parapet) cut again (module doc): to the doors and windows of `units` that
/// stand in it (the holes the ones of `gone` stood in closed where none stands now), and to the
/// things of `things` set through it. `Ok(None)`: it is cut as they stand already. `k` drawing
/// units an inch.
fn recut_wall(
    e: &cadaddy_doc::Entity,
    units: &InWallIndex,
    gone: &InWallIndex,
    things: &InWallIndex,
    rule: &Through,
    k: f64,
) -> std::result::Result<Option<Cutting>, &'static str> {
    let EntityKind::Mesh(m) = &e.kind else { return Err("not a mesh") };
    let bx = boxes(m).filter(|b| !b.is_empty()).ok_or("its body is not the boxes a build makes")?;
    let level = super::super::super::bspec::made_level(e).unwrap_or_default();
    let kept = Kept::of(e);
    // Its body as it stood before any thing was cut through it; its doors and windows cut again
    // in that (as they stand), then the things standing through it now.
    let (whole, _) = uncut(&bx, &kept);
    let (hosted, opened, closed, why) = match hosted_cut(e, &whole, units, gone, k) {
        Ok(Some((b, o, c))) => (Some(b), o, c, None),
        Ok(None) => (None, 0, 0, None),
        Err(why) => (None, 0, 0, Some(why)),
    };
    let (body, through) = cut_through(hosted.as_deref().unwrap_or(&whole), &level, things, rule.face_in * k);
    let tol = (bx.iter().map(|b| b.t).fold(0.0, f64::max) * 0.05).max(1e-4);
    let through_opened = through.cuts.iter().filter(|c| !kept.cuts.iter().any(|x| same_cut(c, x, tol))).count();
    let through_closed = kept.cuts.iter().filter(|c| !through.cuts.iter().any(|x| same_cut(c, x, tol))).count();
    // The same boxes as it has (within a hair): its body stands as it is.
    let eps = 1e-7 * (1.0 + bx.iter().map(|b| b.a.len().max(b.b.len())).fold(0.0, f64::max));
    let unchanged = body.len() == bx.len() && body.iter().zip(&bx).all(|(p, q)| same_box(p, q, eps));
    if unchanged && through.same(&kept, eps) {
        return match why {
            Some(why) => Err(why),
            None => Ok(None),
        };
    }
    let mesh = if unchanged {
        None
    } else {
        let mesh = mesh_of_boxes(&body, m.kind);
        if mesh.faces.is_empty() {
            return Err("its openings take out its whole body");
        }
        Some(mesh)
    };
    Ok(Some(Cutting { mesh, opened, closed, through, through_opened, through_closed }))
}

/// A mesh's plan extents.
fn plan_box(e: &cadaddy_doc::Entity) -> Option<(Vec2, Vec2)> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let mut pts = m.vertices.iter().filter(|v| v.is_finite()).take(MAX_ELEMENTS);
    let first = pts.next()?;
    let (lo, hi) =
        pts.fold((first.xy(), first.xy()), |(lo, hi), p| (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y))));
    Some((lo, hi))
}

/// `walls` of `d` cut again (module doc), from its doors and windows and the things set through
/// them as they stand, and the doors and windows of `gone` as they stood: what to change, read
/// without touching the drawing (a pass that changes nothing leaves the drawing as it is, the same
/// one).
fn plan(d: &Drawing, walls: &[Handle], gone: &InWallIndex, rule: &Through, upf: f64) -> (Recut, Vec<(Handle, Cutting)>) {
    let mut out = Recut::default();
    let levels: HashSet<String> = walls
        .iter()
        .filter_map(|h| d.model.get(*h))
        .map(|e| super::super::super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase())
        .collect();
    let units = units_of(d.model.iter().map(|e| &**e), Some(&levels), upf);
    let things = things_of(d.model.iter().map(|e| &**e), rule, Some(&levels), upf);
    let k = upf / 12.0;
    let mut changes: Vec<(Handle, Cutting)> = Vec::new();
    for h in walls.iter().take(MAX_RECUT) {
        let Some(e) = d.model.get(*h) else { continue };
        out.walls += 1;
        match recut_wall(e, &units, gone, &things, rule, k) {
            Ok(Some(c)) => changes.push((*h, c)),
            Ok(None) => {}
            Err(why) => out.skipped.push((*h, why)),
        }
    }
    (out, changes)
}

/// The re-cuts [`plan`] made applied to `d`; each wall changed keeps a note of it, and the cuts of
/// the things set through it.
fn apply(d: &mut Drawing, mut out: Recut, changes: Vec<(Handle, Cutting)>) -> Recut {
    for (h, c) in changes {
        let note = format!(
            "re-cut to the doors and windows standing in it and the things set through it: {} opening(s) cut, {} closed; {} cut for things set through it, {} closed",
            c.opened, c.closed, c.through_opened, c.through_closed
        );
        let kept = c.through.to_text();
        let ok = d.modify_entity(h, |e| {
            if let Some(m) = c.mesh {
                e.kind = EntityKind::Mesh(m);
            }
            let mut ps = props::read(&e.common.xdata);
            if c.opened + c.closed + c.through_opened + c.through_closed > 0 {
                ps.set(NOTE_KEY, Prop::new(note.as_str(), Source::from_doc(SourceKind::Rule, RULE)));
            }
            if c.through.is_empty() {
                ps.remove(THROUGH_KEY);
            } else {
                ps.set(THROUGH_KEY, Prop::new(kept.as_str(), Source::from_doc(SourceKind::Rule, THROUGH_RULE)));
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        if ok.is_ok() {
            out.recut += 1;
            out.opened += c.opened + c.through_opened;
            out.closed += c.closed + c.through_closed;
            out.through_opened += c.through_opened;
            out.through_closed += c.through_closed;
        }
    }
    out
}

/// Whether `e` is a body a door, window or thing set through is cut out of: a built wall, parapet
/// or roof wall.
fn is_body(e: &cadaddy_doc::Entity) -> bool {
    super::super::super::wallgen::made_as(e).is_some_and(|p| BODY_PARTS.iter().any(|b| p.eq_ignore_ascii_case(b)))
}

/// The built walls (and parapets) of `d` near the doors, windows and things set through `near`
/// (level, plan extents), on their level.
fn walls_near(d: &Drawing, near: &[(String, Vec2, Vec2)], upf: f64) -> Vec<Handle> {
    let pad = NEAR_IN * upf / 12.0;
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if !is_body(e) {
            continue;
        }
        let level = super::super::super::bspec::made_level(e).unwrap_or_default();
        let Some((lo, hi)) = plan_box(e) else { continue };
        let hit = near
            .iter()
            .any(|(l, a, b)| l.eq_ignore_ascii_case(&level) && a.x - pad <= hi.x && b.x + pad >= lo.x && a.y - pad <= hi.y && b.y + pad >= lo.y);
        if hit {
            out.push(e.handle);
            if out.len() >= MAX_RECUT {
                break;
            }
        }
    }
    out
}

/// The doors, windows and things set through walls changed from `before` to `now` (by `rule`):
/// where they stand now and stood (level, plan extents), and the doors and windows changed or gone
/// as they stood. None: nothing to re-cut.
fn changed_openings(before: &Drawing, now: &Drawing, rule: &Through) -> Option<(Vec<(String, Vec2, Vec2)>, Vec<cadaddy_doc::Entity>)> {
    let (added, modified, erased) = before.model.changes(&now.model);
    if added.len().saturating_add(modified.len()).saturating_add(erased.len()) > MAX_CHANGED {
        return None;
    }
    let opening = |e: &cadaddy_doc::Entity| super::super::super::wallgen::made_as(e).is_some_and(|p| matches!(p.as_str(), "door" | "window"));
    let mut near = Vec::new();
    let mut was = Vec::new();
    let put = |e: &cadaddy_doc::Entity, near: &mut Vec<(String, Vec2, Vec2)>| {
        if let Some((lo, hi)) = plan_box(e) {
            near.push((super::super::super::bspec::made_level(e).unwrap_or_default(), lo, hi));
        }
    };
    for h in &modified {
        let (Some(a), Some(b)) = (before.model.get(*h), now.model.get(*h)) else { continue };
        if a.kind == b.kind && a.common.xdata == b.common.xdata {
            continue;
        }
        if opening(a) || opening(b) {
            put(a, &mut near);
            put(b, &mut near);
            was.push((**a).clone());
        } else if (rule.may_be(a) || rule.may_be(b)) && a.kind != b.kind {
            // A thing set through a wall moved, resized or reshaped: its walls where it stood
            // and where it stands (its kept cut there is closed, its new one cut).
            put(a, &mut near);
            put(b, &mut near);
        }
    }
    for e in added.iter().filter_map(|h| now.model.get(*h)).filter(|e| opening(e) || rule.may_be(e)) {
        put(e, &mut near);
    }
    for e in erased.iter().filter_map(|h| before.model.get(*h)) {
        if opening(e) {
            put(e, &mut near);
            was.push((**e).clone());
        } else if rule.may_be(e) {
            put(e, &mut near);
        }
    }
    (!near.is_empty()).then_some((near, was))
}

/// The re-cuts of `d`'s walls for the doors, windows and things set through them changed from
/// `before` (module doc).
fn follow_plan(before: &Drawing, d: &Drawing, sp: &BuildingSpec) -> Option<(Recut, Vec<(Handle, Cutting)>)> {
    let upf = upf_of(sp);
    // The shipped rules first: a command that changed nothing a wall is cut for reads no project
    // rules.
    changed_openings(before, d, Through::shipped())?;
    let rule = Through::of(&Rules::of(d, sp));
    let (near, was) = changed_openings(before, d, &rule)?;
    let walls = walls_near(d, &near, upf);
    if walls.is_empty() {
        return None;
    }
    let gone = units_of(was.iter(), None, upf);
    Some(plan(d, &walls, &gone, &rule, upf))
}

fn spec_of_doc(d: &Drawing) -> Option<BuildingSpec> {
    BuildingSpec::from_json(d.building_spec.as_deref()?).ok()
}

/// The echo of a pass that cut walls.
fn said(r: &Recut) -> String {
    let mut out = format!("{} wall(s) re-cut to the doors and windows standing in them ({} opening(s) cut, {} closed)", r.recut, r.opened, r.closed);
    if r.through_opened + r.through_closed > 0 {
        out.push_str(&format!("; of those, {} cut for things set through the walls, {} closed", r.through_opened, r.through_closed));
    }
    out.push('.');
    out
}

/// After a command: the walls its changed doors, windows and things set through walls stand in, or
/// stood in, are cut again (module doc). Before the wall pass lays their pieces again.
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    // A build this command made cuts its walls itself.
    let built = st.model_records.for_command(before, &st.doc).and_then(|r| r.built.as_ref());
    if built.is_some_and(|b| Arc::ptr_eq(&b.0, &st.doc)) {
        return;
    }
    let Some(sp) = spec_of_doc(&st.doc) else { return };
    let Some((r, changes)) = follow_plan(before, &st.doc, &sp) else { return };
    if changes.is_empty() {
        return;
    }
    let Ok(d) = s.doc_mut() else { return };
    let r = apply(d, r, changes);
    if r.recut > 0 && r.opened + r.closed > 0 {
        s.echo(said(&r));
    }
}

/// `d` changed from `before` outside a command (a rebuild putting back the moves a person made, and
/// the things a person added): its walls are re-cut the same way.
pub(crate) fn follow(before: &Drawing, d: &mut Drawing) -> Option<Recut> {
    let sp = spec_of_doc(d)?;
    let (r, changes) = follow_plan(before, d, &sp)?;
    Some(if changes.is_empty() { r } else { apply(d, r, changes) })
}

/// `bim.walls.recut`: the walls named (`handles`), else selected, else every built wall and
/// parapet, cut again from the doors and windows standing in them and the things set through them
/// now.
pub(crate) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let named = super::super::super::targets(s, p)?;
    let d = s.doc()?;
    let sp =
        spec_of_doc(d).ok_or_else(|| crate::EngineError::Other("bim.walls.recut: the drawing has no building spec (build a model first)".into()))?;
    let upf = upf_of(&sp);
    let walls: Vec<Handle> = if named.is_empty() {
        d.model.iter().filter(|e| is_body(e)).map(|e| e.handle).take(MAX_RECUT).collect()
    } else {
        let not: Vec<String> = named.iter().filter(|h| !d.model.get(**h).is_some_and(|e| is_body(e))).map(|h| h.hex()).collect();
        if !not.is_empty() {
            return Err(crate::EngineError::Other(format!("bim.walls.recut: not built walls or parapets: {}", not.join(", "))));
        }
        named
    };
    let rule = Through::of(&Rules::of(d, &sp));
    let (r, changes) = plan(d, &walls, &InWallIndex::default(), &rule, upf);
    let r = if changes.is_empty() { r } else { apply(s.doc_mut()?, r, changes) };
    Ok(json!({
        "walls": r.walls,
        "recut": r.recut,
        "opened": r.opened,
        "closed": r.closed,
        "through": {"opened": r.through_opened, "closed": r.through_closed},
        "skipped": r.skipped.iter().take(200).map(|(h, why)| json!({"wall": h.hex(), "why": why})).collect::<Vec<_>>(),
        "rule": RULE,
        "through_rule": THROUGH_RULE,
    }))
}

/// Whether the wall bodies `a` and `b` read the same to the layouts (Q6989): the same line, ends,
/// thickness, floor, top, type and openings, the cuts of things set through them aside. A body
/// changed only by such a cut lays none of its pieces or finishes again.
pub(crate) fn same_to_layout(a: &cadaddy_doc::Entity, b: &cadaddy_doc::Entity) -> bool {
    let (Some(x), Some(y)) = (read_wall(a), read_wall(b)) else { return false };
    let scale = 1.0 + x.o.len().max(y.o.len()) + x.t.abs();
    let tol = 1e-6 * scale;
    let near = |p: Vec2, q: Vec2| p.dist(q) <= tol;
    let (xe, ye) = (x.ends(), y.ends());
    let ends = (near(xe[0], ye[0]) && near(xe[1], ye[1])) || (near(xe[0], ye[1]) && near(xe[1], ye[0]));
    if !ends
        || (x.t - y.t).abs() > tol
        || (x.zf - y.zf).abs() > tol
        || (x.zt - y.zt).abs() > tol
        || x.wall_type != y.wall_type
        || x.level != y.level
        || x.holes.len() != y.holes.len()
    {
        return false;
    }
    let world = |w: &Wall, h: &Hole| (w.at(h.s0, 0.0), w.at(h.s1, 0.0), h.z0, h.z1);
    x.holes.iter().all(|h| {
        let (p, q, z0, z1) = world(&x, h);
        y.holes.iter().any(|g| {
            let (p2, q2, g0, g1) = world(&y, g);
            ((near(p, p2) && near(q, q2)) || (near(p, q2) && near(q, p2))) && (z0 - g0).abs() <= tol && (z1 - g1).abs() <= tol
        })
    })
}
