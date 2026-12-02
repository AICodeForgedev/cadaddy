//! Mechanical: typical-unit mechanical items, ducts and dampers.

use super::*;
use cadaddy_mepfix::key;

/// A typical room's mechanical equipment as its view draws it (view coordinates).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct MechItem {
    /// `ptac` or `exhaust_fan`.
    pub(super) kind: &'static str,
    pub(super) tag: String,
    pub(super) lo: [f64; 2],
    pub(super) hi: [f64; 2],
    /// Where the exhaust fan's duct ends (its wall cap), view coordinates.
    pub(super) cap: Option<[f64; 2]>,
    /// The exhaust fan's duct as the view draws it, fan to wall cap (view coordinates; empty:
    /// none could be followed), and its size (inches) with where that came from.
    pub(super) route: Vec<[f64; 2]>,
    pub(super) size_in: Option<(f64, &'static str)>,
    /// How it was found (`tag PTAC`, `symbol: no tag`).
    pub(super) how: String,
}

/// A straight piece of a view's linework, from…to (view coordinates).
pub(super) type ViewSeg = ([f64; 2], [f64; 2]);

/// A drawn duct's two sides: inches apart (round duct drawn in plan, 3"…14" across).
pub(super) const DUCT_WIDTH_IN: (f64, f64) = (2.5, 14.0);
/// The shortest side (inches) read as a duct's: shorter is an elbow's arc, a hatch or a letter.
pub(super) const DUCT_SIDE_MIN_IN: f64 = 3.0;
/// How far (inches, past the duct's width) a fan's duct may start from its box: a neck,
/// transition or damper drawn between the fan and the duct's straight sides.
pub(super) const DUCT_NECK_IN: f64 = 12.0;
/// How far (inches) past the last straight piece of a fan's duct its wall cap may be, where
/// the elbow and the last run to the wall are drawn as curves.
pub(super) const DUCT_LAST_RUN_IN: f64 = 36.0;
/// Most turns a fan's duct takes on its way to the wall cap.
pub(super) const DUCT_MAX_TURNS: usize = 4;
/// Most pieces a fan's duct is followed through, and the longest it may be (feet).
pub(super) const DUCT_MAX_PIECES: usize = 16;
pub(super) const DUCT_MAX_FT: f64 = 60.0;
/// Most linework sides looked at for ducts in one view (hostile drawings).
pub(super) const DUCT_MAX_SIDES: usize = 3_000;

/// One straight piece of a drawn duct: its centreline from…to and how wide it is drawn.
#[derive(Clone, Copy, Debug)]
pub(super) struct DuctPiece {
    pub(super) a: [f64; 2],
    pub(super) b: [f64; 2],
    pub(super) width: f64,
}

/// The straight pieces of duct a view draws: two parallel sides (lines, or the edges of a
/// polyline or of a closed duct outline) a duct's width apart, overlapping along their length.
/// The centreline of the overlap is the piece. Sizes in inches at `k_in` units.
pub(super) fn duct_pieces(segs: &[ViewSeg], k_in: f64) -> Vec<DuctPiece> {
    let len = |s: &ViewSeg| (s.1[0] - s.0[0]).hypot(s.1[1] - s.0[1]);
    let sides: Vec<&ViewSeg> = segs
        .iter()
        .filter(|s| s.0.iter().chain(s.1.iter()).all(|v| v.is_finite()) && len(s) >= DUCT_SIDE_MIN_IN * k_in)
        .take(DUCT_MAX_SIDES)
        .collect();
    let mut out: Vec<DuctPiece> = Vec::new();
    for (i, s) in sides.iter().enumerate() {
        let l = len(s);
        let u = [(s.1[0] - s.0[0]) / l, (s.1[1] - s.0[1]) / l];
        let n = [-u[1], u[0]];
        for t in sides.iter().skip(i + 1) {
            let lt = len(t);
            let v = [(t.1[0] - t.0[0]) / lt, (t.1[1] - t.0[1]) / lt];
            if (u[0] * v[1] - u[1] * v[0]).abs() > 0.03 {
                continue;
            }
            // How far the other side's line is from this one, and where it lies along it.
            let off = |p: [f64; 2]| (p[0] - s.0[0]) * n[0] + (p[1] - s.0[1]) * n[1];
            let along = |p: [f64; 2]| (p[0] - s.0[0]) * u[0] + (p[1] - s.0[1]) * u[1];
            let w = (off(t.0) + off(t.1)) / 2.0;
            if !(DUCT_WIDTH_IN.0 * k_in..=DUCT_WIDTH_IN.1 * k_in).contains(&w.abs()) || (off(t.0) - off(t.1)).abs() > 0.5 * k_in {
                continue;
            }
            let (t0, t1) = (along(t.0).min(along(t.1)).max(0.0), along(t.0).max(along(t.1)).min(l));
            if t1 - t0 < DUCT_SIDE_MIN_IN * k_in {
                continue;
            }
            let at = |k: f64| [s.0[0] + u[0] * k + n[0] * w / 2.0, s.0[1] + u[1] * k + n[1] * w / 2.0];
            let piece = DuctPiece { a: at(t0), b: at(t1), width: w.abs() };
            // The same side drawn twice (a line over a polyline's edge) is one piece.
            let near = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) <= 0.5 * k_in;
            if !out.iter().any(|o| (near(o.a, piece.a) && near(o.b, piece.b)) || (near(o.a, piece.b) && near(o.b, piece.a))) {
                out.push(piece);
            }
        }
    }
    out
}

