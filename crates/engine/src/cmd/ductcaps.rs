//! Duct terminations at the outside (Q6918, `fix-duct-termination-at-wall-not-built`).
//!
//! An exhaust, dryer or outside-air duct that ends at an outside wall ends in the termination the
//! field sets on the wall's outside face: a wall cap with its backdraft damper, a dryer vent hood,
//! an intake hood. The plans draw the duct to the wall and at best name the product at its end (a
//! keynote `PROVIDE <maker> <model> WALL CAP WITH BACKDRAFT DAMPER`, a note `DRYER VENT HOOD, TYP
//! OF 8`) or in the fan schedule's discharge column; no plan draws the cap as an object. A build
//! that stops at what is drawn leaves every such duct open to the weather and out of the takeoff.
//!
//! - [`read_notes`] (each mechanical plan, as its ducts are read): a note at a duct's open end that
//!   names a termination ([`Rules`] `termination_words`) — a keynote whose marker (or its leader)
//!   is at the end, or a plan note whose text or leader is — gives that end its termination, the
//!   product as the note prints it (derived). A note saying `TYP` (`of n`) names the like ends of
//!   its plan too: the same system and size, pointing the same way, nearest it first.
//! - [`cap_ends`] (the build, once each storey's shell is known): every duct end at the outside
//!   face of its storey's shell (within `reach_ft`, pointing at it), joined to no other run, no
//!   equipment and no air device, gets its termination on the face, centred on the duct, and the
//!   duct is carried on through the wall to it. Its kind and product come from, in order: the note
//!   read at that end; the fan schedule row of the equipment the duct comes from (a column naming
//!   a cap, `DISCHARGE: WALL CAP`); else the usual one for what the duct carries (a dryer's vent
//!   hood, an exhaust's wall cap, an intake's hood: rule data `ductcaps.json`, each with its code
//!   basis), marked inferred. An end whose duct says nothing of what it carries is reported, not
//!   guessed. A TYP note's copy that lands at no outside face is dropped (the note named the ends
//!   at the wall).
//!
//! Every termination and through-wall piece carries what it is and why (`made`, `basis`), and
//! `by` [`MARK`], so a rebuild replaces them; each is a piece of equipment, so the takeoff lists it.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{BuildingSpec, DuctType, Made, MepEquipment, MepKind, MepRun, MepSystem};
use serde::Deserialize;
use serde_json::{Value, json};

const RULES: &str = include_str!("ductcaps.json");

/// What the terminations and pieces [`cap_ends`] lays carry (`by`, and the pieces' basis first):
/// a rebuild replaces them instead of adding them again.
pub(crate) const MARK: &str = "duct termination";
/// What a termination [`read_notes`] read off a plan carries (`by`).
pub(crate) const NOTE_MARK: &str = "duct end note";
/// Most runs, ends, notes, pieces and equipment looked at (hostile drawings and specs).
const MAX_RUNS: usize = 500_000;
const MAX_ENDS: usize = 200_000;
const MAX_NOTES: usize = 2_000;
const MAX_SEGS: usize = 400_000;
const MAX_EQUIPMENT: usize = 200_000;
/// Most lines below a note's first one read as its own (a note printed over several lines).
const NOTE_LINES: usize = 4;
/// Most runs followed back from an end to the equipment its duct comes from.
const MAX_CHAIN: usize = 64;
/// A piece through the wall shorter than this (feet) is none.
const MIN_PIECE_FT: f64 = 0.05;
/// Most like ends a TYP note with no count names.
const MAX_TYPICAL: usize = 200;
/// Two ends point the same way (a TYP note's like ends) within this cosine.
const SAME_WAY_COS: f64 = 0.98;
/// The size of a read termination's stand-in box before the build seats it, inches.
const NOTE_BOX_IN: f64 = 6.0;

/// One kind of termination: what it is, what it is for, its size beyond its duct and its basis.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Kind {
    pub kind: String,
    pub code: String,
    pub name: String,
    /// Words naming what a duct carries that this kind ends (in a note, a schedule row, a system).
    pub duty_words: Vec<String>,
    /// Equipment kinds whose duct this kind ends (`exhaust_fan`).
    pub duty_kinds: Vec<String>,
    /// Duct system types this kind ends (`exhaust`, `outside_air`).
    pub duty_types: Vec<String>,
    pub depth_in: f64,
    pub flange_in: f64,
    pub basis: String,
}

/// The rule data (`ductcaps.json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub kinds: Vec<Kind>,
    pub named_kind: String,
    pub named_basis: String,
    pub termination_words: Vec<String>,
    pub not_words: Vec<String>,
    pub typical_words: Vec<String>,
    pub typical_basis: String,
    pub terminated_kinds: Vec<String>,
    pub pass_kinds: Vec<String>,
    /// Duct system types whose end at the wall is no outlet (`supply`, `return`).
    pub no_termination_types: Vec<String>,
    pub reach_ft: f64,
    pub reach_basis: String,
    pub facing_cos: f64,
    pub joint_ft: f64,
    pub note_reach_ft: f64,
    pub leader_reach_ft: f64,
    pub equipment_reach_ft: f64,
    pub through_wall_basis: String,
    pub note_extend_ft: f64,
    pub note_extend_basis: String,
    /// The share of a fan type's ducts rising in a riser past which its stray one at a wall is
    /// left to the riser, not capped.
    pub riser_share: f64,
}

pub(crate) fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

impl Rules {
    fn kind(&self, k: &str) -> Option<&Kind> {
        self.kinds.iter().find(|x| x.kind == k)
    }

    /// Whether a note's text names a termination (its words, none of the `not_words`).
    pub(crate) fn names_termination(&self, text: &str) -> bool {
        let t = spaced(text);
        has_any(&t, &self.termination_words) && !has_any(&t, &self.not_words)
    }

    /// The kind whose duty a text names (a dryer's before an exhaust's: the rules' order).
    fn kind_by_words(&self, text: &str) -> Option<&Kind> {
        let t = spaced(text);
        self.kinds.iter().find(|k| has_any(&t, &k.duty_words))
    }
}

/// Text as whole words: upper case, anything not a letter or digit a space, padded with spaces.
pub(crate) fn spaced(s: &str) -> String {
    let w: Vec<String> = s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect();
    format!(" {} ", w.join(" "))
}

pub(crate) fn has_any(text_spaced: &str, phrases: &[String]) -> bool {
    phrases.iter().map(|p| spaced(p)).any(|p| !p.trim().is_empty() && text_spaced.contains(&p))
}

