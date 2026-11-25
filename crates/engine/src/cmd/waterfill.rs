//! Water where the plumbing plans draw none (Q6161; owner 11-05: the plumbers built the building
//! already, the field settles what the drawings leave out from code and trade practice). A floor
//! whose plans draw its drainage but no domestic water is piped the way the field pipes it:
//! - DERIVED: over the area where its rooms stack on the floor it is piped like (the floor below;
//!   above when no floor below has water: rules data `stack_on`), that floor's drawn mains are
//!   copied, and only there: a main under a shared space is not the rooms' over it.
//! - INFERRED: where nothing stacks, each fixture of the floor's own waste plan with no water line
//!   in reach, and each room's branches (the enlarged details') joined to no main, are run from the
//!   nearest main or riser of their system the way a plumber runs them: the main carried on along
//!   its line, the branch teed off it at right angles.
//!
//! Nothing filled in passes for drawn: each run carries the model's provenance mark
//! ([`super::provenance`]: [`MepRun::made`] derived or inferred, and its basis: the source floor or
//! the rule), and the build puts it on its own layer and takeoff row. The numbers and the bases are rules data (`plumbing.json`
//! `fill_in`), never a job's.

use std::collections::{BTreeMap, BTreeSet};

use cadaddy_walk3d::{Made, MepRun};
use serde::Deserialize;

/// A run copied from another floor's drawn plan where this floor's rooms stack on it.
pub(crate) const DERIVED: &str = "derived";
/// A run laid in from a rule (code or trade practice) where no plan draws it.
pub(crate) const INFERRED: &str = "inferred";
/// A run a plan draws.
pub(crate) const DRAWN: &str = "drawn";

/// What a run is by its marks: [`DRAWN`], [`DERIVED`] or [`INFERRED`] (the model's one
/// provenance, [`super::provenance::of_run`]; a run an earlier build filled in says so in the first
/// word of its `height_source`: `derived (capped under the floor above)`).
pub(crate) fn provenance(r: &MepRun) -> &'static str {
    super::provenance::made_of_run(r).as_str()
}

/// The fill-in rules (`plumbing.json` `fill_in`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct FillRules {
    /// The domestic water systems a floor's water plan draws.
    pub water: Vec<String>,
    /// Of them, the ones a fixture's branch is run for (a return feeds no fixture).
    pub fixture_lines: Vec<String>,
    /// The floors a floor with no water plan is piped like, tried in this order: `below`, `above`.
    pub stack_on: Vec<String>,
    /// Why a floor is piped like the one its rooms stack on.
    pub stack_basis: String,
    /// Why a room no plan of its own floor furnishes takes the fixtures and room piping of the
    /// room it stands on (or under) on another floor.
    pub room_stack_basis: String,
    /// A fixture in no room's outline within this of one (feet) is the nearest room's: its bath
    /// beside the area its tag traced.
    pub room_own_reach_ft: f64,
    /// Why such a fixture is that room's.
    pub room_own_basis: String,
    /// A fixture derived from the room a room stacks with never goes within this (feet) of one of
    /// its kind the room holds.
    pub stack_clear_ft: f64,
    /// Why a room holding a fixture of a kind takes no derived one of it.
    pub stack_clear_basis: String,
    /// Why a main is carried on along its line to a branch.
    pub main_basis: String,
    /// Why a fixture's or a room's branch is teed off the nearest main of its system, at its size.
    pub branch_basis: String,
    /// The size of a fixture branch nothing sizes (inches).
    pub branch_size_in: f64,
    /// How far from the nearest main a branch is still run (feet); farther stays unconnected.
    pub reach_ft: f64,
    /// A fixture farther than this (feet) outside its level's footprint is misplaced: no pipe is
    /// inferred to it, and why (Q6883).
    pub outside_ft: f64,
    pub outside_basis: String,
    /// Why a line a plan of a level draws is not inferred there but for each fixture's leg and
    /// arm ([`drawn_systems`], Q6883).
    pub drawn_basis: String,
    /// A need this close to a branch already run (or a room's pipes already joined) takes it, not
    /// a line of its own back to the main (feet: one room's fixtures, back-to-back rooms).
    pub share_ft: f64,
    /// Two pipe ends this close are joined (feet).
    pub joint_ft: f64,
    /// A leg to a fixture's known drain connection ([`Need::exact`]: a tub's drain end) is laid
    /// down to this length (inches): an arm of a few inches from the stack behind it is its arm.
    pub exact_joint_in: f64,
    /// A point this close to a room's outline is in it (feet: the walls).
    pub room_margin_ft: f64,
    /// A main is tested for stacking every this many feet along it.
    pub sample_ft: f64,
    /// A copied piece shorter than this is dropped (feet).
    pub min_piece_ft: f64,
    /// The drainage lines (waste, vent) a fixture with none in reach is run for, on every floor,
    /// from the nearest pipe of the system.
    pub drainage: Vec<String>,
    /// Why a fixture's waste or vent is run to the nearest pipe of its system.
    pub drain_basis: String,
    /// The vent line of [`Self::drainage`], and the drainage systems whose stack in reach vents a
    /// fixture (the stack vent), and why.
    pub vent: String,
    pub vent_stacks: Vec<String>,
    pub vent_stack_basis: String,
    /// The documents' size columns (a schedule row's or the rough-in table's: `waste`, `vent`,
    /// `trap`) that size a fixture's drainage branch, by system, tried in order; below grade (the
    /// lowest storey) its own list (`waste_below` first), and why the documents come first.
    pub doc_sizes: BTreeMap<String, Vec<String>>,
    pub doc_sizes_below_grade: BTreeMap<String, Vec<String>>,
    pub doc_size_basis: String,
    /// The size of a fixture's drainage branch by its system and words (the first that matches;
    /// no words: any fixture), with the code section.
    pub sizes: Vec<LineSize>,
    /// A laid piece this close to a pipe of its system already there, and running along it (at
    /// most [`Self::along_deg`] off its line), is that pipe and is not laid again (feet).
    pub along_ft: f64,
    pub along_deg: f64,
    /// A filled-in leg at most this far (degrees) off the building's lines (the floor's pipe, by
    /// length: [`axes`]) runs along them; one farther is laid as two legs that do, and why.
    pub square_deg: f64,
    pub square_basis: String,
    /// How far (feet) a filled-in pipe is offset clear of electrical gear's dedicated space it
    /// would otherwise cross, and why.
    pub gear_clear_ft: f64,
    pub gear_clear_basis: String,
    /// A main is carried on past its end only to a need a document draws ([`Need::drawn`]); one
    /// no document draws (a derived or inferred terminal) takes a branch off the main's end
    /// (Q6554: the duct fill-in, `M-BRANCH-DUCT` `main_to_drawn_only`).
    pub main_to_drawn_only: bool,
    /// A branch is never larger than the run it leaves (its largest side): a bigger need is cut
    /// down to it, and why (Q6554: the duct fill-in, `M-BRANCH-DUCT` `branch_within_run_basis`).
    /// Empty: a branch takes its own size.
    pub branch_within_run_basis: String,
    /// A main carried on past its end to a need is laid at the need's size (its branch size,
    /// never larger than the main), not the main's: an air terminal's connection is sized by the
    /// terminal's neck, never the fan outlet's (Q6882: `M-BRANCH-DUCT` `carry_at_need_size`).
    pub carry_at_need_size: bool,
    /// The words of the plumbing notes that say how a floor with no water plan of its own is
    /// fed (Q6738): from another floor's service, or as a typical floor of one ([`feed_of`]).
    pub feed: FeedWords,
}

/// The words a plumbing note says where a floor's water comes from in (`plumbing.json`
/// `fill_in.feed`), and why each answer is taken.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct FeedWords {
    /// The verbs of feeding (`SERVE`, `FEEDS`, `SUPPLIED`).
    pub serve: Vec<String>,
    /// A word right after such a verb that turns it round (`SERVED FROM`, `FED BY`): the floors
    /// after it feed the ones before it.
    pub passive: Vec<String>,
    /// The words that make a note one about the water (`MANIFOLDS`, `RISER`, `DOMESTIC`).
    pub water: Vec<String>,
    /// The words that make a floor a repeat of another (`TYPICAL`, `SIMILAR`).
    pub typical: Vec<String>,
    /// The words naming a floor (`FLOOR`, `LEVELS`).
    pub floor: Vec<String>,
    /// The words after a floor word naming the one over it, the one under it, and before it the
    /// floor the note is on (`THIS FLOOR`, `EACH FLOOR`).
    pub above: Vec<String>,
    pub below: Vec<String>,
    pub this: Vec<String>,
    /// The words between two floor numbers that take in the floors between (`2 THRU 4`), and
    /// those that list them (`2 AND 4`).
    pub range: Vec<String>,
    pub and: Vec<String>,
    /// Why a floor a note says is fed from another floor gets no mains of its own.
    pub serve_basis: String,
    /// Why a floor a note makes typical of another takes its mains.
    pub typical_basis: String,
    /// Why a floor no plan or note settles is asked about, not piped by default.
    pub ask_basis: String,
}

/// A plumbing sheet's note: the sheet, the storeys ([`super::guided`] storey keys) of the plan it
/// is on (none: a general note, of every floor) and its words, whole.
#[derive(Clone, Debug)]
pub(crate) struct FeedNote {
    pub sheet: String,
    pub on: Vec<String>,
    pub text: String,
}

/// How a floor whose plans draw no water gets it, by the documents ([`feed_of`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Feed {
    /// A note says another floor's service (its manifolds, riser or mains) feeds this floor: no
    /// mains are copied onto it, its fixtures connect to that service. `storey`: the feeding
    /// floor's storey key; `note`: the sheet and the note.
    FedFrom { storey: String, note: String },
    /// A note makes this floor a typical floor of `storey`, whose drawn mains it repeats.
    Typical { storey: String, note: String },
    /// No plan or note says: asked.
    Unsaid,
}

/// A floor a note names: one counted from the floor the note is on (`THIS FLOOR` 0, `THE FLOOR
/// ABOVE` +1), or by its number (`LEVEL 2`, `SECOND FLOOR`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum FloorRef {
    Rel(i32),
    Named(u32),
}

/// What a note says of where floors' water comes from.
#[derive(Clone, Debug, PartialEq)]
enum Said {
    /// The floors `from` names feed the floors `to` names.
    Serves { from: Vec<FloorRef>, to: Vec<FloorRef> },
    /// The floors named are alike.
    Typical(Vec<FloorRef>),
}

/// Words of a note read, at most.
const MAX_NOTE_WORDS: usize = 160;
/// Notes looked at for one floor, at most.
const MAX_FEED_NOTES: usize = 2_000;
/// Floors a range of floor numbers takes in, at most (`2 THRU 9`).
const MAX_FLOOR_RANGE: u32 = 200;

