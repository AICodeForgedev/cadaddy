//! The marks a typical room's plans draw that the device reading left (Q6159): every symbol on a
//! unit type's enlarged plans goes into every room of the type, not only the ones the import made
//! symbol blocks of.
//!
//! A PDF import blocks a symbol only where it finds it drawn again and again on a page; a symbol
//! drawn once per enlarged view (a special purpose receptacle, a data outlet), drawn with its
//! leader or wall line touching it, or whose strokes the lettering reader took for letters stays
//! loose linework, and the device reading (which reads symbol blocks and the designations printed
//! by switches) never sees it. In each typical-room view this reads:
//!
//! - the legend's symbols drawn as loose linework: each legend row's drawing ([`Template`]) looked
//!   for in the view's linework, turned any quarter, a little larger or smaller, other linework
//!   touching it or not ([`find_symbols`]); the most detailed row wins where two rows' drawings
//!   are found at one place (a quad receptacle holds a duplex one). Its kind is the row's;
//! - the circuit labels no read device took: each a device the label names, a luminaire of the
//!   fixture mark printed over it (a mark the fixture schedule or the submittals list), else a
//!   luminaire when the legend says a lower-case letter after a circuit is a fixture's switch
//!   leg, else a receptacle where a leader from the label ends (a symbol only its circuit labels
//!   is a receptacle, as the device reading takes it). A label with no symbol and no leader is no
//!   device: text is never a device by itself (Q6719);
//! - the switch designations no read switch took, one switch for each label: the letters by
//!   one switch symbol are that switch's (`3,D,a`: one 3-way dimmer, `S3D`, on leg a).
//!
//! The marks found are new read devices (their sheet point, the view's sheet and level), so the
//! stamping puts them into every room of the type and Validate expects them there. This module
//! holds the reading; the job gives it the views, their lettering and linework, the devices
//! already read and the legend's rows.

use cadaddy_mepfix::kind::Kind;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_doc::EntityKind;
use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;

use super::readers::ReadDevice;

/// A symbol's drawn piece: a straight piece (its two ends), or a circle or arc (its centre and
/// radius).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Piece {
    Seg(Vec2, Vec2),
    Round(Vec2, f64),
}

/// Corners of one polyline looked at, at most.
const MAX_CORNERS: usize = 256;

/// The pieces an object draws into `out`: a line, a circle, an arc (as its circle), a polyline's
/// sides. Anything else draws none.
pub(crate) fn pieces(kind: &EntityKind, out: &mut Vec<Piece>) {
    match kind {
        EntityKind::Line(l) => out.push(Piece::Seg(Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y))),
        EntityKind::Circle(c) => out.push(Piece::Round(Vec2::new(c.center.x, c.center.y), c.radius)),
        EntityKind::Arc(a) => out.push(Piece::Round(Vec2::new(a.center.x, a.center.y), a.radius)),
        EntityKind::LwPolyline(pl) => {
            let pts: Vec<Vec2> = pl.vertices.iter().take(MAX_CORNERS).map(|v| Vec2::new(v.p.x, v.p.y)).collect();
            for w in pts.windows(2) {
                if let [a, b] = w {
                    out.push(Piece::Seg(*a, *b));
                }
            }
            if pl.closed
                && pts.len() > 2
                && let (Some(a), Some(b)) = (pts.last(), pts.first())
            {
                out.push(Piece::Seg(*a, *b));
            }
        }
        _ => {}
    }
}

/// A piece's box: `[x0, y0, x1, y1]`.
fn piece_box(p: &Piece) -> [f64; 4] {
    match *p {
        Piece::Seg(a, b) => [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
        Piece::Round(c, r) => [c.x - r, c.y - r, c.x + r, c.y + r],
    }
}

/// Pieces that draw nothing to look for: a straight piece of no length, a circle of no size, a
/// point far off.
fn usable(p: &Piece) -> bool {
    match *p {
        Piece::Seg(a, b) => a.is_finite() && b.is_finite() && a.dist(b) > 1e-9,
        Piece::Round(c, r) => c.is_finite() && r.is_finite() && r > 1e-9,
    }
}

/// A legend row's symbol drawing, to look for on the plans: the row's words, its sheet, the kind
/// and IFC class the row names, its pieces about the middle of their box, and the height of the
/// row's lettering (a legend and a plan letter their notes the same size on paper, so that
/// height gives the size a symbol is drawn at on a plan whatever units each page was read in).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Template {
    pub row: String,
    pub sheet: String,
    pub kind: String,
    pub ifc: String,
    pieces: Vec<Piece>,
    /// Its box's larger side.
    size: f64,
    text_h: f64,
    /// Whether its row is a low voltage device's (on no power circuit: no circuit label is its).
    pub low_voltage: bool,
    /// The lettering drawn inside it (`SD` in a smoke detector's circle, `J` in a junction
    /// box's), when its drawing is known by that too (Q6484): a copy is one only with those
    /// letters inside. Empty: its linework alone.
    pub letters: Vec<String>,
    /// Whether its drawing is a plain outline (a triangle, a square, a lone circle: each side on
    /// its outline, nothing inside), so plan linework draws it by chance (a door swing's end, a
    /// column bubble, a section mark): a copy found on a plan counts only with a second cue.
    pub simple: bool,
}

/// A legend symbol of fewer pieces than this is no drawing to look for (a lone circle is every
/// circle); one of more is lettering or a table's lines, not a symbol.
const MIN_TEMPLATE_PIECES: usize = 3;
/// A piece this near its box's edge (a share of the box) lies on it.
const BOX_EDGE_SHARE: f64 = 0.03;
const MAX_TEMPLATE_PIECES: usize = 64;

impl Template {
    /// The row's symbol from what its cell draws and its lettering's height (in the legend sheet's
    /// units). None for too few or too many pieces, or a drawing or lettering of no size.
    pub(crate) fn new(row: &str, sheet: &str, kind: &str, ifc: &str, drawn: &[Piece], text_h: f64) -> Option<Template> {
        if !(text_h.is_finite() && text_h > 0.0) {
            return None;
        }
        let drawn: Vec<Piece> = drawn.iter().filter(|p| usable(p)).copied().collect();
        if !(MIN_TEMPLATE_PIECES..=MAX_TEMPLATE_PIECES).contains(&drawn.len()) {
            return None;
        }
        let b = drawn.iter().map(piece_box).fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, q| {
            [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]
        });
        let size = (b[2] - b[0]).max(b[3] - b[1]);
        if !(size.is_finite() && size > 0.0) {
            return None;
        }
        // A plain box (every piece on the edges of its box) tells nothing apart: a keynote's, a
        // tag's and a cabinet's box are drawn the same, and the row's letters in it are lettering,
        // not linework.
        let eps = BOX_EDGE_SHARE * size;
        let on_edge = |p: Vec2| (p.x - b[0]).abs() <= eps || (p.x - b[2]).abs() <= eps || (p.y - b[1]).abs() <= eps || (p.y - b[3]).abs() <= eps;
        let plain = drawn.iter().all(|p| match *p {
            Piece::Seg(a, c) => {
                let m = (a + c) * 0.5;
                on_edge(a) && on_edge(c) && on_edge(m) && ((a.x - c.x).abs() <= eps || (a.y - c.y).abs() <= eps)
            }
            Piece::Round(..) => false,
        });
        if plain {
            return None;
        }
        let mid = Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let pieces: Vec<Piece> = drawn
            .iter()
            .map(|p| match *p {
                Piece::Seg(a, b) => Piece::Seg(a - mid, b - mid),
                Piece::Round(c, r) => Piece::Round(c - mid, r),
            })
            .collect();
        let simple = outline_only(&pieces, size);
        Some(Template {
            row: row.trim().to_string(),
            sheet: sheet.to_string(),
            kind: kind.to_string(),
            ifc: ifc.to_string(),
            pieces,
            size,
            text_h,
            low_voltage: false,
            letters: Vec::new(),
            simple,
        })
    }

    /// As [`Template::new`], except that a circle with a stroke across it (an architect's can
    /// light, `⊘`) is a drawing too, though it is two pieces: unlike a lone circle, a circle's
    /// diameter drawn across it tells it apart (Q6612).
    pub(crate) fn new_crossed(row: &str, sheet: &str, kind: &str, ifc: &str, drawn: &[Piece], text_h: f64) -> Option<Template> {
        let usable_drawn: Vec<Piece> = drawn.iter().filter(|p| usable(p)).copied().collect();
        let crossed = match usable_drawn.as_slice() {
            [Piece::Round(c, r), Piece::Seg(a, b)] | [Piece::Seg(a, b), Piece::Round(c, r)] => {
                let m = (*a + *b) * 0.5;
                m.dist(*c) <= 0.35 * r && a.dist(*b) >= *r && a.dist(*b) <= 2.2 * r
            }
            _ => false,
        };
        if !crossed {
            return Template::new(row, sheet, kind, ifc, drawn, text_h);
        }
        // Built as a lettered drawing is (one or two pieces), with no letters.
        let mut tp = Template::drawing(row, sheet, kind, ifc, &usable_drawn, text_h, &["X".to_string()])?;
        tp.letters.clear();
        tp.simple = false;
        Some(tp)
    }

    /// A symbol table's drawing (Q6484: the shared library's, a set's legend row's, an answer's):
    /// as [`Template::new`], except that a drawing known by the lettering inside it too may be
    /// one or two pieces (a circle with `SD` in it) or a plain box (a box with `J` in it).
    pub(crate) fn drawing(row: &str, sheet: &str, kind: &str, ifc: &str, drawn: &[Piece], text_h: f64, letters: &[String]) -> Option<Template> {
        let letters: Vec<String> =
            letters.iter().map(|l| l.trim().to_ascii_uppercase()).filter(|l| !l.is_empty() && l.chars().count() <= 6).take(8).collect();
        if letters.is_empty() {
            return Template::new(row, sheet, kind, ifc, drawn, text_h);
        }
        if !(text_h.is_finite() && text_h > 0.0) {
            return None;
        }
        let drawn: Vec<Piece> = drawn.iter().filter(|p| usable(p)).copied().take(MAX_TEMPLATE_PIECES + 1).collect();
        if drawn.is_empty() || drawn.len() > MAX_TEMPLATE_PIECES {
            return None;
        }
        let b = drawn.iter().map(piece_box).fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, q| {
            [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]
        });
        let size = (b[2] - b[0]).max(b[3] - b[1]);
        if !(size.is_finite() && size > 0.0) {
            return None;
        }
        let mid = Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let pieces: Vec<Piece> = drawn
            .iter()
            .map(|p| match *p {
                Piece::Seg(a, b) => Piece::Seg(a - mid, b - mid),
                Piece::Round(c, r) => Piece::Round(c - mid, r),
            })
            .collect();
        Some(Template {
            row: row.trim().to_string(),
            sheet: sheet.to_string(),
            kind: kind.to_string(),
            ifc: ifc.to_string(),
            simple: outline_only(&pieces, size),
            pieces,
            size,
            text_h,
            low_voltage: false,
            letters,
        })
    }

    /// Its pieces about the middle of their box.
    pub(crate) fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Its box's larger side, in its own sheet's units.
    pub(crate) fn size(&self) -> f64 {
        self.size
    }

    /// The lettering height it was taken at.
    pub(crate) fn text_h(&self) -> f64 {
        self.text_h
    }

    /// A copy looked for `unit` times its own size (one sheet's units over its own sheet's):
    /// [`find_symbols`] with a lettering height of 1 then looks for it at that size.
    pub(crate) fn at_unit(&self, unit: f64) -> Option<Template> {
        (unit.is_finite() && unit > 0.0).then(|| Template { text_h: 1.0 / unit, ..self.clone() })
    }
}

/// Whether a drawing is a plain outline: each straight piece on its box's edges or a side of one
/// closed outline of at most four sides with nothing inside (a triangle, a square), or one circle
/// alone.
fn outline_only(pieces: &[Piece], size: f64) -> bool {
    let rounds: Vec<(Vec2, f64)> = pieces.iter().filter_map(|p| if let Piece::Round(c, r) = *p { Some((c, r)) } else { None }).collect();
    let segs: Vec<(Vec2, Vec2)> = pieces.iter().filter_map(|p| if let Piece::Seg(a, b) = *p { Some((a, b)) } else { None }).collect();
    if segs.is_empty() {
        return rounds.len() <= 1;
    }
    if !rounds.is_empty() || segs.len() > 4 {
        return false;
    }
    // Each end met by another side's end: one closed outline.
    let eps = 4.0 * BOX_EDGE_SHARE * size;
    segs.len() >= 3
        && segs
            .iter()
            .enumerate()
            .all(|(i, (a, b))| [a, b].iter().all(|p| segs.iter().enumerate().any(|(j, (c, d))| j != i && (p.dist(*c) <= eps || p.dist(*d) <= eps))))
}

