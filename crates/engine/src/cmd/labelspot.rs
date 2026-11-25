//! Where the device a label names is drawn (Q6337): a label never locates itself.
//!
//! A circuit label, a switch designation or a fixture mark is printed beside its symbol, or set
//! clear of it with a leader to it (over a tub, outside a crowded wall, beside a keynote's
//! marker). A device the job makes from such a label goes where the label points:
//!
//! 1. the far end of a leader from its lettering (a straight piece, or a short open polyline end
//!    to end, one end by the lettering and the other off it; a wall's line, drawn with its other
//!    face beside it, is no leader), onto a symbol drawn there when one is;
//! 2. else the nearest symbol of the device's kind within reach that no other device stands on;
//! 3. else the label's own point, said so on the device (`spot`), so a review sees it was not
//!    found at a symbol.
//!
//! The rule is the drafting convention (a tag or callout is placed off its object, a leader
//! where it is far), not one set's: no sheet, mark or job value is in it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;

/// A leader's near end is within this many label heights of its lettering.
const LEADER_START_H: f64 = 1.2;
/// A leader is at least this long (shorter is a tick or an arrowhead), and at most this long, in
/// label heights (longer is a wall or a grid line).
const LEADER_MIN_H: f64 = 1.5;
const LEADER_MAX_H: f64 = 20.0;
/// A leader's pieces meet within this share of a label height; at most this many follow on.
const LEADER_JOIN_H: f64 = 0.3;
const LEADER_MAX_PIECES: usize = 4;
/// A leader is drawn at an angle to its lettering somewhere along it (a slanted piece, often after
/// a level shoulder): a piece more than this off the label's directions (radians) is one. A
/// single level or plumb line by a label is a wall, a cabinet's or a door's edge, no leader.
const LEADER_SLANT: f64 = 0.17;
/// A wall's two faces: a piece with another parallel to it this far off (in label heights,
/// overlapping it by at least half) is a wall's line, no leader.
const WALL_FACE_MIN_H: f64 = 0.15;
const WALL_FACE_MAX_H: f64 = 3.0;
/// A plain leader (level or plumb, no arrowhead: [`Leaders::plain_ends`]) starts within this many
/// label heights of its lettering (Q6884: a little farther off than a slanted one, as it is set
/// clear of the lettering's line).
pub(crate) const PLAIN_START_H: f64 = 2.2;
/// A symbol within this many label heights of a leader's tip is the one it points at.
pub(crate) const LEADER_SNAP_H: f64 = 2.0;
/// A label's letters are about this share of its height wide.
const CHAR_W_H: f64 = 0.8;
/// Pieces of one sheet looked at for leaders, at most.
pub(crate) const MAX_LEADER_SEGS: usize = 400_000;
/// Corners of one polyline looked at as a leader, at most (more is a drawing, not a leader).
const MAX_LEADER_CORNERS: usize = 8;

/// A leader's tip within this many heights of another label's lettering (its baseline's middle
/// line) ends on that label; within this many of a keynote's marker number, on that marker (its
/// drawn box around the number).
const LETTERING_TIP_H: f64 = 0.75;
const KEYNOTE_TIP_H: f64 = 2.0;
/// Leaders from one tag followed, at most (each names a symbol).
const MAX_TAG_LEADERS: usize = 8;
/// Lines of lettering of one sheet looked at for leaders' tips, at most.
const MAX_LETTERING: usize = 40_000;

/// An arrowhead no larger than this many label heights, its middle within this many of a
/// leader's end, is drawn at that end.
const ARROW_MAX_H: f64 = 2.0;
const ARROW_AT_H: f64 = 1.5;

/// An arrowhead: a small triangle, outlined (a closed polyline of three corners) or filled (a
/// solid of three), as its middle and its size.
fn arrowhead(k: &cadaddy_doc::EntityKind) -> Option<(Vec2, f64)> {
    let mut pts: Vec<Vec2> = match k {
        cadaddy_doc::EntityKind::LwPolyline(pl) if pl.closed && (3..=4).contains(&pl.vertices.len()) => {
            pl.vertices.iter().map(|v| Vec2::new(v.p.x, v.p.y)).collect()
        }
        cadaddy_doc::EntityKind::Solid(so) => so.corners.iter().map(|c| Vec2::new(c.x, c.y)).collect(),
        _ => return None,
    };
    // Corners repeated (a triangle closed on its first corner, a solid's fourth on its third) once.
    pts.dedup_by(|a, b| a.dist(*b) <= 1e-9);
    if pts.len() > 3 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9) {
        pts.pop();
    }
    if pts.len() != 3 || !pts.iter().all(|p| p.is_finite()) {
        return None;
    }
    let (a, b, c) = (*pts.first()?, *pts.get(1)?, *pts.get(2)?);
    let size = a.dist(b).max(b.dist(c)).max(c.dist(a));
    ((b - a).cross(c - a).abs() > 1e-12 && size > 0.0).then_some(((a + b + c) * (1.0 / 3.0), size))
}

/// A keynote's marker: one to three digits alone.
fn keynote_marker(t: &TextItem) -> bool {
    let v = t.value.trim();
    (1..=3).contains(&v.len()) && v.chars().all(|c| c.is_ascii_digit())
}

/// How a device made from a label found its spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    /// At the end of a leader from its label (on the symbol drawn there, when one is).
    Leader,
    /// At the nearest symbol of its kind by its label (no leader from it).
    Symbol,
    /// At the nearest switch symbol by its label drawn as loose linework (no block made of it, no
    /// letter read from it; no leader from the label).
    Linework,
    /// At its label: no leader from it and no free symbol of its kind by it.
    Label,
}

impl Spot {
    /// What it says on the device (its basis), the label quoted.
    pub(crate) fn basis(self, label: &str, sheet: &str) -> String {
        let label = label.trim();
        match self {
            Spot::Leader => format!("at the end of the leader from its label {label} on {sheet}"),
            Spot::Symbol => format!("at the symbol nearest its label {label} on {sheet} (no leader from the label)"),
            Spot::Linework => {
                format!(
                    "at the switch symbol drawn as linework nearest its label {label} on {sheet} (no block or letter made of it, no leader from the label)"
                )
            }
            Spot::Label => {
                format!("at its label {label} on {sheet}: no leader from the label and no free symbol of its kind by it (location to check)")
            }
        }
    }

    /// Its key in a report's count, from a device's basis ([`Spot::basis`]).
    pub(crate) fn key_of_basis(basis: &str) -> &'static str {
        if basis.starts_with("at the end of the leader") {
            "leader"
        } else if basis.starts_with("at the symbol nearest") {
            "symbol"
        } else if basis.starts_with("at the switch symbol drawn as linework") {
            "linework"
        } else if basis.starts_with("at its label") {
            "label"
        } else if basis.starts_with("on its symbol's drawn shape") {
            "symbol shape"
        } else {
            "symbol block"
        }
    }
}

/// A sheet's straight pieces (each line, and each short open polyline's sides and its chord
/// end to end), filed by their ends, to follow leaders on.
pub(crate) struct Leaders {
    segs: Vec<(Vec2, Vec2)>,
    cell: f64,
    ends: HashMap<(i64, i64), Vec<usize>>,
    /// The sheet's lettering (each line along its baseline middle, its height, and whether it is
    /// a keynote's marker): no label's leader ends on it (Q6603).
    lettering: Vec<(Vec2, Vec2, f64, bool)>,
    /// The sheet's arrowheads (small filled or outlined triangles): each one's middle and size.
    heads: Vec<(Vec2, f64)>,
}