type P = [f64; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}
fn len(a: P) -> f64 {
    a[0].hypot(a[1])
}
fn dist(a: P, b: P) -> f64 {
    len(sub(a, b))
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn finite(p: P) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

/// Distance from `p` to the segment `a`–`b`.
fn seg_dist(p: P, a: P, b: P) -> f64 {
    let d = sub(b, a);
    let l2 = dot(d, d);
    let t = if l2 > 0.0 { (dot(sub(p, a), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, add(a, mul(d, t)))
}

fn units(upf: f64) -> f64 {
    if upf.is_finite() && upf > 0.0 { upf } else { 12.0 }
}

/// One open end of a duct run: the run (its index), which end, where, and the way it points.
#[derive(Clone, Copy, Debug)]
pub(crate) struct End {
    pub run: usize,
    pub first: bool,
    pub at: P,
    pub dir: P,
}

/// The pieces of runs by grid cell, to find what is near a point fast.
struct Grid {
    cell: f64,
    cells: BTreeMap<(i64, i64), Vec<(usize, P, P)>>,
}

impl Grid {
    fn key(&self, p: P) -> (i64, i64) {
        ((p[0] / self.cell).floor() as i64, (p[1] / self.cell).floor() as i64)
    }

    /// Every piece of `runs` (a riser: its point), indexed by the run's place in `runs`.
    fn of(runs: &[&MepRun], cell: f64) -> Grid {
        let mut g = Grid { cell: if cell.is_finite() && cell > 0.0 { cell } else { 1.0 }, cells: BTreeMap::new() };
        let mut n = 0usize;
        for (i, r) in runs.iter().enumerate() {
            let pieces: Vec<(P, P)> = if r.points.len() == 1 {
                r.points.first().map(|p| vec![(*p, *p)]).unwrap_or_default()
            } else {
                r.points.windows(2).filter_map(|w| if let [a, b] = w { Some((*a, *b)) } else { None }).collect()
            };
            for (a, b) in pieces {
                if !(finite(a) && finite(b)) {
                    continue;
                }
                n += 1;
                if n > MAX_SEGS {
                    return g;
                }
                let (k0, k1) = (g.key([a[0].min(b[0]), a[1].min(b[1])]), g.key([a[0].max(b[0]), a[1].max(b[1])]));
                // A piece spanning more cells than this is put in its ends' cells only.
                if (k1.0 - k0.0 + 1) * (k1.1 - k0.1 + 1) > 400 {
                    for k in [g.key(a), g.key(b)] {
                        g.cells.entry(k).or_default().push((i, a, b));
                    }
                    continue;
                }
                for x in k0.0..=k1.0 {
                    for y in k0.1..=k1.1 {
                        g.cells.entry((x, y)).or_default().push((i, a, b));
                    }
                }
            }
        }
        g
    }

    /// The runs with a piece within `r` of `p` (a run more than once).
    fn near(&self, p: P, r: f64) -> Vec<usize> {
        let (k0, k1) = (self.key([p[0] - r, p[1] - r]), self.key([p[0] + r, p[1] + r]));
        let mut out = Vec::new();
        if (k1.0 - k0.0 + 1) * (k1.1 - k0.1 + 1) > 400 {
            return out;
        }
        for x in k0.0..=k1.0 {
            for y in k0.1..=k1.1 {
                if let Some(v) = self.cells.get(&(x, y)) {
                    out.extend(v.iter().filter(|(_, a, b)| seg_dist(p, *a, *b) <= r).map(|(i, ..)| *i));
                }
            }
        }
        out
    }
}

/// The ends of `runs` (level ducts; risers have none) that no other of them is joined at
/// (within `joint` of any of its pieces, or half the duct's width).
pub(crate) fn open_ends(runs: &[&MepRun], joint: f64, upf: f64) -> Vec<End> {
    let grid = Grid::of(runs, (joint * 8.0).max(upf));
    let mut out = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        if r.top_ft.is_some() || r.points.len() < 2 {
            continue;
        }
        let half = r.size_in[0].max(0.0) / 24.0 * upf;
        let n = r.points.len();
        for (first, at, next) in [(true, r.points.first(), r.points.get(1)), (false, r.points.last(), n.checked_sub(2).and_then(|k| r.points.get(k)))]
        {
            let (Some(&at), Some(&next)) = (at, next) else { continue };
            let d = sub(at, next);
            let l = len(d);
            if !(finite(at) && l.is_finite() && l > 0.0) {
                continue;
            }
            if grid.near(at, joint.max(half)).into_iter().any(|j| j != i) {
                continue;
            }
            out.push(End { run: i, first, at, dir: mul(d, 1.0 / l) });
            if out.len() >= MAX_ENDS {
                return out;
            }
        }
    }
    out
}

/// One note on a plan naming a termination: its text (lines joined), where it points (its text's
/// middle or marker, and its leaders' far ends), and what names it (`keynote 3`, `note`).
#[derive(Clone, Debug)]
pub(crate) struct EndNote {
    pub text: String,
    pub points: Vec<P>,
    pub what: String,
}

/// The far ends of the straight pieces starting within `near` of the box `b`.
fn leader_ends(b: [f64; 4], near: f64, segs: &[(Vec2, Vec2)]) -> Vec<P> {
    let in_box = |p: Vec2| p.x >= b[0] - near && p.x <= b[2] + near && p.y >= b[1] - near && p.y <= b[3] + near;
    let mut out = Vec::new();
    for (a, c) in segs.iter().take(MAX_SEGS) {
        match (in_box(*a), in_box(*c)) {
            (true, false) => out.push([c.x, c.y]),
            (false, true) => out.push([a.x, a.y]),
            _ => {}
        }
        if out.len() >= 16 {
            break;
        }
    }
    out
}

/// A text's box (it anchors at its baseline's start; about 0.7 of its height a letter).
fn text_box(t: &TextItem) -> [f64; 4] {
    let h = if t.height.is_finite() && t.height > 0.0 { t.height } else { 1.0 };
    let w = 0.7 * h * t.value.chars().count().min(400) as f64;
    [t.at.x, t.at.y, t.at.x + w, t.at.y + h]
}

/// The notes of a plan's texts that name a termination: each keynote whose note does, at each of
/// its markers (`keyed`: number, its note's text, the marker's middle), and each plan note that
/// does (not in a keynote list's area), its lines below it joined.
pub(crate) fn end_notes(texts: &[TextItem], segs: &[(Vec2, Vec2)], keyed: &[(String, String, P)], list_areas: &[[f64; 4]]) -> Vec<EndNote> {
    let r = rules();
    notes_naming(texts, segs, keyed, list_areas, &|t| r.names_termination(t))
}

/// [`end_notes`] for the notes whose text `names` says (a riser's `UP THROUGH ROOF`: Q6875).
pub(crate) fn notes_naming(
    texts: &[TextItem],
    segs: &[(Vec2, Vec2)],
    keyed: &[(String, String, P)],
    list_areas: &[[f64; 4]],
    names: &dyn Fn(&str) -> bool,
) -> Vec<EndNote> {
    let mut out = Vec::new();
    for (number, text, at) in keyed.iter().take(MAX_NOTES) {
        if !names(text) || !finite(*at) {
            continue;
        }
        let h = texts
            .iter()
            .filter(|t| {
                t.value.trim() == number && (t.at.x - at[0]).abs() < 4.0 * t.height.max(1e-9) && (t.at.y - at[1]).abs() < 4.0 * t.height.max(1e-9)
            })
            .map(|t| t.height)
            .next()
            .unwrap_or(1.0);
        let b = [at[0] - h, at[1] - h, at[0] + h, at[1] + h];
        let mut points = vec![*at];
        points.extend(leader_ends(b, 0.5 * h, segs));
        out.push(EndNote { text: text.clone(), points, what: format!("keynote {number}") });
    }
    let in_list = |t: &TextItem| list_areas.iter().any(|a| t.at.x >= a[0] && t.at.x <= a[2] && t.at.y >= a[1] && t.at.y <= a[3]);
    for t in texts.iter().filter(|t| t.rotation.abs() < 0.05) {
        if out.len() >= MAX_NOTES {
            break;
        }
        if in_list(t) || !names(&t.value) {
            continue;
        }
        // Its lines below it (a note printed over several lines), as tall, from its left edge.
        let h = if t.height.is_finite() && t.height > 0.0 { t.height } else { 1.0 };
        let mut text = t.value.trim().to_string();
        let mut b = text_box(t);
        let mut y = t.at.y;
        for _ in 0..NOTE_LINES {
            let Some(next) = texts
                .iter()
                .filter(|o| !std::ptr::eq(*o, t) && (o.height - h).abs() < 0.3 * h && (o.at.x - t.at.x).abs() < 1.0 * h)
                .filter(|o| o.at.y < y && y - o.at.y < 1.9 * h)
                .max_by(|a, c| a.at.y.total_cmp(&c.at.y))
            else {
                break;
            };
            text.push(' ');
            text.push_str(next.value.trim());
            let nb = text_box(next);
            b = [b[0].min(nb[0]), b[1].min(nb[1]), b[2].max(nb[2]), b[3].max(nb[3])];
            y = next.at.y;
        }
        let mut points = vec![[(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]];
        points.extend(leader_ends(b, 0.5 * h, segs));
        out.push(EndNote { text, points, what: "note".into() });
    }
    out
}

/// How many ends a TYP note names (`TYP OF 8`: 8), none when it says no count; `None` for a note
/// that says no TYP.
fn typical_count(text: &str) -> Option<Option<usize>> {
    let r = rules();
    let t = spaced(text);
    if !has_any(&t, &r.typical_words) {
        return None;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    let n = words.windows(2).find_map(|w| if let [a, b] = w { (*a == "OF").then(|| b.parse::<usize>().ok()).flatten() } else { None });
    Some(n.filter(|n| *n > 0 && *n <= MAX_TYPICAL))
}

/// A termination read off a plan: at `at` (the duct's end), on `level`, for `run`'s system.
fn note_equipment(level: &str, sheet: &str, run: &MepRun, at: P, note: &EndNote, typical_of: Option<&str>, upf: f64) -> MepEquipment {
    let r = rules();
    let h = NOTE_BOX_IN / 24.0 * upf;
    let kind = r.kind_by_words(&note.text).map_or_else(|| r.named_kind.clone(), |k| k.kind.clone());
    let what = match typical_of {
        Some(of) => format!("{sheet} {} (TYP, at the like duct end of {of})", note.what),
        None => format!("{sheet} {} at the duct's end", note.what),
    };
    let rule = if typical_of.is_some() { &r.typical_basis } else { &r.named_basis };
    let basis = format!("{what}: {} ({rule})", note.text.chars().take(200).collect::<String>());
    let mut e = MepEquipment {
        tag: String::new(),
        kind,
        level: level.to_string(),
        min: [at[0] - h, at[1] - h],
        max: [at[0] + h, at[1] + h],
        bottom_ft: run.bottoms_ft.first().copied().unwrap_or(0.0),
        height_ft: NOTE_BOX_IN / 12.0,
        systems: vec![run.system.clone()],
        title: note.text.chars().take(200).collect(),
        confidence: 0.8,
        ..MepEquipment::default()
    };
    e.properties.insert("PRODUCT".into(), note.text.chars().take(200).collect());
    e.properties.insert("PRODUCT_SOURCE".into(), what.clone());
    e.sources.insert("by".into(), NOTE_MARK.into());
    e.sources.insert("position".into(), format!("derived: {basis}"));
    e.sources.insert("made".into(), Made::Derived.as_str().into());
    e.sources.insert("basis".into(), basis);
    if let Some(of) = typical_of {
        e.sources.insert("typical".into(), of.to_string());
    }
    e
}

/// The terminations a mechanical plan's notes name at its ducts' open ends ([module docs](self)):
/// `runs` as read off the sheet (sheet units, `upf` per foot), `notes` its [`end_notes`]. Each
/// note goes to the open end nearest any of its points within `note_reach_ft` (an end takes one
/// note); a TYP note's like ends then take its copies.
pub(crate) fn read_notes(notes: &[EndNote], runs: &[MepRun], systems: &[MepSystem], level: &str, sheet: &str, upf: f64) -> Vec<MepEquipment> {
    let r = rules();
    let upf = units(upf);
    let ducts: Vec<&MepRun> =
        runs.iter().take(MAX_RUNS).filter(|x| systems.iter().find(|s| s.name == x.system).is_none_or(|s| s.kind == MepKind::Duct)).collect();
    if notes.is_empty() || ducts.is_empty() {
        return Vec::new();
    }
    let ends = open_ends(&ducts, r.joint_ft.max(0.0) * upf, upf);
    let reach = r.note_reach_ft.max(0.0) * upf;
    let leader = r.leader_reach_ft.max(0.0) * upf;
    // Every (note, end) pair in reach, nearest first: each note and each end used once.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (ni, n) in notes.iter().enumerate() {
        for (ei, e) in ends.iter().enumerate() {
            let d = n
                .points
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    let d = dist(*p, e.at);
                    // A leader's end must reach the duct's end; the note's own place within reach.
                    if k == 0 {
                        d
                    } else if d <= leader {
                        0.0
                    } else {
                        f64::INFINITY
                    }
                })
                .fold(f64::INFINITY, f64::min);
            if d <= reach {
                pairs.push((d, ni, ei));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut note_used, mut end_used) = (BTreeSet::new(), BTreeSet::new());
    let mut out = Vec::new();
    let mut named: Vec<(usize, usize)> = Vec::new();
    for (_, ni, ei) in pairs {
        if note_used.contains(&ni) || end_used.contains(&ei) {
            continue;
        }
        let (Some(n), Some(e), Some(run)) = (notes.get(ni), ends.get(ei), ends.get(ei).and_then(|e| ducts.get(e.run))) else { continue };
        note_used.insert(ni);
        end_used.insert(ei);
        out.push(note_equipment(level, sheet, run, e.at, n, None, upf));
        named.push((ni, ei));
    }
    // A TYP note's like ends: the same system and size, pointing the same way, nearest first.
    for (ni, ei) in named {
        let (Some(n), Some(e)) = (notes.get(ni), ends.get(ei)) else { continue };
        let Some(count) = typical_count(&n.text) else { continue };
        let Some(run) = ducts.get(e.run) else { continue };
        let mut like: Vec<(f64, usize)> = ends
            .iter()
            .enumerate()
            .filter(|(k, o)| !end_used.contains(k) && dot(o.dir, e.dir) >= SAME_WAY_COS)
            .filter(|(_, o)| ducts.get(o.run).is_some_and(|x| x.system == run.system && (x.size_in[0] - run.size_in[0]).abs() < 0.01))
            .map(|(k, o)| (dist(o.at, e.at), k))
            .collect();
        like.sort_by(|a, b| a.0.total_cmp(&b.0));
        let take = count.map_or(MAX_TYPICAL, |c| c.saturating_sub(1));
        let of = format!("{} at {:.0},{:.0}", n.what, e.at[0], e.at[1]);
        for (_, k) in like.into_iter().take(take) {
            let (Some(o), Some(x)) = (ends.get(k), ends.get(k).and_then(|o| ducts.get(o.run))) else { continue };
            end_used.insert(k);
            out.push(note_equipment(level, sheet, x, o.at, n, Some(&of), upf));
        }
    }
    out
}

/// What a duct carries, for its termination: by the equipment it comes from (its kind, its
/// schedule row's words), else its system's name and layer, else its system's type.
fn duty<'a>(r: &'a Rules, system: Option<&MepSystem>, from: &[&MepEquipment]) -> Option<&'a Kind> {
    for k in &r.kinds {
        if from.iter().any(|e| k.duty_kinds.iter().any(|d| d.eq_ignore_ascii_case(e.kind.trim())) || has_any(&equipment_text(e), &k.duty_words)) {
            return Some(k);
        }
    }
    let sy = system?;
    let named = spaced(&format!("{} {}", sy.name, sy.layer));
    if let Some(k) = r.kinds.iter().find(|k| has_any(&named, &k.duty_words)) {
        return Some(k);
    }
    let ty = type_name(sy.duct_type?);
    r.kinds.iter().find(|k| k.duty_types.iter().any(|t| t == ty))
}

/// A duct system's type as the rule data names it.
fn type_name(t: DuctType) -> &'static str {
    match t {
        DuctType::Supply => "supply",
        DuctType::Return => "return",
        DuctType::Exhaust => "exhaust",
        DuctType::OutsideAir => "outside_air",
        DuctType::Other => "other",
    }
}

