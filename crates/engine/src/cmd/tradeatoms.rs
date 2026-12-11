//! Trade atoms (Q6162): every trade's physical pieces as model elements, as mepatoms made the
//! electrical runs: each piece one element with its properties, its 3D body, what it connects to
//! and where what it is came from, counted in the model's index (`atoms/index.json`), so
//! `bim.count {trade, kind}` answers how many studs, sheets or cubic yards there are with a
//! lookup, never an estimate formula.
//!
//! - **Concrete** (`floors`): each pour (the spec's slabs, footings, beams, pads; else the
//!   lowest level's slab on grade under the built floor) with its volume, thickness, mix and
//!   pour; inside it its reinforcement as pieces (bars cut to stock with their laps, welded wire
//!   sheets with their laps, post-tensioning tendons with their anchors, chairs) and the vapor
//!   barrier under it; the conduit and pipe pieces that cross it are linked to it.
//! - **Framing** (`walls`, `floors`): studs at their spacing per wall type (king and jack studs
//!   at openings, cripples over and under them), plates or tracks top and bottom cut to stock,
//!   headers, fire blocking, backing behind the devices, casework and accessories that need it,
//!   sheathing panels; the shear walls the framing plans tag (`shear`), with their schedule's
//!   panels, stud packs, hold-downs and sill fasteners; floor joists, rim and subfloor panels and roof trusses where the
//!   documents give the floor and roof framing.
//! - **Masonry**: a wall type's block courses.
//! - **Drywall**: each sheet of each layer on each face, laid out over the wall's face with the
//!   openings taken out; corner bead at outside corners and free ends, tape by the joints the
//!   layout makes, joint compound and screws by their rules; ceilings the same.
//! - **Insulation**: a batt in each stud bay (its R-value by the cavity), boards by the sheet.
//! - **Cladding** (`walls::cladding`): each exterior finish layer of a wall type over its face's
//!   net area: stucco by the panel between its control joints with its lath, weather barrier,
//!   screed, casing beads and corner aids; siding by the course; panels and EIFS boards by the
//!   sheet; masonry veneer by the course with its ties (the masonry trade's); any other finish
//!   layer by area. What a layer implies (the lath and barrier stucco needs) is laid in by rule
//!   and marked inferred unless the assembly lists it itself.
//! - **Firestopping** (`openings`): one system at each place a pipe, duct, conduit or cable
//!   piece passes through a fire-rated wall.
//! - **Finishes** (`rooms`): paint per surface and coat, flooring per room by its finish (pieces
//!   by the product's size when the documents give it), base by length, ceiling tiles and grid.
//! - **Openings** (`openings`): each door's frame and hardware set, each window (doors and
//!   windows are counted as themselves).
//! - **Specialties** (`rooms`): toilet accessories in the rooms their submittal names, casework.
//!
//! What each piece is comes from the documents first: the wall type's layers (the partition
//! legend), the submittals and specification sections `bim.atoms.docs` reads into the building
//! spec (`trades.facts`); else the trade rules (`tradeatoms.json`: stud spacing, sheet sizes,
//! laps, chair spacing… each with its source; waste values are factors that never change a
//! count). A project overrides any rule with project rules (`custom/trade:<section>.<key>`,
//! `stud_layout/<wall type>`, `joist_layout/general`).
//!
//! The pieces live on their own layers (`3D-Atoms-<Trade>`), created off: they sit inside their
//! walls and slabs, and the shell stays the view until a person turns a trade's layer on.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Common, Drawing, EntityKind, Handle, Mesh, RawTag, Space};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::BuildingSpec;
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

mod assemblies;
mod bearings;
mod ceilboard;
pub(crate) mod corners;
pub(crate) mod details;
mod docs;
mod finishcolour;
mod finishfollow;
mod firestopfollow;
mod floors;
pub(crate) mod headers;
pub(crate) use floors::{clip_box, floor_top, roof_spans};
pub(crate) use layout::sawn;
mod layout;
pub(crate) mod mountblock;
mod openings;
mod rooms;
mod scope;
pub(crate) mod sections;
pub(crate) mod shear;
mod stairframe;
mod standin;
mod wallfollow;
use wallfollow::Relay;
pub(crate) mod wallnotes;
mod wallpacks;
mod walls;

/// The rule a stair's framing is laid by from a floor's framing layout (Q6864).
pub(crate) const STAIR_FRAMING_RULE: &str = stairframe::RULE;

pub(crate) use bearings::{Detail as GirderDetail, detail_of as girder_bearing_detail, store_detail as store_girder_bearing_detail};
pub(crate) use docs::{Fact, slab_note_facts, store_scheduled};
pub(crate) use finishfollow::{after_command as finishes_after_command, follow as finishes_follow};
pub(crate) use firestopfollow::{
    Look as FirestopLook, after_command as firestops_after_command, after_step as firestops_after_step, follow_changed as firestops_follow_changed,
    seen_after_command as firestops_seen_after_command, steps_reset as firestops_steps_reset,
};
pub(crate) use wallfollow::{after_command as wall_pieces_after_command, follow as wall_pieces_follow};
pub(crate) use wallpacks::{sheet_facts as wall_pack_facts, store as store_wall_packs};
pub(crate) use walls::recut::{
    after_command as openings_after_command, follow as openings_follow, layout_mesh as wall_layout_mesh, layout_view as wall_layout_view,
    same_to_layout as wall_same_to_layout,
};
pub(crate) use walls::{jambs_of, off_jambs, studs_of};

/// The rules data.
const RULES: &str = include_str!("tradeatoms.json");
/// The trades, in the order a report lists them.
pub(crate) const TRADES: &[&str] =
    &["concrete", "framing", "connectors", "masonry", "drywall", "insulation", "cladding", "firestopping", "finishes", "openings", "specialties"];
/// Most pieces one build makes, elements looked at (hostile models).
const MAX_PIECES: usize = 1_500_000;
const MAX_ELEMENTS: usize = 2_000_000;
/// Most boxes one piece's body has.
const MAX_BLOCKS: usize = 64;
/// The layers the pieces go on.
const LAYER_PREFIX: &str = "3D-Atoms-";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("bim.atoms.build", "Lay Out Trade Pieces", run_build).long()
            .params("{trades?: [concrete|framing|connectors|masonry|drywall|insulation|cladding|firestopping|finishes|openings|specialties] (default all; framing and connectors are built together), elements?: [handle] (the walls, ceilings, floors, rooms, doors whose pieces to lay out), rooms?: [number, name or room handle], levels?: [level], surface?: walls|ceilings|floors|roofs|openings (wall faces: walls)} → {pieces, byTrade: {trade: {kind: n}}, ms, notes, indexRows, shear_walls: [{level, from (the level whose plans tagged the lines it carries up), lines, tagged_ft, sheathed_ft, panels, holdowns, holdowns_tagged, stud_packs, pack_studs, sill_fasteners, lines_detail: [{mark, sheet, from, to, length_ft, walls, holdowns: [{at, by (its tag's mark, or rule)}]}]}] (null: the documents tag no shear wall)}: the built model's walls, floors, ceilings, rooms, doors and windows laid out again as their trades' pieces (model.build does this itself); the pieces of the trades named are replaced, the count index rebuilt. With a scope (elements, rooms, levels, surface; each narrows the others) only the pieces in it are replaced and every other piece and its edits stay: the answer adds {scope, laid, removed, kept (the trades' pieces outside the scope, untouched), keptHandMade, removedByTrade, bySurface: {surface: {removed, laid}}, byLevel: {level: {removed, laid}}, reconnected (links to kept pieces)}"),
        CommandSpec::new("bim.walls.recut", "Re-cut Wall Openings", walls::recut::run)
            .params("{handles?: [wall or parapet handle] (default: the selection; none selected: every built wall and parapet)} → {walls (looked at), recut (walls whose body changed), opened (openings cut that were not there as they stand), closed (holes filled: no door, window or thing set through stands in them), through: {opened, closed} (of those, the cuts of things set through the walls), skipped: [{wall, why}], rule, through_rule}: each wall's body cut again from the doors and windows standing in it now (each to its outline as it stands, a door from the floor) and from the things set through it (Q6989: a through-wall unit's sleeve, a louver, a vent, a scupper: an element made to pass through a wall, named by the trade rules' openings.through_wall_words and of no part openings.through_wall_not lists, whose body passes through the wall's whole thickness within openings.through_wall_face_in of both faces (anything else through a wall is a clash); cut on every line of a wall's or parapet's body, kept on the wall as through_openings, and kept when the other openings are cut again; the wall's pieces and finishes are not laid again for them); holes nothing stands in stay (a cased opening). Every command that adds, moves, scales, rotates, resizes or erases a door, window or thing set through a wall does this for its walls itself (Q6960)"),
        CommandSpec::new("bim.atoms.report", "Trade Pieces Report", run_report)
            .params("{level?, trade?, group_by?: kind|item (default kind)} → {levels: [{level, trades: [{trade, rows: [{kind, item?, count, pieces?, length_ft, area_sf?, volume_cf?, volume_cy?, weight_lb?}], waste_factor?}]}], totals: {trade: {kind: {count, pieces?, length_ft, area_sf?, volume_cy?, weight_lb?, with_waste?: {pieces, area_sf?, volume_cy?}}}}, compare: [{what, documents, source, model, model_query, difference_pct?}], answer_ms: {query: ms}, rules_from: {documents, defaults, project}}: per level and trade the pieces and their totals from the count index, beside the quantities the documents give")
            .noundo(),
        CommandSpec::new("bim.atoms.rules", "Trade Piece Rules", run_rules)
            .params("{section?: framing|drywall|insulation|cladding|masonry|concrete|finishes|firestopping|openings|specialties} → {rules: {section: {key: {value, source}}}, facts: [{trade, key, value, source}], how_to_override}: the trade rules the layouts use, each value with where it came from (the documents, a project rule, the defaults)")
            .noundo(),
        CommandSpec::new("bim.atoms.docs", "Read Trade Documents", run_docs).params(
            "{paths: [file or folder] or one path (submittals, specification sections; PDF or text), store?: bool (default true: add the facts to the ones the building spec keeps for the layouts; a fact read replaces only a kept one of the same key and scope, and a document read again its own earlier facts), replace?: bool (default false: true clears every kept fact first), show_text?: characters (each file's text as it was read, up to this many: to check a document that gave nothing)} → {files: [{file, facts, trades, text?}], facts: [{trade, key, value, number?, source, quote}], by_trade: {trade: n}, unread: [{file, why}], stored, kept?: n (the facts the spec keeps now)}: what the trades' documents say that the pieces are laid out from: concrete mixes and strengths, slab thickness, post-tensioning strand, tendon and chair spacing, vapor barrier, joist and truss spacing, depth and listed quantities, insulation R-values, paint coats, flooring sizes, finish level, door hardware sets and their doors, toilet accessories and their quantities",
        ),
    ]
}

// ─── Rules ───────────────────────────────────────────────────────────────────

/// The trade rules in force: the data, the documents' facts over it, the project's rules over
/// both, each value's source beside it (`<key>_source`).
#[derive(Clone, Debug)]
pub(crate) struct Rules {
    v: Value,
    /// What set each overridden path: `documents` or `project`.
    from: BTreeMap<String, &'static str>,
    pub facts: Vec<Fact>,
    /// The project's stud spacing per wall type (`stud_layout/<wall type>`), inches and why.
    pub stud_by_type: BTreeMap<String, (f64, String)>,
    /// The headers the structural documents give (Q6741): their schedule and the details.
    pub headers: headers::Docs,
    /// The structural sections' typical framing details (Q6789).
    pub sections: sections::Docs,
    /// The shear walls the structural documents give (Q6790): their schedule and the plans' tags.
    pub shear: shear::Docs,
    /// The layer values the legends and typical details state (Q6780).
    pub layer_docs: details::LayerDocs,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            v: serde_json::from_str(RULES).unwrap_or(Value::Null),
            from: BTreeMap::new(),
            facts: Vec::new(),
            stud_by_type: BTreeMap::new(),
            headers: headers::Docs::default(),
            sections: sections::Docs::default(),
            shear: shear::Docs::default(),
            layer_docs: details::LayerDocs::default(),
        }
    }
}

/// The words of the toilet accessory kinds the shipped rules know (`specialties.accessory_kinds`),
/// for a reader sorting a schedule's rows by trade (Q6798).
pub(crate) fn accessory_words() -> Vec<String> {
    rooms::accessory_words(&Rules::default())
}

/// A rule value given as text: JSON when it reads as JSON (a number, a list), else the text.
fn rule_value(text: &str) -> Value {
    serde_json::from_str::<Value>(text.trim()).ok().filter(|v| !v.is_object()).unwrap_or_else(|| Value::String(text.trim().to_string()))
}

impl Rules {
    /// The rules for a drawing: the data, its spec's documents and its project rules.
    pub(crate) fn of(d: &Drawing, sp: &BuildingSpec) -> Rules {
        let mut r = Rules {
            facts: docs::facts_of(sp),
            headers: headers::Docs::of(sp),
            sections: sections::Docs::of(sp),
            shear: shear::Docs::of(sp),
            layer_docs: details::LayerDocs::of(sp),
            ..Rules::default()
        };
        let from_plans = docs::roof_plan_facts(sp, &r.facts);
        r.facts.extend(from_plans);
        let floors = docs::floor_plan_facts(sp, &r.facts);
        r.facts.extend(floors);
        let slab = docs::slab_notes_facts(sp, &r.facts);
        r.facts.extend(slab);
        // The documents' facts that are rule values (a fact kept to one level is that level's
        // only: the layout asks for it by level).
        for f in r.facts.clone() {
            if docs::scope_level(&f).is_some() {
                continue;
            }
            if let Some(path) = docs::rule_path(&f.key)
                && let Some(n) = f.number
            {
                r.set(path, json!(n), &format!("{} ({})", f.source, f.quote.chars().take(80).collect::<String>()), "documents");
            }
        }
        // The spec's own trade rules (a project's, written into the spec).
        if let Some(obj) = sp.trades.get("rules").and_then(Value::as_object) {
            for (path, v) in obj.iter().take(500) {
                r.set(path, v.clone(), "the building spec's trade rules", "project");
            }
        }
        use cadaddy_doc::projrules::RuleDomain;
        for e in d.project_rules.list(Some(RuleDomain::Custom)).into_iter().take(500) {
            if let Some(path) = e.key.strip_prefix("trade:") {
                let v = e.active.value.clone();
                r.set(path, rule_value(&v), &format!("project rule custom/{}: {v}", e.key), "project");
            }
        }
        for e in d.project_rules.list(Some(RuleDomain::StudLayout)).into_iter().take(500) {
            let v = e.active.value.clone();
            if e.key != "general"
                && let Some(n) = lead_num(&v)
            {
                r.stud_by_type.insert(e.key.to_ascii_uppercase(), (n, format!("project rule stud_layout/{}: {v}", e.key)));
            }
        }
        if let Some(e) = d.project_rules.get(RuleDomain::StudLayout, "general") {
            let v = e.active.value.clone();
            if let Some(n) = lead_num(&v) {
                r.set("framing.stud_spacing_in", json!(n), &format!("project rule stud_layout/general: {v}"), "project");
            }
        }
        if let Some(e) = d.project_rules.get(RuleDomain::JoistLayout, "general") {
            let v = e.active.value.clone();
            if let Some(n) = lead_num(&v) {
                r.set("framing.joist_spacing_in", json!(n), &format!("project rule joist_layout/general: {v}"), "project");
            }
        }
        r
    }

