//! A single-line piping plan's line types (Q6891). A plan that draws all its piping in one pen
//! tells its services apart by line type: the sanitary solid, the vent dashed, the cold water
//! dash-dot. A print's import keeps no line type: each dash is a piece of its own. So a line's
//! type is read from its pieces' lengths ([`classify`]). The set's piping legend names each type
//! by a short sample line beside the service's name ([`read_legend`]), and a pen whose lines no
//! tag names takes the service whose sample it matches ([`legend_system`]).
//!
//! Every number and word here is rules data (`linetypes.json`).

use cadaddy_doc::{Entity, EntityKind, Handle, Lineweight};
use cadaddy_geom::Vec2;
use serde::Deserialize;
use std::sync::Arc;

const RULES: &str = include_str!("linetypes.json");

/// Pieces of one line looked at, at most.
const MAX_PIECES: usize = 20_000;
/// Legend rows looked at on one sheet, at most.
const MAX_ROWS: usize = 400;
/// Segments a legend read looks at, at most.
const MAX_SEGMENTS: usize = 400_000;
/// Groups of one length a line's pieces are tried as its dots by, at most.
const MAX_GROUPS: usize = 12;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Family {
    pub name: String,
    pub title_words: Vec<String>,
    pub systems: Vec<String>,
    pub usual: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LegendRules {
    pub source: String,
    pub title_words: Vec<String>,
    pub min_rows: usize,
    /// A row's sample lies within this many text heights of its name's middle, up or down.
    pub row_band_h: f64,
    /// ... and starts no further than this many heights from it.
    pub reach_h: f64,
    /// A sample's pieces are no further apart than this many heights.
    pub piece_gap_h: f64,
    /// A sample's near end is within this many heights of its name.
    pub near_h: f64,
    /// A sample is at least this many heights long.
    pub min_sample_h: f64,
    /// The samples of one table end within this many heights of each other (its column).
    pub column_h: f64,
    pub max_words: usize,
    pub names: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SizeVote {
    pub source: String,
    pub water_max_in: f64,
    pub drain_min_in: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct OneSystem {
    pub source: String,
    pub system: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Systems {
    pub source: String,
    pub systems: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MinSize {
    pub systems: Vec<String>,
    pub min_in: f64,
    pub below_floor_min_in: f64,
    pub rule: String,
}

/// The rules data (`linetypes.json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub source: String,
    /// Two length groups of a line's pieces: the longer at least this many times the shorter.
    pub split_ratio: f64,
    /// A group of pieces is of one length when its middle 80% are within this ratio.
    pub tight_ratio: f64,
    /// A length group with fewer than this share of the pieces is odd pieces (two dashes run
    /// together where a line crosses), not a group of the pattern.
    pub odd_share: f64,
    /// A line whose gaps hold dots (zero-length marks) in this share of them is dotted.
    pub dotted_gap_share: f64,
    /// Lines of one kind whose dashes are within this ratio are one line type.
    pub cluster_ratio: f64,
    /// A dash-dot line's long dash may be this many times a dashed line's longest dash.
    pub long_dash_max: f64,
    /// Most short pieces (dots) a dash-dot kind draws between two long dashes.
    pub max_shorts: usize,
    /// A plan's line is read period by period ([`classify`]) when at least this many of its
    /// periods are clean (a legend's sample: one is enough).
    pub min_periods: usize,
    /// A piping legend lists at least this many services.
    pub min_codes: usize,
    /// A legend row matches a line better than the next row by at least this (log ratio).
    pub match_margin: f64,
    pub legend: LegendRules,
    pub families: Vec<Family>,
    pub size_vote: SizeVote,
    pub dwv_heavy_dash: OneSystem,
    pub below_floor_title_words: Vec<String>,
    pub min_sizes: Vec<MinSize>,
    pub small_drain_water: OneSystem,
    pub mechanical_plan_pipe_systems: Systems,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// What a line is drawn as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// Unbroken, or broken at a few places (where another line crosses it, round a label).
    #[default]
    Solid,
    /// Dashes of one length.
    Dashed,
    /// A long dash and a short one (or a dot) in turn.
    DashDot,
    /// A long dash and two short ones (or dots).
    DashDotDot,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Solid => "solid",
            Kind::Dashed => "dashed",
            Kind::DashDot => "dash-dot",
            Kind::DashDotDot => "dash-dot-dot",
        }
    }
}

/// A line's type: its kind; for a dash-dot line, how many short pieces (dots, or short dashes)
/// stand between its long dashes (`shorts`: 1 a dash-dot line, 2 a dash-dot-dot one, 3 ...); its
/// (long) dash's length in drawing units; and that dash's length over the gap after it (dashed)
/// or over its short pieces (dash-dot): a figure of the pen's pattern whatever the sheet's
/// scale. Zero when not measured (a line type known by its name).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pattern {
    pub kind: Kind,
    pub shorts: u8,
    pub dash: f64,
    pub ratio: f64,
}

impl Pattern {
    /// Drawn in a pattern (not solid).
    pub(crate) fn patterned(&self) -> bool {
        self.kind != Kind::Solid
    }
    /// Drawn in a pattern of short pieces: its pieces (a period's long dash and its dots) no
    /// longer than `dash_max` on average, as a dashed line's are (a line type known only by its
    /// name: whenever patterned).
    pub(crate) fn short_pieces(&self, dash_max: f64) -> bool {
        match self.kind {
            Kind::Solid => false,
            Kind::Dashed => true,
            Kind::DashDot | Kind::DashDotDot => {
                if self.dash <= 0.0 || self.ratio <= 0.0 {
                    return true;
                }
                let n = f64::from(self.shorts);
                (self.dash + n * self.dash / self.ratio) / (n + 1.0) <= dash_max
            }
        }
    }
    /// Dashed by its line type's name (`DASHED`, `HIDDEN`): not measured.
    pub(crate) fn dashed_by_name() -> Pattern {
        Pattern { kind: Kind::Dashed, shorts: 0, dash: 0.0, ratio: 0.0 }
    }
    /// Its name and short pieces (`dash-dot-dot3`: three between its long dashes).
    pub(crate) fn name(&self) -> String {
        if self.shorts > 2 { format!("{}{}", self.kind.name(), self.shorts) } else { self.kind.name().to_string() }
    }
    fn dotted(shorts: usize, dash: f64, ratio: f64) -> Pattern {
        let kind = if shorts >= 2 { Kind::DashDotDot } else { Kind::DashDot };
        Pattern { kind, shorts: u8::try_from(shorts).unwrap_or(u8::MAX), dash, ratio }
    }
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// Whether the middle 80% of `v` (sorted) are within `ratio` of each other.
fn tight(v: &[f64], ratio: f64) -> bool {
    let n = v.len();
    if n == 0 {
        return false;
    }
    let lo = v.get(n / 10).copied().unwrap_or(0.0);
    let hi = v.get(n - 1 - n / 10).copied().unwrap_or(0.0);
    lo > 0.0 && hi / lo <= ratio
}

/// The most common of `v` and its share.
fn mode(v: &[usize]) -> Option<(usize, f64)> {
    let mut counts: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for x in v {
        *counts.entry(*x).or_default() += 1;
    }
    let (m, c) = counts.into_iter().max_by_key(|(k, c)| (*c, std::cmp::Reverse(*k)))?;
    Some((m, c as f64 / v.len().max(1) as f64))
}

/// A line's type from its pieces' lengths in order along it, the gaps between them (one fewer)
/// and the dots in each gap (zero-length marks a print may draw a dash-dot line's dots as).
/// `dash_max`: no dash of a dashed line is longer (drawing units; a dash-dot line's long dash
/// may be up to [`Rules::long_dash_max`] times it). Dash-dot: short pieces of one length, the
/// same number of them between each two long dashes (the long ones may run together where a
/// fitting joins them). Dashed: pieces of one length (a few run together where a line crosses
/// it). Else, period by period ([`periods`]: pieces of neither length, a fitting's stub or a
/// tick, left out), when `min_periods` of its periods are clean. A line of fewer than
/// `min_pieces`, or whose pieces are of no pattern (a solid line broken where others cross it), is
/// solid.
pub(crate) fn classify(pieces: &[f64], gaps: &[f64], dots: &[usize], min_pieces: usize, min_periods: usize, dash_max: f64) -> Pattern {
    let r = rules();
    let solid = Pattern::default();
    let n = pieces.len().min(MAX_PIECES);
    let seq: Vec<f64> = pieces.iter().take(n).copied().filter(|l| l.is_finite() && *l > 0.0).collect();
    if seq.len() < min_pieces.max(2) {
        return solid;
    }
    let mut sorted = seq.clone();
    sorted.sort_by(f64::total_cmp);
    let mut gaps_sorted: Vec<f64> = gaps.iter().copied().filter(|g| g.is_finite() && *g > 0.0).collect();
    let gap = median(&mut gaps_sorted);
    let long_max = r.long_dash_max * dash_max;
    // Dots in its gaps: as many in each (one: dash-dot), its dashes of one length.
    let dotted: Vec<usize> = dots.iter().copied().filter(|d| *d > 0).collect();
    if !gaps.is_empty() && dotted.len() as f64 >= r.dotted_gap_share * gaps.len() as f64 && tight(&sorted, r.tight_ratio) {
        let dash = median(&mut sorted.clone());
        if let Some((per, share)) = mode(&dotted)
            && dash <= long_max
            && share >= r.dotted_gap_share
        {
            return Pattern::dotted(per, dash, if gap > 0.0 { dash / gap } else { 0.0 });
        }
    }
    // Two lengths: where the sorted lengths jump the most.
    let jump = sorted
        .windows(2)
        .enumerate()
        .filter_map(|(i, w)| Some((i, *w.get(1)? / w.first().copied().filter(|a| *a > 0.0)?)))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    let m = sorted.len();
    let odd = |k: usize| (k as f64) < r.odd_share * m as f64;
    if let Some((i, _)) = jump.filter(|(_, ratio)| *ratio >= r.split_ratio) {
        let (short, long) = sorted.split_at(i + 1);
        let cut = short.last().copied().unwrap_or(0.0);
        if !odd(short.len()) && !odd(long.len()) && tight(short, r.tight_ratio) {
            // The short pieces between each two long ones, along the line.
            let mut runs: Vec<usize> = Vec::new();
            let mut k = 0usize;
            let mut seen_long = false;
            for l in &seq {
                if *l <= cut {
                    k += 1;
                } else {
                    if seen_long && k > 0 {
                        runs.push(k);
                    }
                    seen_long = true;
                    k = 0;
                }
            }
            let dash = median(&mut long.to_vec());
            if let Some((per, share)) = mode(&runs)
                && share >= r.dotted_gap_share
                && dash <= long_max
            {
                return Pattern::dotted(per, dash, dash / median(&mut short.to_vec()).max(1e-12));
            }
        }
    }
    // Period by period: a stray piece (a tick, a fitting's stub) splits no pattern.
    if let Some(p) = periods(&seq, min_periods, long_max) {
        return p;
    }
    // Else dashed as a print's dashes are: short on average.
    dashes(&seq, gap, dash_max)
}

/// A dash-dot kind read period by period (Q6953): its dots are the largest group of pieces of
/// one length (within [`Rules::tight_ratio`]) at most a [`Rules::split_ratio`]th of its longest;
/// its long dashes the pieces at least that ratio over the dots. Between each two long dashes the
/// dots are counted; a period with a piece of neither length in it (a tick, a fitting's stub, a
/// dash cut short where a line crosses) is no clean period and is left out. At least
/// `min_periods` clean periods (or one, of two dots or more), of one count of dots in
/// [`Rules::dotted_gap_share`] of them, at most [`Rules::max_shorts`]; the long dash no longer
/// than `long_max`.
fn periods(seq: &[f64], min_periods: usize, long_max: f64) -> Option<Pattern> {
    let r = rules();
    let longest = seq.iter().copied().fold(0.0f64, f64::max);
    let mut short: Vec<f64> = seq.iter().copied().filter(|l| l.is_finite() && *l > 0.0 && *l * r.split_ratio <= longest).collect();
    short.sort_by(f64::total_cmp);
    // The groups of one length among them, each tried as the dots: the one with the most clean
    // periods (then the most dots) is.
    let mut groups: Vec<(f64, f64)> = Vec::new();
    for l in short.iter().copied() {
        match groups.last_mut() {
            Some((lo, hi)) if l <= *lo * r.tight_ratio => *hi = l,
            _ => groups.push((l, l)),
        }
    }
    let read = |(lo, hi): (f64, f64)| {
        let (mut runs, mut longs, mut dots): (Vec<usize>, Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new(), Vec::new());
        let (mut k, mut clean, mut seen_long) = (0usize, true, false);
        for l in seq.iter().copied() {
            if l >= lo && l <= hi {
                k += 1;
                dots.push(l);
            } else if l >= hi * r.split_ratio {
                if seen_long && clean && k > 0 {
                    runs.push(k);
                }
                longs.push(l);
                (seen_long, clean, k) = (true, true, 0);
            } else {
                clean = false;
            }
        }
        (runs, longs, dots)
    };
    let (runs, mut longs, mut dots) = groups.into_iter().take(MAX_GROUPS).map(read).max_by_key(|(runs, _, dots)| (runs.len(), dots.len()))?;
    let (per, share) = mode(&runs)?;
    let dash = median(&mut longs);
    // (One clean period of two dots or more is no break's chance pieces: enough on its own.)
    let enough = runs.len() >= min_periods.max(1) || (per >= 2 && !runs.is_empty());
    (enough && share >= r.dotted_gap_share && per <= r.max_shorts && dash <= long_max)
        .then(|| Pattern::dotted(per, dash, dash / median(&mut dots).max(1e-12)))
}

/// Dashes (`pieces`), `gap` apart: dashed when they are no longer than `dash_max` on average
/// (a solid line broken at a fitting or two has long pieces), the pattern's dash their median.
/// Not when more than odd pieces ([`Rules::odd_share`]) are over [`Rules::long_dash_max`] times
/// that dash: a dashed line's dashes are of one length, a few run together where a line crosses
/// it; a long dash between dots is a piece of a dash-dot kind cut short (its dots, `1" 36" 1"`:
/// no dashed line, Q6971).
fn dashes(pieces: &[f64], gap: f64, dash_max: f64) -> Pattern {
    let r = rules();
    let drawn: f64 = pieces.iter().sum();
    if pieces.is_empty() || drawn > dash_max * pieces.len() as f64 {
        return Pattern::default();
    }
    let dash = median(&mut pieces.to_vec());
    let long = pieces.iter().filter(|l| **l > r.long_dash_max * dash).count();
    if long as f64 >= r.odd_share * pieces.len() as f64 {
        return Pattern::default();
    }
    Pattern { kind: Kind::Dashed, shorts: 0, dash, ratio: if gap > 0.0 { dash / gap } else { 0.0 } }
}

/// Clusters of `v` (index, value) whose values are within `ratio` of the next: each index's.
fn clusters(mut v: Vec<(usize, f64)>, ratio: f64) -> Vec<(usize, usize)> {
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = Vec::with_capacity(v.len());
    let mut c = 0usize;
    let mut prev: Option<f64> = None;
    for (i, x) in v {
        if prev.is_some_and(|p| x / p.max(1e-12) > ratio) {
            c += 1;
        }
        prev = Some(x);
        out.push((i, c));
    }
    out
}

/// Each line's line type as a key: `solid`, `dashed`, and for a dash-dot kind its number of
/// short pieces and their length, within [`Rules::cluster_ratio`] (a dot and a short dash are two
/// types): `dash-dot#0`, `dash-dot-dot3#1`.
pub(crate) fn keys(patterns: &[Pattern]) -> Vec<String> {
    let r = rules();
    let mut out: Vec<String> = patterns.iter().map(Pattern::name).collect();
    let mut kinds: Vec<(Kind, u8)> = patterns.iter().filter(|p| p.patterned() && p.dash > 0.0).map(|p| (p.kind, p.shorts)).collect();
    kinds.sort();
    kinds.dedup();
    for (kind, shorts) in kinds {
        let mine: Vec<(usize, &Pattern)> =
            patterns.iter().enumerate().filter(|(_, p)| p.kind == kind && p.shorts == shorts && p.dash > 0.0).collect();
        // (A pen's dashed lines are one type: their dashes run together where lines cross.)
        if kind == Kind::Dashed {
            continue;
        }
        let by_short = clusters(mine.iter().map(|(i, p)| (*i, if p.ratio > 0.0 { p.dash / p.ratio } else { 0.0 })).collect(), r.cluster_ratio);
        for (i, c) in by_short {
            let name = patterns.get(i).map(Pattern::name).unwrap_or_default();
            if let Some(slot) = out.get_mut(i) {
                *slot = format!("{name}#{c}");
            }
        }
    }
    out
}

/// A pen's weight (hundredths of a millimetre), when it has one of its own.
pub(crate) fn weight(e: &Entity) -> Option<u16> {
    match e.common.lineweight {
        Lineweight::Mm100(w) => Some(w),
        _ => None,
    }
}

/// One row of a piping legend's line-type table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LegendLine {
    /// Our system code.
    pub code: &'static str,
    /// The row's text, as printed.
    pub name: String,
    pub pattern: Pattern,
    pub weight: Option<u16>,
    /// Letters are printed in the sample's line (`—— D ——`): its plan lines carry them too,
    /// and are read by them.
    pub lettered: bool,
    /// Those letters (`D`), when lettered.
    pub letters: String,
}

/// The system a legend row's text names: by the rules data's names (longest first, whole
/// words), else by the code it gives in brackets (`(CW)`).
pub(crate) fn legend_code(text: &str) -> Option<&'static str> {
    let r = rules();
    let up = text.to_ascii_uppercase();
    if up.contains('"') || up.split_whitespace().count() > r.legend.max_words {
        return None;
    }
    let spaced = format!(" {} ", up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    let mut names: Vec<&(String, String)> = r.legend.names.iter().collect();
    names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    if let Some(code) = names.iter().find(|(n, _)| spaced.contains(&format!(" {n} "))).and_then(|(_, c)| super::system_code(c)) {
        return Some(code);
    }
    let inside = up.split_once('(').and_then(|(_, rest)| rest.split_once(')')).map(|(c, _)| c.trim().to_string())?;
    super::system_code(&inside)
}

/// A straight horizontal piece of linework: from `x0` to `x1` at `y` (`x0 == x1`: a dot).
#[derive(Clone, Copy, Debug)]
struct Piece {
    x0: f64,
    x1: f64,
    y: f64,
    weight: Option<u16>,
}

/// The straight, level pieces of `ents` (a polyline's in-line segments one piece).
fn level_pieces(ents: &[&Arc<Entity>]) -> Vec<Piece> {
    let mut out = Vec::new();
    for e in ents {
        let pts: Vec<Vec2> = match &e.kind {
            EntityKind::Line(l) => vec![l.a.xy(), l.b.xy()],
            EntityKind::LwPolyline(p) => p.vertices.iter().map(|v| v.p).collect(),
            _ => continue,
        };
        let w = weight(e);
        let mut cur: Option<Piece> = None;
        for s in pts.windows(2) {
            let (Some(a), Some(b)) = (s.first(), s.get(1)) else { continue };
            if !(a.is_finite() && b.is_finite()) {
                continue;
            }
            let len = a.dist(*b);
            let level = (a.y - b.y).abs() <= 0.02 * len.max(1e-9) || len <= 1e-9;
            if !level {
                if let Some(c) = cur.take() {
                    out.push(c);
                }
                continue;
            }
            let p = Piece { x0: a.x.min(b.x), x1: a.x.max(b.x), y: 0.5 * (a.y + b.y), weight: w };
            cur = match cur {
                Some(c) if (c.y - p.y).abs() <= 1e-6 && (c.x1 - p.x0).abs() <= 1e-6 => Some(Piece { x1: p.x1, ..c }),
                Some(c) => {
                    out.push(c);
                    Some(p)
                }
                None => Some(p),
            };
        }
        if let Some(c) = cur {
            out.push(c);
        }
        if out.len() >= MAX_SEGMENTS {
            break;
        }
    }
    out
}

/// A sheet's piping legend line types: each row a service's name (its code in brackets or its
/// name: [`legend_code`]) beside a short sample line in line with it, the samples of the table
/// lined up in a column (at least [`LegendRules::min_rows`] of them), on a sheet that titles a
/// legend. `notes`: the sheet's texts (handle, text, where, height).
pub(crate) fn read_legend(ents: &[&Arc<Entity>], notes: &[(Handle, String, Vec2, f64)]) -> Vec<LegendLine> {
    let lr = &rules().legend;
    let titled = notes.iter().any(|(_, t, ..)| {
        let up = t.to_ascii_uppercase();
        lr.title_words.iter().any(|w| up.contains(w.as_str()))
    });
    if !titled {
        return Vec::new();
    }
    let named: Vec<(&String, Vec2, f64, &'static str)> = notes
        .iter()
        .filter(|(_, _, at, h)| at.is_finite() && h.is_finite() && *h > 0.0)
        .filter_map(|(_, t, at, h)| Some((t, *at, *h, legend_code(t)?)))
        .take(MAX_ROWS)
        .collect();
    if named.len() < lr.min_rows {
        return Vec::new();
    }
    let pieces = level_pieces(ents);
    // Each row: its sample's near end (x), and the row.
    let mut rows: Vec<(f64, LegendLine)> = Vec::new();
    for (text, at, h, code) in &named {
        let mid = at.y + 0.5 * h;
        let band = lr.row_band_h * h;
        let width = super::LABEL_CHAR_W * h * text.chars().count() as f64;
        let (left, right) = (at.x, at.x + width);
        let row: Vec<&Piece> = pieces.iter().filter(|p| (p.y - mid).abs() <= band).collect();
        // The sample on either side: its pieces from the one nearest the name outward.
        let mut best: Option<(f64, LegendLine)> = None;
        for side in [-1.0f64, 1.0] {
            let mut mine: Vec<&Piece> = row
                .iter()
                .copied()
                .filter(|p| {
                    if side < 0.0 {
                        p.x1 <= left + 0.25 * h && p.x0 >= left - lr.reach_h * h
                    } else {
                        p.x0 >= right - 0.25 * h && p.x1 <= right + lr.reach_h * h
                    }
                })
                .collect();
            if side < 0.0 {
                mine.sort_by(|a, b| b.x1.total_cmp(&a.x1));
            } else {
                mine.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            }
            let Some(first) = mine.first() else { continue };
            let near = if side < 0.0 { left - first.x1 } else { first.x0 - right };
            if near > lr.near_h * h {
                continue;
            }
            let mut sample: Vec<&Piece> = vec![first];
            let mut edge = if side < 0.0 { first.x0 } else { first.x1 };
            for p in mine.iter().skip(1) {
                let gap = if side < 0.0 { edge - p.x1 } else { p.x0 - edge };
                if gap > lr.piece_gap_h * h {
                    break;
                }
                sample.push(p);
                edge = if side < 0.0 { edge.min(p.x0) } else { edge.max(p.x1) };
            }
            sample.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            let (x0, x1) = (sample.first().map_or(0.0, |p| p.x0), sample.last().map_or(0.0, |p| p.x1));
            if x1 - x0 < lr.min_sample_h * h {
                continue;
            }
            // Dashes and their gaps; zero-length marks are dots in the gap they sit in.
            let mut lens = Vec::new();
            let mut gaps = Vec::new();
            let mut dots = Vec::new();
            let mut last: Option<f64> = None;
            let mut in_gap = 0usize;
            for p in &sample {
                if p.x1 - p.x0 <= 1e-6 * h {
                    in_gap += 1;
                    continue;
                }
                if let Some(l) = last {
                    gaps.push((p.x0 - l).max(0.0));
                    dots.push(in_gap);
                }
                in_gap = 0;
                lens.push(p.x1 - p.x0);
                last = Some(p.x1);
            }
            // (A legend's sample: any dash is short beside the sample.)
            let pattern = classify(&lens, &gaps, &dots, 3, 1, f64::INFINITY);
            // Letters printed in the sample's line.
            let letters = notes
                .iter()
                .find(|(_, t, a, th)| {
                    let w = super::LABEL_CHAR_W * th * t.trim().chars().count() as f64;
                    let m = Vec2::new(a.x + 0.5 * w, a.y + 0.5 * th);
                    !t.trim().is_empty() && t.trim().len() <= 3 && m.x > x0 && m.x < x1 && (m.y - mid).abs() <= band
                })
                .map(|(_, t, ..)| t.trim().to_ascii_uppercase());
            let lettered = letters.is_some();
            let letters = letters.unwrap_or_default();
            let weight = sample.iter().find_map(|p| p.weight);
            let line = LegendLine { code, name: text.trim().to_string(), pattern, weight, lettered, letters };
            // (The sample before the name first: a legend's usual way.)
            best = Some((if side < 0.0 { x1 } else { x0 }, line));
            break;
        }
        if let Some(b) = best {
            rows.push(b);
        }
    }
    // A table's samples line up: keep the rows whose sample ends in a column with others.
    let col = |a: &(f64, LegendLine), h: f64| rows.iter().filter(|b| (b.0 - a.0).abs() <= lr.column_h * h).count();
    let heights: Vec<f64> = named.iter().map(|n| n.2).collect();
    let h = {
        let mut hs = heights;
        median(&mut hs)
    };
    let kept: Vec<LegendLine> = rows.iter().filter(|r| col(r, h) >= lr.min_rows).map(|(_, l)| l.clone()).collect();
    // (A legend of pipes lists several services: two rows of one name are a detail's notes.)
    let mut codes: Vec<&str> = kept.iter().map(|l| l.code).collect();
    codes.sort_unstable();
    codes.dedup();
    if codes.len() < rules().min_codes {
        return Vec::new();
    }
    kept
}

/// [`read_legend`] of a whole sheet's drawing (a legend sheet the job reads again, a plan).
pub(crate) fn legend_of(d: &cadaddy_doc::Drawing) -> Vec<LegendLine> {
    let ents = super::plan_objects(d);
    let notes = super::texts(&ents);
    read_legend(&ents, &notes)
}

/// The family of services a plan's titles name (`water`, `drainage`, `gas`), when they name one.
pub(crate) fn title_family(titles: &[String]) -> Option<&'static Family> {
    let r = rules();
    let words = |t: &str| {
        t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>()
    };
    let mut found: Option<&Family> = None;
    for t in titles {
        let ws = words(t);
        for f in &r.families {
            if f.title_words.iter().any(|w| ws.iter().any(|x| x == w)) {
                match found {
                    Some(o) if o.name != f.name => return None,
                    _ => found = Some(f),
                }
            }
        }
    }
    found
}

/// Whether a plan's titles say it is below the floor (an underground or below-slab plan).
pub(crate) fn below_floor_title(titles: &[String]) -> bool {
    let r = rules();
    titles.iter().any(|t| {
        let up = t.to_ascii_uppercase();
        r.below_floor_title_words.iter().any(|w| up.contains(w.as_str()))
    })
}

/// The family `code` belongs to.
fn family_of(code: &str) -> Option<&'static Family> {
    rules().families.iter().find(|f| f.systems.iter().any(|s| s.eq_ignore_ascii_case(code)))
}

