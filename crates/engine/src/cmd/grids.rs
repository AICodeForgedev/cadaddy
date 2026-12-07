//! Structural grids: found on each level's plan, used to line the levels (and their sheets) up,
//! and to place the columns drawn at their intersections.
//!
//! - `grids.detect`: grid bubbles (circles 4"–24" in radius around a short label: `A`, `3`,
//!   `C.1`; or block references holding such a circle or a hexagon, labelled by an attribute or
//!   a text, as the parts library's `G_GRID_BUBBLE_050/075/HEX` are) and the grid line touching
//!   each (the longest line, or straight run of a polyline, with an end at the bubble), per
//!   level; bubbles at both ends of one line are one grid. And their intersections, labelled
//!   `A-1` (letters first). A level on its own sheet (`sheet`) is read from that drawing. A
//!   level whose region holds several sheets of the set (its plan and the other trades' copies
//!   of it, each repeating the grid) is read from its own architectural plan only: the set's
//!   sheet link of discipline `discipline` (default `A`) for that level, its view when it has
//!   one; without such a link, the other disciplines' sheets in its region are left out.
//!   A grid's line points through its bubble's centre (a wall or building face ending beside
//!   the bubble is not it); two lines of one label close together (a section mark carrying a
//!   grid's letter) go by the bubble standing in its row of grid bubbles, then by the plan's
//!   grid dimension strings. Each level's grid spacings are checked against its dimension
//!   strings (`dimensionChecks`) and its grids against every other sheet showing the level, each
//!   fitted onto it by the intersections (`otherSheets`, `offByOtherSheets`): any over 1" off
//!   is reported (fix-grid-detect-wrong-rows). `model.build`'s grid carries the dimension checks.
//! - `levels.align {reference?, discipline?, apply?}`: each level's intersections matched by
//!   label with the reference level's give its scale and offset (`q ≈ s·p + t`): the fit most of
//!   them agree with within 1", each two seeding one, so a tag read as a bubble or a label read
//!   off the neighbouring line is left out of it and named. Applied, every level's base point
//!   becomes its point of the same grid intersection, so the levels stack exactly (a level on its
//!   own sheet gets its base in that sheet's coordinates); a level drawn at another scale is
//!   reported and left (levels share one drawing scale), and so is one whose fit can't be
//!   trusted (fewer than 2 intersections in common that agree within 1", or two fits that
//!   agree equally well).
//! - `grids.columns {level, apply?}`: the column outlines (closed outlines and circles up to 4'
//!   across, on structural or column layers) centred on the level's grid intersections, into
//!   the spec's `columns` with the outline they came from and status `rule`; `model.build`
//!   stands them up through their storeys.

use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, RawTag, Space};
use cadaddy_geom::{Polyline, Vec2};
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, GridColumn, Role, level_at};
use serde_json::{Value, json};
use std::sync::Arc;

use super::bspec::{current, plan_objects};
use super::perceive::{texts, units_per_inch};
use super::*;
use crate::{Result, Session};

/// Bubbles, lines and columns looked at, at most (hostile drawings).
const MAX_ITEMS: usize = 10_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("grids.detect", "Detect Grids", run_detect)
            .params("{level?: name, discipline?: the plan read on a level of several sheets (default A)} → {levels: [{level, sheet?: the level's own drawing, plan?: [the sheet numbers read], note?, grids: [{label, from, to, bubble}], intersections: [{label, at}], dimensionChecks?: [{grids, drawn_in, dimension_in, off_in, text}]: grid spacings over 1\" off the plan's dimension strings, otherSheets?: [{sheet, matched, agreeing, off: [{label, off_in}], note?}]: the level's other sheets' grids fitted onto its plan, offByOtherSheets?: [{label, sheets, off_in}]: grids two or more of them put over 1\" off}]}")
            .noundo(),
        CommandSpec::new("levels.align", "Align Levels by Grids", run_align).params(
            "{reference?: level (default the first with grids), discipline?: the plan each level is read from when its region holds several sheets (default A), apply?: bool (set each level's base point to its point of a common grid intersection; levels on their own sheet are read from it and get their base in its coordinates; the fit is the one most intersections agree with within 1\", the others left out and named; a level with fewer than 2 that agree, or two fits that agree equally, is left, with a note)} → {reference, levels: [{level, sheet?, plan?, matched, agreeing?, scale, offset: to the reference, residual, base?, left_out?, note?}]}",
        ),
        CommandSpec::new("grids.columns", "Columns at Grids", run_columns).params(
            "{level: name (drawn in this drawing), to_level?: name, apply?: bool (into the spec's columns, replacing the level's)} → {columns: [{grid, at, size_in, round, source: the outline's handle, status: rule}]}",
        ),
    ]
}

/// A grid line and its label.
#[derive(Clone, Debug)]
struct Grid {
    label: String,
    a: Vec2,
    b: Vec2,
    bubble: Vec2,
    /// Its line is drawn (a line or polyline run from its bubble); else laid across its row of
    /// bubbles (a dashed grid's pieces too short to be its line).
    drawn: bool,
    /// How far its bubble stands off its line (drawing units; 0 on it): a bubble the drafter
    /// moved aside on a jogged leader, and what put the line elsewhere than through the bubble.
    bubble_off: f64,
    off_by: Option<&'static str>,
}

/// A bubble's line reached by its leader ([`leader_line`]).
const BY_LEADER: &str = "leader";
/// A bubble's line where the dimension strings and the level's other sheets put it
/// ([`settle_displaced`]).
const BY_DIMENSIONS: &str = "dimensions and other sheets";

/// A grid label: 1–4 letters, digits and dots (`A`, `12`, `C.1`, `AA`).
fn grid_label(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty()
        && t.len() <= 4
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
        && t.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
}

/// A grid bubble: its centre, radius and label.
#[derive(Clone)]
struct Bubble {
    at: Vec2,
    r: f64,
    label: String,
}

