//! Equipment no document places is not built (fix-unplaced-equipment-parked-outside): a piece
//! of equipment the schedules (or a one-line, a note, a rule) call for but no plan draws, set by
//! a build step at a stand-in place outside the building (a level's corner, an offset from the
//! footprint, the drawing's origin), stood where the documents put nothing: a range and a camera
//! side by side out on the site.
//!
//! The rule: what the field installs is where the documents put it. Equipment whose place no
//! plan draws and that stands outside its level's footprint, or that has no place at all, is
//! taken out of the model and the spec and listed as unplaced, with its schedule row, and asked
//! about (an RFI); nothing stands where the documents don't put it. What stays:
//!
//! - equipment a plan draws (its tag, its symbol, its outline), inside the building or out;
//! - equipment placed inside the building by a rule or a note (a panel along its room's wall, a
//!   range in the kitchen): completing the building, its provenance on it;
//! - site gear a rule sets outside on purpose (the utility's pad-mount transformer, a trade's
//!   site work), which says so of itself;
//! - a piece set beside another (a connection box, a relay, gear beside the gear it feeds): it
//!   stands or goes with that one;
//! - anything moved or placed by hand in the model.
//!
//! Whether a place is drawn is read from what the item says of itself: its `STATUS` and
//! `PROVENANCE`, its `status` and `position` sources and its `PLACEMENT`; an item that says
//! nothing of how it was placed is taken as drawn.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet};

use cadaddy_doc::Drawing;
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{BuildingSpec, MepEquipment};
use serde_json::{Value, json};

use super::propfill::Footprints;

/// Equipment looked at, at most (hostile specs).
const MAX_EQUIPMENT: usize = 200_000;
/// Links followed from a piece to the one it is set beside, at most.
const MAX_HOPS: usize = 16;
/// Items listed in a report, and RFIs raised, at most.
const MAX_LISTED: usize = 200;
const MAX_RFIS: usize = 50;
/// Schedule row fields carried in a listing, at most, and their length.
const MAX_ROW_FIELDS: usize = 12;
const MAX_FIELD_CHARS: usize = 120;
/// The RFI topic.
pub(crate) const TOPIC: &str = "equipment: no drawn position";

/// How an item's place came about, by what it says of itself.
#[derive(Clone, Debug, PartialEq)]
enum Placement {
    /// Where a plan draws it (or nothing says otherwise), or outside on purpose (site gear).
    Drawn,
    /// Set beside another piece (its tag): it goes with that one.
    Beside(String),
    /// A place no plan draws (proposed, inferred, for review): why.
    NotDrawn(String),
    /// No place at all (no box, or the empty box at the drawing's origin).
    Nowhere,
}

/// A piece of equipment taken out: no plan draws where it goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Unplaced {
    pub tag: String,
    pub kind: String,
    pub level: String,
    pub title: String,
    /// Why it is not built.
    pub why: String,
    /// What had placed it (its position source).
    pub placed_by: String,
    /// How far outside its level's footprint it stood (feet); None when it had no place.
    pub outside_ft: Option<f64>,
    /// The sheet that calls for it, when the item names one.
    pub sheet: String,
    /// Its schedule row as read (its properties).
    pub row: BTreeMap<String, String>,
}

impl Unplaced {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "tag": self.tag,
            key::KIND: self.kind,
            key::LEVEL: self.level,
            "title": self.title,
            "why": self.why,
            "placed_by": self.placed_by,
            "outside_ft": self.outside_ft.map(|f| (f * 10.0).round() / 10.0),
            "sheet": self.sheet,
            "row": self.row,
        })
    }
}

/// A text as lower-case words' start: `PROPOSED: beside …` → `proposed: beside …`.
fn low(v: &str) -> String {
    v.trim().to_ascii_lowercase()
}

/// Whether `v` (a status) says the place is not drawn.
fn not_drawn_status(v: &str) -> bool {
    let v = low(v);
    ["proposed", "inferred"].iter().any(|w| v == *w)
}

/// Whether `v` (a placement or position text) starts by saying the place is not drawn.
fn not_drawn_place(v: &str) -> bool {
    let v = low(v);
    ["proposed", "review", "inferred"].iter().any(|w| v.starts_with(w))
}

