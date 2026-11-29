//! Windows the exterior elevations draw (Q6929).
//!
//! A window above the plan's cut (a clerestory, a transom band over a service window) is drawn
//! on no plan: only the window schedule types it and the exterior elevations show where it is.
//! [`read`] reads those windows off an elevation sheet, so the build can cut each scheduled type
//! no plan placed into the facade wall the elevation shows it in:
//!
//! - an exterior elevation is a view titled for a facade (`NORTH ELEVATION`, `FRONT ELEVATION -
//!   NORTH`; never an interior one), its linework the view's block (the sheet's view title's, else
//!   the block of linework just over its title);
//! - its scale is the one two labelled level lines give (`FINISH FLOOR 100'-0"`, `T.O. PARAPET
//!   118'-0"`: their distance on the sheet over their difference), else the one a tagged window
//!   gives when its box is its scheduled type's width and height at one scale;
//! - its floor is its lowest labelled level line that is no grade line, else the foot of the
//!   building's tall edges;
//! - the building's ends are its tall edges standing on that floor (the facade's length, measured
//!   from its left end as seen from outside, as the build measures a facade);
//! - a window is a box (a closed outline, or two heads or sills of one span shut by jamb lines)
//!   by the tag of a scheduled window type (its mark in a tag's outline, or a mark with letters
//!   and digits): the box of the type's scheduled size nearest the tag, or the box holding the
//!   tag when the schedule gives no size.
//!
//! Each window's mark, facade, its ends along the facade and its sill and head above the floor,
//! feet; the build ([`super::wallgen`]) checks the facade's length against the plan's before it
//! places one.

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts as sf;
use cadaddy_walk3d::Side;
use serde::{Deserialize, Serialize};

/// Where the windows read are kept in the building spec (`trades`).
pub(crate) const KEY: &str = "elevation_windows";
/// Views looked at on one sheet, at most.
const MAX_VIEWS: usize = 24;
/// Line segments looked at in one view, at most (hostile files).
const MAX_SEGS: usize = 100_000;
/// Windows read off one sheet, at most.
pub(crate) const MAX_WINDOWS: usize = 400;
/// Tags looked at in one view, at most.
const MAX_TAGS: usize = 400;
/// Boxes looked at round one tag, at most.
const MAX_BOXES: usize = 20_000;
/// Pairs of lines tried round one tag, at most.
const MAX_PAIRS: usize = 400_000;
/// A view's title has at most this many words (more: a note).
const MAX_TITLE_WORDS: usize = 6;
/// A view's linework stands within this many title heights over its title.
const TITLE_REACH: f64 = 15.0;
/// A letter's width for its height, about.
const CHAR_WIDTH: f64 = 0.7;
/// A box is a type's size within this many inches (or this share of it, the larger).
const SIZE_TOL_IN: f64 = 6.0;
const SIZE_TOL_SHARE: f64 = 0.05;
/// A box's width and height give one scale within this share (its type's shape).
const SCALE_AGREE: f64 = 0.03;
/// A building's edge rises at least this many feet off its floor.
const TALL_FT: f64 = 8.0;
/// An edge stands on the floor when its foot is within this many feet of it.
const BASE_REACH_FT: f64 = 2.0;
/// A tag names a box within this many of the box's larger sides from it.
const TAG_REACH: f64 = 1.5;
/// A level line's label is lettered within this many of its letter heights past the line's end.
const LABEL_REACH: f64 = 3.0;
/// A window's sill stands at least this many feet below the floor line, at most (rounding).
const BELOW_FLOOR_FT: f64 = 0.5;

/// A window an exterior elevation draws.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ElevWindow {
    /// Its type mark (its tag's).
    pub mark: String,
    pub facade: Option<Side>,
    /// The sheet and the view it is drawn in.
    pub sheet: String,
    pub view: String,
    /// Its ends along the facade from the building's left end as seen from outside, feet.
    pub from_ft: f64,
    pub to_ft: f64,
    /// The facade's length on the elevation, feet.
    pub facade_ft: f64,
    /// Its sill and head above the elevation's floor line, feet.
    pub sill_ft: f64,
    pub head_ft: f64,
    /// How the elevation's scale was found.
    pub scale: String,
}

