//! Ductwork reader: detects duct runs, fittings, terminals and equipment from mechanical
//! plan sheets (DXF) and produces a network graph scored against the truth.
//!
//! Duct runs on mechanical sheets are drawn as double parallel lines on the `DUCT` layer
//! (the two sides of the duct), with optional centrelines on `CENTRE`.  Fittings are arcs
//! on `DUCT` (elbows) or tapered pairs (transitions).  Terminals live on `DEVICE`, equipment
//! on `EQUIP`, and size/height tags on `TEXT` with optional leader lines.
//!
//! The reader takes an aligned sheet (from [`crate::sheet_reader`]) and returns
//! [`DuctNetwork`], which can be scored against the truth via [`crate::score::score_runs`].

use crate::score::{self, FoundRun};
use crate::truth::{Sheet, Truth};
use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use std::collections::BTreeMap;

// ---- Limits ----------------------------------------------------------------

/// Maximum segments to process from a single drawing (hostile-input cap).
const MAX_SEGS: usize = 100_000;
/// Maximum duct pairs to consider.
const MAX_PAIRS: usize = 20_000;
/// Maximum runs after chaining.
const MAX_RUNS: usize = 5_000;
/// Duct half-width range in model inches (the distance from centreline to one wall line).
/// Smallest: 4" duct ⇒ 2" half; largest: 60" ⇒ 30".  Scaled by the sheet.
const MIN_HALF_IN: f64 = 1.5;
const MAX_HALF_IN: f64 = 35.0;
/// Alignment tolerance: how far a found centreline may differ from a truth run, in feet.
const MATCH_TOL_FT: f64 = 1.5;

// ---- Public types ----------------------------------------------------------

/// A detected duct segment (the centreline of a parallel-line pair or a centreline entity).
#[derive(Clone, Debug)]
pub struct DetectedSegment {
    /// Centreline endpoints in model inches.
    pub a: Vec2,
    pub b: Vec2,
    /// Half-width in model inches (half the gap between the two wall lines).
    pub half_w: f64,
    /// `rect` or `round`.
    pub shape: String,
    /// Confidence 0–1.
    pub confidence: f64,
}

/// A detected fitting at a node.
#[derive(Clone, Debug)]
pub struct DetectedFitting {
    /// `elbow`, `tee`, `transition`, `reducer`, `cap`, `turn`.
    pub kind: String,
    pub at: Vec2,
    pub confidence: f64,
}

/// A detected terminal device.
#[derive(Clone, Debug, Default)]
pub struct DetectedTerminal {
    /// `supply_diffuser`, `return_grille`, `exhaust_grille`.
    pub kind: String,
    pub at: Vec2,
    pub confidence: f64,
    /// Its plan tag's type mark (`SD-4`, the air device schedule's row), empty when its tag has
    /// none.
    pub mark: String,
    /// Its plan tag's (neck) size, inches: `[w, h]`, or `[d, 0]` round.
    pub size_in: Option<[f64; 2]>,
    /// Its plan tag's airflow, CFM.
    pub cfm: Option<f64>,
    /// Its outline is drawn dashed: above the ceiling or concealed (in a chase, behind a wall).
    pub concealed: bool,
    /// Why it is where it is when no outline of it is drawn (its tag at a duct's open end: the
    /// device on the duct's end, sized from the tag). Empty: drawn.
    pub basis: String,
}

/// An air device tag (the `MARK / size / CFM` label form) that names no drawn object: no box of
/// its own beside it or at its leader's end, no open duct end by it. Reported, never dropped.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnbuiltAirTag {
    /// Its type mark (`WG7`).
    pub mark: String,
    /// Where its lettering stands (its mark's place).
    pub at: Vec2,
    pub size_in: Option<[f64; 2]>,
    pub cfm: Option<f64>,
}

/// What an air device's plan tag says: its type mark, size and airflow. The tag is the mark
/// with the lines stacked on it (`SD-4` over `10"x6"` over `260`, as a mechanical legend shows
/// the type, size and CFM), or one line (`SD-4 10x6 260 CFM`). A bare number is an airflow
/// only in a stack under (or over) a mark.
pub fn tag_block(texts: &[(String, Vec2, String, f64)], i: usize) -> (String, Option<[f64; 2]>, Option<f64>) {
    let (mark, size, cfm, _) = tag_block_lines(texts, i);
    (mark, size, cfm)
}

/// [`tag_block`], with the lines of `texts` the tag is made of (`i` first).
fn tag_block_lines(texts: &[(String, Vec2, String, f64)], i: usize) -> (String, Option<[f64; 2]>, Option<f64>, Vec<usize>) {
    let Some((t0, at0, _, h0)) = texts.get(i) else { return (String::new(), None, None, Vec::new()) };
    let mut lines = vec![i];
    let h = if h0.is_finite() && *h0 > 0.0 { *h0 } else { 1.0 };
    let mut mark = t0.split_whitespace().find(|w| is_terminal_tag(w) && !w.to_ascii_uppercase().contains("CFM")).unwrap_or("").to_ascii_uppercase();
    let mut size = parse_size(t0);
    let mut cfm = cfm_value(t0);
    // The lines stacked on it, nearest first: as tall as it, in line with it, a line or two
    // above or below; a line that is another air device's mark starts another tag.
    let mut stack: Vec<(f64, &str, usize)> = texts
        .iter()
        .enumerate()
        .filter(|(j, (t, at, _, th))| {
            *j != i && (at.x - at0.x).abs() <= 3.0 * h && (at.y - at0.y).abs() <= 3.6 * h && (at.y - at0.y).abs() >= 0.5 * h && t.len() <= 24 && {
                let r = th / h;
                (0.6..=1.6).contains(&r)
            }
        })
        .map(|(j, (t, at, ..))| ((at.y - at0.y).abs(), t.as_str(), j))
        .collect();
    stack.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, t, j) in stack.into_iter().take(4) {
        let other_mark = t.split_whitespace().any(|w| is_terminal_tag(w) && !w.to_ascii_uppercase().contains("CFM"));
        if other_mark {
            if mark.is_empty() {
                mark = t.split_whitespace().find(|w| is_terminal_tag(w)).unwrap_or("").to_ascii_uppercase();
                lines.push(j);
                continue;
            }
            break;
        }
        if size.is_none() {
            size = parse_size(t);
            if size.is_some() {
                lines.push(j);
                continue;
            }
        }
        if cfm.is_none() {
            cfm = cfm_value(t).or_else(|| (!mark.is_empty()).then(|| bare_airflow(t)).flatten());
            if cfm.is_some() {
                lines.push(j);
            }
        }
    }
    (mark, size, cfm, lines)
}

/// An airflow in a text: `150 CFM`, `CFM: 150`, `1,480CFM`.
pub fn cfm_value(t: &str) -> Option<f64> {
    let up = t.to_ascii_uppercase();
    let at = up.find("CFM")?;
    let before: String = up.get(..at).unwrap_or("").trim_end().chars().rev().take_while(|c| c.is_ascii_digit() || *c == ',').collect();
    let before: String = before.chars().rev().filter(|c| *c != ',').collect();
    let after: String = up.get(at + 3..).unwrap_or("").trim_start_matches([':', '=', ' ']).chars().take_while(char::is_ascii_digit).collect();
    let n: f64 = if before.is_empty() { after.parse().ok()? } else { before.parse().ok()? };
    (n.is_finite() && (10.0..=100_000.0).contains(&n)).then_some(n)
}

/// A line that is only a whole number of an air device's airflow (`260`, `1,480`).
fn bare_airflow(t: &str) -> Option<f64> {
    let t = t.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == ',') || t.starts_with('0') {
        return None;
    }
    let n: f64 = t.replace(',', "").parse().ok()?;
    (10.0..=20_000.0).contains(&n).then_some(n)
}

/// A detected equipment box.
#[derive(Clone, Debug)]
pub struct DetectedEquipment {
    /// `ahu`, `vav`.
    pub kind: String,
    pub tag: String,
    pub min: Vec2,
    pub max: Vec2,
    pub confidence: f64,
}

/// A size tag found on the sheet.
#[derive(Clone, Debug)]
pub struct DetectedTag {
    pub text: String,
    /// Where the tag text sits, model inches.
    pub at: Vec2,
    /// The size parsed from the text.
    pub size_in: Option<[f64; 2]>,
    /// System abbreviation found in the tag, if any.
    pub system: Option<String>,
    /// Whether a leader line connects it to a run.
    pub has_leader: bool,
}

/// A legend entry read from the sheet.
#[derive(Clone, Debug)]
pub struct DetectedLegend {
    pub symbol: String,
    pub text: String,
}

/// A chained duct run (multiple segments joined end to end).
#[derive(Clone, Debug)]
pub struct DuctRun {
    /// Centreline vertices in model inches.
    pub points: Vec<Vec2>,
    /// Width (across run) in inches, derived from parallel-pair gap.
    pub width_in: f64,
    /// Depth in inches (for rectangular; 0 for round).
    pub depth_in: f64,
    /// `rect` or `round`.
    pub shape: String,
    /// The system code (`SA`, `RA`, `EA`, `OA`), if determined.
    pub system: Option<String>,
    /// Bottom height in feet above finished floor, if a height tag was found.
    pub bottom_ft: Option<f64>,
    /// Confidence 0–1.
    pub confidence: f64,
    /// The sheet this run was read from (set during multi-sheet reading).
    pub source_sheet: Option<String>,
    /// True when a size/height/system tag was attached to this run by `attach_tags`.
    pub has_tag: bool,
    /// `"tag"`, `"default"`, `"estimated-route"` — where the height came from.
    pub height_source: String,
    /// Where an untagged run's size came from when the reader settled it (a branch read off its
    /// two drawn lines: their measured width, or the air device it ends at); empty otherwise
    /// (a tag's, or the default).
    pub size_basis: String,
    /// What it is by the documents: drawn (its two sides read off the plan) or inferred (a
    /// runout laid from a trunk to an air device by its tag's neck size, [`add_runouts`]).
    pub made: cadaddy_walk3d::Made,
    /// Why an inferred run is in the network (the rule); empty for a drawn one.
    pub basis: String,
    /// A runout to an air device ([`add_runouts`]): its last point is the device.
    pub runout: bool,
}

/// The full duct network read from a single mechanical sheet.
#[derive(Clone, Debug, Default)]
pub struct DuctNetwork {
    pub runs: Vec<DuctRun>,
    pub fittings: Vec<DetectedFitting>,
    pub terminals: Vec<DetectedTerminal>,
    pub equipment: Vec<DetectedEquipment>,
    /// The controls a unit's tag labels (a space sensor `S` with `RTU-1` printed by it): each
    /// at its control mark, of the kind its mark names (`equipment.control_kinds`), its `tag`
    /// the mark and `serves` the unit's tag. Never a unit (Q6897).
    pub controls: Vec<DetectedControl>,
    pub tags: Vec<DetectedTag>,
    pub legend: Vec<DetectedLegend>,
    pub abbreviations: BTreeMap<String, String>,
    /// The air device tags that name no drawn object (no device built for them).
    pub unbuilt_tags: Vec<UnbuiltAirTag>,
}

/// A control (a thermostat, a space sensor) a unit's tag labels on a plan: the unit it serves
/// is named, it is not built.
#[derive(Clone, Debug, PartialEq)]
pub struct DetectedControl {
    /// `thermostat`, `space_sensor`, `humidistat`, `co2_sensor` (`equipment.control_kinds`).
    pub kind: String,
    /// The control's own mark as printed (`S`, `T`).
    pub mark: String,
    /// The tag of the unit it serves (`RTU-1`).
    pub serves: String,
    /// Where its mark is printed.
    pub at: Vec2,
}

impl DuctNetwork {
    /// Convert runs to [`FoundRun`]s in building feet for scoring, given the sheet's alignment.
    pub fn to_found_runs(&self, sh: &Sheet) -> Vec<FoundRun> {
        let mut out = Vec::new();
        for run in &self.runs {
            let sys = run.system.clone().unwrap_or_default();
            let windows = run.points.windows(2);
            for w in windows {
                let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
                let af = score::building_from_model(sh, [a.x, a.y]);
                let bf = score::building_from_model(sh, [b.x, b.y]);
                let size = if run.shape == "rect" { [run.width_in, run.depth_in] } else { [run.width_in, 0.0] };
                out.push(FoundRun {
                    level: sh.level.clone().unwrap_or_default(),
                    kind: "duct".into(),
                    system: sys.clone(),
                    shape: run.shape.clone(),
                    size_in: size,
                    from_ft: af,
                    to_ft: bf,
                    bottom_ft: run.bottom_ft,
                    ..Default::default()
                });
            }
        }
        out
    }
}

// ---- Geometry helpers ------------------------------------------------------

/// A straight segment from a line or polyline.
#[derive(Clone, Debug)]
struct LineSeg {
    a: Vec2,
    b: Vec2,
    layer: String,
    /// Drawn in a screened (grey) pen: the background a trade's plan is printed over.
    screened: bool,
}

/// Extract all straight segments from the model space of a drawing.
fn line_segments(d: &Drawing) -> Vec<LineSeg> {
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_SEGS * 2) {
        let screened = crate::sheet_reader::screened(d, e);
        match &e.kind {
            EntityKind::Line(l) => {
                let (a, b) = (l.a.xy(), l.b.xy());
                if a.is_finite() && b.is_finite() && a.dist(b) > 1e-9 {
                    out.push(LineSeg { a, b, layer: e.common.layer.to_string(), screened });
                }
            }
            EntityKind::LwPolyline(p) => {
                let verts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
                let n = verts.len();
                let m = if p.closed { n } else { n.saturating_sub(1) };
                for i in 0..m {
                    let (Some(a), Some(b)) = (verts.get(i), verts.get((i + 1) % n.max(1))) else {
                        continue;
                    };
                    if a.is_finite() && b.is_finite() && a.dist(*b) > 1e-9 {
                        out.push(LineSeg { a: *a, b: *b, layer: e.common.layer.to_string(), screened });
                    }
                }
            }
            _ => {}
        }
        if out.len() >= MAX_SEGS {
            break;
        }
    }
    out
}

/// Extract arcs from model space.
fn arcs(d: &Drawing) -> Vec<(Vec2, f64, f64, f64, String)> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        match &e.kind {
            EntityKind::Arc(a) if a.center.xy().is_finite() && a.radius.is_finite() && a.radius > 0.0 => {
                out.push((a.center.xy(), a.radius, a.start, a.end, e.common.layer.to_string()));
            }
            EntityKind::Circle(c) if c.center.xy().is_finite() && c.radius.is_finite() && c.radius > 0.0 => {
                out.push((c.center.xy(), c.radius, 0.0, 360.0, e.common.layer.to_string()));
            }
            _ => {}
        }
    }
    out
}

/// Extract text entities: (text, position, layer, height).  Words the PDF import's stroke OCR
/// read without hidden text to confirm them are left out: two ticks beside a stroke read as
/// `8"`, and a size or height tag is what makes a pair of lines a duct.
fn text_entities(d: &Drawing) -> Vec<(String, Vec2, String, f64)> {
    pen_texts(d, false)
}

/// The most attribute letterings [`pen_texts`] takes from block references (hostile drawings).
const MAX_ATTRIB_TEXTS: usize = 50_000;

/// [`text_entities`], without the words of a screened background when `bg` (a print's room
/// names and furniture labels under a trade's plan: [`screened_background`]). A print's hidden
/// text (its searchable words, never painted) has no pen: it stays.
///
/// The visible attribute lettering of the model's block references is printed lettering too:
/// a PDF import folds a symbol drawn again and again into a block (`PDF-SYM-n`) and keeps the
/// tag printed beside each one (`RG-7`, `SD-5`) as that reference's attribute, not as text.
/// An attribute is in its own layer and colour where it has them, else in its reference's.
fn pen_texts(d: &Drawing, bg: bool) -> Vec<(String, Vec2, String, f64)> {
    pen_texts_owned(d, bg).into_iter().map(|(t, at, layer, h, _)| (t, at, layer, h)).collect()
}

/// [`pen_texts`], each with the block reference whose attribute it is (none for text): the
/// import keeps a symbol's tag with that symbol, so an attribute tags its own symbol only.
fn pen_texts_owned(d: &Drawing, bg: bool) -> Vec<(String, Vec2, String, f64, Option<cadaddy_doc::Handle>)> {
    let mut out = Vec::new();
    let mut attribs = 0usize;
    for e in d.model.iter() {
        if let EntityKind::Insert(ins) = &e.kind {
            for a in ins.attribs.iter().filter(|a| !a.invisible) {
                if attribs >= MAX_ATTRIB_TEXTS {
                    break;
                }
                let t = &a.text;
                let layer = a.props.layer.as_deref().unwrap_or(&e.common.layer);
                let color = a.props.color.unwrap_or(e.common.color);
                if (bg && crate::sheet_reader::screened_pen(d, layer, color)) || cadaddy_io::pdf_read::is_ocr_style(&t.style) {
                    continue;
                }
                let at = t.align_pt.unwrap_or(t.insert).xy();
                if at.is_finite() && !t.value.trim().is_empty() {
                    attribs += 1;
                    out.push((t.value.clone(), at, layer.to_string(), t.height, Some(e.handle)));
                }
            }
            continue;
        }
        if bg && !e.common.layer.eq_ignore_ascii_case(cadaddy_io::pdf_read::HIDDEN_TEXT_LAYER) && crate::sheet_reader::screened(d, e) {
            continue;
        }
        if let EntityKind::Text(t) = &e.kind {
            if cadaddy_io::pdf_read::is_ocr_style(&t.style) {
                continue;
            }
            let at = t.align_pt.unwrap_or(t.insert).xy();
            if at.is_finite() && !t.value.trim().is_empty() {
                out.push((t.value.clone(), at, e.common.layer.to_string(), t.height, None));
            }
        }
    }
    out
}

/// The most pieces [`screened_background`] looks at.
const MAX_BACKGROUND_LOOK: usize = 200_000;

/// Whether a drawing of any layer (a print) draws its work in the drawing pens over a screened
/// (grey) background: both kinds of linework are on it, in some number. A print drawn all in one
/// pen (black, or all grey) has no background to leave out.
fn screened_background(d: &Drawing) -> bool {
    const SOME: usize = 20;
    let (mut grey, mut pen) = (0usize, 0usize);
    for e in d.model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))).take(MAX_BACKGROUND_LOOK) {
        if crate::sheet_reader::screened(d, e) {
            grey += 1;
        } else {
            pen += 1;
        }
        if grey >= SOME && pen >= SOME {
            return true;
        }
    }
    false
}

/// Extract rectangles from closed 4-vertex polylines.
fn rectangles(d: &Drawing, layer_filter: &str) -> Vec<(Vec2, Vec2, String)> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if !e.common.layer.eq_ignore_ascii_case(layer_filter) {
            continue;
        }
        if let EntityKind::LwPolyline(p) = &e.kind
            && p.closed
            && p.vertices.len() == 4
        {
            let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
            if pts.iter().all(|p| p.is_finite()) {
                let min = Vec2::new(pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min));
                let max =
                    Vec2::new(pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max), pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max));
                out.push((min, max, e.common.layer.to_string()));
            }
        }
    }
    out
}

/// Extract rectangles from closed 4-vertex polylines on any layer.
#[allow(dead_code)]
fn rectangles_all(d: &Drawing) -> Vec<(Vec2, Vec2, String)> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if let EntityKind::LwPolyline(p) = &e.kind
            && p.closed
            && p.vertices.len() == 4
        {
            let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
            if pts.iter().all(|p| p.is_finite()) {
                let min = Vec2::new(pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min));
                let max =
                    Vec2::new(pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max), pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max));
                out.push((min, max, e.common.layer.to_string()));
            }
        }
    }
    out
}

/// Extract rectangles from closed 4-vertex polylines, keeping only those on layers where
/// `pred(layer_name)` returns true.
fn rectangles_filtered(d: &Drawing, pred: &dyn Fn(&cadaddy_doc::Entity) -> bool) -> Vec<(Vec2, Vec2, String)> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if !pred(e) {
            continue;
        }
        if let EntityKind::LwPolyline(p) = &e.kind
            && p.closed
            && p.vertices.len() == 4
        {
            let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
            if pts.iter().all(|p| p.is_finite()) {
                let min = Vec2::new(pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min));
                let max =
                    Vec2::new(pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max), pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max));
                out.push((min, max, e.common.layer.to_string()));
            }
        }
    }
    out
}

fn minmax(a: f64, b: f64) -> (f64, f64) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Distance from point p to line segment a-b.
fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 1e-18 { ((p - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t)
}

// ---- Parallel pair detection -----------------------------------------------

/// A parallel pair of line segments representing the two walls of a duct.
#[derive(Clone, Debug)]
struct DuctPair {
    /// Centreline endpoints.
    c0: Vec2,
    c1: Vec2,
    /// Half-width (distance from centreline to each wall).
    half_w: f64,
}

/// Find parallel line pairs that represent duct walls.
/// When `all_layers` is false, only DUCT-layer segments are used (the original behaviour).
/// When true, segments on any layer are considered, with auto-scaled thresholds.
/// When `pdf_filter` is true and `all_layers` is true, only PDF-BLACK-* layers are used
/// (filtering out gray architecture background from PDF imports).
/// `bg`: the print draws its work over a screened background, whose lines (the architecture's
/// wall faces) are no duct sides. `outlines`: the units' boxes, whose sides are no duct sides.
fn duct_pairs(segs: &[LineSeg], all_layers: bool, scale: f64, pdf_filter: bool, bg: bool, outlines: &[(Vec2, Vec2)]) -> Vec<DuctPair> {
    use std::f64::consts::PI;

    let duct_segs: Vec<&LineSeg> = if all_layers && pdf_filter {
        segs.iter().filter(|s| is_pdf_mep_line(&s.layer)).collect()
    } else if all_layers {
        // Content-mode imports (no PDF-BLACK layers): exclude decoration layers that produce
        // false-positive parallel pairs (fills, lettering, title-block borders), and the
        // screened background's wall faces.
        segs.iter().filter(|s| !(is_content_exclude(&s.layer) || (bg && s.screened) || on_outline(s, outlines))).collect()
    } else {
        segs.iter().filter(|s| s.layer.eq_ignore_ascii_case("DUCT")).collect()
    };
    if duct_segs.is_empty() {
        return Vec::new();
    }

    // Half-width limits in model units. For paper-scale drawings, scale down.
    let min_hw = MIN_HALF_IN * scale;
    let max_hw = MAX_HALF_IN * scale;

    // Group segments by direction (1-degree buckets), modulo 180°.
    let mut groups: BTreeMap<i64, Vec<(f64, usize)>> = BTreeMap::new();
    for (i, s) in duct_segs.iter().enumerate() {
        let d = s.b - s.a;
        let ang = d.y.atan2(d.x).rem_euclid(PI);
        let key = (ang.to_degrees() * 2.0).round() as i64 % 360;
        let n = Vec2::new(-ang.sin(), ang.cos());
        groups.entry(key).or_default().push((n.dot(s.a), i));
    }

    let mut out = Vec::new();
    for (_key, mut g) in groups {
        g.sort_by(|a, b| a.0.total_cmp(&b.0));
        for x in 0..g.len() {
            if out.len() >= MAX_PAIRS {
                return out;
            }
            for y in x + 1..g.len() {
                let gap = (g[y].0 - g[x].0).abs();
                if gap > max_hw * 2.0 + 1.0 {
                    break;
                }
                let half = gap / 2.0;
                if half < min_hw || half > max_hw {
                    continue;
                }
                let (s1, s2) = (duct_segs[g[x].1], duct_segs[g[y].1]);
                // A duct's two sides are drawn in one pen: a screened wall face beside a unit's
                // heavy outline, or a thin line beside a heavy one, is no duct.
                if s1.layer != s2.layer || s1.screened != s2.screened {
                    continue;
                }
                let d1 = s1.b - s1.a;
                let d2 = s2.b - s2.a;
                let l1 = d1.len();
                let l2 = d2.len();
                if l1 < 1e-9 || l2 < 1e-9 {
                    continue;
                }
                let u1 = d1 * (1.0 / l1);
                let u2 = d2 * (1.0 / l2);
                // Check parallelism (cross product near 0).
                if u1.cross(u2).abs() > 0.03 {
                    continue;
                }
                let u = u1;
                let n = Vec2::new(-u.y, u.x);
                let (a0, a1) = minmax(u.dot(s1.a), u.dot(s1.b));
                let (b0, b1) = minmax(u.dot(s2.a), u.dot(s2.b));
                let overlap = a1.min(b1) - a0.max(b0);
                if overlap < half * 2.0 {
                    continue;
                }
                let mid_n = (n.dot(s1.a) + n.dot(s2.a)) / 2.0;
                let lo = a0.max(b0);
                let hi = a1.min(b1);
                // A duct's two sides have nothing of their pen between them along the duct (a
                // dashed centreline's short pieces aside): two lines with another one running
                // between them are a wall's face and a duct's side, or a corridor's two walls
                // with the duct down its middle.
                if all_layers {
                    let between = g.get(x + 1..y).unwrap_or(&[]).iter().filter_map(|(_, k)| duct_segs.get(*k)).any(|m| {
                        if m.layer != s1.layer || m.screened != s1.screened {
                            return false;
                        }
                        // The duct's own centreline, drawn in its pen, is midway between.
                        if (n.dot(m.a) - mid_n).abs() <= (0.02 * half).max(0.25 * scale.min(1.0)) {
                            return false;
                        }
                        let (m0, m1) = minmax(u.dot(m.a), u.dot(m.b));
                        m1.min(hi) - m0.max(lo) >= 0.5 * (hi - lo)
                    });
                    if between {
                        continue;
                    }
                }
                out.push(DuctPair { c0: u * lo + n * mid_n, c1: u * hi + n * mid_n, half_w: half });
                if out.len() >= MAX_PAIRS {
                    return out;
                }
            }
        }
    }
    out
}

/// Whether `s` runs along a side of one of the `boxes` (a unit's outline), within its length.
fn on_outline(s: &LineSeg, boxes: &[(Vec2, Vec2)]) -> bool {
    boxes.iter().any(|(lo, hi)| {
        let tol = 0.02 * (hi.x - lo.x).max(hi.y - lo.y);
        let level = |y: f64| (s.a.y - y).abs() <= tol && (s.b.y - y).abs() <= tol;
        let plumb = |x: f64| (s.a.x - x).abs() <= tol && (s.b.x - x).abs() <= tol;
        let within_x = [s.a.x, s.b.x].iter().all(|x| *x >= lo.x - tol && *x <= hi.x + tol);
        let within_y = [s.a.y, s.b.y].iter().all(|y| *y >= lo.y - tol && *y <= hi.y + tol);
        ((level(lo.y) || level(hi.y)) && within_x) || ((plumb(lo.x) || plumb(hi.x)) && within_y)
    })
}

// ---- Run chaining ----------------------------------------------------------

/// How the reader chains wall pairs into runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuctOptions {
    /// Chain every pair, skipping those already in a run (and runs along one already found).
    /// Off, chaining stops at the first pair an earlier run took, and centrelines supply the
    /// rest: what the vector sheets (which have centrelines) were tuned on. Scans, whose
    /// walls come in many pieces and whose centrelines are faint, need it on.
    pub all_pairs: bool,
    /// When true, read line segments from ALL layers instead of only the DUCT layer.
    /// Use for PDF-imported mechanical sheets where entities are on pen/colour layers.
    pub all_layers: bool,
    /// Scale factor for distance thresholds (1.0 = building-scale, < 1.0 = paper-scale).
    /// Auto-detected when `all_layers` is true.
    pub scale: f64,
    /// When true, filter to PDF-BLACK-* layers only (exclude gray background architecture
    /// from PDF imports).  Effective only when `all_layers` is also true.
    pub pdf_mep_filter: bool,
    /// `scale` is the sheet's own (its printed plan scale), not a guess from its size: a pair's
    /// gap over it is the duct's width in inches, which a size tag must agree with to be the
    /// pair's. A drawing at building scale (`scale` 1.0, not guessed) measures as well.
    pub scale_known: bool,
}

impl Default for DuctOptions {
    fn default() -> Self {
        Self { all_pairs: false, all_layers: false, scale: 1.0, pdf_mep_filter: false, scale_known: false }
    }
}

/// Returns true if `layer` is a PDF-BLACK-* layer (the MEP overlay on mechanical plans).
/// Gray layers (PDF-GRAY*) are the architecture background; fills, masks, and text layers
/// are excluded from duct/terminal/equipment geometry detection.
fn is_pdf_mep_line(layer: &str) -> bool {
    let up = layer.to_uppercase();
    up.starts_with("PDF-BLACK")
}

/// Returns true if `layer` is known to carry non-MEP geometry on content-mode PDF imports
/// (fill patterns, text and the strokes lettering was read from, title-block borders, masks).
///
/// Not the import's wall layer: a print without PDF layers puts every heavy black stroke on it,
/// and a mechanical plan draws its ductwork, air devices and units in that heavy pen over the
/// architecture (screened, or plotted thin). Its walls are left out by what they are instead: the
/// screened background (see [`screened_background`]), and duct pairs a size tag of their width
/// has to confirm (see [`attach_tags`]).
fn is_content_exclude(layer: &str) -> bool {
    let up = layer.to_ascii_uppercase();
    matches!(up.as_str(), "HATCH" | "TEXT" | "TITLEBLOCK" | "PDF-MASK" | "DEFPOINTS" | "E-DEVICE")
        || up.eq_ignore_ascii_case(cadaddy_io::pdf_read::SHX_SOURCE_LAYER)
}

/// Chain parallel pairs that share an endpoint into continuous runs.
fn chain_runs(pairs: &[DuctPair], o: &DuctOptions) -> Vec<DuctRun> {
    if pairs.is_empty() {
        return Vec::new();
    }

    let tol = 2.0 * o.scale; // model inches tolerance for endpoint matching (scaled for paper)
    // On a sheet of any layer, the longest pairs first: a duct's whole side paired with the
    // other is the duct, and the pieces inside it (a dashed centreline paired with a side, a
    // fitting's short lines) then lie along it and are no runs of their own.
    let sorted: Vec<DuctPair>;
    let sorted_pairs = o.all_pairs && o.all_layers;
    let pairs = if sorted_pairs {
        let mut v = pairs.to_vec();
        v.sort_by(|a, b| b.c0.dist(b.c1).total_cmp(&a.c0.dist(a.c1)));
        sorted = v;
        sorted.as_slice()
    } else {
        pairs
    };
    let mut used = vec![false; pairs.len()];
    let mut runs = Vec::new();

    for start in 0..pairs.len() {
        if runs.len() >= MAX_RUNS {
            break;
        }
        if used[start] {
            // A pair already chained into an earlier run: skipped, or (as tuned on the vector
            // sheets) the end of the chaining.
            if o.all_pairs {
                continue;
            }
            break;
        }
        used[start] = true;
        let p = &pairs[start];
        let mut pts = vec![p.c0, p.c1];
        let mut total_hw = p.half_w;
        let mut count = 1.0;

        // Extend forward from the tail.
        while let Some(&tail) = pts.last() {
            let next = pairs
                .iter()
                .enumerate()
                .find(|(i, q)| !used[*i] && (q.c0.dist(tail) < tol || q.c1.dist(tail) < tol) && (q.half_w - p.half_w).abs() < p.half_w * 0.3 + 1.0);
            if let Some((i, q)) = next {
                used[i] = true;
                if q.c0.dist(tail) < tol {
                    pts.push(q.c1);
                } else {
                    pts.push(q.c0);
                }
                total_hw += q.half_w;
                count += 1.0;
            } else {
                break;
            }
        }

        // Extend backward from the head.
        while let Some(&head) = pts.first() {
            let next = pairs
                .iter()
                .enumerate()
                .find(|(i, q)| !used[*i] && (q.c0.dist(head) < tol || q.c1.dist(head) < tol) && (q.half_w - p.half_w).abs() < p.half_w * 0.3 + 1.0);
            if let Some((i, q)) = next {
                used[i] = true;
                if q.c1.dist(head) < tol {
                    pts.insert(0, q.c0);
                } else {
                    pts.insert(0, q.c1);
                }
                total_hw += q.half_w;
                count += 1.0;
            } else {
                break;
            }
        }

        let avg_hw = total_hw / count;
        let width = avg_hw * 2.0; // full width in model inches (= drawing inches = actual inches)

        // Pieces of a duct's walls pair up many ways; a run lying along one already found is
        // the same duct again.
        let covered = |q: Vec2| {
            runs.iter().any(|r: &DuctRun| {
                r.points.windows(2).any(|w| match (w.first(), w.get(1)) {
                    (Some(a), Some(b)) => seg_dist(q, *a, *b) < r.width_in.max(width) / 2.0,
                    _ => false,
                })
            })
        };
        // Longest first (a sheet of any layer), a narrower pair inside a run already found is
        // the same duct again only when one of its sides is that run's side (a dashed centreline
        // paired with a side): a duct down a corridor between its walls is a duct of its own.
        let shares_side = |q: Vec2| {
            runs.iter().any(|r: &DuctRun| {
                let old_half = r.width_in / 2.0;
                let half = width / 2.0;
                r.points.windows(2).any(|w| match (w.first(), w.get(1)) {
                    (Some(a), Some(b)) => {
                        let d = seg_dist(q, *a, *b);
                        d < old_half && ((d + half - old_half).abs() <= tol || (d - half + old_half).abs() <= tol)
                    }
                    _ => false,
                })
            })
        };
        let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else { continue };
        let mid = (first + last) * 0.5;
        if sorted_pairs {
            if shares_side(first) && shares_side(last) && shares_side(mid) {
                continue;
            }
        } else if o.all_pairs && covered(first) && covered(last) && covered(mid) {
            continue;
        }

        runs.push(DuctRun {
            points: pts,
            width_in: width,
            depth_in: 0.0, // filled in by tag attachment
            shape: "rect".into(),
            system: None,
            bottom_ft: None,
            confidence: 0.7,
            source_sheet: None,
            has_tag: false,
            height_source: "default".into(),
            size_basis: String::new(),
            made: cadaddy_walk3d::Made::Drawn,
            basis: String::new(),
            runout: false,
        });
    }
    runs
}

// ---- Tag parsing -----------------------------------------------------------

/// Parse a duct size from text: `24x12` → [24, 12]; `10"Ø` → [10, 0]; etc.
fn parse_size(t: &str) -> Option<[f64; 2]> {
    parse_size_as(t, false)
}