    /// Set `path` (`section.key`) to `v`, its source `why`.
    fn set(&mut self, path: &str, v: Value, why: &str, from: &'static str) {
        let Some((section, key)) = path.split_once('.') else { return };
        if key.ends_with("_source") || section.len() > 40 || key.len() > 80 {
            return;
        }
        if !self.v.get(section).is_some_and(Value::is_object) {
            if let Some(o) = self.v.as_object_mut() {
                o.insert(section.to_string(), json!({}));
            } else {
                return;
            }
        }
        if let Some(o) = self.v.get_mut(section).and_then(Value::as_object_mut) {
            o.insert(key.to_string(), v);
            o.insert(format!("{key}_source"), json!(why));
            self.from.insert(path.to_string(), from);
        }
    }

    pub(crate) fn get(&self, path: &str) -> Option<&Value> {
        let (section, key) = path.split_once('.')?;
        self.v.get(section)?.get(key)
    }

    pub(crate) fn num(&self, path: &str, fallback: f64) -> f64 {
        self.get(path).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(fallback)
    }

    pub(crate) fn text(&self, path: &str) -> String {
        self.get(path).and_then(Value::as_str).unwrap_or_default().to_string()
    }

    pub(crate) fn list(&self, path: &str) -> Vec<Value> {
        self.get(path).and_then(Value::as_array).cloned().unwrap_or_default()
    }

    /// Numbers of a list (`[8, 9, 10, 12]`).
    pub(crate) fn nums(&self, path: &str) -> Vec<f64> {
        self.list(path).iter().filter_map(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).take(64).collect()
    }

    /// Words of a list, upper case.
    pub(crate) fn words(&self, path: &str) -> Vec<String> {
        self.list(path).iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(64).collect()
    }

    /// Where `path`'s value came from: its own `_source`, else the nearest shorter key's
    /// (`stud_spacing_in` → `stud_spacing_source`), else the section's defaults.
    pub(crate) fn source_text(&self, path: &str) -> String {
        let Some((section, key)) = path.split_once('.') else { return "trade rules".into() };
        let sec = self.v.get(section);
        let mut k = key.to_string();
        loop {
            if let Some(t) = sec.and_then(|s| s.get(format!("{k}_source"))).and_then(Value::as_str) {
                return t.to_string();
            }
            match k.rfind('_') {
                Some(i) => k.truncate(i),
                None => {
                    // The section's own source, else the defaults'.
                    return sec
                        .and_then(|s| s.get("source"))
                        .and_then(Value::as_str)
                        .map_or_else(|| format!("company default (trade rules, {section})"), str::to_string);
                }
            }
        }
    }

    /// `path`'s source as a property source: a document's, a project rule, a code citation or a
    /// company default.
    pub(crate) fn source(&self, path: &str) -> Source {
        let text = self.source_text(path);
        match self.from.get(path).copied() {
            Some("documents") => Source::from_doc(doc_kind(&text), &text),
            Some(_) => Source::from_doc(SourceKind::Rule, &text),
            None => super::mepatoms::rule_source(&text),
        }
    }

    /// What set `path`'s value: `documents` or `project`; None for the data's default.
    pub(crate) fn origin(&self, path: &str) -> Option<&'static str> {
        self.from.get(path).copied()
    }

    /// Whether `path`'s value is the data's default (not the documents' or the project's).
    pub(crate) fn is_default(&self, path: &str) -> bool {
        !self.from.contains_key(path)
    }

    /// The first fact of `key`, if the documents give it.
    pub(crate) fn fact(&self, key: &str) -> Option<&Fact> {
        self.facts.iter().find(|f| f.key == key)
    }

    pub(crate) fn facts_of(&self, key: &str) -> impl Iterator<Item = &Fact> {
        self.facts.iter().filter(move |f| f.key == key)
    }
}

/// The kind of document a source text names: a submittal, a specification section, else a print.
pub(crate) fn doc_kind(text: &str) -> SourceKind {
    let up = text.to_ascii_uppercase();
    if up.contains("SUBMITTAL") {
        SourceKind::Submittal
    } else if up.contains("SPEC") || up.contains("SECTION") {
        SourceKind::Spec
    } else {
        SourceKind::Print
    }
}

/// Whether a trade asked for (`framing`, `Drywall`, `drywall pieces`) is `have`.
pub(crate) fn trade_eq(want: &str, have: &str) -> bool {
    let w = want.trim().to_ascii_lowercase();
    let w = match w.as_str() {
        "structure" | "structural" | "reinforcement" | "rebar" | "pt" => "concrete",
        "gypsum" | "gyp" | "board" | "sheetrock" => "drywall",
        "studs" | "carpentry" | "rough carpentry" | "wood" => "framing",
        "cmu" | "block" | "brick" | "veneer" => "masonry",
        "stucco" | "plaster" | "lath" | "siding" | "eifs" | "exterior finish" | "weather barrier" | "wrb" => "cladding",
        "firestop" => "firestopping",
        "paint" | "flooring" | "finish" => "finishes",
        "doors" | "windows" | "hardware" => "openings",
        "accessories" | "toilet accessories" | "casework" => "specialties",
        x => x,
    };
    w == have.trim().to_ascii_lowercase()
}

// ─── Pieces ──────────────────────────────────────────────────────────────────

/// A box body: centreline `a`–`b` in plan, `t` across it, from `z0` up to `z1` (sheet units).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Block {
    pub a: Vec2,
    pub b: Vec2,
    pub t: f64,
    pub z0: f64,
    pub z1: f64,
}

impl Block {
    pub(crate) fn new(a: Vec2, b: Vec2, t: f64, z0: f64, z1: f64) -> Block {
        Block { a, b, t, z0, z1 }
    }
    fn ok(&self) -> bool {
        self.a.is_finite()
            && self.b.is_finite()
            && self.t.is_finite()
            && self.z0.is_finite()
            && self.z1.is_finite()
            && self.t > 0.0
            && self.z1 > self.z0
    }
}

/// One piece of a trade as a layout makes it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Piece {
    pub trade: &'static str,
    pub kind: &'static str,
    /// What it is bought as (`5/8" Type X gypsum board 4x10`).
    pub item: String,
    /// Its type or material (`Type X`, `steel 20 ga`, `4000 psi`).
    pub ty: String,
    /// Its size as text (`5/8"`, `3 5/8"`, `#4`).
    pub size: String,
    pub level: String,
    pub room: String,
    /// The element it is part of (a wall, a slab, a room, a door).
    pub host: Option<Handle>,
    pub length_ft: f64,
    pub area_sf: f64,
    pub volume_cf: f64,
    pub weight_lb: f64,
    /// Pieces it stands for (0: one).
    pub qty: f64,
    pub blocks: Vec<Block>,
    /// More properties with their sources.
    pub extra: Vec<(&'static str, String, Source)>,
    /// Where what it is came from (the wall type, the submittal, a rule).
    pub source: Source,
    /// Other pieces of the same layout it connects to (their indices).
    pub links: Vec<usize>,
    /// Elements it connects to (a host's neighbours, a penetrating pipe).
    pub touches: Vec<Handle>,
    /// Laid in by a rule where no document lists it: the rule (its provenance is inferred).
    pub inferred: Option<String>,
    /// Laid out from a document's note by a rule (a framing plan's `2X8 @ 16" O.C.` over an
    /// area): the note and the rule (its provenance is derived). `inferred` wins when both are set.
    pub derived: Option<String>,
    /// A body that is not boxes (a slab's outline, a room's floor).
    pub custom: Option<Mesh>,
    /// The stacking move of the level it was laid on, for a piece with no host laid in a model
    /// already stacked (a riser's floor firestop): recorded as its host's would be.
    pub stacked: Option<Vec2>,
    /// Its render colour and where it came from (a finish's, Q6980); None: its layer's.
    pub colour: Option<([u8; 3], Source)>,
}

impl Piece {
    pub(crate) fn new(trade: &'static str, kind: &'static str, item: impl Into<String>, level: &str, source: Source) -> Piece {
        Piece { trade, kind, item: item.into(), level: level.to_string(), source, ..Piece::default() }
    }
    pub(crate) fn with(mut self, key: &'static str, value: impl Into<String>, source: Source) -> Piece {
        self.extra.push((key, value.into(), source));
        self
    }
    pub(crate) fn computed(self, key: &'static str, value: impl Into<String>) -> Piece {
        self.with(key, value, Source::computed())
    }
}

/// Pieces an automatic follow-up lays, put in one order whatever order they were found in
/// (Q6824): by host, the elements they touch, level, body position, trade, kind and item. Handles
/// are handed out in the batch's order, so a command file replayed on the same model gives the
/// same pieces the same handles (crossings found through a hash set came in a different order in
/// every process). Pieces linked to each other by index keep the order they have.
pub(crate) fn in_fixed_order(pieces: &mut [Piece]) {
    if pieces.iter().any(|p| !p.links.is_empty()) {
        return;
    }
    let touches = |p: &Piece| {
        let mut t = p.touches.clone();
        t.sort_unstable();
        t
    };
    let body = |p: &Piece| p.blocks.first().map(|b| [b.a.x, b.a.y, b.b.x, b.b.y, b.z0, b.z1, b.t]);
    let by_body = |a: Option<[f64; 7]>, b: Option<[f64; 7]>| match (a, b) {
        (Some(a), Some(b)) => a.iter().zip(&b).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal),
        (a, b) => a.is_some().cmp(&b.is_some()),
    };
    pieces.sort_by(|a, b| {
        a.host
            .cmp(&b.host)
            .then_with(|| touches(a).cmp(&touches(b)))
            .then_with(|| a.level.cmp(&b.level))
            .then_with(|| by_body(body(a), body(b)))
            .then_with(|| a.trade.cmp(b.trade))
            .then_with(|| a.kind.cmp(b.kind))
            .then_with(|| a.item.cmp(&b.item))
    });
}

/// The pieces of one build, in order.
#[derive(Default)]
pub(crate) struct Batch {
    pub pieces: Vec<Piece>,
    pub notes: Vec<String>,
    /// Trades left out (with why), for the report.
    pub missing: BTreeMap<String, String>,
    /// Counts a layout keeps for its notes (what it moved or framed, and why).
    pub tally: BTreeMap<String, usize>,
    /// What the layouts checked, for the report (`wallTops`: the walls' framing under the floor
    /// and roof framing, Q6768).
    pub checks: BTreeMap<String, Value>,
    /// The walls the stud layout framed, for the blocking behind what hangs on them (Q6937).
    framed: Vec<walls::FramedWall>,
}

impl Batch {
    /// Add a piece; its index (pieces past the cap are dropped and say so once).
    pub(crate) fn push(&mut self, p: Piece) -> usize {
        if self.pieces.len() >= MAX_PIECES {
            if self.pieces.len() == MAX_PIECES {
                self.notes.push(format!("stopped at {MAX_PIECES} pieces (the cap)"));
            }
            return usize::MAX;
        }
        self.pieces.push(p);
        self.pieces.len() - 1
    }
    pub(crate) fn link(&mut self, a: usize, b: usize) {
        if a == b || a == usize::MAX || b == usize::MAX {
            return;
        }
        if let Some(p) = self.pieces.get_mut(a)
            && p.links.len() < 64
        {
            p.links.push(b);
        }
        if let Some(p) = self.pieces.get_mut(b)
            && p.links.len() < 64
        {
            p.links.push(a);
        }
    }
}