/// A scheduled window type: its mark and size (inches) when the schedule gives one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypeSize {
    pub mark: String,
    pub width_in: Option<f64>,
    pub height_in: Option<f64>,
}

/// The facade an exterior elevation's title names (`None`: no exterior elevation's title).
pub(crate) fn facade_of_title(t: &str) -> Option<Side> {
    if t.split_whitespace().count() > MAX_TITLE_WORDS || t.to_ascii_uppercase().contains("INTERIOR") {
        return None;
    }
    super::exterior::side_in(t)
}

/// A horizontal line: its height and its ends left to right.
#[derive(Clone, Copy, Debug)]
struct Run {
    at: f64,
    lo: f64,
    hi: f64,
}

/// A box on the sheet: `[x0, y0, x1, y1]`.
type Rect = [f64; 4];

fn rect_holds(r: &Rect, p: Vec2) -> bool {
    p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3]
}

/// How far `p` is from the box (0 inside it).
fn rect_dist(r: &Rect, p: Vec2) -> f64 {
    let dx = (r[0] - p.x).max(p.x - r[2]).max(0.0);
    let dy = (r[1] - p.y).max(p.y - r[3]).max(0.0);
    dx.hypot(dy)
}

/// Whether the lines `runs` (each at `at`, from `lo` to `hi`) cover `lo`–`hi` at `at` (within
/// `tol`), almost all of it.
fn covered(runs: &[Run], at: f64, lo: f64, hi: f64, tol: f64) -> bool {
    let mut spans: Vec<(f64, f64)> = runs.iter().filter(|r| (r.at - at).abs() <= tol && r.hi > lo && r.lo < hi).map(|r| (r.lo, r.hi)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut reach = lo;
    let mut gaps = 0.0;
    for (a, b) in spans {
        if a > reach {
            gaps += a - reach;
        }
        reach = reach.max(b);
    }
    gaps += (hi - reach).max(0.0);
    gaps <= 0.05 * (hi - lo) + tol
}

/// The boxes among lines `hs` (horizontal) and `vs` (vertical): two horizontals of one span
/// (within `tol`) shut by vertical lines at both ends, at most [`MAX_BOXES`].
fn segment_boxes(hs: &[Run], vs: &[Run], tol: f64) -> Vec<Rect> {
    let mut hs: Vec<Run> = hs.to_vec();
    hs.sort_by(|a, b| a.lo.total_cmp(&b.lo).then(a.at.total_cmp(&b.at)));
    let mut out: Vec<Rect> = Vec::new();
    let mut tried = 0usize;
    for (i, a) in hs.iter().enumerate() {
        for b in hs.iter().skip(i + 1) {
            if b.lo > a.lo + tol || out.len() >= MAX_BOXES || tried >= MAX_PAIRS {
                break;
            }
            tried += 1;
            if (b.hi - a.hi).abs() > tol || (b.at - a.at).abs() <= tol {
                continue;
            }
            let (y0, y1) = (a.at.min(b.at), a.at.max(b.at));
            let (x0, x1) = (a.lo.min(b.lo), a.hi.max(b.hi));
            if covered(vs, x0, y0, y1, tol) && covered(vs, x1, y0, y1, tol) {
                out.push([x0, y0, x1, y1]);
            }
        }
    }
    out
}

/// The axis-aligned closed outlines of four corners among the view's objects.
fn outline_boxes(d: &Drawing, region: &Rect, tol: f64) -> Vec<Rect> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= MAX_BOXES {
            break;
        }
        let EntityKind::LwPolyline(p) = &e.kind else { continue };
        if p.vertices.iter().any(|v| v.bulge.abs() > 1e-9) {
            continue;
        }
        let mut pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
        let shut = pts.len() == 5 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= tol);
        if shut {
            pts.pop();
        }
        if pts.len() != 4 || !(p.closed || shut) || !pts.iter().all(|q| q.is_finite() && rect_holds(region, *q)) {
            continue;
        }
        let square = pts.iter().zip(pts.iter().cycle().skip(1)).all(|(a, b)| (a.x - b.x).abs() <= tol || (a.y - b.y).abs() <= tol);
        if !square {
            continue;
        }
        let b = cadaddy_geom::Bounds2::from_points(pts.iter().copied());
        if b.width() > tol && b.height() > tol {
            out.push([b.min.x, b.min.y, b.max.x, b.max.y]);
        }
    }
    out
}