impl Leaders {
    /// The pieces, filed by cells of `cell` (a few label heights).
    pub(crate) fn new(segs: Vec<(Vec2, Vec2)>, cell: f64) -> Leaders {
        let cell = if cell.is_finite() && cell > 0.0 { cell } else { 1.0 };
        let segs: Vec<(Vec2, Vec2)> =
            segs.into_iter().filter(|(a, b)| a.is_finite() && b.is_finite() && a.dist(*b) > 1e-9).take(MAX_LEADER_SEGS).collect();
        let mut ends: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, (a, b)) in segs.iter().enumerate() {
            let ka = Self::key_of(*a, cell);
            let kb = Self::key_of(*b, cell);
            ends.entry(ka).or_default().push(i);
            if kb != ka {
                ends.entry(kb).or_default().push(i);
            }
        }
        Leaders { segs, cell, ends, lettering: Vec::new(), heads: Vec::new() }
    }

    /// The straight pieces of a sheet's objects (lines; open polylines of a few corners, their
    /// sides and end to end: a leader drawn with a bend is one).
    pub(crate) fn of<'a>(objects: impl IntoIterator<Item = &'a cadaddy_doc::EntityKind>, cell: f64) -> Leaders {
        let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
        let mut heads: Vec<(Vec2, f64)> = Vec::new();
        for k in objects {
            if segs.len() >= MAX_LEADER_SEGS {
                break;
            }
            if let Some(head) = arrowhead(k)
                && heads.len() < MAX_LEADER_SEGS
            {
                heads.push(head);
                continue;
            }
            match k {
                cadaddy_doc::EntityKind::Line(l) => segs.push((Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y))),
                cadaddy_doc::EntityKind::LwPolyline(pl) if !pl.closed && pl.vertices.len() <= MAX_LEADER_CORNERS => {
                    let pts: Vec<Vec2> = pl.vertices.iter().map(|v| Vec2::new(v.p.x, v.p.y)).collect();
                    segs.extend(pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))));
                    if pts.len() > 2
                        && let (Some(a), Some(b)) = (pts.first(), pts.last())
                    {
                        segs.push((*a, *b));
                    }
                }
                _ => {}
            }
        }
        let mut out = Leaders::new(segs, cell);
        out.heads = heads;
        out
    }

    /// The same pieces, knowing the sheet's lettering (Q6603): a leader that ends on another
    /// label's lettering, or by a keynote's marker, is no leader from the label it starts by. It
    /// is that label's or that keynote's, drawn to the symbol the label is printed beside (a
    /// keynote's arrow to a switch, its head by the switch's designation).
    pub(crate) fn with_lettering(mut self, texts: &[&TextItem]) -> Leaders {
        self.lettering = texts
            .iter()
            .filter(|t| t.height.is_finite() && t.height > 0.0 && t.at.is_finite() && !t.value.trim().is_empty())
            .take(MAX_LETTERING)
            .map(|t| {
                let (s, e, h) = baseline(t);
                (s, e, h, keynote_marker(t))
            })
            .collect();
        self
    }

    /// Whether an arrowhead is drawn at a point (one no larger than a few label heights `h`).
    fn head_at(&self, p: Vec2, h: f64) -> bool {
        self.heads.iter().any(|(c, size)| *size <= ARROW_MAX_H * h && c.dist(p) <= ARROW_AT_H * h)
    }

    /// Whether a leader's tip lands on lettering other than its own (`own`: the baselines of the
    /// label and the lines printed with it).
    fn tip_on_lettering(&self, tip: Vec2, own: &[(Vec2, Vec2, f64)]) -> bool {
        self.lettering.iter().any(|(s, e, h, marker)| {
            if own.iter().any(|(os, oe, _)| os.dist(*s) <= 1e-9 && oe.dist(*e) <= 1e-9) {
                return false;
            }
            let reach = if *marker { KEYNOTE_TIP_H } else { LETTERING_TIP_H };
            seg_dist(tip, *s, *e) <= reach * h
        })
    }

    fn key_of(p: Vec2, cell: f64) -> (i64, i64) {
        ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
    }

    /// The pieces with an end within `r` of `p` (each once).
    fn ending_near(&self, p: Vec2, r: f64) -> Vec<usize> {
        let (x0, y0) = Self::key_of(p - Vec2::new(r, r), self.cell);
        let (x1, y1) = Self::key_of(p + Vec2::new(r, r), self.cell);
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 400 {
            return Vec::new();
        }
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(v) = self.ends.get(&(x, y)) {
                    seen.extend(v.iter().copied());
                }
            }
        }
        seen.into_iter().filter(|i| self.segs.get(*i).is_some_and(|(a, b)| a.dist(p) <= r || b.dist(p) <= r || seg_dist(p, *a, *b) <= r)).collect()
    }

    /// Whether a piece is a wall's face: another piece parallel to it a wall's thickness off,
    /// overlapping it.
    fn walled(&self, i: usize, h: f64) -> bool {
        self.walled_but(i, h, &|_, _| false)
    }

    /// The same, a parallel piece `but` says of (by its ends) not counted.
    fn walled_but(&self, i: usize, h: f64, but: &dyn Fn(Vec2, Vec2) -> bool) -> bool {
        let Some(&(a, b)) = self.segs.get(i) else { return false };
        let len = a.dist(b);
        if len <= 0.0 {
            return false;
        }
        let u = (b - a) * (1.0 / len);
        let reach = WALL_FACE_MAX_H * h + len;
        let mut near = self.ending_near(a, reach.min(WALL_FACE_MAX_H * h + 0.5 * len));
        near.extend(self.ending_near(b, reach.min(WALL_FACE_MAX_H * h + 0.5 * len)));
        near.into_iter().filter(|j| *j != i).any(|j| {
            let Some(&(c, d)) = self.segs.get(j) else { return false };
            let l2 = c.dist(d);
            if l2 <= 0.0 {
                return false;
            }
            let v = (d - c) * (1.0 / l2);
            if u.cross(v).abs() > 0.05 {
                return false;
            }
            let off = (c - a).cross(u).abs();
            if off < WALL_FACE_MIN_H * h || off > WALL_FACE_MAX_H * h || but(c, d) {
                return false;
            }
            let (t0, t1) = ((c - a).dot(u), (d - a).dot(u));
            let (lo, hi) = (t0.min(t1).max(0.0), t0.max(t1).min(len));
            hi - lo >= 0.5 * len.min(l2)
        })
    }

    /// The far end of a leader from a label's lettering (or from one of `with`: the lines printed
    /// with it, its keynote's marker), followed through its bends; the farthest such tip.
    pub(crate) fn leader_end(&self, label: &TextItem, with: &[&TextItem]) -> Option<Vec2> {
        let mut best: Option<(f64, Vec2)> = None;
        for tip in self.tips(label, with) {
            let gap = tip.dist(label.at);
            if best.is_none_or(|(g, _)| gap > g) {
                best = Some((gap, tip));
            }
        }
        best.map(|(_, p)| p)
    }

    /// The far ends of every leader from a label's lettering (or from one of `with`), as
    /// [`Leaders::leader_end`] follows each (Q6718: one tag may name two symbols, a leader to
    /// each), in the order found; tips within a label height of one another once.
    pub(crate) fn leader_ends(&self, label: &TextItem, with: &[&TextItem]) -> Vec<Vec2> {
        let h = label.height;
        let mut out: Vec<Vec2> = Vec::new();
        for tip in self.tips(label, with) {
            if !out.iter().any(|t| t.dist(tip) <= h) && out.len() < MAX_TAG_LEADERS {
                out.push(tip);
            }
        }
        out
    }

    /// The far ends of the plain lines from a label's lettering (or from one of `with`) that land
    /// on a symbol (`on`: whether a point is on one of the kind the label names), which
    /// [`Leaders::leader_ends`] leaves out (Q6884): one straight piece, level or plumb, no
    /// arrowhead, starting within [`PLAIN_START_H`] label heights of the lettering. Alone such a
    /// line is as likely a cabinet's or a door's edge as a leader; ending on the symbol it is the
    /// leader many sets draw. Leaders drawn side by side (labels printed next to each other, each
    /// to its own device) are no wall's two faces: a parallel piece that also ends on a symbol
    /// doesn't make one a wall's.
    pub(crate) fn plain_ends(&self, label: &TextItem, with: &[&TextItem], on: &dyn Fn(Vec2) -> bool) -> Vec<Vec2> {
        let h = label.height;
        if !h.is_finite() || h <= 0.0 {
            return Vec::new();
        }
        let boxes: Vec<(Vec2, Vec2, f64)> = std::iter::once(label).chain(with.iter().copied()).map(baseline).collect();
        let by_lettering = |p: Vec2, r: f64| boxes.iter().any(|(s, e, th)| seg_dist(p, *s, *e) <= r + 0.5 * th);
        let mut starts: BTreeSet<usize> = BTreeSet::new();
        for t in std::iter::once(label).chain(with.iter().copied()) {
            let (s, e, th) = baseline(t);
            starts.extend(self.ending_near(s.mid(e), 0.5 * s.dist(e) + PLAIN_START_H * h + th));
        }
        let mut out: Vec<Vec2> = Vec::new();
        for i in starts {
            let Some(&(a, b)) = self.segs.get(i) else { continue };
            let len = a.dist(b);
            if len < LEADER_MIN_H * h || len > LEADER_MAX_H * h {
                continue;
            }
            let (near, far) = match (by_lettering(a, PLAIN_START_H * h), by_lettering(b, PLAIN_START_H * h)) {
                (true, false) => (a, b),
                (false, true) => (b, a),
                _ => continue,
            };
            if slant((far - near) * (1.0 / len), label.rotation)
                || self.head_at(near, h)
                || !on(far)
                || self.tip_on_lettering(far, &boxes)
                || self.walled_but(i, h, &|c, d| on(c) || on(d))
            {
                continue;
            }
            if !out.iter().any(|t| t.dist(far) <= h) && out.len() < MAX_TAG_LEADERS {
                out.push(far);
            }
        }
        out
    }

    /// Every leader's far end from a label's lettering or `with`'s, in the order found.
    fn tips(&self, label: &TextItem, with: &[&TextItem]) -> Vec<Vec2> {
        let h = label.height;
        if !h.is_finite() || h <= 0.0 {
            return Vec::new();
        }
        let boxes: Vec<(Vec2, Vec2, f64)> = std::iter::once(label).chain(with.iter().copied()).map(baseline).collect();
        let by_lettering = |p: Vec2, r: f64| boxes.iter().any(|(s, e, th)| seg_dist(p, *s, *e) <= r + 0.5 * th);
        let middle = |t: &TextItem| {
            let (s, e, th) = baseline(t);
            s.mid(e) + Vec2::from_angle(t.rotation + std::f64::consts::FRAC_PI_2) * (0.5 * th)
        };
        let mut starts: BTreeSet<usize> = BTreeSet::new();
        for t in std::iter::once(label).chain(with.iter().copied()) {
            let (s, e, th) = baseline(t);
            let r = 0.5 * s.dist(e) + LEADER_START_H * h + th;
            starts.extend(self.ending_near(middle(t), r));
        }
        let mut tips: Vec<Vec2> = Vec::new();
        for i in starts {
            let Some(&(a, b)) = self.segs.get(i) else { continue };
            let len = a.dist(b);
            if len < LEADER_MIN_H * h || len > LEADER_MAX_H * h {
                continue;
            }
            let (near, far) = match (by_lettering(a, LEADER_START_H * h), by_lettering(b, LEADER_START_H * h)) {
                (true, false) => (a, b),
                (false, true) => (b, a),
                _ => continue,
            };
            // A leader leaves its label bare and points at its symbol: an arrowhead at the end by
            // the lettering points at the label's spot, the line is another's (a keynote's arrow, a
            // copy of a symbol block's leader stamped beside it).
            if self.walled(i, h) || self.head_at(near, h) {
                continue;
            }
            // Followed on through its bends: a piece starting where it ends, going on (not back).
            let (mut tip, mut dir, mut total, mut used) = (far, (far - near) * (1.0 / len), len, vec![i]);
            let mut slanted = slant(dir, label.rotation);
            for _ in 0..LEADER_MAX_PIECES {
                let next = self.ending_near(tip, LEADER_JOIN_H * h).into_iter().filter(|j| !used.contains(j)).find_map(|j| {
                    let &(c, d) = self.segs.get(j)?;
                    let (from, to) = if c.dist(tip) <= d.dist(tip) { (c, d) } else { (d, c) };
                    let l = from.dist(to);
                    (from.dist(tip) <= LEADER_JOIN_H * h
                        && l >= 0.5 * h
                        && total + l <= LEADER_MAX_H * h
                        && ((to - from) * (1.0 / l)).dot(dir) > -0.2
                        && !by_lettering(to, LEADER_START_H * h)
                        && !self.walled(j, h))
                    .then_some((j, to, l, (to - from) * (1.0 / l)))
                });
                let Some((j, to, l, d)) = next else { break };
                used.push(j);
                total += l;
                tip = to;
                dir = d;
                slanted |= slant(d, label.rotation);
            }
            // A level or plumb line is a leader too when it ends in an arrowhead away from the
            // lettering (Q6884: a circuit label set off its device, the arrow ending on it); a bare
            // one is a wall's, a cabinet's or a door's edge.
            if !(slanted || self.head_at(tip, h)) || self.tip_on_lettering(tip, &boxes) {
                continue;
            }
            tips.push(tip);
        }
        tips
    }
}