/// The tag a placement text sets the piece beside (`beside CAM-1 (rules data)` → `CAM-1`).
fn beside_tag(v: &str) -> Option<String> {
    let at = v.to_ascii_lowercase().find("beside ")?;
    let rest = v.get(at + "beside ".len()..)?.trim_start();
    let tag: String = rest.chars().take_while(|c| !(c.is_whitespace() || matches!(c, ',' | '(' | ')' | ';'))).take(64).collect();
    (!tag.is_empty()).then_some(tag)
}

/// Whether site gear: set outside the building on purpose by its own rule or site plan.
fn on_site(e: &MepEquipment) -> bool {
    super::utilityxfmr::is_site(e) || e.sources.contains_key(super::sitework::MARK)
}

/// How `e`'s place came about.
fn placement(e: &MepEquipment) -> Placement {
    let coords = || e.min.iter().chain(&e.max);
    if !coords().all(|v| v.is_finite()) || coords().all(|v| *v == 0.0) {
        return Placement::Nowhere;
    }
    if on_site(e) {
        return Placement::Drawn;
    }
    let prop = |k: &str| e.properties.get(k).map(String::as_str).unwrap_or_default();
    let source = |k: &str| e.sources.get(k).map(String::as_str).unwrap_or_default();
    let texts = [source("position"), prop("PLACEMENT")];
    if let Some(t) = texts.iter().find_map(|t| beside_tag(t)).or_else(|| Some(prop("FOR").trim().to_string()).filter(|t| !t.is_empty())) {
        return Placement::Beside(t);
    }
    own_marks(e)
}

/// What `e` says of its own place, a piece set beside another left aside.
fn own_marks(e: &MepEquipment) -> Placement {
    let prop = |k: &str| e.properties.get(k).map(String::as_str).unwrap_or_default();
    let source = |k: &str| e.sources.get(k).map(String::as_str).unwrap_or_default();
    let position = source("position");
    if let Some(t) = [position, prop("PLACEMENT")].into_iter().find(|t| not_drawn_place(t)) {
        return Placement::NotDrawn(t.to_string());
    }
    if [prop("STATUS"), prop("PROVENANCE"), source("status")].into_iter().any(not_drawn_status) {
        let what = if position.is_empty() { prop("BASIS") } else { position };
        return Placement::NotDrawn(if what.is_empty() { "proposed (no plan draws it)".to_string() } else { what.to_string() });
    }
    Placement::Drawn
}

/// The plan middle of `e`'s box.
fn centre(e: &MepEquipment) -> Vec2 {
    Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0)
}