/// A view's linework, by cells, to look the legend's symbols up in.
pub(crate) struct Scene {
    pieces: Vec<Piece>,
    cell: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

/// Pieces of one view looked at, at most; and the cells one piece is filed under, at most (a
/// long wall line is found from its ends' cells and those between).
const MAX_SCENE_PIECES: usize = 200_000;
const MAX_PIECE_CELLS: i64 = 400;

impl Scene {
    /// The pieces, filed by cells of `cell` (a symbol's size or so).
    pub(crate) fn new(pieces: Vec<Piece>, cell: f64) -> Scene {
        let cell = if cell.is_finite() && cell > 0.0 { cell } else { 1.0 };
        let pieces: Vec<Piece> = pieces.into_iter().filter(usable).take(MAX_SCENE_PIECES).collect();
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, p) in pieces.iter().enumerate() {
            let b = piece_box(p);
            let (x0, y0, x1, y1) =
                ((b[0] / cell).floor() as i64, (b[1] / cell).floor() as i64, (b[2] / cell).floor() as i64, (b[3] / cell).floor() as i64);
            if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_PIECE_CELLS {
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    grid.entry((x, y)).or_default().push(i);
                }
            }
        }
        Scene { pieces, cell, grid }
    }

    /// The pieces filed within `r` of `p` (each once), with their places.
    fn near_idx(&self, p: Vec2, r: f64) -> Vec<(usize, &Piece)> {
        let (x0, y0, x1, y1) = (
            ((p.x - r) / self.cell).floor() as i64,
            ((p.y - r) / self.cell).floor() as i64,
            ((p.x + r) / self.cell).floor() as i64,
            ((p.y + r) / self.cell).floor() as i64,
        );
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_PIECE_CELLS {
            return Vec::new();
        }
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(v) = self.grid.get(&(x, y)) {
                    seen.extend(v.iter().copied());
                }
            }
        }
        seen.into_iter().filter_map(|i| self.pieces.get(i).map(|q| (i, q))).collect()
    }

    /// The pieces filed within `r` of `p` (each once).
    fn near(&self, p: Vec2, r: f64) -> Vec<&Piece> {
        let (x0, y0, x1, y1) = (
            ((p.x - r) / self.cell).floor() as i64,
            ((p.y - r) / self.cell).floor() as i64,
            ((p.x + r) / self.cell).floor() as i64,
            ((p.y + r) / self.cell).floor() as i64,
        );
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_PIECE_CELLS {
            return Vec::new();
        }
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(v) = self.grid.get(&(x, y)) {
                    seen.extend(v.iter().copied());
                }
            }
        }
        seen.into_iter().filter_map(|i| self.pieces.get(i)).collect()
    }
}

/// A legend symbol found drawn in a view: where its middle is, which template, its size there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Found {
    pub at: Vec2,
    pub template: usize,
    pub size: f64,
    /// How many quarter turns counter-clockwise from its template's drawing.
    pub turn: u8,
}

/// How much larger or smaller than its legend drawing a symbol may be drawn.
const MIN_SCALE: f64 = 0.7;
const MAX_SCALE: f64 = 1.45;
/// How far off its place a piece of a found symbol may be, as a share of the symbol's size.
const PIECE_TOL: f64 = 0.08;
/// Two straight pieces this far from parallel (radians) aren't the same.
const PARALLEL_TOL: f64 = 0.12;
/// Candidate places looked at per template in one view, at most.
const MAX_ANCHORS: usize = 20_000;

/// A turn counter-clockwise, by its cosine and sine: a quarter turn's exactly, or any angle's
/// (a drawing turned the way it aims: a camera, fix-lv-keyed-marks-beside-drawing).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    c: f64,
    s: f64,
}

impl Turn {
    /// `k` quarters counter-clockwise (exact: no rounding in the sine and cosine).
    fn quarter(k: u8) -> Turn {
        match k % 4 {
            1 => Turn { c: 0.0, s: 1.0 },
            2 => Turn { c: -1.0, s: 0.0 },
            3 => Turn { c: 0.0, s: -1.0 },
            _ => Turn { c: 1.0, s: 0.0 },
        }
    }

    /// `a` radians counter-clockwise.
    fn of(a: f64) -> Turn {
        Turn { c: a.cos(), s: a.sin() }
    }

    /// `v` turned.
    fn apply(self, v: Vec2) -> Vec2 {
        Vec2::new(v.x * self.c - v.y * self.s, v.x * self.s + v.y * self.c)
    }
}

/// `v` turned `k` quarters counter-clockwise.
fn quarter(v: Vec2, k: u8) -> Vec2 {
    match k % 4 {
        1 => Vec2::new(-v.y, v.x),
        2 => Vec2::new(-v.x, -v.y),
        3 => Vec2::new(v.y, -v.x),
        _ => v,
    }
}

/// The distance from `p` to the straight piece `a`–`b`.
fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.len2();
    if l2 <= 0.0 {
        return p.dist(a);
    }
    let u = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    p.dist(a + ab * u)
}

/// Whether two directions are parallel either way.
fn parallel(u: Vec2, v: Vec2) -> bool {
    let (lu, lv) = (u.len(), v.len());
    lu > 0.0 && lv > 0.0 && (u.cross(v) / (lu * lv)).abs() <= PARALLEL_TOL.sin()
}

/// Whether the template, turned `k`, scaled `s` and its middle put at `t`, is all drawn in the
/// scene: each circle by a circle of its size there, each straight piece by a parallel straight
/// piece through both its ends and its middle.
fn drawn_at(tp: &Template, scene: &Scene, k: Turn, s: f64, t: Vec2) -> bool {
    let tol = PIECE_TOL * tp.size * s;
    tp.pieces.iter().all(|p| match *p {
        Piece::Round(c, r) => {
            let c = t + k.apply(c) * s;
            scene.near(c, tol).into_iter().any(|q| matches!(*q, Piece::Round(qc, qr) if qc.dist(c) <= tol && (qr - r * s).abs() <= tol))
        }
        Piece::Seg(a, b) => {
            let (a, b) = (t + k.apply(a) * s, t + k.apply(b) * s);
            let m = (a + b) * 0.5;
            let on = |p: Vec2| {
                scene.near(p, tol).into_iter().any(|q| matches!(*q, Piece::Seg(qa, qb) if parallel(qb - qa, b - a) && seg_dist(p, qa, qb) <= tol))
            };
            on(a) && on(b) && on(m)
        }
    })
}

/// Whether each of the template's circles and lines (its straight pieces on one line taken
/// together) is drawn by a piece of its own in the scene, at the turn, scale and place given: a
/// drawing of three bars is no template of four, however near each other its bars are.
fn drawn_apart(tp: &Template, scene: &Scene, k: Turn, s: f64, t: Vec2) -> bool {
    let tol = PIECE_TOL * tp.size * s;
    let placed: Vec<Piece> = tp
        .pieces
        .iter()
        .map(|p| match *p {
            Piece::Round(c, r) => Piece::Round(t + k.apply(c) * s, r * s),
            Piece::Seg(a, b) => Piece::Seg(t + k.apply(a) * s, t + k.apply(b) * s),
        })
        .collect();
    // The template's lines: its straight pieces grouped where they lie on one line.
    let mut line_of: Vec<usize> = Vec::new();
    let mut lines: Vec<(Vec2, Vec2)> = Vec::new();
    for p in &placed {
        if let Piece::Seg(a, b) = *p {
            let at = lines.iter().position(|(c, d)| parallel(b - a, *d - *c) && line_dist(a, *c, *d) <= tol && line_dist(b, *c, *d) <= tol);
            match at {
                Some(i) => line_of.push(i),
                None => {
                    lines.push((a, b));
                    line_of.push(lines.len() - 1);
                }
            }
        } else {
            line_of.push(usize::MAX);
        }
    }
    // Each line's, and each circle's, candidate scene pieces.
    let mut wants: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); lines.len()];
    let mut rounds: Vec<BTreeSet<usize>> = Vec::new();
    for (p, li) in placed.iter().zip(line_of.iter()) {
        match *p {
            Piece::Round(c, r) => {
                let c2: BTreeSet<usize> = scene
                    .near_idx(c, tol)
                    .into_iter()
                    .filter(|(_, q)| matches!(**q, Piece::Round(qc, qr) if qc.dist(c) <= tol && (qr - r).abs() <= tol))
                    .map(|(i, _)| i)
                    .collect();
                rounds.push(c2);
            }
            Piece::Seg(a, b) => {
                let m = (a + b) * 0.5;
                let c2 = scene
                    .near_idx(m, tol)
                    .into_iter()
                    .filter(|(_, q)| matches!(**q, Piece::Seg(qa, qb) if parallel(qb - qa, b - a) && seg_dist(m, qa, qb) <= tol))
                    .map(|(i, _)| i);
                if let Some(w) = wants.get_mut(*li) {
                    w.extend(c2);
                }
            }
        }
    }
    let all: Vec<BTreeSet<usize>> = wants.into_iter().chain(rounds).collect();
    distinct(&all)
}

/// The distance from `p` to the whole line through `a` and `b`.
fn line_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l = ab.len();
    if l <= 0.0 {
        return p.dist(a);
    }
    ((p - a).cross(ab) / l).abs()
}

/// Whether each want can take a candidate no other want takes (a matching that covers them all).
fn distinct(wants: &[BTreeSet<usize>]) -> bool {
    if wants.len() > MAX_TEMPLATE_PIECES || wants.iter().any(BTreeSet::is_empty) {
        return false;
    }
    let mut owner: HashMap<usize, usize> = HashMap::new();
    fn take(w: usize, wants: &[BTreeSet<usize>], owner: &mut HashMap<usize, usize>, seen: &mut BTreeSet<usize>, depth: usize) -> bool {
        if depth > MAX_TEMPLATE_PIECES {
            return false;
        }
        let Some(cands) = wants.get(w) else { return false };
        for &c in cands.iter().take(64) {
            if !seen.insert(c) {
                continue;
            }
            let free = match owner.get(&c).copied() {
                None => true,
                Some(o) => take(o, wants, owner, seen, depth + 1),
            };
            if free {
                owner.insert(c, w);
                return true;
            }
        }
        false
    }
    (0..wants.len()).all(|w| take(w, wants, &mut owner, &mut BTreeSet::new(), 0))
}

/// Every place in the scene's `area` (`[x0, y0, x1, y1]`, lettered `text_h` high) where one of
/// the templates is drawn: the template's largest circle (else its longest straight piece) laid
/// on each circle (straight piece) of the scene that size or so, each quarter turn, then the rest
/// checked. Where two templates are found at one place the one of more pieces stays (the more
/// detailed symbol).
pub(crate) fn find_symbols(templates: &[Template], scene: &Scene, area: [f64; 4], text_h: f64) -> Vec<Found> {
    find_symbols_with(templates, scene, area, text_h, false, &|_| true)
}

/// [`find_symbols`], each template's circles and lines drawn by pieces of their own
/// ([`drawn_apart`]): for a set's symbol table, whose library and legend drawings differ by a
/// bar where a typical room's few views don't.
pub(crate) fn find_symbols_apart(templates: &[Template], scene: &Scene, area: [f64; 4], text_h: f64) -> Vec<Found> {
    find_symbols_with(templates, scene, area, text_h, true, &|_| true)
}

/// [`find_symbols_apart`], each copy found kept only when `accept` takes it, before two found at
/// one place are weighed: a drawing several legend rows share, told apart by the letters in it,
/// is the row its letters are (fix-lv-keyed-marks-beside-drawing).
pub(crate) fn find_symbols_apart_where(
    templates: &[Template],
    scene: &Scene,
    area: [f64; 4],
    text_h: f64,
    accept: &dyn Fn(&Found) -> bool,
) -> Vec<Found> {
    find_symbols_with(templates, scene, area, text_h, true, accept)
}

