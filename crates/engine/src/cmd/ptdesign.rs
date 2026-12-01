//! The delegated slab and foundation design (Q6791): a post-tensioned slab on grade and its
//! foundation as the design pages draw them, built instead of the default slab.
//!
//! A slab-on-grade building often leaves its slab to a delegated design: the PT supplier's tendon
//! layouts (one page per pour), a forming / foundation plan with the ribs (grade beams), the
//! footings by mark with their schedules, and the details. When those pages are among the
//! documents the slab is built from them, not from a rule:
//! - `foundation.read {files}` reads the pages (PDFs among the submittals, named for a slab, PT or
//!   foundation design; a DXF page too) and stores what they draw, in each page's own units, in
//!   the building spec (`concrete.design`):
//!   - **tendons**: each count identifier (`(37)`) at the end of a drawn line is one tendon along
//!     that line; its mark (`S-40`) is the one printed along it (an unlabelled tendon takes the
//!     mark of the labelled one beside it of its length), slab or beam (banded) by the page's
//!     legend (`B-XX = BANDED BEAM TENDONS`); the strand list's quantities (any column order: the `QTY`
//!     column's number on each mark's row) are the count it is checked against;
//!   - **the pour** a tendon layout draws, from its title (`... POUR 1`); pour labels on a plan
//!     and the joint drawn between them;
//!   - **ribs**: pairs of parallel dashed lines a rib's width apart, joined across the crossings
//!     and footings that interrupt them, at the section the plan's note prints
//!     (`12" WIDE X 30" DEEP`);
//!   - **footings**: the footing schedules' rows (mark and its alternates, quantity, size
//!     `W x L x D`, reinforcement, the schedule's pour) and each mark printed on the plan, at
//!     the square it labels;
//!   - the slab's thickness as printed (`5" THICK SLAB`, `SLAB THICKNESS = 5"`).
//!
//!   Every distance the reader judges by is a multiple of the page's text height, so a reduced
//!   print reads like a full-size one.
//! - **Placement** ([`place`]) at build time, onto the lowest level's built floor: the page that
//!   draws the whole slab (the forming plan) a quarter turn at a time, scaled by both its sides
//!   when they agree with the floor's, else by the side that fits (the floor may hold more than
//!   the slab: a canopy, a bump-out) and slid across the floor; the fit that puts the most of its
//!   marks and ribs inside the floor's outline and covers the most of it. Each pour's layout onto
//!   its pour of that plan (the slab split at the joint it draws); a layout shorter than its pour
//!   at the scale its sibling layout took, slid within the pour; with no forming plan, into the
//!   corner of the floor its tendons fall inside. The pours share the floor as the forming plan
//!   splits it, else cut midway between their layouts.
//! - **What is built**: each pour a pour piece over its part of the floor, at the design's
//!   thickness, its tendons on their drawn lines with an anchor at each end and chairs; the ribs
//!   as grade beams and the footings at their schedule size (`concrete` elements of the model).
//!   With no design page read, the default slab rule stands and the build says so.
//!
//! The words and tolerances are rule data (`ptdesign.json`).

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_doc::{Drawing, EntityKind, Handle};
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{BuildingSpec, ConcreteElement, DesignMark, DesignPage, DesignRib, DesignTendon, FootingType, FoundationDesign};
use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

const CMD: &str = "foundation.read";
/// Files read in one call, pages of each, design pages kept.
const MAX_FILES: usize = 40;
const MAX_PAGES: usize = 80;
const MAX_DESIGN_PAGES: usize = 40;
/// Objects looked at on one page, segments and texts kept (hostile pages).
const MAX_ENTS: usize = 1_000_000;
const MAX_SEGS: usize = 300_000;
const MAX_TEXTS: usize = 50_000;
/// Tendons, footings, ribs and table rows one page gives at most.
const MAX_ITEMS: usize = 20_000;
/// Positions a page is slid through across the floor when it fits it by one side.
const SLIDE_STEPS: u32 = 16;
/// Folder entries looked at for design files.
const MAX_WALK: usize = 20_000;
/// Dashed runs looked at for rib pairs (each against each).
const MAX_PAIRED: usize = 4_000;
/// Line groups (direction and offset) one page sorts its segments into.
const MAX_BUCKETS: usize = 200_000;
/// Elements one design builds at most.
const MAX_ELEMENTS: usize = 20_000;
/// Model elements looked at for the lowest floor.
const MAX_MODEL: usize = 2_000_000;

type P = [f64; 2];