/// Where two pieces' centrelines cross (`None`: parallel).
pub(super) fn centrelines_cross(p: &DuctPiece, q: &DuctPiece) -> Option<[f64; 2]> {
    let (d1, d2) = ([p.b[0] - p.a[0], p.b[1] - p.a[1]], [q.b[0] - q.a[0], q.b[1] - q.a[1]]);
    let den = d1[0] * d2[1] - d1[1] * d2[0];
    let (l1, l2) = (d1[0].hypot(d1[1]), d2[0].hypot(d2[1]));
    if l1 <= 0.0 || l2 <= 0.0 || (den / (l1 * l2)).abs() < 0.2 {
        return None;
    }
    let t = ((q.a[0] - p.a[0]) * d2[1] - (q.a[1] - p.a[1]) * d2[0]) / den;
    let x = [p.a[0] + d1[0] * t, p.a[1] + d1[1] * t];
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// The foot of `c` on a piece's centreline (extended).
pub(super) fn onto_centreline(p: &DuctPiece, c: [f64; 2]) -> [f64; 2] {
    let d = [p.b[0] - p.a[0], p.b[1] - p.a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    if l2 <= 0.0 {
        return p.a;
    }
    let t = ((c[0] - p.a[0]) * d[0] + (c[1] - p.a[1]) * d[1]) / l2;
    [p.a[0] + d[0] * t, p.a[1] + d[1] * t]
}

/// The exhaust fan's duct as its view draws it: from the fan's box (`lo`…`hi`) along the drawn
/// duct (its two sides, one width all the way; an elbow drawn as an arc is the gap between two
/// pieces) to the wall cap it ends at (`rounds`: the small circles of the views' wall caps).
/// The route (fan, each turn, the cap), how wide the duct is drawn and the cap; `None` when no
/// drawn duct leaves the fan or none reaches a cap. Sizes in inches at `k_in` units.
pub(super) fn traced_duct(
    lo: [f64; 2],
    hi: [f64; 2],
    pieces: &[DuctPiece],
    rounds: &[[f64; 2]],
    k_in: f64,
) -> Option<(Vec<[f64; 2]>, f64, [f64; 2])> {
    let dist = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let gap = |p: [f64; 2]| (lo[0] - p[0]).max(0.0).max(p[0] - hi[0]).hypot((lo[1] - p[1]).max(0.0).max(p[1] - hi[1]));
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    // The fan's own symbol (its housing, grille and the round at its middle) is no duct and no
    // cap: pieces whose middle is in its box, and rounds in it or at it, are left out.
    let in_fan = |p: &DuctPiece| gap([(p.a[0] + p.b[0]) / 2.0, (p.a[1] + p.b[1]) / 2.0]) <= k_in;
    let outside: Vec<[f64; 2]> = rounds.iter().copied().filter(|c| gap(*c) > DUCT_SIDE_MIN_IN * k_in).collect();
    let rounds = outside.as_slice();
    // Pieces that leave the fan: one end at its box (a neck or damper drawn between leaves a
    // gap), the other farther out, its centreline through the box. The most central first.
    let half = ((hi[0] - lo[0]).min(hi[1] - lo[1]) / 2.0).max(k_in);
    let off_centre = |p: &DuctPiece| {
        let d = [p.b[0] - p.a[0], p.b[1] - p.a[1]];
        let l = d[0].hypot(d[1]);
        if l > 0.0 { ((centre[0] - p.a[0]) * d[1] - (centre[1] - p.a[1]) * d[0]).abs() / l } else { f64::INFINITY }
    };
    let mut starts: Vec<(f64, f64, usize, bool)> = pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| !in_fan(p) && off_centre(p) <= half)
        .filter_map(|(i, p)| {
            let (ga, gb) = (gap(p.a), gap(p.b));
            let reach = p.width + DUCT_NECK_IN * k_in;
            if ga <= reach && dist(p.b, centre) > dist(p.a, centre) {
                Some((off_centre(p), ga, i, false))
            } else if gb <= reach && dist(p.a, centre) > dist(p.b, centre) {
                Some((off_centre(p), gb, i, true))
            } else {
                None
            }
        })
        .collect();
    starts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    for (_, _, first, flip) in starts.into_iter().take(8) {
        let Some(p0) = pieces.get(first) else { continue };
        let orient = |p: &DuctPiece, flip: bool| if flip { DuctPiece { a: p.b, b: p.a, width: p.width } } else { *p };
        let mut path = vec![orient(p0, flip)];
        let mut used = vec![first];
        let width = p0.width;
        let same_width = |w: f64| (w - width).abs() <= (0.25 * width).max(k_in);
        let mut cap = None;
        let mut feet = dist(p0.a, p0.b) / (12.0 * k_in);
        while let Some(cur) = path.last().copied() {
            // Its far end at a wall cap: the duct ends there.
            let cap_reach = cur.width + 12.0 * k_in;
            if let Some(c) =
                rounds.iter().copied().filter(|c| dist(*c, cur.b) <= cap_reach).min_by(|a, b| dist(*a, cur.b).total_cmp(&dist(*b, cur.b)))
            {
                cap = Some(c);
                break;
            }
            if path.len() >= DUCT_MAX_PIECES || feet > DUCT_MAX_FT {
                break;
            }
            // The next piece of the same duct: one end by this one's far end (across an elbow),
            // never doubling back.
            let reach = 2.0 * cur.width + 4.0 * k_in;
            let dir = [cur.b[0] - cur.a[0], cur.b[1] - cur.a[1]];
            let next = pieces
                .iter()
                .enumerate()
                .filter(|(i, q)| !used.contains(i) && same_width(q.width) && !in_fan(q))
                .filter_map(|(i, q)| {
                    let (da, db) = (dist(q.a, cur.b), dist(q.b, cur.b));
                    let q = if da <= db { *q } else { orient(q, true) };
                    let d = da.min(db);
                    let back = (q.b[0] - q.a[0]) * dir[0] + (q.b[1] - q.a[1]) * dir[1] < -0.2 * dist(q.a, q.b) * dir[0].hypot(dir[1]);
                    (d <= reach && !back && dist(q.b, cur.b) > d).then_some((d, i, q))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, i, q)) = next else {
                // No more drawn duct (an elbow and the last run to the wall drawn as curves): a cap
                // within reach of its end ends it, with a square turn into it.
                cap = rounds
                    .iter()
                    .copied()
                    .filter(|c| dist(*c, cur.b) <= DUCT_LAST_RUN_IN * k_in)
                    .min_by(|a, b| dist(*a, cur.b).total_cmp(&dist(*b, cur.b)));
                break;
            };
            feet += dist(q.a, q.b) / (12.0 * k_in);
            used.push(i);
            path.push(q);
        }
        let (Some(cap), Some(head), Some(last)) = (cap, path.first().copied(), path.last().copied()) else { continue };
        // Fan, each turn (where the centrelines cross; a jog between parallel pieces keeps both
        // ends), then the cap on the last piece's line.
        let mut route = vec![onto_centreline(&head, centre)];
        for w in path.windows(2) {
            if let [p, q] = w {
                match centrelines_cross(p, q) {
                    Some(x) => route.push(x),
                    None if dist(onto_centreline(p, q.a), q.a) > k_in => {
                        route.push(p.b);
                        route.push(q.a);
                    }
                    None => {}
                }
            }
        }
        // The cap on the duct's line ends it there; one beside the line's end takes a square turn.
        let end = onto_centreline(&last, cap);
        route.push(end);
        if dist(end, cap) > last.width + DUCT_SIDE_MIN_IN * k_in {
            route.push(cap);
        }
        route.dedup_by(|a, b| dist(*a, *b) <= 0.25 * k_in);
        // A duct runs to its cap, it doesn't wander: a few turns, and not much longer than the
        // way there square (a trace that picked up other linework is not the duct).
        let length: f64 = route.windows(2).map(|w| if let [a, b] = w { dist(*a, *b) } else { 0.0 }).sum();
        let square = route.first().map_or(0.0, |s| (cap[0] - s[0]).abs() + (cap[1] - s[1]).abs());
        if route.len() >= 2 && route.len() <= DUCT_MAX_TURNS + 2 && length <= 2.5 * square + 24.0 * k_in {
            return Some((route, width, cap));
        }
    }
    None
}

/// A round duct's size printed in a view (`4"ø`, `6" Ø`): inches.
pub(super) fn duct_size_label(v: &str) -> Option<f64> {
    let t = v.trim();
    let (n, rest) = t.split_once('"')?;
    let rest = rest.trim();
    let round = rest.chars().next().is_some_and(|c| matches!(c, 'ø' | 'Ø' | '⌀')) && rest.chars().count() == 1;
    let n: f64 = n.trim().parse().ok()?;
    (round && (3.0..=24.0).contains(&n)).then_some(n)
}

/// What [`stamp_typical_mech`] made.
#[derive(Default)]
pub(super) struct StampedMech {
    pub(super) equipment: Vec<cadaddy_walk3d::MepEquipment>,
    pub(super) runs: Vec<cadaddy_walk3d::MepRun>,
    /// Per view: what it showed and how many rooms took it.
    pub(super) report: BTreeMap<String, String>,
}

/// A PTAC's plan size (inches): long side, short side, from…to.
pub(super) const PTAC_LONG_IN: (f64, f64) = (30.0, 48.0);
pub(super) const PTAC_SHORT_IN: (f64, f64) = (8.0, 20.0);
/// An exhaust fan's square, inches a side.
pub(super) const EF_SIDE_IN: (f64, f64) = (8.0, 24.0);
/// How far from its tag (feet) an item's symbol may be.
pub(super) const MECH_TAG_REACH_FT: f64 = 10.0;
/// A wall cap: at least this many small circles (radius up to 3") within 2' of each other.
pub(super) const WALL_CAP_CIRCLES: usize = 3;
/// A PTAC's height and an exhaust fan's housing (feet) when no schedule gives them.
pub(super) const PTAC_HEIGHT_FT: f64 = 16.0 / 12.0;
pub(super) const EF_HEIGHT_FT: f64 = 10.0 / 12.0;

/// Where a typical room's unit (not its exhaust fan) laid into a room sits: where its kind is
/// mounted ([`super::schedequip::mounting`]: a PTAC on its sub-base), else on the floor; with
/// what its height is from (Q6494).
pub(super) fn stamped_unit_mount(kind: &str, ceiling_ft: f64) -> (f64, String) {
    match super::schedequip::mounting(kind, kind, ceiling_ft, Some(PTAC_HEIGHT_FT)) {
        Some(m) => (m.bottom_ft, m.basis),
        None => (0.0, "rule: on the floor, 16\" high".to_string()),
    }
}
/// A PTAC's face grille read as a return grille: a return grille this close (feet) to a PTAC.
pub(super) const PTAC_GRILLE_FT: f64 = 3.0;

/// The PTAC and the exhaust fan (with its wall cap) a typical room's mechanical view draws.
/// `labels`: the view's words (text and block attributes) and where; `shapes`: its polylines'
/// boxes (and whether closed); `circles`: centre and radius. Sizes in inches at `k_in` units.
pub(super) fn mech_items(
    labels: &[(String, [f64; 2])],
    shapes: &[([f64; 2], [f64; 2], bool)],
    circles: &[([f64; 2], f64)],
    segs: &[ViewSeg],
    k_in: f64,
) -> Vec<MechItem> {
    let mid = |lo: [f64; 2], hi: [f64; 2]| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let dist = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let sides = |lo: [f64; 2], hi: [f64; 2]| {
        let (w, h) = ((hi[0] - lo[0]) / k_in, (hi[1] - lo[1]) / k_in);
        (w.max(h), w.min(h))
    };
    let reach = MECH_TAG_REACH_FT * 12.0 * k_in;
    let mut out: Vec<MechItem> = Vec::new();
    // Its type number: digits printed by the tag (in the hexagon under the PTAC).
    let type_of = |at: [f64; 2]| {
        labels
            .iter()
            .filter(|(v, p)| (1..=2).contains(&v.len()) && v.chars().all(|c| c.is_ascii_digit()) && dist(*p, at) <= 24.0 * k_in)
            .min_by(|a, b| dist(a.1, at).total_cmp(&dist(b.1, at)))
            .map(|(v, _)| v.clone())
    };
    // The room unit's printed tag (rule data `equipment.room_unit_tags`: PTAC for kind ptac).
    let unit_tag =
        cadaddy_mepfix::wordrules::pairs("equipment.room_unit_tags").iter().find(|(_, kind)| *kind == "ptac").map(|(t, _)| *t).unwrap_or_default();
    for (v, at) in labels.iter().filter(|(v, _)| !unit_tag.is_empty() && v.trim().eq_ignore_ascii_case(unit_tag)) {
        let body = shapes
            .iter()
            .filter(|(lo, hi, _)| {
                let (l, s) = sides(*lo, *hi);
                (PTAC_LONG_IN.0..=PTAC_LONG_IN.1).contains(&l)
                    && (PTAC_SHORT_IN.0..=PTAC_SHORT_IN.1).contains(&s)
                    && dist(mid(*lo, *hi), *at) <= reach
            })
            .min_by(|a, b| dist(mid(a.0, a.1), *at).total_cmp(&dist(mid(b.0, b.1), *at)));
        let Some((lo, hi, _)) = body else { continue };
        let tag = type_of(*at).map_or_else(|| v.trim().to_ascii_uppercase(), |n| format!("{unit_tag}-{n}"));
        if !out.iter().any(|m| m.kind == "ptac" && m.lo == *lo) {
            out.push(MechItem { kind: "ptac", tag, lo: *lo, hi: *hi, cap: None, route: Vec::new(), size_in: None, how: format!("tag {unit_tag}") });
        }
    }
    let squarish = |lo: [f64; 2], hi: [f64; 2]| {
        let (l, s) = sides(lo, hi);
        (EF_SIDE_IN.0..=EF_SIDE_IN.1).contains(&l) && s >= EF_SIDE_IN.0 && l <= 1.4 * s
    };
    let is_ef = |v: &str| {
        let u = v.trim().to_ascii_uppercase();
        u == "EF"
            || u.strip_prefix("EF-")
                .or_else(|| u.strip_prefix("EF"))
                .is_some_and(|r| !r.is_empty() && r.len() <= 3 && r.chars().all(|c| c.is_ascii_alphanumeric()))
    };
    let mut fans: Vec<(MechItem, [f64; 2])> = Vec::new();
    for (v, at) in labels.iter().filter(|(v, _)| is_ef(v)) {
        if let Some((lo, hi, _)) = shapes
            .iter()
            .filter(|(lo, hi, _)| squarish(*lo, *hi) && dist(mid(*lo, *hi), *at) <= reach)
            .min_by(|a, b| dist(mid(a.0, a.1), *at).total_cmp(&dist(mid(b.0, b.1), *at)))
        {
            // One fan tagged twice (a tag and a keynote) is one fan.
            if !fans.iter().any(|(f, _)| dist(mid(f.lo, f.hi), mid(*lo, *hi)) <= 3.0 * k_in) {
                fans.push((
                    MechItem {
                        kind: "exhaust_fan",
                        tag: v.trim().to_ascii_uppercase(),
                        lo: *lo,
                        hi: *hi,
                        cap: None,
                        route: Vec::new(),
                        size_in: None,
                        how: format!("tag {}", v.trim()),
                    },
                    mid(*lo, *hi),
                ));
            }
        }
    }
    if fans.is_empty() {
        // No tag: the fan drawn as a box in a box (its housing and grille), the closed square
        // most others nest in.
        let closed: Vec<([f64; 2], [f64; 2])> = shapes.iter().filter(|(lo, hi, c)| *c && squarish(*lo, *hi)).map(|(lo, hi, _)| (*lo, *hi)).collect();
        let nested = |c: [f64; 2]| closed.iter().filter(|(lo, hi)| dist(mid(*lo, *hi), c) <= 3.0 * k_in).count();
        if let Some((lo, hi)) =
            closed.iter().filter(|(lo, hi)| nested(mid(*lo, *hi)) >= 2).max_by(|a, b| nested(mid(a.0, a.1)).cmp(&nested(mid(b.0, b.1))))
        {
            fans.push((
                MechItem {
                    kind: "exhaust_fan",
                    tag: "EF".into(),
                    lo: *lo,
                    hi: *hi,
                    cap: None,
                    route: Vec::new(),
                    size_in: None,
                    how: "symbol (box in a box), no tag".into(),
                },
                mid(*lo, *hi),
            ));
        }
    }
    // Its wall cap: the nearest cluster of small circles (the louvre drawn at the wall).
    let small: Vec<[f64; 2]> = circles.iter().filter(|(_, r)| *r > 0.0 && *r <= 3.0 * k_in).map(|(c, _)| *c).take(2_000).collect();
    let clusters: Vec<[f64; 2]> = small
        .iter()
        .filter_map(|c| {
            let near: Vec<&[f64; 2]> = small.iter().filter(|o| dist(**o, *c) <= 24.0 * k_in).collect();
            (near.len() >= WALL_CAP_CIRCLES).then(|| {
                let n = near.len() as f64;
                [near.iter().map(|p| p[0]).sum::<f64>() / n, near.iter().map(|p| p[1]).sum::<f64>() / n]
            })
        })
        .collect();
    // Its duct: followed along the view's drawn duct to the wall cap it ends at, else (nothing
    // drawn can be followed) only the cap, nearest cluster of louvre circles.
    let pieces = if fans.is_empty() { Vec::new() } else { duct_pieces(segs, k_in) };
    let sizes: Vec<(f64, [f64; 2])> = labels.iter().filter_map(|(v, p)| duct_size_label(v).map(|n| (n, *p))).collect();
    for (mut f, c) in fans {
        let in_box = |q: [f64; 2]| q[0] >= f.lo[0] && q[0] <= f.hi[0] && q[1] >= f.lo[1] && q[1] <= f.hi[1];
        f.cap = clusters.iter().copied().filter(|q| !in_box(*q) && dist(*q, c) <= 2.0 * reach).min_by(|a, b| dist(*a, c).total_cmp(&dist(*b, c)));
        if let Some((route, width, cap)) = traced_duct(f.lo, f.hi, &pieces, &small, k_in) {
            // Its size: the round size printed along it, else as wide as it is drawn.
            let by_route = |p: [f64; 2]| {
                route.windows(2).filter_map(|w| if let [a, b] = w { Some(seg_dist_xy(p, *a, *b)) } else { None }).fold(f64::INFINITY, f64::min)
            };
            let printed =
                sizes.iter().filter(|(_, p)| by_route(*p) <= 24.0 * k_in).min_by(|a, b| by_route(a.1).total_cmp(&by_route(b.1))).map(|(n, _)| *n);
            f.size_in = Some(printed.map_or(((width / k_in).round().max(1.0), "drawn width"), |n| (n, "tag")));
            f.cap = Some(cap);
            f.route = route;
        }
        out.push(f);
    }
    out
}

/// An exhaust fan's duct in its view (view coordinates), what it is and its basis: the route the
/// view draws, fan to wall cap ([`traced_duct`]), drawn; where no drawn duct can be followed but
/// the cap is found, fan to cap with one turn (the shorter leg first), inferred by trade
/// practice and said so; `None` without a cap.
pub(super) fn fan_duct_route(it: &MechItem, k_in: f64, title: &str) -> Option<(Vec<[f64; 2]>, cadaddy_walk3d::Made, String)> {
    if it.route.len() >= 2 {
        return Some((it.route.clone(), cadaddy_walk3d::Made::Drawn, String::new()));
    }
    let cap = it.cap?;
    let c = [(it.lo[0] + it.hi[0]) / 2.0, (it.lo[1] + it.hi[1]) / 2.0];
    let mut points = vec![c];
    let (dx, dy) = ((cap[0] - c[0]).abs(), (cap[1] - c[1]).abs());
    if dx > k_in && dy > k_in {
        points.push(if dx >= dy { [c[0], cap[1]] } else { [cap[0], c[1]] });
    }
    points.push(cap);
    Some((
        points,
        cadaddy_walk3d::Made::Inferred,
        format!(
            "trade practice: an exhaust fan is ducted to its wall cap; no drawn duct from the fan could be followed on {title}, so fan to cap with one turn"
        ),
    ))
}

/// How far (feet) a duct may lie from an exhaust fan's drawn duct and still be that duct.
pub(super) const FAN_DUCT_SAME_FT: f64 = 1.5;

/// The ducts already in `runs` that are an exhaust fan's drawn duct again (`fan_ducts` followed
/// fan to wall cap on its view: drawn or derived, not laid by rule): a duct run (by its system's kind) on the same level with an end
/// at the fan and every point along the fan's duct. The fan's duct carries the exhaust system
/// (where it runs to the wall cap, it is exhaust), so the repeat goes and is counted once. How
/// many went, and the systems the plans gave them (other than exhaust) with their counts.
pub(super) fn drop_fan_duct_repeats(
    runs: &mut Vec<cadaddy_walk3d::MepRun>,
    systems: &[cadaddy_walk3d::MepSystem],
    fan_ducts: &[cadaddy_walk3d::MepRun],
    upf: f64,
) -> (usize, BTreeMap<String, usize>) {
    let reach = FAN_DUCT_SAME_FT * upf;
    let is_duct = |r: &cadaddy_walk3d::MepRun| systems.iter().any(|y| y.name == r.system && y.kind == cadaddy_walk3d::MepKind::Duct);
    let along = |f: &cadaddy_walk3d::MepRun, p: [f64; 2]| {
        f.points.windows(2).filter_map(|w| if let [a, b] = w { Some(seg_dist_xy(p, *a, *b)) } else { None }).fold(f64::INFINITY, f64::min)
    };
    let traced: Vec<&cadaddy_walk3d::MepRun> = fan_ducts.iter().filter(|f| f.made != cadaddy_walk3d::Made::Inferred && f.points.len() >= 2).collect();
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    let before = runs.len();
    runs.retain(|r| {
        let repeat = is_duct(r)
            && !r.points.is_empty()
            && traced.iter().any(|f| {
                f.level == r.level
                    && f.points.first().is_some_and(|fan| {
                        [r.points.first(), r.points.last()].into_iter().flatten().any(|e| (e[0] - fan[0]).hypot(e[1] - fan[1]) <= reach)
                    })
                    && r.points.iter().all(|p| along(f, *p) <= reach)
            });
        if repeat && r.system != "EA" {
            *by.entry(r.system.clone()).or_default() += 1;
        }
        !repeat
    });
    (before - runs.len(), by)
}

/// A small round outline drawn as a closed polyline (a wall cap's louvre circle traced as one):
/// its middle and radius. Round: every vertex about as far from the middle (a short duct
/// outline with rounded ends is not), 2" to 6" across (a dot is no louvre).
pub(super) fn round_outline(vertices: &[cadaddy_geom::PolyVertex], closed: bool, k_in: f64) -> Option<([f64; 2], f64)> {
    if !closed || vertices.len() < 8 {
        return None;
    }
    let b = vertices.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, v| {
        [b[0].min(v.p.x), b[1].min(v.p.y), b[2].max(v.p.x), b[3].max(v.p.y)]
    });
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let c = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    let (r_lo, r_hi) = vertices.iter().map(|v| (v.p.x - c[0]).hypot(v.p.y - c[1])).fold((f64::INFINITY, 0.0_f64), |(a, z), r| (a.min(r), z.max(r)));
    let round = w.is_finite()
        && h.is_finite()
        && w.min(h) > 0.0
        && w.max(h) >= 2.0 * k_in
        && w.max(h) <= 6.0 * k_in
        && w.max(h) <= 1.25 * w.min(h)
        && r_hi > 0.0
        && r_lo >= 0.85 * r_hi;
    round.then_some((c, w.max(h) / 2.0))
}

/// How far `p` is from the segment `a`…`b`.
pub(super) fn seg_dist_xy(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - d[0] * t).hypot(p[1] - a[1] - d[1] * t)
}

