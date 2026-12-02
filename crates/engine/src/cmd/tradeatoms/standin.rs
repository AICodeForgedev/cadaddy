//! Hand-edited pieces standing in for the layout's (Q6821).
//!
//! A layout run again over hosts that carry pieces a person edited or placed (finishes laid
//! again after a wall moved, a wall's layers after it was retyped) must replace what is there,
//! never add to it. Each kept piece stands in for what the layout would lay where it is:
//!
//! - **The like piece** ([`claim`]): the new piece of the same trade, kind and item on its host
//!   and on the same face (by where it is: a wall drawn again the other way round swaps its
//!   faces' names), the one in the same place over the face first (the same coat of paint, board layer or
//!   course: [`SLOT_KEYS`]), else the nearest. A kept piece the new layout has no like piece for
//!   goes, as before.
//! - **What it covers** ([`uncovered`]): every new piece of that item on that face, the like one
//!   too, where the kept piece covers it: in the same place over the face, or with its body round
//!   the new piece's (one piece a person drew for all the coats of a face). Only the part of the
//!   face no kept piece covers is laid; what is left narrower than [`LEAST_IN`] or under a square
//!   inch is not.
//!
//! Nothing here panics; every scan is capped.

use super::*;

/// The properties that place a piece over its face: of two pieces of one item on one face, the
/// one laid on the other has another value (paint's coat, a board's layer, a course).
pub(super) const SLOT_KEYS: [&str; 3] = ["coat", "layer", "course"];
/// The narrowest part (inches) of a covered piece that is still laid.
const LEAST_IN: f64 = 1.0;
/// The share of a piece with a body of its own (a floor or ceiling plate) a kept piece must cover
/// to stand in for it.
const MOST_COVER: f64 = 0.95;
/// Most parts one block is cut into, and most kept pieces looked at round one new piece.
const MAX_PARTS: usize = 256;
const MAX_KEPT_ROUND: usize = 512;
/// How far (inches) across a face a kept piece may stand off a new one and still be on its face.
const SAME_FACE_IN: f64 = 1.0;
/// The rule a piece laid only round a kept one cites.
pub(super) const RULE: &str = "a layout laid again replaces, never adds: a hand-edited piece stands in for the piece of its item it covers on its host's face, and only the part of the face no kept piece covers is laid (Q6821)";

/// A hand-edited piece kept on a host.
pub(super) struct Kept {
    pub handle: Handle,
    pub host: Handle,
    pub key: PieceKey,
    /// Its place over the face ([`SLOT_KEYS`]), as its properties say or, when they say none, as
    /// the piece it stands in for has it.
    pub slot: String,
    pub mesh: Option<Mesh>,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    /// A person named its item: it is the layout's piece of its trade and kind, whatever item.
    pub renamed: bool,
}

fn slot_of(get: impl Fn(&str) -> Option<String>) -> String {
    let parts: Vec<String> = SLOT_KEYS.iter().filter_map(|k| get(k).filter(|v| !v.trim().is_empty()).map(|v| format!("{k}={}", v.trim()))).collect();
    parts.join(";")
}

pub(super) fn slot_of_piece(p: &Piece) -> String {
    slot_of(|k| p.extra.iter().find(|(x, ..)| *x == k).map(|(_, v, _)| v.clone()))
}

fn box_of(m: &Mesh) -> Option<([f64; 3], [f64; 3])> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in m.vertices.iter().take(1 << 16) {
        for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            if let (Some(l), Some(h)) = (lo.get_mut(i), hi.get_mut(i)) {
                *l = l.min(c);
                *h = h.max(c);
            }
        }
    }
    (lo.iter().chain(&hi).all(|c| c.is_finite())).then_some((lo, hi))
}

/// A hand-edited piece on `host` as a stand-in.
pub(super) fn kept(e: &cadaddy_doc::Entity, ps: &Props, host: Handle) -> Kept {
    let mesh = match &e.kind {
        EntityKind::Mesh(m) => Some(m.clone()),
        _ => None,
    };
    let (lo, hi) = mesh.as_ref().and_then(box_of).unwrap_or(([f64::NAN; 3], [f64::NAN; 3]));
    let renamed = ps.get("item").is_some_and(|p| p.source.kind == SourceKind::User);
    Kept { handle: e.handle, host, key: key_of_element(e, ps), slot: slot_of(|k| ps.get(k).map(|p| p.text())), mesh, lo, hi, renamed }
}