/// The service a pen of line type `p` (weight `weight`) is by the legend: the rows of its kind
/// and no letters (a lettered line is read by its letters), of the plan's family when its title
/// names one; the nearest by its dash's ratio, then its weight. Where rows are left that the
/// line can't tell apart: by the sizes lettered on the pen's lines (`sizes`, inches: all small
/// is water, all large drainage), else the family's usual one. None when the legend lists no
/// such line, and for a solid pen on a plan whose titles name no family. With the reason,
/// naming the alternatives.
pub(crate) fn legend_system(
    legend: &[LegendLine],
    p: Pattern,
    weight: Option<u16>,
    family: Option<&Family>,
    sizes: &[f64],
) -> Option<(&'static str, String)> {
    let r = rules();
    // A solid pen is how most plans draw most services: the legend's unlettered solid row types
    // one only on a plan of that row's family (its titles name it), never by elimination of the
    // patterned rows.
    if p.kind == Kind::Solid && family.is_none() {
        return None;
    }
    let dotted = |k: Kind| matches!(k, Kind::DashDot | Kind::DashDotDot);
    // (Of a dash-dot kind, the same number of short pieces between its long dashes.)
    let same = |q: &Pattern| if dotted(q.kind) && dotted(p.kind) { q.shorts == p.shorts } else { q.kind == p.kind };
    let mut cands: Vec<&LegendLine> = legend
        .iter()
        .filter(|l| !l.lettered && same(&l.pattern))
        .filter(|l| family.is_none_or(|f| f.systems.iter().any(|s| s.eq_ignore_ascii_case(l.code))))
        .collect();
    if cands.is_empty() {
        return None;
    }
    let score = |l: &LegendLine| {
        let mut s = f64::from((i32::from(l.pattern.shorts) - i32::from(p.shorts)).unsigned_abs());
        if p.ratio > 0.0 && l.pattern.ratio > 0.0 {
            s += (p.ratio / l.pattern.ratio).ln().abs();
        }
        if let (Some(a), Some(b)) = (weight, l.weight)
            && a > 0
            && b > 0
        {
            s += 0.5 * (f64::from(a) / f64::from(b)).ln().abs();
        }
        s
    };
    cands.sort_by(|a, b| score(a).total_cmp(&score(b)));
    let codes = |c: &[&LegendLine]| {
        let mut v: Vec<&'static str> = c.iter().map(|l| l.code).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let kind = p.name();
    // The rows as close as the best.
    let best = cands.first().map_or(0.0, |l| score(l));
    let close: Vec<&LegendLine> = cands.iter().copied().filter(|l| score(l) - best < r.match_margin).collect();
    let close_codes = codes(&close);
    let all_codes = codes(&cands);
    let others = |c: &str| all_codes.iter().filter(|x| **x != c).copied().collect::<Vec<_>>().join(", ");
    if let [only] = close_codes.as_slice() {
        let why = if all_codes.len() > 1 {
            format!("the legend's {kind} line (nearest its pattern; also {})", others(only))
        } else {
            format!("the legend's {kind} line")
        };
        return Some((only, why));
    }
    // By the sizes on its lines.
    let water = r.families.iter().find(|f| f.name == "water");
    let drain = r.families.iter().find(|f| f.name == "drainage");
    let side = if !sizes.is_empty() && sizes.iter().all(|s| *s <= r.size_vote.water_max_in) {
        water
    } else if !sizes.is_empty() && sizes.iter().all(|s| *s >= r.size_vote.drain_min_in) {
        drain
    } else {
        None
    };
    let within = |f: Option<&Family>| -> Vec<&'static str> {
        close_codes.iter().copied().filter(|c| f.is_none_or(|f| family_of(c).is_some_and(|g| g.name == f.name))).collect()
    };
    let left = if side.is_some() && !within(side).is_empty() { within(side) } else { close_codes.clone() };
    if let [only] = left.as_slice() {
        return Some((only, format!("the legend's {kind} line, by the sizes lettered on it (also {})", others(only))));
    }
    // The usual one of the family.
    let fam = family.or(side).or_else(|| left.first().and_then(|c| family_of(c)));
    let usual = fam.and_then(|f| left.iter().copied().find(|c| c.eq_ignore_ascii_case(&f.usual)))?;
    Some((usual, format!("the legend's {kind} line: {} lines are usually {usual} (could be {})", fam.map_or("", |f| f.name.as_str()), others(usual))))
}

