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
use serde_json::{Value, json};

use super::{CommandSpec, bad, bool_or, str_param};
use crate::{Result, Session};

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
/// A building's facade is at least this many feet long.
const TALL_FT: f64 = 8.0;
/// A building's edge rises at least this many feet off its floor (a storefront's wall under a
/// canopy band stands little more than its doors' height).
const EDGE_FT: f64 = 6.0;
/// An edge stands on the floor when its foot is within this many feet of it.
const BASE_REACH_FT: f64 = 2.0;
/// A tag names a box within this many of the box's larger sides from it.
const TAG_REACH: f64 = 1.5;
/// A level line's label is lettered within this many of its letter heights past the line's end.
const LABEL_REACH: f64 = 3.0;
/// A window read off an elevation stands within this many feet of its type's scheduled sill.
const SILL_TOL_FT: f64 = 1.0;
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
    /// How high the facade stands over its floor line at its ends, feet (0: not read).
    pub top_ft: f64,
    /// How the elevation's scale was found.
    pub scale: String,
}

/// A scheduled window type: its mark and size (inches), and its sill, when the schedule gives
/// them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypeSize {
    pub mark: String,
    pub width_in: Option<f64>,
    pub height_in: Option<f64>,
    /// Its sill over the floor (feet) when the schedule gives one.
    pub sill_ft: Option<f64>,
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

/// The boxes a sill shuts with the two jambs standing on its ends, or a head with the two jambs
/// hanging from its ends, the jambs ending level (within twice `tol`): up to (down to) the
/// nearer jamb's end; or with the one jamb at one of its ends, the other end open: up to (down
/// to) that jamb's end. At most [`MAX_BOXES`]. A window whose head or sill (or a jamb) is no
/// line of its own.
fn jamb_boxes(hs: &[Run], vs: &[Run], tol: f64) -> Vec<Rect> {
    let mut vs: Vec<Run> = vs.to_vec();
    vs.sort_by(|a, b| a.at.total_cmp(&b.at));
    // How far the jamb lines at `x` reach on from `y`, up or down (gaps of `tol` bridged).
    let reach = |x: f64, y: f64, up: bool| -> f64 {
        let i0 = vs.partition_point(|v| v.at < x - tol);
        let mut spans: Vec<(f64, f64)> =
            vs.get(i0..).unwrap_or_default().iter().take_while(|v| v.at <= x + tol).take(MAX_TAGS).map(|v| (v.lo, v.hi)).collect();
        let mut r = y;
        if up {
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (lo, hi) in spans {
                if lo <= r + tol && hi > r {
                    r = hi;
                }
            }
        } else {
            spans.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (lo, hi) in spans {
                if hi >= r - tol && lo < r {
                    r = lo;
                }
            }
        }
        r
    };
    let mut out = Vec::new();
    for a in hs.iter().take(MAX_SEGS) {
        if out.len() >= MAX_BOXES {
            break;
        }
        for up in [true, false] {
            let (l, r) = (reach(a.lo, a.at, up), reach(a.hi, a.at, up));
            let (l_on, r_on) = ((l - a.at).abs() > tol, (r - a.at).abs() > tol);
            // Both jambs ending level, or one jamb with the other end open (a window drawn
            // against a pier or a band that has no jamb line of its own).
            let end = if l_on && r_on {
                if (l - r).abs() > 2.0 * tol {
                    continue;
                }
                if up { l.min(r) } else { l.max(r) }
            } else if l_on {
                l
            } else {
                r
            };
            if (end - a.at).abs() > tol {
                out.push(if up { [a.lo, a.at, a.hi, end] } else { [a.lo, end, a.hi, a.at] });
            }
        }
    }
    out
}

/// The boxes of each tagged type's scheduled size (at the view's scale `k`, sheet units a foot)
/// round its tag (`tags`) that lines draw all four sides of (else three, a sill or head among
/// them), whatever runs on past their corners: two lines up its width apart and two across its
/// height apart. At most
/// [`MAX_BOXES`], [`MAX_PAIRS`] corners tried.
fn sized_boxes(hs: &[Run], vs: &[Run], tags: &[(&TypeSize, Vec2)], k: f64, tol: f64) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    let mut tried = 0usize;
    for (ty, m) in tags {
        // (all four sides drawn first: three only where no box of its has four)
        let (mut four, mut three): (Vec<Rect>, Vec<Rect>) = (Vec::new(), Vec::new());
        let (Some(w), Some(h)) = (ty.width_in.filter(|w| *w > 0.0), ty.height_in.filter(|h| *h > 0.0)) else { continue };
        let (bw, bh) = (w / 12.0 * k, h / 12.0 * k);
        let (tw, th) = (SIZE_TOL_IN.max(SIZE_TOL_SHARE * w) / 12.0 * k, SIZE_TOL_IN.max(SIZE_TOL_SHARE * h) / 12.0 * k);
        let reach = TAG_REACH * bw.max(bh);
        // The lines that may be its sides: within its size and reach of the tag.
        let ups: Vec<&Run> = vs.iter().filter(|v| (v.at - m.x).abs() <= bw + reach && v.hi - v.lo >= 0.5 * bh).take(MAX_TAGS).collect();
        let acrosses: Vec<&Run> = hs.iter().filter(|r| (r.at - m.y).abs() <= bh + reach && r.hi - r.lo >= 0.5 * bw).take(MAX_TAGS).collect();
        for l in &ups {
            for r in ups.iter().filter(|r| ((r.at - l.at) - bw).abs() <= tw) {
                for b in &acrosses {
                    for t in acrosses.iter().filter(|t| ((t.at - b.at) - bh).abs() <= th) {
                        tried += 1;
                        if tried > MAX_PAIRS || out.len() + four.len() + three.len() >= MAX_BOXES {
                            out.extend(if four.is_empty() { three } else { four });
                            return out;
                        }
                        let (x0, x1, y0, y1) = (l.at, r.at, b.at, t.at);
                        let sides =
                            [covered(vs, x0, y0, y1, tol), covered(vs, x1, y0, y1, tol), covered(hs, y0, x0, x1, tol), covered(hs, y1, x0, x1, tol)];
                        // (three sides: a sill or a head among them)
                        let n = sides.iter().filter(|s| **s).count();
                        if n == 4 {
                            four.push([x0, y0, x1, y1]);
                        } else if n == 3 && (sides[2] || sides[3]) {
                            three.push([x0, y0, x1, y1]);
                        }
                    }
                }
            }
        }
        out.extend(if four.is_empty() { three } else { four });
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
    read_traced(d, sheet, types, None)
}

