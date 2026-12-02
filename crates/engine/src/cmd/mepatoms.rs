//! MEP atoms (Q6157): the electrical runs as the pieces a crew installs, each one model element
//! with its own properties and 3D body, so a count is a lookup.
//!
//! - **Raceway**: each conduit stick (its trade size, material, length up to its stock length,
//!   a cut piece as its own length), each coupling, connector, elbow (by size and angle), offset,
//!   strap, locknut and bushing.
//! - **Cable** (NM, MC, AC, SER): each run from its source (a panel or the box upstream) to its
//!   device box, with its type, conductor size and count, length and supports.
//! - **Wire**: each conductor pulled in a raceway (size, insulation, colour, length).
//! - **Boxes**: each device's box (4" square, 4-11/16", device box, octagon, fan, floor box) with
//!   its volume, and the plaster ring on a wall box; a junction box where three runs meet.
//!
//! Every atom says what it connects to (`connects`: handles), its run, its circuit and its
//! system, so the chain gear → feeder → panel → branch → box → device is a walkable graph
//! (`bim.chain`). The model keeps a count index by kind, size, type, level, room, circuit and
//! system (`atoms/index.json` among the drawing's embedded files): `bim.count` answers from it,
//! the BOM reads it, `bim.atoms.edit` keeps it current.
//!
//! What each piece is made of comes from the rules data (`mepatoms.json`: stock lengths, NEC
//! support spacing, box volumes of NEC Table 314.16(A), conductor colours), every value with its
//! source; a material or wiring method the documents name wins over the defaults there.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use cadaddy_doc::props::{self, Prop, Source, SourceKind};
use cadaddy_doc::{Drawing, Entity, Handle};
use cadaddy_geom::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

pub(crate) mod bodyfollow;
pub(crate) mod boxcircuit;
pub(crate) mod boxclear;
pub(crate) mod build;
pub(crate) mod erasedlegs;
pub(crate) mod follow;
pub(crate) mod jboxaccess;
pub(crate) mod joinfix;
pub(crate) mod place;
pub(crate) mod retype;
pub(crate) mod splices;
pub(crate) mod supportfollow;
pub(crate) mod supports;
pub(crate) mod wirefollow;

/// The rules data.
const RULES: &str = include_str!("mepatoms.json");
/// The count index among the drawing's embedded files.
pub(crate) const INDEX_FILE: &str = "atoms/index.json";
/// The property that marks an atom (its kind).
pub(crate) const ATOM_KEY: &str = "atom";
/// Most elements looked at, index rows kept, nodes walked (hostile drawings).
pub(crate) const MAX_ELEMENTS: usize = 2_000_000;
const MAX_ROWS: usize = 500_000;
const MAX_WALK: usize = 200_000;
/// Most pieces one run is cut into.
const MAX_PIECES: usize = 20_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("bim.count", "Count Model Pieces", run_count)
            .params("{kind?: conduit|coupling|connector|elbow|bend|offset|strap|locknut|bushing|box|ring|cable|wire|breaker (a panel's, from its schedule row), a building piece (pour, rebar, mesh, tendon, anchor, chair, vapor_barrier, stud, track, plate, header, blocking, backing, sheathing, furring, joist, rim, truss, cmu, sheet, corner_bead, tape, compound, screws, batt, board, firestop, paint, flooring, base, tile, grid_main, grid_tee, wall_angle, frame, hardware_set, accessory, casework), a door or window, or a device kind (receptacle, switch, luminaire and the like), trade?: concrete|framing|drywall|insulation|firestopping|finishes|openings|specialties|masonry, item?: part of what it is bought as, size?: trade or conductor size (1\", #12, 4\" square, 5/8\", 3 5/8\"), type?: part of the type (EMT, NM 12/2, THHN, Type X), level?, room?, circuit?: panel and circuit (LP1-3), system?, made?: drawn|derived|inferred, group_by?: kind|item|size|type|level|room|circuit|system|trade|made, verify?: bool (recount every element and compare), refresh?: bool (rebuild the stored index from the elements)} → {count, length_ft, estimated (how many of them are on an estimated route), by_made: {drawn, derived, inferred} (each a total: what the documents draw, what was derived from a matching source, what a rule inferred), area_sf?, volume_cf?, volume_cy?, weight_lb?, pieces? (when an element stands for several: a box of screws, a run of chairs), rows?: [{value of the group_by dimension, count, length_ft, estimated, area_sf?, volume_cf?, volume_cy?, weight_lb?, pieces?}], from: index|recount, index_rows, ms, verify?: {count, length_ft, matches, recount_ms}}: counts of the built model's pieces from its stored index, no recompute")
            .noundo(),
        CommandSpec::new("bim.atoms.edit", "Edit Model Piece", run_edit)
            .params("{handle, length_ft?: feet (a conduit stick, a cable, a wire: its new length), size?: text (trade size, conductor size), type?: text (material, cable type: a piece of a raceway or cable takes its new type's item, as if laid with it; a type the rules do not know is refused)} → {handle, kind, before: {size, type, item, length_ft}, after: {size, type, item, length_ft}, followed: [{handle, kind, before: {type, item}, after: {type, item}}] (a stick re-typed: its couplings, connectors, straps and field bends, a coupling to a piece of another type a combination coupling), bends?: {before, after} (a stick's bends: kept where they are, its last leg longer or shorter; a length that would cut a bend off is refused), index: {rows, count}}: change one piece of a run; its 3D body and the model's count index follow"),
        CommandSpec::new("bim.chain", "Walk the Feed", run_chain)
            .params("{handle, limit?: elements (2000)} → {from, breaker?: {handle, type, trip_a, poles, load, panel, source_row} (its circuit's breaker in the panel), path: [{handle, kind, item, size, circuit}], source: {handle, kind, tag}?, upstream: [{handle, tag}] (gear above the panel), circuit?: {system, name, source} (a fire alarm element's circuit), length_ft (raceway or cable on the path)}: from a device (or any piece) back to its panel through its box, raceway or cable, then up the feeders; a fire alarm device along its own circuit's cable to the power supply or control panel that circuit leaves, then up to the panel")
            .noundo(),
    ]
    .into_iter()
    .chain(wirefollow::specs())
    .collect()
}

// ─── Rules ───────────────────────────────────────────────────────────────────

/// One raceway material's pieces and supports.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Raceway {
    pub words: Vec<String>,
    pub stock_ft: f64,
    pub stock_source: String,
    pub strap_max_ft: f64,
    /// `[largest trade size (in), spacing (ft)]`, smallest first: overrides `strap_max_ft`.
    pub strap_by_size: Vec<[f64; 2]>,
    pub strap_from_end_ft: f64,
    pub strap_source: String,
    pub stick: String,
    pub coupling: String,
    pub connector: String,
    pub elbow: String,
    pub offset: String,
    pub strap: String,
    /// Trade sizes up to this (inches) are bent by hand (a field bend, no fitting); 0: always
    /// elbows.
    pub field_bend_max_in: f64,
    pub field_bend: String,
    pub field_offset: String,
    pub field_bend_source: String,
    /// The most degrees of bends between pull points.
    pub max_bends_deg: f64,
    pub max_bends_source: String,
    /// Its connectors take no locknut (they snap into the knockout).
    pub no_locknut: bool,
    pub no_locknut_source: String,
    /// A run this short or shorter (feet) takes no strap: a flexible whip at its termination
    /// (Q6748); 0: every run is strapped.
    pub unsupported_max_ft: f64,
    pub unsupported_source: String,
}

impl Raceway {
    /// The longest span between supports for a trade size, feet.
    fn strap_spacing(&self, size_in: f64) -> f64 {
        self.strap_by_size.iter().find(|r| size_in <= r[0] + 1e-9).map_or(self.strap_max_ft, |r| r[1])
    }
}

/// One cable type's supports and fittings.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct CableRule {
    pub words: Vec<String>,
    pub strap_max_ft: f64,
    pub strap_from_box_ft: f64,
    pub strap_source: String,
    pub item: String,
    pub strap: String,
    pub connector: String,
}

/// A box as stock: its item, size, depth, outside dimensions and volume.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BoxRule {
    pub item: String,
    pub size: String,
    pub depth_in: f64,
    /// Width, height, depth, inches.
    pub dims_in: [f64; 3],
    pub cubic_in: f64,
    pub material: String,
    /// How many devices side by side it holds (0: one).
    pub gangs: usize,
    /// The largest raceway (trade size, inches) its knockouts take (0: not limited, a cable box).
    pub max_raceway_in: f64,
    pub source: String,
}

impl BoxRule {
    /// How many devices side by side it holds.
    pub(crate) fn holds(&self) -> usize {
        self.gangs.max(1)
    }
}

/// How devices side by side in one wall share a box (`gang`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct GangRule {
    /// The box kinds that gang, each with its family: devices gang only within one.
    pub families: BTreeMap<String, String>,
    /// Farthest apart along the wall, inches (centre to centre of neighbours).
    pub reach_in: f64,
    /// Most their mounting heights differ, inches.
    pub height_in: f64,
    /// Most they stand off one another across the wall's face, inches.
    pub face_in: f64,
    /// Most devices in one box.
    pub max: usize,
    /// The box (a `boxes` key) for 1, 2, 3… gangs, on raceway and on cable.
    pub raceway: Vec<String>,
    pub cable: Vec<String>,
    pub source: String,
    /// The families that may share one box when a keynote says to gang them (power devices; low
    /// voltage never with power).
    pub power_families: Vec<String>,
    /// Why a gang's devices stand at one height, and which (Q6335).
    pub height_source: String,
    /// A device placed or moved by hand gangs only side by side (Q6746): at most this far between
    /// its body and the next's along the wall, inches, and this far off its height.
    pub placed_gap_in: f64,
    pub placed_height_in: f64,
    /// How far in front of their faces the line between two devices is looked along for a wall
    /// between them (two rooms: no shared box), inches (Q6746).
    pub room_probe_in: f64,
    /// Why: one room's devices, a hand-placed device side by side only.
    pub placed_source: String,
}

/// The box a kind of device takes, on raceway and on cable, and whether it takes a ring.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BoxChoice {
    /// The box (a `boxes` key) on raceway and on cable; empty: no box of ours.
    pub raceway: String,
    pub cable: String,
    pub ring: bool,
    /// Its ring when not the rules' `ring` (`4" round` at a luminaire).
    pub ring_size: String,
    /// Why, where it is not the rules' `box_source` (no box).
    pub source: String,
}

/// A plaster ring as stock.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct RingRule {
    pub item: String,
    pub size: String,
    pub depth_in: f64,
    pub source: String,
}

/// What conductors of one material are bought as (`feeder_conductors`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ConductorKind {
    pub insulation: String,
    pub item: String,
    pub ground_item: String,
}

/// One rule of whether a luminaire takes an outlet box: words in what its documents say of it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LuminaireBoxRule {
    pub words: Vec<String>,
    #[serde(rename = "box")]
    pub takes_box: bool,
    /// A cut sheet's words: read off the submittal (the schedule's mounting words are not).
    pub cut_sheet: bool,
    pub source: String,
}

/// Whether a luminaire takes an outlet box (`luminaire_box`): the first rule (in order) whose
/// words one of its `fields` holds decides; none: the default box.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LuminaireBox {
    pub fields: Vec<String>,
    pub rules: Vec<LuminaireBoxRule>,
    pub default_source: String,
}

/// What decided a luminaire's box: whether it takes one, the words found, the field they were in
/// and the document it came from (empty: the default), and the rule's source.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BoxDecision {
    pub takes_box: bool,
    pub found: String,
    pub field: String,
    pub doc: String,
    pub source: String,
}

impl LuminaireBox {
    /// The decision from what a luminaire's documents say: `(field, value, document)` each.
    pub(crate) fn decide(&self, said: &[(String, String, String)]) -> BoxDecision {
        for r in &self.rules {
            for f in &self.fields {
                for (k, v, doc) in said.iter().filter(|s| &s.0 == f) {
                    let up = v.to_ascii_uppercase();
                    if let Some(w) = r.words.iter().find(|w| !w.is_empty() && up.contains(&w.to_ascii_uppercase())) {
                        return BoxDecision {
                            takes_box: r.takes_box,
                            found: w.to_ascii_lowercase(),
                            field: k.clone(),
                            doc: doc.clone(),
                            source: r.source.clone(),
                        };
                    }
                }
            }
        }
        BoxDecision { takes_box: true, source: self.default_source.clone(), ..BoxDecision::default() }
    }
    /// The first rule's words a cut sheet's lines hold (the junction box it says it has or needs).
    pub(crate) fn cut_sheet_words(&self, lines: &[String]) -> Option<String> {
        self.rules
            .iter()
            .filter(|r| r.cut_sheet)
            .find_map(|r| r.words.iter().find(|w| !w.is_empty() && lines.iter().any(|l| l.to_ascii_uppercase().contains(&w.to_ascii_uppercase()))))
            .map(|w| w.to_ascii_lowercase())
    }
}

/// The rules data (`mepatoms.json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AtomRules {
    pub raceways: BTreeMap<String, Raceway>,
    pub cables: BTreeMap<String, CableRule>,
    pub boxes: BTreeMap<String, BoxRule>,
    pub box_for: BTreeMap<String, BoxChoice>,
    pub box_source: String,
    /// Why a box takes only so large a raceway (Q6243).
    pub box_raceway_source: String,
    pub no_circuit_source: String,
    pub gang: GangRule,
    /// Boxes never share space, nor stand back to back in a rated wall (Q6252).
    pub box_clear: boxclear::ClearRule,
    pub ring: RingRule,
    pub default_raceway: String,
    pub default_raceway_source: String,
    /// The raceway below the slab or in the earth where the documents name no underground method.
    pub underground_raceway: String,
    pub underground_raceway_source: String,
    /// The raceway by where it runs and each equipment's whip (Q6748).
    pub place: place::PlaceRules,
    /// Whether a buried raceway takes straps below the floor.
    pub underground_strapped: bool,
    pub underground_strap_source: String,
    /// What a callout's steel elbows and risers are (a raceway of `raceways`).
    pub steel_elbow_raceway: String,
    pub steel_elbow_source: String,
    /// The fitting where a buried raceway comes up and runs on in another (`{from}`, `{to}`).
    pub transition_item: String,
    pub transition_source: String,
    /// Why a riser cut at a floor is joined there by one coupling (Q6347).
    pub floor_joint_source: String,
    pub insulation: String,
    pub insulation_source: String,
    /// Each conductor's makeup at each box, feet: the code's minimum and the field allowance
    /// when the rules give them (their sum), else as given.
    pub makeup_ft: f64,
    pub makeup_min_in: f64,
    pub makeup_allowance_in: f64,
    pub makeup_source: String,
    /// Each conductor's makeup where it ends at a panel (to its breaker), feet, when its height
    /// isn't known; else the share of its height it runs down the can (and a box's makeup).
    pub panel_makeup_ft: f64,
    pub panel_makeup_height_share: f64,
    pub panel_makeup_source: String,
    /// What an empty raceway's open end (a stub into the ceiling space) ends in.
    pub stub_bushing_item: String,
    pub stub_bushing_source: String,
    pub bushing_min_awg: u32,
    pub bushing_item: String,
    pub bushing_source: String,
    pub locknut_item: String,
    pub locknut_source: String,
    pub default_voltage: String,
    pub default_voltage_source: String,
    pub colors: BTreeMap<String, BTreeMap<String, String>>,
    pub colors_source: String,
    pub phase_source: String,
    /// The same on a single-phase panel (A and B only).
    pub phase_single_source: String,
    pub offset_max_ft: f64,
    pub joint_tol_in: f64,
    /// Why one circuit's runs along one route are one raceway (Q6245).
    pub one_raceway_source: String,
    pub box_reach_ft: f64,
    /// How far a routed run's end may be (in plan) from the box it lands in: the router ends
    /// each run on its box, so the box nearest its end is that box (any circuit: a tap into
    /// another circuit's box); none this near ⟹ the end lands on gear or stays open.
    pub routed_land_ft: f64,
    pub routed_land_source: String,
    pub panel_reach_ft: f64,
    /// A routed run's end lands in the box whose entry, or on the panel whose body, is this near
    /// it (inches): the router ends each run on what it serves.
    pub routed_touch_in: f64,
    pub routed_touch_source: String,
    /// The runs entering one box: each by its own knockout, this far apart centre to centre
    /// along the box's top (inches, Q6552).
    pub knockout_spacing_in: f64,
    pub knockout_source: String,
    pub feeder_makeup_ft: f64,
    pub feeder_makeup_source: String,
    pub feeder_conductors: BTreeMap<String, ConductorKind>,
    pub feeder_conductors_source: String,
    pub luminaire_box: LuminaireBox,
    /// The splices in each box and their connectors (Q6349).
    pub splices: splices::SpliceRules,
    /// The strut, trapezes, rods and riser clamps of raceways run together (Q6353).
    pub supports: supports::SupportRules,
}

/// The rules data, read once.
pub(crate) fn rules() -> &'static AtomRules {
    static R: std::sync::OnceLock<AtomRules> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let mut r: AtomRules = serde_json::from_str(RULES).unwrap_or_default();
        let parts = r.makeup_min_in.max(0.0) + r.makeup_allowance_in.max(0.0);
        if parts.is_finite() && parts > 0.0 {
            r.makeup_ft = parts / 12.0;
        }
        r
    })
}