/// Everything a piece of equipment's kind, title and schedule row print, as whole words.
fn equipment_text(e: &MepEquipment) -> String {
    let mut t = format!("{} {} ", e.kind.replace('_', " "), e.title);
    for (k, v) in e.properties.iter().take(64) {
        t.push_str(k);
        t.push(' ');
        t.push_str(v);
        t.push(' ');
    }
    spaced(&t)
}

/// The schedule column of a piece of equipment naming its duct's termination (`DISCHARGE`:
/// `WALL CAP`).
fn schedule_names(e: &MepEquipment) -> Option<(String, String)> {
    let r = rules();
    e.properties
        .iter()
        .take(64)
        .filter(|(k, _)| !k.starts_with("SOURCE"))
        .find(|(k, v)| r.names_termination(v) || (r.names_termination(k) && !v.trim().is_empty()))
        .map(|(k, v)| (k.clone(), v.trim().chars().take(200).collect()))
}

fn in_box(e: &MepEquipment, p: P, reach: f64) -> bool {
    let (lo, hi) = ([e.min[0].min(e.max[0]), e.min[1].min(e.max[1])], [e.min[0].max(e.max[0]), e.min[1].max(e.max[1])]);
    p[0] >= lo[0] - reach && p[0] <= hi[0] + reach && p[1] >= lo[1] - reach && p[1] <= hi[1] + reach
}