/// A note's words, upper case: letters and digits, with `-`, `&` and `,` words of their own.
fn note_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in text.chars().take(MAX_NOTE_WORDS * 12) {
        if c.is_alphanumeric() {
            cur.extend(c.to_uppercase());
            continue;
        }
        if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if matches!(c, '-' | '&' | ',') {
            out.push(c.to_string());
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.truncate(MAX_NOTE_WORDS);
    out
}

/// A floor's number as a note writes it: `2`, `02`, `2ND`, `SECOND` (`ordinal_only`: not a bare
/// number, which before a floor word counts floors: `SERVES 2 FLOORS`).
pub(crate) fn floor_number(w: &str, ordinal_only: bool) -> Option<u32> {
    if w.is_empty() || (ordinal_only && w.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let (name, kind) = cadaddy_walk3d::levels::canonical_level(&format!("LEVEL {w}"))?;
    (kind == cadaddy_walk3d::levels::DatumKind::Floor).then_some(())?;
    name.strip_prefix("LEVEL ")?.trim().parse().ok()
}

/// The floors a stretch of a note's words names ([`FloorRef`]), in order, each once.
fn floor_refs(w: &[String], fw: &FeedWords) -> Vec<FloorRef> {
    let is = |list: &[String], x: Option<&String>| x.is_some_and(|x| list.contains(x));
    let mut out: Vec<FloorRef> = Vec::new();
    let push = |r: FloorRef, out: &mut Vec<FloorRef>| {
        if !out.contains(&r) {
            out.push(r);
        }
    };
    for (i, x) in w.iter().enumerate() {
        if !fw.floor.contains(x) {
            continue;
        }
        let next = w.get(i + 1);
        if is(&fw.above, next) {
            push(FloorRef::Rel(1), &mut out);
        } else if is(&fw.below, next) {
            push(FloorRef::Rel(-1), &mut out);
        }
        if i > 0 && is(&fw.this, w.get(i - 1)) {
            push(FloorRef::Rel(0), &mut out);
        }
        // The numbers after it (`LEVELS 2, 3 AND 4`, `FLOORS 2 THRU 4`) and the ordinals before
        // it (`2ND AND 4TH FLOORS`, `SECOND THROUGH FOURTH FLOORS`).
        for (forward, ordinal) in [(true, false), (false, true)] {
            let at = |k: usize| if forward { w.get(i + 1 + k) } else { i.checked_sub(1 + k).and_then(|j| w.get(j)) };
            let mut k = 0usize;
            let mut last: Option<u32> = None;
            let mut found: Vec<u32> = Vec::new();
            while k < MAX_NOTE_WORDS {
                let Some(t) = at(k) else { break };
                if let Some(n) = floor_number(t, ordinal) {
                    found.push(n);
                    last = Some(n);
                    k += 1;
                } else if last.is_some() && fw.and.contains(t) && at(k + 1).is_some_and(|u| floor_number(u, ordinal).is_some()) {
                    k += 1;
                } else if let (Some(a), true, Some(b)) = (last, fw.range.contains(t), at(k + 1).and_then(|u| floor_number(u, ordinal))) {
                    let (lo, hi) = (a.min(b), a.max(b));
                    if hi - lo <= MAX_FLOOR_RANGE {
                        found.extend(lo..=hi);
                    }
                    last = Some(b);
                    k += 2;
                } else {
                    break;
                }
            }
            if !forward {
                found.reverse();
            }
            for n in found {
                push(FloorRef::Named(n), &mut out);
            }
        }
    }
    out
}

/// Whether a line of a sheet's text may be (or begin) a note on how floors' water is fed: it holds
/// a verb of feeding or a word of repeating ([`read_feed_note`] reads the note it is joined into).
pub(crate) fn feed_line(text: &str, fw: &FeedWords) -> bool {
    note_words(text).iter().any(|w| fw.serve.contains(w) || fw.typical.contains(w))
}

/// What a plumbing note says of where floors' water comes from: a note about the water (one of
/// [`FeedWords::water`]) with a verb of feeding says which floors feed which (`MANIFOLDS ON THIS
/// FLOOR SERVE THIS FLOOR AND THE FLOOR ABOVE`; `FED FROM THE FLOOR BELOW`: the floors after a
/// passive verb feed those before it, else the floor the note is on); one with a word of
/// repeating and floors named makes them alike (`DOMESTIC WATER PIPING SIMILAR TO LEVEL 1`).
/// `None`: it says neither.
fn read_feed_note(text: &str, fw: &FeedWords) -> Option<Said> {
    let w = note_words(text);
    if !w.iter().any(|x| fw.water.contains(x)) {
        return None;
    }
    if let Some(v) = w.iter().position(|x| fw.serve.contains(x)) {
        let passive = w.iter().skip(v + 1).take(2).any(|x| fw.passive.contains(x));
        let before = floor_refs(w.get(..v).unwrap_or_default(), fw);
        let after = floor_refs(w.get(v + 1..).unwrap_or_default(), fw);
        let or_here = |v: Vec<FloorRef>| if v.is_empty() { vec![FloorRef::Rel(0)] } else { v };
        let (from, to) = if passive { (after, or_here(before)) } else { (or_here(before), after) };
        if !from.is_empty() && !to.is_empty() {
            return Some(Said::Serves { from, to });
        }
    }
    if w.iter().any(|x| fw.typical.contains(x)) {
        let refs = floor_refs(&w, fw);
        if !refs.is_empty() {
            return Some(Said::Typical(refs));
        }
    }
    None
}

/// How the floor `storey` (a storey key), whose plans draw no water, is fed by the plumbing
/// notes (Q6738): a note saying another floor's service feeds it wins ([`Feed::FedFrom`]; a
/// general note's feeding floor must draw its water: `drawn`); else a note making it a typical
/// floor of one whose water is drawn ([`Feed::Typical`]: on its own plan naming that floor, on
/// that floor's plan naming this one, or a general note naming both); else [`Feed::Unsaid`].
/// `storeys`: the building's storey keys, lowest first (what `ABOVE` and `BELOW` count by). Of
/// several floors, the nearest in the rules' order (`stack_on`: below first).
pub(crate) fn feed_of(storey: &str, storeys: &[String], drawn: &BTreeSet<String>, notes: &[FeedNote], ru: &FillRules) -> Feed {
    let fw = &ru.feed;
    let at = |k: &str| storeys.iter().position(|s| s == k);
    let resolve = |home: usize, r: FloorRef| -> Option<&String> {
        match r {
            FloorRef::Rel(d) => {
                let i = i64::try_from(home).ok()?.checked_add(i64::from(d))?;
                storeys.get(usize::try_from(i).ok()?)
            }
            FloorRef::Named(n) => storeys.iter().find(|k| k.parse::<u32>().ok() == Some(n)),
        }
    };
    let Some(me) = at(storey) else { return Feed::Unsaid };
    let mut fed: Vec<(String, String)> = Vec::new();
    let mut typical: Vec<(String, String)> = Vec::new();
    for n in notes.iter().take(MAX_FEED_NOTES) {
        let Some(said) = read_feed_note(&n.text, fw) else { continue };
        let general = n.on.is_empty();
        let homes: Vec<usize> = if general { (0..storeys.len()).collect() } else { n.on.iter().filter_map(|k| at(k)).collect() };
        let words = format!("{}: {}", n.sheet, n.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>());
        for h in homes {
            match &said {
                Said::Serves { from, to } => {
                    if !to.iter().any(|r| resolve(h, *r).is_some_and(|k| k == storey)) {
                        continue;
                    }
                    for f in from.iter().filter_map(|r| resolve(h, *r)) {
                        if f != storey && (!general || drawn.contains(f)) {
                            fed.push((f.clone(), words.clone()));
                        }
                    }
                }
                Said::Typical(refs) => {
                    let named: Vec<&String> = refs.iter().filter_map(|r| resolve(h, *r)).collect();
                    if h == me {
                        typical.extend(named.into_iter().filter(|k| *k != storey && drawn.contains(*k)).map(|k| (k.clone(), words.clone())));
                    } else if !general
                        && named.iter().any(|k| *k == storey)
                        && let Some(home) = storeys.get(h).filter(|k| drawn.contains(*k))
                    {
                        typical.push((home.clone(), words.clone()));
                    }
                }
            }
        }
    }
    // Nearest in the rules' order: the floors below first (nearest first), then above.
    let rank = |k: &str| -> (usize, usize) {
        let i = at(k).unwrap_or(me);
        let side = if i < me { "below" } else { "above" };
        (ru.stack_on.iter().position(|s| s == side).unwrap_or(usize::MAX), i.abs_diff(me))
    };
    let best = |v: Vec<(String, String)>| v.into_iter().min_by_key(|(k, _)| rank(k));
    if let Some((storey, note)) = best(fed) {
        return Feed::FedFrom { storey, note };
    }
    if let Some((storey, note)) = best(typical) {
        return Feed::Typical { storey, note };
    }
    Feed::Unsaid
}

/// The dedicated space of a piece of electrical gear (NEC 110.26(E)(1)): its footprint (drawing
/// units, on its level's plan) from the floor to `top_ft`; no pipe that doesn't serve it may run
/// there.
#[derive(Clone, Debug)]
pub(crate) struct KeepOut {
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub top_ft: f64,
    pub what: String,
}

/// Whether the segment a-b crosses the box (Liang–Barsky).
fn crosses_box(a: [f64; 2], b: [f64; 2], min: [f64; 2], max: [f64; 2]) -> bool {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..2 {
        let (p, d) = (a[k], b[k] - a[k]);
        if d.abs() <= 1e-12 {
            if p < min[k] || p > max[k] {
                return false;
            }
            continue;
        }
        let (mut u0, mut u1) = ((min[k] - p) / d, (max[k] - p) / d);
        if u0 > u1 {
            std::mem::swap(&mut u0, &mut u1);
        }
        t0 = t0.max(u0);
        t1 = t1.min(u1);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// A filled-in leg a-b at `bottom_ft` that would pass through a gear's dedicated space, offset
/// to the nearer side clear of it (by `clear`, drawing units) with a jog at each end, as a
/// plumber carries a pipe past a panel: its points and the gear it clears. `None`: it crosses
/// none, or no offset to either side clears them all (it is left as laid; the gear check
/// reports it).
fn clear_of_gear(a: [f64; 2], b: [f64; 2], bottom_ft: f64, keep: &[KeepOut], clear: f64) -> Option<(Vec<[f64; 2]>, String)> {
    let hit = |p: [f64; 2], q: [f64; 2]| keep.iter().find(|k| bottom_ft < k.top_ft && crosses_box(p, q, k.min, k.max));
    let first = hit(a, b)?;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy);
    if !(l.is_finite() && l > 1e-9 && clear.is_finite()) {
        return None;
    }
    let n = [-dy / l, dx / l];
    // The box's corners across the leg, from its line: the offsets that clear it either side.
    let across: Vec<f64> = [first.min, [first.min[0], first.max[1]], first.max, [first.max[0], first.min[1]]]
        .iter()
        .map(|c| (c[0] - a[0]) * n[0] + (c[1] - a[1]) * n[1])
        .collect();
    let (lo, hi) = across.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let mut sides = [hi + clear, lo - clear];
    sides.sort_by(|x, y| x.abs().total_cmp(&y.abs()));
    sides.into_iter().find_map(|o| {
        let shift = |p: [f64; 2]| [p[0] + n[0] * o, p[1] + n[1] * o];
        let path = vec![a, shift(a), shift(b), b];
        path.windows(2).all(|w| hit(w[0], w[1]).is_none()).then(|| (path, first.what.clone()))
    })
}

/// A fixture branch's size by its system and the fixture's words (`plumbing.json` `fill_in.sizes`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LineSize {
    pub system: String,
    pub words: Vec<String>,
    pub size_in: f64,
    pub source: String,
}

impl FillRules {
    /// The size (inches) and its source of a fixture's `system` branch, by the fixture's words:
    /// the first rule of that system whose words it has (one with none: any). `None`: no rule.
    pub(crate) fn size_for(&self, system: &str, words: &str) -> Option<(f64, &str)> {
        let up = format!(" {} ", words.to_ascii_uppercase());
        self.sizes
            .iter()
            .filter(|z| z.system == system && z.size_in.is_finite() && z.size_in > 0.0)
            .find(|z| z.words.is_empty() || z.words.iter().any(|w| up.contains(&w.to_ascii_uppercase())))
            .map(|z| (z.size_in, z.source.as_str()))
    }

    /// [`Self::doc_sizes_ranked`] without the ranks (the tests' view of one document's sizes).
    #[cfg(test)]
    pub(crate) fn doc_sizes_of(&self, cells: &BTreeMap<String, String>, below_grade: bool, source: &str) -> BTreeMap<String, (f64, String)> {
        self.doc_sizes_ranked(cells, below_grade, source).into_iter().map(|(sys, (_, v, why))| (sys, (v, why))).collect()
    }

    /// A fixture's drainage branch sizes from its documents' size cells (`cells`: a schedule row's
    /// connection columns or the rough-in table row's, keyed `waste`, `vent`, `trap`,
    /// `waste_below`), by system: the first column of the rules' list for the system (below grade:
    /// [`Self::doc_sizes_below_grade`]) with a size in it, and where it is from (`source` and the
    /// column). A blank cell (`--`) sizes nothing. Each size comes with its column's place in the
    /// rules' list (0: the column the rules try first, below grade the below-grade one), so sizes
    /// from two documents can be weighed column by column (Q6761: the rough-in table's
    /// below-grade waste outranks a schedule row's plain waste for a fixture below grade).
    pub(crate) fn doc_sizes_ranked(
        &self,
        cells: &BTreeMap<String, String>,
        below_grade: bool,
        source: &str,
    ) -> BTreeMap<String, (usize, f64, String)> {
        let keys = if below_grade && !self.doc_sizes_below_grade.is_empty() { &self.doc_sizes_below_grade } else { &self.doc_sizes };
        keys.iter()
            .filter_map(|(sys, cols)| {
                cols.iter().enumerate().find_map(|(rank, c)| {
                    let v = super::propuse::codes::inches(cells.get(c)?)?;
                    (v > 0.0 && v <= MAX_DOC_SIZE_IN).then(|| (sys.clone(), (rank, v, format!("{source}, {c} column: {}", self.doc_size_basis))))
                })
            })
            .collect()
    }

    /// The systems [`infer`] runs lines of: the water, then the drainage.
    fn filled(&self) -> impl Iterator<Item = &String> {
        self.water.iter().chain(self.drainage.iter().filter(|d| !self.water.contains(d)))
    }
}

#[derive(Default, Deserialize)]
struct File {
    #[serde(default)]
    fill_in: FillRules,
}

/// The largest fixture drain or vent size a document cell may give (inches): a larger number in
/// the cell is not a size.
const MAX_DOC_SIZE_IN: f64 = 12.0;

/// The fill-in rules data.
pub(crate) fn rules() -> FillRules {
    serde_json::from_str::<File>(include_str!("plumbing.json")).map(|f| f.fill_in).unwrap_or_default()
}

/// Rooms of a level compared at most (the stacking test is quadratic in them).
const MAX_ROOMS: usize = 1_000;
/// Needs and network pieces handled at most per level and system.
const MAX_ITEMS: usize = 20_000;
/// Rooms listed by name where they don't stack, at most.
const MAX_LISTED: usize = 40;
/// Two rooms of one type stack only when the larger is at most this many times the smaller's
/// area: a closet or a service room whose tag reads as a unit's type is not that unit.
const STACK_AREA_RATIO: f64 = 2.0;

/// A room of a level: its type's words, its outline (drawing units) and a name to report it by.
#[derive(Clone, Debug)]
pub(crate) struct AreaRoom {
    pub words: BTreeSet<String>,
    pub outline: Vec<[f64; 2]>,
    pub label: String,
}

struct Room<'a> {
    /// Its place in the rooms given.
    i: usize,
    r: &'a AreaRoom,
    b: [f64; 4],
    c: [f64; 2],
    area: f64,
}

fn rooms_of(v: &[AreaRoom]) -> Vec<Room<'_>> {
    v.iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let b = r
                .outline
                .iter()
                .filter(|p| p[0].is_finite() && p[1].is_finite())
                .fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
                    [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]
                });
            let n = r.outline.len();
            let area = (0..n)
                .filter_map(|i| Some((r.outline.get(i)?, r.outline.get((i + 1) % n)?)))
                .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                .sum::<f64>()
                .abs()
                / 2.0;
            (b[2] > b[0] && b[3] > b[1]).then(|| Room { i, r, b, c: [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0], area })
        })
        .take(MAX_ROOMS)
        .collect()
}