impl AtomRules {
    /// The raceway a name (a system, a tag, a wiring method) says, by its words.
    /// The longest word decides (`LIQUIDTIGHT FLEXIBLE METAL CONDUIT` is LFMC, not FMC).
    pub(crate) fn raceway_named(&self, text: &str) -> Option<(&str, &Raceway)> {
        let up = text.to_ascii_uppercase();
        self.raceways
            .iter()
            .filter_map(|(k, r)| r.words.iter().filter(|w| has_word(&up, w)).map(String::len).max().map(|n| (n, k, r)))
            // The first of the longest (a tie keeps the rules' order).
            .fold(None, |best: Option<(usize, &String, &Raceway)>, x| if best.is_some_and(|b| b.0 >= x.0) { best } else { Some(x) })
            .map(|(_, k, r)| (k.as_str(), r))
    }
    /// The cable type a name says, by its words.
    pub(crate) fn cable_named(&self, text: &str) -> Option<(&str, &CableRule)> {
        let up = text.to_ascii_uppercase();
        self.cables.iter().find(|(_, r)| r.words.iter().any(|w| has_word(&up, w))).map(|(k, r)| (k.as_str(), r))
    }
    /// A device kind's box and whether it takes a ring, on raceway or cable.
    pub(crate) fn box_for(&self, kind: &str, on_cable: bool) -> Option<(&BoxRule, bool)> {
        let choice = self.box_choice(kind)?;
        let id = if on_cable { &choice.cable } else { &choice.raceway };
        self.boxes.get(id).map(|b| (b, choice.ring))
    }
    /// A device kind's box choice (its box may be none: equipment fed in its own compartment).
    pub(crate) fn box_choice(&self, kind: &str) -> Option<&BoxChoice> {
        let k = kind.replace('_', " ").to_ascii_lowercase();
        self.box_for.get(&k).or_else(|| {
            let plumbing = k.contains("plumbing") || k.contains("sprinkler");
            let fallback =
                if !plumbing && (k.contains("luminaire") || k.contains("light") || k.contains("fixture")) { "luminaire" } else { return None };
            self.box_for.get(fallback)
        })
    }
    /// The box for `n` devices ganged, on raceway or cable (none: they don't gang that many).
    pub(crate) fn gang_box(&self, n: usize, on_cable: bool) -> Option<&BoxRule> {
        let list = if on_cable { &self.gang.cable } else { &self.gang.raceway };
        let id = list.get(n.checked_sub(1)?)?;
        self.boxes.get(id).filter(|b| b.holds() >= n)
    }
    /// A bigger steel box than `br` for `gangs` devices whose conductors need `need` cu in
    /// (NEC 314.16): the smallest that holds it, else the largest there is. One or two gangs
    /// take a bigger square box; three or more a deeper box of as many gangs.
    pub(crate) fn bigger_box(&self, br: &BoxRule, need: f64, gangs: usize) -> Option<&BoxRule> {
        let mut bigger: Vec<&BoxRule> = self
            .boxes
            .iter()
            .filter(|(k, b)| {
                let fits = if gangs <= 2 {
                    b.holds() >= gangs && (k.starts_with("sq") || k.starts_with("oct"))
                } else {
                    b.holds() == gangs && k.starts_with("gang")
                };
                b.material == "steel" && b.cubic_in > br.cubic_in + 1e-9 && fits && !b.item.contains("fan")
            })
            .map(|(_, b)| b)
            .collect();
        bigger.sort_by(|a, b| a.cubic_in.total_cmp(&b.cubic_in));
        bigger.iter().copied().find(|b| b.cubic_in + 1e-9 >= need).or_else(|| bigger.last().copied())
    }
    /// The smallest steel box like `br` (as many gangs, as much room) whose knockouts take a
    /// `size_in` raceway (Q6243); none where `br` takes it or no box in the table does.
    pub(crate) fn box_for_raceway(&self, br: &BoxRule, size_in: f64) -> Option<&BoxRule> {
        let takes = |b: &BoxRule| b.max_raceway_in <= 0.0 || b.max_raceway_in + 1e-9 >= size_in;
        if !size_in.is_finite() || takes(br) || br.material != "steel" {
            return None;
        }
        let mut fit: Vec<&BoxRule> = self
            .boxes
            .values()
            .filter(|b| {
                b.material == "steel"
                    && b.max_raceway_in > 0.0
                    && takes(b)
                    && b.holds() >= br.holds()
                    && b.cubic_in + 1e-9 >= br.cubic_in
                    && !b.item.contains("fan")
            })
            .collect();
        fit.sort_by(|a, b| a.cubic_in.total_cmp(&b.cubic_in));
        fit.first().copied()
    }
    /// The family a box kind gangs in (none: it doesn't gang).
    pub(crate) fn gang_family(&self, box_kind: &str) -> Option<&str> {
        self.gang.families.get(box_kind).map(String::as_str)
    }
    /// A conductor's colour on a system (`120/208`), for a phase `A`/`B`/`C`, `N` or `G`.
    pub(crate) fn color(&self, voltage: &str, phase: &str) -> Option<&str> {
        self.colors.get(voltage).or_else(|| self.colors.get(&self.default_voltage)).and_then(|c| c.get(phase)).map(String::as_str)
    }
}

/// `word` standing as a word in `up` (both upper case): `EMT` in `3/4" EMT`, not `MC` in `EMC`.
fn has_word(up: &str, word: &str) -> bool {
    let w = word.to_ascii_uppercase();
    if w.is_empty() {
        return false;
    }
    let bytes = up.as_bytes();
    let mut from = 0;
    while let Some(i) = up.get(from..).and_then(|s| s.find(&w)).map(|i| i + from) {
        let before = i.checked_sub(1).and_then(|j| bytes.get(j)).is_none_or(|c| !c.is_ascii_alphanumeric());
        let after = bytes.get(i + w.len()).is_none_or(|c| !c.is_ascii_alphanumeric());
        if before && after {
            return true;
        }
        from = i + 1;
    }
    false
}

// ─── Atoms ───────────────────────────────────────────────────────────────────