/// The grid bubbles of a set of objects: circles 4"–24" in radius around a grid label, and block
/// references whose block holds a circle or a closed polygon (a hexagon) of that size, labelled
/// by an attribute, a text in the block or a text over it.
fn bubbles(d: &Drawing, ents: &[&Arc<Entity>], k: f64) -> Vec<Bubble> {
    let notes = texts(ents);
    // A bubble is about 3/8"-5/8" on paper: up to 8' radius at 1/16" (a whole floor on a small sheet).
    let size = |r: f64| r >= 4.0 * k && r <= 96.0 * k;
    let over = |o: Vec2, r: f64| notes.iter().find(|(_, t, at, _)| at.dist(o) <= r && grid_label(t)).map(|(_, t, _, _)| t.trim().to_string());
    let mut out = Vec::new();
    for e in ents {
        if out.len() >= MAX_ITEMS {
            break;
        }
        match &e.kind {
            EntityKind::Circle(c) => {
                let (o, r) = (c.center.xy(), c.radius);
                if let Some(label) = over(o, r).filter(|_| size(r)) {
                    out.push(Bubble { at: o, r, label });
                }
            }
            // A circle a PDF drew as a path: a polyline whose points are all on one circle and go
            // most of the way round (an arc of a door swing does not).
            EntityKind::LwPolyline(pl) if pl.vertices.len() >= 12 => {
                let pts: Vec<Vec2> = pl.vertices.iter().map(|v| v.p).collect();
                let Some((o, r)) = round_path(&pts) else { continue };
                if let Some(label) = over(o, r).filter(|_| size(r)) {
                    out.push(Bubble { at: o, r, label });
                }
            }
            EntityKind::Insert(i) => {
                let Some(blk) = d.block(&i.block) else { continue };
                let m = i.transform(blk.base.xy());
                let sc = m.det().abs().sqrt();
                if !sc.is_finite() || sc <= 0.0 {
                    continue;
                }
                // Every round shape of the block: a symbol the PDF import made of a repeated group
                // holds several bubbles (two grids' bubbles and their leaders).
                let shapes: Vec<(Vec2, f64)> = blk
                    .entities
                    .iter()
                    .take(64)
                    .filter_map(|be| match &be.kind {
                        EntityKind::Circle(c) => Some((c.center.xy(), c.radius)),
                        EntityKind::LwPolyline(pl) if pl.closed && (5..=12).contains(&pl.vertices.len()) => {
                            // Its corners once each: a closing corner drawn twice pulls the mean off.
                            let ring = distinct_ring(&pl.vertices.iter().map(|v| v.p).collect::<Vec<_>>());
                            (ring.len() >= 3).then(|| {
                                let c = ring.iter().fold(Vec2::new(0.0, 0.0), |a, p| a + *p) * (1.0 / ring.len() as f64);
                                (c, ring.iter().map(|p| p.dist(c)).fold(0.0, f64::max))
                            })
                        }
                        // A circle drawn as a path, made a symbol block by the PDF import.
                        EntityKind::LwPolyline(pl) if pl.vertices.len() > 12 => round_path(&pl.vertices.iter().map(|v| v.p).collect::<Vec<_>>()),
                        _ => None,
                    })
                    .map(|(c, r)| (m.apply(c), r * sc))
                    .filter(|&(_, r)| size(r))
                    .collect();
                let one = shapes.len() == 1;
                for (o, r) in shapes {
                    // One shape: the block's own label (an attribute, a text in it) or a text over it;
                    // several: each by the text over it.
                    let own = || {
                        i.attribs.iter().map(|a| a.text.value.trim()).find(|t| grid_label(t)).map(str::to_string).or_else(|| {
                            blk.entities.iter().take(64).find_map(|be| match &be.kind {
                                EntityKind::Text(t) if grid_label(&t.value) => Some(t.value.trim().to_string()),
                                _ => None,
                            })
                        })
                    };
                    let label = if one { own().or_else(|| over(o, r)) } else { over(o, r) };
                    if let Some(label) = label {
                        out.push(Bubble { at: o, r, label });
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The grid bubbles among some objects: each one's centre, radius and label. A bubble's grid line
/// (10' or more) ends at it and points through its centre; or it stands in a row of bubbles of
/// its family, each label once, in sequence (a dashed grid's pieces are too short to be its line). `strict` (an electrical plan, whose circuit and leader lines end
/// at its devices the same way): its line, and its row or the sheet's grids found so (the other
/// end of one of theirs, or past them on a grid square to theirs). A device reader must not take a grid's label (`A`, `C`,
/// `F`) for a device's type mark.
pub(crate) fn grid_bubbles(d: &Drawing, ents: &[&Arc<Entity>], k: f64, strict: bool) -> Vec<(Vec2, f64, String)> {
    let found = bubbles(d, ents, k);
    if found.is_empty() {
        return Vec::new();
    }
    let lines = grid_lines(ents, k);
    let pointed = |b: &Bubble| pointing(&lines, b).is_some();
    let family = |l: &str| l.chars().next().is_some_and(|c| c.is_ascii_digit());
    // A grid's row: bubbles of its family on one line across or down, each label once (a
    // corridor's alternating fixture marks, `E G E G`, repeat theirs), three of them in sequence
    // along it (`A B C`, `1 2 3`; a stacked plan's fixtures lined up floor over floor are not).
    let in_row = |b: &Bubble| {
        let row = |same: &dyn Fn(&Bubble) -> bool, along: &dyn Fn(Vec2) -> f64| {
            let mut labels: Vec<(String, Vec2)> = Vec::new();
            for o in found.iter().filter(|o| same(o) && family(&o.label) == family(&b.label)) {
                let l = o.label.to_ascii_uppercase();
                // The same bubble drawn twice is one.
                if !labels.iter().any(|(m, p)| *m == l && p.dist(o.at) <= 0.5 * b.r) {
                    labels.push((l, o.at));
                }
            }
            let distinct: std::collections::BTreeSet<&str> = labels.iter().map(|(l, _)| l.as_str()).collect();
            if distinct.len() < 3 || distinct.len() != labels.len() {
                return false;
            }
            labels.sort_by(|x, y| along(x.1).total_cmp(&along(y.1)));
            let ords: Vec<i64> = labels.iter().filter_map(|(l, _)| grid_ordinal(l)).collect();
            ords.windows(3).any(|w| {
                let (d1, d2) = (w[1] - w[0], w[2] - w[1]);
                d1 == d2 && d1.abs() == 1
            })
        };
        row(&|o: &Bubble| (o.at.x - b.at.x).abs() <= 0.5 * b.r, &|p: Vec2| p.y)
            || row(&|o: &Bubble| (o.at.y - b.at.y).abs() <= 0.5 * b.r, &|p: Vec2| p.x)
    };
    if !strict {
        return found.iter().filter(|b| pointed(b) || in_row(b)).map(|b| (b.at, b.r, b.label.clone())).collect();
    }
    // On an electrical plan, the bubbles both tests hold for are the sheet's grids; a bubble its
    // line points through that isn't in such a row (a partial plan shows one grid of its family,
    // or a row cut off) is still a grid's when those grids say so (fix-grid-bubble-as-fixture).
    let sure: Vec<(&Bubble, Vec2, Vec2)> =
        found.iter().filter(|b| in_row(b)).filter_map(|b| pointing(&lines, b).map(|(a, c)| (b, a, c))).take(MAX_ITEMS).collect();
    found
        .iter()
        .filter(|b| match pointing(&lines, b) {
            None => false,
            Some(line) => in_row(b) || other_end_of_a_grid(b, line, &sure) || beyond_the_grids(b, line, &sure),
        })
        .map(|b| (b.at, b.r, b.label.clone()))
        .collect()
}

/// Which of `points` (a device's read point and mark, drawing units; `k` units an inch) stand at a
/// grid bubble of that label: a bubble round the point labelled so that a grid line (10' or more)
/// ends at and points through, or one in a row of its family ([`grid_bubbles`], not strict: the
/// device stands outside the building with no circuit, so no wire of its ends there). The build
/// leaves out only such marks, not every device outside the building
/// (fix-grid-bubble-as-fixture-rw1).
pub(crate) fn at_grid_bubbles(d: &Drawing, points: &[(Vec2, String)], k: f64) -> Vec<bool> {
    if points.is_empty() || !(k.is_finite() && k > 0.0) {
        return vec![false; points.len()];
    }
    // A bubble is 96" in radius at most: what stands within that and a little of the point.
    let reach = 120.0 * k;
    let near = |e: &Entity, p: Vec2| {
        let close = |q: Vec2| q.dist(p) <= reach;
        match &e.kind {
            EntityKind::Line(l) => close(l.a.xy()) || close(l.b.xy()),
            EntityKind::LwPolyline(pl) => pl.vertices.iter().take(MAX_ITEMS).any(|v| close(v.p)) || pl.vertices.last().is_some_and(|v| close(v.p)),
            EntityKind::Circle(c) => close(c.center.xy()),
            EntityKind::Text(t) => close(t.insert.xy()),
            EntityKind::MText(t) => close(t.insert.xy()),
            EntityKind::Insert(i) => close(i.insert.xy()),
            _ => false,
        }
    };
    let mut around: Vec<Vec<&Arc<Entity>>> = vec![Vec::new(); points.len()];
    for e in d.model.iter() {
        for ((p, _), ents) in points.iter().zip(around.iter_mut()) {
            if ents.len() < MAX_ITEMS && near(e, *p) {
                ents.push(e);
            }
        }
    }
    points
        .iter()
        .zip(around)
        .map(|((p, label), ents)| {
            !label.trim().is_empty()
                && grid_bubbles(d, &ents, k, false).iter().any(|(o, r, l)| l.eq_ignore_ascii_case(label.trim()) && o.dist(*p) <= 1.3 * r)
        })
        .collect()
}

/// The longest line (10' or more) with an end at bubble `b` that points through its centre, its
/// end at the bubble first.
fn pointing(lines: &[(Vec2, Vec2)], b: &Bubble) -> Option<(Vec2, Vec2)> {
    lines
        .iter()
        .filter(|(a, c)| {
            let near = a.dist(b.at).min(c.dist(b.at));
            let len = a.dist(*c);
            near <= 1.3 * b.r && len > 1e-9 && ((*c - *a).cross(b.at - *a)).abs() / len <= GRID_THROUGH * b.r
        })
        .max_by(|x, y| x.0.dist(x.1).total_cmp(&y.0.dist(y.1)))
        .map(|&(a, c)| if a.dist(b.at) <= c.dist(b.at) { (a, c) } else { (c, a) })
}

/// How far `p` stands off the line through `a` and `b`.
fn off_line(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let len = a.dist(b);
    if len > 1e-12 { (b - a).cross(p - a).abs() / len } else { p.dist(a) }
}

/// Straight pieces read at most for leaders and dashed grid lines.
const MAX_SEGMENTS: usize = 400_000;

/// The straight pieces of some objects: lines and the straight segments of open polylines (a
/// dashed grid line's dashes, a bubble's leader, whole grid lines).
fn segments(ents: &[&Arc<Entity>]) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for e in ents {
        if out.len() >= MAX_SEGMENTS {
            break;
        }
        match &e.kind {
            EntityKind::Line(l) => out.push((l.a.xy(), l.b.xy())),
            EntityKind::LwPolyline(pl) if !pl.closed => {
                for w in pl.vertices.windows(2).take(MAX_ITEMS) {
                    if let [v, u] = w
                        && v.bulge.abs() <= 1e-9
                        && v.p.dist(u.p) > 1e-9
                    {
                        out.push((v.p, u.p));
                    }
                }
            }
            _ => {}
        }
    }
    out.retain(|(a, b)| a.is_finite() && b.is_finite() && a.dist(*b) > 1e-9);
    out
}

/// A bubble's leader is this many pieces at most ...
const MAX_LEADER_PIECES: usize = 3;
/// ... and this many bubble radii long at most, all told.
const MAX_LEADER_RADII: f64 = 6.0;
/// A dashed grid line's gaps are this long at most (inches).
const MAX_DASH_GAP_IN: f64 = 48.0;

/// The stretches (`t0`, `t1` along unit `u` from `p`) where the pieces of `segs` lying on the line
/// through `p` (parallel and within 1" of it, `k` units an inch; not those of `skip`) run on with gaps of at most
/// [`MAX_DASH_GAP_IN`]: a dashed grid line's dashes make one stretch, as a whole line does.
fn runs_on(p: Vec2, u: Vec2, segs: &[(Vec2, Vec2)], skip: &[usize], k: f64) -> Vec<(f64, f64)> {
    let mut iv: Vec<(f64, f64)> = segs
        .iter()
        .enumerate()
        .filter(|(i, _)| !skip.contains(i))
        .map(|(_, s)| s)
        .filter(|(a, b)| {
            let v = *b - *a;
            u.cross(v).abs() <= 1e-3 * v.len() && u.cross(*a - p).abs() <= k && u.cross(*b - p).abs() <= k
        })
        .map(|(a, b)| {
            let (s, t) = ((*a - p).dot(u), (*b - p).dot(u));
            (s.min(t), s.max(t))
        })
        .collect();
    iv.sort_by(|x, y| x.0.total_cmp(&y.0));
    let gap = MAX_DASH_GAP_IN * k;
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (s, t) in iv {
        match out.last_mut() {
            Some(last) if s <= last.1 + gap => last.1 = last.1.max(t),
            _ => out.push((s, t)),
        }
    }
    out
}

/// The grid line a bubble's leader reaches: a chain of up to [`MAX_LEADER_PIECES`] short straight
/// pieces (all told [`MAX_LEADER_RADII`] radii at most) from the bubble's edge, ending where a grid
/// line 10' or more starts (one line, or dashes in a row) that runs away from the bubble and does
/// not point through its centre: the drafter moved the bubble aside on a jog. Its ends, the
/// leader's end first. None for a bubble whose line points through it ([`pointing`]'s case).
fn leader_line(b: &Bubble, segs: &[(Vec2, Vec2)], k: f64) -> Option<(Vec2, Vec2)> {
    if !(k.is_finite() && k > 0.0 && b.r > 0.0) {
        return None;
    }
    let (tol, max_len, edge) = (0.15 * b.r, MAX_LEADER_RADII * b.r, 1.3 * b.r);
    // Leaders so far: the pieces used, where it ends, how long it is.
    let mut todo: Vec<(Vec<usize>, Vec2, f64)> = segs
        .iter()
        .enumerate()
        .filter_map(|(i, &(a, c))| {
            let len = a.dist(c);
            let out = if a.dist(b.at) <= edge && c.dist(b.at) > edge {
                c
            } else if c.dist(b.at) <= edge && a.dist(b.at) > edge {
                a
            } else {
                return None;
            };
            (len <= max_len).then(|| (vec![i], out, len))
        })
        .take(16)
        .collect();
    let mut looked = 0usize;
    while !todo.is_empty() && looked < 64 {
        let mut next = Vec::new();
        for (used, p, len) in todo {
            looked += 1;
            // Pieces starting at the leader's end: a grid line's first dash (or whole line), or
            // the leader's next piece.
            let from_p: Vec<(usize, Vec2)> = segs
                .iter()
                .enumerate()
                .filter(|(i, _)| !used.contains(i))
                .filter_map(|(i, &(a, c))| {
                    if a.dist(p) <= tol {
                        Some((i, c))
                    } else if c.dist(p) <= tol {
                        Some((i, a))
                    } else {
                        None
                    }
                })
                .take(16)
                .collect();
            for &(i, far) in &from_p {
                let u = (far - p).normalized();
                if !u.is_finite() {
                    continue;
                }
                let run = runs_on(p, u, segs, &used, k).into_iter().find(|&(s, t)| s >= -tol && s <= tol && t >= 120.0 * k);
                if let Some((_, t)) = run {
                    let q = p + u * t;
                    // Away from the bubble, and not through it (then its line ends at it).
                    if (b.at - p).dot(u) <= b.r && off_line(b.at, p, q) > GRID_THROUGH * b.r && off_line(b.at, p, q) <= max_len {
                        return Some((p, q));
                    }
                    continue;
                }
                let more = segs.get(i).map_or(f64::INFINITY, |(a, c)| a.dist(*c));
                if used.len() < MAX_LEADER_PIECES && len + more <= max_len && far.dist(b.at) > edge {
                    let mut u2 = used.clone();
                    u2.push(i);
                    next.push((u2, far, len + more));
                }
            }
        }
        todo = next;
    }
    None
}

/// A led grid line is at least this share of its row's grid lines' length.
const LED_ROW_SHARE: f64 = 0.2;

/// Whether the line `p`–`q` a bubble's leader reaches is drawn like its row's grids: at least
/// [`LED_ROW_SHARE`] of the median length of the lines of the nearest grid bubbles in its row (the
/// same family, beside it across the line's direction), each measured from its own bubble (a line
/// ending at it, or a whole line or dashes starting by it). False when fewer than two of them show
/// a line (a grid's bubble stands in a row of grids).
fn like_its_row(b: &Bubble, (p, q): (Vec2, Vec2), all: &[Bubble], lines: &[(Vec2, Vec2)], segs: &[(Vec2, Vec2)], k: f64) -> bool {
    let u = (q - p).normalized();
    if !u.is_finite() {
        return false;
    }
    let family = |l: &str| l.chars().next().is_some_and(|c| c.is_ascii_digit());
    let mut row: Vec<&Bubble> = all
        .iter()
        .filter(|o| {
            !o.label.eq_ignore_ascii_case(&b.label)
                && family(&o.label) == family(&b.label)
                && model_grid_label(&o.label)
                && ((o.at - b.at).dot(u)).abs() <= 2.0 * b.r
                && o.at.dist(b.at) > b.r
        })
        .collect();
    row.sort_by(|x, y| x.at.dist(b.at).total_cmp(&y.at.dist(b.at)));
    let mut lens: Vec<f64> = row
        .into_iter()
        .take(4)
        .filter_map(|o| {
            if let Some((a, c)) = pointing(lines, o) {
                return Some(a.dist(c));
            }
            // Its line on the same side as the led one, starting within a few radii of it.
            runs_on(o.at, u, segs, &[], k)
                .into_iter()
                .find(|&(s, t)| s <= MAX_LEADER_RADII * o.r && t >= 120.0 * k + s.max(0.0))
                .map(|(s, t)| t - s.max(0.0))
        })
        .collect();
    if lens.len() < 2 {
        return false;
    }
    lens.sort_by(f64::total_cmp);
    let mid = lens.get(lens.len() / 2).copied().unwrap_or(0.0);
    p.dist(q) >= LED_ROW_SHARE * mid
}

/// A bubble at the other end of a grid line the sheet's grids (`sure`) label: the line pointing
/// through it runs to a grid bubble of the same label (a grid bubbled at both ends, the row at
/// this end cut off).
fn other_end_of_a_grid(b: &Bubble, (_, far): (Vec2, Vec2), sure: &[(&Bubble, Vec2, Vec2)]) -> bool {
    sure.iter()
        .any(|(s, ..)| !std::ptr::eq(*s, b) && s.label.eq_ignore_ascii_case(&b.label) && far.dist(s.at) <= 1.3 * s.r && s.at.dist(b.at) > 2.0 * s.r)
}

/// Grid bubbles of one sheet differ in size by at most this share.
const SAME_SIZE: f64 = 0.15;

/// A bubble beyond the sheet's grids (`sure`) on a grid of the other direction: its size theirs,
/// its line square to theirs and crossing their span, and the bubble outside the outermost of them
/// (a grid's bubble stands past the grids it crosses; a device a wire ends at stands among them).
fn beyond_the_grids(b: &Bubble, (near, far): (Vec2, Vec2), sure: &[(&Bubble, Vec2, Vec2)]) -> bool {
    let v = far - near;
    let lv = v.len();
    if !(lv.is_finite() && lv > 1e-9) {
        return false;
    }
    let v = v * (1.0 / lv);
    // The grids square to this one, of its size: their direction `u` and lines.
    let across: Vec<(Vec2, &Bubble, Vec2, Vec2)> = sure
        .iter()
        .filter(|(s, ..)| (s.r - b.r).abs() <= SAME_SIZE * s.r)
        .filter_map(|&(s, a, c)| {
            let w = c - a;
            let lw = w.len();
            (lw > 1e-9 && (w * (1.0 / lw)).dot(v).abs() <= 0.02).then(|| (w * (1.0 / lw), s, a, c))
        })
        .collect();
    let Some(&(u, ..)) = across.first() else { return false };
    let n = Vec2::new(-u.y, u.x);
    // Along their direction the grids span from their lines' lowest end to their highest; across
    // it they stand from the first grid to the last.
    let (mut lo, mut hi, mut first, mut last) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for (_, s, a, c) in across.iter().filter(|(w, ..)| w.dot(u).abs() >= 0.98) {
        for p in [s.at, *a, *c] {
            lo = lo.min(p.dot(u));
            hi = hi.max(p.dot(u));
        }
        first = first.min(s.at.dot(n));
        last = last.max(s.at.dot(n));
    }
    let (t, x) = (b.at.dot(u), b.at.dot(n));
    t >= lo && t <= hi && (x < first - b.r || x > last + b.r)
}

/// A grid label's place in its sequence: a number's value, a letter's place in the alphabet grids
/// use (no I, no O); none for one between grids (`F.3`) or of more letters.
fn grid_ordinal(label: &str) -> Option<i64> {
    let l = label.trim();
    if !l.is_empty() && l.len() <= 3 && l.chars().all(|c| c.is_ascii_digit()) {
        return l.parse().ok();
    }
    let mut chars = l.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    let c = c.to_ascii_uppercase();
    if !c.is_ascii_uppercase() || c == 'I' || c == 'O' {
        return None;
    }
    let skipped = i64::from(c > 'I') + i64::from(c > 'O');
    Some(i64::from(c as u8 - b'A') - skipped)
}

/// A grid line points through its bubble's centre: off it by at most this share of its radius.
const GRID_THROUGH: f64 = 0.25;

/// The points of a closed path once each: a repeated point, and the last one where it is the
/// first again (a PDF closes a circle's path by drawing its first point a second time).
fn distinct_ring(pts: &[Vec2]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_none_or(|q| q.dist(*p) > 1e-9) {
            out.push(*p);
        }
    }
    while out.len() > 1 && out.first().zip(out.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9) {
        out.pop();
    }
    out
}

/// The centre and radius of a path drawn as a circle: every point within 6% of one radius from
/// the centre and the points going at least 300° round it. The circle is fitted to the points by
/// least squares, so neither the path's closing point (its first one drawn again) nor points
/// spaced unevenly round it pull the centre off (Q6837: the mean of a 27-point path put a grid
/// bubble's centre, and the dashed grid laid through it, 0.94" off the drawn line).
pub(crate) fn round_path(pts: &[Vec2]) -> Option<(Vec2, f64)> {
    let ps = distinct_ring(pts);
    if ps.len() < 3 {
        return None;
    }
    let n = ps.len() as f64;
    let m = ps.iter().fold(Vec2::new(0.0, 0.0), |a, p| a + *p) * (1.0 / n);
    // The algebraic circle fit about the points' mean: (u − a)² + (v − b)² = r².
    let (mut suu, mut suv, mut svv, mut suuu, mut svvv, mut suvv, mut svuu) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in &ps {
        let (u, v) = (p.x - m.x, p.y - m.y);
        suu += u * u;
        suv += u * v;
        svv += v * v;
        suuu += u * u * u;
        svvv += v * v * v;
        suvv += u * v * v;
        svuu += v * u * u;
    }
    let det = suu * svv - suv * suv;
    if det.is_nan() || det.abs() <= 1e-12 * (suu + svv).powi(2) {
        return None;
    }
    let (bu, bv) = (0.5 * (suuu + suvv), 0.5 * (svvv + svuu));
    let (a, b) = ((bu * svv - bv * suv) / det, (bv * suu - bu * suv) / det);
    let o = m + Vec2::new(a, b);
    let rs: Vec<f64> = ps.iter().map(|p| p.dist(o)).collect();
    let r = rs.iter().sum::<f64>() / n;
    if !(r.is_finite() && r > 0.0 && o.x.is_finite() && o.y.is_finite()) || rs.iter().any(|x| (x - r).abs() > 0.06 * r) {
        return None;
    }
    let mut angles: Vec<f64> = ps.iter().map(|p| (p.y - o.y).atan2(p.x - o.x)).collect();
    angles.sort_by(f64::total_cmp);
    let (Some(first), Some(last)) = (angles.first().copied(), angles.last().copied()) else { return None };
    let gap = angles.windows(2).map(|w| w[1] - w[0]).chain([first + std::f64::consts::TAU - last]).fold(0.0, f64::max);
    (gap <= std::f64::consts::TAU / 6.0).then_some((o, r))
}

/// Lines, and the straight runs of open polylines (collinear segments joined), 10' long or more.
fn grid_lines(ents: &[&Arc<Entity>], k: f64) -> Vec<(Vec2, Vec2)> {
    let mut out: Vec<(Vec2, Vec2)> = Vec::new();
    let mut push = |a: Vec2, b: Vec2| {
        if a.dist(b) >= 120.0 * k && out.len() < MAX_ITEMS * 10 {
            out.push((a, b));
        }
    };
    for e in ents {
        match &e.kind {
            EntityKind::Line(l) => push(l.a.xy(), l.b.xy()),
            EntityKind::LwPolyline(pl) if !pl.closed => {
                let mut run: Option<(Vec2, Vec2)> = None;
                for w in pl.vertices.windows(2).take(MAX_ITEMS) {
                    let [v, u] = w else { continue };
                    if v.bulge.abs() > 1e-9 || v.p.dist(u.p) < 1e-9 {
                        if let Some((a, b)) = run.take() {
                            push(a, b);
                        }
                        continue;
                    }
                    run = match run {
                        Some((a, b)) if (b - a).cross(u.p - b).abs() <= 1e-6 * a.dist(b) * b.dist(u.p) && (b - a).dot(u.p - b) > 0.0 => {
                            Some((a, u.p))
                        }
                        Some((a, b)) => {
                            push(a, b);
                            Some((v.p, u.p))
                        }
                        None => Some((v.p, u.p)),
                    };
                }
                if let Some((a, b)) = run {
                    push(a, b);
                }
            }
            _ => {}
        }
    }
    out
}

/// The short straight pieces of a set of objects (a dashed line's dashes: lines 1" to 10' long).
fn dash_pieces(ents: &[&Arc<Entity>], k: f64) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for e in ents {
        if out.len() >= MAX_ITEMS * 20 {
            break;
        }
        let piece = match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            EntityKind::LwPolyline(pl) if !pl.closed && pl.vertices.len() == 2 && pl.vertices.iter().all(|v| v.bulge.abs() <= 1e-9) => {
                pl.vertices.first().zip(pl.vertices.last()).map(|(a, b)| (a.p, b.p))
            }
            _ => None,
        };
        if let Some((a, b)) = piece.filter(|(a, b)| a.dist(*b) >= k && a.dist(*b) < 120.0 * k) {
            out.push((a, b));
        }
    }
    out
}

/// Fewest dashes in line for a dashed grid to be set on them.
const MIN_GRID_DASHES: usize = 3;

/// The drawn place of a dashed grid laid through its bubble `o` (radius `r`) along `a`–`b`: the
/// line of the dashes beyond the bubble that run along it within [`GRID_THROUGH`] of its radius,
/// at least [`MIN_GRID_DASHES`] of them on one line (within 1/32"), the most so; the offset to it.
/// A bubble is not always drawn centred on its grid line (Q6837: 0.15" off on a set's floor plan);
/// the grid is where its line is drawn.
fn dashed_offset(dashes: &[(Vec2, Vec2)], o: Vec2, r: f64, a: Vec2, b: Vec2, reach: f64, k: f64) -> Option<Vec2> {
    let len = a.dist(b);
    if len <= 1e-9 {
        return None;
    }
    let u = (b - a) * (1.0 / len);
    let n = Vec2::new(-u.y, u.x);
    let mut offs: Vec<f64> = dashes
        .iter()
        .filter(|(p, q)| {
            let v = *q - *p;
            let l = v.len();
            l > 1e-9 && u.cross(v).abs() <= 1e-3 * l && {
                let (sp, sq) = ((*p - o).dot(u), (*q - o).dot(u));
                sp.min(sq).abs().min(sp.max(sq).abs()) > r && sp.abs().max(sq.abs()) <= reach
            }
        })
        .map(|(p, q)| ((*p - o).dot(n) + (*q - o).dot(n)) / 2.0)
        .filter(|d| d.abs() <= GRID_THROUGH * r)
        .collect();
    offs.sort_by(f64::total_cmp);
    let tol = k / 32.0;
    let (mut best, mut at) = (0usize, 0.0);
    for (i, d) in offs.iter().enumerate() {
        let group: Vec<f64> = offs.iter().skip(i).take_while(|e| **e - d <= tol).copied().collect();
        if group.len() > best {
            best = group.len();
            at = group.iter().sum::<f64>() / group.len() as f64;
        }
    }
    (best >= MIN_GRID_DASHES).then_some(n * at)
}

/// Whether the line `a`–`b` lies along grid `g`: parallel, and within 1" of its line.
fn along(g: &Grid, a: Vec2, b: Vec2, k: f64) -> bool {
    let r = g.b - g.a;
    let (lr, ls) = (r.len(), a.dist(b));
    if lr < 1e-12 || ls < 1e-12 {
        return false;
    }
    let off = |p: Vec2| (p - g.a).cross(r).abs() / lr;
    r.cross(b - a).abs() <= 1e-3 * lr * ls && off(a) <= k && off(b) <= k
}

/// The grids of a set of objects.
fn grids(d: &Drawing, ents: &[&Arc<Entity>], k: f64) -> Vec<Grid> {
    grids_with(d, ents, k, false, false)
}

/// [`grids`]; `placing`: for putting views onto a plan, each grid's direction from its row of
/// bubbles first and its line across the whole plan (not the line as drawn). `one_floor`: a
/// whole floor's plan, where a grid has a bubble at each end at most (a label on more is a tag:
/// window tags, section marks).
fn grids_with(d: &Drawing, ents: &[&Arc<Entity>], k: f64, placing: bool, one_floor: bool) -> Vec<Grid> {
    let lines = grid_lines(ents, k);
    let dashes = dash_pieces(ents, k);
    let segs = std::cell::OnceCell::new();
    let mut out: Vec<Grid> = Vec::new();
    let mut all = bubbles(d, ents, k);
    if one_floor {
        let mut n: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for b in &all {
            *n.entry(b.label.to_ascii_uppercase()).or_default() += 1;
        }
        all.retain(|b| n.get(&b.label.to_ascii_uppercase()).is_some_and(|c| *c <= 2));
    }
    // How far the bubbles spread: a grid drawn from its bubble alone spans that much each way.
    let spread = cadaddy_geom::Bounds2::from_points(all.iter().map(|x| x.at));
    let reach = if spread.is_empty() { 120.0 * k } else { (spread.max - spread.min).len().max(120.0 * k) };
    for bubble in all.iter() {
        let Bubble { at: o, r, label } = bubble.clone();
        // The longest line with an end on (or in) the bubble that points through its centre: a
        // wall, a building face or another grid's line ending beside the bubble is not its line
        // (fix-grid-detect-wrong-rows: such a line put a grid 13-39" off where it is drawn).
        let touching = pointing(&lines, bubble);
        // A dashed grid line is pieces too short to be a line: its direction is across its row of
        // bubbles (a row across the top marks vertical grids, a column down the side horizontal).
        // The nearest bubble of the same family (numbers, or letters) lies along the row: a row
        // across marks vertical grids, a column horizontal ones. Two views side by side repeat
        // the labels far off; the nearest is the view's own.
        let from_row = || {
            let family = |l: &str| l.chars().next().is_some_and(|c| c.is_ascii_digit());
            let next = all
                .iter()
                .filter(|x| x.at.dist(o) > r && family(&x.label) == family(&label) && !x.label.eq_ignore_ascii_case(&label))
                .min_by(|a, b| a.at.dist(o).total_cmp(&b.at.dist(o)))?;
            let d = next.at - o;
            if d.x.abs() >= d.y.abs() {
                Some((Vec2::new(o.x, o.y + reach), Vec2::new(o.x, o.y - reach)))
            } else {
                Some((Vec2::new(o.x + reach, o.y), Vec2::new(o.x - reach, o.y)))
            }
        };
        // No line ends at the bubble: the drafter may have moved it aside on a short jogged
        // leader, and its line is the grid line the leader reaches, along its row's direction
        // (fix-grid-bubble-jogged-leader: the line through such a bubble put a grid 24" off).
        // Only a grid's bubble (a grid label) beside grids of its row, its line along theirs and
        // drawn like theirs: a tag or keynote on a leader to a short line is no grid. (Not by
        // the whole row's sequence: a level drawn on several sheets repeats its labels along it.)
        let led = if touching.is_none() && model_grid_label(&label) {
            let segs = segs.get_or_init(|| segments(ents));
            leader_line(bubble, segs, k).filter(|&(p, q)| {
                from_row().is_some_and(|(ra, rb)| {
                    let (u, v) = (q - p, rb - ra);
                    u.cross(v).abs() <= 0.02 * u.len() * v.len()
                }) && like_its_row(bubble, (p, q), &all, &lines, segs, k)
            })
        } else {
            None
        };
        // The row of bubbles first (a wall or leader passing a bubble is no grid), its own line
        // for a bubble alone. Placing, a led bubble's row line is moved onto the line it marks.
        let row = if placing {
            from_row().map(|(ra, rb)| match led {
                Some((p, _)) => {
                    let u = (rb - ra).normalized();
                    let shift = (p - o) - u * (p - o).dot(u);
                    (ra + shift, rb + shift)
                }
                None => (ra, rb),
            })
        } else {
            None
        };
        let line = row.map(|l| (l, false)).or(touching.map(|l| (l, true))).or(led.map(|l| (l, true))).or_else(|| from_row().map(|l| (l, false)));
        let Some(((a, b), drawn)) = line else { continue };
        // Laid through its bubble, a dashed grid goes onto its dashes.
        let (a, b) = match (!drawn).then(|| dashed_offset(&dashes, o, r, a, b, reach, k)).flatten() {
            Some(shift) => (a + shift, b + shift),
            None => (a, b),
        };
        let bubble_off = if led.is_some() { off_line(o, a, b) } else { 0.0 };
        let off_by = led.is_some().then_some(BY_LEADER);
        // From the bubble end to the far end.
        let (a, b) = if a.dist(o) <= b.dist(o) { (a, b) } else { (b, a) };
        // Placing, a grid runs across the whole plan: a dashed one's first piece is only its direction.
        let len = a.dist(b);
        let (a, b) = if placing && len > 1e-9 && len < reach { (a, a + (b - a) * (reach / len)) } else { (a, b) };
        // Bubbles at both ends of a grid line (or on pieces of one line) are one grid: its
        // line spans them all.
        if let Some(g) = out.iter_mut().find(|g| g.label.eq_ignore_ascii_case(&label) && along(g, a, b, k)) {
            let (a0, len) = (g.a, g.a.dist(g.b));
            let u = (g.b - g.a) * (1.0 / len);
            let (lo, hi) = [(a - a0).dot(u), (b - a0).dot(u)].iter().fold((0.0_f64, len), |(lo, hi), t| (lo.min(*t), hi.max(*t)));
            g.a = a0 + u * lo;
            g.b = a0 + u * hi;
            g.drawn |= drawn;
            if bubble_off > g.bubble_off {
                (g.bubble_off, g.off_by) = (bubble_off, off_by);
            }
            continue;
        }
        out.push(Grid { label, a, b, bubble: o, drawn, bubble_off, off_by });
        if out.len() >= MAX_ITEMS {
            break;
        }
    }
    drop_rivals(out, &all, ents, k)
}

/// Two lines of one label this close (and parallel) are rivals for one grid: a section or detail
/// mark carrying a grid's letter, its cut line beside the grid's (fix-grid-detect-wrong-rows).
/// Farther apart they are the same grid on two views of the sheet.
const RIVAL_WITHIN_IN: f64 = 60.0;

/// A dimension's witness is at a grid line within this.
const ON_GRID_IN: f64 = 3.0;

/// A grid's spacing may differ from its dimension string by this much before it is reported.
const DIM_AGREE_IN: f64 = 1.0;

/// The grids of `out` less each one a rival of its label beats: the rival whose bubble stands in
/// its family's row of grid bubbles, then the one more of the plan's grid dimension strings
/// witness ([`dim_support`]). Rivals equal on both are all kept.
fn drop_rivals(out: Vec<Grid>, all: &[Bubble], ents: &[&Arc<Entity>], k: f64) -> Vec<Grid> {
    let rivals = |g: &Grid, h: &Grid| {
        let (u, v) = (g.b - g.a, h.b - h.a);
        let (lu, lv) = (u.len(), v.len());
        lu > 1e-9 && lv > 1e-9 && g.label.eq_ignore_ascii_case(&h.label) && u.cross(v).abs() <= 0.02 * lu * lv && {
            let off = (h.a - g.a).cross(u).abs() / lu;
            // Side by side along a stretch of both: the same grid on two views of the sheet,
            // each drawn over its own view only, is no rival.
            let w = u * (1.0 / lu);
            let (s0, s1) = ((h.a - g.a).dot(w), (h.b - g.a).dot(w));
            off > k && off <= RIVAL_WITHIN_IN * k && s0.max(s1) > 0.0 && s0.min(s1) < lu
        }
    };
    let any = out.iter().enumerate().any(|(i, g)| out.iter().skip(i + 1).any(|h| rivals(g, h)));
    if !any {
        return out;
    }
    let rank = rank_grids(&out, all, ents, k, rivals);
    out.iter()
        .enumerate()
        .filter(|(i, g)| !out.iter().enumerate().any(|(j, h)| j != *i && rivals(g, h) && rank.get(j) > rank.get(*i)))
        .map(|(_, g)| g.clone())
        .collect()
}

/// Each grid's standing against its rivals (`rivals`): its bubble in its family's row of grid
/// bubbles, then how many grid dimension witnesses are on its line (read only when two rivals
/// stand equal on the first).
fn rank_grids(gs: &[Grid], all: &[Bubble], ents: &[&Arc<Entity>], k: f64, rivals: impl Fn(&Grid, &Grid) -> bool) -> Vec<(bool, usize)> {
    let row: Vec<bool> = gs.iter().map(|g| in_grid_row(all, &bubble_of(g, all))).collect();
    let tie = gs.iter().enumerate().any(|(i, g)| gs.iter().enumerate().skip(i + 1).any(|(j, h)| rivals(g, h) && row.get(i) == row.get(j)));
    let dims = if tie { dim_spans(ents, k) } else { Vec::new() };
    gs.iter().zip(row).map(|(g, r)| (r, if tie { dim_support(g, gs, &dims, k) } else { 0 })).collect()
}

/// The bubble a grid was read from.
fn bubble_of(g: &Grid, all: &[Bubble]) -> Bubble {
    all.iter().find(|b| b.at.dist(g.bubble) <= 1e-9 && b.label == g.label).cloned().unwrap_or(Bubble { at: g.bubble, r: 0.0, label: g.label.clone() })
}

/// A dimension string's stretch measured square to some grids: its direction (unit, along the
/// dimension line), its two witness positions along it, its value (inches) and text, and the
/// dimension line it is on (a chain's stretches share it).
#[derive(Clone, Debug)]
struct DimSpan {
    dir: Vec2,
    at: (f64, f64),
    inches: f64,
    text: String,
    chain: usize,
}

/// Dimension strings read at most for a plan's grids.
const MAX_DIMS: usize = 20_000;

/// The dimension strings of some objects: drawn as line work and text (a print's, read by
/// [`super::dimreader`]) and linear DIMENSION objects (their extension origins and value).
fn dim_spans(ents: &[&Arc<Entity>], k: f64) -> Vec<DimSpan> {
    if !(k.is_finite() && k > 0.0) {
        return Vec::new();
    }
    let items = super::dimreader::items_of(ents);
    let read = super::dimreader::read(&items, Some(1.0 / k));
    let mut out: Vec<DimSpan> = read
        .strings
        .iter()
        .take(MAX_DIMS)
        .map(|st| DimSpan {
            dir: st.dir,
            at: (st.ends.0.on_line.dot(st.dir), st.ends.1.on_line.dot(st.dir)),
            inches: st.inches,
            text: st.text.clone(),
            chain: st.chain,
        })
        .collect();
    // DIMENSION objects: each line of them (direction and place) one chain.
    let first_chain = out.iter().map(|d| d.chain + 1).max().unwrap_or(0);
    let mut lines: Vec<(Vec2, f64)> = Vec::new();
    for e in ents.iter() {
        if out.len() >= MAX_DIMS {
            break;
        }
        let EntityKind::Dimension(dm) = &e.kind else { continue };
        let (p, q) = (dm.p13.xy(), dm.p14.xy());
        let dir = match dm.kind {
            cadaddy_doc::DimKind::Linear { rotation } => Vec2::from_angle(rotation),
            cadaddy_doc::DimKind::Aligned => (q - p).normalized(),
            _ => continue,
        };
        let drawn = (q - p).dot(dir).abs();
        if !(dir.is_finite() && drawn.is_finite() && drawn > 1e-9) {
            continue;
        }
        // Its value: the text written over it, else what it measures.
        let written = dm.text.trim();
        let inches = if written.is_empty() || written.contains("<>") {
            Some(drawn / k)
        } else {
            super::dimreader::values_in(written, false).first().map(|v| v.inches)
        };
        let Some(inches) = inches.filter(|v| v.is_finite() && *v > 0.0) else { continue };
        let off = dm.defpt.xy().cross(dir);
        let chain = match lines.iter().position(|(u, o)| u.cross(dir).abs() <= 0.02 && (o - off).abs() <= k) {
            Some(i) => i,
            None => {
                lines.push((dir, off));
                lines.len() - 1
            }
        };
        let text = if written.is_empty() || written.contains("<>") { format!("{inches:.1}\"") } else { written.chars().take(40).collect() };
        out.push(DimSpan { dir, at: (p.dot(dir), q.dot(dir)), inches, text, chain: first_chain + chain });
    }
    out
}

/// A grid square to a dimension's direction: its place along it.
fn grid_at(g: &Grid, dir: Vec2) -> Option<f64> {
    let u = g.b - g.a;
    let lu = u.len();
    (lu > 1e-9 && (u * (1.0 / lu)).dot(dir).abs() <= 0.035).then(|| g.a.dot(dir))
}

/// The dimension lines that dimension grids: two or more of their witness places on grid lines
/// of different labels (`gs`) within [`ON_GRID_IN`]. A chain of a building's walls is not one.
fn grid_chains(gs: &[Grid], dims: &[DimSpan], k: f64) -> std::collections::BTreeSet<usize> {
    let mut on: std::collections::BTreeMap<usize, std::collections::BTreeSet<String>> = std::collections::BTreeMap::new();
    for d in dims {
        for w in [d.at.0, d.at.1] {
            for g in gs {
                if grid_at(g, d.dir).is_some_and(|p| (p - w).abs() <= ON_GRID_IN * k) {
                    on.entry(d.chain).or_default().insert(g.label.to_ascii_uppercase());
                }
            }
        }
    }
    on.into_iter().filter(|(_, l)| l.len() >= 2).map(|(c, _)| c).collect()
}

/// How many witness places of the plan's grid dimension strings stand on grid `g`'s line.
fn dim_support(g: &Grid, gs: &[Grid], dims: &[DimSpan], k: f64) -> usize {
    let chains = grid_chains(gs, dims, k);
    let mut at: Vec<(usize, i64)> = dims
        .iter()
        .filter(|d| chains.contains(&d.chain))
        .flat_map(|d| {
            let p = grid_at(g, d.dir);
            [d.at.0, d.at.1]
                .into_iter()
                .filter(move |w| p.is_some_and(|p| (p - w).abs() <= ON_GRID_IN * k))
                .map(move |w| (d.chain, (w / k).round() as i64))
        })
        .collect();
    at.sort_unstable();
    at.dedup();
    at.len()
}

/// A grid spacing that disagrees with the dimension string between the two grids.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DimCheck {
    pub grids: (String, String),
    /// The spacing as the grid lines are drawn, and as the dimension says (inches).
    pub drawn_in: f64,
    pub dimension_in: f64,
    pub text: String,
}

impl DimCheck {
    fn to_json(&self) -> Value {
        json!({
            "grids": [self.grids.0, self.grids.1],
            "drawn_in": (self.drawn_in * 100.0).round() / 100.0,
            "dimension_in": (self.dimension_in * 100.0).round() / 100.0,
            "off_in": ((self.drawn_in - self.dimension_in) * 100.0).round() / 100.0,
            "text": self.text,
        })
    }
}

/// The grid spacings of `gs` that their dimension strings put more than [`DIM_AGREE_IN`] off:
/// each stretch of a grid dimension line with one witness on a grid's line and the other near
/// another grid's (within a fifth of its value and 5'), the two grids' spacing against its value.
fn dim_checks(gs: &[Grid], dims: &[DimSpan], k: f64) -> Vec<DimCheck> {
    let chains = grid_chains(gs, dims, k);
    let mut out: Vec<DimCheck> = Vec::new();
    for d in dims.iter().filter(|d| chains.contains(&d.chain)) {
        let reach = (0.2 * d.inches).min(RIVAL_WITHIN_IN) * k;
        let nearest = |w: f64| {
            gs.iter()
                .filter_map(|g| grid_at(g, d.dir).map(|p| (g, (p - w).abs(), p)))
                .filter(|(_, off, _)| *off <= reach.max(ON_GRID_IN * k))
                .min_by(|x, y| x.1.total_cmp(&y.1))
        };
        let (Some((g1, o1, p1)), Some((g2, o2, p2))) = (nearest(d.at.0), nearest(d.at.1)) else { continue };
        if g1.label.eq_ignore_ascii_case(&g2.label) || o1.min(o2) > ON_GRID_IN * k {
            continue;
        }
        let drawn = (p2 - p1).abs() / k;
        if (drawn - d.inches).abs() <= DIM_AGREE_IN || out.len() >= MAX_ITEMS {
            continue;
        }
        let (a, b) = if p1 <= p2 { (g1, g2) } else { (g2, g1) };
        let c = DimCheck { grids: (a.label.clone(), b.label.clone()), drawn_in: drawn, dimension_in: d.inches, text: d.text.clone() };
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// A grid laid through its bubble (no line of its own reached it) whose spacings disagree with
/// the plan's dimension strings ([`dim_checks`], every one naming it by the same shift, more than
/// [`DIM_AGREE_IN`]), where at least one of the level's other sheets ([`CrossSheet`]) puts it off
/// by that much, is moved onto the grid line the plan draws there (10' or more, a whole line or
/// dashes, no other grid's), its bubble reported as displaced. Whether any was moved.
fn settle_displaced(gs: &mut [Grid], checks: &[DimCheck], cross: &[CrossSheet], ents: &[&Arc<Entity>], k: f64) -> bool {
    if checks.is_empty() || !(k.is_finite() && k > 0.0) {
        return false;
    }
    let mut segs: Option<Vec<(Vec2, Vec2)>> = None;
    let mut moved = false;
    for i in 0..gs.len() {
        let Some(g) = gs.get(i).cloned() else { continue };
        if g.drawn {
            continue;
        }
        let u = (g.b - g.a).normalized();
        if !u.is_finite() {
            continue;
        }
        // Each check naming it: the shift (inches, across the dimension) that would make it right.
        let shifts: Vec<f64> = checks
            .iter()
            .filter_map(|c| {
                let off = c.drawn_in - c.dimension_in;
                if c.grids.1.eq_ignore_ascii_case(&g.label) {
                    Some(-off)
                } else if c.grids.0.eq_ignore_ascii_case(&g.label) {
                    Some(off)
                } else {
                    None
                }
            })
            .collect();
        let Some(&shift) = shifts.first() else { continue };
        if shift.abs() <= DIM_AGREE_IN || shifts.iter().any(|s| (s - shift).abs() > DIM_AGREE_IN) {
            continue;
        }
        let sheet_says = cross
            .iter()
            .filter(|c| c.note.is_none())
            .any(|c| c.off.iter().any(|(l, o)| l.eq_ignore_ascii_case(&g.label) && (o - shift.abs()).abs() <= DIM_AGREE_IN));
        if !sheet_says {
            continue;
        }
        // The dimensions' direction is the one the checks measure along: across the grid, in the
        // order of the two grids' places. The grid's place grows along `n`.
        let mut n = Vec2::new(-u.y, u.x);
        let others: Vec<&Grid> = gs.iter().filter(|h| !h.label.eq_ignore_ascii_case(&g.label) && grid_at(h, n).is_some()).collect();
        // Signs: a check (low, high) has the low grid at the lower place along the dimension; make
        // `n` point from the low neighbour towards the grid.
        if let Some(c) = checks.iter().find(|c| c.grids.1.eq_ignore_ascii_case(&g.label))
            && let Some(lo) = others.iter().find(|h| h.label.eq_ignore_ascii_case(&c.grids.0))
            && (g.a - lo.a).dot(n) < 0.0
        {
            n = n * -1.0;
        } else if let Some(c) = checks.iter().find(|c| c.grids.0.eq_ignore_ascii_case(&g.label))
            && let Some(hi) = others.iter().find(|h| h.label.eq_ignore_ascii_case(&c.grids.1))
            && (hi.a - g.a).dot(n) < 0.0
        {
            n = n * -1.0;
        }
        let p = g.a + n * (shift * k);
        let segs = segs.get_or_insert_with(|| segments(ents));
        let Some((s, t)) =
            runs_on(p, u, segs, &[], k).into_iter().filter(|(s, t)| t - s >= 120.0 * k).max_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0)))
        else {
            continue;
        };
        let (a, b) = (p + u * s, p + u * t);
        // Another grid's line is not this one's.
        if others.iter().any(|h| (h.b - h.a).cross(u).abs() <= 0.02 * h.a.dist(h.b) && off_line(a, h.a, h.b) <= k) {
            continue;
        }
        let (a, b) = if a.dist(g.bubble) <= b.dist(g.bubble) { (a, b) } else { (b, a) };
        if let Some(m) = gs.get_mut(i) {
            *m = Grid { a, b, drawn: true, bubble_off: off_line(g.bubble, a, b), off_by: Some(BY_DIMENSIONS), ..g };
            moved = true;
        }
    }
    moved
}