/// The inserts of a drawing whose blocks were drawn from them (Q6603): each block's first insert,
/// in the drawing's order. A PDF import makes a symbol drawn again and again into one block drawn
/// from its first copy, and inserts that block at every copy: the strokes inside the block are
/// that first copy's own, at any other copy only the first's stamped there (a leader the first
/// copy took is no leader at the others).
pub(crate) fn drawn_copies(d: &cadaddy_doc::Drawing) -> std::collections::HashSet<cadaddy_doc::Handle> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut out = std::collections::HashSet::new();
    for e in d.model.iter() {
        if let cadaddy_doc::EntityKind::Insert(ins) = &e.kind
            && seen.insert(ins.block.as_str())
        {
            out.insert(e.handle);
        }
    }
    out
}

/// The pieces of one object of a view that a leader may be drawn with (Q6603), added to `out`:
/// a line, a short open polyline or an arrowhead as it is; a block inserted there that was drawn
/// from this insert (one of `drawn`, [`drawn_copies`]), the same pieces of its own objects, one
/// level opened. A PDF import's symbol block takes every short stroke around its tag, a leader
/// passing by on its way to another symbol too, so a label's leader may be inside the block of the
/// symbol beside the one it names.
pub(crate) fn leader_pieces(
    d: &cadaddy_doc::Drawing,
    e: &cadaddy_doc::Entity,
    drawn: &std::collections::HashSet<cadaddy_doc::Handle>,
    out: &mut Vec<cadaddy_doc::EntityKind>,
) {
    let leaderish = |k: &cadaddy_doc::EntityKind| match k {
        cadaddy_doc::EntityKind::Line(_) => true,
        // (An outlined arrowhead is a closed polyline of three corners, Q6884.)
        cadaddy_doc::EntityKind::LwPolyline(pl) => (!pl.closed && pl.vertices.len() <= MAX_LEADER_CORNERS) || arrowhead(k).is_some(),
        _ => arrowhead(k).is_some(),
    };
    if out.len() >= MAX_LEADER_SEGS {
        return;
    }
    if matches!(e.kind, cadaddy_doc::EntityKind::Insert(_)) {
        if !drawn.contains(&e.handle) {
            return;
        }
        for part in super::modify::explode_kind(d, e).unwrap_or_default() {
            if out.len() >= MAX_LEADER_SEGS {
                break;
            }
            if leaderish(&part.kind) {
                out.push(part.kind);
            }
        }
    } else if leaderish(&e.kind) {
        out.push(e.kind.clone());
    }
}

/// A symbol drawn at a leader's tip is at most this many tag heights across (a bigger piece is a
/// wall, a room, a run).
const SYMBOL_MAX_H: f64 = 8.0;
/// Pieces this near one another (in tag heights) are one symbol's.
const SYMBOL_JOIN_H: f64 = 0.1;
/// Most pieces one symbol at a tip is made of (more is a drawing, not a symbol).
const MAX_SYMBOL_GROUP: usize = 64;
/// Two symbols back to back are drawn alike: each one's width and height within this share of the
/// other's.
const TWIN_SIZE: f64 = 0.2;
/// Pieces of one sheet looked at as symbols at leaders' tips, at most.
const MAX_SYMBOL_PIECES: usize = 400_000;

/// One drawn piece a leader may end on.
struct SymbolPiece {
    /// Its box: min x, min y, max x, max y.
    b: [f64; 4],
    /// The object it is (or the insert it was opened from).
    handle: cadaddy_doc::Handle,
    /// A straight piece (a line, a polyline of one side): its ends (a leader's own last piece).
    ends: Option<(Vec2, Vec2)>,
}

impl SymbolPiece {
    fn dist(&self, p: Vec2) -> f64 {
        let dx = (self.b[0] - p.x).max(p.x - self.b[2]).max(0.0);
        let dy = (self.b[1] - p.y).max(p.y - self.b[3]).max(0.0);
        dx.hypot(dy)
    }

    fn size(&self) -> f64 {
        (self.b[2] - self.b[0]).max(self.b[3] - self.b[1])
    }
}

fn box_gap(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
    let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.0);
    dx.hypot(dy)
}