/// One piece as the build makes it (sheet units; `connects` are indices among its run's atoms
/// until the build gives them handles).
#[derive(Clone, Debug, Default)]
pub(crate) struct Atom {
    pub kind: &'static str,
    /// What it is bought as (`EMT coupling`).
    pub item: String,
    /// Its material or type (`EMT`, `NM 12/2 w/G`, `THHN`, `4" square`).
    pub ty: String,
    /// Its size as text (`1"`, `#12`, `4" square`).
    pub size: String,
    /// The diameter its body is drawn with, inches.
    pub body_in: f64,
    /// Feet (sticks, cables, wires; 0 for fittings).
    pub length_ft: f64,
    /// Its two ends (a fitting: its centre twice, `b` along its direction).
    pub a: Vec3,
    pub b: Vec3,
    /// Its centreline when it bends (a cable, a wire).
    pub path: Vec<Vec3>,
    pub angle_deg: f64,
    /// A stick cut from stock.
    pub cut: bool,
    pub connects: Vec<usize>,
    /// More properties (`cubic_in`, `color`, `conductors`…) with their sources.
    pub extra: Vec<(&'static str, String, String)>,
    /// Where what it is came from (a rule's citation).
    pub source: String,
}

impl Atom {
    pub(crate) fn fitting(kind: &'static str, item: String, ty: &str, size: &str, at: Vec3, dir: Vec3, body_in: f64, source: &str) -> Self {
        Atom { kind, item, ty: ty.into(), size: size.into(), body_in, a: at, b: at + dir, source: source.into(), ..Atom::default() }
    }
}

/// The pieces of one raceway run and its two end connectors (indices).
#[derive(Clone, Debug, Default)]
pub(crate) struct Pieces {
    pub atoms: Vec<Atom>,
    pub ends: [Option<usize>; 2],
    pub length_ft: f64,
    /// The degrees it turns between its ends (NEC 358.26 and its kin: 360 at most between pull
    /// points).
    pub bend_deg: f64,
}

impl Pieces {
    /// Keep only the pieces `keep` says; what each kept one connects to and the ends follow.
    pub(crate) fn retain(&mut self, keep: impl Fn(usize, &Atom) -> bool) {
        let mut to: Vec<Option<usize>> = Vec::with_capacity(self.atoms.len());
        let mut n = 0usize;
        for (i, a) in self.atoms.iter().enumerate() {
            if keep(i, a) {
                to.push(Some(n));
                n += 1;
            } else {
                to.push(None);
            }
        }
        let map = |i: usize| to.get(i).copied().flatten();
        let atoms = std::mem::take(&mut self.atoms);
        self.atoms = atoms
            .into_iter()
            .zip(&to)
            .filter(|(_, t)| t.is_some())
            .map(|(mut a, _)| {
                a.connects = a.connects.iter().filter_map(|&c| map(c)).collect();
                a
            })
            .collect();
        self.ends = self.ends.map(|e| e.and_then(map));
    }
}

/// A trade size as printed: `3/4"`, `1"`, `1-1/4"`.
pub(crate) fn trade_size(v: f64) -> String {
    if !(v.is_finite() && v > 0.0) {
        return String::new();
    }
    let e = (v * 8.0).round() as i64;
    let (w, r) = (e / 8, e % 8);
    let frac = match r {
        0 => String::new(),
        x if x % 4 == 0 => format!("{}/2", x / 4),
        x if x % 2 == 0 => format!("{}/4", x / 2),
        x => format!("{x}/8"),
    };
    let t = match (w, frac.is_empty()) {
        (0, false) => frac,
        (w, true) => w.to_string(),
        (w, false) => format!("{w}-{frac}"),
    };
    format!("{t}\"")
}

/// A path without repeated points or straight-through corners (sheet units).
fn clean_path(path: &[Vec3], upf: f64) -> Vec<Vec3> {
    let tiny = upf / 192.0;
    let mut out: Vec<Vec3> = Vec::new();
    for p in path.iter().take(MAX_PIECES).copied().filter(|p| p.is_finite()) {
        if out.last().is_none_or(|q| dist(*q, p) > tiny) {
            out.push(p);
        }
    }
    let mut i = 1;
    while i + 1 < out.len() {
        let (Some(a), Some(b), Some(c)) = (out.get(i - 1).copied(), out.get(i).copied(), out.get(i + 1).copied()) else { break };
        if bend_deg(b - a, c - b) < 1.0 {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

/// The x axis.
pub(crate) const X3: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// The distance between two points.
pub(crate) fn dist(a: Vec3, b: Vec3) -> f64 {
    (a - b).len()
}

/// The angle (degrees) a path turns between two legs.
fn bend_deg(u: Vec3, v: Vec3) -> f64 {
    let (lu, lv) = (u.len(), v.len());
    if lu <= 1e-12 || lv <= 1e-12 {
        return 0.0;
    }
    (u.dot(v) / (lu * lv)).clamp(-1.0, 1.0).acos().to_degrees()
}

/// An elbow's angle as stocked: 90, 45, 30, 22-1/2 or 11-1/4 degrees, the nearest.
fn stock_angle(deg: f64) -> f64 {
    [90.0, 45.0, 30.0, 22.5, 11.25].into_iter().min_by(|a, b| (a - deg).abs().total_cmp(&(b - deg).abs())).unwrap_or(90.0)
}

fn angle_text(a: f64) -> String {
    if (a - a.round()).abs() < 1e-9 { format!("{a:.0}") } else { format!("{a}") }
}

/// The length of a path, feet.
pub(crate) fn path_ft(path: &[Vec3], upf: f64) -> f64 {
    path.windows(2).map(|w| if let [a, b] = w { dist(*a, *b) } else { 0.0 }).sum::<f64>() / upf
}

/// The point at `s` feet along a path, and the leg it is on.
fn along(path: &[Vec3], upf: f64, s: f64) -> (Vec3, usize) {
    let mut left = s * upf;
    for (i, w) in path.windows(2).enumerate() {
        if let [a, b] = w {
            let l = dist(*a, *b);
            if left <= l || i + 2 == path.len() {
                let t = if l > 1e-12 { (left / l).clamp(0.0, 1.0) } else { 0.0 };
                return (*a + (*b - *a) * t, i);
            }
            left -= l;
        }
    }
    (path.first().copied().unwrap_or(Vec3::ZERO), 0)
}

/// The part of a path from `s0` to `s1` feet along it: its two points and the corners between.
fn sub_path(path: &[Vec3], upf: f64, s0: f64, s1: f64) -> Vec<Vec3> {
    let (a, i) = along(path, upf, s0);
    let (b, j) = along(path, upf, s1);
    let mut out = vec![a];
    for k in i + 1..=j {
        if let Some(p) = path.get(k).copied().filter(|p| dist(*p, a) > 1e-9 && dist(*p, b) > 1e-9) {
            out.push(p);
        }
    }
    out.push(b);
    out
}

/// Where supports go along a run `total` feet long: within `from_end` of each end and at most
/// `spacing` apart (feet along it).
pub(crate) fn support_stations(total: f64, from_end: f64, spacing: f64) -> Vec<f64> {
    if !(total.is_finite() && total > 1e-6 && spacing.is_finite() && spacing > 1e-6) {
        return Vec::new();
    }
    let from_end = from_end.max(0.0);
    let first = from_end.min(total / 2.0);
    let last = (total - from_end).max(first);
    let mut out = vec![first];
    if last - first > 1e-6 {
        let n = ((last - first) / spacing - 1e-9).ceil().max(1.0) as usize;
        for k in 1..=n.min(MAX_PIECES) {
            out.push(first + (last - first) * k as f64 / n as f64);
        }
    }
    out
}

/// A raceway run as its pieces: along each straight leg its sticks (full stock lengths, then the
/// cut piece), an elbow at each turn (an offset where a short leg steps between two parallel
/// ones), a coupling at every joint, a connector (with its locknut, and a bushing for large
/// conductors) at each end, and the straps the code asks for. `path`: sheet units.
pub(crate) fn raceway_pieces(
    path: &[Vec3],
    upf: f64,
    size_in: f64,
    material: &str,
    rw: &Raceway,
    large_conductors: bool,
    rules: &AtomRules,
) -> Pieces {
    raceway_pieces_ending(path, upf, size_in, material, rw, large_conductors, [false, false], rules)
}

/// [`raceway_pieces`], each end `open` (ending in no box or enclosure: a stub) taking the stub
/// bushing in place of a connector and locknut.
#[allow(clippy::too_many_arguments)]
pub(crate) fn raceway_pieces_ending(
    path: &[Vec3],
    upf: f64,
    size_in: f64,
    material: &str,
    rw: &Raceway,
    large_conductors: bool,
    open: [bool; 2],
    rules: &AtomRules,
) -> Pieces {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let pts = clean_path(path, upf);
    let mut out = Pieces::default();
    if pts.len() < 2 {
        return out;
    }
    let size = trade_size(size_in);
    let stock = if rw.stock_ft.is_finite() && rw.stock_ft > 0.0 { rw.stock_ft } else { 10.0 };
    let tiny_ft = 1.0 / 192.0;
    let legs: Vec<(Vec3, Vec3)> = pts.windows(2).filter_map(|w| if let [a, b] = w { Some((*a, *b)) } else { None }).collect();
    // A short leg stepping between two parallel legs is one offset, not two elbows and a stick.
    let offset_max = rules.offset_max_ft.max(0.0) * upf;
    let mut offset_leg = vec![false; legs.len()];
    for i in 1..legs.len().saturating_sub(1) {
        let (Some(p), Some(l), Some(n)) = (legs.get(i - 1), legs.get(i), legs.get(i + 1)) else { continue };
        let parallel = bend_deg(p.1 - p.0, n.1 - n.0) < 1.0;
        if parallel
            && dist(l.0, l.1) <= offset_max
            && bend_deg(p.1 - p.0, l.1 - l.0) >= 1.0
            && let Some(o) = offset_leg.get_mut(i)
        {
            *o = true;
        }
    }
    // A trade size bent by hand turns without a fitting: its sticks run on through the bend.
    let field = rw.field_bend_max_in > 0.0 && size_in <= rw.field_bend_max_in + 1e-9;
    // The pieces in order along the run (sticks, elbows, factory offsets), with the stretch of
    // the run (feet) each stick covers; a field bend or offset is marked on the stick it is in.
    let mut chain: Vec<usize> = Vec::new();
    let mut spans: Vec<(f64, f64, usize)> = Vec::new();
    let mut marks: Vec<(f64, Atom)> = Vec::new();
    let mut s0 = 0.0;
    // The stretch of straight and field-bent legs since the last fitting: its points and where
    // it starts along the run.
    let mut group: Vec<Vec3> = pts.first().copied().into_iter().collect();
    let mut group_s0 = 0.0;
    let flush = |group: &mut Vec<Vec3>, group_s0: f64, out: &mut Pieces, chain: &mut Vec<usize>, spans: &mut Vec<(f64, f64, usize)>| {
        let total = path_ft(group, upf);
        let mut done = 0.0;
        while total - done > tiny_ft && out.atoms.len() < MAX_PIECES {
            let piece = (total - done).min(stock);
            let cut = piece < stock - tiny_ft;
            let sub = sub_path(group, upf, done, done + piece);
            let (Some(pa), Some(pb)) = (sub.first().copied(), sub.last().copied()) else { break };
            let st = Atom {
                kind: "conduit",
                item: rw.stick.clone(),
                ty: material.into(),
                size: size.clone(),
                body_in: size_in,
                length_ft: piece,
                a: pa,
                b: pb,
                path: if sub.len() > 2 { sub } else { Vec::new() },
                cut,
                source: rw.stock_source.clone(),
                ..Atom::default()
            };
            spans.push((group_s0 + done, group_s0 + done + piece, out.atoms.len()));
            chain.push(out.atoms.len());
            out.atoms.push(st);
            done += piece;
        }
        let last = group.last().copied();
        group.clear();
        group.extend(last);
    };
    for (i, (a, b)) in legs.iter().enumerate() {
        let len_ft = dist(*a, *b) / upf;
        let prev = i.checked_sub(1).and_then(|j| legs.get(j)).map(|p| p.1 - p.0);
        if offset_leg.get(i).copied().unwrap_or(false) {
            let mid = (*a + *b) * 0.5;
            let mut at = Atom::fitting("offset", rw.offset.clone(), material, &size, mid, *b - *a, size_in, &rw.stock_source);
            at.angle_deg = bend_deg(prev.unwrap_or(Vec3::Z), *b - *a);
            at.extra.push(("offset_in", format!("{:.2}", dist(*a, *b) / upf * 12.0), "computed".into()));
            // The jog's two ends: the raceway runs on through the offset (what follows it end to end).
            at.extra.push(("start", format!("{:.4},{:.4},{:.4}", a.x, a.y, a.z), "computed".into()));
            at.extra.push(("end", format!("{:.4},{:.4},{:.4}", b.x, b.y, b.z), "computed".into()));
            out.bend_deg += 2.0 * at.angle_deg;
            if field {
                at.item = rw.field_offset.clone();
                at.source = rw.field_bend_source.clone();
                marks.push((s0 + len_ft / 2.0, at));
                group.push(*b);
            } else {
                flush(&mut group, group_s0, &mut out, &mut chain, &mut spans);
                at.length_ft = len_ft;
                chain.push(out.atoms.len());
                out.atoms.push(at);
                group = vec![*b];
                group_s0 = s0 + len_ft;
            }
            s0 += len_ft;
            continue;
        }
        if let Some(prev) = prev.filter(|_| i > 0 && !offset_leg.get(i - 1).copied().unwrap_or(false)) {
            let deg = bend_deg(prev, *b - *a);
            let ang = stock_angle(deg);
            out.bend_deg += deg;
            if field {
                let mut at = Atom::fitting(
                    "bend",
                    rw.field_bend.replace("{angle}", &angle_text(ang)),
                    material,
                    &size,
                    *a,
                    *b - *a,
                    size_in,
                    &rw.field_bend_source,
                );
                at.angle_deg = ang;
                at.extra.push(("turn_deg", format!("{deg:.1}"), "computed".into()));
                marks.push((s0, at));
            } else {
                flush(&mut group, group_s0, &mut out, &mut chain, &mut spans);
                let mut at =
                    Atom::fitting("elbow", rw.elbow.replace("{angle}", &angle_text(ang)), material, &size, *a, *b - *a, size_in, &rw.stock_source);
                at.angle_deg = ang;
                at.extra.push(("turn_deg", format!("{deg:.1}"), "computed".into()));
                chain.push(out.atoms.len());
                out.atoms.push(at);
                group = vec![*a];
                group_s0 = s0;
            }
        }
        group.push(*b);
        s0 += len_ft;
    }
    flush(&mut group, group_s0, &mut out, &mut chain, &mut spans);
    // The field bends and offsets, each on the stick it is bent into.
    for (st, mut at) in marks {
        if out.atoms.len() >= MAX_PIECES {
            break;
        }
        let held = spans.iter().find(|(a, b, _)| st >= *a - 1e-9 && st <= *b + 1e-9).map(|(_, _, i)| *i);
        let mi = out.atoms.len();
        if let Some(h) = held {
            at.connects = vec![h];
        }
        out.atoms.push(at);
        if let Some(a) = held.and_then(|h| out.atoms.get_mut(h)) {
            a.connects.push(mi);
        }
    }
    out.length_ft = s0;
    // A coupling at every joint between two pieces.
    let joints: Vec<(usize, usize)> = chain.windows(2).filter_map(|w| if let [x, y] = w { Some((*x, *y)) } else { None }).collect();
    for (x, y) in joints {
        let (Some(ax), Some(ay)) = (out.atoms.get(x), out.atoms.get(y)) else { continue };
        let at = if ax.kind == "conduit" { ax.b } else { ay.a };
        let dir = ay.b - ay.a;
        let mut c = Atom::fitting("coupling", rw.coupling.clone(), material, &size, at, dir, size_in * 1.25, &rw.stock_source);
        c.connects = vec![x, y];
        let ci = out.atoms.len();
        out.atoms.push(c);
        if let Some(a) = out.atoms.get_mut(x) {
            a.connects.push(ci);
        }
        if let Some(a) = out.atoms.get_mut(y) {
            a.connects.push(ci);
        }
    }
    // A connector at each end, its locknut, and a bushing over large conductors.
    for (end, piece) in [(0usize, chain.first().copied()), (1usize, chain.last().copied())] {
        let Some(p) = piece else { continue };
        let (at, dir) =
            if end == 0 { (pts.first().copied(), legs.first().map(|l| l.0 - l.1)) } else { (pts.last().copied(), legs.last().map(|l| l.1 - l.0)) };
        let (Some(at), Some(dir)) = (at, dir) else { continue };
        if open.get(end).copied().unwrap_or(false) && !rules.stub_bushing_item.is_empty() {
            let mut bu =
                Atom::fitting("bushing", rules.stub_bushing_item.clone(), material, &size, at, dir, size_in * 1.2, &rules.stub_bushing_source);
            bu.connects = vec![p];
            let bi = out.atoms.len();
            out.atoms.push(bu);
            if let Some(a) = out.atoms.get_mut(p) {
                a.connects.push(bi);
            }
            if let Some(x) = out.ends.get_mut(end) {
                *x = Some(bi);
            }
            continue;
        }
        let mut c = Atom::fitting("connector", rw.connector.clone(), material, &size, at, dir, size_in * 1.3, &rw.stock_source);
        c.connects = vec![p];
        let ci = out.atoms.len();
        out.atoms.push(c);
        if let Some(a) = out.atoms.get_mut(p) {
            a.connects.push(ci);
        }
        if let Some(x) = out.ends.get_mut(end) {
            *x = Some(ci);
        }
        if rw.no_locknut {
            continue;
        }
        let mut nut = Atom::fitting("locknut", rules.locknut_item.clone(), material, &size, at, dir, size_in * 1.6, &rules.locknut_source);
        nut.connects = vec![ci];
        let ni = out.atoms.len();
        out.atoms.push(nut);
        if let Some(a) = out.atoms.get_mut(ci) {
            a.connects.push(ni);
        }
        if large_conductors {
            let mut bu = Atom::fitting("bushing", rules.bushing_item.clone(), material, &size, at, dir, size_in * 1.2, &rules.bushing_source);
            bu.connects = vec![ci];
            let bi = out.atoms.len();
            out.atoms.push(bu);
            if let Some(a) = out.atoms.get_mut(ci) {
                a.connects.push(bi);
            }
        }
    }
    // Straps (none on a whip short enough to hang free at its termination).
    let free = rw.unsupported_max_ft > 0.0 && out.length_ft <= rw.unsupported_max_ft + 1e-9;
    let stations = if free { Vec::new() } else { support_stations(out.length_ft, rw.strap_from_end_ft, rw.strap_spacing(size_in)) };
    for s in stations {
        if out.atoms.len() >= MAX_PIECES {
            break;
        }
        let (at, leg) = along(&pts, upf, s);
        let dir = legs.get(leg).map_or(X3, |l| l.1 - l.0);
        let held = spans.iter().find(|(a, b, _)| s >= *a - 1e-9 && s <= *b + 1e-9).map(|(_, _, i)| *i);
        let mut st = Atom::fitting("strap", rw.strap.clone(), material, &size, at, dir, size_in * 1.4, &rw.strap_source);
        st.extra.push(("station_ft", format!("{s:.2}"), "computed".into()));
        let si = out.atoms.len();
        if let Some(h) = held {
            st.connects = vec![h];
        }
        out.atoms.push(st);
        if let Some(a) = held.and_then(|h| out.atoms.get_mut(h)) {
            a.connects.push(si);
        }
    }
    out
}

/// A buried raceway's pieces as the field installs them (`rules`' underground entries):
/// - no straps below the floor `floor_z` (sheet units) unless the rules strap it;
/// - `steel` (its callout asks for steel elbows and risers): its elbows and the sticks rising
///   through the floor are the steel raceway's;
/// - each end in `open` (landing in no box or gear) above the floor comes up and runs on in the
///   raceway `above`: a transition adapter there, not a connector and locknut.
///
/// Returns the transitions made.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bury(p: &mut Pieces, floor_z: f64, tol: f64, steel: bool, open: [bool; 2], above: &str, material: &str, rules: &AtomRules) -> usize {
    let mut drop: BTreeSet<usize> = BTreeSet::new();
    if !rules.underground_strapped {
        for (i, a) in p.atoms.iter().enumerate() {
            if a.kind == "strap" && a.a.z < floor_z - tol {
                drop.insert(i);
            }
        }
    }
    if let Some((sname, st)) = rules.raceways.get_key_value(rules.steel_elbow_raceway.as_str()).filter(|_| steel) {
        for a in &mut p.atoms {
            let vertical = a.path.is_empty() && (a.a.x - a.b.x).hypot(a.a.y - a.b.y) <= tol && (a.a.z - a.b.z).abs() > tol;
            let item = match a.kind {
                "elbow" => st.elbow.replace("{angle}", &angle_text(a.angle_deg)),
                "conduit" if vertical => st.stick.clone(),
                _ => continue,
            };
            a.item = item;
            a.ty = sname.clone();
            a.source = rules.steel_elbow_source.clone();
        }
    }
    let mut made = 0usize;
    for (end, is_open) in open.iter().enumerate() {
        let Some(ci) = p.ends.get(end).copied().flatten() else { continue };
        let Some(c) = p.atoms.get(ci) else { continue };
        if !*is_open || c.kind != "connector" || c.a.z <= floor_z + tol {
            continue;
        }
        // Its locknut and bushing go with the connector.
        for (j, x) in p.atoms.iter().enumerate() {
            if matches!(x.kind, "locknut" | "bushing") && x.connects == [ci] {
                drop.insert(j);
            }
        }
        if let Some(c) = p.atoms.get_mut(ci) {
            c.kind = "coupling";
            c.item = rules.transition_item.replace("{from}", material).replace("{to}", above);
            c.ty = material.into();
            c.source = rules.transition_source.clone();
            c.extra.push(("transition", format!("{material} to {above}"), rules.transition_source.clone()));
            c.connects.retain(|j| !drop.contains(j));
            made += 1;
        }
    }
    if !drop.is_empty() {
        p.retain(|i, _| !drop.contains(&i));
    }
    made
}

/// A raceway's end `end` where it runs on through a floor into the same raceway's piece on the
/// next level (a riser cut at the floor, Q6347): one coupling joins the two sticks there, not a
/// connector, locknut and bushing on each. The lower piece's end (`keep`) takes the coupling
/// (`rw`'s, of its material); the upper piece's end gives up its fittings. Returns whether it
/// made the joint.
pub(crate) fn join_at_floor(p: &mut Pieces, end: usize, keep: bool, rw: &Raceway, source: &str) -> bool {
    let Some(ci) = p.ends.get(end).copied().flatten() else { return false };
    if p.atoms.get(ci).is_none_or(|c| c.kind != "connector") {
        return false;
    }
    let mut drop: BTreeSet<usize> =
        p.atoms.iter().enumerate().filter(|(_, x)| matches!(x.kind, "locknut" | "bushing") && x.connects == [ci]).map(|(j, _)| j).collect();
    if keep {
        if let Some(c) = p.atoms.get_mut(ci) {
            c.kind = "coupling";
            c.item = rw.coupling.clone();
            c.source = source.into();
            c.extra.push(("joint", "floor".into(), source.into()));
            c.connects.retain(|j| !drop.contains(j));
        }
    } else {
        drop.insert(ci);
    }
    p.retain(|i, _| !drop.contains(&i));
    true
}

/// A branch circuit's conductors (`2#12 + 1#12G`, `3#10, 1#10G`): count, size, ground.
pub(crate) fn conductor_parts(makeup: &str) -> Vec<(u32, String, bool)> {
    makeup
        .split(" in ")
        .next()
        .unwrap_or_default()
        .split(['+', ','])
        .filter_map(|p| {
            let (n, rest) = p.trim().split_once('#')?;
            let n = n.trim().parse::<u32>().ok().unwrap_or(1).clamp(1, 12);
            let size: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '/').collect();
            let after = rest.get(size.len()..).unwrap_or_default().trim_start().to_ascii_uppercase();
            let ground = after.starts_with('G') || after.starts_with("EG") || after.starts_with("GND");
            (!size.is_empty()).then_some((n, size, ground))
        })
        .collect()
}

/// A conductor size as printed: `#12`, `3/0`, `500 kcmil`.
pub(crate) fn wire_size(size: &str) -> String {
    match size.parse::<u32>() {
        Ok(n) if n >= 250 => format!("{n} kcmil"),
        _ if size.contains('/') => format!("#{size}"),
        _ => format!("#{size}"),
    }
}

/// Whether a conductor size is #`min` or larger (`4`, `2`, `1/0`, `250`).
fn large_awg(size: &str, min: u32) -> bool {
    size.contains('/') || size.parse::<u32>().is_ok_and(|n| n <= min || n >= 250)
}

/// Whether the conductors include a large one (an insulating bushing at each end).
pub(crate) fn large_conductors(makeup: &str, min_awg: u32) -> bool {
    conductor_parts(makeup).iter().any(|(_, s, g)| !g && large_awg(s, min_awg))
}

/// The phase a panel circuit lands on, on a panel of `phases` (1: single phase, its rows
/// alternate A and B; anything else three phase, [`phase_of`]).
pub(crate) fn phase_on(circuit: u32, phases: u32) -> &'static str {
    if phases == 1 { if (circuit.saturating_sub(1) / 2).is_multiple_of(2) { "A" } else { "B" } } else { phase_of(circuit) }
}

/// A panel's phase count from its `volts/phase` text (`120/208V, 1PH, 3W`, `208Y/120V 3PH 4W`,
/// `120/240V`): 1 when it says single phase (`1PH`, `1 PH`, `1Ø`, `1-PHASE`, `SINGLE PHASE`) or
/// is a 120/240 V system naming no phase count, 3 when it says three phase or is any other
/// system; None when the text names neither a voltage nor a phase count.
pub(crate) fn phases_in(text: &str) -> Option<u32> {
    let u: String = text.to_ascii_uppercase().chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    let says = |n: char| ["PH", "Ø", "ø", "\u{3a6}", "\u{3c6}"].iter().any(|w| u.contains(&format!("{n}{w}")));
    if says('1') || u.contains("SINGLEPHASE") {
        return Some(1);
    }
    if says('3') || u.contains("THREEPHASE") {
        return Some(3);
    }
    let (ln, ll) = super::conduitroute::size::system_volts(text);
    match (ln, ll) {
        (Some(a), Some(b)) if (a - 120.0).abs() < 1.0 && (b - 240.0).abs() < 1.0 => Some(1),
        (None, None) => None,
        _ => Some(3),
    }
}

/// The phase of a panel circuit by its number (standard bussing: 1-2 A, 3-4 B, 5-6 C).
pub(crate) fn phase_of(circuit: u32) -> &'static str {
    match (circuit.saturating_sub(1) / 2) % 3 {
        0 => "A",
        1 => "B",
        _ => "C",
    }
}

/// A cable's type in words: `NM 12/2 w/G` from its kind and conductors.
pub(crate) fn cable_type(kind: &str, makeup: &str) -> (String, String, u32) {
    let parts = conductor_parts(makeup);
    let insulated: u32 = parts.iter().filter(|p| !p.2).map(|p| p.0).sum();
    let ground = parts.iter().any(|p| p.2);
    let size = parts.iter().find(|p| !p.2).map(|p| p.1.clone()).unwrap_or_else(|| "12".into());
    let n = insulated.max(1);
    (format!("{kind} {size}/{n}{}", if ground { " w/G" } else { "" }), format!("#{size}"), n + u32::from(ground))
}

/// A cable run as its pieces: the cable (its length plus makeup at each end) and its supports.
pub(crate) fn cable_pieces(path: &[Vec3], upf: f64, kind: &str, cr: &CableRule, makeup: &str, rules: &AtomRules) -> Pieces {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let pts = clean_path(path, upf);
    let mut out = Pieces::default();
    let (Some(a), Some(b)) = (pts.first().copied(), pts.last().copied()) else { return out };
    if pts.len() < 2 {
        return out;
    }
    let run_ft = path_ft(&pts, upf);
    let (ty, size, count) = cable_type(kind, makeup);
    let makeup_ft = rules.makeup_ft.max(0.0);
    let mut cable = Atom {
        kind: "cable",
        item: cr.item.clone(),
        ty: ty.clone(),
        size: size.clone(),
        body_in: 0.5,
        length_ft: run_ft + 2.0 * makeup_ft,
        a,
        b,
        path: pts.clone(),
        source: cr.strap_source.clone(),
        ..Atom::default()
    };
    cable.extra.push((key::CONDUCTORS, count.to_string(), "computed".into()));
    cable.extra.push(("run_ft", format!("{run_ft:.2}"), "computed".into()));
    cable.extra.push(("makeup_ft", format!("{makeup_ft}"), rules.makeup_source.clone()));
    out.length_ft = run_ft;
    out.atoms.push(cable);
    let legs: Vec<Vec3> = pts.windows(2).filter_map(|w| if let [p, q] = w { Some(*q - *p) } else { None }).collect();
    for s in support_stations(run_ft, cr.strap_from_box_ft, cr.strap_max_ft) {
        let (at, leg) = along(&pts, upf, s);
        let mut st = Atom::fitting("strap", cr.strap.clone(), &ty, &size, at, legs.get(leg).copied().unwrap_or(X3), 0.75, &cr.strap_source);
        st.connects = vec![0];
        st.extra.push(("station_ft", format!("{s:.2}"), "computed".into()));
        let i = out.atoms.len();
        out.atoms.push(st);
        if let Some(c) = out.atoms.first_mut() {
            c.connects.push(i);
        }
    }
    if !cr.connector.is_empty() {
        for (end, at, dir) in [(0usize, a, legs.first().map_or(X3, |v| *v * -1.0)), (1usize, b, legs.last().copied().unwrap_or(X3))] {
            let mut c = Atom::fitting("connector", cr.connector.clone(), &ty, &size, at, dir, 0.75, &cr.strap_source);
            c.connects = vec![0];
            let i = out.atoms.len();
            out.atoms.push(c);
            if let Some(c) = out.atoms.first_mut() {
                c.connects.push(i);
            }
            if let Some(x) = out.ends.get_mut(end) {
                *x = Some(i);
            }
        }
    } else {
        out.ends = [Some(0), Some(0)];
    }
    out
}