/// Where two grid lines cross (within a few feet of both), and its label (letters first).
fn intersections(gs: &[Grid], k: f64) -> Vec<(String, Vec2)> {
    let mut out: Vec<(String, Vec2)> = Vec::new();
    let slack = 36.0 * k;
    for (i, g) in gs.iter().enumerate() {
        for h in gs.iter().skip(i + 1) {
            let (r, s) = (g.b - g.a, h.b - h.a);
            let den = r.cross(s);
            if den.abs() < 0.1 * r.len() * s.len() {
                continue;
            }
            let t = (h.a - g.a).cross(s) / den;
            let u = (h.a - g.a).cross(r) / den;
            let (lr, ls) = (r.len().max(1e-12), s.len().max(1e-12));
            if t * lr < -slack || t * lr > lr + slack || u * ls < -slack || u * ls > ls + slack {
                continue;
            }
            let p = g.a + r * t;
            let letters = |l: &str| l.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
            let label = if letters(&g.label) || !letters(&h.label) { format!("{}-{}", g.label, h.label) } else { format!("{}-{}", h.label, g.label) };
            out.push((label, p));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    // One crossing per label and place (bubbles at both ends of a grid make it twice).
    let mut one: Vec<(String, Vec2)> = Vec::new();
    for (l, p) in out {
        if !one.iter().any(|(m, q)| *m == l && q.dist(p) <= 24.0 * k) {
            one.push((l, p));
        }
    }
    one
}

/// A level's grids and their intersections, from this drawing or the level's own sheet.
struct LevelGrids {
    level: String,
    /// The level's own drawing (`sheet`), when it is on one.
    sheet: Option<String>,
    /// Its drawing's units per inch.
    k: f64,
    grids: Vec<Grid>,
    xs: Vec<(String, Vec2)>,
    /// Why its sheet gave nothing.
    note: Option<String>,
    /// The set's sheets it was read from (its own plan's), when its region holds several.
    plan: Vec<String>,
    /// Grid spacings its dimension strings put off (read only for `grids.detect`).
    checks: Vec<DimCheck>,
    /// The level's other sheets' grids against its own (read only for `grids.detect`).
    cross: Vec<CrossSheet>,
}

/// Another sheet showing a level (another trade's copy of its plan, a shop drawing), its grids
/// fitted onto the level's by their intersections ([`consensus`]): the grids it puts more than
/// [`DIM_AGREE_IN`] away from where the level's plan draws them.
#[derive(Clone, Debug)]
struct CrossSheet {
    sheet: String,
    matched: usize,
    agreeing: usize,
    /// Label and how far off (inches, after the fit).
    off: Vec<(String, f64)>,
    note: Option<String>,
}

impl CrossSheet {
    fn to_json(&self) -> Value {
        let mut v = json!({
            "sheet": self.sheet,
            "matched": self.matched,
            "agreeing": self.agreeing,
            "off": self.off.iter().map(|(l, o)| json!({"label": l, "off_in": (o * 100.0).round() / 100.0})).collect::<Vec<_>>(),
        });
        if let Some(n) = &self.note {
            v["note"] = json!(n);
        }
        v
    }
}

/// Other sheets compared with a level's plan, at most.
const MAX_CROSS_SHEETS: usize = 64;

/// The level's other sheets ([`CrossSheet`]): every sheet link showing `level` drawn in `d` that
/// is not its own plan (`own`, the sheet numbers read), each one's grid ([`plan_grid`]) fitted
/// onto `grids` by the intersections most of them agree with within 1".
fn cross_sheets(d: &Drawing, sp: &BuildingSpec, level: &str, all: &[&Arc<Entity>], own: &[String], grids: &[Grid], k: f64) -> Vec<CrossSheet> {
    let xs = intersections(grids, k);
    if xs.len() < 2 {
        return Vec::new();
    }
    let shows = |x: &cadaddy_walk3d::levels::SheetLink| {
        x.level.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(level)) || x.levels.iter().any(|l| l.eq_ignore_ascii_case(level))
    };
    let links: Vec<([f64; 4], String)> = sp
        .sheets
        .iter()
        .take(MAX_ITEMS)
        .filter(|x| shows(x) && !own.iter().any(|n| n.eq_ignore_ascii_case(&x.number)))
        .filter_map(|x| x.view.as_ref().map(|v| v.rect).or(x.rect).filter(|r| r.iter().all(|v| v.is_finite())).map(|r| (r, x.number.clone())))
        .take(MAX_CROSS_SHEETS)
        .collect();
    if links.is_empty() {
        return Vec::new();
    }
    let centres: Vec<Option<Vec2>> = all
        .iter()
        .map(|e| {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            (!b.is_empty()).then(|| b.center())
        })
        .collect();
    let mut out = Vec::new();
    for (r, number) in links {
        let mine: Vec<&Arc<Entity>> = all.iter().zip(centres.iter()).filter(|(_, c)| c.is_some_and(|c| holds(&r, c))).map(|(e, _)| *e).collect();
        let theirs = plan_grid(d, &mine, k);
        let their_xs = intersections(&theirs, k);
        let matched = their_xs.iter().filter(|(n, _)| xs.iter().any(|(m, _)| m == n)).count();
        let mut row = CrossSheet { sheet: number, matched, agreeing: 0, off: Vec::new(), note: None };
        match consensus(&their_xs, &xs, k) {
            Consensus::Found { s, t, agree, .. } => {
                row.agreeing = agree.len();
                // Each of its grids against the nearest line of that label on the level's plan
                // (a level drawn on several views repeats its grids: another view's copy is not
                // where this sheet puts it).
                for o in &theirs {
                    let v = o.b - o.a;
                    let lv = v.len();
                    let off = grids
                        .iter()
                        .filter(|g| {
                            let u = g.b - g.a;
                            g.label.eq_ignore_ascii_case(&o.label) && lv > 1e-9 && u.len() > 1e-9 && u.cross(v).abs() <= 0.02 * u.len() * lv
                        })
                        .map(|g| ((o.a * s + t) - g.a).cross((g.b - g.a).normalized()).abs() / k)
                        .min_by(f64::total_cmp);
                    if let Some(off) = off
                        && off > DIM_AGREE_IN
                        && row.off.len() < MAX_ITEMS
                        && !row.off.iter().any(|(l, _)| l.eq_ignore_ascii_case(&o.label))
                    {
                        row.off.push((o.label.clone(), off));
                    }
                }
            }
            Consensus::Ambiguous => row.note = Some("two fits of its grids agree equally well".into()),
            Consensus::None => row.note = Some("fewer than 2 grid intersections in common agree within 1\"".into()),
        }
        out.push(row);
    }
    out
}

/// The grids two or more of the level's other sheets put off its plan (each sheet showing the
/// grid does), with how far (inches, the median) and by how many sheets.
fn off_by_sheets(cross: &[CrossSheet], grids: &[Grid]) -> Vec<Value> {
    let fitted: Vec<&CrossSheet> = cross.iter().filter(|c| c.note.is_none()).collect();
    let mut out = Vec::new();
    for g in grids {
        let offs: Vec<f64> = fitted.iter().filter_map(|c| c.off.iter().find(|(l, _)| l.eq_ignore_ascii_case(&g.label)).map(|(_, o)| *o)).collect();
        if offs.len() >= 2 && !out.iter().any(|v: &Value| v["label"] == json!(g.label)) {
            let mut sorted = offs.clone();
            sorted.sort_by(f64::total_cmp);
            let mid = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            out.push(json!({"label": g.label, "sheets": offs.len(), "off_in": (mid * 100.0).round() / 100.0}));
        }
    }
    out
}

/// Most bytes read of a level's own sheet.
#[cfg(not(target_arch = "wasm32"))]
const MAX_SHEET_BYTES: u64 = 256 << 20;

/// The drawing of a level on its own sheet: its stored path, beside the drawing at `host`.
fn read_sheet(path: &str, host: Option<&str>) -> std::result::Result<Drawing, String> {
    let hooks = super::file::io().ok_or("file formats are not available in this build")?;
    let file = crate::doc_path::resolve(path, host.map(std::path::Path::new)).map_err(|r| format!("not opened, {r}"))?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::Read;
        let f = crate::readfile::open(&file).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        f.take(MAX_SHEET_BYTES + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_SHEET_BYTES {
            return Err("too large".into());
        }
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (hooks.read)(&bytes, &name)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (hooks, file);
        Err("other drawings are not read on the web".into())
    }
}

/// The default discipline of the plan a level's grids are read from: the architectural plan.
const PLAN_DISCIPLINE: &str = "A";

/// A rectangle `[x0, y0, x1, y1]` holds `c` (either corner order).
fn holds(r: &[f64; 4], c: Vec2) -> bool {
    c.x >= r[0].min(r[2]) && c.x <= r[0].max(r[2]) && c.y >= r[1].min(r[3]) && c.y <= r[1].max(r[3])
}

/// Where a level's own plan is, by the set's sheet links: the rectangles (a link's view, else its
/// sheet) of the links of `discipline` that show `level`, each cut to the level's region where it
/// overlaps it, and their sheet numbers; and the rectangles of the other disciplines' sheets (a
/// trade's copy of the plan, repeating its grid). None of the first when no link names it.
fn plan_rects(sp: &BuildingSpec, level: &str, region: Option<[f64; 4]>, discipline: &str) -> (Vec<([f64; 4], String)>, Vec<[f64; 4]>) {
    let shows = |x: &cadaddy_walk3d::levels::SheetLink| {
        x.level.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(level)) || x.levels.iter().any(|l| l.eq_ignore_ascii_case(level))
    };
    let mut own = Vec::new();
    let mut others = Vec::new();
    for x in sp.sheets.iter().take(MAX_ITEMS) {
        let Some(r) = x.view.as_ref().map(|v| v.rect).or(x.rect).filter(|r| r.iter().all(|v| v.is_finite())) else { continue };
        let mine = x.discipline.as_deref().is_some_and(|d| d.trim().eq_ignore_ascii_case(discipline));
        if mine && shows(x) {
            // Its part in the level's region (a sheet of several views: the region is its plan's).
            let cut = region.map(|g| {
                [
                    r[0].min(r[2]).max(g[0].min(g[2])),
                    r[1].min(r[3]).max(g[1].min(g[3])),
                    r[0].max(r[2]).min(g[0].max(g[2])),
                    r[1].max(r[3]).min(g[1].max(g[3])),
                ]
            });
            let r = cut.filter(|c| c[0] < c[2] && c[1] < c[3]).unwrap_or(r);
            own.push((r, x.number.clone()));
        } else if !mine && x.discipline.is_some() {
            others.push(r);
        }
    }
    (own, others)
}

/// The objects of a level drawn in `d` (not on its own sheet), from its own plan: its
/// architectural plan's when the set's links say where that is, else its region's without the
/// other trades' sheets in it. And the sheet numbers read.
fn level_objects<'a>(
    d: &Drawing,
    sp: &BuildingSpec,
    l: &cadaddy_walk3d::Level,
    all: &[&'a Arc<Entity>],
    discipline: &str,
) -> (Vec<&'a Arc<Entity>>, Vec<String>) {
    let centre = |e: &Entity| {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        (!b.is_empty()).then(|| b.center())
    };
    let (own, others) = plan_rects(sp, &l.name, l.region, discipline);
    if !own.is_empty() {
        let mine = all.iter().copied().filter(|e| centre(e).is_some_and(|c| own.iter().any(|(r, _)| holds(r, c)))).collect();
        let mut names: Vec<String> = own.into_iter().map(|(_, n)| n).collect();
        names.dedup();
        return (mine, names);
    }
    // Another trade's sheet is left out, unless the level's whole region lies in it (its plan is
    // drawn on that sheet).
    let within = |r: &[f64; 4]| l.region.is_some_and(|g| holds(r, Vec2::new(g[0], g[1])) && holds(r, Vec2::new(g[2], g[3])));
    let others: Vec<[f64; 4]> = others.into_iter().filter(|r| !within(r)).collect();
    let mine = all
        .iter()
        .copied()
        .filter(|e| {
            centre(e).is_some_and(|c| level_at(&sp.levels, c.x, c.y).is_some_and(|x| x.name == l.name) && !others.iter().any(|r| holds(r, c)))
        })
        .collect();
    (mine, Vec::new())
}

/// Each level's grids and intersections: levels drawn here from their own plan in this drawing,
/// levels on their own sheet from that drawing (within their `region`, when set).
fn by_level(s: &Session, sp: &BuildingSpec, discipline: &str, checked: bool) -> Result<Vec<LevelGrids>> {
    let d = s.doc()?;
    let host = s.state().ok().and_then(|st| st.path.clone());
    Ok(levels_grids(d, host.as_deref(), sp, discipline, checked))
}

/// [`by_level`] in `d` (its file at `host`, for the levels on sheets of their own); `checked`:
/// each level's grids against its dimension strings and its other sheets too.
fn levels_grids(d: &Drawing, host: Option<&str>, sp: &BuildingSpec, discipline: &str, checked: bool) -> Vec<LevelGrids> {
    let k = units_per_inch(d);
    let all = plan_objects(d);
    let centre = |d: &Drawing, e: &Entity| {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        (!b.is_empty()).then(|| b.center())
    };
    let mut out = Vec::new();
    for l in &sp.levels {
        let mut row = LevelGrids {
            level: l.name.clone(),
            sheet: l.sheet.clone(),
            k,
            grids: Vec::new(),
            xs: Vec::new(),
            note: None,
            plan: Vec::new(),
            checks: Vec::new(),
            cross: Vec::new(),
        };
        match &l.sheet {
            None => {
                let (mine, plan) = level_objects(d, sp, l, &all, discipline);
                row.grids = grids(d, &mine, k);
                if checked {
                    let dims = dim_spans(&mine, k);
                    row.checks = dim_checks(&row.grids, &dims, k);
                    row.cross = cross_sheets(d, sp, &l.name, &all, &plan, &row.grids, k);
                    // A bubble moved aside with no leader to follow: its line where the dimensions
                    // and another sheet put it, when the plan draws one there.
                    if settle_displaced(&mut row.grids, &row.checks, &row.cross, &mine, k) {
                        row.checks = dim_checks(&row.grids, &dims, k);
                        row.cross = cross_sheets(d, sp, &l.name, &all, &plan, &row.grids, k);
                    }
                }
                row.plan = plan;
            }
            Some(f) => match read_sheet(f, host) {
                Ok(sd) => {
                    row.k = units_per_inch(&sd);
                    let inside = |c: Vec2| l.region.is_none_or(|r| holds(&r, c));
                    let mine: Vec<&Arc<Entity>> = plan_objects(&sd).into_iter().filter(|e| centre(&sd, e).is_some_and(inside)).collect();
                    row.grids = grids(&sd, &mine, row.k);
                    if checked {
                        row.checks = dim_checks(&row.grids, &dim_spans(&mine, row.k), row.k);
                    }
                }
                Err(e) => row.note = Some(format!("its sheet {f} could not be read ({e}): check the level's sheet path, or set its base by hand")),
            },
        }
        row.xs = intersections(&row.grids, row.k);
        out.push(row);
    }
    out
}

/// The grid lines (label, ends) a level drawn in `d` shows on its own plan: none for a level on a
/// sheet of its own or one whose plan shows no grid (the truss layout reader lays a roof's layout
/// by them, Q6690).
pub(crate) fn level_grid_lines(d: &Drawing, sp: &BuildingSpec, level: &str) -> Vec<(String, Vec2, Vec2)> {
    let Some(l) = sp.level(level).filter(|l| l.sheet.is_none()) else { return Vec::new() };
    let k = units_per_inch(d);
    let all = plan_objects(d);
    let (mine, _) = level_objects(d, sp, l, &all, PLAN_DISCIPLINE);
    grids(d, &mine, k).into_iter().take(MAX_ITEMS).map(|g| (g.label, g.a, g.b)).collect()
}

/// The grid lines drawn on a plan or a part of a sheet, for putting a partial plan onto its
/// level's plan by them ([`partial_plan_shift`], Q6855).
#[derive(Default)]
pub(crate) struct DrawnGrids(Vec<Grid>);

impl DrawnGrids {
    /// The grid lines drawn inside a rectangle `[x0, y0, x1, y1]` of `d` (by the objects' middles).
    pub(crate) fn inside(d: &Drawing, r: &[f64; 4]) -> Self {
        let mine: Vec<&Arc<Entity>> = plan_objects(d)
            .into_iter()
            .filter(|e| {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                !b.is_empty() && holds(r, b.center())
            })
            .collect();
        DrawnGrids(grids(d, &mine, units_per_inch(d)).into_iter().take(MAX_ITEMS).collect())
    }

    /// Their lines' ends (what a partial plan's edges are read without).
    pub(crate) fn lines(&self) -> Vec<(Vec2, Vec2)> {
        self.0.iter().map(|g| (g.a, g.b)).collect()
    }
}

/// The shift putting a partial plan's grid lines `mine` onto its level's plan's `plan` (`q = p +
/// t`; the sheets of a print set are drawn in building units, so no scale), as storeys are lined up
/// on each other ([`grid_line_shift`]): two directions with two lines each agreeing within
/// 1/8", the one nearer `guess` where the plan repeats its grids (another view of it).
pub(crate) fn partial_plan_shift(d: &Drawing, mine: &DrawnGrids, plan: &DrawnGrids, guess: Vec2) -> Option<Vec2> {
    grid_line_shift(&mine.0, &plan.0, guess, units_per_inch(d)).ok().map(|s| s.t)
}

fn pt(p: Vec2) -> Value {
    json!([(p.x * 1e6).round() / 1e6, (p.y * 1e6).round() / 1e6])
}

/// A detected grid: its label, line and bubble, and how far the bubble stands off the line (and
/// what put the line there) when the drafter moved it aside.
fn grid_json(g: &Grid, k: f64) -> Value {
    let mut v = json!({"label": g.label, "from": pt(g.a), "to": pt(g.b), "bubble": pt(g.bubble)});
    if g.bubble_off > 0.0 && k > 0.0 {
        v["bubbleOffset_in"] = json!((g.bubble_off / k * 100.0).round() / 100.0);
        if let Some(by) = g.off_by {
            v["lineBy"] = json!(by);
        }
    }
    v
}

fn run_detect(s: &mut Session, p: &Value) -> Result<Value> {
    let (sp, _) = current(s, "grids.detect")?;
    let only = str_param(p, key::LEVEL);
    if let Some(l) = only.filter(|l| sp.level(l).is_none()) {
        return Err(bad("grids.detect", format!("there is no level named {l}")));
    }
    let discipline = str_param(p, "discipline").unwrap_or(PLAN_DISCIPLINE).to_string();
    let levels: Vec<Value> = by_level(s, &sp, &discipline, true)?
        .into_iter()
        .filter(|l| only.is_none_or(|o| o.eq_ignore_ascii_case(&l.level)))
        .map(|l| {
            let mut row = json!({
                key::LEVEL: l.level,
                "grids": l.grids.iter().map(|g| grid_json(g, l.k)).collect::<Vec<_>>(),
                "intersections": l.xs.iter().map(|(n, p)| json!({"label": n, "at": pt(*p)})).collect::<Vec<_>>(),
            });
            if let Some(f) = l.sheet {
                row["sheet"] = json!(f);
            }
            if !l.plan.is_empty() {
                row["plan"] = json!(l.plan);
            }
            if let Some(n) = l.note {
                row["note"] = json!(n);
            }
            // Grid spacings the dimension strings put off, and the grids the level's other
            // sheets put elsewhere: the grid lines the field sets out by are checked both ways.
            if !l.checks.is_empty() {
                row["dimensionChecks"] = json!(l.checks.iter().map(DimCheck::to_json).collect::<Vec<_>>());
            }
            if !l.cross.is_empty() {
                row["otherSheets"] = json!(l.cross.iter().map(CrossSheet::to_json).collect::<Vec<_>>());
                let off = off_by_sheets(&l.cross, &l.grids);
                if !off.is_empty() {
                    row["offByOtherSheets"] = json!(off);
                }
            }
            row
        })
        .collect();
    Ok(json!({ "levels": levels }))
}

/// The least-squares scale and offset taking `p` onto `q` (`q ≈ s·p + t`), and the largest miss.
fn fit(pairs: &[(Vec2, Vec2)]) -> Option<(f64, Vec2, f64)> {
    let n = pairs.len() as f64;
    if pairs.is_empty() {
        return None;
    }
    let pm = pairs.iter().fold(Vec2::new(0.0, 0.0), |a, (p, _)| a + *p) * (1.0 / n);
    let qm = pairs.iter().fold(Vec2::new(0.0, 0.0), |a, (_, q)| a + *q) * (1.0 / n);
    let num: f64 = pairs.iter().map(|(p, q)| (*p - pm).dot(*q - qm)).sum();
    let den: f64 = pairs.iter().map(|(p, _)| (*p - pm).dot(*p - pm)).sum();
    let s = if den > 1e-12 { num / den } else { 1.0 };
    let t = qm - pm * s;
    let miss = pairs.iter().map(|(p, q)| (*p * s + t).dist(*q)).fold(0.0, f64::max);
    (s.is_finite() && t.is_finite()).then_some((s, t, miss))
}

/// Most matched intersections looked at for a level's fit, and most of them seeding one.
const MAX_PAIRS: usize = 4096;
const MAX_SEEDS: usize = 40;

/// The fit most of a level's matched intersections agree with.
#[derive(Debug, PartialEq)]
enum Consensus {
    /// Scale, offset, largest miss of those agreeing, the labels agreeing, the labels left out.
    Found { s: f64, t: Vec2, miss: f64, agree: Vec<String>, left_out: Vec<String> },
    /// Two fits differing by over the tolerance agree equally well (a label on two grids).
    Ambiguous,
    /// Fewer than 2 agree on any fit.
    None,
}

/// The fit of `xs` onto `ref_xs` (matched by label) that the most labels agree with within
/// `tol`, each two matches of different labels seeding one (a tag read as a bubble, or a label
/// read off the neighbouring grid line, agrees with none and is left out).
fn consensus(xs: &[(String, Vec2)], ref_xs: &[(String, Vec2)], tol: f64) -> Consensus {
    let cands: Vec<(&str, Vec2, Vec2)> =
        xs.iter().flat_map(|(n, p)| ref_xs.iter().filter(move |(m, _)| m == n).map(move |(_, q)| (n.as_str(), *p, *q))).take(MAX_PAIRS).collect();
    // Per label, its best match within `tol` of the fit.
    let support = |s: f64, t: Vec2| {
        let mut best: std::collections::BTreeMap<&str, (f64, Vec2, Vec2)> = std::collections::BTreeMap::new();
        for &(n, p, q) in &cands {
            let miss = (p * s + t).dist(q);
            if miss <= tol && best.get(n).is_none_or(|b| miss < b.0) {
                best.insert(n, (miss, p, q));
            }
        }
        best
    };
    let step = cands.len().div_ceil(MAX_SEEDS).max(1);
    let seeds: Vec<(&str, Vec2, Vec2)> = cands.iter().copied().step_by(step).collect();
    let mut best: Option<(usize, f64, Vec2)> = None;
    let mut tie = false;
    let mid = cands.iter().fold(Vec2::new(0.0, 0.0), |a, c| a + c.1) * (1.0 / cands.len().max(1) as f64);
    for (i, a) in seeds.iter().enumerate() {
        for b in seeds.iter().skip(i + 1) {
            if a.0 == b.0 || a.1.dist(b.1) <= 2.0 * tol || a.2.dist(b.2) <= 2.0 * tol {
                continue;
            }
            let Some((s, t, _)) = fit(&[(a.1, a.2), (b.1, b.2)]) else { continue };
            if !(0.1..=10.0).contains(&s) {
                continue;
            }
            let n = support(s, t).len();
            match best {
                Some((m, ..)) if n < m => {}
                // The same count by another fit: the same one, or a rival.
                Some((m, bs, bt)) if n == m => tie |= (mid * bs + bt).dist(mid * s + t) > tol,
                _ => {
                    best = Some((n, s, t));
                    tie = false;
                }
            }
        }
    }
    let Some((n, mut s, mut t)) = best.filter(|b| b.0 >= 2) else { return Consensus::None };
    if tie {
        return Consensus::Ambiguous;
    }
    // The fit of all that agree, kept while it holds as many.
    let mut agree = support(s, t);
    for _ in 0..2 {
        let pairs: Vec<(Vec2, Vec2)> = agree.values().map(|(_, p, q)| (*p, *q)).collect();
        let Some((s2, t2, _)) = fit(&pairs) else { break };
        let again = support(s2, t2);
        if again.len() < n.max(agree.len()) {
            break;
        }
        (s, t, agree) = (s2, t2, again);
    }
    let miss = agree.values().map(|(_, p, q)| (*p * s + t).dist(*q)).fold(0.0, f64::max);
    let mut left_out: Vec<String> = cands.iter().map(|c| c.0).filter(|n| !agree.contains_key(n)).map(str::to_string).collect();
    left_out.sort();
    left_out.dedup();
    Consensus::Found { s, t, miss, agree: agree.keys().map(|k| k.to_string()).collect(), left_out }
}

/// The labels of `v`, at most 12 of them and how many more.
fn some_labels(v: &[String]) -> String {
    let mut out = v.iter().take(12).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > 12 {
        out.push_str(&format!(" and {} more", v.len() - 12));
    }
    out
}