// ─── Rules ──────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    file_words: Vec<String>,
    tendon_mark_kinds: Vec<MarkKind>,
    footing_schedule_words: Vec<String>,
    mark_headers: Vec<String>,
    qty_headers: Vec<String>,
    size_headers: Vec<String>,
    reinforcement_headers: Vec<String>,
    pour_words: Vec<String>,
    rib_words: RibWords,
    slab_words: Vec<String>,
    thick_words: Vec<String>,
    text_height_units: Units,
    min_identifiers: usize,
    fit: FitRules,
    rib_default: RibDefault,
    pub basis: Basis,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct MarkKind {
    word: String,
    kind: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct RibWords {
    width: Vec<String>,
    depth: Vec<String>,
}

/// Distances as multiples of the page's text height.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Units {
    identifier_reach: f64,
    identifier_off_axis: f64,
    neighbour_reach: f64,
    mark_off_axis: f64,
    tendon_min_length: f64,
    solid_gap: f64,
    dash_gap: f64,
    dash_piece_max: f64,
    rib_min_length: f64,
    rib_joined_min_length: f64,
    rib_pair_min: f64,
    rib_pair_max: f64,
    rib_join_gap: f64,
    footing_reach: f64,
    table_rows: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct FitRules {
    aspect_tolerance: f64,
    inside_tolerance_ft: f64,
    min_inside: f64,
    size_tolerance: f64,
    same_scale_tolerance: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct RibDefault {
    width_in: f64,
    depth_in: f64,
    basis: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Basis {
    pub pours: String,
    pub tendons: String,
    pub ribs: String,
    pub footings: String,
    pub default_slab: String,
}

#[derive(Default, Deserialize)]
struct File {
    #[serde(default)]
    ptdesign: Rules,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str::<File>(include_str!("ptdesign.json")).map(|f| f.ptdesign).unwrap_or_default())
}

// ─── Geometry helpers ───────────────────────────────────────────────────────

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn finite(p: P) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

fn mid(a: P, b: P) -> P {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// A box `[x0, y0, x1, y1]` round points.
fn bbox(pts: impl IntoIterator<Item = P>) -> Option<[f64; 4]> {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for p in pts {
        if finite(p) {
            b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
        }
    }
    (b[2] >= b[0] && b[3] >= b[1]).then_some(b)
}

// ─── Page primitives ────────────────────────────────────────────────────────

/// A text of the page, upper case: its insertion point, its middle, its reading direction and
/// up direction, and its height.
#[derive(Clone, Debug)]
struct Txt {
    v: String,
    at: P,
    c: P,
    u: P,
    n: P,
    h: f64,
}

fn normalise(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            '\u{201C}' | '\u{201D}' | '\u{2033}' => '"',
            '\u{2018}' | '\u{2019}' | '\u{2032}' => '\'',
            '\u{2013}' | '\u{2014}' => '-',
            c => c.to_ascii_uppercase(),
        })
        .collect()
}

fn page_texts(d: &Drawing) -> Vec<Txt> {
    let mut out: Vec<Txt> = Vec::new();
    for t in cadaddy_mepfix::sheet_facts::texts_with_tags(d).into_iter().take(MAX_TEXTS) {
        let v = normalise(&t.value);
        let at = [t.at.x, t.at.y];
        if v.is_empty() || !finite(at) || !(t.height > 0.0 && t.height.is_finite()) {
            continue;
        }
        let (s, co) = t.rotation.sin_cos();
        let (u, n) = ([co, s], [-s, co]);
        let w = 0.8 * t.height * v.chars().count() as f64;
        let c = add(add(at, mul(u, w / 2.0)), mul(n, t.height / 2.0));
        // The same lettering imported on several layers (a hidden text layer, a device layer)
        // is one text.
        if out.iter().any(|o| o.v == v && dist(o.c, c) < 0.3 * t.height) {
            continue;
        }
        out.push(Txt { v, at, c, u, n, h: t.height });
    }
    out
}

/// The page's usual text height: what every distance is judged by.
fn text_height(texts: &[Txt]) -> Option<f64> {
    let mut hs: Vec<f64> = texts.iter().map(|t| t.h).collect();
    hs.sort_by(f64::total_cmp);
    hs.get(hs.len() / 2).copied().filter(|h| *h > 0.0)
}

/// A closed four-sided outline: its middle and its two side lengths.
#[derive(Clone, Copy, Debug)]
struct Quad {
    c: P,
    a: f64,
    b: f64,
}

fn as_quad(pts: &[P]) -> Option<Quad> {
    let mut v: Vec<P> = pts.to_vec();
    if v.len() == 5 && v.first().zip(v.last()).is_some_and(|(a, b)| dist(*a, *b) < 1e-9) {
        v.pop();
    }
    let [p0, p1, p2, p3] = <[P; 4]>::try_from(v).ok()?;
    let (s0, s1, s2, s3) = (dist(p0, p1), dist(p1, p2), dist(p2, p3), dist(p3, p0));
    let close = |x: f64, y: f64| (x - y).abs() <= 0.1 * x.max(y);
    let square = dot(sub(p1, p0), sub(p2, p1)).abs() <= 0.05 * s0 * s1;
    (s0 > 0.0 && s1 > 0.0 && close(s0, s2) && close(s1, s3) && square).then(|| Quad { c: mid(p0, p2), a: s0, b: s1 })
}

fn primitives(d: &Drawing) -> (Vec<(P, P)>, Vec<Quad>, Vec<[f64; 4]>) {
    let mut segs: Vec<(P, P)> = Vec::new();
    let mut quads: Vec<Quad> = Vec::new();
    let mut outlines: Vec<[f64; 4]> = Vec::new();
    let push = |a: P, b: P, segs: &mut Vec<(P, P)>| {
        if finite(a) && finite(b) && dist(a, b) > 1e-9 && segs.len() < MAX_SEGS {
            segs.push((a, b));
        }
    };
    for e in d.model.iter().take(MAX_ENTS) {
        match &e.kind {
            EntityKind::Line(l) => push([l.a.x, l.a.y], [l.b.x, l.b.y], &mut segs),
            EntityKind::LwPolyline(pl) => {
                let pts: Vec<P> = pl.vertices.iter().take(10_000).map(|v| [v.p.x, v.p.y]).collect();
                if pts.len() >= 4
                    && outlines.len() < MAX_ITEMS
                    && let Some(b) = bbox(pts.iter().copied())
                {
                    outlines.push(b);
                }
                if (pl.closed || pts.len() == 5)
                    && let Some(q) = as_quad(&pts)
                    && quads.len() < MAX_ITEMS
                {
                    quads.push(q);
                }
                for w in pts.windows(2) {
                    if let [a, b] = w {
                        push(*a, *b, &mut segs);
                    }
                }
                if pl.closed
                    && let (Some(a), Some(b)) = (pts.last(), pts.first())
                {
                    push(*a, *b, &mut segs);
                }
            }
            _ => {}
        }
    }
    (segs, quads, outlines)
}

/// Collinear segments joined where the gap between them is at most `gap`: each run's ends, the
/// pieces it was made of and how many of those were short (`short` long at most: dashes).
#[derive(Clone, Copy, Debug)]
struct Chain {
    a: P,
    b: P,
    pieces: usize,
    short: usize,
}

impl Chain {
    fn len(&self) -> f64 {
        dist(self.a, self.b)
    }
    fn dir(&self) -> P {
        let l = self.len().max(1e-12);
        mul(sub(self.b, self.a), 1.0 / l)
    }
    fn dashed(&self) -> bool {
        self.pieces >= 3 && self.short * 5 >= self.pieces * 4
    }
    /// How far `p` is off the chain's line, and where along it (0 at `a`).
    fn locate(&self, p: P) -> (f64, f64) {
        let d = self.dir();
        let w = sub(p, self.a);
        (cross(d, w).abs(), dot(d, w))
    }
}

fn chains(segs: &[(P, P)], gap: f64, short: f64, off_tol: f64) -> Vec<Chain> {
    let mut buckets: HashMap<(i64, i64), (P, P, f64, Vec<(f64, f64, bool)>)> = HashMap::new();
    let off_tol = off_tol.max(1e-9);
    for (a, b) in segs {
        let l = dist(*a, *b);
        let mut d = mul(sub(*b, *a), 1.0 / l);
        if d[0] < -1e-12 || (d[0].abs() <= 1e-12 && d[1] < 0.0) {
            d = mul(d, -1.0);
        }
        let n = [-d[1], d[0]];
        let ang = d[1].atan2(d[0]);
        let off = dot(*a, n);
        let key = ((ang / 0.004).round() as i64, (off / off_tol).round() as i64);
        if !buckets.contains_key(&key) && buckets.len() >= MAX_BUCKETS {
            continue;
        }
        let entry = buckets.entry(key).or_insert((d, n, off, Vec::new()));
        let (t0, t1) = (dot(*a, entry.0), dot(*b, entry.0));
        entry.3.push((t0.min(t1), t0.max(t1), l <= short));
    }
    let mut out = Vec::new();
    let mut keys: Vec<&(i64, i64)> = buckets.keys().collect();
    keys.sort();
    for k in keys {
        let Some((d, n, off, iv)) = buckets.get(k) else { continue };
        let mut iv = iv.clone();
        iv.sort_by(|x, y| x.0.total_cmp(&y.0));
        let base = mul(*n, *off);
        let mut cur: Option<(f64, f64, usize, usize)> = None;
        for (s, e, sh) in iv {
            cur = match cur {
                Some((cs, ce, np, ns)) if s <= ce + gap => Some((cs, ce.max(e), np + 1, ns + usize::from(sh))),
                Some((cs, ce, np, ns)) => {
                    out.push(Chain { a: add(base, mul(*d, cs)), b: add(base, mul(*d, ce)), pieces: np, short: ns });
                    Some((s, e, 1, usize::from(sh)))
                }
                None => Some((s, e, 1, usize::from(sh))),
            };
        }
        if let Some((cs, ce, np, ns)) = cur {
            out.push(Chain { a: add(base, mul(*d, cs)), b: add(base, mul(*d, ce)), pieces: np, short: ns });
        }
    }
    out
}

// ─── Words and numbers ──────────────────────────────────────────────────────

/// A length as printed, in inches: `2'-6"`, `0'-11"`, `12"`, `3'-6 1/2"`, `4'`.
fn length_in(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches(['.', ',', ';']);
    let frac = |t: &str| -> Option<f64> {
        let t = t.trim();
        if let Some((w, f)) = t.split_once(' ') {
            return Some(frac_only(w)? + frac_only(f)?);
        }
        frac_only(t)
    };
    fn frac_only(t: &str) -> Option<f64> {
        let t = t.trim();
        match t.split_once('/') {
            Some((a, b)) => {
                let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
                (b > 0.0).then(|| a / b)
            }
            None => t.parse::<f64>().ok(),
        }
    }
    let v = if let Some((ft, rest)) = s.split_once('\'') {
        let ft: f64 = ft.trim().parse().ok()?;
        let rest = rest.trim().trim_start_matches('-').trim();
        let inches = if rest.is_empty() { 0.0 } else { frac(rest.strip_suffix('"')?)? };
        ft * 12.0 + inches
    } else {
        frac(s.strip_suffix('"')?)?
    };
    (v.is_finite() && v >= 0.0).then_some(v)
}

/// The tokens of a text, a fraction kept with the whole number before it (`6 1/2"`) and a `x`
/// between two lengths split off (`10"x26"`).
fn tokens(s: &str) -> Vec<String> {
    let spaced = s.replace('X', " X ");
    let mut out: Vec<String> = Vec::new();
    for t in spaced.split_whitespace() {
        let joins = t.contains('/') && t.ends_with('"') && out.last().is_some_and(|p| p.chars().last().is_some_and(|c| c.is_ascii_digit()));
        match out.last_mut() {
            Some(prev) if joins => {
                prev.push(' ');
                prev.push_str(t);
            }
            _ => out.push(t.to_string()),
        }
    }
    out
}

fn has_word(s: &str, word: &str) -> bool {
    let w = word.trim();
    !w.is_empty()
        && s.match_indices(w).any(|(i, _)| {
            let before = s.get(..i).and_then(|b| b.chars().last());
            let after = s.get(i + w.len()..).and_then(|a| a.chars().next());
            !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
        })
}

/// A tendon count identifier: `(37)`, or two side by side `(62)(63)`.
fn identifiers(v: &str) -> Option<Vec<u32>> {
    let t: String = v.chars().filter(|c| !c.is_whitespace()).collect();
    let inner = t.strip_prefix('(')?.strip_suffix(')')?;
    let nums: Option<Vec<u32>> = inner.split(")(").map(|x| x.parse::<u32>().ok().filter(|n| *n > 0 && *n < 100_000)).collect();
    nums.filter(|n| !n.is_empty() && n.len() <= 4)
}

/// A tendon mark: letters, a dash, a number (`S-40`, `B-12`, `ST-12A`).
fn tendon_mark(v: &str) -> bool {
    let Some((a, b)) = v.split_once('-') else { return false };
    let digits = b.trim_end_matches(|c: char| c.is_ascii_uppercase());
    (1..=3).contains(&a.len())
        && a.chars().all(|c| c.is_ascii_uppercase())
        && (1..=4).contains(&digits.len())
        && digits.chars().all(|c| c.is_ascii_digit())
        && b.len() - digits.len() <= 1
}

/// A footing mark and its alternates: `F2A`, `F2B/P2B`, `F-1`, `PF2`.
fn footing_marks(v: &str) -> Option<Vec<String>> {
    let one = |m: &str| {
        let m = m.trim();
        let letters = m.chars().take_while(|c| c.is_ascii_uppercase()).count();
        let rest = m.get(letters..).unwrap_or_default().trim_start_matches('-');
        (1..=3).contains(&letters)
            && rest.chars().next().is_some_and(|c| c.is_ascii_digit())
            && rest.len() <= 6
            && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
    };
    let parts: Vec<String> = v.split('/').map(|m| m.trim().to_string()).collect();
    (!parts.is_empty() && parts.len() <= 4 && parts.iter().all(|m| one(m))).then_some(parts)
}

fn whole(v: &str) -> Option<u32> {
    v.trim().trim_end_matches('.').parse::<u32>().ok().filter(|n| *n < 100_000)
}

/// The pour a text names: `POUR 1`, `POUR #2`, `... , POUR A` (the token after the word).
fn pour_of(v: &str, words: &[String]) -> Option<String> {
    let toks: Vec<&str> = v.split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')').filter(|t| !t.is_empty()).collect();
    for (i, t) in toks.iter().enumerate() {
        if words.iter().any(|w| w.eq_ignore_ascii_case(t)) {
            let next = toks.get(i + 1).map(|n| n.trim_start_matches('#')).unwrap_or_default();
            let letters = next.chars().filter(|c| c.is_ascii_alphabetic()).count();
            let digits = next.chars().filter(|c| c.is_ascii_digit()).count();
            if !next.is_empty() && next.len() <= 3 && letters + digits == next.len() && (letters <= 1) && (digits > 0 || letters == 1) {
                return Some(next.to_string());
            }
        }
    }
    None
}

/// The plan scale a text prints: `SCALE: 1/8" = 1'-0"` → inches per foot.
fn scale_of(v: &str) -> Option<f64> {
    let i = v.find("SCALE")?;
    let rest = v.get(i + 5..)?;
    let (lhs, rhs) = rest.split_once('=')?;
    let lhs = lhs.trim_start_matches([':', '-', ' ']).trim();
    let num = length_in(lhs)?;
    let foot = length_in(rhs.split_whitespace().next()?)?;
    (num > 0.0 && (foot - 12.0).abs() < 1e-6).then_some(num)
}

// ─── Reading a page ─────────────────────────────────────────────────────────

/// A table under a header row: each row's cells by column (`MARK`, `QTY`, `SIZE`, `REINF`,
/// else the header's own text), keyed by the row's mark cell.
struct Table {
    rows: Vec<(usize, BTreeMap<String, Vec<String>>)>,
    used: BTreeSet<usize>,
    header: usize,
}

/// A column heading: a word or two of letters (`QTY.`, `REINFORCEMENT`), no figures or brackets.
fn heading(v: &str) -> bool {
    v.chars().filter(|c| c.is_ascii_alphabetic()).count() >= 2 && !v.chars().any(|c| c.is_ascii_digit() || matches!(c, '(' | ')' | '"' | '\''))
}

fn same_turn(a: &Txt, b: &Txt) -> bool {
    dot(a.u, b.u) > 0.995
}

fn column_name(v: &str, r: &Rules) -> String {
    let is = |list: &[String]| list.iter().any(|w| w.eq_ignore_ascii_case(v.trim()));
    if is(&r.mark_headers) {
        "MARK".into()
    } else if is(&r.qty_headers) {
        "QTY".into()
    } else if is(&r.size_headers) {
        "SIZE".into()
    } else if is(&r.reinforcement_headers) {
        "REINF".into()
    } else {
        v.trim().to_string()
    }
}