/// [`read`], with what each view gave on the way (its region, level lines, scale, floor, ends,
/// tags and boxes) put in `trace` when given.
fn read_traced(d: &Drawing, sheet: &str, types: &[TypeSize], mut trace: Option<&mut Vec<Value>>) -> (Vec<ElevWindow>, Vec<String>) {
    let mut out: Vec<ElevWindow> = Vec::new();
    let mut why: Vec<String> = Vec::new();
    if types.is_empty() {
        return (out, why);
    }
    let texts = sf::texts(d);
    let flat: Vec<&sf::TextItem> =
        texts.iter().filter(|t| t.rotation.abs() < 0.05 && t.height.is_finite() && t.height > 0.0 && t.at.is_finite()).collect();
    // The facades' titles: the sheet's view titles, then lettering that titles a facade alone.
    let mut titles: Vec<(String, Side, Vec2, f64, Option<String>)> = Vec::new();
    let views = sf::view_titles(d, &texts);
    for v in &views {
        if let Some(side) = facade_of_title(&v.title) {
            let at = Vec2::new(v.at[0], v.at[1]);
            let h = flat.iter().find(|t| t.at.dist(at) < 1e-6).map_or(0.0, |t| t.height);
            titles.push((v.title.clone(), side, at, h, v.scale_text.clone()));
        }
    }
    for t in &flat {
        if let Some(side) = facade_of_title(&t.value)
            && !titles.iter().any(|x| x.2.dist(t.at) <= 2.0 * t.height)
        {
            titles.push((t.value.clone(), side, t.at, t.height, None));
        }
    }
    // Every view's title: where the sheet's views part (a view stands over its title).
    let all_titles: Vec<Vec2> = views.iter().map(|v| Vec2::new(v.at[0], v.at[1])).chain(titles.iter().map(|t| t.2)).take(MAX_TITLES).collect();
    let ext = d.extents(&cadaddy_doc::Space::Model);
    // A page read at its sheet's size (inches): a view's scale note gives its scale.
    let on_paper = !ext.is_empty() && ext.width() <= PAPER_MAX_IN && ext.height() <= PAPER_MAX_IN;
    titles.truncate(MAX_VIEWS);
    if titles.is_empty() {
        return (out, why);
    }
    let blocks: Vec<Rect> = sf::view_regions(d).into_iter().map(|(r, _)| r).collect();
    let all_segs: Vec<(Vec2, Vec2)> = super::gridtable::segments(d).into_iter().filter(|(a, b)| a.is_finite() && b.is_finite()).collect();
    // The sheet's pictures (never one in its title block: a seal, a stamp, a logo).
    let pictures: Vec<&cadaddy_doc::Image> = d
        .model
        .iter()
        .filter_map(|e| if let EntityKind::Image(i) = &e.kind { Some(i.as_ref()) } else { None })
        .filter(|i| !super::guided::in_title_strip(i, &ext))
        .take(MAX_PICTURES)
        .collect();
    // The pictures looked at: their pixels are let go once the sheet is read (a set's pages are
    // large).
    let mut used: Vec<String> = Vec::new();
    // What is drawn across `x0`–`x1` between the heights `y0` and `y1`, in [`DIVIDE_BINS`] bins:
    // the lines, the lettering and the pictures' ink there (never a line across all of it: a
    // sheet's frame, a rule over views).
    let drawn = |x0: f64, x1: f64, y0: f64, y1: f64| -> Vec<bool> {
        let mut bins = vec![false; DIVIDE_BINS];
        let step = (x1 - x0) / DIVIDE_BINS as f64;
        if !(step.is_finite() && step > 0.0) {
            return bins;
        }
        let mut fill = |a: f64, b: f64| {
            let (a, b) = (a.min(b), a.max(b));
            if !(a.is_finite() && b.is_finite()) || b < x0 || a > x1 || (a <= x0 && b >= x1) {
                return;
            }
            let i0 = ((a - x0) / step).floor().max(0.0) as usize;
            let i1 = (((b - x0) / step).floor().max(0.0) as usize).min(DIVIDE_BINS - 1);
            for k in i0..=i1 {
                if let Some(v) = bins.get_mut(k) {
                    *v = true;
                }
            }
        };
        for (a, b) in &all_segs {
            if a.y.max(b.y) >= y0 && a.y.min(b.y) <= y1 {
                fill(a.x, b.x);
            }
        }
        for t in &flat {
            if t.at.y >= y0 && t.at.y <= y1 {
                fill(t.at.x, t.at.x + CHAR_WIDTH * t.height * t.value.chars().count() as f64);
            }
        }
        for pic in &pictures {
            for (k, ink) in picture_ink(pic, [x0, y0, x1, y1], DIVIDE_BINS).into_iter().enumerate() {
                if ink && let Some(v) = bins.get_mut(k) {
                    *v = true;
                }
            }
        }
        bins
    };
    if !pictures.is_empty() {
        used.extend(pictures.iter().map(|p| p.path.clone()));
    }
    'view: for (title, side, at, h, scale_text) in &titles {
        let h = if *h > 0.0 { *h } else { flat.iter().map(|t| t.height).fold(0.0, f64::max).max(1e-6) };
        let width = CHAR_WIDTH * h * title.chars().count() as f64;
        // The view's cell of the sheet.
        let cell = title_cell(*at, h, &all_titles, &ext, &drawn);
        // A view its lines don't read (a picture of the elevation under its vector lettering, as
        // an approved or rendered set prints it) is read again with the picture's lines traced.
        let picture = pictures.iter().find(|pic| covers_cell(pic, &cell));
        let mut traced: Vec<(Vec2, Vec2)> = Vec::new();
        // The traced picture's pixel on the sheet.
        let mut pixel = 0.0;
        // Why its lines gave nothing, while its picture is still to be read.
        let mut first_why: Option<String> = None;
        for pass in 0..2u8 {
            if pass == 1 {
                let Some(pic) = picture else { continue 'view };
                (traced, pixel) = picture_segments(pic, &cell);
                if traced.is_empty() {
                    why.extend(first_why.take());
                    why.push(format!("{sheet} {title}: its picture traced to no lines"));
                    continue 'view;
                }
            }
            // Gives the view up: on its lines, to read it again off its picture; else for good.
            macro_rules! give_up {
                ($why:expr) => {{
                    let mut w: String = $why;
                    if pass == 0 && picture.is_some() {
                        first_why = Some(w);
                        continue;
                    }
                    if pass == 1 {
                        w.push_str(" (its picture traced too)");
                    }
                    why.push(w);
                    continue 'view;
                }};
            }
            // The view's lines: a picture's traced ones alone (the vector lines over it are its
            // dimensions and leaders).
            let pool = || all_segs.iter().filter(|_| pass == 0).chain(traced.iter());
            // Its linework: the block just over the title with the blocks beside it in the cell (the
            // cell itself for a view read off its picture).
            // (a view read off its picture: all of its cell, its lines are the picture's)
            let Some(r) = (if pass == 1 { Some(cell) } else { view_rect(&blocks, *at, h, width, &cell) }) else {
                give_up!(format!("{sheet} {title}: no linework over its title"))
            };
            let size = (r[2] - r[0]).max(r[3] - r[1]);
            if !(size.is_finite() && size > 0.0) {
                continue 'view;
            }
            // (a traced line stands a pixel or two off, and parts where others meet it)
            let tol = if pass == 1 { (1e-3 * size).max(PIXEL_TOL * pixel) } else { 1e-3 * size };
            let grown = [r[0] - 4.0 * h, r[1] - h, r[2] + 4.0 * h, r[3] + h];
            let view: Vec<&sf::TextItem> = flat.iter().copied().filter(|t| rect_holds(&grown, t.at)).collect();
            // Its lines: those crossing it (a level line or a building's edge runs past the blocks of
            // linework a sheet's views are found by): the view widened to the level lines crossing it,
            // then raised to the building's edges crossing that, never by a line much longer than the
            // view (a sheet's border).
            let crosses = |r: &Rect, a: &Vec2, b: &Vec2| a.x.max(b.x) >= r[0] && a.x.min(b.x) <= r[2] && a.y.max(b.y) >= r[1] && a.y.min(b.y) <= r[3];
            let longest = LONG_LINE_SHARE * (grown[2] - grown[0]).max(grown[3] - grown[1]);
            let mut area = clip(grown, &cell);
            for vertical in [false, true] {
                let before = area;
                for (a, b) in pool().filter(|(a, b)| a.dist(*b) <= longest && crosses(&before, a, b)) {
                    if !vertical && (a.y - b.y).abs() <= tol {
                        area = [area[0].min(a.x.min(b.x)), area[1], area[2].max(a.x.max(b.x)), area[3]];
                    } else if vertical && (a.x - b.x).abs() <= tol {
                        area = [area[0], area[1].min(a.y.min(b.y)), area[2], area[3].max(a.y.max(b.y))];
                    }
                }
                area = clip(area, &cell);
            }
            let segs: Vec<(Vec2, Vec2)> = pool().filter(|(a, b)| crosses(&area, a, b)).take(MAX_SEGS).copied().collect();
            let (mut hs, mut vs) = (Vec::new(), Vec::new());
            // Each line kept to the view's cell (a sheet's frame line crossing it is not its own).
            for (a, b) in &segs {
                if (a.y - b.y).abs() <= tol && (a.x - b.x).abs() > tol {
                    let (lo, hi) = (a.x.min(b.x).max(cell[0]), a.x.max(b.x).min(cell[2]));
                    if hi - lo > tol {
                        hs.push(Run { at: 0.5 * (a.y + b.y), lo, hi });
                    }
                } else if (a.x - b.x).abs() <= tol && (a.y - b.y).abs() > tol {
                    let (lo, hi) = (a.y.min(b.y).max(cell[1]), a.y.max(b.y).min(cell[3]));
                    if hi - lo > tol {
                        vs.push(Run { at: 0.5 * (a.x + b.x), lo, hi });
                    }
                }
            }
            // A level line or a building's edge drawn in pieces (parted where other lines meet it);
            // never a line the cell cuts at both its ends (the sheet's frame, a rule between views).
            let (mut h_runs, mut v_runs) = (joined(&hs, tol), joined(&vs, tol));
            h_runs.retain(|r| !(r.lo <= cell[0] + tol && r.hi >= cell[2] - tol));
            // Nor a building's edge reaching down past its view's title (the sheet's frame).
            v_runs.retain(|r| r.lo > cell[1] + tol);
            let levels = level_lines(&h_runs, &flat, &r, tol);
            let mut scale = levels_scale(&levels).map(|k| (k, "level lines".to_string())).or_else(|| {
                let k = scale_text.as_deref().filter(|_| on_paper).and_then(cadaddy_mepfix::sheet_reader::parse_scale)?;
                (k.is_finite() && k > 0.0).then(|| (k, format!("the view's scale note {}", scale_text.as_deref().unwrap_or(""))))
            });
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
                if pass == 1 {
                    why.push(format!("{sheet} {title}: no tag of a scheduled window type"));
                }
                continue 'view;
            }
            let mut boxes = outline_boxes(d, &grown, tol);
            boxes.extend(segment_boxes(&hs, &vs, tol));
            if pass == 1 {
                // (a traced window's head and sill part at each mullion)
                boxes.extend(segment_boxes(&h_runs, &v_runs, tol));
                // (and its head may be no line of its own: glazing meeting a hatched band)
                boxes.extend(jamb_boxes(&h_runs, &v_runs, tol));
                // (and its sill and head may run on past its jambs: a band of glazing between
                // piers)
                if let Some((k, _)) = &scale {
                    boxes.extend(sized_boxes(&h_runs, &v_runs, &tags, *k, tol));
                }
            }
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
                give_up!(format!("{sheet} {title}: no scale (no two labelled level lines, no tagged window of its scheduled size)"))
            };
            if !(k.is_finite() && k > 0.0) {
                continue 'view;
            }
            // The floor and the building's ends: its tall edges standing on it.
            let tall: Vec<&Run> = v_runs.iter().filter(|v| v.hi - v.lo >= EDGE_FT * k).collect();
            let floor = if labelled_floor.is_finite() { labelled_floor } else { tall.iter().map(|v| v.lo).fold(f64::INFINITY, f64::min) };
            if !floor.is_finite() {
                give_up!(format!("{sheet} {title}: no floor line and no building edges"))
            }
            let ends: Vec<f64> = tall.iter().filter(|v| (v.lo - floor).abs() <= BASE_REACH_FT * k).map(|v| v.at).collect();
            let (left, right) = (ends.iter().copied().fold(f64::INFINITY, f64::min), ends.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            if let Some(t) = trace.as_deref_mut() {
                let mut v_long: Vec<&Run> = v_runs.iter().collect();
                v_long.sort_by(|a, b| (b.hi - b.lo).total_cmp(&(a.hi - a.lo)));
                let v_long: Vec<Value> = v_long.iter().take(12).map(|r| json!([r.at, r.lo, r.hi])).collect();
                // The boxes and the lines across by each tag.
                let mut near: Vec<Value> = Vec::new();
                for (_, m) in &tags {
                    let mut bs: Vec<&Rect> = boxes.iter().filter(|b| rect_dist(b, *m) <= 2.0 * TAG_REACH * (b[2] - b[0]).max(b[3] - b[1])).collect();
                    bs.sort_by(|a, b| rect_dist(a, *m).total_cmp(&rect_dist(b, *m)));
                    let hl: Vec<Value> = h_runs
                        .iter()
                        .filter(|r| (r.at - m.y).abs() <= 8.0 * k && r.lo <= m.x + 12.0 * k && r.hi >= m.x - 12.0 * k)
                        .take(30)
                        .map(|r| json!([r.at, r.lo, r.hi]))
                        .collect();
                    let vl: Vec<Value> = v_runs
                        .iter()
                        .filter(|r| (r.at - m.x).abs() <= 12.0 * k && r.lo <= m.y + 8.0 * k && r.hi >= m.y - 8.0 * k)
                        .take(40)
                        .map(|r| json!([r.at, r.lo, r.hi]))
                        .collect();
                    near.push(json!({"tag": [m.x, m.y], "boxes": bs.iter().take(12).collect::<Vec<_>>(), "h": hl, "v": vl}));
                }
                t.push(json!({
                "title": title, "pass": pass, "traced": traced.len(), "cell": cell, "region": r, "area": area, "scale": k, "scale_from": how, "floor": floor,
                "levels": levels.iter().map(|l| json!([l.y, l.label.chars().take(60).collect::<String>(), l.elevation_ft])).collect::<Vec<_>>(),
                "tall": tall.iter().take(40).map(|v| json!([v.at, v.lo, v.hi])).collect::<Vec<_>>(),
                "ends": [left, right], "tags": tags.iter().map(|(ty, m)| json!([ty.mark, m.x, m.y])).collect::<Vec<_>>(),
                "tol": tol, "near": near, "segs": segs.len(), "v_long": v_long, "boxes": boxes.len(), "found": found.iter().map(|(ty, b)| json!([ty.mark, b])).collect::<Vec<_>>(),
            }));
            }
            if !(left.is_finite() && right.is_finite() && right - left >= TALL_FT * k) {
                give_up!(format!("{sheet} {title}: the building's ends are not drawn (no tall edges on its floor)"))
            }
            // Tags with no window box of their type on the view's lines: its picture may draw them.
            if found.is_empty() && pass == 0 && picture.is_some() {
                continue;
            }
            for (ty, b) in found {
                let sill = (b[1] - floor) / k;
                if sill < -BELOW_FLOOR_FT || b[0] < left - tol || b[2] > right + tol || out.len() >= MAX_WINDOWS {
                    continue;
                }
                // A type the schedule gives a sill stands at it: a box elsewhere is another thing.
                if let Some(want) = ty.sill_ft.filter(|v| v.is_finite())
                    && (sill - want).abs() > SILL_TOL_FT
                {
                    why.push(format!("{sheet} {title}: type {} drawn at sill {sill:.1} ft, scheduled {want:.1} ft: not taken", ty.mark.trim()));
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
                    top_ft: round(
                        (tall.iter().filter(|v| v.at <= left + tol || v.at >= right - tol).map(|v| v.hi).fold(floor, f64::max) - floor) / k,
                    ),
                    scale: how.clone(),
                });
            }
            continue 'view;
        }
    }
    for path in &used {
        cadaddy_render::images::forget(path);
    }
    (out, why)
}