/// The typical rooms' mechanical views (MECH ENLARGED DOUBLE QUEEN): each one's PTAC and
/// exhaust fan (with its duct to the wall cap) laid into every room of its type by its linework,
/// as the rooms' devices are. A room that already has that kind of equipment gets no second.
/// The fan sits in its room's ceiling (`ceiling_ft` of the room, else the level's).
pub(super) fn stamp_typical_mech(d: &cadaddy_doc::Drawing, sp: &cadaddy_walk3d::BuildingSpec, job: &GuidedJob) -> StampedMech {
    let mut out = StampedMech::default();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() {
        return out;
    }
    let k_in = super::perceive::units_per_inch(d);
    let upf = 12.0 * k_in;
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::closely(d, &room_boxes, ROOM_FIT_MARGIN_FT * upf, upf);
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none()).take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let mech_sheet = sh.discipline.eq_ignore_ascii_case("M");
        let views: Vec<([f64; 4], BTreeSet<String>, String)> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter_map(|v| {
                let up = v.title.to_ascii_uppercase();
                let mech = mech_sheet || cadaddy_mepfix::wordrules::words("sheets.mechanical_title_words").iter().any(|w| up.contains(w));
                let words = view_room_type(&v.title, &types, &vocabulary)?;
                mech.then_some((v.region?, words, v.title.clone()))
            })
            .collect();
        if views.is_empty() {
            continue;
        }
        // The sheet's words (text and block attributes), shapes and circles.
        let mut labels: Vec<(String, [f64; 2])> = texts.iter().map(|t| (t.value.trim().to_string(), [t.at.x, t.at.y])).collect();
        let mut shapes: Vec<([f64; 2], [f64; 2], bool)> = Vec::new();
        let mut circles: Vec<([f64; 2], f64)> = Vec::new();
        // Every straight piece of linework (a duct's sides), and small round outlines drawn as
        // polylines (a wall cap's louvre circles traced as one).
        let mut segs: Vec<ViewSeg> = Vec::new();
        for e in sub.model.iter().take(MAX_LEADER_PIECES) {
            match &e.kind {
                cadaddy_doc::EntityKind::Insert(ins) => {
                    for a in ins.attribs.iter().take(8) {
                        let v = a.text.value.trim();
                        if !v.is_empty() {
                            labels.push((v.to_string(), [a.text.insert.x, a.text.insert.y]));
                        }
                    }
                }
                cadaddy_doc::EntityKind::LwPolyline(pl) if pl.vertices.len() >= 2 => {
                    let b = pl.vertices.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, v| {
                        [b[0].min(v.p.x), b[1].min(v.p.y), b[2].max(v.p.x), b[3].max(v.p.y)]
                    });
                    if b.iter().all(|x| x.is_finite()) {
                        shapes.push(([b[0], b[1]], [b[2], b[3]], pl.closed));
                        if let Some(round) = round_outline(&pl.vertices, pl.closed, k_in) {
                            circles.push(round);
                        }
                    }
                    let mut put = |a: cadaddy_geom::Vec2, c: cadaddy_geom::Vec2| {
                        if segs.len() < MAX_LEADER_PIECES {
                            segs.push(([a.x, a.y], [c.x, c.y]));
                        }
                    };
                    // An edge with a bulge is an arc (an elbow), not a side.
                    for w in pl.vertices.windows(2) {
                        if let [a, c] = w
                            && a.bulge.abs() < 1e-9
                        {
                            put(a.p, c.p);
                        }
                    }
                    if let (true, Some(a), Some(c)) = (pl.closed && pl.vertices.len() > 2, pl.vertices.last(), pl.vertices.first())
                        && a.bulge.abs() < 1e-9
                    {
                        put(a.p, c.p);
                    }
                }
                cadaddy_doc::EntityKind::Line(l) if segs.len() < MAX_LEADER_PIECES => segs.push(([l.a.x, l.a.y], [l.b.x, l.b.y])),
                cadaddy_doc::EntityKind::Circle(c) if c.center.is_finite() && c.radius.is_finite() => {
                    circles.push(([c.center.x, c.center.y], c.radius))
                }
                _ => {}
            }
        }
        let objects = super::bspec::plan_objects(&sub);
        for (view, words, title) in &views {
            let mine = |p: [f64; 2]| inside(view, p);
            let l: Vec<(String, [f64; 2])> = labels.iter().filter(|(_, p)| mine(*p)).cloned().collect();
            let sh_v: Vec<([f64; 2], [f64; 2], bool)> = shapes.iter().filter(|(lo, hi, _)| mine(*lo) && mine(*hi)).copied().collect();
            let c_v: Vec<([f64; 2], f64)> = circles.iter().filter(|(c, _)| mine(*c)).copied().collect();
            let seg_v: Vec<ViewSeg> = segs.iter().filter(|(a, b)| mine(*a) && mine(*b)).copied().collect();
            let items = mech_items(&l, &sh_v, &c_v, &seg_v, k_in);
            if items.is_empty() {
                continue;
            }
            let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
                objects.iter().filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| inside(view, [c.x, c.y]))).copied().collect();
            let lines = super::grids::line_samples(&ents, upf);
            let mut took = 0usize;
            for (ri, (name, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == *words) {
                let Some(lv) = sp.level(level) else { continue };
                let b = bbox(outline);
                let Some((fit, _)) = rigid_room_fit(&lines, *view, b, &floor_lines, ROOM_FIT_MARGIN_FT * upf, 6.0 * k_in) else { continue };
                let room = stamped_room(name, number, ri);
                let ceiling = sp
                    .rooms
                    .iter()
                    .find(|r| r.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(number.trim())) && !number.trim().is_empty())
                    .and_then(|r| r.ceiling_ft)
                    .unwrap_or(lv.ceiling_ft);
                let has = |kind: &str| {
                    sp.mep.equipment.iter().chain(out.equipment.iter()).any(|e| {
                        e.kind == kind
                            && e.level == lv.name
                            && cadaddy_geom::point_in_polygon(
                                outline,
                                cadaddy_geom::Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0),
                            )
                    })
                };
                let had: Vec<bool> = items.iter().map(|it| has(it.kind)).collect();
                let mut any = false;
                for (it, _) in items.iter().zip(&had).filter(|(_, h)| !**h) {
                    let corners = [it.lo, [it.hi[0], it.lo[1]], it.hi, [it.lo[0], it.hi[1]]];
                    let placed: Vec<[f64; 2]> = corners.iter().filter_map(|c| place_in_room(*c, *view, b, fit)).collect();
                    if placed.len() != 4 {
                        continue;
                    }
                    let lo = [placed.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min), placed.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min)];
                    let hi = [
                        placed.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max),
                        placed.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max),
                    ];
                    let fan = it.kind == "exhaust_fan";
                    let (unit_bottom, unit_height) = stamped_unit_mount(it.kind, ceiling);
                    let mut sources = BTreeMap::new();
                    sources.insert("sheet".to_string(), sh.number.clone());
                    sources.insert("position".to_string(), format!("{} {title} laid into room {room}", super::throughwall::TYPICAL_POSITION));
                    sources.insert("outline".to_string(), it.how.clone());
                    sources.insert("height".to_string(), if fan { format!("in the room's ceiling ({ceiling:.2} ft)") } else { unit_height });
                    let mut properties = BTreeMap::new();
                    properties.insert(key::ROOM.to_string(), room.clone());
                    // No plan draws it in this room: the typical room's, laid in (Q6216).
                    properties.insert("STATUS".to_string(), "derived".to_string());
                    properties.insert("BASIS".to_string(), typical_basis(&sh.number, title, &room));
                    out.equipment.push(cadaddy_walk3d::MepEquipment {
                        tag: it.tag.clone(),
                        kind: it.kind.to_string(),
                        level: lv.name.clone(),
                        min: lo,
                        max: hi,
                        bottom_ft: if fan { ceiling } else { unit_bottom },
                        height_ft: if fan { EF_HEIGHT_FT } else { PTAC_HEIGHT_FT },
                        systems: vec![if fan { "EA".into() } else { "M-DUCT".into() }],
                        title: title.clone(),
                        properties,
                        sources,
                        confidence: 0.7,
                        ..Default::default()
                    });
                    any = true;
                    // The fan's duct, over the ceiling, to its wall cap: along the route the view
                    // draws; where no drawn duct can be followed, fan to cap with one turn (laid
                    // by rule, and said so).
                    let laid = if fan { fan_duct_route(it, k_in, title) } else { None }.and_then(|(route, made, basis)| {
                        route.iter().map(|p| place_in_room(*p, *view, b, fit)).collect::<Option<Vec<[f64; 2]>>>().map(|points| (points, made, basis))
                    });
                    if let Some((points, made, basis)) = laid {
                        let bottoms = vec![ceiling + 0.25; points.len().saturating_sub(1)];
                        let (size, size_source) = it.size_in.unwrap_or((4.0, "rule"));
                        if let Ok(mut run) = serde_json::from_value::<cadaddy_walk3d::MepRun>(json!({
                            key::SYSTEM: "EA", key::LEVEL: lv.name, "points": points, "size_in": [size, 0.0], "bottoms_ft": bottoms,
                            "height_source": "typical room view: over the ceiling", "size_source": size_source, "source_sheet": sh.number,
                        })) {
                            // Followed on the view: copied from the typical room's drawing
                            // (derived, Q6216); laid fan to cap where nothing could be followed
                            // (inferred, its rule said).
                            let from = typical_basis(&sh.number, title, &room);
                            let (made, basis) = if made.is_drawn() {
                                (
                                    cadaddy_walk3d::Made::Derived,
                                    format!("{from}; the duct as the view draws it, followed from the fan to its wall cap"),
                                )
                            } else {
                                (made, format!("{from}; {basis}"))
                            };
                            super::provenance::set_run(&mut run, made, basis);
                            out.runs.push(run);
                        }
                    }
                }
                took += usize::from(any);
                if out.equipment.len() >= MAX_STAMPED {
                    return out;
                }
            }
            let what: Vec<String> = items.iter().map(|i| format!("{} ({})", i.tag, i.how)).collect();
            out.report.insert(format!("{} {title}", sh.number), format!("{} into {took} rooms", what.join(", ")));
        }
    }
    out
}

/// The equipment the set's mechanical and plumbing schedules list (on their schedule sheets and
/// beside their plans) and its mechanical and plumbing plans of the levels tag, not built yet
/// ([`super::schedequip::read`]), on its sheets' places in the drawing.
pub(super) fn scheduled_equipment(
    s: &Session,
    job: &GuidedJob,
    sp: &cadaddy_walk3d::BuildingSpec,
    schedules: &[(String, cadaddy_doc::Drawing)],
) -> Result<super::schedequip::Read> {
    // Each discipline's plans up to the cap (the plumbing ones never crowd out the mechanical).
    let all = job_sheet_refs(job);
    let of = |d: &'static str| all.iter().filter(move |r| r.discipline.eq_ignore_ascii_case(d) && r.builds()).take(MAX_STAMP_SHEETS).cloned();
    let refs: Vec<super::printmep::SheetRef> = of("M").chain(of("P")).collect();
    if refs.is_empty() {
        return Ok(super::schedequip::Read::default());
    }
    let d = s.doc()?;
    // The mechanical and plumbing plans of no level yet: their schedules are read (a plan prints
    // its set's schedules beside it, Q6702), their tags place nothing.
    let unlevelled: Vec<(String, cadaddy_doc::Drawing)> = all
        .iter()
        .filter(|r| (r.discipline.eq_ignore_ascii_case("M") || r.discipline.eq_ignore_ascii_case("P")) && r.is_plan() && !r.builds())
        .take(MAX_STAMP_SHEETS)
        .map(|r| (r.number.clone(), super::printmep::sheet_drawing(d, r)))
        .collect();
    let pages: Vec<(&str, &cadaddy_doc::Drawing)> = schedules.iter().chain(unlevelled.iter()).map(|(n, page)| (n.as_str(), page)).collect();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let subs: Vec<(cadaddy_doc::Drawing, f64)> = refs
        .iter()
        .map(|r| {
            let sub = super::printmep::sheet_drawing(d, r);
            let su = super::printmep::paper_units_per_foot(&sub, r).unwrap_or(upf);
            (sub, su)
        })
        .collect();
    let plans: Vec<super::schedequip::PlanIn> =
        refs.iter().zip(&subs).map(|(sheet, (drawing, su))| super::schedequip::PlanIn { sheet, drawing, sheet_upf: *su, upf }).collect();
    Ok(super::schedequip::read(&pages, &plans, &sp.mep.equipment, &sp.levels))
}

/// The devices read off a mechanical plan whose mark names its equipment (a fan's `EF`): that
/// equipment, built from the mechanical plans, not an electrical device beside it (the electrical
/// plan's mark of the same fan is its connection). How many went.
pub(super) fn drop_equipment_marks(devices: &mut Vec<super::readers::ReadDevice>) -> usize {
    let before = devices.len();
    devices.retain(|dv| {
        !(cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(&dv.sheet)).eq_ignore_ascii_case("M") && equipment_tag_kind(&dv.tag).is_some())
    });
    before - devices.len()
}

/// The mechanical equipment kind a device's tag names (`EF`, `PTAC`), if it names one.
pub(super) fn equipment_tag_kind(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().to_ascii_uppercase();
    cadaddy_mepfix::wordrules::pairs("equipment.room_unit_tags")
        .iter()
        .find(|(t, _)| tag == *t || tag.strip_prefix(t).is_some_and(|r| r.starts_with('-')))
        .map(|(_, kind)| *kind)
}

