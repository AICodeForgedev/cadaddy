//! What each level's floor is built of (Q6408).
//!
//! A level's floor element is its documented assembly, not one slab thickness for the whole
//! model: a slab is as thick as its slab notes (or the spec's concrete slab) say; a framed floor
//! is its topping and deck, the joists or floor trusses under it being their own members (the
//! trade pieces lay them under the deck). Read, first to last:
//! - the notes on the level's plan (inside its region) and those the job read off the level's
//!   sheets ([`BuildingSpec::floor_notes`]): `4" THICK SLAB ON GRADE`; `3/4" GYPSUM CONCRETE ON
//!   3/4" SHEATHING ON 11 7/8" I-JOISTS`, a layered note's layers top to bottom;
//! - the floor framing read for the level ([`BuildingSpec::floor_framing`] and its note): a level
//!   framed by joists or trusses is a framed floor whatever slab a note on its plan names;
//! - the spec's concrete slab for the level;
//! - the trades' documents' facts: a slab's thickness for the slab on grade (the lowest storey),
//!   an underlayment for a framed floor;
//! - a framed floor's deck none of them gives: the trade rules' subfloor (derived, marked);
//! - nothing: the build's default slab, marked a default.
//!
//! The words and limits are rule data ([`RULE`] in `tradepractice.json`); nothing here is one
//! job's.

use cadaddy_mepfix::key;
use std::sync::Arc;

use cadaddy_doc::props::{Source, SourceKind};
use cadaddy_doc::{Drawing, Entity, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{BuildingSpec, Level};
use serde::Deserialize;
use serde_json::{Value, json};

/// The rule a floor's assembly is read and filled by.
pub(crate) const RULE: &str = "A-FLOOR-ASSEMBLY";
/// Longest note read, most layers of one note, most notes kept per level.
const MAX_TEXT: usize = 400;
const MAX_LAYERS: usize = 8;
const MAX_LEVEL_NOTES: usize = 64;
/// Longest text kept in an element's tag.
const MAX_TAG: usize = 200;

/// The rule's words and limits.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Words {
    slab_marks: Vec<String>,
    slab_lead: Vec<String>,
    separators: Vec<String>,
    lead_words: Vec<String>,
    name_skip: Vec<String>,
    name_stop: Vec<String>,
    topping_words: Vec<String>,
    deck_words: Vec<String>,
    member_words: Vec<String>,
    skip_words: Vec<String>,
    /// A note naming one of these is about a wall (or another host), never a floor's layer.
    not_floor_words: Vec<String>,
    /// A word right after a slab's mark that makes its number a dimension (`21'-5" SLAB WIDTH`).
    dimension_words: Vec<String>,
    /// A slab note naming one of these is another slab's (a patio, a pad), not the storey's floor.
    other_slab_words: Vec<String>,
    /// The words that put a slab on grade.
    grade_words: Vec<String>,
    /// The granular base under a slab on grade (`6" CRUSHED STONE BASE`), and the words that give
    /// its thickness after the number (`6-INCH THICK LAYER OF ...`).
    base_words: Vec<String>,
    base_lead: Vec<String>,
    base_name_stop: Vec<String>,
    slab_in: Vec<f64>,
    base_in: Vec<f64>,
    topping_in: Vec<f64>,
    deck_in: Vec<f64>,
    member_in: Vec<f64>,
    max_notes: usize,
}

/// The rule's words, read once (the rule data is built in).
fn words() -> &'static Words {
    static WORDS: std::sync::OnceLock<Words> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| serde_json::from_value(super::provenance::rule_data(RULE)).unwrap_or_default())
}

/// Whether `v` is inside the rule's `[least, most]` inches.
fn within(range: &[f64], v: f64) -> bool {
    match (range.first(), range.get(1)) {
        (Some(lo), Some(hi)) => v.is_finite() && v >= *lo && v <= *hi,
        _ => false,
    }
}

/// How a value of a floor's assembly is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Status {
    /// Read from the documents (a note, the spec's concrete, a submittal's fact).
    Documented,
    /// Filled in by a trade rule (the usual deck under a topping).
    Derived,
    /// The build's default slab: nothing gives the floor.
    Default,
}

impl Status {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Status::Documented => "documented",
            Status::Derived => "derived",
            Status::Default => "default",
        }
    }
}

/// What a layer of the floor element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Slab,
    Topping,
    Deck,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Slab => "slab",
            Kind::Topping => "topping",
            Kind::Deck => "deck",
        }
    }
}

/// One layer of a floor element, top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layer {
    pub kind: Kind,
    /// What it is, as read (`gypsum concrete`, `sheathing`, `slab on grade`).
    pub name: String,
    pub inches: f64,
    pub status: Status,
    /// The note, fact or rule it is from.
    pub source: String,
}

/// A value a note gives: inches, what it names, the note.
type Said = (f64, String, String);

/// What notes say about a floor (the first of each kind wins).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NoteRead {
    pub slab: Option<Said>,
    pub topping: Option<Said>,
    pub deck: Option<Said>,
    /// The joists or trusses a layered note names under the deck.
    pub member: Option<Said>,
    /// Whether a note giving a layer names the floor's joists or trusses (`... ON 2X10 JOISTS`),
    /// with or without their depth: the floor's framing is documented.
    pub framing_named: bool,
}

impl NoteRead {
    /// Whether it says what the floor is built of (a slab, a topping or a deck).
    pub(crate) fn is_assembly(&self) -> bool {
        self.slab.is_some() || self.topping.is_some() || self.deck.is_some()
    }

    fn framed(&self) -> bool {
        self.topping.is_some() || self.deck.is_some() || self.member.is_some()
    }

    /// Fill what this one leaves out from `other`.
    fn add(&mut self, other: NoteRead) {
        self.slab = self.slab.take().or(other.slab);
        self.topping = self.topping.take().or(other.topping);
        self.deck = self.deck.take().or(other.deck);
        self.member = self.member.take().or(other.member);
        self.framing_named |= other.framing_named;
    }
}

/// A whole number, a fraction or both (`4`, `3/4`, `11 7/8`, `1-1/2`, `0.75`), inches.
fn inches_of(head: &str) -> Option<f64> {
    let toks: Vec<&str> = head.split([' ', '-']).filter(|t| !t.is_empty()).collect();
    let num = |t: &str| -> Option<f64> {
        match t.split_once('/') {
            Some((a, b)) => {
                let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
                (b > 0.0 && a >= 0.0 && a < b).then_some(a / b)
            }
            None => t.parse::<f64>().ok(),
        }
    };
    let v = match toks.as_slice() {
        [one] => num(one)?,
        [whole, frac] if !whole.contains(['/', '.']) && frac.contains('/') => whole.parse::<f64>().ok()? + num(frac)?,
        _ => return None,
    };
    (v.is_finite() && v > 0.0).then_some(v)
}

/// The inches written at the end of `s` (`TYP. 4` → 4; `11 7/8` → 11.875).
fn tail_inches(s: &str) -> Option<f64> {
    let keep = |c: char| c.is_ascii_digit() || matches!(c, '/' | ' ' | '-' | '.');
    let start = s.char_indices().rev().take_while(|(_, c)| keep(*c)).last().map_or(s.len(), |(i, _)| i);
    let tail = s.get(start..)?.trim_start_matches(|c: char| !c.is_ascii_digit()).trim();
    inches_of(tail).or_else(|| tail.rsplit([' ', '-']).next().and_then(inches_of))
}

