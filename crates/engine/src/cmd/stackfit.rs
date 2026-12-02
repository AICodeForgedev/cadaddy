//! Fittings a plumbing note asks for at every stack (Q6919): "provide a wall cleanout at the
//! base of each waste/vent stack, 12 in above floor" puts one cleanout at every stack base it
//! names, whether or not a plan tags one there, on the accessible face of the wall that holds
//! the stack, at the noted height. A fitting the plans tag (or a typical room's plan copies) at a
//! stack is that stack's: it refines the face, and a stack never takes two (the two faces of one
//! wall, a neighbour's wall: one fitting shown twice). Every fitting laid in carries the note as
//! its basis and is marked derived; every one taken out is listed with why, the one kept holding
//! how many the plans showed there.
//!
//! How a note is read, which stacks it names and how near a fitting must be to be a stack's are
//! rules data (`stackfit.json`), never a job's values.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet};

use cadaddy_walk3d::BuildingSpec;
use cadaddy_walk3d::tags::ElementTag;
use serde::Deserialize;
use serde_json::{Value, json};

use super::plumbing::PlanWall;

const RULES: &str = include_str!("stackfit.json");

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Rules {
    fittings: Vec<FittingRule>,
    each_words: Vec<String>,
    stack_words: Vec<String>,
    base_words: Vec<String>,
    services: Vec<ServiceRule>,
    /// A fitting this near (inches, on the plan) a stack's point is that stack's.
    same_stack_in: f64,
    /// A wall whose body comes this near (inches) a stack's point holds it.
    wall_reach_in: f64,
    /// A fitting laid in stands this far (inches) off the face of the wall that holds its stack.
    face_clear_in: f64,
    /// The fixtures a stack serves are this near it (feet): its accessible face is theirs.
    fixture_reach_ft: f64,
    basis: String,
    one_basis: String,
}

/// One kind of fitting a note may ask for at each stack.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct FittingRule {
    kind: String,
    /// The words that name it in a note, a schedule row or a tag.
    words: Vec<String>,
    /// The plan marks that are it.
    marks: Vec<String>,
    /// A schedule row with one of these (and a word of `words`) is the wall-mounted one.
    wall_words: Vec<String>,
    /// The mark one laid in takes when no schedule row or the note gives one.
    mark: String,
    description: String,
    /// The stacks a note naming no service means.
    systems: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ServiceRule {
    words: Vec<String>,
    systems: Vec<String>,
}

fn rules() -> Rules {
    serde_json::from_str(RULES).unwrap_or_default()
}

/// Most stacks, tags and walls looked at (hostile models).
const MAX_ITEMS: usize = 200_000;
/// Most fittings listed by name in the report.
const MAX_LISTED: usize = 60;
/// The tag field that marks a fitting this pass laid in (a rerun lays them again).
pub(crate) const MADE_BY: &str = "per_stack_note";