/// Each stamped device whose tag names mechanical equipment (`EF`, `PTAC`) moved to that
/// equipment in its room: an exhaust fan's connection in the ceiling at the fan, a PTAC's at the
/// unit (its printed height kept, else a foot up). A receptacle its keynote makes a unit's
/// ([`super::keynotes::equipment_receptacle`]) is that unit's connection: it names the unit, and
/// where the note puts it under the unit it goes under it, at the height that gives
/// ([`under_unit_height_in`]). How many moved.
pub(super) fn connect_to_equipment(equipment: &[cadaddy_walk3d::MepEquipment], devices: &mut [super::readers::ReadDevice], reach: f64) -> usize {
    let mut moved = 0usize;
    // Drawing units per foot (`reach` is [`CONNECT_REACH_FT`] of them).
    let upf = reach / CONNECT_REACH_FT;
    let centre = |e: &cadaddy_walk3d::MepEquipment| [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
    for dv in devices.iter_mut() {
        // A tag naming the equipment, or a receptacle its keynote makes the equipment's.
        let keyed = super::keynotes::equipment_receptacle(&dv.keynote);
        let Some(kind) = keyed.as_ref().map(|r| r.kind.clone()).or_else(|| equipment_tag_kind(&dv.tag).map(str::to_string)) else { continue };
        let kind = kind.as_str();
        // Its room's, else (a tag on the overall plan, in no room yet) the nearest within reach.
        // (A device read off its sheet may still carry the sheet's level code: `3` is Level 3.)
        let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
        let same_level = |l: &str| l == dv.level || (!digits(l).is_empty() && digits(l) == digits(&dv.level));
        let same = |e: &&cadaddy_walk3d::MepEquipment| e.kind == kind && same_level(&e.level);
        let d2 = |e: &cadaddy_walk3d::MepEquipment| {
            let c = centre(e);
            (c[0] - dv.at[0]).hypot(c[1] - dv.at[1])
        };
        let found = if dv.room.is_empty() {
            equipment.iter().filter(same).filter(|e| d2(e) <= reach).min_by(|a, b| d2(a).total_cmp(&d2(b)))
        } else {
            equipment.iter().filter(same).find(|e| e.properties.get(key::ROOM).is_some_and(|r| *r == dv.room))
        };
        let Some(e) = found else { continue };
        let sheet = e.sources.get("sheet").cloned().unwrap_or_default();
        // A receptacle its keynote makes the unit's: its connection where the note puts it.
        if let Some(r) = keyed.as_ref() {
            let (x0, x1) = (e.min[0].min(e.max[0]), e.min[0].max(e.max[0]));
            let (y0, y1) = (e.min[1].min(e.max[1]), e.min[1].max(e.max[1]));
            let drawn = dv.at;
            let under = [drawn[0].clamp(x0, x1), drawn[1].clamp(y0, y1)];
            let moved_by = (under[0] - drawn[0]).hypot(under[1] - drawn[1]);
            // Drawn farther off than the unit is long: its plan's view and the unit's lie apart
            // there, and which is right is no rule's to say. Left as drawn (asked on the element).
            if moved_by > (x1 - x0).max(y1 - y0) {
                continue;
            }
            dv.equipment.clone_from(&e.tag);
            if r.under_unit {
                // Under the unit: its drawn spot when that is under it, else the nearest point
                // under it (where it was drawn is kept in the note).
                dv.at = under;
                let (h, basis) = under_unit_height_in(r, e);
                dv.aff_in = Some(h);
                dv.aff_note = format!("{} ({basis}; {} {sheet})", dv.keynote, e.tag);
                if moved_by > 0.0 {
                    let ft = if upf > 0.0 { moved_by / upf } else { moved_by };
                    dv.aff_note.push_str(&format!(
                        "; set under the unit {ft:.1} ft from where its plan's view puts it ({:.1}, {:.1})",
                        drawn[0] / upf.max(1e-9),
                        drawn[1] / upf.max(1e-9)
                    ));
                }
            }
            moved += 1;
            continue;
        }
        dv.at = centre(e);
        if kind == "exhaust_fan" {
            dv.aff_in = Some(e.bottom_ft * 12.0);
            dv.aff_note = format!("connection to {} in the room's ceiling ({sheet})", e.tag);
        } else if dv.aff_in.is_none() {
            dv.aff_in = Some(PTAC_CONNECTION_IN);
            dv.aff_note = format!("connection at {} ({sheet})", e.tag);
        }
        moved += 1;
    }
    moved
}

/// A receptacle's middle (inches over the floor) where its keynote puts it under its unit, and
/// why: in the unit's sub-base (the rules' sub-base height, the unit set on it: half way up it),
/// else half way under a unit that stands that high already.
pub(super) fn under_unit_height_in(r: &super::keynotes::EquipmentReceptacle, e: &cadaddy_walk3d::MepEquipment) -> (f64, String) {
    let rules = super::keynotes::receptacle_rules();
    let base = if rules.sub_base_in.is_finite() && rules.sub_base_in > 0.0 { rules.sub_base_in } else { SUB_BASE_IN };
    let bottom = if e.bottom_ft.is_finite() { (e.bottom_ft * 12.0).max(0.0) } else { 0.0 };
    if !r.sub_base && bottom >= base {
        return (bottom / 2.0, format!("half way under the unit, its bottom {bottom:.1} in over the floor"));
    }
    let seat = bottom.max(base);
    (seat - base / 2.0, format!("in the unit's {base} in sub-base, the unit on it ({})", rules.sub_base_source))
}

/// A unit's sub-base height (inches) when the rules data gives none.
pub(super) const SUB_BASE_IN: f64 = 4.0;

/// Each unit (PTAC) whose receptacle its keynote puts under it in its sub-base (or under a
/// unit standing on the floor: something carries it), set on that sub-base: its bottom the
/// sub-base's height, said so with the keynote. How many.
pub(super) fn seat_on_sub_bases<'a>(
    equipment: &mut [cadaddy_walk3d::MepEquipment],
    devices: impl Iterator<Item = &'a super::readers::ReadDevice>,
) -> usize {
    let rules = super::keynotes::receptacle_rules();
    let base_in = if rules.sub_base_in.is_finite() && rules.sub_base_in > 0.0 { rules.sub_base_in } else { SUB_BASE_IN };
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut n = 0usize;
    for dv in devices.take(MAX_STAMPED * 4) {
        if dv.equipment.is_empty() {
            continue;
        }
        if super::keynotes::equipment_receptacle(&dv.keynote).is_none_or(|r| !r.under_unit) {
            continue;
        }
        // Its unit: of the tag it names, on its level, the one whose footprint is nearest it.
        let gap = |e: &cadaddy_walk3d::MepEquipment| {
            let (x0, x1) = (e.min[0].min(e.max[0]), e.min[0].max(e.max[0]));
            let (y0, y1) = (e.min[1].min(e.max[1]), e.min[1].max(e.max[1]));
            (dv.at[0] - dv.at[0].clamp(x0, x1)).hypot(dv.at[1] - dv.at[1].clamp(y0, y1))
        };
        let level = |e: &cadaddy_walk3d::MepEquipment| e.level == dv.level || (!digits(&e.level).is_empty() && digits(&e.level) == digits(&dv.level));
        let Some(e) = equipment
            .iter_mut()
            .filter(|e| level(e) && e.tag == dv.equipment && (e.properties.get(key::ROOM).is_none_or(|r| dv.room.is_empty() || *r == dv.room)))
            .map(|e| (gap(e), e))
            .filter(|(g, e)| *g <= (e.max[0] - e.min[0]).abs().max((e.max[1] - e.min[1]).abs()))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e)| e)
        else {
            continue;
        };
        // Seated already, or raised higher by something else: left. At its sub-base by the
        // mounting rule only (M-EQUIP-MOUNT): the keynote is the documents' word for it.
        let bottom_in = if e.bottom_ft.is_finite() { e.bottom_ft * 12.0 } else { 0.0 };
        let by_rule = e.sources.get("height").is_some_and(|h| h.starts_with(super::schedequip::MOUNT_RULE));
        if bottom_in >= base_in && !(by_rule && bottom_in <= base_in + 1e-6) {
            continue;
        }
        e.bottom_ft = base_in / 12.0;
        e.sources.insert(
            "height".to_string(),
            format!("on its {base_in} in electrical sub-base ({}), its receptacle there by {}", rules.sub_base_source, dv.keynote),
        );
        n += 1;
    }
    n
}

/// A sheet kind that is a plan (a floor plan or an enlarged one), for the dampers step.
fn damper_plan_kind(k: &str) -> bool {
    matches!(k, "plan" | "enlarged_plan")
}

/// A damper's size as its label prints it: width by height, or a round one's diameter.
fn damper_size_label(s: [f64; 2]) -> String {
    let ft_in = |v: f64| {
        let t = format!("{v:.1}");
        t.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    if s[1] > 0.0 { format!("{}x{}", ft_in(s[0]), ft_in(s[1])) } else { format!("{}\u{d8}", ft_in(s[0])) }
}

/// What the dampers step's parts hand one another (Q6212): the spec they build into, the dampers
/// read and placed, the ducts and walls, the circuits, for the checks, the findings and the result.
#[derive(Default)]
struct Dampers {
    /// The building spec the dampers go into.
    sp: cadaddy_walk3d::BuildingSpec,
    /// Drawing units per foot.
    upf: f64,
    /// The legend rows read, for the result.
    legend_read: Vec<Value>,
    /// The sheets read, for the result.
    sheets_read: Vec<Value>,
    /// The sheets whose legends were read.
    legend_sheets: Vec<String>,
    /// Marks read that are no damper, by why.
    not_dampers: BTreeMap<String, (usize, String)>,
    /// The dampers found on the sheets.
    found: Vec<super::dampers::Found>,
    /// Sheets no registration places, by dampers.
    unregistered: BTreeMap<String, usize>,
    /// The dampers keynotes give.
    keynote_dampers: Vec<Value>,
    /// Dampers read, by sheet.
    read_on: BTreeMap<String, usize>,
    /// The codes each sheet cites.
    codes_by_sheet: Vec<Value>,
    /// The ducts the dampers sit on.
    ducts: Vec<super::dampers::Duct>,
    /// The walls the dampers sit in.
    walls: Vec<super::dampers::Wall>,
    /// Damper tags read.
    tags_read: usize,
    /// The dampers placed.
    placed: Vec<super::dampers::Placed>,
    /// The dampers not placed, with why.
    unplaced: Vec<(super::dampers::Found, String)>,
    /// Every crossing of a duct and a rated wall.
    all_crossings: Vec<super::dampers::Crossing>,
    /// The wall type tags read.
    wall_tags: Vec<super::dampers::WallTypeTag>,
    /// The rated walls along the ducts.
    wall_model: Vec<(usize, super::dampers::WallModelFinding)>,
    /// The electrical notes naming the dampers' circuits.
    circuit_notes: Vec<super::dampers::CircuitNote>,
    /// The panel schedules' circuits that name dampers.
    schedule_circuits: Vec<super::dampers::ScheduleCircuit>,
    /// Where each panel is.
    panel_places: Vec<super::dampers::PanelPlace>,
    /// The fire alarm actions on the dampers.
    fa: Vec<super::dampers::FaAction>,
    /// Whose work the dampers are.
    scope: &'static str,
    /// Equipment new to the spec.
    new_equipment: BTreeSet<String>,
    /// The runs made.
    runs: Vec<cadaddy_walk3d::MepRun>,
    /// The dampers listed for the result.
    listed: Vec<Value>,
    /// Dampers with no power, by why.
    unpowered: BTreeMap<String, Vec<String>>,
    /// Dampers tied to a circuit.
    tied: BTreeMap<(String, String), (Vec<String>, String)>,
    /// Tied dampers' choices.
    chose_tied: BTreeMap<(String, String, String), Vec<String>>,
    /// The boxes on each circuit.
    on_circuit: BTreeMap<(String, String, String), Vec<(String, cadaddy_geom::Vec2, f64)>>,
    /// Boxes made.
    boxes: usize,
    /// Fire alarm control modules.
    control_modules: u32,
    /// Fire alarm monitor modules.
    monitor_modules: u32,
    /// Conduit laid, in feet.
    conduit_ft: f64,
    /// The circuits' home runs.
    home_runs: Vec<String>,
    /// The code checks' findings.
    code_findings: Vec<Value>,
    /// Runs made.
    n_runs: usize,
    /// RFIs added.
    rfis_added: Vec<String>,
}

pub(super) fn dampers_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    result: &mut Value,
) -> crate::Result<()> {
    use super::dampers::{self};

    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let r = dampers::rules();
    let started = web_time::Instant::now();
    let mut st = Dampers { sp, ..Default::default() };
    dampers_read(s, job, pages, place, r, &mut st)?;
    dampers_onto_walls(s, job, r, &mut st)?;
    dampers_built(s, job, pages, result, r, &mut st)?;
    dampers_circuits_and_checks(s, job, r, &mut st)?;
    dampers_findings(s, job, result, r, started, &mut st)?;
    Ok(())
}

/// The mechanical sheets' legends and each sheet's dampers read (by its symbols, tags and
/// keynotes) (a step of [`dampers_step`]).
fn dampers_read(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    r: &'static super::dampers::Rules,
    st: &mut Dampers,
) -> Result<()> {
    use super::dampers::{self, Found};
    use cadaddy_geom::Vec2;
    use cadaddy_mepfix::sheet_facts::TextItem;
    let Dampers {
        sp, upf, legend_read, sheets_read, legend_sheets, not_dampers, found, unregistered, keynote_dampers, read_on, codes_by_sheet, ..
    } = st;
    // A build run again: this step's own elements of the last run go first.
    let mine = |k: &str| k.ends_with("_damper") || k == r.power.device || k == r.fire_alarm.control || k == r.fire_alarm.monitor;
    sp.mep.equipment.retain(|e| {
        let inferred = e.properties.get("STATUS").is_some_and(|v| v.eq_ignore_ascii_case("inferred"));
        !(mine(&e.kind)
            && (e.properties.contains_key("TAG_SHEET") || e.properties.contains_key("FEEDS") || e.properties.contains_key("FOR") || inferred))
    });
    sp.mep.runs.retain(|r| !r.id.starts_with(dampers::RUN_PREFIX));
    sp.mep.devices.retain(|d| d.kind != "damper_power");
    *upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let is_plan = damper_plan_kind;
    let refs: Vec<super::printmep::SheetRef> = job_sheet_refs(job)
        .into_iter()
        .filter(|r| r.discipline.eq_ignore_ascii_case("M") && is_plan(&r.kind) && super::printmep::building_level(&r.level))
        .collect();
    // Each mechanical plan's texts, straight pieces and circles (sheet units).
    struct Sheet {
        r: super::printmep::SheetRef,
        texts: Vec<TextItem>,
        /// The texts' origins: the sheet's own texts first, then its symbols' texts, then the
        /// attributes (`[own, own + blocks]`).
        own: usize,
        blocks: usize,
        segs: Vec<(Vec2, Vec2)>,
        rounds: Vec<(Vec2, f64)>,
    }
    let sheets: Vec<Sheet> = {
        let d = s.doc()?;
        // The attributes of the symbols the job's device reading made (inserted after the
        // import, so outside each sheet's own objects): a tag read as a symbol's attribute.
        let attribs = attribute_texts(d);
        refs.into_iter()
            .take(MAX_LEGEND_SHEETS)
            .map(|r| {
                let sub = super::printmep::sheet_drawing(d, &r);
                let mut texts = cadaddy_mepfix::sheet_facts::texts(&sub);
                let own = texts.len();
                // A tag the import made a symbol (a repeated drawing of the page) is a block's text.
                texts.extend(block_texts(&sub));
                let blocks = texts.len() - own;
                let [x0, y0, x1, y1] = r.view.unwrap_or(r.rect);
                let inside = |p: Vec2| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1);
                for a in attribs.iter().filter(|a| inside(a.at)) {
                    if !texts.iter().any(|t| t.value == a.value && (t.at - a.at).len() < 0.1 * a.height) {
                        texts.push(a.clone());
                    }
                }
                let segs = super::keynotes::sheet_segments(&sub, r.view.unwrap_or(r.rect));
                let rounds = sub
                    .model
                    .iter()
                    .filter_map(|e| match &e.kind {
                        cadaddy_doc::EntityKind::Circle(c) => Some((c.center.xy(), c.radius)),
                        _ => None,
                    })
                    .take(200_000)
                    .collect();
                Sheet { r, texts, own, blocks, segs, rounds }
            })
            .collect()
    };
    // The legends: each plan's own (taken first by [`dampers::meaning_in`]), then the mechanical
    // legend sheets', the other mechanical plans', then the electrical sheets' (a set printing the
    // mechanical abbreviations on an electrical sheet).
    let mut rows: Vec<dampers::LegendEntry> = Vec::new();
    let m_legends = non_plan_pages(job, "M");
    for (number, sub) in &m_legends {
        rows.extend(dampers::legend(&cadaddy_mepfix::sheet_facts::texts(sub), number));
    }
    for sh in &sheets {
        rows.extend(dampers::legend(&sh.texts, &sh.r.number));
    }
    for (number, sub) in pages {
        rows.extend(dampers::legend(&cadaddy_mepfix::sheet_facts::texts(sub), number));
    }
    rows.truncate(20_000);
    *legend_read = rows
        .iter()
        .filter(|e| dampers::kind_of_words(&e.meaning).is_some() || dampers::rules().codes.iter().any(|c| c.code.eq_ignore_ascii_case(&e.code)))
        .take(100)
        .map(|e| json!({"sheet": e.sheet, "code": e.code, "meaning": e.meaning}))
        .collect();
    *sheets_read =
        sheets.iter().map(|sh| json!({"sheet": sh.r.number, key::KIND: sh.r.kind, key::LEVEL: sh.r.level, "texts": sh.texts.len()})).collect();
    *legend_sheets = m_legends.iter().map(|(n, _)| n.clone()).collect();
    *not_dampers = BTreeMap::new();
    // The tags, onto their levels' plans.
    *found = Vec::new();
    *unregistered = BTreeMap::new();
    *keynote_dampers = Vec::new();
    *read_on = BTreeMap::new();
    *codes_by_sheet = Vec::new();
    for sh in &sheets {
        let known = |c: &str| dampers::meaning_in(c, &sh.r.number, &rows, &sp.mep.air_device_schedule).is_some();
        let tags = dampers::tags(&sh.texts, &sh.segs, &sh.rounds, &rows, &known);
        let mut codes: BTreeMap<String, usize> = BTreeMap::new();
        for tg in &tags {
            *codes.entry(tg.code.clone()).or_default() += 1;
        }
        codes_by_sheet.push(json!({"sheet": sh.r.number, key::LEVEL: sh.r.level, "view": sh.r.view, "codes": codes}));
        if tags.is_empty() {
            continue;
        }
        // The sheet's keynotes, and where their numbers are tagged.
        let lists = super::keynotes::lists(&sh.texts);
        let mut ktags: Vec<(String, String, Vec2)> = Vec::new();
        for list in &lists {
            let me = super::keynotes::subject(list);
            let others: Vec<String> = lists.iter().map(super::keynotes::subject).filter(|w| *w != me && !w.is_empty()).collect();
            let rounds: Vec<(Vec2, f64)> = sh.rounds.clone();
            for (num, at) in super::keynotes::tags(&sh.texts, &sh.segs, &[], &rounds, &others, list) {
                let text = list.notes.iter().find(|n| n.number == num).map(|n| n.text.clone()).unwrap_or_default();
                ktags.push((num, text, Vec2::new(at[0], at[1])));
            }
            for n in list.notes.iter().filter(|n| dampers::kind_of_words(&n.text).is_some()) {
                keynote_dampers
                    .push(json!({"sheet": sh.r.number, "number": n.number, "text": n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>(),
                    key::KIND: dampers::kind_of_words(&n.text).map(|k| k.kind.clone())}));
            }
        }
        let mut levels = vec![sh.r.level.clone()];
        for l in &sh.r.levels {
            if !levels.iter().any(|x| x.eq_ignore_ascii_case(l)) {
                levels.push(l.clone());
            }
        }
        for tag in tags {
            let Some(m) = dampers::meaning_in(&tag.code, &sh.r.number, &rows, &sp.mep.air_device_schedule) else { continue };
            let Some(kind) = m.kind else {
                let e = not_dampers.entry(tag.code.clone()).or_insert((0, m.source.clone()));
                e.0 += 1;
                continue;
            };
            *read_on.entry(sh.r.number.clone()).or_default() += 1;
            let keynote = ktags
                .iter()
                .filter(|(_, _, at)| (*at - tag.at).len() < 6.0 * tag.height)
                .min_by(|a, b| (a.2 - tag.at).len().total_cmp(&(b.2 - tag.at).len()))
                .map(|(n, t, _)| (n.clone(), t.clone()));
            for code in &levels {
                let level = super::printmep::level_name(code);
                let sim = place.and_then(|p| p([tag.at.x, tag.at.y], &level));
                let Some(sim) = sim else {
                    *unregistered.entry(format!("{} on {level}", sh.r.number)).or_default() += 1;
                    continue;
                };
                let map = |p: Vec2| {
                    let q = sim.apply([p.x, p.y]);
                    Vec2::new(q[0], q[1])
                };
                // The level whose plan it lands on (an enlarged sheet's views may be of several
                // levels), else the sheet's.
                let on = map(tag.at);
                let by_region = sp.levels.iter().find(|l| {
                    l.region.is_some_and(|g| on.x >= g[0].min(g[2]) && on.x <= g[0].max(g[2]) && on.y >= g[1].min(g[3]) && on.y <= g[1].max(g[3]))
                });
                found.push(Found {
                    sheet: sh.r.number.clone(),
                    enlarged: sh.r.kind == "enlarged_plan" || sim.scale() < 0.8,
                    level: by_region
                        .or_else(|| sp.levels.iter().find(|l| same_level_name(&l.name, &level)))
                        .map_or(level.clone(), |l| l.name.clone()),
                    code: tag.code.clone(),
                    number: tag.number.clone(),
                    kind: kind.kind.clone(),
                    kind_source: m.source.clone(),
                    at: map(tag.points_to.unwrap_or(tag.at)),
                    tag_at: map(tag.at),
                    enclosed: tag.enclosed,
                    keynote: keynote.clone(),
                    read_as: if tag.text < sh.own {
                        "text"
                    } else if tag.text < sh.own + sh.blocks {
                        "block text"
                    } else {
                        "attribute"
                    }
                    .into(),
                });
            }
        }
    }
    Ok(())
}