/// The table whose header row holds the mark header `hi`: rows anchored on the mark cells under
/// it that `is_mark` accepts, every other cell put in the nearest column and row.
fn read_table(texts: &[Txt], hi: usize, h: f64, r: &Rules, is_mark: &dyn Fn(&str) -> bool) -> Option<Table> {
    let hd = texts.get(hi)?;
    let u_of = |t: &Txt| dot(sub(t.c, hd.c), hd.u);
    let ul_of = |t: &Txt| dot(sub(t.at, hd.at), hd.u);
    let v_of = |t: &Txt| dot(sub(t.c, hd.c), hd.n);
    // The header row.
    let mut cols: Vec<(String, f64, f64, usize)> = texts
        .iter()
        .enumerate()
        .filter(|(i, t)| *i == hi || (same_turn(t, hd) && v_of(t).abs() <= 1.2 * h && u_of(t).abs() <= 60.0 * h && heading(&t.v) && !is_mark(&t.v)))
        .map(|(i, t)| (column_name(&t.v, r), u_of(t), ul_of(t), i))
        .collect();
    cols.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mark_col = cols.iter().find(|c| c.3 == hi).map(|c| (c.1, c.2))?;
    let col_of = |t: &Txt| -> Option<String> {
        cols.iter()
            .map(|c| (c, (u_of(t) - c.1).abs().min((ul_of(t) - c.2).abs())))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, d)| *d <= 6.0 * h)
            .map(|(c, _)| c.0.clone())
    };
    let header_idx: BTreeSet<usize> = cols.iter().map(|c| c.3).collect();
    // The rows: mark cells in the mark column below the header, until a gap of several rows.
    let mut anchors: Vec<(usize, f64)> = texts
        .iter()
        .enumerate()
        .filter(|(i, t)| {
            !header_idx.contains(i)
                && same_turn(t, hd)
                && v_of(t) < -0.5 * h
                && v_of(t) > -r.text_height_units.table_rows * h
                && ((u_of(t) - mark_col.0).abs() <= 2.0 * h || (ul_of(t) - mark_col.1).abs() <= 2.0 * h)
                && is_mark(&t.v)
        })
        .map(|(i, t)| (i, v_of(t)))
        .collect();
    anchors.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut kept: Vec<(usize, f64)> = Vec::new();
    for (i, v) in anchors {
        let last = kept.last().map_or(0.0, |k| k.1);
        // The table ends where its rows stop: a gap well past its row spacing (plan marks in
        // line with the column further down the page are not its rows).
        let limit = match kept.as_slice() {
            [.., a, b] => (2.5 * (a.1 - b.1)).max(1.5 * h),
            _ => 14.0 * h,
        };
        if last - v > limit {
            break;
        }
        kept.push((i, v));
        if kept.len() >= MAX_ITEMS {
            break;
        }
    }
    if kept.is_empty() {
        return None;
    }
    // Cells of several lines hang under the last row: down a row's spacing (at least 3 lines).
    let spacing = match kept.as_slice() {
        [a, b, ..] => a.1 - b.1,
        _ => 0.0,
    };
    let lowest = kept.last().map_or(0.0, |k| k.1) - spacing.max(3.0 * h);
    let mut rows: Vec<(usize, BTreeMap<String, Vec<String>>)> = kept
        .iter()
        .map(|(i, _)| (*i, BTreeMap::from([("MARK".to_string(), vec![texts.get(*i).map(|t| t.v.clone()).unwrap_or_default()])])))
        .collect();
    let mut used: BTreeSet<usize> = kept.iter().map(|k| k.0).chain(header_idx.iter().copied()).collect();
    for (i, t) in texts.iter().enumerate() {
        if used.contains(&i) || !same_turn(t, hd) {
            continue;
        }
        let v = v_of(t);
        if !(v < 0.5 * h && v > lowest) {
            continue;
        }
        let Some(col) = col_of(t) else { continue };
        if col == "MARK" {
            continue;
        }
        // The row whose mark is nearest above or level with the cell (cells of several lines
        // hang under their mark).
        let row = kept.iter().enumerate().filter(|(_, k)| k.1 >= v - 0.8 * h).min_by(|a, b| (a.1.1 - v).total_cmp(&(b.1.1 - v))).map(|(j, _)| j);
        if let Some(j) = row
            && let Some((_, cells)) = rows.get_mut(j)
        {
            cells.entry(col).or_default().push(t.v.clone());
            used.insert(i);
        }
    }
    Some(Table { rows, used, header: hi })
}

/// What one page draws.
struct PageRead {
    page: DesignPage,
    schedules: Vec<FootingType>,
    slab: Option<(f64, String)>,
    rib: Option<(f64, f64, String)>,
    notes: Vec<String>,
}