/// Whether the number at the end of `head` is a feet-and-inches dimension's inches (`21' - 5`).
fn after_feet(head: &str) -> bool {
    let keep = |c: char| c.is_ascii_digit() || matches!(c, '/' | ' ' | '-' | '.');
    let rest = head.trim_end_matches(keep);
    rest.ends_with(['\'', '\u{2019}', '\u{2032}'])
}

/// A layer as written: its thickness first (`3/4" SHEATHING`), then what it is.
fn lead_inches(part: &str) -> Option<(f64, &str)> {
    let q = part.find('"')?;
    let head = part.get(..q)?.trim();
    if head.is_empty() || !head.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | ' ' | '-' | '.')) {
        return None;
    }
    Some((inches_of(head)?, part.get(q + 1..)?.trim()))
}

fn has(u: &str, words: &[String]) -> bool {
    words.iter().any(|w| !w.is_empty() && u.contains(&w.to_ascii_uppercase()))
}

/// What a layer is called: its words in lower case, without the rule's filler words before them
/// (`THICK`, `DEEP`), to the first of its stop words (a spacing, `TYP.`).
fn name_of(w: &Words, material: &str) -> String {
    let up = material.to_ascii_uppercase();
    let end = w.name_stop.iter().filter(|s| !s.is_empty()).filter_map(|s| up.find(&s.to_ascii_uppercase())).min().unwrap_or(up.len());
    let mut m = up.get(..end).unwrap_or_default().trim();
    for _ in 0..4 {
        let next = w
            .name_skip
            .iter()
            .filter(|k| !k.is_empty())
            .find_map(|k| m.strip_prefix(k.to_ascii_uppercase().as_str()).filter(|rest| rest.is_empty() || rest.starts_with(' ')));
        match next {
            Some(rest) => m = rest.trim_start(),
            None => break,
        }
    }
    m.trim_end_matches(['.', ':']).trim().to_ascii_lowercase().chars().take(48).collect()
}

/// Whether a note gives a slab's thickness.
pub(crate) fn is_slab_note(text: &str) -> bool {
    read_with(words(), text).slab.is_some()
}

/// The granular base a note puts under a slab on grade (`6" CRUSHED STONE BASE`, `A 6-INCH THICK
/// COMPACTED LAYER OF 3/4" CLEAN STONE`, `A GRANULAR LAYER AT LEAST 6" THICK`): its inches and what
/// it is.
pub(crate) fn base_of(text: &str) -> Option<(f64, String)> {
    base_with(words(), text)
}

fn base_with(w: &Words, text: &str) -> Option<(f64, String)> {
    let raw: String = text.chars().take(MAX_TEXT).map(|c| if matches!(c, '\u{201d}' | '\u{2033}' | '\u{201c}') { '"' } else { c }).collect();
    let u = raw.to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ");
    if has(&u, &w.not_floor_words) || has(&u, &w.other_slab_words) {
        return None;
    }
    let (j, _) =
        w.base_words.iter().filter(|b| !b.is_empty()).filter_map(|b| u.find(&b.to_ascii_uppercase()).map(|j| (j, b))).min_by_key(|(j, _)| *j)?;
    let tail = u.get(j..).unwrap_or_default();
    let end = w.base_name_stop.iter().filter(|s| !s.is_empty()).filter_map(|s| tail.find(&s.to_ascii_uppercase())).min().unwrap_or(tail.len());
    let name: String = tail.get(..end).unwrap_or_default().trim().to_ascii_lowercase().chars().take(48).collect();
    let ok = |head: &str| tail_inches(head).filter(|v| !after_feet(head) && within(&w.base_in, *v));
    // Its thickness just before it (`6" CRUSHED STONE`, `6" CLEAN GRAVEL`: two words between at
    // most).
    let head = u.get(..j).unwrap_or_default().trim_end();
    if let Some(q) = head.rfind('"')
        && head.get(q + 1..).is_some_and(|between| between.split_whitespace().count() <= 2 && !between.contains(|c: char| c.is_ascii_digit()))
        && let Some(v) = head.get(..q).and_then(ok)
    {
        return Some((v, name));
    }
    // Else a layer's thickness a note gives with the words after it (`6-INCH THICK`, `6" LAYER`),
    // in a note that gives no slab's (whose thickness those words would be).
    if read_with(w, text).slab.is_some() {
        return None;
    }
    w.base_lead
        .iter()
        .filter(|l| !l.is_empty())
        .filter_map(|l| u.find(&l.to_ascii_uppercase()))
        .filter_map(|k| u.get(..k).and_then(ok).map(|v| (k, v)))
        .min_by_key(|(k, _)| *k)
        .map(|(_, v)| (v, name))
}

/// What a note says a floor is built of.
#[cfg(test)]
pub(crate) fn read_note(text: &str) -> NoteRead {
    read_with(words(), text)
}

fn read_with(w: &Words, text: &str) -> NoteRead {
    let raw: String = text.chars().take(MAX_TEXT).map(|c| if matches!(c, '\u{201d}' | '\u{2033}' | '\u{201c}') { '"' } else { c }).collect();
    let u = raw.to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let note = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = NoteRead::default();
    // A note about a wall (`3/4" PLYWOOD BACKING IN WALL`) gives no floor its layers.
    if !u.contains('"') || has(&u, &w.not_floor_words) {
        return out;
    }
    // A layered note: its layers top to bottom between the separators.
    let mut parts: Vec<String> = vec![u.clone()];
    for sep in w.separators.iter().filter(|s| !s.is_empty()).take(8) {
        let sep = sep.to_ascii_uppercase();
        parts = parts.iter().flat_map(|p| p.split(sep.as_str()).map(str::to_string).collect::<Vec<_>>()).take(MAX_LAYERS * 2).collect();
    }
    for part in parts.iter().take(MAX_LAYERS) {
        // A thickness after a qualifier (`NOMINAL 3/4"`) is the layer's.
        let mut p = part.trim();
        for _ in 0..4 {
            match w.lead_words.iter().filter(|l| !l.is_empty()).find_map(|l| p.strip_prefix(l.to_ascii_uppercase().as_str())) {
                Some(rest) => p = rest.trim_start(),
                None => break,
            }
        }
        let Some((v, material)) = lead_inches(p) else { continue };
        let said = |v: f64| (v, name_of(w, material), note.clone());
        if has(material, &w.member_words) {
            if out.member.is_none() && within(&w.member_in, v) {
                out.member = Some(said(v));
            }
            continue;
        }
        if has(part, &w.skip_words) {
            continue;
        }
        if has(material, &w.topping_words) {
            if out.topping.is_none() && within(&w.topping_in, v) {
                out.topping = Some(said(v));
            }
        } else if has(material, &w.deck_words) && out.deck.is_none() && within(&w.deck_in, v) {
            out.deck = Some(said(v));
        }
    }
    out.framing_named = out.member.is_some() || (out.framed() && has(&u, &w.member_words));
    // A slab: `4" THICK SLAB`, `SLAB THICKNESS = 5"` (not a framed floor's note, nor another
    // slab's: a patio, a pad). A feet-and-inches number (`21' - 5" SLAB WIDTH`) or one a
    // dimension word follows is a dimension, not a thickness.
    if !out.framed() && !has(&u, &w.member_words) && !has(&u, &w.other_slab_words) {
        let mut slab = None;
        for mark in w.slab_marks.iter().filter(|m| !m.is_empty()) {
            let mark = mark.to_ascii_uppercase();
            let Some(i) = u.find(&mark) else { continue };
            let head = u.get(..i).unwrap_or_default();
            let next = u.get(i + mark.len()..).unwrap_or_default().trim_start_matches([' ', '-', ',']);
            if after_feet(head) || w.dimension_words.iter().any(|d| !d.is_empty() && next.starts_with(&d.to_ascii_uppercase())) {
                continue;
            }
            if let Some(v) = tail_inches(head).filter(|v| within(&w.slab_in, *v)) {
                slab = Some(v);
                break;
            }
        }
        if slab.is_none() {
            for lead in w.slab_lead.iter().filter(|m| !m.is_empty()) {
                let lead = lead.to_ascii_uppercase();
                let Some(i) = u.find(&lead) else { continue };
                // The thickness right after it (`SLAB ON GRADE SHALL BE 6" THICK`, `SLAB
                // THICKNESS = MIN. 5"`), not a number further on.
                let mut rest = u.get(i + lead.len()..).unwrap_or_default().trim_start_matches([' ', '=', ':', '.']);
                for _ in 0..4 {
                    match w.lead_words.iter().filter(|l| !l.is_empty()).find_map(|l| rest.strip_prefix(l.to_ascii_uppercase().as_str())) {
                        Some(r) => rest = r.trim_start(),
                        None => break,
                    }
                }
                if let Some((v, _)) = lead_inches(rest).filter(|(v, _)| within(&w.slab_in, *v)) {
                    slab = Some(v);
                    break;
                }
            }
        }
        if let Some(v) = slab {
            let pt = ["POST-TENSIONED", "POST TENSIONED", "PT SLAB", "P.T."].iter().any(|k| u.contains(k));
            let grade = has(&u, &w.grade_words);
            let name = match (pt, grade) {
                (true, true) => "post-tensioned slab on grade",
                (true, false) => "post-tensioned slab",
                (false, true) => "slab on grade",
                (false, false) => "concrete slab",
            };
            out.slab = Some((v, name.into(), note.clone()));
        }
    }
    out
}