fn box_union(a: &[f64; 4], b: &[f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The symbols a tag set off them on leaders names (Q6718).
///
/// A type tag printed clear of a crowded wall (a corridor sconce's mark out in the corridor, an
/// emergency unit's tag outside the stair it is in) is joined to its symbol by a leader: the tag
/// names the symbol drawn at the leader's far end, not the spot the tag is printed at. A PDF
/// import folds the strokes round a tag into the tag's symbol block (the lettering, the leader's
/// first piece), so the block's point sits at the tag, while the symbol itself (an arc on the wall
/// face) stays loose linework at the leader's tip. A tag with a leader to each of two symbols
/// (two units back to back on a wall, one each side) names both; so does one leader ending on one
/// of two symbols drawn alike back to back.
///
/// The rule is the drafting convention, not one set's: no sheet, mark or job value is in it.
pub(crate) struct LeaderSymbols {
    leaders: Leaders,
    pieces: Vec<SymbolPiece>,
    cells: HashMap<(i64, i64), Vec<usize>>,
    cell: f64,
}

impl LeaderSymbols {
    /// A sheet's leaders and its small drawn pieces, from its objects (`drawn`: the inserts whose
    /// blocks were drawn from them, [`drawn_copies`]: opened into their pieces; another copy is
    /// one piece, its box), `h` the sheet's usual tag height, `texts` its lettering.
    pub(crate) fn of<'a>(
        d: &cadaddy_doc::Drawing,
        objects: impl IntoIterator<Item = &'a cadaddy_doc::Entity>,
        drawn: &std::collections::HashSet<cadaddy_doc::Handle>,
        texts: &[&TextItem],
        h: f64,
    ) -> LeaderSymbols {
        let h = if h.is_finite() && h > 0.0 { h } else { 1.0 };
        let cell = 4.0 * h;
        let max_size = 2.0 * SYMBOL_MAX_H * h;
        let mut kinds: Vec<cadaddy_doc::EntityKind> = Vec::new();
        let mut pieces: Vec<SymbolPiece> = Vec::new();
        let add = |e: &cadaddy_doc::Entity, handle: cadaddy_doc::Handle, pieces: &mut Vec<SymbolPiece>| {
            if pieces.len() >= MAX_SYMBOL_PIECES || matches!(e.kind, cadaddy_doc::EntityKind::Text(_) | cadaddy_doc::EntityKind::MText(_)) {
                return;
            }
            // An arrowhead is a leader's, not a symbol.
            if arrowhead(&e.kind).is_some() {
                return;
            }
            let bb = cadaddy_doc::entity_bounds(d, e, 0);
            if bb.is_empty() {
                return;
            }
            let b = [bb.min.x, bb.min.y, bb.max.x, bb.max.y];
            if !b.iter().all(|v| v.is_finite()) || (b[2] - b[0]).max(b[3] - b[1]) > max_size {
                return;
            }
            let ends = match &e.kind {
                cadaddy_doc::EntityKind::Line(l) => Some((Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y))),
                cadaddy_doc::EntityKind::LwPolyline(pl) if pl.vertices.len() == 2 => {
                    pl.vertices.first().zip(pl.vertices.last()).map(|(a, b)| (Vec2::new(a.p.x, a.p.y), Vec2::new(b.p.x, b.p.y)))
                }
                _ => None,
            };
            pieces.push(SymbolPiece { b, handle, ends });
        };
        for e in objects {
            leader_pieces(d, e, drawn, &mut kinds);
            if matches!(e.kind, cadaddy_doc::EntityKind::Insert(_)) && drawn.contains(&e.handle) {
                for part in super::modify::explode_kind(d, e).unwrap_or_default() {
                    add(&part, e.handle, &mut pieces);
                }
            } else {
                add(e, e.handle, &mut pieces);
            }
        }
        let leaders = Leaders::of(kinds.iter(), cell).with_lettering(texts);
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, p) in pieces.iter().enumerate() {
            let (x0, y0) = Leaders::key_of(Vec2::new(p.b[0], p.b[1]), cell);
            let (x1, y1) = Leaders::key_of(Vec2::new(p.b[2], p.b[3]), cell);
            for x in x0..=x1 {
                for y in y0..=y1 {
                    cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        LeaderSymbols { leaders, pieces, cells, cell }
    }

    /// The pieces whose box is within `r` of `p` (each once).
    fn near(&self, p: Vec2, r: f64) -> Vec<usize> {
        let (x0, y0) = Leaders::key_of(p - Vec2::new(r, r), self.cell);
        let (x1, y1) = Leaders::key_of(p + Vec2::new(r, r), self.cell);
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 400 {
            return Vec::new();
        }
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(v) = self.cells.get(&(x, y)) {
                    seen.extend(v.iter().copied());
                }
            }
        }
        seen.into_iter().filter(|i| self.pieces.get(*i).is_some_and(|q| q.dist(p) <= r)).collect()
    }

    /// Where the symbols `tag` names on its leaders are drawn (the middle of each), `with` the
    /// lines printed with it (its circuit label), `own` the tag's own symbol block (never the one
    /// it points at). Empty when no leader leaves the tag or none ends on a drawn symbol.
    pub(crate) fn named(&self, tag: &TextItem, with: &[&TextItem], own: cadaddy_doc::Handle) -> Vec<Vec2> {
        let h = tag.height;
        if !(h.is_finite() && h > 0.0 && tag.at.is_finite()) {
            return Vec::new();
        }
        let reach = LEADER_SNAP_H * h;
        let mut out: Vec<Vec2> = Vec::new();
        for tip in self.leaders.leader_ends(tag, with) {
            // The drawn pieces at the tip: small, not the tag's own block, none reaching back to
            // the tag (a cluster holding the leader), not the leader's own last piece.
            let at_tip: Vec<usize> = self
                .near(tip, reach)
                .into_iter()
                .filter(|i| {
                    self.pieces.get(*i).is_some_and(|q| {
                        q.handle != own
                            && q.size() <= SYMBOL_MAX_H * h
                            && q.dist(tag.at) > 0.5 * h
                            && q.ends.is_none_or(|(a, b)| a.dist(tip).min(b.dist(tip)) > LEADER_JOIN_H * h)
                    })
                })
                .collect();
            // A symbol's curves and outlines before plain lines (a wall's short stub by it).
            let curved: Vec<usize> = at_tip.iter().copied().filter(|i| self.pieces.get(*i).is_some_and(|q| q.ends.is_none())).collect();
            let mut free = if curved.is_empty() { at_tip } else { curved };
            let mut symbols: Vec<[f64; 4]> = Vec::new();
            while let Some(first) = free
                .iter()
                .copied()
                .min_by(|a, b| self.dist_of(*a, tip).total_cmp(&self.dist_of(*b, tip)))
                .and_then(|i| self.pieces.get(i).map(|q| (i, q.b)))
            {
                let (seed, mut b) = first;
                free.retain(|i| *i != seed);
                // The pieces touching it are the same symbol's.
                for _ in 0..MAX_SYMBOL_GROUP {
                    let Some(k) = free.iter().position(|i| self.pieces.get(*i).is_some_and(|q| box_gap(&q.b, &b) <= SYMBOL_JOIN_H * h)) else {
                        break;
                    };
                    let i = free.swap_remove(k);
                    if let Some(q) = self.pieces.get(i) {
                        b = box_union(&b, &q.b);
                    }
                }
                symbols.push(b);
                if symbols.len() >= 2 * MAX_TAG_LEADERS {
                    break;
                }
            }
            let Some(first) = symbols.first().copied() else { continue };
            let middle = |b: &[f64; 4]| Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
            let mut spots = vec![middle(&first)];
            // A second symbol drawn alike beside it at the same tip: two back to back.
            let (w, ht) = (first[2] - first[0], first[3] - first[1]);
            let alike = |b: &[f64; 4]| {
                let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
                (bw - w).abs() <= TWIN_SIZE * w.max(bw) && (bh - ht).abs() <= TWIN_SIZE * ht.max(bh) && box_gap(b, &first) > 0.0
            };
            if let Some(twin) = symbols.iter().skip(1).find(|b| alike(b)) {
                spots.push(middle(twin));
            }
            for p in spots {
                if out.len() < MAX_TAG_LEADERS && !out.iter().any(|q| q.dist(p) <= 0.5 * h) {
                    out.push(p);
                }
            }
        }
        out
    }

    fn dist_of(&self, i: usize, p: Vec2) -> f64 {
        self.pieces.get(i).map_or(f64::INFINITY, |q| q.dist(p))
    }
}

/// Whether a direction is slanted to a label's lettering (neither along it nor across it).
fn slant(d: Vec2, rotation: f64) -> bool {
    let r = if rotation.is_finite() { rotation } else { 0.0 };
    let a = (d.y.atan2(d.x) - r).rem_euclid(std::f64::consts::FRAC_PI_2);
    a.is_finite() && a > LEADER_SLANT && a < std::f64::consts::FRAC_PI_2 - LEADER_SLANT
}

/// A label's lettering as a line along its baseline middle (start, end) and its height.
fn baseline(t: &TextItem) -> (Vec2, Vec2, f64) {
    let h = if t.height.is_finite() && t.height > 0.0 { t.height } else { 0.0 };
    let r = if t.rotation.is_finite() { t.rotation } else { 0.0 };
    let n = t.value.trim().chars().count().min(64) as f64;
    let s = t.at + Vec2::from_angle(r + std::f64::consts::FRAC_PI_2) * (0.5 * h);
    (s, s + Vec2::from_angle(r) * (CHAR_W_H * h * n.max(1.0)), h)
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.len2();
    let u = if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + ab * u)
}

/// Where the device a label names is drawn, and how that was found: the leader's end from the
/// label (onto the nearest of `symbols` within [`LEADER_SNAP_H`] of it), else the nearest of
/// `symbols` within `reach_h` label heights of the label, else the label's own point. `symbols`
/// are the free symbols of the device's kind on its sheet (none stands on them yet).
pub(crate) fn locate(label: &TextItem, with: &[&TextItem], leaders: Option<&Leaders>, symbols: &[Vec2], reach_h: f64) -> (Vec2, Spot) {
    let h = if label.height.is_finite() && label.height > 0.0 { label.height } else { 0.0 };
    let (s, e, _) = baseline(label);
    let mid = s.mid(e);
    let nearest =
        |p: Vec2, r: f64| symbols.iter().copied().filter(|q| q.is_finite() && q.dist(p) <= r).min_by(|a, b| a.dist(p).total_cmp(&b.dist(p)));
    if let Some(tip) = leaders.and_then(|l| l.leader_end(label, with)) {
        return (nearest(tip, LEADER_SNAP_H * h).unwrap_or(tip), Spot::Leader);
    }
    if h > 0.0
        && let Some(q) = nearest(mid, reach_h * h)
    {
        return (q, Spot::Symbol);
    }
    (label.at, Spot::Label)
}

/// A symbol whose strokes the lettering reader took for a letter (a switch's `S` read as `1`,
/// a box read as `O`): one or two characters lettered this many times as high as the label
/// beside it, at least and at most.
const GLYPH_MIN_H: f64 = 2.5;
const GLYPH_MAX_H: f64 = 6.0;
/// A switch designation is printed this near its symbol, in its heights.
pub(crate) const SWITCH_SYMBOL_REACH_H: f64 = 6.0;

/// The symbols drawn by a label that the import read as oversized letters (see [`GLYPH_MIN_H`]):
/// each one's middle. A switch symbol drawn as an `S` is the common case; a switch's
/// designation is printed beside it.
pub(crate) fn glyph_symbols(label: &TextItem, texts: &[&TextItem]) -> Vec<Vec2> {
    let h = label.height;
    if !h.is_finite() || h <= 0.0 {
        return Vec::new();
    }
    let (s, e, _) = baseline(label);
    let mid = s.mid(e);
    texts
        .iter()
        .filter(|t| {
            let n = t.value.trim().chars().count();
            (1..=2).contains(&n) && t.height.is_finite() && t.height >= GLYPH_MIN_H * h && t.height <= GLYPH_MAX_H * h
        })
        .map(|t| {
            let (a, b, _) = baseline(t);
            a.mid(b)
        })
        .filter(|p| p.is_finite() && p.dist(mid) <= (SWITCH_SYMBOL_REACH_H + GLYPH_MAX_H) * h)
        .collect()
}

/// A switch symbol drawn as plain linework (Q6602): the `S` the import neither made a block of
/// nor read as a letter, its strokes left loose by the designation printed beside it. Its strokes
/// together are this many designation heights across, at least and at most (smaller is lettering
/// of the designation's own size, larger a fixture's or a wall's drawing).
const SHAPE_MIN_H: f64 = 1.5;
const SHAPE_MAX_H: f64 = GLYPH_MAX_H;
/// Its narrower side is at least this share of its wider one (thinner is a line, a tick).
const SHAPE_ASPECT: f64 = 0.25;
/// Its strokes meet within this share of a designation height.
const SHAPE_JOIN_H: f64 = 0.2;
/// It is drawn curving both ways, as a letter `S` is (each way at least this far, radians,
/// along one of its strokes followed end to end). A box, a triangle, a circle and a receptacle's
/// circle and bars turn one way or none: those are other symbols.
const SHAPE_TURN: f64 = 1.2;
/// Strokes of one shape, corners of one stroke, strokes looked at by one label, and strokes of
/// one sheet filed, at most.
const MAX_SHAPE_STROKES: usize = 48;
const MAX_STROKE_POINTS: usize = 128;
const MAX_NEAR_STROKES: usize = 600;
pub(crate) const MAX_STROKES: usize = 400_000;