fn run_align(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "levels.align")?;
    let discipline = str_param(p, "discipline").unwrap_or(PLAN_DISCIPLINE).to_string();
    let found = by_level(s, &sp, &discipline, false)?;
    let reference = match str_param(p, "reference") {
        Some(r) => sp.level(r).map(|l| l.name.clone()).ok_or_else(|| bad("levels.align", format!("there is no level named {r}")))?,
        None => {
            found.iter().find(|l| !l.xs.is_empty()).map(|l| l.level.clone()).ok_or_else(|| bad("levels.align", "no level has grid intersections"))?
        }
    };
    let Some(LevelGrids { xs: ref_xs, k: ref_k, .. }) = found.iter().find(|l| l.level == reference) else {
        return Err(bad("levels.align", "the reference level has no grids"));
    };
    if ref_xs.is_empty() {
        return Err(bad("levels.align", format!("{reference} has no grid intersections")));
    }
    let apply = bool_or(p, "apply", false);
    // The reference's base: its own, else its first intersection.
    let ref_level = sp.level(&reference).cloned();
    let ref_base =
        ref_level.as_ref().and_then(|l| l.base).map(|b| Vec2::new(b[0], b[1])).or_else(|| ref_xs.first().map(|x| x.1)).unwrap_or(Vec2::new(0.0, 0.0));
    let mut rows = Vec::new();
    let mut bases: Vec<(String, [f64; 2])> = Vec::new();
    for LevelGrids { level: l, sheet, xs, note, plan, .. } in &found {
        let pairs: Vec<(Vec2, Vec2)> = xs.iter().filter_map(|(n, pp)| ref_xs.iter().find(|(m, _)| m == n).map(|(_, q)| (*pp, *q))).collect();
        let mut row = json!({ key::LEVEL: l, "matched": pairs.len() });
        if let Some(f) = sheet {
            row["sheet"] = json!(f);
        }
        if !plan.is_empty() {
            row["plan"] = json!(plan);
        }
        let Some((scale, t, miss)) = fit(&pairs).filter(|_| !pairs.is_empty()) else {
            row["note"] = json!(note.clone().unwrap_or_else(|| "no grid intersections in common with the reference".into()));
            rows.push(row);
            continue;
        };
        let put = |row: &mut Value, scale: f64, t: Vec2, miss: f64| {
            row["scale"] = json!((scale * 1e9).round() / 1e9);
            row["offset"] = pt(t);
            row["residual"] = json!((miss * 1e6).round() / 1e6);
        };
        put(&mut row, scale, t, miss);
        if pairs.len() < 2 {
            row["note"] = json!(format!(
                "only grid intersection {} is in common with {reference}: not aligned (two or more are needed to check the fit); check its grid labels with grids.detect, or set its base by hand",
                xs.iter().find(|(n, _)| ref_xs.iter().any(|(m, _)| m == n)).map_or("", |(n, _)| n.as_str())
            ));
            rows.push(row);
            continue;
        }
        let (scale, t, left_out) = match consensus(xs, ref_xs, *ref_k) {
            Consensus::Found { s: scale, t, miss, agree, left_out } => {
                put(&mut row, scale, t, miss);
                row["agreeing"] = json!(agree.len());
                if !left_out.is_empty() {
                    row["left_out"] = json!(left_out);
                }
                (scale, t, left_out)
            }
            c => {
                let why = if c == Consensus::Ambiguous { " (two fits agree equally well: one label is on two grids)" } else { "" };
                row["note"] = json!(format!(
                    "its grids don't line up with {reference}'s: an intersection misses by {:.2}\" after the fit (over 1\"), so a grid label may not match; not aligned: check its grid labels with grids.detect, or set its base by hand{why}",
                    miss / ref_k
                ));
                rows.push(row);
                continue;
            }
        };
        if (scale - 1.0).abs() > 1e-3 {
            row["note"] = json!(format!("drawn at {:.4}× the reference's scale: not aligned (levels share one drawing scale)", scale));
        } else {
            // The point of this level that lands on the reference's base: base = (B_ref − t) / s.
            let base = (ref_base - t) * (1.0 / scale);
            let b = [(base.x * 1e6).round() / 1e6, (base.y * 1e6).round() / 1e6];
            row["base"] = json!(b);
            bases.push((l.clone(), b));
            if !left_out.is_empty() {
                row["note"] = json!(format!(
                    "{} grid intersections left out of the fit (they miss it by over 1\": a grid label read off another line, or a tag read as a grid bubble): {}; check them with grids.detect",
                    left_out.len(),
                    some_labels(&left_out)
                ));
            }
        }
        rows.push(row);
    }
    if apply {
        for (l, b) in &bases {
            if let Some(x) = sp.levels.iter_mut().find(|x| &x.name == l) {
                x.base = Some(*b);
            }
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(json!({ "reference": reference, "levels": rows, "applied": apply }))
}

/// Fewest grid lines of a direction agreeing for a job to fix a storey across them.
const MIN_STOREY_GRID_LINES: usize = 2;

/// Two grid lines this close to parallel (the sine of the angle between them) are of one direction.
const GRID_PARALLEL: f64 = 0.01;

/// A grid line's matches whose shifts are within this (inches) vote for one shift.
const GRID_VOTE_IN: f64 = 1.0;

/// A grid line may miss a storey's registration by this much (inches): more, it is left out of it
/// and named (Q6837: per floor, the drawn grid lines land on the model's within 1/8").
const GRID_FIT_IN: f64 = 0.125;

/// Most matched grid line pairs looked at for a storey's registration.
const MAX_LINE_PAIRS: usize = 4096;

/// A storey's registration onto another by their grid lines ([`grid_line_shift`]).
#[derive(Debug, PartialEq)]
struct LineShift {
    /// The shift taking the storey's drawing onto the reference's (`q = p + t`).
    t: Vec2,
    /// The grid lines it rests on, by label.
    lines: Vec<String>,
    /// Their largest miss after it (drawing units).
    worst: f64,
    /// The lines that agreed with the vote but miss the fit by over [`GRID_FIT_IN`], by label.
    left_out: Vec<String>,
}

/// The unit direction of a grid line, pointing into the half plane `x > 0` (or straight up).
fn grid_dir(g: &Grid) -> Option<Vec2> {
    let v = g.b - g.a;
    let l = v.len();
    if !(l.is_finite() && l > 1e-9) {
        return None;
    }
    let u = v * (1.0 / l);
    Some(if u.x < -1e-12 || (u.x.abs() <= 1e-12 && u.y < 0.0) { u * -1.0 } else { u })
}

/// The shift (no scale: storeys share one drawing scale) taking a storey's grid lines `mine` onto
/// the reference's `reference` by their DRAWN lines: each line matched with the reference's of
/// its label and direction gives the shift across that direction; per direction, the shift the
/// most labels agree with within [`GRID_VOTE_IN`] (a tag read as a bubble, a grid label read off
/// another view, agrees with none; two copies of the reference's plan agreeing equally: the one
/// nearer `guess`, where the storey stands now); then the least-squares shift over all the lines
/// agreeing, every line within [`GRID_FIT_IN`] of it (those further are left out and named).
/// Two directions apart by 30° or more, each with [`MIN_STOREY_GRID_LINES`] lines, are needed.
fn grid_line_shift(mine: &[Grid], reference: &[Grid], guess: Vec2, k: f64) -> std::result::Result<LineShift, String> {
    // Per direction (the normal across it): each label's shifts across it.
    let mut fams: Vec<(Vec2, Vec<(String, f64)>)> = Vec::new();
    let mut pairs = 0usize;
    'outer: for g in mine.iter().take(MAX_ITEMS) {
        let Some(u) = grid_dir(g) else { continue };
        for h in reference.iter().take(MAX_ITEMS).filter(|h| h.label.eq_ignore_ascii_case(&g.label)) {
            let Some(w) = grid_dir(h) else { continue };
            if u.cross(w).abs() > GRID_PARALLEL {
                continue;
            }
            pairs += 1;
            if pairs > MAX_LINE_PAIRS {
                break 'outer;
            }
            let n = Vec2::new(-w.y, w.x);
            let d = n.dot(h.a - g.a);
            let label = g.label.to_ascii_uppercase();
            match fams.iter_mut().find(|(m, _)| m.cross(n).abs() <= GRID_PARALLEL) {
                Some((m, list)) => list.push((label, if m.dot(n) < 0.0 { -d } else { d })),
                None => fams.push((n, vec![(label, d)])),
            }
        }
    }
    let tol = GRID_VOTE_IN * k;
    // Per direction, the shift most labels agree with and each label's line nearest it.
    let mut rows: Vec<(Vec2, String, f64)> = Vec::new();
    let mut dirs: Vec<Vec2> = Vec::new();
    for (n, list) in &fams {
        let want = n.dot(guess);
        let labels_near = |d: f64| {
            let mut ls: Vec<&str> = list.iter().filter(|(_, e)| (e - d).abs() <= tol).map(|(l, _)| l.as_str()).collect();
            ls.sort_unstable();
            ls.dedup();
            ls.len()
        };
        let Some(&(_, best)) =
            list.iter().max_by(|a, b| labels_near(a.1).cmp(&labels_near(b.1)).then_with(|| (b.1 - want).abs().total_cmp(&(a.1 - want).abs())))
        else {
            continue;
        };
        if labels_near(best) < MIN_STOREY_GRID_LINES {
            continue;
        }
        let mut each: std::collections::BTreeMap<&str, f64> = std::collections::BTreeMap::new();
        for (l, e) in list.iter().filter(|(_, e)| (e - best).abs() <= tol) {
            if each.get(l.as_str()).is_none_or(|x| (e - best).abs() < (x - best).abs()) {
                each.insert(l.as_str(), *e);
            }
        }
        rows.extend(each.into_iter().map(|(l, e)| (*n, l.to_string(), e)));
        dirs.push(*n);
    }
    // The least-squares shift of the lines kept; a line missing it by over GRID_FIT_IN out, once.
    let solve = |rows: &[(Vec2, String, f64)]| -> Option<Vec2> {
        let (mut a, mut b, mut c, mut p, mut q) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (n, _, d) in rows {
            a += n.x * n.x;
            b += n.x * n.y;
            c += n.y * n.y;
            p += n.x * d;
            q += n.y * d;
        }
        let det = a * c - b * b;
        // The normals are unit vectors: two directions apart make the system well posed.
        (det > 1e-6 * (a + c).powi(2)).then(|| Vec2::new((p * c - q * b) / det, (q * a - p * b) / det)).filter(|t| t.x.is_finite() && t.y.is_finite())
    };
    let spread = |rows: &[(Vec2, String, f64)]| {
        // Two directions 30° or more apart, each with enough lines.
        let count = |m: &Vec2| rows.iter().filter(|(n, _, _)| n.cross(*m).abs() <= GRID_PARALLEL).count();
        dirs.iter()
            .filter(|m| count(m) >= MIN_STOREY_GRID_LINES)
            .any(|m| dirs.iter().any(|o| o.cross(*m).abs() >= 0.5 && count(o) >= MIN_STOREY_GRID_LINES))
    };
    if !spread(&rows) {
        let agree = rows.len();
        return Err(format!("only {agree} grid lines agree, not {MIN_STOREY_GRID_LINES} in each of two directions"));
    }
    let Some(t0) = solve(&rows) else { return Err("its grid lines fix no shift".into()) };
    let fit_tol = GRID_FIT_IN * k;
    let (kept, out): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(n, _, d)| (n.dot(t0) - d).abs() <= fit_tol);
    let mut left_out: Vec<String> = out.into_iter().map(|(_, l, _)| l).collect();
    left_out.sort();
    left_out.dedup();
    if !spread(&kept) {
        return Err(format!("its grid lines miss each other by over {GRID_FIT_IN}\" ({} left out: {})", left_out.len(), some_labels(&left_out)));
    }
    let Some(t) = solve(&kept) else { return Err("its grid lines fix no shift".into()) };
    let worst = kept.iter().map(|(n, _, d)| (n.dot(t) - d).abs()).fold(0.0, f64::max);
    let mut lines: Vec<String> = kept.into_iter().map(|(_, l, _)| l).collect();
    lines.sort();
    Ok(LineShift { t, lines, worst, left_out })
}

/// The job build's storeys onto each other by their architectural plans' DRAWN grid lines: each
/// storey drawn in `d` with a base (from its shell's corner, or its rooms) gets the base its grid
/// lines give onto the lowest storey with grids ([`grid_line_shift`]: a shift, no scale; every
/// line used within 1/8" of it), moving it at most `max_move` (drawing units). The storeys moved
/// (and by how much, in inches), why the others weren't, and the storeys whose grids put them
/// further off than `max_move` (their name and how far, inches: a stack the grids don't confirm,
/// Q6735). Q6837: by intersections matched by label with a free scale, a storey whose region
/// also holds an enlarged plan's grids or tags read as bubbles found no fit (or a scale a hair
/// off 1 that moved a base far from the origin by an inch), and kept its rooms' place.
pub(crate) fn align_storeys(d: &Drawing, sp: &mut BuildingSpec, max_move: f64) -> (Vec<String>, Vec<String>, Vec<(String, f64)>) {
    let found = levels_grids(d, None, sp, PLAN_DISCIPLINE, false);
    // The storeys drawn here with a base and grids: name, elevation, base.
    let usable: Vec<(&LevelGrids, f64, Vec2)> = found
        .iter()
        .filter(|l| l.grids.len() >= 2 * MIN_STOREY_GRID_LINES)
        .filter_map(|l| {
            let x = sp.level(&l.level).filter(|x| x.sheet.is_none() && x.region.is_some())?;
            let b = x.base?;
            Some((l, x.elevation_ft, Vec2::new(b[0], b[1])))
        })
        .collect();
    let Some(&(reference, _, ref_base)) = usable.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else { return (Vec::new(), Vec::new(), Vec::new()) };
    let k = reference.k;
    let (mut moved, mut not, mut off) = (Vec::new(), Vec::new(), Vec::new());
    for &(l, _, old) in usable.iter().filter(|u| u.0.level != reference.level) {
        // Where it stands now: its base on the reference's.
        let shift = match grid_line_shift(&l.grids, &reference.grids, ref_base - old, k) {
            Ok(f) => f,
            Err(why) => {
                not.push(format!("{}: {why} with {}'s", l.level, reference.level));
                continue;
            }
        };
        let base = ref_base - shift.t;
        let by = base.dist(old);
        if by > max_move {
            not.push(format!("{}: its grids put it {:.1}\" off its base, more than {:.1}\"", l.level, by / k, max_move / k));
            off.push((l.level.clone(), by / k));
            continue;
        }
        if by <= 1e-6 * k.max(1e-9) {
            continue;
        }
        if let Some(x) = sp.levels.iter_mut().find(|x| x.name == l.level) {
            x.base = Some([(base.x * 1e6).round() / 1e6, (base.y * 1e6).round() / 1e6]);
            let mut said = format!(
                "{} by ({:.2}\", {:.2}\") onto {} ({} grid lines, within {:.2}\")",
                l.level,
                (base.x - old.x) / k,
                (base.y - old.y) / k,
                reference.level,
                shift.lines.len(),
                shift.worst / k
            );
            if !shift.left_out.is_empty() {
                said.push_str(&format!("; left out, over {GRID_FIT_IN}\" off: {}", some_labels(&shift.left_out)));
            }
            moved.push(said);
        }
    }
    (moved, not, off)
}

fn run_columns(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "grids.columns")?;
    let level = str_param(p, key::LEVEL).ok_or_else(|| bad("grids.columns", "`level` is required"))?;
    let level = sp.level(level).map(|l| l.name.clone()).ok_or_else(|| bad("grids.columns", format!("there is no level named {level}")))?;
    let to_level = match str_param(p, "to_level") {
        Some(t) => Some(sp.level(t).map(|l| l.name.clone()).ok_or_else(|| bad("grids.columns", format!("there is no level named {t}")))?),
        None => None,
    };
    if let Some(f) = sp.level(&level).and_then(|l| l.sheet.as_ref()) {
        return Err(bad("grids.columns", format!("{level} is drawn on its own sheet ({f}): open that drawing and run grids.columns there")));
    }
    let found = by_level(s, &sp, PLAN_DISCIPLINE, false)?;
    let d = s.doc()?;
    let k = units_per_inch(d);
    let Some(LevelGrids { xs, .. }) = found.iter().find(|l| l.level == level) else { return Err(bad("grids.columns", "no grids on that level")) };
    let all = plan_objects(d);
    let structural = |e: &Entity| {
        let up = e.common.layer.to_ascii_uppercase();
        up.starts_with("S-") || up.contains("COL") || sp.role(&e.common.layer).is_some_and(|r| r.role == Role::Column)
    };
    let mut columns: Vec<GridColumn> = Vec::new();
    for (label, at) in xs.iter().take(MAX_ITEMS) {
        let shape = all.iter().filter(|e| structural(e)).find_map(|e| {
            let (outline, round): (Vec<Vec2>, bool) = match &e.kind {
                EntityKind::Circle(c) => (vec![c.center.xy() - Vec2::new(c.radius, c.radius), c.center.xy() + Vec2::new(c.radius, c.radius)], true),
                EntityKind::LwPolyline(pl) if pl.closed && pl.vertices.len() >= 3 => {
                    (Polyline { vertices: pl.vertices.clone(), closed: true }.tessellate(1e-3), false)
                }
                _ => return None,
            };
            let b = cadaddy_geom::Bounds2::from_points(outline.iter().copied());
            (!b.is_empty() && b.width() <= 48.0 * k && b.height() <= 48.0 * k && b.center().dist(*at) <= 6.0 * k).then_some((b, round, e.handle))
        });
        if let Some((b, round, source)) = shape {
            let r8 = |v: f64| (v / k * 8.0).round() / 8.0;
            columns.push(GridColumn {
                level: level.clone(),
                grid: label.clone(),
                at: [at.x, at.y],
                size_in: [r8(b.width()), r8(b.height())],
                round,
                to_level: to_level.clone(),
                source: source.hex(),
                status: "rule".into(),
            });
        }
    }
    let apply = bool_or(p, "apply", false);
    let out = json!({ "columns": serde_json::to_value(&columns).unwrap_or(Value::Null), "applied": apply });
    if apply {
        sp.columns.retain(|c| c.level != level);
        sp.columns.extend(columns);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(out)
}

/// The spec's grid columns into model space: prisms from their level's floor to the top of their
/// storey (or of `to_level`'s). The count.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec) -> usize {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let k = upf / 12.0;
    if !sp.columns.is_empty() && d.layer("3D-Columns").is_none() {
        d.layers.push(cadaddy_doc::Layer { name: "3D-Columns".into(), color: cadaddy_doc::color::Color::Index(8), ..cadaddy_doc::Layer::default() });
    }
    let mut n = 0;
    for c in sp.columns.iter().take(MAX_ITEMS * 10) {
        let Some(level) = sp.level(&c.level) else { continue };
        let top_level = c.to_level.as_ref().and_then(|t| sp.level(t)).unwrap_or(level);
        let (z0, z1) = (level.elevation_ft * upf, (top_level.elevation_ft + top_level.height_ft) * upf);
        let at = Vec2::new(c.at[0], c.at[1]);
        let (w, h) = (c.size_in[0] * k / 2.0, c.size_in[1] * k / 2.0);
        let outline: Vec<Vec2> = if c.round {
            (0..24).map(|i| at + Vec2::from_angle(f64::from(i) * std::f64::consts::TAU / 24.0) * w).collect()
        } else {
            vec![at + Vec2::new(-w, -h), at + Vec2::new(w, -h), at + Vec2::new(w, h), at + Vec2::new(-w, h)]
        };
        let Some(m) = super::bspec::prism(&outline, z0, z1) else { continue };
        let t = |code: i32, v: String| RawTag { code, value: v };
        // The outline it was read from (none for a column typed into the spec).
        let source = Handle::parse_hex(&c.source).filter(|h| h.0 != 0).map(|h| h.hex()).unwrap_or_default();
        let mut xdata = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, "column".into()),
            t(1000, level.name.clone()),
            t(1000, source),
            t(1000, format!("grid:{}", c.grid)),
        ];
        if !c.status.is_empty() {
            // One provenance mark (Q6216): a column a rule put at a grid crossing is inferred.
            let made = cadaddy_walk3d::Made::parse(&c.status).unwrap_or(if c.status.eq_ignore_ascii_case("rule") {
                cadaddy_walk3d::Made::Inferred
            } else {
                cadaddy_walk3d::Made::Drawn
            });
            xdata.extend(super::provenance::tags(made, &super::provenance::rule("A-GRID-COLUMN").basis_for(&format!("grid {}", c.grid))));
        }
        if d.add(&Space::Model, Common { layer: "3D-Columns".into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).is_ok() {
            n += 1;
        }
    }
    n
}

/// The build part of a structural grid line (`bim.tree`: Structure ▸ Grids; IFC: an axis of the
/// storey's `IfcGrid`). Not `grid`: that is a ceiling grid.
pub const GRID_PART: &str = "structural-grid";
/// The layer the built grid lines are on.
const GRID_LAYER: &str = "3D-Grids";

/// The building's structural grid as `model.build` builds it: the level whose plan it was read
/// from, its lines (label, from, to, plan coordinates) and the sheets read.
#[derive(Debug, Default)]
pub(crate) struct BuiltGrid {
    pub level: String,
    pub lines: Vec<(String, Vec2, Vec2)>,
    pub plan: Vec<String>,
    /// Grid spacings the plan's dimension strings put more than 1" off.
    pub checks: Vec<DimCheck>,
}

impl BuiltGrid {
    pub(crate) fn to_json(&self) -> Value {
        if self.lines.is_empty() {
            return json!({ "lines": 0 });
        }
        let mut v = json!({
            key::LEVEL: self.level,
            "lines": self.lines.len(),
            "labels": self.lines.iter().map(|l| l.0.clone()).collect::<Vec<_>>(),
        });
        if !self.plan.is_empty() {
            v["plan"] = json!(self.plan);
        }
        if !self.checks.is_empty() {
            v["dimensionChecks"] = json!(self.checks.iter().map(DimCheck::to_json).collect::<Vec<_>>());
        }
        v
    }
}

/// The part of the segment `a`–`b` inside the box `lo`–`hi` (Liang–Barsky); none when it misses.
fn clip(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2) -> Option<(Vec2, Vec2)> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [(-d.x, a.x - lo.x), (d.x, hi.x - a.x), (-d.y, a.y - lo.y), (d.y, hi.y - a.y)] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let t = q / p;
        if p < 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 > t1 {
            return None;
        }
    }
    Some((a + d * t0, a + d * t1))
}

/// A label a structural grid carries: a number (`1`–`999`), a letter (not `I` or `O`, which
/// grids skip), a doubled letter (`AA`), or a grid between two of those (`C.8`, `4.5`). A sheet
/// reference in a callout bubble (`Q901`), a room number with a letter (`250C`) or a tag (`T7`)
/// is not one.
fn model_grid_label(label: &str) -> bool {
    let l = label.trim().to_ascii_uppercase();
    let (head, tail) = match l.split_once('.') {
        Some((h, t)) => (h, Some(t)),
        None => (l.as_str(), None),
    };
    let digits = |t: &str, n: usize| !t.is_empty() && t.len() <= n && t.bytes().all(|b| b.is_ascii_digit());
    let letters = match head.as_bytes() {
        [c] => c.is_ascii_uppercase() && *c != b'I' && *c != b'O',
        [a, b] => a.is_ascii_uppercase() && a == b,
        _ => false,
    };
    (letters || digits(head, 3)) && tail.is_none_or(|t| digits(t, 2))
}

/// Whether bubble `b` stands in a row of grid bubbles of its family (numbers, or letters): on one
/// line across or down, at least three different grid labels of it in sequence (`A B C`), at
/// least three quarters of the row's labels different. A label the drawing repeats in the row
/// (a misread letter) doesn't break it, as it does [`grid_bubbles`]'s row; a corridor's
/// alternating marks (`E G E G`) are still no row.
fn in_grid_row(all: &[Bubble], b: &Bubble) -> bool {
    let family = |l: &str| l.chars().next().is_some_and(|c| c.is_ascii_digit());
    let row = |same: &dyn Fn(&Bubble) -> bool, along: &dyn Fn(Vec2) -> f64| {
        let mut row: Vec<(f64, String)> = all
            .iter()
            .filter(|o| same(o) && family(&o.label) == family(&b.label) && model_grid_label(&o.label))
            .map(|o| (along(o.at), o.label.to_ascii_uppercase()))
            .take(MAX_ITEMS)
            .collect();
        let distinct: std::collections::BTreeSet<&str> = row.iter().map(|(_, l)| l.as_str()).collect();
        if distinct.len() < 3 || (distinct.len() as f64) < 0.75 * row.len() as f64 {
            return false;
        }
        row.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut ords: Vec<i64> = row.iter().filter_map(|(_, l)| grid_ordinal(l)).collect();
        ords.dedup();
        ords.windows(3).any(|w| {
            let (d1, d2) = (w[1] - w[0], w[2] - w[1]);
            d1 == d2 && d1.abs() == 1
        })
    };
    row(&|o: &Bubble| (o.at.x - b.at.x).abs() <= 0.5 * b.r, &|p: Vec2| p.y) || row(&|o: &Bubble| (o.at.y - b.at.y).abs() <= 0.5 * b.r, &|p: Vec2| p.x)
}

/// The structural grid one plan shows: its grids ([`grids_with`]) that carry a grid's
/// label and have a grid bubble on their line (a line ends at it through its centre, or it stands
/// in a row of its family: [`grid_bubbles`], [`in_grid_row`]), each label once (its longest
/// line), each line laid across a row of bubbles cut to the grid's extent.
fn plan_grid(d: &Drawing, ents: &[&Arc<Entity>], k: f64) -> Vec<Grid> {
    let all = bubbles(d, ents, k);
    let mut ok: Vec<(Vec2, f64, String)> = grid_bubbles(d, ents, k, false).into_iter().filter(|b| model_grid_label(&b.2)).collect();
    for b in all.iter().filter(|b| model_grid_label(&b.label)) {
        if ok.len() < MAX_ITEMS && !ok.iter().any(|(at, _, l)| l == &b.label && at.dist(b.at) <= 0.5 * b.r) && in_grid_row(&all, b) {
            ok.push((b.at, b.r, b.label.clone()));
        }
    }
    // A grid bubble of its label on the grid's line (at either end), or the bubble it was read
    // from when that was moved aside on a leader.
    let on_line = |g: &Grid| {
        let (u, len) = (g.b - g.a, g.a.dist(g.b));
        ok.iter().any(|(at, r, l)| {
            l.eq_ignore_ascii_case(&g.label)
                && len > 1e-9
                && ((g.bubble_off > 0.0 && at.dist(g.bubble) <= 0.5 * r)
                    || u.cross(*at - g.a).abs() / len <= *r && {
                        let t = u.dot(*at - g.a) / len;
                        t >= -2.0 * r && t <= len + 2.0 * r
                    })
        })
    };
    let mut one: Vec<(Grid, (bool, usize))> = Vec::new();
    // Every bubble (a label on more than both ends of a line, as a keynote's or a tag's number
    // repeats it, is checked by its own bubbles, not dropped): the one whose bubble stands in its
    // row of grid bubbles first (a section mark carrying a grid's letter does not), then the one
    // the grid dimension strings witness, then a drawn line, then the longest.
    let found: Vec<Grid> = grids_with(d, ents, k, false, false).into_iter().filter(|g| model_grid_label(&g.label) && on_line(g)).collect();
    let rank = rank_grids(&found, &all, ents, k, |g, h| g.label.eq_ignore_ascii_case(&h.label));
    for (g, r) in found.into_iter().zip(rank) {
        let key = |g: &Grid, r: (bool, usize)| (r.0, r.1, g.drawn, g.a.dist(g.b));
        match one.iter_mut().find(|o| o.0.label.eq_ignore_ascii_case(&g.label)) {
            Some(o) if key(&o.0, o.1) < key(&g, r) => *o = (g, r),
            Some(_) => {}
            None => one.push((g, r)),
        }
    }
    let one: Vec<Grid> = one.into_iter().map(|(g, _)| g).collect();
    if one.len() < 2 {
        return Vec::new();
    }
    // The grid's extent: its bubbles and drawn lines, and a bubble's size round them. A line
    // laid across a row of bubbles is cut to it; a drawn line is kept as drawn.
    let extent = cadaddy_geom::Bounds2::from_points(one.iter().flat_map(|g| {
        let line = g.drawn.then_some([g.a, g.b]);
        std::iter::once(g.bubble).chain(line.into_iter().flatten())
    }));
    let pad = 24.0 * k;
    let (lo, hi) = (extent.min - Vec2::new(pad, pad), extent.max + Vec2::new(pad, pad));
    one.into_iter()
        .filter_map(|g| {
            let (a, b) = if g.drawn { (g.a, g.b) } else { clip(g.a, g.b, lo, hi)? };
            (a.dist(b) >= 120.0 * k).then_some(Grid { a, b, ..g })
        })
        .collect()
}

/// How good a plan's grid is as the building's: lines both ways first, then how many.
fn grid_score(gs: &[Grid]) -> (bool, usize) {
    let Some(first) = gs.first() else { return (false, 0) };
    let u = first.b - first.a;
    let across = gs.iter().any(|g| {
        let v = g.b - g.a;
        u.cross(v).abs() > 0.17 * u.len() * v.len()
    });
    (across, gs.len())
}