fn find_symbols_with(templates: &[Template], scene: &Scene, area: [f64; 4], text_h: f64, apart: bool, accept: &dyn Fn(&Found) -> bool) -> Vec<Found> {
    let inside = |p: Vec2| p.x >= area[0] && p.x <= area[2] && p.y >= area[1] && p.y <= area[3];
    let mut found: Vec<(Found, usize, f64)> = Vec::new();
    for (ti, tp) in templates.iter().enumerate() {
        // The scale its lettering gives: the symbol a little larger or smaller than that.
        let unit = text_h / tp.text_h;
        if !(unit.is_finite() && unit > 0.0) {
            continue;
        }
        let scales = (MIN_SCALE * unit)..=(MAX_SCALE * unit);
        let round = tp.pieces.iter().filter_map(|p| if let Piece::Round(c, r) = *p { Some((c, r)) } else { None }).max_by(|a, b| a.1.total_cmp(&b.1));
        let long = tp
            .pieces
            .iter()
            .filter_map(|p| if let Piece::Seg(a, b) = *p { Some((a, b)) } else { None })
            .max_by(|x, y| x.0.dist(x.1).total_cmp(&y.0.dist(y.1)));
        // Each candidate (turn, scale, middle).
        let mut tries: Vec<(u8, f64, Vec2)> = Vec::new();
        for q in scene.pieces.iter() {
            if tries.len() >= MAX_ANCHORS {
                break;
            }
            match (round, long, *q) {
                (Some((c, r)), _, Piece::Round(qc, qr)) if inside(qc) => {
                    let s = qr / r;
                    if scales.contains(&s) {
                        for k in 0..4u8 {
                            tries.push((k, s, qc - quarter(c, k) * s));
                        }
                    }
                }
                (None, Some((a, b)), Piece::Seg(qa, qb)) if inside(qa) || inside(qb) => {
                    let s = qa.dist(qb) / a.dist(b);
                    if !scales.contains(&s) {
                        continue;
                    }
                    for k in 0..4u8 {
                        let d = quarter(b - a, k);
                        if !parallel(d, qb - qa) {
                            continue;
                        }
                        // Its ends either way round.
                        let tol = PIECE_TOL * tp.size * s;
                        for (p, q2) in [(qa, qb), (qb, qa)] {
                            let t = p - quarter(a, k) * s;
                            if (t + quarter(b, k) * s).dist(q2) <= tol {
                                tries.push((k, s, t));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for (k, s, t) in tries {
            if !inside(t) || found.iter().any(|(f, _, _)| f.template == ti && f.at.dist(t) <= 0.5 * tp.size * s) {
                continue;
            }
            let turn = Turn::quarter(k);
            let f = Found { at: t, template: ti, size: tp.size * s, turn: k };
            if drawn_at(tp, scene, turn, s, t) && (!apart || drawn_apart(tp, scene, turn, s, t)) && accept(&f) {
                found.push((f, tp.pieces.len(), drawn_length(tp) * s));
            }
        }
    }
    // The most detailed first (the most pieces, then the most linework explained: a wall duplex's
    // bars run through its circle, a ceiling one's stop inside it); another found within half a
    // symbol of a kept one is the same.
    found.sort_by(|a, b| {
        b.1.cmp(&a.1).then_with(|| b.2.total_cmp(&a.2)).then_with(|| a.0.at.x.total_cmp(&b.0.at.x)).then_with(|| a.0.at.y.total_cmp(&b.0.at.y))
    });
    let mut kept: Vec<Found> = Vec::new();
    for (f, _, _) in found {
        if !kept.iter().any(|k| k.at.dist(f.at) <= 0.5 * k.size.max(f.size)) {
            kept.push(f);
        }
    }
    kept
}

/// A copy of a template found turned any angle ([`find_turned_near`]): its middle, its size,
/// and its turn from the template's drawing (radians counter-clockwise, in `[0, 2π)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FoundTurned {
    pub at: Vec2,
    pub size: f64,
    pub angle: f64,
}

impl FoundTurned {
    /// The quarter turn nearest its angle (0 to 3).
    pub(crate) fn quarter(&self) -> u8 {
        let q = (self.angle / std::f64::consts::FRAC_PI_2).round();
        if q.is_finite() { (q.rem_euclid(4.0)) as u8 } else { 0 }
    }
}

/// Candidate places looked at about one point, at most.
const MAX_TURNED_TRIES: usize = 2_000;

/// The copies of `tp` drawn turned ANY angle (a camera drawn the way it aims) with their middle
/// within `reach` of `around` (a key printed by them, fix-lv-keyed-marks-beside-drawing), in a
/// scene lettered `text_h` high: the template's longest straight piece laid on each straight piece
/// of that length or so near the point, both ways along it, then the rest checked as
/// [`find_symbols_apart`] does (each of its lines and circles drawn by a piece of its own).
/// Nearest the point first; two within half a copy of each other are one.
pub(crate) fn find_turned_near(tp: &Template, scene: &Scene, around: Vec2, reach: f64, text_h: f64) -> Vec<FoundTurned> {
    let unit = text_h / tp.text_h;
    if !(unit.is_finite() && unit > 0.0 && reach.is_finite() && reach > 0.0 && around.is_finite()) {
        return Vec::new();
    }
    let scales = (MIN_SCALE * unit)..=(MAX_SCALE * unit);
    let Some((a, b)) = tp
        .pieces
        .iter()
        .filter_map(|p| if let Piece::Seg(a, b) = *p { Some((a, b)) } else { None })
        .max_by(|x, y| x.0.dist(x.1).total_cmp(&y.0.dist(y.1)))
    else {
        return Vec::new();
    };
    let along = b - a;
    if along.len() <= 0.0 {
        return Vec::new();
    }
    let base = along.y.atan2(along.x);
    let mut found: Vec<FoundTurned> = Vec::new();
    let mut tries = 0usize;
    for q in scene.near(around, reach + MAX_SCALE * unit * tp.size) {
        let Piece::Seg(qa, qb) = *q else { continue };
        let s = qa.dist(qb) / along.len();
        if !scales.contains(&s) {
            continue;
        }
        for (p, q2) in [(qa, qb), (qb, qa)] {
            tries += 1;
            if tries > MAX_TURNED_TRIES {
                break;
            }
            let d = q2 - p;
            let angle = (d.y.atan2(d.x) - base).rem_euclid(std::f64::consts::TAU);
            let turn = Turn::of(angle);
            let t = p - turn.apply(a) * s;
            let size = tp.size * s;
            if t.dist(around) > reach || found.iter().any(|f| f.at.dist(t) <= 0.5 * f.size.max(size)) {
                continue;
            }
            if drawn_at(tp, scene, turn, s, t) && drawn_apart(tp, scene, turn, s, t) {
                found.push(FoundTurned { at: t, size, angle });
            }
        }
    }
    found.sort_by(|x, y| x.at.dist(around).total_cmp(&y.at.dist(around)));
    found
}

/// How much linework a template draws: its straight pieces' lengths and its circles' rounds.
fn drawn_length(tp: &Template) -> f64 {
    tp.pieces
        .iter()
        .map(|p| match *p {
            Piece::Seg(a, b) => a.dist(b),
            Piece::Round(_, r) => std::f64::consts::TAU * r,
        })
        .sum()
}

/// One typical-room view as the reading takes it: its sheet and level, its box, the lettering in
/// it, the devices already read in it.
pub(crate) struct View<'a> {
    pub sheet: &'a str,
    pub level: &'a str,
    pub rect: [f64; 4],
    pub texts: Vec<&'a TextItem>,
    pub read: Vec<&'a ReadDevice>,
    /// Its straight pieces, for the leaders its labels are set on (none: no leader is followed).
    pub leaders: Option<&'a super::labelspot::Leaders>,
    /// Its short strokes, for switch symbols drawn as loose linework (Q6602; none: none looked for).
    pub strokes: Option<&'a super::labelspot::Strokes>,
}

/// What the documents say the view's marks are: the fixture marks of the fixture schedule and
/// submittals (ceiling, then wall), the legend row that says a lower-case letter after a circuit
/// is a fixture's switch leg (its sheet and words), and the set's sheet numbers (never a circuit).
#[derive(Default)]
pub(crate) struct Marks {
    pub luminaires: BTreeSet<String>,
    pub wall_luminaires: BTreeSet<String>,
    pub leg_rule: Option<(String, String)>,
    pub sheet_numbers: BTreeSet<String>,
}

/// How far from a symbol its circuit label is printed, and a read device takes the label it
/// printed, in label heights.
const LABEL_REACH_H: f64 = 6.0;
/// A fixture mark stacked over its circuit: this far to either side and up, in label heights.
const STACK_DX_H: f64 = 1.5;
const STACK_DY_H: f64 = 2.5;
/// A switch read off its designation sits on the designation's lettering: within this many
/// heights of it.
const SWITCH_AT_H: f64 = 0.75;
/// A mark printed by a symbol found by its drawing: within this many of the view's lettering
/// heights of it, and from this share to this many times as high as the view's lettering
/// (smaller or larger is a misread of strokes).
const MARK_REACH_H: f64 = 3.0;
const MIN_MARK_H: f64 = 0.6;
const MAX_MARK_H: f64 = 2.0;
/// A label on a leader names a symbol up to this many label heights off.
const LABEL_FAR_H: f64 = 12.0;
/// Marks of one view read at most.
const MAX_VIEW_MARKS: usize = 2_000;

/// A keynote's number under a label it is about: this many label heights down at most.
const KEYNOTE_UNDER_H: f64 = 3.5;

/// A keynote marker's number: one to three digits alone.
fn keynote_number(t: &TextItem) -> bool {
    let v = t.value.trim();
    (1..=3).contains(&v.len()) && v.chars().all(|c| c.is_ascii_digit())
}

/// The middle of a text's lettering (its point is the start of its baseline).
fn middle_of(t: &TextItem) -> Vec2 {
    let n = t.value.trim().chars().count() as f64;
    t.at + Vec2::from_angle(t.rotation) * (0.3 * t.height * n) + Vec2::from_angle(t.rotation + std::f64::consts::FRAC_PI_2) * (0.5 * t.height)
}

/// Whether a label is a circuit: `LP-1`, `LP-3,5`, `LP-1,a` (its leg after it), never a sheet
/// number.
fn circuit_label(t: &str, sheet_numbers: &BTreeSet<String>) -> Option<(String, Option<char>)> {
    let t = t.trim();
    // The leg letter after it: `LP-1,a`.
    let (head, leg) = match t.rsplit_once(',') {
        Some((h, l)) if l.trim().len() == 1 && l.trim().chars().all(|c| c.is_ascii_lowercase()) => (h.trim(), l.trim().chars().next()),
        _ => (t, None),
    };
    (super::guided::circuit_text(head, sheet_numbers) || super::printcond::parse_circuit(head).is_some()).then(|| (head.to_string(), leg))
}

/// The switch a designation printed by a switch symbol names, as (tag, leg): `3,D,a` is one
/// 3-way dimmer (`S3D`) on leg `a` (Q6245). The letters a symbol carries are that one device's:
/// its kind of switching (`3` 3-way, `4` 4-way, `2` double pole), what it does besides (`D`
/// dimmer, `K` key, `P` pilot light…), and its leg. A second switch is a second symbol with its
/// own designation, never a second letter by the first. One code as
/// [`super::readers::switch_designation`]. Empty when it is no switch's designation.
pub(crate) fn switch_designations(t: &str) -> Vec<(String, String)> {
    if let Some(one) = super::readers::switch_designation(t) {
        return vec![one];
    }
    let t = t.trim();
    let Some((codes, leg)) = t.rsplit_once(',') else { return Vec::new() };
    let codes: Vec<&str> = codes.split(',').map(str::trim).collect();
    if codes.len() < 2 || codes.len() > 4 {
        return Vec::new();
    }
    let each: Option<Vec<(String, String)>> = codes.iter().map(|c| super::readers::switch_designation(&format!("{c},{}", leg.trim()))).collect();
    let Some(each) = each else { return Vec::new() };
    // A designation names each property once (`3,3,a` is no reading).
    let tags: BTreeSet<&str> = each.iter().map(|(tag, _)| tag.as_str()).collect();
    if tags.len() != each.len() {
        return Vec::new();
    }
    // A switch with an occupancy sensor's code (`3,OS,a`) is that sensor switch: one device of
    // the sensor's mark.
    if let Some((tag, leg)) = each.iter().find(|(tag, _)| tag.starts_with("OS")) {
        return vec![(tag.clone(), leg.clone())];
    }
    // Its switching first (the digit), then the rest in the order printed: `D,3` is `S3D` too.
    let (digits, letters): (Vec<&str>, Vec<&str>) =
        codes.iter().copied().filter(|c| *c != "1").partition(|c| c.chars().all(|ch| ch.is_ascii_digit()));
    if digits.len() > 1 {
        // Two kinds of switching (`3,4,a`) are no one switch.
        return Vec::new();
    }
    let tag = format!("S{}{}", digits.concat(), letters.concat());
    vec![(tag, leg.trim().to_string())]
}

/// Whether a designation that reads like a switch's (`K7,b`) is a fixture's tag (Q6719): its code
/// is a fixture type the documents list (`is_type`) that names no switch the device marks know
/// (`K7,b` with `K7` in the luminaire schedule: luminaire K7 on leg b, never a switch `SK7`), or a
/// circuit label is printed just before it on its line (`X-1 K7,b`: a fixture's circuit, type and
/// switch leg). A switch's designation follows no circuit label.
pub(crate) fn fixture_tag(t: &TextItem, texts: &[&TextItem], is_type: impl Fn(&str) -> bool, sheet_numbers: &BTreeSet<String>) -> bool {
    let v = t.value.trim();
    let Some((code, _)) = v.rsplit_once(',') else { return false };
    let codes: Vec<&str> = code.split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
    if codes.iter().any(|c| {
        c.chars().any(|ch| ch.is_ascii_alphabetic())
            && is_type(c)
            && super::readers::switch_designation(&format!("{c},a")).is_none_or(|(tag, _)| super::readers::device_kind(&tag) == "device")
    }) {
        return true;
    }
    let h = t.height;
    if !(h.is_finite() && h > 0.0 && t.rotation.is_finite()) {
        return false;
    }
    let along = Vec2::from_angle(t.rotation);
    let up = Vec2::from_angle(t.rotation + std::f64::consts::FRAC_PI_2);
    texts.iter().any(|u| {
        let n = u.value.trim().chars().count() as f64;
        let d = t.at - u.at;
        // Where the label's lettering ends, to where this one starts.
        let gap = d.dot(along) - CHAR_W_H * u.height * n;
        !std::ptr::eq(*u, t)
            && u.height.is_finite()
            && (u.rotation - t.rotation).abs() < 0.05
            && d.dot(up).abs() <= LINE_DY_H * h
            && gap >= -LINE_GAP_MIN_H * h
            && gap <= LINE_GAP_MAX_H * h
            && circuit_label(&u.value, sheet_numbers).is_some()
    })
}

/// A label's letters are about this share of its height wide; the next word on its line starts
/// at most this many heights before or after where it ends, on its line (this many heights off
/// it at most).
const CHAR_W_H: f64 = 0.6;
const LINE_GAP_MIN_H: f64 = 0.6;
const LINE_GAP_MAX_H: f64 = 2.5;
const LINE_DY_H: f64 = 0.5;

/// A read device's kind: the one read, else what its tag says.
pub(crate) fn kind_of(dv: &ReadDevice) -> String {
    if dv.kind.is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.to_string() }
}

/// A symbol drawn in a view: where its middle is, its size, the kind and IFC class it is and
/// where that comes from, and its mark when that is known (a symbol block the job read elsewhere
/// as a device with that mark).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Symbol {
    pub at: Vec2,
    pub size: f64,
    pub kind: String,
    pub ifc: String,
    pub source: String,
    pub mark: Option<String>,
    /// Whether it is on a power circuit (takes a circuit label).
    pub powered: bool,
}

/// The legend's drawings `found` in a view, as symbols of their rows' kinds.
pub(crate) fn legend_symbols(templates: &[Template], found: &[Found]) -> Vec<Symbol> {
    found
        .iter()
        .filter_map(|f| {
            let tp = templates.get(f.template)?;
            Some(Symbol {
                at: f.at,
                size: f.size,
                kind: tp.kind.clone(),
                ifc: tp.ifc.clone(),
                source: format!("{} legend: {}", tp.sheet, tp.row),
                mark: None,
                powered: !tp.low_voltage,
            })
        })
        .collect()
}

/// The marks of a typical-room view that no device read takes: the symbols drawn in it that no
/// read device stands on (the legend's drawn as loose linework, [`legend_symbols`]; symbol blocks
/// the job read elsewhere), the circuit labels no read device took, the switch designations no
/// read switch took. Each a new device at its sheet point.
pub(crate) fn read_view(view: &View, symbols: &[Symbol], marks: &Marks) -> Vec<ReadDevice> {
    let inside = |p: Vec2| p.x >= view.rect[0] && p.x <= view.rect[2] && p.y >= view.rect[1] && p.y <= view.rect[3];
    let sized = |t: &&TextItem| t.height.is_finite() && t.height > 0.0;
    let texts: Vec<&TextItem> = view.texts.iter().copied().filter(sized).filter(|t| inside(t.at)).take(MAX_VIEW_MARKS).collect();
    // The view's lettering height (its middle one): lettering much larger is a misread of
    // strokes, no mark.
    let mut heights: Vec<f64> = texts.iter().map(|t| t.height).collect();
    heights.sort_by(f64::total_cmp);
    let text_h = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
    let circuits: Vec<(&TextItem, String, Option<char>)> =
        texts.iter().filter_map(|t| circuit_label(&t.value, &marks.sheet_numbers).map(|(c, leg)| (*t, c, leg))).collect();
    let at_of = |dv: &ReadDevice| Vec2::new(dv.at[0], dv.at[1]);
    let mut out: Vec<ReadDevice> = Vec::new();
    let new = |tag: &str, at: Vec2, kind: &str, why: &str| ReadDevice {
        tag: tag.to_string(),
        at: [at.x, at.y],
        sheet: view.sheet.to_string(),
        level: view.level.to_string(),
        kind: Kind::parse(kind),
        kind_source: why.to_string(),
        ..ReadDevice::default()
    };
    // Each circuit label's taker, one label each.
    let mut taken = vec![false; circuits.len()];
    let full = |c: &str, leg: Option<char>| match leg {
        Some(l) => format!("{c},{l}"),
        None => c.to_string(),
    };
    // A fixture mark printed over a circuit label: the fixture's (its kind by the mark's list).
    let mark_over = |t: &TextItem| -> Option<(&TextItem, &'static str)> {
        texts
            .iter()
            .copied()
            .filter(|m| {
                (m.at.x - t.at.x).abs() <= STACK_DX_H * t.height && m.at.y - t.at.y > 0.3 * t.height && m.at.y - t.at.y <= STACK_DY_H * t.height
            })
            .find_map(|m| {
                // As the schedule prints it: a lower-case letter over a circuit is its switch leg
                // (`d` of `Q-11 d,e`), never a fixture type.
                let v = m.value.trim();
                if marks.luminaires.contains(v) {
                    Some((m, "luminaire"))
                } else if marks.wall_luminaires.contains(v) {
                    Some((m, "wall luminaire"))
                } else {
                    None
                }
            })
    };
    // The read devices that name a circuit take its labels, the nearest pairs first (one label
    // each): the labels printed as they name it, then (for a device still without one) a label
    // printed by it that adds a leg letter to it (the reading kept the circuit, not its leg) and
    // no fixture's mark is printed over.
    let mut took: BTreeSet<usize> = BTreeSet::new();
    // A read device made from a label (and moved to where the label points) holds that label.
    for (j, dv) in view.read.iter().enumerate() {
        let Some(p) = dv.label_at.map(|p| Vec2::new(p[0], p[1])) else { continue };
        if let Some(i) =
            circuits.iter().enumerate().position(|(i, (t, _, _))| !taken.get(i).copied().unwrap_or(true) && t.at.dist(p) <= LABEL_AT_EPS_H * t.height)
            && let Some(slot) = taken.get_mut(i)
        {
            *slot = true;
            took.insert(j);
        }
    }
    for exact in [true, false] {
        let mut named: Vec<(f64, usize, usize)> = Vec::new();
        for (j, dv) in view.read.iter().enumerate().filter(|(j, dv)| !dv.circuit.is_empty() && !took.contains(j)) {
            for (i, (t, c, leg)) in circuits.iter().enumerate().filter(|(i, _)| !taken.get(*i).copied().unwrap_or(true)) {
                let d = t.at.dist(at_of(dv));
                // (A fixture's label, its mark over it, is never a receptacle's.)
                let names = if exact {
                    dv.circuit.trim().eq_ignore_ascii_case(&full(c, *leg))
                } else {
                    leg.is_some() && dv.circuit.trim().eq_ignore_ascii_case(c) && mark_over(t).is_none()
                };
                let reach = if exact { LABEL_FAR_H } else { LABEL_REACH_H };
                if names && d <= reach * t.height {
                    named.push((d, i, j));
                }
            }
        }
        named.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, i, j) in named {
            if !taken.get(i).copied().unwrap_or(true)
                && !took.contains(&j)
                && let Some(slot) = taken.get_mut(i)
            {
                *slot = true;
                took.insert(j);
            }
        }
    }
    // The legend's symbols drawn loose: those no read device stands on. Each takes the label by it,
    // the nearest pairs first.
    // A drawing with a bare number printed in it is a keynote's marker (`1` in its box), though
    // a legend symbol is drawn the same: no device.
    let numbered = |f: &Symbol| texts.iter().any(|t| keynote_number(t) && middle_of(t).dist(f.at) <= 0.5 * f.size);
    let fresh: Vec<&Symbol> =
        symbols.iter().filter(|f| inside(f.at) && !view.read.iter().any(|dv| at_of(dv).dist(f.at) <= f.size) && !numbered(f)).collect();
    let mut by_label: Vec<(f64, usize, usize)> = Vec::new();
    for (j, f) in fresh.iter().enumerate().filter(|(_, f)| f.powered) {
        for (i, (t, _, _)) in circuits.iter().enumerate().filter(|(i, _)| !taken.get(*i).copied().unwrap_or(true)) {
            let d = t.at.dist(f.at);
            if d <= LABEL_REACH_H * t.height {
                by_label.push((d, i, j));
            }
        }
    }
    by_label.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut label_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, i, j) in by_label {
        if !taken.get(i).copied().unwrap_or(true)
            && !label_of.contains_key(&j)
            && let Some(slot) = taken.get_mut(i)
        {
            *slot = true;
            label_of.insert(j, i);
        }
    }
    // (The low voltage ones, on no power circuit, by their place in `out`.)
    let mut unpowered: BTreeSet<usize> = BTreeSet::new();
    for (j, f) in fresh.iter().enumerate() {
        if out.iter().any(|o| at_of(o).dist(f.at) <= f.size) {
            continue;
        }
        let circuit = label_of.get(&j).and_then(|i| circuits.get(*i)).map(|(t, c, leg)| (t, c.clone(), *leg));
        // Its mark: the one known, else the one printed by it (a short word no other reading
        // explains).
        let printed = texts
            .iter()
            .filter(|t| {
                t.height >= MIN_MARK_H * text_h && t.height <= MAX_MARK_H * text_h && t.at.dist(f.at) <= MARK_REACH_H * text_h.max(f.size / 3.0)
            })
            .map(|t| t.value.trim())
            .filter(|v| {
                (1..=4).contains(&v.len())
                    && v.chars().all(|c| c.is_ascii_alphanumeric())
                    && v.chars().any(|c| c.is_ascii_alphabetic())
                    && circuit_label(v, &marks.sheet_numbers).is_none()
                    && switch_designations(v).is_empty()
            })
            .min_by_key(|v| v.len())
            .map(str::to_ascii_uppercase);
        let mark = f.mark.clone().or(printed);
        let receptacle = f.kind.contains("receptacle");
        let tag = match (&mark, receptacle) {
            (Some(m), _) => m.clone(),
            (None, true) => {
                let near: Vec<&str> = circuit
                    .as_ref()
                    .map(|(t, _, _)| texts.iter().filter(|o| o.at.dist(t.at) <= 4.0 * t.height).map(|o| o.value.as_str()).collect())
                    .unwrap_or_default();
                receptacle_mark(&near)
            }
            (None, false) => f.kind.to_ascii_uppercase(),
        };
        let mut dv = new(&tag, f.at, &f.kind, &f.source);
        dv.ifc_class.clone_from(&f.ifc);
        if let Some((_, c, leg)) = circuit {
            dv.circuit = full(&c, leg);
        }
        if !f.powered {
            unpowered.insert(out.len());
        }
        out.push(dv);
    }
    // A label printed farther off (on a leader) names a symbol left without one: the nearest
    // such symbol takes it, the nearest pairs first (a switch's designation is no circuit's).
    let mut pairs: Vec<(f64, usize, Option<usize>)> = Vec::new();
    for (i, (t, _, _)) in circuits.iter().enumerate().filter(|(i, _)| !taken.get(*i).copied().unwrap_or(true)) {
        let near = |p: Vec2| p.dist(t.at) <= LABEL_FAR_H * t.height;
        for (j, o) in out.iter().enumerate().filter(|(j, o)| !unpowered.contains(j) && o.circuit.is_empty() && o.leg.is_empty() && near(at_of(o))) {
            pairs.push((at_of(o).dist(t.at), i, Some(j)));
        }
        for dv in view.read.iter().filter(|dv| dv.circuit.is_empty() && dv.leg.is_empty() && kind_of(dv) != "switch" && near(at_of(dv))) {
            pairs.push((at_of(dv).dist(t.at), i, None));
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used: BTreeSet<usize> = BTreeSet::new();
    for (_, i, j) in pairs {
        if taken.get(i).copied().unwrap_or(true) || j.is_some_and(|j| used.contains(&j)) {
            continue;
        }
        if let Some(slot) = taken.get_mut(i) {
            *slot = true;
        }
        if let (Some(j), Some((t, c, leg))) = (j, circuits.get(i)) {
            used.insert(j);
            if let Some(o) = out.get_mut(j) {
                o.circuit = full(c, *leg);
                // A receptacle's designations are printed by its label.
                if o.tag == "REC" {
                    let near: Vec<&str> = texts.iter().filter(|x| x.at.dist(t.at) <= 4.0 * t.height).map(|x| x.value.as_str()).collect();
                    o.tag = receptacle_mark(&near);
                }
            }
        }
    }
    // The circuit labels left: each names a device. One printed over a keynote's number (a
    // feeder's `QP1-5` over its keynote) is what the keynote is about: no device.
    let keynoted = |t: &TextItem| {
        texts.iter().any(|k| {
            let dy = middle_of(t).y - middle_of(k).y;
            keynote_number(k) && dy > 0.3 * t.height && dy <= KEYNOTE_UNDER_H * t.height && (middle_of(k).x - middle_of(t).x).abs() <= 1.5 * t.height
        })
    };
    for (i, (t, c, leg)) in circuits.iter().enumerate() {
        if taken.get(i).copied().unwrap_or(true) || out.len() >= MAX_VIEW_MARKS || keynoted(t) {
            continue;
        }
        let circuit = full(c, *leg);
        // Where the device is drawn: where the label points, never the label itself (Q6337). Its
        // mark over it, or a keynote's marker beside it, may carry the leader.
        let over = mark_over(t);
        let mut with: Vec<&TextItem> = over.iter().map(|(m, _)| *m).collect();
        with.extend(texts.iter().copied().filter(|k| keynote_number(k) && beside(k, t)));
        // The lines printed under it (`WP`, `GFCI`) are its lettering too: the leader may leave
        // any of them (Q6603).
        with.extend(stacked_under(t, &texts, &marks.sheet_numbers));
        let (spot_at, spot) = super::labelspot::locate(t, &with, view.leaders, &[], 0.0);
        // A symbol the leader ends on, read with no circuit, is the one it names.
        if spot == super::labelspot::Spot::Leader
            && let Some(o) = out
                .iter_mut()
                .enumerate()
                .filter(|(j, o)| !unpowered.contains(j) && o.circuit.is_empty() && o.leg.is_empty())
                .map(|(_, o)| o)
                .filter(|o| at_of(o).dist(spot_at) <= super::labelspot::LEADER_SNAP_H * t.height)
                .min_by(|a, b| at_of(a).dist(spot_at).total_cmp(&at_of(b).dist(spot_at)))
        {
            o.circuit = circuit;
            o.label_at = Some([t.at.x, t.at.y]);
            o.spot = spot.basis(&t.value, view.sheet);
            continue;
        }
        // A leader onto a symbol the device reading read already (with its own circuit label
        // beside it) names that device: no second one stacked on it. A device read on another
        // circuit is another symbol drawn by it (a range's receptacle under a microwave's, Q6603):
        // one symbol carries one circuit, so the label still makes its own.
        let same_circuit = |dv: &ReadDevice| {
            let theirs = dv.circuit.trim();
            theirs.is_empty() || theirs.eq_ignore_ascii_case(&circuit) || theirs.eq_ignore_ascii_case(c)
        };
        if spot == super::labelspot::Spot::Leader
            && view
                .read
                .iter()
                .any(|dv| kind_of(dv) != "switch" && same_circuit(dv) && at_of(dv).dist(spot_at) <= super::labelspot::LEADER_SNAP_H * t.height)
        {
            continue;
        }
        // Text is never a device by itself (Q6719): a label no symbol took and no leader leaves
        // (a circuit printed under an exhaust fan's or a range's drawing) names no receptacle of
        // its own; it is the circuit of what is drawn there.
        if over.is_none() && !(leg.is_some() && marks.leg_rule.is_some()) && spot == super::labelspot::Spot::Label {
            continue;
        }
        let mut dv = match (over, leg, &marks.leg_rule) {
            (Some((m, kind)), _, _) => new(
                &m.value.trim().to_ascii_uppercase(),
                spot_at,
                kind,
                &format!("a fixture mark the fixture schedule or submittals list ({}) over its circuit", m.value.trim()),
            ),
            (None, Some(_), Some((sheet, row))) => new("LUMINAIRE", spot_at, "luminaire", &format!("{sheet} legend: {row}")),
            _ => {
                let near: Vec<&str> = texts.iter().filter(|o| o.at.dist(t.at) <= 4.0 * t.height).map(|o| o.value.as_str()).collect();
                new(&receptacle_mark(&near), spot_at, "receptacle", "a symbol only its circuit labels: a receptacle")
            }
        };
        dv.circuit = circuit;
        dv.label_at = Some([t.at.x, t.at.y]);
        dv.spot = spot.basis(&t.value, view.sheet);
        out.push(dv);
    }
    // The switch designations no read switch took: one switch each, whatever letters it
    // carries (a switch read on its lettering is the one it names).
    // (A read switch stands on its designation, or holds it as the label it was made from.)
    let on_label = |dv: &ReadDevice, t: &TextItem| {
        at_of(dv).dist(t.at) <= SWITCH_AT_H * t.height || dv.label_at.is_some_and(|p| Vec2::new(p[0], p[1]).dist(t.at) <= LABEL_AT_EPS_H * t.height)
    };
    let fixture_type = |c: &str| {
        let c = c.trim().to_ascii_uppercase();
        marks.luminaires.contains(&c) || marks.wall_luminaires.contains(&c)
    };
    for t in &texts {
        // A fixture's tag (`X-1 K7,b`) is no switch (Q6719).
        if fixture_tag(t, &texts, fixture_type, &marks.sheet_numbers) {
            continue;
        }
        let named = switch_designations(&t.value);
        if view.read.iter().any(|dv| !dv.leg.is_empty() && on_label(dv, t)) {
            continue;
        }
        for (tag, leg) in &named {
            let have = view
                .read
                .iter()
                .copied()
                .chain(out.iter())
                .any(|dv| dv.leg == *leg && on_label(dv, t) && (dv.tag == *tag || (tag.is_empty() && kind_of(dv) == "switch")));
            if have || out.len() >= MAX_VIEW_MARKS {
                continue;
            }
            let tag = if tag.is_empty() { "S".to_string() } else { tag.clone() };
            // The switch symbol drawn by it (one of the legend's, read with no designation yet)
            // is the switch it names (Q6337): that one takes it, no second switch at the lettering.
            if let Some(o) = out
                .iter_mut()
                .filter(|o| o.leg.is_empty() && o.label_at.is_none() && kind_of(o) == "switch")
                .filter(|o| at_of(o).dist(t.at) <= LABEL_REACH_H * t.height)
                .min_by(|a, b| at_of(a).dist(t.at).total_cmp(&at_of(b).dist(t.at)))
            {
                o.leg.clone_from(leg);
                if super::readers::device_kind(&tag) != "device" || o.tag.trim().is_empty() || o.tag == "SWITCH" {
                    o.tag.clone_from(&tag);
                }
                o.label_at = Some([t.at.x, t.at.y]);
                o.spot = super::labelspot::Spot::Symbol.basis(&t.value, view.sheet);
                continue;
            }
            // Else where a leader from it ends, else the switch symbol drawn by it that the import
            // read as a big letter or left as loose linework (Q6602, none a device stands on);
            // else (said so) its lettering.
            let taken: Vec<Vec2> = view.read.iter().copied().chain(out.iter()).map(at_of).collect();
            let (spot_at, spot) = super::labelspot::locate_switch(t, &view.texts, view.leaders, view.strokes, &taken);
            let mut dv = new(&tag, spot_at, "", &format!("{} switch designation {}", view.sheet, t.value.trim()));
            dv.leg.clone_from(leg);
            dv.label_at = Some([t.at.x, t.at.y]);
            dv.spot = spot.basis(&t.value, view.sheet);
            if super::readers::device_kind(&tag) == "device" {
                dv.kind = "switch".into();
            }
            out.push(dv);
        }
    }
    out
}

/// The lines of lettering stacked under a label, each a line's pitch under the one before it:
/// this many of its heights down, at least and at most; starting this many heights from where the
/// one above starts; this many lines at most.
const STACK_PITCH_MIN_H: f64 = 0.8;
const STACK_PITCH_MAX_H: f64 = 2.2;
const STACK_ALIGN_H: f64 = 0.6;
const STACK_LINES: usize = 2;
/// A stacked line is this many characters at most (longer is a note).
const STACK_CHARS: usize = 12;

/// The short lines printed under a label as part of it (Q6603): a circuit label's designations
/// (`GFCI`, `WP`, `TR`), each starting where the line above starts, a line's pitch under it, as
/// tall as it. A leader may leave any line of the stack. A line that is itself a circuit label, a
/// switch's designation or a keynote's number is another label, never this one's.
fn stacked_under<'a>(label: &TextItem, texts: &[&'a TextItem], sheet_numbers: &BTreeSet<String>) -> Vec<&'a TextItem> {
    let h = label.height;
    if !h.is_finite() || h <= 0.0 || !label.rotation.is_finite() {
        return Vec::new();
    }
    let along = Vec2::from_angle(label.rotation);
    let up = Vec2::from_angle(label.rotation + std::f64::consts::FRAC_PI_2);
    let mut out: Vec<&TextItem> = Vec::new();
    let mut cur: &TextItem = label;
    for _ in 0..STACK_LINES {
        let next = texts
            .iter()
            .copied()
            .filter(|o| !std::ptr::eq(*o, label) && !out.iter().any(|x| std::ptr::eq(*x, *o)))
            .filter(|o| {
                let v = o.value.trim();
                let d = o.at - cur.at;
                let drop = -d.dot(up);
                (1..=STACK_CHARS).contains(&v.chars().count())
                    && o.height.is_finite()
                    && o.height >= 0.6 * h
                    && o.height <= 1.6 * h
                    && (o.rotation - label.rotation).abs() < 0.05
                    && d.dot(along).abs() <= STACK_ALIGN_H * h
                    && drop >= STACK_PITCH_MIN_H * h
                    && drop <= STACK_PITCH_MAX_H * h
                    && !keynote_number(o)
                    && circuit_label(v, sheet_numbers).is_none()
                    && switch_designations(v).is_empty()
            })
            .min_by(|a, b| a.at.dist(cur.at).total_cmp(&b.at.dist(cur.at)));
        let Some(n) = next else { break };
        out.push(n);
        cur = n;
    }
    out
}