/// The smallest a run of `system` can be (inches), below a floor or not, and the rule.
pub(crate) fn min_size(system: &str, below_floor: bool) -> Option<(f64, &'static str)> {
    let m = rules().min_sizes.iter().find(|m| m.systems.iter().any(|s| s.eq_ignore_ascii_case(system)))?;
    Some((if below_floor { m.below_floor_min_in.max(m.min_in) } else { m.min_in }, m.rule.as_str()))
}

/// Whether a mechanical plan's pipe of `system` is read (its gas and condensate).
pub(crate) fn mechanical_plan_pipe(system: &str) -> bool {
    rules().mechanical_plan_pipe_systems.systems.iter().any(|c| c.eq_ignore_ascii_case(system))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_of(pattern: &[f64], gap: f64, reps: usize) -> (Vec<f64>, Vec<f64>) {
        let mut pieces = Vec::new();
        for _ in 0..reps {
            pieces.extend_from_slice(pattern);
        }
        let gaps = vec![gap; pieces.len().saturating_sub(1)];
        (pieces, gaps)
    }

    fn kind_of(p: &[f64]) -> (Kind, u8) {
        let c = classify(p, &vec![2.2; p.len().saturating_sub(1)], &[], 3, 2, 24.0);
        (c.kind, c.shorts)
    }

    #[test]
    fn a_lines_pieces_say_its_type() {
        let (p, g) = line_of(&[4.4], 2.2, 20);
        let d = classify(&p, &g, &[], 3, 2, 24.0);
        assert_eq!((d.kind, d.shorts), (Kind::Dashed, 0));
        assert!((d.dash - 4.4).abs() < 1e-9 && (d.ratio - 2.0).abs() < 1e-9, "{d:?}");
        let (p, _) = line_of(&[13.5, 2.2], 2.2, 12);
        assert_eq!(kind_of(&p), (Kind::DashDot, 1));
        let (p, _) = line_of(&[13.5, 2.2, 2.2], 2.2, 10);
        assert_eq!(kind_of(&p), (Kind::DashDotDot, 2));
        // A legend that tells its services by the dots between long dashes: one, two, three.
        let (p, _) = line_of(&[26.0, 1.0, 1.0, 1.0], 3.0, 8);
        assert_eq!(kind_of(&p), (Kind::DashDotDot, 3));
        // Long dashes run together where fittings join them: still the dots between them.
        let p = [13.5, 2.2, 24.0, 2.2, 13.5, 2.2, 30.1, 2.2, 13.5, 2.2, 9.6, 2.2, 13.5];
        assert_eq!(kind_of(&p), (Kind::DashDot, 1));
        // A dash-dot line's long dash may be longer than any dashed line's dash.
        let (p, _) = line_of(&[30.0, 1.0], 3.0, 8);
        assert_eq!(kind_of(&p), (Kind::DashDot, 1));
        // One period of a legend's sample.
        assert_eq!(kind_of(&[0.55, 0.02, 0.55]), (Kind::DashDot, 1));
        assert_eq!(kind_of(&[0.47, 0.02, 0.02, 0.02, 0.47]), (Kind::DashDotDot, 3));
        // Dots (zero-length marks) in the gaps of dashes of one length.
        let (p, g) = line_of(&[13.5], 6.0, 10);
        assert_eq!(classify(&p, &g, &vec![1; g.len()], 3, 2, 24.0).kind, Kind::DashDot);
        assert_eq!(classify(&p, &g, &vec![2; g.len()], 3, 2, 24.0).shorts, 2);
        // A solid line broken in pieces of every length where other lines cross it.
        let p = [30.7, 46.0, 11.0, 35.2, 26.5, 41.0, 22.9];
        assert_eq!(classify(&p, &[4.9; 6], &[], 3, 2, 24.0).kind, Kind::Solid);
        // Dashes with a few run together (a crossing line covers a gap): still dashed.
        let mut p = vec![4.4; 30];
        p[7] = 8.8;
        p[19] = 8.8;
        assert_eq!(kind_of(&p), (Kind::Dashed, 0));
        // Too few pieces, or dashes longer than any dash: solid.
        assert_eq!(kind_of(&[4.0, 4.0]).0, Kind::Solid);
        let (p, _) = line_of(&[40.0], 3.0, 6);
        assert_eq!(kind_of(&p).0, Kind::Solid);
    }

    fn pat(kind: Kind, shorts: u8, dash: f64, ratio: f64) -> Pattern {
        Pattern { kind, shorts, dash, ratio }
    }

    #[test]
    fn lines_of_one_kind_and_dash_share_a_key() {
        let k = keys(&[
            pat(Kind::Dashed, 0, 4.4, 2.0),
            pat(Kind::Dashed, 0, 4.6, 2.0),
            pat(Kind::Dashed, 0, 12.0, 3.0),
            Pattern::default(),
            pat(Kind::DashDot, 1, 13.0, 6.0),
            // A short dash, not a dot, between the same long dashes: another type.
            pat(Kind::DashDot, 1, 13.0, 2.0),
            pat(Kind::DashDotDot, 3, 13.0, 6.0),
        ]);
        assert_eq!(k, ["dashed", "dashed", "dashed", "solid", "dash-dot#0", "dash-dot#1", "dash-dot-dot3#0"]);
    }

    #[test]
    fn a_legend_rows_text_names_its_service() {
        assert_eq!(legend_code("COLD WATER (CW)"), Some("CW"));
        assert_eq!(legend_code("HOT WATER RETURN (HWR)"), Some("HWR"));
        assert_eq!(legend_code("HOT WATER (HW)"), Some("HW"));
        assert_eq!(legend_code("DOMESTIC HOT WATER RECIRCULATION"), Some("HWR"));
        assert_eq!(legend_code("PLUMBING VENT (V)"), Some("V"));
        assert_eq!(legend_code("CONDENSATE LINE (D)"), Some("CD"));
        assert_eq!(legend_code("FILTERED WATER SUPPLY (FW)"), Some("FV"));
        assert_eq!(legend_code("ROOF DRAIN - BELOW FLOOR"), Some("ST"));
        assert_eq!(legend_code("(DCW)"), Some("CW"));
        assert_eq!(legend_code("2\" CW"), None, "a pipe's tag, not a legend row");
        assert_eq!(legend_code("FLOOR DRAIN"), None);
    }

    #[test]
    fn a_solid_legend_row_types_only_its_own_familys_plan() {
        // A legend whose services but one are dotted, the one unlettered solid row gas (Q6953).
        let legend = [
            row("CW", Kind::DashDot, 1, 27.0),
            row("HW", Kind::DashDotDot, 2, 27.0),
            row("HWR", Kind::DashDotDot, 3, 27.0),
            row("V", Kind::Dashed, 0, 2.0),
            row("G", Kind::Solid, 0, 0.0),
        ];
        let fam = |n: &str| rules().families.iter().find(|f| f.name == n);
        let solid = Pattern::default();
        // A plumbing plan titled for no one service, or for another: its solid pens stay untyped.
        assert_eq!(legend_system(&legend, solid, None, None, &[0.75, 1.0]), None);
        assert_eq!(legend_system(&legend, solid, None, fam("water"), &[0.75]), None);
        assert_eq!(legend_system(&legend, solid, None, fam("drainage"), &[3.0]), None);
        // A gas plan's: the gas row.
        assert_eq!(legend_system(&legend, solid, None, fam("gas"), &[1.0]).map(|x| x.0), Some("G"));
        // Its dotted lines are still typed by their own rows on any plan.
        assert_eq!(legend_system(&legend, pat(Kind::DashDotDot, 3, 26.0, 26.0), None, None, &[]).map(|x| x.0), Some("HWR"));
    }

    #[test]
    fn a_line_is_read_period_by_period_past_its_stray_pieces() {
        // A three-dot line with a tick at its end and a fitting's stub: the tick splits no pattern
        // (Q6953; it read as dashed, its dots taken for the dashes).
        let p = [0.04, 29.6, 1.5, 1.5, 1.5, 36.0, 1.5, 1.5, 1.5, 31.7, 9.4];
        assert_eq!(kind_of(&p), (Kind::DashDotDot, 3));
        // One clean period of two dots, its other dashes cut by bends and stubs.
        let p = [3.8, 5.3, 45.9, 13.6, 38.0, 1.5, 1.5, 38.0, 23.7];
        assert_eq!(kind_of(&p), (Kind::DashDotDot, 2));
        // One dot in one period, between stray pieces: no pattern to go by.
        assert_ne!(kind_of(&[2.8, 43.0, 1.5, 38.2, 11.2]).0, Kind::DashDot);
        // A legend's sample one period long is that period; a solid one with a break is solid.
        assert_eq!(classify(&[0.41, 0.06, 0.40], &[0.06; 2], &[], 3, 1, f64::INFINITY).kind, Kind::DashDot);
        let two = classify(&[0.34, 0.06, 0.06, 0.34], &[0.06; 3], &[], 3, 1, f64::INFINITY);
        assert_eq!((two.kind, two.shorts), (Kind::DashDotDot, 2));
        let three = classify(&[0.28, 0.06, 0.06, 0.06, 0.28], &[0.06; 4], &[], 3, 1, f64::INFINITY);
        assert_eq!((three.kind, three.shorts), (Kind::DashDotDot, 3));
        assert_eq!(classify(&[0.5, 0.5], &[0.1], &[], 3, 1, f64::INFINITY).kind, Kind::Solid);
        // A sample starting part way through a period, over two periods: still its dots.
        let s = classify(&[0.06, 0.34, 0.06, 0.06, 0.34, 0.06, 0.06, 0.2], &[0.06; 7], &[], 3, 1, f64::INFINITY);
        assert_eq!((s.kind, s.shorts), (Kind::DashDotDot, 2));
    }

    fn row(code: &'static str, kind: Kind, shorts: u8, ratio: f64) -> LegendLine {
        LegendLine { code, name: code.into(), pattern: pat(kind, shorts, 10.0, ratio), weight: None, lettered: false, letters: String::new() }
    }

    #[test]
    fn a_pen_takes_the_legend_row_of_its_line_type() {
        let legend = [
            row("CW", Kind::Solid, 0, 0.0),
            row("SAN", Kind::Solid, 0, 0.0),
            row("HW", Kind::DashDot, 1, 5.0),
            row("HWR", Kind::DashDotDot, 2, 5.0),
            row("V", Kind::Dashed, 0, 1.0),
            row("SAN", Kind::Dashed, 0, 4.0),
        ];
        let water = rules().families.iter().find(|f| f.name == "water");
        let drain = rules().families.iter().find(|f| f.name == "drainage");
        let dd = pat(Kind::DashDot, 1, 9.0, 6.0);
        assert_eq!(legend_system(&legend, dd, None, None, &[]).map(|x| x.0), Some("HW"));
        assert_eq!(legend_system(&legend, pat(Kind::DashDotDot, 2, 9.0, 6.0), None, None, &[]).map(|x| x.0), Some("HWR"));
        // Solid on a water plan is the cold water; on a waste plan the sanitary.
        assert_eq!(legend_system(&legend, Pattern::default(), None, water, &[]).map(|x| x.0), Some("CW"));
        assert_eq!(legend_system(&legend, Pattern::default(), None, drain, &[]).map(|x| x.0), Some("SAN"));
        // A plan whose titles name no family: its solid pens are typed by no legend row, sized
        // or not (Q6953: most plans draw most services solid; never by elimination).
        assert_eq!(legend_system(&legend, Pattern::default(), None, None, &[0.75, 1.0]), None);
        assert_eq!(legend_system(&legend, Pattern::default(), None, None, &[4.0]), None);
        // Two dashed rows: the nearer by the dash over its gap.
        let short = pat(Kind::Dashed, 0, 4.0, 1.1);
        let long = pat(Kind::Dashed, 0, 12.0, 4.5);
        assert_eq!(legend_system(&legend, short, None, None, &[]).map(|x| x.0), Some("V"));
        assert_eq!(legend_system(&legend, long, None, None, &[]).map(|x| x.0), Some("SAN"));
        // Rows told apart by their dots: one, two, three; and a dot from a short dash.
        let dots = [
            row("CW", Kind::DashDot, 1, 27.0),
            row("HW", Kind::DashDotDot, 2, 27.0),
            row("HWR", Kind::DashDotDot, 3, 27.0),
            row("SAN", Kind::DashDot, 1, 5.5),
        ];
        assert_eq!(legend_system(&dots, pat(Kind::DashDotDot, 3, 26.0, 26.0), None, None, &[]).map(|x| x.0), Some("HWR"));
        assert_eq!(legend_system(&dots, pat(Kind::DashDot, 1, 26.0, 26.0), None, None, &[]).map(|x| x.0), Some("CW"));
        assert_eq!(legend_system(&dots, pat(Kind::DashDot, 1, 26.0, 5.0), None, None, &[]).map(|x| x.0), Some("SAN"));
        // Never a line the legend does not list.
        assert_eq!(legend_system(&legend[..2], dd, None, None, &[]), None);
        // A lettered row names no unlettered line.
        let lettered = [LegendLine { lettered: true, ..row("G", Kind::Solid, 0, 0.0) }];
        assert_eq!(legend_system(&lettered, Pattern::default(), None, None, &[]), None);
    }

    #[test]
    fn small_drainage_is_too_small() {
        assert_eq!(min_size("SAN", true).map(|m| m.0), Some(2.0));
        assert_eq!(min_size("SAN", false).map(|m| m.0), Some(1.25));
        // (A vent's least size is the plumbing rules' least vent, Q6963: a vent read smaller is
        // no vent, not small water.)
        assert_eq!(min_size("V", true), None);
        assert_eq!(crate::cmd::plumbing::least_vent().size_in, 1.25);
        assert_eq!(min_size("CW", true), None);
    }

    /// Q6971: a dash-dot kind's long dash between two of its dots (a piece of its line cut short
    /// at a valve) is no dashed line: a dashed line's dashes are of one length.
    #[test]
    fn a_long_dash_between_dots_is_no_dashed_line() {
        assert_ne!(kind_of(&[1.0, 36.0, 1.0]).0, Kind::Dashed);
        assert_ne!(kind_of(&[1.0, 36.0, 1.0, 1.0]).0, Kind::Dashed);
        // (A few dashes run together where a line crosses are still a dashed line's.)
        assert_eq!(kind_of(&[4.5, 4.5, 11.3, 4.5, 4.5, 4.5]).0, Kind::Dashed);
    }
}