/// Read one page (in its own units) of a slab or foundation design.
fn read_page(d: &Drawing, source: &str) -> Option<PageRead> {
    let r = rules();
    let k = &r.text_height_units;
    let texts = page_texts(d);
    let h = text_height(&texts)?;
    let (segs, quads, outlines) = primitives(d);
    let mut notes = Vec::new();
    // Tables: a strand list (tendon marks and their quantities) and footing schedules.
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let mut listed: u32 = 0;
    let mut schedules: Vec<FootingType> = Vec::new();
    for (hi, t) in texts.iter().enumerate() {
        if !r.mark_headers.iter().any(|w| w.eq_ignore_ascii_case(&t.v)) {
            continue;
        }
        if let Some(tb) = read_table(&texts, hi, h, r, &|v| tendon_mark(v)) {
            let qty: u32 = tb.rows.iter().filter_map(|(_, c)| c.get("QTY").and_then(|q| q.iter().find_map(|x| whole(x)))).sum();
            if qty > 0 {
                listed = listed.saturating_add(qty);
                used.extend(tb.used.iter().copied());
                continue;
            }
        }
        if let Some(tb) = read_table(&texts, hi, h, r, &|v| footing_marks(v).is_some()) {
            let hd = texts.get(tb.header)?;
            let title = texts
                .iter()
                .filter(|x| same_turn(x, hd) && r.footing_schedule_words.iter().any(|w| x.v.contains(w.as_str())))
                .map(|x| (x, dot(sub(x.c, hd.c), hd.n), dot(sub(x.c, hd.c), hd.u)))
                .filter(|(_, v, u)| *v > 0.0 && *v <= 8.0 * h && u.abs() <= 40.0 * h)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(x, _, _)| x.v.clone());
            let Some(title) = title else { continue };
            let pour = pour_of(&title, &r.pour_words).unwrap_or_default();
            for (_, cells) in &tb.rows {
                let Some(marks) = cells.get("MARK").and_then(|m| m.first()).and_then(|m| footing_marks(m)) else { continue };
                let size = cells.get("SIZE").and_then(|s| s.iter().find_map(|x| size_of(x)));
                let Some(size) = size else { continue };
                let qty = cells.get("QTY").and_then(|q| q.iter().find_map(|x| whole(x))).unwrap_or(0);
                let reinforcement = cells.get("REINF").map(|v| v.join("; ")).unwrap_or_default();
                if schedules.len() < MAX_ITEMS {
                    schedules.push(FootingType {
                        marks,
                        qty,
                        size_in: size,
                        reinforcement: reinforcement.chars().take(300).collect(),
                        schedule: title.chars().take(120).collect(),
                        pour: pour.clone(),
                        source: source.to_string(),
                    });
                }
            }
            used.extend(tb.used.iter().copied());
        }
    }
    // Tendons: an identifier at the end of a long drawn line.
    let solid: Vec<Chain> =
        chains(&segs, k.solid_gap * h, 0.0, 0.25 * h).into_iter().filter(|c| c.len() >= k.tendon_min_length * h && !c.dashed()).collect();
    let mut ids: Vec<(usize, Vec<u32>)> =
        texts.iter().enumerate().filter(|(i, _)| !used.contains(i)).filter_map(|(i, t)| identifiers(&t.v).map(|n| (i, n))).collect();
    ids.truncate(MAX_ITEMS);
    let id_count: usize = ids.iter().map(|(_, n)| n.len()).sum();
    let mut tendons: Vec<DesignTendon> = Vec::new();
    if id_count >= r.min_identifiers {
        let mut cand: Vec<(f64, usize, usize)> = Vec::new();
        for (j, (ti, _)) in ids.iter().enumerate() {
            let Some(t) = texts.get(*ti) else { continue };
            for (ci, ch) in solid.iter().enumerate() {
                let d = ch.dir();
                for (end, out) in [(ch.b, d), (ch.a, mul(d, -1.0))] {
                    let w = sub(t.c, end);
                    let along = dot(w, out);
                    let off = cross(out, w).abs();
                    if along >= -1.5 * h && along <= k.identifier_reach * h && off <= k.identifier_off_axis * h {
                        cand.push((along.max(0.0).hypot(off), j, ci));
                    }
                }
            }
            if cand.len() > 4 * MAX_ITEMS {
                break;
            }
        }
        cand.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut chain_used: BTreeSet<usize> = BTreeSet::new();
        let mut taken: Vec<usize> = vec![0; ids.len()];
        let mut paths: BTreeMap<u32, Vec<P>> = BTreeMap::new();
        for (_, j, ci) in cand {
            let (Some((_, nums)), Some(n)) = (ids.get(j), taken.get(j).copied()) else { continue };
            if n >= nums.len() || chain_used.contains(&ci) {
                continue;
            }
            let (Some(num), Some(ch)) = (nums.get(n), solid.get(ci)) else { continue };
            if paths.contains_key(num) {
                continue;
            }
            paths.insert(*num, vec![ch.a, ch.b]);
            chain_used.insert(ci);
            if let Some(x) = taken.get_mut(j) {
                *x += 1;
            }
        }
        let numbers: BTreeSet<u32> = ids.iter().flat_map(|(_, n)| n.iter().copied()).collect();
        for num in numbers {
            tendons.push(DesignTendon {
                number: num,
                mark: String::new(),
                kind: String::new(),
                path: paths.get(&num).cloned().unwrap_or_default(),
                derived: false,
            });
        }
        // An identifier at the end of no line found: the tendon its neighbours show, along the
        // nearest drawn tendon's line moved across to the identifier (derived, said so).
        let at_of: BTreeMap<u32, P> =
            ids.iter().filter_map(|(ti, nums)| texts.get(*ti).map(|t| nums.iter().map(move |n| (*n, t.c)))).flatten().collect();
        let drawn_paths: Vec<(P, P)> = tendons
            .iter()
            .filter_map(|t| match t.path.as_slice() {
                [a, b] => Some((*a, *b)),
                _ => None,
            })
            .collect();
        let mut derived = 0usize;
        for td in tendons.iter_mut().filter(|t| t.path.is_empty()) {
            let Some(c) = at_of.get(&td.number).copied() else { continue };
            let near = drawn_paths.iter().map(|(a, b)| (dist(*a, c).min(dist(*b, c)), *a, *b)).min_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((_, a, b)) = near.filter(|n| n.0 <= k.neighbour_reach * h) {
                let ch = Chain { a, b, pieces: 1, short: 0 };
                let dir = ch.dir();
                let e = if dist(a, c) <= dist(b, c) { a } else { b };
                let w = sub(c, e);
                let across = sub(w, mul(dir, dot(w, dir)));
                td.path = vec![add(a, across), add(b, across)];
                td.derived = true;
                derived += 1;
            }
        }
        let unplaced = tendons.iter().filter(|t| t.path.is_empty()).count();
        if derived > 0 {
            notes.push(format!("{source}: {derived} tendon identifier(s) are at the end of no drawn line found: laid along the nearest drawn tendon's line through the identifier (derived)"));
        }
        if unplaced > 0 {
            notes.push(format!("{source}: {unplaced} tendon identifier(s) have no drawn tendon near them: counted, not drawn"));
        }
        // Marks along the tendons; an unlabelled tendon takes its labelled neighbour's.
        let mut cand: Vec<(f64, usize, usize)> = Vec::new();
        for (i, t) in texts.iter().enumerate() {
            if used.contains(&i) || !tendon_mark(&t.v) {
                continue;
            }
            for (ti, td) in tendons.iter().enumerate() {
                let [a, b] = match td.path.as_slice() {
                    [a, b] => [*a, *b],
                    _ => continue,
                };
                let ch = Chain { a, b, pieces: 1, short: 0 };
                let (off, along) = ch.locate(t.c);
                // A mark reads along its tendon.
                if off <= k.mark_off_axis * h && along >= -h && along <= ch.len() + h && dot(t.u, ch.dir()).abs() > 0.9 {
                    cand.push((off, i, ti));
                }
            }
        }
        cand.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut labelled_by: BTreeSet<usize> = BTreeSet::new();
        for (_, i, ti) in cand {
            if labelled_by.contains(&i) {
                continue;
            }
            if let (Some(t), Some(td)) = (texts.get(i), tendons.get_mut(ti))
                && td.mark.is_empty()
            {
                td.mark = t.v.clone();
                labelled_by.insert(i);
            }
        }
        let labelled: Vec<(P, P, f64, String)> = tendons
            .iter()
            .filter(|t| !t.mark.is_empty())
            .filter_map(|t| match t.path.as_slice() {
                [a, b] => Some((mid(*a, *b), Chain { a: *a, b: *b, pieces: 1, short: 0 }.dir(), dist(*a, *b), t.mark.clone())),
                _ => None,
            })
            .collect();
        for td in tendons.iter_mut().filter(|t| t.mark.is_empty()) {
            let [a, b] = match td.path.as_slice() {
                [a, b] => [*a, *b],
                _ => continue,
            };
            let (m, l) = (mid(a, b), dist(a, b));
            let dir = Chain { a, b, pieces: 1, short: 0 }.dir();
            if let Some(best) = labelled
                .iter()
                .filter(|x| dot(x.1, dir).abs() > 0.999 && (x.2 - l).abs() <= 0.1 * l.max(x.2))
                .min_by(|x, y| dist(x.0, m).total_cmp(&dist(y.0, m)))
            {
                td.mark = best.3.clone();
            }
        }
        // Slab or beam by the legend (`S-XX = SLAB TENDONS`).
        let mut legend: BTreeMap<String, String> = BTreeMap::new();
        for t in &texts {
            let v = t.v.trim_start_matches('*');
            if let Some((lhs, rhs)) = v.split_once('=')
                && let Some((prefix, xx)) = lhs.trim().split_once('-')
                && xx.trim().chars().all(|c| c == 'X')
                && !xx.trim().is_empty()
                && let Some(kind) = r.tendon_mark_kinds.iter().find(|m| has_word(rhs, &m.word))
            {
                legend.insert(prefix.trim().to_string(), kind.kind.clone());
            }
        }
        for td in &mut tendons {
            if let Some((prefix, _)) = td.mark.split_once('-') {
                td.kind = legend.get(prefix).cloned().unwrap_or_default();
            }
        }
    }
    // Ribs: pairs of parallel dashed lines a rib's width apart, joined along their line.
    let dashed: Vec<Chain> = chains(&segs, k.dash_gap * h, k.dash_piece_max * h, 0.25 * h)
        .into_iter()
        .filter(|c| c.dashed() && c.len() >= k.rib_min_length * h)
        .take(MAX_PAIRED)
        .collect();
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, a) in dashed.iter().enumerate() {
        for (j, b) in dashed.iter().enumerate().skip(i + 1) {
            if dot(a.dir(), b.dir()).abs() < 0.9995 {
                continue;
            }
            let (off, _) = a.locate(b.a);
            if off < k.rib_pair_min * h || off > k.rib_pair_max * h {
                continue;
            }
            let (_, t0) = a.locate(b.a);
            let (_, t1) = a.locate(b.b);
            let ov = t0.max(t1).min(a.len()) - t0.min(t1).max(0.0);
            if ov >= 0.5 * a.len().min(b.len()) {
                pairs.push((off, i, j));
            }
        }
        if pairs.len() > 4 * MAX_ITEMS {
            break;
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut in_pair: BTreeSet<usize> = BTreeSet::new();
    let mut pieces: Vec<(P, P, f64)> = Vec::new();
    // An edge beam: the slab's solid edge and its inner face dashed a rib's width inside it.
    let edges: Vec<Chain> = chains(&segs, k.solid_gap * h, 0.0, 0.25 * h)
        .into_iter()
        .filter(|c| !c.dashed() && c.len() >= k.rib_joined_min_length * h)
        .take(MAX_PAIRED)
        .collect();
    for (off, i, j) in pairs {
        if in_pair.contains(&i) || in_pair.contains(&j) {
            continue;
        }
        let (Some(a), Some(b)) = (dashed.get(i), dashed.get(j)) else { continue };
        let d = a.dir();
        let (_, t0) = a.locate(b.a);
        let (_, t1) = a.locate(b.b);
        let (s, e) = (t0.min(t1).max(0.0), t0.max(t1).min(a.len()));
        let shift = mul(sub(b.a, add(a.a, mul(d, a.locate(b.a).1))), 0.5);
        pieces.push((add(add(a.a, mul(d, s)), shift), add(add(a.a, mul(d, e)), shift), off));
        in_pair.insert(i);
        in_pair.insert(j);
    }
    for (i, a) in dashed.iter().enumerate() {
        if in_pair.contains(&i) {
            continue;
        }
        let edge = edges
            .iter()
            .filter(|e| dot(a.dir(), e.dir()).abs() >= 0.9995)
            .filter_map(|e| {
                let (off, t0) = e.locate(a.a);
                let (_, t1) = e.locate(a.b);
                let inside = t0.min(t1) >= -0.5 * h && t0.max(t1) <= e.len() + 0.5 * h;
                (off >= k.rib_pair_min * h && off <= k.rib_pair_max * h && inside).then_some((off, e))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((off, e)) = edge {
            let d = e.dir();
            let foot = |p: P| add(e.a, mul(d, dot(sub(p, e.a), d)));
            let half = |p: P| mid(p, foot(p));
            pieces.push((half(a.a), half(a.b), off));
            in_pair.insert(i);
        }
    }
    let mut ribs: Vec<DesignRib> = Vec::new();
    {
        let segs: Vec<(P, P)> = pieces.iter().map(|p| (p.0, p.1)).collect();
        let width_at = |c: &Chain| -> f64 {
            let ws: Vec<f64> = pieces
                .iter()
                .filter(|p| {
                    let (o, t) = c.locate(mid(p.0, p.1));
                    o <= 0.5 * h && t >= -h && t <= c.len() + h
                })
                .map(|p| p.2)
                .collect();
            if ws.is_empty() { 0.0 } else { ws.iter().sum::<f64>() / ws.len() as f64 }
        };
        for c in chains(&segs, k.rib_join_gap * h, 0.0, 0.5 * h) {
            if ribs.len() >= MAX_ITEMS {
                break;
            }
            // Lettering drawn in strokes pairs up too: a rib runs a good part of a plan.
            if c.len() < k.rib_joined_min_length * h {
                continue;
            }
            ribs.push(DesignRib { path: vec![c.a, c.b], width: width_at(&c) });
        }
    }
    // Pours: labels on the plan, and the page's own pour from its title.
    let mut pour_labels: Vec<DesignMark> = Vec::new();
    // The page's own pour: its title's (a title naming the tendons or the layout first).
    let mut page_pour: Option<(bool, String)> = None;
    for t in &texts {
        let Some(p) = pour_of(&t.v, &r.pour_words) else { continue };
        let words = t.v.split_whitespace().count();
        if words <= 3 {
            if pour_labels.len() < MAX_ITEMS && !pour_labels.iter().any(|l| l.mark == p) {
                pour_labels.push(DesignMark { mark: p, at: t.c, on_symbol: false });
            }
        } else {
            let titled = has_word(&t.v, "TENDON") || has_word(&t.v, "LAYOUT") || has_word(&t.v, "TENDONS");
            if page_pour.as_ref().is_none_or(|(was, _)| titled && !*was) {
                page_pour = Some((titled, p));
            }
        }
    }
    let page_pour = page_pour.map(|x| x.1).unwrap_or_default();
    // Footing marks on the plan, at the square each labels.
    let aliases: BTreeMap<String, usize> = schedules.iter().enumerate().flat_map(|(i, s)| s.marks.iter().map(move |m| (m.clone(), i))).collect();
    let mut footings: Vec<DesignMark> = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        if used.contains(&i) || t.v.contains('(') {
            continue;
        }
        let Some(&ty) = aliases.get(t.v.trim()) else { continue };
        let ratio = schedules.get(ty).map_or(1.0, |s| (s.size_in[0] / s.size_in[1].max(1e-9)).max(s.size_in[1] / s.size_in[0].max(1e-9)));
        let sq = quads
            .iter()
            .filter(|q| {
                let rq = q.a.max(q.b) / q.a.min(q.b).max(1e-12);
                q.a.min(q.b) >= 0.5 * h && q.a.max(q.b) <= 12.0 * h && (rq - ratio).abs() <= 0.3 * ratio && dist(q.c, t.c) <= k.footing_reach * h
            })
            .min_by(|a, b| dist(a.c, t.c).total_cmp(&dist(b.c, t.c)));
        if footings.len() < MAX_ITEMS {
            footings.push(DesignMark { mark: t.v.trim().to_string(), at: sq.map_or(t.c, |q| q.c), on_symbol: sq.is_some() });
        }
    }
    // The plan's extent: the tendons' lines, else the ribs' (out by half their width), else the
    // marks'.
    // A rib's edges: its centreline out by half its width to either side (not past its ends).
    let rib_pts = ribs.iter().flat_map(|rb| match rb.path.as_slice() {
        [a, b] => {
            let d = Chain { a: *a, b: *b, pieces: 1, short: 0 }.dir();
            let n = mul([-d[1], d[0]], rb.width / 2.0);
            vec![add(*a, n), sub(*a, n), add(*b, n), sub(*b, n)]
        }
        _ => rb.path.clone(),
    });
    let plan = if tendons.iter().any(|t| !t.path.is_empty()) {
        bbox(tendons.iter().flat_map(|t| t.path.iter().copied()))
    } else if !ribs.is_empty() {
        // Out to the slab's edges: the outlines drawn round the ribs (the slab's or each pour's;
        // not the sheet's border, much larger).
        bbox(rib_pts).map(|rb| {
            let (rw, rh) = (rb[2] - rb[0], rb[3] - rb[1]);
            outlines
                .iter()
                .filter(|o| {
                    let m = box_meet(**o, rb);
                    box_area(m) >= 0.25 * box_area(rb) && o[2] - o[0] <= 1.3 * rw && o[3] - o[1] <= 1.3 * rh
                })
                .fold(rb, |a, o| [a[0].min(o[0]), a[1].min(o[1]), a[2].max(o[2]), a[3].max(o[3])])
        })
    } else {
        bbox(footings.iter().map(|f| f.at).chain(pour_labels.iter().map(|l| l.at)))
    };
    // Footings and labels outside the plan are a detail's or a table's.
    if let Some(b) = plan {
        let m = 0.05 * (b[2] - b[0]).max(b[3] - b[1]);
        let inside = |p: P| p[0] >= b[0] - m && p[0] <= b[2] + m && p[1] >= b[1] - m && p[1] <= b[3] + m;
        footings.retain(|f| inside(f.at));
        pour_labels.retain(|l| inside(l.at));
    }
    // A joint between two pour labels: a long line across, between them.
    let mut joints: Vec<[P; 2]> = Vec::new();
    if let (Some(b), [l0, l1, ..]) = (plan, pour_labels.as_slice()) {
        let gap = sub(l1.at, l0.at);
        let gl = dist(l0.at, l1.at).max(1e-12);
        let g = mul(gap, 1.0 / gl);
        let across = if g[0].abs() >= g[1].abs() { b[3] - b[1] } else { b[2] - b[0] };
        let joint = chains(&segs, k.solid_gap * h, 0.0, 0.25 * h)
            .into_iter()
            .filter(|c| !c.dashed() && dot(c.dir(), g).abs() < 0.09 && c.len() >= 0.6 * across)
            .filter(|c| {
                let t = dot(sub(mid(c.a, c.b), l0.at), g);
                t > 0.1 * gl && t < 0.9 * gl
            })
            .min_by(|a, c| {
                let ta = (dot(sub(mid(a.a, a.b), l0.at), g) - gl / 2.0).abs();
                let tc = (dot(sub(mid(c.a, c.b), l0.at), g) - gl / 2.0).abs();
                ta.total_cmp(&tc)
            });
        if let Some(j) = joint {
            joints.push([j.a, j.b]);
        }
    }
    // The slab's thickness and the ribs' section, as printed.
    let mut slab = None;
    let mut rib = None;
    for t in &texts {
        let toks = tokens(&t.v);
        if slab.is_none() && r.slab_words.iter().any(|w| has_word(&t.v, w)) {
            let at = toks.iter().position(|x| r.thick_words.iter().any(|w| x.trim_end_matches(':') == w.as_str()));
            let v = at.and_then(|i| {
                i.checked_sub(1)
                    .and_then(|j| toks.get(j))
                    .and_then(|x| length_in(x))
                    .or_else(|| toks.iter().skip(i + 1).find_map(|x| length_in(x.trim_start_matches(['=', ':']))))
            });
            if let Some(v) = v.filter(|v| (2.0..=24.0).contains(v)) {
                slab = Some((v, format!("{source}: {}", t.v.chars().take(80).collect::<String>())));
            }
        }
        if rib.is_none() {
            let before = |words: &[String]| {
                toks.iter()
                    .position(|x| words.iter().any(|w| x.trim_end_matches('.') == w.as_str()))
                    .and_then(|i| i.checked_sub(1))
                    .and_then(|j| toks.get(j))
                    .and_then(|x| length_in(x))
            };
            if let (Some(w), Some(dd)) = (before(&r.rib_words.width), before(&r.rib_words.depth))
                && (4.0..=48.0).contains(&w)
                && (6.0..=96.0).contains(&dd)
            {
                rib = Some((w, dd, format!("{source}: {}", t.v.chars().take(80).collect::<String>())));
            }
        }
    }
    let scale_in_per_ft = texts.iter().filter_map(|t| scale_of(&t.v)).fold(f64::INFINITY, f64::min);
    let scale_in_per_ft = if scale_in_per_ft.is_finite() { scale_in_per_ft } else { 0.0 };
    // A tendon layout draws most of its identifiers' tendons; a few bracketed numbers by lines
    // of another plan are not one.
    let drawn = tendons.iter().filter(|t| !t.path.is_empty() && !t.derived).count();
    if drawn < r.min_identifiers.max(1) || drawn * 2 < tendons.len() {
        tendons.clear();
    }
    let kind = if tendons.is_empty() { "foundation_plan" } else { "tendon_layout" };
    // A plan of the foundation marks its footings or its pours: ribs alone are a detail's or
    // a section's lines.
    if tendons.is_empty() && footings.is_empty() && pour_labels.is_empty() {
        ribs.clear();
    }
    if tendons.is_empty() && footings.is_empty() && ribs.is_empty() {
        // Nothing of a plan: a page of schedules or details may still give the sections.
        if schedules.is_empty() && slab.is_none() && rib.is_none() {
            return None;
        }
    }
    let plan = plan.unwrap_or([0.0; 4]);
    if listed > 0 && !tendons.is_empty() && listed as usize != tendons.len() {
        notes.push(format!("{source}: the strand list gives {listed} tendons, the layout draws {} identifiers", tendons.len()));
    }
    Some(PageRead {
        page: DesignPage {
            source: source.to_string(),
            kind: kind.into(),
            pour: if kind == "tendon_layout" { page_pour } else { String::new() },
            plan,
            scale_in_per_ft,
            tendons,
            listed_tendons: listed,
            footings,
            ribs,
            pour_labels,
            joints,
        },
        schedules,
        slab,
        rib,
        notes,
    })
}

/// `3'-0" X 3'-0" X 1'-6"` → inches.
fn size_of(v: &str) -> Option<[f64; 3]> {
    let parts: Vec<f64> = v.split(['X', 'x']).map(length_in).collect::<Option<Vec<f64>>>()?;
    match parts.as_slice() {
        [a, b, c] if *a > 0.0 && *b > 0.0 && *c > 0.0 && *a <= 600.0 && *b <= 600.0 && *c <= 240.0 => Some([*a, *b, *c]),
        _ => None,
    }
}

/// The pages of one design read together: each kind and pour once (the page that draws the
/// most of it), the schedules and sections from any page.
fn combine(reads: Vec<PageRead>) -> FoundationDesign {
    let mut out = FoundationDesign::default();
    let mut by_key: BTreeMap<(String, String), DesignPage> = BTreeMap::new();
    let content = |p: &DesignPage| p.tendons.len() + p.footings.len() + p.ribs.len();
    for rd in reads {
        out.notes.extend(rd.notes);
        for s in rd.schedules {
            if !out.footing_types.iter().any(|f| f.marks == s.marks && f.schedule == s.schedule && f.size_in == s.size_in) {
                out.footing_types.push(s);
            }
        }
        if let Some((v, src)) = rd.slab
            && out.slab_in == 0.0
        {
            out.slab_in = v;
            out.slab_source = src;
        }
        if let Some((w, dd, src)) = rd.rib
            && out.rib_width_in == 0.0
        {
            out.rib_width_in = w;
            out.rib_depth_in = dd;
            out.rib_source = src;
        }
        let p = rd.page;
        if content(&p) == 0 {
            continue;
        }
        let key = (p.kind.clone(), p.pour.clone());
        match by_key.get(&key) {
            Some(old) if content(old) >= content(&p) => {
                out.notes.push(format!("{}: the same {} as {} (kept the first)", p.source, p.kind.replace('_', " "), old.source))
            }
            Some(old) => {
                out.notes.push(format!("{}: the same {} as {} (kept this one: it draws more)", p.source, p.kind.replace('_', " "), old.source));
                by_key.insert(key, p);
            }
            None => {
                by_key.insert(key, p);
            }
        }
    }
    out.pages = by_key.into_values().take(MAX_DESIGN_PAGES).collect();
    out.notes.truncate(200);
    out
}

// ─── The command ────────────────────────────────────────────────────────────

/// Whether a file's name, or the folders it is in (two up), name a slab, PT or foundation design.
fn named_for_design(path: &std::path::Path) -> bool {
    let tail: String = path.components().rev().take(3).map(|c| c.as_os_str().to_string_lossy().to_ascii_uppercase()).collect::<Vec<_>>().join(" ");
    let words: String = tail.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { ' ' }).collect();
    rules().file_words.iter().any(|w| has_word(&words, w))
}

/// The PDFs below `dir` (a few folders deep: a project's export by package and revision) named
/// for the design.
fn walk(dir: &std::path::Path, depth: usize, out: &mut Vec<String>, seen: &mut usize) {
    if depth > 5 || out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        *seen += 1;
        if *seen > MAX_WALK || out.len() >= MAX_FILES {
            return;
        }
        if p.is_dir() {
            walk(&p, depth + 1, out, seen);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) && named_for_design(&p) {
            out.push(p.to_string_lossy().to_string());
        }
    }
}