/// The conductors pulled in a raceway: one wire each (size, insulation, colour, length: the
/// run's plus makeup at each end). `circuits`: the panel circuit numbers (`1,3,5`), for the
/// phases; `voltage`: `120/208`.
pub(crate) fn wires(path: &[Vec3], upf: f64, makeup: &str, circuits: &[u32], voltage: &str, rules: &AtomRules) -> Vec<Atom> {
    let m = rules.makeup_ft.max(0.0);
    wires_with(
        path,
        upf,
        makeup,
        circuits,
        voltage,
        rules,
        &WireOpts { kind: None, makeup_ft: [m, m], makeup_source: &rules.makeup_source, phases: 3 },
    )
}

/// How a run's conductors differ from a branch circuit's: what they are bought as (`None`: THHN
/// copper, the rules' insulation) and the makeup at each end, feet.
pub(crate) struct WireOpts<'a> {
    pub kind: Option<(&'a ConductorKind, &'a str)>,
    pub makeup_ft: [f64; 2],
    pub makeup_source: &'a str,
    /// The panel's phases (1: single phase, A and B only; else three phase).
    pub phases: u32,
}

/// [`wires`], the conductors' kind and each end's makeup as `opts` say.
pub(crate) fn wires_with(
    path: &[Vec3],
    upf: f64,
    makeup: &str,
    circuits: &[u32],
    voltage: &str,
    rules: &AtomRules,
    opts: &WireOpts<'_>,
) -> Vec<Atom> {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let pts = clean_path(path, upf);
    let (Some(a), Some(b)) = (pts.first().copied(), pts.last().copied()) else { return Vec::new() };
    if pts.len() < 2 {
        return Vec::new();
    }
    let ends = opts.makeup_ft.map(|m| if m.is_finite() { m.max(0.0) } else { 0.0 });
    let len = path_ft(&pts, upf) + ends[0] + ends[1];
    let makeup_text = if (ends[0] - ends[1]).abs() < 1e-9 { format!("{}", ends[0]) } else { format!("{} + {}", ends[0], ends[1]) };
    let mut phases: Vec<&str> = circuits.iter().map(|c| phase_on(*c, opts.phases)).collect();
    let phase_src = if opts.phases == 1 { &rules.phase_single_source } else { &rules.phase_source };
    if phases.is_empty() {
        phases.push("A");
    }
    let mut out = Vec::new();
    let mut hot = 0usize;
    for (n, size, ground) in conductor_parts(makeup) {
        for _ in 0..n.min(12) {
            let role = if ground {
                "G"
            } else if hot < phases.len() {
                hot += 1;
                phases.get(hot - 1).copied().unwrap_or("A")
            } else {
                "N"
            };
            let color = rules.color(voltage, role).unwrap_or_default();
            let (item, ty, source) = match opts.kind {
                Some((k, src)) => (if ground { k.ground_item.clone() } else { k.item.clone() }, k.insulation.clone(), src.to_string()),
                None => (
                    if ground { "Copper ground, green".into() } else { "THHN copper".into() },
                    rules.insulation.clone(),
                    rules.insulation_source.clone(),
                ),
            };
            let mut w = Atom {
                kind: "wire",
                item,
                ty,
                size: wire_size(&size),
                body_in: 0.15,
                length_ft: len,
                a,
                b,
                path: pts.clone(),
                source,
                ..Atom::default()
            };
            w.extra.push(("color", color.to_string(), rules.colors_source.clone()));
            w.extra.push((
                "conductor",
                if ground {
                    "ground".into()
                } else if role == "N" {
                    "neutral".into()
                } else {
                    format!("phase {role}")
                },
                phase_src.clone(),
            ));
            w.extra.push(("makeup_ft", makeup_text.clone(), opts.makeup_source.to_string()));
            out.push(w);
        }
    }
    out
}

// ─── The count index ─────────────────────────────────────────────────────────

/// What a piece is counted by.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Key {
    pub kind: String,
    /// What it is bought as (`EMT 90° elbow`): the BOM's line.
    #[serde(default)]
    pub item: String,
    pub size: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub level: String,
    pub room: String,
    pub circuit: String,
    pub system: String,
    /// The trade a building piece belongs to (`concrete`, `framing`, `drywall`…, Q6162); empty
    /// for the electrical pieces and devices.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trade: String,
    /// What it is by the documents (Q6216): empty for drawn, `derived` or `inferred` (every
    /// total splits by it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub made: String,
}

/// What one counted element measures: its length, area, volume, weight and pieces (a bag of
/// screws or a run of chairs is one element of many pieces), and whether it is estimated.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Measure {
    pub length_ft: f64,
    pub area_sf: f64,
    pub volume_cf: f64,
    pub weight_lb: f64,
    /// Pieces it stands for (1 when it is one piece).
    pub qty: f64,
    pub estimated: bool,
}

impl Measure {
    /// One piece of `length_ft` (0 for a fitting).
    pub(crate) fn length(length_ft: f64, estimated: bool) -> Measure {
        Measure { length_ft, qty: 1.0, estimated, ..Measure::default() }
    }
}

/// How many pieces of a key, their length, area, volume, weight and pieces, and how many are
/// estimated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Tally {
    pub count: u64,
    pub length_ft: f64,
    pub estimated: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub area_sf: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub volume_cf: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub weight_lb: f64,
    /// Pieces (an element counts its `qty`); 0 in an index stored before trades: then `count`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub qty: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Tally {
    fn add(&mut self, m: &Measure, sign: i64) {
        if sign >= 0 {
            self.count += 1;
            self.length_ft += m.length_ft;
            self.area_sf += m.area_sf;
            self.volume_cf += m.volume_cf;
            self.weight_lb += m.weight_lb;
            self.qty += m.qty;
            self.estimated += u64::from(m.estimated);
        } else {
            self.count = self.count.saturating_sub(1);
            self.length_ft = (self.length_ft - m.length_ft).max(0.0);
            self.area_sf = (self.area_sf - m.area_sf).max(0.0);
            self.volume_cf = (self.volume_cf - m.volume_cf).max(0.0);
            self.weight_lb = (self.weight_lb - m.weight_lb).max(0.0);
            self.qty = (self.qty - m.qty).max(0.0);
            self.estimated = self.estimated.saturating_sub(u64::from(m.estimated));
        }
    }
    /// Another tally's totals added in.
    pub(crate) fn merge(&mut self, t: &Tally) {
        self.count += t.count;
        self.length_ft += t.length_ft;
        self.area_sf += t.area_sf;
        self.volume_cf += t.volume_cf;
        self.weight_lb += t.weight_lb;
        self.qty += t.qty;
        self.estimated += t.estimated;
    }
    /// The pieces it stands for: its `qty`, else (an older index) its count.
    pub(crate) fn pieces(&self) -> f64 {
        if self.qty > 0.0 { self.qty } else { self.count as f64 }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Row {
    #[serde(flatten)]
    key: Key,
    #[serde(flatten)]
    tally: Tally,
}

/// The model's count index: every piece (atom) and device by its key.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Index {
    pub rows: BTreeMap<Key, Tally>,
}

#[derive(Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    rows: Vec<Row>,
}

impl Index {
    pub(crate) fn add(&mut self, key: Key, m: &Measure) {
        if self.rows.len() < MAX_ROWS || self.rows.contains_key(&key) {
            self.rows.entry(key).or_default().add(m, 1);
        }
    }
    pub(crate) fn remove(&mut self, key: &Key, m: &Measure) {
        if let Some(t) = self.rows.get_mut(key) {
            t.add(m, -1);
            if t.count == 0 {
                self.rows.remove(key);
            }
        }
    }
    /// The index of every counted element of a drawing (a full recount). The built elements
    /// come after the imported sheets (hundreds of thousands of objects): the cap applies to the
    /// built ones.
    pub(crate) fn of(d: &Drawing) -> Index {
        let mut ix = Index::default();
        for (k, m) in d.model.iter().filter_map(|e| counted(e)).take(MAX_ELEMENTS) {
            ix.add(k, &m);
        }
        ix
    }
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let f = IndexFile { version: 2, rows: self.rows.iter().map(|(k, t)| Row { key: k.clone(), tally: *t }).collect() };
        serde_json::to_vec(&f).unwrap_or_default()
    }
    pub(crate) fn from_bytes(b: &[u8]) -> Option<Index> {
        let f: IndexFile = serde_json::from_slice(b).ok()?;
        Some(Index { rows: f.rows.into_iter().take(MAX_ROWS).map(|r| (r.key, r.tally)).collect() })
    }
    /// The pieces matching a filter: their tally, and by the group's dimension.
    pub(crate) fn query(&self, f: &Filter, group_by: Option<&str>) -> (Tally, BTreeMap<String, Tally>) {
        let mut total = Tally::default();
        let mut groups: BTreeMap<String, Tally> = BTreeMap::new();
        for (k, t) in self.rows.iter().filter(|(k, _)| f.matches(k)) {
            total.merge(t);
            if let Some(g) = group_by {
                let v = match g {
                    key::KIND => &k.kind,
                    "item" => &k.item,
                    "size" => &k.size,
                    "type" => &k.ty,
                    key::LEVEL => &k.level,
                    "room" => &k.room,
                    "circuit" => &k.circuit,
                    "trade" => &k.trade,
                    "made" => {
                        groups.entry(made_name(&k.made).to_string()).or_default().merge(t);
                        continue;
                    }
                    _ => &k.system,
                };
                groups.entry(v.clone()).or_default().merge(t);
            }
        }
        (total, groups)
    }
}

/// A key's provenance by name: `drawn` for the empty one.
fn made_name(made: &str) -> &str {
    if made.trim().is_empty() { "drawn" } else { made }
}

/// The key's provenance as an index keeps it: empty for drawn.
fn made_key(e: &Entity) -> String {
    super::provenance::of_element(e).map(|(m, _)| m).filter(|m| !m.is_drawn()).map_or_else(String::new, |m| m.as_str().to_string())
}

/// The kinds of piece that make up a run (not devices).
pub(crate) const PIECES: &[&str] = &[
    "conduit",
    "coupling",
    "connector",
    "elbow",
    "offset",
    "strap",
    "locknut",
    "bushing",
    "box",
    "ring",
    // The access panel under a junction box over a hard ceiling (Q6562).
    "access_panel",
    "cable",
    "wire",
    "strut",
    "strut_strap",
    "rod",
    "support_anchor",
    "strut_nut",
    "riser_clamp",
    // A rooftop base under raceway where nothing is overhead (Q6685).
    "roof_support",
];

/// Whether a piece is the trade's work, not something bought (a field bend or offset).
pub(crate) fn is_labor_item(item: &str) -> bool {
    rules().raceways.values().any(|r| {
        let bend = r.field_bend.split("{angle}").next().unwrap_or_default();
        (!bend.is_empty() && item.starts_with(bend)) || (!r.field_offset.is_empty() && item == r.field_offset)
    })
}

thread_local! {
    /// The counted elements of the last model's chunks that hold any (Q6529), by chunk: a chunk
    /// no edit has touched since (copy-on-write) is not read again.
    static KEYED: std::cell::RefCell<Vec<(cadaddy_doc::ChunkRef, std::rc::Rc<Vec<(Key, Handle)>>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The counted elements of a drawing by their key, as handles (Q6529): what each row of its
/// index counts, so a line counted from the index lists its elements. The same elements, in the
/// same order and under the same cap, as [`Index::of`]; at most `per_key` handles a key. Each
/// chunk of the model is read once while it is unchanged.
pub(crate) fn handles_by_key(d: &Drawing, per_key: usize) -> BTreeMap<Key, Vec<String>> {
    type Part = std::rc::Rc<Vec<(Key, Handle)>>;
    let refs = d.model.chunk_refs();
    let read =
        |r: &cadaddy_doc::ChunkRef| -> Vec<(Key, Handle)> { r.items().iter().filter_map(|e| counted(e).map(|(k, _)| (k, e.handle))).collect() };
    let parts: Vec<Part> = KEYED.with(|c| {
        let old = std::mem::take(&mut *c.borrow_mut());
        let by_key: HashMap<usize, &(cadaddy_doc::ChunkRef, Part)> = old.iter().map(|x| (x.0.key(), x)).collect();
        let held: Vec<Option<Part>> = refs.iter().map(|r| by_key.get(&r.key()).filter(|x| x.0.same(r)).map(|x| std::rc::Rc::clone(&x.1))).collect();
        // The chunks not held, read side by side (each one's elements, in order).
        let todo: Vec<&cadaddy_doc::ChunkRef> = refs.iter().zip(&held).filter(|(_, h)| h.is_none()).map(|(r, _)| r).collect();
        #[cfg(not(target_arch = "wasm32"))]
        let fresh: Vec<Vec<(Key, Handle)>> = {
            use rayon::prelude::*;
            todo.par_iter().map(|r| read(r)).collect()
        };
        #[cfg(target_arch = "wasm32")]
        let fresh: Vec<Vec<(Key, Handle)>> = todo.iter().map(|r| read(r)).collect();
        let mut fresh = fresh.into_iter();
        let mut keep = Vec::new();
        let parts: Vec<Part> = refs
            .iter()
            .zip(held)
            .map(|(r, h)| {
                let part = h.unwrap_or_else(|| std::rc::Rc::new(fresh.next().unwrap_or_default()));
                if !part.is_empty() {
                    keep.push((r.clone(), std::rc::Rc::clone(&part)));
                }
                part
            })
            .collect();
        drop(by_key);
        drop(old);
        *c.borrow_mut() = keep;
        parts
    });
    let mut out: BTreeMap<Key, Vec<String>> = BTreeMap::new();
    for (k, h) in parts.iter().flat_map(|p| p.iter()).take(MAX_ELEMENTS) {
        if out.len() >= MAX_ROWS && !out.contains_key(k) {
            continue;
        }
        let v = out.entry(k.clone()).or_default();
        if v.len() < per_key {
            v.push(h.hex());
        }
    }
    out
}

/// The drawing's stored index, if it has one.
/// The raceway supports check of a built model (Q6819): every support on its stick, every end
/// of a strapped raceway at a box with a support within its rule's distance, no raceway ending
/// inside another's stick; and where the trapezes stand (Q6847): no trapeze piece inside a wall's
/// body, no rod through the floor over its storey. `{supports, supportsOffStick, offByKind,
/// supportsNoStick, boxEnds, boxEndsUnsupported, joinsInStick, samples, rule, placement:
/// {trapezePieces, supportsInWall, inWallByKind, rods, rodsThroughFloor, samples, rule}}`.
pub fn support_check(d: &Drawing) -> serde_json::Value {
    let mut v = supportfollow::check(d).json();
    if let Some(o) = v.as_object_mut() {
        o.insert("placement".into(), supportfollow::placement(d));
    }
    v
}

/// The check that every wire lies inside its run's sticks end to end (Q6851), as JSON.
pub fn wire_check(d: &Drawing) -> serde_json::Value {
    wirefollow::check(d).json()
}

pub(crate) fn stored(d: &Drawing) -> Option<Index> {
    d.embedded.get(INDEX_FILE).and_then(|b| Index::from_bytes(b))
}

/// The drawing's count index: the stored one, else (a file that came without it: a format that
/// can't hold it, one written by another program, an older save) a recount of its counted
/// elements, as `bim.count` does (Q6376). None when the model counts nothing.
/// Whatever reads the model's pieces reads them through this, so a drawing with the same
/// elements gives the same counts, BOM and takeoff whether or not its file kept the index.
pub(crate) fn kept_or_recount(d: &Drawing) -> Option<Index> {
    stored(d).or_else(|| Some(Index::of(d)).filter(|ix| !ix.rows.is_empty()))
}

/// FNV-1a of bytes (which stored index the cache holds).
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3))
}

thread_local! {
    /// The last stored index read, by its bytes' hash and length: a count is a lookup, not a
    /// parse of the index each time.
    static CACHE: std::cell::RefCell<Option<(u64, usize, std::rc::Rc<Index>)>> = const { std::cell::RefCell::new(None) };
}

/// The drawing's stored index, read once per version of it.
fn stored_cached(d: &Drawing) -> Option<std::rc::Rc<Index>> {
    let b = d.embedded.get(INDEX_FILE)?;
    let key = (fnv(b), b.len());
    if let Some(ix) = CACHE.with(|c| c.borrow().as_ref().filter(|(h, n, _)| (*h, *n) == key).map(|(_, _, ix)| std::rc::Rc::clone(ix))) {
        return Some(ix);
    }
    let ix = std::rc::Rc::new(Index::from_bytes(b)?);
    CACHE.with(|c| *c.borrow_mut() = Some((key.0, key.1, std::rc::Rc::clone(&ix))));
    Some(ix)
}

/// Store an index in the drawing.
pub(crate) fn store(d: &mut Drawing, ix: &Index) {
    d.embedded.insert(INDEX_FILE.into(), std::sync::Arc::new(ix.to_bytes()));
}

/// Rebuild and store the drawing's index from its elements; its row count.
pub(crate) fn reindex(d: &mut Drawing) -> usize {
    let ix = Index::of(d);
    let n = ix.rows.len();
    if n == 0 && !d.embedded.contains_key(INDEX_FILE) {
        return 0;
    }
    store(d, &ix);
    n
}