/// Whether `term` stands in `up` (upper case) as a word or phrase of its own (no letter or digit
/// against either end).
fn has_term(up: &str, term: &str) -> bool {
    let t = term.trim().to_ascii_uppercase();
    if t.is_empty() {
        return false;
    }
    let mut from = 0usize;
    while let Some(k) = up.get(from..).and_then(|s| s.find(&t)) {
        let start = from + k;
        let end = start + t.len();
        let before = up.get(..start).and_then(|s| s.chars().next_back());
        let after = up.get(end..).and_then(|s| s.chars().next());
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
        if edge(before) && (edge(after) || !t.ends_with(|c: char| c.is_ascii_alphanumeric())) {
            return true;
        }
        from = start + t.chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn any_term(up: &str, terms: &[String]) -> bool {
    terms.iter().any(|t| has_term(up, t))
}

/// Whether a line of a sheet's text names a fitting of the rules (a note asking for one at each
/// stack is joined whole round such a line, then read by [`per_stack_notes`]).
pub(crate) fn note_line(t: &str) -> bool {
    let up = t.to_ascii_uppercase();
    rules().fittings.iter().any(|f| any_term(&up, &f.words))
}

/// A note that asks for a fitting at the base of each stack it names.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StackNote {
    /// The fitting's kind (`cleanout`).
    pub kind: String,
    /// The stacks' systems it names (`SAN`).
    pub systems: Vec<String>,
    /// The height it gives (inches above the floor), when it gives one.
    pub height_in: Option<f64>,
    /// The mark it letters for the fitting (`WCO`), when it letters one.
    pub mark: String,
    pub sheet: String,
    /// The storeys it is a note of (storey keys); empty: every storey.
    pub on: Vec<String>,
    pub text: String,
}

/// The notes of `notes` that ask for a fitting at the base of each stack: a fitting's word, a
/// word for each, the stack and its base, all in the one note; the stacks by the services it
/// names (a vent stack takes none), else the fitting's; its height if it gives one.
pub(crate) fn per_stack_notes(notes: &[super::waterfill::FeedNote]) -> Vec<StackNote> {
    let r = rules();
    let mut out: Vec<StackNote> = Vec::new();
    for n in notes.iter().take(MAX_ITEMS) {
        let up = n.text.to_ascii_uppercase();
        if !(any_term(&up, &r.each_words) && any_term(&up, &r.stack_words) && any_term(&up, &r.base_words)) {
            continue;
        }
        for f in r.fittings.iter().filter(|f| any_term(&up, &f.words)) {
            let named: Vec<&ServiceRule> = r.services.iter().filter(|s| any_term(&up, &s.words)).collect();
            let mut systems: Vec<String> = if named.is_empty() {
                f.systems.clone()
            } else {
                named.iter().flat_map(|s| s.systems.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect()
            };
            systems.retain(|s| !s.trim().is_empty());
            if systems.is_empty() {
                continue;
            }
            let note = StackNote {
                kind: f.kind.clone(),
                systems,
                height_in: super::propfill::mount_height_in(&n.text),
                mark: f.marks.iter().find(|m| has_term(&up, m)).cloned().unwrap_or_default(),
                sheet: n.sheet.clone(),
                on: n.on.clone(),
                text: n.text.clone(),
            };
            if !out.iter().any(|o| o.kind == note.kind && o.text == note.text && o.on == note.on) {
                out.push(note);
            }
        }
    }
    out
}

/// A stack's base: the stack run, its storey, its plan point (sheet units) and system, and the
/// name the report gives it.
#[derive(Clone, Debug)]
struct Base {
    level: String,
    at: [f64; 2],
    system: String,
    name: String,
}

/// The stacks of `systems` whose foot is a stack's base: a stack that goes on down from a stack
/// under it (another storey's, reaching up to its foot at its place) or stands on an offset laid
/// to the stack below is no base; one base per spot of a storey.
fn stack_bases(sp: &BuildingSpec, systems: &[String], same_floor: &dyn Fn(&str, &str) -> bool, reach: f64) -> Vec<Base> {
    let upf = upf(sp);
    let anchors = super::plumbing::storey_anchors(sp);
    let place = |level: &str, p: [f64; 2]| -> Option<(f64, [f64; 2])> {
        let (_, e, a) = anchors.iter().find(|(n, ..)| n == level).or_else(|| anchors.iter().find(|(n, ..)| same_floor(n, level)))?;
        Some((*e, [p[0] - a.x, p[1] - a.y]))
    };
    let stacks: Vec<&cadaddy_walk3d::MepRun> = sp
        .mep
        .runs
        .iter()
        .take(MAX_ITEMS)
        .filter(|r| super::plumbing::is_stack_of(systems, r) && !r.height_source.starts_with(super::plumbing::OFFSET_SOURCE))
        .collect();
    let offsets: Vec<&cadaddy_walk3d::MepRun> = sp
        .mep
        .runs
        .iter()
        .take(MAX_ITEMS)
        .filter(|r| systems.contains(&r.system) && r.height_source.starts_with(super::plumbing::OFFSET_SOURCE))
        .collect();
    let dist = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    let mut out: Vec<Base> = Vec::new();
    for s in &stacks {
        let (Some(p), Some(b0)) = (s.points.first().copied(), s.bottoms_ft.first().copied()) else { continue };
        if !p.iter().all(|v| v.is_finite()) || !b0.is_finite() {
            continue;
        }
        // On an offset to the stack the floor below draws: that stack's base is the base.
        if offsets.iter().any(|o| same_floor(&o.level, &s.level) && o.points.iter().any(|q| dist(*q, p) <= reach)) {
            continue;
        }
        // Going on down from a stack under it.
        let here = place(&s.level, p);
        let over_another = here.is_some_and(|(e, at)| {
            let foot = e + b0;
            stacks.iter().any(|o| {
                !std::ptr::eq(*o, *s)
                    && o.system == s.system
                    && o.points.first().zip(o.bottoms_ft.first()).zip(o.top_ft).is_some_and(|((q, ob), ot)| {
                        place(&o.level, *q).is_some_and(|(oe, oat)| oe + ob < foot - 0.5 && oe + ot >= foot - 1.0 && dist(oat, at) <= reach)
                    })
            })
        });
        if over_another || out.iter().any(|o| same_floor(&o.level, &s.level) && dist(o.at, p) < 0.5 * upf) {
            continue;
        }
        let name = if s.id.trim().is_empty() {
            format!("{} stack on {} at {:.1},{:.1} ft", s.system, s.level, p[0] / upf, p[1] / upf)
        } else {
            format!("{} stack {}", s.system, s.id.trim())
        };
        out.push(Base { level: s.level.clone(), at: p, system: s.system.clone(), name });
    }
    out
}

fn upf(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

fn field<'a>(t: &'a ElementTag, k: &str) -> &'a str {
    t.fields.get(k).map_or("", |f| f.value.as_str())
}

/// Whether a model tag is a fitting of `f`: a plumbing item whose mark, words or schedule row
/// (`row_words`: by mark) name it.
fn is_fitting(t: &ElementTag, f: &FittingRule, row_words: &BTreeMap<String, String>) -> bool {
    if !t.kind.starts_with("plumbing") || t.kind == "plumbing_stack" {
        return false;
    }
    let mark = field(t, "type").trim().to_ascii_uppercase();
    if f.marks.iter().any(|m| m.eq_ignore_ascii_case(&mark)) {
        return true;
    }
    let words =
        format!("{} {} {} {}", field(t, key::DEVICE_TYPE), field(t, "description"), field(t, "tag"), row_words.get(&mark).map_or("", String::as_str))
            .to_ascii_uppercase();
    any_term(&words, &f.words)
}

/// How sure the plans are of a fitting: drawn first, then copied (derived), then inferred.
fn drawn_rank(t: &ElementTag) -> u8 {
    match field(t, "status").trim() {
        "" | "drawn" => 0,
        "derived" => 1,
        _ => 2,
    }
}

/// Where a fitting laid in at a stack stands: on the face of the wall that holds the stack (the
/// wall's body within reach of its point) toward the side the stack sits nearer, else the side
/// of the fixtures it serves (`fixtures`: plan points), else the wall's left; with no wall there,
/// at the stack (an exposed stack). The point (sheet units) and the words for it.
fn face_spot(walls: &[&PlanWall], at: [f64; 2], fixtures: &[[f64; 2]], reach: f64, clear: f64, fixture_reach: f64, inch: f64) -> ([f64; 2], String) {
    let mut best: Option<(f64, [f64; 2], [f64; 2], f64)> = None;
    for w in walls.iter().take(MAX_ITEMS) {
        let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
        let len = dx.hypot(dy);
        if !(len.is_finite() && len > 1e-9 && w.thick.is_finite()) {
            continue;
        }
        let u = [dx / len, dy / len];
        let t = (at[0] - w.a[0]) * u[0] + (at[1] - w.a[1]) * u[1];
        if !(-reach..=len + reach).contains(&t) {
            continue;
        }
        let t = t.clamp(0.0, len);
        let foot = [w.a[0] + u[0] * t, w.a[1] + u[1] * t];
        let d = (at[0] - foot[0]).hypot(at[1] - foot[1]);
        let off = (d - w.thick.max(0.0) / 2.0).max(0.0);
        if off <= reach && best.is_none_or(|(o, ..)| off < o) {
            best = Some((off, foot, [-u[1], u[0]], w.thick.max(0.0)));
        }
    }
    let Some((_, foot, n, thick)) = best else {
        return (at, "at the stack: no wall holds it (an exposed stack)".into());
    };
    let side_of = |p: [f64; 2]| (p[0] - foot[0]) * n[0] + (p[1] - foot[1]) * n[1];
    let lean = side_of(at);
    let near_fixture = fixtures
        .iter()
        .map(|p| ((p[0] - at[0]).hypot(p[1] - at[1]), *p))
        .filter(|(d, p)| *d <= fixture_reach && side_of(*p).abs() > thick / 2.0)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let (side, why) = if lean.abs() > 0.5 * inch {
        (lean.signum(), "on the face of the wall that holds the stack, the side the stack sits nearer")
    } else if let Some((_, p)) = near_fixture {
        (side_of(p).signum(), "on the face of the wall that holds the stack toward the fixtures it serves")
    } else {
        (1.0, "on the face of the wall that holds the stack (either face is open; the one to the wall's left taken)")
    };
    let k = thick / 2.0 + clear;
    ([foot[0] + n[0] * side * k, foot[1] + n[1] * side * k], why.into())
}

/// One fitting at the base of every stack the notes name, never more than one at a stack (see
/// the module). `walls`: the storeys' plan walls; `row_words`: the plumbing schedule's rows'
/// words by mark (a mark whose row names the fitting is the fitting); `same_floor`: whether two
/// level names are one storey. Fittings of the model's tags that stand at a stack (within the
/// rules data's reach, on its storey) are that stack's; extras are taken out of the model (the
/// one kept says how many the plans showed); a stack a note names with none gets one, marked
/// derived with the note as its basis. A rerun lays its own again. The report.
pub(crate) fn fit_stacks(
    sp: &mut BuildingSpec,
    notes: &[StackNote],
    walls: &[PlanWall],
    row_words: &BTreeMap<String, String>,
    same_floor: &dyn Fn(&str, &str) -> bool,
) -> Value {
    let r = rules();
    let upf = upf(sp);
    let inch = upf / 12.0;
    let reach = r.same_stack_in.max(0.0) * inch;
    let before = sp.tags.len();
    sp.tags.retain(|t| !t.fields.contains_key(MADE_BY));
    let relaid = before - sp.tags.len();
    let mut report: Vec<Value> = Vec::new();
    for f in &r.fittings {
        let noted: Vec<&StackNote> = notes.iter().filter(|n| n.kind == f.kind).collect();
        let mut systems: Vec<String> = f.systems.clone();
        for n in &noted {
            for s in &n.systems {
                if !systems.contains(s) {
                    systems.push(s.clone());
                }
            }
        }
        let bases = stack_bases(sp, &systems, same_floor, reach);
        // Each fitting of the model at a stack's base: the nearest base within reach on its storey.
        let mut at_base: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
        for (i, t) in sp.tags.iter().enumerate().take(MAX_ITEMS) {
            if !is_fitting(t, f, row_words) {
                continue;
            }
            let p = [t.at_ft[0] * upf, t.at_ft[1] * upf];
            let near = bases
                .iter()
                .enumerate()
                .filter(|(_, b)| same_floor(&b.level, &t.level))
                .map(|(k, b)| (k, (b.at[0] - p[0]).hypot(b.at[1] - p[1])))
                .filter(|(_, d)| *d <= reach)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((k, d)) = near {
                at_base.entry(k).or_default().push((i, d));
            }
        }
        // Extras out: one per stack, the drawn one first, then the nearest.
        let mut gone: BTreeSet<usize> = BTreeSet::new();
        let mut removed: Vec<String> = Vec::new();
        let mut kept_at: BTreeMap<usize, usize> = BTreeMap::new();
        for (k, list) in &mut at_base {
            list.sort_by(|a, b| {
                let ra = sp.tags.get(a.0).map_or(9, drawn_rank);
                let rb = sp.tags.get(b.0).map_or(9, drawn_rank);
                ra.cmp(&rb).then(a.1.total_cmp(&b.1)).then(a.0.cmp(&b.0))
            });
            let Some(&(keep, _)) = list.first() else { continue };
            kept_at.insert(*k, keep);
            let Some(base) = bases.get(*k) else { continue };
            for (i, _) in list.iter().skip(1) {
                gone.insert(*i);
                if removed.len() < MAX_LISTED {
                    let t = sp.tags.get(*i);
                    removed.push(format!(
                        "{} ({}, {}) at the {}",
                        t.map_or("", |t| t.id.as_str()),
                        t.map_or("", |t| field(t, "type")),
                        t.map_or("drawn", |t| if drawn_rank(t) == 0 { "drawn" } else { "copied" }),
                        base.name
                    ));
                }
            }
            if list.len() > 1
                && let Some(t) = sp.tags.get_mut(keep)
            {
                let n = list.len();
                t.set("design_count_at_stack", n.to_string(), "plan");
                t.set(
                    "correction",
                    format!("one {} at the {}: the plans show {n} there, {} taken out ({})", f.kind, base.name, n - 1, r.one_basis),
                    "rule",
                );
            }
        }
        // The stacks a note names with no fitting at them: one laid in each.
        let fixtures: Vec<(String, [f64; 2])> = sp
            .tags
            .iter()
            .take(MAX_ITEMS)
            .filter(|t| t.kind.starts_with("plumbing") && !is_fitting(t, f, row_words))
            .map(|t| (t.level.clone(), [t.at_ft[0] * upf, t.at_ft[1] * upf]))
            .collect();
        let wall_mark = row_words
            .iter()
            .find(|(_, w)| {
                let up = w.to_ascii_uppercase();
                any_term(&up, &f.words) && any_term(&up, &f.wall_words)
            })
            .map(|(m, _)| m.clone());
        let mut added: Vec<ElementTag> = Vec::new();
        let mut added_listed: Vec<String> = Vec::new();
        let mut refined = 0usize;
        let mut by_level: BTreeMap<String, [usize; 2]> = BTreeMap::new();
        let mut ids: BTreeSet<String> = sp.tags.iter().map(|t| t.id.clone()).collect();
        for (k, base) in bases.iter().enumerate() {
            let note =
                noted.iter().find(|n| n.systems.contains(&base.system) && (n.on.is_empty() || n.on.iter().any(|o| same_floor(o, &base.level))));
            let e = by_level.entry(base.level.clone()).or_default();
            e[0] += usize::from(note.is_some());
            let Some(note) = note else { continue };
            if let Some(&i) = kept_at.get(&k) {
                e[1] += 1;
                // The plan's fitting stays where it is drawn (its face); the note gives its height.
                if let Some(t) = sp.tags.get_mut(i) {
                    t.set("stack", base.name.clone(), "rule");
                    if let Some(h) = note.height_in.filter(|_| !t.fields.contains_key(key::MOUNT_HEIGHT_IN)) {
                        t.set(key::MOUNT_HEIGHT_IN, format!("{h}"), "note");
                        t.set(key::MOUNT_HEIGHT_NOTE, format!("{}: {}", note.sheet, note.text), "note");
                        refined += 1;
                    }
                }
                continue;
            }
            e[1] += 1;
            let walls_here: Vec<&PlanWall> = walls.iter().filter(|w| same_floor(&w.level, &base.level)).collect();
            let fixtures: Vec<[f64; 2]> = fixtures.iter().filter(|(l, _)| same_floor(l, &base.level)).map(|(_, p)| *p).collect();
            let (spot, face) = face_spot(
                &walls_here,
                base.at,
                &fixtures,
                r.wall_reach_in.max(0.0) * inch,
                r.face_clear_in.max(0.0) * inch,
                r.fixture_reach_ft.max(0.0) * upf,
                inch,
            );
            let mark = if !note.mark.is_empty() { note.mark.clone() } else { wall_mark.clone().unwrap_or_else(|| f.mark.clone()) };
            let at_ft = [spot[0] / upf, spot[1] / upf];
            let mut id = format!("device:{}:{:.1},{:.1}:{mark}", base.level, at_ft[0], at_ft[1]);
            if ids.contains(&id) {
                id = format!("{id}:{}", base.name);
            }
            if !ids.insert(id.clone()) {
                continue;
            }
            let mut t = ElementTag { id, kind: "plumbing_fixture".into(), level: base.level.clone(), at_ft, ..Default::default() };
            t.set("type", mark.clone(), "note");
            t.set(key::DEVICE_TYPE, format!("plumbing fixture {mark}"), "note");
            t.set("description", f.description.clone(), "note");
            t.set("stack", base.name.clone(), "rule");
            t.set("status", super::waterfill::DERIVED, "rule");
            t.set("basis", format!("{} note: {} ({}; {face})", note.sheet, note.text, r.basis), "rule");
            t.set("sheet", note.sheet.clone(), "note");
            t.set(MADE_BY, note.sheet.clone(), "rule");
            if let Some(h) = note.height_in {
                t.set(key::MOUNT_HEIGHT_IN, format!("{h}"), "note");
                t.set(key::MOUNT_HEIGHT_NOTE, format!("{}: {}", note.sheet, note.text), "note");
            }
            if added_listed.len() < MAX_LISTED {
                added_listed.push(format!("{mark} at the {} ({face})", base.name));
            }
            added.push(t);
        }
        let n_removed = gone.len();
        let mut k = 0usize;
        sp.tags.retain(|_| {
            let keep = !gone.contains(&k);
            k += 1;
            keep
        });
        let n_added = added.len();
        sp.tags.extend(added);
        let noted_bases: usize = by_level.values().map(|v| v[0]).sum();
        let fitted: usize = by_level.values().map(|v| v[1]).sum();
        report.push(json!({
            "fitting": f.kind,
            "notes": noted.iter().map(|n| format!("{}: {}", n.sheet, n.text)).collect::<Vec<_>>(),
            "systems": systems,
            "stack_bases": bases.len(),
            "noted_bases": noted_bases,
            "at_noted_bases": fitted,
            "kept_from_plans": kept_at.len(),
            "added": n_added,
            "added_listed": added_listed,
            "heights_from_note": refined,
            "removed": n_removed,
            "removed_listed": removed,
            "by_level": by_level.iter().map(|(l, v)| (l.clone(), json!({"noted_bases": v[0], "fitted": v[1]}))).collect::<serde_json::Map<String, Value>>(),
            "basis": r.basis,
            "one_basis": r.one_basis,
        }));
    }
    json!({"fittings": report, "relaid": relaid})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(sheet: &str, text: &str) -> super::super::waterfill::FeedNote {
        super::super::waterfill::FeedNote { sheet: sheet.into(), on: Vec::new(), text: text.into() }
    }

    #[test]
    fn a_note_asking_for_one_at_each_stack_base_is_read_with_its_height() {
        let read = per_stack_notes(&[
            note("P-0", "PROVIDE WALL CLEANOUT (WCO) AT THE BASE OF EACH WASTE/VENT STACK, 12 IN ABOVE FLOOR."),
            note("P-0", "PROVIDE CLEANOUTS WHERE SHOWN ON PLANS."),
            note("P-0", "EACH VENT STACK SHALL HAVE A CLEANOUT AT ITS BASE."),
            note("P-1", "Clean outs at foot of every soil stack, 18\" AFF"),
        ]);
        assert_eq!(read.len(), 2, "{read:?}");
        assert_eq!(read[0].systems, vec!["SAN".to_string()]);
        assert_eq!(read[0].height_in, Some(12.0));
        assert_eq!(read[0].mark, "WCO");
        assert_eq!(read[1].height_in, Some(18.0));
        assert!(note_line("A WALL CLEANOUT"));
        assert!(!note_line("STACKED WASHER"));
    }

    /// Two mirrored rooms side by side (inch drawing), sharing their middle wall; each with four
    /// waste stacks in its wet walls standing on the floor (the under-slab main below).
    fn mirrored() -> (BuildingSpec, Vec<PlanWall>) {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp.levels.push(cadaddy_walk3d::Level {
            name: "Level 1".into(),
            elevation_ft: 0.0,
            height_ft: 10.0,
            ceiling_ft: 9.0,
            region: None,
            base: Some([0.0, 0.0]),
            attr: None,
            sheet: None,
        });
        // The shared wall x = 240 (6 in thick) and each room's back wall.
        let walls = vec![
            PlanWall { level: "Level 1".into(), a: [240.0, 0.0], b: [240.0, 360.0], thick: 6.0 },
            PlanWall { level: "Level 1".into(), a: [0.0, 360.0], b: [480.0, 360.0], thick: 6.0 },
        ];
        let stack = |x: f64, y: f64| {
            let mut r = super::super::printcond::run("SAN", "Level 1", "P-101", vec![[x, y]], 3.0, 0.0);
            r.top_ft = Some(9.0);
            r.height_source = "drawn".into();
            r
        };
        // Room A (x < 240) and its mirror room B: two stacks in the shared wall each, two in the back wall.
        for (x, y) in [(240.0, 60.0), (240.0, 120.0), (60.0, 360.0), (120.0, 360.0), (240.0, 240.0), (240.0, 300.0), (420.0, 360.0), (360.0, 360.0)] {
            sp.mep.runs.push(stack(x, y));
        }
        // A vent stack: no cleanout.
        let mut vent = stack(30.0, 360.0);
        vent.system = "V".into();
        sp.mep.runs.push(vent);
        (sp, walls)
    }

    fn wco(sp: &mut BuildingSpec, x_in: f64, y_in: f64, status: &str) {
        let mut t = ElementTag {
            id: format!("device:Level 1:{:.1},{:.1}", x_in / 12.0, y_in / 12.0),
            kind: "plumbing_fixture".into(),
            level: "Level 1".into(),
            at_ft: [x_in / 12.0, y_in / 12.0],
            ..Default::default()
        };
        t.set("type", "WCO", "plan");
        t.set("device_type", "plumbing fixture WCO", "plan");
        t.set("symbol", "1A", "plan");
        if !status.is_empty() {
            t.set("status", status, "rule");
        }
        sp.tags.push(t);
    }

    fn cleanouts(sp: &BuildingSpec) -> Vec<&ElementTag> {
        sp.tags.iter().filter(|t| field(t, "type") == "WCO").collect()
    }

    #[test]
    fn a_general_note_puts_one_cleanout_at_every_stack_base_never_two() {
        let (mut sp, walls) = mirrored();
        // Drawn: one tag at room A's first stack. Copied from the mirror template: both faces of
        // the shared wall at room B's first stack, and the neighbour's side as well.
        wco(&mut sp, 236.0, 60.0, "");
        wco(&mut sp, 236.0, 240.0, "derived");
        wco(&mut sp, 244.0, 240.0, "derived");
        wco(&mut sp, 250.0, 236.0, "derived");
        let notes = per_stack_notes(&[note("P-001", "PROVIDE WALL CLEANOUT AT BASE OF EACH STACK, 12 IN ABOVE FLOOR")]);
        let same = |a: &str, b: &str| a == b;
        let out = fit_stacks(&mut sp, &notes, &walls, &BTreeMap::new(), &same);
        let f = &out["fittings"][0];
        assert_eq!(f["stack_bases"], 8, "{out}");
        assert_eq!(f["removed"], 2, "{out}");
        assert_eq!(f["added"], 6, "{out}");
        let all = cleanouts(&sp);
        // Cleanouts = stack bases.
        assert_eq!(all.len(), 8, "{all:#?}");
        // The drawn one stays where it is drawn and takes the note's height.
        let drawn = all.iter().find(|t| t.at_ft == [236.0 / 12.0, 60.0 / 12.0]).copied();
        assert!(drawn.is_some_and(|t| field(t, "mount_height_in") == "12" && !t.fields.contains_key(MADE_BY)), "{drawn:?}");
        // The kept copy says the plans showed three there.
        assert!(all.iter().any(|t| field(t, "design_count_at_stack") == "3"), "{all:#?}");
        // Each laid in one: on a wall face (3 in off the centreline plus the clearance), derived, its basis the note.
        let made: Vec<&&ElementTag> = all.iter().filter(|t| t.fields.contains_key(MADE_BY)).collect();
        assert_eq!(made.len(), 6);
        for t in &made {
            assert_eq!(field(t, "status"), "derived");
            assert!(field(t, "basis").contains("P-001 note"), "{t:?}");
            assert_eq!(field(t, "mount_height_in"), "12");
        }
        let back = made.iter().find(|t| (t.at_ft[0] - 5.0).abs() < 1e-6).copied();
        assert!(back.is_some_and(|t| (t.at_ft[1] * 12.0 - 360.0).abs() > 3.0 && (t.at_ft[1] * 12.0 - 360.0).abs() < 4.0), "{back:?}");
        // A rerun lays its own again, no more.
        let again = fit_stacks(&mut sp, &notes, &walls, &BTreeMap::new(), &same);
        assert_eq!(again["relaid"], 6, "{again}");
        assert_eq!(cleanouts(&sp).len(), 8);
    }

    #[test]
    fn with_no_note_only_the_doubles_go() {
        let (mut sp, walls) = mirrored();
        wco(&mut sp, 236.0, 240.0, "derived");
        wco(&mut sp, 244.0, 240.0, "derived");
        // A cleanout on a horizontal drain far from any stack stays.
        wco(&mut sp, 120.0, 120.0, "");
        let same = |a: &str, b: &str| a == b;
        let out = fit_stacks(&mut sp, &[], &walls, &BTreeMap::new(), &same);
        assert_eq!(out["fittings"][0]["added"], 0, "{out}");
        assert_eq!(out["fittings"][0]["removed"], 1, "{out}");
        assert_eq!(cleanouts(&sp).len(), 2);
    }
}