/// A slab note read for a level: what it gives, the sheet it is on, that sheet's rank
/// ([`sheet_rank`]) and whether it puts the slab on grade.
struct SlabSaid {
    said: Said,
    from: String,
    rank: u8,
    grade: bool,
}

/// How a note's sheet ranks when notes disagree: a structural sheet's first, then an
/// architectural one's (or the level's own plan, `""`), then any other's.
fn sheet_rank(sheet: &str) -> u8 {
    let number = sheet.trim();
    if number.is_empty() || !cadaddy_mepfix::sheet_facts::is_sheet_number(number) {
        return 1;
    }
    match cadaddy_mepfix::sheet_facts::discipline_of(number).as_str() {
        "S" => 0,
        "A" => 1,
        _ => 2,
    }
}

/// The slab the notes give a level, and what is noted when they disagree: the storey on grade a
/// note putting its slab on grade first, then the structural sheets over the architectural, then
/// the thickness the most notes give (the first of a tie).
fn pick_slab(slabs: &[SlabSaid], lowest: bool) -> (Option<Said>, Option<String>) {
    let key = |s: &SlabSaid| (u8::from(lowest && !s.grade), s.rank);
    let Some(best) = slabs.iter().map(key).min() else { return (None, None) };
    let group: Vec<&SlabSaid> = slabs.iter().filter(|s| key(s) == best).collect();
    let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let mut pick: Option<&SlabSaid> = None;
    let mut most = 0;
    for s in &group {
        let n = group.iter().filter(|o| same(o.said.0, s.said.0)).count();
        if n > most {
            most = n;
            pick = Some(s);
        }
    }
    let Some(pick) = pick else { return (None, None) };
    let mut values: Vec<f64> = Vec::new();
    for s in slabs {
        if !values.iter().any(|v| same(*v, s.said.0)) {
            values.push(s.said.0);
        }
    }
    let disagree = (values.len() > 1).then(|| {
        let each: Vec<String> = values
            .iter()
            .take(6)
            .map(|v| {
                let mut on: Vec<&str> = Vec::new();
                for s in slabs.iter().filter(|s| same(s.said.0, *v)) {
                    if !on.contains(&s.from.as_str()) && on.len() < 4 {
                        on.push(&s.from);
                    }
                }
                let n = slabs.iter().filter(|s| same(s.said.0, *v)).count();
                format!("{} ({} note{} on {})", cadaddy_walk3d::inches(*v), n, if n == 1 { "" } else { "s" }, on.join(", "))
            })
            .collect();
        format!(
            "for review: the slab notes disagree: {}; used {} from {} (a slab-on-grade note over a plain slab's on the storey on grade, a structural sheet over an architectural one, then the most notes)",
            each.join("; "),
            cadaddy_walk3d::inches(pick.said.0),
            pick.from
        )
    });
    (Some(pick.said.clone()), disagree)
}

/// A floor's assembly: its element's layers (top to bottom) and what is under them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Assembly {
    pub level: String,
    /// A framed floor (joists or trusses under its deck), else a slab.
    pub framed: bool,
    pub layers: Vec<Layer>,
    /// The members under a framed floor's deck (their depth, what they are, from where): their
    /// own pieces, never part of the element.
    pub member: Option<Said>,
    /// What was read and not used (a slab note on a framed floor).
    pub notes: Vec<String>,
}

impl Assembly {
    /// The element's thickness, inches.
    pub(crate) fn thickness_in(&self) -> f64 {
        self.layers.iter().map(|l| l.inches).sum::<f64>().max(0.0)
    }

    /// How its thickness is known: its least known layer's.
    pub(crate) fn status(&self) -> Status {
        self.layers.iter().map(|l| l.status).max().unwrap_or(Status::Default)
    }

    fn inches(&self, kind: Kind) -> Option<f64> {
        self.layers.iter().find(|l| l.kind == kind).map(|l| l.inches)
    }

    pub(crate) fn topping_in(&self) -> Option<f64> {
        self.inches(Kind::Topping)
    }

    pub(crate) fn deck_in(&self) -> Option<f64> {
        self.inches(Kind::Deck)
    }

    /// In words: `3/4" gypsum concrete on 3/4" sheathing on 11 7/8" i-joists (below)`.
    pub(crate) fn describe(&self) -> String {
        let mut parts: Vec<String> = self.layers.iter().map(|l| format!("{} {}", cadaddy_walk3d::inches(l.inches), l.name)).collect();
        if let Some((d, what, _)) = &self.member {
            parts.push(format!("{} {} (their own members)", cadaddy_walk3d::inches(*d), what));
        }
        if parts.is_empty() {
            return "no floor slab".into();
        }
        parts.join(" on ")
    }

    /// Where each layer is from.
    pub(crate) fn basis(&self) -> String {
        let mut seen: Vec<String> = Vec::new();
        for l in &self.layers {
            let s = format!("{}: {}", l.kind.word(), l.source);
            if !seen.contains(&s) {
                seen.push(s);
            }
        }
        seen.join("; ")
    }

    /// The element's build tags: `floor:framed|slab`, `thick_in:`, `thick_from:`, `topping_in:`,
    /// `deck_in:`, `assembly:` and `thick_basis:`.
    pub(crate) fn tags(&self) -> Vec<String> {
        let cut = |s: String| s.replace(':', " -").chars().take(MAX_TAG).collect::<String>();
        let mut t = vec![
            format!("floor:{}", if self.framed { "framed" } else { "slab" }),
            format!("thick_in:{}", round3(self.thickness_in())),
            format!("thick_from:{}", self.status().word()),
        ];
        if let Some(v) = self.topping_in() {
            t.push(format!("topping_in:{}", round3(v)));
        }
        if let Some(v) = self.deck_in() {
            t.push(format!("deck_in:{}", round3(v)));
        }
        if let Some((d, what, _)) = &self.member {
            t.push(format!("member_in:{}", round3(*d)));
            t.push(format!("member:{}", if what.to_ascii_uppercase().contains("TRUSS") { "truss" } else { "joist" }));
        }
        t.push(format!("assembly:{}", cut(self.describe())));
        t.push(format!("thick_basis:{}", cut(self.basis())));
        t
    }