/// A level line of the view: its height, its label, the elevation its label gives (feet).
struct LevelLine {
    y: f64,
    label: String,
    elevation_ft: Option<f64>,
}

/// The windows an elevation sheet `d` (the sheet `sheet`) draws by the tags of the scheduled
/// window types `types`, and why a view gave none.
pub(crate) fn read(d: &Drawing, sheet: &str, types: &[TypeSize]) -> (Vec<ElevWindow>, Vec<String>) {
    let mut out: Vec<ElevWindow> = Vec::new();
    let mut why: Vec<String> = Vec::new();
    if types.is_empty() {
        return (out, why);
    }
    let texts = sf::texts(d);
    let flat: Vec<&sf::TextItem> =
        texts.iter().filter(|t| t.rotation.abs() < 0.05 && t.height.is_finite() && t.height > 0.0 && t.at.is_finite()).collect();
    // The facades' titles: the sheet's view titles, then lettering that titles a facade alone.
    let mut titles: Vec<(String, Side, Vec2, f64, Option<Rect>)> = Vec::new();
    for v in sf::view_titles(d, &texts) {
        if let Some(side) = facade_of_title(&v.title) {
            let at = Vec2::new(v.at[0], v.at[1]);
            let h = flat.iter().find(|t| t.at.dist(at) < 1e-6).map_or(0.0, |t| t.height);
            titles.push((v.title.clone(), side, at, h, v.region));
        }
    }
    for t in &flat {
        if let Some(side) = facade_of_title(&t.value)
            && !titles.iter().any(|x| x.2.dist(t.at) <= 2.0 * t.height)
        {
            titles.push((t.value.clone(), side, t.at, t.height, None));
        }
    }
    titles.truncate(MAX_VIEWS);
    if titles.is_empty() {
        return (out, why);
    }
    let blocks: Vec<Rect> = sf::view_regions(d).into_iter().map(|(r, _)| r).collect();
    let all_segs: Vec<(Vec2, Vec2)> = super::gridtable::segments(d).into_iter().filter(|(a, b)| a.is_finite() && b.is_finite()).collect();
    for (title, side, at, h, region) in &titles {
        let h = if *h > 0.0 { *h } else { flat.iter().map(|t| t.height).fold(0.0, f64::max).max(1e-6) };
        let width = CHAR_WIDTH * h * title.chars().count() as f64;
        // The view's linework: its title's region, else the block just over the title, with the
        // blocks beside it (never past another view's title).
        let others: Vec<Vec2> = titles.iter().map(|t| t.2).filter(|p| p.dist(*at) > 2.0 * h).collect();
        let Some(r) = view_rect(&blocks, *region, *at, h, width, &others) else {
            why.push(format!("{sheet} {title}: no linework over its title"));
            continue;
        };
        let size = (r[2] - r[0]).max(r[3] - r[1]);
        if !(size.is_finite() && size > 0.0) {
            continue;
        }
        let tol = 1e-3 * size;
        let grown = [r[0] - 4.0 * h, r[1] - h, r[2] + 4.0 * h, r[3] + h];
        let view: Vec<&sf::TextItem> = flat.iter().copied().filter(|t| rect_holds(&grown, t.at)).collect();
        // Its lines: those crossing it (a level line or a building's edge runs past the blocks of
        // linework a sheet's views are found by): the view widened to the level lines crossing it,
        // then raised to the building's edges crossing that, never by a line much longer than the
        // view (a sheet's border).
        let crosses = |r: &Rect, a: &Vec2, b: &Vec2| a.x.max(b.x) >= r[0] && a.x.min(b.x) <= r[2] && a.y.max(b.y) >= r[1] && a.y.min(b.y) <= r[3];
        let longest = LONG_LINE_SHARE * (grown[2] - grown[0]).max(grown[3] - grown[1]);
        let mut area = grown;
        for vertical in [false, true] {
            let before = area;
            for (a, b) in all_segs.iter().filter(|(a, b)| a.dist(*b) <= longest && crosses(&before, a, b)) {
                if !vertical && (a.y - b.y).abs() <= tol {
                    area = [area[0].min(a.x.min(b.x)), area[1], area[2].max(a.x.max(b.x)), area[3]];
                } else if vertical && (a.x - b.x).abs() <= tol {
                    area = [area[0], area[1].min(a.y.min(b.y)), area[2], area[3].max(a.y.max(b.y))];
                }
            }
        }
        let segs: Vec<(Vec2, Vec2)> = all_segs.iter().filter(|(a, b)| crosses(&area, a, b)).take(MAX_SEGS).copied().collect();
        let (mut hs, mut vs) = (Vec::new(), Vec::new());
        for (a, b) in &segs {
            if (a.y - b.y).abs() <= tol && (a.x - b.x).abs() > tol {
                hs.push(Run { at: 0.5 * (a.y + b.y), lo: a.x.min(b.x), hi: a.x.max(b.x) });
            } else if (a.x - b.x).abs() <= tol && (a.y - b.y).abs() > tol {
                vs.push(Run { at: 0.5 * (a.x + b.x), lo: a.y.min(b.y), hi: a.y.max(b.y) });
            }
        }
        let levels = level_lines(&hs, &flat, &r, tol);
        let mut scale = levels_scale(&levels).map(|k| (k, "level lines".to_string()));
        let labelled_floor = levels
            .iter()
            .filter(|l| l.elevation_ft.is_some() && !l.label.to_ascii_uppercase().contains("GRADE"))
            .map(|l| l.y)
            .fold(f64::INFINITY, f64::min);
        // The tags of the scheduled types.
        let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = d
            .model
            .iter()
            .filter(|e| {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                !b.is_empty() && rect_holds(&grown, b.center())
            })
            .take(MAX_SEGS)
            .collect();
        let shapes = super::windowtypes::TagShapes::of(d, &ents);
        let tags: Vec<(&TypeSize, Vec2)> = view
            .iter()
            .filter_map(|t| {
                let v = t.value.trim();
                let ty = types.iter().find(|ty| ty.mark.trim().eq_ignore_ascii_case(v))?;
                let named = v.chars().any(|c| c.is_ascii_alphabetic()) && v.chars().any(|c| c.is_ascii_digit());
                (named || shapes.holds(t.at, t.height, v))
                    .then(|| (ty, t.at + Vec2::new(0.5 * CHAR_WIDTH * t.height * v.chars().count() as f64, 0.5 * t.height)))
            })
            .take(MAX_TAGS)
            .collect();
        if tags.is_empty() {
            continue;
        }
        let mut boxes = outline_boxes(d, &grown, tol);
        boxes.extend(segment_boxes(&hs, &vs, tol));
        boxes.sort_by(|a, b| a.iter().zip(b.iter()).fold(std::cmp::Ordering::Equal, |o, (x, y)| o.then(x.total_cmp(y))));
        boxes.dedup_by(|a, b| a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() <= tol));
        // Each tag's window: the box of its type's size by it.
        let mut found: Vec<(&TypeSize, Rect)> = Vec::new();
        for (ty, m) in &tags {
            if let Some((b, k)) = tag_box(&boxes, ty, *m, scale.as_ref().map(|s| s.0), tol) {
                if scale.is_none()
                    && let Some(k) = k
                {
                    scale = Some((k, format!("window type {}'s scheduled size", ty.mark.trim())));
                }
                if !found.iter().any(|(t, x)| t.mark == ty.mark && x.iter().zip(b.iter()).all(|(p, q)| (p - q).abs() <= tol)) {
                    found.push((ty, b));
                }
            }
        }
        let Some((k, how)) = scale else {
            why.push(format!("{sheet} {title}: no scale (no two labelled level lines, no tagged window of its scheduled size)"));
            continue;
        };
        if !(k.is_finite() && k > 0.0) {
            continue;
        }
        // The floor and the building's ends: its tall edges standing on it.
        let tall: Vec<&Run> = vs.iter().filter(|v| v.hi - v.lo >= TALL_FT * k).collect();
        let floor = if labelled_floor.is_finite() { labelled_floor } else { tall.iter().map(|v| v.lo).fold(f64::INFINITY, f64::min) };
        if !floor.is_finite() {
            why.push(format!("{sheet} {title}: no floor line and no building edges"));
            continue;
        }
        let ends: Vec<f64> = tall.iter().filter(|v| (v.lo - floor).abs() <= BASE_REACH_FT * k).map(|v| v.at).collect();
        let (left, right) = (ends.iter().copied().fold(f64::INFINITY, f64::min), ends.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        if !(left.is_finite() && right.is_finite() && right - left >= TALL_FT * k) {
            why.push(format!("{sheet} {title}: the building's ends are not drawn (no tall edges on its floor)"));
            continue;
        }
        for (ty, b) in found {
            let sill = (b[1] - floor) / k;
            if sill < -BELOW_FLOOR_FT || b[0] < left - tol || b[2] > right + tol || out.len() >= MAX_WINDOWS {
                continue;
            }
            let round = |v: f64| (v * 96.0).round() / 96.0;
            out.push(ElevWindow {
                mark: ty.mark.trim().to_string(),
                facade: Some(*side),
                sheet: sheet.to_string(),
                view: title.chars().take(120).collect(),
                from_ft: round((b[0] - left) / k),
                to_ft: round((b[2] - left) / k),
                facade_ft: round((right - left) / k),
                sill_ft: round(sill.max(0.0)),
                head_ft: round((b[3] - floor) / k),
                scale: how.clone(),
            });
        }
    }
    (out, why)
}