fn inside(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + n - 1) % n)) else { continue };
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// The distance from `p` to the segment `a`-`b`, the nearest point on it and where (0 at `a`, 1 at `b`).
pub(crate) fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> (f64, [f64; 2], f64) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx * dx + dy * dy;
    let u = if l <= 1e-18 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l).clamp(0.0, 1.0) };
    let q = [a[0] + u * dx, a[1] + u * dy];
    ((q[0] - p[0]).hypot(q[1] - p[1]), q, u)
}

fn edge_dist(poly: &[[f64; 2]], p: [f64; 2]) -> f64 {
    let n = poly.len();
    (0..n).filter_map(|i| Some(to_segment(p, *poly.get(i)?, *poly.get((i + 1) % n)?).0)).fold(f64::INFINITY, f64::min)
}

/// The stretches of `a`-`b` that don't lie along `segs` (within `tol` of one, at most `sin_max`
/// (the sine of the angle) off its line, and beside it, not past its ends), as fractions from `a`
/// (0) to `b` (1), tested every `step`: a piece laid where a pipe of its system already runs is
/// that pipe, not a second one beside it. A tee or a crossing is not along.
fn open_parts(a: [f64; 2], b: [f64; 2], segs: &[[[f64; 2]; 2]], tol: f64, sin_max: f64, step: f64) -> Vec<(f64, f64)> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    if !(len.is_finite() && len > 0.0) {
        return Vec::new();
    }
    let lo = [a[0].min(b[0]) - tol, a[1].min(b[1]) - tol, a[0].max(b[0]) + tol, a[1].max(b[1]) + tol];
    let near: Vec<&[[f64; 2]; 2]> = segs
        .iter()
        .filter(|[p, q]| {
            p[0].min(q[0]) <= lo[2] && p[0].max(q[0]) >= lo[0] && p[1].min(q[1]) <= lo[3] && p[1].max(q[1]) >= lo[1] && {
                let (ex, ey) = (q[0] - p[0], q[1] - p[1]);
                let l = ex.hypot(ey);
                l > 0.0 && (dx * ey - dy * ex).abs() / (len * l) <= sin_max
            }
        })
        .collect();
    if near.is_empty() {
        return vec![(0.0, 1.0)];
    }
    let along = |t: f64| {
        let m = [a[0] + dx * t, a[1] + dy * t];
        near.iter().any(|[p, q]| {
            let (ex, ey) = (q[0] - p[0], q[1] - p[1]);
            let l2 = ex * ex + ey * ey;
            let u = ((m[0] - p[0]) * ex + (m[1] - p[1]) * ey) / l2;
            (0.0..=1.0).contains(&u) && (p[0] + u * ex - m[0]).hypot(p[1] + u * ey - m[1]) <= tol
        })
    };
    let n = ((len / step.max(1e-9)).ceil() as usize).clamp(1, 20_000);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for k in 0..n {
        let (t0, t1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
        if along((t0 + t1) / 2.0) {
            continue;
        }
        match out.last_mut() {
            Some(last) if (last.1 - t0).abs() < 1e-12 => last.1 = t1,
            _ => out.push((t0, t1)),
        }
    }
    out
}

/// `pts` (each segment at its bottom in `bottoms`) less the stretches of it along `segs`
/// ([`open_parts`]): the pieces left, each at least `min` long.
fn clip_off(pts: &[[f64; 2]], bottoms: &[f64], segs: &[[[f64; 2]; 2]], ru: &FillRules, upf: f64, min: f64) -> Vec<(Vec<[f64; 2]>, Vec<f64>)> {
    let tol = ru.along_ft.max(0.0) * upf;
    let sin_max = ru.along_deg.clamp(0.0, 90.0).to_radians().sin();
    let step = (ru.along_ft.max(0.05) * upf / 2.0).max(1e-9);
    let mut out: Vec<(Vec<[f64; 2]>, Vec<f64>)> = Vec::new();
    let mut cur: (Vec<[f64; 2]>, Vec<f64>) = (Vec::new(), Vec::new());
    let mut flush = |cur: &mut (Vec<[f64; 2]>, Vec<f64>)| {
        let len: f64 = cur.0.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        let piece = std::mem::take(cur);
        if piece.0.len() >= 2 && len > 0.0 && len >= min {
            out.push(piece);
        }
    };
    for (i, w) in pts.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let bottom = bottoms.get(i).or(bottoms.last()).copied().unwrap_or(0.0);
        let at = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let parts = if tol > 0.0 { open_parts(a, b, segs, tol, sin_max, step) } else { vec![(0.0, 1.0)] };
        let mut joined_end = false;
        for (t0, t1) in parts {
            // Carried on from the last segment's open end, else a new piece.
            if !(t0 <= 1e-12 && cur.0.last().is_some_and(|l| (l[0] - a[0]).abs() < 1e-9 && (l[1] - a[1]).abs() < 1e-9)) {
                flush(&mut cur);
                cur.0.push(at(t0));
            }
            cur.0.push(at(t1));
            cur.1.push(bottom);
            joined_end = t1 >= 1.0 - 1e-12;
        }
        if !joined_end {
            flush(&mut cur);
        }
    }
    flush(&mut cur);
    out
}

/// The segments of `runs`.
fn segments<'a>(runs: impl Iterator<Item = &'a MepRun>) -> Vec<[[f64; 2]; 2]> {
    runs.flat_map(|r| r.points.windows(2).map(|w| [w[0], w[1]])).take(MAX_ITEMS * 4).collect()
}

/// The type of the room `p` is in: the smallest whose outline holds it, else the nearest within
/// `margin` (on its wall). `None`: in no room.
fn room_at<'a>(rooms: &'a [Room<'_>], p: [f64; 2], margin: f64) -> Option<&'a BTreeSet<String>> {
    let near = |m: &Room<'_>| p[0] >= m.b[0] - margin && p[0] <= m.b[2] + margin && p[1] >= m.b[1] - margin && p[1] <= m.b[3] + margin;
    if let Some(m) = rooms.iter().filter(|m| near(m) && inside(&m.r.outline, p)).min_by(|a, b| a.area.total_cmp(&b.area)) {
        return Some(&m.r.words);
    }
    rooms
        .iter()
        .filter(|m| near(m))
        .map(|m| (edge_dist(&m.r.outline, p), m))
        .filter(|(d, _)| *d <= margin)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| &m.r.words)
}

/// The move that lays `theirs` over `mine`: the one most pairs of like rooms (same type, sides
/// within a fifth) agree on, each pair voting for its foot-square and those round it.
fn lay_over(mine: &[Room<'_>], theirs: &[Room<'_>], upf: f64) -> Option<[f64; 2]> {
    let close = |x: f64, y: f64| (x - y).abs() <= 0.2 * x.max(y);
    let like =
        |a: &Room<'_>, b: &Room<'_>| a.r.words == b.r.words && close(a.b[2] - a.b[0], b.b[2] - b.b[0]) && close(a.b[3] - a.b[1], b.b[3] - b.b[1]);
    let mut votes: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut pairs: Vec<[f64; 2]> = Vec::new();
    for a in mine {
        for b in theirs.iter().filter(|b| like(a, b)) {
            let off = [a.c[0] - b.c[0], a.c[1] - b.c[1]];
            pairs.push(off);
            let k = ((off[0] / upf).round() as i64, (off[1] / upf).round() as i64);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    *votes.entry((k.0 + dx, k.1 + dy)).or_default() += 1;
                }
            }
        }
    }
    let (k, _) = votes.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))?;
    let near: Vec<&[f64; 2]> = pairs.iter().filter(|o| (o[0] / upf - k.0 as f64).abs() <= 1.5 && (o[1] / upf - k.1 as f64).abs() <= 1.5).collect();
    (!near.is_empty()).then(|| {
        let n = near.len() as f64;
        [near.iter().map(|o| o[0]).sum::<f64>() / n, near.iter().map(|o| o[1]).sum::<f64>() / n]
    })
}

/// Room by room of `here`, the room of `there` it stands on: one of its type and about its size
/// ([`STACK_AREA_RATIO`]) at the same place once `there` is moved by `off` (each centre in the
/// other's box), each used once. Its place in `there`.
fn pair_rooms(here: &[Room<'_>], there: &[Room<'_>], off: [f64; 2]) -> Vec<Option<usize>> {
    let mut used = vec![false; there.len()];
    here.iter()
        .map(|a| {
            let hit = there.iter().enumerate().position(|(j, b)| {
                let moved = [b.b[0] + off[0], b.b[1] + off[1], b.b[2] + off[0], b.b[3] + off[1]];
                let c = [b.c[0] + off[0], b.c[1] + off[1]];
                !used.get(j).copied().unwrap_or(true)
                    && a.r.words == b.r.words
                    && a.area.max(b.area) <= STACK_AREA_RATIO * a.area.min(b.area)
                    && a.c[0] >= moved[0]
                    && a.c[0] <= moved[2]
                    && a.c[1] >= moved[1]
                    && a.c[1] <= moved[3]
                    && c[0] >= a.b[0]
                    && c[0] <= a.b[2]
                    && c[1] >= a.b[1]
                    && c[1] <= a.b[3]
            });
            if let Some(u) = hit.and_then(|j| used.get_mut(j)) {
                *u = true;
            }
            hit
        })
        .collect()
}

/// Which rooms of one floor (`mine`) stand on which of another's (`theirs`): the plans laid over
/// each other by the move like rooms agree on ([`lay_over`]), then room by room one of its type
/// at the same place. For each room of `mine` (by its place there), the room of `theirs` it
/// stacks with (by its place there), and the move that takes a point of `theirs` onto `mine`.
/// `None`: no like rooms to lay the two floors over each other by.
pub(crate) fn stacked_rooms(mine: &[AreaRoom], theirs: &[AreaRoom], upf: f64) -> Option<([f64; 2], Vec<Option<usize>>)> {
    if !(upf.is_finite() && upf > 0.0) {
        return None;
    }
    let (here, there) = (rooms_of(mine), rooms_of(theirs));
    if here.is_empty() || there.is_empty() {
        return None;
    }
    let off = lay_over(&here, &there, upf)?;
    let mut out = vec![None; mine.len()];
    for (a, hit) in here.iter().zip(pair_rooms(&here, &there, off)) {
        if let (Some(slot), Some(j)) = (out.get_mut(a.i), hit.and_then(|j| there.get(j))) {
            *slot = Some(j.i);
        }
    }
    Some((off, out))
}

/// A floor's water derived from the floor it is piped like ([`derive`]).
#[derive(Debug, Default)]
pub(crate) struct Derived {
    /// The floor copied from (as its runs name it).
    pub from: String,
    /// This floor's rooms, and how many stand on a room of their type there.
    pub rooms: usize,
    pub stacked: usize,
    /// The rooms that don't (by name, the first ones).
    pub unstacked: Vec<String>,
    /// The copies, on this floor, marked [`DERIVED`].
    pub runs: Vec<MepRun>,
}

/// A source floor for [`derive`]: its name (as its runs give it), its rooms, its drawn floor-plan
/// water runs.
pub(crate) struct Source {
    pub level: String,
    pub rooms: Vec<AreaRoom>,
    pub runs: Vec<MepRun>,
}