/// After a command: a command that changed counted elements without keeping the stored index
/// (a plain ERASE, COPY, EXPLODE or MOVE of model pieces, the live rebuild) updates it by what
/// changed, so `bim.count`, the BOM, the takeoff, the estimate and a saved .cdy agree with a
/// recount. A command that wrote the index itself (a build, `bim.atoms.edit`) is left alone.
/// The cost follows the change, not the model's size.
pub(crate) fn after_command(s: &mut Session, before: Option<&std::sync::Arc<Drawing>>, uid: Option<u64>) {
    // The supports the command placed or moved itself, read before any follow-up (Q6819).
    let hand = match (before, s.state()) {
        (Some(b), Ok(st)) if uid.is_none_or(|u| u == st.uid) && !std::sync::Arc::ptr_eq(b, &st.doc) => supportfollow::touched_supports(b, &st.doc),
        _ => Default::default(),
    };
    // And the wires it made or moved itself (Q6851).
    let hand_wires = match (before, s.state()) {
        (Some(b), Ok(st)) if uid.is_none_or(|u| u == st.uid) && !std::sync::Arc::ptr_eq(b, &st.doc) => wirefollow::touched_wires(b, &st.doc),
        _ => Default::default(),
    };
    // And the sticks it erased by hand: their legs stay erased at every re-cut (Q6926).
    let erased = match (before, s.state()) {
        (Some(b), Ok(st)) if uid.is_none_or(|u| u == st.uid) && !std::sync::Arc::ptr_eq(b, &st.doc) => erasedlegs::erased_by_hand(b, &st.doc),
        _ => Vec::new(),
    };
    if !erased.is_empty()
        && let Ok(d) = s.doc_mut()
    {
        erasedlegs::after_command(d, erased);
    }
    // First the boxes follow the devices the command moved (Q6725): the index takes them in.
    follow::after_command(s, before, uid);
    // Then each box the command could have changed takes its devices' circuits (Q6807).
    boxcircuit::after_command(s, before, uid);
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || std::sync::Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    // A piece whose body the command moved, turned, scaled or stretched: its ends, length and
    // height follow it (Q6723), before the index takes its length.
    let edits = bodyfollow::followed_bodies(before, &st.doc);
    if !edits.is_empty()
        && let Ok(d) = s.doc_mut()
    {
        bodyfollow::write_followed(d, edits);
    }
    // A stick laid again, made or taken away: its raceway's supports laid again on it (Q6819).
    supportfollow::after_command(s, before, &hand);
    // A run's sticks laid again, made or taken away: its wires laid again along them (Q6851).
    wirefollow::after_command(s, before, &hand_wires);
    // The firestops follow the crossings of the runs and rated walls it changed (Q6781).
    super::tradeatoms::firestops_after_command(s, Some(before), uid);
    let Ok(st) = s.state() else { return };
    let (Some(old), Some(now)) = (before.embedded.get(INDEX_FILE), st.doc.embedded.get(INDEX_FILE)) else { return };
    if !std::sync::Arc::ptr_eq(old, now) {
        return;
    }
    let Some(ix) = changed_index(before, &st.doc) else { return };
    if let Ok(d) = s.doc_mut() {
        store_live(d, ix);
    }
}

/// After a change made outside a command (the live rebuild's hand edits put back after the
/// build): `d`'s stored index, still the one `before` held, follows what changed since.
pub(crate) fn follow_changes(before: &Drawing, d: &mut Drawing) {
    let (Some(old), Some(now)) = (before.embedded.get(INDEX_FILE), d.embedded.get(INDEX_FILE)) else { return };
    if !std::sync::Arc::ptr_eq(old, now) || d.model.unchanged_from(&before.model) {
        return;
    }
    if let Some(ix) = changed_index(before, d) {
        store_live(d, ix);
    }
}

thread_local! {
    /// The index an edit's update last stored, and the very bytes it was stored as (Q6567): the
    /// next update starts from it instead of reading the stored index again (tens of thousands of
    /// rows on a whole building: every erase of a built device read them all).
    static LIVE: std::cell::RefCell<Option<(std::sync::Weak<Vec<u8>>, Index)>> = const { std::cell::RefCell::new(None) };
}

/// Store `ix` as an edit's update left it, kept for the next update.
fn store_live(d: &mut Drawing, ix: Index) {
    let bytes = std::sync::Arc::new(ix.to_bytes());
    LIVE.with(|c| *c.borrow_mut() = Some((std::sync::Arc::downgrade(&bytes), ix)));
    d.embedded.insert(INDEX_FILE.into(), bytes);
}

/// `d`'s stored index: the one an update stored, when `d` holds those very bytes, else read.
fn live_or_stored(d: &Drawing) -> Option<Index> {
    let b = d.embedded.get(INDEX_FILE)?;
    let held = LIVE.with(|c| {
        let mut c = c.borrow_mut();
        match c.take() {
            Some((w, ix)) if std::ptr::eq(w.as_ptr(), std::sync::Arc::as_ptr(b)) => Some(ix),
            other => {
                *c = other;
                None
            }
        }
    });
    held.or_else(|| {
        #[cfg(test)]
        tests::INDEX_READS.with(|n| n.set(n.get() + 1));
        stored(d)
    })
}

/// `before`'s stored index changed by what changed in the counted pieces from `before` to `now`
/// (`None`: no counted piece changed, or `before` has no index).
fn changed_index(before: &Drawing, now: &Drawing) -> Option<Index> {
    let (added, modified, erased) = before.model.changes(&now.model);
    let was = |h: &Handle| before.model.get(*h).and_then(|e| counted(e));
    let is = |h: &Handle| now.model.get(*h).and_then(|e| counted(e));
    let mut out = Vec::new();
    let mut new = Vec::new();
    for h in &modified {
        let (a, b) = (was(h), is(h));
        if a != b {
            out.extend(a);
            new.extend(b);
        }
    }
    out.extend(erased.iter().filter_map(was));
    new.extend(added.iter().filter_map(is));
    if out.is_empty() && new.is_empty() {
        return None;
    }
    let mut ix = live_or_stored(before)?;
    for (k, m) in &out {
        ix.remove(k, m);
    }
    for (k, m) in new {
        ix.add(k, &m);
    }
    Some(ix)
}

/// A filter of `bim.count`: each given dimension must match.
#[derive(Clone, Debug, Default)]
pub(crate) struct Filter {
    pub kind: Option<String>,
    pub size: Option<String>,
    pub ty: Option<String>,
    pub level: Option<String>,
    pub room: Option<String>,
    pub circuit: Option<String>,
    pub system: Option<String>,
    pub trade: Option<String>,
    pub item: Option<String>,
    /// `drawn`, `derived` or `inferred` (Q6216).
    pub made: Option<String>,
}

/// Size text compared without quotes, spaces or `in`: `1"` = `1` = `1 in`.
fn norm_size(s: &str) -> String {
    let t = s.trim().to_ascii_lowercase().replace("in.", "").replace("inch", "").replace(" in", "");
    t.chars().filter(|c| !matches!(c, '"' | '\'' | ' ')).collect()
}

/// A kind as asked: `stick` and `conduit` are a conduit stick; `ell`, `bend` an elbow.
fn norm_kind(s: &str) -> String {
    let k = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match k.as_str() {
        "stick" | "sticks" | "conduit_stick" | "raceway" => "conduit".into(),
        "ell" | "ells" | "elbows" => "elbow".into(),
        "bends" | "field_bend" | "field_bends" => "bend".into(),
        "couplings" => "coupling".into(),
        "connectors" => "connector".into(),
        "straps" | "support" | "supports" | "staple" => "strap".into(),
        "trapeze" | "trapezes" | "unistrut" | "channel" | "struts" => "strut".into(),
        "threaded_rod" | "rods" | "hanger_rod" => "rod".into(),
        "riser_clamps" => "riser_clamp".into(),
        "roof_supports" | "rooftop_support" | "rooftop_supports" | "roof_base" | "roof_bases" => "roof_support".into(),
        "boxes" | "outlet_box" | "junction_box" => "box".into(),
        key::MUD_RING | "plaster_ring" | "rings" => "ring".into(),
        "wires" | "conductor" | key::CONDUCTORS => "wire".into(),
        "cables" | "romex" => "cable".into(),
        "breakers" | "circuit_breaker" | "circuit_breakers" | "cb" => "breaker".into(),
        "outlet" | "receptacles" => "receptacle".into(),
        "light" | "light_fixture" | "luminaires" => "luminaire".into(),
        _ => k,
    }
}

impl Filter {
    pub(crate) fn from_params(p: &Value) -> Filter {
        let g = |k: &str| {
            p.get(k).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| n.to_string()))).filter(|s| !s.trim().is_empty())
        };
        Filter {
            kind: g(key::KIND),
            size: g("size"),
            ty: g("type"),
            level: g(key::LEVEL),
            room: g(key::ROOM),
            circuit: g(key::CIRCUIT),
            system: g(key::SYSTEM),
            trade: g("trade"),
            item: g("item"),
            made: g("made"),
        }
    }
    pub(crate) fn matches(&self, k: &Key) -> bool {
        let eq = |want: &Option<String>, have: &str| want.as_deref().is_none_or(|w| w.trim().eq_ignore_ascii_case(have.trim()));
        let kind_eq = |w: &str| {
            let (want, have) = (norm_kind(w), k.kind.replace(' ', "_").to_ascii_lowercase());
            // `studs`, `sheets`, `trusses`: the plural of a kind is the kind.
            want == have || want.strip_suffix("es").is_some_and(|x| x == have) || want.strip_suffix('s').is_some_and(|x| x == have)
        };
        self.kind.as_deref().is_none_or(kind_eq)
            && self.trade.as_deref().is_none_or(|w| super::tradeatoms::trade_eq(w, &k.trade))
            && self.item.as_deref().is_none_or(|w| k.item.to_ascii_lowercase().contains(&w.trim().to_ascii_lowercase()))
            && self.size.as_deref().is_none_or(|w| norm_size(w) == norm_size(&k.size))
            && self.ty.as_deref().is_none_or(|w| k.ty.to_ascii_lowercase().contains(&w.trim().to_ascii_lowercase()))
            && eq(&self.level, &k.level)
            && eq(&self.room, &k.room)
            && eq(&self.circuit, &k.circuit)
            && eq(&self.system, &k.system)
            && self.made.as_deref().is_none_or(|w| w.trim().eq_ignore_ascii_case(made_name(&k.made)))
    }
}

/// What an element is counted as in the index: an atom by its kind, a device by its own kind;
/// with its length (feet) and whether it is on an estimated route. Nothing for other elements.
pub(crate) fn counted(e: &Entity) -> Option<(Key, Measure)> {
    super::wallgen::made_as(e)?;
    counted_with(e, &props::read(&e.common.xdata))
}

/// [`counted`] with the element's properties already read (`ps`, its store): a pass that reads
/// them anyway reads them once (Q6568).
pub(crate) fn counted_with(e: &Entity, ps: &props::Props) -> Option<(Key, Measure)> {
    let (mut k, m) = counted_as(e, ps)?;
    k.made = made_key(e);
    Some((k, m))
}

fn counted_as(e: &Entity, ps: &props::Props) -> Option<(Key, Measure)> {
    let part = super::wallgen::made_as(e)?;
    let level = super::bspec::made_level(e).unwrap_or_default();
    let text = |k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
    let num = |k: &str| ps.get(k).map(Prop::text).and_then(|t| t.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0);
    if let Some(kind) = ps.get(ATOM_KEY).map(Prop::text).filter(|k| !k.is_empty()) {
        let m = Measure {
            length_ft: num("length_ft").unwrap_or(0.0),
            area_sf: num("area_sf").unwrap_or(0.0),
            volume_cf: num("volume_cf").unwrap_or(0.0),
            weight_lb: num("weight_lb").unwrap_or(0.0),
            qty: num("qty").unwrap_or(1.0),
            estimated: text("estimated") == "true",
        };
        return Some((
            Key {
                kind,
                item: text("item"),
                size: text("size"),
                ty: text("type"),
                level,
                room: text(key::ROOM),
                circuit: text(key::CIRCUIT),
                system: text(key::SYSTEM),
                trade: text("trade"),
                made: String::new(),
            },
            m,
        ));
    }
    if part.eq_ignore_ascii_case("device") {
        let kind = ps.get(key::KIND).map(Prop::text).filter(|k| !k.trim().is_empty()).unwrap_or_else(|| "device".into());
        return Some((
            Key {
                kind: kind.replace(' ', "_").to_ascii_lowercase(),
                item: String::new(),
                size: String::new(),
                ty: text(key::TYPE_MARK),
                level,
                room: text(key::ROOM),
                circuit: text(key::CIRCUIT),
                system: String::new(),
                trade: String::new(),
                made: String::new(),
            },
            Measure::length(0.0, false),
        ));
    }
    // Casework (Q6162): counted as itself, the specialties'.
    if part.eq_ignore_ascii_case("casework") {
        return Some((
            Key {
                kind: "casework".into(),
                item: text("item"),
                size: text("size"),
                ty: text(key::TYPE_MARK),
                level,
                room: text(key::ROOM),
                circuit: String::new(),
                system: String::new(),
                trade: "specialties".into(),
                made: String::new(),
            },
            Measure::length(0.0, false),
        ));
    }
    // Doors and windows (Q6162): counted as themselves, with their opening's size.
    if part.eq_ignore_ascii_case("door") || part.eq_ignore_ascii_case("window") {
        return Some((
            Key {
                kind: part.to_ascii_lowercase(),
                item: text("item"),
                size: text("size"),
                ty: text(key::TYPE_MARK),
                level,
                room: text(key::ROOM),
                circuit: String::new(),
                system: String::new(),
                trade: "openings".into(),
                made: String::new(),
            },
            Measure { area_sf: num("area_sf").unwrap_or(0.0), ..Measure::length(0.0, false) },
        ));
    }
    None
}

// ─── Commands ────────────────────────────────────────────────────────────────

pub(crate) fn tally_json(t: &Tally) -> Value {
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    let mut j = json!({ "count": t.count, "length_ft": r2(t.length_ft), "estimated": t.estimated });
    // A building piece's measures (Q6162): only what the counted pieces have.
    if t.area_sf > 0.0 {
        j["area_sf"] = json!(r2(t.area_sf));
    }
    if t.volume_cf > 0.0 {
        j["volume_cf"] = json!(r2(t.volume_cf));
        j["volume_cy"] = json!(r2(t.volume_cf / 27.0));
    }
    if t.weight_lb > 0.0 {
        j["weight_lb"] = json!(r2(t.weight_lb));
    }
    if (t.pieces() - t.count as f64).abs() > 1e-9 {
        j["pieces"] = json!(r2(t.pieces()));
    }
    j
}