/// [`parse_size`] for a print read from any layer (`strict`): a feet-and-inches height
/// (`TOD @ 12'-5"`) or a fraction (`SCALE: 1/8"`) is no round size there. (The DUCT-layer
/// sheets keep the looser reading their tuned readers were built on.)
fn parse_size_as(t: &str, strict: bool) -> Option<[f64; 2]> {
    // A diameter sign in any of its forms (`ø`, `⌀`) reads as `Ø`.
    let up = t.to_ascii_uppercase().replace('×', "X").replace(['ø', '⌀'], "Ø");
    // Rectangular: `24x12`, `24"x12"`; `24/12` (width over depth, as some offices print it:
    // both numbers duct sizes, so a fraction such as `1/8"` or `3/4` and a date are not).
    for w in up.split_whitespace() {
        if let Some((a, b)) = w.split_once('X') {
            let a = a.trim().trim_end_matches('"').parse::<f64>().ok().filter(|v| *v > 0.0)?;
            let b = b.trim().trim_end_matches('"').parse::<f64>().ok().filter(|v| *v > 0.0)?;
            return Some([a, b]);
        }
        if let Some((a, b)) = w.split_once('/')
            && !b.contains('/')
            && !w.contains('\'')
        {
            let num = |v: &str| v.trim().trim_end_matches('"').parse::<f64>().ok().filter(|v| (4.0..=120.0).contains(v));
            if let (Some(a), Some(b)) = (num(a), num(b)) {
                return Some([a, b]);
            }
        }
    }
    // Round: `10"Ø`, `10" DIA`, `12Ø`, `10" RD`.
    let words: Vec<&str> = up.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let round = w.contains('Ø')
            || w.contains("DIA")
            || words.get(i + 1).is_some_and(|n| n.starts_with("DIA") || n.starts_with('Ø') || n.starts_with("RD"));
        let inch = w.contains('"');
        if !(round || inch) {
            continue;
        }
        // Feet and inches (`12'-5"`, a height) and a fraction (`1/8"`, a scale) are no size.
        if strict && !round && (w.contains('\'') || w.contains('/')) {
            continue;
        }
        let digits: String = w.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if let Some(v) = digits.parse::<f64>().ok().filter(|v| *v > 0.0 && *v <= 120.0) {
            return Some([v, 0.0]);
        }
    }
    None
}

/// Parse a height tag: BOT/BOD/CL/TOP/TOD @ feet-inches.
fn parse_height(t: &str, section_ft: f64) -> Option<f64> {
    let up = t.to_ascii_uppercase();
    let after = |keys: &[&str]| {
        keys.iter()
            .filter_map(|k| up.find(k).map(|i| i + k.len()))
            .min()
            .and_then(|i| up.get(i..))
            .and_then(parse_feet_inches)
            .map(|inches| inches / 12.0)
    };
    if let Some(v) = after(&["BOT", "BOD", "B.O.", "BOP"]) {
        Some(v)
    } else if let Some(v) = after(&["CL ", "CL@", "C.L.", "CTR", "CENTER", "CENTRE"]) {
        Some(v - section_ft / 2.0)
    } else if let Some(v) = after(&["TOP", "TOD", "T.O."]) {
        Some(v - section_ft)
    } else {
        after(&["EL", "AFF", "A.F.F", "@"])
    }
}

/// Parse `10'-6"` or `10'6"` or `126` (inches) into total inches.
fn parse_feet_inches(s: &str) -> Option<f64> {
    let s = s.trim().trim_start_matches(|c: char| !c.is_ascii_digit() && c != '-');
    // Try feet-inches: `10'-6"`.
    if let Some(tick) = s.find('\'') {
        let ft: f64 = s[..tick].trim().parse().ok()?;
        let rest = s[tick + 1..].trim().trim_start_matches('-').trim();
        let inches: f64 = rest.trim_end_matches('"').trim().parse().unwrap_or(0.0);
        return Some(ft * 12.0 + inches);
    }
    // Pure number (inches).
    s.trim_end_matches('"').trim().parse::<f64>().ok().filter(|v| *v > 0.0)
}

/// Extract the system abbreviation from tag text, using the abbreviation map.
/// The air system a duct label names: a system code (`SA`, `RA`, `EA`, `OA`) or one of the sheet's
/// abbreviations for one, as a word of its own. Letters inside another word name nothing (a room's
/// `AREA`, a `GRAVITY` vent, a `BREAK` room): the size tag beside them sizes the duct, never types it.
fn extract_system(text: &str, abbr_map: &BTreeMap<String, String>) -> Option<String> {
    let up = text.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(64).collect();
    // A label, not a sentence: a note's `EA` is "each", its `RA` a reference.
    if words.iter().filter(|w| w.chars().all(|c| c.is_ascii_alphabetic())).count() > MAX_LABEL_WORDS {
        return None;
    }
    // Check direct system codes first.
    if let Some(code) = ["SA", "RA", "EA", "OA"].into_iter().find(|c| words.contains(c)) {
        return Some(code.to_string());
    }
    // Check abbreviation map (an abbreviation of several words, as its words in a row).
    for (abbrev, code) in abbr_map {
        let want: Vec<String> =
            abbrev.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
        if !want.is_empty() && words.windows(want.len()).any(|w| w.iter().zip(&want).all(|(a, b)| *a == b.as_str())) {
            return Some(code.clone());
        }
    }
    None
}

// ---- Fitting detection -----------------------------------------------------

/// Detect fittings from arcs and geometry patterns.
/// When `all_layers` is true, arcs/rectangles on any layer are considered.
fn detect_fittings(d: &Drawing, runs: &[DuctRun], all_layers: bool, pdf_filter: bool) -> Vec<DetectedFitting> {
    let mut fittings = Vec::new();

    // Arcs near runs → elbows.
    for (center, _radius, _start, _end, layer) in arcs(d) {
        if !all_layers && !layer.eq_ignore_ascii_case("DUCT") {
            continue;
        }
        if all_layers && pdf_filter && !is_pdf_mep_line(&layer) {
            continue;
        }
        if all_layers && !pdf_filter && is_content_exclude(&layer) {
            continue;
        }
        // In all_layers mode, only count arcs near a known run.
        if all_layers {
            let near_run = runs.iter().any(|r| {
                r.points
                    .windows(2)
                    .any(|w| if let (Some(a), Some(b)) = (w.first(), w.get(1)) { seg_dist(center, *a, *b) < r.width_in.max(6.0) } else { false })
            });
            if !near_run {
                continue;
            }
        }
        fittings.push(DetectedFitting { kind: "elbow".into(), at: center, confidence: 0.7 });
    }

    // Turn markers: rectangles with internal crossing lines (box with X).
    let duct_rects = if all_layers && pdf_filter {
        rectangles_filtered(d, &|e| is_pdf_mep_line(&e.common.layer))
    } else if all_layers {
        rectangles_filtered(d, &|e| !is_content_exclude(&e.common.layer))
    } else {
        rectangles(d, "DUCT")
    };
    let segs = line_segments(d);
    let duct_lines: Vec<&LineSeg> = if all_layers && pdf_filter {
        segs.iter().filter(|s| is_pdf_mep_line(&s.layer)).collect()
    } else if all_layers {
        segs.iter().filter(|s| !is_content_exclude(&s.layer)).collect()
    } else {
        segs.iter().filter(|s| s.layer.eq_ignore_ascii_case("DUCT")).collect()
    };
    for (min, max, _) in &duct_rects {
        let center = (*min + *max) * 0.5;
        let w = max.x - min.x;
        let h = max.y - min.y;
        // A turn marker is roughly square and small.
        if w < 1.0 || h < 1.0 || (w / h - 1.0).abs() > 0.5 {
            continue;
        }
        // Check for internal crossing lines (the X).
        let has_cross = duct_lines.iter().any(|l| {
            let mid = (l.a + l.b) * 0.5;
            mid.x > min.x && mid.x < max.x && mid.y > min.y && mid.y < max.y && l.a.dist(l.b) > w * 0.5
        });
        if has_cross {
            fittings.push(DetectedFitting { kind: "turn".into(), at: center, confidence: 0.8 });
        }
    }

    // Detect tees and transitions at run endpoints.
    let tol = 3.0;
    for (i, run_a) in runs.iter().enumerate() {
        for end_a in [run_a.points.first(), run_a.points.last()].into_iter().flatten() {
            let mut connecting = 0;
            for (j, run_b) in runs.iter().enumerate() {
                if i == j {
                    continue;
                }
                for end_b in [run_b.points.first(), run_b.points.last()].into_iter().flatten() {
                    if end_a.dist(*end_b) < tol {
                        connecting += 1;
                    }
                }
            }
            if connecting >= 2 {
                fittings.push(DetectedFitting { kind: "tee".into(), at: *end_a, confidence: 0.6 });
            } else if connecting == 1 {
                // Check for size change → transition.
                for run_b in runs.iter() {
                    if std::ptr::eq(run_a, run_b) {
                        continue;
                    }
                    for end_b in [run_b.points.first(), run_b.points.last()].into_iter().flatten() {
                        if end_a.dist(*end_b) < tol && (run_a.width_in - run_b.width_in).abs() > 1.0 {
                            fittings.push(DetectedFitting { kind: "transition".into(), at: *end_a, confidence: 0.6 });
                        }
                    }
                }
            }
        }
    }

    fittings
}

// ---- Terminal detection ----------------------------------------------------

/// Detect terminals (diffusers, grilles) from DEVICE layer (or any layer in all_layers mode).
#[cfg(test)]
fn detect_terminals(d: &Drawing, all_layers: bool, pdf_filter: bool) -> Vec<DetectedTerminal> {
    detect_terminals_with(d, all_layers, pdf_filter, &std::collections::BTreeSet::new()).0
}

/// An air device tag in the `MARK / size / CFM` label form no drawn box took (Q6871): where its
/// lettering stands and where its leaders point, for the duct end it may name.
#[derive(Clone, Debug)]
struct LooseLabel {
    mark: String,
    size_in: Option<[f64; 2]>,
    cfm: Option<f64>,
    /// Its mark's place.
    at: Vec2,
    /// The box round its lines.
    lo: Vec2,
    hi: Vec2,
    /// Its lettering's height.
    h: f64,
    /// The points its leaders' arrowheads mark.
    tips: Vec<Vec2>,
}

/// A mark as the schedules and plans print it, compared: capitals, no hyphen, space or dot
/// (`SD-2`, `SD 2` and `sd2` are one mark), nor the quotes or brackets it may be printed in
/// (`(SD-2)`, Q6745).
pub fn mark_key(mark: &str) -> String {
    cadaddy_walk3d::marks::bare_mark(mark)
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '.'))
        .flat_map(char::to_uppercase)
        .take(MAX_MARK_CHARS)
        .collect()
}

/// The longest mark compared (hostile input).
const MAX_MARK_CHARS: usize = 16;

/// The air devices on a sheet of any layer (a PDF import) tagged with one of the set's own air
/// device marks `marks` (its air device schedule's, `S1`, `R-1`, `SD-2`; [`mark_key`] form or as
/// printed): a mark is an air device's by the schedule that lists it, whatever letters it uses
/// (Q6698: a schedule's `S1` and `R1` are a supply diffuser and a return grille, though no rule
/// knows those letters). Only devices whose tag is one of `marks` are returned. `units_per_ft` as
/// [`read_ducts_any_layer_at`].
pub fn air_devices_marked(d: &Drawing, units_per_ft: Option<f64>, marks: &[String]) -> Vec<DetectedTerminal> {
    let keys: std::collections::BTreeSet<String> = marks.iter().map(|m| mark_key(m)).filter(|m| !m.is_empty()).take(MAX_TERMINALS).collect();
    if keys.is_empty() {
        return Vec::new();
    }
    let known = units_per_ft.filter(|u| u.is_finite() && *u > 0.0).map(|u| u / 12.0);
    // Read in building inches, where every reach and size the reader weighs is one of the
    // building, then put back in the sheet's units (as [`read_scaled`]).
    let up = known.filter(|k| (k - 1.0).abs() > 1e-9).map(|k| 1.0 / k);
    let scaled;
    let at = match up {
        Some(up) => {
            let m = cadaddy_geom::Mat3::scale(up, up);
            let mut big = d.clone();
            let mut store = cadaddy_doc::EntityStore::new();
            store.push_many(
                d.model
                    .iter()
                    .take(MAX_SEGS * 4)
                    .map(|e| {
                        let mut e = (**e).clone();
                        e.kind.transform(&m);
                        e
                    })
                    .collect(),
            );
            big.model = store;
            scaled = big;
            &scaled
        }
        None => d,
    };
    let pdf_filter = at.layers.iter().any(|l| l.name.to_ascii_uppercase().starts_with("PDF-BLACK"));
    let mut out: Vec<DetectedTerminal> =
        detect_terminals_with(at, true, pdf_filter, &keys).0.into_iter().filter(|t| keys.contains(&mark_key(&t.mark))).collect();
    if let Some(up) = up {
        for t in &mut out {
            t.at = t.at * (1.0 / up);
        }
    }
    out
}

/// [`detect_terminals`], `marks` ([`mark_key`] form) being the set's own air device marks: each
/// is an air device's tag whatever its letters (an attribute of a symbol, lettering beside one).
/// With the tags in the `MARK / size / CFM` label form no drawn box took (on a sheet of any
/// layer), for the duct ends they may name.
fn detect_terminals_with(
    d: &Drawing,
    all_layers: bool,
    pdf_filter: bool,
    marks: &std::collections::BTreeSet<String>,
) -> (Vec<DetectedTerminal>, Vec<LooseLabel>) {
    let listed = |t: &str| !marks.is_empty() && marks.contains(&mark_key(t));
    let mut terminals = Vec::new();
    // A print that draws its work over a screened background: the background's lines and words
    // (the architecture's furniture and casework, room names) make no air device. A box is one
    // by the bars the trade's pen draws in it (a wall grille's frame may be the wall's, screened).
    let bg = all_layers && screened_background(d);
    let device_rects = if all_layers && pdf_filter {
        rectangles_filtered(d, &|e| is_pdf_mep_line(&e.common.layer))
    } else if all_layers {
        rectangles_filtered(d, &|e| !is_content_exclude(&e.common.layer))
    } else {
        rectangles(d, "DEVICE")
    };
    let segs = line_segments(d);
    let pen_line = |s: &&LineSeg| !(bg && s.screened);
    let mut device_lines: Vec<&LineSeg> = if all_layers && pdf_filter {
        segs.iter().filter(pen_line).filter(|s| is_pdf_mep_line(&s.layer)).collect()
    } else if all_layers {
        segs.iter().filter(pen_line).filter(|s| !is_content_exclude(&s.layer)).collect()
    } else {
        segs.iter().filter(|s| s.layer.eq_ignore_ascii_case("DEVICE")).collect()
    };
    // On a sheet of any layer (a PDF import) every symbol needs its tag beside it. (Each box
    // with the block reference it is drawn by, if any: a symbol's attribute tags it alone.)
    let mut device_rects: Vec<(Vec2, Vec2, bool, Option<cadaddy_doc::Handle>)> =
        device_rects.into_iter().map(|(lo, hi, _)| (lo, hi, all_layers, None)).collect();
    // A PDF import folds a symbol drawn many times into a block (`PDF-SYM-n`): its box and
    // lines count as drawn where each insert puts them, with its tag beside it. A CAD sheet's
    // device blocks on the DEVICE layer are symbols by their layer.
    let pick = |e: &cadaddy_doc::Entity, block: &str| all_layers || is_pdf_symbol(block) || e.common.layer.eq_ignore_ascii_case("DEVICE");
    let (sym_rects, sym_lines) = insert_geometry(d, &pick);
    device_rects.extend(sym_rects.into_iter().map(|(lo, hi, block, owner)| (lo, hi, all_layers || is_pdf_symbol(&block), Some(owner))));
    // The boxes only their outline drawn in pieces makes (an equipment's frame may be one too).
    let mut pieced: Vec<(Vec2, Vec2)> = Vec::new();
    if all_layers {
        // Boxes a PDF path draws back to its start without closing it.
        for e in d.model.iter() {
            let EntityKind::LwPolyline(p) = &e.kind else { continue };
            let wanted = if pdf_filter { is_pdf_mep_line(&e.common.layer) } else { !is_content_exclude(&e.common.layer) };
            if !wanted || (p.closed && p.vertices.len() == 4) || device_rects.len() >= MAX_INSERTS * 2 {
                continue;
            }
            let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
            if let Some((lo, hi)) = as_box(&pts, p.closed) {
                device_rects.push((lo, hi, true, None));
            } else if let Some((lo, hi)) = outline_box(&pts, p.closed) {
                device_rects.push((lo, hi, true, None));
                pieced.push((lo, hi));
            }
        }
    }
    // Boxes drawn in loose pieces: four lines, or an outline drawn dashed (its corners drawn, gaps
    // along its sides), as a device above the ceiling or in a chase is drawn (Q6871).
    let (mut dashed, mut loose_boxes): (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) = (Vec::new(), Vec::new());
    if all_layers {
        // (A box round lettering is the lettering's frame: a tag's, a room's number.)
        let lettering = lettering_middles(d);
        for (lo, hi, gaps) in boxes_of_pieces(&device_lines, MAX_DEVICE_SIDE) {
            if device_rects.len() >= MAX_INSERTS * 2 {
                break;
            }
            let tol = BOX_SAME_SHARE * (hi - lo).len();
            if device_rects.iter().any(|(a, b, ..)| a.dist(lo) <= tol && b.dist(hi) <= tol) {
                continue;
            }
            if lettering.iter().any(|m| m.x > lo.x && m.x < hi.x && m.y > lo.y && m.y < hi.y) {
                continue;
            }
            device_rects.push((lo, hi, true, None));
            pieced.push((lo, hi));
            loose_boxes.push((lo, hi));
            if gaps {
                dashed.push((lo, hi));
            }
        }
    }
    device_lines.extend(sym_lines.iter().filter(pen_line));

    let mut candidates: Vec<(Vec2, Vec2, &str, bool, Option<cadaddy_doc::Handle>)> = Vec::new();
    for (min, max, needs_tag, owner) in &device_rects {
        let w = max.x - min.x;
        let h = max.y - min.y;

        // Device symbols are small-ish rectangles.
        if w < 0.5 || h < 0.5 || w > 200.0 || h > 200.0 {
            continue;
        }

        // Count internal lines to classify: inside the box, not its own sides (every box
        // would be a grille by them).
        let m = 0.05 * w.min(h);
        // (A line along a side, just inside it, is a double-drawn frame's, not a bar.)
        let along_side = |l: &LineSeg| {
            let d = l.b - l.a;
            let mid = (l.a + l.b) * 0.5;
            (d.y.abs() <= 0.02 * h && (mid.y - min.y < FRAME_SHARE * h || max.y - mid.y < FRAME_SHARE * h))
                || (d.x.abs() <= 0.02 * w && (mid.x - min.x < FRAME_SHARE * w || max.x - mid.x < FRAME_SHARE * w))
        };
        let internal: Vec<&&LineSeg> = device_lines
            .iter()
            .filter(|l| {
                let mid = (l.a + l.b) * 0.5;
                mid.x > min.x + m && mid.x < max.x - m && mid.y > min.y + m && mid.y < max.y - m && !along_side(l)
            })
            .collect();

        // Supply diffuser: X pattern + inner rectangle.
        let has_diag = internal.iter().any(|l| {
            let d = l.b - l.a;
            d.x.abs() > w * 0.3 && d.y.abs() > h * 0.3
        });
        let has_horiz = internal.iter().any(|l| {
            let d = l.b - l.a;
            d.y.abs() < h * 0.2 && d.x.abs() > w * 0.3
        });

        // A diffuser's face: a frame inside its outline (its corners joined to the outline's by
        // diagonals or not), no grille's bars across the whole box.
        let bars = internal
            .iter()
            .filter(|l| {
                let d = l.b - l.a;
                d.y.abs() < h * 0.05 && d.x.abs() > w * 0.8
            })
            .count();
        let kind = if bars < 2 && inner_frame(&internal, *min, *max) {
            "supply_diffuser"
        } else if has_diag && internal.len() >= 2 {
            // Check for inner rectangle (supply diffuser has one).
            let inner_rects =
                device_rects.iter().filter(|(mi, ma, ..)| mi.x > min.x + 0.5 && ma.x < max.x - 0.5 && mi.y > min.y + 0.5 && ma.y < max.y - 0.5);
            if inner_rects.count() > 0 || inner_frame(&internal, *min, *max) { "supply_diffuser" } else { "exhaust_grille" }
        } else if has_horiz && internal.len() >= 2 {
            "return_grille"
        } else {
            continue;
        };

        candidates.push((*min, *max, kind, *needs_tag, *owner));
    }
    // On a sheet of any layer (a PDF import), a symbol is an air device only with its tag
    // beside it (`CD-1`, `RG-2`, `150 CFM`, as the air device schedule names them).
    // A box drawn in pieces with an equipment mark (`EF` over its number) right by it, nearer
    // than any air device's tag, is that equipment, whatever tag a grille beside it carries.
    // Every sheet's tags, for what each air device's tag says (its type, size and airflow).
    // A symbol's attribute is its own tag (the import kept the lettering beside each copy of
    // the symbol with it): it tags no other box, as a callout bubble's sheet number tags none.
    let (texts, owners): (Vec<(String, Vec2, String, f64)>, Vec<Option<cadaddy_doc::Handle>>) =
        pen_texts_owned(d, bg).into_iter().map(|(t, at, layer, h, owner)| ((t, at, layer, h), owner)).unzip();
    // (An attribute left among the tags is an air device's mark: it tags its own symbol and the
    // boxes drawn on the sheet by it, its symbol often being only the tag's bubble, Q6698.)
    let tags_box =
        |j: usize, owner: Option<cadaddy_doc::Handle>| owner.is_none() || owners.get(j).copied().flatten().is_none_or(|o| Some(o) == owner);
    let tag_ix: Vec<usize> =
        texts.iter().enumerate().filter(|(_, (t, ..))| is_terminal_tag(t) || listed(t)).map(|(i, _)| i).take(MAX_TERMINALS * 4).collect();
    // A callout's sheet number and a room's boxed number look like marks: no air device's tag.
    let boxes: Vec<(Vec2, Vec2)> = candidates.iter().map(|c| (c.0, c.1)).collect();
    let not_tags = lettering_of_callouts_and_boxes(d, &texts, &owners, &tag_ix, &segs, &boxes);
    // An attribute is the lettering the import found nearest a copy of the symbol: it is the
    // symbol's tag when it is an air device's mark by its letters, not a callout's sheet number
    // or a room's number the symbol happened to stand by (plain lettering by it may be its tag).
    let tag_ix: Vec<usize> = tag_ix
        .into_iter()
        .filter(|j| !not_tags.contains(j))
        .filter(|j| owners.get(*j).copied().flatten().is_none() || texts.get(*j).is_some_and(|(t, ..)| air_device_mark(t) || listed(t)))
        .collect();
    // A symbol the import kept with an air device's mark as its own tag is that air device,
    // however its face is drawn (a wall register at a duct's end, its outline in strokes): its
    // box is the symbol's extent, its kind its mark's air system (an attribute left in
    // `tag_ix` is an air device's mark by its letters).
    let by_mark_from = candidates.len();
    if all_layers {
        for &j in &tag_ix {
            let Some(o) = owners.get(j).copied().flatten() else { continue };
            if candidates.iter().any(|c| c.4 == Some(o)) {
                continue;
            }
            let Some((lo, hi)) = symbol_extent(d, o) else { continue };
            let (w, h) = (hi.x - lo.x, hi.y - lo.y);
            if w.max(h) < 0.5 || w > 200.0 || h > 200.0 {
                continue;
            }
            let kind = texts.get(j).map_or("supply_diffuser", |(t, ..)| kind_of_mark(t));
            candidates.push((lo, hi, kind, true, Some(o)));
        }
    }
    // Repeated cells of a hatch or pattern (a ceiling grid, tile, louvre or brick fill) are
    // not air devices: a cell with two or more same-size cells beside it is part of a pattern.
    let near = pattern_neighbours(&candidates.iter().map(|c| (c.0, c.1)).collect::<Vec<_>>());
    let (tags, equipment_marks): (Vec<(usize, Vec2, f64)>, Vec<Vec2>) = if candidates.iter().any(|c| c.3) {
        let marks = crate::wordrules::words("equipment.marks");
        let equipment_mark = |t: &str| {
            let up = t.trim().to_ascii_uppercase();
            let letters: String = up.chars().take_while(char::is_ascii_uppercase).collect();
            let rest = up.get(letters.len()..).unwrap_or("").trim_start_matches(['-', ' ']);
            marks.contains(&letters.as_str()) && rest.chars().all(|c| c.is_ascii_digit())
        };
        (
            tag_ix.iter().filter_map(|j| texts.get(*j).map(|(_, at, _, h)| (*j, *at, h.max(0.0)))).collect(),
            texts.iter().filter(|(t, ..)| equipment_mark(t)).map(|(_, at, ..)| *at).take(MAX_TERMINALS).collect(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    // The size each tag's label gives its device, where it gives one: a box reaches a tag as a
    // box of at most [`LABEL_SIZE_REACH`] times that size (Q6871: a louver's frame by a
    // grille's label is not that grille, though a diffuser's face is bigger than its neck).
    let label_size: BTreeMap<usize, f64> =
        tag_ix.iter().filter_map(|j| tag_block(&texts, *j).1.map(|s| (*j, s[0].max(s[1])))).filter(|(_, s)| s.is_finite() && *s > 0.0).collect();
    let reach_of = |j: usize, size: f64, h: f64| label_size.get(&j).map_or(size, |s| size.min(LABEL_SIZE_REACH * s)) * 1.5 + h.max(0.0) * 6.0;
    // Each device read, with the tag it took (and how far from it) where it needed one.
    let mut read: Vec<(DetectedTerminal, Option<(usize, f64)>)> = Vec::new();
    // Each one's size.
    let mut read_size: Vec<f64> = Vec::new();
    for (i, (min, max, kind, needs_tag, owner)) in candidates.iter().enumerate() {
        if near.get(i).copied().unwrap_or(0) >= 2 {
            continue;
        }
        // A supply diffuser's inner frame is part of it, not an air device of its own.
        let inside =
            |(lo, hi): (Vec2, Vec2)| lo.x <= min.x && lo.y <= min.y && hi.x >= max.x && hi.y >= max.y && (hi - lo).len() > (*max - *min).len() * 1.2;
        // (A box of loose pieces round it is no frame of it: a duct's sides closed by its cross
        // lines round a grille at its end.)
        let is_loose = |lo: &Vec2, hi: &Vec2| loose_boxes.iter().any(|(a, b)| a == lo && b == hi);
        if candidates.iter().any(|(lo, hi, ..)| inside((*lo, *hi)) && !is_loose(lo, hi)) {
            continue;
        }
        // A box of loose pieces over another's box is that device drawn again (its frame, its
        // neck): no device of its own.
        let overlaps = |lo: &Vec2, hi: &Vec2| lo.x < max.x && hi.x > min.x && lo.y < max.y && hi.y > min.y;
        if is_loose(min, max) && candidates.iter().any(|(lo, hi, ..)| !is_loose(lo, hi) && overlaps(lo, hi)) {
            continue;
        }
        if *needs_tag {
            let size = (max.x - min.x).max(max.y - min.y);
            let mine = || tags.iter().filter(|(j, ..)| tags_box(*j, *owner));
            let tagged = mine().any(|(j, at, h)| box_gap(*at, *min, *max) <= reach_of(*j, size, *h));
            let nearest_tag = mine().map(|(_, at, _)| box_gap(*at, *min, *max)).fold(f64::INFINITY, f64::min);
            let equipment = pieced.iter().any(|(lo, hi)| lo == min && hi == max)
                && equipment_marks.iter().any(|at| box_gap(*at, *min, *max) < nearest_tag.min(size));
            if !tagged || equipment {
                continue;
            }
        }
        // One device drawn by two paths (a print's box often comes as two overlapping ones).
        let at = (*min + *max) * 0.5;
        let size = (max.x - min.x).max(max.y - min.y);
        if read.iter().any(|(t, _)| t.kind == *kind && t.at.dist(at) <= 0.25 * size) {
            continue;
        }
        // Its tag: the nearest air device tag in a tag's reach of it.
        let tag = tag_ix
            .iter()
            .filter(|j| tags_box(**j, *owner))
            .filter_map(|j| texts.get(*j).map(|(_, p, _, h)| (*j, box_gap(*p, *min, *max), *h)))
            .filter(|(j, gap, h)| *gap <= reach_of(*j, size, *h))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(j, gap, _)| (j, gap));
        let (mark, size_in, cfm) = tag.map(|(j, _)| tag_block(&texts, j)).unwrap_or_default();
        // A symbol taken for an air device by its mark alone (its bubble, its lettering) stands
        // behind a box drawn by the mark: the drawn box is the device when one took the mark.
        // A box drawn in loose pieces stands behind both (Q6871): it is the device only by a tag no
        // other took.
        let loose_box = is_loose(min, max);
        let tag = tag.map(|(j, gap)| {
            (
                j,
                if loose_box {
                    gap + 2.0 * MARK_ONLY_BEHIND
                } else if i >= by_mark_from {
                    gap + MARK_ONLY_BEHIND
                } else {
                    gap
                },
            )
        });
        let concealed = dashed.iter().any(|(lo, hi)| lo == min && hi == max);
        read_size.push(size);
        read.push((
            DetectedTerminal { kind: (*kind).into(), at, confidence: 0.7, mark, size_in, cfm, concealed, basis: String::new() },
            tag.filter(|_| *needs_tag),
        ));
        if read.len() >= MAX_TERMINALS {
            break;
        }
    }
    // A tag names one air device: of the boxes that took the same tag (the pieces one symbol
    // is drawn in, a duct's end or a neighbour's frame beside it), the one nearest the tag is
    // the device. A tag that says it stands for several (`TYP`, `TYP OF 4`) names each.
    // (Of two as near, the smaller: a grille at a duct's end, not the duct's stretch round it.)
    let mut nearest: BTreeMap<usize, (usize, f64)> = BTreeMap::new();
    let size_of = |k: usize| read_size.get(k).copied().unwrap_or(f64::INFINITY);
    for (k, (_, tag)) in read.iter().enumerate() {
        if let Some((j, gap)) = tag
            && nearest.get(j).is_none_or(|(first, g)| gap < g || (gap == g && size_of(k) < size_of(*first)))
        {
            nearest.insert(*j, (k, *gap));
        }
    }
    // (A tag that stands for several names no box of loose pieces but its nearest, Q6871: a
    // typical tag by duct accessories drawn across a duct.)
    let named = |k: usize, tag: &Option<(usize, f64)>| {
        tag.is_none_or(|(j, gap)| {
            nearest.get(&j).is_some_and(|(first, _)| *first == k) || (gap < 2.0 * MARK_ONLY_BEHIND && tag_says_several(&texts, j))
        })
    };
    let mut took: Vec<usize> = Vec::new();
    for (k, (t, tag)) in read.iter().enumerate() {
        if named(k, tag) {
            took.extend(tag.map(|(j, _)| j));
            terminals.push(t.clone());
        }
    }
    let loose = if all_layers { loose_labels(&texts, &tag_ix, &took, &device_lines) } else { Vec::new() };
    (terminals, loose)
}

/// Of the air device tags `tag_ix` (indices in `texts`), those in the `MARK / size / CFM` label
/// form (a mark with its size or airflow stacked on it) of which no line was taken by a drawn
/// box (`took`), with where `lines`' leaders from each point.
fn loose_labels(texts: &[(String, Vec2, String, f64)], tag_ix: &[usize], took: &[usize], lines: &[&LineSeg]) -> Vec<LooseLabel> {
    let used: std::collections::BTreeSet<usize> = took.iter().flat_map(|j| tag_block_lines(texts, *j).3).collect();
    let mut out: Vec<LooseLabel> = Vec::new();
    for &j in tag_ix {
        if used.contains(&j) || out.len() >= MAX_TERMINALS {
            continue;
        }
        let Some((t, at, _, th)) = texts.get(j) else { continue };
        // Its own lettering is a mark (an airflow line is read with the mark it stands under).
        if !t.split_whitespace().any(|w| is_terminal_tag(w) && !w.to_ascii_uppercase().contains("CFM")) {
            continue;
        }
        // The same lettering a device took, printed twice (a symbol's attribute over the page's
        // text of it, the hidden words under the drawn ones): that tag.
        let twice = 2.0 * th.max(0.0);
        if took.iter().filter_map(|k| texts.get(*k)).any(|(u, p, ..)| u.trim().eq_ignore_ascii_case(t.trim()) && p.dist(*at) <= twice) {
            continue;
        }
        let (mark, size_in, cfm, block) = tag_block_lines(texts, j);
        if mark.is_empty() || (size_in.is_none() && cfm.is_none()) || block.iter().any(|l| used.contains(l)) {
            continue;
        }
        // The same label reached from another of its lines.
        if out.iter().any(|o| o.at.dist(*at) < 1e-9) {
            continue;
        }
        let (mut lo, mut hi, mut h) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), 0.0f64);
        for (t, p, _, th) in block.iter().filter_map(|l| texts.get(*l)) {
            let th = if th.is_finite() && *th > 0.0 { *th } else { 1.0 };
            let w = 0.7 * th * t.trim().chars().count() as f64;
            lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Vec2::new(hi.x.max(p.x + w), hi.y.max(p.y + th));
            h = h.max(th);
        }
        if !(lo.is_finite() && hi.is_finite() && h > 0.0) {
            continue;
        }
        let tips = leader_tips(lines, lo, hi, h);
        out.push(LooseLabel { mark, size_in, cfm, at: *at, lo, hi, h, tips });
    }
    out
}

/// The most lines [`leader_tips`] looks at for one label.
const MAX_LEADER_LOOK: usize = 400;