fn kind_in(kind: &str, list: &[String]) -> bool {
    list.iter().any(|k| k.eq_ignore_ascii_case(kind.trim()))
}

/// A duct piece this pass lays (through the wall to the termination).
fn piece(from: &MepRun, points: Vec<P>, bottom: f64, basis: String) -> MepRun {
    MepRun {
        system: from.system.clone(),
        level: from.level.clone(),
        points,
        size_in: from.size_in,
        bottoms_ft: vec![bottom],
        objects: Vec::new(),
        id: String::new(),
        encased: false,
        size_source: from.size_source.clone(),
        height_source: MARK.into(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: None,
        source_sheet: from.source_sheet.clone(),
        slope_in_per_ft: 0.0,
        made: Made::Inferred,
        basis,
        corrections: Vec::new(),
        storey_points: Default::default(),
    }
}

/// End every duct that ends at an outside wall in its termination ([module docs](self)). The
/// counts, and the ends left open (their duct says nothing of what it carries).
pub(crate) fn cap_ends(sp: &mut BuildingSpec) -> Value {
    let r = rules();
    if r.kinds.is_empty() {
        return json!({"error": "no duct termination rules"});
    }
    let upf = units(sp.units_per_foot);
    // What an earlier build of this pass laid is laid again, never twice.
    sp.mep.runs.retain(|x| !x.basis.starts_with(MARK));
    sp.mep.equipment.retain(|e| e.sources.get("by").map(String::as_str) != Some(MARK));
    let ducts_of: BTreeSet<String> = sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct).map(|s| s.name.clone()).collect();
    let reach = r.reach_ft.max(0.0) * upf;
    let joint = r.joint_ft.max(0.0) * upf;
    let eq_reach = r.equipment_reach_ft.max(0.0) * upf;
    let extend = r.note_extend_ft.max(0.0) * upf;
    let levels: Vec<String> = sp.levels.iter().map(|l| l.name.clone()).take(1_000).collect();
    let (mut at_outside, mut had, mut seated, mut by_schedule, mut inferred) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut open: Vec<String> = Vec::new();
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut new_runs: Vec<MepRun> = Vec::new();
    let mut new_equipment: Vec<MepEquipment> = Vec::new();
    // Note terminations moved onto an outside face: (index in the spec's equipment, new box).
    let mut moved: Vec<(usize, String, P, P, f64, f64)> = Vec::new();
    let mut used_notes: BTreeSet<usize> = BTreeSet::new();
    let mut through_ft = 0.0;
    let mut tags: BTreeSet<String> = sp.mep.equipment.iter().map(|e| e.tag.trim().to_ascii_uppercase()).collect();
    let risers = riser_types(sp, &ducts_of, joint, eq_reach, upf);
    let mut shelled: BTreeSet<String> = BTreeSet::new();
    let mut riser_left: Vec<String> = Vec::new();
    for level in &levels {
        let boxes = super::appvent::footprint(sp, level);
        if boxes.is_empty() {
            continue;
        }
        shelled.insert(level.trim().to_ascii_uppercase());
        let mine = |l: &str| l.trim().eq_ignore_ascii_case(level.trim());
        let ducts: Vec<&MepRun> = sp.mep.runs.iter().take(MAX_RUNS).filter(|x| mine(&x.level) && ducts_of.contains(&x.system)).collect();
        if ducts.is_empty() {
            continue;
        }
        let equipment: Vec<(usize, &MepEquipment)> =
            sp.mep.equipment.iter().enumerate().take(MAX_EQUIPMENT).filter(|(_, e)| mine(&e.level)).collect();
        let terminals: Vec<P> = sp.mep.terminals.iter().filter(|t| mine(&t.level)).map(|t| t.at).take(MAX_EQUIPMENT).collect();
        let grid = Grid::of(&ducts, (joint * 8.0).max(upf));
        for end in open_ends(&ducts, joint, upf) {
            let Some(run) = ducts.get(end.run) else { continue };
            // The outside face it ends at; a duct a note keys a termination to runs on straight to
            // the outside wall it points at (within `note_extend_ft`).
            let at_face = super::appvent::nearest_outside(&boxes, end.at, reach, upf / 2.0).filter(|(_, n)| dot(end.dir, *n) >= r.facing_cos);
            let ahead = || ray_exit(&boxes, end, extend, upf).filter(|(_, n)| dot(end.dir, *n) >= r.facing_cos);
            let keyed = |f: Option<P>| {
                equipment.iter().any(|(i, e)| {
                    e.sources.get("by").map(String::as_str) == Some(NOTE_MARK)
                        && !used_notes.contains(i)
                        && (in_box(e, end.at, eq_reach) || f.is_some_and(|f| in_box(e, f, eq_reach)))
                })
            };
            let Some((face, out)) = at_face.or_else(|| ahead().filter(|(f, _)| keyed(Some(*f)))) else {
                continue;
            };
            // What is at the end: a termination already (or a note's, to seat), equipment the
            // duct runs into, an air device; dampers and their boxes stand in a duct's way.
            let here: Vec<&(usize, &MepEquipment)> = equipment
                .iter()
                .filter(|(_, e)| !kind_in(&e.kind, &r.pass_kinds) && (in_box(e, end.at, eq_reach) || in_box(e, face, eq_reach)))
                .collect();
            let note = here
                .iter()
                .filter(|(i, e)| e.sources.get("by").map(String::as_str) == Some(NOTE_MARK) && !used_notes.contains(i))
                .min_by(|a, b| dist(centre(a.1), end.at).total_cmp(&dist(centre(b.1), end.at)))
                .map(|(i, _)| *i);
            if note.is_none() && !here.is_empty() {
                if here.iter().any(|(_, e)| kind_in(&e.kind, &r.terminated_kinds)) {
                    at_outside += 1;
                    had += 1;
                }
                continue;
            }
            if note.is_none() && terminals.iter().any(|t| dist(*t, end.at) <= eq_reach) {
                continue;
            }
            let system = sp.mep.systems.iter().find(|s| s.name == run.system);
            // A supply or return duct at the wall is no outlet to the outside (a register there).
            if note.is_none() && system.and_then(|s| s.duct_type).is_some_and(|t| r.no_termination_types.iter().any(|x| x == type_name(t))) {
                continue;
            }
            // The equipment the duct comes from: along its runs joined end to end.
            let chain = chain_of(&ducts, &grid, end.run, joint);
            let from: Vec<&MepEquipment> = equipment
                .iter()
                .filter(|(_, e)| !kind_in(&e.kind, &r.pass_kinds) && !kind_in(&e.kind, &r.terminated_kinds))
                .filter(|(_, e)| {
                    chain
                        .iter()
                        .filter_map(|ci| ducts.get(*ci))
                        .any(|c| c.points.iter().any(|p| dist(*p, end.at) > eq_reach && in_box(e, *p, eq_reach)))
                })
                .map(|(_, e)| *e)
                .take(16)
                .collect();
            let carries = duty(r, system, &from);
            // A stray duct of a fan type whose like ducts rise to the roof is the riser's.
            let named_here = note.is_some() || from.iter().any(|e| schedule_names(e).is_some());
            if !named_here && let Some(f) = from.iter().find(|e| risers.contains(&e.tag.trim().to_ascii_uppercase())) {
                if riser_left.len() < 200 {
                    riser_left.push(format!("{level}: {}'s duct at {:.1},{:.1} ft", f.tag.trim(), end.at[0] / upf, end.at[1] / upf));
                }
                continue;
            }
            at_outside += 1;
            // Where it goes: on the outside face, centred on the duct, standing out of the wall.
            let w_in = run.size_in[0].max(1.0);
            let h_in = if run.size_in[1] > 0.0 { run.size_in[1] } else { w_in };
            let seg_bottom = if end.first { run.bottoms_ft.first() } else { run.bottoms_ft.last() };
            let bottom = seg_bottom.copied().filter(|b| b.is_finite()).or_else(|| system.map(|s| s.bottom_ft)).unwrap_or(0.0);
            let place = |k: &Kind| -> (P, P, f64, f64) {
                let half = (w_in / 2.0 + k.flange_in.max(0.0)) / 12.0 * upf;
                let depth = k.depth_in.max(0.5) / 12.0 * upf;
                let along = [-out[1], out[0]];
                let a = add(face, mul(along, half));
                let b = add(add(face, mul(along, -half)), mul(out, depth));
                let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
                let fl = k.flange_in.max(0.0) / 12.0;
                (lo, hi, bottom - fl, h_in / 12.0 + 2.0 * fl)
            };
            let fallback = || r.kind(&r.named_kind).or_else(|| r.kinds.first());
            let tag_for = |code: &str, tags: &mut BTreeSet<String>| -> String {
                match from.iter().find(|e| !e.tag.trim().is_empty()) {
                    Some(e) => fresh_tag(&format!("{} {code}", e.tag.trim()), false, tags),
                    None => fresh_tag(&format!("{code} {}", level.trim()), true, tags),
                }
            };
            if let Some(ni) = note {
                let Some(e) = sp.mep.equipment.get(ni) else { continue };
                // The note's words say what the duct carries, else the duct does.
                let said = e.properties.get("PRODUCT").map_or("", String::as_str);
                let Some(k) = r.kind_by_words(said).or(carries).or_else(|| r.kind(&e.kind)).or_else(fallback) else { continue };
                let (lo, hi, b, h) = place(k);
                used_notes.insert(ni);
                moved.push((ni, k.kind.clone(), lo, hi, b, h));
                seated += 1;
                *by_kind.entry(k.kind.clone()).or_default() += 1;
            } else {
                let named = from.iter().find_map(|e| schedule_names(e).map(|(col, v)| (e.tag.clone(), col, v)));
                let kind = match &named {
                    Some((_, _, v)) => r.kind_by_words(v).or(carries).or_else(fallback),
                    None => carries,
                };
                let Some(k) = kind else {
                    let sys = system.map_or_else(|| run.system.clone(), |s| s.name.clone());
                    if open.len() < 200 {
                        open.push(format!("{level}: a {} in {sys} duct at {:.1},{:.1} ft", run.size_in[0], end.at[0] / upf, end.at[1] / upf));
                    }
                    continue;
                };
                let (lo, hi, b, h) = place(k);
                let (made, basis) = match &named {
                    Some((tag, col, v)) => (Made::Derived, format!("the {tag} schedule row's {col}: {v}; at the outside face ({})", r.reach_basis)),
                    None => (Made::Inferred, k.basis.clone()),
                };
                let mut e = MepEquipment {
                    tag: tag_for(&k.code, &mut tags),
                    kind: k.kind.clone(),
                    level: level.clone(),
                    min: lo,
                    max: hi,
                    bottom_ft: b,
                    height_ft: h,
                    systems: vec![run.system.clone()],
                    title: k.name.clone(),
                    confidence: if made == Made::Derived { 0.8 } else { 0.6 },
                    ..MepEquipment::default()
                };
                if let Some((tag, col, v)) = &named {
                    e.properties.insert("PRODUCT".into(), v.clone());
                    e.properties.insert("PRODUCT_SOURCE".into(), format!("{tag} schedule {col}"));
                    by_schedule += 1;
                } else {
                    inferred += 1;
                }
                if let Some(f) = from.first() {
                    e.sources.insert(key::SERVES.into(), f.tag.clone());
                }
                e.sources.insert("by".into(), MARK.into());
                e.sources.insert("position".into(), format!("{}: {basis}", made.as_str()));
                e.sources.insert("made".into(), made.as_str().into());
                e.sources.insert("basis".into(), basis);
                *by_kind.entry(k.kind.clone()).or_default() += 1;
                new_equipment.push(e);
            }
            // The duct on through the wall to the face.
            let gap = dist(end.at, face);
            let inside = boxes.iter().any(|b| end.at[0] >= b[0] && end.at[0] <= b[2] && end.at[1] >= b[1] && end.at[1] <= b[3]);
            if inside && gap / upf >= MIN_PIECE_FT {
                through_ft += gap / upf;
                let why = if gap > reach { &r.note_extend_basis } else { &r.through_wall_basis };
                new_runs.push(piece(run, vec![end.at, face], bottom, format!("{MARK}: {why}")));
            }
        }
    }
    // Seat the notes' terminations on their faces; a TYP copy that reached no face is none.
    for (i, kind, lo, hi, b, h) in moved {
        if let Some(e) = sp.mep.equipment.get_mut(i) {
            e.kind = kind;
            e.min = lo;
            e.max = hi;
            e.bottom_ft = b;
            e.height_ft = h;
            if let Some(k) = r.kind(&e.kind) {
                e.title.clone_from(&k.name);
            }
            let p = e.sources.get("position").cloned().unwrap_or_default();
            e.sources.insert("position".into(), format!("{p}; at the outside face ({})", r.reach_basis));
        }
    }
    // A note's termination its duct carries to no outside face (on a storey whose shell is
    // known) is none: a TYP copy named an end that is not at the wall; a keyed one is reported
    // (its marker by another duct's end, or the duct read short of the wall).
    let (mut dropped, mut unseated) = (0usize, Vec::new());
    let mut k = 0usize;
    sp.mep.equipment.retain(|e| {
        let i = k;
        k += 1;
        let note = e.sources.get("by").map(String::as_str) == Some(NOTE_MARK);
        if !note || used_notes.contains(&i) || !shelled.contains(&e.level.trim().to_ascii_uppercase()) {
            return true;
        }
        if e.sources.contains_key("typical") {
            dropped += 1;
        } else if unseated.len() < 200 {
            let c = centre(e);
            unseated.push(format!("{}: {} at {:.1},{:.1} ft", e.level, e.title.chars().take(120).collect::<String>(), c[0] / upf, c[1] / upf));
        }
        false
    });
    // Each note's termination its own tag (one on a storey of no known shell keeps its place).
    for e in sp.mep.equipment.iter_mut().filter(|e| e.sources.get("by").map(String::as_str) == Some(NOTE_MARK) && e.tag.trim().is_empty()) {
        let code = r.kind(&e.kind).map_or_else(|| r.named_kind.to_ascii_uppercase(), |k| k.code.clone());
        e.tag = fresh_tag(&format!("{code} {}", e.level.trim()), true, &mut tags);
    }
    let terminations = had + seated + by_schedule + inferred;
    sp.mep.runs.extend(new_runs);
    sp.mep.equipment.extend(new_equipment);
    json!({
        "ends_at_outside": at_outside,
        "terminations": terminations,
        "already": had,
        "named_by_notes": seated,
        "named_by_schedule": by_schedule,
        "inferred": inferred,
        "by_kind": by_kind,
        "through_wall_ft": (through_ft * 10.0).round() / 10.0,
        "typical_copies_dropped": dropped,
        "notes_at_no_wall": unseated,
        "open": open,
        "left_to_risers": riser_left,
    })
}