fn run_count(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "bim.count";
    let started = web_time::Instant::now();
    let group_by = p.get("group_by").and_then(Value::as_str).map(str::to_ascii_lowercase);
    if let Some(g) = group_by.as_deref()
        && !matches!(g, key::KIND | "item" | "size" | "type" | key::LEVEL | "room" | "circuit" | key::SYSTEM | "trade" | "made")
    {
        return Err(bad(CMD, format!("`group_by` must be kind, item, size, type, level, room, circuit, system, trade or made, not `{g}`")));
    }
    if let Some(m) = str_param(p, "made")
        && cadaddy_walk3d::Made::parse(m).is_none()
    {
        return Err(bad(CMD, "`made` is drawn, derived or inferred"));
    }
    let f = Filter::from_params(p);
    if bool_or(p, "refresh", false) {
        let d = s.doc_mut()?;
        let ix = Index::of(d);
        store(d, &ix);
        s.touch();
    }
    let d = s.doc()?;
    let (ix, from) = match stored_cached(d) {
        Some(ix) => (ix, "index"),
        None => (std::rc::Rc::new(Index::of(d)), "recount"),
    };
    let (total, groups) = ix.query(&f, group_by.as_deref());
    // A kind no piece is (Q6384): elements of the model it doesn't count (walls, rooms, ducts)
    // are refused with where they are counted; any other kind says the model has none.
    let mut kind_note = None;
    if let Some(k) = f.kind.as_deref().filter(|_| total.count == 0) {
        let only = Filter { kind: Some(k.to_string()), ..Filter::default() };
        if !ix.rows.keys().any(|key| only.matches(key)) {
            if let Some((kind, n)) = uncounted_elements(d, k) {
                return Err(bad(
                    CMD,
                    format!(
                        "`{kind}` is not a kind of piece bim.count counts ({n} {kind} element(s) in the model): count them with bim.takeoff, bim.props.find {{kind: \"{kind}\"}} or bim.schedule"
                    ),
                ));
            }
            let mut kinds: Vec<&str> = ix.rows.keys().map(|key| key.kind.as_str()).collect();
            kinds.dedup();
            kinds.truncate(40);
            kind_note = Some(if kinds.is_empty() {
                format!("no piece of kind `{}` in the model", k.trim())
            } else {
                format!("no piece of kind `{}` in the model (its kinds: {})", k.trim(), kinds.join(", "))
            });
        }
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let mut out = tally_json(&total);
    // Every total split by what it is by the documents (Q6216): drawn, derived, inferred.
    let (_, by_made) = ix.query(&f, Some("made"));
    out["by_made"] = cadaddy_walk3d::Made::ALL
        .iter()
        .map(|m| (m.as_str().to_string(), tally_json(&by_made.get(m.as_str()).copied().unwrap_or_default())))
        .collect::<serde_json::Map<_, _>>()
        .into();
    out["from"] = json!(from);
    out["index_rows"] = json!(ix.rows.len());
    out["ms"] = json!((ms * 1000.0).round() / 1000.0);
    if let Some(g) = group_by.as_deref() {
        out["rows"] = Value::Array(
            groups
                .iter()
                .take(10_000)
                .map(|(v, t)| {
                    let mut r = tally_json(t);
                    r[g] = json!(v);
                    r
                })
                .collect(),
        );
    }
    if bool_or(p, "verify", false) {
        let t0 = web_time::Instant::now();
        let full = Index::of(s.doc()?);
        let (t, _) = full.query(&f, None);
        let recount_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let close = |a: f64, b: f64| (a - b).abs() <= 0.01 + 1e-9 * a.abs().max(b.abs());
        let mut v = tally_json(&t);
        v["matches"] = json!(
            t.count == total.count
                && close(t.length_ft, total.length_ft)
                && close(t.area_sf, total.area_sf)
                && close(t.volume_cf, total.volume_cf)
                && close(t.weight_lb, total.weight_lb)
                && close(t.qty, total.qty)
                && full.rows.len() == ix.rows.len()
                && full.rows.iter().zip(ix.rows.iter()).all(|((ka, ta), (kb, tb))| ka == kb && ta.count == tb.count)
        );
        v["recount_ms"] = json!((recount_ms * 10.0).round() / 10.0);
        out["verify"] = v;
    }
    if from == "recount" && total.count == 0 && ix.rows.is_empty() {
        out["note"] = json!("the model has no pieces to count: build it (model.build) first");
    } else if let Some(n) = kind_note {
        out["note"] = json!(n);
    }
    Ok(out)
}

/// The model's elements of kind `k` (as asked: `walls` is `wall`) that the count index does not
/// count: their kind and how many, when there are any.
fn uncounted_elements(d: &Drawing, k: &str) -> Option<(String, usize)> {
    let want = norm_kind(k);
    // A run the pieces are cut from is counted once its pieces are built.
    if matches!(want.as_str(), "conduit" | "cable" | "wire") {
        return None;
    }
    let is = |have: &str| {
        let have = have.replace(' ', "_").to_ascii_lowercase();
        want == have || want.strip_suffix("es").is_some_and(|x| x == have) || want.strip_suffix('s').is_some_and(|x| x == have)
    };
    let mut found: Option<(String, usize)> = None;
    for e in d.model.iter().take(MAX_ELEMENTS) {
        let Some(kind) = super::elemprops::element_kind(e).filter(|kind| is(kind.as_str())) else { continue };
        // Counted: the kind is counted, unless it is counted as a piece of another kind (a pipe's
        // hanger or insulation, Q6868: the pipe itself is still not a counted piece).
        if let Some((key, _)) = counted(e) {
            if is(&key.kind) || key.kind == want {
                return None;
            }
            continue;
        }
        found.get_or_insert((kind.into(), 0)).1 += 1;
    }
    found
}

/// The atom property values an edit can change, before and after.
/// The kinds of piece whose item is their type's (a raceway's or a cable's pieces).
const TYPED_ITEMS: [&str; 8] = ["conduit", "coupling", "connector", "elbow", "offset", "bend", "strap", "cable"];

fn atom_view(ps: &cadaddy_doc::props::Props) -> Value {
    let t = |k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
    json!({ "size": t("size"), "type": t("type"), "item": t("item"), "length_ft": ps.get("length_ft").map(Prop::text).and_then(|v| v.parse::<f64>().ok()) })
}

fn run_edit(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "bim.atoms.edit";
    let h = p.get("handle").and_then(Value::as_str).and_then(Handle::parse_hex).ok_or_else(|| bad(CMD, "`handle` (hex) is required"))?;
    let length = match p.get("length_ft") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|v| v.is_finite() && *v > 0.0 && *v <= 10_000.0)
                .ok_or_else(|| bad(CMD, "`length_ft` must be a length in feet over 0 and up to 10000"))?,
        ),
    };
    let text = |k: &str| -> Result<Option<String>> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(t)) if !t.trim().is_empty() && t.len() <= 200 => Ok(Some(t.trim().to_string())),
            Some(_) => Err(bad(CMD, format!("`{k}` must be text (up to 200 characters)"))),
        }
    };
    let (size, ty) = (text("size")?, text("type")?);
    if length.is_none() && size.is_none() && ty.is_none() {
        return Err(bad(CMD, "give what to change: `length_ft`, `size` or `type`"));
    }
    let upf = super::bspec::current(s, CMD).map(|(sp, _)| sp.units_per_foot).ok().filter(|u| u.is_finite() && *u > 0.0).unwrap_or(12.0);
    let d = s.doc()?;
    let e = d.model.get(h).cloned().ok_or_else(|| bad(CMD, format!("there is no object {} in the model", h.hex())))?;
    let (old_key, old_m) = counted(&e)
        .filter(|(k, _)| !k.kind.is_empty())
        .ok_or_else(|| bad(CMD, format!("{} is not a piece of a run (build the model's runs first)", h.hex())))?;
    let ps = props::read(&e.common.xdata);
    if ps.get(ATOM_KEY).is_none() {
        return Err(bad(CMD, format!("{} is a device, not a piece of a run: edit it with bim.props.set", h.hex())));
    }
    let before = atom_view(&ps);
    let mut ps2 = ps.clone();
    let user = || Source::user();
    if let Some(l) = length {
        if ps.get("length_ft").is_none() {
            return Err(bad(CMD, format!("a {} has no length to change", old_key.kind)));
        }
        ps2.set("length_ft", Prop::new(format!("{:.4}", l).trim_end_matches('0').trim_end_matches('.').to_string(), user()).with_unit("ft"));
        if l > 0.0 {
            ps2.set("cut", Prop::new("true", user()));
        }
    }
    if let Some(z) = &size {
        ps2.set("size", Prop::new(z.clone(), user()));
    }
    // A piece re-typed takes its new type's item, as if laid with it (Q6848).
    let old_ty = ps.get("type").map(Prop::text).unwrap_or_default();
    let mut followed_keys = Vec::new();
    if let Some(t) = &ty {
        let rl = rules();
        if retype::rule_of(t, rl).is_none() && TYPED_ITEMS.contains(&old_key.kind.as_str()) && retype::rule_of(&old_ty, rl).is_some() {
            let known: Vec<&str> = rl.raceways.keys().chain(rl.cables.keys()).map(String::as_str).collect();
            return Err(bad(
                CMD,
                format!(
                    "the rules know no raceway or cable type `{t}`, so a {} of it could not be bought: give one of {}",
                    old_key.kind,
                    known.join(", ")
                ),
            ));
        }
        ps2.set("type", Prop::new(t.clone(), user()));
        followed_keys = retype::follow_type(&mut ps2, &old_ty, rl);
    }
    // A stick's body follows its new length: from its start, along its centreline, every bend
    // kept where it is (its last leg longer or shorter); a cut that would take off a bend is
    // refused (Q6723).
    let mut bends: Option<(usize, usize)> = None;
    let new_mesh = match (&e.kind, length, old_key.kind.as_str()) {
        (cadaddy_doc::EntityKind::Mesh(m), Some(l), "conduit") => {
            match bodyfollow::centreline(m).or_else(|| build::stick_ends(&ps).map(|(a, b)| vec![a, b])) {
                Some(line) => {
                    let line2 = bodyfollow::lengthened(&line, l * upf).map_err(|shortest| {
                        bad(
                            CMD,
                            format!(
                                "{} bends {} time(s) along its length and its last bend is {:.2} ft from its start: {l} ft would cut a bend off; give more than that, or change the run's route",
                                h.hex(),
                                bodyfollow::bends(&line),
                                shortest / upf
                            ),
                        )
                    })?;
                    bends = Some((bodyfollow::bends(&line), bodyfollow::bends(&line2)));
                    let r = build::body_of(&ps) / 24.0 * upf;
                    let mut m2 = super::wallgen::empty_mesh();
                    for w in line2.windows(2) {
                        if let [a, b] = w {
                            build::tube(&mut m2, *a, *b, r, build::SIDES);
                        }
                    }
                    line2.last().copied().filter(|_| !m2.faces.is_empty()).map(|b2| (m2, b2))
                }
                None => None,
            }
        }
        _ => None,
    };
    if let Some((_, b2)) = &new_mesh {
        ps2.set("end", Prop::new(format!("{:.4},{:.4},{:.4}", b2.x, b2.y, b2.z), Source::computed()));
    }
    // A new size or type re-types the piece's build record: what it is reported as (Q6842); a
    // piece its new type gave a new item is reported by the item, as a build writes it (Q6848).
    let edits: Vec<props::Entry> = [("size", &size), ("type", &ty)]
        .into_iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| props::Entry { key: k.to_string(), prop: Prop::new(v.clone(), user()) }))
        .collect();
    let edits = super::bimlook::followed_edits(&edits, &ps2, &followed_keys);
    let xdata = super::bimlook::retype_record(&props::write(&e.common.xdata, &ps2), &edits);
    let d = s.doc_mut()?;
    d.modify_entity(h, |e| {
        e.common.xdata = xdata.into();
        if let Some((m, _)) = new_mesh {
            e.kind = cadaddy_doc::EntityKind::Mesh(m);
        }
    })
    .map_err(|err| bad(CMD, err.to_string()))?;
    // A stick re-typed: its own fittings follow it.
    let followed = if ty.is_some() { retype::follow_fittings(d, h, &old_ty, rules()) } else { Vec::new() };
    // The index: out with the old keys, in with the new.
    let e2 = d.model.get(h).cloned();
    let mut ix = stored(d).unwrap_or_else(|| Index::of(d));
    if stored(d).is_some() {
        ix.remove(&old_key, &old_m);
        if let Some((k, m)) = e2.as_deref().and_then(counted) {
            ix.add(k, &m);
        }
        for f in &followed {
            let Some(fe) = d.model.get(f.handle) else { continue };
            if let Some((k, m)) = counted_with(fe, &f.before) {
                ix.remove(&k, &m);
            }
            if let Some((k, m)) = counted(fe) {
                ix.add(k, &m);
            }
        }
    }
    let rows = ix.rows.len();
    let total: u64 = ix.rows.values().map(|t| t.count).sum();
    store(d, &ix);
    s.touch();
    Ok(json!({
        "handle": h.hex(),
        key::KIND: old_key.kind,
        "before": before,
        "after": atom_view(&ps2),
        "bends": bends.map(|(b, a)| json!({ "before": b, "after": a })),
        "followed": followed.iter().map(retype::Followed::json).collect::<Vec<_>>(),
        "index": { "rows": rows, "count": total },
    }))
}

/// Whether an element is a piece of a run (an atom).
pub(crate) fn is_atom(e: &Entity) -> bool {
    super::bimlook::made_tag(e, "part").is_some_and(|p| p.starts_with("atom:"))
}

/// The circuit labels of a homerun's list (`LP-1,3, LP-5`: a label's poles are joined by a bare
/// comma, the labels by a comma and a space), each trimmed; the empty ones dropped.
pub(crate) fn circuit_list(text: &str) -> Vec<String> {
    text.split(", ").map(str::trim).filter(|l| !l.is_empty()).take(64).map(str::to_string).collect()
}

/// The handles an element's `connects` property names.
pub(crate) fn connects_of(e: &Entity) -> Vec<Handle> {
    props::read(&e.common.xdata)
        .get(key::CONNECTS)
        .map(Prop::text)
        .map(|t| t.split([',', ' ']).filter_map(Handle::parse_hex).take(64).collect())
        .unwrap_or_default()
}

fn node_json(e: &Entity) -> Value {
    let ps = props::read(&e.common.xdata);
    let t = |k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
    let kind = ps
        .get(ATOM_KEY)
        .map(Prop::text)
        .or_else(|| ps.get(key::KIND).map(Prop::text))
        .unwrap_or_else(|| super::wallgen::made_as(e).unwrap_or_default());
    let mut j = json!({ "handle": e.handle.hex(), key::KIND: kind, "item": t("item"), "size": t("size"), key::CIRCUIT: t(key::CIRCUIT) });
    if let Some(tag) = super::bimlook::made_tag(e, "tag") {
        j["tag"] = json!(tag);
    }
    j
}

fn is_gear(e: &Entity) -> bool {
    super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment"))
}

fn run_chain(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "bim.chain";
    let h = p.get("handle").and_then(Value::as_str).and_then(Handle::parse_hex).ok_or_else(|| bad(CMD, "`handle` (hex) is required"))?;
    let limit = p.get("limit").and_then(Value::as_u64).map_or(2000, |n| n.clamp(1, MAX_WALK as u64) as usize);
    let d = s.doc()?;
    let start = d.model.get(h).cloned().ok_or_else(|| bad(CMD, format!("there is no object {} in the model", h.hex())))?;
    // A fire alarm element (Q6503) walks its own circuit's cable to the panel or power supply its
    // circuit leaves (passing the modules and power supplies on the way), not any gear it meets.
    let sps = props::read(&start.common.xdata);
    let fa_system = sps.get("fa_system").map(Prop::text).filter(|v| !v.trim().is_empty());
    let fa_source = sps.get("fa_source").map(Prop::text).filter(|v| !v.trim().is_empty());
    let other_system = |e: &Entity| {
        fa_system.as_ref().is_some_and(|sy| {
            let ps = props::read(&e.common.xdata);
            ps.get(ATOM_KEY).is_some() && ps.get(key::SYSTEM).map(Prop::text).is_some_and(|s| !s.eq_ignore_ascii_case(sy))
        })
    };
    let source_gear = |e: &Entity| {
        is_gear(e) && fa_source.as_ref().is_none_or(|t| super::bimlook::made_tag(e, "tag").is_some_and(|g| g.eq_ignore_ascii_case(t.trim())))
    };
    // A unit a circuit feeds (a fan coil, a heat pump: equipment of a kind that is no gear) is a
    // load, not where the circuit comes from: a power walk passes it by for gear that feeds
    // circuits, and ends on it only when it reaches no such gear.
    let load = |e: &Entity| {
        fa_system.is_none()
            && super::bimlook::made_tag(e, "part")
                .and_then(|p| p.split_once(':').map(|(_, k)| k.trim().to_string()))
                .is_some_and(|k| !k.is_empty() && !super::breakers::is_gear_kind(&k))
    };
    // Breadth first over `connects` to the nearest gear (a panel): the shortest feed.
    let mut prev: HashMap<Handle, Handle> = HashMap::new();
    let mut seen: BTreeSet<Handle> = BTreeSet::from([h]);
    let mut queue: VecDeque<Handle> = VecDeque::from([h]);
    let mut found: Option<Handle> = None;
    let mut at_load: Option<Handle> = None;
    while let Some(x) = queue.pop_front() {
        if seen.len() > limit {
            break;
        }
        let Some(e) = d.model.get(x) else { continue };
        if x != h && source_gear(e) {
            if load(e) {
                at_load.get_or_insert(x);
                continue;
            }
            found = Some(x);
            break;
        }
        for n in connects_of(e) {
            if d.model.get(n).is_some_and(|ne| other_system(ne)) {
                continue;
            }
            if seen.insert(n) {
                prev.insert(n, x);
                queue.push_back(n);
            }
        }
    }
    let found = found.or(at_load);
    let mut path: Vec<Handle> = Vec::new();
    if let Some(mut x) = found {
        path.push(x);
        while let Some(&y) = prev.get(&x) {
            path.push(y);
            x = y;
            if path.len() > limit {
                break;
            }
        }
        path.reverse();
    }
    let length_ft: f64 = path
        .iter()
        .filter_map(|x| d.model.get(*x))
        .filter_map(|e| {
            let ps = props::read(&e.common.xdata);
            let k = ps.get(ATOM_KEY).map(Prop::text)?;
            matches!(k.as_str(), "conduit" | "cable").then(|| ps.get("length_ft").map(Prop::text).and_then(|t| t.parse::<f64>().ok()))?
        })
        .sum();
    // Up the feeders from the panel.
    let mut upstream = Vec::new();
    let mut at = found;
    let mut hops = 0;
    while let Some(x) = at {
        let Some(e) = d.model.get(x) else { break };
        let up = props::read(&e.common.xdata).get(key::FED_FROM).map(Prop::text).and_then(|t| Handle::parse_hex(t.trim()));
        match up.and_then(|u| d.model.get(u)) {
            Some(g) if hops < 32 && !upstream.iter().any(|v: &Value| v["handle"] == json!(g.handle.hex())) => {
                upstream.push(node_json(g));
                at = Some(g.handle);
                hops += 1;
            }
            _ => break,
        }
    }
    // The breaker its circuit leaves the panel on (Q6166): the device's, else a piece's on the way.
    let breaker = std::iter::once(h)
        .chain(path.iter().copied())
        .filter_map(|x| d.model.get(x))
        .find_map(|e| props::read(&e.common.xdata).get("breaker_handle").and_then(|p| Handle::parse_hex(p.text().trim())))
        .and_then(|b| d.model.get(b))
        .map(|e| {
            let ps = props::read(&e.common.xdata);
            let mut j = node_json(e);
            for k in ["type", "trip_a", "poles", "load", "panel", "source_row"] {
                if let Some(v) = ps.get(k).filter(|v| v.has_value()) {
                    j[k] = v.value.clone();
                }
            }
            j
        });
    Ok(json!({
        "from": node_json(&start),
        "breaker": breaker,
        "path": path.iter().filter_map(|x| d.model.get(*x)).map(|e| node_json(e)).collect::<Vec<_>>(),
        "source": found.and_then(|x| d.model.get(x)).map(|e| node_json(e)),
        "upstream": upstream,
        key::CIRCUIT: fa_system.as_ref().map(|sy| json!({key::SYSTEM: sy, "name": sps.get("fa_circuit").map(Prop::text), "source": fa_source})),
        "length_ft": (length_ft * 100.0).round() / 100.0,
        "note": if found.is_none() { json!("no panel reached through what it connects to (an open end, or a run of no circuit)") } else { Value::Null },
    }))
}

/// How a device stands against the face of its wall: its front's distance from the face along
/// the face's outward direction (inches; positive: proud of the wall, negative: recessed).
fn wall_face_of(d: &Drawing, e: &Entity, upf: f64) -> Option<Value> {
    let ps = props::read(&e.common.xdata);
    // The face's direction is `face_normal` (older models kept it in `host_face`, now the face's name).
    let out = ["face_normal", "host_face"].iter().find_map(|k| {
        let t = ps.get(k)?.text();
        let v: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        match v[..] {
            [x, y] if x.is_finite() && y.is_finite() && x.hypot(y) > 1e-9 => Some(cadaddy_geom::Vec2::new(x, y) * (1.0 / x.hypot(y))),
            _ => None,
        }
    })?;
    let b = cadaddy_doc::entity_bounds(d, e, 0);
    if b.is_empty() {
        return None;
    }
    let level = super::bspec::made_level(e).unwrap_or_default();
    let walls = super::propfill::wall_footprints(d);
    let centre = b.center();
    let f = super::propfill::wall_face(&walls, &level, centre, super::propfill::HOST_SNAP_FT * upf, None)?;
    // Its depth across the face, and its front: the side its room sees.
    let depth = (b.max - b.min).dot(cadaddy_geom::Vec2::new(out.x.abs(), out.y.abs()));
    let front = centre + out * (depth / 2.0);
    let off = (front - f.at).dot(f.out) / upf * 12.0;
    let r = (off * 100.0).round() / 100.0;
    let as_ = if off.abs() < 0.125 {
        "flush"
    } else if off > 0.0 {
        "proud"
    } else {
        "recessed"
    };
    Some(json!({ "inches": r, "as": as_, "wall": f.wall.hex() }))
}