/// Where the leaders drawn from a label (its lettering in `lo..hi`, `h` tall) point: a line
/// starting by the label (or a short level shoulder, then a line from its end) whose far end
/// carries an arrowhead, two short strokes meeting there.
fn leader_tips(lines: &[&LineSeg], lo: Vec2, hi: Vec2, h: f64) -> Vec<Vec2> {
    let near_label = |p: Vec2| box_gap(p, lo, hi) <= 1.5 * h;
    let longest = 30.0 * h;
    // The lines a leader of it (up to two pieces, and its arrowhead) may be made of.
    let reach = 2.0 * longest + 3.0 * h;
    let lines: Vec<&LineSeg> =
        lines.iter().copied().filter(|s| box_gap(s.a, lo, hi) <= reach || box_gap(s.b, lo, hi) <= reach).take(MAX_LEADER_LOOK * 8).collect();
    let lines = lines.as_slice();
    let starts: Vec<(Vec2, Vec2)> = lines
        .iter()
        .filter_map(|s| {
            let len = s.a.dist(s.b);
            if !(1.5 * h..=longest).contains(&len) {
                return None;
            }
            match (near_label(s.a), near_label(s.b)) {
                (true, false) => Some((s.a, s.b)),
                (false, true) => Some((s.b, s.a)),
                _ => None,
            }
        })
        .take(MAX_LEADER_LOOK)
        .collect();
    let arrowhead = |tip: Vec2, from: Vec2| {
        lines
            .iter()
            .filter(|s| {
                let len = s.a.dist(s.b);
                len > 0.1 * h && len <= 2.5 * h && (s.a.dist(tip) <= 0.3 * h || s.b.dist(tip) <= 0.3 * h) && seg_dist(from, s.a, s.b) > 1e-9
            })
            .take(8)
            .count()
            >= 2
    };
    let mut tips: Vec<Vec2> = Vec::new();
    for (a, b) in starts {
        if arrowhead(b, a) {
            tips.push(b);
            continue;
        }
        // A shoulder, then the leader from its end.
        let next = lines.iter().take(MAX_SEGS).find_map(|s| {
            let len = s.a.dist(s.b);
            if !(1.5 * h..=longest).contains(&len) {
                return None;
            }
            let (from, to) = if s.a.dist(b) <= 0.1 * h {
                (s.a, s.b)
            } else if s.b.dist(b) <= 0.1 * h {
                (s.b, s.a)
            } else {
                return None;
            };
            (to.dist(a) > from.dist(a) && !near_label(to) && arrowhead(to, from)).then_some(to)
        });
        tips.extend(next);
        if tips.len() >= 8 {
            break;
        }
    }
    tips
}

/// A box reaches a tag as a box of at most this many times the size the tag's label gives.
const LABEL_SIZE_REACH: f64 = 2.5;

/// How much farther than its gap a symbol taken for an air device by its mark alone stands from
/// that mark, beside a drawn box that took it ([`detect_terminals_with`]).
const MARK_ONLY_BEHIND: f64 = 1.0e6;

/// The most letterings [`lettering_middles`] gives (hostile drawings).
const MAX_LETTERING: usize = 100_000;

/// The middle of each lettering on the sheet, of any style or layer (the words a print's stroke
/// lettering was read as too), and of each visible attribute.
fn lettering_middles(d: &Drawing) -> Vec<Vec2> {
    let middle = |t: &cadaddy_doc::Text| {
        let h = if t.height.is_finite() && t.height > 0.0 { t.height } else { 0.0 };
        let w = 0.7 * h * t.value.trim().chars().count() as f64;
        let at = t.insert.xy();
        let (sn, cs) = t.rotation.to_radians().sin_cos();
        let (dx, dy) = (0.5 * w, 0.5 * h);
        Vec2::new(at.x + dx * cs - dy * sn, at.y + dx * sn + dy * cs)
    };
    let mut out = Vec::new();
    for e in d.model.iter() {
        match &e.kind {
            EntityKind::Text(t) if !t.value.trim().is_empty() => out.push(middle(t)),
            EntityKind::Insert(ins) => {
                out.extend(ins.attribs.iter().filter(|a| !a.invisible && !a.text.value.trim().is_empty()).map(|a| middle(&a.text)))
            }
            _ => {}
        }
        if out.len() >= MAX_LETTERING {
            break;
        }
    }
    out.retain(|p| p.is_finite());
    out
}

/// The extent of the PDF symbol block reference `o` (a `PDF-SYM-n` of at most 64 pieces), where
/// it is placed.
fn symbol_extent(d: &Drawing, o: cadaddy_doc::Handle) -> Option<(Vec2, Vec2)> {
    let e = d.model.get(o)?;
    let EntityKind::Insert(ins) = &e.kind else { return None };
    if !is_pdf_symbol(&ins.block) || ins.cols > 1 || ins.rows > 1 {
        return None;
    }
    let block = d.block(&ins.block)?;
    if block.entities.len() > 64 {
        return None;
    }
    let (base, at, sc, (sn, cs)) = (block.base.xy(), ins.insert.xy(), ins.scale, ins.rotation.sin_cos());
    let place = |p: Vec2| {
        let q = Vec2::new((p.x - base.x) * sc.x, (p.y - base.y) * sc.y);
        Vec2::new(at.x + q.x * cs - q.y * sn, at.y + q.x * sn + q.y * cs)
    };
    let mut pts: Vec<Vec2> = Vec::new();
    for be in block.entities.iter() {
        match &be.kind {
            EntityKind::Line(l) => pts.extend([place(l.a.xy()), place(l.b.xy())]),
            EntityKind::LwPolyline(p) => pts.extend(p.vertices.iter().map(|v| place(v.p))),
            EntityKind::Circle(c) => {
                let r = c.radius * sc.x.abs().max(sc.y.abs());
                let m = place(c.center.xy());
                pts.extend([Vec2::new(m.x - r, m.y - r), Vec2::new(m.x + r, m.y + r)]);
            }
            _ => {}
        }
    }
    let pts: Vec<Vec2> = pts.into_iter().filter(|p| p.is_finite()).collect();
    let lo = Vec2::new(pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min));
    let hi = Vec2::new(pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max), pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max));
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

/// Whether `mark` (`SD-5`, `RG7`) is an air device's by its letters (rule data
/// `equipment.air_device_system`).
fn air_device_mark(mark: &str) -> bool {
    let letters: String = mark.trim().to_ascii_uppercase().chars().take_while(char::is_ascii_alphabetic).collect();
    is_terminal_tag(mark) && crate::wordrules::pair_value("equipment.air_device_system", &letters).is_some()
}

/// An air device's kind by its mark's letters and the air system they name (rule data
/// `equipment.air_device_system`: `SD` supply, `RG` return, `EG` exhaust); supply otherwise.
fn kind_of_mark(mark: &str) -> &'static str {
    let letters: String = mark.trim().to_ascii_uppercase().chars().take_while(char::is_ascii_alphabetic).collect();
    match crate::wordrules::pair_value("equipment.air_device_system", &letters) {
        Some("RA") => "return_grille",
        Some("EA") => "exhaust_grille",
        _ => "supply_diffuser",
    }
}

/// The most round outlines [`lettering_of_callouts_and_boxes`] looks at (hostile drawings).
const MAX_ROUND_LOOK: usize = 20_000;

/// Of the lettering `ix` that looks like air device marks, what is a callout's or a room's
/// (drafting convention), by its index in `texts`:
/// - lettering in a callout bubble, a round outline with a divider across its middle (detail
///   over sheet, `3` over `X-6`), drawn on the sheet or in the lettering's own symbol (a PDF
///   import folds a bubble drawn again and again into one, its sheet number its attribute);
/// - lettering in a closed box drawn just around it, no air device's symbol (`boxes`): a room's
///   number (`C-07` under its name) or a door's.
fn lettering_of_callouts_and_boxes(
    d: &Drawing,
    texts: &[(String, Vec2, String, f64)],
    owners: &[Option<cadaddy_doc::Handle>],
    ix: &[usize],
    segs: &[LineSeg],
    boxes: &[(Vec2, Vec2)],
) -> std::collections::BTreeSet<usize> {
    let mut out = std::collections::BTreeSet::new();
    if ix.is_empty() {
        return out;
    }
    // A bubble: a round outline, and a straight piece across its middle, level, from side to side.
    let split = |c: Vec2, r: f64, lines: &[(Vec2, Vec2)]| {
        lines.iter().any(|(a, b)| {
            let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
            (a.y - b.y).abs() <= 0.1 * r
                && ((a.y + b.y) * 0.5 - c.y).abs() <= 0.35 * r
                && lo <= c.x - 0.6 * r
                && hi >= c.x + 0.6 * r
                && hi - lo <= 2.6 * r
        })
    };
    let rounds: Vec<(Vec2, f64)> = d
        .model
        .iter()
        .filter_map(|e| crate::sheet_reader::round_shape(&e.kind))
        .map(|(c, r)| (Vec2::new(c[0], c[1]), r))
        .take(MAX_ROUND_LOOK)
        .collect();
    let frames = rectangles_all(d);
    // The sheet's level straight pieces (a bubble's divider is one).
    let level: Vec<(Vec2, Vec2)> = segs.iter().filter(|s| (s.a.y - s.b.y).abs() <= 0.02 * (s.a.x - s.b.x).abs()).map(|s| (s.a, s.b)).collect();
    for &j in ix {
        let Some((t, at, _, h)) = texts.get(j) else { continue };
        let h = h.max(1e-6);
        let w = 0.7 * h * t.trim().chars().count() as f64;
        let mid = Vec2::new(at.x + 0.5 * w, at.y + 0.5 * h);
        let in_bubble = |c: Vec2, r: f64| mid.dist(c) < r && r < 8.0 * h;
        // The bubbles drawn on the sheet.
        let mut callout = rounds.iter().filter(|(c, r)| in_bubble(*c, *r)).any(|(c, r)| split(*c, *r, &level));
        // The bubble of the lettering's own symbol.
        if !callout
            && let Some(o) = owners.get(j).copied().flatten()
            && let Some(e) = d.model.get(o)
            && let EntityKind::Insert(ins) = &e.kind
            && let Some(block) = d.block(&ins.block)
        {
            let (base, p0, sc, (sn, cs)) = (block.base.xy(), ins.insert.xy(), ins.scale, ins.rotation.sin_cos());
            let place = |p: Vec2| {
                let q = Vec2::new((p.x - base.x) * sc.x, (p.y - base.y) * sc.y);
                Vec2::new(p0.x + q.x * cs - q.y * sn, p0.y + q.x * sn + q.y * cs)
            };
            let k = sc.x.abs().max(sc.y.abs());
            let lines: Vec<(Vec2, Vec2)> = block
                .entities
                .iter()
                .take(64)
                .flat_map(|be| match &be.kind {
                    EntityKind::Line(l) => vec![(place(l.a.xy()), place(l.b.xy()))],
                    EntityKind::LwPolyline(p) => p.vertices.windows(2).map(|w| (place(w[0].p), place(w[1].p))).collect(),
                    _ => Vec::new(),
                })
                .collect();
            callout = block.entities.iter().take(64).filter_map(|be| crate::sheet_reader::round_shape(&be.kind)).any(|(c, r)| {
                let (c, r) = (place(Vec2::new(c[0], c[1])), r * k);
                in_bubble(c, r) && split(c, r, &lines)
            });
        }
        let boxed = frames.iter().any(|(lo, hi, _)| {
            let (bw, bh) = (hi.x - lo.x, hi.y - lo.y);
            mid.x > lo.x
                && mid.x < hi.x
                && mid.y > lo.y
                && mid.y < hi.y
                && bw >= 0.5 * w
                && bw <= w + 3.0 * h
                && bh >= h
                && bh <= 3.0 * h
                && !boxes.iter().any(|(a, b)| a.dist(*lo) < 1e-6 && b.dist(*hi) < 1e-6)
        });
        if callout || boxed {
            out.insert(j);
        }
    }
    out
}

/// Whether the air device tag `i` says it stands for several devices: `TYP` (typical) in its
/// own lettering or in a line of its stack (`TYP`, `(TYP OF 4)`, `TYP. 3 PLACES`).
fn tag_says_several(texts: &[(String, Vec2, String, f64)], i: usize) -> bool {
    let Some((_, at, _, h)) = texts.get(i) else { return false };
    let h = h.max(1e-6);
    texts.iter().any(|(t, p, _, oh)| {
        let typ = t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphabetic()).any(|w| w == "TYP" || w == "TYPICAL");
        typ && (oh - h).abs() <= 0.5 * h && (p.y - at.y).abs() <= 4.0 * h && p.x > at.x - 10.0 * h && p.x < at.x + 12.0 * h
    })
}

/// The most inserts whose blocks [`insert_geometry`] looks into.
const MAX_INSERTS: usize = 20_000;

/// Whether `block` is a symbol a PDF import made of a drawing repeated on the page.
fn is_pdf_symbol(block: &str) -> bool {
    block.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("PDF-SYM"))
}

/// The closed four-sided boxes (with their block's name) and straight lines of each picked
/// (`pick(layer, block)`) model-space insert's block, where the insert puts them (one level deep; arrays and blocks of more than 64 objects are left
/// out: a symbol is a few strokes).
fn insert_geometry(d: &Drawing, pick: &dyn Fn(&cadaddy_doc::Entity, &str) -> bool) -> (Vec<(Vec2, Vec2, String, cadaddy_doc::Handle)>, Vec<LineSeg>) {
    let (mut rects, mut lines) = (Vec::new(), Vec::new());
    for e in d.model.iter() {
        let EntityKind::Insert(ins) = &e.kind else { continue };
        if rects.len() >= MAX_INSERTS || lines.len() >= MAX_SEGS {
            break;
        }
        if ins.cols > 1 || ins.rows > 1 || !pick(e, &ins.block) {
            continue;
        }
        let Some(block) = d.block(&ins.block) else { continue };
        if block.entities.len() > 64 {
            continue;
        }
        let (base, at, sc, (sn, cs)) = (block.base.xy(), ins.insert.xy(), ins.scale, ins.rotation.sin_cos());
        let place = |p: Vec2| {
            let q = Vec2::new((p.x - base.x) * sc.x, (p.y - base.y) * sc.y);
            Vec2::new(at.x + q.x * cs - q.y * sn, at.y + q.x * sn + q.y * cs)
        };
        let layer = e.common.layer.to_string();
        let screened = crate::sheet_reader::screened(d, e);
        for be in block.entities.iter() {
            match &be.kind {
                EntityKind::Line(l) => {
                    let (a, b) = (place(l.a.xy()), place(l.b.xy()));
                    if a.is_finite() && b.is_finite() && a.dist(b) > 1e-9 {
                        lines.push(LineSeg { a, b, layer: layer.clone(), screened });
                    }
                }
                EntityKind::LwPolyline(p) => {
                    let pts: Vec<Vec2> = p.vertices.iter().map(|v| place(v.p)).collect();
                    if !pts.iter().all(|q| q.is_finite()) {
                        continue;
                    }
                    if let Some((lo, hi)) = as_box(&pts, p.closed).or_else(|| outline_box(&pts, p.closed)) {
                        rects.push((lo, hi, ins.block.clone(), e.handle));
                    }
                    let n = pts.len();
                    let m = if p.closed { n } else { n.saturating_sub(1) };
                    for i in 0..m {
                        if let (Some(&a), Some(&b)) = (pts.get(i), pts.get((i + 1) % n.max(1)))
                            && a.dist(b) > 1e-9
                        {
                            lines.push(LineSeg { a, b, layer: layer.clone(), screened });
                        }
                    }
                }
                _ => {}
            }
        }
    }
    (rects, lines)
}

/// The box a polyline starts with: four corners of an upright rectangle, closed by the flag
/// (four points) or by coming back to the first (a PDF path drawn `m l l l l`, which may go on
/// past it, as a diffuser's box carries on into its diagonal).
fn as_box(pts: &[Vec2], closed: bool) -> Option<(Vec2, Vec2)> {
    let c = pts.get(..4)?;
    let size = c.windows(2).map(|w| w[0].dist(w[1])).fold(0.0, f64::max);
    let tol = (size * 0.02).max(1e-9);
    let first = *c.first()?;
    let shut = (closed && pts.len() == 4) || pts.get(4).is_some_and(|p| p.dist(first) <= tol);
    if !shut {
        return None;
    }
    // Each side is level or plumb, and they take turns.
    let mut flats = Vec::with_capacity(4);
    for i in 0..4 {
        let (a, b) = (*c.get(i)?, *c.get((i + 1) % 4)?);
        let (flat, tall) = ((a.y - b.y).abs() <= tol, (a.x - b.x).abs() <= tol);
        if flat == tall {
            return None;
        }
        flats.push(flat);
    }
    if flats.windows(2).any(|w| w[0] == w[1]) {
        return None;
    }
    let lo = Vec2::new(c.iter().map(|q| q.x).fold(f64::INFINITY, f64::min), c.iter().map(|q| q.y).fold(f64::INFINITY, f64::min));
    let hi = Vec2::new(c.iter().map(|q| q.x).fold(f64::NEG_INFINITY, f64::max), c.iter().map(|q| q.y).fold(f64::NEG_INFINITY, f64::max));
    (hi.x - lo.x > tol && hi.y - lo.y > tol).then_some((lo, hi))
}

/// Lines along a box's side within this share of its size inside it frame it (a double line).
const FRAME_SHARE: f64 = 0.12;
/// Least share of its outline a box drawn in pieces must draw, and of each of its sides.
const OUTLINE_SHARE: f64 = 0.7;
const OUTLINE_SIDE_SHARE: f64 = 0.25;

/// The box a path draws round its outline, level and plumb strokes only, every one on the box's
/// sides, going back over itself or leaving gaps (a PDF path drawing a diffuser's frame, its
/// neck's opening left in one side): most of the outline and some of each side drawn.
fn outline_box(pts: &[Vec2], closed: bool) -> Option<(Vec2, Vec2)> {
    if pts.len() < 4 || pts.len() > 64 || !pts.iter().all(|p| p.is_finite()) {
        return None;
    }
    let lo = Vec2::new(pts.iter().map(|q| q.x).fold(f64::INFINITY, f64::min), pts.iter().map(|q| q.y).fold(f64::INFINITY, f64::min));
    let hi = Vec2::new(pts.iter().map(|q| q.x).fold(f64::NEG_INFINITY, f64::max), pts.iter().map(|q| q.y).fold(f64::NEG_INFINITY, f64::max));
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    let tol = 0.02 * w.max(h);
    if !(w > 0.0 && h > 0.0) || w.min(h) < 0.2 * w.max(h) {
        return None;
    }
    // Each side's drawn stretches (bottom, top, left, right), along it.
    let mut sides: [Vec<(f64, f64)>; 4] = Default::default();
    let n = pts.len();
    let m = if closed { n } else { n - 1 };
    for i in 0..m {
        let (Some(&a), Some(&b)) = (pts.get(i), pts.get((i + 1) % n)) else { continue };
        if a.dist(b) <= tol {
            continue;
        }
        let side = if (a.y - b.y).abs() <= tol {
            if (a.y - lo.y).abs() <= tol {
                0
            } else if (a.y - hi.y).abs() <= tol {
                1
            } else {
                return None;
            }
        } else if (a.x - b.x).abs() <= tol {
            if (a.x - lo.x).abs() <= tol {
                2
            } else if (a.x - hi.x).abs() <= tol {
                3
            } else {
                return None;
            }
        } else {
            return None;
        };
        let (u, v) = if side < 2 { (a.x.min(b.x), a.x.max(b.x)) } else { (a.y.min(b.y), a.y.max(b.y)) };
        sides.get_mut(side)?.push((u, v));
    }
    let drawn = |spans: &mut Vec<(f64, f64)>| -> f64 {
        spans.sort_by(|p, q| p.0.total_cmp(&q.0));
        let (mut total, mut end) = (0.0, f64::NEG_INFINITY);
        for &(u, v) in spans.iter() {
            let from = u.max(end);
            if v > from {
                total += v - from;
            }
            end = end.max(v);
        }
        total
    };
    let mut total = 0.0;
    for (k, spans) in sides.iter_mut().enumerate() {
        let len = if k < 2 { w } else { h };
        let got = drawn(spans);
        if got < OUTLINE_SIDE_SHARE * len {
            return None;
        }
        total += got;
    }
    (total >= OUTLINE_SHARE * 2.0 * (w + h)).then_some((lo, hi))
}

/// The largest side of an air device's box (drawing units of a sheet read in building inches).
const MAX_DEVICE_SIDE: f64 = 200.0;
/// Boxes whose corners lie within this share of their diagonal of each other are one box.
const BOX_SAME_SHARE: f64 = 0.03;
/// Least share of each of its sides a box drawn in loose pieces draws.
const LOOSE_SIDE_SHARE: f64 = 0.5;
/// A side drawn over less than this share of its length has gaps; every side with gaps: a dashed
/// outline (one side open is a device's neck or a symbol's style).
const DASHED_SIDE_SHARE: f64 = 0.95;
/// The most level and plumb pieces [`boxes_of_pieces`] joins, the most corners it pairs, the
/// most boxes it gives and the most candidate corners it tries from each corner (hostile input).
const MAX_BOX_PIECES: usize = 60_000;
const MAX_BOX_CORNERS: usize = 60_000;
const MAX_LOOSE_BOXES: usize = 5_000;
const BOX_TRIES: usize = 4;

/// The upright boxes drawn in loose pieces among `lines`: each corner a level and a plumb piece
/// meeting end to end (one path or two lines) or one ending on the other (a box between two
/// longer lines), each side drawn over at least [`LOOSE_SIDE_SHARE`] of its length by pieces
/// that lie on it; with whether it is dashed (every side drawn under [`DASHED_SIDE_SHARE`]).
/// Sides up to `max_side`, neither under a fifth of the other.
fn boxes_of_pieces(lines: &[&LineSeg], max_side: f64) -> Vec<(Vec2, Vec2, bool)> {
    // Level pieces as (from, to, at) along x at height `at`; plumb ones along y at x `at`.
    let (mut flat, mut tall): (Vec<(f64, f64, f64)>, Vec<(f64, f64, f64)>) = (Vec::new(), Vec::new());
    for s in lines {
        let d = s.b - s.a;
        let len = d.len();
        if !(len.is_finite() && len > 0.0 && len <= max_side) {
            continue;
        }
        if d.y.abs() <= 0.02 * len {
            flat.push((s.a.x.min(s.b.x), s.a.x.max(s.b.x), (s.a.y + s.b.y) * 0.5));
        } else if d.x.abs() <= 0.02 * len {
            tall.push((s.a.y.min(s.b.y), s.a.y.max(s.b.y), (s.a.x + s.b.x) * 0.5));
        }
        if flat.len() + tall.len() >= MAX_BOX_PIECES {
            break;
        }
    }
    if flat.is_empty() || tall.is_empty() {
        return Vec::new();
    }
    flat.sort_by(|a, b| a.2.total_cmp(&b.2));
    tall.sort_by(|a, b| a.2.total_cmp(&b.2));
    // The plumb pieces' ends by x: (x, y, goes up from it, length).
    let mut tall_ends: Vec<(f64, f64, bool, f64)> = tall.iter().flat_map(|&(y0, y1, x)| [(x, y0, true, y1 - y0), (x, y1, false, y1 - y0)]).collect();
    tall_ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Corners: a level and a plumb piece meeting end to end, or one ending on the other (a box
    // drawn between two longer lines, a device in a chase). Each kind (by the way its level
    // piece goes, right or left, and its plumb piece, up or down) with its shorter leg's length.
    let (mut bottom_left, mut bottom_right, mut top_left, mut top_right): (Vec<Corner>, Vec<Corner>, Vec<Corner>, Vec<Corner>) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut count = 0usize;
    let mut corner = |at: Vec2, right: bool, up: bool, leg: f64| {
        let c = Corner { at, leg };
        match (right, up) {
            (true, true) => bottom_left.push(c),
            (false, true) => bottom_right.push(c),
            (true, false) => top_left.push(c),
            (false, false) => top_right.push(c),
        }
        count += 1;
        count < MAX_BOX_CORNERS
    };
    'pieces: for &(x0, x1, y) in &flat {
        let lf = x1 - x0;
        for (x, right) in [(x0, true), (x1, false)] {
            let tol = 0.1 * lf;
            let from = tall_ends.partition_point(|e| e.0 < x - tol);
            for &(tx, ty, up, lt) in tall_ends.iter().skip(from).take_while(|e| e.0 <= x + tol) {
                let leg = lf.min(lt);
                if (tx - x).abs() <= 0.1 * leg && (ty - y).abs() <= 0.1 * leg && !corner(Vec2::new(x, y), right, up, leg) {
                    break 'pieces;
                }
            }
            // The level piece ending on a plumb one that goes on past it, both ways.
            let from = tall.partition_point(|t| t.2 < x - tol);
            for &(y0, y1, _) in tall.iter().skip(from).take_while(|t| t.2 <= x + tol) {
                if y > y0 + tol && y < y1 - tol && (!corner(Vec2::new(x, y), right, true, lf) || !corner(Vec2::new(x, y), right, false, lf)) {
                    break 'pieces;
                }
            }
        }
    }
    // A plumb piece ending on a level one that goes on past it, both ways.
    'ends: for &(x, y, up, lt) in &tall_ends {
        let tol = 0.1 * lt;
        let from = flat.partition_point(|f| f.2 < y - tol);
        for &(x0, x1, _) in flat.iter().skip(from).take_while(|f| f.2 <= y + tol) {
            if x > x0 + tol && x < x1 - tol && (!corner(Vec2::new(x, y), true, up, lt) || !corner(Vec2::new(x, y), false, up, lt)) {
                break 'ends;
            }
        }
    }
    // Rows (by y, then x) for the corners found along a side, columns (by x) for those up one.
    let by_row = |v: &mut Vec<Corner>| v.sort_by(|a, b| a.at.y.total_cmp(&b.at.y).then(a.at.x.total_cmp(&b.at.x)));
    by_row(&mut bottom_right);
    by_row(&mut top_right);
    top_left.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    // How much of the line from `a` to `b` at `at` the `pieces` (sorted by `at`) draw, lying on
    // it (a longer line drawing it over its length).
    let drawn = |pieces: &[(f64, f64, f64)], at: f64, a: f64, b: f64, tol: f64| -> f64 {
        let from = pieces.partition_point(|p| p.2 < at - tol);
        let mut spans: Vec<(f64, f64)> = pieces
            .iter()
            .skip(from)
            .take_while(|p| p.2 <= at + tol)
            .filter(|(u, v, _)| *v > a + tol && *u < b - tol)
            .map(|(u, v, _)| (u.max(a), v.min(b)))
            .take(256)
            .collect();
        spans.sort_by(|p, q| p.0.total_cmp(&q.0));
        let (mut total, mut end) = (0.0, f64::NEG_INFINITY);
        for (u, v) in spans {
            let from = u.max(end);
            if v > from {
                total += v - from;
            }
            end = end.max(v);
        }
        total
    };
    let mut out: Vec<(Vec2, Vec2, bool)> = Vec::new();
    let mut work = 0usize;
    'corners: for bl in &bottom_left {
        let (p, tol) = (bl.at, 0.1 * bl.leg);
        // The bottom-right corners along its row, nearest first.
        let from = bottom_right.partition_point(|c| c.at.y < p.y - tol);
        let mut rights: Vec<Vec2> = bottom_right
            .iter()
            .skip(from)
            .take_while(|c| c.at.y <= p.y + tol)
            .map(|c| c.at)
            .filter(|q| q.x > p.x && q.x <= p.x + max_side)
            .take(64)
            .collect();
        rights.sort_by(|a, b| a.x.total_cmp(&b.x));
        rights.truncate(BOX_TRIES);
        // The top-left corners up its column, nearest first.
        let from = top_left.partition_point(|c| c.at.x < p.x - tol);
        let mut ups: Vec<Vec2> = top_left
            .iter()
            .skip(from)
            .take_while(|c| c.at.x <= p.x + tol)
            .map(|c| c.at)
            .filter(|q| q.y > p.y && q.y <= p.y + max_side)
            .take(64)
            .collect();
        ups.sort_by(|a, b| a.y.total_cmp(&b.y));
        ups.truncate(BOX_TRIES);
        for br in &rights {
            for tl in &ups {
                work += 1;
                if work > MAX_BOX_CORNERS * BOX_TRIES {
                    break 'corners;
                }
                let (w, h) = (br.x - p.x, tl.y - p.y);
                let t = 0.03 * w.max(h);
                if w.min(h) < 0.2 * w.max(h) || (br.y - p.y).abs() > t || (tl.x - p.x).abs() > t {
                    continue;
                }
                let from = top_right.partition_point(|c| c.at.y < tl.y - t);
                if !top_right.iter().skip(from).take_while(|c| c.at.y <= tl.y + t).any(|c| (c.at.x - br.x).abs() <= t) {
                    continue;
                }
                let (lo, hi) = (Vec2::new(p.x, p.y), Vec2::new(br.x, tl.y));
                let shares = [
                    drawn(&flat, lo.y, lo.x, hi.x, t) / w,
                    drawn(&flat, hi.y, lo.x, hi.x, t) / w,
                    drawn(&tall, lo.x, lo.y, hi.y, t) / h,
                    drawn(&tall, hi.x, lo.y, hi.y, t) / h,
                ];
                if shares.iter().any(|s| *s < LOOSE_SIDE_SHARE) {
                    continue;
                }
                let same = BOX_SAME_SHARE * (hi - lo).len();
                if !out.iter().any(|(a, b, _)| a.dist(lo) <= same && b.dist(hi) <= same) {
                    out.push((lo, hi, shares.iter().all(|s| *s < DASHED_SIDE_SHARE)));
                    if out.len() >= MAX_LOOSE_BOXES {
                        break 'corners;
                    }
                }
                // The smallest box from this corner.
                continue 'corners;
            }
        }
    }
    out
}

/// A corner of a box drawn in loose pieces ([`boxes_of_pieces`]): where its two pieces meet,
/// and the shorter one's length.
#[derive(Clone, Copy, Debug)]
struct Corner {
    at: Vec2,
    leg: f64,
}

/// Whether the strokes inside a box (`lo..hi`) frame a smaller box in it: level strokes at two
/// heights and plumb ones at two places (pieces of them: a neck's opening may break a side), the
/// frame a diffuser's face draws inside its outline.
fn inner_frame(internal: &[&&LineSeg], lo: Vec2, hi: Vec2) -> bool {
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    let (mut ys, mut xs): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    for l in internal {
        let d = l.b - l.a;
        if d.y.abs() <= 0.02 * h && d.x.abs() >= 0.1 * w {
            ys.push((l.a.y + l.b.y) / 2.0);
        } else if d.x.abs() <= 0.02 * w && d.y.abs() >= 0.1 * h {
            xs.push((l.a.x + l.b.x) / 2.0);
        }
    }
    let spread = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max) - v.iter().copied().fold(f64::INFINITY, f64::min);
    xs.len() >= 2 && ys.len() >= 2 && spread(&xs) >= 0.2 * w && spread(&ys) >= 0.2 * h
}

/// The most air devices read on one sheet.
const MAX_TERMINALS: usize = 5_000;

/// How far `p` is outside the box `lo..hi` (0 inside).
fn box_gap(p: Vec2, lo: Vec2, hi: Vec2) -> f64 {
    let dx = (lo.x - p.x).max(p.x - hi.x).max(0.0);
    let dy = (lo.y - p.y).max(p.y - hi.y).max(0.0);
    dx.hypot(dy)
}

/// For each box, how many boxes of the same size sit within half its size of it: the
/// neighbours a cell of a repeated pattern has.
fn pattern_neighbours(boxes: &[(Vec2, Vec2)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| {
        let (ka, kb) = (boxes.get(a).map_or(0.0, |x| x.0.x), boxes.get(b).map_or(0.0, |x| x.0.x));
        ka.total_cmp(&kb)
    });
    let mut count = vec![0usize; boxes.len()];
    for (k, &i) in order.iter().enumerate() {
        let Some(&(lo, hi)) = boxes.get(i) else { continue };
        let (w, h) = (hi.x - lo.x, hi.y - lo.y);
        let gap = w.max(h) * 0.5;
        for &j in order.iter().skip(k + 1) {
            let Some(&(lo2, hi2)) = boxes.get(j) else { continue };
            if lo2.x > hi.x + gap {
                break;
            }
            let (w2, h2) = (hi2.x - lo2.x, hi2.y - lo2.y);
            if (w2 - w).abs() > 0.1 * w.max(w2) || (h2 - h).abs() > 0.1 * h.max(h2) {
                continue;
            }
            let dx = (lo2.x - hi.x).max(lo.x - hi2.x).max(0.0);
            let dy = (lo2.y - hi.y).max(lo.y - hi2.y).max(0.0);
            // Beside it (not overlapping it, as a frame inside a diffuser does).
            let overlaps = lo2.x < hi.x && lo.x < hi2.x && lo2.y < hi.y && lo.y < hi2.y;
            if !overlaps && dx <= gap && dy <= gap {
                if let Some(c) = count.get_mut(i) {
                    *c += 1;
                }
                if let Some(c) = count.get_mut(j) {
                    *c += 1;
                }
            }
        }
    }
    count
}

/// Whether `t` is an air device's tag: a type mark (`CD-1`, `RG2`, `SD-1A`) or an airflow
/// (`150 CFM`).
pub(crate) fn is_terminal_tag(t: &str) -> bool {
    let t = t.trim().to_ascii_uppercase();
    if t.len() > 40 {
        return false;
    }
    if t.contains("CFM") {
        return t.chars().any(|c| c.is_ascii_digit());
    }
    let letters: String = t.chars().take_while(char::is_ascii_uppercase).collect();
    let rest = t.get(letters.len()..).unwrap_or("");
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let tail = rest.get(digits..).unwrap_or("");
    (1..=3).contains(&letters.len())
        && (1..=2).contains(&digits)
        && tail.len() <= 1
        && tail.chars().all(|c| c.is_ascii_uppercase())
        && !crate::wordrules::words("equipment.marks").contains(&letters.as_str())
}

// ---- Equipment detection ---------------------------------------------------

/// Detect equipment boxes (AHU, VAV, RTU, PTAC, EF) from EQUIP layer or any layer.
#[cfg(test)]
fn detect_equipment(d: &Drawing, all_layers: bool, pdf_filter: bool) -> Vec<DetectedEquipment> {
    detect_units_and_controls(d, all_layers, pdf_filter).0
}

/// What [`detect_units_and_controls`] reads besides the units: the controls their tags label,
/// and the boxes those tags are by (a duct drop's, a sensor's frame), which are no unit but
/// still no duct's sides and still the place ducts end at.
type ControlsRead = (Vec<DetectedControl>, Vec<DetectedEquipment>);