/// The ducts and walls, the dampers placed on them, the wall type tags, the rated walls along the
/// ducts (a step of [`dampers_step`]).
fn dampers_onto_walls(s: &mut Session, job: &mut GuidedJob, r: &'static super::dampers::Rules, st: &mut Dampers) -> Result<()> {
    use super::dampers::{self, Duct, Found, Wall};
    use cadaddy_geom::Vec2;

    let Dampers { sp, upf, not_dampers, found, ducts, walls, tags_read, placed, unplaced, all_crossings, wall_tags, wall_model, .. } = st;
    let upf = *upf;
    let duct_systems: BTreeSet<String> = sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Duct).map(|y| y.name.clone()).collect();
    // The drawn ducts first: a tagged damper is set only in a duct a plan draws, never in one the
    // build filled in (Q6216); the code's check walks them all.
    let mut by_made: Vec<(usize, &cadaddy_walk3d::MepRun)> = sp.mep.runs.iter().enumerate().collect();
    by_made.sort_by_key(|(_, r)| !super::provenance::made_of_run(r).is_drawn());
    let n_drawn = by_made
        .iter()
        .filter(|(_, r)| {
            duct_systems.contains(&r.system) && r.points.len() >= 2 && r.top_ft.is_none() && super::provenance::made_of_run(r).is_drawn()
        })
        .count();
    *ducts = by_made
        .into_iter()
        .filter(|(_, r)| duct_systems.contains(&r.system) && r.points.len() >= 2 && r.top_ft.is_none())
        .map(|(i, r)| Duct {
            run: i,
            level: r.level.clone(),
            points: r.points.iter().map(|p| Vec2::new(p[0], p[1])).collect(),
            size_in: r.size_in,
            bottoms_ft: r.bottoms_ft.clone(),
            system: r.system.clone(),
            sheet: r.source_sheet.clone(),
        })
        .collect();
    // The wall types' fire ratings, with where each came from.
    let rating_of = |name: &str| {
        sp.wall_types.iter().find(|w| w.name.eq_ignore_ascii_case(name)).and_then(|w| w.assembly.as_ref()).and_then(|a| {
            let r = a.fire_rating.clone().filter(|r| !r.trim().is_empty() && !r.trim().eq_ignore_ascii_case("none") && !r.trim().starts_with('0'))?;
            Some((r, if a.source.is_empty() { format!("wall type {name}'s assembly") } else { a.source.clone() }))
        })
    };
    // The built walls on their levels' plans, with their types' ratings.
    *walls = {
        let d = s.doc()?;
        d.model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall"))
            .filter_map(|e| {
                let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
                let level = super::bspec::made_level(e)?;
                let off = super::bspec::stacked_by(e);
                let hull = super::mep::hull(&m.vertices.iter().take(10_000).map(|v| v.xy() - off).collect::<Vec<_>>());
                let elev = sp.level(&level).map_or(0.0, |l| l.elevation_ft);
                let top = m.vertices.iter().take(10_000).map(|v| v.z).fold(f64::NEG_INFINITY, f64::max) / upf - elev;
                let wall_type = super::bimlook::made_tag(e, "type").unwrap_or_default().to_string();
                let (rating, rating_source) = match rating_of(&wall_type) {
                    Some((r, src)) => (Some(r), src),
                    None => (None, String::new()),
                };
                (hull.len() >= 3).then_some(Wall { level, hull, top_ft: top.is_finite().then_some(top), wall_type, rating, rating_source })
            })
            .take(100_000)
            .collect()
    };
    *tags_read = found.len();
    (*placed, *unplaced) = dampers::place(std::mem::take(found), ducts.get(..n_drawn).unwrap_or(ducts), walls, upf);
    // A code the trades also mark air devices with (`SD`), read by the rules data alone: a damper
    // only in a duct at a rated wall; elsewhere the air device the plans tag (Q6698).
    {
        let why = format!("{} ({})", "rules data: an air device's letters too, and not in a duct at a rated wall", r.air_device_codes_source);
        let mut not_here = |f: &Found| {
            let e = not_dampers.entry(f.code.clone()).or_insert((0, why.clone()));
            e.0 += 1;
        };
        placed.retain(|p| {
            let keep = !dampers::air_device_code_by_rule(&p.found) || p.wall.and_then(|w| walls.get(w)).is_some_and(|w| w.rating.is_some());
            if !keep {
                not_here(&p.found);
            }
            keep
        });
        unplaced.retain(|(f, _)| {
            let keep = !dampers::air_device_code_by_rule(f);
            if !keep {
                not_here(f);
            }
            keep
        });
    }
    *all_crossings = dampers::crossings(ducts, walls);
    // A rated damper with no wall in reach: the rated wall along its duct, else the architectural
    // plans' rated wall type tag there that the model has without its rating (or not at all).
    let lonely = placed.iter().any(|p| p.wall.is_none() && dampers::kind_rule(&p.found.kind).is_some_and(|k| k.rated));
    *wall_tags = if lonely {
        let d = s.doc()?;
        let marks: BTreeSet<String> = sp.wall_types.iter().map(|w| w.name.to_ascii_uppercase()).collect();
        let texts = cadaddy_mepfix::sheet_facts::texts(d);
        let inside = |r: &[f64; 4], p: Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
        let mut out: Vec<dampers::WallTypeTag> = Vec::new();
        let tag = |level: &str, mark: &str, at: Vec2, sheet: String| {
            let (rating, rating_source) = match rating_of(mark) {
                Some((r, src)) => (Some(r), src),
                None => (None, String::new()),
            };
            dampers::WallTypeTag { level: level.to_string(), mark: mark.to_string(), at, rating, rating_source, sheet }
        };
        let stamped = if marks.is_empty() { BTreeMap::new() } else { typical_wall_tags(d, job, &marks, &|_| true) };
        let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
        for l in sp.levels.iter().filter(|l| l.sheet.is_none() && !marks.is_empty()) {
            let Some(region) = l.region else { continue };
            let sheet = job
                .sheet_regions
                .iter()
                .find(|g| g.kind == "plan" && g.rect.iter().zip(region).all(|(a, b)| (a - b).abs() < 1e-6 * upf.max(1.0)))
                .map_or_else(|| format!("{} plan", l.name), |g| g.number.clone());
            for t in texts.iter().filter(|t| inside(&region, t.at)) {
                let v = t.value.trim().to_ascii_uppercase();
                if marks.contains(&v) && out.len() < 100_000 {
                    out.push(tag(&l.name, &v, t.at, sheet.clone()));
                }
            }
            for (mark, at, view, _) in stamped.get(&digits(&l.name)).into_iter().flatten() {
                if out.len() < 100_000 {
                    out.push(tag(&l.name, mark, *at, format!("{view} (a typical room plan's tag, stamped into each room of its type)")));
                }
            }
        }
        out.retain(|t| t.rating.is_some());
        out
    } else {
        Vec::new()
    };
    *wall_model = dampers::walls_along_ducts(placed, ducts, walls, all_crossings, wall_tags, upf);
    Ok(())
}