/// A sheet's short strokes (lines, polylines with their arcs, arcs, filled outlines' loops), each
/// no larger than a switch symbol drawn by lettering `h` high, filed by their middles: to find the
/// symbols drawn as loose linework by a designation (Q6602).
pub(crate) struct Strokes {
    strokes: Vec<(Vec<Vec2>, [f64; 4])>,
    cell: f64,
    largest: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl Strokes {
    /// The strokes of a sheet's objects lettered about `h` high.
    pub(crate) fn of<'a>(objects: impl IntoIterator<Item = &'a cadaddy_doc::EntityKind>, h: f64) -> Strokes {
        let h = if h.is_finite() && h > 0.0 { h } else { 1.0 };
        let largest = SHAPE_MAX_H * h;
        let mut s = Strokes { strokes: Vec::new(), cell: largest, largest, grid: HashMap::new() };
        let mut add = |pts: Vec<Vec2>| {
            if s.strokes.len() >= MAX_STROKES || pts.len() < 2 || pts.len() > MAX_STROKE_POINTS || !pts.iter().all(|p| p.is_finite()) {
                return;
            }
            let b = pts.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| {
                [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
            });
            let size = (b[2] - b[0]).max(b[3] - b[1]);
            if !(size > 0.0 && size <= largest) {
                return;
            }
            let key = Self::key_of(Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0), s.cell);
            s.grid.entry(key).or_default().push(s.strokes.len());
            s.strokes.push((pts, b));
        };
        for k in objects {
            match k {
                cadaddy_doc::EntityKind::Line(l) => add(vec![Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y)]),
                cadaddy_doc::EntityKind::LwPolyline(pl) if pl.vertices.len() < MAX_STROKE_POINTS / 2 => {
                    let n = pl.vertices.len();
                    let mut pts: Vec<Vec2> = Vec::new();
                    for (i, v) in pl.vertices.iter().enumerate() {
                        let a = Vec2::new(v.p.x, v.p.y);
                        pts.push(a);
                        // An arc side's middle (its bulge): the stroke curves there.
                        let next = if i + 1 < n {
                            pl.vertices.get(i + 1)
                        } else if pl.closed {
                            pl.vertices.first()
                        } else {
                            None
                        };
                        if let Some(w) = next {
                            let b = Vec2::new(w.p.x, w.p.y);
                            let d = b - a;
                            let l = d.len();
                            if v.bulge.is_finite() && v.bulge.abs() > 1e-6 && l > 0.0 {
                                pts.push(a.mid(b) + Vec2::new(d.y, -d.x) * (v.bulge * 0.5));
                            }
                            if i + 1 == n {
                                pts.push(b);
                            }
                        }
                    }
                    add(pts);
                }
                cadaddy_doc::EntityKind::Arc(a) if a.radius.is_finite() && a.radius > 0.0 && a.start.is_finite() && a.end.is_finite() => {
                    let c = Vec2::new(a.center.x, a.center.y);
                    let mut sweep = (a.end - a.start).rem_euclid(std::f64::consts::TAU);
                    if sweep <= 1e-9 {
                        sweep = std::f64::consts::TAU;
                    }
                    add((0..=12).map(|i| c + Vec2::from_angle(a.start + sweep * f64::from(i) / 12.0) * a.radius).collect());
                }
                cadaddy_doc::EntityKind::Hatch(hh) => {
                    for lp in hh.loops.iter().take(8) {
                        let mut pts: Vec<Vec2> = lp.vertices.iter().take(MAX_STROKE_POINTS).map(|v| Vec2::new(v.p.x, v.p.y)).collect();
                        if let Some(f) = pts.first().copied() {
                            pts.push(f);
                        }
                        add(pts);
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn key_of(p: Vec2, cell: f64) -> (i64, i64) {
        ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
    }

    /// The strokes with their middles within `r` of `p`, nearest first, at most
    /// [`MAX_NEAR_STROKES`].
    fn near(&self, p: Vec2, r: f64) -> Vec<usize> {
        let (x0, y0) = Self::key_of(p - Vec2::new(r, r), self.cell);
        let (x1, y1) = Self::key_of(p + Vec2::new(r, r), self.cell);
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 400 {
            return Vec::new();
        }
        let mid = |b: &[f64; 4]| Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let mut got: Vec<(f64, usize)> = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in self.grid.get(&(x, y)).into_iter().flatten() {
                    if let Some((_, b)) = self.strokes.get(i) {
                        let d = mid(b).dist(p);
                        if d <= r {
                            got.push((d, i));
                        }
                    }
                }
            }
        }
        got.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        got.into_iter().take(MAX_NEAR_STROKES).map(|(_, i)| i).collect()
    }

    /// The middles of the switch symbols drawn as loose linework by a designation, nearest first:
    /// strokes meeting each other into one shape at a switch symbol's size
    /// ([`SHAPE_MIN_H`]–[`SHAPE_MAX_H`] designation heights across), within
    /// [`SWITCH_SYMBOL_REACH_H`] of it, curving both ways as an `S` does ([`SHAPE_TURN`]), on no
    /// lettering of `texts` (a word drawn by strokes is lettering) and with no device of `taken`
    /// on it.
    pub(crate) fn switch_shapes(&self, label: &TextItem, texts: &[&TextItem], taken: &[Vec2]) -> Vec<Vec2> {
        let h = label.height;
        if !h.is_finite() || h <= 0.0 {
            return Vec::new();
        }
        let (s, e, _) = baseline(label);
        let mid = s.mid(e);
        let reach = SWITCH_SYMBOL_REACH_H * h;
        let ids = self.near(mid, reach + SHAPE_MAX_H * h + 2.0 * self.largest);
        let join = SHAPE_JOIN_H * h;
        // The strokes meeting each other: one shape.
        let mut root: Vec<usize> = (0..ids.len()).collect();
        fn find(root: &mut [usize], mut i: usize) -> usize {
            for _ in 0..MAX_NEAR_STROKES {
                let Some(&r) = root.get(i) else { return i };
                if r == i {
                    return i;
                }
                i = r;
            }
            i
        }
        let strokes: Vec<&(Vec<Vec2>, [f64; 4])> = ids.iter().filter_map(|i| self.strokes.get(*i)).collect();
        for (i, a) in strokes.iter().enumerate() {
            for (j, b) in strokes.iter().enumerate().skip(i + 1) {
                let (ba, bb) = (a.1, b.1);
                if ba[0] - join > bb[2] || bb[0] - join > ba[2] || ba[1] - join > bb[3] || bb[1] - join > ba[3] {
                    continue;
                }
                if meet(&a.0, &b.0, join) {
                    let (ri, rj) = (find(&mut root, i), find(&mut root, j));
                    if let Some(r) = root.get_mut(ri) {
                        *r = rj;
                    }
                }
            }
        }
        let mut shapes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..strokes.len() {
            let r = find(&mut root, i);
            shapes.entry(r).or_default().push(i);
        }
        let on_lettering = |p: Vec2| {
            std::iter::once(label).chain(texts.iter().copied()).any(|t| {
                let (a, b, th) = baseline(t);
                th > 0.0 && seg_dist(p, a, b) <= 0.5 * th
            })
        };
        let mut out: Vec<(f64, Vec2)> = Vec::new();
        for members in shapes.values() {
            if members.len() > MAX_SHAPE_STROKES {
                continue;
            }
            let b = members
                .iter()
                .filter_map(|i| strokes.get(*i))
                .fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, (_, q)| {
                    [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[2]), b[3].max(q[3])]
                });
            let (w, ht) = (b[2] - b[0], b[3] - b[1]);
            let size = w.max(ht);
            let c = Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
            if !(size >= SHAPE_MIN_H * h && size <= SHAPE_MAX_H * h && w.min(ht) >= SHAPE_ASPECT * size && c.is_finite() && c.dist(mid) <= reach) {
                continue;
            }
            if on_lettering(c) || taken.iter().any(|p| p.dist(c) <= 0.5 * size) {
                continue;
            }
            let paths = joined(members.iter().filter_map(|i| strokes.get(*i)).map(|(p, _)| p.clone()).collect(), join);
            if !paths.iter().any(|p| turns_both_ways(p, 0.02 * size)) {
                continue;
            }
            out.push((c.dist(mid), c));
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, c)| c).collect()
    }
}

/// Whether two strokes meet: a corner of one within `tol` of the other.
fn meet(a: &[Vec2], b: &[Vec2], tol: f64) -> bool {
    let near = |p: &[Vec2], q: &[Vec2]| p.iter().any(|x| q.windows(2).any(|w| matches!(w, [m, n] if seg_dist(*x, *m, *n) <= tol)));
    near(a, b) || near(b, a)
}