/// Where a duct carried on straight from its end `e` leaves the footprint `boxes` (within
/// `reach`), and that face's outward direction.
fn ray_exit(boxes: &[[f64; 4]], e: End, reach: f64, upf: f64) -> Option<(P, P)> {
    let inside = |p: P| boxes.iter().any(|b| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3]);
    if !inside(e.at) {
        return None;
    }
    let step = upf / 12.0;
    let n = ((reach / step).ceil() as usize).min(10_000);
    let mut last = e.at;
    for k in 1..=n {
        let p = add(e.at, mul(e.dir, step * k as f64));
        if !inside(p) {
            return super::appvent::nearest_outside(boxes, last, 2.0 * step, step);
        }
        last = p;
    }
    None
}

/// The runs joined to `start` end to end (its own first), at most [`MAX_CHAIN`]: those with a
/// piece at one of a run's ends, and those ending on one of its pieces (a branch off it).
fn chain_of(ducts: &[&MepRun], grid: &Grid, start: usize, joint: f64) -> Vec<usize> {
    let mut chain: Vec<usize> = vec![start];
    let mut k = 0;
    while let Some(&ci) = chain.get(k) {
        k += 1;
        if chain.len() >= MAX_CHAIN {
            break;
        }
        let Some(c) = ducts.get(ci) else { continue };
        for t in [c.points.first(), c.points.last()].into_iter().flatten() {
            for j in grid.near(*t, joint) {
                if !chain.contains(&j) && chain.len() < MAX_CHAIN {
                    chain.push(j);
                }
            }
        }
        for (j, o) in ducts.iter().enumerate().take(MAX_RUNS) {
            if chain.contains(&j) || chain.len() >= MAX_CHAIN {
                continue;
            }
            let on = [o.points.first(), o.points.last()]
                .into_iter()
                .flatten()
                .any(|p| c.points.windows(2).any(|w| matches!(w, [a, b] if seg_dist(*p, *a, *b) <= joint)));
            if on {
                chain.push(j);
            }
        }
    }
    chain
}