    pub(crate) fn to_json(&self) -> Value {
        let layers: Vec<Value> = self
            .layers
            .iter()
            .map(|l| json!({key::KIND: l.kind.word(), "name": l.name, "inches": round3(l.inches), "status": l.status.word(), "source": l.source}))
            .collect();
        let mut v = json!({
            key::LEVEL: self.level, key::KIND: if self.framed { "framed" } else { "slab" }, "thickness_in": round3(self.thickness_in()),
            "status": self.status().word(), "assembly": self.describe(), "layers": layers,
        });
        if let Some((d, what, src)) = &self.member {
            v["members"] = json!({"depth_in": round3(*d), "what": what, "source": src});
        }
        if !self.notes.is_empty() {
            v["notes"] = json!(self.notes);
        }
        v
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// A floor element's build-up as its build tags keep it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Built {
    pub framed: bool,
    pub topping_in: Option<f64>,
    pub deck_in: Option<f64>,
    /// The members under the deck its notes name: depth, `joist` or `truss`.
    pub member: Option<(f64, String)>,
    /// Where its build-up is from.
    pub basis: String,
}

/// A floor element's build-up as its build tags keep it.
pub(crate) fn of_element(e: &Entity) -> Option<Built> {
    let kind = super::bimlook::made_tag(e, "floor")?;
    let num = |k: &str| super::bimlook::made_tag(e, k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0);
    let member = num("member_in").filter(|v| *v > 0.0).map(|d| (d, super::bimlook::made_tag(e, "member").unwrap_or("joist").to_string()));
    Some(Built {
        framed: kind.eq_ignore_ascii_case("framed"),
        topping_in: num("topping_in"),
        deck_in: num("deck_in"),
        member,
        basis: super::bimlook::made_tag(e, "thick_basis").unwrap_or_default().to_string(),
    })
}

/// The trade rules' slab on grade where the documents give none (post-tensioned where they
/// name post-tensioning): its inches, what it is and its basis.
fn grade_default(rules: &super::tradeatoms::Rules) -> Option<(f64, String, String)> {
    let (key, name) = if rules.fact("concrete.pt").is_some() {
        ("concrete.pt_slab_in", "post-tensioned slab on grade (default)")
    } else {
        ("concrete.slab_on_grade_in", "slab on grade (default)")
    };
    let v = rules.get(key).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0)?;
    Some((v, name.to_string(), rules.source_text(key)))
}

/// A slab floor element's thickness (inches) and how it is known, from its build tags: the one
/// thickness its slab's pour, mesh and vapor barrier take. None for a framed floor or one built
/// without its assembly.
pub(crate) fn slab_of(e: &Entity) -> Option<(f64, Source)> {
    let tag = |k: &str| super::bimlook::made_tag(e, k).filter(|v| !v.is_empty());
    if !tag("floor")?.eq_ignore_ascii_case("slab") {
        return None;
    }
    let t = tag("thick_in")?.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)?;
    Some((t, source(status_word(tag("thick_from")), tag("thick_basis").unwrap_or_default())))
}

/// How a floor element's thickness is known, from its `thick_from` tag.
fn status_word(w: Option<&str>) -> Status {
    match w {
        Some("documented") => Status::Documented,
        Some("derived") => Status::Derived,
        _ => Status::Default,
    }
}

/// A floor element's properties from its build tags: `type` (`slab`, `framed floor`),
/// `assembly` and `thickness` (inches), each sourced as the build knew it.
pub(crate) fn props_of(e: &Entity) -> Vec<(&'static str, cadaddy_doc::props::Prop)> {
    use cadaddy_doc::props::Prop;
    let tag = |k: &str| super::bimlook::made_tag(e, k).filter(|v| !v.is_empty());
    let Some(kind) = tag("floor") else { return Vec::new() };
    let src = source(status_word(tag("thick_from")), tag("thick_basis").unwrap_or_default());
    let mut out = vec![("type", Prop::new(if kind.eq_ignore_ascii_case("framed") { "framed floor" } else { "slab" }, src.clone()))];
    if let Some(a) = tag("assembly") {
        out.push(("assembly", Prop::new(a, src.clone())));
    }
    if let Some(t) = tag("thick_in").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0) {
        out.push(("thickness", Prop::new(t, src).with_unit("in")));
    }
    out
}

/// A property source for how a value of the assembly is known.
pub(crate) fn source(status: Status, basis: &str) -> Source {
    let kind = match status {
        Status::Documented => SourceKind::Note,
        Status::Derived => SourceKind::Rule,
        Status::Default => SourceKind::Default,
    };
    Source::from_doc(kind, &basis.chars().take(MAX_TAG).collect::<String>())
}

/// The notes on the plans in the drawing that say what a floor is built of: (words, where).
pub(crate) fn plan_notes(d: &Drawing) -> Vec<(String, Vec2)> {
    let w = words();
    let max = w.max_notes.clamp(1, 10_000);
    let ents: Vec<&Arc<Entity>> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).is_none() && matches!(e.kind, EntityKind::Text(_) | EntityKind::MText(_)))
        .take(2_000_000)
        .collect();
    let mut out = Vec::new();
    for (_, t, at, _) in super::perceive::texts(&ents) {
        if out.len() >= max {
            break;
        }
        if t.contains('"') && read_with(w, &t).is_assembly() {
            out.push((t, at));
        }
    }
    out
}

/// Most lines a stacked note is joined from, most texts a page is read for its notes.
const MAX_NOTE_LINES: usize = 5;
const MAX_PAGE_TEXTS: usize = 40_000;

/// Whether a line starts a note of its own (`1.`, `12)`, `A.`, `SG4.`).
fn starts_note(s: &str) -> bool {
    let t = s.trim_start();
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    let digits = t.chars().skip(letters).take_while(char::is_ascii_digit).count();
    let mark = t.chars().nth(letters + digits).is_some_and(|c| c == '.' || c == ')');
    mark && letters <= 4 && digits <= 3 && (digits > 0 || letters == 1)
}

/// Whether a line may start a note about a floor or its slab: it has a thickness, a mil or the
/// word SLAB.
fn may_start(u: &str) -> bool {
    u.contains('"') || u.contains('\u{201d}') || u.contains("INCH") || u.contains("MIL") || u.contains("SLAB")
}