/// The spec's equipment no plan places, each with its index in `sp.mep.equipment`: one no
/// document draws standing more than [`super::propfill::OUTSIDE_FLOOR_FT`] outside its level's
/// footprint (`fps`), one with no place at all, and one set beside such a piece. `kept`: tags
/// (upper case) placed by hand, which always stay.
pub(crate) fn find(sp: &BuildingSpec, fps: &Footprints, kept: &BTreeSet<String>) -> Vec<(usize, Unplaced)> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let all: Vec<&MepEquipment> = sp.mep.equipment.iter().take(MAX_EQUIPMENT).collect();
    let up = |t: &str| t.trim().to_ascii_uppercase();
    let index_of = |tag: &str, level: &str| {
        let t = up(tag);
        all.iter().position(|e| up(&e.tag) == t && e.level.eq_ignore_ascii_case(level)).or_else(|| all.iter().position(|e| up(&e.tag) == t))
    };
    // Each item's own verdict: None stays; Some((why, outside)) goes.
    let own = |e: &MepEquipment, p: &Placement| -> Option<(String, Option<f64>)> {
        if kept.contains(&up(&e.tag)) {
            return None;
        }
        match p {
            Placement::Nowhere => Some(("no plan draws where it goes and the build gave it no place".to_string(), None)),
            Placement::NotDrawn(how) => {
                let off = fps.outside(&e.level, centre(e))? / upf;
                (off.is_finite() && off > super::propfill::OUTSIDE_FLOOR_FT)
                    .then(|| (format!("no plan draws where it goes; it had been set {off:.1} ft outside {}'s footprint ({how})", e.level), Some(off)))
            }
            _ => None,
        }
    };
    let mut verdicts: Vec<Option<Option<(String, Option<f64>)>>> = vec![None; all.len()];
    for i in 0..all.len() {
        // Follow the pieces set beside others to the one that stands by itself.
        let mut chain: Vec<usize> = vec![i];
        let mut at = i;
        let mut verdict: Option<(String, Option<f64>)> = None;
        for _ in 0..MAX_HOPS {
            if let Some(Some(v)) = verdicts.get(at) {
                verdict = v.clone();
                break;
            }
            let Some(e) = all.get(at) else { break };
            match placement(e) {
                Placement::Beside(t) => match index_of(&t, &e.level).filter(|j| !chain.contains(j)) {
                    Some(j) => {
                        chain.push(j);
                        at = j;
                    }
                    // Beside nothing the spec has: what it says of its own place.
                    None => {
                        verdict = own(e, &own_marks(e));
                        break;
                    }
                },
                p => {
                    verdict = own(e, &p);
                    break;
                }
            }
        }
        // Each piece of the chain goes (or stays) with the one at its end; a piece placed by hand
        // always stays, and so do those beside it.
        let mut carried = verdict;
        for &k in chain.iter().rev() {
            let Some(e) = all.get(k) else { continue };
            if kept.contains(&up(&e.tag)) {
                carried = None;
            }
            if let Some(slot) = verdicts.get_mut(k)
                && slot.is_none()
            {
                *slot = Some(carried.clone());
            }
        }
    }
    let mut out = Vec::new();
    for (i, v) in verdicts.into_iter().enumerate() {
        let (Some(Some((why, outside_ft))), Some(e)) = (v, all.get(i)) else { continue };
        let lead = match placement(e) {
            Placement::Beside(t) if index_of(&t, &e.level).is_some() => format!("set beside {t}, which is not placed: {why}"),
            _ => why,
        };
        let prop = |k: &str| e.properties.get(k).cloned().unwrap_or_default();
        let source = |k: &str| e.sources.get(k).cloned().unwrap_or_default();
        let placed_by = [source("position"), prop("PLACEMENT"), prop("BASIS")].into_iter().find(|t| !t.trim().is_empty()).unwrap_or_default();
        let sheet = [prop("TAG_SHEET"), source("sheet"), source("called")].into_iter().find(|t| !t.trim().is_empty()).unwrap_or_default();
        let row = e.properties.iter().take(MAX_ROW_FIELDS).map(|(k, v)| (k.clone(), v.chars().take(MAX_FIELD_CHARS).collect())).collect();
        out.push((
            i,
            Unplaced {
                tag: e.tag.clone(),
                kind: e.kind.clone(),
                level: e.level.clone(),
                title: e.title.clone(),
                why: lead,
                placed_by: placed_by.chars().take(MAX_FIELD_CHARS * 2).collect(),
                outside_ft,
                sheet,
                row,
            },
        ));
    }
    out
}

/// Take the equipment no plan places out of the spec and the model (its built elements and
/// their pads, by tag and level): what was taken, each with why. Equipment moved or placed by
/// hand stays.
pub(crate) fn take_out(d: &mut Drawing, sp: &mut BuildingSpec) -> Vec<Unplaced> {
    if sp.mep.equipment.is_empty() {
        return Vec::new();
    }
    let up = |t: &str| t.trim().to_ascii_uppercase();
    let is_equipment = |e: &cadaddy_doc::Entity| super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment"));
    let kept: BTreeSet<String> = d
        .model
        .iter()
        .filter(|e| is_equipment(e) && super::overrides::hand_edited(e))
        .filter_map(|e| super::bimlook::made_tag(e, "tag").map(up))
        .collect();
    let fps = Footprints::of(d, sp);
    let found = find(sp, &fps, &kept);
    if found.is_empty() {
        return Vec::new();
    }
    let gone: BTreeSet<usize> = found.iter().map(|(i, _)| *i).collect();
    let keys: BTreeSet<(String, String)> = found.iter().map(|(_, u)| (up(&u.tag), u.level.to_ascii_lowercase())).collect();
    let pads: BTreeSet<(String, String)> = keys.iter().map(|(t, l)| (format!("PAD-{t}"), l.clone())).collect();
    let mut k = 0usize;
    sp.mep.equipment.retain(|_| {
        let keep = !gone.contains(&k);
        k += 1;
        keep
    });
    let handles: Vec<cadaddy_doc::Handle> = d
        .model
        .iter()
        .filter(|e| {
            let Some(tag) = super::bimlook::made_tag(e, "tag").map(up) else { return false };
            let level = super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase();
            let key = (tag, level);
            (is_equipment(e) && keys.contains(&key)) || pads.contains(&key)
        })
        .map(|e| e.handle)
        .collect();
    for h in handles {
        d.model.remove(h);
    }
    found.into_iter().map(|(_, u)| u).collect()
}