/// The equipment tags (upper case) whose ducts mostly rise in a riser ([`Rules`]
/// `riser_share`): a fan type whose like ducts go up the chase to the roof.
fn riser_types(sp: &BuildingSpec, ducts_of: &BTreeSet<String>, joint: f64, eq_reach: f64, upf: f64) -> BTreeSet<String> {
    let r = rules();
    let mut share: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for level in sp.levels.iter().take(1_000) {
        let mine = |l: &str| l.trim().eq_ignore_ascii_case(level.name.trim());
        let ducts: Vec<&MepRun> = sp.mep.runs.iter().take(MAX_RUNS).filter(|x| mine(&x.level) && ducts_of.contains(&x.system)).collect();
        if ducts.is_empty() {
            continue;
        }
        let grid = Grid::of(&ducts, (joint * 8.0).max(upf));
        let fans = sp
            .mep
            .equipment
            .iter()
            .take(MAX_EQUIPMENT)
            .filter(|e| mine(&e.level) && !e.tag.trim().is_empty() && !kind_in(&e.kind, &r.pass_kinds) && !kind_in(&e.kind, &r.terminated_kinds));
        for e in fans {
            for (j, d) in ducts.iter().enumerate() {
                if d.top_ft.is_some() || !d.points.iter().any(|p| in_box(e, *p, eq_reach)) {
                    continue;
                }
                let rose = chain_of(&ducts, &grid, j, joint).iter().any(|c| ducts.get(*c).is_some_and(|x| x.top_ft.is_some()));
                let t = share.entry(e.tag.trim().to_ascii_uppercase()).or_default();
                t.0 += 1;
                t.1 += usize::from(rose);
            }
        }
    }
    share.into_iter().filter(|(_, (all, rose))| *rose >= 2 && (*rose as f64) >= r.riser_share * (*all as f64)).map(|(t, _)| t).collect()
}

/// `base` (numbered `-1`, `-2`… where `numbered`, or where it is taken) as no tag of `tags` is;
/// taken into them.
fn fresh_tag(base: &str, numbered: bool, tags: &mut BTreeSet<String>) -> String {
    let mut n = 1usize;
    let mut tag = if numbered { format!("{base}-1") } else { base.to_string() };
    while tags.contains(&tag.to_ascii_uppercase()) && n < 100_000 {
        n += 1;
        tag = format!("{base}-{n}");
    }
    tags.insert(tag.to_ascii_uppercase());
    tag
}