/// The files of `paths` that may hold the design: those given by name (PDF or a DXF/DWG page),
/// and the PDFs in the folders given that are named (or in folders named) for a slab, PT or
/// foundation design.
fn design_files(paths: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = 0usize;
    for p in paths {
        let path = std::path::Path::new(p.trim());
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if path.is_dir() {
            walk(path, 0, &mut out, &mut seen);
        } else if path.is_file() && matches!(ext.as_str(), "pdf" | "dxf" | "dwg") && !out.iter().any(|x| x == p.trim()) {
            out.push(p.trim().to_string());
        }
    }
    out.truncate(MAX_FILES);
    out
}

/// Read the design pages of `files`: each page read, its source, and what couldn't be read.
pub(crate) fn read_files(files: &[String]) -> (FoundationDesign, Vec<Value>, Vec<Value>) {
    let mut reads: Vec<PageRead> = Vec::new();
    let (mut pages_read, mut unread) = (Vec::new(), Vec::new());
    for f in files {
        let name = std::path::Path::new(f).file_stem().map_or_else(|| f.clone(), |s| s.to_string_lossy().chars().take(60).collect::<String>());
        let Ok(bytes) = crate::readfile::read(f) else {
            unread.push(json!({"file": f, "error": "could not be read"}));
            continue;
        };
        if f.to_ascii_lowercase().ends_with(".pdf") {
            let Some(read_pdf) = super::file::io().and_then(|h| h.read_pdf) else {
                unread.push(json!({"file": f, "error": "no PDF reader"}));
                continue;
            };
            let opts = |n: usize| json!({"page": n, "scale": 1, "layout": false, "images": false, "text": true, "markups": false});
            let (mut n, mut pages) = (1usize, 1usize);
            while n <= pages.min(MAX_PAGES) {
                match read_pdf(&bytes, &opts(n)) {
                    Ok((page, rep)) => {
                        if n == 1 {
                            pages = rep.get("pages").and_then(Value::as_u64).map_or(1, |p| usize::try_from(p).unwrap_or(1));
                        }
                        let source = format!("{name} p.{n}");
                        if let Some(rd) = read_page(&page, &source) {
                            pages_read.push(json!({"page": source, key::KIND: rd.page.kind, "pour": rd.page.pour, "tendons": rd.page.tendons.len(), "footings": rd.page.footings.len(), "ribs": rd.page.ribs.len(), "schedule_rows": rd.schedules.len()}));
                            reads.push(rd);
                        }
                    }
                    Err(e) => {
                        unread.push(json!({"file": f, "page": n, "error": e.chars().take(200).collect::<String>()}));
                        if n == 1 {
                            break;
                        }
                    }
                }
                n += 1;
            }
        } else {
            match cadaddy_io::read(&bytes, f) {
                Ok(page) => {
                    if let Some(rd) = read_page(&page, &name) {
                        pages_read.push(json!({"page": name, key::KIND: rd.page.kind, "pour": rd.page.pour, "tendons": rd.page.tendons.len(), "footings": rd.page.footings.len(), "ribs": rd.page.ribs.len(), "schedule_rows": rd.schedules.len()}));
                        reads.push(rd);
                    }
                }
                Err(e) => unread.push(json!({"file": f, "error": e.to_string().chars().take(200).collect::<String>()})),
            }
        }
    }
    (combine(reads), pages_read, unread)
}