/// Strokes joined end to end where their ends meet (within `tol`), each turned to follow on. A
/// closed outline stays as it is.
fn joined(mut paths: Vec<Vec<Vec2>>, tol: f64) -> Vec<Vec<Vec2>> {
    let open = |p: &[Vec2]| p.first().zip(p.last()).is_some_and(|(a, b)| a.dist(*b) > tol);
    for _ in 0..MAX_SHAPE_STROKES {
        // The first two open paths with ends meeting: (which, which, flip the first, flip the second).
        let mut pair: Option<(usize, usize, bool, bool)> = None;
        'find: for (i, a) in paths.iter().enumerate() {
            for (j, b) in paths.iter().enumerate().skip(i + 1) {
                if !open(a) || !open(b) {
                    continue;
                }
                let (Some(&a0), Some(&a1), Some(&b0), Some(&b1)) = (a.first(), a.last(), b.first(), b.last()) else { continue };
                let how = if a1.dist(b0) <= tol {
                    Some((false, false))
                } else if a1.dist(b1) <= tol {
                    Some((false, true))
                } else if a0.dist(b0) <= tol {
                    Some((true, false))
                } else if a0.dist(b1) <= tol {
                    Some((true, true))
                } else {
                    None
                };
                if let Some((fa, fb)) = how {
                    pair = Some((i, j, fa, fb));
                    break 'find;
                }
            }
        }
        let Some((i, j, fa, fb)) = pair else { break };
        let mut b = paths.remove(j);
        if fb {
            b.reverse();
        }
        let Some(a) = paths.get_mut(i) else { break };
        if fa {
            a.reverse();
        }
        a.extend(b.into_iter().skip(1));
    }
    paths
}

/// Whether a stroke, followed along, turns left and right each at least [`SHAPE_TURN`] (corners
/// closer than `eps` taken as one).
fn turns_both_ways(pts: &[Vec2], eps: f64) -> bool {
    let mut p: Vec<Vec2> = Vec::new();
    for q in pts {
        if p.last().is_none_or(|l| l.dist(*q) > eps) {
            p.push(*q);
        }
    }
    let closed = p.len() > 3 && p.first().zip(p.last()).is_some_and(|(a, b)| a.dist(*b) <= eps.max(1e-9));
    if closed {
        p.pop();
    }
    let n = p.len();
    if n < 3 {
        return false;
    }
    let (mut left, mut right) = (0.0f64, 0.0f64);
    let corners = if closed { n } else { n - 2 };
    for i in 0..corners {
        let (Some(a), Some(b), Some(c)) = (p.get(i), p.get((i + 1) % n), p.get((i + 2) % n)) else { continue };
        let (u, v) = (*b - *a, *c - *b);
        let t = u.cross(v).atan2(u.dot(v));
        if t > 0.0 {
            left += t;
        } else {
            right -= t;
        }
    }
    left >= SHAPE_TURN && right >= SHAPE_TURN
}