/// The box of the walls built on each level (before the levels are stacked), by level name.
fn built_walls(d: &Drawing) -> Vec<(String, cadaddy_geom::Bounds2)> {
    let mut out: Vec<(String, cadaddy_geom::Bounds2)> = Vec::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall")) {
        let Some(level) = super::bspec::made_level(e) else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        if let Some(x) = out.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&level)) {
            x.1 = x.1.union(&b);
        } else if out.len() < MAX_ITEMS {
            out.push((level, b));
        }
    }
    out
}

/// The building's one structural grid: read from the lowest storey drawn in this drawing whose
/// architectural plan shows at least two grids, on the plan its walls are built from (the grid
/// is in the model's coordinates). Each of the storey's architectural plan sheets (as the set's
/// sheet links place them: its floor plan, its enlarged plans, each repeating part of the grid)
/// that holds the middle of its built walls is read alone, and the one with the best grid
/// ([`grid_score`]) is the reference; a sheet elsewhere in the set (an enlarged plan, another
/// wing's plan) is not, whatever its grid. A storey without links, or with no walls built, is
/// read from its region (as `levels.align` reads it).
fn reference_grid(d: &Drawing, sp: &BuildingSpec) -> Option<(String, Vec<Grid>, Vec<String>, Vec<DimCheck>)> {
    let k = units_per_inch(d);
    let all = plan_objects(d);
    let walls = built_walls(d);
    let mut centres: Option<Vec<Option<Vec2>>> = None;
    let mut here: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().filter(|l| l.sheet.is_none()).collect();
    here.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    for l in here.into_iter().take(MAX_ITEMS) {
        let (mut own, _) = plan_rects(sp, &l.name, l.region, PLAN_DISCIPLINE);
        own.dedup_by(|a, b| a.0 == b.0);
        // Round its built walls: the walls' box and as much again round it, 40' at least (a grid's
        // bubbles stand off the building).
        let near = walls.iter().find(|(n, _)| n.eq_ignore_ascii_case(&l.name)).map(|(_, w)| {
            let pad = (0.5 * w.width().max(w.height())).max(480.0 * k);
            own.retain(|(r, _)| holds(r, w.center()));
            [w.min.x - pad, w.min.y - pad, w.max.x + pad, w.max.y + pad]
        });
        let mut best: Option<(Vec<Grid>, Vec<String>, Vec<&Arc<Entity>>)> = None;
        let mut consider = |gs: Vec<Grid>, plan: Vec<String>, mine| {
            if gs.len() >= 2 && best.as_ref().is_none_or(|(b, ..)| grid_score(&gs) > grid_score(b)) {
                best = Some((gs, plan, mine));
            }
        };
        if own.is_empty() {
            let (mut mine, plan) = level_objects(d, sp, l, &all, PLAN_DISCIPLINE);
            if let Some(r) = &near {
                mine.retain(|e| {
                    let b = cadaddy_doc::entity_bounds(d, e, 0);
                    !b.is_empty() && holds(r, b.center())
                });
            }
            consider(plan_grid(d, &mine, k), plan, mine);
        } else {
            let cs = centres.get_or_insert_with(|| {
                all.iter()
                    .map(|e| {
                        let b = cadaddy_doc::entity_bounds(d, e, 0);
                        (!b.is_empty()).then(|| b.center())
                    })
                    .collect()
            });
            for (r, number) in own.iter().take(MAX_ITEMS) {
                let mine: Vec<&Arc<Entity>> = all.iter().zip(cs.iter()).filter(|(_, c)| c.is_some_and(|c| holds(r, c))).map(|(e, _)| *e).collect();
                consider(plan_grid(d, &mine, k), vec![number.clone()], mine);
            }
        }
        if let Some((gs, plan, mine)) = best {
            // Its spacings against the plan's dimension strings (reported, the lines kept as drawn).
            let checks = dim_checks(&gs, &dim_spans(&mine, k), k);
            return Some((l.name.clone(), gs, plan, checks));
        }
    }
    None
}

/// The building's structural grid into model space (Q6407): each grid line a model element on its
/// level's floor, labelled, drawn (read from the plan's bubbles and lines), so the model tree,
/// views and IFC export (`IfcGrid`) hold it. `model.build` stacks it with its level and copies it
/// to every building the plan stands for.
pub(crate) fn build_grid(d: &mut Drawing, sp: &BuildingSpec) -> BuiltGrid {
    let Some((level, lines, plan, checks)) = reference_grid(d, sp) else { return BuiltGrid::default() };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let z = sp.level(&level).map_or(0.0, |l| l.elevation_ft * upf);
    if d.layer(GRID_LAYER).is_none() {
        d.layers.push(cadaddy_doc::Layer { name: GRID_LAYER.into(), color: cadaddy_doc::color::Color::Index(8), ..cadaddy_doc::Layer::default() });
    }
    let mut out = BuiltGrid { level: level.clone(), lines: Vec::new(), plan, checks };
    for g in lines.iter().take(MAX_ITEMS) {
        let t = |code: i32, v: String| RawTag { code, value: v };
        let label: String = g.label.trim().chars().take(16).collect();
        let mut xdata = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, GRID_PART.into()),
            t(1000, level.chars().take(255).collect()),
            t(1000, String::new()),
            t(1000, format!("grid:{label}")),
            t(1000, format!("type:Grid {label}")),
        ];
        xdata.extend(super::provenance::tags(cadaddy_walk3d::Made::Drawn, ""));
        let kind = EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(g.a.x, g.a.y, z), b: cadaddy_geom::Vec3::new(g.b.x, g.b.y, z) });
        if d.add(&Space::Model, Common { layer: GRID_LAYER.into(), xdata: xdata.into(), ..Common::default() }, kind).is_ok() {
            out.lines.push((label, g.a, g.b));
        }
    }
    out
}

/// Grid intersections per level (on its architectural plan) and per sheet, to put a point of an
/// enlarged or partial plan onto its level's plan by the grid lines its view shows (a view of an
/// enlarged sheet shares no room number with the floor plan, but shows the same grid bubbles).
pub(crate) struct GridPlacer {
    k: f64,
    upf: f64,
    levels: Vec<(String, Vec<(String, Vec2)>)>,
    sheets: Vec<([f64; 4], Vec<(String, Vec2)>)>,
    /// The views on those sheets, smallest first: a sheet of several enlarged views repeats the
    /// same grids at other places (and a view's grid drawn across the sheet crosses its
    /// neighbours'), so a point in a view goes by its own view's grids.
    views: Vec<([f64; 4], Vec<(String, Vec2)>)>,
    /// Per level then per sheet: objects, bubbles and grids found (for the progress lines).
    counts: Vec<(usize, usize, usize)>,
}

/// Fewest shared grid intersections for a fit.
const MIN_GRID_PAIRS: usize = 3;

/// How far round a view its grid bubbles are looked for, a share of its longer side (a view's
/// region may be the plan it draws without the bubbles round it).
const VIEW_BUBBLE_MARGIN: f64 = 0.12;

impl GridPlacer {
    /// `levels`: each level's key and its architectural plan's region; `sheets`: the rectangles
    /// of the sheets whose points may need placing; `views`: the regions of the views drawn on
    /// them (a view off those sheets is left out).
    pub(crate) fn new(d: &Drawing, upf: f64, levels: &[(String, [f64; 4])], sheets: &[[f64; 4]], views: &[[f64; 4]]) -> Self {
        let k = units_per_inch(d);
        let objs: Vec<(Vec2, &Arc<Entity>)> = plan_objects(d)
            .into_iter()
            .filter_map(|e| {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                (!b.is_empty()).then(|| (b.center(), e))
            })
            .collect();
        let inside = |r: &[f64; 4], c: Vec2| c.x >= r[0].min(r[2]) && c.x <= r[0].max(r[2]) && c.y >= r[1].min(r[3]) && c.y <= r[1].max(r[3]);
        let mut counts = Vec::new();
        let mut xs_in = |r: &[f64; 4], one_floor: bool, from: &[(Vec2, &Arc<Entity>)]| {
            let mine: Vec<&Arc<Entity>> = from.iter().filter(|(c, _)| inside(r, *c)).map(|(_, e)| *e).collect();
            let gs = grids_with(d, &mine, k, true, one_floor);
            counts.push((mine.len(), bubbles(d, &mine, k).len(), gs.len()));
            intersections(&gs, k)
        };
        let levels: Vec<(String, Vec<(String, Vec2)>)> = levels.iter().map(|(key, r)| (key.clone(), xs_in(r, true, &objs))).collect();
        let mut on_views = Vec::new();
        let mut sheet_xs = Vec::new();
        for r in sheets {
            let mine: Vec<(Vec2, &Arc<Entity>)> = objs.iter().filter(|(c, _)| inside(r, *c)).copied().collect();
            sheet_xs.push((*r, xs_in(r, false, &mine)));
            // Its views (by their middles), each by its own objects.
            for v in views.iter().filter(|v| inside(r, Vec2::new(0.5 * (v[0] + v[2]), 0.5 * (v[1] + v[3])))).take(MAX_ITEMS) {
                // Its bubbles stand just off the plan it draws.
                let m = VIEW_BUBBLE_MARGIN * (v[2] - v[0]).abs().max((v[3] - v[1]).abs());
                let wide = [v[0].min(v[2]) - m, v[1].min(v[3]) - m, v[0].max(v[2]) + m, v[1].max(v[3]) + m];
                on_views.push((*v, xs_in(&wide, false, &mine)));
            }
        }
        let area = |r: &[f64; 4]| ((r[2] - r[0]) * (r[3] - r[1])).abs();
        on_views.sort_by(|a, b| area(&a.0).total_cmp(&area(&b.0)));
        GridPlacer { k, upf, levels, sheets: sheet_xs, views: on_views, counts }
    }

    /// How many grid intersections each level's plan and each sheet gave (for the progress lines).
    pub(crate) fn summary(&self) -> String {
        let lv: Vec<String> = self.levels.iter().map(|(k, xs)| format!("{k}:{}", xs.len())).collect();
        let sh: Vec<usize> = self.sheets.iter().map(|(_, xs)| xs.len()).collect();
        let n = self.levels.len();
        format!("plans {lv:?} (objects, bubbles, grids {:?}); sheets {sh:?}", &self.counts[..n.min(self.counts.len())])
    }

    /// The scale and offset that put `p` (on one of the sheets) onto the plan of the level keyed
    /// `level`, from the grid intersections of `p`'s own view (the nearest of each label).
    pub(crate) fn place(&self, p: [f64; 2], level: &str) -> Option<(f64, [f64; 2])> {
        let at = Vec2::new(p[0], p[1]);
        let inside = |r: &[f64; 4]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
        let sheet = &self.sheets.iter().find(|(r, _)| inside(r))?.1;
        let (_, plan) = self.levels.iter().find(|(key, _)| key == level)?;
        // Its own view's grids first; else the sheet's (a view no region was found for, one with
        // no grids of its own, or a region that took in only part of its view).
        let view = self.views.iter().find(|(r, xs)| inside(r) && !xs.is_empty());
        view.and_then(|(_, xs)| self.place_by(xs, at, plan)).or_else(|| self.place_by(sheet, at, plan))
    }

    /// [`Self::place`] by the grid intersections `xs` of the sheet or view `at` is on, onto `plan`'s.
    fn place_by(&self, xs: &[(String, Vec2)], at: Vec2, plan: &[(String, Vec2)]) -> Option<(f64, [f64; 2])> {
        // The nearest instance of each label: the view `p` is in repeats its labels elsewhere.
        let mut near: Vec<(&str, Vec2, f64)> = Vec::new();
        for (label, q) in xs {
            let d = q.dist(at);
            match near.iter_mut().find(|(l, _, _)| *l == label.as_str()) {
                Some(n) if d < n.2 => *n = (label.as_str(), *q, d),
                Some(_) => {}
                None => near.push((label.as_str(), *q, d)),
            }
        }
        near.sort_by(|a, b| a.2.total_cmp(&b.2));
        let on_plan = |l: &str| {
            let hits: Vec<Vec2> = plan.iter().filter(|(x, _)| x == l).map(|(_, q)| *q).collect();
            (hits.len() == 1).then(|| hits[0])
        };
        // Consensus: each two of the nearest matches give a scale and offset; the one most of
        // the others agree with wins (a neighbouring view's label, or a tag, agrees with none).
        let cands: Vec<(Vec2, Vec2)> = near.iter().take(12).filter_map(|(l, q, _)| Some((*q, on_plan(l)?))).collect();
        let tol = 1.5 * self.upf.max(12.0 * self.k);
        let mut best: Option<(usize, f64, Vec2)> = None;
        for i in 0..cands.len() {
            for j in i + 1..cands.len() {
                let Some((s, t, _)) = fit(&[cands[i], cands[j]]) else { continue };
                if !(0.1..=10.0).contains(&s) || cands[i].0.dist(cands[j].0) < 1e-6 {
                    continue;
                }
                let agree: Vec<(Vec2, Vec2)> = cands.iter().copied().filter(|(a, b)| (*a * s + t).dist(*b) <= tol).collect();
                // Crossings along one grid line fix the place along it only: they must spread
                // both ways (two grids at least each way).
                let spread = cadaddy_geom::Bounds2::from_points(agree.iter().map(|(_, b)| *b));
                let both_ways = !spread.is_empty() && spread.width() > 2.0 * tol && spread.height() > 2.0 * tol;
                if agree.len() >= MIN_GRID_PAIRS && both_ways && best.as_ref().is_none_or(|b| agree.len() > b.0) {
                    // The fit of all that agree.
                    if let Some((s2, t2, miss)) = fit(&agree).filter(|f| f.2 <= tol && (0.1..=10.0).contains(&f.0)) {
                        let _ = miss;
                        best = Some((agree.len(), s2, t2));
                    }
                }
            }
        }
        if let Some((_, s, t)) = best {
            return Some((s, [t.x, t.y]));
        }
        None
    }
}

/// The screened (grey) background drawings of sheets: each view of an MEP or low-voltage sheet is
/// drawn over the architectural plan in grey, and a view with no grid bubble or room number is
/// put onto the plan by its background's outline.
pub(crate) struct Backgrounds {
    /// Per sheet rectangle, the outlines of its background drawings, largest first.
    sheets: Vec<([f64; 4], Vec<cadaddy_geom::Bounds2>)>,
    /// Per sheet, points along its background lines (every foot).
    lines: Vec<Vec<Vec2>>,
}

/// Grid cell for joining background lines into drawings, inches of the drawing.
const BACKGROUND_CELL_IN: f64 = 48.0;

impl Backgrounds {
    pub(crate) fn new(d: &Drawing, sheets: &[[f64; 4]]) -> Self {
        let k = units_per_inch(d);
        let grey = |c: &cadaddy_doc::color::Color| match c {
            cadaddy_doc::color::Color::True(rgb) => {
                let (r, g, b) = (rgb.0, rgb.1, rgb.2);
                r.min(g).min(b) >= 110 && r.max(g).max(b) - r.min(g).min(b) <= 24 && r.max(g).max(b) < 250
            }
            _ => false,
        };
        let cell = BACKGROUND_CELL_IN * k;
        let mut by_sheet: Vec<Vec<Vec2>> = vec![Vec::new(); sheets.len()];
        let mut lines: Vec<Vec<Vec2>> = vec![Vec::new(); sheets.len()];
        for e in plan_objects(d) {
            if !grey(&e.common.color) || !matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)) {
                continue;
            }
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            if b.is_empty() {
                continue;
            }
            let c = b.center();
            if let Some(i) = sheets.iter().position(|r| c.x >= r[0] && c.x <= r[2] && c.y >= r[1] && c.y <= r[3]) {
                by_sheet[i].extend([b.min, b.max, c]);
                lines[i].extend(line_samples(&[e], 12.0 * k));
            }
        }
        let clusters = |pts: &[Vec2]| -> Vec<cadaddy_geom::Bounds2> {
            use std::collections::{HashMap, HashSet};
            let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
            let mut cells: HashMap<(i64, i64), Vec<Vec2>> = HashMap::new();
            for p in pts {
                cells.entry(key(*p)).or_default().push(*p);
            }
            let mut seen: HashSet<(i64, i64)> = HashSet::new();
            let mut out = Vec::new();
            for start in cells.keys().copied().collect::<Vec<_>>() {
                if !seen.insert(start) {
                    continue;
                }
                let mut stack = vec![start];
                let mut b = cadaddy_geom::Bounds2::from_points(cells[&start].iter().copied());
                while let Some((x, y)) = stack.pop() {
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            let n = (x + dx, y + dy);
                            if let Some(ps) = cells.get(&n)
                                && seen.insert(n)
                            {
                                for p in ps {
                                    b.add(*p);
                                }
                                stack.push(n);
                            }
                        }
                    }
                }
                out.push(b);
            }
            out.sort_by(|a, b| ((b.max.x - b.min.x) * (b.max.y - b.min.y)).total_cmp(&((a.max.x - a.min.x) * (a.max.y - a.min.y))));
            out
        };
        Backgrounds { sheets: sheets.iter().zip(&by_sheet).map(|(r, pts)| (*r, clusters(pts))).collect(), lines }
    }

    /// The background line points inside `b` (one view's).
    pub(crate) fn points_in(&self, b: &cadaddy_geom::Bounds2) -> Vec<Vec2> {
        let c = b.center();
        let Some(i) = self.sheets.iter().position(|(r, _)| c.x >= r[0] && c.x <= r[2] && c.y >= r[1] && c.y <= r[3]) else { return Vec::new() };
        self.lines[i].iter().copied().filter(|p| b.contains(*p)).collect()
    }

    /// The sheet holding `p` and its background outlines, at most `max`, largest first (Q6908:
    /// each view's background, for weighing the sheet's placements against each other).
    pub(crate) fn outlines_at(&self, p: [f64; 2], max: usize) -> Option<([f64; 4], Vec<cadaddy_geom::Bounds2>)> {
        let (r, cs) = self.sheets.iter().find(|(r, _)| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3])?;
        Some((*r, cs.iter().take(max).copied().collect()))
    }

    /// The background outline holding `p` (the smallest that does: a view, not the sheet).
    pub(crate) fn around(&self, p: [f64; 2]) -> Option<cadaddy_geom::Bounds2> {
        let at = Vec2::new(p[0], p[1]);
        let (_, cs) = self.sheets.iter().find(|(r, _)| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3])?;
        cs.iter()
            .filter(|b| b.contains(at))
            .min_by(|a, b| ((a.max.x - a.min.x) * (a.max.y - a.min.y)).total_cmp(&((b.max.x - b.min.x) * (b.max.y - b.min.y))))
            .copied()
    }
}

/// The biggest block of `pts`: the points of the largest group of `cell`-sized grid cells that
/// touch (a view's plan, not its legend, notes and title beside it).
pub(crate) fn largest_block(pts: &[Vec2], cell: f64) -> Vec<Vec2> {
    use std::collections::{BTreeMap, BTreeSet};
    if !(cell.is_finite() && cell > 0.0) {
        return pts.to_vec();
    }
    let key = |p: &Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut cells: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for p in pts {
        *cells.entry(key(p)).or_default() += 1;
    }
    let mut seen: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut best: (usize, BTreeSet<(i64, i64)>) = (0, BTreeSet::new());
    for &start in cells.keys() {
        if !seen.insert(start) {
            continue;
        }
        let (mut group, mut n, mut stack) = (BTreeSet::from([start]), 0usize, vec![start]);
        while let Some((x, y)) = stack.pop() {
            n += cells.get(&(x, y)).copied().unwrap_or(0);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let c = (x + dx, y + dy);
                    if cells.contains_key(&c) && seen.insert(c) {
                        group.insert(c);
                        stack.push(c);
                    }
                }
            }
        }
        if n > best.0 {
            best = (n, group);
        }
    }
    pts.iter().filter(|p| best.1.contains(&key(p))).copied().collect()
}

/// Points every `step` along the lines and polylines of `ents`.
pub(crate) fn line_samples(ents: &[&Arc<Entity>], step: f64) -> Vec<Vec2> {
    let mut out = Vec::new();
    let mut along = |a: Vec2, b: Vec2| {
        let n = ((a.dist(b) / step).ceil() as usize).clamp(1, 10_000);
        for i in 0..=n {
            out.push(a + (b - a) * (i as f64 / n as f64));
        }
    };
    for e in ents {
        match &e.kind {
            EntityKind::Line(l) => along(l.a.xy(), l.b.xy()),
            EntityKind::LwPolyline(pl) => {
                for w in pl.vertices.windows(2) {
                    along(w[0].p, w[1].p);
                }
                if pl.closed && pl.vertices.len() > 2 {
                    along(pl.vertices[pl.vertices.len() - 1].p, pl.vertices[0].p);
                }
            }
            _ => {}
        }
    }
    out
}

/// Cells an occupancy keeps as a bitmap over their box, at most (8 MB); a wider spread is a set.
const MAX_OCCUPANCY_BITS: usize = 64 << 20;

/// Cells holding linework, for scoring an overlay.
struct Occupancy {
    cell: f64,
    cells: OccupiedCells,
}

/// An occupancy's cells: a bitmap over their box (a lookup is a few operations; a linework fit
/// asks millions), or a set when the box is too large for one.
enum OccupiedCells {
    Bits { x0: i64, y0: i64, w: usize, h: usize, bits: Vec<u64> },
    Set(std::collections::HashSet<(i64, i64)>),
}

impl Occupancy {
    /// `pts` in cells of `cell`, each grown by `grow` cells (a tolerance).
    fn new(pts: &[Vec2], cell: f64, grow: i64) -> Self {
        let at = |p: &Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for p in pts {
            let (i, j) = at(p);
            (x0, y0, x1, y1) = (x0.min(i), y0.min(j), x1.max(i), y1.max(j));
        }
        let (x0, y0, x1, y1) = (x0.saturating_sub(grow), y0.saturating_sub(grow), x1.saturating_add(grow), y1.saturating_add(grow));
        let size = |a: i64, b: i64| b.checked_sub(a).and_then(|d| d.checked_add(1)).and_then(|d| usize::try_from(d).ok());
        let cells = match size(x0, x1).zip(size(y0, y1)).and_then(|(w, h)| Some((w, h, w.checked_mul(h)?))) {
            Some((w, h, n)) if !pts.is_empty() && n <= MAX_OCCUPANCY_BITS => {
                let mut bits = vec![0u64; n.div_ceil(64)];
                for p in pts {
                    let (i, j) = at(p);
                    for di in -grow..=grow {
                        for dj in -grow..=grow {
                            let k = usize::try_from(i.saturating_add(di) - x0).ok().zip(usize::try_from(j.saturating_add(dj) - y0).ok());
                            if let Some(b) = k.map(|(x, y)| x * h + y)
                                && let Some(word) = bits.get_mut(b / 64)
                            {
                                *word |= 1 << (b % 64);
                            }
                        }
                    }
                }
                OccupiedCells::Bits { x0, y0, w, h, bits }
            }
            _ => {
                let mut cells = std::collections::HashSet::new();
                for p in pts {
                    let (i, j) = at(p);
                    for di in -grow..=grow {
                        for dj in -grow..=grow {
                            cells.insert((i.saturating_add(di), j.saturating_add(dj)));
                        }
                    }
                }
                OccupiedCells::Set(cells)
            }
        };
        Occupancy { cell, cells }
    }
    fn hit(&self, p: Vec2) -> bool {
        let (i, j) = ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64);
        match &self.cells {
            OccupiedCells::Bits { x0, y0, w, h, bits } => {
                let (Some(x), Some(y)) =
                    (i.checked_sub(*x0).and_then(|d| usize::try_from(d).ok()), j.checked_sub(*y0).and_then(|d| usize::try_from(d).ok()))
                else {
                    return false;
                };
                x < *w && y < *h && bits.get((x * h + y) / 64).is_some_and(|word| word >> ((x * h + y) % 64) & 1 == 1)
            }
            OccupiedCells::Set(cells) => cells.contains(&(i, j)),
        }
    }
    /// The share of `pts` under `p ↦ p·s + t` that land on linework.
    fn score(&self, pts: &[Vec2], s: f64, t: Vec2) -> f64 {
        if pts.is_empty() {
            return 0.0;
        }
        pts.iter().filter(|p| self.hit(**p * s + t)).count() as f64 / pts.len() as f64
    }
}

/// The share of the points `pts` that lie on linework `on` (within a foot or two: 1' cells, grown
/// by one), `k` drawing units per inch.
pub(crate) fn overlay_share(pts: &[Vec2], on: &[Vec2], k: f64) -> f64 {
    if !(k.is_finite() && k > 0.0) || on.is_empty() {
        return 0.0;
    }
    Occupancy::new(on, 12.0 * k, 1).score(pts, 1.0, Vec2::new(0.0, 0.0))
}

/// The scale and offset that lay linework `src` (a view's background) over `tgt` (a floor plan),
/// with its score (F1 of the view's lines on the plan and the plan's lines under the view that the
/// view has) and its margin over the best fit 10' or more away; `None` without one.
/// Votes on a 4' grid over scales 0.4-2.5, then refines on a 1' grid.
#[cfg(test)]
pub(crate) fn linework_fit(src: &[Vec2], tgt: &[Vec2], k: f64) -> Option<(f64, Vec2, f64, f64)> {
    linework_fit_within(src, tgt, k, 0.4, 2.5)
}

/// A whole view's linework fit over scales `lo..=hi` only (a view known to be drawn at the plan's scale).
pub(crate) fn linework_fit_within(src: &[Vec2], tgt: &[Vec2], k: f64, lo: f64, hi: f64) -> Option<(f64, Vec2, f64, f64)> {
    fit_linework(src, tgt, k, lo, hi, true, &mut FitStats::default())
}

/// Offsets each scale proposes for a part of a floor (an enlarged view): a repeated room's other
/// copies are among them, so a placement as good one bay over shows in the margin.
const PART_OFFSETS: usize = 6;

/// Scales a linework fit tries at most (1% apart).
const MAX_FIT_SCALES: usize = 1_000;

/// [`linework_fit_within`] for a view of a part of the floor (an enlarged plan of a few rooms):
/// it may be any size under the plan's, and each scale proposes its best few offsets, so the
/// margin says when it fits as well elsewhere (a run of identical rooms).
pub(crate) fn linework_fit_part(src: &[Vec2], tgt: &[Vec2], k: f64, lo: f64, hi: f64) -> Option<(f64, Vec2, f64, f64)> {
    fit_linework(src, tgt, k, lo, hi, false, &mut FitStats::default())
}

/// [`linework_fit_part`], adding what the fit had to leave out to `stats`.
pub(crate) fn linework_fit_part_counted(src: &[Vec2], tgt: &[Vec2], k: f64, lo: f64, hi: f64, stats: &mut FitStats) -> Option<(f64, Vec2, f64, f64)> {
    fit_linework(src, tgt, k, lo, hi, false, stats)
}

/// Source cell by target cell votes one scale of a linework fit counts, at most. Every pair used
/// to be voted into a map: a sheet weighed at a site scale (`1" = 100'`) spans a couple of hundred
/// thousand coarse cells, and its maps, one per scale in flight, held tens of GB (a job's rooms
/// stage ran a laptop out of memory). Past it the larger side is thinned evenly
/// ([`FitStats::thinned`]); a floor plan against its own floor's plans stays well under it.
pub(crate) const MAX_FIT_VOTES: usize = 4_000_000;
/// Offsets one scale's vote holds in a dense grid, at most (4 bytes each); a wider spread votes
/// in a map of at most [`MAX_SPARSE_VOTES`] pairs.
const MAX_DENSE_OFFSETS: usize = 4_000_000;
/// Pairs one scale votes when its offsets are too spread out for a dense grid (each a map entry).
const MAX_SPARSE_VOTES: usize = 1_000_000;
/// A coarse cell's index past this is no linework's (a hostile or broken coordinate).
const MAX_CELL_INDEX: f64 = 1e12;