/// A label made a device it is printed at: within this share of its height of where it is.
const LABEL_AT_EPS_H: f64 = 0.05;

/// Whether a keynote's marker is printed beside a label, on its line (to its left or right, a
/// couple of heights off at most): the label's leader may leave the marker.
fn beside(marker: &TextItem, label: &TextItem) -> bool {
    let h = label.height;
    let (m, l) = (middle_of(marker), middle_of(label));
    let half = 0.3 * h * label.value.trim().chars().count() as f64 + 0.3 * h * marker.value.trim().chars().count() as f64;
    (m.y - l.y).abs() <= 0.6 * h && (m.x - l.x).abs() <= half + 2.5 * h
}

/// A receptacle's mark from what is printed by it: its designations (`GFCI`), else `REC`.
fn receptacle_mark(near: &[&str]) -> String {
    let words: BTreeSet<String> =
        near.iter().flat_map(|t| t.split(|c: char| !c.is_ascii_alphanumeric())).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect();
    if words.contains("GFCI") || words.contains("GFI") { "GFCI".to_string() } else { "REC".to_string() }
}

/// The devices stamped into one room from different trades' sheets that are one thing: the same
/// kind (each read as [`kind_of`]) within `reach` of each other, from sheets of different
/// disciplines (an electrical plan's thermostat and the mechanical plan's): the first stays, the
/// other goes. A kind nothing names (`device`) is never taken for another's. The ones that went.
pub(crate) fn merge_across_trades(devices: &mut Vec<ReadDevice>, reach: f64) -> Vec<ReadDevice> {
    let discipline = |s: &str| cadaddy_mepfix::sheet_facts::discipline_of(s).to_ascii_uppercase();
    let mut keep = vec![true; devices.len()];
    let mut by_room: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, dv) in devices.iter().enumerate().filter(|(_, dv)| !dv.room.is_empty()) {
        by_room.entry((dv.level.as_str(), dv.room.as_str())).or_default().push(i);
    }
    for ids in by_room.values() {
        for (n, &i) in ids.iter().enumerate() {
            if !keep.get(i).copied().unwrap_or(false) {
                continue;
            }
            let Some(a) = devices.get(i) else { continue };
            let ka = kind_of(a);
            if ka == "device" || ka.is_empty() {
                continue;
            }
            for &j in ids.iter().skip(n + 1) {
                let Some(b) = devices.get(j) else { continue };
                if keep.get(j).copied().unwrap_or(false)
                    && discipline(&a.sheet) != discipline(&b.sheet)
                    && kind_of(b) == ka
                    && (a.at[0] - b.at[0]).hypot(a.at[1] - b.at[1]) <= reach
                    && let Some(slot) = keep.get_mut(j)
                {
                    *slot = false;
                }
            }
        }
    }
    let gone: Vec<ReadDevice> = devices.iter().zip(keep.iter()).filter(|(_, k)| !**k).map(|(dv, _)| dv.clone()).collect();
    let mut it = keep.iter();
    devices.retain(|_| it.next().copied().unwrap_or(true));
    gone
}

