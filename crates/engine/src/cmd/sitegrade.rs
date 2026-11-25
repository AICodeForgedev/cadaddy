//! Finished grade on the site, and the buried runs laid to it (Q6786).
//!
//! A buried raceway's cover is measured from finished grade to the top of the raceway, and the
//! ground round a building is seldom at its floor: where the site falls away, a run laid at its
//! cover below the floor is shallow, or out of the ground. So:
//!
//! - [`read`]: one civil or site sheet's grades: its spot grades (`T/C = 2.20`, `LP=1.05`, a bare
//!   `1.80`; the leading digits a civil plan leaves off restored against the printed finished
//!   floor), its contour labels (`513` on its line), and the finished floor itself (the datum
//!   that ties the site's elevations to the building's floor).
//! - [`Grade`]: the grades of every sheet that prints them, each laid on the model by its own
//!   sheet's fit, as a triangulated surface; its elevation relative to the slab level's floor.
//! - [`regrade`]: each buried run (the electrical site raceway and services, the civil services
//!   laid at a cover by rule) outside the building laid at its cover below grade along the run: a
//!   new depth where the grade changes by more than the tolerance, never less than its cover; its
//!   stub-ups carried down to it. Under the building it stays under the slab. Where no grade is
//!   read, its depth stays as laid from the floor and is marked unsure. The check (cover = grade
//!   less the top of the pipe at every station) before and after, for the report.
//!
//! Every word and number is in `sitegrade.json` (rules data, each with its source).

use cadaddy_mepfix::key;
use std::collections::BTreeSet;

use cadaddy_mepfix::earthwork::PointSurface;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{BuildingSpec, MepRun};
use serde::Deserialize;
use serde_json::{Value, json};

const RULES: &str = include_str!("sitegrade.json");

/// Texts of one sheet looked at, at most (hostile input).
const MAX_TEXTS: usize = 200_000;
/// Grades kept per job, at most.
const MAX_SAMPLES: usize = 4_000;
/// Stations looked at along one run, at most.
const MAX_STATIONS: usize = 4_000;
/// Runs looked at, at most.
const MAX_RUNS: usize = 50_000;
/// A stretch shorter than this (feet) at the wall is where the run crosses it.
const SLIVER: f64 = 0.1;
/// Segments short of cover listed in the report, at most.
const MAX_LISTED: usize = 20;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SpotWords {
    pub words: Vec<String>,
    pub offset_ft: f64,
}

/// The rules data (`sitegrade.json`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub sheet_words: Vec<String>,
    pub sheet_source: String,
    pub spots: Vec<SpotWords>,
    pub spot_source: String,
    pub not_words: Vec<String>,
    pub not_source: String,
    pub spot_decimals: usize,
    pub decimals_source: String,
    pub band_ft: f64,
    pub band_source: String,
    pub outlier_radius_ft: f64,
    pub outlier_ft: f64,
    pub outlier_min_neighbours: usize,
    pub outlier_source: String,
    pub min_samples: usize,
    pub reach_ft: f64,
    pub reach_source: String,
    pub step_ft: f64,
    pub sample_ft: f64,
    pub step_source: String,
    pub tolerance_in: f64,
    pub tolerance_source: String,
    pub connect_ft: f64,
    pub source: String,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// One grade a sheet prints, where it prints it (sheet units), as the site's elevation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sample {
    pub at: [f64; 2],
    pub elevation_ft: f64,
    /// `spot` or `contour`.
    pub kind: &'static str,
    pub text: String,
}

/// What one sheet prints of the grade.
#[derive(Clone, Debug, Default)]
pub(crate) struct SheetGrades {
    pub samples: Vec<Sample>,
    /// The words that make it a grading sheet (empty: none; its numbers are not read as grades).
    pub grading_words: Vec<String>,
}

/// A number token (`512.30`, `1.80`, `513`): its value and its decimals.
fn number_token(t: &str) -> Option<(f64, usize)> {
    let t = t.trim();
    if t.is_empty() || t.len() > 12 {
        return None;
    }
    let (int, frac) = match t.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (t, None),
    };
    if !int.chars().all(|c| c.is_ascii_digit()) || int.len() > 5 || (int.is_empty() && frac.is_none()) {
        return None;
    }
    let decimals = match frac {
        Some(f) if !f.is_empty() && f.len() <= 3 && f.chars().all(|c| c.is_ascii_digit()) => f.len(),
        Some(_) => return None,
        None => 0,
    };
    let v: f64 = t.parse().ok()?;
    v.is_finite().then_some((v, decimals))
}