/// The water of a floor whose plans draw none, derived where its rooms stack: the first of
/// `sources` (the floors it may be piped like, in the rules' order) that has rooms; its plan laid
/// over this one by the move like rooms agree on; each of its drawn mains copied onto `level`
/// over the stretches where the room under the pipe there and the room over it here are of one
/// type (a corridor over a corridor, a guest room over its type; in no room on both: a chase).
/// A run wholly in one room of a type that repeats on its floor is that room's branch, not a main
/// (the rooms of a type take their type's branches). `None`: no source floor with rooms, or no
/// like rooms to lay the plans over each other by.
pub(crate) fn derive(mine: &[AreaRoom], level: &str, sources: &[Source], upf: f64, ru: &FillRules) -> Option<Derived> {
    let here = rooms_of(mine);
    if here.is_empty() || !(upf.is_finite() && upf > 0.0) {
        return None;
    }
    let src = sources.iter().find(|s| !s.rooms.is_empty())?;
    let there = rooms_of(&src.rooms);
    let off = lay_over(&here, &there, upf)?;
    let margin = ru.room_margin_ft.max(0.0) * upf;
    let mut out = Derived { from: src.level.clone(), rooms: here.len(), ..Derived::default() };
    for (a, hit) in here.iter().zip(pair_rooms(&here, &there, off)) {
        match hit {
            Some(_) => out.stacked += 1,
            None if out.unstacked.len() < MAX_LISTED => out.unstacked.push(a.r.label.clone()),
            None => {}
        }
    }
    // The source floor's room branches: wholly in one room of a repeating type.
    let mut repeats: BTreeMap<&BTreeSet<String>, usize> = BTreeMap::new();
    for t in &there {
        *repeats.entry(&t.r.words).or_default() += 1;
    }
    let branch = |r: &MepRun| {
        there.iter().filter(|t| repeats.get(&t.r.words).is_some_and(|n| *n >= 2)).any(|t| {
            r.points.iter().all(|p| p[0] >= t.b[0] - margin && p[0] <= t.b[2] + margin && p[1] >= t.b[1] - margin && p[1] <= t.b[3] + margin)
        })
    };
    let stacks = |p: [f64; 2]| room_at(&there, p, margin) == room_at(&here, [p[0] + off[0], p[1] + off[1]], margin);
    let step = ru.sample_ft.max(0.25) * upf;
    let min_piece = ru.min_piece_ft.max(0.0) * upf;
    let basis = format!("derived from {}'s drawn main where this floor's rooms stack on its: {}", src.level, ru.stack_basis);
    // The longest first: a stretch the source floor draws twice (its plan and a second view) is
    // copied once, the next copy clipped where it runs along one already made.
    let mut mains: Vec<&MepRun> =
        src.runs.iter().filter(|r| r.top_ft.is_none() && r.points.len() >= 2 && provenance(r) == DRAWN && !branch(r)).collect();
    let run_len = |r: &MepRun| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>();
    mains.sort_by(|a, b| run_len(b).total_cmp(&run_len(a)));
    let mut copied: BTreeMap<&str, Vec<[[f64; 2]; 2]>> = BTreeMap::new();
    for r in mains {
        // Each stretch that stacks, with each segment's bottom.
        let mut pieces: Vec<(Vec<[f64; 2]>, Vec<f64>)> = Vec::new();
        let mut cur: (Vec<[f64; 2]>, Vec<f64>) = (Vec::new(), Vec::new());
        let flush = |cur: &mut (Vec<[f64; 2]>, Vec<f64>), pieces: &mut Vec<(Vec<[f64; 2]>, Vec<f64>)>| {
            let len: f64 = cur.0.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
            if cur.0.len() >= 2 && len >= min_piece && len > 0.0 {
                pieces.push(std::mem::take(cur));
            }
            cur.0.clear();
            cur.1.clear();
        };
        for (i, w) in r.points.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let bottom = r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(0.0);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let n = ((len / step).ceil() as usize).clamp(1, 10_000);
            let at = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            for k in 0..n {
                let (t0, t1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
                if stacks(at((t0 + t1) / 2.0)) {
                    if cur.0.is_empty() {
                        cur.0.push(at(t0));
                    }
                    // One point a straight stretch: extend its last segment when it is this one's.
                    let same = cur.0.len() >= 2 && cur.1.last().is_some_and(|l| (l - bottom).abs() < 1e-9) && k > 0;
                    if same {
                        if let Some(last) = cur.0.last_mut() {
                            *last = at(t1);
                        }
                    } else {
                        cur.0.push(at(t1));
                        cur.1.push(bottom);
                    }
                } else {
                    flush(&mut cur, &mut pieces);
                }
            }
        }
        flush(&mut cur, &mut pieces);
        let done = copied.entry(r.system.as_str()).or_default();
        let pieces: Vec<(Vec<[f64; 2]>, Vec<f64>)> =
            pieces.iter().flat_map(|(pts, bottoms)| clip_off(pts, bottoms, done, ru, upf, min_piece.max(1e-9))).collect();
        for (pts, _) in &pieces {
            done.extend(pts.windows(2).map(|w| [w[0], w[1]]));
        }
        for (pts, bottoms) in pieces {
            let mut c = r.clone();
            c.points = pts.iter().map(|p| [p[0] + off[0], p[1] + off[1]]).collect();
            c.bottoms_ft = bottoms;
            c.level = level.to_string();
            c.objects.clear();
            c.id.clear();
            c.reviewed = false;
            c.edited_by.clear();
            c.height_source = DERIVED.into();
            c.size_source.clone_from(&basis);
            super::provenance::set_run(&mut c, Made::Derived, basis.clone());
            out.runs.push(c);
        }
    }
    Some(out)
}

/// Each [`DERIVED`] run of `runs` less its stretches along a drawn pipe of its system on its
/// level (laid there after it was derived: a room's own pipes): the drawn pipe is that pipe. The
/// derived feet taken out.
pub(crate) fn clip_derived(runs: &mut Vec<MepRun>, upf: f64, ru: &FillRules) -> f64 {
    if !(upf.is_finite() && upf > 0.0 && runs.iter().any(|r| provenance(r) == DERIVED)) {
        return 0.0;
    }
    let mut drawn: BTreeMap<(&str, &str), Vec<[[f64; 2]; 2]>> = BTreeMap::new();
    for r in runs.iter().filter(|r| provenance(r) == DRAWN && r.top_ft.is_none()).take(MAX_ITEMS) {
        drawn.entry((r.level.as_str(), r.system.as_str())).or_default().extend(r.points.windows(2).map(|w| [w[0], w[1]]));
    }
    let len = |p: &[[f64; 2]]| p.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>();
    let min = ru.min_piece_ft.max(0.0) * upf;
    let mut out: Vec<MepRun> = Vec::with_capacity(runs.len());
    let mut cut = 0.0;
    for r in runs.iter() {
        let segs = drawn.get(&(r.level.as_str(), r.system.as_str()));
        match segs {
            Some(segs) if provenance(r) == DERIVED && r.top_ft.is_none() => {
                let before = len(&r.points);
                let mut after = 0.0;
                for (pts, bottoms) in clip_off(&r.points, &r.bottoms_ft, segs, ru, upf, min.max(1e-9)) {
                    let mut c = r.clone();
                    after += len(&pts);
                    c.points = pts;
                    c.bottoms_ft = bottoms;
                    out.push(c);
                }
                cut += (before - after).max(0.0) / upf;
            }
            _ => out.push(r.clone()),
        }
    }
    *runs = out;
    cut
}

/// A water line some fixture or room needs on a floor with no water plan ([`infer`]).
#[derive(Clone, Debug)]
pub(crate) struct Need {
    pub system: String,
    /// Where it may be joined (a fixture: its point; a room's branches: their points).
    pub pts: Vec<[f64; 2]>,
    /// What it serves (`fixture P-91`, `the branches of 2 run(s)`).
    pub what: String,
    /// The branch's size (inches); 0: the rules' fixture branch size.
    pub size_in: f64,
    /// A room's branches: their segments (once joined, later needs may take them).
    pub segs: Vec<[[f64; 2]; 2]>,
    /// Where its size comes from (a drainage branch: the code's fixture drain or vent size).
    pub size_basis: String,
    /// Whether a document draws what it serves ([`FillRules::main_to_drawn_only`]).
    pub drawn: bool,
    /// Its point is a fixture's known drain connection (Q6757: a tub's drain end), not about
    /// where the fixture is: the leg to it is laid down to [`FillRules::exact_joint_in`].
    pub exact: bool,
}

/// A fixture of a floor: its point, what to call it and the lines it takes.
pub(crate) struct Fixture {
    pub at: [f64; 2],
    pub what: String,
    pub lines: Vec<String>,
    /// Its tag and schedule row's words (what sizes its drainage branches where its documents
    /// don't).
    pub words: String,
    /// Its drainage branch sizes its documents give, by system, with their source
    /// ([`FillRules::doc_sizes_of`]); a system with none is sized by the code's table.
    pub sizes: BTreeMap<String, (f64, String)>,
}

/// The building's lines on a floor: the direction (a unit vector, and the one square to it) its
/// pipe runs in most, by length, the angle taken to the degree within a quarter turn. None drawn:
/// the drawing's axes.
pub(crate) fn axes<'a>(runs: impl Iterator<Item = &'a MepRun>) -> ([f64; 2], [f64; 2]) {
    let mut by = [0.0f64; 90];
    for r in runs.take(MAX_ITEMS) {
        for w in r.points.windows(2) {
            let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
            let l = dx.hypot(dy);
            if !(l.is_finite() && l > 0.0) {
                continue;
            }
            let deg = dy.atan2(dx).to_degrees().rem_euclid(90.0).round() as usize % 90;
            if let Some(b) = by.get_mut(deg) {
                *b += l;
            }
        }
    }
    // Each degree with its neighbours (a line drawn a hair off).
    let score = |i: usize| (0..3).filter_map(|k| by.get((i + 89 + k) % 90)).sum::<f64>();
    let best = (0..90).max_by(|a, b| score(*a).total_cmp(&score(*b)).then(b.cmp(a))).filter(|i| score(*i) > 0.0).unwrap_or(0);
    let t = (best as f64).to_radians();
    ([t.cos(), t.sin()], [-t.sin(), t.cos()])
}

/// How far (degrees) the segment a-b runs off the nearer of the lines `u` and the one square to it.
fn off_square(a: [f64; 2], b: [f64; 2], u: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy);
    if !(l.is_finite() && l > 1e-9) {
        return 0.0;
    }
    let c = ((dx * u[0] + dy * u[1]) / l).abs().min(1.0);
    let s = ((dx * -u[1] + dy * u[0]) / l).abs().min(1.0);
    c.min(s).asin().to_degrees()
}

/// The lines a plan of a floor draws (Q6883): the systems of its level runs (`runs`: the floor's)
/// that a plan draws ([`DRAWN`]; a stack or riser alone draws no routing on the floor). A line
/// drawn on the floor is never inferred there but for each
/// fixture's leg and arm to the nearest run of it: the plans are its routing, and a fixture they
/// leave farther off is a gap to ask about, not a branch to invent.
pub(crate) fn drawn_systems<'a>(runs: impl Iterator<Item = &'a MepRun>) -> BTreeSet<String> {
    runs.take(MAX_ITEMS).filter(|r| r.top_ft.is_none() && r.points.len() >= 2 && provenance(r) == DRAWN).map(|r| r.system.clone()).collect()
}

/// A main or riser (what a branch is run from): a riser, or a run no plan draws on the floor.
pub(crate) fn is_main(r: &MepRun) -> bool {
    r.top_ft.is_some() || r.points.len() < 2 || provenance(r) != DRAWN
}