/// What `bim.element` adds for an atom or a device: what it is as a piece, and its
/// neighbours; a device's box and what feeds it, and how it stands on its wall's face.
pub(crate) fn element_detail(d: &Drawing, e: &Entity, upf: f64) -> Option<Value> {
    let ps = props::read(&e.common.xdata);
    let t = |k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
    let neighbours = |hs: &[Handle]| -> Vec<Value> { hs.iter().take(64).filter_map(|h| d.model.get(*h)).map(|n| node_json(n)).collect() };
    if let Some(kind) = ps.get(ATOM_KEY).map(Prop::text) {
        let mut j = json!({
            key::KIND: kind,
            "item": t("item"),
            "type": t("type"),
            "size": t("size"),
            "run": t("run"),
            key::CIRCUIT: t(key::CIRCUIT),
            key::PANEL: t(key::PANEL),
            key::SYSTEM: t(key::SYSTEM),
            key::ROOM: t(key::ROOM),
            "estimated": t("estimated") == "true",
            key::CONNECTS: neighbours(&connects_of(e)),
        });
        if let Some(l) = ps.get("length_ft").map(Prop::text).and_then(|v| v.parse::<f64>().ok()) {
            j["length_ft"] = json!(l);
        }
        for k in [
            "angle_deg",
            "cubic_in",
            "color",
            "conductor",
            key::CONDUCTORS,
            "cut",
            "depth_in",
            key::BOX_OF,
            "source_rule",
            "bends_deg",
            "review",
            "entry_gap_ft",
            "junction",
        ] {
            if let Some(v) = ps.get(k) {
                j[k] = json!(v.text());
            }
        }
        return Some(j);
    }
    let boxed = ps.get("box").map(Prop::text).and_then(|b| Handle::parse_hex(b.trim()));
    let face = wall_face_of(d, e, upf);
    // Equipment fed in its own wiring compartment has no box: what feeds it all the same.
    let fed: Vec<Handle> =
        ps.get("fed_by").map(Prop::text).map(|t| t.split([',', ' ']).filter_map(Handle::parse_hex).take(16).collect()).unwrap_or_default();
    if boxed.is_none() && face.is_none() && fed.is_empty() {
        return None;
    }
    let mut j = json!({ "box": boxed.and_then(|b| d.model.get(b)).map(|n| node_json(n)), "fed_by": neighbours(&fed) });
    if let Some(f) = face {
        j["wall_face"] = f;
    }
    Some(j)
}