/// A line crossing a view widens it when no longer than this many times the view's size.
const LONG_LINE_SHARE: f64 = 2.5;
/// Blocks of linework join a view's within this many title heights.
const REGION_GAP: f64 = 8.0;
/// Rounds a view grows by the blocks beside it, at most.
const MAX_REGION_GROWTH: usize = 16;

/// The linework of the view titled at `at` (`h` high, `width` long): `seed` (the sheet's view
/// title's region), else the block nearest over the title; grown by the blocks within
/// [`REGION_GAP`] title heights of it. Never a block under its title, holding another view's
/// title (`others`) or standing over another title that stands over this one.
fn view_rect(blocks: &[Rect], seed: Option<Rect>, at: Vec2, h: f64, width: f64, others: &[Vec2]) -> Option<Rect> {
    let usable =
        |b: &Rect| b[1] >= at.y - h && !others.iter().any(|p| rect_holds(b, *p) || (p.y > at.y && p.y < b[1] && p.x + width >= b[0] && p.x <= b[2]));
    let first = seed.or_else(|| {
        blocks
            .iter()
            .filter(|b| usable(b) && b[1] - at.y <= TITLE_REACH * h && b[0] <= at.x + width + 4.0 * h && b[2] >= at.x - 4.0 * h)
            .min_by(|a, b| (a[1] - at.y).total_cmp(&(b[1] - at.y)))
            .copied()
    })?;
    let mut r = first;
    for _ in 0..MAX_REGION_GROWTH {
        let before = r;
        for b in blocks.iter().filter(|b| usable(b)) {
            let gap = (b[0] - r[2]).max(r[0] - b[2]).max(b[1] - r[3]).max(r[1] - b[3]).max(0.0);
            if gap <= REGION_GAP * h {
                r = [r[0].min(b[0]), r[1].min(b[1]), r[2].max(b[2]), r[3].max(b[3])];
            }
        }
        if r == before {
            break;
        }
    }
    Some(r)
}