/// A line crossing a view widens it when no longer than this many times the view's size.
const LONG_LINE_SHARE: f64 = 2.5;
/// Blocks of linework join a view's within this many title heights.
const REGION_GAP: f64 = 8.0;
/// Rounds a view grows by the blocks beside it, at most.
const MAX_REGION_GROWTH: usize = 16;
/// Titles within this many title heights of one another's height stand in one row.
const ROW_TITLES: f64 = 3.0;
/// A view's title stands this many title heights inside its view's left end, at most (its
/// number's bubble before it).
const TITLE_INSET: f64 = 6.0;
/// View titles looked at on one sheet, at most.
const MAX_TITLES: usize = 80;
/// A page read at its sheet's size is no more than this many inches across.
const PAPER_MAX_IN: f64 = 100.0;
/// Pictures looked at on one sheet, at most.
const MAX_PICTURES: usize = 64;
/// Lines traced off a picture are joined within this many of its pixels.
const PIXEL_TOL: f64 = 6.0;
/// A picture holds a view when it covers at least this share of the view's cell.
const PICTURE_COVER: f64 = 0.5;
/// Pixels of a picture traced for one view, at most (a larger crop is traced at a coarser step).
const MAX_TRACE_PIXELS: usize = 16_000_000;

/// Where a picture is placed: its corner, the drawing's step per pixel along its width and its
/// height (pixels counted up from its bottom row), when it stands square to the sheet.
fn picture_frame(pic: &cadaddy_doc::Image, w: f64, h: f64) -> Option<(Vec2, Vec2, Vec2)> {
    if !(w >= 1.0 && h >= 1.0) {
        return None;
    }
    let (u, v) = (pic.u.xy() * (pic.size.x / w), pic.v.xy() * (pic.size.y / h));
    let square = u.y.abs() <= 1e-6 * u.x.abs() && v.x.abs() <= 1e-6 * v.y.abs() && u.x.abs() > 0.0 && v.y.abs() > 0.0;
    (square && u.is_finite() && v.is_finite() && pic.insert.xy().is_finite()).then_some((pic.insert.xy(), u, v))
}