/// The rooms, the circuits the notes and schedules give, the panels' places, and each damper built
/// (a step of [`dampers_step`]).
fn dampers_built(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    result: &mut Value,
    r: &'static super::dampers::Rules,
    st: &mut Dampers,
) -> Result<()> {
    use super::dampers::{self};
    use cadaddy_geom::Vec2;
    use cadaddy_mepfix::sheet_facts::TextItem;
    let is_plan = damper_plan_kind;
    let Dampers {
        sp,
        upf,
        ducts,
        walls,
        placed,
        all_crossings,
        wall_tags,
        wall_model,
        circuit_notes,
        schedule_circuits,
        panel_places,
        fa,
        scope,
        new_equipment,
        runs,
        listed,
        unpowered,
        tied,
        chose_tied,
        on_circuit,
        boxes,
        control_modules,
        monitor_modules,
        conduit_ft,
        ..
    } = st;
    let upf = *upf;
    // A rated damper still at no wall: what lies farther along its duct and the rated wall type
    // tags near it (to three times the reach), for the reviewer.
    let still_lonely = |p: &dampers::Placed| -> Value {
        if p.wall.is_some() || !dampers::kind_rule(&p.found.kind).is_some_and(|k| k.rated) {
            return Value::Null;
        }
        let far = 3.0 * r.along_duct_reach_ft * upf;
        let met: Vec<Value> = dampers::crossings_along(ducts, all_crossings, p, far, upf)
            .into_iter()
            .take(8)
            .filter_map(|(ci, d)| {
                let w = walls.get(all_crossings.get(ci)?.wall)?;
                Some(json!({"wall_type": w.wall_type, "rating": w.rating, "along_ft": (d / upf * 10.0).round() / 10.0}))
            })
            .collect();
        let mut near: Vec<(f64, &dampers::WallTypeTag)> = wall_tags
            .iter()
            .filter(|t| same_level_name(&t.level, &p.found.level))
            .map(|t| ((t.at - p.at).len(), t))
            .filter(|(d, _)| *d <= far)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tags: Vec<Value> = near
            .iter()
            .take(6)
            .map(|(d, t)| json!({"mark": t.mark, "rating": t.rating, "sheet": t.sheet, "dist_ft": (d / upf * 10.0).round() / 10.0}))
            .collect();
        json!({"walls_along_duct": met, "rated_wall_tags_near": tags, "looked_to_ft": 3.0 * r.along_duct_reach_ft})
    };
    // The rooms the dampers are in (on their levels' plans).
    let rooms: Vec<(String, String, Vec<Vec2>)> = {
        let d = s.doc()?;
        super::bspec::room_elements(d)
            .into_iter()
            .map(|rm| {
                let off = d.model.get(rm.handle).map_or(Vec2::ZERO, |e| super::bspec::stacked_by(e));
                let name = match &rm.number {
                    Some(n) if !rm.name.contains(n.as_str()) => format!("{} {n}", rm.name),
                    _ => rm.name.clone(),
                };
                (rm.level, name, rm.outline.iter().map(|p| *p - off).collect())
            })
            .collect()
    };
    // Each room's keys (its number, else its name), for the panel schedules' locations.
    let room_keys: Vec<(String, String, Vec<Vec2>)> = {
        let d = s.doc()?;
        super::bspec::room_elements(d)
            .into_iter()
            .filter_map(|rm| {
                let off = d.model.get(rm.handle).map_or(Vec2::ZERO, |e| super::bspec::stacked_by(e));
                let key = rm.number.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| rm.name.clone());
                (!key.trim().is_empty()).then(|| (rm.level, key.trim().to_string(), rm.outline.iter().map(|p| *p - off).collect()))
            })
            .collect()
    };
    let keys_at = |level: &str, p: Vec2| -> Vec<String> {
        room_keys
            .iter()
            .filter(|(l, _, o)| same_level_name(l, level) && o.len() >= 3 && cadaddy_geom::point_in_polygon(o, p))
            .map(|(_, k, _)| k.clone())
            .collect()
    };
    let room_at = |level: &str, p: Vec2| {
        rooms
            .iter()
            .filter(|(l, _, o)| same_level_name(l, level) && o.len() >= 3 && cadaddy_geom::point_in_polygon(o, p))
            .min_by(|a, b| cadaddy_geom::shoelace(&a.2).abs().total_cmp(&cadaddy_geom::shoelace(&b.2).abs()))
            .map(|(_, n, _)| n.clone())
            .unwrap_or_default()
    };
    // Power: the electrical notes naming the dampers' circuit (a plan of the damper's level
    // first), else the panel schedules' circuits that name dampers.
    let panels: Vec<String> = sp.mep.panel_schedules.iter().map(|p| p.panel.clone()).collect();
    let level_of_sheet = |number: &str| {
        job.sheet_regions
            .iter()
            .find(|g| g.number.eq_ignore_ascii_case(number) && is_plan(&g.kind) && g.not_built.is_empty())
            .map(|g| super::printmep::level_name(&g.level))
            .unwrap_or_default()
    };
    let mut notes: Vec<(String, String, String)> = Vec::new();
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        let level = level_of_sheet(number);
        for list in
            super::keynotes::lists(&texts).into_iter().chain(super::keynotes::lists_under(&texts, |u| u.contains("NOTES") && !u.contains("KEYNOTES")))
        {
            for n in list.notes {
                notes.push((number.clone(), level.clone(), n.text));
            }
        }
    }
    *circuit_notes = dampers::circuit_notes(&notes, &panels);
    *schedule_circuits = sp
        .mep
        .panel_schedules
        .iter()
        .flat_map(|p| p.circuits.iter().map(move |c| (p, c)))
        .filter_map(|(p, c)| {
            let k = dampers::kind_of_words(&c.description)?;
            let src = if c.source.is_empty() { p.source.clone() } else { c.source.clone() };
            Some(dampers::ScheduleCircuit {
                kind: k.kind.clone(),
                panel: p.panel.clone(),
                circuit: c.number.clone(),
                room: c.room.clone(),
                source: format!("{src} panel {} schedule, circuit {}: {}", p.panel, c.number, c.description),
            })
        })
        .collect();
    // Where the panels with damper circuits are and what they serve: the schedule's location and
    // served-area facts; the level of the panel's element (placed from the plans or its
    // location), else of the room its location names, else a level its texts name.
    *panel_places = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|ps| schedule_circuits.iter().any(|c| c.panel.eq_ignore_ascii_case(&ps.panel)))
        .map(|ps| {
            let area: Vec<(String, String)> = ps
                .header
                .iter()
                .filter(|(k, v)| {
                    let k = k.to_ascii_uppercase();
                    !v.trim().is_empty() && (k.contains("LOCATION") || k.contains("SERV") || k.contains("AREA"))
                })
                .map(|(k, v)| (v.trim().to_string(), format!("{} panel {} schedule, {k}", ps.source, ps.panel)))
                .collect();
            let gear = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(&ps.panel) && !e.level.is_empty());
            let by_room = || {
                area.iter().find_map(|(t, src)| {
                    room_keys
                        .iter()
                        .find(|(_, k, _)| k.chars().any(|c| c.is_ascii_digit()) && dampers::names_room(t, k))
                        .map(|(l, k, _)| (l.clone(), format!("room {k} on {l}, named by {src}: {t}")))
                })
            };
            let by_name = || {
                area.iter()
                    .find_map(|(t, src)| sp.levels.iter().find(|l| dampers::names_room(t, &l.name)).map(|l| (l.name.clone(), format!("{src}: {t}"))))
            };
            let (level, level_source) = match gear {
                Some(e) => (
                    e.level.clone(),
                    match e.properties.get("PLACEMENT") {
                        Some(pl) => format!("panel {}'s element on {}: {pl}", ps.panel, e.level),
                        None => format!("panel {}'s element on {}", ps.panel, e.level),
                    },
                ),
                None => by_room().or_else(by_name).unwrap_or_default(),
            };
            dampers::PanelPlace { panel: ps.panel.clone(), level, level_source, area }
        })
        .collect();
    // Fire alarm: the sequence of operations on the fire alarm and electrical sheets.
    let mut fa_pages: Vec<(String, Vec<TextItem>)> = Vec::new();
    {
        let d = s.doc()?;
        for r in job_sheet_refs(job).into_iter().filter(|r| r.discipline.eq_ignore_ascii_case("FA")).take(MAX_LEGEND_SHEETS) {
            fa_pages.push((r.number.clone(), cadaddy_mepfix::sheet_facts::texts(&super::printmep::sheet_drawing(d, &r))));
        }
    }
    for (number, sub) in non_plan_pages(job, "FA").iter().chain(pages.iter()) {
        fa_pages.push((number.clone(), cadaddy_mepfix::sheet_facts::texts(sub)));
    }
    *fa = dampers::fa_actions(&fa_pages);
    // Every output the sequence calls for (Q6647): measured against the model's devices once the
    // build has set them (`fa_outputs_step`, the requirements).
    sp.mep.fa_outputs = super::famatrix::outputs(&fa_pages);
    drop(fa_pages);
    // Whose work the dampers are: the mechanical trade's unless the scope split says ours.
    let ours = result["scope"]["decisions"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|dcs| dcs["class"].as_str().is_some_and(|c| c.to_ascii_lowercase().contains("damper")) && dcs["by_others"].as_bool() == Some(false));
    *scope = if ours { "ours (the scope split)" } else { "by others: mechanical (no scope split says ours)" };
    // The elements.
    let used: BTreeSet<String> = sp.mep.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).collect();
    *new_equipment = BTreeSet::new();
    *runs = Vec::new();
    let mut seq: BTreeMap<String, usize> = BTreeMap::new();
    *listed = Vec::new();
    *unpowered = BTreeMap::new();
    // (kind name, the candidate circuits) → the dampers, and what was weighed.
    *tied = BTreeMap::new();
    // Dampers two schedule circuits could feed, put on the first (the usual choice, Q6216): by
    // kind, the circuit chosen and the candidates.
    *chose_tied = BTreeMap::new();
    // (panel, circuit, level) → the boxes on it.
    *on_circuit = BTreeMap::new();
    (*boxes, *control_modules, *monitor_modules) = (0usize, 0u32, 0u32);
    let size_label = damper_size_label;
    let bounds = |pts: &[Vec2]| {
        pts.iter()
            .fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), p| ([lo[0].min(p.x), lo[1].min(p.y)], [hi[0].max(p.x), hi[1].max(p.y)]))
    };
    for (pi, p) in placed.iter().enumerate() {
        damper_placed(
            pi,
            p,
            r,
            sp,
            upf,
            scope,
            boxes,
            control_modules,
            monitor_modules,
            chose_tied,
            circuit_notes,
            ducts,
            fa,
            listed,
            new_equipment,
            on_circuit,
            panel_places,
            schedule_circuits,
            &mut seq,
            tied,
            unpowered,
            &used,
            wall_model,
            walls,
            &bounds,
            &keys_at,
            &room_at,
            &size_label,
            &still_lonely,
        )?;
    }
    // The branch circuit conduit: box to box along each circuit on each level (nearest first),
    // from the panel when it stands on that level; above the dampers' ducts.
    *conduit_ft = 0.0f64;
    Ok(())
}

/// Each circuit's home run, the unprotected crossings and the code checks (a step of
/// [`dampers_step`]).
fn dampers_circuits_and_checks(s: &mut Session, job: &mut GuidedJob, r: &'static super::dampers::Rules, st: &mut Dampers) -> Result<()> {
    use super::dampers::{self};
    use cadaddy_geom::Vec2;

    let size_label = damper_size_label;
    let Dampers {
        sp,
        upf,
        keynote_dampers,
        ducts,
        walls,
        placed,
        unplaced,
        all_crossings,
        wall_model,
        new_equipment,
        runs,
        listed,
        chose_tied,
        on_circuit,
        conduit_ft,
        home_runs,
        code_findings,
        n_runs,
        rfis_added,
        ..
    } = st;
    let upf = *upf;
    *home_runs = Vec::new();
    let open = dampers::unprotected(ducts, walls, placed, upf, all_crossings);
    for ((panel, circuit, level), list) in on_circuit {
        let gear = sp
            .mep
            .equipment
            .iter()
            .find(|e| e.tag.eq_ignore_ascii_case(panel) && same_level_name(&e.level, level))
            .map(|e| Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0));
        let mut from = gear.or_else(|| list.first().map(|b| b.1));
        if gear.is_none() {
            home_runs.push(format!("panel {panel} circuit {circuit}: the panel is not on {level}'s plan, its home run not drawn"));
        }
        let mut k = 0usize;
        while !list.is_empty() {
            let Some(f) = from else { break };
            let Some((i, _)) = list.iter().enumerate().min_by(|a, b| (a.1.1 - f).len().total_cmp(&(b.1.1 - f).len())) else { break };
            let b = list.remove(i);
            if (b.1 - f).len() > 1e-6 {
                let pts = vec![[f.x, f.y], [b.1.x, f.y], [b.1.x, b.1.y]];
                let mut run = super::printcond::run("E-DAMPER", level, "", pts, r.power.conduit_in, b.2 + 0.5);
                run.id = format!("{}{panel}-{circuit}:{level}:{k}", super::dampers::RUN_PREFIX);
                run.size_source = format!("rules data: {}", r.power.source);
                run.height_source = "rule: above the dampers' ducts".into();
                // Laid by rule to the boxes it powers (Q6216): inferred, never drawn.
                let basis = format!("{}; {}", run.size_source, run.height_source);
                super::provenance::set_run(&mut run, cadaddy_walk3d::Made::Inferred, basis);
                *conduit_ft += ((b.1.x - f.x).abs() + (b.1.y - f.y).abs()) / upf;
                runs.push(run);
                k += 1;
            }
            from = Some(b.1);
        }
    }
    // The ducts through rated walls with no damper: the code book's check.
    let checks: Vec<cadaddy_walk3d::codebook::MechCheck> = open
        .iter()
        .filter_map(|c| {
            let d = ducts.get(c.duct)?;
            let w = walls.get(c.wall)?;
            Some(cadaddy_walk3d::codebook::MechCheck {
                id: format!("{} {} duct at ({:.1}, {:.1}) ft", d.system, size_label(d.size_in), c.at.x / upf, c.at.y / upf),
                level: Some(d.level.clone()),
                location: Some(format!("{} wall {} ({})", w.rating.clone().unwrap_or_default(), w.wall_type, w.rating_source)),
                has_damper: false,
                clearance_in: None,
            })
        })
        .collect();
    let book = cadaddy_walk3d::codebook::starter_book();
    *code_findings = checks
        .iter()
        .flat_map(|c| book.check_mechanical(std::slice::from_ref(c)).into_iter().filter(|f| f.rule_id.contains("fire_damper")).map(move |f| (c, f)))
        .map(|(c, f)| json!({"duct": c.id, key::LEVEL: c.level, "wall": c.location, "rule": f.rule_id, "cite": f.cite}))
        .collect();
    // Each crossing the code wants a damper at and the documents tag none: the field installs
    // one (Q6216, `M-FIRE-DAMPER`), built inferred at the crossing in the duct with its basis,
    // the exception left as the alternative.
    let fd_rule = super::provenance::rule("M-FIRE-DAMPER");
    let mut dampers_inferred = 0usize;
    for (k, c) in open.iter().enumerate().take(10_000) {
        let (Some(d), Some(w)) = (ducts.get(c.duct), walls.get(c.wall)) else { continue };
        let bottom = d.bottoms_ft.get(c.segment).or(d.bottoms_ft.last()).copied().filter(|v| v.is_finite()).unwrap_or(9.0);
        let (wd, ht) = (d.size_in[0].max(4.0), if d.size_in[1] > 0.0 { d.size_in[1] } else { d.size_in[0] }.max(4.0));
        let half = (wd / 2.0 + 1.0) / 12.0 * upf;
        let tag = format!("FD-R{}", k + 1);
        let mut props: BTreeMap<String, String> = BTreeMap::new();
        props.insert("STATUS".into(), "inferred".into());
        props.insert(
            "BASIS".into(),
            fd_rule.basis_for(&format!(
                "{} {} duct through a {} wall ({})",
                d.system,
                size_label(d.size_in),
                w.rating.clone().unwrap_or_default(),
                w.wall_type
            )),
        );
        props.insert("DESIGN".into(), "no damper tagged at this rated wall".into());
        let mut sources = BTreeMap::new();
        sources.insert("position".to_string(), "at the duct's crossing of the rated wall (the code's check)".to_string());
        sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
            tag: tag.clone(),
            kind: "fire_damper".into(),
            level: d.level.clone(),
            min: [c.at.x - half, c.at.y - half],
            max: [c.at.x + half, c.at.y + half],
            bottom_ft: bottom,
            height_ft: (ht / 12.0).max(0.1),
            systems: vec![d.system.clone()],
            title: format!("Fire damper (inferred: {})", fd_rule.id),
            properties: props,
            sources,
            confidence: 0.4,
            ..Default::default()
        });
        new_equipment.insert(tag.to_ascii_uppercase());
        dampers_inferred += 1;
    }
    // The model's new elements.
    *n_runs = runs.len();
    let made = build_new_mep(s, sp.clone(), std::mem::take(runs), new_equipment)?;
    let _ = made;
    // Findings, RFIs.
    if !unplaced.is_empty() {
        let what: Vec<String> = unplaced.iter().take(12).map(|(f, why)| format!("{} {} on {} ({why})", f.sheet, f.code, f.level)).collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("{} damper tag(s) not put in a duct", unplaced.len()),
            &format!("each stays listed, not dropped: {}", what.join("; ")),
            2,
            vec!["Check the tag's duct on the mechanical plan; a duct the reader missed leaves its damper out".into()],
            None,
            false,
        );
    }
    if !code_findings.is_empty() {
        let mut groups: BTreeMap<(String, String), usize> = BTreeMap::new();
        for f in code_findings.iter() {
            *groups
                .entry((f[key::LEVEL].as_str().unwrap_or_default().to_string(), f["wall"].as_str().unwrap_or_default().to_string()))
                .or_default() += 1;
        }
        let what: Vec<String> = groups.iter().take(24).map(|((l, w), n)| format!("{l}, {w}: {n}")).collect();
        let typical: Vec<String> = keynote_dampers
            .iter()
            .filter(|k| k[key::KIND].as_str().and_then(dampers::kind_rule).is_some_and(|x| x.rated))
            .map(|k| format!("{} keynote {}", k["sheet"].as_str().unwrap_or_default(), k["number"].as_str().unwrap_or_default()))
            .collect();
        job.add_conflict(
            StageName::BimBuild,
            &format!(
                "{} duct crossing(s) of rated walls with no damper tagged (IMC 607.5): {dampers_inferred} fire dampers built at them, inferred",
                code_findings.len()
            ),
            &format!(
                "fire/smoke damper required at rated assembly unless an exception applies (IMC 607.5.x, e.g. a fire partition in a sprinklered building){}: {}",
                if typical.is_empty() { String::new() } else { format!("; keynotes calling for rated dampers that may cover some (typical room plans, not placed per room): {}", typical.join(", ")) },
                what.join("; ")
            ),
            3,
            vec!["Check each crossing on the mechanical plans: a damper there, a rated wall that isn't, or an exception that applies (then remove the inferred damper)".into()],
            code_findings.len(),
            dampers_inferred,
        );
    }
    if !wall_model.is_empty() {
        let what: Vec<String> = wall_model
            .iter()
            .take(24)
            .filter_map(|(i, f)| {
                let v = listed.get(*i)?;
                Some(format!(
                    "{} {} on {}: {} tags {} ({}, {}) at ({:.1}, {:.1}) ft; {}",
                    v["tag"].as_str().unwrap_or_default(),
                    v["read"].as_str().unwrap_or_default(),
                    v[key::LEVEL].as_str().unwrap_or_default(),
                    f.tag.sheet,
                    f.tag.mark,
                    f.tag.rating.clone().unwrap_or_default(),
                    f.tag.rating_source,
                    f.tag.at.x / upf,
                    f.tag.at.y / upf,
                    f.model
                ))
            })
            .collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("{} rated damper(s) where the architectural plans' rated wall and the wall model differ", wall_model.len()),
            &format!("the architectural plans tag a rated wall where the damper's duct goes, the wall model differs: {}", what.join("; ")),
            2,
            vec!["Check the wall on the architectural plan: type the model's wall with the tagged rating, or add the wall the model lacks".into()],
            None,
            false,
        );
    }
    for ((name, chosen, candidates), tags) in chose_tied.iter() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{name}s: {candidates} both could feed them: put on {chosen}, the others the alternative"),
            &format!(
                "no electrical note names their circuit; the panel schedules list {candidates} for this kind of damper. The field takes the first and the others stay the alternative on each power box (CIRCUIT_ALTERNATIVES): {}",
                tags.iter().take(20).cloned().collect::<Vec<_>>().join(", ")
            ),
            1,
            vec!["Confirm the circuit where the engineer means another".into()],
            None,
            false,
        );
    }
    *rfis_added = Vec::new();
    Ok(())
}