fn centre(e: &MepEquipment) -> P {
    [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::Level;

    const UPF: f64 = 12.0;

    fn system(name: &str, duct_type: Option<DuctType>) -> MepSystem {
        MepSystem {
            name: name.into(),
            layer: format!("M-{name}"),
            kind: MepKind::Duct,
            size_in: [6.0, 0.0],
            bottom_ft: 9.0,
            show: true,
            duct_type,
            color_index: 3,
        }
    }

    fn duct(system: &str, size: f64, points: Vec<P>) -> MepRun {
        MepRun {
            system: system.into(),
            level: "L1".into(),
            points,
            size_in: [size, 0.0],
            bottoms_ft: vec![9.0],
            objects: Vec::new(),
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "default".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: "M-1".into(),
            slope_in_per_ft: 0.0,
            made: Made::Drawn,
            basis: String::new(),
            corrections: Vec::new(),
            storey_points: Default::default(),
        }
    }

    fn fan(tag: &str, at: P, discharge: &str) -> MepEquipment {
        let mut e = MepEquipment {
            tag: tag.into(),
            kind: "exhaust_fan".into(),
            level: "L1".into(),
            min: [at[0] - 10.0, at[1] - 10.0],
            max: [at[0] + 10.0, at[1] + 10.0],
            bottom_ft: 8.0,
            height_ft: 1.0,
            systems: vec!["EA".into()],
            title: "FAN SCHEDULE".into(),
            ..MepEquipment::default()
        };
        if !discharge.is_empty() {
            e.properties.insert("DISCHARGE".into(), discharge.into());
        }
        e
    }

    /// A made-up storey 50 ft x 30 ft (its shell): three exhaust ducts from fans to the north
    /// wall (one keyed `WALL CAP <maker model>`, drawn 4 ft short of the wall; one whose fan's
    /// schedule row says `DISCHARGE: WALL CAP`; one neither), nine dryer ducts to the south wall
    /// (a note on a leader at the first: `DRYER VENT HOOD, TYP OF 8`), an outside-air duct and a
    /// supply duct to the east wall, an exhaust duct running along the north wall, two joined at
    /// a corner, and one in the middle of the floor a note `PROVIDE WALL CAP` stands by.
    fn storey() -> (BuildingSpec, Vec<MepRun>) {
        let mut runs = vec![
            duct("EA", 6.0, vec![[100.0, 300.0], [100.0, 312.0]]),
            duct("EA", 6.0, vec![[200.0, 300.0], [200.0, 354.0]]),
            duct("EA", 6.0, vec![[300.0, 300.0], [300.0, 354.0]]),
            duct("OA", 8.0, vec![[520.0, 200.0], [594.0, 200.0]]),
            duct("SA", 8.0, vec![[520.0, 100.0], [594.0, 100.0]]),
            duct("EA", 6.0, vec![[400.0, 354.0], [450.0, 354.0]]),
            duct("EA", 6.0, vec![[350.0, 300.0], [350.0, 354.0]]),
            duct("EA", 6.0, vec![[350.0, 354.0], [380.0, 354.0]]),
            duct("EA", 6.0, vec![[300.0, 150.0], [300.0, 200.0]]),
        ];
        for k in 0..8 {
            let x = 30.0 + 30.0 * f64::from(k);
            runs.push(duct("M-DUCT", 4.0, vec![[x, 40.0], [x, 6.0]]));
        }
        runs.push(duct("M-DUCT", 4.0, vec![[500.0, 40.0], [500.0, 6.0]]));
        let mut sp = BuildingSpec {
            units_per_foot: UPF,
            levels: vec![Level {
                name: "L1".into(),
                elevation_ft: 0.0,
                height_ft: 12.0,
                ceiling_ft: 9.0,
                region: None,
                base: Some([0.0, 0.0]),
                attr: None,
                sheet: None,
            }],
            ..BuildingSpec::default()
        };
        sp.shells.insert("L1".into(), vec![[0.0, 0.0, 600.0, 360.0]]);
        sp.mep.systems = vec![
            system("EA", Some(DuctType::Exhaust)),
            system("OA", Some(DuctType::OutsideAir)),
            system("SA", Some(DuctType::Supply)),
            system("M-DUCT", None),
        ];
        sp.mep.equipment = vec![fan("EF-1", [100.0, 300.0], "WALL CAP"), fan("EF-2", [200.0, 300.0], "WALL CAP")];
        (sp, runs)
    }

    fn text(value: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: value.into(), at: Vec2::new(x, y), height: 4.0, rotation: 0.0 }
    }

    /// The plan's notes: its keynote list (beside the plan) and marker `1` by the first exhaust
    /// duct's end; a note on a leader to the first dryer duct's end.
    fn plan_drawing() -> cadaddy_doc::Drawing {
        use cadaddy_doc::{Common, EntityKind, HAlign, Line, Text, VAlign};
        use cadaddy_geom::Vec3;
        let mut d = cadaddy_doc::Drawing::default();
        let put = |d: &mut cadaddy_doc::Drawing, v: &str, x: f64, y: f64| {
            let t = Text {
                insert: Vec3::new(x, y, 0.0),
                align_pt: None,
                height: 4.0,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::Left,
                valign: VAlign::Baseline,
            };
            d.add(&cadaddy_doc::Space::Model, Common::default(), EntityKind::Text(t)).expect("text");
        };
        put(&mut d, "MECHANICAL KEYNOTES:", 700.0, 300.0);
        put(&mut d, "1. PROVIDE ACME WC-6 WALL CAP WITH BACKDRAFT", 700.0, 290.0);
        put(&mut d, "DAMPER.", 712.0, 284.0);
        put(&mut d, "2. HOLD DUCT TIGHT TO STRUCTURE.", 700.0, 276.0);
        put(&mut d, "1", 110.0, 340.0);
        put(&mut d, "DRYER VENT HOOD, TYP OF 8", 120.0, 80.0);
        put(&mut d, "PROVIDE WALL CAP", 305.0, 205.0);
        let leader = Line { a: Vec3::new(118.0, 80.0, 0.0), b: Vec3::new(31.0, 8.0, 0.0) };
        d.add(&cadaddy_doc::Space::Model, Common::default(), EntityKind::Line(leader)).expect("leader");
        d
    }

    /// The plan's notes read at the ducts' ends, then the build's pass.
    fn built() -> (BuildingSpec, Value) {
        let (mut sp, runs) = storey();
        let mep = cadaddy_walk3d::Mep { systems: sp.mep.systems.clone(), runs: runs.clone(), ..Default::default() };
        let read = super::super::printmep::duct_end_notes(&plan_drawing(), &mep, "L1", "M-1", UPF);
        sp.mep.runs = runs;
        sp.mep.equipment.extend(read);
        let v = cap_ends(&mut sp);
        (sp, v)
    }

    fn caps(sp: &BuildingSpec) -> Vec<&MepEquipment> {
        sp.mep.equipment.iter().filter(|e| kind_in(&e.kind, &rules().terminated_kinds)).collect()
    }

    fn at(e: &MepEquipment) -> P {
        [((e.min[0] + e.max[0]) / 2.0).round(), ((e.min[1] + e.max[1]) / 2.0).round()]
    }

    /// Q6918: every duct end at an outside face gets its termination: the keyed one its keynote's
    /// product, the one whose fan schedule names it that row's, the bare exhaust and the intake
    /// the usual ones (inferred), the eight dryers of a TYP OF 8 note its hood; the ninth like
    /// dryer duct (past the note's count, its system saying nothing) is reported; a supply duct
    /// at the wall, a duct along the wall and joined ends get none.
    #[test]
    fn duct_ends_at_outside_walls_get_their_terminations() {
        let (sp, v) = built();
        assert_eq!(v["ends_at_outside"], json!(13), "{v}");
        assert_eq!(v["terminations"], json!(12), "{v}");
        assert_eq!(v["named_by_notes"], json!(8 + 1), "{v}");
        assert_eq!(v["named_by_schedule"], json!(1), "{v}");
        assert_eq!(v["inferred"], json!(2), "{v}");
        assert_eq!(v["open"].as_array().map(Vec::len), Some(1), "{v}");
        assert_eq!(v["notes_at_no_wall"].as_array().map(Vec::len), Some(1), "the note in the middle of the floor: {v}");
        let got = caps(&sp);
        assert_eq!(got.len(), 12);
        let one = |x: f64, y: f64| got.iter().find(|e| dist(at(e), [x, y]) < 4.0).copied();
        // The keyed exhaust: on the north face (out of the wall 4 in), centred on its duct.
        let keyed = one(100.0, 362.0).expect("keyed cap");
        assert_eq!(keyed.kind, "wall_cap");
        assert_eq!(keyed.properties.get("PRODUCT").map(String::as_str), Some("PROVIDE ACME WC-6 WALL CAP WITH BACKDRAFT DAMPER."));
        assert_eq!(keyed.sources.get("made").map(String::as_str), Some("derived"));
        assert!((keyed.min[1] - 360.0).abs() < 1e-6 && (keyed.max[1] - 364.0).abs() < 1e-6, "{keyed:?}");
        assert!((keyed.max[0] - keyed.min[0] - 10.0).abs() < 1e-6, "{keyed:?}");
        // The fan schedule's discharge.
        let sched = one(200.0, 362.0).expect("scheduled cap");
        assert_eq!(sched.kind, "wall_cap");
        assert_eq!(sched.properties.get("PRODUCT").map(String::as_str), Some("WALL CAP"));
        assert_eq!(sched.sources.get("serves").map(String::as_str), Some("EF-2"));
        assert_eq!(sched.tag, "EF-2 WC");
        // The bare exhaust and the intake: the usual ones, inferred with their basis.
        let bare = one(300.0, 362.0).expect("inferred cap");
        assert_eq!((bare.kind.as_str(), bare.sources.get("made").map(String::as_str)), ("wall_cap", Some("inferred")));
        assert!(bare.sources.get("basis").is_some_and(|b| b.contains("IMC 501.3")));
        let intake = one(603.0, 200.0).expect("intake");
        assert_eq!((intake.kind.as_str(), intake.sources.get("made").map(String::as_str)), ("intake_hood", Some("inferred")));
        // The dryers: their hoods on the south face, the note's product on each.
        let dryers: Vec<&&MepEquipment> = got.iter().filter(|e| e.kind == "dryer_vent_hood").collect();
        assert_eq!(dryers.len(), 8);
        assert!(dryers.iter().all(|e| e.max[1] <= 1e-6 && e.properties.get("PRODUCT").is_some_and(|p| p.starts_with("DRYER VENT HOOD"))));
        assert!(dryers.iter().all(|e| at(e)[0] < 260.0), "the ninth dryer duct is past the note's count");
        // Nothing at the supply duct, the duct along the wall or the joined ends.
        assert!(one(603.0, 100.0).is_none() && one(450.0, 362.0).is_none() && one(350.0, 362.0).is_none());
        // Each duct carried on through the wall to its termination (the keyed one the 4 ft its
        // plan stops short).
        let pieces: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.basis.starts_with(MARK)).collect();
        assert_eq!(pieces.len(), 12);
        let keyed_piece = pieces.iter().find(|r| r.points.first().is_some_and(|p| dist(*p, [100.0, 312.0]) < 1e-6)).expect("keyed piece");
        assert!((dist(keyed_piece.points[0], keyed_piece.points[1]) - 48.0).abs() < 1.0, "{keyed_piece:?}");
        // No termination is left inside the building.
        assert!(got.iter().all(|e| e.min[0] <= 0.0 + 1e-6 || e.max[0] >= 600.0 - 1e-6 || e.min[1] <= 1e-6 || e.max[1] >= 360.0 - 1e-6));
        assert!(pieces.iter().all(|r| r.made == Made::Inferred));
        let tags: BTreeSet<&str> = got.iter().map(|e| e.tag.as_str()).collect();
        assert_eq!(tags.len(), 12, "every termination its own tag: {tags:?}");
    }

    /// A rebuild lays the pass's terminations and pieces again, never twice.
    #[test]
    fn a_rebuild_lays_them_once() {
        let (mut sp, first) = built();
        let again = cap_ends(&mut sp);
        assert_eq!(again["terminations"], first["terminations"], "{again}");
        assert_eq!(caps(&sp).len(), 12);
        assert_eq!(sp.mep.runs.iter().filter(|r| r.basis.starts_with(MARK)).count(), 12);
    }

    /// The notes are read where they point: the keynote at its marker, the note at its leader's
    /// end; a list's own lines, a filter dryer note and a note far from any duct end name none.
    #[test]
    fn notes_name_the_ends_they_point_at() {
        let (sp, runs) = storey();
        let mep = cadaddy_walk3d::Mep { systems: sp.mep.systems.clone(), runs, ..Default::default() };
        let read = super::super::printmep::duct_end_notes(&plan_drawing(), &mep, "L1", "M-1", UPF);
        let mut firsts: Vec<(String, P)> = read.iter().filter(|e| !e.sources.contains_key("typical")).map(|e| (e.kind.clone(), at(e))).collect();
        firsts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1[0].total_cmp(&b.1[0])));
        assert_eq!(
            firsts,
            vec![("dryer_vent_hood".to_string(), [30.0, 6.0]), ("wall_cap".to_string(), [100.0, 312.0]), ("wall_cap".to_string(), [300.0, 200.0])]
        );
        assert_eq!(read.len(), 3 + 7, "the TYP OF 8 note's seven like ends");
        let texts = vec![text("PROVIDE LIQUID LINE FILTER DRYER AND SIGHT GLASS", 40.0, 20.0), text("WALL CAP", 450.0, 250.0)];
        let notes = end_notes(&texts, &[], &[], &[]);
        assert_eq!(notes.len(), 1, "a filter dryer names no termination");
        assert!(read_notes(&notes, &mep.runs, &mep.systems, "L1", "M-1", UPF).is_empty(), "no duct end within reach");
    }

    /// A fan type whose like ducts rise in risers to the roof: its stray duct stopping at the
    /// wall is left to the riser (reported), not capped; a fan type ducted to the wall is.
    #[test]
    fn a_stray_duct_of_a_riser_fan_type_is_left_to_the_riser() {
        let (mut sp, _) = storey();
        sp.mep.equipment.clear();
        let mut runs = Vec::new();
        for k in 0..3 {
            let x = 100.0 + 100.0 * f64::from(k);
            sp.mep.equipment.push(fan("EF-9", [x, 200.0], ""));
            runs.push(duct("EA", 6.0, vec![[x, 200.0], [x, 240.0]]));
            let mut riser = duct("EA", 6.0, vec![[x, 240.0]]);
            riser.top_ft = Some(11.0);
            runs.push(riser);
        }
        sp.mep.equipment.push(fan("EF-9", [450.0, 300.0], ""));
        runs.push(duct("EA", 6.0, vec![[450.0, 300.0], [450.0, 354.0]]));
        sp.mep.equipment.push(fan("EF-3", [520.0, 300.0], ""));
        runs.push(duct("EA", 6.0, vec![[520.0, 300.0], [520.0, 354.0]]));
        sp.mep.runs = runs;
        let v = cap_ends(&mut sp);
        assert_eq!(v["left_to_risers"].as_array().map(Vec::len), Some(1), "{v}");
        assert_eq!(v["ends_at_outside"], json!(1), "{v}");
        let got = caps(&sp);
        assert_eq!(got.iter().map(|e| e.tag.as_str()).collect::<Vec<_>>(), vec!["EF-3 WC"]);
    }

    /// What a duct carries, for its termination: a dryer by its note or its equipment's words
    /// before an exhaust; an intake by its words; else its system's type.
    #[test]
    fn a_termination_kind_by_what_the_duct_carries() {
        let r = rules();
        assert_eq!(r.kind_by_words("PROVIDE 4\" EXHAUST WALL CAP FOR GUEST DRYER EXHAUST").map(|k| k.kind.as_str()), Some("dryer_vent_hood"));
        assert_eq!(r.kind_by_words("PROVIDE WALL CAP WITH BIRDSCREEN FOR AIR INTAKE").map(|k| k.kind.as_str()), Some("intake_hood"));
        assert_eq!(r.kind_by_words("PROVIDE WALL CAP WITH BACKDRAFT DAMPER").map(|k| k.kind.as_str()), None);
        assert!(r.names_termination("WALL CAP") && !r.names_termination("CONCENTRIC TERMINATION KIT") && !r.names_termination("RANGE HOOD"));
        let mut dryer_fan = fan("DEF-1", [0.0, 0.0], "");
        dryer_fan.properties.insert("SERVICE".into(), "LAUNDRY DRYERS".into());
        assert_eq!(duty(r, Some(&system("EA", Some(DuctType::Exhaust))), &[&dryer_fan]).map(|k| k.kind.as_str()), Some("dryer_vent_hood"));
        assert_eq!(duty(r, Some(&system("EA", Some(DuctType::Exhaust))), &[]).map(|k| k.kind.as_str()), Some("wall_cap"));
        assert_eq!(duty(r, Some(&system("M-DUCT", None)), &[]).map(|k| k.kind.as_str()), None);
        assert_eq!(typical_count("DRYER VENT HOOD, TYP OF 8"), Some(Some(8)));
        assert_eq!(typical_count("WALL CAP, TYPICAL"), Some(None));
        assert_eq!(typical_count("WALL CAP"), None);
    }

    /// The takeoff lists every termination: its own line, inferred or derived as it is, the
    /// product its note or schedule row names.
    #[test]
    fn the_takeoff_lists_each_termination() {
        let (sp, _) = built();
        let mut s = crate::Session::empty();
        s.open_drawing(cadaddy_doc::Drawing::new_imperial(), "Duct caps", None);
        s.execute("bspec.set", &json!({"replace": true, "spec": serde_json::from_str::<Value>(&sp.to_json()).expect("json")})).expect("spec");
        s.execute("model.build", &json!({"route": false})).expect("build");
        let bom = s.execute("bim.bom", &json!({"group_by": "trade"})).expect("bom");
        let lines: Vec<&Value> = bom["lines"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|l| {
                        l["category"] == "equipment"
                            && kind_in(l["item"].as_str().unwrap_or_default().split(' ').next().unwrap_or_default(), &rules().terminated_kinds)
                    })
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(lines.iter().map(|l| l["net"].as_f64().unwrap_or(0.0)).sum::<f64>(), 12.0, "{lines:?}");
        assert!(lines.iter().all(|l| l["trade"] == "mechanical"), "{lines:?}");
        let keyed = lines.iter().find(|l| l["catalog"].as_str().is_some_and(|c| c.contains("ACME WC-6"))).expect("keyed line");
        assert_eq!(keyed["made"], json!("derived"), "{keyed}");
        assert_eq!(lines.iter().filter(|l| l["made"] == "inferred").count(), 2, "{lines:?}");
    }
}