/// The water and drainage lines a floor still needs, from its runs (`runs`: the floor's, derived
/// mains among them) and its fixtures: each fixture's line (water or drainage) with no pipe of its
/// system within `reach_ft` (as a fixture is connected; a vent, nor a stack of the rules'
/// `vent_stacks`: the stack vent), and on a floor with no water plan (`branches`) each group of
/// joined water branches (a room's, from the enlarged details) that touches no main or riser.
/// A pipe at the edge of the reach (within the rules' joint of it) is not counted on: the fixture
/// is connected from its built body, whose centre may lie that much off its symbol's point.
pub(crate) fn needs(runs: &[&MepRun], fixtures: &[Fixture], reach_ft: f64, upf: f64, ru: &FillRules, branches: bool) -> Vec<Need> {
    let mut out = Vec::new();
    let reach = (reach_ft.max(0.0) - ru.joint_ft.max(0.0)).max(0.0) * upf;
    let joint = ru.joint_ft.max(0.0) * upf;
    let near_pipe = |sys: &str, p: [f64; 2], d: f64, main_only: bool| {
        runs.iter().filter(|r| r.system == sys && (!main_only || is_main(r))).any(|r| match r.points.as_slice() {
            [q] => (q[0] - p[0]).hypot(q[1] - p[1]) <= d,
            pts => pts.windows(2).any(|w| to_segment(p, w[0], w[1]).0 <= d),
        })
    };
    let stack_near = |p: [f64; 2]| {
        runs.iter()
            .filter(|r| ru.vent_stacks.contains(&r.system) && (r.top_ft.is_some() || r.points.len() < 2))
            .any(|r| r.points.first().is_some_and(|q| (q[0] - p[0]).hypot(q[1] - p[1]) <= reach))
    };
    for f in fixtures.iter().take(MAX_ITEMS) {
        for sys in f.lines.iter().filter(|s| ru.fixture_lines.contains(s) || ru.drainage.contains(s)) {
            if near_pipe(sys, f.at, reach, false) || (*sys == ru.vent && stack_near(f.at)) {
                continue;
            }
            let (size_in, size_basis) = if let Some((z, b)) = f.sizes.get(sys).filter(|_| ru.drainage.contains(sys)) {
                (*z, b.clone())
            } else if ru.drainage.contains(sys) {
                ru.size_for(sys, &f.words).map_or((0.0, String::new()), |(z, b)| (z, b.to_string()))
            } else {
                (0.0, String::new())
            };
            out.push(Need {
                system: sys.clone(),
                pts: vec![f.at],
                what: format!("fixture {}", f.what),
                size_in,
                segs: Vec::new(),
                size_basis,
                drawn: true,
                exact: false,
            });
        }
    }
    // The branches, grouped where their pieces touch.
    for sys in ru.water.iter().filter(|_| branches) {
        let br: Vec<&MepRun> = runs.iter().filter(|r| &r.system == sys && !is_main(r)).take(MAX_ITEMS).copied().collect();
        let mut group: Vec<usize> = (0..br.len()).collect();
        fn root(g: &[usize], mut i: usize) -> usize {
            // Each parent is a lower index: the walk ends.
            while let Some(&p) = g.get(i) {
                if p >= i {
                    break;
                }
                i = p;
            }
            i
        }
        let touch = |a: &MepRun, b: &MepRun| {
            a.points.iter().any(|p| b.points.windows(2).any(|w| to_segment(*p, w[0], w[1]).0 <= joint))
                || b.points.iter().any(|p| a.points.windows(2).any(|w| to_segment(*p, w[0], w[1]).0 <= joint))
        };
        for i in 0..br.len() {
            for j in i + 1..br.len() {
                let (Some(a), Some(b)) = (br.get(i), br.get(j)) else { continue };
                if touch(a, b) {
                    let (ri, rj) = (root(&group, i), root(&group, j));
                    if let Some(g) = group.get_mut(ri.max(rj)) {
                        *g = ri.min(rj);
                    }
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<&MepRun>> = BTreeMap::new();
        for (i, r) in br.iter().enumerate() {
            groups.entry(root(&group, i)).or_default().push(r);
        }
        for g in groups.values() {
            let pts: Vec<[f64; 2]> = g.iter().flat_map(|r| r.points.iter().copied()).collect();
            if pts.iter().any(|p| near_pipe(sys, *p, joint, true)) {
                continue;
            }
            let size = g.iter().map(|r| r.size_in[0]).fold(0.0, f64::max);
            let segs = g.iter().flat_map(|r| r.points.windows(2).map(|w| [w[0], w[1]])).collect();
            out.push(Need {
                system: sys.clone(),
                pts,
                what: format!("the branches of {} run(s)", g.len()),
                size_in: size,
                segs,
                size_basis: String::new(),
                drawn: true,
                exact: false,
            });
        }
    }
    out
}

/// What [`infer`] laid in.
#[derive(Debug, Default)]
pub(crate) struct Inferred {
    /// The runs, marked [`INFERRED`].
    pub runs: Vec<MepRun>,
    /// The needs met, and those with no main of their system within the rules' reach.
    pub served: usize,
    pub unserved: Vec<String>,
    /// Legs offset clear of a gear's dedicated space.
    pub cleared: usize,
}

/// One piece of a floor's water network: its ends, the run it is of (the template a run laid off
/// it copies), its bottom, and whether it is a main (joined from the rules' reach) or a branch
/// (joined only from the rules' share distance).
struct Piece {
    a: [f64; 2],
    b: [f64; 2],
    run: usize,
    bottom: f64,
    main: bool,
}

/// The corner of two legs from `q` to `p` along the lines `u` and `v`, the longer first.
fn square_corner(q: [f64; 2], p: [f64; 2], u: [f64; 2], v: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (p[0] - q[0], p[1] - q[1]);
    let (du, dv) = (dx * u[0] + dy * u[1], dx * v[0] + dy * v[1]);
    if du.abs() >= dv.abs() { [q[0] + u[0] * du, q[1] + u[1] * du] } else { [q[0] + v[0] * dv, q[1] + v[1] * dv] }
}

/// Each need met from the nearest main or riser of its system on `level` (`mains`), the nearest
/// first, each run laid in joining the network for the next: a main carried on as a main, a branch
/// (and a room's branches once joined) as a branch a need within the rules' share distance takes
/// instead of a line of its own back to the main (one room's fixtures, back-to-back rooms): a need beside a main is teed off it
/// at right angles; one past a main's end has the main carried on along its line to it first
/// (sized as the main), then the branch (its own size, else the rules' fixture branch). Off a
/// riser: along one axis, then the other. Every leg runs square to the building ([`axes`]): one
/// that would run on a slant (off a pipe drawn on one) is laid as two legs along its lines
/// ([`FillRules::square_deg`]). A branch run off another branch is shared no further. Laid at the main's height. Each run marked
/// [`INFERRED`] with its basis; a need farther than the rules' reach is left, listed. A run is
/// not laid where it would run along a pipe of its system already on the floor (`along`: all its
/// pipe, drawn or filled in) or laid before it: that stretch is that pipe.
pub(crate) fn infer(level: &str, mains: &[&MepRun], along: &[&MepRun], needs: Vec<Need>, upf: f64, ru: &FillRules) -> Inferred {
    infer_clear(level, mains, along, needs, upf, ru, &[])
}

/// [`infer`], each filled-in leg that would pass through a gear's dedicated space (`keep`, below
/// its top) offset clear of it ([`FillRules::gear_clear_ft`]), its basis saying so.
pub(crate) fn infer_clear(
    level: &str,
    mains: &[&MepRun],
    along: &[&MepRun],
    needs: Vec<Need>,
    upf: f64,
    ru: &FillRules,
    keep: &[KeepOut],
) -> Inferred {
    let mut out = Inferred::default();
    if !(upf.is_finite() && upf > 0.0) {
        return out;
    }
    let reach = ru.reach_ft.max(0.0) * upf;
    let joint = ru.joint_ft.max(0.0) * upf;
    let share = ru.share_ft.max(0.0) * upf;
    // The building's lines, from the floor's pipe.
    let (line_u, line_v) = axes(along.iter().chain(mains.iter()).copied());
    let square = ru.square_deg.max(0.0);
    let mut by_sys: BTreeMap<&str, Vec<Need>> = BTreeMap::new();
    for n in needs {
        if let Some(sys) = ru.filled().find(|s| **s == n.system) {
            by_sys.entry(sys.as_str()).or_default().push(n);
        }
    }
    for (sys, mut left) in by_sys {
        let mut templates: Vec<MepRun> = mains.iter().filter(|r| r.system == sys).take(MAX_ITEMS).map(|r| (*r).clone()).collect();
        // A horizontal off a riser sits at the level's mains' height.
        let main_bottom = templates
            .iter()
            .filter(|r| r.top_ft.is_none() && r.points.len() >= 2)
            .find_map(|r| r.bottoms_ft.first().copied())
            .or_else(|| templates.iter().find_map(|r| r.bottoms_ft.first().copied()))
            .unwrap_or(0.0);
        let mut there: Vec<[[f64; 2]; 2]> = segments(along.iter().copied().filter(|r| r.system == sys));
        let mut net: Vec<Piece> = Vec::new();
        for (i, r) in templates.iter().enumerate() {
            match r.points.as_slice() {
                [] => {}
                [p] => net.push(Piece { a: *p, b: *p, run: i, bottom: main_bottom, main: true }),
                pts => {
                    for (k, w) in pts.windows(2).enumerate() {
                        let bottom = r.bottoms_ft.get(k).or(r.bottoms_ft.last()).copied().unwrap_or(main_bottom);
                        net.push(Piece { a: w[0], b: w[1], run: i, bottom, main: true });
                    }
                }
            }
        }
        while !left.is_empty() && net.len() < MAX_ITEMS {
            // The need nearest the network, and where it joins.
            let mut best: Option<(f64, usize, [f64; 2], [f64; 2], usize, f64)> = None;
            for (ni, n) in left.iter().enumerate() {
                for p in &n.pts {
                    for (pi, s) in net.iter().enumerate() {
                        let (d, q, u) = to_segment(*p, s.a, s.b);
                        if d <= if s.main { reach } else { share } && best.as_ref().is_none_or(|b| d < b.0) {
                            best = Some((d, ni, *p, q, pi, u));
                        }
                    }
                }
            }
            let Some((_, ni, p, q, pi, u)) = best else { break };
            let need = left.swap_remove(ni);
            let Some(piece) = net.get(pi) else { break };
            let (run, bottom, off_main) = (piece.run, piece.bottom, piece.main);
            let (dx, dy) = (piece.b[0] - piece.a[0], piece.b[1] - piece.a[1]);
            let l = dx.hypot(dy);
            // Past a main's end: carried on along its line to opposite the need. Off a riser:
            // along the longer axis first.
            let corner = if l <= 1e-9 {
                if (p[0] - q[0]).abs() >= (p[1] - q[1]).abs() { [p[0], q[1]] } else { [q[0], p[1]] }
            } else if u <= 1e-9 || u >= 1.0 - 1e-9 {
                let d = if u >= 0.5 { [dx / l, dy / l] } else { [-dx / l, -dy / l] };
                let e = (p[0] - q[0]) * d[0] + (p[1] - q[1]) * d[1];
                if e > joint { [q[0] + d[0] * e, q[1] + d[1] * e] } else { q }
            } else {
                q
            };
            // Square to the building: legs off its lines (off a pipe drawn on a slant) are two
            // that run along them.
            let squared = off_square(q, corner, line_u) > square || off_square(corner, p, line_u) > square;
            let corner = if squared { square_corner(q, p, line_u, line_v) } else { corner };
            let Some(t) = templates.get(run).cloned() else { break };
            let lay = |pts: Vec<[f64; 2]>, size: [f64; 2], basis: String| {
                let mut c = t.clone();
                c.points = pts;
                c.bottoms_ft = vec![bottom];
                c.size_in = size;
                c.level = level.to_string();
                c.top_ft = None;
                c.objects.clear();
                c.id.clear();
                c.reviewed = false;
                c.edited_by.clear();
                c.slope_in_per_ft = 0.0;
                c.height_source = INFERRED.into();
                super::provenance::set_run(&mut c, Made::Inferred, basis.clone());
                c.size_source = basis;
                c
            };
            // A leg to a known drain connection is laid however short (down to the rules' exact
            // joint): it is the fixture's arm.
            let tie = if need.exact { (ru.exact_joint_in.max(0.0) / 12.0 * upf).min(joint) } else { joint };
            let gap = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]) > tie;
            let size = if need.size_in > 0.0 { need.size_in } else { ru.branch_size_in };
            // Never larger than the run it leaves (its largest side), where the rules say so.
            let leaves = t.size_in[0].max(t.size_in[1]);
            let cut = !ru.branch_within_run_basis.is_empty() && leaves.is_finite() && leaves > 0.0 && size > leaves + 1e-9;
            let (size, cut) = if cut {
                (leaves, format!("; {size}\" cut down to the {} it leaves: {}", size_words(t.size_in), ru.branch_within_run_basis))
            } else {
                (size, String::new())
            };
            let branch = |what: &str| {
                let sq = if squared { format!("; {}", ru.square_basis) } else { String::new() };
                let sq = format!("{cut}{sq}");
                if ru.drainage.iter().any(|d| d == sys) {
                    let size = if need.size_basis.is_empty() { String::new() } else { format!("; size: {}", need.size_basis) };
                    format!("inferred: {} ({sys} branch to {what}{size}){sq}", ru.drain_basis)
                } else {
                    format!("inferred: {} ({sys} branch to {what}){sq}", ru.branch_basis)
                }
            };
            // (Each run, and whether it is a main: off a branch, both legs are the branch.)
            let mut laid: Vec<(MepRun, bool)> = Vec::new();
            if gap(q, corner) {
                // A main is carried on only to what a document draws, where the rules say so; off
                // a riser to a fixture's drain connection, the leg is the fixture's arm.
                laid.push(if off_main && !squared && (need.drawn || !ru.main_to_drawn_only) && !(need.exact && l <= 1e-9) {
                    let (carry, at) =
                        if ru.carry_at_need_size { ([size, 0.0], format!(" at its size, {size}\"{cut}")) } else { (t.size_in, String::new()) };
                    (lay(vec![q, corner], carry, format!("inferred: {} ({sys} main carried on to {}{at})", ru.main_basis, need.what)), true)
                } else {
                    (lay(vec![q, corner], [size, 0.0], branch(&need.what)), false)
                });
            }
            if gap(corner, p) {
                laid.push((lay(vec![corner, p], [size, 0.0], branch(&need.what)), false));
            }
            for (mut r, main) in laid {
                // Not through a panel's dedicated space: offset past it, as the field runs it.
                if let [a, b] = r.points.as_slice()
                    && let Some((path, what)) = clear_of_gear(*a, *b, bottom, keep, ru.gear_clear_ft.max(0.0) * upf)
                {
                    r.points = path;
                    r.bottoms_ft = vec![bottom; r.points.len().saturating_sub(1)];
                    r.size_source = format!("{}; offset clear of {what}'s dedicated space: {}", r.size_source, ru.gear_clear_basis);
                    out.cleared += 1;
                }
                // A branch another need may share is one teed off a main: a need served off a
                // branch is the last on it (no fixture-to-fixture chain across rooms).
                if r.points.len() >= 2 {
                    if off_main {
                        for w in r.points.windows(2) {
                            net.push(Piece { a: w[0], b: w[1], run: templates.len(), bottom, main });
                        }
                    }
                    templates.push(r.clone());
                }
                // Only the stretches no pipe of its system already runs along.
                for (pts, bottoms) in clip_off(&r.points, &r.bottoms_ft, &there, ru, upf, tie.max(1e-9)) {
                    let mut c = r.clone();
                    c.points = pts;
                    c.bottoms_ft = bottoms;
                    there.extend(c.points.windows(2).map(|w| [w[0], w[1]]));
                    out.runs.push(c);
                }
            }
            // A room's branches, joined now: a branch the next need may take.
            for [a, b] in need.segs.iter().take(MAX_ITEMS) {
                net.push(Piece { a: *a, b: *b, run, bottom, main: false });
            }
            out.served += 1;
        }
        out.unserved.extend(left.iter().take(MAX_LISTED).map(|n| format!("{sys} for {}", n.what)));
    }
    out
}

/// A run's size in words: `12x8"` (width × height), `6"` (round).
fn size_words(z: [f64; 2]) -> String {
    if z[1] > 0.0 { format!("{}x{}\"", z[0], z[1]) } else { format!("{}\"", z[0]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ru() -> FillRules {
        rules()
    }

    /// A made-up run (feet, upf 12).
    fn run(system: &str, level: &str, pts: &[[f64; 2]]) -> MepRun {
        MepRun {
            system: system.into(),
            level: level.into(),
            points: pts.iter().map(|p| [p[0] * 12.0, p[1] * 12.0]).collect(),
            size_in: [2.0, 0.0],
            bottoms_ft: vec![9.0; pts.len().saturating_sub(1).max(1)],
            objects: vec!["1A".into()],
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "default".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: "P-91".into(),
            slope_in_per_ft: 0.0,
            made: Default::default(),
            basis: String::new(),
            corrections: Vec::new(),
            storey_points: Default::default(),
        }
    }

    fn rect(words: &str, x: f64, y: f64, w: f64, h: f64, label: &str) -> AreaRoom {
        AreaRoom {
            words: words.split_whitespace().map(str::to_string).collect(),
            outline: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].iter().map(|(a, b)| [a * 12.0, b * 12.0]).collect(),
            label: label.into(),
        }
    }

    /// A floor at `(x0, y0)`: `n` 12' x 15' rooms along a 5' corridor; `commons`: the rooms of
    /// the row replaced by one atrium on this floor.
    fn floor(x0: f64, y0: f64, n: usize, typ: &str, commons: std::ops::Range<usize>) -> Vec<AreaRoom> {
        let mut v: Vec<AreaRoom> =
            (0..n).filter(|i| !commons.contains(i)).map(|i| rect(typ, x0 + 12.0 * i as f64, y0 + 5.0, 12.0, 15.0, &format!("{typ} {i}"))).collect();
        if !commons.is_empty() {
            let (a, b) = (commons.start as f64, commons.end as f64);
            v.push(rect("ATRIUM", x0 + 12.0 * a, y0, 12.0 * (b - a), 20.0, "ATRIUM"));
            // The corridor stops at the atrium.
            v.push(rect("CORRIDOR", x0, y0, 12.0 * a, 5.0, "CORRIDOR W"));
            v.push(rect("CORRIDOR", x0 + 12.0 * b, y0, 12.0 * (n as f64 - b), 5.0, "CORRIDOR E"));
        } else {
            v.push(rect("CORRIDOR", x0, y0, 12.0 * n as f64, 5.0, "CORRIDOR"));
        }
        v
    }

    fn ft(r: &MepRun) -> f64 {
        r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / 12.0
    }

    #[test]
    fn a_floor_takes_the_mains_of_the_floor_below_only_over_the_area_its_rooms_stack_on() {
        // Floor 1 (drawn 400' east): guest rooms 0-3 and 7-9, an atrium under rooms 4-6 of floor 2.
        let below = floor(400.0, 0.0, 10, "STUDIO", 4..7);
        let mine = floor(0.0, 0.0, 10, "STUDIO", 0..0);
        // Floor 1's corridor main the whole length (through the atrium), and a room branch.
        let runs = vec![run("CW", "Level 1", &[[401.0, 2.5], [519.0, 2.5]]), run("CW", "Level 1", &[[403.0, 8.0], [403.0, 12.0]])];
        let src = Source { level: "Level 1".into(), rooms: below, runs };
        let d = derive(&mine, "Level 2", &[src], 12.0, &ru()).expect("derived");
        assert_eq!(d.from, "Level 1");
        // 10 guest rooms + the corridor here; 7 guest rooms stack (the corridor here is one room,
        // floor 1's are two: neither of those is the same place).
        assert_eq!(d.rooms, 11);
        assert_eq!(d.stacked, 7, "{:?}", d.unstacked);
        assert!(d.unstacked.iter().any(|l| l == "STUDIO 5"), "{:?}", d.unstacked);
        // The main copied where the corridor stacks on the corridor: x 1..48 and 84..119, not over the atrium.
        let mut spans: Vec<(f64, f64)> = d.runs.iter().map(|r| (r.points[0][0] / 12.0, r.points.last().unwrap()[0] / 12.0)).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert!((spans[0].0 - 1.0).abs() < 0.01 && (spans[0].1 - 48.0).abs() <= 1.0, "{spans:?}");
        assert!((spans[1].0 - 84.0).abs() <= 1.0 && (spans[1].1 - 119.0).abs() < 0.01, "{spans:?}");
        for r in &d.runs {
            assert_eq!(provenance(r), DERIVED);
            assert_eq!(r.level, "Level 2");
            assert!(r.size_source.contains("derived from Level 1"), "{}", r.size_source);
            assert!(r.objects.is_empty(), "a copy was read from no plan object");
            assert_eq!(r.bottoms_ft.len(), r.points.len() - 1);
            assert_eq!(r.points.len(), 2, "a straight stretch is one segment: {:?}", r.points);
        }
        // The room's own branch is no main.
        assert!(d.runs.iter().all(|r| ft(r) > 10.0));
    }

    #[test]
    fn a_floor_is_derived_from_the_first_source_with_rooms_and_none_without_like_rooms() {
        let mine = floor(0.0, 0.0, 6, "SUITE", 0..0);
        let empty = Source { level: "Level 9".into(), rooms: Vec::new(), runs: vec![run("CW", "Level 9", &[[0.0, 0.0], [10.0, 0.0]])] };
        let other = Source {
            level: "Level 3".into(),
            rooms: floor(300.0, 0.0, 6, "STUDIO", 0..0),
            runs: vec![run("CW", "Level 3", &[[301.0, 2.5], [371.0, 2.5]]), run("CW", "Level 3", &[[301.0, 10.0], [371.0, 10.0]])],
        };
        // The first has no rooms: the next is used. Its guest rooms are of another type: only the
        // corridor stacks, and only the corridor's main is copied, not the one through the rooms.
        let d = derive(&mine, "Level 2", &[empty, other], 12.0, &ru()).expect("the corridors lay over");
        assert_eq!(d.from, "Level 3");
        assert_eq!((d.stacked, d.rooms), (1, 7));
        assert_eq!(d.runs.len(), 1, "{:?}", d.runs.iter().map(|r| &r.points).collect::<Vec<_>>());
        assert!((d.runs[0].points[0][1] / 12.0 - 2.5).abs() < 1e-6);
        // No like rooms at all: nothing lays the plans over each other.
        let lone = Source { level: "Level 3".into(), rooms: vec![rect("STAIR", 0.0, 0.0, 10.0, 20.0, "S")], runs: Vec::new() };
        assert!(derive(&mine, "Level 2", &[lone], 12.0, &ru()).is_none());
        assert!(derive(&[], "Level 2", &[], 12.0, &ru()).is_none());
    }

    #[test]
    fn a_filled_in_branch_is_offset_past_a_panels_dedicated_space_not_through_it() {
        let r = ru();
        let main = run("CW", "Level 2", &[[0.0, 2.5], [48.0, 2.5]]);
        let mains = vec![&main];
        // The fixture's tee (x 20, from the main at y 2.5 up to y 30) would cross a panel set in
        // the wall at y 15 (a foot wide, 4 in deep), its top at 6.5 ft: dedicated to 12.5 ft.
        let fixtures = vec![Fixture {
            at: [20.0 * 12.0, 30.0 * 12.0],
            what: "P-91".into(),
            lines: vec!["CW".into()],
            words: String::new(),
            sizes: BTreeMap::new(),
        }];
        let panel = KeepOut { min: [19.6 * 12.0, 15.0 * 12.0], max: [20.6 * 12.0, 15.33 * 12.0], top_ft: 12.5, what: "PNL-9".into() };
        let n = needs(&mains, &fixtures, 15.0, 12.0, &r, true);
        let inf = infer_clear("Level 2", &mains, &mains, n.clone(), 12.0, &r, std::slice::from_ref(&panel));
        assert_eq!(inf.cleared, 1, "{:?}", inf.runs);
        let tee = inf.runs.iter().find(|t| t.size_source.contains("offset clear")).expect("the tee");
        // Teed off the main beside the panel (its nearer side, 0.4 ft off the tee's line, plus
        // the clearance: the jog along the main is the main, not laid again), up past it, and
        // across to the fixture.
        let pts: Vec<[f64; 2]> = tee.points.iter().map(|p| [p[0] / 12.0, p[1] / 12.0]).collect();
        let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6;
        let x = 19.6 - r.gear_clear_ft;
        assert_eq!(pts.len(), 3, "{pts:?}");
        assert!(near(pts[0], [x, 2.5]) && near(pts[1], [x, 30.0]) && near(pts[2], [20.0, 30.0]), "{pts:?}");
        assert!(tee.points.windows(2).all(|w| !crosses_box(w[0], w[1], panel.min, panel.max)));
        assert_eq!(tee.bottoms_ft.len(), 2);
        assert!(tee.size_source.contains("offset clear of PNL-9's dedicated space") && tee.size_source.contains("110.26(E)"), "{}", tee.size_source);
        // Over the dedicated space's top, it runs straight.
        let high = KeepOut { top_ft: 9.0, ..panel.clone() };
        let inf = infer_clear("Level 2", &mains, &mains, n, 12.0, &r, &[high]);
        assert_eq!(inf.cleared, 0);
        assert!(!inf.runs.is_empty() && inf.runs.iter().all(|t| t.points.len() == 2), "{:?}", inf.runs);
        // Hostile boxes and legs: nothing to clear.
        assert!(clear_of_gear([0.0, 0.0], [0.0, 0.0], 1.0, std::slice::from_ref(&panel), 6.0).is_none());
        assert!(clear_of_gear([f64::NAN, 0.0], [10.0, 0.0], 1.0, &[panel], f64::INFINITY).is_none());
    }

    #[test]
    fn a_fixture_with_no_water_in_reach_is_teed_off_the_nearest_main_and_a_main_carried_on_past_its_end() {
        let r = ru();
        let main = {
            let mut m = run("CW", "Level 2", &[[0.0, 2.5], [48.0, 2.5]]);
            m.height_source = DERIVED.into();
            m
        };
        let mains = vec![&main];
        // Beside the main (x 20): straight across. Past its end (x 70): the main on to x 70, then
        // the branch. Out of reach (x 400): left, listed.
        let fixtures = vec![
            Fixture {
                at: [20.0 * 12.0, 30.0 * 12.0],
                what: "P-91".into(),
                lines: vec!["CW".into(), "SAN".into()],
                words: String::new(),
                sizes: BTreeMap::new(),
            },
            Fixture {
                at: [70.0 * 12.0, 30.0 * 12.0],
                what: "P-92".into(),
                lines: vec!["CW".into(), "HW".into()],
                words: String::new(),
                sizes: BTreeMap::new(),
            },
            Fixture { at: [400.0 * 12.0, 30.0 * 12.0], what: "P-93".into(), lines: vec!["CW".into()], words: String::new(), sizes: BTreeMap::new() },
        ];
        let n = needs(&mains, &fixtures, 15.0, 12.0, &r, true);
        // CW for all three (none within 15 ft), HW for the second, the first's waste.
        assert_eq!(n.len(), 5, "{n:?}");
        let inf = infer("Level 2", &mains, &mains, n, 12.0, &r);
        assert_eq!(inf.served, 2);
        assert_eq!(inf.unserved.len(), 3, "{:?}", inf.unserved);
        assert!(inf.unserved.iter().any(|u| u.contains("SAN")), "no waste pipe on the floor: {:?}", inf.unserved);
        assert!(inf.unserved.iter().any(|u| u.contains("HW")), "no HW main on the floor: {:?}", inf.unserved);
        assert!(inf.unserved.iter().any(|u| u.contains("P-93")), "{:?}", inf.unserved);
        for x in &inf.runs {
            assert_eq!(provenance(x), INFERRED);
            assert!(x.size_source.starts_with("inferred: "), "{}", x.size_source);
            assert_eq!(x.bottoms_ft, vec![9.0], "at the main's height");
            assert!(x.objects.is_empty());
        }
        // The tee: (20, 2.5) to (20, 30), the rules' branch size.
        let tee = inf.runs.iter().find(|x| (x.points[0][0] / 12.0 - 20.0).abs() < 1e-6).expect("the tee");
        assert!((tee.points[0][1] / 12.0 - 2.5).abs() < 1e-6 && (tee.points[1][1] / 12.0 - 30.0).abs() < 1e-6, "{:?}", tee.points);
        assert!((tee.size_in[0] - r.branch_size_in).abs() < 1e-9);
        // The main carried on from its end (48) to 70 at the main's size, then the branch.
        let on = inf.runs.iter().find(|x| x.size_source.contains("main carried on")).expect("the main carried on");
        assert!((on.points[0][0] / 12.0 - 48.0).abs() < 1e-6 && (on.points[1][0] / 12.0 - 70.0).abs() < 1e-6, "{:?}", on.points);
        assert!((on.size_in[0] - 2.0).abs() < 1e-9);
        assert_eq!(inf.runs.len(), 3);
        // A fixture with water in reach needs nothing.
        let near = vec![Fixture {
            at: [20.0 * 12.0, 10.0 * 12.0],
            what: "P-94".into(),
            lines: vec!["CW".into()],
            words: String::new(),
            sizes: BTreeMap::new(),
        }];
        assert!(needs(&mains, &near, 15.0, 12.0, &r, true).is_empty());
    }

    #[test]
    fn a_rooms_branches_joined_to_no_main_are_run_to_it_once_and_the_next_room_tees_off_that() {
        let r = ru();
        let mut main = run("CW", "Level 2", &[[0.0, 2.5], [24.0, 2.5]]);
        main.height_source = DERIVED.into();
        // Two rooms' branches past the main's end, each two joined runs; a third touching the main.
        let b1 = run("CW", "Level 2", &[[40.0, 6.0], [40.0, 12.0]]);
        let b1b = run("CW", "Level 2", &[[40.0, 12.0], [44.0, 12.0]]);
        let b2 = run("CW", "Level 2", &[[60.0, 6.0], [60.0, 12.0]]);
        let mut b3 = run("CW", "Level 2", &[[10.0, 2.5], [10.0, 9.0]]);
        b3.size_in = [0.75, 0.0];
        let all = vec![&main, &b1, &b1b, &b2, &b3];
        // A floor with a water plan: its rooms' branches are its own to join.
        assert!(needs(&all, &[], 15.0, 12.0, &r, false).is_empty());
        let n = needs(&all, &[], 15.0, 12.0, &r, true);
        assert_eq!(n.len(), 2, "{n:?}");
        assert!(n.iter().any(|x| x.what == "the branches of 2 run(s)"));
        let inf = infer("Level 2", &[&main], &all, n, 12.0, &r);
        assert_eq!(inf.served, 2);
        // Main on 24 → 40, tee to (40, 6); then 40 → 60 on, tee to (60, 6): the second carries the
        // first's extension on, not a second line beside it.
        let on: Vec<(f64, f64)> =
            inf.runs.iter().filter(|x| x.size_source.contains("main carried on")).map(|x| (x.points[0][0] / 12.0, x.points[1][0] / 12.0)).collect();
        assert_eq!(on, vec![(24.0, 40.0), (40.0, 60.0)], "{:?}", inf.runs.iter().map(|x| &x.points).collect::<Vec<_>>());
        let total: f64 = inf.runs.iter().map(ft).sum();
        assert!((total - (16.0 + 3.5 + 20.0 + 3.5)).abs() < 1e-6, "{total}");
    }

    #[test]
    fn fixtures_of_one_room_share_one_branch_and_a_room_beside_a_joined_one_takes_its_pipes() {
        let r = ru();
        let mut main = run("CW", "Level 2", &[[0.0, 2.5], [100.0, 2.5]]);
        main.height_source = DERIVED.into();
        // A lavatory and a tub 3' apart, 20' from the main: one line from the main to the first,
        // the second teed off it (not a second line beside it).
        let fixtures = vec![
            Fixture { at: [40.0 * 12.0, 22.5 * 12.0], what: "P-91".into(), lines: vec!["CW".into()], words: String::new(), sizes: BTreeMap::new() },
            Fixture { at: [43.0 * 12.0, 22.5 * 12.0], what: "P-92".into(), lines: vec!["CW".into()], words: String::new(), sizes: BTreeMap::new() },
        ];
        let n = needs(&[&main], &fixtures, 15.0, 12.0, &r, true);
        assert_eq!(n.len(), 2);
        let inf = infer("Level 2", &[&main], &[&main], n, 12.0, &r);
        assert_eq!(inf.served, 2);
        let total: f64 = inf.runs.iter().map(ft).sum();
        assert!(
            (total - (20.0 + 3.0)).abs() < 1e-6,
            "one 20' line and a 3' stub: {total} {:?}",
            inf.runs.iter().map(|x| &x.points).collect::<Vec<_>>()
        );
        assert!(inf.runs.iter().all(|x| !x.size_source.contains("main carried on")), "a stub off a branch is the branch");
        // Two rooms' branches back to back 2' apart, 30' from the main: the second takes the first's pipes.
        let a = run("HW", "Level 2", &[[60.0, 32.5], [60.0, 40.0]]);
        let b = run("HW", "Level 2", &[[62.0, 33.0], [62.0, 40.0]]);
        let mut hmain = run("HW", "Level 2", &[[0.0, 2.5], [100.0, 2.5]]);
        hmain.height_source = DERIVED.into();
        let n = needs(&[&hmain, &a, &b], &[], 15.0, 12.0, &r, true);
        assert_eq!(n.len(), 2, "{n:?}");
        let inf = infer("Level 2", &[&hmain], &[&hmain, &a, &b], n, 12.0, &r);
        assert_eq!(inf.served, 2);
        let total: f64 = inf.runs.iter().map(ft).sum();
        assert!((total - (30.0 + 2.0)).abs() < 1e-6, "{total} {:?}", inf.runs.iter().map(|x| &x.points).collect::<Vec<_>>());
    }

    #[test]
    fn a_row_of_fixtures_branches_square_off_the_main_with_no_chain_from_fixture_to_fixture() {
        let r = ru();
        let mut main = run("HW", "Level 2", &[[0.0, 2.5], [100.0, 2.5]]);
        main.height_source = DERIVED.into();
        // Five fixtures 6' apart along a row of rooms, 20-22' off the corridor main: each within
        // the rules' share of the one before it.
        let names = ["P-91", "P-92", "P-93", "P-94", "P-95"];
        let fixtures: Vec<Fixture> = names
            .iter()
            .enumerate()
            .map(|(i, w)| Fixture {
                at: [(20.0 + 6.0 * i as f64) * 12.0, if i % 2 == 0 { 22.5 } else { 24.5 } * 12.0],
                what: (*w).into(),
                lines: vec!["HW".into()],
                words: String::new(),
                sizes: BTreeMap::new(),
            })
            .collect();
        let n = needs(&[&main], &fixtures, 15.0, 12.0, &r, true);
        let inf = infer("Level 2", &[&main], &[&main], n, 12.0, &r);
        assert_eq!(inf.served, 5);
        let pts = |x: &MepRun| x.points.iter().map(|p| (p[0] / 12.0, p[1] / 12.0)).collect::<Vec<_>>();
        let all: Vec<_> = inf.runs.iter().map(pts).collect();
        let square = |x: &MepRun| x.points.windows(2).all(|w| (w[1][0] - w[0][0]).abs() < 1e-6 || (w[1][1] - w[0][1]).abs() < 1e-6);
        assert!(inf.runs.iter().all(square), "every leg along the building's lines: {all:?}");
        // Each fixture's line joins the main, or the line of a fixture that joins the main: never
        // a fixture whose own line comes off a third's.
        let on = |p: [f64; 2], x: &MepRun| x.points.windows(2).any(|w| to_segment(p, w[0], w[1]).0 < 1e-6);
        let host = |name: &str| -> Option<String> {
            let mine: Vec<&MepRun> = inf.runs.iter().filter(|x| x.size_source.contains(&format!("to fixture {name})"))).collect();
            let start = mine
                .iter()
                .map(|x| x.points[0])
                .find(|p| !mine.iter().any(|y| y.points.last().is_some_and(|e| (e[0] - p[0]).hypot(e[1] - p[1]) < 1e-6)))?;
            if on(start, &main) {
                return Some("main".into());
            }
            names
                .iter()
                .find(|o| **o != name && inf.runs.iter().any(|x| x.size_source.contains(&format!("to fixture {o})")) && on(start, x)))
                .map(|o| o.to_string())
        };
        for name in names {
            let h = host(name).unwrap_or_default();
            assert!(h == "main" || host(&h).as_deref() == Some("main"), "{name} comes off {h}, which comes off {:?}: {all:?}", host(&h));
        }
        // Off a room's branch drawn on a slant: two legs along the building's lines, not a tee
        // square to the slant.
        let mut slant = run("CW", "Level 2", &[[0.0, 0.0], [10.0, 5.0]]);
        slant.height_source = DERIVED.into();
        let main2 = run("CW", "Level 2", &[[-40.0, -20.0], [60.0, -20.0]]);
        let f =
            [Fixture { at: [24.0 * 12.0, 24.0 * 12.0], what: "P-96".into(), lines: vec!["CW".into()], words: String::new(), sizes: BTreeMap::new() }];
        let n = needs(&[&slant], &f, 15.0, 12.0, &r, true);
        let inf = infer("Level 2", &[&slant], &[&slant, &main2], n, 12.0, &r);
        assert_eq!(inf.served, 1);
        assert!(inf.runs.iter().all(square), "{:?}", inf.runs.iter().map(pts).collect::<Vec<_>>());
        assert!(inf.runs.iter().all(|x| x.size_source.contains("square to the building")), "the basis says so");
    }

    #[test]
    fn a_runs_provenance_is_the_first_word_of_its_height_source() {
        let mut r = run("CW", "Level 2", &[[0.0, 0.0], [1.0, 0.0]]);
        for (h, p) in [
            ("derived", DERIVED),
            ("derived (capped under the floor above)", DERIVED),
            ("Inferred", INFERRED),
            ("inferred (capped under the floor above)", INFERRED),
            ("default", DRAWN),
            ("tag", DRAWN),
            ("", DRAWN),
            ("derivedish", DRAWN),
            ("below slab: company default", DRAWN),
        ] {
            r.height_source = h.into();
            assert_eq!(provenance(&r), p, "{h}");
        }
    }

    #[test]
    fn a_piece_is_not_laid_where_a_pipe_of_its_system_already_runs_and_a_tee_or_crossing_is_not_along() {
        let r = ru();
        let mut main = run("CW", "Level 2", &[[0.0, 2.5], [48.0, 2.5]]);
        main.height_source = DERIVED.into();
        // A drawn pipe up from the main to 25 ft; the fixture's need came from the main alone.
        let up = run("CW", "Level 2", &[[20.0, 2.5], [20.0, 25.0]]);
        let fixtures = vec![Fixture {
            at: [20.0 * 12.0, 30.0 * 12.0],
            what: "P-91".into(),
            lines: vec!["CW".into()],
            words: String::new(),
            sizes: BTreeMap::new(),
        }];
        let n = needs(&[&main], &fixtures, 15.0, 12.0, &r, true);
        assert_eq!(n.len(), 1);
        let inf = infer("Level 2", &[&main], &[&main, &up], n, 12.0, &r);
        assert_eq!(inf.served, 1);
        // Only the 5 ft past the drawn pipe is laid.
        let total: f64 = inf.runs.iter().map(ft).sum();
        assert!((total - 5.0).abs() < 0.3, "{total} {:?}", inf.runs.iter().map(|x| &x.points).collect::<Vec<_>>());
        assert!(inf.runs.iter().all(|x| provenance(x) == INFERRED));
        // Beside it 3 in off: along. A tee off it and a crossing: not.
        let seg = [[[0.0, 0.0], [120.0, 0.0]]];
        assert!(open_parts([12.0, 3.0], [96.0, 3.0], &seg, 6.0, 0.26, 3.0).is_empty());
        assert_eq!(open_parts([60.0, 0.0], [60.0, 120.0], &seg, 6.0, 0.26, 3.0), vec![(0.0, 1.0)]);
        assert_eq!(open_parts([60.0, -60.0], [60.0, 60.0], &seg, 6.0, 0.26, 3.0), vec![(0.0, 1.0)]);
        // Carried on past its end: not along; half over it: the other half is laid.
        assert_eq!(open_parts([120.0, 0.0], [240.0, 0.0], &seg, 6.0, 0.26, 3.0), vec![(0.0, 1.0)]);
        let half = open_parts([60.0, 0.0], [180.0, 0.0], &seg, 6.0, 0.26, 3.0);
        assert_eq!(half.len(), 1);
        assert!((half[0].0 - 0.5).abs() < 0.03 && (half[0].1 - 1.0).abs() < 1e-12, "{half:?}");
        // A polyline clipped in its middle is two pieces, each at its segment's bottom.
        let pts = [[0.0, 24.0], [60.0, 24.0], [60.0, 180.0]];
        let over = [[[-6.0, 24.0], [30.0, 24.0]], [[60.0, 60.0], [60.0, 120.0]]];
        let parts = clip_off(&pts, &[8.0, 9.0], &over, &r, 12.0, 1.0);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!((parts[0].0[0][0] - 30.0).abs() < 3.1 && parts[0].0.len() == 3 && parts[0].1 == vec![8.0, 9.0], "{parts:?}");
        assert!((parts[1].0[0][1] - 120.0).abs() < 3.1 && parts[1].1 == vec![9.0], "{parts:?}");
    }

    #[test]
    fn a_derived_main_is_cut_where_a_drawn_pipe_of_its_system_runs_along_it_on_its_floor() {
        let r = ru();
        let mut d = run("CW", "Level 2", &[[0.0, 2.5], [40.0, 2.5]]);
        d.height_source = DERIVED.into();
        let drawn = run("CW", "Level 2", &[[10.0, 2.6], [20.0, 2.6]]);
        let other_floor = run("CW", "Level 3", &[[0.0, 2.5], [40.0, 2.5]]);
        let other_sys = run("HW", "Level 2", &[[0.0, 2.5], [40.0, 2.5]]);
        let mut runs = vec![d, drawn, other_floor, other_sys];
        let cut = clip_derived(&mut runs, 12.0, &r);
        assert!((cut - 10.0).abs() < 0.6, "{cut}");
        let derived: Vec<&MepRun> = runs.iter().filter(|x| provenance(x) == DERIVED).collect();
        assert_eq!(derived.len(), 2, "{:?}", derived.iter().map(|x| &x.points).collect::<Vec<_>>());
        assert!(derived.iter().all(|x| x.level == "Level 2" && x.system == "CW"));
        assert_eq!(runs.len(), 5, "the drawn ones stay as they are");
        // Nothing derived: nothing changes.
        let mut plain = vec![run("CW", "Level 2", &[[0.0, 0.0], [5.0, 0.0]])];
        assert_eq!(clip_derived(&mut plain, 12.0, &r), 0.0);
        assert_eq!(plain.len(), 1);
    }

    #[test]
    fn a_pipe_at_the_edge_of_reach_is_not_counted_on() {
        let r = ru();
        let main = run("HW", "Level 2", &[[0.0, 0.0], [40.0, 0.0]]);
        let at = |y: f64| {
            vec![Fixture { at: [20.0 * 12.0, y * 12.0], what: "P-95".into(), lines: vec!["HW".into()], words: String::new(), sizes: BTreeMap::new() }]
        };
        assert_eq!(needs(&[&main], &at(14.8), 15.0, 12.0, &r, false).len(), 1);
        assert!(needs(&[&main], &at(13.5), 15.0, 12.0, &r, false).is_empty());
    }

    #[test]
    fn a_main_the_source_floor_draws_twice_is_copied_once() {
        let below = floor(400.0, 0.0, 6, "STUDIO", 0..0);
        let mine = floor(0.0, 0.0, 6, "STUDIO", 0..0);
        // The corridor main, and the same main again 3 in off along half of it (a second view).
        let runs = vec![run("CW", "Level 1", &[[401.0, 2.5], [471.0, 2.5]]), run("CW", "Level 1", &[[431.0, 2.75], [466.0, 2.75]])];
        let d = derive(&mine, "Level 2", &[Source { level: "Level 1".into(), rooms: below, runs }], 12.0, &ru()).expect("derived");
        let total: f64 = d.runs.iter().map(ft).sum();
        assert!((total - 70.0).abs() < 0.6, "one main, not one and a half: {total} {:?}", d.runs.iter().map(|r| &r.points).collect::<Vec<_>>());
    }

    #[test]
    fn a_fixtures_waste_and_vent_are_run_to_the_nearest_pipe_at_the_codes_size_and_a_stack_vents_it() {
        let r = ru();
        // A drawn floor: its waste main along y 2.5, a vent main along y 0; a water closet 25 ft off.
        let san = run("SAN", "Level 3", &[[0.0, 2.5], [60.0, 2.5]]);
        let vent = run("V", "Level 3", &[[0.0, 0.0], [60.0, 0.0]]);
        let wc = Fixture {
            at: [30.0 * 12.0, 27.5 * 12.0],
            what: "P-91".into(),
            lines: vec!["SAN".into(), "V".into()],
            words: "P-91 WATER CLOSET floor mounted".into(),
            sizes: BTreeMap::new(),
        };
        let all = vec![&san, &vent];
        let n = needs(&all, std::slice::from_ref(&wc), 15.0, 12.0, &r, false);
        assert_eq!(n.len(), 2, "{n:?}");
        let inf = infer("Level 3", &all, &all, n, 12.0, &r);
        assert_eq!(inf.served, 2, "{:?}", inf.unserved);
        let s = inf.runs.iter().find(|x| x.system == "SAN").expect("its waste");
        assert!((s.size_in[0] - 3.0).abs() < 1e-9, "{:?}", s.size_in);
        assert!(s.size_source.contains(&r.drain_basis) && s.size_source.contains("water closet"), "{}", s.size_source);
        assert!((ft(s) - 25.0).abs() < 1e-6);
        let v = inf.runs.iter().find(|x| x.system == "V").expect("its vent");
        assert!((v.size_in[0] - 1.5).abs() < 1e-9, "{:?}", v.size_in);
        assert!(inf.runs.iter().all(|x| provenance(x) == INFERRED && x.slope_in_per_ft == 0.0), "the drainage step slopes them");
        // A waste stack beside it vents it (the stack vent): only its waste is run.
        let mut stack = run("SAN", "Level 3", &[[31.0, 25.0]]);
        stack.top_ft = Some(40.0);
        let n = needs(&[&san, &stack], std::slice::from_ref(&wc), 15.0, 12.0, &r, false);
        assert!(n.iter().all(|x| x.system != "V"), "{n:?}");
        // The code's sizes by the fixture's words, the first rule that matches.
        for (sys, words, size) in [
            ("SAN", "P-93 TUB SHOWER", 1.5),
            ("SAN", "P-92 ADA LAVATORY wall hung", 1.25),
            ("SAN", "P-94 ROLL IN SHOWER", 2.0),
            ("SAN", "P-95 KITCHEN SINK", 1.5),
            ("SAN", "FCO CLEANOUT", 3.0),
            ("SAN", "X-1 SOMETHING", 2.0),
            ("V", "P-91 WATER CLOSET", 1.5),
            ("V", "P-92 LAVATORY", 1.25),
        ] {
            assert_eq!(r.size_for(sys, words).map(|z| z.0), Some(size), "{sys} {words}");
        }
        assert!(r.size_for("CW", "P-91 WATER CLOSET").is_none());
    }

    #[test]
    fn a_fixtures_drain_takes_the_documents_rough_in_size_before_the_codes_table() {
        let r = ru();
        let san = run("SAN", "Level 3", &[[0.0, 0.0], [10.0, 0.0]]);
        let vent = run("V", "Level 3", &[[0.0, 0.0], [10.0, 0.0]]);
        // A rough-in table row: waste 1-1/2", vent 1-1/4" (the code's table: lavatory 1-1/4").
        let cells: BTreeMap<String, String> =
            [("waste", "1-1/2\""), ("vent", "1-1/4\""), ("cw", "1/2\"")].iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
        let sizes = r.doc_sizes_of(&cells, false, "the rough-in table's LAVATORY row");
        assert_eq!(sizes.get("SAN").map(|z| z.0), Some(1.5), "{sizes:?}");
        assert_eq!(sizes.get("V").map(|z| z.0), Some(1.25));
        assert!(sizes.get("SAN").is_some_and(|z| z.1.contains("LAVATORY row, waste column")), "{sizes:?}");
        assert!(!sizes.contains_key("CW"), "water is not a drainage branch");
        let lav = Fixture {
            at: [20.0 * 12.0, 25.0 * 12.0],
            what: "P-92".into(),
            lines: vec!["SAN".into(), "V".into()],
            words: "P-92 LAVATORY wall hung".into(),
            sizes,
        };
        let all = vec![&san, &vent];
        let n = needs(&all, std::slice::from_ref(&lav), 15.0, 12.0, &r, false);
        let inf = infer("Level 3", &all, &all, n, 12.0, &r);
        let s = inf.runs.iter().find(|x| x.system == "SAN" && x.size_source.contains("branch to")).expect("its waste branch");
        assert!((s.size_in[0] - 1.5).abs() < 1e-9, "the documents' 1-1/2 in, not the code's 1-1/4: {:?}", s.size_in);
        assert!(s.size_source.contains("rough-in table"), "{}", s.size_source);
        // Below grade the below-grade waste column, blank cells size nothing.
        let below: BTreeMap<String, String> =
            [("waste", "1-1/2\""), ("waste_below", "2\""), ("vent", "--")].iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
        let z = r.doc_sizes_of(&below, true, "row");
        assert_eq!(z.get("SAN").map(|x| x.0), Some(2.0));
        assert!(!z.contains_key("V"), "{z:?}");
        // No document size: the code's table.
        let bare = Fixture { sizes: BTreeMap::new(), ..lav };
        let n = needs(&all, std::slice::from_ref(&bare), 15.0, 12.0, &r, false);
        assert!(n.iter().any(|x| x.system == "SAN" && (x.size_in - 1.25).abs() < 1e-9), "{n:?}");
    }

    fn note(sheet: &str, on: &[&str], text: &str) -> FeedNote {
        FeedNote { sheet: sheet.into(), on: on.iter().map(|s| s.to_string()).collect(), text: text.into() }
    }

    /// What [`feed_of`] says of `storey` on four stacked floors whose water plans draw floors 1
    /// and 3 only: `fed 1`, `typical 3`, `unsaid`.
    fn feed(storey: &str, notes: &[FeedNote]) -> String {
        let storeys: Vec<String> = ["1", "2", "3", "4"].map(String::from).to_vec();
        let drawn: BTreeSet<String> = ["1", "3"].map(String::from).into();
        match feed_of(storey, &storeys, &drawn, notes, &ru()) {
            Feed::FedFrom { storey, note } => {
                assert!(!note.is_empty());
                format!("fed {storey}")
            }
            Feed::Typical { storey, note } => {
                assert!(!note.is_empty());
                format!("typical {storey}")
            }
            Feed::Unsaid => "unsaid".into(),
        }
    }

    #[test]
    fn a_floor_a_note_says_another_floors_service_feeds_is_fed_from_it_a_typical_note_repeats_one_and_else_it_is_asked() {
        // Each manifold floor's plan: it feeds the floor above too.
        let serve = |on: &str| note("P-10", &[on], "MANIFOLDS ON THIS FLOOR SERVE THIS FLOOR AND THE FLOOR ABOVE");
        let on_plans = [serve("1"), serve("3")];
        assert_eq!(feed("2", &on_plans), "fed 1");
        assert_eq!(feed("4", &on_plans), "fed 3");
        // One general note of every floor: the floor under each one whose water is drawn.
        let general = [note("P-001", &[], "Domestic water manifolds on each floor feed that floor and the floor above.")];
        assert_eq!(feed("2", &general), "fed 1");
        assert_eq!(feed("4", &general), "fed 3");
        // Floors by number, a range, ordinals.
        let named = [note("P-001", &[], "CW & HW RISERS ON LEVEL 1 SERVE LEVELS 1-2")];
        assert_eq!(feed("2", &named), "fed 1");
        assert_eq!(feed("4", &named), "unsaid");
        let ordinals = [note("P-30", &["3"], "THE DOMESTIC WATER MAINS ON THIS FLOOR SUPPLY THE 3RD AND 4TH FLOORS")];
        assert_eq!(feed("4", &ordinals), "fed 3");
        // The floor's own plan says where it is fed from (the floors after `FED FROM`).
        let own = [note("P-40", &["4"], "WATER FOR THIS FLOOR IS FED FROM THE MANIFOLDS ON THE FLOOR BELOW")];
        assert_eq!(feed("4", &own), "fed 3");
        assert_eq!(feed("2", &own), "unsaid");
        // A typical-floor note: on the drawn floor's plan naming this one, or on this one's.
        let typical = [note("P-10", &["1"], "DOMESTIC WATER PIPING TYPICAL FOR SECOND THROUGH FOURTH FLOORS")];
        assert_eq!(feed("2", &typical), "typical 1");
        assert_eq!(feed("4", &typical), "typical 1");
        let similar = [note("P-20", &["2"], "PLUMBING SIMILAR TO LEVEL 3")];
        assert_eq!(feed("2", &similar), "typical 3");
        // A note saying which floor feeds it wins over one making it typical.
        let both = [typical[0].clone(), on_plans[0].clone()];
        assert_eq!(feed("2", &both), "fed 1");
        // Nothing said, or said of something else: asked.
        assert_eq!(feed("2", &[]), "unsaid");
        for other in [
            "PANELS ON THIS FLOOR SERVE THIS FLOOR AND THE FLOOR ABOVE",
            "3/4 INCH CW TYP. AT EACH FIXTURE",
            "MANIFOLD SERVES THIS FLOOR ONLY",
            "MANIFOLDS SERVE 2 FLOORS",
            "WASTE AND VENT SIMILAR TO LEVEL 1",
        ] {
            assert_eq!(feed("2", &[note("P-10", &["1"], other), note("P-20", &["2"], other)]), "unsaid", "{other}");
        }
        // A general note's feeding floor draws its water: the one under floor 1 is none.
        assert_eq!(feed("1", &general), "unsaid");
    }

    #[test]
    fn a_notes_floors_are_read_by_number_range_ordinal_and_from_the_floor_it_is_on() {
        let fw = &ru().feed;
        let refs = |t: &str| floor_refs(&note_words(t), fw);
        use FloorRef::{Named, Rel};
        assert_eq!(refs("THIS FLOOR AND THE FLOOR ABOVE"), [Rel(0), Rel(1)]);
        assert_eq!(refs("the floor below"), [Rel(-1)]);
        assert_eq!(refs("LEVELS 2, 3 AND 5"), [Named(2), Named(3), Named(5)]);
        assert_eq!(refs("FLOORS 2 THRU 4"), [Named(2), Named(3), Named(4)]);
        assert_eq!(refs("2ND AND 4TH FLOORS"), [Named(2), Named(4)]);
        assert_eq!(refs("SECOND FLOOR"), [Named(2)]);
        assert!(refs("SERVES 2 FLOORS").is_empty(), "a count of floors names none");
        assert!(refs("ROOF LEVEL").is_empty());
        assert_eq!(refs("LEVELS 1 - 999"), [Named(1)], "an outsized range takes nothing in");
    }

    #[test]
    fn the_fill_in_rules_are_data_with_their_bases() {
        let r = ru();
        assert_eq!(r.water, ["CW", "HW", "HWR"]);
        assert_eq!(r.stack_on, ["below", "above"]);
        for b in [&r.stack_basis, &r.main_basis, &r.branch_basis] {
            assert!(b.len() > 20, "{b}");
        }
        assert!(r.branch_size_in > 0.0 && r.reach_ft > 0.0 && r.joint_ft > 0.0 && r.sample_ft > 0.0);
        assert!(r.share_ft > r.joint_ft && r.share_ft < r.reach_ft);
        assert_eq!(r.drainage, ["SAN", "V"]);
        assert!(r.drainage.contains(&r.vent) && !r.vent_stacks.is_empty());
        assert!(r.drain_basis.len() > 20 && r.vent_stack_basis.len() > 20);
        assert!(r.sizes.iter().all(|z| z.size_in > 0.0 && !z.source.is_empty()), "every size has its source");
        assert!(r.along_ft > 0.0 && r.along_ft < r.joint_ft && r.along_deg > 0.0 && r.along_deg < 45.0);
        let f = &r.feed;
        assert!(!f.serve.is_empty() && !f.water.is_empty() && !f.typical.is_empty() && !f.floor.is_empty());
        for b in [&f.serve_basis, &f.typical_basis, &f.ask_basis] {
            assert!(b.len() > 20, "{b}");
        }
    }
}