/// The dampers' findings (unplaced, code, wall model, ties, unpowered) and the step's result (a step
/// of [`dampers_step`]).
fn dampers_findings(
    s: &mut Session,
    job: &mut GuidedJob,
    result: &mut Value,
    r: &'static super::dampers::Rules,
    started: web_time::Instant,
    st: &mut Dampers,
) -> Result<()> {
    use super::dampers::{self};

    let Dampers {
        upf,
        legend_read,
        sheets_read,
        legend_sheets,
        not_dampers,
        unregistered,
        keynote_dampers,
        read_on,
        codes_by_sheet,
        walls,
        tags_read,
        placed,
        unplaced,
        wall_model,
        circuit_notes,
        schedule_circuits,
        panel_places,
        fa,
        scope,
        listed,
        unpowered,
        tied,
        boxes,
        control_modules,
        monitor_modules,
        conduit_ft,
        home_runs,
        code_findings,
        n_runs,
        rfis_added,
        ..
    } = st;
    let upf = *upf;
    let tags_read = *tags_read;
    let boxes = *boxes;
    let control_modules = *control_modules;
    let monitor_modules = *monitor_modules;
    let conduit_ft = *conduit_ft;
    let n_runs = *n_runs;
    if !unpowered.is_empty() || !tied.is_empty() {
        let Ok((mut sp2, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
        for ((name, candidates), (tags, why)) in tied.iter() {
            let issue = format!(
                "{} {name}(s) need power for their actuators; no electrical note names their circuit and the panel schedules list {candidates} for this kind of damper, which the documents don't tell apart ({why}): {}.",
                tags.len(),
                tags.iter().take(20).cloned().collect::<Vec<_>>().join(", ")
            );
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in issue.bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            let id = format!("RFI-D{:08x}", h as u32);
            if !sp2.rfis.iter().any(|x| x.id == id) && sp2.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS {
                let kind = cadaddy_walk3d::RfiKind::EquipmentElectrical;
                sp2.rfis.push(cadaddy_walk3d::Rfi {
                    id: id.clone(),
                    kind: Some(kind),
                    severity: kind.severity(),
                    about: format!("{name} circuit"),
                    issue: issue.clone(),
                    assumed: format!("Each damper has its power box at the actuator, on none of {candidates}, until answered."),
                    proposed: Some(format!("Name which of {candidates} feeds each damper")),
                    ..cadaddy_walk3d::Rfi::default()
                });
                rfis_added.push(id);
            }
            job.add_finding(
                StageName::BimBuild,
                &format!("{name}s: {candidates} both name them, the circuit is not known"),
                &issue,
                3,
                vec!["Answer the RFI with each damper's panel and circuit".into()],
                None,
                false,
            );
        }
        for (name, tags) in unpowered.iter() {
            let issue = format!(
                "{} {name}(s) need power for their actuators ({}), but no electrical note or panel schedule names their circuit: {}.",
                tags.len(),
                dampers::rules().power.source,
                tags.iter().take(20).cloned().collect::<Vec<_>>().join(", ")
            );
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in issue.bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            let id = format!("RFI-D{:08x}", h as u32);
            if !sp2.rfis.iter().any(|x| x.id == id) && sp2.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS {
                let kind = cadaddy_walk3d::RfiKind::EquipmentElectrical;
                sp2.rfis.push(cadaddy_walk3d::Rfi {
                    id: id.clone(),
                    kind: Some(kind),
                    severity: kind.severity(),
                    about: format!("{name} power"),
                    issue: issue.clone(),
                    assumed: "Each damper has its power box at the actuator, on no circuit, until answered.".into(),
                    proposed: Some("Name the panel and circuit for the dampers' actuators".into()),
                    ..cadaddy_walk3d::Rfi::default()
                });
                rfis_added.push(id);
            }
            job.add_finding(
                StageName::BimBuild,
                &format!("{name}s with no circuit named"),
                &issue,
                3,
                vec!["Answer the RFI with the dampers' panel and circuit".into()],
                None,
                false,
            );
        }
        s.doc_mut()?.building_spec = Some(sp2.to_json()).into();
    }
    s.touch();
    // The takeoff: the dampers by kind and size (whose work), our electrical lines apart.
    let mut by_kind_size: BTreeMap<(String, String), usize> = BTreeMap::new();
    for v in listed.iter() {
        let k = v[key::KIND].as_str().unwrap_or_default().to_string();
        let size = v["duct"]["size"].as_str().unwrap_or_default().to_string();
        *by_kind_size.entry((k, size)).or_default() += 1;
    }
    let mechanical: Vec<Value> = by_kind_size
        .iter()
        .map(|((k, size), n)| json!({"item": dampers::kind_rule(k).map_or(k.clone(), |x| x.name.clone()), "size": size, "count": n, "scope": scope}))
        .collect();
    let whips = boxes as f64 * r.power.whip_ft;
    let wire_ft = (conduit_ft + whips) * f64::from(r.power.conductors);
    let counts = dampers::by_level_kind(placed);
    let line = format!(
        "  dampers: {} tags read ({} on registered sheets), {} dampers in their ducts ({} at a wall, {} rated), {} not in a duct; by level {:?}; {} power boxes ({} with no circuit named, {} on tied circuits), {:.0} ft branch conduit; fire alarm modules {} control, {} monitor; {} ducts through rated walls with no damper; {} moved along their ducts to a rated wall, {} wall-model findings, {} tags merged ({:.1} s)",
        read_on.values().sum::<usize>(),
        tags_read,
        placed.len(),
        placed.iter().filter(|p| p.wall.is_some()).count(),
        placed.iter().filter(|p| p.wall.and_then(|i| walls.get(i)).is_some_and(|w| w.rating.is_some())).count(),
        unplaced.len(),
        counts,
        boxes,
        unpowered.values().map(Vec::len).sum::<usize>(),
        tied.values().map(|t| t.0.len()).sum::<usize>(),
        conduit_ft,
        control_modules,
        monitor_modules,
        code_findings.len(),
        placed.iter().filter(|p| p.moved_along.is_some()).count(),
        wall_model.len(),
        placed.iter().map(|p| p.merged.len()).sum::<usize>(),
        started.elapsed().as_secs_f64()
    );
    progress_line(&line);
    result["dampers"] = json!({
        "sheets_read": sheets_read, "codes_by_sheet": codes_by_sheet, "legend_sheets": legend_sheets, "legend": legend_read,
        "read_on": read_on, "tags_placed_on_plans": tags_read, "count": placed.len(), "by_level_kind": counts, "dampers": listed,
        "not_in_a_duct": unplaced.iter().take(200).map(|(f, why)| json!({"sheet": f.sheet, "code": f.code, key::LEVEL: f.level, key::KIND: f.kind, "at_ft": [(f.tag_at.x / upf * 10.0).round() / 10.0, (f.tag_at.y / upf * 10.0).round() / 10.0], "why": why})).collect::<Vec<_>>(),
        "not_registered": unregistered, "not_dampers": not_dampers.iter().map(|(c, (n, src))| json!({"code": c, "tags": n, "source": src})).collect::<Vec<_>>(),
        "keynotes_naming_dampers": keynote_dampers.iter_mut().take(100).collect::<Vec<_>>(),
        "wall_model": wall_model.len(), "tied_circuits": tied.iter().map(|((k, c), (t, w))| json!({key::KIND: k, "candidates": c, "dampers": t, "why": w})).collect::<Vec<_>>(),
        "panel_places": panel_places.iter().map(|p| json!({key::PANEL: p.panel, key::LEVEL: p.level, "level_source": p.level_source, "area": p.area})).collect::<Vec<_>>(),
        "circuit_notes": circuit_notes.iter().map(|n| json!({key::KIND: n.kind, key::PANEL: n.panel, key::CIRCUIT: n.circuit, "sheet": n.sheet, key::LEVEL: n.level, "text": n.text})).collect::<Vec<_>>(),
        "schedule_circuits": schedule_circuits.iter().map(|c| json!({key::KIND: c.kind, key::PANEL: c.panel, key::CIRCUIT: c.circuit, key::ROOM: c.room, "source": c.source})).collect::<Vec<_>>(),
        "fire_alarm": {"sequence": fa.iter().map(|a| json!({"sheet": a.sheet, "text": a.text, "release": a.release, "monitor": a.monitor, key::KIND: a.kind})).collect::<Vec<_>>(),
            "control_modules": control_modules, "monitor_modules": monitor_modules, "count_from": "rules data (one per damper); the shop drawings' own module count not read"},
        "code_check": code_findings.iter().take(500).cloned().collect::<Vec<_>>(), "code_check_count": code_findings.len(),
        "rfis": rfis_added, "home_runs": home_runs, "conduit_runs": n_runs,
        "takeoff": {
            "mechanical": mechanical,
            "electrical": {"power_boxes": boxes, "whips": boxes, "whip_ft": whips, "branch_conduit_ft": (conduit_ft * 10.0).round() / 10.0, "conduit_size_in": r.power.conduit_in,
                "wire": r.power.wire, "wire_ft": (wire_ft * 10.0).round() / 10.0, "source": r.power.source},
            "fire_alarm": {"control_modules": control_modules, "monitor_modules": monitor_modules, "source": r.fire_alarm.source},
        },
    });
    Ok(())
}

/// One placed damper built: its wall or duct, its size, actuator and power, its fire alarm
/// module, its circuit and record (a step of [`dampers_step`]).
fn damper_placed(
    pi: usize,
    p: &dampers::Placed,
    r: &'static dampers::Rules,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    upf: f64,
    scope: &str,
    boxes: &mut usize,
    control_modules: &mut u32,
    monitor_modules: &mut u32,
    chose_tied: &mut BTreeMap<(String, String, String), Vec<String>>,
    circuit_notes: &[dampers::CircuitNote],
    ducts: &[dampers::Duct],
    fa: &[dampers::FaAction],
    listed: &mut Vec<Value>,
    new_equipment: &mut BTreeSet<String>,
    on_circuit: &mut BTreeMap<(String, String, String), Vec<(String, cadaddy_geom::Vec2, f64)>>,
    panel_places: &[dampers::PanelPlace],
    schedule_circuits: &[dampers::ScheduleCircuit],
    seq: &mut BTreeMap<String, usize>,
    tied: &mut BTreeMap<(String, String), (Vec<String>, String)>,
    unpowered: &mut BTreeMap<String, Vec<String>>,
    used: &BTreeSet<String>,
    wall_model: &[(usize, dampers::WallModelFinding)],
    walls: &[dampers::Wall],
    bounds: &dyn Fn(&[cadaddy_geom::Vec2]) -> ([f64; 2], [f64; 2]),
    keys_at: &dyn Fn(&str, cadaddy_geom::Vec2) -> Vec<String>,
    room_at: &dyn Fn(&str, cadaddy_geom::Vec2) -> String,
    size_label: &dyn Fn([f64; 2]) -> String,
    still_lonely: &dyn Fn(&dampers::Placed) -> Value,
) -> Result<()> {
    use super::dampers;
    use cadaddy_geom::Vec2;
    let Some(kind) = dampers::kind_rule(&p.found.kind) else { return Ok(()) };
    let tag = loop {
        let n = seq.entry(p.found.code.clone()).or_insert(0);
        *n += 1;
        let t = format!("{}-{}", p.found.code, n);
        if !used.contains(&t.to_ascii_uppercase()) && !new_equipment.contains(&t.to_ascii_uppercase()) {
            break t;
        }
        if *n > 100_000 {
            break format!("{}-X{}", p.found.code, listed.len() + 1);
        }
    };
    let across = Vec2::new(-p.along.y, p.along.x);
    let (half_len, half_w) = (r.body_in / 24.0 * upf, p.size_in[0] / 24.0 * upf);
    let height_ft = if p.size_in[1] > 0.0 { p.size_in[1] } else { p.size_in[0] } / 12.0;
    let corners = [
        p.at + p.along * half_len + across * half_w,
        p.at + p.along * half_len - across * half_w,
        p.at - p.along * half_len + across * half_w,
        p.at - p.along * half_len - across * half_w,
    ];
    let (lo, hi) = bounds(&corners);
    let duct = ducts.get(p.duct);
    let wall = p.wall.and_then(|i| walls.get(i));
    // Its room; one set in a wall is between the rooms on the duct's two sides.
    let room = match room_at(&p.found.level, p.at) {
        r if !r.is_empty() => r,
        _ => {
            let (a, b) = (room_at(&p.found.level, p.at + p.along * (2.0 * upf)), room_at(&p.found.level, p.at - p.along * (2.0 * upf)));
            match (a.is_empty(), b.is_empty()) {
                (false, false) if a != b => format!("{a} / {b}"),
                (false, _) => a,
                _ => b,
            }
        }
    };
    let mut props: BTreeMap<String, String> = BTreeMap::new();
    props.insert("CODE".into(), p.found.code.clone());
    props.insert("NAME".into(), kind.name.clone());
    props.insert("DUCT_SIZE".into(), size_label(p.size_in));
    props.insert("SIZE".into(), size_label(p.size_in));
    props.insert("SCOPE".into(), scope.into());
    if let Some(d) = duct {
        props.insert("DUCT_SYSTEM".into(), d.system.clone());
    }
    if let Some(w) = wall {
        props.insert("WALL_TYPE".into(), w.wall_type.clone());
        props.insert("WALL_RATING".into(), w.rating.clone().unwrap_or_else(|| "not rated in the documents".into()));
        if !w.rating_source.is_empty() {
            props.insert("WALL_RATING_SOURCE".into(), w.rating_source.clone());
        }
    }
    if !room.is_empty() {
        props.insert("ROOM".into(), room.clone());
    }
    let tag_text = if p.found.number.is_empty() { p.found.code.clone() } else { format!("{}-{}", p.found.code, p.found.number) };
    props.insert("TAG_SHEET".into(), p.found.sheet.clone());
    props.insert("TAG_TEXT".into(), tag_text.clone());
    if !p.also.is_empty() {
        props.insert("ALSO_ON".into(), p.also.join(", "));
    }
    // The tags the dedupe merged into it: both readings and how far apart.
    let at_ft = |v: Vec2| [(v.x / upf * 10.0).round() / 10.0, (v.y / upf * 10.0).round() / 10.0];
    let merged: Vec<Value> = p
        .merged
        .iter()
        .map(|m| {
            json!({"kept": {"sheet": p.found.sheet, "tag": p.found.tag_text(), "read_as": p.found.read_as, "tag_at_ft": at_ft(p.found.tag_at), key::KIND_SOURCE: p.found.kind_source},
                "merged": {"sheet": m.found.sheet, "tag": m.found.tag_text(), "read_as": m.found.read_as, "tag_at_ft": at_ft(m.found.tag_at), key::KIND_SOURCE: m.found.kind_source},
                "apart_in_duct_ft": (m.apart / upf * 10.0).round() / 10.0, "tags_apart_ft": (m.tags_apart / upf * 10.0).round() / 10.0,
                "reading": m.reading(&p.found, upf)})
        })
        .collect();
    if !p.merged.is_empty() {
        let text: Vec<String> = p
            .merged
            .iter()
            .map(|m| {
                format!(
                    "{} {} ({}) at {:?} ft and {} {} ({}) at {:?} ft, tags {:.1} ft apart, {:.1} ft apart in the duct: {}",
                    p.found.sheet,
                    p.found.tag_text(),
                    p.found.read_as,
                    at_ft(p.found.tag_at),
                    m.found.sheet,
                    m.found.tag_text(),
                    m.found.read_as,
                    at_ft(m.found.tag_at),
                    m.tags_apart / upf,
                    m.apart / upf,
                    m.reading(&p.found, upf)
                )
            })
            .collect();
        props.insert("MERGED".into(), text.join("; ").chars().take(600).collect());
    }
    let wall_finding = wall_model.iter().find(|(i, _)| *i == pi).map(|(_, f)| f);
    if let Some(f) = wall_finding {
        props.insert(
            "WALL_MODEL".into(),
            format!("{} tags {} ({}) here ({}): {}", f.tag.sheet, f.tag.mark, f.tag.rating.clone().unwrap_or_default(), f.tag.rating_source, f.model),
        );
    }
    if let Some((n, t)) = &p.found.keynote {
        props.insert("KEYNOTE".into(), format!("{} keynote {n}: {t}", p.found.sheet));
    }
    let mut sources = BTreeMap::new();
    sources.insert(key::KIND.to_string(), p.found.kind_source.clone());
    sources.insert(
        "position".to_string(),
        match wall {
            Some(w) if p.moved_along.is_none() => {
                format!("{} tag {tag_text}, in its duct where it crosses wall {} (within {} ft)", p.found.sheet, w.wall_type, r.wall_reach_ft)
            }
            Some(w) => format!("{} tag {tag_text}, in its duct at wall {}: {}", p.found.sheet, w.wall_type, p.why),
            None => format!("{} tag {tag_text}: {}", p.found.sheet, p.why),
        },
    );
    sources.insert("size".to_string(), format!("its duct ({})", duct.map(|d| d.sheet.clone()).unwrap_or_default()));
    sources.insert("elevation".to_string(), "its duct's bottom".to_string());
    // Power: the box at the actuator, on its circuit.
    let mut power: Value = Value::Null;
    damper_power(
        p,
        r,
        sp,
        upf,
        kind,
        &tag,
        &room,
        across,
        half_w,
        height_ft,
        &mut power,
        &mut props,
        boxes,
        chose_tied,
        circuit_notes,
        new_equipment,
        on_circuit,
        panel_places,
        schedule_circuits,
        tied,
        unpowered,
        keys_at,
    )?;
    // Fire alarm modules.
    let (control, monitor, why) = dampers::fa_modules(&kind.kind, fa);
    for (i, (n, kind_m, name)) in
        [(control, &r.fire_alarm.control, &r.fire_alarm.control_name), (monitor, &r.fire_alarm.monitor, &r.fire_alarm.monitor_name)]
            .into_iter()
            .enumerate()
    {
        if n == 0 {
            continue;
        }
        let bx = r.fire_alarm.box_in;
        let hw = bx[0] / 24.0 * upf;
        let at = p.at - across * (half_w + (0.5 + 0.5 * i as f64) * upf);
        let mtag = format!("{tag}-{}", if i == 0 { "CM" } else { "MM" });
        let mut mp = BTreeMap::new();
        mp.insert("FOR".to_string(), tag.clone());
        mp.insert("SEQUENCE".to_string(), why.join("; ").chars().take(240).collect());
        mp.insert("RULE".to_string(), r.fire_alarm.source.clone());
        mp.insert("MODULE_KIND".to_string(), kind_m.clone());
        let mut ms = BTreeMap::new();
        ms.insert("count".to_string(), format!("{} (rules data, one per damper)", why.join("; ").chars().take(200).collect::<String>()));
        sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
            tag: mtag.clone(),
            kind: kind_m.clone(),
            level: p.found.level.clone(),
            min: [at.x - hw, at.y - hw],
            max: [at.x + hw, at.y + hw],
            bottom_ft: p.bottom_ft,
            height_ft: (bx[2] / 12.0).max(0.05),
            systems: vec!["FA".into()],
            title: name.clone(),
            properties: mp,
            sources: ms,
            confidence: 0.6,
            ..Default::default()
        });
        new_equipment.insert(mtag.to_ascii_uppercase());
    }
    *control_modules += control;
    *monitor_modules += monitor;
    if control + monitor > 0 {
        props.insert("FA_MODULES".into(), format!("{control} control, {monitor} monitor ({})", why.join("; ")));
    }
    sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
        tag: tag.clone(),
        kind: format!("{}_damper", kind.kind),
        level: p.found.level.clone(),
        min: lo,
        max: hi,
        bottom_ft: p.bottom_ft,
        height_ft: height_ft.max(0.1),
        systems: duct.map(|d| vec![d.system.clone()]).unwrap_or_default(),
        title: format!("{} ({})", kind.name, p.found.code),
        properties: props,
        sources,
        confidence: if p.wall.is_some() { 0.8 } else { 0.6 },
        ..Default::default()
    });
    new_equipment.insert(tag.to_ascii_uppercase());
    listed.push(json!({
        "tag": tag, "read": tag_text, key::KIND: kind.kind, key::LEVEL: p.found.level, "sheet": p.found.sheet, "also_on": p.also,
        key::ROOM: room, "wall": wall.map(|w| json!({"type": w.wall_type, "rating": w.rating, "source": w.rating_source})),
        "duct": duct.map(|d| json!({key::SYSTEM: d.system, "size": size_label(p.size_in), "sheet": d.sheet, "run": d.run, "segment": p.segment})), "tag_enclosed": p.found.enclosed, "bottom_ft": (p.bottom_ft * 100.0).round() / 100.0,
        "at_ft": [(p.at.x / upf * 10.0).round() / 10.0, (p.at.y / upf * 10.0).round() / 10.0], key::KIND_SOURCE: p.found.kind_source,
        key::KEYNOTE: p.found.keynote.as_ref().map(|(n, t)| json!({"number": n, "text": t})), "power": power,
        "fa_modules": {"control": control, "monitor": monitor}, "why": p.why,
        "read_as": p.found.read_as, "merged": merged, "no_wall_diagnostics": still_lonely(p),
        "moved_along_duct_ft": p.moved_along.map(|a| (a / upf * 10.0).round() / 10.0),
        "wall_model": wall_finding.map(|f| json!({"tag": f.tag.mark, "rating": f.tag.rating, "rating_source": f.tag.rating_source, "sheet": f.tag.sheet,
            "tag_at_ft": at_ft(f.tag.at), "model": f.model, "model_wall": f.wall.and_then(|i| walls.get(i)).map(|w| w.wall_type.clone())})),
    }));
    Ok(())
}