/// Mark a source kind a rule (`company default`) as `default`, a code citation as `code`.
pub(crate) fn rule_source(text: &str) -> Source {
    let kind = if text.contains("company default") || text.starts_with("trade stock") || text.starts_with("the trade") {
        SourceKind::Default
    } else {
        SourceKind::Rule
    };
    Source::from_doc(kind, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ft: f64) -> Vec<Vec3> {
        vec![Vec3::new(0.0, 0.0, 120.0), Vec3::new(ft * 12.0, 0.0, 120.0)]
    }

    fn count(p: &Pieces, kind: &str) -> usize {
        p.atoms.iter().filter(|a| a.kind == kind).count()
    }

    fn said(v: &[(&str, &str)]) -> Vec<(String, String, String)> {
        v.iter().map(|(k, x)| (k.to_string(), x.to_string(), format!("doc of {k}"))).collect()
    }

    #[test]
    fn a_luminaires_box_is_decided_by_the_strongest_words_its_documents_say() {
        let lb = &rules().luminaire_box;
        // The cut sheet's canless wafer beats the schedule's "surface".
        let d = lb.decide(&said(&[("installation", "SURFACE/CEILING"), ("junction_box", "canless")]));
        assert!(!d.takes_box, "{d:?}");
        assert_eq!((d.found.as_str(), d.field.as_str(), d.doc.as_str()), ("canless", "junction_box", "doc of junction_box"));
        // A recessed row whose cut sheet mounts it on a junction box: a box.
        assert!(lb.decide(&said(&[("installation", "Recessed"), ("junction_box", "compatible junction box")])).takes_box);
        // The schedule's words alone, in any case and column.
        assert!(!lb.decide(&said(&[("fixture_description", "2x4 lay-in troffer")])).takes_box);
        assert!(!lb.decide(&said(&[("mounting_type", "recessed")])).takes_box);
        assert!(lb.decide(&said(&[("installation", "Pendant, 12' AFF")])).takes_box);
        // Nothing said: the usual box, said so.
        let none = lb.decide(&[]);
        assert!(none.takes_box && none.found.is_empty() && !none.source.is_empty(), "{none:?}");
        // A field the rules don't read decides nothing.
        assert!(lb.decide(&said(&[("finish", "recessed bronze")])).found.is_empty());
    }

    #[test]
    fn a_cut_sheet_is_read_for_its_junction_box_words_only() {
        let lb = &rules().luminaire_box;
        let lines = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(lb.cut_sheet_words(&lines(&["ML9 4in CANLESS downlight", "Remote driver / junction box"])).as_deref(), Some("canless"));
        assert_eq!(lb.cut_sheet_words(&lines(&["Housing with integral junction box", "canless"])).as_deref(), Some("integral junction box"));
        assert_eq!(lb.cut_sheet_words(&lines(&["Universal J-box pattern on back plate"])).as_deref(), Some("j-box pattern"));
        // Mounting words on a cut sheet (recessed, surface, ceiling) are not its junction box.
        assert_eq!(lb.cut_sheet_words(&lines(&["Recessed or surface ceiling mounting", "LED 90 CRI"])), None);
    }

    #[test]
    fn a_feeders_wires_are_of_its_material_with_the_makeup_each_end_takes() {
        let rl = rules();
        let al = rl.feeder_conductors.get("al").expect("aluminum");
        let opts = WireOpts { kind: Some((al, "rule")), makeup_ft: [3.0, 0.0], makeup_source: "gear", phases: 3 };
        let w = wires_with(&line(20.0), 12.0, "3#4/0 + 1#4/0 + 1#4G", &[1, 3, 5], "120/208", rl, &opts);
        assert_eq!(w.len(), 5);
        assert!(w.iter().all(|a| (a.length_ft - 23.0).abs() < 1e-9 && a.item == "XHHW aluminum" && a.ty == "XHHW-2"), "{w:?}");
        assert_eq!(w.iter().filter(|a| a.size == "#4/0").count(), 4);
        // A branch circuit's wires stay THHN copper with the box makeup at both ends.
        let b = wires(&line(20.0), 12.0, "2#12 + 1#12G", &[1], "120/208", rl);
        assert!(b.iter().all(|a| (a.length_ft - (20.0 + 2.0 * rl.makeup_ft)).abs() < 1e-9), "{b:?}");
        assert_eq!(b.iter().filter(|a| a.item == "Copper ground, green").count(), 1);
    }

    #[test]
    fn a_37_ft_run_of_1_inch_emt_is_four_sticks_three_couplings_two_connectors() {
        let r = rules();
        let (name, emt) = r.raceway_named("1\" EMT").unwrap();
        assert_eq!(name, "EMT");
        let p = raceway_pieces(&line(37.0), 12.0, 1.0, name, emt, false, r);
        let sticks: Vec<f64> = p.atoms.iter().filter(|a| a.kind == "conduit").map(|a| (a.length_ft * 1000.0).round() / 1000.0).collect();
        assert_eq!(sticks, vec![10.0, 10.0, 10.0, 7.0]);
        assert_eq!(p.atoms.iter().filter(|a| a.kind == "conduit" && a.cut).count(), 1);
        assert_eq!(count(&p, "coupling"), 3);
        assert_eq!(count(&p, "connector"), 2);
        assert_eq!(count(&p, "locknut"), 2);
        assert_eq!(count(&p, "bushing"), 0);
        assert_eq!(count(&p, "elbow"), 0);
        assert!(p.atoms.iter().all(|a| a.size == "1\""));
        assert!(p.atoms.iter().filter(|a| a.kind == "coupling").all(|a| a.item == "EMT coupling"));
        // Straps within 3' of each end and no more than 10' apart: 3, ~13.3, ~23.7, 34.
        let st: Vec<f64> = p
            .atoms
            .iter()
            .filter(|a| a.kind == "strap")
            .filter_map(|a| a.extra.iter().find(|x| x.0 == "station_ft"))
            .map(|x| x.1.parse().unwrap())
            .collect();
        assert_eq!(st.first().copied(), Some(3.0));
        assert_eq!(st.last().copied(), Some(34.0));
        assert!(st.windows(2).all(|w| w[1] - w[0] <= 10.0 + 1e-9), "{st:?}");
        // Every coupling joins two sticks, both ways.
        for (i, c) in p.atoms.iter().enumerate().filter(|(_, a)| a.kind == "coupling") {
            assert_eq!(c.connects.len(), 2);
            for j in &c.connects {
                assert!(p.atoms[*j].connects.contains(&i));
            }
        }
        assert_eq!(p.ends.iter().flatten().count(), 2);
        assert!((p.length_ft - 37.0).abs() < 1e-9);
    }

    #[test]
    fn a_turn_is_an_elbow_by_its_angle_and_a_short_step_is_an_offset() {
        let r = rules();
        let (name, emt) = r.raceway_named("EMT").unwrap();
        // 12' east, then 8' north in 1-1/4" EMT: a factory elbow (90°), sticks 10 + 2 and 8.
        let path = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(144.0, 0.0, 0.0), Vec3::new(144.0, 96.0, 0.0)];
        let p = raceway_pieces(&path, 12.0, 1.25, name, emt, false, r);
        assert_eq!(count(&p, "elbow"), 1);
        let el = p.atoms.iter().find(|a| a.kind == "elbow").unwrap();
        assert_eq!((el.angle_deg, el.item.as_str(), el.size.as_str()), (90.0, "EMT 90° elbow", "1-1/4\""));
        assert_eq!(count(&p, "conduit"), 3);
        // couplings: stick-stick, stick-elbow, elbow-stick.
        assert_eq!(count(&p, "coupling"), 3);
        assert!((p.bend_deg - 90.0).abs() < 1e-6);
        // The same turn in 3/4": bent by hand, the sticks run on through it (10' and 10').
        let p = raceway_pieces(&path, 12.0, 0.75, name, emt, false, r);
        assert_eq!((count(&p, "elbow"), count(&p, "bend"), count(&p, "conduit"), count(&p, "coupling")), (0, 1, 2, 1));
        let bend = p.atoms.iter().find(|a| a.kind == "bend").unwrap();
        assert_eq!(bend.item, "EMT field bend 90°");
        assert!(is_labor_item(&bend.item) && !is_labor_item("EMT 90° elbow"));
        let bent = p.atoms.iter().find(|a| a.kind == "conduit" && !a.path.is_empty()).unwrap();
        assert!((bent.length_ft - 10.0).abs() < 1e-9 && bent.path.len() == 3, "the first stick turns the corner: {bent:?}");
        assert_eq!(bend.connects.len(), 1);
        assert!(std::ptr::eq(&p.atoms[bend.connects[0]], bent));
        // 10' along, a 6" step up, 10' on: an offset, no elbows (1-1/4": a factory offset).
        let path = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(120.0, 0.0, 0.0), Vec3::new(120.0, 0.0, 6.0), Vec3::new(240.0, 0.0, 6.0)];
        let p = raceway_pieces(&path, 12.0, 1.25, name, emt, false, r);
        assert_eq!((count(&p, "offset"), count(&p, "elbow"), count(&p, "conduit")), (1, 0, 2));
        let p = raceway_pieces(&path, 12.0, 0.75, name, emt, false, r);
        assert_eq!((count(&p, "offset"), count(&p, "bend"), count(&p, "conduit")), (1, 0, 3));
        assert_eq!(p.atoms.iter().find(|a| a.kind == "offset").map(|a| a.item.as_str()), Some("EMT field offset"));
        // Four 90s and a fifth: over the 360° between pull points.
        let zig: Vec<Vec3> = (0..7).map(|i| Vec3::new(f64::from(i / 2) * 60.0, f64::from((i + 1) / 2 % 2) * 60.0, 0.0)).collect();
        let p = raceway_pieces(&zig, 12.0, 0.75, name, emt, false, r);
        assert!(p.bend_deg > emt.max_bends_deg, "{}", p.bend_deg);
        // Large conductors: a bushing at each end.
        let p = raceway_pieces(&line(20.0), 12.0, 2.0, name, emt, large_conductors("4#2 + 1#6G", r.bushing_min_awg), r);
        assert_eq!(count(&p, "bushing"), 2);
        assert!(!large_conductors("2#12 + 1#12G", r.bushing_min_awg));
    }

    #[test]
    fn pvc_straps_closer_by_its_size_table() {
        let r = rules();
        let (name, pvc) = r.raceway_named("1\" PVC SCH 40").unwrap();
        assert_eq!(name, "PVC");
        assert_eq!(pvc.strap_spacing(1.0), 3.0);
        assert_eq!(pvc.strap_spacing(2.0), 5.0);
        assert_eq!(pvc.strap_spacing(6.0), 8.0);
        let p = raceway_pieces(&line(30.0), 12.0, 1.0, name, pvc, false, r);
        let n = count(&p, "strap");
        assert!(n >= 9, "{n}");
    }

    #[test]
    fn a_25_ft_nm_12_2_from_a_panel_to_a_receptacle_box() {
        let r = rules();
        let (kind, nm) = r.cable_named("ROMEX").unwrap();
        assert_eq!(kind, "NM");
        // 20' along the ceiling then a 5' drop in the wall: 25' of run.
        let path = vec![Vec3::new(0.0, 0.0, 108.0), Vec3::new(240.0, 0.0, 108.0), Vec3::new(240.0, 0.0, 48.0)];
        let p = cable_pieces(&path, 12.0, kind, nm, "2#12 + 1#12G", r);
        let c = &p.atoms[0];
        assert_eq!((c.kind, c.ty.as_str(), c.size.as_str(), c.item.as_str()), ("cable", "NM 12/2 w/G", "#12", "NM-B cable"));
        assert!((p.length_ft - 25.0).abs() < 1e-9);
        assert!((c.length_ft - 28.0).abs() < 1e-9, "25' of run plus 1.5' makeup at each end (300.14's 6\" and a 12\" allowance): {}", c.length_ft);
        assert_eq!(c.extra.iter().find(|x| x.0 == "conductors").map(|x| x.1.as_str()), Some("3"));
        // Staples within 12" of each box, at most 4-1/2' apart.
        let st: Vec<f64> = p
            .atoms
            .iter()
            .filter(|a| a.kind == "strap")
            .filter_map(|a| a.extra.iter().find(|x| x.0 == "station_ft"))
            .map(|x| x.1.parse().unwrap())
            .collect();
        assert_eq!(st.first().copied(), Some(1.0));
        assert_eq!(st.last().copied(), Some(24.0));
        assert!(st.windows(2).all(|w| w[1] - w[0] <= 4.5 + 1e-9));
        // NM into a nonmetallic box: no connector, the cable itself ends at both boxes.
        assert_eq!(p.ends, [Some(0), Some(0)]);
        // MC: a connector at each end.
        let (k, mc) = r.cable_named("MC CABLE").unwrap();
        let p = cable_pieces(&path, 12.0, k, mc, "3#10 + 1#10G", r);
        assert_eq!(p.atoms[0].ty, "MC 10/3 w/G");
        assert_eq!(p.atoms.iter().filter(|a| a.kind == "connector").count(), 2);
    }

    #[test]
    fn wires_take_their_phases_and_colours() {
        let r = rules();
        let w = wires(&line(30.0), 12.0, "2#12 + 1#12G", &[3], "120/208", r);
        let colors: Vec<&str> = w.iter().map(|a| a.extra.iter().find(|x| x.0 == "color").map_or("", |x| x.1.as_str())).collect();
        assert_eq!(colors, vec!["red", "white", "green"], "circuit 3 is phase B");
        assert!(w.iter().all(|a| (a.length_ft - 33.0).abs() < 1e-9), "30' and 1.5' at each end");
        let w = wires(&line(10.0), 12.0, "3#10 + 1#10G", &[1, 3, 5], "277/480", r);
        let colors: Vec<&str> = w.iter().map(|a| a.extra.iter().find(|x| x.0 == "color").map_or("", |x| x.1.as_str())).collect();
        assert_eq!(colors, vec!["brown", "orange", "yellow", "green"]);
        assert_eq!(phase_of(1), "A");
        assert_eq!(phase_of(4), "B");
        assert_eq!(phase_of(6), "C");
        assert_eq!(phase_of(7), "A");
    }

    #[test]
    fn a_single_phase_panels_circuits_alternate_a_and_b() {
        // Q6343: a 1-phase panel has no phase C.
        let on1: Vec<&str> = (1..=12).map(|n| phase_on(n, 1)).collect();
        assert_eq!(on1, vec!["A", "A", "B", "B", "A", "A", "B", "B", "A", "A", "B", "B"]);
        let on3: Vec<&str> = (1..=7).map(|n| phase_on(n, 3)).collect();
        assert_eq!(on3, vec!["A", "A", "B", "B", "C", "C", "A"]);
        for (text, want) in [
            ("120/208V, 1PH, 3W", Some(1)),
            ("120/208 V 1 PH 3 W", Some(1)),
            ("120/240V 1Ø 3W", Some(1)),
            ("120/240V", Some(1)),
            ("SINGLE PHASE 120/208", Some(1)),
            ("1-PHASE", Some(1)),
            ("208Y/120V, 3PH, 4W", Some(3)),
            ("240/120V 3PH 4W", Some(3)),
            ("480Y/277", Some(3)),
            ("120/208", Some(3)),
            ("SURFACE", None),
            ("", None),
        ] {
            assert_eq!(phases_in(text), want, "{text}");
        }
        // The wires of circuits 5 and 11 on a single-phase panel: phase A and B, never C.
        let r = rules();
        let path = line(10.0);
        let opts = WireOpts { kind: None, makeup_ft: [0.0, 0.0], makeup_source: "", phases: 1 };
        let w = wires_with(&path, 12.0, "4#12 + 1#12G", &[5, 7], "120/208", r, &opts);
        let roles: Vec<String> = w.iter().map(|a| a.extra.iter().find(|x| x.0 == "conductor").map_or(String::new(), |x| x.1.clone())).collect();
        assert_eq!(roles, vec!["phase A", "phase B", "neutral", "neutral", "ground"]);
        let src = w.first().and_then(|a| a.extra.iter().find(|x| x.0 == "conductor")).map(|x| x.2.clone()).unwrap_or_default();
        assert!(src.contains("single-phase"), "{src}");
    }

    #[test]
    fn the_rules_name_their_sources() {
        let r = rules();
        assert!(r.raceways.len() >= 4 && r.cables.len() >= 4);
        for (k, b) in &r.boxes {
            assert!(!b.source.is_empty() && !b.item.is_empty(), "box {k}");
        }
        assert_eq!(r.boxes.get("sq4-2.125").map(|b| b.cubic_in), Some(30.3));
        let (b, ring) = r.box_for("receptacle", false).unwrap();
        assert_eq!((b.item.as_str(), ring), ("Box, 4\" square", true));
        let (b, _) = r.box_for("receptacle", true).unwrap();
        assert!(b.item.contains("nonmetallic"));
        // The box follows the wiring method: a 4" square with a round ring at a luminaire on
        // raceway, an octagon on cable; equipment is fed in its own compartment.
        assert_eq!(r.box_for("luminaire", false).map(|b| (b.0.item.as_str(), b.1)), Some(("Box, 4\" square", true)));
        assert_eq!(r.box_choice("luminaire").map(|c| c.ring_size.as_str()), Some("4\" round"));
        assert_eq!(r.box_for("luminaire", true).map(|b| b.0.item.as_str()), Some("Box, 4\" octagon"));
        assert!(r.box_for("equipment connection", false).is_none() && r.box_choice("equipment connection").is_some_and(|c| !c.source.is_empty()));
        assert!(r.box_for("junction box", false).is_some() && r.box_choice("disconnect").is_none());
        assert!(r.box_for("plumbing fixture", false).is_none());
        // Q6243: a box takes the raceway its knockouts do; a larger one goes in a larger box.
        let sq = r.boxes.get("sq4-2.125").unwrap();
        assert!(r.box_for_raceway(sq, 1.0).is_none());
        assert_eq!(r.box_for_raceway(sq, 1.25).map(|b| b.size.as_str()), Some("4-11/16\" square"));
        assert!(r.box_for_raceway(sq, 2.0).is_none(), "no box of the table takes 2\"");
        let oct = r.boxes.get("oct4-2.125").unwrap();
        assert_eq!(r.box_for_raceway(oct, 1.0).map(|b| b.size.as_str()), Some("4\" square"));
        assert!(r.box_for_raceway(r.boxes.get("nm1-18").unwrap(), 1.0).is_none(), "a cable box takes its cable by clamp");
        assert!(has_word("3/4\" EMT", "EMT") && !has_word("EMC", "MC") && has_word("MC CABLE", "MC"));
    }

    #[test]
    fn devices_a_keynote_says_to_gang_share_one_box_however_far_apart() {
        use super::build::{GangSpot, gang_groups, keyed_groups};
        use cadaddy_geom::Vec2;
        let n = Vec2::new(0.0, 1.0);
        let spot = |family: &str, x: f64, z: f64| GangSpot { level: "L1".into(), family: family.into(), normal: n, at: Vec2::new(x, 10.0), z };
        let spots = vec![
            // Two switches 30" apart, one 10" higher: too far to gang by distance.
            spot("switch", 60.0, 48.0),
            spot("switch", 90.0, 58.0),
            // A receptacle the same note points at: power, so it may join them.
            spot("receptacle", 75.0, 18.0),
            // A data outlet the note points at too: low voltage never shares a power box.
            spot("low voltage", 80.0, 18.0),
            // Another room's pair under another key; a lone keyed switch.
            spot("switch", 400.0, 48.0),
            spot("switch", 440.0, 48.0),
            spot("switch", 700.0, 48.0),
        ];
        let keys: Vec<String> = ["k1", "k1", "k1", "k1", "k2", "k2", "k3"].iter().map(|k| (*k).to_string()).collect();
        let by_distance = gang_groups(&spots, 24.0, 6.0, 6.0, 4, &|_, _| true);
        assert!(by_distance.is_empty(), "{by_distance:?}");
        let rules = rules();
        let mut g = keyed_groups(&spots, &keys, by_distance.clone(), &rules.gang.power_families, 4, &|_, _| true);
        for (x, _) in g.iter_mut() {
            x.sort_unstable();
        }
        g.sort();
        assert_eq!(g, vec![(vec![0, 1, 2], Some("k1".to_string())), (vec![4, 5], Some("k2".to_string()))], "{g:?}");
        // No keys: the distance's groups as they were; most 2 a box: cut along the wall.
        let none = vec![String::new(); spots.len()];
        assert!(keyed_groups(&spots, &none, by_distance.clone(), &rules.gang.power_families, 4, &|_, _| true).is_empty());
        let two = keyed_groups(&spots, &keys, by_distance, &rules.gang.power_families, 2, &|_, _| true);
        assert!(two.iter().all(|(x, _)| x.len() == 2), "{two:?}");
        assert_eq!(rules.gang.power_families, ["switch", "receptacle"]);
    }

    #[test]
    fn a_gang_keynote_in_every_room_gangs_each_rooms_devices_never_across_a_wall() {
        use super::build::{GangSpot, gang_groups, keyed_groups};
        use cadaddy_geom::Vec2;
        let n = Vec2::new(0.0, 1.0);
        let spot = |x: f64| GangSpot { level: "L1".into(), family: "receptacle".into(), normal: n, at: Vec2::new(x, 10.0), z: 18.0 };
        // Three rooms 10 ft wide, two receptacles 30" apart in each, all under one key; and a
        // pair 12" apart either side of a wall.
        let spots = vec![spot(30.0), spot(60.0), spot(150.0), spot(180.0), spot(270.0), spot(300.0), spot(354.0), spot(366.0)];
        let room = |i: usize| spots.get(i).map_or(-1, |s| (s.at.x / 120.0).floor() as i64);
        let one_room = |i: usize, j: usize| room(i) == room(j);
        let keys: Vec<String> = (0..6).map(|_| "k".to_string()).chain([String::new(), String::new()]).collect();
        let by_distance = gang_groups(&spots, 24.0, 6.0, 6.0, 4, &one_room);
        assert!(by_distance.is_empty(), "the pair 12 in apart stands either side of a wall: {by_distance:?}");
        let mut free = gang_groups(&spots, 24.0, 6.0, 6.0, 4, &|_, _| true);
        free.iter_mut().for_each(|g| g.sort_unstable());
        assert_eq!(free, vec![vec![6, 7]], "with no wall between them they gang");
        let rules = rules();
        let mut g: Vec<Vec<usize>> = keyed_groups(&spots, &keys, by_distance, &rules.gang.power_families, 4, &one_room)
            .into_iter()
            .map(|mut x| {
                x.0.sort_unstable();
                x.0
            })
            .collect();
        g.sort();
        assert_eq!(g, vec![vec![0, 1], vec![2, 3], vec![4, 5]], "each room's own pair: {g:?}");
        assert!(rules.gang.placed_gap_in > 0.0 && rules.gang.placed_height_in > 0.0 && rules.gang.room_probe_in > 0.0);
        assert!(rules.gang.placed_source.contains("by hand"));
    }

    #[test]
    fn devices_side_by_side_on_one_face_gang_and_others_do_not() {
        use super::build::{GangSpot, gang_groups};
        use cadaddy_geom::Vec2;
        let n = Vec2::new(0.0, 1.0);
        let spot = |family: &str, x: f64, y: f64, z: f64, normal: Vec2| GangSpot {
            level: "L1".into(),
            family: family.into(),
            normal,
            at: Vec2::new(x, y),
            z,
        };
        let spots = vec![
            // Three switches 18" apart at one height: one group.
            spot("switch", 60.0, 10.0, 48.0, n),
            spot("switch", 78.0, 10.0, 48.0, n),
            spot("switch", 96.0, 10.0, 48.0, n),
            // A receptacle under them: another height, another family.
            spot("receptacle", 60.0, 10.0, 18.0, n),
            // Two receptacles back to back (opposite faces): no gang.
            spot("receptacle", 200.0, 10.0, 18.0, n),
            spot("receptacle", 200.0, 4.0, 18.0, Vec2::new(0.0, -1.0)),
            // A receptacle 3 ft from the next: no gang.
            spot("receptacle", 300.0, 10.0, 18.0, n),
            spot("receptacle", 336.0, 10.0, 18.0, n),
            // A data outlet beside a receptacle: low voltage never shares a power box.
            spot("low voltage", 318.0, 10.0, 18.0, n),
            // Hostile: not a number.
            spot("switch", f64::NAN, 10.0, 48.0, n),
        ];
        let sorted = |g: Vec<Vec<usize>>| -> Vec<Vec<usize>> {
            g.into_iter()
                .map(|mut x| {
                    x.sort_unstable();
                    x
                })
                .collect()
        };
        let g = sorted(gang_groups(&spots, 24.0, 6.0, 6.0, 4, &|_, _| true));
        assert_eq!(g, vec![vec![0, 1, 2]], "{g:?}");
        // Most 2 a box: the row of three is a 2 gang (in order along the wall) and a lone one.
        let two = gang_groups(&spots, 24.0, 6.0, 6.0, 2, &|_, _| true);
        assert_eq!(two.len(), 1, "{two:?}");
        assert!(two.first().is_some_and(|g| g.len() == 2 && g.contains(&1)), "two neighbours, the middle one in: {two:?}");
        assert!(gang_groups(&spots, 24.0, 6.0, 6.0, 1, &|_, _| true).is_empty());
        assert!(gang_groups(&spots, f64::NAN, 6.0, 6.0, 4, &|_, _| true).is_empty());
        // The rules: 2 gangs in a 4" square, 3 in a gang box, none past 4.
        let r = rules();
        assert_eq!(r.gang_box(2, false).map(|b| b.item.as_str()), Some("Box, 4\" square"));
        assert_eq!(r.gang_box(3, false).map(|b| b.item.as_str()), Some("Device box, 3 gang"));
        assert_eq!(r.gang_box(2, true).map(|b| b.size.as_str()), Some("2 gang"));
        assert!(r.gang_box(5, false).is_none() && r.gang_box(0, false).is_none());
        assert_eq!(r.gang_family("data outlet"), Some("low voltage"));
        // Too full: two gangs move up to a 4-11/16" square, never into a 3 gang box; three
        // gangs into a deeper 3 gang box.
        let (two, three) = (r.gang_box(2, false).unwrap(), r.gang_box(3, false).unwrap());
        assert_eq!(r.bigger_box(two, 35.0, 2).map(|b| b.item.as_str()), Some("Box, 4-11/16\" square"));
        assert_eq!(r.bigger_box(three, 45.0, 3).map(|b| (b.item.as_str(), b.holds())), Some(("Device box, 3 gang", 3)));
        assert!(r.bigger_box(three, 45.0, 3).is_some_and(|b| b.cubic_in >= 45.0));
        // More than the deepest holds: the deepest, for review.
        assert_eq!(r.bigger_box(three, 500.0, 3).map(|b| b.cubic_in), Some(54.0));
        assert!(r.gang_family("luminaire").is_none());
    }

    #[test]
    fn every_total_splits_by_what_it_is_by_the_documents() {
        let k = |made: &str| Key { kind: "conduit".into(), size: "3/4\"".into(), level: "L1".into(), made: made.into(), ..Key::default() };
        let mut ix = Index::default();
        ix.add(k(""), &Measure::length(10.0, false));
        ix.add(k("inferred"), &Measure::length(4.0, false));
        ix.add(k("inferred"), &Measure::length(6.0, false));
        ix.add(k("derived"), &Measure::length(2.0, false));
        let (all, by) = ix.query(&Filter::default(), Some("made"));
        assert_eq!((all.count, all.length_ft), (4, 22.0));
        let g = |m: &str| by.get(m).map(|t| (t.count, t.length_ft));
        assert_eq!((g("drawn"), g("derived"), g("inferred")), (Some((1, 10.0)), Some((1, 2.0)), Some((2, 10.0))));
        let only = Filter { made: Some("inferred".into()), ..Filter::default() };
        assert_eq!(ix.query(&only, None).0.length_ft, 10.0);
        let drawn = Filter { made: Some("drawn".into()), ..Filter::default() };
        assert_eq!(ix.query(&drawn, None).0.count, 1, "an index row with no provenance is drawn");
        // Kept and read back with the index.
        let back = Index::from_bytes(&ix.to_bytes()).unwrap_or_else(|| panic!("read back"));
        assert_eq!(back.query(&only, None).0.count, 2);
    }

    #[test]
    fn the_index_adds_removes_and_filters() {
        let k = |kind: &str, size: &str, level: &str| Key {
            kind: kind.into(),
            size: size.into(),
            ty: "EMT".into(),
            level: level.into(),
            ..Key::default()
        };
        let mut ix = Index::default();
        for _ in 0..3 {
            ix.add(k("conduit", "1\"", "L1"), &Measure::length(10.0, false));
        }
        ix.add(k("conduit", "1\"", "L1"), &Measure::length(7.0, true));
        ix.add(k("conduit", "3/4\"", "L2"), &Measure::length(5.0, false));
        let f = Filter { kind: Some("stick".into()), size: Some("1".into()), ..Filter::default() };
        let (t, _) = ix.query(&f, None);
        assert_eq!((t.count, t.length_ft, t.estimated), (4, 37.0, 1));
        let (_, g) = ix.query(&Filter { kind: Some("conduit".into()), ..Filter::default() }, Some("level"));
        assert_eq!(g.get("L2").map(|t| t.count), Some(1));
        ix.remove(&k("conduit", "3/4\"", "L2"), &Measure::length(5.0, false));
        assert!(!ix.rows.contains_key(&k("conduit", "3/4\"", "L2")));
        let back = Index::from_bytes(&ix.to_bytes()).unwrap();
        assert_eq!(back, ix);
        assert!(Index::from_bytes(b"{not json").is_none());
    }

    thread_local! {
        /// Stored indexes an edit's update read whole ([`live_or_stored`]) on this thread.
        pub(super) static INDEX_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Q6567: erasing built devices one at a time updates the stored index from the one the last
    /// update stored, not by reading the stored index again for every edit (tens of thousands of
    /// rows on a whole building). It still agrees with a recount after every edit, and after an
    /// undo the next edit starts from the index the restored drawing holds.
    #[test]
    fn erases_of_built_devices_update_the_index_without_reading_it_each_time() {
        let mut s = Session::new();
        let mut handles = Vec::new();
        {
            let d = s.doc_mut().unwrap();
            for i in 0..8 {
                let mut common = cadaddy_doc::Common { layer: "3D-Devices".into(), ..Default::default() };
                let x = vec![
                    cadaddy_doc::RawTag { code: 1001, value: super::super::wallgen::APP.into() },
                    cadaddy_doc::RawTag { code: 1000, value: "device".into() },
                    cadaddy_doc::RawTag { code: 1000, value: format!("Level {}", i % 2 + 1) },
                    cadaddy_doc::RawTag { code: 1000, value: "0".into() },
                ];
                let mut ps = props::Props::default();
                ps.set("kind", Prop::new(if i % 3 == 0 { "switch" } else { "receptacle" }, Source::computed()));
                common.xdata = props::write(&x, &ps).into();
                let p = Vec3::new(f64::from(i) * 24.0, 0.0, 0.0);
                handles
                    .push(d.add(&cadaddy_doc::Space::Model, common, cadaddy_doc::EntityKind::Point(cadaddy_doc::Point { p, angle: 0.0 })).unwrap());
            }
            let ix = Index::of(d);
            assert_eq!(ix.rows.values().map(|t| t.count).sum::<u64>(), 8);
            store(d, &ix);
        }
        let agrees = |s: &Session| {
            let d = s.doc().unwrap();
            assert_eq!(stored(d).unwrap(), Index::of(d));
        };
        INDEX_READS.with(|n| n.set(0));
        for h in handles.iter().take(5) {
            s.execute("erase", &json!({"handles": [h.hex()]})).unwrap();
            agrees(&s);
        }
        let reads = INDEX_READS.with(std::cell::Cell::get);
        assert!(reads <= 1, "five erases read the stored index {reads} times");
        s.execute("undo", &json!({})).unwrap();
        agrees(&s);
        s.execute("erase", &json!({"handles": [handles[5].hex()]})).unwrap();
        agrees(&s);
        assert_eq!(stored(s.doc().unwrap()).unwrap().rows.values().map(|t| t.count).sum::<u64>(), 3);
    }

    #[test]
    fn hostile_paths_never_panic() {
        let r = rules();
        let (name, emt) = r.raceway_named("EMT").unwrap();
        for path in [
            vec![],
            vec![Vec3::ZERO],
            vec![Vec3::new(f64::NAN, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            vec![Vec3::ZERO, Vec3::ZERO],
            vec![Vec3::ZERO, Vec3::new(1e9, 0.0, 0.0)],
        ] {
            let _ = raceway_pieces(&path, 12.0, 1.0, name, emt, true, r);
            let _ = raceway_pieces(&path, f64::NAN, f64::NAN, name, emt, true, r);
            let (k, nm) = r.cable_named("NM").unwrap();
            let _ = cable_pieces(&path, 0.0, k, nm, "##", r);
            let _ = wires(&path, 12.0, "99#12", &[], "", r);
        }
        assert!(support_stations(f64::INFINITY, 3.0, 10.0).is_empty());
        assert!(support_stations(10.0, 3.0, 0.0).is_empty());
    }
}