fn run_read(s: &mut Session, p: &Value) -> Result<Value> {
    let paths: Vec<String> = match p.get("files") {
        Some(Value::String(x)) => vec![x.clone()],
        Some(Value::Array(a)) => {
            if a.iter().any(|v| !v.is_string()) {
                return Err(bad(CMD, "`files` must be a path or a list of paths"));
            }
            a.iter().filter_map(Value::as_str).map(str::to_string).take(400).collect()
        }
        None | Some(Value::Null) => return Err(bad(CMD, "give `files`: the slab / foundation design pages, or a folder of submittals")),
        Some(_) => return Err(bad(CMD, "`files` must be a path or a list of paths")),
    };
    let apply = super::bool_param(CMD, p, "apply")?.unwrap_or(true);
    let files = design_files(&paths);
    let (design, pages, unread) = read_files(&files);
    let found = !design.pages.is_empty();
    let mut applied = false;
    if apply && let Ok(Some(mut sp)) = super::bspec::stored(s.doc()?) {
        // A read that finds nothing keeps an earlier design (the files may just not be given).
        if found {
            sp.concrete.design = Some(design.clone());
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            applied = true;
        }
    }
    let summary: Vec<Value> = design
        .pages
        .iter()
        .map(|pg| {
            json!({"source": pg.source, key::KIND: pg.kind, "pour": pg.pour, "tendons": pg.tendons.len(), "listed_tendons": pg.listed_tendons,
                   "footings": pg.footings.len(), "ribs": pg.ribs.len(), "pour_labels": pg.pour_labels.iter().map(|l| l.mark.clone()).collect::<Vec<_>>(),
                   "joints": pg.joints.len()})
        })
        .collect();
    Ok(json!({
        "files": files, "pages_read": pages, "unread": unread, "design_pages": summary,
        "footing_types": design.footing_types.iter().map(|f| json!({"marks": f.marks, "qty": f.qty, "size_in": f.size_in, "pour": f.pour, "schedule": f.schedule})).collect::<Vec<_>>(),
        "slab_in": design.slab_in, "rib_in": [design.rib_width_in, design.rib_depth_in], "notes": design.notes, "applied": applied,
        "note": if found { Value::Null } else { json!("no slab or foundation design page was read") },
    }))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(CMD, "Read Slab and Foundation Design", run_read).params(
        "{files: path or [path] (the delegated slab / foundation design: PT tendon layouts, forming plan, footing schedules; PDFs or DXF pages, or folders of submittals: the files named for a slab, PT or foundation design), apply?: bool (default true: store it in the building spec's concrete.design, which model.build builds the pours, tendons, ribs and footings from)} → {files, pages_read, design_pages: [{source, kind, pour, tendons, listed_tendons, footings, ribs, pour_labels, joints}], footing_types, slab_in, rib_in, notes, applied}",
    )]
}

// ─── Placement ──────────────────────────────────────────────────────────────

/// A page put onto the floor: a quarter turn `k`, a scale, the page point it turns about and
/// where that lands.
#[derive(Clone, Copy, Debug)]
struct Fit {
    k: u8,
    s: f64,
    c: P,
    t: P,
}

impl Fit {
    fn apply(&self, p: P) -> P {
        let q = sub(p, self.c);
        let r = match self.k % 4 {
            0 => q,
            1 => [-q[1], q[0]],
            2 => [-q[0], -q[1]],
            _ => [q[1], -q[0]],
        };
        add(self.t, mul(r, self.s))
    }
    fn boxed(&self, b: [f64; 4]) -> [f64; 4] {
        let pts = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]].map(|p| self.apply(p));
        bbox(pts).unwrap_or(b)
    }
}

/// A pour placed on the floor: its part of the floor and its tendons (model units).
#[derive(Clone, Debug, Default)]
pub(crate) struct PlacedPour {
    pub name: String,
    pub polys: Vec<Vec<Vec2>>,
    pub tendons: Vec<PlacedTendon>,
    /// The strand list's count for the pour (0: none), and the page.
    pub listed: u32,
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PlacedTendon {
    pub number: u32,
    /// Laid along a neighbour's line: its own wasn't found.
    pub derived: bool,
    pub mark: String,
    pub kind: String,
    pub path: Vec<Vec2>,
}

/// The design put onto the lowest floor.
#[derive(Clone, Debug, Default)]
pub(crate) struct Placed {
    pub pours: Vec<PlacedPour>,
    /// Ribs and footings as concrete elements of the level.
    pub elements: Vec<ConcreteElement>,
    pub slab_in: f64,
    pub slab_source: String,
    pub notes: Vec<String>,
    pub report: Value,
}

fn in_polys(polys: &[Vec<Vec2>], p: P, tol: f64) -> bool {
    let q = Vec2::new(p[0], p[1]);
    polys.iter().any(|poly| cadaddy_geom::point_in_polygon(poly, q))
        || polys.iter().any(|poly| {
            poly.iter().zip(poly.iter().cycle().skip(1)).take(poly.len()).any(|(a, b)| {
                let (a, b) = ([a.x, a.y], [b.x, b.y]);
                let l = dist(a, b);
                if l <= 1e-12 {
                    return dist(a, p) <= tol;
                }
                let d = mul(sub(b, a), 1.0 / l);
                let t = dot(sub(p, a), d).clamp(0.0, l);
                dist(add(a, mul(d, t)), p) <= tol
            })
        })
}

/// Points a page draws in its plan: what a fit must put inside the floor.
fn samples(p: &DesignPage) -> Vec<P> {
    let mut v: Vec<P> = Vec::new();
    for t in p.tendons.iter().take(2_000) {
        if let [a, b] = t.path.as_slice() {
            for f in [0.05, 0.5, 0.95] {
                v.push(add(*a, mul(sub(*b, *a), f)));
            }
        }
    }
    for rb in p.ribs.iter().take(2_000) {
        if let [a, b] = rb.path.as_slice() {
            v.push(mid(*a, *b));
        }
    }
    v.extend(p.footings.iter().take(2_000).map(|f| f.at));
    v
}

fn inside_share(fit: &Fit, pts: &[P], polys: &[Vec<Vec2>], tol: f64) -> f64 {
    if pts.is_empty() {
        return 0.0;
    }
    pts.iter().filter(|p| in_polys(polys, fit.apply(**p), tol)).count() as f64 / pts.len() as f64
}

fn box_area(b: [f64; 4]) -> f64 {
    (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0)
}

fn box_meet(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

/// The lowest level's built floor: its level, element, top polygons and their height.
pub(crate) fn lowest_floor(d: &Drawing, sp: &BuildingSpec) -> Option<(String, Handle, Vec<Vec<Vec2>>, f64)> {
    let mut levels: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().filter(|l| l.sheet.is_none()).collect();
    levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    let lowest = levels.first()?.name.clone();
    let mut polys: Vec<Vec<Vec2>> = Vec::new();
    let mut top = f64::NEG_INFINITY;
    let mut host = None;
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("floor")).take(MAX_MODEL) {
        if !super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(&lowest)) {
            continue;
        }
        let EntityKind::Mesh(m) = &e.kind else { continue };
        if let Some((p, z)) = super::tradeatoms::floor_top(m) {
            polys.extend(p);
            top = top.max(z);
            host.get_or_insert(e.handle);
        }
    }
    Some((lowest, host?, polys, top)).filter(|x| !x.2.is_empty() && x.3.is_finite())
}

/// Fit a whole slab's page to the floor's extent: the quarter turn whose plan has the floor's
/// proportions and puts the most of what it draws inside the floor; its share inside.
fn fit_whole(p: &DesignPage, polys: &[Vec<Vec2>], floor: [f64; 4], tol: f64) -> std::result::Result<(Fit, f64), String> {
    let r = rules();
    let (fw, fh) = (floor[2] - floor[0], floor[3] - floor[1]);
    let (w, h) = (p.plan[2] - p.plan[0], p.plan[3] - p.plan[1]);
    let pts = samples(p);
    let c = mid([p.plan[0], p.plan[1]], [p.plan[2], p.plan[3]]);
    let floor_area = box_area(floor).max(1e-12);
    let mut best: Option<(f64, f64, Fit)> = None;
    for k in 0..4u8 {
        let (w2, h2) = if k % 2 == 1 { (h, w) } else { (w, h) };
        let (sx, sy) = (fw / w2.max(1e-12), fh / h2.max(1e-12));
        if !(sx.is_finite() && sy.is_finite() && sx > 0.0 && sy > 0.0) {
            continue;
        }
        // The floor may hold more than the slab (a canopy, a bump-out): the page fits it by one
        // side, the other no longer than the floor's; then slid along that other side.
        let scales = if (sx / sy - 1.0).abs() <= r.fit.same_scale_tolerance { vec![(sx + sy) / 2.0] } else { vec![sx.min(sy)] };
        for s in scales {
            let (pw, ph) = (w2 * s, h2 * s);
            let slide = |lo: f64, span: f64, size: f64| -> Vec<f64> {
                let room = (span - size).max(0.0);
                let mut v = vec![lo + span / 2.0];
                if room > 1e-9 {
                    v.extend((0..=SLIDE_STEPS).map(|i| lo + size / 2.0 + room * f64::from(i) / f64::from(SLIDE_STEPS)));
                }
                v
            };
            for tx in slide(floor[0], fw, pw) {
                for ty in slide(floor[1], fh, ph) {
                    let fit = Fit { k, s, c, t: [tx, ty] };
                    let inside = inside_share(&fit, &pts, polys, tol);
                    let covered = box_area(box_meet(fit.boxed(p.plan), floor)) / floor_area;
                    let score = inside + 0.3 * covered;
                    if best.as_ref().is_none_or(|(b, _, _)| score > *b + 1e-9) {
                        best = Some((score, inside, fit));
                    }
                }
            }
        }
    }
    match best {
        Some((_, inside, fit)) if inside >= r.fit.min_inside => Ok((fit, inside)),
        Some((_, inside, _)) => {
            Err(format!("the plan doesn't fit the lowest floor ({:.0}% of what it draws falls inside at its best turn)", inside * 100.0))
        }
        None => Err("the plan has no extent".into()),
    }
}