/// Where the switch a designation names is drawn, and how that was found (Q6337, Q6602): the
/// leader's end from it; else the nearest switch symbol by it, one the import read as a big
/// letter ([`glyph_symbols`]) or one drawn as loose linework ([`Strokes::switch_shapes`], none
/// of `taken` on it); else its own point (said so).
pub(crate) fn locate_switch(
    label: &TextItem,
    texts: &[&TextItem],
    leaders: Option<&Leaders>,
    strokes: Option<&Strokes>,
    taken: &[Vec2],
) -> (Vec2, Spot) {
    let glyphs = glyph_symbols(label, texts);
    let shapes = strokes.map(|s| s.switch_shapes(label, texts, taken)).unwrap_or_default();
    let all: Vec<Vec2> = glyphs.iter().chain(shapes.iter()).copied().collect();
    let (at, spot) = locate(label, &[], leaders, &all, SWITCH_SYMBOL_REACH_H);
    let drawn = shapes.iter().any(|q| q.dist(at) <= 1e-9) && !glyphs.iter().any(|q| q.dist(at) <= 1e-9);
    (at, if spot == Spot::Symbol && drawn { Spot::Linework } else { spot })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 4.0, rotation: 0.0 }
    }

    #[test]
    fn a_tags_leaders_name_the_symbols_drawn_at_their_tips() {
        // Q6718: `W` printed at (0,0) with two leaders, one to a small circle, one to an arc on a
        // wall face with its twin back to back on the other face; `V` with a leader into empty
        // space; `U` with a level leader (a wall's or a cabinet's edge, no leader).
        use cadaddy_doc::{Arc, Circle, Common, EntityKind, Line, Space};
        use cadaddy_geom::Vec3;
        let mut d = cadaddy_doc::Drawing::default();
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        for k in [
            line((1.0, 3.0), (-30.0, -20.0)),
            EntityKind::Circle(Circle { center: Vec3::new(-32.0, -22.0, 0.0), radius: 2.0 }),
            line((3.5, 3.0), (40.0, -25.0)),
            EntityKind::Arc(Arc { center: Vec3::new(40.0, -27.0, 0.0), radius: 2.0, start: 0.0, end: std::f64::consts::PI }),
            EntityKind::Arc(Arc { center: Vec3::new(40.0, -31.0, 0.0), radius: 2.0, start: std::f64::consts::PI, end: 2.0 * std::f64::consts::PI }),
            line((201.0, 3.0), (170.0, -25.0)),
            line((404.0, 2.0), (440.0, 2.0)),
            EntityKind::Circle(Circle { center: Vec3::new(442.0, 2.0, 0.0), radius: 2.0 }),
        ] {
            d.add(&Space::Model, Common::default(), k).ok();
        }
        let drawn = drawn_copies(&d);
        let tags = [text("W", 0.0, 0.0), text("V", 200.0, 0.0), text("U", 400.0, 0.0)];
        let lettering: Vec<&TextItem> = tags.iter().collect();
        let found = LeaderSymbols::of(&d, d.model.iter().map(|e| e.as_ref()), &drawn, &lettering, 4.0);
        let none = cadaddy_doc::Handle(0);
        let mut w: Vec<(i64, i64)> = found.named(&tags[0], &[], none).iter().map(|p| (p.x.round() as i64, p.y.round() as i64)).collect();
        w.sort();
        assert_eq!(w, vec![(-32, -22), (40, -32), (40, -26)]);
        assert!(found.named(&tags[1], &[], none).is_empty(), "a leader into empty space names nothing");
        assert!(found.named(&tags[2], &[], none).is_empty(), "a level line is no leader");
        // Hostile heights and points name nothing.
        let bad = TextItem { value: "W".into(), at: Vec2::new(0.0, 0.0), height: f64::NAN, rotation: 0.0 };
        assert!(found.named(&bad, &[], none).is_empty());
        let far = TextItem { value: "W".into(), at: Vec2::new(f64::INFINITY, 0.0), height: 4.0, rotation: 0.0 };
        assert!(found.named(&far, &[], none).is_empty());
    }

    #[test]
    fn a_label_on_a_leader_locates_the_far_end_never_itself() {
        // `X-7` printed at (0,0), its leader from the lettering's end down and across to (40,-30).
        let l = text("X-7", 0.0, 0.0);
        let leaders = Leaders::new(vec![(Vec2::new(10.5, 2.0), Vec2::new(30.0, -20.0)), (Vec2::new(30.0, -20.0), Vec2::new(40.0, -30.0))], 8.0);
        let (at, spot) = locate(&l, &[], Some(&leaders), &[], 6.0);
        assert_eq!(spot, Spot::Leader);
        assert!(at.dist(Vec2::new(40.0, -30.0)) < 1e-9, "{at:?}");
        // A symbol drawn by the tip is the one it points at.
        let (at, _) = locate(&l, &[], Some(&leaders), &[Vec2::new(42.0, -31.0), Vec2::new(2.0, 1.0)], 6.0);
        assert!(at.dist(Vec2::new(42.0, -31.0)) < 1e-9, "{at:?}");
    }

    #[test]
    fn a_level_line_ending_in_an_arrowhead_is_a_leader() {
        // `X-7` at (0,0), a level line from the lettering's end to (40,2) with a filled arrowhead
        // there: a leader; with the head at the lettering's end instead, it points at the label.
        let l = text("X-7", 0.0, 0.0);
        let head = |c: [f64; 2]| {
            cadaddy_doc::EntityKind::Solid(cadaddy_doc::Solid {
                corners: [
                    cadaddy_geom::Vec3::new(c[0], c[1] - 1.0, 0.0),
                    cadaddy_geom::Vec3::new(c[0] + 2.0, c[1], 0.0),
                    cadaddy_geom::Vec3::new(c[0], c[1] + 1.0, 0.0),
                    cadaddy_geom::Vec3::new(c[0], c[1] + 1.0, 0.0),
                ],
            })
        };
        let line = cadaddy_doc::EntityKind::Line(cadaddy_doc::Line {
            a: cadaddy_geom::Vec3::new(11.0, 2.0, 0.0),
            b: cadaddy_geom::Vec3::new(40.0, 2.0, 0.0),
        });
        let leaders = Leaders::of([line.clone(), head([39.0, 2.0])].iter(), 8.0);
        assert_eq!(locate(&l, &[], Some(&leaders), &[], 6.0).1, Spot::Leader);
        let backwards = Leaders::of([line.clone(), head([10.0, 2.0])].iter(), 8.0);
        assert_eq!(locate(&l, &[], Some(&backwards), &[], 6.0).1, Spot::Label);
        // With no head it is a plain line: no leader, unless it ends on a symbol the caller knows.
        let bare = Leaders::of([line.clone()].iter(), 8.0);
        let on = |p: Vec2| p.dist(Vec2::new(41.0, 2.0)) <= 3.0;
        assert!(bare.leader_ends(&l, &[]).is_empty() && bare.plain_ends(&l, &[], &|_| false).is_empty());
        assert_eq!(bare.plain_ends(&l, &[], &on), [Vec2::new(40.0, 2.0)]);
        // Beside another leader to a symbol (labels side by side) it is no wall's face; beside a
        // wall's other face that ends on nothing it is.
        let twin = cadaddy_doc::EntityKind::Line(cadaddy_doc::Line {
            a: cadaddy_geom::Vec3::new(20.0, 10.0, 0.0),
            b: cadaddy_geom::Vec3::new(40.0, 10.0, 0.0),
        });
        let on_both = |p: Vec2| on(p) || p.dist(Vec2::new(41.0, 10.0)) <= 3.0;
        assert_eq!(Leaders::of([line.clone(), twin.clone()].iter(), 8.0).plain_ends(&l, &[], &on_both), [Vec2::new(40.0, 2.0)]);
        assert!(Leaders::of([line, twin].iter(), 8.0).plain_ends(&l, &[], &on).is_empty());
    }

    #[test]
    fn a_wall_face_by_a_label_is_no_leader() {
        // A wall's two faces 2 heights apart pass by the label: no leader, the label's point
        // (said so) when no symbol is by it either.
        let l = text("X-7", 0.0, 0.0);
        let leaders = Leaders::new(vec![(Vec2::new(14.0, 2.0), Vec2::new(14.0, 100.0)), (Vec2::new(22.0, 2.0), Vec2::new(22.0, 100.0))], 8.0);
        let (at, spot) = locate(&l, &[], Some(&leaders), &[], 6.0);
        assert_eq!((spot, at), (Spot::Label, l.at));
        assert!(Spot::Label.basis("X-7", "Z-1").contains("location to check"));
        // A single level line from the lettering's end (a cabinet's edge) is no leader either.
        let edge = Leaders::new(vec![(Vec2::new(11.0, 2.0), Vec2::new(60.0, 2.0))], 8.0);
        assert_eq!(locate(&l, &[], Some(&edge), &[], 6.0).1, Spot::Label);
        // Too long to be a leader (a grid line).
        let grid = Leaders::new(vec![(Vec2::new(11.0, 2.0), Vec2::new(400.0, -300.0))], 8.0);
        assert_eq!(locate(&l, &[], Some(&grid), &[], 6.0).1, Spot::Label);
        assert_eq!(Spot::key_of_basis(&Spot::Label.basis("X-7", "Z-1")), "label");
        assert_eq!(Spot::key_of_basis(&Spot::Leader.basis("X-7", "Z-1")), "leader");
    }

    #[test]
    fn with_no_leader_the_nearest_free_symbol_of_its_kind_within_reach() {
        let l = text("D,b", 0.0, 0.0);
        let (at, spot) = locate(&l, &[], None, &[Vec2::new(-12.0, 3.0), Vec2::new(60.0, 0.0)], 6.0);
        assert_eq!(spot, Spot::Symbol);
        assert!(at.dist(Vec2::new(-12.0, 3.0)) < 1e-9);
        // Beyond reach: none.
        let (_, spot) = locate(&l, &[], None, &[Vec2::new(60.0, 0.0)], 6.0);
        assert_eq!(spot, Spot::Label);
    }

    #[test]
    fn a_leader_from_a_keynote_marker_printed_with_the_label_counts() {
        // `X-7` beside a keynote's marker `31`: the leader leaves the marker.
        let l = text("X-7", 20.0, 0.0);
        let marker = text("31", 0.0, 0.0);
        let leaders = Leaders::new(vec![(Vec2::new(-1.0, 2.0), Vec2::new(-30.0, 25.0))], 8.0);
        let (at, spot) = locate(&l, &[&marker], Some(&leaders), &[], 6.0);
        assert_eq!(spot, Spot::Leader);
        assert!(at.dist(Vec2::new(-30.0, 25.0)) < 1e-9, "{at:?}");
    }

    #[test]
    fn a_switch_symbol_read_as_a_big_letter_is_the_symbol_its_designation_names() {
        // The switch's `S` strokes read as a `1` four times the designation's height, beside `D,b`.
        let l = text("D,b", 20.0, 10.0);
        let glyph = TextItem { value: "1".into(), at: Vec2::new(0.0, 0.0), height: 16.0, rotation: 0.0 };
        let small = text("c", 4.0, 30.0);
        let far = TextItem { value: "1".into(), at: Vec2::new(400.0, 0.0), height: 16.0, rotation: 0.0 };
        let syms = glyph_symbols(&l, &[&glyph, &small, &far]);
        assert_eq!(syms.len(), 1, "{syms:?}");
        let (at, spot) = locate(&l, &[], None, &syms, SWITCH_SYMBOL_REACH_H);
        assert_eq!(spot, Spot::Symbol);
        assert!(at.dist(Vec2::new(6.4, 8.0)) < 1e-9, "{at:?}");
    }

    /// An `S` drawn as one stroke `2r` wide and `4r` high about `c`: round its upper bowl the
    /// clock's other way, then round its lower bowl clockwise.
    fn s_stroke(c: Vec2, r: f64) -> Vec<Vec2> {
        let top = c + Vec2::new(0.0, r);
        let bottom = c - Vec2::new(0.0, r);
        let deg = |d: f64| d.to_radians();
        let mut pts: Vec<Vec2> = (0..=10).map(|i| top + Vec2::from_angle(deg(20.0 + 250.0 * f64::from(i) / 10.0)) * r).collect();
        pts.extend((1..=10).map(|i| bottom + Vec2::from_angle(deg(90.0 - 250.0 * f64::from(i) / 10.0)) * r));
        pts
    }

    fn pline(pts: &[Vec2], closed: bool) -> cadaddy_doc::EntityKind {
        cadaddy_doc::EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
            vertices: pts.iter().map(|p| cadaddy_geom::PolyVertex { p: *p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
            closed,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        })
    }

    #[test]
    fn a_keynotes_arrow_to_the_symbol_by_a_label_is_no_leader_from_the_label() {
        // Q6603: a switch's designation `3,a` at (0, 0); a keynote's marker `2` in its box at
        // (-60, 40) with its arrow slanting down to the switch symbol beside the designation, its
        // head by the lettering's start. Another label `X-1` at (60, -40) with a line from the
        // designation's end slanting to it. Neither is the designation's leader.
        let l = text("3,a", 0.0, 0.0);
        let marker = text("2", -60.0, 40.0);
        let other = text("X-1", 60.0, -40.0);
        let segs = vec![(Vec2::new(-1.0, 1.0), Vec2::new(-52.0, 40.0)), (Vec2::new(12.5, 2.0), Vec2::new(60.0, -38.0))];
        let leaders = Leaders::new(segs.clone(), 8.0).with_lettering(&[&l, &marker, &other]);
        let (at, spot) = locate(&l, &[], Some(&leaders), &[], 0.0);
        assert_eq!(spot, Spot::Label, "{at:?}");
        // Without the sheet's lettering known, the arrow is taken for its leader.
        let (_, spot) = locate(&l, &[], Some(&Leaders::new(segs, 8.0)), &[], 0.0);
        assert_eq!(spot, Spot::Leader);
        // A keynote's marker printed with the label (its own) does not stop its leader.
        let beside = text("2", -10.0, 0.0);
        let leaders = Leaders::new(vec![(Vec2::new(-11.0, 1.0), Vec2::new(-40.0, -30.0))], 8.0).with_lettering(&[&l, &beside]);
        let (at, spot) = locate(&l, &[&beside], Some(&leaders), &[], 0.0);
        assert_eq!(spot, Spot::Leader, "{at:?}");
    }

    #[test]
    fn a_line_with_its_arrowhead_by_the_label_points_at_it_and_is_no_leader_from_it() {
        // Q6603: a symbol block's leader stamped beside another symbol (the import draws every
        // copy of a block alike) ends, arrowhead and all, by a switch's designation `3,a`.
        let l = text("3,a", 0.0, 0.0);
        let line = pline(&[Vec2::new(-1.0, 1.0), Vec2::new(-30.0, 30.0), Vec2::new(-40.0, 30.0)], false);
        let head_by_label = pline(&[Vec2::new(-1.0, 1.0), Vec2::new(-4.5, 2.0), Vec2::new(-2.0, 4.5)], true);
        let head_far = pline(&[Vec2::new(-40.0, 30.0), Vec2::new(-36.0, 31.5), Vec2::new(-36.0, 28.5)], true);
        let at_label = Leaders::of([&line, &head_by_label], 16.0);
        assert_eq!(locate(&l, &[], Some(&at_label), &[], 0.0).1, Spot::Label);
        // Its arrowhead at the far end: the label's own leader, to there.
        let at_far = Leaders::of([&line, &head_far], 16.0);
        let (at, spot) = locate(&l, &[], Some(&at_far), &[], 0.0);
        assert_eq!(spot, Spot::Leader);
        assert!(at.dist(Vec2::new(-40.0, 30.0)) < 1e-9, "{at:?}");
        // A filled one (a solid of three corners, its fourth on its third) is one too.
        let solid = cadaddy_doc::EntityKind::Solid(cadaddy_doc::Solid {
            corners: [
                cadaddy_geom::Vec3::new(-1.0, 1.0, 0.0),
                cadaddy_geom::Vec3::new(-4.5, 2.0, 0.0),
                cadaddy_geom::Vec3::new(-2.0, 4.5, 0.0),
                cadaddy_geom::Vec3::new(-2.0, 4.5, 0.0),
            ],
        });
        assert_eq!(locate(&l, &[], Some(&Leaders::of([&line, &solid], 16.0)), &[], 0.0).1, Spot::Label);
    }

    #[test]
    fn a_leader_the_import_took_into_a_symbol_block_is_followed() {
        // Q6603: a PDF import's symbol block (a receptacle's circle and the strokes around its
        // tag) holds the leader of a label printed beside it: from (-28, 6) by the label's end,
        // level to (-20, 6), then slanting down to (12, -8) by the block's own circle. Inserted
        // at (100, 50). A loose line and a closed outline beside it.
        use cadaddy_doc::{Block, Common, EntityKind, Insert, Line, Space};
        use cadaddy_geom::Vec3;
        let mut d = cadaddy_doc::Drawing::default();
        let mut b = Block::new("PDF-SYM-1");
        for kind in [
            EntityKind::Circle(cadaddy_doc::Circle { center: Vec3::ZERO, radius: 3.0 }),
            pline(&[Vec2::new(-28.0, 6.0), Vec2::new(-20.0, 6.0), Vec2::new(12.0, -8.0)], false),
        ] {
            b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: Common::default(), kind });
        }
        d.blocks.insert("PDF-SYM-1".into(), std::sync::Arc::new(b));
        let ins = Insert {
            block: "PDF-SYM-1".into(),
            insert: Vec3::new(100.0, 50.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        let copy = Insert { insert: Vec3::new(300.0, 50.0, 0.0), ..ins.clone() };
        d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).ok();
        // A second copy of the symbol: the block's leader is stamped there too, and is not its own.
        d.add(&Space::Model, Common::default(), EntityKind::Insert(copy)).ok();
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(0.0, 0.0, 0.0), b: Vec3::new(5.0, 0.0, 0.0) })).ok();
        d.add(&Space::Model, Common::default(), pline(&[Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(4.0, 4.0), Vec2::new(0.0, 4.0)], true))
            .ok();
        let drawn = drawn_copies(&d);
        assert_eq!(drawn.len(), 1);
        let mut pieces = Vec::new();
        for e in d.model.iter() {
            leader_pieces(&d, e, &drawn, &mut pieces);
        }
        // The block's leader (opened where its first copy is drawn) and the loose line; no
        // circle, no outline of four corners, nothing of the second copy.
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        let leaders = Leaders::of(pieces.iter(), 16.0);
        // `X-8` printed so its lettering ends by the leader's start.
        let l = text("X-8", 60.0, 54.0);
        let (at, spot) = locate(&l, &[], Some(&leaders), &[], 0.0);
        assert_eq!(spot, Spot::Leader);
        assert!(at.dist(Vec2::new(112.0, 42.0)) < 1e-6, "{at:?}");
    }

    #[test]
    fn a_switch_symbol_drawn_as_loose_linework_is_the_one_its_designation_names() {
        // Q6602: `D,b` 4 high at (20, 10); beside it a switch's `S` drawn as one loose stroke
        // (3.5 heights high) about (8, 12); farther off a box (a junction box's) and a circle.
        let l = text("D,b", 20.0, 10.0);
        let objects = [
            pline(&s_stroke(Vec2::new(8.0, 12.0), 3.5), false),
            pline(&[Vec2::new(40.0, 0.0), Vec2::new(52.0, 0.0), Vec2::new(52.0, 12.0), Vec2::new(40.0, 12.0)], true),
            cadaddy_doc::EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::new(20.0, 30.0, 0.0), radius: 5.0 }),
        ];
        let strokes = Strokes::of(objects.iter(), 4.0);
        let (at, spot) = locate_switch(&l, &[], None, Some(&strokes), &[]);
        assert_eq!(spot, Spot::Linework);
        assert!(at.dist(Vec2::new(8.0, 12.0)) < 1.0, "{at:?}");
        assert_eq!(Spot::key_of_basis(&Spot::Linework.basis("D,b", "Z-1")), "linework");
        // A device standing on it already: it is that one's, the designation stays (said so).
        let (at, spot) = locate_switch(&l, &[], None, Some(&strokes), &[Vec2::new(8.5, 11.0)]);
        assert_eq!((spot, at), (Spot::Label, l.at));
        // Out of reach (another room's switch): none.
        let far = text("D,b", 80.0, 10.0);
        assert_eq!(locate_switch(&far, &[], None, Some(&strokes), &[]).1, Spot::Label);
        // No strokes looked at: as before, its label.
        assert_eq!(locate_switch(&l, &[], None, None, &[]).1, Spot::Label);
    }

    #[test]
    fn an_s_in_two_strokes_arcs_or_a_filled_outline_is_found_a_box_or_a_bowl_is_not() {
        let l = text("3,a", 20.0, 10.0);
        let c = Vec2::new(8.0, 12.0);
        let s = s_stroke(c, 3.5);
        let (upper, lower) = s.split_at(11);
        // Its two bowls drawn apart, the lower one backwards: joined end to end, it curves both ways.
        let mut back: Vec<Vec2> = lower.to_vec();
        back.insert(0, *upper.last().unwrap());
        back.reverse();
        let two = [pline(upper, false), pline(&back, false)];
        let (at, spot) = locate_switch(&l, &[], None, Some(&Strokes::of(two.iter(), 4.0)), &[]);
        assert_eq!(spot, Spot::Linework, "two strokes");
        assert!(at.dist(c) < 1.0, "{at:?}");
        // Drawn by two arcs.
        let arcs = [
            cadaddy_doc::EntityKind::Arc(cadaddy_doc::Arc {
                center: cadaddy_geom::Vec3::new(8.0, 15.5, 0.0),
                radius: 3.5,
                start: 20f64.to_radians(),
                end: 270f64.to_radians(),
            }),
            cadaddy_doc::EntityKind::Arc(cadaddy_doc::Arc {
                center: cadaddy_geom::Vec3::new(8.0, 8.5, 0.0),
                radius: 3.5,
                start: (-160f64).to_radians(),
                end: 90f64.to_radians(),
            }),
        ];
        assert_eq!(locate_switch(&l, &[], None, Some(&Strokes::of(arcs.iter(), 4.0)), &[]).1, Spot::Linework, "arcs");
        // A filled outline (a letter's glyph the import kept as a fill): the stroke and back,
        // a little apart.
        let mut outline: Vec<Vec2> = s.iter().map(|p| *p + Vec2::new(0.3, 0.0)).collect();
        outline.extend(s.iter().rev().map(|p| *p - Vec2::new(0.3, 0.0)));
        let fill = cadaddy_doc::EntityKind::Hatch(Box::new(cadaddy_doc::Hatch {
            pattern: "SOLID".into(),
            solid: true,
            loops: vec![cadaddy_doc::HatchLoop {
                vertices: outline.iter().map(|p| cadaddy_geom::PolyVertex { p: *p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
                outer: true,
                sources: Vec::new(),
                curves: Vec::new(),
            }],
            scale: 1.0,
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: None,
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        }));
        assert_eq!(locate_switch(&l, &[], None, Some(&Strokes::of([&fill], 4.0)), &[]).1, Spot::Linework, "filled outline");
        // A box, a triangle, a bowl (an arc one way), a receptacle's circle and bars: none.
        let others = [
            pline(&[Vec2::new(2.0, 6.0), Vec2::new(14.0, 6.0), Vec2::new(14.0, 18.0), Vec2::new(2.0, 18.0)], true),
            pline(&[Vec2::new(2.0, -10.0), Vec2::new(14.0, -10.0), Vec2::new(8.0, 0.0)], true),
            pline(upper, false),
            cadaddy_doc::EntityKind::Line(cadaddy_doc::Line {
                a: cadaddy_geom::Vec3::new(30.0, 20.0, 0.0),
                b: cadaddy_geom::Vec3::new(30.0, 30.0, 0.0),
            }),
        ];
        for k in &others {
            assert_eq!(locate_switch(&l, &[], None, Some(&Strokes::of([k], 4.0)), &[]).1, Spot::Label, "{k:?}");
        }
        // Its own lettering drawn by strokes (each letter its height or less), and a word printed
        // over a stroke drawn like an `S` (the word's own letter): lettering, no symbol.
        let small = [pline(&s_stroke(Vec2::new(22.0, 12.0), 0.9), false)];
        assert_eq!(locate_switch(&l, &[], None, Some(&Strokes::of(small.iter(), 4.0)), &[]).1, Spot::Label);
        let word = TextItem { value: "BATH".into(), at: Vec2::new(0.0, 8.0), height: 8.0, rotation: 0.0 };
        let on_word = [pline(&s_stroke(Vec2::new(8.0, 12.0), 2.0), false)];
        assert_eq!(locate_switch(&l, &[&word], None, Some(&Strokes::of(on_word.iter(), 4.0)), &[]).1, Spot::Label);
    }

    #[test]
    fn hostile_input_gives_the_label_point() {
        let mut l = text("X-7", 0.0, 0.0);
        l.height = f64::NAN;
        let leaders = Leaders::new(vec![(Vec2::new(f64::NAN, 0.0), Vec2::new(1.0, 1.0))], f64::NAN);
        assert_eq!(locate(&l, &[], Some(&leaders), &[Vec2::new(f64::INFINITY, 0.0)], 6.0).1, Spot::Label);
        let junk = [pline(&[Vec2::new(f64::NAN, 0.0), Vec2::new(1.0, f64::INFINITY), Vec2::new(2.0, 2.0)], false), pline(&[], true)];
        let strokes = Strokes::of(junk.iter(), f64::NAN);
        assert_eq!(locate_switch(&l, &[], Some(&leaders), Some(&strokes), &[]).1, Spot::Label);
        let ok = text("D,b", 0.0, 0.0);
        assert_eq!(locate_switch(&ok, &[], None, Some(&strokes), &[Vec2::new(f64::NAN, 0.0)]).1, Spot::Label);
    }
}