/// A powered damper's power: its circuit from the notes or the schedules, the box at the
/// nearest wall, or unpowered with why (a step of [`damper_placed`]).
fn damper_power(
    p: &dampers::Placed,
    r: &'static dampers::Rules,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    upf: f64,
    kind: &dampers::KindRule,
    tag: &str,
    room: &str,
    across: cadaddy_geom::Vec2,
    half_w: f64,
    height_ft: f64,
    power: &mut Value,
    props: &mut BTreeMap<String, String>,
    boxes: &mut usize,
    chose_tied: &mut BTreeMap<(String, String, String), Vec<String>>,
    circuit_notes: &[dampers::CircuitNote],
    new_equipment: &mut BTreeSet<String>,
    on_circuit: &mut BTreeMap<(String, String, String), Vec<(String, cadaddy_geom::Vec2, f64)>>,
    panel_places: &[dampers::PanelPlace],
    schedule_circuits: &[dampers::ScheduleCircuit],
    tied: &mut BTreeMap<(String, String), (Vec<String>, String)>,
    unpowered: &mut BTreeMap<String, Vec<String>>,
    keys_at: &dyn Fn(&str, cadaddy_geom::Vec2) -> Vec<String>,
) -> Result<()> {
    use super::dampers;
    if kind.powered {
        let note = circuit_notes
            .iter()
            .filter(|n| dampers::same_duty(&n.kind, &kind.kind))
            .min_by_key(|n| if same_level_name(&n.level, &p.found.level) { 0 } else { 1 })
            .map(|n| (n.panel.clone(), n.circuit.clone(), n.source.clone()));
        // No note: the panel schedules' damper circuits, by the panel serving the damper's
        // room or level (never the first match).
        let mut tie: Option<(Vec<String>, String)> = None;
        let note = note.or_else(|| {
            let mut keys: Vec<String> = Vec::new();
            for q in [p.at, p.at + p.along * (2.0 * upf), p.at - p.along * (2.0 * upf)] {
                for k in keys_at(&p.found.level, q) {
                    if !keys.contains(&k) {
                        keys.push(k);
                    }
                }
            }
            match dampers::pick_circuit(&kind.kind, &p.found.level, &keys, schedule_circuits, panel_places) {
                dampers::CircuitPick::One { circuit, why } => {
                    schedule_circuits.get(circuit).map(|c| (c.panel.clone(), c.circuit.clone(), format!("{} (chosen: {why})", c.source)))
                }
                dampers::CircuitPick::Tied { candidates, why } => {
                    let names: Vec<String> =
                        candidates.iter().filter_map(|i| schedule_circuits.get(*i)).map(|c| format!("{}-{}", c.panel, c.circuit)).collect();
                    // The usual choice (Q6216): the first the schedules list, the others kept
                    // as the alternative, never left unpowered.
                    let chosen = candidates.first().and_then(|i| schedule_circuits.get(*i)).map(|c| {
                        (
                            c.panel.clone(),
                            c.circuit.clone(),
                            format!(
                                "{} (chosen of {}: the first the panel schedules list, the others the alternative; {why})",
                                c.source,
                                names.join(", ")
                            ),
                        )
                    });
                    tie = Some((names, why));
                    chosen
                }
                dampers::CircuitPick::NoneNamed => None,
            }
        });
        let bx = r.power.box_in;
        let at = p.at + across * (half_w + 0.5 * upf);
        let hw = bx[0] / 24.0 * upf;
        let btag = format!("{tag}-PWR");
        let mut bprops: BTreeMap<String, String> = BTreeMap::new();
        bprops.insert("FEEDS".into(), tag.to_string());
        bprops.insert("SIZE".into(), format!("{}\"x{}\"x{}\"", bx[0], bx[1], bx[2]));
        bprops.insert("WHIP".into(), format!("{} ({} ft)", r.power.whip, r.power.whip_ft));
        bprops.insert("RULE".into(), r.power.source.clone());
        let mut bsrc = BTreeMap::new();
        bsrc.insert("position".to_string(), format!("at damper {tag}'s actuator (rules data)"));
        match &note {
            Some((panel, circuit, src)) => {
                if let Some((names, _)) = &tie {
                    bprops.insert(
                        "CIRCUIT_ALTERNATIVES".into(),
                        names.iter().filter(|n| **n != format!("{panel}-{circuit}")).cloned().collect::<Vec<_>>().join(", "),
                    );
                    chose_tied
                        .entry((kind.name.clone(), format!("{panel}-{circuit}"), names.join(", ")))
                        .or_default()
                        .push(format!("{tag} ({} {})", p.found.level, p.found.sheet));
                }
                bprops.insert("PANEL".into(), panel.clone());
                bprops.insert("CIRCUIT".into(), circuit.clone());
                bsrc.insert(key::CIRCUIT.to_string(), src.clone());
                let in_schedule = sp.mep.panel_schedules.iter().any(|ps| {
                    ps.panel.eq_ignore_ascii_case(panel)
                        && ps.circuits.iter().any(|c| circuit.split(',').next().is_some_and(|n| c.number.trim() == n.trim()))
                });
                bprops.insert("IN_PANEL_SCHEDULE".into(), if in_schedule { "yes" } else { "no" }.into());
                props.insert("POWER".into(), format!("panel {panel}, circuit {circuit}"));
                on_circuit.entry((panel.clone(), circuit.clone(), p.found.level.clone())).or_default().push((
                    btag.clone(),
                    at,
                    p.bottom_ft + height_ft,
                ));
                sp.mep.devices.push(cadaddy_walk3d::ElecDevice {
                    tag: btag.clone(),
                    kind: "damper_power".into(),
                    level: p.found.level.clone(),
                    room: room.to_string(),
                    panel: panel.clone(),
                    circuit: circuit.clone(),
                    source: src.chars().take(200).collect(),
                    ..Default::default()
                });
                *power = json!({key::PANEL: panel, key::CIRCUIT: circuit, "source": src, "in_panel_schedule": in_schedule});
            }
            None => match &tie {
                Some((names, why)) => {
                    bprops.insert("CIRCUIT".into(), "tied: RFI".into());
                    bprops.insert("CANDIDATE_CIRCUITS".into(), names.join(", "));
                    bsrc.insert(key::CIRCUIT.to_string(), format!("no note names the circuit; the schedules' circuits can't be told apart: {why}"));
                    props.insert("POWER".into(), format!("one of {} (RFI)", names.join(", ")));
                    let e = tied.entry((kind.name.clone(), names.join(", "))).or_insert_with(|| (Vec::new(), why.clone()));
                    e.0.push(format!("{tag} ({} {})", p.found.level, p.found.sheet));
                    *power = json!({key::CIRCUIT: null, "candidates": names, "why": why});
                }
                None => {
                    bprops.insert("CIRCUIT".into(), "none named: RFI".into());
                    unpowered.entry(kind.name.clone()).or_default().push(format!("{tag} ({} {})", p.found.level, p.found.sheet));
                    *power = json!({key::CIRCUIT: null, "why": "no electrical note or panel schedule names the circuit"});
                }
            },
        }
        sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
            tag: btag.clone(),
            kind: r.power.device.clone(),
            level: p.found.level.clone(),
            min: [at.x - hw, at.y - hw],
            max: [at.x + hw, at.y + hw],
            bottom_ft: p.bottom_ft,
            height_ft: (bx[2] / 12.0).max(0.05),
            systems: vec!["E-DAMPER".into()],
            title: r.power.name.clone(),
            properties: bprops,
            sources: bsrc,
            confidence: 0.6,
            ..Default::default()
        });
        new_equipment.insert(btag.to_ascii_uppercase());
        *boxes += 1;
    }
    Ok(())
}