/// One review item per piece taken out (at most [`MAX_RFIS`]), into the spec's RFIs (an earlier
/// build's item for the same piece is brought up to date): their ids.
pub(crate) fn raise_rfis(sp: &mut BuildingSpec, list: &[Unplaced]) -> Vec<String> {
    let mut ids = Vec::new();
    for u in list.iter().take(MAX_RFIS) {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("{}|{}", u.tag.to_ascii_uppercase(), u.level.to_ascii_lowercase()).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-U{:08x}", h as u32);
        let name = if u.title.trim().is_empty() { u.kind.replace('_', " ") } else { u.title.clone() };
        let kind = cadaddy_walk3d::RfiKind::Requirement;
        let rfi = cadaddy_walk3d::Rfi {
            id: id.clone(),
            kind: Some(kind),
            severity: kind.severity(),
            level: u.level.clone(),
            sheets: if u.sheet.trim().is_empty() { Vec::new() } else { vec![u.sheet.clone()] },
            about: format!("{name} {}: where it goes", u.tag),
            issue: format!("The documents call for {name} {}, but no plan draws where it goes: {}.", u.tag, u.why),
            assumed: "Not built and not counted where it had been set: listed as unplaced until its place is given.".to_string(),
            proposed: Some(format!("Show where {} goes on the plans (or confirm it is not in this work)", u.tag)),
            topic: TOPIC.to_string(),
            ..cadaddy_walk3d::Rfi::default()
        };
        let room = sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS;
        match sp.rfis.iter_mut().find(|r| r.id == id) {
            Some(old) => {
                old.issue = rfi.issue;
                old.assumed = rfi.assumed;
                old.sheets = rfi.sheets;
            }
            None if room => sp.rfis.push(rfi),
            None => continue,
        }
        ids.push(id);
    }
    ids
}

/// The report of what was taken out: the count and the first [`MAX_LISTED`].
pub(crate) fn report(list: &[Unplaced], rfis: &[String]) -> Value {
    json!({
        "count": list.len(),
        "items": list.iter().take(MAX_LISTED).map(Unplaced::to_json).collect::<Vec<_>>(),
        "rfis": rfis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(tag: &str, at: [f64; 2], props: &[(&str, &str)], sources: &[(&str, &str)]) -> MepEquipment {
        MepEquipment {
            tag: tag.into(),
            kind: "unit".into(),
            level: "Level 1".into(),
            min: at,
            max: [at[0] + 24.0, at[1] + 24.0],
            height_ft: 3.0,
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            sources: sources.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..MepEquipment::default()
        }
    }

    #[test]
    fn a_place_is_read_from_what_the_item_says_of_itself() {
        let p = |props: &[(&str, &str)], sources: &[(&str, &str)]| placement(&unit("X-1", [10.0, 10.0], props, sources));
        assert_eq!(p(&[], &[]), Placement::Drawn, "saying nothing: drawn");
        assert_eq!(p(&[("STATUS", "derived")], &[("position", "M-1 tag X-1")]), Placement::Drawn);
        assert!(matches!(p(&[("STATUS", "proposed")], &[]), Placement::NotDrawn(_)));
        assert!(matches!(p(&[], &[("status", "Inferred")]), Placement::NotDrawn(_)));
        assert!(matches!(p(&[("PLACEMENT", "review: no gear to stand beside")], &[]), Placement::NotDrawn(_)));
        assert_eq!(p(&[("STATUS", "proposed")], &[("position", "beside CAM-1 (rules data)")]), Placement::Beside("CAM-1".into()));
        assert_eq!(p(&[("FOR", "EQ-9")], &[]), Placement::Beside("EQ-9".into()));
        // Site gear stands outside on purpose, though proposed.
        assert_eq!(
            p(
                &[("PLACEMENT", "proposed: clearance rule")],
                &[("status", "proposed"), (super::super::utilityxfmr::SITE_SOURCE, "outside the building")]
            ),
            Placement::Drawn
        );
        let mut none = unit("X-2", [0.0, 0.0], &[], &[]);
        none.max = [0.0, 0.0];
        assert_eq!(placement(&none), Placement::Nowhere);
        none.min = [f64::NAN, 0.0];
        assert_eq!(placement(&none), Placement::Nowhere);
        assert_eq!(beside_tag("proposed: beside MDP, the gear it feeds"), Some("MDP".into()));
        assert_eq!(beside_tag("no word of it"), None);
    }
}