/// The picture's box on the sheet.
fn picture_rect(pic: &cadaddy_doc::Image) -> Option<Rect> {
    let (o, u, v) = (pic.insert.xy(), pic.u.xy() * pic.size.x, pic.v.xy() * pic.size.y);
    let b = cadaddy_geom::Bounds2::from_points([o, o + u, o + v, o + u + v]);
    (!b.is_empty() && b.min.is_finite() && b.max.is_finite()).then_some([b.min.x, b.min.y, b.max.x, b.max.y])
}

/// Whether the picture `pic` covers most of the view's cell `cell` ([`PICTURE_COVER`]).
fn covers_cell(pic: &cadaddy_doc::Image, cell: &Rect) -> bool {
    let Some(p) = picture_rect(pic) else { return false };
    let (w, h) = ((p[2].min(cell[2]) - p[0].max(cell[0])).max(0.0), (p[3].min(cell[3]) - p[1].max(cell[1])).max(0.0));
    let area = (cell[2] - cell[0]) * (cell[3] - cell[1]);
    area > 0.0 && w * h >= PICTURE_COVER * area
}

/// The lines of the picture `pic` inside the view's cell `cell`: its straight strokes across and
/// up ([`ink_strokes`]; an elevation's edges, floor, sills, heads and jambs), on the sheet.
/// With the size of the pixel traced on the sheet; none when its pixels can't be read.
fn picture_segments(pic: &cadaddy_doc::Image, cell: &Rect) -> (Vec<(Vec2, Vec2)>, f64) {
    let mut out = Vec::new();
    let mut pixel = 0.0;
    let Some(raster) = cadaddy_render::images::get(&pic.path) else { return (out, pixel) };
    let (w, h) = (raster.width as usize, raster.height as usize);
    if let Some((o, u, v)) = picture_frame(pic, w as f64, h as f64) {
        // The cell in pixels (x from the left column, y up from the bottom row).
        let px = |x: f64| (x - o.x) / u.x;
        let py = |y: f64| (y - o.y) / v.y;
        let (x0, x1) = (px(cell[0]).min(px(cell[2])), px(cell[0]).max(px(cell[2])));
        let (y0, y1) = (py(cell[1]).min(py(cell[3])), py(cell[1]).max(py(cell[3])));
        let clampu = |t: f64, n: usize| if t.is_finite() { t.clamp(0.0, n as f64) as usize } else { 0 };
        let (c0, c1, b0, b1) = (clampu(x0.floor(), w), clampu(x1.ceil(), w), clampu(y0.floor(), h), clampu(y1.ceil(), h));
        let (cw, ch) = (c1.saturating_sub(c0), b1.saturating_sub(b0));
        let n = cw.saturating_mul(ch);
        if n > 0 && raster.rgba.len() >= w.saturating_mul(h).saturating_mul(4) {
            // A coarser step for a large crop: a pixel is ink when any pixel it stands for is.
            let mut step = 1usize;
            while n / (step * step) > MAX_TRACE_PIXELS && step < 64 {
                step += 1;
            }
            let (sw, sh) = (cw.div_ceil(step), ch.div_ceil(step));
            let mut gray = vec![255u8; sw * sh];
            // Rows top down: the crop's top row is the picture's row `h - b1`.
            for (gy, row) in gray.chunks_mut(sw).enumerate() {
                for (gx, g) in row.iter_mut().enumerate() {
                    for dy in 0..step {
                        let r = h - b1 + gy * step + dy;
                        if r >= h - b0 {
                            break;
                        }
                        for dx in 0..step {
                            let c = c0 + gx * step + dx;
                            if c >= c1 {
                                break;
                            }
                            if let Some(p) = raster.rgba.get((r * w + c) * 4..(r * w + c) * 4 + 4) {
                                let grey = if p[3] < 128 {
                                    255
                                } else {
                                    ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u8
                                };
                                *g = (*g).min(grey);
                            }
                        }
                    }
                }
            }
            pixel = u.x.abs().max(v.y.abs()) * step as f64;
            // Ink: darker than the level that best parts the crop's paper from its strokes, never a
            // light tint.
            let threshold = cadaddy_geom::vectorize::otsu(&gray).clamp(INK_MIN, INK_MAX);
            let ink: Vec<bool> = gray.iter().map(|&g| g <= threshold).collect();
            // Crop pixels (`x` from its left column, `y` down from its top row) back to the sheet.
            let to = |x: f64, y: f64| o + u * (c0 as f64 + x * step as f64) + v * (b1 as f64 - y * step as f64);
            for vertical in [true, false] {
                for (across, from, to_) in ink_strokes(&ink, sw, sh, vertical) {
                    let (a, b) = if vertical { (to(across, from), to(across, to_)) } else { (to(from, across), to(to_, across)) };
                    if a.is_finite() && b.is_finite() && out.len() < MAX_SEGS {
                        out.push((a, b));
                    }
                }
            }
        }
    }
    (out, pixel)
}