/// A page's notes about a floor or its slab, each with its lines joined (a note printed one text
/// per line, numbered or stacked in a callout, left-aligned or centred): from a line that may
/// start one, each next line just under the one before, as tall, across the same width, until a
/// line that starts another numbered note. Kept: what gives a floor's layers or a slab, or the
/// slab on grade's vapor barrier, welded wire or base (`keep`).
pub(crate) fn page_notes(texts: &[cadaddy_mepfix::sheet_facts::TextItem], keep: &dyn Fn(&str) -> bool) -> Vec<String> {
    let w = words();
    let flat = |t: &&cadaddy_mepfix::sheet_facts::TextItem| t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0;
    let mut lines: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
        texts.iter().take(MAX_PAGE_TEXTS).filter(flat).filter(|t| t.height > 0.0 && t.height.is_finite() && t.at.is_finite()).collect();
    // Top to bottom.
    lines.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
    let span = |t: &cadaddy_mepfix::sheet_facts::TextItem| (t.at.x, t.at.x + t.value.chars().count() as f64 * 0.6 * t.height);
    let mut out: Vec<String> = Vec::new();
    for (i, first) in lines.iter().enumerate() {
        if out.len() >= w.max_notes.clamp(1, 10_000) {
            break;
        }
        if !may_start(&first.value.to_ascii_uppercase()) {
            continue;
        }
        let h = first.height;
        let mut text = vec![first.value.trim()];
        let mut cur = *first;
        for _ in 1..MAX_NOTE_LINES {
            let (c0, c1) = span(cur);
            // The lines just under the current one (the list is sorted top to bottom).
            let next = lines
                .iter()
                .skip(i + 1)
                .take_while(|l| cur.at.y - l.at.y <= 1.8 * h.max(l.height))
                .filter(|l| {
                    let dy = cur.at.y - l.at.y;
                    let (l0, l1) = span(l);
                    let overlap = c1.min(l1) - c0.max(l0);
                    dy > 0.5 * h && (l.height - h).abs() <= 0.25 * h && overlap >= 0.3 * (c1 - c0).min(l1 - l0).max(h)
                })
                .min_by(|a, b| (cur.at.y - a.at.y).total_cmp(&(cur.at.y - b.at.y)));
            let Some(next) = next else { break };
            if starts_note(&next.value) {
                break;
            }
            text.push(next.value.trim());
            cur = next;
        }
        let joined: String = text.join(" ").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TEXT).collect();
        if keep(&joined) && !out.contains(&joined) {
            out.push(joined);
        }
    }
    out
}

/// Whether a note is about the slab on grade, wherever it is printed: a slab note that puts it on
/// grade, its granular base, or its vapor barrier.
pub(crate) fn on_grade_note(text: &str) -> bool {
    let w = words();
    let u = text.to_ascii_uppercase();
    (has(&u, &w.grade_words) && read_with(w, text).slab.is_some()) || base_with(w, text).is_some() || (u.contains("VAPOR") && u.contains("MIL"))
}

/// Whether a note says what a floor is built of (a slab, a topping, a deck).
pub(crate) fn is_floor_note(text: &str) -> bool {
    read_with(words(), text).is_assembly()
}

/// Whether sheet point `p` is in `level`'s plan region (`whole`: a level without one holds the
/// whole drawing, as one storey's does).
fn in_region(level: &Level, p: Vec2, whole: bool) -> bool {
    match level.region {
        Some([x0, y0, x1, y1]) => p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1),
        None => whole,
    }
}

/// Everything a level's floor is resolved from beside its notes.
pub(crate) struct Context<'a> {
    pub spec: Option<&'a BuildingSpec>,
    /// The trades' documents' facts and rules.
    pub rules: &'a super::tradeatoms::Rules,
    /// The build's slab where nothing gives the floor, inches.
    pub default_in: f64,
    /// Whether that slab is the lowest storey's too (a person gave it, `slabThickness`, or a
    /// plain WALLGEN builds no trades); else the storey on grade nothing gives is the trade
    /// rules' slab on grade, the one its pour takes.
    pub slab_everywhere: bool,
}

/// A fact for `level` (one kept to it, else one for the whole building): its number and source.
fn fact_for(rules: &super::tradeatoms::Rules, key: &str, level: &str) -> Option<(f64, String)> {
    let mine = |f: &&super::tradeatoms::Fact| {
        f.scope.strip_prefix("level:").is_some_and(|code| code.trim().eq_ignore_ascii_case(level.trim()) || same_level(code, level))
    };
    let building = |f: &&super::tradeatoms::Fact| !f.scope.starts_with("level:") && !f.scope.starts_with("site");
    let f = rules.facts_of(key).find(mine).or_else(|| rules.facts_of(key).find(building))?;
    let n = f.number.filter(|n| n.is_finite() && *n > 0.0)?;
    let src = if f.quote.is_empty() { f.source.clone() } else { format!("{} (\"{}\")", f.source, f.quote.chars().take(60).collect::<String>()) };
    Some((n, src))
}

fn same_level(code: &str, name: &str) -> bool {
    let canon = |s: &str| cadaddy_walk3d::levels::level_or_code(s).map(|(c, _)| c);
    canon(code).is_some_and(|c| Some(c) == canon(name))
}

/// Each level's floor assembly (not the roofs, nor levels on other sheets), by name.
pub(crate) fn by_level(d: &Drawing, levels: &[Level], cx: &Context) -> Vec<Assembly> {
    let storeys: Vec<&Level> = levels.iter().filter(|l| l.sheet.is_none() && !super::wallgen::roof_level(levels, &l.name)).collect();
    let lowest =
        storeys.iter().filter(|l| l.elevation_ft.is_finite()).min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft)).map(|l| l.name.clone());
    let notes = plan_notes(d);
    let whole = storeys.len() == 1;
    storeys
        .iter()
        .map(|l| {
            let mine: Vec<(String, String)> = notes
                .iter()
                .filter(|(_, at)| in_region(l, *at, whole))
                .take(MAX_LEVEL_NOTES)
                .map(|(t, _)| (t.clone(), format!("{} plan", l.name)))
                .collect();
            resolve(l, lowest.as_deref() == Some(l.name.as_str()), &mine, cx)
        })
        .collect()
}