/// A number as stored: up to 4 decimals, no trailing zeros.
pub(crate) fn num_text(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let t = format!("{v:.4}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t.is_empty() || t == "-0" { "0".into() } else { t.to_string() }
}

/// Inches as a builder writes them: `5/8"`, `3 1/2"`, `12"`.
pub(crate) fn inches_text(v: f64) -> String {
    if !(v.is_finite() && v > 0.0) {
        return String::new();
    }
    let e = (v * 16.0).round() as i64;
    let (w, r) = (e / 16, e % 16);
    let g = gcd(r, 16);
    let frac = if r == 0 { String::new() } else { format!("{}/{}", r / g, 16 / g) };
    match (w, frac.is_empty()) {
        (0, false) => format!("{frac}\""),
        (w, true) => format!("{w}\""),
        (w, false) => format!("{w} {frac}\""),
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.max(1) } else { gcd(b, a % b) }
}

/// The trade's layer.
fn layer_of(trade: &str) -> String {
    let mut c = trade.chars();
    let title: String = c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default();
    format!("{LAYER_PREFIX}{title}")
}

fn trade_color(trade: &str) -> u8 {
    match trade {
        "concrete" => 8,
        "framing" => 42,
        "connectors" => 140,
        "masonry" => 22,
        "drywall" => 254,
        "insulation" => 50,
        "cladding" => 32,
        "firestopping" => 1,
        "finishes" => 151,
        "openings" => 130,
        _ => 200,
    }
}

/// A piece's body (sheet units).
fn body(p: &Piece) -> Mesh {
    if let Some(m) = p.custom.as_ref().filter(|m| !m.faces.is_empty() && m.vertices.iter().all(|v| v.is_finite())) {
        // A body shaped by its builder (a floor finish over its room): the seams inside its flat
        // surfaces (a straight run of its outline in pieces, a triangulated top) don't draw.
        return super::bspec::seamless(m.clone());
    }
    let mut m = super::wallgen::empty_mesh();
    for b in p.blocks.iter().filter(|b| b.ok()).take(MAX_BLOCKS) {
        if b.a.dist(b.b) > 1e-9 {
            super::wallgen::add_box(&mut m, b.a, b.b, b.t, b.z0, b.z1);
        }
    }
    m
}

/// What `emit` made: elements by trade and kind.
pub(crate) struct Emitted {
    pub by_trade: BTreeMap<&'static str, BTreeMap<&'static str, usize>>,
    /// The elements made, in the batch's order.
    pub made: Vec<Handle>,
    /// Each piece's element, by its index in the batch (None: it made none).
    pub each: Vec<Option<Handle>>,
}

/// The batch's pieces into the model, each an element on its trade's layer (created off) with
/// its properties, then what each connects to by handle.
pub(crate) fn emit(d: &mut Drawing, batch: &Batch) -> Emitted {
    let mut by_trade: BTreeMap<&'static str, BTreeMap<&'static str, usize>> = BTreeMap::new();
    let mut handles: Vec<Option<Handle>> = Vec::with_capacity(batch.pieces.len());
    let t = |code: i32, v: String| RawTag { code, value: v.chars().take(250).collect() };
    for p in &batch.pieces {
        let mesh = body(p);
        if mesh.faces.is_empty() {
            handles.push(None);
            continue;
        }
        let layer = layer_of(p.trade);
        if d.layer(&layer).is_none() {
            d.layers.push(cadaddy_doc::Layer {
                name: layer.as_str().into(),
                color: cadaddy_doc::color::Color::Index(trade_color(p.trade)),
                on: false,
                ..cadaddy_doc::Layer::default()
            });
        }
        // Its source: its host's (the plan object the wall or slab was built from), the same
        // from build to build.
        let source = p.host.and_then(|h| d.model.get(h)).and_then(|e| host_tag(e).map(str::to_string)).unwrap_or_else(|| Handle(0).hex());
        let tags = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, "atom".into()),
            t(1000, p.level.clone()),
            t(1000, source),
            t(1000, format!("trade:{}", p.trade)),
            t(1000, format!("part:atom:{}", p.kind)),
            t(1000, format!("type:{}", p.item)),
            t(1000, format!("size:{}", p.size)),
        ];
        let mut tags = tags;
        // Laid out over its host as built (stacked): the host's stacking move with it, so a view
        // or export that stacks the levels never moves the piece twice (Q6689).
        let stacked = p
            .stacked
            .or_else(|| p.host.and_then(|h| d.model.get(h)).map(|e| super::bspec::stacked_by(e)))
            .filter(|o| o.is_finite() && o.len() > 1e-9);
        if let Some(o) = stacked {
            tags.push(t(1000, format!("{}:{},{}", super::bspec::STACKED, o.x, o.y)));
        }
        if let Some(basis) = &p.inferred {
            tags.extend(super::provenance::tags(cadaddy_walk3d::Made::Inferred, basis));
        } else if let Some(basis) = &p.derived {
            tags.extend(super::provenance::tags(cadaddy_walk3d::Made::Derived, basis));
        }
        let ps = piece_props(p);
        let xdata = props::write(&tags, &ps);
        // Its own colour where it has one (a finish's, Q6980), else its layer's.
        let color = p
            .colour
            .as_ref()
            .map_or(cadaddy_doc::color::Color::ByLayer, |(c, _)| cadaddy_doc::color::Color::True(cadaddy_color::Rgb(c[0], c[1], c[2])));
        match d.add(&Space::Model, Common { layer: layer.into(), color, xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(mesh)) {
            Ok(h) => {
                *by_trade.entry(p.trade).or_default().entry(p.kind).or_default() += 1;
                handles.push(Some(h));
            }
            Err(_) => handles.push(None),
        }
    }
    // What each piece connects to, by handle (both ways for pieces of the batch).
    for (i, p) in batch.pieces.iter().enumerate() {
        if p.links.is_empty() && p.touches.is_empty() {
            continue;
        }
        let Some(h) = handles.get(i).copied().flatten() else { continue };
        let mut cn: Vec<Handle> = p.links.iter().filter_map(|j| handles.get(*j).copied().flatten()).collect();
        cn.extend(p.touches.iter().copied());
        cn.sort_unstable();
        cn.dedup();
        cn.truncate(64);
        if cn.is_empty() {
            continue;
        }
        let text = cn.iter().map(|h| h.hex()).collect::<Vec<_>>().join(",");
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set(key::CONNECTS, Prop::new(text, Source::computed()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
    Emitted { by_trade, made: handles.iter().copied().flatten().collect(), each: handles }
}

/// A piece's properties.
fn piece_props(p: &Piece) -> Props {
    let mut ps = Props::default();
    let c = Source::computed;
    ps.set(super::mepatoms::ATOM_KEY, Prop::new(p.kind, c()));
    ps.set("trade", Prop::new(p.trade, c()));
    ps.set("item", Prop::new(p.item.clone(), p.source.clone()));
    if !p.ty.is_empty() {
        ps.set("type", Prop::new(p.ty.clone(), p.source.clone()));
    }
    if !p.size.is_empty() {
        ps.set("size", Prop::new(p.size.clone(), p.source.clone()));
    }
    for (k, v, unit) in
        [("length_ft", p.length_ft, "ft"), ("area_sf", p.area_sf, "sf"), ("volume_cf", p.volume_cf, "cf"), ("weight_lb", p.weight_lb, "lb")]
    {
        if v > 0.0 && v.is_finite() {
            ps.set(k, Prop::new(num_text(v), c()).with_unit(unit));
        }
    }
    if p.volume_cf > 0.0 && p.volume_cf.is_finite() {
        ps.set("volume_cy", Prop::new(num_text(p.volume_cf / 27.0), c()).with_unit("cy"));
    }
    if p.qty > 0.0 && p.qty.is_finite() && (p.qty - 1.0).abs() > 1e-9 {
        ps.set("qty", Prop::new(num_text(p.qty), c()));
    }
    if let Some((rgb, src)) = &p.colour {
        ps.set(finishcolour::PROP, Prop::new(finishcolour::hex(*rgb), src.clone()));
    }
    if !p.room.is_empty() {
        ps.set(key::ROOM, Prop::new(p.room.clone(), c()));
    }
    if let Some(h) = p.host {
        let mut host = Prop::new(h.hex(), c());
        host.note = Some("the element it is part of".into());
        ps.set(key::HOST, host);
    }
    if let Some(doc) = p.source.doc.as_deref() {
        ps.set("source_rule", Prop::new(doc, p.source.clone()));
    }
    for (k, v, s) in p.extra.iter().take(48) {
        ps.set(k, Prop::new(v.clone(), s.clone()));
    }
    ps
}

/// Whether an element is a trade piece (a building trade's atom, not an electrical run's).
pub(crate) fn is_trade_piece(e: &cadaddy_doc::Entity) -> bool {
    super::wallgen::made_as(e).as_deref() == Some("atom")
}

/// The trade a trade piece belongs to.
pub(crate) fn trade_of(e: &cadaddy_doc::Entity) -> Option<String> {
    super::bimlook::made_tag(e, "trade").map(str::to_string)
}

/// Remove the trade pieces (of the trades given, or all); how many.
pub(crate) fn remove(d: &mut Drawing, trades: Option<&BTreeSet<String>>) -> usize {
    let hs: Vec<Handle> = d
        .model
        .iter()
        // A piece placed or copied by hand is no layout's (Q6686): every build keeps it.
        .filter(|e| is_trade_piece(e) && !super::overrides::hand_made(e))
        .filter(|e| trades.is_none_or(|t| trade_of(e).is_some_and(|x| t.contains(&x))))
        .map(|e| e.handle)
        .take(MAX_ELEMENTS)
        .collect();
    for h in &hs {
        d.model.remove(*h);
    }
    hs.len()
}

/// The source handle a built element's tag names (the WALLGEN tag's fourth).
fn host_tag(e: &cadaddy_doc::Entity) -> Option<&str> {
    let x = &e.common.xdata;
    let at = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP))?;
    x.get(at + 3).filter(|t| t.code == 1000).map(|t| t.value.as_str())
}

/// Trim the list `key` of an answer until the answer fits an agent's answer size.
fn fit(out: &mut Value, key: &str) {
    let max = super::agentready::ANSWER_MAX.saturating_sub(500);
    let mut n = out.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let total = n;
    while n > 0 && out.to_string().len() > max {
        n = n * 3 / 4;
        if let Some(a) = out.get_mut(key).and_then(Value::as_array_mut) {
            a.truncate(n);
        }
    }
    if n < total {
        out[format!("{key}_shown")] = json!(n);
        out[format!("{key}_total")] = json!(total);
    }
}

/// Remove the pieces whose host is one of `gone` (merged copies the identity pass deleted): a
/// deleted wall's studs and sheets go with it. How many.
pub(crate) fn drop_hosted(d: &mut Drawing, gone: &[Handle]) -> usize {
    if gone.is_empty() {
        return 0;
    }
    let gone: BTreeSet<String> = gone.iter().map(|h| h.hex()).collect();
    let hs: Vec<Handle> = d
        .model
        .iter()
        .filter(|e| is_trade_piece(e))
        .filter(|e| props::read(&e.common.xdata).get(key::HOST).is_some_and(|h| gone.contains(h.text().trim())))
        .map(|e| e.handle)
        .take(MAX_ELEMENTS)
        .collect();
    for h in &hs {
        d.model.remove(*h);
    }
    if !hs.is_empty() {
        super::mepatoms::reindex(d);
    }
    hs.len()
}

// ─── The build ───────────────────────────────────────────────────────────────

/// Drawing units per foot of a spec.
pub(crate) fn upf_of(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

/// Lay out the trades' pieces of the built model (`model.build` calls it after the MEP atoms);
/// the counts. `only`: the trades to lay out (none: all).
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec, only: Option<&BTreeSet<String>>) -> Value {
    let started = web_time::Instant::now();
    let rules = Rules::of(d, sp);
    let (batch, shear_walls) = lay(d, sp, &rules, only);
    let emitted = emit(d, &batch);
    // An open stringer stair whose stringers a framing layout laid gives up its own (Q6923).
    let stairs_framed = super::stairs::yield_stringers_to_framing(d, sp);
    // Each ceiling at the underside of its last board layer as laid, what hangs from it flush
    // with it, their boxes on the boards (Q6806).
    let finish = super::ceilfinish::settle(d, sp);
    // Each wall device's plate on the finish laid over its face, its box flush with the board
    // (Q6962).
    let wall_finish = super::wallfinish::settle(d, sp).json();
    let rows = super::mepatoms::reindex(d);
    let total: usize = emitted.by_trade.values().flat_map(|m| m.values()).sum();
    let mut checks = batch.checks;
    // Every firestop checked against its penetrant and the assembly it seals, the failing ones
    // laid again (Q6815).
    if only.is_none_or(|o| o.contains("firestopping")) {
        let c = firestopfollow::check_and_relay(d, sp);
        if c.checked > 0 {
            checks.insert("firestops".into(), c.json());
        }
    }
    json!({
        "ceilingFinish": finish,
        "wallDeviceFinish": wall_finish,
        "tradePieces": total,
        "tradePiecesByTrade": emitted.by_trade,
        "tradeNotes": batch.notes.iter().take(40).collect::<Vec<_>>(),
        "tradesMissing": batch.missing,
        "tradeChecks": checks,
        "tradeIndexRows": rows,
        "tradeMs": (started.elapsed().as_secs_f64() * 1000.0).round(),
        "shearWalls": shear_walls,
        "stairsOnFramedStringers": stairs_framed,
    })
}

/// The ceiling fastened under the framing over a room: its channel and boards, inches, and what
/// it is (the room's ceiling type, else the rated assembly's membrane over its level); None
/// where that ceiling is suspended, tile or open or no type is known (Q6776). The derived
/// ceiling height takes it off the underside of the framing, so the room's ceiling is the
/// underside of the last layer as the trades stack it.
pub(crate) fn ceiling_under_framing_in(sp: &BuildingSpec, room: &cadaddy_walk3d::SpecRoom, level: &str) -> Option<(f64, String)> {
    rooms::under_framing_in(sp, room, level)
}

/// Every layout's pieces of the built model, not yet in it (the doors take the hardware and
/// frame the openings layout gives them), and the shear walls' report (null: none laid).
/// `only`: the trades (none: all).
fn lay(d: &mut Drawing, sp: &BuildingSpec, rules: &Rules, only: Option<&BTreeSet<String>>) -> (Batch, Value) {
    lay_focused(d, sp, rules, only, None)
}

/// [`lay`], of the focus's walls, rooms and ceilings only (none: all).
fn lay_focused(d: &mut Drawing, sp: &BuildingSpec, rules: &Rules, only: Option<&BTreeSet<String>>, focus: Option<Focus>) -> (Batch, Value) {
    let want = |t: &str| only.is_none_or(|o| o.contains(t));
    let mut batch = Batch::default();
    // What stands in the walls is looked up for the stud layout, and for the covering's cut-outs
    // (Q6865).
    let mut ctx = Ctx::new(d, sp, want("framing") || want("cladding"));
    let floors = focus.as_ref().is_none_or(|f| !f.skip_floors);
    ctx.focus = focus;
    if want("framing") || want("drywall") || want("insulation") || want("masonry") || want("cladding") || want("finishes") {
        walls::lay_out(d, sp, rules, &ctx, &mut batch, &want);
    }
    // The shear walls over the walls' own framing (Q6790): their panels, packs, hold-downs.
    let shear_walls = if want("framing") { shear::lay_out(d, sp, rules, &ctx, &mut batch) } else { Value::Null };
    if floors && (want("concrete") || want("framing")) {
        floors::lay_out(d, sp, rules, &ctx, &mut batch, &want);
    }
    if want("finishes") || want("drywall") || want("specialties") || want("framing") {
        rooms::lay_out(d, sp, rules, &ctx, &mut batch, &want);
    }
    // Blocking behind what hangs on the framed walls (Q6937): the accessories, casework and rails
    // just laid (else the model's), the devices and the stairs' handrails.
    if want("framing") {
        mountblock::lay_out(d, sp, rules, &ctx, &mut batch, &want);
    }
    // The floor/ceiling and roof/ceiling assemblies' own layers over the ceilings (Q6779), after
    // the framing they hang from and the ceilings' boards.
    if floors && (want("framing") || want("drywall") || want("insulation")) {
        assemblies::lay_out(d, sp, rules, &ctx, &mut batch, &want);
    }
    if want("openings") || want("firestopping") {
        openings::lay_out(d, sp, rules, &ctx, &mut batch, &want);
    }
    if want("openings") && want("specialties") {
        rooms::one_threshold_a_door(&mut batch);
    }
    // What the legends and typical details say of the layers, over the type's defaults (Q6780).
    details::apply(d, sp, rules, &ctx, &mut batch, &want);
    // The finishes in their finish's colour (Q6980), whoever lays them.
    finishcolour::apply(sp, rules, &mut batch);
    (batch, shear_walls)
}

// ─── A wall retyped (Q6782) ─────────────────────────────────────────────────

/// The property keys a wall's type is set by, first wins: its form's `type` field and that
/// field's aliases (forms/architectural.json).
const WALL_TYPE_KEYS: [&str; 3] = ["type", "wall_type", key::TYPE_MARK];

/// A wall's type now: the one set on it as a property (a person's or an agent's retype, kept as
/// an override through rebuilds), else the one it was built as (its `type:` build tag). Its
/// layers are that type's.
pub(crate) fn wall_type_of(e: &cadaddy_doc::Entity) -> String {
    let store = props::read(&e.common.xdata);
    for key in WALL_TYPE_KEYS {
        if let Some(p) = store.get(key).filter(|p| p.has_value()) {
            let t: String = p.text().trim().chars().take(200).collect();
            if !t.is_empty() {
                return t;
            }
        }
    }
    super::bimlook::made_tag(e, "type").unwrap_or_default().trim().to_string()
}

/// Whether a property key sets a wall's type.
pub(crate) fn sets_wall_type(key: &str) -> bool {
    WALL_TYPE_KEYS.iter().any(|k| k.eq_ignore_ascii_case(key.trim()))
}

/// The walls whose layer pieces are another type's than theirs now: a piece on them laid out
/// for another type, or none laid on a wall retyped since its build while the model has trade
/// pieces. `only`: the walls to look at (none: the ones whose type differs from their build's).
fn stale_walls(d: &Drawing, only: Option<&BTreeSet<Handle>>) -> BTreeMap<Handle, String> {
    let mut cand: BTreeMap<Handle, (String, bool)> = BTreeMap::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_ELEMENTS) {
        if only.is_some_and(|o| !o.contains(&e.handle)) {
            continue;
        }
        let now = wall_type_of(e);
        // Against the type it was built as: a retype moves its record's type too (Q6842).
        let retyped = !now.eq_ignore_ascii_case(super::bimlook::as_built_tag(e, "type").unwrap_or_default().trim());
        if only.is_some() || retyped {
            cand.insert(e.handle, (now, retyped));
        }
    }
    if cand.is_empty() {
        return BTreeMap::new();
    }
    let by_hex: HashMap<String, Handle> = cand.keys().map(|h| (h.hex(), *h)).collect();
    // Per wall: the types its generated pieces were laid out for.
    let mut laid: HashMap<Handle, BTreeSet<String>> = HashMap::new();
    let mut any_piece = false;
    for e in d.model.iter().filter(|e| is_trade_piece(e)).take(MAX_ELEMENTS) {
        any_piece = true;
        if super::overrides::hand_made(e) {
            continue;
        }
        let ps = props::read(&e.common.xdata);
        let Some(h) = ps.get(key::HOST).and_then(|p| by_hex.get(p.text().trim()).copied()) else { continue };
        if let Some(t) = ps.get("wall_type").filter(|p| p.has_value()) {
            laid.entry(h).or_default().insert(t.text().trim().to_ascii_lowercase());
        }
    }
    if !any_piece {
        // No layout has run yet: the next one lays every wall out as its type is now.
        return BTreeMap::new();
    }
    cand.into_iter()
        .filter(|(h, (now, retyped))| match laid.get(h) {
            Some(types) => types.iter().any(|t| *t != now.to_ascii_lowercase()),
            None => *retyped,
        })
        .map(|(h, (now, _))| (h, now))
        .collect()
}