/// The cell of the sheet the view titled at `at` (`h` high) holds, by the sheet's view titles
/// (`titles`; a view stands over its title): from where it parts from the view of the next title
/// left of it on its row to where it parts from the next one's right of it, from just under its
/// title up to the next title over it in that span; the drawing's extents `ext` where no title
/// bounds it. Two views part in the middle of the widest stretch between their titles nothing is
/// drawn in (`drawn`: what is drawn across a span, in bins); where all of it is drawn, at
/// [`TITLE_INSET`] title heights left of the right one's title (a title at its view's left).
fn title_cell(at: Vec2, h: f64, titles: &[Vec2], ext: &cadaddy_geom::Bounds2, drawn: &dyn Fn(f64, f64, f64, f64) -> Vec<bool>) -> Rect {
    let row = |p: &&Vec2| (p.y - at.y).abs() <= ROW_TITLES * h;
    let y0 = at.y - 2.0 * h;
    let top = |x0: f64, x1: f64| {
        titles.iter().filter(|p| p.y > at.y + ROW_TITLES * h && p.x >= x0 && p.x <= x1).map(|p| p.y - 2.0 * h).fold(ext.max.y, f64::min)
    };
    let part = |lo: f64, hi: f64, right_title: f64| {
        let (a, b) = (lo + h, hi - h);
        parting(a, b, &drawn(a, b, y0, top(lo, hi))).unwrap_or(right_title - TITLE_INSET * h)
    };
    let prev = titles.iter().filter(row).filter(|p| p.x < at.x - h).map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let next = titles.iter().filter(row).filter(|p| p.x > at.x + h).map(|p| p.x).fold(f64::INFINITY, f64::min);
    let x0 = if prev.is_finite() { part(prev, at.x, at.x) } else { ext.min.x };
    let x1 = if next.is_finite() { part(at.x, next, next) } else { ext.max.x };
    let y1 = top(x0, x1);
    [x0, y0, x1.max(x0), y1.max(at.y)]
}

/// Bins a span between two views' titles is looked at in, for where the views part.
const DIVIDE_BINS: usize = 256;

/// The middle of the widest run of empty bins in `filled` (the span `lo`–`hi`); `None` when
/// none is empty, or all of them are (nothing drawn tells nothing).
fn parting(lo: f64, hi: f64, filled: &[bool]) -> Option<f64> {
    let n = filled.len();
    if n == 0 || hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < n {
        if filled.get(i).copied().unwrap_or(true) {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && !filled.get(i).copied().unwrap_or(true) {
            i += 1;
        }
        if best.is_none_or(|(_, len)| i - start > len) {
            best = Some((start, i - start));
        }
    }
    let (start, len) = best.filter(|(_, len)| *len < n)?;
    Some(lo + (hi - lo) / n as f64 * (start as f64 + len as f64 / 2.0))
}

/// Which of `bins` bins across the box `r` (`[x0, y0, x1, y1]`) the picture `pic` puts ink in
/// (a pixel darker than mid grey); none where its pixels can't be read.
fn picture_ink(pic: &cadaddy_doc::Image, r: Rect, bins: usize) -> Vec<bool> {
    let mut out = vec![false; bins];
    let Some(raster) = cadaddy_render::images::get(&pic.path) else { return out };
    let (w, h) = (raster.width as usize, raster.height as usize);
    let Some((o, u, v)) = picture_frame(pic, w as f64, h as f64) else { return out };
    if raster.rgba.len() < w.saturating_mul(h).saturating_mul(4) || bins == 0 || r[2].partial_cmp(&r[0]) != Some(std::cmp::Ordering::Greater) {
        return out;
    }
    let (px, py) = (|x: f64| (x - o.x) / u.x, |y: f64| (y - o.y) / v.y);
    let clampu = |t: f64, n: usize| if t.is_finite() { t.clamp(0.0, n as f64) as usize } else { 0 };
    let (c0, c1) = (clampu(px(r[0]).min(px(r[2])).floor(), w), clampu(px(r[0]).max(px(r[2])).ceil(), w));
    let (b0, b1) = (clampu(py(r[1]).min(py(r[3])).floor(), h), clampu(py(r[1]).max(py(r[3])).ceil(), h));
    let n = c1.saturating_sub(c0).saturating_mul(b1.saturating_sub(b0));
    let mut step = 1usize;
    while n / (step * step) > MAX_TRACE_PIXELS && step < 64 {
        step += 1;
    }
    for c in (c0..c1).step_by(step) {
        // The bin of the column's middle on the sheet.
        let x = o.x + u.x * (c as f64 + 0.5);
        let k = ((x - r[0]) / (r[2] - r[0]) * bins as f64).floor();
        if !(k >= 0.0 && k < bins as f64) {
            continue;
        }
        let k = k as usize;
        if out.get(k).copied().unwrap_or(true) {
            continue;
        }
        let ink = (b0..b1).step_by(step).any(|b| {
            let row = h - 1 - b;
            raster
                .rgba
                .get((row * w + c) * 4..(row * w + c) * 4 + 4)
                .is_some_and(|p| p[3] >= 128 && (u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000 < 128)
        });
        if ink && let Some(v) = out.get_mut(k) {
            *v = true;
        }
    }
    out
}

/// `r` kept inside `c`.
fn clip(r: Rect, c: &Rect) -> Rect {
    [r[0].max(c[0]), r[1].max(c[1]), r[2].min(c[2]).max(r[0].max(c[0])), r[3].min(c[3]).max(r[1].max(c[1]))]
}

/// Lines in line with each other (at one height within `tol`) that meet or overlap, joined.
/// (Lines a little off one another, as a picture's strokes are: grouped by where they stand,
/// each next within `tol` of the one before, then joined along.)
fn joined(runs: &[Run], tol: f64) -> Vec<Run> {
    let mut v: Vec<Run> = runs.to_vec();
    v.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.lo.total_cmp(&b.lo)));
    let mut out: Vec<Run> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i + 1;
        while j < v.len() && v.get(j).zip(v.get(j - 1)).is_some_and(|(b, a)| b.at - a.at <= tol) {
            j += 1;
        }
        let mut group: Vec<Run> = v.get(i..j).unwrap_or_default().to_vec();
        group.sort_by(|a, b| a.lo.total_cmp(&b.lo));
        let mut cur: Option<(Run, f64)> = None;
        for r in group {
            cur = match cur {
                Some((mut c, len)) if r.lo <= c.hi + tol => {
                    // (where it stands: its longest piece's place)
                    if r.hi - r.lo > len {
                        c.at = r.at;
                    }
                    c.hi = c.hi.max(r.hi);
                    Some((c, len.max(r.hi - r.lo)))
                }
                Some((c, _)) => {
                    out.push(c);
                    Some((r, r.hi - r.lo))
                }
                None => Some((r, r.hi - r.lo)),
            };
        }
        out.extend(cur.map(|(c, _)| c));
        i = j;
    }
    out
}

