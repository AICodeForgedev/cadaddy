//! The geometric perceptions: wall face pairs, door swings and opening blocks, and room outlines.

use cadaddy_doc::{Common, Drawing, Entity, EntityKind};
use cadaddy_geom::{Polyline, Segment, Vec2};
use cadaddy_mepfix::key;
use serde_json::{Value, json};

use super::{objects, page, pt, round, texts, units_per_inch};
use crate::cmd::{bool_or, str_param};
use crate::{Result, Session};

/// Straight segments looked at, at most (hostile drawings).
const MAX_SEGS: usize = 4_000_000;
/// Pairs reported at most.
const MAX_PAIRS: usize = 50_000;
/// Rooms traced at most.
const MAX_ROOMS: usize = 1_000;
/// A room's least width, inches (a schedule cell, a tag box and a sliver between two lines are
/// narrower).
const MIN_ROOM_WIDTH_IN: f64 = 36.0;
/// Rooms traced at most on one sheet region, when the labels are read sheet by sheet.
const MAX_ROOMS_PER_REGION: usize = 250;
/// Rooms traced at most over all the sheet regions (a whole print set).
const MAX_ROOMS_ALL_REGIONS: usize = 8_000;
/// A habitable room's least floor area, square feet (IBC 1208.3, IRC R304.1: 70 sf): a smaller
/// loop round a bedroom's or a unit's name is the furniture the name is printed on.
const HABITABLE_MIN_SF: f64 = 70.0;
/// How far from its name a room's number tag may be when it isn't inside the traced outline,
/// in the name's text heights (a tag's two or three lines, the number printed on furniture).
const NUMBER_REACH_HEIGHTS: f64 = 6.0;
/// A room tag's number text height to its name's: at least, at most.
const TAG_SIZE_BAND: (f64, f64) = (0.75, 1.33);
/// Two traced outlines are one room when their areas and bounds agree within this share.
const SAME_OUTLINE_SHARE: f64 = 0.02;

/// A straight segment of a line or polyline.
#[derive(Clone, Debug)]
pub(crate) struct Seg {
    pub a: Vec2,
    pub b: Vec2,
    pub layer: String,
    /// The mean width of the closed outline the segment is a side of (see [`outline_width`]),
    /// infinite for an open line.
    pub outline_width: f64,
    /// A wall's face drawn unit by unit, joined into one ([`join_unit_runs`]): masonry.
    pub unit_run: bool,
    /// The pen it is drawn with, hundredths of a millimetre (0: not known). A wall's outline is
    /// drawn heavy and the layers inside it thin (Q6764).
    pub weight: u16,
}

/// The mean width of a closed outline: twice its area over its perimeter (a `w × l` rectangle
/// gives `w·l / (w + l)`, about `w` when it is long and thin). Infinite when it is no outline.
pub(crate) fn outline_width(pts: &[Vec2]) -> f64 {
    if pts.len() < 3 {
        return f64::INFINITY;
    }
    let perimeter: f64 = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum();
    let area = cadaddy_geom::shoelace(pts).abs();
    if perimeter.is_finite() && perimeter > 1e-12 && area.is_finite() { 2.0 * area / perimeter } else { f64::INFINITY }
}

/// The straight segments of the space's lines and polylines, each with its own pen (a weight
/// set on the object; 0 for its layer's).
pub(crate) fn segments(ents: &[&std::sync::Arc<Entity>]) -> Vec<Seg> {
    segments_weighed(ents, &|e| match e.common.lineweight {
        cadaddy_doc::Lineweight::Mm100(v) => v,
        _ => 0,
    })
}

/// [`segments`] with the pens of `d`: an object's own weight, else its layer's, else the default
/// pen (a print's wall outlines heavy, the layer lines inside them thin: Q6764).
pub(crate) fn segments_in(d: &Drawing, ents: &[&std::sync::Arc<Entity>]) -> Vec<Seg> {
    segments_weighed(ents, &|e| match crate::cmd::pdfplans::weight(d, e) {
        0 => DEFAULT_PEN,
        w => w,
    })
}

/// The default pen, hundredths of a millimetre (a line given none: AutoCAD's `LWDEFAULT`).
const DEFAULT_PEN: u16 = 25;

fn segments_weighed(ents: &[&std::sync::Arc<Entity>], weigh: &dyn Fn(&Entity) -> u16) -> Vec<Seg> {
    let mut out = Vec::new();
    for e in ents {
        if out.len() >= MAX_SEGS {
            break;
        }
        match &e.kind {
            EntityKind::Line(l) => out.push(Seg {
                a: l.a.xy(),
                b: l.b.xy(),
                layer: e.common.layer.to_string(),
                outline_width: f64::INFINITY,
                unit_run: false,
                weight: weigh(e),
            }),
            EntityKind::LwPolyline(p) => {
                // A closed outline (flagged closed, or ending where it starts): how wide it is.
                let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
                let straight = p.vertices.iter().all(|v| v.bulge == 0.0);
                let ends_at_start = pts.len() >= 4 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9);
                let width = match (straight, p.closed, ends_at_start) {
                    (true, true, _) => outline_width(&pts),
                    (true, false, true) => outline_width(pts.get(..pts.len() - 1).unwrap_or_default()),
                    _ => f64::INFINITY,
                };
                for sg in (Polyline { vertices: p.vertices.clone(), closed: p.closed }).segments() {
                    if let Segment::Line(l) = sg {
                        out.push(Seg { a: l.a, b: l.b, layer: e.common.layer.to_string(), outline_width: width, unit_run: false, weight: weigh(e) });
                    }
                }
            }
            _ => {}
        }
    }
    out.retain(|s| s.a.is_finite() && s.b.is_finite() && s.a.dist(s.b) > 1e-9);
    out
}

/// Wall size limits in drawing units.
pub(crate) struct Limits {
    pub min_thick: f64,
    pub max_thick: f64,
    pub min_len: f64,
}

impl Limits {
    pub fn default_for(d: &Drawing) -> Limits {
        let k = units_per_inch(d);
        Limits { min_thick: 2.5 * k, max_thick: 20.0 * k, min_len: 12.0 * k }
    }
}

/// A wall candidate: two parallel faces a wall's thickness apart.
pub(crate) struct Pair {
    pub layer: String,
    pub c0: Vec2,
    pub c1: Vec2,
    pub thickness: f64,
    pub length: f64,
    pub confidence: f64,
    /// The two faces (indices into the segments).
    pub faces: [usize; 2],
    /// The pens of its faces (hundredths of a millimetre, 0: not known): the face on the left of
    /// `c0`→`c1` first, then the one on its right.
    pub weights: [u16; 2],
}

/// Direction buckets: half a degree each over 180°.
const BUCKETS: i64 = 360;

/// Parallel face pairs: segments in the same direction (within half a degree), their lines
/// `min_thick..max_thick` apart, overlapping along the direction by at least `min_len`.
pub(crate) fn pairs(_d: &Drawing, segs: &[Seg], lim: &Limits) -> Vec<Pair> {
    pairs_and_squat(segs, lim, None).0
}

/// [`pairs`], and in the same pass the squat ones (Q6614): faces `min_thick..max_thick` apart
/// overlapping by at least `squat_min` but less than a wall needs (`min_len`, and 1½ times the
/// gap). A squat pair is a wall only where something holds it at both ends (a jamb between an
/// opening and a crossing wall); the caller decides. None: no squat pairs. At most
/// [`MAX_PAIRS`] of each.
pub(crate) fn pairs_and_squat(segs: &[Seg], lim: &Limits, squat_min: Option<f64>) -> (Vec<Pair>, Vec<Pair>) {
    use std::f64::consts::PI;
    let squat_min = squat_min.filter(|m| m.is_finite() && *m > 0.0 && *m < lim.min_len);
    let mut squat = Vec::new();
    // Two faces pair only when they overlap along their direction by at least this (a squat
    // pair's least, else a wall's), and neither overlaps another by more than its own length: a
    // shorter line pairs with nothing. A print set's hatching, text strokes and symbol ticks are
    // most of a large plan's lines; left in, each was weighed against every line a wall's
    // thickness from it (Q6667: 520,000 half-inch lines took the wall build past its budget).
    let need = squat_min.unwrap_or(lim.min_len);
    let too_short = |s: &Seg| {
        let mag = s.a.x.abs().max(s.a.y.abs()).max(s.b.x.abs()).max(s.b.y.abs());
        need.is_finite() && need > 0.0 && s.a.dist(s.b) < need * (1.0 - 1e-6) - 1e-12 * mag
    };
    // Group by direction (half-degree buckets over [0°, 180°): a face drawn right to left is the
    // same direction). Faces within half a degree are in one bucket or two neighbouring ones.
    let mut groups: std::collections::HashMap<i64, Vec<usize>> = std::collections::HashMap::new();
    let mut angs = Vec::with_capacity(segs.len());
    for (i, s) in segs.iter().enumerate() {
        let d = s.b - s.a;
        let ang = d.y.atan2(d.x).rem_euclid(PI);
        angs.push(ang);
        if too_short(s) {
            continue;
        }
        let key = ((ang.to_degrees() * 2.0).floor() as i64).rem_euclid(BUCKETS);
        groups.entry(key).or_default().push(i);
    }
    let half_degree = 0.5f64.to_radians();
    let mut keys: Vec<i64> = groups.keys().copied().collect();
    keys.sort_unstable();
    let mut out = Vec::new();
    for key in keys {
        // This bucket with the next one (across 180° → 0° too), sorted by offset along one normal
        // for all of them: the shared edge's. Pairs inside the next bucket are its own turn.
        let next = (key + 1).rem_euclid(BUCKETS);
        let edge = ((key + 1) as f64 / 2.0).to_radians();
        let n = Vec2::new(-edge.sin(), edge.cos());
        let mut g: Vec<(f64, usize, bool)> = Vec::new();
        for (k, home) in [(key, true), (next, false)] {
            for &i in groups.get(&k).map(Vec::as_slice).unwrap_or_default() {
                let s = &segs[i];
                g.push((n.dot(s.a.mid(s.b)), i, home));
            }
        }
        g.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Midpoint offsets along the shared normal are off by up to the faces' length times the
        // sine of their half-degree turn from it; the window allows for that.
        let longest = g.iter().map(|&(_, i, _)| segs[i].a.dist(segs[i].b)).fold(0.0, f64::max);
        let window = lim.max_thick + longest * (2.0 * half_degree).sin();
        for x in 0..g.len() {
            for y in x + 1..g.len() {
                if g[y].0 - g[x].0 > window {
                    break;
                }
                if !g[x].2 && !g[y].2 {
                    continue;
                }
                let (i, j) = (g[x].1, g[y].1);
                let turn = (angs[i] - angs[j]).abs();
                if turn.min(PI - turn) > half_degree {
                    continue;
                }
                let Some((p, full)) = face_pair(&segs[i], &segs[j], lim, squat_min) else { continue };
                if !full && squat.len() >= MAX_PAIRS {
                    continue;
                }
                let (s1, s2) = (&segs[i], &segs[j]);
                let shorter = s1.a.dist(s1.b).min(s2.a.dist(s2.b)).max(1e-9);
                let wall_layer = s1.layer.to_ascii_uppercase().contains("WALL");
                let confidence = (0.35
                    + 0.25 * f64::from(u8::from(wall_layer))
                    + 0.25 * (p.length / shorter).min(1.0)
                    + 0.15 * f64::from(u8::from(s1.layer == s2.layer)))
                .min(1.0);
                // Which face is on the left of the centreline as it runs.
                let left = (p.c1 - p.c0).perp().dot(s1.a.mid(s1.b) - p.c0) >= 0.0;
                let weights = if left { [s1.weight, s2.weight] } else { [s2.weight, s1.weight] };
                let pair =
                    Pair { layer: s1.layer.clone(), c0: p.c0, c1: p.c1, thickness: p.gap, length: p.length, confidence, faces: [i, j], weights };
                if !full {
                    squat.push(pair);
                    continue;
                }
                out.push(pair);
                if out.len() >= MAX_PAIRS {
                    return (out, squat);
                }
            }
        }
    }
    out.sort_by(|a, b| b.confidence.total_cmp(&a.confidence).then(b.length.total_cmp(&a.length)));
    (out, squat)
}

/// A dash of a dashed line is at most this long, inches (a plan's hidden or overhead line drawn
/// as separate pieces: about ⅛" of paper at the coarsest plan scale).
const DASH_MAX_IN: f64 = 30.0;
/// The space between two dashes is at most this, inches (narrower than any door or window).
const DASH_GAP_MAX_IN: f64 = 12.0;
/// Dashes in a row, at least, before pieces of a line are read as a dashed line.
const DASH_RUN: usize = 3;
/// Dashed lines looked at, at most (hostile drawings).
const MAX_DASH_LINES: usize = 200_000;
/// The longest pattern of pieces a dashed line repeats: a dash (1), dash-dot (2), dash-dot-dot (3).
const DASH_PERIOD_MAX: usize = 3;
/// A gap under this share of the piece beside it is a joint, not a dashed line's space: masonry
/// units drawn one by one are about 3% joint, while a dashed line's spaces are a good part of its
/// dashes.
const JOINT_SHARE: f64 = 0.1;
/// A joint is at most this wide, inches (a mortar joint drawn at any plan's scale).
pub(crate) const JOINT_MAX_IN: f64 = 1.5;

/// Takes out the dashes of dashed lines (hidden or overhead lines a print flattens into separate
/// pieces: a soffit, a header or a wall above). Three or more pieces on one line, each at most
/// [`DASH_MAX_IN`] long and about as long as the next, with about equal gaps of at most
/// [`DASH_GAP_MAX_IN`] between them, are a dashed line: no wall's face (paired with another line
/// it made a wall across a door's opening). So are pieces repeating a pattern of two or three
/// (a dash-dot or dash-dot-dot line: a callout's or a centre line's dashes and dots, each piece
/// about as long as the one a pattern before it) in at least three repeats. A wall's face broken
/// by other walls (pieces much longer) or by doors and windows (gaps wider) is kept. `k` is drawing units per inch. Returns
/// how many pieces were taken out.
pub(crate) fn drop_dashes(segs: &mut Vec<Seg>, k: f64) -> usize {
    let dash = dash_flags(segs, k);
    let before = segs.len();
    let mut it = dash.iter();
    segs.retain(|_| !it.next().copied().unwrap_or(false));
    before - segs.len()
}

/// Which of `segs` are dashes of dashed lines ([`drop_dashes`]), one flag each.
pub(crate) fn dash_flags(segs: &[Seg], k: f64) -> Vec<bool> {
    use std::f64::consts::PI;
    let mut dash = vec![false; segs.len()];
    if !(k.is_finite() && k > 0.0) {
        return dash;
    }
    let (max_len, max_gap, line_tol) = (DASH_MAX_IN * k, DASH_GAP_MAX_IN * k, 0.5 * k);
    // Short pieces grouped by line: direction (half-degree buckets) and offset across it.
    let mut lines: std::collections::HashMap<(i64, i64), Vec<(f64, f64, usize)>> = std::collections::HashMap::new();
    for (i, sg) in segs.iter().enumerate() {
        let d = sg.b - sg.a;
        let len = d.len();
        if !(len > 1e-9 && len <= max_len) {
            continue;
        }
        let ang = d.y.atan2(d.x).rem_euclid(PI);
        let bucket = ((ang.to_degrees() * 2.0).round() as i64).rem_euclid(360);
        let u = Vec2::new((bucket as f64 / 2.0).to_radians().cos(), (bucket as f64 / 2.0).to_radians().sin());
        let n = u.perp();
        let off = (n.dot(sg.a.mid(sg.b)) / line_tol).round() as i64;
        let (s0, s1) = minmax(u.dot(sg.a), u.dot(sg.b));
        if lines.len() < MAX_DASH_LINES || lines.contains_key(&(bucket, off)) {
            lines.entry((bucket, off)).or_default().push((s0, s1, i));
        }
    }
    let close = |a: f64, b: f64, share: f64, slack: f64| (a - b).abs() <= share * a.max(b) + slack;
    for run in lines.values_mut() {
        if run.len() < DASH_RUN {
            continue;
        }
        run.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rows: Vec<(f64, f64, usize)> = run.clone();
        let len = |j: usize| rows.get(j).map_or(0.0, |r| r.1 - r.0);
        let gap = |j: usize| match (j.checked_sub(1).and_then(|i| rows.get(i)), rows.get(j)) {
            (Some(p), Some(c)) => c.0 - p.1,
            _ => f64::NAN,
        };
        // Grow rows of dashes: each piece about as long as the one a pattern before it (the last
        // for a dashed line, two back for a dash-dot one, three for dash-dot-dot), each gap about
        // as wide.
        for period in 1..=DASH_PERIOD_MAX {
            let mark = |from: usize, to: usize, dash: &mut Vec<bool>| {
                if to + 1 - from > (DASH_RUN - 1) * period {
                    for r in rows.get(from..=to).into_iter().flatten() {
                        if let Some(d) = dash.get_mut(r.2) {
                            *d = true;
                        }
                    }
                }
            };
            let mut start = 0usize;
            for j in 1..rows.len() {
                let g = gap(j);
                let spaced = g > 0.05 * k && g > JOINT_SHARE * len(j - 1).max(len(j)) && g <= max_gap;
                let back = j.checked_sub(period).filter(|&b| b >= start);
                let steady = spaced
                    && back.is_none_or(|b| close(len(b), len(j), 0.15, 0.25 * k))
                    && back.filter(|&b| b > start).is_none_or(|b| close(gap(b), g, 0.25, 0.5 * k));
                if !steady {
                    mark(start, j - 1, &mut dash);
                    start = j;
                }
            }
            mark(start, rows.len() - 1, &mut dash);
        }
    }
    dash
}

/// The dashed lines among `segs` ([`dash_flags`]), each from its first dash's end to its last's:
/// the dashes on one line joined while the space to the next is a dashed line's
/// ([`DASH_GAP_MAX_IN`]). `k` is drawing units per inch. At most [`MAX_DASH_LINES`] lines.
pub(crate) fn dashed_lines(segs: &[Seg], k: f64) -> Vec<(Vec2, Vec2)> {
    use std::f64::consts::PI;
    let flags = dash_flags(segs, k);
    if !(k.is_finite() && k > 0.0 && flags.iter().any(|f| *f)) {
        return Vec::new();
    }
    let (max_gap, line_tol) = (DASH_GAP_MAX_IN * k, 0.5 * k);
    // The dashes by line, as [`dash_flags`] files them: (direction bucket, offset) → (along from,
    // along to); the line's direction and offset kept to put the ends back.
    let mut lines: std::collections::BTreeMap<(i64, i64), (Vec2, f64, Vec<(f64, f64)>)> = std::collections::BTreeMap::new();
    for (sg, _) in segs.iter().zip(&flags).filter(|(_, f)| **f) {
        let d = sg.b - sg.a;
        let len = d.len();
        if !(len > 1e-9 && len.is_finite()) {
            continue;
        }
        let ang = d.y.atan2(d.x).rem_euclid(PI);
        let bucket = ((ang.to_degrees() * 2.0).round() as i64).rem_euclid(360);
        let u = Vec2::new((bucket as f64 / 2.0).to_radians().cos(), (bucket as f64 / 2.0).to_radians().sin());
        let off = u.perp().dot(sg.a.mid(sg.b));
        let key = (bucket, (off / line_tol).round() as i64);
        if lines.len() >= MAX_DASH_LINES && !lines.contains_key(&key) {
            continue;
        }
        let (s0, s1) = minmax(u.dot(sg.a), u.dot(sg.b));
        lines.entry(key).or_insert_with(|| (u, off, Vec::new())).2.push((s0, s1));
    }
    let mut out = Vec::new();
    for (u, off, mut run) in lines.into_values() {
        run.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cur: Option<(f64, f64)> = None;
        let at = |s: f64| u * s + u.perp() * off;
        for (s0, s1) in run {
            cur = match cur {
                Some((c0, c1)) if s0 - c1 <= max_gap => Some((c0, c1.max(s1))),
                Some((c0, c1)) => {
                    out.push((at(c0), at(c1)));
                    Some((s0, s1))
                }
                None => Some((s0, s1)),
            };
        }
        if let Some((c0, c1)) = cur {
            out.push((at(c0), at(c1)));
        }
        if out.len() >= MAX_DASH_LINES {
            break;
        }
    }
    out
}

/// Across the space between two dashes of one dashed path, the path turns at most this much at
/// either dash's end, degrees (a dashed circle's dashes each point another way; a 5 ft turning
/// circle's turn a few degrees from one to the next).
const DASH_PATH_TURN_MAX_DEG: f64 = 30.0;
/// A dashed path bends at least this much along a row of its dashes to be a dashed arc or
/// circle (a door's swing: about 90), degrees; a straight dashed line bends about none.
const DASH_ARC_TURN_MIN_DEG: f64 = 20.0;
/// From one dash to the next a round path turns at least this much, degrees (a 5 ft circle's
/// 1.5" dashes about 6, a 3 ft swing's 3" ones about 5); a straight stretch turns less.
const DASH_ROUND_STEP_MIN_DEG: f64 = 0.5;
/// A round path's steps that run straight, at most this share of them (a dashed polyline with
/// rounded corners runs straight along its sides).
const DASH_ROUND_STRAIGHT_SHARE: f64 = 0.1;

/// One short open piece of linework as a dash: its two ends, each with the direction the piece
/// leaves through it (outward), and its length.
struct DashPiece {
    ends: [(Vec2, Vec2); 2],
    len: f64,
}

/// `e` as a dash ([`DashPiece`]): a line, an open straight polyline or an arc at most `max_len`
/// long whose ends are apart. None for anything else.
fn dash_piece(e: &Entity, max_len: f64) -> Option<DashPiece> {
    let pts: Vec<Vec2> = match &e.kind {
        EntityKind::Line(l) => vec![l.a.xy(), l.b.xy()],
        EntityKind::LwPolyline(p) if !p.closed && p.vertices.iter().all(|v| v.bulge == 0.0) => p.vertices.iter().map(|v| v.p).collect(),
        EntityKind::Arc(a) => {
            let sweep = (a.end - a.start).rem_euclid(std::f64::consts::TAU);
            let c = a.center.xy();
            let at = |t: f64| c + Vec2::new(t.cos(), t.sin()) * a.radius;
            // Its ends and middle: an arc short enough to be a dash bends little.
            vec![at(a.start), at(a.start + sweep / 2.0), at(a.start + sweep)]
        }
        _ => return None,
    };
    if pts.len() < 2 || pts.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let len: f64 = pts.windows(2).map(|w| w[0].dist(w[1])).sum();
    let (first, last) = (*pts.first()?, *pts.last()?);
    if !(len > 1e-9 && len <= max_len) || first.dist(last) <= 0.01 * len {
        return None;
    }
    // Leaving each end: from the next point that is not the end itself.
    let out = |end: Vec2, next: Option<&Vec2>| next.map(|p| (end - *p) * (1.0 / end.dist(*p)));
    let a = out(first, pts.iter().skip(1).find(|p| p.dist(first) > 1e-9))?;
    let b = out(last, pts.iter().rev().skip(1).find(|p| p.dist(last) > 1e-9))?;
    Some(DashPiece { ends: [(first, a), (last, b)], len })
}

/// The objects among `ents` that are dashes of a dashed circle or arc (`k` drawing units per
/// inch): pieces at most [`DASH_MAX_IN`] long, each end to end with the next across a space of at
/// most [`DASH_GAP_MAX_IN`] that runs on the way both pieces point (turning at most
/// [`DASH_PATH_TURN_MAX_DEG`]), at least [`DASH_RUN`] of them in a row about as long as the one
/// before, with about equal spaces, on a path that is round all along the row: it bends at least
/// [`DASH_ARC_TURN_MIN_DEG`], turning at least [`DASH_ROUND_STEP_MIN_DEG`] from dash to dash
/// but for [`DASH_ROUND_STRAIGHT_SHARE`] of its steps (a turning or clearance circle, a door's
/// swing). Grouped by the path, not by direction: such a figure's dashes each point another way.
/// A straight dashed line and a dashed polyline (its legs break the path at a sharp corner, or
/// run straight between rounded ones) are left: a dashed line can bound a room (an outdoor
/// patio under a canopy line, Q6939). A wall's
/// face broken by other walls (pieces meeting, or spaces under a joint's share) or by doors
/// (wider spaces) is no dash; nor are parallel pieces side by side (hatching), whose ends never
/// run on into each other.
pub(crate) fn dashed_figures(ents: &[&std::sync::Arc<Entity>], k: f64) -> std::collections::HashSet<cadaddy_doc::Handle> {
    let mut out = std::collections::HashSet::new();
    if !(k.is_finite() && k > 0.0) {
        return out;
    }
    let (max_len, max_gap) = (DASH_MAX_IN * k, DASH_GAP_MAX_IN * k);
    // Every short piece's ends, filed in a grid a space wide.
    let pieces: Vec<(usize, DashPiece)> =
        ents.iter().enumerate().filter_map(|(i, e)| dash_piece(e, max_len).map(|p| (i, p))).take(MAX_DASH_LINES).collect();
    let cell = max_gap.max(1e-9);
    let key = |p: Vec2| ((p.x / cell).floor().clamp(-1.0e12, 1.0e12) as i64, (p.y / cell).floor().clamp(-1.0e12, 1.0e12) as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<(usize, usize)>> = std::collections::HashMap::new();
    for (j, (_, p)) in pieces.iter().enumerate() {
        for (t, (at, _)) in p.ends.iter().enumerate() {
            grid.entry(key(*at)).or_default().push((j, t));
        }
    }
    // A piece whose end meets another's is a stretch of an unbroken path (a solid swing drawn in
    // chords), never a dash.
    let joined: Vec<bool> = pieces
        .iter()
        .enumerate()
        .map(|(j, (_, p))| {
            p.ends.iter().any(|(at, _)| {
                let (cx, cy) = key(*at);
                (cx - 1..=cx + 1).any(|nx| {
                    (cy - 1..=cy + 1).any(|ny| {
                        grid.get(&(nx, ny))
                            .into_iter()
                            .flatten()
                            .any(|&(o, u)| o != j && pieces.get(o).and_then(|q| q.1.ends.get(u)).is_some_and(|e| e.0.dist(*at) <= 0.05 * k))
                    })
                })
            })
        })
        .collect();
    let turn = DASH_PATH_TURN_MAX_DEG.to_radians().cos();
    // Each end's nearest end of another piece the path runs on to: (piece, end, space).
    let mut best: Vec<[Option<(usize, usize, f64)>; 2]> = vec![[None, None]; pieces.len()];
    for (j, (_, p)) in pieces.iter().enumerate() {
        if joined.get(j).copied().unwrap_or(true) {
            continue;
        }
        for (t, (at, dir)) in p.ends.iter().enumerate() {
            let (cx, cy) = key(*at);
            let mut found: Option<(usize, usize, f64)> = None;
            for nx in cx - 1..=cx + 1 {
                for ny in cy - 1..=cy + 1 {
                    for &(o, u) in grid.get(&(nx, ny)).into_iter().flatten() {
                        let Some((other, odir)) =
                            pieces.get(o).filter(|_| o != j && !joined.get(o).copied().unwrap_or(true)).and_then(|(_, q)| q.ends.get(u)).copied()
                        else {
                            continue;
                        };
                        let olen = pieces.get(o).map_or(0.0, |(_, q)| q.len);
                        let g = at.dist(other);
                        if !(g > 0.05 * k && g > JOINT_SHARE * p.len.max(olen) && g <= max_gap) {
                            continue;
                        }
                        let v = (other - *at) * (1.0 / g);
                        if v.dot(*dir) < turn || (-v).dot(odir) < turn {
                            continue;
                        }
                        if found.is_none_or(|f| g < f.2) {
                            found = Some((o, u, g));
                        }
                    }
                }
            }
            if let Some(slot) = best.get_mut(j).and_then(|b| b.get_mut(t)) {
                *slot = found;
            }
        }
    }
    // Two ends are joined when each is the other's nearest.
    let link = |j: usize, t: usize| -> Option<(usize, usize, f64)> {
        let (o, u, g) = best.get(j)?.get(t).copied().flatten()?;
        best.get(o)?.get(u).copied().flatten().filter(|b| b.0 == j && b.1 == t).map(|_| (o, u, g))
    };
    let close = |a: f64, b: f64, share: f64, slack: f64| (a - b).abs() <= share * a.max(b) + slack;
    let mut seen = vec![false; pieces.len()];
    // Walk each path from a loose end (then round the closed ones), marking its steady rows.
    for pass in 0..2 {
        for start in 0..pieces.len() {
            if seen.get(start).copied().unwrap_or(true) {
                continue;
            }
            let loose = (0..2).find(|&t| link(start, t).is_none());
            let from_end = match (pass, loose) {
                (0, Some(t)) => t,
                (1, _) => 0,
                _ => continue,
            };
            // (piece, space before it, the end the path enters it by)
            let mut row: Vec<(usize, f64, usize)> = vec![(start, f64::NAN, from_end)];
            if let Some(s) = seen.get_mut(start) {
                *s = true;
            }
            let mut cur = (start, 1 - from_end);
            while let Some((o, u, g)) = link(cur.0, cur.1) {
                if seen.get(o).copied().unwrap_or(true) || row.len() >= MAX_DASH_LINES {
                    break;
                }
                if let Some(s) = seen.get_mut(o) {
                    *s = true;
                }
                row.push((o, g, u));
                cur = (o, 1 - u);
            }
            let len = |r: &(usize, f64, usize)| pieces.get(r.0).map_or(0.0, |p| p.1.len);
            // The way the path runs through a dash: from the end it enters by to the other.
            let way = |r: &(usize, f64, usize)| {
                let p = &pieces.get(r.0)?.1;
                let (a, b) = (p.ends.get(r.2)?.0, p.ends.get(1 - r.2)?.0);
                let d = a.dist(b);
                (d > 1e-12).then(|| (b - a) * (1.0 / d))
            };
            // Whether the path is round from dash a to dash b: it bends far enough (signed turns
            // added up, so a wavering straight line adds up to about none), turning at nearly
            // every step.
            let round = |a: usize, b: usize| -> bool {
                let ways: Vec<Vec2> = row.get(a..=b).into_iter().flatten().filter_map(way).collect();
                let turns: Vec<f64> = ways.windows(2).map(|w| w[0].cross(w[1]).atan2(w[0].dot(w[1])).to_degrees()).collect();
                let straight = turns.iter().filter(|t| t.abs() < DASH_ROUND_STEP_MIN_DEG).count();
                !turns.is_empty()
                    && turns.iter().sum::<f64>().abs() >= DASH_ARC_TURN_MIN_DEG
                    && straight as f64 <= DASH_ROUND_STRAIGHT_SHARE * turns.len() as f64
            };
            let mut from = 0usize;
            let mark = |a: usize, b: usize, out: &mut std::collections::HashSet<cadaddy_doc::Handle>| {
                if b + 1 - a >= DASH_RUN && round(a, b) {
                    for r in row.get(a..=b).into_iter().flatten() {
                        if let Some(e) = pieces.get(r.0).and_then(|p| ents.get(p.0)) {
                            out.insert(e.handle);
                        }
                    }
                }
            };
            for j in 1..row.len() {
                let (Some(prev), Some(here)) = (row.get(j - 1), row.get(j)) else { continue };
                let steady = close(len(prev), len(here), 0.15, 0.25 * k) && (j - 1 == from || close(prev.1, here.1, 0.25, 0.5 * k));
                if !steady {
                    mark(from, j - 1, &mut out);
                    from = j;
                }
            }
            mark(from, row.len() - 1, &mut out);
        }
    }
    out
}

/// A revision cloud's scallop turns at least this much along its pieces, degrees.
const SCALLOP_TURN_MIN_DEG: f64 = 30.0;
/// Cells of the grid lone pieces are looked up in, inches.
const LONE_CELL_IN: f64 = 24.0;
/// Grid cells one segment is filed in, at most (hostile drawings: a long line is looked up by
/// its ends' cells only past this).
const LONE_CELLS_MAX: i64 = 400;

/// What [`centreline_pieces`] left out of a centreline wall layer.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct CentrelineLeftOut {
    /// Revision clouds' scallops and other short arcs drawn in pieces.
    pub scallops: usize,
    /// Dashes of dashed, dash-dot and phantom lines (slab edges, areas, match lines).
    pub dashes: usize,
    /// Pieces shorter than the narrowest opening that touch no other piece.
    pub lone: usize,
}

/// The pieces of a layer drawn as wall centrelines (each line a wall) that are walls, each with
/// the index of its object in `ents` (Q6676). Never a revision cloud (a run of short arcs
/// bulging one way: each object shorter than `min_opening` whose pieces all turn one way), a
/// dashed, dash-dot or phantom line's pieces ([`dash_flags`]: slab edges, areas, match lines),
/// nor a single piece shorter than `min_opening` (drawing units) that meets no other piece (its
/// wall's body: `thickness` of each object's wall, drawing units) nor any of the walls `others`
/// (`(a, b, thickness)`, the walls read off the other layers): a wall shorter than a door stands
/// only against another. `k` is drawing units per inch.
pub(crate) fn centreline_pieces(
    ents: &[&std::sync::Arc<Entity>],
    thickness: &dyn Fn(usize) -> f64,
    k: f64,
    min_opening: f64,
    others: &[(Vec2, Vec2, f64)],
) -> (Vec<(usize, Seg)>, CentrelineLeftOut) {
    let mut out = CentrelineLeftOut::default();
    let mut pieces: Vec<(usize, Seg)> = Vec::new();
    for (i, e) in ents.iter().enumerate() {
        let segs = segments(std::slice::from_ref(e));
        let length: f64 = segs.iter().map(|s| s.a.dist(s.b)).sum();
        if length < min_opening && turns_one_way(&segs) {
            out.scallops += 1;
            continue;
        }
        pieces.extend(segs.into_iter().map(|s| (i, s)));
    }
    let segs: Vec<Seg> = pieces.iter().map(|(_, s)| s.clone()).collect();
    let dash = dash_flags(&segs, k);
    let mut it = dash.iter();
    let before = pieces.len();
    pieces.retain(|_| !it.next().copied().unwrap_or(false));
    out.dashes = before - pieces.len();
    // Each object's pieces' length, and a grid of the pieces to find what an end meets.
    let mut of_object: std::collections::HashMap<usize, (f64, Vec<usize>)> = std::collections::HashMap::new();
    for (j, (i, s)) in pieces.iter().enumerate() {
        let o = of_object.entry(*i).or_default();
        o.0 += s.a.dist(s.b);
        o.1.push(j);
    }
    let cell = (LONE_CELL_IN * k).max(1e-9);
    let at = |v: f64| (v / cell).floor().clamp(-1.0e12, 1.0e12) as i64;
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (j, (_, s)) in pieces.iter().enumerate() {
        let (x0, x1) = (at(s.a.x).min(at(s.b.x)), at(s.a.x).max(at(s.b.x)));
        let (y0, y1) = (at(s.a.y).min(at(s.b.y)), at(s.a.y).max(at(s.b.y)));
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > LONE_CELLS_MAX {
            for p in [s.a, s.b] {
                grid.entry((at(p.x), at(p.y))).or_default().push(j);
            }
            continue;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                grid.entry((x, y)).or_default().push(j);
            }
        }
    }
    let reach = 0.75 * k;
    let meets_another = |i: usize, p: Vec2| {
        let (cx, cy) = (at(p.x), at(p.y));
        (cx - 1..=cx + 1).any(|x| {
            (cy - 1..=cy + 1).any(|y| {
                grid.get(&(x, y)).is_some_and(|js| {
                    js.iter().any(|&j| pieces.get(j).is_some_and(|(o, s)| *o != i && seg_point_dist(p, s.a, s.b) <= 0.5 * thickness(*o) + reach))
                })
            })
        })
    };
    let meets_wall = |p: Vec2| others.iter().any(|(a, b, t)| seg_point_dist(p, *a, *b) <= 0.5 * t + reach);
    let meets_another = |i: usize, p: Vec2| meets_another(i, p) || meets_wall(p);
    let lone: std::collections::HashSet<usize> = of_object
        .iter()
        .filter(|(i, (l, js))| {
            *l < min_opening && js.iter().filter_map(|&j| pieces.get(j)).all(|(_, s)| !meets_another(**i, s.a) && !meets_another(**i, s.b))
        })
        .map(|(i, _)| *i)
        .collect();
    out.lone = lone.len();
    pieces.retain(|(i, _)| !lone.contains(i));
    (pieces, out)
}

/// Whether a run of pieces bends one way along its length (an arc drawn in pieces: a revision
/// cloud's scallop), turning at least [`SCALLOP_TURN_MIN_DEG`] in all.
fn turns_one_way(segs: &[Seg]) -> bool {
    if segs.len() < 2 {
        return false;
    }
    let (mut left, mut right) = (0.0f64, 0.0f64);
    for w in segs.windows(2) {
        let [p, q] = w else { continue };
        let (u, v) = (p.b - p.a, q.b - q.a);
        let turn = (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y);
        if !turn.is_finite() {
            return false;
        }
        if turn > 0.0 { left += turn } else { right -= turn }
    }
    let (most, least) = if left >= right { (left, right) } else { (right, left) };
    most.to_degrees() >= SCALLOP_TURN_MIN_DEG && least <= 0.05 * most
}

/// A grid drawn over a plan's floor (a reflected ceiling's 2' x 2' or 2' x 4' grid on a plan
/// printed with its ceiling, a floor's tile or paving pattern) has at least this many lines in a row.
const GRID_RUN: usize = 4;
/// Its lines are at most this far apart, inches (a 2' or 4' ceiling grid, a 5' pattern); further
/// apart than a wall's thickest ([`Limits::max_thick`]), so no two of them pair up as a wall.
const GRID_SPACING_MAX_IN: f64 = 60.0;
/// A line between two of a row's that runs along at least this share of them...
const GRID_BREAK_SHARE: f64 = 0.5;
/// ...and is at most this many times as long breaks the row (a wall's face, not the grid's). A
/// longer line through the grid (a column grid line out to its bubbles) doesn't.
const GRID_BREAK_LONGER: f64 = 1.5;
/// Lines weighed at most (hostile drawings).
const MAX_GRID_LINES: usize = 500_000;
/// Lines looked at between two of a row's, at most in all (hostile drawings).
const MAX_GRID_PROBES: usize = 20_000_000;

/// A line weighed by [`drop_grid_lines`]: its offset across its direction, its ends along it,
/// whether it is an open line long enough to be a grid's, and its segment.
struct GridLine {
    off: f64,
    s0: f64,
    s1: f64,
    open: bool,
    i: usize,
}

/// Takes out the lines of a grid drawn over the floor (Q6659): a print showing the plan with its
/// reflected ceiling draws a 2' x 2' grid in every room, and each grid line paired up as a wall
/// with whatever stands a wall's thickness from it (a light fixture's or a diffuser's edge, a
/// column grid line, the room's outline), the air-between rule then dropping the real walls
/// caught between those. A grid line is one of at least [`GRID_RUN`] open lines in one direction
/// with the same ends (they stop on the same outline), evenly spaced further apart than any wall
/// is thick ([`Limits::max_thick`]) and at most [`GRID_SPACING_MAX_IN`], the row at least twice
/// the spacing long, with no line between two of them running along most of them (a wall's
/// other face). Kept: a closed outline's sides (a room's, an object's), and a row's first or last
/// line with another line just outside it (less than half the spacing away: a wall's face, its
/// other face beside it). `k` is drawing units per inch. Returns how many lines were taken out.
pub(crate) fn drop_grid_lines(segs: &mut Vec<Seg>, lim: &Limits, k: f64) -> usize {
    use std::f64::consts::PI;
    let (min_gap, max_gap) = (lim.max_thick, GRID_SPACING_MAX_IN * k);
    if !(k.is_finite() && k > 0.0 && min_gap.is_finite() && min_gap > 0.0 && max_gap > min_gap) {
        return 0;
    }
    let tol = 0.75 * k;
    let min_len = if lim.min_len.is_finite() { lim.min_len.max(2.0 * min_gap) } else { 2.0 * min_gap };
    let mut buckets: std::collections::HashMap<i64, Vec<GridLine>> = std::collections::HashMap::new();
    let mut weighed = 0usize;
    for (i, sg) in segs.iter().enumerate() {
        let d = sg.b - sg.a;
        let len = d.len();
        if !(len.is_finite() && len >= 2.0 * tol) {
            continue;
        }
        if weighed >= MAX_GRID_LINES {
            break;
        }
        weighed += 1;
        let ang = d.y.atan2(d.x).rem_euclid(PI);
        let bucket = ((ang.to_degrees() * 2.0).round() as i64).rem_euclid(360);
        let u = Vec2::new((bucket as f64 / 2.0).to_radians().cos(), (bucket as f64 / 2.0).to_radians().sin());
        let (s0, s1) = minmax(u.dot(sg.a), u.dot(sg.b));
        let open = !sg.outline_width.is_finite() && len >= min_len;
        buckets.entry(bucket).or_default().push(GridLine { off: u.perp().dot(sg.a.mid(sg.b)), s0, s1, open, i });
    }
    let mut grid = vec![false; segs.len()];
    let mut probes = 0usize;
    for lines in buckets.values_mut() {
        lines.sort_by(|a, b| a.off.total_cmp(&b.off));
        let lines: &[GridLine] = lines;
        // The open lines with the same ends, together (by their places in `lines`).
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut row_of: std::collections::HashMap<(i64, i64), usize> = std::collections::HashMap::new();
        for (j, l) in lines.iter().enumerate().filter(|(_, l)| l.open) {
            let key = ((l.s0 / tol).round() as i64, (l.s1 / tol).round() as i64);
            let near = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (key.0 + a, key.1 + b))).find_map(|q| row_of.get(&q).copied());
            match near.and_then(|r| rows.get_mut(r)) {
                Some(row) => row.push(j),
                None => {
                    row_of.insert(key, rows.len());
                    rows.push(vec![j]);
                }
            }
        }
        // A line strictly between offsets `lo..hi` running along most of the row's span `s0..s1`
        // and not much longer than it (none of the row's lies between two of its neighbours').
        let mut across = |lo: f64, hi: f64, s0: f64, s1: f64| {
            let span = s1 - s0;
            let from = lines.partition_point(|l| l.off <= lo);
            lines.get(from..).unwrap_or_default().iter().take_while(|l| l.off < hi).any(|l| {
                probes += 1;
                let overlap = l.s1.min(s1) - l.s0.max(s0);
                probes > MAX_GRID_PROBES || (overlap >= GRID_BREAK_SHARE * span && l.s1 - l.s0 <= GRID_BREAK_LONGER * span)
            })
        };
        for row in rows.iter().filter(|r| r.len() >= GRID_RUN) {
            // Lines drawn twice over count once.
            let mut at: Vec<(f64, Vec<usize>)> = Vec::new();
            for &j in row {
                let Some(l) = lines.get(j) else { continue };
                match at.last_mut() {
                    Some((o, js)) if l.off - *o <= tol => js.push(j),
                    _ => at.push((l.off, vec![j])),
                }
            }
            let (s0, s1) = row.iter().filter_map(|&j| lines.get(j)).fold((f64::INFINITY, f64::NEG_INFINITY), |a, l| (a.0.min(l.s0), a.1.max(l.s1)));
            // Runs of evenly spaced lines with no wall's face between two of them (`run_gap`
            // NaN: a run of one line so far).
            let mut start = 0usize;
            let mut run_gap = f64::NAN;
            for j in 1..=at.len() {
                let link = match (at.get(j - 1), at.get(j)) {
                    (Some(p), Some(c)) => {
                        let gap = c.0 - p.0;
                        (gap > min_gap && gap <= max_gap && !across(p.0 + tol, c.0 - tol, s0, s1)).then_some(gap)
                    }
                    _ => None,
                };
                let steady = link.is_some_and(|g| run_gap.is_nan() || (g - run_gap).abs() <= tol.max(0.02 * run_gap));
                if steady {
                    if run_gap.is_nan() {
                        run_gap = link.unwrap_or(f64::NAN);
                    }
                    continue;
                }
                // The run `start..j`: its first and last lines stay where a wall's other face is
                // just outside them.
                let (mut first, mut last) = (start, j - 1);
                if run_gap.is_finite() && last > first {
                    if at.get(first).is_some_and(|f| across(f.0 - 0.5 * run_gap, f.0 - tol, s0, s1)) {
                        first += 1;
                    }
                    if at.get(last).is_some_and(|l| across(l.0 + tol, l.0 + 0.5 * run_gap, s0, s1)) {
                        last -= 1;
                    }
                    if last + 1 >= first + GRID_RUN && s1 - s0 >= 2.0 * run_gap {
                        for (_, js) in at.get(first..=last).unwrap_or_default() {
                            for &jj in js {
                                if let Some(g) = lines.get(jj).and_then(|l| grid.get_mut(l.i)) {
                                    *g = true;
                                }
                            }
                        }
                    }
                }
                // The next run starts at the last line when only the spacing changed there.
                match link {
                    Some(g) => {
                        start = j - 1;
                        run_gap = g;
                    }
                    None => {
                        start = j;
                        run_gap = f64::NAN;
                    }
                }
            }
        }
    }
    let before = segs.len();
    let mut it = grid.iter();
    segs.retain(|_| !it.next().copied().unwrap_or(false));
    before - segs.len()
}

/// A faceted arc (a print's flattened curve) turns at least this many vertices in a row.
const ARC_TURNS: usize = 3;
/// Each of a faceted arc's turns, degrees: at least (less is a straight line drawn in pieces), at
/// most (more is a corner).
const FACET_TURN_DEG: (f64, f64) = (2.0, 40.0);
/// A rounded corner turns at least this far in all, degrees.
const ROUNDED_TURN_DEG: f64 = 45.0;
/// A faceted arc's chords are at least (shorter ones are a scanned line's jitter) and at most
/// this long, inches.
const FACET_MIN_IN: f64 = 0.25;
const FACET_MAX_IN: f64 = 24.0;
/// The share of a rounded outline's length a wall's other face must run beside for it to be a
/// wall's face ("its whole length", less a little for where its walls meet others).
const PARTNER_SHARE: f64 = 0.95;
/// The share of its arcs' length a rounded wall face's other face runs beside, curved too (concentric).
const ARC_PARTNER_SHARE: f64 = 0.5;
/// How far a partner face may turn from the outline, degrees (a concentric arc's chords meet the
/// outline's at up to half a facet's turn).
const PARTNER_TURN_DEG: f64 = 10.0;
/// A chord is an arc's when both its ends turn at least this much, degrees (a flattened arc's
/// chords turn less the bigger it is).
const ARC_PIECE_TURN_DEG: f64 = 1.0;
/// The outline is probed every this many inches along its length.
const PARTNER_STEP_IN: f64 = 2.0;
/// Rounded outlines looked at, and probes made, at most (hostile drawings).
const MAX_ROUNDED: usize = 20_000;
const MAX_PROBES: usize = 2_000_000;
/// Grid cells a partner line is entered in, at most over all of them.
const MAX_PARTNER_CELLS: usize = 8_000_000;

/// The points of a polyline's path, arcs flattened (within a quarter inch).
fn path_points(p: &cadaddy_doc::LwPolyline, k: f64) -> Vec<Vec2> {
    let mut pts = Polyline { vertices: p.vertices.clone(), closed: p.closed }.tessellate((0.25 * k).max(1e-9));
    if p.closed && pts.len() > 1 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) > 1e-9) {
        pts.extend(pts.first().copied());
    }
    pts.retain(|v| v.is_finite());
    pts
}

/// Whether each chord of a path is an arc's: both its ends turn a little
/// ([`ARC_PIECE_TURN_DEG`]..[`FACET_TURN_DEG`], a flattened curve) and it is short
/// ([`FACET_MAX_IN`]), not a side between corners. A loop's first and last points are one.
fn arc_chords(pts: &[Vec2], k: f64) -> Vec<bool> {
    let m = pts.len();
    let closed = m > 3 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9);
    let turns = |i: usize| -> bool {
        let ends = closed && (i == 0 || i + 1 == m);
        let prev = if ends { m.checked_sub(2) } else { i.checked_sub(1) }.and_then(|j| pts.get(j));
        let next = if ends { pts.get(1) } else { pts.get(i + 1) };
        let (Some(&a), Some(&b), Some(&c)) = (prev, pts.get(i), next) else { return false };
        let (u, v) = (b - a, c - b);
        let t = u.cross(v).atan2(u.dot(v)).to_degrees().abs();
        (ARC_PIECE_TURN_DEG..=FACET_TURN_DEG.1).contains(&t)
    };
    pts.windows(2)
        .enumerate()
        .map(|(i, w)| w.first().zip(w.get(1)).is_some_and(|(a, b)| a.dist(*b) <= FACET_MAX_IN * k) && turns(i) && turns(i + 1))
        .collect()
}

/// Whether a polyline has a rounded corner: an arc (a bulge), or a faceted one — at least
/// [`ARC_TURNS`] vertices in a row each turning the same way by [`FACET_TURN_DEG`] between short
/// chords ([`FACET_MIN_IN`]..[`FACET_MAX_IN`]) about as long as each other, [`ROUNDED_TURN_DEG`] or more in all.
fn has_rounded_corner(p: &cadaddy_doc::LwPolyline, k: f64) -> bool {
    let n = p.vertices.len();
    let arcs = if p.closed { n } else { n.saturating_sub(1) };
    if p.vertices.iter().take(arcs).any(|v| v.bulge.is_finite() && v.bulge.abs() > 1e-6) {
        return true;
    }
    let mut pts: Vec<Vec2> = Vec::with_capacity(n);
    for v in &p.vertices {
        if v.p.is_finite() && pts.last().is_none_or(|l: &Vec2| l.dist(v.p) > 1e-6 * k.max(1e-9)) {
            pts.push(v.p);
        }
    }
    let closed = p.closed || (pts.len() > 3 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-6 * k.max(1e-9)));
    if closed && pts.len() > 1 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-6 * k.max(1e-9)) {
        pts.pop();
    }
    let m = pts.len();
    if m < 3 {
        return false;
    }
    // Each vertex's turn (signed, degrees) and the chord after it; the ends of an open one don't turn.
    let at = |i: usize| pts.get(i % m).copied().unwrap_or_default();
    let turn = |i: usize| -> Option<f64> {
        if !closed && (i == 0 || i + 1 >= m) {
            return None;
        }
        let (a, b, c) = (at(i + m - 1), at(i), at(i + 1));
        let (u, v) = (b - a, c - b);
        let t = u.cross(v).atan2(u.dot(v)).to_degrees();
        t.is_finite().then_some(t)
    };
    let facet = |t: Option<f64>| t.filter(|t| (FACET_TURN_DEG.0..=FACET_TURN_DEG.1).contains(&t.abs()));
    // A closed outline is read from a vertex that is no facet's (all facets: a circle).
    let start = if closed { (0..m).find(|&i| facet(turn(i)).is_none()) } else { Some(0) };
    let Some(start) = start else { return true };
    let (mut run, mut total, mut sign, mut chords) = (0usize, 0.0f64, 0.0f64, (f64::INFINITY, 0.0f64));
    let (min_chord, max_chord) = (FACET_MIN_IN * k, FACET_MAX_IN * k);
    for step in 0..=m {
        let i = start + step;
        let t = if step == m { None } else { facet(turn(i)) };
        // The chord into this vertex, when the last one turned too: inside the arc.
        let chord = at(i).dist(at(i + m - 1));
        let goes_on = t.is_some_and(|t| run == 0 || t.signum() == sign) && (run == 0 || (min_chord..=max_chord).contains(&chord));
        if goes_on {
            if run > 0 {
                chords = (chords.0.min(chord), chords.1.max(chord));
            }
            run += 1;
            total += t.map_or(0.0, f64::abs);
            sign = t.map_or(0.0, f64::signum);
            continue;
        }
        let alike = run < 2 || chords.1 <= 2.0 * chords.0 + 0.1 * k;
        if run >= ARC_TURNS && total >= ROUNDED_TURN_DEG && alike {
            return true;
        }
        // This vertex may begin the next run.
        (run, total, chords) = (0, 0.0, (f64::INFINITY, 0.0));
        if let Some(t) = t {
            run = 1;
            total = t.abs();
            sign = t.signum();
        }
    }
    false
}

/// The polylines with rounded corners that are no wall's face: a rounded outline (an arc or a
/// faceted arc at a corner, see [`has_rounded_corner`]) is a wall's face only where a wall's other
/// face runs beside it, parallel, a wall's thickness away and on one side, for its whole length
/// (the share [`PARTNER_SHARE`]), round its arcs too ([`ARC_PARTNER_SHARE`]): a wall with rounded
/// corners draws both faces round them. One
/// that isn't — an enlarged-plan callout's boundary round a stair, a core or a unit, drawn closed or
/// in pieces (each corner piece a dash running round the arc), a revision cloud, a door swing — is
/// an annotation: paired with a wall's face beside it, it made walls across corridors and in
/// stairs, and a second gap and window where it ran along an outside wall. `ents` are the objects
/// the faces come from (any other one may be the partner), `k` drawing units per inch. Returns the
/// handles of the polylines to leave out.
pub(crate) fn rounded_outlines_alone(ents: &[&std::sync::Arc<Entity>], k: f64, lim: &Limits) -> std::collections::HashSet<cadaddy_doc::Handle> {
    use std::collections::{HashMap, HashSet};
    let mut out = HashSet::new();
    if !(k.is_finite() && k > 0.0 && lim.max_thick.is_finite() && lim.max_thick > 0.0) {
        return out;
    }
    let rounded: Vec<(usize, Vec<Vec2>)> = ents
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match &e.kind {
            EntityKind::LwPolyline(p) if p.vertices.len() >= 3 && has_rounded_corner(p, k) => Some((i, path_points(p, k))),
            _ => None,
        })
        .take(MAX_ROUNDED)
        .collect();
    if rounded.is_empty() {
        return out;
    }
    // The probes along each outline: (point, direction, length it stands for, on an arc).
    let step = (PARTNER_STEP_IN * k).max(1e-9);
    let mut budget = MAX_PROBES;
    let probes: Vec<Vec<(Vec2, Vec2, f64, bool)>> = rounded
        .iter()
        .map(|(_, pts)| {
            let mut v = Vec::new();
            for (w, arc) in pts.windows(2).zip(arc_chords(pts, k)) {
                let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else { continue };
                let len = a.dist(b);
                if len <= 1e-9 || budget == 0 {
                    continue;
                }
                let n = ((len / step).ceil() as usize).clamp(1, budget);
                budget -= n;
                let u = (b - a) * (1.0 / len);
                v.extend((0..n).map(|j| (a + (b - a) * ((j as f64 + 0.5) / n as f64), u, len / n as f64, arc)));
            }
            v
        })
        .collect();
    // The other objects' straight pieces near the probes (and whether each is an arc's chord), by
    // grid cell.
    let cell = lim.max_thick.max(1e-9);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<(Vec2, Vec2, bool, usize)>> = HashMap::new();
    for p in probes.iter().flatten() {
        let (cx, cy) = key(p.0);
        for dx in -1..=1 {
            for dy in -1..=1 {
                grid.entry((cx + dx, cy + dy)).or_default();
            }
        }
    }
    let mut cells_left = MAX_PARTNER_CELLS;
    'ents: for (i, e) in ents.iter().enumerate() {
        let pieces: Vec<(Vec2, Vec2, bool)> = match &e.kind {
            EntityKind::Line(l) => vec![(l.a.xy(), l.b.xy(), false)],
            EntityKind::LwPolyline(p) => {
                let pts = path_points(p, k);
                pts.windows(2).zip(arc_chords(&pts, k)).filter_map(|(w, arc)| Some((*w.first()?, *w.get(1)?, arc))).collect()
            }
            _ => continue,
        };
        for (a, b, arc) in pieces {
            if !(a.is_finite() && b.is_finite()) || a.dist(b) <= 1e-9 {
                continue;
            }
            // The cells along it (half a cell apart), entered where a probe looks.
            let n = ((a.dist(b) / (0.5 * cell)).ceil() as usize).saturating_add(1);
            if n > cells_left {
                break 'ents;
            }
            cells_left -= n;
            let mut last = None;
            for j in 0..=n {
                let c = key(a + (b - a) * (j as f64 / n as f64));
                if last == Some(c) {
                    continue;
                }
                last = Some(c);
                if let Some(list) = grid.get_mut(&c) {
                    list.push((a, b, arc, i));
                }
            }
        }
    }
    let max_turn = PARTNER_TURN_DEG.to_radians().sin();
    for ((own, _), probes) in rounded.iter().zip(&probes) {
        // The length (all, and on its arcs) with a partner on each side: a wall's other face is on
        // one side all along (a leader or a wall's face across the corner is no partner), and
        // round an arc it is an arc too (a square corner of a wall the outline runs round is none).
        let (mut all, mut arcs) = (0.0f64, 0.0f64);
        let mut beside = [[0.0f64; 2]; 2];
        for &(p, u, w, arc) in probes {
            all += w;
            if arc {
                arcs += w;
            }
            let (cx, cy) = key(p);
            let mut sides = [(false, false); 2];
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for &(a, b, curved, i) in grid.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                        if i == *own {
                            continue;
                        }
                        let d = b - a;
                        let len = d.len();
                        if len <= 1e-9 || (d * (1.0 / len)).cross(u).abs() > max_turn {
                            continue;
                        }
                        // The nearest point on it lies across the outline, a wall's thickness off.
                        let t = ((p - a).dot(d) / (len * len)).clamp(0.0, 1.0);
                        let off = a + d * t - p;
                        let gap = off.len();
                        if (lim.min_thick..=lim.max_thick).contains(&gap)
                            && off.dot(u).abs() <= 0.5 * gap
                            && let Some(s) = sides.get_mut(usize::from(u.cross(off) < 0.0))
                        {
                            *s = (true, s.1 || curved);
                        }
                    }
                }
            }
            for (side, &(found, curved)) in sides.iter().enumerate() {
                if found && let Some(b) = beside.get_mut(side) {
                    b[0] += w;
                    if arc && curved {
                        b[1] += w;
                    }
                }
            }
        }
        let faced = all > 1e-9 && beside.iter().any(|b| b[0] >= PARTNER_SHARE * all && (arcs <= 1e-9 || b[1] >= ARC_PARTNER_SHARE * arcs));
        if !faced && let Some(e) = ents.get(*own) {
            out.insert(e.handle);
        }
    }
    out
}

/// Joins the faces of a wall drawn unit by unit (masonry blocks, each face its own piece): three or
/// more pieces on one line, about the same length, with joints of at most [`JOINT_MAX_IN`] and
/// under [`JOINT_SHARE`] of a piece between them, become one line, so the wall's one wall and not
/// a row of block-long ones. Each run keeps its first piece's layer. `k` is drawing units per
/// inch. Returns how many pieces were merged away.
pub(crate) fn join_unit_runs(segs: &mut Vec<Seg>, k: f64) -> usize {
    use std::f64::consts::PI;
    if !(k.is_finite() && k > 0.0) {
        return 0;
    }
    let (max_len, max_joint, line_tol) = (DASH_MAX_IN * k, JOINT_MAX_IN * k, 0.5 * k);
    let mut lines: std::collections::HashMap<(i64, i64), Vec<(f64, f64, usize)>> = std::collections::HashMap::new();
    for (i, sg) in segs.iter().enumerate() {
        let d = sg.b - sg.a;
        let len = d.len();
        if !(len > 1e-9 && len <= max_len) {
            continue;
        }
        let ang = d.y.atan2(d.x).rem_euclid(PI);
        let bucket = ((ang.to_degrees() * 2.0).round() as i64).rem_euclid(360);
        let u = Vec2::new((bucket as f64 / 2.0).to_radians().cos(), (bucket as f64 / 2.0).to_radians().sin());
        let off = (u.perp().dot(sg.a.mid(sg.b)) / line_tol).round() as i64;
        let (s0, s1) = minmax(u.dot(sg.a), u.dot(sg.b));
        if lines.len() < MAX_DASH_LINES || lines.contains_key(&(bucket, off)) {
            lines.entry((bucket, off)).or_default().push((s0, s1, i));
        }
    }
    // Each run: its units in order along the line, then the short pieces lying on them.
    let mut runs: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    for run in lines.values_mut() {
        runs.extend(unit_runs_on_line(run, max_joint, k));
    }
    let mut gone = vec![false; segs.len()];
    let mut merged = 0usize;
    // In a fixed order: which line a run's kept piece is doesn't depend on the map's.
    runs.sort_by_key(|r| r.0.first().copied());
    for (units, on) in &runs {
        let (Some(&first), Some(&last)) = (units.first(), units.last()) else { continue };
        let Some(end) = segs.get(last).cloned() else { continue };
        let Some(head) = segs.get(first).cloned() else { continue };
        // The far ends of the first and last pieces, as they run along the line.
        let u = (end.a.mid(end.b)) - (head.a.mid(head.b));
        let along = |p: Vec2| u.dot(p);
        let start = if along(head.a) <= along(head.b) { head.a } else { head.b };
        let stop = if along(end.a) >= along(end.b) { end.a } else { end.b };
        if let Some(h) = segs.get_mut(first) {
            h.a = start;
            h.b = stop;
            // No more one outline's side: the whole face of a wall.
            h.outline_width = f64::INFINITY;
            h.unit_run = true;
        }
        for &i in units.iter().skip(1).chain(on) {
            if let Some(g) = gone.get_mut(i).filter(|g| !**g) {
                *g = true;
                merged += 1;
            }
        }
    }
    let mut it = gone.iter();
    segs.retain(|_| !it.next().copied().unwrap_or(false));
    merged
}

/// The runs of units on one line (its pieces as `(start, end, index)` along it): each run's units
/// in order, then the pieces lying on them. Units follow each other a joint apart and about the same
/// length; a unit cut to fit (at a corner, an end or an opening) may start or end a run. A piece
/// lying on a unit (a speck, a bit of a hatch or another line on the face, the face drawn twice)
/// or a short one in the joint after it neither ends the run nor counts as a unit.
fn unit_runs_on_line(run: &mut [(f64, f64, usize)], max_joint: f64, k: f64) -> Vec<(Vec<usize>, Vec<usize>)> {
    type Piece = (f64, f64, usize);
    // Along the line; of two starting together, the longer first (a unit before a speck on it).
    run.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
    let joint = |p: Piece, s: Piece| {
        let gap = s.0 - p.1;
        gap >= 0.0 && gap <= max_joint && gap < JOINT_SHARE * (p.1 - p.0).max(s.1 - s.0)
    };
    let alike = |a: f64, b: f64| (a - b).abs() <= 0.15 * a.max(b) + 0.25 * k;
    // A unit cut to fit: longer than a joint, no longer than the run's units.
    let cut = |len: f64, unit: f64| len >= max_joint && len <= unit + 0.15 * unit + 0.25 * k;
    // A run of at least DASH_RUN units, with the cut units a joint before and after it; and
    // whether it took the piece after it.
    let finish = |cur: &[Piece], on: &[usize], before: Option<Piece>, after: Option<Piece>| -> Option<(Vec<usize>, Vec<usize>, bool)> {
        let (Some(&f), Some(&l)) = (cur.first(), cur.last()) else { return None };
        if cur.len() < DASH_RUN {
            return None;
        }
        let mut units: Vec<usize> = before.filter(|b| joint(*b, f) && cut(b.1 - b.0, f.1 - f.0)).map(|b| b.2).into_iter().collect();
        units.extend(cur.iter().map(|c| c.2));
        let took = after.filter(|a| joint(l, *a) && cut(a.1 - a.0, l.1 - l.0)).map(|a| units.push(a.2)).is_some();
        Some((units, on.to_vec(), took))
    };
    let mut out = Vec::new();
    let mut cur: Vec<Piece> = Vec::new();
    let mut on: Vec<usize> = Vec::new();
    // The piece just before `cur` began, when it stood alone (a cut unit at the run's start, maybe).
    let mut before: Option<Piece> = None;
    for &p in run.iter() {
        if let Some(&last) = cur.last() {
            let (len, unit) = (p.1 - p.0, last.1 - last.0);
            if p.1 <= last.1 + 0.25 * k || (len < 0.5 * unit && p.1 <= last.1 + max_joint) {
                on.push(p.2);
                continue;
            }
            if joint(last, p) && alike(unit, len) {
                cur.push(p);
                continue;
            }
            // The run ends here (taking this piece when it's a cut unit).
            let lone = cur.first().copied().filter(|_| cur.len() == 1);
            let done = finish(&cur, &on, before, Some(p));
            cur.clear();
            on.clear();
            before = None;
            match done {
                Some((units, specks, took)) => {
                    out.push((units, specks));
                    if took {
                        continue;
                    }
                }
                None => before = lone,
            }
        }
        cur.push(p);
    }
    if let Some((units, specks, _)) = finish(&cur, &on, before, None) {
        out.push((units, specks));
    }
    out
}

/// The lines of the runs [`join_unit_runs`] joins: each wall face drawn unit by unit, end to end.
pub(crate) fn unit_run_lines(segs: &[Seg], k: f64) -> Vec<(Vec2, Vec2)> {
    let mut joined = segs.to_vec();
    if join_unit_runs(&mut joined, k) == 0 {
        return Vec::new();
    }
    // A run is longer than any piece of one. (The pieces as they were, looked up by their ends:
    // a plan of a whole storey has hundreds of thousands, each run checked against them all
    // would take hours.)
    let bits = |p: Vec2| ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits());
    let drawn: std::collections::HashSet<_> = segs.iter().map(|o| (bits(o.a), bits(o.b))).collect();
    joined.iter().filter(|g| g.a.dist(g.b) > DASH_MAX_IN * k && !drawn.contains(&(bits(g.a), bits(g.b)))).map(|g| (g.a, g.b)).collect()
}

/// Drops the pairs a thin outline's side makes with another wall's face. A side of a closed
/// outline thinner than any wall (a trim piece, a shelf or a jamb drawn beside a wall) paired
/// with a line that is already the face of a wall on its far side is no wall: one line can't be
/// a wall's face on both of its sides, so the space between them is air the plan leaves open.
/// A thin outline's side paired with a line that bounds no other wall stays (real faces are drawn
/// as thin closed outlines too), and so does one whose far wall has a thin outline's side for a
/// face itself (two walls drawn with thin finish layers, side by side). Returns how many were
/// dropped.
pub(crate) fn drop_sliver_pairs(segs: &[Seg], found: &mut Vec<Pair>, lim: &Limits) -> usize {
    let thin = |i: usize| segs.get(i).is_some_and(|s| s.outline_width < lim.min_thick);
    if !found.iter().any(|p| thin(p.faces[0]) || thin(p.faces[1])) {
        return 0;
    }
    // Which pairs each line is a face of.
    let mut by_face: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (k, p) in found.iter().enumerate() {
        for f in p.faces {
            by_face.entry(f).or_default().push(k);
        }
    }
    let mut drop = vec![false; found.len()];
    for (k, p) in found.iter().enumerate() {
        for (t, f) in [(p.faces[0], p.faces[1]), (p.faces[1], p.faces[0])] {
            if !thin(t) {
                continue;
            }
            let (Some(ts), Some(fs)) = (segs.get(t), segs.get(f)) else { continue };
            let here = side_of(fs, ts);
            let far_wall = by_face.get(&f).into_iter().flatten().any(|&q| {
                q != k
                    && found.get(q).is_some_and(|qp| {
                        let other = if qp.faces[0] == f { qp.faces[1] } else { qp.faces[0] };
                        !thin(other) && segs.get(other).is_some_and(|os| side_of(fs, os) * here < 0.0) && run_overlap(p, qp) > 0.5 * p.length
                    })
            });
            if far_wall {
                drop[k] = true;
                break;
            }
        }
    }
    let before = found.len();
    let mut it = drop.iter();
    found.retain(|_| !it.next().copied().unwrap_or(false));
    before - found.len()
}

/// The side of the line `f` a segment's middle is on (+1 / −1, 0 on it).
fn side_of(f: &Seg, s: &Seg) -> f64 {
    let d = f.b - f.a;
    let len = d.len();
    if len <= 1e-12 {
        return 0.0;
    }
    let v = d.cross(s.a.mid(s.b) - f.a) / len;
    if v.abs() <= 1e-9 { 0.0 } else { v.signum() }
}

/// How far two pairs run side by side along the first one's centreline.
fn run_overlap(p: &Pair, q: &Pair) -> f64 {
    let len = p.c0.dist(p.c1);
    if len <= 1e-12 {
        return 0.0;
    }
    let u = (p.c1 - p.c0) * (1.0 / len);
    let (a, b) = minmax(u.dot(q.c0 - p.c0), u.dot(q.c1 - p.c0));
    (b.min(len) - a.max(0.0)).max(0.0)
}

/// Drops the pairs that are the air between two walls (Q6583): a pair each of whose faces is
/// also the face of another pair on its far side, along over half of it, has a wall against it
/// on both sides. One line can't be a wall's face on both of its sides, so the space between
/// those two walls (a chase, the gap between back-to-back walls, the stripe between two rows of
/// parallel linework) is no wall. A line in the middle of one wall (two wythes, a finish line)
/// pairs with the far faces too, so the walls either side of it keep their faces; only the one
/// walled in on both sides goes. Returns how many were dropped.
pub(crate) fn drop_air_between(segs: &[Seg], found: &mut Vec<Pair>) -> usize {
    if found.len() < 3 {
        return 0;
    }
    let mut by_face: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (k, p) in found.iter().enumerate() {
        for f in p.faces {
            by_face.entry(f).or_default().push(k);
        }
    }
    let walled = |k: usize, p: &Pair, f: usize, other: usize| {
        let (Some(fs), Some(os)) = (segs.get(f), segs.get(other)) else { return false };
        let here = side_of(fs, os);
        here != 0.0
            && by_face.get(&f).into_iter().flatten().any(|&q| {
                q != k
                    && found.get(q).is_some_and(|qp| {
                        let far = if qp.faces[0] == f { qp.faces[1] } else { qp.faces[0] };
                        segs.get(far).is_some_and(|s| side_of(fs, s) * here < 0.0) && run_overlap(p, qp) > 0.5 * p.length
                    })
            })
    };
    let drop: Vec<bool> =
        found.iter().enumerate().map(|(k, p)| walled(k, p, p.faces[0], p.faces[1]) && walled(k, p, p.faces[1], p.faces[0])).collect();
    let before = found.len();
    let mut it = drop.iter();
    found.retain(|_| !it.next().copied().unwrap_or(false));
    before - found.len()
}

/// Closed outlines looked at for casework, at most (hostile drawings).
const MAX_CASEWORK_OUTLINES: usize = 200_000;
/// A casework or equipment outline has at most this many corners (a counter, an appliance, a
/// cabinet run with a notch); more is a room's or a building's outline.
const MAX_CASEWORK_CORNERS: usize = 64;

/// The least width of the outline `pts` across any of its sides' directions (a rectangle's short
/// side). Infinite for no outline.
fn least_width(pts: &[Vec2]) -> f64 {
    let mut best = f64::INFINITY;
    for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
        let d = *b - *a;
        let len = d.len();
        if !(len > 1e-9 && len.is_finite()) {
            continue;
        }
        let n = d.perp() * (1.0 / len);
        let (lo, hi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(n.dot(*p)), hi.max(n.dot(*p))));
        best = best.min(hi - lo);
    }
    best
}

/// The closed straight outlines among `ents` deeper than any wall (`lim.max_thick`) and at most
/// `max_depth` deep (drawing units) across their narrowest side: a counter, a cabinet run, an
/// appliance or a piece of equipment drawn on the plan (Q6583). Each its corners.
pub(crate) fn casework_outlines(ents: &[&std::sync::Arc<Entity>], lim: &Limits, max_depth: f64) -> Vec<Vec<Vec2>> {
    let mut out = Vec::new();
    for e in ents {
        if out.len() >= MAX_CASEWORK_OUTLINES {
            break;
        }
        let EntityKind::LwPolyline(p) = &e.kind else { continue };
        if !p.vertices.iter().all(|v| v.bulge == 0.0) {
            continue;
        }
        let mut pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
        let ends_at_start = pts.len() >= 4 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9);
        if ends_at_start {
            pts.pop();
        } else if !p.closed {
            continue;
        }
        if pts.len() < 3 || pts.len() > MAX_CASEWORK_CORNERS || !pts.iter().all(|q| q.is_finite()) {
            continue;
        }
        let w = least_width(&pts);
        if w > lim.max_thick && w <= max_depth {
            out.push(pts);
        }
    }
    out
}

/// Drops the pairs inside a casework or equipment outline ([`casework_outlines`], Q6583): a
/// counter's edge and the line of its top or its sink a few inches in, an appliance's outline and
/// its inner outline, pair up like a wall's faces, but a pair whose centreline runs inside an
/// outline deeper than any wall and no deeper than casework is the thing drawn there, no wall.
/// A pair of two of the outline's own sides stays (a wall body drawn as one outline, a U round a
/// closet), and so does one whose centreline runs along the outline (a room's or a corridor's
/// area outline drawn on its walls' centrelines). Returns how many were dropped.
pub(crate) fn drop_casework_pairs(segs: &[Seg], found: &mut Vec<Pair>, outlines: &[Vec<Vec2>], k: f64) -> usize {
    if found.is_empty() || outlines.is_empty() || !(k.is_finite() && k > 0.0) {
        return 0;
    }
    let bounds = |o: &Vec<Vec2>| {
        o.iter()
            .fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), p| (lo.min(*p), hi.max(*p)))
    };
    let ix = CellIndex::new(24.0 * k, outlines.iter().map(bounds));
    let tol = 0.1 * k;
    // Whether the segment is one of the outline's sides (both ends and its middle on it).
    let on_outline = |s: &Seg, o: &[Vec2]| {
        let on = |q: Vec2| o.iter().zip(o.iter().cycle().skip(1)).any(|(a, b)| seg_point_dist(q, *a, *b) <= tol);
        on(s.a) && on(s.b) && on(s.a.mid(s.b))
    };
    let drop: Vec<bool> = found
        .iter()
        .map(|p| {
            let probes = [p.c0 + (p.c1 - p.c0) * 0.1, p.c0.mid(p.c1), p.c0 + (p.c1 - p.c0) * 0.9];
            let (lo, hi) = (p.c0.min(p.c1), p.c0.max(p.c1));
            ix.near(lo, hi).into_iter().filter_map(|i| outlines.get(i)).any(|o| {
                // Inside it, not on it (an area outline drawn on the walls' centrelines).
                let margin = 0.25 * p.thickness;
                let off_edge = |q: Vec2| o.iter().zip(o.iter().cycle().skip(1)).all(|(a, b)| seg_point_dist(q, *a, *b) >= margin);
                probes.iter().all(|&q| cadaddy_geom::point_in_polygon(o, q) && off_edge(q))
                    && !p.faces.iter().all(|&f| segs.get(f).is_some_and(|s| on_outline(s, o)))
            })
        })
        .collect();
    let before = found.len();
    let mut it = drop.iter();
    found.retain(|_| !it.next().copied().unwrap_or(false));
    before - found.len()
}

/// Distance from `p` to the segment `a`–`b`.
fn seg_point_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 1e-18 { ((p - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t)
}

/// A symbol's outline is at most this deep across the pair it holds, inches (a tub, a counter, a
/// through-wall unit with its sleeve): a pair closed off by lines running further is closed off
/// by other walls' faces.
const SYMBOL_DEPTH_MAX_IN: f64 = 96.0;
/// How far past a pair's end the outline holding it may close it off, inches (a tub's rounded
/// corner and rim beyond the straight of its basin).
const CAP_REACH_IN: f64 = 12.0;
/// How far a wall may stop short of the next one on its line, inches: an opening between them.
const OPENING_REACH_IN: f64 = 72.0;
/// Marks looked at, at most (hostile drawings).
const MAX_MARKS: usize = 1_000_000;
/// Cells one item of a [`CellIndex`] is filed under, at most; a bigger one is looked at always.
const MAX_ITEM_CELLS: i64 = 400;

/// Something drawn that a symbol's outline holds and a wall's doesn't (Q6423): lettering (its
/// middle), a fill, a curve (a drain, a basin's rim) or a closed inner outline (a basin, the
/// openings of a grille). Its extents on the plan.
pub(crate) struct Mark {
    pub lo: Vec2,
    pub hi: Vec2,
    /// A fill (hatch or solid): it may fill the outline right to its sides.
    pub fill: bool,
}

/// The [`Mark`]s among a plan's objects. `k` is drawing units per inch: a closed outline or a
/// curve under ¼" (a speck of a stipple) is no mark.
pub(crate) fn symbol_marks(d: &Drawing, ents: &[&std::sync::Arc<Entity>], k: f64) -> Vec<Mark> {
    let least = 0.25 * k;
    let mut out = Vec::new();
    for e in ents {
        if out.len() >= MAX_MARKS {
            break;
        }
        // (kind: 0 lettering, 1 fill, 2 curve or outline)
        let kind = match &e.kind {
            EntityKind::Text(_) | EntityKind::MText(_) | EntityKind::AttDef(_) => 0,
            EntityKind::Hatch(_) | EntityKind::Solid(_) | EntityKind::Trace(_) => 1,
            EntityKind::Circle(_) | EntityKind::Arc(_) | EntityKind::Ellipse(_) => 2,
            EntityKind::LwPolyline(p) => {
                let ends_at_start = p.vertices.len() >= 4 && p.vertices.first().zip(p.vertices.last()).is_some_and(|(a, b)| a.p.dist(b.p) <= 1e-9);
                if !(p.closed || ends_at_start) || p.vertices.len() < 3 {
                    continue;
                }
                2
            }
            _ => continue,
        };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() || !b.min.is_finite() || !b.max.is_finite() {
            continue;
        }
        let size = b.max - b.min;
        match kind {
            0 => {
                let c = b.center();
                out.push(Mark { lo: c, hi: c, fill: false });
            }
            1 => out.push(Mark { lo: b.min, hi: b.max, fill: true }),
            _ if size.x.min(size.y) >= least && size.x.max(size.y) >= 4.0 * least => out.push(Mark { lo: b.min, hi: b.max, fill: false }),
            _ => {}
        }
    }
    out
}

/// Items (by their extents) filed by grid cell, to find the ones near a place.
struct CellIndex {
    cell: f64,
    cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
    /// Items over [`MAX_ITEM_CELLS`] cells: near everything.
    wide: Vec<usize>,
}

impl CellIndex {
    fn new<I: IntoIterator<Item = (Vec2, Vec2)>>(cell: f64, items: I) -> CellIndex {
        let mut ix = CellIndex { cell, cells: std::collections::HashMap::new(), wide: Vec::new() };
        for (i, (lo, hi)) in items.into_iter().enumerate() {
            let ((x0, y0), (x1, y1)) = (ix.at(lo), ix.at(hi));
            if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_ITEM_CELLS {
                ix.wide.push(i);
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    ix.cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        ix
    }

    fn at(&self, p: Vec2) -> (i64, i64) {
        let c = |v: f64| (v / self.cell).floor().clamp(-1e15, 1e15) as i64;
        (c(p.x), c(p.y))
    }

    /// The items whose cells meet the box `lo`–`hi`, each once, in order.
    fn near(&self, lo: Vec2, hi: Vec2) -> Vec<usize> {
        let ((x0, y0), (x1, y1)) = (self.at(lo), self.at(hi));
        let mut out = self.wide.clone();
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) <= MAX_ITEM_CELLS * 4 {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    out.extend(self.cells.get(&(x, y)).into_iter().flatten());
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// A pair's frame: along its centreline from `c0` (`s`) and across it (`v`).
#[derive(Clone, Copy)]
struct Frame {
    c0: Vec2,
    u: Vec2,
    n: Vec2,
    len: f64,
}

impl Frame {
    fn of(p: &Pair) -> Option<Frame> {
        let len = p.c0.dist(p.c1);
        if !(len > 1e-9 && len.is_finite() && p.thickness.is_finite()) {
            return None;
        }
        let u = (p.c1 - p.c0) * (1.0 / len);
        Some(Frame { c0: p.c0, u, n: u.perp(), len })
    }

    fn sv(&self, q: Vec2) -> (f64, f64) {
        (self.u.dot(q - self.c0), self.n.dot(q - self.c0))
    }
}

/// The outline a pair lies in: from `s0` to `s1` along it, `v0` to `v1` across it.
#[derive(Clone, Copy)]
struct SymbolBox {
    f: Frame,
    s0: f64,
    s1: f64,
    v0: f64,
    v1: f64,
}

impl SymbolBox {
    /// Whether `q` is in the box grown by `m` (shrunk, when negative).
    fn holds(&self, q: Vec2, m: f64) -> bool {
        let (s, v) = self.f.sv(q);
        s >= self.s0 - m && s <= self.s1 + m && v >= self.v0 - m && v <= self.v1 + m
    }

    /// Its extents on the plan.
    fn bounds(&self) -> (Vec2, Vec2) {
        let f = &self.f;
        let at = |s: f64, v: f64| f.c0 + f.u * s + f.n * v;
        let pts = [at(self.s0, self.v0), at(self.s0, self.v1), at(self.s1, self.v0), at(self.s1, self.v1)];
        let lo = pts.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| a.min(*p));
        let hi = pts.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| a.max(*p));
        (lo, hi)
    }
}

/// The line closing a pair off at one end: a line across both its faces (three quarters of the
/// way at least) at most [`CAP_REACH_IN`] past the end and an inch short of it, drawn in one or
/// more pieces; the nearest. Or, with no such line, both faces stopping there (a print may leave
/// an outline's side out). Where along the pair it stands, and how far across it runs either way
/// (`v` from, to).
fn pair_cap(segs: &[Seg], near: &CellIndex, p: &Pair, f: &Frame, at_end: bool, k: f64) -> Option<(f64, f64, f64)> {
    let h = p.thickness / 2.0;
    let (inward, outward) = (k, CAP_REACH_IN * k);
    let s_end = if at_end { f.len } else { 0.0 };
    let (lo, hi) = if at_end { (s_end - inward, s_end + outward) } else { (s_end - outward, s_end + inward) };
    let e = f.c0 + f.u * s_end;
    let r = outward + h + k;
    // The pieces across the pair there: where each stands along it, and its span across.
    let mut across: Vec<(f64, f64, f64)> = Vec::new();
    for i in near.near(e - Vec2::new(r, r), e + Vec2::new(r, r)) {
        if p.faces.contains(&i) {
            continue;
        }
        let Some(sg) = segs.get(i) else { continue };
        let d = sg.b - sg.a;
        let l = d.len();
        if l <= 1e-9 || (f.u.dot(d) / l).abs() > 0.5 {
            continue;
        }
        let ((sa, va), (sb, vb)) = (f.sv(sg.a), f.sv(sg.b));
        if sa.min(sb) < lo || sa.max(sb) > hi {
            continue;
        }
        across.push(((sa + sb) / 2.0, va.min(vb), va.max(vb)));
    }
    across.sort_by(|a, b| a.0.total_cmp(&b.0));
    let line_tol = 0.5 * k;
    let mut best: Option<(f64, f64, f64)> = None;
    let mut i = 0;
    while i < across.len() {
        // The pieces on one line across.
        let mut j = i + 1;
        while across.get(j).zip(across.get(j - 1)).is_some_and(|(b, a)| b.0 - a.0 <= line_tol) {
            j += 1;
        }
        let Some(line) = across.get(i..j) else { break };
        let s = line.iter().map(|x| x.0).sum::<f64>() / line.len() as f64;
        let mut spans: Vec<(f64, f64)> = line.iter().map(|x| (x.1, x.2)).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut run: Option<(f64, f64)> = None;
        for (a, b) in spans.into_iter().chain(std::iter::once((f64::INFINITY, f64::INFINITY))) {
            match run {
                Some((r0, r1)) if a <= r1 + line_tol => run = Some((r0, r1.max(b))),
                Some((r0, r1)) => {
                    let covers = r1.min(h) - r0.max(-h);
                    if covers >= 0.75 * p.thickness && best.is_none_or(|bst| (s - s_end).abs() < (bst.0 - s_end).abs()) {
                        best = Some((s, r0, r1));
                    }
                    run = Some((a, b));
                }
                None => run = Some((a, b)),
            }
        }
        i = j;
    }
    // Both faces stopping there close it all the same.
    let stops = |i: usize| {
        segs.get(i).is_some_and(|sg| {
            let (sa, sb) = (f.u.dot(sg.a - f.c0), f.u.dot(sg.b - f.c0));
            let s = if at_end { sa.max(sb) } else { sa.min(sb) };
            (s - s_end).abs() <= inward
        })
    };
    best.or_else(|| (stops(p.faces[0]) && stops(p.faces[1])).then_some((s_end, -h, h)))
}

/// The outline holding a pair when it is a symbol's (Q6423): closed off at both ends
/// ([`pair_cap`]), no deeper than [`SYMBOL_DEPTH_MAX_IN`], with a [`Mark`] inside (a fill may fill
/// it to its sides). A wall's lines hold none of these; a masonry wall's faces drawn unit by unit
/// hold the units' cores, and are no symbol's.
fn symbol_box(segs: &[Seg], near: &CellIndex, marks: &[Mark], marks_near: &CellIndex, p: &Pair, k: f64) -> Option<SymbolBox> {
    // A face drawn unit by unit is masonry's, its cores no symbol's marks.
    if p.faces.iter().any(|&i| segs.get(i).is_some_and(|s| s.unit_run)) {
        return None;
    }
    let f = Frame::of(p)?;
    let h = p.thickness / 2.0;
    let (s0, a0, b0) = pair_cap(segs, near, p, &f, false, k)?;
    let (s1, a1, b1) = pair_cap(segs, near, p, &f, true, k)?;
    let (v0, v1) = ((-h).min(a0.max(a1)), h.max(b0.min(b1)));
    if v1 - v0 > SYMBOL_DEPTH_MAX_IN * k || s1 <= s0 {
        return None;
    }
    let bx = SymbolBox { f, s0, s1, v0, v1 };
    let m = 0.5 * k;
    let (lo, hi) = bx.bounds();
    let corners = |mk: &Mark| [mk.lo, Vec2::new(mk.lo.x, mk.hi.y), Vec2::new(mk.hi.x, mk.lo.y), mk.hi];
    let held = marks_near.near(lo, hi).into_iter().filter_map(|i| marks.get(i)).any(|mk| {
        let grow = if mk.fill { m } else { -m };
        corners(mk).iter().all(|&q| bx.holds(q, grow))
    });
    held.then_some(bx)
}

/// Whether `q` reads the same wall as `p` another way: parallel, on its line within half the
/// thicker one, over half the shorter.
fn same_reading(p: &Pair, q: &Pair) -> bool {
    let (Some(f), Some(g)) = (Frame::of(p), Frame::of(q)) else { return false };
    if f.u.cross(g.u).abs() > 0.035 || f.n.dot(q.c0.mid(q.c1) - p.c0).abs() > p.thickness.max(q.thickness) / 2.0 {
        return false;
    }
    let (a, b) = (f.u.dot(q.c0 - p.c0), f.u.dot(q.c1 - p.c0));
    b.max(a).min(f.len) - a.min(b).max(0.0) > 0.5 * f.len.min(g.len)
}

/// Whether the pair `p` is part of the walls through `q`: an end of it in `q` (a corner or a
/// tee), or `q` on its line beyond an end, an opening's width at most away, much as thick.
fn joins(p: &Pair, f: &Frame, q: &Pair, k: f64) -> bool {
    let Some(g) = Frame::of(q) else { return false };
    let cross = f.u.cross(g.u).abs();
    if cross >= 0.34 {
        let reach = q.thickness / 2.0 + (2.0 * k).max(0.5 * p.thickness);
        return [p.c0, p.c1].iter().any(|&e| {
            let t = g.u.dot(e - q.c0).clamp(0.0, g.len);
            e.dist(q.c0 + g.u * t) <= reach
        });
    }
    if cross > 0.035 || f.n.dot(q.c0.mid(q.c1) - p.c0).abs() > p.thickness.max(q.thickness) / 2.0 {
        return false;
    }
    let (thin, thick) = (p.thickness.min(q.thickness), p.thickness.max(q.thickness));
    if thick > 1.5 * thin {
        return false;
    }
    let (a, b) = (f.u.dot(q.c0 - p.c0), f.u.dot(q.c1 - p.c0));
    let gap = (a.min(b) - f.len).max(-a.max(b));
    (-2.0 * k..=OPENING_REACH_IN * k).contains(&gap)
}

/// Drops the pairs read off symbols (Q6423): equipment and fixtures drawn on the plan (a
/// through-wall unit's outline and grille, a tub's front and basin, a counter round its sink, a
/// tag's frame round its number) pair up like walls' faces. A pair closed off at both ends by an
/// outline that holds lettering, a fill, a curve or an inner outline ([`symbol_box`]) is a
/// symbol's when neither it nor any pair inside that outline joins a wall outside it (an end in
/// another wall, a wall on its line beyond an end): then none of those is a wall, nor the other
/// readings of them with a face inside that join no wall. Then a symbol's line paired with a
/// line that is a wall's face on its far side, or with one that joins no wall, is no wall either.
/// Walls join other walls or the shell; the symbols are left to the equipment and plumbing
/// readers. `marks` are the plan's
/// [`symbol_marks`]; `k` is drawing units per inch. Returns how many pairs were dropped.
pub(crate) fn drop_symbol_pairs(segs: &[Seg], found: &mut Vec<Pair>, marks: &[Mark], k: f64) -> usize {
    if found.is_empty() || marks.is_empty() || !(k.is_finite() && k > 0.0) {
        return 0;
    }
    let cell = 24.0 * k;
    let seg_ix = CellIndex::new(cell, segs.iter().map(|s| (s.a.min(s.b), s.a.max(s.b))));
    let mark_ix = CellIndex::new(cell, marks.iter().map(|m| (m.lo, m.hi)));
    let pair_ix = CellIndex::new(
        cell,
        found.iter().map(|p| {
            let h = Vec2::new(p.thickness / 2.0, p.thickness / 2.0);
            (p.c0.min(p.c1) - h, p.c0.max(p.c1) + h)
        }),
    );
    let m = 0.5 * k;
    let face_in = |bx: &SymbolBox, i: usize| segs.get(i).is_some_and(|s| bx.holds(s.a, m) && bx.holds(s.b, m));
    let inside = |bx: &SymbolBox, q: &Pair| face_in(bx, q.faces[0]) && face_in(bx, q.faces[1]);
    let mut drop = vec![false; found.len()];
    let mut boxes: Vec<SymbolBox> = Vec::new();
    for (i, p) in found.iter().enumerate() {
        if drop.get(i).copied().unwrap_or(true) {
            continue;
        }
        let Some(bx) = symbol_box(segs, &seg_ix, marks, &mark_ix, p, k) else { continue };
        // The symbol: the pairs inside its outline, and the other readings of those with a face
        // inside it.
        let (lo, hi) = bx.bounds();
        let near = pair_ix.near(lo - Vec2::new(cell, cell), hi + Vec2::new(cell, cell));
        let mut members: Vec<usize> = near.iter().copied().filter(|&j| j == i || found.get(j).is_some_and(|q| inside(&bx, q))).collect();
        if !members.contains(&i) {
            members.push(i);
        }
        let readings: Vec<usize> = near
            .iter()
            .copied()
            .filter(|j| !members.contains(j))
            .filter(|&j| {
                found.get(j).is_some_and(|q| {
                    (face_in(&bx, q.faces[0]) || face_in(&bx, q.faces[1])) && members.iter().filter_map(|&x| found.get(x)).any(|r| same_reading(r, q))
                })
            })
            .collect();
        // A wall outside the outline that one of them joins: the outline is a wall's. A reading
        // that joins one is that wall's (its face runs along the symbol), and stays.
        let joins_out = |a: usize| {
            let (Some(pa), Some(fa)) = (found.get(a), found.get(a).and_then(Frame::of)) else { return false };
            let reach = Vec2::new(OPENING_REACH_IN * k + pa.thickness, OPENING_REACH_IN * k + pa.thickness);
            pair_ix
                .near(pa.c0.min(pa.c1) - reach, pa.c0.max(pa.c1) + reach)
                .into_iter()
                .filter(|j| !members.contains(j) && !readings.contains(j))
                .filter_map(|j| found.get(j))
                .any(|q| !inside(&bx, q) && joins(pa, &fa, q, k))
        };
        if members.iter().any(|&a| joins_out(a)) {
            continue;
        }
        let kept: Vec<usize> = readings.iter().copied().filter(|&a| joins_out(a)).collect();
        for j in members.into_iter().chain(readings.into_iter().filter(|j| !kept.contains(j))) {
            if let Some(d) = drop.get_mut(j) {
                *d = true;
            }
        }
        boxes.push(bx);
    }
    // A symbol's line paired with a line that is a wall's face on its far side (the unit's
    // outline and the glazing line of the window it stands under): one line can't be a wall's
    // face on both sides, so the space between is the room's.
    if !boxes.is_empty() {
        let box_ix = CellIndex::new(cell, boxes.iter().map(SymbolBox::bounds));
        let mut by_face: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
        for (j, q) in found.iter().enumerate().filter(|(j, _)| !drop.get(*j).copied().unwrap_or(true)) {
            for f in q.faces {
                by_face.entry(f).or_default().push(j);
            }
        }
        let mut beside = Vec::new();
        for (j, q) in found.iter().enumerate().filter(|(j, _)| !drop.get(*j).copied().unwrap_or(true)) {
            let h = Vec2::new(q.thickness, q.thickness);
            let near = box_ix.near(q.c0.min(q.c1) - h, q.c0.max(q.c1) + h);
            for (sym, wall) in [(q.faces[0], q.faces[1]), (q.faces[1], q.faces[0])] {
                let symbol_line = near.iter().filter_map(|&b| boxes.get(b)).any(|bx| face_in(bx, sym) && !face_in(bx, wall));
                let (Some(ss), Some(ws)) = (segs.get(sym), segs.get(wall)) else { continue };
                if !symbol_line {
                    continue;
                }
                let here = side_of(ws, ss);
                // The walls on the far side, along this pair (the wall may be found in pieces).
                let Some(f) = Frame::of(q) else { continue };
                let mut along: Vec<(f64, f64)> = by_face
                    .get(&wall)
                    .into_iter()
                    .flatten()
                    .filter(|&&r| r != j)
                    .filter_map(|&r| found.get(r))
                    .filter(|rp| {
                        let other = if rp.faces[0] == wall { rp.faces[1] } else { rp.faces[0] };
                        segs.get(other).is_some_and(|os| side_of(ws, os) * here < 0.0)
                    })
                    .map(|rp| {
                        let (a, b) = minmax(f.u.dot(rp.c0 - q.c0), f.u.dot(rp.c1 - q.c0));
                        (a.max(0.0), b.min(f.len))
                    })
                    .filter(|(a, b)| b > a)
                    .collect();
                along.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (mut covered, mut reach) = (0.0, f64::NEG_INFINITY);
                for (a, b) in along {
                    covered += (b - a.max(reach)).max(0.0);
                    reach = reach.max(b);
                }
                // Or it joins no wall: a symbol's line and a line by it (glazing across the
                // opening the unit stands in), no wall's piece.
                let walled = || {
                    let reach = Vec2::new(OPENING_REACH_IN * k + q.thickness, OPENING_REACH_IN * k + q.thickness);
                    pair_ix
                        .near(q.c0.min(q.c1) - reach, q.c0.max(q.c1) + reach)
                        .into_iter()
                        .filter(|&r| r != j && !drop.get(r).copied().unwrap_or(true))
                        .filter_map(|r| found.get(r))
                        .any(|r| joins(q, &f, r, k))
                };
                if covered > 0.5 * f.len || !walled() {
                    beside.push(j);
                    break;
                }
            }
        }
        for j in beside {
            if let Some(d) = drop.get_mut(j) {
                *d = true;
            }
        }
    }
    let before = found.len();
    let mut it = drop.iter();
    found.retain(|_| !it.next().copied().unwrap_or(false));
    before - found.len()
}

/// Drops the pairs of `found` held in a symbol's outline ([`symbol_box`]) with a mark of `marks`
/// inside that is no fill (a basin's or a sink's rim, a faucet, lettering), whatever they join: a
/// fixture or a cabinet drawn against a wall stands at its end or beside it, so joining a wall
/// shows nothing about these (Q6276). A fill is left out: a wall's poché fills its outline. For
/// pairs already known to be no wall's but a piece of one (a screened pair in line with a wall's
/// end); [`drop_symbol_pairs`] is the test for walls at large. Returns how many were dropped.
pub(crate) fn drop_held_symbols(segs: &[Seg], found: &mut Vec<Pair>, marks: &[Mark], k: f64) -> usize {
    let marks: Vec<Mark> = marks.iter().filter(|m| !m.fill).map(|m| Mark { lo: m.lo, hi: m.hi, fill: false }).collect();
    if found.is_empty() || marks.is_empty() || !(k.is_finite() && k > 0.0) {
        return 0;
    }
    let cell = 24.0 * k;
    let seg_ix = CellIndex::new(cell, segs.iter().map(|s| (s.a.min(s.b), s.a.max(s.b))));
    let mark_ix = CellIndex::new(cell, marks.iter().map(|m| (m.lo, m.hi)));
    let before = found.len();
    found.retain(|p| symbol_box(segs, &seg_ix, &marks, &mark_ix, p, k).is_none());
    before - found.len()
}

/// Two faces measured as a wall: the gap between their lines, their overlap and the centreline.
struct FacePair {
    gap: f64,
    length: f64,
    c0: Vec2,
    c1: Vec2,
}

/// Two nearly parallel faces as a wall when their lines are `min_thick..max_thick` apart and
/// they overlap by at least `min_len` (and 1½ times the gap), measured along their mean direction:
/// (the pair, true). With `squat_min`, a pair overlapping by at least that but less than a wall
/// needs comes back too: (the pair, false).
fn face_pair(s1: &Seg, s2: &Seg, lim: &Limits, squat_min: Option<f64>) -> Option<(FacePair, bool)> {
    let d1 = (s1.b - s1.a).normalized();
    let mut d2 = (s2.b - s2.a).normalized();
    if d1.dot(d2) < 0.0 {
        d2 = d2 * -1.0;
    }
    let u = (d1 + d2).normalized();
    if !u.is_finite() || u.len() < 0.5 {
        return None;
    }
    let n = Vec2::new(-u.y, u.x);
    let (a0, a1) = minmax(u.dot(s1.a), u.dot(s1.b));
    let (b0, b1) = minmax(u.dot(s2.a), u.dot(s2.b));
    let (lo, hi) = (a0.max(b0), a1.min(b1));
    // Each face's line across `n` at a point `t` along `u`.
    let across = |s: &Seg, d: Vec2, t: f64| {
        let along = u.dot(d);
        n.dot(s.a) + (t - u.dot(s.a)) * n.dot(d) / if along.abs() > 1e-12 { along } else { 1.0 }
    };
    let tm = (lo + hi) / 2.0;
    let gap = (across(s2, d2, tm) - across(s1, d1, tm)).abs();
    let length = hi - lo;
    if !(lim.min_thick..=lim.max_thick).contains(&gap) || !length.is_finite() {
        return None;
    }
    let full = length >= lim.min_len.max(gap * 1.5);
    if !full && squat_min.is_none_or(|m| length < m) {
        return None;
    }
    let mid = |t: f64| (across(s1, d1, t) + across(s2, d2, t)) / 2.0;
    Some((FacePair { gap, length, c0: u * lo + n * mid(lo), c1: u * hi + n * mid(hi) }, full))
}

fn minmax(a: f64, b: f64) -> (f64, f64) {
    if a <= b { (a, b) } else { (b, a) }
}

pub(super) fn run_walls(s: &mut Session, p: &Value) -> Result<Value> {
    let (d, ents) = objects(s)?;
    let mut lim = Limits::default_for(d);
    let num = |k: &str| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 0.0);
    if let Some(v) = num("minThickness") {
        lim.min_thick = v;
    }
    if let Some(v) = num("maxThickness") {
        lim.max_thick = v;
    }
    if let Some(v) = num("minLength") {
        lim.min_len = v;
    }
    let mut segs = segments(&ents);
    if let Some(pat) = str_param(p, "layers").filter(|x| !x.trim().is_empty()) {
        segs.retain(|g| pat.split(',').any(|q| crate::cmd::qselect::wildcard(q.trim(), &g.layer)));
    }
    let items: Vec<Value> = pairs(d, &segs, &lim)
        .into_iter()
        .map(|w| json!({"layer": w.layer, "centerline": [pt(w.c0), pt(w.c1)], "thickness": round(w.thickness), "length": round(w.length), key::CONFIDENCE: round(w.confidence)}))
        .collect();
    Ok(page(items, p))
}

// ---------------- plan.openings ----------------

/// A door or window found in the plan.
pub(crate) struct Opening {
    pub kind: &'static str,
    /// A door swing's hinge (the arc's centre) or a block's insertion point.
    pub at: Vec2,
    pub width: f64,
    pub layer: String,
    pub handle: cadaddy_doc::Handle,
    /// A door swing's degrees and the arc's two ends.
    pub swing: Option<(f64, [Vec2; 2])>,
    pub block: Option<String>,
    pub confidence: f64,
    /// A swing whose leaf is drawn too (a line from the hinge to an end of the arc).
    pub leaf: bool,
    /// The arc's end the drawn leaf reaches: the door's open end (the other one is where it
    /// shuts).
    pub open_end: Option<Vec2>,
}

/// The end of a swing (hinged at `c`, its arc ending at `ends`) its leaf is drawn to: a line
/// from the hinge to that end, within `tol`. A leaf drawn as a thin outline has a side along it.
/// Whether a leaf is drawn at all, and the end when it is drawn to one only.
fn leaf_end(segs: &[Seg], c: Vec2, ends: [Vec2; 2], tol: f64) -> (bool, Option<Vec2>) {
    let to = |e: Vec2| segs.iter().any(|g| (g.a.dist(c) < tol && g.b.dist(e) < tol) || (g.b.dist(c) < tol && g.a.dist(e) < tol));
    match (to(ends[0]), to(ends[1])) {
        (true, false) => (true, Some(ends[0])),
        (false, true) => (true, Some(ends[1])),
        (a, b) => (a || b, None),
    }
}

/// Door swings (arcs of 60–100° with a door's radius, 16"–54", ideally with a leaf line from the
/// hinge to an end) and door and window blocks (by name).
pub(crate) fn openings(d: &Drawing, ents: &[&std::sync::Arc<Entity>], segs: &[Seg], k: f64) -> Vec<Opening> {
    let (rmin, rmax) = (16.0 * k, 54.0 * k);
    let mut items = Vec::new();
    for e in ents {
        match &e.kind {
            EntityKind::Arc(a) => {
                let mut sweep = (a.end - a.start).rem_euclid(std::f64::consts::TAU);
                if sweep < 1e-9 {
                    sweep = std::f64::consts::TAU;
                }
                let deg = sweep.to_degrees();
                if !(60.0..=100.0).contains(&deg) || !(rmin..=rmax).contains(&a.radius) {
                    continue;
                }
                let c = a.center.xy();
                let ends = [c + Vec2::from_angle(a.start) * a.radius, c + Vec2::from_angle(a.end) * a.radius];
                let tol = a.radius * 0.05;
                let (leaf, open_end) = leaf_end(segs, c, ends, tol);
                let on_door_layer = e.common.layer.to_ascii_uppercase().contains("DOOR");
                let confidence = (0.5 + 0.3 * f64::from(u8::from(leaf)) + 0.2 * f64::from(u8::from(on_door_layer))).min(1.0);
                items.push(Opening {
                    kind: "door",
                    at: c,
                    width: a.radius,
                    layer: e.common.layer.to_string(),
                    handle: e.handle,
                    swing: Some((deg, ends)),
                    block: None,
                    confidence,
                    leaf,
                    open_end,
                });
            }
            // A swing flattened to a polyline (how PDF prints arrive): a quarter-ish circle run,
            // alone or joined to its leaf and the wall's lines.
            EntityKind::LwPolyline(p) if !p.closed && (3..=200).contains(&p.vertices.len()) => {
                let pts = Polyline { vertices: p.vertices.clone(), closed: false }.tessellate(1e-3);
                for (c, r, deg, ends) in flat_swings(&pts) {
                    if !(rmin..=rmax).contains(&r) {
                        continue;
                    }
                    let tol = r * 0.05;
                    let (leaf, open_end) = leaf_end(segs, c, ends, tol);
                    let on_door_layer = e.common.layer.to_ascii_uppercase().contains("DOOR");
                    let confidence = (0.45 + 0.3 * f64::from(u8::from(leaf)) + 0.2 * f64::from(u8::from(on_door_layer))).min(1.0);
                    items.push(Opening {
                        kind: "door",
                        at: c,
                        width: r,
                        layer: e.common.layer.to_string(),
                        handle: e.handle,
                        swing: Some((deg, ends)),
                        block: None,
                        confidence,
                        leaf,
                        open_end,
                    });
                }
            }
            EntityKind::Insert(i) => {
                let name = i.block.to_ascii_uppercase();
                let kind = if name.contains("DOOR") || name.starts_with("DR") {
                    "door"
                } else if name.contains("WIN") || name.contains("WDW") || name.contains("GLAZ") {
                    "window"
                } else {
                    continue;
                };
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                let width = if b.is_empty() { 0.0 } else { b.width().max(b.height()) };
                items.push(Opening {
                    kind,
                    at: i.insert.xy(),
                    width,
                    layer: e.common.layer.to_string(),
                    handle: e.handle,
                    swing: None,
                    block: Some(i.block.clone()),
                    confidence: 0.75,
                    leaf: false,
                    open_end: None,
                });
            }
            _ => {}
        }
    }
    // A swing printed dashed, dash by dash.
    for (handle, layer, pts) in dash_runs(ents, k) {
        for (c, r, deg, ends) in flat_swings(&pts) {
            if !(rmin..=rmax).contains(&r) {
                continue;
            }
            let (leaf, open_end) = leaf_end(segs, c, ends, r * 0.05);
            let on_door_layer = layer.to_ascii_uppercase().contains("DOOR");
            let confidence = (0.45 + 0.3 * f64::from(u8::from(leaf)) + 0.2 * f64::from(u8::from(on_door_layer))).min(1.0);
            items.push(Opening {
                kind: "door",
                at: c,
                width: r,
                layer: layer.clone(),
                handle,
                swing: Some((deg, ends)),
                block: None,
                confidence,
                leaf,
                open_end,
            });
        }
    }
    // Arcs that are pieces of one circle drawn around something are no door swings (Q6756).
    let swung: Vec<(usize, (Vec2, f64, [Vec2; 2]))> =
        items.iter().enumerate().filter_map(|(i, o)| o.swing.map(|(_, ends)| (i, (o.at, o.width, ends)))).collect();
    let arcs: Vec<(Vec2, f64, [Vec2; 2])> = swung.iter().map(|(_, s)| *s).collect();
    let mut piece = vec![false; items.len()];
    for (p, (i, _)) in circle_pieces(&arcs, k).iter().zip(&swung) {
        if let Some(slot) = piece.get_mut(*i) {
            *slot = *p;
        }
    }
    let mut n = 0;
    items.retain(|_| {
        let keep = !piece.get(n).copied().unwrap_or(false);
        n += 1;
        keep
    });
    items
}

/// A dash of a dashed curve is at most this long, and the gap to the next one at most this wide
/// (inches; at `k` units per inch).
const SWING_DASH_MAX_IN: f64 = 8.0;
const SWING_DASH_GAP_IN: f64 = 6.0;
/// The most a dashed curve turns from one dash to the next (degrees): a door's swing drawn in
/// ten dashes turns 9° a dash.
const DASH_TURN_DEG: f64 = 35.0;
/// Most short pieces looked at for dashed curves, and most dashes chained into one (hostile
/// drawings).
const MAX_DASHES: usize = 200_000;
const MAX_DASH_RUN: usize = 200;

/// The dashed curves among `ents` printed dash by dash (a PDF print strokes a dashed door swing as
/// its dashes: each a short line or open polyline of its own): short pieces of one layer and
/// colour, each end of one followed within a dash gap by the next running on the same way (a
/// gentle turn), chained in order, their points one run. Runs of three dashes or more, each with
/// its first dash's handle and layer (Q6487).
pub(crate) fn dash_runs(ents: &[&std::sync::Arc<Entity>], k: f64) -> Vec<(cadaddy_doc::Handle, String, Vec<Vec2>)> {
    let (dash_max, gap) = (SWING_DASH_MAX_IN * k, SWING_DASH_GAP_IN * k);
    if !(dash_max.is_finite() && dash_max > 0.0 && gap > 0.0) {
        return Vec::new();
    }
    // The short pieces: their entity and points.
    let mut pieces: Vec<(usize, Vec<Vec2>)> = Vec::new();
    for (i, e) in ents.iter().enumerate() {
        if pieces.len() >= MAX_DASHES {
            break;
        }
        let pts: Vec<Vec2> = match &e.kind {
            EntityKind::Line(l) => vec![l.a.xy(), l.b.xy()],
            EntityKind::LwPolyline(p) if !p.closed && (2..=8).contains(&p.vertices.len()) => {
                Polyline { vertices: p.vertices.clone(), closed: false }.tessellate(1e-3)
            }
            _ => continue,
        };
        let len: f64 = pts.windows(2).map(|w| w[0].dist(w[1])).sum();
        if pts.len() >= 2 && pts.iter().all(|p| p.is_finite()) && len > 1e-9 && len <= dash_max {
            pieces.push((i, pts));
        }
    }
    // Each piece's ends filed by cell: (piece, which end).
    let key = |p: Vec2| ((p.x / gap).floor() as i64, (p.y / gap).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<(usize, usize)>> = std::collections::HashMap::new();
    for (n, (_, pts)) in pieces.iter().enumerate() {
        for (end, p) in [(0, pts.first()), (1, pts.last())] {
            if let Some(p) = p {
                grid.entry(key(*p)).or_default().push((n, end));
            }
        }
    }
    // An end's point and the way out of the piece there.
    let end_of = |n: usize, end: usize| -> Option<(Vec2, Vec2)> {
        let pts = &pieces.get(n)?.1;
        let (p, q) = if end == 0 { (*pts.first()?, *pts.get(1)?) } else { (*pts.last()?, *pts.get(pts.len().checked_sub(2)?)?) };
        let d = p - q;
        let l = d.len();
        (l > 1e-12).then(|| (p, d * (1.0 / l)))
    };
    let same_pen = |a: usize, b: usize| {
        let (Some(x), Some(y)) = (pieces.get(a).and_then(|p| ents.get(p.0)), pieces.get(b).and_then(|p| ents.get(p.0))) else { return false };
        x.common.layer.eq_ignore_ascii_case(&y.common.layer) && x.common.color == y.common.color
    };
    let cos_turn = DASH_TURN_DEG.to_radians().cos();
    // The dash each end runs on to: the nearest whose end lies ahead within a gap and runs on the
    // same way.
    let next = |n: usize, end: usize| -> Option<(usize, usize)> {
        let (p, out) = end_of(n, end)?;
        let (cx, cy) = key(p);
        let mut best: Option<(f64, usize, usize)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &(m, me) in grid.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                    if m == n || !same_pen(n, m) {
                        continue;
                    }
                    let Some((q, back)) = end_of(m, me) else { continue };
                    let g = q - p;
                    let dist = g.len();
                    // Into the next dash: the opposite of its way out at that end.
                    let ahead = dist <= 1e-9 || g.dot(out) >= cos_turn * dist;
                    if dist <= gap && ahead && (-back).dot(out) >= cos_turn && best.is_none_or(|b| dist < b.0) {
                        best = Some((dist, m, me));
                    }
                }
            }
        }
        best.map(|(_, m, me)| (m, me))
    };
    let links: Vec<[Option<(usize, usize)>; 2]> = (0..pieces.len()).map(|n| [next(n, 0), next(n, 1)]).collect();
    // Only links both dashes make.
    let link = |n: usize, end: usize| -> Option<(usize, usize)> {
        let (m, me) = links.get(n)?.get(end).copied().flatten()?;
        (links.get(m)?.get(me).copied().flatten() == Some((n, end))).then_some((m, me))
    };
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    for n in 0..pieces.len() {
        // Start at an end of a run: a dash with one end running on to the next (a closed ring of
        // dashes is no swing).
        let (l0, l1) = (link(n, 0).is_some(), link(n, 1).is_some());
        if used.get(n).copied().unwrap_or(true) || l0 == l1 {
            continue;
        }
        let mut run: Vec<Vec2> = Vec::new();
        // Into it at its free end.
        let (mut cur, mut from) = (n, usize::from(l0));
        let mut count = 0usize;
        loop {
            if used.get(cur).copied().unwrap_or(true) || count >= MAX_DASH_RUN {
                break;
            }
            if let Some(u) = used.get_mut(cur) {
                *u = true;
            }
            count += 1;
            let Some((_, pts)) = pieces.get(cur) else { break };
            if from == 0 {
                run.extend(pts.iter().copied());
            } else {
                run.extend(pts.iter().rev().copied());
            }
            let Some((m, me)) = link(cur, 1 - from) else { break };
            (cur, from) = (m, me);
        }
        if count >= 3
            && let Some(e) = pieces.get(n).and_then(|p| ents.get(p.0))
        {
            out.push((e.handle, e.common.layer.to_string(), run));
        }
    }
    out
}

/// Most door leaves added to a plan traced for rooms.
const MAX_LEAVES: usize = 200_000;
/// Most plan objects looked at for the jambs door swings end on.
const MAX_LEAF_SCAN: usize = 5_000_000;

/// A door's swing is a quarter-ish circle up to here.
const SWING_MAX_DEG: f64 = 100.0;
/// A door that opens back flat against its wall swings about this far. Only with something drawn
/// at the arc's centre (the leaf from its hinge): a half circle alone is no door.
const WIDE_SWING_MAX_DEG: f64 = 185.0;

/// The closed leaf of every door swing in `d` (an arc of 60–100° with a door's radius, or a
/// flattened one, or a door opening back against its wall): a line from the hinge to the end of
/// the arc where the wall's jamb is (an end of other linework), so a room traced on the plan ends
/// at its door instead of running on through the gap, and the swing stays in the room it opens
/// into. When neither end (or both) meets a jamb, both leaves are drawn; a door opening back
/// against its wall always gets both (the end its leaf is drawn to is the open one).
pub(crate) fn door_leaves(d: &Drawing, k: f64) -> Vec<(Common, cadaddy_doc::Line)> {
    let (rmin, rmax) = (16.0 * k, 54.0 * k);
    // Ends of the plan's straight linework, filed by cell.
    let cell = (2.0 * k).max(1e-9);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut ends: std::collections::HashMap<(i64, i64), Vec<Vec2>> = std::collections::HashMap::new();
    let mut file = |p: Vec2| {
        if p.is_finite() {
            ends.entry(key(p)).or_default().push(p);
        }
    };
    for e in d.model.iter().take(MAX_LEAF_SCAN) {
        match &e.kind {
            EntityKind::Line(l) => {
                file(l.a.xy());
                file(l.b.xy());
            }
            EntityKind::LwPolyline(p) => p.vertices.iter().take(10_000).for_each(|v| file(v.p)),
            _ => {}
        }
    }
    let jamb = |p: Vec2, tol: f64| {
        let (cx, cy) = key(p);
        let k = (tol / cell).ceil() as i64;
        (-k..=k).any(|dx| (-k..=k).any(|dy| ends.get(&(cx + dx, cy + dy)).is_some_and(|v| v.iter().any(|q| q.dist(p) <= tol))))
    };
    // Each swing's leaf (or both) shut, from its hinge.
    let leaves_of = |common: &Common, swings: Vec<(Vec2, f64, [Vec2; 2])>, out: &mut Vec<(Common, cadaddy_doc::Line)>| {
        for (hinge, deg, arc_ends) in swings {
            let tol = 0.05 * hinge.dist(arc_ends[0]);
            let wide = deg > SWING_MAX_DEG;
            if wide && !jamb(hinge, 2.0 * tol) {
                continue;
            }
            let at_jamb = arc_ends.map(|p| jamb(p, tol));
            let leaves: Vec<Vec2> = match at_jamb {
                _ if wide => arc_ends.to_vec(),
                [true, false] => vec![arc_ends[0]],
                [false, true] => vec![arc_ends[1]],
                _ => arc_ends.to_vec(),
            };
            for end in leaves {
                if hinge.is_finite() && end.is_finite() {
                    let line = cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(hinge.x, hinge.y, 0.0), b: cadaddy_geom::Vec3::new(end.x, end.y, 0.0) };
                    out.push((common.clone(), line));
                }
            }
        }
    };
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= MAX_LEAVES {
            break;
        }
        let swings: Vec<(Vec2, f64, [Vec2; 2])> = match &e.kind {
            EntityKind::Arc(a) => {
                let mut sweep = (a.end - a.start).rem_euclid(std::f64::consts::TAU);
                if sweep < 1e-9 {
                    sweep = std::f64::consts::TAU;
                }
                let c = a.center.xy();
                let deg = sweep.to_degrees();
                ((60.0..=WIDE_SWING_MAX_DEG).contains(&deg) && (rmin..=rmax).contains(&a.radius))
                    .then(|| (c, deg, [c + Vec2::from_angle(a.start) * a.radius, c + Vec2::from_angle(a.end) * a.radius]))
                    .into_iter()
                    .collect()
            }
            // Alone, or joined to its leaf and the wall's lines (as PDF prints arrive).
            EntityKind::LwPolyline(p) if !p.closed && (3..=200).contains(&p.vertices.len()) => {
                let pts = Polyline { vertices: p.vertices.clone(), closed: false }.tessellate(1e-3);
                arc_runs(&pts)
                    .into_iter()
                    .filter(|(_, r, deg, _)| (rmin..=rmax).contains(r) && (60.0..=WIDE_SWING_MAX_DEG).contains(deg))
                    .map(|(c, _, deg, ends)| (c, deg, ends))
                    .collect()
            }
            _ => Vec::new(),
        };
        leaves_of(&e.common, swings, &mut out);
    }
    // Swings printed dashed, dash by dash, with their first dash's properties (Q6487).
    let all: Vec<&std::sync::Arc<Entity>> = d.model.iter().take(MAX_LEAF_SCAN).collect();
    let by_handle: std::collections::HashMap<cadaddy_doc::Handle, &std::sync::Arc<Entity>> = all.iter().map(|e| (e.handle, *e)).collect();
    for (h, _, pts) in dash_runs(&all, k) {
        if out.len() >= MAX_LEAVES {
            break;
        }
        let Some(e) = by_handle.get(&h) else { continue };
        let swings: Vec<(Vec2, f64, [Vec2; 2])> = arc_runs(&pts)
            .into_iter()
            .filter(|(_, r, deg, _)| (rmin..=rmax).contains(r) && (60.0..=WIDE_SWING_MAX_DEG).contains(deg))
            .map(|(c, _, deg, ends)| (c, deg, ends))
            .collect();
        leaves_of(&e.common, swings, &mut out);
    }
    out
}

/// The door swings of a run of points (on one circle within 5% of its radius, through 60–100°):
/// the whole run when it is one, else each swing drawn joined to its leaf or the wall's lines
/// ([`arc_runs`]). Each one's centre (the hinge), radius, sweep in degrees and two ends.
pub(crate) fn flat_swings(pts: &[Vec2]) -> Vec<(Vec2, f64, f64, [Vec2; 2])> {
    arc_runs(pts).into_iter().filter(|(_, _, deg, _)| (60.0..=SWING_MAX_DEG).contains(deg)).collect()
}

/// Swings looked at for pieces of one circle, at most (a sheet; hostile drawings). Past it every
/// swing is kept.
const MAX_CIRCLE_PIECE_SWINGS: usize = 5_000;
/// Two swings are on one circle when their centres are this near and their radii this alike
/// (inches, or this share of the radius when larger).
const CIRCLE_PIECE_TOL_IN: f64 = 1.0;
const CIRCLE_PIECE_TOL_SHARE: f64 = 0.04;
/// Pieces of one circle stand apart by at least this angle at both ends (degrees): arcs that
/// meet or overlap are a swing drawn twice or two leaves at one post, not a broken circle.
const CIRCLE_PIECE_GAP_DEG: f64 = 8.0;

/// Which of `swings` (each a centre, radius and its arc's two ends) are pieces of one circle drawn
/// around something (Q6756): two or more arcs with one centre and one radius, standing apart with
/// a gap at both ends of each, are a round outline broken into arcs (a kettle's or a round
/// fixture's clearance, a turning circle, a round table), not doors. A door swings about its hinge
/// from its jamb; no second door swings about the same hinge on the same circle with air between
/// the two sweeps. A double-acting door drawn both ways (its arcs meet where the leaf shuts), two
/// leaves on one post (their arcs meet open) and one swing drawn twice (overlapping) are no
/// pieces. `k`: units per inch.
pub(crate) fn circle_pieces(swings: &[(Vec2, f64, [Vec2; 2])], k: f64) -> Vec<bool> {
    let mut piece = vec![false; swings.len()];
    if swings.len() < 2 || swings.len() > MAX_CIRCLE_PIECE_SWINGS || !(k.is_finite() && k > 0.0) {
        return piece;
    }
    use std::f64::consts::{PI, TAU};
    // Each swing's sweep about its centre: where it starts (counter-clockwise) and how far.
    let sweep = |&(c, _, ends): &(Vec2, f64, [Vec2; 2])| -> Option<(f64, f64)> {
        let (a, b) = (ends[0] - c, ends[1] - c);
        let (ta, tb) = (a.y.atan2(a.x), b.y.atan2(b.x));
        let d = (tb - ta + PI).rem_euclid(TAU) - PI;
        (ta.is_finite() && d.is_finite() && d.abs() > 1e-6).then_some(if d > 0.0 { (ta, d) } else { (tb, -d) })
    };
    let gap = CIRCLE_PIECE_GAP_DEG.to_radians();
    let apart = |(s0, l0): (f64, f64), (s1, l1): (f64, f64)| {
        let g1 = (s1 - (s0 + l0)).rem_euclid(TAU);
        let g2 = (s0 - (s1 + l1)).rem_euclid(TAU);
        // Disjoint: the two sweeps and the two gaps go once round the circle.
        (g1 + g2 + l0 + l1 - TAU).abs() < 1e-6 && g1 >= gap && g2 >= gap
    };
    for (i, si) in swings.iter().enumerate() {
        let Some(wi) = sweep(si) else { continue };
        for (j, sj) in swings.iter().enumerate().skip(i + 1) {
            let tol = (CIRCLE_PIECE_TOL_IN * k).max(CIRCLE_PIECE_TOL_SHARE * si.1.max(sj.1));
            if !(si.0.dist(sj.0) <= tol && (si.1 - sj.1).abs() <= tol) {
                continue;
            }
            let Some(wj) = sweep(sj) else { continue };
            if apart(wi, wj) {
                for n in [i, j] {
                    if let Some(p) = piece.get_mut(n) {
                        *p = true;
                    }
                }
            }
        }
    }
    piece
}

/// Names traced between two progress lines of the room trace.
const TRACE_PROGRESS_EVERY: usize = 100;
/// The longest a room trace goes without a progress line, seconds (a job stage is never silent
/// for over a minute).
const TRACE_PROGRESS_SECS: f64 = 20.0;

/// How far round a room's name its first trace looks (feet, each way): the rooms nearly every
/// name is in (a long corridor's far ends too). A name that finds none so near is traced again across the whole plan it is on
/// ([`REACH_PLAN_SHARE`]), however wide (a warehouse, a gym, an open floor), once every other
/// name took its room; a name in an area that doesn't close (a gap in its walls, an open plan)
/// stops at its own sheet then, instead of searching every sheet of a set side by side.
const ROOM_REACH_FT: f64 = 150.0;
/// A room trace's reach as a share of the larger side of the plan its name is on: from anywhere
/// on the plan, the whole plan lies inside the last window (a boundary counts only strictly
/// inside a window).
const REACH_PLAN_SHARE: f64 = 1.02;
/// The seeds a widened room trace searches from: the name's point and its middle.
const WIDENED_SEEDS: usize = 2;

/// A turn sharper than this (degrees) between two pieces of a polyline is a corner: a flattened
/// arc turns a few degrees a piece (a quarter circle drawn in 8 chords, 11¼°), a swing meets its
/// leaf and the wall's jamb square.
const ARC_CORNER_DEG: f64 = 25.0;
/// A first or last piece this many times longer than the stretch's typical chord is a straight
/// line running on from the arc (a leaf or a wall line meeting it at a tangent), not part of it.
const TANGENT_LINE_RATIO: f64 = 2.5;
/// Arcs read from one polyline, at most (hostile drawings).
const MAX_ARC_RUNS: usize = 64;

/// The arcs of a run of points: the whole run when it lies on one circle ([`flat_arc`]), else
/// each stretch between its corners that does. A PDF print joins touching strokes of one pen
/// into one polyline, so a door's swing often arrives as one piece of a polyline that runs on
/// along its leaf and the wall's jamb: the arc is still there, between two square corners.
/// A stretch needs four points (three chords) to be taken for an arc.
pub(crate) fn arc_runs(pts: &[Vec2]) -> Vec<(Vec2, f64, f64, [Vec2; 2])> {
    if let Some(a) = flat_arc(pts) {
        return vec![a];
    }
    // The corners: where the direction turns sharply between two (non-empty) pieces.
    let cos_corner = ARC_CORNER_DEG.to_radians().cos();
    let mut stretches: Vec<&[Vec2]> = Vec::new();
    let mut from = 0usize;
    let mut prev: Option<Vec2> = None;
    for i in 1..pts.len() {
        let (Some(a), Some(b)) = (pts.get(i - 1), pts.get(i)) else { continue };
        let d = *b - *a;
        let len = d.len();
        if !(len.is_finite() && len > 1e-12) {
            continue;
        }
        let u = d * (1.0 / len);
        if let Some(p) = prev
            && p.dot(u) < cos_corner
        {
            if let Some(s) = pts.get(from..i) {
                stretches.push(s);
            }
            from = i - 1;
        }
        prev = Some(u);
    }
    if let Some(s) = pts.get(from..) {
        stretches.push(s);
    }
    let mut out = Vec::new();
    for s in stretches {
        if out.len() >= MAX_ARC_RUNS {
            break;
        }
        if s.len() < 4 {
            continue;
        }
        if let Some(a) = flat_arc(s).or_else(|| flat_arc(trim_tangent_lines(s))) {
            out.push(a);
        }
    }
    out
}

/// A stretch without a first and a last piece much longer than its middle pieces (a straight line
/// running on from an arc at a tangent).
fn trim_tangent_lines(s: &[Vec2]) -> &[Vec2] {
    let len = |i: usize| match (s.get(i), s.get(i + 1)) {
        (Some(a), Some(b)) => a.dist(*b),
        _ => 0.0,
    };
    let n = s.len();
    if n < 6 {
        return s;
    }
    let mut mid: Vec<f64> = (1..n - 2).map(len).collect();
    mid.sort_by(f64::total_cmp);
    let typical = mid.get(mid.len() / 2).copied().unwrap_or(0.0);
    if !(typical.is_finite() && typical > 0.0) {
        return s;
    }
    let lo = usize::from(len(0) > TANGENT_LINE_RATIO * typical);
    let hi = n - usize::from(len(n - 2) > TANGENT_LINE_RATIO * typical);
    s.get(lo..hi).filter(|t| t.len() >= 4).unwrap_or(s)
}

/// A run of points on one circle (within 5% of its radius): its centre, radius, sweep in degrees
/// and two ends.
fn flat_arc(pts: &[Vec2]) -> Option<(Vec2, f64, f64, [Vec2; 2])> {
    let (first, last) = (*pts.first()?, *pts.last()?);
    let mid = *pts.get(pts.len() / 2)?;
    let d = 2.0 * (first.x * (mid.y - last.y) + mid.x * (last.y - first.y) + last.x * (first.y - mid.y));
    if !d.is_finite() || d.abs() < 1e-12 {
        return None;
    }
    let sq = |p: Vec2| p.x * p.x + p.y * p.y;
    let (a2, b2, c2) = (sq(first), sq(mid), sq(last));
    let c = Vec2::new(
        (a2 * (mid.y - last.y) + b2 * (last.y - first.y) + c2 * (first.y - mid.y)) / d,
        (a2 * (last.x - mid.x) + b2 * (first.x - last.x) + c2 * (mid.x - first.x)) / d,
    );
    let r = first.dist(c);
    if !c.is_finite() || !r.is_finite() || r <= 0.0 || pts.iter().any(|p| (p.dist(c) - r).abs() > 0.05 * r) {
        return None;
    }
    // The sweep: the turn from the first to the last point, through the middle one.
    let ang = |p: Vec2| (p.y - c.y).atan2(p.x - c.x);
    let sweep = |from: f64, to: f64| (to - from).rem_euclid(std::f64::consts::TAU);
    let (s_mid, s_end) = (sweep(ang(first), ang(mid)), sweep(ang(first), ang(last)));
    let deg = if s_mid <= s_end { s_end } else { std::f64::consts::TAU - s_end }.to_degrees();
    Some((c, r, deg, [first, last]))
}

pub(super) fn run_openings(s: &mut Session, p: &Value) -> Result<Value> {
    let (d, ents) = objects(s)?;
    let segs = segments(&ents);
    let items = openings(d, &ents, &segs, units_per_inch(d))
        .into_iter()
        .map(|o| {
            let mut v = json!({key::KIND: o.kind, "at": pt(o.at), "width": round(o.width), "layer": o.layer, "handle": o.handle.hex(), key::CONFIDENCE: round(o.confidence)});
            if let Some(obj) = v.as_object_mut() {
                if let Some((deg, _)) = o.swing {
                    obj.insert("swing".into(), json!(round(deg)));
                }
                if let Some(b) = o.block {
                    obj.insert("block".into(), json!(b));
                }
            }
            v
        })
        .collect();
    Ok(page(items, p))
}

// ---------------- plan.rooms ----------------

/// A room number: optional letter, 2–4 digits, optional letter (`101`, `B12`, `204A`).
pub(crate) fn room_number(t: &str) -> bool {
    let t = t.trim();
    let digits = t.chars().filter(char::is_ascii_digit).count();
    let letters = t.chars().filter(char::is_ascii_alphabetic).count();
    (2..=4).contains(&digits) && letters <= 2 && t.len() <= 6 && t.chars().all(|c| c.is_ascii_alphanumeric())
}

fn tag_words(t: &str) -> Vec<String> {
    t.to_ascii_uppercase().split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Whether a text is an equipment or device tag, a note or a dimension rather than a room's
/// name: a panelboard or transformer label, a quoted panel letter (`'D'`), a device mark (`OS`,
/// `DH`, `J`), a circuit (`A-12`), a sheet reference or a length.
pub(crate) fn equipment_tag(t: &str) -> bool {
    let t = t.trim();
    let words = tag_words(t);
    let quoted = t.contains('\'') && t.chars().filter(|c| *c == '\'').count() >= 2;
    let length = t.chars().any(|c| c.is_ascii_digit()) && (t.contains('"') || t.contains("'-") || t.contains("' -"));
    let device_mark = words.len() == 1
        && cadaddy_mepfix::sheet_facts::is_type_tag(t)
        && !cadaddy_mepfix::wordrules::words("rooms.names").contains(&t.to_ascii_uppercase().as_str());
    let circuit =
        words.len() == 1 && t.rsplit_once('-').is_some_and(|(h, n)| !h.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // An equipment word, also as its plural (`COOLER COMPRESSORS`: the units a note points at).
    let equipment = |w: &str| {
        let names = cadaddy_mepfix::wordrules::words("equipment.names");
        names.contains(&w) || (w.len() > 3 && w.strip_suffix('S').is_some_and(|stem| names.contains(&stem)))
    };
    quoted || length || device_mark || circuit || words.iter().any(|w| equipment(w))
}

/// The most times one letter may follow itself (`BOOKKEEPING`'s doubles): a longer run
/// (`Kkkkkkkk`, `OOO`) is linework read as letters or a placeholder, never a name.
const MAX_LETTER_REPEAT: usize = 2;
/// The longest a name may be with no word of three letters: a code in capitals (`WC`, `IT`, `W/D`)
/// or a name in a script without case (`厨房`).
const NAME_CODE_MAX: usize = 4;

/// Whether a label reads as words (Q6365): no letter run of more than [`MAX_LETTER_REPEAT`], and a
/// word of three letters or more (`LOBBY`, `IDF`, `MEN'S`: an apostrophe inside joins it) or one
/// short code with no small letter (`WC`, `W/D`, `厨房`). Text read off a print's linework comes
/// out as letters that read as nothing: `JL TL YL KJ`, `Kkkkkkkkkkk`, `-r-n-`, `--L-T-`, `G L`,
/// `Xb`.
pub(crate) fn legible_name(t: &str) -> bool {
    let t = t.trim();
    let mut last: Option<char> = None;
    let mut same = 0usize;
    for c in t.chars() {
        let low = c.is_alphabetic().then(|| c.to_lowercase().next().unwrap_or(c));
        same = if low.is_some() && low == last { same + 1 } else { 1 };
        if low.is_some() && same > MAX_LETTER_REPEAT {
            return false;
        }
        last = low;
    }
    let mut run = 0usize;
    for c in t.chars() {
        if c.is_alphabetic() {
            run += 1;
            if run >= 3 {
                return true;
            }
        } else if !matches!(c, '\'' | '\u{2019}') {
            run = 0;
        }
    }
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    !t.contains(char::is_whitespace) && t.chars().count() <= NAME_CODE_MAX && letters >= 2 && !t.chars().any(char::is_lowercase)
}

/// How many of a plan's room numbers must be all digits to each lettered one before a lettered
/// number with a sheet's letters is taken for a callout ([`CalloutLabels`]).
const CALLOUT_DIGIT_SHARE: usize = 3;

/// The callout and sheet-reference labels among a plan's number-shaped texts (Q6365): where the
/// plan's room numbers are digits (`101`, `37`), a number led by the letters of the set's sheet
/// numbers (`A12` in a set of `A…` sheets) is a view callout's or a sheet reference's label, never
/// a room's number. A plan that numbers its rooms with letters (`B12` on every room of a lower
/// level) keeps them.
#[derive(Clone, Debug, Default)]
pub(crate) struct CalloutLabels {
    prefixes: std::collections::BTreeSet<String>,
    on: bool,
}

/// The letters a label starts with (`A` of `A12`, `FP` of `FP-101`), upper case.
fn letter_prefix(t: &str) -> String {
    t.trim().chars().take_while(char::is_ascii_alphabetic).map(|c| c.to_ascii_uppercase()).collect()
}

impl CalloutLabels {
    /// From the set's sheet numbers and the plan's number-shaped texts ([`room_number`]).
    pub(crate) fn new<'a>(sheets: impl IntoIterator<Item = &'a str>, numbers: impl IntoIterator<Item = &'a str>) -> Self {
        let prefixes: std::collections::BTreeSet<String> = sheets.into_iter().map(letter_prefix).filter(|p| !p.is_empty()).collect();
        if prefixes.is_empty() {
            return Self::default();
        }
        let (mut digits, mut lettered) = (0usize, 0usize);
        for n in numbers {
            let p = letter_prefix(n);
            if p.is_empty() {
                digits += 1;
            } else if prefixes.contains(&p) {
                lettered += 1;
            }
        }
        let on = lettered > 0 && digits >= CALLOUT_DIGIT_SHARE && digits >= CALLOUT_DIGIT_SHARE.saturating_mul(lettered);
        Self { prefixes, on }
    }

    /// Whether a number-shaped text is a callout's or a sheet reference's label.
    pub(crate) fn is_callout(&self, t: &str) -> bool {
        self.on && self.prefixes.contains(&letter_prefix(t))
    }
}

/// Whether a text is a note rather than a room's name: a finish code (`CPT-1`), a ceiling, level
/// or scale note (`CLG 9'-0"`, `LEVEL 2`, `EL. 100'`, `SCALE: 1/4" = 1'-0"`, `NTS`) or a sheet
/// reference (`SEE A-201`, `A-5.1`).
pub(crate) fn note_like(t: &str) -> bool {
    let up = t.trim().to_ascii_uppercase();
    let words = tag_words(&up);
    let has = |w: &str| words.iter().any(|x| x == w);
    let ceiling = has("CLG") || has("CEILING") || has("AFF") || has("ACT");
    let level = up.starts_with("LEVEL") || has("EL") || up.contains("EL.") || up.contains("ELEV.") || up.contains("T.O.") || has("TOS");
    let scale = has("SCALE") || has("NTS") || up.contains("NOT TO SCALE");
    // A sheet reference: a sheet number with a dash or a dot (`A-201`, `E1.1`), or after SEE/REFER.
    let sheet_ref = up.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '/')).enumerate().any(|(i, w)| {
        super::sheet_number(w)
            && (w.contains('-') || w.contains('.') || (i > 0 && (has("SEE") || has("REFER") || has("REF") || has("SHEET") || has("DWG"))))
    });
    // A design-load or rating string (`ROOF LIVE LOAD 20 PSF`, `WIND 115 MPH`) and a roof or
    // canopy area's label (`LOW ROOF`, `CANOPY ABOVE`): an area of the plan, never a room (rule
    // data: `rooms.load_note_words`, `rooms.area_label_words`).
    let plain: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let load = plain.iter().any(|w| cadaddy_mepfix::wordrules::words("rooms.load_note_words").contains(w));
    let area = plain.iter().any(|w| cadaddy_mepfix::wordrules::words("rooms.area_label_words").contains(w));
    // A storey's name alone (`FIRST FLOOR`, `2ND FLR`, `MEZZANINE`): a view's title or a level
    // marker, no room's name (one with a room's word, `GROUND FLOOR LOBBY`, is a room's).
    let storey = plain.len() <= 3
        && cadaddy_walk3d::levels::canonical_level(&up).is_some_and(|(_, k)| k != cadaddy_walk3d::levels::DatumKind::Penthouse)
        && !plain.iter().any(|w| cadaddy_mepfix::wordrules::words("rooms.names").contains(w));
    !super::finish_codes(&up).is_empty() || ceiling || level || scale || sheet_ref || load || area || storey || sentence_line(t)
}

/// The most letters an abbreviation with a full stop has in a room's name (`ELEC.`, `STOR.`,
/// `RECEP.`): a longer word with one ends a sentence.
const NAME_ABBREVIATION_MAX: usize = 6;

/// Whether a text is a line of a note's sentence, never a room's name (Q6298: a keynote's last
/// line `WITH ELECTRICAL.` read as a room): it starts with a word a note's line starts with (rule
/// data `rooms.note_lead_words`: a joining word continuing the line above, `WITH`, `AND`, `TO`,
/// or an instruction, `PROVIDE`, `COORDINATE`, `SEE`); it continues a sentence (starts in a
/// small letter and ends with a full stop); or it ends one (two words or more, the last a whole
/// word with a full stop after it). A name's abbreviations keep theirs (`ELEC.`, `JAN. CLOS.`).
pub(crate) fn sentence_line(t: &str) -> bool {
    let t = t.trim();
    let words: Vec<&str> = t.split_whitespace().collect();
    let Some(first) = words.first() else { return false };
    let lead: String = first.chars().filter(char::is_ascii_alphabetic).collect::<String>().to_ascii_uppercase();
    let leads = !lead.is_empty() && cadaddy_mepfix::wordrules::words("rooms.note_lead_words").contains(&lead.as_str());
    let stop = t.ends_with('.');
    let small_start = t.chars().next().is_some_and(char::is_lowercase);
    let last_letters = words.last().map_or(0, |w| w.chars().filter(|c| c.is_alphabetic()).count());
    leads || (small_start && stop) || (stop && words.len() >= 2 && last_letters > NAME_ABBREVIATION_MAX)
}

/// How far along its line a dimension string's next figure may be from a figure, in the
/// figure's text height (insertion point to insertion point).
const DIM_STRING_REACH: f64 = 8.0;
/// How far off a dimension string's line its figures may sit, in their text height.
const DIM_LINE_OFFSET: f64 = 0.6;
/// The text heights a dimension string's figures share, as a share of one figure's.
const DIM_HEIGHT_BAND: (f64, f64) = (0.8, 1.25);
/// How far from parallel two figures of one dimension string may be (radians, about 5°).
const DIM_PARALLEL: f64 = 0.09;

/// A dimension's figure in feet and inches, alone (`3'-0"`, `12'-6 1/2"`, `20'`, `96"`): a
/// length and nothing else (a ceiling note `CLG 9'-0"` is a note, no dimension's figure).
pub(crate) fn length_figure(t: &str) -> bool {
    let t = t.trim();
    t.chars().next().is_some_and(|c| c.is_ascii_digit())
        && t.contains(['\'', '"', '\u{2019}', '\u{201d}'])
        && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '\'' | '"' | '-' | ' ' | '/' | '.' | '\u{2019}' | '\u{201d}'))
}

/// A text's words, where it is placed, its height and its turn (radians), for
/// [`dimension_figures`].
fn figure_text(e: &Entity) -> Option<(std::borrow::Cow<'_, str>, Vec2, f64, f64)> {
    match &e.kind {
        EntityKind::Text(t) => Some((std::borrow::Cow::Borrowed(t.value.trim()), t.justify_point(), t.height, t.rotation)),
        EntityKind::MText(t) => {
            Some((std::borrow::Cow::Owned(cadaddy_fonts::plain_text(&t.contents).trim().to_string()), t.insert.xy(), t.height, t.rotation))
        }
        _ => None,
    }
}

/// The plain figures (`2160`, `450`: digits only, shaped as a room number) that are a
/// dimension string's (Q6298): a length figure ([`length_figure`]) of about their height lies
/// on their line, parallel, within [`DIM_STRING_REACH`] heights along it. A dimension's figure
/// numbers no room. (A string of digit figures alone, with no length among them, a metric plan's,
/// is not told from a row of room numbers here.)
pub(crate) fn dimension_figures(ents: &[&std::sync::Arc<Entity>]) -> std::collections::HashSet<cadaddy_doc::Handle> {
    let ok = |at: Vec2, h: f64, r: f64| at.is_finite() && h.is_finite() && h > 0.0 && r.is_finite();
    // The length figures by height on the page.
    let mut lengths: Vec<(Vec2, f64, f64)> = ents
        .iter()
        .filter_map(|e| figure_text(e))
        .filter(|(t, at, h, r)| ok(*at, *h, *r) && length_figure(t))
        .map(|(_, at, h, r)| (at, h, r))
        .collect();
    lengths.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    let mut out = std::collections::HashSet::new();
    if lengths.is_empty() {
        return out;
    }
    for e in ents {
        let Some((t, at, h, r)) = figure_text(e) else { continue };
        if !(ok(at, h, r) && room_number(&t) && t.chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        let reach = DIM_STRING_REACH * h;
        let first = lengths.partition_point(|(q, _, _)| q.y < at.y - reach);
        let (c, s) = (r.cos(), r.sin());
        let on_line = lengths.get(first..).unwrap_or_default().iter().take_while(|(q, _, _)| q.y <= at.y + reach).any(|(q, qh, qr)| {
            let (dx, dy) = (q.x - at.x, q.y - at.y);
            let (along, off) = (dx * c + dy * s, -dx * s + dy * c);
            let turn = (qr - r).rem_euclid(std::f64::consts::PI);
            let parallel = turn.min(std::f64::consts::PI - turn) <= DIM_PARALLEL;
            parallel && *qh >= DIM_HEIGHT_BAND.0 * h && *qh <= DIM_HEIGHT_BAND.1 * h && off.abs() <= DIM_LINE_OFFSET * h && along.abs() <= reach
        });
        if on_line {
            out.insert(e.handle);
        }
    }
    out
}

/// How near a side of the area it is traced in an outline's side may stop and still be the
/// area's border, as a share of the area's width or height.
const FRAME_SHARE: f64 = 0.01;

/// Whether a traced outline (its bounds `b`) is the border of the area `r` (`[x0, y0, x1, y1]`)
/// it is traced in, or a frame round it: it reaches every side of the area, within
/// [`FRAME_SHARE`]. A sheet's border, the box round its drawing area or a view's frame, never a
/// room: a building's rooms stand inside the view that draws them, with the view's title, notes
/// and schedules round them.
fn frames_area(b: &cadaddy_geom::Bounds2, r: &[f64; 4]) -> bool {
    let (x0, x1) = minmax(r[0], r[2]);
    let (y0, y1) = minmax(r[1], r[3]);
    let (w, h) = (x1 - x0, y1 - y0);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 && b.min.x.is_finite() && b.max.y.is_finite()) {
        return false;
    }
    let (tx, ty) = (FRAME_SHARE * w, FRAME_SHARE * h);
    b.min.x <= x0 + tx && b.min.y <= y0 + ty && b.max.x >= x1 - tx && b.max.y >= y1 - ty
}

/// Whether a traced outline holds its label: the label's point or a corner of its box inside it,
/// or its point within half the text height `th` of the outline (a tag's point on a storefront's
/// line).
fn holds_label(poly: &[Vec2], at: Vec2, corners: &[Vec2], th: f64) -> bool {
    cadaddy_geom::point_in_polygon(poly, at)
        || corners.iter().any(|c| cadaddy_geom::point_in_polygon(poly, *c))
        || crate::cmd::guided::edge_distance(poly, at) <= 0.5 * th
}

/// Most lines of a room's name stacked one over the other (`DOUBLE Q ADA` over `(TUB)`): a
/// stack of more is a note block's lines.
const MAX_ROOM_NAME_LINES: usize = 2;
/// The most a note block's next line is below the last, in its text height (line spacing).
const NOTE_LINE_SPACING: f64 = 2.5;
/// How far a note block's lines' left ends may differ, in their text height.
const NOTE_LINE_ALIGN: f64 = 0.75;

/// The texts (indices into `items`: handle, text, insertion point, height) that are lines of a
/// note block: more than [`MAX_ROOM_NAME_LINES`] lines of about one height, their left ends
/// lined up, each within [`NOTE_LINE_SPACING`] heights under the one before (a general note's
/// lines, a legend's, a schedule column's). A room's tag is a name of a line or two, its number,
/// and nothing lined up under it; room numbers and parenthesised qualifiers don't count as lines.
pub(crate) fn note_block_lines(items: &[(cadaddy_doc::Handle, String, Vec2, f64)]) -> std::collections::HashSet<usize> {
    let line = |i: usize| {
        items.get(i).is_some_and(|(_, t, at, h)| {
            let t = t.trim();
            at.is_finite()
                && h.is_finite()
                && *h > 0.0
                && t.chars().filter(|c| c.is_alphabetic()).count() >= 2
                && !room_number(t)
                && !(t.starts_with('(') && t.ends_with(')'))
        })
    };
    let mut by_y: Vec<usize> = (0..items.len()).filter(|&i| line(i)).collect();
    by_y.sort_by(|&a, &b| items[a].2.y.total_cmp(&items[b].2.y));
    // Each line's next line under it: the nearest below, of about its height, left ends lined up.
    let mut below: Vec<Option<usize>> = vec![None; items.len()];
    let mut has_above = vec![false; items.len()];
    for &i in &by_y {
        let Some((_, _, at, h)) = items.get(i) else { continue };
        let from = by_y.partition_point(|&j| items[j].2.y < at.y - NOTE_LINE_SPACING * h);
        let to = by_y.partition_point(|&j| items[j].2.y < at.y - 0.5 * h);
        let next = by_y.get(from..to).into_iter().flatten().copied().filter(|&j| {
            let (_, _, q, qh) = &items[j];
            *qh >= 0.8 * h && *qh <= 1.25 * h && (q.x - at.x).abs() <= NOTE_LINE_ALIGN * h
        });
        // The nearest one under it (the largest y below it).
        if let Some(j) = next.max_by(|&a, &b| items[a].2.y.total_cmp(&items[b].2.y)) {
            if let Some(b) = below.get_mut(i) {
                *b = Some(j);
            }
            if let Some(a) = has_above.get_mut(j) {
                *a = true;
            }
        }
    }
    // Each stack from its top line down: more lines than a room's name has, a note block.
    let mut out = std::collections::HashSet::new();
    for &top in by_y.iter().filter(|&&i| !has_above.get(i).copied().unwrap_or(true)) {
        let mut stack = vec![top];
        let mut at = top;
        while let Some(Some(next)) = below.get(at).copied() {
            if stack.contains(&next) || stack.len() > items.len() {
                break;
            }
            stack.push(next);
            at = next;
        }
        if stack.len() > MAX_ROOM_NAME_LINES {
            out.extend(stack);
        }
    }
    out
}

/// A room label's line wholly in parentheses (`(TUB)` under `DOUBLE Q ADA`) is the name above it
/// qualified, never a name of its own: it takes the text of the line right above it (about its
/// height, over it, within three lines). Its place stays: a room traced from it is that room.
pub(crate) fn lift_qualifiers(items: &mut [(cadaddy_doc::Handle, String, Vec2, f64)]) {
    let qualifier = |t: &str| t.trim().starts_with('(') && t.trim().ends_with(')');
    // By height on the page: only the band right above a qualifier is looked through (a print
    // set's sheets side by side hold hundreds of thousands of texts).
    let mut by_y: Vec<usize> = (0..items.len()).filter(|&i| items[i].2.y.is_finite()).collect();
    by_y.sort_by(|&a, &b| items[a].2.y.total_cmp(&items[b].2.y));
    let lifts: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter(|(_, (_, t, q, h))| qualifier(t) && h.is_finite() && *h > 0.0 && q.is_finite())
        .filter_map(|(i, (_, _, q, h))| {
            let from = by_y.partition_point(|&j| items[j].2.y <= q.y + 0.5 * h);
            let to = by_y.partition_point(|&j| items[j].2.y <= q.y + 3.0 * h);
            by_y.get(from..to)?
                .iter()
                .map(|&j| &items[j])
                .filter(|(_, t, a, ah)| {
                    let width = t.trim().chars().count() as f64 * ah;
                    !qualifier(t)
                        && !room_number(t)
                        && *ah > 0.7 * h
                        && *ah < 1.4 * h
                        && a.y > q.y + 0.5 * h
                        && a.y <= q.y + 3.0 * h
                        && q.x >= a.x - 2.0 * h
                        && q.x <= a.x + width
                })
                .min_by(|a, b| (a.2.y - q.y).total_cmp(&(b.2.y - q.y)))
                .map(|(_, t, _, _)| (i, t.clone()))
        })
        .collect();
    for (i, t) in lifts {
        if let Some(item) = items.get_mut(i) {
            item.1 = t;
        }
    }
}

/// How well a text names a room: 3 with a room or unit-type word (`DOUBLE Q`, `CORRIDOR`), 1 for
/// another name, 0 for an equipment or device tag, a note or a number.
/// A room's printed area (`105 SF`, `1,960 S.F.`, `12 SQ FT`, `11 m2`): never its name.
pub(crate) fn area_figure(t: &str) -> bool {
    let up = t.trim().to_ascii_uppercase();
    let digits: String = up.chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.').collect();
    if !digits.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    let unit: String = up.get(digits.len()..).unwrap_or_default().chars().filter(|c| !c.is_whitespace() && *c != '.').collect();
    cadaddy_mepfix::wordrules::words("rooms.area_units").contains(&unit.as_str())
}

/// The square feet a room's printed area says ([`area_figure`]: `1,960 S.F.`, `11 m2`); None for
/// any other text.
pub(crate) fn area_figure_sf(t: &str) -> Option<f64> {
    if !area_figure(t) {
        return None;
    }
    let up = t.trim().to_ascii_uppercase();
    let figure: String = up.chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.').collect();
    let v: f64 = figure.replace(',', "").trim_end_matches('.').parse().ok().filter(|v: &f64| v.is_finite() && *v > 0.0)?;
    let unit: String = up.get(figure.len()..).unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let metric = unit.starts_with('M') || unit.ends_with('M') || up.contains('\u{b2}');
    Some(if metric { v * SQ_FT_PER_M2 } else { v })
}

/// Square feet in a square metre.
const SQ_FT_PER_M2: f64 = 10.763_910_4;

pub(crate) fn room_name_score(t: &str) -> u8 {
    // Letters one by one (`L J`): a fragment of vertical or spaced text, no name.
    let letters_only = tag_words(t).iter().all(|w| w.chars().count() <= 1);
    if equipment_tag(t)
        || note_like(t)
        || room_number(t)
        || area_figure(t)
        || t.chars().filter(|c| c.is_alphabetic()).count() < 2
        || letters_only
        || !legible_name(t)
    {
        0
    } else if tag_words(t).iter().any(|w| cadaddy_mepfix::wordrules::words("rooms.names").contains(&w.as_str())) {
        3
    } else {
        1
    }
}

fn polygon(l: &cadaddy_doc::HatchLoop) -> Vec<Vec2> {
    Polyline { vertices: l.vertices.clone(), closed: true }.tessellate(1e-3)
}

/// A room found from its name label: the closed outline around the label (the hatch boundary
/// search), its number (a number text inside), area and perimeter.
#[derive(Clone, Debug)]
pub(crate) struct FoundRoom {
    pub name: String,
    pub number: Option<String>,
    pub at: Vec2,
    pub label: cadaddy_doc::Handle,
    pub text_height: f64,
    pub outline: Vec<Vec2>,
    pub area: f64,
    pub perimeter: f64,
    pub confidence: f64,
    /// Why its outline is not the traced loop as found (None: it is): cut from a loop two rooms'
    /// tags were traced in ([`split_shared_outlines`]).
    pub outline_basis: Option<String>,
}

/// A plan's room trace: the rooms found, and each name whose search stopped at its reach with no
/// room found (what lies farther was never searched: reported, never taken for "no room here").
#[derive(Clone, Debug, Default)]
pub(crate) struct RoomTrace {
    pub rooms: Vec<FoundRoom>,
    /// Each such name, where it is, and the reach (drawing units, each way) its search stopped at.
    pub beyond_reach: Vec<(String, Vec2, f64)>,
    /// The texts read as room name candidates: kept or dropped, and why.
    pub candidates: NameCandidates,
    /// The room tags in the plan's tag style ([`tag_number_shapes`]) no outline was traced for:
    /// each number with the name printed with it, where the tag is, no outline (Q6899). A room
    /// still (a room is its tag): the build traces it on its storey's floor.
    pub untraced: Vec<FoundRoom>,
}

/// A tag's number printed under its name: from this many name heights over its baseline to this
/// many under it.
const TAG_UNDER: (f64, f64) = (0.25, 2.5);
/// Most room tags a trace reports with no outline traced (a hostile plan's are capped).
const MAX_UNTRACED_TAGS: usize = 2_000;
/// Texts on one line: their baselines within this many text heights.
const TAG_LINE_SAME: f64 = 0.3;
/// A text of the same line: its height from this much of the number's to this much (an OCR
/// guess at linework many times its size is no text of the line).
const TAG_LINE_SIZE: (f64, f64) = (0.5, 2.0);
/// A text runs into a number on its line when it comes within this many of its heights of it.
const TAG_LINE_GAP: f64 = 1.0;
/// A name's second line is over its first within this many text heights.
const TAG_LINE_PITCH: (f64, f64) = (0.5, 2.2);

/// The room tags no traced room took (Q6899): each room number in the plan's tag style
/// (`numbers`, filtered so) inside the plan views read whose text no traced room in `out` has,
/// printed on a line of its own as a tag prints it (no other text of `texts` of about its size
/// runs into it on its line: `156` of a device's mark `R- 1- 156` the import cut in pieces is
/// none), once, with its
/// name: the name label (`names`) it is printed with, the nearest, and the line printed just over
/// that one (`OVERFLOW` over `DINING`); no traced room's own label. Where the name is (else the
/// number), no outline, no area.
fn untraced_tags(out: &[FoundRoom], numbers: &[Label], names: &[Label], texts: &[Label], in_views: impl Fn(Vec2) -> bool) -> Vec<FoundRoom> {
    let taken: std::collections::HashSet<String> = out.iter().filter_map(|r| r.number.as_deref()).map(|n| n.trim().to_ascii_uppercase()).collect();
    let labels: std::collections::HashSet<cadaddy_doc::Handle> = out.iter().map(|r| r.label).collect();
    let free: Vec<&Label> = names.iter().filter(|l| !labels.contains(&l.0) && l.2.is_finite() && l.3.is_finite() && l.3 > 0.0).collect();
    let centre = |l: &Label| l.2.x + 0.5 * l.1.chars().count() as f64 * l.3 * LABEL_CHAR_WIDTH;
    let right = |l: &Label| l.2.x + l.1.chars().count() as f64 * l.3 * LABEL_CHAR_WIDTH;
    // The texts by height on the page, for the line each number is on.
    let mut lines: Vec<&Label> = texts.iter().filter(|l| l.2.is_finite() && l.3.is_finite() && l.3 > 0.0).collect();
    lines.sort_by(|a, b| a.2.y.total_cmp(&b.2.y));
    let alone = |n: &Label| {
        let gap = TAG_LINE_GAP * n.3;
        let first = lines.partition_point(|l| l.2.y < n.2.y - TAG_LINE_SAME * n.3);
        !lines.get(first..).unwrap_or_default().iter().take_while(|l| l.2.y <= n.2.y + TAG_LINE_SAME * n.3).any(|l| {
            l.0 != n.0
                && !(l.1 == n.1 && l.2.dist(n.2) <= 0.5 * n.3)
                && l.3 >= TAG_LINE_SIZE.0 * n.3
                && l.3 <= TAG_LINE_SIZE.1 * n.3
                && right(l) >= n.2.x - gap
                && l.2.x <= right(n) + gap
        })
    };
    let mut seen = std::collections::HashSet::new();
    let mut found = Vec::new();
    for (h, t, at, nh, _) in numbers {
        if found.len() >= MAX_UNTRACED_TAGS {
            break;
        }
        let key = t.trim().to_ascii_uppercase();
        if !(at.is_finite() && in_views(*at)) || taken.contains(&key) || seen.contains(&key) || !alone(&(*h, t.clone(), *at, *nh, false)) {
            continue;
        }
        seen.insert(key);
        let printed = |l: &&&Label| {
            let side = l.1.chars().count() as f64 * l.3 * LABEL_CHAR_WIDTH + TAG_NUMBER_SIDE * l.3;
            (at.y - l.2.y).abs() <= TAG_NUMBER_REACH * l.3
                && (at.x - l.2.x).abs() <= side
                && *nh >= TAG_SIZE_BAND.0 * l.3
                && *nh <= TAG_SIZE_BAND.1 * l.3
        };
        let name = free.iter().filter(printed).min_by(|a, b| a.2.dist(*at).total_cmp(&b.2.dist(*at)).then_with(|| a.1.cmp(&b.1)));
        let (text, spot) = match name {
            Some(l) => {
                let over = free
                    .iter()
                    .filter(|o| {
                        o.0 != l.0
                            && o.2.y - l.2.y >= TAG_LINE_PITCH.0 * l.3
                            && o.2.y - l.2.y <= TAG_LINE_PITCH.1 * l.3
                            && (centre(o) - centre(l)).abs() <= 2.0 * l.3
                            && (o.3 - l.3).abs() <= 0.3 * l.3
                    })
                    .min_by(|a, b| a.2.y.total_cmp(&b.2.y));
                let text = match over {
                    Some(o) => format!("{} {}", o.1.trim(), l.1.trim()),
                    None => l.1.trim().to_string(),
                };
                (text, l.2)
            }
            None => (String::new(), *at),
        };
        found.push(FoundRoom {
            name: text,
            number: Some(t.trim().to_string()),
            at: spot,
            label: *h,
            text_height: *nh,
            outline: Vec::new(),
            area: 0.0,
            perimeter: 0.0,
            confidence: 0.5,
            outline_basis: Some("its room tag, with no closed outline traced round it on the plan".into()),
        });
    }
    found
}

/// A room's number is printed with its name: within this of the name's ends, sideways, in the
/// name's text height (a centred number under a name drawn from its left end).
const TAG_NUMBER_SIDE: f64 = 2.0;

/// The room number texts of a trace by their height on the page, to find the number a name is
/// printed with without looking through every text of a print set.
pub(crate) struct NumbersByY {
    /// (where, text height), lowest first.
    at: Vec<(Vec2, f64)>,
}

impl NumbersByY {
    fn new(numbers: &[Label]) -> Self {
        Self::of(numbers.iter().filter(|n| !equipment_mark_number(&n.1)).map(|n| (n.2, n.3)))
    }

    /// From the room numbers' (where, text height); an equipment mark's ([`equipment_mark_number`])
    /// left out by the caller.
    pub(crate) fn of(numbers: impl Iterator<Item = (Vec2, f64)>) -> Self {
        let mut at: Vec<(Vec2, f64)> = numbers.filter(|(p, _)| p.x.is_finite() && p.y.is_finite()).collect();
        at.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        Self { at }
    }

    /// The numbers from `y0` to `y1`.
    fn band(&self, y0: f64, y1: f64) -> impl Iterator<Item = &(Vec2, f64)> {
        let first = self.at.partition_point(|(p, _)| p.y < y0);
        self.at.get(first..).unwrap_or_default().iter().take_while(move |(p, _)| p.y <= y1)
    }

    /// A number of about the size `h` just under `at` (an equipment room's `AHU` over its number).
    fn below(&self, at: Vec2, h: f64) -> bool {
        h.is_finite()
            && h > 0.0
            && self.band(at.y - 3.0 * h, at.y - 0.5 * h).any(|(q, nh)| (*nh - h).abs() <= 0.3 * h && (q.x - at.x).abs() <= 3.0 * h)
    }

    /// A number printed with a name of `chars` characters at `at` (height `h`), as a room tag
    /// prints them: the name's size ([`TAG_SIZE_BAND`]), under, over or beside it within
    /// [`TAG_NUMBER_REACH`] of its height, and no farther sideways than its length (whichever end
    /// the text is drawn from) and [`TAG_NUMBER_SIDE`].
    pub(crate) fn printed_with(&self, at: Vec2, h: f64, chars: usize) -> bool {
        if !(h.is_finite() && h > 0.0) {
            return false;
        }
        let side = chars as f64 * h * LABEL_CHAR_WIDTH + TAG_NUMBER_SIDE * h;
        let reach = TAG_NUMBER_REACH * h;
        self.band(at.y - reach, at.y + reach).any(|(q, nh)| *nh >= TAG_SIZE_BAND.0 * h && *nh <= TAG_SIZE_BAND.1 * h && (q.x - at.x).abs() <= side)
    }
}

/// The fewest room tags (a name with a room word and the number printed with it) a plan's tag
/// style is read from: with fewer, every room number shape stays a room's.
const TAG_STYLE_MIN_PAIRS: usize = 3;
/// The least share of a plan's room tags a number shape is printed in to be one of its room
/// numbers' shapes (with at least two of them): a keynote by a name now and then is not.
const TAG_STYLE_SHARE: f64 = 0.2;
/// The most names weighed for a plan's tag style (a print set's thousands of texts).
const TAG_STYLE_MAX_NAMES: usize = 5000;

/// A room number's shape: each digit `9`, each letter `A` (`101` → `999`, `M101` → `A999`).
pub(crate) fn number_shape(t: &str) -> String {
    t.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_digit() {
                '9'
            } else if c.is_alphabetic() {
                'A'
            } else {
                c
            }
        })
        .collect()
}

/// The shapes of a plan's room numbers, read off its room tags (Q6899): each name with a room word
/// (`rooms.names`; a name, not a note's or a legend's line) and the number printed with it as a room tag prints them (its size, under,
/// over or beside it: [`NumbersByY::printed_with`]), the nearest; the shapes ([`number_shape`])
/// at least [`TAG_STYLE_SHARE`] of those tags (and two) are printed in. A plan numbering its rooms
/// `101` prints its keynotes, detail and dimension pieces (`12`, `23`) in other shapes, and those
/// number no room on it. `None`: fewer than [`TAG_STYLE_MIN_PAIRS`] such tags (no style read:
/// every room number shape is a room's). `names` and `numbers` are (text, where, height).
pub(crate) fn tag_number_shapes<'a>(
    names: impl IntoIterator<Item = (&'a str, Vec2, f64)>,
    numbers: &[(&str, Vec2, f64)],
) -> Option<std::collections::BTreeSet<String>> {
    let mut by_y: Vec<&(&str, Vec2, f64)> =
        numbers.iter().filter(|(t, at, h)| at.is_finite() && h.is_finite() && *h > 0.0 && room_number(t)).collect();
    by_y.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut pairs = 0usize;
    for (name, at, h) in names.into_iter().take(TAG_STYLE_MAX_NAMES) {
        // (A room's name: a note's or a legend's line with a room word in it is none.)
        if !(at.is_finite() && h.is_finite() && h > 0.0) || room_name_score(name) < 3 || !crate::cmd::autospec::room_like_name(name) {
            continue;
        }
        let first = by_y.partition_point(|n| n.1.y < at.y - TAG_NUMBER_REACH * h);
        let band = by_y.get(first..).unwrap_or_default().iter().take_while(|n| n.1.y <= at.y + TAG_NUMBER_REACH * h).map(|n| (n.0, n.1, n.2));
        if let Some(n) = tag_number_of(name, at, h, band).and_then(|i| by_y.get(first + i)) {
            pairs += 1;
            *counts.entry(number_shape(n.0)).or_default() += 1;
        }
    }
    if pairs < TAG_STYLE_MIN_PAIRS {
        return None;
    }
    let least = (TAG_STYLE_SHARE * pairs as f64).ceil().max(2.0) as usize;
    let shapes: std::collections::BTreeSet<String> = counts.into_iter().filter(|(_, n)| *n >= least).map(|(s, _)| s).collect();
    (!shapes.is_empty()).then_some(shapes)
}

/// The number a room tag prints with its name `name` at `at` (height `h`) among `numbers`
/// ((text, where, height)): the nearest of the name's size ([`TAG_SIZE_BAND`]) under, over or
/// beside it within [`TAG_NUMBER_REACH`] of its height and no farther sideways than its length
/// and [`TAG_NUMBER_SIDE`] ([`NumbersByY::printed_with`]'s reach). Its place in `numbers`.
pub(crate) fn tag_number_of<'a>(name: &str, at: Vec2, h: f64, numbers: impl IntoIterator<Item = (&'a str, Vec2, f64)>) -> Option<usize> {
    if !(at.is_finite() && h.is_finite() && h > 0.0) {
        return None;
    }
    let side = name.chars().count() as f64 * h * LABEL_CHAR_WIDTH + TAG_NUMBER_SIDE * h;
    let reach = TAG_NUMBER_REACH * h;
    numbers
        .into_iter()
        .enumerate()
        .filter(|(_, (_, q, nh))| {
            (q.y - at.y).abs() <= reach && (q.x - at.x).abs() <= side && *nh >= TAG_SIZE_BAND.0 * h && *nh <= TAG_SIZE_BAND.1 * h
        })
        .min_by(|(_, a), (_, b)| a.1.dist(at).total_cmp(&b.1.dist(at)).then_with(|| a.0.cmp(b.0)))
        .map(|(i, _)| i)
}

/// Whether a number-shaped text is an equipment or fixture mark (`EQ15`, `EF12`: its letters an
/// equipment mark's by the rule data, `equipment.marks` and `rooms.equipment_number_prefixes`),
/// printed under the item's name: it numbers no room.
pub(crate) fn equipment_mark_number(t: &str) -> bool {
    let up = t.trim().to_ascii_uppercase();
    let letters: String = up.chars().take_while(char::is_ascii_alphabetic).collect();
    !letters.is_empty()
        && (cadaddy_mepfix::wordrules::words("equipment.marks").contains(&letters.as_str())
            || cadaddy_mepfix::wordrules::words("rooms.equipment_number_prefixes").contains(&letters.as_str()))
}

/// Whether a plain text (not a tag block's attribute) at `at`, height `h`, reads as a room's
/// name by the rule data (Q6324): a room or unit-type word (`rooms.names`), or another name
/// printed with its room number as a room tag prints them. An equipment or device tag, a note or
/// a callout with no room word and no number (`FLOOR SINK`) never.
pub(crate) fn reads_as_room_name(t: &str, at: Vec2, h: f64, numbers: &NumbersByY) -> bool {
    match room_name_score(t) {
        0 => false,
        1 => numbers.printed_with(at, h, t.chars().count()),
        _ => true,
    }
}

/// Examples kept per reason in [`NameCandidates`].
const CANDIDATE_EXAMPLES: usize = 5;

/// The texts a room trace read and what became of them: outside the plan views it reads, a room
/// number, a name kept for the trace, or a name dropped for a reason (a note's line, a title
/// block's words, a device's tag, no room word and no room number printed with it…). Every text
/// is counted once: `texts = outside_plan_views + numbers + kept + Σ dropped`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NameCandidates {
    pub texts: usize,
    pub outside_plan_views: usize,
    pub numbers: usize,
    pub kept: usize,
    pub dropped: std::collections::BTreeMap<&'static str, usize>,
    /// A few of each reason's texts (the first read).
    pub examples: std::collections::BTreeMap<&'static str, Vec<String>>,
}

impl NameCandidates {
    fn drop(&mut self, why: &'static str, text: &str) {
        *self.dropped.entry(why).or_default() += 1;
        let ex = self.examples.entry(why).or_default();
        if ex.len() < CANDIDATE_EXAMPLES {
            ex.push(text.chars().take(40).collect());
        }
    }

    /// Another region's candidates added to these (a print set read sheet by sheet: every
    /// region reads the same texts, so the texts outside every region are those none took).
    fn add_region(&mut self, o: &NameCandidates) {
        self.texts = self.texts.max(o.texts);
        self.numbers += o.numbers;
        self.kept += o.kept;
        for (k, v) in &o.dropped {
            *self.dropped.entry(k).or_default() += v;
        }
        for (k, v) in &o.examples {
            let ex = self.examples.entry(k).or_default();
            ex.extend(v.iter().take(CANDIDATE_EXAMPLES.saturating_sub(ex.len())).cloned());
        }
        let inside = self.numbers + self.kept + self.dropped.values().sum::<usize>();
        self.outside_plan_views = self.texts.saturating_sub(inside);
    }

    /// As `rooms.list` and the job's report give it.
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "texts": self.texts,
            "outside_plan_views": self.outside_plan_views,
            "numbers": self.numbers,
            "kept": self.kept,
            "dropped": self.dropped,
            "examples": self.examples,
        })
    }
}

/// A room tag block's attribute: `Some(true)` for the room's name (`NAME`, `ROOM_NAME`, `RM NAME`),
/// `Some(false)` for its number (`NUMBER`, `ROOM_NO`, `RM#`), else `None`.
pub(crate) fn tag_attribute(tag: &str) -> Option<bool> {
    let t: String = tag.to_ascii_uppercase().chars().filter(char::is_ascii_alphanumeric).collect();
    let t = ["ROOM", "SPACE", "RM"].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(&t);
    match t {
        "NAME" | "NAM" => Some(true),
        "NUMBER" | "NUM" | "NO" | "NBR" | "" => Some(false),
        _ => None,
    }
}

/// A name or number candidate: (handle, text, where, height, from a room tag block's attribute).
type Label = (cadaddy_doc::Handle, String, Vec2, f64, bool);

/// The rooms of the current space, from its name labels: texts, and the name and number
/// attributes of room tag blocks. With a building spec, the labels on its room tag layers (else
/// the texts naming its rooms), traced on what bounds rooms ([`crate::cmd::bspec::room_plan`]).
/// Each outline takes its best name whatever order the labels were drawn in.
pub(crate) fn rooms_found(s: &mut Session) -> Result<Vec<FoundRoom>> {
    rooms_found_in(s, None)
}

/// The labels to trace, best room names first. With `regions` (sheet rectangles, `[x0, y0, x1,
/// y1]`): only the labels inside one, each region's best [`MAX_ROOMS_PER_REGION`] in turn, so a
/// print set's later sheets are read as fully as its first ones; else the drawing's best
/// [`MAX_ROOMS`].
fn labels_to_trace<T>(mut names: Vec<T>, at: impl Fn(&T) -> Vec2, score: impl Fn(&T) -> u8, regions: Option<&[[f64; 4]]>) -> Vec<T> {
    // A room or unit-type word claims its outline before another label in the same room.
    names.sort_by_key(|n| std::cmp::Reverse(score(n)));
    let Some(regions) = regions else {
        names.truncate(MAX_ROOMS);
        return names;
    };
    let inside = |r: &[f64; 4], p: Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
    let mut per: Vec<Vec<T>> = regions.iter().map(|_| Vec::new()).collect();
    for n in names {
        let p = at(&n);
        if let Some(i) = regions.iter().position(|r| inside(r, p))
            && let Some(list) = per.get_mut(i)
            && list.len() < MAX_ROOMS_PER_REGION
        {
            list.push(n);
        }
    }
    per.into_iter().flatten().take(MAX_ROOMS_ALL_REGIONS).collect()
}

/// Two outlines are one loop: the same corners, whichever each starts at and whichever way it
/// goes round.
fn same_loop(a: &[Vec2], b: &[Vec2]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let area = |p: &[Vec2]| cadaddy_geom::shoelace(p).abs();
    (area(a) - area(b)).abs() <= 1e-6 * area(a).max(1.0) && a.iter().all(|p| b.iter().any(|q| p.dist(*q) < 1e-6))
}

/// An object smaller than this, inches, is a speck of a plan's stipple (a wall's, a slab's).
const SPECK_MAX_IN: f64 = 1.0;
/// A plan with at least this share of specks is stippled, and traced without them.
const STIPPLED_SHARE: f64 = 0.25;

/// A label's width per character, in its text height (a room tag's capitals).
const LABEL_CHAR_WIDTH: f64 = 0.6;
/// A tag's number is within this of its name, in the name's text height (under its last line:
/// a two-line name, `DOUBLE Q ADA` over `(TUB)`, puts it about 5 heights from the first; the
/// next room's tag is 10 or more away).
const TAG_NUMBER_REACH: f64 = 5.5;
/// The least a room its label doesn't fit inside may be, sq ft (a smaller loop under a label is a
/// piece of furniture's linework).
const OVERHUNG_ROOM_MIN_SQFT: f64 = 40.0;

/// [`rooms_found`], the labels read only inside `regions` (sheet rectangles), sheet by sheet.
/// Room traces remembered per drawing.
const TRACES_KEPT: usize = 4;

/// The rooms traced in a drawing state (the drawing as a command left it, shared with undo), so
/// asking again in the same state reads them instead of tracing again: a model with no room
/// elements traced its plan (up to 103 s) on every `rooms.list`, `rooms.build` and
/// `bim_props fill`, and a job asked about 6 times. "No rooms" is remembered too. Any edit makes
/// a new drawing state, so an edited wall or label is traced again.
#[derive(Clone, Debug, Default)]
pub struct TraceCache {
    traces: Vec<Trace>,
    /// The latest traces by what they were traced from, whichever drawing state that was: an
    /// edit that changes nothing a trace reads (a stair, device or run line, a line off the plan,
    /// the model a rebuild regenerated) reads the rooms again instead of tracing them. Every
    /// update of an associative model traced its plan's rooms again (8 s on a 13-room plan),
    /// also when the edit bounded no room and nothing was rebuilt.
    by_inputs: Vec<(cadaddy_doc::Space, Option<Vec<[f64; 4]>>, std::sync::Arc<TraceInputs>, std::sync::Arc<RoomTrace>)>,
    /// How many times the labels' outlines were searched (the trace's costly part) in this drawing.
    traced: usize,
    /// How many times the drawing was read for a trace at all (its labels, plan, door leaves and
    /// wall runs gathered: on a print set minutes even when the search is then found again).
    read: usize,
    /// What a job's rooms stage read, while the job's later steps run ([`settle_rooms`]).
    settled: Option<SettledRooms>,
    /// The latest traces by what was asked (space, regions, which names), whichever drawing
    /// state they were traced in: after a job's rooms stage, the stage's own trace.
    last_asked: Vec<(cadaddy_doc::Space, Option<Vec<[f64; 4]>>, NameRule, std::sync::Arc<RoomTrace>)>,
}

/// Which labels a room trace takes for names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NameRule {
    /// A room or unit-type word, or another name printed with its room number or whose room holds
    /// one (a floor plan's names, Q6324).
    #[default]
    Any,
    /// Only names printed with their room number: another trade's plan of a floor, which may
    /// number the rooms the architectural plan names, never name them from its notes and legends
    /// (Q6324).
    Numbered,
    /// A plan that names its rooms with no numbers (Q6854: an equipment plan naming a small
    /// building's rooms, its floor plan naming none): a name with no room word is a room's when it
    /// traces one, with or without a number in it. Notes, sentences, equipment and device tags are
    /// no names all the same, and a name that closes no room makes none.
    Unnumbered,
}

/// Traces remembered by what was asked ([`TraceCache::last_asked`]).
const ASKED_KEPT: usize = 8;

/// The rooms a job's rooms stage read: the plan views it read them on (none: the whole drawing)
/// and how many rooms it kept. The steps after it read the plan's rooms the same way: with none,
/// they have none (no trace); asked about the whole drawing, they are traced on those views (as
/// the stage traced them, so remembered). A roomless job traced its whole set three more times
/// after its rooms stage, ~400 s each, finding none each time (Q6362).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SettledRooms {
    pub regions: Vec<[f64; 4]>,
    pub rooms: usize,
}

/// Room traces in the current drawing from now on read the plan as `settled` says (`None`: as
/// asked). A job sets it for each stage after its rooms stage and clears it when the job stops.
pub(crate) fn settle_rooms(s: &mut Session, settled: Option<SettledRooms>) {
    if let Ok(st) = s.state_mut() {
        st.room_trace.settled = settled;
    }
}

/// What the current drawing's room traces read the plan as ([`settle_rooms`]).
pub(crate) fn settled_rooms(s: &Session) -> Option<SettledRooms> {
    s.state().ok().and_then(|st| st.room_trace.settled.clone())
}

/// Traces remembered by their inputs: one a sheet region of a print set (each traced on its own).
const INPUT_TRACES_KEPT: usize = 64;

/// What the outline search of a room trace reads, past the labels: the labels to trace and the
/// numbers they may take, the plan it traces on (its objects, the door leaves and wall-run
/// joints drawn across, and the layers, blocks and header values they are drawn with), the
/// drawing unit and the sheet's area. The same inputs trace the same rooms.
#[derive(Debug)]
pub(crate) struct TraceInputs {
    k: f64,
    sheet: f64,
    names: Vec<Label>,
    numbers: Vec<Label>,
    model: Vec<std::sync::Arc<Entity>>,
    leaves: Vec<(cadaddy_doc::Common, cadaddy_doc::Line)>,
    header: cadaddy_doc::Header,
    layers: Vec<cadaddy_doc::Layer>,
    blocks: cadaddy_doc::shared::Shared<std::collections::BTreeMap<String, std::sync::Arc<cadaddy_doc::Block>>>,
    /// Which labels were taken for names.
    rule: NameRule,
}

impl TraceInputs {
    fn same_as(&self, o: &TraceInputs) -> bool {
        self.rule == o.rule
            && self.k.to_bits() == o.k.to_bits()
            && self.sheet.to_bits() == o.sheet.to_bits()
            && self.names == o.names
            && self.numbers == o.numbers
            && self.leaves == o.leaves
            && self.layers == o.layers
            && self.header == o.header
            && self.blocks == o.blocks
            && self.model.len() == o.model.len()
            // An object no edit touched is the very same one (shared by both states).
            && self.model.iter().zip(&o.model).all(|(a, b)| std::sync::Arc::ptr_eq(a, b) || a == b)
    }
}

#[derive(Clone, Debug)]
struct Trace {
    state: std::sync::Weak<Drawing>,
    space: cadaddy_doc::Space,
    regions: Option<Vec<[f64; 4]>>,
    /// Which labels were taken for names.
    rule: NameRule,
    rooms: std::sync::Arc<RoomTrace>,
}

/// Whether a trace of `old` holds for `now`: the same model objects (their chunks still shared:
/// nothing in model space changed) and the same of everything else the trace reads (units and
/// the other header values, layers, blocks, the building spec, the job's sheets). A command that
/// took the drawing for writing and changed nothing there (`bim.props.fill` reseating no device)
/// leaves a new state the old trace still holds for.
fn trace_holds(old: &Drawing, now: &Drawing) -> bool {
    old.model.unchanged_from(&now.model)
        && old.blocks.same(&now.blocks)
        && old.header == now.header
        && old.building_spec == now.building_spec
        && old.agent == now.agent
        && old.layers == now.layers
}

impl TraceCache {
    fn get(
        &self,
        d: &std::sync::Arc<Drawing>,
        space: &cadaddy_doc::Space,
        regions: Option<&[[f64; 4]]>,
        rule: NameRule,
    ) -> Option<std::sync::Arc<RoomTrace>> {
        let same_ask = |t: &&Trace| t.space == *space && t.regions.as_deref() == regions && t.rule == rule;
        let exact = self.traces.iter().filter(same_ask).find(|t| std::ptr::eq(t.state.as_ptr(), std::sync::Arc::as_ptr(d)));
        // In paper space only the very same state: its objects are a layout's, not compared here.
        let holds =
            || self.traces.iter().filter(same_ask).filter(|_| !space.is_paper()).find(|t| t.state.upgrade().is_some_and(|old| trace_holds(&old, d)));
        exact.or_else(holds).map(|t| std::sync::Arc::clone(&t.rooms))
    }
    fn put(
        &mut self,
        d: &std::sync::Arc<Drawing>,
        space: cadaddy_doc::Space,
        regions: Option<&[[f64; 4]]>,
        rule: NameRule,
        rooms: std::sync::Arc<RoomTrace>,
    ) {
        // States nothing holds any more can't be asked about again.
        self.traces.retain(|t| t.state.strong_count() > 0);
        if self.traces.len() >= TRACES_KEPT {
            self.traces.remove(0);
        }
        self.traces.push(Trace { state: std::sync::Arc::downgrade(d), space, regions: regions.map(<[_]>::to_vec), rule, rooms });
    }
    /// The rooms last traced from these inputs (in this space and regions).
    fn by_inputs(&self, space: &cadaddy_doc::Space, regions: Option<&[[f64; 4]]>, inputs: &TraceInputs) -> Option<std::sync::Arc<RoomTrace>> {
        self.by_inputs
            .iter()
            .rev()
            .find(|(sp, rs, i, _)| sp == space && rs.as_deref() == regions && i.same_as(inputs))
            .map(|(.., rooms)| std::sync::Arc::clone(rooms))
    }
    fn put_inputs(&mut self, space: cadaddy_doc::Space, regions: Option<&[[f64; 4]]>, inputs: TraceInputs, rooms: std::sync::Arc<RoomTrace>) {
        self.traced += 1;
        // An edit and its undo (a wall moved and moved back) each find their plan's trace.
        if self.by_inputs.len() >= INPUT_TRACES_KEPT {
            self.by_inputs.remove(0);
        }
        self.by_inputs.push((space, regions.map(<[_]>::to_vec), std::sync::Arc::new(inputs), rooms));
    }
    /// How many traces are remembered.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.traces.len()
    }
    /// How many times the labels' outlines were searched.
    #[cfg(test)]
    pub(crate) fn traced(&self) -> usize {
        self.traced
    }
    /// How many times the drawing was read for a room trace (not found in the remembered traces).
    pub(crate) fn reads(&self) -> usize {
        self.read
    }
    /// The latest trace asked this way, in any drawing state.
    fn asked(&self, space: &cadaddy_doc::Space, regions: Option<&[[f64; 4]]>, rule: NameRule) -> Option<std::sync::Arc<RoomTrace>> {
        self.last_asked
            .iter()
            .rev()
            .find(|(sp, rs, n, _)| sp == space && rs.as_deref() == regions && *n == rule)
            .map(|(.., t)| std::sync::Arc::clone(t))
    }
    fn put_asked(&mut self, space: cadaddy_doc::Space, regions: Option<&[[f64; 4]]>, rule: NameRule, trace: std::sync::Arc<RoomTrace>) {
        self.last_asked.retain(|(sp, rs, n, _)| !(*sp == space && rs.as_deref() == regions && *n == rule));
        if self.last_asked.len() >= ASKED_KEPT {
            self.last_asked.remove(0);
        }
        self.last_asked.push((space, regions.map(<[_]>::to_vec), rule, trace));
    }
}

/// [`trace_rooms_in`], read from the drawing state's remembered trace when there is one
/// ([`TraceCache`]).
pub(crate) fn rooms_found_in(s: &mut Session, regions: Option<&[[f64; 4]]>) -> Result<Vec<FoundRoom>> {
    Ok(room_trace_in(s, regions)?.rooms.clone())
}

/// [`rooms_found_in`] with the names whose search stopped at its reach ([`RoomTrace`]).
pub(crate) fn room_trace_in(s: &mut Session, regions: Option<&[[f64; 4]]>) -> Result<std::sync::Arc<RoomTrace>> {
    room_trace_of(s, regions, NameRule::Any)
}

/// [`room_trace_in`] taking the names `rule` says ([`NameRule::Unnumbered`]: a plan that names its
/// rooms with no numbers).
pub(crate) fn room_trace_by(s: &mut Session, regions: Option<&[[f64; 4]]>, rule: NameRule) -> Result<std::sync::Arc<RoomTrace>> {
    room_trace_of(s, regions, rule)
}

fn room_trace_of(s: &mut Session, regions: Option<&[[f64; 4]]>, rule: NameRule) -> Result<std::sync::Arc<RoomTrace>> {
    let space = s.space();
    // After a job's rooms stage: what it read (no rooms: none; the whole drawing: its views).
    let settled = if space.is_paper() { None } else { s.state()?.room_trace.settled.clone() };
    let regions = match &settled {
        Some(st) if st.rooms == 0 => return Ok(std::sync::Arc::new(RoomTrace::default())),
        Some(st) if regions.is_none() && !st.regions.is_empty() => Some(st.regions.as_slice()),
        _ => regions,
    };
    let state = std::sync::Arc::clone(&s.state()?.doc);
    if let Some(trace) = s.state()?.room_trace.get(&state, &space, regions, rule) {
        return Ok(trace);
    }
    // The rooms stage's own trace (the plan as it read it: the job's later steps add the model,
    // not the plan's rooms).
    if settled.is_some()
        && let Some(trace) = s.state()?.room_trace.asked(&space, regions, rule)
    {
        return Ok(trace);
    }
    if let Ok(st) = s.state_mut() {
        st.room_trace.read = st.room_trace.read.saturating_add(1);
    }
    let trace = std::sync::Arc::new(trace_rooms_in(s, regions, rule)?);
    if let Ok(st) = s.state_mut() {
        st.room_trace.put_asked(space.clone(), regions, rule, std::sync::Arc::clone(&trace));
        // Traced in the state it was asked in (the trace changes nothing): remembered for it.
        if std::sync::Arc::ptr_eq(&st.doc, &state) {
            st.room_trace.put(&state, space, regions, rule, std::sync::Arc::clone(&trace));
        }
    }
    Ok(trace)
}

/// The rooms around the plan's name labels, traced.
fn trace_rooms_in(s: &mut Session, regions: Option<&[[f64; 4]]>, rule: NameRule) -> Result<RoomTrace> {
    // Several sheets: each traced on its own objects. A room left open on one (a doorway the
    // print draws no leaf across) widens its search window to the plan's extents: those of the
    // one sheet, not of every sheet side by side (where one open room searched them all).
    if let Some(rs) = regions.filter(|r| r.len() > 1) {
        let inside = |r: &[f64; 4], p: Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
        let mut out = RoomTrace::default();
        // A long trace says which plan view it is on (one line a view once it takes a while).
        let started = web_time::Instant::now();
        for (i, r) in rs.iter().enumerate() {
            if out.rooms.len() >= MAX_ROOMS_ALL_REGIONS {
                break;
            }
            if i > 0 && started.elapsed().as_secs_f64() > 2.0 {
                crate::cmd::guided::progress_line(&format!(
                    "  room trace: plan view {} of {}, {} rooms so far, {:.0} s",
                    i + 1,
                    rs.len(),
                    out.rooms.len(),
                    started.elapsed().as_secs_f64()
                ));
            }
            // A label is its first region's (as one trace of them all took it).
            let earlier = rs.get(..i).unwrap_or_default();
            if earlier.contains(r) {
                continue;
            }
            let found = trace_rooms_in(s, Some(std::slice::from_ref(r)), rule)?;
            out.candidates.add_region(&found.candidates);
            out.rooms.extend(found.rooms.into_iter().filter(|f| !earlier.iter().any(|e| inside(e, f.at))));
            out.beyond_reach.extend(found.beyond_reach.into_iter().filter(|(_, at, _)| !earlier.iter().any(|e| inside(e, *at))));
            out.untraced.extend(found.untraced.into_iter().filter(|f| !earlier.iter().any(|e| inside(e, f.at))));
        }
        out.rooms.truncate(MAX_ROOMS_ALL_REGIONS);
        out.untraced.truncate(MAX_UNTRACED_TAGS);
        return Ok(out);
    }
    // A slow phase (over 2 s) goes to the job's progress lines: which one held a long trace up.
    let started = web_time::Instant::now();
    let mut last = 0.0f64;
    let mut phase = |what: &str| {
        let now = started.elapsed().as_secs_f64();
        if now - last > 2.0 {
            crate::cmd::guided::progress_line(&format!("  room trace: {what} took {:.1} s", now - last));
        }
        last = now;
    };
    let (d, ents) = objects(s)?;
    let k = units_per_inch(d);
    let min_area = 16.0 * 144.0 * k * k;
    let ext = d.extents(&s.space());
    let sheet = (ext.width() * ext.height()).max(1e-9);
    let spec = d.building_spec.as_deref().and_then(|t| cadaddy_walk3d::BuildingSpec::from_json(t).ok());
    let tagged = spec.as_ref().is_some_and(|sp| crate::cmd::bspec::tags_carry_labels(sp, &ents));
    let on_tags: Vec<_> =
        ents.iter().copied().filter(|e| !tagged || spec.as_ref().is_some_and(|sp| crate::cmd::bspec::room_tag_layer(sp, &e.common.layer))).collect();
    let mut read = texts(&on_tags);
    lift_qualifiers(&mut read);
    // A note block's lines name no room (a general note's lines inside a roof area or the
    // sheet's border traced as rooms); their numbers stay numbers.
    let block = note_block_lines(&read);
    let mut all: Vec<Label> = read.into_iter().map(|(h, t, at, ht)| (h, t, at, ht, false)).collect();
    let in_block: std::collections::HashSet<cadaddy_doc::Handle> = block.iter().filter_map(|&i| all.get(i).map(|l| l.0)).collect();
    // Room tag blocks: their name and number attributes. The blocks themselves (a box or a bubble
    // around the tag) bound no room.
    let mut tag_blocks = std::collections::HashSet::new();
    let mut tag_numbers: Vec<Label> = Vec::new();
    // A room's name the import took for a repeated symbol's mark (three equipment closets' `AHU`
    // boxes alike: a symbol, the word its TAG): still the room's name where it was printed. (Names
    // only: a number on a symbol is a door's or a device's.)
    let mut symbol_names: Vec<Label> = Vec::new();
    // A room number the import took for a repeated symbol's mark (boxed room tags alike: a
    // symbol, the number its TAG): a room's number where the plan's tag style prints them (Q6899),
    // never one of the set's sheets (a detail callout's symbol).
    let mut symbol_numbers: Vec<Label> = Vec::new();
    for e in &on_tags {
        let EntityKind::Insert(i) = &e.kind else { continue };
        if !i.block.starts_with("PDF-SYM-") {
            continue;
        }
        for a in i.attribs.iter().filter(|a| a.tag.eq_ignore_ascii_case("TAG")) {
            let v = a.text.value.trim();
            let (at, h) = (a.text.justify_point(), a.text.height);
            let word = cadaddy_mepfix::wordrules::words("equipment.names").contains(&v.to_ascii_uppercase().as_str()) || room_name_score(v) >= 3;
            let printed = all.iter().any(|(_, t, q, _, _)| t.trim().eq_ignore_ascii_case(v) && q.dist(at) <= 0.5 * h.max(1e-9));
            if !v.is_empty() && v.chars().count() <= 40 && h.is_finite() && h > 0.0 && word && !room_number(v) && !printed {
                symbol_names.push((e.handle, v.to_string(), at, h, false));
            }
            if h.is_finite() && h > 0.0 && room_number(v) && !equipment_mark_number(v) && !printed {
                symbol_numbers.push((e.handle, v.to_string(), at, h, false));
            }
        }
    }
    all.extend(symbol_names);
    for e in &on_tags {
        let EntityKind::Insert(i) = &e.kind else { continue };
        // A title block (its sheet number, title, project, date) is not a room tag.
        let title_block = i.attribs.iter().any(|a| {
            let t = a.tag.to_ascii_uppercase();
            ["SHEET", "DWG", "TITLE", "PROJECT", "DATE", "SCALE", "DRAWN"].iter().any(|w| t.contains(w))
        });
        if title_block {
            continue;
        }
        for a in &i.attribs {
            let v = a.text.value.trim();
            if v.is_empty() || v.chars().count() > 40 {
                continue;
            }
            match tag_attribute(&a.tag) {
                Some(true) => all.push((e.handle, v.to_string(), a.text.justify_point(), a.text.height, true)),
                Some(false) => tag_numbers.push((e.handle, v.to_string(), a.text.justify_point(), a.text.height, true)),
                None => continue,
            }
            tag_blocks.insert(e.handle);
        }
    }
    // Untagged, a spec with rooms names them.
    let spec_rooms = spec.as_ref().filter(|sp| !tagged && !sp.rooms.is_empty()).map(|sp| sp.rooms.as_slice());
    // A detail or section callout's sheet (`A931`, `A952`) reads like a lettered room number: one
    // of the set's sheet numbers is no room's.
    let mut sheet_numbers: std::collections::BTreeSet<String> =
        spec.as_ref().map(|sp| sp.sheets.iter().map(|x| x.number.trim().to_ascii_uppercase()).collect()).unwrap_or_default();
    // The plans a name may be on (its trace looks across the largest holding it): the trace's
    // regions, the job's sheets, the spec's level plans.
    let mut footprints: Vec<[f64; 4]> = regions.map(<[_]>::to_vec).unwrap_or_default();
    // Every sheet of the set (the sheet list's too, not only the plans read): a callout's mark.
    let mut set_sheets = sheet_numbers.clone();
    if let Ok(Some(job)) = crate::cmd::guided::load_job(s) {
        sheet_numbers.extend(job.sheet_regions.iter().map(|r| r.number.split('/').next().unwrap_or(&r.number).trim().to_ascii_uppercase()));
        footprints.extend(job.sheet_regions.iter().map(crate::cmd::guided::SheetRegion::plan_rect));
        set_sheets.extend(crate::cmd::guided::job_sheet_numbers(&job));
    }
    set_sheets.extend(sheet_numbers.iter().cloned());
    // A detail or section callout (a symbol marked with one of the set's sheets, `D-901`) is a
    // note on the plan, no room's boundary: the box it draws round what it details cuts no room
    // in two (Q6351: a unit's trace closed on one, and the unit had no room).
    for e in &ents {
        let EntityKind::Insert(i) = &e.kind else { continue };
        if i.attribs.iter().any(|a| set_sheets.contains(&a.text.value.trim().to_ascii_uppercase())) {
            tag_blocks.insert(e.handle);
        }
    }
    footprints.extend(spec.iter().flat_map(|sp| sp.levels.iter().filter_map(|l| l.region)));
    footprints.retain(|r| r.iter().all(|v| v.is_finite()));
    // A view callout's label (`A12`) on a plan numbering its rooms in digits: no room's number
    // either (Q6365: a callout numbered the note beside it as a room).
    let in_regions = |p: Vec2| {
        regions.is_none_or(|rs| rs.iter().any(|r| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3])))
    };
    // A dimension string's plain figure (`2160` beside `3'-0"`) numbers no room either (Q6298).
    let dims = dimension_figures(&ents);
    let callouts = CalloutLabels::new(
        sheet_numbers.iter().map(String::as_str),
        all.iter().filter(|(h, t, at, _, tag)| !tag && room_number(t) && in_regions(*at) && !dims.contains(h)).map(|l| l.1.as_str()),
    );
    let mut numbers: Vec<Label> = all
        .iter()
        .filter(|(h, t, _, _, tag)| {
            !tag && room_number(t) && !sheet_numbers.contains(&t.trim().to_ascii_uppercase()) && !callouts.is_callout(t) && !dims.contains(h)
        })
        .cloned()
        .collect();
    numbers.extend(tag_numbers);
    // The plan's room tag style (Q6899): the number shapes its room tags print (`101`, `M101`).
    // Its other numbers (keynotes, detail and dimension pieces: `12`, `23`) number no room, and a
    // symbol's mark in a room number's shape (a boxed room tag the import made a symbol of) does.
    // A number that is one of the set's sheets (a callout's) or a callout's label is a room's only
    // where a room's name is printed over it as its tag (rooms numbered `M101` in a set whose
    // mechanical sheets are M101...).
    symbol_numbers.retain(|l| in_regions(l.2));
    let sheet_like = |t: &str| {
        let up = t.trim().to_ascii_uppercase();
        sheet_numbers.contains(&up) || set_sheets.contains(&up) || callouts.is_callout(t)
    };
    let held: Vec<Label> =
        all.iter().filter(|(h, t, at, _, tag)| !tag && room_number(t) && in_regions(*at) && !dims.contains(h) && sheet_like(t)).cloned().collect();
    // Every number a tag may print: the plan's, its symbols' marks, those held back.
    let pool: Vec<&Label> = numbers.iter().filter(|l| !l.4).chain(&symbol_numbers).chain(&held).collect();
    let pool_spots: Vec<(&str, Vec2, f64)> = pool.iter().map(|(_, t, at, h, _)| (t.as_str(), *at, *h)).collect();
    let tag_style =
        tag_number_shapes(all.iter().filter(|(_, _, at, _, tag)| !tag && in_regions(*at)).map(|(_, t, at, h, _)| (t.as_str(), *at, *h)), &pool_spots);
    let in_style = |t: &str| tag_style.as_ref().is_none_or(|st| st.contains(&number_shape(t)));
    if tag_style.is_some() {
        // The numbers printed under a room's name (the name over or beside it, as a tag prints
        // them): their handles.
        let named: std::collections::HashSet<cadaddy_doc::Handle> = all
            .iter()
            .filter(|(_, t, at, _, tag)| !tag && in_regions(*at) && room_name_score(t) >= 1 && crate::cmd::autospec::room_like_name(t))
            .take(TAG_STYLE_MAX_NAMES)
            .filter_map(|(_, t, at, h, _)| {
                let i = tag_number_of(t, *at, *h, pool_spots.iter().copied())?;
                let n = pool.get(i)?;
                // Just under the name, within its width (a tag's second line).
                let wide = t.chars().count() as f64 * h * LABEL_CHAR_WIDTH;
                let under = n.2.y <= at.y + TAG_UNDER.0 * h && n.2.y >= at.y - TAG_UNDER.1 * h;
                (under && n.2.x >= at.x - h && n.2.x <= at.x + wide + h).then_some(n.0)
            })
            .collect();
        let numbered = |l: &Label| in_style(&l.1) && (!sheet_like(&l.1) || named.contains(&l.0));
        numbers.retain(|l| l.4 || numbered(l));
        numbers.extend(symbol_numbers.iter().chain(&held).filter(|l| numbered(l)).cloned());
    }
    // The room numbers by height on the page: a name's own number is looked for in the band
    // round it only (a print set's sheets side by side hold tens of thousands of texts).
    let numbers_by_y = NumbersByY::new(&numbers);
    // An equipment room tagged by the unit it houses: the word alone (`AHU`) over a room number,
    // as a room's tag prints its name over its number. (A plan's equipment tag has its own number:
    // `AHU-1`.)
    let numbered_below = |t: &str, at: Vec2, h: f64| {
        let w = t.trim().to_ascii_uppercase();
        cadaddy_mepfix::wordrules::words("equipment.names").contains(&w.as_str()) && numbers_by_y.below(at, h)
    };
    let score = |(_, t, at, h, tag): &Label| {
        if *tag {
            4
        } else if numbered_below(t, *at, *h) {
            1
        } else {
            room_name_score(t)
        }
    };
    // Room names come from inside the plan views read (`regions`; the whole drawing without), and
    // only texts that read as a room's name by the rule data (Q6324): a room tag block's name, a
    // room or unit-type word (`rooms.names`), or another name printed with its room number as a
    // tag prints them. Not a note's line or sentence, a note block's, a title block's or a stamp's
    // words ([`crate::cmd::autospec::room_like_name`]), an equipment or device tag, nor a callout
    // with no room word and no number (`FLOOR SINK`, `PROVIDE PLYWOOD`). Each text counted once by
    // what became of it ([`NameCandidates`]).
    let in_views = in_regions;
    let mut candidates = NameCandidates { texts: all.len(), ..NameCandidates::default() };
    let mut needs_number: std::collections::HashSet<cadaddy_doc::Handle> = std::collections::HashSet::new();
    let mut names: Vec<Label> = Vec::new();
    for l in &all {
        let (h, t, at, height, tag) = l;
        if !in_views(*at) {
            candidates.outside_plan_views += 1;
            continue;
        }
        if !tag && room_number(t) {
            if dims.contains(h) {
                candidates.drop("dimension_figure", t);
            } else if !in_style(t) {
                candidates.drop("number_not_in_the_plans_room_tag_style", t);
            } else {
                candidates.numbers += 1;
            }
            continue;
        }
        let why = if t.chars().count() > 40 {
            Some("too_long")
        } else if *tag {
            None
        } else if note_like(t) {
            Some("note_or_finish_code")
        } else if in_block.contains(h) {
            Some("note_block_line")
        } else if !legible_name(t) {
            // Linework read as letters (`JL TL YL KJ`, `Kkkkkkkk`, `-r-n-`), never a name.
            Some("illegible")
        } else if !crate::cmd::autospec::room_like_name(t) {
            Some("sentence_title_block_or_stamp")
        } else {
            match spec_rooms {
                Some(rs) => (!(t.chars().filter(|c| c.is_alphabetic()).count() >= 2 && rs.iter().any(|r| crate::cmd::bspec::names_room(r, t))))
                    .then_some("not_a_spec_room"),
                // Equipment and device tags (a panelboard label beside a room) never name it.
                None => match score(l) {
                    0 => Some("equipment_or_device_tag"),
                    // Numbered tags only: a name printed with its number.
                    _ if rule == NameRule::Numbered && !numbers_by_y.printed_with(*at, *height, t.chars().count()) => {
                        Some("not_printed_with_a_number")
                    }
                    // No room word and no number printed by it: a room's name only if the room it
                    // traces holds a room number of its size (a tag's name drawn from its left end,
                    // its number in the room's middle), checked once it is traced.
                    // (A plan that names its rooms with no numbers: none to check.)
                    // (A plan whose room tags print their name with their number (its tag style
                    // read): a name with no room word printed with none is no room's, whatever
                    // number its outline holds: a note's word by a keynote, Q6899.)
                    1 if rule != NameRule::Unnumbered && !numbers_by_y.printed_with(*at, *height, t.chars().count()) => {
                        if tag_style.is_some() {
                            Some("no_room_word_or_number")
                        } else {
                            needs_number.insert(*h);
                            None
                        }
                    }
                    _ => None,
                },
            }
        };
        match why {
            Some(w) => candidates.drop(w, t),
            None => names.push(l.clone()),
        }
    }
    // The best name claims its outline first, whatever the drawing order: a tag block's name, then
    // a room or unit-type word, then the tallest text, then by text and place. Read sheet by sheet,
    // the score alone orders them (then drawing order): there a taller label on the plan (a unit
    // type, a note) would claim a room's outline before the room's own name.
    if regions.is_none() {
        names.sort_by(|a, b| {
            score(b).cmp(&score(a)).then(b.3.total_cmp(&a.3)).then_with(|| a.1.cmp(&b.1)).then(b.2.y.total_cmp(&a.2.y)).then(a.2.x.total_cmp(&b.2.x))
        });
    }
    // The drawing's best names, or each sheet's best in turn (the stable sort keeps the order above).
    let read_names = names.len();
    // The names as read, for the room tags no outline traces round (below).
    let name_labels: Vec<Label> = if tag_style.is_some() { names.clone() } else { Vec::new() };
    let names = labels_to_trace(names, |n| n.2, score, regions);
    candidates.kept = names.len();
    if read_names > names.len() {
        *candidates.dropped.entry("over_the_trace_cap").or_default() += read_names - names.len();
    }
    phase("labels");
    // Every room is traced round a name: with none, there are no rooms, whatever the plan (its
    // room plan, door leaves and wall runs made for nothing took up to a minute on a big model).
    if names.is_empty() {
        let untraced = if tag_style.is_some() { untraced_tags(&[], &numbers, &name_labels, &all, in_regions) } else { Vec::new() };
        return Ok(RoomTrace { candidates, untraced, ..RoomTrace::default() });
    }
    // Read sheet by sheet: trace on the plans' own objects only (a whole print set side by side
    // is so large its trace tolerance - a fraction of the extents - opens every room).
    let plan = match regions.filter(|r| !r.is_empty()) {
        Some(rs) => {
            let inside =
                |c: Vec2| rs.iter().any(|r| c.x >= r[0].min(r[2]) && c.x <= r[0].max(r[2]) && c.y >= r[1].min(r[3]) && c.y <= r[1].max(r[3]));
            let objects: Vec<&std::sync::Arc<Entity>> =
                crate::cmd::bspec::plan_objects(d).into_iter().filter(|e| crate::cmd::bspec::centre(d, e).is_some_and(inside)).collect();
            // A stippled plan (grout, concrete, earth drawn as thousands of dots) is too dense to
            // search for a room's outline, and no speck bounds a room.
            let speck = |e: &Entity| {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                b.width().max(b.height()) < SPECK_MAX_IN * k
            };
            let specks = objects.iter().filter(|e| speck(e)).count();
            let stippled = specks as f64 >= STIPPLED_SHARE * objects.len() as f64;
            let keep: std::collections::HashSet<cadaddy_doc::Handle> = objects.iter().filter(|e| !(stippled && speck(e))).map(|e| e.handle).collect();
            crate::cmd::bspec::room_plan_of(s, &keep)?
        }
        None => crate::cmd::bspec::room_plan(s)?,
    };
    phase("plan");
    // Without the tag blocks: a tag's box is not its room.
    let plan = if tag_blocks.is_empty() || s.space().is_paper() {
        plan
    } else {
        let mut wd = plan.as_ref().unwrap_or(s).doc()?.clone();
        for h in &tag_blocks {
            wd.model.remove(*h);
        }
        let mut t = Session::empty();
        t.open_drawing(wd, "Room boundaries", None);
        Some(t)
    };
    // Doors close their rooms: each door swing's leaf, closed and open, drawn across its opening
    // (a print often draws the swing's arc alone, which leaves the room open at the door).
    let mut leaves = door_leaves(plan.as_ref().unwrap_or(s).doc()?, k);
    // A wall drawn block by block closes its rooms too: each run of faces drawn across its joints.
    {
        let pd = plan.as_ref().unwrap_or(s).doc()?;
        let objects = crate::cmd::bspec::plan_objects(pd);
        for (a, b) in unit_run_lines(&segments(&objects), k) {
            let line = cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(a.x, a.y, 0.0), b: cadaddy_geom::Vec3::new(b.x, b.y, 0.0) };
            leaves.push((cadaddy_doc::Common::default(), line));
        }
    }
    phase("tag blocks and door leaves");
    // Traced from these very inputs before (in another drawing state): the same rooms.
    let inputs = {
        let pd = plan.as_ref().unwrap_or(s).doc()?;
        TraceInputs {
            k,
            sheet,
            names: names.clone(),
            numbers: numbers.clone(),
            model: pd.model.iter().cloned().collect(),
            leaves: leaves.clone(),
            header: pd.header.clone(),
            layers: pd.layers.clone(),
            blocks: pd.blocks.clone(),
            rule,
        }
    };
    if let Some(rooms) = s.state()?.room_trace.by_inputs(&s.space(), regions, &inputs) {
        // The same names and numbers: what became of them as before. (The texts outside what it
        // reads may have changed: counted as read now.)
        let mut rooms = rooms.as_ref().clone();
        rooms.candidates.texts = candidates.texts;
        rooms.candidates.outside_plan_views = candidates.outside_plan_views;
        return Ok(rooms);
    }
    let plan = if leaves.is_empty() || s.space().is_paper() {
        plan
    } else {
        let mut wd = plan.as_ref().unwrap_or(s).doc()?.clone();
        for (common, line) in leaves {
            wd.add(&cadaddy_doc::Space::Model, common, EntityKind::Line(line))?;
        }
        let mut t = Session::empty();
        t.open_drawing(wd, "Room boundaries", None);
        Some(t)
    };
    let plan = plan.as_ref().unwrap_or(s);
    // How far each name's trace looks: across the largest plan holding it, else the whole plan
    // traced; at least [`ROOM_REACH_FT`].
    let plan_ext = plan.doc()?.extents(&plan.space());
    let least_reach = ROOM_REACH_FT * 12.0 * k;
    let reach_at = |p: Vec2| {
        let span = footprints
            .iter()
            .filter(|r| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]))
            .map(|r| (r[2] - r[0]).abs().max((r[3] - r[1]).abs()))
            .max_by(f64::total_cmp)
            .unwrap_or_else(|| plan_ext.width().max(plan_ext.height()));
        let reach = span * REACH_PLAN_SHARE;
        if reach.is_finite() && reach > least_reach { reach } else { least_reach }
    };
    let mut beyond_reach: Vec<(String, Vec2, f64)> = Vec::new();
    let mut out: Vec<FoundRoom> = Vec::new();
    // The names whose loop a room took already (its index in `out`): another room's tag in it,
    // when each has its own number (cut apart after the trace), else its number or a note.
    let mut shared: Vec<(usize, Label)> = Vec::new();
    // Rooms whose only number inside is another size than their name (taken when no tag is near).
    let mut any_size: Vec<(usize, String)> = Vec::new();
    // Whether each room in `out` was traced from round what its name is printed on.
    let mut out_probed: Vec<bool> = Vec::new();
    // Outlines that were a sheet's border or a view's frame ([`frames_area`]).
    let mut frames = 0usize;
    let mut outline_cache = None;
    let habitable_area = HABITABLE_MIN_SF * 144.0 * k * k;
    // A storey of a full set has thousands of names: say how far the trace is.
    // (Every TRACE_PROGRESS_EVERY names, and at least every TRACE_PROGRESS_SECS: a plan whose
    // names take long each is never silent for minutes.)
    let (mut total, trace_started) = (names.len(), web_time::Instant::now());
    let mut last_line = trace_started;
    let mut searching = std::time::Duration::ZERO;
    // Where each name is: a widened search's outline holding another name no room took is no
    // one room (the floor left over round rooms that don't close, shared by their names).
    let spots: Vec<(cadaddy_doc::Handle, Vec2)> = names.iter().map(|l| (l.0, l.2)).collect();
    // Each name is traced within the least reach first; one whose search stopped there with no
    // room is traced again across its whole plan after every other name took its room (a wider
    // window finds the floor left over round rooms that don't close: no name takes it first).
    let mut queue: std::collections::VecDeque<(Label, bool)> = names.into_iter().map(|l| (l, false)).collect();
    let mut traced = 0usize;
    while let Some(((h, name, at, height, tag), widened)) = queue.pop_front() {
        if traced > 0 && (traced.is_multiple_of(TRACE_PROGRESS_EVERY) || last_line.elapsed().as_secs_f64() >= TRACE_PROGRESS_SECS) {
            last_line = web_time::Instant::now();
            crate::cmd::guided::progress_line(&format!(
                "  room trace: {traced} of {total} names, {} rooms, {:.0} s ({:.0} s finding boundaries)",
                out.len(),
                trace_started.elapsed().as_secs_f64(),
                searching.as_secs_f64()
            ));
        }
        traced += 1;
        // The room around the label: the first outline, traced from the label's point, its middle,
        // just above or below it or just outside its box, that holds the whole label (a piece of furniture drawn under
        // the label - a mirrored unit's desk - traces a loop the label overhangs); else, as
        // before, the one its point traces.
        let th = if height.is_finite() && height > 0.0 { height } else { 6.0 * k };
        let wide = name.chars().count() as f64 * th * LABEL_CHAR_WIDTH;
        let seeds = [
            at,
            at + Vec2::new(wide / 2.0, th / 2.0),
            at + Vec2::new(wide / 2.0, 1.8 * th),
            at + Vec2::new(wide / 2.0, -1.2 * th),
            // Just outside the label's box, each side (a desk wider than the label's middle).
            at + Vec2::new(-1.5 * th, th / 2.0),
            at + Vec2::new(wide + 1.5 * th, th / 2.0),
            at + Vec2::new(wide / 2.0, 4.0 * th),
            at + Vec2::new(wide / 2.0, -3.0 * th),
        ];
        let corners = [
            at + Vec2::new(0.05 * wide, 0.1 * th),
            at + Vec2::new(0.95 * wide, 0.1 * th),
            at + Vec2::new(0.05 * wide, 0.9 * th),
            at + Vec2::new(0.95 * wide, 0.9 * th),
        ];
        let mut first: Option<(Vec<Vec2>, f64)> = None;
        let mut holds: Option<(Vec<Vec2>, f64)> = None;
        // Whether a loop holding its whole box took it for a note (below): no room is traced
        // round it then either.
        let mut note = false;
        let reach = if widened { reach_at(at) } else { least_reach };
        // Whether a search stopped at its reach (what lies farther was never searched).
        let mut capped = false;
        // Widened, from the name's point and middle only: the seeds round it found what is near
        // it (the furniture it is printed on) within the least reach already.
        let seeds = if widened { seeds.get(..WIDENED_SEEDS).unwrap_or(&seeds) } else { seeds.as_slice() };
        for (i, seed) in seeds.iter().copied().enumerate() {
            let search = web_time::Instant::now();
            let found = crate::cmd::hatch::loops_at_lazy_within(plan, seed, &mut outline_cache, Some(reach));
            searching += search.elapsed();
            let loops = match found {
                Ok(loops) => loops,
                Err(e) => {
                    capped |= crate::cmd::hatch::beyond_reach(&e);
                    continue;
                }
            };
            let Some(outer) = loops.iter().find(|l| l.outer).or(loops.first()) else { continue };
            let poly = polygon(outer);
            if poly.len() < 3 {
                continue;
            }
            let area = cadaddy_geom::shoelace(&poly).abs();
            // In the room: inside its outline or on one of its islands (furniture standing in it).
            let islands: Vec<Vec<Vec2>> = loops.iter().filter(|l| !l.outer).map(polygon).filter(|p| p.len() >= 3).collect();
            let in_room = |c: Vec2| cadaddy_geom::point_in_polygon(&poly, c) || islands.iter().any(|p| cadaddy_geom::point_in_polygon(p, c));
            // (The label in it: its point, or its whole box where its point sits on a line - a
            // storefront's - just outside: within half its height of the outline, the room's
            // number in it too. A note's point farther out, or a note on a notes box's edge, is no
            // room's label.)
            let whole = corners.iter().all(|c| in_room(*c));
            let on_edge = in_room(at)
                || (crate::cmd::guided::edge_distance(&poly, at) <= 0.5 * th
                    && numbers.iter().any(|(_, _, q, _, _)| cadaddy_geom::point_in_polygon(&poly, *q)));
            if whole && !on_edge && area >= min_area {
                note = true;
            }
            if area < min_area || !(i == 0 || in_room(at) || (whole && on_edge)) {
                continue;
            }
            if whole && !on_edge {
                continue;
            }
            if whole {
                holds = Some((poly, area));
                break;
            }
            // A loop the label overhangs is its room only when it is room-sized (not a desk).
            if i == 0 && area >= OVERHUNG_ROOM_MIN_SQFT * 144.0 * k * k {
                first = Some((poly, area));
            }
        }
        // A room to live in is at least a habitable room's size; any room at least the least
        // room's. A smaller loop round the name is what it is printed on (a bed, a tag's box):
        // the room is the loop round that.
        let least = if tag_words(&name).iter().any(|w| cadaddy_mepfix::wordrules::words("rooms.habitable").contains(&w.as_str())) {
            habitable_area
        } else {
            min_area
        };
        let (poly, area, probed) = match holds.or(first) {
            Some((poly, area)) if area >= least => (poly, area, false),
            _ if note => continue,
            _ if widened => {
                if capped {
                    beyond_reach.push((name, at, reach));
                }
                continue;
            }
            _ => {
                let search = web_time::Instant::now();
                let found = crate::cmd::bspec::outline_round_label_within(plan, at, &mut outline_cache, least, Some(reach), &mut capped);
                searching += search.elapsed();
                let Some((p, area)) = found
                    .filter(|p| p.len() >= 3)
                    .map(|p| {
                        let area = cadaddy_geom::shoelace(&p).abs();
                        (p, area)
                    })
                    .filter(|(_, area)| *area >= min_area)
                else {
                    if capped && !widened && reach_at(at) > least_reach {
                        // Traced again (counted again).
                        total += 1;
                        queue.push_back(((h, name, at, height, tag), true));
                    } else if capped {
                        beyond_reach.push((name, at, reach));
                    }
                    continue;
                };
                (p, area, true)
            }
        };
        // A room's trace holds its own tag: its point, a corner of its box, or its point on the
        // outline. A loop beside the tag (cut along a line through the tags, under the tag's
        // box) is another space's.
        if !holds_label(&poly, at, &corners, th) {
            continue;
        }
        if widened
            && spots.iter().any(|(sh, q)| {
                *sh != h && cadaddy_geom::point_in_polygon(&poly, *q) && !out.iter().any(|r| cadaddy_geom::point_in_polygon(&r.outline, *q))
            })
        {
            beyond_reach.push((name, at, reach));
            continue;
        }
        // One room per outline: a second label in the same room is its number or a note.
        // (The same loop traced from another seed, or again from round the furniture its name is
        // on, may start at another corner.)
        let b = cadaddy_geom::Bounds2::from_points(poly.iter().copied());
        // A sheet's border or a view's frame is no room, whichever label sits in it (a
        // schedule's header, a note's line): every room is drawn inside the area it is read in.
        if regions.into_iter().flatten().any(|r| frames_area(&b, r)) {
            frames += 1;
            continue;
        }
        let tol = SAME_OUTLINE_SHARE * (b.width() + b.height());
        if let Some(j) = out.iter().zip(&out_probed).position(|(q, q_probed)| {
            let qb = cadaddy_geom::Bounds2::from_points(q.outline.iter().copied());
            same_loop(&q.outline, &poly)
                || ((probed || *q_probed)
                    && (q.area - area).abs() <= SAME_OUTLINE_SHARE * area
                    && qb.min.dist(b.min) <= tol
                    && qb.max.dist(b.max) <= tol)
        }) {
            if shared.len() < MAX_SHARED_LOOPS && out.get(j).is_some_and(|q| q.label != h) {
                shared.push((j, (h, name, at, height, tag)));
            }
            continue;
        }
        // Read sheet by sheet, a schedule's or legend's cells trace too: no room is narrower.
        if regions.is_some() && b.width().min(b.height()) < MIN_ROOM_WIDTH_IN * k {
            continue;
        }
        let perimeter: f64 = poly.iter().zip(poly.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum();
        // The room number: the one printed with the name in the plan's tag style; the one in the
        // name's tag block, else a number inside the outline of
        // the name's size, nearest the name (an OCR copy's or a note's digits inside the room are
        // another size); else the tag's own number just under or beside the name (on a bed's
        // linework that cuts into the traced outline); else the tag nearest the name
        // ([`number_from_nearest_tag`]); else one of any size inside.
        let inside_numbers = |sized: bool| {
            numbers
                .iter()
                .filter(|(nh, _, q, qh, _)| {
                    cadaddy_geom::point_in_polygon(&poly, *q)
                        && (!sized || *nh == h || (*qh >= TAG_SIZE_BAND.0 * height && *qh <= TAG_SIZE_BAND.1 * height))
                })
                .min_by(|a, b| u8::from(a.0 != h).cmp(&u8::from(b.0 != h)).then(a.2.dist(at).total_cmp(&b.2.dist(at))).then_with(|| a.1.cmp(&b.1)))
                .map(|(_, t, _, _, _)| t.clone())
        };
        let beside = || {
            numbers
                .iter()
                .filter(|(_, _, q, _, _)| q.dist(at) <= TAG_NUMBER_REACH * th)
                .min_by(|a, b| u8::from(a.0 != h).cmp(&u8::from(b.0 != h)).then(a.2.dist(at).total_cmp(&b.2.dist(at))).then_with(|| a.1.cmp(&b.1)))
                .map(|(_, t, _, _, _)| t.clone())
        };
        // (A plan whose tags print their name with their number, its tag style read: the number
        // printed with the name first, wherever the outline traced, Q6899.)
        let own = || {
            tag_style.as_ref()?;
            let i = tag_number_of(&name, at, height, numbers.iter().map(|(_, t, q, nh, _)| (t.as_str(), *q, *nh)))?;
            numbers.get(i).map(|n| n.1.clone())
        };
        let number = own().or_else(|| inside_numbers(true)).or_else(beside);
        // A plan that names its rooms with no numbers: an equipment mark under a name (`COOLER`
        // over `EQ15`) numbers no room (rule data `rooms.equipment_number_prefixes`).
        let number = number.filter(|n| rule != NameRule::Unnumbered || !equipment_mark_number(n));
        // A name with no room word whose room holds no number of its size: a callout or a
        // note's words (`FLOOR SINK`), no room (Q6324).
        if number.as_deref().is_none_or(equipment_mark_number) && needs_number.contains(&h) {
            candidates.kept = candidates.kept.saturating_sub(1);
            candidates.drop("no_room_word_or_number", &name);
            continue;
        }
        if number.is_none()
            && let Some(any) = inside_numbers(false)
        {
            any_size.push((out.len(), any));
        }
        let share = area / sheet;
        let confidence = (0.5 + 0.2 * f64::from(u8::from(number.is_some())) + if share < 0.5 { 0.3 } else { 0.0 }
            - if poly.len() > 200 { 0.1 } else { 0.0 })
        .clamp(0.0, 1.0);
        out.push(FoundRoom { name, number, at, label: h, text_height: height, outline: poly, area, perimeter, confidence, outline_basis: None });
        out_probed.push(probed);
    }
    let taken = number_from_nearest_tag(&mut out, &numbers, regions);
    for (i, t) in any_size {
        if let Some(r) = out.get_mut(i).filter(|r| r.number.is_none()) {
            r.number = Some(t);
        }
    }
    // A plan that names its rooms with no numbers: an equipment mark in a room, however it was
    // taken (the tag nearest, any size), numbers no room either.
    if rule == NameRule::Unnumbered {
        for r in out.iter_mut().filter(|r| r.number.as_deref().is_some_and(equipment_mark_number)) {
            r.number = None;
        }
    }
    if !shared.is_empty() {
        let cut = split_shared_outlines(plan, &mut out, &shared, &numbers, k);
        if cut > 0 {
            crate::cmd::guided::progress_line(&format!(
                "  room trace: {cut} loop(s) holding two rooms' tags (each its own number) cut along the wall between them"
            ));
        }
    }
    let (made, shared) = outline_cache.as_ref().map_or((0, 0), crate::cmd::hatch::Outlines::searches_made);
    phase(&format!(
        "tracing {} rooms ({taken} numbered from the tag nearest the name, {frames} sheet borders or view frames left out; {made} window searches, {shared} shared)",
        out.len()
    ));
    if !beyond_reach.is_empty() {
        let shown: Vec<&str> = beyond_reach.iter().take(5).map(|(n, ..)| n.as_str()).collect();
        let most = beyond_reach.iter().map(|(.., r)| *r).fold(0.0, f64::max) / (12.0 * k);
        crate::cmd::guided::progress_line(&format!(
            "  room trace: {} names closed no room within their reach (up to {most:.0} ft each way), not searched farther: {}{}",
            beyond_reach.len(),
            shown.join(", "),
            if beyond_reach.len() > shown.len() { ", ..." } else { "" }
        ));
    }
    let untraced = if tag_style.is_some() { untraced_tags(&out, &numbers, &name_labels, &all, in_regions) } else { Vec::new() };
    let trace = RoomTrace { rooms: out, beyond_reach, candidates, untraced };
    let space = s.space();
    if let Ok(st) = s.state_mut() {
        st.room_trace.put_inputs(space, regions, inputs, std::sync::Arc::new(trace.clone()));
    }
    Ok(trace)
}

/// Names found in a loop another room took, looked at to cut it apart (a hostile plan's are
/// capped).
const MAX_SHARED_LOOPS: usize = 2_000;
/// A wall between two rooms' tags runs square to the line joining them: within this, degrees.
const SPLIT_WALL_TURN_DEG: f64 = 12.0;
/// A wall line is taken only between the tags: from this share of the way from one to the other.
const SPLIT_WALL_BETWEEN: (f64, f64) = (0.1, 0.9);
/// A wall line drawn along at least this share of the loop's depth across the tags' line (its
/// faces' pieces either side of a door counted together).
const SPLIT_WALL_SHARE: f64 = 0.35;
/// A wall's two faces are at most this apart, inches: the cut is down its middle.
const SPLIT_WALL_THICK_IN: f64 = 14.0;
/// Pieces of a wall's face shorter than this, inches, are hatching or ticks, no face.
const SPLIT_FACE_MIN_IN: f64 = 6.0;

/// The part of `poly` on the side of the line through `o` that `side` points to (the polygon
/// clipped by the half-plane: a concave loop may come back in pieces joined along the line, which
/// add up to its area there).
fn half_plane(poly: &[Vec2], o: Vec2, side: Vec2) -> Vec<Vec2> {
    let f = |p: Vec2| (p - o).dot(side);
    let mut out = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let (Some(&a), Some(&b)) = (poly.get(i), poly.get((i + 1) % n)) else { continue };
        let (fa, fb) = (f(a), f(b));
        if fa >= 0.0 {
            out.push(a);
        }
        if (fa >= 0.0) != (fb >= 0.0) && (fa - fb).abs() > 1e-12 {
            out.push(a + (b - a) * (fa / (fa - fb)));
        }
    }
    out
}

/// Where the wall between two tags (their middles `a`, `b`) runs across `poly`, the loop both
/// were traced in: the plan's line square to `a`→`b` between them drawn along most of the loop's
/// depth (a face's pieces each side of a door together; both faces of a wall: down its middle).
/// As how far from `a` along `a`→`b`, and whether a drawn line gave it (else midway).
fn wall_between(segs: &[Seg], poly: &[Vec2], a: Vec2, b: Vec2, k: f64) -> (f64, bool) {
    let gap = a.dist(b);
    let u = (b - a) * (1.0 / gap.max(1e-12));
    let across = Vec2::new(-u.y, u.x);
    let (lo, hi) = poly.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
        let t = (*p - a).dot(across);
        (lo.min(t), hi.max(t))
    });
    let depth = hi - lo;
    let bounds = cadaddy_geom::Bounds2::from_points(poly.iter().copied());
    let margin = SPLIT_WALL_THICK_IN * k;
    let near = |p: Vec2| p.x >= bounds.min.x - margin && p.x <= bounds.max.x + margin && p.y >= bounds.min.y - margin && p.y <= bounds.max.y + margin;
    let sin_turn = SPLIT_WALL_TURN_DEG.to_radians().sin();
    // How much face is drawn at each offset from `a` (inch by inch).
    let step = k.max(1e-9);
    let mut drawn: std::collections::BTreeMap<i64, f64> = std::collections::BTreeMap::new();
    for sg in segs {
        let d = sg.b - sg.a;
        let len = d.len();
        if len < SPLIT_FACE_MIN_IN * k || !near(sg.a) || !near(sg.b) || d.dot(u).abs() > sin_turn * len {
            continue;
        }
        let t = ((sg.a + sg.b) * 0.5 - a).dot(u);
        if !(t > SPLIT_WALL_BETWEEN.0 * gap && t < SPLIT_WALL_BETWEEN.1 * gap) {
            continue;
        }
        // Only what runs across the loop's depth.
        let (ta, tb) = ((sg.a - a).dot(across), (sg.b - a).dot(across));
        let along = (ta.max(tb).min(hi) - ta.min(tb).max(lo)).max(0.0);
        let key = (t / step).round();
        if along > 0.0 && key.is_finite() && key.abs() < 1e12 {
            *drawn.entry(key as i64).or_default() += along;
        }
    }
    // Each offset with its neighbours an inch either side (a face drawn a hair off square).
    let total = |key: i64| (key - 1..=key + 1).filter_map(|q| drawn.get(&q)).sum::<f64>();
    let best = drawn.keys().map(|&q| (q, total(q))).max_by(|x, y| x.1.total_cmp(&y.1).then(y.0.cmp(&x.0)));
    let Some((face, len)) = best.filter(|(_, len)| depth.is_finite() && depth > 0.0 && *len >= SPLIT_WALL_SHARE * depth) else {
        return (gap / 2.0, false);
    };
    // Its other face, a wall's thickness off (strong as a face): the cut down the middle.
    let other = drawn
        .keys()
        .filter(|&&q| (q - face).abs() > 2 && ((q - face).abs() as f64) * step <= SPLIT_WALL_THICK_IN * k)
        .map(|&q| (q, total(q)))
        .filter(|(_, l)| *l >= 0.5 * len)
        .max_by(|x, y| x.1.total_cmp(&y.1));
    let at = match other {
        Some((q, _)) => (face + q) as f64 / 2.0 * step,
        None => face as f64 * step,
    };
    (at, true)
}

/// Rooms' tags traced in one loop (`shared`: a name whose loop room `j` took, with its label),
/// each with a room number of its own: two rooms whose shared wall the trace went through (a door
/// between connecting rooms, a gap in the wall's linework). The loop is cut along that wall (the
/// plan's line square to the tags between them; none drawn: midway) and each tag takes its side,
/// its number the tag size's nearest it there; the cut is said on both (`outline_basis`). Two
/// names with one number (a name and its qualifier, a unit type over a room name) are one room,
/// and a number another room has is that room's tag printed again. How many loops were cut.
fn split_shared_outlines(plan: &Session, out: &mut Vec<FoundRoom>, shared: &[(usize, Label)], numbers: &[Label], k: f64) -> usize {
    let mut segs: Option<Vec<Seg>> = None;
    let mut cut = 0usize;
    let middle = |at: Vec2, name: &str, h: f64| {
        let th = if h.is_finite() && h > 0.0 { h } else { 6.0 * k };
        at + Vec2::new(name.chars().count() as f64 * th * LABEL_CHAR_WIDTH / 2.0, th / 2.0)
    };
    for (j, (h, name, at, height, _)) in shared {
        if out.len() >= MAX_ROOMS_ALL_REGIONS {
            break;
        }
        // The loop now holding the tag (an earlier cut may have given it to another room).
        let Some(j) = out.iter().position(|r| r.label != *h && cadaddy_geom::point_in_polygon(&r.outline, *at)).or_else(|| out.get(*j).map(|_| *j))
        else {
            continue;
        };
        let Some(room) = out.get(j) else { continue };
        let poly = room.outline.clone();
        // The room numbers in it printed at both tags' size.
        let sized = |qh: f64| [room.text_height, *height].iter().all(|th| qh >= TAG_SIZE_BAND.0 * th && qh <= TAG_SIZE_BAND.1 * th);
        // In the loop, or printed with either name (a number over a tub the outline goes round).
        let printed_with = |q: Vec2| q.dist(room.at) <= TAG_NUMBER_REACH * room.text_height || q.dist(*at) <= TAG_NUMBER_REACH * *height;
        let mut inside: Vec<(String, Vec2)> = Vec::new();
        for (_, t, q, _, _) in numbers.iter().filter(|(_, _, q, qh, _)| sized(*qh) && (cadaddy_geom::point_in_polygon(&poly, *q) || printed_with(*q)))
        {
            let t = t.trim().to_string();
            if !inside.iter().any(|(x, _)| *x == t) {
                inside.push((t, *q));
            }
        }
        if inside.len() < 2 {
            continue;
        }
        // Each tag its own number: the pair of numbers nearest the two names together.
        let (ma, mb) = (middle(room.at, &room.name, room.text_height), middle(*at, name, *height));
        let mut pair: Option<(f64, usize, usize)> = None;
        for (x, (_, qa)) in inside.iter().enumerate() {
            for (y, (_, qb)) in inside.iter().enumerate() {
                let d = qa.dist(ma) + qb.dist(mb);
                if x != y && pair.is_none_or(|p| d < p.0) {
                    pair = Some((d, x, y));
                }
            }
        }
        let Some((_, x, y)) = pair else { continue };
        let (Some((na, qa)), Some((nb, qb))) = (inside.get(x).cloned(), inside.get(y).cloned()) else { continue };
        // A number another room traced elsewhere has is that room's tag printed again (a
        // corridor's, lettered along it, whose loop leaks through a door): no second room here.
        let elsewhere =
            |n: &str| out.iter().enumerate().any(|(o, r)| o != j && r.number.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case(n)));
        if elsewhere(&na) || elsewhere(&nb) {
            continue;
        }
        // Each tag's middle: between its name and its number.
        let (ca, cb) = ((ma + qa) * 0.5, (mb + qb) * 0.5);
        let gap = ca.dist(cb);
        if !(gap.is_finite() && gap > MIN_ROOM_WIDTH_IN * k) {
            continue;
        }
        let segs = segs.get_or_insert_with(|| plan.doc().map(|d| segments(&crate::cmd::bspec::plan_objects(d))).unwrap_or_default());
        let (t, drawn) = wall_between(segs, &poly, ca, cb, k);
        let u = (cb - ca) * (1.0 / gap);
        let o = ca + u * t;
        let (pa, pb) = (half_plane(&poly, o, u * -1.0), half_plane(&poly, o, u));
        let area = |p: &[Vec2]| cadaddy_geom::shoelace(p).abs();
        let least = 16.0 * 144.0 * k * k;
        if pa.len() < 3 || pb.len() < 3 || area(&pa) < least || area(&pb) < least {
            continue;
        }
        let holds = |p: &[Vec2], c: Vec2, m: Vec2| cadaddy_geom::point_in_polygon(p, c) || cadaddy_geom::point_in_polygon(p, m);
        if !holds(&pa, ca, ma) || !holds(&pb, cb, mb) {
            continue;
        }
        let how = if drawn { "along the wall drawn between their tags" } else { "midway between their tags (no wall line drawn between them)" };
        let perimeter = |p: &[Vec2]| p.iter().zip(p.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum::<f64>();
        let basis = |other: &str| format!("traced in one loop with room {other}'s tag (each its own number): cut {how}");
        let new = FoundRoom {
            name: name.clone(),
            number: Some(nb.clone()),
            at: *at,
            label: *h,
            text_height: *height,
            area: area(&pb),
            perimeter: perimeter(&pb),
            outline: pb,
            confidence: if drawn { 0.7 } else { 0.5 },
            outline_basis: Some(basis(&na)),
        };
        if let Some(r) = out.get_mut(j) {
            r.area = area(&pa);
            r.perimeter = perimeter(&pa);
            r.outline = pa;
            r.number = Some(na);
            r.outline_basis = Some(basis(&nb));
        }
        out.push(new);
        cut += 1;
    }
    cut
}

/// Each room traced without a number takes the number tag nearest its name that no room has (in
/// its sheet region) and that lies in no other room, within [`NUMBER_REACH_HEIGHTS`] of the
/// name's height: a tag printed on the room's furniture or in a notch of its outline. Nearest
/// pairs first, so two rooms never share a tag. Returns how many took one.
fn number_from_nearest_tag(rooms: &mut [FoundRoom], numbers: &[Label], regions: Option<&[[f64; 4]]>) -> usize {
    let region_of = |p: Vec2| {
        regions
            .and_then(|rs| rs.iter().position(|r| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3])))
    };
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, r) in rooms.iter().enumerate().filter(|(_, r)| r.number.is_none()) {
        let reach = NUMBER_REACH_HEIGHTS * r.text_height;
        if !(reach.is_finite() && reach > 0.0) {
            continue;
        }
        let region = region_of(r.at);
        for (j, (_, t, q, qh, _)) in numbers.iter().enumerate() {
            // A tag prints its number at its name's size (a note's, a dimension's or an OCR
            // copy's digits are another size).
            let same_size = *qh >= TAG_SIZE_BAND.0 * r.text_height && *qh <= TAG_SIZE_BAND.1 * r.text_height;
            if !same_size || q.dist(r.at) > reach || region_of(*q) != region {
                continue;
            }
            // Another room's: its number already, or inside its outline.
            let held = rooms.iter().enumerate().any(|(o, x)| {
                o != i
                    && ((x.number.as_deref().map(str::trim) == Some(t.trim()) && region_of(x.at) == region)
                        || cadaddy_geom::point_in_polygon(&x.outline, *q))
            });
            if !held {
                pairs.push((q.dist(r.at), i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut taken = 0;
    for (_, i, j) in pairs {
        let Some(t) = numbers.get(j).map(|n| n.1.trim().to_string()) else { continue };
        let Some(region) = rooms.get(i).filter(|r| r.number.is_none()).map(|r| region_of(r.at)) else { continue };
        // A number one room took (the same tag, or its copy on the sheet) no other takes.
        if rooms.iter().any(|x| x.number.as_deref() == Some(t.as_str()) && region_of(x.at) == region) {
            continue;
        }
        if let Some(r) = rooms.get_mut(i) {
            r.number = Some(t);
            r.confidence = (r.confidence + 0.1).min(1.0);
            taken += 1;
        }
    }
    taken
}

pub(super) fn run_rooms(s: &mut Session, p: &Value) -> Result<Value> {
    let with_outline = bool_or(p, "outline", true);
    let trace = room_trace_in(s, None)?;
    let items: Vec<Value> = trace
        .rooms
        .iter()
        .map(|r| {
            let mut v = json!({
                "name": r.name, "number": r.number, "at": pt(r.at), "area": round(r.area), "perimeter": round(r.perimeter),
                "label": r.label.hex(), "textHeight": round(r.text_height), key::CONFIDENCE: round(r.confidence),
            });
            if with_outline {
                let step = (r.outline.len() / 64).max(1);
                v["outline"] = json!(r.outline.iter().step_by(step).map(|q| pt(*q)).collect::<Vec<_>>());
            }
            v
        })
        .collect();
    let mut out = page(items, p);
    if !trace.beyond_reach.is_empty() {
        out["beyondReach"] = beyond_reach_json(&trace.beyond_reach, units_per_inch(s.doc()?));
    }
    Ok(out)
}

/// The names a room trace stopped at its reach for ([`RoomTrace::beyond_reach`]): name, where,
/// and the reach in feet. At most [`BEYOND_REACH_LISTED`].
pub(crate) fn beyond_reach_json(beyond: &[(String, Vec2, f64)], k: f64) -> Value {
    let ft = 12.0 * k;
    json!(beyond.iter().take(BEYOND_REACH_LISTED).map(|(n, at, r)| json!({"name": n, "at": pt(*at), "reachFt": round(*r / ft)})).collect::<Vec<_>>())
}

/// Names listed at most in an answer's `beyondReach`.
const BEYOND_REACH_LISTED: usize = 200;

#[cfg(test)]
mod tests {
    /// A quarter circle about `c` of radius `r` from `a0` degrees, flattened to 8 chords.
    fn quarter(c: (f64, f64), r: f64, a0: f64) -> Vec<Vec2> {
        (0..=8).map(|i| (a0 + f64::from(i) * 90.0 / 8.0).to_radians()).map(|a| Vec2::new(c.0 + r * a.cos(), c.1 + r * a.sin())).collect()
    }

    #[test]
    fn a_swing_joined_to_its_leaf_and_jamb_is_still_read() {
        // Alone: the whole run.
        let alone = quarter((0.0, 0.0), 36.0, 0.0);
        let runs = flat_swings(&alone);
        assert_eq!(runs.len(), 1, "{runs:?}");
        // As a print joins it: the leaf from the hinge, the arc, then on down the jamb's face.
        let mut joined = vec![Vec2::new(0.0, 0.0)];
        joined.extend(quarter((0.0, 0.0), 36.0, 0.0));
        joined.push(Vec2::new(0.0, 60.0));
        assert!(flat_arc(&joined).is_none(), "the whole run is no arc");
        let runs = flat_swings(&joined);
        assert_eq!(runs.len(), 1, "{runs:?}");
        let (c, r, deg, _) = runs[0];
        assert!(c.dist(Vec2::new(0.0, 0.0)) < 0.5 && (r - 36.0).abs() < 0.5 && (deg - 90.0).abs() < 1.0, "{runs:?}");
        // A double door's two swings meeting in the middle, leaf to leaf, in one polyline.
        let mut pair = vec![Vec2::new(0.0, 0.0)];
        pair.extend(quarter((0.0, 0.0), 36.0, 0.0));
        pair.extend(quarter((0.0, 72.0), 36.0, 270.0).into_iter().skip(1));
        pair.push(Vec2::new(0.0, 72.0));
        let runs = flat_swings(&pair);
        assert_eq!(runs.len(), 2, "{runs:?}");
        // A straight line running on from the arc at a tangent is trimmed off.
        let mut tangent = quarter((0.0, 0.0), 36.0, 0.0);
        tangent.push(Vec2::new(-30.0, 36.0));
        tangent.insert(0, Vec2::new(36.0, -40.0));
        let runs = flat_swings(&tangent);
        assert_eq!(runs.len(), 1, "{runs:?}");
    }

    /// Q6276: a pair held in a closed-off outline with a fixture's mark inside (a basin's rim,
    /// lettering) is dropped whatever it joins; a fill inside is no fixture's (a wall's poché), and
    /// an empty outline holds nothing.
    #[test]
    fn a_pair_round_a_basin_is_a_fixture_but_round_a_fill_is_not() {
        let seg = |a: (f64, f64), b: (f64, f64)| Seg {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            layer: "A-WALL".into(),
            outline_width: f64::INFINITY,
            unit_run: false,
            weight: 0,
        };
        // A 48" x 20" vanity's outline.
        let segs = vec![seg((0.0, 0.0), (48.0, 0.0)), seg((48.0, 0.0), (48.0, 20.0)), seg((48.0, 20.0), (0.0, 20.0)), seg((0.0, 20.0), (0.0, 0.0))];
        let lim = Limits { min_thick: 2.5, max_thick: 20.0, min_len: 12.0 };
        let found = pairs(&Drawing::default(), &segs, &lim);
        assert_eq!(found.len(), 1, "the vanity's long sides pair up");
        let mark = |lo: (f64, f64), hi: (f64, f64), fill: bool| Mark { lo: Vec2::new(lo.0, lo.1), hi: Vec2::new(hi.0, hi.1), fill };
        let left = |marks: &[Mark]| {
            let mut f = pairs(&Drawing::default(), &segs, &lim);
            drop_held_symbols(&segs, &mut f, marks, 1.0);
            f.len()
        };
        assert_eq!(left(&[mark((16.0, 4.0), (32.0, 14.0), false)]), 0, "round a basin");
        assert_eq!(left(&[mark((24.0, 10.0), (24.0, 10.0), false)]), 0, "round lettering");
        assert_eq!(left(&[mark((0.0, 0.0), (48.0, 20.0), true)]), 1, "filled: a wall's poché");
        assert_eq!(left(&[]), 1, "nothing in it");
        assert_eq!(left(&[mark((60.0, 4.0), (70.0, 14.0), false)]), 1, "a basin beside it");
        assert_eq!(left(&[mark((f64::NAN, 4.0), (32.0, f64::INFINITY), false)]), 1, "hostile numbers");
    }

    /// Q6487: a door swing printed dashed arrives dash by dash (each a short line): the dashes
    /// chain into one run and the swing is read, its door found; hatching (short lines side by
    /// side), a dashed straight line and hostile numbers make no swing.
    #[test]
    fn a_dashed_swing_printed_dash_by_dash_is_read() {
        use cadaddy_doc::{Line, Space};
        use cadaddy_geom::Vec3;
        let mut d = Drawing::default();
        let add = |d: &mut Drawing, a: Vec2, b: Vec2, layer: &str| {
            let common = Common { layer: layer.into(), ..Common::default() };
            assert!(d.add(&Space::Model, common, EntityKind::Line(Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) })).is_ok());
        };
        // A 36" swing about the hinge at the origin in ten dashes of 5°, 4° gaps, the last one
        // ending on its leaf.
        for i in 0..10 {
            let (a0, a1) = (4.0 + f64::from(i) * 9.0, 9.0 + f64::from(i) * 9.0);
            let p = |deg: f64| Vec2::new(36.0 * deg.to_radians().cos(), 36.0 * deg.to_radians().sin());
            add(&mut d, p(a0), p(a1), "GEOM");
        }
        add(&mut d, Vec2::new(0.0, 0.0), Vec2::new(0.0, 36.0), "GEOM");
        // Hatching: short lines side by side; a dashed straight line.
        for i in 0..12 {
            let x = 100.0 + f64::from(i) * 3.0;
            add(&mut d, Vec2::new(x, 0.0), Vec2::new(x + 2.0, 2.0), "GEOM");
            add(&mut d, Vec2::new(200.0 + f64::from(i) * 6.0, 50.0), Vec2::new(204.0 + f64::from(i) * 6.0, 50.0), "GEOM");
        }
        // Hostile numbers among them.
        add(&mut d, Vec2::new(f64::NAN, 0.0), Vec2::new(1.0, f64::INFINITY), "GEOM");
        let ents: Vec<&std::sync::Arc<Entity>> = d.model.iter().collect();
        let runs = dash_runs(&ents, 1.0);
        let arcs: Vec<_> = runs.iter().flat_map(|(_, _, pts)| flat_swings(pts)).collect();
        assert_eq!(arcs.len(), 1, "{runs:?}");
        let (c, r, deg, _) = arcs[0];
        assert!(c.dist(Vec2::new(0.0, 0.0)) < 1.0 && (r - 36.0).abs() < 1.0 && (80.0..=90.0).contains(&deg), "{arcs:?}");
        let segs = segments(&ents);
        let doors: Vec<_> = openings(&d, &ents, &segs, 1.0).into_iter().filter(|o| o.kind == "door").collect();
        assert_eq!(doors.len(), 1);
        assert!(doors[0].leaf && (doors[0].width - 36.0).abs() < 1.0);
        // A hostile scale reads nothing.
        assert!(dash_runs(&ents, f64::NAN).is_empty());
    }

    #[test]
    fn corners_and_hostile_points_read_no_swing() {
        // A room outline, a zigzag (furniture hatching), points with no length, NaNs.
        let outline = [(0.0, 0.0), (100.0, 0.0), (100.0, 80.0), (0.0, 80.0), (0.0, 10.0)];
        let zig: Vec<(f64, f64)> = (0..40).map(|i| (f64::from(i) * 3.0, if i % 2 == 0 { 0.0 } else { 3.0 })).collect();
        let same = [(5.0, 5.0); 12];
        let nan = [(f64::NAN, 0.0), (1.0, f64::INFINITY), (2.0, 2.0), (3.0, 1.0), (4.0, 0.0)];
        for pts in [outline.to_vec(), zig, same.to_vec(), nan.to_vec(), Vec::new(), vec![(1.0, 1.0)]] {
            let pts: Vec<Vec2> = pts.into_iter().map(|(x, y)| Vec2::new(x, y)).collect();
            assert!(flat_swings(&pts).is_empty(), "{pts:?}");
        }
    }

    #[test]
    fn a_rooms_printed_area_is_never_its_name() {
        for t in ["105 SF", "1,960 S.F.", "12 SQ FT", "11 m2", "58 sf"] {
            assert!(area_figure(t), "{t}");
            assert_eq!(room_name_score(t), 0, "{t}");
        }
        for t in ["BAKING", "SF OFFICE", "105", "ROOM 105"] {
            assert!(!area_figure(t), "{t}");
            assert_eq!(area_figure_sf(t), None, "{t}");
        }
        // What each says, in square feet (Q6708).
        for (t, sf) in [("105 SF", 105.0), ("1,960 S.F.", 1960.0), ("12 SQ FT", 12.0), ("58 sf", 58.0), ("1,234.5 SF", 1234.5)] {
            assert_eq!(area_figure_sf(t), Some(sf), "{t}");
        }
        assert!(area_figure_sf("11 m2").is_some_and(|v| (v - 118.4).abs() < 0.1));
    }

    use super::*;

    fn seg(a: (f64, f64), b: (f64, f64), w: f64) -> Seg {
        Seg { a: Vec2::new(a.0, a.1), b: Vec2::new(b.0, b.1), layer: "A-WALL".into(), outline_width: w, unit_run: false, weight: 0 }
    }

    fn rect_sides(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Seg> {
        let r = [Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let w = outline_width(&r);
        (0..4).map(|i| (r[i], r[(i + 1) % 4])).map(|(a, b)| seg((a.x, a.y), (b.x, b.y), w)).collect()
    }

    /// Inches: the wall limits the plan reader uses (2½"-20" thick, 12" long).
    fn wall_limits() -> Limits {
        Limits { min_thick: 2.5, max_thick: 20.0, min_len: 12.0 }
    }

    /// Q6659: a room 14'-6" × 23'-6" (its outline closed) with a 2' ceiling grid ending on its
    /// outline (15" borders across, 21" along), a light fixture's closed outline and a diffuser's
    /// slot lines in it, and a column grid line through it out to its bubble.
    #[test]
    fn a_ceiling_grid_is_no_wall_face() {
        let mut segs = rect_sides(0.0, 0.0, 174.0, 282.0);
        let verticals: Vec<f64> = (0..7).map(|i| 15.0 + 24.0 * f64::from(i)).collect();
        let across: Vec<f64> = (0..11).map(|i| 21.0 + 24.0 * f64::from(i)).collect();
        segs.extend(verticals.iter().map(|&x| seg((x, 0.0), (x, 282.0), f64::INFINITY)));
        // One drawn right to left, one drawn twice.
        segs.extend(
            across.iter().map(|&y| if y == 45.0 { seg((174.0, y), (0.0, y), f64::INFINITY) } else { seg((0.0, y), (174.0, y), f64::INFINITY) }),
        );
        segs.push(seg((0.0, 93.0), (174.0, 93.0), f64::INFINITY));
        segs.extend(rect_sides(39.0, 117.0, 63.0, 141.0));
        segs.extend([123.0, 129.0, 135.0].map(|y| seg((87.0, y), (111.0, y), f64::INFINITY)));
        segs.push(seg((150.0, -120.0), (150.0, 400.0), f64::INFINITY));
        let n = segs.len();
        assert_eq!(drop_grid_lines(&mut segs, &wall_limits(), 1.0), 19);
        assert_eq!(segs.len(), n - 19);
        // The room's outline, the fixture, the slots and the column grid line stay.
        assert_eq!(segs.iter().filter(|s| s.outline_width.is_finite()).count(), 8);
        assert_eq!(segs.iter().filter(|s| s.a.x == 87.0).count(), 3);
        assert!(segs.iter().any(|s| s.a.x == 150.0 && s.b.y == 400.0));
        assert!(segs.iter().all(|s| !verticals.contains(&s.a.x) || s.a.y != 0.0 || s.b.y != 282.0));
        // No units, or no wall limits: nothing taken.
        let mut again = rect_sides(0.0, 0.0, 174.0, 282.0);
        again.extend(verticals.iter().map(|&x| seg((x, 0.0), (x, 282.0), f64::INFINITY)));
        let m = again.len();
        assert_eq!(drop_grid_lines(&mut again, &wall_limits(), 0.0), 0);
        assert_eq!(drop_grid_lines(&mut again, &wall_limits(), f64::NAN), 0);
        assert_eq!(drop_grid_lines(&mut again, &Limits { min_thick: 2.5, max_thick: f64::NAN, min_len: 12.0 }, 1.0), 0);
        assert_eq!(again.len(), m);
    }

    /// Q6659: walls in a row are no grid: a row of closets (4" walls 30" apart: each wall's two
    /// faces), walls whose faces differ in length (one face stops at the corner, the other runs
    /// past it: the even row of long faces has the short ones between them), and a room's wall
    /// faces drawn as lines where its grid lands on them 2' from the last grid line (each face's
    /// other face just outside it).
    /// Q6667: lines shorter than any pair's least overlap (a print's hatching, text strokes,
    /// symbol ticks) change nothing: the same walls and squat pairs, faces and all, with or
    /// without 6,000 half-inch lines among the faces; a squat pair exactly the least long stays.
    #[test]
    fn lines_too_short_to_pair_change_no_pairs() {
        // Inches: a 20' x 12' room's 6" walls, a 4" partition, a jamb's faces 3" long, and two
        // faces exactly 1" long 4" apart (the least a squat pair overlaps).
        let mut faces = rect_sides(0.0, 0.0, 240.0, 144.0);
        faces.extend(rect_sides(6.0, 6.0, 234.0, 138.0));
        faces.extend([
            seg((118.0, 6.0), (118.0, 138.0), f64::INFINITY),
            seg((122.0, 6.0), (122.0, 138.0), f64::INFINITY),
            seg((60.0, 40.0), (63.0, 40.0), f64::INFINITY),
            seg((60.0, 44.0), (63.0, 44.0), f64::INFINITY),
            seg((80.0, 60.0), (81.0, 60.0), f64::INFINITY),
            seg((80.0, 64.0), (81.0, 64.0), f64::INFINITY),
        ]);
        // Half-inch lines everywhere, in both directions and on the faces' lines, mixed in.
        let mut mixed: Vec<Seg> = Vec::new();
        let mut at: Vec<usize> = Vec::new();
        for (n, f) in faces.iter().enumerate() {
            for i in 0..500 {
                let (x, y) = (f64::from(i % 50) * 4.7 + n as f64, f64::from(i / 50) * 13.1 + 0.5);
                mixed.push(if i % 2 == 0 { seg((x, y), (x + 0.5, y), f64::INFINITY) } else { seg((x, y), (x, y + 0.5), f64::INFINITY) });
            }
            at.push(mixed.len());
            mixed.push(f.clone());
        }
        let lim = wall_limits();
        let key = |p: &Pair, map: &dyn Fn(usize) -> usize| {
            let r = |v: f64| (v * 1e6).round() as i64;
            (map(p.faces[0]), map(p.faces[1]), r(p.c0.x), r(p.c0.y), r(p.c1.x), r(p.c1.y), r(p.thickness), r(p.length))
        };
        let (walls, squat) = pairs_and_squat(&faces, &lim, Some(1.0));
        let (mwalls, msquat) = pairs_and_squat(&mixed, &lim, Some(1.0));
        let own = |i: usize| i;
        let back = |i: usize| at.iter().position(|&j| j == i).unwrap_or(usize::MAX);
        assert!(walls.len() >= 5 && squat.len() >= 2, "{} walls, {} squat", walls.len(), squat.len());
        assert!(squat.iter().any(|p| (p.length - 1.0).abs() < 1e-9), "the 1\" pair");
        let ks = |ps: &[Pair], m: &dyn Fn(usize) -> usize| ps.iter().map(|p| key(p, m)).collect::<Vec<_>>();
        assert_eq!(ks(&walls, &own), ks(&mwalls, &back));
        assert_eq!(ks(&squat, &own), ks(&msquat, &back));
        // Walls only (no squat pairs): a wall's 12" is the least.
        assert_eq!(ks(&pairs_and_squat(&faces, &lim, None).0, &own), ks(&pairs_and_squat(&mixed, &lim, None).0, &back));
    }

    #[test]
    fn walls_in_a_row_are_no_grid() {
        let mut closets: Vec<Seg> = Vec::new();
        for i in 0..6 {
            let x = 34.0 * f64::from(i);
            closets.extend([seg((x, 0.0), (x, 120.0), f64::INFINITY), seg((x + 4.0, 0.0), (x + 4.0, 120.0), f64::INFINITY)]);
        }
        assert_eq!(drop_grid_lines(&mut closets, &wall_limits(), 1.0), 0);
        let mut faces: Vec<Seg> = Vec::new();
        for i in 0..6 {
            let x = 40.0 * f64::from(i);
            faces.extend([seg((x, 0.0), (x, 240.0), f64::INFINITY), seg((x + 5.0, 4.0), (x + 5.0, 236.0), f64::INFINITY)]);
        }
        assert_eq!(drop_grid_lines(&mut faces, &wall_limits(), 1.0), 0);
        // A 12' room: wall faces at 0 and 144 (their other faces 6" outside), its grid lines
        // 24"-120" between them, all running 0-240: the grid goes, the faces stay.
        let mut room: Vec<Seg> = [-6.0, 0.0, 144.0, 150.0].iter().map(|&x| seg((x, 0.0), (x, 240.0), f64::INFINITY)).collect();
        room.extend((1..6).map(|i| 24.0 * f64::from(i)).map(|x| seg((x, 0.0), (x, 240.0), f64::INFINITY)));
        assert_eq!(drop_grid_lines(&mut room, &wall_limits(), 1.0), 5);
        let mut left: Vec<f64> = room.iter().map(|s| s.a.x).collect();
        left.sort_by(f64::total_cmp);
        assert_eq!(left, vec![-6.0, 0.0, 144.0, 150.0]);
        // Too few lines, or too far apart (parking stripes 9' apart), are no grid either.
        let mut three: Vec<Seg> = (0..3).map(|i| 24.0 * f64::from(i)).map(|x| seg((x, 0.0), (x, 240.0), f64::INFINITY)).collect();
        assert_eq!(drop_grid_lines(&mut three, &wall_limits(), 1.0), 0);
        let mut stripes: Vec<Seg> = (0..8).map(|i| 108.0 * f64::from(i)).map(|x| seg((x, 0.0), (x, 216.0), f64::INFINITY)).collect();
        assert_eq!(drop_grid_lines(&mut stripes, &wall_limits(), 1.0), 0);
    }

    #[test]
    fn a_dashed_line_is_no_wall_face_but_a_wall_broken_by_walls_or_windows_is() {
        // Inches (k = 1). An overhead line across a 40" opening drawn as 18" dashes with 9" gaps.
        let mut segs: Vec<Seg> = (0..5).map(|i| f64::from(i) * 27.0).map(|x| seg((x, 3.3), (x + 18.0, 3.3), f64::INFINITY)).collect();
        // A corridor face broken every 25' by 7" party walls; a facade with 36" windows between
        // 24" piers; a wall face drawn in two pieces.
        segs.extend((0..4).map(|i| f64::from(i) * 307.0).map(|x| seg((x, 100.0), (x + 300.0, 100.0), f64::INFINITY)));
        segs.extend((0..4).map(|i| f64::from(i) * 60.0).map(|x| seg((x, 200.0), (x + 24.0, 200.0), f64::INFINITY)));
        segs.extend([seg((0.0, 300.0), (20.0, 300.0), f64::INFINITY), seg((26.0, 300.0), (46.0, 300.0), f64::INFINITY)]);
        // The dashes drawn right to left, and a vertical dashed line.
        segs.extend((0..4).map(|i| f64::from(i) * 15.0).map(|y| seg((500.0, y + 10.0), (500.0, y), f64::INFINITY)));
        let n = segs.len();
        assert_eq!(drop_dashes(&mut segs, 1.0), 9);
        assert_eq!(segs.len(), n - 9);
        assert!(segs.iter().all(|s| (s.a.y - 3.3).abs() > 1e-9 && s.a.x != 500.0));
        assert_eq!(segs.iter().filter(|s| s.a.y == 100.0).count(), 4);
        assert_eq!(segs.iter().filter(|s| s.a.y == 200.0).count(), 4);
        assert_eq!(segs.iter().filter(|s| s.a.y == 300.0).count(), 2);
        // No units: nothing taken.
        assert_eq!(drop_dashes(&mut segs, 0.0), 0);
    }

    #[test]
    fn a_dash_dot_line_in_pieces_is_no_wall_face() {
        // Inches (k = 1). A callout's dash-dot side: 18" dashes, 2" dots, 4" spaces (4 dashes, 3
        // dots); a dash-dot-dot centre line (24", 2", 2", 3" spaces, 3 repeats and a dash).
        let mut segs = Vec::new();
        let mut x = 0.0;
        for i in 0..7 {
            let len = if i % 2 == 0 { 18.0 } else { 2.0 };
            segs.push(seg((x, 0.0), (x + len, 0.0), f64::INFINITY));
            x += len + 4.0;
        }
        let mut x = 0.0;
        for i in 0..10 {
            let len = if i % 3 == 0 { 24.0 } else { 2.0 };
            segs.push(seg((x, 60.0), (x + len, 60.0), f64::INFINITY));
            x += len + 3.0;
        }
        // Two dashes and a dot are too few to tell; a wall face in two pieces with a post between.
        segs.extend([seg((0.0, 120.0), (18.0, 120.0), f64::INFINITY), seg((22.0, 120.0), (24.0, 120.0), f64::INFINITY)]);
        segs.push(seg((28.0, 120.0), (46.0, 120.0), f64::INFINITY));
        segs.extend([seg((0.0, 180.0), (28.0, 180.0), f64::INFINITY), seg((34.0, 180.0), (62.0, 180.0), f64::INFINITY)]);
        assert_eq!(drop_dashes(&mut segs, 1.0), 17);
        assert!(segs.iter().all(|s| s.a.y >= 120.0), "{segs:?}");
        assert_eq!(segs.len(), 5);
    }

    fn lwpoly(pts: &[(f64, f64, f64)], closed: bool) -> cadaddy_doc::LwPolyline {
        let vertices: Vec<Value> =
            pts.iter().map(|&(x, y, b)| json!({"p": {"x": x, "y": y}, "bulge": b, "start_width": 0.0, "end_width": 0.0})).collect();
        serde_json::from_value(json!({"vertices": vertices, "closed": closed})).unwrap()
    }

    #[test]
    fn rounded_corners_are_arcs_and_faceted_arcs_not_corners_or_jitter() {
        // Inches (k = 1). A callout's corner piece: a dash, a quarter circle in six chords, a dash.
        let mut pts = vec![(-10.0, -12.0, 0.0)];
        pts.extend((0..=6).map(|i| (f64::from(i) * 15.0 + 270.0).to_radians()).map(|a| (12.0 * a.cos(), 12.0 * a.sin(), 0.0)));
        pts.push((12.0, 8.0, 0.0));
        assert!(has_rounded_corner(&lwpoly(&pts, false), 1.0));
        // An arc (a bulge) between two sides.
        assert!(has_rounded_corner(&lwpoly(&[(0.0, 0.0, 0.0), (20.0, 0.0, 0.414), (30.0, 10.0, 0.0), (30.0, 40.0, 0.0)], false), 1.0));
        // A rectangle, an octagon (45° corners), a wall face with a jog, a line drawn with jitter.
        assert!(!has_rounded_corner(&lwpoly(&[(0.0, 0.0, 0.0), (40.0, 0.0, 0.0), (40.0, 6.0, 0.0), (0.0, 6.0, 0.0)], true), 1.0));
        let oct: Vec<(f64, f64, f64)> = (0..8).map(|i| (f64::from(i) * 45.0).to_radians()).map(|a| (10.0 * a.cos(), 10.0 * a.sin(), 0.0)).collect();
        assert!(!has_rounded_corner(&lwpoly(&oct, true), 1.0));
        assert!(!has_rounded_corner(&lwpoly(&[(0.0, 0.0, 0.0), (50.0, 0.0, 0.0), (50.0, 2.0, 0.0), (90.0, 2.0, 0.0)], false), 1.0));
        let jitter: Vec<(f64, f64, f64)> = (0..40).map(|i| (f64::from(i) * 0.1, 0.01 * f64::from(i % 3), 0.0)).collect();
        assert!(!has_rounded_corner(&lwpoly(&jitter, false), 1.0));
        // A circle in chords is all arc.
        let circle: Vec<(f64, f64, f64)> =
            (0..24).map(|i| (f64::from(i) * 15.0).to_radians()).map(|a| (10.0 * a.cos(), 10.0 * a.sin(), 0.0)).collect();
        assert!(has_rounded_corner(&lwpoly(&circle, true), 1.0));
        // No units: nothing to probe.
        let e = std::sync::Arc::new(Entity::new(cadaddy_doc::Handle(1), EntityKind::LwPolyline(lwpoly(&circle, true))));
        assert!(rounded_outlines_alone(&[&e], 0.0, &Limits { min_thick: 2.5, max_thick: 20.0, min_len: 12.0 }).is_empty());
        assert_eq!(rounded_outlines_alone(&[&e], 1.0, &Limits { min_thick: 2.5, max_thick: 20.0, min_len: 12.0 }).len(), 1);
    }

    #[test]
    fn a_wall_drawn_block_by_block_is_one_face_and_no_dashed_line() {
        // Inches (k = 1). Six 15.6" units with 0.4" joints: a masonry wall's face.
        let mut segs: Vec<Seg> = (0..6).map(|i| f64::from(i) * 16.0).map(|x| seg((x, 0.0), (x + 15.6, 0.0), f64::INFINITY)).collect();
        // A real dashed line beside it stays dashes: 18" dashes, 9" spaces.
        segs.extend((0..5).map(|i| f64::from(i) * 27.0).map(|x| seg((x, 50.0), (x + 18.0, 50.0), f64::INFINITY)));
        assert_eq!(drop_dashes(&mut segs, 1.0), 5, "only the dashed line's pieces go");
        assert_eq!(join_unit_runs(&mut segs, 1.0), 5);
        let [one] = segs.as_slice() else { panic!("{}", segs.len()) };
        assert!((one.a.x).abs() < 1e-9 && (one.b.x - 95.6).abs() < 1e-9 && one.a.y == 0.0, "{:?} {:?}", one.a, one.b);
        // Two pieces with a joint are not a run; a door's gap ends a run.
        let mut segs = vec![seg((0.0, 0.0), (15.6, 0.0), f64::INFINITY), seg((16.0, 0.0), (31.6, 0.0), f64::INFINITY)];
        assert_eq!(join_unit_runs(&mut segs, 1.0), 0);
        let mut segs: Vec<Seg> = [0.0, 16.0, 32.0, 84.0, 100.0, 116.0].iter().map(|x| seg((*x, 0.0), (*x + 15.6, 0.0), f64::INFINITY)).collect();
        assert_eq!(join_unit_runs(&mut segs, 1.0), 4);
        assert_eq!(segs.len(), 2, "the opening stays open");
    }

    #[test]
    fn a_storey_of_pieces_lists_only_its_runs_lines() {
        // A run of units, long lines drawn whole (one starting at -0.0, one at 0.0), and a
        // storey's worth of other pieces (each line is looked up among the pieces as drawn, not
        // checked against every one of them).
        let mut segs: Vec<Seg> = (0..6).map(|i| f64::from(i) * 16.0).map(|x| seg((x, 0.0), (x + 15.6, 0.0), f64::INFINITY)).collect();
        segs.push(seg((-0.0, 500.0), (400.0, 500.0), f64::INFINITY));
        for i in 0..200_000 {
            let (x, y) = (f64::from(i % 500) * 7.0 + 1000.0, f64::from(i / 500) * 7.0 + 1000.0);
            segs.push(seg((x, y), (x + 40.0, y + 3.0 + f64::from(i % 7)), f64::INFINITY));
        }
        let mut probe = segs.clone();
        probe.push(seg((0.0, 500.0), (400.0, 500.0), f64::INFINITY));
        let lines = unit_run_lines(&probe, 1.0);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let (a, b) = lines[0];
        assert!(a.x.abs() < 1e-9 && (b.x - 95.6).abs() < 1e-9, "{a:?} {b:?}");
        assert!(unit_run_lines(&segs[6..], 1.0).is_empty());
    }

    #[test]
    fn specks_on_a_block_walls_face_and_cut_blocks_at_its_ends_dont_break_it_into_blocks() {
        // Inches (k = 1). Eight 15.6" units with 0.4" joints from x 8, a cut unit 7.6" before them
        // (x 0–7.6) and one 9.6" after (x 136–145.6): one face from 0 to 145.6.
        let face = |y: f64| -> Vec<Seg> {
            let mut s = vec![seg((0.0, y), (7.6, y), f64::INFINITY), seg((136.0, y), (145.6, y), f64::INFINITY)];
            s.extend((0..8).map(|i| 8.0 + f64::from(i) * 16.0).map(|x| seg((x, y), (x + 15.6, y), f64::INFINITY)));
            s
        };
        // A stippled plan: specks of the block's fill on the face, in each unit and in a joint,
        // drawn either way; and one unit's face drawn twice (an outline and a line over it).
        let mut segs = face(0.0);
        segs.extend((0..8).map(|i| 16.0 + f64::from(i) * 16.0).map(|x| seg((x + 0.08, 0.0), (x, 0.0), f64::INFINITY)));
        segs.push(seg((55.7, 0.0), (55.9, 0.0), f64::INFINITY));
        segs.push(seg((40.0, 0.0), (55.6, 0.0), f64::INFINITY));
        let n = segs.len();
        assert_eq!(join_unit_runs(&mut segs, 1.0), n - 1);
        let [one] = segs.as_slice() else { panic!("{} pieces: {segs:?}", segs.len()) };
        assert!(one.a.x.abs() < 1e-9 && (one.b.x - 145.6).abs() < 1e-9, "{:?} {:?}", one.a, one.b);
        // The same face drawn right to left, in drawing units of ½" (k = 2).
        let mut segs: Vec<Seg> = face(0.0)
            .into_iter()
            .map(|s| Seg { a: Vec2::new(-2.0 * s.b.x, 2.0 * s.b.y), b: Vec2::new(-2.0 * s.a.x, 2.0 * s.a.y), ..s })
            .chain((0..8).map(|i| -2.0 * (12.0 + f64::from(i) * 16.0)).map(|x| seg((x, 0.0), (x + 0.16, 0.0), f64::INFINITY)))
            .collect();
        let n = segs.len();
        assert_eq!(join_unit_runs(&mut segs, 2.0), n - 1);
        // A cut piece shorter than a joint, a speck alone or a piece longer than a unit a joint
        // past a run is no cut unit: the run ends at its last full unit.
        let mut segs = face(0.0);
        segs.push(seg((145.8, 0.0), (146.0, 0.0), f64::INFINITY));
        segs.push(seg((146.4, 0.0), (176.4, 0.0), f64::INFINITY));
        join_unit_runs(&mut segs, 1.0);
        assert!(segs.iter().any(|s| (s.b.x - 145.6).abs() < 1e-9 && s.a.x.abs() < 1e-9), "{segs:?}");
        assert!(segs.iter().any(|s| s.a.x == 146.4), "the long piece stays its own");
    }

    #[test]
    fn a_thin_outline_beside_another_walls_face_is_no_wall_but_a_thin_outline_face_is() {
        // Inches. A 7" party wall (faces y 0 and y 7, 10' long) with a closed 1.8" × 3' rectangle
        // 4" off each face (trim drawn beside it at a unit's entry).
        let rect = [Vec2::new(10.0, 11.0), Vec2::new(46.0, 11.0), Vec2::new(46.0, 12.8), Vec2::new(10.0, 12.8)];
        let w = outline_width(&rect);
        assert!((1.6..1.8).contains(&w), "{w}");
        assert!(outline_width(&rect[..2]).is_infinite());
        let mut segs = vec![seg((0.0, 0.0), (120.0, 0.0), f64::INFINITY), seg((0.0, 7.0), (120.0, 7.0), f64::INFINITY)];
        segs.extend(rect_sides(10.0, 11.0, 46.0, 12.8));
        segs.extend(rect_sides(10.0, -5.8, 46.0, -4.0));
        let lim = Limits { min_thick: 2.5, max_thick: 20.0, min_len: 12.0 };
        let d = Drawing::default();
        let mut found = pairs(&d, &segs, &lim);
        let between = |p: &Pair| {
            let y = (p.c0.y + p.c1.y) / 2.0;
            y - p.thickness / 2.0 >= 7.0 - 1e-6 || y + p.thickness / 2.0 <= 1e-6
        };
        // Before: the wall's faces pair with the rectangles' sides into 4"/5.8" "walls" in the air.
        assert!(found.iter().filter(|p| between(p)).count() >= 4, "{:?}", found.iter().map(|p| p.thickness).collect::<Vec<_>>());
        let dropped = drop_sliver_pairs(&segs, &mut found, &lim);
        assert!(dropped >= 4, "{dropped}");
        assert!(!found.iter().any(between), "{:?}", found.iter().map(|p| (p.c0, p.thickness)).collect::<Vec<_>>());
        // The party wall itself stays.
        assert!(found.iter().any(|p| (p.thickness - 7.0).abs() < 1e-6));

        // A wall whose one face is a thin outline (a jamb or a finish layer drawn closed) and
        // whose other face bounds nothing else: it stays.
        let mut segs = rect_sides(0.0, 0.0, 48.0, 1.5);
        segs.push(seg((0.0, 6.0), (48.0, 6.0), f64::INFINITY));
        let mut found = pairs(&d, &segs, &lim);
        assert!(!found.is_empty());
        assert_eq!(drop_sliver_pairs(&segs, &mut found, &lim), 0);
        assert!(found.iter().any(|p| (p.thickness - 6.0).abs() < 1e-6));

        // Two walls drawn with thin finish layers, side by side 5" apart: neither is dropped.
        let mut segs = rect_sides(0.0, 0.0, 48.0, 0.6);
        segs.extend(rect_sides(0.0, 4.1, 48.0, 4.7));
        segs.extend(rect_sides(0.0, 9.7, 48.0, 10.3));
        segs.extend(rect_sides(0.0, 13.8, 48.0, 14.4));
        let mut found = pairs(&d, &segs, &lim);
        let n = found.len();
        assert!(n > 4);
        assert_eq!(drop_sliver_pairs(&segs, &mut found, &lim), 0);
    }

    #[test]
    fn one_loop_from_another_corner_or_the_other_way_round_is_the_same_room() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        let a = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 5.0), v(0.0, 5.0)];
        let b = [v(10.0, 5.0), v(0.0, 5.0), v(0.0, 0.0), v(10.0, 0.0)];
        let c = [v(0.0, 5.0), v(10.0, 5.0), v(10.0, 0.0), v(0.0, 0.0)];
        assert!(same_loop(&a, &b) && same_loop(&a, &c));
        assert!(!same_loop(&a, &[v(0.0, 0.0), v(11.0, 0.0), v(11.0, 5.0), v(0.0, 5.0)]));
        assert!(!same_loop(&a, &a[..3]));
    }

    /// A swing wider than a quarter circle is a door only with something drawn from its centre.
    #[test]
    fn a_half_circle_alone_is_no_door_but_a_wide_swing_with_its_leaf_is() {
        let arc = |sweep: f64, n: u32| -> Vec<[f64; 2]> {
            (0..=n)
                .map(|i| {
                    let a = (180.0 + sweep * f64::from(i) / f64::from(n)).to_radians();
                    [36.0 * a.cos(), 36.0 * a.sin()]
                })
                .collect()
        };
        let leaves = |lines: &[Vec<[f64; 2]>]| {
            let mut s = Session::new();
            for l in lines {
                s.execute("pline", &serde_json::json!({"vertices": l, "closed": false})).unwrap();
            }
            door_leaves(s.doc().unwrap(), 1.0).len()
        };
        let wide = arc(170.0, 16);
        assert_eq!(leaves(std::slice::from_ref(&wide)), 0);
        let leaf = vec![[0.0, 0.0], wide[16]];
        assert_eq!(leaves(&[wide, leaf]), 2);
        // A quarter swing needs no leaf drawn.
        assert_eq!(leaves(&[arc(90.0, 16)]), 2);
        // Past a half circle: no door's.
        assert_eq!(leaves(&[arc(220.0, 16), vec![[0.0, 0.0], [36.0, 0.0]]]), 0);
    }

    #[test]
    fn a_short_room_name_is_no_device_mark() {
        // Back of house and the trades' equipment room: rooms, though shaped like a device mark.
        for t in ["BOH", "MEP", "RR", "IDF"] {
            assert!(!equipment_tag(t) && room_name_score(t) > 0, "{t}");
        }
        for t in ["XA", "EF", "J"] {
            assert!(equipment_tag(t), "{t}");
        }
    }

    #[test]
    fn a_parenthesised_line_is_the_name_above_it_qualified() {
        let h = cadaddy_doc::Handle(1);
        let mut labels = vec![
            (h, "SINGLE Q ADA".to_string(), Vec2::new(1722.0, 1112.0), 11.9),
            (h, "(RIS)".to_string(), Vec2::new(1756.0, 1092.0), 11.9),
            (h, "118".to_string(), Vec2::new(1761.0, 1071.0), 11.9),
            // A note's bracket far from any name stays as it is.
            (h, "(N.I.C.)".to_string(), Vec2::new(5000.0, 0.0), 11.9),
        ];
        lift_qualifiers(&mut labels);
        let names: Vec<&str> = labels.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(names, ["SINGLE Q ADA", "SINGLE Q ADA", "118", "(N.I.C.)"]);
    }

    #[test]
    fn a_print_sets_last_sheets_are_read_as_fully_as_its_first() {
        // Four sheets side by side, each with more labels than one reading traces in all; the
        // labels in drawing order (sheet 1's first), all as good names.
        let per_sheet = MAX_ROOMS / 2 + 10;
        let regions: Vec<[f64; 4]> = (0..4).map(|i| [f64::from(i) * 100.0, 0.0, f64::from(i) * 100.0 + 90.0, 90.0]).collect();
        let names: Vec<(usize, Vec2)> =
            (0..4).flat_map(|i| (0..per_sheet).map(move |j| (i, Vec2::new(f64::from(i as u32) * 100.0 + 5.0, 5.0 + (j % 80) as f64)))).collect();
        let by_sheet = |picked: &[(usize, Vec2)]| (0..4).map(|i| picked.iter().filter(|(s, _)| *s == i).count()).collect::<Vec<_>>();
        // Read over the whole drawing: the last sheets get nothing.
        let whole = labels_to_trace(names.clone(), |n| n.1, |_| 3, None);
        assert_eq!(by_sheet(&whole), [per_sheet, MAX_ROOMS - per_sheet, 0, 0]);
        // Sheet by sheet: each its own share, labels outside every sheet left out.
        let mut with_stray = names;
        with_stray.push((9, Vec2::new(-50.0, 5.0)));
        let picked = labels_to_trace(with_stray, |n| n.1, |_| 3, Some(&regions));
        let each = per_sheet.min(MAX_ROOMS_PER_REGION);
        assert_eq!(by_sheet(&picked), [each, each, each, each]);
        assert!(picked.iter().all(|(s, _)| *s != 9));
        // The best names first within a sheet.
        let scored = labels_to_trace(vec![(0, Vec2::new(5.0, 5.0)), (1, Vec2::new(6.0, 5.0))], |n| n.1, |n| u8::from(n.0 == 1), Some(&regions));
        assert_eq!(scored.first().map(|n| n.0), Some(1));
    }

    /// A 10' × 10' room outline (inches) with a name label inside, in a new imperial drawing.
    fn one_room(label: bool) -> Session {
        let mut s = Session::empty();
        s.new_drawing(false);
        s.execute("pline", &json!({"vertices": [[0, 0], [120, 0], [120, 120], [0, 120]], "closed": true})).unwrap();
        if label {
            s.execute("text", &json!({"at": [40, 60], "text": "OFFICE", "height": 6})).unwrap();
        }
        s
    }

    #[test]
    fn a_room_trace_is_read_again_in_the_same_drawing_state_and_traced_again_after_an_edit() {
        let mut s = one_room(true);
        let first = rooms_found(&mut s).unwrap();
        assert_eq!(first.len(), 1, "the labelled outline is a room");
        assert_eq!(s.state().unwrap().room_trace.len(), 1);
        // Asked again in the same state: read, not traced again (no second entry).
        let again = rooms_found(&mut s).unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(again.first().map(|r| r.label), first.first().map(|r| r.label));
        assert_eq!(s.state().unwrap().room_trace.len(), 1);
        // Taken for writing and nothing changed (a new state, the old one kept by undo): still read.
        let kept = std::sync::Arc::clone(&s.state().unwrap().doc);
        let _ = s.doc_mut().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&kept, &s.state().unwrap().doc), "a new drawing state");
        assert_eq!(rooms_found(&mut s).unwrap().len(), 1);
        assert_eq!(s.state().unwrap().room_trace.len(), 1, "the trace of the unchanged state holds");
        // An edit to the plan: traced again, and the edit is seen (the outline erased: no room).
        let outline = s.doc().unwrap().model.iter().find(|e| matches!(e.kind, EntityKind::LwPolyline(_))).map(|e| e.handle.hex()).unwrap();
        s.execute("erase", &json!({"handles": [outline]})).unwrap();
        assert!(rooms_found(&mut s).unwrap().is_empty(), "the erased outline bounds no room");
        assert_eq!(s.state().unwrap().room_trace.len(), 2);
        // Undo brings back the state the room was traced in: read again, not traced.
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(rooms_found(&mut s).unwrap().len(), 1);
        assert_eq!(s.state().unwrap().room_trace.len(), 2);
    }

    /// A plan's closed areas (inches): `(corners, labels at (x, y))`, each label 6" high.
    fn plan_of(areas: &[([f64; 4], &[(&str, f64, f64)])]) -> Session {
        let mut s = Session::empty();
        s.new_drawing(false);
        for ([x0, y0, x1, y1], labels) in areas {
            s.execute("pline", &json!({"vertices": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], "closed": true})).unwrap();
            for (t, x, y) in *labels {
                s.execute("text", &json!({"at": [x, y], "text": t, "height": 6})).unwrap();
            }
        }
        s
    }

    #[test]
    fn note_lines_load_strings_and_roof_labels_are_no_rooms() {
        // Q6285: a plan's general-note lines, a design-load string and a roof area's label were
        // kept as rooms. Rooms: a name over its number, a name alone, a name of two lines.
        let mut s = plan_of(&[
            ([0.0, 0.0, 240.0, 180.0], &[("OFFICE", 80.0, 90.0), ("101", 90.0, 80.0)]),
            ([300.0, 0.0, 540.0, 180.0], &[("STORAGE", 380.0, 90.0)]),
            ([600.0, 0.0, 840.0, 180.0], &[("GUEST", 680.0, 95.0), ("LAUNDRY", 680.0, 85.0)]),
            // A general note's lines, each a few words a room's name could be.
            (
                [0.0, 300.0, 400.0, 600.0],
                &[
                    ("ALL WORK SHALL", 40.0, 500.0),
                    ("COMPLY WITH THE", 40.0, 490.0),
                    ("GOVERNING CODES", 40.0, 480.0),
                    ("AND ORDINANCES", 40.0, 470.0),
                ],
            ),
            ([500.0, 300.0, 800.0, 600.0], &[("DESIGN WIND 115 MPH", 560.0, 450.0)]),
            ([900.0, 300.0, 1200.0, 600.0], &[("LOW ROOF", 1000.0, 450.0)]),
        ]);
        let rooms = rooms_found(&mut s).unwrap();
        let mut names: Vec<(String, Option<String>)> = rooms.iter().map(|r| (r.name.clone(), r.number.clone())).collect();
        names.sort();
        assert_eq!(
            names,
            vec![("GUEST".to_string(), None), ("OFFICE".to_string(), Some("101".to_string())), ("STORAGE".to_string(), None)],
            "only the rooms' tags name rooms"
        );
    }

    /// Q6298: a keynote's last line (`WITH ELECTRICAL.`) read as a room's name, a dimension
    /// string's plain figure beside it as its number. A note's line is no name: it starts with a
    /// joining word or an instruction, continues a sentence in small letters or ends one.
    #[test]
    fn a_notes_sentence_line_is_no_rooms_name() {
        for t in [
            "WITH ELECTRICAL.",
            "WITH ELECTRICAL",
            "COORDINATE LOCATION WITH OWNER",
            "PROVIDE BLOCKING",
            "SEE KITCHEN EQUIPMENT",
            "TO ELECTRICAL ROOM",
            "AND STORAGE",
            "with electrical.",
            "kitchen equipment.",
            "CONNECT TO EXISTING PANEL",
            "FURNISHED BY OWNER",
            "SHELVING BY KITCHEN.",
            "SERVED FROM ELECTRICAL.",
        ] {
            assert!(sentence_line(t) && note_like(t) && room_name_score(t) == 0, "{t}");
        }
        // Names, abbreviated with full stops or starting with a word a note's line could.
        for t in [
            "ELECTRICAL",
            "ELEC.",
            "JAN. CLOS.",
            "MECH./ELEC.",
            "STOR.",
            "ELEC. RM.",
            "Office",
            "TOILET",
            "OR 2",
            "ON CALL",
            "ALL GENDER TOILET",
            "MEN'S",
            "DINING",
            "WOMEN'S RR",
        ] {
            assert!(!sentence_line(t), "{t}");
        }
        for t in ["ELECTRICAL", "ELEC.", "JAN. CLOS.", "STOR.", "TOILET", "DINING", "Office"] {
            assert!(room_name_score(t) > 0, "{t}");
        }
    }

    #[test]
    fn a_dimension_strings_plain_figure_is_no_room_number() {
        let mut s = Session::empty();
        s.new_drawing(false);
        let text = |s: &mut Session, t: &str, at: [f64; 2], h: f64, rot: f64| {
            s.execute("text", &json!({"at": at, "text": t, "height": h, "rotation": rot})).unwrap()["handle"]
                .as_str()
                .and_then(cadaddy_doc::Handle::parse_hex)
                .unwrap()
        };
        // Along a dimension string, level and turned a quarter.
        let level = text(&mut s, "2160", [100.0, 50.0], 6.0, 0.0);
        text(&mut s, "3'-0\"", [130.0, 50.0], 6.0, 0.0);
        let turned = text(&mut s, "450", [400.0, 100.0], 6.0, 90.0);
        text(&mut s, "12'-6 1/2\"", [400.0, 135.0], 6.0, 90.0);
        // A room's number with its ceiling height under it, a number far along the line, one of
        // another size, one across a turned string and a lettered one: room numbers.
        let tag = text(&mut s, "101", [700.0, 50.0], 6.0, 0.0);
        text(&mut s, "9'-0\"", [700.0, 40.0], 6.0, 0.0);
        let far = text(&mut s, "102", [900.0, 50.0], 6.0, 0.0);
        text(&mut s, "10'-0\"", [1000.0, 50.0], 6.0, 0.0);
        let big = text(&mut s, "103", [1200.0, 50.0], 12.0, 0.0);
        text(&mut s, "4'-0\"", [1240.0, 50.0], 6.0, 0.0);
        let across = text(&mut s, "104", [1500.0, 50.0], 6.0, 0.0);
        text(&mut s, "5'-0\"", [1530.0, 50.0], 6.0, 90.0);
        let lettered = text(&mut s, "105A", [1800.0, 50.0], 6.0, 0.0);
        text(&mut s, "6'-0\"", [1830.0, 50.0], 6.0, 0.0);
        let (_, ents) = objects(&s).unwrap();
        let dims = dimension_figures(&ents);
        assert!(dims.contains(&level) && dims.contains(&turned), "{dims:?}");
        for h in [tag, far, big, across, lettered] {
            assert!(!dims.contains(&h), "{h:?} {dims:?}");
        }
        assert!(length_figure("3'-0\"") && length_figure("20'") && length_figure("96\"") && length_figure("12'-6 1/2\""));
        assert!(!length_figure("CLG 9'-0\"") && !length_figure("2160") && !length_figure("'A'"));
    }

    #[test]
    fn a_keynote_line_and_a_dimension_figure_make_no_room() {
        // Q6298, the whole trace: a keynote's two lines in a closed area with a dimension string
        // by them, beside a room tagged with its name and number.
        let mut s = plan_of(&[
            ([0.0, 0.0, 240.0, 180.0], &[("OFFICE", 80.0, 90.0), ("101", 90.0, 80.0)]),
            (
                [300.0, 0.0, 540.0, 180.0],
                &[("COORDINATE EXACT LOCATION", 330.0, 100.0), ("WITH ELECTRICAL.", 330.0, 90.0), ("2160", 380.0, 80.0), ("3'-0\"", 410.0, 80.0)],
            ),
        ]);
        let trace = room_trace_in(&mut s, None).unwrap();
        let names: Vec<(String, Option<String>)> = trace.rooms.iter().map(|r| (r.name.clone(), r.number.clone())).collect();
        assert_eq!(names, vec![("OFFICE".to_string(), Some("101".to_string()))], "a keynote names no room");
        let c = &trace.candidates;
        assert_eq!(c.numbers, 1, "{c:?}");
        assert_eq!(c.dropped.get("dimension_figure"), Some(&1), "{c:?}");
    }

    #[test]
    fn a_callout_with_no_room_word_and_no_number_names_no_room() {
        // Q6324: a plan's callouts and notes (a fixture's, a material's) traced as rooms. A
        // room's name is a room word, or another name printed with its room number.
        let mut s = plan_of(&[
            ([0.0, 0.0, 240.0, 180.0], &[("OFFICE", 80.0, 90.0), ("101", 90.0, 80.0)]),
            ([300.0, 0.0, 540.0, 180.0], &[("FLOOR SINK", 380.0, 90.0)]),
            ([600.0, 0.0, 840.0, 180.0], &[("PROVIDE PLYWOOD", 650.0, 90.0)]),
            ([900.0, 0.0, 1140.0, 180.0], &[("CHECK IN", 980.0, 90.0), ("105", 990.0, 80.0)]),
            // An equipment item's tag: its name over its mark, which numbers no room.
            ([1200.0, 0.0, 1440.0, 180.0], &[("COOLER", 1280.0, 90.0), ("EQ15", 1285.0, 80.0)]),
        ]);
        let trace = room_trace_in(&mut s, None).unwrap();
        let mut names: Vec<(String, Option<String>)> = trace.rooms.iter().map(|r| (r.name.clone(), r.number.clone())).collect();
        names.sort();
        assert_eq!(
            names,
            vec![("CHECK IN".to_string(), Some("105".to_string())), ("OFFICE".to_string(), Some("101".to_string()))],
            "a callout names no room; a name printed with its number does"
        );
        let c = &trace.candidates;
        assert_eq!((c.texts, c.numbers, c.kept, c.outside_plan_views), (8, 3, 2, 0), "{c:?}");
        // An instruction's line (`PROVIDE PLYWOOD`) is a note's (Q6298), the others name nothing.
        assert_eq!(c.dropped.get("no_room_word_or_number"), Some(&2), "{c:?}");
        assert_eq!(c.dropped.get("note_or_finish_code"), Some(&1), "{c:?}");
        assert_eq!(c.examples.get("no_room_word_or_number").map(Vec::len), Some(2), "{c:?}");
        // Read in a plan view: the texts outside it are counted, never traced (sheet by sheet,
        // the texts no view holds once).
        let views = [[0.0, 0.0, 250.0, 200.0], [890.0, 0.0, 1150.0, 200.0]];
        let trace = room_trace_in(&mut s, Some(&views)).unwrap();
        assert_eq!(trace.rooms.len(), 2, "{:?}", trace.rooms);
        let c = &trace.candidates;
        assert_eq!((c.texts, c.numbers, c.kept, c.outside_plan_views), (8, 2, 2, 4), "{c:?}");
        assert!(c.dropped.is_empty(), "{c:?}");
    }

    /// Q6365: a room's name reads as words. Linework read as letters is none, whatever number is
    /// printed by it.
    #[test]
    fn a_rooms_name_reads_as_words() {
        for good in
            ["LOBBY", "IDF", "WC", "IT", "W/D", "CORR", "Office", "STAIR 2", "MEN'S", "Takeout", "BOOKKEEPING", "MECH./ELEC.", "厨房", "Küche"]
        {
            assert!(legible_name(good), "{good}");
        }
        for bad in ["JL TL YL KJ", "Kkkkkkkkkkkkkkkkkkkkkkk", "48 Kkkkkkkkkkkkk", "-r-n-", "--L-T-", "G L", "D D", "Xb", "22 40 OO", "", "12", "OOO"]
        {
            assert!(!legible_name(bad), "{bad}");
            assert_eq!(room_name_score(bad), 0, "{bad}");
        }
        // A plural of an equipment word is equipment: the units a note points at.
        assert!(equipment_tag("Freezer compressors") && equipment_tag("CONDENSERS"));
        assert_eq!(room_name_score("Freezer compressors"), 0);
        assert!(!equipment_tag("TAKEOUT") && !equipment_tag("WOMEN'S"));
    }

    /// Q6365: on plans numbering their rooms in digits, a lettered label with a sheet's letters is
    /// a callout's; a plan numbering every room with letters keeps them.
    #[test]
    fn a_callouts_label_is_no_room_number() {
        let sheets = ["A101", "A-501", "E2.1"];
        let c = CalloutLabels::new(sheets, ["101", "102", "37", "A12", "103"]);
        assert!(c.is_callout("A12") && c.is_callout("E21") && !c.is_callout("101") && !c.is_callout("B12"));
        let c = CalloutLabels::new(sheets, ["A101", "A102", "A103", "104"]);
        assert!(!c.is_callout("A101"), "lettered room numbers stay");
        let c = CalloutLabels::new(std::iter::empty::<&str>(), ["101", "102", "103", "A12"]);
        assert!(!c.is_callout("A12"), "no sheets known: nothing to tell a callout by");
    }

    #[test]
    fn linework_read_as_letters_and_a_callouts_note_name_no_room() {
        // Q6365: a BIM-exported print's linework read as text (`JL TL YL KJ`, `Kkkkkkk`, `-r-n-`)
        // was traced as rooms beside real numbered tags, and a view callout's label (`A12`)
        // numbered the note next to it. The junk in TAKEOUT's room was traced before its name.
        let mut s = plan_of(&[
            ([0.0, 0.0, 240.0, 180.0], &[("VESTIBULE", 80.0, 90.0), ("101", 90.0, 80.0)]),
            ([300.0, 0.0, 540.0, 180.0], &[("JL TL YL KJ", 330.0, 150.0), ("TAKEOUT", 380.0, 90.0), ("102", 390.0, 80.0)]),
            ([600.0, 0.0, 840.0, 180.0], &[("Women's", 680.0, 90.0), ("103", 690.0, 80.0)]),
            ([900.0, 0.0, 1140.0, 180.0], &[("Kkkkkkkkkkkkkkkkkk", 980.0, 90.0), ("37", 990.0, 80.0)]),
            ([1200.0, 0.0, 1440.0, 180.0], &[("-r-n-", 1280.0, 90.0), ("106", 1290.0, 80.0)]),
            ([1500.0, 0.0, 1740.0, 180.0], &[("Dry stock", 1580.0, 90.0), ("A12", 1590.0, 80.0)]),
        ]);
        let sp = cadaddy_walk3d::BuildingSpec {
            sheets: serde_json::from_value(json!([{"number": "A101"}, {"number": "A501"}, {"number": "E101"}])).unwrap(),
            ..Default::default()
        };
        s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
        let trace = room_trace_in(&mut s, None).unwrap();
        let mut names: Vec<(String, Option<String>)> = trace.rooms.iter().map(|r| (r.name.clone(), r.number.clone())).collect();
        names.sort();
        let room = |n: &str, m: &str| (n.to_string(), Some(m.to_string()));
        assert_eq!(names, vec![room("TAKEOUT", "102"), room("VESTIBULE", "101"), room("Women's", "103")], "{:?}", trace.candidates);
        assert_eq!(trace.candidates.dropped.get("illegible"), Some(&3), "{:?}", trace.candidates);
        assert_eq!(trace.candidates.dropped.get("no_room_word_or_number"), Some(&1), "the callout numbers no note: {:?}", trace.candidates);
    }

    #[test]
    fn another_trades_plan_is_read_for_its_numbered_tags_only() {
        // Q6324: another trade's plan of a floor numbers rooms; its notes and its rooms' names
        // alone name none (only the architectural plan names them).
        let mut s = plan_of(&[
            ([0.0, 0.0, 240.0, 180.0], &[("OFFICE", 80.0, 90.0), ("101", 90.0, 80.0)]),
            ([300.0, 0.0, 540.0, 180.0], &[("STORAGE", 380.0, 90.0)]),
            ([600.0, 0.0, 840.0, 180.0], &[("ELECTRICAL CONTRACTOR", 620.0, 90.0)]),
        ]);
        let all = room_trace_in(&mut s, None).unwrap();
        assert_eq!(all.rooms.len(), 3, "read as a floor plan, every room word names: {:?}", all.rooms);
        let numbered = room_trace_by(&mut s, None, NameRule::Numbered).unwrap();
        let names: Vec<(&str, Option<&str>)> = numbered.rooms.iter().map(|r| (r.name.as_str(), r.number.as_deref())).collect();
        assert_eq!(names, [("OFFICE", Some("101"))]);
        assert_eq!(numbered.candidates.dropped.get("not_printed_with_a_number"), Some(&2), "{:?}", numbered.candidates);
        // Each read remembered as its own.
        assert_eq!(room_trace_in(&mut s, None).unwrap().rooms.len(), 3);
    }

    #[test]
    fn a_note_block_is_more_lines_than_a_rooms_name() {
        let item = |t: &str, x: f64, y: f64| (cadaddy_doc::Handle(0), t.to_string(), Vec2::new(x, y), 6.0);
        // Three lined-up lines: a block. A name over its number and a qualifier, a name of two
        // lines, a line far under another, and lines not lined up: none.
        let items = vec![
            item("ALL WORK SHALL", 0.0, 100.0),
            item("COMPLY WITH", 2.0, 90.0),
            item("THE CODES", 0.0, 80.0),
            item("DOUBLE Q ADA", 200.0, 100.0),
            item("(TUB)", 200.0, 90.0),
            item("128", 200.0, 80.0),
            item("GUEST", 400.0, 100.0),
            item("LAUNDRY", 400.0, 90.0),
            item("LOBBY", 400.0, 20.0),
            item("MECH", 600.0, 100.0),
            item("ELEC", 640.0, 90.0),
            item("STOR", 600.0, 80.0),
        ];
        let block = note_block_lines(&items);
        let mut got: Vec<usize> = block.into_iter().collect();
        got.sort_unstable();
        assert_eq!(got, vec![0, 1, 2]);
        assert!(note_block_lines(&[]).is_empty());
    }

    #[test]
    fn load_strings_and_roof_or_canopy_labels_are_notes() {
        for t in [
            "ROOF LIVE LOAD 20 PSF",
            "WIND 115 MPH",
            "3000 PSI",
            "LOW ROOF",
            "CANOPY ABOVE",
            "ROOF BELOW",
            "OVERHANG",
            "ABOVE",
            "LINE OF SOFFIT",
            "FIRST FLOOR",
            "2ND FLR",
            "MEZZANINE",
        ] {
            assert!(note_like(t) && room_name_score(t) == 0, "{t}");
        }
        // Letters one by one, and a rated wall's label (a title block's or a legend's word).
        assert_eq!(room_name_score("L J"), 0);
        assert!(!crate::cmd::autospec::room_like_name("1 HOUR FIRE RATED BARRIER"));
        for t in ["OFFICE", "LOADING DOCK", "GUEST LAUNDRY", "DOUBLE Q", "ROOFTOP LOUNGE", "GROUND FLOOR LOBBY", "BOH"] {
            assert!(!note_like(t) && room_name_score(t) > 0, "{t}");
        }
    }

    #[test]
    fn a_trace_holds_its_own_tag() {
        let sq = [Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0), Vec2::new(0.0, 100.0)];
        let corners = |at: Vec2| [at + Vec2::new(1.0, 1.0), at + Vec2::new(20.0, 1.0), at + Vec2::new(1.0, 5.0), at + Vec2::new(20.0, 5.0)];
        assert!(holds_label(&sq, Vec2::new(40.0, 50.0), &corners(Vec2::new(40.0, 50.0)), 6.0));
        // Its point on the outline (a storefront's line), or its box reaching in.
        assert!(holds_label(&sq, Vec2::new(40.0, 102.0), &corners(Vec2::new(40.0, 102.0)), 6.0));
        assert!(holds_label(&sq, Vec2::new(-10.0, 50.0), &corners(Vec2::new(-10.0, 50.0)), 6.0));
        // A loop under the tag's box: another space's.
        assert!(!holds_label(&sq, Vec2::new(40.0, 120.0), &corners(Vec2::new(40.0, 120.0)), 6.0));
    }

    #[test]
    fn a_sheet_border_is_no_room_whatever_label_sits_in_it() {
        // Q6432: once a note line no longer claimed the sheet's border, the next label inside it
        // (a schedule's header, its cell's number beside it) took the whole border for its room.
        // A 36" x 24" sheet's border at 1/2" = 1'-0" (inches: 72 x 48 ft, inside a room trace's
        // reach): a room drawn inside it, a schedule's header and a cell's number in the
        // border's corner, the schedule's rows ruled across with no cell closed.
        let mut s = plan_of(&[
            ([0.0, 0.0, 864.0, 576.0], &[("DESCRIPTION", 40.0, 530.0), ("204", 40.0, 512.0)]),
            ([400.0, 150.0, 700.0, 450.0], &[("OFFICE", 500.0, 300.0), ("101", 510.0, 282.0)]),
        ]);
        for y in [525.0, 507.0, 489.0] {
            s.execute("line", &json!({"points": [[20.0, y], [300.0, y]]})).unwrap();
        }
        // Traced in the sheet's drawing area (inside its border), in its whole rect, and in one
        // view of it: the border is never a room, the room in it is.
        for region in [[10.0, 10.0, 854.0, 566.0], [0.0, 0.0, 864.0, 576.0], [0.0, 0.0, 720.0, 576.0]] {
            let rooms = rooms_found_in(&mut s, Some(&[region])).unwrap();
            let names: Vec<(String, Option<String>)> = rooms.iter().map(|r| (r.name.clone(), r.number.clone())).collect();
            assert_eq!(names, vec![("OFFICE".to_string(), Some("101".to_string()))], "{region:?}");
        }
    }

    #[test]
    fn an_outline_reaching_every_side_of_its_area_is_its_frame() {
        let b = |x0: f64, y0: f64, x1: f64, y1: f64| cadaddy_geom::Bounds2::new(Vec2::new(x0, y0), Vec2::new(x1, y1));
        let area = [10.0, 10.0, 1010.0, 710.0];
        // The border outside the area, the area's own box, a frame stopping just short of it.
        assert!(frames_area(&b(0.0, 0.0, 1020.0, 720.0), &area));
        assert!(frames_area(&b(10.0, 10.0, 1010.0, 710.0), &area));
        assert!(frames_area(&b(15.0, 14.0, 1005.0, 706.0), &[1010.0, 710.0, 10.0, 10.0]));
        // A building or a room: short of a side, however big.
        assert!(!frames_area(&b(10.0, 10.0, 1010.0, 600.0), &area));
        assert!(!frames_area(&b(100.0, 100.0, 900.0, 600.0), &area));
        // No area to frame.
        assert!(!frames_area(&b(0.0, 0.0, 1.0, 1.0), &[0.0, 0.0, 0.0, 0.0]));
        assert!(!frames_area(&b(0.0, 0.0, 1.0, 1.0), &[0.0, 0.0, f64::NAN, 1.0]));
    }

    #[test]
    fn no_rooms_is_remembered_too() {
        // An outline with no label: the trace finds nothing, and that is kept for the state.
        let mut s = one_room(false);
        assert!(rooms_found(&mut s).unwrap().is_empty());
        assert_eq!(s.state().unwrap().room_trace.len(), 1);
        assert!(rooms_found(&mut s).unwrap().is_empty());
        assert!(rooms_found(&mut s).unwrap().is_empty());
        assert_eq!(s.state().unwrap().room_trace.len(), 1, "\"no rooms\" read, not traced again");
        // Different regions are a different question.
        assert!(rooms_found_in(&mut s, Some(&[[0.0, 0.0, 200.0, 200.0]])).unwrap().is_empty());
        assert_eq!(s.state().unwrap().room_trace.len(), 2);
    }

    /// Two rooms of 6" walls on A-WALL (OFFICE west, STORAGE east of a partition at 15'), their
    /// names on A-ROOM-TAG, a stair line in the office and a note far off the plan, under a spec
    /// naming the layers' roles; built by an associative `model.build`.
    fn spec_plan() -> Session {
        let mut s = Session::new();
        let layer = |s: &mut Session, name: &str| s.execute("layer.new", &json!({"name": name, "current": true})).unwrap();
        let ft = |x: f64, y: f64| json!([x * 12.0, y * 12.0]);
        let rect = |s: &mut Session, (x0, y0): (f64, f64), (x1, y1): (f64, f64)| {
            s.execute("pline", &json!({"vertices": [ft(x0, y0), ft(x1, y0), ft(x1, y1), ft(x0, y1)], "closed": true})).unwrap();
        };
        let line = |s: &mut Session, (x0, y0): (f64, f64), (x1, y1): (f64, f64)| {
            s.execute("line", &json!({"points": [ft(x0, y0), ft(x1, y1)]})).unwrap();
        };
        layer(&mut s, "A-WALL");
        rect(&mut s, (0.0, 0.0), (30.0, 12.0));
        rect(&mut s, (0.5, 0.5), (29.5, 11.5));
        line(&mut s, (15.0, 0.5), (15.0, 11.5));
        line(&mut s, (15.5, 0.5), (15.5, 11.5));
        layer(&mut s, "A-FLOR-STRS");
        line(&mut s, (2.0, 2.0), (8.0, 2.0));
        layer(&mut s, "A-ROOM-TAG");
        for (at, t) in [((5.0, 6.0), "OFFICE"), ((20.0, 6.0), "STORAGE"), ((80.0, 40.0), "STORAGE NOTE")] {
            s.execute("text", &json!({"at": ft(at.0, at.1), "text": t, "height": 6})).unwrap();
        }
        let spec = json!({
            "version": 1,
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [
                {"layer": "A-WALL", "role": "wall", "wall_type": "Wall"},
                {"layer": "A-FLOR-STRS", "role": "stair"},
                {"layer": "A-ROOM-TAG", "role": "room_tag"}
            ],
            "wall_types": [{"name": "Wall", "thickness_in": 6, "from": "pairs"}]
        });
        s.execute("bspec.set", &json!({"spec": spec, "replace": true})).unwrap();
        s.execute("model.build", &json!({})).unwrap();
        s
    }

    fn handles_on(s: &Session, layer: &str, keep: impl Fn(&Entity) -> bool) -> Vec<String> {
        s.doc()
            .unwrap()
            .model
            .iter()
            .filter(|e| crate::cmd::wallgen::made_as(e).is_none() && e.common.layer == layer && keep(e))
            .map(|e| e.handle.hex())
            .collect()
    }

    /// The rooms as (name, area to a hundredth of a square inch).
    fn found(s: &mut Session) -> Vec<(String, i64)> {
        rooms_found(s).unwrap().into_iter().map(|r| (r.name, (r.area * 100.0).round() as i64)).collect()
    }

    fn traced(s: &Session) -> usize {
        s.state().unwrap().room_trace.traced()
    }

    #[test]
    fn a_live_update_traces_rooms_only_when_what_bounds_them_changed() {
        // Soak S6-004: every update of an associative model traced every room again, also when
        // the edit touched nothing a room is bounded by (the update then rebuilt nothing).
        let mut s = spec_plan();
        let rooms = found(&mut s);
        assert_eq!(rooms.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["OFFICE", "STORAGE"], "{rooms:?}");
        let n = traced(&s);
        assert!(n >= 1);
        // The stair line moved: the model is behind its plan (a stair is part of it), and the update
        // traces no room (no wall, door or window moved, no label).
        let stair = handles_on(&s, "A-FLOR-STRS", |_| true);
        s.execute("move", &json!({"handles": stair, "from": [0, 0], "to": [12, 12]})).unwrap();
        assert!(crate::cmd::wallgen::model_behind(&s), "a stair edit leaves the model behind");
        s.execute("model.update", &json!({})).unwrap();
        assert!(!crate::cmd::wallgen::model_behind(&s));
        assert_eq!(traced(&s), n, "no room traced again for a stair line");
        assert_eq!(found(&mut s), rooms);
        assert_eq!(traced(&s), n, "nor in the rebuilt model's state");
        // The partition moved: traced again, and the bigger office is seen; the rebuilt model
        // reads that trace.
        let partition: Vec<String> = handles_on(&s, "A-WALL", |e| matches!(&e.kind, EntityKind::Line(_)));
        assert_eq!(partition.len(), 2, "its two faces");
        s.execute("move", &json!({"handles": partition, "from": [0, 0], "to": [24, 0]})).unwrap();
        s.execute("model.update", &json!({})).unwrap();
        assert_eq!(traced(&s), n + 1, "the moved partition: traced once");
        let moved = found(&mut s);
        assert_eq!(traced(&s), n + 1, "the rebuilt model's state reads that trace");
        let area = |rs: &[(String, i64)], name: &str| rs.iter().find(|r| r.0 == name).map(|r| r.1);
        assert!(area(&moved, "OFFICE") > area(&rooms, "OFFICE"), "{moved:?} vs {rooms:?}");
        // Moved back: the plan traced before, read again.
        let partition: Vec<String> = handles_on(&s, "A-WALL", |e| matches!(&e.kind, EntityKind::Line(_)));
        s.execute("move", &json!({"handles": partition, "from": [24, 0], "to": [0, 0]})).unwrap();
        s.execute("model.update", &json!({})).unwrap();
        assert_eq!(found(&mut s), rooms);
        assert_eq!(traced(&s), n + 1, "the plan as it was is read, not traced");
        // A label edited: traced again.
        let office = handles_on(&s, "A-ROOM-TAG", |e| matches!(&e.kind, EntityKind::Text(t) if t.value == "OFFICE"));
        s.execute("move", &json!({"handles": office, "from": [0, 0], "to": [6, 0]})).unwrap();
        let _ = found(&mut s);
        assert_eq!(traced(&s), n + 2, "a moved label is traced again");
    }

    #[test]
    fn a_trace_read_again_by_its_inputs_is_the_trace_done_afresh() {
        // Edits that change nothing the trace reads, then the same trace in a fresh session.
        let mut s = spec_plan();
        let first = rooms_found(&mut s).unwrap();
        let stair = handles_on(&s, "A-FLOR-STRS", |_| true);
        s.execute("erase", &json!({"handles": stair})).unwrap();
        let n = traced(&s);
        let again = rooms_found(&mut s).unwrap();
        assert_eq!(traced(&s), n, "read by its inputs");
        let mut fresh = Session::empty();
        fresh.open_drawing((*s.doc().unwrap()).clone(), "Plan", None);
        let traced_afresh = rooms_found(&mut fresh).unwrap();
        assert_eq!(traced(&fresh), 1);
        let key = |rs: &[FoundRoom]| {
            rs.iter()
                .map(|r| format!("{}|{:?}|{}|{:?}|{:.6}|{:.6}|{:.6}", r.name, r.number, r.label.hex(), r.outline, r.area, r.perimeter, r.confidence))
                .collect::<Vec<_>>()
        };
        assert_eq!(key(&again), key(&traced_afresh));
        assert_eq!(key(&again), key(&first));
    }

    /// Two units side by side (12' × 30' each, inches) whose shared wall (two faces 6" apart,
    /// at `wall_x`) leaves a doorway between them with no leaf drawn (`door`: the gap's ends on the
    /// wall, none: no wall at all), each tagged with its name over its number; `tub`: the second
    /// unit's number printed over a tub against its outer wall (the outline goes round it); and,
    /// `elsewhere`, a room of its own off to the side tagged with the second unit's number too.
    fn two_units(wall: bool, door: (f64, f64), tub: bool, elsewhere: bool) -> Session {
        let mut s = Session::empty();
        s.new_drawing(false);
        s.execute("pline", &json!({"vertices": [[0, 0], [294, 0], [294, 360], [0, 360]], "closed": true})).unwrap();
        if wall {
            for x in [144.0, 150.0] {
                s.execute("line", &json!({"points": [[x, 0.0], [x, door.0]]})).unwrap();
                if door.1 < 360.0 {
                    s.execute("line", &json!({"points": [[x, door.1], [x, 360.0]]})).unwrap();
                }
            }
        }
        if tub {
            s.execute("pline", &json!({"vertices": [[200, 0], [200, 175], [240, 175], [240, 0]]})).unwrap();
        }
        for (t, x, y) in [("KING", 45.0, 180.0), ("501", 60.0, 170.0), ("KING", 195.0, 180.0), ("503", 210.0, 170.0)] {
            s.execute("text", &json!({"at": [x, y], "text": t, "height": 6})).unwrap();
        }
        if elsewhere {
            s.execute("pline", &json!({"vertices": [[400, 0], [700, 0], [700, 360], [400, 360]], "closed": true})).unwrap();
            for (t, x, y) in [("KING", 520.0, 180.0), ("503", 535.0, 170.0)] {
                s.execute("text", &json!({"at": [x, y], "text": t, "height": 6})).unwrap();
            }
        }
        s
    }

    /// Q6351: two units whose trace runs through a doorway in their shared wall (no leaf drawn
    /// across it) were one loop, and the second tag in it was dropped: the unit had no room, so no
    /// panel and no devices. Each tag with its own number is its own room now, the loop cut down
    /// the middle of the wall between them, the cut said on both; with no wall drawn between
    /// them, midway. Two names with one number (a name over its qualifier) stay one room, and a
    /// tag of a room traced elsewhere cuts nothing.
    #[test]
    fn two_units_traced_as_one_loop_are_cut_apart_at_their_shared_wall() {
        let mut s = two_units(true, (200.0, 236.0), false, false);
        let mut rooms = rooms_found(&mut s).unwrap();
        rooms.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        assert_eq!(rooms.len(), 2, "{rooms:?}");
        assert_eq!(rooms.iter().map(|r| r.number.as_deref().unwrap_or("")).collect::<Vec<_>>(), ["501", "503"]);
        for (r, (lo, hi)) in rooms.iter().zip([(0.0, 147.0), (147.0, 294.0)]) {
            let b = cadaddy_geom::Bounds2::from_points(r.outline.iter().copied());
            assert!(
                (b.min.x - lo).abs() < 1.5 && (b.max.x - hi).abs() < 1.5,
                "{} cut down the wall's middle: {b:?}",
                r.number.as_deref().unwrap_or("")
            );
            assert!((r.area - 147.0 * 360.0).abs() < 0.05 * 147.0 * 360.0, "{}: {}", r.number.as_deref().unwrap_or(""), r.area);
            let basis = r.outline_basis.clone().unwrap_or_default();
            assert!(basis.contains("along the wall drawn between their tags"), "{basis}");
        }
        assert!(
            rooms[0].outline_basis.as_deref().is_some_and(|b| b.contains("503"))
                && rooms[1].outline_basis.as_deref().is_some_and(|b| b.contains("501"))
        );
        // No wall between them (one open floor, two tags): cut midway, and said so.
        let mut s = two_units(false, (0.0, 0.0), false, false);
        let rooms = rooms_found(&mut s).unwrap();
        assert_eq!(rooms.len(), 2, "{rooms:?}");
        assert!(rooms.iter().all(|r| r.outline_basis.as_deref().is_some_and(|b| b.contains("midway"))), "{rooms:?}");
        // A closed wall: two loops, nothing cut.
        let mut s = two_units(true, (360.0, 360.0), false, false);
        let rooms = rooms_found(&mut s).unwrap();
        assert_eq!(rooms.len(), 2, "{rooms:?}");
        assert!(rooms.iter().all(|r| r.outline_basis.is_none()), "{rooms:?}");
        // A tag whose number a room traced elsewhere has is that room's printed again (a
        // corridor's label where its loop leaks through a door): nothing cut.
        let mut s = two_units(true, (200.0, 236.0), false, true);
        let rooms = rooms_found(&mut s).unwrap();
        assert_eq!(rooms.len(), 2, "{rooms:?}");
        assert!(rooms.iter().all(|r| r.outline_basis.is_none()), "{rooms:?}");
        // The second unit's number over a tub the loop goes round (outside the outline, printed
        // with its name): still its own room, with its own number.
        let mut s = two_units(true, (200.0, 236.0), true, false);
        let mut rooms = rooms_found(&mut s).unwrap();
        rooms.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        assert_eq!(rooms.iter().map(|r| r.number.as_deref().unwrap_or("")).collect::<Vec<_>>(), ["501", "503"], "{rooms:?}");
        assert!(rooms.iter().all(|r| r.outline_basis.is_some()), "{rooms:?}");
        // One room's name and a second name by the same number (no number of its own): one room.
        let mut s = plan_of(&[([0.0, 0.0, 294.0, 360.0], &[("OFFICE", 45.0, 180.0), ("701", 60.0, 170.0), ("RECEPTION", 195.0, 180.0)])]);
        let rooms = rooms_found(&mut s).unwrap();
        assert_eq!(rooms.len(), 1, "{rooms:?}");
        assert!(rooms[0].outline_basis.is_none());
    }

    /// Q6351: a unit's trace closed on a detail callout's box (a symbol marked with one of the
    /// set's sheets, the box it draws round what it details spanning the room), and took the
    /// piece of the room round its tag for the room, or none. A callout bounds no room: the whole
    /// room is traced. The same box marked with no sheet of the set (a symbol of something drawn)
    /// still bounds it.
    #[test]
    fn a_detail_callouts_box_cuts_no_room() {
        use cadaddy_doc::{Attrib, AttribModes, AttribProps, Block, Insert, LwPolyline, Space, Text};
        use cadaddy_geom::{PolyVertex, Vec3};
        let room = |mark: &str| {
            let mut s = Session::empty();
            s.new_drawing(false);
            s.execute("pline", &json!({"vertices": [[0, 0], [144, 0], [144, 360], [0, 360]], "closed": true})).unwrap();
            s.execute("text", &json!({"at": [40, 250], "text": "KING", "height": 6})).unwrap();
            s.execute("text", &json!({"at": [55, 240], "text": "507", "height": 6})).unwrap();
            let d = s.doc_mut().unwrap();
            d.building_spec = Some(json!({"version": 1, "units_per_foot": 12, "sheets": [{"number": "D-901"}]}).to_string()).into();
            // The callout's box from wall to wall (its block, as a print's import makes it).
            let mut b = Block::new("PDF-SYM-9");
            let corners = [(-72.0, -9.0), (72.0, -9.0), (72.0, 9.0), (-72.0, 9.0)];
            b.entities.push(Entity {
                handle: d.new_handle(),
                common: Common::default(),
                kind: EntityKind::LwPolyline(LwPolyline {
                    vertices: corners.iter().map(|(x, y)| PolyVertex { p: Vec2::new(*x, *y), ..PolyVertex::default() }).collect(),
                    closed: true,
                    const_width: 0.0,
                    elevation: 0.0,
                    plinegen: false,
                }),
            });
            d.blocks.insert("PDF-SYM-9".into(), std::sync::Arc::new(b));
            let attrib = Attrib {
                tag: "TAG".into(),
                text: Text {
                    insert: Vec3::new(100.0, 215.0, 0.0),
                    align_pt: None,
                    height: 4.0,
                    value: mark.into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: cadaddy_doc::HAlign::Left,
                    valign: cadaddy_doc::VAlign::Baseline,
                },
                invisible: false,
                constant: false,
                prompt: String::new(),
                props: AttribProps::default(),
                multiline: None,
                modes: AttribModes::default(),
            };
            let ins = Insert {
                block: "PDF-SYM-9".into(),
                insert: Vec3::new(72.0, 209.0, 0.0),
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs: vec![attrib],
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            };
            d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).unwrap();
            s
        };
        let mut s = room("D-901");
        let rooms = rooms_found(&mut s).unwrap();
        assert_eq!(rooms.len(), 1, "{rooms:?}");
        assert!((rooms[0].area - 144.0 * 360.0).abs() < 1.0, "the whole room, the callout's box no side of it: {}", rooms[0].area);
        let mut s = room("WD");
        let rooms = rooms_found(&mut s).unwrap();
        assert_eq!(rooms.len(), 1, "{rooms:?}");
        assert!((rooms[0].area - 144.0 * (360.0 - 218.0)).abs() < 1.0, "a drawn thing's box still bounds it: {}", rooms[0].area);
    }

    /// Q6932, Q6939: the dashes of a turning circle (each a line or a two-piece polyline pointing
    /// its own way) and of a dashed door swing are a dashed figure's; a straight overhead line's
    /// dashes are not (a dashed line can bound a room), nor a patio's dashed outline with rounded
    /// corners (straight along its sides), a solid door swing drawn in chords, a wall face broken
    /// by a door, hatching side by side or a lone short line.
    #[test]
    fn a_dashed_circle_is_dashes_whichever_way_each_points() {
        let mut s = Session::empty();
        s.new_drawing(false);
        let line = |s: &mut Session, a: Vec2, b: Vec2| {
            s.execute("line", &json!({"points": [[a.x, a.y], [b.x, b.y]]})).unwrap();
        };
        let at = |c: Vec2, r: f64, deg: f64| c + Vec2::new(deg.to_radians().cos(), deg.to_radians().sin()) * r;
        // A 5 ft circle: 1.5" dashes, 1.5" spaces (64 of them), every third a two-piece polyline.
        let c = Vec2::new(500.0, 500.0);
        let step = 360.0 / 64.0;
        for i in 0..64 {
            let a0 = f64::from(i) * step;
            let a1 = a0 + step / 2.0;
            if i % 3 == 0 {
                let (p, q, r) = (at(c, 30.0, a0), at(c, 30.0, (a0 + a1) / 2.0), at(c, 30.0, a1));
                s.execute("pline", &json!({"vertices": [[p.x, p.y], [q.x, q.y], [r.x, r.y]]})).unwrap();
            } else {
                line(&mut s, at(c, 30.0, a0), at(c, 30.0, a1));
            }
        }
        // A 36" door's swing, dashed: a quarter circle in 2" dashes, 1" spaces.
        let hinge = Vec2::new(500.0, 800.0);
        let step = (3.0_f64 / 36.0).to_degrees();
        let mut a0 = 0.0;
        while a0 + 2.0 * step / 3.0 <= 90.0 {
            line(&mut s, at(hinge, 36.0, a0), at(hinge, 36.0, a0 + 2.0 * step / 3.0));
            a0 += step;
        }
        let figures: Vec<cadaddy_doc::Handle> = s.doc().unwrap().model.iter().map(|e| e.handle).collect();
        // An overhead line: 6" dashes, 3" spaces.
        for i in 0..10 {
            let x = 700.0 + f64::from(i) * 9.0;
            line(&mut s, Vec2::new(x, 300.0), Vec2::new(x + 6.0, 300.0));
        }
        // A patio's dashed edge, a 10' x 8' outline with 12" rounded corners: 2" dashes, 1"
        // spaces all round, straight along its sides and turning at its corners.
        let mut path: Vec<Vec2> = Vec::new();
        let (x0, y0, x1, y1, r) = (1000.0, 0.0, 1120.0, 96.0, 12.0);
        let mut corner = |c: Vec2, a0: f64| {
            for i in 0..=18 {
                path.push(at(c, r, a0 + 5.0 * f64::from(i)));
            }
        };
        corner(Vec2::new(x1 - r, y0 + r), -90.0);
        corner(Vec2::new(x1 - r, y1 - r), 0.0);
        corner(Vec2::new(x0 + r, y1 - r), 90.0);
        corner(Vec2::new(x0 + r, y0 + r), 180.0);
        if let Some(p) = path.first().copied() {
            path.push(p);
        }
        // Walk the outline 3" at a time, a 2" dash in each step.
        let mut pts: Vec<Vec2> = vec![path[0]];
        for w in path.windows(2) {
            let (a, b) = (w[0], w[1]);
            let n = (a.dist(b) / 0.25).ceil().max(1.0);
            for j in 1..=n as usize {
                pts.push(a + (b - a) * (j as f64 / n));
            }
        }
        let mut walked = 0.0;
        let mut dash: Vec<Vec2> = Vec::new();
        for w in pts.windows(2) {
            walked += w[0].dist(w[1]);
            let phase = walked % 3.0;
            if phase < 2.0 {
                dash.push(w[1]);
            } else if dash.len() >= 2 {
                let vs: Vec<[f64; 2]> = dash.iter().map(|p| [p.x, p.y]).collect();
                s.execute("pline", &json!({"vertices": vs})).unwrap();
                dash.clear();
            } else {
                dash.clear();
            }
        }
        // A solid swing in 8 touching chords, a wall face broken by a 36" door, hatching, a lone tick.
        let swing = quarter((0.0, 0.0), 36.0, 0.0);
        let vs: Vec<[f64; 2]> = swing.iter().map(|p| [p.x, p.y]).collect();
        s.execute("pline", &json!({"vertices": vs})).unwrap();
        for w in swing.windows(2) {
            line(&mut s, w[0] + Vec2::new(200.0, 0.0), w[1] + Vec2::new(200.0, 0.0));
        }
        line(&mut s, Vec2::new(0.0, 100.0), Vec2::new(20.0, 100.0));
        line(&mut s, Vec2::new(56.0, 100.0), Vec2::new(76.0, 100.0));
        for i in 0..8 {
            let x = 300.0 + f64::from(i) * 4.0;
            line(&mut s, Vec2::new(x, 100.0), Vec2::new(x + 6.0, 112.0));
        }
        line(&mut s, Vec2::new(900.0, 900.0), Vec2::new(904.0, 900.0));
        let d = s.doc().unwrap();
        let ents: Vec<&std::sync::Arc<Entity>> = d.model.iter().collect();
        let dashed = dashed_figures(&ents, 1.0);
        assert!(
            figures.iter().all(|h| dashed.contains(h)),
            "every dash of the circle and the swing: {} of {}",
            figures.iter().filter(|h| dashed.contains(h)).count(),
            figures.len()
        );
        assert_eq!(dashed.len(), figures.len(), "the circle's and the swing's dashes, nothing else (no straight dashed line, no rounded outline)");
        assert!(dashed_figures(&ents, 0.0).is_empty() && dashed_figures(&ents, f64::NAN).is_empty(), "no scale, no dashes");
    }

    /// Q6932, Q6939: the plan rooms are traced on holds no closed dashed figure (a turning
    /// circle's dashes round the room's name), whether the whole drawing or picked objects make
    /// it; the walls, a solid door swing, a mask behind the name and a dashed straight side (an
    /// outdoor patio's edge) all stay, so the dashed side is there to bound the room.
    #[test]
    fn the_room_plan_holds_no_dashed_circle_but_a_dashed_side_bounds_the_room() {
        let mut s = Session::empty();
        s.new_drawing(false);
        // Three solid sides; the fourth (y 120) a dashed line, 6" dashes and 3" spaces.
        s.execute("pline", &json!({"vertices": [[0.0, 120.0], [0.0, 0.0], [96.0, 0.0], [96.0, 120.0]]})).unwrap();
        for i in 0..11 {
            let x = f64::from(i) * 9.0;
            s.execute("line", &json!({"points": [[x, 120.0], [(x + 6.0).min(96.0), 120.0]]})).unwrap();
        }
        let swing: Vec<[f64; 2]> = quarter((0.0, 0.0), 36.0, 0.0).iter().map(|p| [p.x, p.y]).collect();
        s.execute("pline", &json!({"vertices": swing})).unwrap();
        let corners = [(28.0, 54.0), (68.0, 54.0), (68.0, 66.0), (28.0, 66.0)];
        let kind = EntityKind::Wipeout(cadaddy_doc::Wipeout { boundary: corners.iter().map(|(x, y)| Vec2::new(*x, *y)).collect() });
        s.doc_mut().unwrap().add(&cadaddy_doc::Space::Model, Common::default(), kind).unwrap();
        s.execute("text", &json!({"at": [48.0, 60.0], "text": "PATIO", "height": 6})).unwrap();
        let kept: Vec<cadaddy_doc::Handle> = s.doc().unwrap().model.iter().map(|e| e.handle).collect();
        let c = Vec2::new(48.0, 60.0);
        let at = |deg: f64| c + Vec2::new(deg.to_radians().cos(), deg.to_radians().sin()) * 30.0;
        let step = 360.0 / 64.0;
        for i in 0..64 {
            let a0 = f64::from(i) * step;
            let (p, q) = (at(a0), at(a0 + step / 2.0));
            s.execute("line", &json!({"points": [[p.x, p.y], [q.x, q.y]]})).unwrap();
        }
        let all: std::collections::HashSet<cadaddy_doc::Handle> = s.doc().unwrap().model.iter().map(|e| e.handle).collect();
        let whole = crate::cmd::bspec::room_plan(&s).unwrap().expect("a plan without the circle");
        let picked = crate::cmd::bspec::room_plan_of(&s, &all).unwrap().expect("a plan of the picked objects");
        for plan in [whole, picked] {
            let left: Vec<cadaddy_doc::Handle> = plan.doc().unwrap().model.iter().map(|e| e.handle).collect();
            assert_eq!(left, kept, "everything but the circle's dashes: the dashed side and the mask stay");
        }
    }

    /// A room `w` × `h` inches from the origin with its name at the centre, inside a sheet's
    /// border 100 ft off each side, in a new imperial drawing.
    fn bordered_room(w: f64, h: f64, name: &str) -> Session {
        let mut s = Session::empty();
        s.new_drawing(false);
        s.execute("pline", &json!({"vertices": [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], "closed": true})).unwrap();
        s.execute(
            "pline",
            &json!({"vertices": [[-1200.0, -1200.0], [w + 1200.0, -1200.0], [w + 1200.0, h + 1200.0], [-1200.0, h + 1200.0]], "closed": true}),
        )
        .unwrap();
        s.execute("text", &json!({"at": [w / 2.0, h / 2.0], "text": name, "height": 12})).unwrap();
        s
    }

    /// A room wider than any fixed reach (a 400 × 250 ft open floor, its far walls 200 ft from its
    /// name) is still traced: the reach is the plan's own size, and the last window searched is
    /// the reach itself, not the last doubling short of it. A 100 × 80 ft room is traced too.
    #[test]
    fn a_room_wider_than_a_fixed_reach_is_still_traced() {
        for (w, h) in [(4800.0, 3000.0), (1200.0, 960.0), (9600.0, 1200.0)] {
            let mut s = bordered_room(w, h, "WAREHOUSE");
            let rooms = rooms_found(&mut s).unwrap();
            assert_eq!(rooms.len(), 1, "{w} x {h}: {rooms:?}");
            let r = &rooms[0];
            assert!((r.area - w * h).abs() < 1e-3 * w * h, "{w} x {h}: the room, not the border: {}", r.area);
        }
    }

    /// A plan whose extents are vast (a stray object far off, 300,000 ft away) still traces its
    /// rooms: the first window is never wider than the reach, so it is searched.
    #[test]
    fn rooms_are_traced_on_a_plan_with_vast_extents() {
        let mut s = one_room(true);
        s.execute("line", &json!({"points": [[3.6e6, 3.6e6], [3.6e6 + 12.0, 3.6e6]]})).unwrap();
        let rooms = rooms_found(&mut s).unwrap();
        assert_eq!(rooms.len(), 1, "{rooms:?}");
        assert!((rooms[0].area - 14400.0).abs() < 1.0, "{}", rooms[0].area);
    }

    /// Two level plans side by side, 10,000 ft apart (a set's sheets): a name in a 400 × 250 ft
    /// area left open on the first looks across its own plan, no farther, and is reported as not
    /// searched farther (in the trace, `plan.rooms` and `rooms.list`); the closed room on the
    /// second plan is traced.
    #[test]
    fn a_name_whose_trace_stops_at_its_plan_is_reported() {
        let mut s = Session::new();
        let layer = |s: &mut Session, name: &str| s.execute("layer.new", &json!({"name": name, "current": true})).unwrap();
        layer(&mut s, "A-WALL");
        // its walls' two faces, open on the south between x = 2600 and 4000
        s.execute("pline", &json!({"vertices": [[2600.0, 0.0], [0.0, 0.0], [0.0, 3000.0], [4800.0, 3000.0], [4800.0, 0.0], [4000.0, 0.0]]})).unwrap();
        s.execute("pline", &json!({"vertices": [[2600.0, 6.0], [6.0, 6.0], [6.0, 2994.0], [4794.0, 2994.0], [4794.0, 6.0], [4000.0, 6.0]]})).unwrap();
        let x = 120_000.0;
        s.execute("pline", &json!({"vertices": [[x, 0.0], [x + 1200.0, 0.0], [x + 1200.0, 960.0], [x, 960.0]], "closed": true})).unwrap();
        s.execute("pline", &json!({"vertices": [[x + 6.0, 6.0], [x + 1194.0, 6.0], [x + 1194.0, 954.0], [x + 6.0, 954.0]], "closed": true})).unwrap();
        layer(&mut s, "A-ROOM-TAG");
        s.execute("text", &json!({"at": [2400, 1500], "text": "WAREHOUSE", "height": 12})).unwrap();
        s.execute("text", &json!({"at": [x + 500.0, 480.0], "text": "OFFICE", "height": 12})).unwrap();
        let spec = json!({
            "version": 1,
            "units_per_foot": 12,
            "levels": [
                {"name": "L1", "elevation_ft": 0, "height_ft": 20, "ceiling_ft": 18, "region": [-1200, -1200, 6000, 4200], "base": [0, 0]},
                {"name": "L2", "elevation_ft": 20, "height_ft": 12, "ceiling_ft": 9, "region": [x - 1200.0, -1200, x + 2400.0, 2200], "base": [x, 0]}
            ],
            "layers": [
                {"layer": "A-WALL", "role": "wall", "wall_type": "Wall"},
                {"layer": "A-ROOM-TAG", "role": "room_tag"}
            ],
            "wall_types": [{"name": "Wall", "thickness_in": 6, "from": "pairs"}]
        });
        s.execute("bspec.set", &json!({"spec": spec, "replace": true})).unwrap();
        let trace = room_trace_in(&mut s, None).unwrap();
        let names: Vec<&str> = trace.rooms.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["OFFICE"], "{trace:?}");
        let [(name, at, reach)] = trace.beyond_reach.as_slice() else { panic!("{trace:?}") };
        assert_eq!(name, "WAREHOUSE");
        assert!(at.dist(Vec2::new(2400.0, 1500.0)) < 1.0, "{at:?}");
        // across its own plan (7,200" by 5,400"), short of the other one
        assert!(*reach >= 7200.0 && *reach < 8000.0, "{reach}");
        let answer = s.execute("plan.rooms", &json!({"outline": false})).unwrap();
        assert_eq!(answer["beyondReach"][0]["name"], "WAREHOUSE", "{answer}");
        assert_eq!(answer["beyondReach"][0]["reachFt"].as_f64().map(f64::round), Some(612.0), "{answer}");
        let listed = s.execute("rooms.list", &json!({"outline": false})).unwrap();
        assert_eq!(listed["count"], 1, "{listed}");
        assert_eq!(listed["beyondReachCount"], 1, "{listed}");
        assert_eq!(listed["beyondReach"][0]["name"], "WAREHOUSE", "{listed}");
    }

    /// The floor left over round rooms (a 400 × 250 ft outline, a closed office in it, two names
    /// whose rooms don't close) is no one room: the office is traced, and the two names, each
    /// seeing the other in the outline a widened search finds, are reported instead of either
    /// taking the whole floor.
    #[test]
    fn the_floor_left_over_round_rooms_is_no_one_room() {
        let mut s = bordered_room(4800.0, 3000.0, "LOBBY");
        s.execute("pline", &json!({"vertices": [[600, 600], [840, 600], [840, 840], [600, 840]], "closed": true})).unwrap();
        s.execute("text", &json!({"at": [660, 720], "text": "OFFICE", "height": 12})).unwrap();
        s.execute("text", &json!({"at": [3600, 600], "text": "CORRIDOR", "height": 12})).unwrap();
        let trace = room_trace_in(&mut s, None).unwrap();
        let names: Vec<&str> = trace.rooms.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["OFFICE"], "{trace:?}");
        let mut reported: Vec<&str> = trace.beyond_reach.iter().map(|(n, ..)| n.as_str()).collect();
        reported.sort_unstable();
        assert_eq!(reported, ["CORRIDOR", "LOBBY"], "{trace:?}");
    }

    /// A repeated symbol's mark as a print's import makes it: an empty `PDF-SYM-<n>` block
    /// inserted with its mark in a `TAG` attribute at `at`, `h` high.
    fn symbol_mark(s: &mut Session, n: usize, mark: &str, at: (f64, f64), h: f64) {
        use cadaddy_doc::{Attrib, AttribModes, AttribProps, Block, Insert, Space, Text};
        use cadaddy_geom::Vec3;
        let d = s.doc_mut().unwrap();
        let name = format!("PDF-SYM-{n}");
        d.blocks.insert(name.clone(), std::sync::Arc::new(Block::new(&name)));
        let attrib = Attrib {
            tag: "TAG".into(),
            text: Text {
                insert: Vec3::new(at.0, at.1, 0.0),
                align_pt: None,
                height: h,
                value: mark.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::Left,
                valign: cadaddy_doc::VAlign::Baseline,
            },
            invisible: false,
            constant: false,
            prompt: String::new(),
            props: AttribProps::default(),
            multiline: None,
            modes: AttribModes::default(),
        };
        let ins = Insert {
            block: name,
            insert: Vec3::new(at.0, at.1, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![attrib],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).unwrap();
    }

    /// Q6899: a plan whose room tags print a name over a three-digit number (`101`), with
    /// keynotes in two digits (`12`, `23`) by the names and by a note's word, a device's mark cut
    /// in pieces, a tag drawn in a room the plan leaves open, and a mezzanine's tags boxed (the import made symbols of the
    /// boxes) numbered like the set's landscape sheets (`L201`), beside a detail callout's mark.
    fn tag_style_plan() -> Session {
        let mut s = plan_of(&[
            ([0.0, 0.0, 240.0, 180.0], &[("OFFICE", 80.0, 90.0), ("101", 90.0, 80.0)]),
            ([300.0, 0.0, 540.0, 180.0], &[("KITCHEN", 380.0, 90.0), ("103", 395.0, 80.0)]),
            ([600.0, 0.0, 840.0, 180.0], &[("STORAGE", 680.0, 90.0), ("102", 690.0, 80.0)]),
            ([0.0, 240.0, 240.0, 420.0], &[("LOBBY", 80.0, 330.0), ("104", 85.0, 320.0)]),
            // An area no tag names: a note's word by its keynote.
            ([300.0, 240.0, 540.0, 420.0], &[("Varies", 330.0, 330.0)]),
            ([0.0, 480.0, 240.0, 660.0], &[("CLOSET", 80.0, 570.0)]),
            ([300.0, 480.0, 540.0, 660.0], &[("MECHANICAL", 380.0, 570.0)]),
        ]);
        // The keynotes, smaller than the tags: one just over the kitchen's name, one by the note.
        s.execute("text", &json!({"at": [385, 100], "text": "12", "height": 4.6})).unwrap();
        s.execute("text", &json!({"at": [318, 318], "text": "23", "height": 4.6})).unwrap();
        // A device's mark the import cut in pieces (`R- 1-` and `106`): no room's tag.
        s.execute("text", &json!({"at": [700, 40], "text": "R- 1-", "height": 6})).unwrap();
        s.execute("text", &json!({"at": [720, 40], "text": "106", "height": 6})).unwrap();
        // A room drawn open on one side (a counter's line, no wall): its tag traces no outline.
        s.execute("pline", &json!({"vertices": [[600, 420], [600, 240], [840, 240], [840, 420]], "closed": false})).unwrap();
        s.execute("text", &json!({"at": [680, 330], "text": "PREP", "height": 6})).unwrap();
        s.execute("text", &json!({"at": [690, 320], "text": "105", "height": 6})).unwrap();
        // The mezzanine's boxed tags, and a detail callout's mark alone.
        symbol_mark(&mut s, 1, "L201", (90.0, 560.0), 6.0);
        symbol_mark(&mut s, 2, "L202", (395.0, 560.0), 6.0);
        symbol_mark(&mut s, 3, "L203", (470.0, 620.0), 6.0);
        s.doc_mut().unwrap().building_spec =
            Some(json!({"version": 1, "units_per_foot": 12, "sheets": [{"number": "L201"}, {"number": "L202"}, {"number": "L203"}]}).to_string())
                .into();
        s
    }

    #[test]
    fn a_plans_room_tags_number_its_rooms_not_its_keynotes() {
        let mut s = tag_style_plan();
        let trace = room_trace_in(&mut s, None).unwrap();
        let mut rooms: Vec<(String, Option<String>)> = trace.rooms.iter().map(|r| (r.name.clone(), r.number.clone())).collect();
        rooms.sort();
        let want = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), Some(b.to_string()))).collect::<Vec<_>>();
        assert_eq!(
            rooms,
            want(&[("CLOSET", "L201"), ("KITCHEN", "103"), ("LOBBY", "104"), ("MECHANICAL", "L202"), ("OFFICE", "101"), ("STORAGE", "102")]),
            "each room by its tag's number; no keynote numbers a room, a note's word by one is none: {trace:?}"
        );
        // The tag in the room the plan leaves open is still a room: reported with its name, untraced.
        let untraced: Vec<(&str, Option<&str>)> = trace.untraced.iter().map(|r| (r.name.as_str(), r.number.as_deref())).collect();
        assert_eq!(untraced, [("PREP", Some("105"))], "{trace:?}");
        assert!(trace.untraced.iter().all(|r| r.outline.is_empty() && r.area == 0.0));
        let c = &trace.candidates;
        assert_eq!(c.dropped.get("number_not_in_the_plans_room_tag_style"), Some(&2), "{c:?}");
        assert_eq!(c.dropped.get("no_room_word_or_number"), Some(&1), "{c:?}");
    }

    #[test]
    fn the_tag_style_is_the_shapes_most_tags_print() {
        let at = |x: f64, y: f64| Vec2::new(x, y);
        // Four tags in `999`, one with a keynote nearest: the keynote's shape is not the plan's.
        let names = [
            ("OFFICE", at(0.0, 10.0), 6.0),
            ("STORAGE", at(100.0, 10.0), 6.0),
            ("LOBBY", at(200.0, 10.0), 6.0),
            ("KITCHEN", at(300.0, 10.0), 6.0),
            ("DINING", at(400.0, 10.0), 6.0),
        ];
        let numbers = [
            ("101", at(5.0, 0.0), 6.0),
            ("102", at(105.0, 0.0), 6.0),
            ("103", at(205.0, 0.0), 6.0),
            ("104", at(305.0, 0.0), 6.0),
            ("12", at(405.0, 4.0), 4.6),
            ("105", at(405.0, -8.0), 6.0),
        ];
        let shapes = tag_number_shapes(names.iter().copied(), &numbers).unwrap();
        assert_eq!(shapes.into_iter().collect::<Vec<_>>(), ["999"]);
        // Lettered numbers (a mezzanine's) are a shape of their own.
        let more = [("CLOSET", at(0.0, 110.0), 6.0), ("STORAGE", at(100.0, 110.0), 6.0)];
        let lettered = [("L201", at(5.0, 100.0), 6.0), ("L202", at(105.0, 100.0), 6.0)];
        let all: Vec<_> = numbers.iter().chain(&lettered).copied().collect();
        let shapes = tag_number_shapes(names.iter().chain(&more).copied(), &all).unwrap();
        assert_eq!(shapes.into_iter().collect::<Vec<_>>(), ["999", "A999"]);
        // Too few tags (or a note's line with a room word, a legend's): no style read.
        assert!(tag_number_shapes(names.iter().take(2).copied(), &numbers).is_none());
        let legend = [("Hose bibb, see plumbing, kitchen", at(0.0, 10.0), 6.0); 4];
        assert!(tag_number_shapes(legend.iter().copied(), &numbers).is_none());
        // Hostile input: nothing.
        assert!(tag_number_shapes([("OFFICE", at(f64::NAN, 0.0), 6.0)], &[("101", at(0.0, f64::INFINITY), 6.0)]).is_none());
    }
}