/// What a piece is, to match a kept hand-edited piece with the new layout's: its trade, kind,
/// item and face.
pub(super) type PieceKey = (String, String, String, String);

pub(super) fn key_of_piece(p: &Piece) -> PieceKey {
    let face = p.extra.iter().find(|(k, ..)| *k == "face").map(|(_, v, _)| v.clone()).unwrap_or_default();
    (p.trade.to_string(), p.kind.to_string(), p.item.to_ascii_lowercase(), face)
}

pub(super) fn key_of_element(e: &cadaddy_doc::Entity, ps: &Props) -> PieceKey {
    let text = |k: &str| ps.get(k).map(|p| p.text().trim().to_string()).unwrap_or_default();
    let trade = trade_of(e).unwrap_or_else(|| text("trade"));
    (trade, text(super::mepatoms::ATOM_KEY), text("item").to_ascii_lowercase(), text("face"))
}

/// The middle of a piece as laid out.
fn piece_centre(p: &Piece) -> Option<Vec3> {
    if let Some(m) = &p.custom {
        return mesh_centre(m);
    }
    let n = p.blocks.len();
    if n == 0 {
        return None;
    }
    let mut c = Vec3::new(0.0, 0.0, 0.0);
    for b in &p.blocks {
        let m = (b.a + b.b) * 0.5;
        c = c + Vec3::new(m.x, m.y, (b.z0 + b.z1) / 2.0);
    }
    let c = c * (1.0 / n as f64);
    c.is_finite().then_some(c)
}

fn mesh_centre(m: &Mesh) -> Option<Vec3> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in m.vertices.iter().take(1 << 16) {
        for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            if let (Some(l), Some(h)) = (lo.get_mut(i), hi.get_mut(i)) {
                *l = l.min(c);
                *h = h.max(c);
            }
        }
    }
    let c = Vec3::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0);
    c.is_finite().then_some(c)
}