/// A picture's strokes are darker than mid grey (a lighter tint is a fill: tinted glazing, a
/// material's shade), and anything this dark is ink (grey levels).
const INK_MIN: u8 = 64;
const INK_MAX: u8 = 128;
/// A stroke is at least this many pixels long.
const MIN_RUN_PX: usize = 12;
/// Gaps of this many pixels along a stroke are bridged.
const GAP_PX: usize = 2;
/// A stroke is at most this many pixels thick; a thicker band of ink (a filled area) gives its
/// two sides.
const MAX_STROKE_PX: usize = 12;
/// Strokes read off one picture crop, at most.
const MAX_STROKES: usize = 200_000;

/// The straight strokes of the ink `ink` (`w` × `h` pixels, rows top down) up (`vertical`) or
/// across: each its middle across it and its two ends along it, in pixels (`x` from the left
/// column, `y` down from the top row). A stroke is a run of ink along a column (a row) at least
/// [`MIN_RUN_PX`] long, gaps of [`GAP_PX`] bridged, with the runs beside it in the next columns
/// (rows) that overlap it most of their length: one stroke by their middle, or the band's two
/// sides when it is thicker than [`MAX_STROKE_PX`].
fn ink_strokes(ink: &[bool], w: usize, h: usize, vertical: bool) -> Vec<(f64, f64, f64)> {
    let (lines, along) = if vertical { (w, h) } else { (h, w) };
    let at = |line: usize, k: usize| -> bool {
        let i = if vertical { k * w + line } else { line * w + k };
        ink.get(i).copied().unwrap_or(false)
    };
    // Groups: first and last line, the band's ends along, the last line's run.
    struct Group {
        first: usize,
        last: usize,
        lo: usize,
        hi: usize,
        run: (usize, usize),
    }
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    let mut open: Vec<Group> = Vec::new();
    let close = |g: &Group, out: &mut Vec<(f64, f64, f64)>| {
        if out.len() >= MAX_STROKES {
            return;
        }
        let (lo, hi) = (g.lo as f64, g.hi as f64);
        if g.last + 1 - g.first <= MAX_STROKE_PX {
            out.push((0.5 * (g.first + g.last + 1) as f64, lo, hi));
        } else {
            out.push((g.first as f64 + 0.5, lo, hi));
            out.push((g.last as f64 + 0.5, lo, hi));
        }
    };
    for line in 0..lines {
        // The runs of ink along this line.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut k = 0;
        while k < along {
            if !at(line, k) {
                k += 1;
                continue;
            }
            let start = k;
            let mut end = k + 1;
            let mut gap = 0;
            k += 1;
            while k < along && gap <= GAP_PX {
                if at(line, k) {
                    end = k + 1;
                    gap = 0;
                } else {
                    gap += 1;
                }
                k += 1;
            }
            if end - start >= MIN_RUN_PX {
                runs.push((start, end));
            }
        }
        // Each run carries on the group of the line before it overlapping it most of its length.
        let mut next: Vec<Group> = Vec::new();
        let mut taken = vec![false; open.len()];
        for (s, e) in runs {
            let found = open.iter().enumerate().position(|(i, g)| {
                let ov = e.min(g.run.1).saturating_sub(s.max(g.run.0));
                !taken.get(i).copied().unwrap_or(true) && 5 * ov >= 4 * (e - s).min(g.run.1 - g.run.0)
            });
            match found {
                Some(i) => {
                    if let Some(t) = taken.get_mut(i) {
                        *t = true;
                    }
                    if let Some(g) = open.get(i) {
                        next.push(Group { first: g.first, last: line, lo: g.lo.min(s), hi: g.hi.max(e), run: (s, e) });
                    }
                }
                None => next.push(Group { first: line, last: line, lo: s, hi: e, run: (s, e) }),
            }
        }
        for (i, g) in open.iter().enumerate() {
            if !taken.get(i).copied().unwrap_or(true) {
                close(g, &mut out);
            }
        }
        open = next;
    }
    for g in &open {
        close(g, &mut out);
    }
    out
}

/// The linework of the view titled at `at` (`h` high, `width` long) in its cell `cell`: the
/// block nearest over the title, grown by the blocks within [`REGION_GAP`] title heights of it,
/// each block's middle in the cell; kept to the cell.
fn view_rect(blocks: &[Rect], at: Vec2, h: f64, width: f64, cell: &Rect) -> Option<Rect> {
    let usable = |b: &Rect| rect_holds(cell, Vec2::new(0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3])));
    let first = blocks
        .iter()
        .filter(|b| usable(b) && b[1] >= at.y - h && b[1] - at.y <= TITLE_REACH * h && b[0] <= at.x + width + 4.0 * h && b[2] >= at.x - 4.0 * h)
        .min_by(|a, b| (a[1] - at.y).total_cmp(&(b[1] - at.y)))
        .copied()?;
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
    Some(clip(r, cell))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new("elev.windows", "Windows", run_windows).params(
        "{path?: a PDF (else the open drawing), page?: its page (default 1), images?: bool (default true: its pictures read too, a view drawn as a picture read off its traced lines), sheet?: the sheet's name for the report, types?: [{mark, width_in?, height_in?, sill_ft? (a box at another sill is not taken)}] (default: the building spec's window schedule rows), apply?: bool (into the spec's trades.elevation_windows, which model.build places the scheduled types no plan places by), trace?: bool (each view's cell, region, level lines, scale, floor, ends, tags and boxes)} → {windows: [{mark, facade, sheet, view, from_ft, to_ft (along the facade from its left end as seen from outside), facade_ft, sill_ft, head_ft (over the floor line), scale}], why: [a view that gave none, and why], trace?, applied}",
    )]
}