/// One unit type's line of the per-type table: its rooms, and by kind what its views show and
/// what each room holds (fewest, most, the rooms holding fewer than the views show).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct TypeLine {
    pub unit_type: String,
    pub rooms: usize,
    pub kinds: BTreeMap<String, KindLine>,
}

/// One kind's counts in a [`TypeLine`].
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct KindLine {
    pub sheets: usize,
    pub fewest: usize,
    pub most: usize,
    pub rooms_short: usize,
}

/// The per-type table: for each type, what its views show by kind (`shown`) and what each of its
/// rooms holds by kind (`held`, one map per room).
pub(crate) fn type_table(types: &BTreeMap<String, (BTreeMap<String, usize>, Vec<BTreeMap<String, usize>>)>) -> Vec<TypeLine> {
    types
        .iter()
        .map(|(name, (shown, held))| {
            let all: BTreeSet<&String> = shown.keys().chain(held.iter().flat_map(|h| h.keys())).collect();
            let kinds = all
                .into_iter()
                .map(|k| {
                    let sheets = shown.get(k).copied().unwrap_or(0);
                    let n: Vec<usize> = held.iter().map(|h| h.get(k).copied().unwrap_or(0)).collect();
                    let line = KindLine {
                        sheets,
                        fewest: n.iter().copied().min().unwrap_or(0),
                        most: n.iter().copied().max().unwrap_or(0),
                        rooms_short: n.iter().filter(|c| **c < sheets).count(),
                    };
                    (k.clone(), line)
                })
                .collect();
            TypeLine { unit_type: name.clone(), rooms: held.len(), kinds }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: [f64; 2], b: [f64; 2]) -> Piece {
        Piece::Seg(Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]))
    }
    fn round(c: [f64; 2], r: f64) -> Piece {
        Piece::Round(Vec2::new(c[0], c[1]), r)
    }
    /// A receptacle-like drawing: a circle with two short bars through it, a stub to its wall.
    fn duplex(o: [f64; 2], s: f64, k: u8) -> Vec<Piece> {
        let p = |x: f64, y: f64| {
            let v = quarter(Vec2::new(x * s, y * s), k);
            [o[0] + v.x, o[1] + v.y]
        };
        vec![round(p(0.0, 0.0), 2.0 * s), seg(p(-1.0, -2.5), p(-1.0, 2.5)), seg(p(1.0, -2.5), p(1.0, 2.5)), seg(p(2.0, 0.0), p(4.0, 0.0))]
    }
    /// A triangle (an outlet), side `a`.
    fn triangle(o: [f64; 2], a: f64) -> Vec<Piece> {
        let (p, q, r) = ([o[0], o[1]], [o[0] + a, o[1]], [o[0] + a / 2.0, o[1] + a * 0.866]);
        vec![seg(p, q), seg(q, r), seg(r, p)]
    }
    fn templates() -> Vec<Template> {
        vec![
            Template::new("DUPLEX RECEPTACLE", "E-0", "receptacle", "IfcOutlet", &duplex([500.0, 500.0], 1.0, 0), 4.0).unwrap(),
            Template::new("DATA OUTLET", "E-0", "data_outlet", "IfcOutlet", &triangle([600.0, 500.0], 6.0), 4.0).unwrap(),
        ]
    }

    #[test]
    fn a_legend_symbol_drawn_loose_is_found_turned_and_touching_other_linework() {
        let tps = templates();
        let mut scene = Vec::new();
        // A duplex turned a quarter, a little larger, its stub running on into a wall line.
        scene.extend(duplex([100.0, 100.0], 1.2, 1));
        scene.push(seg([100.0, 104.8], [100.0, 160.0]));
        scene.push(seg([60.0, 160.0], [160.0, 160.0]));
        // A triangle with its leader touching a corner, half round.
        scene.extend(triangle([140.0, 120.0], 6.0).into_iter().map(|p| match p {
            Piece::Seg(a, b) => Piece::Seg(Vec2::new(280.0, 240.0) - a, Vec2::new(280.0, 240.0) - b),
            r => r,
        }));
        scene.push(seg([140.0, 120.0], [120.0, 130.0]));
        // Lone circles and crossing lines that aren't symbols.
        scene.push(round([60.0, 60.0], 2.0));
        scene.push(seg([50.0, 50.0], [70.0, 70.0]));
        let sc = Scene::new(scene, 10.0);
        let found = find_symbols(&tps, &sc, [0.0, 0.0, 200.0, 200.0], 4.0);
        let mut got: Vec<(usize, [i64; 2])> = found.iter().map(|f| (f.template, [f.at.x.round() as i64, f.at.y.round() as i64])).collect();
        got.sort();
        assert_eq!(got.len(), 2, "{found:?}");
        assert_eq!(got.first().map(|g| g.0), Some(0));
        assert_eq!(got.get(1).map(|g| g.0), Some(1));
        // The duplex's middle (its box's: the stub makes it lopsided) near where it was drawn.
        assert!(found.iter().any(|f| f.template == 0 && f.at.dist(Vec2::new(100.0, 101.2)) < 1.0), "{found:?}");
        // Outside the area: nothing.
        assert!(find_symbols(&tps, &sc, [0.0, 0.0, 50.0, 50.0], 4.0).is_empty());
    }

    #[test]
    fn the_more_detailed_symbol_wins_where_two_are_found_at_one_place() {
        // A quad (two duplexes' bars, side by side) holds a duplex.
        let mut quad = duplex([0.0, 0.0], 1.0, 0);
        quad.push(seg([-1.0, 3.0], [1.0, 3.0]));
        quad.push(seg([-1.0, -3.0], [1.0, -3.0]));
        let tps = vec![
            Template::new("DUPLEX RECEPTACLE", "E-0", "receptacle", "IfcOutlet", &duplex([0.0, 0.0], 1.0, 0), 4.0).unwrap(),
            Template::new("QUAD RECEPTACLE", "E-0", "quad_receptacle", "IfcOutlet", &quad.clone(), 4.0).unwrap(),
        ];
        let scene: Vec<Piece> = quad
            .iter()
            .map(|p| match *p {
                Piece::Seg(a, b) => Piece::Seg(a + Vec2::new(50.0, 50.0), b + Vec2::new(50.0, 50.0)),
                Piece::Round(c, r) => Piece::Round(c + Vec2::new(50.0, 50.0), r),
            })
            .collect();
        let found = find_symbols(&tps, &Scene::new(scene, 10.0), [0.0, 0.0, 100.0, 100.0], 4.0);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found.first().map(|f| f.template), Some(1));
    }

    #[test]
    fn a_symbol_holding_another_rows_drawing_is_the_row_whose_drawing_explains_more() {
        // A ceiling duplex: two short bars inside its circle; a wall duplex: bars through it.
        let ceiling = [round([0.0, 0.0], 3.0), seg([-1.0, -2.5], [-1.0, 2.5]), seg([1.0, -2.5], [1.0, 2.5])];
        let wall = [round([0.0, 0.0], 3.0), seg([-1.0, -5.0], [-1.0, 5.0]), seg([1.0, -5.0], [1.0, 5.0])];
        let tps = vec![
            Template::new("CEILING MOUNTED DUPLEX RECEPTACLE", "E-0", "ceiling_receptacle", "IfcOutlet", &ceiling, 4.0).unwrap(),
            Template::new("DUPLEX RECEPTACLE", "E-0", "receptacle", "IfcOutlet", &wall, 4.0).unwrap(),
        ];
        let shift = |ps: &[Piece], d: Vec2| -> Vec<Piece> {
            ps.iter()
                .map(|p| match *p {
                    Piece::Seg(a, b) => Piece::Seg(a + d, b + d),
                    Piece::Round(c, r) => Piece::Round(c + d, r),
                })
                .collect()
        };
        let mut scene = shift(&wall, Vec2::new(50.0, 50.0));
        scene.extend(shift(&ceiling, Vec2::new(150.0, 50.0)));
        let found = find_symbols(&tps, &Scene::new(scene, 10.0), [0.0, 0.0, 200.0, 100.0], 4.0);
        let mut got: Vec<(i64, usize)> = found.iter().map(|f| (f.at.x.round() as i64, f.template)).collect();
        got.sort_unstable();
        assert_eq!(got, [(50, 1), (150, 0)], "{found:?}");
    }

    #[test]
    fn a_template_needs_a_drawing_not_a_lone_circle() {
        assert!(Template::new("X", "E-0", "receptacle", "IfcOutlet", &[round([0.0, 0.0], 2.0)], 4.0).is_none());
        assert!(Template::new("X", "E-0", "receptacle", "IfcOutlet", &triangle([0.0, 0.0], 4.0), 4.0).is_some());
        // A plain box (its letters are lettering) is every keynote's box too; a box with a bar
        // across it is a drawing.
        let square = [seg([0.0, 0.0], [6.0, 0.0]), seg([6.0, 0.0], [6.0, 6.0]), seg([6.0, 6.0], [0.0, 6.0]), seg([0.0, 6.0], [0.0, 0.0])];
        assert!(Template::new("X", "E-0", "low_voltage_device", "IfcCommunicationsAppliance", &square, 4.0).is_none());
        let mut barred = square.to_vec();
        barred.push(seg([0.0, 3.0], [6.0, 3.0]));
        assert!(Template::new("X", "E-0", "low_voltage_device", "IfcCommunicationsAppliance", &barred, 4.0).is_some());
    }

    #[test]
    fn the_letters_by_one_switch_symbol_name_one_switch() {
        let tags = |t: &str| switch_designations(t).into_iter().map(|(t, l)| format!("{t}:{l}")).collect::<Vec<_>>();
        // One symbol, one switch (Q6245): a 3-way dimmer, not a 3-way beside a dimmer.
        assert_eq!(tags("3,D,a"), ["S3D:a"]);
        assert_eq!(tags("D,3,a"), ["S3D:a"], "its switching first, whatever order the letters are printed in");
        assert_eq!(tags("D,b"), ["SD:b"]);
        assert_eq!(tags("4, M ,c"), ["S4M:c"]);
        assert_eq!(tags("1,K,d"), ["SK:d"], "a single pole switch's 1 adds nothing");
        assert_eq!(tags("3,OS,e"), ["OS:e"], "a sensor switch is the sensor");
        assert_eq!(tags("c"), [":c"]);
        assert!(tags("3,3,a").is_empty(), "the same letter twice is no reading");
        assert!(tags("3,4,a").is_empty(), "two kinds of switching are no one switch");
        assert!(tags("Q-1,b").is_empty() && tags("1,2,3,4,5,a").is_empty() && tags("3,D").is_empty());
    }

    fn text(v: &str, at: [f64; 2]) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(at[0], at[1]), height: 4.0, rotation: 0.0 }
    }
    fn read(tag: &str, at: [f64; 2], circuit: &str, leg: &str) -> ReadDevice {
        ReadDevice { tag: tag.into(), at, circuit: circuit.into(), leg: leg.into(), sheet: "E-9".into(), level: "1".into(), ..ReadDevice::default() }
    }

    #[test]
    fn a_keynote_box_drawn_like_a_legend_symbol_and_the_label_over_it_are_no_devices() {
        // The legend's light: a box with a bar down its middle (a `1` in a keynote's box is drawn
        // the same). Drawn loose at (100, 100) with its circuit Q-2 by it; a keynote's box at
        // (300, 100) with its number `1` in it, under the feeder tag `QP1-5` it is about.
        let light = |o: [f64; 2]| {
            vec![
                seg([o[0] - 4.0, o[1] - 4.0], [o[0] + 4.0, o[1] - 4.0]),
                seg([o[0] + 4.0, o[1] - 4.0], [o[0] + 4.0, o[1] + 4.0]),
                seg([o[0] + 4.0, o[1] + 4.0], [o[0] - 4.0, o[1] + 4.0]),
                seg([o[0] - 4.0, o[1] + 4.0], [o[0] - 4.0, o[1] - 4.0]),
                seg([o[0], o[1] - 3.0], [o[0], o[1] + 3.0]),
            ]
        };
        let tps = vec![Template::new("STRIP LIGHT", "E-0", "luminaire", "IfcLightFixture", &light([500.0, 500.0]), 4.0).unwrap()];
        let mut scene = light([100.0, 100.0]);
        scene.extend(light([300.0, 100.0]));
        let sc = Scene::new(scene, 10.0);
        let texts = [text("Q-2", [108.0, 98.0]), text("1", [299.0, 98.0]), text("QP1-5", [295.0, 110.0])];
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [0.0, 0.0, 400.0, 200.0],
            texts: texts.iter().collect(),
            read: Vec::new(),
            leaders: None,
            strokes: None,
        };
        let marks = Marks { luminaires: BTreeSet::new(), wall_luminaires: BTreeSet::new(), leg_rule: None, sheet_numbers: BTreeSet::new() };
        let found = find_symbols(&tps, &sc, view.rect, 4.0);
        assert_eq!(found.len(), 2, "both drawings match the legend's: {found:?}");
        let got = read_view(&view, &legend_symbols(&tps, &found), &marks);
        let devices: Vec<(String, String, [i64; 2])> =
            got.iter().map(|d| (d.kind.to_string(), d.circuit.clone(), [d.at[0].round() as i64, d.at[1].round() as i64])).collect();
        assert_eq!(devices, [("luminaire".to_string(), "Q-2".to_string(), [100, 100])], "{got:?}");
    }

    #[test]
    fn a_leader_from_the_line_under_a_label_names_its_symbol_beside_another_circuits_device() {
        // Q6603: a range receptacle's circuit `X-8` with `TR` printed under it, beside a
        // keynote's marker `7`, set outside the kitchen. Its leader leaves the end of `TR` (a
        // level shoulder, then a slant down to the receptacle drawn on the cooktop wall at
        // (60, 82)). The microwave's receptacle, read with its own circuit `X-4`, is drawn just
        // above it at (63, 88); a receptacle `X-2` is read further along the wall.
        let texts = [text("X-8", [0.0, 100.0]), text("TR", [0.0, 92.4]), text("7", [-10.0, 100.0])];
        let leaders = super::super::labelspot::Leaders::new(
            vec![(Vec2::new(9.0, 94.4), Vec2::new(18.0, 94.4)), (Vec2::new(18.0, 94.4), Vec2::new(60.0, 82.0))],
            16.0,
        );
        let microwave = read("REC", [63.0, 88.0], "X-4", "");
        let along = read("REC", [33.0, 86.0], "X-2", "");
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [-50.0, 0.0, 250.0, 200.0],
            texts: texts.iter().collect(),
            read: vec![&microwave, &along],
            leaders: Some(&leaders),
            strokes: None,
        };
        let got = read_view(&view, &[], &Marks::default());
        let devices: Vec<(String, [i64; 2])> = got.iter().map(|d| (d.circuit.clone(), [d.at[0].round() as i64, d.at[1].round() as i64])).collect();
        assert_eq!(devices, [("X-8".to_string(), [60, 82])], "{got:?}");
        assert!(got.iter().all(|d| d.spot.starts_with("at the end of the leader from its label X-8")), "{got:?}");
        // The microwave's own circuit at the tip: that one is the device it names, none added.
        let same = read("REC", [63.0, 88.0], "X-8", "");
        let again = View { read: vec![&same, &along], ..view };
        assert!(read_view(&again, &[], &Marks::default()).is_empty());
    }

    #[test]
    fn the_lines_stacked_under_a_label_are_its_own_and_another_label_is_not() {
        let label = text("X-8", [0.0, 100.0]);
        let (hor, gfci, other, note, far) = (
            text("TR", [0.2, 93.6]),
            text("GFCI", [0.0, 87.0]),
            text("X-9", [0.0, 80.5]),
            text("SEE KEYNOTE 7 FOR DETAILS", [0.0, 93.6]),
            text("WP", [12.0, 93.6]),
        );
        let all = [&label, &hor, &gfci, &other, &note, &far];
        let got: Vec<&str> = stacked_under(&label, &all, &BTreeSet::new()).iter().map(|t| t.value.as_str()).collect();
        assert_eq!(got, ["TR", "GFCI"]);
        // A circuit label under it is another label; nothing stacked under a lone label.
        let got: Vec<&str> = stacked_under(&gfci, &all, &BTreeSet::new()).iter().map(|t| t.value.as_str()).collect();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn a_label_on_a_leader_makes_its_device_at_the_leaders_end_never_at_the_label() {
        // Q6337: a range receptacle's circuit `X-8` printed outside the room beside its keynote's
        // marker `31`, its leader from the marker slanting to the cooktop wall at (60, 60); a
        // receptacle's `X-4` with no leader and no symbol by it; a fixture `K2` over `X-1,a` on
        // a leader with a level shoulder then a slant down to (158, 60).
        let texts = [
            text("X-8", [0.0, 100.0]),
            text("31", [16.0, 100.0]),
            text("X-4", [40.0, 150.0]),
            text("K2", [120.0, 108.0]),
            text("X-1,a", [120.0, 100.0]),
        ];
        let leaders = super::super::labelspot::Leaders::new(
            vec![
                (Vec2::new(23.5, 102.0), Vec2::new(32.0, 102.0)),
                (Vec2::new(32.0, 102.0), Vec2::new(60.0, 60.0)),
                (Vec2::new(141.0, 102.0), Vec2::new(150.0, 102.0)),
                (Vec2::new(150.0, 102.0), Vec2::new(158.0, 60.0)),
            ],
            16.0,
        );
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [-50.0, 0.0, 250.0, 200.0],
            texts: texts.iter().collect(),
            read: Vec::new(),
            leaders: Some(&leaders),
            strokes: None,
        };
        let marks = Marks { luminaires: ["K2".to_string()].into(), wall_luminaires: BTreeSet::new(), leg_rule: None, sheet_numbers: BTreeSet::new() };
        let got = read_view(&view, &[], &marks);
        let at = |c: &str| got.iter().find(|d| d.circuit == c).map(|d| ([d.at[0].round() as i64, d.at[1].round() as i64], d.spot.clone()));
        let (p, why) = at("X-8").unwrap();
        assert_eq!(p, [60, 60], "{got:?}");
        assert!(why.starts_with("at the end of the leader from its label X-8"), "{why}");
        let (p, _) = at("X-1,a").unwrap();
        assert_eq!(p, [158, 60], "{got:?}");
        // No leader, no symbol: no device (Q6719: text is never a device by itself).
        assert!(at("X-4").is_none(), "{got:?}");
        // Each holds the label it was made from.
        assert!(got.iter().all(|d| d.label_at.is_some()), "{got:?}");
        // Read again with those as read devices (moved off their labels): no second device.
        let again = View { read: got.iter().collect(), ..view };
        assert!(read_view(&again, &[], &marks).is_empty());
    }

    #[test]
    fn circuit_labels_by_no_symbol_and_fixture_tags_are_no_devices() {
        // Q6719: `Q-3` printed under an exhaust fan's drawing (no legend row draws it, no leader
        // from the label) and `Q-8` with `HOR` under it by a range's: the equipment's circuits,
        // no receptacles. A fixture's tag after its circuit (`X-1 K7,b`) and a scheduled fixture
        // type with its leg (`Z3,b`) are no switches; `D,c` is a dimmer on leg c.
        let texts = [
            text("Q-3", [50.0, 50.0]),
            text("Q-8", [120.0, 50.0]),
            text("HOR", [120.0, 43.0]),
            text("X-1", [0.0, 100.0]),
            text("K7,b", [8.0, 100.0]),
            text("Z3,b", [60.0, 100.0]),
            text("D,c", [120.0, 100.0]),
        ];
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [-10.0, 0.0, 200.0, 200.0],
            texts: texts.iter().collect(),
            read: Vec::new(),
            leaders: None,
            strokes: None,
        };
        let marks = Marks { luminaires: ["Z3".to_string()].into(), ..Marks::default() };
        let got = read_view(&view, &[], &marks);
        let devices: Vec<(String, String)> = got.iter().map(|d| (d.tag.clone(), d.leg.clone())).collect();
        assert_eq!(devices, [("SD".to_string(), "c".to_string())], "{got:?}");
        // The rule alone: a known switch's code stays a switch's though a fixture type is lettered
        // the same; a circuit label far along the line, or on another line, is not the tag's.
        let all: Vec<&TextItem> = texts.iter().collect();
        let none = BTreeSet::new();
        let at = |v: &str| texts.iter().find(|t| t.value == v).unwrap();
        assert!(fixture_tag(at("K7,b"), &all, |_| false, &none));
        assert!(fixture_tag(at("Z3,b"), &all, |c| c == "Z3", &none));
        assert!(!fixture_tag(at("D,c"), &all, |c| c == "D", &none), "SD is a switch's mark");
        let far = [text("X-1", [0.0, 100.0]), text("K7,b", [40.0, 100.0]), text("Q-5", [60.0, 110.0]), text("M7,a", [74.0, 100.0])];
        let far_refs: Vec<&TextItem> = far.iter().collect();
        assert!(!fixture_tag(&far[1], &far_refs, |_| false, &none) && !fixture_tag(&far[3], &far_refs, |_| false, &none));
    }

    #[test]
    fn a_switch_designation_names_the_legend_switch_drawn_by_it_one_switch_not_two() {
        // A legend switch drawn loose at (60, 60), its designation `D,b` printed beside it: one
        // dimmer on leg b at the symbol, not a second switch on the lettering.
        let sw = Symbol {
            at: Vec2::new(60.0, 60.0),
            size: 6.0,
            kind: "switch".into(),
            ifc: String::new(),
            source: "E-0 legend: SWITCH".into(),
            mark: None,
            powered: true,
        };
        let texts = [text("D,b", [66.0, 66.0])];
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [0.0, 0.0, 200.0, 200.0],
            texts: texts.iter().collect(),
            read: Vec::new(),
            leaders: None,
            strokes: None,
        };
        let marks = Marks { luminaires: BTreeSet::new(), wall_luminaires: BTreeSet::new(), leg_rule: None, sheet_numbers: BTreeSet::new() };
        let got = read_view(&view, &[sw], &marks);
        let switches: Vec<(String, String, [i64; 2])> = got
            .iter()
            .filter(|d| kind_of(d) == "switch")
            .map(|d| (d.tag.clone(), d.leg.clone(), [d.at[0].round() as i64, d.at[1].round() as i64]))
            .collect();
        assert_eq!(switches, [("SD".to_string(), "b".to_string(), [60, 60])], "{got:?}");
    }

    #[test]
    fn a_switch_designation_by_an_s_drawn_as_loose_linework_makes_its_switch_on_the_s() {
        // Q6602: `3,D,a` printed beside a switch's `S` drawn as loose strokes (no legend drawing of
        // it, no letter read from it) about (60, 60); `c` beside an `S` a receptacle read already
        // stands on, and `D,b` with nothing drawn by it.
        let s_at = |c: [f64; 2]| -> EntityKind {
            let (top, bottom) = (Vec2::new(c[0], c[1] + 3.5), Vec2::new(c[0], c[1] - 3.5));
            let mut pts: Vec<Vec2> = (0..=10).map(|i| top + Vec2::from_angle((20.0 + 25.0 * f64::from(i)).to_radians()) * 3.5).collect();
            pts.extend((1..=10).map(|i| bottom + Vec2::from_angle((90.0 - 25.0 * f64::from(i)).to_radians()) * 3.5));
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: pts.iter().map(|p| cadaddy_geom::PolyVertex { p: *p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
                closed: false,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let objects = [s_at([60.0, 60.0]), s_at([140.0, 60.0])];
        let strokes = super::super::labelspot::Strokes::of(objects.iter(), 4.0);
        let texts = [text("3,D,a", [66.0, 58.0]), text("c", [146.0, 58.0]), text("D,b", [100.0, 160.0])];
        let rec = read("REC", [140.0, 61.0], "Q-1", "");
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [0.0, 0.0, 200.0, 200.0],
            texts: texts.iter().collect(),
            read: vec![&rec],
            leaders: None,
            strokes: Some(&strokes),
        };
        let marks = Marks { luminaires: BTreeSet::new(), wall_luminaires: BTreeSet::new(), leg_rule: None, sheet_numbers: BTreeSet::new() };
        let got = read_view(&view, &[], &marks);
        let mut switches: Vec<(String, String, [i64; 2])> = got
            .iter()
            .filter(|d| kind_of(d) == "switch")
            .map(|d| (d.tag.clone(), d.leg.clone(), [d.at[0].round() as i64, d.at[1].round() as i64]))
            .collect();
        switches.sort();
        assert_eq!(
            switches,
            [
                ("S".to_string(), "c".to_string(), [146, 58]),
                ("S3D".to_string(), "a".to_string(), [60, 60]),
                ("SD".to_string(), "b".to_string(), [100, 160])
            ],
            "{got:?}"
        );
        let spot = |leg: &str| got.iter().find(|d| d.leg == leg).map(|d| d.spot.clone()).unwrap_or_default();
        assert!(spot("a").starts_with("at the switch symbol drawn as linework nearest its label 3,D,a"), "{}", spot("a"));
        assert!(spot("b").contains("location to check") && spot("c").contains("location to check"), "{got:?}");
    }

    #[test]
    fn a_switch_leg_letter_over_a_circuit_is_no_fixture_type() {
        // The schedule's type D printed over its circuit is a luminaire D; the lower-case leg
        // letter `d` printed over another circuit (`Q-11` with its legs `d,e`) is that circuit's
        // switch leg, though the letter is the same.
        let texts = [text("D", [20.0, 28.0]), text("Q-2", [20.0, 20.0]), text("d", [80.0, 28.0]), text("Q-11", [80.0, 20.0])];
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [0.0, 0.0, 200.0, 200.0],
            texts: texts.iter().collect(),
            read: Vec::new(),
            leaders: None,
            strokes: None,
        };
        let marks = Marks { luminaires: ["D".to_string()].into(), wall_luminaires: BTreeSet::new(), leg_rule: None, sheet_numbers: BTreeSet::new() };
        let got = read_view(&view, &[], &marks);
        let luminaires: Vec<(String, String)> =
            got.iter().filter(|d| d.kind.as_str().contains("luminaire")).map(|d| (d.tag.clone(), d.circuit.clone())).collect();
        assert_eq!(luminaires, [("D".to_string(), "Q-2".to_string())], "{got:?}");
    }

    #[test]
    fn a_views_unread_marks_become_devices_of_the_kind_the_documents_give() {
        let tps = templates();
        let texts = vec![
            // Read already: a receptacle on Q-1 (its symbol a block).
            text("Q-1", [20.0, 20.0]),
            // A two-pole receptacle's circuit, its symbol drawn loose (a legend duplex).
            text("Q-13,15", [60.0, 62.0]),
            // A fixture mark over its circuit (the fixture schedule lists K2).
            text("K2", [100.0, 108.0]),
            text("Q-1,a", [100.0, 100.0]),
            // A circuit with a leg letter, no mark: the legend's rule makes it a fixture.
            text("Q-1,d", [140.0, 100.0]),
            // A circuit alone with GFCI by it, nothing drawn by it and no leader from it: no
            // device (Q6719: text is never a device by itself).
            text("Q-4", [20.0, 140.0]),
            text("GFCI", [20.0, 133.0]),
            // A switch read on its designation (its symbol a block): no second one from its
            // letters; and a 3-way dimmer's designation no read switch took: one switch.
            text("3,D,a", [150.0, 20.0]),
            text("D,3,b", [150.0, 60.0]),
            // A data outlet drawn loose with its mark by it.
            text("2X", [178.0, 150.0]),
            // A sheet number in a note: never a circuit.
            text("Q-101", [10.0, 190.0]),
            // A receptacle's label on a leader, farther off than a label printed by its symbol.
            text("Q-20", [120.0, 160.0]),
            text("GFCI", [120.0, 153.0]),
            text("Q-3,c", [66.0, 114.0]),
        ];
        // Strokes read as giant lettering by the first receptacle: no mark.
        let mut texts = texts;
        texts.push(TextItem { value: "ZZ".into(), at: Vec2::new(64.0, 72.0), height: 60.0, rotation: 0.0 });
        texts.push(TextItem { value: "I".into(), at: Vec2::new(58.0, 68.0), height: 1.0, rotation: 0.0 });
        let mut scene = duplex([60.0, 70.0], 1.0, 2);
        scene.extend(duplex([152.0, 160.0], 1.0, 1));
        scene.extend(triangle([180.0, 140.0], 6.0));
        let sc = Scene::new(scene, 10.0);
        // Read already: a receptacle on Q-1 by the fixture's Q-1,a (a circuit without the leg is
        // another circuit's label).
        // And one read with its circuit but not the leg letter its label adds (Q-3,c).
        let have = [
            read("REC", [22.0, 26.0], "Q-1", ""),
            read("S3", [150.0, 20.0], "", "a"),
            read("REC", [104.0, 96.0], "Q-1", ""),
            read("REC", [60.0, 120.0], "Q-3", ""),
        ];
        let view = View {
            sheet: "E-9",
            level: "1",
            rect: [0.0, 0.0, 200.0, 200.0],
            texts: texts.iter().collect(),
            read: have.iter().collect(),
            leaders: None,
            strokes: None,
        };
        let marks = Marks {
            luminaires: ["K2".to_string()].into(),
            wall_luminaires: BTreeSet::new(),
            leg_rule: Some(("E-0".into(), "LOWER CASE LETTERING INDICATES SWITCH LEG".into())),
            sheet_numbers: ["Q-101".to_string()].into(),
        };
        let found = find_symbols(&tps, &sc, view.rect, 4.0);
        let got = read_view(&view, &legend_symbols(&tps, &found), &marks);
        let line = |dv: &ReadDevice| {
            format!(
                "{} {} {} {}",
                dv.tag,
                if dv.kind.is_empty() { "-" } else { dv.kind.as_str() },
                if dv.circuit.is_empty() { "-" } else { &dv.circuit },
                if dv.leg.is_empty() { "-" } else { &dv.leg }
            )
        };
        let mut lines: Vec<String> = got.iter().map(line).collect();
        lines.sort();
        assert_eq!(
            lines,
            [
                "2X data_outlet - -",
                "GFCI receptacle Q-20 -",
                "K2 luminaire Q-1,a -",
                "LUMINAIRE luminaire Q-1,d -",
                "REC receptacle Q-13,15 -",
                "S3D - - b"
            ],
            "{got:?}"
        );
        // Where each was drawn, from its sheet and level, with its source.
        let rec = got.iter().find(|d| d.circuit == "Q-13,15");
        assert!(
            rec.is_some_and(|d| (d.at[0] - 60.0).abs() < 3.0 && (d.at[1] - 70.0).abs() < 3.0 && d.kind_source.contains("E-0 legend: DUPLEX")),
            "{rec:?}"
        );
        // The leader's receptacle is where its symbol is drawn, not at its label.
        let far = got.iter().find(|d| d.circuit == "Q-20");
        assert!(far.is_some_and(|d| (d.at[0] - 152.0).abs() < 3.0 && (d.at[1] - 161.0).abs() < 3.0), "{far:?}");
        assert!(got.iter().all(|d| d.sheet == "E-9" && d.level == "1" && !d.kind_source.is_empty()));
        // Read again with what it read: nothing new (the job's second run adds none).
        let mut all = have.to_vec();
        all.extend(got);
        let again = View { read: all.iter().collect(), ..view };
        assert!(read_view(&again, &legend_symbols(&tps, &found), &marks).is_empty());
        // Without the legend's rule a circuit with a leg letter is a receptacle's label, and with
        // no symbol by it and no leader from it that is no device (Q6719).
        let plain = Marks { leg_rule: None, ..marks };
        let view = View { read: have.iter().collect(), ..again };
        let without = read_view(&view, &legend_symbols(&tps, &found), &plain);
        assert!(without.iter().all(|d| d.circuit != "Q-1,d") && without.iter().any(|d| d.circuit == "Q-20"), "{without:?}");
    }

    #[test]
    fn two_trades_one_thing_merge_and_different_things_stay() {
        let dv = |tag: &str, kind: &str, sheet: &str, room: &str, at: [f64; 2]| ReadDevice {
            tag: tag.into(),
            kind: kind.into(),
            sheet: sheet.into(),
            room: room.into(),
            level: "Level 2".into(),
            at,
            ..ReadDevice::default()
        };
        let mut v = vec![
            dv("T", "thermostat", "E-9", "201", [10.0, 10.0]),
            dv("T", "thermostat", "M-9", "201", [14.0, 12.0]),
            // Another room's: stays.
            dv("T", "thermostat", "M-9", "202", [14.0, 12.0]),
            // Far apart: two.
            dv("REC", "receptacle", "E-9", "201", [100.0, 10.0]),
            dv("REC", "receptacle", "A-9", "201", [200.0, 10.0]),
            // The same sheet's two: two (a sheet shows each device once).
            dv("REC", "receptacle", "E-9", "201", [102.0, 10.0]),
            // An electrical connection and the fan it feeds: two things.
            dv("EF", "equipment connection", "E-9", "201", [50.0, 50.0]),
            dv("EF", "exhaust fan", "M-9", "201", [50.0, 50.0]),
            // Marks nothing names: never one another's.
            dv("Z", "device", "E-9", "201", [70.0, 70.0]),
            dv("Z", "device", "M-9", "201", [70.0, 70.0]),
        ];
        let gone = merge_across_trades(&mut v, 12.0);
        assert_eq!(
            gone.iter().map(|d| (d.room.as_str(), d.sheet.as_str(), kind_of(d))).collect::<Vec<_>>(),
            [("201", "M-9", "thermostat".to_string())]
        );
        assert_eq!(v.iter().filter(|d| d.tag == "T" && d.room == "201").count(), 1);
        assert_eq!(v.len(), 9);
    }

    #[test]
    fn the_type_table_counts_each_kind_against_the_views() {
        let m = |pairs: &[(&str, usize)]| pairs.iter().map(|(k, n)| (k.to_string(), *n)).collect::<BTreeMap<String, usize>>();
        let mut types = BTreeMap::new();
        types.insert(
            "T1".to_string(),
            (m(&[("receptacle", 5), ("switch", 2)]), vec![m(&[("receptacle", 5), ("switch", 2)]), m(&[("receptacle", 4), ("thermostat", 1)])]),
        );
        let t = type_table(&types);
        let line = t.first().unwrap();
        assert_eq!((line.unit_type.as_str(), line.rooms), ("T1", 2));
        assert_eq!(line.kinds.get("receptacle"), Some(&KindLine { sheets: 5, fewest: 4, most: 5, rooms_short: 1 }));
        assert_eq!(line.kinds.get("switch"), Some(&KindLine { sheets: 2, fewest: 0, most: 2, rooms_short: 1 }));
        assert_eq!(line.kinds.get("thermostat"), Some(&KindLine { sheets: 0, fewest: 0, most: 1, rooms_short: 0 }));
    }

    /// fix-lv-keyed-marks-beside-drawing: a drawing turned any angle (a camera drawn the way it
    /// aims, a little larger than its legend's) is found by the point beside it, its turn read off
    /// it; a quarter turn too. Farther off than the reach, or another drawing, it is not.
    #[test]
    fn a_drawing_turned_any_angle_is_found_by_the_point_beside_it() {
        // A narrow box under a triangle pointing into it.
        let camera = |o: [f64; 2], s: f64, deg: f64| -> Vec<Piece> {
            let (sn, c) = deg.to_radians().sin_cos();
            let p = |x: f64, y: f64| [o[0] + s * (x * c - y * sn), o[1] + s * (x * sn + y * c)];
            vec![
                seg(p(-1.0, -3.0), p(1.0, -3.0)),
                seg(p(1.0, -3.0), p(1.0, 1.0)),
                seg(p(1.0, 1.0), p(-1.0, 1.0)),
                seg(p(-1.0, 1.0), p(-1.0, -3.0)),
                seg(p(-0.9, 3.0), p(0.9, 3.0)),
                seg(p(0.9, 3.0), p(0.0, 1.0)),
                seg(p(0.0, 1.0), p(-0.9, 3.0)),
            ]
        };
        let tp = Template::new("CAMERA", "E-0", "camera", "IfcCommunicationsAppliance", &camera([0.0, 0.0], 1.0, 0.0), 2.0).unwrap();
        for deg in [30.0, 90.0, 135.0, 300.0] {
            let mut pieces = camera([100.0, 50.0], 1.1, deg);
            // Background: a wall's two faces and the other camera far off.
            pieces.extend([seg([80.0, 40.0], [130.0, 40.0]), seg([80.0, 39.0], [130.0, 39.0])]);
            pieces.extend(camera([300.0, 50.0], 1.1, deg));
            let scene = Scene::new(pieces, 8.0);
            let found = find_turned_near(&tp, &scene, Vec2::new(104.0, 51.0), 15.0, 2.0);
            assert_eq!(found.len(), 1, "{deg}: {found:?}");
            let f = found[0];
            // Its middle is the box's of the turned drawing (the template's middle, turned).
            assert!(f.at.dist(Vec2::new(100.0, 50.0)) < 0.05, "{deg}: {f:?}");
            let turned = (f.angle.to_degrees() - deg).rem_euclid(360.0);
            assert!(!(0.5..=359.5).contains(&turned), "{deg}: {f:?}");
            assert!((f.size - 1.1 * tp.size()).abs() < 1e-6, "{deg}: {f:?}");
            assert_eq!(f.quarter(), ((deg / 90.0_f64).round() as u8) % 4, "{deg}");
            // Too far from the point.
            assert!(find_turned_near(&tp, &scene, Vec2::new(150.0, 51.0), 15.0, 2.0).is_empty(), "{deg}");
        }
        // Another drawing (a box alone) by the point: none.
        let scene = Scene::new(camera([100.0, 50.0], 1.0, 30.0).into_iter().take(4).collect(), 8.0);
        assert!(find_turned_near(&tp, &scene, Vec2::new(104.0, 51.0), 15.0, 2.0).is_empty());
    }
}