/// Re-lay the layer pieces of `walls` (each with the type it has now) from their types, those
/// walls only: the pieces laid for their old types come out, the new type's go in. A piece
/// edited or placed by hand stays where the new type has the same piece (same trade, kind, item
/// and face: the new layout's nearest one is left out for it) and takes the new type's name; one
/// the new type doesn't have goes with the old type. What it did.
///
/// Only the old type's pieces are replaced (Q6925): the pieces another source laid on those walls
/// (the shear wall schedule's sheathing, stud packs, hold-downs and nailing, what a rule or
/// another trade's layout put there) and the ones a person placed stay, keeping their handles,
/// links and host ([`other_sources`]). The walls framed as one with a retyped wall (its pieces in
/// line beside it, [`framed_beside`]) have their type's pieces laid again too: the joint's
/// framing is the two pieces' together.
pub(crate) fn relay_walls(d: &mut Drawing, sp: &BuildingSpec, walls: &BTreeMap<Handle, String>) -> Value {
    let started = web_time::Instant::now();
    let rules = Rules::of(d, sp);
    let (batch, _) = lay(d, sp, &rules, None);
    let upf = upf_of(sp);
    let retyped: BTreeSet<Handle> = walls.keys().copied().collect();
    let beside = framed_beside(d, &retyped, rules.num("framing.retype_line_gap_ft", 8.0).clamp(0.0, 40.0) * upf);
    let hosts: HashMap<String, Handle> = retyped.iter().chain(beside.iter()).map(|h| (h.hex(), *h)).collect();
    let host_set: std::collections::HashSet<Handle> = hosts.values().copied().collect();
    let other = other_sources(d, &batch, &hosts, rules.num("framing.retype_match_in", 6.0).clamp(0.0, 48.0) * upf / 12.0);
    let of_piece = |i: usize, p: &Piece| p.host.filter(|h| host_set.contains(h)).filter(|_| !other.matched.contains(&i));
    let of_element = |e: &cadaddy_doc::Entity, ps: &Props| {
        if super::overrides::hand_made(e) || !element_by_type(e, ps) {
            return None;
        }
        ps.get(key::HOST).and_then(|p| hosts.get(p.text().trim()).copied())
    };
    let r = replace_owned(d, &batch, &of_piece, &of_element, true, upf / 12.0, None);
    // A kept piece is the new type's now.
    for (h, i) in &r.kept {
        let Some(p) = batch.pieces.get(*i) else { continue };
        let _ = d.modify_entity(*h, |e| {
            let mut ps = props::read(&e.common.xdata);
            for key in ["wall_type", "fire_rating"] {
                match p.extra.iter().find(|(k, ..)| *k == key) {
                    Some((_, v, src)) => {
                        ps.set(key, Prop::new(v.clone(), src.clone()));
                    }
                    None => {
                        ps.remove(key);
                    }
                }
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
    // Their devices' plates on the finish laid again, their boxes on the board (Q6962).
    let wall_finish = super::wallfinish::settle_on(d, sp, Some(&host_set));
    let laid: usize = r.emitted.by_trade.values().flat_map(|m| m.values()).sum();
    let types: BTreeSet<&str> = walls.values().map(String::as_str).collect();
    json!({
        "walls": walls.len(),
        "wallsBeside": beside.len(),
        "types": types,
        "removed": r.gone,
        "laid": laid,
        "keptHandEdited": r.kept.len(),
        "handEditedRemoved": r.hand_gone,
        "coveredByKept": r.covered,
        "cutRoundKept": r.cut,
        "personEditsCarried": r.carried,
        "byTrade": r.emitted.by_trade,
        "otherSources": other.json(),
        "wallDeviceFinish": wall_finish.json(),
        "ms": (started.elapsed().as_secs_f64() * 1000.0).round(),
    })
}

/// The trades whose pieces on a wall follow its type's faces and rating though they carry no
/// `wall_type` (laid by their own passes over the type's layers): re-laid with the type's.
const FOLLOW_TYPE_TRADES: [&str; 2] = ["finishes", "firestopping"];

/// Whether a layout's piece is its wall type's: laid for the type (it carries `wall_type`), or of a
/// trade that follows the type's faces ([`FOLLOW_TYPE_TRADES`]).
fn piece_by_type(p: &Piece) -> bool {
    p.extra.iter().any(|(k, v, _)| *k == "wall_type" && !v.trim().is_empty()) || FOLLOW_TYPE_TRADES.iter().any(|t| trade_eq(t, p.trade))
}

/// [`piece_by_type`] for a model's piece, by its properties.
fn element_by_type(e: &cadaddy_doc::Entity, ps: &Props) -> bool {
    ps.get("wall_type").is_some_and(|p| p.has_value() && !p.text().trim().is_empty())
        || trade_of(e).is_some_and(|t| FOLLOW_TYPE_TRADES.iter().any(|x| trade_eq(x, &t)))
}

/// Most kept pieces a re-lay's report lists by handle.
const MAX_LISTED: usize = 50;

/// What a type re-lay did with the pieces on its walls that are no type's ([`other_sources`]).
#[derive(Default)]
struct OtherSources {
    /// The new layout's pieces a kept piece stands for (not laid again).
    matched: std::collections::HashSet<usize>,
    /// Pieces another source laid, kept; of them, moved to their like new piece's place (the
    /// type's faces moved), and the ones the new layout lays none of (reported).
    kept: usize,
    followed: usize,
    unmatched: Vec<Handle>,
    /// Pieces a person placed, kept as they are.
    hand_placed: usize,
    /// The new layout's pieces of other sources no kept piece stands for: laid.
    new: usize,
}

impl OtherSources {
    fn json(&self) -> Value {
        let mut v = json!({
            "kept": self.kept,
            "movedWithType": self.followed,
            "handPlacedKept": self.hand_placed,
            "laidNew": self.new,
            "conflicts": self.unmatched.len(),
        });
        if !self.unmatched.is_empty() {
            v["conflictHandles"] = json!(self.unmatched.iter().take(MAX_LISTED).map(|h| h.hex()).collect::<Vec<_>>());
            v["conflictWhy"] = json!(
                "kept, not removed: pieces another source laid on the retyped walls (a schedule, a rule, another trade) that the new type's layout lays no like piece of there (the new type covers that face itself, or the source no longer places them); check them against the new type"
            );
        }
        v
    }
}

/// The pieces on `hosts` no wall type laid (Q6925): the shear wall schedule's, another rule's or
/// trade's, a person's. Each stays: one a person placed as it is; one a layout laid stands for its
/// like piece of the new layout (same trade, kind and item on its host, the nearest within `tol`,
/// sheet units, of its box), moved to that piece's place unless a person edited it, and one with
/// no like piece is kept and reported. The new layout's like pieces are not laid again.
fn other_sources(d: &mut Drawing, batch: &Batch, hosts: &HashMap<String, Handle>, tol: f64) -> OtherSources {
    let mut out = OtherSources::default();
    let host_set: std::collections::HashSet<Handle> = hosts.values().copied().collect();
    // The new layout's pieces of other sources by host and item.
    let mut cands: HashMap<(Handle, (String, String, String)), Vec<(usize, Option<standin::Box3>)>> = HashMap::new();
    let mut total_new = 0usize;
    for (i, p) in batch.pieces.iter().enumerate() {
        let Some(h) = p.host.filter(|h| host_set.contains(h)) else { continue };
        if piece_by_type(p) {
            continue;
        }
        total_new += 1;
        cands.entry((h, standin::item_of(&key_of_piece(p)))).or_default().push((i, standin::piece_box(p)));
    }
    // Each kept piece's candidates, nearest pairs first, one to one.
    let mut pairs: Vec<(f64, Handle, usize, bool)> = Vec::new();
    let mut kept: Vec<Handle> = Vec::new();
    for e in d.model.iter().filter(|e| is_trade_piece(e)).take(MAX_ELEMENTS) {
        let ps = props::read(&e.common.xdata);
        if ps.get(key::HOST).and_then(|p| hosts.get(p.text().trim())).is_none() {
            continue;
        }
        if super::overrides::hand_made(e) {
            out.hand_placed += 1;
            continue;
        }
        if element_by_type(e, &ps) {
            continue;
        }
        let Some(host) = ps.get(key::HOST).and_then(|p| hosts.get(p.text().trim()).copied()) else { continue };
        kept.push(e.handle);
        let k = standin::kept(e, &ps, host);
        let edited = super::overrides::hand_edited(e);
        for (i, b) in cands.get(&(host, standin::item_of(&k.key))).into_iter().flatten() {
            let g = standin::box_gap(&(k.lo, k.hi), b);
            if g <= tol && pairs.len() < MAX_ELEMENTS {
                pairs.push((g, e.handle, *i, edited));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut taken: std::collections::HashSet<Handle> = std::collections::HashSet::new();
    let mut moves: Vec<(Handle, usize)> = Vec::new();
    for (g, h, i, edited) in pairs {
        if taken.contains(&h) || out.matched.contains(&i) {
            continue;
        }
        taken.insert(h);
        out.matched.insert(i);
        if !edited && g > 1e-6 {
            moves.push((h, i));
        }
    }
    for (h, i) in moves {
        let Some(p) = batch.pieces.get(i) else { continue };
        let m = body(p);
        if m.faces.is_empty() {
            continue;
        }
        if d.modify_entity(h, |e| e.kind = EntityKind::Mesh(m)).is_ok() {
            out.followed += 1;
        }
    }
    out.kept = kept.len();
    out.unmatched = kept.into_iter().filter(|h| !taken.contains(h)).collect();
    out.new = total_new.saturating_sub(out.matched.len());
    out
}

/// The walls framed as one with any of `walls` (Q6925): on its level, parallel and on its line
/// (within their half thicknesses), their ends within `gap` of its (a tee's or an opening's gap);
/// not `walls` themselves.
fn framed_beside(d: &Drawing, walls: &BTreeSet<Handle>, gap: f64) -> BTreeSet<Handle> {
    let mut out = BTreeSet::new();
    if walls.is_empty() {
        return out;
    }
    let all: Vec<self::walls::Wall> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| self::walls::read_wall(e))
        .take(MAX_ELEMENTS)
        .collect();
    let mut by_level: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, w) in all.iter().enumerate() {
        by_level.entry(w.level.to_ascii_uppercase()).or_default().push(i);
    }
    for w in all.iter().filter(|w| walls.contains(&w.handle)) {
        for o in by_level.get(&w.level.to_ascii_uppercase()).into_iter().flatten().filter_map(|j| all.get(*j)) {
            if walls.contains(&o.handle) || out.contains(&o.handle) {
                continue;
            }
            let parallel = (o.u.x * w.u.y - o.u.y * w.u.x).abs() < 0.03;
            let on = ((o.o - w.o).dot(w.n)).abs() <= (w.t + o.t) / 2.0;
            if !(parallel && on) {
                continue;
            }
            let [p, q] = o.ends();
            let (sa, sb) = ((p - w.o).dot(w.u), (q - w.o).dot(w.u));
            if sa.min(sb) <= w.s1 + gap && sa.max(sb) >= w.s0 - gap {
                out.insert(o.handle);
            }
        }
    }
    out
}

/// What [`replace_on`] did.
struct Replaced {
    /// Pieces removed (laid by a layout, or edited by hand with no like piece in the new one).
    gone: usize,
    /// Hand-edited pieces kept, and the new piece each stands for (left out).
    kept: Vec<(Handle, usize)>,
    hand_gone: usize,
    /// New pieces left out (`covered`) or laid only where no kept piece covers them (`cut`)
    /// beyond the like pieces the kept ones stand in for.
    covered: usize,
    cut: usize,
    /// New pieces that took over the properties a person set on the piece they replace.
    carried: usize,
    emitted: Emitted,
    /// Following a body edit ([`Relay`]): new pieces left out where a member stands in their slot
    /// already, and new studs stopped under a plate or member over them.
    filled: usize,
    stopped: usize,
    /// New pieces given the colour of the piece they replace (Q6980).
    recoloured: usize,
}

/// The pieces on `hosts` (of `trade`, or any) replaced by the new layout's on them in `batch`
/// (`inch`: sheet units per inch). A piece edited or placed by hand stays where the new layout has
/// a like piece (same trade, kind and item on its host and face), and stands in for what it covers of
/// the new pieces ([`standin`], Q6821): its like piece and every one of that item on that face it
/// covers are laid only where it doesn't. One with no like piece goes. A piece laid by a layout
/// whose properties a person set goes, and its like new piece takes them over (the layout's value
/// kept beside as `layout:<key>`). The new pieces go in, linked among themselves as laid out, and
/// the index follows.
fn replace_on(d: &mut Drawing, batch: &Batch, hosts: &HashMap<String, Handle>, trade: Option<&str>, reindex: bool, inch: f64) -> Replaced {
    let host_set: std::collections::HashSet<Handle> = hosts.values().copied().collect();
    let of_piece = |_: usize, p: &Piece| p.host.filter(|h| host_set.contains(h) && trade.is_none_or(|t| p.trade == t));
    let of_element = |e: &cadaddy_doc::Entity, ps: &Props| {
        if trade.is_some_and(|t| trade_of(e).as_deref() != Some(t)) {
            return None;
        }
        ps.get(key::HOST).and_then(|p| hosts.get(p.text().trim()).copied())
    };
    replace_owned(d, batch, &of_piece, &of_element, reindex, inch, None)
}

/// The rule a re-laid piece's colour cites (Q6980).
const RECOLOUR_RULE: &str = "a piece laid again takes the colour of the piece it replaces (Q6980)";

/// A piece's owner, what it is (trade, kind, item, face) and its type (a coat): the old piece a
/// new one replaces, for its colour.
type ColourKey = (Handle, PieceKey, String);

fn colour_key(owner: Handle, key: PieceKey, ty: String) -> ColourKey {
    (owner, key, ty.trim().to_ascii_lowercase())
}

/// The colour an old piece showed in: its own colour, material and the property recording it.
#[derive(Clone)]
struct WasColour {
    color: cadaddy_doc::color::Color,
    material: Option<String>,
    prop: Option<Prop>,
}

/// A piece's own colour or material (None: it shows its layer's).
fn was_colour_of(e: &cadaddy_doc::Entity, ps: &Props) -> Option<WasColour> {
    let material = e.common.material.as_deref().map(str::trim).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("BYLAYER")).map(str::to_string);
    if matches!(e.common.color, cadaddy_doc::color::Color::ByLayer) && material.is_none() {
        return None;
    }
    // The property is the colour's record only while it is still that colour.
    let prop = ps.get(finishcolour::PROP).filter(|p| match e.common.color {
        cadaddy_doc::color::Color::True(rgb) => p.text().trim().eq_ignore_ascii_case(&finishcolour::hex([rgb.0, rgb.1, rgb.2])),
        _ => false,
    });
    Some(WasColour { color: e.common.color, material, prop: prop.cloned() })
}

/// The colour most of `list` showed in (the first of the most).
fn most_common(list: &[WasColour]) -> Option<WasColour> {
    let mut best: Option<(&WasColour, usize)> = None;
    for c in list {
        let n = list.iter().filter(|x| x.color == c.color && x.material == c.material).count();
        if best.is_none_or(|(_, m)| n > m) {
            best = Some((c, n));
        }
    }
    best.map(|(c, _)| c.clone())
}

/// [`replace_on`] over the pieces an owner is found for: `of_piece` for the layout's pieces,
/// `of_element` for the model's (the element they are laid for: their host, or the wall a piece
/// on another host bears on). Pieces with no owner are left alone.
fn replace_owned(
    d: &mut Drawing,
    batch: &Batch,
    of_piece: &dyn Fn(usize, &Piece) -> Option<Handle>,
    of_element: &dyn Fn(&cadaddy_doc::Entity, &Props) -> Option<Handle>,
    reindex: bool,
    inch: f64,
    relay: Option<&Relay>,
) -> Replaced {
    let mine: Vec<usize> = (0..batch.pieces.len()).filter(|i| batch.pieces.get(*i).is_some_and(|p| of_piece(*i, p).is_some())).collect();
    let mut gone: Vec<Handle> = Vec::new();
    let mut keep: Vec<standin::Kept> = Vec::new();
    // Pieces laid by a layout whose properties a person set (a quantity corrected, a note): they
    // go, and their like new piece takes those properties over.
    let mut edited: Vec<(standin::Kept, Props)> = Vec::new();
    // The colours the pieces had (Q6980): a piece laid again takes its like old piece's.
    let mut was_colour: HashMap<ColourKey, Vec<WasColour>> = HashMap::new();
    for e in d.model.iter().filter(|e| is_trade_piece(e)).take(MAX_ELEMENTS) {
        let ps = props::read(&e.common.xdata);
        let Some(host) = of_element(e, &ps) else { continue };
        if let Some(c) = was_colour_of(e, &ps) {
            was_colour.entry(colour_key(host, key_of_element(e, &ps), ps.get("type").map(|p| p.text()).unwrap_or_default())).or_default().push(c);
        }
        if super::overrides::hand_edited(e) {
            keep.push(standin::kept(e, &ps, host));
        } else {
            let edits = ps.user_edits();
            if !edits.is_empty() && edited.len() < MAX_ELEMENTS {
                edited.push((standin::kept(e, &ps, host), edits));
            }
            gone.push(e.handle);
        }
    }
    // The new pieces by host and what they are, with their boxes, for the kept ones to claim.
    let mut by_key: HashMap<(Handle, (String, String, String)), Vec<standin::Cand>> = HashMap::new();
    if !keep.is_empty() || !edited.is_empty() {
        for i in &mine {
            let Some(p) = batch.pieces.get(*i) else { continue };
            let Some(h) = of_piece(*i, p) else { continue };
            by_key.entry((h, standin::item_of(&key_of_piece(p)))).or_default().push((*i, p, standin::piece_box(p)));
        }
    }
    // Each kept piece claims its like one; one the new layout has none for goes.
    let mut kept: Vec<(Handle, usize)> = Vec::new();
    let mut claimed: HashMap<usize, usize> = HashMap::new();
    let mut stays: Vec<usize> = Vec::new();
    let mut hand_gone = 0usize;
    // The new pieces a kept or edited piece may stand for: of its item on its host, or of its
    // trade and kind when a person renamed its item.
    let free_for = |k: &standin::Kept, taken: &dyn Fn(usize) -> bool| -> Vec<standin::Cand> {
        let item = standin::item_of(&k.key);
        let mut free: Vec<standin::Cand> = by_key
            .iter()
            .filter(|((h, i), _)| *h == k.host && (*i == item || (k.renamed && i.0 == item.0 && i.1 == item.1)))
            .flat_map(|(_, c)| c.iter())
            .filter(|c| !taken(c.0))
            .copied()
            .collect();
        free.sort_by_key(|c| c.0);
        free
    };
    for (n, k) in keep.iter_mut().enumerate() {
        let free = free_for(k, &|i| claimed.contains_key(&i));
        match standin::claim(k, &free, inch) {
            Some(i) => {
                if let Some(p) = batch.pieces.get(i) {
                    if k.slot.is_empty() {
                        k.slot = standin::slot_of_piece(p);
                    }
                    // Renamed by a person: it covers as the layout's item.
                    if k.renamed {
                        k.key = key_of_piece(p);
                    }
                }
                claimed.insert(i, n);
                kept.push((k.handle, i));
                stays.push(n);
            }
            // Following a wall's body edit, a piece a person made or edited is no layout's to
            // take out (Q6978): it stays where it is, and stands in for what fills its slot
            // ([`Relay::filled`]).
            None if relay.is_some() => {}
            None => {
                hand_gone += 1;
                gone.push(k.handle);
            }
        }
    }
    // A person's properties go over to the like new piece of each piece they were set on.
    let mut carry: HashMap<usize, Props> = HashMap::new();
    for (k, edits) in &edited {
        let free = free_for(k, &|i| claimed.contains_key(&i) || carry.contains_key(&i));
        if let Some(i) = standin::claim(k, &free, inch) {
            carry.insert(i, edits.clone());
        }
    }
    for h in &gone {
        d.model.remove(*h);
    }
    // Each new piece where no kept piece of its item on its face covers it.
    let mut round: HashMap<(Handle, (String, String, String)), Vec<usize>> = HashMap::new();
    for n in &stays {
        if let Some(k) = keep.get(*n) {
            round.entry((k.host, standin::item_of(&k.key))).or_default().push(*n);
        }
    }
    let (mut covered, mut cut) = (0usize, 0usize);
    let mut take: Vec<(usize, Option<Piece>)> = Vec::new();
    let mut filled = 0usize;
    for i in mine {
        let Some(p) = batch.pieces.get(i) else { continue };
        // A member already standing in its slot (Q6978): kept, none laid beside it.
        if relay.is_some_and(|r| r.filled(p, inch)) {
            filled += 1;
            continue;
        }
        let near: &[usize] = match of_piece(i, p) {
            Some(h) if !round.is_empty() => round.get(&(h, standin::item_of(&key_of_piece(p)))).map(Vec::as_slice).unwrap_or(&[]),
            _ => &[],
        };
        if near.is_empty() {
            take.push((i, None));
            continue;
        }
        let ks: Vec<&standin::Kept> = near.iter().filter_map(|n| keep.get(*n)).collect();
        let mine_claim = claimed.get(&i).and_then(|n| near.iter().position(|m| m == n));
        match standin::uncovered(p, &ks, mine_claim, inch) {
            standin::Left::Whole if mine_claim.is_none() => take.push((i, None)),
            // Its like kept piece stands in for it (on a body the kept piece's faces don't cross).
            standin::Left::Whole | standin::Left::Nothing => {
                if mine_claim.is_none() {
                    covered += 1;
                }
            }
            standin::Left::Part(blocks, share, by) => {
                cut += 1;
                let mut q = p.clone();
                q.blocks = blocks;
                q.area_sf *= share;
                q.length_ft *= share;
                q.volume_cf *= share;
                q.weight_lb *= share;
                let list: Vec<String> = by.iter().take(4).map(|h| h.hex()).collect();
                q = q.with("laid_round", list.join(", "), Source::from_doc(SourceKind::Rule, standin::RULE));
                take.push((i, Some(q)));
            }
        }
    }
    let at: HashMap<usize, usize> = take.iter().enumerate().map(|(n, (i, _))| (*i, n)).collect();
    let mut sub = Batch::default();
    let mut filled_cut = 0usize;
    for (i, cut_to) in take {
        let Some(p) = cut_to.or_else(|| batch.pieces.get(i).cloned()) else { continue };
        let mut p = p;
        // A stud stops under the plate or member it would run into (Q6978).
        if let Some(r) = relay
            && r.stop_under(&mut p, inch)
        {
            filled_cut += 1;
        }
        p.links = p.links.iter().filter_map(|j| at.get(j).copied()).collect();
        sub.pieces.push(p);
    }
    let emitted = emit(d, &sub);
    // The person's properties on the new pieces, the layout's own value beside each it differs
    // from (nothing changes silently).
    let mut carried = 0usize;
    for (i, edits) in &carry {
        let Some(h) = at.get(i).and_then(|n| emitted.each.get(*n).copied().flatten()) else { continue };
        let ok = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            for (key, prop) in edits.iter() {
                if let Some(own) = ps.get(key).filter(|p| p.has_value() && p.value != prop.value).cloned() {
                    ps.set(&format!("layout:{key}"), own);
                }
                ps.set(key, prop.clone());
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        if ok.is_ok() {
            carried += 1;
        }
    }
    // Each new piece in the colour its like old piece had (Q6980): a colour a person, an agent or
    // the finish's schedule gave it is not lost to the re-lay.
    let mut recoloured = 0usize;
    for (i, n) in &at {
        let Some(p) = batch.pieces.get(*i) else { continue };
        let Some(owner) = of_piece(*i, p) else { continue };
        let Some(was) = was_colour.get(&colour_key(owner, key_of_piece(p), p.ty.clone())).and_then(|l| most_common(l)) else { continue };
        let Some(h) = emitted.each.get(*n).copied().flatten() else { continue };
        let same = d
            .model
            .get(h)
            .is_some_and(|e| e.common.color == was.color && (was.material.is_none() || e.common.material.as_deref() == was.material.as_deref()));
        if same {
            continue;
        }
        let ok = d.modify_entity(h, |e| {
            e.common.color = was.color;
            if let Some(m) = &was.material {
                e.common.material = Some(m.clone()).into();
            }
            let mut ps = props::read(&e.common.xdata);
            match (&was.color, &was.prop) {
                (_, Some(prop)) => {
                    ps.set(finishcolour::PROP, prop.clone());
                }
                (cadaddy_doc::color::Color::True(rgb), None) => {
                    ps.set(
                        finishcolour::PROP,
                        Prop::new(finishcolour::hex([rgb.0, rgb.1, rgb.2]), Source::from_doc(SourceKind::Rule, RECOLOUR_RULE)),
                    );
                }
                _ => {
                    ps.remove(finishcolour::PROP);
                }
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        if ok.is_ok() {
            recoloured += 1;
        }
    }
    if reindex {
        super::mepatoms::reindex(d);
    }
    Replaced { gone: gone.len(), kept, hand_gone, covered, cut, carried, emitted, filled, stopped: filled_cut, recoloured }
}

/// Lay the finishes of the focus's walls, rooms and ceilings again (Q6816): their flooring,
/// base, wall and ceiling paint, tiles and grid from the walls, doors and ceilings as they are
/// now; the ones laid before on them replaced ([`replace_on`]). `reindex`: the count index built
/// again (outside a command; after one, its own pass updates the index by what changed). What it
/// did.
pub(crate) fn relay_finishes(d: &mut Drawing, sp: &BuildingSpec, focus: Focus, reindex: bool) -> Value {
    let started = web_time::Instant::now();
    let hosts: HashMap<String, Handle> = focus.hosts().into_iter().map(|h| (h.hex(), h)).collect();
    if hosts.is_empty() {
        return json!({"removed": 0, "laid": 0});
    }
    let rules = Rules::of(d, sp);
    let only: BTreeSet<String> = ["finishes".to_string()].into_iter().collect();
    let (walls, rooms, ceilings) = (focus.walls.len(), focus.rooms.len(), focus.ceilings.len());
    let wall_set = focus.walls.clone();
    let (batch, _) = lay_focused(d, sp, &rules, Some(&only), Some(focus));
    let r = replace_on(d, &batch, &hosts, Some("finishes"), reindex, upf_of(sp) / 12.0);
    // The devices in those walls: their plates on the finish laid again (Q6962).
    let wall_finish = super::wallfinish::settle_on(d, sp, Some(&wall_set));
    let laid: usize = r.emitted.by_trade.values().flat_map(|m| m.values()).sum();
    json!({
        "walls": walls,
        "rooms": rooms,
        "ceilings": ceilings,
        "removed": r.gone,
        "laid": laid,
        "keptHandEdited": r.kept.len(),
        "coveredByKept": r.covered,
        "cutRoundKept": r.cut,
        "personEditsCarried": r.carried,
        "coloursKept": r.recoloured,
        "wallDeviceFinish": wall_finish.json(),
        "ms": (started.elapsed().as_secs_f64() * 1000.0).round(),
    })
}

/// After walls were retyped (a `type` property set on them, or put back by an override on a
/// rebuild): the ones still carrying another type's layer pieces re-laid from their type now
/// ([`relay_walls`]). `only`: the walls just edited (none: every wall retyped since its build).
/// `None` when there was nothing to re-lay.
pub(crate) fn follow_wall_types(s: &mut Session, cmd: &str, only: Option<&BTreeSet<Handle>>) -> Option<Value> {
    let stale = stale_walls(s.doc().ok()?, only);
    if stale.is_empty() {
        return None;
    }
    let (sp, _) = super::bspec::current(s, cmd).ok()?;
    let d = s.doc_mut().ok()?;
    let out = relay_walls(d, &sp, &stale);
    s.echo(format!("Re-laid the layer pieces of {} retyped wall(s) from their type: {} removed, {} laid.", stale.len(), out["removed"], out["laid"]));
    // What other sources laid on them stays; the ones the new type's layout meets are said (Q6925).
    let other = &out["otherSources"];
    if other["kept"].as_u64().unwrap_or(0) > 0 {
        let conflicts = other["conflicts"].as_u64().unwrap_or(0);
        let mut line = format!("Kept {} piece(s) other sources laid on them (a schedule, a rule, another trade)", other["kept"]);
        if conflicts > 0 {
            line.push_str(&format!("; {conflicts} the new type's layout lays no like piece of, kept for review: {}", other["conflictHandles"]));
        }
        s.echo(format!("{line}."));
    }
    Some(out)
}

/// A framing member the floors' and roof's layout makes (a joist or a truss), for the conduit
/// router (Q6152): the raceways keep to its bays and bore its web only where the hole rules allow.
#[derive(Clone, Debug)]
pub(crate) struct Member {
    /// `joist`, `truss` or `rim`.
    pub kind: &'static str,
    pub item: String,
    /// The level whose floor it frames (a truss: the top storey's), and that floor's element.
    pub level: String,
    pub host: Handle,
    /// Its centreline in plan (sheet units, as built: stacked), its width across it, its depth's
    /// bottom and top.
    pub a: Vec2,
    pub b: Vec2,
    pub t: f64,
    pub z0: f64,
    pub z1: f64,
    /// Where it came from (the joist or truss submittal, a project rule, the trade rules).
    pub source: String,
}

/// Most framing members handed to the router.
const MAX_MEMBERS: usize = 400_000;

/// The floors' joists and the roof's trusses as [`build`] lays them out (the same documents and
/// rules), without adding them to the drawing: the conduit router routes before the trades'
/// pieces are made.
pub(crate) fn framing_members(d: &Drawing, sp: &BuildingSpec) -> Vec<Member> {
    let rules = Rules::of(d, sp);
    let ctx = Ctx {
        upf: upf_of(sp),
        rooms: Vec::new(),
        devices: Vec::new(),
        in_wall: InWallIndex::default(),
        units: InWallIndex::default(),
        ceilings: Vec::new(),
        over: Default::default(),
        focus: None,
    };
    let mut batch = Batch::default();
    floors::lay_out(d, sp, &rules, &ctx, &mut batch, &|t: &str| t == "framing");
    let mut out = Vec::new();
    // The rim boards too (Q6622): a run across the floor's edge bores them by their own rule.
    for p in batch.pieces.iter().filter(|p| matches!(p.kind, "joist" | "truss" | "rim")) {
        let source = match (&p.source.doc, p.source.kind) {
            (Some(doc), k) => format!("{}: {doc}", k.as_str()),
            (None, k) => k.as_str().to_string(),
        };
        for b in p.blocks.iter().filter(|b| b.ok()) {
            if out.len() >= MAX_MEMBERS {
                return out;
            }
            out.push(Member {
                kind: p.kind,
                item: p.item.clone(),
                level: p.level.clone(),
                host: p.host.unwrap_or_default(),
                a: b.a,
                b: b.b,
                t: b.t,
                z0: b.z0,
                z1: b.z1,
                source: source.clone(),
            });
        }
    }
    out
}

/// A device or a piece of casework a layout looks up (backing behind it, blocking).
#[derive(Clone, Debug)]
pub(crate) struct DeviceEl {
    pub level: String,
    /// Its kind (`receptacle`; `casework` for every piece of casework).
    pub kind: String,
    /// Its body's centre, underside and top (sheet units).
    pub c: Vec3,
    pub h: Handle,
    pub z0: f64,
    pub z1: f64,
    /// What it is called (its item, type, family and tag, joined).
    pub name: String,
}

/// What every layout looks up: the built walls, rooms, doors and windows by level, the levels'
/// floors and the electrical and MEP pieces (for crossings).
pub(crate) struct Ctx {
    pub upf: f64,
    /// Rooms: level, name, outline (sheet units), handle.
    pub rooms: Vec<RoomEl>,
    /// Devices and casework: level, kind, centre, handle, the underside and top of its body and
    /// its name (Q6979).
    pub devices: Vec<DeviceEl>,
    /// What the other trades set inside the walls (boxes, devices, equipment): the stud layout
    /// stands its studs beside them (Q6623).
    pub in_wall: InWallIndex,
    /// The doors and windows: the stud layout frames each one's rough opening (Q6727).
    pub units: InWallIndex,
    /// The built ceilings and soffits: what a wall's face is finished up to (Q6775).
    pub ceilings: Vec<CeilingEl>,
    /// The floors' and roof's framing members ([`framing_members`]), laid out once when a layout
    /// first asks: the walls stop under them (Q6768), the ceilings hang from them (Q6776).
    over: std::sync::OnceLock<walls::heads::Over>,
    /// The walls, rooms and ceilings a layout lays out (Q6816: what an edit changed); none:
    /// every one.
    pub focus: Option<Focus>,
}

/// The elements a layout lays out when it follows an edit (Q6816): the walls whose faces, the
/// rooms whose floors and the ceilings whose undersides are finished again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Focus {
    pub walls: std::collections::HashSet<Handle>,
    pub rooms: std::collections::HashSet<Handle>,
    pub ceilings: std::collections::HashSet<Handle>,
    /// Following a wall edit whose walls carry nothing the floors lay out (no blocking, ledger or
    /// connector bearing on them, Q6839): the floors' and the ceiling assemblies' layouts are not
    /// run.
    pub skip_floors: bool,
}

impl Focus {
    fn hosts(&self) -> std::collections::HashSet<Handle> {
        self.walls.iter().chain(&self.rooms).chain(&self.ceilings).copied().collect()
    }
}

/// A built ceiling's or soffit's underside: its level, its plan outline(s) and its height
/// (sheet units).
#[derive(Clone, Debug)]
pub(crate) struct CeilingEl {
    pub level: String,
    pub outlines: Vec<Vec<Vec2>>,
    pub z: f64,
    /// Its outlines' plan box (lowest, highest corner).
    pub lo: Vec2,
    pub hi: Vec2,
    /// The built element (its type and room say what it is built of, Q6777).
    pub handle: Handle,
    /// A soffit (built after the walls are boarded; it does not stop their board).
    pub soffit: bool,
}

impl CeilingEl {
    pub(crate) fn new(level: String, outlines: Vec<Vec<Vec2>>, z: f64) -> CeilingEl {
        let pts = || outlines.iter().flatten();
        let lo = pts().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)));
        let hi = pts().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| Vec2::new(a.x.max(p.x), a.y.max(p.y)));
        CeilingEl { level, outlines, z, lo, hi, handle: Handle::default(), soffit: false }
    }

    /// Whether a plan point is under it. A ceiling built of triangles is one surface: a point on
    /// an edge two of them share is under it too (tried a hair either side of the edge).
    fn covers(&self, p: Vec2) -> bool {
        let e = 1e-4 * (self.hi.x - self.lo.x).abs().max((self.hi.y - self.lo.y).abs()).max(1e-6);
        if p.x < self.lo.x - e || p.x > self.hi.x + e || p.y < self.lo.y - e || p.y > self.hi.y + e {
            return false;
        }
        let inside = |q: Vec2| self.outlines.iter().any(|o| cadaddy_geom::point_in_polygon(o, q));
        inside(p) || [Vec2::new(e, e * 0.37), Vec2::new(-e, -e * 0.37)].iter().any(|d| inside(p + *d))
    }
}

/// The most ceilings and soffits the context keeps.
const MAX_CEILINGS: usize = 200_000;

/// A thing another trade sets in a wall: what it is, its body's points and its box.
#[derive(Clone, Debug)]
pub(crate) struct InWall {
    pub what: String,
    pub pts: Vec<Vec3>,
    pub lo: Vec3,
    pub hi: Vec3,
    /// A door's or window's frame line; none for other things.
    pub line: Option<UnitLine>,
    /// A door's frame as its properties name it (`HM`, `wood`): none when they name none.
    pub frame: Option<String>,
}

/// A door's or window's frame in plan: a point on its centreline, its direction along its wall
/// (a unit vector) and half its depth across the wall (its casings').
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UnitLine {
    pub p: Vec2,
    pub u: Vec2,
    pub half: f64,
}

/// Most points of one in-wall thing's body looked at, and most things kept (hostile models).
const MAX_IN_WALL_PTS: usize = 512;
const MAX_IN_WALL: usize = 400_000;
/// The index's cell, feet.
const IN_WALL_CELL_FT: f64 = 10.0;

/// The in-wall things by level and plan cell.
#[derive(Clone, Debug, Default)]
pub(crate) struct InWallIndex {
    pub items: Vec<InWall>,
    cells: HashMap<(String, i64, i64), Vec<usize>>,
    cell: f64,
}

impl InWallIndex {
    fn new(items: Vec<(String, InWall)>, upf: f64) -> InWallIndex {
        let cell = (IN_WALL_CELL_FT * upf).max(1e-6);
        let mut out = InWallIndex { items: Vec::new(), cells: HashMap::new(), cell };
        for (level, it) in items.into_iter().take(MAX_IN_WALL) {
            let i = out.items.len();
            let key = level.to_ascii_lowercase();
            for (cx, cy) in Self::span(cell, Vec2::new(it.lo.x, it.lo.y), Vec2::new(it.hi.x, it.hi.y)) {
                out.cells.entry((key.clone(), cx, cy)).or_default().push(i);
            }
            out.items.push(it);
        }
        out
    }

    /// The cells a plan box covers (none when it is not finite or covers too many).
    fn span(cell: f64, lo: Vec2, hi: Vec2) -> Vec<(i64, i64)> {
        let c = |v: f64| (v / cell).floor();
        let (x0, y0, x1, y1) = (c(lo.x), c(lo.y), c(hi.x), c(hi.y));
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite() && v.abs() < 1e12) || (x1 - x0 + 1.0) * (y1 - y0 + 1.0) > 4096.0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        let (x0, y0, x1, y1) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
        for x in x0..=x1 {
            for y in y0..=y1 {
                out.push((x, y));
            }
        }
        out
    }

    /// The things of `level` whose box meets the plan box `lo`..`hi`.
    pub(crate) fn near(&self, level: &str, lo: Vec2, hi: Vec2) -> Vec<&InWall> {
        let key = level.to_ascii_lowercase();
        let mut idx: Vec<usize> =
            Self::span(self.cell, lo, hi).into_iter().filter_map(|(x, y)| self.cells.get(&(key.clone(), x, y))).flatten().copied().collect();
        idx.sort_unstable();
        idx.dedup();
        idx.into_iter()
            .filter_map(|i| self.items.get(i))
            .filter(|it| it.hi.x >= lo.x && it.lo.x <= hi.x && it.hi.y >= lo.y && it.lo.y <= hi.y)
            .collect()
    }
}

/// Whether `e` may be a thing set in a wall, by its part alone: a run's piece only when it is a box,
/// its ring or a conduit stick (a stick standing in the wall); the wire, cable, fittings and
/// straps of a run never (a quick test before [`in_wall_thing`] reads it).
fn in_wall_kind(e: &cadaddy_doc::Entity) -> bool {
    match super::bimlook::made_tag(e, "part").and_then(|p| p.strip_prefix("atom:")) {
        Some(atom) => matches!(atom, "box" | "ring" | "conduit"),
        None => true,
    }
}

/// `e` as a thing another trade sets in a wall: an outlet or junction box, a device, a piece of
/// equipment, a terminal, a conduit standing in the wall; never a run along or across it (a run
/// across a stud bores it: the hole rules judge it).
fn in_wall_thing(e: &cadaddy_doc::Entity) -> Option<InWall> {
    let (trade, category, _, _) = super::bimwork::classify(e)?;
    if !matches!(trade, "mechanical" | "plumbing" | "electrical" | "fire" | "lowvoltage") {
        return None;
    }
    let what = match category.as_str() {
        "conduit" => {
            let ps = props::read(&e.common.xdata);
            if ps.get("vertical").map(Prop::text).as_deref() != Some("true") {
                return None;
            }
            "conduit".to_string()
        }
        "pipe" | "duct" | "cable" | "wire" | "tray" | "support" | "fitting" | "breaker" | "grounding" => return None,
        "equipment" => super::bimlook::made_tag(e, "part")
            .and_then(|p| p.strip_prefix("equipment:"))
            .map_or_else(|| "equipment".to_string(), |k| k.replace('_', " ")),
        c => c.to_string(),
    };
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let mut pts: Vec<Vec3> = m.vertices.iter().filter(|v| v.is_finite()).take(MAX_IN_WALL_PTS).copied().collect();
    let first = *pts.first()?;
    // Its box from every point (a big body's points past the cap still count).
    let (lo, hi) = m.vertices.iter().filter(|v| v.is_finite()).take(super::mepatoms::MAX_ELEMENTS).fold((first, first), |(lo, hi), p| {
        (Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)), Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)))
    });
    // A body of more points than are kept is taken as its box's corners.
    if m.vertices.len() > MAX_IN_WALL_PTS {
        pts.clear();
        for i in 0..8u8 {
            pts.push(Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z }));
        }
    }
    Some(InWall { what, pts, lo, hi, line: None, frame: None })
}