/// The units [`detect_equipment`] finds, and the controls their tags label instead (a tag
/// printed by a sensor's or a thermostat's mark names the unit that control serves: the control
/// is read, serving it, and no unit is built there, Q6897), with the boxes by those tags.
fn detect_units_and_controls(d: &Drawing, all_layers: bool, pdf_filter: bool) -> (Vec<DetectedEquipment>, ControlsRead) {
    let mut equipment = Vec::new();
    let mut controls: Vec<DetectedControl> = Vec::new();
    let mut by_controls: Vec<DetectedEquipment> = Vec::new();
    // Each of those boxes: its control's tag (index in `texts`), the gap to it, its area.
    let mut by_named: Vec<(usize, f64, f64)> = Vec::new();
    // The screened background's words are the architecture's (room names): no unit's tag. Its
    // boxes may be units the trade tags (an exhaust fan the architecture draws).
    let bg = all_layers && screened_background(d);
    let mut equip_rects = if all_layers && pdf_filter {
        rectangles_filtered(d, &|e| is_pdf_mep_line(&e.common.layer))
    } else if all_layers {
        rectangles_filtered(d, &|e| !is_content_exclude(&e.common.layer))
    } else {
        rectangles(d, "EQUIP")
    };
    if all_layers {
        // A print's box is often a path drawn back to its start without being closed.
        for e in d.model.iter() {
            let EntityKind::LwPolyline(p) = &e.kind else { continue };
            let wanted = if pdf_filter { is_pdf_mep_line(&e.common.layer) } else { !is_content_exclude(&e.common.layer) };
            if !wanted || p.closed || p.vertices.len() != 5 || equip_rects.len() >= MAX_INSERTS {
                continue;
            }
            let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
            if let Some((lo, hi)) = as_box(&pts, false) {
                equip_rects.push((lo, hi, e.common.layer.to_string()));
            }
        }
    }
    let texts = pen_texts(d, bg);

    // A unit is a small part of its sheet: a box over a third of the drawing across is a frame,
    // a room or a view's border, whatever lettering is in it.
    let ext = d.extents(&cadaddy_doc::Space::Model);
    let sheet_span = (ext.max.x - ext.min.x).max(ext.max.y - ext.min.y);
    // Each box taken for a unit: its tag (index in `texts`), how far the tag is from the box (0
    // inside it), its area.
    let mut named: Vec<(usize, f64, f64)> = Vec::new();
    for (min, max, _) in &equip_rects {
        let w = max.x - min.x;
        let h = max.y - min.y;
        if w < 2.0 || h < 2.0 {
            continue;
        }
        if all_layers && sheet_span.is_finite() && sheet_span > 0.0 && w.max(h) > sheet_span / 3.0 {
            continue;
        }
        // Nor is a long strip: a duct drawn as a closed outline is many times longer than wide.
        if all_layers && w.max(h) > UNIT_ASPECT_MAX * w.min(h) {
            continue;
        }

        // Find the nearest text label for this equipment.
        let reach = w.max(h) * 3.0;
        let center = (*min + *max) * 0.5;
        // A room's name (`AHU ROOM 907`, `AHU` over `908`) is no unit's tag.
        let tag = texts
            .iter()
            .enumerate()
            .filter(|(j, (t, at, layer, _))| {
                // A print's own layers name its lettering as they like (`M-ANNO-TEXT`): on a
                // sheet of any layer every word of the pen that names a unit is a candidate (the
                // nearest word may be a duct's size tag).
                (layer.eq_ignore_ascii_case("TEXT") || layer.eq_ignore_ascii_case("EQUIP") || (all_layers && names_a_unit(t)))
                    && at.dist(center) < reach
                    && !t.split_whitespace().any(|w| w.eq_ignore_ascii_case("ROOM"))
                    && !names_a_room(&texts, *j)
            })
            .min_by(|(_, (_, a, _, _)), (_, (_, b, _, _))| a.dist(center).total_cmp(&b.dist(center)));

        let (tag_text, kind) = match tag {
            Some((j, (t, _, _, _))) => {
                let up = t.to_ascii_uppercase();
                // A `word:` entry is a whole word of the tag, any other a part of it.
                let has = |w: &str| match w.strip_prefix("word:") {
                    Some(word) => is_equip_word(&up, word),
                    None => up.contains(w),
                };
                let k = if let Some(r) = crate::wordrules::first_rule("equipment.tag_kind", has) {
                    r.value
                } else if all_layers {
                    // In all_layers mode, skip rectangles without recognisable equipment tags
                    continue;
                } else {
                    "unknown"
                };
                // The tag of a control (`RTU-1` by a sensor's `S`) labels that control, not the
                // box by it (a duct drop, the sensor's own frame).
                if all_layers && let Some(c) = control_of(&texts, j) {
                    push_control(&mut controls, c);
                    if by_controls.len() < MAX_CONTROLS {
                        let tag_at = texts.get(j).map_or(center, |x| x.1);
                        by_named.push((j, box_gap(tag_at, *min, *max), w * h));
                        by_controls.push(DetectedEquipment { kind: k.to_string(), tag: t.clone(), min: *min, max: *max, confidence: 0.7 });
                    }
                    continue;
                }
                // Its letters with its number printed under them (`AHU` over `1`) are the
                // whole tag, as the text-only reading below takes them: one tag, not two.
                let t = match stacked_number(&texts, j) {
                    Some((n, _)) => format!("{}-{n}", t.trim().trim_end_matches(['-', ' '])),
                    None => t.clone(),
                };
                // The mark without the quotes or brackets it is lettered in (`"WH1"` is WH1,
                // Q6876): the unit its schedule lists, never a second one.
                (cadaddy_walk3d::marks::bare_mark(&t).to_string(), k.to_string())
            }
            None => continue,
        };

        let tag_at = tag.map(|(_, (_, at, _, _))| *at).unwrap_or(center);
        named.push((tag.map_or(usize::MAX, |(j, _)| j), box_gap(tag_at, *min, *max), w * h));
        equipment.push(DetectedEquipment { kind, tag: tag_text, min: *min, max: *max, confidence: 0.7 });
    }
    // On a sheet of any layer one tag names one unit: the box it is in, else the nearest (the
    // smallest of those). The rooms and the outlines around a unit are no units of its tag.
    if all_layers {
        let keep = one_box_per_tag(&named);
        let mut i = 0;
        equipment.retain(|_| {
            let k = keep.get(i).copied().unwrap_or(true);
            i += 1;
            k
        });
        // So for a control's tag: the one box it labels (the drop it is printed by).
        let keep = one_box_per_tag(&by_named);
        let mut i = 0;
        by_controls.retain(|_| {
            let k = keep.get(i).copied().unwrap_or(true);
            i += 1;
            k
        });
    }

    // In all_layers mode, also detect equipment from text tags alone (no rectangle required).
    // Equipment schedules on mechanical drawings list tags like "FCU-1", "RTU-1", "AHU-1".
    if all_layers {
        let equip_re = |t: &str| -> Option<(&str, String)> {
            let up = t.to_ascii_uppercase();
            let tag = t.trim().to_string();
            crate::wordrules::first_rule("equipment.tag_prefix_kind", |w| up.starts_with(w)).map(|r| (r.value, tag))
        };
        // Lettering many times the sheet's usual height is a title or a misread glyph, no tag.
        let mut heights: Vec<f64> = texts.iter().map(|t| t.3).filter(|h| h.is_finite() && *h > 0.0).collect();
        heights.sort_by(f64::total_cmp);
        let usual = heights.get(heights.len() / 2).copied().unwrap_or(f64::INFINITY);
        for (i, (text, at, _, height)) in texts.iter().enumerate() {
            if *height > TAG_HEIGHT_MAX * usual {
                continue;
            }
            // A unit's mark is numbered (`RTU-2`, `EF 1`): a legend's line naming the kind
            // (`VAV TERMINAL UNIT`) or defining the abbreviation (`AHU = AIR HANDLING UNIT`) is
            // no unit on the plan.
            let marked = text.chars().any(|c| c.is_ascii_digit()) && !text.contains('=') && text.split_whitespace().count() <= 3;
            if !marked && stacked_number(&texts, i).is_none() {
                continue;
            }
            if let Some((kind, tag)) = equip_re(text) {
                // A unit's tag with a control's mark on its line (`FCU-7 T`: the thermostat of
                // FCU-7) labels that control, not the unit.
                if let Some(c) = control_of(&texts, i) {
                    push_control(&mut controls, c);
                    continue;
                }
                if names_a_room(&texts, i) || text.split_whitespace().any(|w| w.eq_ignore_ascii_case("ROOM")) {
                    continue;
                }
                // A tag stacked in two lines (`FCU` over `7`) is the whole tag.
                let (tag, at) = match stacked_number(&texts, i) {
                    Some((n, mid)) => (format!("{}-{n}", tag.trim_end_matches(['-', ' '])), mid),
                    None => (tag, *at),
                };
                // Don't duplicate if we already found this tag from a rectangle.
                if equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&tag)) {
                    continue;
                }
                // Create a virtual equipment box centred on the text.
                let half = height.max(0.1) * 5.0; // rough box size from text height
                equipment.push(DetectedEquipment {
                    kind: kind.to_string(),
                    tag,
                    min: Vec2::new(at.x - half, at.y - half),
                    max: Vec2::new(at.x + half, at.y + half),
                    confidence: 0.5,
                });
            }
        }
    }

    (equipment, (controls, by_controls))
}

/// Which of the boxes `named` (each: its tag's index, the gap to its tag, its area) its tag names:
/// the box it is in, else the nearest (the smallest of those); one box per tag.
fn one_box_per_tag(named: &[(usize, f64, f64)]) -> Vec<bool> {
    named
        .iter()
        .enumerate()
        .map(|(i, (j, gap, area))| {
            !named
                .iter()
                .enumerate()
                .any(|(k, (j2, gap2, area2))| k != i && j2 == j && (gap2 < gap || (gap2 == gap && (area2 < area || (area2 == area && k < i)))))
        })
        .collect()
}

/// Most controls read off one sheet (hostile drawings).
const MAX_CONTROLS: usize = 2_000;

/// `c` into `controls`, once: the same control's mark read again (by another box, by a second
/// unit's tag printed at it) is the same control, serving each unit named (`FCU-1, FCU-2`).
fn push_control(controls: &mut Vec<DetectedControl>, c: DetectedControl) {
    if let Some(o) = controls.iter_mut().find(|o| o.at.dist(c.at) < 1e-6 && o.mark.eq_ignore_ascii_case(&c.mark)) {
        if !o.serves.split(", ").any(|s| s.eq_ignore_ascii_case(&c.serves)) && o.serves.len() < 200 {
            o.serves = format!("{}, {}", o.serves, c.serves);
        }
        return;
    }
    if controls.len() < MAX_CONTROLS {
        controls.push(c);
    }
}

/// The control the text `i` (a unit's tag) labels ([`labels_a_control`]): its kind by its mark
/// (`equipment.control_kinds`), the mark, the unit it serves (the tag's first word) and where
/// the mark is printed.
fn control_of(texts: &[(String, Vec2, String, f64)], i: usize) -> Option<DetectedControl> {
    let (t, _, _, _) = texts.get(i)?;
    let (mark, mark_at) = control_mark(texts, i)?;
    // The unit: the tag's first word that names one (never a control's own mark, `T`).
    let serves = t.split_whitespace().next()?.trim().to_string();
    if !names_a_unit(&serves) && crate::wordrules::first_rule("equipment.tag_prefix_kind", |w| serves.to_ascii_uppercase().starts_with(w)).is_none() {
        return None;
    }
    let up = mark.to_ascii_uppercase();
    let kind = crate::wordrules::first_rule("equipment.control_kinds", |w| w.eq_ignore_ascii_case(&up)).map_or("control", |r| r.value);
    Some(DetectedControl { kind: kind.to_string(), mark, serves, at: mark_at })
}

/// A unit's box this many times its kind's usual size (either way) is something else's outline
/// its tag was read by (a hood's, a room's).
const OVERSIZE_BOX: f64 = 2.0;

/// The tallest a unit's tag is, in the sheet's usual lettering heights.
const TAG_HEIGHT_MAX: f64 = 4.0;
/// A unit's outline is at most this many times longer than wide (a rooftop unit, an air handler,
/// a fan); a longer box is a duct's outline.
const UNIT_ASPECT_MAX: f64 = 6.0;

/// The control mark the text `i` (a unit's tag) labels, and where it is printed, when the tag
/// names the unit a control is for: a control's mark after the tag in the same text (`FCU-7 T`),
/// or a text that is only a control's mark on its line, just before or after it, or right over
/// or under it (the nearest such).
fn control_mark(texts: &[(String, Vec2, String, f64)], i: usize) -> Option<(String, Vec2)> {
    let (t, at, _, h) = texts.get(i)?;
    let h = h.max(1e-6);
    // (the controls' marks: rules data, `equipment.control_marks`)
    let control = |w: &str| crate::wordrules::words("equipment.control_marks").iter().any(|m| m.eq_ignore_ascii_case(w.trim()));
    if let Some(w) = t.split_whitespace().skip(1).find(|w| control(w)) {
        return Some((w.trim().to_ascii_uppercase(), *at));
    }
    let width = 0.7 * h * t.trim().chars().count() as f64;
    texts
        .iter()
        .enumerate()
        .filter(|(j, (o, p, _, oh))| {
            if *j == i || !control(o) || (*oh - h).abs() > 0.5 * h {
                return false;
            }
            let (dx, dy) = (p.x - at.x, p.y - at.y);
            let beside = dy.abs() < 0.6 * h && dx > -3.0 * h && dx < width + 3.0 * h;
            let stacked = dx.abs() < width.max(h) && dy.abs() < 3.0 * h;
            beside || stacked
        })
        .min_by(|a, b| a.1.1.dist(*at).total_cmp(&b.1.1.dist(*at)))
        .map(|(_, (o, p, _, _))| (o.trim().to_ascii_uppercase(), *p))
}

/// A tag printed as its code over its number (`FCU` with `3` under it): the number, and the
/// point between the two. A unit's number has one or two digits.
fn stacked_number(texts: &[(String, Vec2, String, f64)], i: usize) -> Option<(String, Vec2)> {
    under(texts, i, &|v: &str| numbered(v, 1, 2))
}

/// Whether the text `i` is a room's name: its room number (three or four digits) printed under
/// it (`AHU` over `908` names the room the units stand in, not a unit).
fn names_a_room(texts: &[(String, Vec2, String, f64)], i: usize) -> bool {
    under(texts, i, &|v: &str| numbered(v, 3, 4)).is_some()
}

/// Whether `v` is a number of `lo` to `hi` digits, a letter after it allowed (`3`, `12A`).
fn numbered(v: &str, lo: usize, hi: usize) -> bool {
    let v = v.trim();
    let digits = v.chars().take_while(char::is_ascii_digit).count();
    (lo..=hi).contains(&digits) && v.chars().count() <= digits + 1 && v.chars().skip(digits).all(|c| c.is_ascii_uppercase())
}

/// The nearest text `want` takes printed right under the text `i` (a line lower, about as tall,
/// within its width), and the point between the two. Only for a text with no digit of its own.
fn under(texts: &[(String, Vec2, String, f64)], i: usize, want: &dyn Fn(&str) -> bool) -> Option<(String, Vec2)> {
    let (t, at, _, h) = texts.get(i)?;
    if t.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let h = h.max(1e-6);
    let width = 0.7 * h * t.trim().chars().count() as f64;
    texts
        .iter()
        .filter(|(o, p, _, oh)| {
            let dy = at.y - p.y;
            want(o) && (*oh - h).abs() <= 0.5 * h && dy > 0.5 * h && dy < 3.0 * h && p.x > at.x - h && p.x < at.x + width + 0.5 * h
        })
        .min_by(|a, b| a.1.dist(*at).total_cmp(&b.1.dist(*at)))
        .map(|(o, p, _, _)| (o.trim().to_string(), (*at + *p) * 0.5))
}

// ---- Legend reading ---------------------------------------------------------

/// Read legend entries from the LEGEND layer.
fn read_legend(d: &Drawing) -> (Vec<DetectedLegend>, BTreeMap<String, String>) {
    let texts = text_entities(d);
    let legend_texts: Vec<&(String, Vec2, String, f64)> = texts.iter().filter(|(_, _, layer, _)| layer.eq_ignore_ascii_case("LEGEND")).collect();

    let mut legend = Vec::new();
    let mut abbr_map = BTreeMap::new();

    for (text, _, _, _) in &legend_texts {
        // Abbreviation entries: `SA = SUPPLY AIR` or `BOD = BOTTOM OF DUCT`.
        if let Some((left, right)) = text.split_once('=') {
            let left = left.trim().to_ascii_uppercase();
            let right = right.trim();
            if !left.is_empty() && !right.is_empty() {
                // Map the abbreviation back to a system code.
                let system = match right.to_ascii_uppercase() {
                    r if r.contains("SUPPLY AIR") => Some("SA"),
                    r if r.contains("RETURN AIR") => Some("RA"),
                    r if r.contains("EXHAUST AIR") => Some("EA"),
                    r if r.contains("OUTSIDE AIR") => Some("OA"),
                    _ => None,
                };
                if let Some(sys) = system {
                    abbr_map.insert(left.clone(), sys.to_string());
                }
            }
        }
        legend.push(DetectedLegend { symbol: String::new(), text: text.clone() });
    }

    // Also look at TEXT layer for abbreviation blocks.
    let text_layer: Vec<&(String, Vec2, String, f64)> = texts.iter().filter(|(_, _, layer, _)| layer.eq_ignore_ascii_case("TEXT")).collect();

    for (text, _, _, _) in &text_layer {
        if let Some((left, right)) = text.split_once('=') {
            let left = left.trim().to_ascii_uppercase();
            let right = right.trim();
            let system = match right.to_ascii_uppercase() {
                r if r.contains("SUPPLY AIR") => Some("SA"),
                r if r.contains("RETURN AIR") => Some("RA"),
                r if r.contains("EXHAUST AIR") => Some("EA"),
                r if r.contains("OUTSIDE AIR") => Some("OA"),
                _ => None,
            };
            if let Some(sys) = system {
                abbr_map.insert(left, sys.to_string());
            }
        }
    }

    (legend, abbr_map)
}

// ---- Tag attachment --------------------------------------------------------

/// Attach size/height/system tags to the nearest duct run.
/// `scale` is the paper-scale factor (1.0 for building-scale, < 0.5 for paper-scale).
/// `measured`: model units per building inch when a pair's gap is its duct's width (the sheet's
/// own scale, or building scale). On a sheet of any layer a size tag then names only a run as
/// wide as it says (either of its numbers, or its diameter): the nearest pair of lines may be a
/// wall's faces, a unit's outline or the strokes of the tag's own lettering.
fn attach_tags(
    runs: &mut [DuctRun],
    d: &Drawing,
    abbr_map: &BTreeMap<String, String>,
    all_layers: bool,
    scale: f64,
    measured: Option<f64>,
) -> Vec<DetectedTag> {
    let texts = text_entities(d);
    // Each run's drawn width in building inches, and its half width in drawing units, before
    // any tag sets its size.
    let drawn_in: Vec<Option<f64>> = runs.iter().map(|r| measured.filter(|_| all_layers).map(|k| r.width_in / k)).collect();
    let half_drawn: Vec<f64> = runs.iter().map(|r| r.width_in / 2.0).collect();
    let segs = line_segments(d);
    let text_lines: Vec<&LineSeg> =
        if all_layers { segs.iter().collect() } else { segs.iter().filter(|s| s.layer.eq_ignore_ascii_case("TEXT")).collect() };
    let mut detected_tags = Vec::new();

    for (ti, (text, at, layer, text_h)) in texts.iter().enumerate() {
        if !all_layers && !layer.eq_ignore_ascii_case("TEXT") {
            continue;
        }
        let size = parse_size_as(text, all_layers);
        // A grille's, louver's or pipe's size label sizes no duct, however near one it is.
        if size.is_some() && size_label_is_no_ducts(&texts, ti) {
            continue;
        }
        let system = extract_system(text, abbr_map);
        if size.is_none() && system.is_none() {
            // Check for height tag.
            let up = text.to_ascii_uppercase();
            let is_height = ["BOT", "BOD", "CL ", "CL@", "TOP", "TOD", "EL", "AFF", "@"].iter().any(|k| up.contains(k));
            if !is_height {
                continue;
            }
        }

        // Check for leader line to a run. On a sheet of any layer, never a stroke of lettering
        // (its own glyphs start at its insertion point): a line on a lettering layer, or no
        // longer than two letters, leads nowhere.
        let leader_min = if all_layers && text_h.is_finite() && *text_h > 0.0 { 2.0 * text_h } else { 0.0 };
        let leads = |l: &&&LineSeg| {
            (l.a.dist(*at) < 5.0 || l.b.dist(*at) < 5.0) && (!all_layers || (!is_content_exclude(&l.layer) && l.a.dist(l.b) > leader_min))
        };
        let has_leader = text_lines.iter().any(|l| leads(&l));

        detected_tags.push(DetectedTag { text: text.clone(), at: *at, size_in: size, system: system.clone(), has_leader });

        // Find the nearest run.
        let leader_target =
            if has_leader { text_lines.iter().filter(leads).map(|l| if l.a.dist(*at) < l.b.dist(*at) { l.b } else { l.a }).next() } else { None };

        let target = leader_target.unwrap_or(*at);

        // Find the nearest run by distance to its segments (to its sides, when its width is
        // measured: a wide duct's tag sits beside its side, far from its centreline).
        let by_side = size.is_some() && drawn_in.iter().any(Option::is_some);
        // A size tag a run as wide as it says is the only one near: within a few lines of
        // lettering of the duct's side (the tag's own height says how large the plan prints).
        let side_reach = if by_side && text_h.is_finite() && *text_h > 0.0 { 4.0 * text_h } else { 0.0 };
        // The plan shows a duct's width, the tag's first number: a run that wide first, one as
        // wide as its second number (a duct drawn on its side) only when none is.
        let nearest = |which: Option<usize>| {
            let mut best: (Option<usize>, f64, f64) = (None, f64::INFINITY, f64::INFINITY);
            for (i, run) in runs.iter().enumerate() {
                if let (Some(sz), Some(Some(drawn)), Some(k)) = (size, drawn_in.get(i), which) {
                    let want = if k == 0 { [sz[0], 0.0] } else { [0.0, sz[1]] };
                    if !width_agrees(*drawn, want) {
                        continue;
                    }
                }
                let half = if by_side { half_drawn.get(i).copied().unwrap_or(0.0) } else { 0.0 };
                for w in run.points.windows(2) {
                    if let (Some(a), Some(b)) = (w.first(), w.get(1)) {
                        let d = seg_dist(target, *a, *b);
                        if d - half < best.2 {
                            best = (Some(i), d, d - half);
                        }
                    }
                }
            }
            best
        };

        // In paper-scale mode the model units are paper inches; a tag next to a duct is
        // about 1-3 paper inches away.  At building scale, tags sit within 2-3 feet (24-36").
        // In all-layers mode, tighten the reach to avoid attaching a tag to a distant wall pair.
        let reach = if scale < 0.5 {
            (scale * 120.0).clamp(0.5, 3.0) // paper scale: 0.5-3 paper inches (tighter)
        } else if all_layers {
            24.0 // all-layers at building scale: 2 feet (tags sit right next to duct)
        } else {
            60.0 // standard layers: 5 feet (more generous since layers already filter)
        };
        let within = |b: &(Option<usize>, f64, f64)| b.0.is_some() && (b.1 < reach || b.2 < side_reach);
        let (best_run, _, _) = match (size, by_side) {
            (Some(_), true) => Some(nearest(Some(0))).filter(within).or_else(|| Some(nearest(Some(1))).filter(within)).unwrap_or((None, 0.0, 0.0)),
            _ => Some(nearest(None)).filter(within).unwrap_or((None, 0.0, 0.0)),
        };
        if let Some(ri) = best_run {
            let run = match runs.get_mut(ri) {
                Some(r) => r,
                None => continue,
            };

            // Apply size tag.
            if let Some([w, d]) = size {
                if d > 0.0 {
                    run.width_in = w;
                    run.depth_in = d;
                    run.shape = "rect".into();
                } else {
                    run.width_in = w;
                    run.depth_in = 0.0;
                    run.shape = "round".into();
                }
                run.confidence = run.confidence.max(0.85);
                run.has_tag = true;
            }

            // Apply system.
            if let Some(sys) = &system {
                run.system = Some(sys.clone());
                run.confidence = run.confidence.max(0.8);
                run.has_tag = true;
            }

            // Apply height.
            let section_ft = if run.depth_in > 0.0 { run.depth_in } else { run.width_in } / 12.0;
            if let Some(h) = parse_height(text, section_ft) {
                run.bottom_ft = Some(h);
                run.has_tag = true;
                run.height_source = "tag".into();
            }
        }
    }

    detected_tags
}

/// Whether the size label `texts[i]` is no duct's (the rule a duct's size label belongs to the run
/// along it, never to an air device, an opening or a pipe):
/// - an air device's: stacked with its type mark (`EG-4` over `12x12` over `280 CFM`, an air device
///   schedule's tag) or naming the device or opening it sizes, on its own line or one stacked with
///   it (`30x20 OUTSIDE AIR LOUVER`: `ducts.device_size_words`), its neck or face size;
/// - a pipe's: with a pipe service tag (`2" G`, `3/4"CW`, `4" SAN`: `pipes.system_letters`).
///
/// A label that says DUCT is a duct's whatever else it says.
fn size_label_is_no_ducts(texts: &[(String, Vec2, String, f64)], i: usize) -> bool {
    let Some((t0, at0, _, h0)) = texts.get(i) else { return false };
    let up = t0.to_ascii_uppercase();
    if up.contains("DUCT") {
        return false;
    }
    let words = |t: &str| -> Vec<String> {
        t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(24).map(str::to_string).collect()
    };
    let device_words = crate::wordrules::words("ducts.device_size_words");
    let names_a_device = |t: &str| words(t).iter().any(|w| device_words.contains(&w.as_str()));
    // A pipe service tag: a word of letters only, two or more of them (`CW`, `SAN`, `GAS`), or
    // the label's one word of letters (`2" G`; a lone letter among other words is plain English).
    let own = words(t0);
    let letters: Vec<&String> = own.iter().filter(|w| w.chars().all(|c| c.is_ascii_alphabetic())).collect();
    let pipe_tag = letters
        .iter()
        .any(|w| (w.len() >= 2 || letters.len() == 1) && crate::wordrules::pairs("pipes.system_letters").iter().any(|(code, _)| *code == w.as_str()));
    let marked = |t: &str| t.split_whitespace().any(|w| is_terminal_tag(w) && !w.to_ascii_uppercase().contains("CFM"));
    if pipe_tag || names_a_device(t0) || marked(t0) {
        return true;
    }
    // The lines stacked on it (as tall as it, in line with it, a line or two above or below, as
    // an air device's tag stacks them): a device's name makes it the device's; so does a type
    // mark, when the label is the size line nearest the tag's airflow (a tag prints its size and
    // airflow together, the mark over, under or beside them): a duct's own size label printed
    // right by a tag, the tag's own size between it and the airflow, stays the duct's.
    let stacked = |at: Vec2, h: f64, me: usize| -> Vec<(f64, usize)> {
        let mut v: Vec<(f64, usize)> = texts
            .iter()
            .enumerate()
            .filter(|(j, (t, p, _, th))| {
                *j != me
                    && (p.x - at.x).abs() <= 3.0 * h
                    && (p.y - at.y).abs() <= 3.6 * h
                    && (p.y - at.y).abs() >= 0.5 * h
                    && t.len() <= 40
                    && (0.6..=1.6).contains(&(th / h))
            })
            .map(|(j, (_, p, ..))| ((p.y - at.y).abs(), j))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.truncate(3);
        v
    };
    let h = if h0.is_finite() && *h0 > 0.0 { *h0 } else { 1.0 };
    let stack = stacked(*at0, h, i);
    if stack.iter().filter_map(|(_, j)| texts.get(*j)).any(|(t, ..)| !t.to_ascii_uppercase().contains("DUCT") && names_a_device(t)) {
        return true;
    }
    let Some((m, (_, m_at, _, m_h))) = stack.iter().filter_map(|(_, j)| texts.get(*j).map(|t| (*j, t))).find(|(_, (t, ..))| marked(t)) else {
        return false;
    };
    let mh = if m_h.is_finite() && *m_h > 0.0 { *m_h } else { h };
    if cfm_value(t0).is_some() {
        return true;
    }
    let airflow = stacked(*m_at, mh, m)
        .into_iter()
        .filter(|(_, j)| *j != i)
        .filter_map(|(_, j)| texts.get(j).map(|t| (j, t)))
        .find(|(_, (t, ..))| cfm_value(t).or_else(|| bare_airflow(t)).is_some());
    let Some((a, (_, a_at, _, a_h))) = airflow else { return true };
    let ah = if a_h.is_finite() && *a_h > 0.0 { *a_h } else { h };
    // The tag's size: the size line nearest its airflow (this label when no other is nearer).
    let mine = a_at.dist(*at0);
    !stacked(*a_at, ah, a)
        .into_iter()
        .filter(|(_, j)| *j != i)
        .filter_map(|(_, j)| texts.get(j))
        .any(|(t, p, ..)| parse_size(t).is_some() && p.dist(*a_at) < mine)
}

/// Whether a pair `drawn` inches apart is a duct of tag size `size` (`[w, h]`, or `[d, 0]`
/// round): one of its numbers, give or take the lining or insulation a print may draw outside it
/// (3", or 30% of a large duct).
fn width_agrees(drawn: f64, size: [f64; 2]) -> bool {
    let near = |v: f64| v > 0.0 && (drawn - v).abs() <= (0.3 * v).max(3.0);
    drawn.is_finite() && (near(size[0]) || near(size[1]))
}

// ---- System inference from pipe labels in breaks ---------------------------

/// Infer system codes from labels drawn in breaks along runs (pipe-style `SA` labels).
fn infer_systems_from_labels(runs: &mut [DuctRun], d: &Drawing, abbr_map: &BTreeMap<String, String>, all_layers: bool) {
    let texts = text_entities(d);
    let reach = 20.0; // model inches — labels sit right on the centreline

    for (text, at, layer, _) in &texts {
        if !all_layers && !layer.eq_ignore_ascii_case("TEXT") {
            continue;
        }
        let up = text.trim().to_ascii_uppercase();
        // System label: short text (1–3 chars, or a known abbreviation) near a run.
        let sys = if ["SA", "RA", "EA", "OA"].contains(&up.as_str()) { Some(up.clone()) } else { abbr_map.get(&up).cloned() };

        if let Some(code) = sys {
            // Find the nearest run.
            let mut best_run: Option<usize> = None;
            let mut best_dist = f64::INFINITY;
            for (i, run) in runs.iter().enumerate() {
                if run.system.is_some() {
                    continue; // already has a system
                }
                for w in run.points.windows(2) {
                    if let (Some(a), Some(b)) = (w.first(), w.get(1)) {
                        let d = seg_dist(*at, *a, *b);
                        if d < best_dist {
                            best_dist = d;
                            best_run = Some(i);
                        }
                    }
                }
            }
            if let Some(ri) = best_run.filter(|_| best_dist < reach)
                && let Some(run) = runs.get_mut(ri)
            {
                run.system = Some(code);
            }
        }
    }
}

// ---- Depth inference -------------------------------------------------------

/// Snap a measured width (inches) to the nearest standard duct size.
/// Standard rectangular duct widths: 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30,
/// 32, 34, 36, 40, 44, 48, 52, 56, 60.
/// Standard round duct diameters: 4, 5, 6, 7, 8, 9, 10, 12, 14, 16, 18, 20, 22, 24.
fn snap_width(w: f64) -> f64 {
    // Standard widths.
    let standards: &[f64] =
        &[4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 30.0, 32.0, 34.0, 36.0, 40.0, 44.0, 48.0, 52.0, 56.0, 60.0];
    let mut best = standards[0];
    let mut best_d = (w - best).abs();
    for &s in &standards[1..] {
        let d = (w - s).abs();
        if d < best_d {
            best = s;
            best_d = d;
        }
    }
    best
}

/// For runs whose depth wasn't set by a tag, infer rectangular depth from the pair gap
/// and known duct sizing conventions.  Also snap widths to standard sizes.
fn infer_depths_and_snap(runs: &mut [DuctRun]) {
    for run in runs.iter_mut() {
        // Snap the measured width to a standard size if no explicit tag set it.
        if run.confidence < 0.85 {
            run.width_in = snap_width(run.width_in);
        }
        if run.shape == "rect" && run.depth_in < 1.0 {
            // Default depth: 12" for typical office ducts, but try to match the width
            // if the width suggests it's a square duct.
            run.depth_in = if run.width_in <= 12.0 { run.width_in } else { 12.0 };
        }
    }
}

// ---- System inference from equipment and terminals -------------------------