/// The pours a whole slab's page marks, in model units: its slab (`slab`, the page's plan put
/// onto the floor) split at the joint it draws between two pour labels, else midway between
/// them; one label, or none, is one pour.
fn split_pours(wp: &DesignPage, wf: &Fit, slab: [f64; 4]) -> Vec<(String, [f64; 4], &'static str)> {
    let labels: Vec<(String, P)> = wp.pour_labels.iter().map(|l| (l.mark.clone(), wf.apply(l.at))).collect();
    let [l0, l1] = labels.as_slice() else { return Vec::new() };
    let along_x = (l1.1[0] - l0.1[0]).abs() >= (l1.1[1] - l0.1[1]).abs();
    let ax = usize::from(!along_x);
    let joint = wp.joints.first().map(|j| (wf.apply(j[0]), wf.apply(j[1])));
    let (cut, how) = match joint {
        Some((a, b)) => ((a[ax] + b[ax]) / 2.0, "the joint the plan draws"),
        None => ((l0.1[ax] + l1.1[ax]) / 2.0, "midway between the pour labels (no joint line found: derived)"),
    };
    let mut ordered = [l0.clone(), l1.clone()];
    ordered.sort_by(|a, b| a.1[ax].total_cmp(&b.1[ax]));
    ordered
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            let mut region = slab;
            if i == 0 {
                region[ax + 2] = cut;
            } else {
                region[ax] = cut;
            }
            (name.clone(), region, how)
        })
        .collect()
}