/// What linework fits had to leave out to stay bounded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FitStats {
    /// Fits run.
    pub fits: usize,
    /// Scales whose coarse vote weighed an even sample of the cells, not every pair.
    pub thinned: usize,
    /// The most pairs one scale voted.
    pub most_votes: usize,
    /// Plans' linework made ready for fits ([`PlanLines`]).
    pub plans: usize,
}

/// The coarse cell of `p` (cells of `size`), none for a coordinate no linework has.
fn coarse_cell(p: Vec2, size: f64) -> Option<(i64, i64)> {
    let (x, y) = ((p.x / size).floor(), (p.y / size).floor());
    (x.is_finite() && y.is_finite() && x.abs() <= MAX_CELL_INDEX && y.abs() <= MAX_CELL_INDEX).then_some((x as i64, y as i64))
}

/// At most about `keep` of `cells` (sorted), evenly: every n-th.
fn thin_cells(cells: &[(i64, i64)], keep: usize) -> Vec<(i64, i64)> {
    let keep = keep.max(1);
    if cells.len() <= keep {
        return cells.to_vec();
    }
    cells.iter().step_by(cells.len().div_ceil(keep)).copied().collect()
}

/// The coarse offsets (a target cell less a source cell) most source cells vote for, best first,
/// ties to the smallest offset (the same pick every run, whatever the order counted); at most
/// `top`. Both lists sorted, their indexes within [`MAX_CELL_INDEX`]. Counts every pair: the
/// caller keeps them within [`MAX_FIT_VOTES`].
fn top_offsets(scells: &[(i64, i64)], tcells: &[(i64, i64)], top: usize, dense: bool) -> Vec<((i64, i64), u32)> {
    let mut ranked: Vec<((i64, i64), u32)> = Vec::with_capacity(top.saturating_add(1));
    let mut offer = |o: (i64, i64), n: u32| {
        let at = ranked.partition_point(|&(q, m)| m > n || (m == n && q < o));
        if at < top {
            ranked.insert(at, (o, n));
            ranked.truncate(top);
        }
    };
    if scells.is_empty() || tcells.is_empty() || top == 0 {
        return ranked;
    }
    let span = |c: &[(i64, i64)], f: fn(&(i64, i64)) -> i64| c.iter().map(f).fold((i64::MAX, i64::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let ((sx0, sx1), (sy0, sy1)) = (span(scells, |c| c.0), span(scells, |c| c.1));
    let ((tx0, tx1), (ty0, ty1)) = (span(tcells, |c| c.0), span(tcells, |c| c.1));
    let (ox0, oy0) = (tx0 - sx1, ty0 - sy1);
    let (w, h) = (usize::try_from(tx1 - sx0 - ox0 + 1).unwrap_or(usize::MAX), usize::try_from(ty1 - sy0 - oy0 + 1).unwrap_or(usize::MAX));
    if let Some(n) = w.checked_mul(h).filter(|n| dense && *n <= MAX_DENSE_OFFSETS) {
        // Offset (x, y) at (x - ox0) * h + (y - oy0): scanned in order, the smallest offset first.
        let mut grid = vec![0u32; n];
        for u in scells {
            for v in tcells {
                let i = usize::try_from(v.0 - u.0 - ox0).ok().zip(usize::try_from(v.1 - u.1 - oy0).ok()).map(|(x, y)| x * h + y);
                if let Some(c) = i.and_then(|i| grid.get_mut(i)) {
                    *c += 1;
                }
            }
        }
        for (i, &c) in grid.iter().enumerate() {
            if c > 0 {
                offer((ox0 + (i / h) as i64, oy0 + (i % h) as i64), c);
            }
        }
    } else {
        let mut votes: std::collections::HashMap<(i64, i64), u32> = std::collections::HashMap::new();
        for u in scells {
            for v in tcells {
                *votes.entry((v.0 - u.0, v.1 - u.1)).or_default() += 1;
            }
        }
        for (o, c) in votes {
            offer(o, c);
        }
    }
    ranked
}

/// The source and target cells one scale votes with: every pair within [`MAX_FIT_VOTES`] (or
/// [`MAX_SPARSE_VOTES`] when the offsets are too spread out for a dense grid), else the larger
/// side thinned evenly to fit; whether it was thinned, and whether to count densely.
fn vote_cells(scells: Vec<(i64, i64)>, tcells: &[(i64, i64)]) -> (Vec<(i64, i64)>, Vec<(i64, i64)>, bool, bool) {
    let span = |c: &[(i64, i64)], f: fn(&(i64, i64)) -> i64| c.iter().map(f).fold((i64::MAX, i64::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let extent = |a: (i64, i64), b: (i64, i64)| usize::try_from((a.1 - a.0).max(0) + (b.1 - b.0).max(0) + 1).unwrap_or(usize::MAX);
    let dense = !scells.is_empty()
        && !tcells.is_empty()
        && extent(span(&scells, |c| c.0), span(tcells, |c| c.0))
            .checked_mul(extent(span(&scells, |c| c.1), span(tcells, |c| c.1)))
            .is_some_and(|n| n <= MAX_DENSE_OFFSETS);
    let cap = if dense { MAX_FIT_VOTES } else { MAX_SPARSE_VOTES };
    if scells.len().saturating_mul(tcells.len()) <= cap {
        return (scells, tcells.to_vec(), false, dense);
    }
    let (s, t) = if scells.len() >= tcells.len() {
        (thin_cells(&scells, cap / tcells.len().max(1)), tcells.to_vec())
    } else {
        (scells.clone(), thin_cells(tcells, cap / scells.len().max(1)))
    };
    // One side alone over the cap (a few hundred thousand cells each): both thinned.
    let (s, t) = if s.len().saturating_mul(t.len()) > cap {
        let side = (cap as f64).sqrt() as usize;
        (thin_cells(&s, side), thin_cells(&t, side))
    } else {
        (s, t)
    };
    (s, t, true, dense)
}

/// A linework fit in full: the placement, its score, its margin, and the placement that margin is
/// over (the best one 10' or more away), so a near tie can be weighed by other evidence or
/// reported rather than decided by the order the candidates were scored in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineworkFit {
    pub scale: f64,
    pub offset: Vec2,
    pub score: f64,
    pub margin: f64,
    /// The best placement 10' or more away: scale, offset and score.
    pub runner: Option<(f64, Vec2, f64)>,
}

impl LineworkFit {
    fn tuple(self) -> (f64, Vec2, f64, f64) {
        (self.scale, self.offset, self.score, self.margin)
    }
}

/// A whole view's linework laid over a floor plan at any scale 0.4-2.5, in full ([`LineworkFit`]).
pub(crate) fn linework_fit_detail(src: &[Vec2], tgt: &[Vec2], k: f64) -> Option<LineworkFit> {
    fit_linework_detail(src, tgt, k, 0.4, 2.5, true, &mut FitStats::default())
}

/// [`linework_fit_part`] in full ([`LineworkFit`]).
pub(crate) fn linework_fit_part_detail(src: &[Vec2], tgt: &[Vec2], k: f64, lo: f64, hi: f64) -> Option<LineworkFit> {
    fit_linework_detail(src, tgt, k, lo, hi, false, &mut FitStats::default())
}

/// A whole view's fit whose margin over every scale is under this is a near tie: which placement
/// wins is up to a few lines (Q6606: a floor's background beat a 73% copy of itself, the floor's
/// key plan, by two points; restoring one window's lines on the plan flipped it out).
pub(crate) const NEAR_TIE: f64 = 0.10;
/// A placement this share off the ratio of the printed scales is drawn at them (a percent or two
/// is the fit's sampling, as the level views' one-to-one snap allows).
pub(crate) const PRINTED_SCALE_BAND: f64 = 0.03;
/// A fit re-weighed at the printed scale lands within this many inches of where the fit put the
/// view's middle, or the printed scale is not the fit's (another drawing).
const PRINTED_SCALE_AGREE_IN: f64 = 36.0;
/// Scores this close are a tie (a percent of scale apart is under the fit's foot at a floor's walls).
const SCALE_PLATEAU: f64 = 0.02;

/// How a whole view's linework (a sheet's screened background) was laid on its level's plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ViewFit {
    /// Decisive over every scale tried: [`NEAR_TIE`] or more over the best placement 10' away.
    Decisive(LineworkFit),
    /// A near tie over every scale (`tie`), settled by the scale the sheet prints: the fit at it
    /// holds over every other placement at that scale (a copy at another scale, a key plan or a
    /// detail, is another drawing).
    PrintedScale { fit: LineworkFit, tie: Option<LineworkFit> },
    /// Neither: a near tie the printed scale doesn't settle (a run of identical bays at the
    /// printed scale), or no fit; reported, never decided by the order the placements were scored.
    Uncertain { tie: Option<LineworkFit>, at_scale: Option<LineworkFit> },
}

impl ViewFit {
    /// The placement to use, if any.
    pub(crate) fn fit(&self) -> Option<LineworkFit> {
        match self {
            ViewFit::Decisive(f) | ViewFit::PrintedScale { fit: f, .. } => Some(*f),
            ViewFit::Uncertain { .. } => None,
        }
    }

    /// A near tie over every scale whose fit about the printed scale (`ratio`) was polished out
    /// past [`PRINTED_SCALE_BAND`]: flat over scales, placed at a scale the sheet doesn't print
    /// (Q6984: a plumbing plan's background at 1.036 where its view's own fit is crisp at one to
    /// one). Used where nothing better places the view; a view's fit that holds wins over it.
    pub(crate) fn settled_off_scale(&self, ratio: f64) -> bool {
        let r = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
        matches!(self, ViewFit::PrintedScale { fit, .. } if (fit.scale / r - 1.0).abs() > PRINTED_SCALE_BAND + 1e-9)
    }
}

/// The fit of a whole view's linework `src` on a floor plan's `tgt` (`k` units per inch), the
/// sheets' printed scales giving the ratio `ratio` (1 when unknown): [`linework_fit_detail`] over every
/// scale, and when that is a near tie ([`NEAR_TIE`]) or too weak, the fit at the printed scale
/// ([`PRINTED_SCALE_BAND`] about `ratio`, each scale proposing several placements so a bay over is
/// weighed), used when it holds `min_f1` and `min_margin` over every placement at that scale.
pub(crate) fn whole_view_fit(src: &[Vec2], tgt: &[Vec2], k: f64, ratio: f64, min_f1: f64, min_margin: f64) -> ViewFit {
    let whole = linework_fit_detail(src, tgt, k);
    if let Some(f) = whole.filter(|f| f.score >= min_f1 && f.margin >= NEAR_TIE) {
        return ViewFit::Decisive(f);
    }
    let r = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
    let at_scale = linework_fit_part_detail(src, tgt, k, r * (1.0 - PRINTED_SCALE_BAND), r * (1.0 + PRINTED_SCALE_BAND));
    // Its scale within the band is the sampling's: at the ratio itself where that holds (its
    // margin the smaller of the two, a placement 10' away as close at either counts).
    let at_scale = at_scale.map(|f| {
        at_printed_scale(src, tgt, k, r, f.scale, f.offset, f.score).map_or(f, |e| LineworkFit {
            margin: e.margin.min(f.margin),
            runner: e.runner.or(f.runner),
            ..e
        })
    });
    match at_scale.filter(|f| f.score >= min_f1 && f.margin >= min_margin) {
        Some(fit) => ViewFit::PrintedScale { fit, tie: whole },
        None => ViewFit::Uncertain { tie: whole, at_scale },
    }
}

/// Steps of 3" each way a placement's best run is looked for in.
const PLATEAU_STEPS: i32 = 4;
/// Times the best run is looked for again about its last middle, at most.
const PLATEAU_LOOKS: usize = 4;

/// The middle of the placements of `src` at scale `s` within [`PLATEAU_STEPS`] steps of 3" of
/// `t` that score best on `tgt` (F1 as the fit weighs it). Lines are compared on 1' cells grown
/// by one, so a right placement scores alike over a foot or two; the fit keeps the first best it
/// tried (the lowest offsets), the middle of the run is where the lines lie on each other.
fn plateau_middle(src: &[Vec2], tgt: &[Vec2], k: f64, s: f64, t: Vec2) -> Vec2 {
    if src.is_empty() || tgt.is_empty() || !(s.is_finite() && s > 0.0 && k.is_finite() && k > 0.0) {
        return t;
    }
    let few: Vec<Vec2> = src.iter().step_by((src.len() / 2000).max(1)).copied().collect();
    let dense: Vec<Vec2> = src.iter().step_by((src.len() / 12_000).max(1)).copied().collect();
    let fine = Occupancy::new(tgt, 12.0 * k, 1);
    let mine = Occupancy::new(&dense, 12.0 * k / s, 1);
    let stride = (tgt.len() / 20_000).max(1);
    let pad = 12.0 * k * f64::from(PLATEAU_STEPS);
    let placed0 = cadaddy_geom::Bounds2::from_points(few.iter().map(|p| *p * s + t));
    let near: Vec<Vec2> = tgt
        .iter()
        .copied()
        .filter(|p| p.x >= placed0.min.x - pad && p.x <= placed0.max.x + pad && p.y >= placed0.min.y - pad && p.y <= placed0.max.y + pad)
        .collect();
    let f1 = |t: Vec2| {
        let r = fine.score(&few, s, t);
        let placed = cadaddy_geom::Bounds2::from_points(few.iter().map(|p| *p * s + t));
        let under: Vec<Vec2> = near.iter().copied().filter(|p| placed.contains(*p)).step_by(stride).collect();
        let p = if under.is_empty() { 0.0 } else { under.iter().filter(|q| mine.hit((**q - t) * (1.0 / s))).count() as f64 / under.len() as f64 };
        if r + p > 0.0 { 2.0 * r * p / (r + p) } else { 0.0 }
    };
    let tries: Vec<Vec2> = (-PLATEAU_STEPS..=PLATEAU_STEPS)
        .flat_map(|dx| (-PLATEAU_STEPS..=PLATEAU_STEPS).map(move |dy| t + Vec2::new(f64::from(dx), f64::from(dy)) * (3.0 * k)))
        .collect();
    #[cfg(not(target_arch = "wasm32"))]
    let scored: Vec<(f64, Vec2)> = {
        use rayon::prelude::*;
        tries.par_iter().map(|t| (f1(*t), *t)).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let scored: Vec<(f64, Vec2)> = tries.iter().map(|t| (f1(*t), *t)).collect();
    let best = scored.iter().map(|x| x.0).fold(0.0f64, f64::max);
    let on: Vec<Vec2> = scored.iter().filter(|x| x.0 >= best - 1e-9).map(|x| x.1).collect();
    if best <= 0.0 || on.is_empty() {
        return t;
    }
    let m = on.iter().fold(Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / on.len() as f64);
    if m.x.is_finite() && m.y.is_finite() { m } else { t }
}

/// A fit (`s`, `t`, `score`) within [`PRINTED_SCALE_BAND`] of the printed scales' ratio `r`,
/// re-weighed at `r` exactly: the scales a percent apart around it score alike (the fit's foot is
/// wider than a percent of a floor), so which of them won is noise, and with it where the view
/// lands. The placement at `r`, when it scores among the best and lands the view's middle where
/// the fit did; `None` otherwise (the fit stands).
pub(crate) fn at_printed_scale(src: &[Vec2], tgt: &[Vec2], k: f64, r: f64, s: f64, t: Vec2, score: f64) -> Option<LineworkFit> {
    if !(r.is_finite() && r > 0.0 && (s / r - 1.0).abs() <= PRINTED_SCALE_BAND) || src.is_empty() {
        return None;
    }
    let mid = src.iter().fold(Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / src.len() as f64);
    let exact = linework_fit_part_detail(src, tgt, k, r, r)?;
    // Its refinement moves the scale a few tenths of a percent: at `r` itself, about the middle,
    // then the middle of the placements that score best there (the fit keeps the first of them).
    let mut offset = exact.offset + mid * (exact.scale - r);
    // Looked for about where the last look put it, until it stays (a run wider than the steps
    // looked at is cut off on one side).
    for _ in 0..PLATEAU_LOOKS {
        let next = plateau_middle(src, tgt, k, r, offset);
        let moved = next.dist(offset);
        offset = next;
        if moved < 0.5 * k {
            break;
        }
    }
    let agree = (mid * r + offset).dist(mid * s + t) <= PRINTED_SCALE_AGREE_IN * k;
    (agree && exact.score >= score - SCALE_PLATEAU && offset.x.is_finite() && offset.y.is_finite()).then_some(LineworkFit {
        scale: r,
        offset,
        ..exact
    })
}

fn fit_linework(src: &[Vec2], tgt: &[Vec2], k: f64, lo: f64, hi: f64, whole: bool, stats: &mut FitStats) -> Option<(f64, Vec2, f64, f64)> {
    fit_linework_detail(src, tgt, k, lo, hi, whole, stats).map(LineworkFit::tuple)
}

fn fit_linework_detail(src: &[Vec2], tgt: &[Vec2], k: f64, lo: f64, hi: f64, whole: bool, stats: &mut FitStats) -> Option<LineworkFit> {
    if src.len() < 50 || tgt.len() < 50 || !(lo.is_finite() && hi.is_finite() && lo > 0.0 && hi >= lo) {
        return None;
    }
    let plan = PlanLines::new(tgt, k, stats);
    fit_linework_on(&plan, src, lo, hi, whole, true, stats)
}

/// A floor plan's linework made ready for linework fits (its coarse cells and its 1' grid), built
/// once for every fit against it: a sheet weighed at each of many scales, or block by block,
/// against one plan (Q6566: each of a sheet's 15 off-scale trials built them again, and the job's
/// sheets that fit nowhere took minutes).
pub(crate) struct PlanLines<'a> {
    tgt: &'a [Vec2],
    k: f64,
    tcells: Vec<(i64, i64)>,
    fine: Occupancy,
}

impl<'a> PlanLines<'a> {
    /// The plan's linework `tgt`, `k` drawing units per inch (counted in `stats`).
    pub(crate) fn new(tgt: &'a [Vec2], k: f64, stats: &mut FitStats) -> Self {
        stats.plans += 1;
        let coarse = 48.0 * k;
        let tcells = tgt.iter().filter_map(|p| coarse_cell(*p, coarse)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        PlanLines { tgt, k, tcells, fine: Occupancy::new(tgt, 12.0 * k, 1) }
    }

    /// [`linework_fit_part`] of `src` on this plan.
    pub(crate) fn fit_part(&self, src: &[Vec2], lo: f64, hi: f64, stats: &mut FitStats) -> Option<(f64, Vec2, f64, f64)> {
        fit_linework_on(self, src, lo, hi, false, true, stats).map(LineworkFit::tuple)
    }

    /// [`Self::fit_part`] at each of `scales` on its own (each the fit `fit_part(src, s, s)` gives),
    /// the scales weighed side by side. Not `polished`: each placement as the vote and the 1'
    /// refinement leave it, never polished on 3" steps (a fifth of the work): its score is the
    /// polished fit's at most, a rough weighing of the scale.
    pub(crate) fn fit_part_each(&self, src: &[Vec2], scales: &[f64], polished: bool, stats: &mut FitStats) -> Vec<Option<(f64, Vec2, f64, f64)>> {
        let one = |&s: &f64| {
            let mut st = FitStats::default();
            (fit_linework_on(self, src, s, s, false, polished, &mut st).map(LineworkFit::tuple), st)
        };
        #[cfg(not(target_arch = "wasm32"))]
        let each: Vec<(Option<(f64, Vec2, f64, f64)>, FitStats)> = {
            use rayon::prelude::*;
            scales.par_iter().map(one).collect()
        };
        #[cfg(target_arch = "wasm32")]
        let each: Vec<(Option<(f64, Vec2, f64, f64)>, FitStats)> = scales.iter().map(one).collect();
        each.into_iter()
            .map(|(f, st)| {
                stats.fits += st.fits;
                stats.thinned += st.thinned;
                stats.most_votes = stats.most_votes.max(st.most_votes);
                f
            })
            .collect()
    }
}

/// [`fit_linework_detail`] on a plan made ready ([`PlanLines`]); not `polish`: no placement
/// polished on 3" steps (each scored where the 1' refinement left it, as the rest are).
fn fit_linework_on(plan: &PlanLines, src: &[Vec2], lo: f64, hi: f64, whole: bool, polish: bool, stats: &mut FitStats) -> Option<LineworkFit> {
    let (tgt, k, tcells) = (plan.tgt, plan.k, &plan.tcells);
    if src.len() < 50 || tgt.len() < 50 || !(lo.is_finite() && hi.is_finite() && lo > 0.0 && hi >= lo) {
        return None;
    }
    stats.fits += 1;
    let coarse = 48.0 * k;
    // A few thousand source points are enough to score with.
    let stride = (src.len() / 2000).max(1);
    let few: Vec<Vec2> = src.iter().step_by(stride).copied().collect();
    // A view with neither grids nor tags is the whole floor: placed, it spans half the plan's
    // linework or more (not a shrunk copy in a dense corner).
    let (sb, tb) = (cadaddy_geom::Bounds2::from_points(few.iter().copied()), cadaddy_geom::Bounds2::from_points(tgt.iter().copied()));
    let (sw, tw) = (sb.width().max(sb.height()), tb.width().max(tb.height()));
    let mut scales = Vec::new();
    let mut s = lo;
    while s <= hi && scales.len() < MAX_FIT_SCALES {
        if !((whole && sw * s < 0.5 * tw) || sw * s > 1.2 * tw) {
            scales.push(s);
        }
        s *= 1.01;
    }
    // Each scale's proposals on their own (in parallel; kept in scale order), with whether its
    // vote was thinned and the pairs it voted.
    type Proposals = (Vec<(f64, f64, (i64, i64))>, bool, usize);
    let propose = |&s: &f64| -> Proposals {
        let scells: Vec<(i64, i64)> =
            few.iter().filter_map(|p| coarse_cell(*p * s, coarse)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let (scells, tcells, thinned, dense) = vote_cells(scells, tcells);
        // The coarse grid only proposes an offset per scale: a dense plan has lines in nearly
        // every coarse cell, so placements are told apart on the fine grid.
        // Ties go to the smallest offset: a hash map's order differs run to run, and with it the
        // fit a tie picked (the same job placed 71 fewer devices one run than the next).
        let top = if whole { 1 } else { PART_OFFSETS };
        let cands = top_offsets(&scells, &tcells, top, dense).into_iter().map(|(o, n)| (f64::from(n) / scells.len().max(1) as f64, s, o)).collect();
        (cands, thinned, scells.len().saturating_mul(tcells.len()))
    };
    #[cfg(not(target_arch = "wasm32"))]
    let proposed: Vec<Proposals> = {
        use rayon::prelude::*;
        scales.par_iter().map(propose).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let proposed: Vec<Proposals> = scales.iter().map(propose).collect();
    let mut cands: Vec<(f64, f64, (i64, i64))> = Vec::new();
    for (c, thinned, votes) in proposed {
        cands.extend(c);
        stats.thinned += usize::from(thinned);
        stats.most_votes = stats.most_votes.max(votes);
    }
    let fine = &plan.fine;
    // Refine every scale's proposal on the 1' grid: scale ±0.5%, offset within two coarse cells.
    let refine = |&(_, s0, o): &(f64, f64, (i64, i64))| -> (f64, f64, Vec2) {
        let t0 = Vec2::new(o.0 as f64 * coarse, o.1 as f64 * coarse);
        let mut best = (0.0, s0, t0);
        for si in -1..=1 {
            let s = s0 * (1.0 + 0.005 * f64::from(si));
            for dx in -8..=8 {
                for dy in -8..=8 {
                    let t = t0 + Vec2::new(f64::from(dx), f64::from(dy)) * (coarse / 4.0);
                    let sc = fine.score(&few, s, t);
                    if sc > best.0 {
                        best = (sc, s, t);
                    }
                }
            }
        }
        // F1 of the refined placement: the plan's lines under the view that the view has too.
        let (_, s, t) = best;
        let mine = Occupancy::new(&few.iter().map(|p| *p * s + t).collect::<Vec<_>>(), 12.0 * k, 1);
        let placed = cadaddy_geom::Bounds2::from_points(few.iter().map(|p| *p * s + t));
        let under: Vec<Vec2> = tgt.iter().copied().filter(|p| placed.contains(*p)).step_by((tgt.len() / 20_000).max(1)).collect();
        let precision = if under.is_empty() { 0.0 } else { under.iter().filter(|p| mine.hit(**p)).count() as f64 / under.len() as f64 };
        let f = if best.0 + precision > 0.0 { 2.0 * best.0 * precision / (best.0 + precision) } else { 0.0 };
        (f, s, t)
    };
    #[cfg(not(target_arch = "wasm32"))]
    let mut refined: Vec<(f64, f64, Vec2)> = {
        use rayon::prelude::*;
        cands.par_iter().map(refine).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let mut refined: Vec<(f64, f64, Vec2)> = cands.iter().map(refine).collect();
    refined.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Polish the best few on 3" steps and 0.1% of scale: a right fit a few inches off loses
    // points to a wrong one that happens to sit on lines.
    // Coverage is measured against the view's lines in full (a thinned sample leaves gaps that
    // read as plan lines the view doesn't have).
    let dense: Vec<Vec2> = src.iter().step_by((src.len() / 12_000).max(1)).copied().collect();
    // `mine`: the view's lines on a grid in its own terms, made for scale near `s` (a plan point is
    // mapped back into it rather than the view mapped out for each trial placement).
    let view_grid = |s: f64| Occupancy::new(&dense, 12.0 * k / s, 1);
    // The plan's lines under the placed view, from `near`: the plan's points (in order) that any
    // placement weighed can hold, so a sheet's other lines aren't looked through for every one
    // (the sample's stride stays the whole plan's: the same points as from the whole).
    let stride = (tgt.len() / 20_000).max(1);
    let f1 = |s: f64, t: Vec2, mine: &Occupancy, near: &[Vec2]| {
        let r = fine.score(&few, s, t);
        let placed = cadaddy_geom::Bounds2::from_points(few.iter().map(|p| *p * s + t));
        let under: Vec<Vec2> = near.iter().copied().filter(|p| placed.contains(*p)).step_by(stride).collect();
        let p = if under.is_empty() { 0.0 } else { under.iter().filter(|q| mine.hit((**q - t) * (1.0 / s))).count() as f64 / under.len() as f64 };
        if r + p > 0.0 { 2.0 * r * p / (r + p) } else { 0.0 }
    };
    // The farthest a view point is from the origin: how far a 0.2% change of scale moves it.
    let reach = few.iter().map(|p| p.x.abs().max(p.y.abs())).fold(0.0f64, f64::max);
    let polished = if polish { 4 } else { 0 };
    for cand in refined.iter_mut().take(polished) {
        let (_, s0, t0) = *cand;
        let mine = view_grid(s0);
        // Every placement below lies within 4 steps of 3" and 0.2% of scale of this one.
        let placed = cadaddy_geom::Bounds2::from_points(few.iter().map(|p| *p * s0 + t0));
        let pad = (12.0 * k + 0.0021 * s0.abs() * reach) * 1.01 + 1e-6 * (1.0 + reach * s0.abs() + t0.x.abs() + t0.y.abs());
        let near: Vec<Vec2> = if pad.is_finite() {
            tgt.iter()
                .copied()
                .filter(|p| p.x >= placed.min.x - pad && p.x <= placed.max.x + pad && p.y >= placed.min.y - pad && p.y <= placed.max.y + pad)
                .collect()
        } else {
            tgt.to_vec()
        };
        let mut best = (f1(s0, t0, &mine, &near), s0, t0);
        // The placements in order, scored side by side; the first best kept, as in turn.
        let mut tries: Vec<(f64, Vec2)> = Vec::with_capacity(5 * 9 * 9);
        for si in -2..=2 {
            let s = s0 * (1.0 + 0.001 * f64::from(si));
            for dx in -4..=4 {
                for dy in -4..=4 {
                    tries.push((s, t0 + Vec2::new(f64::from(dx), f64::from(dy)) * (3.0 * k)));
                }
            }
        }
        let score = |&(s, t): &(f64, Vec2)| (f1(s, t, &mine, &near), s, t);
        #[cfg(not(target_arch = "wasm32"))]
        let scored: Vec<(f64, f64, Vec2)> = {
            use rayon::prelude::*;
            tries.par_iter().map(score).collect()
        };
        #[cfg(target_arch = "wasm32")]
        let scored: Vec<(f64, f64, Vec2)> = tries.iter().map(score).collect();
        for x in scored {
            if x.0 > best.0 {
                best = x;
            }
        }
        *cand = best;
    }
    // The rest scored the same way, so the margin compares like with like.
    for cand in refined.iter_mut().skip(polished) {
        cand.0 = f1(cand.1, cand.2, &view_grid(cand.1), tgt);
    }
    refined.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (score, s, t) = *refined.first()?;
    // The best placement well away from it (one bay over, another view).
    let probe = few.iter().fold(Vec2::new(0.0, 0.0), |a, p| a + *p) * (1.0 / few.len() as f64);
    let at = probe * s + t;
    // The first best kept on a tie (sorted best first, stably).
    let runner = refined.iter().skip(1).find(|(_, s2, t2)| (probe * *s2 + *t2).dist(at) >= 120.0 * k).map(|&(f, s2, t2)| (s2, t2, f));
    let second = runner.map_or(0.0, |r| r.2.max(0.0));
    Some(LineworkFit { scale: s, offset: t, score, margin: score - second, runner })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_grid_label_is_a_number_a_letter_or_between_two() {
        for l in ["1", "12", "100", "A", "H", "J", "Z", "AA", "C.8", "4.5", "f.3"] {
            assert!(model_grid_label(l), "{l}");
        }
        for l in ["", "I", "O", "Q901", "R12X", "250C", "T7", "XY", "1000", "C.", ".5", "C.123", "A-1"] {
            assert!(!model_grid_label(l), "{l}");
        }
    }

    use super::*;

    #[test]
    fn labels_and_fits() {
        assert!(grid_label("A") && grid_label("12") && grid_label("C.1") && !grid_label("ROOM 1") && !grid_label(""));
        let pairs =
            [(Vec2::new(0.0, 0.0), Vec2::new(10.0, 5.0)), (Vec2::new(4.0, 0.0), Vec2::new(14.0, 5.0)), (Vec2::new(0.0, 2.0), Vec2::new(10.0, 7.0))];
        let (s, t, miss) = fit(&pairs).unwrap_or((0.0, Vec2::new(0.0, 0.0), 1.0));
        assert!((s - 1.0).abs() < 1e-12 && t.dist(Vec2::new(10.0, 5.0)) < 1e-12 && miss < 1e-12);
        let half: Vec<(Vec2, Vec2)> = pairs.iter().map(|(p, q)| (*p * 0.5, *q)).collect();
        assert!((fit(&half).map_or(0.0, |f| f.0) - 2.0).abs() < 1e-12);
    }

    /// Grids `xs` (vertical, bubbled below) and `ys` (horizontal, bubbled left), 300 apart,
    /// drawn at `o` scaled `k`.
    fn grid_view(s: &mut crate::Session, o: [f64; 2], k: f64, xs: &[(f64, &str)], ys: &[(f64, &str)]) {
        let p = |x: f64, y: f64| [o[0] + x * k, o[1] + y * k];
        for &(x, label) in xs {
            s.execute("line", &json!({"points": [p(x, -78.0), p(x, 700.0)]})).unwrap();
            s.execute("circle", &json!({"center": p(x, -96.0), "radius": 18.0 * k})).unwrap();
            s.execute("text", &json!({"at": p(x - 4.0, -100.0), "text": label, "height": 8.0 * k})).unwrap();
        }
        for &(y, label) in ys {
            s.execute("line", &json!({"points": [p(-78.0, y), p(1000.0, y)]})).unwrap();
            s.execute("circle", &json!({"center": p(-96.0, y), "radius": 18.0 * k})).unwrap();
            s.execute("text", &json!({"at": p(-100.0, y - 4.0), "text": label, "height": 8.0 * k})).unwrap();
        }
    }

    /// [`grid_view`] as a PDF draws it: each bubble a 24-point path, each grid line dashes.
    fn pdf_grid_view(s: &mut crate::Session, o: [f64; 2], k: f64, xs: &[(f64, &str)], ys: &[(f64, &str)]) {
        let p = |x: f64, y: f64| [o[0] + x * k, o[1] + y * k];
        let ring = |c: [f64; 2], r: f64| -> Vec<[f64; 2]> {
            (0..24).map(|i| f64::from(i) * std::f64::consts::TAU / 24.0).map(|a| [c[0] + r * a.cos(), c[1] + r * a.sin()]).collect()
        };
        let dashes = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
            let n = 30;
            for i in (0..n).step_by(2) {
                let t = |j: i32| [a[0] + (b[0] - a[0]) * f64::from(j) / f64::from(n), a[1] + (b[1] - a[1]) * f64::from(j) / f64::from(n)];
                s.execute("line", &json!({"points": [t(i), t(i + 1)]})).unwrap();
            }
        };
        for &(x, label) in xs {
            dashes(s, p(x, -70.0), p(x, 700.0));
            s.execute("pline", &json!({"points": ring(p(x, -96.0), 26.0 * k)})).unwrap();
            s.execute("text", &json!({"at": p(x - 4.0, -100.0), "text": label, "height": 18.0 * k})).unwrap();
        }
        for &(y, label) in ys {
            dashes(s, p(-70.0, y), p(1000.0, y));
            s.execute("pline", &json!({"points": ring(p(-96.0, y), 26.0 * k)})).unwrap();
            s.execute("text", &json!({"at": p(-100.0, y - 4.0), "text": label, "height": 18.0 * k})).unwrap();
        }
    }

    /// Two storeys, each its architectural plan (a 3 × 3 grid) and an electrical copy of the grid
    /// drawn elsewhere in its region; the bases at the shells' corners, 1½" more skin on the
    /// second. With `arch_links`, the set's links name the architectural plans too.
    fn two_storeys(arch_links: bool) -> (crate::Session, BuildingSpec) {
        let mut s = crate::Session::new();
        let (gx, gy) = ([(0.0, "1"), (300.0, "2"), (600.0, "3")], [(0.0, "A"), (300.0, "B"), (600.0, "C")]);
        for o in [[0.0, 0.0], [2000.0, 40.0], [5013.0, 7.0], [7000.0, 0.0]] {
            grid_view(&mut s, o, 1.0, &gx, &gy);
        }
        let mut sheets = vec![
            json!({"number": "SE-1", "discipline": "E", "level": "L1", "rect": [1500, -500, 4000, 1500]}),
            json!({"number": "SE-2", "discipline": "E", "level": "L2", "rect": [6500, -500, 9000, 1500]}),
        ];
        if arch_links {
            sheets.push(json!({"number": "SA-1", "discipline": "A", "level": "L1", "rect": [-500, -500, 1500, 1500]}));
            sheets.push(json!({"number": "SA-2", "discipline": "A", "level": "L2", "rect": [4500, -500, 6500, 1500]}));
        }
        let sp = BuildingSpec::from_json(
            &json!({"levels": [
                {"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-500, -500, 4000, 1500], "base": [-8.0, -8.0]},
                {"name": "L2", "elevation_ft": 12, "height_ft": 12, "region": [4500, -500, 9000, 1500], "base": [5003.5, -2.5]}
            ], "sheets": sheets})
            .to_string(),
        )
        .unwrap();
        (s, sp)
    }

    #[test]
    fn a_job_stacks_its_storeys_by_their_architectural_plans_grids() {
        for arch_links in [true, false] {
            let (s, mut sp) = two_storeys(arch_links);
            let d = s.doc().unwrap();
            let (moved, not, off) = align_storeys(d, &mut sp, 36.0);
            assert!(off.is_empty(), "{off:?}");
            assert_eq!(moved, vec!["L2 by (1.50\", 1.50\") onto L1 (6 grid lines, within 0.00\")".to_string()], "{arch_links}: {not:?}");
            assert_eq!(sp.level("L2").and_then(|l| l.base), Some([5005.0, -1.0]), "the grids' place, not the shell's corner");
            assert_eq!(sp.level("L1").and_then(|l| l.base), Some([-8.0, -8.0]), "the lowest storey stays");
            // A storey the grids would move further than a sheet is drawn off stays.
            let (_, mut sp) = two_storeys(arch_links);
            let (moved, not, off) = align_storeys(d, &mut sp, 1.0);
            assert!(moved.is_empty() && not.len() == 1 && not[0].contains("more than"), "{not:?}");
            assert!(off.len() == 1 && off[0].0 == "L2" && (off[0].1 - 1.5 * 2f64.sqrt()).abs() < 0.01, "{off:?}");
            assert_eq!(sp.level("L2").and_then(|l| l.base), Some([5003.5, -2.5]));
        }
    }

    /// A grid bubble as a PDF draws it: a path of `n` points round `c` from angle 0, closed by its
    /// first point drawn again.
    fn pdf_ring(c: [f64; 2], r: f64, n: i32) -> Vec<[f64; 2]> {
        let mut pts: Vec<[f64; 2]> =
            (0..n).map(|i| f64::from(i) * std::f64::consts::TAU / f64::from(n)).map(|a| [c[0] + r * a.cos(), c[1] + r * a.sin()]).collect();
        pts.push([c[0] + r, c[1]]);
        pts
    }

    /// Grids as a PDF draws them (Q6837): dashed lines, each bubble a 26-point path closed on its
    /// first point, its label inside; vertical grids `xs` bubbled below, horizontal `ys` left, at
    /// `o` scaled `k`.
    fn pdf_closed_grid_view(s: &mut crate::Session, o: [f64; 2], k: f64, xs: &[(f64, &str)], ys: &[(f64, &str)]) {
        let p = |x: f64, y: f64| [o[0] + x * k, o[1] + y * k];
        let dashes = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
            let n = 40;
            for i in (0..n).step_by(2) {
                let t = |j: i32| [a[0] + (b[0] - a[0]) * f64::from(j) / f64::from(n), a[1] + (b[1] - a[1]) * f64::from(j) / f64::from(n)];
                s.execute("line", &json!({"points": [t(i), t(i + 1)]})).unwrap();
            }
        };
        for &(x, label) in xs {
            dashes(s, p(x, -70.0), p(x, 700.0));
            s.execute("pline", &json!({"points": pdf_ring(p(x, -96.0), 25.5 * k, 26)})).unwrap();
            s.execute("text", &json!({"at": p(x - 4.0, -100.0), "text": label, "height": 18.0 * k})).unwrap();
        }
        for &(y, label) in ys {
            dashes(s, p(-70.0, y), p(1000.0, y));
            s.execute("pline", &json!({"points": pdf_ring(p(-96.0, y), 25.5 * k, 26)})).unwrap();
            s.execute("text", &json!({"at": p(-100.0, y - 4.0), "text": label, "height": 18.0 * k})).unwrap();
        }
    }

    #[test]
    fn a_pdf_bubble_closed_on_its_first_point_puts_its_dashed_grid_on_the_drawn_line() {
        // The circle's centre, not the mean of its points (the first one counted twice).
        let (o, r) =
            round_path(&pdf_ring([348.638, 1525.777], 25.5, 26).iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<_>>()).expect("a bubble");
        assert!(o.dist(Vec2::new(348.638, 1525.777)) < 1e-9 && (r - 25.5).abs() < 1e-9, "{o:?} {r}");
        // Unevenly spaced points round it (a PDF's curves tessellated) don't pull it either.
        let uneven: Vec<Vec2> = [0.0_f64, 0.1, 0.2, 0.3, 0.5, 1.0, 1.6, 2.4, 3.3, 4.2, 5.0, 5.6, 6.0, 6.1, 6.2]
            .iter()
            .map(|a| Vec2::new(10.0 + 30.0 * a.cos(), -4.0 + 30.0 * a.sin()))
            .collect();
        assert!(round_path(&uneven).is_some_and(|(o, _)| o.dist(Vec2::new(10.0, -4.0)) < 1e-9));
        // grids.detect's dashed grids lie on their drawn dashes.
        let mut s = crate::Session::new();
        let (gx, gy) = ([(0.0, "1"), (153.375, "2"), (303.375, "3")], [(0.0, "A"), (52.64, "B"), (103.68, "C")]);
        pdf_closed_grid_view(&mut s, [348.638, 1000.0], 1.0, &gx, &gy);
        let d = s.doc().unwrap();
        let k = units_per_inch(d);
        let gs = grids(d, &plan_objects(d), k);
        assert_eq!(gs.len(), 6, "{gs:?}");
        for g in &gs {
            let drawn = gx
                .iter()
                .find(|(_, l)| *l == g.label)
                .map(|(x, _)| (true, 348.638 + x))
                .or_else(|| gy.iter().find(|(_, l)| *l == g.label).map(|(y, _)| (false, 1000.0 + y)));
            let Some((vertical, at)) = drawn else { panic!("{}", g.label) };
            let got = if vertical { g.a.x } else { g.a.y };
            assert!((got - at).abs() <= 0.125 * k, "grid {} at {got}, drawn at {at}", g.label);
        }
        // A bubble drawn 0.15" off its dashed line: the grid is where its line is drawn.
        let mut s = crate::Session::new();
        for (x, label) in [(100.0, "1"), (250.0, "2"), (400.0, "3")] {
            for i in 0..12 {
                let y = -70.0 + f64::from(i) * 60.0;
                s.execute("line", &json!({"points": [[x, y], [x, y + 48.0]]})).unwrap();
            }
            s.execute("pline", &json!({"points": pdf_ring([x + 0.15, -96.0], 25.5, 26)})).unwrap();
            s.execute("text", &json!({"at": [x - 4.0, -100.0], "text": label, "height": 18.0})).unwrap();
        }
        let d = s.doc().unwrap();
        let gs = grids(d, &plan_objects(d), units_per_inch(d));
        assert_eq!(gs.len(), 3, "{gs:?}");
        for g in &gs {
            let at = match g.label.as_str() {
                "1" => 100.0,
                "2" => 250.0,
                _ => 400.0,
            };
            assert!((g.a.x - at).abs() < 1e-6 && (g.b.x - at).abs() < 1e-6, "grid {} at {:?}, drawn at {at}", g.label, g.a);
        }
    }

    /// A tag in a circle (a window or wall type, `W1`) as a PDF draws it, its leader under it.
    fn pdf_tag(s: &mut crate::Session, at: [f64; 2], label: &str) {
        s.execute("pline", &json!({"points": pdf_ring(at, 9.0, 26)})).unwrap();
        s.execute("text", &json!({"at": [at[0] - 4.0, at[1] - 4.0], "text": label, "height": 8.0})).unwrap();
    }

    #[test]
    fn storeys_register_by_their_drawn_grid_lines_through_other_views_and_tags() {
        // Each storey's region holds its plan, the views linked to every storey (a copy of the
        // plan at the plan's scale, an enlarged plan at twice it) and tags read as bubbles. The
        // second floor's sheet lies far from the first's, 0.37", 0.61" off a whole number, and
        // the PDF drew it a hair larger (1.0000116×: 0.03" over 230'), as a set's sheets are
        // (Q6837: a fit with a free scale moved that floor's base by most of an inch).
        let mut s = crate::Session::new();
        let gx = [(0.0, "1"), (153.375, "2"), (303.375, "3"), (453.375, "4"), (1353.375, "10"), (2766.75, "19")];
        let gy = [(0.0, "A"), (52.64, "B"), (103.68, "C"), (373.68, "D"), (823.68, "H")];
        let (l1, l2, k2) = ([0.0, 0.0], [66000.37, 0.61], 1.000_011_6);
        for (floor, (o, k)) in [(l1, 1.0), (l2, k2)].into_iter().enumerate() {
            pdf_closed_grid_view(&mut s, o, k, &gx, &gy);
            pdf_closed_grid_view(&mut s, [o[0] + 4000.0, o[1]], k, &gx, &gy);
            pdf_closed_grid_view(&mut s, [o[0] + 8000.0, o[1] - 300.0], 2.0 * k, &gx[..2], &gy[..2]);
            // Each floor's tags where its windows are.
            let f = f64::from(floor as u8);
            for (i, t) in [[60.0, 20.0], [230.0, 300.0], [400.0, 80.0]].iter().enumerate() {
                pdf_tag(&mut s, [o[0] + t[0] + 97.0 * f, o[1] + t[1] + f64::from(i as u8) * 7.0 + 31.0 * f], "W1");
            }
        }
        let sp_json = |b2: [f64; 2]| {
            json!({"levels": [
                {"name": "L1", "elevation_ft": 0, "height_ft": 10, "region": [-500, -500, 12000, 1500], "base": [-8.0, -8.0]},
                {"name": "L2", "elevation_ft": 10, "height_ft": 10, "region": [65000, -500, 78000, 1500], "base": b2}
            ], "sheets": [
                {"number": "SA-1", "discipline": "A", "level": "L1", "rect": [-500, -500, 12000, 1500]},
                {"number": "SA-2", "discipline": "A", "level": "L2", "rect": [65000, -500, 78000, 1500]}
            ]})
            .to_string()
        };
        // Its rooms put it about an inch off.
        let mut sp = BuildingSpec::from_json(&sp_json([66000.37 - 8.0 + 1.1, 0.61 - 8.0 - 0.8])).unwrap();
        let d = s.doc().unwrap();
        let (moved, not, off) = align_storeys(d, &mut sp, 36.0);
        assert!(off.is_empty() && not.is_empty(), "{not:?} {off:?}");
        assert!(moved.len() == 1 && moved[0].contains("grid lines, within 0.0"), "{moved:?}");
        let b = sp.level("L2").and_then(|l| l.base).unwrap_or_default();
        // Stacked: every one of the second floor's grid lines on the first's within 1/8".
        for (x, label) in gx {
            let (first, second) = (x + 8.0, l2[0] + x * k2 - b[0]);
            assert!((first - second).abs() <= 0.125, "grid {label}: {first} on the first floor, {second} on the second ({moved:?})");
        }
        for (y, label) in gy {
            let (first, second) = (y + 8.0, l2[1] + y * k2 - b[1]);
            assert!((first - second).abs() <= 0.125, "grid {label}: {first} on the first floor, {second} on the second ({moved:?})");
        }
        // Placed nearer the plan's copy, it goes onto the copy's grids: the copy nearer it wins.
        let mut sp = BuildingSpec::from_json(&sp_json([66000.37 - 4008.0 + 0.5, 0.61 - 8.0])).unwrap();
        let (moved, not, off) = align_storeys(d, &mut sp, 36.0);
        let b = sp.level("L2").and_then(|l| l.base).unwrap_or_default();
        assert!(
            moved.len() == 1 && (b[0] - (66000.37 - 4008.0)).abs() < 0.125 && (b[1] - (0.61 - 8.0)).abs() < 0.125,
            "{moved:?} {not:?} {off:?} {b:?}"
        );
    }

    #[test]
    fn the_fit_most_intersections_agree_with_wins_and_a_tie_is_none() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        let r: Vec<(String, Vec2)> = [("A-1", v(0.0, 0.0)), ("A-2", v(300.0, 0.0)), ("B-1", v(0.0, 300.0)), ("B-2", v(300.0, 300.0))]
            .iter()
            .map(|(n, p)| (n.to_string(), *p))
            .collect();
        // Shifted by (10, 20), B-2 read 24 off.
        let mut xs: Vec<(String, Vec2)> = r.iter().map(|(n, p)| (n.clone(), *p + v(10.0, 20.0))).collect();
        xs[3].1 += v(24.0, 0.0);
        match consensus(&xs, &r, 1.0) {
            Consensus::Found { s, t, miss, agree, left_out } => {
                assert!((s - 1.0).abs() < 1e-9 && t.dist(v(-10.0, -20.0)) < 1e-9 && miss < 1e-9, "{s} {t:?} {miss}");
                assert_eq!((agree.len(), left_out), (3, vec!["B-2".to_string()]));
            }
            c => panic!("{c:?}"),
        }
        // Grid 1 labelled on two lines: two fits agree with two each.
        let two: Vec<(String, Vec2)> = [("A-1", v(0.0, 0.0)), ("A-1", v(300.0, 0.0)), ("B-1", v(0.0, 300.0)), ("B-1", v(300.0, 300.0))]
            .iter()
            .map(|(n, p)| (n.to_string(), *p))
            .collect();
        assert_eq!(consensus(&two, &r, 1.0), Consensus::Ambiguous);
        assert_eq!(consensus(&xs[..1], &r, 1.0), Consensus::None);
    }

    #[test]
    fn path_bubbles_and_dashed_grids_still_place_a_view() {
        let mut s = crate::Session::new();
        let (gx, gy) = ([(0.0, "A"), (300.0, "B"), (600.0, "C")], [(0.0, "1"), (300.0, "2")]);
        pdf_grid_view(&mut s, [0.0, 0.0], 1.0, &gx, &gy);
        pdf_grid_view(&mut s, [5000.0, 0.0], 0.5, &gx, &gy);
        let plan = [("1false".to_string(), [-200.0, -200.0, 1100.0, 800.0])];
        let g = GridPlacer::new(s.doc().unwrap(), 12.0, &plan, &[[4700.0, -300.0, 6000.0, 1000.0]], &[]);
        let at = [5000.0 + 450.0 * 0.5, 150.0 * 0.5];
        let (k, t) = g.place(at, "1false").expect("placed by path bubbles and dashed grids");
        let q = [at[0] * k + t[0], at[1] * k + t[1]];
        assert!((k - 2.0).abs() < 1e-6 && (q[0] - 450.0).abs() < 1e-3 && (q[1] - 150.0).abs() < 1e-3, "scale {k}, landed at {q:?}");
        // A door swing (a quarter arc of points) is no bubble.
        let arc: Vec<Vec2> = (0..12).map(|i| f64::from(i) * std::f64::consts::FRAC_PI_2 / 11.0).map(|a| Vec2::new(a.cos(), a.sin()) * 30.0).collect();
        assert!(round_path(&arc).is_none());
    }

    /// Points every 12 along the walls of a floor `n` bays long: a corridor and the bay walls,
    /// with an odd end (a stair) so one bay over is no fit.
    fn floor_lines(n: i32, o: Vec2, s: f64) -> Vec<Vec2> {
        let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
        let w = f64::from(n) * 180.0;
        for y in [0.0, 300.0, 360.0, 660.0] {
            segs.push((Vec2::new(0.0, y), Vec2::new(w, y)));
        }
        for i in 0..=n {
            let x = f64::from(i) * 180.0;
            segs.push((Vec2::new(x, 0.0), Vec2::new(x, 300.0)));
            segs.push((Vec2::new(x, 360.0), Vec2::new(x, 660.0)));
        }
        segs.push((Vec2::new(w, 0.0), Vec2::new(w + 240.0, -120.0)));
        segs.push((Vec2::new(w + 240.0, -120.0), Vec2::new(w + 240.0, 660.0)));
        let mut out = Vec::new();
        for (a, b) in segs {
            let m = ((a.dist(b) / 12.0).ceil() as usize).max(1);
            out.extend((0..=m).map(|i| o + (a + (b - a) * (i as f64 / m as f64)) * s));
        }
        out
    }

    #[test]
    fn a_views_plan_is_its_biggest_block_of_lines() {
        // A plan of 400 points, a legend of 40 well apart, a stray point.
        let mut pts: Vec<Vec2> = (0..400).map(|i| Vec2::new(f64::from(i % 20) * 10.0, f64::from(i / 20) * 10.0)).collect();
        pts.extend((0..40).map(|i| Vec2::new(1000.0 + f64::from(i) * 5.0, 0.0)));
        pts.push(Vec2::new(-500.0, -500.0));
        let plan = largest_block(&pts, 48.0);
        assert_eq!(plan.len(), 400);
        assert!(plan.iter().all(|p| p.x < 500.0 && p.y > -100.0));
        assert!(largest_block(&[], 48.0).is_empty());
    }

    #[test]
    fn a_repeating_plan_fits_the_same_way_every_time() {
        // Bays repeating every 30' tie many offsets: the pick must not follow a hash map's order.
        let k = 1.0;
        let mut tgt = Vec::new();
        for bay in 0..8 {
            let x0 = f64::from(bay) * 360.0;
            for i in 0..=60 {
                tgt.push(Vec2::new(x0, f64::from(i) * 12.0));
                tgt.push(Vec2::new(x0 + f64::from(i % 31) * 12.0, 0.0));
            }
        }
        let src: Vec<Vec2> = tgt.iter().filter(|p| p.x < 1100.0).map(|p| *p + Vec2::new(5.0, 3.0)).collect();
        let first = linework_fit(&src, &tgt, k).map(|f| (f.0.to_bits(), f.1.x.to_bits(), f.1.y.to_bits()));
        for _ in 0..12 {
            assert_eq!(linework_fit(&src, &tgt, k).map(|f| (f.0.to_bits(), f.1.x.to_bits(), f.1.y.to_bits())), first);
        }
    }

    #[test]
    fn a_dense_vote_picks_what_a_map_vote_picks() {
        // The same offsets, votes and tie order (most votes, then the smallest offset) whichever
        // way they are counted.
        let mut seed = 7u64;
        let mut next = |m: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            i64::try_from(seed >> 33).unwrap_or(0) % m
        };
        for _ in 0..20 {
            let mut s: Vec<(i64, i64)> = (0..40).map(|_| (next(30) - 10, next(20))).collect();
            let mut t: Vec<(i64, i64)> = (0..300).map(|_| (next(90) - 40, next(60) - 5)).collect();
            s.sort_unstable();
            s.dedup();
            t.sort_unstable();
            t.dedup();
            for top in [1, PART_OFFSETS, 50] {
                assert_eq!(top_offsets(&s, &t, top, true), top_offsets(&s, &t, top, false), "top {top}");
            }
        }
        assert!(top_offsets(&[], &[(0, 0)], 3, true).is_empty() && top_offsets(&[(0, 0)], &[(1, 1)], 0, true).is_empty());
        assert_eq!(top_offsets(&[(0, 0)], &[(2, 3)], 3, true), vec![((2, 3), 1)]);
    }

    #[test]
    fn a_vote_never_counts_more_than_its_cap() {
        let cells = |n: i64, w: i64| (0..n).map(|i| (i % w, i / w)).collect::<Vec<_>>();
        // Small: every pair, no thinning.
        let (s, t, thinned, dense) = vote_cells(cells(300, 30), &cells(3_000, 100));
        assert!((s.len(), t.len(), thinned, dense) == (300, 3_000, false, true));
        // A site-scale target against a floor: the target thinned evenly.
        let (s, t, thinned, dense) = vote_cells(cells(2_000, 50), &cells(400_000, 900));
        assert!(thinned && dense && s.len() == 2_000 && s.len() * t.len() <= MAX_FIT_VOTES, "{} x {}", s.len(), t.len());
        // Both sides huge: both thinned.
        let (s, t, thinned, _) = vote_cells(cells(300_000, 600), &cells(400_000, 900));
        assert!(thinned && s.len() * t.len() <= MAX_FIT_VOTES, "{} x {}", s.len(), t.len());
        // Offsets spread too far for a dense grid: a map, of fewer pairs.
        let far: Vec<(i64, i64)> = vec![(0, 0), (5_000_000, 5_000_000)];
        let (s, t, _, dense) = vote_cells(cells(2_000, 50), &far);
        assert!(!dense && s.len() * t.len() <= MAX_SPARSE_VOTES);
    }

    #[test]
    fn a_fit_against_a_sheet_at_a_site_scale_stays_bounded() {
        // Q6581: a plan with no printed scale is tried at every print scale against a plan of its
        // floor. At a site scale (1" = 100') a 36" x 24" sheet spans 3600' x 2400', its lines a few
        // hundred thousand 4' cells; every cell of the floor voted with every one of them, a map
        // per trial scale in flight: a job's rooms stage held 25 GB and never finished.
        let k = 1.0;
        let mut floor = vec![(Vec2::new(0.0, 0.0), Vec2::new(1440.0, 0.0)), (Vec2::new(0.0, 720.0), Vec2::new(1440.0, 720.0))];
        let mut x = 0.0;
        for (i, w) in [180.0, 240.0, 156.0, 300.0, 204.0, 168.0, 192.0].iter().enumerate() {
            floor.extend(room(Vec2::new(x, 0.0), *w, 360.0, 24.0 + 12.0 * i as f64));
            x += w;
        }
        let src: Vec<Vec2> = sampled(&floor).into_iter().map(|p| p + Vec2::new(90_000.0, 0.0)).collect();
        // The sheet blown up to the site scale: its hatching lines 8' apart both ways, a point a
        // cell (48").
        let (w, h) = (3600.0 * 12.0, 2400.0 * 12.0);
        let mut tgt = Vec::new();
        for j in 0..300 {
            let y = f64::from(j) * 96.0;
            tgt.extend((0..900).map(|i| Vec2::new(f64::from(i) * 48.0, y)));
        }
        for i in 0..450 {
            let x = f64::from(i) * 96.0;
            tgt.extend((0..600).map(|j| Vec2::new(x, f64::from(j) * 48.0)));
        }
        assert!(tgt.iter().all(|p| p.x <= w && p.y <= h));
        let mut stats = FitStats::default();
        let fit = linework_fit_part_counted(&src, &tgt, k, 0.97, 1.03, &mut stats);
        assert_eq!(stats.fits, 1);
        assert!(stats.thinned > 0, "the vote was over its cap: {stats:?}");
        assert!(stats.most_votes <= MAX_FIT_VOTES, "{stats:?}");
        // The same answer every time.
        let again = linework_fit_part_counted(&src, &tgt, k, 0.97, 1.03, &mut FitStats::default());
        let bits = |f: Option<(f64, Vec2, f64, f64)>| f.map(|f| [f.0.to_bits(), f.1.x.to_bits(), f.1.y.to_bits(), f.2.to_bits(), f.3.to_bits()]);
        assert_eq!(bits(fit), bits(again));
        // A floor against its own floor's plan stays under the cap: every pair weighed.
        let mut plain = FitStats::default();
        let plan = sampled(&floor);
        assert!(linework_fit_part_counted(&src, &plan, k, 0.97, 1.03, &mut plain).is_some());
        assert_eq!(plain.thinned, 0, "{plain:?}");
    }

    #[test]
    fn a_fit_of_two_sheets_spread_over_miles_stays_bounded() {
        // Q6581, as measured on a restaurant set: at a trial scale far off its own, a reference's
        // linework spread over ~9,000 coarse cells each way (about 2,000 of them occupied) and the
        // plan's over ~10,800 (66,000 occupied). Nearly every pair of cells was an offset of its
        // own: 127 million map entries per trial scale, several in flight, 13 GB in a minute.
        let k = 1.0;
        let cell = 48.0 * k;
        // Lines across the extent `size` (cells), `n` of them each way, a point a cell.
        let lines = |at: Vec2, size: f64, n: usize, every: usize| -> Vec<Vec2> {
            let mut out = Vec::new();
            for i in 0..n {
                let c = size * (i as f64 + 0.37) / n as f64;
                for j in (0..size as usize).step_by(every) {
                    let along = j as f64;
                    out.push(at + Vec2::new(along, c * 1.013) * cell);
                    out.push(at + Vec2::new(c, along * 0.991) * cell);
                }
            }
            out
        };
        let src = lines(Vec2::new(-200_000.0, 50_000.0), 9_000.0, 6, 27);
        let tgt = lines(Vec2::new(0.0, 0.0), 10_800.0, 4, 1);
        let mut stats = FitStats::default();
        let _ = linework_fit_part_counted(&src, &tgt, k, 0.97, 1.03, &mut stats);
        assert_eq!(stats.fits, 1);
        assert!(stats.thinned > 0, "every pair is far over the cap: {stats:?}");
        assert!(stats.most_votes <= MAX_SPARSE_VOTES, "spread too far for a dense vote, so the map's cap: {stats:?}");
    }

    /// Line samples every foot along each segment (sheet inches).
    fn sampled(segs: &[(Vec2, Vec2)]) -> Vec<Vec2> {
        let mut out = Vec::new();
        for (a, b) in segs {
            let m = ((a.dist(*b) / 12.0).ceil() as usize).max(1);
            out.extend((0..=m).map(|i| *a + (*b - *a) * (i as f64 / m as f64)));
        }
        out
    }

    /// A room `w` x `h` at `at` with a door gap in its bottom wall at `door` from its corner.
    fn room(at: Vec2, w: f64, h: f64, door: f64) -> Vec<(Vec2, Vec2)> {
        vec![
            (at, at + Vec2::new(door, 0.0)),
            (at + Vec2::new(door + 36.0, 0.0), at + Vec2::new(w, 0.0)),
            (at + Vec2::new(w, 0.0), at + Vec2::new(w, h)),
            (at + Vec2::new(w, h), at + Vec2::new(0.0, h)),
            (at + Vec2::new(0.0, h), at),
        ]
    }

    #[test]
    fn an_enlarged_view_of_a_few_rooms_lands_on_its_part_of_the_floor() {
        // A 200' x 60' floor of rooms of different sizes and door places along a corridor wall.
        let mut segs = vec![(Vec2::new(0.0, 0.0), Vec2::new(2400.0, 0.0)), (Vec2::new(0.0, 720.0), Vec2::new(2400.0, 720.0))];
        let mut x = 0.0;
        for (i, w) in [180.0, 240.0, 156.0, 300.0, 204.0, 168.0, 276.0, 192.0, 228.0, 216.0].iter().enumerate() {
            segs.extend(room(Vec2::new(x, 360.0), *w, 360.0, 24.0 + 12.0 * i as f64));
            x += w;
        }
        let plan = sampled(&segs);
        // The enlarged view: the 4th and 5th rooms (x 576..1080) drawn on their own sheet far away.
        let view_segs: Vec<(Vec2, Vec2)> =
            room(Vec2::new(576.0, 360.0), 300.0, 360.0, 60.0).into_iter().chain(room(Vec2::new(876.0, 360.0), 204.0, 360.0, 72.0)).collect();
        let off = Vec2::new(60_000.0, -300.0);
        let view: Vec<Vec2> = sampled(&view_segs).into_iter().map(|p| p + off).collect();
        assert!(linework_fit_within(&view, &plan, 1.0, 0.97, 1.03).is_none(), "too small for a whole floor's fit");
        let (s, t, score, margin) = linework_fit_part(&view, &plan, 1.0, 0.97, 1.03).expect("a fit");
        // A small view's scale is read to a few percent (the placer takes it one to one); its
        // place to within a foot or two.
        let corner = (Vec2::new(576.0, 360.0) + off) * s + t;
        assert!((s - 1.0).abs() < 0.035 && corner.dist(Vec2::new(576.0, 360.0)) < 24.0, "scale {s}, corner at {corner:?}");
        assert!(score >= 0.5 && margin >= 0.03, "score {score}, margin {margin}");
        // A room repeated along the corridor: as good one bay over, so no margin to place it by.
        let mut rep = vec![(Vec2::new(0.0, 0.0), Vec2::new(2400.0, 0.0))];
        for i in 0..10 {
            rep.extend(room(Vec2::new(f64::from(i) * 240.0, 360.0), 240.0, 360.0, 48.0));
        }
        let typical: Vec<Vec2> = sampled(&room(Vec2::new(0.0, 360.0), 240.0, 360.0, 48.0)).into_iter().map(|p| p + off).collect();
        assert!(linework_fit_part(&typical, &sampled(&rep), 1.0, 0.97, 1.03).is_none_or(|f| f.3 < 0.03), "a typical room has no one place");
    }

    /// Q6566: a sheet weighed at each of many scales against one plan, side by side on the plan
    /// made ready once, gets at every scale the fit it gets weighed there on its own.
    #[test]
    fn fits_at_each_scale_side_by_side_are_the_fits_one_at_a_time() {
        let plan = sampled(&varied_floor(Vec2::new(0.0, 0.0), 1.0));
        let sheet = sampled(&varied_floor(Vec2::new(40_000.0, 900.0), 1.0 / 0.96));
        let scales: Vec<f64> = (0..=14).map(|i| 0.93 + 0.01 * f64::from(i)).collect();
        let mut stats = FitStats::default();
        let plan_lines = PlanLines::new(&plan, 1.0, &mut stats);
        let each = plan_lines.fit_part_each(&sheet, &scales, true, &mut stats);
        let bits = |f: Option<(f64, Vec2, f64, f64)>| f.map(|f| [f.0.to_bits(), f.1.x.to_bits(), f.1.y.to_bits(), f.2.to_bits(), f.3.to_bits()]);
        assert_eq!(each.len(), scales.len());
        for (s, f) in scales.iter().zip(&each) {
            assert_eq!(bits(*f), bits(linework_fit_part(&sheet, &plan, 1.0, *s, *s)), "at {s}");
        }
        assert_eq!((stats.plans, stats.fits), (1, scales.len()), "{stats:?}");
        // Weighed roughly (no 3" polish), each scale scores the polished fit's at most.
        let rough = plan_lines.fit_part_each(&sheet, &scales, false, &mut stats);
        for (s, (r, f)) in scales.iter().zip(rough.iter().zip(&each)) {
            assert_eq!(r.is_some(), f.is_some(), "at {s}");
            assert!(r.map_or(0.0, |r| r.2) <= f.map_or(0.0, |f| f.2) + 1e-12, "at {s}: {r:?} {f:?}");
        }
        assert!(rough.iter().flatten().any(|r| r.2 > 0.5), "a rough weighing still finds the floor: {rough:?}");
        assert_eq!((stats.plans, stats.fits), (1, 2 * scales.len()), "{stats:?}");
        // The sheet is drawn 1/0.96 the plan's size: best at 0.96.
        let best = scales.iter().zip(&each).filter_map(|(s, f)| f.map(|f| (*s, f.2))).max_by(|a, b| a.1.total_cmp(&b.1));
        assert!(best.is_some_and(|(s, _)| (s / 0.96 - 1.0).abs() <= 0.011), "{best:?}");
    }

    /// A 200' x 60' floor of rooms of different sizes and door places along a corridor wall, its
    /// corner at `at`, drawn at `k`.
    fn varied_floor(at: Vec2, k: f64) -> Vec<(Vec2, Vec2)> {
        let mut segs = vec![(Vec2::new(0.0, 0.0), Vec2::new(2400.0, 0.0)), (Vec2::new(0.0, 720.0), Vec2::new(2400.0, 720.0))];
        let mut x = 0.0;
        for (i, w) in [180.0, 240.0, 156.0, 300.0, 204.0, 168.0, 276.0, 192.0, 228.0, 216.0].iter().enumerate() {
            segs.extend(room(Vec2::new(x, 360.0), *w, 360.0, 24.0 + 12.0 * i as f64));
            segs.extend(room(Vec2::new(x, 0.0), *w, 300.0, 30.0 + 9.0 * i as f64));
            x += w;
        }
        segs.into_iter().map(|(a, b)| (at + a * k, at + b * k)).collect()
    }

    #[test]
    fn a_near_tie_with_a_copy_at_another_scale_is_settled_by_the_printed_scale() {
        // Q6606: the floor plan sheet also draws the floor at 73% below it (a key plan). A screened
        // background of the whole floor, drawn at the plan's printed scale on another sheet, lies
        // on both: over every scale the fit is a coin flip between the floor and its key plan.
        let mut plan_segs = varied_floor(Vec2::new(0.0, 0.0), 1.0);
        plan_segs.extend(varied_floor(Vec2::new(200.0, -900.0), 0.73));
        let plan = sampled(&plan_segs);
        let off = Vec2::new(60_000.0, -300.0);
        let view: Vec<Vec2> = sampled(&varied_floor(Vec2::new(0.0, 0.0), 1.0)).into_iter().map(|p| p + off).collect();
        let every = linework_fit_detail(&view, &plan, 1.0).expect("a fit");
        assert!(every.margin < NEAR_TIE, "over every scale a near tie: {every:?}");
        // At the sheet's printed scale (ratio 1) the key plan is another drawing: the floor wins,
        // every other placement at that scale far behind.
        let got = whole_view_fit(&view, &plan, 1.0, 1.0, 0.9, 0.03);
        let ViewFit::PrintedScale { fit, .. } = got else { panic!("not settled by the printed scale: {got:?}") };
        let corner = off * fit.scale + fit.offset;
        assert!(fit.scale == 1.0 && corner.dist(Vec2::new(0.0, 0.0)) < 18.0, "{fit:?}, corner at {corner:?}");
        assert!(fit.score >= 0.9 && fit.margin >= 0.03, "{fit:?}");
        // Drawn at half the plan's printed scale (ratio 2), its fit is at that ratio.
        let half: Vec<Vec2> = view.iter().map(|p| *p * 0.5).collect();
        let at_two = whole_view_fit(&half, &plan, 1.0, 2.0, 0.9, 0.03).fit().expect("a fit at ratio 2");
        assert!(at_two.scale == 2.0 && (off * 0.5 * at_two.scale + at_two.offset).dist(Vec2::new(0.0, 0.0)) < 18.0, "{at_two:?}");
    }

    #[test]
    fn a_near_tie_whose_fit_at_the_printed_scale_is_drawn_off_it_is_settled_off_its_scale() {
        // Q6984: a near tie over every scale (the plan sheet's key plan at 73%) for a view drawn a
        // few percent smaller than its printed scale: the fit about the printed scale lands
        // past its band, settled off the scale the sheet prints (a view's fit that holds wins).
        let mut plan_segs = varied_floor(Vec2::new(0.0, 0.0), 1.0);
        plan_segs.extend(varied_floor(Vec2::new(200.0, -900.0), 0.73));
        let plan = sampled(&plan_segs);
        let off = Vec2::new(60_000.0, -300.0);
        for (drawn, off_scale) in [(1.0, false), (1.0 / 1.045, true)] {
            let view: Vec<Vec2> = sampled(&varied_floor(Vec2::new(0.0, 0.0), drawn)).into_iter().map(|p| p + off).collect();
            let got = whole_view_fit(&view, &plan, 1.0, 1.0, 0.9, 0.03);
            assert!(matches!(got, ViewFit::PrintedScale { .. }), "drawn at {drawn}: {got:?}");
            assert_eq!(got.settled_off_scale(1.0), off_scale, "drawn at {drawn}: {got:?}");
        }
    }

    #[test]
    fn a_near_tie_among_identical_bays_at_the_printed_scale_is_uncertain() {
        // A corridor of identical rooms longer than the view of it: every bay over fits as well at
        // the printed scale too. Never decided by which placement was scored first.
        let bays = |n: i32| -> Vec<(Vec2, Vec2)> {
            let mut segs = vec![(Vec2::new(0.0, 0.0), Vec2::new(240.0 * f64::from(n), 0.0))];
            for i in 0..n {
                segs.extend(room(Vec2::new(f64::from(i) * 240.0, 360.0), 240.0, 360.0, 48.0));
            }
            segs
        };
        let plan = sampled(&bays(16));
        let view: Vec<Vec2> = sampled(&bays(10)).into_iter().map(|p| p + Vec2::new(60_000.0, 0.0)).collect();
        let got = whole_view_fit(&view, &plan, 1.0, 1.0, 0.9, 0.03);
        assert!(matches!(got, ViewFit::Uncertain { .. }), "{got:?}");
        assert_eq!(got.fit(), None);
    }

    #[test]
    fn a_view_fitted_a_percent_either_side_of_its_printed_scale_lands_in_one_place() {
        // Q6606: a two-level sheet's views fitted at 0.999 and 0.989 with equal scores, and
        // restoring one window's lines on the plan swapped them. Weighed at the printed scale,
        // the placement is the same whichever scale a percent away won.
        let plan = sampled(&varied_floor(Vec2::new(0.0, 0.0), 1.0));
        let off = Vec2::new(60_000.0, -300.0);
        let view: Vec<Vec2> = sampled(&varied_floor(Vec2::new(0.0, 0.0), 1.0)).into_iter().map(|p| p + off).collect();
        let mid = view.iter().fold(Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / view.len() as f64);
        // Two fits a percent either side of one to one, each with the view's middle in place.
        let near = |s: f64| (s, mid * (1.0 - s) - off);
        let (s1, t1) = near(0.989);
        let (s2, t2) = near(1.009);
        let a = at_printed_scale(&view, &plan, 1.0, 1.0, s1, t1, 0.97).expect("a fit at one to one");
        let b = at_printed_scale(&view, &plan, 1.0, 1.0, s2, t2, 0.97).expect("a fit at one to one");
        assert_eq!((a.scale.to_bits(), a.offset.x.to_bits(), a.offset.y.to_bits()), (b.scale.to_bits(), b.offset.x.to_bits(), b.offset.y.to_bits()));
        // The middle of the placements that score alike (lines are compared a foot or two apart),
        // not the first of them: within a few inches.
        assert!(a.scale == 1.0 && (off + a.offset).dist(Vec2::new(0.0, 0.0)) < 6.0, "{a:?}");
        // A fit far from where one to one puts the view (another drawing) is left as it was.
        assert_eq!(at_printed_scale(&view, &plan, 1.0, 1.0, 1.0, -off + Vec2::new(600.0, 0.0), 0.97), None);
        // Off the printed scale by more than the band: not this rule's.
        assert_eq!(at_printed_scale(&view, &plan, 1.0, 1.0, 0.9, t1, 0.97), None);
    }

    #[test]
    fn a_background_view_lands_on_its_floor_plan() {
        // The plan at full size with clutter (furniture: a dot field), the view at half size elsewhere.
        let mut plan = floor_lines(12, Vec2::new(1000.0, 2000.0), 1.0);
        plan.extend((0..120).map(|i| Vec2::new(1030.0 + f64::from(i % 20) * 107.0, 2040.0 + f64::from(i / 20) * 97.0)));
        let view = floor_lines(12, Vec2::new(50000.0, 300.0), 0.5);
        let (s, t, score, margin) = linework_fit(&view, &plan, 1.0).expect("a fit");
        let corner = Vec2::new(50000.0, 300.0) * s + t;
        assert!((s - 2.0).abs() < 0.02 && corner.dist(Vec2::new(1000.0, 2000.0)) < 18.0, "scale {s}, corner at {corner:?}");
        assert!(score >= 0.9 && margin >= 0.04, "score {score}, margin {margin}");
        // A view of another building (a square block) is refused.
        let other: Vec<Vec2> = (0..400).flat_map(|i| [Vec2::new(f64::from(i) * 3.0, 0.0), Vec2::new(0.0, f64::from(i) * 3.0)]).collect();
        assert!(linework_fit(&other, &plan, 1.0).is_none_or(|f| f.2 < 0.9 || f.3 < 0.04));
    }

    #[test]
    fn an_enlarged_view_goes_onto_the_plan_by_its_own_grids() {
        let mut s = crate::Session::new();
        // The floor plan: grids A B C (x 0, 300, 600) and 1 2 (y 0, 300).
        let (gx, gy) = ([(0.0, "A"), (300.0, "B"), (600.0, "C")], [(0.0, "1"), (300.0, "2")]);
        grid_view(&mut s, [0.0, 0.0], 1.0, &gx, &gy);
        // An enlarged sheet with two views at 1.2x: A-B, then B-C (B, 1 and 2 shown twice).
        grid_view(&mut s, [5000.0, 0.0], 1.2, &gx[..2], &gy);
        grid_view(&mut s, [7000.0, 0.0], 1.2, &[(300.0, "B"), (600.0, "C")], &gy);
        let plan = [("1false".to_string(), [-200.0, -200.0, 1100.0, 800.0])];
        let g = GridPlacer::new(s.doc().unwrap(), 12.0, &plan, &[[4700.0, -300.0, 9000.0, 1000.0]], &[]);
        // A decoy near the second view: a tag in a circle labelled like a grid on the plan.
        s.execute("circle", &json!({"center": [7000.0 + 200.0, 500.0], "radius": 20.0})).unwrap();
        s.execute("text", &json!({"at": [7000.0 + 196.0, 496.0], "text": "A", "height": 9.6})).unwrap();
        // A point between B and C in the second view: (450, 150) on the plan.
        let at = [7000.0 + 450.0 * 1.2, 150.0 * 1.2];
        let (k, t) = g.place(at, "1false").expect("placed by its view's grids");
        let q = [at[0] * k + t[0], at[1] * k + t[1]];
        assert!((k - 1.0 / 1.2).abs() < 1e-6, "scale {k}");
        assert!((q[0] - 450.0).abs() < 1e-3 && (q[1] - 150.0).abs() < 1e-3, "landed at {q:?}");
        // Nothing for a level without a plan, or a point on no sheet.
        assert!(g.place(at, "2false").is_none() && g.place([20000.0, 0.0], "1false").is_none());
    }

    #[test]
    fn views_stacked_on_one_sheet_each_go_by_their_own_grids() {
        let mut s = crate::Session::new();
        let (gx, gy) = ([(0.0, "A"), (300.0, "B"), (600.0, "C")], [(0.0, "1"), (300.0, "2")]);
        grid_view(&mut s, [0.0, 0.0], 1.0, &gx, &gy);
        // A sheet of enlarged views at 1.2x: B-C on top, A-B under it a little to the right. Read
        // across the whole sheet, the lower view's A and B cross the upper view's 1 and 2 at
        // other places than its own A and B.
        let (top, low) = ([5000.0, 1500.0], [5150.0, 0.0]);
        grid_view(&mut s, top, 1.2, &gx[1..], &gy);
        grid_view(&mut s, low, 1.2, &gx[..2], &gy);
        let plan = [("1false".to_string(), [-200.0, -200.0, 1100.0, 800.0])];
        let sheet = [[4700.0, -300.0, 7000.0, 2600.0]];
        let view = |o: [f64; 2]| [o[0] - 140.0, o[1] - 140.0, o[0] + 1210.0, o[1] + 850.0];
        // A point between B and C of the upper view, nearer the lower view's B than its own:
        // (450, 150) on the plan.
        let at = [top[0] + 450.0 * 1.2, top[1] + 150.0 * 1.2];
        let land = |g: &GridPlacer, at: [f64; 2]| g.place(at, "1false").map(|(k, t)| [at[0] * k + t[0], at[1] * k + t[1]]);
        let by_views = GridPlacer::new(s.doc().unwrap(), 12.0, &plan, &sheet, &[view(top), view(low)]);
        let q = land(&by_views, at).expect("placed by its own view's grids");
        assert!((q[0] - 450.0).abs() < 1e-3 && (q[1] - 150.0).abs() < 1e-3, "landed at {q:?}");
        // The lower view's point (150, 150) by the lower view's grids.
        let q = land(&by_views, [low[0] + 150.0 * 1.2, low[1] + 150.0 * 1.2]).expect("lower view placed");
        assert!((q[0] - 150.0).abs() < 1e-3 && (q[1] - 150.0).abs() < 1e-3, "lower view's point landed at {q:?}");
        // The sheet's grids alone mix the two views up.
        let by_sheet = GridPlacer::new(s.doc().unwrap(), 12.0, &plan, &sheet, &[]);
        assert!(land(&by_sheet, at).is_none_or(|q| (q[0] - 450.0).abs() > 12.0), "the sheet's grids alone placed it right");
    }

    #[test]
    fn crossings_along_one_grid_line_place_nothing() {
        let mut s = crate::Session::new();
        let (gx, gy) = ([(0.0, "A"), (300.0, "B"), (600.0, "C")], [(0.0, "1"), (300.0, "2")]);
        grid_view(&mut s, [0.0, 0.0], 1.0, &gx, &gy);
        // A view showing grid 1 only: A-1, B-1, C-1 lie along one line and can't say how far
        // across it the view sits.
        grid_view(&mut s, [5000.0, 0.0], 1.0, &gx, &gy[..1]);
        let plan = [("1false".to_string(), [-200.0, -200.0, 1100.0, 800.0])];
        let g = GridPlacer::new(s.doc().unwrap(), 12.0, &plan, &[[4700.0, -300.0, 6200.0, 1000.0]], &[]);
        assert!(g.place([5000.0 + 450.0, 150.0], "1false").is_none());
    }

    /// fix-grid-bubble-as-fixture: on an electrical plan (strict) a grid's bubble that is not in a
    /// row of three of its family is still a grid's when the sheet's grids say so: the one letter
    /// grid of a partial plan, past the numbered grids it crosses, and the far end of a lettered
    /// grid whose row at that end is cut off. A fixture of the same mark, its wire ending at it
    /// among the grids (or along a grid's line beyond its end), stays a device.
    #[test]
    fn a_grid_bubble_out_of_its_row_is_a_grid_by_the_sheets_other_grids() {
        let found = |s: &crate::Session| -> Vec<(String, [i64; 2])> {
            let d = s.doc().unwrap();
            let ents: Vec<&Arc<Entity>> = d.model.iter().collect();
            let mut v: Vec<(String, [i64; 2])> =
                grid_bubbles(d, &ents, 1.0, true).into_iter().map(|(at, _, l)| (l, [at.x.round() as i64, at.y.round() as i64])).collect();
            v.sort();
            v
        };
        let fixture = |s: &mut crate::Session, label: &str, at: [f64; 2], wire_to: [f64; 2]| {
            s.execute("circle", &json!({"center": at, "radius": 18.0})).unwrap();
            s.execute("text", &json!({"at": [at[0] - 4.0, at[1] - 4.0], "text": label, "height": 8.0})).unwrap();
            s.execute("line", &json!({"points": [[at[0] + 18.0, at[1]], wire_to]})).unwrap();
        };
        // Numbered grids 1-3 bubbled below; one lettered grid, D, bubbled left. A type D
        // fixture among the grids, its wire running across.
        let mut s = crate::Session::new();
        grid_view(&mut s, [0.0, 0.0], 1.0, &[(0.0, "1"), (300.0, "2"), (600.0, "3")], &[(300.0, "D")]);
        fixture(&mut s, "D", [300.0, 450.0], [900.0, 450.0]);
        let v = found(&s);
        assert!(v.contains(&("D".into(), [-96, 300])), "the lettered grid's bubble: {v:?}");
        assert!(!v.iter().any(|(_, at)| *at == [300, 450]), "the fixture: {v:?}");
        assert_eq!(v.len(), 4, "{v:?}");
        // Lettered grids A-C bubbled left, C bubbled at its right end too (the row there cut
        // off); an A fixture along grid A's line past its end.
        let mut s = crate::Session::new();
        grid_view(&mut s, [0.0, 0.0], 1.0, &[], &[(0.0, "A"), (300.0, "B"), (600.0, "C")]);
        s.execute("circle", &json!({"center": [1018.0, 600.0], "radius": 18.0})).unwrap();
        s.execute("text", &json!({"at": [1014.0, 596.0], "text": "C", "height": 8.0})).unwrap();
        fixture(&mut s, "A", [1600.0, 0.0], [2000.0, 0.0]);
        let v = found(&s);
        assert!(v.contains(&("C".into(), [1018, 600])), "the grid's other end: {v:?}");
        assert!(!v.iter().any(|(_, at)| *at == [1600, 0]), "the fixture: {v:?}");
        assert_eq!(v.len(), 4, "{v:?}");
    }
}