/// A built room element.
#[derive(Clone, Debug)]
pub(crate) struct RoomEl {
    pub level: String,
    pub name: String,
    pub number: String,
    pub finish: String,
    pub outline: Vec<Vec2>,
    pub z: f64,
    pub handle: Handle,
    /// A guest room or dwelling unit: a typical unit's instance, or so named.
    pub guest: bool,
    /// Its walls' finish as the room finish schedule (or its finish plan) gives it is no paint
    /// (FRP, tile): its wall faces get no paint (Q6773).
    pub bare_walls: bool,
}

impl Ctx {
    /// `framing`: the stud layout is laid, so what stands in the walls is looked up too.
    fn new(d: &Drawing, sp: &BuildingSpec, framing: bool) -> Ctx {
        let upf = upf_of(sp);
        let mut rooms = Vec::new();
        let mut devices = Vec::new();
        let mut in_wall: Vec<(String, InWall)> = Vec::new();
        let mut units: Vec<(String, InWall)> = Vec::new();
        let mut ceilings: Vec<CeilingEl> = Vec::new();
        // The typical units' instances (a hotel's guest rooms, an apartment's units) by level and
        // number.
        let units_at: BTreeSet<(String, String)> = sp
            .unit_instances
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_ELEMENTS)
            .filter_map(|u| {
                let t = |k: &str| u.get(k).and_then(Value::as_str).map(|v| v.trim().to_ascii_lowercase());
                Some((t(key::LEVEL)?, t("number").filter(|n| !n.is_empty())?))
            })
            .collect();
        for e in d.model.iter().filter(|e| super::wallgen::made_as(e).is_some()).take(MAX_ELEMENTS) {
            let part = super::wallgen::made_as(e).unwrap_or_default();
            let level = super::bspec::made_level(e).unwrap_or_default();
            if framing
                && matches!(part.as_str(), "mep" | "device")
                && in_wall.len() < MAX_IN_WALL
                && in_wall_kind(e)
                && let Some(it) = in_wall_thing(e)
            {
                in_wall.push((level.clone(), it));
            }
            if framing
                && matches!(part.as_str(), "door" | "window")
                && units.len() < MAX_IN_WALL
                && let Some(mut u) = walls::unit_of(e, &part)
            {
                u.frame = props::read(&e.common.xdata).get("frame").map(Prop::text).map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
                units.push((level.clone(), u));
            }
            match part.as_str() {
                "ceiling" | "soffit" if ceilings.len() < MAX_CEILINGS => {
                    let EntityKind::Mesh(m) = &e.kind else { continue };
                    // Its underside: its flat faces at its lowest height.
                    let faces = geo::flat_faces(m);
                    let Some(z) = faces.iter().map(|f| f.1).reduce(f64::min) else { continue };
                    let outlines: Vec<Vec<Vec2>> = faces.into_iter().filter(|f| (f.1 - z).abs() < 1e-6).map(|f| f.0).take(4_096).collect();
                    if !outlines.is_empty() && z.is_finite() {
                        let mut c = CeilingEl::new(level, outlines, z);
                        c.handle = e.handle;
                        c.soffit = part == "soffit";
                        ceilings.push(c);
                    }
                }
                "room" => {
                    let EntityKind::Mesh(m) = &e.kind else { continue };
                    let outline: Vec<Vec2> = m.vertices.iter().take(10_000).map(|v| Vec2::new(v.x, v.y)).collect();
                    if outline.len() < 3 {
                        continue;
                    }
                    let z = m.vertices.first().map_or(0.0, |v| v.z);
                    let tag = |k: &str| super::bimlook::made_tag(e, k).unwrap_or_default().to_string();
                    let ps = props::read(&e.common.xdata);
                    // Its floor finish as its properties say (`floor_finish`: a person's, the
                    // finish schedule's), else as the build tagged it.
                    let finish = ["floor_finish", "finish"]
                        .iter()
                        .find_map(|k| ps.get(k).map(Prop::text).filter(|f| !f.trim().is_empty()))
                        .unwrap_or_else(|| tag("finish"));
                    // Its name and number as corrected (a person's, a later reader's), else as the
                    // build labelled it (Q6593).
                    let name = super::bspec::room_value(e, "name").unwrap_or_default();
                    let number = super::bspec::room_value(e, "number").unwrap_or_default();
                    let guest =
                        units_at.contains(&(level.to_ascii_lowercase(), number.trim().to_ascii_lowercase())) || super::guided::guest_room_name(&name);
                    let bare_walls = super::finishsched::bare_walls(sp, &level, &name, &number);
                    rooms.push(RoomEl { level, name, number, finish, outline, z, handle: e.handle, guest, bare_walls });
                }
                "device" | "casework" => {
                    let Some((lo, hi)) = super::fieldview::mesh_box(e) else { continue };
                    let ps = props::read(&e.common.xdata);
                    let kind = if part == "casework" {
                        "casework".to_string()
                    } else {
                        ps.get(key::KIND).map(Prop::text).unwrap_or_default().replace(' ', "_").to_ascii_lowercase()
                    };
                    let c = Vec3::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0);
                    // What it is called: its item, type, family, tag and name (a `WINDOW STOOL`).
                    let name = ["item", "type", "family", "tag", "name", "description"]
                        .iter()
                        .filter_map(|k| ps.get(k).map(Prop::text))
                        .filter(|t| !t.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(400)
                        .collect();
                    devices.push(DeviceEl { level, kind, c, h: e.handle, z0: lo[2], z1: hi[2], name });
                }
                _ => {}
            }
        }
        let in_wall = InWallIndex::new(in_wall, upf);
        let units = InWallIndex::new(units, upf);
        Ctx { upf, rooms, devices, in_wall, units, ceilings, over: Default::default(), focus: None }
    }

    /// The floors' and roof's framing members (joists, trusses, rims) as this build lays them
    /// out, indexed in plan: laid out the first time a layout asks, then kept.
    fn over(&self, d: &Drawing, sp: &BuildingSpec) -> &walls::heads::Over {
        self.over.get_or_init(|| walls::heads::Over::new(framing_members(d, sp), self.upf))
    }

    /// Whether a layout lays out this wall (room, ceiling): every one, or the focus's.
    pub(crate) fn lays_wall(&self, h: Handle) -> bool {
        self.focus.as_ref().is_none_or(|f| f.walls.contains(&h))
    }
    pub(crate) fn lays_room(&self, h: Handle) -> bool {
        self.focus.as_ref().is_none_or(|f| f.rooms.contains(&h))
    }
    pub(crate) fn lays_ceiling(&self, h: Handle) -> bool {
        self.focus.as_ref().is_none_or(|f| f.ceilings.contains(&h))
    }

    /// The room of a level a plan point is in.
    pub(crate) fn room_at(&self, level: &str, p: Vec2) -> Option<&RoomEl> {
        self.rooms.iter().find(|r| r.level.eq_ignore_ascii_case(level) && cadaddy_geom::point_in_polygon(&r.outline, p))
    }

    /// The lowest ceiling or soffit of a level over a plan point, if one is over it.
    pub(crate) fn ceiling_el_at(&self, level: &str, p: Vec2) -> Option<&CeilingEl> {
        self.ceilings.iter().filter(|c| c.covers(p) && c.level.eq_ignore_ascii_case(level)).min_by(|a, b| a.z.total_cmp(&b.z))
    }

    /// A room's label: its name and number.
    pub(crate) fn room_label(r: &RoomEl) -> String {
        super::bspec::room_full_label(&r.name, &r.number)
    }
}