/// Infer system codes from equipment labels (AHU→SA, exhaust_fan→EA) and nearby terminals.
/// `inches` (measured at building scale): a system is also carried across the joints a branch
/// or a transition makes ([`end_meets`]: a tap into a duct's side, an elbow, a duct in line past
/// a transition), so a trunk takes the system of its branches and of the duct it carries on to.
fn infer_systems_from_equipment(runs: &mut [DuctRun], equip: &[DetectedEquipment], terms: &[DetectedTerminal], inches: bool, scale: f64) {
    let reach = 40.0; // model inches

    // Assign SA to runs near AHU/VAV equipment, EA near an exhaust fan. A box far bigger than its
    // kind's unit (a kitchen hood's outline its fan's tag was read by) gives its system only to
    // the runs ending at it, never to the ducts passing by (the make-up air's supply beside the
    // hood, Q6897).
    let per_inch = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    for eq in equip {
        let center = (eq.min + eq.max) * 0.5;
        let sys = match eq.kind.as_str() {
            "ahu" | "vav" => "SA",
            "exhaust_fan" => "EA",
            _ => continue,
        };
        let usual = crate::equip_reader::rule_size(&eq.kind);
        let (w, h) = ((eq.max.x - eq.min.x).abs(), (eq.max.y - eq.min.y).abs());
        let (big, small) = (usual[0].max(usual[1]) * 12.0 * per_inch, usual[0].min(usual[1]) * 12.0 * per_inch);
        // (a drawn outline only: a box made round a tag read alone is no size of anything)
        let oversize = eq.confidence >= 0.7 && (w.max(h) > OVERSIZE_BOX * big || w.min(h) > OVERSIZE_BOX * small);
        let (lo, hi) = (eq.min - Vec2::new(reach, reach), eq.max + Vec2::new(reach, reach));
        let at_box = |p: &Vec2| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
        for run in runs.iter_mut() {
            if run.system.is_some() {
                continue;
            }
            let near = if oversize {
                run.points.first().is_some_and(at_box) || run.points.last().is_some_and(at_box)
            } else {
                run.points.iter().any(|p| p.dist(center) < reach + (eq.max - eq.min).len())
            };
            if near {
                run.system = Some(sys.to_string());
            }
        }
    }

    // Assign from terminals: supply diffusers→SA, return grilles→RA, exhaust grilles→EA.
    for tm in terms {
        let sys = match tm.kind.as_str() {
            "supply_diffuser" => "SA",
            "return_grille" => "RA",
            "exhaust_grille" => "EA",
            _ => continue,
        };
        for run in runs.iter_mut() {
            if run.system.is_some() {
                continue;
            }
            let near = run.points.iter().any(|p| p.dist(tm.at) < reach);
            if near {
                run.system = Some(sys.to_string());
            }
        }
    }

    // Propagate: runs touching a system-assigned run get the same system.
    let tol = 5.0;
    let mut changed = true;
    let mut iterations = 0;
    while changed && iterations < 20 {
        changed = false;
        iterations += 1;
        // Collect known system endpoints.
        let known: Vec<(Vec2, String)> = runs
            .iter()
            .filter_map(|r| {
                let sys = r.system.as_ref()?;
                let mut pts = Vec::new();
                if let Some(f) = r.points.first() {
                    pts.push((*f, sys.clone()));
                }
                if let Some(l) = r.points.last() {
                    pts.push((*l, sys.clone()));
                }
                Some(pts)
            })
            .flatten()
            .collect();
        for run in runs.iter_mut() {
            if run.system.is_some() {
                continue;
            }
            for (p, sys) in &known {
                let near = run.points.first().is_some_and(|f| f.dist(*p) < tol) || run.points.last().is_some_and(|l| l.dist(*p) < tol);
                if near {
                    run.system = Some(sys.clone());
                    changed = true;
                    break;
                }
            }
        }
        if inches && !changed {
            // Across the joints (Q6882): each run with no system, from one it joins or that
            // joins it.
            let n = runs.len().min(MAX_BRANCH_LOOK);
            let mut set: Vec<(usize, String)> = Vec::new();
            for i in 0..n {
                let Some(a) = runs.get(i).filter(|r| r.system.is_none()) else { continue };
                let from = (0..n).filter(|&j| j != i).find_map(|j| {
                    let b = runs.get(j)?;
                    let sys = b.system.as_ref()?;
                    let joined = (0..2).any(|k| end_meets(a, k, b, false).is_some() || end_meets(b, k, a, false).is_some());
                    joined.then(|| sys.clone())
                });
                if let Some(sys) = from {
                    set.push((i, sys));
                }
            }
            for (i, sys) in set {
                if let Some(r) = runs.get_mut(i) {
                    r.system = Some(sys);
                    changed = true;
                }
            }
        }
    }
}

// ---- Runouts and systems by connection -------------------------------------

/// The most letter words a duct label has (`SA 24x12`, `EA UP`): a note's sentence names no system.
const MAX_LABEL_WORDS: usize = 4;
/// The farthest an air device sits from the side of the duct that feeds it (building inches) for
/// its runout to be laid: a runout off a trunk to a diffuser or grille is a few feet of round or
/// flex; a device farther than this from every duct read is fed by one the read missed.
const RUNOUT_REACH_IN: f64 = 120.0;
/// The farthest a trunk read short of a device beside its line is carried on to the device's
/// runout (building inches): the pairs of its last few feet broken by the fittings drawn on it.
const CARRY_ON_IN: f64 = 72.0;
/// An air device this near a duct's side (building inches) is on the duct, fed through its
/// collar: no runout of its own.
const ON_DUCT_IN: f64 = 6.0;
/// A run's end this near an air device (building inches) ends at it: the device is fed.
const RUNOUT_END_IN: f64 = 18.0;
/// Two runs meet where one's end is within the other's half width and this (building inches): a
/// transition or a fitting drawn between them is no gap in the duct; a duct passing over another's
/// end a little farther off is no joint.
const JOINT_IN: f64 = 6.0;
/// The most runs [`systems_by_connection`] joins (each pair is looked at).
const MAX_JOINED_RUNS: usize = 3_000;

/// The air system an air device moves: its mark's letters say (rule data
/// `equipment.air_device_system`: `S-4` supply, `RG-7` return), over what its symbol looks like.
fn terminal_system(t: &DetectedTerminal) -> Option<&'static str> {
    let letters: String = t.mark.trim().to_ascii_uppercase().chars().take_while(char::is_ascii_alphabetic).collect();
    let by_mark = (!letters.is_empty()).then(|| crate::wordrules::pair_value("equipment.air_device_system", &letters)).flatten();
    by_mark.filter(|s| ["SA", "RA", "EA", "OA"].contains(s)).or(match t.kind.as_str() {
        "supply_diffuser" => Some("SA"),
        "return_grille" => Some("RA"),
        "exhaust_grille" => Some("EA"),
        _ => None,
    })
}

/// The point of segment `a`-`b` nearest `p`.
fn closest_on(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    if l2 < 1e-12 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
}

/// Whether one of `run`'s ends is at an air device at `at`: the duct ends at the device it feeds.
fn ends_at(run: &DuctRun, at: Vec2) -> bool {
    let half = run.width_in / 2.0;
    [run.points.first(), run.points.last()].into_iter().flatten().any(|p| p.dist(at) <= RUNOUT_END_IN.max(half))
}

/// Whether `run` feeds an air device at `at`: one of its ends is at the device, or the device
/// is on the duct itself (a grille in its side or bottom, or against its side).
fn feeds(run: &DuctRun, at: Vec2) -> bool {
    let half = run.width_in / 2.0;
    ends_at(run, at) || run.points.windows(2).any(|w| matches!(w, [a, b] if seg_dist(at, *a, *b) <= half + ON_DUCT_IN))
}

/// Lay the runout of each air device no duct read feeds (rule: a round runout, single or double
/// line, flex or rigid, from a trunk to an air device is a run of the device's neck size, read
/// however short it is). A plan draws a runout as a collar and a piece of flex between the trunk
/// and the device, too short and too curved to pair up as a duct's two sides; the device's tag
/// gives its neck size. The runout goes from the side of the nearest duct (of the device's system
/// where the duct's is known) to the device, marked inferred with its basis. A device with no
/// neck size on its tag, or none within [`RUNOUT_REACH_IN`] of a duct, gets none. `runs` are in
/// building inches.
fn add_runouts(runs: &mut Vec<DuctRun>, terms: &[DetectedTerminal]) {
    let trunks = runs.len();
    // The trunk ends carried on so far: (run, its last end?, the piece's place in `runs`).
    let mut carried: Vec<(usize, bool, usize)> = Vec::new();
    for t in terms.iter().take(MAX_TERMINALS) {
        if runs.len() >= MAX_RUNS {
            return;
        }
        let Some(size) = t.size_in.filter(|s| s[0].is_finite() && s[0] > 0.0 && s[1].is_finite() && s[1] >= 0.0) else { continue };
        if !t.at.is_finite() || runs.iter().any(|r| feeds(r, t.at)) {
            continue;
        }
        let sys = terminal_system(t);
        // The nearest side of a duct of its system (or of none known yet): beside one of its
        // pieces, or beside its line carried on past its first or last end (a trunk read short
        // of the devices it feeds), the new duct (runout and trunk carried on) the least.
        let mut best: Option<Takeoff> = None;
        for (ri, r) in runs.iter().enumerate().take(trunks) {
            if r.made != cadaddy_walk3d::Made::Drawn || sys.zip(r.system.as_deref()).is_some_and(|(want, have)| want != have) {
                continue;
            }
            let half = r.width_in / 2.0;
            let last = r.points.len().saturating_sub(2);
            for (k, w) in r.points.windows(2).enumerate() {
                let [a, b] = w else { continue };
                let ab = *b - *a;
                let l = ab.len();
                if l < 1e-9 {
                    continue;
                }
                let along = (t.at - *a).dot(ab) / l;
                let (foot, past) = if along < 0.0 && k == 0 {
                    (*a + ab * (along / l), Some((false, -along)))
                } else if along > l && k == last {
                    (*a + ab * (along / l), Some((true, along - l)))
                } else {
                    (closest_on(t.at, *a, *b), None)
                };
                let d = foot.dist(t.at);
                let carry = past.map_or(0.0, |(_, x)| x);
                if d <= half || carry > CARRY_ON_IN {
                    continue;
                }
                let gap = d - half;
                if best.as_ref().is_none_or(|b| gap + carry < b.gap + b.carry) {
                    best = Some(Takeoff { gap, carry, side: foot + (t.at - foot) * (half / d), foot, run: ri, end: past.map(|(e, _)| e) });
                }
            }
        }
        let Some(tk) = best.filter(|b| b.gap <= RUNOUT_REACH_IN) else { continue };
        let mark = if t.mark.is_empty() { "the air device".to_string() } else { format!("air device {}", t.mark) };
        // The trunk carried on to the takeoff (one piece per end, as far as the farthest).
        if let (Some(last), Some(trunk)) = (tk.end, runs.get(tk.run).cloned()) {
            let from = if last { trunk.points.last() } else { trunk.points.first() }.copied().unwrap_or(tk.foot);
            let basis = format!(
                "the trunk carried on {:.1} ft past where its two sides are read, to the runout to {mark} it feeds (trade practice: a runout comes off its trunk)",
                tk.carry / 12.0
            );
            match carried.iter().find(|(r, e, _)| *r == tk.run && *e == last).map(|(.., i)| *i) {
                Some(i) => {
                    if let Some(piece) = runs.get_mut(i)
                        && piece.points.first().is_some_and(|p| p.dist(tk.foot) > p.dist(*piece.points.last().unwrap_or(p)))
                    {
                        piece.points = vec![from, tk.foot];
                        piece.basis = basis;
                    }
                }
                None => {
                    carried.push((tk.run, last, runs.len()));
                    runs.push(DuctRun { points: vec![from, tk.foot], made: cadaddy_walk3d::Made::Inferred, basis, ..trunk });
                }
            }
        }
        let round = size[1] <= 0.0;
        let neck = if round { format!("{}\" round", size[0]) } else { format!("{}x{}", size[0], size[1]) };
        runs.push(DuctRun {
            points: vec![tk.side, t.at],
            width_in: size[0],
            depth_in: if round { 0.0 } else { size[1] },
            shape: if round { "round" } else { "rect" }.into(),
            system: sys.map(str::to_string),
            bottom_ft: None,
            confidence: 0.85,
            source_sheet: None,
            has_tag: true,
            height_source: "default".into(),
            size_basis: String::new(),
            made: cadaddy_walk3d::Made::Inferred,
            runout: true,
            basis: format!(
                "{RUNOUT_BASIS}{mark}: its neck size ({neck}) from its tag, {:.1} ft from the side of the duct beside it to the device (trade practice: each diffuser and grille is fed by a runout of its neck size off the nearest duct of its system)",
                tk.gap / 12.0
            ),
        });
    }
}

/// How the basis of a runout [`add_runouts`] lays begins: a duct end reader can tell a trunk's
/// own end from the tee of a runout off it.
pub const RUNOUT_BASIS: &str = "runout to ";

/// Where a runout comes off a trunk ([`add_runouts`]).
struct Takeoff {
    /// From the trunk's side to the device, inches.
    gap: f64,
    /// How far the trunk is carried on past its end to the takeoff, inches (0: beside it).
    carry: f64,
    /// The runout's start on the trunk's side, and the point on its centreline across from it.
    side: Vec2,
    foot: Vec2,
    run: usize,
    /// The trunk's end carried on: its last (true) or first; none beside it.
    end: Option<bool>,
}

/// Type each run by what it serves along its connected run (rule: connected to supply air
/// devices or a unit's supply outlet it is supply, to return grilles return, to an exhaust fan or
/// exhaust grilles exhaust; a printed size tag never names a system). The sources are the runs
/// that feed an air device (of its system), the runs whose own label names a system (`SA`, kept
/// as labelled) and the runs that end at an exhaust fan; every other run of a connected network
/// takes the system of the sources nearest it along the network (the most of them on a tie), so a
/// unit's supply and return ducts meeting at it each keep their own. A run no source reaches keeps
/// what it had. Without `spread`, only the sources are typed (before the runouts are laid: each
/// device's runout then comes off a duct of its own system).
fn systems_by_connection(runs: &mut [DuctRun], terms: &[DetectedTerminal], equip: &[DetectedEquipment], spread: bool) {
    let n = runs.len();
    if n == 0 || n > MAX_JOINED_RUNS {
        return;
    }
    let meets = |a: &DuctRun, b: &DuctRun| {
        let reach = b.width_in / 2.0 + JOINT_IN;
        [a.points.first(), a.points.last()]
            .into_iter()
            .flatten()
            .any(|p| b.points.windows(2).any(|w| matches!(w, [x, y] if seg_dist(*p, *x, *y) <= reach)))
    };
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in i + 1..n {
            if let (Some(a), Some(b)) = (runs.get(i), runs.get(j))
                && (meets(a, b) || meets(b, a))
            {
                if let Some(v) = adj.get_mut(i) {
                    v.push(j);
                }
                if let Some(v) = adj.get_mut(j) {
                    v.push(i);
                }
            }
        }
    }
    let labelled: Vec<bool> = runs.iter().map(|r| r.system.is_some()).collect();
    // Each run's own sources: its label, else the air devices it feeds and the fans it ends at.
    let found: Vec<Option<String>> = runs
        .iter()
        .map(|r| {
            if r.system.is_some() {
                return r.system.clone();
            }
            let mut votes: BTreeMap<&str, usize> = BTreeMap::new();
            for t in terms.iter().take(MAX_TERMINALS) {
                if let Some(s) = terminal_system(t)
                    && feeds(r, t.at)
                {
                    *votes.entry(s).or_default() += 1;
                }
            }
            for e in equip.iter().filter(|e| e.kind == "exhaust_fan") {
                if ends_in_unit(r, e, JOINT_IN) {
                    *votes.entry("EA").or_default() += 1;
                }
            }
            most(&votes).map(str::to_string)
        })
        .collect();
    // Out from the sources along the network, a ring at a time (`spread`; else the sources only).
    let mut sys: Vec<Option<String>> = found;
    let mut ring: Vec<usize> = if spread { (0..n).filter(|i| sys.get(*i).is_some_and(Option::is_some)).collect() } else { Vec::new() };
    while !ring.is_empty() {
        let mut next: BTreeMap<usize, BTreeMap<String, usize>> = BTreeMap::new();
        for &i in &ring {
            let Some(Some(s)) = sys.get(i).cloned() else { continue };
            for &j in adj.get(i).map_or(&[][..], Vec::as_slice) {
                if sys.get(j).is_some_and(Option::is_none) {
                    *next.entry(j).or_default().entry(s.clone()).or_default() += 1;
                }
            }
        }
        ring = Vec::new();
        for (j, votes) in next {
            let pick = votes.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(s, _)| s.clone());
            if let Some(slot) = sys.get_mut(j) {
                *slot = pick;
                ring.push(j);
            }
        }
    }
    for (i, r) in runs.iter_mut().enumerate() {
        if labelled.get(i).copied().unwrap_or(true) {
            continue;
        }
        if let Some(Some(s)) = sys.get(i) {
            r.system = Some(s.clone());
        }
    }
}

/// The system with the most votes (the first in order on a tie); none without votes.
fn most<'a>(votes: &BTreeMap<&'a str, usize>) -> Option<&'a str> {
    votes.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(s, _)| *s)
}

// ---- Centreline fallback ---------------------------------------------------

/// Add runs from CENTRE-layer lines not already covered by a parallel-pair run.
/// In all_layers mode, centreline fallback is skipped (pairs already use all layers).
fn add_centreline_runs(runs: &mut Vec<DuctRun>, segs: &[LineSeg], all_layers: bool) {
    if all_layers {
        return; // pairs already use all layers; centreline fallback would produce noise
    }
    let centre_segs: Vec<&LineSeg> =
        segs.iter().filter(|s| s.layer.eq_ignore_ascii_case("CENTRE") || s.layer.eq_ignore_ascii_case("CENTER")).collect();
    if centre_segs.is_empty() {
        return;
    }

    let cover_tol = 5.0; // model inches
    for cs in &centre_segs {
        // Skip if this centreline is already covered by an existing run.
        let mid = (cs.a + cs.b) * 0.5;
        let covered = runs.iter().any(|r| {
            r.points.windows(2).any(|w| if let (Some(a), Some(b)) = (w.first(), w.get(1)) { seg_dist(mid, *a, *b) < cover_tol } else { false })
        });
        if covered {
            continue;
        }

        // Add as a new run with default width.
        runs.push(DuctRun {
            points: vec![cs.a, cs.b],
            width_in: 12.0,
            depth_in: 0.0,
            shape: "rect".into(),
            system: None,
            bottom_ft: None,
            confidence: 0.5,
            source_sheet: None,
            has_tag: false,
            height_source: "default".into(),
            size_basis: String::new(),
            made: cadaddy_walk3d::Made::Drawn,
            basis: String::new(),
            runout: false,
        });
        if runs.len() >= MAX_RUNS {
            break;
        }
    }
}

// ---- Word-boundary equipment tag check -------------------------------------

/// Check if `text` contains `word` as a standalone equipment tag (word-boundary match).
/// E.g., `is_equip_word("EF-1", "EF")` → true; `is_equip_word("SHELF", "EF")` → false.
/// Whether `text` names a unit by the equipment tag words (`equipment.tag_kind`).
fn names_a_unit(text: &str) -> bool {
    let up = text.to_ascii_uppercase();
    crate::wordrules::first_rule("equipment.tag_kind", |w| match w.strip_prefix("word:") {
        Some(word) => is_equip_word(&up, word),
        None => up.contains(w),
    })
    .is_some()
}

fn is_equip_word(text: &str, word: &str) -> bool {
    for (i, _) in text.match_indices(word) {
        // Check left boundary: start of string, or preceding char is not alphanumeric.
        let left_ok = i == 0 || !text.as_bytes().get(i - 1).is_some_and(|b| b.is_ascii_alphanumeric());
        // Check right boundary: end of string, or following char is not alphabetic (digits OK: EF1, EF-1).
        let right = i + word.len();
        let right_ok = right >= text.len() || !text.as_bytes().get(right).is_some_and(|b| b.is_ascii_alphabetic());
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

// ---- Context filter (all-layers mode) --------------------------------------

/// In all-layers mode, remove runs that have no evidence of being real ducts.
/// A run is "contextual" if it has a tag, has a system, or connects (within `tol`)
/// to a contextual run.  Non-contextual runs in all-layers mode are false positives
/// from wall/grid/border lines.
/// `branch_lines`: the drawing is in building inches with measured widths, where an untagged
/// branch joined to a kept duct and reaching an air device is kept as drawn ductwork
/// ([`keep_drawn_branches`]); these are the lines of the pen its sides are drawn in, and where
/// the drawing's lettering stands.
fn filter_runs_by_context(
    runs: &mut Vec<DuctRun>,
    equip: &[DetectedEquipment],
    terms: &[DetectedTerminal],
    scale: f64,
    branch_lines: Option<(&[&LineSeg], &[Vec2])>,
) {
    if runs.is_empty() {
        return;
    }
    // With no run a size tag names (a roof plan of units and curbs, a sheet of equipment), the
    // pairs its outlines and rails make are no duct, however they end at a unit. Read at its own
    // scale, such a sheet's ductwork is what feeds its air devices (Q6950: a plan that prints no
    // duct size); otherwise none is read.
    if !runs.iter().any(|r| r.has_tag && r.confidence >= 0.85) {
        match branch_lines {
            Some((lines, lettering)) => unsized_ductwork(runs, terms, lines, lettering),
            None => runs.clear(),
        }
        return;
    }
    let tol = if scale < 0.5 { 2.0 * scale.max(0.001) } else { 5.0 };
    let equip_reach = if scale < 0.5 { 5.0 * scale.max(0.001) } else { 40.0 };

    // Phase 1: mark directly contextual runs.
    // A run is contextual if it has a size tag (confidence >= 0.85), or is right next to
    // equipment/terminal with a tag. System-only or untagged runs are NOT contextual.
    let mut contextual = vec![false; runs.len()];
    for (i, run) in runs.iter().enumerate() {
        if run.has_tag && run.confidence >= 0.85 {
            contextual[i] = true;
            continue;
        }
        // Near equipment AND has a system tag?
        if run.has_tag {
            for eq in equip {
                let center = (eq.min + eq.max) * 0.5;
                if run.points.iter().any(|p| p.dist(center) < equip_reach + (eq.max - eq.min).len()) {
                    contextual[i] = true;
                    break;
                }
            }
        }
        if contextual[i] {
            continue;
        }
        // Near terminal AND has a tag?
        if run.has_tag {
            for tm in terms {
                if run.points.iter().any(|p| p.dist(tm.at) < equip_reach) {
                    contextual[i] = true;
                    break;
                }
            }
        }
    }

    // Phase 2: one level of propagation — untagged runs connecting to a tagged run.
    // Also include runs near equipment (without requiring tags) for the count floor.
    for i in 0..runs.len() {
        if contextual[i] {
            continue;
        }
        let Some(fi) = runs[i].points.first() else { continue };
        let Some(li) = runs[i].points.last() else { continue };
        // Check endpoint connection to a tagged run.
        for j in 0..runs.len() {
            if !contextual[j] || i == j {
                continue;
            }
            if !runs[j].has_tag {
                continue;
            }
            let near = runs[j].points.first().is_some_and(|p| p.dist(*fi) < tol || p.dist(*li) < tol)
                || runs[j].points.last().is_some_and(|p| p.dist(*fi) < tol || p.dist(*li) < tol);
            let width_compat = (runs[i].width_in - runs[j].width_in).abs() < runs[j].width_in * 0.5 + 2.0;
            if near && width_compat {
                contextual[i] = true;
                break;
            }
        }
        if contextual[i] {
            continue;
        }
        // Also mark runs that connect to equipment (even without tags) — equipment anchors
        // ducts: a run whose end goes into a unit's face (a wall's faces beside a unit only pass
        // by it).
        if equip.iter().any(|eq| runs.get(i).is_some_and(|r| ends_in_unit(r, eq, tol.max(12.0 * scale.min(1.0))))) {
            contextual[i] = true;
        }
    }

    // Phase 2b (Q6882): the double-line branches no label sizes, off the kept ducts to the air
    // devices: drawn ductwork, read like the labelled ducts (their size derived).
    let branch = match branch_lines {
        Some((lines, lettering)) => keep_drawn_branches(runs, &mut contextual, terms, lines, lettering),
        None => vec![false; runs.len()],
    };

    // Phase 2c: a duct is what it serves: a run as long as a duct's that ends at an air device,
    // read in building inches, is one, tagged or not (a print that marks its devices by the air
    // they move, `SA-3`, `RA-5`, tags its trunks with nothing). Only its end: the pairs a plan's
    // other lines make (two neighbouring drops, a room's walls) pass devices beside them, and
    // never end at one. After the drawn branches: a branch's last piece to its device is that
    // branch's, its elbow's first piece off the duct with it, not a duct of its own.
    if scale >= 0.5 {
        for (i, run) in runs.iter().enumerate() {
            if let Some(c) = contextual.get_mut(i)
                && !*c
            {
                let len: f64 = run.points.windows(2).map(|w| if let [a, b] = w { a.dist(*b) } else { 0.0 }).sum();
                *c = len >= 36.0 * scale && terms.iter().any(|t| ends_at(run, t.at));
            }
        }
    }

    // Phase 3: remove non-contextual runs and short untagged runs (noise from wall segments).
    // Real duct runs are at least a few feet long; short untagged pairs are likely wall fragments
    // (a branch joined at both ends, to its duct and its device, is short by its nature).
    let min_len = if scale < 0.5 { 2.0 } else { 36.0 };
    let mut keep = Vec::new();
    for (i, run) in runs.drain(..).enumerate() {
        if !contextual.get(i).copied().unwrap_or(false) {
            continue;
        }
        // Compute run length.
        let len: f64 = run.points.windows(2).map(|w| if let (Some(a), Some(b)) = (w.first(), w.get(1)) { a.dist(*b) } else { 0.0 }).sum();
        if len < min_len && !run.has_tag && !branch.get(i).copied().unwrap_or(false) {
            continue; // too short and no tag — likely noise
        }
        keep.push(run);
    }
    *runs = keep;
}

// ---- Ductwork on a sheet that prints no duct size (Q6950) ---------------------

/// The fewest single-line branches leaving a double-line run's sides that make it a duct on a
/// sheet that prints no duct size: a duct feeds its branches; a unit's rails or a wall's faces
/// feed none.
const UNSIZED_TRUNK_BRANCHES: usize = 2;
/// The shortest first piece (inches) of a single-line branch off a duct's side.
const BRANCH_LINE_MIN_IN: f64 = 24.0;
/// How square a single-line branch leaves its duct's side (the sine of the angle between them): a
/// leader to a keynote comes in on a slant.
const BRANCH_SQUARE_SIN: f64 = 0.995;
/// The most pieces, and the longest (inches), one single-line branch is followed through.
const BRANCH_LINE_MAX_PIECES: usize = 200;
const BRANCH_LINE_MAX_IN: f64 = 720.0;
/// How near (inches) two pieces' ends are to be one line drawn on.
const LINE_JOIN_IN: f64 = 1.0;
/// How far (inches) a flex duct's zigzag swings off the path it runs: its bends straightened out.
const FLEX_SWING_IN: f64 = 6.0;
/// The width (inches) of a single-line duct nothing sizes: the reader's default duct.
const SINGLE_LINE_DEFAULT_IN: f64 = 12.0;

/// Where the pieces of `lines` end: by a grid of cells [`LINE_JOIN_IN`] wide, each end's piece.
type LineEnds = std::collections::HashMap<(i64, i64), Vec<usize>>;

fn end_cell(p: Vec2) -> (i64, i64) {
    // (Finite drawing inches; a hostile coordinate saturates and finds nothing near it.)
    ((p.x / LINE_JOIN_IN).floor() as i64, (p.y / LINE_JOIN_IN).floor() as i64)
}

fn line_ends(lines: &[&LineSeg]) -> LineEnds {
    let mut m = LineEnds::new();
    for (i, s) in lines.iter().enumerate() {
        for p in [s.a, s.b] {
            m.entry(end_cell(p)).or_default().push(i);
        }
    }
    m
}

/// The single lines of the pen leaving `r`'s sides square: each one's piece in `lines` and
/// whether its first end (`a`) is the one at the side. A line the run is drawn over (its other
/// piece, as long, leaving the other side in line with it: a grid line, a wall's face) is none;
/// a fitting's short mark there is no such piece.
fn branch_starts(r: &DuctRun, lines: &[&LineSeg]) -> Vec<(usize, bool)> {
    let half = r.width_in / 2.0;
    let mut out: Vec<(usize, bool)> = Vec::new();
    for w in r.points.windows(2) {
        let (Some(&p), Some(&q)) = (w.first(), w.get(1)) else { continue };
        let d = q - p;
        let l = d.len();
        if !(l.is_finite() && l > 1e-9) {
            continue;
        }
        let u = d * (1.0 / l);
        // (Off its centreline, signed; along it.)
        let at = |v: Vec2| ((v - p).cross(u), (v - p).dot(u));
        let square = |s: &LineSeg| {
            let e = s.b - s.a;
            let le = e.len();
            le.is_finite() && le > 1e-9 && (u.cross(e) / le).abs() >= BRANCH_SQUARE_SIN
        };
        let mut found: Vec<(f64, f64)> = Vec::new();
        for (i, s) in lines.iter().enumerate() {
            if s.a.dist(s.b) < BRANCH_LINE_MIN_IN || !square(s) {
                continue;
            }
            for (near_a, near, far) in [(true, s.a, s.b), (false, s.b, s.a)] {
                let ((o1, a1), (o2, _)) = (at(near), at(far));
                if !(0.0..=l).contains(&a1) || o1.signum() != o2.signum() || o1.abs() < half - 0.5 || o1.abs() > half + BRANCH_JOIN_IN {
                    continue;
                }
                let through = lines.iter().any(|t| {
                    square(t)
                        && t.a.dist(t.b) >= BRANCH_LINE_MIN_IN
                        && [t.a, t.b].iter().any(|x| {
                            let (ox, ax) = at(*x);
                            ox.signum() != o1.signum() && (ax - a1).abs() < LINE_JOIN_IN && ox.abs() <= half + BRANCH_JOIN_IN
                        })
                });
                if !through && !found.iter().any(|(fo, fa)| fo.signum() == o1.signum() && (fa - a1).abs() < 2.0 * LINE_JOIN_IN) {
                    found.push((o1, a1));
                    out.push((i, near_a));
                }
            }
        }
    }
    out
}

/// A single line followed from piece `first` (from its `a` end when `from_a`): on through each
/// piece that alone carries it on from its far end (a turn, the zigzag of a flex duct), till it
/// ends or meets two (a tee, or other linework). The pieces it takes are marked in `used` (and
/// listed in `took`). Its points, a flex duct's swings straightened out.
fn follow_line(lines: &[&LineSeg], ends: &LineEnds, first: usize, from_a: bool, used: &mut [bool], took: &mut Vec<usize>) -> Vec<Vec2> {
    let Some(s) = lines.get(first) else { return Vec::new() };
    let (start, mut end) = if from_a { (s.a, s.b) } else { (s.b, s.a) };
    let mut pts = vec![start, end];
    let mut len = start.dist(end);
    if let Some(u) = used.get_mut(first) {
        *u = true;
        took.push(first);
    }
    for _ in 0..BRANCH_LINE_MAX_PIECES {
        if len > BRANCH_LINE_MAX_IN {
            break;
        }
        let (cx, cy) = end_cell(end);
        let mut next: Vec<usize> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &j in ends.get(&(cx.saturating_add(dx), cy.saturating_add(dy))).map_or(&[][..], Vec::as_slice) {
                    let Some(t) = lines.get(j) else { continue };
                    if !used.get(j).copied().unwrap_or(true) && !next.contains(&j) && (t.a.dist(end) <= LINE_JOIN_IN || t.b.dist(end) <= LINE_JOIN_IN)
                    {
                        next.push(j);
                    }
                }
            }
        }
        let ([j], Some(t)) = (next.as_slice(), next.first().and_then(|j| lines.get(*j))) else { break };
        let far = if t.a.dist(end) <= t.b.dist(end) { t.b } else { t.a };
        if let Some(u) = used.get_mut(*j) {
            *u = true;
            took.push(*j);
        }
        len += end.dist(far);
        end = far;
        pts.push(end);
    }
    straightened(&pts, FLEX_SWING_IN)
}