/// The view's level lines: horizontal lines across half its width or more, each with the label
/// lettered by one of its ends and the elevation it gives.
fn level_lines(hs: &[Run], texts: &[&sf::TextItem], region: &Rect, tol: f64) -> Vec<LevelLine> {
    let w = region[2] - region[0];
    let mut lines: Vec<Run> = Vec::new();
    for r in hs.iter().filter(|r| r.hi - r.lo >= 0.5 * w) {
        match lines.iter_mut().find(|l| (l.at - r.at).abs() <= tol) {
            Some(l) => {
                l.lo = l.lo.min(r.lo);
                l.hi = l.hi.max(r.hi);
            }
            None => lines.push(*r),
        }
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    lines
        .iter()
        .map(|l| {
            let span = l.hi - l.lo;
            let mut near: Vec<&&sf::TextItem> = texts
                .iter()
                .filter(|t| {
                    // Lettered at one of its ends: starting by its right end, or ending by its left.
                    let w = CHAR_WIDTH * t.height * t.value.trim().chars().count() as f64;
                    let right = t.at.x >= l.hi - w - t.height && t.at.x <= l.hi + LABEL_REACH * t.height;
                    let left = t.at.x + w <= l.lo + t.height && t.at.x + w >= l.lo - LABEL_REACH * t.height;
                    (t.at.y - l.at).abs() <= 2.5 * t.height && span > 0.0 && (right || left)
                })
                .collect();
            near.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            let label = near.iter().map(|t| t.value.trim()).collect::<Vec<_>>().join(" ");
            let elevation_ft = near.iter().find_map(|t| super::perceive::feet_inches(&t.value.to_ascii_uppercase())).map(|i| i / 12.0);
            LevelLine { y: l.at, label, elevation_ft }
        })
        .collect()
}

/// The scale (sheet units per foot) the labelled level lines give: the two farthest apart.
fn levels_scale(levels: &[LevelLine]) -> Option<f64> {
    let labelled: Vec<(f64, f64)> = levels.iter().filter_map(|l| Some((l.y, l.elevation_ft?))).collect();
    let lo = labelled.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let hi = labelled.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let k = (hi.0 - lo.0) / (hi.1 - lo.1);
    (hi.1 - lo.1 >= 1.0 && k.is_finite() && k > 0.0).then_some(k)
}

/// Whether `drawn` (feet) is `want` (inches) within the size tolerance.
fn size_fits(drawn_ft: f64, want_in: f64) -> bool {
    (drawn_ft * 12.0 - want_in).abs() <= SIZE_TOL_IN.max(SIZE_TOL_SHARE * want_in)
}

/// The window box tag `m` of type `ty` names, among `boxes`, and the scale (sheet units per
/// foot) it gives when `k` (the view's) is not known: with a scale and a size, the box of the
/// type's size nearest the tag; with a size and no scale, the nearest box of the type's shape;
/// with no size, the largest box holding the tag and no other. A box holding the tag first.
fn tag_box(boxes: &[Rect], ty: &TypeSize, m: Vec2, k: Option<f64>, tol: f64) -> Option<(Rect, Option<f64>)> {
    let near = |b: &Rect| rect_dist(b, m) <= TAG_REACH * (b[2] - b[0]).max(b[3] - b[1]);
    let pick = |c: Vec<(Rect, Option<f64>)>| {
        c.into_iter().min_by(|a, b| {
            let (da, db) = (rect_dist(&a.0, m), rect_dist(&b.0, m));
            da.total_cmp(&db).then(((b.0[2] - b.0[0]) * (b.0[3] - b.0[1])).total_cmp(&((a.0[2] - a.0[0]) * (a.0[3] - a.0[1]))))
        })
    };
    match (k, ty.width_in.filter(|w| *w > 0.0), ty.height_in.filter(|h| *h > 0.0)) {
        (Some(k), Some(w), h) => pick(
            boxes
                .iter()
                .filter(|b| near(b) && size_fits((b[2] - b[0]) / k, w) && h.is_none_or(|h| size_fits((b[3] - b[1]) / k, h)))
                .map(|b| (*b, None))
                .collect(),
        ),
        (None, Some(w), Some(h)) => pick(
            boxes
                .iter()
                .filter(|b| near(b))
                .filter_map(|b| {
                    let (kw, kh) = ((b[2] - b[0]) / (w / 12.0), (b[3] - b[1]) / (h / 12.0));
                    ((kw / kh - 1.0).abs() <= SCALE_AGREE && kw > tol).then_some((*b, Some(0.5 * (kw + kh))))
                })
                .collect(),
        ),
        _ => boxes
            .iter()
            .filter(|b| rect_holds(b, m))
            .max_by(|a, b| ((a[2] - a[0]) * (a[3] - a[1])).total_cmp(&((b[2] - b[0]) * (b[3] - b[1]))))
            .map(|b| (*b, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Entity, Handle, Line, LwPolyline, Text};
    use cadaddy_geom::Vec3;

    /// Sheet units per foot of the test elevations (a quarter-inch elevation read in inches).
    const K: f64 = 0.25;

    fn push(d: &mut Drawing, kind: EntityKind) {
        let h = Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        d.model.push(Entity::new(h, kind));
    }

    /// A line between two points given in feet on the elevation.
    fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
        let p = |(x, y): (f64, f64)| Vec3::new(x * K, y * K, 0.0);
        push(d, EntityKind::Line(Line { a: p(a), b: p(b) }));
    }

    fn text(d: &mut Drawing, at: (f64, f64), value: &str, height_ft: f64) {
        let t = Text {
            insert: Vec3::new(at.0 * K, at.1 * K, 0.0),
            align_pt: None,
            height: height_ft * K,
            value: value.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        };
        push(d, EntityKind::Text(t));
    }

    /// A box drawn as four lines (feet).
    fn boxed(d: &mut Drawing, x0: f64, y0: f64, x1: f64, y1: f64) {
        line(d, (x0, y0), (x1, y0));
        line(d, (x1, y0), (x1, y1));
        line(d, (x1, y1), (x0, y1));
        line(d, (x0, y1), (x0, y0));
    }

    /// A diamond tag round the mark `mark` lettered at `at` (feet).
    fn diamond_tag(d: &mut Drawing, at: (f64, f64), mark: &str) {
        text(d, at, mark, 1.0);
        let c = (at.0 + 0.35, at.1 + 0.5);
        let vertices = [(c.0, c.1 + 1.2), (c.0 + 1.2, c.1), (c.0, c.1 - 1.2), (c.0 - 1.2, c.1)]
            .iter()
            .map(|(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x * K, y * K), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
            .collect();
        push(d, EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }));
    }

    /// A 40' facade (x 10–50 ft on the sheet), 18' to its parapet, its floor at y = 0, titled
    /// `title`: a 16' × 4' window at sill 8' from 20' along it (mullions every 4', tagged 4
    /// in a diamond under it), a 4' × 3'-8" window under it at sill 3' (tagged 1), a door, a
    /// band of brick hatch lines, and its level lines labelled when `labelled`.
    fn north_elevation(title: &str, labelled: bool) -> Drawing {
        let mut d = Drawing::new_imperial();
        // The building's outline: its two ends and the parapet's top, the floor line across.
        line(&mut d, (10.0, 0.0), (10.0, 18.0));
        line(&mut d, (50.0, 0.0), (50.0, 18.0));
        line(&mut d, (10.0, 18.0), (50.0, 18.0));
        line(&mut d, (4.0, 0.0), (56.0, 0.0));
        if labelled {
            line(&mut d, (4.0, 18.0), (56.0, 18.0));
            text(&mut d, (57.0, 0.2), "FINISH FLOOR", 1.0);
            text(&mut d, (57.0, -1.4), "100'-0\"", 1.0);
            text(&mut d, (57.0, 18.2), "T.O. PARAPET", 1.0);
            text(&mut d, (57.0, 16.6), "118'-0\"", 1.0);
        }
        // The band window: its frame, its mullions, its tag.
        boxed(&mut d, 30.0, 8.0, 46.0, 12.0);
        for x in [34.0, 38.0, 42.0] {
            line(&mut d, (x, 8.0), (x, 12.0));
        }
        diamond_tag(&mut d, (37.7, 6.5), "4");
        // The service window under it, at sill 3'.
        boxed(&mut d, 36.0, 3.0, 40.0, 6.0 + 8.0 / 12.0);
        diamond_tag(&mut d, (37.7, 1.0), "1");
        // A door and a brick band (hatch lines across the facade).
        boxed(&mut d, 14.0, 0.0, 17.0, 7.0);
        for i in 0..10 {
            let y = 13.0 + 0.4 * f64::from(i);
            line(&mut d, (10.0, y), (50.0, y));
        }
        // A tag of no scheduled type, and the view's title.
        diamond_tag(&mut d, (20.0, 10.0), "9");
        text(&mut d, (22.0, -8.0), title, 1.5);
        d
    }

    fn types() -> Vec<TypeSize> {
        vec![
            TypeSize { mark: "1".into(), width_in: Some(48.0), height_in: Some(44.0) },
            TypeSize { mark: "4".into(), width_in: Some(192.0), height_in: Some(48.0) },
        ]
    }

    fn summary(w: &[ElevWindow]) -> Vec<(String, Option<Side>, f64, f64, f64, f64, f64)> {
        let mut v: Vec<_> = w.iter().map(|w| (w.mark.clone(), w.facade, w.from_ft, w.to_ft, w.sill_ft, w.head_ft, w.facade_ft)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    /// Q6929: the elevation's tagged windows are read by their tags: each its box of its type's
    /// size by the tag (the band window's mullion panes and the brick band are no window), its
    /// ends from the building's left end, its sill and head over the floor, at the scale the
    /// labelled level lines give. A tag of no scheduled type is no window.
    #[test]
    fn tagged_windows_are_read_off_a_titled_exterior_elevation() {
        let d = north_elevation("FRONT ELEVATION - NORTH", true);
        let (w, why) = read(&d, "QA-201", &types());
        assert_eq!(
            summary(&w),
            vec![
                ("1".into(), Some(Side::North), 26.0, 30.0, 3.0, 6.0 + 8.0 / 12.0, 40.0),
                ("4".into(), Some(Side::North), 20.0, 36.0, 8.0, 12.0, 40.0),
            ],
            "{why:?}"
        );
        assert!(w.iter().all(|w| w.scale == "level lines" && w.sheet == "QA-201"), "{w:?}");
    }

    /// With no labelled level lines the tagged window of its type's scheduled shape gives the
    /// scale, and the building's tall edges give the floor: the same windows.
    #[test]
    fn with_no_level_labels_a_scheduled_window_gives_the_scale() {
        let d = north_elevation("NORTH ELEVATION", false);
        let (w, why) = read(&d, "QA-201", &types());
        assert_eq!(
            summary(&w),
            vec![
                ("1".into(), Some(Side::North), 26.0, 30.0, 3.0, 6.0 + 8.0 / 12.0, 40.0),
                ("4".into(), Some(Side::North), 20.0, 36.0, 8.0, 12.0, 40.0),
            ],
            "{why:?}"
        );
        assert!(w.iter().all(|w| w.scale.contains("scheduled size")), "{w:?}");
    }

    /// An interior elevation, a section and a view of no facade give no windows, and a type
    /// drawn at another size than its schedule's is not taken from a box of another size.
    #[test]
    fn interior_elevations_and_boxes_of_another_size_give_no_window() {
        for title in ["INTERIOR ELEVATION - NORTH", "BUILDING SECTION", "ENLARGED PLAN"] {
            let (w, _) = read(&north_elevation(title, true), "QA-201", &types());
            assert!(w.is_empty(), "{title}: {w:?}");
        }
        let wide = vec![TypeSize { mark: "4".into(), width_in: Some(240.0), height_in: Some(48.0) }];
        let (w, _) = read(&north_elevation("NORTH ELEVATION", true), "QA-201", &wide);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(facade_of_title("SOUTH ELEVATION"), Some(Side::South));
        assert_eq!(facade_of_title("EAST"), None);
    }
}