// ─── Commands ────────────────────────────────────────────────────────────────

fn trades_param(cmd: &str, p: &Value) -> Result<Option<BTreeSet<String>>> {
    let Some(v) = p.get("trades").filter(|v| !v.is_null()) else { return Ok(None) };
    let list: Vec<String> = match v {
        Value::String(s) => s.split(',').map(|x| x.trim().to_ascii_lowercase()).filter(|x| !x.is_empty()).collect(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(|x| x.trim().to_ascii_lowercase()).take(32).collect(),
        _ => return Err(bad(cmd, "`trades` must be a list of trade names")),
    };
    let mut out = BTreeSet::new();
    for t in list {
        match TRADES.iter().find(|x| trade_eq(&t, x)) {
            Some(x) => {
                out.insert((*x).to_string());
            }
            None => return Err(bad(cmd, format!("`{t}` is not a trade: one of {}", TRADES.join(", ")))),
        }
    }
    // The framing's connectors are laid with its members (Q6789): the two are built together.
    if out.contains("framing") || out.contains("connectors") {
        out.insert("framing".into());
        out.insert("connectors".into());
    }
    Ok(Some(out))
}

fn run_build(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "bim.atoms.build";
    let only = trades_param(CMD, p)?;
    let scope = scope::Scope::param(CMD, p)?;
    let (sp, _) = super::bspec::current(s, CMD)?;
    let d = s.doc_mut()?;
    if !d.model.iter().any(|e| super::wallgen::made_as(e).as_deref() == Some("wall")) {
        return Err(bad(CMD, "the model has no built walls: build it first (model.build)"));
    }
    // A scope (Q6820): only its pieces are replaced.
    if let Some(sc) = scope {
        let out = scope::build(d, &sp, only.as_ref(), &sc);
        s.touch();
        return Ok(out);
    }
    let removed = remove(d, only.as_ref());
    let r = build(d, &sp, only.as_ref());
    s.touch();
    Ok(json!({
        "pieces": r["tradePieces"],
        "byTrade": r["tradePiecesByTrade"],
        "removed": removed,
        "ms": r["tradeMs"],
        "notes": r["tradeNotes"],
        "missing": r["tradesMissing"],
        "checks": r["tradeChecks"],
        "indexRows": r["tradeIndexRows"],
        "shear_walls": r["shearWalls"],
        "ceiling_finish": r["ceilingFinish"],
        "wall_device_finish": r["wallDeviceFinish"],
    }))
}

/// The waste factor of a trade's pieces, from its rules.
fn waste_of(r: &Rules, trade: &str) -> Option<(f64, String)> {
    let path = match trade {
        "drywall" => "drywall.waste_factor",
        "insulation" => "insulation.waste_factor",
        "masonry" => "masonry.waste_factor",
        "cladding" => "cladding.waste_factor",
        "concrete" => "concrete.waste_factor",
        "finishes" => "finishes.flooring_waste_factor",
        _ => return None,
    };
    let f = r.num(path, 0.0);
    (f > 0.0 && f < 1.0).then(|| (f, r.source_text(path)))
}

/// Whether a trade's waste factor applies to a kind of piece (the rules' `takeoff.waste_kinds`).
fn takes_waste(r: &Rules, kind: &str) -> bool {
    r.words("takeoff.waste_kinds").iter().any(|k| k.eq_ignore_ascii_case(kind))
}

/// The waste factor on a kind of a trade's pieces, and its source; none where the trade has no
/// waste factor or the kind takes none (Q6527: the takeoff's waste is the report's).
pub(crate) fn piece_waste(r: &Rules, trade: &str, kind: &str) -> Option<(f64, String)> {
    if takes_waste(r, kind) { waste_of(r, trade) } else { None }
}

/// Whether a kind of piece is bought by the piece: its takeoff line counts it though it carries
/// a length or area (the rules' `takeoff.by_the_piece`).
pub(crate) fn by_the_piece(r: &Rules, kind: &str) -> bool {
    r.words("takeoff.by_the_piece").iter().any(|k| k.eq_ignore_ascii_case(kind))
}

fn run_report(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "bim.atoms.report";
    let level = str_param(p, key::LEVEL).map(str::to_string);
    let trade = str_param(p, "trade").map(str::to_string);
    let by_item = match str_param(p, "group_by").unwrap_or(key::KIND) {
        key::KIND => false,
        "item" => true,
        other => return Err(bad(CMD, format!("`group_by` must be kind or item, not `{other}`"))),
    };
    let (sp, _) = super::bspec::current(s, CMD)?;
    let d = s.doc()?;
    let rules = Rules::of(d, &sp);
    let ix = super::mepatoms::stored(d).unwrap_or_else(|| super::mepatoms::Index::of(d));
    // Per level, trade and kind (or item).
    let mut tree: BTreeMap<String, BTreeMap<String, BTreeMap<(String, String), super::mepatoms::Tally>>> = BTreeMap::new();
    let mut totals: BTreeMap<String, BTreeMap<String, super::mepatoms::Tally>> = BTreeMap::new();
    for (k, t) in &ix.rows {
        if k.trade.is_empty() {
            continue;
        }
        if level.as_deref().is_some_and(|l| !l.eq_ignore_ascii_case(&k.level)) || trade.as_deref().is_some_and(|w| !trade_eq(w, &k.trade)) {
            continue;
        }
        let key = (k.kind.clone(), if by_item { k.item.clone() } else { String::new() });
        tree.entry(k.level.clone()).or_default().entry(k.trade.clone()).or_default().entry(key).or_default().merge(t);
        totals.entry(k.trade.clone()).or_default().entry(k.kind.clone()).or_default().merge(t);
    }
    let order = |t: &str| TRADES.iter().position(|x| *x == t).unwrap_or(TRADES.len());
    let levels: Vec<Value> = tree
        .iter()
        .map(|(lv, trades)| {
            let mut ts: Vec<(&String, &BTreeMap<(String, String), super::mepatoms::Tally>)> = trades.iter().collect();
            ts.sort_by_key(|(t, _)| order(t));
            json!({
                key::LEVEL: lv,
                "trades": ts.iter().map(|(t, rows)| {
                    let mut tj = json!({
                        "trade": t,
                        "rows": rows.iter().take(400).map(|((kind, item), tally)| {
                            let mut r = super::mepatoms::tally_json(tally);
                            r[key::KIND] = json!(kind);
                            if by_item {
                                r["item"] = json!(item);
                            }
                            r
                        }).collect::<Vec<_>>(),
                    });
                    if let Some((f, src)) = waste_of(&rules, t) {
                        tj["waste_factor"] = json!(f);
                        tj["waste_source"] = json!(src);
                    }
                    tj
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    // The whole model's by trade and kind; a trade's waste factor on the kinds it buys by the
    // piece, area or volume.
    let mut tot = serde_json::Map::new();
    for (t, kinds) in &totals {
        let waste = waste_of(&rules, t);
        let mut m = serde_json::Map::new();
        for (kind, tally) in kinds {
            let mut j = super::mepatoms::tally_json(tally);
            let buys = takes_waste(&rules, kind);
            if let Some((f, _)) = waste.as_ref().filter(|_| buys) {
                let r2 = |v: f64| (v * 100.0).round() / 100.0;
                let mut w = json!({"pieces": (tally.pieces() * (1.0 + f)).ceil()});
                if tally.area_sf > 0.0 {
                    w["area_sf"] = json!(r2(tally.area_sf * (1.0 + f)));
                }
                if tally.volume_cf > 0.0 {
                    w["volume_cy"] = json!(r2(tally.volume_cf / 27.0 * (1.0 + f)));
                }
                j["with_waste"] = w;
            }
            m.insert(kind.clone(), j);
        }
        tot.insert(t.clone(), Value::Object(m));
    }
    // The quantities the documents give, beside the model's.
    let compare = docs::compare(&rules.facts, &ix, level.as_deref());
    // How fast the index answers.
    let mut answer_ms = serde_json::Map::new();
    for (name, q) in [
        ("studs", json!({"trade": "framing", key::KIND: "stud"})),
        ("drywall sheets by type", json!({"trade": "drywall", key::KIND: "sheet", "group_by": "type"})),
        ("concrete by level", json!({"trade": "concrete", key::KIND: "pour", "group_by": key::LEVEL})),
        ("everything by trade", json!({"group_by": "trade"})),
    ] {
        let t0 = web_time::Instant::now();
        let f = super::mepatoms::Filter::from_params(&q);
        let _ = ix.query(&f, q.get("group_by").and_then(Value::as_str));
        answer_ms.insert(name.into(), json!((t0.elapsed().as_secs_f64() * 1e6).round() / 1000.0));
    }
    let mut from = BTreeMap::<&str, usize>::new();
    for v in rules.from.values() {
        *from.entry(v).or_default() += 1;
    }
    Ok(json!({
        "levels": levels,
        "totals": tot,
        "compare": compare,
        "answer_ms": answer_ms,
        "rules_from": {"documents": from.get("documents").copied().unwrap_or(0), "project": from.get("project").copied().unwrap_or(0), "facts": rules.facts.len()},
    }))
}

fn run_rules(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "bim.atoms.rules";
    let section = str_param(p, "section").map(str::to_ascii_lowercase);
    let (sp, _) = super::bspec::current(s, CMD)?;
    let d = s.doc()?;
    let r = Rules::of(d, &sp);
    let mut out = serde_json::Map::new();
    if let Some(obj) = r.v.as_object() {
        for (sec, vals) in obj.iter().filter(|(k, _)| !k.starts_with('_')) {
            if section.as_deref().is_some_and(|w| w != sec) {
                continue;
            }
            let Some(vals) = vals.as_object() else { continue };
            let mut m = serde_json::Map::new();
            for (k, v) in vals.iter().filter(|(k, _)| !k.ends_with("_source")) {
                let path = format!("{sec}.{k}");
                m.insert(k.clone(), json!({"value": v, "source": r.source_text(&path), "from": r.from.get(&path).copied().unwrap_or("defaults")}));
            }
            out.insert(sec.clone(), Value::Object(m));
        }
    }
    if out.is_empty()
        && let Some(sec) = section
    {
        return Err(bad(CMD, format!("`{sec}` is not a section of the trade rules")));
    }
    Ok(json!({
        "rules": out,
        "facts": r.facts.iter().take(200).map(Fact::to_json).collect::<Vec<_>>(),
        "how_to_override": "project.rules.set {domain: \"custom\", key: \"trade:<section>.<key>\", value} (or stud_layout/general, joist_layout/general for the spacings); the next model.build or bim.atoms.build lays the pieces out with it",
    }))
}

fn run_docs(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "bim.atoms.docs";
    let paths: Vec<String> = match p.get("paths") {
        Some(Value::String(x)) => vec![x.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).take(64).collect(),
        _ => return Err(bad(CMD, "`paths` (the submittal and specification files or folders) is required")),
    };
    if paths.is_empty() {
        return Err(bad(CMD, "`paths` is empty: give the submittal and specification files or folders"));
    }
    let store = bool_or(p, "store", true);
    let replace = bool_or(p, "replace", false);
    let show = p.get("show_text").and_then(Value::as_u64).map_or(0, |n| n.min(20_000) as usize);
    let read = docs::read(s, &paths, show);
    if read.files.is_empty() && read.unread.is_empty() {
        return Err(bad(CMD, "no PDF or text files at the paths given"));
    }
    let mut kept = None;
    if store {
        let (mut sp, _) = super::bspec::current(s, CMD)?;
        kept = Some(docs::store(&mut sp, &read, replace));
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        s.touch();
    }
    let mut by_trade = BTreeMap::<&str, usize>::new();
    for f in &read.facts {
        *by_trade.entry(f.trade.as_str()).or_default() += 1;
    }
    let mut out = json!({
        "files": read.files,
        "facts": read.facts.iter().take(300).map(Fact::to_json).collect::<Vec<_>>(),
        "by_trade": by_trade,
        "unread": read.unread,
        "stored": store,
    });
    if let Some(n) = kept {
        out["kept"] = json!(n);
    }
    fit(&mut out, "facts");
    Ok(out)
}

/// Read the trades' documents at `paths` into `sp` (the job's step before the build); a line
/// of what was read.
pub(crate) fn read_documents(s: &mut Session, sp: &mut BuildingSpec, paths: &[String]) -> String {
    let read = docs::read(s, paths, 0);
    docs::store(sp, &read, false);
    let mut by = BTreeMap::<&str, usize>::new();
    for f in &read.facts {
        *by.entry(f.trade.as_str()).or_default() += 1;
    }
    format!("{} files, {} facts {by:?}, {} unread", read.files.len(), read.facts.len(), read.unread.len())
}

/// Whether a spec holds the trades' documents' facts.
pub(crate) fn has_facts(sp: &BuildingSpec) -> bool {
    sp.trades.get("facts").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

/// Shared geometry helpers for the layouts.
pub(crate) mod geo {
    use super::*;

    /// The intervals `[lo, hi]` of `items` merged where they overlap or touch.
    pub(crate) fn merge(mut items: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
        items.retain(|(a, b)| a.is_finite() && b.is_finite() && b > a);
        items.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut out: Vec<(f64, f64)> = Vec::new();
        for (a, b) in items {
            match out.last_mut() {
                Some(l) if a <= l.1 + 1e-9 => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    /// Where the line through `p` along `dir` crosses a polygon: the parameter intervals inside.
    pub(crate) fn inside_spans(poly: &[Vec2], p: Vec2, dir: Vec2) -> Vec<(f64, f64)> {
        let n = poly.len();
        if n < 3 {
            return Vec::new();
        }
        let mut ts: Vec<f64> = Vec::new();
        for i in 0..n {
            let (Some(a), Some(b)) = (poly.get(i), poly.get((i + 1) % n)) else { continue };
            let e = *b - *a;
            let den = dir.x * e.y - dir.y * e.x;
            if den.abs() < 1e-12 {
                continue;
            }
            let w = *a - p;
            let t = (w.x * e.y - w.y * e.x) / den;
            let u = (w.x * dir.y - w.y * dir.x) / den;
            if (0.0..1.0).contains(&u) && t.is_finite() {
                ts.push(t);
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.chunks(2).filter_map(|c| if let [a, b] = c { Some((*a, *b)) } else { None }).filter(|(a, b)| b > a).collect()
    }

    /// Cut `total` feet into stock lengths: full sticks then the cut rest; (lengths, cut).
    pub(crate) fn stock_cuts(total: f64, stock: f64) -> Vec<(f64, bool)> {
        if !(total.is_finite() && total > 1e-6 && stock.is_finite() && stock > 0.1) {
            return Vec::new();
        }
        let full = (total / stock).floor().min(100_000.0) as usize;
        let mut out: Vec<(f64, bool)> = (0..full).map(|_| (stock, false)).collect();
        let rest = total - stock * full as f64;
        if rest > 1e-3 {
            out.push((rest, true));
        }
        out
    }

    /// The smallest stock length at least `need`; else the largest (none when the list is empty).
    pub(crate) fn stock_for(need: f64, stock: &[f64]) -> Option<f64> {
        let mut s: Vec<f64> = stock.iter().copied().filter(|v| v.is_finite() && *v > 0.0).collect();
        s.sort_by(f64::total_cmp);
        s.iter().copied().find(|v| *v + 1e-6 >= need).or_else(|| s.last().copied())
    }

    /// A mesh's flat (horizontal) faces as plan polygons, with their height.
    pub(crate) fn flat_faces(m: &Mesh) -> Vec<(Vec<Vec2>, f64)> {
        let mut out = Vec::new();
        for f in m.faces.iter().take(100_000) {
            let pts: Vec<Vec3> = f.v.iter().filter_map(|i| m.vertices.get(*i as usize).copied()).collect();
            if pts.len() < 3 {
                continue;
            }
            let z = pts.iter().map(|p| p.z).sum::<f64>() / pts.len() as f64;
            if !pts.iter().all(|p| (p.z - z).abs() < 1e-6) {
                continue;
            }
            let poly: Vec<Vec2> = pts.iter().map(|p| Vec2::new(p.x, p.y)).collect();
            if cadaddy_geom::shoelace(&poly).abs() > 1e-9 {
                out.push((poly, z));
            }
        }
        out
    }

    /// The up-facing faces of a mesh as polygons (plan) and their top height.
    #[allow(dead_code)]
    pub(crate) fn top_faces(m: &Mesh) -> Vec<(Vec<Vec2>, f64)> {
        let mut out = Vec::new();
        for f in m.faces.iter().take(100_000) {
            let pts: Vec<Vec3> = f.v.iter().filter_map(|i| m.vertices.get(*i as usize).copied()).collect();
            if pts.len() < 3 {
                continue;
            }
            let poly: Vec<Vec2> = pts.iter().map(|p| Vec2::new(p.x, p.y)).collect();
            let a = cadaddy_geom::shoelace(&poly);
            let z = pts.iter().map(|p| p.z).sum::<f64>() / pts.len() as f64;
            let flat = pts.iter().all(|p| (p.z - z).abs() < 1e-6);
            if flat && a > 1e-9 {
                out.push((poly, z));
            }
        }
        out
    }
}

/// A number at the start of a rule's text (`16`, `16" o.c.`, `24 in`).
pub(crate) fn lead_num(v: &str) -> Option<f64> {
    let t: String = v.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    t.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6410: a piece whose builder shapes its body (a floor finish over its room) draws its
    /// outline, not the seams inside its flat surfaces.
    #[test]
    fn a_shaped_body_draws_no_seam_inside_a_flat_surface() {
        use cadaddy_doc::{MeshFace, MeshKind};
        let v = |x: f64, y: f64| Vec3::new(x, y, 0.0);
        // A flat square split into two triangles along its diagonal.
        let m = Mesh {
            vertices: vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)],
            faces: vec![MeshFace { v: vec![0, 1, 2], hidden: 0 }, MeshFace { v: vec![0, 2, 3], hidden: 0 }],
            kind: MeshKind::Polyface,
        };
        assert_eq!(m.edges().len(), 5);
        let mut p = Piece::new("finishes", "flooring", "carpet", "Level 1", Source::computed());
        p.custom = Some(m);
        assert_eq!(body(&p).edges().len(), 4, "the square's outline only");
    }

    #[test]
    fn rules_read_and_cite_their_sources() {
        let r = Rules::default();
        assert_eq!(r.num("framing.stud_spacing_in", 0.0), 16.0);
        assert!(r.source_text("framing.stud_spacing_in").contains("16\" o.c."));
        // A key with no source of its own takes the nearest shorter key's.
        assert!(r.source_text("drywall.sheet_lengths_ft").contains("trade stock"));
        assert_eq!(r.nums("drywall.sheet_lengths_ft"), vec![8.0, 9.0, 10.0, 12.0]);
        assert_eq!(r.source("drywall.screws_per_sf").kind, SourceKind::Default);
        assert_eq!(r.source("firestopping.item").kind, SourceKind::Rule);
    }

    #[test]
    fn a_project_rule_overrides_the_data_and_says_so() {
        let mut r = Rules::default();
        r.set("framing.stud_spacing_in", json!(24), "project rule custom/trade:framing.stud_spacing_in: 24", "project");
        assert_eq!(r.num("framing.stud_spacing_in", 0.0), 24.0);
        assert!(!r.is_default("framing.stud_spacing_in"));
        assert_eq!(r.source("framing.stud_spacing_in").kind, SourceKind::Rule);
        // A source key can't be set as a value.
        r.set("framing.stud_spacing_in_source", json!("x"), "y", "project");
        assert!(r.source_text("framing.stud_spacing_in").starts_with("project rule"));
    }

    #[test]
    fn a_dropped_hosts_pieces_go_with_it() {
        let mut d = Drawing::default();
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), 1.0, 0.0, 1.0);
        let tags = super::super::wallgen::tag(cadaddy_walk3d::Part::Wall, "L1", Handle(0x77));
        let wall = d.add(&Space::Model, Common { xdata: tags.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap();
        let mut batch = Batch::default();
        for host in [Some(wall), None] {
            let mut p = Piece::new("framing", "stud", "a stud", "L1", Source::computed());
            p.host = host;
            p.blocks.push(Block::new(Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 1.0, 0.0, 1.0));
            batch.push(p);
        }
        let e = emit(&mut d, &batch);
        assert_eq!(e.by_trade.get("framing").and_then(|m| m.get("stud")), Some(&2));
        // Its source tag is its host's source: the same from build to build.
        assert!(d.model.iter().filter(|x| is_trade_piece(x)).any(|x| host_tag(x) == Some("77")));
        assert_eq!(drop_hosted(&mut d, &[wall]), 1);
        assert_eq!(d.model.iter().filter(|x| is_trade_piece(x)).count(), 1);
        assert_eq!(drop_hosted(&mut d, &[]), 0);
    }

    /// Q6821: a piece laid by a layout whose length and item a person corrected as properties (no
    /// override recorded for it, as a model whose override store was lost has it): laid again, its
    /// like new piece takes the person's length and item over, the layout's length beside it.
    #[test]
    fn a_relay_keeps_what_a_person_set() {
        let mut d = Drawing::default();
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(0.0, 0.0), Vec2::new(120.0, 0.0), 6.0, 0.0, 96.0);
        let tags = super::super::wallgen::tag(cadaddy_walk3d::Part::Wall, "L1", Handle(0x77));
        let wall = d.add(&Space::Model, Common { xdata: tags.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap();
        let base = |len: f64| {
            let mut p = Piece::new("finishes", "base", "4\" base", "L1", Source::computed());
            p.host = Some(wall);
            p.length_ft = len;
            p.blocks.push(Block::new(Vec2::new(0.0, 3.25), Vec2::new(120.0, 3.25), 0.5, 0.0, 4.0));
            p
        };
        let mut first = Batch::default();
        first.push(base(10.0));
        let made = emit(&mut d, &first).made;
        let Some(h) = made.first().copied() else { panic!("a base piece") };
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set("length_ft", Prop::new(9.5, Source::user()));
            ps.set("item", Prop::new("RB-1 rubber base", Source::user()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        let hosts: HashMap<String, Handle> = [(wall.hex(), wall)].into_iter().collect();
        let mut again = Batch::default();
        again.push(base(10.25));
        let r = replace_on(&mut d, &again, &hosts, Some("finishes"), false, 1.0);
        assert_eq!((r.gone, r.carried), (1, 1));
        let pieces: Vec<Props> = d.model.iter().filter(|e| is_trade_piece(e)).map(|e| props::read(&e.common.xdata)).collect();
        assert_eq!(pieces.len(), 1);
        let len = pieces[0].get("length_ft").cloned();
        assert!(len.as_ref().is_some_and(|p| p.text() == "9.5" && p.source.kind == SourceKind::User), "{:?}", pieces[0]);
        assert_eq!(pieces[0].get("layout:length_ft").map(|p| p.text()).as_deref(), Some("10.25"), "{:?}", pieces[0]);
        assert_eq!(pieces[0].get("item").map(|p| p.text()).as_deref(), Some("RB-1 rubber base"));
    }

    #[test]
    fn helpers() {
        assert_eq!(inches_text(0.625), "5/8\"");
        assert_eq!(inches_text(3.625), "3 5/8\"");
        assert_eq!(inches_text(12.0), "12\"");
        assert_eq!(inches_text(f64::NAN), "");
        assert_eq!(num_text(1.23456), "1.2346");
        assert_eq!(num_text(2.0), "2");
        assert_eq!(geo::stock_cuts(25.0, 10.0), vec![(10.0, false), (10.0, false), (5.0, true)]);
        assert!(geo::stock_cuts(f64::INFINITY, 10.0).is_empty());
        assert_eq!(geo::stock_for(8.5, &[8.0, 9.0, 10.0]), Some(9.0));
        assert_eq!(geo::stock_for(30.0, &[8.0, 12.0]), Some(12.0));
        assert_eq!(geo::merge(vec![(0.0, 1.0), (0.5, 2.0), (3.0, 4.0)]), vec![(0.0, 2.0), (3.0, 4.0)]);
        let sq = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)];
        let spans = geo::inside_spans(&sq, Vec2::new(-5.0, 5.0), Vec2::new(1.0, 0.0));
        assert_eq!(spans.len(), 1);
        assert!((spans[0].0 - 5.0).abs() < 1e-9 && (spans[0].1 - 15.0).abs() < 1e-9);
        assert!(trade_eq("Studs", "framing") && trade_eq("gyp", "drywall") && !trade_eq("paint", "drywall"));
        assert_eq!(lead_num("16\" o.c."), Some(16.0));
        assert_eq!(rule_value("24"), json!(24));
        assert_eq!(rule_value("[8, 10]"), json!([8, 10]));
        assert_eq!(rule_value("vertical"), json!("vertical"));
    }
}