/// `pts` with the points that swing less than `eps` off the line through their neighbours left
/// out (Ramer–Douglas–Peucker): a zigzag's bends gone, its turns kept.
fn straightened(pts: &[Vec2], eps: f64) -> Vec<Vec2> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; n];
    if let Some(k) = keep.first_mut() {
        *k = true;
    }
    if let Some(k) = keep.last_mut() {
        *k = true;
    }
    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        let (Some(&pa), Some(&pb)) = (pts.get(a), pts.get(b)) else { continue };
        let mut best = (0.0, a);
        for (i, q) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = seg_dist(*q, pa, pb);
            if d > best.0 {
                best = (d, i);
            }
        }
        if best.0 > eps {
            if let Some(k) = keep.get_mut(best.1) {
                *k = true;
            }
            stack.push((a, best.1));
            stack.push((best.1, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// On a sheet read in building inches that prints no duct size (Q6950: a plan that leaves the
/// sizes to its schedules, or letters them in strokes no reading recovers), the ductwork it draws.
/// A double-line run (a branch's width or more, a duct's length, no lettering inside) that at
/// least [`UNSIZED_TRUNK_BRANCHES`] single lines leave square from its sides, one of them reaching
/// an air device, is a duct: its size its drawn width at the sheet's scale, measured. Each of those
/// lines, followed to its end, is a single-line duct off it: its air device's neck size when it
/// ends at a device its tag sizes, else the reader's default, said so. Every other run goes (a
/// unit's rails, a wall's faces, a ceiling grid's tiles feed nothing).
fn unsized_ductwork(runs: &mut Vec<DuctRun>, terms: &[DetectedTerminal], lines: &[&LineSeg], lettering: &[Vec2]) {
    let len = |pts: &[Vec2]| pts.windows(2).filter_map(|w| Some(w.first()?.dist(*w.get(1)?))).sum::<f64>();
    let at_device = |p: Vec2| terms.iter().take(MAX_TERMINALS).find(|t| t.at.dist(p) <= DEVICE_REACH_IN);
    let ends = line_ends(lines);
    let mut used = vec![false; lines.len()];
    let mut out: Vec<DuctRun> = Vec::new();
    for r in runs.iter().take(MAX_BRANCH_LOOK) {
        if !(r.width_in.is_finite() && (MIN_BRANCH_IN..=2.0 * MAX_HALF_IN).contains(&r.width_in))
            || len(&r.points) < 36.0
            || holds_lettering(r, lettering)
        {
            continue;
        }
        let mut took = Vec::new();
        let mut traced: Vec<Vec<Vec2>> = Vec::new();
        for (i, from_a) in branch_starts(r, lines) {
            if !used.get(i).copied().unwrap_or(true) {
                let path = follow_line(lines, &ends, i, from_a, &mut used, &mut took);
                if path.len() >= 2 {
                    traced.push(path);
                }
            }
        }
        let serves = traced.iter().any(|p| p.last().is_some_and(|e| at_device(*e).is_some()));
        if traced.len() < UNSIZED_TRUNK_BRANCHES || !serves {
            for i in took {
                if let Some(u) = used.get_mut(i) {
                    *u = false;
                }
            }
            continue;
        }
        let mut trunk = r.clone();
        trunk.size_basis = format!("measured: its two drawn sides {:.0}\" apart at the sheet's scale (the sheet prints no duct size)", r.width_in);
        out.push(trunk);
        for points in traced {
            let device = points.last().and_then(|e| at_device(*e));
            let neck =
                device.and_then(|t| t.size_in.map(|s| (t, s))).filter(|(_, s)| s[0].is_finite() && s[0] > 0.0 && s[1].is_finite() && s[1] >= 0.0);
            let (width_in, depth_in, shape, size_basis) = match neck {
                Some((t, s)) => (
                    s[0],
                    s[1],
                    if s[1] <= 0.0 { "round" } else { "rect" },
                    format!("single line drawn off the duct's side to air device {}: its neck size from its tag", t.mark),
                ),
                None => (
                    SINGLE_LINE_DEFAULT_IN,
                    0.0,
                    "rect",
                    format!("single line drawn off the duct's side: no size drawn or printed, the reader's default {SINGLE_LINE_DEFAULT_IN:.0}\""),
                ),
            };
            out.push(DuctRun {
                points,
                width_in,
                depth_in,
                shape: shape.into(),
                system: None,
                bottom_ft: None,
                confidence: 0.7,
                source_sheet: None,
                has_tag: false,
                height_source: "default".into(),
                size_basis,
                made: cadaddy_walk3d::Made::Drawn,
                basis: String::new(),
                runout: false,
            });
        }
        if out.len() >= MAX_RUNS {
            break;
        }
    }
    *runs = out;
}

/// The narrowest branch read with no size label (inches): narrower pairs of lines are a symbol's
/// frame or a leader's, and a duct that small carries its label.
const MIN_BRANCH_IN: f64 = 6.0;
/// Most untagged runs [`keep_drawn_branches`] weighs (hostile drawings).
const MAX_BRANCH_LOOK: usize = 2_000;
/// How far (inches) past the duct it joins a branch's drawn lines may stop: the shoe, elbow or
/// transition between them that no pair of parallel lines draws.
const BRANCH_JOIN_IN: f64 = 6.0;
/// The most a duct's branch is wider than the duct it leaves (inches): a tap no wider than its
/// duct's side.
const BRANCH_OVER_IN: f64 = 2.0;
/// How far (inches) beyond a branch's side an air device it ends at may stand.
const DEVICE_REACH_IN: f64 = 12.0;
/// How far (inches, at least; else half its width) outside a branch's side another line along it
/// makes the pair one of a stack of parallel lines (a hood's, a counter's, a unit's outline).
const CLEAR_SIDE_IN: f64 = 4.0;

/// Whether lettering stands inside `r` (between its two lines, along it): a box drawn round a tag
/// or a schedule's cell, not a duct (`lettering`: what is no duct size label).
fn holds_lettering(r: &DuctRun, lettering: &[Vec2]) -> bool {
    let half = r.width_in / 2.0;
    lettering.iter().any(|t| {
        r.points.windows(2).any(|w| {
            let (Some(&p), Some(&q)) = (w.first(), w.get(1)) else { return false };
            let d = q - p;
            let l = d.len();
            if !(l.is_finite() && l > 1e-9) {
                return false;
            }
            let u = d * (1.0 / l);
            let along = (*t - p).dot(u);
            along >= 0.0 && along <= l && (*t - p).cross(u).abs() < half
        })
    })
}

/// Whether a branch drawn `drawn` inches wide is its air device's neck `neck` wide (the plan draws
/// a branch at its width, the neck's first number): within 15% or 2".
fn neck_agrees(drawn: f64, neck: f64) -> bool {
    drawn.is_finite() && neck.is_finite() && (drawn - neck).abs() <= (0.15 * neck).max(2.0)
}

/// Whether `r` is one of a stack of parallel lines, not a duct standing alone: another line of
/// its pen (`lines`) runs along one of its segments, outside its side by no more than
/// [`CLEAR_SIDE_IN`] (or half its width), over at least half that segment's length.
fn crowded(r: &DuctRun, lines: &[&LineSeg]) -> bool {
    let half = r.width_in / 2.0;
    let margin = CLEAR_SIDE_IN.max(half);
    r.points.windows(2).any(|w| {
        let (Some(&p), Some(&q)) = (w.first(), w.get(1)) else { return false };
        let d = q - p;
        let l = d.len();
        if !(l.is_finite() && l > 1e-9) {
            return false;
        }
        let u = d * (1.0 / l);
        // (A stack's lines often come in sections: their overlaps together.)
        let along: f64 = lines
            .iter()
            .filter_map(|s| {
                let e = s.b - s.a;
                let le = e.len();
                if !(le.is_finite() && le > 1e-9) || (u.cross(e) / le).abs() > 0.05 {
                    return None;
                }
                let off = (s.a - p).cross(u).abs();
                if off <= half + 0.5 || off > half + margin {
                    return None;
                }
                let (a0, a1) = minmax(u.dot(s.a - p), u.dot(s.b - p));
                Some((a1.min(l) - a0.max(0.0)).max(0.0))
            })
            .sum();
        along >= 0.5 * l
    })
}

/// A run's end `k` (0 its first point, else its last) and the unit direction it points out of the
/// run.
fn run_end(r: &DuctRun, k: usize) -> Option<(Vec2, Vec2)> {
    let n = r.points.len();
    let (e, prev) = if k == 0 { (r.points.first()?, r.points.get(1)?) } else { (r.points.last()?, r.points.get(n.checked_sub(2)?)?) };
    let d = *e - *prev;
    let l = d.len();
    (l.is_finite() && l > 1e-9).then(|| (*e, d * (1.0 / l)))
}

/// Where run `a`'s end `k` joins run `b` (drawing inches, widths measured), when it does:
/// - in line with `b`, past one of its ends by no more than a transition (one and a half times
///   the wider duct, plus [`BRANCH_JOIN_IN`]): `b`'s end;
/// - across `b` (a tap into its side, or an elbow), its centreline stopping short of `b`'s by no
///   more than both half widths and [`BRANCH_JOIN_IN`] (a shoe or an elbow's throat), within
///   `b`'s length: where its centreline meets `b`'s (`to_side`: `b`'s side, the tap's mouth).
fn end_meets(a: &DuctRun, k: usize, b: &DuctRun, to_side: bool) -> Option<Vec2> {
    let (e, u) = run_end(a, k)?;
    let (ha, hb) = (a.width_in / 2.0, b.width_in / 2.0);
    if !(ha.is_finite() && hb.is_finite() && ha > 0.0 && hb > 0.0) {
        return None;
    }
    let mut best: Option<(f64, Vec2)> = None;
    for w in b.points.windows(2) {
        let (Some(&p), Some(&q)) = (w.first(), w.get(1)) else { continue };
        let d = q - p;
        let l = d.len();
        if !(l.is_finite() && l > 1e-9) {
            continue;
        }
        let v = d * (1.0 / l);
        let sin = u.cross(v);
        if sin.abs() < 0.17 {
            // In line: on `b`'s centreline, short of one of its ends.
            if (e - p).cross(v).abs() > ha.max(hb) * 0.5 + 1.0 {
                continue;
            }
            for c in [p, q] {
                let gap = c.dist(e);
                if gap <= 1.5 * a.width_in.max(b.width_in) + BRANCH_JOIN_IN && (c - e).dot(u) >= -ha && best.is_none_or(|(g, _)| gap < g) {
                    best = Some((gap, c));
                }
            }
            continue;
        }
        // Across: `e + u t` meets `p + v s`.
        let t = (p - e).cross(v) / sin;
        let s = (p - e).cross(u) / sin;
        let side = hb / sin.abs();
        if !(t.is_finite() && s.is_finite())
            || t < -side
            || t > side + ha + BRANCH_JOIN_IN
            || s < -(ha + BRANCH_JOIN_IN)
            || s > l + ha + BRANCH_JOIN_IN
        {
            continue;
        }
        let along = if to_side { (t - side).max(0.0) } else { t.max(0.0) };
        let gap = t.abs();
        if best.is_none_or(|(g, _)| gap < g) {
            best = Some((gap, e + u * along));
        }
    }
    best.map(|(_, x)| x)
}

/// The air device standing on `r` (within its half width and [`DEVICE_REACH_IN`] of its
/// centreline; `at_end`: of one of its ends, the device it ends at), nearest first.
fn device_on<'a>(r: &DuctRun, terms: &'a [DetectedTerminal], at_end: bool) -> Option<&'a DetectedTerminal> {
    let reach = r.width_in / 2.0 + DEVICE_REACH_IN;
    let ends = [r.points.first().copied(), r.points.last().copied()];
    terms
        .iter()
        .take(MAX_TERMINALS)
        .filter_map(|t| {
            let d = if at_end {
                ends.iter().flatten().map(|e| e.dist(t.at)).fold(f64::INFINITY, f64::min)
            } else {
                r.points.windows(2).filter_map(|w| Some(seg_dist(t.at, *w.first()?, *w.get(1)?))).fold(f64::INFINITY, f64::min)
            };
            (d <= reach).then_some((d, t))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}

/// The double-line branch ducts no size label names (rule, Q6882: drawn ductwork with no label is
/// read like labelled ductwork, its size derived): the untagged runs (`!contextual`) that, alone
/// or joined to one another end to side (elbows) or in line, tap a kept duct (`contextual`) no
/// narrower than they are and reach an air device (`terms`). Each is kept (`contextual` set), its
/// ends carried to the duct's side and to its elbows' corners (the drawn lines stop at the shoe
/// and the elbow), its size its air device's where the measured width agrees with the device's
/// neck (a device at the end of a piece of it: a device beside it is a sidewall register on it,
/// smaller than the duct), else the measured width at the nominal size, with that basis. A piece
/// lying along a kept duct is that duct again, one narrower than [`MIN_BRANCH_IN`] or shorter than a foot (or its own width) is a
/// fitting's lines, one with another line of its pen (`lines`) close outside its side is one of
/// a stack of parallel lines (a hood, a counter, a unit), one with lettering inside it is a tag's
/// box, and pieces joined round in a loop are a symbol's frame: never a branch (a branch is a tree
/// off its duct). Returns which runs are such branches.
fn keep_drawn_branches(
    runs: &mut [DuctRun],
    contextual: &mut [bool],
    terms: &[DetectedTerminal],
    lines: &[&LineSeg],
    lettering: &[Vec2],
) -> Vec<bool> {
    let n = runs.len().min(contextual.len());
    let mut branch = vec![false; runs.len()];
    let len = |r: &DuctRun| r.points.windows(2).filter_map(|w| Some(w.first()?.dist(*w.get(1)?))).sum::<f64>();
    let kept: Vec<usize> = (0..n).filter(|&j| contextual.get(j).copied().unwrap_or(false)).collect();
    // Along a kept duct (its middle inside that duct's width, running its way): that duct again.
    let along_kept = |r: &DuctRun| {
        let (Some(&a), Some(&b)) = (r.points.first(), r.points.last()) else { return true };
        let mid = (a + b) * 0.5;
        let dir = b - a;
        kept.iter().filter_map(|&j| runs.get(j)).any(|k| {
            k.points.windows(2).any(|w| {
                let (Some(&p), Some(&q)) = (w.first(), w.get(1)) else { return false };
                let v = q - p;
                let parallel = dir.len() > 1e-9 && v.len() > 1e-9 && (dir.cross(v) / (dir.len() * v.len())).abs() < 0.17;
                parallel && seg_dist(mid, p, q) <= k.width_in / 2.0 + 1.0
            })
        })
    };
    let cand: Vec<usize> = (0..n)
        .filter(|&i| {
            runs.get(i).is_some_and(|r| {
                !contextual.get(i).copied().unwrap_or(true)
                    && !r.has_tag
                    && r.width_in.is_finite()
                    && r.width_in >= MIN_BRANCH_IN
                    && len(r) >= r.width_in.max(12.0)
                    && !along_kept(r)
                    && !crowded(r, lines)
                    && !holds_lettering(r, lettering)
            })
        })
        .take(MAX_BRANCH_LOOK)
        .collect();
    if cand.is_empty() {
        return branch;
    }
    // Its taps into the kept ducts, and its joints with the other candidates of its width.
    let mut joints: Vec<(usize, usize, Vec2, Option<usize>)> = Vec::new();
    let mut taps = vec![false; runs.len()];
    for &i in &cand {
        let Some(a) = runs.get(i) else { continue };
        for k in 0..2 {
            let tap = kept
                .iter()
                .filter_map(|&j| runs.get(j))
                .find_map(|b| (a.width_in <= b.width_in + BRANCH_OVER_IN).then(|| end_meets(a, k, b, true)).flatten());
            if let Some(x) = tap {
                if let Some(t) = taps.get_mut(i) {
                    *t = true;
                }
                joints.push((i, k, x, None));
            }
        }
    }
    let mut links: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in &cand {
        for &j in &cand {
            let (Some(a), Some(b)) = (runs.get(i), runs.get(j)) else { continue };
            if i == j || (a.width_in - b.width_in).abs() > 0.25 * a.width_in.max(b.width_in) + 1.0 {
                continue;
            }
            for k in 0..2 {
                if let Some(x) = end_meets(a, k, b, false) {
                    links.entry(i).or_default().push(j);
                    links.entry(j).or_default().push(i);
                    joints.push((i, k, x, Some(j)));
                }
            }
        }
    }
    // Each group of joined candidates: kept when one taps a kept duct and one reaches a device.
    let mut group = vec![false; runs.len()];
    let mut accepted = vec![false; runs.len()];
    for &start in &cand {
        if group.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut members = vec![start];
        if let Some(g) = group.get_mut(start) {
            *g = true;
        }
        let mut at = 0;
        while let Some(&i) = members.get(at) {
            at += 1;
            for &j in links.get(&i).map(Vec::as_slice).unwrap_or(&[]) {
                if group.get(j).copied() == Some(false) {
                    if let Some(g) = group.get_mut(j) {
                        *g = true;
                    }
                    members.push(j);
                }
            }
        }
        let tapped = members.iter().any(|&i| taps.get(i).copied().unwrap_or(false));
        // Joined round in a loop (as many joints as pieces): a symbol's frame.
        let joints_in: std::collections::BTreeSet<(usize, usize)> =
            members.iter().flat_map(|&i| links.get(&i).map(Vec::as_slice).unwrap_or(&[]).iter().map(move |&j| (i.min(j), i.max(j)))).collect();
        if joints_in.len() >= members.len() {
            continue;
        }
        let device = members.iter().filter_map(|&i| runs.get(i)).find_map(|r| device_on(r, terms, false));
        if device.is_none() || !tapped {
            continue;
        }
        // The device a piece ends at sizes the branch (when its width agrees).
        let dev = members.iter().filter_map(|&i| runs.get(i)).find_map(|r| device_on(r, terms, true)).cloned();
        for &i in &members {
            if let Some(a) = accepted.get_mut(i) {
                *a = true;
            }
            let Some(r) = runs.get_mut(i) else { continue };
            let neck = dev
                .as_ref()
                .and_then(|d| d.size_in)
                .filter(|z| z[0].is_finite() && z[0] > 0.0 && z[1].is_finite() && z[1] >= 0.0 && neck_agrees(r.width_in, z[0]));
            let mark = dev.as_ref().map_or_else(String::new, |d| if d.mark.is_empty() { d.kind.replace('_', " ") } else { d.mark.clone() });
            match neck {
                Some(z) => {
                    r.size_basis = format!(
                        "drawn branch, no size label: its air device's ({mark}) size, {}, which its two lines' measured {:.0}\" width agrees with",
                        if z[1] > 0.0 { format!("{}x{}", z[0], z[1]) } else { format!("{}\" round", z[0]) },
                        r.width_in
                    );
                    r.width_in = z[0];
                    r.depth_in = z[1];
                    r.shape = if z[1] > 0.0 { "rect" } else { "round" }.into();
                }
                None => {
                    r.size_basis = format!(
                        "drawn branch, no size label: the measured width between its two lines at the plan's scale, {:.0}\" (nominal {:.0}x{:.0})",
                        r.width_in, r.width_in, r.depth_in
                    );
                }
            }
        }
    }
    // Their ends carried to the duct's side (a tap) and to each elbow's corner.
    let mut moved = vec![[false; 2]; runs.len()];
    for (i, k, x, other) in joints {
        if !accepted.get(i).copied().unwrap_or(false) || other.is_some_and(|j| !accepted.get(j).copied().unwrap_or(false)) {
            continue;
        }
        let Some(m) = moved.get_mut(i).and_then(|m| m.get_mut(k)) else { continue };
        if *m {
            continue;
        }
        *m = true;
        let Some(r) = runs.get_mut(i) else { continue };
        let at = if k == 0 { r.points.first_mut() } else { r.points.last_mut() };
        if let Some(p) = at {
            *p = x;
        }
    }
    for (i, a) in accepted.iter().enumerate() {
        if *a {
            if let Some(c) = contextual.get_mut(i) {
                *c = true;
            }
            if let Some(b) = branch.get_mut(i) {
                *b = true;
            }
        }
    }
    branch
}

/// Whether one of `run`'s ends goes into `eq`'s box: the end within `reach` of the box, on
/// a line along the run that meets it (the run carried on from its end enters the unit).
fn ends_in_unit(run: &DuctRun, eq: &DetectedEquipment, reach: f64) -> bool {
    let ends = [(run.points.first(), run.points.get(1)), (run.points.last(), run.points.len().checked_sub(2).and_then(|k| run.points.get(k)))];
    ends.iter().any(|(end, prev)| {
        let (Some(p), Some(q)) = (end.copied(), prev.copied()) else { return false };
        let along = p - q;
        let len = along.len();
        if len < 1e-9 {
            return false;
        }
        let u = along * (1.0 / len);
        // Step from the end toward the unit, a little at a time, up to `reach`.
        (0..=8).any(|k| {
            let at = p + u * (reach * f64::from(k) / 8.0);
            at.x >= eq.min.x && at.x <= eq.max.x && at.y >= eq.min.y && at.y <= eq.max.y
        })
    })
}

// ---- Height tag as estimated-route -----------------------------------------

/// Mark runs without height tags as `estimated-route` (their height is a guess).
fn mark_estimated_routes(runs: &mut [DuctRun]) {
    for run in runs.iter_mut() {
        if run.bottom_ft.is_none() {
            run.height_source = "estimated-route".into();
        }
    }
}

// ---- Main reader entry point -----------------------------------------------

/// Read the ductwork from a mechanical-plan DXF drawing.
///
/// `sh` is the truth sheet (for coordinate conversion); the reader only uses its placement
/// to convert model→building.  In a real pipeline, [`crate::sheet_reader`] would provide
/// the alignment instead.
pub fn read_ducts(d: &Drawing, sh: &Sheet) -> DuctNetwork {
    read_ducts_with(d, sh, &DuctOptions::default())
}

/// [`read_ducts`] with options.
pub fn read_ducts_with(d: &Drawing, _sh: &Sheet, o: &DuctOptions) -> DuctNetwork {
    let al = o.all_layers;
    let pf = o.pdf_mep_filter;
    let guessed = al && o.scale == 1.0 && !o.scale_known;
    let scale = if guessed { detect_paper_scale(d).max(0.001) } else { o.scale };
    let mut opts = *o;
    opts.scale = scale;
    // A pair's gap is the duct's width (model units per inch of building) when the scale is
    // the sheet's own, or the drawing is at building scale.
    let measured = (al && (o.scale_known || scale == 1.0) && scale.is_finite() && scale > 0.0).then_some(scale);
    // A print drawing its work over a screened background: the background is the architecture.
    let bg = al && !pf && screened_background(d);

    // 0. The units (on a sheet of any layer, before the ducts: a unit's outline is no duct's
    // side, though its sides pair up like one, and with a duct's side beside it).
    let (equipment, (controls, by_controls)) = detect_units_and_controls(d, al, pf);
    // The boxes by the controls' tags are no unit, but no duct's side either, and the place the
    // ducts there end at (a drop): read the ducts round them as round a unit.
    let evidence: Vec<DetectedEquipment> = equipment.iter().chain(by_controls.iter()).cloned().collect();
    let outlines: Vec<(Vec2, Vec2)> = if al { evidence.iter().filter(|e| e.confidence >= 0.7).map(|e| (e.min, e.max)).collect() } else { Vec::new() };

    // 1. Find parallel line pairs (DUCT layer, or all layers).
    let segs = line_segments(d);
    let pairs = duct_pairs(&segs, al, scale, pf, bg, &outlines);

    // 2. Chain pairs into runs.
    let mut runs = chain_runs(&pairs, &opts);

    // 2b. Add centreline-based runs that aren't covered by pairs (skipped in all_layers mode).
    add_centreline_runs(&mut runs, &segs, al);

    // 3. Read legend and abbreviations.
    let (legend, abbr_map) = read_legend(d);

    // 4. Attach size/height/system tags (with scale-adjusted reach for paper-scale).
    // Tags are read from ALL layers (including text layers) — no PDF filter here.
    let tags = attach_tags(&mut runs, d, &abbr_map, al, scale, measured);

    // 5. Infer systems from labels in run breaks.
    infer_systems_from_labels(&mut runs, d, &abbr_map, al);

    // 6. Snap widths and infer missing depths.
    infer_depths_and_snap(&mut runs);

    // 7. Detect fittings, terminals, equipment.
    let (mut terminals, loose) = detect_terminals_with(d, al, pf, &std::collections::BTreeSet::new());

    // 7b. In all-layers mode, filter out runs that have no tag/system/equipment evidence.
    // This removes false positives from wall/grid/border line pairs.
    // Measured at building scale (drawing inches): a pair's gap is its duct's width, so an
    // untagged branch drawn off a kept duct to an air device is read as drawn ductwork.
    let inches = measured.is_some_and(|k| (k - 1.0).abs() < 1e-9);
    if al {
        // The lines a duct's side may be drawn with (as the pairs were taken from).
        let pen: Vec<&LineSeg> = if !inches {
            Vec::new()
        } else if pf {
            segs.iter().filter(|s| is_pdf_mep_line(&s.layer)).take(MAX_SEGS).collect()
        } else {
            segs.iter().filter(|s| !(is_content_exclude(&s.layer) || (bg && s.screened))).take(MAX_SEGS).collect()
        };
        // (A duct's own size label inside it, one no run took, says it is a duct.)
        let lettering: Vec<Vec2> = if inches {
            text_entities(d).into_iter().filter(|t| parse_size_as(&t.0, true).is_none()).map(|t| t.1).take(MAX_ATTRIB_TEXTS).collect()
        } else {
            Vec::new()
        };
        filter_runs_by_context(&mut runs, &evidence, &terminals, scale, inches.then_some((pen.as_slice(), lettering.as_slice())));
    }

    let fittings = detect_fittings(d, &runs, al, pf);

    // 7c. On a print read in building inches: each air device's runout from the duct beside it,
    // then every run's system by what it serves along its connected run.
    if al && measured.is_some_and(|k| (k - 1.0).abs() < 1e-9) {
        // Typed first by what the runs read serve, so a device's runout comes off a duct of its
        // own system (a supply diffuser beside an exhaust fan's duct is fed by the supply).
        systems_by_connection(&mut runs, &terminals, &evidence, false);
        add_runouts(&mut runs, &terminals);
        systems_by_connection(&mut runs, &terminals, &evidence, true);
    }

    // 8. Infer systems from equipment proximity and terminal tags (the runs still untyped).
    infer_systems_from_equipment(&mut runs, &evidence, &terminals, inches, scale);

    // 8b. An air device tag that took no drawn box names the open end of a duct it stands by
    // or its leader points at: the device on the duct's end, of the duct's air system, sized
    // from the tag (Q6871). One that names nothing is reported.
    let unbuilt_tags = at_duct_ends(&runs, &mut terminals, loose, if al { scale } else { 1.0 });

    // 9. Mark runs without height tags as estimated-route.
    mark_estimated_routes(&mut runs);

    let abbreviations = abbr_map;

    DuctNetwork { runs, fittings, terminals, equipment, controls, tags, legend, abbreviations, unbuilt_tags }
}

/// How many times its reach a device of a tag's own mark may stand from it and still be its
/// device ([`at_duct_ends`]).
const SAME_MARK_REACH: f64 = 3.0;

/// The most runs [`at_duct_ends`] steps through for a run's air system.
const MAX_SYSTEM_HOPS: usize = 12;

/// The air device tags `labels` (no drawn box took them) placed at the open ends of `runs`
/// (drawing units, `scale` of them per building inch): each at the nearest open end its
/// lettering stands by (within its size and half again, and six letter heights, as a tag of a
/// box) or one of its leaders points at (within the duct's half width and two letter heights),
/// one device to a tag and to an end, of the duct's air system (else its mark's), sized from the
/// tag. The tags that name no end, as read.
fn at_duct_ends(runs: &[DuctRun], terminals: &mut Vec<DetectedTerminal>, labels: Vec<LooseLabel>, scale: f64) -> Vec<UnbuiltAirTag> {
    if labels.is_empty() {
        return Vec::new();
    }
    let k = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let half = |r: &DuctRun| 0.5 * if r.width_in.is_finite() && r.width_in > 0.0 { r.width_in } else { 12.0 } * k;
    let near_run = |p: Vec2, r: &DuctRun| {
        r.points.windows(2).map(|w| seg_dist(p, w[0], w[1])).fold(r.points.first().map_or(f64::INFINITY, |q| q.dist(p)), f64::min)
    };
    // Each run's open ends (no other run at it): (where, run).
    let mut ends: Vec<(Vec2, usize)> = Vec::new();
    for (i, r) in runs.iter().enumerate().take(MAX_RUNS) {
        let (Some(a), Some(b)) = (r.points.first(), r.points.last()) else { continue };
        for e in [*a, *b] {
            let joined = runs.iter().enumerate().any(|(j, o)| j != i && near_run(e, o) <= half(r) + half(o) + 2.0 * k);
            if !joined && !ends.iter().any(|(q, _)| q.dist(e) < 1e-9) {
                ends.push((e, i));
            }
        }
    }
    // The air system of a run: its own, else that of the nearest run joined to it, run by run
    // (a branch's main, the trunk the branch's main comes off).
    let system_of = |i: usize| -> Option<String> {
        let mut seen = vec![false; runs.len()];
        let mut ring = vec![i];
        for _ in 0..MAX_SYSTEM_HOPS {
            let mut next = Vec::new();
            for &a in &ring {
                let Some(r) = runs.get(a) else { continue };
                if let Some(s) = &r.system {
                    return Some(s.clone());
                }
                if let Some(x) = seen.get_mut(a) {
                    *x = true;
                }
                let ends = [r.points.first(), r.points.last()];
                for (j, o) in runs.iter().enumerate() {
                    if seen.get(j).copied().unwrap_or(true) || next.contains(&j) {
                        continue;
                    }
                    if ends.iter().flatten().any(|e| near_run(**e, o) <= half(r) + half(o) + 2.0 * k) {
                        next.push(j);
                    }
                }
            }
            if next.is_empty() {
                return None;
            }
            ring = next;
        }
        None
    };
    // Every (tag, end) pair in reach, nearest first; a tag with a device in its reach already
    // (its own, its lettering printed twice), or one of its own mark a little farther, names no
    // end.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    let mut tag_done = vec![false; labels.len()];
    for (li, l) in labels.iter().enumerate() {
        let size = l.size_in.map_or(0.0, |s| s[0].max(s[1]));
        let own = (if size > 0.0 { size * k } else { 12.0 * k }) * 1.5 + 6.0 * l.h;
        // (One of its own mark farther off: its device on a leader, the mark printed on it too.)
        let key = mark_key(&l.mark);
        let mine = |t: &DetectedTerminal| {
            box_gap(t.at, l.lo, l.hi) <= own || (mark_key(&t.mark) == key && box_gap(t.at, l.lo, l.hi) <= SAME_MARK_REACH * own)
        };
        if terminals.iter().any(mine) {
            if let Some(d) = tag_done.get_mut(li) {
                *d = true;
            }
            continue;
        }
        for (ei, (e, ri)) in ends.iter().enumerate() {
            let Some(r) = runs.get(*ri) else { continue };
            let by_label = box_gap(*e, l.lo, l.hi);
            let by_leader = l.tips.iter().map(|t| t.dist(*e)).fold(f64::INFINITY, f64::min);
            let size = if size > 0.0 { size * k } else { 2.0 * half(r) };
            if by_label <= size * 1.5 + 6.0 * l.h || by_leader <= half(r) + 2.0 * l.h {
                pairs.push((by_label.min(by_leader), li, ei));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end_done = vec![false; ends.len()];
    for (_, li, ei) in pairs {
        if tag_done.get(li).copied().unwrap_or(true) || end_done.get(ei).copied().unwrap_or(true) {
            continue;
        }
        let (Some(l), Some((e, ri))) = (labels.get(li), ends.get(ei)) else { continue };
        // An end that has its device already.
        let w = runs.get(*ri).map_or(12.0 * k, |r| 2.0 * half(r));
        if terminals.iter().any(|t| t.at.dist(*e) <= w) {
            if let Some(d) = end_done.get_mut(ei) {
                *d = true;
            }
            continue;
        }
        let kind = match system_of(*ri).as_deref() {
            Some("EA") => "exhaust_grille",
            Some("RA") => "return_grille",
            Some("SA") => "supply_diffuser",
            _ => kind_of_mark(&l.mark),
        };
        terminals.push(DetectedTerminal {
            kind: kind.into(),
            at: *e,
            confidence: 0.6,
            mark: l.mark.clone(),
            size_in: l.size_in,
            cfm: l.cfm,
            concealed: false,
            basis: format!("its tag {} at the open end of a drawn duct: the device on the duct's end, sized from its tag", l.mark),
        });
        if let Some(d) = tag_done.get_mut(li) {
            *d = true;
        }
        if let Some(d) = end_done.get_mut(ei) {
            *d = true;
        }
    }
    labels
        .into_iter()
        .zip(tag_done)
        .filter(|(_, done)| !done)
        .map(|(l, _)| UnbuiltAirTag { mark: l.mark, at: l.at, size_in: l.size_in, cfm: l.cfm })
        .collect()
}

/// Read ducts from a drawing with all-layers mode (for PDF-imported mechanical sheets).
/// Automatically detects paper-scale drawings and adjusts detection thresholds.
/// Coordinates stay in the drawing's units (paper inches for PDF imports).
/// Sizes: tag-sourced sizes are building-scale (correct); measured widths from
/// paper-scale pairs are replaced with a default if they look unreasonably small.
pub fn read_ducts_any_layer(d: &Drawing) -> DuctNetwork {
    read_ducts_any_layer_at(d, None)
}

/// [`read_ducts_any_layer`] on a sheet whose drawing units per building foot are known
/// (`units_per_ft`: a sheet left at paper size, at its printed plan scale; 12 at building scale
/// in inches). With it a pair's gap is a duct width a size tag can agree with, and wide ducts at a
/// large scale (a 60" duct at 1/4" = 1'-0") are in range; without it the scale is guessed from
/// the drawing's size.
pub fn read_ducts_any_layer_at(d: &Drawing, units_per_ft: Option<f64>) -> DuctNetwork {
    let known = units_per_ft.filter(|u| u.is_finite() && *u > 0.0).map(|u| u / 12.0);
    // A sheet at another scale (left at paper size): read in building inches, where every reach
    // and size the reader weighs is one of the building, then put back in the sheet's units.
    if let Some(k) = known
        && (k - 1.0).abs() > 1e-9
    {
        return read_scaled(d, 1.0 / k);
    }
    let paper_scale = known.unwrap_or_else(|| detect_paper_scale(d));
    let sh = Sheet::default();

    // On pen-mode PDF imports (recognised by PDF-BLACK-* layer names), filter to black layers
    // only.  Gray layers carry the architecture background which produces false-positive duct
    // pairs.  Content-mode imports (PDF-GEOMETRY, A-WALL, etc.) have no PDF-BLACK layers; the
    // filter must be off so that geometry on content layers is included.
    let pdf_filter = d.layers.iter().any(|l| l.name.to_ascii_uppercase().starts_with("PDF-BLACK"));

    if paper_scale < 0.5 {
        // Paper-scale drawing: scale detection thresholds down to paper units.
        let opts = DuctOptions { all_pairs: true, all_layers: true, scale: paper_scale.max(0.001), pdf_mep_filter: pdf_filter, scale_known: false };
        let mut net = read_ducts_with(d, &sh, &opts);
        // Runs whose sizes came from tags (confidence >= 0.85) are already in building inches.
        // Untagged runs have paper-scale widths — replace with a reasonable building-scale default.
        for run in &mut net.runs {
            if run.confidence < 0.85 {
                // No tag set the size; the measured width is paper-scale → use default.
                run.width_in = 12.0; // 12" default duct
                run.depth_in = 12.0;
            }
        }
        net
    } else {
        let mut net = read_ducts_with(
            d,
            &sh,
            &DuctOptions { all_pairs: true, all_layers: true, pdf_mep_filter: pdf_filter, scale: known.unwrap_or(1.0), scale_known: known.is_some() },
        );
        // On content-mode imports (no PDF-BLACK layers), wall pairs that survived the context
        // filter can still inflate duct footage.  Drop short untagged runs (< 5 ft building).
        if !pdf_filter {
            let five_ft = 60.0 * known.unwrap_or(1.0);
            // (A branch kept for joining its duct to its air device is no wall pair, Q6882.)
            net.runs.retain(|r| {
                r.confidence >= 0.85 || !r.size_basis.is_empty() || {
                    let len: f64 = r.points.windows(2).map(|w| w[0].dist(w[1])).sum();
                    len >= five_ft
                }
            });
        }
        net
    }
}

/// [`read_ducts_any_layer_at`] for a drawing `up` times smaller than building inches: read on a
/// copy scaled up to building inches, the network's places scaled back down (its sizes are the
/// building's, from the tags or measured at building scale).
fn read_scaled(d: &Drawing, up: f64) -> DuctNetwork {
    let m = cadaddy_geom::Mat3::scale(up, up);
    let mut big = d.clone();
    let mut store = cadaddy_doc::EntityStore::new();
    store.push_many(
        d.model
            .iter()
            .take(MAX_SEGS * 4)
            .map(|e| {
                let mut e = (**e).clone();
                e.kind.transform(&m);
                e
            })
            .collect(),
    );
    big.model = store;
    let mut net = read_ducts_any_layer_at(&big, Some(12.0));
    let down = |p: Vec2| p * (1.0 / up);
    for r in &mut net.runs {
        for p in &mut r.points {
            *p = down(*p);
        }
    }
    for f in &mut net.fittings {
        f.at = down(f.at);
    }
    for t in &mut net.terminals {
        t.at = down(t.at);
    }
    for e in &mut net.equipment {
        e.min = down(e.min);
        e.max = down(e.max);
    }
    for t in &mut net.tags {
        t.at = down(t.at);
    }
    for t in &mut net.unbuilt_tags {
        t.at = down(t.at);
    }
    net
}

/// Detect whether this is a paper-scale drawing (small extents, like a PDF import).
/// Returns a scale factor: 1.0 for building-scale, < 1.0 for paper-scale.
/// At 1/8" = 1'-0" scale, scale_factor ≈ 0.0104 (1 paper inch = 96 building inches).
pub fn detect_paper_scale_pub(d: &Drawing) -> f64 {
    detect_paper_scale(d)
}

fn detect_paper_scale(d: &Drawing) -> f64 {
    let mut xmin = f64::INFINITY;
    let mut xmax = f64::NEG_INFINITY;
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    let mut count = 0usize;
    for e in d.model.iter().take(5000) {
        match &e.kind {
            EntityKind::Line(l) => {
                for p in [l.a.xy(), l.b.xy()] {
                    if p.is_finite() {
                        xmin = xmin.min(p.x);
                        xmax = xmax.max(p.x);
                        ymin = ymin.min(p.y);
                        ymax = ymax.max(p.y);
                        count += 1;
                    }
                }
            }
            EntityKind::LwPolyline(p) => {
                for v in p.vertices.iter().take(100) {
                    if v.p.is_finite() {
                        xmin = xmin.min(v.p.x);
                        xmax = xmax.max(v.p.x);
                        ymin = ymin.min(v.p.y);
                        ymax = ymax.max(v.p.y);
                        count += 1;
                    }
                }
            }
            _ => {}
        }
    }
    if count < 10 || xmax <= xmin || ymax <= ymin {
        return 1.0;
    }
    let w = xmax - xmin;
    let h = ymax - ymin;
    let diag = (w * w + h * h).sqrt();
    // A building-scale floor plan would be > 200 inches across (a 17' room).
    // A paper-scale sheet is typically 24-54 inches across.
    if diag < 100.0 {
        // Paper scale: estimate factor from diagonal.
        // A typical building floor is ~3000-6000 inches across.
        // A D-size sheet is ~54" x 34" → diagonal ~64".
        // Factor = paper_diagonal / typical_building_diagonal ≈ 64 / 4000 ≈ 0.016.
        // But we don't know the exact building size, so use the diag to scale thresholds.
        diag / 4000.0 // rough estimate
    } else {
        1.0
    }
}

/// Read ducts and score against truth for a single mechanical sheet.
pub fn read_and_score(d: &Drawing, t: &Truth, sh: &Sheet) -> score::RunScore {
    read_and_score_with(d, t, sh, &DuctOptions::default())
}

/// [`read_and_score`] with options.
pub fn read_and_score_with(d: &Drawing, t: &Truth, sh: &Sheet, o: &DuctOptions) -> score::RunScore {
    let network = read_ducts_with(d, sh, o);
    let found = network.to_found_runs(sh);
    let level = sh.level.clone().unwrap_or_default();
    score::score_runs(t, &level, "duct", &found, MATCH_TOL_FT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_size_rectangular() {
        assert_eq!(parse_size("24x12"), Some([24.0, 12.0]));
        assert_eq!(parse_size("24\"x12\""), Some([24.0, 12.0]));
        assert_eq!(parse_size("36x18 BOT @ 10'-6\""), Some([36.0, 18.0]));
    }

    #[test]
    fn parse_size_round() {
        assert_eq!(parse_size("10\"Ø"), Some([10.0, 0.0]));
        assert_eq!(parse_size("12\" DIA"), Some([12.0, 0.0]));
        assert_eq!(parse_size("8\"Ø"), Some([8.0, 0.0]));
    }

    #[test]
    fn parse_size_print_forms() {
        // A diameter sign as a print's text gives it (lower case, the technical sign).
        assert_eq!(parse_size("12\"\u{f8}"), Some([12.0, 0.0]));
        assert_eq!(parse_size("14\u{f8}"), Some([14.0, 0.0]));
        assert_eq!(parse_size("20\u{2300}"), Some([20.0, 0.0]));
        // Width over depth.
        assert_eq!(parse_size("24/12"), Some([24.0, 12.0]));
        assert_eq!(parse_size("60/18 TOD @ 12'-0\""), Some([60.0, 18.0]));
        // On a print read from any layer a height, a scale, a fraction and a date are no size.
        assert_eq!(parse_size_as("TOD @ 12'-5\"", true), None);
        assert_eq!(parse_size_as("SCALE: 1/8\" = 1'-0\"", true), None);
        assert_eq!(parse_size_as("3/4\"", true), None);
        assert_eq!(parse_size_as("11/15/2026", true), None);
        assert_eq!(parse_size_as("12\"\u{f8}", true), Some([12.0, 0.0]));
    }

    #[test]
    fn a_tag_names_a_pair_as_wide_as_it_says() {
        assert!(width_agrees(24.0, [24.0, 12.0]));
        assert!(width_agrees(26.0, [24.0, 12.0]), "lining drawn outside the duct");
        assert!(width_agrees(12.0, [24.0, 12.0]), "drawn on its side");
        assert!(!width_agrees(36.0, [24.0, 12.0]), "a unit's outline beside it");
        assert!(!width_agrees(3.0, [12.0, 0.0]), "the tag's own lettering");
        assert!(width_agrees(12.5, [12.0, 0.0]));
        assert!(!width_agrees(f64::NAN, [12.0, 0.0]));
    }

    #[test]
    fn a_units_outline_is_no_duct_side() {
        let seg = |a: (f64, f64), b: (f64, f64)| LineSeg { a: Vec2::new(a.0, a.1), b: Vec2::new(b.0, b.1), layer: "A-WALL".into(), screened: false };
        let unit = [(Vec2::new(0.0, 0.0), Vec2::new(96.0, 60.0))];
        assert!(on_outline(&seg((0.0, 60.0), (96.0, 60.0)), &unit));
        assert!(on_outline(&seg((96.0, 0.0), (96.0, 60.0)), &unit));
        // A duct leaving the unit: across its side, or running on past it.
        assert!(!on_outline(&seg((96.0, 24.0), (400.0, 24.0)), &unit));
        assert!(!on_outline(&seg((0.0, 60.0), (300.0, 60.0)), &unit));
    }

    #[test]
    fn a_ducts_two_sides_are_one_pen() {
        // A heavy duct side 30" from a screened wall face, and from a thin line: no pairs. Its
        // own other side, 12" away in the same pen: a duct.
        let seg = |y: f64, layer: &str, screened: bool| LineSeg { a: Vec2::new(0.0, y), b: Vec2::new(240.0, y), layer: layer.into(), screened };
        let segs = [seg(0.0, "A-WALL", false), seg(30.0, "A-WALL", true), seg(-30.0, "PDF-GEOMETRY", false), seg(12.0, "A-WALL", false)];
        let pairs = duct_pairs(&segs, true, 1.0, false, false, &[]);
        assert_eq!(pairs.len(), 1, "{pairs:?}");
        assert!(pairs.iter().all(|p| (p.half_w - 6.0).abs() < 1e-9));
        // Lettering strokes are no duct sides.
        let glyphs = [seg(0.0, cadaddy_io::pdf_read::SHX_SOURCE_LAYER, false), seg(3.0, cadaddy_io::pdf_read::SHX_SOURCE_LAYER, false)];
        assert!(duct_pairs(&glyphs, true, 1.0, false, false, &[]).is_empty());
    }

    #[test]
    fn parse_height_tags() {
        assert_eq!(parse_height("BOT @ 10'-0\"", 1.0), Some(10.0));
        assert_eq!(parse_height("CL @ 10'-6\"", 1.0), Some(10.0));
        assert_eq!(parse_height("TOP @ 11'-0\"", 1.0), Some(10.0));
        assert!(parse_height("24x12", 1.0).is_none());
    }

    #[test]
    fn parse_feet_inches_values() {
        assert_eq!(parse_feet_inches("10'-6\""), Some(126.0));
        assert_eq!(parse_feet_inches("9'-0\""), Some(108.0));
        assert_eq!(parse_feet_inches("12'-0\""), Some(144.0));
    }

    #[test]
    fn chaining_skips_used_pairs_instead_of_stopping() {
        // Pair 1 is chained into pair 0's run; pair 2 is another duct and must still be found
        // (it was lost when the loop stopped at the first used pair). Pair 3 lies along the
        // first duct again (its walls paired another way) and is not a second run.
        let p = |a: (f64, f64), b: (f64, f64)| DuctPair { c0: Vec2::new(a.0, a.1), c1: Vec2::new(b.0, b.1), half_w: 6.0 };
        let pairs = [p((0.0, 0.0), (100.0, 0.0)), p((100.0, 0.0), (200.0, 0.0)), p((0.0, 300.0), (150.0, 300.0)), p((20.0, 1.0), (180.0, 1.0))];
        let runs = chain_runs(&pairs, &DuctOptions { all_pairs: true, ..Default::default() });
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert!(runs.iter().any(|r| r.points.iter().all(|q| (q.y - 300.0).abs() < 1e-9)));
        // As tuned on the vector sheets: the chaining stops at the used pair.
        assert_eq!(chain_runs(&pairs, &DuctOptions::default()).len(), 1);
    }

    #[test]
    fn unconfirmed_ocr_words_are_not_duct_tags() {
        // A 50 ft pair of lines is a duct when a size tag sits on it. The same tag read by the
        // PDF import's stroke OCR on a page without hidden text (two ticks beside a stroke read
        // as a size) is not evidence: the pair stays out, as before that OCR ran.
        let sheet = |style: &str| {
            let mut d = Drawing::new_imperial();
            let mut add = |kind: EntityKind| {
                d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), kind).expect("add");
            };
            for y in [0.0, 12.0] {
                add(EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(0.0, y, 0.0), b: cadaddy_geom::Vec3::new(600.0, y, 0.0) }));
            }
            add(EntityKind::Text(cadaddy_doc::Text {
                insert: cadaddy_geom::Vec3::new(300.0, 16.0, 0.0),
                align_pt: None,
                height: 4.0,
                value: "24x12".into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: style.into(),
                halign: cadaddy_doc::HAlign::Left,
                valign: cadaddy_doc::VAlign::Baseline,
            }));
            d
        };
        let tagged = read_ducts_any_layer(&sheet("Standard"));
        assert_eq!(tagged.runs.len(), 1, "a tagged pair is a duct: {:?}", tagged.runs);
        assert_eq!(text_entities(&sheet(cadaddy_io::pdf_read::OCR_TEXT_STYLE)).len(), 0);
        let ocr = read_ducts_any_layer(&sheet(cadaddy_io::pdf_read::OCR_TEXT_STYLE));
        assert!(ocr.runs.is_empty() && ocr.tags.is_empty(), "an OCR guess makes no duct: {:?}", ocr.runs);
    }

    /// A sheet with `grilles` (return grille symbols: a 24" box with three cross lines, at
    /// each centre, on `layer`), a 20x20 tile hatch of the same cells, and `texts`.
    fn grille_sheet(layer: &str, grilles: &[[f64; 2]], hatch: bool, texts: &[(&str, [f64; 2])]) -> Drawing {
        let mut d = Drawing::new_imperial();
        let common = cadaddy_doc::Common { layer: layer.into(), ..Default::default() };
        let mut add = |kind: EntityKind| {
            d.add(&cadaddy_doc::Space::Model, common.clone(), kind).expect("add");
        };
        let mut cell = |c: [f64; 2]| {
            let h = 12.0;
            let corners = [[c[0] - h, c[1] - h], [c[0] + h, c[1] - h], [c[0] + h, c[1] + h], [c[0] - h, c[1] + h]];
            let vertices = corners.iter().map(|p| cadaddy_geom::PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
            add(EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }));
            for k in [-0.5, 0.0, 0.5] {
                let y = c[1] + k * h;
                add(EntityKind::Line(cadaddy_doc::Line {
                    a: cadaddy_geom::Vec3::new(c[0] - h, y, 0.0),
                    b: cadaddy_geom::Vec3::new(c[0] + h, y, 0.0),
                }));
            }
        };
        for g in grilles {
            cell(*g);
        }
        if hatch {
            for i in 0..20 {
                for j in 0..20 {
                    cell([5000.0 + 24.0 * f64::from(i), 5000.0 + 24.0 * f64::from(j)]);
                }
            }
        }
        for (t, at) in texts {
            d.add(
                &cadaddy_doc::Space::Model,
                cadaddy_doc::Common::default(),
                EntityKind::Text(cadaddy_doc::Text {
                    insert: cadaddy_geom::Vec3::new(at[0], at[1], 0.0),
                    align_pt: None,
                    height: 4.0,
                    value: (*t).into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: cadaddy_doc::HAlign::Left,
                    valign: cadaddy_doc::VAlign::Baseline,
                }),
            )
            .expect("text");
        }
        d
    }

    /// A plan's trunk (a pair of lines 14" apart in the plan's pen, its size tag beside it) at
    /// `y`, from `x0` to `x1`, on the sheet `d` (building inches).
    fn trunk(d: &mut Drawing, layer: &str, y: f64, x0: f64, x1: f64, tag: &str) {
        let common = cadaddy_doc::Common { layer: layer.into(), ..Default::default() };
        for side in [y, y + 14.0] {
            d.add(
                &cadaddy_doc::Space::Model,
                common.clone(),
                EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(x0, side, 0.0), b: cadaddy_geom::Vec3::new(x1, side, 0.0) }),
            )
            .expect("side");
        }
        let at = [(x0 + x1) / 2.0, y + 18.0];
        let tagged = grille_sheet(layer, &[], false, &[(tag, at)]);
        for e in tagged.model.iter() {
            d.add(&cadaddy_doc::Space::Model, e.common.clone(), e.kind.clone()).expect("tag");
        }
    }

    #[test]
    fn a_system_word_is_a_label_of_its_own() {
        let map = BTreeMap::new();
        // Letters inside another word name no system: a room's AREA, a GRAVITY vent.
        assert_eq!(extract_system("STORAGE AREA", &map), None);
        assert_eq!(extract_system("GRAVITY VENT", &map), None);
        assert_eq!(extract_system("16\"x16\" EA", &map), Some("EA".into()));
        // A sentence of a note is no label (its EA is "each").
        assert_eq!(extract_system("PROVIDE ONE FIRE DAMPER EA SIDE OF WALL", &map), None);
    }

    /// Q6875: a supply trunk with two diffusers beside it, each tagged with its mark, its round
    /// neck size and its airflow, their runouts (a collar and flex the plan draws too short and
    /// curved to pair) not read as runs. Each diffuser gets its runout, a run of its neck size from
    /// the trunk's side to it, marked inferred; the trunk is supply by what it serves, though a
    /// room name beside it has the letters EA in it.
    #[test]
    fn each_air_device_gets_its_runout_of_its_neck_size_and_the_trunk_is_what_it_serves() {
        let texts = [
            ("S1", [40.0, 4.0]),
            ("10\"Ø", [40.0, -1.0]),
            ("300", [41.0, -6.0]),
            ("S1", [440.0, 4.0]),
            ("10\"Ø", [440.0, -1.0]),
            ("250", [441.0, -6.0]),
            ("STORAGE AREA", [300.0, 80.0]),
        ];
        let mut d = grille_sheet("M-HVAC", &[[0.0, 0.0], [400.0, 0.0]], true, &texts);
        trunk(&mut d, "M-HVAC", 60.0, -100.0, 600.0, "14\"x12\"");
        let net = read_ducts_any_layer_at(&d, Some(12.0));
        let runouts: Vec<&DuctRun> = net.runs.iter().filter(|r| r.made == cadaddy_walk3d::Made::Inferred).collect();
        assert_eq!(runouts.len(), 2, "one runout per diffuser: {:?}", net.runs);
        for r in &runouts {
            assert_eq!((r.shape.as_str(), r.width_in, r.system.as_deref()), ("round", 10.0, Some("SA")));
            let len: f64 = r.points.windows(2).map(|w| w[0].dist(w[1])).sum();
            assert!((len - 60.0).abs() < 1.0, "from the trunk's side to the diffuser: {len}");
            assert!(r.basis.contains("neck size"), "{}", r.basis);
        }
        let trunk = net.runs.iter().find(|r| r.made == cadaddy_walk3d::Made::Drawn && (r.width_in - 14.0).abs() < 0.01).expect("the trunk");
        assert_eq!(trunk.system.as_deref(), Some("SA"), "the trunk feeds supply diffusers");
    }

    /// A diffuser on the trunk itself, or one fed by a run read to it, gets no runout; one farther
    /// from every duct than a runout reaches gets none either.
    #[test]
    fn a_fed_or_far_air_device_gets_no_runout() {
        let texts = [
            ("S1", [40.0, 4.0]),
            ("10\"Ø", [40.0, -1.0]),
            ("300", [41.0, -6.0]),
            ("S1", [440.0, 4.0]),
            ("10\"Ø", [440.0, -1.0]),
            ("250", [441.0, -6.0]),
        ];
        // The first diffuser under the trunk, the second 20 ft from it.
        let mut d = grille_sheet("M-HVAC", &[[0.0, 0.0], [400.0, 0.0]], true, &texts);
        trunk(&mut d, "M-HVAC", -7.0, -100.0, 100.0, "14\"x12\"");
        let net = read_ducts_any_layer_at(&d, Some(12.0));
        assert!(net.runs.iter().all(|r| r.made == cadaddy_walk3d::Made::Drawn), "{:?}", net.runs);
    }

    /// Q6922: a pair of a plan's other lines (two neighbouring drops, a room's walls) passing an
    /// air device is no duct, however long; an untagged duct that ends at its air device is one.
    #[test]
    fn a_pair_passing_an_air_device_is_no_duct_one_ending_at_it_is() {
        let texts = [("S1", [30.0, 16.0]), ("10\"Ø", [30.0, 11.0]), ("S1", [278.0, -280.0]), ("10\"Ø", [278.0, -285.0])];
        let mut d = grille_sheet("M-HVAC", &[[24.0, 0.0], [272.0, -295.0]], true, &texts);
        // A labelled trunk far from both (the sheet draws ductwork; no runout reaches them).
        trunk(&mut d, "M-HVAC", 1000.0, -100.0, 600.0, "14\"x12\"");
        let line = |d: &mut Drawing, a: [f64; 2], b: [f64; 2]| {
            let common = cadaddy_doc::Common { layer: "M-HVAC".into(), ..Default::default() };
            d.add(
                &cadaddy_doc::Space::Model,
                common,
                EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(a[0], a[1], 0.0), b: cadaddy_geom::Vec3::new(b[0], b[1], 0.0) }),
            )
            .expect("line");
        };
        // Two lines 48" apart, 20 ft long, the first diffuser between them.
        line(&mut d, [0.0, -120.0], [0.0, 120.0]);
        line(&mut d, [48.0, -120.0], [48.0, 120.0]);
        // A 10" duct, 5 ft long, ending at the second.
        line(&mut d, [200.0, -300.0], [260.0, -300.0]);
        line(&mut d, [200.0, -290.0], [260.0, -290.0]);
        let net = read_ducts_any_layer_at(&d, Some(12.0));
        let drawn: Vec<&DuctRun> = net.runs.iter().filter(|r| r.made == cadaddy_walk3d::Made::Drawn).collect();
        assert!(!drawn.iter().any(|r| (r.width_in - 48.0).abs() < 2.0), "the pair passing the diffuser: {:?}", net.runs);
        assert!(
            drawn.iter().any(|r| (r.width_in - 10.0).abs() < 1.0 && r.points.iter().all(|p| (p.y + 295.0).abs() < 1.0)),
            "the duct ending at its diffuser: {:?}",
            net.runs
        );
    }

    #[test]
    fn hatch_cells_are_not_grilles() {
        // 400 tile cells that each look like a return grille, as a PDF's hatch comes in.
        let d = grille_sheet("M-HVAC", &[], true, &[("RG-1", [5100.0, 5100.0])]);
        let t = detect_terminals(&d, true, false);
        assert!(t.is_empty(), "hatch read as {} grilles", t.len());
        // On a CAD sheet's device layer too.
        let d = grille_sheet("DEVICE", &[], true, &[]);
        assert!(detect_terminals(&d, false, false).is_empty());
    }

    /// A print's page: boxes with inner bars, lines and texts, each in black or in the screened
    /// grey of the background a trade's plan is printed over.
    struct Print {
        d: Drawing,
    }

    impl Print {
        fn new() -> Self {
            Print { d: Drawing::new_imperial() }
        }
        fn common(grey: bool, layer: &str) -> cadaddy_doc::Common {
            let color = if grey { cadaddy_color::Color::True(cadaddy_color::Rgb(171, 171, 171)) } else { cadaddy_color::Color::Index(7) };
            cadaddy_doc::Common { layer: layer.into(), color, ..Default::default() }
        }
        fn line(&mut self, grey: bool, a: [f64; 2], b: [f64; 2]) {
            let kind =
                EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(a[0], a[1], 0.0), b: cadaddy_geom::Vec3::new(b[0], b[1], 0.0) });
            self.d.add(&cadaddy_doc::Space::Model, Self::common(grey, "PDF-GEOMETRY"), kind).expect("line");
        }
        /// A box `half` wide each way with bars across it (a grille's, a dresser's drawers).
        fn barred_box(&mut self, grey: bool, c: [f64; 2], half: f64) {
            self.framed_bars(grey, grey, c, half);
        }
        /// [`Self::barred_box`] with its frame and its bars in pens of their own.
        fn framed_bars(&mut self, grey_frame: bool, grey: bool, c: [f64; 2], half: f64) {
            let corners = [[c[0] - half, c[1] - half], [c[0] + half, c[1] - half], [c[0] + half, c[1] + half], [c[0] - half, c[1] + half]];
            let vertices = corners.iter().map(|p| cadaddy_geom::PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
            let kind = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
            self.d.add(&cadaddy_doc::Space::Model, Self::common(grey_frame, "PDF-GEOMETRY"), kind).expect("box");
            for k in [-0.5, 0.0, 0.5] {
                self.line(grey, [c[0] - half, c[1] + k * half], [c[0] + half, c[1] + k * half]);
            }
        }
        fn text(&mut self, grey: bool, layer: &str, v: &str, at: [f64; 2], height: f64) {
            let kind = EntityKind::Text(cadaddy_doc::Text {
                insert: cadaddy_geom::Vec3::new(at[0], at[1], 0.0),
                align_pt: None,
                height,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::Left,
                valign: cadaddy_doc::VAlign::Baseline,
            });
            self.d.add(&cadaddy_doc::Space::Model, Self::common(grey, layer), kind).expect("text");
        }
        /// Walls in the background and pieces of the trade's work in black, enough of each.
        fn with_both_pens(mut self) -> Self {
            for i in 0..25 {
                let x = 3000.0 + 40.0 * f64::from(i);
                self.line(true, [x, 0.0], [x, 300.0]);
                self.line(false, [x, 400.0], [x + 20.0, 400.0]);
            }
            self
        }
    }

    #[test]
    fn a_prints_screened_background_furniture_is_no_air_device() {
        // A guest room's dresser and armchair printed in the screened background (boxes with
        // drawer lines), a sheet callout `M-9` lettered large beside them (it once tagged every
        // box within six of its heights); a real return grille in black, tagged `RG-5`.
        let mut p = Print::new().with_both_pens();
        p.barred_box(true, [500.0, 500.0], 14.0);
        p.barred_box(true, [560.0, 470.0], 10.0);
        p.text(false, "TEXT", "M-9", [520.0, 540.0], 60.0);
        p.text(true, "TEXT", "GUEST ROOM", [470.0, 560.0], 9.0);
        p.barred_box(false, [1500.0, 500.0], 12.0);
        p.text(false, "TEXT", "RG-5", [1520.0, 515.0], 9.0);
        // One tagged in the print's hidden text (its searchable words, on a layer of the
        // background's grey): a tag all the same.
        let mut hidden = cadaddy_doc::Layer::new(cadaddy_io::pdf_read::HIDDEN_TEXT_LAYER);
        hidden.color = cadaddy_color::Color::Index(8);
        p.d.layers.push(hidden);
        p.barred_box(false, [2000.0, 500.0], 12.0);
        let tag = EntityKind::Text(cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(2020.0, 515.0, 0.0),
            align_pt: None,
            height: 9.0,
            value: "RG-6".into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::Left,
            valign: cadaddy_doc::VAlign::Baseline,
        });
        let on_hidden = cadaddy_doc::Common { layer: cadaddy_io::pdf_read::HIDDEN_TEXT_LAYER.into(), ..Default::default() };
        p.d.add(&cadaddy_doc::Space::Model, on_hidden, tag).expect("hidden tag");
        // A wall grille whose frame is the wall's (screened), its bars the trade's, tagged.
        p.framed_bars(true, false, [2500.0, 500.0], 12.0);
        p.text(false, "TEXT", "RG-7", [2520.0, 515.0], 9.0);
        let got: Vec<(String, [f64; 2])> = detect_terminals(&p.d, true, false).iter().map(|t| (t.kind.clone(), [t.at.x, t.at.y])).collect();
        let grille = |x: f64| ("return_grille".to_string(), [x, 500.0]);
        assert_eq!(got, [grille(1500.0), grille(2000.0), grille(2500.0)]);
        // A print drawn all in one pen (no background to leave out) reads its boxes as before.
        let mut one = Print::new();
        one.barred_box(true, [500.0, 500.0], 14.0);
        one.text(true, "TEXT", "RG-5", [520.0, 515.0], 9.0);
        assert_eq!(detect_terminals(&one.d, true, false).len(), 1);
    }

    /// A ceiling diffuser as a print's paths draw it: its outline one open path that leaves the
    /// neck's opening in its top side, its face's frame drawn on into the diagonals to the
    /// outline's corners, and its tag `CD-4` with its size and airflow beside it. It is a supply
    /// diffuser (once, though a second path draws its outline again), and so is one whose face
    /// is a plain frame with its round neck in it; an X in a closed box is an exhaust grille
    /// still, a box with bars across it a return grille; three sides of a box with an X in them
    /// are no device, nor is an exhaust fan's box by its mark.
    #[test]
    fn a_diffuser_whose_outline_a_print_draws_in_pieces_is_read() {
        let mut p = Print::new().with_both_pens();
        let path = |p: &mut Print, pts: &[[f64; 2]], closed: bool| {
            let vertices = pts.iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
            let kind = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false });
            p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), kind).expect("path");
        };
        let (cx, cy, o, i) = (1000.0, 500.0, 11.6, 5.8);
        let outline = [[cx - 4.0, cy + o], [cx - o, cy + o], [cx - o, cy - o], [cx + o, cy - o], [cx + o, cy + o], [cx + 4.0, cy + o]];
        path(&mut p, &outline, false);
        // The same outline once more, closed by the flag, going back over its top.
        path(&mut p, &[[cx + o, cy + o], [cx + o, cy - o], [cx - o, cy - o], [cx - o, cy + o], [cx - 4.0, cy + o], [cx - o, cy + o]], true);
        path(&mut p, &[[cx - o, cy + o], [cx - i, cy + i], [cx - i, cy - i], [cx + i, cy - i], [cx + o, cy - o]], false);
        path(&mut p, &[[cx + o, cy + o], [cx + i, cy + i], [cx + i, cy - i]], false);
        path(&mut p, &[[cx - o, cy - o], [cx - i, cy - i]], false);
        // The face's top in two short pieces either side of the neck.
        path(&mut p, &[[cx - i, cy + i], [cx - 3.0, cy + i]], false);
        path(&mut p, &[[cx + 3.0, cy + i], [cx + i, cy + i]], false);
        p.text(false, "TEXT", "CD-4", [cx - 45.0, cy + 4.0], 4.5);
        p.text(false, "TEXT", "180", [cx - 45.0, cy - 4.0], 4.5);
        // A diffuser with a plain frame for its face and its round neck in it, tagged.
        let (sx, sy) = (1150.0, 500.0);
        path(&mut p, &[[sx - 8.0, sy - 8.0], [sx + 8.0, sy - 8.0], [sx + 8.0, sy + 8.0], [sx - 8.0, sy + 8.0]], true);
        path(&mut p, &[[sx - 5.0, sy - 5.0], [sx + 5.0, sy - 5.0], [sx + 5.0, sy + 5.0], [sx - 5.0, sy + 5.0]], true);
        let neck = EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::new(sx, sy, 0.0), radius: 3.0 });
        p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), neck).expect("neck");
        p.text(false, "TEXT", "CD-2", [sx + 12.0, sy], 4.5);
        // A return grille: a box with bars across it, tagged.
        p.barred_box(false, [1450.0, 500.0], 8.0);
        p.text(false, "TEXT", "RG-8", [1462.0, 500.0], 4.5);
        // The exhaust grille: a closed box with an X, tagged.
        let (gx, gy) = (1300.0, 500.0);
        path(&mut p, &[[gx - 8.0, gy - 8.0], [gx + 8.0, gy - 8.0], [gx + 8.0, gy + 8.0], [gx - 8.0, gy + 8.0]], true);
        p.line(false, [gx - 8.0, gy - 8.0], [gx + 8.0, gy + 8.0]);
        p.line(false, [gx - 8.0, gy + 8.0], [gx + 8.0, gy - 8.0]);
        p.text(false, "TEXT", "EG-6", [gx + 12.0, gy], 4.5);
        // A duct's box drawn with a double line (a second square just inside the first), a
        // grille's tag by it: no grille.
        let (qx, qy) = (1900.0, 500.0);
        path(&mut p, &[[qx - 7.4, qy - 7.4], [qx + 7.4, qy - 7.4], [qx + 7.4, qy + 7.4], [qx - 7.4, qy + 7.4]], true);
        path(&mut p, &[[qx + 6.9, qy + 6.6], [qx + 6.9, qy - 6.6], [qx - 6.9, qy - 6.6], [qx - 6.9, qy + 6.6], [qx + 6.9, qy + 6.6]], false);
        p.text(false, "TEXT", "RG-9", [qx + 12.0, qy], 4.5);
        // An exhaust fan's box drawn in pieces (a frame in it) by its mark `EF` over its number,
        // a grille's tag farther off.
        let (fx, fy) = (1750.0, 500.0);
        path(
            &mut p,
            &[[fx - 2.0, fy + 8.0], [fx - 8.0, fy + 8.0], [fx - 8.0, fy - 8.0], [fx + 8.0, fy - 8.0], [fx + 8.0, fy + 8.0], [fx + 2.0, fy + 8.0]],
            false,
        );
        path(&mut p, &[[fx - 4.0, fy - 4.0], [fx + 4.0, fy - 4.0], [fx + 4.0, fy + 4.0], [fx - 4.0, fy + 4.0]], true);
        p.text(false, "TEXT", "EF", [fx + 14.0, fy + 2.0], 4.5);
        p.text(false, "TEXT", "5", [fx + 15.0, fy - 5.0], 4.5);
        p.text(false, "TEXT", "RG-11", [fx - 40.0, fy + 20.0], 4.5);
        // Three sides of a box with an X in them (casework), tagged all the same.
        let (ux, uy) = (1600.0, 500.0);
        path(&mut p, &[[ux - 10.0, uy + 10.0], [ux - 10.0, uy - 10.0], [ux + 10.0, uy - 10.0], [ux + 10.0, uy + 10.0]], false);
        p.line(false, [ux - 10.0, uy - 10.0], [ux + 10.0, uy + 10.0]);
        p.line(false, [ux - 10.0, uy + 10.0], [ux + 10.0, uy - 10.0]);
        p.text(false, "TEXT", "EG-7", [ux + 14.0, uy], 4.5);
        let got: Vec<(String, [f64; 2])> =
            detect_terminals(&p.d, true, false).iter().map(|t| (t.kind.clone(), [t.at.x.round(), t.at.y.round()])).collect();
        let mut got = got;
        got.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        let want = [("supply_diffuser", [cx, cy]), ("supply_diffuser", [sx, sy]), ("exhaust_grille", [gx, gy]), ("return_grille", [1450.0, 500.0])];
        assert_eq!(got, want.map(|(k, at)| (k.to_string(), at)));
    }

    #[test]
    fn a_units_tag_beside_its_control_or_over_a_room_number_is_no_unit() {
        let mut p = Print::new().with_both_pens();
        // The thermostat's label `FCU-7` with its `T` (the thermostat of FCU-7), and one in one
        // text; the unit itself tagged `FCU` over `7` in the room it stands in.
        p.text(false, "TEXT", "FCU-7", [100.0, 100.0], 4.0);
        p.text(false, "TEXT", "T", [125.0, 100.0], 4.0);
        p.text(false, "TEXT", "FCU-8 TSTAT", [100.0, 200.0], 4.0);
        p.text(false, "TEXT", "FCU", [400.0, 400.0], 4.0);
        p.text(false, "TEXT", "7", [403.0, 393.0], 4.0);
        // Rooms named for what stands in them: `AHU` over its number `908`, `AHU ROOM 907` in a
        // box (the room's outline); a size tag of usual lettering; a misread glyph 50 times as
        // tall as the lettering.
        p.text(false, "TEXT", "AHU", [700.0, 400.0], 4.0);
        p.text(false, "TEXT", "908", [702.0, 393.0], 3.0);
        let corners = [[900.0, 900.0], [960.0, 900.0], [960.0, 960.0], [900.0, 960.0]];
        let vertices = corners.iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
        let outline = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
        p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), outline).expect("room");
        p.text(false, "TEXT", "AHU ROOM 907", [910.0, 930.0], 4.0);
        p.text(false, "TEXT", "12\"x8\"", [1200.0, 400.0], 4.0);
        p.text(false, "TEXT", "PTAC", [1600.0, 900.0], 200.0);
        let got: Vec<(String, String, [f64; 2])> = detect_equipment(&p.d, true, false)
            .iter()
            .map(|e| (e.kind.clone(), e.tag.clone(), [((e.min.x + e.max.x) / 2.0).round(), ((e.min.y + e.max.y) / 2.0).round()]))
            .collect();
        assert_eq!(got, [("fan_coil_unit".to_string(), "FCU-7".to_string(), [402.0, 397.0])]);
    }

    #[test]
    fn a_units_tag_by_a_sensor_builds_the_sensor_serving_it_and_a_stamp_names_no_unit() {
        // A floor plan's space sensor (`S`, the tag `RTU-1` printed beside it) by a duct drop's
        // box, and a sensor with its unit's tag `RTU-2` stacked over it (Q6897); an approval
        // stamp's box with `DEVELOPMENT SERVICES` in it (`ERV` inside a word is no mark); the
        // roof's kitchen exhaust fan and outdoor air unit by their own boxes.
        let mut p = Print::new().with_both_pens();
        let boxed = |p: &mut Print, lo: [f64; 2], hi: [f64; 2]| {
            let corners = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
            let vertices = corners.iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
            let outline =
                EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
            p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), outline).expect("box");
        };
        boxed(&mut p, [470.0, 490.0], [492.0, 538.0]);
        p.text(false, "TEXT", "RTU-1", [489.0, 521.0], 4.6);
        p.text(false, "TEXT", "S", [511.0, 522.0], 3.9);
        p.text(false, "TEXT", "RTU-2", [1012.0, 454.0], 4.6);
        p.text(false, "TEXT", "S", [1018.0, 462.0], 3.9);
        boxed(&mut p, [1500.0, 1000.0], [1600.0, 1050.0]);
        p.text(false, "TEXT", "DEVELOPMENT SERVICES", [1505.0, 1020.0], 4.6);
        boxed(&mut p, [2000.0, 300.0], [2030.0, 330.0]);
        p.text(false, "TEXT", "KEF-3", [2008.0, 314.0], 4.6);
        boxed(&mut p, [2400.0, 300.0], [2460.0, 340.0]);
        p.text(false, "TEXT", "OAU-1", [2420.0, 318.0], 4.6);
        // A thermostat symbol's own frame with its `T` (and the `T` again as its attribute): no
        // unit's tag, so no control of a unit `T` (the electrical device is read elsewhere).
        boxed(&mut p, [3000.0, 300.0], [3008.0, 308.0]);
        p.text(false, "TEXT", "T", [3002.0, 302.0], 4.6);
        p.text(false, "TEXT", "T", [3002.0, 302.0], 4.6);
        // One thermostat two units' tags name: one control serving both.
        p.text(false, "TEXT", "FCU-1", [3500.0, 300.0], 4.6);
        p.text(false, "TEXT", "T", [3522.0, 301.0], 4.6);
        p.text(false, "TEXT", "FCU-2", [3524.0, 293.0], 4.6);
        // A kitchen exhaust fan's tag alone (a floor plan's label at its duct), an electric duct
        // heater's in its duct.
        p.text(false, "TEXT", "KEF-6", [4000.0, 300.0], 4.6);
        p.text(false, "TEXT", "EDH-1", [4400.0, 300.0], 4.6);
        let (units, (controls, by_controls)) = detect_units_and_controls(&p.d, true, false);
        // The drop's box by the sensor's tag is kept as the place its ducts end, never a unit.
        assert_eq!(by_controls.len(), 1, "{by_controls:?}");
        let mut got: Vec<(String, String)> = units.iter().map(|e| (e.kind.clone(), e.tag.clone())).collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("duct_heater".to_string(), "EDH-1".to_string()),
                ("exhaust_fan".to_string(), "KEF-3".to_string()),
                ("exhaust_fan".to_string(), "KEF-6".to_string()),
                ("outdoor_air_unit".to_string(), "OAU-1".to_string())
            ]
        );
        let mut c: Vec<(String, String, String, [f64; 2])> =
            controls.iter().map(|c| (c.kind.clone(), c.mark.clone(), c.serves.clone(), [c.at.x.round(), c.at.y.round()])).collect();
        c.sort_by(|a, b| a.2.cmp(&b.2));
        assert_eq!(
            c,
            [
                ("thermostat".to_string(), "T".to_string(), "FCU-1, FCU-2".to_string(), [3522.0, 301.0]),
                ("space_sensor".to_string(), "S".to_string(), "RTU-1".to_string(), [511.0, 522.0]),
                ("space_sensor".to_string(), "S".to_string(), "RTU-2".to_string(), [1018.0, 462.0]),
            ]
        );
    }

    #[test]
    fn a_boxed_unit_tagged_letters_over_number_is_one_unit_by_its_whole_tag() {
        // A unit's outline (60 x 36) with its tag inside it, `AHU` over `1` (Q6579): the box's
        // reading and the text-only reading are one unit, `AHU-1`, not `AHU` and `AHU-1`.
        let mut p = Print::new().with_both_pens();
        let corners = [[300.0, 300.0], [360.0, 300.0], [360.0, 336.0], [300.0, 336.0]];
        let vertices = corners.iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
        let outline = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
        p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), outline).expect("unit");
        p.text(false, "TEXT", "AHU", [326.0, 318.0], 4.0);
        p.text(false, "TEXT", "1", [329.0, 311.0], 4.0);
        let got: Vec<(String, String)> = detect_equipment(&p.d, true, false).iter().map(|e| (e.kind.clone(), e.tag.clone())).collect();
        assert_eq!(got, [("ahu".to_string(), "AHU-1".to_string())]);
    }

    #[test]
    fn a_unit_tagged_in_quotes_is_read_by_its_mark_alone() {
        // A boxed water heater lettered `"WH1"` (Q6876): its tag is WH1, the mark its schedule
        // lists, never a second spelling.
        let mut p = Print::new().with_both_pens();
        let corners = [[300.0, 300.0], [330.0, 300.0], [330.0, 330.0], [300.0, 330.0]];
        let vertices = corners.iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
        let outline = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
        p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), outline).expect("unit");
        p.text(false, "TEXT", "\"WH1\"", [310.0, 315.0], 4.0);
        let got: Vec<String> = detect_equipment(&p.d, true, false).iter().map(|e| e.tag.clone()).collect();
        assert_eq!(got, ["WH1"]);
    }

    #[test]
    fn a_grille_needs_its_tag_on_a_pdf_sheet() {
        // Two grilles 10 ft apart: one with its tag and airflow beside it, one with nothing.
        let texts = [("RG-1", [40.0, 4.0]), ("150 CFM", [40.0, -6.0])];
        let d = grille_sheet("M-HVAC", &[[0.0, 0.0], [120.0, 0.0]], true, &texts);
        let t = detect_terminals(&d, true, false);
        assert_eq!(t.len(), 1, "{t:?}");
        assert_eq!(t[0].kind, "return_grille");
        assert!(t[0].at.dist(Vec2::new(0.0, 0.0)) < 1e-9);
        // A legend's symbol has a description by it, not a tag; an equipment box's mark is
        // not an air device's.
        let d = grille_sheet("M-HVAC", &[[0.0, 0.0], [400.0, 0.0]], false, &[("RETURN GRILLE", [30.0, 0.0]), ("VAV-1", [430.0, 0.0])]);
        assert!(detect_terminals(&d, true, false).is_empty());
        // A CAD sheet's device layer is symbols by layer: no tag needed.
        let d = grille_sheet("DEVICE", &[[0.0, 0.0], [120.0, 0.0]], false, &[]);
        assert_eq!(detect_terminals(&d, false, false).len(), 2);
    }

    #[test]
    fn a_grille_keeps_what_its_tag_says_its_type_size_and_airflow() {
        // Three ways a plan tags an air device: the legend's stack of mark, neck size and a bare
        // airflow (under it, or over it); one line with the airflow in CFM; a mark alone.
        let texts = [
            ("SD-4", [40.0, 4.0]),
            ("10\"x6\"", [39.0, -1.0]),
            ("260", [41.0, -6.0]),
            ("1,480", [436.0, 10.0]),
            ("RG-1", [440.0, 4.0]),
            ("10\"Ø", [440.0, -1.0]),
            ("EG-3 6x6 75 CFM", [840.0, 4.0]),
            ("CD-4", [1240.0, 4.0]),
        ];
        let d = grille_sheet("M-HVAC", &[[0.0, 0.0], [400.0, 0.0], [800.0, 0.0], [1200.0, 0.0]], true, &texts);
        let mut got: Vec<(String, Option<[f64; 2]>, Option<f64>)> =
            detect_terminals(&d, true, false).into_iter().map(|t| (t.mark, t.size_in, t.cfm)).collect();
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            got,
            vec![
                ("CD-4".to_string(), None, None),
                ("EG-3".to_string(), Some([6.0, 6.0]), Some(75.0)),
                ("RG-1".to_string(), Some([10.0, 0.0]), Some(1480.0)),
                ("SD-4".to_string(), Some([10.0, 6.0]), Some(260.0)),
            ]
        );
    }

    /// A print's grille folded by the PDF import into a symbol block (`PDF-SYM-n`, a box with
    /// bars across it), placed at `at` with `tag` as its attribute (`grey`: in the screened pen;
    /// `hidden`: an invisible attribute).
    fn symbol_grille(d: &mut Drawing, at: [f64; 2], tag: Option<(&str, [f64; 2], bool, bool)>) {
        let name = "PDF-SYM-7";
        if !d.blocks.contains_key(name) {
            let mut b = cadaddy_doc::Block::new(name);
            let h = 12.0;
            let corners = [[-h, -h], [h, -h], [h, h], [-h, h]];
            let vertices = corners.iter().map(|p| cadaddy_geom::PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
            let kind = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
            b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: cadaddy_doc::Common::default(), kind });
            for k in [-0.5, 0.0, 0.5] {
                let kind =
                    EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(-h, k * h, 0.0), b: cadaddy_geom::Vec3::new(h, k * h, 0.0) });
                b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: cadaddy_doc::Common::default(), kind });
            }
            d.blocks.insert(name.into(), std::sync::Arc::new(b));
        }
        symbol_insert(d, name, at, tag);
    }

    /// A reference to the symbol block `name` at `at`, with `tag` as its attribute (as in
    /// [`symbol_grille`]).
    fn symbol_insert(d: &mut Drawing, name: &str, at: [f64; 2], tag: Option<(&str, [f64; 2], bool, bool)>) {
        let attribs = tag
            .map(|(v, p, grey, hidden)| cadaddy_doc::Attrib {
                tag: "TAG".into(),
                text: cadaddy_doc::Text {
                    insert: cadaddy_geom::Vec3::new(p[0], p[1], 0.0),
                    align_pt: None,
                    height: 4.0,
                    value: v.into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: cadaddy_doc::HAlign::Left,
                    valign: cadaddy_doc::VAlign::Baseline,
                },
                invisible: hidden,
                constant: false,
                prompt: String::new(),
                props: cadaddy_doc::AttribProps {
                    color: grey.then_some(cadaddy_color::Color::True(cadaddy_color::Rgb(171, 171, 171))),
                    ..Default::default()
                },
                multiline: None,
                modes: cadaddy_doc::AttribModes::default(),
            })
            .into_iter()
            .collect();
        let ins = cadaddy_doc::Insert {
            block: name.into(),
            insert: cadaddy_geom::Vec3::new(at[0], at[1], 0.0),
            scale: cadaddy_geom::Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs,
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        let common = cadaddy_doc::Common { layer: "PDF-GEOMETRY".into(), ..Default::default() };
        d.add(&cadaddy_doc::Space::Model, common, EntityKind::Insert(ins)).expect("insert");
    }

    /// The tags of grilles a PDF import folded into a symbol are the symbols' attributes: each
    /// grille is read with its tag (its mark, and the size and airflow printed under it as
    /// lettering). A symbol with no tag, an invisible attribute or, over a screened background,
    /// a grey one (the architecture's lettering) has no tag.
    #[test]
    fn a_symbols_tag_kept_as_its_attribute_is_its_tag() {
        let mut p = Print::new().with_both_pens();
        symbol_grille(&mut p.d, [0.0, 0.0], Some(("RG-7", [16.0, 4.0], false, false)));
        symbol_grille(&mut p.d, [400.0, 0.0], Some(("SD-4", [416.0, 4.0], false, false)));
        p.text(false, "TEXT", "10\"x6\"", [415.0, -1.0], 4.0);
        p.text(false, "TEXT", "260", [417.0, -6.0], 4.0);
        symbol_grille(&mut p.d, [800.0, 0.0], None);
        symbol_grille(&mut p.d, [1200.0, 0.0], Some(("RG-2", [1216.0, 4.0], false, true)));
        symbol_grille(&mut p.d, [1600.0, 0.0], Some(("RG-3", [1616.0, 4.0], true, false)));
        // A grille drawn as plain linework beside a callout bubble the import folded into a
        // symbol (its circle and divider, the sheet number `X-6` as its attribute): the bubble's
        // attribute is the bubble's, no tag of the grille.
        p.barred_box(false, [2000.0, 0.0], 12.0);
        let mut bubble = cadaddy_doc::Block::new("PDF-SYM-8");
        let circle = EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::ZERO, radius: 8.0 });
        bubble.entities.push(cadaddy_doc::Entity { handle: p.d.new_handle(), common: cadaddy_doc::Common::default(), kind: circle });
        let divider = EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(-8.0, 0.0, 0.0), b: cadaddy_geom::Vec3::new(8.0, 0.0, 0.0) });
        bubble.entities.push(cadaddy_doc::Entity { handle: p.d.new_handle(), common: cadaddy_doc::Common::default(), kind: divider });
        p.d.blocks.insert("PDF-SYM-8".into(), std::sync::Arc::new(bubble));
        symbol_insert(&mut p.d, "PDF-SYM-8", [2030.0, 0.0], Some(("X-6", [2024.0, -6.0], false, false)));
        let mut got: Vec<(String, [f64; 2], String, Option<[f64; 2]>, Option<f64>)> =
            detect_terminals(&p.d, true, false).into_iter().map(|t| (t.kind, [t.at.x.round(), t.at.y.round()], t.mark, t.size_in, t.cfm)).collect();
        got.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        assert_eq!(
            got,
            vec![
                ("return_grille".to_string(), [0.0, 0.0], "RG-7".to_string(), None, None),
                ("return_grille".to_string(), [400.0, 0.0], "SD-4".to_string(), Some([10.0, 6.0]), Some(260.0)),
            ]
        );
    }

    /// A schedule's own marks tag its air devices whatever their letters (Q6698): `A1` and `B-1`
    /// kept as symbols' attributes are no rule's air device letters, so the plain reading drops
    /// them; read with the set's air device schedule marks they are its devices, `A1` as the
    /// plan prints it, and a symbol whose attribute is no mark of the schedule (`K4`) is none.
    #[test]
    fn a_schedules_marks_tag_its_air_devices_whatever_their_letters() {
        let mut p = Print::new().with_both_pens();
        symbol_grille(&mut p.d, [0.0, 0.0], Some(("A1", [16.0, 4.0], false, false)));
        symbol_grille(&mut p.d, [400.0, 0.0], Some(("B1", [416.0, 4.0], false, false)));
        symbol_grille(&mut p.d, [800.0, 0.0], Some(("K4", [816.0, 4.0], false, false)));
        assert!(detect_terminals(&p.d, true, false).is_empty(), "no rule knows A or B as an air device's letters");
        let marks = ["A1".to_string(), "B-1".to_string(), "A2".to_string()];
        let mut got: Vec<(String, [f64; 2])> =
            air_devices_marked(&p.d, Some(12.0), &marks).into_iter().map(|t| (t.mark, [t.at.x.round(), t.at.y.round()])).collect();
        got.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        assert_eq!(got, vec![("A1".to_string(), [0.0, 0.0]), ("B1".to_string(), [400.0, 0.0])]);
        // A sheet left at paper size (1/4" = 1'-0": 0.25 units per foot) reads the same devices,
        // at the sheet's places.
        let k = 0.25 / 12.0;
        let mut small = p.d.clone();
        let mut store = cadaddy_doc::EntityStore::new();
        store.push_many(
            p.d.model
                .iter()
                .map(|e| {
                    let mut e = (**e).clone();
                    e.kind.transform(&cadaddy_geom::Mat3::scale(k, k));
                    e
                })
                .collect(),
        );
        small.model = store;
        let mut paper: Vec<(String, [f64; 2])> =
            air_devices_marked(&small, Some(0.25), &marks).into_iter().map(|t| (t.mark, [(t.at.x / k).round(), (t.at.y / k).round()])).collect();
        paper.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        assert_eq!(paper, got);
        assert!(air_devices_marked(&p.d, Some(12.0), &[]).is_empty());
        assert_eq!(mark_key(" sd-2 "), "SD2");
    }

    /// One-letter marks (`R-1` return, `S-4` supply) are air devices' marks (Q6698). A mark the
    /// import kept as the attribute of its tag's bubble tags the grille drawn by the bubble: the
    /// grille is the device, at its own place; a bubble with no drawn device by it stands for its
    /// device.
    #[test]
    fn a_one_letter_mark_on_its_bubble_tags_the_grille_drawn_by_it() {
        let mut p = Print::new().with_both_pens();
        p.barred_box(false, [0.0, 0.0], 12.0);
        let mut bubble = cadaddy_doc::Block::new("PDF-SYM-8");
        let circle = EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::ZERO, radius: 8.0 });
        bubble.entities.push(cadaddy_doc::Entity { handle: p.d.new_handle(), common: cadaddy_doc::Common::default(), kind: circle });
        p.d.blocks.insert("PDF-SYM-8".into(), std::sync::Arc::new(bubble));
        symbol_insert(&mut p.d, "PDF-SYM-8", [34.0, 0.0], Some(("R-1", [30.0, -2.0], false, false)));
        symbol_insert(&mut p.d, "PDF-SYM-8", [600.0, 0.0], Some(("S-4", [596.0, -2.0], false, false)));
        let mut got: Vec<(String, [f64; 2], String)> =
            detect_terminals(&p.d, true, false).into_iter().map(|t| (t.kind, [t.at.x.round(), t.at.y.round()], t.mark)).collect();
        got.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        assert_eq!(
            got,
            vec![("return_grille".to_string(), [0.0, 0.0], "R-1".to_string()), ("supply_diffuser".to_string(), [600.0, 0.0], "S-4".to_string())]
        );
        // Types named by the air system they serve (`SA1`, `RA2`) are air devices' marks too;
        // `T-1` (a thermostat's as often as a transfer grille's) and an unknown `K4` are not.
        assert!(air_device_mark("SA1") && air_device_mark("RA2") && air_device_mark("E-1") && air_device_mark("S-4"));
        assert!(!air_device_mark("T-1") && !air_device_mark("K4"));
        assert_eq!((kind_of_mark("RA2"), kind_of_mark("E-1"), kind_of_mark("SA3")), ("return_grille", "exhaust_grille", "supply_diffuser"));
    }

    /// A tag names one air device: two grilles' boxes beside one tag are one grille, the box
    /// nearest the tag (the other a piece of it or a neighbour's); a tag that says `TYP` names
    /// each of them.
    #[test]
    fn a_tag_names_one_air_device_unless_typical() {
        let mut p = Print::new().with_both_pens();
        p.barred_box(false, [0.0, 0.0], 8.0);
        p.barred_box(false, [20.0, 0.0], 8.0);
        p.text(false, "TEXT", "RG-7", [-4.0, 12.0], 4.0);
        p.barred_box(false, [600.0, 0.0], 8.0);
        p.barred_box(false, [620.0, 0.0], 8.0);
        p.text(false, "TEXT", "RG-2", [604.0, 12.0], 4.0);
        p.text(false, "TEXT", "(TYP)", [604.0, 17.0], 4.0);
        let mut got: Vec<(String, [f64; 2])> =
            detect_terminals(&p.d, true, false).into_iter().map(|t| (t.mark, [t.at.x.round(), t.at.y.round()])).collect();
        got.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        assert_eq!(got, vec![("RG-7".to_string(), [0.0, 0.0]), ("RG-2".to_string(), [600.0, 0.0]), ("RG-2".to_string(), [620.0, 0.0])]);
    }

    /// A symbol the import kept with an air device's mark as its tag is that device however its
    /// face is drawn (a wall register: a plain box at a duct's end, no bars). Lettering in a
    /// callout bubble (`3` over `X-6`) and a room's boxed number (`C-07`) look like marks but
    /// tag no grille beside them.
    #[test]
    fn a_tagged_register_is_read_and_callouts_and_room_numbers_tag_nothing() {
        let mut p = Print::new().with_both_pens();
        let mut reg = cadaddy_doc::Block::new("PDF-SYM-9");
        let vertices =
            [[-2.0, -8.0], [2.0, -8.0], [2.0, 8.0], [-2.0, 8.0]].iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
        let face = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
        reg.entities.push(cadaddy_doc::Entity { handle: p.d.new_handle(), common: cadaddy_doc::Common::default(), kind: face });
        p.d.blocks.insert("PDF-SYM-9".into(), std::sync::Arc::new(reg));
        symbol_insert(&mut p.d, "PDF-SYM-9", [0.0, 0.0], Some(("SD-5", [-30.0, 20.0], false, false)));
        p.text(false, "TEXT", "14\"x6\"", [-31.0, 15.0], 4.0);
        p.text(false, "TEXT", "350", [-29.0, 10.0], 4.0);
        // A grille, a callout bubble drawn on the sheet just by it.
        p.barred_box(false, [400.0, 0.0], 8.0);
        let bubble = EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::new(425.0, 0.0, 0.0), radius: 9.0 });
        p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), bubble).expect("bubble");
        p.line(false, [416.0, 0.0], [434.0, 0.0]);
        p.text(false, "TEXT", "3", [423.5, 2.0], 4.0);
        p.text(false, "TEXT", "X-6", [420.8, -6.0], 4.0);
        // A grille the import kept with a callout's sheet number nearest it as its attribute,
        // its own tag printed a little farther off: the tag is its.
        symbol_grille(&mut p.d, [1200.0, 0.0], Some(("X-7", [1214.0, -2.0], false, false)));
        p.text(false, "TEXT", "RG-5", [1216.0, 9.0], 4.0);
        // A grille, a room's number in its box just by it.
        p.barred_box(false, [800.0, 0.0], 8.0);
        let vertices =
            [[812.0, -3.0], [830.0, -3.0], [830.0, 6.0], [812.0, 6.0]].iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
        let tag_box = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
        p.d.add(&cadaddy_doc::Space::Model, Print::common(true, "PDF-GEOMETRY"), tag_box).expect("tag box");
        p.text(false, "TEXT", "C-07", [813.0, -1.0], 4.0);
        let mut got: Vec<(String, [f64; 2], String, Option<[f64; 2]>, Option<f64>)> =
            detect_terminals(&p.d, true, false).into_iter().map(|t| (t.kind, [t.at.x.round(), t.at.y.round()], t.mark, t.size_in, t.cfm)).collect();
        got.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        assert_eq!(
            got,
            vec![
                ("supply_diffuser".to_string(), [0.0, 0.0], "SD-5".to_string(), Some([14.0, 6.0]), Some(350.0)),
                ("return_grille".to_string(), [1200.0, 0.0], "RG-5".to_string(), None, None),
            ]
        );
    }

    #[test]
    fn a_bare_number_is_an_airflow_only_in_a_marks_stack() {
        let t = |v: &[(&str, [f64; 2])]| -> Vec<(String, Vec2, String, f64)> {
            v.iter().map(|(s, at)| ((*s).to_string(), Vec2::new(at[0], at[1]), String::new(), 4.0)).collect()
        };
        // A room number under an airflow line is no airflow of a mark; a number far below the
        // mark is not its tag's.
        assert_eq!(tag_block(&t(&[("150 CFM", [0.0, 0.0]), ("917", [0.0, -5.0])]), 0), (String::new(), None, Some(150.0)));
        assert_eq!(tag_block(&t(&[("SD-1", [0.0, 0.0]), ("300", [0.0, -40.0])]), 0), ("SD-1".to_string(), None, None));
        assert_eq!(tag_block(&t(&[("SD-1", [0.0, 0.0]), ("0300", [0.0, -5.0])]), 0).2, None);
        // The next tag's mark ends the stack: its airflow is not this one's.
        assert_eq!(tag_block(&t(&[("SD-1", [0.0, 0.0]), ("RG-2", [0.0, -5.0]), ("200", [0.0, -10.0])]), 0).2, None);
        assert_eq!(cfm_value("CFM: 200"), Some(200.0));
        assert_eq!(cfm_value("1,200 CFM"), Some(1200.0));
    }

    #[test]
    fn terminal_tags() {
        for t in ["CD-1", "RG-2", "EG1", "SD-1A", "150 CFM", "A1"] {
            assert!(is_terminal_tag(t), "{t}");
        }
        for t in ["RETURN GRILLE", "VAV-1", "AHU-2", "EF-1", "24x12", "CFM", "A-101", "SA", "TYP"] {
            assert!(!is_terminal_tag(t), "{t}");
        }
    }

    /// A path of `pts` on a print's page, in the trade's pen.
    fn print_path(p: &mut Print, pts: &[[f64; 2]], closed: bool) {
        let vertices = pts.iter().map(|q| cadaddy_geom::PolyVertex::new(Vec2::new(q[0], q[1]))).collect();
        let kind = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false });
        p.d.add(&cadaddy_doc::Space::Model, Print::common(false, "PDF-GEOMETRY"), kind).expect("path");
    }

    /// An air device label in its `MARK / size / CFM` form, its lines `h` tall from `at` down.
    fn label(p: &mut Print, lines: &[&str], at: [f64; 2], h: f64) {
        for (i, t) in lines.iter().enumerate() {
            p.text(false, "TEXT", t, [at[0], at[1] - 1.4 * h * i as f64], h);
        }
    }

    /// Air devices drawn with no one closed outline (Q6871), each tagged by its label:
    /// - a grille above the ceiling drawn dashed (its four corners drawn, a gap along every side,
    ///   its diagonal broken): an exhaust grille, concealed;
    /// - one drawn between a chase's two longer lines (its sides theirs, a gap in its top): an
    ///   exhaust grille, not concealed;
    /// - one at a duct's end, the duct's sides closed by a cross line behind it into a stretch
    ///   round it: the grille, not the stretch, and not left out as the stretch's inner frame;
    /// - a grille's outline drawn again in loose lines over it: one grille;
    /// - a louver well beyond the reach of a box two and a half times its label's size: no
    ///   device by that label, however large the louver;
    /// - lettering framed by loose lines (a tag's box), strokes across it: no device.
    #[test]
    fn air_devices_drawn_dashed_in_a_chase_or_at_a_ducts_end_are_read_and_their_labels_reach_their_size() {
        let mut p = Print::new().with_both_pens();
        // Dashed, at (1000, 500): an L at each corner, the diagonal in two pieces.
        let (cx, cy, r, leg) = (1000.0, 500.0, 5.0, 3.5);
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let corner = [cx + sx * r, cy + sy * r];
            print_path(&mut p, &[[corner[0] - sx * leg, corner[1]], corner, [corner[0], corner[1] - sy * leg]], false);
        }
        p.line(false, [cx - r, cy + r], [cx - 1.0, cy + 1.0]);
        p.line(false, [cx + 1.0, cy - 1.0], [cx + r, cy - r]);
        label(&mut p, &["WG7", "10x10", "300 CFM"], [cx + 12.0, cy + 10.0], 4.5);
        // In a chase at (2000, 500): its sides the chase's lines, a gap in its top.
        let (hx, hy) = (2000.0, 500.0);
        p.line(false, [hx - r, hy - r], [hx - r, hy + 40.0]);
        p.line(false, [hx + r, hy - r], [hx + r, hy + 40.0]);
        p.line(false, [hx - r, hy - r], [hx + r, hy - r]);
        p.line(false, [hx - r, hy + r], [hx - 2.0, hy + r]);
        p.line(false, [hx + 1.0, hy + r], [hx + r, hy + r]);
        p.line(false, [hx - r, hy + r], [hx - 1.0, hy + 1.0]);
        p.line(false, [hx + 1.0, hy - 1.0], [hx + r, hy - r]);
        label(&mut p, &["KG3", "10x10", "200 CFM"], [hx + 12.0, hy + 10.0], 4.5);
        // At a duct's end at (3000, 500): the duct's sides from 2920, a cross line there, the
        // grille's near side in two pieces, its diagonal.
        let (ex, ey) = (3000.0, 500.0);
        p.line(false, [ex - 80.0, ey - r], [ex + r, ey - r]);
        p.line(false, [ex - 80.0, ey + r], [ex + r, ey + r]);
        p.line(false, [ex - 80.0, ey - r], [ex - 80.0, ey + r]);
        p.line(false, [ex + r, ey - r], [ex + r, ey + r]);
        p.line(false, [ex - r, ey - r], [ex - r, ey - 2.0]);
        p.line(false, [ex - r, ey + 2.0], [ex - r, ey + r]);
        p.line(false, [ex - r, ey + r], [ex - 1.0, ey + 1.0]);
        p.line(false, [ex + 1.0, ey - 1.0], [ex + r, ey - r]);
        label(&mut p, &["KG3", "10x10", "300 CFM"], [ex + 12.0, ey + 10.0], 4.5);
        // A grille by its label at (4000, 525), its outline drawn again in loose lines over it (a
        // neck, a frame offset a little); a 40x12 louver with bars 75 below the label, in the
        // reach of a box its size but not of one two and a half times the label's 10x10.
        let (gx, gy) = (4000.0, 525.0);
        print_path(&mut p, &[[gx - r, gy - r], [gx + r, gy - r], [gx + r, gy + r], [gx - r, gy + r]], true);
        p.line(false, [gx - r, gy - r], [gx + r, gy + r]);
        p.line(false, [gx - r, gy + r], [gx + r, gy - r]);
        for (a, b) in [
            ([-4.0, -3.0], [8.0, -3.0]),
            ([8.0, -3.0], [8.0, 7.0]),
            ([8.0, 7.0], [-4.0, 7.0]),
            ([-4.0, 7.0], [-4.0, -3.0]),
            ([-4.0, 3.0], [8.0, 3.0]),
        ] {
            p.line(false, [gx + a[0], gy + a[1]], [gx + b[0], gy + b[1]]);
        }
        label(&mut p, &["KG3", "10x10", "200 CFM"], [gx + 12.0, gy - 5.0], 4.5);
        let louver_top = gy - 5.0 - 2.0 * 1.4 * 4.5 - 75.0;
        print_path(&mut p, &[[gx - 20.0, louver_top - 12.0], [gx + 20.0, louver_top - 12.0], [gx + 20.0, louver_top], [gx - 20.0, louver_top]], true);
        for y in [louver_top - 9.0, louver_top - 6.0, louver_top - 3.0] {
            p.line(false, [gx - 20.0, y], [gx + 20.0, y]);
        }
        // Lettering in a frame of loose lines, its strokes across it (a tag's box): no device.
        for (a, b) in [
            ([4990.0, 495.0], [5030.0, 495.0]),
            ([5030.0, 495.0], [5030.0, 507.0]),
            ([5030.0, 507.0], [4990.0, 507.0]),
            ([4990.0, 507.0], [4990.0, 495.0]),
        ] {
            p.line(false, a, b);
        }
        p.line(false, [4991.0, 499.0], [5029.0, 499.0]);
        p.line(false, [4991.0, 503.0], [5029.0, 503.0]);
        p.text(false, "TEXT", "RR-7", [4998.0, 498.0], 4.5);
        let mut got: Vec<(String, [f64; 2], String, bool)> =
            detect_terminals(&p.d, true, false).into_iter().map(|t| (t.kind, [t.at.x.round(), t.at.y.round()], t.mark, t.concealed)).collect();
        got.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        let want = [
            ("exhaust_grille", [cx, cy], "WG7", true),
            ("exhaust_grille", [hx, hy], "KG3", false),
            ("exhaust_grille", [ex, ey], "KG3", false),
            ("exhaust_grille", [gx, gy], "KG3", false),
        ];
        assert_eq!(got, want.map(|(k, at, m, c)| (k.to_string(), at, m.to_string(), c)));
    }

    /// An air device label by a duct's open end, no box drawn for it (Q6871: the duct turns up
    /// into a chase, the grille on its end), is the device there: of the duct's air system
    /// whatever its mark's letters, sized and rated from the label, derived (its basis said).
    /// So is one whose leader's arrow points at another duct's end from afar. A label naming no
    /// drawn object is reported, never dropped.
    #[test]
    fn a_label_at_a_ducts_open_end_is_the_device_there_and_one_naming_nothing_is_reported() {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind| {
            d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), kind).expect("add");
        };
        let line = |a: [f64; 2], b: [f64; 2]| {
            EntityKind::Line(cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(a[0], a[1], 0.0), b: cadaddy_geom::Vec3::new(b[0], b[1], 0.0) })
        };
        let text = |v: &str, at: [f64; 2], h: f64| {
            EntityKind::Text(cadaddy_doc::Text {
                insert: cadaddy_geom::Vec3::new(at[0], at[1], 0.0),
                align_pt: None,
                height: h,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::Left,
                valign: cadaddy_doc::VAlign::Baseline,
            })
        };
        // Two 50 ft exhaust ducts, 12" wide, tagged.
        for y in [0.0, 300.0] {
            add(line([0.0, y], [600.0, y]));
            add(line([0.0, y + 12.0], [600.0, y + 12.0]));
            add(text("EA 24x12", [300.0, y + 16.0], 4.0));
        }
        // By the first's west end.
        for (i, t) in ["WG7", "10x10", "200 CFM"].iter().enumerate() {
            add(text(t, [-40.0, 26.0 - 6.0 * i as f64], 4.0));
        }
        // Far from the second's west end, its leader's arrow at it.
        for (i, t) in ["WG9", "8x8", "120 CFM"].iter().enumerate() {
            add(text(t, [-150.0, 340.0 - 7.0 * i as f64], 5.0));
        }
        add(line([-128.0, 334.0], [-2.0, 306.0]));
        add(line([-2.0, 306.0], [-8.0, 310.0]));
        add(line([-2.0, 306.0], [-8.0, 303.0]));
        // Naming nothing.
        for (i, t) in ["WG8", "10x10", "150 CFM"].iter().enumerate() {
            add(text(t, [2000.0, 2000.0 - 6.0 * i as f64], 4.0));
        }
        let net = read_ducts_any_layer_at(&d, Some(12.0));
        assert_eq!(net.runs.len(), 2, "{:?}", net.runs);
        let mut got: Vec<(String, [f64; 2], String, Option<[f64; 2]>, Option<f64>, bool)> = net
            .terminals
            .iter()
            .map(|t| (t.kind.clone(), [t.at.x.round(), t.at.y.round()], t.mark.clone(), t.size_in, t.cfm, t.basis.contains("open end")))
            .collect();
        got.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
        assert_eq!(
            got,
            [
                ("exhaust_grille".to_string(), [0.0, 6.0], "WG7".to_string(), Some([10.0, 10.0]), Some(200.0), true),
                ("exhaust_grille".to_string(), [0.0, 306.0], "WG9".to_string(), Some([8.0, 8.0]), Some(120.0), true),
            ]
        );
        assert_eq!(net.unbuilt_tags.iter().map(|t| t.mark.as_str()).collect::<Vec<_>>(), ["WG8"]);
    }

    #[test]
    fn system_extraction() {
        let mut map = BTreeMap::new();
        map.insert("S".into(), "SA".into());
        assert_eq!(extract_system("SA 24x12", &map), Some("SA".into()));
        assert_eq!(extract_system("RA 24x12", &map), Some("RA".into()));
        assert_eq!(extract_system("S 24x12", &map), Some("SA".into()));
    }
}