/// `elev.windows`: the windows an exterior elevation sheet draws by the tags of the scheduled
/// window types ([`read`]).
fn run_windows(s: &mut Session, p: &Value) -> Result<Value> {
    let spec = super::bspec::current(s, "elev.windows").ok().map(|(sp, _)| sp);
    let types: Vec<TypeSize> = match p.get("types").and_then(Value::as_array) {
        Some(a) => a
            .iter()
            .take(MAX_TAGS)
            .filter_map(|t| {
                Some(TypeSize {
                    mark: t.get("mark").and_then(Value::as_str)?.trim().to_string(),
                    width_in: t.get("width_in").and_then(Value::as_f64),
                    height_in: t.get("height_in").and_then(Value::as_f64),
                    sill_ft: t.get("sill_ft").and_then(Value::as_f64),
                })
            })
            .collect(),
        None => spec
            .iter()
            .flat_map(|sp| sp.schedule.rows.iter())
            .filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window && !r.mark.trim().is_empty())
            .take(MAX_TAGS)
            .map(|r| TypeSize { mark: r.mark.trim().to_string(), width_in: r.width_in, height_in: r.height_in, sill_ft: r.sill_ft })
            .collect(),
    };
    let sheet = str_param(p, "sheet").unwrap_or("").chars().take(60).collect::<String>();
    let want_trace = bool_or(p, "trace", false);
    let mut trace: Vec<Value> = Vec::new();
    let (windows, why) = match str_param(p, "path") {
        Some(path) => {
            let read_pdf = super::file::io().and_then(|h| h.read_pdf).ok_or_else(|| bad("elev.windows", "no PDF reader in this build"))?;
            let bytes = crate::readfile::read(path).map_err(|e| bad("elev.windows", format!("{path}: {e}")))?;
            let page = p.get("page").and_then(Value::as_u64).unwrap_or(1).max(1);
            let (d, _) = read_pdf(&bytes, &json!({"page": page, "text": true, "images": bool_or(p, "images", true)}))
                .map_err(|e| bad("elev.windows", format!("{path} page {page}: {e}")))?;
            read_traced(&d, &sheet, &types, want_trace.then_some(&mut trace))
        }
        None => read_traced(s.doc()?, &sheet, &types, want_trace.then_some(&mut trace)),
    };
    let apply = bool_or(p, "apply", false);
    if apply && let Some(mut sp) = spec {
        let mut trades = if sp.trades.is_object() { sp.trades.clone() } else { json!({}) };
        trades[KEY] = serde_json::to_value(&windows).unwrap_or(Value::Null);
        sp.trades = trades;
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    let mut out = json!({"windows": windows, "why": why, "applied": apply});
    if want_trace {
        out["trace"] = json!(trace);
    }
    Ok(out)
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
        // (boxes of its size holding the tag alike: the one centred nearest it)
        (Some(k), Some(w), h) => boxes
            .iter()
            .filter(|b| near(b) && size_fits((b[2] - b[0]) / k, w) && h.is_none_or(|h| size_fits((b[3] - b[1]) / k, h)))
            .min_by(|a, b| {
                let centre = |r: &Rect| Vec2::new(0.5 * (r[0] + r[2]), 0.5 * (r[1] + r[3])).dist(m);
                rect_dist(a, m).total_cmp(&rect_dist(b, m)).then(centre(a).total_cmp(&centre(b)))
            })
            .map(|b| (*b, None)),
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
            TypeSize { mark: "1".into(), width_in: Some(48.0), height_in: Some(44.0), sill_ft: None },
            TypeSize { mark: "4".into(), width_in: Some(192.0), height_in: Some(48.0), sill_ft: None },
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
        let wide = vec![TypeSize { mark: "4".into(), width_in: Some(240.0), height_in: Some(48.0), sill_ft: None }];
        let (w, _) = read(&north_elevation("NORTH ELEVATION", true), "QA-201", &wide);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(facade_of_title("SOUTH ELEVATION"), Some(Side::South));
        assert_eq!(facade_of_title("EAST"), None);
    }

    /// Q6929: a type the schedule gives a sill is read only where the elevation draws it
    /// at that sill (within a foot): a box of its size at another height is another thing.
    #[test]
    fn a_scheduled_sill_keeps_boxes_at_other_heights_out() {
        let d = north_elevation("FRONT ELEVATION - NORTH", true);
        let at = |sill: f64| {
            let t = vec![TypeSize { mark: "4".into(), width_in: Some(192.0), height_in: Some(48.0), sill_ft: Some(sill) }];
            read(&d, "QA-201", &t)
        };
        let (w, why) = at(8.0);
        assert_eq!(summary(&w), vec![("4".into(), Some(Side::North), 20.0, 36.0, 8.0, 12.0, 40.0)], "{why:?}");
        let (w, why) = at(8.75);
        assert_eq!(w.len(), 1, "within a foot: {why:?}");
        let (w, why) = at(3.0);
        assert!(w.is_empty(), "{w:?}");
        assert!(why.iter().any(|y| y.contains("scheduled 3.0 ft")), "{why:?}");
    }

    /// Pixels per sheet unit of the test pictures.
    const PX: f64 = 100.0;

    /// Two elevations side by side in one row (the second `dx` feet right of the first), each
    /// [`north_elevation`] titled `a` and `b`.
    fn two_elevations(a: &str, b: &str, dx: f64) -> Drawing {
        let mut d = north_elevation(a, true);
        let moved = |v: Vec3| Vec3::new(v.x + dx * K, v.y, v.z);
        for e in north_elevation(b, true).model.iter() {
            let kind = match &e.kind {
                EntityKind::Line(l) => EntityKind::Line(Line { a: moved(l.a), b: moved(l.b) }),
                EntityKind::Text(t) => EntityKind::Text(Text { insert: moved(t.insert), ..t.clone() }),
                EntityKind::LwPolyline(p) => {
                    let mut p = p.clone();
                    for v in &mut p.vertices {
                        v.p = Vec2::new(v.p.x + dx * K, v.p.y);
                    }
                    EntityKind::LwPolyline(p)
                }
                k => k.clone(),
            };
            push(&mut d, kind);
        }
        d
    }

    /// `d` with its lines drawn into a picture instead (3 px strokes, [`PX`] pixels a sheet unit,
    /// registered under `path`) placed where they were, its lettering and tags kept as vectors:
    /// an elevation printed as a picture under its vector lettering.
    fn as_picture(d: &Drawing, path: &str) -> Drawing {
        let mut out = Drawing::new_imperial();
        let mut lines = Vec::new();
        for e in d.model.iter() {
            match &e.kind {
                EntityKind::Line(l) => lines.push((l.a.xy(), l.b.xy())),
                k => push(&mut out, k.clone()),
            }
        }
        let b = cadaddy_geom::Bounds2::from_points(lines.iter().flat_map(|(a, b)| [*a, *b]));
        let (x0, y0) = (b.min.x - 1.0, b.min.y - 1.0);
        let (w, h) = (((b.width() + 2.0) * PX).ceil() as usize, ((b.height() + 2.0) * PX).ceil() as usize);
        let mut rgba = vec![255u8; w * h * 4];
        for (a, b) in &lines {
            let n = (a.dist(*b) * PX).ceil().max(1.0) as usize;
            for i in 0..=n {
                let p = *a + (*b - *a) * (i as f64 / n as f64);
                let (cx, cy) = ((p.x - x0) * PX, (p.y - y0) * PX);
                for (ox, oy) in (-1i32..=1).flat_map(|ox| (-1i32..=1).map(move |oy| (ox, oy))) {
                    let (px, py) = ((cx.round() as i64 + i64::from(ox)), (cy.round() as i64 + i64::from(oy)));
                    if px < 0 || py < 0 || px >= w as i64 || py >= h as i64 {
                        continue;
                    }
                    let row = h - 1 - py as usize;
                    let at = (row * w + px as usize) * 4;
                    rgba[at..at + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
        let raster = cadaddy_render::images::Raster::new(w as u32, h as u32, rgba).expect("pixels");
        cadaddy_render::images::insert(path, raster);
        let img = cadaddy_doc::Image {
            insert: Vec3::new(x0, y0, 0.0),
            u: Vec3::new(1.0 / PX, 0.0, 0.0),
            v: Vec3::new(0.0, 1.0 / PX, 0.0),
            size: Vec2::new(w as f64, h as f64),
            path: path.into(),
            name: "elevations".into(),
            clip: Vec::new(),
            clipping: false,
            display: 3,
            brightness: 50,
            contrast: 50,
            fade: 0,
            pixel_size: Vec2::new(1.0, 1.0),
            resolution_units: 0,
        };
        push(&mut out, EntityKind::Image(Box::new(img)));
        out
    }

    /// The windows read, each to the nearest quarter foot (a traced picture's lines stand a
    /// pixel or so off the drawn ones).
    fn rounded(w: &[ElevWindow]) -> Vec<(String, Option<Side>, [i64; 5])> {
        let q = |v: f64| (v * 4.0).round() as i64;
        let mut v: Vec<_> =
            w.iter().map(|w| (w.mark.clone(), w.facade, [q(w.from_ft), q(w.to_ft), q(w.sill_ft), q(w.head_ft), q(w.facade_ft)])).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0).then(format!("{:?}", a.1).cmp(&format!("{:?}", b.1))));
        v
    }

    /// Q6929: two exterior elevations in one row of a sheet each read in its own
    /// cell (the second's linework is not the first's), as drawn: the same windows on each.
    #[test]
    fn two_elevations_in_a_row_are_each_read_in_their_own_cell() {
        let d = two_elevations("FRONT ELEVATION- NORTH", "REAR ELEVATION- SOUTH", 70.0);
        let (w, why) = read(&d, "QA-201", &types());
        let one = |side| {
            vec![
                ("1".to_string(), Some(side), [26 * 4, 30 * 4, 3 * 4, 27, 40 * 4]),
                ("4".to_string(), Some(side), [20 * 4, 36 * 4, 8 * 4, 12 * 4, 40 * 4]),
            ]
        };
        let mut want = one(Side::North);
        want.extend(one(Side::South));
        want.sort_by(|a, b| a.0.cmp(&b.0).then(format!("{:?}", a.1).cmp(&format!("{:?}", b.1))));
        assert_eq!(rounded(&w), want, "{why:?}");
    }

    /// Q6929: elevations printed as one picture under their vector lettering and tags
    /// (an approved set's pages): no line of the views is a vector, so the building's ends, its
    /// floor and its windows come off the picture's traced lines in each view's cell, and the
    /// same windows are read as off the drawn lines. Without the picture there is nothing to read.
    #[test]
    fn elevations_printed_as_a_picture_are_read_off_its_traced_lines() {
        let drawn = two_elevations("FRONT ELEVATION- NORTH", "REAR ELEVATION- SOUTH", 70.0);
        let (want, _) = read(&drawn, "QA-201", &types());
        assert_eq!(want.len(), 4, "{want:?}");
        let path = "q6929-test://elevations.png";
        let d = as_picture(&drawn, path);
        assert!(d.model.iter().all(|e| !matches!(e.kind, EntityKind::Line(_))));
        let mut trace = Vec::new();
        let (w, why) = read_traced(&d, "QA-201", &types(), Some(&mut trace));
        assert_eq!(rounded(&w), rounded(&want), "{why:?} {trace:?}");
        // The lettering alone (the page read without its pictures) reads no window.
        let mut bare = d.clone();
        let pictures: Vec<Handle> = bare.model.iter().filter(|e| matches!(e.kind, EntityKind::Image(_))).map(|e| e.handle).collect();
        for h in pictures {
            bare.model.remove(h);
        }
        let (w, why) = read(&bare, "QA-201", &types());
        assert!(w.is_empty(), "{w:?}");
        assert!(!why.is_empty(), "{why:?}");
        cadaddy_render::images::forget(path);
        // The band window's head drawn as no line of its own (its glazing meets the band over
        // it): its sill and its two jambs ending level still make its box.
        // And its right jamb no line of its own either (it meets a pier): its sill and its left
        // jamb make the box.
        let mut headless = drawn.clone();
        let is_head = |l: &Line| (l.a.y - 12.0 * K).abs() < 1e-9 && (l.b.y - 12.0 * K).abs() < 1e-9;
        let is_right_jamb = |l: &Line| {
            [l.a.x, l.b.x].iter().all(|x| (x - 46.0 * K).abs() < 1e-9 || (x - (46.0 + 70.0) * K).abs() < 1e-9)
                && (l.a.y.min(l.b.y) - 8.0 * K).abs() < 1e-9
                && (l.a.y.max(l.b.y) - 12.0 * K).abs() < 1e-9
        };
        let head: Vec<Handle> =
            headless.model.iter().filter(|e| matches!(&e.kind, EntityKind::Line(l) if is_head(l) || is_right_jamb(l))).map(|e| e.handle).collect();
        assert_eq!(head.len(), 4, "the band window's head and right jamb, in each view");
        for h in head {
            headless.model.remove(h);
        }
        let d = as_picture(&headless, path);
        let (w, why) = read(&d, "QA-201", &types());
        assert_eq!(rounded(&w), rounded(&want), "{why:?}");
        cadaddy_render::images::forget(path);
    }
}