/// A label's words as compared: upper case, no periods, single spaces.
fn norm(s: &str) -> String {
    s.to_ascii_uppercase().replace('.', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A text as a grade: (its label, the number, its decimals). The number is the text's last
/// token; the label what comes before it (`T/C = 2.20` → `T/C`, 2.2, 2).
fn label_and_number(text: &str) -> Option<(String, f64, usize)> {
    let spaced = text.replace(['=', ':'], " ");
    let toks: Vec<&str> = spaced.split_whitespace().collect();
    if toks.is_empty() || toks.len() > 5 {
        return None;
    }
    let (last, rest) = toks.split_last()?;
    let (v, decimals) = number_token(last)?;
    Some((norm(&rest.join(" ")), v, decimals))
}

/// `v` as the site's elevation: the leading digits a civil plan leaves off a spot grade restored
/// against the datum (`1.80` near 512.30 → 511.80); `None` when it is too far from the datum to
/// be a grade of the site.
fn expand(v: f64, decimals: usize, datum: f64) -> Option<f64> {
    let r = rules();
    let full = if datum.abs() >= 100.0 && (0.0..100.0).contains(&v) && decimals > 0 {
        let m = if v < 10.0 { 10.0 } else { 100.0 };
        ((datum - v) / m).round() * m + v
    } else {
        v
    };
    (full.is_finite() && (full - datum).abs() <= r.band_ft.max(0.0)).then_some(full)
}

/// Whether a sheet's words make it a grading sheet (its title, legend or notes).
pub(crate) fn grading_words(texts: &[TextItem]) -> Vec<String> {
    let r = rules();
    let mut found: BTreeSet<String> = BTreeSet::new();
    for t in texts.iter().take(MAX_TEXTS) {
        let up = norm(&t.value);
        for w in &r.sheet_words {
            if !w.is_empty() && up.split(|c: char| !c.is_ascii_alphanumeric()).collect::<Vec<_>>().join(" ").contains(w.as_str()) {
                found.insert(w.clone());
            }
        }
    }
    found.into_iter().collect()
}

/// One sheet's grades (see the module docs), relative to `datum` (the finished floor on the
/// site's datum): spot grades and contour labels within the rules' band of it.
pub(crate) fn read(texts: &[TextItem], datum: f64) -> SheetGrades {
    let r = rules();
    let mut out = SheetGrades { grading_words: grading_words(texts), ..SheetGrades::default() };
    if out.grading_words.is_empty() || !datum.is_finite() {
        return out;
    }
    let spot_word = |label: &str| -> Option<f64> {
        r.spots.iter().find(|g| g.words.iter().any(|w| norm(w) == label)).map(|g| if g.offset_ft.is_finite() { g.offset_ft } else { 0.0 })
    };
    for t in texts.iter().take(MAX_TEXTS) {
        if out.samples.len() >= MAX_SAMPLES {
            break;
        }
        let Some((label, v, decimals)) = label_and_number(&t.value) else { continue };
        if !(t.at.x.is_finite() && t.at.y.is_finite()) {
            continue;
        }
        let (kind, offset) = if label.is_empty() {
            match decimals {
                0 => ("contour", 0.0),
                d if d == r.spot_decimals => ("spot", 0.0),
                _ => continue,
            }
        } else if r.not_words.iter().any(|w| norm(w) == label) {
            continue;
        } else if let Some(off) = spot_word(&label) {
            if decimals == 0 {
                continue;
            }
            ("spot", off)
        } else {
            continue;
        };
        let Some(full) = expand(v, decimals, datum) else { continue };
        out.samples.push(Sample { at: [t.at.x, t.at.y], elevation_ft: full + offset, kind, text: t.value.trim().chars().take(40).collect() });
    }
    out
}

/// The finished grade over the site, on the slab level's plan (drawing units), its elevation in
/// feet relative to the slab level's floor.
pub(crate) struct Grade {
    /// x, y (drawing units), z (feet from the floor).
    pub pts: Vec<[f64; 3]>,
    surface: Option<PointSurface>,
    /// Drawing units a foot.
    upf: f64,
    /// What it was read from (the report's).
    pub sheets: Vec<String>,
    pub datum: String,
    pub dropped: usize,
}

impl Grade {
    /// The grade through `pts` (x, y in drawing units, z feet from the floor), the misread ones
    /// (far off their neighbours) left out.
    pub(crate) fn new(pts: Vec<[f64; 3]>, upf: f64, sheets: Vec<String>, datum: String) -> Grade {
        let r = rules();
        let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
        let radius = r.outlier_radius_ft.max(0.0) * upf;
        let mut kept: Vec<[f64; 3]> = Vec::new();
        let mut dropped = 0usize;
        let pts: Vec<[f64; 3]> = pts.into_iter().filter(|p| p.iter().all(|v| v.is_finite())).take(MAX_SAMPLES).collect();
        for p in &pts {
            let mut near: Vec<f64> =
                pts.iter().filter(|q| !std::ptr::eq(*q, p) && (q[0] - p[0]).hypot(q[1] - p[1]) <= radius).map(|q| q[2]).collect();
            if near.len() >= r.outlier_min_neighbours.max(1) {
                near.sort_by(f64::total_cmp);
                let median = near.get(near.len() / 2).copied().unwrap_or(p[2]);
                if (p[2] - median).abs() > r.outlier_ft.max(0.0) {
                    dropped += 1;
                    continue;
                }
            }
            kept.push(*p);
        }
        let surface = PointSurface::new(&kept);
        Grade { pts: kept, surface, upf, sheets, datum, dropped }
    }

    /// The grade at `p` (feet from the floor): on the surface the grades enclose, else from the
    /// grades within reach (nearer weighing more); `None` where no grade is near.
    pub(crate) fn at(&self, p: [f64; 2]) -> Option<f64> {
        if let Some(z) = self.surface.as_ref().and_then(|s| s.z_at(p)) {
            return Some(z);
        }
        let reach = rules().reach_ft.max(0.0) * self.upf;
        let (mut w, mut wz) = (0.0, 0.0);
        for q in &self.pts {
            let d = (q[0] - p[0]).hypot(q[1] - p[1]);
            if d <= reach {
                let k = 1.0 / (d / self.upf + 1.0).powi(2);
                w += k;
                wz += k * q[2];
            }
        }
        (w > 0.0).then(|| wz / w).filter(|z| z.is_finite())
    }
}

/// A run laid at a cover below grade: the electrical buried raceway, a civil service laid by its
/// cover rule (not one hung from printed inverts, not a gravity line), on the slab level. Its
/// cover (inches to the top of the pipe) as laid against the floor: `None` when it is no such run.
fn buried_cover_in(r: &MepRun, slab: &str) -> Option<f64> {
    if !r.level.eq_ignore_ascii_case(slab) || r.points.is_empty() {
        return None;
    }
    let size = r.size_in[0].max(r.size_in[1]).max(0.0);
    let bottom = r.bottoms_ft.first().copied().filter(|b| b.is_finite())?;
    let assumed_in = if r.system.eq_ignore_ascii_case(super::ugplan::E_UG) {
        0.0
    } else if super::civilsvc::is_service_system(&r.system) && r.slope_in_per_ft.abs() < 1e-9 && r.height_source.starts_with("rule:") {
        super::civilsvc::rules().grade_below_floor_in.max(0.0)
    } else {
        return None;
    };
    // Laid to grade before: the cover it was laid at then (its depth no longer says it).
    let cover = laid_cover_in(&r.height_source).unwrap_or(-bottom * 12.0 - size - assumed_in);
    (cover.is_finite() && cover > 0.0).then_some(cover)
}

/// How [`regrade`] says a run was laid to grade (its cover follows).
const LAID: &str = "laid to finished grade at ";

/// The cover a run was laid to grade at, as its height source says.
fn laid_cover_in(height_source: &str) -> Option<f64> {
    let (_, rest) = height_source.split_once(LAID)?;
    rest.split_whitespace().next()?.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// `height_source` with what [`regrade`] says replaced by `what`.
fn say_laid(height_source: &str, cover: f64, what: &str) -> String {
    let base = height_source.split(&format!("; {LAID}")).next().unwrap_or("");
    format!("{base}; {LAID}{cover:.2} in cover {what}")
}

/// Inside the building: an exterior wall on every side (`walls`: the slab level's exterior wall
/// boxes), else inside the slab's box.
fn inside(walls: &[[f64; 4]], slab_box: Option<[f64; 4]>, p: [f64; 2]) -> bool {
    if walls.is_empty() {
        return slab_box.is_some_and(|b| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3]);
    }
    let lo = |b: &[f64; 4]| [b[0].min(b[2]), b[1].min(b[3])];
    let hi = |b: &[f64; 4]| [b[0].max(b[2]), b[1].max(b[3])];
    let (mut e, mut w, mut n, mut s) = (false, false, false, false);
    for b in walls {
        let (l, h) = (lo(b), hi(b));
        if p[1] >= l[1] && p[1] <= h[1] {
            e |= h[0] >= p[0];
            w |= l[0] <= p[0];
        }
        if p[0] >= l[0] && p[0] <= h[0] {
            n |= h[1] >= p[1];
            s |= l[1] <= p[1];
        }
    }
    e && w && n && s
}

/// One stretch of a run as re-laid.
#[derive(Clone, Copy, Debug)]
struct Piece {
    a: [f64; 2],
    b: [f64; 2],
    /// The segment of the run it is on.
    seg: usize,
    bottom: f64,
    outside: bool,
    /// The largest bottom the grade allows here (outside, grade known).
    req: Option<f64>,
}

/// The check's numbers over the buried runs outside the building.
#[derive(Clone, Debug, Default)]
pub(crate) struct Check {
    pub segments: usize,
    pub stations: usize,
    /// Segments with a station under their cover (more than half an inch short).
    pub short_segments: usize,
    /// Segments with a station where the pipe's top is above grade.
    pub above_segments: usize,
    pub min_cover_in: Option<f64>,
    /// Stations with no grade near.
    pub unknown: usize,
    /// The segments short of cover (the first few): where, and how much cover they have.
    pub short: Vec<Value>,
}

impl Check {
    fn json(&self) -> Value {
        json!({
            "segments_outside": self.segments,
            "stations": self.stations,
            "segments_short_of_cover": self.short_segments,
            "segments_above_grade": self.above_segments,
            "min_cover_in": self.min_cover_in.map(|c| (c * 10.0).round() / 10.0),
            "stations_without_grade": self.unknown,
            "short_list": self.short,
        })
    }
}

fn lerp(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    if t >= 1.0 {
        return b;
    }
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The stations along a segment (its ends included) every `step`, and where it crosses into or
/// out of the building.
fn stations(a: [f64; 2], b: [f64; 2], step: f64, is_in: &dyn Fn([f64; 2]) -> bool) -> Vec<f64> {
    let len = super::sitework::dist(a, b);
    let n = if step > 0.0 { ((len / step).ceil() as usize).clamp(1, MAX_STATIONS) } else { 1 };
    let mut ts: Vec<f64> = (0..=n).map(|i| i as f64 / n as f64).collect();
    // Each change between two stations found to an inch.
    let mut extra = Vec::new();
    for w in ts.windows(2) {
        let [t0, t1] = w else { continue };
        let (i0, i1) = (is_in(lerp(a, b, *t0)), is_in(lerp(a, b, *t1)));
        if i0 != i1 {
            let (mut lo, mut hi) = (*t0, *t1);
            for _ in 0..30 {
                let mid = (lo + hi) / 2.0;
                if is_in(lerp(a, b, mid)) == i0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
                if (hi - lo) * len < 0.05 {
                    break;
                }
            }
            extra.push((lo + hi) / 2.0);
        }
    }
    ts.extend(extra);
    ts.sort_by(f64::total_cmp);
    ts.dedup_by(|x, y| (*x - *y).abs() * len < 1e-6);
    ts
}

/// What [`regrade`] did.
#[derive(Debug, Default)]
pub(crate) struct Regraded {
    /// The spec's runs re-laid (their indices).
    pub changed: Vec<usize>,
    pub before: Check,
    pub after: Check,
    /// Runs outside the building with stretches where no grade is known (left as laid, unsure).
    pub unsure: usize,
    pub risers: usize,
}

/// The check over the runs `which` of `runs` (see [`Check`]): every station of each stretch
/// outside the building (inside, it is under the slab).
fn check(runs: &[MepRun], which: &[(usize, f64)], grade: Option<&Grade>, is_in: &dyn Fn([f64; 2]) -> bool, upf: f64) -> Check {
    let step = rules().step_ft.max(0.5) * upf;
    let mut c = Check::default();
    for (i, cover) in which {
        let Some(r) = runs.get(*i) else { continue };
        if r.top_ft.is_some() {
            continue;
        }
        let size = r.size_in[0].max(r.size_in[1]).max(0.0) / 12.0;
        for (k, w) in r.points.windows(2).enumerate() {
            let [a, b] = w else { continue };
            let bottom = r.bottoms_ft.get(k).or(r.bottoms_ft.last()).copied().unwrap_or(0.0);
            let ts = stations(*a, *b, step, is_in);
            let mut at: Vec<[f64; 2]> = Vec::new();
            for t in ts.windows(2) {
                let [t0, t1] = t else { continue };
                // The wall crossing is found to a twentieth of a unit: a sliver that short at
                // the wall is the crossing, not a stretch outside.
                if (t1 - t0) * super::sitework::dist(*a, *b) < SLIVER * upf {
                    continue;
                }
                if !is_in(lerp(*a, *b, (t0 + t1) / 2.0)) {
                    for p in [lerp(*a, *b, *t0), lerp(*a, *b, *t1)] {
                        if at.last().is_none_or(|q| super::sitework::dist(*q, p) > 1e-9) {
                            at.push(p);
                        }
                    }
                }
            }
            if at.is_empty() {
                continue;
            }
            let (mut short, mut above) = (None, false);
            for p in at {
                c.stations += 1;
                match grade.and_then(|g| g.at(p)) {
                    Some(g) => {
                        let have = (g - (bottom + size)) * 12.0;
                        c.min_cover_in = Some(c.min_cover_in.map_or(have, |m: f64| m.min(have)));
                        if have < cover - 0.5 && short.is_none_or(|(h, _)| have < h) {
                            short = Some((have, p));
                        }
                        above |= have < 0.0;
                    }
                    None => c.unknown += 1,
                }
            }
            c.segments += 1;
            c.above_segments += usize::from(above);
            if let Some((have, p)) = short {
                c.short_segments += 1;
                if c.short.len() < MAX_LISTED {
                    c.short.push(json!({
                        key::SYSTEM: r.system, "source": r.source_sheet, "at_ft": [(p[0] / upf * 10.0).round() / 10.0, (p[1] / upf * 10.0).round() / 10.0],
                        "cover_in": (have * 10.0).round() / 10.0, "needs_in": (cover * 10.0).round() / 10.0,
                    }));
                }
            }
        }
    }
    c
}

/// Each buried run on the slab level outside the building laid at its cover below `grade`
/// (see the module docs). `grade`: `None` when no grade is read (the runs are marked unsure).
pub(crate) fn regrade(sp: &mut BuildingSpec, slab: &str, grade: Option<&Grade>) -> Regraded {
    let r = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let walls: Vec<[f64; 4]> = sp
        .shells
        .iter()
        .find(|(l, _)| l.eq_ignore_ascii_case(slab))
        .map(|(_, b)| b.iter().filter(|x| x.iter().all(|v| v.is_finite())).copied().collect())
        .unwrap_or_default();
    let slab_box = super::ugplan::slab_box(sp, slab);
    let is_in = move |p: [f64; 2]| inside(&walls, slab_box, p);
    let step = r.step_ft.max(0.5) * upf;
    let sample = r.sample_ft.clamp(0.25, r.step_ft.max(0.5)) * upf;
    let tol = r.tolerance_in.max(0.0) / 12.0;
    let which: Vec<(usize, f64)> =
        sp.mep.runs.iter().enumerate().take(MAX_RUNS).filter_map(|(i, run)| buried_cover_in(run, slab).map(|c| (i, c))).collect();
    let mut out = Regraded { before: check(&sp.mep.runs, &which, grade, &is_in, upf), ..Regraded::default() };
    let datum = grade.map(|g| format!("{} ({}; {} grade(s))", g.datum, g.sheets.join(", "), g.pts.len())).unwrap_or_default();
    // The horizontal runs first; their stub-ups after, down to them.
    for (i, cover) in which.iter().copied() {
        let Some(run) = sp.mep.runs.get_mut(i) else { continue };
        if run.top_ft.is_some() || run.points.len() < 2 {
            continue;
        }
        let size = run.size_in[0].max(run.size_in[1]).max(0.0);
        let need = (cover + size) / 12.0;
        // Every stretch between stations, inside or out.
        let mut pieces: Vec<Piece> = Vec::new();
        let mut any_out = false;
        let mut unknown = false;
        for (k, w) in run.points.windows(2).enumerate().take(MAX_STATIONS) {
            let [a, b] = w else { continue };
            let bottom = run.bottoms_ft.get(k).or(run.bottoms_ft.last()).copied().unwrap_or(0.0);
            // A riser inside the run (no length) stays as it is.
            if super::sitework::dist(*a, *b) < 1e-9 {
                pieces.push(Piece { a: *a, b: *b, seg: k, bottom, outside: false, req: None });
                continue;
            }
            let ts = stations(*a, *b, step, &is_in);
            for t in ts.windows(2) {
                let [t0, t1] = t else { continue };
                let (pa, pb) = (lerp(*a, *b, *t0), lerp(*a, *b, *t1));
                let outside = !is_in(lerp(*a, *b, (t0 + t1) / 2.0));
                // The lowest grade along the stretch (looked at every foot: the surface may dip
                // between two stations); at the edge of the grades read, where it is known.
                let req = if outside {
                    let m = ((super::sitework::dist(pa, pb) / sample).ceil() as usize).clamp(1, MAX_STATIONS);
                    let low = (0..=m).filter_map(|q| grade.and_then(|g| g.at(lerp(pa, pb, q as f64 / m as f64)))).fold(f64::INFINITY, f64::min);
                    if low.is_finite() {
                        Some(low - need)
                    } else {
                        unknown = true;
                        None
                    }
                } else {
                    None
                };
                any_out |= outside;
                pieces.push(Piece { a: pa, b: pb, seg: k, bottom, outside, req });
            }
        }
        if !any_out {
            continue;
        }
        if unknown {
            out.unsure += 1;
        }
        // The outside stretches: one depth while the grade allows it within the tolerance (the
        // deepest the stretch needs), a new one where it changes more.
        let mut j = 0;
        while j < pieces.len() {
            let Some(first) = pieces.get(j).and_then(|p| p.req.filter(|_| p.outside)) else {
                j += 1;
                continue;
            };
            let (mut lo, mut hi) = (first, first);
            let mut end = j + 1;
            while let Some(q) = pieces.get(end).and_then(|p| p.req.filter(|_| p.outside)) {
                let (l2, h2) = (lo.min(q), hi.max(q));
                if h2 - l2 > tol {
                    break;
                }
                (lo, hi) = (l2, h2);
                end += 1;
            }
            let lo = (lo * 1000.0).floor() / 1000.0;
            for p in pieces.iter_mut().take(end).skip(j) {
                p.bottom = lo;
            }
            j = end;
        }
        // The run again: a point where its segment, its depth or inside/outside changes.
        let mut pts: Vec<[f64; 2]> = Vec::new();
        let mut bottoms: Vec<f64> = Vec::new();
        let mut last: Option<Piece> = None;
        for p in &pieces {
            match last {
                Some(l) if l.seg == p.seg && (l.bottom - p.bottom).abs() < 1e-9 && l.outside == p.outside => {
                    if let Some(e) = pts.last_mut() {
                        *e = p.b;
                    }
                }
                _ => {
                    if pts.is_empty() {
                        pts.push(p.a);
                    }
                    pts.push(p.b);
                    bottoms.push(p.bottom);
                }
            }
            last = Some(*p);
        }
        // Nothing deeper or shallower anywhere: the run stays as it is (no new points).
        let was = |seg: usize| run.bottoms_ft.get(seg).or(run.bottoms_ft.last()).copied().unwrap_or(0.0);
        let same = pieces.iter().all(|p| (p.bottom - was(p.seg)).abs() < 1e-6);
        if unknown {
            let note = format!("; depth unsure: no finished grade read along part of it outside the building ({})", r.reach_source);
            if !run.height_source.contains("depth unsure") {
                run.height_source.push_str(&note);
            }
        }
        if same {
            continue;
        }
        run.points = pts;
        run.bottoms_ft = bottoms;
        run.height_source = say_laid(
            &run.height_source,
            cover,
            &format!("below grade to its top outside the building ({}; finished grade from {datum}; {})", r.source, r.tolerance_source),
        );
        out.changed.push(i);
    }
    // The stub-ups outside the building: down to the run they rise from, else to their own cover.
    let connect = r.connect_ft.max(0.0) * upf;
    let ends: Vec<([f64; 2], f64, String)> = which
        .iter()
        .filter_map(|(i, _)| sp.mep.runs.get(*i))
        .filter(|x| x.top_ft.is_none())
        .flat_map(|x| {
            // Each point with the depth of a segment it ends (the deeper, at a step).
            x.points.iter().enumerate().filter_map(move |(k, p)| {
                let before = k.checked_sub(1).and_then(|s| x.bottoms_ft.get(s)).copied();
                let after = x.bottoms_ft.get(k).copied().filter(|_| k + 1 < x.points.len());
                let b = match (before, after) {
                    (Some(a), Some(c)) => a.min(c),
                    (a, c) => a.or(c)?,
                };
                Some((*p, b, x.system.clone()))
            })
        })
        .collect();
    for (i, cover) in which.iter().copied() {
        let Some(run) = sp.mep.runs.get_mut(i) else { continue };
        let (Some(top), Some(p)) = (run.top_ft, run.points.first().copied()) else { continue };
        if is_in(p) {
            continue;
        }
        let size = run.size_in[0].max(run.size_in[1]).max(0.0);
        let joined = ends
            .iter()
            .filter(|(q, _, sys)| sys.eq_ignore_ascii_case(&run.system) && super::sitework::dist(*q, p) <= connect)
            .map(|(_, b, _)| *b)
            .fold(f64::INFINITY, f64::min);
        let new_bottom = if joined.is_finite() { Some(joined) } else { grade.and_then(|g| g.at(p)).map(|g| g - (cover + size) / 12.0) };
        let Some(nb) = new_bottom.map(|b| (b * 1000.0).floor() / 1000.0).filter(|b| b.is_finite() && *b < top) else { continue };
        let old = run.bottoms_ft.first().copied().unwrap_or(nb);
        if (old - nb).abs() < 1e-6 {
            continue;
        }
        run.bottoms_ft = vec![nb; run.bottoms_ft.len().max(1)];
        run.height_source = say_laid(&run.height_source, cover, &format!("(down to the buried run it rises from; {})", r.source));
        out.changed.push(i);
        out.risers += 1;
    }
    out.changed.sort_unstable();
    out.changed.dedup();
    out.after = check(&sp.mep.runs, &which, grade, &is_in, upf);
    out
}

/// The site poles laid on finished grade (Q6787): what moved.
#[derive(Debug, Default)]
pub(crate) struct PolesGraded {
    /// The poles whose grade changed (their tags, upper case).
    pub moved: BTreeSet<String>,
    /// Poles laid on a grade read, and those with no grade near (left on the floor, unsure).
    pub laid: usize,
    pub unsure: usize,
}

/// The electrical site poles (`pole` site equipment on the slab level), each with its base and
/// its heads, laid on finished grade at the pole (Q6787): the base stands on grade, its top its
/// height above grade; the pole on the base; the heads at their mounting height above grade.
/// Each pole remembers the grade it was laid on (its `GRADE FT` property, feet from the slab
/// level's floor), so laying it again moves it only by the difference. No grade near a pole: it
/// stays on the floor as if grade were there, and says so.
pub(crate) fn poles_on_grade(sp: &mut BuildingSpec, slab: &str, grade: Option<&Grade>) -> PolesGraded {
    let mut out = PolesGraded::default();
    let datum = grade.map(|g| format!("{} ({}; {} grade(s))", g.datum, g.sheets.join(", "), g.pts.len())).unwrap_or_default();
    let mut shifts: Vec<(String, f64, String)> = Vec::new();
    for e in sp.mep.equipment.iter_mut().take(MAX_RUNS) {
        if e.kind != "pole" || !e.level.eq_ignore_ascii_case(slab) || !super::utilityxfmr::is_site(e) {
            continue;
        }
        let c = [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
        let Some(z) = grade.and_then(|g| g.at(c)).filter(|z| z.is_finite()) else {
            out.unsure += 1;
            continue;
        };
        let was = e.properties.get(GRADE_FT).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
        let delta = z - was;
        let note = format!("finished grade {z:+.2} ft from the floor of {slab} at the pole, read from {datum}");
        e.bottom_ft += delta;
        e.properties.insert(GRADE_FT.into(), format!("{z:.3}"));
        e.properties.insert("GRADE".into(), note.clone());
        e.sources.insert("grade".into(), format!("{note}; {}", rules().source));
        out.laid += 1;
        if delta.abs() > 1e-6 {
            out.moved.insert(e.tag.to_ascii_uppercase());
        }
        shifts.push((e.tag.to_ascii_uppercase(), delta, note));
    }
    for (tag, delta, note) in &shifts {
        for c in sp.concrete.elements.iter_mut().filter(|c| c.kind == "pole_base" && c.equipment.eq_ignore_ascii_case(tag)) {
            c.top_ft += delta;
        }
        for t in sp.tags.iter_mut().filter(|t| t.fields.get("pole").is_some_and(|v| v.value.eq_ignore_ascii_case(tag))) {
            let at = t.fields.get(key::MOUNT_HEIGHT_IN).and_then(|v| v.value.parse::<f64>().ok()).filter(|v| v.is_finite());
            if let Some(h) = at {
                let v = h + delta * 12.0;
                let r = (v * 10.0).round() / 10.0;
                t.set(key::MOUNT_HEIGHT_IN, if (r - r.round()).abs() < 1e-9 { format!("{r:.0}") } else { format!("{r:.1}") }, "rule");
            }
            t.set("grade", note.clone(), "rule");
        }
    }
    out
}

/// The grade a pole was laid on, feet from its level's floor (its property).
const GRADE_FT: &str = "GRADE FT";

impl Regraded {
    pub(crate) fn json(&self) -> Value {
        json!({
            "runs_regraded": self.changed.len(),
            "stub_ups_lowered": self.risers,
            "runs_unsure": self.unsure,
            "before": self.before.json(),
            "after": self.after.json(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;

    fn t(v: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 1.0, rotation: 0.0 }
    }

    #[test]
    fn the_rules_load() {
        let r = rules();
        assert!(!r.spots.is_empty() && !r.sheet_words.is_empty() && r.step_ft > 0.0 && r.band_ft > 0.0 && !r.source.is_empty());
    }

    /// A grading plan's grades: bare spot grades with their hundreds left off, labelled ones
    /// (a top of curb half a foot over the ground), contour labels; a top of wall, an invert, the
    /// finished floor, a benchmark's note, a dimension and a count are no grades.
    #[test]
    fn a_grading_plans_grades_are_read_against_its_finished_floor() {
        let texts = vec![
            t("GRADING PLAN", 0.0, 0.0),
            t("1.80", 10.0, 10.0),
            t("513.05", 20.0, 10.0),
            t("T/C = 2.20", 30.0, 10.0),
            t("LP=1.05", 40.0, 10.0),
            t("513", 50.0, 10.0),
            t("T/W = 516.50", 60.0, 10.0),
            t("INV 504.20", 70.0, 10.0),
            t("FF= 512.30", 80.0, 10.0),
            t("BENCH MARK ELEVATION : 520.15", 90.0, 10.0),
            t("60", 100.0, 10.0),
            t("3", 110.0, 10.0),
            t("490", 120.0, 10.0),
            t("12.5", 130.0, 10.0),
        ];
        let g = read(&texts, 512.30);
        let got: Vec<(f64, &str)> = g.samples.iter().map(|s| ((s.elevation_ft * 100.0).round() / 100.0, s.kind)).collect();
        assert_eq!(got, vec![(511.8, "spot"), (513.05, "spot"), (511.7, "spot"), (511.05, "spot"), (513.0, "contour")]);
        // No grading words: its numbers are no grades.
        assert!(read(&texts[1..], 512.30).samples.is_empty());
    }

    fn spec_with_building() -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        let level: cadaddy_walk3d::Level =
            serde_json::from_value(json!({"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "region": [0.0, 0.0, 1_200.0, 1_200.0]}))
                .unwrap_or_else(|e| panic!("{e}"));
        sp.levels.push(level);
        // A 50 x 50 ft building at (0..600, 0..600).
        sp.shells
            .insert("Level 1".into(), vec![[0.0, 0.0, 600.0, 6.0], [0.0, 594.0, 600.0, 600.0], [0.0, 0.0, 6.0, 600.0], [594.0, 0.0, 600.0, 600.0]]);
        sp
    }

    /// Grade falling from 6 in under the floor at the wall to 2 ft under it 60 ft out (east).
    fn falling_grade() -> Grade {
        let mut pts = Vec::new();
        for i in 0..=10 {
            let x = 600.0 + 72.0 * f64::from(i);
            let z = -0.5 - 1.5 * f64::from(i) / 10.0;
            for y in [-200.0, 300.0, 800.0] {
                pts.push([x, y, z]);
            }
        }
        Grade::new(pts, 12.0, vec!["C-1".into()], "FF= 100.00".into())
    }

    /// The finding's case: a conduit from inside the building to a pole 60 ft out at 24 in cover,
    /// laid from the floor, ends at grade; to grade, it keeps its 24 in all along, under the slab
    /// inside as it was, with its stub-up at the pole carried down to it.
    #[test]
    fn a_buried_run_follows_finished_grade_outside_the_building() {
        let mut sp = spec_with_building();
        let mut run = super::super::printcond::run(
            super::super::ugplan::E_UG,
            "Level 1",
            "site work E-1",
            vec![[300.0, 300.0], [1_320.0, 300.0]],
            1.0,
            -25.0 / 12.0,
        );
        run.height_source = "drawn: E-1 (site plan), at 24 in cover".into();
        sp.mep.runs.push(run);
        let mut up = super::super::printcond::run(super::super::ugplan::E_UG, "Level 1", "site work E-1", vec![[1_320.0, 300.0]], 1.0, -25.0 / 12.0);
        up.top_ft = Some(0.5);
        sp.mep.runs.push(up);
        let g = falling_grade();
        let done = regrade(&mut sp, "Level 1", Some(&g));
        // Before: short of its cover out there, the pipe's top at grade at the pole.
        assert!(done.before.short_segments > 0 && done.before.min_cover_in.is_some_and(|c| c < 1.0), "{:?}", done.before);
        // After: 24 in or more at every station, never above grade, never more than 6 in over.
        assert_eq!((done.after.short_segments, done.after.above_segments, done.after.unknown), (0, 0, 0), "{:?}", done.after);
        assert!(done.after.min_cover_in.is_some_and(|c| (c - 24.0).abs() < 0.6), "{:?}", done.after);
        let r = sp.mep.runs.first().unwrap_or_else(|| panic!("run"));
        assert_eq!(r.points.first(), Some(&[300.0, 300.0]));
        assert_eq!(r.points.last(), Some(&[1_320.0, 300.0]));
        // Under the slab as it was.
        assert!((r.bottoms_ft.first().copied().unwrap_or(0.0) + 25.0 / 12.0).abs() < 1e-6, "{r:#?}");
        // Deeper going out; the stretches no more than 6 in apart.
        assert!(r.bottoms_ft.len() >= 3 && r.bottoms_ft.windows(2).all(|w| w[1] <= w[0] + 1e-9), "{:?}", r.bottoms_ft);
        let deepest = r.bottoms_ft.iter().copied().fold(f64::INFINITY, f64::min);
        assert!((deepest - (-2.0 - 25.0 / 12.0)).abs() < 0.6, "{deepest}");
        assert!(r.height_source.contains("laid to finished grade") && r.height_source.contains("FF= 100.00"), "{}", r.height_source);
        // The stub-up at the pole: from the run's end bottom.
        let up = sp.mep.runs.get(1).unwrap_or_else(|| panic!("stub"));
        assert!((up.bottoms_ft[0] - r.bottoms_ft.last().copied().unwrap_or(0.0)).abs() < 1e-6, "{up:#?}");
        assert_eq!(done.risers, 1);
        // Again: nothing more to do.
        let again = regrade(&mut sp, "Level 1", Some(&g));
        assert!(again.changed.is_empty(), "{:?}", again.changed);
    }

    /// A run coming in from the site through the wall (laid from its far end): the outside
    /// keeps its cover to the wall, and the crossing itself is no stretch short of cover under
    /// the slab.
    #[test]
    fn a_run_coming_in_through_the_wall_keeps_its_cover_to_the_wall() {
        let mut sp = spec_with_building();
        for (from, to) in [
            ([1_320.0, 300.0], [300.0, 300.0]),
            ([1_317.3, 288.1], [301.7, 311.9]),
            ([1_301.13, 707.77], [257.31, 223.9]),
            ([1_317.0, -133.0], [251.0, 397.0]),
        ] {
            sp.mep.runs.push(super::super::printcond::run(super::super::ugplan::E_UG, "Level 1", "site work E-1", vec![from, to], 1.0, -25.0 / 12.0));
        }
        let done = regrade(&mut sp, "Level 1", Some(&falling_grade()));
        assert_eq!(done.changed, vec![0, 1, 2, 3]);
        assert!(done.before.short_segments == 4, "{:?}", done.before);
        assert_eq!((done.after.short_segments, done.after.above_segments), (0, 0), "{:?}", done.after.short);
        // Under the slab as it was past the wall.
        for r in &sp.mep.runs {
            assert!((r.bottoms_ft.last().copied().unwrap_or(0.0) + 25.0 / 12.0).abs() < 1e-9, "{r:#?}");
        }
    }

    /// No grade read: the run stays as laid and is marked unsure; a run inside the building, a
    /// gravity line and a run on another level are not touched.
    #[test]
    fn without_grade_the_depth_stays_and_is_marked_unsure() {
        let mut sp = spec_with_building();
        sp.mep.runs.push(super::super::printcond::run(
            super::super::ugplan::E_UG,
            "Level 1",
            "E-1",
            vec![[300.0, 300.0], [1_000.0, 300.0]],
            1.0,
            -2.0,
        ));
        sp.mep.runs.push(super::super::printcond::run(super::super::ugplan::E_UG, "Level 1", "E-1", vec![[100.0, 100.0], [500.0, 100.0]], 1.0, -2.0));
        let mut san = super::super::printcond::run("C-UG-SAN", "Level 1", "site work C-1", vec![[300.0, 300.0], [300.0, 1_000.0]], 6.0, -3.0);
        san.slope_in_per_ft = 0.125;
        san.height_source = "rule: cover".into();
        sp.mep.runs.push(san);
        let before = sp.mep.runs.clone();
        let done = regrade(&mut sp, "Level 1", None);
        assert!(done.changed.is_empty() && done.unsure == 1, "{done:?}");
        assert!(sp.mep.runs.first().is_some_and(|r| r.height_source.contains("depth unsure")));
        assert_eq!(sp.mep.runs.get(1).map(|r| &r.height_source), before.get(1).map(|r| &r.height_source));
        assert_eq!(sp.mep.runs.get(2).map(|r| &r.bottoms_ft), before.get(2).map(|r| &r.bottoms_ft));
        // With grade, the inside run and the gravity line are still as they were.
        let mut sp2 = spec_with_building();
        sp2.mep.runs = before.clone();
        let g = falling_grade();
        let done = regrade(&mut sp2, "Level 1", Some(&g));
        assert_eq!(done.changed, vec![0]);
        assert_eq!(sp2.mep.runs.get(1).map(|r| &r.bottoms_ft), before.get(1).map(|r| &r.bottoms_ft));
        assert_eq!(sp2.mep.runs.get(2).map(|r| &r.points), before.get(2).map(|r| &r.points));
    }

    /// A grade far off its neighbours (a misread number) is left out of the surface.
    #[test]
    fn a_misread_grade_is_left_out() {
        let mut pts: Vec<[f64; 3]> = (0..5).flat_map(|i| (0..5).map(move |j| [f64::from(i) * 120.0, f64::from(j) * 120.0, -1.0])).collect();
        pts.push([240.0, 250.0, 9.0]);
        let g = Grade::new(pts, 12.0, Vec::new(), String::new());
        assert_eq!(g.dropped, 1);
        assert!(g.at([250.0, 250.0]).is_some_and(|z| (z + 1.0).abs() < 1e-9));
        // Beyond the surface: the grades within reach; far from any, none.
        assert!(g.at([-60.0, 240.0]).is_some_and(|z| (z + 1.0).abs() < 1e-9));
        assert!(g.at([-5_000.0, 240.0]).is_none());
    }

    /// Q6787: a site pole laid on finished grade 1.5 ft below the floor: its base's top, the pole
    /// on it and its heads all come down by that, each saying the grade it stands on; laid again
    /// it stays. A pole with no grade near stays on the floor, unsure.
    #[test]
    fn a_site_pole_its_base_and_its_heads_stand_on_finished_grade() {
        use cadaddy_walk3d::tags::ElementTag;
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        let pole = |tag: &str, at: [f64; 2]| {
            let mut e = cadaddy_walk3d::MepEquipment {
                tag: tag.into(),
                kind: "pole".into(),
                level: "Level 1".into(),
                min: [at[0] - 2.5, at[1] - 2.5],
                max: [at[0] + 2.5, at[1] + 2.5],
                bottom_ft: 2.0,
                height_ft: 20.0,
                ..cadaddy_walk3d::MepEquipment::default()
            };
            e.sources.insert(super::super::utilityxfmr::SITE_SOURCE.into(), "outside the building".into());
            e
        };
        sp.mep.equipment = vec![pole("POLE-1", [120.0, 120.0]), pole("POLE-2", [90_000.0, 90_000.0])];
        sp.concrete.elements.push(cadaddy_walk3d::ConcreteElement {
            id: "SITE-POLE-BASE-1".into(),
            kind: "pole_base".into(),
            level: "Level 1".into(),
            top_ft: 2.0,
            equipment: "POLE-1".into(),
            ..cadaddy_walk3d::ConcreteElement::default()
        });
        for k in 0..2 {
            let mut t = ElementTag { id: format!("device:Level 1:{k}"), kind: "device".into(), level: "Level 1".into(), ..ElementTag::default() };
            t.set("pole", "POLE-1", "rule");
            t.set("mount_height_in", "264", "rule");
            sp.tags.push(t);
        }
        // Flat grade 1.5 ft under the floor round the first pole.
        let pts: Vec<[f64; 3]> = [[0.0, 0.0], [480.0, 0.0], [480.0, 480.0], [0.0, 480.0]].iter().map(|p| [p[0], p[1], -1.5]).collect();
        let g = Grade::new(pts, 12.0, vec!["C-101".into()], "finished floor 600.00".into());
        let done = poles_on_grade(&mut sp, "Level 1", Some(&g));
        assert_eq!((done.laid, done.unsure, done.moved.len()), (1, 1, 1));
        let p1 = sp.mep.equipment.first().unwrap_or_else(|| panic!("{sp:?}"));
        assert!((p1.bottom_ft - 0.5).abs() < 1e-9, "{p1:?}");
        assert!(p1.properties.get("GRADE").is_some_and(|v| v.contains("-1.50 ft")), "{p1:?}");
        assert!(sp.concrete.elements.iter().all(|c| (c.top_ft - 0.5).abs() < 1e-9));
        assert!(sp.tags.iter().all(|t| t.fields.get("mount_height_in").is_some_and(|f| f.value == "246")), "{:?}", sp.tags);
        assert!(sp.tags.iter().all(|t| t.fields.get("grade").is_some_and(|f| f.value.contains("C-101"))));
        assert!(sp.mep.equipment.get(1).is_some_and(|e| (e.bottom_ft - 2.0).abs() < 1e-9));
        // Laid again: nothing moves.
        let again = poles_on_grade(&mut sp, "Level 1", Some(&g));
        assert!(again.moved.is_empty() && again.laid == 1);
        assert!(sp.mep.equipment.first().is_some_and(|e| (e.bottom_ft - 0.5).abs() < 1e-9));
    }
}