/// A level's floor assembly from its plan's notes (`(words, where)`) and the context.
pub(crate) fn resolve(level: &Level, lowest: bool, plan: &[(String, String)], cx: &Context) -> Assembly {
    let w = words();
    let name = level.name.clone();
    let mut read = NoteRead::default();
    // Every slab note read (not only the first): the floor's is picked from them by rank.
    let mut slabs: Vec<SlabSaid> = Vec::new();
    let mut add = |text: &str, from: &str, rank: u8| {
        let mut r = read_with(w, text);
        let tag = |s: &mut Option<Said>| {
            if let Some(x) = s.as_mut() {
                x.2 = format!("{from}: {}", x.2.chars().take(120).collect::<String>());
            }
        };
        for s in [&mut r.slab, &mut r.topping, &mut r.deck, &mut r.member] {
            tag(s);
        }
        if let Some(said) = r.slab.take() {
            let grade = has(&text.to_ascii_uppercase(), &w.grade_words);
            slabs.push(SlabSaid { said, from: from.chars().take(40).collect(), rank, grade });
        }
        read.add(r);
    };
    for (t, from) in plan.iter().take(MAX_LEVEL_NOTES) {
        add(t, from, sheet_rank(""));
    }
    let framing = cx.spec.and_then(|sp| sp.floor_framing_of(&name));
    if let Some(sp) = cx.spec {
        for n in sp.floor_notes_of(&name).into_iter().take(MAX_LEVEL_NOTES) {
            add(&n.text, if n.source.is_empty() { "the level's sheets" } else { n.source.as_str() }, sheet_rank(&n.source));
        }
    }
    if let Some(f) = framing
        && !f.source.is_empty()
    {
        // The framing note itself may give the deck and topping (`... ON 3/4" SHEATHING ON 16"
        // JOISTS`); its sheet is its prefix.
        let (from, text) = f.source.split_once(": ").unwrap_or(("the framing notes", f.source.as_str()));
        add(text, from, sheet_rank(from));
    }
    let mut notes = Vec::new();
    let (slab, disagree) = pick_slab(&slabs, lowest);
    read.slab = slab;
    notes.extend(disagree);
    let mut layers = Vec::new();
    // A storey on grade is framed only where its framing is documented (a framing plan's notes,
    // or joists or trusses a floor note names): a lone sheathing or plywood note there is some
    // other piece's (a wall's, a detail's), not its floor.
    let framed = if lowest { framing.is_some() || read.framing_named } else { read.framed() || framing.is_some() };
    if !framed {
        for (v, what, src) in [read.topping.take(), read.deck.take()].into_iter().flatten() {
            notes.push(format!(
                "a {} {what} note is not the floor of a storey on grade with no framing documented ({src})",
                cadaddy_walk3d::inches(v)
            ));
        }
    }
    let mut member = read.member.clone();
    if framed {
        if let Some((v, what, src)) = read.slab.take() {
            notes.push(format!("a {} {what} note on a framed floor is not its floor ({src})", cadaddy_walk3d::inches(v)));
        }
        match read.topping.take() {
            Some((v, what, src)) => layers.push(Layer { kind: Kind::Topping, name: what, inches: v, status: Status::Documented, source: src }),
            None => {
                if let Some((v, src)) = fact_for(cx.rules, "concrete.underlayment_in", &name).filter(|(v, _)| within(&w.topping_in, *v)) {
                    layers.push(Layer { kind: Kind::Topping, name: "underlayment".into(), inches: v, status: Status::Documented, source: src });
                }
            }
        }
        match read.deck.take() {
            Some((v, what, src)) => layers.push(Layer { kind: Kind::Deck, name: what, inches: v, status: Status::Documented, source: src }),
            None => {
                let v = cx.rules.num("framing.subfloor_in", 0.75);
                let documented = !cx.rules.is_default("framing.subfloor_in");
                let src = if documented {
                    cx.rules.source("framing.subfloor_in").doc.unwrap_or_default()
                } else {
                    super::provenance::rule(RULE).basis_for("the deck under the topping")
                };
                if within(&w.deck_in, v) {
                    layers.push(Layer {
                        kind: Kind::Deck,
                        name: "subfloor sheathing".into(),
                        inches: v,
                        status: if documented { Status::Documented } else { Status::Derived },
                        source: src,
                    });
                }
            }
        }
        if member.is_none()
            && let Some(f) = framing
            && f.depth_in.is_finite()
            && f.depth_in > 0.0
        {
            let what = if f.member == "truss" { "floor trusses" } else { "joists" };
            member = Some((f.depth_in, what.into(), if f.source.is_empty() { "the floor framing".into() } else { f.source.clone() }));
        }
    } else if let Some((v, what, src)) = read.slab.take() {
        layers.push(Layer { kind: Kind::Slab, name: what, inches: v, status: Status::Documented, source: src });
    } else if let Some(el) = cx.spec.and_then(|sp| {
        sp.concrete.elements.iter().find(|e| {
            e.kind.eq_ignore_ascii_case("slab")
                && (e.level.eq_ignore_ascii_case(&name) || sp.level_matching(&e.level).is_some_and(|i| sp.level_matching(&name) == Some(i)))
                && within(&w.slab_in, e.depth_in)
        })
    }) {
        layers.push(Layer {
            kind: Kind::Slab,
            name: "concrete slab".into(),
            inches: el.depth_in,
            status: Status::Documented,
            source: format!("the spec's concrete slab {}", el.id),
        });
    } else if let Some((v, src)) =
        lowest.then(|| fact_for(cx.rules, "concrete.slab_thickness_in", &name)).flatten().filter(|(v, _)| within(&w.slab_in, *v))
    {
        layers.push(Layer { kind: Kind::Slab, name: "slab on grade".into(), inches: v, status: Status::Documented, source: src });
    } else if let Some((v, name, src)) =
        (lowest && !cx.slab_everywhere && cx.default_in > 0.0).then(|| grade_default(cx.rules)).flatten().filter(|(v, _, _)| within(&w.slab_in, *v))
    {
        // The lowest storey's slab is on grade: the trade's slab on grade where nothing gives it,
        // the one thickness its floor and its pour share (fix-takeoff-ceiling-board-sheets-27x).
        layers.push(Layer { kind: Kind::Slab, name, inches: v, status: Status::Default, source: src });
    } else if cx.default_in > 0.0 && cx.default_in.is_finite() {
        layers.push(Layer {
            kind: Kind::Slab,
            name: "slab (default)".into(),
            inches: cx.default_in,
            status: Status::Default,
            source: "no slab or floor build-up in the documents read: the build's default slab thickness".into(),
        });
    }
    Assembly { level: name, framed, layers, member, notes }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(name: &str, el: f64, region: Option<[f64; 4]>) -> Level {
        Level { name: name.into(), elevation_ft: el, height_ft: 10.0, ceiling_ft: 9.0, region, base: None, attr: None, sheet: None }
    }

    #[test]
    fn the_rule_data_loads() {
        let w = words();
        assert!(!w.slab_marks.is_empty() && !w.topping_words.is_empty() && !w.deck_words.is_empty() && !w.member_words.is_empty());
        assert!(within(&w.slab_in, 4.0) && within(&w.deck_in, 0.75) && within(&w.topping_in, 1.5) && within(&w.member_in, 11.875));
        assert!(!super::super::provenance::rule(RULE).basis.is_empty());
    }

    #[test]
    fn a_layered_note_reads_top_to_bottom() {
        let r = read_note("3/4\" GYPSUM CONCRETE ON 3/4\" SHEATHING ON 11 7/8\" I-JOISTS");
        assert_eq!(r.topping.as_ref().map(|t| (t.0, t.1.as_str())), Some((0.75, "gypsum concrete")));
        assert_eq!(r.deck.as_ref().map(|t| (t.0, t.1.as_str())), Some((0.75, "sheathing")));
        assert_eq!(r.member.as_ref().map(|t| t.0), Some(11.875));
        assert!(r.slab.is_none());
        // Other ways of writing it.
        let r = read_note("3/4\" GYPCRETE ON NOMINAL 3/4\" THICK APA RATED SHEATHING");
        assert_eq!(r.deck.as_ref().map(|t| t.1.as_str()), Some("apa rated sheathing"));
        assert_eq!((r.topping.map(|t| t.0), r.deck.map(|t| t.0), r.member), (Some(0.75), Some(0.75), None));
        let r = read_note("SUPPORTED ON 16\" DEEP WOOD I-JOISTS SPACED @ 24\" OC. U.N.O.");
        assert_eq!(r.member.map(|t| (t.0, t.1)), Some((16.0, "wood i-joists".to_string())));
        let r = read_note("1-1/2\" gypcrete over 23/32\" T&G OSB subfloor over 16\" floor trusses");
        assert_eq!((r.topping.map(|t| t.0), r.deck.map(|t| t.0), r.member.map(|t| t.0)), (Some(1.5), Some(23.0 / 32.0), Some(16.0)));
    }

    #[test]
    fn slab_notes_give_the_slab() {
        let t = |s: &str| read_note(s).slab.map(|x| (x.0, x.1));
        assert_eq!(t("4\" THICK SLAB ON GRADE"), Some((4.0, "slab on grade".into())));
        assert_eq!(t("TYP. 5\" CONCRETE SLAB W/ 6X6 W2.9XW2.9 WWF"), Some((5.0, "concrete slab".into())));
        assert_eq!(t("SLAB THICKNESS = 6\""), Some((6.0, "concrete slab".into())));
        assert_eq!(t("4\" POST-TENSIONED SLAB ON GRADE"), Some((4.0, "post-tensioned slab on grade".into())));
        // Not a slab's thickness: out of range, a spacing, no slab named.
        assert_eq!(t("SLAB EDGE 24\" FROM GRID"), None);
        assert_eq!(t("2\" SLAB"), None);
        assert_eq!(t("12\" CMU WALL"), None);
    }

    #[test]
    fn spacings_and_fastenings_are_no_layers() {
        let r = read_note("SHEATHING NAILING: 6\" O.C. AT EDGES ON 16\" JOISTS");
        assert!(r.deck.is_none() && r.topping.is_none());
        let r = read_note("6\" O.C. SHEATHING");
        assert!(!r.is_assembly());
        // Hostile input never panics.
        for s in ["\"\"\"", "1/0\" SHEATHING", "99999999999999999999\" SLAB", "-\" ON \" ON", "\u{201d}", &"3/4\" ON ".repeat(500)] {
            let _ = read_note(s);
        }
        assert_eq!(inches_of("1/0"), None);
        assert_eq!(inches_of("11 7/8"), Some(11.875));
        assert_eq!(inches_of("1-1/2"), Some(1.5));
        assert_eq!(tail_inches("TYP. 4"), Some(4.0));
    }

    #[test]
    fn each_level_resolves_its_own_floor() {
        let rules = super::super::tradeatoms::Rules::default();
        let cx = Context { spec: None, rules: &rules, default_in: 6.0, slab_everywhere: false };
        let l1 = level("1", 0.0, None);
        let a = resolve(&l1, true, &[("4\" THICK SLAB ON GRADE".into(), "1 plan".into())], &cx);
        assert!(!a.framed);
        assert_eq!((a.thickness_in(), a.status()), (4.0, Status::Documented));
        let l2 = level("2", 10.0, None);
        let a = resolve(&l2, false, &[("3/4\" GYPSUM CONCRETE ON 3/4\" SHEATHING ON 11 7/8\" I-JOISTS".into(), "2 plan".into())], &cx);
        assert!(a.framed);
        assert_eq!((a.thickness_in(), a.topping_in(), a.deck_in(), a.status()), (1.5, Some(0.75), Some(0.75), Status::Documented));
        assert_eq!(a.member.as_ref().map(|m| m.0), Some(11.875));
        assert!(a.tags().iter().any(|t| t == "floor:framed") && a.tags().iter().any(|t| t == "thick_in:1.5"));
        // A topping alone: the deck is the trade rule's, marked derived.
        let a = resolve(&l2, false, &[("1 1/2\" GYPSUM CONCRETE TOPPING".into(), "2 plan".into())], &cx);
        assert_eq!((a.thickness_in(), a.status()), (2.25, Status::Derived));
        // Nothing: the default, marked.
        let a = resolve(&l2, false, &[], &cx);
        assert_eq!((a.thickness_in(), a.status()), (6.0, Status::Default));
        assert!(a.tags().iter().any(|t| t == "thick_from:default"));
    }

    #[test]
    fn the_storey_on_grade_nothing_gives_is_the_trades_slab_on_grade() {
        let rules = super::super::tradeatoms::Rules::default();
        let cx = Context { spec: None, rules: &rules, default_in: 6.0, slab_everywhere: false };
        let l1 = level("1", 0.0, None);
        // The lowest storey: the trade rules' slab on grade, marked a default with its basis.
        let a = resolve(&l1, true, &[], &cx);
        assert_eq!((a.framed, a.thickness_in(), a.status()), (false, 4.0, Status::Default));
        assert!(a.basis().contains("slab on grade"), "{}", a.basis());
        // A storey above: the build's slab.
        assert_eq!(resolve(&level("2", 10.0, None), false, &[], &cx).thickness_in(), 6.0);
        // A slab a person gave the build is every storey's.
        let given = Context { slab_everywhere: true, ..cx };
        assert_eq!(resolve(&l1, true, &[], &given).thickness_in(), 6.0);
        // A note still wins.
        assert_eq!(resolve(&l1, true, &[("5\" SLAB ON GRADE".into(), "1 plan".into())], &cx).thickness_in(), 5.0);
    }

    #[test]
    fn wall_notes_and_dimensions_give_no_floor() {
        // A wall's backing or sheathing note is no floor layer (Q6771).
        assert!(!read_note("3/4\" PLYWOOD BACKING IN WALL AT TV MOUNT").is_assembly());
        assert!(!read_note("5/8\" ROOF SHEATHING").is_assembly());
        // A feet-and-inches number, or one a dimension word follows, is no thickness.
        let t = |s: &str| read_note(s).slab.map(|x| x.0);
        assert_eq!(t("21' - 5\" SLAB WIDTH"), None);
        assert_eq!(t("32' - 3 1/2\" SLAB WIDTH"), None);
        assert_eq!(t("7\" SLAB WIDTH"), None);
        assert_eq!(t("4\" SLAB EDGE"), None);
        // Another slab's note (a dumpster pad, a patio) is not the storey's floor.
        assert_eq!(t("6\" CONCRETE SLAB AT DUMPSTER ENCLOSURE"), None);
        assert_eq!(t("4\" CONC. SLAB AT PATIO"), None);
    }

    #[test]
    fn slab_on_grade_notes_in_their_usual_forms() {
        let t = |s: &str| read_note(s).slab.map(|x| (x.0, x.1));
        let sog = |v: f64| Some((v, "slab on grade".to_string()));
        assert_eq!(t("SLABS ON GRADE SHALL BE 6\" THICK, REINFORCED WITH 6x6 W2.9xW2.9 WWR, OVER 10-MIL VAPOR BARRIER."), sog(6.0));
        assert_eq!(t("6\" THICK CONC SLAB-ON-GRADE"), sog(6.0));
        assert_eq!(t("5\" conc. slab on grade over vapor retarder, see struct."), sog(5.0));
        assert_eq!(t("5\" CONCRETE SLAB ON GRADE WITH 15 MIL VAPOR RETARDER OVER 6\" CRUSHED STONE BASE."), sog(5.0));
        assert_eq!(t("SLAB THICKNESS = MIN. 5\""), Some((5.0, "concrete slab".into())));
        assert_eq!(t("MIN. 4\" CONC. SLAB,"), Some((4.0, "concrete slab".into())));
        // A number further on is not the lead's.
        assert_eq!(t("SLAB ON GRADE SHALL BE PLACED OVER 4\" GRAVEL"), None);
    }

    #[test]
    fn the_base_under_a_slab_on_grade() {
        let b = |s: &str| base_of(s);
        assert_eq!(b("5\" CONCRETE SLAB ON GRADE WITH 15 MIL VAPOR RETARDER OVER 6\" CRUSHED STONE BASE."), Some((6.0, "crushed stone base".into())));
        assert_eq!(b("S4. SLABS TO BEAR ON A 6-INCH THICK COMPACTED LAYER OF 3/4\" CLEAN LIMESTONE"), Some((6.0, "clean limestone".into())));
        assert_eq!(b("5. Provide a granular layer at least 6\" thick under all floor slabs."), Some((6.0, "granular layer".into())));
        assert_eq!(b("SLAB SUPPORT: MINIMUM 5\u{201d} LAYER OF GRANULAR BASE CONSISTING OF WASHED STONE"), Some((5.0, "granular base".into())));
        assert_eq!(b("(6\" gravel by others)"), Some((6.0, "gravel by others".into())));
        // An aggregate's size, a structural fill's depth, no base word: none.
        assert_eq!(b("3/4\" CLEAN LIMESTONE"), None);
        assert_eq!(b("SLAB SUPPORTED ON 30 INCHES OF ENGINEERED STRUCTURAL FILL"), None);
        assert_eq!(b("4\" CONC. SLAB ON GRADE"), None);
        for s in ["\"\"\"", "GRAVEL\"", "-INCH GRAVEL", &"4\" GRAVEL ".repeat(400)] {
            let _ = base_of(s);
        }
    }

    #[test]
    fn a_note_about_the_slab_on_grade_wherever_printed() {
        assert!(on_grade_note("1. 5\" CONCRETE SLAB ON GRADE OVER 6\" CRUSHED STONE BASE"));
        assert!(on_grade_note("15 MIL VAPOR RETARDER UNDER ALL SLABS"));
        assert!(on_grade_note("MINIMUM 6\" LAYER OF GRANULAR BASE"));
        // A slab not on grade (a roof framing plan's), a note of no slab.
        assert!(!on_grade_note("6\" CONCRETE SLAB AT MECH. PLATFORM"));
        assert!(!on_grade_note("2X10 RAFTERS @ 16\" O.C."));
    }

    #[test]
    fn a_storey_on_grade_is_framed_only_where_its_framing_is_documented() {
        let rules = super::super::tradeatoms::Rules::default();
        let cx = Context { spec: None, rules: &rules, default_in: 6.0, slab_everywhere: false };
        let l1 = level("1", 0.0, None);
        // A lone sheathing note: the storey on grade stays a slab (the trade's, a default), the
        // note listed as not its floor.
        let a = resolve(&l1, true, &[("1/2\" SHEATHING,".into(), "1 plan".into())], &cx);
        assert!(!a.framed, "{a:?}");
        assert_eq!((a.thickness_in(), a.status()), (4.0, Status::Default));
        assert!(a.notes.iter().any(|n| n.contains("not the floor of a storey on grade")), "{:?}", a.notes);
        // Its joists named: a framed floor over a crawl space.
        let a = resolve(&l1, true, &[("3/4\" T&G PLYWOOD SUBFLOOR ON 2X10 JOISTS @ 16\" O.C.".into(), "1 plan".into())], &cx);
        assert!(a.framed, "{a:?}");
        assert_eq!(a.deck_in(), Some(0.75));
        // A storey above framed by a sheathing note as before.
        let a = resolve(&level("2", 10.0, None), false, &[("3/4\" SHEATHING".into(), "2 plan".into())], &cx);
        assert!(a.framed);
    }

    #[test]
    fn disagreeing_slab_notes_take_the_structural_slab_on_grade_and_say_so() {
        let rules = super::super::tradeatoms::Rules::default();
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10}],
            "floor_notes": [
                {"level": "L1", "text": "4\" CONC. SLAB ON GRADE", "source": "A-720"},
                {"level": "L1", "text": "4\" CONC. SLAB ON GRADE, SEE STRUCT.", "source": "A-720"},
                {"level": "L1", "text": "8\" THICK CONC SLAB REINF", "source": "S-930"},
                {"level": "L1", "text": "5\" THICK CONC SLAB-ON-GRADE", "source": "S-920"}
            ]
        }))
        .unwrap();
        let cx = Context { spec: Some(&sp), rules: &rules, default_in: 6.0, slab_everywhere: false };
        let a = resolve(&level("L1", 0.0, None), true, &[], &cx);
        assert_eq!((a.framed, a.thickness_in(), a.status()), (false, 5.0, Status::Documented), "{a:?}");
        assert!(a.basis().contains("S-920"), "{}", a.basis());
        let why = a.notes.iter().find(|n| n.contains("disagree")).cloned().unwrap_or_default();
        assert!(why.contains("4\"") && why.contains("A-720") && why.contains("8\"") && why.contains("used 5\""), "{why}");
        // Among one sheet's notes, the thickness the most give.
        assert_eq!(sheet_rank("S-920"), 0);
        assert_eq!(sheet_rank("A-720"), 1);
        assert_eq!(sheet_rank("M-1"), 2);
        assert_eq!(sheet_rank(""), 1);
    }

    #[test]
    fn a_pages_stacked_and_numbered_notes_are_joined() {
        use cadaddy_mepfix::sheet_facts::TextItem;
        let t = |v: &str, x: f64, y: f64, h: f64| TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 };
        let texts = vec![
            // A section's callout, centred one line under another.
            t("5\" conc. slab on", 750.0, 500.0, 9.5),
            t("grade over vapor", 746.0, 489.0, 9.5),
            t("retarder and base,", 740.0, 478.0, 9.5),
            t("see struct.", 772.0, 467.0, 9.5),
            // Another callout beside it, not under it.
            t("4\" CMU WALL", 1200.0, 489.0, 9.5),
            // General notes: a numbered note's next line joined, the next note its own.
            t("1. SLABS ON GRADE SHALL BE 6\" THICK, REINFORCED WITH 6x6 W2.9xW2.9 WWR,", 10.0, 900.0, 10.0),
            t("OVER 10-MIL VAPOR BARRIER.", 30.0, 887.0, 10.0),
            t("2. SLAB SUPPORT: MINIMUM 5\" LAYER OF GRANULAR BASE", 10.0, 874.0, 10.0),
            t("CONSISTING OF WASHED STONE.", 30.0, 861.0, 10.0),
        ];
        let keep = |s: &str| is_slab_note(s) || base_of(s).is_some() || s.to_ascii_uppercase().contains("VAPOR");
        let notes = page_notes(&texts, &keep);
        assert!(notes.contains(&"5\" conc. slab on grade over vapor retarder and base, see struct.".to_string()), "{notes:?}");
        assert!(
            notes.contains(&"1. SLABS ON GRADE SHALL BE 6\" THICK, REINFORCED WITH 6x6 W2.9xW2.9 WWR, OVER 10-MIL VAPOR BARRIER.".to_string()),
            "{notes:?}"
        );
        assert!(notes.iter().any(|n| n.starts_with("2. SLAB SUPPORT") && !n.contains("1.")), "{notes:?}");
        assert!(!notes.iter().any(|n| n.contains("CMU")), "{notes:?}");
        assert!(starts_note("SG4. THE SLAB") && starts_note("A. SLABS") && starts_note("12) X") && !starts_note("4\" SLAB"));
    }

    #[test]
    fn a_framed_level_ignores_a_slab_note_and_takes_its_framing() {
        let rules = super::super::tradeatoms::Rules::default();
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10}, {"name": "L2", "elevation_ft": 10, "height_ft": 10}],
            "floor_framing": [{"level": "L2", "member": "joist", "spacing_in": 24, "depth_in": 14, "source": "S-2: 14\" DEEP JOISTS @ 24\" OC"}],
            "floor_notes": [{"level": "L1", "text": "5\" CONCRETE SLAB ON GRADE", "source": "S-1"}]
        }))
        .unwrap();
        let cx = Context { spec: Some(&sp), rules: &rules, default_in: 6.0, slab_everywhere: false };
        let a = resolve(&level("L2", 10.0, None), false, &[("4\" CONCRETE SLAB AT PAD".into(), "L2 plan".into())], &cx);
        assert!(a.framed && a.notes.len() == 1, "{a:?}");
        assert_eq!((a.thickness_in(), a.status()), (0.75, Status::Derived));
        assert_eq!(a.member.as_ref().map(|m| m.0), Some(14.0));
        let a = resolve(&level("L1", 0.0, None), true, &[], &cx);
        assert_eq!((a.framed, a.thickness_in(), a.status()), (false, 5.0, Status::Documented));
        assert!(a.basis().contains("S-1"), "{}", a.basis());
    }
}