/// Put the stored design onto the lowest level's built floor (`polys`, model units at `upf` per
/// foot). None: no design stored, or no page fits.
pub(crate) fn place(design: &FoundationDesign, level: &str, polys: &[Vec<Vec2>], upf: f64) -> Option<Placed> {
    let r = rules();
    if design.pages.is_empty() || polys.is_empty() || !(upf > 0.0 && upf.is_finite()) {
        return None;
    }
    let floor = bbox(polys.iter().flatten().map(|p| [p.x, p.y]))?;
    let (fw, fh) = (floor[2] - floor[0], floor[3] - floor[1]);
    if !(fw > 0.0 && fh > 0.0) {
        return None;
    }
    let tol = r.fit.inside_tolerance_ft * upf;
    let mut notes: Vec<String> = Vec::new();
    let mut report: Vec<Value> = Vec::new();
    // The pages of the whole slab (no pour of their own): each fitted to the floor's extent. The
    // first (a forming / foundation plan before a whole-slab tendon layout) gives the ribs,
    // footings and pour labels.
    let mut wholes: Vec<(&DesignPage, Fit)> = Vec::new();
    for p in design.pages.iter().filter(|p| p.pour.is_empty() && box_area(p.plan) > 0.0) {
        match fit_whole(p, polys, floor, tol) {
            Ok((fit, score)) => {
                report.push(json!({"page": p.source, "fit": "the floor's extent", "quarter_turns": fit.k, "units_per_page_unit": fit.s, "inside": (score * 100.0).round() / 100.0}));
                wholes.push((p, fit));
            }
            Err(why) => notes.push(format!("{}: {why}: not built from", p.source)),
        }
    }
    let whole = wholes.first().map(|w| w.0);
    let whole_fit = wholes.first().map(|w| w.1);
    // The pours the whole slab's page marks: its slab split at its joint (else midway between the
    // pour labels), in model units.
    let slab_pours: Vec<(String, [f64; 4], &'static str)> = match (whole, whole_fit) {
        (Some(wp), Some(wf)) => split_pours(wp, &wf, wf.boxed(wp.plan)),
        _ => Vec::new(),
    };
    // Each pour's page: onto its pour of the whole slab's page; else into the corner of the floor
    // its tendons fall inside.
    let mut pour_pages: Vec<&DesignPage> = design.pages.iter().filter(|p| !p.pour.is_empty() && box_area(p.plan) > 0.0).collect();
    pour_pages.sort_by(|a, b| (a.pour.len(), &a.pour).cmp(&(b.pour.len(), &b.pour)));
    let mut placed: Vec<(String, [f64; 4], Fit, &DesignPage)> = Vec::new();
    for p in pour_pages {
        let (w, h) = (p.plan[2] - p.plan[0], p.plan[3] - p.plan[1]);
        let pts = samples(p);
        let label = whole.zip(whole_fit).and_then(|(wp, wf)| wp.pour_labels.iter().find(|l| l.mark == p.pour).map(|l| wf.apply(l.at)));
        let mut best: Option<(f64, f64, Fit, [f64; 4])> = None;
        let c = mid([p.plan[0], p.plan[1]], [p.plan[2], p.plan[3]]);
        if let Some((_, rb, _)) = slab_pours.iter().find(|x| x.0 == p.pour) {
            let (rw, rh) = (rb[2] - rb[0], rb[3] - rb[1]);
            for k in 0..4u8 {
                let (w2, h2) = if k % 2 == 1 { (h, w) } else { (w, h) };
                let (sx, sy) = (rw / w2.max(1e-12), rh / h2.max(1e-12));
                if !(sx.is_finite() && sy.is_finite()) || (sx / sy - 1.0).abs() > r.fit.aspect_tolerance {
                    continue;
                }
                let fit = Fit { k, s: (sx + sy) / 2.0, c, t: mid([rb[0], rb[1]], [rb[2], rb[3]]) };
                let inside = inside_share(&fit, &pts, polys, tol);
                if best.as_ref().is_none_or(|(b, _, _, _)| inside > *b + 1e-9) {
                    best = Some((inside, inside, fit, fit.boxed(p.plan)));
                }
            }
            if let Some((_, inside, fit, bx)) = best.filter(|b| b.1 >= r.fit.min_inside) {
                report.push(json!({"page": p.source, "pour": p.pour, "fit": "its pour on the forming plan", "quarter_turns": fit.k, "units_per_page_unit": fit.s, "inside": (inside * 100.0).round() / 100.0}));
                placed.push((p.pour.clone(), bx, fit, p));
                continue;
            }
            best = None;
            // A layout that doesn't run its pour's whole length: at the scale its sibling
            // layout (the same print) took, slid within its pour.
            let sibling = placed.iter().find(|x| x.3.scale_in_per_ft > 0.0 && (x.3.scale_in_per_ft - p.scale_in_per_ft).abs() < 1e-9).map(|x| x.2.s);
            if let Some(s) = sibling {
                for k in 0..4u8 {
                    let (w2, h2) = if k % 2 == 1 { (h, w) } else { (w, h) };
                    let (pw, ph) = (w2 * s, h2 * s);
                    if pw > rw * (1.0 + r.fit.aspect_tolerance) || ph > rh * (1.0 + r.fit.aspect_tolerance) {
                        continue;
                    }
                    let steps = |lo: f64, span: f64, size: f64| -> Vec<f64> {
                        let room = (span - size).max(0.0);
                        (0..=SLIDE_STEPS).map(|i| lo + size / 2.0 + room * f64::from(i) / f64::from(SLIDE_STEPS)).collect()
                    };
                    for tx in steps(rb[0], rw, pw) {
                        for ty in steps(rb[1], rh, ph) {
                            let fit = Fit { k, s, c, t: [tx, ty] };
                            let inside = inside_share(&fit, &pts, polys, tol);
                            if best.as_ref().is_none_or(|(b, _, _, _)| inside > *b + 1e-9) {
                                best = Some((inside, inside, fit, fit.boxed(p.plan)));
                            }
                        }
                    }
                }
                if let Some((_, inside, fit, bx)) = best.filter(|b| b.1 >= r.fit.min_inside) {
                    report.push(json!({"page": p.source, "pour": p.pour, "fit": "within its pour on the forming plan, at its sibling layout's scale", "quarter_turns": fit.k, "units_per_page_unit": fit.s, "inside": (inside * 100.0).round() / 100.0}));
                    placed.push((p.pour.clone(), bx, fit, p));
                    continue;
                }
                best = None;
            }
        }
        for k in 0..4u8 {
            let (w2, h2) = if k % 2 == 1 { (h, w) } else { (w, h) };
            let mut scales: Vec<f64> = Vec::new();
            if let (Some(wf), Some(wp)) = (whole_fit, whole) {
                let ratio = if wp.scale_in_per_ft > 0.0 && p.scale_in_per_ft > 0.0 { wp.scale_in_per_ft / p.scale_in_per_ft } else { 1.0 };
                scales.push(wf.s * ratio);
            }
            scales.push(fw / w2.max(1e-12));
            scales.push(fh / h2.max(1e-12));
            for s in scales {
                let (pw, ph) = (w2 * s, h2 * s);
                if !(s.is_finite() && s > 0.0) || pw > fw * (1.0 + r.fit.size_tolerance) || ph > fh * (1.0 + r.fit.size_tolerance) {
                    continue;
                }
                for (cx, cy) in [
                    (floor[0] + pw / 2.0, floor[1] + ph / 2.0),
                    (floor[2] - pw / 2.0, floor[1] + ph / 2.0),
                    (floor[2] - pw / 2.0, floor[3] - ph / 2.0),
                    (floor[0] + pw / 2.0, floor[3] - ph / 2.0),
                ] {
                    let fit = Fit { k, s, c: mid([p.plan[0], p.plan[1]], [p.plan[2], p.plan[3]]), t: [cx, cy] };
                    let bx = fit.boxed(p.plan);
                    let inside = inside_share(&fit, &pts, polys, tol);
                    let overlap: f64 = placed.iter().map(|(_, b, _, _)| box_area(box_meet(*b, bx))).sum::<f64>() / box_area(bx).max(1e-12);
                    let labelled = label.is_some_and(|l| l[0] >= bx[0] && l[0] <= bx[2] && l[1] >= bx[1] && l[1] <= bx[3]);
                    // A pour runs across the slab: its layout spans the floor's width or length.
                    let tol_span = r.fit.size_tolerance;
                    let spans = (bx[2] - bx[0]) >= fw * (1.0 - tol_span) || (bx[3] - bx[1]) >= fh * (1.0 - tol_span);
                    let score = inside - 0.5 * overlap + if labelled { 0.25 } else { 0.0 } + if spans { 0.1 } else { 0.0 };
                    if best.as_ref().is_none_or(|(b, _, _, _)| score > *b + 1e-9) {
                        best = Some((score, inside, fit, bx));
                    }
                }
            }
        }
        match best {
            Some((_, inside, fit, bx)) if inside >= r.fit.min_inside => {
                report.push(json!({"page": p.source, "pour": p.pour, "fit": "a corner of the floor", "quarter_turns": fit.k, "units_per_page_unit": fit.s, "inside": (inside * 100.0).round() / 100.0}));
                placed.push((p.pour.clone(), bx, fit, p));
            }
            _ => notes.push(format!("{}: pour {}'s layout fits no corner of the lowest floor: its tendons are not built from it", p.source, p.pour)),
        }
    }
    // The pours share the floor: as the whole slab's page splits them (at its joint); else two or
    // more placed layouts cut between neighbours along the axis they are strung on; else one.
    let mut regions: Vec<(String, [f64; 4])> = Vec::new();
    let all = [floor[0] - upf, floor[1] - upf, floor[2] + upf, floor[3] + upf];
    if slab_pours.len() >= 2 {
        // Out to the floor's edges past the slab's (the floor may reach past the slab).
        for (name, b, _) in &slab_pours {
            let mut region = *b;
            for i in 0..2 {
                if (b[i] - slab_pours.iter().map(|x| x.1[i]).fold(f64::INFINITY, f64::min)).abs() < 1e-9 {
                    region[i] = all[i];
                }
                if (b[i + 2] - slab_pours.iter().map(|x| x.1[i + 2]).fold(f64::NEG_INFINITY, f64::max)).abs() < 1e-9 {
                    region[i + 2] = all[i + 2];
                }
            }
            regions.push((name.clone(), region));
        }
        report.push(json!({"pours": "split", "at": slab_pours.first().map_or("", |x| x.2)}));
    } else if placed.len() >= 2 {
        let xs: Vec<f64> = placed.iter().map(|x| (x.1[0] + x.1[2]) / 2.0).collect();
        let ys: Vec<f64> = placed.iter().map(|x| (x.1[1] + x.1[3]) / 2.0).collect();
        let spread = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max) - v.iter().copied().fold(f64::INFINITY, f64::min);
        let along_x = spread(&xs) >= spread(&ys);
        let mut order: Vec<(String, [f64; 4])> = placed.iter().map(|x| (x.0.clone(), x.1)).collect();
        order.sort_by(|a, b| if along_x { (a.1[0] + a.1[2]).total_cmp(&(b.1[0] + b.1[2])) } else { (a.1[1] + a.1[3]).total_cmp(&(b.1[1] + b.1[3])) });
        let (a0, a1) = if along_x { (0, 2) } else { (1, 3) };
        let mut cut = all[a0];
        for (i, (name, bx)) in order.iter().enumerate() {
            let next = order.get(i + 1).map_or(all[a1], |n| (bx[a1] + n.1[a0]) / 2.0);
            let mut region = all;
            region[a0] = cut;
            region[a1] = next;
            regions.push((name.clone(), region));
            cut = next;
        }
        report.push(json!({"pours": "split", "at": "midway between the pours' layouts"}));
    } else if let Some((name, _, _, _)) = placed.first() {
        regions.push((name.clone(), all));
    } else if let Some(wp) = whole {
        let name = wp.pour_labels.first().map_or_else(|| "1".to_string(), |l| l.mark.clone());
        regions.push((name, all));
    }
    if regions.is_empty() {
        notes.push("no page of the design fits the lowest floor: the slab is laid out by the rule".into());
        return Some(Placed { notes, report: json!(report), ..Placed::default() });
    }
    let region_of = |p: P| regions.iter().find(|(_, b)| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3]).map(|(n, _)| n.clone());
    let v2 = |p: P| Vec2::new(p[0], p[1]);
    let mut pours: Vec<PlacedPour> = regions
        .iter()
        .map(|(name, b)| PlacedPour {
            name: name.clone(),
            polys: polys
                .iter()
                .map(|poly| super::tradeatoms::clip_box(poly, Vec2::new(b[0], b[1]), Vec2::new(b[2], b[3])))
                .filter(|p| p.len() >= 3 && cadaddy_geom::shoelace(p).abs() > 1e-9)
                .collect(),
            ..PlacedPour::default()
        })
        .collect();
    let to_tendon = |t: &DesignTendon, fit: &Fit| PlacedTendon {
        number: t.number,
        derived: t.derived,
        mark: t.mark.clone(),
        kind: t.kind.clone(),
        path: t.path.iter().map(|p| v2(fit.apply(*p))).collect(),
    };
    for (name, _, fit, page) in &placed {
        if let Some(pp) = pours.iter_mut().find(|x| &x.name == name) {
            pp.tendons = page.tendons.iter().take(MAX_ELEMENTS).map(|t| to_tendon(t, fit)).collect();
            pp.listed = page.listed_tendons;
            pp.source = page.source.clone();
        }
    }
    // Tendons drawn on a whole slab's page (no pour pages): each to the pour it lies in.
    for (wp, wf) in wholes.iter().filter(|_| placed.is_empty()) {
        for t in wp.tendons.iter().take(MAX_ELEMENTS) {
            let pt = to_tendon(t, wf);
            let m = match pt.path.as_slice() {
                [a, b] => [(a.x + b.x) / 2.0, (a.y + b.y) / 2.0],
                _ => [floor[0], floor[1]],
            };
            let at = region_of(m).and_then(|n| pours.iter().position(|x| x.name == n)).unwrap_or(0);
            if let Some(pp) = pours.get_mut(at) {
                pp.tendons.push(pt);
                pp.source = wp.source.clone();
            }
        }
    }
    // Ribs and footings off the whole slab's page.
    let mut elements: Vec<ConcreteElement> = Vec::new();
    if let (Some(wp), Some(wf)) = (whole, whole_fit) {
        let (rw, rd, rsrc) = if design.rib_width_in > 0.0 {
            (design.rib_width_in, design.rib_depth_in, design.rib_source.clone())
        } else {
            (r.rib_default.width_in, r.rib_default.depth_in, r.rib_default.basis.clone())
        };
        for (i, rb) in wp.ribs.iter().take(MAX_ELEMENTS).enumerate() {
            let path: Vec<[f64; 2]> = rb.path.iter().map(|p| wf.apply(*p)).collect();
            let Some(b) = bbox(path.iter().copied()) else { continue };
            let m = match path.as_slice() {
                [a, c] => mid(*a, *c),
                _ => [b[0], b[1]],
            };
            elements.push(ConcreteElement {
                id: format!("PT-RIB-{}", i + 1),
                kind: "grade_beam".into(),
                level: level.to_string(),
                min: [b[0], b[1]],
                max: [b[2], b[3]],
                path,
                width_in: rw,
                depth_in: rd,
                earth_formed: true,
                owner: "concrete".into(),
                source: format!("{} ({}; section: {rsrc})", wp.source, r.basis.ribs).chars().take(240).collect(),
                pour: region_of(m).unwrap_or_default(),
                ..ConcreteElement::default()
            });
        }
        let mut by_mark: BTreeMap<String, usize> = BTreeMap::new();
        for f in wp.footings.iter().take(MAX_ELEMENTS) {
            let Some(ty) = design.footing_types.iter().find(|t| t.marks.iter().any(|m| m == &f.mark)) else { continue };
            let c = wf.apply(f.at);
            let (hw, hl) = (ty.size_in[0] / 24.0 * upf, ty.size_in[1] / 24.0 * upf);
            let n = by_mark.entry(ty.marks.join("/")).or_default();
            *n += 1;
            elements.push(ConcreteElement {
                id: format!("PT-FTG-{}-{}", f.mark, n),
                kind: "footing".into(),
                level: level.to_string(),
                min: [c[0] - hw, c[1] - hl],
                max: [c[0] + hw, c[1] + hl],
                depth_in: ty.size_in[2],
                earth_formed: true,
                owner: "concrete".into(),
                source: format!(
                    "{} mark {} ({}: {}){}",
                    wp.source,
                    f.mark,
                    ty.schedule,
                    r.basis.footings,
                    if f.on_symbol { "" } else { "; at its mark: no footing square found by it" }
                )
                .chars()
                .take(240)
                .collect(),
                pour: region_of(c).unwrap_or_default(),
                ..ConcreteElement::default()
            });
        }
        // The schedules' quantities against the marks the plan prints.
        // A mark may be scheduled once per pour: its quantities together.
        let mut by_marks: BTreeMap<String, (u32, Vec<String>)> = BTreeMap::new();
        for ty in &design.footing_types {
            let e = by_marks.entry(ty.marks.join("/")).or_default();
            e.0 = e.0.saturating_add(ty.qty);
            e.1.push(ty.schedule.clone());
        }
        let mut differ: Vec<String> = Vec::new();
        for (marks, (qty, schedules)) in &by_marks {
            let list: Vec<&str> = marks.split('/').collect();
            let on_plan = wp.footings.iter().filter(|f| list.contains(&f.mark.as_str())).count();
            if *qty > 0 && on_plan != *qty as usize && differ.len() < 40 {
                differ.push(format!("{marks} ({}): scheduled {qty}, on the plan {on_plan}", schedules.join(", ")));
            }
        }
        report.push(json!({"footing_marks": by_marks.iter().map(|(m, (q, _))| {
            let list: Vec<&str> = m.split('/').collect();
            json!({"marks": m, "scheduled": q, "on_plan": wp.footings.iter().filter(|f| list.contains(&f.mark.as_str())).count()})
        }).collect::<Vec<_>>()}));
        if !differ.is_empty() {
            notes.push(format!("footing schedules and the plan's marks differ (built as the plan marks them): {}", differ.join("; ")));
        }
    }
    elements.truncate(MAX_ELEMENTS);
    for pp in &pours {
        let drawn = pp.tendons.iter().filter(|t| t.path.len() >= 2).count();
        if pp.listed > 0 && pp.listed as usize != pp.tendons.len() {
            notes.push(format!("pour {}: its strand list gives {} tendons, its layout draws {}", pp.name, pp.listed, pp.tendons.len()));
        }
        report.push(json!({"pour": pp.name, "tendons": pp.tendons.len(), "drawn": drawn, "listed": pp.listed, "source": pp.source}));
    }
    let ribs = elements.iter().filter(|e| e.kind == "grade_beam").count();
    let footings = elements.iter().filter(|e| e.kind == "footing").count();
    report.push(json!({"ribs": ribs, "footings": footings}));
    pours.retain(|p| !p.polys.is_empty());
    Some(Placed { pours, elements, slab_in: design.slab_in, slab_source: design.slab_source.clone(), notes, report: json!(report) })
}

/// The design of `sp` put onto `d`'s lowest built floor, if there is one.
pub(crate) fn placed(d: &Drawing, sp: &BuildingSpec) -> Option<Placed> {
    let design = sp.concrete.design.as_ref()?;
    let (level, _, polys, _) = lowest_floor(d, sp)?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    place(design, &level, &polys, upf)
}

#[cfg(test)]
mod tests;
