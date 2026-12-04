//! The readers fill the elements' properties (`bim.props.fill`, Q6002).
//!
//! What the readers found on the prints goes on the model's elements, each value with where it
//! came from ([`cadaddy_doc::props`]):
//!
//! - **devices**: `model.build` makes one element per device the readers put in the building
//!   spec (a small box at its symbol, at its mounting height), carrying its type and type mark,
//!   the circuit printed beside it and the panel it names (`fed_from`), its sheet, its mounting
//!   height (the legend's or a general note's, else a marked default for its kind) and its 3D
//!   location; `bim.props.fill` adds the room it stands in and the wall it is on.
//! - **rooms** (`rooms.build`'s volumes): level, ceiling height and finishes as the room list
//!   reads them (schedule, spec, note, else a marked default).
//! - **doors**: the door number printed at the opening, width and height (computed), the rooms
//!   on its two sides.
//! - **walls**: the wall type the build gave it (from a wall tag on the plan, else the spec's
//!   type for its layer: a rule), its height and the rooms on its two sides; and its type's
//!   data from the wall type legend (Q6594): the assembly by side, fire rating and tested design,
//!   acoustic rating, insulation, stud size and spacing, head condition. A wall with no type (or
//!   a type no legend gives) shows the type data as not stated, saying why.
//! - **ducts and pipes**: size, system, shape and elevation from their runs (a size read from a
//!   tag is `print`; a route height that was estimated is `default`).
//! - **air terminals**: their kind, neck size and the airflow printed beside them (`150 CFM`).
//! - **equipment**: its tag, kind and the capacity on its schedule row.
//! - **luminaires** (Q6590): their light fixture schedule row by type mark (the row, basis of
//!   design, description, installation, lamp, voltage, VA, notes; source `schedule`, the row
//!   cited), and their product fields in the documents' order (the submittal's values
//!   `bim.submittals` set, else the row's); where the two disagree the submittal's is installed,
//!   the row's kept beside it, and the disagreement is a review item. The guided job's lighting
//!   stage does the same ([`super::lighting::apply_row`]).
//!
//! Nothing that was not read is presented as read: assumptions are `default` or `rule`, what the
//! model gives is `computed`, and a person's value (`user`) is never replaced.

use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, RawTag, Space};
use cadaddy_geom::{Bounds2, Vec2};
use cadaddy_walk3d::BuildingSpec;
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

const FILL: &str = "bim.props.fill";

/// Most devices built as elements, and elements one fill looks at.
const MAX_DEVICES: usize = 100_000;
const MAX_ELEMENTS: usize = 500_000;
/// A device box: across the wall, along it and its height, inches.
const BOX_IN: [f64; 3] = [2.0, 4.0, 4.0];
/// How far a door number may be printed from its door, and a terminal's airflow from it, feet.
const DOOR_TAG_FT: f64 = 3.0;
/// A door schedule's tag this far from a door (feet) or nearer names the door's row (as the build
/// sizes the opening nearest a tag).
const SCHEDULE_TAG_FT: f64 = 6.0;
const CFM_TAG_FT: f64 = 4.0;
/// How far from a wall a device may stand and still be on it, feet.
const HOST_WALL_FT: f64 = 1.5;
/// A luminaire on a wall with no height printed (an exit sign over a door, a sconce), inches.
const WALL_LUMINAIRE_IN: f64 = 90.0;
/// A switch is always on a wall: read at its designation beside the symbol (or stamped from a
/// typical room's plan), it is on the nearest wall this far, feet.
const SWITCH_WALL_FT: f64 = 3.0;

/// A wall device's room is looked for this far past the wall's face (feet).
const FACE_PROBE_FT: f64 = 0.5;

/// A device in no room's outline takes a room this close (feet).
const ROOM_NEAR_FT: f64 = 1.0;
/// A device element's review note when the fill finds it in no room, with the reason (Q6387).
pub const ROOM_REVIEW: &str = "room_review";
/// Why a device is in no room: set in a wall whose face is in no traced room with a room behind.
pub const NO_ROOM_BEHIND: &str = "its wall's face in no room, a room behind its wall";
/// Set in a wall with no traced room, corridor or stair past either face.
pub const NO_ROOM_EITHER: &str = "set in a wall with no traced room, corridor or stair on either side";
/// On no wall and in no traced room, corridor or stair.
pub const NO_ROOM_OFF_WALL: &str = "on no wall, and in no traced room, corridor or stair or within a foot of one";
/// Why equipment is in no room (Q6586): set in or through a wall with no traced room on either
/// face, or one face no more than the other.
pub const NO_ROOM_WALL_UNIT: &str = "set in or through a wall with no traced room on its service face (neither side holds more of it)";
/// Outside every traced room's outline and in no wall (on the roof, on the site, in a shaft).
pub const NO_ROOM_OUTSIDE: &str = "outside every traced room's outline and in no wall";
/// What an equipment element set in or through a wall takes its room by (Q6586).
const SERVICE_FACE_NOTE: &str =
    "the room on its service face: set in or through its wall, the side of the wall that holds more of it moved half its depth each way";
/// Points across and along an equipment box sampled for the room on each face of its wall.
const FACE_SAMPLES: usize = 7;
/// A device whose box starts below this height (feet off its floor) is in the wall, not the
/// ceiling: its box gets a plaster ring.
const WALL_BOX_FT: f64 = 7.0;

/// A wall device goes on the face of a wall this close to where it was read (feet); none that
/// close: it stays, for review.
pub(crate) const HOST_SNAP_FT: f64 = 3.0;

/// Where a device's `mount_height_from` says its height came from, the documents first (the
/// order the heights are taken in): a gang's devices take the one of them that stands first.
pub(crate) const HEIGHT_FROM_ORDER: [&str; 13] = [
    "own_note",
    "elevation",
    "enlarged_plan_note",
    "fixture_schedule",
    "legend",
    "general_notes",
    "project_rule",
    "ceiling",
    "floor",
    "equipment",
    "wall_luminaire_rule",
    "door_head_rule",
    "default",
];

/// The first sources of [`HEIGHT_FROM_ORDER`] print a height for the device itself (its own note,
/// its room's elevation, its typical plan's note, its schedule or legend row): the ones after them
/// (general notes, project rules) may be another device's by it.
const OWN_HEIGHT_SOURCES: usize = 5;

/// A device box this low (inches over the floor) is in the floor, not on a wall.
const FLOOR_BOX_IN: f64 = 2.0;
/// How far beyond a wall's face the rooms on its sides are looked for, feet.
const SIDE_FT: f64 = 1.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new(FILL, "Fill Element Properties", run_fill)
            .params("{panel_top_in?: inches (a general note's panelboard height to top), panel_top_doc?: where it says so, rooms?: \"built\" (only the build's rooms: a model whose build traced none has none, never the whole drawing traced again; default: the build's, else the plan's traced)} → {filled: {kind: {key: n}}, elements, devices, reseated (devices whose wall was gone, set in the wall there now), mount_heights: {type_mark: {inches, source, doc?}}, equipment_in_no_room: {level: n} (a warning: equipment no room holds, with equipment_in_no_room_why and _listed [{handle, tag, level, at_ft, why}]), equipment_rooms_by_service_face (set in or through a wall: the room on its service face), equipment_fed_by_room (a room unit given its room's circuit, panel and feed: its connection's, else the room panel's schedule row for its kind), luminaires: {schedule_rows (the fixture schedule's), count, with_schedule_row, changed, no_type_mark, marks_without_schedule_row, conflicts: {type: [field]}, review_items_added}}: what the readers found goes on the built model's elements (devices, rooms, doors, walls, ducts, pipes, terminals, equipment), each value with its source; a person's values stay")
            .menu(&["Tools", "Building", "Fill Element Properties"]),
    ]
}

// ─── Devices: elements of their own ─────────────────────────────────────────

/// A device's mounting height and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Height {
    pub inches: f64,
    pub source: SourceKind,
    pub doc: String,
}

/// The kind of device a type mark names (`switch`, `fire alarm device`…; `device` when the mark
/// says nothing).
pub(crate) fn kind_of(mark: &str) -> &'static str {
    cadaddy_mepfix::wordrules::pair_value("devices.kind_by_mark", mark.trim().to_ascii_uppercase().as_str()).unwrap_or("device")
}

/// The usual mounting height of a kind of device (a default: always marked), inches above the
/// floor.
fn default_height(kind: &str) -> f64 {
    match kind {
        "switch" | "equipment connection" | "thermostat" => 48.0,
        "fire alarm device" | "door holder" => 80.0,
        "occupancy sensor" => 108.0,
        _ => 18.0,
    }
}

/// A mounting height written in `text` (`18" AFF`, `+48"`, `MOUNT AT 48" A.F.F.`, `4'-0" AFF`,
/// `4'-0" TO TOP`, `1'-4" CENTERLINE`), inches; only with a word that says it is a mounting
/// height.
pub fn mount_height_in(text: &str) -> Option<f64> {
    let up = super::mountlist::norm(text).to_ascii_uppercase();
    let said = up.contains("AFF")
        || up.contains("A.F.F")
        || up.contains("MOUNT")
        || up.contains("ABOVE FIN")
        || up.contains("ABOVE FLOOR")
        || up.contains("TO TOP")
        || up.contains("TO BOTTOM")
        || up.contains("CENTERLINE")
        || up.contains("TO C.L.")
        || up.contains('+');
    if !said {
        return None;
    }
    let b = up.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b.get(i).is_some_and(u8::is_ascii_digit) && (i == 0 || !b.get(i - 1).is_some_and(|c| c.is_ascii_alphanumeric())) {
            let start = i;
            while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                i += 1;
            }
            let n: f64 = up.get(start..i).and_then(|t| t.parse().ok()).unwrap_or(f64::NAN);
            let rest = up.get(i..).unwrap_or("");
            let inches = if let Some(r) = rest.strip_prefix('\'') {
                // Feet, maybe with inches after: 4'-0", 4' 6".
                let r = r.trim_start_matches(['-', ' ']);
                let m: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
                let more = if m.is_empty() || !r.get(m.len()..).is_some_and(|t| t.starts_with('"')) { 0.0 } else { m.parse().unwrap_or(0.0) };
                Some(n * 12.0 + more)
            } else if rest.starts_with('"') || rest.starts_with(" IN") || rest.starts_with("IN") {
                Some(n)
            } else {
                None
            };
            if let Some(v) = inches.filter(|v| v.is_finite() && (6.0..=240.0).contains(v)) {
                return Some(v);
            }
        }
        i += 1;
    }
    None
}

/// The words a general note uses for each kind of device.
fn note_kinds(up: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    if up.contains("RECEPT") || up.contains("OUTLET") && !up.contains("DATA") {
        out.push("device");
    }
    if up.contains("SWITCH") {
        out.push("switch");
    }
    if up.contains("FIRE ALARM") || up.contains("HORN") || up.contains("STROBE") || up.contains("PULL STATION") {
        out.push("fire alarm device");
    }
    if up.contains("DATA") || up.contains("TELE") || up.contains("LOW VOLTAGE") {
        out.push("low voltage outlet");
    }
    if up.contains("THERMOSTAT") || up.contains("DISCONNECT") {
        out.push("equipment connection");
    }
    out
}

/// Each device type's mounting height: a legend row's (the type mark and a height on one line
/// of the sheet), else a general note's for its kind of device, else the kind's usual height
/// (marked default).
/// Whether a legend row's words (upper case) can describe a device of `kind`: a switch's row
/// says switch or dimmer, a sensor's sensor, a fire alarm device's what it is; a device of no
/// known kind takes any row.
fn row_fits(kind: &str, words: &str) -> bool {
    let any = |ws: &[&str]| ws.iter().any(|w| words.contains(w));
    match cadaddy_mepfix::wordrules::groups("devices.legend_row_words").iter().find(|(k, _)| *k == kind) {
        Some((_, ws)) => any(ws),
        None => true,
    }
}

pub fn mount_heights(d: &Drawing, marks: &[String]) -> BTreeMap<String, Height> {
    let ents = super::bspec::plan_objects(d);
    let texts = super::perceive::texts(&ents);
    let wanted: Vec<String> = marks.iter().map(|m| m.trim().to_ascii_uppercase()).filter(|m| !m.is_empty()).collect();
    // Each mark's legend height and the row's words.
    let mut legend: BTreeMap<String, (Height, String)> = BTreeMap::new();
    let mut by_note: BTreeMap<&'static str, Height> = BTreeMap::new();
    for (_, text, at, h) in texts.iter().take(2_000_000) {
        let Some(inches) = mount_height_in(text) else { continue };
        let up = text.to_ascii_uppercase();
        let h = if h.is_finite() && *h > 0.0 { *h } else { 1.0 };
        // A legend row: a type mark to the left on the same line.
        let row = texts
            .iter()
            .filter(|(_, _, p, _)| (p.y - at.y).abs() <= 0.75 * h && p.x < at.x && at.x - p.x <= 60.0 * h)
            .filter(|(_, t, _, _)| wanted.iter().any(|m| m.eq_ignore_ascii_case(t.trim())))
            .min_by(|a, b| (at.x - a.2.x).total_cmp(&(at.x - b.2.x)));
        if let Some((_, t, _, _)) = row {
            legend
                .entry(t.trim().to_ascii_uppercase())
                .or_insert((Height { inches, source: SourceKind::Legend, doc: "device legend".into() }, up.clone()));
            continue;
        }
        for k in note_kinds(&up) {
            by_note.entry(k).or_insert_with(|| Height { inches, source: SourceKind::Note, doc: text.chars().take(120).collect() });
        }
    }
    wanted
        .iter()
        .map(|m| {
            let kind = kind_of(m);
            // A legend row of another kind of device under the same mark is not this one's.
            let row = legend.get(m).filter(|(_, words)| row_fits(kind, words)).map(|(h, _)| h.clone());
            let h = row.or_else(|| by_note.get(kind).cloned()).unwrap_or_else(|| Height {
                inches: default_height(kind),
                source: SourceKind::Default,
                doc: format!("usual height for a {kind}"),
            });
            (m.clone(), h)
        })
        .collect()
}

/// The panel a circuit tag names (`LP1-3` → `LP1`, `2LA-12` → `2LA`); none for a bare number.
pub fn panel_of(circuit: &str) -> Option<String> {
    let c = circuit.trim();
    let (panel, number) = c.rsplit_once(['-', '/', '.'])?;
    let panel = panel.trim();
    (panel.chars().any(|ch| ch.is_ascii_alphabetic()) && number.chars().any(|ch| ch.is_ascii_digit()) && panel.len() <= 12).then(|| panel.to_string())
}

/// A circuit tag and the switch leg printed with it: `A-1,a` is circuit `A-1` on switch leg `a`
/// (a lower-case letter after a comma); `LP-3,5` is two circuits and no leg.
pub fn split_switch_leg(tag: &str) -> (String, Option<String>) {
    let tag = tag.trim();
    match tag.rsplit_once(',') {
        Some((circuit, leg)) if leg.trim().len() == 1 && leg.trim().chars().all(|c| c.is_ascii_lowercase()) => {
            (circuit.trim().to_string(), Some(leg.trim().to_string()))
        }
        _ => (tag.to_string(), None),
    }
}

/// Whether `e` is a device the readers put in the spec (and so one `model.build` builds).
pub(super) fn read_device(t: &cadaddy_walk3d::tags::ElementTag) -> bool {
    t.id.starts_with("device:") && t.fields.contains_key("symbol") && t.at_ft.iter().all(|v| v.is_finite())
}

/// Plumbing fixture types with a default height listed, at most (one review item each).
const MAX_FIXTURE_DEFAULT_TYPES: usize = 200;

/// The WALLGEN tag key linking a built device to its spec tag.
pub(super) const DEVID: &str = key::DEVID;
/// A device id's characters its element keeps under [`DEVID`], at most.
const MAX_DEVID: usize = 240;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// What building the devices did: how many, where their heights came from, how they sit on
/// their walls, and the ones outside their level's footprint.
#[derive(Clone, Debug, Default)]
pub(crate) struct DeviceBuild {
    pub built: usize,
    /// How many took their height from each source (`own_note`, `elevation`,
    /// `enlarged_plan_note`, `legend`, `general_notes`, `project_rule`, `ceiling`, `floor`,
    /// `equipment`, `wall_luminaire_rule`, `door_head_rule`, `default`).
    pub heights: BTreeMap<&'static str, usize>,
    /// The devices whose height no document gives, by kind.
    pub defaults: BTreeMap<String, usize>,
    /// The plumbing fixtures whose rough-in height no document gives, by type (`WB-1 WASHER
    /// BOX`): one review item a type.
    pub fixture_defaults: BTreeMap<String, usize>,
    /// Wall devices set in a wall's face, and those with no wall within reach.
    pub in_wall: usize,
    pub no_wall: Vec<Value>,
    /// How each wall device's side was chosen (`symbol`, `circuit`, `left`).
    pub sides: BTreeMap<&'static str, usize>,
    /// Wall devices put in a wall more than 3' from where they were read (marked for review).
    pub far_moves: usize,
    /// Wall devices set further than [`ON_FACE_RULE`]'s `report_in` from their symbols, by how far
    /// (Q6957).
    pub moved_off_symbol: usize,
    pub moved_off_symbol_by: BTreeMap<&'static str, usize>,
    /// Those whose symbols were not drawn against a wall (or that went past the usual reach):
    /// marked unsure, their symbols' places kept; and the first of them.
    pub unsure_on_face: usize,
    pub unsure_on_face_first: Vec<Value>,
    /// Devices outside their level's footprint (its floor and exterior walls), each with why.
    pub misplaced: Vec<Value>,
    /// Devices drawn clear of every wall hung from the ceiling over them (Q6250).
    pub hung: usize,
    /// Devices read outside their level's footprint with no circuit, on a sheet whose other
    /// devices stand in the building: not built, each a review item with why
    /// (fix-grid-bubble-as-fixture).
    pub outside_unbuilt: Vec<Value>,
    /// The sheets whose devices on a level were read outside its footprint as a whole (most of
    /// them outside it, or farther off than the building is wide): the sheet's view did not
    /// register onto the level's plan, so they are not built; one entry a sheet and level, with
    /// how many and how far (fix-objects-far-outside-building).
    pub unregistered: Vec<Value>,
    /// Connections of ceiling equipment built at their equipment's housing above the ceiling,
    /// those of them the job had given another height, and those whose housing is still more
    /// than the rule's tolerance off the box (Q6521).
    pub at_equipment: usize,
    pub moved_to_equipment: usize,
    pub off_equipment: Vec<Value>,
    /// Wall devices of a gang drawn together that their own seats put on another wall, set
    /// beside the rest of their gang on one face (Q6561).
    pub gang_faced: usize,
    /// Wall devices drawn apart that their seats put on one spot, spread side by side there
    /// (fix-takeoff-devices-sharing-spot-miscounted).
    pub spread_apart: usize,
}

impl DeviceBuild {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "built": self.built,
            "heights_from": self.heights,
            "defaults_by_kind": self.defaults,
            "fixture_defaults_by_type": self.fixture_defaults,
            "in_wall": self.in_wall,
            "no_wall": self.no_wall.len(),
            "no_wall_first": self.no_wall.iter().take(20).collect::<Vec<_>>(),
            "sides": self.sides,
            "far_moves": self.far_moves,
            "moved_off_symbol": self.moved_off_symbol,
            "moved_off_symbol_by": self.moved_off_symbol_by,
            "unsure_on_face": self.unsure_on_face,
            "unsure_on_face_first": self.unsure_on_face_first.iter().take(50).collect::<Vec<_>>(),
            key::MISPLACED: self.misplaced.len(),
            "misplaced_first": self.misplaced.iter().take(50).collect::<Vec<_>>(),
            "hung_from_ceiling": self.hung,
            "outside_unbuilt": self.outside_unbuilt.len(),
            "outside_unbuilt_first": self.outside_unbuilt.iter().take(50).collect::<Vec<_>>(),
            "unregistered_views": self.unregistered,
            "unregistered_devices": self.unregistered.iter().filter_map(|v| v["devices"].as_u64()).sum::<u64>(),
            "connections_at_equipment": self.at_equipment,
            "connections_moved_to_equipment": self.moved_to_equipment,
            "connections_off_equipment": self.off_equipment,
            "gang_set_on_one_face": self.gang_faced,
            "spread_off_one_spot": self.spread_apart,
        })
    }
}

/// How a device is mounted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mount {
    Wall,
    Ceiling,
    Floor,
}

/// The words of a plumbing fixture set on the floor (a water closet, a tub, a floor drain), not
/// hung on a wall (a lavatory, a sink in a counter, a wall cleanout): the rules data's
/// (`mount_defaults.json`, `floor_fixture_words` and `wall_fixture_words`).
fn floor_fixture(words: &str) -> bool {
    let u = format!(" {} ", words.to_ascii_uppercase());
    let data: Value = serde_json::from_str(MOUNT_RULES).unwrap_or_default();
    let any = |key: &str| data[key].as_array().into_iter().flatten().filter_map(Value::as_str).any(|w| u.contains(w));
    !any("wall_fixture_words") && any("floor_fixture_words")
}

/// The rules data's devices that hang from the ceiling when the plan draws them clear of every
/// wall (`mount_defaults.json`, `ceiling_when_clear_of_walls`, Q6250).
struct ClearOfWalls {
    /// No wall face this close to its symbol (feet): clear of the walls.
    wall_ft: f64,
    /// Kinds (spaces, lower case) and words of its kind, type or legend row that can hang there.
    kinds: Vec<String>,
    words: Vec<String>,
    /// Words of its schedule's installation, legend row or type that allow a ceiling.
    ceiling_words: Vec<String>,
    /// Words that put it elsewhere when drawn there (a duct detector is in its duct).
    except_words: Vec<String>,
    why: String,
}

impl ClearOfWalls {
    fn read() -> Self {
        let data: Value = serde_json::from_str(MOUNT_RULES).unwrap_or_default();
        let rule = &data["ceiling_when_clear_of_walls"];
        let list = |k: &str| -> Vec<String> { rule[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect() };
        Self {
            wall_ft: rule["wall_ft"].as_f64().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(f64::INFINITY),
            kinds: list("kinds").iter().map(|k| k.to_ascii_lowercase()).collect(),
            words: list("words").iter().map(|w| w.to_ascii_uppercase()).collect(),
            ceiling_words: list("ceiling_words").iter().map(|w| w.to_ascii_uppercase()).collect(),
            except_words: list("except_words").iter().map(|w| w.to_ascii_uppercase()).collect(),
            why: rule["why"].as_str().unwrap_or("a device drawn clear of every wall hangs from the ceiling").to_string(),
        }
    }

    /// Whether a device of these kinds (spaces or underscores) and words can hang from a ceiling.
    fn can_hang(&self, kinds: &[&str], words: &str) -> bool {
        let words = words.to_ascii_uppercase();
        let kinds_up = kinds.iter().map(|k| k.to_ascii_uppercase()).collect::<Vec<_>>().join(" ");
        if self.except_words.iter().any(|w| words.contains(w) || kinds_up.contains(w)) {
            return false;
        }
        kinds.iter().any(|k| self.kinds.iter().any(|x| x.eq_ignore_ascii_case(k.replace('_', " ").trim())))
            || self.words.iter().any(|w| words.contains(w))
    }

    /// Whether these documents' words allow a ceiling (`CEILING/VARIES`).
    fn allows_ceiling(&self, words: &str) -> bool {
        let words = words.to_ascii_uppercase();
        self.ceiling_words.iter().any(|w| words.contains(w))
    }
}

/// Where an exit sign no document gives a height goes (Q6737, the rules data's
/// `exit_sign_over_door`): over the head of the door it serves, never at a receptacle's height.
struct ExitOverDoor {
    /// Kinds (spaces, lower case) and words of its kind, type, legend or schedule row that make it
    /// an exit sign.
    kinds: Vec<String>,
    words: Vec<String>,
    /// Its bottom this far over the door's head, inches.
    above_head_in: f64,
    /// A door's head this far from where it was drawn (feet) is the one it serves.
    reach_ft: f64,
    /// A wall piece starting this high over its floor (feet) is a head over an opening.
    head_min_ft: f64,
    head_max_ft: f64,
    /// The door head when the build gives none, feet.
    usual_head_ft: f64,
    /// A document's height lower than this (inches) is another device's by it, unless it is the
    /// sign's own (its own note, its typical plan's note, its schedule or legend row).
    lowest_in: f64,
    why: String,
}

impl ExitOverDoor {
    fn read() -> Self {
        let data: Value = serde_json::from_str(MOUNT_RULES).unwrap_or_default();
        let rule = &data["exit_sign_over_door"];
        let list = |k: &str| -> Vec<String> { rule[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect() };
        let num = |k: &str, or: f64| rule[k].as_f64().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(or);
        Self {
            kinds: list("kinds").iter().map(|k| k.to_ascii_lowercase()).collect(),
            words: list("words").iter().map(|w| w.to_ascii_uppercase()).collect(),
            above_head_in: num("above_head_in", 6.0),
            reach_ft: num("door_reach_ft", 4.0),
            head_min_ft: num("head_min_ft", 6.0),
            head_max_ft: num("head_max_ft", 12.0),
            usual_head_ft: num("usual_head_ft", 7.0),
            lowest_in: num("lowest_in", 80.0),
            why: rule["why"].as_str().unwrap_or("trade practice: an exit sign over the door it serves").to_string(),
        }
    }

    /// Whether a device of these kinds (spaces or underscores) and words is an exit sign.
    fn is_exit_sign(&self, kinds: &[&str], words: &str) -> bool {
        let words = words.to_ascii_uppercase();
        kinds.iter().any(|k| self.kinds.iter().any(|x| x.eq_ignore_ascii_case(k.replace('_', " ").trim())))
            || self.words.iter().any(|w| words.contains(w))
    }

    /// Whether a document's height is the sign's: its own (by it, its typical plan, its schedule
    /// or legend row, a note naming exit signs), or one no lower than a sign over a door stands.
    fn takes(&self, c: &Chosen) -> bool {
        HEIGHT_FROM_ORDER.iter().take(OWN_HEIGHT_SOURCES).any(|f| *f == c.from)
            || c.inches >= self.lowest_in
            || c.doc.to_ascii_uppercase().contains("EXIT")
    }

    /// Over the head of the door it serves: the head of the nearest door opening of `level`
    /// within reach of `p` (sheet units), else the build's door head (`build_head_ft`, else the
    /// usual one). Its bottom `above_head_in` over it.
    fn over_door(&self, pieces: &[HostPiece], level: &str, p: Vec2, floor: f64, upf: f64, build_head_ft: f64) -> Chosen {
        let found = door_head_near(pieces, level, p, floor, upf, (self.head_min_ft, self.head_max_ft), self.reach_ft * upf);
        let (head_ft, whose) = match found {
            Some(h) => (h, "the door it serves".to_string()),
            None => {
                let usual = if build_head_ft.is_finite() && (self.head_min_ft..=self.head_max_ft).contains(&build_head_ft) {
                    build_head_ft
                } else {
                    self.usual_head_ft
                };
                (usual, format!("no door within {} ft of it: the build's door head", self.reach_ft))
            }
        };
        let head = super::ceilheight::ft_in(head_ft);
        Chosen {
            inches: head_ft * 12.0 + self.above_head_in,
            from: "door_head_rule",
            source: SourceKind::Rule,
            doc: format!(
                "rule: over the door head ({whose}, its head at {head}): an exit sign's bottom {}\" over it; {}",
                self.above_head_in, self.why
            ),
            datum: super::mountlist::Datum::Bottom,
        }
    }
}

/// The head over a door opening of `level` nearest `p` within `reach` (sheet units), feet over
/// `floor` (drawing units): a wall piece that starts between `heads` (feet) over the floor, with
/// no sill under it (a window's).
fn door_head_near(pieces: &[HostPiece], level: &str, p: Vec2, floor: f64, upf: f64, heads: (f64, f64), reach: f64) -> Option<f64> {
    let on_level = |w: &&HostPiece| w.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level));
    // How far a point is from a piece's body (0 or less inside), and how far along it.
    let off = |w: &HostPiece, q: Vec2| -> Option<(f64, f64, f64)> {
        let ab = w.b - w.a;
        let len = ab.len();
        if !len.is_finite() || len <= 1e-9 {
            return None;
        }
        let u = ab * (1.0 / len);
        let t_raw = (q - w.a).x * u.x + (q - w.a).y * u.y;
        let side = (q - w.a).x * -u.y + (q - w.a).y * u.x;
        Some((off_body(t_raw, len, side, w.half), t_raw, len))
    };
    let slack = upf / 12.0;
    let mut best: Option<(f64, f64)> = None;
    for w in pieces.iter().filter(on_level) {
        let head_ft = (w.z0 - floor) / upf;
        if !head_ft.is_finite() || head_ft < heads.0 || head_ft > heads.1 {
            continue;
        }
        let Some((gap, _, _)) = off(w, p).filter(|(g, _, _)| g.is_finite() && *g <= reach) else { continue };
        // A window's head: a sill piece from the floor up under it.
        let sill = pieces.iter().filter(on_level).any(|v| {
            v.z0 <= floor + slack
                && v.z1 < w.z0 - slack
                && off(w, (v.a + v.b) * 0.5).is_some_and(|(g, t, len)| g <= v.half + slack && (0.0..=len).contains(&t))
        });
        if sill || best.is_some_and(|(g, _)| g <= gap) {
            continue;
        }
        best = Some((gap, head_ft));
    }
    best.map(|(_, h)| h)
}

/// The size of a light's round symbol on a reflected ceiling plan, inches across: smallest and
/// largest (the rules data's `rcp_light_symbol_in`).
pub(crate) fn rcp_light_size_in() -> (f64, f64) {
    let data: Value = serde_json::from_str(MOUNT_RULES).unwrap_or_default();
    let v = |i: usize| data["rcp_light_symbol_in"].get(i).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0);
    (v(0).unwrap_or(3.0), v(1).unwrap_or(24.0))
}

/// How far `p` is from the nearest face of its level's walls that reach `min_top` (drawing
/// units: a wall under a window or a half wall holds no ceiling-height device), sheet units;
/// none when its level has no such wall built.
fn wall_face_gap(pieces: &[HostPiece], level: &str, p: Vec2, min_top: f64) -> Option<f64> {
    pieces
        .iter()
        .filter(|w| w.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level)) && w.z1 >= min_top)
        .filter_map(|w| {
            let ab = w.b - w.a;
            let len = ab.len();
            if !len.is_finite() || len <= 1e-9 {
                return None;
            }
            let u = ab * (1.0 / len);
            let t = ((p - w.a).x * u.x + (p - w.a).y * u.y).clamp(0.0, len);
            let gap = ((w.a + u * t).dist(p) - w.half).max(0.0);
            gap.is_finite().then_some(gap)
        })
        .min_by(f64::total_cmp)
}

/// A built ceiling (a room's, a reflected ceiling plan's area): its level, plan extent, underside,
/// and the plan triangles of its faces (what it covers: a room's outline, not its extent's box,
/// which takes in a corner of the next room).
pub(crate) struct BuiltCeiling {
    /// The ceiling element.
    handle: Handle,
    level: Option<String>,
    bounds: Bounds2,
    z: f64,
    tris: Vec<[Vec2; 3]>,
    area: f64,
    /// Its ceiling type as built (`type:`, a grid's `ceiling_type:`), when one is known.
    ty: Option<String>,
    /// A suspended ceiling's grid (made as `grid`), not the ceiling it hangs in.
    grid: bool,
}

impl BuiltCeiling {
    /// The ceiling element.
    pub(crate) fn handle(&self) -> Handle {
        self.handle
    }

    /// The level it was built on (none: not known).
    pub(crate) fn level(&self) -> Option<&str> {
        self.level.as_deref()
    }

    /// Whether it covers plan point `p`.
    pub(crate) fn covers_at(&self, p: Vec2) -> bool {
        self.covers(p)
    }

    /// Its underside (drawing units) and plan area.
    pub(crate) fn z_and_area(&self) -> (f64, f64) {
        (self.z, self.area)
    }

    /// Its ceiling type as built, when known.
    pub(crate) fn ceiling_type(&self) -> Option<&str> {
        self.ty.as_deref()
    }

    /// Whether it is a suspended ceiling's grid.
    pub(crate) fn is_grid(&self) -> bool {
        self.grid
    }

    fn covers(&self, p: Vec2) -> bool {
        let side = |a: Vec2, b: Vec2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        self.bounds.contains(p)
            && self.tris.iter().any(|[a, b, c]| {
                let (s1, s2, s3) = (side(*a, *b), side(*b, *c), side(*c, *a));
                (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
            })
    }
}

/// The underside of the smallest built ceiling of `level` over `p` (sheet units), inches over
/// the floor at `floor` (drawing units): one that low is a soffit's or a cabinet's, not a room's
/// ceiling, so it is passed over below 6'.
pub(crate) fn ceiling_over(ceilings: &[BuiltCeiling], level: &str, p: Vec2, floor: f64, upf: f64) -> Option<f64> {
    ceilings
        .iter()
        .filter(|c| c.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level)) && c.covers(p))
        .min_by(|a, b| a.area.total_cmp(&b.area))
        .map(|c| (c.z - floor) / upf * 12.0)
        .filter(|inches| inches.is_finite() && *inches > 72.0)
}

/// Faces of one ceiling looked at, at most.
const MAX_CEILING_FACES: usize = 20_000;

/// The built ceilings (rooms', the reflected ceiling plans').
pub(crate) fn built_ceilings(d: &Drawing) -> Vec<BuiltCeiling> {
    built_ceilings_at(d, false)
}

/// [`built_ceilings`] where the plans draw them: a stacked level's ceilings moved back onto its
/// sheet, as the spec's plan points are. A ceiling grid's bars are no ceiling of their own (the
/// ceiling they hang in is).
pub(crate) fn built_ceilings_on_plans(d: &Drawing) -> Vec<BuiltCeiling> {
    built_ceilings_at(d, true)
}

/// [`built_ceilings_on_plans`] with the ceiling grids kept (each [`BuiltCeiling::is_grid`]): what
/// covers a plan point and of what kind (Q6562: a box over a grid is reached through its tiles).
pub(crate) fn built_ceilings_with_grids_on_plans(d: &Drawing) -> Vec<BuiltCeiling> {
    built_ceilings_where(d, true, true)
}

fn built_ceilings_at(d: &Drawing, on_plans: bool) -> Vec<BuiltCeiling> {
    built_ceilings_where(d, on_plans, !on_plans)
}

fn built_ceilings_where(d: &Drawing, on_plans: bool, grids: bool) -> Vec<BuiltCeiling> {
    d.model
        .iter()
        .filter(|e| super::elemprops::element_kind(e) == Some(Kind::Ceiling))
        .filter(|e| grids || super::wallgen::made_as(e).as_deref() != Some("grid"))
        .filter_map(|e| {
            let grid = super::wallgen::made_as(e).as_deref() == Some("grid");
            let ty = super::bimlook::made_tag(e, "type")
                .or_else(|| super::bimlook::made_tag(e, "ceiling_type"))
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            let (bounds, z, _) = extent(d, e)?;
            if bounds.is_empty() || !z.is_finite() {
                return None;
            }
            let back = if on_plans { super::bspec::stacked_by(e) } else { Vec2::ZERO };
            let bounds = Bounds2::from_points([bounds.min - back, bounds.max - back]);
            let EntityKind::Mesh(m) = &e.kind else {
                // Not a mesh: its extent is what it covers.
                let [a, c] = [bounds.min, bounds.max];
                let (b, dd) = (Vec2::new(c.x, a.y), Vec2::new(a.x, c.y));
                return Some(BuiltCeiling {
                    handle: e.handle,
                    level: super::bspec::made_level(e),
                    bounds,
                    z,
                    tris: vec![[a, b, c], [a, c, dd]],
                    area: bounds.width() * bounds.height(),
                    ty,
                    grid,
                });
            };
            let at = |i: &u32| m.vertices.get(usize::try_from(*i).ok()?).map(|v| Vec2::new(v.x, v.y) - back);
            let mut tris = Vec::new();
            for f in m.faces.iter().take(MAX_CEILING_FACES) {
                let pts: Vec<Vec2> = f.v.iter().filter_map(at).collect();
                if let Some(first) = pts.first() {
                    for w in pts.iter().skip(1).collect::<Vec<_>>().windows(2) {
                        if let [b, c] = w {
                            tris.push([*first, **b, **c]);
                        }
                    }
                }
            }
            let area = tris.iter().map(|[a, b, c]| ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() / 2.0).sum::<f64>();
            (area > 0.0).then(|| BuiltCeiling { handle: e.handle, level: super::bspec::made_level(e), bounds, z, tris, area, ty, grid })
        })
        .take(MAX_ELEMENTS)
        .collect()
}

/// The devices the build hung at the ceiling by the rule (no document gives their height: `at the
/// ceiling over it`, `at its level's ceiling`) set at the ceiling over them as it stands now: a
/// room numbered after the build (from the same room on another floor, another trade's plan)
/// takes its spec room's ceiling then, and its lights go up or down to it. How many moved.
pub(crate) fn reseat_ceiling_devices(d: &mut Drawing, sp: &BuildingSpec) -> usize {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let ceilings = built_ceilings(d);
    if ceilings.is_empty() {
        return 0;
    }
    // Each room element's ceiling, by its level and number, for a device in a part of its room no
    // built ceiling covers (a closet or alcove the trace left out).
    let room_ceiling: HashMap<(String, String), f64> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
        .filter_map(|e| {
            let level = super::bspec::made_level(e)?.trim().to_ascii_uppercase();
            // Its number as corrected (Q6593).
            let number = super::bspec::room_value(e, "number")?.to_ascii_uppercase();
            let ft = super::bimlook::made_tag(e, "ceiling_ft")?.parse::<f64>().ok().filter(|v| v.is_finite())?;
            Some(((level, number), ft))
        })
        .take(MAX_ELEMENTS)
        .collect();
    let mut moves: Vec<(Handle, f64, f64, Prop, &'static str)> = Vec::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("device")).take(MAX_ELEMENTS) {
        let ps = props::read(&e.common.xdata);
        if ps.get("mount_height_from").map(Prop::text).as_deref() != Some("ceiling") {
            continue;
        }
        let Some(level) = super::bspec::made_level(e).and_then(|l| sp.level(&l)) else { continue };
        let Some((b, z0, z1)) = extent(d, e) else { continue };
        let floor = level.elevation_ft * upf;
        let in_room = || {
            let room = ps.get(key::ROOM).map(Prop::text)?.trim().to_ascii_uppercase();
            room_ceiling.get(&(level.name.trim().to_ascii_uppercase(), room)).map(|ft| ft * 12.0).filter(|i| *i > 72.0)
        };
        let Some((inches, over)) = ceiling_over(&ceilings, &level.name, b.center(), floor, upf)
            .map(|i| (i, "at the ceiling over it"))
            .or_else(|| in_room().map(|i| (i, "at its room's ceiling")))
        else {
            continue;
        };
        let dz = floor + inches / 12.0 * upf - z1;
        if dz.is_finite() && dz.abs() > 0.25 / 12.0 * upf {
            let c = b.center() - super::bspec::stacked_by(e);
            moves.push((e.handle, dz, inches, location_prop(c.x, c.y, (z0 + z1) / 2.0 + dz, upf), over));
        }
    }
    let mut moved = 0;
    for (h, dz, inches, location, over) in moves {
        let Some(e) = d.model.get(h) else { continue };
        let mut store = props::read(&e.common.xdata);
        if let Some(old) = store.get(key::MOUNT_HEIGHT).cloned() {
            let what =
                old.source.doc.as_deref().and_then(|t| t.split(':').next()).map(str::trim).filter(|w| !w.is_empty()).unwrap_or("a ceiling device");
            let src = Source::from_doc(old.source.kind, &format!("{what}: {over}"));
            store.set(key::MOUNT_HEIGHT, Prop { value: json!(round2(inches)), source: src.clone(), ..old });
            store.set("offset", Prop::new(round2(inches / 12.0), src).with_unit("ft"));
        }
        store.set("location", location);
        if lift_with(d, h, dz, &store) {
            moved += 1;
        }
    }
    moved
}

/// Set device `h` `dz` up or down (drawing units) with its properties `store`.
fn lift_with(d: &mut Drawing, h: Handle, dz: f64, store: &Props) -> bool {
    let Some(e) = d.model.get(h) else { return false };
    let x = props::write(&e.common.xdata, store);
    d.modify_entity(h, |e| {
        if let EntityKind::Mesh(m) = &mut e.kind {
            for v in &mut m.vertices {
                v.z += dz;
            }
        }
        e.common.xdata = x.into();
    })
    .is_ok()
}

/// A device or light hung at a ceiling set `dz` up or down with that ceiling (Q6806): its body,
/// its height (`inches` to its top over its floor), offset and location. The height it had is
/// kept beside as `design:mount_height` (once: the documents' value, not an earlier move's), and
/// the new one cites `why`. Whether it moved.
pub(crate) fn lift_ceiling_device(d: &mut Drawing, h: Handle, dz: f64, inches: f64, upf: f64, why: &str) -> bool {
    let Some(e) = d.model.get(h) else { return false };
    let Some((b, z0, z1)) = extent(d, e) else { return false };
    if !dz.is_finite() || !inches.is_finite() || !upf.is_finite() || upf <= 0.0 || (z1 - z0) < 0.0 {
        return false;
    }
    let mut store = props::read(&e.common.xdata);
    let src = Source::from_doc(SourceKind::Rule, why);
    match store.get(key::MOUNT_HEIGHT).cloned() {
        Some(old) => {
            if store.get("design:mount_height").is_none() {
                store.set("design:mount_height", old.clone());
            }
            let note = old.note.clone().unwrap_or_else(|| "measured to its top".into());
            store.set(key::MOUNT_HEIGHT, Prop { value: json!(round2(inches)), source: src.clone(), note: Some(note), ..old });
        }
        None => {
            store.set(key::MOUNT_HEIGHT, Prop::new(round2(inches), src.clone()).with_unit("in").with_note("measured to its top"));
        }
    }
    if store.get("offset").is_some() {
        store.set("offset", Prop::new(round2(inches / 12.0), src).with_unit("ft"));
    }
    let c = b.center() - super::bspec::stacked_by(e);
    store.set("location", location_prop(c.x, c.y, (z0 + z1) / 2.0 + dz, upf));
    lift_with(d, h, dz, &store)
}

/// A device element a note puts in the ceiling (a keynote's ceiling-mounted box that is the
/// plan's junction box) moved up there: its top at the underside of the built ceiling over it,
/// else its level's ceiling; its mounting and height say so, with `why` as the source. Off the
/// wall it was set in. Whether it moved.
pub(crate) fn hang_at_ceiling(d: &mut Drawing, sp: &BuildingSpec, h: Handle, why: &str) -> bool {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let Some(e) = d.model.get(h) else { return false };
    let Some(level) = super::bspec::made_level(e).and_then(|l| sp.level(&l)) else { return false };
    let Some((b, z0, z1)) = extent(d, e) else { return false };
    let floor = level.elevation_ft * upf;
    let ceilings = built_ceilings(d);
    let (inches, from) = match ceiling_over(&ceilings, &level.name, b.center(), floor, upf) {
        Some(i) => (i, "at the ceiling over it"),
        None if level.ceiling_ft.is_finite() && level.ceiling_ft > 6.0 => (level.ceiling_ft * 12.0, "at its level's ceiling"),
        None => return false,
    };
    let dz = floor + inches / 12.0 * upf - z1;
    // Already there (its note made it a ceiling device when it was placed): nothing moves.
    if !dz.is_finite() || dz.abs() <= 0.25 / 12.0 * upf || (z1 - z0) <= 0.0 {
        return false;
    }
    let mut store = props::read(&e.common.xdata);
    let src = Source::from_doc(SourceKind::Note, why);
    store.set(key::MOUNT_HEIGHT, Prop::new(round2(inches), src.clone()).with_unit("in").with_note(&format!("measured to its top; {from}")));
    store.set(key::MOUNT_DATUM, Prop::new("top", src.clone()).with_note("what its height is measured to on it"));
    store.set("mount_height_from", Prop::new("ceiling", Source::computed()));
    store.set(key::MOUNTING, Prop::new("ceiling", src.clone()));
    store.set("offset", Prop::new(round2(inches / 12.0), src).with_unit("ft"));
    for k in [key::HOST_WALL, "host_face", "face_normal"] {
        store.remove(k);
    }
    let c = b.center() - super::bspec::stacked_by(e);
    store.set("location", location_prop(c.x, c.y, (z0 + z1) / 2.0 + dz, upf));
    let x = props::write(&e.common.xdata, &store);
    d.modify_entity(h, |e| {
        if let EntityKind::Mesh(m) = &mut e.kind {
            for v in &mut m.vertices {
                v.z += dz;
            }
        }
        e.common.xdata = x.into();
    })
    .is_ok()
}

/// A device's mounting height, where it came from (a step of the documents' order, the source
/// for its record) and what it is measured to.
struct Chosen {
    inches: f64,
    from: &'static str,
    source: SourceKind,
    doc: String,
    datum: super::mountlist::Datum,
}

/// The rules data the build falls back on: the usual mounting heights of the kinds of device no
/// document gives one for (`defaults`, each marked a default), and the words that say a plumbing
/// fixture stands on the floor.
const MOUNT_RULES: &str = include_str!("mount_defaults.json");

/// The rules data's default for `kind` (spaces or underscores), else a receptacle's.
/// The rules data's kind (`mount_defaults.json`) of a luminaire built into casework or millwork.
const CASEWORK_LUMINAIRE: &str = "casework luminaire";

fn rules_default(kind: &str, fixture_words: &str) -> (f64, super::mountlist::Datum, String) {
    let data: Value = serde_json::from_str(MOUNT_RULES).unwrap_or_default();
    let rows: Vec<Value> = data["defaults"].as_array().cloned().unwrap_or_default();
    let k = kind.replace('_', " ").to_ascii_lowercase();
    let words = fixture_words.to_ascii_uppercase();
    let row = rows
        .iter()
        .filter(|r| r[key::KIND].as_str().is_some_and(|x| x.eq_ignore_ascii_case(&k)))
        .find(|r| r["words"].as_array().is_none_or(|ws| ws.iter().filter_map(Value::as_str).any(|w| words.contains(w))))
        .or_else(|| rows.iter().find(|r| r[key::KIND].as_str() == Some("device")));
    let inches = row.and_then(|r| r["inches"].as_f64()).filter(|z| z.is_finite()).unwrap_or(18.0);
    let datum = super::mountlist::Datum::parse(row.and_then(|r| r["to"].as_str()).unwrap_or("centre"));
    let why = row.and_then(|r| r["why"].as_str()).unwrap_or("the usual height of a device").to_string();
    (inches, datum, why)
}

/// A wall piece standing at some height, as a centreline and half its thickness (sheet units,
/// where the plans draw it), and its bottom and top (drawing units).
#[derive(Clone, Debug)]
struct HostPiece {
    wall: Handle,
    level: Option<String>,
    a: Vec2,
    b: Vec2,
    half: f64,
    z0: f64,
    z1: f64,
}

/// The built walls' pieces ([`super::validate::wall_pieces`]) as centrelines with their heights:
/// a wall over a door is a piece from the head up, a wall under a window one to the sill. On the
/// sheet where its level's plan is drawn (a stacked level's walls moved back).
fn host_pieces(d: &Drawing, upf: f64) -> Vec<HostPiece> {
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_ELEMENTS) {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let off = super::bspec::stacked_by(e);
        let level = super::bspec::made_level(e);
        for p in super::validate::wall_pieces(m) {
            let ft: Vec<[f64; 2]> = p.outline.iter().map(|q| [(q.x - off.x) / upf, (q.y - off.y) / upf]).collect();
            let Ok(lines) = super::validate::footprint_centrelines(&ft) else { continue };
            for (a, b, thick) in lines {
                out.push(HostPiece {
                    wall: e.handle,
                    level: level.clone(),
                    a: Vec2::new(a[0] * upf, a[1] * upf),
                    b: Vec2::new(b[0] * upf, b[1] * upf),
                    half: thick * upf / 2.0,
                    z0: p.z0,
                    z1: p.z1,
                });
            }
        }
        if out.len() >= MAX_ELEMENTS {
            break;
        }
    }
    out
}

/// Where a wall device goes: its wall piece, how far along it the point across from it is, the
/// wall's direction, the left-hand normal, and how far the read point is left of the centreline
/// (negative: right).
#[derive(Clone, Copy)]
struct Across<'a> {
    piece: &'a HostPiece,
    t: f64,
    u: Vec2,
    n: Vec2,
    side_off: f64,
}

/// How far `p` is from a wall piece's body, a rectangle (its centreline `len` long, `half` each
/// side): `t_raw` how far along the centreline its foot is, `side_off` how far it is off it. 0 or
/// less inside. A wall is square-ended: a piece that dies into another wall reaches no further
/// than its end, never round its end into the room past the other wall's face.
fn off_body(t_raw: f64, len: f64, side_off: f64, half: f64) -> f64 {
    let past_end = (-t_raw).max(t_raw - len).max(0.0);
    let out = side_off.abs() - half;
    if past_end <= 0.0 { out } else { out.max(0.0).hypot(past_end) }
}

/// The room a wall device's symbol was read in (a traced room's outline holds it), for the wall it
/// is drawn against: the face that wall shows the symbol borders this room.
struct InRoom<'s> {
    sides: &'s Sides,
    room: &'s str,
    /// How far past a face its room is looked for (sheet units).
    probe: f64,
}

/// A symbol whose foot falls past a wall's end by more than this (inches) hangs off that wall's
/// end: it is not drawn against that wall's face.
const PAST_END_IN: f64 = 0.5;
/// How far from a wall's face (inches) a symbol drawn against it stands, at most: a plan symbol's
/// size at the usual plan scales (an eighth-inch plan's 3/16" circle is 18" across).
const SYMBOL_TOUCH_IN: f64 = 12.0;
/// A wall device's box comes no nearer than this (inches) to a wall other than its host (Q6762).
const OTHER_WALL_CLEAR_IN: f64 = 1.0;

/// The wall piece of `level` there at height `z` (drawing units) within `reach` of `p`'s nearer
/// face that a symbol read at `p` is drawn against (Q6762): a point inside a wall's thickness is
/// that wall's (the one whose centreline is nearest); else the nearest face, but never a wall
/// whose face on the symbol's side borders another room than the one `room` says the symbol is in
/// (while one bordering it is in reach), and never a wall whose end the symbol hangs past (its
/// foot off the wall's run by more than [`PAST_END_IN`]) while it stands square in front of
/// another wall's face within [`SYMBOL_TOUCH_IN`]: the line the symbol is drawn on, not the
/// nearest corner of a stub wall beside it. Distances are to each piece's square-ended body
/// ([`off_body`]).
#[allow(clippy::too_many_arguments)]
fn across<'a>(pieces: &'a [HostPiece], level: &str, p: Vec2, z: f64, reach: f64, slack: f64, inch: f64, room: Option<&InRoom>) -> Option<Across<'a>> {
    // Each piece in reach: how far off its body, how far past its run, whether its face on the
    // symbol's side borders another room.
    let mut inside: Option<(f64, Across<'a>)> = None;
    let mut near: Vec<(f64, f64, bool, Across<'a>)> = Vec::new();
    for w in pieces.iter().filter(|w| w.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level))) {
        if z < w.z0 - slack || z > w.z1 + slack {
            continue;
        }
        let ab = w.b - w.a;
        let len = ab.len();
        if len.is_nan() || len <= 1e-9 {
            continue;
        }
        let u = ab * (1.0 / len);
        let t_raw = (p - w.a).x * u.x + (p - w.a).y * u.y;
        let t = t_raw.clamp(0.0, len);
        let n = Vec2::new(-u.y, u.x);
        let side_off = (p - w.a).x * n.x + (p - w.a).y * n.y;
        let off_face = off_body(t_raw, len, side_off, w.half);
        if !off_face.is_finite() || off_face > reach {
            continue;
        }
        let a = Across { piece: w, t, u, n, side_off };
        if off_face <= 0.0 {
            // Inside a wall: the one whose centreline is nearest.
            if inside.as_ref().is_none_or(|(k, _)| side_off.abs() < *k) {
                inside = Some((side_off.abs(), a));
            }
            continue;
        }
        let past_end = (-t_raw).max(t_raw - len).max(0.0);
        let other_room = room.is_some_and(|r| {
            let probe = w.a + u * t + n * (side_off.signum() * (w.half + r.probe));
            r.sides.at(level, probe).is_some_and(|x| !x.trim().eq_ignore_ascii_case(r.room.trim()))
        });
        near.push((off_face, past_end, other_room, a));
    }
    if let Some((_, a)) = inside {
        return Some(a);
    }
    // A face toward the symbol's own room first (any, when none is).
    let fair = near.iter().any(|c| !c.2);
    let pick = |c: &&(f64, f64, bool, Across<'a>)| !fair || !c.2;
    let nearest = near.iter().filter(pick).min_by(|x, y| x.0.total_cmp(&y.0))?;
    let hangs = nearest.1 > PAST_END_IN * inch;
    let square =
        near.iter().filter(pick).filter(|c| hangs && c.1 <= PAST_END_IN * inch && c.0 <= SYMBOL_TOUCH_IN * inch).min_by(|x, y| x.0.total_cmp(&y.0));
    Some(square.unwrap_or(nearest).3)
}

/// How far a wall device's wall was looked for ([`seat_in`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// A wall within [`HOST_SNAP_FT`] of where it was read.
    Near,
    /// The nearest wall within [`FAR_SNAP_FT`] (marked for review).
    Far,
    /// No wall that close: the nearest face of the room its symbol is drawn in ([`ON_FACE_RULE`]).
    Room,
    /// Drawn in a hoistway or shaft: the face of the shaft's wall outside it ([`ON_FACE_RULE`]).
    Shaft,
}

/// Where a wall device sits: in `wall`, its box's middle (sheet units), the wall's direction, the
/// face's outward direction (toward the room it serves), how far its face is from where it was
/// read, how its side was chosen, and how far its wall was looked for.
#[derive(Clone, Copy)]
struct Seat {
    wall: Handle,
    centre: Vec2,
    along: Vec2,
    out: Vec2,
    moved: f64,
    side_why: &'static str,
    reach: Reach,
}

impl Seat {
    /// Its host wall, face and placement, as the build records them.
    fn store(&self, store: &mut Props, upf: f64) {
        store.set(key::HOST_WALL, Prop::new(self.wall.hex(), Source::computed()).with_note(HOST_NOTE));
        store.set(
            "face_normal",
            Prop::new(format!("{:.3},{:.3}", self.out.x, self.out.y), Source::computed())
                .with_note("the face's outward direction (plan): toward its room"),
        );
        // Its named face (`1201/S`) is given by bim.layout.rehost, once the rooms are traced.
        store.remove("host_face");
        let side_said = match self.side_why {
            "circuit" => "the side its circuit's other devices are on",
            "left" => "its symbol on the wall's centreline, nothing else said a side",
            "lean" => "the side its symbol leans to off the wall's centreline, nothing else said a side",
            "room" => "the side of the room its documents put it in; past its symbol's side is no room",
            "occupied" => "the side a room or corridor is on; nothing stands past its other face",
            "shaft" => "the side outside the hoistway or shaft its symbol is drawn in",
            _ => "the side its symbol is drawn on",
        };
        let moved = super::walltypes::frac(self.moved / upf * 12.0);
        let text = match self.reach {
            Reach::Near => format!("in its wall, its face flush with the wall's face ({side_said}), {moved} from where its symbol was read"),
            Reach::Far => format!(
                "review: in the nearest wall, its face flush with the wall's face ({side_said}), {moved} from where its symbol was read (more than 3')"
            ),
            Reach::Room => format!(
                "review: no wall within 6' of where its symbol was read: on the nearest face of the room its symbol is drawn in, its face flush with the wall's face, {moved} from its symbol ({ON_FACE_RULE})"
            ),
            Reach::Shaft => format!(
                "review: its symbol is drawn in a hoistway or shaft: on the face of the shaft's wall outside it (never set inside the shaft), {moved} from its symbol ({ON_FACE_RULE})"
            ),
        };
        store.set("placement", Prop::new(text, Source::computed()));
    }
}

/// What stands past a wall's faces, for the side a device serves, where each level's plan is drawn
/// (a stacked level's moved back): the built rooms (by their numbers, else names) and the plans'
/// corridors, stairs and hoistways.
#[derive(Default)]
struct Sides {
    rooms: Vec<(String, String, Vec<Vec2>, Bounds2)>,
    circulation: Vec<(String, String, Vec<[[f64; 2]; 2]>)>,
    /// The hoistways the plans trace (level, name), for [`Sides::shaft_at`].
    shafts: Vec<(String, String)>,
}

impl Sides {
    fn of(d: &Drawing, sp: &BuildingSpec) -> Self {
        let rooms = super::bspec::room_elements(d)
            .into_iter()
            .filter(|r| r.outline.len() >= 3)
            .map(|r| {
                let off = d.model.get(r.handle).map_or(Vec2::ZERO, |e| super::bspec::stacked_by(e));
                let outline: Vec<Vec2> = r.outline.iter().map(|v| *v - off).collect();
                (r.level.to_ascii_lowercase(), room_label(r.number.as_deref(), &r.name), outline.clone(), Bounds2::from_points(outline))
            })
            .collect();
        let circulation = sp
            .circulation
            .iter()
            .filter(|c| !c.name.trim().is_empty())
            .map(|c| (c.level.to_ascii_lowercase(), c.name.trim().to_string(), c.rects.clone()))
            .collect();
        let shafts = sp
            .circulation
            .iter()
            .filter(|c| c.kind == cadaddy_walk3d::CirculationKind::Hoistway && !c.name.trim().is_empty())
            .map(|c| (c.level.to_ascii_lowercase(), c.name.trim().to_string()))
            .collect();
        Sides { rooms, circulation, shafts }
    }

    /// The hoistway or shaft of `level` at `p`, by its name: a hoistway the plans trace, or a room
    /// or space named one ([`ON_FACE_RULE`]'s words).
    fn shaft_at(&self, level: &str, p: Vec2) -> Option<&str> {
        let name = self.at(level, p)?;
        let lv = level.to_ascii_lowercase();
        (self.shafts.iter().any(|(l, n)| *l == lv && n.eq_ignore_ascii_case(name.trim())) || on_face().shaft_name(name)).then_some(name)
    }

    /// The room, else the corridor, stair or hoistway, of `level` at `p`.
    fn at(&self, level: &str, p: Vec2) -> Option<&str> {
        let lv = level.to_ascii_lowercase();
        self.rooms
            .iter()
            .find(|(l, _, o, b)| *l == lv && b.contains(p) && cadaddy_geom::point_in_polygon(o, p))
            .map(|(_, n, _, _)| n.as_str())
            .or_else(|| {
                self.circulation
                    .iter()
                    .find(|(l, _, rects)| *l == lv && rects.iter().any(|[a, b]| p.x >= a[0] && p.x <= b[0] && p.y >= a[1] && p.y <= b[1]))
                    .map(|(_, n, _)| n.as_str())
            })
    }
}

/// A wall device further than this from any wall (feet) stays where it was read, for review; one
/// between [`HOST_SNAP_FT`] and this goes in the nearest wall, marked for review.
const FAR_SNAP_FT: f64 = 6.0;

/// The trade practice rule a wall device whose symbol stands off every wall face follows (Q6957,
/// `tradepractice.json`): its back on the nearest face of the room its symbol is drawn in, never
/// in the room's air or inside a hoistway.
pub(crate) const ON_FACE_RULE: &str = "E-WALL-DEVICE-ON-FACE";
/// Faces looked at, nearest first, for one that a symbol sees ([`face_toward`]).
const MAX_FACE_TRIES: usize = 64;

/// The numbers and words of [`ON_FACE_RULE`].
struct OnFace {
    /// How far from its symbol (feet) a face of its room is looked for once no wall is within
    /// [`FAR_SNAP_FT`].
    room_reach_ft: f64,
    /// A device set further than this from its symbol (inches) is reported.
    report_in: f64,
    /// One set further than this (inches: its symbol was not drawn against the wall) is marked
    /// unsure, its symbol's place kept beside its own.
    unsure_in: f64,
    /// Kinds (lower case, spaces) on a wall by their type when no document gives a mounting.
    kinds: Vec<String>,
    /// Words of a room's or space's name that make it a hoistway or shaft, and words that make it
    /// something else (its lobby, its machine room).
    shaft_words: Vec<String>,
    shaft_except_words: Vec<String>,
}

fn on_face() -> &'static OnFace {
    static R: std::sync::OnceLock<OnFace> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let v = super::provenance::rule_data(ON_FACE_RULE);
        let words = |k: &str| -> Vec<String> {
            v[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(|w| w.trim().to_ascii_uppercase()).filter(|w| !w.is_empty()).collect()
        };
        let num = |k: &str, or: f64| v[k].as_f64().filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(or);
        OnFace {
            room_reach_ft: num("room_reach_ft", 10.0),
            report_in: num("report_in", 4.0),
            unsure_in: num("unsure_in", 12.0),
            kinds: words("kinds").into_iter().map(|k| k.to_ascii_lowercase().replace('_', " ")).collect(),
            shaft_words: words("shaft_words"),
            shaft_except_words: words("shaft_except_words"),
        }
    })
}

impl OnFace {
    /// Whether a device of one of these kinds (spaces or underscores) is on a wall by its type.
    fn wall_kind(&self, kinds: &[&str]) -> bool {
        kinds.iter().map(|k| k.trim().to_ascii_lowercase().replace('_', " ")).any(|k| self.kinds.contains(&k))
    }

    /// Whether a room or space named `name` is a hoistway or shaft (by whole words).
    fn shaft_name(&self, name: &str) -> bool {
        let up = name.to_ascii_uppercase();
        let has = |words: &[String]| up.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| !t.is_empty() && words.iter().any(|w| w == t));
        has(&self.shaft_words) && !has(&self.shaft_except_words)
    }
}

/// Whether the segment from `p` to `q` runs through wall piece `w`'s body.
fn crosses(w: &HostPiece, p: Vec2, q: Vec2) -> bool {
    let ab = w.b - w.a;
    let len = ab.len();
    if !(len.is_finite() && len > 1e-9) {
        return false;
    }
    let u = ab * (1.0 / len);
    let n = Vec2::new(-u.y, u.x);
    let local = |v: Vec2| ((v - w.a).x * u.x + (v - w.a).y * u.y, (v - w.a).x * n.x + (v - w.a).y * n.y);
    let (p0, p1) = (local(p), local(q));
    // The part of the segment inside the body's rectangle (along 0..len, across -half..half).
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (from, step, lo, hi) in [(p0.0, p1.0 - p0.0, 0.0, len), (p0.1, p1.1 - p0.1, -w.half, w.half)] {
        if step.abs() < 1e-12 {
            if from < lo || from > hi {
                return false;
            }
            continue;
        }
        let (a, b) = ((lo - from) / step, (hi - from) / step);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
        if t0 > t1 {
            return false;
        }
    }
    t1 - t0 > 1e-9
}

/// The nearest face of `level`'s wall pieces there at height `z` within `reach` of `p` (sheet
/// units) that `takes` (the points just past the face toward `p` and past the other face), whose
/// foot is on the piece's run and which `p` sees: no other wall's body between them (so never a
/// face through a wall, or past a door opening into another room).
#[allow(clippy::too_many_arguments)]
fn face_toward<'a>(
    pieces: &'a [HostPiece],
    level: &str,
    p: Vec2,
    z: f64,
    reach: f64,
    slack: f64,
    probe: f64,
    takes: &dyn Fn(Vec2, Vec2) -> bool,
) -> Option<Across<'a>> {
    let here: Vec<&HostPiece> = pieces
        .iter()
        .filter(|w| w.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level)) && z >= w.z0 - slack && z <= w.z1 + slack)
        .collect();
    let mut found: Vec<(f64, Across<'a>, Vec2)> = Vec::new();
    for w in &here {
        let ab = w.b - w.a;
        let len = ab.len();
        if !(len.is_finite() && len > 1e-9) {
            continue;
        }
        let u = ab * (1.0 / len);
        let n = Vec2::new(-u.y, u.x);
        let t = (p - w.a).x * u.x + (p - w.a).y * u.y;
        let side_off = (p - w.a).x * n.x + (p - w.a).y * n.y;
        let off = side_off.abs() - w.half;
        if !(t.is_finite() && off.is_finite()) || t < 0.0 || t > len || off <= 0.0 || off > reach {
            continue;
        }
        let s = side_off.signum();
        let foot = w.a + u * t;
        if !takes(foot + n * (s * (w.half + probe)), foot + n * (-s * (w.half + probe))) {
            continue;
        }
        found.push((off, Across { piece: w, t, u, n, side_off }, foot + n * (s * w.half)));
    }
    found.sort_by(|x, y| x.0.total_cmp(&y.0));
    found
        .into_iter()
        .take(MAX_FACE_TRIES)
        .find(|(off, a, face)| {
            // Short of the face by a little: a wall meeting it there doesn't hide it.
            let end = *face + (p - *face) * (slack.min(*off / 2.0) / off.max(1e-9));
            !here.iter().any(|o| o.wall != a.piece.wall && crosses(o, p, end))
        })
        .map(|(_, a, _)| a)
}

/// [`seat_in`] with nothing more allowed (the tests' way in).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn seat(
    pieces: &[HostPiece],
    level: &str,
    p: Vec2,
    zc: f64,
    others: &[Vec2],
    upf: f64,
    far_ok: bool,
    serves: Option<(&Sides, Option<&str>)>,
) -> Option<Seat> {
    seat_in(pieces, level, p, zc, others, upf, far_ok, serves, Within { room: false, shaft: false })
}

/// What [`seat_in`] may do beyond the walls near its symbol.
#[derive(Clone, Copy, Default)]
struct Within {
    /// A device that is only ever on a wall (its documents mount it on one, or its kind is on a
    /// wall by its type): with no wall within [`FAR_SNAP_FT`], on the nearest face of the room its
    /// symbol is drawn in that it sees ([`ON_FACE_RULE`]). (A receptacle drawn out in a room may
    /// be a floor box or a furniture feed: it stays, for review.)
    room: bool,
    /// The documents put it in a hoistway (its pit, its top, Q6615): it stays on the shaft's
    /// inside face where its symbol is drawn.
    shaft: bool,
}

/// Seat a wall device read at `p` (sheet units), its box's middle `zc` high (drawing units), in
/// the wall piece of `level` there at that height its symbol is drawn against ([`across`]): along
/// the wall where it was read (its box within the piece, clear of every other wall), its face
/// flush with the face of the side it serves — its symbol's side; on the centreline, the side
/// most of `others` (its circuit's other devices) are on, else the side its symbol leans to (a
/// mirrored unit's lean is mirrored with it), else the wall's left. A wall within
/// [`HOST_SNAP_FT`] first, else within [`FAR_SNAP_FT`] (marked) when `far_ok` (a kind that is
/// always on a wall: a receptacle, a switch; not a device of no known kind, which may stand in
/// the room), else, for a device only ever on a wall, on the nearest face of the room its symbol is
/// drawn in that it sees (`within.room`, [`ON_FACE_RULE`]); none: not seated. A symbol drawn in a
/// hoistway or shaft is set on the face of the shaft's wall outside it, unless its documents put
/// it in the shaft (`within.shaft`).
#[allow(clippy::too_many_arguments)]
fn seat_in(
    pieces: &[HostPiece],
    level: &str,
    p: Vec2,
    zc: f64,
    others: &[Vec2],
    upf: f64,
    far_ok: bool,
    serves: Option<(&Sides, Option<&str>)>,
    within: Within,
) -> Option<Seat> {
    let slack = PIECE_SLACK_IN / 12.0 * upf;
    let inch = upf / 12.0;
    let probe = FACE_PROBE_FT * upf;
    let rule = on_face();
    let room_reach = rule.room_reach_ft * upf;
    // The room its symbol was read in (Q6762): the wall it is drawn against borders it, and the
    // face it serves looks into it.
    let symbol_room = serves.and_then(|(sides, _)| sides.at(level, p));
    let in_room = serves.zip(symbol_room).map(|((sides, _), room)| InRoom { sides, room, probe });
    // Drawn in a hoistway or shaft (Q6957): the nearest wall of the shaft with a room or space
    // past it that is no shaft (its lobby, the room by it), on that outside face.
    let shaft = serves.filter(|_| !within.shaft).and_then(|(sides, _)| Some((sides, sides.shaft_at(level, p)?)));
    let outside = shaft.and_then(|(sides, name)| {
        let takes = |near: Vec2, far: Vec2| {
            sides.at(level, near).is_some_and(|x| x.eq_ignore_ascii_case(name))
                && sides.at(level, far).is_some()
                && sides.shaft_at(level, far).is_none()
        };
        face_toward(pieces, level, p, zc, room_reach, slack, probe, &takes)
    });
    let (a, reach) = match outside {
        Some(a) => (a, Reach::Shaft),
        None => match across(pieces, level, p, zc, HOST_SNAP_FT * upf, slack, inch, in_room.as_ref()) {
            Some(a) => (a, Reach::Near),
            None if far_ok => match across(pieces, level, p, zc, FAR_SNAP_FT * upf, slack, inch, in_room.as_ref()) {
                Some(a) => (a, Reach::Far),
                // No wall that close: the nearest face of the room its symbol is drawn in that
                // it sees (Q6957), never one through a wall or a door into another room.
                None => {
                    let r = in_room.as_ref().filter(|_| within.room)?;
                    let takes = |near: Vec2, _: Vec2| r.sides.at(level, near).is_some_and(|x| x.trim().eq_ignore_ascii_case(r.room.trim()));
                    (face_toward(pieces, level, p, zc, room_reach, slack, probe, &takes)?, Reach::Room)
                }
            },
            None => return None,
        },
    };
    let (w, l) = (BOX_IN[0] * upf / 12.0, BOX_IN[1] * upf / 12.0);
    let band = CENTRE_BAND * a.piece.half;
    let (side, side_why) = if reach == Reach::Shaft {
        // Outside the shaft: away from its symbol.
        (-a.side_off.signum(), "shaft")
    } else if a.side_off.abs() > band {
        (a.side_off.signum(), "symbol")
    } else {
        let votes: f64 = others
            .iter()
            .map(|q| {
                let s = (*q - a.piece.a).x * a.n.x + (*q - a.piece.a).y * a.n.y;
                if s.abs() > a.piece.half { s.signum() } else { 0.0 }
            })
            .sum();
        if votes != 0.0 {
            (votes.signum(), "circuit")
        } else if a.side_off.abs() > LEAN_EPS_IN * inch {
            // The wall's left is whichever way its centreline happens to run, the other face in a
            // mirrored unit: the side the symbol leans to is mirrored with it.
            (a.side_off.signum(), "lean")
        } else {
            (1.0, "left")
        }
    };
    // The room the documents put it in (a typical room's plan it was stamped from) is past the
    // other face, and nothing is past this one (its symbol fell outside the room, or on the line):
    // it faces that room.
    // Nothing said its side for sure (it is on the centreline, its symbol inside the wall's
    // thickness, or only its circuit's other devices said) and nothing stands past that face (the
    // outside, a shaft) while a room, corridor or stair is past the other one (Q6387): it faces
    // that space, as the field sets a box to serve the room it is in.
    // Its symbol drawn in a traced room on that side: that room is past this face (Q6762), it
    // never turns away from it.
    let (side, side_why) = match serves {
        _ if reach == Reach::Shaft => (side, side_why),
        Some((sides, room)) => {
            let probe = |s: f64| a.piece.a + a.u * a.t + a.n * (s * (a.piece.half + FACE_PROBE_FT * upf));
            let here = sides.at(level, probe(side)).or(symbol_room.filter(|_| side_why == "symbol"));
            let there = sides.at(level, probe(-side));
            let documented = room.map(str::trim).filter(|r| !r.is_empty());
            let is_room = |x: Option<&str>| x.zip(documented).is_some_and(|(x, r)| x.trim().eq_ignore_ascii_case(r));
            let weak = side_why != "symbol" || a.side_off.abs() <= a.piece.half;
            if !is_room(here) && (here.is_none() || side_why != "symbol") && is_room(there) {
                (-side, "room")
            } else if here.is_none() && weak && there.is_some() {
                (-side, "occupied")
            } else {
                (side, side_why)
            }
        }
        None => (side, side_why),
    };
    let len = a.piece.a.dist(a.piece.b);
    // Along the face where it was read, its box within the piece and clear of the stretch of the
    // face another wall is built into (a wall that dies into this one at a corner or a tee).
    let t_along = if len >= l {
        let lines = [side * (a.piece.half - w * 0.05), side * (a.piece.half - w * 0.95)];
        let mut blocked = buried(pieces, a.piece, level, zc, slack, &lines, BURIED_EPS_IN / 12.0 * upf);
        // No nearer than [`OTHER_WALL_CLEAR_IN`] to another wall (Q6762): one standing just off
        // the face (a stub that ends short of it, one meeting it within the noise) blocks too,
        // and every blocked stretch is that much wider.
        let clear = OTHER_WALL_CLEAR_IN * inch;
        blocked.extend(buried(pieces, a.piece, level, zc, slack, &[side * (a.piece.half + clear)], 0.0));
        let blocked: Vec<(f64, f64)> = blocked.into_iter().map(|(x, y)| (x - clear, y + clear)).collect();
        free_spot(a.t, len, l, &blocked)
    } else {
        len / 2.0
    };
    let q = a.piece.a + a.u * t_along;
    let out = a.n * side;
    // The box in the wall, its face on the wall's face.
    let face_at = q + out * a.piece.half;
    let centre = face_at - out * (w / 2.0);
    Some(Seat { wall: a.piece.wall, centre, along: a.u, out, moved: face_at.dist(p), side_why, reach })
}

/// A wall's face is behind a fixture when it is this square to the way the fixture faces (the
/// cosine between the fixture's facing and the face's normal), Q6808.
const SQUARE_BEHIND: f64 = 0.8;
/// How far behind a plumbing fixture's symbol (feet) the wall it backs onto may be.
const BEHIND_FT: f64 = 6.0;

/// The face of `level`'s wall piece at height `z` met first going from `p` the way `back` points
/// (a unit plan direction), square to it ([`SQUARE_BEHIND`]), within `reach`: the piece and how
/// far.
fn wall_behind<'a>(pieces: &'a [HostPiece], level: &str, p: Vec2, back: Vec2, z: f64, reach: f64, slack: f64) -> Option<(&'a HostPiece, f64)> {
    let mut best: Option<(&HostPiece, f64)> = None;
    for w in pieces.iter().filter(|w| w.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level))) {
        if z < w.z0 - slack || z > w.z1 + slack {
            continue;
        }
        let ab = w.b - w.a;
        let len = ab.len();
        if !(len.is_finite() && len > 1e-9) {
            continue;
        }
        let u = ab * (1.0 / len);
        let n = u.perp();
        let dn = back.x * n.x + back.y * n.y;
        if dn.is_nan() || dn.abs() < SQUARE_BEHIND {
            continue;
        }
        let off = (p - w.a).x * n.x + (p - w.a).y * n.y;
        if off.is_nan() || off.abs() <= w.half {
            continue;
        }
        let s = (off.signum() * w.half - off) / dn;
        if !(s.is_finite() && s >= 0.0 && s <= reach) {
            continue;
        }
        let q = p + back * s;
        let t = (q - w.a).x * u.x + (q - w.a).y * u.y;
        if t < -slack || t > len + slack {
            continue;
        }
        if best.is_none_or(|(_, b)| s < b) {
            best = Some((w, s));
        }
    }
    best
}

/// How a plumbing fixture stands on its drawn symbol (Q6808): the way it faces (a unit plan
/// direction from its back into its room), whether the drawing says so, why, and its seat in the
/// wall behind it (none: no wall is).
struct SymbolFace {
    facing: Vec2,
    drawn: bool,
    why: String,
    seat: Option<Seat>,
}

/// A unit plan direction written `x, y`.
fn unit_of(text: &str) -> Option<Vec2> {
    let (x, y) = text.split_once(',')?;
    let v = Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?);
    let l = v.len();
    (v.is_finite() && l.is_finite() && l > 0.5).then(|| v * (1.0 / l))
}

/// A size written `w x d x h` (or with commas), inches; a missing height is 0.
pub(crate) fn size3(text: &str) -> Option<[f64; 3]> {
    let v: Vec<f64> = text.split(['x', 'X', ',']).filter_map(|x| x.trim().parse::<f64>().ok()).collect();
    let ok = |a: &f64| a.is_finite() && *a >= 0.0;
    match v.as_slice() {
        [a, b] if ok(a) && ok(b) => Some([*a, *b, 0.0]),
        [a, b, c] if ok(a) && ok(b) && ok(c) => Some([*a, *b, *c]),
        _ => None,
    }
}

/// The way a plumbing fixture drawn at `p` faces (Q6808): as its symbol draws it (`drawn`: a
/// water closet's tank behind its bowl); else away from the wall its symbol backs onto, looked for
/// along its symbol's own axis that runs out from a wall (`drawn_in`, inches along plan x and y:
/// the long side for a kind deeper than wide, a water closet; else the short side) or, with no
/// shape to go by, either plan axis; the nearest wall face behind wins, not the nearest wall (a
/// corner water closet is as near its side wall). With none behind it, the face its seat found
/// (`seat_out`), else plan y. Its seat is in the wall behind it.
#[allow(clippy::too_many_arguments)]
fn symbol_facing(
    pieces: &[HostPiece],
    level: &str,
    p: Vec2,
    z: f64,
    drawn_in: Option<[f64; 2]>,
    drawn: Option<Vec2>,
    deep: Option<bool>,
    seat_out: Option<Vec2>,
    upf: f64,
) -> SymbolFace {
    let inch = upf / 12.0;
    let slack = PIECE_SLACK_IN * inch;
    let reach = BEHIND_FT * upf;
    let (x, y) = (Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0));
    let seat_of = |f: Vec2| {
        wall_behind(pieces, level, p, f * -1.0, z, reach, slack).map(|(w, s)| {
            let face_at = p - f * s;
            Seat {
                wall: w.wall,
                centre: face_at - f * (BOX_IN[0] * inch / 2.0),
                along: f.perp(),
                out: f,
                moved: s,
                side_why: "symbol",
                reach: Reach::Near,
            }
        })
    };
    if let Some(f) = drawn {
        return SymbolFace { facing: f, drawn: true, why: "as its symbol draws it: its back (its tank) behind its bowl".into(), seat: seat_of(f) };
    }
    let axes: Vec<Vec2> = match drawn_in {
        Some([sx, sy]) if (sx - sy).abs() > 1.0 => {
            let long_x = sx > sy;
            let along_x = if deep == Some(true) { long_x } else { !long_x };
            vec![if along_x { x } else { y }]
        }
        _ => vec![x, y],
    };
    let best = axes
        .iter()
        .flat_map(|a| [*a, *a * -1.0])
        .filter_map(|f| wall_behind(pieces, level, p, f * -1.0, z, reach, slack).map(|(_, s)| (f, s)))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    match best {
        Some((f, s)) => SymbolFace {
            facing: f,
            drawn: false,
            why: format!(
                "away from the wall its symbol backs onto, {:.1} in behind its symbol along its {} (never turned by the nearest wall)",
                s / inch,
                if axes.len() == 1 { "drawn depth" } else { "plan axes" }
            ),
            seat: seat_of(f),
        },
        None => {
            let f = seat_out.filter(|v| v.is_finite() && v.len() > 0.5).unwrap_or(y);
            SymbolFace { facing: f, drawn: false, why: "no wall face behind its symbol: the face nearest it, else plan y".into(), seat: None }
        }
    }
}

/// A wall device set in a wall face, as [`gang_on_one_face`] sees it: its element, level, gang
/// family (rules `gang.families`), where its symbol was read (sheet units, on its level's plan),
/// its box's bottom, middle and top (drawing units), its seat, the space its face serves and the
/// key a gang keynote gave it (empty: none).
struct Seated {
    handle: Handle,
    level: String,
    family: String,
    read: Vec2,
    z: [f64; 3],
    seat: Seat,
    serves: Option<String>,
    key: String,
    /// Standing as it was (not seated by this pass): its gang comes to its face, it never moves.
    fixed: bool,
}

impl Seated {
    /// The wall device `handle` just seated, when its kind gangs (rules `gang.families`): what
    /// [`gang_on_one_face`] needs of it.
    #[allow(clippy::too_many_arguments)]
    fn of(handle: Handle, level: &str, kind: &str, read: Vec2, z0: f64, z1: f64, seat: &Seat, sides: &Sides, key: &str, upf: f64) -> Option<Self> {
        let rules = &super::mepatoms::rules().gang;
        let family = super::mepatoms::build::box_kind(kind, "").and_then(|bk| rules.families.get(bk))?.clone();
        let (w, probe) = (BOX_IN[0] * upf / 12.0, FACE_PROBE_FT * upf);
        let face = seat.centre + seat.out * (w / 2.0);
        let serves = sides.at(level, face + seat.out * probe).map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
        let ok = [read.x, read.y, z0, z1].iter().all(|v| v.is_finite());
        ok.then(|| Seated {
            handle,
            level: level.to_ascii_lowercase(),
            family,
            read,
            z: [z0, (z0 + z1) / 2.0, z1],
            seat: *seat,
            serves,
            key: key.trim().to_string(),
            fixed: false,
        })
    }

    /// Its face: its wall and which way the face looks (rounded, so one face compares equal).
    fn face(&self) -> (Handle, i64, i64) {
        (self.seat.wall, (self.seat.out.x * 100.0).round() as i64, (self.seat.out.y * 100.0).round() as i64)
    }
}

/// Most wall devices [`gang_on_one_face`] pairs up (hostile specs).
const MAX_GANG_PAIRS: usize = 4_000_000;

/// The union-find root of `i` (path halving, bounded).
fn uf_root(parent: &mut [usize], mut i: usize) -> usize {
    for _ in 0..64 {
        let Some(&p) = parent.get(i) else { break };
        if p == i {
            break;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i) {
            *x = gp;
        }
        i = gp;
    }
    i
}

/// The drawn gangs among `seated`: groups (indices) of two or more wall devices of one level and
/// one gang family whose symbols were read within the rules' gang reach of a neighbour (a plan
/// symbol is about that wide: symbols drawn together are ganged), at mounting heights within the
/// rules' gang height, whose faces serve one space (or no traced room at either); and the devices one gang keynote points at
/// (sharing a `key`) of families that may share a box. Each group up to the rules' `max`.
fn drawn_gangs(seated: &[Seated], upf: f64) -> Vec<Vec<usize>> {
    let rules = &super::mepatoms::rules().gang;
    let inch = upf / 12.0;
    let (reach, height) = (rules.reach_in * inch, rules.height_in * inch);
    if !(reach.is_finite() && reach > 0.0 && height.is_finite()) || rules.max < 2 {
        return Vec::new();
    }
    let mut parent: Vec<usize> = (0..seated.len()).collect();
    let join = |parent: &mut [usize], a: usize, b: usize| {
        let (ra, rb) = (uf_root(parent, a), uf_root(parent, b));
        if ra != rb
            && let Some(x) = parent.get_mut(ra.max(rb))
        {
            *x = ra.min(rb);
        }
    };
    let mut buckets: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, s) in seated.iter().enumerate() {
        buckets.entry((s.level.as_str(), s.family.as_str())).or_default().push(i);
    }
    let x_of = |i: &usize| seated.get(*i).map_or(0.0, |s| s.read.x);
    let mut pairs = 0usize;
    for list in buckets.values_mut() {
        list.sort_by(|a, b| x_of(a).total_cmp(&x_of(b)));
        for (k, &i) in list.iter().enumerate() {
            let Some(a) = seated.get(i) else { continue };
            for &j in list.iter().skip(k + 1) {
                let Some(b) = seated.get(j) else { continue };
                if b.read.x - a.read.x > reach || pairs >= MAX_GANG_PAIRS {
                    break;
                }
                pairs += 1;
                // Their faces serve one space (no room traced at either: nothing says otherwise).
                let one_space = a.serves == b.serves;
                if one_space && a.read.dist(b.read) <= reach && (a.z[1] - b.z[1]).abs() <= height {
                    join(&mut parent, i, j);
                }
            }
        }
    }
    // A gang keynote's devices: one box however they were drawn (power never with low voltage).
    let mixes = |a: &str, b: &str| a == b || (rules.power_families.iter().any(|p| p == a) && rules.power_families.iter().any(|p| p == b));
    let mut by_key: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, s) in seated.iter().enumerate().filter(|(_, s)| !s.key.is_empty()) {
        by_key.entry((s.level.as_str(), s.key.as_str())).or_default().push(i);
    }
    for list in by_key.values() {
        let Some((&first, rest)) = list.split_first() else { continue };
        for &j in rest {
            let fam = |i: usize| seated.get(i).map_or("", |s| s.family.as_str());
            if mixes(fam(first), fam(j)) {
                join(&mut parent, first, j);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..seated.len() {
        let r = uf_root(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    groups.into_values().filter(|g| g.len() >= 2 && g.len() <= rules.max).collect()
}

/// The piece of `wall` on `level` there at height `z` whose face looks `out`, nearest `p`: the
/// piece, how far along it `p`'s foot is (clamped onto it), its direction and the side (+1 its
/// left) the face is on.
fn piece_of_face<'a>(
    pieces: &'a [HostPiece],
    level: &str,
    wall: Handle,
    out: Vec2,
    p: Vec2,
    z: f64,
    slack: f64,
) -> Option<(&'a HostPiece, f64, Vec2, f64)> {
    let mut best: Option<(f64, (&'a HostPiece, f64, Vec2, f64))> = None;
    for w in pieces.iter().filter(|w| w.wall == wall && w.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level))) {
        if z < w.z0 - slack || z > w.z1 + slack {
            continue;
        }
        let ab = w.b - w.a;
        let len = ab.len();
        if len.is_nan() || len <= 1e-9 {
            continue;
        }
        let u = ab * (1.0 / len);
        let n = Vec2::new(-u.y, u.x);
        let facing = n.dot(out);
        if facing.abs() < 0.9 {
            continue;
        }
        let t_raw = (p - w.a).dot(u);
        let off = off_body(t_raw, len, (p - w.a).dot(n), w.half);
        if !off.is_finite() || best.as_ref().is_some_and(|(o, _)| *o <= off) {
            continue;
        }
        best = Some((off, (w, t_raw.clamp(0.0, len), u, facing.signum())));
    }
    best.map(|(_, x)| x)
}

/// Devices drawn as one gang go in one box on one wall face (Q6561): each [`drawn_gangs`] group
/// [`seat_in`] put on two or more walls (each symbol seated alone took the wall nearest it: two
/// symbols drawn together at a corner went one on each wall) is set on one face, the face most
/// of its devices are on (a tie: the face of the one whose symbol was read nearest its face,
/// the surest of where the gang is). Its devices there keep their spots; each other one is set
/// beside them on that face, in the order they were drawn, the box's per-gang width apart (rules
/// data `box.per_gang_in`), its box within the wall. Opposite faces of one wall are never a split
/// gang (boxes back to back). Each moved device's mesh, seat and placement say so. How many moved.
fn gang_on_one_face(d: &mut Drawing, pieces: &[HostPiece], seated: &[Seated], upf: f64) -> usize {
    let step = super::walllayout::box_per_gang_in() / 12.0 * upf;
    let mut moved = 0usize;
    for g in drawn_gangs(seated, upf) {
        let members: Vec<&Seated> = g.iter().filter_map(|i| seated.get(*i)).collect();
        let walls: BTreeSet<Handle> = members.iter().map(|m| m.seat.wall).collect();
        if walls.len() < 2 {
            moved += spread_on_one_face(d, pieces, &members, upf);
            continue;
        }
        // The face its devices that stay put are on, else the face most are on; a tie, the face
        // of the one read nearest its face.
        let mut faces: BTreeMap<(Handle, i64, i64), (usize, usize, f64)> = BTreeMap::new();
        for m in &members {
            let f = faces.entry(m.face()).or_insert((0, 0, f64::INFINITY));
            f.0 += usize::from(m.fixed);
            f.1 += 1;
            f.2 = f.2.min(m.seat.moved);
        }
        let Some(face) = faces.iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then(a.1.1.cmp(&b.1.1)).then(b.1.2.total_cmp(&a.1.2))).map(|(k, _)| *k) else {
            continue;
        };
        let Some(anchor) = members.iter().filter(|m| m.face() == face).min_by(|a, b| a.seat.moved.total_cmp(&b.seat.moved)).copied() else {
            continue;
        };
        let along = anchor.seat.along;
        let others = members.len() - 1;
        // In the order drawn along the face; the ones on it hold their spots.
        let mut order: Vec<&Seated> = members.clone();
        order.sort_by(|a, b| a.read.dot(along).total_cmp(&b.read.dot(along)));
        let Some(anchor_rank) = order.iter().position(|m| m.handle == anchor.handle) else { continue };
        let mut taken: Vec<Vec2> = members.iter().filter(|m| m.face() == face).map(|m| m.seat.centre).collect();
        for (rank, m) in order.iter().enumerate().filter(|(_, m)| m.face() != face && !m.fixed) {
            let dir = if rank < anchor_rank { -1.0 } else { 1.0 };
            let mut k = (rank as f64 - anchor_rank as f64).abs().max(1.0);
            let mut target = anchor.seat.centre + along * (dir * k * step);
            for _ in 0..rules_max_slots() {
                if !taken.iter().any(|c| c.dist(target) < step * 0.5) {
                    break;
                }
                k += 1.0;
                target = anchor.seat.centre + along * (dir * k * step);
            }
            let why = format!(
                "set beside the {others} other device(s) drawn with it in one box on one face ({{from}} from where its symbol was read; its symbol alone was nearer another wall): {GANG_FACE_RULE}"
            );
            if let Some(centre) = set_on_face(d, pieces, anchor, m, target, &taken, (&why, GANG_FACE_DOC), HOST_SNAP_FT * upf, upf) {
                taken.push(centre);
                moved += 1;
            }
        }
    }
    moved
}

/// A drawn gang [`seat_in`] put on one face, symbols read apart but seated at one spot (each box
/// pushed off the stretch of the face another wall is built into, to the same free end: two
/// symbols drawn by a corner):
/// its devices set side by side there, the box's per-gang width apart, in the order drawn, away
/// from where the seat pushed them from (the free side), those that stay put holding their
/// spots. How many moved.
fn spread_on_one_face(d: &mut Drawing, pieces: &[HostPiece], members: &[&Seated], upf: f64) -> usize {
    let step = super::walllayout::box_per_gang_in() / 12.0 * upf;
    let Some(first) = members.first() else { return 0 };
    if members.iter().any(|m| m.face() != first.face()) {
        return 0;
    }
    // Read apart but seated at one spot; a gang with one symbol read twice (two readings of one
    // spot, said stacked by the layout) is left as it is.
    let pairs = || members.iter().enumerate().flat_map(|(i, a)| members.iter().skip(i + 1).map(move |b| (*a, *b)));
    let pushed_together = pairs().any(|(a, b)| a.seat.centre.dist(b.seat.centre) < step * 0.5 && a.read.dist(b.read) >= step * 0.5);
    let read_twice = pairs().any(|(a, b)| a.read.dist(b.read) < step * 0.5);
    if !pushed_together || read_twice {
        return 0;
    }
    let along = first.seat.along;
    let n = members.len() as f64;
    let mid = members.iter().fold(Vec2::new(0.0, 0.0), |a, m| a + m.seat.centre) * (1.0 / n);
    let read = members.iter().fold(Vec2::new(0.0, 0.0), |a, m| a + m.read) * (1.0 / n);
    // The way the seat pushed them (off another wall's stretch): the free side; none, both ways
    // from the middle.
    let pushed = (mid - read).dot(along);
    let free = if pushed.abs() >= step * 0.5 { pushed.signum() } else { 0.0 };
    let mut order: Vec<&Seated> = members.to_vec();
    order.sort_by(|a, b| a.read.dot(along).total_cmp(&b.read.dot(along)));
    if free < 0.0 {
        order.reverse();
    }
    let slot = |rank: usize| {
        let k = rank as f64;
        if free == 0.0 { mid + along * ((k - (n - 1.0) / 2.0) * step) } else { mid + along * (free * k * step) }
    };
    let mut taken: Vec<Vec2> = members.iter().filter(|m| m.fixed).map(|m| m.seat.centre).collect();
    let mut moved = 0usize;
    let others = members.len() - 1;
    let why = format!(
        "set beside the {others} other device(s) of its gang in one box ({{from}} from where its symbol was read; seated alone, each box was pushed to one spot off the stretch another wall is built into): {GANG_FACE_RULE}"
    );
    for (rank, m) in order.iter().enumerate().filter(|(_, m)| !m.fixed) {
        let target = slot(rank);
        if target.dist(m.seat.centre) < 1e-6 * upf {
            taken.push(target);
            continue;
        }
        if let Some(centre) = set_on_face(d, pieces, first, m, target, &taken, (&why, GANG_FACE_DOC), HOST_SNAP_FT * upf, upf) {
            taken.push(centre);
            moved += 1;
        }
    }
    moved
}

/// Most wall devices of one face [`spread_collided`] pairs up (hostile specs).
const MAX_SPOT_PAIRS: usize = 1_000_000;

/// Wall devices drawn apart that their seats put on one spot of one face
/// (fix-takeoff-devices-sharing-spot-miscounted: each box pulled to the point of a wall nearest
/// its symbol, or pushed to one free end of it, so symbols drawn feet apart past a wall's end
/// all landed on it): every built wall device as it stands, those of one face whose boxes stand
/// in one another's place (closer than a box's length at heights they share, but a drawn gang's
/// devices a gang's width apart), set along it as drawn by [`spread_as_drawn`]. Two
/// drawn devices never end on one point; devices drawn on one spot (read twice) stay as they are.
/// How many moved.
fn spread_collided(d: &mut Drawing, sp: &BuildingSpec, sides: &Sides, pieces: &[HostPiece], upf: f64) -> usize {
    let step = super::walllayout::box_per_gang_in() / 12.0 * upf;
    if !(step.is_finite() && step > 0.0) {
        return 0;
    }
    let reach_gang = super::mepatoms::rules().gang.reach_in * upf / 12.0;
    let box_len = BOX_IN[1] * upf / 12.0;
    // Two boxes in one another's place: closer than a box's length at heights they share, but
    // devices of one drawn gang a gang's width apart (one box between them).
    let collide = |a: &Seated, b: &Seated| {
        let apart = a.seat.centre.dist(b.seat.centre);
        let ganged = a.family == b.family && a.read.dist(b.read) <= reach_gang && apart >= step * 0.5;
        let level_with = a.z[0] < b.z[2] && b.z[0] < a.z[2];
        apart < box_len * 0.999 && level_with && !ganged
    };
    let mut all = seated_of_built(d, sp, sides, &BTreeSet::new(), upf);
    for s in &mut all {
        s.fixed = false;
    }
    let mut by_face: BTreeMap<(String, (Handle, i64, i64)), Vec<usize>> = BTreeMap::new();
    for (i, s) in all.iter().enumerate() {
        by_face.entry((s.level.clone(), s.face())).or_default().push(i);
    }
    let mut parent: Vec<usize> = (0..all.len()).collect();
    let mut pairs = 0usize;
    for list in by_face.values() {
        for (k, &i) in list.iter().enumerate() {
            for &j in list.iter().skip(k + 1) {
                pairs += 1;
                if pairs > MAX_SPOT_PAIRS {
                    break;
                }
                let (Some(a), Some(b)) = (all.get(i), all.get(j)) else { continue };
                if collide(a, b) {
                    let (ra, rb) = (uf_root(&mut parent, i), uf_root(&mut parent, j));
                    if let Some(x) = parent.get_mut(ra.max(rb)) {
                        *x = ra.min(rb);
                    }
                }
            }
        }
    }
    let mut spots: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..all.len() {
        spots.entry(uf_root(&mut parent, i)).or_default().push(i);
    }
    let mut moved = 0usize;
    for group in spots.values().filter(|g| g.len() >= 2) {
        let members: Vec<&Seated> = group.iter().filter_map(|i| all.get(*i)).collect();
        moved += spread_as_drawn(d, pieces, &members, step, reach_gang, box_len, upf);
    }
    moved
}

/// Why devices drawn apart stand apart on one face, and the rule's source.
const SPOT_RULE: &str = "devices drawn apart keep the order and spacing they are drawn at along the face they are set in (a gang's width apart where drawn as one gang, up to the most a gang holds, else their drawn distance, never under a box's length); two drawn devices never stand on one point";
const SPOT_DOC: &str = "rules data: mepatoms.json gang (reach_in, max), layout_rules.json box.per_gang_in";

/// The devices of one spot [`spread_collided`] found (seated on one face in one another's
/// place), read apart: set along that face in the order drawn, each the distance it is drawn
/// from the one before it (the gang's width where it is of the same gang family within the gang
/// reach, up to the rules' most devices a gang holds, else never under `box_len`), from the spot
/// toward the side the seats pushed them from (off a wall's end or another wall's stretch), or
/// both ways from it, the run closed up and slid to stand on their piece of the wall. Devices
/// read on one spot (read twice, stacked by the layout), or a run that fits on no piece even
/// closed up, are left as they are. How many moved.
fn spread_as_drawn(d: &mut Drawing, pieces: &[HostPiece], members: &[&Seated], step: f64, reach_gang: f64, box_len: f64, upf: f64) -> usize {
    let Some(first) = members.first() else { return 0 };
    let pairs = || members.iter().enumerate().flat_map(|(i, a)| members.iter().skip(i + 1).map(move |b| (*a, *b)));
    if members.iter().any(|m| m.face() != first.face()) || pairs().any(|(a, b)| a.read.dist(b.read) < step * 0.5) {
        return 0;
    }
    let along = first.seat.along;
    let across = along.perp();
    let n = members.len() as f64;
    let mid = members.iter().fold(Vec2::new(0.0, 0.0), |a, m| a + m.seat.centre) * (1.0 / n);
    let read = members.iter().fold(Vec2::new(0.0, 0.0), |a, m| a + m.read) * (1.0 / n);
    let pushed = (mid - read).dot(along);
    let free = if pushed.abs() >= step * 0.5 { pushed.signum() } else { 0.0 };
    // In the order drawn along the face (a column drawn square to it: by how far out from it).
    let mut order: Vec<&Seated> = members.to_vec();
    order.sort_by(|a, b| a.read.dot(along).total_cmp(&b.read.dot(along)).then(a.read.dot(across).total_cmp(&b.read.dot(across))));
    if free < 0.0 {
        order.reverse();
    }
    // A gang holds the rules' most devices (`gang.max`): the next one drawn within its reach
    // starts the next box, its drawn distance on.
    let most = super::mepatoms::rules().gang.max.max(1);
    // Each gap as drawn, and the least it may be (a gang's width, else a box's length).
    let (mut gaps, mut ganged) = (Vec::new(), 1usize);
    for w in order.windows(2) {
        let (a, b) = match w {
            [a, b] => (a, b),
            _ => continue,
        };
        let drawn = a.read.dist(b.read);
        let gang = a.family == b.family && drawn <= reach_gang && ganged < most;
        ganged = if gang { ganged + 1 } else { 1 };
        gaps.push(if gang { (step, step) } else { (drawn.max(box_len), box_len) });
    }
    // Their piece of the wall: the run fits on it (each gap drawn, else closed up toward its
    // least as far as the piece needs; none fits: left as seated), slid along it to stand on it.
    let slack = PIECE_SLACK_IN / 12.0 * upf;
    let Some((piece, _, u, _)) = piece_of_face(pieces, &first.level, first.seat.wall, first.seat.out, mid, first.z[1], slack) else { return 0 };
    let room = piece.a.dist(piece.b) - box_len;
    let (drawn_span, least_span) = gaps.iter().fold((0.0, 0.0), |(x, y), (g, l)| (x + g, y + l));
    if !(room.is_finite() && least_span <= room + 1e-9) {
        return 0;
    }
    let close = if drawn_span > room && drawn_span > least_span { (room - least_span) / (drawn_span - least_span) } else { 1.0 };
    let mut at = vec![0.0];
    for (g, l) in &gaps {
        at.push(at.last().copied().unwrap_or(0.0) + l + (g - l) * close);
    }
    let span = at.last().copied().unwrap_or(0.0);
    let (dir, from) = if free == 0.0 { (1.0, span / 2.0) } else { (free, 0.0) };
    let mut targets: Vec<Vec2> = at.iter().map(|off| mid + along * (dir * (off - from))).collect();
    let t_of = |p: Vec2| (p - piece.a).dot(u);
    let (lo, hi) = targets.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(t_of(*p)), b.max(t_of(*p))));
    let (a, b) = (box_len / 2.0, box_len / 2.0 + room);
    let slide = if lo < a {
        a - lo
    } else if hi > b {
        b - hi
    } else {
        0.0
    };
    for p in &mut targets {
        *p += u * slide;
    }
    // Those already where they go hold their spots first; the rest are set there.
    let stays = |m: &Seated, t: Vec2| t.dist(m.seat.centre) < 1e-6 * upf;
    let mut taken: Vec<Vec2> = order.iter().zip(&targets).filter(|(m, t)| stays(m, **t)).map(|(_, t)| *t).collect();
    let mut moved = 0usize;
    let why = format!(
        "set along its face as drawn beside the {} other device(s) its seat put on one spot with it ({{from}} from where its symbol was read): {SPOT_RULE}",
        members.len() - 1
    );
    for (m, target) in order.iter().zip(targets) {
        if stays(m, target) {
            continue;
        }
        if let Some(centre) = set_on_face(d, pieces, first, m, target, &taken, (&why, SPOT_DOC), m.seat.moved + span + step + slide.abs(), upf) {
            taken.push(centre);
            moved += 1;
        }
    }
    moved
}

/// Sets device `m` in its box on `anchor`'s face nearest `target` (its box within the wall's
/// piece), unless that is farther than `reach` from where its symbol was read, behind that face,
/// or a box in `taken` is there: its mesh, seat, placement (`why`, its `{from}` the distance from
/// its symbol, and the rule's source document) and location say so. Where its box's middle went.
#[allow(clippy::too_many_arguments)]
fn set_on_face(
    d: &mut Drawing,
    pieces: &[HostPiece],
    anchor: &Seated,
    m: &Seated,
    target: Vec2,
    taken: &[Vec2],
    (why, doc): (&str, &str),
    reach: f64,
    upf: f64,
) -> Option<Vec2> {
    let (w, l) = (BOX_IN[0] * upf / 12.0, BOX_IN[1] * upf / 12.0);
    let step = super::walllayout::box_per_gang_in() / 12.0 * upf;
    let slack = PIECE_SLACK_IN / 12.0 * upf;
    let (piece, _, u, side) = piece_of_face(pieces, &anchor.level, anchor.seat.wall, anchor.seat.out, target, m.z[1], slack)?;
    let len = piece.a.dist(piece.b);
    let t = (target - piece.a).dot(u);
    let t = if len >= l { t.clamp(l / 2.0, len - l / 2.0) } else { len / 2.0 };
    let out = Vec2::new(-u.y, u.x) * side;
    let face_at = piece.a + u * t + out * piece.half;
    let centre = face_at - out * (w / 2.0);
    let from = face_at.dist(m.read);
    // Not where its symbol was drawn after all (too far, or behind that face): left as seated.
    let behind = (m.read - face_at).dot(out) < -piece.half * 2.0;
    if !from.is_finite() || from > reach || behind || taken.iter().any(|c| c.dist(centre) < step * 0.5) {
        return None;
    }
    let e = d.model.get(m.handle)?;
    let off = super::bspec::stacked_by(e);
    let mut mesh = super::wallgen::empty_mesh();
    let c = centre + off;
    super::wallgen::add_box(&mut mesh, c - u * (l / 2.0), c + u * (l / 2.0), w, m.z[0], m.z[2]);
    if mesh.faces.is_empty() {
        return None;
    }
    let st = Seat { wall: piece.wall, centre, along: u, out, moved: from, side_why: anchor.seat.side_why, reach: Reach::Near };
    let mut store = props::read(&e.common.xdata);
    st.store(&mut store, upf);
    store.set(
        "placement",
        Prop::new(
            format!("in its wall, its face flush with the wall's face, {}", why.replace("{from}", &super::walltypes::frac(from / upf * 12.0))),
            Source::from_doc(SourceKind::Rule, doc),
        ),
    );
    store.set("location", location_prop(centre.x, centre.y, m.z[1], upf));
    let xdata = props::write(&e.common.xdata, &store);
    let _ = d.modify_entity(m.handle, |x| {
        x.kind = EntityKind::Mesh(mesh);
        x.common.xdata = xdata.into();
    });
    Some(centre)
}

/// The wall devices already standing in a wall face the build chose (its `host_wall` note), as
/// [`gang_on_one_face`] sees them, all `fixed`, but those in `skip`: each one's seat from its
/// element (its box's middle where its level's plan is drawn, its face's direction), where its
/// symbol was read from its tag. A fixture's body is not a box: left out.
fn seated_of_built(d: &Drawing, sp: &BuildingSpec, sides: &Sides, skip: &BTreeSet<Handle>, upf: f64) -> Vec<Seated> {
    let tags: HashMap<String, &cadaddy_walk3d::tags::ElementTag> =
        sp.tags.iter().filter(|t| read_device(t)).take(MAX_DEVICES).map(|t| (t.id.chars().take(MAX_DEVID).collect(), t)).collect();
    let w = BOX_IN[0] * upf / 12.0;
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| !skip.contains(&e.handle) && super::wallgen::made_as(e).as_deref() == Some("device")).take(MAX_DEVICES) {
        let store = props::read(&e.common.xdata);
        let Some(wall) = store.get(key::HOST_WALL).filter(|p| p.note.as_deref() == Some(HOST_NOTE)).and_then(|p| Handle::parse_hex(p.text().trim()))
        else {
            continue;
        };
        if body_size(&store).is_some() || store.get("body_provenance").is_some_and(|p| p.text() == "drawn") {
            continue;
        }
        let Some(out_dir) = store.get("face_normal").and_then(|p| {
            let t = p.text();
            let (x, y) = t.split_once(',')?;
            let v = Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?);
            (v.is_finite() && v.len() > 0.5).then(|| v * (1.0 / v.len()))
        }) else {
            continue;
        };
        let Some(t) = made(e, DEVID).and_then(|id| tags.get(&id).copied()) else { continue };
        let Some(level) = sp.level(&t.level) else { continue };
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let b = Bounds2::from_points(m.vertices.iter().map(|v| Vec2::new(v.x, v.y)));
        let (z0, z1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z)));
        let centre = Vec2::new((b.min.x + b.max.x) / 2.0, (b.min.y + b.max.y) / 2.0) - super::bspec::stacked_by(e);
        let sheet = t.fields.get("sheet").map(|f| f.value.trim().to_string()).unwrap_or_default();
        let (read, _) = register(sp, &sheet, level, Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf));
        let face = centre + out_dir * (w / 2.0);
        let seat = Seat { wall, centre, along: out_dir.perp(), out: out_dir, moved: face.dist(read), side_why: "symbol", reach: Reach::Near };
        let kind = store.get(key::KIND).map(Prop::text).unwrap_or_default().replace('_', " ");
        let key = store.get(key::GANG_WITH).map(Prop::text).unwrap_or_default();
        if let Some(mut s) = Seated::of(e.handle, &level.name, &kind, read, z0, z1, &seat, sides, &key, upf) {
            s.fixed = true;
            out.push(s);
        }
    }
    out
}

/// Most slots past its gang's devices a moved device looks along the face for a free one.
fn rules_max_slots() -> usize {
    super::mepatoms::rules().gang.max.clamp(2, 16)
}

/// The source of a gang key a plan's lettering gives (no keynote).
const PLAN_GANG_DOC: &str = "the architecture's plan letters the devices as one gang under one height note";

/// Why a drawn gang's devices stand on one face.
const GANG_FACE_RULE: &str = "devices drawn as one gang (symbols of one family drawn together, within the rules' gang reach) stand in one box on one wall face; seated alone each took the wall nearest its own symbol";
const GANG_FACE_DOC: &str = "rules data: mepatoms.json gang (reach_in, families), layout_rules.json box.per_gang_in";

/// How deep (inches) another wall must reach into a box's place before the box moves off it: walls
/// that only touch at a face, or meet within drafting noise, don't push it.
const BURIED_EPS_IN: f64 = 0.5;

/// The stretches along `host` (from its `a`, sheet units) where lines running along it at the
/// offsets `lines` (left of its centreline; a box's front and back) pass through the body of
/// another wall's piece of `level` there at height `z`, each more than `eps` inside it.
fn buried(pieces: &[HostPiece], host: &HostPiece, level: &str, z: f64, slack: f64, lines: &[f64], eps: f64) -> Vec<(f64, f64)> {
    let ab = host.b - host.a;
    let len = ab.len();
    if !(len.is_finite() && len > 1e-9) {
        return Vec::new();
    }
    let u = ab * (1.0 / len);
    let n = Vec2::new(-u.y, u.x);
    let dot = |a: Vec2, b: Vec2| a.x * b.x + a.y * b.y;
    let mut out = Vec::new();
    for o in pieces.iter().filter(|o| o.wall != host.wall && o.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level))) {
        if z < o.z0 - slack || z > o.z1 + slack {
            continue;
        }
        let ob = o.b - o.a;
        let olen = ob.len();
        if !(olen.is_finite() && olen > 2.0 * eps) || o.half <= eps {
            continue;
        }
        let ou = ob * (1.0 / olen);
        let on = Vec2::new(-ou.y, ou.x);
        for off in lines {
            let p0 = host.a + n * *off;
            // The line p0 + u·t inside the piece's body, slab by slab.
            let mut lo = f64::NEG_INFINITY;
            let mut hi = f64::INFINITY;
            for (axis, min, max) in [(ou, eps, olen - eps), (on, -(o.half - eps), o.half - eps)] {
                let b0 = dot(p0 - o.a, axis);
                let k = dot(u, axis);
                if k.abs() < 1e-12 {
                    if b0 < min || b0 > max {
                        lo = f64::INFINITY;
                    }
                    continue;
                }
                let (t0, t1) = ((min - b0) / k, (max - b0) / k);
                lo = lo.max(t0.min(t1));
                hi = hi.min(t0.max(t1));
            }
            if lo < hi && hi > 0.0 && lo < len {
                out.push((lo.max(0.0), hi.min(len)));
            }
        }
    }
    out
}

/// Where along a piece `len` long a box `l` long goes for a point across from `t`: its whole length
/// on the piece and off every `blocked` stretch, as near `t` as that allows; with no such place,
/// as near `t` as the piece allows.
fn free_spot(t: f64, len: f64, l: f64, blocked: &[(f64, f64)]) -> f64 {
    let (lo, hi) = (l / 2.0, len - l / 2.0);
    let plain = t.clamp(lo, hi);
    // The box's middle may not come within half its length of a blocked stretch.
    let mut cut: Vec<(f64, f64)> = blocked.iter().map(|(a, b)| (a - l / 2.0, b + l / 2.0)).filter(|(a, b)| b > a).collect();
    cut.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut free: Vec<(f64, f64)> = Vec::new();
    let mut from = lo;
    for (a, b) in cut {
        if a > from {
            free.push((from, a.min(hi)));
        }
        from = from.max(b);
        if from >= hi {
            break;
        }
    }
    if from <= hi {
        free.push((from, hi));
    }
    free.into_iter().filter(|(a, b)| b >= a).map(|(a, b)| t.clamp(a, b)).min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs())).unwrap_or(plain)
}

/// Each circuit's devices: their levels and where they are on their level's plan (sheet units),
/// for the side of a wall a device of the circuit serves.
fn circuit_points(sp: &BuildingSpec, devices: &[&cadaddy_walk3d::tags::ElementTag]) -> HashMap<String, Vec<(String, Vec2)>> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut out: HashMap<String, Vec<(String, Vec2)>> = HashMap::new();
    for t in devices {
        let Some(c) = t.fields.get(key::CIRCUIT).map(|f| split_switch_leg(f.value.trim()).0).filter(|c| !c.is_empty()) else { continue };
        let Some(level) = sp.level(&t.level) else { continue };
        let sheet = t.fields.get("sheet").map(|f| f.value.trim().to_string()).unwrap_or_default();
        let (p, _) = register(sp, &sheet, level, Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf));
        out.entry(c).or_default().push((t.level.clone(), p));
    }
    out
}

/// A fixture's body size its build recorded (`body_size_in`: width, depth, height, inches).
fn body_size(store: &Props) -> Option<[f64; 3]> {
    let t = store.get("body_size_in")?.text();
    let v: Vec<f64> = t.split('x').filter_map(|x| x.trim().parse::<f64>().ok()).filter(|x| x.is_finite() && *x > 0.0).collect();
    match v.as_slice() {
        [a, b, c] => Some([*a, *b, *c]),
        _ => None,
    }
}

/// A plumbing fixture's built body made `size` (the approved product's, inches: width, depth,
/// height; `doc` its cut sheet), Q6808: facing the way it was built (`body_facing`, else its wall
/// face's `face_normal`, else plan y), its back kept where it stood back to a wall or on its
/// symbol's drawn back, else its centre kept; its height stays its mounting's. Whether it changed.
pub(crate) fn resize_body(d: &mut Drawing, h: Handle, size: [f64; 3], doc: &str, upf: f64) -> bool {
    let Some(e) = d.model.get(h) else { return false };
    let EntityKind::Mesh(m) = &e.kind else { return false };
    let mut store = props::read(&e.common.xdata);
    let Some([ow, od, oh]) = body_size(&store) else { return false };
    if store.get("body_size_in").is_some_and(|p| p.source.kind == SourceKind::User) {
        return false;
    }
    let [nw, nd, _] = size;
    let ok = |v: f64| v.is_finite() && (1.0..=120.0).contains(&v);
    if !ok(nw) || !ok(nd) || ((nw - ow).abs() < 0.05 && (nd - od).abs() < 0.05) || m.vertices.is_empty() {
        return false;
    }
    let dir = |k: &str| store.get(k).and_then(|p| unit_of(&p.text()));
    let anchored = store.get("body_anchor").map(Prop::text);
    let (facing, back) = match (dir("body_facing"), dir("face_normal")) {
        (Some(f), _) => (f, anchored.as_deref().is_some_and(|a| a.starts_with("back"))),
        (None, Some(f)) => (f, true),
        (None, None) => (Vec2::new(0.0, 1.0), false),
    };
    let n = m.vertices.len() as f64;
    let c = m.vertices.iter().fold(Vec2::new(0.0, 0.0), |acc, v| acc + Vec2::new(v.x, v.y)) * (1.0 / n);
    let (z0, z1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z)));
    if !(c.is_finite() && z0.is_finite() && z1.is_finite()) {
        return false;
    }
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let inch = upf / 12.0;
    let off = super::bspec::stacked_by(e);
    let c = if back { c + facing * ((nd - od) * inch / 2.0) } else { c };
    let half = facing.perp() * (nw * inch / 2.0);
    let mut mesh = super::wallgen::empty_mesh();
    super::wallgen::add_box(&mut mesh, c - half, c + half, nd * inch, z0, z1);
    if mesh.faces.is_empty() {
        return false;
    }
    let src = Source::from_doc(SourceKind::Submittal, doc);
    store.set(
        "body_size_in",
        Prop::new(format!("{} x {} x {}", round2(nw), round2(nd), round2(oh)), src.clone())
            .with_unit("in")
            .with_note("width along its wall (plan x where it is on none), depth out from it, height"),
    );
    store.set("body_provenance", Prop::new("derived", src.clone()));
    store.set(
        "body_basis",
        Prop::new(
            format!(
                "the approved product's size its cut sheet prints, {nw:.1} by {nd:.1} in ({doc}); {} kept; its height its mounting's",
                if back { "its back" } else { "its centre" }
            ),
            src,
        ),
    );
    let at = c - off;
    store.set("location", location_prop(at.x, at.y, (z0 + z1) / 2.0, upf));
    let xdata = props::write(&e.common.xdata, &store);
    d.modify_entity(h, |x| {
        x.kind = EntityKind::Mesh(mesh);
        x.common.xdata = xdata.into();
    })
    .is_ok()
}

/// A bath or shower unit's built body made as high as the apron its cut sheet prints (Q6850:
/// `apron_in`, `doc` the cut sheet): its bottom kept, its top there. Whether it changed (a body a
/// person sized is kept).
pub(crate) fn body_height(d: &mut Drawing, h: Handle, apron_in: f64, doc: &str, upf: f64) -> bool {
    let Some(e) = d.model.get(h) else { return false };
    let EntityKind::Mesh(m) = &e.kind else { return false };
    let mut store = props::read(&e.common.xdata);
    let Some([w, dp, oh]) = body_size(&store) else { return false };
    if store.get("body_size_in").is_some_and(|p| p.source.kind == SourceKind::User) {
        return false;
    }
    if !(apron_in.is_finite() && (1.0..=120.0).contains(&apron_in)) || (apron_in - oh).abs() < 0.05 || m.vertices.is_empty() {
        return false;
    }
    let (z0, z1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z)));
    if !(z0.is_finite() && z1.is_finite() && z1 > z0) {
        return false;
    }
    let inch = if upf.is_finite() && upf > 0.0 { upf / 12.0 } else { 1.0 };
    let top = z0 + apron_in * inch;
    let k = (top - z0) / (z1 - z0);
    let mut mesh = m.clone();
    for v in &mut mesh.vertices {
        v.z = z0 + (v.z - z0) * k;
    }
    let src = Source::from_doc(SourceKind::Submittal, doc);
    store.set(
        "body_size_in",
        Prop::new(format!("{} x {} x {}", round2(w), round2(dp), round2(apron_in)), src.clone())
            .with_unit("in")
            .with_note("width along its wall (plan x where it is on none), depth out from it, height"),
    );
    let basis = store.get("body_basis").map(Prop::text).unwrap_or_default();
    let kept: String = basis.split("; its height").next().unwrap_or_default().to_string();
    store.set("body_basis", Prop::new(format!("{kept}; its height the {apron_in} in apron its cut sheet prints ({doc})"), src));
    let xdata = props::write(&e.common.xdata, &store);
    d.modify_entity(h, |x| {
        x.kind = EntityKind::Mesh(mesh);
        x.common.xdata = xdata.into();
    })
    .is_ok()
}

/// The other devices of `circuit` on `level` near `p` (not at it).
fn circuit_near(by: &HashMap<String, Vec<(String, Vec2)>>, circuit: Option<&str>, level: &str, p: Vec2, upf: f64) -> Vec<Vec2> {
    circuit
        .and_then(|c| by.get(c))
        .into_iter()
        .flatten()
        .filter(|(lv, q)| lv.eq_ignore_ascii_case(level) && q.dist(p) <= CIRCUIT_NEAR_FT * upf && q.dist(p) > 1e-6)
        .map(|(_, q)| *q)
        .collect()
}

/// The device elements whose host wall is gone (a later step merged walls read off two sheets
/// into one) set in the walls there now, as the build seats them ([`seat_in`]); how many moved.
pub(crate) fn rehost_devices(d: &mut Drawing, sp: &BuildingSpec) -> usize {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let walls: std::collections::HashSet<Handle> =
        d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall")).map(|e| e.handle).collect();
    let orphans: Vec<Handle> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("device"))
        .filter(|e| {
            props::read(&e.common.xdata)
                .get(key::HOST_WALL)
                .filter(|p| p.note.as_deref() == Some(HOST_NOTE))
                .and_then(|p| Handle::parse_hex(p.text().trim()))
                .is_some_and(|h| !walls.contains(&h))
        })
        .map(|e| e.handle)
        .take(MAX_DEVICES)
        .collect();
    if orphans.is_empty() {
        return 0;
    }
    let pieces = host_pieces(d, upf);
    let sides = Sides::of(d, sp);
    let devices: Vec<&cadaddy_walk3d::tags::ElementTag> = sp.tags.iter().filter(|t| read_device(t)).take(MAX_DEVICES).collect();
    let by_circuit = circuit_points(sp, &devices);
    let mut moved = 0;
    // The reseated ones, for keeping a drawn gang on one face (Q6561).
    let mut seated: Vec<Seated> = Vec::new();
    let orphan_set: BTreeSet<Handle> = orphans.iter().copied().collect();
    for h in orphans {
        let Some(e) = d.model.get(h) else { continue };
        let Some(t) = made(e, DEVID).and_then(|id| devices.iter().find(|t| t.id == id).copied()) else { continue };
        let Some(level) = sp.level(&t.level) else { continue };
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let (z0, z1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z)));
        if !z0.is_finite() || !z1.is_finite() {
            continue;
        }
        let off = super::bspec::stacked_by(e);
        let sheet = t.fields.get("sheet").map(|f| f.value.trim().to_string()).unwrap_or_default();
        let (p, _) = register(sp, &sheet, level, Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf));
        let circuit = t.fields.get(key::CIRCUIT).map(|f| split_switch_leg(f.value.trim()).0);
        let others = circuit_near(&by_circuit, circuit.as_deref(), &t.level, p, upf);
        let mut store = props::read(&e.common.xdata);
        let known = !(t.kind.trim().is_empty() || Kind::parse(t.kind.trim()) == Kind::Device);
        let documented_room = t.fields.get(key::ROOM).map(|f| f.value.trim().to_string()).filter(|r| !r.is_empty());
        let stated_wall = t.fields.get("mount").is_some_and(|f| f.value.trim() == "wall");
        let kind_text = store.get(key::KIND).map(Prop::text).unwrap_or_default();
        let within =
            Within { room: stated_wall || on_face().wall_kind(&[t.kind.as_str(), kind_text.as_str()]), shaft: store.get("hoistway_part").is_some() };
        match seat_in(
            &pieces,
            &level.name,
            p,
            (z0 + z1) / 2.0,
            &others,
            upf,
            known || within.room,
            Some((&sides, documented_room.as_deref())),
            within,
        ) {
            Some(st) => {
                let l = BOX_IN[1] * upf / 12.0;
                let w = BOX_IN[0] * upf / 12.0;
                let mut mesh = super::wallgen::empty_mesh();
                let c = st.centre + off;
                // A fixture's body (Q6315) against the wall there now, out into its room; one where
                // the architectural plan draws it stays there. Any other device its box.
                // (One standing on its symbol, Q6808, stays there too.)
                let drawn = store.get("body_provenance").is_some_and(|p| p.text() == "drawn") || store.get("body_anchor").is_some();
                match body_size(&store) {
                    _ if drawn => {
                        if let EntityKind::Mesh(m) = &e.kind {
                            mesh = m.clone();
                        }
                    }
                    Some([bw, bd, _]) => {
                        let (bw, bd) = (bw * upf / 12.0, bd * upf / 12.0);
                        let bc = c + st.out * (w / 2.0 + bd / 2.0);
                        super::wallgen::add_box(&mut mesh, bc - st.along * (bw / 2.0), bc + st.along * (bw / 2.0), bd, z0, z1);
                    }
                    None => super::wallgen::add_box(&mut mesh, c - st.along * (l / 2.0), c + st.along * (l / 2.0), w, z0, z1),
                }
                if mesh.faces.is_empty() {
                    continue;
                }
                let plain_box = !drawn && body_size(&store).is_none();
                st.store(&mut store, upf);
                store.set("location", location_prop(st.centre.x, st.centre.y, (z0 + z1) / 2.0, upf));
                let kind = store.get(key::KIND).map(Prop::text).unwrap_or_default().replace('_', " ");
                let key = store.get(key::GANG_WITH).map(Prop::text).unwrap_or_default();
                let xdata = props::write(&e.common.xdata, &store);
                let _ = d.modify_entity(h, |x| {
                    x.kind = EntityKind::Mesh(mesh);
                    x.common.xdata = xdata.into();
                });
                moved += 1;
                if plain_box {
                    seated.extend(Seated::of(h, &level.name, &kind, p, z0, z1, &st, &sides, &key, upf));
                }
            }
            None => {
                store.remove(key::HOST_WALL);
                store.remove("host_face");
                store.remove("face_normal");
                store.set(
                    "placement",
                    Prop::new("review: its wall was merged into another; no wall there at its height within 6'", Source::computed()),
                );
                let xdata = props::write(&e.common.xdata, &store);
                let _ = d.modify_entity(h, |x| x.common.xdata = xdata.into());
            }
        }
    }
    // A drawn gang reseated one device at a time stays on one face (Q6561): its devices still
    // standing hold the face.
    if !seated.is_empty() {
        let mut all = seated_of_built(d, sp, &sides, &orphan_set, upf);
        all.extend(seated);
        gang_on_one_face(d, &pieces, &all, upf);
        spread_collided(d, sp, &sides, &pieces, upf);
    }
    moved
}

/// A level's footprint (sheet units, where its plan is drawn): its built floors' outlines and its
/// shell's boxes (the storey inside its exterior walls, `bspec` `shells`): a bay the floor
/// doesn't reach is still the building's.
#[derive(Clone, Debug, Default)]
struct Footprint {
    polys: Vec<Vec<Vec2>>,
    boxes: Vec<[f64; 4]>,
    /// How far `model.build` moved its level's floors to stack them (drawing units), when it
    /// built one: a level that borrows this footprint (a roof's, drawn on a sheet of its own)
    /// compares its stacked elements here less this, in this level's plan.
    stacked: Option<Vec2>,
}

impl Footprint {
    /// How far `p` is outside it (0 inside).
    fn outside(&self, p: Vec2) -> f64 {
        let in_box = |b: &[f64; 4]| {
            let dx = (b[0].min(b[2]) - p.x).max(p.x - b[0].max(b[2])).max(0.0);
            let dy = (b[1].min(b[3]) - p.y).max(p.y - b[1].max(b[3])).max(0.0);
            dx.hypot(dy)
        };
        let boxes = self.boxes.iter().map(in_box).fold(f64::INFINITY, f64::min);
        if self.polys.is_empty() { boxes } else { outside_by(&self.polys, p).min(boxes) }
    }
    fn is_empty(&self) -> bool {
        self.polys.is_empty() && self.boxes.is_empty()
    }
    /// Its plan extent (lower left, upper right); None when empty.
    fn extent(&self) -> Option<(Vec2, Vec2)> {
        let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
        let pts = self.polys.iter().flatten().copied().chain(self.boxes.iter().flat_map(|b| [Vec2::new(b[0], b[1]), Vec2::new(b[2], b[3])]));
        for p in pts.filter(|p| p.is_finite()) {
            lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        (lo.x <= hi.x && lo.y <= hi.y).then_some((lo, hi))
    }
    /// The larger side of its plan extent (drawing units; 0 when empty): how wide the building is.
    fn span(&self) -> f64 {
        self.extent().map_or(0.0, |(lo, hi)| (hi.x - lo.x).max(hi.y - lo.y))
    }
    /// How far `p` is outside its plan extent (0 within it; infinite when empty): a point between
    /// its walls is within it, whatever the footprint holds of the floor.
    fn beyond(&self, p: Vec2) -> f64 {
        self.extent().map_or(f64::INFINITY, |(lo, hi)| {
            let dx = (lo.x - p.x).max(p.x - hi.x).max(0.0);
            let dy = (lo.y - p.y).max(p.y - hi.y).max(0.0);
            dx.hypot(dy)
        })
    }
}

/// An element this many times the building's width (its level's footprint's larger side) outside
/// it is no part of the building or its grounds as placed: its view was laid in the wrong place
/// (a sheet that did not register onto the level's plan keeps its own page position).
pub(crate) const FAR_SPANS: f64 = 2.0;

/// A view that did not register stands off the building as a whole, by its page position: its
/// devices count as such only when they stand more than this many times the building's width
/// beyond its extent. Nearer ones are just outside (a canopy's lights, a site light by the door):
/// built and flagged `misplaced`, however few its sheet lists (fix-objects-far-outside-building-rw1).
pub(crate) const VIEW_OFF_SPANS: f64 = 1.0;

/// Whether an element `off` (drawing units) outside a footprint `span` wide is far off the
/// building ([`FAR_SPANS`]).
pub(crate) fn far_off(off: f64, span: f64) -> bool {
    off.is_finite() && span.is_finite() && span > 0.0 && off > FAR_SPANS * span
}

/// Each level's footprint where the plans draw it (its floors, its shell, its corridors and
/// stairs), for asking whether a point is outside the building (Q6546: an outside wall has no
/// floor past it).
pub(crate) struct Footprints(HashMap<String, Footprint>);

impl Footprints {
    pub(crate) fn of(d: &Drawing, sp: &BuildingSpec) -> Self {
        Self(footprints(d, sp))
    }

    /// Whether `level` has a footprint.
    pub(crate) fn has(&self, level: &str) -> bool {
        self.0.get(&level.to_ascii_lowercase()).is_some_and(|f| !f.is_empty())
    }

    /// How far `p` (drawing units, on the plans) is outside `level`'s footprint (0 inside); None
    /// when the level has none.
    pub(crate) fn outside(&self, level: &str, p: Vec2) -> Option<f64> {
        self.0.get(&level.to_ascii_lowercase()).filter(|f| !f.is_empty()).map(|f| f.outside(p))
    }
}

/// Each level's footprint, by its name in lower case.
fn footprints(d: &Drawing, sp: &BuildingSpec) -> HashMap<String, Footprint> {
    let mut out: HashMap<String, Footprint> = HashMap::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("floor")).take(MAX_ELEMENTS) {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let Some(level) = super::bspec::made_level(e) else { continue };
        let off = super::bspec::stacked_by(e);
        let polys = super::validate::plan_quads(m).into_iter().map(|q| q.into_iter().map(|v| v - off).collect::<Vec<Vec2>>());
        let fp = out.entry(level.to_ascii_lowercase()).or_default();
        fp.polys.extend(polys.filter(|q| q.len() >= 3));
        fp.stacked.get_or_insert(off);
    }
    // The shells by their levels (named as the spec names them, or by their number).
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    for (name, boxes) in &sp.shells {
        let level = sp
            .levels
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(name.trim()))
            .or_else(|| sp.levels.iter().find(|l| !digits(name).is_empty() && digits(&l.name) == digits(name)));
        if let Some(l) = level {
            out.entry(l.name.to_ascii_lowercase()).or_default().boxes.extend(boxes.iter().filter(|b| b.iter().all(|v| v.is_finite())).copied());
        }
    }
    // Its corridors, stairs and lobbies: inside the building, though outside its rooms' walls
    // (fix-grid-bubble-as-fixture-rw1). They add to a footprint its floors or shell give; a
    // level with neither has none (its corridors alone are not its building).
    for c in &sp.circulation {
        let Some(l) = sp.levels.iter().find(|l| l.name.eq_ignore_ascii_case(c.level.trim())) else { continue };
        let Some(fp) = out.get_mut(&l.name.to_ascii_lowercase()).filter(|f| !f.is_empty()) else { continue };
        fp.boxes.extend(c.rects.iter().map(|[a, b]| [a[0], a[1], b[0], b[1]]).filter(|b| b.iter().all(|v| v.is_finite())));
    }
    out
}

/// The footprint of `level`; else (a roof's, which has no floor of its own) those of every level
/// below with one, each with its level's name: a roof covers the building under it, a mezzanine
/// and the storey round it alike (Q6396: a roof was judged by a mezzanine's footprint alone).
fn footprints_of<'a>(fps: &'a HashMap<String, Footprint>, sp: &BuildingSpec, level: &str) -> Vec<(&'a Footprint, Option<String>)> {
    if let Some(f) = fps.get(&level.to_ascii_lowercase()).filter(|f| !f.is_empty()) {
        return vec![(f, None)];
    }
    let Some(el) = sp.level(level).map(|l| l.elevation_ft) else { return Vec::new() };
    sp.levels
        .iter()
        .filter(|l| l.elevation_ft < el)
        .filter_map(|l| Some((fps.get(&l.name.to_ascii_lowercase()).filter(|f| !f.is_empty())?, Some(l.name.clone()))))
        .collect()
}

/// A point of `level`'s plan in the plan of `below` (whose footprint it is judged by), by the
/// moves `model.build` stacks the two by ([`super::bspec::stack_offsets`], from the drawing
/// before it stacks): a roof plan is on a sheet of its own, far from the storey's (Q6396). The
/// point itself when either move is unknown.
fn in_plan_of(stack: &[(String, Vec2)], level: &str, below: &str, p: Vec2) -> Vec2 {
    let off = |n: &str| stack.iter().find(|(l, _)| l.eq_ignore_ascii_case(n)).map(|(_, o)| *o);
    match (off(level), off(below)) {
        (Some(a), Some(b)) if (a - b).x.is_finite() && (a - b).y.is_finite() => p + a - b,
        _ => p,
    }
}

/// How far `p` is outside `polys` (0 inside one).
fn outside_by(polys: &[Vec<Vec2>], p: Vec2) -> f64 {
    if polys.iter().any(|q| cadaddy_geom::point_in_polygon(q, p)) {
        return 0.0;
    }
    polys
        .iter()
        .flat_map(|q| (0..q.len()).filter_map(move |i| Some((*q.get(i)?, *q.get((i + 1) % q.len())?))))
        .map(|(a, b)| {
            let ab = b - a;
            let len2 = ab.x * ab.x + ab.y * ab.y;
            let t = if len2 > 0.0 { (((p - a).x * ab.x + (p - a).y * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
            p.dist(a + ab * t)
        })
        .fold(f64::INFINITY, f64::min)
}

/// A built element outside its level's footprint: its handle, part, level, plan point (feet, its
/// level's plan) and how far outside.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Outlier {
    pub handle: Handle,
    pub part: String,
    pub level: String,
    pub at_ft: [f64; 2],
    pub outside_ft: f64,
    /// Farther outside than the building is wide ([`far_off`]): from a view that did not
    /// register onto its level's plan.
    pub far: bool,
}

impl Outlier {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "handle": self.handle.hex(),
            "part": self.part,
            key::LEVEL: self.level,
            "at_ft": [round2(self.at_ft[0]), round2(self.at_ft[1])],
            "outside_ft": round2(self.outside_ft),
            "far": self.far,
        })
    }
}

/// Built parts that reach past the floors by design (the site, the roof's overhangs).
const ENVELOPE_PARTS: [&str; 5] = ["floor", "ground", "roof", "parapet", "cricket"];

/// Every built element whose plan middle lies more than [`OUTSIDE_FLOOR_FT`] outside its level's
/// footprint ([`Footprint`]: its floor and its shell; else the nearest one below's: a roof
/// level's), farthest first: what a build put outside the building (a sheet placed wrong, a site
/// item). None when the build made no floors and has no shells.
pub(crate) fn outside_floors(d: &Drawing, sp: &BuildingSpec) -> Vec<Outlier> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let fps = footprints(d, sp);
    if fps.values().all(Footprint::is_empty) {
        return Vec::new();
    }
    let mut out = Vec::new();
    // Site gear (the utility's transformer) and its pad stand outside the building by design.
    let site: std::collections::BTreeSet<String> = sp
        .mep
        .equipment
        .iter()
        .filter(|e| super::utilityxfmr::is_site(e) || e.sources.contains_key(super::sitework::MARK))
        .flat_map(|e| [e.tag.to_ascii_uppercase(), format!("PAD-{}", e.tag.to_ascii_uppercase())])
        .collect();
    // The built elements come after the sheets' objects: every object is looked at, the built
    // ones counted.
    for (e, part) in d.model.iter().filter_map(|e| super::wallgen::made_as(e).map(|p| (e, p))).take(MAX_ELEMENTS) {
        if ENVELOPE_PARTS.contains(&part.as_str()) {
            continue;
        }
        // Site work (a trade's site plan's: pole lights, their poles and bases, site runs).
        if super::bimlook::made_tag(e, "tag").is_some_and(|t| t.starts_with(super::sitework::CONCRETE_PREFIX))
            || props::read(&e.common.xdata).get(super::sitework::MARK).is_some()
        {
            continue;
        }
        if !site.is_empty() && super::bimlook::made_tag(e, "tag").is_some_and(|t| site.contains(&t.trim().to_ascii_uppercase())) {
            continue;
        }
        let Some(level) = super::bspec::made_level(e) else { continue };
        let under = footprints_of(&fps, sp, &level);
        if under.is_empty() {
            continue;
        }
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        // In its level's plan; a stacked element against another level's footprint (a roof's
        // over the storeys under it, Q6396: its plan is on a sheet of its own) in that level's.
        let own = super::bspec::stacked_by(e);
        let c = b.center() - own;
        let off = under
            .iter()
            .map(|(fp, other)| match fp.stacked {
                Some(theirs) if other.is_some() && own.len() > 1e-9 => fp.outside(b.center() - theirs),
                _ => fp.outside(c),
            })
            .fold(f64::INFINITY, f64::min)
            / upf;
        if off.is_finite() && off > OUTSIDE_FLOOR_FT {
            let base = sp.level(&level).and_then(|l| l.base).map_or(Vec2::new(0.0, 0.0), |[x, y]| Vec2::new(x, y));
            let far = far_off(off, under.iter().map(|(fp, _)| fp.span()).fold(0.0, f64::max) / upf);
            out.push(Outlier { handle: e.handle, part, level, at_ft: [(c.x - base.x) / upf, (c.y - base.y) / upf], outside_ft: off, far });
        }
    }
    out.sort_by(|a, b| b.outside_ft.total_cmp(&a.outside_ft));
    out
}

/// A device this far outside its level's footprint (feet) is no part of the building as placed: it is
/// built where it was read and flagged `misplaced`, and the job lists it.
pub(crate) const OUTSIDE_FLOOR_FT: f64 = 2.0;

/// At most this many devices outside the building are checked for a grid bubble under them; the
/// rest are built and flagged.
const MAX_BUBBLE_CHECKS: usize = 512;
/// A wall piece is there at a device's height when the height is within this of its bottom or
/// top (inches).
const PIECE_SLACK_IN: f64 = 1.0;
/// A symbol this close to its wall's centreline (a fraction of half the wall's thickness) says
/// nothing of the side it is on.
const CENTRE_BAND: f64 = 0.25;
/// A symbol in [`CENTRE_BAND`] further than this (inches) off the centreline leans to that side.
const LEAN_EPS_IN: f64 = 0.01;
/// Other devices of its circuit this near (feet) say which side of a wall a device serves.
const CIRCUIT_NEAR_FT: f64 = 25.0;

/// Build the spec's read devices as elements (a box at the symbol at its mounting height, on
/// 3D-Devices, part `device`) with what was read about each. Levels drawn on another sheet are
/// skipped (their plans are not in this drawing).
///
/// Each device's height comes from the documents in order (Q6158): its own AFF note on its
/// plan, the interior elevation of its room, its typical room's enlarged plan note, the legend
/// row of its mark, the general notes' heights (a list's item naming it), a project rule; else
/// the rules data's usual height for its kind, marked a default. A ceiling device sits at the
/// ceiling over it, a floor fixture on the floor. A wall device is set in the face of its wall
/// (its box's face flush with the wall's finished face on the side of the room it serves): the
/// wall piece there at its height, along the wall where its symbol is; the side is its symbol's,
/// else its circuit's other devices', else the wall's left. One outside its level's footprint is
/// flagged `misplaced`.
pub(crate) fn build_devices(d: &mut Drawing, sp: &BuildingSpec) -> DeviceBuild {
    build_devices_where(d, sp, None)
}

/// A device tag [`build_devices_where`] and [`rebuild_devices_where`] build (`None`: every one).
pub(crate) type DevicePick<'a> = Option<&'a dyn Fn(&cadaddy_walk3d::tags::ElementTag) -> bool>;

/// [`build_devices`] for the read devices `only` picks; the others still count as context (their
/// circuits say which side of a wall a device serves) but are not built.
pub(crate) fn build_devices_where(d: &mut Drawing, sp: &BuildingSpec, only: DevicePick<'_>) -> DeviceBuild {
    use super::mountlist::Datum;
    use super::validate_height as vh;
    let mut report = DeviceBuild::default();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let devices: Vec<&cadaddy_walk3d::tags::ElementTag> = sp.tags.iter().filter(|t| read_device(t)).take(MAX_DEVICES).collect();
    if devices.is_empty() {
        return report;
    }
    let field = |t: &cadaddy_walk3d::tags::ElementTag, k: &str| t.fields.get(k).map(|f| f.value.trim().to_string()).filter(|v| !v.is_empty());
    let marks: Vec<String> = devices.iter().filter_map(|t| field(t, "type")).collect();
    let heights = mount_heights(d, &marks);
    // The documents' panels: a circuit label naming another feeds from none (Q6319).
    let known_panels = super::breakers::documented_panels(sp);
    // The schedules' names and the typical panels' copies, for a circuit printed as a whole
    // schedule cell (Q6733).
    let cells = super::circuitcell::Panels::of(sp);
    // What the validator reads the documents for: the same heights, the same order.
    let ask_kind = |t: &cadaddy_walk3d::tags::ElementTag| -> String {
        let own = t.kind.trim().replace(' ', "_");
        if own.is_empty() || own == "device" { kind_of(&field(t, "type").unwrap_or_default()).replace(' ', "_") } else { own }
    };
    let mark_set: std::collections::BTreeSet<String> = marks.iter().map(|m| m.trim().to_ascii_uppercase()).collect();
    let mut docs = vh::DocHeights::of(d, sp, &mark_set);
    let points: Vec<(String, String, Vec2)> = devices
        .iter()
        .filter_map(|t| {
            let h = field(t, "symbol")?;
            let e = Handle::parse_hex(&h).and_then(|x| d.model.get(x))?;
            Some((h.to_ascii_uppercase(), ask_kind(t), vh::sheet_point(d, e)?))
        })
        .collect();
    docs.tie(&points);
    let layer = super::wallgen::layer_of(cadaddy_walk3d::Part::Device);
    if d.layer(layer).is_none() {
        d.layers.push(cadaddy_doc::Layer { name: layer.into(), color: cadaddy_doc::color::Color::Index(30), ..cadaddy_doc::Layer::default() });
    }
    // The built ceilings (rooms', the reflected ceiling plans'), for what hangs at the ceiling: a
    // luminaire, a smoke detector. Their level, plan extent and underside.
    let ceilings = built_ceilings(d);
    let clear_rule = ClearOfWalls::read();
    let exit_rule = ExitOverDoor::read();
    let build_head_ft = sp.openings.door_head_ft;
    // A wall device's clearance under its room's ceiling (Q6520).
    let under_rule = super::underceiling::Rule::load();
    let conn_rule = super::equipconn::Numbers::read();
    // The built walls' pieces, for setting a wall device in its wall's face; the floors, for what
    // lies outside the building.
    let pieces = host_pieces(d, upf);
    let sides = Sides::of(d, sp);
    let fps = footprints(d, sp);
    // How the levels stack (before the build stacks them): a roof's devices are judged by the
    // storey's footprint in the storey's plan.
    let stack = super::bspec::stack_offsets(d, sp);
    let by_circuit = circuit_points(sp, &devices);
    // Each sheet's devices on each level and how many of them stand outside its footprint; the
    // devices outside it held back until every one is seen (whether their sheet registered, and
    // whether a mark is a grid bubble's label).
    let mut sheet_outside: HashMap<(String, String), (usize, usize, usize)> = HashMap::new();
    let mut held: Vec<Held> = Vec::new();
    // The wall devices seated, for setting a drawn gang on one face (Q6561).
    let mut seated: Vec<Seated> = Vec::new();
    for t in devices {
        if only.is_some_and(|f| !f(t)) {
            continue;
        }
        let Some(level) = sp.level(&t.level).filter(|l| l.sheet.is_none()) else { continue };
        let mark = field(t, "type").unwrap_or_default();
        // What its sheet made it (a fire alarm plan's `S`), else what its mark says.
        let kind = match Kind::parse(&t.kind.replace('_', " ")) {
            k @ (Kind::FireAlarmDeviceWords | Kind::PlumbingFixtureWords) => k,
            _ => Kind::parse(kind_of(&mark)),
        };
        let vkind = ask_kind(t);
        let name = field(t, "fixture").or_else(|| field(t, key::DEVICE_TYPE));
        let legend_words = docs.legend_words(&mark).join(" ").to_ascii_uppercase();
        let read_at = Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf);
        let sheet_name = field(t, "sheet").unwrap_or_default();
        let (placed, registered) = register(sp, &sheet_name, level, read_at);
        let (x, y) = (placed.x, placed.y);
        // How it is mounted: as read (a luminaire's submittal, a detector's sheet), a fire alarm
        // detector its legend calls one, a fixture set on the floor, a floor box.
        let fixture_words = format!("{} {} {mark}", name.clone().unwrap_or_default(), field(t, key::DEVICE_TYPE).unwrap_or_default());
        let detector = kind == Kind::FireAlarmDeviceWords
            && (legend_words.contains("SMOKE DETECTOR") || legend_words.contains("HEAT DETECTOR") || legend_words.contains("DETECTOR AND"))
            && !legend_words.contains("DUCT");
        // A luminaire built into casework or millwork (its plan draws its junction box): in the
        // casework at its documented height, never hung from the ceiling or set in a wall face.
        let in_casework = field(t, "mount").as_deref() == Some(super::readers::CASEWORK_MOUNT);
        // Site work (a pole light): at its pole's top, as its site plan and schedule give it.
        let site = field(t, super::sitework::MARK);
        let mount = match field(t, "mount").as_deref() {
            Some("pole") => Mount::Ceiling,
            Some("ceiling") => Mount::Ceiling,
            Some("wall") => Mount::Wall,
            _ if in_casework => Mount::Wall,
            Some("floor") => Mount::Floor,
            _ if detector => Mount::Ceiling,
            // An exhaust fan's connection is at the fan, in the ceiling.
            _ if kind == Kind::EquipmentConnectionWords && mark.to_ascii_uppercase().starts_with("EF") => Mount::Ceiling,
            _ if kind == Kind::PlumbingFixtureWords && floor_fixture(&fixture_words) => Mount::Floor,
            _ if fixture_words.to_ascii_uppercase().contains("FLOOR BOX") => Mount::Floor,
            _ => Mount::Wall,
        };
        let symbol_hex = field(t, "symbol").unwrap_or_default();
        let room_no = field(t, key::ROOM);
        let ask = vh::Ask {
            handle: &symbol_hex,
            kind: &vkind,
            mark: Some(mark.as_str()).filter(|m| !m.is_empty()),
            room_number: room_no.as_deref(),
            room_name: None,
            trade: match vkind.as_str() {
                "plumbing_fixture" | "plumbing_stack" => "plumbing",
                "thermostat" => "mechanical",
                _ => "electrical",
            },
            record: None,
            name: name.as_deref(),
            ada: vh::is_ada(Some(mark.as_str()), name.as_deref()),
        };
        let found = |f: vh::Found, from: &'static str, source: SourceKind| Chosen {
            inches: f.inches,
            from,
            source,
            doc: [f.what.as_str(), f.text.as_deref().unwrap_or_default()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(": "),
            datum: f.datum,
        };
        // Its typical room's enlarged plan note (`44" AFF` by it), unless it is a connection's
        // height the job assumed.
        let note = field(t, key::MOUNT_HEIGHT_NOTE).unwrap_or_default();
        let enlarged = field(t, key::MOUNT_HEIGHT_IN)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .filter(|_| !note.starts_with("connection at"))
            .map(|inches| {
                let equipment = note.starts_with("connection to");
                // Its note's own words when they give one height to its top or bottom (a value
                // already turned to its middle is not measured to its top a second time).
                let inches = super::mountlist::as_written(&note).map_or(inches, |(h, _)| h);
                Chosen {
                    inches,
                    from: if equipment { "equipment" } else { "enlarged_plan_note" },
                    source: if equipment { SourceKind::Computed } else { SourceKind::Note },
                    doc: if note.is_empty() { "printed by it on its typical room's plan".into() } else { note.clone() },
                    datum: Datum::of(&note),
                }
            });
        let known = heights.get(&mark.to_ascii_uppercase()).filter(|h| h.source != SourceKind::Default);
        // A luminaire's height its fixture schedule row gives (`7'-6" AFF` in its installation).
        let scheduled = {
            let ty = super::lightsched::type_of(&mark);
            sp.mep.fixture_schedule.iter().find(|r| !ty.is_empty() && r.tag == ty).and_then(|r| {
                Some(Chosen {
                    inches: mount_height_in(&r.installation)?,
                    from: "fixture_schedule",
                    source: SourceKind::Schedule,
                    doc: format!("{} type {}: {}", r.source, r.tag, r.installation),
                    datum: Datum::of(&r.installation),
                })
            })
        };
        let plausible = |c: &Chosen| c.inches.is_finite() && (0.0..=240.0).contains(&c.inches);
        // The documents, in order.
        let documented = || -> Option<Chosen> {
            docs.own_note(&symbol_hex)
                .map(|f| found(f, "own_note", SourceKind::Note))
                .or_else(|| docs.elevation_of(&ask, true).map(|f| found(f, "elevation", SourceKind::Print)))
                .or_else(|| enlarged.as_ref().map(|c| Chosen { doc: c.doc.clone(), ..*c }))
                .or_else(|| scheduled.as_ref().map(|c| Chosen { doc: c.doc.clone(), ..*c }))
                .or_else(|| docs.legend_of(&ask).map(|f| found(f, "legend", SourceKind::Legend)))
                .or_else(|| {
                    known.filter(|h| h.source == SourceKind::Legend).map(|h| Chosen {
                        inches: h.inches,
                        from: "legend",
                        source: SourceKind::Legend,
                        doc: h.doc.clone(),
                        datum: Datum::of(&h.doc),
                    })
                })
                .or_else(|| docs.notes_of(&ask, None).map(|f| found(f, "general_notes", SourceKind::Note)))
                .or_else(|| {
                    known.map(|h| Chosen { inches: h.inches, from: "general_notes", source: h.source, doc: h.doc.clone(), datum: Datum::of(&h.doc) })
                })
                .or_else(|| docs.rule_of(&ask, &d.project_rules).map(|f| found(f, "project_rule", SourceKind::Rule)))
                .filter(plausible)
        };
        // Drawn clear of every wall, a luminaire, sensor, detector or exit sign hangs from the
        // ceiling over it (a wall it isn't on can't hold it); one its documents put on a wall,
        // only when its schedule, legend or type allows a ceiling too (`CEILING/VARIES`), and
        // never one a document gives a wall height (a note's `44" AFF`).
        let (installation, described) = {
            let ty = super::lightsched::type_of(&mark);
            sp.mep
                .fixture_schedule
                .iter()
                .find(|r| !ty.is_empty() && r.tag == ty)
                .map(|r| (r.installation.clone(), r.description.clone()))
                .unwrap_or_default()
        };
        // An exit sign no document gives a height goes over its door's head (Q6737).
        let exit_sign = exit_rule.is_exit_sign(&[kind.as_str(), vkind.as_str()], &format!("{fixture_words} {legend_words} {described}"));
        let stated_wall = field(t, "mount").as_deref() == Some("wall");
        let gap_ft = wall_face_gap(&pieces, &level.name, Vec2::new(x, y), (level.elevation_ft + WALL_BOX_FT) * upf).map(|g| g / upf);
        let hung = (mount == Mount::Wall
            && !in_casework
            && gap_ft.is_some_and(|g| g > clear_rule.wall_ft)
            && clear_rule.can_hang(&[kind.as_str(), vkind.as_str()], &format!("{fixture_words} {legend_words} {described}"))
            && (!stated_wall || clear_rule.allows_ceiling(&format!("{installation} {fixture_words} {legend_words}")))
            && documented().is_none_or(|c| c.inches >= WALL_BOX_FT * 12.0))
        .then(|| {
            format!(
                "drawn {:.1} ft from the nearest wall face{}: hung from the ceiling ({})",
                gap_ft.unwrap_or_default(),
                if stated_wall && !installation.trim().is_empty() {
                    format!(", its schedule's installation {}", installation.trim())
                } else {
                    String::new()
                },
                clear_rule.why
            )
        });
        let mount = if hung.is_some() {
            report.hung += 1;
            Mount::Ceiling
        } else {
            mount
        };
        // The connection of a piece of ceiling equipment (a ceiling exhaust fan's): at its
        // housing, above the ceiling over it, as the equipment and the ceiling stand on this
        // build, never at a height fixed earlier (Q6521).
        let at_equipment = (kind == Kind::EquipmentConnectionWords || Kind::parse(&t.kind) == Kind::EquipmentConnection)
            .then(|| {
                let floor = level.elevation_ft * upf;
                let over = |q: Vec2| ceiling_over(&ceilings, &level.name, q, floor, upf);
                super::equipconn::place(t, &sp.mep.equipment, level, read_at, placed, upf, BOX_IN, &over, &conn_rule)
            })
            .flatten();
        let mount = if at_equipment.is_some() { Mount::Ceiling } else { mount };
        // A hoistway's device (Q6615): its height from the pit floor or the top landing, a
        // ceiling-mounted one at the pit's top or the hoistway's ceiling.
        let shaft = field(t, "hoistway_part").and_then(|_| {
            let floor_ft = field(t, "mount_floor_ft")?.parse::<f64>().ok().filter(|v| v.is_finite())?;
            let ceiling_in = field(t, "hoistway_ceiling_in").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
            Some((floor_ft, ceiling_in, field(t, "hoistway_basis").unwrap_or_default()))
        });
        let floor = shaft.as_ref().map_or(level.elevation_ft, |s| s.0) * upf;
        let height: Chosen = match mount {
            Mount::Ceiling => {
                // A printed height of 7' and up (a wall-hung detector's, a high fixture's) first;
                // else the underside of the ceiling over it (the smallest: a soffit in a room),
                // else its level's ceiling.
                let over = ceiling_over(&ceilings, &level.name, Vec2::new(x, y), floor, upf);
                let what = if kind == Kind::FireAlarmDeviceWords {
                    "a detector"
                } else if hung.is_some() {
                    "a device drawn clear of the walls"
                } else {
                    "a luminaire"
                };
                documented().filter(|c| c.inches >= WALL_BOX_FT * 12.0).unwrap_or_else(|| match over {
                    Some(inches) => Chosen {
                        inches,
                        from: "ceiling",
                        source: SourceKind::Rule,
                        doc: format!("{what}: at the ceiling over it"),
                        datum: Datum::Top,
                    },
                    None if level.ceiling_ft.is_finite() && level.ceiling_ft > 6.0 => Chosen {
                        inches: level.ceiling_ft * 12.0,
                        from: "ceiling",
                        source: SourceKind::Rule,
                        doc: format!("{what}: at its level's ceiling"),
                        datum: Datum::Top,
                    },
                    None if exit_sign => exit_rule.over_door(&pieces, &level.name, Vec2::new(x, y), floor, upf, build_head_ft),
                    None => {
                        let (inches, datum, why) = rules_default(kind.as_str(), &fixture_words);
                        Chosen { inches, from: "default", source: SourceKind::Default, doc: format!("rules data: {why}"), datum }
                    }
                })
            }
            // A floor box is flush in the floor (a wall height the general notes give a
            // receptacle is not its own); its keynote, else its words, say so.
            Mount::Floor if fixture_words.to_ascii_uppercase().contains("FLOOR BOX") => Chosen {
                inches: 0.0,
                from: "floor",
                source: if t.fields.get("mount").is_some_and(|f| f.source == "note") { SourceKind::Note } else { SourceKind::Print },
                doc: field(t, key::KEYNOTE)
                    .map_or_else(|| "a floor box: flush in the floor".to_string(), |k| format!("a floor box, flush in the floor: {k}")),
                datum: Datum::Bottom,
            },
            Mount::Floor => documented().filter(|c| c.inches <= 48.0).unwrap_or_else(|| Chosen {
                inches: 0.0,
                from: "floor",
                source: if name.is_some() { SourceKind::Schedule } else { SourceKind::Print },
                doc: format!(
                    "on the floor: {}",
                    name.clone().map_or_else(|| format!("a {mark} is set in the floor"), |n| format!("its schedule's {}", n.to_ascii_lowercase()))
                ),
                datum: Datum::Bottom,
            }),
            // An exit sign on a wall: its own document's height, else over its door's head
            // (Q6737), never a receptacle's height or a lower one a note gives another device.
            Mount::Wall if exit_sign => documented()
                .filter(|c| exit_rule.takes(c))
                .unwrap_or_else(|| exit_rule.over_door(&pieces, &level.name, Vec2::new(x, y), floor, upf, build_head_ft)),
            Mount::Wall => {
                // A luminaire on a wall (an exit sign, a sconce, a wall pack): 7'-6" unless printed.
                let wall_light = (field(t, "mount").as_deref() == Some("wall")).then(|| Chosen {
                    inches: WALL_LUMINAIRE_IN,
                    from: "wall_luminaire_rule",
                    source: SourceKind::Rule,
                    doc: "a wall luminaire (exit sign, sconce): 7'-6\" over the floor".into(),
                    datum: Datum::Centre,
                });
                // (A lower printed height is a receptacle's or a switch's by it, unless the documents
                // measure it for the luminaire itself: an elevation's sconce.)
                let lowest = if wall_light.is_some() { 72.0 } else { 0.0 };
                let its_own = |c: &Chosen| wall_light.is_some() && c.doc.to_ascii_lowercase().contains("luminaire");
                // Its legend row's words count for which usual height it takes (a wall-switch
                // sensor's switch box, Q6520); a plumbing fixture's go by its own name only.
                let default_words =
                    if kind == Kind::PlumbingFixtureWords { fixture_words.clone() } else { format!("{fixture_words} {legend_words} {described}") };
                documented().filter(|c| c.inches >= lowest || its_own(c)).or(wall_light).unwrap_or_else(|| {
                    let (inches, datum, why) = rules_default(if in_casework { CASEWORK_LUMINAIRE } else { kind.as_str() }, &default_words);
                    Chosen { inches, from: "default", source: SourceKind::Default, doc: format!("rules data: {why}"), datum }
                })
            }
        };
        // A hoistway's ceiling-mounted device: at the pit's top or under the hoistway's ceiling.
        let height =
            match shaft.as_ref().filter(|_| mount == Mount::Ceiling && at_equipment.is_none()).and_then(|(_, c, basis)| c.map(|c| (c, basis))) {
                Some((inches, basis)) => Chosen { inches, from: "hoistway", source: SourceKind::Rule, doc: basis.clone(), datum: Datum::Top },
                None => height,
            };
        // A pole light's height is its pole's top (the site work step's, as its schedule and the
        // rules give it), above any storey's.
        let height = match site.as_ref().and_then(|_| {
            let inches = field(t, key::MOUNT_HEIGHT_IN)?.parse::<f64>().ok().filter(|v| v.is_finite() && (0.0..=1_800.0).contains(v))?;
            let source =
                if t.fields.get(key::MOUNT_HEIGHT_IN).is_some_and(|f| f.source == "schedule") { SourceKind::Schedule } else { SourceKind::Rule };
            let doc = field(t, key::MOUNT_HEIGHT_NOTE).unwrap_or_else(|| "site work".into());
            Some(Chosen { inches, from: "site_work", source, doc, datum: if mount == Mount::Floor { Datum::Bottom } else { Datum::Top } })
        }) {
            Some(c) => c,
            None => height,
        };
        let height = match &at_equipment {
            Some(a) => Chosen { inches: a.middle_in(), from: "equipment", source: SourceKind::Rule, doc: a.basis.clone(), datum: Datum::Centre },
            None => height,
        };
        *report.heights.entry(height.from).or_default() += 1;
        if height.source == SourceKind::Default {
            *report.defaults.entry(vkind.clone()).or_default() += 1;
            if kind == Kind::PlumbingFixtureWords && report.fixture_defaults.len() < MAX_FIXTURE_DEFAULT_TYPES {
                let ty = [mark.trim(), name.as_deref().unwrap_or("").trim()].iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(" ");
                *report.fixture_defaults.entry(if ty.is_empty() { "untyped".into() } else { ty }).or_default() += 1;
            }
        }
        let (w, l, bh) = (BOX_IN[0] * upf / 12.0, BOX_IN[1] * upf / 12.0, BOX_IN[2] * upf / 12.0);
        let at_z = floor + height.inches / 12.0 * upf;
        // The box's bottom and top: its datum at the height; a floor fixture from the floor up.
        let (z0, z1) = match (mount, height.datum) {
            (Mount::Floor, _) => (floor, floor + (height.inches / 12.0 * upf).max(upf / 12.0)),
            (_, Datum::Top) => (at_z - bh, at_z),
            (_, Datum::Bottom) => (at_z, at_z + bh),
            (_, Datum::Centre) => (at_z - bh / 2.0, at_z + bh / 2.0),
        };
        let zc = (z0 + z1) / 2.0;
        // A wall device in its wall: the piece there at its height, its side.
        let wall_kind = kind.is_any(&[
            Kind::Device,
            Kind::Switch,
            Kind::LowVoltageOutletWords,
            Kind::FireAlarmDeviceWords,
            Kind::Thermostat,
            Kind::PlumbingFixtureWords,
        ]) || field(t, "mount").as_deref() == Some("wall")
            || (exit_sign && mount == Mount::Wall)
            // On a wall by its type (a door holder, a pull station, a fire alarm module), no
            // document saying otherwise (Q6957).
            || (mount == Mount::Wall && on_face().wall_kind(&[kind.as_str(), vkind.as_str()]));
        // A wall device up to 8' high; one a document puts higher (a wall pack at 8'-0", a high
        // sconce) up to its level's next floor.
        let documented_height = !matches!(height.source, SourceKind::Default | SourceKind::Rule);
        let storey_in = level.height_ft * 12.0 - BOX_IN[2];
        let highest = if (documented_height || height.from == "door_head_rule") && storey_in.is_finite() {
            storey_in.max(WALL_BOX_FT * 12.0 + 12.0)
        } else {
            WALL_BOX_FT * 12.0 + 12.0
        };
        // (A box its keynote puts low in the wall under a unit is still in the wall.)
        let low_in_wall = documented_height && field(t, "placement").is_some();
        // A connection set at its unit (a roof unit's: `connection to HP-7 at the unit`) is on
        // the unit, in no wall.
        let at_unit = field(t, key::MOUNT_HEIGHT_NOTE).is_some_and(|n| n.starts_with("connection to") && n.contains("at the unit"));
        let on_wall =
            wall_kind && !at_unit && !in_casework && mount == Mount::Wall && (height.inches > FLOOR_BOX_IN || low_in_wall) && height.inches < highest;
        let p = Vec2::new(x, y);
        let circuit = field(t, key::CIRCUIT).map(|c| split_switch_leg(&c).0);
        let others = circuit_near(&by_circuit, circuit.as_deref(), &t.level, p, upf);
        let documented_room = field(t, key::ROOM);
        // Any wall within 6' (and else a face of its room) for a kind always on a wall, or one its
        // documents mount on a wall (Q6957); a device of no known kind may stand in the room.
        let by_type = on_face().wall_kind(&[kind.as_str(), vkind.as_str()]);
        let far_ok = !Kind::Device.is(&vkind) || stated_wall || by_type;
        let within = Within { room: stated_wall || by_type, shaft: field(t, "hoistway_part").is_some() };
        let placed_on =
            on_wall.then(|| seat_in(&pieces, &level.name, p, zc, &others, upf, far_ok, Some((&sides, documented_room.as_deref())), within)).flatten();
        let (centre, along) = match (&at_equipment, &placed_on) {
            (Some(a), _) => (a.centre, a.along),
            (None, Some(st)) => (st.centre, st.along),
            (None, None) => (p, Vec2::new(1.0, 0.0)),
        };
        let (x, y) = (centre.x, centre.y);
        // What it is (Q6315): its element's kind as read (its legend row's, its sheet's), else its
        // mark's; one read only as a device whose mark the light fixture schedule lists is that
        // schedule's luminaire.
        let own = t.kind.replace('_', " ");
        let lum_row = {
            let ty = super::lightsched::type_of(&mark);
            sp.mep.fixture_schedule.iter().find(|r| !ty.is_empty() && r.tag == ty)
        };
        let (what, by_schedule) = if !(own.trim().is_empty() || Kind::parse(&own) == Kind::Device) {
            (own, false)
        } else if let Some(k) = field(t, key::DEVICE_KIND) {
            (k, false)
        } else if kind == Kind::Device && lum_row.is_some() {
            (Kind::Luminaire.to_string(), true)
        } else {
            (kind.to_string(), false)
        };
        let class = super::fixturebody::class_of_kind(&what);
        // A fixture's body (a luminaire, a water closet), sized from what is drawn, else printed,
        // else its kind's usual size; any other device its box.
        let schedule_words = match class {
            Some(super::fixturebody::Class::Light) => {
                lum_row.map(|r| format!("{} {} {}", r.description, r.model, r.installation)).unwrap_or_default()
            }
            _ => [field(t, "fixture"), field(t, "description")].into_iter().flatten().collect::<Vec<_>>().join(" "),
        };
        let words = format!("{what} {fixture_words} {legend_words}");
        let drawn_in = field(t, "drawn_size_in").and_then(|v| super::fixturebody::drawn_size(&v));
        // A plumbing fixture whose place is its drawn symbol (the fixture fit's) stands on that
        // symbol (Q6808): facing the way it is drawn (a water closet's tank behind its bowl), else
        // away from the wall the symbol backs onto, never turned by the nearest wall or slid
        // along it as a box in a wall face is.
        let on_symbol =
            class == Some(super::fixturebody::Class::Plumbing) && (drawn_in.is_some() || field(t, "position_provenance").as_deref() == Some("drawn"));
        let drawn_facing = field(t, "drawn_facing").and_then(|v| unit_of(&v));
        let symbol_face = on_symbol.then(|| {
            let deep = super::fixturebody::deep(&format!("{words} {schedule_words}"));
            symbol_facing(&pieces, &level.name, p, zc, drawn_in, drawn_facing, deep, placed_on.map(|st| st.out), upf)
        });
        let product = field(t, "product_size_in").and_then(|v| size3(&v));
        let apron = field(t, "product_apron_in").and_then(|v| v.trim().parse::<f64>().ok());
        let apron_doc = field(t, "product_apron_doc").unwrap_or_else(|| "the approved submittal".to_string());
        let product_doc = field(t, "product_size_doc").unwrap_or_else(|| "the approved submittal".to_string());
        let drawn_ao = match &symbol_face {
            Some(sf) => drawn_in.map(|d| super::fixturebody::drawn_along_out(d, sf.facing)),
            None => drawn_in,
        };
        let fixture_body = class.and_then(|c| {
            super::fixturebody::body(&super::fixturebody::Ask {
                class: c,
                words: &words,
                schedule: &schedule_words,
                drawn_in: drawn_ao,
                on_wall: placed_on.is_some() || symbol_face.is_some(),
                product: product.map(|v| (v, product_doc.as_str())),
                apron: apron.map(|a| (a, apron_doc.as_str())),
            })
        });
        // Where its body's middle stands on its symbol (Q6808).
        let symbol_centre = symbol_face.as_ref().zip(fixture_body.as_ref()).map(|(sf, b)| {
            let inch = upf / 12.0;
            super::fixturebody::on_symbol(p, sf.facing, drawn_ao.map(|d| d[1] * inch), b.size_in[1] * inch, drawn_facing.is_some())
        });
        let mut m = super::wallgen::empty_mesh();
        match &fixture_body {
            Some(b) => {
                let inch = upf / 12.0;
                let bh = b.size_in[2] * inch;
                // Its height where its documents give it (a water closet's seat, a lavatory's
                // rim): the box's top, bottom or middle there, as before; the body's own height
                // from that datum.
                let (b0, b1) = match (mount, height.datum) {
                    (Mount::Floor, _) if documented_height && height.inches > 0.0 => (z0, z1),
                    (Mount::Floor, _) => (floor, floor + bh),
                    (_, Datum::Top) => (at_z - bh, at_z),
                    (_, Datum::Bottom) => (at_z, at_z + bh),
                    (_, Datum::Centre) => (at_z - bh / 2.0, at_z + bh / 2.0),
                };
                match (drawn_in, &placed_on) {
                    // On its drawn symbol (Q6808): its back on the drawn back where the symbol
                    // draws one, else its centre on the symbol's; facing the symbol's way.
                    _ if symbol_face.is_some() && symbol_centre.is_some() => {
                        if let Some((sf, c)) = symbol_face.as_ref().zip(symbol_centre) {
                            let half = sf.facing.perp() * (b.size_in[0] * inch / 2.0);
                            super::wallgen::add_box(&mut m, c - half, c + half, b.size_in[1] * inch, b0, b1);
                        }
                    }
                    // Where the architectural plan draws it, its drawn outline.
                    (Some(_), _) => {
                        let half = Vec2::new(b.size_in[0] * inch / 2.0, 0.0);
                        super::wallgen::add_box(&mut m, p - half, p + half, b.size_in[1] * inch, b0, b1);
                    }
                    // Against its wall's face, out into its room.
                    (None, Some(st)) => {
                        let face = st.centre + st.out * (w / 2.0);
                        let c = face + st.out * (b.size_in[1] * inch / 2.0);
                        let half = st.along * (b.size_in[0] * inch / 2.0);
                        super::wallgen::add_box(&mut m, c - half, c + half, b.size_in[1] * inch, b0, b1);
                    }
                    (None, None) => {
                        let half = Vec2::new(b.size_in[0] * inch / 2.0, 0.0);
                        super::wallgen::add_box(&mut m, centre - half, centre + half, b.size_in[1] * inch, b0, b1);
                    }
                }
            }
            None => super::wallgen::add_box(&mut m, centre - along * (l / 2.0), centre + along * (l / 2.0), w, z0, z1),
        }
        if m.faces.is_empty() {
            continue;
        }
        // A plumbing fixture on its symbol is where its body stands, hosted by the wall behind
        // it (none: it stands free, an island sink, and that is no review item).
        let (placed_on, on_wall, x, y) = match (&symbol_face, symbol_centre) {
            (Some(sf), Some(c)) => (sf.seat, false, c.x, c.y),
            _ => (placed_on, on_wall, x, y),
        };
        let symbol = Handle::parse_hex(&symbol_hex).unwrap_or(Handle(0));
        let mut xdata = super::wallgen::tag(cadaddy_walk3d::Part::Device, &level.name, symbol);
        xdata.push(RawTag { code: 1000, value: format!("{DEVID}:{}", t.id.chars().take(MAX_DEVID).collect::<String>()) });
        // Its element kind, set when it is made (`elemprops::element_kind` reads it).
        let element = class.map_or("device", super::fixturebody::Class::element_kind);
        xdata.push(RawTag { code: 1000, value: format!("{}:{element}", super::elemprops::ELEMENT_TAG) });
        // What was read about it.
        let sheet = sheet_name.clone();
        let at = Some([read_at.x, read_at.y]);
        let printed = || Source::print(&sheet, at);
        let mut store = Props::default();
        if !mark.is_empty() {
            store.set("type", Prop::new(field(t, key::DEVICE_TYPE).unwrap_or_else(|| kind.to_string()), printed()));
            store.set(key::TYPE_MARK, Prop::new(mark.clone(), printed()));
        }
        // The mark printed by its symbol, as its tag (Q6684): none when it was found by its
        // drawing alone.
        if let Some(tag) = field(t, "tag").filter(|v| !v.trim().is_empty()) {
            store.set("tag", Prop::new(tag, printed()));
        }
        if let Some(v) = &site {
            store.set(super::sitework::MARK, Prop::new(v.clone(), printed()));
        }
        // Built where the plans are silent or wrong: the design value and the basis beside it.
        for k in ["design_value", "corrected_value", "correction_reason", "correction_rule"] {
            if let Some(v) = field(t, k) {
                store.set(k, Prop::new(v, Source::from_doc(SourceKind::Rule, "code rules")));
            }
        }
        // Ganged by its plan with no keynote saying so (Q6675: the architecture's plan letters its
        // gang under one note): the key its gang shares, the plan its source.
        if let Some(g) = field(t, key::GANG_WITH).filter(|_| t.fields.get(key::GANG_WITH).is_some_and(|f| f.source == "plan")) {
            store.set(key::GANG_WITH, Prop::new(g, Source::from_doc(SourceKind::Print, PLAN_GANG_DOC)));
        }
        // What its sheet's keynote asks of it (a unit's receptacle: its rating, poles, orientation
        // and place), the keynote its source; what is asked about it, a rule's.
        if let Some(note) = field(t, key::KEYNOTE) {
            for k in [key::KEYNOTE, "receptacle_for", "rating", "configuration", "poles", "orientation", "placement", "description"] {
                if let Some(v) = field(t, k) {
                    store.set(k, Prop::new(v, Source::from_doc(SourceKind::Note, &note)));
                }
            }
            // What the keynotes by it ask of it (its features, mounting, ganging, low-voltage
            // conduit), all its keynotes their source.
            let notes = field(t, "keynotes").unwrap_or_else(|| note.clone());
            for k in ["keynotes", "keynote_features", "mount", "lv_conduit_in", key::GANG_WITH] {
                if let Some(v) = field(t, k).filter(|_| t.fields.get(k).is_some_and(|f| f.source == "note")) {
                    store.set(k, Prop::new(v, Source::from_doc(SourceKind::Note, &notes)));
                }
            }
            // What its keynote corrected (a circuit its box can't take, its place beside its
            // gang): the design value kept beside, and why.
            if let Some(c) = field(t, "circuit_read") {
                store.set("circuit_read", Prop::new(c, Source::from_doc(SourceKind::Print, "the circuit label read by its symbol")));
            }
            if let Some(p) = field(t, "design_at") {
                store.set("design_at", Prop::new(p, Source::from_doc(SourceKind::Print, "where its plan draws it (feet)")));
            }
            if let Some(why) = field(t, "correction") {
                store.set("correction", Prop::new(why, Source::from_doc(SourceKind::Rule, "keynote rules")));
            }
            if let Some(v) = field(t, "review") {
                store.set("review", Prop::new(v, Source::from_doc(SourceKind::Rule, "keynote rules")));
            }
        }
        // A circuit label a rule took off a device of another system (Q6732: a thermostat, a fire
        // alarm device, a lighting control on a receptacle's label): what was read kept beside
        // it, and why. (A keynote's correction is said above.)
        if field(t, key::KEYNOTE).is_none() {
            if let Some(c) = field(t, "circuit_read") {
                store.set("circuit_read", Prop::new(c, Source::from_doc(SourceKind::Print, "the circuit label read by its symbol")));
            }
            if let Some(why) = field(t, "correction").filter(|_| t.fields.get("correction").is_some_and(|f| f.source == "rule")) {
                store.set("correction", Prop::new(why, Source::from_doc(SourceKind::Rule, "branch circuit rules (keynotes.json branch_circuits)")));
            }
        }
        // A circuit a rule derived (a lighting control's, its luminaires'): a rule's value, its
        // basis beside it, never passed off as printed.
        let derived_circuit = field(t, "circuit_basis").filter(|_| t.fields.get("circuit_basis").is_some_and(|f| f.source == "rule"));
        // A switch's or sensor's own leg (its designation), else the fixture's after its circuit.
        if let Some(leg) = field(t, key::SWITCH_LEG) {
            store.set(key::SWITCH_LEG, Prop::new(leg, printed()).with_note("the lower-case letter of the fixtures it controls"));
        }
        if let Some(c) = field(t, key::CIRCUIT) {
            let (c, leg) = split_switch_leg(&c);
            if let Some(leg) = leg {
                store.set(
                    key::SWITCH_LEG,
                    Prop::new(leg, printed()).with_note("the lower-case letter after its circuit: the switch that controls it"),
                );
            }
            // A whole schedule cell (`U-101 13,15 (ROOM HEAT PUMP, 20 A 2 P)`): the schedule's
            // circuit on its panel's schedule name, the rest in its own keys (Q6733). A circuit a
            // rule derived stays the rule's, its basis beside it (Q6732).
            let cell = super::circuitcell::read(&c, field(t, key::PANEL).as_deref(), &cells).filter(super::circuitcell::Cell::says_more);
            let c = match (&derived_circuit, &cell) {
                (Some(basis), _) => {
                    store.set(key::CIRCUIT, Prop::new(c.clone(), Source::from_doc(SourceKind::Rule, basis)));
                    store.set(
                        "circuit_basis",
                        Prop::new(basis.clone(), Source::from_doc(SourceKind::Rule, "branch circuit rules (keynotes.json branch_circuits)")),
                    );
                    c
                }
                (None, Some(x)) => {
                    let label = x.circuit();
                    store.set(key::CIRCUIT, Prop::new(label.clone(), printed()).with_note(&format!("read from the printed `{c}`")));
                    put_cell_parts(&mut store, x, printed());
                    label
                }
                (None, None) => {
                    store.set(key::CIRCUIT, Prop::new(c.clone(), printed()));
                    c
                }
            };
            match panel_of(&c) {
                // A panel no schedule, one-line or riser has: the label as printed, fed from no
                // panel (the design value kept beside), for review (`bim.breakers`).
                Some(p) if super::breakers::names_no_panel(&known_panels, &p) => {
                    store.set(key::PANEL, Prop::new(p.clone(), printed()));
                    let br = super::breakers::rules();
                    let fix = super::provenance::Correction {
                        key: key::FED_FROM.into(),
                        design: format!("panel {p}, circuit {c}"),
                        corrected: format!("no panel of the documents: circuit label {c} as printed, for review"),
                        reason: br.unknown_panel_reason.clone(),
                        rule: br.panel_rule.clone(),
                    };
                    super::provenance::correct(&mut store, &fix, printed());
                }
                Some(p) => {
                    store.set(key::PANEL, Prop::new(p.clone(), printed()));
                    store.set(key::FED_FROM, Prop::new(format!("panel {p}, circuit {c}"), printed()));
                }
                None => {
                    store.set(key::FED_FROM, Prop::new(format!("circuit {c}"), printed()).with_note("the panel is not printed with the circuit"));
                }
            }
        }
        let mut hp = Prop::new(round2(height.inches), Source::from_doc(height.source, &height.doc)).with_unit("in");
        if height.source == SourceKind::Default {
            hp.note = Some("not printed: the usual height for this kind of device (rules data); no document gives one".into());
        } else if height.datum != Datum::Centre {
            hp.note = Some(format!("measured {}", height.datum.words()));
        }
        store.set(key::MOUNT_HEIGHT, hp.clone());
        if let Some(a) = &at_equipment {
            report.at_equipment += 1;
            store.set(key::SERVES, Prop::new(a.tag.clone(), Source::from_doc(SourceKind::Rule, super::equipconn::RULE)));
            // The height the job gave it earlier (its equipment's then): the design value, kept
            // beside the one built, with why.
            let given = field(t, key::MOUNT_HEIGHT_IN).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
            if let Some(g) = given.filter(|g| (g - height.inches).abs() > 0.5) {
                report.moved_to_equipment += 1;
                let note = field(t, key::MOUNT_HEIGHT_NOTE).unwrap_or_else(|| "the height the job read for it".into());
                let c = super::provenance::Correction {
                    key: key::MOUNT_HEIGHT.into(),
                    design: format!("{}", round2(g)),
                    corrected: format!("{}", round2(height.inches)),
                    reason: format!(
                        "a connection is at its equipment: {}'s housing above the ceiling over it as built, not the {} in fixed when it was read ({note})",
                        a.tag,
                        round2(g)
                    ),
                    rule: super::equipconn::RULE.into(),
                };
                super::provenance::correct_with(&mut store, &c, Source::from_doc(SourceKind::Note, &note), hp.source.clone());
            }
            if a.gap_in > conn_rule.tolerance_in && report.off_equipment.len() < MAX_LISTED {
                report.off_equipment.push(json!({key::LEVEL: level.name, "mark": mark, "equipment": a.tag, "gap_in": round2(a.gap_in), "ceiling_in": a.ceiling_in.map(round2)}));
            }
        }
        if height.datum != Datum::Centre || mount == Mount::Floor {
            store.set(key::MOUNT_DATUM, Prop::new(height.datum.name(), hp.source.clone()).with_note("what its height is measured to on it"));
        }
        store.set(
            "mount_height_from",
            Prop::new(height.from, Source::computed()).with_note(
                "own_note, elevation, enlarged_plan_note, fixture_schedule, legend, general_notes, project_rule (the documents, in order), ceiling, floor, equipment, wall_luminaire_rule, door_head_rule (an exit sign over its door's head) or default",
            ),
        );
        // How far under its room's ceiling its top must stay, where its documents say (an exit
        // sign's legend `4" BELOW CEILING`, Q6520): its legend row, else its schedule row.
        if mount == Mount::Wall {
            let said = under_rule
                .clearance_in_words(&legend_words)
                .map(|c| (c, SourceKind::Legend))
                .or_else(|| under_rule.clearance_in_words(&format!("{installation}, {described}")).map(|c| (c, SourceKind::Schedule)));
            if let Some(((inches, words), said_in)) = said {
                store.set(
                    super::underceiling::CLEARANCE_KEY,
                    Prop::new(round2(inches), Source::from_doc(said_in, &words))
                        .with_unit("in")
                        .with_note("its top's least clearance under its room's finished ceiling, as its documents give it"),
                );
            }
        }
        store.set(
            key::MOUNTING,
            Prop::new(
                match mount {
                    Mount::Wall => "wall",
                    Mount::Ceiling => "ceiling",
                    Mount::Floor => "floor",
                },
                match &hung {
                    Some(why) => Source::from_doc(SourceKind::Rule, why),
                    None => Source::computed(),
                },
            ),
        );
        // What it is (above), where that was read: its legend row, its sheet, else the light
        // fixture schedule row its mark is.
        let what_src = match (field(t, key::KIND_SOURCE), lum_row.filter(|_| by_schedule)) {
            (Some(row), _) => Source::print(&row, at),
            (None, Some(r)) => Source::from_doc(SourceKind::Schedule, format!("{} type {}", r.source, r.tag).trim()),
            (None, None) => Source::print(&sheet, at),
        };
        store.set(key::KIND, Prop::new(what.replace(' ', "_"), what_src.clone()));
        // Its body: its size, where that came from and why (never passed off as drawn).
        match &fixture_body {
            Some(b) => {
                let src = match (b.provenance, lum_row) {
                    ("drawn", _) => Source::print(&sheet, at),
                    ("derived", Some(r)) if class == Some(super::fixturebody::Class::Light) => {
                        Source::from_doc(SourceKind::Schedule, format!("{} type {}", r.source, r.tag).trim())
                    }
                    ("derived", _) => Source::from_doc(SourceKind::Schedule, &format!("its fixture schedule row, type {mark}")),
                    _ => Source::from_doc(SourceKind::Rule, "fixture body rules (fixturebody.json)"),
                };
                let [bw, bd, bh] = b.size_in;
                store.set(
                    "body_size_in",
                    Prop::new(format!("{} x {} x {}", round2(bw), round2(bd), round2(bh)), src.clone())
                        .with_unit("in")
                        .with_note("width along its wall (plan x where it is on none), depth out from it, height"),
                );
                store.set("body_provenance", Prop::new(b.provenance, src.clone()));
                store.set("body_basis", Prop::new(b.basis.clone(), src));
                // How it stands on its drawn symbol (Q6808): which way it faces and why, and what
                // of it keeps the symbol's place.
                if let Some(sf) = &symbol_face {
                    let src = if sf.drawn { Source::print(&sheet, at) } else { Source::computed() };
                    store.set(
                        "body_facing",
                        Prop::new(format!("{:.3},{:.3}", sf.facing.x, sf.facing.y), src.clone())
                            .with_note("plan direction from its back out into its room"),
                    );
                    store.set("body_facing_basis", Prop::new(sf.why.clone(), src.clone()));
                    let anchor = if drawn_facing.is_some() && drawn_in.is_some() {
                        "back: its back where its symbol draws it, its centre line on the symbol's (the drawn clearances kept)"
                    } else {
                        "centre: its centre on its symbol's"
                    };
                    store.set("body_anchor", Prop::new(anchor, src));
                }
            }
            None if class.is_some() => {
                store.set("body_basis", Prop::new(super::fixturebody::NO_BODY, Source::from_doc(SourceKind::Rule, "fixture body rules")));
            }
            None => {}
        }
        if let Some(ifc) = field(t, key::IFC_CLASS) {
            store.set(key::IFC_CLASS, Prop::new(ifc, what_src));
        }
        // Above its level's floor: a hoistway device's datum (the pit floor) may be below it.
        let datum_ft = shaft.as_ref().map_or(0.0, |s| s.0 - level.elevation_ft);
        store.set("offset", Prop::new(round2(datum_ft + height.inches / 12.0), hp.source.clone()).with_unit("ft"));
        // In a hoistway's pit or at its top (Q6615): where, the basis, and where it was read.
        if let Some((floor_ft, _, basis)) = &shaft {
            let rule = Source::from_doc(SourceKind::Rule, basis);
            if let Some(part) = field(t, "hoistway_part") {
                store.set("hoistway_part", Prop::new(part, rule.clone()));
            }
            store.set(
                "mount_floor",
                Prop::new(round2(*floor_ft), rule.clone()).with_unit("ft").with_note("the elevation its height is measured from"),
            );
            store.set("position_provenance", Prop::new("derived", rule.clone()));
            store.set("position_basis", Prop::new(basis.clone(), rule.clone()));
            if let Some(v) = field(t, "hoistway_view") {
                store.set("hoistway_view", Prop::new(v.clone(), Source::print(&v, None)));
            }
            if let Some(design) = field(t, "design_location") {
                store.set("design_location", Prop::new(design, Source::from_doc(SourceKind::Print, "where its view registered (level, feet)")));
            }
        }
        if !sheet.is_empty() {
            store.set("sheet", Prop::new(sheet.clone(), Source::print(&sheet, at)));
        }
        // Copied from the room it stacks with on another floor (no plan of its own floor shows
        // it): said so, with the basis, so it never passes for drawn.
        if let Some(status) = field(t, "status").filter(|v| !v.trim().is_empty()) {
            let basis = field(t, "basis").unwrap_or_default();
            store.set("status", Prop::new(status, Source::from_doc(SourceKind::Rule, &basis)));
            if !basis.is_empty() {
                store.set("basis", Prop::new(basis.clone(), Source::from_doc(SourceKind::Rule, &basis)));
            }
            // A device a check made (only another trade's sheet draws it): how sure, and what is
            // proposed for it (Q6612).
            for k in super::readers::CHECK_FIELDS {
                if let Some(v) = field(t, k) {
                    store.set(k, Prop::new(v, Source::from_doc(SourceKind::Rule, &basis)));
                }
            }
        }
        let mut loc = location_prop(x, y, zc, upf);
        if registered {
            loc.note = Some("model coordinates: read on its sheet, moved onto its level's architectural plan by the sheet frame (same sheet size), at the level's elevation plus the offset".into());
        }
        store.set("location", loc);
        match &placed_on {
            Some(st) => {
                report.in_wall += 1;
                *report.sides.entry(st.side_why).or_default() += 1;
                if matches!(st.reach, Reach::Far | Reach::Room) {
                    report.far_moves += 1;
                }
                st.store(&mut store, upf);
                // Set further than the rule's inches from its symbol (Q6957): reported; one whose
                // symbol was not drawn against a wall, or that went further than the usual reach,
                // is unsure where on the wall it goes: marked, its symbol's place kept beside its
                // own, and listed.
                let moved_in = st.moved / upf * 12.0;
                let rule = on_face();
                if moved_in > rule.report_in {
                    report.moved_off_symbol += 1;
                    let bucket = match moved_in {
                        x if x <= rule.unsure_in => "to_unsure_in",
                        x if x <= 36.0 => "to_36_in",
                        x if x <= 72.0 => "to_72_in",
                        _ => "over_72_in",
                    };
                    *report.moved_off_symbol_by.entry(bucket).or_default() += 1;
                }
                if moved_in > rule.report_in && (moved_in > rule.unsure_in || st.reach != Reach::Near) {
                    let moved = super::walltypes::frac(moved_in);
                    let on = match st.reach {
                        Reach::Shaft => "the face of the hoistway's or shaft's wall outside it",
                        Reach::Room => "the nearest face of the room its symbol is drawn in",
                        Reach::Near | Reach::Far => "the nearest wall face",
                    };
                    let why = format!(
                        "a wall device, its symbol drawn off the wall: set with its back on {on}, at its drawn height, {moved} from its symbol; where along the wall is unsure"
                    );
                    store.set("position_unsure", Prop::new(why.clone(), Source::from_doc(SourceKind::Rule, ON_FACE_RULE)));
                    store.set("moved_from_symbol_in", Prop::new(round2(moved_in), Source::computed()).with_unit("in"));
                    let c = super::provenance::Correction {
                        key: "location".into(),
                        design: location_prop(p.x, p.y, zc, upf).text(),
                        corrected: store.get("location").map(Prop::text).unwrap_or_default(),
                        reason: why,
                        rule: ON_FACE_RULE.into(),
                    };
                    super::provenance::correct(&mut store, &c, Source::from_doc(SourceKind::Print, "where its symbol is drawn (feet)"));
                    report.unsure_on_face += 1;
                    if report.unsure_on_face_first.len() < MAX_LISTED {
                        report.unsure_on_face_first.push(json!({
                            key::LEVEL: level.name, "mark": mark, "sheet": sheet, "moved_in": round2(moved_in),
                            "on": format!("{:?}", st.reach).to_ascii_lowercase(), "at_ft": [round2(x / upf), round2(y / upf)],
                        }));
                    }
                }
            }
            None if on_wall => {
                store.set(
                    "placement",
                    Prop::new(
                        "review: no wall there at its height within 6' of where it was read, and no face of a room it is drawn in",
                        Source::computed(),
                    ),
                );
                if report.no_wall.len() < MAX_LISTED {
                    report.no_wall.push(json!({key::LEVEL: level.name, "mark": mark, "sheet": sheet, "at_ft": [round2(x / upf), round2(y / upf)]}));
                }
            }
            None => {}
        }
        // Outside its level's footprint (else the nearest one below's: a roof's): flagged, listed.
        // Site work stands outside the building by design.
        let under = if site.is_none() { footprints_of(&fps, sp, &level.name) } else { Vec::new() };
        let mut outside_ft: Option<f64> = None;
        let mut misplaced: Option<Value> = None;
        let span_ft = under.iter().map(|(fp, _)| fp.span()).fold(0.0, f64::max) / upf;
        // Beyond the building's whole extent, not just off its floor (between its walls), and by
        // more than the building is wide ([`VIEW_OFF_SPANS`]): where a view that did not register
        // stands.
        let beyond = under
            .iter()
            .map(|(fp, below)| fp.beyond(below.as_deref().map_or(centre, |b| in_plan_of(&stack, &level.name, b, centre))))
            .fold(f64::INFINITY, f64::min)
            / upf
            > (VIEW_OFF_SPANS * span_ft).max(OUTSIDE_FLOOR_FT);
        if !under.is_empty() {
            let off = under
                .iter()
                .map(|(fp, below)| fp.outside(below.as_deref().map_or(centre, |b| in_plan_of(&stack, &level.name, b, centre))))
                .fold(f64::INFINITY, f64::min)
                / upf;
            if off.is_finite() && off > OUTSIDE_FLOOR_FT {
                outside_ft = Some(off);
                let why = format!(
                    "{:.1} ft outside {}'s footprint (its floor and exterior walls), where it was read on {} (its sheet may be placed wrong, or it is outside the building)",
                    off,
                    level.name,
                    if sheet.is_empty() { "its sheet" } else { sheet.as_str() }
                );
                store.set(
                    key::MISPLACED,
                    Prop::new(why.clone(), Source::computed()).with_note("an element outside its level's footprint: check its sheet's registration"),
                );
                misplaced =
                    Some(json!({key::LEVEL: level.name, "mark": mark, key::KIND: vkind, "sheet": sheet, "outside_ft": round2(off), "why": why}));
            }
        }
        let xdata = props::write(&xdata, &store);
        let common = Common { layer: layer.into(), xdata: xdata.into(), ..Common::default() };
        let seen = sheet_outside.entry((sheet.clone(), level.name.clone())).or_default();
        seen.0 += 1;
        if outside_ft.is_some() {
            seen.1 += 1;
            if beyond {
                seen.2 += 1;
            }
        }
        // Outside the building: held until its sheet is known to be placed right and, with no
        // circuit, its mark is known to be a grid bubble's label or not (below).
        if let Some(off) = outside_ft {
            let unwired = circuit.as_deref().is_none_or(|c| c.trim().is_empty());
            let item = json!({
                key::LEVEL: level.name, "mark": mark, key::KIND: vkind, "sheet": sheet, "symbol": symbol_hex,
                "at_ft": [round2(x / upf), round2(y / upf)], "outside_ft": round2(off),
                "why": format!(
                    "read {:.1} ft outside {}'s footprint with no circuit, at a grid bubble of its label (a grid's bubble read as a device), so it is not built; confirm it or place it",
                    off, level.name
                ),
            });
            held.push(Held {
                sheet: sheet.clone(),
                level: level.name.clone(),
                common,
                mesh: m,
                item,
                misplaced,
                off_ft: off,
                far: far_off(off, span_ft),
                beyond,
                unwired,
                read_at,
                mark: mark.clone(),
            });
            continue;
        }
        if let Ok(h) = d.add(&Space::Model, common, EntityKind::Mesh(m)) {
            report.built += 1;
            // A box in a wall face (not a fixture's body, not a connection at its equipment).
            if let Some(st) = placed_on.as_ref().filter(|_| fixture_body.is_none() && at_equipment.is_none())
                && seated.len() < MAX_DEVICES
            {
                let key = field(t, key::GANG_WITH).unwrap_or_default();
                seated.extend(Seated::of(h, &level.name, &what, p, z0, z1, st, &sides, &key, upf));
            }
        }
    }
    // The held devices. Where most of a sheet's devices on a level stand beyond the building's
    // whole extent by more than its width, or one stands farther off than twice the building's
    // width, the sheet's view
    // did not register onto the level's plan (it keeps its own page position): none of those is
    // built, the view named (fix-objects-far-outside-building). Else one with no circuit whose
    // mark was read at a grid bubble of its label (the grid line ends at it, pointing through
    // it), on a sheet whose other devices stand in the building, is left out as a review item,
    // never built silently (fix-grid-bubble-as-fixture-rw1). Every other one is built and
    // flagged `misplaced` (validate lists it): a canopy light on its circuit, a device just
    // outside the footprint, and every device of a sheet whose devices mostly stand off the
    // floor (the sheet a little off, or a footprint short of the building).
    let stray = |h: &Held| sheet_outside.get(&(h.sheet.clone(), h.level.clone())).copied().is_some_and(|(n, out, _)| out * 2 <= n);
    let unregistered = |h: &Held| {
        let (n, _, beyond) = sheet_outside.get(&(h.sheet.clone(), h.level.clone())).copied().unwrap_or_default();
        (h.beyond && beyond * 2 > n) || h.far
    };
    let asked: Vec<(Vec2, String)> = held
        .iter()
        .filter(|h| h.unwired && !unregistered(h) && stray(h) && !h.mark.trim().is_empty())
        .take(MAX_BUBBLE_CHECKS)
        .map(|h| (h.read_at, h.mark.clone()))
        .collect();
    let at_bubble = super::grids::at_grid_bubbles(d, &asked, upf / 12.0);
    let bubbled = |p: Vec2, mark: &str| asked.iter().zip(&at_bubble).any(|((q, l), b)| *b && *q == p && l == mark);
    let mut views: BTreeMap<(String, String), (usize, f64, f64)> = BTreeMap::new();
    for h in held {
        if unregistered(&h) {
            let v = views.entry((h.sheet, h.level)).or_insert((0, f64::INFINITY, 0.0));
            v.0 += 1;
            v.1 = v.1.min(h.off_ft);
            v.2 = v.2.max(h.off_ft);
        } else if h.unwired && stray(&h) && bubbled(h.read_at, &h.mark) {
            if report.outside_unbuilt.len() < MAX_LISTED {
                report.outside_unbuilt.push(h.item);
            } else {
                report.outside_unbuilt.push(Value::Null);
            }
        } else if d.add(&Space::Model, h.common, EntityKind::Mesh(h.mesh)).is_ok() {
            report.built += 1;
            report.misplaced.push(if report.misplaced.len() < MAX_LISTED { h.misplaced.unwrap_or(Value::Null) } else { Value::Null });
        }
    }
    // Devices drawn as one gang that their own seats split onto two walls: on one face (Q6561).
    report.gang_faced = gang_on_one_face(d, &pieces, &seated, upf);
    report.spread_apart = spread_collided(d, sp, &sides, &pieces, upf);
    for ((sheet, level), (n, near, far)) in views {
        let (all, _, _) = sheet_outside.get(&(sheet.clone(), level.clone())).copied().unwrap_or_default();
        let view = if sheet.is_empty() { "a sheet with no number".to_string() } else { format!("sheet {sheet}") };
        report.unregistered.push(json!({
            "sheet": sheet, key::LEVEL: level, "devices": n, "of": all, "nearest_ft": round2(near), "farthest_ft": round2(far),
            "why": format!(
                "{n} of the {all} devices read on {view} for {level} stand {:.0}-{:.0} ft outside its footprint: the view did not register onto {level}'s plan, so they are not built (place the view, then build again)",
                near, far
            ),
        }));
    }
    report
}

/// A device read outside its level's footprint, held back until its sheet's other devices are seen.
struct Held {
    sheet: String,
    level: String,
    common: Common,
    mesh: cadaddy_doc::Mesh,
    /// Its review item, should it be left out as a stray.
    item: Value,
    /// Its `misplaced` listing, should it be built.
    misplaced: Option<Value>,
    off_ft: f64,
    /// Farther off than the building is wide ([`far_off`]).
    far: bool,
    /// Beyond the building's whole extent by more than its width ([`Footprint::beyond`],
    /// [`VIEW_OFF_SPANS`]).
    beyond: bool,
    /// On no circuit.
    unwired: bool,
    /// Where it was read (drawing units) and its mark: for the grid bubble check.
    read_at: Vec2,
    mark: String,
}

/// The note on a host wall the build chose (a later fill keeps it).
pub(crate) const HOST_NOTE: &str = "the wall whose face it is set in";
/// Devices listed by name in a build's report, at most.
const MAX_LISTED: usize = 10_000;

/// The built walls' plan footprints (their meshes' outlines), with their levels and handles.
pub(crate) fn wall_footprints(d: &Drawing) -> Vec<WallPiece> {
    wall_pieces(d, false)
}

/// The same pieces where the plans draw them: a stacked level's taken back by what the build moved
/// it, in the frame of the spec's own positions.
pub(crate) fn wall_footprints_on_plans(d: &Drawing) -> Vec<WallPiece> {
    wall_pieces(d, true)
}

/// The plan footprints of the built elements made as `part` (`soffit`), as
/// [`wall_footprints_on_plans`] gives the walls'.
pub(crate) fn footprints_on_plans_made_as(d: &Drawing, part: &str) -> Vec<WallPiece> {
    pieces_made_as(d, part, true)
}

fn wall_pieces(d: &Drawing, on_plans: bool) -> Vec<WallPiece> {
    pieces_made_as(d, "wall", on_plans)
}

fn pieces_made_as(d: &Drawing, part: &str, on_plans: bool) -> Vec<WallPiece> {
    d.model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some(part))
        .filter_map(|e| match &e.kind {
            EntityKind::Mesh(m) => Some((e, m)),
            _ => None,
        })
        .flat_map(|(e, m)| {
            let level = super::bspec::made_level(e);
            let back = if on_plans { super::bspec::stacked_by(e) } else { Vec2::ZERO };
            mesh_pieces(m).into_iter().filter_map(move |(outline, z)| {
                let h: Vec<Vec2> = super::mep::hull(&outline).into_iter().map(|p| p - back).collect();
                (h.len() >= 3).then(|| (level.clone(), e.handle, h, z))
            })
        })
        .take(MAX_ELEMENTS)
        .collect()
}

/// A wall mesh's pieces: each flat footprint once (a box's bottom and top are one), from its
/// lowest face to its highest; a mesh with no flat faces is one piece, its hull. The boxes over an
/// opening start at its head.
pub(crate) fn mesh_pieces(m: &cadaddy_doc::Mesh) -> Vec<(Vec<Vec2>, [f64; 2])> {
    let all = m.vertices.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |z, v| [z[0].min(v.z), z[1].max(v.z)]);
    let tol = ((all[1] - all[0]).abs() * 1e-6).max(1e-9);
    let mut at: BTreeMap<Vec<(i64, i64)>, usize> = BTreeMap::new();
    let mut out: Vec<(Vec<Vec2>, [f64; 2])> = Vec::new();
    for f in m.faces.iter().take(100_000) {
        let vs: Vec<cadaddy_geom::Vec3> = f.v.iter().take(64).filter_map(|i| m.vertices.get(*i as usize).copied()).collect();
        let Some(z) = vs.first().map(|v| v.z) else { continue };
        if vs.len() < 3 || !vs.iter().all(|v| (v.z - z).abs() <= tol) {
            continue;
        }
        let mut key: Vec<(i64, i64)> = vs.iter().map(|p| ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64)).collect();
        key.sort_unstable();
        key.dedup();
        match at.get(&key).and_then(|i| out.get_mut(*i)) {
            Some((_, zr)) => *zr = [zr[0].min(z), zr[1].max(z)],
            None => {
                at.insert(key, out.len());
                out.push((vs.iter().map(|v| v.xy()).collect(), [z, z]));
            }
        }
    }
    // Walls whose faces stand on the floor with a cap over them: a cap spans from the floor up.
    if !out.iter().any(|(_, zr)| (zr[0] - all[0]).abs() <= tol) {
        for (_, zr) in out.iter_mut().filter(|(_, zr)| (zr[1] - zr[0]).abs() <= tol) {
            zr[0] = all[0];
        }
    }
    if out.is_empty() && all[0].is_finite() {
        out.push((m.vertices.iter().map(|v| v.xy()).collect(), all));
    }
    out
}

/// A built wall's piece: its level, handle, plan outline and the heights it spans (drawing units;
/// a door's head is a piece from the head up).
pub(crate) type WallPiece = (Option<String>, Handle, Vec<Vec2>, [f64; 2]);

/// A wall face a device goes on: the wall, the point on its face, the face's direction, its
/// outward normal (toward the room) and the wall's thickness behind it (drawing units).
pub(crate) struct WallFace {
    pub(crate) wall: Handle,
    pub(crate) at: Vec2,
    pub(crate) along: Vec2,
    pub(crate) out: Vec2,
    pub(crate) thick: f64,
}

/// The face of `level`'s nearest wall within `reach` of `p`: one of each footprint's long sides
/// (not a wall's end), the point on it nearest `p`. A point inside a wall goes to the face it is
/// nearer. At height `z` (drawing units), only a wall there (not a door's head over the opening
/// it stands in: the wall beside the door).
pub(crate) fn wall_face(walls: &[WallPiece], level: &str, p: Vec2, reach: f64, z: Option<f64>) -> Option<WallFace> {
    let mut best: Option<(f64, WallFace)> = None;
    let at_height = |zr: &[f64; 2]| z.is_none_or(|z| !zr[0].is_finite() || (zr[0] <= z && z <= zr[1]));
    for (_, h, poly, _) in walls.iter().filter(|(l, _, _, zr)| l.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level)) && at_height(zr)) {
        let n = poly.len();
        let edges: Vec<(Vec2, Vec2)> = (0..n).filter_map(|i| Some((*poly.get(i)?, *poly.get((i + 1) % n)?))).collect();
        let longest = edges.iter().map(|(a, b)| a.dist(*b)).fold(0.0, f64::max);
        if longest <= 1e-9 || longest.is_nan() {
            continue;
        }
        let ccw = cadaddy_geom::shoelace(poly) > 0.0;
        for (a, b) in edges.iter().filter(|(a, b)| a.dist(*b) >= 0.5 * longest) {
            let ab = *b - *a;
            let len = ab.len();
            let u = ab * (1.0 / len);
            let t = ((p - *a).x * u.x + (p - *a).y * u.y).clamp(0.0, len);
            let q = *a + u * t;
            let dd = q.dist(p);
            if dd > reach || best.as_ref().is_some_and(|(bd, _)| *bd <= dd) {
                continue;
            }
            // Outward: right of the edge on a counter-clockwise outline.
            let out = if ccw { Vec2::new(u.y, -u.x) } else { Vec2::new(-u.y, u.x) };
            // Its thickness: how far the outline reaches behind the face.
            let thick = poly.iter().map(|v| -((*v - *a).x * out.x + (*v - *a).y * out.y)).fold(0.0, f64::max);
            best = Some((dd, WallFace { wall: *h, at: q, along: u, out, thick }));
        }
    }
    best.map(|(_, f)| f)
}

/// Where a point read on sheet `sheet` lies on `level`'s architectural floor plan: moved by the
/// sheet frames when both sheets are the same size (the same title block and plan placement, as
/// the trades' runs are moved), else where it was read. Whether it was moved.
fn register(sp: &BuildingSpec, sheet: &str, level: &cadaddy_walk3d::Level, p: Vec2) -> (Vec2, bool) {
    let Some(region) = level.region else { return (p, false) };
    let inside = |r: &[f64; 4], q: Vec2| q.x >= r[0].min(r[2]) && q.x <= r[0].max(r[2]) && q.y >= r[1].min(r[3]) && q.y <= r[1].max(r[3]);
    let size = |r: &[f64; 4]| ((r[2] - r[0]).abs(), (r[3] - r[1]).abs());
    let plan_mid = Vec2::new((region[0] + region[2]) / 2.0, (region[1] + region[3]) / 2.0);
    let arch = sp
        .sheets
        .iter()
        .filter_map(|x| x.rect.filter(|_| x.discipline.as_deref().is_none_or(|d| d.eq_ignore_ascii_case("A"))))
        .find(|r| inside(r, plan_mid));
    let own = sp.sheets.iter().filter(|x| x.number.eq_ignore_ascii_case(sheet.trim())).filter_map(|x| x.rect).find(|r| inside(r, p));
    let (Some(a), Some(o)) = (arch, own) else { return (p, false) };
    if inside(&a, p) {
        return (p, false);
    }
    let ((aw, ah), (ow, oh)) = (size(&a), size(&o));
    let same = ow > 0.0 && oh > 0.0 && ((aw - ow) / ow).abs() < 0.02 && ((ah - oh) / oh).abs() < 0.02;
    if !same {
        return (p, false);
    }
    let q = Vec2::new(a[0].min(a[2]) + (p.x - o[0].min(o[2])), a[1].min(a[3]) + (p.y - o[1].min(o[3])));
    (if q.is_finite() { q } else { p }, q.is_finite())
}

/// An element's 3D location in the model (feet), as `x, y, z`: computed from where it was read.
fn location_prop(x: f64, y: f64, z: f64, upf: f64) -> Prop {
    Prop::new(format!("{:.2}, {:.2}, {:.2}", x / upf, y / upf, z / upf), Source::computed())
        .with_unit("ft")
        .with_note("model coordinates: the sheet's plan position, the level's elevation plus the offset")
}

/// What [`rebuild_devices`] did: device elements taken out and built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceRebuild {
    pub removed: usize,
    pub built: usize,
}

/// Build the spec's read devices in the open model again (a reader changed them): the device
/// elements built before go, every other element stays as it is. A device on a level that
/// `model.build` stacked moves as that level's built objects did, and the people's overrides go
/// back on.
///
/// Every device comes back as the spec says, so what a step corrected on the elements only (a
/// light moved to its RCP spot, a box raised to its ceiling, a keynote's properties) is lost: a
/// step running after such corrections builds its own new devices with
/// [`rebuild_devices_where`] instead (Q6439).
pub(crate) fn rebuild_devices(s: &mut Session, cmd: &str) -> Result<DeviceRebuild> {
    rebuild_devices_where(s, cmd, None)
}

/// [`rebuild_devices`] for the read devices `only` picks (a step's own new ones): only their
/// earlier elements go and only they are built; every other device element stays as it stands,
/// with whatever was corrected on it since the build.
pub(crate) fn rebuild_devices_where(s: &mut Session, cmd: &str, only: DevicePick<'_>) -> Result<DeviceRebuild> {
    let (sp, _) = super::bspec::current(s, cmd)?;
    // The picked devices' ids, as their elements carry them.
    let picked: Option<BTreeSet<String>> =
        only.map(|f| sp.tags.iter().filter(|t| read_device(t) && f(t)).map(|t| t.id.chars().take(MAX_DEVID).collect::<String>()).collect());
    let d = s.doc_mut()?;
    // Each level's stacking move, as its built objects (not devices) carry it.
    let mut moved: HashMap<String, Vec2> = HashMap::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).is_some_and(|p| p != "device")).take(MAX_ELEMENTS) {
        let Some(level) = super::bspec::made_level(e) else { continue };
        let off = super::bspec::stacked_by(e);
        if off.len() > 1e-9 {
            moved.entry(level.to_ascii_lowercase()).or_insert(off);
        }
    }
    let old: Vec<Handle> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("device"))
        .filter(|e| picked.as_ref().is_none_or(|ids| made(e, DEVID).is_some_and(|id| ids.contains(&id))))
        .map(|e| e.handle)
        .collect();
    for h in &old {
        d.model.remove(*h);
    }
    let kept: BTreeSet<Handle> = d.model.handles().into_iter().collect();
    let built = build_devices_where(d, &sp, only).built;
    if !moved.is_empty() {
        let new: Vec<(Handle, Vec2)> = d
            .model
            .iter()
            .filter(|e| !kept.contains(&e.handle) && super::wallgen::made_as(e).as_deref() == Some("device"))
            .filter_map(|e| super::bspec::made_level(e).and_then(|l| moved.get(&l.to_ascii_lowercase()).map(|off| (e.handle, *off))))
            .collect();
        for (h, off) in new {
            let m = cadaddy_geom::Mat3::translate(off);
            let _ = d.modify_entity(h, |e| {
                e.kind.transform(&m);
                e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
            });
        }
    }
    // The new ones where they stand now (stacked with their level's ceilings): none left above
    // its room's ceiling (Q6520).
    let new: BTreeSet<Handle> =
        d.model.iter().filter(|e| !kept.contains(&e.handle) && super::wallgen::made_as(e).as_deref() == Some("device")).map(|e| e.handle).collect();
    if !new.is_empty() {
        super::underceiling::keep_under(d, &sp, Some(&new));
        // A control in an accessible room within reach (Q6555).
        super::reach::keep_within(d, &sp, Some(&new), &[]);
    }
    // An automatic rebuild (the plan changed) builds from the spec it keeps: the same devices.
    if let Some(kept) = s.state_mut()?.wallgen.as_mut().and_then(|g| g.spec.as_mut()) {
        kept.tags.retain(|t| !read_device(t));
        kept.tags.extend(sp.tags.iter().filter(|t| read_device(t)).cloned());
    }
    super::overrides::after_build(s);
    Ok(DeviceRebuild { removed: old.len(), built })
}

pub(crate) trait WithNote {
    fn with_note(self, note: &str) -> Self;
}

impl WithNote for Prop {
    fn with_note(mut self, note: &str) -> Self {
        self.note = Some(note.chars().take(props::MAX_TEXT).collect());
        self
    }
}

// ─── The fill ───────────────────────────────────────────────────────────────

/// A room as the fill sees it: its outline (model coordinates), level, number and name.
struct RoomShape {
    outline: Vec<Vec2>,
    bounds: Bounds2,
    level: Option<String>,
    label: String,
}

impl RoomShape {
    fn holds(&self, p: Vec2) -> bool {
        self.bounds.contains(p) && cadaddy_geom::point_in_polygon(&self.outline, p)
    }
}

/// How far past a room's outline an element still counts as its (a device in the wall's face):
/// feet.
const ROOM_FOLLOW_FT: f64 = 2.0;

/// One room identity (Q6593): the elements of a room whose label changed (a person or a later
/// reader set its number or name) take its new label as their `room`. `changed`: each room
/// element and the labels it had ([`super::bspec::room_element_labels`]: number-or-name, as the
/// readers fill elements; name and number, as the trade pieces carry it). An element follows when
/// its `room` is still an old label as found (a person's own value stays), in that label's style,
/// and it stands in the room's outline on its level, or within [`ROOM_FOLLOW_FT`] of it and in no
/// other room; the spec's read devices whose element followed take it too. How many elements
/// followed.
pub(crate) fn follow_room_labels(d: &mut Drawing, changed: &[(Handle, (String, String))]) -> usize {
    struct Relabel {
        level: String,
        outline: Vec<Vec2>,
        bounds: Bounds2,
        /// (old, new) in each style.
        labels: [(String, String); 2],
    }
    let outline_of = |e: &Entity| -> Option<Vec<Vec2>> {
        let EntityKind::Mesh(m) = &e.kind else { return None };
        let o: Vec<Vec2> = m.vertices.iter().take(10_000).map(|v| Vec2::new(v.x, v.y)).filter(|p| p.is_finite()).collect();
        (o.len() >= 3).then_some(o)
    };
    let mut moved: Vec<Relabel> = Vec::new();
    for (h, (old, old_full)) in changed.iter().take(MAX_ELEMENTS) {
        let Some(e) = d.model.get(*h) else { continue };
        let Some((new, new_full)) = super::bspec::room_element_labels(e) else { continue };
        let labels = [(old.trim().to_string(), new), (old_full.trim().to_string(), new_full)];
        if labels.iter().all(|(o, n)| o.is_empty() || n.eq_ignore_ascii_case(o)) {
            continue;
        }
        let Some(outline) = outline_of(e) else { continue };
        let level = super::bspec::made_level(e).unwrap_or_default();
        moved.push(Relabel { level, bounds: Bounds2::from_points(outline.iter().copied()), outline, labels });
    }
    if moved.is_empty() {
        return 0;
    }
    let upf = super::elemprops::units_per_foot(d);
    let reach = ROOM_FOLLOW_FT * upf;
    // Every room's outline by level: an element just outside the changed room but in another
    // room is that one's.
    let others: Vec<(String, Bounds2, Vec<Vec2>)> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
        .take(MAX_ELEMENTS)
        .filter_map(|e| {
            let o = outline_of(e)?;
            Some((super::bspec::made_level(e).unwrap_or_default(), Bounds2::from_points(o.iter().copied()), o))
        })
        .collect();
    let inside = |b: &Bounds2, o: &[Vec2], p: Vec2| b.contains(p) && cadaddy_geom::point_in_polygon(o, p);
    // The changed room an element with `label` at `p` stands in, and that label's (old, new); a
    // trade piece's in the pieces' style first (an unnumbered room's two old labels are one).
    let room_for = |level: &str, label: &str, p: Vec2, piece: bool| -> Option<&(String, String)> {
        let mut near: Option<&(String, String)> = None;
        for m in moved.iter().filter(|m| m.level.eq_ignore_ascii_case(level)) {
            let [short, full] = &m.labels;
            let styles = if piece { [full, short] } else { [short, full] };
            let Some(pair) = styles.into_iter().find(|(o, n)| !o.is_empty() && o.eq_ignore_ascii_case(label) && !n.eq_ignore_ascii_case(o)) else {
                continue;
            };
            if inside(&m.bounds, &m.outline, p) {
                return Some(pair);
            }
            if near.is_none() && m.bounds.expand(reach).contains(p) {
                near = Some(pair);
            }
        }
        near.filter(|_| !others.iter().any(|(l, b, o)| l.eq_ignore_ascii_case(level) && inside(b, o, p)))
    };
    let mut edits: Vec<(Handle, String, String, Option<String>)> = Vec::new();
    // The built elements (a print set's drawing holds far more objects than these).
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).is_some_and(|p| p != "room")).take(MAX_ELEMENTS) {
        // Near a changed room first (cheap), then its properties.
        let Some((lo, hi)) = super::fieldview::mesh_box(e) else { continue };
        let c = Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
        let level = super::bspec::made_level(e).unwrap_or_default();
        if !moved.iter().any(|m| m.level.eq_ignore_ascii_case(&level) && m.bounds.expand(reach).contains(c)) {
            continue;
        }
        let store = props::read(&e.common.xdata);
        let Some(cur) = store.get(key::ROOM).filter(|p| p.has_value() && p.source.kind != SourceKind::User).map(Prop::text) else { continue };
        if let Some((old, new)) = room_for(&level, cur.trim(), c, super::mepatoms::is_atom(e)) {
            edits.push((e.handle, old.clone(), new.clone(), made(e, DEVID)));
        }
    }
    let mut followed = 0;
    let mut ids: HashMap<String, (String, String)> = HashMap::new();
    for (h, old, new, id) in edits {
        let Some(e) = d.model.get(h) else { continue };
        let mut store = props::read(&e.common.xdata);
        let note = "its room's number or name as set on the room";
        if !store.set(key::ROOM, Prop::new(new.clone(), Source::computed()).with_note(note)) {
            continue;
        }
        let x = props::write(&e.common.xdata, &store);
        if d.modify_entity(h, |e| e.common.xdata = x.into()).is_ok() {
            followed += 1;
            if let Some(id) = id {
                ids.insert(id, (old, new));
            }
        }
    }
    // The read devices in the spec whose element followed: the room each was read in, where it
    // is the old label.
    if !ids.is_empty()
        && let Some(mut sp) = d.building_spec.as_deref().and_then(|t| BuildingSpec::from_json(t).ok())
    {
        let mut changed_tags = 0;
        for t in sp.tags.iter_mut().take(MAX_ELEMENTS) {
            let Some((old, new)) = ids.get(t.id.as_str()) else { continue };
            if t.fields.get(key::ROOM).is_some_and(|f| f.value.trim().eq_ignore_ascii_case(old)) {
                t.set(key::ROOM, new.clone(), "computed");
                changed_tags += 1;
            }
        }
        if changed_tags > 0 {
            d.building_spec = Some(sp.to_json()).into();
        }
    }
    followed
}

fn room_label(number: Option<&str>, name: &str) -> String {
    match number.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => name.trim().to_string(),
    }
}

/// The room holding `p` on `level` (any level when the room has none).
fn room_at<'a>(rooms: &'a [RoomShape], level: Option<&str>, p: Vec2) -> Option<&'a RoomShape> {
    rooms.iter().find(|r| {
        (r.level.is_none() || level.is_none() || r.level.as_deref().zip(level).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))) && r.holds(p)
    })
}

/// The room on the side of the wall `wall` (its box) a device at `p` is drawn on: a point just
/// past the wall's face on that side, else on the other (a device right on the wall's line).
fn room_by_face<'a>(rooms: &'a [RoomShape], level: Option<&str>, wall: &Bounds2, p: Vec2, upf: f64) -> Option<&'a RoomShape> {
    let (w, h) = (wall.width(), wall.height());
    if !(w.is_finite() && h.is_finite()) {
        return None;
    }
    // Across the wall: its short side.
    let (n, half, off) =
        if w >= h { (Vec2::new(0.0, 1.0), h / 2.0, p.y - wall.center().y) } else { (Vec2::new(1.0, 0.0), w / 2.0, p.x - wall.center().x) };
    let past = half + FACE_PROBE_FT * upf;
    let side = if off < 0.0 { -1.0 } else { 1.0 };
    let probe = |k: f64| room_at(rooms, level, p - n * off + n * (k * past));
    probe(side).or_else(|| probe(-side))
}

/// The room on the service face of an equipment element set in or through a wall (its box `b`,
/// Q6586: a through-wall unit's middle is in the wall's thickness, outside every room). Its host
/// is the wall of its level its box overlaps most; the box moved half its depth (across that
/// wall) to each side, the side whose room holds more of it is its service face (an exterior
/// wall has a room on one side only). None when no wall holds it or neither side holds more.
fn room_through_wall<'a>(
    rooms: &'a [RoomShape],
    level: Option<&str>,
    walls: &[(Handle, Option<String>, Bounds2)],
    b: &Bounds2,
) -> Option<&'a RoomShape> {
    let area = |o: &Bounds2| {
        let i = b.intersection(o);
        if i.is_empty() { 0.0 } else { i.width().max(0.0) * i.height().max(0.0) }
    };
    let host = walls
        .iter()
        .filter(|(_, l, _)| l.as_deref().zip(level).is_none_or(|(a, c)| a.eq_ignore_ascii_case(c)))
        .map(|(_, _, w)| (w, area(w)))
        .filter(|(_, a)| a.is_finite() && *a > 0.0)
        .max_by(|x, y| x.1.total_cmp(&y.1))?
        .0;
    // Across the wall: its short side.
    let (n, depth) = if host.width() >= host.height() { (Vec2::new(0.0, 1.0), b.height()) } else { (Vec2::new(1.0, 0.0), b.width()) };
    if !(depth.is_finite() && depth > 0.0 && b.width().is_finite() && b.height().is_finite()) {
        return None;
    }
    let side = |s: f64| -> Option<(&'a RoomShape, usize)> {
        let off = n * (s * depth / 2.0);
        let mut counts: Vec<(&'a RoomShape, usize)> = Vec::new();
        for i in 0..FACE_SAMPLES {
            for j in 0..FACE_SAMPLES {
                let f = |k: usize| (k as f64 + 0.5) / FACE_SAMPLES as f64;
                let p = Vec2::new(b.min.x + b.width() * f(i), b.min.y + b.height() * f(j)) + off;
                if let Some(r) = room_at(rooms, level, p) {
                    match counts.iter_mut().find(|(x, _)| std::ptr::eq(*x, r)) {
                        Some((_, c)) => *c += 1,
                        None => counts.push((r, 1)),
                    }
                }
            }
        }
        counts.into_iter().max_by_key(|(_, c)| *c)
    };
    match (side(1.0), side(-1.0)) {
        (Some(a), Some(c)) if std::ptr::eq(a.0, c.0) || a.1 > c.1 => Some(a.0),
        (Some(a), Some(c)) => (c.1 > a.1).then_some(c.0),
        (Some(a), None) | (None, Some(a)) => Some(a.0),
        (None, None) => None,
    }
}

/// A room's equipment wanting its feed (Q6586): its handle, level, room, kind and tag.
struct UnitFeed {
    handle: Handle,
    level: String,
    room: String,
    kind: String,
    tag: String,
    at: Vec2,
}

/// A circuited device as the fill left it, for the equipment of its room: level, room, type
/// mark, what its keynote makes it the receptacle for, circuit, panel, where it is.
struct RoomDevice {
    level: String,
    room: String,
    mark: String,
    receptacle_for: String,
    circuit: String,
    panel: String,
    at: Vec2,
}

/// The words a room unit of `kind` (tagged `tag`) is named by, upper case: the rules data's
/// printed tag for its kind or the one its tag starts with (`equipment.room_unit_tags`) with its
/// own tag, and the loads a typical panel names it by (`equipment.typical_load_words`). None for
/// equipment the rules data names no room unit (a panel, a damper).
fn unit_words(kind: &str, tag: &str) -> (Vec<String>, Vec<String>) {
    let kind = kind.trim().to_ascii_lowercase();
    let tag = tag.trim().to_ascii_uppercase();
    let pairs = cadaddy_mepfix::wordrules::pairs("equipment.room_unit_tags");
    let ruled: Vec<(&str, &str)> =
        pairs.iter().filter(|(t, k)| *k == kind || tag == *t || tag.strip_prefix(t).is_some_and(|r| r.starts_with('-'))).copied().collect();
    let kinds: Vec<&str> = ruled.iter().map(|(_, k)| *k).chain([kind.as_str()]).collect();
    let loads: Vec<String> = kinds
        .iter()
        .flat_map(|k| cadaddy_mepfix::wordrules::group("equipment.typical_load_words", k).iter())
        .map(|w| w.to_ascii_uppercase())
        .collect();
    let mut tags: Vec<String> = ruled.iter().map(|(t, _)| t.to_ascii_uppercase()).collect();
    if (!tags.is_empty() || !loads.is_empty()) && !tag.is_empty() && !tags.contains(&tag) {
        tags.push(tag);
    }
    (tags, loads)
}

/// Whether upper-case `text` has `word` as a whole word (not inside another: `A` is not in `FAN`).
fn has_word(text: &str, word: &str) -> bool {
    let w = word.trim();
    if w.is_empty() {
        return false;
    }
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
    text.match_indices(w)
        .any(|(i, _)| edge(text.get(..i).and_then(|x| x.chars().next_back())) && edge(text.get(i + w.len()..).and_then(|x| x.chars().next())))
}

/// Whether a device's type mark is a unit's printed tag (`PTAC`, `PTAC-1`) of `tags`.
fn mark_names(mark: &str, tags: &[String]) -> bool {
    let m = mark.trim().to_ascii_uppercase();
    !m.is_empty() && tags.iter().any(|t| m == *t || m.strip_prefix(t.as_str()).is_some_and(|r| r.starts_with('-')))
}

/// A schedule row naming a unit's load (`loads`): its circuit label (`U-13,15`, a 2-pole's poles
/// numbered on the side), its number and description.
fn load_row(ps: &cadaddy_walk3d::PanelSchedule, loads: &[String]) -> Option<(String, String, String)> {
    let c = ps.circuits.iter().find(|c| {
        let up = c.description.to_ascii_uppercase();
        !c.number.trim().is_empty() && loads.iter().any(|w| has_word(&up, w))
    })?;
    let n: u32 = c.number.trim().split([',', ' ', '/']).next()?.trim().parse().ok()?;
    let poles: Vec<String> = (0..c.poles.clamp(1, 3)).map(|i| (n + 2 * i).to_string()).collect();
    Some((format!("{}-{}", ps.panel.trim(), poles.join(",")), c.number.trim().to_string(), c.description.trim().to_string()))
}

/// The room of `level` whose outline comes within `within` of `p`, the nearest.
fn room_near<'a>(rooms: &'a [RoomShape], level: Option<&str>, p: Vec2, within: f64) -> Option<&'a RoomShape> {
    rooms
        .iter()
        .filter(|r| r.level.is_none() || level.is_none() || r.level.as_deref().zip(level).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)))
        .filter(|r| dist_to(&r.bounds, p) <= within)
        .map(|r| (r, edge_dist(&r.outline, p)))
        .filter(|(_, dd)| *dd <= within)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(r, _)| r)
}

/// The room of `level` whose outline comes within `within` of `p` where that nearest point is on
/// the `out` side of `c` (a wall device's box and its face's direction), the nearest: a room
/// behind the wall the box is set in is never it.
fn room_near_side<'a>(rooms: &'a [RoomShape], level: Option<&str>, p: Vec2, within: f64, c: Vec2, out: Vec2) -> Option<&'a RoomShape> {
    rooms
        .iter()
        .filter(|r| r.level.is_none() || level.is_none() || r.level.as_deref().zip(level).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)))
        .filter(|r| dist_to(&r.bounds, p) <= within)
        .filter_map(|r| nearest_on(&r.outline, p).map(|q| (r, q)))
        .filter(|(_, q)| q.dist(p) <= within && (q.x - c.x) * out.x + (q.y - c.y) * out.y > 0.0)
        .min_by(|a, b| a.1.dist(p).total_cmp(&b.1.dist(p)))
        .map(|(r, _)| r)
}

/// The point of the closed `outline` nearest `p`.
fn nearest_on(outline: &[Vec2], p: Vec2) -> Option<Vec2> {
    let n = outline.len();
    (0..n)
        .filter_map(|i| Some((*outline.get(i)?, *outline.get((i + 1) % n)?)))
        .map(|(a, b)| {
            let ab = b - a;
            let len2 = ab.x * ab.x + ab.y * ab.y;
            let t = if len2 > 0.0 { ((p - a).x * ab.x + (p - a).y * ab.y) / len2 } else { 0.0 };
            a + ab * t.clamp(0.0, 1.0)
        })
        .min_by(|x, y| x.dist(p).total_cmp(&y.dist(p)))
}

/// How far `p` is from the nearest edge of the closed `outline`.
fn edge_dist(outline: &[Vec2], p: Vec2) -> f64 {
    let n = outline.len();
    (0..n)
        .filter_map(|i| Some((*outline.get(i)?, *outline.get((i + 1) % n)?)))
        .map(|(a, b)| {
            let ab = b - a;
            let len2 = ab.x * ab.x + ab.y * ab.y;
            let t = if len2 > 0.0 { ((p - a).x * ab.x + (p - a).y * ab.y) / len2 } else { 0.0 };
            p.dist(a + ab * t.clamp(0.0, 1.0))
        })
        .fold(f64::INFINITY, f64::min)
}

/// Set `key` unless a person set it (their value stays) or the store already has a value read
/// from the prints that the fill would only replace with an assumption.
/// A panel's breakers as built, over its printed schedule: the project rule
/// `custom/breaker_protection.<PANEL>` = `AF/GF` or `AF/GF except PTAC` (a printed circuit whose
/// description has a word after `except` keeps what is printed; so does a row with no
/// description, a multi-pole breaker's next row, and a space, which has no breaker).
pub(crate) struct AsBuiltBreakers {
    pub codes: Vec<String>,
    pub source: String,
    /// The rule's tier (`field_verified` where the breakers were read on site), and its key.
    pub tier: cadaddy_doc::projrules::SourceTier,
    pub key: String,
}

const AS_BUILT_RULE: &str = "breaker_protection.";

/// A device's circuit links from its own `panel` and `circuit`: the panel element it is fed from
/// (`fed_from_handle`; the room's own panel of that letter first, the room it stands in, else the
/// one it was stamped into) and its schedule row's breaker (`breaker_type`, `gfci_breaker`,
/// `breaker`, `poles`, `circuit_description`). The fill's, and a set's or a copy's again when its
/// circuit or panel changes (Q6501, [`super::circuitlinks`]). `gear`: the equipment elements by tag
/// (upper case); `equipment`, `schedules`: the spec's, by tag and by panel (upper case).
pub(crate) fn circuit_links(
    d: &Drawing,
    store: &mut Props,
    stamped: Option<&str>,
    gear: &HashMap<String, Handle>,
    equipment: &HashMap<String, &cadaddy_walk3d::MepEquipment>,
    schedules: &HashMap<String, &cadaddy_walk3d::PanelSchedule>,
    tally: &mut BTreeMap<String, usize>,
) {
    let panel = store.get(key::PANEL).filter(|p| p.has_value()).map(Prop::text);
    let circuit = store.get(key::CIRCUIT).filter(|p| p.has_value()).map(Prop::text);
    if let Some(p) = &panel {
        // The room's own panel of that letter (a guest room's G) before one elsewhere: the
        // room it stands in, else the unit it was stamped into (an entry's receptacle on
        // the corridor's wall line is the unit's, on the unit's panel).
        let rooms = [store.get(key::ROOM).filter(|r| r.has_value()).map(|r| r.text().trim().to_string()), stamped.map(str::to_string)];
        // The typical copy its circuit cell named first (Q6733), while it is a copy of its panel.
        let unit = store
            .get(UNIT_PANEL)
            .filter(|u| u.has_value())
            .map(|u| u.text().trim().to_ascii_uppercase())
            .filter(|u| u.starts_with(&format!("{}-", p.trim().to_ascii_uppercase())) && gear.contains_key(u));
        let own = unit.or_else(|| rooms.iter().flatten().map(|r| format!("{}-{}", p.trim(), r).to_ascii_uppercase()).find(|k| gear.contains_key(k)));
        let key = own.unwrap_or_else(|| p.trim().to_ascii_uppercase());
        if let Some(gh) = gear.get(&key) {
            put(store, "fed_from_handle", Prop::new(gh.hex(), Source::computed()).with_note("the panel the circuit tag names"), tally);
        }
        // (`G-13,15`: a two-pole's first.)
        let number =
            circuit.as_deref().and_then(|c| c.rsplit_once(['-', '/', '.']).map(|(_, n)| n.split(',').next().unwrap_or(n).trim().to_string()));
        let on = |c: &&cadaddy_walk3d::PanelCircuit| number.as_deref().is_some_and(|n| c.number.trim() == n);
        let printed = schedules.get(&p.trim().to_ascii_uppercase()).copied();
        let row = equipment.get(&key).and_then(|q| q.circuits.iter().find(on)).or_else(|| printed.and_then(|q| q.circuits.iter().find(on)));
        if let Some(c) = row {
            let src = Source::from_doc(SourceKind::Schedule, if c.source.is_empty() { "panel schedule" } else { &c.source });
            // Its breaker's type, the schedule's row the source: a schedule that marks
            // types and none on this row says a standard breaker; one that marks none
            // says nothing.
            if let Some(ps) = printed.filter(|ps| ps.circuits.iter().any(|x| !x.protection.is_empty()))
                && let Some(pc) = ps.circuits.iter().find(on)
            {
                // What was built, where the project says so, over what was printed.
                let built = as_built_breakers(d, p, &pc.description);
                let codes_of = built.as_ref().map_or(&pc.protection, |b| &b.codes);
                let (gf, af) = super::panelsched::protection_of(codes_of, &ps.legend);
                let kind = match (gf, af) {
                    (true, true) => "GFCI + AFCI (dual function)",
                    (true, false) => "GFCI",
                    (false, true) => "AFCI",
                    (false, false) => "standard",
                };
                let printed_as = format!("{} panel {} circuit {}", ps.source, ps.panel, pc.number);
                let codes = if pc.protection.is_empty() { "none".to_string() } else { pc.protection.join("/") };
                if let Some(b) = &built {
                    // A person's word on what was built: over any reading, the print's kept in the note.
                    let src = Source::from_doc(SourceKind::User, &b.source);
                    let note = format!("as built {}; {printed_as} prints {codes}", b.codes.join("/"));
                    store.set("breaker_type", Prop::new(kind.to_string(), src.clone()).with_note(&note));
                    store.set("gfci_breaker", Prop::new(if gf { "yes" } else { "no" }.to_string(), src));
                } else {
                    let row_src = Source::from_doc(SourceKind::Schedule, &printed_as);
                    put(store, "breaker_type", Prop::new(kind.to_string(), row_src.clone()).with_note(&format!("codes {codes}")), tally);
                    put(store, "gfci_breaker", Prop::new(if gf { "yes" } else { "no" }.to_string(), row_src), tally);
                }
            }
            if !c.breaker.trim().is_empty() {
                put(store, "breaker", Prop::new(c.breaker.trim().to_string(), src.clone()), tally);
            }
            if c.poles > 0 {
                put(store, "poles", Prop::new(c.poles, src.clone()), tally);
            }
            if !c.description.trim().is_empty() {
                put(store, "circuit_description", Prop::new(c.description.trim().to_string(), src), tally);
            }
        }
    }
}

pub(crate) fn as_built_breakers(d: &Drawing, panel: &str, description: &str) -> Option<AsBuiltBreakers> {
    let upper = description.to_ascii_uppercase();
    if upper.trim().is_empty() {
        return None;
    }
    let entries = d.project_rules.list_domain(cadaddy_doc::projrules::RuleDomain::Custom);
    let rule = entries.iter().find(|e| e.key.strip_prefix(AS_BUILT_RULE).is_some_and(|k| k.trim().eq_ignore_ascii_case(panel.trim())))?;
    let value = rule.active.value.to_ascii_uppercase();
    let (codes, except) = value.split_once(" EXCEPT ").unwrap_or((value.as_str(), ""));
    // Whole words: PTAC isn't in RECEPTACLES.
    let words = |t: &str| t.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let said = words(&upper);
    // A space has no breaker (a spare has).
    if said.iter().any(|w| w == "SPACE") || words(except).iter().any(|w| said.contains(w)) {
        return None;
    }
    let codes: Vec<String> = codes.split(['/', ',']).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    let source = if rule.active.source.is_empty() { format!("project rule {}", rule.key) } else { rule.active.source.clone() };
    (!codes.is_empty()).then(|| AsBuiltBreakers { codes, source, tier: rule.active.tier, key: rule.key.to_string() })
}

/// Where a panel's breakers as built aren't what its schedule prints: one line a panel, for a
/// finding (two documents disagreeing is never settled silently).
pub(crate) fn as_built_differences(d: &Drawing, schedules: &[cadaddy_walk3d::PanelSchedule]) -> Vec<String> {
    let mut out = Vec::new();
    for ps in schedules {
        let mut differ = Vec::new();
        let mut built_as = None;
        for c in &ps.circuits {
            if let Some(b) = as_built_breakers(d, &ps.panel, &c.description) {
                let same = b.codes.len() == c.protection.len() && b.codes.iter().all(|x| c.protection.iter().any(|y| y.eq_ignore_ascii_case(x)));
                if !same {
                    differ.push(c.number.clone());
                    built_as = Some((b.codes.join("/"), b.source));
                }
            }
        }
        if let Some((codes, source)) = built_as {
            out.push(format!("panel {}: {codes} as built ({source}); {} prints otherwise on circuits {}", ps.panel, ps.source, differ.join(", ")));
        }
    }
    out
}

fn put(store: &mut Props, key: &str, prop: Prop, filled: &mut BTreeMap<String, usize>) {
    if !prop.has_value() {
        return;
    }
    if let Some(old) = store.get(key) {
        if old.source.kind == SourceKind::User {
            return;
        }
        if old.has_value() && !old.source.kind.is_assumed() && prop.source.kind.is_assumed() {
            return;
        }
        // A value the build corrected for the field stays installed: the documents' value is
        // its design value, kept beside it (Q6560: a recessed panel its wall can't hold).
        if store.get(&format!("{}{key}", super::provenance::CORRECTION_PREFIX)).is_some_and(Prop::has_value) {
            return;
        }
    }
    if store.set(key, prop) {
        *filled.entry(key.to_string()).or_insert(0) += 1;
    }
}

/// The plan's texts by where they are (drawing units): a grid for nearby lookups.
struct TextGrid {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
    texts: Vec<(String, Vec2, f64)>,
}

impl TextGrid {
    fn new(texts: Vec<(String, Vec2, f64)>, cell: f64) -> Self {
        let cell = if cell.is_finite() && cell > 0.0 { cell } else { 1.0 };
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, (_, p, _)) in texts.iter().enumerate() {
            if p.is_finite() {
                cells.entry(((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)).or_default().push(i);
            }
        }
        TextGrid { cell, cells, texts }
    }

    /// The texts within `r` of `p` by their index in `texts`, with how far each is.
    fn near_ids(&self, p: Vec2, r: f64) -> Vec<(usize, f64)> {
        if !(p.is_finite() && r.is_finite() && r > 0.0) {
            return Vec::new();
        }
        let n = (r / self.cell).ceil() as i64;
        let (cx, cy) = ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64);
        let mut out = Vec::new();
        for gx in cx - n..=cx + n {
            for gy in cy - n..=cy + n {
                for i in self.cells.get(&(gx, gy)).into_iter().flatten() {
                    if let Some((_, q, _)) = self.texts.get(*i) {
                        let dd = q.dist(p);
                        if dd <= r {
                            out.push((*i, dd));
                        }
                    }
                }
            }
        }
        out
    }

    /// The texts within `r` of `p`, nearest first.
    fn near(&self, p: Vec2, r: f64) -> Vec<(&str, Vec2, f64)> {
        if !(p.is_finite() && r.is_finite() && r > 0.0) {
            return Vec::new();
        }
        let n = (r / self.cell).ceil() as i64;
        let (cx, cy) = ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64);
        let mut out: Vec<(&str, Vec2, f64)> = Vec::new();
        for gx in cx - n..=cx + n {
            for gy in cy - n..=cy + n {
                for i in self.cells.get(&(gx, gy)).into_iter().flatten() {
                    if let Some((t, q, h)) = self.texts.get(*i)
                        && q.dist(p) <= r
                    {
                        out.push((t.as_str(), *q, *h));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.1.dist(p).total_cmp(&b.1.dist(p)));
        out
    }
}

/// Whether `t` reads as a door number (`101`, `101A`, `D-12`, `1-104B`): short, with a digit,
/// letters and digits and at most two dashes; not a dimension or a size.
/// Whether a door's `found:` tag says its door schedule row gave its mark: built at its tag
/// (Q6609), or a drawn door the row no plan tags went to by its size (Q6874).
fn schedule_found(found: &str) -> bool {
    found.starts_with("schedule_tag") || found == super::wallgen::SCHEDULE_SIZE_FOUND
}

pub fn door_number(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty()
        && t.len() <= 7
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && t.matches('-').count() <= 2
        && !t.starts_with('-')
        && !t.ends_with('-')
        && t.chars().filter(|c| c.is_ascii_alphabetic()).count() <= 2
}

/// The airflow written in `t` (`150 CFM`, `CFM: 200`, `12x12 / 150CFM`).
pub fn cfm_in(t: &str) -> Option<f64> {
    let up = t.to_ascii_uppercase();
    let at = up.find("CFM")?;
    let before: String = up.get(..at).unwrap_or("").trim_end().chars().rev().take_while(|c| c.is_ascii_digit() || *c == ',').collect();
    let before: String = before.chars().rev().filter(|c| *c != ',').collect();
    let after: String = up.get(at + 3..).unwrap_or("").trim_start_matches([':', '=', ' ']).chars().take_while(char::is_ascii_digit).collect();
    let n: f64 = if before.is_empty() { after.parse().ok()? } else { before.parse().ok()? };
    (n.is_finite() && (10.0..=100_000.0).contains(&n)).then_some(n)
}

/// A built element's footprint, height range and centre, in model coordinates.
pub(crate) fn extent(d: &Drawing, e: &Entity) -> Option<(Bounds2, f64, f64)> {
    let EntityKind::Mesh(m) = &e.kind else {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        return (!b.is_empty()).then_some((b, 0.0, 0.0));
    };
    let mut b = Bounds2::EMPTY;
    let (mut z0, mut z1) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in m.vertices.iter().take(1_000_000) {
        if v.x.is_finite() && v.y.is_finite() && v.z.is_finite() {
            b = b.union(&Bounds2::from_points([Vec2::new(v.x, v.y)]));
            z0 = z0.min(v.z);
            z1 = z1.max(v.z);
        }
    }
    (!b.is_empty() && z0.is_finite()).then_some((b, z0, z1))
}

/// The two points a little past each long face of a footprint (a wall's sides; a door's).
fn sides(b: &Bounds2, out_by: f64) -> [Vec2; 2] {
    let c = b.center();
    if b.width() >= b.height() {
        let d = b.height() / 2.0 + out_by;
        [Vec2::new(c.x, c.y - d), Vec2::new(c.x, c.y + d)]
    } else {
        let d = b.width() / 2.0 + out_by;
        [Vec2::new(c.x - d, c.y), Vec2::new(c.x + d, c.y)]
    }
}

/// The distance from `p` to a footprint (0 inside).
fn dist_to(b: &Bounds2, p: Vec2) -> f64 {
    let dx = (b.min.x - p.x).max(p.x - b.max.x).max(0.0);
    let dy = (b.min.y - p.y).max(p.y - b.max.y).max(0.0);
    dx.hypot(dy)
}

/// The source of a value whose reader said how it got it (`tag`, `schedule`, `estimated-route`…).
pub(crate) fn source_said(how: &str, sheet: &str) -> Source {
    let h = how.trim().to_ascii_lowercase();
    if h.is_empty() || h.contains("estimat") || h.contains("default") || h.contains("typical") || h.contains("guess") || h.contains(key::SYSTEM) {
        let mut s = Source::of(SourceKind::Default);
        s.doc = Some(if h.is_empty() { "not read: the system's typical value".to_string() } else { h }).filter(|d| !d.is_empty());
        s
    } else if h.contains("schedule") {
        Source::from_doc(SourceKind::Schedule, sheet)
    } else if h.contains("note") {
        Source::from_doc(SourceKind::Note, sheet)
    } else if h.contains("user") || h.contains("hand") {
        Source::user()
    } else {
        Source::print(sheet, None)
    }
}

/// The value of a WALLGEN tag key on a built element (`size`, `system`, `tag`…).
/// The plaster ring each built wall device's box takes (its `mud_ring`, inches), by the id of
/// the spec device it was built from.
pub(crate) fn ring_depths(d: &Drawing) -> HashMap<String, f64> {
    d.model
        .iter()
        .filter_map(|e| {
            let id = made(e, DEVID)?;
            let depth = props::read(&e.common.xdata).get(key::MUD_RING).map(Prop::text).and_then(|t| t.trim().parse::<f64>().ok());
            Some((id, depth.filter(|v| v.is_finite() && *v > 0.0)?))
        })
        .take(MAX_ELEMENTS)
        .collect()
}

/// The devices that share a box with others (`mepatoms` rules `gang`), by tag: the gangs of
/// its box for the first of them (it carries the box's one plate), 0 for the rest.
pub(crate) fn gang_plates(d: &Drawing) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    // The pieces come last in a big model: as far as the atoms' own cap.
    for e in d.model.iter().take(super::mepatoms::MAX_ELEMENTS) {
        if !super::mepatoms::is_atom(e) {
            continue;
        }
        let ps = props::read(&e.common.xdata);
        if ps.get(super::mepatoms::ATOM_KEY).map(Prop::text).as_deref() != Some("box") {
            continue;
        }
        let Some(list) = ps.get("devices").map(Prop::text) else { continue };
        let ids: Vec<String> = list
            .split(',')
            .take(16)
            .filter_map(|h| Handle::parse_hex(h.trim()))
            .filter_map(|h| d.model.get(h))
            .filter_map(|e| made(e, DEVID))
            .collect();
        if ids.len() < 2 {
            continue;
        }
        let n = ids.len();
        for (i, id) in ids.into_iter().enumerate() {
            out.insert(id, if i == 0 { n } else { 0 });
        }
    }
    out
}

/// A door built at its door schedule tag where the plan draws no opening (Q6609,
/// `wallgen::doortags`): how it opens and its sill above its floor, from the schedule's words and
/// size, else the trade practice rule that built it (said so).
fn door_at_tag_props(store: &mut Props, e: &Entity, row: Option<&cadaddy_walk3d::ScheduleRow>, upf: f64, tally: &mut BTreeMap<String, usize>) {
    let rule = || Source::from_doc(SourceKind::Rule, super::wallgen::DOOR_AT_TAG_RULE);
    let words_say =
        |w: &str| row.is_some_and(|r| [&r.kind_type, &r.frame].iter().any(|t| t.as_deref().is_some_and(|t| t.to_ascii_uppercase().contains(w))));
    if let Some(op) = made(e, "operation") {
        let src = match row {
            Some(r) if words_say(&op.to_ascii_uppercase()) => Source::from_doc(SourceKind::Schedule, &format!("door schedule, mark {}", r.mark)),
            _ => rule(),
        };
        put(store, "operation", Prop::new(op, src), tally);
    }
    if let Some(sill) = made(e, "sill").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0) {
        let given = row.is_some_and(|r| r.sill_ft.is_some());
        let (src, note) = if given {
            (Source::from_doc(SourceKind::Schedule, "door schedule"), "the schedule's sill")
        } else {
            (rule(), "closes onto a counter top: the schedule gives no sill, the rule gives the counter height (its basis names the alternative)")
        };
        put(store, "sill_height", Prop::new(round2(sill / upf * 12.0), src).with_unit("in").with_note(note), tally);
    }
    if made(e, "counter").is_some() {
        put(store, "over_counter", Prop::new(true, rule()), tally);
    }
}

/// A built window's properties (Q6311): its type mark (the tag's, or the typical window's it
/// stands for), the schedule row's type, frame and rating, its width, its sill and height (the
/// row's, else the level's defaults, marked so), a storefront's assembly, its level and the room
/// it lights (the one room beside it: an outside wall's window has the outside on its other side).
#[allow(clippy::too_many_arguments)]
fn window_props(
    store: &mut Props,
    e: &Entity,
    b: &Bounds2,
    sp: &BuildingSpec,
    lvl: Option<&str>,
    shift: Vec2,
    upf: f64,
    rooms: &[RoomShape],
    tally: &mut BTreeMap<String, usize>,
) {
    let found = made(e, "found");
    let sheet = sheet_at(sp, b.center() - shift, lvl);
    let mark = made(e, "mark");
    let row = mark.as_deref().and_then(|m| sp.schedule.row(m)).filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window);
    if let Some(m) = &mark {
        let (src, note) = match found.as_deref() {
            Some("typical") => (
                Source::from_doc(SourceKind::Rule, "a typical window: the type of the level's tagged window of this opening's width"),
                "inferred: the opening has no tag of its own",
            ),
            Some("tag_on_wall") => (Source::print(&sheet, None), "the tag printed by an outside wall drawn through: the window's place is inferred"),
            Some("tag_opening") => (
                Source::print(&sheet, None),
                "the tag printed by the opening drawn for it (its jambs across a wall drawn through, the nearest to the tag): the window centred in that opening",
            ),
            Some("tag_jambs") => (
                Source::print(&sheet, None),
                "the tag printed by an outside wall drawn through, its type with no width given: the window's place is inferred, its width the jambs drawn there",
            ),
            // Typed by its width alone (Q6911): no tag is printed by it (Q6930).
            Some("glazing_type") => (
                Source::from_doc(SourceKind::Rule, "the window type the set schedules at the opening's width"),
                "derived: glazing drawn with no window tag by it; of the types scheduled at its width, one no window of the level had yet",
            ),
            Some("tag_typical_width") => (
                Source::print(&sheet, None),
                "the tag printed by an outside wall drawn through, its type with no width given: the window's place and width are inferred (the level's typical window)",
            ),
            _ => (Source::print(&sheet, None), "the window tag printed at the opening"),
        };
        put(store, key::TYPE_MARK, Prop::new(m.clone(), src).with_note(note), tally);
        if let Some(r) = row {
            let rs = Source::from_doc(SourceKind::Schedule, &format!("window schedule, mark {}", r.mark));
            for (key, v) in [("type", &r.kind_type), ("frame", &r.frame), ("fire_rating", &r.fire_rating)] {
                if let Some(v) = v.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                    put(store, key, Prop::new(v.to_string(), rs.clone()), tally);
                }
            }
        }
        if super::wallgen::storefront_mark(m, row) {
            let src = match row {
                Some(r) => Source::from_doc(SourceKind::Schedule, &format!("window schedule, mark {}", r.mark)),
                None => Source::from_doc(SourceKind::Rule, "rule data openings.storefront_mark_prefixes"),
            };
            put(store, "assembly", Prop::new("storefront", src), tally);
        }
    }
    // A glazed opening built as a storefront assembly by its width (Q6904), with the mullions the
    // plan draws in it.
    if made(e, "assembly").as_deref() == Some("storefront") && !mark.as_deref().is_some_and(|m| super::wallgen::storefront_mark(m, row)) {
        let src = Source::from_doc(SourceKind::Rule, &super::wallgen::storefront_rule_basis());
        put(store, "assembly", Prop::new("storefront", src), tally);
    }
    if let Some(n) = made(e, "mullions").and_then(|v| v.parse::<u32>().ok()) {
        put(
            store,
            "mullions",
            Prop::new(f64::from(n), Source::print(&sheet, None)).with_note("vertical mullions the plan draws in the storefront"),
            tally,
        );
    }
    // Its width along the wall (the opening it fills): its frame's long side at any angle.
    let width = super::wallgen::opening_plan_width(e).map_or(b.width().max(b.height()), |(w, ..)| w) / upf * 12.0;
    if width.is_finite() && width > 0.0 {
        let src = match row.and_then(|r| r.width_in) {
            Some(w) if (w - width).abs() <= 1.0 => {
                Source::from_doc(SourceKind::Schedule, &format!("window schedule, mark {}", mark.as_deref().unwrap_or("")))
            }
            _ => Source::computed(),
        };
        put(store, "width", Prop::new(round2(width), src).with_unit("in"), tally);
    }
    // Sill and head above its floor, as built: the schedule row's, else the level's defaults.
    let num = |k: &str| made(e, k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
    if let (Some(sill), Some(head)) = (num("sill"), num("head"))
        && head > sill
    {
        let from_row = row.is_some_and(|r| r.sill_ft.is_some() || r.head_ft.is_some() || r.height_in.is_some());
        let src = if from_row {
            Source::from_doc(SourceKind::Schedule, &format!("window schedule, mark {}", mark.as_deref().unwrap_or("")))
        } else if mark.as_deref().is_some_and(|m| super::wallgen::storefront_mark(m, row)) && sill.abs() < 1e-6 {
            Source::from_doc(SourceKind::Rule, "a storefront stands on the floor (no sill given)")
        } else {
            Source::of(SourceKind::Default)
        };
        let note = (!from_row).then_some("no schedule row gives it: the building's window sill and head (openings.window_sill_ft / window_head_ft)");
        let with = |p: Prop| match note {
            Some(n) => p.with_note(n),
            None => p,
        };
        put(store, "sill_height", with(Prop::new(round2(sill / upf * 12.0), src.clone()).with_unit("in")), tally);
        put(store, "height", with(Prop::new(round2((head - sill) / upf * 12.0), src).with_unit("in")), tally);
    }
    if let Some(l) = lvl {
        put(store, key::LEVEL, Prop::new(l.to_string(), Source::computed()), tally);
    }
    let room = window_room(rooms, lvl, b, upf);
    if let Some(r) = room {
        put(store, key::ROOM, Prop::new(r.label.clone(), Source::computed()), tally);
    }
}

/// The room a window (its box `b`, `upf` units per foot) lights: a room on one side of it (an
/// outside wall's window: only one), the nearest past its wall's face, out to a few feet (a unit's
/// sleeve, a furred wall or a sill drawn against the inside face keeps the room's outline off the
/// wall there, Q6311), else the room its middle is in.
fn window_room<'a>(rooms: &'a [RoomShape], lvl: Option<&str>, b: &Bounds2, upf: f64) -> Option<&'a RoomShape> {
    (1..=WINDOW_ROOM_STEPS).flat_map(|n| sides(b, f64::from(n) * SIDE_FT * upf)).chain([b.center()]).find_map(|p| room_at(rooms, lvl, p))
}

/// How many [`SIDE_FT`] steps past its wall's faces a window looks for the room it lights.
const WINDOW_ROOM_STEPS: u32 = 3;

/// What a wall shows of its type (Q6594): the keys a wall's form asks for that its type gives.
const WALL_TYPE_KEYS: [&str; 4] = ["assembly", "fire_rating", "stud_size", "stud_spacing"];
/// A value no document gives (the forms count it missing, with its note as the reason).
const NOT_STATED: &str = "not stated in the documents";

/// A wall type's build-up face to face, by side: `side 1: 5/8" Type X gypsum board | core: 2x6
/// wood studs @ 16" o.c. + R-19 batt (in the cavity) | side 2: …`.
pub(crate) fn assembly_text(a: &cadaddy_walk3d::Assembly) -> String {
    use cadaddy_walk3d::LayerSide;
    let mut parts: Vec<String> = Vec::new();
    for (side, word) in [(LayerSide::Side1, "side 1"), (LayerSide::Core, "core"), (LayerSide::Side2, "side 2")] {
        let layers: Vec<String> = a
            .layers
            .iter()
            .take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS)
            .filter(|l| l.side == side)
            .map(|l| (l.material.trim().chars().take(200).collect::<String>(), l.in_cavity))
            .filter(|(m, _)| !m.is_empty())
            .map(|(m, cavity)| if cavity { format!("{m} (in the cavity)") } else { m })
            .collect();
        if !layers.is_empty() {
            parts.push(format!("{word}: {}", layers.join(" + ")));
        }
    }
    parts.join(" | ")
}

/// A wall's type data as derived properties (Q6594): its build-up by side, fire rating and the
/// tested design, acoustic rating, insulation, stud size and spacing (as its framing is laid) and
/// head condition, sourced to the legend. `said`: the plan prints the wall's type (or a person
/// gave it); else its type is its layer's or a guess and the values are derived by that rule. A
/// wall with no type, or one whose type no legend gives, shows the form's keys as not stated,
/// saying why. A person's value stays ([`put`]).
fn wall_type_data(
    store: &mut Props,
    ty: Option<&str>,
    wt: Option<&cadaddy_walk3d::WallType>,
    said: bool,
    own_head: Option<String>,
    rules: &super::tradeatoms::Rules,
    tally: &mut BTreeMap<String, usize>,
) {
    let Some((wt, a)) = wt.and_then(|w| w.assembly.as_ref().map(|a| (w, a))) else {
        let why = match ty {
            Some(t) => format!("wall type {t} has no legend entry: no build-up read for it"),
            None => "untyped wall: no type tag on the plan, none for its layer and none given by a person".to_string(),
        };
        for key in WALL_TYPE_KEYS {
            put(store, key, Prop::new(NOT_STATED, Source::of(SourceKind::Default)).with_note(&why), tally);
        }
        return;
    };
    let legend = if a.source.trim().is_empty() { format!("wall type {}", wt.name) } else { a.source.chars().take(200).collect() };
    let src = if super::wallbuildup::is_derived(a) {
        // A build-up no legend gives, derived from the other documents (Q6712): a rule's, with
        // its basis.
        Source::from_doc(SourceKind::Rule, &legend)
    } else if said {
        Source::from_doc(SourceKind::Legend, &legend)
    } else {
        Source::from_doc(SourceKind::Rule, &format!("{legend}; the wall's type is not tagged on the plan (its layer's, or a guess)"))
    };
    // The legend's own value takes the wall's source; a rule's or a person's rule keeps its own.
    let own = |s: Source| if s.kind == SourceKind::Legend { src.clone() } else { s };
    let assembly = assembly_text(a);
    if !assembly.is_empty() {
        put(store, "assembly", Prop::new(assembly, src.clone()), tally);
    }
    match a.fire_rating.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => put(store, "fire_rating", Prop::new(r, src.clone()), tally),
        None => put(store, "fire_rating", Prop::new("not rated", src.clone()).with_note("the legend gives the type no fire rating"), tally),
    }
    if let Some(t) = a.notes.iter().take(64).find_map(|n| n.strip_prefix("tested assembly ")).map(str::trim).filter(|t| !t.is_empty()) {
        put(store, "tested_design", Prop::new(t, src.clone()), tally);
    }
    if let Some(r) = a.acoustic_rating.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        put(store, "acoustic_rating", Prop::new(r, src.clone()), tally);
    }
    let insulation: Vec<&str> = a
        .layers
        .iter()
        .take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS)
        .filter(|l| l.category.trim().eq_ignore_ascii_case("insulation"))
        .map(|l| l.material.trim())
        .filter(|m| !m.is_empty())
        .collect();
    if !insulation.is_empty() {
        put(store, "insulation", Prop::new(insulation.join(" + "), src.clone()), tally);
    }
    match super::tradeatoms::studs_of(wt, rules) {
        Some(st) => {
            put(store, "stud_size", Prop::new(st.size, own(st.size_src)), tally);
            if let Some((g, g_src)) = st.gauge {
                put(store, "stud_gauge", Prop::new(g, own(g_src)), tally);
            }
            put(store, "stud_spacing", Prop::new(round2(st.spacing_in), own(st.spacing_src)).with_unit("in"), tally);
        }
        None => {
            let why = "its type's build-up has no studs (no framing layer: masonry, concrete or none read)";
            for key in ["stud_size", "stud_spacing"] {
                put(store, key, Prop::new("n/a", src.clone()).with_note(why), tally);
            }
        }
    }
    let mut head: Vec<String> = Vec::new();
    if let Some(h) = a.height {
        head.push(h.text(a.above_ceiling_in));
    }
    if let Some(h) = &a.head {
        head.push(match h.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            Some(d) => format!("{} (detail {d})", h.text()),
            None => h.text(),
        });
    }
    if let Some(o) = own_head.filter(|o| !o.trim().is_empty()) {
        head.push(format!("this wall's top: {}", o.trim().chars().take(200).collect::<String>()));
    }
    if !head.is_empty() {
        put(store, "head_condition", Prop::new(head.join("; "), src), tally);
    }
}

fn made(e: &Entity, key: &str) -> Option<String> {
    super::bimlook::made_tag(e, key).map(str::to_string).filter(|v| !v.trim().is_empty())
}

/// The key a typical panel's copy a circuit cell names is kept under (`U-101` for a cell's
/// `U-101 13,15`): the unit's own panel, its circuit's panel the schedule's name.
pub(crate) const UNIT_PANEL: &str = "unit_panel";

/// What a circuit cell says beside its circuit (Q6733): the typical copy it names (the unit's own
/// panel), the breaker and poles it prints and the load it describes. A person's value stays;
/// the schedule's row, where one is found, is put over these after.
fn put_cell_parts(store: &mut Props, cell: &super::circuitcell::Cell, src: Source) {
    let mut set = |k: &str, p: Prop| {
        if !store.get(k).is_some_and(|o| o.source.kind == SourceKind::User) {
            store.set(k, p);
        }
    };
    if let Some(copy) = &cell.copy {
        set(UNIT_PANEL, Prop::new(copy.clone(), src.clone()).with_note(&format!("the copy of typical panel {} the circuit names", cell.panel)));
    }
    if let Some(b) = &cell.breaker {
        set("breaker", Prop::new(b.clone(), src.clone()));
    }
    if let Some(p) = cell.poles {
        set("poles", Prop::new(p, src.clone()));
    }
    if !cell.description.is_empty() {
        set("circuit_description", Prop::new(cell.description.clone(), src));
    }
}

/// Circuit labels one equipment record's circuit lists, at most.
const MAX_RECORD_CIRCUITS: usize = 12;

/// The circuit a built element's own record names ([`record_circuit`]).
#[derive(Debug, PartialEq)]
struct RecordCircuit {
    /// The circuit as one key (`LP1-2,4`; several on one panel `SP-15,13,11`, as their run
    /// carries them).
    key: String,
    /// Its panel; empty when its circuits are on several.
    panel: String,
    /// Each circuit's own label when there are several (`SP-15`, `SP-13`, `SP-11`).
    each: Vec<String>,
}

/// The circuit a built element's own record names (`prop:CIRCUIT`, its `prop:PANEL` beside a
/// bare number): one circuit (`LP1-2,4`, `2,4` on panel `LP1`), or several labels (`SP-15, SP-13,
/// SP-11`: a sign fed by three circuits). None when it names none (`not named`, `tied: RFI`).
fn record_circuit(circuit: &str, panel: Option<&str>) -> Option<RecordCircuit> {
    let compact: String = circuit.split_whitespace().collect();
    if compact.is_empty() || compact.len() > 200 {
        return None;
    }
    let one = super::printcond::parse_circuit(&compact).or_else(|| {
        let p = panel.map(str::trim).filter(|p| !p.is_empty())?;
        super::printcond::parse_circuit(&format!("{p}-{compact}"))
    });
    if let Some((p, n)) = one {
        return Some(RecordCircuit { key: format!("{p}-{n}"), panel: p, each: Vec::new() });
    }
    // Several labels, each a circuit of its own.
    let mut labels: Vec<(String, String)> = Vec::new();
    for tok in circuit.split(|c: char| c.is_whitespace() || c == ';').map(|t| t.trim_matches([',', ';'])).filter(|t| !t.is_empty()) {
        if labels.len() >= MAX_RECORD_CIRCUITS {
            return None;
        }
        labels.push(super::printcond::parse_circuit(tok)?);
    }
    if labels.len() < 2 {
        return None;
    }
    let each: Vec<String> = labels.iter().map(|(p, n)| format!("{p}-{n}")).collect();
    let first = labels.first().map(|(p, _)| p.clone()).unwrap_or_default();
    if labels.iter().all(|(p, _)| *p == first) {
        let nums = labels.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(",");
        let (p, n) = super::printcond::parse_circuit_list(&format!("{first}-{nums}"))?;
        Some(RecordCircuit { key: format!("{p}-{n}"), panel: p, each })
    } else {
        Some(RecordCircuit { key: each.join(", "), panel: String::new(), each })
    }
}

/// An equipment record's circuit set on its element: `circuit`, each one in `circuits` when it
/// is several, its `panel` and `fed_from`; a panel no document has kept as printed and for
/// review (the design value beside), as a device's.
fn put_record_circuit(store: &mut Props, rc: &RecordCircuit, src: Source, known: &BTreeSet<String>, tally: &mut BTreeMap<String, usize>) {
    // A person's circuit for it outranks its record's, panel and feed with it.
    if store.get(key::CIRCUIT).is_some_and(|p| p.source.kind == SourceKind::User) {
        return;
    }
    let note = "the circuit its build record names";
    put(store, key::CIRCUIT, Prop::new(rc.key.clone(), src.clone()).with_note(note), tally);
    if rc.each.len() > 1 {
        put(store, "circuits", Prop::new(rc.each.join(", "), src.clone()).with_note(note), tally);
    }
    if rc.panel.is_empty() {
        return;
    }
    put(store, key::PANEL, Prop::new(rc.panel.clone(), src.clone()).with_note(note), tally);
    let fed = format!("panel {}, circuit {}", rc.panel, rc.key);
    if super::breakers::names_no_panel(known, &rc.panel) {
        if store.get(key::FED_FROM).is_some_and(|p| p.source.kind == SourceKind::User) {
            return;
        }
        let br = super::breakers::rules();
        let fix = super::provenance::Correction {
            key: key::FED_FROM.into(),
            design: fed,
            corrected: format!("no panel of the documents: circuit label {} as printed, for review", rc.key),
            reason: br.unknown_panel_reason.clone(),
            rule: br.panel_rule.clone(),
        };
        if super::provenance::correct(store, &fix, src) {
            *tally.entry(key::FED_FROM.into()).or_default() += 1;
        }
    } else {
        put(store, key::FED_FROM, Prop::new(fed, src).with_note(note), tally);
    }
}

/// An equipment's capacity, from its schedule row's values (`cfm`, `tons`, `MBH`, `kW`, `gpm`,
/// `gal`): the first one there is, with its unit.
fn capacity_of(props: &[(String, String)]) -> Option<(String, String)> {
    let units: [(&str, &str); 9] = [
        ("CAPACITY", ""),
        ("CFM", "cfm"),
        ("TON", "tons"),
        ("MBH", "MBH"),
        ("BTU", "BTU/h"),
        ("KW", "kW"),
        ("GPM", "gpm"),
        ("GAL", "gal"),
        ("HP", "hp"),
    ];
    for (word, unit) in units {
        if let Some((_, v)) = props.iter().find(|(k, v)| k.to_ascii_uppercase().contains(word) && v.chars().any(|c| c.is_ascii_digit())) {
            return Some((v.trim().to_string(), unit.to_string()));
        }
    }
    None
}

/// Fill the built model's elements from what the readers found; per kind, how many values went
/// on each key.
/// `built_only`: the build's rooms alone (after a job's build: its rooms stage already traced the
/// plans sheet by sheet, so tracing the whole drawing again finds nothing new and, on a set of
/// many imported plans, takes very long).
pub(crate) fn fill(s: &mut Session, built_only: bool) -> Result<Value> {
    let (mut sp, stored) = super::bspec::current(s, FILL)?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // The rooms (the build's, or the plan's), in model coordinates.
    let rooms3 = if built_only { super::rooms3d::built(s).unwrap_or_default() } else { super::rooms3d::rooms(s).unwrap_or_default() };
    let rooms: Vec<RoomShape> = rooms3
        .iter()
        .filter(|r| r.outline.len() >= 3)
        .map(|r| RoomShape {
            bounds: Bounds2::from_points(r.outline.iter().copied()),
            outline: r.outline.clone(),
            level: r.level.clone(),
            label: room_label(r.number.as_deref(), &r.name),
        })
        .collect();
    let d = s.doc()?;
    // The plan's texts, for door numbers and airflows.
    let plan = super::bspec::plan_objects(d);
    let texts: Vec<(String, Vec2, f64)> =
        super::perceive::texts(&plan).into_iter().map(|(_, t, p, h)| (t, p, h)).filter(|(t, _, _)| !t.is_empty()).collect();
    let grid = TextGrid::new(texts, 4.0 * upf);
    // The runs and terminals by the ids their built objects carry.
    let runs: HashMap<String, &cadaddy_walk3d::MepRun> = sp.mep.runs.iter().map(|r| (super::mep::run_base(r), r)).collect();
    let equipment: HashMap<String, &cadaddy_walk3d::MepEquipment> = sp.mep.equipment.iter().map(|e| (e.tag.trim().to_ascii_uppercase(), e)).collect();
    // The panel schedules as printed (a typical guest-room panel's, panels the plans don't place).
    let schedules: HashMap<String, &cadaddy_walk3d::PanelSchedule> =
        sp.mep.panel_schedules.iter().map(|p| (p.panel.trim().to_ascii_uppercase(), p)).collect();
    // The panels the documents have, for the circuits equipment records name.
    let known_panels = super::breakers::documented_panels(&sp);
    let cells = super::circuitcell::Panels::of(&sp);
    // The walls, for the devices' host walls.
    let mut walls: Vec<(Handle, Option<String>, Bounds2)> = Vec::new();
    let mut work: Vec<(Handle, Kind)> = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS * 4) {
        let Some(kind) = super::elemprops::element_kind(e) else { continue };
        if kind == Kind::Wall
            && let Some((b, _, _)) = extent(d, e)
        {
            walls.push((e.handle, super::bspec::made_level(e), b));
        }
        work.push((e.handle, kind));
        if work.len() >= MAX_ELEMENTS {
            break;
        }
    }
    // The panels and other equipment by tag, for the devices' fed_from.
    let gear: HashMap<String, Handle> = work
        .iter()
        .filter(|(_, k)| *k == Kind::Equipment)
        .filter_map(|(h, _)| d.model.get(*h).and_then(|e| made(e, "tag")).map(|t| (t.trim().to_ascii_uppercase(), *h)))
        .collect();
    let room_level = |label: &str| rooms3.iter().find(|r| room_label(r.number.as_deref(), &r.name).eq_ignore_ascii_case(label));
    // The unit serving each air terminal (Q6318).
    // A room by its label and name (`102 STORAGE`): a schedule's `SERVES` names rooms by name.
    let served = super::airserve::serve(d, &sp, &|lvl, p| {
        room_at(&rooms, lvl, p).map(|r| {
            match room_level(&r.label).map(|x| x.name.trim()).filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(&r.label)) {
                Some(name) => format!("{} {name}", r.label),
                None => r.label.clone(),
            }
        })
    });
    let mut filled: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut changes: Vec<(Handle, Props)> = Vec::new();
    // Wall boxes on walls of no known build-up (the spec has wall types with build-ups).
    let mut untyped_boxes = 0usize;
    // Devices in no room, per level.
    let mut no_room: BTreeMap<String, usize> = BTreeMap::new();
    // Why each is in no room, and the first few of them.
    let mut no_room_why: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut no_room_listed: Vec<Value> = Vec::new();
    // Equipment in no room, per level, why, and the first few (Q6586); how many took the room on
    // their service face; the room equipment wanting its feed, and the circuited devices of the
    // rooms that may feed it.
    let mut eq_no_room: BTreeMap<String, usize> = BTreeMap::new();
    let mut eq_no_room_why: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut eq_no_room_listed: Vec<Value> = Vec::new();
    let mut rooms_by_face = 0usize;
    let mut unit_feeds: Vec<UnitFeed> = Vec::new();
    let mut room_devices: Vec<RoomDevice> = Vec::new();
    // Read devices the plans put in no room (a lobby's, a laundry's: not a typical room's), by
    // tag id: the room their element stands in, for the spec's tags too.
    let mut tag_rooms: Vec<(String, String)> = Vec::new();
    // Each read device's place on its plan (drawing units), by tag id.
    let plan_at: HashMap<&str, Vec2> =
        sp.tags.iter().filter(|t| t.id.starts_with("device:")).map(|t| (t.id.as_str(), Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf))).collect();
    // Not into a typical room's unit: its devices are its plans' (stamped and booked by the build),
    // not another trade's or a floor above's that stands over it.
    // Each door: its number (none when nothing names it), the room it serves, and whether a
    // schedule row was found for it.
    let mut doors: Vec<DoorSeen> = Vec::new();
    let door_rows = sp.schedule.rows.iter().filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Door).count();
    // The number printed at each door and its door schedule row, each tag given to one door
    // (Q6454: a tag names one opening).
    let door_tags = DoorTags::assign(d, &work, &grid, &sp.schedule, upf);
    let unit_rooms: BTreeSet<String> = sp
        .unit_instances
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|u| u.get("number").and_then(serde_json::Value::as_str))
        .map(|n| n.trim().to_ascii_uppercase())
        .collect();
    // Each luminaire's fixture schedule row by its type mark, and what its documents say of it
    // (Q6590): the guided job's lighting stage and this fill share it.
    let doc_order = super::provenance::rule("G-DOC-ORDER").id;
    let no_spec = super::lighting::Sayings::new();
    let mut lum = LuminaireRows::default();
    // The trade rules a wall type's studs are laid by, read at the first wall.
    let mut wall_rules: Option<super::tradeatoms::Rules> = None;
    for (h, kind) in &work {
        let Some(e) = d.model.get(*h) else { continue };
        let mut store = props::read(&e.common.xdata);
        let before = store.clone();
        let tally = filled.entry(kind.to_string()).or_default();
        let level = super::bspec::made_level(e);
        let lvl = level.as_deref();
        let ext = extent(d, e);
        let level_z = lvl.and_then(|l| sp.level(l)).map_or(0.0, |l| l.elevation_ft * upf);
        let shift = super::bspec::stacked_by(e);
        match &kind {
            k if super::elemprops::is_device_kind(k) && (made(e, DEVID).is_some() || matches!(k, Kind::Device)) => {
                let Some((b, z0, z1)) = ext else { continue };
                let c = b.center();
                // Said again below while it is still in no room.
                store.remove(ROOM_REVIEW);
                let switch = store.get(key::TYPE_MARK).map(Prop::text).is_some_and(|m| kind_of(&m) == "switch");
                let reach = if switch { SWITCH_WALL_FT } else { HOST_WALL_FT };
                // The wall the build set it in stays its host; else the nearest wall of its level.
                let built_host = store
                    .get(key::HOST_WALL)
                    .filter(|p| p.note.as_deref() == Some(HOST_NOTE))
                    .and_then(|p| Handle::parse_hex(p.text().trim()))
                    .and_then(|h| walls.iter().find(|(wh, _, _)| *wh == h))
                    .map(|(wh, _, wb)| (wh, dist_to(wb, c)));
                let host = built_host.or_else(|| {
                    walls
                        .iter()
                        .filter(|(_, l, _)| l.as_deref().zip(lvl).is_none_or(|(a, b)| a.eq_ignore_ascii_case(b)))
                        .map(|(wh, _, wb)| (wh, dist_to(wb, c)))
                        .filter(|(_, dd)| *dd <= reach * upf)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                });
                // A box set in a wall serves the room past its face.
                let face_dir = store.get("face_normal").or_else(|| store.get("host_face")).and_then(|p| {
                    let t = p.text();
                    let (a, b) = t.split_once(',')?;
                    let v = Vec2::new(a.trim().parse().ok()?, b.trim().parse().ok()?);
                    v.is_finite().then_some(v)
                });
                // The room it stands in; a device on a wall line (a receptacle drawn on the wall)
                // the room on the face it serves, the side of the wall it is drawn on; else a room
                // within a foot of it.
                let host_bounds = host.and_then(|(wh, _)| walls.iter().find(|(w, _, _)| w == wh)).map(|(_, _, wb)| *wb);
                // A box set in a wall facing one way serves only that side: never the room behind
                // its wall, whatever is near.
                let face_probe = (BOX_IN[0] / 12.0 + FACE_PROBE_FT) * upf;
                // (Its box's own middle is in the wall, where a room traced into the wall from
                // behind may reach: a point an inch past its face, then further out.)
                let served = match face_dir {
                    Some(o) => room_at(&rooms, lvl, c + o * face_probe)
                        .or_else(|| room_at(&rooms, lvl, c + o * ((BOX_IN[0] / 2.0 + 1.0) / 12.0 * upf)))
                        .map(|r| (r, "the room on the face of the wall it is set in"))
                        .or_else(|| {
                            room_near_side(&rooms, lvl, c + o * face_probe, ROOM_NEAR_FT * upf, c, o)
                                .map(|r| (r, "the room within a foot of the face it is set in"))
                        }),
                    None => room_at(&rooms, lvl, c)
                        .map(|r| (r, "the room the device stands in"))
                        .or_else(|| {
                            host_bounds
                                .and_then(|wb| room_by_face(&rooms, lvl, &wb, c, upf))
                                .map(|r| (r, "the room on the face of the wall it serves"))
                        })
                        .or_else(|| room_near(&rooms, lvl, c, ROOM_NEAR_FT * upf).map(|r| (r, "the room within a foot of it"))),
                };
                // A typical room's device the room it was stamped into (its bath is that room's).
                let stamped = made(e, DEVID)
                    .and_then(|id| sp.tags.iter().find(|t| t.id == id))
                    .and_then(|t| t.fields.get(key::ROOM))
                    .map(|f| f.value.trim().to_string())
                    .filter(|r| !r.is_empty());
                match (served, stamped.clone()) {
                    (Some((r, note)), stamped) => {
                        if stamped.is_none()
                            && !unit_rooms.contains(&r.label.trim().to_ascii_uppercase())
                            && let Some(id) = made(e, DEVID)
                        {
                            tag_rooms.push((id, r.label.clone()));
                        }
                        put(&mut store, key::ROOM, Prop::new(r.label.clone(), Source::computed()).with_note(note), tally);
                    }
                    (None, Some(r)) => {
                        put(&mut store, key::ROOM, Prop::new(r, Source::computed()).with_note("the typical room it was stamped into"), tally)
                    }
                    (None, None) => {
                        // Not in a room: the corridor, stair or hoistway it stands in (or is on the
                        // wall of, within a foot), from the plans' circulation spaces.
                        // Where the plans put it (its read tag's place; the built model stacks the
                        // levels), else its built place less the stacking.
                        let q = made(e, DEVID).and_then(|id| plan_at.get(id.as_str()).copied()).unwrap_or(c - shift);
                        let reach = ROOM_NEAR_FT * upf;
                        // Set in a wall: the space past the face it is set in, not one behind it.
                        let probes: Vec<[f64; 2]> = match face_dir {
                            Some(o) => {
                                let f = c - shift + o * face_probe;
                                let g = f + o * reach;
                                vec![[f.x, f.y], [g.x, g.y]]
                            }
                            None => vec![[q.x, q.y], [q.x + reach, q.y], [q.x - reach, q.y], [q.x, q.y + reach], [q.x, q.y - reach]],
                        };
                        let space = sp.circulation.iter().find(|cs| {
                            lvl.is_some_and(|l| cs.level.eq_ignore_ascii_case(l)) && !cs.name.trim().is_empty() && probes.iter().any(|p| cs.holds(*p))
                        });
                        match space {
                            Some(cs) => {
                                let name = cs.name.trim().to_string();
                                if let Some(id) = made(e, DEVID) {
                                    tag_rooms.push((id, name.clone()));
                                }
                                let what = match cs.kind {
                                    cadaddy_walk3d::CirculationKind::Corridor => "corridor",
                                    cadaddy_walk3d::CirculationKind::Stair => "stair",
                                    cadaddy_walk3d::CirculationKind::Hoistway => "hoistway",
                                };
                                put(&mut store, key::ROOM, Prop::new(name, Source::computed()).with_note(&format!("the {what} it stands in")), tally);
                            }
                            None => {
                                // In no room: a finding with its reason, never silently '(no room)'.
                                *no_room.entry(lvl.unwrap_or("").to_string()).or_default() += 1;
                                let behind =
                                    face_dir.and_then(|o| [face_probe + upf, 2.0 * upf].into_iter().find_map(|k| room_at(&rooms, lvl, c - o * k)));
                                let (why, text) = match (face_dir, behind) {
                                    (Some(_), Some(r)) => (
                                        NO_ROOM_BEHIND,
                                        format!(
                                            "the face of the wall it is set in is in no traced room, corridor or stair; room {} is behind its wall (an outside device, or its face is the wrong one)",
                                            r.label
                                        ),
                                    ),
                                    (Some(_), None) => (NO_ROOM_EITHER, NO_ROOM_EITHER.to_string()),
                                    (None, _) => (NO_ROOM_OFF_WALL, NO_ROOM_OFF_WALL.to_string()),
                                };
                                *no_room_why.entry(why).or_default() += 1;
                                if no_room_listed.len() < MAX_LISTED {
                                    let at = c - shift;
                                    no_room_listed.push(json!({
                                        "handle": h.hex(), key::LEVEL: lvl.unwrap_or(""), "at_ft": [round2(at.x / upf), round2(at.y / upf)], "why": text,
                                    }));
                                }
                                store.set(ROOM_REVIEW, Prop::new(format!("review: in no room: {text}"), Source::computed()));
                            }
                        }
                    }
                }
                if let Some((wh, _)) = host {
                    if built_host.is_none() {
                        put(&mut store, key::HOST_WALL, Prop::new(wh.hex(), Source::computed()).with_note("the nearest wall of its level"), tally);
                    }
                    // A box in the wall (below 7' off the floor): the finish on its face, from the
                    // wall's type (the legend's layers), and the plaster ring that reaches it.
                    let in_wall = (z0 - level_z) / upf < WALL_BOX_FT;
                    let wall_type =
                        d.model.get(*wh).and_then(|w| made(w, "type")).and_then(|t| sp.wall_types.iter().find(|x| x.name.eq_ignore_ascii_case(&t)));
                    // A box in a wall whose build-up nothing says: no ring can be given.
                    if in_wall && sp.wall_types.iter().any(|t| t.assembly.is_some()) && wall_type.and_then(|wt| wt.assembly.as_ref()).is_none() {
                        untyped_boxes += 1;
                    }
                    if in_wall && let Some(wt) = wall_type {
                        let room = room_at(&rooms, lvl, c).map_or("", |r| r.label.as_str());
                        if let Some((depth, words, note)) = super::walltypes::box_face(wt, room) {
                            let src = Source::from_doc(SourceKind::Spec, &format!("wall type {}", wt.name));
                            put(&mut store, "wall_type", Prop::new(wt.name.clone(), src.clone()), tally);
                            put(&mut store, "wall_finish", Prop::new(words, src.clone()).with_note("board and channels on the box's face"), tally);
                            if let Some(ring) = super::walltypes::ring_for(depth) {
                                // A wall no tag typed: its type is a guess, and the ring with it.
                                let guessed = d.model.get(*wh).and_then(|w| extent(d, w)).and_then(|(wb, _, _)| {
                                    sp.walls.iter().find(|m| {
                                        m.status() == cadaddy_walk3d::MarkStatus::Guess
                                            && m.wall_type.eq_ignore_ascii_case(&wt.name)
                                            && lvl.is_some_and(|l| l.eq_ignore_ascii_case(&m.level))
                                            && dist_to(&wb, Vec2::new((m.a[0] + m.b[0]) / 2.0, (m.a[1] + m.b[1]) / 2.0) + shift) <= upf
                                    })
                                });
                                let mut text = note.unwrap_or_else(|| format!("reaches {} of finish", super::walltypes::frac(depth)));
                                if let Some(m) = guessed {
                                    text = format!("{text}; the wall's type is a guess ({})", m.guess.as_deref().unwrap_or("no tag"));
                                }
                                put(&mut store, key::MUD_RING, Prop::new(round2(ring), src).with_unit("in").with_note(&text), tally);
                            }
                        }
                    }
                }
                // The panel it is fed from, as an element, and its breaker on the panel's schedule.
                circuit_links(d, &mut store, stamped.as_deref(), &gear, &equipment, &schedules, tally);
                // A circuited device of a room: the connection its room's equipment may be fed by.
                let text = |k: &str| store.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().to_string()).unwrap_or_default();
                let (room, circuit) = (text(key::ROOM), text(key::CIRCUIT));
                if !room.is_empty() && !circuit.is_empty() && room_devices.len() < MAX_DEVICES {
                    room_devices.push(RoomDevice {
                        level: lvl.unwrap_or("").to_string(),
                        room,
                        mark: text(key::TYPE_MARK),
                        receptacle_for: text("receptacle_for"),
                        circuit,
                        panel: text(key::PANEL),
                        at: c,
                    });
                }
                if store.get("location").is_none_or(|p| !p.has_value()) {
                    put(&mut store, "location", location_prop(c.x, c.y, (z0 + z1) / 2.0, upf), tally);
                }
            }
            Kind::Room => {
                let label = super::rooms3d::room_of(&e.common).unwrap_or_default();
                let number = e
                    .common
                    .xdata
                    .iter()
                    .position(|t| t.code == 1001 && t.value == super::rooms3d::ROOM_APP)
                    .and_then(|i| e.common.xdata.get(i + 2))
                    .map(|t| t.value.clone())
                    .unwrap_or_default();
                let Some(r) = room_level(&room_label(Some(&number), &label)) else { continue };
                if let Some(l) = &r.level {
                    put(&mut store, key::LEVEL, Prop::new(l.clone(), Source::computed()), tally);
                }
                if r.ceiling.is_finite() && r.ceiling > 0.0 {
                    put(&mut store, "ceiling_height", Prop::new(round2(r.ceiling / upf), source_said(&r.ceiling_source, "")).with_unit("ft"), tally);
                }
                for f in &r.finish_detail {
                    let key = match f.slot.to_ascii_lowercase().as_str() {
                        "floor" => "floor_finish",
                        "wall" | "walls" => "wall_finish",
                        "ceiling" => "ceiling_finish",
                        "base" => "base_finish",
                        _ => continue,
                    };
                    put(&mut store, key, Prop::new(f.code.clone(), source_said(&f.source, "finish schedule")), tally);
                }
            }
            Kind::Door => {
                let Some((b, z0, z1)) = ext else { continue };
                // The number printed at the opening (on the plan: the build moved stacked levels)
                // and its door schedule row (the printed number's, else the tag's), as assigned.
                // A door built at its door schedule tag where the plan draws no opening (Q6609)
                // is that tag's: its mark is its number, whatever else is printed near it.
                let at_tag = made(e, "mark").filter(|_| made(e, "found").is_some_and(|f| schedule_found(&f)));
                let assigned = door_tags.get(h);
                let printed = assigned.and_then(|a| a.printed.clone());
                let row = assigned.and_then(|a| a.row);
                if let Some((t, q)) = &printed {
                    put(
                        &mut store,
                        "number",
                        Prop::new(t.trim().to_string(), Source::print(&sheet_at(&sp, *q, lvl), Some([q.x, q.y])))
                            .with_note("the tag printed at the opening"),
                        tally,
                    );
                }
                let numbered = printed.is_some() || row.is_some();
                if let Some((r, q)) = row {
                    let src = || Source::from_doc(SourceKind::Schedule, "door schedule");
                    if printed.is_none() {
                        let note = if made(e, "found").as_deref() == Some(super::wallgen::SCHEDULE_SIZE_FOUND) {
                            "the door schedule's row no plan tags: the one drawn door no tag names of its width"
                        } else if at_tag.is_some() {
                            "the door schedule's tag: no opening is drawn, the door is built at its tag"
                        } else {
                            "the door schedule's tag at the opening"
                        };
                        put(
                            &mut store,
                            "number",
                            Prop::new(r.mark.trim().to_string(), Source::print(&sheet_at(&sp, q, lvl), Some([q.x, q.y]))).with_note(note),
                            tally,
                        );
                    }
                    for (key, v) in [("type", &r.kind_type), ("frame", &r.frame), ("fire_rating", &r.fire_rating), ("hardware_set", &r.hardware)] {
                        if let Some(v) = v.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                            put(&mut store, key, Prop::new(v.to_string(), src()), tally);
                        }
                    }
                }
                // Its width between its jambs (its box also holds its leaf standing open).
                let width = super::wallgen::opening_plan_width(e).map_or(b.width().max(b.height()), |(w, ..)| w) / upf * 12.0;
                if width.is_finite() && width > 0.0 {
                    put(&mut store, "width", Prop::new(round2(width), Source::computed()).with_unit("in"), tally);
                }
                if (z1 - z0).is_finite() && z1 > z0 {
                    put(&mut store, "height", Prop::new(round2((z1 - z0) / upf * 12.0), Source::computed()).with_unit("in"), tally);
                }
                let mut near: Vec<&RoomShape> = Vec::new();
                if let Some(f) = super::wallgen::door_faces(e) {
                    // A built door (Q6765): the rooms just past its wall's two faces, square to
                    // the wall at the opening; the one its leaf opens into is its to_room and the
                    // room it serves first. Never the rooms along the wall (its box holds the
                    // open leaf, as deep as it is wide).
                    let probes = super::wallgen::door_face_probes(&f, upf);
                    let (from, to) = super::wallgen::door_side_rooms(&probes, |p| room_at(&rooms, lvl, p));
                    if let Some(r) = from {
                        put(&mut store, "from_room", Prop::new(r.label.clone(), Source::computed()), tally);
                    }
                    if let Some(r) = to {
                        put(&mut store, "to_room", Prop::new(r.label.clone(), Source::computed()), tally);
                    }
                    for r in [to, from].into_iter().flatten() {
                        if !near.iter().any(|x| std::ptr::eq(*x, r)) {
                            near.push(r);
                        }
                    }
                } else {
                    for p in sides(&b, SIDE_FT * upf).into_iter().chain([b.center()]) {
                        if let Some(r) = room_at(&rooms, lvl, p)
                            && !near.iter().any(|x| std::ptr::eq(*x, r))
                        {
                            near.push(r);
                        }
                    }
                    if let Some(r) = near.first() {
                        put(&mut store, "from_room", Prop::new(r.label.clone(), Source::computed()), tally);
                    }
                    if let Some(r) = near.get(1) {
                        put(&mut store, "to_room", Prop::new(r.label.clone(), Source::computed()), tally);
                    }
                }
                // The schedule's size over the opening's measured one.
                if let Some((r, _)) = row {
                    let src = Source::from_doc(SourceKind::Schedule, "door schedule");
                    for (key, v) in [("width", r.width_in), ("height", r.height_in)] {
                        if let Some(v) = v.filter(|v| v.is_finite() && *v > 0.0) {
                            put(&mut store, key, Prop::new(round2(v), src.clone()).with_unit("in"), tally);
                        }
                    }
                }
                if at_tag.is_some() {
                    door_at_tag_props(&mut store, e, row.map(|(r, _)| r), upf, tally);
                }
                let served = served_room(&near, |label| room_level(label).map(|x| x.name.clone()));
                let number = store.get("number").map(Prop::text).filter(|t| !t.trim().is_empty());
                if doors.len() < MAX_ELEMENTS {
                    doors.push(DoorSeen { handle: *h, number, served, row: row.is_some(), numbered_here: numbered });
                }
            }
            Kind::Window => {
                let Some((b, _, _)) = ext else { continue };
                window_props(&mut store, e, &b, &sp, lvl, shift, upf, &rooms, tally);
            }
            Kind::Wall => {
                let Some((b, z0, z1)) = ext else { continue };
                let made_type = made(e, "type");
                let mut type_printed = false;
                if let Some(t) = made_type.clone() {
                    let marked = sp.walls.iter().any(|m| {
                        m.wall_type.eq_ignore_ascii_case(&t)
                            && m.status() == cadaddy_walk3d::MarkStatus::Drawing
                            && lvl.is_some_and(|l| l.eq_ignore_ascii_case(&m.level))
                            && dist_to(&b, Vec2::new((m.a[0] + m.b[0]) / 2.0, (m.a[1] + m.b[1]) / 2.0) + shift) <= upf
                    });
                    type_printed = marked;
                    let src = if marked {
                        Source::print(&sheet_at(&sp, b.center() - shift, lvl), None)
                    } else {
                        Source::from_doc(SourceKind::Rule, "the building spec's wall type for the wall's layer")
                    };
                    put(&mut store, "type", Prop::new(t.clone(), src), tally);
                    if let Some(wt) = sp.wall_types.iter().find(|w| w.name.eq_ignore_ascii_case(&t)) {
                        let src = Source::from_doc(SourceKind::Spec, &format!("wall type {}", wt.name));
                        put(&mut store, "thickness", Prop::new(round2(wt.thickness_in), src).with_unit("in"), tally);
                    }
                }
                // Its type's data from the legend (Q6594): a person's type for the wall outranks
                // the build's.
                let user_type = store
                    .get("type")
                    .filter(|p| p.source.kind == SourceKind::User && p.has_value())
                    .map(|p| p.text().trim().chars().take(250).collect::<String>());
                let said = user_type.is_some() || type_printed;
                let ty = user_type.or(made_type);
                let wt = ty.as_deref().and_then(|t| sp.wall_types.iter().find(|w| w.name.eq_ignore_ascii_case(t)));
                let rules = wall_rules.get_or_insert_with(|| super::tradeatoms::Rules::of(d, &sp));
                wall_type_data(&mut store, ty.as_deref(), wt, said, made(e, "head"), rules, tally);
                if (z1 - z0).is_finite() && z1 > z0 {
                    put(&mut store, "height", Prop::new(round2((z1 - z0) / upf), Source::computed()).with_unit("ft"), tally);
                }
                let [a, c] = sides(&b, SIDE_FT * upf);
                if let Some(r) = room_at(&rooms, lvl, a) {
                    put(&mut store, "room_a", Prop::new(r.label.clone(), Source::computed()), tally);
                }
                if let Some(r) = room_at(&rooms, lvl, c) {
                    put(&mut store, "room_b", Prop::new(r.label.clone(), Source::computed()), tally);
                }
            }
            // A piece of a run (Q6157) carries its own properties from the build.
            Kind::Duct | Kind::Pipe | Kind::Conduit | Kind::Fixture | Kind::Equipment
                if super::wallgen::made_as(e).as_deref() == Some("mep") && !super::mepatoms::is_atom(e) =>
            {
                let part = made(e, "part").unwrap_or_default();
                let id = made(e, key::MEPID).unwrap_or_default();
                let run = id.rsplit_once('/').and_then(|(base, _)| runs.get(base)).copied();
                let sheet = run
                    .map(|r| r.source_sheet.clone())
                    .filter(|x| !x.is_empty())
                    .unwrap_or_else(|| ext.map_or_else(String::new, |(b, _, _)| sheet_at(&sp, b.center() - shift, lvl)));
                if let Some(sy) = made(e, key::SYSTEM) {
                    put(&mut store, key::SYSTEM, Prop::new(sy, Source::print(&sheet, None)), tally);
                }
                if let Some(size) = made(e, "size") {
                    let src = run.map_or_else(|| Source::print(&sheet, None), |r| source_said(&r.size_source, &sheet));
                    put(&mut store, "size", Prop::new(size.clone(), src.clone()).with_unit("in"), tally);
                    put(&mut store, "shape", Prop::new(if size.contains('x') { "rectangular" } else { "round" }, src), tally);
                }
                if let Some((b, z0, _)) = ext {
                    if kind.is_any(&[Kind::Duct, Kind::Pipe, Kind::Conduit]) {
                        let src = run.map_or_else(|| Source::of(SourceKind::Default), |r| source_said(&r.height_source, &sheet));
                        put(
                            &mut store,
                            "elevation",
                            Prop::new(round2((z0 - level_z) / upf), src).with_unit("ft").with_note("bottom, above the level"),
                            tally,
                        );
                    }
                    if part.starts_with("terminal") {
                        let kind_word = part.trim_start_matches("terminal").trim_start_matches(':');
                        if !kind_word.is_empty() {
                            put(&mut store, "type", Prop::new(kind_word.to_string(), Source::print(&sheet, None)), tally);
                        }
                        let at_plan = b.center() - shift;
                        // What its plan tag says (Q6318): its type mark and airflow, else an
                        // airflow printed by it.
                        let mark = super::bimlook::made_prop(e, super::mep::TERMINAL_MARK).map(str::to_string).filter(|m| !m.is_empty());
                        if let Some(mk) = &mark {
                            let mut p = Prop::new(mk.clone(), Source::print(&sheet, None));
                            // A mark the set's air device schedule doesn't list may be another
                            // tag read beside the symbol: said so.
                            let listed =
                                sp.mep.air_device_schedule.is_empty() || sp.mep.air_device_schedule.iter().any(|t| t.tag.eq_ignore_ascii_case(mk));
                            if !listed {
                                p = p.with_note("not a mark of the air device schedule: check the tag (it may be another tag beside the symbol)");
                            }
                            put(&mut store, key::TYPE_MARK, p, tally);
                        }
                        let own_cfm = super::bimlook::made_prop(e, super::mep::TERMINAL_CFM)
                            .and_then(|c| c.parse::<f64>().ok())
                            .filter(|c| c.is_finite() && *c > 0.0);
                        if let Some(cfm) = own_cfm {
                            put(&mut store, "cfm", Prop::new(cfm, Source::print(&sheet, None)).with_unit("cfm"), tally);
                        } else if let Some((cfm, q)) =
                            grid.near(at_plan, CFM_TAG_FT * upf).into_iter().find_map(|(t, q, _)| cfm_in(t).map(|c| (c, q)))
                        {
                            put(&mut store, "cfm", Prop::new(cfm, Source::print(&sheet, Some([q.x, q.y]))).with_unit("cfm"), tally);
                        }
                        // Its type's row of the air device schedule.
                        if let Some(row) = mark.as_deref().and_then(|mk| sp.mep.air_device_schedule.iter().find(|t| t.tag.eq_ignore_ascii_case(mk))) {
                            let src = Source::from_doc(SourceKind::Schedule, &format!("air device schedule ({})", row.source));
                            let col = |want: &dyn Fn(&str) -> bool| {
                                row.properties.iter().find(|(k, v)| want(&k.to_ascii_uppercase()) && !v.trim().is_empty())
                            };
                            for (key, want) in [
                                ("manufacturer", &(|k: &str| k.contains("MANUF")) as &dyn Fn(&str) -> bool),
                                ("model", &|k: &str| k.contains("MODEL")),
                                ("description", &|k: &str| k.contains("TYPE") || k.contains("DESCRIPTION")),
                                (key::MOUNTING, &|k: &str| k.contains("MOUNT")),
                                ("face_size", &|k: &str| k.contains("SIZE")),
                            ] {
                                if let Some((_, v)) = col(want) {
                                    put(&mut store, key, Prop::new(v.trim().to_string(), src.clone()), tally);
                                }
                            }
                        }
                        // The unit that serves it ([`super::airserve`]).
                        if let Some(sv) = served.get(h) {
                            let src = match sv.made {
                                cadaddy_walk3d::Made::Inferred => Source::from_doc(SourceKind::Rule, super::airserve::ROOM_UNIT_RULE),
                                _ => Source::computed(),
                            };
                            put(&mut store, "served_by", Prop::new(sv.tag.clone(), src.clone()).with_note(&sv.basis), tally);
                            put(&mut store, "served_by_handle", Prop::new(sv.unit.hex(), src), tally);
                        }
                        if let Some(r) = room_at(&rooms, lvl, b.center()) {
                            put(&mut store, key::ROOM, Prop::new(r.label.clone(), Source::computed()), tally);
                        }
                    }
                    if part.starts_with("equipment") {
                        let tag = made(e, "tag").unwrap_or_default();
                        if !tag.is_empty() {
                            put(&mut store, key::TYPE_MARK, Prop::new(tag.clone(), Source::print(&sheet, None)), tally);
                        }
                        let rows: Vec<(String, String)> = super::bimlook::made_tags(e)
                            .into_iter()
                            .flatten()
                            .filter_map(|t| {
                                t.value.strip_prefix("prop:").and_then(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string()))
                            })
                            .filter(|(k, _)| !k.starts_with("SOURCE "))
                            .collect();
                        let sched = equipment
                            .get(&tag.to_ascii_uppercase())
                            .and_then(|q| q.sources.get("schedule").or_else(|| q.sources.values().next()).cloned())
                            .unwrap_or_else(|| "equipment schedule".into());
                        if let Some((v, unit)) = capacity_of(&rows) {
                            let mut p = Prop::new(v, Source::from_doc(SourceKind::Schedule, &sched));
                            if !unit.is_empty() {
                                p = p.with_unit(&unit);
                            }
                            put(&mut store, "capacity", p, tally);
                        }
                        // Its schedule row's model (Q6313: the equipment schedule names each
                        // unit's product, a roof heat pump's as a fan's).
                        if let Some((_, m)) = rows.iter().find(|(k, v)| k.trim().eq_ignore_ascii_case("MODEL") && !v.trim().is_empty()) {
                            put(&mut store, "model", Prop::new(m.trim().to_string(), Source::from_doc(SourceKind::Schedule, &sched)), tally);
                        }
                        // The circuit its own record names (Q6321: a site plan's sign on the
                        // circuits tagged by it, a damper's power box): its circuit, panel and
                        // feed as a device carries them, so a schedule or a find by circuit sees it.
                        let rec =
                            |k: &str| rows.iter().find(|(rk, v)| rk.trim().eq_ignore_ascii_case(k) && !v.trim().is_empty()).map(|(_, v)| v.trim());
                        // A whole schedule cell (Q6733): its circuit, panel and row.
                        let cell = rec("CIRCUIT")
                            .and_then(|c| super::circuitcell::read(c, rec("PANEL"), &cells))
                            .filter(super::circuitcell::Cell::says_more);
                        let from_record = match &cell {
                            Some(x) => Some(RecordCircuit { key: x.circuit(), panel: x.panel.clone(), each: Vec::new() }),
                            None => rec("CIRCUIT").and_then(|c| record_circuit(c, rec("PANEL"))),
                        };
                        if let Some(rc) = from_record {
                            let said = super::bimlook::made_prop(e, "SOURCE circuit").filter(|v| !v.trim().is_empty());
                            let src = match (rec("CIRCUIT_BASIS"), said) {
                                (Some(b), _) => Source::from_doc(SourceKind::Rule, b),
                                (None, Some(s)) => source_said(s, s),
                                (None, None) => Source::print(&sheet, None),
                            };
                            if let Some(x) = &cell {
                                put_cell_parts(&mut store, x, src.clone());
                            }
                            put_record_circuit(&mut store, &rc, src, &known_panels, tally);
                        }
                        // A panel's schedule header (Q6591): its bus, main, volts and phase,
                        // enclosure, AIC and mounting, and the schedule itself; a typical
                        // schedule's on each panel of its type.
                        let panel_prop =
                            rows.iter().find(|(k, v)| k.trim().eq_ignore_ascii_case("PANEL") && !v.trim().is_empty()).map(|(_, v)| v.as_str());
                        if let Some((ps, typical)) = super::panelheader::schedule_of(&tag, &part, panel_prop, &schedules) {
                            for (key, p) in super::panelheader::props_of(ps, typical) {
                                put(&mut store, &key, p, tally);
                            }
                        } else if let Some(own) = equipment.get(&tag.to_ascii_uppercase()).filter(|q| !q.circuits.is_empty()) {
                            // A panel whose circuits its own record holds: that is its schedule.
                            let ps = cadaddy_walk3d::PanelSchedule {
                                panel: own.tag.clone(),
                                source: own.circuits.iter().map(|c| c.source.clone()).find(|s| !s.is_empty()).unwrap_or_default(),
                                ..Default::default()
                            };
                            for (key, p) in super::panelheader::props_of(&ps, false) {
                                put(&mut store, &key, p, tally);
                            }
                        }
                        // Its gear submittal's catalog parts: its product. Its record's (the gear
                        // is read after the model is built: an element made before keeps its
                        // build's tags), else its own.
                        let record = equipment.get(&tag.to_ascii_uppercase());
                        let catalog = record
                            .and_then(|q| q.properties.get(super::gearbuild::CATALOG_PROP))
                            .or_else(|| rows.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(super::gearbuild::CATALOG_PROP)).map(|(_, v)| v))
                            .filter(|c| !c.trim().is_empty());
                        if let Some(c) = catalog {
                            let doc = record
                                .and_then(|q| q.sources.get(super::gearbuild::CATALOG_SOURCE).cloned())
                                .unwrap_or_else(|| "gear submittal".into());
                            put(&mut store, "catalog_number", Prop::new(c.trim().to_string(), Source::from_doc(SourceKind::Submittal, &doc)), tally);
                        }
                        // Its room: the one it stands in; set in or through a wall (a through-wall
                        // unit, its middle in the wall), the room on its service face (Q6586).
                        store.remove(ROOM_REVIEW);
                        // (A through-wall unit's sleeve or grille, Q6546, inside its wall: the room past the
                        // face its build set it toward.)
                        let toward = super::bimlook::made_prop(e, "HOST_FACE").and_then(|t| {
                            let (a, c) = t.split_once(',')?;
                            let v = Vec2::new(a.trim().parse().ok()?, c.trim().parse().ok()?);
                            (v.is_finite() && v.len() > 1e-9).then_some(v)
                        });
                        let room = room_at(&rooms, lvl, b.center())
                            .map(|r| (r, None))
                            .or_else(|| room_through_wall(&rooms, lvl, &walls, &b).map(|r| (r, Some(SERVICE_FACE_NOTE))))
                            .or_else(|| {
                                let o = toward?;
                                [1.0, 2.0]
                                    .into_iter()
                                    .find_map(|k| room_at(&rooms, lvl, b.center() + o * (k * upf)))
                                    .map(|r| (r, Some(SERVICE_FACE_NOTE)))
                            });
                        match room {
                            Some((r, note)) => {
                                let mut p = Prop::new(r.label.clone(), Source::computed());
                                if let Some(n) = note {
                                    p = p.with_note(n);
                                    rooms_by_face += 1;
                                }
                                put(&mut store, key::ROOM, p, tally);
                                // Fed per room below, unless its own record names its circuit.
                                let own = super::bimlook::made_prop(e, "CIRCUIT").is_some_and(|c| !c.trim().is_empty());
                                let kind_word = part.strip_prefix("equipment:").unwrap_or("").trim().to_string();
                                if !own && store.get(key::CIRCUIT).is_none_or(|p| !p.has_value()) && unit_feeds.len() < MAX_DEVICES {
                                    unit_feeds.push(UnitFeed {
                                        handle: *h,
                                        level: lvl.unwrap_or("").to_string(),
                                        room: r.label.clone(),
                                        kind: kind_word,
                                        tag: tag.clone(),
                                        at: b.center(),
                                    });
                                }
                            }
                            None => {
                                // In no room: a warning with its reason, never silently.
                                let in_wall = walls.iter().any(|(_, l, w)| {
                                    l.as_deref().zip(lvl).is_none_or(|(a, c)| a.eq_ignore_ascii_case(c)) && !w.intersection(&b).is_empty()
                                });
                                let why = if in_wall { NO_ROOM_WALL_UNIT } else { NO_ROOM_OUTSIDE };
                                *eq_no_room.entry(lvl.unwrap_or("").to_string()).or_default() += 1;
                                *eq_no_room_why.entry(why).or_default() += 1;
                                if eq_no_room_listed.len() < MAX_LISTED {
                                    let at = b.center() - shift;
                                    eq_no_room_listed.push(json!({
                                        "handle": h.hex(), "tag": tag, key::LEVEL: lvl.unwrap_or(""),
                                        "at_ft": [round2(at.x / upf), round2(at.y / upf)], "why": why,
                                    }));
                                }
                                if in_wall {
                                    store.set(ROOM_REVIEW, Prop::new(format!("review: in no room: {why}"), Source::computed()));
                                }
                            }
                        }
                    }
                }
            }
            // A piece a run is cut into (a stick, fitting, box, strap, wire: Q6592): its
            // elevation from its own body, as the cut wrote it, and current after an edit moved it.
            Kind::Duct | Kind::Pipe | Kind::Conduit if super::mepatoms::is_atom(e) => {
                if let Some((_, z0, z1)) = ext {
                    let vertical = store.get("vertical").is_some_and(|p| p.text() == "true");
                    for (key, p) in super::mepatoms::build::elevation_props(z0, z1, level_z, upf, vertical, &Source::computed()) {
                        put(&mut store, key, p, tally);
                    }
                }
            }
            _ => {}
        }
        // A luminaire: its schedule row by its type mark (Q6590).
        if super::elemprops::reported_kind(e, kind.clone()).is_any(&[Kind::Luminaire, Kind::WallLuminaire, Kind::LightFixture]) {
            lum.fill(&mut store, &sp.mep.fixture_schedule, &no_spec, &doc_order, e.handle, tally);
        }
        if store != before {
            changes.push((*h, store));
        }
    }
    // Doors no tag numbers take the number of the room they serve (field practice: a door is
    // numbered by its room, lettered when the room has several), marked as a rule's.
    let numbers = door_numbers(&doors);
    let door_tally = filled.entry("door".to_string()).or_default();
    let mut at: HashMap<Handle, usize> = changes.iter().enumerate().map(|(i, (h, _))| (*h, i)).collect();
    for (h, number, basis) in &numbers {
        let i = match at.get(h) {
            Some(i) => *i,
            None => {
                let Some(e) = d.model.get(*h) else { continue };
                changes.push((*h, props::read(&e.common.xdata)));
                at.insert(*h, changes.len() - 1);
                changes.len() - 1
            }
        };
        if let Some((_, store)) = changes.get_mut(i) {
            put(store, "number", Prop::new(number.clone(), Source::from_doc(SourceKind::Rule, "door numbering")).with_note(basis), door_tally);
        }
    }
    let fed_by_room = feed_room_units(d, &unit_feeds, &room_devices, &schedules, &gear, &equipment, &mut changes, &mut at, &mut filled);
    // Where a luminaire's documents disagree: a review item (an RFI of kind `conflict`) per type
    // and field, as the guided job's lighting stage makes (after the room units' feeds: they
    // read the spec's schedules).
    let lum_rfis = if stored { lum.review_items(&mut sp) } else { 0 };
    let doors_json = json!({
        "count": doors.len(),
        "numbered_by_tag": doors.iter().filter(|x| x.numbered_here).count(),
        "numbered_by_room": numbers.len(),
        "with_schedule_row": doors.iter().filter(|x| x.row).count(),
        "schedule_rows": door_rows,
    });
    // The spec's read devices with no room take their element's (the takeoff counts by room).
    let mut tags_roomed = 0usize;
    if stored && !tag_rooms.is_empty() {
        let at: HashMap<&str, &str> = tag_rooms.iter().map(|(id, r)| (id.as_str(), r.as_str())).collect();
        for t in sp.tags.iter_mut().take(MAX_ELEMENTS * 4) {
            let Some(r) = at.get(t.id.as_str()) else { continue };
            if t.fields.get(key::ROOM).is_none_or(|f| f.value.trim().is_empty()) {
                t.set(key::ROOM, (*r).to_string(), "computed");
                tags_roomed += 1;
            }
        }
    }
    let d = s.doc_mut()?;
    if tags_roomed > 0 || lum_rfis > 0 {
        d.building_spec = Some(sp.to_json()).into();
    }
    let mut changed = 0usize;
    for (h, store) in changes {
        if d.modify_entity(h, |e| e.common.xdata = props::write(&e.common.xdata, &store).into()).is_ok() {
            changed += 1;
        }
    }
    // The pieces follow (Q6157): a wall box's ring by its wall, and the count index (a device's
    // room, a ring's size).
    if changed > 0 && d.embedded.contains_key(super::mepatoms::INDEX_FILE) {
        // A luminaire's box follows how its row now says it mounts.
        if lum.changed > 0 {
            let _ = super::mepatoms::build::sync_luminaire_boxes(d);
        }
        super::mepatoms::build::sync_rings(d);
        super::mepatoms::reindex(d);
    }
    filled.retain(|_, m| !m.is_empty());
    if changed > 0 {
        s.touch();
    }
    Ok(json!({
        "filled": filled,
        "elements": changed,
        "spec": stored,
        "wall_boxes_untyped": untyped_boxes,
        "devices_in_no_room": no_room,
        "devices_in_no_room_why": no_room_why,
        "devices_in_no_room_listed": no_room_listed,
        "device_tags_roomed": tags_roomed,
        "doors": doors_json,
        "equipment_in_no_room": eq_no_room,
        "equipment_in_no_room_why": eq_no_room_why,
        "equipment_in_no_room_listed": eq_no_room_listed,
        "equipment_rooms_by_service_face": rooms_by_face,
        "equipment_fed_by_room": fed_by_room,
        "luminaires": lum.to_json(lum_rfis, sp.mep.fixture_schedule.len()),
    }))
}

/// Each room unit's feed (Q6586), `units` the room equipment with no circuit of its own: its
/// connection in its room (a device its type mark or keynote makes the unit's, else a device of
/// the room on a circuit its panel's schedule gives the unit's load), else its room's panel's
/// schedule row for its kind (the panel the room's devices are on, else the one typical panel
/// schedule with such a row). It takes that circuit, the panel and the feed, and the panel
/// element and breaker as a device does ([`circuit_links`]). How many were fed.
#[allow(clippy::too_many_arguments)]
fn feed_room_units(
    d: &Drawing,
    units: &[UnitFeed],
    devices: &[RoomDevice],
    schedules: &HashMap<String, &cadaddy_walk3d::PanelSchedule>,
    gear: &HashMap<String, Handle>,
    equipment: &HashMap<String, &cadaddy_walk3d::MepEquipment>,
    changes: &mut Vec<(Handle, Props)>,
    at: &mut HashMap<Handle, usize>,
    filled: &mut BTreeMap<String, BTreeMap<String, usize>>,
) -> usize {
    let tally = filled.entry("equipment".to_string()).or_default();
    // A device's schedule row (its panel's, by its circuit's first number).
    let row_of = |x: &RoomDevice| -> Option<&cadaddy_walk3d::PanelCircuit> {
        let panel = if x.panel.is_empty() { panel_of(&x.circuit).unwrap_or_default() } else { x.panel.clone() };
        let number = x.circuit.rsplit_once(['-', '/', '.']).map(|(_, n)| n.split(',').next().unwrap_or(n).trim().to_string())?;
        schedules
            .get(&panel.trim().to_ascii_uppercase())?
            .circuits
            .iter()
            .find(|c| c.number.trim().split([',', ' ', '/']).next().is_some_and(|f| f.trim() == number))
    };
    let mut fed = 0usize;
    for u in units {
        let (tags, loads) = unit_words(&u.kind, &u.tag);
        if tags.is_empty() && loads.is_empty() {
            continue;
        }
        let names = |t: &str| {
            let up = t.to_ascii_uppercase();
            tags.iter().chain(&loads).any(|w| has_word(&up, w))
        };
        let mates: Vec<&RoomDevice> =
            devices.iter().filter(|x| x.level.eq_ignore_ascii_case(&u.level) && x.room.eq_ignore_ascii_case(&u.room)).collect();
        // Its connection: the nearest device of its room that is the unit's.
        let connection = mates
            .iter()
            .filter(|x| mark_names(&x.mark, &tags) || names(&x.receptacle_for) || row_of(x).is_some_and(|c| names(&c.description)))
            .min_by(|a, b| a.at.dist(u.at).total_cmp(&b.at.dist(u.at)));
        let (circuit, panel, src) = match connection {
            Some(x) => {
                let what = if x.mark.is_empty() { "device".to_string() } else { format!("{} device", x.mark) };
                let note = format!("its connection's circuit: the {what} of room {} on circuit {} is the unit's connection", u.room, x.circuit);
                let panel = if x.panel.is_empty() { panel_of(&x.circuit).unwrap_or_default() } else { x.panel.clone() };
                (x.circuit.clone(), panel, (Source::computed(), note))
            }
            None => {
                // The room's panel: the one its devices are on; else the one typical schedule
                // that names the unit's load.
                let mut votes: BTreeMap<String, usize> = BTreeMap::new();
                for x in &mates {
                    let p = if x.panel.is_empty() { panel_of(&x.circuit).unwrap_or_default() } else { x.panel.clone() };
                    if !p.trim().is_empty() {
                        *votes.entry(p.trim().to_ascii_uppercase()).or_default() += 1;
                    }
                }
                let by_votes = votes.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).and_then(|(p, _)| {
                    let ps = schedules.get(&p)?;
                    load_row(ps, &loads).map(|r| (*ps, r))
                });
                let typical = || {
                    let mut it = schedules.values().filter(|ps| ps.typical_of.is_some()).filter_map(|ps| load_row(ps, &loads).map(|r| (*ps, r)));
                    let first = it.next()?;
                    it.next().is_none().then_some(first)
                };
                let Some((ps, (label, number, description))) = by_votes.or_else(typical) else { continue };
                let doc = format!("{} panel {} circuit {number}: {description}", ps.source.trim(), ps.panel.trim());
                let note =
                    format!("its room {}'s panel's load for its kind (trade practice: a room's unit is on the room panel's circuit for it)", u.room);
                (label, ps.panel.trim().to_string(), (Source::from_doc(SourceKind::Schedule, &doc), note))
            }
        };
        if circuit.trim().is_empty() {
            continue;
        }
        let i = match at.get(&u.handle) {
            Some(i) => *i,
            None => {
                let Some(e) = d.model.get(u.handle) else { continue };
                changes.push((u.handle, props::read(&e.common.xdata)));
                at.insert(u.handle, changes.len() - 1);
                changes.len() - 1
            }
        };
        let Some((_, store)) = changes.get_mut(i) else { continue };
        let (source, note) = src;
        put(store, key::CIRCUIT, Prop::new(circuit.clone(), source.clone()).with_note(&note), tally);
        if !panel.trim().is_empty() {
            put(store, key::PANEL, Prop::new(panel.clone(), source.clone()).with_note(&note), tally);
            put(store, key::FED_FROM, Prop::new(format!("panel {panel}, circuit {circuit}"), source).with_note(&note), tally);
        }
        circuit_links(d, store, None, gear, equipment, schedules, tally);
        fed += 1;
    }
    fed
}

/// The luminaires a fill gives their fixture schedule rows (Q6590).
#[derive(Default)]
struct LuminaireRows {
    /// Luminaires seen, given their row, changed, and with no type mark.
    seen: usize,
    with_row: usize,
    changed: usize,
    unmarked: usize,
    /// Type marks no schedule row lists, with their luminaires.
    no_row: BTreeMap<String, usize>,
    /// The fields each type's documents disagree on, and its luminaires (handles).
    conflicts: BTreeMap<String, (Vec<super::lighting::FieldConflict>, Vec<String>)>,
}

impl LuminaireRows {
    fn fill(
        &mut self,
        store: &mut Props,
        schedule: &[cadaddy_walk3d::FixtureType],
        spec: &super::lighting::Sayings,
        rule: &str,
        h: Handle,
        tally: &mut BTreeMap<String, usize>,
    ) {
        self.seen += 1;
        let text = |k: &str| store.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().to_string()).unwrap_or_default();
        let mark = super::lightsched::type_of(&{
            let m = text(key::TYPE_MARK);
            if m.is_empty() { text("type") } else { m }
        });
        if mark.is_empty() {
            self.unmarked += 1;
            return;
        }
        let Some(row) = schedule.iter().find(|r| r.tag.trim().eq_ignore_ascii_case(&mark)) else {
            if !schedule.is_empty() {
                *self.no_row.entry(mark).or_default() += 1;
            }
            return;
        };
        self.with_row += 1;
        let before = store.clone();
        let submittal = store.get("submittal").map(Prop::text).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "the submittals".into());
        let fcs = super::lighting::apply_row(store, row, spec, &submittal, rule);
        let mut any = false;
        for (k, p) in store.iter() {
            if before.get(k) != Some(p) {
                *tally.entry(k.to_string()).or_insert(0) += 1;
                any = true;
            }
        }
        if any {
            self.changed += 1;
        }
        if !fcs.is_empty() {
            let entry = self.conflicts.entry(mark).or_insert_with(|| (fcs, Vec::new()));
            if entry.1.len() < cadaddy_walk3d::rfi::MAX_RFI_ELEMENTS {
                entry.1.push(h.hex());
            }
        }
    }

    /// Each type's field conflicts as review items in the spec, once each; how many were added.
    fn review_items(&self, sp: &mut BuildingSpec) -> usize {
        let mut added = 0usize;
        for (ty, (fcs, hs)) in &self.conflicts {
            // An approved substitution is recorded on the element (its design value kept beside
            // it), never asked (Q6653).
            for c in super::lighting::field_conflicts(ty, fcs, hs).into_iter().filter(|c| !c.record) {
                if sp.rfis.len() >= cadaddy_walk3d::rfi::MAX_RFIS {
                    return added;
                }
                let r = c.to_rfi("lighting");
                if !sp.rfis.iter().any(|x| x.id == r.id) {
                    sp.rfis.push(r);
                    added += 1;
                }
            }
        }
        added
    }

    fn to_json(&self, rfis: usize, schedule_rows: usize) -> Value {
        json!({
            "schedule_rows": schedule_rows,
            "count": self.seen,
            "with_schedule_row": self.with_row,
            "changed": self.changed,
            "no_type_mark": self.unmarked,
            "marks_without_schedule_row": self.no_row,
            "conflicts": self.conflicts.iter().map(|(ty, (fcs, _))| (ty.clone(), fcs.iter().map(|f| f.field).collect::<Vec<_>>())).collect::<BTreeMap<_, _>>(),
            "review_items_added": rfis,
        })
    }
}

/// The number printed at each door and its door schedule row (with where its tag is), found
/// once for all doors: each printed number and each schedule tag names one door, the nearest
/// (Q6454). A tag of another level names none of this level's doors.
struct DoorTags<'a> {
    by_door: HashMap<Handle, DoorTag<'a>>,
}

#[derive(Default)]
struct DoorTag<'a> {
    printed: Option<(String, Vec2)>,
    row: Option<(&'a cadaddy_walk3d::ScheduleRow, Vec2)>,
}

impl<'a> DoorTags<'a> {
    /// The doors of `work` (by their plan middles: the build moved stacked levels), the plan's
    /// texts (`grid`) and the door schedule (`schedule`; `upf` units per foot).
    fn assign(d: &Drawing, work: &[(Handle, Kind)], grid: &TextGrid, schedule: &'a cadaddy_walk3d::Schedule, upf: f64) -> Self {
        // The door rows by mark (the first of a mark), so a tag's row is one look-up.
        let mut rows: HashMap<String, &'a cadaddy_walk3d::ScheduleRow> = HashMap::new();
        for r in schedule.rows.iter().filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Door) {
            rows.entry(r.mark.trim().to_ascii_uppercase()).or_insert(r);
        }
        let row_of = |m: &str| rows.get(&m.trim().to_ascii_uppercase()).copied();
        // A set with a door schedule numbers its doors as the schedule marks them (Q6903): a
        // figure printed by a door that no row lists and that is not written as the rows' marks
        // are, nor as their leading part (`1` by doors `201`–`208`: a dimension's or a keynote's)
        // is no door's number.
        let patterns = mark_patterns(rows.keys().map(String::as_str));
        let numbers_a_door = |t: &str| rows.is_empty() || row_of(t).is_some() || patterns.contains(&mark_pattern(t));
        // A door built at its door schedule tag (Q6609) carries that tag's mark: its number,
        // whatever else is printed near it.
        let doors: Vec<(Handle, Vec2, Option<String>, Option<String>)> = work
            .iter()
            .filter(|(_, k)| *k == Kind::Door)
            .filter_map(|(h, _)| {
                let e = d.model.get(*h)?;
                let (b, _, _) = extent(d, e)?;
                let at = b.center() - super::bspec::stacked_by(e);
                let at_tag = made(e, "mark").filter(|_| made(e, "found").is_some_and(|f| schedule_found(&f)));
                at.is_finite().then(|| (*h, at, super::bspec::made_level(e), at_tag))
            })
            .collect();
        // The printed numbers: each to its nearest door within reach (not a door built at its tag).
        let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
        for (i, (_, at, _, at_tag)) in doors.iter().enumerate() {
            if at_tag.is_some() {
                continue;
            }
            for (j, dd) in grid.near_ids(*at, DOOR_TAG_FT * upf) {
                if grid.texts.get(j).is_some_and(|(t, _, _)| door_number(t) && !super::guided::is_circuit_tag(t) && numbers_a_door(t)) {
                    pairs.push((i, j, dd));
                }
            }
        }
        let mut by_door: HashMap<Handle, DoorTag<'a>> = HashMap::new();
        for (i, j) in nearest_pairs(pairs) {
            if let (Some((h, _, _, _)), Some((t, q, _))) = (doors.get(i), grid.texts.get(j)) {
                by_door.entry(*h).or_default().printed = Some((t.clone(), *q));
            }
        }
        // The schedule's tags with a door row, in cells of the tag reach.
        let reach = SCHEDULE_TAG_FT * upf;
        let tags: Vec<(&cadaddy_walk3d::OpeningTag, &'a cadaddy_walk3d::ScheduleRow, Vec2)> =
            schedule.tags.iter().filter_map(|t| Some((t, row_of(&t.mark)?, Vec2::new(t.at[0], t.at[1])))).filter(|(_, _, p)| p.is_finite()).collect();
        let cell = |p: Vec2| ((p.x / reach).floor() as i64, (p.y / reach).floor() as i64);
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (k, (_, _, p)) in tags.iter().enumerate() {
            cells.entry(cell(*p)).or_default().push(k);
        }
        let near_tags = |at: Vec2| {
            let (cx, cy) = cell(at);
            (cx - 1..=cx + 1)
                .flat_map(move |x| (cy - 1..=cy + 1).map(move |y| (x, y)))
                .flat_map(|c| cells.get(&c).into_iter().flatten().copied())
                .filter_map(|k| Some((k, tags.get(k)?)))
                .map(move |(k, (t, r, p))| (k, *t, *r, p.dist(at)))
                .filter(|(_, _, _, dd)| dd.is_finite() && *dd <= reach)
                .collect::<Vec<_>>()
        };
        let same_level =
            |t: &cadaddy_walk3d::OpeningTag, l: Option<&str>| t.level.as_deref().zip(l).is_none_or(|(a, b)| a.trim().eq_ignore_ascii_case(b.trim()));
        // A printed number with a door row is that row (a door built at its tag: its mark's); it
        // takes its own tag (the nearest of its mark), so no other door takes the tag again.
        let mut used: BTreeSet<usize> = BTreeSet::new();
        let mut open: Vec<usize> = Vec::new();
        for (i, (h, at, level, at_tag)) in doors.iter().enumerate() {
            let by_number = match at_tag {
                Some(m) => row_of(m).map(|r| (r, *at)),
                None => by_door.get(h).and_then(|x| x.printed.as_ref()).and_then(|(t, q)| Some((row_of(t)?, *q))),
            };
            let Some((r, q)) = by_number else {
                open.push(i);
                continue;
            };
            let own = near_tags(*at)
                .into_iter()
                .filter(|(k, tag, _, _)| {
                    !used.contains(k) && same_level(tag, level.as_deref()) && tag.mark.trim().eq_ignore_ascii_case(r.mark.trim())
                })
                .min_by(|a, b| a.3.total_cmp(&b.3));
            if let Some((k, _, _, _)) = own {
                used.insert(k);
            }
            by_door.entry(*h).or_default().row = Some((r, q));
        }
        // The other doors: each tag left to its nearest one of them on its level.
        let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
        for i in open {
            let Some((_, at, level, _)) = doors.get(i) else { continue };
            for (k, tag, _, dd) in near_tags(*at) {
                if !used.contains(&k) && same_level(tag, level.as_deref()) {
                    pairs.push((i, k, dd));
                }
            }
        }
        for (i, k) in nearest_pairs(pairs) {
            if let (Some((h, _, _, _)), Some((_, r, p))) = (doors.get(i), tags.get(k)) {
                by_door.entry(*h).or_default().row = Some((*r, *p));
            }
        }
        DoorTags { by_door }
    }

    fn get(&self, h: &Handle) -> Option<&DoorTag<'a>> {
        self.by_door.get(h)
    }
}

/// How the schedule's marks are written (Q6903): each mark's [`mark_pattern`] and its leading
/// part's (`12` of `12-1`: a tag printing its number over its leaf's).
fn mark_patterns<'m>(marks: impl Iterator<Item = &'m str>) -> BTreeSet<String> {
    marks.flat_map(|m| [mark_pattern(m), mark_pattern(m.split(['-', '.']).next().unwrap_or(m))]).collect()
}

/// How a mark is written (Q6903): each digit `9`, each letter `A`, the rest as printed (`101`
/// and `204` alike, `D1` and `D12` not).
fn mark_pattern(m: &str) -> String {
    m.trim()
        .chars()
        .take(16)
        .map(|c| {
            if c.is_ascii_digit() {
                '9'
            } else if c.is_ascii_alphabetic() {
                'A'
            } else {
                c
            }
        })
        .collect()
}

/// One-to-one by distance: of the pairs `(a, b, distance)`, the nearest first, each `a` and each
/// `b` in one pair at most (ties by `a`, then `b`).
fn nearest_pairs(mut pairs: Vec<(usize, usize, f64)>) -> Vec<(usize, usize)> {
    pairs.retain(|p| p.2.is_finite());
    pairs.sort_by(|x, y| x.2.total_cmp(&y.2).then(x.0.cmp(&y.0)).then(x.1.cmp(&y.1)));
    let (mut a_used, mut b_used) = (BTreeSet::new(), BTreeSet::new());
    let mut out = Vec::new();
    for (a, b, _) in pairs {
        if !a_used.contains(&a) && !b_used.contains(&b) {
            a_used.insert(a);
            b_used.insert(b);
            out.push((a, b));
        }
    }
    out
}

/// A built door as the fill saw it.
struct DoorSeen {
    handle: Handle,
    /// Its number (printed, the schedule's, or a person's).
    number: Option<String>,
    /// The room it serves (see [`served_room`]).
    served: Option<String>,
    /// A door schedule row was found for it.
    row: bool,
    /// A tag at the opening numbers it.
    numbered_here: bool,
}

/// The room a door serves, of the rooms beside it (`near`, labels): a numbered room, not the
/// circulation (a corridor, stair or lobby by its name, `name_of`); of two numbered rooms the
/// first beside it.
fn served_room(near: &[&RoomShape], name_of: impl Fn(&str) -> Option<String>) -> Option<String> {
    near.iter()
        .map(|r| r.label.trim())
        .filter(|l| l.chars().any(|c| c.is_ascii_digit()) && door_number(l))
        .find(|l| name_of(l).is_none_or(|n| super::wallgen::circulation_label(&n).is_none()))
        .map(str::to_string)
}

/// Numbers for the doors nothing numbers (`doors` with no number): each takes its room's number
/// when it is that room's only door and the number is free, else the number and a letter (A, B,
/// … in the order the doors were built), skipping numbers taken. Each with its basis.
fn door_numbers(doors: &[DoorSeen]) -> Vec<(Handle, String, String)> {
    let mut taken: BTreeSet<String> = doors.iter().filter_map(|x| x.number.as_ref()).map(|n| n.trim().to_ascii_uppercase()).collect();
    let mut by_room: BTreeMap<&str, Vec<Handle>> = BTreeMap::new();
    for x in doors.iter().filter(|x| x.number.is_none()) {
        if let Some(r) = x.served.as_deref() {
            by_room.entry(r).or_default().push(x.handle);
        }
    }
    let mut out = Vec::new();
    for (room, hs) in by_room {
        let one = hs.len() == 1 && !taken.contains(&room.to_ascii_uppercase());
        let mut letters =
            ('A'..='Z').map(|c| format!("{room}{c}")).filter(|n| !taken.contains(&n.to_ascii_uppercase())).collect::<Vec<_>>().into_iter();
        for h in hs {
            let (number, basis) = if one {
                (room.to_string(), format!("no door number is printed here: the only door of room {room} takes its number"))
            } else {
                let Some(n) = letters.next() else { break };
                (n, format!("no door number is printed here: one of room {room}'s doors, lettered in turn (another numbering would do as well)"))
            };
            taken.insert(number.to_ascii_uppercase());
            out.push((h, number, basis));
        }
    }
    out
}

/// Gear standing within this of its floor stands on it (a switchboard), inches: no wall height.
const FLOOR_GEAR_IN: f64 = 6.0;

/// Each scheduled panel on a wall (its box clear of the floor), and each of a typical panel's
/// (`G-101` of the schedule's `G`), takes its height from a note's
/// height to its top: its centre is that less half its box, from the note, unless a person or a
/// print gave it one. How many.
pub(crate) fn panel_heights(s: &mut Session, top_in: f64, doc: &str) -> Result<usize> {
    let (sp, _) = super::bspec::current(s, FILL)?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let scheduled: BTreeSet<String> = sp
        .mep
        .equipment
        .iter()
        .filter(|e| !e.circuits.is_empty())
        .map(|e| e.tag.trim().to_ascii_uppercase())
        .chain(sp.mep.panel_schedules.iter().map(|p| p.panel.trim().to_ascii_uppercase()))
        .collect();
    let d = s.doc()?;
    let mut changes: Vec<(Handle, Props)> = Vec::new();
    // The whole model, as `fill` looks at it (a print set's imported sheets come first).
    for e in d.model.iter().take(MAX_ELEMENTS * 4) {
        if super::elemprops::element_kind(e) != Some(Kind::Equipment) {
            continue;
        }
        let Some(tag) = made(e, "tag").map(|t| t.trim().to_ascii_uppercase()) else { continue };
        // A scheduled panel, or one of a typical panel's (`G-101` of the guest rooms' `G`).
        let typical = tag.rsplit_once('-').is_some_and(|(base, _)| scheduled.contains(base.trim()));
        if !scheduled.contains(&tag) && !typical {
            continue;
        }
        let Some((_, z0, z1)) = extent(d, e) else { continue };
        let floor = super::bspec::made_level(e).and_then(|l| sp.level(&l).map(|l| l.elevation_ft * upf)).unwrap_or(0.0);
        let (lo, hi) = ((z0 - floor) / upf * 12.0, (z1 - floor) / upf * 12.0);
        if !lo.is_finite() || !hi.is_finite() || hi <= lo || lo <= FLOOR_GEAR_IN {
            continue;
        }
        let mut store = props::read(&e.common.xdata);
        if store.get(key::MOUNT_HEIGHT).is_some_and(|p| !matches!(p.source.kind, SourceKind::Default | SourceKind::Rule)) {
            continue;
        }
        // A height a rule corrected for the field (an accessible room's reach, Q6555) stays: the
        // note's is its design value already.
        if store.get(&format!("{}mount_height", super::provenance::DESIGN_PREFIX)).is_some_and(Prop::has_value) {
            continue;
        }
        let centre = round2(top_in - (hi - lo) / 2.0);
        store.set(
            key::MOUNT_HEIGHT,
            Prop::new(centre, Source::from_doc(SourceKind::Note, doc)).with_unit("in").with_note("the note's height to its top, less half its box"),
        );
        changes.push((e.handle, store));
    }
    let n = changes.len();
    let d = s.doc_mut()?;
    for (h, store) in changes {
        d.modify_entity(h, |e| e.common.xdata = props::write(&e.common.xdata, &store).into()).ok();
    }
    if n > 0 {
        s.touch();
    }
    Ok(n)
}

/// The sheet a plan point lies on (the set's sheet rectangles), else the level's name.
fn sheet_at(sp: &BuildingSpec, p: Vec2, level: Option<&str>) -> String {
    sp.sheets
        .iter()
        .find(|x| x.rect.is_some_and(|[x0, y0, x1, y1]| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1)))
        .map(|x| x.number.clone())
        .or_else(|| level.map(str::to_string))
        .unwrap_or_default()
}

fn run_fill(s: &mut Session, p: &Value) -> Result<Value> {
    // A device whose wall is gone (merged into another) goes in the wall there now first.
    let reseated = match super::bspec::current(s, FILL) {
        Ok((sp, _)) => rehost_devices(s.doc_mut()?, &sp),
        Err(_) => 0,
    };
    // Their boxes and the raceways' drops go with them.
    let rerouted = super::conduitroute::follow_reseated(s, reseated);
    let built_only = super::str_param(p, "rooms").is_some_and(|r| r.eq_ignore_ascii_case("built"));
    let mut r = fill(s, built_only)?;
    r["reseated"] = json!(reseated);
    match rerouted {
        Some(Ok(v)) => r["rerouted"] = v,
        Some(Err(e)) => r["reroute_error"] = json!(e.to_string()),
        None => {}
    }
    // A general note's panelboard height (`PANELBOARDS 6'-6" AFF TO TOP`): each wall panel's.
    if let Some(top) = p.get("panel_top_in").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0 && *v < 240.0) {
        let doc = super::str_param(p, "panel_top_doc").unwrap_or("general note");
        r["panels_heighted"] = json!(panel_heights(s, top, doc)?);
    }
    let devices = s.doc().map_or(0, |d| d.model.iter().filter(|e| made(e, DEVID).is_some()).count());
    r["devices"] = json!(devices);
    let n = r["elements"].as_u64().unwrap_or(0);
    s.echo(format!("Filled the properties of {n} element(s)."));
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6903: how a mark is written: `101` as `204`, never as `1` or `D1`.
    #[test]
    fn marks_written_alike() {
        assert_eq!(mark_pattern("101"), mark_pattern(" 204 "));
        assert_ne!(mark_pattern("1"), mark_pattern("100"));
        assert_ne!(mark_pattern("D1"), mark_pattern("101"));
        assert_eq!(mark_pattern("d-12"), mark_pattern("A-34"));
        let p = mark_patterns(["212-1", "214-2"].into_iter());
        assert!(p.contains(&mark_pattern("215")) && p.contains(&mark_pattern("216-1")), "{p:?}");
        assert!(!p.contains(&mark_pattern("1")) && !p.contains(&mark_pattern("3P")), "{p:?}");
    }

    /// Q6808: a body made the product's size keeps its back where it stood back to its wall (or
    /// on its symbol's drawn back), else its centre; a person's size stays.
    #[test]
    fn a_body_takes_the_products_size_where_it_stands() {
        let mut d = Drawing::default();
        let mut add = |c: Vec2, facing: Vec2, size: [f64; 2], extra: &[(&str, &str)]| {
            let mut m = super::super::wallgen::empty_mesh();
            let half = facing.perp() * (size[0] / 2.0);
            super::super::wallgen::add_box(&mut m, c - half, c + half, size[1], 0.0, 30.0);
            let mut store = Props::default();
            store.set("body_size_in", Prop::new(format!("{} x {} x 30", size[0], size[1]), Source::computed()));
            for (k, v) in extra {
                store.set(k, Prop::new(*v, Source::computed()));
            }
            let common = Common { xdata: props::write(&[], &store).into(), ..Common::default() };
            d.add(&Space::Model, common, EntityKind::Mesh(m)).expect("element")
        };
        // A water closet on its drawn back, facing +y: back at y 9.
        let wc = add(Vec2::new(24.0, 24.0), Vec2::new(0.0, 1.0), [20.0, 30.0], &[("body_facing", "0.000,1.000"), ("body_anchor", "back: …")]);
        // A lavatory on its bowl, facing -x.
        let lav = add(Vec2::new(100.0, 50.0), Vec2::new(-1.0, 0.0), [17.0, 14.0], &[("body_facing", "-1.000,0.000"), ("body_anchor", "centre: …")]);
        // One seated back to its wall's face (its face normal only).
        let seated = add(Vec2::new(200.0, 15.0), Vec2::new(0.0, 1.0), [20.0, 18.0], &[("face_normal", "0.000,1.000")]);
        let mine = add(Vec2::new(300.0, 50.0), Vec2::new(0.0, 1.0), [20.0, 18.0], &[]);
        if let Some(e) = d.model.get(mine) {
            let mut store = props::read(&e.common.xdata);
            store.set("body_size_in", Prop::new("20 x 18 x 30", Source::user()));
            let x = props::write(&e.common.xdata, &store);
            let _ = d.modify_entity(mine, |e| e.common.xdata = x.into());
        }
        let bounds = |d: &Drawing, h: Handle| {
            let Some(EntityKind::Mesh(m)) = d.model.get(h).map(|e| &e.kind) else { panic!("mesh") };
            m.vertices.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, v| {
                [b[0].min(v.x), b[1].min(v.y), b[2].max(v.x), b[3].max(v.y)]
            })
        };
        let close = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(resize_body(&mut d, wc, [19.5, 28.5, 31.0], "submittal S p.3", 12.0));
        assert!(close(bounds(&d, wc), [14.25, 9.0, 33.75, 37.5]), "{:?}", bounds(&d, wc));
        let p = props::read(&d.model.get(wc).expect("wc").common.xdata);
        assert_eq!(p.get("body_size_in").map(Prop::text).as_deref(), Some("19.5 x 28.5 x 30"));
        assert_eq!(p.get("body_provenance").map(Prop::text).as_deref(), Some("derived"));
        assert!(p.get("body_basis").is_some_and(|b| b.text().contains("submittal S p.3")));
        assert!(resize_body(&mut d, lav, [20.0, 17.0, 0.0], "submittal S p.5", 12.0));
        assert!(close(bounds(&d, lav), [91.5, 40.0, 108.5, 60.0]), "{:?}", bounds(&d, lav));
        assert!(resize_body(&mut d, seated, [20.0, 22.0, 0.0], "submittal S p.6", 12.0));
        assert!(close(bounds(&d, seated), [190.0, 6.0, 210.0, 28.0]), "{:?}", bounds(&d, seated));
        // The same size, a person's size, nonsense: unchanged.
        assert!(!resize_body(&mut d, wc, [19.5, 28.5, 31.0], "submittal S p.3", 12.0));
        assert!(!resize_body(&mut d, mine, [19.0, 20.0, 0.0], "submittal S", 12.0));
        assert!(!resize_body(&mut d, lav, [f64::NAN, 1e300, 0.0], "submittal S", f64::NAN));
        assert!(!resize_body(&mut d, Handle(0xFFFF_FFFF), [20.0, 20.0, 0.0], "submittal S", 12.0));
    }

    /// Q6808: the wall a symbol backs onto is the face behind it along the way it faces, square to
    /// it, not merely the nearest wall.
    #[test]
    fn a_symbol_faces_away_from_the_wall_behind_it() {
        let piece = |a: (f64, f64), b: (f64, f64)| HostPiece {
            wall: Handle(1),
            level: None,
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            half: 3.0,
            z0: 0.0,
            z1: 120.0,
        };
        // A corner: the back wall's face at y 6, the side wall's at x 6.
        let pieces = vec![piece((0.0, 3.0), (240.0, 3.0)), piece((3.0, 0.0), (3.0, 240.0))];
        let p = Vec2::new(24.0, 24.0);
        // A water closet's bowl drawn 20 wide by 30 deep: it backs onto the back wall, though
        // the side wall is as near.
        let f = symbol_facing(&pieces, "L1", p, 15.0, Some([20.0, 30.0]), None, Some(true), Some(Vec2::new(1.0, 0.0)), 12.0);
        assert_eq!((f.facing, f.drawn), (Vec2::new(0.0, 1.0), false), "{}", f.why);
        assert!(f.seat.is_some_and(|st| (st.moved - 18.0).abs() < 1e-9 && st.out == Vec2::new(0.0, 1.0)));
        // Drawn facing wins.
        let f = symbol_facing(&pieces, "L1", p, 15.0, Some([20.0, 30.0]), Some(Vec2::new(1.0, 0.0)), Some(true), None, 12.0);
        assert!(f.drawn && f.facing == Vec2::new(1.0, 0.0));
        // A lavatory's bowl drawn 17 wide by 14 deep, 11 in off the back wall.
        let f = symbol_facing(&pieces, "L1", Vec2::new(120.0, 17.0), 30.0, Some([17.0, 14.0]), None, Some(false), None, 12.0);
        assert_eq!(f.facing, Vec2::new(0.0, 1.0), "{}", f.why);
        // No wall behind within reach: the seat's face, else plan y.
        let f = symbol_facing(&pieces, "L1", Vec2::new(200.0, 200.0), 30.0, None, None, None, Some(Vec2::new(-1.0, 0.0)), 12.0);
        assert!(f.seat.is_none() && f.facing == Vec2::new(-1.0, 0.0));
        let f = symbol_facing(&[], "L1", Vec2::new(f64::NAN, 0.0), f64::NAN, Some([f64::NAN, 1.0]), None, None, None, f64::NAN);
        assert!(f.facing.is_finite());
        assert_eq!(unit_of("0, 2"), Some(Vec2::new(0.0, 1.0)));
        assert_eq!(unit_of("NaN, 1"), None);
        assert_eq!(size3("19.5 x 28.5 x 31"), Some([19.5, 28.5, 31.0]));
        assert_eq!(size3("20, 17"), Some([20.0, 17.0, 0.0]));
        assert_eq!(size3("-1 x 2"), None);
    }

    /// Q6560: a fill never takes back a value the build corrected for the field (a recessed
    /// panel's mounting moved to the face): the schedule's value is its design value already.
    #[test]
    fn a_fill_keeps_a_value_corrected_for_the_field() {
        let mut store = Props::default();
        store.set("MOUNTING", Prop::new("recessed", Source::of(SourceKind::Print)));
        let c = super::super::provenance::Correction {
            key: "MOUNTING".into(),
            design: "recessed".into(),
            corrected: "surface".into(),
            reason: "the wall can't hold it".into(),
            rule: "E-RECESS-CAVITY".into(),
        };
        assert!(super::super::provenance::correct(&mut store, &c, Source::of(SourceKind::Print)));
        let mut filled = BTreeMap::new();
        put(&mut store, "mounting", Prop::new("flush", Source::from_doc(SourceKind::Schedule, "a panel schedule")), &mut filled);
        assert_eq!(store.get("mounting").map(Prop::text).as_deref(), Some("surface"));
        assert!(filled.is_empty());
        // An uncorrected value takes the schedule's.
        put(&mut store, "enclosure", Prop::new("NEMA 1", Source::from_doc(SourceKind::Schedule, "a panel schedule")), &mut filled);
        assert_eq!(store.get("enclosure").map(Prop::text).as_deref(), Some("NEMA 1"));
    }

    /// Q6321: the circuit an equipment record names, in each form a build writes it; a record
    /// naming none (an RFI, not named) gives none.
    #[test]
    fn an_equipment_records_circuit_is_read_in_each_form() {
        let rc = |c: &str, p: Option<&str>| record_circuit(c, p).map(|r| (r.key, r.panel, r.each));
        assert_eq!(rc("LP1-2,4", None), Some(("LP1-2,4".into(), "LP1".into(), vec![])));
        assert_eq!(rc("2, 4", Some("LP1")), Some(("LP1-2,4".into(), "LP1".into(), vec![])));
        assert_eq!(rc("13", Some("E")), Some(("E-13".into(), "E".into(), vec![])));
        assert_eq!(rc("SP-15, SP-13, SP-11", None), Some(("SP-15,13,11".into(), "SP".into(), vec!["SP-15".into(), "SP-13".into(), "SP-11".into()])));
        assert_eq!(rc("H1-3, L2-5", None), Some(("H1-3, L2-5".into(), String::new(), vec!["H1-3".into(), "L2-5".into()])));
        for none in ["not named", "tied: RFI", "none named: RFI", "", "SP-11, PROVIDE", "13"] {
            assert_eq!(rc(none, None), None, "{none}");
        }
        let many = (1..=14).map(|n| format!("SP-{n}")).collect::<Vec<_>>().join(", ");
        assert_eq!(rc(&many, None), None, "more labels than one record holds");
    }

    /// Q6321: a record's circuit on a panel no document has stays as printed, its feed for review.
    #[test]
    fn a_record_circuit_on_an_unknown_panel_is_kept_for_review() {
        let known: BTreeSet<String> = ["SP".to_string()].into_iter().collect();
        let mut tally = BTreeMap::new();
        let mut store = Props::default();
        let rc = record_circuit("XQ-3", None).unwrap_or_else(|| panic!("a circuit"));
        put_record_circuit(&mut store, &rc, Source::print("E-001", None), &known, &mut tally);
        assert_eq!(store.get("circuit").map(Prop::text).as_deref(), Some("XQ-3"));
        assert!(store.get("fed_from").is_some_and(|p| p.text().contains("for review")), "{store:?}");
        let mut store = Props::default();
        let rc = record_circuit("SP-3", None).unwrap_or_else(|| panic!("a circuit"));
        put_record_circuit(&mut store, &rc, Source::print("E-001", None), &known, &mut tally);
        assert_eq!(store.get("fed_from").map(Prop::text).as_deref(), Some("panel SP, circuit SP-3"));
        // A person's circuit outranks the record's.
        let mut store = Props::default();
        store.set("circuit", Prop::new("SP-5", Source::user()));
        put_record_circuit(&mut store, &rc, Source::print("E-001", None), &known, &mut tally);
        assert_eq!(store.get("circuit").map(Prop::text).as_deref(), Some("SP-5"));
        assert!(store.get("fed_from").is_none(), "{store:?}");
    }

    /// A luminaire element of `mark` as a build makes it (no guided job), `extra` its other props.
    fn luminaire(s: &mut Session, mark: &str, at: f64, extra: &[(&str, Prop)]) -> Handle {
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(at, 0.0), Vec2::new(at + 24.0, 24.0), 4.0, 100.0, 104.0);
        let tags = super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "Level 1", Handle(0));
        let mut store = Props::default();
        store.set("kind", Prop::new("luminaire", Source::print("X-9", None)));
        store.set("type_mark", Prop::new(mark, Source::print("X-9", None)));
        for (k, p) in extra {
            store.set(k, p.clone());
        }
        let xdata = props::write(&tags, &store);
        let d = s.doc_mut().expect("doc");
        d.add(&Space::Model, Common { layer: "3D-Lighting".into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).expect("add")
    }

    fn prop_of(s: &Session, h: Handle, key: &str) -> Option<Prop> {
        s.doc().ok().and_then(|d| d.model.get(h)).and_then(|e| props::read(&e.common.xdata).get(key).cloned())
    }

    /// Q6590: on a model built from the prints, not through the guided job, `bim.props.fill` puts
    /// each luminaire's light fixture schedule row on it by its type mark (`A`, `luminaire B2`):
    /// the row, basis of design, description, installation, lamp, voltage, VA and notes, sourced
    /// `schedule` with the row cited. A submittal value the row disagrees with (its CCT) is
    /// installed with the row's kept beside it and is a review item, once; a person's value stays;
    /// a mark no row lists is counted, not guessed. A second fill changes nothing.
    #[test]
    fn a_luminaire_gets_its_fixture_schedule_row_by_type_mark_on_any_model() {
        let mut s = Session::new();
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp.mep.fixture_schedule = vec![
            cadaddy_walk3d::FixtureType {
                tag: "A".into(),
                manufacturer: "MAKER ONE".into(),
                model: "DL4-30K-90CRI".into(),
                lamp: "LED 12W".into(),
                va: Some(14.0),
                voltage: "120".into(),
                installation: "RECESSED".into(),
                description: "4 IN DOWNLIGHT".into(),
                notes: "1,3".into(),
                source: "X-9 LIGHT FIXTURE SCHEDULE".into(),
                quantity: None,
            },
            cadaddy_walk3d::FixtureType {
                tag: "B2".into(),
                manufacturer: "MAKER TWO".into(),
                model: "WRP 4FT".into(),
                lamp: "LED".into(),
                va: Some(38.0),
                voltage: "277".into(),
                installation: "SURFACE".into(),
                description: "4 FT WRAP".into(),
                source: "X-9 LIGHT FIXTURE SCHEDULE".into(),
                ..Default::default()
            },
        ];
        s.doc_mut().expect("doc").building_spec = Some(sp.to_json()).into();
        let sub = Source::from_doc(SourceKind::Submittal, "Lighting Package p.4");
        let a = luminaire(&mut s, "A", 0.0, &[("cct", Prop::new("4000K", sub.clone()))]);
        let b = luminaire(&mut s, "luminaire B2", 100.0, &[("basis_of_design", Prop::new("MINE 1", Source::user()))]);
        let z = luminaire(&mut s, "Z", 200.0, &[]);
        let r = s.execute(FILL, &json!({})).expect("fill");
        let lum = &r["luminaires"];
        assert_eq!((lum["count"].as_u64(), lum["with_schedule_row"].as_u64()), (Some(3), Some(2)), "{lum:#}");
        assert_eq!(lum["marks_without_schedule_row"], json!({"Z": 1}), "{lum:#}");
        assert_eq!(lum["schedule_rows"], json!(2), "{lum:#}");
        let text = |h: Handle, k: &str| prop_of(&s, h, k).map(|p| p.text()).unwrap_or_default();
        for (k, v) in [
            ("schedule_row", "A 4 IN DOWNLIGHT"),
            ("basis_of_design", "MAKER ONE DL4-30K-90CRI"),
            ("fixture_description", "4 IN DOWNLIGHT"),
            ("installation", "RECESSED"),
            ("schedule_notes", "1,3"),
            ("lamp", "LED 12W"),
            ("voltage", "120"),
            ("manufacturer", "MAKER ONE"),
            ("catalog_number", "DL4-30K-90CRI"),
        ] {
            assert_eq!(text(a, k), v, "{k}");
        }
        assert_eq!(text(a, "fixture_va").parse::<f64>().ok(), Some(14.0), "fixture_va");
        let row = prop_of(&s, a, "schedule_row").expect("row");
        assert_eq!(row.source.kind, SourceKind::Schedule);
        assert_eq!(row.source.doc.as_deref(), Some("X-9 LIGHT FIXTURE SCHEDULE type A"), "the row cited");
        // The submittal's CCT installed, the row's kept beside it, a review item.
        let cct = prop_of(&s, a, "cct").expect("cct");
        assert_eq!((cct.text(), cct.source.kind), ("4000K".to_string(), SourceKind::Submittal));
        assert_eq!(text(a, "design:cct"), "3000K", "the schedule's value beside it");
        assert_eq!(lum["conflicts"]["A"], json!(["cct"]), "{lum:#}");
        assert_eq!(lum["review_items_added"], json!(1), "{lum:#}");
        let rfis = BuildingSpec::from_json(s.doc().expect("doc").building_spec.as_deref().unwrap_or("")).expect("spec").rfis;
        assert!(rfis.iter().any(|q| q.about == "lighting type A" && q.issue.contains("CCT")), "{rfis:?}");
        // The prefixed mark finds its row; a person's value stays.
        assert_eq!(text(b, "schedule_row"), "B2 4 FT WRAP");
        assert_eq!(text(b, "fixture_va").parse::<f64>().ok(), Some(38.0));
        assert_eq!(prop_of(&s, b, "basis_of_design").map(|p| (p.text(), p.source.kind)), Some(("MINE 1".into(), SourceKind::User)));
        assert!(prop_of(&s, z, "schedule_row").is_none(), "no row: nothing guessed");
        // Again: nothing more.
        let again = s.execute(FILL, &json!({})).expect("fill again");
        assert_eq!((again["luminaires"]["changed"].as_u64(), again["luminaires"]["review_items_added"].as_u64()), (Some(0), Some(0)), "{again:#}");
    }

    /// Q6396: a roof (no floor of its own) is judged by every storey under it, each in its own
    /// plan: a roof over a mezzanine covers the storey round it, and its plan is on a sheet of
    /// its own (moved onto the storey's by how the build stacks them).
    #[test]
    fn a_roof_is_judged_by_the_storeys_under_it_in_their_plans() {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp.levels.clear();
        for (name, el) in [("Level 1", 0.0), ("Mezzanine", 9.0), ("Roof", 22.0)] {
            sp.levels.push(cadaddy_walk3d::Level {
                name: name.into(),
                elevation_ft: el,
                height_ft: 10.0,
                ceiling_ft: 9.0,
                region: None,
                base: None,
                attr: None,
                sheet: None,
            });
        }
        let mut fps: HashMap<String, Footprint> = HashMap::new();
        fps.entry("level 1".into()).or_default().boxes.push([0.0, 0.0, 1200.0, 900.0]);
        fps.entry("mezzanine".into()).or_default().boxes.push([5000.0, 0.0, 5400.0, 300.0]);
        let under = footprints_of(&fps, &sp, "Roof");
        assert_eq!(under.len(), 2, "both storeys under the roof");
        assert_eq!(footprints_of(&fps, &sp, "Mezzanine").len(), 1, "a level with a footprint has its own");
        // A roof point over the storey's far end, its plan 20000 units to the right of Level 1's
        // and the mezzanine's 5000: inside Level 1, 50 ft off the mezzanine.
        let stack = vec![
            ("Level 1".to_string(), Vec2::new(0.0, 0.0)),
            ("Mezzanine".to_string(), Vec2::new(-5000.0, 0.0)),
            ("Roof".to_string(), Vec2::new(-20000.0, 0.0)),
        ];
        let p = Vec2::new(21000.0, 450.0);
        let off: Vec<f64> = under.iter().map(|(fp, b)| fp.outside(in_plan_of(&stack, "Roof", b.as_deref().unwrap_or(""), p)) / 12.0).collect();
        assert!(off.contains(&0.0), "{off:?}");
        assert!(off.iter().any(|o| *o > 40.0), "{off:?}");
        // A move not known: the point as it is.
        assert_eq!(in_plan_of(&stack, "Roof", "Basement", p), p);
    }

    /// fix-grid-bubble-as-fixture(-rw1): a luminaire read far outside its level's footprint with
    /// no circuit, at a grid bubble of its mark (the grid line ends at it), on a sheet whose other
    /// devices stand in the building, is not built: it is a review item saying why. One outside
    /// with its circuit is built (flagged `misplaced`), and so is one outside with no circuit and
    /// no grid bubble there. A sheet whose devices mostly stand far outside did not register onto
    /// the plan: none of them is built, the sheet named (fix-objects-far-outside-building).
    #[test]
    fn a_stray_device_outside_the_building_with_no_circuit_is_a_review_item_not_an_element() {
        let dev = |sheet: &str, at: [f64; 2], circuit: Option<&str>| {
            let mut fields = json!({
                "symbol": {"value": "1", "source": "plan"},
                "type": {"value": "D", "source": "plan"},
                "sheet": {"value": sheet, "source": "plan"},
            });
            if let Some(c) = circuit {
                fields["circuit"] = json!({"value": c, "source": "plan"});
            }
            json!({"id": format!("device:L1:{sheet}:{},{}", at[0], at[1]), "kind": "luminaire", "level": "L1", "at_ft": at, "fields": fields})
        };
        let tags = vec![
            dev("Q-1", [10.0, 10.0], Some("L-1")),
            dev("Q-1", [20.0, 20.0], Some("L-1")),
            dev("Q-1", [30.0, 30.0], None),
            // A grid bubble's D read as a luminaire 50 ft past the building, no circuit.
            dev("Q-1", [150.0, 50.0], None),
            // A canopy light outside on its circuit.
            dev("Q-1", [50.0, 120.0], Some("L-3")),
            // One outside with no circuit and no grid bubble under it: built and flagged.
            dev("Q-1", [30.0, 150.0], None),
            // A sheet placed wrong: both its devices outside.
            dev("Q-2", [300.0, 300.0], None),
            dev("Q-2", [310.0, 300.0], None),
        ];
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "shells": {"L1": [[0.0, 0.0, 1200.0, 1200.0]]},
            "tags": tags,
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        // The grid bubble D at the stray (1' radius), its grid line ending at it.
        let pdf = || Common { layer: "PDF".into(), ..Common::default() };
        let circle = cadaddy_doc::Circle { center: cadaddy_geom::Vec3::new(1800.0, 600.0, 0.0), radius: 12.0 };
        let label = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(1797.0, 597.0, 0.0),
            align_pt: None,
            height: 6.0,
            value: "D".into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        };
        let line = cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(1800.0, 612.0, 0.0), b: cadaddy_geom::Vec3::new(1800.0, 2400.0, 0.0) };
        for k in [EntityKind::Circle(circle), EntityKind::Text(label), EntityKind::Line(line)] {
            d.add(&Space::Model, pdf(), k).expect("plan");
        }
        let r = build_devices(&mut d, &sp);
        assert_eq!(r.built, 5, "{:#}", r.to_json());
        assert_eq!(r.outside_unbuilt.len(), 1, "{:#}", r.to_json());
        let item = &r.outside_unbuilt[0];
        assert_eq!((item["mark"].as_str(), item["sheet"].as_str(), item["outside_ft"].as_f64()), (Some("D"), Some("Q-1"), Some(50.0)), "{item:#}");
        assert!(item["why"].as_str().is_some_and(|w| w.contains("no circuit") && w.contains("not built")), "{item:#}");
        assert_eq!(r.to_json()["outside_unbuilt"], json!(1));
        // The canopy light and the one with no bubble: built, flagged.
        assert_eq!(r.misplaced.len(), 2, "the canopy light, the unbubbled one: {:#}", r.to_json());
        let flagged = d.model.iter().filter(|e| props::read(&e.common.xdata).get("misplaced").is_some()).count();
        assert_eq!(flagged, 2, "built and flagged");
        // The wrong sheet's two: not built, the sheet named.
        assert_eq!(r.unregistered.len(), 1, "{:#}", r.to_json());
        assert_eq!((r.unregistered[0]["sheet"].as_str(), r.unregistered[0]["devices"].as_u64()), (Some("Q-2"), Some(2)), "{:#}", r.to_json());
    }

    /// fix-objects-far-outside-building: a trade sheet whose view did not register onto its
    /// level's plan keeps its page position, thousands of feet from the building; its devices,
    /// wired or not, are not built there: the view is named with how many and how far. A device
    /// farther off than the building is wide is no part of it either, though its sheet's others
    /// stand in the building. Devices just outside (a canopy light on its circuit) are built as
    /// before, flagged; inside ones are built.
    #[test]
    fn devices_of_a_view_that_did_not_register_are_not_built_and_the_view_is_named() {
        let dev = |sheet: &str, level: &str, at: [f64; 2], circuit: Option<&str>| {
            let mut fields = json!({
                "symbol": {"value": "1", "source": "plan"},
                "type": {"value": "R1", "source": "plan"},
                "sheet": {"value": sheet, "source": "plan"},
            });
            if let Some(c) = circuit {
                fields["circuit"] = json!({"value": c, "source": "plan"});
            }
            json!({"id": format!("device:{level}:{sheet}:{},{}", at[0], at[1]), "kind": "receptacle", "level": level, "at_ft": at, "fields": fields})
        };
        // Two storeys 80 x 60 ft. Upper storey: sheet X-2 registered (three in the building, one
        // 1,900 ft off with its circuit: an inset view of it laid at its page position); sheet X-3
        // not registered at all (its four ~2,000 ft off, on circuits).
        let tags = vec![
            dev("X-1", "L1", [10.0, 10.0], Some("A-1")),
            dev("X-1", "L1", [70.0, 50.0], Some("A-1")),
            // Just outside the ground floor on its circuit: built, flagged.
            dev("X-1", "L1", [40.0, 66.0], Some("A-3")),
            dev("X-2", "L2", [10.0, 10.0], Some("B-1")),
            dev("X-2", "L2", [20.0, 10.0], Some("B-1")),
            dev("X-2", "L2", [30.0, 10.0], Some("B-1")),
            dev("X-2", "L2", [1_980.0, 40.0], Some("B-2")),
            dev("X-3", "L2", [2_010.0, 1_810.0], Some("B-5")),
            dev("X-3", "L2", [2_020.0, 1_810.0], Some("B-5")),
            dev("X-3", "L2", [2_030.0, 1_820.0], Some("B-7")),
            dev("X-3", "L2", [2_040.0, 1_830.0], None),
        ];
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [
                {"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0},
                {"name": "L2", "elevation_ft": 10.0, "height_ft": 10.0, "ceiling_ft": 9.0}
            ],
            "shells": {"L1": [[0.0, 0.0, 960.0, 720.0]], "L2": [[0.0, 0.0, 960.0, 720.0]]},
            "tags": tags,
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let r = build_devices(&mut d, &sp);
        let j = r.to_json();
        assert_eq!(r.built, 6, "the five inside and the canopy one: {j:#}");
        // Nothing built stands more than the building's width off it.
        for e in d.model.iter() {
            let b = cadaddy_doc::entity_bounds(&d, e, 0);
            assert!(b.center().x < 1_200.0 && b.center().y < 1_000.0, "built off the building: {:?}", b.center());
        }
        assert_eq!(r.misplaced.len(), 1, "{j:#}");
        assert!(r.outside_unbuilt.is_empty(), "{j:#}");
        let view = |sheet: &str| r.unregistered.iter().find(|v| v["sheet"] == sheet).cloned().unwrap_or(Value::Null);
        let x3 = view("X-3");
        assert_eq!((x3["level"].as_str(), x3["devices"].as_u64(), x3["of"].as_u64()), (Some("L2"), Some(4), Some(4)), "{j:#}");
        assert!(x3["nearest_ft"].as_f64().is_some_and(|f| f > 1_500.0), "{x3:#}");
        assert!(x3["why"].as_str().is_some_and(|w| w.contains("sheet X-3") && w.contains("did not register")), "{x3:#}");
        let x2 = view("X-2");
        assert_eq!((x2["devices"].as_u64(), x2["of"].as_u64()), (Some(1), Some(4)), "the far one of four: {j:#}");
        assert_eq!(j["unregistered_devices"], json!(5), "{j:#}");
        // The far rule itself: more than twice the building's width off.
        assert!(far_off(1_900.0, 80.0) && !far_off(150.0, 80.0) && !far_off(f64::NAN, 80.0) && !far_off(500.0, 0.0));
    }

    /// Q6615: a hoistway's devices stand by its datum, not their level's floor: a pit receptacle
    /// at its usual height above the pit floor (below the lowest landing), the pit's light at the
    /// pit's top, the top of the hoistway's light at the hoistway's ceiling over the top landing;
    /// where they were read and why kept on them.
    #[test]
    fn a_hoistways_devices_stand_on_the_pit_floor_or_under_the_hoistways_ceiling() {
        let v = |x: &str| json!({"value": x, "source": "rule"});
        let dev = |id: &str, kind: &str, mark: &str, level: &str, at: [f64; 2], floor: &str, ceiling: &str, part: &str| {
            let mut fields = json!({
                "symbol": v("1"), "type": v(mark), "hoistway_part": v(part), "mount_floor_ft": v(floor),
                "hoistway_ceiling_in": v(ceiling), "hoistway_basis": v("in the pit of hoistway B"),
                "design_location": v("L2 at 9.00, 10.00 ft"),
            });
            if kind == "luminaire" {
                fields["mount"] = json!({"value": "ceiling", "source": "plan"});
            }
            json!({"id": id, "kind": kind, "level": level, "at_ft": at, "fields": fields})
        };
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [
                {"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0},
                {"name": "L3", "elevation_ft": 20.0, "height_ft": 10.0, "ceiling_ft": 9.0}
            ],
            "shells": {"L1": [[0.0, 0.0, 480.0, 480.0]], "L3": [[0.0, 0.0, 480.0, 480.0]]},
            "tags": [
                dev("device:L1:9.0,10.0", "receptacle", "GFCI", "L1", [9.0, 10.0], "-5", "60", "pit"),
                dev("device:L1:12.0,12.0", "luminaire", "D", "L1", [12.0, 12.0], "-5", "60", "pit"),
                dev("device:L3:12.0,12.0", "luminaire", "D", "L3", [12.0, 12.0], "20", "156", "top"),
            ],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let r = build_devices(&mut d, &sp);
        assert_eq!(r.built, 3, "{:#}", r.to_json());
        let at = |x: f64, y: f64| {
            d.model
                .iter()
                .filter_map(|e| extent(&d, e).map(|(b, z0, z1)| (b, z0, z1, e.handle)))
                .find(|(b, ..)| (b.center().x - x * 12.0).abs() < 6.0 && (b.center().y - y * 12.0).abs() < 6.0)
        };
        let lvl = |h: Handle| d.model.get(h).and_then(|e| super::super::bspec::made_level(e));
        let props_of = |h: Handle| d.model.get(h).map(|e| props::read(&e.common.xdata)).unwrap_or_default();
        // The pit receptacle: its middle 18" over the pit floor, 5 ft under the landing.
        let (_, z0, z1, h) = at(9.0, 10.0).unwrap_or_else(|| panic!("pit receptacle not built"));
        assert!(((z0 + z1) / 2.0 - (-60.0 + 18.0)).abs() < 1.0, "{z0} {z1}");
        let ps = props_of(h);
        assert_eq!(ps.get("offset").and_then(|p| p.value.as_f64()), Some(-3.5), "{ps:?}");
        assert_eq!(ps.get("hoistway_part").map(|p| p.text()).as_deref(), Some("pit"));
        assert_eq!(ps.get("position_provenance").map(|p| p.text()).as_deref(), Some("derived"));
        assert!(ps.get("design_location").is_some_and(|p| p.text().starts_with("L2")), "{ps:?}");
        // The pit's light: its top at the pit's top (the landing).
        let pit_light = d
            .model
            .iter()
            .filter(|e| lvl(e.handle).as_deref() == Some("L1"))
            .filter_map(|e| extent(&d, e))
            .find(|(b, ..)| (b.center().x - 144.0).abs() < 6.0)
            .unwrap_or_else(|| panic!("pit light not built"));
        assert!(pit_light.2.abs() < 1.0, "{pit_light:?}");
        // The top's light: under the hoistway's ceiling, 13 ft over the top landing.
        let top = d
            .model
            .iter()
            .filter(|e| lvl(e.handle).as_deref() == Some("L3"))
            .filter_map(|e| extent(&d, e).map(|(_, z0, z1)| (z0, z1, e.handle)))
            .next()
            .unwrap_or_else(|| panic!("top light not built"));
        assert!((top.1 - (240.0 + 156.0)).abs() < 1.0, "{top:?}");
        assert_eq!(props_of(top.2).get("mount_height_from").map(|p| p.text()).as_deref(), Some("hoistway"));
    }

    /// fix-objects-far-outside-building-rw1: the only devices a sheet lists by number on a level
    /// (its others carry no sheet), three lights 17-38 ft outside the building, are lights just
    /// outside it (a canopy's, by the entrance): built and flagged `misplaced`, not a view that
    /// did not register. A sheet whose devices mostly stand more than the building's width beyond
    /// it (and less than twice: not far off one by one) is such a view: not built, named.
    #[test]
    fn a_sheets_few_devices_just_outside_are_built_and_flagged_not_an_unregistered_view() {
        let dev = |sheet: Option<&str>, at: [f64; 2]| {
            let mut fields = json!({"symbol": {"value": "1", "source": "plan"}, "type": {"value": "A", "source": "plan"}});
            if let Some(sh) = sheet {
                fields["sheet"] = json!({"value": sh, "source": "plan"});
            }
            json!({"id": format!("device:L1:{},{}", at[0], at[1]), "kind": "luminaire", "level": "L1", "at_ft": at, "fields": fields})
        };
        // An 80 x 60 ft storey.
        let tags = vec![
            dev(None, [10.0, 10.0]),
            dev(None, [40.0, 30.0]),
            dev(None, [70.0, 50.0]),
            // The sheet's three named ones, 17-38 ft past the east wall.
            dev(Some("Y-1"), [97.0, 10.0]),
            dev(Some("Y-1"), [97.0, 30.0]),
            dev(Some("Y-1"), [118.0, 30.0]),
            // Another sheet's three, 120-130 ft past it.
            dev(Some("Y-2"), [200.0, 10.0]),
            dev(Some("Y-2"), [205.0, 20.0]),
            dev(Some("Y-2"), [210.0, 30.0]),
        ];
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "shells": {"L1": [[0.0, 0.0, 960.0, 720.0]]},
            "tags": tags,
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let r = build_devices(&mut d, &sp);
        let j = r.to_json();
        assert_eq!(r.built, 6, "the three inside and the three just outside: {j:#}");
        let flagged: Vec<f64> = r.misplaced.iter().filter_map(|m| m["outside_ft"].as_f64()).collect();
        assert_eq!(flagged, [17.0, 17.0, 38.0], "{j:#}");
        assert!(r.outside_unbuilt.is_empty(), "{j:#}");
        let views: Vec<(Option<&str>, Option<u64>)> = r.unregistered.iter().map(|v| (v["sheet"].as_str(), v["devices"].as_u64())).collect();
        assert_eq!(views, [(Some("Y-2"), Some(3))], "{j:#}");
    }

    /// fix-grid-bubble-as-fixture-rw1: a level's corridors, stairs and lobbies are in its
    /// footprint: a receptacle in a corridor beyond the shell is not outside the building, one
    /// past the corridor is. A building whose plan gives only its corridors (no floor, no shell)
    /// has no footprint to judge by: nothing is flagged.
    #[test]
    fn a_levels_corridors_are_in_its_footprint() {
        let dev = |at: [f64; 2]| {
            json!({"id": format!("device:L1:{},{}", at[0], at[1]), "kind": "receptacle", "level": "L1", "at_ft": at,
                "fields": {"symbol": {"value": "1", "source": "plan"}, "type": {"value": "R", "source": "plan"}}})
        };
        let spec = |shells: Value| -> BuildingSpec {
            serde_json::from_value(json!({
                "version": 1, "units_per_foot": 12.0,
                "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
                "shells": shells,
                "circulation": [{"kind": "corridor", "level": "L1", "name": "CORRIDOR", "at": [900, 60], "rects": [[[600, 0], [1200, 120]]]}],
                "tags": [dev([80.0, 5.0]), dev([80.0, 40.0])],
            }))
            .unwrap()
        };
        let mut d = Drawing::new_imperial();
        let r = build_devices(&mut d, &spec(json!({"L1": [[0.0, 0.0, 600.0, 600.0]]})));
        assert_eq!(r.built, 2, "{:#}", r.to_json());
        let flagged: Vec<_> = r.misplaced.iter().map(|m| (m["mark"].as_str(), m["outside_ft"].as_f64())).collect();
        assert_eq!(flagged, [(Some("R"), Some(30.0))], "only the one past the corridor: {:#}", r.to_json());
        // Only its corridors traced: no footprint, nothing flagged.
        let mut d = Drawing::new_imperial();
        let r = build_devices(&mut d, &spec(json!({})));
        assert_eq!((r.built, r.misplaced.len()), (2, 0), "{:#}", r.to_json());
    }

    /// Q6311: a window lights the room past its wall even where the room's outline keeps off the
    /// wall's face (a unit's sleeve or a furred stretch drawn against it), within a few feet.
    #[test]
    fn a_window_lights_the_room_whose_outline_keeps_off_its_wall() {
        // Inches: a 6" wall on y = 0, the window's box across it; the room 20" off its inside face.
        let b = Bounds2::new(Vec2::new(-24.0, -3.0), Vec2::new(24.0, 3.0));
        let outline = |y0: f64| vec![Vec2::new(-120.0, y0), Vec2::new(120.0, y0), Vec2::new(120.0, 200.0), Vec2::new(-120.0, 200.0)];
        let room =
            |y0: f64| RoomShape { outline: outline(y0), bounds: Bounds2::from_points(outline(y0)), level: Some("L1".into()), label: "905".into() };
        let rooms = vec![room(23.0)];
        assert_eq!(window_room(&rooms, Some("L1"), &b, 12.0).map(|r| r.label.as_str()), Some("905"));
        // Beyond a few feet: none (the window is no room's).
        let far = vec![room(48.0)];
        assert!(window_room(&far, Some("L1"), &b, 12.0).is_none());
        // Another level's room: none.
        assert!(window_room(&rooms, Some("L2"), &b, 12.0).is_none());
    }

    fn piece(wall: u64, a: (f64, f64), b: (f64, f64), z: (f64, f64)) -> HostPiece {
        HostPiece { wall: Handle(wall), level: Some("L1".into()), a: Vec2::new(a.0, a.1), b: Vec2::new(b.0, b.1), half: 3.0, z0: z.0, z1: z.1 }
    }

    /// Q6250: a wall under a window (to its 3' sill) is no wall a ceiling-height device could be
    /// on: how far a device is from the walls counts only those reaching 7'.
    #[test]
    fn a_wall_under_a_window_does_not_hold_a_device_off_the_ceiling() {
        // Inches: a sill wall 1' from the device, a full-height wall 3' away.
        let pieces = vec![piece(1, (0.0, 12.0), (120.0, 12.0), (0.0, 36.0)), piece(2, (0.0, -36.0), (120.0, -36.0), (0.0, 120.0))];
        let p = Vec2::new(60.0, 0.0);
        assert_eq!(wall_face_gap(&pieces, "L1", p, 0.0), Some(9.0), "any wall: the sill's face, 9\" off");
        assert_eq!(wall_face_gap(&pieces, "L1", p, 84.0), Some(33.0), "walls reaching 7': the full wall's face");
        assert_eq!(wall_face_gap(&pieces, "L2", p, 84.0), None);
    }

    /// Q6250: a light the build hung at its level's ceiling (its room had no ceiling of its own
    /// yet) goes to the room's ceiling once the room has one; a light a document sets stays.
    #[test]
    fn ceiling_lights_follow_the_ceiling_built_over_them_after_the_build() {
        let mut d = Drawing::new_imperial();
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 10.0, "height_ft": 10.0, "ceiling_ft": 9.0}]
        }))
        .unwrap();
        // The room's ceiling, 7'-10" over the L1 floor (at 10'), over x 0..20', y 0..12'.
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(0.0, 72.0), Vec2::new(240.0, 72.0), 144.0, 214.0, 214.5);
        let x = super::super::wallgen::tag(cadaddy_walk3d::Part::Ceiling, "L1", Handle(0));
        d.add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap();
        // Two lights built at the level's 9' ceiling (their tops at 10' + 108"): one by the rule,
        // one at a schedule's height.
        let light = |d: &mut Drawing, at: Vec2, from: &str| -> Handle {
            let mut ps = Props::default();
            ps.set("mount_height", Prop::new(108.0, Source::from_doc(SourceKind::Rule, "a luminaire: at its level's ceiling")).with_unit("in"));
            ps.set("mount_height_from", Prop::new(from, Source::computed()));
            ps.set("location", location_prop(at.x, at.y, 120.0 + 106.0, 12.0));
            let x = props::write(&super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "L1", Handle(0)), &ps);
            let mut m = super::super::wallgen::empty_mesh();
            super::super::wallgen::add_box(&mut m, at - Vec2::new(2.0, 0.0), at + Vec2::new(2.0, 0.0), 4.0, 224.0, 228.0);
            d.add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap()
        };
        let rule = light(&mut d, Vec2::new(60.0, 60.0), "ceiling");
        let scheduled = light(&mut d, Vec2::new(120.0, 60.0), "fixture_schedule");
        // A light in its room's closet, which no ceiling covers: its room's ceiling (8').
        let closet = light(&mut d, Vec2::new(300.0, 60.0), "ceiling");
        let _ = d.modify_entity(closet, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set("room", Prop::new("1A", Source::computed()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        let t = |v: &str| RawTag { code: 1000, value: v.into() };
        let room_x =
            vec![RawTag { code: 1001, value: super::super::wallgen::APP.into() }, t("room"), t("L1"), t("0"), t("number:1A"), t("ceiling_ft:8.00")];
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(250.0, 60.0), Vec2::new(330.0, 60.0), 40.0, 120.0, 120.0);
        d.add(&Space::Model, Common { xdata: room_x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap();
        assert_eq!(reseat_ceiling_devices(&mut d, &sp), 2);
        let ps = props::read(&d.model.get(closet).unwrap().common.xdata);
        assert_eq!(ps.get("mount_height").and_then(|p| p.source.doc.clone()).as_deref(), Some("a luminaire: at its room's ceiling"));
        assert!((extent(&d, d.model.get(closet).unwrap()).unwrap().2 - 216.0).abs() < 1e-9, "its top at its room's 8'");
        let top = |d: &Drawing, h: Handle| extent(d, d.model.get(h).unwrap()).unwrap().2;
        assert!((top(&d, rule) - 214.0).abs() < 1e-9, "its top at the room's ceiling: {}", top(&d, rule));
        assert!((top(&d, scheduled) - 228.0).abs() < 1e-9, "a document's height stays");
        let ps = props::read(&d.model.get(rule).unwrap().common.xdata);
        assert_eq!(ps.get("mount_height").and_then(|p| p.value.as_f64()), Some(94.0), "{ps:?}");
        assert_eq!(ps.get("mount_height").and_then(|p| p.source.doc.clone()).as_deref(), Some("a luminaire: at the ceiling over it"));
        assert_eq!(ps.get("location").map(Prop::text).as_deref(), Some("5.00, 5.00, 17.67"), "{ps:?}");
        assert_eq!(reseat_ceiling_devices(&mut d, &sp), 0, "once");
    }

    /// Q6250: an L-shaped bath ceiling (8') whose extent's box takes in a corner of the bedroom
    /// (9') is not over a light in that corner: the ceiling whose outline covers it is.
    #[test]
    fn the_ceiling_over_a_device_is_the_one_whose_outline_covers_it() {
        let ft = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let ceiling = |pts: Vec<Vec2>, z_ft: f64| {
            let tris: Vec<[Vec2; 3]> = super::super::bspec::ear_clip(&pts).iter().map(|t| [pts[t[0]], pts[t[1]], pts[t[2]]]).collect();
            let area = cadaddy_geom::shoelace(&pts).abs();
            BuiltCeiling {
                handle: Handle(0),
                level: Some("L1".into()),
                bounds: Bounds2::from_points(pts.iter().copied()),
                z: z_ft * 12.0,
                tris,
                area,
                ty: None,
                grid: false,
            }
        };
        let bath = ceiling(vec![ft(0.0, 0.0), ft(8.0, 0.0), ft(8.0, 4.0), ft(4.0, 4.0), ft(4.0, 8.0), ft(0.0, 8.0)], 8.0);
        let bedroom = ceiling(vec![ft(0.0, 0.0), ft(20.0, 0.0), ft(20.0, 12.0), ft(0.0, 12.0)], 9.0);
        let both = [bath, bedroom];
        assert_eq!(ceiling_over(&both, "L1", ft(6.0, 6.0), 0.0, 12.0), Some(108.0), "the corner in the bath's box is the bedroom's");
        assert_eq!(ceiling_over(&both, "L1", ft(2.0, 2.0), 0.0, 12.0), Some(96.0), "in the bath: the bath's");
        assert_eq!(ceiling_over(&both, "L2", ft(2.0, 2.0), 0.0, 12.0), None, "another level's ceilings are not over it");
    }

    #[test]
    fn a_wall_piece_over_a_door_is_no_host_below_its_head() {
        // Inches: a 6" wall along y = 0, over a door (84" up) from x 0 to 120, solid from 120 on.
        let pieces = vec![piece(1, (0.0, 0.0), (120.0, 0.0), (84.0, 120.0)), piece(2, (120.0, 0.0), (240.0, 0.0), (0.0, 120.0))];
        // Read 6" north of the wall over the door, at 18": the header is no host; the solid piece
        // is 5' off: only a known wall kind goes in it, marked.
        let p = Vec2::new(60.0, 6.0);
        assert!(seat(&pieces, "L1", p, 18.0, &[], 12.0, false, None).is_none());
        let far = seat(&pieces, "L1", p, 18.0, &[], 12.0, true, None).expect("in the solid piece");
        assert_eq!(far.wall, Handle(2));
        assert_eq!(far.reach, Reach::Far);
        // At 90" the piece over the door is there: in its north face, flush.
        let st = seat(&pieces, "L1", p, 90.0, &[], 12.0, false, None).expect("over the door");
        assert_eq!((st.wall, st.reach, st.side_why), (Handle(1), Reach::Near, "symbol"));
        assert!((st.centre.y - 2.0).abs() < 1e-9 && (st.out.y - 1.0).abs() < 1e-9, "its face at 3\", its middle 1\" behind: {:?}", st.centre);
        // On the centreline: the side its circuit's other devices are on.
        let st =
            seat(&pieces, "L1", Vec2::new(180.0, 0.5), 18.0, &[Vec2::new(170.0, -40.0), Vec2::new(200.0, -30.0)], 12.0, false, None).expect("seated");
        assert_eq!(st.side_why, "circuit");
        assert!(st.out.y < 0.0 && (st.centre.y + 2.0).abs() < 1e-9, "south face: {:?}", st.centre);
        // Along the wall where it was read, its box within the piece.
        let st = seat(&pieces, "L1", Vec2::new(239.5, 8.0), 18.0, &[], 12.0, false, None).expect("at the end");
        assert!((st.centre.x - 238.0).abs() < 1e-9, "{:?}", st.centre);
    }

    fn thick(wall: u64, a: (f64, f64), b: (f64, f64), half: f64) -> HostPiece {
        HostPiece { half, ..piece(wall, a, b, (0.0, 120.0)) }
    }

    #[test]
    fn a_wall_that_dies_into_another_never_takes_a_device_drawn_past_that_walls_face() {
        // Inches. Wall 1 runs north-south on x = 0, 6¾" thick (faces at ±3⅜); the room it serves
        // is east of it. Wall 2, 11" thick, comes from the west and ends inside wall 1, 1.3" short
        // of its centreline. A thermostat is drawn 10" in front of wall 1's east face, 2" north of
        // wall 2's line. Measured to wall 2's square end it is 11.3" off; a round cap would put it
        // 6" off, nearer than wall 1's face (6.6"), and seat it on wall 2 behind wall 1.
        let pieces = vec![thick(1, (0.0, -120.0), (0.0, 120.0), 3.375), thick(2, (-60.0, 0.0), (-1.3, 0.0), 5.5)];
        let st = seat(&pieces, "L1", Vec2::new(13.375, 2.0), 42.0, &[], 12.0, true, None).expect("seated");
        assert_eq!(st.wall, Handle(1), "in the wall it is drawn on");
        assert!(st.out.x > 0.99 && (st.centre.x - 2.375).abs() < 1e-9, "on the east face, toward its room: {:?} {:?}", st.centre, st.out);
        assert!((st.centre.y - 2.0).abs() < 1e-9, "across from where it was drawn: {:?}", st.centre);
        // A point inside a wall is still that wall's, and past a wall's end it is off by the
        // distance to the end's corner.
        assert!(off_body(5.0, 10.0, 1.0, 3.0) < 0.0);
        assert!((off_body(14.0, 10.0, 6.0, 3.0) - 5.0).abs() < 1e-9);
        assert!((off_body(-4.0, 10.0, 0.0, 3.0) - 4.0).abs() < 1e-9);
    }

    #[test]
    fn a_box_at_a_corner_stays_out_of_the_wall_built_into_its_face() {
        // Inches. An L corner: wall 1 north from the origin, wall 2 east from it, both 6" thick,
        // the room in the inside corner (x, y > 3). A device read at (3.5, 2) is inside wall 2's
        // body, so it is wall 2's, on its north face; along the face it may not sit where wall 1
        // fills the corner (x < 3): its 4" box goes just clear of it, not half inside it.
        let pieces = vec![thick(1, (0.0, 0.0), (0.0, 120.0), 3.0), thick(2, (0.0, 0.0), (120.0, 0.0), 3.0)];
        let st = seat(&pieces, "L1", Vec2::new(3.5, 2.0), 18.0, &[], 12.0, false, None).expect("seated");
        assert_eq!(st.wall, Handle(2));
        assert!(st.out.y > 0.99, "{:?}", st.out);
        let eps = BURIED_EPS_IN;
        // Its box's end 1" off wall 1's face (Q6762: no nearer to a wall other than its host).
        assert!((st.centre.x - (3.0 + OTHER_WALL_CLEAR_IN + 2.0)).abs() < 1e-9, "clear of wall 1, as near as it allows: {:?}", st.centre);
        // Read further along, nothing moves it.
        let st = seat(&pieces, "L1", Vec2::new(40.0, 4.0), 18.0, &[], 12.0, false, None).expect("seated");
        assert!((st.centre.x - 40.0).abs() < 1e-9, "{:?}", st.centre);
        // The free place nearest the point; none free: the plain clamp.
        assert!((free_spot(10.0, 100.0, 4.0, &[(8.0, 12.0)]) - 6.0).abs() < 1e-9);
        assert!((free_spot(11.0, 100.0, 4.0, &[(8.0, 12.0)]) - 14.0).abs() < 1e-9);
        assert!((free_spot(50.0, 100.0, 4.0, &[(0.0, 100.0)]) - 50.0).abs() < 1e-9);
        assert!((free_spot(-5.0, 100.0, 4.0, &[]) - 2.0).abs() < 1e-9);
        // A wall that only touches the face line, or meets within the noise, blocks nothing.
        let touching = vec![thick(1, (0.0, 0.0), (120.0, 0.0), 3.0), thick(3, (60.0, 3.0 + 0.2), (60.0, 60.0), 3.0)];
        let host = touching.first().expect("host");
        assert!(buried(&touching, host, "L1", 18.0, 1.0, &[2.9, 1.1], eps).is_empty());
    }

    /// A traced room of level L1 for [`Sides`]: the box `[x0, y0, x1, y1]` (inches).
    fn side_room(name: &str, r: [f64; 4]) -> (String, String, Vec<Vec2>, Bounds2) {
        let o = vec![Vec2::new(r[0], r[1]), Vec2::new(r[2], r[1]), Vec2::new(r[2], r[3]), Vec2::new(r[0], r[3])];
        ("l1".into(), name.into(), o.clone(), Bounds2::from_points(o))
    }

    /// Q6762: a receptacle drawn against a 2x4 partition's east face, in the 4" gap between that
    /// face and the end of a closet stub wall, 2" off the stub's line, is the partition's: its
    /// symbol hangs past the stub's end (nearer the stub's corner than the partition's face), so
    /// the stub is no wall it is drawn on.
    #[test]
    fn a_symbol_hanging_past_a_stub_walls_end_is_set_on_the_wall_it_is_drawn_against() {
        // Inches. Partition on x = 0, 4 3/4" (faces at +-2 3/8); the stub runs east on y = 0 from
        // 4" east of the partition's face, 4 3/4" thick. The symbol: 3" off the partition's face,
        // 1" short of the stub's end and 1 5/8" off its south face line (1.9" from its corner).
        let half = 2.375;
        let pieces = vec![thick(1, (0.0, -120.0), (0.0, 120.0), half), thick(2, (half + 4.0, 0.0), (100.0, 0.0), half)];
        let p = Vec2::new(half + 3.0, -4.0);
        let st = seat(&pieces, "L1", p, 18.0, &[], 12.0, true, None).expect("seated");
        assert_eq!(st.wall, Handle(1), "the partition, not the stub");
        assert!(st.out.x > 0.99, "its east face, toward the room it is drawn in: {:?}", st.out);
        assert!((st.centre.x - (half - 1.0)).abs() < 1e-9 && (st.centre.y + 4.0).abs() < 1e-9, "where it was drawn: {:?}", st.centre);
        // Square in front of the stub's face (its foot on the stub's run), the stub is its wall.
        let st = seat(&pieces, "L1", Vec2::new(30.0, -5.0), 18.0, &[], 12.0, true, None).expect("seated");
        assert_eq!(st.wall, Handle(2));
        // Hanging past a wall's end with no wall square in front of it within a symbol's reach:
        // the nearest, as before.
        let lone = vec![thick(2, (half + 4.0, 0.0), (100.0, 0.0), half), thick(3, (-12.0, -120.0), (-12.0, 120.0), half)];
        assert_eq!(seat(&lone, "L1", p, 18.0, &[], 12.0, true, None).map(|s| s.wall), Some(Handle(2)));
        // A stub that ends 1/2" off the partition's face: the box keeps 1" clear of it (no device
        // nearer than 1" to a wall other than its host).
        let tight = vec![thick(1, (0.0, -120.0), (0.0, 120.0), half), thick(2, (half + 0.5, 0.0), (100.0, 0.0), half)];
        let st = seat(&tight, "L1", Vec2::new(half + 0.25, -3.0), 18.0, &[], 12.0, true, None).expect("seated");
        assert_eq!(st.wall, Handle(1));
        assert!(st.centre.y + BOX_IN[1] / 2.0 <= -half - OTHER_WALL_CLEAR_IN + 1e-9, "1\" clear of the stub: {:?}", st.centre);
    }

    /// Q6762: a symbol read in one room is not set on a wall whose face toward it borders another
    /// room (the next room's stub past an open boundary), though that wall is nearer: on the
    /// wall of its own room in reach.
    #[test]
    fn a_wall_whose_face_borders_another_room_is_no_host_for_a_symbol_in_this_one() {
        // Inches. Room L (x < 100) and room N (x > 100) meet at an open boundary; L's wall runs
        // east on y = 0 (faces +-2 3/8); N's stub runs north on x = 112. The coffee-bar receptacle
        // is drawn in L at (95, 20): 14.6" from the stub's face, 17.6" from L's wall.
        let half = 2.375;
        let pieces = vec![thick(1, (-100.0, 0.0), (200.0, 0.0), half), thick(2, (112.0, 0.0), (112.0, 60.0), half)];
        let sides = Sides {
            rooms: vec![side_room("L", [-100.0, half, 100.0, 200.0]), side_room("N", [100.0, half, 112.0 - half, 200.0])],
            circulation: Vec::new(),
            shafts: Vec::new(),
        };
        let p = Vec2::new(95.0, 20.0);
        assert_eq!(seat(&pieces, "L1", p, 18.0, &[], 12.0, true, None).map(|s| s.wall), Some(Handle(2)), "with no rooms: the nearest");
        let st = seat(&pieces, "L1", p, 18.0, &[], 12.0, true, Some((&sides, None))).expect("seated");
        assert_eq!(st.wall, Handle(1), "its own room's wall");
        assert!(st.out.y > 0.99 && (st.centre.x - 95.0).abs() < 1e-9, "{:?} {:?}", st.centre, st.out);
        // No wall of its own room in reach: the other room's, as before.
        let only = vec![thick(2, (112.0, 0.0), (112.0, 60.0), half)];
        assert_eq!(seat(&only, "L1", p, 18.0, &[], 12.0, true, Some((&sides, None))).map(|s| s.wall), Some(Handle(2)));
    }

    /// Q6762: a mirrored unit's device drawn on its partition's centreline, a hair toward its
    /// room, faces its room as the unit it was mirrored from does, whichever way the built wall
    /// runs (the wall's left is the other face in one of them).
    #[test]
    fn a_symbol_on_the_centreline_faces_the_side_it_leans_to_in_a_mirrored_unit_too() {
        let half = 2.375;
        // Unit A's partition on x = 50, unit B's (its mirror) on x = -50, both run north.
        let pieces = vec![thick(1, (50.0, -120.0), (50.0, 120.0), half), thick(2, (-50.0, -120.0), (-50.0, 120.0), half)];
        // A room past each face of both partitions.
        let sides = Sides {
            rooms: vec![
                side_room("A", [50.0 + half, -120.0, 200.0, 120.0]),
                side_room("C", [-50.0 + half, -120.0, 50.0 - half, 120.0]),
                side_room("B", [-200.0, -120.0, -50.0 - half, 120.0]),
            ],
            circulation: Vec::new(),
            shafts: Vec::new(),
        };
        let a = seat(&pieces, "L1", Vec2::new(50.3, -40.0), 48.0, &[], 12.0, true, Some((&sides, None))).expect("A");
        let b = seat(&pieces, "L1", Vec2::new(-50.3, -40.0), 48.0, &[], 12.0, true, Some((&sides, None))).expect("B");
        assert_eq!((a.wall, b.wall), (Handle(1), Handle(2)));
        assert!(a.out.x > 0.99 && b.out.x < -0.99, "mirrored faces: {:?} {:?}", a.out, b.out);
        assert!((a.centre.x + b.centre.x).abs() < 1e-9 && (a.centre.y - b.centre.y).abs() < 1e-9, "mirrored spots: {:?} {:?}", a.centre, b.centre);
        assert_eq!((a.side_why, b.side_why), ("lean", "lean"));
    }

    /// A traced room element of level L1 over the box `[x0, y0, x1, y1]` (inches), numbered `n`.
    fn built_room(d: &mut Drawing, n: &str, r: [f64; 4]) {
        let t = |v: &str| RawTag { code: 1000, value: v.into() };
        let x = vec![RawTag { code: 1001, value: super::super::wallgen::APP.into() }, t("room"), t("L1"), t("0"), t(&format!("number:{n}"))];
        // Its floor: one face round the box (a room is a space, its outline at its floor).
        let mut m = super::super::wallgen::empty_mesh();
        m.vertices = [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])].iter().map(|&(x, y)| cadaddy_geom::Vec3::new(x, y, 0.0)).collect();
        m.faces.push(cadaddy_doc::MeshFace { v: vec![0, 1, 2, 3], hidden: 0 });
        d.add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).expect("room");
    }

    /// Q6762, the build: a unit and its mirror image, each with a receptacle drawn against its
    /// partition's room face beside a closet stub's end and a switch drawn on the partition's
    /// line a hair toward the room. Every device is on its partition's room face where it was
    /// drawn, facing the room its symbol is in, the mirrored unit's mirrored; none nearer than 1"
    /// to a wall other than its host.
    #[test]
    fn a_mirrored_units_devices_stand_on_the_wall_and_face_their_symbols_are_drawn_on() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, kind: &str, mark: &str, at: (f64, f64)| json!({"id": id, "kind": kind, "level": "L1", "at_ft": [at.0 / 12.0, at.1 / 12.0], "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9")}});
        let half = 2.375;
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [
                dev("device:L1:ra", "receptacle", "RA", (50.0 + half + 3.0, -4.0)),
                dev("device:L1:rb", "receptacle", "RB", (-50.0 - half - 3.0, -4.0)),
                dev("device:L1:sa", "switch", "S", (50.3, -40.0)),
                dev("device:L1:sb", "switch", "S3", (-50.3, -40.0)),
            ],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        // Both partitions run north; each closet stub runs from 4" off its partition's room face
        // away from it.
        let pa = built_wall(&mut d, (50.0, -120.0), (50.0, 120.0), 2.0 * half);
        let pb = built_wall(&mut d, (-50.0, -120.0), (-50.0, 120.0), 2.0 * half);
        built_wall(&mut d, (50.0 + half + 4.0, 0.0), (150.0, 0.0), 2.0 * half);
        built_wall(&mut d, (-50.0 - half - 4.0, 0.0), (-150.0, 0.0), 2.0 * half);
        built_room(&mut d, "A", [50.0 + half, -120.0, 200.0, -half]);
        built_room(&mut d, "AC", [50.0 + half, half, 150.0, 120.0]);
        built_room(&mut d, "B", [-200.0, -120.0, -50.0 - half, -half]);
        built_room(&mut d, "BC", [-150.0, half, -50.0 - half, 120.0]);
        built_room(&mut d, "C", [-50.0 + half, -120.0, 50.0 - half, 120.0]);
        let r = build_devices(&mut d, &sp);
        assert_eq!((r.built, r.in_wall), (4, 4), "{:#}", r.to_json());
        let sw = switches(&d);
        let get = |m: &str| sw.get(m).unwrap_or_else(|| panic!("{m} built: {sw:#?}"));
        let (ra, rb, sa, sb) = (get("RA"), get("RB"), get("S"), get("S3"));
        for (dv, wall, normal, at) in [
            (ra, pa, "1.000,0.000", Vec2::new(50.0 + half - 1.0, -4.0)),
            (rb, pb, "-1.000,0.000", Vec2::new(-50.0 - half + 1.0, -4.0)),
            (sa, pa, "1.000,0.000", Vec2::new(50.0 + half - 1.0, -40.0)),
            (sb, pb, "-1.000,0.000", Vec2::new(-50.0 - half + 1.0, -40.0)),
        ] {
            assert_eq!((dv.0.as_str(), dv.1.as_str()), (wall.hex().as_str(), normal), "{sw:#?}");
            assert!(dv.2.dist(at) < 1e-6, "where it was drawn: {:?} vs {at:?}", dv.2);
        }
    }

    /// A built wall for the device tests (inches): a box from `a` to `b`, `thick` wide, floor to
    /// 9 ft, on level L1.
    fn built_wall(d: &mut Drawing, a: (f64, f64), b: (f64, f64), thick: f64) -> Handle {
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(a.0, a.1), Vec2::new(b.0, b.1), thick, 0.0, 108.0);
        let xdata = super::super::wallgen::tag(cadaddy_walk3d::Part::Wall, "L1", Handle(0));
        let common = Common { layer: "3D-Walls".into(), xdata: xdata.into(), ..Common::default() };
        d.add(&Space::Model, common, EntityKind::Mesh(m)).expect("wall")
    }

    /// Two switches drawn together at an outside corner (Q6561), as the corner of a room that
    /// wraps round the end of one wall: wall A runs east on y = 0 (6" thick), wall B north on
    /// x = 1.75 (3.5" thick, its west face on x = 0, flush with A's south face at its south
    /// end); A starts 0.6" east of B's west face. The room is west of B and south of A. The
    /// dimmer is drawn 2" in front of A's south face; the three-way 19" west of it, off the
    /// corner, a hair nearer B's body than A's.
    fn corner_pair() -> (Drawing, BuildingSpec, Handle, Handle) {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, mark: &str, at: [f64; 2]| json!({"id": id, "kind": "switch", "level": "L1", "at_ft": at, "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9")}});
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [dev("device:L1:a", "SD", [14.0 / 12.0, -5.0 / 12.0]), dev("device:L1:b", "S3", [-5.0 / 12.0, -8.0 / 12.0])],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let a = built_wall(&mut d, (0.6, 0.0), (120.0, 0.0), 6.0);
        let b = built_wall(&mut d, (1.75, -3.0), (1.75, 120.0), 3.5);
        (d, sp, a, b)
    }

    /// Each built switch by its mark: its host wall, face direction, box middle (plan) and
    /// placement.
    fn switches(d: &Drawing) -> BTreeMap<String, (String, String, Vec2, String)> {
        d.model
            .iter()
            .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("device"))
            .filter_map(|e| {
                let ps = props::read(&e.common.xdata);
                let (b, _, _) = extent(d, e)?;
                let txt = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
                Some((txt("type_mark"), (txt("host_wall"), txt("face_normal").replace("-0.000", "0.000"), b.center(), txt("placement"))))
            })
            .collect()
    }

    #[test]
    fn switches_drawn_together_at_a_corner_stand_in_one_box_on_one_face() {
        let (mut d, sp, a, b) = corner_pair();
        // Each alone takes the wall nearest its own symbol: the dimmer A, the three-way B.
        let pieces = host_pieces(&d, 12.0);
        assert_eq!(seat(&pieces, "L1", Vec2::new(14.0, -5.0), 46.0, &[], 12.0, true, None).map(|s| s.wall), Some(a));
        assert_eq!(seat(&pieces, "L1", Vec2::new(-5.0, -8.0), 46.0, &[], 12.0, true, None).map(|s| s.wall), Some(b));
        let r = build_devices(&mut d, &sp);
        assert_eq!((r.built, r.in_wall), (2, 2), "{:#}", r.to_json());
        let sw = switches(&d);
        let (sd, s3) = (sw.get("SD").expect("SD built"), sw.get("S3").expect("S3 built"));
        // One wall, one face: A's south face, where the one drawn on a wall line is.
        assert_eq!(sd.0, a.hex());
        assert_eq!((s3.0.as_str(), s3.1.as_str()), (sd.0.as_str(), sd.1.as_str()), "{sw:#?}");
        assert_eq!(sd.1, "0.000,-1.000");
        // Side by side as the field gangs them: the three-way on the west, drawn west of the
        // dimmer, one gang's width (rules data box.per_gang_in) from it; both boxes' middles 1"
        // in from the face.
        let step = super::super::walllayout::box_per_gang_in();
        assert!((sd.2.x - 14.0).abs() < 1e-6 && (sd.2.y + 2.0).abs() < 1e-6, "{sd:?}");
        assert!((s3.2.x - (14.0 - step)).abs() < 1e-6 && (s3.2.y + 2.0).abs() < 1e-6, "{s3:?}");
        assert!(s3.3.contains("drawn with it in one box on one face") && s3.3.contains("nearer another wall"), "{}", s3.3);
        assert!(!sd.3.contains("drawn with it"), "the one on its face keeps its spot: {}", sd.3);
        assert_eq!(r.gang_faced, 1);
    }

    /// Q6675: two switches drawn together by a tee, both by the stretch of the face the other wall
    /// dies into: each box seated alone is pushed off that stretch to the same free spot; they
    /// stand side by side there instead, in the order drawn, the one drawn nearer the tee at the
    /// free spot.
    #[test]
    fn a_drawn_gang_pushed_to_one_spot_by_a_tee_stands_side_by_side() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, mark: &str, at: [f64; 2]| json!({"id": id, "kind": "switch", "level": "L1", "at_ft": at, "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9")}});
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [dev("device:L1:a", "SD", [7.5 / 12.0, -3.2 / 12.0]), dev("device:L1:b", "S3", [6.5 / 12.0, -3.2 / 12.0])],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let a = built_wall(&mut d, (0.6, 0.0), (120.0, 0.0), 6.0);
        built_wall(&mut d, (10.0, -120.0), (10.0, -3.0), 4.0);
        // Alone, each is pushed to one spot west of the tee.
        let pieces = host_pieces(&d, 12.0);
        let one = |x: f64| seat(&pieces, "L1", Vec2::new(x, -3.2), 46.0, &[], 12.0, true, None).map(|s| s.centre);
        let (p, q) = (one(7.5).expect("SD seated"), one(6.5).expect("S3 seated"));
        assert!(p.dist(q) < 1e-6, "{p:?} {q:?}");
        let r = build_devices(&mut d, &sp);
        assert_eq!((r.built, r.in_wall), (2, 2), "{:#}", r.to_json());
        let sw = switches(&d);
        let (sd, s3) = (sw.get("SD").expect("SD built"), sw.get("S3").expect("S3 built"));
        assert_eq!((sd.0.as_str(), s3.0.as_str()), (a.hex().as_str(), a.hex().as_str()), "{sw:#?}");
        assert_eq!(sd.1, s3.1);
        let step = super::super::walllayout::box_per_gang_in();
        assert!((sd.2.dist(s3.2) - step).abs() < 1e-6, "{sw:#?}");
        // The dimmer (drawn nearer the tee) at the free spot, the three-way west of it.
        assert!((sd.2.x - p.x).abs() < 1e-6 && (s3.2.x - (p.x - step)).abs() < 1e-6, "{sw:#?}");
        assert!(s3.3.contains("of its gang in one box") && s3.3.contains("another wall is built into"), "{}", s3.3);
        assert!(!sd.3.contains("of its gang"), "{}", sd.3);
        assert_eq!(r.gang_faced, 1);
    }

    /// fix-takeoff-devices-sharing-spot-miscounted: two switches drawn 26" apart in a column past
    /// a wall's end (farther apart than the rules' gang reach: no drawn gang) each seat alone at
    /// the wall's end, on one point. They stand along the wall as drawn instead (their drawn
    /// distance apart, in the order drawn), never two on one point.
    #[test]
    fn devices_drawn_apart_that_seat_on_one_point_are_spread_along_the_face() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, mark: &str, at: [f64; 2]| json!({"id": id, "kind": "switch", "level": "L1", "at_ft": at, "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9")}});
        let at = |y: f64| [128.0 / 12.0, y / 12.0];
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [dev("device:L1:a", "SA", at(-4.0)), dev("device:L1:b", "SB", at(-30.0))],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let a = built_wall(&mut d, (0.6, 0.0), (120.0, 0.0), 6.0);
        // Alone, each takes the wall's end: one point.
        let pieces = host_pieces(&d, 12.0);
        let one = |y: f64| seat(&pieces, "L1", Vec2::new(128.0, y), 46.0, &[], 12.0, true, None).map(|s| s.centre);
        let spots: Vec<Vec2> = [-4.0, -30.0].into_iter().map(|y| one(y).expect("seated")).collect();
        assert!(spots.iter().all(|p| p.dist(spots[0]) < 1e-6), "{spots:?}");
        let r = build_devices(&mut d, &sp);
        assert_eq!((r.built, r.in_wall), (2, 2), "{:#}", r.to_json());
        assert_eq!(r.spread_apart, 1, "{:#}", r.to_json());
        let sw = switches(&d);
        let (sa, sb) = (sw.get("SA").expect("SA built"), sw.get("SB").expect("SB built"));
        // Both on the wall's one face, as far apart as drawn (26": farther than a gang, so two
        // boxes), the one drawn nearer the wall at the spot, the other along the wall's run.
        assert!(sw.values().all(|s| s.0 == a.hex() && s.1 == "0.000,-1.000"), "{sw:#?}");
        assert!((sa.2.dist(spots[0]) < 1e-6) && (sa.2.x - sb.2.x - 26.0).abs() < 1e-6 && (sa.2.y - sb.2.y).abs() < 1e-6, "{sw:#?}");
        assert!(sb.3.contains("set along its face as drawn") && !sa.3.contains("as drawn"), "{}", sb.3);
        assert_eq!(r.to_json()["spread_off_one_spot"], 1);
    }

    /// A receptacle and a data outlet drawn 10" apart past a wall's end (within the gang reach,
    /// but power and low voltage never share a box) seat on one point: they stand their drawn
    /// distance apart, two boxes, never in one another's place.
    #[test]
    fn devices_of_two_gang_families_on_one_point_stand_their_drawn_distance_apart() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, kind: &str, mark: &str, y: f64| json!({"id": id, "kind": kind, "level": "L1", "at_ft": [128.0 / 12.0, y / 12.0], "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9")}});
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [dev("device:L1:a", "receptacle", "RQ", -4.0), dev("device:L1:b", "data_outlet", "DQ", -14.0)],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        built_wall(&mut d, (0.6, 0.0), (120.0, 0.0), 6.0);
        let r = build_devices(&mut d, &sp);
        assert_eq!((r.built, r.in_wall, r.spread_apart), (2, 2, 1), "{:#}", r.to_json());
        let sw = switches(&d);
        let (rq, dq) = (sw.get("RQ").expect("RQ built"), sw.get("DQ").expect("DQ built"));
        assert_eq!((rq.0.as_str(), rq.1.as_str()), (dq.0.as_str(), dq.1.as_str()), "one face: {sw:#?}");
        assert!((rq.2.dist(dq.2) - 10.0).abs() < 1e-6, "{sw:#?}");
    }

    /// A run drawn longer than its piece of wall (a receptacle, a data outlet and a receptacle
    /// drawn 14" apart in a column square to a 30" stub near its end: no gang, three boxes) is
    /// closed up to fit on the piece and slid onto it; clamped at the piece's end, the last box
    /// stood an inch from the middle one.
    #[test]
    fn a_run_longer_than_its_wall_piece_is_closed_up_to_fit_on_it() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, kind: &str, mark: &str, y: f64| json!({"id": id, "kind": kind, "level": "L1", "at_ft": [27.0 / 12.0, y / 12.0], "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9")}});
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [dev("device:L1:a", "receptacle", "RQ", -4.0), dev("device:L1:b", "data_outlet", "DQ", -18.0), dev("device:L1:c", "receptacle", "RR", -32.0)],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let a = built_wall(&mut d, (0.0, 0.0), (30.0, 0.0), 6.0);
        let r = build_devices(&mut d, &sp);
        assert_eq!((r.built, r.in_wall), (3, 3), "{:#}", r.to_json());
        let sw = switches(&d);
        assert!(sw.values().all(|s| s.0 == a.hex()), "{sw:#?}");
        // Three boxes on the stub, each within it, none in another's place.
        let xs: Vec<f64> = ["RQ", "DQ", "RR"].iter().map(|m| sw.get(*m).expect("built").2.x).collect();
        assert!(xs.iter().all(|x| (2.0 - 1e-6..=28.0 + 1e-6).contains(x)), "{xs:?}");
        for (i, p) in xs.iter().enumerate() {
            for q in xs.iter().skip(i + 1) {
                assert!((p - q).abs() >= 4.0 - 1e-6, "{xs:?}");
            }
        }
    }

    /// Boxes in one another's place are spread only where they share heights: a box set over
    /// another (a data outlet at 60" above a receptacle's spot) stands clear of it.
    #[test]
    fn boxes_at_one_spot_but_different_heights_are_not_spread() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, mark: &str, x: f64| json!({"id": id, "kind": "switch", "level": "L1", "at_ft": [x / 12.0, -4.0 / 12.0], "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9")}});
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [dev("device:L1:a", "SA", 40.0), dev("device:L1:b", "SB", 80.0)],
        }))
        .unwrap();
        let base = {
            let mut d = Drawing::new_imperial();
            built_wall(&mut d, (0.6, 0.0), (120.0, 0.0), 6.0);
            let r = build_devices(&mut d, &sp);
            assert_eq!((r.built, r.spread_apart), (2, 0), "{:#}", r.to_json());
            d
        };
        // SB's box moved onto SA's, `dz` higher.
        let onto = |dz: f64| {
            let mut d = base.clone();
            let sw = switches(&d);
            let (a, b) = (sw.get("SA").expect("SA").2, sw.get("SB").expect("SB").2);
            let h = d
                .model
                .iter()
                .find(|e| props::read(&e.common.xdata).get("type_mark").is_some_and(|p| p.text() == "SB"))
                .map(|e| e.handle)
                .expect("SB element");
            let _ = d.modify_entity(h, |x| {
                if let EntityKind::Mesh(m) = &mut x.kind {
                    for p in &mut m.vertices {
                        p.x += a.x - b.x;
                        p.y += a.y - b.y;
                        p.z += dz;
                    }
                }
            });
            let (pieces, sides) = (host_pieces(&d, 12.0), Sides::of(&d, &sp));
            spread_collided(&mut d, &sp, &sides, &pieces, 12.0)
        };
        assert!(onto(0.0) >= 1, "level with it: in its place, spread");
        assert_eq!(onto(60.0), 0, "60\" above it: clear of it");
    }

    #[test]
    fn a_drawn_gang_reseated_after_its_wall_was_merged_stays_on_one_face() {
        let (mut d, sp, a, b) = corner_pair();
        build_devices(&mut d, &sp);
        // Wall A merged into a new wall (a new handle, the same place): both switches are
        // orphans; each reseated alone would put the three-way on B again.
        d.model.remove(a);
        let a2 = built_wall(&mut d, (0.6, 0.0), (120.0, 0.0), 6.0);
        assert_eq!(rehost_devices(&mut d, &sp), 2);
        let sw = switches(&d);
        let (sd, s3) = (sw.get("SD").expect("SD"), sw.get("S3").expect("S3"));
        assert_eq!((sd.0.as_str(), s3.0.as_str()), (a2.hex().as_str(), a2.hex().as_str()), "{sw:#?}");
        assert_ne!(s3.0, b.hex());
        assert_eq!(s3.1, sd.1);
        assert!((sd.2.dist(s3.2) - super::super::walllayout::box_per_gang_in()).abs() < 1e-6, "{sw:#?}");
    }

    #[test]
    fn only_devices_drawn_together_of_one_family_serving_one_space_are_a_drawn_gang() {
        let seat_at = |wall: u64, out: (f64, f64), c: (f64, f64)| Seat {
            wall: Handle(wall),
            centre: Vec2::new(c.0, c.1),
            along: Vec2::new(-out.1, out.0),
            out: Vec2::new(out.0, out.1),
            moved: 2.0,
            side_why: "symbol",
            reach: Reach::Near,
        };
        let one = |h: u64, family: &str, read: (f64, f64), z: f64, serves: Option<&str>, key: &str| Seated {
            handle: Handle(h),
            level: "l1".into(),
            family: family.into(),
            read: Vec2::new(read.0, read.1),
            z: [z - 2.0, z, z + 2.0],
            seat: seat_at(h, (0.0, -1.0), read),
            serves: serves.map(str::to_string),
            key: key.into(),
            fixed: false,
        };
        let groups = |s: &[Seated]| drawn_gangs(s, 12.0);
        // Drawn together, one family, one space: one gang.
        assert_eq!(groups(&[one(1, "switch", (0.0, 0.0), 46.0, Some("r1"), ""), one(2, "switch", (19.0, 3.0), 46.0, Some("r1"), "")]), [vec![0, 1]]);
        // A receptacle beside a switch, devices serving two rooms (a corner of a corridor and a
        // room), more than the rules' reach apart, or heights farther apart than its gang
        // height: none.
        assert!(groups(&[one(1, "switch", (0.0, 0.0), 46.0, None, ""), one(2, "receptacle", (6.0, 0.0), 46.0, None, "")]).is_empty());
        assert!(groups(&[one(1, "switch", (0.0, 0.0), 46.0, Some("r1"), ""), one(2, "switch", (6.0, 0.0), 46.0, Some("hall"), "")]).is_empty());
        assert!(groups(&[one(1, "switch", (0.0, 0.0), 46.0, None, ""), one(2, "switch", (25.0, 0.0), 46.0, None, "")]).is_empty());
        assert!(groups(&[one(1, "switch", (0.0, 0.0), 46.0, None, ""), one(2, "switch", (6.0, 0.0), 18.0, None, "")]).is_empty());
        // One gang keynote's switch and receptacle (both power) however far apart: one; a low
        // voltage outlet with them: never.
        let keyed = [
            one(1, "switch", (0.0, 0.0), 46.0, None, "k"),
            one(2, "receptacle", (60.0, 0.0), 46.0, None, "k"),
            one(3, "low voltage", (70.0, 0.0), 46.0, None, "k"),
        ];
        assert_eq!(groups(&keyed), [vec![0, 1]]);
        // Two on opposite faces of one wall are boxes back to back, never a split gang: nothing
        // moves (and nothing is touched in a drawing without them).
        let mut d = Drawing::new_imperial();
        let mut back = one(2, "switch", (0.0, 7.0), 46.0, None, "");
        back.seat = Seat { wall: Handle(1), ..seat_at(1, (0.0, 1.0), (0.0, 7.0)) };
        assert_eq!(gang_on_one_face(&mut d, &[], &[one(1, "switch", (0.0, 0.0), 46.0, None, ""), back], 12.0), 0);
    }

    #[test]
    fn a_device_faces_the_room_its_documents_put_it_in_when_its_symbol_fell_outside_every_room() {
        // Inches. A wall on y = 0, 6" thick; room "R1" south of it, nothing traced north (outside,
        // or a space no plan names). A typical room's receptacle, stamped into R1, has its symbol
        // north of the wall line.
        let pieces = vec![piece(1, (0.0, 0.0), (240.0, 0.0), (0.0, 120.0))];
        let r1 = vec![Vec2::new(0.0, -3.0), Vec2::new(240.0, -3.0), Vec2::new(240.0, -150.0), Vec2::new(0.0, -150.0)];
        let mut sides =
            Sides { rooms: vec![("l1".into(), "R1".into(), r1.clone(), Bounds2::from_points(r1))], circulation: Vec::new(), shafts: Vec::new() };
        let p = Vec2::new(100.0, 8.0);
        let st = seat(&pieces, "L1", p, 18.0, &[], 12.0, false, Some((&sides, Some("R1")))).expect("seated");
        assert_eq!(st.side_why, "room");
        assert!(st.out.y < -0.99 && (st.centre.y + 2.0).abs() < 1e-9, "R1's face: {:?}", st.centre);
        // Nothing documented, or another room documented: the symbol's side, as before.
        assert_eq!(seat(&pieces, "L1", p, 18.0, &[], 12.0, false, None).map(|s| (s.side_why, s.out.y > 0.99)), Some(("symbol", true)));
        assert_eq!(seat(&pieces, "L1", p, 18.0, &[], 12.0, false, Some((&sides, Some("R2")))).map(|s| s.side_why), Some("symbol"));
        // A corridor past its symbol's side: it serves the corridor (the plan drew it there).
        sides.circulation.push(("l1".into(), "CORRIDOR".into(), vec![[[0.0, 3.0], [240.0, 60.0]]]));
        assert_eq!(seat(&pieces, "L1", p, 18.0, &[], 12.0, false, Some((&sides, Some("R1")))).map(|s| s.side_why), Some("symbol"));
        assert_eq!(sides.at("L1", Vec2::new(10.0, 10.0)), Some("CORRIDOR"));
        assert_eq!(sides.at("L2", Vec2::new(10.0, -10.0)), None);
    }

    #[test]
    fn a_device_nothing_sides_faces_the_room_not_the_nothing_past_its_wall() {
        // Inches. A wall on y = 0, 6" thick, running east: its left (north) is nothing traced
        // (the outside), room "R1" south of it. Nothing documents a room for these devices.
        let pieces = vec![piece(1, (0.0, 0.0), (240.0, 0.0), (0.0, 120.0))];
        let r1 = vec![Vec2::new(0.0, -3.0), Vec2::new(240.0, -3.0), Vec2::new(240.0, -150.0), Vec2::new(0.0, -150.0)];
        let sides =
            Sides { rooms: vec![("l1".into(), "R1".into(), r1.clone(), Bounds2::from_points(r1))], circulation: Vec::new(), shafts: Vec::new() };
        let at = |p: Vec2, others: &[Vec2], sides: &Sides| seat(&pieces, "L1", p, 18.0, others, 12.0, false, Some((sides, None)));
        // On the centreline: the wall's left was the outside; it faces R1.
        let st = at(Vec2::new(100.0, 0.2), &[], &sides).expect("seated");
        assert_eq!(st.side_why, "occupied");
        assert!(st.out.y < -0.99 && (st.centre.y + 2.0).abs() < 1e-9, "R1's face: {:?}", st.centre);
        // Its symbol inside the wall's thickness, north of the line: still R1's.
        assert_eq!(at(Vec2::new(100.0, 2.0), &[], &sides).map(|s| (s.side_why, s.out.y < -0.99)), Some(("occupied", true)));
        // Its circuit's other devices north (outside): R1's too, nothing stands there.
        assert_eq!(at(Vec2::new(100.0, 0.2), &[Vec2::new(90.0, 30.0)], &sides).map(|s| s.side_why), Some("occupied"));
        // Its symbol drawn past the north face, in the open (an outside device): the plan's side.
        assert_eq!(at(Vec2::new(100.0, 8.0), &[], &sides).map(|s| (s.side_why, s.out.y > 0.99)), Some(("symbol", true)));
        // A space past each face: the side its symbol leans to (Q6762), the wall's left only for
        // a symbol right on the centreline.
        let mut both = Sides { rooms: sides.rooms.clone(), circulation: Vec::new(), shafts: Vec::new() };
        both.circulation.push(("l1".into(), "CORRIDOR".into(), vec![[[0.0, 3.0], [240.0, 60.0]]]));
        assert_eq!(at(Vec2::new(100.0, 0.2), &[], &both).map(|s| (s.side_why, s.out.y > 0.99)), Some(("lean", true)));
        assert_eq!(at(Vec2::new(100.0, -0.2), &[], &both).map(|s| (s.side_why, s.out.y < -0.99)), Some(("lean", true)));
        assert_eq!(at(Vec2::new(100.0, 0.0), &[], &both).map(|s| (s.side_why, s.out.y > 0.99)), Some(("left", true)));
        // Nothing past either face: its lean, else the left.
        let none = Sides::default();
        assert_eq!(at(Vec2::new(100.0, 0.2), &[], &none).map(|s| s.side_why), Some("lean"));
        assert_eq!(at(Vec2::new(100.0, 0.0), &[], &none).map(|s| s.side_why), Some("left"));
    }

    #[test]
    fn a_device_set_in_a_wall_is_never_booked_to_the_room_behind_it() {
        let shape = |label: &str, x0: f64, x1: f64| {
            let outline = vec![Vec2::new(x0, -60.0), Vec2::new(x1, -60.0), Vec2::new(x1, 60.0), Vec2::new(x0, 60.0)];
            RoomShape { bounds: Bounds2::from_points(outline.iter().copied()), outline, level: Some("L1".into()), label: label.into() }
        };
        // Inches: a 4" wall on x = 0; the room behind it (west) is traced to its face, the space it
        // faces (east, a corridor or stair) is no traced room. The box is in the east face.
        let behind = vec![shape("BEHIND", -200.0, -2.0)];
        let (c, out) = (Vec2::new(1.0, 0.0), Vec2::new(1.0, 0.0));
        let probe = c + out * 7.0;
        // Any room within a foot (what booked it before) is the one behind its wall.
        assert_eq!(room_near(&behind, Some("L1"), probe, 12.0).map(|r| r.label.as_str()), Some("BEHIND"));
        assert!(room_near_side(&behind, Some("L1"), probe, 12.0, c, out).is_none());
        // A room on its face's side within a foot is booked.
        let both = vec![shape("BEHIND", -200.0, -2.0), shape("FRONT", 14.0, 200.0)];
        assert_eq!(room_near_side(&both, Some("L1"), probe, 12.0, c, out).map(|r| r.label.as_str()), Some("FRONT"));
        assert_eq!(nearest_on(&[], probe), None);
    }

    #[test]
    fn a_unit_through_a_wall_takes_the_room_on_the_side_holding_more_of_it() {
        let shape = |label: &str, x0: f64, x1: f64| {
            let outline = vec![Vec2::new(x0, -120.0), Vec2::new(x1, -120.0), Vec2::new(x1, 120.0), Vec2::new(x0, 120.0)];
            RoomShape { bounds: Bounds2::from_points(outline.iter().copied()), outline, level: Some("L1".into()), label: label.into() }
        };
        // Inches: a 6" wall on x 0–6 between rooms WEST (to x 0) and EAST (from x 6).
        let rooms = vec![shape("WEST", -200.0, 0.0), shape("EAST", 6.0, 200.0)];
        let walls = vec![(Handle(1), Some("L1".to_string()), Bounds2::new(Vec2::new(0.0, -120.0), Vec2::new(6.0, 120.0)))];
        let unit = |x0: f64, x1: f64| Bounds2::new(Vec2::new(x0, -21.0), Vec2::new(x1, 21.0));
        let got = |b: &Bounds2| room_through_wall(&rooms, Some("L1"), &walls, b).map(|r| r.label.clone());
        // Its middle in the wall, more of it in the east room: the east room's.
        assert_eq!(got(&unit(-4.0, 18.0)), Some("EAST".into()));
        assert_eq!(got(&unit(-12.0, 10.0)), Some("WEST".into()));
        // As much of it on each side: neither face is its service face.
        assert_eq!(got(&unit(-8.0, 14.0)), None);
        // An exterior wall: the one room there is.
        assert_eq!(room_through_wall(&rooms[1..], Some("L1"), &walls, &unit(-12.0, 10.0)).map(|r| r.label.clone()), Some("EAST".into()));
        // In no wall of its level: none by this rule.
        assert_eq!(room_through_wall(&rooms, Some("L2"), &walls, &unit(-4.0, 18.0)).map(|r| r.label.clone()), None);
        // The unit's words come from the rules data: its kind's printed tag and loads.
        let (tags, loads) = unit_words("ptac", "PTAC-1");
        assert!(tags.iter().any(|t| t == "PTAC") && loads.iter().any(|l| l == "PTAC"), "{tags:?} {loads:?}");
        assert!(mark_names("ptac-2", &tags) && !mark_names("PTACX", &tags) && !mark_names("", &tags));
        // A panel or a damper is no room unit: nothing names it, nothing feeds it by its room.
        assert_eq!(unit_words("panelboard", "A"), (Vec::new(), Vec::new()));
        // Loads match whole words: a 1-letter tag is not in every description.
        assert!(has_word("BATH FAN/LIGHTS", "BATH FAN") && has_word("PTAC", "PTAC") && !has_word("EXHAUST FAN", "A") && !has_word("SPTACS", "PTAC"));
    }

    #[test]
    fn a_floor_fixture_is_named_by_the_rules_data() {
        assert!(floor_fixture("WATER CLOSET P-1"));
        assert!(floor_fixture("floor drain FD"));
        assert!(!floor_fixture("LAVATORY P-2"));
        assert!(!floor_fixture("WALL CLEANOUT WCO"));
        // A schedule that names it only CLEANOUT: its WCO mark says it is on the wall.
        assert!(!floor_fixture("cleanout WCO"));
        assert!(floor_fixture("cleanout FCO"));
        let (z, d, why) = rules_default("switch", "");
        assert_eq!((z, d), (48.0, super::super::mountlist::Datum::Centre));
        assert!(why.contains("no document"));
        assert_eq!(rules_default("plumbing fixture", "LAVATORY").1, super::super::mountlist::Datum::Top);
        // The wall connections no document sets a height for, at the trade's heights, each with its basis.
        for (words, inches) in [
            ("washing machine box P-91", 42.0),
            ("hose bibb P-92", 24.0),
            ("expansion tank ET-9", 72.0),
            ("thermostatic mixing valve TMV", 60.0),
            ("water valve WV", 60.0),
            ("cleanout WCO", 18.0),
            ("trap primer TP-9", 18.0),
        ] {
            let (z, _, why) = rules_default("plumbing fixture", words);
            assert_eq!(z, inches, "{words}");
            assert!(why.contains("no document gives one"), "{words}: {why}");
        }
    }

    /// A switch read in a door's opening goes on the wall beside the door, not on the head over
    /// the opening (a wall piece from 7' up).
    #[test]
    fn a_device_in_a_door_opening_goes_on_the_wall_beside_it() {
        let rect = |x0: f64, x1: f64| vec![Vec2::new(x0, 0.0), Vec2::new(x1, 0.0), Vec2::new(x1, 6.0), Vec2::new(x0, 6.0)];
        let walls: Vec<WallPiece> =
            vec![(Some("L1".into()), Handle(1), rect(0.0, 36.0), [84.0, 108.0]), (Some("L1".into()), Handle(2), rect(36.0, 120.0), [0.0, 108.0])];
        let at = Vec2::new(24.0, 8.0);
        let head = wall_face(&walls, "L1", at, 36.0, None).map(|f| f.wall);
        assert_eq!(head, Some(Handle(1)), "with no height: the nearest piece");
        let beside = wall_face(&walls, "L1", at, 36.0, Some(48.0)).expect("the wall beside the door");
        assert_eq!(beside.wall, Handle(2));
        assert!((beside.at.x - 36.0).abs() < 1e-9 && (beside.at.y - 6.0).abs() < 1e-9, "at the jamb: {:?}", beside.at);
        assert!(wall_face(&walls, "L1", at, 6.0, Some(48.0)).is_none(), "out of reach: stays for review");
    }

    /// A wall built of boxes: the one beside the door from the floor, the one over the door from
    /// its head; each is a piece of its own height.
    #[test]
    fn a_wall_meshs_pieces_keep_their_heights() {
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(36.0, 3.0), Vec2::new(120.0, 3.0), 6.0, 0.0, 108.0);
        super::super::wallgen::add_box(&mut m, Vec2::new(0.0, 3.0), Vec2::new(36.0, 3.0), 6.0, 84.0, 108.0);
        let mut z: Vec<[f64; 2]> = mesh_pieces(&m).into_iter().map(|(_, z)| z).collect();
        z.sort_by(|a, b| a[0].total_cmp(&b[0]));
        assert_eq!(z, vec![[0.0, 108.0], [84.0, 108.0]]);
    }

    fn seen(handle: u64, number: Option<&str>, served: Option<&str>) -> DoorSeen {
        DoorSeen { handle: Handle(handle), number: number.map(String::from), served: served.map(String::from), row: false, numbered_here: false }
    }

    /// A door nothing numbers takes its room's number: the room's only door the number itself,
    /// a room's several doors the number lettered in turn, never a number another door has.
    #[test]
    fn doors_nothing_numbers_take_their_rooms_number() {
        let doors = vec![
            seen(1, None, Some("1204")),
            seen(2, None, Some("1118")),
            seen(3, None, Some("1118")),
            // A printed 1305A: room 1305's doors skip that letter.
            seen(4, Some("1305A"), Some("1305")),
            seen(5, None, Some("1305")),
            // Nothing beside it is a numbered room: left unnumbered.
            seen(6, None, None),
            // Already numbered: kept.
            seen(7, Some("12"), Some("1204")),
        ];
        let got: Vec<(u64, String)> = door_numbers(&doors).into_iter().map(|(h, n, _)| (h.0, n)).collect();
        assert_eq!(got, vec![(2, "1118A".to_string()), (3, "1118B".to_string()), (1, "1204".to_string()), (5, "1305".to_string())]);
        // A room's only door whose number another door already has is lettered.
        let got = door_numbers(&[seen(1, Some("1204"), Some("1204")), seen(2, None, Some("1204"))]);
        assert_eq!(got.first().map(|x| x.1.as_str()), Some("1204A"));
    }

    /// A door serves the numbered room beside it, not the corridor (by its name) or a room
    /// named only.
    #[test]
    fn a_door_serves_its_numbered_room_not_the_corridor() {
        let shape = |label: &str| RoomShape {
            outline: vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0)],
            bounds: Bounds2::new(Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)),
            level: None,
            label: label.into(),
        };
        let (corridor, room, bath) = (shape("C1000"), shape("1417"), shape("BATH"));
        let names = |l: &str| Some(if l == "C1000" { "CORRIDOR".to_string() } else { "GUEST ROOM".to_string() });
        assert_eq!(served_room(&[&corridor, &room], names).as_deref(), Some("1417"));
        assert_eq!(served_room(&[&bath, &room], names).as_deref(), Some("1417"));
        assert_eq!(served_room(&[&bath], names), None);
    }

    /// Q6957: a room 240" by 192" inside its 6" walls; a pull station drawn 28" in from the N
    /// wall's face and a stack of three modules 15" to 22" off the W wall's face (a shop
    /// drawing's schematic stack beside a panel), every one a wall device by its legend. Each is
    /// built with its back on a face of its room, at its drawn height.
    #[test]
    fn wall_devices_drawn_in_room_air_are_set_on_their_rooms_nearest_face() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, kind: &str, mark: &str, at: (f64, f64)| {
            json!({"id": id, "kind": kind, "level": "L1", "at_ft": [at.0 / 12.0, at.1 / 12.0],
                "fields": {"symbol": v("1"), "type": v(mark), "sheet": v("X-9"), "mount": {"value": "wall", "source": "legend"}}})
        };
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "tags": [
                dev("device:L1:p", "pull_station", "P", (120.0, 192.0 - 28.0)),
                dev("device:L1:r", "fire alarm device", "R", (15.0, 100.0)),
                dev("device:L1:m", "fire alarm device", "M", (18.0, 90.0)),
                dev("device:L1:im", "fire alarm device", "IM", (22.0, 80.0)),
            ],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let n = built_wall(&mut d, (-6.0, 195.0), (246.0, 195.0), 6.0);
        let w = built_wall(&mut d, (-3.0, -6.0), (-3.0, 198.0), 6.0);
        built_wall(&mut d, (243.0, -6.0), (243.0, 198.0), 6.0);
        built_wall(&mut d, (-6.0, -3.0), (246.0, -3.0), 6.0);
        built_room(&mut d, "101", [0.0, 0.0, 240.0, 192.0]);
        let r = build_devices(&mut d, &sp);
        assert_eq!(r.built, 4, "{:#}", r.to_json());
        let sw = switches(&d);
        let get = |m: &str| sw.get(m).unwrap_or_else(|| panic!("{m} built: {sw:#?}"));
        // The pull station on the N wall's room face (y 192), the box's middle 1" in from it,
        // along the wall where it was drawn; the modules on the W wall's face (x 0).
        let (p, rm, m, im) = (get("P"), get("R"), get("M"), get("IM"));
        assert_eq!((p.0.as_str(), p.1.as_str()), (n.hex().as_str(), "0.000,-1.000"), "{sw:#?}");
        assert!(p.2.dist(Vec2::new(120.0, 193.0)) < 1e-6, "{p:?}");
        for (dv, y) in [(rm, 100.0), (m, 90.0), (im, 80.0)] {
            assert_eq!((dv.0.as_str(), dv.1.as_str()), (w.hex().as_str(), "1.000,0.000"), "{sw:#?}");
            assert!(dv.2.dist(Vec2::new(-1.0, y)) < 1e-6, "{dv:?}");
        }
    }

    /// Q6957: the cases the build left in the room's air. A room 240" by 192" inside 6" walls,
    /// beside an elevator hoistway east of it (its shared wall the room's E wall). A door holder
    /// drawn 5" off the N face (a kind no document mounts, on a wall by its type); a module whose
    /// legend says wall drawn 92" off every face (no wall within the build's 6' reach); a device of
    /// no known kind whose legend says wall drawn 50" off the E face; two relay modules drawn in the
    /// hoistway, 36" and more off its walls. Each ends with its back on a face of the room its
    /// symbol is in (the hoistway's: the face outside it, the room's), at its drawn height; one
    /// moved more than 4" from its symbol is marked unsure, its symbol's place kept beside its own,
    /// and listed.
    #[test]
    fn wall_devices_off_every_face_go_on_their_rooms_face_never_in_a_hoistway() {
        let v = |x: &str| json!({"value": x, "source": "print"});
        let dev = |id: &str, kind: &str, mark: &str, at: (f64, f64), wall: bool| {
            let mut f = json!({"symbol": v("1"), "type": v(mark), "sheet": v("X-9")});
            if wall {
                f["mount"] = json!({"value": "wall", "source": "legend"});
            }
            json!({"id": id, "kind": kind, "level": "L1", "at_ft": [at.0 / 12.0, at.1 / 12.0], "fields": f})
        };
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}],
            "circulation": [{"kind": "hoistway", "level": "L1", "name": "ELEV", "at": [290.0, 48.0], "rects": [[[246.0, 0.0], [336.0, 96.0]]]}],
            "tags": [
                dev("device:L1:dh", "door_holder", "DH", (60.0, 187.0), false),
                dev("device:L1:m", "fire alarm device", "M", (120.0, 100.0), true),
                dev("device:L1:x", "device", "X1", (190.0, 60.0), true),
                dev("device:L1:r1", "fire alarm device", "R", (290.0, 70.0), true),
                dev("device:L1:r2", "fire alarm device", "R2", (290.0, 30.0), true),
            ],
        }))
        .unwrap();
        let mut d = Drawing::new_imperial();
        let n = built_wall(&mut d, (-6.0, 195.0), (246.0, 195.0), 6.0);
        built_wall(&mut d, (-3.0, -6.0), (-3.0, 198.0), 6.0);
        let s = built_wall(&mut d, (-6.0, -3.0), (342.0, -3.0), 6.0);
        let e = built_wall(&mut d, (243.0, -6.0), (243.0, 198.0), 6.0);
        built_wall(&mut d, (246.0, 99.0), (342.0, 99.0), 6.0);
        built_wall(&mut d, (339.0, -6.0), (339.0, 102.0), 6.0);
        built_room(&mut d, "101", [0.0, 0.0, 240.0, 192.0]);
        let r = build_devices(&mut d, &sp);
        assert_eq!(r.built, 5, "{:#}", r.to_json());
        assert!(r.no_wall.is_empty(), "every wall device on a face: {:#}", r.to_json());
        let sw = switches(&d);
        let get = |m: &str| sw.get(m).unwrap_or_else(|| panic!("{m} built: {sw:#?}"));
        for (mark, wall, normal, at) in [
            ("DH", n, "0.000,-1.000", Vec2::new(60.0, 193.0)),
            ("M", n, "0.000,-1.000", Vec2::new(120.0, 193.0)),
            ("X1", e, "-1.000,0.000", Vec2::new(241.0, 60.0)),
            // Out of the hoistway onto the face of its wall in the room past it.
            ("R", e, "-1.000,0.000", Vec2::new(241.0, 70.0)),
            ("R2", e, "-1.000,0.000", Vec2::new(241.0, 30.0)),
        ] {
            let dv = get(mark);
            assert_eq!((dv.0.as_str(), dv.1.as_str()), (wall.hex().as_str(), normal), "{mark}: {sw:#?}");
            assert!(dv.2.dist(at) < 1e-6, "{mark} where it was drawn along its face: {:?} vs {at:?}", dv.2);
        }
        assert_ne!(get("R").0, s.hex());
        // Each moved more than 4" is reported; each whose symbol was not drawn against its wall
        // (the door holder's was, 5" off it) is marked unsure with how far, its symbol's place
        // kept, and listed; the rule it follows named.
        let j = r.to_json();
        assert_eq!((j["moved_off_symbol"].as_u64(), j["unsure_on_face"].as_u64()), (Some(5), Some(4)), "{j:#}");
        for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("device")) {
            let ps = props::read(&e.common.xdata);
            let txt = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
            if txt("type_mark") == "DH" {
                assert!(ps.get("position_unsure").is_none() && ps.get("design:location").is_none(), "drawn against its wall");
                continue;
            }
            assert!(txt("position_unsure").contains("from its symbol"), "{}: {}", txt("type_mark"), txt("position_unsure"));
            assert!(!txt("design:location").is_empty(), "{}: its symbol's place kept", txt("type_mark"));
            assert!(txt("correction:location").starts_with("E-WALL-DEVICE-ON-FACE"), "{}", txt("correction:location"));
        }
    }

    /// Q6957: a symbol drawn in a hoistway goes on the face of the shaft's wall outside it (the
    /// lobby past it), unless its documents put it in the shaft (a pit or top device, Q6615); the
    /// rule's words name shafts by whole words, never a lobby or machine room.
    #[test]
    fn a_symbol_in_a_hoistway_goes_on_its_lobby_face_unless_the_documents_put_it_in_the_shaft() {
        // Inches. A 6" shaft wall on x = 0 running north; the hoistway east of it, the lobby west.
        let pieces = vec![piece(1, (0.0, 0.0), (0.0, 96.0), (0.0, 120.0))];
        let lobby = vec![Vec2::new(-200.0, 0.0), Vec2::new(-3.0, 0.0), Vec2::new(-3.0, 96.0), Vec2::new(-200.0, 96.0)];
        let sides = Sides {
            rooms: vec![("l1".into(), "ELEV. LOBBY".into(), lobby.clone(), Bounds2::from_points(lobby))],
            circulation: vec![("l1".into(), "ELEV 2".into(), vec![[[3.0, 0.0], [90.0, 96.0]]])],
            shafts: vec![("l1".into(), "ELEV 2".into())],
        };
        let p = Vec2::new(20.0, 50.0);
        let st = seat_in(&pieces, "L1", p, 84.0, &[], 12.0, true, Some((&sides, None)), Within::default()).expect("seated");
        assert_eq!((st.reach, st.side_why), (Reach::Shaft, "shaft"));
        assert!(st.out.x < -0.99 && (st.centre.x + 2.0).abs() < 1e-9 && (st.centre.y - 50.0).abs() < 1e-9, "the lobby face: {:?}", st.centre);
        let pit = seat_in(&pieces, "L1", p, 84.0, &[], 12.0, true, Some((&sides, None)), Within { room: false, shaft: true }).expect("seated");
        assert!(pit.out.x > 0.99 && pit.reach == Reach::Near, "a pit device stays on the shaft's face: {:?}", pit.centre);
        let rule = on_face();
        for (name, shaft) in
            [("ELEV 2", true), ("SHAFT", true), ("ELEVATOR", true), ("ELEV. LOBBY", false), ("ELEVATION", false), ("ELEVATOR MACHINE ROOM", false)]
        {
            assert_eq!(rule.shaft_name(name), shaft, "{name}");
        }
        assert!(rule.wall_kind(&["door_holder"]) && rule.wall_kind(&["pull station"]) && !rule.wall_kind(&["luminaire"]));
    }
}