/// A body's box: least and most x, y, z.
pub(super) type Box3 = ([f64; 3], [f64; 3]);

/// A new piece as a kept one looks at it: its index in the batch, the piece, its box.
pub(super) type Cand<'a> = (usize, &'a Piece, Option<Box3>);

/// What a piece is apart from its face: trade, kind, item. Which face it is on is told by where
/// it is ([`same_face`]): a wall drawn again the other way round has its faces' names swapped.
pub(super) fn item_of(key: &PieceKey) -> (String, String, String) {
    (key.0.clone(), key.1.clone(), key.2.clone())
}

/// A new piece's box as it would be built.
pub(super) fn piece_box(p: &Piece) -> Option<Box3> {
    box_of(&body(p))
}

/// How far two boxes are apart (their corners, all ways).
pub(super) fn box_gap(a: &Box3, b: &Option<Box3>) -> f64 {
    let Some(b) = b else { return f64::INFINITY };
    let d: f64 = (0..3).map(|k| (a.0[k] - b.0[k]).abs() + (a.1[k] - b.1[k]).abs()).sum();
    if d.is_finite() { d } else { f64::INFINITY }
}

/// How far across a block (from its middle, along `n`) a body reaches: least, most.
fn across(m: &Mesh, a: Vec2, n: Vec2) -> (f64, f64) {
    m.vertices.iter().take(1 << 16).map(|v| (v.xy() - a).dot(n)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| (lo.min(d), hi.max(d)))
}

/// How far a body reaching `d0`..`d1` across a block stands off the block's own `-t/2`..`t/2`.
fn off_block(d0: f64, d1: f64, t: f64) -> f64 {
    let g = (d0 - t / 2.0).max(-t / 2.0 - d1).max(0.0);
    if g.is_finite() { g } else { f64::INFINITY }
}

/// Whether the kept piece `k` is on the face the new piece `p` is laid on: on a face laid in
/// blocks, its body within [`SAME_FACE_IN`] of the first block across it (the wall's other face is
/// a wall's thickness away); else (a plate of its own) the face they name.
fn same_face(k: &Kept, p: &Piece, inch: f64) -> bool {
    let named = key_of_piece(p).3;
    if named.is_empty() && k.key.3.is_empty() {
        // Laid on no face (a room's base, its flooring).
        return true;
    }
    let block = p.blocks.iter().find(|b| b.a.dist(b.b) > 1e-9 && b.t.is_finite());
    match (block, k.mesh.as_ref()) {
        (Some(b), Some(m)) if p.custom.is_none() => {
            let n = ((b.b - b.a) * (1.0 / b.a.dist(b.b))).perp();
            let (d0, d1) = across(m, b.a, n);
            off_block(d0, d1, b.t) <= SAME_FACE_IN * inch
        }
        _ => named == k.key.3,
    }
}

/// The new piece `k` stands in for among `cands`: the ones of its trade, kind and item on its host
/// and face ([`same_face`]), in its place over the face first (when it has one), the nearest of
/// them; of its trade and kind, whatever item, when a person renamed its item.
pub(super) fn claim(k: &Kept, cands: &[Cand], inch: f64) -> Option<usize> {
    let any_item = k.renamed;
    let item = item_of(&k.key);
    let like: Vec<&Cand> = cands
        .iter()
        .filter(|(_, p, _)| {
            let i = item_of(&key_of_piece(p));
            p.host == Some(k.host) && (i == item || (any_item && i.0 == item.0 && i.1 == item.1)) && same_face(k, p, inch)
        })
        .collect();
    let same: Vec<&Cand> = if k.slot.is_empty() { Vec::new() } else { like.iter().copied().filter(|(_, p, _)| slot_of_piece(p) == k.slot).collect() };
    let pool = if same.is_empty() { like } else { same };
    let kb = (k.lo, k.hi);
    pool.into_iter().min_by(|a, b| box_gap(&kb, &a.2).total_cmp(&box_gap(&kb, &b.2))).map(|c| c.0)
}

