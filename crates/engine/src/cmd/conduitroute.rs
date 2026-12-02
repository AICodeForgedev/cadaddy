//! Conduit routing (Q6152): each branch circuit's raceway or cable routed through the building
//! the model holds, checked against the code, and taken off from its pieces.
//!
//! `model.build` routes after the devices are built and before their pieces are cut
//! ([`super::mepatoms`]), on each level's own plan:
//!
//! - **Wiring method first** ([`Methods`]): the specification's wiring-methods table (26 05 19,
//!   read by the job into the drawing as [`METHODS_FILE`]) by area and use (a guest room's, a
//!   concealed common area's, an exposed room's), else the project's wiring-method rule, else the
//!   company default (EMT); the minimum raceway size and the circuits a homerun may share from the
//!   specification when it says. Conductor sizes by homerun length come from the legend's table
//!   (`0-60' = #12 AWG`) when the drawing prints one, else from the voltage drop.
//! - **Route**: a circuit's devices are joined device to device (a rectilinear spanning tree, never
//!   diagonal); each joint runs from its box up into the ceiling space (or along the wall between
//!   two boxes of one wall), across square, and down into the next box. The homerun leaves the
//!   device nearest the panel, takes the corridor (its centre lane) when the panel is far, and lands
//!   in the panel's allowed top entry window, each raceway at its own slot. Drawn conduit is never
//!   touched; only the circuits' routes are made here.
//! - **Collisions**: every horizontal piece is kept clear of the ducts, pipes, terminals, equipment,
//!   structure and other trades' conduit by the clearance (rules data), trying the level's tiers
//!   above the ceiling and other square shapes; what can't be avoided is a `clash` review item with
//!   both objects, the spot, the clearance needed and a fix. Rated walls crossed are listed as
//!   penetrations with their firestop.
//! - **Checks**: conduit fill (NEC Ch. 9, 40%), the 310.15(C)(1) adjustment for more than three
//!   current-carrying conductors, voltage drop (upsizing per the legend's table or 3%), and box fill
//!   (314.16) at every device box.
//!
//! The report is stored as [`REPORT_FILE`] among the drawing's embedded files: `conduit.route`
//! shows it, `conduit.takeoff` takes the routed model off (conduit, fittings, boxes, rings, straps,
//! wire, cable and firestop by level, area and circuit) and prices it.

use cadaddy_mepfix::key;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use cadaddy_doc::props::{self, Prop};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::tags::ElementTag;
use cadaddy_walk3d::{BuildingSpec, MepKind, MepRun, MepSystem};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

/// The system routed branch circuits go into the spec as.
pub(crate) const BRANCH_SYSTEM: &str = "E-BRANCH";
/// What a routed run says of its height.
pub(crate) const ROUTED: &str = "routed";
/// The routing's report among the drawing's embedded files.
pub(crate) const REPORT_FILE: &str = "route/report.json";
/// Each routed leg's path as a cable runs it where that is not the raceway's (through the studs
/// of the room's walls): what a cable alternative is measured on.
pub(crate) const CABLE_FILE: &str = "route/cable.json";
/// The conductors the last routing brought into each box (its report's `box_fill.pending`, before
/// the box fill check put its findings there): cutting the pieces again sizes the boxes by it.
pub(crate) const BOX_PENDING_FILE: &str = "route/box-pending.json";
/// The specification's wiring methods as the job read them (the router's input).
pub(crate) const METHODS_FILE: &str = "route/methods.json";
const RULES: &str = include_str!("conduitroute.json");
/// What marks a homerun's own tag (the circuits it carries): `circuit:<level>:home:<panel>:<n>`.
const HOME_PART: &str = ":home:";
/// Why a circuit none of whose devices is in the model is not routed (Q6489).
pub(crate) const NO_DEVICE_REASON: &str = "circuit not routed: no device of this circuit is in the model";
/// The field a circuit tag not routed for want of a built device carries (Q6489), and its issue.
pub(crate) const NOT_ROUTED: &str = "not_routed";
const NO_DEVICE_ISSUE: &str = "no_device_built";
/// A circuit tag's design conductors where the routing upsized them for voltage drop, and why
/// (Q6216: the correction keeps the design value beside the installed one).
pub(crate) const DESIGN_CONDUCTORS: &str = "design:conductors";
pub(crate) const CORRECTION_CONDUCTORS: &str = "correction:conductors";
/// A homerun upsized alone (the trade's first step for the voltage drop): its design size kept.
pub(crate) const DESIGN_HOMERUN: &str = "design:homerun_conductors";
pub(crate) const CORRECTION_HOMERUN: &str = "correction:homerun_conductors";
/// The field of a circuit tag the routing inferred for devices no document circuits (Q6216): its basis.
pub(crate) const INFERRED_CIRCUIT: &str = "inferred_circuit";
/// What an in-wall joint's run says it is (it follows its wall, not the plan's axes).
pub(crate) const IN_WALL: &str = "in the wall";
/// The obstacle category of a gear's working space (NEC 110.26(A)).
const WORKING_SPACE: &str = "working space";

/// Most circuits, devices, obstacles, runs and items one routing handles (hostile models).
const MAX_CIRCUITS: usize = 20_000;
const MAX_DEVICES: usize = 100_000;
const MAX_OBSTACLES: usize = 400_000;
const MAX_RUNS: usize = 100_000;
const MAX_ITEMS: usize = 20_000;
/// Most bored holes listed.
const MAX_BORED: usize = 400_000;
const MAX_TEXTS: usize = 400_000;
/// A device this close (feet) to a point of its circuit's earlier route belongs to it.
const NEAR_RUN_FT: f64 = 3.0;
/// A typical room's own panel this close (feet) at most.
const ROOM_PANEL_FT: f64 = 60.0;
/// Where across a corridor its branch homerun lane runs (a fraction of its width).
const LANE_AT: f64 = 0.25;
/// Bucket size of the obstacle grid, feet.
const CELL_FT: f64 = 8.0;
/// Most devices one switch or sensor names as what it controls.
const MAX_CONTROLS: usize = 256;

// ─── Rules ───────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct RouteRules {
    pub route: RouteGeom,
    pub clearance_in: BTreeMap<String, Value>,
    pub grouping: Grouping,
    pub fill: Fill,
    pub derate: Derate,
    pub box_fill: BoxFill,
    pub terminals: Terminals,
    pub vdrop: VDrop,
    pub methods: MethodRules,
    pub firestop: Firestop,
    pub framing: FramingRules,
    pub entry: Entry,
    pub gear: GearRules,
    pub cable: CableRoute,
    pub switch_legs: SwitchLegs,
    pub site: site::SiteRules,
}

/// How a cable (NM, MC, AC) runs between the boxes of a room's walls (Q6200 branchruns).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct CableRoute {
    pub above_box_in: f64,
    pub in_wall_max_ft: f64,
    /// A circuit fed from below: its cable across in the floor framing this far under the floor.
    pub below_floor_in: f64,
    pub source: String,
}

/// A switch or sensor on the circuit of what it controls.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SwitchLegs {
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct GearRules {
    pub kinds: Vec<String>,
    pub working_depth_ft: f64,
    pub working_height_ft: f64,
    pub dedicated_above_ft: f64,
    pub window_margin_in: f64,
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct RouteGeom {
    pub above_ceiling_in: f64,
    pub tier_step_in: f64,
    pub structure_depth_in: f64,
    pub default_ceiling_ft: f64,
    pub corridor_min_ft: f64,
    pub in_wall_max_ft: f64,
    pub in_wall_above_box_in: f64,
    /// Where a box's raceway leaves its side when every way over it is blocked (a unit over its
    /// receptacle): this far under the box's top.
    pub box_side_under_top_in: f64,
    /// How far along its wall such a side run may go to rise clear (feet).
    pub box_side_reach_ft: f64,
    pub drop_reach_ft: f64,
    pub drop_step_in: f64,
    /// A wall device's drop runs in the middle of the wall behind it (Q6867): a wall up to this
    /// far (inches) behind its body is its wall; where that comes from.
    pub wall_drop_reach_in: f64,
    pub wall_drop_source: String,
    pub bend_penalty_ft: f64,
    pub max_detour_ft: f64,
    /// Raceways that cross (Q6552): the later one over the other a tier up (or round it), the
    /// conduit clearance kept; within `box_meet_in` of a route's end box they are the box's own
    /// entries, not a crossing. Where that comes from.
    pub box_meet_in: f64,
    pub crossing_source: String,
    /// A roof level's raceway (it has no ceiling, Q6489): on supports this high over the deck,
    /// its tiers up to `roof_band_in`, inches; where that comes from.
    pub roof_support_in: f64,
    pub roof_band_in: f64,
    pub roof_source: String,
    /// A circuit chained box to box past what its conductor reaches (Q6340): its boxes branch
    /// instead, the homerun's box taking up to `branch_root_joints` raceways besides the
    /// homerun and every other box up to `branch_box_joints` (in and out), each next box joined
    /// where it adds the least `branch_weight` × its way back to the homerun plus the joint.
    pub branch_root_joints: usize,
    pub branch_box_joints: usize,
    pub branch_weight: f64,
    pub branch_source: String,
    /// A floor box on a slab on grade: its buried feed comes up this high in the wall it reaches
    /// (inches over the floor); the words that make a device a floor box; where that comes from.
    pub on_grade_stub_up_in: f64,
    pub floor_box_words: Vec<String>,
    pub on_grade_source: String,
    pub source: String,
}

impl RouteGeom {
    /// The branching tree's joints (at the homerun's box, at each other box) and its weight.
    pub(crate) fn branching(&self) -> (usize, usize, f64) {
        let root = if self.branch_root_joints == 0 { 2 } else { self.branch_root_joints.min(8) };
        let other = if self.branch_box_joints == 0 { 3 } else { self.branch_box_joints.clamp(2, 8) };
        let w = if self.branch_weight.is_finite() && (0.0..=1.0).contains(&self.branch_weight) { self.branch_weight } else { 0.5 };
        (root, other, w)
    }

    /// Where raceways meet at a box rather than cross (Q6552), sheet units round the box's point.
    pub(crate) fn box_meet(&self, upf: f64) -> f64 {
        let v = if self.box_meet_in.is_finite() && self.box_meet_in >= 0.0 { self.box_meet_in.min(24.0) } else { 4.0 };
        v / 12.0 * upf
    }

    /// A roof level's raceway band over its deck, feet: (lowest, highest) (Q6489).
    pub(crate) fn roof_band_ft(&self) -> (f64, f64) {
        let low = if self.roof_support_in.is_finite() && self.roof_support_in > 0.0 { self.roof_support_in } else { 4.0 } / 12.0;
        let high = if self.roof_band_in.is_finite() { self.roof_band_in / 12.0 } else { low };
        (low, high.max(low))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Grouping {
    pub max_circuits: usize,
    pub reach_ft: f64,
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Fill {
    pub one_pct: f64,
    pub two_pct: f64,
    pub over_two_pct: f64,
    pub source: String,
    pub area_sq_in: BTreeMap<String, Vec<[f64; 2]>>,
    pub wire_sq_in: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Derate {
    pub source: String,
    pub factors: Vec<[f64; 3]>,
    pub amp_75c: BTreeMap<String, f64>,
    pub amp_90c: BTreeMap<String, f64>,
    pub small_conductor_max_a: BTreeMap<String, f64>,
    pub small_conductor_source: String,
    /// NEC 240.6(A) standard breaker ratings, amps (240.4(B): the next one over a conductor's
    /// allowed current may protect it).
    pub standard_ratings: Vec<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BoxFill {
    pub source: String,
    pub cu_in: BTreeMap<String, f64>,
    pub yoke: f64,
    pub grounds: f64,
    pub bigger: Vec<(String, String, f64)>,
    /// Where the next box (and past the largest, the extension ring) comes from.
    pub bigger_source: String,
    /// Past the largest box and ring, and for conductors #4 and larger (Q6557).
    pub pull: PullBoxes,
}

/// The boxes past the device boxes' ladder (Q6557): NEC 314.28's lengths for conductors #4 and
/// larger, and the stock pull and junction boxes the field sets.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct PullBoxes {
    pub source: String,
    /// The smallest conductor 314.28 sizes the box for (`4`).
    pub from_size: String,
    /// A straight pull's length per inch of the largest raceway's trade size.
    pub straight: f64,
    /// An angle or U pull's length per inch of the largest raceway (plus the others).
    pub angle: f64,
    /// Stock boxes, smallest first: (name, inside length in, volume cu in).
    pub boxes: Vec<(String, f64, f64)>,
    /// Where their volumes come from.
    pub boxes_source: String,
    /// A device's box overfilled past the ladder: what the field does (the device kept in its own
    /// box, fed from a junction box where the raceways meet).
    pub device_source: String,
}

/// What a device's terminals take (Q6243): the largest conductor, and the pigtail a larger
/// circuit conductor is spliced to in the device's box.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Terminals {
    pub max_size: String,
    pub pigtail_in: f64,
    pub connector: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct VDrop {
    pub max_pct: f64,
    pub k_copper: f64,
    pub load_pct: f64,
    pub breaker_a: f64,
    pub voltage: f64,
    /// A multi-pole circuit's line-to-line voltage when its panel's is not read.
    pub voltage_ll: f64,
    pub voltage_source: String,
    pub cmil: BTreeMap<String, f64>,
    /// The sizes the voltage-drop calculation chooses among, smallest first.
    pub sizes: Vec<String>,
    /// Every standard conductor size, smallest first (AWG then kcmil): ranks any size a document
    /// gives (a wire-length table's column, a circuit's conductor), Q6456.
    pub size_order: Vec<String>,
    pub size_order_source: String,
    pub source: String,
    /// How the load is placed along the circuit (each device's share at its own distance).
    pub moment_source: String,
    /// Upsize the homerun before the legs when that alone holds the drop (Q6234).
    pub homerun_first: bool,
    /// Most sizes a homerun goes over its circuit's legs.
    pub homerun_steps: usize,
    pub homerun_first_source: String,
}

impl VDrop {
    /// The order conductor sizes are ranked by, smallest first: the rules' full order, else
    /// (older rule data) the voltage-drop sizes.
    pub fn order(&self) -> &[String] {
        if self.size_order.is_empty() { &self.sizes } else { &self.size_order }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MethodRules {
    pub raceway: String,
    pub mc: String,
    pub ac: String,
    pub nm: String,
    pub se: String,
    pub uf: String,
    pub pvc: String,
    pub prefer: Vec<String>,
    pub branch_words: Vec<String>,
    pub feeder_words: Vec<String>,
    pub unit_words: Vec<String>,
    pub concealed_words: Vec<String>,
    pub exposed_words: Vec<String>,
    pub below_words: Vec<String>,
    /// What the code permits below grade (buried in the earth or under the slab, Q6544).
    pub below: BelowRules,
    pub exposed_rooms: Vec<String>,
    pub minimum_size_in: f64,
    pub minimum_source: String,
    pub source: String,
    /// Limited-energy cable (fire alarm, Class 2/3, communications): outside the power
    /// wiring-methods table, judged by the spaces its listing allows (Q6535).
    pub limited: LimitedRules,
}

/// The wiring methods the code permits below grade (direct buried, under or in the slab), for a
/// run the documents' wiring-methods table gives no below-grade row (Q6544).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BelowRules {
    pub raceways: Vec<String>,
    pub cables: Vec<String>,
    /// The project rules' wiring-method key for below-grade work.
    pub rule_key: String,
    pub source: String,
    /// What `in raceway` means in a below-grade row.
    pub spec_raceway: String,
    /// A stub-up's most rise above the floor (inches): the stub out of the slab into the gear is
    /// the below-grade run's end, not the room's wiring.
    pub stub_in: f64,
    pub stub_source: String,
}

/// The limited-energy cable types and the spaces each is listed for (`plenum`, `riser`,
/// `general`): a higher listing serves in place of a lower one.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LimitedRules {
    pub types: BTreeMap<String, Vec<String>>,
    pub source: String,
    /// Limited-energy circuits in a raceway: the code's basis.
    pub raceway_source: String,
}

impl MethodRules {
    /// The method name (`EMT`, `MC`) for a spec table's method key (`raceway`, `mc`).
    pub(crate) fn name_of(&self, key: &str) -> Option<&str> {
        let v = match key {
            "raceway" => &self.raceway,
            "mc" => &self.mc,
            "ac" => &self.ac,
            "nm" => &self.nm,
            "se" => &self.se,
            "uf" => &self.uf,
            "pvc" => &self.pvc,
            _ => return None,
        };
        Some(v.as_str()).filter(|v| !v.is_empty())
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Firestop {
    pub item: String,
    pub floor_unrated: String,
    pub source: String,
}

/// The framing's rules: where a raceway may bore an I-joist's web, and a truss's chords.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct FramingRules {
    pub flange_in: f64,
    pub edge_in: f64,
    pub hole_over_in: f64,
    /// `[hole diameter in, least distance from the joist's end ft]`, smallest hole first; a hole
    /// larger than the last row is not bored.
    pub min_end_ft: Vec<[f64; 2]>,
    pub apart_x: f64,
    pub hole_penalty_ft: f64,
    pub truss_chord_in: f64,
    pub bored_item: String,
    pub truss_item: String,
    /// The bored hole through a rim board and through a sawn joist (Q6622).
    pub rim_bored_item: String,
    pub sawn_bored_item: String,
    pub source: String,
}

impl FramingRules {
    /// The takeoff item of a hole of `dia_in` through a member of `kind` (0: a pass through a
    /// truss's web).
    pub(crate) fn item(&self, kind: FrameKind, dia_in: f64) -> String {
        match kind {
            _ if dia_in <= 0.0 => self.truss_item.clone(),
            FrameKind::Rim if !self.rim_bored_item.is_empty() => self.rim_bored_item.clone(),
            FrameKind::SawnJoist if !self.sawn_bored_item.is_empty() => self.sawn_bored_item.clone(),
            _ => self.bored_item.clone(),
        }
    }
    /// The least distance from a joist's end a hole of `dia_in` is bored at (ft); none: too big.
    pub(crate) fn min_end(&self, dia_in: f64) -> Option<f64> {
        self.min_end_ft.iter().find(|r| dia_in <= r[0] + 1e-9).map(|r| r[1].max(0.0))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Entry {
    pub spacing_in: f64,
    pub locknut_od_in: BTreeMap<String, f64>,
    pub source: String,
}

impl RouteRules {
    pub(crate) fn clearance_in(&self, category: &str) -> f64 {
        let key = match category {
            "duct" | "pipe" | "fitting" | "terminal" | "equipment" | "conduit" => category,
            "beam" | "column" | "joist" | "truss" | "slab" | "structure" => "structure",
            _ => "other",
        };
        self.clearance_in.get(key).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.5)
    }
    fn clearance_source(&self) -> String {
        self.clearance_in.get("source").and_then(Value::as_str).unwrap_or_default().to_string()
    }
}

pub(crate) fn rules() -> &'static RouteRules {
    static R: OnceLock<RouteRules> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

// ─── The documents' methods (what the job read) ─────────────────────────────

/// One application of the specification's wiring-methods table.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct MethodApp {
    pub section: String,
    pub item: String,
    pub application: String,
    pub methods: Vec<String>,
}

/// What the documents say of the branch circuits' wiring, as the job read it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Methods {
    pub applications: Vec<MethodApp>,
    /// The specification's minimum raceway size, inches, and where it says so.
    pub min_size_in: Option<f64>,
    pub min_size_source: String,
    /// The circuits a homerun may share, and where it says so.
    pub max_circuits: Option<usize>,
    pub max_circuits_source: String,
    /// The remedy the documents name for boxes back to back in a rated wall (`putty pads`,
    /// `separate`; empty: none named), and where (Q6488).
    pub rated_box_remedy: String,
    pub rated_box_remedy_source: String,
    /// Where the documents forbid back-to-back devices (a general note's, a keynote's or a
    /// specification's cite and words; empty: they don't), and whether only in fire-rated walls
    /// (Q6553).
    pub back_to_back_forbidden: String,
    pub back_to_back_forbidden_rated_only: bool,
    /// Where the documents route the slab level's branch homeruns below the slab (a note's cite
    /// and words; empty: overhead), as the underground plan read it (Q6348).
    pub below_slab_homeruns: String,
    /// The raceway by place: outdoors and each equipment's whip (Q6748: the specification's
    /// raceway-applications table, MasterFormat 26 05 33 Part 3).
    pub places: super::mepatoms::place::Places,
}

impl Methods {
    pub(crate) fn stored(d: &Drawing) -> Self {
        d.embedded.get(METHODS_FILE).and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default()
    }
    pub(crate) fn store(&self, d: &mut Drawing) {
        if let Ok(b) = serde_json::to_vec(self) {
            d.embedded.insert(METHODS_FILE.into(), std::sync::Arc::new(b));
        }
    }
}

/// A trade size in a line of text (`3/4"`, `3/4 INCH`, `1"`): inches.
fn trade_size_in(t: &str) -> Option<f64> {
    let up = t.to_ascii_uppercase();
    for (word, v) in [("1/2", 0.5), ("3/4", 0.75), ("1-1/4", 1.25), ("1-1/2", 1.5)] {
        if up.contains(&format!("{word}\"")) || up.contains(&format!("{word} INCH")) || up.contains(&format!("{word}-INCH")) {
            return Some(v);
        }
    }
    None
}

/// A count in words or digits (`THREE`, `3`).
fn count_word(w: &str) -> Option<usize> {
    let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let n = match w {
        "ONE" => 1,
        "TWO" => 2,
        "THREE" => 3,
        "FOUR" => 4,
        "FIVE" => 5,
        "SIX" => 6,
        _ => w.parse::<usize>().ok()?,
    };
    (1..=12).contains(&n).then_some(n)
}

/// What a specification's text says of the minimum raceway size and the circuits per homerun.
pub(crate) fn spec_limits(text: &str, section: &str, m: &mut Methods) {
    for line in text.lines().take(200_000) {
        let up = line.to_ascii_uppercase();
        if m.min_size_in.is_none()
            && up.contains("MINIMUM")
            && (up.contains("RACEWAY") || up.contains("CONDUIT"))
            && up.contains("SIZE")
            && let Some(v) = trade_size_in(&up)
        {
            m.min_size_in = Some(v);
            m.min_size_source = format!("spec {section}: {}", line.trim().chars().take(160).collect::<String>());
        }
        if m.max_circuits.is_none() && (up.contains("HOMERUN") || up.contains("HOME RUN")) && up.contains("CIRCUIT") {
            let words: Vec<&str> = up.split_whitespace().collect();
            let n = words.windows(3).find_map(|w| match w {
                [a, b, c] if (*a == "THAN" || *a == "MAXIMUM" || *a == "OF") && c.starts_with("CIRCUIT") => count_word(b),
                [a, b, _] if (*a == "MAXIMUM" || *a == "THAN") && b.starts_with("OF") => None,
                _ => None,
            });
            if let Some(n) = n {
                m.max_circuits = Some(n);
                m.max_circuits_source = format!("spec {section}: {}", line.trim().chars().take(160).collect::<String>());
            }
        }
    }
}

/// The legend's conductor size by homerun length (`0-60' = #12 AWG`, `61' TO 100' = #10`): the
/// bands (longest feet, size) and the text they were read from.
pub(crate) fn length_table(texts: &[String]) -> (Vec<(f64, String)>, String) {
    let mut bands: Vec<(f64, String)> = Vec::new();
    let mut said: Vec<String> = Vec::new();
    for t in texts.iter().take(MAX_TEXTS) {
        let up = t.to_ascii_uppercase().replace(['\u{2019}', '`'], "'");
        if !up.contains('#') || !up.contains('\'') {
            continue;
        }
        // Each `<a> - <b>' = #<n>` (or `<a>' TO <b>'`) in the text.
        let mut found = false;
        for part in up.split(['\n', ';', ',']).take(64) {
            let Some((range, size)) = part.split_once('#') else { continue };
            let size: String = size.chars().take_while(|c| c.is_ascii_digit() || *c == '/').collect();
            if size.is_empty() {
                continue;
            }
            let nums: Vec<f64> = range
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0 && *v < 5000.0)
                .collect();
            let joined = range.contains('-') || range.contains(" TO ");
            if let (true, [_, hi, ..]) = (joined, nums.as_slice())
                && *hi > 0.0
                && !bands.iter().any(|(h, _)| (h - hi).abs() < 0.5)
                && bands.len() < 16
            {
                bands.push((*hi, size));
                found = true;
            }
        }
        if found && said.len() < 4 {
            said.push(t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect());
        }
    }
    bands.sort_by(|a, b| a.0.total_cmp(&b.0));
    (if bands.len() >= 2 { bands } else { Vec::new() }, said.join(" | "))
}

/// The texts of a drawing (model space; each block's once), for the legend's tables.
fn drawing_texts(d: &Drawing) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |e: &Entity| match &e.kind {
        EntityKind::Text(t) => out.push(t.value.clone()),
        EntityKind::MText(t) => out.push(t.contents.clone()),
        _ => {}
    };
    for e in d.model.iter().take(MAX_TEXTS) {
        add(e);
    }
    out
}

// ─── Geometry ────────────────────────────────────────────────────────────────

/// A thing a conduit keeps clear of: its box (sheet units), what it is.
#[derive(Clone, Debug)]
pub(crate) struct Obs {
    pub handle: Handle,
    pub lo: Vec3,
    pub hi: Vec3,
    pub category: String,
    pub system: String,
    pub trade: &'static str,
}

/// The category the framing's members (joists, trusses) are among a level's obstacles as.
pub(crate) const FRAMING: &str = "framing";

/// A framing member over a level: its centreline, width and what it is for its hole rules.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub a: Vec2,
    pub b: Vec2,
    pub t: f64,
    pub kind: FrameKind,
}

/// What a framing member is for the router's hole rules (as `bim.clash` judges it, Q6622).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameKind {
    /// An engineered I-joist: a hole in its web's hole zone, far enough from the bearing.
    IJoist,
    /// A sawn lumber joist: a hole up to a part of its depth, kept off its edges.
    SawnJoist,
    /// A truss: through its open web between the chords, never bored.
    Truss,
    /// A rim board round the floor's edge: a hole up to a part of its depth, kept off its edges;
    /// a run along it is inside it.
    Rim,
}

impl FrameKind {
    /// The kind of the trades' framing piece `piece` (`joist`, `truss`, `rim`) of item `item`,
    /// by the words `bim.clash` reads it by.
    pub(crate) fn of(piece: &str, item: &str) -> FrameKind {
        use super::bimwork::framing::Kind;
        match super::bimwork::framing::kind_of(piece, item) {
            Kind::Truss => FrameKind::Truss,
            Kind::SawnJoist => FrameKind::SawnJoist,
            Kind::Rim => FrameKind::Rim,
            _ => FrameKind::IJoist,
        }
    }
}

/// A raceway's way through a framing member: a hole bored in a joist's web, or a pass between a
/// truss's chords.
#[derive(Clone, Debug)]
pub(crate) struct Hole {
    /// The member (its index among the field's obstacles).
    pub obstacle: usize,
    pub at: Vec2,
    pub z: f64,
    /// The hole's diameter (0: through a truss's open web).
    pub dia_in: f64,
    /// Along the member from its start (sheet units), and to its nearer end (ft).
    pub along: f64,
    pub end_ft: f64,
    pub kind: FrameKind,
}

/// Why the framing stops a piece.
pub(crate) const IN_JOIST: &str = "runs inside the member";
pub(crate) const FLANGE: &str = "the hole would cut a flange (outside the web's hole zone)";
pub(crate) const NEAR_END: &str = "the hole is too near the member's bearing";
pub(crate) const TOO_BIG: &str = "the hole is bigger than the web takes";
pub(crate) const CHORD: &str = "it would bore a truss chord";
pub(crate) const EDGE: &str = "the hole would be too near the member's top or bottom edge";

/// The distance from `p` to the segment `a`–`b`.
pub(crate) fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(Vec2::new(a.x + t * dx, a.y + t * dy))
}

/// The obstacles of one level, bucketed in plan.
#[derive(Default)]
pub(crate) struct Field {
    pub obs: Vec<Obs>,
    cell: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
    /// The framing members among `obs` (by index).
    frames: HashMap<usize, Frame>,
    /// The raceways routed on the level so far (Q6552): a later route keeps clear of them as of
    /// any obstacle, but they are no model element (no handle to report).
    laid: RefCell<Laid>,
    /// The building's footprint on the level (its floors and shell, Q6677), its level's name and
    /// the tolerance (a wall thickness, drawing units): a piece farther outside it is out across
    /// the site, as bad as a blocked one. None: not known, nothing judged.
    outline: Option<(std::rc::Rc<super::propfill::Footprints>, String, f64)>,
}

/// The most raceway pieces a level keeps for the routes after them.
const MAX_LAID: usize = 400_000;

/// The pieces of the raceways routed on a level (Q6552), bucketed in plan as the obstacles are.
#[derive(Default)]
struct Laid {
    pieces: Vec<LaidPiece>,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

/// A raceway piece routed before: its centreline's ends, its box round them grown by its radius,
/// and what it carries.
struct LaidPiece {
    a: Vec3,
    b: Vec3,
    lo: Vec3,
    hi: Vec3,
    what: String,
}

/// A raceway laid before a piece that the piece could not keep clear of at any tier: where, and
/// what that raceway carries.
#[derive(Clone, Debug)]
pub(crate) struct Crossing {
    pub at: Vec3,
    pub other: String,
    /// The piece of the path that crosses it (by index).
    pub piece: usize,
}

impl Field {
    /// The obstacles and the framing over the level (each member an obstacle of category
    /// [`FRAMING`]: a horizontal piece bores it or keeps to its bays, a vertical one stands clear).
    pub(crate) fn with_framing(mut obs: Vec<Obs>, framing: Vec<(Obs, Frame)>, upf: f64) -> Self {
        let mut frames = HashMap::new();
        for (o, f) in framing.into_iter().take(MAX_OBSTACLES) {
            if !(f.a.is_finite() && f.b.is_finite() && f.t.is_finite() && f.t > 0.0) {
                continue;
            }
            frames.insert(obs.len(), f);
            obs.push(o);
        }
        let mut field = Field::new(obs, upf);
        field.frames = frames;
        field
    }
    /// Whether the level has framing over it.
    pub(crate) fn framed(&self) -> bool {
        !self.frames.is_empty()
    }
    /// The lowest top of the framing members over the level (the floor above's joists), where
    /// the documents give its framing.
    pub(crate) fn framing_top(&self) -> Option<f64> {
        self.frames.keys().filter_map(|i| self.obs.get(*i)).map(|o| o.hi.z).filter(|z| z.is_finite()).min_by(f64::total_cmp)
    }
    /// The lowest bottom of the framing members over the level (where they bear).
    pub(crate) fn framing_bottom(&self) -> Option<f64> {
        self.frames.keys().filter_map(|i| self.obs.get(*i)).map(|o| o.lo.z).filter(|z| z.is_finite()).min_by(f64::total_cmp)
    }
    pub(crate) fn new(obs: Vec<Obs>, upf: f64) -> Self {
        let cell = (CELL_FT * upf).max(1e-6);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, o) in obs.iter().enumerate() {
            if !(o.lo.is_finite() && o.hi.is_finite()) {
                continue;
            }
            let (x0, y0, x1, y1) = (Self::c(o.lo.x, cell), Self::c(o.lo.y, cell), Self::c(o.hi.x, cell), Self::c(o.hi.y, cell));
            // A huge box (a mis-built element) is skipped rather than filling the grid.
            let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
            if !(0..=512).contains(&w) || !(0..=512).contains(&h) || w.saturating_mul(h) > 4096 {
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    grid.entry((x, y)).or_default().push(i);
                }
            }
        }
        Field { obs, cell, grid, frames: HashMap::new(), laid: RefCell::default(), outline: None }
    }
    /// The building's footprint on `level` (Q6677): a path's pieces outside it by more than `tol`
    /// (drawing units) count against it.
    pub(crate) fn set_outline(&mut self, fps: std::rc::Rc<super::propfill::Footprints>, level: &str, tol: f64) {
        if fps.has(level) && tol.is_finite() {
            self.outline = Some((fps, level.to_string(), tol.max(0.0)));
        }
    }
    /// How many of a path's inner points and pieces' middles lie outside the building's footprint
    /// by more than its tolerance (its ends are the boxes it joins, judged by themselves).
    fn outside_pieces(&self, path: &[Vec2]) -> usize {
        let Some((fps, level, tol)) = &self.outline else { return 0 };
        let out = |p: Vec2| fps.outside(level, p).is_some_and(|o| o.is_finite() && o > *tol);
        let inner = path.iter().skip(1).take(path.len().saturating_sub(2)).filter(|p| out(**p)).count();
        let mids = path.windows(2).filter(|w| matches!(w, [a, b] if out((*a + *b) * 0.5))).count();
        inner + mids
    }
    fn c(v: f64, cell: f64) -> i64 {
        (v / cell).floor().clamp(-1e12, 1e12) as i64
    }
    /// The first obstacle a square piece `a`–`b` at height `z` (radius `r`) comes within its
    /// clearance of, skipping `skip`.
    fn hit(&self, a: Vec2, b: Vec2, z: f64, r: f64, upf: f64, skip: &[Handle], rl: &RouteRules) -> Option<usize> {
        self.hit_span(a, b, z, z, r, upf, skip, &[], rl)
    }
    /// The first obstacle a vertical piece at `p` from `z0` to `z1` (radius `r`) comes within
    /// its clearance of, skipping `skip`: a drop, a riser, a change of tier.
    #[allow(clippy::too_many_arguments)]
    /// The framing member a vertical piece at `p` from `z0` to `z1` (radius `r`) stands in: it
    /// would go through the member's depth (Q6631: a change of tier at a corner over a joist).
    pub(crate) fn framing_column(&self, p: Vec2, z0: f64, z1: f64, r: f64) -> Option<usize> {
        if self.frames.is_empty()
            || (z1 - z0).abs() < 1e-9
            || !(p.is_finite() && z0.is_finite() && z1.is_finite() && r.is_finite())
            || self.cell <= 0.0
        {
            return None;
        }
        let (zlo, zhi) = (z0.min(z1), z0.max(z1));
        let reach = r.max(0.0) + self.cell;
        let (x0, y0, x1, y1) =
            (Self::c(p.x - reach, self.cell), Self::c(p.y - reach, self.cell), Self::c(p.x + reach, self.cell), Self::c(p.y + reach, self.cell));
        if x1.saturating_sub(x0) > 64 || y1.saturating_sub(y0) > 64 {
            return None;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in self.grid.get(&(x, y)).into_iter().flatten() {
                    let (Some(f), Some(o)) = (self.frames.get(&i), self.obs.get(i)) else { continue };
                    if zhi + r > o.lo.z && zlo - r < o.hi.z && seg_dist(p, f.a, f.b) < f.t / 2.0 + r {
                        return Some(i);
                    }
                }
            }
        }
        None
    }
    pub(crate) fn hit_column(&self, p: Vec2, z0: f64, z1: f64, r: f64, upf: f64, skip: &[Handle], rl: &RouteRules) -> Option<usize> {
        if (z1 - z0).abs() < 1e-9 {
            return None;
        }
        self.hit_span(p, p, z0.min(z1), z0.max(z1), r, upf, skip, &[], rl)
    }
    /// A piece inside a wall (a drop, its jog) or over gear (into a panel's top), `a`–`b` from
    /// `z0` to `z1`: as [`Self::hit_column`], but the gear's working space (the air before it) is
    /// not the wall's cavity, nor the electrical space over the gear (NEC 110.26(E)).
    #[allow(clippy::too_many_arguments)]
    fn hit_unworked(&self, a: Vec2, b: Vec2, z0: f64, z1: f64, r: f64, upf: f64, skip: &[Handle], rl: &RouteRules) -> Option<usize> {
        if (z1 - z0).abs() < 1e-9 && a.dist(b) < 1e-9 {
            return None;
        }
        self.hit_span(a, b, z0.min(z1), z0.max(z1), r, upf, skip, &[WORKING_SPACE], rl)
    }
    #[allow(clippy::too_many_arguments)]
    fn hit_span(&self, a: Vec2, b: Vec2, zlo: f64, zhi: f64, r: f64, upf: f64, skip: &[Handle], skip_cat: &[&str], rl: &RouteRules) -> Option<usize> {
        let z = zlo;
        let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
        let pad = 6.0 * upf;
        let (x0, y0, x1, y1) =
            (Self::c(lo.x - pad, self.cell), Self::c(lo.y - pad, self.cell), Self::c(hi.x + pad, self.cell), Self::c(hi.y + pad, self.cell));
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let sane = a.is_finite()
            && b.is_finite()
            && z.is_finite()
            && zhi.is_finite()
            && (0..=4096).contains(&w)
            && (0..=4096).contains(&h)
            && w.saturating_mul(h) <= 1_000_000;
        if !sane {
            return None;
        }
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        let mut best: Option<(f64, usize)> = None;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in self.grid.get(&(x, y)).into_iter().flatten() {
                    if !seen.insert(i) {
                        continue;
                    }
                    let Some(o) = self.obs.get(i) else { continue };
                    if skip.contains(&o.handle) || skip_cat.contains(&o.category.as_str()) {
                        continue;
                    }
                    // A framing member: a horizontal piece bores it or keeps to its bays (see
                    // `framing`); a vertical one must stand clear of it.
                    if let Some(f) = self.frames.get(&i) {
                        let vertical = a.dist(b) <= 1e-9;
                        if vertical && zhi + r > o.lo.z && z - r < o.hi.z && seg_dist(a, f.a, f.b) < f.t / 2.0 + r {
                            let along = Vec2::new((o.lo.x + o.hi.x) / 2.0, (o.lo.y + o.hi.y) / 2.0).dist(a);
                            if best.is_none_or(|(d, _)| along < d) {
                                best = Some((along, i));
                            }
                        }
                        continue;
                    }
                    let c = rl.clearance_in(&o.category) / 12.0 * upf + r;
                    let meets =
                        lo.x <= o.hi.x + c && hi.x >= o.lo.x - c && lo.y <= o.hi.y + c && hi.y >= o.lo.y - c && zhi >= o.lo.z - c && z <= o.hi.z + c;
                    if meets {
                        // The nearest along the piece first.
                        let along = Vec2::new((o.lo.x + o.hi.x) / 2.0, (o.lo.y + o.hi.y) / 2.0).dist(a);
                        if best.is_none_or(|(d, _)| along < d) {
                            best = Some((along, i));
                        }
                    }
                }
            }
        }
        best.map(|(_, i)| i)
    }
}

impl Field {
    /// Lays a routed run (its points on the level's plan, each piece at its height over `floor`,
    /// its rises and drops between them) carrying `what` (Q6552).
    pub(crate) fn lay_run(&self, run: &MepRun, floor: f64, upf: f64, what: &str) {
        let rad = run.size_in[0].max(0.0) / 24.0 * upf;
        let z = |k: usize| run.bottoms_ft.get(k).or(run.bottoms_ft.last()).map(|b| floor + b * upf);
        for (k, w) in run.points.windows(2).enumerate().take(MAX_LAID) {
            let ([a, b], Some(zk)) = (w, z(k)) else { continue };
            // The rise or drop at its start.
            if let Some(zp) = k.checked_sub(1).and_then(z)
                && (zp - zk).abs() > 1e-9
            {
                self.lay_piece(Vec3::new(a[0], a[1], zp), Vec3::new(a[0], a[1], zk), rad, what);
            }
            self.lay_piece(Vec3::new(a[0], a[1], zk), Vec3::new(b[0], b[1], zk), rad, what);
        }
    }

    /// Lays one straight piece from `a` to `b` (a drop: both at one plan point), radius `r`.
    pub(crate) fn lay_piece(&self, a: Vec3, b: Vec3, r: f64, what: &str) {
        let Ok(mut laid) = self.laid.try_borrow_mut() else { return };
        let r = if r.is_finite() { r.max(0.0) } else { 0.0 };
        let (lo, hi) =
            (Vec3::new(a.x.min(b.x) - r, a.y.min(b.y) - r, a.z.min(b.z) - r), Vec3::new(a.x.max(b.x) + r, a.y.max(b.y) + r, a.z.max(b.z) + r));
        if laid.pieces.len() >= MAX_LAID || !(lo.is_finite() && hi.is_finite()) || self.cell <= 0.0 {
            return;
        }
        let (x0, y0, x1, y1) = (Self::c(lo.x, self.cell), Self::c(lo.y, self.cell), Self::c(hi.x, self.cell), Self::c(hi.y, self.cell));
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        if !(0..=512).contains(&w) || !(0..=512).contains(&h) || w.saturating_mul(h) > 4096 {
            return;
        }
        let i = laid.pieces.len();
        laid.pieces.push(LaidPiece { a, b, lo, hi, what: what.to_string() });
        for x in x0..=x1 {
            for y in y0..=y1 {
                laid.grid.entry((x, y)).or_default().push(i);
            }
        }
    }

    /// Lays a routed path's square pieces (`pts`, each at its `z`, its centre; radius `r`)
    /// carrying `what` (Q6552): the pieces only, its rises and drops laid with its run.
    pub(crate) fn lay(&self, pts: &[Vec2], z: &[f64], r: f64, what: &str) {
        for (k, w) in pts.windows(2).enumerate().take(MAX_LAID) {
            let ([a, b], Some(z)) = (w, z.get(k).or(z.last())) else { continue };
            self.lay_piece(Vec3::new(a.x, a.y, *z), Vec3::new(b.x, b.y, *z), r, what);
        }
    }

    /// The raceway laid before that a rise or drop at `p` from `z0` to `z1` (radius `r`) passes
    /// within the conduit clearance of (Q6552): one running over it. At a box (`at_box`), the
    /// drops of others and the raceways that come to this box too (an end within `meet` of it)
    /// enter it by knockouts of their own: no crossing; elsewhere (a rise moved along its wall)
    /// another's rise there is.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn column_crosses_laid(
        &self,
        p: Vec2,
        z0: f64,
        z1: f64,
        r: f64,
        meet: f64,
        at_box: bool,
        own: &str,
        upf: f64,
        rl: &RouteRules,
    ) -> Option<Crossing> {
        let laid = self.laid.try_borrow().ok()?;
        if laid.pieces.is_empty() || !(p.is_finite() && z0.is_finite() && z1.is_finite() && r.is_finite()) || self.cell <= 0.0 {
            return None;
        }
        let (zlo, zhi) = (z0.min(z1), z0.max(z1));
        let c = rl.clearance_in("conduit") / 12.0 * upf + r;
        let tiny = upf / 192.0;
        let plan = |v: Vec3| Vec2::new(v.x, v.y);
        let (x0, y0, x1, y1) = (Self::c(p.x - c, self.cell), Self::c(p.y - c, self.cell), Self::c(p.x + c, self.cell), Self::c(p.y + c, self.cell));
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in laid.grid.get(&(x, y)).into_iter().flatten() {
                    if !seen.insert(i) {
                        continue;
                    }
                    let Some(o) = laid.pieces.get(i) else { continue };
                    let vertical = plan(o.a).dist(plan(o.b)) <= tiny;
                    if !own.is_empty() && o.what == own {
                        continue;
                    }
                    if at_box && (vertical || plan(o.a).dist(p) <= meet || plan(o.b).dist(p) <= meet) {
                        continue;
                    }
                    let meets =
                        p.x <= o.hi.x + c && p.x >= o.lo.x - c && p.y <= o.hi.y + c && p.y >= o.lo.y - c && zlo <= o.hi.z + c && zhi >= o.lo.z - c;
                    if meets {
                        let z = ((o.lo.z + o.hi.z) / 2.0).clamp(zlo, zhi);
                        return Some(Crossing { at: Vec3::new(p.x, p.y, z), other: o.what.clone(), piece: 0 });
                    }
                }
            }
        }
        None
    }

    /// The raceway laid before that a square piece `a`–`b` at height `z` (radius `r`) comes
    /// within the conduit clearance of (Q6552): what it carries and the point on the piece, or
    /// none. A route's own end boxes are where raceways meet: `ends` (each a box's point) clears
    /// `meet` of the piece round each.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn crosses_laid(
        &self,
        a: Vec2,
        b: Vec2,
        z: f64,
        r: f64,
        ends: &[Vec2],
        meet: f64,
        own: &str,
        upf: f64,
        rl: &RouteRules,
    ) -> Option<Crossing> {
        let laid = self.laid.try_borrow().ok()?;
        if laid.pieces.is_empty() || !(a.is_finite() && b.is_finite() && z.is_finite() && r.is_finite()) || self.cell <= 0.0 {
            return None;
        }
        // The piece less its ends at a box (square pieces: along its axis).
        let len = a.dist(b);
        let (mut ta, mut tb) = (0.0_f64, len);
        for e in ends {
            if e.dist(a) <= meet {
                ta = ta.max(meet - e.dist(a));
            }
            if e.dist(b) <= meet {
                tb = tb.min(len - (meet - e.dist(b)));
            }
        }
        if len > 1e-9 && tb <= ta {
            return None;
        }
        let at = |t: f64| if len > 1e-9 { a + (b - a) * (t / len) } else { a };
        let (pa, pb) = (at(ta), at(tb));
        let c = rl.clearance_in("conduit") / 12.0 * upf + r;
        let (lo, hi) = (Vec2::new(pa.x.min(pb.x), pa.y.min(pb.y)), Vec2::new(pa.x.max(pb.x), pa.y.max(pb.y)));
        let (x0, y0, x1, y1) =
            (Self::c(lo.x - c, self.cell), Self::c(lo.y - c, self.cell), Self::c(hi.x + c, self.cell), Self::c(hi.y + c, self.cell));
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        if !(0..=4096).contains(&w) || !(0..=4096).contains(&h) || w.saturating_mul(h) > 1_000_000 {
            return None;
        }
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in laid.grid.get(&(x, y)).into_iter().flatten() {
                    if !seen.insert(i) {
                        continue;
                    }
                    let Some(o) = laid.pieces.get(i) else { continue };
                    // Its own circuit's: one raceway where they run together (the pieces' rule).
                    if !own.is_empty() && o.what == own {
                        continue;
                    }
                    let (olo, ohi) = (o.lo, o.hi);
                    // Away from the boxes, a box round each: the piece's (with the clearance) and
                    // the raceway's (with its radius) meet.
                    let meets = lo.x <= ohi.x + c && hi.x >= olo.x - c && lo.y <= ohi.y + c && hi.y >= olo.y - c && z <= ohi.z + c && z >= olo.z - c;
                    if meets {
                        let mid = Vec2::new(((olo.x + ohi.x) / 2.0).clamp(lo.x, hi.x), ((olo.y + ohi.y) / 2.0).clamp(lo.y, hi.y));
                        return Some(Crossing { at: Vec3::new(mid.x, mid.y, z), other: o.what.clone(), piece: 0 });
                    }
                }
            }
        }
        None
    }

    /// What the framing over the level does to a square piece `a`–`b` at height `z` (its centre,
    /// radius `r`): the holes it bores through joists' webs and the trusses it passes between
    /// the chords of, nearest first; or the first member that stops it and why.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn framing(
        &self,
        a: Vec2,
        b: Vec2,
        z: f64,
        r: f64,
        upf: f64,
        rl: &RouteRules,
    ) -> std::result::Result<Vec<Hole>, (usize, &'static str)> {
        let s = b - a;
        let slen = s.len();
        if self.frames.is_empty() || slen.is_nan() || slen <= 1e-9 || !(a.is_finite() && b.is_finite() && z.is_finite() && r.is_finite()) {
            return Ok(Vec::new());
        }
        let fr = &rl.framing;
        let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
        let pad = upf;
        let (x0, y0, x1, y1) =
            (Self::c(lo.x - pad, self.cell), Self::c(lo.y - pad, self.cell), Self::c(hi.x + pad, self.cell), Self::c(hi.y + pad, self.cell));
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        if !(0..=4096).contains(&w) || !(0..=4096).contains(&h) || w.saturating_mul(h) > 1_000_000 {
            return Ok(Vec::new());
        }
        let sn = s * (1.0 / slen);
        let size_in = r * 24.0 / upf;
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        let mut holes: Vec<(f64, Hole)> = Vec::new();
        let mut stop: Option<(f64, usize, &'static str)> = None;
        let mut halt = |d: f64, i: usize, why: &'static str| {
            if stop.is_none_or(|(sd, _, _)| d < sd) {
                stop = Some((d, i, why));
            }
        };
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in self.grid.get(&(x, y)).into_iter().flatten() {
                    let Some(f) = self.frames.get(&i) else { continue };
                    if !seen.insert(i) {
                        continue;
                    }
                    let Some(o) = self.obs.get(i) else { continue };
                    if z + r <= o.lo.z || z - r >= o.hi.z {
                        continue;
                    }
                    let m = f.b - f.a;
                    let mlen = m.len();
                    if mlen.is_nan() || mlen <= 1e-9 {
                        continue;
                    }
                    let u = m * (1.0 / mlen);
                    let cross = u.x * sn.y - u.y * sn.x;
                    if cross.abs() < 0.5 {
                        // Along the member: inside it unless it keeps to the bay beside it.
                        let lateral = ((a.x - f.a.x) * u.y - (a.y - f.a.y) * u.x).abs();
                        let (pa, pb) = ((a - f.a).dot(u), (b - f.a).dot(u));
                        if lateral < f.t / 2.0 + r && pa.max(pb) > 0.0 && pa.min(pb) < mlen {
                            halt((a - f.a).dot(u).clamp(0.0, mlen).min(slen), i, IN_JOIST);
                        }
                        continue;
                    }
                    // Across it: where the piece meets the member's centreline.
                    let d = f.a - a;
                    let t = (d.x * u.y - d.y * u.x) / (sn.x * u.y - sn.y * u.x);
                    let p = a + sn * t;
                    let along = (p - f.a).dot(u);
                    if !(t >= 0.0 && t <= slen && along >= 0.0 && along <= mlen) {
                        continue;
                    }
                    let end_ft = along.min(mlen - along) / upf;
                    let kind = f.kind;
                    if kind == FrameKind::Truss {
                        let chord = fr.truss_chord_in.max(0.0) / 12.0 * upf;
                        if z - r < o.lo.z + chord || z + r > o.hi.z - chord {
                            halt(t, i, CHORD);
                        } else {
                            holes.push((t, Hole { obstacle: i, at: p, z, dia_in: 0.0, along, end_ft, kind }));
                        }
                        continue;
                    }
                    // A rim board or a sawn joist: a hole up to its part of the depth, kept off
                    // its edges (the rules `bim.clash` judges it by, framing.json).
                    if matches!(kind, FrameKind::Rim | FrameKind::SawnJoist) {
                        let hr = super::bimwork::framing::rules();
                        let b = if kind == FrameKind::Rim { &hr.rim } else { &hr.sawn_joist };
                        let dia_in = size_in + b.hole_over_in.max(0.0);
                        let half = dia_in / 24.0 * upf;
                        let edge = b.edge_in.max(0.0) / 12.0 * upf;
                        let depth_in = (o.hi.z - o.lo.z).max(0.0) / upf * 12.0;
                        if dia_in > depth_in * b.max_frac.max(0.0) + 1e-6 {
                            halt(t, i, TOO_BIG);
                        } else if z - half < o.lo.z + edge - 1e-9 || z + half > o.hi.z - edge + 1e-9 {
                            halt(t, i, EDGE);
                        } else {
                            holes.push((t, Hole { obstacle: i, at: p, z, dia_in, along, end_ft, kind }));
                        }
                        continue;
                    }
                    let dia_in = size_in + fr.hole_over_in.max(0.0);
                    let half = dia_in / 24.0 * upf;
                    let keep = (fr.flange_in.max(0.0) + fr.edge_in.max(0.0)) / 12.0 * upf;
                    match fr.min_end(dia_in) {
                        None => halt(t, i, TOO_BIG),
                        Some(_) if z - half < o.lo.z + keep || z + half > o.hi.z - keep => halt(t, i, FLANGE),
                        Some(need) if end_ft < need => halt(t, i, NEAR_END),
                        Some(_) => holes.push((t, Hole { obstacle: i, at: p, z, dia_in, along, end_ft, kind })),
                    }
                }
            }
        }
        if let Some((_, i, why)) = stop {
            return Err((i, why));
        }
        holes.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(holes.into_iter().map(|(_, h)| h).collect())
    }

    /// The bay centres beside `p` across the framing's members near it (their direction's normal
    /// coordinate, as `(normal, coordinate)` with `normal` the unit vector across the members):
    /// where a piece along the members runs clear of them.
    pub(crate) fn bays_near(&self, p: Vec2, upf: f64) -> Option<(Vec2, Vec<f64>)> {
        if self.frames.is_empty() {
            return None;
        }
        let reach = 4.0 * upf;
        let (x0, y0, x1, y1) =
            (Self::c(p.x - reach, self.cell), Self::c(p.y - reach, self.cell), Self::c(p.x + reach, self.cell), Self::c(p.y + reach, self.cell));
        let mut near: Vec<&Frame> = Vec::new();
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in self.grid.get(&(x, y)).into_iter().flatten() {
                    // The bays are between the joists or trusses (a rim board edges the floor).
                    if let Some(f) = self.frames.get(&i)
                        && f.kind != FrameKind::Rim
                        && seen.insert(i)
                        && seg_dist(p, f.a, f.b) <= reach
                    {
                        near.push(f);
                    }
                }
            }
        }
        let first = near.first()?;
        let m = first.b - first.a;
        let ml = m.len();
        if ml.is_nan() || ml <= 1e-9 {
            return None;
        }
        let n = Vec2::new(-m.y / ml, m.x / ml);
        let u0 = m * (1.0 / ml);
        let parallel = |f: &&&Frame| {
            let d = f.b - f.a;
            let l = d.len();
            l > 1e-9 && (d.x * u0.y - d.y * u0.x).abs() / l < 0.1
        };
        let mut cs: Vec<f64> = near.iter().filter(parallel).map(|f| f.a.dot(n)).collect();
        cs.sort_by(f64::total_cmp);
        cs.dedup_by(|a, b| (*a - *b).abs() < upf / 24.0);
        let pc = p.dot(n);
        let mut bays: Vec<f64> = cs.windows(2).filter_map(|w| if let [a, b] = w { Some((a + b) / 2.0) } else { None }).collect();
        bays.sort_by(|a, b| (a - pc).abs().total_cmp(&(b - pc).abs()));
        bays.truncate(2);
        Some((n, bays))
    }
}

fn manhattan(a: Vec2, b: Vec2) -> f64 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}

fn poly_len(p: &[Vec2]) -> f64 {
    p.windows(2).map(|w| if let [a, b] = w { a.dist(*b) } else { 0.0 }).sum()
}

/// A square path without repeated points or straight-through corners.
fn tidy(p: Vec<Vec2>, eps: f64) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::new();
    for q in p {
        if out.last().is_none_or(|l: &Vec2| l.dist(q) > eps) {
            out.push(q);
        }
    }
    let mut i = 1;
    while i + 1 < out.len() {
        let (Some(a), Some(b), Some(c)) = (out.get(i - 1).copied(), out.get(i).copied(), out.get(i + 1).copied()) else { break };
        let straight = ((a.x - b.x).abs() <= eps && (b.x - c.x).abs() <= eps) || ((a.y - b.y).abs() <= eps && (b.y - c.y).abs() <= eps);
        if straight {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

/// The square shapes from `a` to `b`: the two Ls, Zs through the middle and around a detour.
fn shapes(a: Vec2, b: Vec2, detour: f64, eps: f64) -> Vec<Vec<Vec2>> {
    let mut out = vec![vec![a, Vec2::new(b.x, a.y), b], vec![a, Vec2::new(a.x, b.y), b]];
    for t in [0.5, 0.25, 0.75] {
        let x = a.x + t * (b.x - a.x);
        let y = a.y + t * (b.y - a.y);
        out.push(vec![a, Vec2::new(x, a.y), Vec2::new(x, b.y), b]);
        out.push(vec![a, Vec2::new(a.x, y), Vec2::new(b.x, y), b]);
    }
    for k in [0.5, 1.0] {
        let d = detour * k;
        let (ylo, yhi) = (a.y.min(b.y) - d, a.y.max(b.y) + d);
        let (xlo, xhi) = (a.x.min(b.x) - d, a.x.max(b.x) + d);
        out.push(vec![a, Vec2::new(a.x, ylo), Vec2::new(b.x, ylo), b]);
        out.push(vec![a, Vec2::new(a.x, yhi), Vec2::new(b.x, yhi), b]);
        out.push(vec![a, Vec2::new(xlo, a.y), Vec2::new(xlo, b.y), b]);
        out.push(vec![a, Vec2::new(xhi, a.y), Vec2::new(xhi, b.y), b]);
    }
    out.into_iter().map(|p| tidy(p, eps)).collect()
}

/// A piece the router could not keep clear.
#[derive(Clone, Debug)]
pub(crate) struct Blocked {
    pub obstacle: usize,
    pub at: Vec3,
    pub z: f64,
    /// Why the framing stops it (empty: an obstacle in the way).
    pub why: &'static str,
}

/// A square path at its pieces' heights.
#[derive(Clone, Debug, Default)]
pub(crate) struct Leg {
    pub pts: Vec<Vec2>,
    pub z: Vec<f64>,
    pub blocked: Vec<Blocked>,
    /// The holes it bores through the framing (a cost: labor at each); a pass through a truss's
    /// web is none.
    pub holes: usize,
    /// The raceways laid before it that a piece crosses at every tier it is otherwise clear at
    /// (Q6552): what the field must still offset.
    pub crossings: Vec<Crossing>,
    /// Its changes of tier (and its end's drop) that go through a framing member's depth where
    /// no tier of the piece avoids it (Q6631): a shape without one is taken first.
    pub through: usize,
}

/// Each piece of `path` at the lowest of `tiers` it is clear at, of the raceways laid before it
/// too (one over the other where routes cross, Q6552); a piece clear of the obstacles only where
/// it crosses one stays at the lowest such tier, the crossing listed; a piece clear at none stays
/// at the first, blocked.
#[allow(clippy::too_many_arguments)]
fn seat(path: &[Vec2], tiers: &[f64], r: f64, field: &Field, upf: f64, skip: &[Handle], own: &str, rl: &RouteRules) -> Leg {
    let mut leg = Leg { pts: path.to_vec(), ..Leg::default() };
    let first = tiers.first().copied().unwrap_or(0.0);
    // Its end boxes, where raceways meet.
    let ends: Vec<Vec2> = path.first().into_iter().chain(path.last()).copied().collect();
    let meet = rl.route.box_meet(upf);
    // The height the path stands at before each piece: its rise from the lowest tier at its
    // start, then the piece before's.
    let mut prev = first;
    for (k, w) in path.windows(2).enumerate() {
        let [a, b] = w else { continue };
        // Clear of the obstacles, and through the framing only where its web may be bored.
        let clear = |z: &f64| field.hit(*a, *b, *z, r, upf, skip, rl).is_none() && field.framing(*a, *b, *z, r, upf, rl).is_ok();
        // Its change of tier at its start (and its drop to the lowest tier at the path's end)
        // never through a framing member's depth (Q6631): a tier that needs one is taken only
        // where no other is clear.
        let from = prev;
        let steps =
            |z: &f64| field.framing_column(*a, from, *z, r).is_none() && (k + 2 != path.len() || field.framing_column(*b, *z, first, r).is_none());
        // Its rise from the lowest tier at its first box and its drop into its last: never
        // through a raceway running over the box.
        let column = |q: Option<&Vec2>, z: f64| q.and_then(|q| field.column_crosses_laid(*q, first, z, r, meet, true, own, upf, rl));
        let crosses = |z: f64| {
            field
                .crosses_laid(*a, *b, z, r, &ends, meet, own, upf, rl)
                .or_else(|| if k == 0 { column(path.first(), z) } else { None })
                .or_else(|| if k + 2 == path.len() { column(path.last(), z) } else { None })
        };
        let apart = |z: &f64| crosses(*z).is_none();
        let crossing = || tiers.iter().copied().find(clear).map(|z| (z, crosses(z)));
        // The framing's rules before another raceway's crossing (a crossing is listed for the
        // field to offset; a member is never bored through its depth).
        let stepped = || {
            tiers
                .iter()
                .copied()
                .find(|z| clear(z) && apart(z) && steps(z))
                .map(|z| (z, None))
                .or_else(|| tiers.iter().copied().find(|z| clear(z) && steps(z)).map(|z| (z, crosses(z))))
        };
        let seated = stepped().or_else(|| tiers.iter().copied().find(|z| clear(z) && apart(z)).map(|z| (z, None))).or_else(crossing);
        prev = seated.as_ref().map_or(first, |(z, _)| *z);
        match seated {
            Some((z, crossed)) => {
                leg.through += usize::from(!steps(&z));
                leg.crossings.extend(crossed.map(|c| Crossing { piece: k, ..c }));
                // A pass through a truss's open web bores nothing: only bored holes are labor
                // (Q6314: counted, a top floor's runs went round the trusses' ends, past the walls).
                leg.holes += field.framing(*a, *b, z, r, upf, rl).map_or(0, |h| h.iter().filter(|h| h.dia_in > 0.0).count());
                leg.z.push(z);
            }
            None => {
                leg.z.push(first);
                if field.hit(*a, *b, first, r, upf, skip, rl).is_none()
                    && let Err((i, why)) = field.framing(*a, *b, first, r, upf, rl)
                {
                    let at = field.obs.get(i).map_or((*a + *b) * 0.5, |o| {
                        let c = Vec2::new((o.lo.x + o.hi.x) / 2.0, (o.lo.y + o.hi.y) / 2.0);
                        let (dx, dy) = (b.x - a.x, b.y - a.y);
                        let l2 = dx * dx + dy * dy;
                        let t = if l2 > 0.0 { (((c.x - a.x) * dx + (c.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                        Vec2::new(a.x + t * dx, a.y + t * dy)
                    });
                    leg.blocked.push(Blocked { obstacle: i, at: Vec3::new(at.x, at.y, first), z: first, why });
                } else if let Some(i) = field.hit(*a, *b, first, r, upf, skip, rl) {
                    let at = field.obs.get(i).map_or((*a + *b) * 0.5, |o| {
                        // The point on the piece nearest the obstacle's centre.
                        let c = Vec2::new((o.lo.x + o.hi.x) / 2.0, (o.lo.y + o.hi.y) / 2.0);
                        let (dx, dy) = (b.x - a.x, b.y - a.y);
                        let l2 = dx * dx + dy * dy;
                        let t = if l2 > 0.0 { (((c.x - a.x) * dx + (c.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                        Vec2::new(a.x + t * dx, a.y + t * dy)
                    });
                    leg.blocked.push(Blocked { obstacle: i, at: Vec3::new(at.x, at.y, first), z: first, why: "" });
                }
            }
        }
    }
    leg
}

/// How high a level's routing tiers go through the framing over it (`floor` and `storey_top` the
/// level's floor and top; `bottom`, `top` the members' lowest bottom and top; `keep` what the
/// rules keep clear under their top): up to `top - keep`, for the floor above's joists within
/// the storey's height and for the roof's trusses bearing on its walls, which stand wholly
/// above it (Q6314: a top floor's runs were kept under the trusses' bottom chords, so every run
/// across them was blocked and went round their ends, past the walls). `None`: the framing is
/// not over the level.
pub(crate) fn framing_tier_top(floor: f64, storey_top: f64, bottom: f64, top: f64, keep: f64, upf: f64) -> Option<f64> {
    let z = top - keep;
    let over = z < storey_top + upf || (bottom >= floor && bottom < storey_top + upf);
    (z.is_finite() && z > floor && over).then_some(z)
}

/// The best square route from `a` to `b`: fewest blocked pieces, then shortest (bends cost).
pub(crate) fn route_leg(a: Vec2, b: Vec2, tiers: &[f64], r: f64, field: &Field, upf: f64, skip: &[Handle], rl: &RouteRules) -> Leg {
    route_leg_of(a, b, tiers, r, field, upf, skip, "", rl)
}

/// [`route_leg`] for a raceway carrying `own` (what it is laid as, Q6552): the raceways laid
/// before for the same are its own circuit's, one raceway where they run together.
#[allow(clippy::too_many_arguments)]
pub(crate) fn route_leg_of(a: Vec2, b: Vec2, tiers: &[f64], r: f64, field: &Field, upf: f64, skip: &[Handle], own: &str, rl: &RouteRules) -> Leg {
    let eps = upf / 96.0;
    let detour = rl.route.max_detour_ft.max(0.0) * upf;
    let bend = rl.route.bend_penalty_ft.max(0.0) * upf;
    let bore = rl.framing.hole_penalty_ft.max(0.0) * upf;
    let score = |l: &Leg| {
        let tiers_changed = l.z.windows(2).filter(|w| matches!(w, [p, q] if (p - q).abs() > 1e-9)).count() as f64;
        // Blocked pieces (and changes of tier through a framing member, Q6631) first, then
        // crossings of the raceways laid before (Q6552).
        // A piece out across the site (outside the building's footprint, Q6677) is as bad.
        (
            (l.blocked.len() + l.through + field.outside_pieces(&l.pts), l.crossings.len()),
            poly_len(&l.pts) + bend * (l.pts.len().saturating_sub(2) as f64 + tiers_changed) + bore * l.holes as f64,
        )
    };
    let mut best: Option<(((usize, usize), f64), Leg)> = None;
    // The best shape by its blocked pieces and length only, whatever raceways it crosses: where
    // the lanes beside it start from.
    let mut plain: Option<((usize, f64), Leg)> = None;
    let mut cands = shapes(a, b, detour, eps);
    // Under framing: the run along the members kept to the bays beside its ends.
    for p in [a, b] {
        if let Some((n, bays)) = field.bays_near(p, upf) {
            for c in bays {
                let (ca, cb) = (c - a.dot(n), c - b.dot(n));
                cands.push(tidy(vec![a, a + n * ca, b + n * cb, b], eps));
            }
        }
    }
    for p in cands {
        if p.len() < 2 {
            let one = Leg { pts: vec![a, b], z: vec![tiers.first().copied().unwrap_or(0.0)], ..Leg::default() };
            return one;
        }
        let leg = seat(&p, tiers, r, field, upf, skip, own, rl);
        let s = score(&leg);
        if plain.as_ref().is_none_or(|(ps, _)| s.0.0 < ps.0 || (s.0.0 == ps.0 && s.1 < ps.1 - 1e-9)) {
            plain = Some(((s.0.0, s.1), leg.clone()));
        }
        if best.as_ref().is_none_or(|(bs, _)| s.0 < bs.0 || (s.0 == bs.0 && s.1 < bs.1 - 1e-9)) {
            let clear = s.0 == (0, 0);
            best = Some((s, leg));
            // The two Ls first: a clear L is never beaten by a longer shape.
            if clear && best.as_ref().is_some_and(|(s, _)| s.1 <= manhattan(a, b) + bend + 1e-9) {
                break;
            }
        }
    }
    // The shortest shape crossing a raceway laid before at every tier (alongside it, or every
    // tier taken): its crossing piece beside it instead, a lane over at a time (Q6552: side by
    // side, as the field runs parallel raceways), while that leaves fewer; taken where that
    // beats the best shape.
    let lane = 2.0 * r + rl.clearance_in("conduit") / 12.0 * upf + upf / 48.0;
    let mut moved = plain.map(|(_, l)| (score(&l), l)).filter(|(_, l)| !l.crossings.is_empty());
    for _ in 0..MAX_SHIFTS {
        let Some((ms, ml)) = moved.as_ref() else { break };
        if ml.crossings.is_empty() {
            break;
        }
        let mut pieces: Vec<usize> = ml.crossings.iter().map(|c| c.piece).collect();
        pieces.dedup();
        let base = ml.pts.clone();
        let ms = *ms;
        let mut better: Option<(((usize, usize), f64), Leg)> = None;
        'piece: for k in pieces {
            for n in 1..=MAX_LANES {
                for side in [1.0, -1.0] {
                    let Some(p) = shifted(&base, k, lane * n as f64 * side, eps) else { continue };
                    let leg = seat(&p, tiers, r, field, upf, skip, own, rl);
                    let s = score(&leg);
                    if s.0 < ms.0 && better.as_ref().is_none_or(|(b, _)| s.0 < b.0 || (s.0 == b.0 && s.1 < b.1 - 1e-9)) {
                        better = Some((s, leg));
                    }
                }
                if better.is_some() {
                    break 'piece;
                }
            }
        }
        match better {
            Some(b) => moved = Some(b),
            None => break,
        }
    }
    if let Some((ms, ml)) = moved
        && best.as_ref().is_none_or(|(bs, _)| ms.0 < bs.0 || (ms.0 == bs.0 && ms.1 < bs.1 - 1e-9))
    {
        best = Some((ms, ml));
    }
    best.map(|(_, l)| l).unwrap_or_default()
}

/// The most crossings a leg's lanes are moved for (Q6552).
const MAX_SHIFTS: usize = 6;
/// The most lanes over a piece is moved, each side.
const MAX_LANES: usize = 4;

/// `path` with its piece `k` moved `by` across itself (left of its way, sheet units), square:
/// an inner piece moves with the ends of the pieces beside it; an end piece jogs out of its end
/// and back. None for a point piece or one that isn't square.
fn shifted(path: &[Vec2], k: usize, by: f64, eps: f64) -> Option<Vec<Vec2>> {
    let (a, b) = (*path.get(k)?, *path.get(k + 1)?);
    let d = b - a;
    let len = d.len();
    if !(len > eps && by.is_finite()) || (d.x.abs() > eps && d.y.abs() > eps) {
        return None;
    }
    let n = Vec2::new(-d.y / len, d.x / len) * by;
    let mut out: Vec<Vec2> = path.get(..k)?.to_vec();
    if k == 0 {
        out.push(a);
    }
    out.push(a + n);
    out.push(b + n);
    if k + 2 >= path.len() {
        out.push(b);
    }
    out.extend(path.get(k + 2..).into_iter().flatten().copied());
    let out = tidy(out, eps);
    // Square still: an inner piece's neighbours run across it.
    let square = out.windows(2).all(|w| matches!(w, [p, q] if (p.x - q.x).abs() <= eps || (p.y - q.y).abs() <= eps));
    (square && out.len() >= 2).then_some(out)
}

/// A rectilinear spanning tree over `pts` (Prim, square distance) as an electrician chains the
/// boxes: the root (where the homerun lands) takes one joint, every other box at most two (a
/// box in, a box out), so no box collects more raceways than its fill allows. Its joints, from
/// `root`.
pub(crate) fn spanning_tree(pts: &[Vec2], root: usize) -> Vec<(usize, usize)> {
    branch_tree(pts, &[], root, 1, 2, 0.0)
}

/// A rectilinear tree over `pts` from `root` whose root takes up to `root_joints` joints and
/// every other box up to `box_joints` (one in, the rest out), each next box joined where it adds
/// the least `weight` × its way back to the root along the tree plus the joint itself (Prim
/// to Dijkstra: weight 0 the least raceway, a chain where every box takes two; 1 each box's
/// shortest way back). `rise`: each box's drop from the ceiling space (sheet units; none: 0),
/// which every joint at it adds. Its joints, from `root` (Q6340).
pub(crate) fn branch_tree(pts: &[Vec2], rise: &[f64], root: usize, root_joints: usize, box_joints: usize, weight: f64) -> Vec<(usize, usize)> {
    let n = pts.len();
    if n < 2 || root >= n || n > 20_000 {
        return Vec::new();
    }
    let weight = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 };
    let cap = |i: usize| if i == root { root_joints.max(1) } else { box_joints.max(2) };
    // Each box's way back to the root along the tree.
    let mut back = vec![0.0_f64; n];
    let up = |i: usize| rise.get(i).copied().filter(|r| r.is_finite() && *r > 0.0).unwrap_or(0.0);
    let mut inside = vec![false; n];
    let mut degree = vec![0usize; n];
    if let Some(r) = inside.get_mut(root) {
        *r = true;
    }
    let mut members = vec![root];
    let mut out = Vec::new();
    for _ in 1..n {
        // The nearest box outside to a box inside that can still take a joint.
        let mut best: Option<(f64, usize, usize)> = None;
        for &f in &members {
            if degree.get(f).copied().unwrap_or(usize::MAX) >= cap(f) {
                continue;
            }
            let Some(pf) = pts.get(f) else { continue };
            for (i, p) in pts.iter().enumerate() {
                if inside.get(i).copied().unwrap_or(true) {
                    continue;
                }
                let d = manhattan(*p, *pf) + up(f) + up(i) + weight * back.get(f).copied().unwrap_or(0.0);
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, f, i));
                }
            }
        }
        let Some((_, from, next)) = best else { break };
        let way =
            back.get(from).copied().unwrap_or(0.0) + pts.get(from).zip(pts.get(next)).map_or(0.0, |(a, b)| manhattan(*a, *b)) + up(from) + up(next);
        if let Some(x) = back.get_mut(next) {
            *x = way;
        }
        for x in [from, next] {
            if let Some(dg) = degree.get_mut(x) {
                *dg += 1;
            }
        }
        if let Some(x) = inside.get_mut(next) {
            *x = true;
        }
        members.push(next);
        out.push((from, next));
    }
    out
}

// ─── Corridors ───────────────────────────────────────────────────────────────

/// A corridor's centre lane: a horizontal or vertical line through its rectangle.
#[derive(Clone, Copy, Debug)]
struct Lane {
    a: Vec2,
    b: Vec2,
    lo: Vec2,
    hi: Vec2,
}

impl Lane {
    fn of(r: &[[f64; 2]; 2]) -> Option<Lane> {
        let [p, q] = r;
        let lo = Vec2::new(p[0].min(q[0]), p[1].min(q[1]));
        let hi = Vec2::new(p[0].max(q[0]), p[1].max(q[1]));
        if !(lo.x.is_finite() && lo.y.is_finite() && hi.x.is_finite() && hi.y.is_finite()) || hi.x - lo.x <= 0.0 || hi.y - lo.y <= 0.0 {
            return None;
        }
        // A quarter of the way across: branch homeruns keep beside the centre line, where the
        // feeders and mains run.
        let (a, b) = if hi.x - lo.x >= hi.y - lo.y {
            let y = lo.y + (hi.y - lo.y) * LANE_AT;
            (Vec2::new(lo.x, y), Vec2::new(hi.x, y))
        } else {
            let x = lo.x + (hi.x - lo.x) * LANE_AT;
            (Vec2::new(x, lo.y), Vec2::new(x, hi.y))
        };
        Some(Lane { a, b, lo, hi })
    }
    fn horizontal(&self) -> bool {
        (self.a.y - self.b.y).abs() < 1e-9
    }
    /// The point on the lane nearest `p`.
    fn foot(&self, p: Vec2) -> Vec2 {
        if self.horizontal() { Vec2::new(p.x.clamp(self.a.x, self.b.x), self.a.y) } else { Vec2::new(self.a.x, p.y.clamp(self.a.y, self.b.y)) }
    }
    fn holds(&self, p: Vec2, pad: f64) -> bool {
        p.x >= self.lo.x - pad && p.x <= self.hi.x + pad && p.y >= self.lo.y - pad && p.y <= self.hi.y + pad
    }
}

/// The corridors of a level as a graph of lanes: the square path along them from `from` to `to`
/// (each joined at the nearest lane point), or none.
pub(crate) fn corridor_path(rects: &[[[f64; 2]; 2]], from: Vec2, to: Vec2, upf: f64) -> Option<Vec<Vec2>> {
    let lanes: Vec<Lane> = rects.iter().filter_map(Lane::of).take(2_000).collect();
    if lanes.is_empty() {
        return None;
    }
    let near = |p: Vec2| lanes.iter().enumerate().min_by(|a, b| a.1.foot(p).dist(p).total_cmp(&b.1.foot(p).dist(p))).map(|(i, l)| (i, l.foot(p)));
    let (la, pa) = near(from)?;
    let (lb, pb) = near(to)?;
    // Nodes: each lane's ends, its crossings with the others, and the two feet.
    let mut on: Vec<Vec<Vec2>> = lanes.iter().map(|l| vec![l.a, l.b]).collect();
    let mut links: Vec<(Vec2, Vec2)> = Vec::new();
    let pad = upf * 0.5;
    for (i, l) in lanes.iter().enumerate() {
        for (j, m) in lanes.iter().enumerate().skip(i + 1) {
            if l.horizontal() != m.horizontal() {
                let (h, v) = if l.horizontal() { (l, m) } else { (m, l) };
                let x = Vec2::new(v.a.x, h.a.y);
                if h.holds(x, pad) || v.holds(x, pad) {
                    // Crossing or reaching into each other's rectangle: a joint at the corner.
                    let (xh, xv) = (h.foot(x), v.foot(x));
                    let (ih, iv) = if l.horizontal() { (i, j) } else { (j, i) };
                    if let Some(v) = on.get_mut(ih) {
                        v.push(xh);
                    }
                    if let Some(v) = on.get_mut(iv) {
                        v.push(xv);
                    }
                    if (h.holds(x, pad) && v.holds(x, pad)) || xh.dist(xv) < 30.0 * upf {
                        links.push((xh, x));
                        links.push((x, xv));
                    }
                }
            } else {
                // Side by side: joined where their rectangles touch, by a square jog.
                let touch = l.lo.x <= m.hi.x + pad && m.lo.x <= l.hi.x + pad && l.lo.y <= m.hi.y + pad && m.lo.y <= l.hi.y + pad;
                if touch {
                    let mid = Vec2::new((l.lo.x.max(m.lo.x) + l.hi.x.min(m.hi.x)) / 2.0, (l.lo.y.max(m.lo.y) + l.hi.y.min(m.hi.y)) / 2.0);
                    let (fl, fm) = (l.foot(mid), m.foot(mid));
                    if let Some(v) = on.get_mut(i) {
                        v.push(fl);
                    }
                    if let Some(v) = on.get_mut(j) {
                        v.push(fm);
                    }
                    links.push((fl, fm));
                }
            }
        }
    }
    if let Some(v) = on.get_mut(la) {
        v.push(pa);
    }
    if let Some(v) = on.get_mut(lb) {
        v.push(pb);
    }
    // The graph: points (merged within a hair), edges along each lane and the links.
    let eps = upf / 24.0;
    let mut pts: Vec<Vec2> = Vec::new();
    let id = |p: Vec2, pts: &mut Vec<Vec2>| -> usize {
        if let Some(i) = pts.iter().position(|q| q.dist(p) <= eps) {
            return i;
        }
        pts.push(p);
        pts.len() - 1
    };
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for (k, list) in on.iter_mut().enumerate() {
        let horiz = lanes.get(k).is_some_and(Lane::horizontal);
        list.sort_by(|a, b| if horiz { a.x.total_cmp(&b.x) } else { a.y.total_cmp(&b.y) });
        let ids: Vec<usize> = list.iter().map(|p| id(*p, &mut pts)).collect();
        for w in ids.windows(2) {
            if let [a, b] = w
                && a != b
            {
                edges.push((*a, *b));
            }
        }
    }
    for (p, q) in &links {
        let (a, b) = (id(*p, &mut pts), id(*q, &mut pts));
        if a != b {
            edges.push((a, b));
        }
    }
    if pts.len() > 20_000 {
        return None;
    }
    let (s, t) = (id(pa, &mut pts), id(pb, &mut pts));
    let n = pts.len();
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for (a, b) in edges {
        let (Some(p), Some(q)) = (pts.get(a), pts.get(b)) else { continue };
        let w = manhattan(*p, *q);
        if let Some(v) = adj.get_mut(a) {
            v.push((b, w));
        }
        if let Some(v) = adj.get_mut(b) {
            v.push((a, w));
        }
    }
    // Dijkstra (small graphs: a plain scan).
    let mut dist = vec![f64::INFINITY; n];
    let mut prev = vec![usize::MAX; n];
    let mut done = vec![false; n];
    if let Some(x) = dist.get_mut(s) {
        *x = 0.0;
    }
    for _ in 0..n {
        let Some((u, du)) = dist
            .iter()
            .copied()
            .enumerate()
            .filter(|(i, d)| !done.get(*i).copied().unwrap_or(true) && d.is_finite())
            .min_by(|a, b| a.1.total_cmp(&b.1))
        else {
            break;
        };
        if let Some(x) = done.get_mut(u) {
            *x = true;
        }
        if u == t {
            break;
        }
        for &(v, w) in adj.get(u).into_iter().flatten() {
            if du + w < dist.get(v).copied().unwrap_or(0.0) {
                if let Some(x) = dist.get_mut(v) {
                    *x = du + w;
                }
                if let Some(x) = prev.get_mut(v) {
                    *x = u;
                }
            }
        }
    }
    if !dist.get(t).is_some_and(|d| d.is_finite()) {
        return None;
    }
    let mut path = vec![t];
    let mut u = t;
    while u != s && path.len() <= n {
        u = prev.get(u).copied().unwrap_or(usize::MAX);
        if u == usize::MAX {
            return None;
        }
        path.push(u);
    }
    path.reverse();
    // Square: a link that is a diagonal (it can't be by construction) gets its corner.
    let mut out: Vec<Vec2> = vec![from];
    let mut last = from;
    for p in path.into_iter().filter_map(|i| pts.get(i).copied()) {
        if (p.x - last.x).abs() > eps && (p.y - last.y).abs() > eps {
            out.push(Vec2::new(p.x, last.y));
        }
        out.push(p);
        last = p;
    }
    if (to.x - last.x).abs() > eps && (to.y - last.y).abs() > eps {
        out.push(Vec2::new(to.x, last.y));
    }
    out.push(to);
    Some(tidy(out, eps))
}

// ─── Code checks ─────────────────────────────────────────────────────────────

/// One conductor group of a makeup: count, size (`12`, `1/0`), ground.
type Part = (u32, String, bool);

pub(crate) fn makeup_text(parts: &[Part]) -> String {
    parts.iter().map(|(n, s, g)| format!("{n}#{s}{}", if *g { "G" } else { "" })).collect::<Vec<_>>().join(" + ")
}

/// The next larger conductor size (`12` → `10`), or the same at the table's end.
fn larger(size: &str, rl: &RouteRules) -> String {
    let s = &rl.vdrop.sizes;
    s.iter().position(|x| x == size).and_then(|i| s.get(i + 1)).cloned().unwrap_or_else(|| size.to_string())
}

/// The smallest raceway of `material` whose fill holds `parts` (NEC Ch. 9), at least `min_in`:
/// its trade size, the conductors' area and the allowed area. None: no size in the table holds it.
pub(crate) fn fill_size(parts: &[Part], material: &str, min_in: f64, rl: &RouteRules) -> Option<(f64, f64, f64)> {
    let count: u32 = parts.iter().fold(0u32, |s, p| s.saturating_add(p.0));
    let area: f64 = parts.iter().map(|(n, s, _)| f64::from(*n) * rl.fill.wire_sq_in.get(s).copied().unwrap_or(0.0133)).sum();
    let pct = match count {
        0 | 1 => rl.fill.one_pct,
        2 => rl.fill.two_pct,
        _ => rl.fill.over_two_pct,
    } / 100.0;
    let table = rl.fill.area_sq_in.get(material).or_else(|| rl.fill.area_sq_in.get("EMT"))?;
    table.iter().filter(|[t, _]| *t + 1e-9 >= min_in).find(|[_, a]| a * pct + 1e-12 >= area).map(|[t, a]| (*t, area, a * pct))
}

/// The NEC 310.15(C)(1) factor for `ccc` current-carrying conductors in one raceway.
pub(crate) fn adjustment(ccc: u32, rl: &RouteRules) -> f64 {
    let n = f64::from(ccc);
    rl.derate.factors.iter().find(|[lo, hi, _]| n >= *lo && n <= *hi).map_or(1.0, |f| f[2])
}

/// A conductor's allowed current in a raceway with `ccc` current-carrying conductors: the 90 °C
/// column adjusted, never above the 75 °C column (terminations) or 240.4(D).
pub(crate) fn allowed_a(size: &str, ccc: u32, rl: &RouteRules) -> f64 {
    let f = adjustment(ccc, rl);
    let a90 = rl.derate.amp_90c.get(size).copied().unwrap_or(0.0) * f;
    let a75 = rl.derate.amp_75c.get(size).copied().unwrap_or(0.0);
    let small = rl.derate.small_conductor_max_a.get(size).copied().unwrap_or(f64::INFINITY);
    a90.min(a75).min(small)
}

/// The voltage drop in percent over `ft` one way at `amps` on copper `size`.
pub(crate) fn vdrop_pct(size: &str, ft: f64, amps: f64, volts: f64, rl: &RouteRules) -> Option<f64> {
    let cm = rl.vdrop.cmil.get(size).copied().filter(|c| *c > 0.0)?;
    (volts > 0.0).then(|| 2.0 * rl.vdrop.k_copper * amps * ft / cm / volts * 100.0)
}

/// The conductor size a homerun of `ft` needs: the legend's band, else the voltage drop.
pub(crate) fn size_for_length(ft: f64, amps: f64, volts: f64, table: &[(f64, String)], rl: &RouteRules) -> Option<(String, String)> {
    if let Some((hi, s)) = table.iter().find(|(hi, _)| ft <= *hi + 1e-9) {
        return Some((s.clone(), format!("legend: up to {hi:.0} ft #{s}")));
    }
    if let Some((hi, s)) = table.last() {
        return Some((s.clone(), format!("legend: over its last band ({hi:.0} ft), its largest size #{s}; the engineer confirms")));
    }
    rl.vdrop
        .sizes
        .iter()
        .filter(|s| rl.vdrop.cmil.contains_key(*s))
        .find(|s| vdrop_pct(s, ft, amps, volts, rl).is_some_and(|v| v <= rl.vdrop.max_pct))
        .map(|s| {
            let v = vdrop_pct(s, ft, amps, volts, rl).unwrap_or(0.0);
            (s.clone(), format!("computed: {ft:.0} ft at {amps:.0} A, {volts:.0} V: {v:.1}% on #{s} ({})", rl.vdrop.source))
        })
}

/// The breaker a wire-length table is read at: the circuit's, else the rules' usual branch
/// breaker (said in the reason).
fn table_breaker(trip: Option<f64>, rl: &RouteRules) -> (f64, String) {
    match trip.filter(|t| t.is_finite() && *t > 0.0) {
        Some(a) => (a, String::new()),
        None => (rl.vdrop.breaker_a, format!("; its breaker not read: the usual {} A branch breaker ({})", rl.vdrop.breaker_a, rl.vdrop.source)),
    }
}

/// The conductor the documents' wire-length tables ask for a circuit `ft` long (Q6340): the
/// first table with a row for the circuit (its breaker, at `volts`), the size of its band; past
/// the table's reach, the larger of its largest size and the voltage drop at `amps` (the
/// engineer confirms). None: no table has the circuit's row (the voltage drop decides).
pub(crate) fn table_size(
    tables: &[super::wiretable::LengthTable],
    ft: f64,
    trip: Option<f64>,
    volts: f64,
    amps: f64,
    rl: &RouteRules,
) -> Option<(String, String)> {
    let (a, note) = table_breaker(trip, rl);
    let sizes = &rl.vdrop.sizes;
    let order = |s: &str| sizes.iter().position(|x| x == s);
    for t in tables {
        match t.need(ft, Some(a), Some(volts), sizes) {
            super::wiretable::Need::Size(n, band) => {
                return Some((n, format!("{}: {band}, the circuit {ft:.0} ft{note}", t.cite())));
            }
            super::wiretable::Need::Beyond(w) => {
                let big = t.largest(Some(a), Some(volts), sizes);
                let calc = size_for_length(ft, amps, volts, &[], rl);
                let pick = match (big, calc) {
                    (Some(b), Some((c, _))) => {
                        if order(&c) > order(&b) {
                            c
                        } else {
                            b
                        }
                    }
                    (Some(b), None) => b,
                    (None, Some((c, _))) => c,
                    (None, None) => continue,
                };
                return Some((
                    pick.clone(),
                    format!(
                        "{}: the circuit {ft:.0} ft is past its reach ({w}): #{pick}, the larger of its largest size and the voltage drop ({}); the engineer confirms{note}",
                        t.cite(),
                        rl.vdrop.source
                    ),
                ));
            }
            super::wiretable::Need::NotCovered(_) => {}
        }
    }
    None
}

/// How far a circuit may run on `size` before it needs a larger one (feet), and by what: the
/// first wire-length table with its row, else the voltage drop at `amps` on `sup` (Q6340).
pub(crate) fn reach_ft(
    size: &str,
    tables: &[super::wiretable::LengthTable],
    trip: Option<f64>,
    sup: &size::Supply,
    amps: f64,
    rl: &RouteRules,
) -> Option<(f64, String)> {
    let (a, _) = table_breaker(trip, rl);
    for t in tables {
        if !matches!(t.need(0.0, Some(a), Some(sup.volts), &rl.vdrop.sizes), super::wiretable::Need::NotCovered(_)) {
            return t.reach(size, Some(a), Some(sup.volts), &rl.vdrop.sizes).map(|r| (r, t.cite()));
        }
    }
    let cm = rl.vdrop.cmil.get(size).copied().filter(|c| *c > 0.0)?;
    let per_ft = sup.factor * rl.vdrop.k_copper * amps / cm / sup.volts.max(1.0) * 100.0;
    (per_ft.is_finite() && per_ft > 0.0).then(|| (rl.vdrop.max_pct / per_ft, rl.vdrop.source.clone()))
}

/// Box fill (NEC 314.16(B)): the volume `conductors` (each entering the box) and a device yoke
/// need, with the grounds counted once.
pub(crate) fn box_volume(conductors: &[(u32, String)], grounds: bool, yoke: bool, rl: &RouteRules) -> f64 {
    let vol = |s: &str| rl.box_fill.cu_in.get(s).copied().unwrap_or(2.25);
    let largest = conductors.iter().map(|(_, s)| vol(s)).fold(0.0, f64::max);
    let mut v: f64 = conductors.iter().map(|(n, s)| f64::from(*n) * vol(s)).sum();
    if grounds {
        v += rl.box_fill.grounds * largest;
    }
    if yoke {
        v += rl.box_fill.yoke * largest;
    }
    v
}

// ─── The model's side ────────────────────────────────────────────────────────

/// A device as the router sees it.
#[derive(Clone, Debug)]
struct Dev {
    handle: Handle,
    level: String,
    circuit: String,
    kind: String,
    room: String,
    at: Vec2,
    /// The top of its box (where a conduit enters), sheet units.
    top: f64,
    /// Its face's outward direction (a wall device).
    face: Option<Vec2>,
    /// Where its raceway may rise in the wall behind it, best first ([`across_wall`], Q6867):
    /// none for a device in no wall (or in a room marked exposed).
    across: Vec<Vec2>,
    yoke: bool,
    /// What it controls (a switch's or sensor's luminaires), by handle.
    controls: Vec<Handle>,
    /// A switch (its box takes the switch loop) and its travelers: 0 single-pole, 1 3-way, 2 4-way.
    switch: bool,
    ways: u8,
    /// A unit's own connection (`receptacle_for`: a receptacle its keynote puts under the unit):
    /// that unit is no obstacle to its raceway at it.
    unit_connection: bool,
    /// A box set in the floor (`mounting` floor, a floor box by its kind or type).
    floor_box: bool,
    /// The equipment it is the connection of (Q6624, [`super::equipdisc`]: its handle) and its
    /// own middle height: the circuit goes on from it to the equipment's terminal box.
    serves: Option<(Handle, f64)>,
}

/// The devices a switch or sensor controls: its `controls` (their handles).
pub(crate) fn controls_of(ps: &props::Props) -> Vec<Handle> {
    ps.get("controls")
        .map(Prop::text)
        .unwrap_or_default()
        .split([',', ' ', ';'])
        .filter_map(|h| u64::from_str_radix(h.trim(), 16).ok())
        .filter(|h| *h != 0)
        .take(MAX_CONTROLS)
        .map(Handle)
        .collect()
}

/// The circuit of a device the prints give none, from what it controls (a switch's leg): the
/// circuit most of them are on, the first named breaking a tie.
pub(crate) fn controlled_circuit(controls: &[Handle], circuit_of: &HashMap<Handle, String>) -> Option<String> {
    let mut votes: Vec<(String, usize)> = Vec::new();
    for c in controls.iter().filter_map(|h| circuit_of.get(h)) {
        match votes.iter_mut().find(|v| v.0.eq_ignore_ascii_case(c)) {
            Some(v) => v.1 += 1,
            None => votes.push((c.trim().to_string(), 1)),
        }
    }
    let most = votes.iter().map(|v| v.1).max()?;
    votes.into_iter().find(|v| v.1 == most).map(|v| v.0)
}

/// A cable's leg between two boxes in the walls of one room (Q6200): up from the lower box to
/// the rules' height over the higher one, through the studs along its wall (round the corner
/// onto the other's wall when they are on two walls), and down into the other box; plan points
/// and each segment's height above `floor` (feet), as the routed runs carry them. None when the
/// boxes are not both in a wall of the same room, face away from each other (opposite walls:
/// the cable goes over the ceiling), or are farther apart along the walls than the rules allow.
pub(crate) fn stud_path(
    a: (Vec2, f64, Option<Vec2>, &str),
    b: (Vec2, f64, Option<Vec2>, &str),
    floor: f64,
    upf: f64,
    rl: &RouteRules,
) -> Option<(Vec<[f64; 2]>, Vec<f64>)> {
    let ((pa, ta, fa, ra), (pb, tb, fb, rb)) = (a, b);
    let (fa, fb) = (fa?, fb?);
    if ra.trim().is_empty() || !ra.trim().eq_ignore_ascii_case(rb.trim()) || fa.dot(fb) < -0.5 {
        return None;
    }
    let tol = upf / 96.0;
    // Along its wall, then onto the other's: the corner where they meet (none on one wall).
    let along = Vec2::new(-fa.y, fa.x);
    let corner = if fa.dot(fb) > 0.9 {
        let off = (pb - pa).dot(fa);
        // Parallel faces a little apart (a jog in the wall): across at the jog.
        (off.abs() > tol).then(|| pa + along * (pb - pa).dot(along))
    } else {
        // Two walls: along `a`'s to the line of `b`'s.
        Some(pa + along * (pb - pa).dot(along))
    };
    let mut plan = vec![pa];
    plan.extend(corner.filter(|c| c.dist(pa) > tol && c.dist(pb) > tol));
    plan.push(pb);
    let flat = poly_len(&plan);
    if !(flat.is_finite() && flat <= rl.cable.in_wall_max_ft.max(0.0) * upf) {
        return None;
    }
    let z = ta.max(tb) + rl.cable.above_box_in.max(0.0) / 12.0 * upf;
    let mut pts = vec![[pa.x, pa.y]];
    let mut bot = vec![(ta - floor) / upf];
    pts.extend(plan.iter().map(|p| [p.x, p.y]));
    bot.extend(std::iter::repeat_n((z - floor) / upf, plan.len().saturating_sub(1)));
    pts.push([pb.x, pb.y]);
    bot.push((tb - floor) / upf);
    Some((pts, bot))
}

/// The middle of the built wall a wall box at `p` (its face's outward direction `f`) is set in,
/// at height `z`, on the line through the box square to the wall: where a run along the wall
/// bores the studs, the hole rules' edge distance kept on both sides (framing.json `wood_stud`;
/// Q6622: runs along the wall at the box's line bored the studs at their face). None: no built
/// wall of `level` there, or one thicker than a few feet.
pub(crate) fn wall_middle(walls: &[super::propfill::WallPiece], level: &str, p: Vec2, f: Vec2, z: f64, upf: f64) -> Option<Vec2> {
    wall_span_at(walls, level, p, f, z, upf).map(|(a, b)| (a + b) * 0.5)
}

/// The built wall `p` is in (see [`wall_middle`]): where the line through `p` square to the wall
/// (`f`) meets its two faces, the `f` side first.
fn wall_span_at(walls: &[super::propfill::WallPiece], level: &str, p: Vec2, f: Vec2, z: f64, upf: f64) -> Option<(Vec2, Vec2)> {
    let fl = f.len();
    if !(p.is_finite() && fl.is_finite() && fl > 1e-9 && z.is_finite()) {
        return None;
    }
    let f = f * (1.0 / fl);
    let reach = 3.0 * upf;
    for (lv, _, hull, zr) in walls {
        if !lv.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(level)) || z < zr[0] - 1e-6 || z > zr[1] + 1e-6 || hull.len() < 3 {
            continue;
        }
        let (lo, hi) = hull.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), q| {
            (Vec2::new(lo.x.min(q.x), lo.y.min(q.y)), Vec2::new(hi.x.max(q.x), hi.y.max(q.y)))
        });
        if p.x < lo.x - 1e-6 || p.x > hi.x + 1e-6 || p.y < lo.y - 1e-6 || p.y > hi.y + 1e-6 || !cadaddy_geom::point_in_polygon(hull, p) {
            continue;
        }
        // Where the line through the box square to the wall leaves it, each side.
        let (mut ahead, mut behind) = (f64::INFINITY, f64::NEG_INFINITY);
        for (k, q0) in hull.iter().enumerate() {
            let Some(q1) = hull.get((k + 1) % hull.len()) else { continue };
            let e = *q1 - *q0;
            let den = f.x * e.y - f.y * e.x;
            if den.abs() < 1e-12 {
                continue;
            }
            let w = *q0 - p;
            let s = (w.x * e.y - w.y * e.x) / den;
            let t = (w.x * f.y - w.y * f.x) / den;
            if (-1e-9..=1.0 + 1e-9).contains(&t) && s.is_finite() {
                if s >= 0.0 {
                    ahead = ahead.min(s);
                } else {
                    behind = behind.max(s);
                }
            }
        }
        if ahead.is_finite() && behind.is_finite() && ahead - behind <= reach {
            return Some((p + f * ahead, p + f * behind));
        }
    }
    None
}

/// The wall behind a wall device at `p` (its face's outward direction `f`) at height `z`
/// (Q6867): where the line square to the face meets the wall's two faces, the device's face
/// first — [`wall_middle`]'s wall where `p` is in a wall's body already, else the first wall that
/// line meets going back from `p` within `reach` (a device whose body stands on the face: a
/// sconce, an exit sign). Its middle is where the device's drop runs. None: no wall of `level`
/// there at that height, or one thicker than a few feet.
pub(crate) fn wall_span_behind(
    walls: &[super::propfill::WallPiece],
    level: &str,
    p: Vec2,
    f: Vec2,
    z: f64,
    reach: f64,
    upf: f64,
) -> Option<(Vec2, Vec2)> {
    if let Some(span) = wall_span_at(walls, level, p, f, z, upf) {
        return Some(span);
    }
    let fl = f.len();
    if !(p.is_finite() && fl.is_finite() && fl > 1e-9 && z.is_finite() && reach.is_finite() && reach > 0.0) {
        return None;
    }
    let back = f * (-1.0 / fl);
    let thick = 3.0 * upf;
    let mut best: Option<(f64, f64)> = None;
    for (lv, _, hull, zr) in walls {
        if !lv.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(level)) || z < zr[0] - 1e-6 || z > zr[1] + 1e-6 || hull.len() < 3 {
            continue;
        }
        // Where the line back from the device crosses the hull's edges, nearest first.
        let mut hits: Vec<f64> = Vec::new();
        for (k, q0) in hull.iter().enumerate().take(4096) {
            let Some(q1) = hull.get((k + 1) % hull.len()) else { continue };
            let e = *q1 - *q0;
            let den = back.x * e.y - back.y * e.x;
            if den.abs() < 1e-12 {
                continue;
            }
            let w = *q0 - p;
            let s = (w.x * e.y - w.y * e.x) / den;
            let t = (w.x * back.y - w.y * back.x) / den;
            if (-1e-9..=1.0 + 1e-9).contains(&t) && s.is_finite() && s >= -1e-9 {
                hits.push(s);
            }
        }
        hits.sort_by(f64::total_cmp);
        hits.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let (Some(&s_in), Some(&s_out)) = (hits.first(), hits.get(1)) else { continue };
        if s_in > reach || s_out - s_in > thick || s_out - s_in < 1e-6 {
            continue;
        }
        if best.is_none_or(|(b, _)| s_in < b) {
            best = Some((s_in, s_out));
        }
    }
    best.map(|(a, b)| (p + back * a, p + back * b))
}

/// Where a wall device's raceway may rise in the wall behind it (Q6867), best first: the wall's
/// middle (`span`: its two faces on the line square to the device), then every inch across it
/// toward either face, an inch of the wall kept each side (the stud's edge, the top plate's).
pub(crate) fn across_wall(span: (Vec2, Vec2), upf: f64) -> Vec<Vec2> {
    let (a, b) = span;
    let len = a.dist(b);
    let inch = upf / 12.0;
    let mid = (a + b) * 0.5;
    if !(len.is_finite() && len > 1e-9) {
        return vec![mid];
    }
    let u = (a - mid) * (1.0 / (len / 2.0));
    let room = (len / 2.0 - inch).max(0.0);
    let mut out = vec![mid];
    let mut k = 1.0;
    while k * inch <= room + 1e-9 && out.len() < 16 {
        out.push(mid + u * (k * inch));
        out.push(mid - u * (k * inch));
        k += 1.0;
    }
    out
}

/// [`rise_point_under`] for a wall device rising in the wall behind it (Q6867): from the first
/// of `across` (its places across the wall, [`across_wall`]) whose column is clear straight up;
/// none: from `at`, along the wall as before.
#[allow(clippy::too_many_arguments)]
fn rise_across(
    across: &[Vec2],
    at: Vec2,
    top: f64,
    face: Option<Vec2>,
    z0: f64,
    r: f64,
    field: &Field,
    upf: f64,
    skip: &[Handle],
    under: &[Handle],
    own: &str,
    rl: &RouteRules,
) -> (Vec2, f64, Option<usize>) {
    let tiny = upf / 96.0;
    for c in across.iter().take(16) {
        let found = rise_point_under(*c, top, face, z0, r, field, upf, skip, under, own, rl);
        if found.2.is_none() && found.0.dist(*c) <= tiny {
            return found;
        }
    }
    rise_point_under(at, top, face, z0, r, field, upf, skip, under, own, rl)
}

/// Whether an in-wall leg on `level` (plan points `pts`, each segment's height `bot` over `floor`,
/// feet) runs inside the built walls' bodies all the way (Q6867): every stretch along it, looked
/// at every 3 in, in a wall standing at its height. A level with no built walls holds any leg
/// (nothing to judge it by).
pub(crate) fn in_wall_bodies(walls: &[super::propfill::WallPiece], level: &str, pts: &[[f64; 2]], bot: &[f64], floor: f64, upf: f64) -> bool {
    let tol = upf / 96.0;
    let mine: Vec<&super::propfill::WallPiece> =
        walls.iter().filter(|(lv, _, hull, _)| hull.len() >= 3 && lv.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(level))).collect();
    if mine.is_empty() {
        return true;
    }
    let held = |p: Vec2, z: f64| {
        mine.iter().any(|(_, _, hull, zr)| {
            z >= zr[0] - tol
                && z <= zr[1] + tol
                && (cadaddy_geom::point_in_polygon(hull, p)
                    || hull.iter().enumerate().any(|(k, a)| hull.get((k + 1) % hull.len()).is_some_and(|b| seg_dist(p, *a, *b) <= tol)))
        })
    };
    let step = (upf / 4.0).max(1e-6);
    let mut looked = 0usize;
    for (k, w) in pts.windows(2).enumerate().take(256) {
        let [a, b] = w else { continue };
        let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
        let len = a.dist(b);
        if !len.is_finite() || len <= tol {
            continue;
        }
        let z = floor + bot.get(k).copied().unwrap_or(0.0) * upf;
        let n = (len / step).ceil().clamp(1.0, 400.0) as usize;
        for i in 0..=n {
            looked += 1;
            if looked > 4096 {
                return true;
            }
            if !held(a + (b - a) * (i as f64 / n as f64), z) {
                return false;
            }
        }
    }
    true
}

/// An in-wall leg (`pts` from box `a` to box `b`: its first and last points the boxes', each
/// twice, its pieces between them along the walls at their heights `bot`) moved to its walls'
/// middle (`ma`, `mb`: the boxes' points there, square to their faces `fa`, `fb`): out of each
/// box straight up, across into the middle at the run's height, along the middle and back across
/// into the other box. Unchanged where either box has no wall middle, or the leg is no in-wall
/// leg of that shape.
pub(crate) fn through_wall_middle(
    pts: &[[f64; 2]],
    bot: &[f64],
    (ma, fa): (Option<Vec2>, Option<Vec2>),
    (mb, fb): (Option<Vec2>, Option<Vec2>),
    upf: f64,
) -> Option<(Vec<[f64; 2]>, Vec<f64>)> {
    let (ma, mb, fa, fb) = (ma?, mb?, fa?, fb?);
    let n = pts.len();
    if n < 4 || bot.len() + 1 != n {
        return None;
    }
    let pt = |i: usize| pts.get(i).map(|p| Vec2::new(p[0], p[1]));
    let (a, a2, b2, b) = (pt(0)?, pt(1)?, pt(n - 2)?, pt(n - 1)?);
    let tol = upf / 96.0;
    if a.dist(a2) > tol || b.dist(b2) > tol {
        return None;
    }
    let (ta, z, tb) = (*bot.first()?, *bot.get(1)?, *bot.last()?);
    if ma.dist(a) <= tol && mb.dist(b) <= tol {
        return None;
    }
    // Along each wall's middle; where they meet (two walls), or the jog across between two
    // parallel middles a little apart.
    let (ua, ub) = (Vec2::new(-fa.y, fa.x), Vec2::new(-fb.y, fb.x));
    let cross = ua.x * ub.y - ua.y * ub.x;
    let corner = if cross.abs() > 0.1 {
        let w = mb - ma;
        let s = (w.x * ub.y - w.y * ub.x) / cross;
        Some(ma + ua * s)
    } else {
        let c = ma + ua * (mb - ma).dot(ua);
        (c.dist(mb) > tol).then_some(c)
    };
    let mut out = vec![a, a, ma];
    out.extend(corner.filter(|c| c.is_finite() && c.dist(ma) > tol && c.dist(mb) > tol));
    out.extend([mb, b, b]);
    let mut zs = vec![ta];
    zs.extend(std::iter::repeat_n(z, out.len() - 3));
    zs.push(tb);
    Some((out.iter().map(|p| [p.x, p.y]).collect(), zs))
}

/// A cable's leg between two boxes of a circuit fed from below (its panel on a lower storey,
/// Q6206): down from the box through the bottom plate into the floor framing (the rules' depth
/// under the floor), square across, and up into the other box; plan points and each segment's
/// height above `floor` (feet), as the routed runs carry them.
pub(crate) fn floor_path(a: (Vec2, f64), b: (Vec2, f64), floor: f64, upf: f64, rl: &RouteRules) -> (Vec<[f64; 2]>, Vec<f64>) {
    let ((pa, ta), (pb, tb)) = (a, b);
    let zp = -rl.cable.below_floor_in.max(0.0) / 12.0;
    let corner = Vec2::new(pb.x, pa.y);
    let mut pts = vec![[pa.x, pa.y], [pa.x, pa.y]];
    let mut bot = vec![(ta - floor) / upf, zp];
    if corner.dist(pa) > upf / 96.0 && corner.dist(pb) > upf / 96.0 {
        pts.push([corner.x, corner.y]);
        bot.push(zp);
    }
    pts.extend([[pb.x, pb.y], [pb.x, pb.y]]);
    bot.push((tb - floor) / upf);
    (pts, bot)
}

/// The room a unit's own copy of a typical panel is named for (`U-1806`: the schedule is panel
/// `U`'s, one panel per unit, this one room 1806's), else None (a building panel, or a copy with a
/// schedule of its own). Such a panel feeds its own unit only.
fn unit_panel_room(sp: &BuildingSpec, tag: &str) -> Option<String> {
    let t = tag.trim();
    let has = |p: &str| sp.mep.panel_schedules.iter().any(|s| s.panel.trim().eq_ignore_ascii_case(p.trim()));
    if has(t) {
        return None;
    }
    let (p, room) = t.split_once('-')?;
    (has(p) && !room.trim().is_empty() && room.chars().any(|c| c.is_ascii_digit())).then(|| room.trim().to_string())
}

/// A gear element a homerun lands on.
#[derive(Clone, Debug)]
struct GearEl {
    handle: Handle,
    level: String,
    tag: String,
    lo: Vec3,
    hi: Vec3,
}

/// A rated wall a route may cross: its outline on its level's own plan, its top (drawing z),
/// its type and that type's rating.
#[derive(Clone, Debug)]
pub(crate) struct Rated {
    pub handle: Handle,
    pub level: String,
    pub hull: Vec<Vec2>,
    pub top: f64,
    pub wall_type: String,
    pub rating: String,
}

/// The built walls whose type has a fire rating in the documents (the wall types' assemblies),
/// at most `cap`.
pub(crate) fn rated_walls(d: &Drawing, sp: &BuildingSpec, cap: usize) -> Vec<Rated> {
    let rating_of = |name: &str| {
        sp.wall_types
            .iter()
            .find(|w| w.name.eq_ignore_ascii_case(name))
            .and_then(|w| w.assembly.as_ref())
            .and_then(|a| a.fire_rating.clone())
            .filter(|r| !r.trim().is_empty() && !r.trim().eq_ignore_ascii_case("none") && !r.trim().starts_with('0'))
    };
    let mut rated = Vec::new();
    for e in d.model.iter() {
        if rated.len() >= cap {
            break;
        }
        if super::wallgen::made_as(e).as_deref() != Some("wall") {
            continue;
        }
        let Some(t) = super::bimlook::made_tag(e, "type") else { continue };
        let Some(r) = rating_of(t) else { continue };
        let Some((_, hi)) = mesh_box(e) else { continue };
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let off = super::bspec::stacked_by(e);
        let hull = super::mep::hull(&m.vertices.iter().take(10_000).map(|v| v.xy() - off).collect::<Vec<_>>());
        if hull.len() >= 3 {
            rated.push(Rated {
                handle: e.handle,
                level: super::bspec::made_level(e).unwrap_or_default(),
                hull,
                top: hi.z,
                wall_type: t.to_string(),
                rating: r,
            });
        }
    }
    rated
}

pub(crate) fn mesh_box(e: &Entity) -> Option<(Vec3, Vec3)> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for v in m.vertices.iter().take(200_000).filter(|v| v.is_finite()) {
        lo = Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
        hi = Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
    }
    (lo.x <= hi.x && lo.y <= hi.y && lo.z <= hi.z).then_some((lo, hi))
}

/// Whether a face of element `h`'s mesh (its storey's stacking taken off) comes into the box
/// `lo`..`hi`: what the element's whole box says only roughly (a run offset round a gear has a
/// box over the gear, its pieces none). Not a mesh: true (its box stands).
fn faces_over(d: &Drawing, h: Handle, lo: Vec3, hi: Vec3) -> bool {
    let Some(e) = d.model.get(h) else { return true };
    let EntityKind::Mesh(m) = &e.kind else { return true };
    let off = super::bspec::stacked_by(e);
    m.faces.iter().take(200_000).any(|f| {
        let (mut a, mut b) =
            (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
        for v in f.v.iter().take(64).filter_map(|i| m.vertices.get(usize::try_from(*i).ok()?)).filter(|v| v.is_finite()) {
            let v = Vec3::new(v.x - off.x, v.y - off.y, v.z);
            a = Vec3::new(a.x.min(v.x), a.y.min(v.y), a.z.min(v.z));
            b = Vec3::new(b.x.max(v.x), b.y.max(v.y), b.z.max(v.z));
        }
        a.x < hi.x && b.x > lo.x && a.y < hi.y && b.y > lo.y && b.z > lo.z && a.z < hi.z
    })
}

fn face_of(ps: &props::Props) -> Option<Vec2> {
    ["face_normal", "host_face"].iter().find_map(|k| {
        let t = ps.get(k).map(Prop::text)?;
        let v: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        match v[..] {
            [x, y] if x.is_finite() && y.is_finite() && x.hypot(y) > 1e-9 => Some(Vec2::new(x, y) * (1.0 / x.hypot(y))),
            _ => None,
        }
    })
}

/// The segment of run `r` through the clash at `at` (plan) and `z_ft` (feet above its floor):
/// its index, when one passes within a foot of it at about that height.
fn offset_at(r: &MepRun, at: Vec2, z_ft: f64, upf: f64) -> Option<usize> {
    r.points.windows(2).enumerate().find_map(|(k, w)| {
        let (a, b) = (Vec2::new(w[0][0], w[0][1]), Vec2::new(w[1][0], w[1][1]));
        let bottom = r.bottoms_ft.get(k).or(r.bottoms_ft.last()).copied()?;
        let ab = b - a;
        let l2 = ab.dot(ab);
        let t = if l2 > 1e-12 { ((at - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
        ((a + ab * t).dist(at) <= upf && (bottom - z_ft).abs() <= 1.0).then_some(k)
    })
}

/// Offset run `r` across an obstacle (`bx`: its plan box with the clearance, sheet units) where its
/// segment passes the clash at `at` / `z_ft`: the stretch inside the box at `bottom` (feet above
/// the floor), the rest as it was; a change of height is an offset at each side. The stretch's
/// ends, or `None` when no segment crosses the box there.
fn offset_run(r: &mut MepRun, at: Vec2, z_ft: f64, bx: [f64; 4], bottom: f64, upf: f64) -> Option<(Vec2, Vec2)> {
    let k = offset_at(r, at, z_ft, upf)?;
    let (a, b) = (r.points.get(k).copied()?, r.points.get(k + 1).copied()?);
    let design = r.bottoms_ft.get(k).or(r.bottoms_ft.last()).copied()?;
    // Where the segment is inside the box (slabs).
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, d, lo, hi) in [(a[0], b[0] - a[0], bx[0], bx[2]), (a[1], b[1] - a[1], bx[1], bx[3])] {
        if d.abs() < 1e-12 {
            if p < lo || p > hi {
                return None;
            }
        } else {
            let (u, v) = ((lo - p) / d, (hi - p) / d);
            t0 = t0.max(u.min(v));
            t1 = t1.min(u.max(v));
        }
    }
    if !(t0.is_finite() && t1.is_finite()) || t1 - t0 <= 1e-6 {
        return None;
    }
    let at_t = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let (p0, p1) = (at_t(t0), at_t(t1));
    // The pieces of the segment: before the box, in it (offset), after it.
    let mut pts: Vec<[f64; 2]> = Vec::with_capacity(4);
    let mut bots: Vec<f64> = Vec::with_capacity(3);
    pts.push(a);
    if t0 > 1e-6 {
        pts.push(p0);
        bots.push(design);
    }
    bots.push(bottom);
    if t1 < 1.0 - 1e-6 {
        pts.push(p1);
        bots.push(design);
    }
    pts.push(b);
    if r.bottoms_ft.len() < r.points.len().saturating_sub(1) {
        let last = r.bottoms_ft.last().copied().unwrap_or(design);
        r.bottoms_ft.resize(r.points.len().saturating_sub(1), last);
    }
    r.points.splice(k..=k + 1, pts);
    r.bottoms_ft.splice(k..=k, bots);
    Some((Vec2::new(p0[0], p0[1]), Vec2::new(p1[0], p1[1])))
}

/// Run `r` around an obstacle in plan (`bx`: its box with the clearance, sheet units) where its
/// square segment passes the clash at `at` / `z_ft`: out to the box's nearer side, along it and
/// back, at the segment's height. The detour's path and how much longer it is (feet), or `None`
/// when no square segment crosses the box there.
fn detour_run(r: &mut MepRun, at: Vec2, z_ft: f64, bx: [f64; 4], upf: f64) -> Option<(Vec<Vec2>, f64)> {
    let k = offset_at(r, at, z_ft, upf)?;
    let (a, b) = (r.points.get(k).copied()?, r.points.get(k + 1).copied()?);
    let design = r.bottoms_ft.get(k).or(r.bottoms_ft.last()).copied()?;
    let along_x = (a[1] - b[1]).abs() < 1e-6 && (a[0] - b[0]).abs() > 1e-6;
    let along_y = (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() > 1e-6;
    // The segment's axis (u), the box's span on it, and the side across (v) it goes round by.
    let (u0, u1, v, lo, hi, side_lo, side_hi) = if along_x {
        (a[0], b[0], a[1], bx[0], bx[2], bx[1], bx[3])
    } else if along_y {
        (a[1], b[1], a[0], bx[1], bx[3], bx[0], bx[2])
    } else {
        return None;
    };
    let (smin, smax) = (u0.min(u1), u0.max(u1));
    if !(v > side_lo && v < side_hi) || lo <= smin + 1e-6 || hi >= smax - 1e-6 {
        return None;
    }
    let out = if (v - side_lo) <= (side_hi - v) { side_lo } else { side_hi };
    let (e0, e1) = if u0 <= u1 { (lo, hi) } else { (hi, lo) };
    let pt = |u: f64, w: f64| if along_x { [u, w] } else { [w, u] };
    let pts = [pt(e0, v), pt(e0, out), pt(e1, out), pt(e1, v)];
    let extra_ft = 2.0 * (out - v).abs() / upf;
    if r.bottoms_ft.len() < r.points.len().saturating_sub(1) {
        let last = r.bottoms_ft.last().copied().unwrap_or(design);
        r.bottoms_ft.resize(r.points.len().saturating_sub(1), last);
    }
    let mut new_pts = vec![a];
    new_pts.extend(pts);
    new_pts.push(b);
    r.points.splice(k..=k + 1, new_pts);
    r.bottoms_ft.splice(k..=k, [design; 5]);
    Some((pts.iter().map(|p| Vec2::new(p[0], p[1])).collect(), extra_ft))
}

/// The fire rating of the floor/ceiling assembly over `below` at `p` (a point of `below`'s plan):
/// the ceiling type of its reflected ceiling plan's area there, where the documents give one.
fn floor_rating(sp: &BuildingSpec, p: Vec2, below: &str) -> Option<String> {
    sp.rcp
        .ceilings
        .iter()
        .filter(|ca| same_level(&ca.level, below) && ca.outline.len() >= 3)
        .find(|ca| inside(p, &ca.outline.iter().map(|q| Vec2::new(q[0], q[1])).collect::<Vec<_>>()))
        .and_then(|ca| ca.ceiling_type.as_ref())
        .and_then(|t| sp.ceiling_types.iter().find(|ct| ct.name.eq_ignore_ascii_case(t)))
        .and_then(|ct| ct.fire_rating.clone())
        .filter(|r| !r.trim().is_empty())
}

/// Each floor a feeder's riser passes (Q6347): a penetration with its firestop, rated by the
/// floor/ceiling assembly under that floor where the documents give one. The feeder route cuts its
/// risers at each floor (`gearbuild`), so a feeder's vertical piece standing on its level's floor,
/// over a level below, passed that floor. `carry` takes a point of one level's plan onto another's.
fn feeder_floor_penetrations(sp: &BuildingSpec, carry: &dyn Fn(Vec2, &str, &str) -> Vec2, rl: &RouteRules, out: &mut Vec<Value>) {
    for r in sp.mep.runs.iter().filter(|r| super::ugplan::is_feeder_run(r)) {
        if out.len() >= MAX_ITEMS {
            break;
        }
        let (Some(top), Some(bot), [p]) = (r.top_ft, r.bottoms_ft.first().copied(), r.points.as_slice()) else { continue };
        if !(top > bot && bot.abs() < 1e-6) {
            continue;
        }
        let at = Vec2::new(p[0], p[1]);
        // The storey under it where it stands (Q6453): a mezzanine or partial level elsewhere
        // is not the floor it came up through.
        let Some(l) = sp.levels.iter().find(|l| same_level(&l.name, &r.level) && l.elevation_ft.is_finite()) else { continue };
        let Some(below) = super::risercut::riser_levels(sp, &l.name, [at.x, at.y], &|q, from, to| super::gearbuild::feeder_carry(sp, q, from, to))
            .into_iter()
            .filter(|b| b.elevation_ft < l.elevation_ft - 1e-6)
            .max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
        else {
            continue;
        };
        let rating = floor_rating(sp, carry(at, &l.name, &below.name), &below.name);
        let size_in = r.size_in[0];
        out.push(json!({
            "floor": l.name, "rating": rating.clone().unwrap_or_else(|| "not given".into()), key::LEVEL: l.name,
            key::CIRCUIT: r.source_sheet, "raceway_in": size_in, "feeder": true,
            "at": [r2(at.x), r2(at.y), 0.0],
            "firestop": match &rating {
                Some(v) => format!("{} for {} raceway through the {} floor ({v})", rl.firestop.item, super::mepatoms::trade_size(size_in), l.name),
                None => format!("{} for {} raceway through the {} floor: rating {}", rl.firestop.item, super::mepatoms::trade_size(size_in), l.name, rl.firestop.floor_unrated),
            },
            "source": rl.firestop.source,
        }));
    }
}

fn same_level(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Whether a point is inside a polygon (even-odd).
fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + n - 1) % n)) else { continue };
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
    }
    c
}

/// Whether segment `a`–`b` crosses polygon `poly` (goes through it, ends outside it).
pub(crate) fn crosses(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    if inside(a, poly) || inside(b, poly) {
        return false;
    }
    let n = poly.len();
    let cross = |o: Vec2, p: Vec2, q: Vec2| (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x);
    (0..n).any(|i| {
        let (Some(c), Some(d)) = (poly.get(i), poly.get((i + 1) % n)) else { return false };
        let (d1, d2, d3, d4) = (cross(*c, *d, a), cross(*c, *d, b), cross(a, b, *c), cross(a, b, *d));
        (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
    })
}

/// What one routing made and found.
#[derive(Clone, Debug, Default)]
pub(crate) struct Routed {
    pub runs: Vec<MepRun>,
    pub tags: Vec<ElementTag>,
    pub report: Value,
    /// The circuit tags (ids) that are feeders to gear, not branch circuits: the feeder's own
    /// routing carries them, so their estimated branch routes go too.
    pub feeders: BTreeSet<String>,
    /// Each leg's path as a cable runs it where that is not the raceway's ([`CABLE_FILE`]).
    pub cable: Vec<MepRun>,
    /// The raceway's minimum trade size the routing used, and where it came from (the
    /// specification's, else the rules'): an estimated route left takes it (Q6235).
    pub minimum: Option<(f64, String)>,
    /// The circuit tags (ids) none of whose devices is in the model, and whose label the routing
    /// routed under no other tag of their level (Q6489): not routed, so their estimated routes
    /// connect nothing and go; each is a question for review.
    pub no_device: BTreeSet<String>,
    /// The keynotes' under-slab runs (their ids, a run's stub-ups `<id>:up<n>` with it) a floor
    /// box's circuit took on as its own buried raceway: its pieces carry the circuit now, so
    /// the keynote's empty copy goes.
    pub keynote_taken: BTreeSet<String>,
    /// The circuit tags (ids) whose loads all stand on the site (Q6677): their buried raceway
    /// carries them, so their estimated routes through the building go.
    pub site: BTreeSet<String>,
}

/// The feeder a circuit's breaker serves, when it is one: its panel's schedule row for the
/// circuit names the gear a feeder from that panel lands on (`PANELBOARD U (6 UNITS)` with a
/// feeder from the panel to `U`), or the row's wire is that feeder (`feeder 7: …`). Such a
/// circuit is the feeder (its schedule's conductors and raceway, routed with the feeders), not a
/// branch homerun to devices.
pub(crate) fn feeder_of<'a>(sp: &'a BuildingSpec, panel: &str, label: &str) -> Option<&'a cadaddy_walk3d::Feeder> {
    let panel = panel.trim();
    if panel.is_empty() {
        return None;
    }
    let num = super::printcond::parse_circuit(label)?.1;
    let first = num.split(',').next()?.trim().to_string();
    let sched = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(panel))?;
    let row = sched.circuits.iter().find(|c| c.number.trim() == first)?;
    let words: Vec<String> = row
        .description
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '/'))
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_uppercase)
        .take(64)
        .collect();
    let wire = row.wire.trim().to_ascii_uppercase();
    sp.mep.feeders.iter().filter(|f| f.from.trim().eq_ignore_ascii_case(panel) && !f.to.trim().is_empty()).find(|f| {
        let to = f.to.trim().to_ascii_uppercase();
        let tag = f.tag.trim().to_ascii_uppercase();
        words.contains(&to)
            || (!tag.is_empty() && wire.strip_prefix("FEEDER ").is_some_and(|w| w.split([':', ' ', ',']).next() == Some(tag.as_str())))
    })
}

/// One circuit's routed lengths, feet: its legs in its area, its share of the homeruns (to the
/// panel), and its conductors with their makeup.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Lens {
    pub in_area: f64,
    pub home: f64,
    pub wire: f64,
    /// Its own homerun from its first box to the panel (a member's tap and the shared homerun
    /// all the way), its own conductors' feet along all of it with their makeup, and its own
    /// cable's feet (Q6206: in a cable method every circuit is its own cable, never shared).
    pub own_home: f64,
    pub own_wire: f64,
    pub cable: f64,
}

/// A circuit's cable size as a cable alternative names it (`12/2 w/G`), from its conductors.
pub(crate) fn cable_size(makeup: &str) -> String {
    let (ty, _, _) = super::mepatoms::cable_type("", makeup);
    ty.trim().to_string()
}

/// The routed lengths by room and level (Q6200): each typical room by its unit type (the
/// spec's unit instances: their average and each room), each common area, each level, all of
/// them. `rows`: each routed circuit (or part) with its level and room. Raceway (or cable) feet
/// in the room and to the panel, and the conductors' feet with their makeup.
pub(crate) fn lengths_report(sp: &BuildingSpec, rows: &[(String, String, Lens, BTreeMap<String, f64>)]) -> Value {
    #[derive(Default, Clone)]
    struct Sum {
        n: usize,
        l: Lens,
        cable: BTreeMap<String, f64>,
    }
    let add = |s: &mut Sum, l: &Lens, c: &BTreeMap<String, f64>| {
        s.n += 1;
        s.l.in_area += l.in_area;
        s.l.home += l.home;
        s.l.wire += l.wire;
        s.l.own_home += l.own_home;
        s.l.own_wire += l.own_wire;
        s.l.cable += l.cable;
        for (k, v) in c {
            *s.cable.entry(k.clone()).or_default() += v;
        }
    };
    let row = |s: &Sum, per: f64| {
        let per = if per > 0.0 { per } else { 1.0 };
        json!({
            "circuits": r1(s.n as f64 / per), "home_ft": r1(s.l.home / per), "in_area_ft": r1(s.l.in_area / per),
            "total_ft": r1((s.l.home + s.l.in_area) / per), "conductor_ft": r1(s.l.wire / per),
            "own_home_ft": r1(s.l.own_home / per), "own_conductor_ft": r1(s.l.own_wire / per), "cable_ft": r1(s.l.cable / per),
            "cable_ft_by_size": s.cable.iter().map(|(k, v)| (k.clone(), json!(r1(v / per)))).collect::<serde_json::Map<_, _>>(),
        })
    };
    // Each unit instance's room (by number, on its level where it says) and its type.
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
    let instances: Vec<(String, String, String)> = sp
        .unit_instances
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_ITEMS)
        .map(|u| {
            let ty = text(u, "unit_type");
            (text(u, "number").to_ascii_uppercase(), text(u, key::LEVEL).to_ascii_lowercase(), if ty.is_empty() { text(u, "type") } else { ty })
        })
        .filter(|(n, _, t)| !n.is_empty() && !t.is_empty())
        .collect();
    let names: HashMap<String, String> = sp
        .unit_types
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_ITEMS)
        .map(|t| (text(t, "id"), text(t, "name")))
        .filter(|(i, _)| !i.is_empty())
        .collect();
    let unit_of = |level: &str, room: &str| -> Option<String> {
        let (n, l) = (room.trim().to_ascii_uppercase(), level.trim().to_ascii_lowercase());
        let all: Vec<&(String, String, String)> = instances.iter().filter(|(un, _, _)| *un == n).collect();
        let only = if all.len() == 1 { all.first() } else { None };
        all.iter().find(|(_, ul, _)| *ul == l).or_else(|| all.iter().find(|(_, ul, _)| ul.is_empty())).or(only).map(|x| x.2.clone())
    };
    let mut rooms: BTreeMap<(String, String), Sum> = BTreeMap::new();
    let mut levels: BTreeMap<String, Sum> = BTreeMap::new();
    let mut total = Sum::default();
    for (level, room, l, c) in rows.iter().take(MAX_CIRCUITS) {
        add(rooms.entry((level.clone(), room.clone())).or_default(), l, c);
        add(levels.entry(level.clone()).or_default(), l, c);
        add(&mut total, l, c);
    }
    let mut types: BTreeMap<String, (usize, Sum)> = BTreeMap::new();
    let mut typical: Vec<Value> = Vec::new();
    let mut common: Vec<Value> = Vec::new();
    for ((level, room), sm) in &rooms {
        let mut v = row(sm, 1.0);
        v[key::LEVEL] = json!(level);
        v["room"] = json!(if room.is_empty() { "(no room)" } else { room.as_str() });
        match (!room.is_empty()).then(|| unit_of(level, room)).flatten() {
            Some(ty) => {
                let t = types.entry(ty.clone()).or_default();
                t.0 += 1;
                let n = sm.n;
                add(&mut t.1, &sm.l, &sm.cable);
                t.1.n += n.saturating_sub(1);
                v["unit_type"] = json!(ty);
                if typical.len() < MAX_ITEMS {
                    typical.push(v);
                }
            }
            None if common.len() < MAX_ITEMS => common.push(v),
            None => {}
        }
    }
    let by_type: Vec<Value> = types
        .iter()
        .map(|(ty, (n, sm))| {
            json!({
                "unit_type": ty, "name": names.get(ty).cloned().unwrap_or_default(), "rooms": n,
                "per_room": row(sm, *n as f64), "all": row(sm, 1.0),
            })
        })
        .collect();
    let by_level: Vec<Value> = levels
        .iter()
        .map(|(l, sm)| {
            let mut v = row(sm, 1.0);
            v[key::LEVEL] = json!(l);
            v
        })
        .collect();
    json!({
        "unit_types": by_type, "typical_rooms": typical, "common_areas": common, "levels": by_level, "total": row(&total, 1.0),
        "note": "home_ft: the homeruns to the panel (a shared homerun counted once, on its lead circuit; a member's tap on its own); in_area_ft: the legs device to device with their drops and rises; conductor_ft: each conductor's length with its makeup at each box and panel; own_home_ft: each circuit's own way from its first box to the panel (its tap and the shared homerun all the way); own_conductor_ft: its own conductors along its legs and its own way; cable_ft (by size): each circuit as its own cable (a cable method: never shared), its legs through the studs where it runs there, with its makeup at each box and at the panel",
    })
}

/// One circuit being routed.
struct Circ {
    tag: usize,
    label: String,
    panel: String,
    level: String,
    devs: Vec<usize>,
    /// Its panel, when the circuit was split among a typical panel's copies (one per unit).
    gear: Option<usize>,
    /// That panel's tag (its part's id suffix), empty when not split.
    part: String,
}

/// Each level's stacking move (lower-case level name → the move its plan takes into the stacked
/// building): what its built objects were moved by once the build stacked them (a level's
/// objects all by the same); before that (`model.build` routes and cuts the pieces before it
/// stacks) the move the stack will make. A point on one level's plan is on another's at
/// `p + move(from) − move(to)`.
pub(crate) fn level_moves(d: &Drawing, sp: &BuildingSpec) -> HashMap<String, Vec2> {
    let mut level_off: HashMap<String, Vec2> = HashMap::new();
    for e in d.model.iter() {
        if super::wallgen::made_as(e).is_some()
            && let Some(l) = super::bspec::made_level(e)
        {
            level_off.entry(l.to_ascii_lowercase()).or_insert_with(|| super::bspec::stacked_by(e));
        }
    }
    let stacked_now = level_off.values().any(|v| v.len() > 1e-9);
    if !stacked_now && sp.stack {
        let planned: HashMap<String, Vec2> = super::bspec::stack_offsets(d, sp).into_iter().map(|(n, v)| (n.to_ascii_lowercase(), v)).collect();
        if !planned.is_empty() {
            return planned;
        }
    }
    level_off
}

/// A homerun's circuit numbers from its members' labels (`LP1-1`, `LP1-3,5`): each once, in
/// order (two rooms' circuits of one label share no raceway, but a repeat must not make the list
/// unreadable).
/// A circuit label's identity: its panel and numbers (`d-1` and `D-1` the same), else the label.
fn breaker_key(label: &str) -> String {
    super::printcond::parse_circuit_list(label).map_or_else(|| label.trim().to_ascii_uppercase(), |(p, n)| format!("{p}-{n}"))
}

/// A circuit's set reached again (`more`): each of its conductors at the larger of the sizes
/// (`order`: a size's place in the table, larger later), its count the set's own.
fn merge_set(set: &mut [Part], more: &[Part], order: &dyn Fn(&str) -> usize) {
    let Some(big) = more.iter().map(|p| p.1.clone()).max_by_key(|s| order(s)) else { return };
    for p in set.iter_mut() {
        if order(&p.1) < order(&big) {
            p.1 = big.clone();
        }
    }
}

fn homerun_numbers(labels: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, nums) in labels.iter().filter_map(|l| super::printcond::parse_circuit_list(l)) {
        for n in nums.split(',') {
            if !out.iter().any(|x| x == n) {
                out.push(n.to_string());
            }
        }
    }
    out
}

fn field_of<'a>(t: &'a ElementTag, k: &str) -> Option<&'a str> {
    t.fields.get(k).map(|f| f.value.trim()).filter(|v| !v.is_empty())
}

/// The circuits' routes for `sp` over the model in `d` (its devices built, their boxes not yet):
/// the runs (replacing the estimated ones), the circuits' tags as routed, and the report.
/// Where a box's raceway rises into the ceiling space, the height of its jog in the wall, and
/// what blocks it: over the box when that column is clear up to the lowest tier `z0`, else along
/// its wall (a square wall only: the face on a plan axis, either axis when the face isn't known)
/// in steps up to the rules' reach, jogging in the wall just above the box; none clear ⟹ over
/// the box, with the obstacle. `skip`: the circuit's own panel (its boxes sit beside it).
#[allow(clippy::too_many_arguments)]
pub(crate) fn rise_point(
    at: Vec2,
    top: f64,
    face: Option<Vec2>,
    z0: f64,
    r: f64,
    field: &Field,
    upf: f64,
    skip: &[Handle],
    rl: &RouteRules,
) -> (Vec2, f64, Option<usize>) {
    rise_point_of(at, top, face, z0, r, field, upf, skip, "", rl)
}

/// [`rise_point`] for a raceway carrying `own` (Q6552): its own circuit's raceways laid before
/// share its rise (one raceway), others' are kept clear of.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rise_point_of(
    at: Vec2,
    top: f64,
    face: Option<Vec2>,
    z0: f64,
    r: f64,
    field: &Field,
    upf: f64,
    skip: &[Handle],
    own: &str,
    rl: &RouteRules,
) -> (Vec2, f64, Option<usize>) {
    let zj = (top + rl.route.in_wall_above_box_in.max(0.0) / 12.0 * upf).min(z0);
    // A raceway routed before running over the box (Q6552) is in the way of its rise too.
    let meet = rl.route.box_meet(upf);
    let laid = |q: Vec2, z: f64| field.column_crosses_laid(q, z, z0, r, meet, q.dist(at) <= meet, own, upf, rl).is_some();
    let first = field.hit_unworked(at, at, top, z0, r, upf, skip, rl);
    if first.is_none() && !laid(at, top) {
        return (at, zj, None);
    }
    let dirs: Vec<Vec2> = match face {
        Some(f) if f.x.abs() > 0.99 => vec![Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0)],
        Some(f) if f.y.abs() > 0.99 => vec![Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0)],
        Some(_) => Vec::new(),
        None => vec![Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0)],
    };
    let step = rl.route.drop_step_in.max(1.0) / 12.0 * upf;
    let n = ((rl.route.drop_reach_ft.max(0.0) * upf) / step).floor().clamp(0.0, 48.0) as usize;
    let spots: Vec<Vec2> = (1..=n).flat_map(|k| dirs.iter().map(move |dir| at + *dir * (step * k as f64))).collect();
    let clear =
        |q: &Vec2| field.hit_unworked(*q, *q, zj, z0, r, upf, skip, rl).is_none() && field.hit_unworked(at, *q, zj, zj, r, upf, skip, rl).is_none();
    // Clear of the obstacles and of the raceways laid before; else of the obstacles only: a
    // raceway crossing is listed for the field to offset, a pipe or duct is never gone through.
    if let Some(q) = spots.iter().copied().find(|q| clear(q) && !laid(*q, zj)) {
        return (q, zj, None);
    }
    if first.is_none() {
        return (at, zj, None);
    }
    if let Some(q) = spots.iter().copied().find(clear) {
        return (q, zj, None);
    }
    (at, zj, first)
}

/// A device set in the floor: `mounting` (or `mount`) floor, or its kind or type names a floor
/// box (the rules' words). Never a plumbing fixture (a floor-set water closet has no box).
fn in_floor(ps: &props::Props, kind: &str, rl: &RouteRules) -> bool {
    let k = kind.to_ascii_lowercase();
    if k.contains("plumbing") {
        return false;
    }
    let text = |key: &str| ps.get(key).map(Prop::text).unwrap_or_default();
    // The element's `mounting` (the tag's `mount`, as the build sets it).
    if [key::MOUNTING, "mount"].iter().any(|key| text(key).trim().eq_ignore_ascii_case("floor")) {
        return true;
    }
    let words = format!("{k} {} {}", text("type"), text(key::DEVICE_TYPE)).to_ascii_lowercase();
    rl.route.floor_box_words.iter().map(|w| w.trim().to_ascii_lowercase()).any(|w| !w.is_empty() && words.contains(&w))
}

/// How a floor box on a slab on grade is fed: from below the slab, never by raceway rising
/// through its room. Its circuit's raceway above the floor ends at `wall` (a stub `stub_top`
/// high in the nearest wall of its room, facing `face`); `buried` (plan points, each segment's
/// height over the floor, feet) runs from the box down under the slab to it.
#[derive(Clone, Debug)]
struct FloorFeed {
    dev: usize,
    /// The box as built (restored after the circuits are routed).
    box_at: Vec2,
    box_top: f64,
    box_face: Option<Vec2>,
    wall: Vec2,
    stub_top: f64,
    face: Option<Vec2>,
    points: Vec<[f64; 2]>,
    bottoms_ft: Vec<f64>,
    size_in: f64,
    /// Where its path and size came from (the keynote's note, else the rule).
    called: String,
    size_source: String,
    /// The keynote run it takes on (its id), when the keynotes built one from the box.
    keynote: Option<String>,
}

/// Most floor boxes fed from below the slab in one routing.
const MAX_FLOOR_FEEDS: usize = 2_000;

/// The floor boxes on the slab level (the lowest storey) and how each is fed from below the
/// slab: along the keynotes' under-slab run that starts at it, when there is one, else to the
/// nearest wall of the room it stands in (else of the nearest room of its level).
fn floor_feeds(d: &Drawing, sp: &BuildingSpec, devs: &[Dev], upf: f64, rl: &RouteRules) -> Vec<FloorFeed> {
    let Some(slab) = super::ugplan::slab_level(sp) else { return Vec::new() };
    let on_slab: Vec<usize> =
        devs.iter().enumerate().filter(|(_, d)| d.floor_box && same_level(&d.level, &slab) && !d.circuit.is_empty()).map(|(i, _)| i).collect();
    if on_slab.is_empty() {
        return Vec::new();
    }
    let floor = sp.level(&slab).map_or(0.0, |l| l.elevation_ft * upf);
    let depth = super::ugplan::rules().depths.conduit_under_slab_ft;
    let depth = if depth.is_finite() && depth > 0.0 { depth } else { 1.5 };
    let stub_in = if rl.route.on_grade_stub_up_in.is_finite() && rl.route.on_grade_stub_up_in > 0.0 { rl.route.on_grade_stub_up_in } else { 18.0 };
    let rooms: Vec<Vec<Vec2>> = {
        let offsets: HashMap<Handle, Vec2> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .map(|e| (e.handle, super::bspec::stacked_by(e)))
            .collect();
        super::bspec::room_elements(d)
            .into_iter()
            .filter(|r| same_level(&r.level, &slab) && r.outline.len() >= 3)
            .take(MAX_DEVICES)
            .map(|r| {
                let off = offsets.get(&r.handle).copied().unwrap_or(Vec2::new(0.0, 0.0));
                r.outline.iter().take(10_000).map(|p| *p - off).collect()
            })
            .collect()
    };
    // The keynotes' under-slab runs on the slab level: (id, plan points, size, its note).
    let keynote_runs: Vec<&MepRun> = sp
        .mep
        .runs
        .iter()
        .filter(|r| {
            r.system == super::ugplan::E_UG
                && r.id.starts_with("keynote:")
                && !r.id.contains(":up")
                && r.top_ft.is_none()
                && r.points.len() >= 2
                && same_level(&r.level, &slab)
                && r.bottoms_ft.iter().all(|b| b.is_finite() && *b < 0.0)
        })
        .take(MAX_RUNS)
        .collect();
    let reach = 3.0 * upf;
    let mut taken: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    for di in on_slab.into_iter().take(MAX_FLOOR_FEEDS) {
        let Some(dv) = devs.get(di) else { continue };
        let first = |r: &MepRun| r.points.first().map(|p| Vec2::new(p[0], p[1]));
        let kn = keynote_runs
            .iter()
            .filter(|r| !taken.contains(r.id.as_str()))
            .filter_map(|r| Some((*r, first(r)?.dist(dv.at))))
            .filter(|(_, dd)| *dd <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(r, _)| r);
        let (points, wall, called, size_in, size_source, keynote, stub_top) = match kn {
            Some(r) => {
                taken.insert(r.id.as_str());
                let Some(w) = r.points.last().map(|p| Vec2::new(p[0], p[1])) else { continue };
                // Its stub-up in the wall: as the keynotes built it, else the rule's.
                let up = sp.mep.runs.iter().filter(|u| u.id.starts_with(&format!("{}:up", r.id))).find_map(|u| {
                    let p = u.points.first()?;
                    (Vec2::new(p[0], p[1]).dist(w) <= upf / 12.0).then_some(u.top_ft?).filter(|t| t.is_finite() && *t > 0.0)
                });
                let mut pts: Vec<[f64; 2]> = vec![[dv.at.x, dv.at.y]];
                pts.extend(r.points.iter().skip(1).copied());
                (
                    pts,
                    w,
                    format!("{}; the floor box's circuit runs in it", r.height_source),
                    r.size_in[0],
                    r.size_source.clone(),
                    Some(r.id.clone()),
                    up.unwrap_or(stub_in / 12.0),
                )
            }
            None => {
                let own: Vec<&Vec<Vec2>> = rooms.iter().filter(|o| cadaddy_geom::point_in_polygon(o, dv.at)).collect();
                let pool: Vec<&Vec<Vec2>> = if own.is_empty() { rooms.iter().collect() } else { own };
                let near = pool
                    .iter()
                    .flat_map(|o| (0..o.len()).filter_map(move |i| Some((*o.get(i)?, *o.get((i + 1) % o.len())?))))
                    .map(|(a, c)| {
                        let ab = c - a;
                        let t = if ab.len() > 1e-9 { ((dv.at - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0) } else { 0.0 };
                        a + ab * t
                    })
                    .min_by(|p, q| p.dist(dv.at).total_cmp(&q.dist(dv.at)));
                let Some(w) = near.filter(|w| w.dist(dv.at) > upf / 12.0) else { continue };
                // Square under the slab: along one axis, then the other.
                let mut pts = vec![[dv.at.x, dv.at.y]];
                let corner = Vec2::new(w.x, dv.at.y);
                if corner.dist(dv.at) > upf / 96.0 && corner.dist(w) > upf / 96.0 {
                    pts.push([corner.x, corner.y]);
                }
                pts.push([w.x, w.y]);
                (pts, w, format!("rule: {}", rl.route.on_grade_source), 0.0, String::new(), None, stub_in / 12.0)
            }
        };
        // Down out of the box, across under the slab, up in the wall.
        let top_ft = (dv.top - floor) / upf;
        let mut plan = vec![[dv.at.x, dv.at.y]];
        let mut bot = vec![top_ft];
        for p in &points {
            plan.push(*p);
            bot.push(-depth);
        }
        plan.push([wall.x, wall.y]);
        // `bot` holds one height per segment: box drop, the buried legs, the stub-up.
        bot.truncate(plan.len().saturating_sub(2));
        bot.push(stub_top);
        let into = dv.at - wall;
        let face = (into.len() > 1e-9).then(|| into * (1.0 / into.len()));
        out.push(FloorFeed {
            dev: di,
            box_at: dv.at,
            box_top: dv.top,
            box_face: dv.face,
            wall,
            stub_top: floor + stub_top * upf,
            face,
            points: plan,
            bottoms_ft: bot,
            size_in,
            called,
            size_source,
            keynote,
        });
    }
    out
}

/// The units a device is the connection of and stands under (`unit_connection`: a receptacle
/// its keynote puts under one): the equipment obstacles over its spot, within their clearance.
fn units_over(m: &Dev, field: &Field, upf: f64, rl: &RouteRules) -> Vec<Handle> {
    if !m.unit_connection {
        return Vec::new();
    }
    let pad = rl.clearance_in("equipment").max(0.0) / 12.0 * upf + upf / 2.0;
    field
        .obs
        .iter()
        .filter(|o| o.category == "equipment")
        .filter(|o| m.at.x >= o.lo.x - pad && m.at.x <= o.hi.x + pad && m.at.y >= o.lo.y - pad && m.at.y <= o.hi.y + pad)
        .map(|o| o.handle)
        .take(4)
        .collect()
}

/// [`rise_point`] for a box under a unit it is the connection of (`under`: that unit): where
/// every way over it is blocked, out of the box's side at its own height and along the wall
/// under the unit (its sub-base: no obstacle to its own receptacle's raceway), rising beside the
/// unit where the column is clear of it and everything else.
#[allow(clippy::too_many_arguments)]
fn rise_point_under(
    at: Vec2,
    top: f64,
    face: Option<Vec2>,
    z0: f64,
    r: f64,
    field: &Field,
    upf: f64,
    skip: &[Handle],
    under: &[Handle],
    own: &str,
    rl: &RouteRules,
) -> (Vec2, f64, Option<usize>) {
    let found = rise_point_of(at, top, face, z0, r, field, upf, skip, own, rl);
    if found.2.is_none() || under.is_empty() {
        return found;
    }
    let side = rl.route.box_side_under_top_in;
    if side <= 0.0 {
        return found;
    }
    let both: Vec<Handle> = skip.iter().chain(under).copied().collect();
    let dirs: Vec<Vec2> = match face {
        Some(f) if f.x.abs() > 0.99 => vec![Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0)],
        Some(f) if f.y.abs() > 0.99 => vec![Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0)],
        Some(_) => Vec::new(),
        None => vec![Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0)],
    };
    let zs = top - side / 12.0 * upf;
    let step = rl.route.drop_step_in.max(1.0) / 12.0 * upf;
    let n = ((rl.route.box_side_reach_ft.max(rl.route.drop_reach_ft).max(0.0) * upf) / step).floor().clamp(0.0, 48.0) as usize;
    for k in 1..=n {
        for dir in &dirs {
            let q = at + *dir * (step * k as f64);
            if field.hit_unworked(q, q, zs, z0, r, upf, skip, rl).is_none() && field.hit_unworked(at, q, zs, zs, r, upf, &both, rl).is_none() {
                return (q, zs, None);
            }
        }
    }
    found
}

/// A run's start at box `a` (its top `top`): the box, the jog in the wall to its rise point when
/// that is off the box, then the seated path (`leg`, from the rise point); plan points and each
/// segment's height above `floor` (feet).
fn from_box(a: Vec2, top: f64, rise: (Vec2, f64), leg: &Leg, floor: f64, upf: f64) -> (Vec<[f64; 2]>, Vec<f64>) {
    let mut pts = vec![[a.x, a.y]];
    let mut bot = vec![(top - floor) / upf];
    if rise.0.dist(a) > upf / 96.0 {
        pts.push([a.x, a.y]);
        bot.push((rise.1 - floor) / upf);
    }
    pts.extend(leg.pts.iter().map(|p| [p.x, p.y]));
    bot.extend(leg.z.iter().map(|z| (z - floor) / upf));
    (pts, bot)
}

/// A run's end at box `b`: the jog in the wall from its rise point when that is off the box, then
/// the box.
fn to_box(pts: &mut Vec<[f64; 2]>, bot: &mut Vec<f64>, b: Vec2, top: f64, rise: (Vec2, f64), floor: f64, upf: f64) {
    if rise.0.dist(b) > upf / 96.0 {
        pts.push([b.x, b.y]);
        bot.push((rise.1 - floor) / upf);
    }
    pts.push([b.x, b.y]);
    bot.push((top - floor) / upf);
}

/// The vertical pieces of a seated leg that meet an obstacle: from the lowest tier `z0` up to its
/// first piece at its start and end, and each change of tier at a corner.
#[allow(clippy::too_many_arguments)]
fn leg_columns(leg: &Leg, z0: f64, r: f64, field: &Field, upf: f64, skip: &[Handle], rl: &RouteRules, out: &mut Vec<Blocked>) {
    let mut check = |p: Option<&Vec2>, za: f64, zb: f64| {
        if let Some(p) = p
            && let Some(i) = field.hit_column(*p, za, zb, r, upf, skip, rl)
        {
            out.push(Blocked { obstacle: i, at: Vec3::new(p.x, p.y, za.max(zb)), z: za.max(zb), why: "" });
        }
    };
    check(leg.pts.first(), z0, leg.z.first().copied().unwrap_or(z0));
    for i in 1..leg.z.len() {
        let (za, zb) = (leg.z.get(i - 1).copied().unwrap_or(z0), leg.z.get(i).copied().unwrap_or(z0));
        check(leg.pts.get(i), za, zb);
    }
    check(leg.pts.last(), z0, leg.z.last().copied().unwrap_or(z0));
}

/// The framing over each level (by its lowercased name): the members of `members` (the floor
/// joists above it, the roof's trusses, the rim boards) over the level's space, on its plan
/// (from their own floor's stacked plan by the levels' `moves`), each as an obstacle and a frame.
/// Shared by the router and the pieces' knockouts (Q6631: a drop never stands in a member).
pub(crate) fn framing_over_levels(
    d: &Drawing,
    sp: &BuildingSpec,
    members: &[super::tradeatoms::Member],
    moves: &HashMap<String, Vec2>,
    upf: f64,
) -> BTreeMap<String, Vec<(Obs, Frame)>> {
    let move_of = |l: &str| moves.get(&l.to_ascii_lowercase()).copied().unwrap_or(Vec2::new(0.0, 0.0));
    let mut framing: BTreeMap<String, Vec<(Obs, Frame)>> = BTreeMap::new();
    if members.is_empty() {
        return framing;
    }
    let mut storeys: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().filter(|l| l.sheet.is_none()).collect();
    storeys.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    for (li, l) in storeys.iter().enumerate() {
        let floor = l.elevation_ft * upf;
        let top = storeys.get(li + 1).map_or((l.elevation_ft + l.height_ft.max(1.0)) * upf, |n| n.elevation_ft * upf);
        let list = framing.entry(l.name.to_ascii_lowercase()).or_default();
        for m in members.iter().filter(|m| m.z1 > floor && m.z0 < top + upf / 12.0) {
            // From its floor's own plan onto this level's.
            let own = d.model.get(m.host).map_or(Vec2::new(0.0, 0.0), |e| super::bspec::stacked_by(e));
            let o = own - move_of(&m.level) + move_of(&l.name);
            let (a, b) = (m.a - o, m.b - o);
            let n = {
                let d = b - a;
                let len = d.len().max(1e-9);
                Vec2::new(-d.y / len, d.x / len) * (m.t / 2.0)
            };
            let (pa, pb, pc, pd) = (a + n, a - n, b + n, b - n);
            let lo = Vec3::new(pa.x.min(pb.x).min(pc.x).min(pd.x), pa.y.min(pb.y).min(pc.y).min(pd.y), m.z0);
            let hi = Vec3::new(pa.x.max(pb.x).max(pc.x).max(pd.x), pa.y.max(pb.y).max(pc.y).max(pd.y), m.z1);
            list.push((
                Obs { handle: m.host, lo, hi, category: FRAMING.into(), system: m.item.clone(), trade: "framing" },
                Frame { a, b, t: m.t, kind: FrameKind::of(m.kind, &m.item) },
            ));
        }
    }
    framing
}

/// The circuits routed through the model ([`route_all`]), then the runs a person or an agent
/// laid by hand on the last routing (`conduit.reroute_run`, `conduit.add_run`, Q6687) laid again
/// over it: each found again by its circuit and ends, or listed as orphaned (the report's
/// `run_edits`).
pub(crate) fn route(d: &Drawing, sp: &BuildingSpec) -> Routed {
    let mut out = route_all(d, sp);
    one::replay(d, sp, &mut out);
    out
}

/// Every circuit routed through the model as it stands (the router's own routes, no edit).
fn route_all(d: &Drawing, sp: &BuildingSpec) -> Routed {
    let rl = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let methods = Methods::stored(d);
    let est = super::printcond::CIRCUIT_SYSTEM;
    let mut out = Routed::default();
    let circuit_tags: Vec<(usize, &ElementTag)> = sp
        .tags
        .iter()
        .enumerate()
        .filter(|(_, t)| t.kind == "circuit" && !t.id.contains(HOME_PART) && !super::ugcircuit::is_buried(&t.id))
        .take(MAX_CIRCUITS)
        .collect();
    // A buried circuit's runs are the underground's (Q6348): never routed through the building.
    // Nothing to route: no circuits, no low-voltage outlet for a pathway (Q6203), no fire alarm
    // device to wire (Q6503).
    if circuit_tags.is_empty() && !lv::any_outlet(d) && !fa::any_device(d) {
        // The feeders' risers still pass their floors (Q6347).
        let moves = level_moves(d, sp);
        let move_of = |l: &str| moves.get(&l.to_ascii_lowercase()).copied().unwrap_or(Vec2::new(0.0, 0.0));
        let carry = |p: Vec2, from: &str, to: &str| p + move_of(from) - move_of(to);
        let mut penetrations = Vec::new();
        feeder_floor_penetrations(sp, &carry, rl, &mut penetrations);
        out.report = json!({"circuits": 0, "note": "no circuits in the spec: nothing to route", "penetrations": penetrations});
        return out;
    }

    // -- The devices, the gear, the obstacles, the rated walls. --
    let mut devs: Vec<Dev> = Vec::new();
    let mut gear: Vec<GearEl> = Vec::new();
    let rated = rated_walls(d, sp, MAX_DEVICES);
    // The built walls on their plans: an in-wall leg runs in its wall's middle (Q6622).
    let wall_pieces = super::propfill::wall_footprints_on_plans(d);
    // Wall devices whose routes start in the wall behind them rather than at their body (Q6867).
    let mut drops_into_wall = 0usize;
    for e in d.model.iter() {
        if super::wallgen::made_as(e).as_deref() == Some("device") && devs.len() < MAX_DEVICES {
            let ps = props::read(&e.common.xdata);
            // Site work's luminaires are fed by its buried runs, never through the building.
            if ps.get(key::MISPLACED).is_some() || ps.get(super::sitework::MARK).is_some() {
                continue;
            }
            let Some((lo, hi)) = mesh_box(e) else { continue };
            let off = super::bspec::stacked_by(e);
            let (lo, hi) = (lo - Vec3::new(off.x, off.y, 0.0), hi - Vec3::new(off.x, off.y, 0.0));
            let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default();
            let yoke = matches!(kind.replace('_', " ").as_str(), "receptacle" | "switch" | "dimmer" | "occupancy sensor");
            let switch = gap::is_switch(&kind) || ps.get("controls").is_some();
            let mates = ps.get("three_way_with").map(Prop::text).unwrap_or_default().split(',').filter(|h| !h.trim().is_empty()).count();
            let ways = gap::switch_ways(&kind, mates);
            let floor_box = in_floor(&ps, &kind, rl);
            let level = super::bspec::made_level(e).unwrap_or_default();
            let room = ps.get(key::ROOM).map(Prop::text).unwrap_or_default();
            let face = face_of(&ps);
            let body = Vec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
            // A wall device's drop is in the stud cavity of the wall behind it (Q6867), never
            // down the face in its room: its routes start and end in that wall's middle, square
            // behind its body; in a room marked exposed, at its body on the face.
            let exposed_room = {
                let up = room.to_ascii_uppercase();
                rl.methods.exposed_rooms.iter().any(|w| !w.trim().is_empty() && up.contains(w.as_str()))
            };
            let span = face.filter(|_| !floor_box && !exposed_room).and_then(|f| {
                let reach = rl.route.wall_drop_reach_in.max(0.0) / 12.0 * upf;
                wall_span_behind(&wall_pieces, &level, body, f, (lo.z + hi.z) / 2.0, reach, upf)
            });
            let in_wall = span.map(|(a, b)| (a + b) * 0.5);
            drops_into_wall += usize::from(in_wall.is_some_and(|m| m.dist(body) > upf / 96.0));
            devs.push(Dev {
                handle: e.handle,
                level,
                circuit: ps.get(key::CIRCUIT).map(Prop::text).unwrap_or_default().trim().to_string(),
                kind,
                room,
                at: in_wall.unwrap_or(body),
                top: hi.z,
                face,
                across: span.map(|sp| across_wall(sp, upf)).unwrap_or_default(),
                yoke,
                switch,
                ways,
                controls: controls_of(&ps),
                unit_connection: ps.get("receptacle_for").is_some_and(|p| !p.text().trim().is_empty()),
                floor_box,
                serves: ps.get(super::equipdisc::SERVES_HANDLE).and_then(|p| Handle::parse_hex(p.text().trim())).map(|h| (h, (lo.z + hi.z) / 2.0)),
            });
        }
        if super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment"))
            && gear.len() < MAX_DEVICES
            && let Some((lo, hi)) = mesh_box(e)
        {
            let off = super::bspec::stacked_by(e);
            let (lo, hi) = (lo - Vec3::new(off.x, off.y, 0.0), hi - Vec3::new(off.x, off.y, 0.0));
            gear.push(GearEl {
                handle: e.handle,
                level: super::bspec::made_level(e).unwrap_or_default(),
                tag: super::bimlook::made_tag(e, "tag").unwrap_or_default().to_string(),
                lo,
                hi,
            });
        }
    }
    // The loads standing on the site (outside the building, at grade): carried by their buried
    // raceway, never by building branch raceway out across the site (Q6677).
    let site_loads = site::split(d, sp, &mut devs, rl, upf);
    let site_fed = site::feed(sp, &site_loads, &gear, rl, upf, super::ugcircuit::spec_minimum(d));
    let mut obstacles: BTreeMap<String, Vec<Obs>> = BTreeMap::new();
    let mut n_obs = 0usize;
    // A run the build offset round something (its route corrected) turns back on itself: its
    // segments are obstacles each, not its whole box (which covers what it goes round).
    let turned: HashMap<String, &MepRun> = sp
        .mep
        .runs
        .iter()
        .filter(|r| !r.corrections.is_empty() && r.top_ft.is_none() && r.points.len() > 2)
        .take(MAX_OBSTACLES)
        .map(|r| (format!("{}/segment", super::mep::run_base(r)), r))
        .collect();
    for el in super::bimwork::elements(d) {
        if n_obs >= MAX_OBSTACLES {
            break;
        }
        if !(is_obstacle(&el) && el.lo.is_finite() && el.hi.is_finite()) {
            continue;
        }
        n_obs += 1;
        let off = d.model.get(el.handle).map_or(Vec2::new(0.0, 0.0), |e| super::bspec::stacked_by(e));
        let off3 = Vec3::new(off.x, off.y, 0.0);
        let run = d.model.get(el.handle).and_then(|e| super::bimlook::made_tag(e, key::MEPID)).and_then(|id| turned.get(id));
        if let Some(r) = run
            && let Some(l) = sp.level(&r.level)
        {
            let half = r.size_in[0].max(0.0) / 24.0 * upf;
            let depth = if r.size_in[1] > 0.0 { r.size_in[1] } else { r.size_in[0] }.max(0.0) / 12.0 * upf;
            let list = obstacles.entry(el.level.to_ascii_lowercase()).or_default();
            for (k, w) in r.points.windows(2).enumerate().take(MAX_OBSTACLES) {
                let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
                let z0 = (l.elevation_ft + r.bottoms_ft.get(k).or(r.bottoms_ft.last()).copied().unwrap_or(0.0)) * upf;
                list.push(Obs {
                    handle: el.handle,
                    lo: Vec3::new(a[0].min(b[0]) - half, a[1].min(b[1]) - half, z0),
                    hi: Vec3::new(a[0].max(b[0]) + half, a[1].max(b[1]) + half, z0 + depth),
                    category: el.category.clone(),
                    system: el.system.clone(),
                    trade: el.trade,
                });
            }
            continue;
        }
        obstacles.entry(el.level.to_ascii_lowercase()).or_default().push(Obs {
            handle: el.handle,
            lo: el.lo - off3,
            hi: el.hi - off3,
            category: el.category.clone(),
            system: el.system.clone(),
            trade: el.trade,
        });
    }
    // Each panel's working space (NEC 110.26(A): 3 ft deep before it, 6'-6" high; which side is its
    // front the model doesn't say, so all round): no branch piece through it. A panel's own
    // homerun skips it (by the panel's handle).
    let electrical = |g: &GearEl| {
        sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(&g.tag)).is_some_and(|e| {
            let k = format!("{} {}", e.kind, e.title).to_ascii_lowercase();
            rl.gear.kinds.iter().any(|w| k.contains(w.as_str()))
        })
    };
    for g in gear.iter().filter(|g| electrical(g)) {
        let floor = sp.level(&g.level).map_or(0.0, |l| l.elevation_ft * upf);
        let reach = rl.gear.working_depth_ft.max(0.0) * upf;
        obstacles.entry(g.level.to_ascii_lowercase()).or_default().push(Obs {
            handle: g.handle,
            lo: Vec3::new(g.lo.x - reach, g.lo.y - reach, floor),
            hi: Vec3::new(g.hi.x + reach, g.hi.y + reach, (floor + rl.gear.working_height_ft * upf).max(g.hi.z)),
            category: WORKING_SPACE.into(),
            system: g.tag.clone(),
            trade: "electrical",
        });
    }
    // Each level's stacking move: a riser to a panel on another level stands where the stacked
    // building has that panel.
    let moves = level_moves(d, sp);
    let move_of = |l: &str| moves.get(&l.to_ascii_lowercase()).copied().unwrap_or(Vec2::new(0.0, 0.0));
    // The framing over each level (the floor joists above it, the roof's trusses), as the trades'
    // layout makes them from the joist and truss documents: each member over the level's space,
    // on its plan.
    let members = super::tradeatoms::framing_members(d, sp);
    let mut framing = framing_over_levels(d, sp, &members, &moves, upf);
    let mut fields: BTreeMap<String, Field> = BTreeMap::new();
    for (k, v) in obstacles {
        let fr = framing.remove(&k).unwrap_or_default();
        fields.insert(k, Field::with_framing(v, fr, upf));
    }
    for (k, fr) in framing.into_iter().filter(|(_, f)| !f.is_empty()) {
        fields.insert(k, Field::with_framing(Vec::new(), fr, upf));
    }
    // Every level a field of its own: the raceways routed on it are laid there (Q6552); the
    // shared empty one lays none.
    for l in sp.levels.iter().take(MAX_DEVICES) {
        fields.entry(l.name.to_ascii_lowercase()).or_insert_with(|| Field::new(Vec::new(), upf));
    }
    // Each level's building footprint: no route out across the site (Q6677).
    {
        let fps = std::rc::Rc::new(super::propfill::Footprints::of(d, sp));
        let tol = rl.site.wall_ft.max(0.0) * upf;
        for (k, f) in fields.iter_mut() {
            f.set_outline(fps.clone(), k, tol);
        }
    }
    let member_source = members.first().map(|m| m.source.clone()).unwrap_or_default();
    // The built ceilings by level (each room's from its elevations or RCP area, the RCPs'): their
    // outline on the level's plan and height. A box's raceway rises into the ceiling space over
    // its own room's ceiling, not over a level-wide default.
    let mut ceilings: HashMap<String, Vec<(Vec<Vec2>, f64, f64)>> = HashMap::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("ceiling")).take(MAX_DEVICES) {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let Some(level) = super::bspec::made_level(e) else { continue };
        let off = super::bspec::stacked_by(e);
        let z = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        let hull = super::mep::hull(&m.vertices.iter().take(10_000).map(|v| v.xy() - off).collect::<Vec<_>>());
        let area = cadaddy_geom::shoelace(&hull).abs();
        if hull.len() >= 3 && z.is_finite() && area > 0.0 {
            ceilings.entry(level.to_ascii_lowercase()).or_default().push((hull, z, area));
        }
    }
    // The ceiling over a plan point of a level: the smallest built ceiling round it (a room's
    // inside a larger one's), else none.
    let ceiling_at = |level: &str, p: Vec2| -> Option<f64> {
        ceilings.get(&level.to_ascii_lowercase())?.iter().filter(|(h, _, _)| inside(p, h)).min_by(|a, b| a.2.total_cmp(&b.2)).map(|(_, z, _)| *z)
    };
    // A box's room's ceiling: at the box, else a little into the room before its face (a box in
    // a wall stands between the rooms' outlines).
    let box_ceiling = |level: &str, at: Vec2, face: Option<Vec2>| -> Option<f64> {
        ceiling_at(level, at).or_else(|| {
            let f = face?;
            ceiling_at(level, at + f * (0.75 * upf)).or_else(|| ceiling_at(level, at - f * (0.75 * upf)))
        })
    };
    // The highest ceiling a square route from `a` to `b` may pass under (either L between them,
    // looked at every 2 ft): a leg between two boxes runs over every room it crosses, not just
    // its boxes' rooms.
    let way_ceiling = |level: &str, a: Vec2, b: Vec2| -> Option<f64> {
        let step = 2.0 * upf;
        let mut hi: Option<f64> = None;
        for corner in [Vec2::new(b.x, a.y), Vec2::new(a.x, b.y)] {
            for (p, q) in [(a, corner), (corner, b)] {
                let n = (p.dist(q) / step).ceil().clamp(1.0, 32.0) as usize;
                for k in 0..=n {
                    if let Some(z) = ceiling_at(level, p + (q - p) * (k as f64 / n as f64)) {
                        hi = Some(hi.map_or(z, |h: f64| h.max(z)));
                    }
                }
            }
        }
        hi
    };
    let empty = Field::default();
    // A point of `from`'s own plan on `to`'s.
    let carry = |p: Vec2, from: &str, to: &str| p + move_of(from) - move_of(to);
    let gear_ctr = |g: &GearEl| Vec2::new((g.lo.x + g.hi.x) / 2.0, (g.lo.y + g.hi.y) / 2.0);
    let elev = |l: &str| sp.level(l).map_or(0.0, |x| x.elevation_ft);

    // -- Each circuit's devices: those of its label near its earlier route (a typical room's own
    // circuits first), then the rest of its label on its level. --
    let mut pts_of: HashMap<&str, Vec<Vec2>> = HashMap::new();
    for r in sp.mep.runs.iter().filter(|r| r.system == est || r.system == BRANCH_SYSTEM).take(MAX_RUNS) {
        if let Some(c) = super::printcond::circuit_of_run(r) {
            pts_of.entry(c).or_default().extend(r.points.iter().take(1_000).map(|p| Vec2::new(p[0], p[1])));
        }
    }
    let mut circs: Vec<Circ> = circuit_tags
        .iter()
        .map(|(i, t)| Circ {
            tag: *i,
            label: field_of(t, key::CIRCUIT).unwrap_or_default().to_string(),
            panel: field_of(t, key::PANEL).unwrap_or_default().to_string(),
            level: t.level.clone(),
            devs: Vec::new(),
            gear: None,
            part: String::new(),
        })
        .collect();
    // A circuit whose breaker feeds gear is that feeder (routed with the feeders, by the feeder
    // schedule's conductors and raceway), not a branch circuit to devices.
    let mut fed_as_feeders: Vec<Value> = Vec::new();
    circs.retain(|c| {
        let Some(f) = feeder_of(sp, &c.panel, &c.label) else { return true };
        if let Some(t) = sp.tags.get(c.tag) {
            out.feeders.insert(t.id.clone());
        }
        if fed_as_feeders.len() < MAX_ITEMS {
            fed_as_feeders.push(json!({
                key::CIRCUIT: c.label,
                key::LEVEL: c.level,
                "feeder": f.tag,
                "from": f.from,
                "to": f.to,
                "source": f.source,
            }));
        }
        false
    });
    let feeder_circuits = out.feeders.len();
    let mut by_label: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (ci, c) in circs.iter().enumerate() {
        by_label.entry((c.level.to_ascii_lowercase(), c.label.to_ascii_uppercase())).or_default().push(ci);
    }
    let near = NEAR_RUN_FT * upf;
    let mut no_circuit = 0usize;
    let mut no_tag = 0usize;
    let mut controllers: Vec<usize> = Vec::new();
    // Devices whose label has no circuit tag on their level (resolved below, Q6206), and those
    // with no circuit at all.
    let mut tagless: Vec<usize> = Vec::new();
    let mut uncircuited: Vec<usize> = Vec::new();
    // The low-voltage outlets have no circuit: their pathways are routed below (Q6203).
    let lv_outlets = lv::outlets(d, &devs);
    for (di, dv) in devs.iter().enumerate() {
        if dv.circuit.is_empty() {
            if lv_outlets.contains(&di) {
                continue;
            }
            if dv.controls.is_empty() {
                no_circuit += 1;
                uncircuited.push(di);
            } else {
                controllers.push(di);
            }
            continue;
        }
        let Some(cands) = by_label.get(&(dv.level.to_ascii_lowercase(), dv.circuit.to_ascii_uppercase())) else {
            no_tag += 1;
            tagless.push(di);
            continue;
        };
        // A building circuit (not a typical room's own): its tag's id says (the spec's tag the
        // circuit was read as).
        let room_first = |ci: &usize| sp.tags.get(circs.get(*ci).map_or(usize::MAX, |c| c.tag)).is_none_or(|t| !t.id.contains(":room-"));
        let dist_to = |ci: usize| {
            circs
                .get(ci)
                .and_then(|c| sp.tags.get(c.tag))
                .and_then(|t| pts_of.get(t.id.as_str()))
                .map_or(f64::INFINITY, |ps| ps.iter().map(|p| p.dist(dv.at)).fold(f64::INFINITY, f64::min))
        };
        // A typical room's own circuit of the label in the device's own room (its tag names the
        // room): that one, whatever its estimated route passes (Q6206).
        let own_room = |ci: &usize| {
            !dv.room.trim().is_empty()
                && circs
                    .get(*ci)
                    .and_then(|c| sp.tags.get(c.tag))
                    .and_then(|t| field_of(t, key::ROOM))
                    .is_some_and(|r| r.eq_ignore_ascii_case(dv.room.trim()))
        };
        let mine = cands.iter().copied().filter(|ci| own_room(ci)).min_by(|a, b| dist_to(*a).total_cmp(&dist_to(*b)));
        let best = cands
            .iter()
            .copied()
            .map(|ci| (room_first(&ci), dist_to(ci), ci))
            .min_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap_or(std::cmp::Ordering::Equal));
        // A typical room's circuit takes only the devices by its route or in its room; a building
        // circuit takes its label's devices wherever they are on its level.
        let chosen = mine
            .or_else(|| best.and_then(|(building, dd, ci)| (dd <= near || building).then_some(ci)))
            .or_else(|| cands.iter().copied().find(|ci| room_first(ci)));
        match chosen.and_then(|ci| circs.get_mut(ci)) {
            Some(c) => c.devs.push(di),
            None => {
                no_tag += 1;
                tagless.push(di);
            }
        }
    }
    // -- A label with no circuit tag on its level (Q6206): read through the panel schedules (the
    // panel that lists that number), a tag of the circuit on another level, and the riser; each
    // resolved label its own circuit on the level (a typical room's own in each room, where the
    // label is a typical room's), routed like the rest; the rest listed with why. --
    let base_n = sp.tags.len();
    let mut extra_tags: Vec<ElementTag> = Vec::new();
    let mut resolved_rows: Vec<Value> = Vec::new();
    let mut unresolved_rows: Vec<Value> = Vec::new();
    let no_tag_before = no_tag;
    let mut resolved_devices = 0usize;
    {
        let mut any_level: HashMap<String, Vec<&ElementTag>> = HashMap::new();
        for (_, t) in &circuit_tags {
            if let Some(l) = field_of(t, key::CIRCUIT) {
                any_level.entry(l.to_ascii_uppercase()).or_default().push(t);
            }
        }
        // The panels the sheets' notes name (key notes, the riser's notes).
        let noted = gap::noted_panels(&drawing_texts(d));
        let mut groups: BTreeMap<(String, String, Option<String>), Vec<usize>> = BTreeMap::new();
        for di in &tagless {
            let Some(dv) = devs.get(*di) else { continue };
            let up = dv.circuit.trim().to_ascii_uppercase();
            // A typical room's label (its circuits are the rooms' own, or its panel's schedule is
            // a typical one): a room's own circuit, one per room.
            let panel = super::printcond::parse_circuit(&up).map(|(p, _)| p).unwrap_or_default();
            let typical = any_level.get(&up).is_some_and(|ts| ts.iter().any(|t| t.id.contains(":room-")))
                || sp.mep.panel_schedules.iter().any(|s| s.panel.trim().eq_ignore_ascii_case(&panel) && s.typical_of.is_some());
            let room = if typical { Some(dv.room.trim().to_string()) } else { None };
            groups.entry((dv.level.clone(), up, room)).or_default().push(*di);
        }
        for ((level, up, room), ds) in groups.into_iter().take(MAX_CIRCUITS) {
            let others: Vec<&ElementTag> =
                any_level.get(&up).map(|ts| ts.iter().copied().filter(|t| !same_level(&t.level, &level)).collect()).unwrap_or_default();
            let label = ds.first().and_then(|i| devs.get(*i)).map(|d| d.circuit.trim().to_string()).unwrap_or_else(|| up.clone());
            let kinds: BTreeMap<&str, usize> = ds.iter().filter_map(|i| devs.get(*i)).fold(BTreeMap::new(), |mut m, d| {
                *m.entry(d.kind.as_str()).or_default() += 1;
                m
            });
            match gap::resolve_label(sp, &label, &others, &noted, rl) {
                Ok(r) => {
                    let panel = super::printcond::parse_circuit(&label).map(|(p, _)| p).unwrap_or_default();
                    if feeder_of(sp, &panel, &label).is_some() {
                        unresolved_rows.push(json!({key::LEVEL: level, key::CIRCUIT: label, "devices": ds.len(), "kinds": kinds, "reason": "the schedule's circuit is a feeder to gear: not a branch circuit"}));
                        continue;
                    }
                    let at = ds.first().and_then(|i| devs.get(*i)).map_or(Vec2::new(0.0, 0.0), |d| d.at);
                    let t = gap::resolved_tag(&label, &level, room.as_deref(), [at.x / upf, at.y / upf], &r, ds.len());
                    if resolved_rows.len() < MAX_ITEMS {
                        resolved_rows.push(json!({key::LEVEL: level, key::CIRCUIT: label, key::ROOM: room, "devices": ds.len(), "kinds": kinds, "by": r.by, "source": r.source, "tag": t.id}));
                    }
                    resolved_devices += ds.len();
                    circs.push(Circ { tag: base_n + extra_tags.len(), label, panel, level, devs: ds, gear: None, part: String::new() });
                    extra_tags.push(t);
                }
                Err(why) => {
                    if unresolved_rows.len() < MAX_ITEMS {
                        unresolved_rows.push(
                            json!({key::LEVEL: level, key::CIRCUIT: label, key::ROOM: room, "devices": ds.len(), "kinds": kinds, "reason": why}),
                        );
                    }
                }
            }
        }
    }
    no_tag = no_tag.saturating_sub(resolved_devices);
    // -- A power device the documents put on no circuit (Q6216, trade practice `E-UNCIRCUITED`):
    // the field ties it into its room's own circuit of its kind (the nearest device of its kind in
    // its room that the plans circuit, Q6344); else puts it on a spare of its room's own panel (the
    // panel its room's circuits come from), else of the nearest panel of its level that is no
    // other unit's own panel (the schedule's spares, then its spaces, else a new breaker), a
    // room's such devices sharing one circuit; routed like the rest, its pieces inferred with the
    // rule's basis, never drawn. --
    let mut inferred_rows: Vec<Value> = Vec::new();
    let mut inferred_devs: BTreeSet<usize> = BTreeSet::new();
    let mut joined_rows: Vec<Value> = Vec::new();
    {
        let rule = super::provenance::rule("E-UNCIRCUITED");
        let reach = rule.reach_ft.max(0.0) * upf;
        // A unit's copy (`P-1A`) has its typical panel's schedule (`P`).
        let sched_of = |t: &str| {
            let (a, b) = gap::spare_circuits(sp, t);
            if a.is_empty() && b.is_empty() { t.split_once('-').map(|(p, _)| gap::spare_circuits(sp, p)).unwrap_or((a, b)) } else { (a, b) }
        };
        // Each room's circuited devices (level and room, lower case): (circuit, device).
        let mut in_room: HashMap<(String, String), Vec<(usize, usize)>> = HashMap::new();
        for (ci, c) in circs.iter().enumerate() {
            for d in c.devs.iter().copied() {
                let Some(o) = devs.get(d) else { continue };
                if !o.room.trim().is_empty() {
                    in_room.entry((o.level.to_ascii_lowercase(), o.room.trim().to_ascii_lowercase())).or_default().push((ci, d));
                }
            }
        }
        let mut joins: Vec<(usize, usize)> = Vec::new();
        let mut groups: BTreeMap<(String, String, String), Vec<usize>> = BTreeMap::new();
        for di in &uncircuited {
            let Some(dv) = devs.get(*di) else { continue };
            if !gap::is_power_device(&dv.kind) {
                continue;
            }
            let room = dv.room.trim();
            let mates = in_room.get(&(dv.level.to_ascii_lowercase(), room.to_ascii_lowercase())).map_or(&[][..], Vec::as_slice);
            // Its room's nearest device of its kind on a circuit: that circuit.
            let same_kind = mates
                .iter()
                .filter_map(|(ci, d)| Some((*ci, devs.get(*d)?)))
                .filter(|(_, o)| o.kind.eq_ignore_ascii_case(&dv.kind))
                .min_by(|a, b| a.1.at.dist(dv.at).total_cmp(&b.1.at.dist(dv.at)));
            if !room.is_empty()
                && let Some((ci, o)) = same_kind
            {
                joins.push((ci, *di));
                if joined_rows.len() < MAX_ITEMS {
                    let label = circs.get(ci).map_or_else(String::new, |c| c.label.clone());
                    joined_rows.push(json!({
                        "device": dv.handle.hex(), key::KIND: dv.kind, key::LEVEL: dv.level, key::ROOM: room, key::CIRCUIT: label,
                        "basis": rule.basis_for(&format!("{room} on {}: its room's {} {} is on circuit {label}", dv.level, dv.kind, o.handle.hex())),
                        "made": "inferred",
                    }));
                }
                continue;
            }
            // Its room's own panel: the one most of its room's circuited devices are fed from.
            let mut votes: BTreeMap<String, usize> = BTreeMap::new();
            for (ci, _) in mates {
                if let Some(c) = circs.get(*ci).filter(|c| !c.panel.trim().is_empty()) {
                    *votes.entry(c.panel.trim().to_ascii_uppercase()).or_default() += 1;
                }
            }
            let room_panel = votes.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(p, _)| p);
            // Site gear (the utility's transformer, a pole) feeds no branch circuit in the building.
            let site = |g: &GearEl| sp.mep.equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&g.tag) && super::utilityxfmr::is_site(e));
            let candidates = || gear.iter().filter(|g| same_level(&g.level, &dv.level) && electrical(g) && !site(g));
            // The room's panel: its own copy (`P-<room>`), else the panel itself.
            let own = room_panel.as_ref().and_then(|p| {
                let copy = format!("{p}-{}", room.to_ascii_uppercase());
                candidates().find(|g| g.tag.trim().eq_ignore_ascii_case(&copy)).or_else(|| {
                    candidates()
                        .filter(|g| g.tag.trim().eq_ignore_ascii_case(p))
                        .min_by(|a, b| manhattan(gear_ctr(a), dv.at).total_cmp(&manhattan(gear_ctr(b), dv.at)))
                })
            });
            // Else the nearest in reach, never another unit's own panel.
            let near = own.or_else(|| {
                candidates()
                    .filter(|g| unit_panel_room(sp, &g.tag).is_none_or(|r| r.eq_ignore_ascii_case(room)))
                    .map(|g| (manhattan(gear_ctr(g), dv.at), g))
                    .filter(|(dd, _)| *dd <= reach)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, g)| g)
            });
            if let Some(g) = near {
                groups.entry((dv.level.clone(), g.tag.clone(), room.to_string())).or_default().push(*di);
            }
        }
        for (ci, di) in joins {
            if let Some(c) = circs.get_mut(ci) {
                c.devs.push(di);
                inferred_devs.insert(di);
            }
        }
        // Each panel's spares then its spaces, how many of them are spares, and the next one.
        let mut next: HashMap<String, (Vec<String>, usize, usize)> = HashMap::new();
        for ((level, panel, room), ds) in groups.into_iter().take(MAX_CIRCUITS) {
            let e = next.entry(panel.clone()).or_insert_with(|| {
                let (a, b) = sched_of(&panel);
                let spares = a.len();
                (a.into_iter().chain(b).collect(), spares, 0)
            });
            // A spare is a breaker the panel has; a space only room for a new one (Q6344).
            let (number, breaker) = match e.0.get(e.2) {
                Some(n) if e.2 < e.1 => (n.clone(), format!("spare {n}")),
                Some(n) => (n.clone(), format!("space {n}: a new breaker in it")),
                None => (format!("X{}", e.2.saturating_sub(e.0.len()) + 1), "no spare listed: a new breaker".to_string()),
            };
            e.2 += 1;
            let label = format!("{panel}-{number}");
            let at = ds.first().and_then(|i| devs.get(*i)).map_or(Vec2::new(0.0, 0.0), |d| d.at);
            let kinds: BTreeMap<&str, usize> = ds.iter().filter_map(|i| devs.get(*i)).fold(BTreeMap::new(), |mut m, d| {
                *m.entry(d.kind.as_str()).or_default() += 1;
                m
            });
            let basis = rule.basis_for(&format!("{} on {level}: panel {panel}, {breaker}", if room.is_empty() { "no room" } else { room.as_str() }));
            let r = gap::Resolved { by: "rule", source: basis.clone(), conductors: None, other_tag: None };
            let mut t = gap::resolved_tag(&label, &level, None, [at.x / upf, at.y / upf], &r, ds.len());
            t.set(key::PANEL, panel.clone(), "rule");
            t.set(INFERRED_CIRCUIT, basis.clone(), "rule");
            if inferred_rows.len() < MAX_ITEMS {
                inferred_rows.push(json!({key::LEVEL: level, key::ROOM: room, key::PANEL: panel, "breaker": breaker, key::CIRCUIT: label, "devices": ds.len(), "kinds": kinds, "basis": basis, "made": "inferred"}));
            }
            inferred_devs.extend(ds.iter().copied());
            circs.push(Circ { tag: base_n + extra_tags.len(), label, panel, level, devs: ds, gear: None, part: String::new() });
            extra_tags.push(t);
        }
    }
    let tag_at = |i: usize| -> Option<&ElementTag> { if i < base_n { sp.tags.get(i) } else { extra_tags.get(i - base_n) } };
    // -- A switch or sensor the prints give no circuit to is on the circuit of what it controls
    // (its switch leg): with the circuit most of its luminaires are on, the nearest of them
    // breaking a tie, so its box gets its drop and the leg to them is routed and measured. --
    let mut switch_legs = 0usize;
    let mut switches_unjoined = 0usize;
    if !controllers.is_empty() {
        let dev_at: HashMap<Handle, usize> = devs.iter().enumerate().map(|(i, d)| (d.handle, i)).collect();
        let mut circ_of: HashMap<usize, usize> = HashMap::new();
        for (ci, c) in circs.iter().enumerate() {
            for d in &c.devs {
                circ_of.insert(*d, ci);
            }
        }
        for di in controllers {
            let Some(dv) = devs.get(di) else { continue };
            let mut votes: BTreeMap<usize, (usize, f64)> = BTreeMap::new();
            for t in dv.controls.iter().filter_map(|h| dev_at.get(h)) {
                let Some((ci, other)) = circ_of.get(t).copied().zip(devs.get(*t)) else { continue };
                if !same_level(&other.level, &dv.level) {
                    continue;
                }
                let v = votes.entry(ci).or_insert((0, f64::INFINITY));
                v.0 += 1;
                v.1 = v.1.min(other.at.dist(dv.at));
            }
            let best = votes.into_iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then(b.1.1.total_cmp(&a.1.1))).map(|(ci, _)| ci);
            match best.and_then(|ci| circs.get_mut(ci)) {
                Some(c) => {
                    c.devs.push(di);
                    switch_legs += 1;
                }
                None => {
                    no_circuit += 1;
                    switches_unjoined += 1;
                }
            }
        }
    }

    // -- A circuit of a panel there is one of per unit (`P` → P-1A, P-1B …): its devices split
    // by the nearest copy on their level, each part to its own panel. A typical room's own
    // circuit (stamped from its plan) is never split: the whole of it goes to that room's copy
    // (`P-<room>`), even where a device sits nearer the next unit's copy across the party wall
    // (Q6241); with no copy named for the room, to the copy nearest its devices. --
    let mut split: Vec<Circ> = Vec::new();
    let mut room_own_panel = 0usize;
    for mut c in circs.drain(..) {
        let up = c.panel.to_ascii_uppercase();
        let room = tag_at(c.tag)
            .filter(|t| t.id.contains(":room-"))
            .and_then(|t| field_of(t, key::ROOM))
            .map(|r| r.trim().to_ascii_uppercase())
            .filter(|r| !r.is_empty() && !up.is_empty());
        if let Some(room) = room {
            let own = format!("{up}-{room}");
            c.gear = gear.iter().position(|g| same_level(&g.level, &c.level) && g.tag.trim().to_ascii_uppercase() == own);
            room_own_panel += usize::from(c.gear.is_some());
            split.push(c);
            continue;
        }
        let copies: Vec<usize> = gear
            .iter()
            .enumerate()
            .filter(|(_, g)| same_level(&g.level, &c.level) && !up.is_empty() && g.tag.to_ascii_uppercase().starts_with(&format!("{up}-")))
            .map(|(i, _)| i)
            .collect();
        if copies.len() < 2 || c.devs.len() < 2 {
            split.push(c);
            continue;
        }
        let mut parts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for di in &c.devs {
            let Some(dv) = devs.get(*di) else { continue };
            let near = copies.iter().copied().min_by(|a, b| {
                let d = |i: usize| gear.get(i).map_or(f64::INFINITY, |g| Vec2::new((g.lo.x + g.hi.x) / 2.0, (g.lo.y + g.hi.y) / 2.0).dist(dv.at));
                d(*a).total_cmp(&d(*b))
            });
            if let Some(g) = near {
                parts.entry(g).or_default().push(*di);
            }
        }
        if parts.len() < 2 {
            split.push(c);
            continue;
        }
        for (g, ds) in parts {
            let tag = gear.get(g).map(|x| x.tag.replace(['/', '#', '@'], "-")).unwrap_or_default();
            split.push(Circ {
                tag: c.tag,
                label: c.label.clone(),
                panel: c.panel.clone(),
                level: c.level.clone(),
                devs: ds,
                gear: Some(g),
                part: tag,
            });
        }
    }
    let circs = split;

    // -- What each level gives: floor, ceiling tiers, corridors. --
    // `over`: the highest built ceiling under the run (its rooms'), else the level's ceiling.
    let tiers_of = |level: &str, over: Option<f64>| -> (f64, Vec<f64>) {
        let Some(l) = sp.level(level) else { return (0.0, vec![rl.route.default_ceiling_ft * upf]) };
        let floor = l.elevation_ft * upf;
        // A roof has no ceiling (Q6489): its raceway runs on supports on the deck (the level's
        // elevation is the deck's top), up to the curb band, never a ceiling's height over it.
        if super::wallgen::roof_level(&sp.levels, &l.name) {
            let (low, high) = rl.route.roof_band_ft();
            let step = (rl.route.tier_step_in.max(1.0) / 12.0) * upf;
            let mut tiers = vec![floor + low * upf];
            while let Some(&z) = tiers.last() {
                if z + step > floor + high * upf + 1e-9 || tiers.len() >= 12 {
                    break;
                }
                tiers.push(z + step);
            }
            return (floor, tiers);
        }
        let ceiling = if l.ceiling_ft > 0.0 { l.ceiling_ft } else { rl.route.default_ceiling_ft };
        let ceiling = over.map(|z| (z - floor) / upf).filter(|c| *c > 0.0 && *c < l.height_ft.max(ceiling + 1.0)).unwrap_or(ceiling);
        let z0 = floor + (ceiling + rl.route.above_ceiling_in / 12.0) * upf;
        let mut zmax = floor + (l.height_ft.max(ceiling + 1.0) - rl.route.structure_depth_in / 12.0) * upf;
        // The documents' framing over the level is its structure: the tiers go up through the
        // joists' web (to its hole zone's top), not to a default depth under the floor.
        if let Some(field) = fields.get(&level.to_ascii_lowercase())
            && let (Some(top), Some(bottom)) = (field.framing_top(), field.framing_bottom())
        {
            let keep = (rl.framing.flange_in.max(0.0) + rl.framing.edge_in.max(0.0) + 0.5) / 12.0 * upf;
            if let Some(z) = framing_tier_top(floor, floor + l.height_ft.max(ceiling + 1.0) * upf, bottom, top, keep, upf) {
                zmax = zmax.max(z);
            }
        }
        let step = (rl.route.tier_step_in.max(1.0) / 12.0) * upf;
        let mut tiers = vec![z0];
        while let Some(&z) = tiers.last() {
            if z + step > zmax || tiers.len() >= 12 {
                break;
            }
            tiers.push(z + step);
        }
        (floor, tiers)
    };
    let corridors = |level: &str| -> Vec<[[f64; 2]; 2]> {
        sp.circulation
            .iter()
            .filter(|c| same_level(&c.level, level) && matches!(c.kind, cadaddy_walk3d::CirculationKind::Corridor))
            .flat_map(|c| c.rects.iter().copied())
            .take(2_000)
            .collect()
    };

    // -- The methods: the documents' table by area, the project rule, the default. --
    let approved_ve = super::valueeng::approved_circuits(d);
    let rule_method = d
        .project_rules
        .get(cadaddy_doc::projrules::RuleDomain::WiringMethod, "general")
        .map(|r| r.active.value.trim().to_string())
        .filter(|v| !v.is_empty());
    let has = |text: &str, words: &[String]| words.iter().any(|w| text.contains(w.as_str()));
    let app_for = |area: &str| -> Option<&MethodApp> {
        let mr = &rl.methods;
        let branch: Vec<&MethodApp> = methods
            .applications
            .iter()
            .filter(|a| {
                let up = a.application.to_ascii_uppercase();
                !has(&up, &mr.feeder_words) || has(&up, &mr.branch_words)
            })
            .collect();
        let pick = |pred: &dyn Fn(&str) -> bool| branch.iter().copied().find(|a| pred(&a.application.to_ascii_uppercase()));
        match area {
            "unit" => pick(&|u| has(u, &mr.unit_words))
                .or_else(|| pick(&|u| has(u, &mr.concealed_words) && !has(u, &mr.exposed_words) && !has(u, &mr.below_words))),
            "exposed" => pick(&|u| has(u, &mr.exposed_words) && !has(u, &mr.unit_words)),
            _ => pick(&|u| has(u, &mr.concealed_words) && !has(u, &mr.exposed_words) && !has(u, &mr.unit_words) && !has(u, &mr.below_words)),
        }
    };
    let method_for = |area: &str| -> (String, String, bool, Vec<String>) {
        if let Some(v) = &rule_method {
            let ar = super::mepatoms::rules();
            if let Some((k, _)) = ar.raceway_named(v) {
                return (k.to_string(), format!("project rule wiring_method/general: {v}"), false, Vec::new());
            }
            if let Some((k, _)) = ar.cable_named(v) {
                return (k.to_string(), format!("project rule wiring_method/general: {v}"), true, Vec::new());
            }
        }
        if let Some(a) = app_for(area) {
            let mr = &rl.methods;
            let key = mr.prefer.iter().find(|k| a.methods.contains(k)).or_else(|| a.methods.first());
            if let Some(name) = key.and_then(|k| mr.name_of(k)) {
                let cable = super::mepatoms::rules().raceway_named(name).is_none();
                let allowed: Vec<String> = a.methods.iter().filter_map(|k| mr.name_of(k)).map(str::to_string).collect();
                return (name.to_string(), format!("spec {} {}: {}: {}", a.section, a.item, a.application, allowed.join(", ")), cable, allowed);
            }
        }
        (
            rl.methods.raceway.clone(),
            format!("company default {} (no wiring-methods table read for this area)", rl.methods.raceway),
            false,
            Vec::new(),
        )
    };
    let min_in = methods.min_size_in.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(rl.methods.minimum_size_in.max(0.5));
    let min_src = if methods.min_size_in.is_some() { methods.min_size_source.clone() } else { rl.methods.minimum_source.clone() };
    out.minimum = Some((min_in, min_src.clone()));
    let max_group = methods.max_circuits.unwrap_or(rl.grouping.max_circuits).clamp(1, 12);
    let group_src = if methods.max_circuits.is_some() { methods.max_circuits_source.clone() } else { rl.grouping.source.clone() };
    // The documents' wire-length tables (Q6340): drawn as a grid (by breaker and voltage, any
    // layout) or as single lines (`0-60' = #12`); the drawing's sheets first, else those the job
    // read off its pages and kept in the spec (Q6545: Validate's rule; a PDF job's legend sheet
    // is often not in the drawing).
    let (len_tables, len_from): (Vec<super::wiretable::LengthTable>, Vec<super::wiretable::ReadFrom>) =
        super::wiretable::documents(d, sp, &[]).into_iter().unzip();
    let trip_of = |panel: &str, label: &str| -> Option<f64> {
        let num = super::printcond::parse_circuit(label)?.1;
        let first = num.split(',').next()?.trim().to_string();
        let s = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(panel.trim()))?;
        let c = s.circuits.iter().find(|c| c.number.trim() == first)?;
        let digits: String = c.breaker.chars().skip_while(|ch| !ch.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        digits.parse::<f64>().ok().filter(|a| (5.0..=4000.0).contains(a))
    };

    // The circuit's load from its panel's schedule (VA), for the voltage drop.
    let load_of = |panel: &str, label: &str| -> Option<f64> {
        let num = super::printcond::parse_circuit(label)?.1;
        let first = num.split(',').next()?.trim().to_string();
        let s = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(panel.trim()))?;
        s.circuits.iter().find(|c| c.number.trim() == first)?.load_va.filter(|v| v.is_finite() && *v > 0.0 && *v < 1.0e6)
    };
    // The circuit's schedule row, its poles (the row's, else the label's numbers) and its
    // panel's `volts/phase` (Q6234: the voltage drop at the circuit's own voltage).
    let row_of = |panel: &str, label: &str| {
        let num = super::printcond::parse_circuit(label)?.1;
        let first = num.split(',').next()?.trim().to_string();
        let s = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(panel.trim()))?;
        Some((s, s.circuits.iter().find(|c| c.number.trim() == first)?))
    };
    let poles_of = |panel: &str, label: &str| -> u32 {
        let by_label =
            || super::printcond::parse_circuit(label).map_or(1, |(_, n)| n.split(',').filter(|x| !x.trim().is_empty()).count().min(3) as u32);
        row_of(panel, label).map(|(_, r)| r.poles).filter(|p| *p > 0).unwrap_or_else(by_label).clamp(1, 3)
    };
    let volts_of = |panel: &str| -> Option<String> {
        let s = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(panel.trim()))?;
        s.header.iter().find(|(k, _)| k.to_ascii_lowercase().contains("volt")).map(|(_, v)| v.clone())
    };
    let order_sz = |s: &str| rl.vdrop.sizes.iter().position(|x| x == s).unwrap_or(0);
    // A circuit's given conductors: the plan's, else its schedule row's wire column, else the
    // default; then never under what its breaker allows. The reason, why and source when the
    // sizing set them (the reason empty: the schedule's, no larger than the default).
    let base_conductors = |tag: &ElementTag, panel: &str, label: &str| -> (String, Option<(&'static str, String, &'static str)>) {
        let given = tag.fields.get(key::CONDUCTORS).filter(|f| f.source != "default").map(|f| f.value.clone());
        // A label read as a note before the reader knew better (`PUMP #2`): no size (Q6243).
        let label_note = given.clone().filter(|g| g.contains('#') && super::printcond::conductor_note(g).is_none());
        let given = given.filter(|_| label_note.is_none());
        let mut why: Option<(&'static str, String, &'static str)> =
            label_note.map(|l| ("", format!("`{l}` is a label, not a conductor note: no size read from it"), "rule"));
        let mk = match given {
            // The plan's size, never under its schedule row's wire (Q6340: where the documents
            // give two sizes the field pulls the larger, the plan's kept as the design value).
            Some(v) => match row_of(panel, label).and_then(|(s, r)| gap::schedule_conductors(&r.wire, r.poles.max(1)).map(|m| (m, s, r))) {
                Some((m, s, r)) => {
                    let hot_of = |mk: &str| super::mepatoms::conductor_parts(mk).into_iter().find(|p| !p.2).map(|p| p.1);
                    match (hot_of(&v), hot_of(&m)) {
                        (Some(plan), Some(sched)) if order_sz(&sched) > order_sz(&plan) => {
                            let mut parts = super::mepatoms::conductor_parts(&v);
                            for p in &mut parts {
                                if order_sz(&p.1) < order_sz(&sched) {
                                    p.1 = sched.clone();
                                }
                            }
                            why = Some((
                                size::SCHEDULE_OVER_PLAN,
                                format!(
                                    "{}: the plan's {v} under panel {} circuit {} wire #{sched}{}",
                                    super::provenance::rule("E-CONDUCTOR-LARGER-DOC").basis_for("the larger of the plan's and the schedule's"),
                                    s.panel.trim(),
                                    r.number.trim(),
                                    if s.source.is_empty() { String::new() } else { format!(" ({})", s.source) }
                                ),
                                "schedule",
                            ));
                            makeup_text(&parts)
                        }
                        _ => v,
                    }
                }
                None => v,
            },
            None => match row_of(panel, label).and_then(|(s, r)| gap::schedule_conductors(&r.wire, r.poles.max(1)).map(|m| (m, s, r))) {
                Some((m, s, r)) => {
                    let hot = super::mepatoms::conductor_parts(&m).into_iter().find(|p| !p.2).map(|p| p.1).unwrap_or_default();
                    let bigger = order_sz(&hot) > order_sz("12");
                    let w = format!(
                        "{}: panel {} circuit {} wire #{}{}",
                        size::SCHEDULE,
                        s.panel.trim(),
                        r.number.trim(),
                        hot,
                        if s.source.is_empty() { String::new() } else { format!(" ({})", s.source) }
                    );
                    // The label set aside said beside it.
                    let w = match &why {
                        Some((_, label, _)) => format!("{label}; {w}"),
                        None => w,
                    };
                    why = Some((if bigger { size::SCHEDULE } else { "" }, w, "schedule"));
                    m
                }
                None => super::printcond::DEFAULT_CONDUCTORS.to_string(),
            },
        };
        let mut parts = super::mepatoms::conductor_parts(&mk);
        let ccc: u32 = parts.iter().filter(|p| !p.2).fold(0u32, |n, p| n.saturating_add(p.0));
        let hot = parts.iter().find(|p| !p.2).map(|p| p.1.clone());
        if let Some((need, w)) = hot.and_then(|h| size::breaker_minimum(&h, ccc, trip_of(panel, label), rl)) {
            for p in &mut parts {
                if order_sz(&p.1) < order_sz(&need) {
                    p.1 = need.clone();
                }
            }
            return (makeup_text(&parts), Some((size::BREAKER, w, "rule")));
        }
        (mk, why)
    };
    let mut upsized: Vec<Value> = Vec::new();
    // What drove each upsizing, counted (Q6234).
    let mut sizing: BTreeMap<&'static str, usize> = BTreeMap::new();

    // -- Route each circuit. --
    struct Home {
        circ: usize,
        root: usize,
        gear: Option<usize>,
        level: String,
        len_tree_ft: f64,
        /// Its length past the first box at its whole current: the load moment (Q6234).
        moment_ft: f64,
        cable: bool,
        method: String,
    }
    let mut homes: Vec<Home> = Vec::new();
    let mut clashes: Vec<Value> = Vec::new();
    let mut penetrations: Vec<Value> = Vec::new();
    let mut bored: Vec<Bored> = Vec::new();
    let mut unrouted: Vec<Value> = Vec::new();
    // The circuits with no device in the model: (tag id, label, level, sheet).
    let mut no_device: Vec<(String, String, String, String)> = Vec::new();
    let mut methods_used: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut runs: Vec<MepRun> = Vec::new();
    // The branch legs of circuits in rooms marked exposed: laid on the faces, not concealed.
    let mut exposed_runs: BTreeSet<usize> = BTreeSet::new();
    let mut tags: Vec<ElementTag> = Vec::new();
    // What enters each device's box: count and size, and the circuit (part) whose final size it
    // takes (a circuit upsized for its voltage drop later in the routing), none: as given.
    let mut box_in: HashMap<usize, Vec<(u32, String, Option<String>)>> = HashMap::new();
    let mut in_wall_legs = 0usize;
    // In-wall legs refused because the walls don't hold them all the way (Q6867).
    let mut open_wall_legs = 0usize;
    let mut ceiling_legs = 0usize;
    // Each routed leg's path as a cable runs it where that differs (through the studs).
    let mut cable_paths: Vec<MepRun> = Vec::new();
    let mut stud_legs = 0usize;
    // Each circuit's (part's) lengths: its legs in its area, its share of the homeruns (the
    // lead's homerun, a member's tap), and its conductors' feet with their makeup.
    let mut lens: HashMap<usize, Lens> = HashMap::new();
    let ar = super::mepatoms::rules();
    let box_makeup = ar.makeup_ft.max(0.0);
    let panel_makeup = ar.panel_makeup_ft.max(box_makeup);
    let wires_in = |parts: &[Part]| -> f64 { f64::from(parts.iter().fold(0u32, |n, p| n.saturating_add(p.0))) };
    let mut drops_moved = 0usize;
    let mut drop_clashes = 0usize;
    // The switch loops (Q6206): this circuit's (id → ways), every circuit's tags, the legs.
    let mut switch_tags: BTreeMap<String, u8> = BTreeMap::new();
    let mut loop_tags: Vec<ElementTag> = Vec::new();
    let mut switch_loop_legs = 0usize;
    // Cable legs of circuits fed from below, through the floor framing.
    let mut floor_legs = 0usize;
    // Each circuit's own cable feet by size.
    let mut cable_sizes: HashMap<usize, BTreeMap<String, f64>> = HashMap::new();
    let mut cable_legs: HashMap<usize, BTreeMap<u32, f64>> = HashMap::new();
    // A floor box on the slab on grade is fed from below the slab (trade practice, rules data):
    // its circuit's raceway above the floor takes its buried feed on at a stub in the nearest
    // wall of its room, never rising out of the box through the room. The circuits are routed
    // from the stub; the boxes stand where they were built again after.
    let feeds = floor_feeds(d, sp, &devs, upf, rl);
    let feed_of: HashMap<usize, usize> = feeds.iter().enumerate().map(|(i, f)| (f.dev, i)).collect();
    for f in &feeds {
        if let Some(dv) = devs.get_mut(f.dev) {
            dv.at = f.wall;
            dv.top = f.stub_top;
            dv.face = f.face;
        }
    }
    let mut under_slab_rows: Vec<Value> = Vec::new();
    let mut under_slab_ft = 0.0f64;
    // Each equipment connection's whip on to its equipment's terminal box (Q6624).
    let mut whip_rows: Vec<Value> = Vec::new();
    let mut whip_n = 0usize;
    let mut whip_ft = 0.0f64;
    let mut keynote_taken: BTreeSet<String> = BTreeSet::new();
    let r_of = |size_in: f64| size_in / 24.0 * upf;
    // A raceway laid before that a route crosses at every tier it is otherwise clear at (Q6552):
    // a clash item between the two raceways, for the field to offset.
    let add_crossing = |clashes: &mut Vec<Value>, x: &Crossing, what: &str, circuit: &str, level: &str| {
        if clashes.len() >= MAX_ITEMS {
            return;
        }
        let need = rl.clearance_in("conduit");
        let floor = sp.level(level).map_or(0.0, |l| l.elevation_ft * upf);
        clashes.push(json!({
            key::KIND: "clash",
            "a": {"what": what, key::CIRCUIT: circuit, "trade": "electrical", key::SYSTEM: BRANCH_SYSTEM},
            "b": {"category": "conduit", key::SYSTEM: BRANCH_SYSTEM, key::CIRCUIT: x.other, "trade": "electrical"},
            "pair": "electrical × electrical",
            key::LEVEL: level,
            "at": [r2(x.at.x), r2(x.at.y), r2((x.at.z - floor) / upf)],
            "clearance_in": need,
            "fix": format!(
                "the {what} crosses the raceway of {} at every tier the ceiling space has clear of the other trades: take one over the other ({need} in clear between them) or side by side ({})",
                x.other, rl.route.crossing_source
            ),
        }));
    };
    let add_clash = |clashes: &mut Vec<Value>, field: &Field, b: &Blocked, what: &str, circuit: &str, level: &str, size_in: f64| {
        if clashes.len() >= MAX_ITEMS {
            return;
        }
        let Some(o) = field.obs.get(b.obstacle) else { return };
        let (hx, at) = (o.handle.hex(), [r2(b.at.x), r2(b.at.y)]);
        if clashes
            .iter()
            .any(|c| c["b"]["handle"] == json!(hx) && c["a"]["circuit"] == json!(circuit) && c["at"][0] == json!(at[0]) && c["at"][1] == json!(at[1]))
        {
            return;
        }
        let need = rl.clearance_in(&o.category);
        let floor = sp.level(level).map_or(0.0, |l| l.elevation_ft * upf);
        let over = (o.hi.z + (need + size_in / 2.0) / 12.0 * upf - floor) / upf;
        let under = (o.lo.z - (need + size_in / 2.0) / 12.0 * upf - floor) / upf;
        clashes.push(json!({
            key::KIND: "clash",
            "a": {"what": what, key::CIRCUIT: circuit, "trade": "electrical", key::SYSTEM: BRANCH_SYSTEM},
            "b": {"handle": o.handle.hex(), "category": o.category, key::SYSTEM: o.system, "trade": o.trade},
            "pair": format!("electrical × {}", o.trade),
            key::LEVEL: level,
            "at": [r2(b.at.x), r2(b.at.y), r2((b.z - floor) / upf)],
            "clearance_in": if o.category == FRAMING { 0.0 } else { need },
            // Where the obstacle stands (plan, sheet units, the clearance and the raceway's half
            // around it) and the heights an offset clears it at: what the field's offset takes.
            "obstacle_box": [r2(o.lo.x - (need + size_in / 2.0) / 12.0 * upf), r2(o.lo.y - (need + size_in / 2.0) / 12.0 * upf), r2(o.hi.x + (need + size_in / 2.0) / 12.0 * upf), r2(o.hi.y + (need + size_in / 2.0) / 12.0 * upf)],
            "offset_ft": {"under": r2(under), "over": r2(over)},
            "fix": if o.category == FRAMING {
                if matches!(what, "drop" | "vertical conduit" | "riser") {
                    format!(
                        "the {what} stands in the {} over it: move the box or the {what} into the bay beside it (the member is never notched or bored through a flange)",
                        o.system
                    )
                } else {
                    format!(
                        "{} ({}) at every tier of the ceiling space: keep the run in the bay along the members, cross the {} in its web's hole zone ({} in flanges, {} in of web kept, holes bigger than {} in not bored, {} ft from the bearing for the largest), or have the joist maker check the hole",
                        if b.why.is_empty() { "the framing stops it" } else { b.why },
                        o.system,
                        o.system,
                        rl.framing.flange_in,
                        rl.framing.edge_in,
                        rl.framing.min_end_ft.last().map_or(0.0, |r| r[0]),
                        rl.framing.min_end_ft.last().map_or(0.0, |r| r[1]),
                    )
                }
            } else if matches!(what, "drop" | "vertical conduit" | "riser") {
                format!(
                    "the {what} can't stand clear of the {} {} (over its box or within {} ft along its wall): move the box or the {} sideways, or coordinate a sleeve with the {} trade",
                    o.category, o.system, rl.route.drop_reach_ft, o.category, o.trade
                )
            } else {
                format!(
                    "no square route at the level's tiers clears the {} {}: offset under it (bottom of conduit {:.2} ft AFF) or over it ({:.2} ft AFF), or coordinate a sleeve with the {} trade",
                    o.category, o.system, under, over, o.trade
                )
            },
        }));
    };
    // The circuits whose boxes branch rather than chain (Q6340).
    let mut branched_rows: Vec<Value> = Vec::new();
    let mut branched_n = 0usize;
    // Each routed circuit's wiring order as built (Q6551): its homerun's box and every joint
    // from its line side to its load side ([`Wiring`]).
    let mut wiring_rows: Vec<Value> = Vec::new();
    for (ci, c) in circs.iter().enumerate() {
        if runs.len() >= MAX_RUNS {
            break;
        }
        let Some(tag) = tag_at(c.tag) else { continue };
        let members: Vec<&Dev> = c.devs.iter().filter_map(|i| devs.get(*i)).collect();
        if members.is_empty() {
            // A circuit whose loads all stand on the site: its buried raceway carries it (Q6677).
            if site_fed.circuits.contains(&(c.level.to_ascii_lowercase(), c.label.trim().to_ascii_uppercase())) {
                out.site.insert(tag.id.clone());
                continue;
            }
            // Listed after the routing, unless its label is routed under another of its tags.
            no_device.push((tag.id.clone(), c.label.clone(), c.level.clone(), tag_sheet(tag)));
            continue;
        }
        let field = fields.get(&c.level.to_ascii_lowercase()).unwrap_or(&empty);
        // Over the highest ceiling of its boxes' rooms.
        let over = members.iter().filter_map(|m| box_ceiling(&c.level, m.at, m.face)).fold(None, |a: Option<f64>, z| Some(a.map_or(z, |a| a.max(z))));
        let (floor, tiers) = tiers_of(&c.level, over);
        // The area: a typical room's own (a unit), an exposed room's, else concealed.
        let room_up = members.iter().map(|m| m.room.to_ascii_uppercase()).collect::<Vec<_>>().join(" ");
        let area = if tag.id.contains(":room-") || has(&room_up, &rl.methods.unit_words) {
            "unit"
        } else if has(&room_up, &rl.methods.exposed_rooms) {
            "exposed"
        } else {
            "concealed"
        };
        let (method, msrc, cable, allowed) = method_for(area);
        // An approved (or chosen) value engineering alternative keeps its cable on every route.
        let (method, msrc, cable) = match approved_ve.get(tag.id.as_str()) {
            Some((m, why)) => (m.clone(), format!("{why}: {m}"), super::mepatoms::rules().cable_named(m).is_some()),
            None => (method, msrc, cable),
        };
        let e = methods_used.entry(format!("{area}: {method}")).or_insert((0, msrc.clone()));
        e.0 += 1;
        // The panel: this level's gear of the circuit's panel nearest the devices.
        let centre = members.iter().fold(Vec2::new(0.0, 0.0), |s, m| s + m.at) * (1.0 / members.len() as f64);
        let room_circuit = tag.id.contains(":room-");
        let panel_up = c.panel.to_ascii_uppercase();
        let gi = c.gear.or_else(|| {
            gear.iter()
                .enumerate()
                .filter(|(_, g)| {
                    let t = g.tag.to_ascii_uppercase();
                    same_level(&g.level, &c.level) && !panel_up.is_empty() && (t == panel_up || t.starts_with(&format!("{panel_up}-")))
                })
                .map(|(i, g)| {
                    (i, g.tag.trim().eq_ignore_ascii_case(&panel_up), Vec2::new((g.lo.x + g.hi.x) / 2.0, (g.lo.y + g.hi.y) / 2.0).dist(centre))
                })
                // A typical room's copy of its panel is its own only when near it; the building's
                // panel itself (no copy per room) feeds the room's circuit from wherever it is.
                .filter(|(_, itself, dd)| !room_circuit || *itself || *dd <= ROOM_PANEL_FT * upf)
                .map(|(i, _, dd)| (i, dd))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
        // None of its panel on its level: that panel (its own tag, not a unit's copy) on another
        // storey, the nearest, reached by a riser through the floors between.
        let gi = gi.or_else(|| {
            if panel_up.is_empty() {
                return None;
            }
            let here = elev(&c.level);
            gear.iter()
                .enumerate()
                .filter(|(_, g)| !same_level(&g.level, &c.level) && g.tag.eq_ignore_ascii_case(&c.panel))
                .map(|(i, g)| (i, (elev(&g.level) - here).abs(), carry(gear_ctr(g), &g.level, &c.level).dist(centre)))
                .min_by(|a, b| (a.1, a.2).partial_cmp(&(b.1, b.2)).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _, _)| i)
        });
        let panel_at = gi.and_then(|i| gear.get(i)).map(|g| carry(gear_ctr(g), &g.level, &c.level));
        // Its panel on a lower storey: the circuit is fed from below.
        let fed_below = gi.and_then(|i| gear.get(i)).is_some_and(|g| elev(&g.level) + 1e-6 < elev(&c.level));
        let pts: Vec<Vec2> = members.iter().map(|m| m.at).collect();
        let nearest_panel = |cand: &[usize]| {
            panel_at.and_then(|p| {
                cand.iter().copied().min_by(|a, b| {
                    let d = |i: usize| pts.get(i).map_or(f64::INFINITY, |q| manhattan(*q, p));
                    d(*a).total_cmp(&d(*b))
                })
            })
        };
        // A switch's box is the end of its own loop (Q6206): the circuit's other devices joined
        // device to device, each switch on a leg of its own from the nearest of what it controls
        // (else the nearest of the rest). All switches, or none: device to device.
        // A floor box fed from below the slab is such an end too: its one buried raceway comes up
        // at one stub, where one raceway takes it on (no box there for a second).
        let fed = |i: usize| c.devs.get(i).is_some_and(|d| feed_of.contains_key(d));
        let core: Vec<usize> = (0..members.len()).filter(|i| members.get(*i).is_some_and(|m| !m.switch) && !fed(*i)).collect();
        // The circuit's given conductors (the plan's, else its schedule row's; never under what
        // its breaker allows) and how far they reach: the documents' length table for its
        // breaker and voltage, else the voltage drop at its load (Q6340).
        let (makeup, base_why) = base_conductors(tag, &c.panel, &c.label);
        let given_hot = super::mepatoms::conductor_parts(&makeup).into_iter().find(|p| !p.2).map_or_else(|| "12".to_string(), |p| p.1);
        let reach = {
            let sup = size::supply(poles_of(&c.panel, &c.label), volts_of(&c.panel).as_deref(), &c.panel, rl);
            let trip = trip_of(&c.panel, &c.label);
            let amps = match load_of(&c.panel, &c.label) {
                Some(va) => sup.amps(va),
                None => trip.unwrap_or(rl.vdrop.breaker_a) * rl.vdrop.load_pct / 100.0,
            };
            reach_ft(&given_hot, &len_tables, trip, &sup, amps, rl)
        };
        // A tree's way from the panel to its farthest box (ft): the panel to the homerun's box,
        // then along its joints, each up from its boxes to the ceiling space and down.
        let tier0 = tiers.first().copied().unwrap_or(floor + rl.route.default_ceiling_ft * upf);
        let tree_ft = |at: &[Vec2], tops: &[f64], root: usize, tree: &[(usize, usize)]| -> f64 {
            let rise = |i: usize| tops.get(i).map_or(0.0, |t| (tier0 - t).max(0.0));
            let mut back = vec![f64::NAN; at.len()];
            if let Some(x) = back.get_mut(root) {
                *x = 0.0;
            }
            for (u, v) in tree {
                let (Some(a), Some(b)) = (at.get(*u), at.get(*v)) else { continue };
                let w = back.get(*u).copied().unwrap_or(f64::NAN) + (manhattan(*a, *b) + rise(*u) + rise(*v)) / upf;
                if let Some(x) = back.get_mut(*v) {
                    *x = w;
                }
            }
            let home = panel_at.zip(at.get(root)).map_or(0.0, |(p, q)| manhattan(*q, p) / upf);
            home + back.iter().copied().filter(|x| x.is_finite()).fold(0.0, f64::max)
        };
        // Chained box to box, as the trade joins a circuit's boxes; where the chain runs past what
        // its conductors reach, its boxes branch instead when that brings the farthest nearer
        // (trade practice, rules `route.branch_*`): the field keeps a unit's circuit near the
        // unit's size rather than pulling larger wire round the room.
        let mut branched: Option<(f64, f64, f64, String)> = None;
        let mut tree_for = |at: &[Vec2], tops: &[f64], root: usize| -> Vec<(usize, usize)> {
            let chain = spanning_tree(at, root);
            let Some((reach_ft, by)) = reach.clone() else { return chain };
            let chain_ft = tree_ft(at, tops, root, &chain);
            if chain_ft <= reach_ft {
                return chain;
            }
            let (rj, bj, w) = rl.route.branching();
            let rises: Vec<f64> = tops.iter().map(|t| (tier0 - t).max(0.0)).collect();
            let br = branch_tree(at, &rises, root, rj, bj, w);
            let br_ft = tree_ft(at, tops, root, &br);
            if br.len() == chain.len() && br_ft + 0.5 < chain_ft {
                branched = Some((chain_ft, br_ft, reach_ft, by));
                br
            } else {
                chain
            }
        };
        let tops: Vec<f64> = members.iter().map(|m| m.top).collect();
        let (root, tree) = if core.is_empty() || core.len() == members.len() {
            let all: Vec<usize> = (0..members.len()).collect();
            let root = nearest_panel(&all).unwrap_or(0);
            (root, tree_for(&pts, &tops, root))
        } else {
            let cpts: Vec<Vec2> = core.iter().filter_map(|i| pts.get(*i).copied()).collect();
            let local: Vec<usize> = (0..core.len()).collect();
            let croot = panel_at
                .and_then(|p| {
                    local.iter().copied().min_by(|a, b| {
                        let d = |i: usize| cpts.get(i).map_or(f64::INFINITY, |q| manhattan(*q, p));
                        d(*a).total_cmp(&d(*b))
                    })
                })
                .unwrap_or(0);
            let ctops: Vec<f64> = core.iter().filter_map(|i| tops.get(*i).copied()).collect();
            let mut t: Vec<(usize, usize)> =
                tree_for(&cpts, &ctops, croot).into_iter().filter_map(|(a, b)| Some((*core.get(a)?, *core.get(b)?))).collect();
            for (i, m) in members.iter().enumerate().filter(|(i, m)| m.switch || fed(*i)) {
                let ctl: Vec<usize> = core.iter().copied().filter(|j| members.get(*j).is_some_and(|x| m.controls.contains(&x.handle))).collect();
                let pool = if ctl.is_empty() { &core } else { &ctl };
                let near = pool.iter().copied().min_by(|a, b| {
                    let d = |j: usize| pts.get(j).map_or(f64::INFINITY, |q| manhattan(*q, m.at));
                    d(*a).total_cmp(&d(*b))
                });
                if let Some(j) = near {
                    t.push((j, i));
                }
            }
            (core.get(croot).copied().unwrap_or(0), t)
        };
        let size = min_in;
        // A part of a split circuit is its own (the circuit's id and its panel's).
        let cid = if c.part.is_empty() { tag.id.clone() } else { format!("{}@{}", tag.id, c.part) };
        {
            let hex = |i: &usize| members.get(*i).map(|m| m.handle.hex());
            let joints: Vec<Value> = tree.iter().filter_map(|(u, v)| Some(json!([hex(u)?, hex(v)?]))).collect();
            wiring_rows.push(json!({
                key::CIRCUIT: cid, "label": c.label, key::LEVEL: c.level, key::PANEL: c.panel,
                // No panel to run its homerun to: where the power comes in isn't known.
                "home": gi.and_then(|_| hex(&root)),
                "devices": members.iter().map(|m| m.handle.hex()).collect::<Vec<_>>(),
                "joints": joints,
            }));
        }
        let mut leg_n = 0usize;
        let mut tree_len = 0.0;
        let mut edge_ft: Vec<(usize, usize, f64)> = Vec::new();
        // The circuit's own makeup per leg (two conductors and a ground, or what the tag says):
        // its given size, above (Q6234).
        let parts = super::mepatoms::conductor_parts(&makeup);
        let hots: Vec<(u32, String)> = parts.iter().filter(|p| !p.2).map(|p| (p.0, p.1.clone())).collect();
        for (u, v) in &tree {
            let (Some(a), Some(b)) = (members.get(*u), members.get(*v)) else { continue };
            leg_n += 1;
            let before = tree_len;
            let same_wall = match (a.face, b.face) {
                (Some(fa), Some(fb)) => {
                    fa.dot(fb) > 0.9 && (b.at - a.at).dot(fa).abs() < 0.75 * upf && a.at.dist(b.at) <= rl.route.in_wall_max_ft * upf
                }
                _ => false,
            };
            let mut r = super::printcond::run(BRANCH_SYSTEM, &c.level, &tag_sheet(tag), Vec::new(), size, 0.0);
            // A cable between two boxes of a room's walls runs through the studs.
            // Through the studs where both boxes are in the room's walls; else, fed from below,
            // through the floor framing (Q6206).
            let in_studs = stud_path((a.at, a.top, a.face, &a.room), (b.at, b.top, b.face, &b.room), floor, upf, rl);
            // The studs are bored in their middle: the leg along the wall runs in the wall's
            // middle, not at the boxes' line (Q6622).
            let middle = |dv: &Dev, z: f64| dv.face.and_then(|f| wall_middle(&wall_pieces, &dv.level, dv.at, f, z, upf));
            let to_middle = |pts: Vec<[f64; 2]>, bot: Vec<f64>| -> (Vec<[f64; 2]>, Vec<f64>) {
                let z = bot.get(1).map_or(floor, |z| floor + z * upf);
                through_wall_middle(&pts, &bot, (middle(a, z), a.face), (middle(b, z), b.face), upf).unwrap_or((pts, bot))
            };
            // Only a leg the walls hold all the way (Q6867): one whose jog or corner falls in the
            // room (faces far apart, walls that never meet) goes over the ceiling instead.
            let held = |pts: &[[f64; 2]], bot: &[f64]| in_wall_bodies(&wall_pieces, &c.level, pts, bot, floor, upf);
            let in_studs = in_studs.map(|(p, b)| to_middle(p, b));
            let open_studs = in_studs.as_ref().is_some_and(|(p, b)| !held(p, b));
            let in_studs = in_studs.filter(|_| !open_studs);
            let along_wall = same_wall.then(|| {
                let zw = a.top.max(b.top) + rl.route.in_wall_above_box_in / 12.0 * upf;
                // Along its wall, whichever way the wall runs, then square across to the other
                // box where the two faces are a little apart (a jog in the wall), never a
                // diagonal through the studs.
                let jog = a.face.map(|f| a.at + Vec2::new(-f.y, f.x) * (b.at - a.at).dot(Vec2::new(-f.y, f.x)));
                let mut plan = vec![[a.at.x, a.at.y], [a.at.x, a.at.y]];
                let mut bot = vec![(a.top - floor) / upf, (zw - floor) / upf];
                if let Some(c) = jog.filter(|c| c.dist(a.at) > upf / 96.0 && c.dist(b.at) > upf / 96.0) {
                    plan.push([c.x, c.y]);
                    bot.push((zw - floor) / upf);
                }
                plan.extend([[b.at.x, b.at.y], [b.at.x, b.at.y]]);
                bot.push((b.top - floor) / upf);
                to_middle(plan, bot)
            });
            let open_along = along_wall.as_ref().is_some_and(|(p, b)| !held(p, b));
            let along_wall = along_wall.filter(|_| !open_along);
            open_wall_legs += usize::from(open_studs && cable) + usize::from(open_along && !(cable && in_studs.is_some()));
            let by_floor = in_studs.is_none() && fed_below;
            floor_legs += usize::from(by_floor);
            let stud = in_studs.or_else(|| by_floor.then(|| floor_path((a.at, a.top), (b.at, b.top), floor, upf, rl)));
            if let Some((pts, bot)) = stud.as_ref().filter(|_| cable) {
                in_wall_legs += 1;
                stud_legs += 1;
                r.points = pts.clone();
                r.bottoms_ft = bot.clone();
                r.source_sheet = IN_WALL.into();
                tree_len += run_ft(&r, upf);
            } else if let Some((plan, bot)) = along_wall {
                // Along the wall between the boxes: through the bored studs above them.
                in_wall_legs += 1;
                r.points = plan;
                r.source_sheet = IN_WALL.into();
                r.bottoms_ft = bot;
                tree_len += run_ft(&r, upf);
            } else {
                ceiling_legs += 1;
                // Over the highest ceiling on its way (a room it crosses may be higher than its
                // boxes' rooms): never exposed under a finished ceiling.
                let way = way_ceiling(&c.level, a.at, b.at).filter(|z| over.is_none_or(|o| *z > o + upf / 96.0));
                let leg_tiers = way.map(|z| tiers_of(&c.level, Some(z)).1);
                let tiers = leg_tiers.as_deref().unwrap_or(&tiers);
                // Each end rises over its box, or along its wall where that is blocked.
                let z0 = tiers.first().copied().unwrap_or(a.top.max(b.top));
                let own: Vec<Handle> = gi.and_then(|i| gear.get(i)).map(|g| g.handle).into_iter().collect();
                let (qa, ja, ba) =
                    rise_across(&a.across, a.at, a.top, a.face, z0, r_of(size), field, upf, &own, &units_over(a, field, upf, rl), &c.label, rl);
                let (qb, jb, bb) =
                    rise_across(&b.across, b.at, b.top, b.face, z0, r_of(size), field, upf, &own, &units_over(b, field, upf, rl), &c.label, rl);
                drops_moved += usize::from(qa.dist(a.at) > upf / 96.0) + usize::from(qb.dist(b.at) > upf / 96.0);
                let leg = route_leg_of(qa, qb, tiers, r_of(size), field, upf, &[], &c.label, rl);
                for bl in &leg.blocked {
                    add_clash(&mut clashes, field, bl, "branch conduit", &c.label, &c.level, size);
                }
                for (blk, q) in [(ba, qa), (bb, qb)] {
                    if let Some(i) = blk {
                        drop_clashes += 1;
                        add_clash(
                            &mut clashes,
                            field,
                            &Blocked { obstacle: i, at: Vec3::new(q.x, q.y, z0), z: z0, why: "" },
                            "drop",
                            &c.label,
                            &c.level,
                            size,
                        );
                    }
                }
                let mut cols = Vec::new();
                leg_columns(&leg, z0, r_of(size), field, upf, &[], rl, &mut cols);
                for bl in &cols {
                    drop_clashes += 1;
                    add_clash(&mut clashes, field, bl, "vertical conduit", &c.label, &c.level, size);
                }
                let (mut pts, mut bot) = from_box(a.at, a.top, (qa, ja), &leg, floor, upf);
                to_box(&mut pts, &mut bot, b.at, b.top, (qb, jb), floor, upf);
                r.points = pts;
                r.bottoms_ft = bot;
                // Laid: the routes after it keep clear of it (Q6552).
                field.lay_run(&r, floor, upf, &c.label);
                for x in &leg.crossings {
                    add_crossing(&mut clashes, x, "branch conduit", &c.label, &c.level);
                }
                tree_len += run_ft(&r, upf);
                penetrate(&mut penetrations, &rated, &c.level, &leg, &c.label, size, upf, floor, rl);
                for bl in bore(&mut bored, field, &leg, &c.label, &c.level, size, upf, rl) {
                    add_clash(&mut clashes, field, &bl, "branch conduit", &c.label, &c.level, size);
                }
            }
            edge_ft.push((*u, *v, tree_len - before));
            // A leg into a switch's box carries the switch loop (Q6206): the line, the switched
            // leg(s), the travelers and the grounded conductor (rules data), its own conductors.
            let ways = [a, b].iter().filter(|m| m.switch).map(|m| m.ways).max();
            let (leg_parts, leg_id) = match ways {
                Some(w) => {
                    let hot = hots.first().map_or_else(|| "12".to_string(), |h| h.1.clone());
                    let mk = gap::switch_leg_makeup(&hot, w);
                    let lp = super::mepatoms::conductor_parts(&mk);
                    let id = format!("{cid}~sw{}", lp.iter().filter(|p| !p.2).map(|p| p.0).sum::<u32>());
                    switch_tags.entry(id.clone()).or_insert(w);
                    switch_loop_legs += 1;
                    (lp, id)
                }
                None => (parts.clone(), cid.clone()),
            };
            r.id = format!("{leg_id}#{leg_n}");
            r.size_source = format!("minimum: {min_src}");
            r.height_source = ROUTED.into();
            // The circuit's own cable on this leg: through the studs where it runs there.
            let mut cable_leg_ft = run_ft(&r, upf);
            if let Some((pts, bot)) = stud.clone() {
                let mut alt = r.clone();
                alt.points = pts;
                alt.bottoms_ft = bot;
                alt.source_sheet = IN_WALL.into();
                cable_leg_ft = run_ft(&alt, upf);
                if !cable && cable_paths.len() < MAX_RUNS {
                    cable_paths.push(alt);
                }
            }
            let l = lens.entry(ci).or_default();
            let ft = run_ft(&r, upf);
            l.in_area += ft;
            l.wire += (ft + 2.0 * box_makeup) * wires_in(&leg_parts);
            l.own_wire += (ft + 2.0 * box_makeup) * wires_in(&leg_parts);
            l.cable += cable_leg_ft + 2.0 * box_makeup;
            // By its insulated count (0: the circuit's own conductors), sized once the circuit is.
            let loop_n = if ways.is_some() { leg_parts.iter().filter(|p| !p.2).map(|p| p.0).sum::<u32>() } else { 0 };
            *cable_legs.entry(ci).or_default().entry(loop_n).or_default() += cable_leg_ft + 2.0 * box_makeup;
            if area == "exposed" {
                exposed_runs.insert(runs.len());
            }
            runs.push(r);
            let leg_hots: Vec<(u32, String)> = leg_parts.iter().filter(|p| !p.2).map(|p| (p.0, p.1.clone())).collect();
            for end in [*u, *v] {
                box_in
                    .entry(c.devs.get(end).copied().unwrap_or(usize::MAX))
                    .or_default()
                    .extend(leg_hots.iter().map(|(n, sz)| (*n, sz.clone(), Some(cid.clone()))));
            }
        }
        // Each floor box of the circuit on the slab on grade: its buried feed from the box, under
        // the slab, up in the wall where the legs above the floor take it on (the keynote's
        // under-slab conduit where the keynotes built one: the circuit's own now).
        for di in &c.devs {
            let Some(f) = feed_of.get(di).and_then(|i| feeds.get(*i)) else { continue };
            if runs.len() >= MAX_RUNS {
                break;
            }
            leg_n += 1;
            let mut r = super::printcond::run(BRANCH_SYSTEM, &c.level, &tag_sheet(tag), f.points.clone(), size.max(f.size_in), 0.0);
            r.bottoms_ft = f.bottoms_ft.clone();
            r.id = format!("{cid}#{leg_n}");
            r.size_source = if f.size_source.is_empty() {
                format!("minimum: {min_src}")
            } else {
                format!("{} (the floor box's circuit; not under the minimum: {min_src})", f.size_source)
            };
            r.height_source = ROUTED.into();
            r.basis = f.called.clone();
            let ft = run_ft(&r, upf);
            under_slab_ft += ft;
            let l = lens.entry(ci).or_default();
            l.in_area += ft;
            l.wire += ft * wires_in(&parts);
            l.own_wire += ft * wires_in(&parts);
            l.cable += ft;
            *cable_legs.entry(ci).or_default().entry(0).or_default() += ft;
            if let Some(k) = &f.keynote {
                keynote_taken.insert(k.clone());
            }
            if under_slab_rows.len() < MAX_ITEMS {
                under_slab_rows.push(json!({
                    key::CIRCUIT: c.label, key::LEVEL: c.level, "box": devs.get(*di).map(|d| d.handle.hex()).unwrap_or_default(),
                    "at": [r2(f.box_at.x), r2(f.box_at.y)], "stub_at": [r2(f.wall.x), r2(f.wall.y)], "length_ft": r1(ft),
                    "size_in": r.size_in[0], "keynote_run": f.keynote, "basis": f.called,
                }));
            }
            runs.push(r);
        }
        // A connection that serves a piece of equipment (its disconnect beside it, Q6624): the
        // circuit goes on from it to the equipment's terminal box, square along the plan's axes
        // at the connection's middle height, up or down to the housing at its end (the field's
        // whip: rules `E-EQUIP-DISCONNECT`).
        for m in &members {
            let Some((eh, mid)) = m.serves else { continue };
            let Some(g) = gear.iter().find(|g| g.handle == eh) else { continue };
            if runs.len() >= MAX_RUNS {
                break;
            }
            let end = Vec2::new(m.at.x.clamp(g.lo.x, g.hi.x), m.at.y.clamp(g.lo.y, g.hi.y));
            if end.dist(m.at) <= upf / 96.0 {
                continue;
            }
            let rad = r_of(size);
            let z_end = mid.clamp(g.lo.z + rad, (g.hi.z - rad).max(g.lo.z + rad));
            let bot = |z: f64| (z - rad - floor) / upf;
            // Across at the connection's height: one bottom per segment (the spec's shape, Q6662).
            let mut pts = vec![[m.at.x, m.at.y]];
            let corner = Vec2::new(end.x, m.at.y);
            if corner.dist(m.at) > upf / 96.0 && corner.dist(end) > upf / 96.0 {
                pts.push([corner.x, corner.y]);
            }
            pts.push([end.x, end.y]);
            let basis = format!(
                "the whip from its connection to {}'s terminal box: {}",
                g.tag,
                super::provenance::rule(super::equipdisc::RULE).basis_for("")
            );
            leg_n += 1;
            let mut r = super::printcond::run(BRANCH_SYSTEM, &c.level, &tag_sheet(tag), pts, size, bot(mid));
            r.id = format!("{cid}#{leg_n}");
            r.size_source = format!("minimum: {min_src}");
            r.height_source = ROUTED.into();
            r.basis = basis.clone();
            let mut ft = run_ft(&r, upf);
            // Up or down into the housing at its end: a riser of its own (a run's drop is at a
            // corner between two of its segments, and the whip ends there).
            let drop = (z_end - mid).abs() > upf / 96.0 && runs.len() + 1 < MAX_RUNS;
            let riser = drop.then(|| {
                let (lo, hi) = (bot(mid.min(z_end)), bot(mid.max(z_end)));
                let mut v = super::printcond::run(BRANCH_SYSTEM, &c.level, &tag_sheet(tag), vec![[end.x, end.y]], size, lo);
                v.top_ft = Some(hi);
                v.size_source = r.size_source.clone();
                v.height_source = ROUTED.into();
                v.basis = basis;
                v
            });
            if let Some(v) = &riser {
                ft += run_ft(v, upf);
            }
            whip_n += 1;
            whip_ft += ft;
            let l = lens.entry(ci).or_default();
            l.in_area += ft;
            l.wire += (ft + box_makeup) * wires_in(&parts);
            l.own_wire += (ft + box_makeup) * wires_in(&parts);
            l.cable += ft + box_makeup;
            *cable_legs.entry(ci).or_default().entry(0).or_default() += ft + box_makeup;
            if whip_rows.len() < MAX_ITEMS {
                whip_rows.push(json!({
                    key::CIRCUIT: c.label, key::LEVEL: c.level, "equipment": g.tag, "connection": m.handle.hex(),
                    "length_ft": r1(ft), "end": [r2(end.x), r2(end.y), r2((z_end - floor) / upf)],
                }));
            }
            runs.push(r);
            if let Some(mut v) = riser {
                leg_n += 1;
                v.id = format!("{cid}#{leg_n}");
                runs.push(v);
            }
        }
        let mut t = tag.clone();
        if let Some((chain_ft, br_ft, reach_ft, by)) = &branched {
            branched_n += 1;
            let why = format!(
                "chained its farthest box is {chain_ft:.0} ft from the panel, past the {reach_ft:.0} ft #{given_hot} reaches ({by}); branched: {br_ft:.0} ft ({})",
                rl.route.branch_source
            );
            t.set("device_tree", why.clone(), "rule");
            if branched_rows.len() < MAX_ITEMS {
                branched_rows.push(json!({key::CIRCUIT: c.label, key::LEVEL: c.level, "conductor": format!("#{given_hot}"), "reach_ft": r1(*reach_ft), "by": by, "chained_ft": r1(*chain_ft), "branched_ft": r1(*br_ft)}));
            }
        }
        if !c.part.is_empty() {
            t.id = cid.clone();
            t.set(key::SPLIT_OF, tag.id.clone(), "computed");
            t.set("panel_copy", c.part.clone(), "computed");
        }
        if let Some((reason, why, src)) = &base_why {
            t.set(key::CONDUCTORS, makeup.clone(), src);
            t.set("conductor_size", why.clone(), src);
            if !reason.is_empty() {
                *sizing.entry(*reason).or_default() += 1;
            }
            if upsized.len() < MAX_ITEMS && (*reason == size::BREAKER || *reason == size::SCHEDULE_OVER_PLAN) {
                let given = field_of(tag, key::CONDUCTORS).unwrap_or(super::printcond::DEFAULT_CONDUCTORS);
                upsized.push(json!({key::CIRCUIT: c.label, key::LEVEL: c.level, "from": given, "to": makeup, "reason": reason, "why": why}));
            }
            // The plan's size against the schedule's (Q6340): corrected, the plan's kept.
            if *reason == size::SCHEDULE_OVER_PLAN && !t.fields.contains_key(DESIGN_CONDUCTORS) {
                let given = tag.fields.get(key::CONDUCTORS).map(|f| (f.value.clone(), f.source.clone()));
                if let Some((v, src)) = given {
                    t.set(DESIGN_CONDUCTORS, v, &src);
                }
                t.set(CORRECTION_CONDUCTORS, why.clone(), "rule");
            }
        }
        t.set("route", ROUTED, "computed");
        t.set(
            "conduit",
            method.clone(),
            if msrc.starts_with("spec") {
                "spec"
            } else if msrc.starts_with("project") || approved_ve.contains_key(tag.id.as_str()) {
                "rule"
            } else {
                "default"
            },
        );
        t.set("wiring_method", format!("{method}: {msrc}"), "computed");
        if !allowed.is_empty() {
            t.set("methods_allowed", allowed.join(", "), "spec");
        }
        t.set("area", area, "computed");
        t.set("devices", members.len().to_string(), "computed");
        let gi_other = gi
            .is_none()
            .then(|| gear.iter().find(|g| !panel_up.is_empty() && g.tag.eq_ignore_ascii_case(&c.panel)).map(|g| g.level.clone()))
            .flatten();
        match (gi, gi_other) {
            (Some(_), _) => {}
            (None, Some(other)) => unrouted
                .push(json!({key::CIRCUIT: c.label, key::LEVEL: c.level, "reason": format!("its panel {} is on {other}: no riser to it", c.panel)})),
            (None, None) => unrouted
                .push(json!({key::CIRCUIT: c.label, key::LEVEL: c.level, "reason": format!("panel {} is not in the model: no homerun", c.panel)})),
        }
        // The farthest device along the joints from the root: the voltage drop's length.
        let mut far = vec![f64::NAN; members.len()];
        if let Some(x) = far.get_mut(root) {
            *x = 0.0;
        }
        for _ in 0..members.len() {
            let mut changed = false;
            for (u, v, ft) in &edge_ft {
                let (du, dv) = (far.get(*u).copied().unwrap_or(f64::NAN), far.get(*v).copied().unwrap_or(f64::NAN));
                if du.is_finite() && !dv.is_finite() {
                    if let Some(x) = far.get_mut(*v) {
                        *x = du + ft;
                        changed = true;
                    }
                } else if dv.is_finite()
                    && !du.is_finite()
                    && let Some(x) = far.get_mut(*u)
                {
                    *x = dv + ft;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let farthest = far.iter().copied().filter(|v| v.is_finite()).fold(0.0, f64::max);
        // Each device's share of the load (a switch carries none of it).
        let shares: Vec<f64> = members.iter().map(|m| if m.switch { 0.0 } else { 1.0 }).collect();
        let moment = size::moment_ft(members.len(), root, &edge_ft, &shares).min(farthest);
        homes.push(Home { circ: ci, root, gear: gi, level: c.level.clone(), len_tree_ft: farthest, moment_ft: moment, cable, method });
        // Each switch loop's own tag: the circuit's, its conductors the loop's (a part of the
        // circuit as read, like a split circuit's).
        for (id, w) in std::mem::take(&mut switch_tags) {
            let mut st = t.clone();
            st.id = id;
            let hot = hots.first().map_or_else(|| "12".to_string(), |h| h.1.clone());
            st.set(key::CONDUCTORS, gap::switch_leg_makeup(&hot, w), "rule");
            st.set(key::SPLIT_OF, tag.id.clone(), "computed");
            st.set("switch_loop_of", cid.clone(), "computed");
            st.set("switch_loop", gap::rules().switch_loop.source.clone(), "rule");
            loop_tags.push(st);
        }
        tags.push(t);
    }

    // -- Homeruns: grouped by panel and nearness, each from its lead's box to the panel's top. --
    let mut slots_used: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    let mut conflicts: Vec<Value> = Vec::new();
    let mut entry_unknown: BTreeSet<String> = BTreeSet::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    {
        let mut order: Vec<usize> = (0..homes.len()).filter(|i| homes.get(*i).is_some_and(|h| h.gear.is_some())).collect();
        let root_at = |h: &Home| circs.get(h.circ).and_then(|c| c.devs.get(h.root)).and_then(|d| devs.get(*d)).map(|d| d.at);
        // By panel and method, the root nearest its panel first: it leads its group.
        let to_gear = |h: &Home| {
            let g = h.gear.and_then(|i| gear.get(i)).map(|g| carry(gear_ctr(g), &g.level, &h.level));
            match (root_at(h), g) {
                (Some(p), Some(q)) => manhattan(p, q),
                _ => f64::INFINITY,
            }
        };
        order.sort_by(|a, b| {
            let (Some(ha), Some(hb)) = (homes.get(*a), homes.get(*b)) else { return std::cmp::Ordering::Equal };
            (ha.gear, ha.level.to_ascii_lowercase(), ha.method.as_str())
                .cmp(&(hb.gear, hb.level.to_ascii_lowercase(), hb.method.as_str()))
                .then(to_gear(ha).total_cmp(&to_gear(hb)))
        });
        let reach = rl.grouping.reach_ft.max(0.0) * upf;
        for i in order {
            let Some(h) = homes.get(i) else { continue };
            let here = root_at(h);
            let joined = groups.iter_mut().find(|g| {
                let Some(lead) = g.first().and_then(|j| homes.get(*j)) else { return false };
                !h.cable
                    && !lead.cable
                    && g.len() < max_group
                    && lead.gear == h.gear
                    && lead.level.eq_ignore_ascii_case(&h.level)
                    && lead.method == h.method
                    && match (root_at(lead), here) {
                        (Some(p), Some(q)) => manhattan(p, q) <= reach,
                        _ => false,
                    }
            });
            match joined {
                Some(g) => g.push(i),
                None => groups.push(vec![i]),
            }
        }
    }
    let mut grouped_circuits = 0usize;
    // Homerun members that are a circuit already in their group or shared stretch (the same
    // panel and number reached by another of its tags): one set of its conductors, not two.
    let mut same_circuit_members = 0usize;
    let mut home_segs: Vec<gap::HomeSeg> = Vec::new();
    let mut fill_rows: Vec<Value> = Vec::new();
    let mut derated: Vec<Value> = Vec::new();
    let mut corridor_homes = 0usize;
    let mut risers: Vec<Value> = Vec::new();
    for (gn, g) in groups.iter().enumerate() {
        if runs.len() >= MAX_RUNS {
            break;
        }
        let Some(lead_h) = g.first().and_then(|i| homes.get(*i)) else { continue };
        let Some(lead_c) = circs.get(lead_h.circ) else { continue };
        let Some(gear_el) = lead_h.gear.and_then(|i| gear.get(i)) else { continue };
        let Some(lead_dev) = lead_c.devs.get(lead_h.root).and_then(|d| devs.get(*d)) else { continue };
        let field = fields.get(&lead_h.level.to_ascii_lowercase()).unwrap_or(&empty);
        let (floor, _) = tiers_of(&lead_h.level, None);
        // A panel on another storey: the homerun runs to the point over (or under) it on its own
        // level's plan, then rises through the floors between into the panel's top (from above)
        // or bottom (from below).
        let gfield = fields.get(&gear_el.level.to_ascii_lowercase()).unwrap_or(&empty);
        let riser = !same_level(&gear_el.level, &lead_h.level);
        let from_below = riser && elev(&gear_el.level) > elev(&lead_h.level);
        let gear_z = if from_below { gear_el.lo.z } else { gear_el.hi.z };
        let gfloor = elev(&gear_el.level) * upf;
        let gtop = gfloor + sp.level(&gear_el.level).map_or(12.0, |l| l.height_ft) * upf;
        let gctr = carry(gear_ctr(gear_el), &gear_el.level, &lead_h.level);
        // Members tap into the lead's box.
        let mut labels: Vec<String> = Vec::new();
        // Each member's own way to the panel: its tap and its conductors (Q6206).
        let mut member_ways: Vec<(usize, f64, Vec<Part>)> = Vec::new();
        let mut group_parts: Vec<Part> = Vec::new();
        // Each circuit's ungrounded conductors in the homerun, by its panel and number: one set
        // per circuit (one breaker, one set of conductors).
        let mut group_sets: Vec<(String, Vec<Part>)> = Vec::new();
        let mut longest = 0.0_f64;
        let mut trips: Vec<f64> = Vec::new();
        let mut path_len_ft = 0.0;
        // The path to the panel first (its length sizes the conductors).
        let lane = corridors(&lead_h.level);
        let far = manhattan(lead_dev.at, gctr) >= rl.route.corridor_min_ft * upf;
        let mut plan: Vec<Vec2> = match (far && !lane.is_empty()).then(|| corridor_path(&lane, lead_dev.at, gctr, upf)).flatten() {
            Some(p) => {
                corridor_homes += 1;
                p
            }
            None => vec![lead_dev.at, gctr],
        };
        // Over the highest ceiling along its way: its box's room's, the corridor's, the panel's room's.
        let over = std::iter::once(box_ceiling(&lead_h.level, lead_dev.at, lead_dev.face))
            .chain(plan.iter().skip(1).map(|p| ceiling_at(&lead_h.level, *p)))
            .chain(plan.windows(2).map(|w| if let [a, b] = w { way_ceiling(&lead_h.level, *a, *b) } else { None }))
            .flatten()
            .fold(None, |a: Option<f64>, z| Some(a.map_or(z, |a| a.max(z))));
        let (_, tiers) = tiers_of(&lead_h.level, over);

        // Each square piece of the plan path seated clear of the obstacles (the gear itself is
        // the target, not an obstacle).
        let z0 = tiers.first().copied().unwrap_or(lead_dev.top);
        let under = units_over(lead_dev, field, upf, rl);
        // What the homerun is laid as: its own raceway (Q6552).
        let home_of = format!("{} homerun {gn}", gear_el.tag);
        let (qa, ja, ba) = rise_across(
            &lead_dev.across,
            lead_dev.at,
            lead_dev.top,
            lead_dev.face,
            z0,
            r_of(min_in.max(1.0)),
            field,
            upf,
            &[gear_el.handle],
            &under,
            &home_of,
            rl,
        );
        drops_moved += usize::from(qa.dist(lead_dev.at) > upf / 96.0);
        let mut home_pts: Vec<Vec2> = vec![qa];
        let mut home_z: Vec<f64> = Vec::new();
        let mut blocked: Vec<Blocked> = Vec::new();
        let mut crossed: Vec<Crossing> = Vec::new();
        let mut vertical: Vec<Blocked> = Vec::new();
        if let Some(i) = ba {
            vertical.push(Blocked { obstacle: i, at: Vec3::new(qa.x, qa.y, z0), z: z0, why: "" });
        }
        if let Some(p0) = plan.first_mut() {
            *p0 = qa;
        }
        // The panel's own entry raceways (its feeder's, on its top): not in the homerun's way, and
        // their slots in the window taken.
        let pad = upf / 6.0;
        let entries: Vec<Handle> = gfield
            .obs
            .iter()
            .filter(|o| {
                matches!(o.category.as_str(), "conduit" | "fitting" | "cable")
                    && o.lo.x >= gear_el.lo.x - pad
                    && o.hi.x <= gear_el.hi.x + pad
                    && o.lo.y >= gear_el.lo.y - pad
                    && o.hi.y <= gear_el.hi.y + pad
                    && if from_below { o.hi.z <= gear_el.lo.z + pad } else { o.lo.z >= gear_el.hi.z - pad }
            })
            .map(|o| o.handle)
            .take(64)
            .collect();
        let mut skip = vec![gear_el.handle];
        skip.extend(entries.iter().copied());
        // The raceway's size comes after the fill: route at the minimum's radius (fill rarely
        // makes a branch homerun more than 1").
        for w in plan.windows(2) {
            let [a, b] = w else { continue };
            let leg = route_leg_of(*a, *b, &tiers, r_of(min_in.max(1.0)), field, upf, &skip, &home_of, rl);
            home_pts.extend(leg.pts.iter().skip(1).copied());
            home_z.extend(leg.z.iter().copied());
            blocked.extend(leg.blocked);
            crossed.extend(leg.crossings);
        }
        // Laid now: its members' taps keep clear of it (Q6552).
        field.lay(&home_pts, &home_z, r_of(min_in.max(1.0)), &home_of);
        path_len_ft += poly_len(&home_pts) / upf;
        for i in g {
            let Some(h) = homes.get(*i) else { continue };
            let Some(c) = circs.get(h.circ) else { continue };
            let Some(tag) = tags.get(*i) else { continue };
            if !labels.iter().any(|l| breaker_key(l) == breaker_key(&c.label)) {
                labels.push(c.label.clone());
            }
            let mk = field_of(tag, key::CONDUCTORS).unwrap_or(super::printcond::DEFAULT_CONDUCTORS).to_string();
            let trip = trip_of(&c.panel, &c.label);
            trips.push(trip.unwrap_or(rl.vdrop.breaker_a));
            // The member's own tap from its root's box to the lead's box.
            let mut tap_ft = 0.0;
            let mut tap_run_ft = 0.0;
            if *i != g.first().copied().unwrap_or(usize::MAX)
                && let Some(md) = c.devs.get(h.root).and_then(|d| devs.get(*d))
            {
                // Over the highest ceiling on the tap's own way too.
                let way = way_ceiling(&c.level, md.at, lead_dev.at).filter(|z| over.is_none_or(|o| *z > o + upf / 96.0));
                let tap_tiers = way.map(|z| tiers_of(&c.level, Some(z)).1);
                let tiers = tap_tiers.as_deref().unwrap_or(&tiers);
                let leg = route_leg_of(md.at, lead_dev.at, tiers, r_of(min_in), field, upf, &[], &c.label, rl);
                for bl in &leg.blocked {
                    add_clash(&mut clashes, field, bl, "homerun tap", &c.label, &c.level, min_in);
                }
                let mut r = super::printcond::run(BRANCH_SYSTEM, &c.level, &tag_sheet(tag), Vec::new(), min_in, 0.0);
                let mut pts = vec![[md.at.x, md.at.y]];
                pts.extend(leg.pts.iter().map(|p| [p.x, p.y]));
                pts.push([lead_dev.at.x, lead_dev.at.y]);
                let mut bot = vec![(md.top - floor) / upf];
                bot.extend(leg.z.iter().map(|z| (z - floor) / upf));
                bot.push((lead_dev.top - floor) / upf);
                r.points = pts;
                r.bottoms_ft = bot;
                field.lay_run(&r, floor, upf, &c.label);
                for x in &leg.crossings {
                    add_crossing(&mut clashes, x, "homerun tap", &c.label, &c.level);
                }
                r.id = format!("{}#tap", tag.id);
                r.size_source = format!("minimum: {min_src}");
                r.height_source = ROUTED.into();
                tap_ft = poly_len(&leg.pts) / upf + 2.0 * ((tiers.first().copied().unwrap_or(0.0) - lead_dev.top).abs() / upf);
                let l = lens.entry(h.circ).or_default();
                let ft = run_ft(&r, upf);
                tap_run_ft = ft;
                l.home += ft;
                l.wire += (ft + 2.0 * box_makeup) * wires_in(&super::mepatoms::conductor_parts(&mk));
                runs.push(r);
                penetrate(&mut penetrations, &rated, &c.level, &leg, &c.label, min_in, upf, floor, rl);
                for bl in bore(&mut bored, field, &leg, &c.label, &c.level, min_in, upf, rl) {
                    add_clash(&mut clashes, field, &bl, "homerun tap", &c.label, &c.level, min_in);
                }
                let hots: Vec<(u32, String, Option<String>)> =
                    super::mepatoms::conductor_parts(&mk).into_iter().filter(|p| !p.2).map(|p| (p.0, p.1, Some(tag.id.clone()))).collect();
                box_in.entry(c.devs.get(h.root).copied().unwrap_or(usize::MAX)).or_default().extend(hots.iter().cloned());
                box_in.entry(lead_c.devs.get(lead_h.root).copied().unwrap_or(usize::MAX)).or_default().extend(hots);
            }
            // Its conductors by the homerun's length: the legend's bands (the whole circuit),
            // else the voltage drop at the circuit's own voltage with the load where it is, the
            // homerun upsized first (Q6234).
            let ft = path_len_ft + tap_ft + h.len_tree_ft;
            longest = longest.max(ft);
            let mut parts = super::mepatoms::conductor_parts(&mk);
            let sup = size::supply(poles_of(&c.panel, &c.label), volts_of(&c.panel).as_deref(), &c.panel, rl);
            // The schedule's load, else most of the breaker (a default).
            let (amps, load_src) = match load_of(&c.panel, &c.label) {
                Some(va) => (sup.amps(va), format!("panel {} schedule: {va:.0} VA", c.panel)),
                None => (trip.unwrap_or(rl.vdrop.breaker_a) * rl.vdrop.load_pct / 100.0, format!("default: {}% of the breaker", rl.vdrop.load_pct)),
            };
            let up_to = |parts: &mut Vec<Part>, need: &str| {
                let mut changed = false;
                for p in parts.iter_mut() {
                    if order_sz(&p.1) < order_sz(need) {
                        p.1 = need.to_string();
                        changed = true;
                    }
                }
                changed
            };
            let base_hot = parts.iter().find(|p| !p.2).map(|p| p.1.clone()).unwrap_or_else(|| "12".into());
            // The documents' table first, for the circuit's breaker and voltage (Q6340).
            if let Some((need, why)) = table_size(&len_tables, ft, trip, sup.volts, amps, rl) {
                let why = format!("{why}; load {load_src}");
                if up_to(&mut parts, &need) {
                    let now = makeup_text(&parts);
                    *sizing.entry(size::LEGEND).or_default() += 1;
                    if upsized.len() < MAX_ITEMS {
                        upsized.push(
                            json!({key::CIRCUIT: c.label, key::LEVEL: c.level, "feet": r1(ft), "from": mk, "to": now, "reason": size::LEGEND, "why": why}),
                        );
                    }
                    if let Some(t) = tags.get_mut(*i) {
                        // Corrected for the field (Q6216): the design conductors kept beside them.
                        if !t.fields.contains_key(DESIGN_CONDUCTORS) {
                            let src = t.fields.get(key::CONDUCTORS).map_or_else(|| "plan".to_string(), |f| f.source.clone());
                            t.set(DESIGN_CONDUCTORS, mk.clone(), &src);
                        }
                        t.set(CORRECTION_CONDUCTORS, format!("E-VOLTAGE-DROP: {why}"), "rule");
                        t.set(key::CONDUCTORS, now, "computed");
                        t.set("conductor_size", why.clone(), "legend");
                    }
                }
            } else if let Some(ds) = size::for_drop(&base_hot, path_len_ft, tap_ft + h.moment_ft, amps, &sup, rl) {
                let why = format!("{}; load {load_src}", ds.why);
                if let Some(t) = tags.get_mut(*i) {
                    t.set("voltage_drop_pct", format!("{:.2}", ds.after_pct), "computed");
                }
                if !ds.reason.is_empty() {
                    // The legs (and the tag) at the legs' size, the homerun at its own.
                    let mut legs = parts.clone();
                    up_to(&mut legs, &ds.legs);
                    up_to(&mut parts, &ds.home);
                    let (legs_mk, home_mk) = (makeup_text(&legs), makeup_text(&parts));
                    *sizing.entry(ds.reason).or_default() += 1;
                    if upsized.len() < MAX_ITEMS {
                        upsized.push(json!({
                            key::CIRCUIT: c.label, key::LEVEL: c.level, "feet": r1(ft), "from": mk, "to": legs_mk, "homerun": home_mk,
                            "reason": ds.reason, "drop_pct_before": r2(ds.before_pct), "drop_pct": r2(ds.after_pct), "why": why,
                        }));
                    }
                    if let Some(t) = tags.get_mut(*i) {
                        // Corrected for the field (Q6340): the design conductors kept beside
                        // what is pulled, the homerun's and the legs' where they went up.
                        let src = t.fields.get(key::CONDUCTORS).map_or_else(|| "plan".to_string(), |f| f.source.clone());
                        if ds.legs != base_hot {
                            if !t.fields.contains_key(DESIGN_CONDUCTORS) {
                                t.set(DESIGN_CONDUCTORS, mk.clone(), &src);
                            }
                            t.set(CORRECTION_CONDUCTORS, format!("E-VOLTAGE-DROP: {why}"), "rule");
                            t.set(key::CONDUCTORS, legs_mk, "computed");
                        }
                        if !t.fields.contains_key(DESIGN_HOMERUN) {
                            t.set(DESIGN_HOMERUN, mk.clone(), &src);
                        }
                        t.set(CORRECTION_HOMERUN, format!("E-VOLTAGE-DROP: {why}"), "rule");
                        t.set("homerun_conductors", home_mk, "computed");
                        t.set("conductor_size", why.clone(), "rule");
                    }
                }
            }
            if let Some(t) = tags.get_mut(*i) {
                t.set("homerun_ft", format!("{:.1}", ft), "computed");
                t.set(
                    "homerun",
                    format!(
                        "to panel {} ({})",
                        c.panel,
                        if g.len() > 1 { format!("sharing with {} other circuit(s)", g.len() - 1) } else { "its own raceway".to_string() }
                    ),
                    "computed",
                );
                t.set("homerun_group", format!("{}:{gn}", gear_el.tag), "computed");
            }
            member_ways.push((h.circ, tap_run_ft, parts.clone()));
            let hots: Vec<Part> = parts.into_iter().filter(|p| !p.2).collect();
            let key = breaker_key(&c.label);
            match group_sets.iter_mut().find(|s| s.0 == key) {
                // Another tag of a circuit already here: its devices tap into this homerun, which
                // carries the circuit's one set, at the larger of the two sizes.
                Some(set) => {
                    same_circuit_members += 1;
                    merge_set(&mut set.1, &hots, &order_sz);
                }
                None => group_sets.push((key, hots)),
            }
        }
        group_parts.extend(group_sets.iter().flat_map(|s| s.1.iter().cloned()));
        if g.len() > 1 {
            grouped_circuits += g.len();
        }
        let order = |s: &str| rl.vdrop.sizes.iter().position(|x| x == s).unwrap_or(0);
        // The 310.15(C)(1) adjustment: each circuit's conductors carry current.
        let ccc: u32 = group_parts.iter().fold(0u32, |s, p| s.saturating_add(p.0));
        let trip = trips.iter().copied().fold(0.0, f64::max).max(1.0);
        let mut steps = 0;
        while group_parts.iter().any(|p| !size::carries(&p.1, ccc, trip, rl)) && steps < 3 {
            for p in &mut group_parts {
                if !size::carries(&p.1, ccc, trip, rl) {
                    p.1 = larger(&p.1, rl);
                }
            }
            steps += 1;
        }
        if steps > 0 {
            *sizing.entry(size::DERATE).or_default() += g.len();
        }
        // One ground, the largest size of the group after the adjustment upsized it (NEC 250.122:
        // the circuit's largest; (B) up in proportion when the ungrounded conductors go up).
        let ground = group_parts.iter().map(|p| p.1.clone()).max_by_key(|s| order(s)).unwrap_or_else(|| "12".into());
        if ccc > 3 && derated.len() < MAX_ITEMS {
            let f = adjustment(ccc, rl);
            derated.push(json!({
                key::PANEL: gear_el.tag, "circuits": labels, "ccc": ccc, "factor": f,
                "allowed_a": group_parts.iter().map(|p| r1(allowed_a(&p.1, ccc, rl))).fold(f64::INFINITY, f64::min),
                "breaker_a": trip, "upsized": steps > 0, "source": rl.derate.source,
            }));
        }
        let mut all = group_parts.clone();
        all.push((1, ground, true));
        // Combine like sizes: `6#12 + 1#12G`.
        let mut combined: Vec<Part> = Vec::new();
        for p in all {
            match combined.iter_mut().find(|q| q.1 == p.1 && q.2 == p.2) {
                Some(q) => q.0 += p.0,
                None => combined.push(p),
            }
        }
        let gmakeup = makeup_text(&combined);
        let (size_in, ssrc) = if lead_h.cable {
            (min_in, format!("{} cable: no raceway fill", lead_h.method))
        } else {
            match fill_size(&combined, &lead_h.method, min_in, rl) {
                Some((t, area, allowed)) => (
                    t,
                    format!(
                        "computed: {} sq in of conductors in {} sq in allowed ({}); not under the minimum: {min_src}",
                        r3(area),
                        r3(allowed),
                        rl.fill.source
                    ),
                ),
                None => (4.0, format!("over the table's largest raceway: split this homerun ({})", rl.fill.source)),
            }
        };
        if fill_rows.len() < MAX_ITEMS {
            fill_rows.push(json!({key::PANEL: gear_el.tag, key::LEVEL: lead_h.level, "circuits": labels, key::CONDUCTORS: gmakeup, "method": lead_h.method, "size_in": size_in, "source": ssrc}));
        }
        // The panel's top entry window: each raceway at its own slot along it.
        let eq = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(&gear_el.tag) && same_level(&e.level, &gear_el.level));
        let side = if from_below { "bottom" } else { "top" };
        let given = eq
            .and_then(|e| e.enclosure.as_ref())
            .map(|en| if from_below { en.bottom_entry_in } else { en.top_entry_in })
            .filter(|w| w[0] > 0.0 && w[1] > 0.0);
        // None given: the box's top less its margins, derived (and asked).
        let derived = given
            .is_none()
            .then(|| {
                let (dx, dy) = ((gear_el.hi.x - gear_el.lo.x) / upf * 12.0, (gear_el.hi.y - gear_el.lo.y) / upf * 12.0);
                let m = 2.0 * rl.gear.window_margin_in;
                [dx.max(dy) - m, dx.min(dy) - m]
            })
            .filter(|w| w[0] > 0.0 && w[1] > 0.0);
        let window = given.or(derived);
        let area_text = eq.and_then(|e| e.properties.get(if from_below { "BOTTOM CONDUIT AREA" } else { "TOP CONDUIT AREA" })).cloned();
        let bottom_fed = !from_below
            && eq.and_then(|e| e.properties.get("INCOMING LOCATION")).is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("bottom"));
        let od = rl.entry.locknut_od_in.get(&format!("{size_in:?}")).copied().unwrap_or(size_in + 1.0);
        let pitch = (od + rl.entry.spacing_in) / 12.0 * upf;
        let land = match window {
            Some([w, dpt]) => {
                // Slots row by row across the window (W along the box's long side, D across it).
                let (w_u, d_u) = (w / 12.0 * upf, dpt / 12.0 * upf);
                let taken = slots_used.entry(lead_h.gear.unwrap_or(usize::MAX)).or_insert_with(|| (0..entries.len()).collect());
                if given.is_none() {
                    entry_unknown.insert(format!("{} on {}", gear_el.tag, gear_el.level));
                }
                let per_row = (w_u / pitch).floor().clamp(1.0, 64.0);
                let rows = (d_u / pitch).floor().clamp(1.0, 64.0);
                let cap = (per_row * rows) as usize;
                let wide = (gear_el.hi.x - gear_el.lo.x) >= (gear_el.hi.y - gear_el.lo.y);
                let pos = |i: usize| {
                    let (col, row) = ((i as f64) % per_row, ((i as f64) / per_row).floor().min(rows - 1.0));
                    let along = (-w_u / 2.0 + pitch * (col + 0.5)).min(w_u / 2.0);
                    let across = (-d_u / 2.0 + pitch * (row + 0.5)).min(d_u / 2.0);
                    if wide { Vec2::new(gctr.x + along, gctr.y + across) } else { Vec2::new(gctr.x + across, gctr.y + along) }
                };
                // The first free slot whose raceway reaches the panel clear of what is around it
                // on the panel's level (a pipe over the panel takes the slots under it), else the
                // first free one.
                let last = home_z.last().copied().unwrap_or(z0);
                let (lo_z, hi_z) =
                    if riser { if from_below { (gfloor, gear_z) } else { (gear_z, gtop) } } else { (gear_z.min(last), gear_z.max(last)) };
                let clear = |p: Vec2| {
                    let q = carry(p, &lead_h.level, &gear_el.level);
                    gfield.hit_unworked(q, q, lo_z, hi_z, r_of(size_in), upf, &skip, rl).is_none()
                };
                let free: Vec<usize> = (0..cap).filter(|i| !taken.contains(i)).collect();
                let pick = free.iter().copied().find(|i| clear(pos(*i))).or_else(|| free.first().copied());
                let i = match pick {
                    Some(i) => i,
                    None => {
                        if conflicts.len() < MAX_ITEMS {
                            conflicts.push(json!({
                                key::KIND: "conflict", "gear": gear_el.tag, key::LEVEL: gear_el.level, "side": side,
                                "window_in": [w, dpt], "window": area_text.clone().unwrap_or_default(),
                                "raceways": taken.len() + 1, "holds": cap, "pitch_in": r2(pitch / upf * 12.0),
                                "fix": format!("the {side} entry window can't hold another raceway: add an extension gutter or wireway, a pull box {} the panel, a larger can, or split the entry", if from_below { "below" } else { "above" }),
                            }));
                        }
                        cap.saturating_add(taken.len())
                    }
                };
                taken.insert(i);
                pos(i.min(cap.saturating_sub(1)))
            }
            None => {
                entry_unknown.insert(format!("{} on {}", gear_el.tag, gear_el.level));
                gctr
            }
        };
        if bottom_fed && window.is_none() && conflicts.len() < MAX_ITEMS {
            conflicts.push(json!({key::KIND: "conflict", "gear": gear_el.tag, key::LEVEL: gear_el.level, "side": "top", "fix": "the panel is bottom fed and its submittal gives no top conduit area: confirm where the branch raceways may enter"}));
        }
        // Last piece: square over to the slot, then down onto the panel's top.
        if let Some(last) = home_pts.last().copied()
            && last.dist(land) > upf / 96.0
        {
            home_pts.pop();
            let z = home_z.pop().unwrap_or(tiers.first().copied().unwrap_or(gear_el.hi.z));
            let prev = home_pts.last().copied().unwrap_or(last);
            let mut tail = vec![prev, Vec2::new(land.x, prev.y), land];
            tail = tidy(tail, upf / 96.0);
            // Seated as the rest (Q6552): over the raceways laid round the panel, not through
            // them; its own height where nothing is clear.
            let seated = seat(&tail, &tiers, r_of(min_in.max(1.0)), field, upf, &skip, &home_of, rl);
            for k in 1..tail.len() {
                home_z.push(if seated.crossings.iter().any(|c| c.piece + 1 == k) { z } else { seated.z.get(k - 1).copied().unwrap_or(z) });
            }
            home_pts.extend(tail.into_iter().skip(1));
        }
        for bl in &blocked {
            add_clash(&mut clashes, field, bl, "homerun", &labels.join(","), &lead_h.level, size_in);
        }
        // The vertical pieces: the changes of tier along it, then the last piece down (or up)
        // onto the panel, through the floors between when it is on another storey.
        let last_z = home_z.last().copied().unwrap_or(z0);
        let seat_leg = Leg { pts: home_pts.clone(), z: home_z.clone(), ..Leg::default() };
        let mut cols = Vec::new();
        leg_columns(&seat_leg, z0, r_of(size_in), field, upf, &skip, rl, &mut cols);
        // (its end column is the panel's drop, checked next, against the panel's own skip list)
        cols.retain(|b| Vec2::new(b.at.x, b.at.y).dist(land) > upf / 96.0);
        vertical.extend(cols);
        let what_end = if riser { "riser" } else { "vertical conduit" };
        for bl in &vertical {
            drop_clashes += 1;
            add_clash(
                &mut clashes,
                field,
                bl,
                if bl.at.z <= z0 + 1e-9 && Vec2::new(bl.at.x, bl.at.y).dist(qa) <= upf / 96.0 { "drop" } else { "vertical conduit" },
                &labels.join(","),
                &lead_h.level,
                size_in,
            );
        }
        // Its own level's part of the last piece, then (a riser) the panel level's.
        let (zlo_here, zhi_here) = if riser {
            if from_below { (last_z, floor + sp.level(&lead_h.level).map_or(12.0, |l| l.height_ft) * upf) } else { (floor, last_z) }
        } else {
            (gear_z.min(last_z), gear_z.max(last_z))
        };
        if let Some(i) = field.hit_unworked(land, land, zlo_here, zhi_here, r_of(size_in), upf, &skip, rl) {
            drop_clashes += 1;
            add_clash(
                &mut clashes,
                field,
                &Blocked { obstacle: i, at: Vec3::new(land.x, land.y, zhi_here), z: zhi_here, why: "" },
                what_end,
                &labels.join(","),
                &lead_h.level,
                size_in,
            );
        }
        let mut floors: Vec<Value> = Vec::new();
        if riser {
            let gland = carry(land, &lead_h.level, &gear_el.level);
            let (glo, ghi) = if from_below { (gfloor, gear_z) } else { (gear_z, gtop) };
            if let Some(i) = gfield.hit_unworked(gland, gland, glo, ghi, r_of(size_in), upf, &skip, rl) {
                drop_clashes += 1;
                add_clash(
                    &mut clashes,
                    gfield,
                    &Blocked { obstacle: i, at: Vec3::new(gland.x, gland.y, ghi), z: ghi, why: "" },
                    "riser",
                    &labels.join(","),
                    &gear_el.level,
                    size_in,
                );
            }
            // Each floor it passes: a penetration with its firestop, rated by the floor/ceiling
            // assembly under that floor where the documents give one.
            let (zl, zh) = ((last_z / upf).min(gear_z / upf), (last_z / upf).max(gear_z / upf));
            let mut levels: Vec<_> = sp.levels.iter().collect();
            levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
            for (li, l) in levels.iter().enumerate() {
                if !(l.elevation_ft > zl && l.elevation_ft <= zh) || penetrations.len() >= MAX_ITEMS {
                    continue;
                }
                let below = li.checked_sub(1).and_then(|j| levels.get(j));
                let rating = below.and_then(|b| floor_rating(sp, carry(land, &lead_h.level, &b.name), &b.name));
                let fl = json!({
                    "floor": l.name, "rating": rating.clone().unwrap_or_else(|| "not given".into()), key::LEVEL: lead_h.level,
                    key::CIRCUIT: labels.join(","), "raceway_in": size_in,
                    "at": [r2(land.x), r2(land.y), r2((l.elevation_ft * upf - floor) / upf)],
                    "firestop": match &rating {
                        Some(r) => format!("{} for {} raceway through the {} floor ({r})", rl.firestop.item, super::mepatoms::trade_size(size_in), l.name),
                        None => format!("{} for {} raceway through the {} floor: rating {}", rl.firestop.item, super::mepatoms::trade_size(size_in), l.name, rl.firestop.floor_unrated),
                    },
                    "source": rl.firestop.source,
                });
                floors.push(json!(l.name));
                penetrations.push(fl);
            }
            if risers.len() < MAX_ITEMS {
                risers.push(json!({
                    key::PANEL: gear_el.tag, "panel_level": gear_el.level, key::LEVEL: lead_h.level, "circuits": labels, "side": side,
                    "floors": floors, "at": [r2(land.x), r2(land.y)],
                }));
            }
        }
        let gid = format!(
            "{}{}{HOME_PART}{}:{gn}",
            super::printcond::CIRCUIT_TAG,
            lead_h.level.replace(['/', '#', '@'], "-"),
            gear_el.tag.replace(['/', '#', '@'], "-")
        );
        let mut r = super::printcond::run(BRANCH_SYSTEM, &lead_h.level, "", Vec::new(), size_in, 0.0);
        let mut pts = vec![[lead_dev.at.x, lead_dev.at.y]];
        pts.extend(home_pts.iter().map(|p| [p.x, p.y]));
        pts.push([land.x, land.y]);
        let mut bot = vec![(lead_dev.top - floor) / upf];
        bot.extend(home_z.iter().map(|z| (z - floor) / upf));
        bot.push((gear_z - floor) / upf);
        // A jog in the wall from the box to its rise point.
        if qa.dist(lead_dev.at) > upf / 96.0 {
            pts.insert(1, [lead_dev.at.x, lead_dev.at.y]);
            bot.insert(1, (ja - floor) / upf);
        }
        r.points = pts;
        r.bottoms_ft = bot;
        field.lay_run(&r, floor, upf, &home_of);
        for x in &crossed {
            add_crossing(&mut clashes, x, "homerun", &labels.join(","), &lead_h.level);
        }
        r.id = format!("{gid}#home");
        r.size_source = ssrc.clone();
        r.height_source = ROUTED.into();
        // The panel end's makeup: down its can to the breaker (Q6206).
        let pm = gap::panel_end_makeup_ft(Some((gear_el.hi.z - gear_el.lo.z) / upf));
        let l = lens.entry(lead_h.circ).or_default();
        let ft = run_ft(&r, upf);
        l.home += ft;
        l.wire += (ft + box_makeup + pm) * wires_in(&combined);
        for (mc, tap, mparts) in &member_ways {
            let l = lens.entry(*mc).or_default();
            let way = tap + ft;
            l.own_home += way;
            l.own_wire += (way + box_makeup + pm) * wires_in(mparts);
            l.cable += way + box_makeup + pm;
            *cable_sizes.entry(*mc).or_default().entry(cable_size(&makeup_text(mparts))).or_default() += way + box_makeup + pm;
        }
        if home_segs.len() < MAX_RUNS {
            home_segs.push(gap::HomeSeg {
                run: runs.len(),
                key: format!("{}|{}", lead_h.level.to_ascii_lowercase(), gear_el.handle.hex()),
                pts: r.points.clone(),
                bot: r.bottoms_ft.clone(),
                sets: group_sets.clone(),
                ccc: combined.iter().filter(|p| !p.2).fold(0u32, |n, p| n.saturating_add(p.0)),
                trip_a: trips.iter().copied().fold(0.0, f64::max),
                labels: labels.clone(),
            });
        }
        penetrate(&mut penetrations, &rated, &lead_h.level, &seat_leg, &labels.join(","), size_in, upf, floor, rl);
        for bl in bore(&mut bored, field, &seat_leg, &labels.join(","), &lead_h.level, size_in, upf, rl) {
            add_clash(&mut clashes, field, &bl, "homerun", &labels.join(","), &lead_h.level, size_in);
        }
        runs.push(r);
        box_in
            .entry(lead_c.devs.get(lead_h.root).copied().unwrap_or(usize::MAX))
            .or_default()
            .extend(combined.iter().filter(|p| !p.2).map(|p| (p.0, p.1.clone(), None)));
        // The homerun's own tag: its circuits (one list: panel and numbers), conductors, raceway.
        let numbers: Vec<String> = homerun_numbers(&labels);
        let panel_name = circs.get(lead_h.circ).map(|c| c.panel.clone()).unwrap_or_default();
        let mut t = ElementTag { id: gid, kind: "circuit".into(), level: lead_h.level.clone(), ..ElementTag::default() };
        t.at_ft = [lead_dev.at.x / upf, lead_dev.at.y / upf];
        t.set(key::CIRCUIT, format!("{panel_name}-{}", numbers.join(",")), "computed");
        t.set("circuits", labels.join(", "), "computed");
        t.set(key::PANEL, panel_name, "plan");
        t.set(key::CONDUCTORS, gmakeup, "computed");
        t.set("conduit", lead_h.method.clone(), "computed");
        t.set("route", ROUTED, "computed");
        t.set(
            "homerun",
            format!(
                "to panel {} ({})",
                gear_el.tag,
                if window.is_some() {
                    format!("in its {side} entry window")
                } else {
                    format!("entry window unknown: centred on its {side}, derived (centered)")
                }
            ),
            "computed",
        );
        t.set("max_circuits", format!("{max_group}: {group_src}"), if methods.max_circuits.is_some() { "spec" } else { "rule" });
        t.set("homerun_ft", format!("{longest:.1}"), "computed");
        if riser {
            t.set(
                "riser",
                format!(
                    "to panel {} on {} through the {} floor(s), into its {side}",
                    gear_el.tag,
                    gear_el.level,
                    floors.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
                ),
                "computed",
            );
        }
        tags.push(t);
    }

    // The switch loops' tags after the circuits' conductors are sized: the loop's count at the
    // circuit's hot size.
    for st in &mut loop_tags {
        let of = field_of(st, "switch_loop_of").unwrap_or_default().to_string();
        let hot = tags
            .iter()
            .find(|t| t.id == of)
            .and_then(|t| field_of(t, key::CONDUCTORS))
            .and_then(|m| super::mepatoms::conductor_parts(m).into_iter().find(|p| !p.2))
            .map(|p| p.1);
        let ways = st.id.rsplit("~sw").next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(3);
        if let Some(h) = hot {
            st.set(key::CONDUCTORS, format!("{ways}#{h} + 1#{h}G"), "rule");
        }
    }
    tags.extend(loop_tags);
    // Each leg's and tap's raceway by the fill of what it carries (Q6206, NEC Chapter 9): its
    // circuit's conductors as sized (a circuit upsized for its voltage drop is that size in its
    // legs too), a switch loop's; never under the minimum. A homerun is sized with its group's.
    let mut legs_fill_sized = 0usize;
    {
        let of: HashMap<&str, (&str, &str)> =
            tags.iter().filter_map(|t| Some((t.id.as_str(), (field_of(t, key::CONDUCTORS)?, field_of(t, "conduit").unwrap_or_default())))).collect();
        for r in runs.iter_mut().filter(|r| !r.id.contains(HOME_PART)).take(MAX_RUNS) {
            let Some((mk, method)) = super::printcond::circuit_of_run(r).and_then(|c| of.get(c)).copied() else { continue };
            if super::mepatoms::rules().raceway_named(method).is_none() {
                continue;
            }
            let parts = super::mepatoms::conductor_parts(mk);
            if let Some((t, area, allowed)) = fill_size(&parts, method, min_in, rl)
                && t > r.size_in[0] + 1e-9
            {
                r.size_in[0] = t;
                r.size_source = format!("computed: {mk}: {} sq in of conductors in {} sq in allowed ({})", r3(area), r3(allowed), rl.fill.source);
                legs_fill_sized += 1;
            }
        }
    }
    // -- Homeruns of one panel on one path (Q6206): each stretch one raceway carrying all their
    // circuits (up to the rules' conductors per raceway), sized by fill and derated. --
    let shared = gap::shared_runs(&home_segs, upf);
    let mut shared_rows: Vec<Value> = Vec::new();
    let mut shared_runs_out: Vec<MepRun> = Vec::new();
    let mut shared_tags: Vec<ElementTag> = Vec::new();
    let mut cuts_of: BTreeMap<usize, Vec<([f64; 2], [f64; 2], f64)>> = BTreeMap::new();
    let mut shared_before: BTreeMap<String, f64> = BTreeMap::new();
    let mut shared_after: BTreeMap<String, f64> = BTreeMap::new();
    let order_of = |s: &str| rl.vdrop.sizes.iter().position(|x| x == s).unwrap_or(0);
    for st in &shared {
        let ft = Vec2::new(st.a[0], st.a[1]).dist(Vec2::new(st.b[0], st.b[1])) / upf;
        let mut parts: Vec<Part> = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        let mut trip = 0.0_f64;
        // One set per circuit (panel and number) over the homeruns sharing the stretch.
        let mut st_sets: Vec<(String, Vec<Part>)> = Vec::new();
        for m in st.members.iter().filter_map(|i| home_segs.get(*i)) {
            for (key, hots) in &m.sets {
                match st_sets.iter_mut().find(|s| s.0 == *key) {
                    Some(set) => {
                        same_circuit_members += 1;
                        merge_set(&mut set.1, hots, &order_of);
                    }
                    None => st_sets.push((key.clone(), hots.clone())),
                }
            }
            for l in &m.labels {
                if !labels.iter().any(|x| breaker_key(x) == breaker_key(l)) {
                    labels.push(l.clone());
                }
            }
            trip = trip.max(m.trip_a);
            let size = runs.get(m.run).map_or(min_in, |r| r.size_in[0]);
            *shared_before.entry(super::mepatoms::trade_size(size)).or_default() += ft;
        }
        parts.extend(st_sets.into_iter().flat_map(|s| s.1));
        let ccc: u32 = parts.iter().fold(0u32, |n, p| n.saturating_add(p.0));
        let ground = parts.iter().map(|p| p.1.clone()).max_by_key(|s| order_of(s)).unwrap_or_else(|| "12".into());
        // The 310.15(C)(1) adjustment over all of them: conductors up a size where it needs.
        let mut up = parts.clone();
        let mut steps = 0;
        while up.iter().any(|p| allowed_a(&p.1, ccc, rl) + 1e-9 < trip.max(1.0)) && steps < 3 {
            for p in &mut up {
                if allowed_a(&p.1, ccc, rl) + 1e-9 < trip.max(1.0) {
                    p.1 = larger(&p.1, rl);
                }
            }
            steps += 1;
        }
        let mut all = up.clone();
        all.push((1, ground, true));
        let mut combined: Vec<Part> = Vec::new();
        for p in all {
            match combined.iter_mut().find(|q| q.1 == p.1 && q.2 == p.2) {
                Some(q) => q.0 += p.0,
                None => combined.push(p),
            }
        }
        let size = fill_size(&combined, rl.methods.raceway.as_str(), min_in, rl).map_or(4.0, |f| f.0);
        *shared_after.entry(super::mepatoms::trade_size(size)).or_default() += ft;
        // The stretch as one raceway (its own run and tag, carrying every circuit on it); the
        // homeruns' own runs leave it (cut out of them below).
        let Some(m0) = st.members.first().and_then(|i| home_segs.get(*i)) else { continue };
        let Some(lead) = runs.get(m0.run).cloned() else { continue };
        let level = lead.level.clone();
        let gid = format!(
            "{}{}{HOME_PART}{}:shared-{}",
            super::printcond::CIRCUIT_TAG,
            level.replace(['/', '#', '@'], "-"),
            st.key.rsplit('|').next().unwrap_or_default(),
            shared_runs_out.len()
        );
        let mut r = super::printcond::run(BRANCH_SYSTEM, &level, "", vec![st.a, st.b], size, 0.0);
        r.bottoms_ft = vec![st.z_ft];
        r.id = format!("{gid}#shared");
        r.size_source = format!("computed: {} carrying {} homeruns ({})", makeup_text(&combined), st.members.len(), gap::rules().shared.source);
        r.height_source = ROUTED.into();
        let lead_tag = tags.iter().find(|t| super::printcond::circuit_of_run(&lead) == Some(t.id.as_str()));
        let mut t = ElementTag { id: gid, kind: "circuit".into(), level: level.clone(), ..ElementTag::default() };
        t.at_ft = [st.a[0] / upf, st.a[1] / upf];
        let numbers: Vec<String> = homerun_numbers(&labels);
        let panel_name = lead_tag.and_then(|x| field_of(x, key::PANEL)).unwrap_or_default().to_string();
        t.set(key::CIRCUIT, format!("{panel_name}-{}", numbers.join(",")), "computed");
        t.set("circuits", labels.join(", "), "computed");
        t.set(key::PANEL, panel_name, "plan");
        t.set(key::CONDUCTORS, makeup_text(&combined), "computed");
        t.set("conduit", lead_tag.and_then(|x| field_of(x, "conduit")).unwrap_or(rl.methods.raceway.as_str()).to_string(), "computed");
        t.set("route", ROUTED, "computed");
        t.set("homerun", format!("shared by {} homeruns to the panel", st.members.len()), "computed");
        t.set("shared_raceway", gap::rules().shared.source.clone(), "rule");
        if gap::rules().shared.merge {
            for m in st.members.iter().filter_map(|i| home_segs.get(*i)) {
                cuts_of.entry(m.run).or_default().push((st.a, st.b, st.z_ft));
            }
            shared_runs_out.push(r);
            shared_tags.push(t);
        }
        if shared_rows.len() < MAX_ITEMS {
            shared_rows.push(json!({
                "panel_level": st.key.split('|').next().unwrap_or_default(), "homeruns": st.members.len(), "circuits": labels,
                "ft": r1(ft), "at": [[r2(st.a[0]), r2(st.a[1])], [r2(st.b[0]), r2(st.b[1])]], "height_ft": r2(st.z_ft),
                key::CONDUCTORS: makeup_text(&combined), "ccc": ccc, "factor": adjustment(ccc, rl), "upsized": steps > 0,
                "size_in": size, "size": super::mepatoms::trade_size(size),
            }));
        }
    }
    // Each homerun's run with its shared stretches cut out: its pieces (a stretch at its end
    // leaves one; one in its middle two).
    let mut cut_runs = 0usize;
    let (mut cut_expected_ft, mut cut_removed_ft) = (0.0_f64, 0.0_f64);
    if !cuts_of.is_empty() {
        let tol = gap::rules().shared.same_path_in.max(0.0) / 12.0 * upf + 1e-6;
        let mut kept: Vec<MepRun> = Vec::with_capacity(runs.len() + shared_runs_out.len());
        for (i, r) in runs.drain(..).enumerate() {
            let Some(cuts) = cuts_of.get(&i) else {
                kept.push(r);
                continue;
            };
            cut_runs += 1;
            let whole = run_ft(&r, upf);
            let mut left = 0.0;
            cut_expected_ft += cuts.iter().map(|(a, b, _)| Vec2::new(a[0], a[1]).dist(Vec2::new(b[0], b[1])) / upf).sum::<f64>();
            for (k, (pts, bot)) in gap::cut_run(&r.points, &r.bottoms_ft, cuts, tol, tol / upf).into_iter().enumerate() {
                let mut piece = r.clone();
                piece.points = pts;
                piece.bottoms_ft = bot;
                if k > 0 {
                    piece.id = format!("{}~{k}", r.id);
                }
                left += run_ft(&piece, upf);
                kept.push(piece);
            }
            cut_removed_ft += whole - left;
        }
        runs = kept;
    }
    runs.extend(shared_runs_out);
    tags.extend(shared_tags);
    let shared_report = json!({
        "merged": gap::rules().shared.merge,
        "merge_source": gap::rules().shared.merge_source,
        "stretches": shared.len(),
        "homeruns_cut": cut_runs,
        "cut_ft": {"stretches": r1(cut_expected_ft), "removed": r1(cut_removed_ft)},
        "parallel_ft_by_size": shared_before.iter().map(|(k, v)| (k.clone(), json!(r1(*v)))).collect::<serde_json::Map<_, _>>(),
        "shared_ft_by_size": shared_after.iter().map(|(k, v)| (k.clone(), json!(r1(*v)))).collect::<serde_json::Map<_, _>>(),
        "items": shared_rows,
        "note": "parallel_ft_by_size: the homeruns' own raceways along the stretches; shared_ft_by_size: each stretch as its one raceway (fill and derating of all its circuits). Merged: routed_ft counts a stretch once; the lengths' home_ft counts each homerun's own way to the panel",
        "source": gap::rules().shared.source,
    });

    // The floor boxes fed from below the slab stand where they were built again.
    for f in &feeds {
        if let Some(dv) = devs.get_mut(f.dev) {
            dv.at = f.box_at;
            dv.top = f.box_top;
            dv.face = f.box_face;
        }
    }

    // -- A power device the prints give no circuit (Q6206): proposed on the nearest panel of its
    // level with a spare, not drawn, priced apart, a review item and an RFI line. --
    let mut proposed: Vec<Value> = Vec::new();
    let mut proposed_by: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    {
        let mut next_spare: HashMap<String, (Vec<String>, usize)> = HashMap::new();
        for di in &uncircuited {
            let Some(dv) = devs.get(*di) else { continue };
            if !gap::is_power_device(&dv.kind) || proposed.len() >= MAX_ITEMS || inferred_devs.contains(di) {
                continue;
            }
            let site = |g: &GearEl| sp.mep.equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&g.tag) && super::utilityxfmr::is_site(e));
            let near_gear = gear
                .iter()
                .filter(|g| same_level(&g.level, &dv.level) && electrical(g) && !site(g))
                .min_by(|a, b| manhattan(gear_ctr(a), dv.at).total_cmp(&manhattan(gear_ctr(b), dv.at)));
            let Some(g) = near_gear else { continue };
            // A unit's copy (`P-1A`) has its typical panel's schedule (`P`).
            let sched_of = |t: &str| {
                let (sp_, sc) = gap::spare_circuits(sp, t);
                if sp_.is_empty() && sc.is_empty() {
                    t.split_once('-').map(|(p, _)| gap::spare_circuits(sp, p)).unwrap_or((sp_, sc))
                } else {
                    (sp_, sc)
                }
            };
            let e = next_spare.entry(g.tag.clone()).or_insert_with(|| {
                let (a, b) = sched_of(&g.tag);
                (a.into_iter().chain(b).collect(), 0)
            });
            let spare = e.0.get(e.1).cloned();
            e.1 += 1;
            let (floor, tiers) = tiers_of(&dv.level, None);
            let up = (tiers.first().copied().unwrap_or(dv.top) - dv.top).abs() / upf;
            let down = (tiers.first().copied().unwrap_or(g.hi.z) - g.hi.z).abs() / upf;
            let _ = floor;
            let est = manhattan(gear_ctr(g), dv.at) / upf + up + down;
            *proposed_by.entry(dv.level.clone()).or_default().entry(dv.kind.clone()).or_default() += 1;
            proposed.push(gap::proposed_row(&dv.handle.hex(), &dv.kind, &dv.level, dv.room.trim(), &g.tag, spare.as_deref(), est, dv.at));
        }
    }

    // -- The gear's dedicated space (NEC 110.26(E)(1)): its footprint from its top 6 ft up (or to
    // the structure) is the electrical installation's; another trade's duct or pipe there is a
    // clash item. --
    let mut gear_space = 0usize;
    for g in gear.iter().filter(|g| electrical(g)).take(MAX_DEVICES) {
        let field = fields.get(&g.level.to_ascii_lowercase()).unwrap_or(&empty);
        let top = g.hi.z + rl.gear.dedicated_above_ft * upf;
        let mut seen: BTreeSet<Handle> = BTreeSet::new();
        for o in &field.obs {
            let foreign = matches!(o.trade, "mechanical" | "plumbing" | "fire");
            let over = o.lo.x < g.hi.x && o.hi.x > g.lo.x && o.lo.y < g.hi.y && o.hi.y > g.lo.y && o.hi.z > g.hi.z && o.lo.z < top;
            // Its pieces, not only its whole box (a run offset round the gear has a box over it).
            let over = over && faces_over(d, o.handle, Vec3::new(g.lo.x, g.lo.y, g.hi.z), Vec3::new(g.hi.x, g.hi.y, top));
            if foreign && over && seen.insert(o.handle) && clashes.len() < MAX_ITEMS {
                gear_space += 1;
                let floor = sp.level(&g.level).map_or(0.0, |l| l.elevation_ft * upf);
                clashes.push(json!({
                    key::KIND: "clash",
                    "a": {"what": "gear dedicated space", key::CIRCUIT: "", "trade": "electrical", "gear": g.tag, "handle": g.handle.hex()},
                    "b": {"handle": o.handle.hex(), "category": o.category, key::SYSTEM: o.system, "trade": o.trade},
                    "pair": format!("electrical × {}", o.trade),
                    key::LEVEL: g.level,
                    "at": [r2((g.lo.x + g.hi.x) / 2.0), r2((g.lo.y + g.hi.y) / 2.0), r2((o.lo.z.max(g.hi.z) - floor) / upf)],
                    "clearance_in": 0.0,
                    "fix": format!("the {} {} is in panel {}'s dedicated electrical space (its footprint to 6 ft above it, NEC 110.26(E)(1)): move it out of that column, or add the protection 110.26(E)(1)(b) asks for", o.category, o.system, g.tag),
                }));
            }
        }
    }

    // -- Box fill (314.16): what enters each device's box, checked against the box the pieces
    // give it ([`check_box_fill`], once they are cut). --
    let final_hot: HashMap<&str, String> = tags
        .iter()
        .filter_map(|t| Some((t.id.as_str(), super::mepatoms::conductor_parts(field_of(t, key::CONDUCTORS)?).into_iter().find(|p| !p.2)?.1)))
        .collect();
    let order_sz = |s: &str| rl.vdrop.sizes.iter().position(|x| x == s).unwrap_or(0);
    let box_conductors: Vec<Value> = box_in
        .iter()
        .filter_map(|(di, conds)| {
            let dv = devs.get(*di)?;
            let sized: Vec<Value> = conds
                .iter()
                .map(|(n, sz, of)| {
                    let up = of.as_deref().and_then(|c| final_hot.get(c)).filter(|f| order_sz(f) > order_sz(sz)).cloned();
                    json!([n, up.unwrap_or_else(|| sz.clone())])
                })
                .collect();
            let mut b = json!({"device": dv.handle.hex(), key::KIND: dv.kind, key::LEVEL: dv.level, key::CIRCUIT: dv.circuit, "yoke": dv.yoke, key::CONDUCTORS: sized});
            // A conductor larger than the device's terminals take is spliced in its box to a
            // pigtail of the size its breaker needs (Q6243): the design's size beside the one built.
            let entering: Vec<(u64, String)> =
                sized.iter().filter_map(|c| Some((c.get(0)?.as_u64()?, c.get(1)?.as_str()?.to_string()))).collect();
            if let Some(landing) = entering.iter().map(|(_, s)| s.clone()).max_by_key(|s| order_sz(s)) {
                let panel = super::printcond::parse_circuit(&dv.circuit).map(|(p, _)| p).unwrap_or_default();
                if let Some(pig) = size::pigtail(&landing, trip_of(&panel, &dv.circuit), rl) {
                    // What the device lands: a hot and the neutral on one pole, each hot on more.
                    let lands = match poles_of(&panel, &dv.circuit) {
                        1 => 2,
                        p => u64::from(p),
                    };
                    let count = entering
                        .iter()
                        .filter(|(_, s)| order_sz(s) > order_sz(&rl.terminals.max_size))
                        .map(|(n, _)| *n)
                        .max()
                        .unwrap_or(1)
                        .min(lands);
                    b["pigtail"] = json!({
                        "size": pig, "count": count, "landing": landing, "inches": rl.terminals.pigtail_in,
                        "why": format!(
                            "#{landing} enters the box; the device's terminals take #{} at most: {count} #{pig} pigtail(s) spliced to it in the box ({})",
                            rl.terminals.max_size, rl.terminals.source
                        ),
                    });
                }
            }
            Some(b)
        })
        .take(MAX_DEVICES)
        .collect();
    let pigtailed: Vec<&Value> = box_conductors.iter().filter(|b| b.get("pigtail").is_some()).collect();
    let mut pigtails_by_landing: BTreeMap<String, usize> = BTreeMap::new();
    for b in &pigtailed {
        *pigtails_by_landing.entry(format!("#{}", b["pigtail"]["landing"].as_str().unwrap_or_default())).or_default() += 1;
    }
    let terminals = json!({
        "devices_pigtailed": pigtailed.len(), "by_landing_size": pigtails_by_landing, "max_size": format!("#{}", rl.terminals.max_size),
        "source": rl.terminals.source,
    });

    // -- The holes through the framing: each member's holes apart by the rule (edge to edge, in
    // the web's plane); the closer ones are review items. --
    let pairs = close_holes(&mut bored, &rl.framing, upf);
    let too_close = pairs.len();
    for c in pairs {
        let (p, q) = (&c.p, &c.q);
        if clashes.len() >= MAX_ITEMS {
            break;
        }
        let floor = sp.level(&p.level).map_or(0.0, |l| l.elevation_ft * upf);
        let mut item = json!({
            key::KIND: "clash",
            "a": {"what": "bored hole", key::CIRCUIT: p.circuit, "trade": "electrical", key::SYSTEM: BRANCH_SYSTEM},
            "b": {"handle": p.host.hex(), "category": FRAMING, key::SYSTEM: p.member, "trade": "framing", key::CIRCUIT: q.circuit},
            "pair": "electrical × framing",
            key::LEVEL: p.level,
            "at": [r2(q.at.x), r2(q.at.y), r2((q.z - floor) / upf)],
            "clearance_in": r2(c.need_in),
            "fix": format!(
                "two holes in one {} are {:.1} in apart edge to edge, the hole rule asks {:.1} in ({}× the larger): bore them farther apart, run both raceways through one hole sized for them, or cross in the next bay",
                p.member, c.apart_in.max(0.0), c.need_in, rl.framing.apart_x
            ),
        });
        if let Some(k) = c.corrected {
            item["corrected"] = k;
        }
        clashes.push(item);
    }
    let mut holes_by_level: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for h in &bored {
        let k = if h.dia_in > 0.0 { format!("{} hole", super::mepatoms::trade_size(h.dia_in)) } else { "through truss web".to_string() };
        *holes_by_level.entry(h.level.clone()).or_default().entry(k).or_default() += 1;
    }
    let framed_levels: Vec<String> = fields.iter().filter(|(_, f)| f.framed()).map(|(k, _)| k.clone()).collect();
    let framing_report = json!({
        "levels_framed": framed_levels,
        "members": members.len(),
        "members_by_kind": members.iter().fold(BTreeMap::<&str, usize>::new(), |mut m, x| {
            *m.entry(x.kind).or_default() += 1;
            m
        }),
        "members_source": member_source,
        "bored_holes": bored.iter().filter(|h| h.dia_in > 0.0).count(),
        "truss_passes": bored.iter().filter(|h| h.dia_in <= 0.0).count(),
        "by_level": holes_by_level,
        "holes_too_close": too_close,
        "blocked_pieces": clashes.iter().filter(|c| c["b"]["category"] == json!(FRAMING) && c["a"]["what"] != json!("bored hole")).count(),
        "rules": {"flange_in": rl.framing.flange_in, "edge_in": rl.framing.edge_in, "hole_over_in": rl.framing.hole_over_in, "min_end_ft": rl.framing.min_end_ft, "apart_x": rl.framing.apart_x},
        "source": rl.framing.source,
        "note": if members.is_empty() { "the documents read give no floor framing or roof trusses: the router keeps to the ceiling-space tiers only" } else { "raceways keep to the joist bays along the members and bore the web only in its hole zone; each hole is listed (bored_holes) and taken off" },
    });
    let bored_list: Vec<Value> = bored
        .iter()
        .take(MAX_ITEMS)
        .map(|h| {
            let floor = sp.level(&h.level).map_or(0.0, |l| l.elevation_ft * upf);
            json!({
                key::LEVEL: h.level, key::CIRCUIT: h.circuit, "member": h.member, "floor": h.host.hex(),
                "hole_in": r3(h.dia_in), "raceway_in": h.raceway_in, "end_ft": r2(h.end_ft),
                "at": [r2(h.at.x), r2(h.at.y), r2((h.z - floor) / upf)],
                "item": rl.framing.item(h.kind, h.dia_in),
                "design": if h.design.is_empty() { Value::Null } else { json!(h.design) },
            })
        })
        .collect();

    // -- The low-voltage outlets' pathways (Q6203), over the same model. --
    let lv_cx = lv::Ctx {
        d,
        sp,
        upf,
        rl,
        fields: &fields,
        empty: &empty,
        rated: &rated,
        devs: &devs,
        tiers_of: &tiers_of,
        box_ceiling: &box_ceiling,
        ceiling_at: &ceiling_at,
        corridors: &corridors,
        carry: &carry,
    };
    let lv_out = lv::route(&lv_cx);
    // -- The fire alarm circuits (Q6503): NACs from their power supplies, SLC loops, the
    // annunciator's bus and the power supplies' start circuits from the control panel. --
    let fa_out = fa::route(&fa::Ctx { base: &lv_cx, gear: &gear });

    // -- The runs and tags out; the report. --
    // A circuit none of whose devices is in the model is not routed (Q6489): its estimated route
    // would connect nothing (a raceway in the air where its devices were never built). Listed,
    // its route gone, a question for review; a label routed under another tag of its level is
    // routed (its other tags' estimates go as that one's, Q6235).
    let routed_labels: BTreeSet<(String, String)> = tags
        .iter()
        .filter(|t| !t.id.contains(HOME_PART))
        .filter_map(|t| Some((t.level.to_ascii_lowercase(), field_of(t, key::CIRCUIT)?.trim().to_ascii_uppercase())))
        .collect();
    for (id, label, level, sheet) in no_device {
        if routed_labels.contains(&(level.to_ascii_lowercase(), label.trim().to_ascii_uppercase())) || !out.no_device.insert(id.clone()) {
            continue;
        }
        if unrouted.len() < MAX_ITEMS {
            unrouted.push(json!({
                key::CIRCUIT: label, key::LEVEL: level, "tag": id, "sheet": sheet, "no_device": true,
                "reason": NO_DEVICE_REASON,
            }));
        }
    }
    let mut by_pair: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for c in &clashes {
        let pair = c["pair"].as_str().unwrap_or("electrical × ?").to_string();
        let level = c[key::LEVEL].as_str().unwrap_or_default().to_string();
        *by_pair.entry(pair).or_default().entry(level).or_default() += 1;
    }
    let routed_ft: f64 = runs.iter().map(|r| run_ft(r, upf)).sum();
    let mut by_method: BTreeMap<String, f64> = BTreeMap::new();
    let tag_method: HashMap<&str, &str> = tags.iter().filter_map(|t| Some((t.id.as_str(), field_of(t, "conduit")?))).collect();
    for r in &runs {
        let m = super::printcond::circuit_of_run(r).and_then(|c| tag_method.get(c)).copied().unwrap_or("?");
        *by_method.entry(format!("{m} {}", super::mepatoms::trade_size(r.size_in[0]))).or_default() += run_ft(r, upf);
    }
    let estimated_ft: f64 = sp.mep.runs.iter().filter(|r| r.system == est).map(|r| run_ft(r, upf)).sum();
    // Pieces off both plan axes (none, by construction: checked, not assumed).
    let hair = upf / 12.0;
    let diagonal = runs
        .iter()
        .filter(|r| r.source_sheet != IN_WALL)
        .flat_map(|r| r.points.windows(2))
        .filter(|w| matches!(w, [a, b] if (a[0] - b[0]).abs() > hair && (a[1] - b[1]).abs() > hair))
        .count();
    // The lengths by room (each circuit's: the room most of its devices are in) and level.
    // Each circuit's legs' cable by its size now its conductors are sized (a circuit upsized for
    // its voltage drop is that size in its legs too; a switch loop the loop's count of it).
    for (ci, legs) in &cable_legs {
        let Some(c) = circs.get(*ci) else { continue };
        let id = {
            let base = tag_at(c.tag).map(|t| t.id.clone()).unwrap_or_default();
            if c.part.is_empty() { base } else { format!("{base}@{}", c.part) }
        };
        let mk =
            tags.iter().find(|t| t.id == id).and_then(|t| field_of(t, key::CONDUCTORS)).unwrap_or(super::printcond::DEFAULT_CONDUCTORS).to_string();
        let hot = super::mepatoms::conductor_parts(&mk).into_iter().find(|p| !p.2).map_or_else(|| "12".to_string(), |p| p.1);
        for (n, ft) in legs {
            let size = if *n == 0 { cable_size(&mk) } else { cable_size(&format!("{n}#{hot} + 1#{hot}G")) };
            *cable_sizes.entry(*ci).or_default().entry(size).or_default() += ft;
        }
    }
    let mut rows: Vec<(String, String, Lens, BTreeMap<String, f64>)> = Vec::new();
    let mut circuit_rows: Vec<Value> = Vec::new();
    let c_id = |c: &Circ| {
        let base = tag_at(c.tag).map(|t| t.id.clone()).unwrap_or_default();
        if c.part.is_empty() { base } else { format!("{base}@{}", c.part) }
    };
    let mut keys: Vec<usize> = lens.keys().copied().collect();
    keys.sort_unstable();
    for ci in keys {
        let (Some(c), Some(l)) = (circs.get(ci), lens.get(&ci)) else { continue };
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        for r in c.devs.iter().filter_map(|i| devs.get(*i)).map(|d| d.room.trim()).filter(|r| !r.is_empty()) {
            *n.entry(r).or_default() += 1;
        }
        let room = n.iter().max_by_key(|(_, k)| **k).map(|(r, _)| (*r).to_string()).unwrap_or_default();
        if circuit_rows.len() < MAX_CIRCUITS {
            let t = tags.iter().find(|t| t.id == c_id(c)).or_else(|| tag_at(c.tag));
            let mk = t.and_then(|t| field_of(t, key::CONDUCTORS)).unwrap_or_default().to_string();
            circuit_rows.push(json!({
                key::CIRCUIT: c.label, "id": c_id(c), key::LEVEL: c.level, key::ROOM: room,
                "method": t.and_then(|t| field_of(t, "conduit")).unwrap_or_default(),
                "raceway_ft": r1(l.in_area + l.own_home), "conductor_ft": r1(l.own_wire), key::CONDUCTORS: mk,
                "cable_ft": r1(l.cable), "cable_ft_by_size": cable_sizes.get(&ci).map(|m| m.iter().map(|(k, v)| (k.clone(), json!(r1(*v)))).collect::<serde_json::Map<_, _>>()).unwrap_or_default(),
            }));
        }
        rows.push((c.level.clone(), room, *l, cable_sizes.get(&ci).cloned().unwrap_or_default()));
    }
    let lengths = lengths_report(sp, &rows);
    // -- A clash the routing could not route around (Q6216, `E-CLASH-OFFSET`): the field offsets
    // the raceway under the other trade's duct, pipe or raceway (over it where under would drop
    // into the ceiling), the clearance kept; the run takes the offset across the obstacle and the
    // clash keeps the design height beside the installed one. One the space can't take stays. --
    let offset_rule = super::provenance::rule("E-CLASH-OFFSET");
    let mut clash_offsets: Vec<Value> = Vec::new();
    for c in clashes.iter_mut().take(MAX_ITEMS) {
        let what = c["a"]["what"].as_str().unwrap_or_default().to_string();
        if matches!(what.as_str(), "drop" | "vertical conduit" | "riser" | "gear dedicated space") || c["b"]["category"] == json!(FRAMING) {
            continue;
        }
        let level = c[key::LEVEL].as_str().unwrap_or_default().to_string();
        let num = |v: &Value| v.as_f64().filter(|x| x.is_finite());
        let (Some(bx), Some(at), Some(z_ft)) =
            ((0..4).map(|i| num(&c["obstacle_box"][i])).collect::<Option<Vec<f64>>>(), num(&c["at"][0]).zip(num(&c["at"][1])), num(&c["at"][2]))
        else {
            continue;
        };
        let (Some(under), Some(over), Some(l)) = (num(&c["offset_ft"]["under"]), num(&c["offset_ft"]["over"]), sp.level(&level)) else { continue };
        let ceiling = if l.ceiling_ft > 0.0 { l.ceiling_ft } else { rl.route.default_ceiling_ft };
        let top = l.height_ft.max(ceiling + 1.0) - rl.route.structure_depth_in / 12.0;
        // Under, else over: where the ceiling space takes it; else around it in plan at the same
        // height (the shorter side).
        let vertical = if under >= ceiling + rl.route.above_ceiling_in / 12.0 - 1e-6 {
            Some(("under", under))
        } else if over <= top + 1e-6 {
            Some(("over", over))
        } else {
            None
        };
        let label = c["a"]["circuit"].as_str().unwrap_or_default().to_string();
        let at = Vec2::new(at.0, at.1);
        let fits = |r: &MepRun| same_level(&r.level, &level) && r.top_ft.is_none() && r.system == BRANCH_SYSTEM;
        let own = runs.iter().position(|r| fits(r) && !label.is_empty() && r.id.contains(&label) && offset_at(r, at, z_ft, upf).is_some());
        let Some(ri) = own.or_else(|| runs.iter().position(|r| fits(r) && offset_at(r, at, z_ft, upf).is_some())) else { continue };
        let Some(r) = runs.get_mut(ri) else { continue };
        let obstacle = format!("{} {}", c["b"]["category"].as_str().unwrap_or_default(), c["b"][key::SYSTEM].as_str().unwrap_or_default());
        let (path, key, design, installed, reason) = match vertical {
            Some((side, bottom)) => {
                let Some(st) = offset_run(r, at, z_ft, [bx[0], bx[1], bx[2], bx[3]], bottom, upf) else { continue };
                let reason = format!(
                    "the {what} at {z_ft:.2} ft AFF runs through the {obstacle}: offset {side} it at {bottom:.2} ft AFF, {} in clear",
                    c["clearance_in"]
                );
                (vec![st.0, st.1], "bottom_ft", format!("{z_ft:.2}"), format!("{bottom:.2}"), reason)
            }
            None => {
                let Some((pts, extra_ft)) = detour_run(r, at, z_ft, [bx[0], bx[1], bx[2], bx[3]], upf) else { continue };
                let reason = format!(
                    "the {what} at {z_ft:.2} ft AFF runs through the {obstacle} and the ceiling space takes no offset under or over it: run around it in plan, {extra_ft:.1} ft longer, {} in clear",
                    c["clearance_in"]
                );
                (pts, "route", format!("straight through the {obstacle}"), format!("around the {obstacle} ({extra_ft:.1} ft longer)"), reason)
            }
        };
        c["corrected"] = json!({"key": key, "design": design, "installed": installed, "rule": offset_rule.id, "reason": reason});
        if clash_offsets.len() < MAX_ITEMS {
            clash_offsets.push(json!({
                key::LEVEL: level, key::CIRCUIT: label, "run": r.id, "path": path.iter().map(|p| [r2(p.x), r2(p.y)]).collect::<Vec<_>>(),
                "key": key, "design": design, "installed": installed, "reason": reason, "rule": offset_rule.id,
            }));
        }
    }
    let conductor_sizing = json!({
        "upsized_by_reason": sizing.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
        "rule": "a branch circuit's conductors are the smallest its breaker allows unless the documents give a size or a voltage-drop or derating calculation needs more",
        "voltage_drop": rl.vdrop.source, "load": rl.vdrop.moment_source, "homerun_first": rl.vdrop.homerun_first_source,
    });
    // The feeders' risers through the floors (Q6347): their firestop with the branch circuits'.
    feeder_floor_penetrations(sp, &carry, rl, &mut penetrations);
    // The documents' wire-length table the sizing read (Q6340), and the branched trees.
    let wire_size_table = match len_tables.first() {
        None => json!(null),
        Some(t) => json!({
            "bands": t.bands.iter().map(|b| json!({"amps": b.amps, "volts": b.volts, "size": b.size, "max_ft": b.max_ft})).collect::<Vec<_>>(),
            "read": t.cite(),
            "sheet": t.sheet,
            "from": len_from.first().map_or("", |f| f.words()),
            "tables": len_tables.len(),
        }),
    };
    let branched_trees = json!({"circuits": branched_n, "items": branched_rows, "source": rl.route.branch_source});
    out.report = json!({
        "circuits": circs.len(),
        "routed_circuits": homes.len(),
        "devices": devs.len(),
        "devices_without_circuit": no_circuit,
        "devices_without_tag": no_tag,
        "runs": runs.len(),
        "in_wall_legs": in_wall_legs,
        "ceiling_legs": ceiling_legs,
        "homeruns": groups.len(),
        "homeruns_by_corridor": corridor_homes,
        "risers": risers,
        "drops_moved_along_wall": drops_moved,
        "vertical_clashes": drop_clashes,
        "grouped_circuits": grouped_circuits,
        "routed_ft": r1(routed_ft),
        "diagonal_pieces": diagonal,
        "estimated_ft_before": r1(estimated_ft),
        "ft_by_method_size": by_method.iter().map(|(k, v)| (k.clone(), json!(r1(*v)))).collect::<serde_json::Map<_, _>>(),
        "methods": methods_used.iter().map(|(k, (n, s))| json!({"area_method": k, "circuits": n, "source": s})).collect::<Vec<_>>(),
        "wire_size_table": wire_size_table,
        "minimum_size_in": min_in,
        "minimum_source": min_src,
        "max_circuits_per_homerun": max_group,
        "max_circuits_source": group_src,
        "clashes": clashes,
        "clashes_by_pair_level": by_pair,
        "gear_space_clashes": gear_space,
        "conflicts": conflicts,
        "entry_unknown": entry_unknown,
        "penetrations": penetrations,
        "framing": framing_report,
        "bored_holes": bored_list,
        "box_fill": {"checked": 0, "over": [], "pending": box_conductors},
        "conductors_upsized": upsized,
        "fill": fill_rows,
        "derated": derated,
        "unrouted": unrouted,
        "feeder_circuits": feeder_circuits,
        "fed_as_feeders": fed_as_feeders,
        "clearance_source": rl.clearance_source(),
        "route_source": rl.route.source,
    }); // What the build filled in and corrected for the field (Q6216).
    out.report["inferred_circuits"] = json!({"total": inferred_rows.len(), "devices": inferred_devs.len(), "items": inferred_rows, "joined": joined_rows.len(), "joined_items": joined_rows});
    out.report["branched_trees"] = branched_trees;
    out.report["wall_drops"] =
        json!({"into_wall_behind_body": drops_into_wall, "in_wall_legs_over_the_ceiling": open_wall_legs, "source": rl.route.wall_drop_source});
    out.report[WIRING_KEY] = json!({"circuits": wiring_rows, "basis": WIRING_BASIS});
    out.report["floor_boxes_under_slab"] = json!({
        "boxes": feeds.len(),
        "fed": under_slab_rows.len(),
        "keynote_runs_taken": keynote_taken.len(),
        "length_ft": r1(under_slab_ft),
        "items": under_slab_rows,
        "source": rl.route.on_grade_source,
        "note": "each floor box on the slab on grade fed from below the slab: buried from the box to the nearest wall of its room and stubbed up there, where its circuit's raceway above the floor takes it on; a keynote's under-slab conduit from the box is that raceway (it carries the circuit, its empty copy goes)",
    });
    out.report["equipment_whips"] = json!({
        "whips": whip_n,
        "length_ft": r1(whip_ft),
        "items": whip_rows,
        "source": super::provenance::rule(super::equipdisc::RULE).basis_for(""),
    });
    out.keynote_taken = keynote_taken;
    out.report["clashes_corrected"] = json!(clash_offsets.len());
    out.report["same_circuit_members"] = json!(same_circuit_members);
    out.report["clash_offsets"] = json!(clash_offsets);
    if let Some(o) = out.report.as_object_mut() {
        o.insert("conductor_sizing".into(), conductor_sizing);
        o.insert("terminals".into(), terminals);
    }
    // What Q6206 adds: the labels resolved, the switch loops, the shared raceway, the proposed
    // circuits, each circuit's own lengths.
    // The devices on the routed circuits, by kind (what became routed).
    let mut routed_kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for h in &homes {
        for d in circs.get(h.circ).map(|c| c.devs.as_slice()).unwrap_or_default().iter().filter_map(|i| devs.get(*i)) {
            *routed_kinds.entry(d.kind.as_str()).or_default() += 1;
        }
    }
    let gap_more = json!({
        "routed_devices_by_kind": routed_kinds,
        "devices_without_tag_before": no_tag_before,
        "tags_resolved": {"devices": resolved_devices, "circuits": resolved_rows.len(), "items": resolved_rows, "source": gap::rules().tag_reading.source},
        "tags_unresolved": unresolved_rows,
        "switches_unjoined": switches_unjoined,
        "switch_loop_legs": switch_loop_legs,
        "cable_floor_legs": floor_legs,
        "legs_fill_sized": legs_fill_sized,
        "switch_loop_source": gap::rules().switch_loop.source,
        "shared_raceway": shared_report,
        "proposed_circuits": {"total": proposed.len(), "by_level_kind": proposed_by, "items": proposed, "source": gap::rules().proposed.source},
        "circuit_lengths": circuit_rows,
    });
    if let (Some(o), Value::Object(m)) = (out.report.as_object_mut(), gap_more) {
        o.extend(m);
    }
    // What Q6200 adds: the switch legs, the cable's paths, the makeup, the lengths by room.
    let more = json!({
        "switch_legs": switch_legs,
        "room_circuits_on_own_panel": room_own_panel,
        "switch_legs_source": rl.switch_legs.source,
        "cable_stud_legs": stud_legs,
        "cable_paths": cable_paths.len(),
        "cable_source": rl.cable.source,
        "makeup": {"box_ft": box_makeup, "box_min_in": ar.makeup_min_in, "box_allowance_in": ar.makeup_allowance_in, "panel_ft": panel_makeup, "panel_height_share": ar.panel_makeup_height_share, "source": format!("{}; {}", ar.makeup_source, ar.panel_makeup_source)},
        "lengths": lengths,
    });
    if let (Some(o), Value::Object(m)) = (out.report.as_object_mut(), more) {
        o.extend(m);
    }
    out.report["lv_outlets"] = json!(lv_outlets.len());
    out.report["lv_pathways"] = lv_out.report;
    out.report["fire_alarm"] = fa_out.report;
    out.report["site_loads"] = site_fed.report;
    // The check: no routed branch run reaches out across the site (Q6677).
    out.report["branch_outside_building"] = site::outside_branch(d, sp, &runs, BRANCH_SYSTEM, rl, upf);
    // The check (Q6867): every routed branch run concealed, in a wall's body or above its room's
    // ceiling, unless its room is marked exposed.
    out.report["concealment"] = concealment(&runs, sp, &wall_pieces, &gear, &ceiling_at, &exposed_runs, upf);
    out.cable = cable_paths;
    out.runs = runs;
    // The documents route the slab level's homeruns below the slab (Q6348): every routing does.
    if !methods.below_slab_homeruns.trim().is_empty() {
        super::ugcircuit::bury_homeruns(sp, &mut out.runs, &methods.below_slab_homeruns);
    }
    out.runs.extend(lv_out.runs);
    out.runs.extend(fa_out.runs);
    out.runs.extend(site_fed.runs);
    // Every run the routing writes has the shape the spec's own check asks (Q6662): a leg of no
    // length or a height per point is mended, one that can't be is dropped, each with a note.
    out.report["runs_checked"] = check_runs(&mut out.runs, upf);
    out.tags = tags;
    out.tags.extend(lv_out.tags);
    out.tags.extend(fa_out.tags);
    out
}

/// Where routed branch runs are laid in the open (Q6867): each stretch of a branch run (`runs`,
/// on [`BRANCH_SYSTEM`]) below its room's ceiling (`ceiling_at`, else its level's) that is in no
/// wall's body (`walls`) and not at its panel (`gear`): a drop down a wall's face, a run across
/// a room. The runs of `exposed` (their rooms marked exposed) are left out. Counts and the first
/// ones.
fn concealment(
    runs: &[MepRun],
    sp: &BuildingSpec,
    walls: &[super::propfill::WallPiece],
    gear: &[GearEl],
    ceiling_at: &dyn Fn(&str, Vec2) -> Option<f64>,
    exposed: &BTreeSet<usize>,
    upf: f64,
) -> Value {
    let tiny = upf / 96.0;
    let in_wall = |level: &str, p: Vec2, z: f64| {
        walls.iter().any(|(lv, _, hull, zr)| {
            lv.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(level))
                && z >= zr[0] - tiny
                && z <= zr[1] + tiny
                && hull.len() >= 3
                && (cadaddy_geom::point_in_polygon(hull, p)
                    || hull.iter().enumerate().any(|(k, a)| hull.get((k + 1) % hull.len()).is_some_and(|b| seg_dist(p, *a, *b) <= tiny)))
        })
    };
    let at_gear = |level: &str, p: Vec2| {
        gear.iter()
            .any(|g| same_level(&g.level, level) && p.x >= g.lo.x - tiny && p.x <= g.hi.x + tiny && p.y >= g.lo.y - tiny && p.y <= g.hi.y + tiny)
    };
    let (mut drops, mut across, mut checked) = (0usize, 0usize, 0usize);
    let mut items: Vec<Value> = Vec::new();
    for (i, r) in runs.iter().enumerate().take(MAX_RUNS) {
        if r.system != BRANCH_SYSTEM || exposed.contains(&i) {
            continue;
        }
        let Some(level) = sp.level(&r.level) else { continue };
        let floor = level.elevation_ft * upf;
        if super::wallgen::roof_level(&sp.levels, &level.name) {
            continue;
        }
        checked += 1;
        let path = super::mepatoms::build::run_path(r, floor, upf);
        for w in path.windows(2).take(4096) {
            let [a, b] = w else { continue };
            let (pa, pb) = (a.xy(), b.xy());
            let vertical = pa.dist(pb) <= tiny;
            // Sampled along its length, its ends' own points left to the box or gear they meet.
            let open = [0.25, 0.5, 0.75].iter().map(|t| *a + (*b - *a) * *t).find(|q| {
                let p = q.xy();
                let ceiling = ceiling_at(&r.level, p).unwrap_or(floor + level.ceiling_ft * upf);
                q.z < ceiling - tiny && !in_wall(&r.level, p, q.z) && !at_gear(&r.level, p)
            });
            let Some(q) = open else { continue };
            if vertical {
                drops += 1;
            } else {
                across += 1;
            }
            if items.len() < 50 {
                items.push(json!({
                    "run": i, key::LEVEL: r.level, "what": if vertical { "drop" } else { key::LEVEL },
                    "at": [r2(q.x / upf), r2(q.y / upf)], "z_ft": r2((q.z - floor) / upf),
                }));
            }
        }
    }
    json!({
        "runs_checked": checked,
        "exposed_drops": drops,
        "exposed_level_pieces": across,
        "items": items,
        "rule": rules().route.wall_drop_source,
    })
}

/// An MEP run's piece (a stick, fitting, box, cable, wire): not a building trade's (studs,
/// sheets, joists are atoms too, and a reroute keeps them).
pub(crate) fn mep_piece(e: &Entity) -> bool {
    super::mepatoms::is_atom(e) && !super::tradeatoms::is_trade_piece(e) && !super::breakers::is_breaker(e) && !super::pipeaccess::is_accessory(e)
}

/// The sheet a circuit was read on (its tag's), for the run's source.
fn tag_sheet(t: &ElementTag) -> String {
    field_of(t, "sheet").unwrap_or_default().to_string()
}

/// Checks the routed `runs` against the spec's shape for a run ([`MepRun::shape_ok`]): a run
/// whose heights aren't one per segment is mended ([`MepRun::mend_shape`]); one still off, or
/// with neither plan length nor rise (within 1/8" at `upf` sheet units a foot), is dropped. A
/// segment of no length between other heights stays: it is the run's vertical leg. The report:
/// how many were checked, mended and dropped, and each mended or dropped run with why.
pub(crate) fn check_runs(runs: &mut Vec<MepRun>, upf: f64) -> Value {
    let tol = upf / 96.0;
    let checked = runs.len();
    let mut items: Vec<Value> = Vec::new();
    let (mut mended, mut dropped) = (0usize, 0usize);
    runs.retain_mut(|r| {
        let did = r.mend_shape();
        let no_plan = r.points.windows(2).all(|w| if let [a, b] = w { (b[0] - a[0]).hypot(b[1] - a[1]) <= tol } else { true });
        let (lo, hi) = r.bottoms_ft.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), b| (lo.min(*b), hi.max(*b)));
        let rise = hi - lo;
        let empty = r.top_ft.is_none() && no_plan && (rise.is_nan() || rise <= 1.0 / 96.0);
        let keep = r.shape_ok() && !empty;
        if !keep {
            dropped += 1;
        } else if !did.is_empty() {
            mended += 1;
        }
        if (!keep || !did.is_empty()) && items.len() < MAX_ITEMS {
            let what = if keep {
                format!("mended: {}", did.join("; "))
            } else if empty {
                "dropped: a run of no length".to_string()
            } else {
                "dropped: its points and heights don't make a run (2 points or more with one bottom height per segment, or a riser's 1 point under its top)".to_string()
            };
            items.push(json!({"id": r.id, key::SYSTEM: r.system, key::LEVEL: r.level, "what": what}));
        }
        keep
    });
    json!({"checked": checked, "mended": mended, "dropped": dropped, "items": items})
}

/// A run's length, feet (risers by their height).
fn run_ft(r: &MepRun, upf: f64) -> f64 {
    if let Some(top) = r.top_ft {
        return (top - r.bottoms_ft.first().copied().unwrap_or(top)).abs();
    }
    let plan: f64 = r.points.windows(2).map(|w| if let [a, b] = w { (b[0] - a[0]).hypot(b[1] - a[1]) } else { 0.0 }).sum::<f64>() / upf;
    let vert: f64 = r.bottoms_ft.windows(2).map(|w| if let [a, b] = w { (b - a).abs() } else { 0.0 }).sum();
    plan + vert
}

/// The rated walls a seated leg crosses, each a penetration with its firestop.
#[allow(clippy::too_many_arguments)]
/// A hole a routed raceway bores through a framing member (or its pass through a truss's web).
#[derive(Clone, Debug)]
struct Bored {
    level: String,
    circuit: String,
    obstacle: usize,
    member: String,
    host: Handle,
    at: Vec2,
    z: f64,
    along: f64,
    dia_in: f64,
    raceway_in: f64,
    end_ft: f64,
    /// A hole bored for two raceways (Q6216): the design's two holes it stands for.
    design: String,
    kind: FrameKind,
}

/// Two holes of one member closer than the hole rule allows (edge to edge, in the web's plane).
#[derive(Clone, Debug)]
struct ClosePair {
    p: Bored,
    q: Bored,
    apart_in: f64,
    need_in: f64,
    /// The field's correction (Q6216, `E-BORE-SHARE`), when it settles them.
    corrected: Option<Value>,
}

/// Each member's holes apart by the hole rule; each pair closer is listed. Where the hole rule
/// takes one hole sized for both raceways at both holes' distance from the bearing, the field
/// bores that one instead (`E-BORE-SHARE`): the first hole is bored for both, its design (the two
/// holes) kept, and the second is gone. A hole shares once.
fn close_holes(bored: &mut Vec<Bored>, fr: &FramingRules, upf: f64) -> Vec<ClosePair> {
    let mut per_member: BTreeMap<(String, usize), Vec<usize>> = BTreeMap::new();
    for (i, h) in bored.iter().enumerate().filter(|(_, h)| h.dia_in > 0.0) {
        per_member.entry((h.level.to_ascii_lowercase(), h.obstacle)).or_default().push(i);
    }
    let rule = super::provenance::rule("E-BORE-SHARE");
    let mut out = Vec::new();
    let mut shared: Vec<(usize, usize, f64, String)> = Vec::new();
    let mut in_shared: BTreeSet<usize> = BTreeSet::new();
    for ids in per_member.values_mut() {
        ids.sort_by(|a, b| {
            let k = |i: &usize| bored.get(*i).map_or((0.0, 0.0), |h| (h.along, h.z));
            k(a).partial_cmp(&k(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
        for w in ids.windows(2) {
            let [pi, qi] = w else { continue };
            let (Some(p), Some(q)) = (bored.get(*pi), bored.get(*qi)) else { continue };
            let apart_in = (q.along - p.along).hypot(q.z - p.z) / upf * 12.0 - (p.dia_in + q.dia_in) / 2.0;
            let need_in = fr.apart_x.max(0.0) * p.dia_in.max(q.dia_in);
            if apart_in + 1e-6 >= need_in {
                continue;
            }
            let one_in = p.raceway_in + q.raceway_in + fr.hole_over_in.max(0.0);
            let share = !in_shared.contains(pi) && !in_shared.contains(qi) && fr.min_end(one_in).is_some_and(|m| m <= p.end_ft.min(q.end_ft) + 1e-9);
            let corrected = share.then(|| {
                let design = format!("two holes ({:.3} in, {:.3} in) {:.1} in apart edge to edge", p.dia_in, q.dia_in, apart_in.max(0.0));
                let installed = format!("one {one_in:.3} in hole for both raceways");
                let reason = format!(
                    "the hole rule asks {need_in:.1} in between holes ({}× the larger); one hole sized for both raceways is bored instead",
                    fr.apart_x
                );
                shared.push((*pi, *qi, one_in, design.clone()));
                in_shared.extend([*pi, *qi]);
                json!({"key": "bored_holes", "design": design, "installed": installed, "rule": rule.id, "reason": reason})
            });
            out.push(ClosePair { p: p.clone(), q: q.clone(), apart_in, need_in, corrected });
        }
    }
    for (pi, qi, one_in, design) in &shared {
        if let Some(h) = bored.get_mut(*pi) {
            h.dia_in = *one_in;
            h.design = design.clone();
        }
        if let Some(h) = bored.get_mut(*qi) {
            h.dia_in = -1.0;
        }
    }
    bored.retain(|h| h.dia_in >= 0.0);
    out
}

/// The holes a seated leg bores through the framing over its level, into `out`; the pieces the
/// framing stops at the leg's own heights (a homerun seated at a smaller raceway's size), as
/// blocked pieces.
#[allow(clippy::too_many_arguments)]
fn bore(out: &mut Vec<Bored>, field: &Field, leg: &Leg, circuit: &str, level: &str, size_in: f64, upf: f64, rl: &RouteRules) -> Vec<Blocked> {
    let mut stopped = Vec::new();
    if !field.framed() {
        return stopped;
    }
    let r = size_in / 24.0 * upf;
    for (i, w) in leg.pts.windows(2).enumerate() {
        let [a, b] = w else { continue };
        let z = leg.z.get(i).copied().unwrap_or(0.0);
        match field.framing(*a, *b, z, r, upf, rl) {
            Ok(holes) => {
                for h in holes {
                    if out.len() >= MAX_BORED {
                        return stopped;
                    }
                    let Some(o) = field.obs.get(h.obstacle) else { continue };
                    out.push(Bored {
                        level: level.to_string(),
                        circuit: circuit.to_string(),
                        obstacle: h.obstacle,
                        member: o.system.clone(),
                        host: o.handle,
                        at: h.at,
                        z: h.z,
                        along: h.along,
                        dia_in: h.dia_in,
                        raceway_in: size_in,
                        design: String::new(),
                        end_ft: h.end_ft,
                        kind: h.kind,
                    });
                }
            }
            Err((obstacle, why)) => {
                let at = (*a + *b) * 0.5;
                stopped.push(Blocked { obstacle, at: Vec3::new(at.x, at.y, z), z, why });
            }
        }
    }
    stopped
}

fn penetrate(out: &mut Vec<Value>, rated: &[Rated], level: &str, leg: &Leg, circuit: &str, size_in: f64, upf: f64, floor: f64, rl: &RouteRules) {
    for (i, w) in leg.pts.windows(2).enumerate() {
        let [a, b] = w else { continue };
        let z = leg.z.get(i).copied().unwrap_or(0.0);
        for wall in rated.iter().filter(|x| same_level(&x.level, level) && x.top >= z) {
            if out.len() >= MAX_ITEMS {
                return;
            }
            if crosses(*a, *b, &wall.hull) {
                let at = wall.hull.iter().fold(Vec2::new(0.0, 0.0), |s, p| s + *p) * (1.0 / wall.hull.len().max(1) as f64);
                out.push(json!({
                    "wall": wall.handle.hex(), "wall_type": wall.wall_type, "rating": wall.rating, key::LEVEL: level,
                    key::CIRCUIT: circuit, "raceway_in": size_in, "at": [r2(at.x), r2(at.y), r2((z - floor) / upf)],
                    "firestop": format!("{} for {} raceway in a {} wall", rl.firestop.item, super::mepatoms::trade_size(size_in), wall.rating),
                    "source": rl.firestop.source,
                }));
            }
        }
    }
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// A box's stick ends this close (inches) land in it (Validate's touch default).
const BOX_TOUCH_IN: f64 = 1.0;

/// A box the field installs bigger: what it was and becomes, and why.
struct BoxFix {
    h: Handle,
    from: String,
    to: String,
    cu: f64,
    v: f64,
    /// Its inside length when a pull box (NEC 314.28), and the design box's.
    length_in: Option<f64>,
    design_len: Option<f64>,
    why: String,
}

/// The box that holds what `fill` asks of a box of `size` (`cu` cu in), the device of `kind`
/// in it if any: the next box or ring of the rules' ladder; past it, or for conductors #4 and
/// larger (NEC 314.28), a stock pull or junction box (beside a device's box, the device fed from
/// it). None when nothing in the rules holds it.
fn box_fix(
    h: Handle,
    size: &str,
    cu: f64,
    design_len: Option<f64>,
    kind: Option<&str>,
    fill: &super::validate_conduit::FillNeed,
    rl: &RouteRules,
) -> Option<BoxFix> {
    let bf = &rl.box_fill;
    let need = fill.need_cu_in;
    let mut why = format!("{need:.1} cu in of conductors and devices in a {size} of {cu} cu in");
    if fill.pull_len_in.is_none()
        && let Some((to, v)) =
            bf.bigger.iter().find(|(from, _, v)| size.contains(from.as_str()) && *v + 1e-9 >= need).map(|(_, to, v)| (to.clone(), *v))
    {
        if to.contains("ring") && !bf.bigger_source.is_empty() {
            why = format!("{why}: {}", bf.bigger_source);
        }
        return Some(BoxFix { h, from: size.to_string(), to, cu, v, length_in: None, design_len: None, why });
    }
    // A pull or junction box: long enough for 314.28, holding the rest by 314.16.
    let len = fill.pull_len_in.unwrap_or(0.0);
    let (name, l, v) = bf.pull.boxes.iter().find(|(_, l, v)| *l + 1e-9 >= len && *v + 1e-9 >= need)?.clone();
    if let (Some(l_need), Some(big)) = (fill.pull_len_in, fill.large.as_deref()) {
        why = format!("#{big} in it: {l_need:.1} in long ({}); {why}", bf.pull.source);
    }
    why = format!("{why}: {}", bf.pull.boxes_source);
    let (to, v) = match kind {
        Some(k) => {
            why = format!("{why}; {}", bf.pull.device_source);
            (
                format!("{name} beside the {}'s {size}, the raceways landing in it and the {} fed from it", k.replace('_', " "), k.replace('_', " ")),
                v + cu,
            )
        }
        None => (name, v),
    };
    Some(BoxFix { h, from: size.to_string(), to, cu, v, length_in: Some(l), design_len, why })
}

/// Box fill (NEC 314.16, and 314.28 with conductors #4 and larger) at each box, against the box
/// its pieces gave it (its `cubic_in`): the report's `box_fill` filled in, and each box the field
/// would install bigger corrected (the design box kept beside it).
///
/// What a box holds is counted from the built pieces (Q6557), as Validate recounts it: every run
/// whose stick ends land in the box, whatever device or circuit it serves (a raceway dropping
/// through the box of a device above the one it feeds, a gang box, a junction where runs meet),
/// each of its conductors once. A box the pieces don't measure (no body yet) takes what the
/// routing put in its device's box.
pub(crate) fn check_box_fill(d: &mut Drawing, report: &mut Value) {
    let rl = rules();
    let Some(pending) = report["box_fill"]["pending"].as_array().cloned() else { return };
    // Kept beside the report (which keeps the check's findings in its place): cutting the pieces
    // again from the stored routing (one run laid again, Q6687) sizes the boxes and their
    // pigtails by it as the routing did.
    if let Ok(b) = serde_json::to_vec(&pending) {
        d.embedded.insert(BOX_PENDING_FILE.into(), std::sync::Arc::new(b));
    }
    // The routing's view: what it brought into each device's box.
    let routed: HashMap<String, &Value> = pending.iter().filter_map(|p| Some((p["device"].as_str()?.to_ascii_uppercase(), p))).collect();
    // The pieces' view: what enters each box as built.
    let sp = d.building_spec.as_deref().and_then(|t| BuildingSpec::from_json(t).ok()).unwrap_or_default();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let net = super::validate_conduit::Net::raceways(d, &sp);
    let entering = super::validate_conduit::boxes_in(&net, BOX_TOUCH_IN / 12.0 * upf);
    let built: HashMap<Handle, (&super::validate_conduit::BoxEl, &super::validate_conduit::BoxIn)> =
        net.boxes.iter().zip(&entering).map(|(b, i)| (b.handle, (b, i))).collect();
    let dev_kind: HashMap<Handle, &str> = net.devs.iter().map(|v| (v.handle, v.kind.as_str())).collect();
    // Every box: its device, and the box as designed (a box corrected before is checked as
    // designed, so a second check finds and corrects it the same way).
    struct DesignBox {
        h: Handle,
        of: Option<String>,
        size: String,
        cu: f64,
        len: Option<f64>,
    }
    let mut boxes: Vec<DesignBox> = Vec::new();
    for e in d.model.iter().filter(|e| mep_piece(e)) {
        let ps = props::read(&e.common.xdata);
        if ps.get(super::mepatoms::ATOM_KEY).map(Prop::text).as_deref() != Some("box") {
            continue;
        }
        let Some(cu) = ps.get("cubic_in").and_then(|p| p.text().parse::<f64>().ok()) else { continue };
        let of = ps.get(key::BOX_OF).map(Prop::text).filter(|t| !t.is_empty());
        let (size, cu) = match (ps.get("design:size"), ps.get("design:cubic_in").and_then(|p| p.text().parse::<f64>().ok())) {
            (Some(s), Some(c)) => (s.text(), c),
            _ => (ps.get("size").map(Prop::text).unwrap_or_default(), cu),
        };
        let len = ps.get("design:length_in").and_then(|p| p.text().parse::<f64>().ok());
        if boxes.len() < MAX_DEVICES {
            boxes.push(DesignBox { h: e.handle, of, size, cu, len });
        }
    }
    let (mut checked, mut over) = (0usize, Vec::new());
    let mut from_pieces = 0usize;
    // The boxes the field installs bigger (Q6216, `E-BOX-FILL`): the box, what it becomes, why.
    let mut fixes: Vec<BoxFix> = Vec::new();
    for b in &boxes {
        let p = b.of.as_deref().and_then(|h| routed.get(&h.to_ascii_uppercase()).copied());
        let piece = built.get(&b.h).filter(|(_, i)| !i.conds.is_empty() || i.unknown_cable > 0);
        let yoke = match b.of.as_deref().and_then(Handle::parse_hex).and_then(|h| dev_kind.get(&h)) {
            Some(k) => super::validate_conduit::yoke_kind(k),
            None => p.is_some_and(|p| p["yoke"].as_bool().unwrap_or(false)),
        };
        let (fill, runs, box_len) = match (piece, p) {
            (Some((be, bin)), _) => {
                let len = b.len.unwrap_or_else(|| {
                    super::validate_conduit::box_length_in(&super::validate_conduit::BoxEl { length_in: None, ..(*be).clone() }, upf)
                });
                (super::validate_conduit::fill_need(&bin.conds, bin.unknown_cable, yoke, &bin.raceways_in, rl), bin.runs, Some(len))
            }
            (None, Some(p)) => {
                // Each conductor the routing brought in, the grounds as one of the largest.
                let mut conds: Vec<(String, bool)> = Vec::new();
                for c in p[key::CONDUCTORS].as_array().into_iter().flatten().take(200) {
                    let (Some(n), Some(sz)) = (c.get(0).and_then(Value::as_u64), c.get(1).and_then(Value::as_str)) else { continue };
                    conds.extend(std::iter::repeat_n((sz.to_string(), false), n.min(200) as usize));
                }
                let vol = |s: &str| rl.box_fill.cu_in.get(s).copied().unwrap_or(0.0);
                if let Some(g) = conds.iter().map(|c| c.0.clone()).max_by(|a, b| vol(a).total_cmp(&vol(b))) {
                    conds.push((g, true));
                }
                (super::validate_conduit::fill_need(&conds, 0, yoke, &[], rl), 0, None)
            }
            (None, None) => continue,
        };
        checked += 1;
        from_pieces += usize::from(piece.is_some());
        let fits = fill.need_cu_in <= b.cu + 1e-9;
        let long = match (fill.pull_len_in, box_len) {
            (Some(l), Some(have)) => have + 1e-6 >= l,
            _ => true,
        };
        if fits && long || over.len() >= MAX_ITEMS {
            continue;
        }
        let kind = p
            .and_then(|p| p[key::KIND].as_str())
            .map(str::to_string)
            .or_else(|| b.of.as_deref().and_then(Handle::parse_hex).and_then(|h| dev_kind.get(&h)).map(|k| (*k).to_string()));
        let fix = box_fix(b.h, &b.size, b.cu, box_len, kind.as_deref().filter(|_| b.of.is_some()), &fill, rl);
        let level = p.map(|p| p[key::LEVEL].clone()).or_else(|| piece.map(|(be, _)| json!(be.level))).unwrap_or(Value::Null);
        over.push(json!({
            key::KIND: "box_fill", "box": b.h.hex(), "device": b.of, key::DEVICE_KIND: kind,
            key::LEVEL: level, key::CIRCUIT: p.map_or(Value::Null, |p| p["circuit"].clone()),
            "size": b.size, "cubic_in": b.cu, "needed_cu_in": r2(fill.need_cu_in),
            key::CONDUCTORS: fill.list, "runs": runs, "counted_from": if piece.is_some() { "pieces" } else { "routing" },
            "pull_length_in": fill.pull_len_in.map(r2), "box_length_in": box_len.map(r2),
            "fix": fix.as_ref().map_or_else(|| "a bigger box, or fewer raceways into it (a junction box beside it)".to_string(), |f| f.to.clone()),
            "corrected": fix.is_some(),
            "source": if fill.pull_len_in.is_some() && !long { rl.box_fill.pull.source.clone() } else { rl.box_fill.source.clone() },
        }));
        fixes.extend(fix);
    }
    // Each one a bigger box holds: built with it, the design box kept beside it.
    let rule = super::provenance::rule("E-BOX-FILL");
    let mut corrected = 0usize;
    for f in &fixes {
        let mut changes = vec![("size", f.from.clone(), f.to.clone()), ("cubic_in", format!("{}", f.cu), format!("{}", f.v))];
        if let Some(l) = f.length_in {
            changes.push(("length_in", f.design_len.map_or_else(String::new, |x| format!("{}", r2(x))), format!("{l}")));
        }
        let mut any = false;
        for (key, design, now) in changes {
            let c = super::provenance::Correction { key: key.into(), design, corrected: now, reason: f.why.clone(), rule: rule.id.clone() };
            any |= super::provenance::correct_element(d, f.h, &c);
        }
        corrected += usize::from(any);
    }
    // The raceway pieces the clash offsets moved (Q6216): each keeps its design height.
    let marked = mark_offsets(d, report);
    if corrected > 0 || marked > 0 {
        super::mepatoms::reindex(d);
    }
    report["box_fill"] = json!({"checked": checked, "from_pieces": from_pieces, "over": over, "corrected": fixes.len(), "rule": rule.basis_for("")});
    report["clash_pieces_corrected"] = json!(marked);
}

/// The conduit pieces in each clash offset's stretch (the routing's `clash_offsets`): their bottom
/// corrected to the offset's, the design height beside it. How many.
fn mark_offsets(d: &mut Drawing, report: &Value) -> usize {
    let Some(list) = report["clash_offsets"].as_array().filter(|l| !l.is_empty()) else { return 0 };
    let upf = d
        .building_spec
        .as_deref()
        .and_then(|t| BuildingSpec::from_json(t).ok())
        .map(|sp| sp.units_per_foot)
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(12.0);
    let tol = 0.5 * upf;
    let pt = |v: &Value| Some(Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?));
    let near = |p: Vec2, a: Vec2, b: Vec2| {
        let ab = b - a;
        let l2 = ab.dot(ab);
        let t = if l2 > 1e-12 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
        (a + ab * t).dist(p) <= tol
    };
    let mut todo: Vec<(Handle, super::provenance::Correction)> = Vec::new();
    for e in d.model.iter().filter(|e| mep_piece(e)) {
        let ps = props::read(&e.common.xdata);
        if ps.get(super::mepatoms::ATOM_KEY).map(Prop::text).as_deref() != Some("conduit")
            || ps.get("design:bottom_ft").is_some()
            || ps.get("design:route").is_some()
        {
            continue;
        }
        let ends: Vec<Vec2> = ["start", "end"]
            .iter()
            .filter_map(|k| {
                let v: Vec<f64> = ps.get(k)?.text().split(',').filter_map(|x| x.trim().parse().ok()).collect();
                Some(Vec2::new(*v.first()?, *v.get(1)?))
            })
            .collect();
        let level = super::bspec::made_level(e).unwrap_or_default();
        let [p, q] = ends.as_slice() else { continue };
        for o in list {
            let path: Vec<Vec2> = o["path"].as_array().into_iter().flatten().filter_map(pt).collect();
            let on = |q: Vec2| path.windows(2).any(|w| near(q, w[0], w[1]));
            if !same_level(o[key::LEVEL].as_str().unwrap_or_default(), &level) || path.len() < 2 || !(on(*p) && on(*q)) {
                continue;
            }
            let txt = |k: &str| o[k].as_str().unwrap_or_default().to_string();
            todo.push((
                e.handle,
                super::provenance::Correction {
                    key: txt("key"),
                    design: txt("design"),
                    corrected: txt("installed"),
                    reason: txt("reason"),
                    rule: txt("rule"),
                },
            ));
            break;
        }
    }
    todo.into_iter().filter(|(h, c)| super::provenance::correct_element(d, *h, c)).count()
}

/// What a routing took out of the spec it went into: the circuits' tags as read (the routed ones
/// and their parts replace them) and their estimated runs. The next routing starts from these.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Replaced {
    tags: Vec<ElementTag>,
    runs: Vec<MepRun>,
}

/// Where the stored spec's [`Replaced`] is kept (among the drawing's embedded files).
const BASE_FILE: &str = "route/base.json";

/// A circuit tag id's level, scope (a sheet, or `room-<room>`) and label, a part's `@…` and a
/// switch loop's `~…` aside: `circuit:Level 1:E-101:LP1-3@P2~sw3` → (`level 1`, `E-101`, `LP1-3`).
fn circuit_key(id: &str) -> Option<(String, String, String)> {
    let rest = id.strip_prefix(super::printcond::CIRCUIT_TAG)?;
    let (head, label) = rest.rsplit_once(':')?;
    let (level, scope) = head.split_once(':')?;
    let label = label.split(['@', '~']).next().unwrap_or_default().trim();
    (!label.is_empty()).then(|| (level.trim().to_ascii_lowercase(), scope.trim().to_string(), label.to_ascii_uppercase()))
}

/// The estimated routes' circuit tags the routing routed under another tag (Q6235: one route a
/// run). A circuit read on two sheets (a plan and its enlargement) has a tag on each, and a
/// typical room's view stamps its circuits as the view's: the routing routes the one circuit
/// (or each real room's own), so a route estimated for another tag of it on that level is the same
/// conduit twice. An estimate in a real room (a room of the spec) stays unless that room's own
/// circuit is routed: another room's circuit of the label is not its.
pub(crate) fn estimates_routed_elsewhere(sp: &BuildingSpec, routed: &Routed) -> BTreeSet<String> {
    let room_part = super::printcond::ROOM_PART;
    let mut done: BTreeSet<(String, String)> = BTreeSet::new();
    let mut done_in_room: BTreeSet<(String, String, String)> = BTreeSet::new();
    for t in routed.tags.iter().filter(|t| !t.id.contains(HOME_PART)) {
        let Some((level, scope, label)) = circuit_key(&t.id) else { continue };
        if let Some(room) = scope.strip_prefix(&room_part[1..]) {
            done_in_room.insert((level.clone(), room.to_ascii_uppercase(), label.clone()));
        }
        done.insert((level, label));
    }
    let real_room = |room: &str| sp.rooms.iter().any(|r| r.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(room.trim())));
    sp.mep
        .runs
        .iter()
        .filter(|r| r.system == super::printcond::CIRCUIT_SYSTEM)
        .filter_map(|r| super::printcond::circuit_of_run(r))
        .filter(|id| {
            let Some((level, scope, label)) = circuit_key(id) else { return false };
            if !done.contains(&(level.clone(), label.clone())) {
                return false;
            }
            match scope.strip_prefix(&room_part[1..]) {
                Some(room) if real_room(room) => done_in_room.contains(&(level, room.to_ascii_uppercase(), label)),
                _ => true,
            }
        })
        .map(str::to_string)
        .take(MAX_RUNS)
        .collect()
}

/// The circuits the routing found no device of in the model (Q6489): their estimated routes go
/// (a raceway that connects nothing is never built or taken off) and each tag says it is not
/// routed, with the question. What went is kept in `replaced`, so a routing after their devices
/// are built routes them.
fn set_aside_unbuilt(sp: &mut BuildingSpec, routed: &Routed, replaced: &mut Replaced) {
    if routed.no_device.is_empty() {
        return;
    }
    let unbuilt = |r: &MepRun| {
        r.system == super::printcond::CIRCUIT_SYSTEM && super::printcond::circuit_of_run(r).is_some_and(|c| routed.no_device.contains(c))
    };
    replaced.runs.extend(sp.mep.runs.iter().filter(|r| unbuilt(r)).take(MAX_RUNS).cloned());
    sp.mep.runs.retain(|r| !unbuilt(r));
    for t in sp.tags.iter_mut().filter(|t| routed.no_device.contains(&t.id) && !t.fields.contains_key(NOT_ROUTED)) {
        if replaced.tags.len() < MAX_CIRCUITS {
            replaced.tags.push(t.clone());
        }
        t.set("route", "not routed", "computed");
        t.set(
            NOT_ROUTED,
            format!("{NO_DEVICE_REASON}: no raceway is built or taken off for it; build its devices (or say it is no circuit) and route again"),
            "computed",
        );
        if !t.issues.iter().any(|i| i == NO_DEVICE_ISSUE) {
            t.issues.push(NO_DEVICE_ISSUE.into());
        }
    }
}

/// How an estimated route left is sized (its `size_source`), so a later routing sizes it again.
const EST_FILL: &str = "rule: an estimated route's conductors' fill at the routing's minimum: ";

/// The spec with its circuits routed: the estimated runs of the circuits routed go, the routed
/// runs and the routed tags come in (the drawn conduit stays as it is). What went: the tags and
/// estimated runs as read (a routing's own earlier output is not among them).
pub(crate) fn apply(sp: &mut BuildingSpec, routed: &Routed) -> Replaced {
    let mut replaced = Replaced::default();
    set_aside_unbuilt(sp, routed, &mut replaced);
    if routed.runs.is_empty() {
        return replaced;
    }
    let mut routed_tags: BTreeSet<&str> = routed.tags.iter().map(|t| t.id.as_str()).collect();
    // A split circuit's own tag gives way to its parts'.
    routed_tags.extend(routed.tags.iter().filter_map(|t| t.fields.get(key::SPLIT_OF).map(|f| f.value.as_str())));
    // A feeder's circuit tag keeps no estimated branch route: the feeder's routing carries it; nor
    // does another tag of a circuit routed (Q6235).
    let elsewhere = estimates_routed_elsewhere(sp, routed);
    let gone = |r: &MepRun| {
        let c = super::printcond::circuit_of_run(r);
        r.system == BRANCH_SYSTEM
            || r.system == lv::LV_SYSTEM
            || fa::is_system(&r.system)
            || (r.system == super::printcond::CIRCUIT_SYSTEM
                && c.is_some_and(|c| routed_tags.contains(c) || routed.feeders.contains(c) || elsewhere.contains(c) || routed.site.contains(c)))
            // The site runs an earlier routing proposed: this routing proposes its own (Q6677).
            || site::is_proposal(r)
    };
    let room = MAX_RUNS.saturating_sub(replaced.runs.len());
    replaced.runs.extend(
        sp.mep
            .runs
            .iter()
            .filter(|r| r.system != BRANCH_SYSTEM && r.system != lv::LV_SYSTEM && !fa::is_system(&r.system) && !site::is_proposal(r) && gone(r))
            .take(room)
            .cloned(),
    );
    sp.mep.runs.retain(|r| !gone(r));
    // A keynote's under-slab conduit a floor box's circuit took on (its pieces carry the circuit
    // now): its empty copy and its stub-ups go, kept for the next routing.
    if !routed.keynote_taken.is_empty() {
        let taken = |r: &MepRun| {
            routed.keynote_taken.contains(&r.id)
                || r.id.rsplit_once(":up").is_some_and(|(base, n)| n.chars().all(|c| c.is_ascii_digit()) && routed.keynote_taken.contains(base))
        };
        let room = MAX_RUNS.saturating_sub(replaced.runs.len());
        replaced.runs.extend(sp.mep.runs.iter().filter(|r| taken(r)).take(room).cloned());
        sp.mep.runs.retain(|r| !taken(r));
    }
    // An estimated route left (its circuit not routed) is the raceway its conductors fill, at
    // the routing's minimum, not the reader's default size (Q6235).
    if let Some((min_in, min_src)) = &routed.minimum {
        let rl = rules();
        let of: HashMap<&str, (&str, &str)> = sp
            .tags
            .iter()
            .map(|t| {
                let f = |k: &str| t.fields.get(k).map(|f| f.value.as_str());
                (t.id.as_str(), (f(key::CONDUCTORS).unwrap_or(super::printcond::DEFAULT_CONDUCTORS), f("conduit").unwrap_or_default()))
            })
            .collect();
        for r in sp
            .mep
            .runs
            .iter_mut()
            .filter(|r| r.system == super::printcond::CIRCUIT_SYSTEM && (r.size_source == "default" || r.size_source.starts_with(EST_FILL)))
        {
            let (mk, named) =
                super::printcond::circuit_of_run(r).and_then(|c| of.get(c)).copied().unwrap_or((super::printcond::DEFAULT_CONDUCTORS, ""));
            let method = super::mepatoms::rules().raceway_named(named).map_or_else(|| rl.methods.raceway.clone(), |(k, _)| k.to_string());
            if let Some((t, area, allowed)) = fill_size(&super::mepatoms::conductor_parts(mk), &method, *min_in, rl) {
                r.size_in[0] = t;
                r.size_source = format!(
                    "{EST_FILL}{mk}: {} sq in of conductors in {} sq in allowed ({}); not under the minimum: {min_src}",
                    r3(area),
                    r3(allowed),
                    rl.fill.source
                );
            }
        }
    }
    // An earlier routing's pathway and fire alarm circuit tags give way to this one's.
    sp.tags.retain(|t| t.kind != lv::TAG_KIND && t.kind != fa::TAG_KIND);
    // A routed path is the router's, by trade practice: the drawings show its circuit's devices
    // and a homerun arrow, not the path (Q6216: inferred, with its basis).
    let inferred_circuits: HashMap<&str, &str> =
        routed.tags.iter().filter_map(|t| Some((t.id.as_str(), t.fields.get(INFERRED_CIRCUIT).map(|f| f.value.as_str())?))).collect();
    sp.mep.runs.extend(routed.runs.iter().cloned().map(|mut r| {
        if let Some(basis) = super::printcond::circuit_of_run(&r).and_then(|c| inferred_circuits.get(c)) {
            super::provenance::set_run(&mut r, cadaddy_walk3d::Made::Inferred, *basis);
        } else if r.made.is_drawn() {
            let (made, basis) = super::provenance::of_run(&r);
            super::provenance::set_run(&mut r, made, basis);
        }
        r
    }));
    let routing_made = |t: &ElementTag| t.id.contains(HOME_PART) || t.fields.contains_key(key::SPLIT_OF) || t.fields.contains_key(gap::RESOLVED);
    let room = MAX_CIRCUITS.saturating_sub(replaced.tags.len());
    replaced.tags.extend(sp.tags.iter().filter(|t| routed_tags.contains(t.id.as_str()) && !routing_made(t)).take(room).cloned());
    // Each circuit's routed tag (or its parts) where its tag was read, so the spec keeps its order
    // (the order a later routing reads the circuits in); the homerun tags after them.
    let mut by_read: HashMap<&str, Vec<&ElementTag>> = HashMap::new();
    for t in routed.tags.iter().filter(|t| !t.id.contains(HOME_PART)) {
        let of = t.fields.get(key::SPLIT_OF).map_or(t.id.as_str(), |f| f.value.as_str());
        by_read.entry(of).or_default().push(t);
    }
    let mut placed: BTreeSet<String> = BTreeSet::new();
    let mut tags = Vec::with_capacity(sp.tags.len() + routed.tags.len());
    for t in sp.tags.drain(..) {
        if t.id.contains(HOME_PART) {
            continue;
        }
        if !routed_tags.contains(t.id.as_str()) {
            tags.push(t);
            continue;
        }
        if let Some(rs) = by_read.get(t.id.as_str())
            && placed.insert(t.id.clone())
        {
            tags.extend(rs.iter().map(|r| (*r).clone()));
        }
    }
    tags.extend(
        routed
            .tags
            .iter()
            .filter(|t| t.id.contains(HOME_PART) || !placed.contains(t.fields.get(key::SPLIT_OF).map_or(t.id.as_str(), |f| f.value.as_str())))
            .cloned(),
    );
    sp.tags = tags;
    if routed.runs.iter().any(|r| r.system == lv::LV_SYSTEM) && !sp.mep.systems.iter().any(|s| s.name == lv::LV_SYSTEM) {
        sp.mep.systems.push(MepSystem {
            name: lv::LV_SYSTEM.into(),
            layer: lv::LV_SYSTEM.into(),
            kind: MepKind::Conduit,
            size_in: [0.75, 0.0],
            bottom_ft: 9.0,
            show: true,
            duct_type: None,
            color_index: 0,
        });
    }
    // The fire alarm circuits' cable (Q6503).
    for name in [fa::NAC_SYSTEM, fa::SLC_SYSTEM] {
        if routed.runs.iter().any(|r| r.system == name) && !sp.mep.systems.iter().any(|s| s.name == name) {
            sp.mep.systems.push(MepSystem {
                name: name.into(),
                layer: name.into(),
                kind: MepKind::Cable,
                size_in: [fa::rules().cables.body_in, 0.0],
                bottom_ft: 9.0,
                show: true,
                duct_type: None,
                color_index: 1,
            });
        }
    }
    if !sp.mep.systems.iter().any(|s| s.name == BRANCH_SYSTEM) {
        sp.mep.systems.push(MepSystem {
            name: BRANCH_SYSTEM.into(),
            layer: BRANCH_SYSTEM.into(),
            kind: MepKind::Conduit,
            size_in: [0.75, 0.0],
            bottom_ft: 9.0,
            show: true,
            duct_type: None,
            color_index: 0,
        });
    }
    replaced
}

/// The spec as read, before the routing stored in it (a reroute stores its routed spec): each
/// routed circuit's tag as read again in its place (its parts and homerun tags gone), the routed
/// runs gone and the estimated ones back. A spec no routing went into is as it is.
pub(crate) fn unrouted(d: &Drawing, sp: &BuildingSpec) -> BuildingSpec {
    let mut out = sp.clone();
    // The low-voltage pathways and the fire alarm circuits are the routing's own (none read).
    out.mep.runs.retain(|r| r.system != lv::LV_SYSTEM && !fa::is_system(&r.system) && !site::is_proposal(r));
    out.tags.retain(|t| t.kind != lv::TAG_KIND && t.kind != fa::TAG_KIND);
    // A routing went in: its routed runs, or circuits it set aside for want of a device (Q6489).
    if !sp.mep.runs.iter().any(|r| r.system == BRANCH_SYSTEM) && !sp.tags.iter().any(|t| t.fields.contains_key(NOT_ROUTED)) {
        return out;
    }
    let Some(base) = d.embedded.get(BASE_FILE).and_then(|b| serde_json::from_slice::<Replaced>(b).ok()) else { return out };
    let by_id: HashMap<&str, &ElementTag> = base.tags.iter().take(MAX_CIRCUITS).map(|t| (t.id.as_str(), t)).collect();
    let mut placed: BTreeSet<&str> = BTreeSet::new();
    let mut tags = Vec::with_capacity(out.tags.len());
    for t in out.tags.drain(..) {
        if t.id.contains(HOME_PART) {
            continue;
        }
        // A part stands for the circuit it was split from; a routed circuit for itself as read.
        let of = t.fields.get(key::SPLIT_OF).map_or(t.id.as_str(), |f| f.value.as_str());
        match by_id.get(of) {
            Some(orig) => {
                if placed.insert(orig.id.as_str()) {
                    tags.push((*orig).clone());
                }
            }
            // A label's circuit the routing resolved is made again from the plans' labels.
            None if t.fields.contains_key(key::SPLIT_OF) || t.fields.contains_key(gap::RESOLVED) => {}
            None => tags.push(t),
        }
    }
    tags.extend(base.tags.iter().take(MAX_CIRCUITS).filter(|t| !placed.contains(t.id.as_str())).cloned());
    out.tags = tags;
    out.mep.runs.retain(|r| r.system != BRANCH_SYSTEM);
    // An estimated run already back in the spec (read again since) is not doubled.
    let key = |r: &MepRun| serde_json::to_string(r).unwrap_or_default();
    // Nor a keynote's under-slab run a floor box's circuit took on (read again since).
    let mut have: BTreeSet<String> =
        out.mep.runs.iter().filter(|r| r.system == super::printcond::CIRCUIT_SYSTEM || r.system == super::ugplan::E_UG).map(key).collect();
    for r in base.runs.into_iter().take(MAX_RUNS).filter(|r| !site::is_proposal(r)) {
        if have.insert(key(&r)) {
            out.mep.runs.push(r);
        }
    }
    out
}

/// Keep what the routing stored in the spec replaced, for the next routing.
fn store_base(d: &mut Drawing, replaced: &Replaced) {
    if let Ok(b) = serde_json::to_vec(replaced) {
        d.embedded.insert(BASE_FILE.into(), std::sync::Arc::new(b));
    }
}

/// The switch that keeps `model.build` from routing (`model.build {route: false}`).
const OFF_FILE: &str = "route/off";

pub(crate) fn enabled(d: &Drawing) -> bool {
    !d.embedded.contains_key(OFF_FILE)
}

pub(crate) fn set_enabled(d: &mut Drawing, on: bool) {
    if on {
        d.embedded.remove(OFF_FILE);
    } else {
        d.embedded.insert(OFF_FILE.into(), std::sync::Arc::new(b"off".to_vec()));
    }
}

/// Store the routing's report among the drawing's embedded files.
pub(crate) fn store_report(d: &mut Drawing, report: &Value) {
    if let Ok(b) = serde_json::to_vec(report) {
        d.embedded.insert(REPORT_FILE.into(), std::sync::Arc::new(b));
    }
}

pub(crate) fn stored_report(d: &Drawing) -> Option<Value> {
    d.embedded.get(REPORT_FILE).and_then(|b| serde_json::from_slice(b).ok())
}

/// Where the route report keeps each circuit's wiring order (Q6551).
pub(crate) const WIRING_KEY: &str = "wiring";
const WIRING_BASIS: &str =
    "the routed circuit as built: its homerun lands in the box named `home`, each joint runs from its line side (first) to its load side";
/// Most devices one walk up a circuit's wiring passes (a hostile report's cycle ends there).
const MAX_WIRING_DEPTH: usize = 10_000;

/// The routed circuits' wiring order the last routing stored (Q6551): each device's line side,
/// the device its circuit's conductors reach it from, and the boxes where homeruns land. What
/// is upstream of a device is read from this, never from how far it is from its panel.
#[derive(Clone, Debug, Default)]
pub(crate) struct Wiring {
    /// Each routed device's line-side device on its circuit.
    line_side: HashMap<Handle, Handle>,
    /// The boxes the homeruns land in (fed from the panel).
    home: BTreeSet<Handle>,
    /// Every device a stored circuit routed.
    routed: BTreeSet<Handle>,
}

impl Wiring {
    /// The wiring order out of a route report (none stored: empty).
    pub(crate) fn of_report(report: &Value) -> Wiring {
        let mut w = Wiring::default();
        let rows = report.get(WIRING_KEY).and_then(|v| v.get("circuits")).and_then(Value::as_array);
        let hex = |v: &Value| v.as_str().and_then(Handle::parse_hex);
        for row in rows.into_iter().flatten().take(MAX_CIRCUITS) {
            if let Some(h) = row.get("home").and_then(hex) {
                w.home.insert(h);
            }
            for d in row.get("devices").and_then(Value::as_array).into_iter().flatten().take(MAX_DEVICES) {
                if let Some(h) = hex(d) {
                    w.routed.insert(h);
                }
            }
            for j in row.get("joints").and_then(Value::as_array).into_iter().flatten().take(MAX_DEVICES) {
                let (Some(a), Some(b)) = (j.get(0).and_then(hex), j.get(1).and_then(hex)) else { continue };
                if a != b {
                    w.line_side.entry(b).or_insert(a);
                }
            }
        }
        w
    }

    /// The wiring order the drawing's last routing stored.
    pub(crate) fn stored(d: &Drawing) -> Wiring {
        stored_report(d).map(|r| Wiring::of_report(&r)).unwrap_or_default()
    }

    /// The devices upstream of `h` on its circuit, the nearest first, up to the box its homerun
    /// lands in; `None` when its place in a fed circuit isn't known (not routed, no homerun, a
    /// broken chain).
    pub(crate) fn upstream(&self, h: Handle) -> Option<Vec<Handle>> {
        if !self.routed.contains(&h) {
            return None;
        }
        let mut out = Vec::new();
        let mut seen = BTreeSet::from([h]);
        let mut at = h;
        for _ in 0..MAX_WIRING_DEPTH {
            if self.home.contains(&at) {
                return Some(out);
            }
            let up = *self.line_side.get(&at)?;
            if !seen.insert(up) {
                return None;
            }
            out.push(up);
            at = up;
        }
        None
    }
}

/// Store each leg's cable path (where a cable runs other than the raceway) among the drawing's
/// embedded files; none: the file goes.
pub(crate) fn store_cable(d: &mut Drawing, routed: &Routed) {
    if routed.cable.is_empty() {
        d.embedded.remove(CABLE_FILE);
        return;
    }
    if let Ok(b) = serde_json::to_vec(&routed.cable) {
        d.embedded.insert(CABLE_FILE.into(), std::sync::Arc::new(b));
    }
}

/// The legs' cable paths the last routing stored, by run id.
pub(crate) fn cable_paths(d: &Drawing) -> HashMap<String, MepRun> {
    d.embedded
        .get(CABLE_FILE)
        .and_then(|b| serde_json::from_slice::<Vec<MepRun>>(b).ok())
        .unwrap_or_default()
        .into_iter()
        .take(MAX_RUNS)
        .filter(|r| !r.id.is_empty())
        .map(|r| (r.id.clone(), r))
        .collect()
}

/// Route the circuits again over the model as it stands now (after the job placed its gear and
/// feeders, the levels stacked): the routed runs into the stored spec (each level's own plan),
/// the pieces cut again where the model's are (the stacking move kept on them), the report stored.
///
/// A step of a build (the job's, after its gear and feeders): a model built with routing switched
/// off (`model.build {route: false}`) stays unrouted.
pub(crate) fn reroute(s: &mut Session) -> Result<Value> {
    reroute_feeders(s, false, Ask::BuildStep)
}

/// Who asked for the routing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ask {
    /// A step of a build: the drawing's routing switch (`model.build {route}`) decides.
    BuildStep,
    /// The `conduit.reroute` command itself (a person, an agent, a script): routes even when a
    /// build switched routing off, and turns it on again (Q6657: a build's `route: false` is that
    /// build's, never a silent "nothing routed" for a later routing asked for by name).
    Command,
}

/// [`reroute`]; `all_feeders`: every feeder with placed gear routed (on demand), not only those
/// whose gear moved since their route was made.
pub(crate) fn reroute_feeders(s: &mut Session, all_feeders: bool, ask: Ask) -> Result<Value> {
    const C: &str = "conduit.reroute";
    let (mut sp, stored) = super::bspec::current(s, C)?;
    if !stored {
        // A state, not a parameter error (the menu starts it with none).
        return Ok(json!({"routed": false, "note": "the drawing has no building spec: model.build first"}));
    }
    // Asked for by name with routing switched off by a build: routing goes on again, and the
    // reply says so.
    let switched_on = ask == Ask::Command && !enabled(s.doc()?);
    if switched_on {
        set_enabled(s.doc_mut()?, true);
        s.echo("routing was switched off by a model.build {route: false}: conduit.reroute turns it on again and routes");
    }
    // The feeders follow their gear as it stands now (Q6523): a route that no longer ends at its
    // gear is routed again; its pieces are cut again below with the rest.
    let feeders = super::feederfollow::follow(&mut sp, if all_feeders { super::feederfollow::Mode::All } else { super::feederfollow::Mode::Placed });
    if !enabled(s.doc()?) {
        if feeders.changed() {
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            s.touch();
        }
        return Ok(
            json!({"routed": false, "note": "routing switched off (model.build {route: true} turns it on); the feeders' routes are in the spec for model.build", "feeders": feeders.json()}),
        );
    }
    if let Some(line) = feeders.line() {
        s.echo(line);
    }
    // A model built before the job kept its documents' wire-length tables (Q6545): the job's
    // pages read for them now, once, and kept in the spec (they size the conductors below).
    if sp.mep.wire_length_read.is_empty()
        && let Some(n) = super::wiretable::keep_from_job(s, &mut sp)
    {
        s.echo(format!("wire-length tables read off the job's pages: {n} ({})", sp.mep.wire_length_read));
    }
    let t0 = web_time::Instant::now();
    // The fire alarm system's panel and power supplies as the gear stands now (Q6503): the
    // documents' placed since the build, those the rule placed placed again.
    let fa_equipment = fa::place_equipment(s.doc_mut()?, &mut sp);
    // Each piece of equipment that carries its circuit: its connection (Q6624), as the
    // equipment and its circuit stand now.
    let equipment_connections = super::equipdisc::place(s.doc_mut()?, &sp);
    // From the circuits as read, not from the last routing's parts and sizes.
    let mut sp = unrouted(s.doc()?, &sp);
    let routed = route(s.doc()?, &sp);
    let replaced = apply(&mut sp, &routed);
    let d = s.doc_mut()?;
    let cut = cut_pieces(d, &sp, &routed.report, &[]);
    store_cable(d, &routed);
    store_base(d, &replaced);
    d.building_spec = Some(sp.to_json()).into();
    s.touch();
    let mut out = json!({
        "routed": true, "removed": cut.removed, "atoms": cut.atoms["atoms"], "seconds": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        "boxes": {"made": cut.atoms["boxesMade"], "by_reason": cut.atoms["boxesByReason"], "no_box": cut.atoms["noBox"], "gang_boxes": cut.atoms["gangBoxes"],
            "ganged_devices": cut.atoms["gangedDevices"], "ends_at_equipment": cut.atoms["endsAtEquipment"], "open_ends": cut.atoms["openEnds"]},
        // What the boxes did to clear each other, and the rated-wall remedy used (Q6488).
        "box_clearance": cut.atoms["boxClearance"],
        // The raceways' supports beyond straps, and what each trapeze's rods hang from (Q6747).
        "supports": cut.atoms["supports"],
        "feeders": feeders.json(),
        "equipment_connections": equipment_connections,
        // The raceway by where it runs and each equipment's whip (Q6748).
        "raceway_by_place": cut.atoms["racewayByPlace"],
        "circuits": routed.report["routed_circuits"], "homeruns": routed.report["homeruns"], "routed_ft": routed.report["routed_ft"],
        "clashes": routed.report["clashes"].as_array().map_or(0, Vec::len), "unrouted": routed.report["unrouted"].as_array().map_or(0, Vec::len),
        "fire_alarm": {"equipment": fa_equipment, "circuits": routed.report["fire_alarm"]["circuits"], "routed_devices": routed.report["fire_alarm"]["routed_devices"],
            "unrouted": routed.report["fire_alarm"]["unrouted"], "ft_by_system": routed.report["fire_alarm"]["ft_by_system"]},
    });
    // The legs erased by hand the cut left out (Q6926).
    if !cut.left_out.is_null() {
        out["erased_legs_left_out"] = cut.left_out;
    }
    Ok(out)
}

/// What cutting the pieces again did: the pieces removed, the atom build's report.
pub(crate) struct Cut {
    pub removed: usize,
    pub atoms: Value,
    /// The legs erased by hand the cut left out (Q6926): `{sticks, pieces, rule}`, none: null.
    pub left_out: Value,
}

/// The electrical pieces cut again from the spec's runs as they stand (each level's stacking move
/// kept on them): the pieces there are now go, their systems' runs (and the feeders' routed runs,
/// and the buried work once the model has pieces) are cut again, the breakers built again, the
/// box fill checked; `report` (the routing's) is stored with the box fill's findings. A run's
/// pieces come out where its spec points are: a run whose points didn't change is cut as it was,
/// less the legs whose sticks were erased by hand (Q6926: only its current sticks are laid
/// again); a piece made by hand stays as it stands. The runs `laid` (laid again by name) are cut
/// whole.
pub(crate) fn cut_pieces(d: &mut Drawing, sp: &BuildingSpec, report: &Value, laid: &[String]) -> Cut {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // The legs erased by hand, as the model's sticks stand before they go.
    let erased = super::mepatoms::erasedlegs::current(d, laid, upf);
    // Each level's stacking move (a level's built objects all moved by the same).
    let mut offsets: BTreeMap<String, Vec2> = BTreeMap::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).is_some()) {
        if let Some(l) = super::bspec::made_level(e) {
            offsets.entry(l.to_ascii_lowercase()).or_insert_with(|| super::bspec::stacked_by(e));
        }
    }
    let off_of = |level: &str| offsets.get(&level.to_ascii_lowercase()).copied().unwrap_or(Vec2::new(0.0, 0.0));
    // The pieces there are now, and their systems: only those are cut again (runs the job built
    // as whole runs stay whole).
    let mut systems: BTreeSet<String> =
        BTreeSet::from([BRANCH_SYSTEM.to_string(), lv::LV_SYSTEM.to_string(), fa::NAC_SYSTEM.to_string(), fa::SLC_SYSTEM.to_string()]);
    // A feeder's pieces don't make their system's other runs pieces: feeder runs are cut on
    // their own. The buried work (the underground plan's runs) is cut with the rest once the
    // model has pieces: a takeoff counts it like any raceway.
    let feeder_bases: BTreeSet<String> = sp.mep.runs.iter().filter(|r| super::ugplan::is_feeder_run(r)).map(super::mep::run_base).collect();
    let of_feeder =
        |e: &Entity| super::bimlook::made_tag(e, key::MEPID).and_then(|id| id.split_once('#')).is_some_and(|(base, _)| feeder_bases.contains(base));
    let old: Vec<Handle> = d
        .model
        .iter()
        .filter(|e| mep_piece(e))
        .inspect(|e| {
            if let Some(sy) = super::bimlook::made_tag(e, key::SYSTEM)
                && !of_feeder(e)
            {
                systems.insert(sy.to_string());
            }
        })
        // A piece made by hand (a copy, `element.add`) is the person's: it stays as it stands
        // (Q6722, Q6926), and the cut lays nothing again where it is.
        .filter(|e| !super::overrides::hand_made(e))
        .map(|e| e.handle)
        .collect();
    if !old.is_empty() {
        systems.insert(super::ugplan::E_UG.to_string());
    }
    // The feeders' routed runs are cut into their pieces too (a job routes them after the build,
    // as whole runs), and the buried work: those whole runs go.
    let feeder_whole = feeder_whole_runs(d, sp, systems.contains(super::ugplan::E_UG));
    let mut shifted = sp.clone();
    shifted.mep.runs.retain(|r| systems.contains(&r.system) || super::ugplan::is_feeder_run(r));
    // A feeder's entry stubs are cut again only where they were pieces already; a routed feeder
    // is kept for its conductors.
    let routed_feeders: BTreeSet<usize> = shifted
        .mep
        .runs
        .iter()
        .filter(|r| super::ugplan::is_feeder_run(r))
        .filter_map(|r| super::mepatoms::build::feeder_of_run(&shifted, r))
        .collect();
    let mut fi = 0usize;
    shifted.mep.feeders.retain(|f| {
        let keep = systems.contains(&f.tag) || routed_feeders.contains(&fi);
        fi += 1;
        keep
    });
    // Each run's name as the spec stores it (before its level's move): its pieces carry it.
    let names: Vec<String> = shifted.mep.runs.iter().map(super::mep::run_base).collect();
    for r in &mut shifted.mep.runs {
        let o = off_of(&r.level);
        r.points.iter_mut().for_each(|p| *p = [p[0] + o.x, p[1] + o.y]);
    }
    for e in &mut shifted.mep.equipment {
        let o = off_of(&e.level);
        e.min = [e.min[0] + o.x, e.min[1] + o.y];
        e.max = [e.max[0] + o.x, e.max[1] + o.y];
    }
    for h in old.iter().chain(&feeder_whole) {
        d.remove_entity(*h);
    }
    // The routing's report first: the takeoff sizes each box by the conductors entering it.
    store_report(d, report);
    let before: BTreeSet<Handle> = d.model.handles().into_iter().collect();
    let atoms = super::mepatoms::build::build_named(d, &shifted, &names);
    let mut made: Vec<Handle> = d.model.handles().into_iter().filter(|h| !before.contains(h)).collect();
    for &h in &made {
        let level = d.model.get(h).and_then(|e| super::bspec::made_level(e)).unwrap_or_default();
        let o = off_of(&level);
        if o.len() > 1e-9 {
            let _ = d.modify_entity(h, |e| e.common.xdata = super::bspec::with_stacked(&e.common.xdata, o).into());
        }
    }
    // A leg erased by hand is not laid again from the stored path (Q6926).
    let left = super::mepatoms::erasedlegs::leave_out(d, &erased, &made, upf);
    let left_out = if left.sticks > 0 {
        made.retain(|h| !left.handles.contains(h));
        json!({"sticks": left.sticks, "pieces": left.pieces, "rule": super::mepatoms::erasedlegs::RULE})
    } else {
        Value::Null
    };
    // The firestops at the crossings of the pieces cut again, none left on the pieces that went
    // (Q6781).
    let gone: Vec<Handle> = old.iter().chain(&feeder_whole).copied().collect();
    super::tradeatoms::firestops_follow_changed(d, &gone, &made, super::tradeatoms::FirestopLook::Whole);
    // The breakers again: the runs they feed were cut again (Q6166).
    super::breakers::build(d, sp);
    let mut report = report.clone();
    check_box_fill(d, &mut report);
    store_report(d, &report);
    Cut { removed: old.len(), atoms, left_out }
}

/// Whether a model element is in the way of a branch route.
fn is_obstacle(el: &super::bimwork::El) -> bool {
    match el.trade {
        // The trades' pieces (studs, sheets, pours, batts) are their hosts' layout, not more
        // obstacles; the framing over a level comes from its layout below.
        _ if el.category.starts_with("piece:") => false,
        "architecture" => false,
        // Drawn conduit and the feeders' raceway (pieces of runs this routing doesn't move).
        "electrical" => {
            matches!(el.category.as_str(), "equipment")
                || (el.category == "conduit"
                    && (el.run.is_empty() || el.system == super::gearbuild::FEEDER_SYSTEM || el.system == super::ugplan::E_UG))
        }
        _ => !matches!(el.category.as_str(), "room" | "device" | "space" | "zone"),
    }
}

/// The whole-run objects (not pieces) of the spec's feeder runs (on the feeder system, or a run's
/// own: its id begins with the run's) and, `buried`, of the buried work's raceway.
fn feeder_whole_runs(d: &Drawing, sp: &BuildingSpec, buried: bool) -> Vec<Handle> {
    let bases: BTreeSet<String> = sp.mep.runs.iter().filter(|r| super::ugplan::is_feeder_run(r)).map(super::mep::run_base).collect();
    if bases.is_empty() && !buried {
        return Vec::new();
    }
    d.model
        .iter()
        .filter(|e| !super::mepatoms::is_atom(e))
        .filter(|e| {
            let Some(sy) = super::bimlook::made_tag(e, key::SYSTEM) else { return false };
            sy == super::gearbuild::FEEDER_SYSTEM
                || (buried && sy == super::ugplan::E_UG && super::bimlook::made_tag(e, key::KIND) == Some("conduit"))
                || super::bimlook::made_tag(e, key::MEPID).and_then(|id| id.rsplit_once('/')).is_some_and(|(base, _)| bases.contains(base))
        })
        .map(|e| e.handle)
        .collect()
}

fn run_reroute(s: &mut Session, p: &Value) -> Result<Value> {
    let all = match p.get("feeders") {
        None | Some(Value::Null) => false,
        Some(Value::String(v)) if v == "all" => true,
        Some(Value::String(v)) if v == "moved" => false,
        Some(_) => return Err(super::bad("conduit.reroute", "`feeders` is \"moved\" (the default) or \"all\"")),
    };
    let was_off = !enabled(s.doc()?);
    let mut r = reroute_feeders(s, all, Ask::Command)?;
    if was_off
        && enabled(s.doc()?)
        && let Some(o) = r.as_object_mut()
    {
        o.insert("routing_switched_on".into(), json!(true));
    }
    Ok(r)
}

/// After `moved` devices were set in their walls again (a merge removed the walls they were in):
/// their boxes, rings and the raceways' drops are pieces built where the devices stood, so the
/// circuits are routed again and the pieces cut again where the devices are now. The same when
/// buried work was built as whole runs since the last cut (the underground plan's): it is cut
/// into its pieces with the rest. Nothing to do when neither, or the model has no pieces yet
/// (the build makes them where the devices are).
pub(crate) fn follow_reseated(s: &mut Session, moved: usize) -> Option<Result<Value>> {
    let d = s.doc().ok()?;
    let whole_buried = || {
        d.model.iter().any(|e| {
            !super::mepatoms::is_atom(e)
                && super::bimlook::made_tag(e, key::SYSTEM) == Some(super::ugplan::E_UG)
                && super::bimlook::made_tag(e, key::KIND) == Some("conduit")
        })
    };
    let has_atoms = d.model.iter().any(|e| mep_piece(e));
    (has_atoms && (moved > 0 || whole_buried())).then(|| reroute(s))
}

// ─── Commands ────────────────────────────────────────────────────────────────

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("conduit.route", "Conduit Routing Report", run_report)
            .menu(&["Draw", "BIM", "Conduit Routing Report"])
            .params("{section?: \"clashes\"|\"conflicts\"|\"penetrations\"|\"bored_holes\"|\"box_fill\"|\"fill\"|\"derated\"|\"conductors_upsized\"|\"unrouted\"|\"methods\"|\"lv_pathways\"|\"fire_alarm\", max?: n (items listed, default 200)} → the last model.build's routing: {circuits, routed_circuits, runs, homeruns, routed_ft, estimated_ft_before, ft_by_method_size, methods, wire_size_table, clashes, clashes_by_pair_level, conflicts, entry_unknown, penetrations, framing (the joists and trusses over each level: holes bored, passes, holes too close, the hole rules), bored_holes, box_fill, terminals (the devices whose circuit conductors are larger than their terminals take, each spliced to a pigtail in its box: {devices_pigtailed, by_landing_size, max_size, source}), conductors_upsized, fill, derated, unrouted, lv_pathways (each low-voltage outlet's pathway: {outlets, built, by_others, ft, by_method_size, ends, levels, unit_types, typical_rooms, common_areas, fittings, brackets, sleeves, penetrations, firestop, jhooks, raceway_scope, unrouted, conflicts, documents, outlet_list: [{outlet, level, room, area, method, size_in, to, ends, ft, bracket, each with its source}]}), fire_alarm (each fire alarm circuit routed: {devices, notification, initiating, control_panel, power_supplies, circuits, nacs, slcs, routed_devices, unrouted, ft_by_system, by_source, upsized, penetrations, documents, circuit_list: [{circuit, system, role, source, level, devices, legs, ft, amps, drop_v, cable, class, order, upsized}]})}")
            .noundo(),
        CommandSpec::new("conduit.reroute", "Reroute Conduit", run_reroute)
            .menu(&["Draw", "BIM", "Reroute Conduit"])
            .params("{feeders?: \"moved\"|\"all\" (default moved: the feeders whose gear moved, went to another floor or was placed since their route was made are routed again; all: every feeder with placed gear, routed on demand). Asked for by name it routes even when a model.build {route: false} switched routing off, and turns routing on again (Q6657). Devices and equipment placed or moved by hand (a move, copy or add override, override.list) are never moved, erased or replaced: the raceway is laid to them where they stand, and the fire alarm rule places no power supply on a storey where one placed by hand stands (Q6722)} → {routed, routing_switched_on? (true: routing had been switched off by a build and is on again), removed, atoms, seconds, feeders: {rerouted, kept, dropped, off_gear_before, off_gear_after, unrouted_before, unrouted_after, off_feed_before, off_feed_after (Q6664: routes whose chains differ from the panels' recorded feeds), disagree, rerouted_list: [{feeder, why}], dropped_list, disagree_list (routes kept as given that the feed data disagrees with; feeders not laid beside them)}, boxes: {made, by_reason, no_box, gang_boxes, ganged_devices, ends_at_equipment, open_ends}, box_clearance: {movedOffOverlap, movedOffBackToBack, devicesMoved, puttyPads, ratedWallRemedy: separate|putty pads, ratedWallRemedySource, devicesPutBack, handPlaced, handPlacedReview, handPlacedList: [{device, why}] (Q6722: devices placed or moved by hand are never moved: the clearance, jamb or gang-height conflicts they stand in are listed as reviews), ...}, equipment_connections: {loads, connected, drawn_disconnects, built, built_by_kind, removed, connection_boxes, took_circuit, built_list} (Q6624: each piece of equipment that carries its circuit, its connection), raceway_by_place: {outdoorSticks, outdoorFt, outdoorFtByRaceway, outdoorRaceway, whips, whipsByRaceway, whipFt, whipRaceways, whipLengthFt, whipMaxFt, joints} (Q6748: outdoors above grade the spec's outdoor raceway, else rigid steel; each piece of equipment's final connection a flexible whip, liquidtight outdoors), circuits, homeruns, routed_ft, clashes, unrouted}: the circuits routed again over the model as it stands (gear and feeders placed since the build; each feeder routed again from its source to its gear where it moved), the pieces cut again, the report and the spec's routed runs stored"),
        CommandSpec::new("conduit.takeoff", "Conduit Takeoff", run_takeoff)
            .menu(&["Draw", "BIM", "Conduit Takeoff"])
            .params("{group_by?: [\"level\",\"area\",\"circuit\"] (any of them; default level), file?: path (.csv; the table, each line with its elements' handles), force?: bool (replace an existing file), cost_db?: path (.csv: item, size?, unit, material_unit, labor_unit — labor_unit in DOLLARS per unit), labor_rate?: $/hour (turns labor dollars into hours; default the cost DB's manpower rate, else the estimate's rate), price?: bool (default true), scenario?: a value engineering scenario id (ve.scenario: its pieces in place of the design's it replaces)} → {lines: [{level?, area?, circuit?, kind, item, size, type, qty, unit, material, labor_dollars, labor_hours, labor_basis, via, handles, elements}], totals: {material, labor_dollars, labor_hours, cost}, firestop, unpriced, file}")
            .noundo(),
    ]
    .into_iter()
    .chain(one::specs())
    .collect()
}

fn run_report(s: &mut Session, p: &Value) -> Result<Value> {
    let d = s.doc()?;
    let Some(mut r) = stored_report(d) else {
        return Ok(json!({"routed": false, "note": "no routing stored: model.build routes the circuits when the spec has them"}));
    };
    let max = p.get("max").and_then(Value::as_u64).map_or(200, |v| v.min(20_000) as usize);
    let lists = ["clashes", "conflicts", "penetrations", "bored_holes", "conductors_upsized", "fill", "derated", "unrouted"];
    // The low-voltage pathways' lists (Q6203), cut to `max`.
    let lv_lists = ["outlet_list", "typical_rooms", "common_areas", "sleeves", "penetrations", "unrouted", "conflicts"];
    if let Some(lv) = r.get_mut("lv_pathways") {
        for k in lv_lists {
            if let Some(a) = lv.get_mut(k).and_then(Value::as_array_mut) {
                let n = a.len();
                a.truncate(max);
                lv[format!("{k}_total")] = json!(n);
            }
        }
    }
    if let Some(sec) = p.get("section").and_then(Value::as_str) {
        if sec == "box_fill" {
            return Ok(r["box_fill"].clone());
        }
        if sec == "lv_pathways" {
            return Ok(r.get("lv_pathways").cloned().unwrap_or_else(|| json!({"outlets": 0, "note": "no routing stored"})));
        }
        if sec == "fire_alarm" {
            return Ok(r.get("fire_alarm").cloned().unwrap_or_else(|| json!({"devices": 0, "note": "no routing stored"})));
        }
        if !lists.contains(&sec) && sec != "methods" {
            return Err(bad("conduit.route", format!("`section` must be one of {lists:?}, box_fill, methods, lv_pathways or fire_alarm")));
        }
        let v = r.get(sec).cloned().unwrap_or(Value::Null);
        return Ok(match v {
            Value::Array(a) => json!({"total": a.len(), sec: a.into_iter().take(max).collect::<Vec<_>>()}),
            v => v,
        });
    }
    for k in lists {
        if let Some(a) = r.get_mut(k).and_then(Value::as_array_mut) {
            let n = a.len();
            a.truncate(max);
            r[format!("{k}_total")] = json!(n);
        }
    }
    if let Some(a) = r["box_fill"]["over"].as_array_mut() {
        a.truncate(max);
    }
    r["routed"] = json!(true);
    Ok(r)
}

fn csv_cell(v: &str) -> String {
    let t = v.replace('"', "\"\"");
    let risky = t.starts_with(['=', '+', '-', '@']);
    if t.contains([',', '"', '\n']) || risky { format!("\"{}{t}\"", if risky { "'" } else { "" }) } else { t }
}

fn run_takeoff(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "conduit.takeoff";
    let groups: Vec<String> = match p.get("group_by") {
        None | Some(Value::Null) => vec![key::LEVEL.into()],
        Some(Value::String(g)) => vec![g.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        Some(_) => return Err(bad(C, "`group_by` is a list of level, area, circuit")),
    };
    if groups.iter().any(|g| !matches!(g.as_str(), key::LEVEL | "area" | "circuit")) {
        return Err(bad(C, "`group_by` takes level, area and circuit"));
    }
    let price = bool_or(p, "price", true);
    let rate = p.get("labor_rate").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0);
    // The table's file: never a drawing's, never replacing one without `force`.
    if let Some(path) = str_param(p, "file").filter(|x| !x.trim().is_empty()) {
        super::exchange::guard_output(s, C, p, path)?;
    }
    let cost_db = match str_param(p, "cost_db") {
        Some(path) => Some(super::valueeng::read_cost_db(path, C)?),
        None => None,
    };
    // A value engineering scenario: its pieces in place of the design's it replaces.
    let (replaced, scenario_pieces) = match str_param(p, "scenario").filter(|x| !x.trim().is_empty()) {
        Some(id) => super::valueeng::takeoff_view(s.doc()?, id)
            .ok_or_else(|| bad(C, format!("there is no value engineering scenario {id} (ve.scenario lists them)")))?,
        None => Default::default(),
    };
    // Every piece of the model, grouped.
    type Key = (String, String, String, String, String, String, String);
    let mut rows: BTreeMap<Key, (f64, Vec<Handle>)> = BTreeMap::new();
    {
        let d = s.doc()?;
        for e in d.model.iter().filter(|e| (mep_piece(e) && !replaced.contains(&e.handle)) || scenario_pieces.contains(&e.handle)) {
            let ps = props::read(&e.common.xdata);
            let g = |k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
            let ve = scenario_pieces.contains(&e.handle);
            let kind = if ve { g(super::valueeng::VE_ATOM) } else { g(super::mepatoms::ATOM_KEY) };
            // Field bends are labor, not material: listed (a count where the route turns) all the same.
            if kind.is_empty() {
                continue;
            }
            let length = g("length_ft").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
            let by_ft = matches!(kind.as_str(), "conduit" | "cable" | "wire");
            let qty = if by_ft { length.unwrap_or(0.0) } else { 1.0 };
            let level = match (groups.iter().any(|x| x == key::LEVEL), ve) {
                (false, _) => String::new(),
                (true, true) => g(key::LEVEL),
                (true, false) => super::bspec::made_level(e).unwrap_or_default(),
            };
            let area = if groups.iter().any(|x| x == "area") { g(key::ROOM) } else { String::new() };
            let circuit = if groups.iter().any(|x| x == "circuit") { g(key::CIRCUIT) } else { String::new() };
            let ty = if kind == "wire" { format!("{} {}", g("type"), g("color")).trim().to_string() } else { g("type") };
            let key = (level, area, circuit, kind, g("item"), g("size"), ty);
            let r = rows.entry(key).or_insert((0.0, Vec::new()));
            r.0 += qty;
            if r.1.len() < 100_000 {
                r.1.push(e.handle);
            }
        }
    }
    let report = stored_report(s.doc()?);
    let firestop: Vec<Value> = report.as_ref().and_then(|r| r["penetrations"].as_array().cloned()).unwrap_or_default();
    // Firestop per penetration: by level, rating and raceway size.
    let mut fs: BTreeMap<(String, String, String), (f64, Vec<String>)> = BTreeMap::new();
    for f in &firestop {
        let k = (
            if groups.iter().any(|x| x == key::LEVEL) { f[key::LEVEL].as_str().unwrap_or_default().to_string() } else { String::new() },
            f["rating"].as_str().unwrap_or_default().to_string(),
            super::mepatoms::trade_size(f["raceway_in"].as_f64().unwrap_or(0.75)),
        );
        let e = fs.entry(k).or_insert((0.0, Vec::new()));
        e.0 += 1.0;
        if let Some(w) = f["wall"].as_str() {
            e.1.push(w.to_string());
        }
    }
    let item_fs = rules().firestop.item.clone();
    // The holes bored through the framing (and passes through trusses): by level, hole size and
    // member, each line to the floors they are in.
    let holes: Vec<Value> = report.as_ref().and_then(|r| r["bored_holes"].as_array().cloned()).unwrap_or_default();
    let mut bh: BTreeMap<(String, String, String, String), (f64, BTreeSet<String>)> = BTreeMap::new();
    for h in &holes {
        let k = (
            if groups.iter().any(|x| x == key::LEVEL) { h[key::LEVEL].as_str().unwrap_or_default().to_string() } else { String::new() },
            h["item"].as_str().unwrap_or_default().to_string(),
            super::mepatoms::trade_size(h["hole_in"].as_f64().unwrap_or(0.0)),
            h["member"].as_str().unwrap_or_default().to_string(),
        );
        let e = bh.entry(k).or_insert((0.0, BTreeSet::new()));
        e.0 += 1.0;
        if let Some(f) = h["floor"].as_str() {
            e.1.insert(f.to_string());
        }
    }
    // Lines, priced.
    let mut lines: Vec<Value> = Vec::new();
    let mut unpriced: Vec<String> = Vec::new();
    let (mut tm, mut tl, mut th) = (0.0, 0.0, 0.0);
    let mut est_lines: Vec<Value> = Vec::new();
    let mut est_at: Vec<usize> = Vec::new();
    let add = |lines: &mut Vec<Value>, k: [&str; 7], qty: f64, unit: &str, handles: Vec<String>| {
        let n = handles.len();
        lines.push(json!({
            key::LEVEL: k[0], "area": k[1], key::CIRCUIT: k[2], key::KIND: k[3], "item": k[4], "size": k[5], "type": k[6],
            "qty": r2(qty), "unit": unit, "elements": n, "handles": handles.into_iter().take(400).collect::<Vec<_>>(),
        }));
    };
    for ((level, area, circuit, kind, item, size, ty), (qty, hs)) in &rows {
        let unit = if matches!(kind.as_str(), "conduit" | "cable" | "wire") { "ft" } else { "ea" };
        add(&mut lines, [level, area, circuit, kind, item, size, ty], *qty, unit, hs.iter().map(|h| h.hex()).collect());
    }
    for ((level, rating, size), (n, walls)) in &fs {
        add(&mut lines, [level, "", "", "firestop", &item_fs, size, rating], *n, "ea", walls.clone());
    }
    for ((level, item, size, member), (n, floors)) in &bh {
        add(&mut lines, [level, "", "", "bored hole", item, size, member], *n, "ea", floors.iter().cloned().collect());
    }
    // The low-voltage pathways' (Q6203): firestop at the rated walls and floors they cross, the
    // sleeves, the J-hooks of open cable and the pull string, each where it is ours.
    let lv = report.as_ref().map(|r| r["lv_pathways"].clone()).unwrap_or(Value::Null);
    let lv_level =
        |v: &Value| if groups.iter().any(|x| x == key::LEVEL) { v[key::LEVEL].as_str().unwrap_or_default().to_string() } else { String::new() };
    let mut lv_others: Vec<String> = Vec::new();
    if lv["firestop"]["ours"].as_bool().unwrap_or(false) {
        let mut fs: BTreeMap<(String, String, String), (f64, Vec<String>)> = BTreeMap::new();
        for f in lv["penetrations"].as_array().into_iter().flatten() {
            let k = (
                lv_level(f),
                f["rating"].as_str().unwrap_or_default().to_string(),
                super::mepatoms::trade_size(f["raceway_in"].as_f64().unwrap_or(0.75)),
            );
            let e = fs.entry(k).or_insert((0.0, Vec::new()));
            e.0 += 1.0;
            e.1.extend(f["wall"].as_str().map(str::to_string));
        }
        for ((level, rating, size), (n, walls)) in &fs {
            add(&mut lines, [level, "", "", "firestop", &item_fs, size, rating], *n, "ea", walls.clone());
        }
    } else if lv["firestop"]["count"].as_u64().unwrap_or(0) > 0 {
        lv_others.push(format!("{} low-voltage firestop(s): {}", lv["firestop"]["count"], lv["firestop"]["scope"].as_str().unwrap_or_default()));
    }
    if lv["raceway_scope"]["ours"].as_bool().unwrap_or(false) {
        let mut sl: BTreeMap<(String, String, String, String), (f64, Vec<String>)> = BTreeMap::new();
        for x in lv["sleeves"].as_array().into_iter().flatten() {
            let k = (
                lv_level(x),
                x["item"].as_str().unwrap_or_default().to_string(),
                x["size"].as_str().unwrap_or_default().to_string(),
                x["rating"].as_str().unwrap_or_default().to_string(),
            );
            let e = sl.entry(k).or_insert((0.0, Vec::new()));
            e.0 += 1.0;
            e.1.extend(x["wall"].as_str().map(str::to_string));
        }
        for ((level, item, size, rating), (n, walls)) in &sl {
            add(&mut lines, [level, "", "", "sleeve", item, size, rating], *n, "ea", walls.clone());
        }
        let pull = lv["fittings"]["pull_string_ft"].as_f64().unwrap_or(0.0);
        if pull > 0.0 {
            add(
                &mut lines,
                ["", "", "", "pull string", lv["fittings"]["pull_string_item"].as_str().unwrap_or_default(), "", ""],
                pull,
                "ft",
                Vec::new(),
            );
        }
    }
    let hooks = lv["jhooks"]["count"].as_f64().unwrap_or(0.0);
    if hooks > 0.0 {
        if lv["jhooks"]["ours"].as_bool().unwrap_or(false) {
            add(&mut lines, ["", "", "", "j-hook", lv["jhooks"]["item"].as_str().unwrap_or_default(), "", ""], hooks, "ea", Vec::new());
        } else {
            lv_others.push(format!("{hooks} J-hooks: {}", lv["jhooks"]["scope"].as_str().unwrap_or_default()));
        }
    }
    if price {
        match &cost_db {
            Some(db) => {
                let rate = rate.or(db.manpower_rate).or_else(|| crate::cmd::estimate::crew_rate(s));
                for l in &mut lines {
                    let (item, size) = (l["item"].as_str().unwrap_or_default().to_string(), l["size"].as_str().unwrap_or_default().to_string());
                    let qty = l["qty"].as_f64().unwrap_or(0.0);
                    let hit = db.find(&item, &size);
                    match hit {
                        Some(r) => {
                            let (m, ld) = (r.material * qty, r.labor_dollars * qty);
                            let lh = rate.map(|rt| ld / rt);
                            l["material"] = json!(r2(m));
                            l["labor_dollars"] = json!(r2(ld));
                            l["labor_hours"] = lh.map_or(Value::Null, |h| json!(r3(h)));
                            l["labor_basis"] = json!(match rate {
                                Some(rt) => format!(
                                    "cost DB labor_unit ${}/{} (dollars) ÷ ${rt}/h",
                                    r.labor_dollars,
                                    if r.unit.is_empty() { "unit" } else { &r.unit }
                                ),
                                None => format!(
                                    "cost DB labor_unit ${}/{} (dollars); no labor rate given: hours not computed",
                                    r.labor_dollars,
                                    if r.unit.is_empty() { "unit" } else { &r.unit }
                                ),
                            });
                            l["via"] = json!("cost DB");
                            tm += m;
                            tl += ld;
                            th += lh.unwrap_or(0.0);
                        }
                        None => unpriced.push(format!("{item} {size}").trim().to_string()),
                    }
                }
            }
            None => {
                for (i, l) in lines.iter().enumerate() {
                    if l["qty"].as_f64().is_some_and(|q| q > 0.0) && !l["item"].as_str().unwrap_or_default().is_empty() {
                        est_at.push(i);
                        est_lines.push(
                            json!({"item": l["item"], "size": l["size"], "unit": if l["unit"] == "ft" { "ft" } else { "each" }, "qty": l["qty"]}),
                        );
                    }
                }
            }
        }
    }
    if !est_lines.is_empty() {
        // The estimate's prices (the drawing's own, the price book, the starter book): hours
        // per unit there, dollars by the estimate's rate. One call, its lines in order.
        let mut got: Vec<Value> = Vec::new();
        for chunk in est_lines.chunks(200) {
            let priced = s.execute("estimate.change", &json!({"lines": chunk})).ok();
            let mut part: Vec<Value> = priced.as_ref().and_then(|v| v["lines"].as_array().cloned()).unwrap_or_default();
            part.resize(chunk.len(), Value::Null);
            got.extend(part);
        }
        for (k, i) in est_at.iter().enumerate() {
            let Some(l) = lines.get_mut(*i) else { continue };
            let x = got.get(k).cloned().unwrap_or(Value::Null);
            if x["priced"].as_bool() == Some(true) {
                let (m, lh, ld) =
                    (x["material"].as_f64().unwrap_or(0.0), x["labor_hours"].as_f64().unwrap_or(0.0), x["labor_cost"].as_f64().unwrap_or(0.0));
                l["material"] = json!(r2(m));
                l["labor_hours"] = json!(r3(lh));
                l["labor_dollars"] = json!(r2(ld));
                l["labor_basis"] = json!("estimate: labor hours per unit × the estimate's labor rate");
                l["via"] = x["via"].clone();
                tm += m;
                tl += ld;
                th += lh;
            } else {
                unpriced.push(format!("{} {}", l["item"].as_str().unwrap_or_default(), l["size"].as_str().unwrap_or_default()).trim().to_string());
            }
        }
    }
    unpriced.sort();
    unpriced.dedup();
    let mut file_out = Value::Null;
    if let Some(path) = str_param(p, "file") {
        let mut csv =
            String::from("level,area,circuit,kind,item,size,type,qty,unit,material,labor_dollars,labor_hours,labor_basis,via,elements,handles\n");
        for l in &lines {
            let g = |k: &str| match &l[k] {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                v => v.to_string(),
            };
            let hs: Vec<String> = l["handles"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            let row: Vec<String> = [
                key::LEVEL,
                "area",
                "circuit",
                key::KIND,
                "item",
                "size",
                "type",
                "qty",
                "unit",
                "material",
                "labor_dollars",
                "labor_hours",
                "labor_basis",
                "via",
                "elements",
            ]
            .iter()
            .map(|k| csv_cell(&g(k)))
            .chain(std::iter::once(csv_cell(&hs.join(" "))))
            .collect();
            csv.push_str(&row.join(","));
            csv.push('\n');
        }
        crate::writefile::write(path, csv).map_err(|e| bad(C, format!("could not write {path}: {e}")))?;
        file_out = json!(path);
    }
    let shown: Vec<Value> = lines
        .iter()
        .map(|l| {
            let mut l = l.clone();
            if let Some(a) = l["handles"].as_array_mut() {
                a.truncate(20);
            }
            l
        })
        .take(5_000)
        .collect();
    Ok(json!({
        "lines": shown, "line_count": lines.len(),
        "totals": {"material": r2(tm), "labor_dollars": r2(tl), "labor_hours": r2(th), "cost": r2(tm + tl)},
        "firestop": firestop.len(), "bored_holes": holes.len(), "unpriced": unpriced, "file": file_out,
        "group_by": groups, "lv_by_others": lv_others,
    }))
}

#[path = "conduitroute_gap.rs"]
pub(crate) mod gap;
pub(crate) use gap::panel_end_makeup_ft;
#[path = "conduitroute_fa.rs"]
pub(crate) mod fa;
#[path = "conduitroute_lv.rs"]
pub(crate) mod lv;
#[path = "conduitroute_one.rs"]
pub(crate) mod one;
#[path = "conduitroute_site.rs"]
pub(crate) mod site;
#[path = "conduitroute_size.rs"]
pub(crate) mod size;

#[cfg(test)]
#[path = "conduitroute_tests.rs"]
mod tests;