/// A kept piece's faces in a block's plane (along it from `a` by `u`, across it by `n`): each
/// face of its body that looks across the block as a rectangle (along, up), and how far across
/// the block its body reaches (least, most).
fn in_plane(m: &Mesh, a: Vec2, u: Vec2, n: Vec2) -> (Vec<[f64; 4]>, f64, f64) {
    let mut rects = Vec::new();
    let (mut d0, mut d1) = (f64::INFINITY, f64::NEG_INFINITY);
    for f in m.faces.iter().take(4_096) {
        let pts: Vec<Vec3> = f.v.iter().take(64).filter_map(|i| m.vertices.get(*i as usize).copied()).collect();
        if pts.len() < 3 {
            continue;
        }
        // Newell's normal.
        let mut nm = Vec3::new(0.0, 0.0, 0.0);
        for (p, q) in pts.iter().zip(pts.iter().cycle().skip(1)) {
            nm = nm + Vec3::new((p.y - q.y) * (p.z + q.z), (p.z - q.z) * (p.x + q.x), (p.x - q.x) * (p.y + q.y));
        }
        let l = nm.len();
        if !(l.is_finite() && l > 1e-12) {
            continue;
        }
        let across = (nm.x * n.x + nm.y * n.y) / l;
        if across.abs() < 0.99 {
            continue;
        }
        let (mut s0, mut s1, mut z0, mut z1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for p in &pts {
            let r = p.xy() - a;
            let (s, d) = (r.dot(u), r.dot(n));
            s0 = s0.min(s);
            s1 = s1.max(s);
            z0 = z0.min(p.z);
            z1 = z1.max(p.z);
            d0 = d0.min(d);
            d1 = d1.max(d);
        }
        if s1 > s0 && z1 > z0 && rects.len() < MAX_PARTS {
            rects.push([s0, s1, z0, z1]);
        }
    }
    (rects, d0, d1)
}

/// `r` less `cut` (rectangles as along0, along1, up0, up1).
fn minus(r: [f64; 4], cut: &[f64; 4]) -> Vec<[f64; 4]> {
    let [s0, s1, z0, z1] = r;
    let [c0, c1, w0, w1] = *cut;
    if c1 <= s0 || c0 >= s1 || w1 <= z0 || w0 >= z1 {
        return vec![r];
    }
    let mut out = Vec::new();
    if c0 > s0 {
        out.push([s0, c0, z0, z1]);
    }
    if c1 < s1 {
        out.push([c1, s1, z0, z1]);
    }
    let (m0, m1) = (s0.max(c0), s1.min(c1));
    if w0 > z0 {
        out.push([m0, m1, z0, w0]);
    }
    if w1 < z1 {
        out.push([m0, m1, w1, z1]);
    }
    out
}

/// What [`uncovered`] left of a piece.
pub(super) enum Left {
    /// Nothing covers it.
    Whole,
    /// Covered: not laid.
    Nothing,
    /// The blocks no kept piece covers, the share of the piece's area they are, and the kept
    /// pieces it was cut round.
    Part(Vec<Block>, f64, Vec<Handle>),
}

/// What of the new piece `p` the kept pieces `ks` (on its host, of its trade, kind and item) leave
/// to lay: those on its face ([`same_face`]) stand in for it. `claimed`: the kept piece standing in for it as its like one ([`claim`]). `inch`: sheet
/// units per inch.
pub(super) fn uncovered(p: &Piece, ks: &[&Kept], claimed: Option<usize>, inch: f64) -> Left {
    let slot = slot_of_piece(p);
    let tol = inch / 64.0;
    // A kept piece stands in for it where it covers it: as its like one, in its place over the
    // face, or with its body round the new piece's across the face.
    let stands_by_place = |k: &Kept| !slot.is_empty() && k.slot == slot;
    let ks: Vec<(usize, &Kept)> = ks.iter().copied().enumerate().take(MAX_KEPT_ROUND).collect();
    if let Some(m) = p.custom.as_ref() {
        // A piece with a body of its own (a floor or ceiling plate): left out for its like kept
        // piece, or where a kept one covers nearly all of it (boxes on the plate's plane).
        if claimed.is_some() {
            return Left::Nothing;
        }
        let Some((lo, hi)) = box_of(m) else { return Left::Whole };
        let ext: Vec<f64> = (0..3).map(|i| hi[i] - lo[i]).collect();
        let thin = (0..3).min_by(|a, b| ext[*a].total_cmp(&ext[*b])).unwrap_or(2);
        let own: f64 = (0..3).filter(|i| *i != thin).map(|i| ext[i]).product();
        if !(own.is_finite() && own > 0.0) {
            return Left::Whole;
        }
        for (_, k) in &ks {
            let round = k.lo[thin] <= lo[thin] + tol && k.hi[thin] >= hi[thin] - tol;
            if !((stands_by_place(k) && k.key.3 == key_of_piece(p).3) || round) {
                continue;
            }
            let common: f64 = (0..3).filter(|i| *i != thin).map(|i| (hi[i].min(k.hi[i]) - lo[i].max(k.lo[i])).max(0.0)).product();
            if common >= MOST_COVER * own {
                return Left::Nothing;
            }
        }
        return Left::Whole;
    }
    let mut parts: Vec<Block> = Vec::new();
    let (mut was, mut left) = (0.0f64, 0.0f64);
    let mut round_of: Vec<Handle> = Vec::new();
    let least = LEAST_IN * inch;
    for b in p.blocks.iter().take(MAX_BLOCKS) {
        let len = b.a.dist(b.b);
        if !(len.is_finite() && len > 1e-9 && b.z1 > b.z0) {
            continue;
        }
        let u = (b.b - b.a) * (1.0 / len);
        let n = u.perp();
        was += len * (b.z1 - b.z0);
        let mut rest: Vec<[f64; 4]> = vec![[0.0, len, b.z0, b.z1]];
        for (i, k) in &ks {
            let Some(m) = k.mesh.as_ref() else { continue };
            let (rects, d0, d1) = in_plane(m, b.a, u, n);
            if rects.is_empty() {
                continue;
            }
            let round = d0 <= -b.t / 2.0 + tol && d1 >= b.t / 2.0 - tol;
            let on_face = off_block(d0, d1, b.t) <= SAME_FACE_IN * inch;
            if !(claimed == Some(*i) || (on_face && stands_by_place(k)) || round) {
                continue;
            }
            let before = rest.len();
            let area0: f64 = rest.iter().map(|r| (r[1] - r[0]) * (r[3] - r[2])).sum();
            for c in &rects {
                rest = rest.into_iter().flat_map(|r| minus(r, c)).take(MAX_PARTS).collect();
            }
            let area1: f64 = rest.iter().map(|r| (r[1] - r[0]) * (r[3] - r[2])).sum();
            if (area1 < area0 - 1e-9 || rest.len() != before) && !round_of.contains(&k.handle) {
                round_of.push(k.handle);
            }
        }
        for r in rest {
            if r[1] - r[0] < least || r[3] - r[2] < least {
                continue;
            }
            left += (r[1] - r[0]) * (r[3] - r[2]);
            parts.push(Block::new(b.a + u * r[0], b.a + u * r[1], b.t, r[2], r[3]));
        }
    }
    if round_of.is_empty() || was <= 0.0 || was.is_nan() {
        return Left::Whole;
    }
    if parts.is_empty() || left < inch * inch {
        return Left::Nothing;
    }
    Left::Part(parts, (left / was).clamp(0.0, 1.0), round_of)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(coat: u32, x: f64, s0: f64, s1: f64) -> Piece {
        let mut p = Piece::new("finishes", "paint", "interior paint".to_string(), "2", Source::computed())
            .computed("coat", coat.to_string())
            .computed("face", "side 1");
        p.host = Some(Handle(0x10));
        p.area_sf = (s1 - s0) * 96.0 / 144.0;
        p.blocks.push(Block::new(Vec2::new(x, s0), Vec2::new(x, s1), 0.02, 0.0, 96.0));
        p
    }

    fn kept_of(p: &Piece, slot: &str, h: u64) -> Kept {
        let m = body(p);
        let (lo, hi) = box_of(&m).unwrap_or_default();
        Kept { handle: Handle(h), host: Handle(0x10), key: key_of_piece(p), slot: slot.to_string(), mesh: Some(m), lo, hi, renamed: false }
    }

    /// One piece drawn for all three coats of a face (its body round theirs) stands in for each;
    /// a coat moved off the face by hand stands in for its own coat only.
    #[test]
    fn a_kept_piece_covers_its_coat_or_the_coats_inside_it() {
        let coats: Vec<Piece> = (1..=3).map(|c| paint(c, 0.01 + 0.02 * c as f64, 0.0, 120.0)).collect();
        let mut all = paint(1, 0.04, 0.0, 120.0);
        all.blocks = vec![Block::new(Vec2::new(0.04, 0.0), Vec2::new(0.04, 120.0), 0.07, 0.0, 96.0)];
        let k = kept_of(&all, "coat=1", 0x20);
        for (i, c) in coats.iter().enumerate() {
            let claimed = (i == 0).then_some(0);
            assert!(matches!(uncovered(c, &[&k], claimed, 1.0), Left::Nothing), "coat {} inside the kept piece", i + 1);
        }
        // Coat 1 moved 0.1" off the face: coat 1 is its, coat 2 is laid.
        let mut moved = coats[0].clone();
        moved.blocks[0].a.x -= 0.1;
        moved.blocks[0].b.x -= 0.1;
        let k = kept_of(&moved, "coat=1", 0x21);
        assert!(matches!(uncovered(&coats[0], &[&k], Some(0), 1.0), Left::Nothing));
        assert!(matches!(uncovered(&coats[1], &[&k], None, 1.0), Left::Whole));
        // The like piece is the same coat, not the nearest other one.
        let cands: Vec<Cand> = coats.iter().enumerate().map(|(i, p)| (i, p, piece_box(p))).collect();
        assert_eq!(claim(&k, &cands, 1.0), Some(0));
    }

    /// A wall drawn again the other way round names its faces the other way: a kept piece named
    /// "side 2" lying on the face the new layout calls "side 1" stands in for that face's coat, and
    /// for none on the other face, a wall's thickness away.
    #[test]
    fn the_face_a_kept_piece_is_on_is_where_it_lies() {
        let near = paint(1, 0.03, 0.0, 120.0);
        let mut far = paint(1, -4.9, 0.0, 120.0);
        far.extra.retain(|(k, ..)| *k != "face");
        far = far.computed("face", "side 2");
        let mut k = kept_of(&near, "coat=1", 0x24);
        k.key.3 = "side 2".to_string();
        let cands: Vec<Cand> = [&far, &near].into_iter().enumerate().map(|(i, p)| (i, p, piece_box(p))).collect();
        assert_eq!(claim(&k, &cands, 1.0), Some(1), "the coat on the face it lies on");
        assert!(matches!(uncovered(&far, &[&k], None, 1.0), Left::Whole), "the other face is laid");
    }

    /// A face longer than the kept piece on it: only the part it doesn't cover is laid, with its
    /// share of the area; a sliver under an inch is not.
    #[test]
    fn only_the_uncovered_part_of_a_face_is_laid() {
        let new = paint(1, 0.03, 0.0, 120.0);
        let k = kept_of(&paint(1, 0.03, 0.0, 80.0), "coat=1", 0x22);
        match uncovered(&new, &[&k], Some(0), 1.0) {
            Left::Part(blocks, share, round) => {
                assert_eq!(blocks.len(), 1);
                assert!((blocks[0].a.y - 80.0).abs() < 1e-9 && (blocks[0].b.y - 120.0).abs() < 1e-9, "{blocks:?}");
                assert!((share - 40.0 / 120.0).abs() < 1e-9);
                assert_eq!(round, vec![Handle(0x22)]);
            }
            _ => panic!("the last 40\" laid"),
        }
        let k = kept_of(&paint(1, 0.03, 0.0, 119.5), "coat=1", 0x23);
        assert!(matches!(uncovered(&new, &[&k], Some(0), 1.0), Left::Nothing));
    }
}
