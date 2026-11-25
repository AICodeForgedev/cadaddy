//! The deterministic prescreen (Q6124): what a Validate run can measure without an agent, so the
//! judge starts from numbers instead of reading meshes.
//!
//! - `validate.prescreen {scope?, area?, room?, level?, rules?, all?, cursor?, limit?, path?,
//!   force?}` → findings in the shape of `validate.report`'s (rule, handle, verdict, issue,
//!   expected, found, confidence, severity) with what was measured:
//!   - **G-HOST**: every wall-hosted element (the kinds the rule names) against the nearest built
//!     wall of its level: which wall, which face, how far off that face (inches; negative inside
//!     the wall). Off by more than the rule's `plan_in`, or no wall within 10 ft, is a `fail`.
//!   - **G-HEIGHT**: every wall-height element's height above its floor against the height the
//!     documents give ([`super::validate_height`]: an AFF note tied to it on its plan, the
//!     interior elevation that shows it, the legend row of its mark or kind, the schedule row of
//!     its mark, the general notes of its trade, then the project rules `validate.height.<mark|kind>`
//!     and `mounting_height`), each with its source (sheet, point, words). Off by more than
//!     `height_in` is a `fail`; a model height that is a default no document gives is a
//!     `default` (severity low).
//!   - **G-PRESENT**: every room in scope against what the prints show in it
//!     ([`super::validate_present`]): a typical room's unit type's enlarged plans (turned and
//!     mirrored as the room's layout fit says), else its level's trade plans. Each symbol is
//!     matched to the nearest model element of the same resolved kind within the rule's
//!     `plan_in` (a `pass`, naming the element and how far off it is), else it is `missing` with
//!     its sheet, its sheet point and its place in the room; an element of a trade those plans
//!     show that no symbol stands for is `extra` (low), unless it was read from a sheet not
//!     placed on its level's plan (then it is counted as not compared in `unmeasured`). An
//!     element on a wall's line, outside every room, is the room on its side of the wall. Then
//!     each room type's project-rule set: each item counted in the room (`missing` when fewer,
//!     `extra` when more than an exact count). `present` counts the rooms and verdicts per room
//!     type and per level, and the rooms by what gave their set.
//!   - **E-RECEPT-TR**: every receptacle in a room the rule's code scope covers (a guest room,
//!     dwelling unit…: [`super::validate_tr`]) against its tamper-resistance fact: `pass` when
//!     its product record, its own type tag or legend row, or a blanket note says TR; `fail`
//!     when known not TR; `unsure` (and counted in `unmeasured`) when nothing says.
//!   - **E-LUM-TYPE, E-LUM-CONTROL, E-SWITCH-LEG, E-SWITCH-DIM, E-SWITCH-3WAY, E-LUM-COUNT**:
//!     switches and lights ([`super::validate_lighting`]): each luminaire's type against the
//!     fixture schedule and the submittal (`conflict`, citing both, where they disagree), its
//!     control by switch leg, each control's leg, each dimmer's drivers, each 3-way's mate, and
//!     the plan's symbols per room against the model's. The job's own conflict review items
//!     about lighting are carried in as `conflict` findings (source `build`).
//!   - **G-KEYNOTE**: every plan keynote marker in scope whose note calls for an object
//!     ([`super::validate_keynote`]: a box of a size, a device, conduit of a size and route, a
//!     sleeve) against the model within the rule's `route_ft` of the marker: `pass`, `fail` (a
//!     box or conduit of another size, conduit off its route), `missing`, or `unsure` (a size or
//!     route nothing measures); the rated walls and floors keynote conduit passes are listed with
//!     the rating its firestopping keeps.
//!   - **G-PRODUCT, G-PRODUCT-CODE**: every product's record field by field against its
//!     submittal and specification section, and every receptacle's code-required features where
//!     it is (tamper-resistant, GFCI judged on its whole circuit, weather-resistant), from the
//!     code rules data the build applies too ([`super::validate_product`]). `products` counts
//!     them per kind and per field; a field the model doesn't know is `unsure`.
//!   - **G-UNDERGROUND**: every callout of the documents for work below grade or under the slab
//!     ([`super::validate_underground`]) against the model's buried runs and the underground
//!     sheets (size, count, material, least depth): `pass`, `fail`, `missing` (no run, or none
//!     an underground sheet shows), `unsure` (a material the model doesn't say); each run
//!     CADaddy proposes `proposed` (never a pass) with its review item; each buried run nothing
//!     accounts for `extra`; each stub-up two dimensions from a slab edge or a grid line on its
//!     sheet's stub-up schedule (`pass`, else `fail`).
//!   - **E-GEAR-SPACE / E-GEAR-FILL / E-GEAR-SIZE**: each piece of electrical gear's working space,
//!     headroom and dedicated space, the raceways, gutter, bending space and lugs of what lands on
//!     it, and its box against the submittal's ([`super::validate_gear`]), recomputed from the
//!     documents; **E-GEAR-BATH**: a panel of a guest room or dwelling whose front is in a
//!     bathroom (NEC 240.24(E), [`super::bathgear`]: the fixtures the plans draw in that space).
//!   - **E-CONDUIT-CONTINUITY / E-CONDUIT-FILL / E-BOX-FILL / E-DERATE / E-VDROP / E-METHOD /
//!     G-CLASH / E-TAKEOFF**: the routed branch circuits ([`super::validate_conduit`]), recounted
//!     from the model's own pieces (sticks, wires, cables, boxes), never from the router's
//!     report; the router's clash items are carried in (source `build`).
//!   - **G-VE-TIER / G-VE-AREA / G-VE-COST / G-VE-RFI / G-VE-DESIGN**: the value-engineering
//!     recommendations ([`super::validate_value`]): each option's tier against the
//!     specification's paragraph and the code rule it cites, where its cable runs, its savings
//!     recomputed from the model's pieces and the price book, its RFI, and the as-designed model
//!     unchanged by any scenario not approved.
//!   - **E-EQUIP-ELEC**: each equipment connection's protection, conductors, conduit fill,
//!     disconnect and SCCR against its latest approved submittal (re-read) and the code rules
//!     data, the revision the model follows, and the build's `equipment_electrical` RFIs matched
//!     against the verdicts ([`super::validate_equip`]).
//!   - **E-LUM-SCHEDULE**: the light fixture schedule and the lighting submittals read again
//!     ([`super::validate_fixtures`]): each luminaire against its type's schedule row (basis of
//!     design, lamp, VA, voltage, installation), each scheduled type's approved submittal product
//!     against its basis of design (maker family and series), the types on no plan or no
//!     schedule, and the build's lighting RFIs about fixture types matched against the verdicts.
//!
//! Project-rule sets are never built in: domain `custom`, key
//! `prescreen.expect.<room type>`, value a list such as
//! `panel=1; ptac=1; exhaust_fan@ceiling=1; receptacle=4+; water_closet|toilet=1`. An item is
//! one or more names (`|`: any of them; a kind word, a type mark, `EF-*` a mark pattern), an
//! optional mounting (`@wall`, `@ceiling`, `@floor`) and a count (`N`, or `N+` for at least N).
//! The room type is matched against the room's name (`guest room` matches `GUEST ROOM 214`)
//! and its unit type (`unittypes`: the type's id or name); the longest key that matches wins.
//!
//! A rule applies to an element by its kind, its BIM category or its mark. A generic element
//! (the job's devices are kind `device` with the plan tag as their mark) is read as what its
//! records, the job's legend and tables or the project's `validate.kind.<mark>` rules say it is
//! ([`super::validate_kind`]). `checked` lists every rule run (0 when it found nothing to
//! check); `unmatched` counts, by kind and mark, the elements no rule naming kinds applies to,
//! and `unmeasured` the ones a rule applies to but could not measure, by why (G-HEIGHT: kind by
//! kind, `<kind>: no height in any document …`, so it lists only kinds no document gives a
//! height).
//!
//! The same numbers go into each packet's `objects.json` (`prescreen`) and the Validate run's
//! pre-screen counts. The tolerances, severities and on/off of G-HOST, G-HEIGHT and G-PRESENT
//! are the project's (`validate.rules.set`).

use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_doc::projrules::{ProjectRules, RuleDomain};
use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_walk3d::BuildingSpec;
use cadaddy_walk3d::validate::{self as v, Model, ModelWall, Mounting, Prints, WallSpan};
use serde_json::{Value, json};

use super::agentready::ANSWER_MAX;
use super::bspec::current;
use super::validate::{Frame, model_of, prints_of, stored_host};
use super::validate_govern as vg;
use super::validate_height::{self as vh, DocHeights};
use super::validate_kind::Kinds;
use super::validate_packet::{Area, compass, grow, inside, point_in, pt, r2, seg_dist};
use super::validate_present as vp;
use super::validate_rules::{self as vr, Effective};
use super::*;
use crate::{Result, Session};

pub const CMD: &str = "validate.prescreen";
/// The project-rule key prefix of a room type's expected set.
pub const EXPECT_PREFIX: &str = "prescreen.expect.";
/// The rules the prescreen measures.
pub const RULES: [&str; 36] = [
    "G-HOST",
    "G-HEIGHT",
    super::underceiling::CHECK,
    super::walllayout::RULE,
    "G-PRESENT",
    super::validate_tr::RULE,
    super::validate_lighting::TYPE,
    super::validate_lighting::CONTROL,
    super::validate_lighting::LEG,
    super::validate_lighting::DIM,
    super::validate_lighting::THREE_WAY,
    super::validate_lighting::COUNT,
    super::validate_keynote::RULE,
    super::validate_product::RULE,
    super::validate_product::CODE,
    super::validate_underground::RULE,
    super::validate_gear::SPACE,
    super::validate_gear::FILL,
    super::validate_gear::SIZE,
    super::validate_gear::BATH,
    super::validate_conduit::CONTINUITY,
    super::validate_conduit::FILL,
    super::validate_conduit::BOX_FILL,
    super::validate_conduit::DERATE,
    super::validate_conduit::VDROP,
    super::validate_conduit::METHOD,
    super::validate_conduit::CLASH,
    super::validate_conduit::TAKEOFF,
    super::validate_coverage::RULE,
    super::validate_value::TIER,
    super::validate_value::AREA,
    super::validate_value::COST,
    super::validate_value::RFI,
    super::validate_value::DESIGN,
    super::validate_equip::RULE,
    super::validate_fixtures::RULE,
];
/// An element this close to a symbol (inches) was placed from it: no independent measure.
const OWN_SOURCE_IN: f64 = 1e-3;
/// How far a wall is looked for round an element, feet.
pub const HOST_SEARCH_FT: f64 = 10.0;
/// A built part whose top is this close under its level's ceiling, inches, is at the ceiling.
const CEILING_BAND_IN: f64 = 12.0;
/// Items of one expected set, and the largest count, at most.
const MAX_EXPECT_ITEMS: usize = 50;
const MAX_COUNT: u32 = 1_000;
/// Longest room type and item name.
const MAX_NAME: usize = 60;
/// Elements and built parts looked at, at most.
const MAX_ELEMENTS: usize = 200_000;
/// Objects looked at, at most: every one (as [`super::validate::MAX_ENTITIES`]).
const MAX_ENTITIES: usize = super::validate::MAX_ENTITIES;
const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 50;
/// Findings written to `path`, at most.
const MAX_WRITTEN: usize = 200_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new(CMD, "Validation Prescreen", run_prescreen).long()
            .params("{scope?: area|room|level|building|selection (from what is given; building when nothing is), area?: id from validate.areas | {area: [x0,y0,x1,y1] (feet), level}, room?: number or name, level?: name, rules?: [G-HOST|G-HEIGHT|G-CEILING-CLEAR|G-LAYOUT|G-PRESENT|E-RECEPT-TR|E-LUM-TYPE|E-LUM-CONTROL|E-SWITCH-LEG|E-SWITCH-DIM|E-SWITCH-3WAY|E-LUM-COUNT|G-KEYNOTE|G-PRODUCT|G-PRODUCT-CODE|G-UNDERGROUND|E-GEAR-SPACE|E-GEAR-FILL|E-GEAR-SIZE|E-GEAR-BATH|E-CONDUIT-CONTINUITY|E-CONDUIT-FILL|E-BOX-FILL|E-DERATE|E-VDROP|E-METHOD|G-CLASH|E-TAKEOFF|G-COVERAGE|G-VE-TIER|G-VE-AREA|G-VE-COST|G-VE-RFI|G-VE-DESIGN|E-EQUIP-ELEC|E-LUM-SCHEDULE], all?: bool (list the passes too), cursor?: n, limit?: n (20, at most 50), path?: JSON file for every finding, value_engineering?: path (a ve.study answer as JSON, or a job result holding value_engineering; default the job's BIM stage), price_book?: path (the cost DB or private price book, .csv or .json, labor in dollars, that G-VE-COST prices again from; default the study's price book, else the job's cost DB), force?: bool} → {scope, areas, rooms, elements, checked: {rule: {pass, fail, missing, extra, unsure, conflict}} (every rule run, 0 when it found nothing to check), unmatched: {elements, kinds: {kind: n}, marks: {mark: n}, handles, why} (elements no rule naming kinds applies to), unmeasured: {rule: {why: n}} (G-HEIGHT: kind by kind), total, problems, findings: [{id, rule, handle?, kind?, kind_from?, mark?, verdict (G-HEIGHT: pass|fail|default; E-RECEPT-TR: pass|fail|unsure; lighting: pass|fail|unsure|conflict; G-KEYNOTE: pass|fail|missing|unsure; G-PRODUCT, G-PRODUCT-CODE: pass|fail|unsure, with `check` the field or feature; G-UNDERGROUND: pass|fail|missing|extra|proposed|unsure; E-GEAR-*: pass|fail|unsure|conflict, the gear's `tag` and `measured.check` (E-GEAR-BATH: pass|fail|unsure, `measured.faces` the side its front looks to and `measured.bathroom` the basin and fixture that make the space one); the conduit rules: pass|fail|unsure with `measured.check`; G-COVERAGE: pass|fail|unsure, `kind` the kind's words; G-VE-*: pass|fail|unsure with the `scenario` and its `tier`; E-EQUIP-ELEC: pass|fail|unsure|missing|extra, the connection's `tag` and `measured.check` protection|conductors|conduit_fill|disconnect|sccr|revision with `measured.submittal` (values, cite, page, status, revision), `measured.model` (panel, circuit, disconnect) and `measured.recomputed`; E-LUM-SCHEDULE: pass|fail|unsure|missing|extra with `measured.check` row (a luminaire: `measured.row` its type's row as read, `measured.fields` each field with the model's value and where it came from)|scheduled|on_plan|submittal|submitted|fields|quantity (a type: `tag`, `measured.row`, `measured.submittal` with its page, stamp and revision, `measured.working`), an RFI's `measured.rfi`), issue, expected, found, measured (G-HEIGHT: aff_in, to: centre|top|bottom (the point of the element compared: a height to its top at its top), expected_in, off_in, expected_from, expected_source: {in, from: plan_note|elevation|legend|schedule|general_note|project_rule, what, sheet, at, text}, model_height_from: document|default|rule|user|computed|model), expected_source?, documents? (a conflict's two sides), confidence, severity, area?, level, at?, source: \"prescreen\" | \"build\"}], next?, walls: {elements, pieces, over_openings, unmeasured: {walls, why: {why: n}, first}} (the walls G-HOST measures against: pieces on the floor, pieces over an opening, walls whose footprint gives no centreline), outside_floors: {count, flagged, by_part: {part: n}, elements?: [{handle, part, level, at_ft, outside_ft, flagged}] (in the path file)} (every built element more than 2 ft outside its level's footprint, its floor and its shell inside the exterior walls, and whether the build flagged it misplaced), rooms_without_set, no_room: {elements, first: [{handle, kind, level, at, nearest_area, off_ft}]} (elements in no area of their level, outside every room and more than a foot off any room's wall line; all of them in the `path` file), present: {by_room_type: {type: {rooms, pass, missing, extra}}, by_level: {level: {…}}, rooms_by_basis: {enlarged_plan, trade_plan, project_rule}}, products?: {by_kind: {kind: {elements, with_product_data, no_product_data, by_field: {field: {pass, fail, unsure, accuracy}}, accuracy}}, by_field} (G-PRODUCT and G-PRODUCT-CODE), coverage?: {kinds_defined, by_verdict, zero_in_model, unexplained_groups, kinds: [{kind, name, plan_marks, by_sheet, model, verdict}]} (G-COVERAGE; the whole table, with each kind's sources, levels, typical plans and elements, in the `path` file), fixtures?: {types: [{type, plan, model, row, submittal, verdicts, luminaires}], schedule: {tables, types, pages_read, no_substitutions}, submittals: {files, types}, rfis: {confirmed, disputed, not_recomputed}} (E-LUM-SCHEDULE), governing?: {deferring_sheets: {sheet: {sends, note}}, rooms, rooms_laid, elements_placed, elements_off, noted_spots_untaken, views} (where a sheet's notes send its devices' locations or heights to the architecture's drawings: that sheet's spots and notes are reference, the architecture's unit plan of each typical room governs — its symbols and the AFF note each one's leader labels, laid on the room by its walls — G-HEIGHT measures against that note first (measured.authority), G-LAYOUT check `governing` against that spot, G-PRESENT `unsure` for a noted spot no element took), disabled, ms}: the deterministic checks that need no agent — each wall-hosted element's distance to its wall face (G-HOST: its stored host wall first, else the nearest wall there at its height; under a wall piece over an opening it is in the opening), each element's height above its floor against the height the documents give (an AFF note by it, the interior elevation, the legend, a schedule, the general notes, project rules validate.height.<mark|kind>) (G-HEIGHT), each wall-mounted element's top against the underside of its room's finished ceiling less its clearance (a legend's or schedule's `x in below ceiling`, else 2 in; G-CEILING-CLEAR: unsure when no ceiling is known over it), and each room against what the prints show in it — its unit type's enlarged plans turned as its layout fit says, else its level's trade plans: each symbol matched to an element of the same kind within plan_in, else missing (sheet, sheet point, place in the room); elements no symbol stands for extra — and each room type's project-rule set (`prescreen.expect.<room type>`) (G-PRESENT), and each receptacle in a guest room, dwelling unit or other room the code lists against its tamper-resistance fact from its product record, type tag, legend row or a blanket note (E-RECEPT-TR: unsure when nothing says), and the lighting: each luminaire's type against the fixture schedule and the submittal (E-LUM-TYPE: a conflict, citing both, where the documents disagree), its control (E-LUM-CONTROL: none needed when emergency or unswitched), each control's switch leg (E-SWITCH-LEG), each dimmer's drivers (E-SWITCH-DIM), each 3-way switch's mate (E-SWITCH-3WAY) and the plan's luminaire and control symbols per room against the model's (E-LUM-COUNT); the job's own conflict review items about lighting come in as conflicts (source build); and each plan keynote marker whose note calls for a box of a size, a device, conduit of a size and route or a sleeve against the model within route_ft of the marker (G-KEYNOTE: pass, fail for a wrong size or route, missing, unsure when a size or route can't be measured; rated walls and floors the conduit passes listed with the rating to keep); and each product's record field by field against its submittal and specification — maker in the approved list (submittal first, else the spec's makers), the submitted catalog number, colour/finish, configuration, rating, required features (G-PRODUCT: unsure \"no product data\" when the model doesn't know a field, counted per kind) — and each receptacle's code-required features by location from the code rules data: tamper-resistant in guest rooms and dwellings, GFCI judged on its whole circuit with the breaker read from the panel schedule (a GFCI receptacle on a GFCI breaker fails as double protection; where GFCI is needed on a standard breaker it must be a GFCI device or on the load side of one, named), weather-resistant outdoors (G-PRODUCT-CODE: unsure \"breaker type unknown\" when the circuit or its breaker isn't known); and each callout of the documents for buried work against the model's runs below the slab and the underground sheets (G-UNDERGROUND: pass, fail for another size, count or material or too shallow, missing when no run or no underground sheet has it, unsure; each run CADaddy proposes `proposed`, never a pass, with its review item; a buried run nothing accounts for `extra`; each stub-up two dimensions from a slab edge or a grid line, else fail); and each piece of electrical gear against NEC 110.26 and its documents, recomputed from the schedules, the one-line and the gear submittals (re-read when the job's are on this machine), never from the build's own gear review: E-GEAR-SPACE its working space (depth by its voltage to ground — unsure where only condition 1 holds or the voltage isn't known — width, height, clear of walls, equipment and door swings; a door whose swing nothing gives is unsure), headroom and dedicated space (no duct or pipe over it to 6 ft above); E-GEAR-FILL the raceways each side takes on its conduit area (drawn in the submittal; else the box less the rule's margins, a pass only with half to spare), the gutter fill (NEC 312.8), the bending space (NEC 312.6) and the lugs against each feeder's parallel sets, size and metal (gutter or bending dimensions the documents don't give: unsure, never a pass), and the feeders its schedule names without a record; E-GEAR-SIZE its built box against the submittal's; E-GEAR-BATH each panel or load center in a guest room, guest suite or dwelling unit against NEC 240.24(E): fail when its front (the side it faces, out from its face) is in a bathroom — a basin and a toilet, urinal, tub or shower drawn in that space, no wall or door between (the fixtures where the architectural plans draw them, never their tags) — unsure when only fixtures at their tags or a toilet or tub with no basin (a split bath) make it one; the build's conflict review items about gear come in as conflicts (source build); and the routed branch circuits recounted from the model's own pieces, never from the router's report: E-CONDUIT-CONTINUITY each device joined end to end to its panel by its circuit's raceway, every drop ending on its box (within touch_in); E-CONDUIT-FILL each raceway's wires against NEC Chapter 9 (40% over two conductors); E-BOX-FILL each box's entering conductors, grounds and yoke (314.16) against its volume; E-DERATE each raceway's current-carrying conductors and the 310.15(C)(1) factor against the schedule's breakers; E-VDROP each circuit's length along its raceway from its panel to its farthest device against the drawing's length table, else 3%; E-METHOD each run's wiring method against the specification's table for its area; G-CLASH each stick against ducts, pipes, structure, equipment, other conduit and the gear's working space by the rules' clearances, the router's clash items carried in (source build); E-TAKEOFF the stored count index and conduit.takeoff against a recount within takeoff_pct (1%); and, kind by kind, every kind the documents define (legend and schedule rows, abbreviation lists, keynotes, the print inventory's kinds) against the model, independently of the build's counts: its tags, sample symbols and keynote markers on the plans (per sheet and level, a floor plan and an enlarged plan deduped by registration, a typical unit plan once per room of its type) against the model's elements of that kind (G-COVERAGE: fail, ranked first, for marks and zero elements, and for a kind the electrical, fire alarm or low-voltage sheets connect to (power, a circuit, a module, a data drop) with zero elements, even when its trade is by others; fail for a count off by more than count_abs / count_share; unsure for the print inventory's unexplained marks repeated on several plan sheets, a likely missing kind); and the value-engineering recommendations (the job's study, the drawing's scenarios): G-VE-TIER an ALLOWED NOW option permitted by both the specification's paragraph for every area its pieces are in and a code rule it cites (rules data: construction types, concealed, thermal barrier, areas never allowed), all conditions met; one the specification contradicts must be NEEDS RFI; G-VE-AREA no NM or other cable option where its method is never used (rules data: NM never in common, exposed, plenum or below-slab areas), each cable piece placed by its room, the design piece beside it, its circuit's area, its ceiling and its height; G-VE-COST the savings recomputed from a recount of the model's pieces and the price book within cost_pct (1%), man-hours = labor $ ÷ the stated rate; G-VE-RFI each NEEDS RFI option's method-choice RFI with its citations and the design's intent; G-VE-DESIGN the as-designed model unchanged by any scenario not approved (RFI) or chosen (allowed now); and each equipment connection against its latest approved submittal (re-read; a scanned one through an agent's `equip:<TAG>` answer citing its page) and the code rules data, never the build's own checks (E-EQUIP-ELEC: protection no larger than the maker's maximum and of its fuse class, conductors at least its MCA or 125% of its full-load amps, conduit fill, the disconnect's rating and type, its SCCR against its source's available fault current, the revision the model follows; a value nothing gives is unsure; a failure the build raised no `equipment_electrical` RFI for is `missing`, an RFI with no failure `extra`); and the light fixture schedule read again from the sheets by its grid (any column order, one or two sides; the drawing's sheets and the job's pages it doesn't hold) and the lighting submittals read again from the job's folders (the latest revision not sent back), never the build's stored copy (E-LUM-SCHEDULE: each luminaire's basis of design, lamp, VA, voltage and installation against its type's row, a field that differs fails citing the row, a type with no row or a field the model doesn't record unsure; each scheduled type's approved product against its basis of design, the same maker (brands of one maker are one) and series (other options are one product); the schedule's voltage and VA against the submittal's; scheduled types no plan shows, plan types the schedule lacks, submitted types the schedule lacks, the schedule's quantities; a type-level failure the build raised no lighting RFI for is `missing`, a lighting RFI with no failure `extra`, one about a field Validate doesn't recompute `unsure`). Data the model or documents don't give is unsure, never a pass")
            .noundo()
            .files(),
    ]
}

// ---------------------------------------------------------------- small helpers

/// Lower case, words joined by `_`.
fn words(s: &str) -> String {
    let t: String = s.trim().chars().take(200).map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    t.split('_').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("_")
}

/// Does `hay` (words) hold the words of `needle` in a row?
fn has_words(hay: &str, needle: &str) -> bool {
    let (h, n) = (words(hay), words(needle));
    !n.is_empty() && format!("_{h}_").contains(&format!("_{n}_"))
}

fn hash8(s: &str) -> String {
    super::validate_run::hash8(s)
}

// ---------------------------------------------------------------- the host wall

/// Where an element sits against a wall.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WallFace {
    pub wall: String,
    pub wall_type: Option<String>,
    /// The side of the wall the element is on (the face's outward direction).
    pub face: &'static str,
    /// From the face, inches: positive in front of it, negative inside the wall.
    pub off_face_in: f64,
    pub off_centreline_in: f64,
    pub thickness_in: f64,
    /// Along the wall from its first end, feet.
    pub along_ft: f64,
}

impl WallFace {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "wall": self.wall,
            "type": self.wall_type,
            "face": self.face,
            "off_face_in": r2(self.off_face_in),
            "off_centreline_in": r2(self.off_centreline_in),
            "thickness_in": r2(self.thickness_in),
            "along_ft": r2(self.along_ft),
        })
    }
}

/// The wall whose face is nearest `at` (feet) among `walls`, within `reach` feet of the face.
pub(crate) fn nearest_wall<'a>(at: [f64; 2], walls: impl IntoIterator<Item = &'a ModelWall>, reach: f64) -> Option<WallFace> {
    let mut best: Option<(f64, WallFace)> = None;
    for w in walls {
        let half = (w.thickness_in / 24.0).max(0.0);
        let (lo, hi) = ([w.a[0].min(w.b[0]), w.a[1].min(w.b[1])], [w.a[0].max(w.b[0]), w.a[1].max(w.b[1])]);
        if !inside(grow([lo[0], lo[1], hi[0], hi[1]], reach + half), at) {
            continue;
        }
        let (dist, q) = seg_dist(at, w.a, w.b);
        let off = dist - half;
        if !off.is_finite() || off > reach {
            continue;
        }
        let better = best.as_ref().is_none_or(|(b, f)| off.abs() < *b - 1e-9 || ((off.abs() - *b).abs() <= 1e-9 && w.id < f.wall));
        if !better {
            continue;
        }
        let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
        let (nx, ny) = (at[0] - q[0], at[1] - q[1]);
        // On the centreline: the wall's left-hand side.
        let face = if nx.hypot(ny) > 1e-6 { compass(nx, ny) } else { compass(-dy, dx) };
        let len = dx.hypot(dy);
        let along = if len > 1e-9 { ((q[0] - w.a[0]) * dx + (q[1] - w.a[1]) * dy) / len } else { 0.0 };
        best = Some((
            off.abs(),
            WallFace {
                wall: w.id.clone(),
                wall_type: w.wall_type.clone(),
                face,
                off_face_in: off * 12.0,
                off_centreline_in: dist * 12.0,
                thickness_in: w.thickness_in,
                along_ft: along,
            },
        ));
    }
    best.map(|(_, f)| f)
}

/// How far above or below a wall piece over an opening an element may be and still be on it,
/// inches.
const SPAN_SLACK_IN: f64 = 2.0;

/// How an element sits against the walls of its level.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hosting {
    /// The face it is measured to: its stored host wall's when that is within the tolerance (or
    /// no wall's is), else the nearest face of a wall that is there at its height.
    pub face: Option<WallFace>,
    /// Where `face` comes from: `stored` (its own host wall record) or `nearest`.
    pub from: &'static str,
    /// No wall is there at its height within the tolerance, but it is on the face line of a wall
    /// piece over an opening (below or above it): that face, and the piece's bottom and top,
    /// inches above the floor.
    pub opening: Option<(WallFace, f64, f64)>,
    /// Its stored host wall when the walls of its level don't have it.
    pub stored_missing: Option<String>,
    /// Its stored host wall when it is on another wall: the host's face (none: no piece of it
    /// within reach at its height) and the host's piece over an opening it is under, if any.
    pub stored_elsewhere: Option<(String, Option<WallFace>, Option<(WallFace, f64, f64)>)>,
}

impl Hosting {
    /// Its findings' `measured`: the face, where it comes from, the opening and the stored host.
    pub(crate) fn to_json(&self, z_in: Option<f64>) -> Value {
        let mut m = match (&self.opening, &self.face) {
            (Some((f, _, _)), _) | (None, Some(f)) => f.to_json(),
            (None, None) => json!({"wall": null, "searched_ft": HOST_SEARCH_FT}),
        };
        m["host_from"] = json!(self.from);
        if let Some((_, bottom, top)) = &self.opening {
            m["opening"] = json!({"wall_from_aff_in": r2(*bottom), "wall_to_aff_in": r2(*top), "element_aff_in": z_in.map(r2)});
        }
        if let Some(h) = &self.stored_missing {
            m["stored_host"] = json!({"wall": h, "why": "not among the built walls of its level; measured to the nearest wall"});
        }
        if let Some((h, face, open)) = &self.stored_elsewhere {
            let why = match (face, open) {
                (_, Some((_, bottom, _))) => format!("its record's wall {h} is only over an opening here (from {:.0} in above the floor)", bottom),
                (Some(f), None) => format!("its record's wall {h} is {:.1} in off; it is on another wall", f.off_face_in),
                (None, None) => format!("its record's wall {h} is not within {HOST_SEARCH_FT} ft at its height"),
            };
            m["stored_host"] = json!({"wall": h, "face": face.as_ref().map(WallFace::to_json), "why": why});
        }
        m
    }
}

/// Where an element at `at` (feet), `z_in` above its floor, sits against `walls` and `spans`
/// ([`Hosting`]): on its stored host wall's face when it is within `tol_in` (G-HOST's plan
/// tolerance) of it; else on the nearest face of a wall there at its height; else, when no
/// such face is within the tolerance, in the opening under a wall piece whose face line it is
/// on, or off its stored host's face (else the nearest one).
pub(crate) fn host_of(at: [f64; 2], z_in: Option<f64>, stored: Option<&str>, walls: &[&ModelWall], spans: &[&WallSpan], tol_in: f64) -> Hosting {
    let at_height = |s: &WallSpan| z_in.is_none_or(|z| z >= s.bottom_in - SPAN_SLACK_IN && z <= s.top_in + SPAN_SLACK_IN);
    let of = |id: Option<&str>, w: &ModelWall| id.is_none_or(|h| w.id.eq_ignore_ascii_case(h));
    let solid = |id: Option<&str>| {
        nearest_wall(
            at,
            walls.iter().copied().filter(|w| of(id, w)).chain(spans.iter().filter(|s| at_height(s) && of(id, &s.wall)).map(|s| &s.wall)),
            HOST_SEARCH_FT,
        )
    };
    let open = |id: Option<&str>| {
        spans
            .iter()
            .filter(|s| !at_height(s) && of(id, &s.wall))
            .filter_map(|s| nearest_wall(at, [&s.wall], HOST_SEARCH_FT).map(|f| (f, s.bottom_in, s.top_in)))
            .min_by(|a, b| a.0.off_face_in.abs().total_cmp(&b.0.off_face_in.abs()).then(a.0.wall.cmp(&b.0.wall)))
    };
    let within = |f: &WallFace| f.off_face_in.abs() <= tol_in;
    let mut out = Hosting { from: "nearest", ..Hosting::default() };
    let mut host = None;
    if let Some(h) = stored.map(str::trim).filter(|h| !h.is_empty()) {
        if walls.iter().any(|w| w.id.eq_ignore_ascii_case(h)) || spans.iter().any(|s| s.wall.id.eq_ignore_ascii_case(h)) {
            host = Some(h);
        } else {
            out.stored_missing = Some(h.to_string());
        }
    }
    let on_host = host.map(|h| (h, solid(Some(h))));
    if let Some((_, Some(f))) = on_host.as_ref().filter(|(_, f)| f.as_ref().is_some_and(within)) {
        out.face = Some(f.clone());
        out.from = "stored";
        return out;
    }
    let near = solid(None);
    if let Some((h, f)) = on_host {
        out.stored_elsewhere = Some((h.to_string(), f.clone(), open(Some(h)).filter(|(o, _, _)| within(o))));
        if near.as_ref().is_some_and(within) {
            out.face = near;
            return out;
        }
        out.opening = open(Some(h)).or_else(|| open(None)).filter(|(o, _, _)| within(o));
        if out.opening.is_some() {
            out.stored_elsewhere = None;
        }
        out.face = f.or(near);
        out.from = if out.face.as_ref().is_some_and(|x| x.wall.eq_ignore_ascii_case(h)) { "stored" } else { "nearest" };
        return out;
    }
    out.opening = open(None).filter(|(o, _, _)| within(o) && near.as_ref().is_none_or(|n| !within(n)));
    out.face = near;
    out
}

/// A through-wall unit's box across its wall ([`through_wall_span`]).
#[derive(Clone, Debug, PartialEq)]
struct ThroughWall {
    wall: String,
    thickness_in: f64,
    /// How far its cabinet stands past the wall's room face, inches.
    cabinet_in: f64,
    face: &'static str,
}

/// Whether a through-wall unit whose plan box is `size_ft` (x by y) and whose middle is `f` off
/// wall `w` goes through that wall (M-THROUGH-WALL, Q6546): its box's back within `tol_in` of the
/// wall's far face and its front at least at the near face. None when it does not.
fn through_wall_span(f: &WallFace, w: &ModelWall, size_ft: [f64; 2], tol_in: f64) -> Option<ThroughWall> {
    let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
    let len = dx.hypot(dy);
    if len.is_nan() || len <= 1e-9 {
        return None;
    }
    // Its box's depth across the wall (the wall's normal), inches.
    let depth = ((dy / len).abs() * size_ft[0] + (dx / len).abs() * size_ft[1]) * 12.0;
    let half_wall = f.thickness_in / 2.0;
    let (back, front) = (f.off_centreline_in - depth / 2.0, f.off_centreline_in + depth / 2.0);
    let ok = depth.is_finite() && (back + half_wall).abs() <= tol_in && front >= half_wall - tol_in;
    ok.then(|| ThroughWall { wall: f.wall.clone(), thickness_in: f.thickness_in, cabinet_in: (front - half_wall).max(0.0), face: f.face })
}

// ---------------------------------------------------------------- expected sets

/// One item of a room type's expected set.
#[derive(Clone, Debug, PartialEq)]
pub struct Expect {
    /// Any of these: kind words, type marks, `EF-*` mark patterns (lower case).
    pub names: Vec<String>,
    pub mount: Option<Mounting>,
    pub count: u32,
    /// `N+`: at least N.
    pub at_least: bool,
    /// As written.
    pub text: String,
}

impl Expect {
    fn label(&self) -> String {
        let mut s = format!("{}{} {}", self.count, if self.at_least { "+" } else { "" }, self.names.join(" or "));
        if let Some(m) = self.mount {
            s.push_str(match m {
                Mounting::Wall => " on a wall",
                Mounting::Ceiling => " in the ceiling",
                Mounting::Floor => " on the floor",
                _ => "",
            });
        }
        s
    }
}

/// Is `key` (a project rule key) a room type's expected set?
pub fn is_expect_key(key: &str) -> bool {
    key.trim().to_ascii_lowercase().starts_with(EXPECT_PREFIX)
}

/// The room type an expected-set key names (words).
fn room_type_of(key: &str) -> String {
    words(key.trim().get(EXPECT_PREFIX.len()..).unwrap_or_default())
}

/// Read an expected set: `kind[|kind…][@wall|@ceiling|@floor]=N[+]`, separated by `;` or `,`.
pub fn parse_expect(value: &str) -> std::result::Result<Vec<Expect>, String> {
    let mut out = Vec::new();
    for part in value.split([';', ',', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        if out.len() >= MAX_EXPECT_ITEMS {
            return Err(format!("an expected set has at most {MAX_EXPECT_ITEMS} items"));
        }
        let (what, n) = part.split_once('=').ok_or_else(|| format!("`{part}`: write it as kind=count (e.g. ptac=1, receptacle=4+)"))?;
        let n = n.trim();
        let (n, at_least) = match n.strip_suffix('+') {
            Some(x) => (x.trim(), true),
            None => (n, false),
        };
        let count: u32 =
            n.parse().ok().filter(|c| *c <= MAX_COUNT).ok_or_else(|| format!("`{part}`: the count must be a whole number from 0 to {MAX_COUNT}"))?;
        let (names, mount) = match what.split_once('@') {
            Some((a, m)) => {
                let mount = match m.trim().to_ascii_lowercase().as_str() {
                    "wall" => Mounting::Wall,
                    "ceiling" => Mounting::Ceiling,
                    "floor" => Mounting::Floor,
                    other => return Err(format!("`{part}`: the mounting `@{other}` is not @wall, @ceiling or @floor")),
                };
                (a, Some(mount))
            }
            None => (what, None),
        };
        let names: Vec<String> = names.split('|').map(|x| x.trim().to_ascii_lowercase()).filter(|x| !x.is_empty()).collect();
        if names.is_empty() {
            return Err(format!("`{part}`: name what is expected (a kind such as ptac or exhaust_fan, or a type mark)"));
        }
        if let Some(bad) = names.iter().find(|x| x.chars().count() > MAX_NAME || x.chars().any(|c| c.is_control())) {
            return Err(format!("`{}`: a name is at most {MAX_NAME} printable characters", bad.chars().take(MAX_NAME).collect::<String>()));
        }
        out.push(Expect { names, mount, count, at_least, text: part.chars().take(200).collect() });
    }
    if out.is_empty() {
        return Err("an expected set lists at least one item (e.g. `panel=1; ptac=1; exhaust_fan@ceiling=1`)".into());
    }
    Ok(out)
}

/// Check a project rule that is an expected set (`project.rules.set` refuses a bad one).
pub fn check_expect_rule(domain: RuleDomain, key: &str, value: &str) -> std::result::Result<(), String> {
    if domain != RuleDomain::Custom {
        return Err(format!("`{key}` is an expected set: set it in domain `custom`"));
    }
    let ty = room_type_of(key);
    if ty.is_empty() || ty.len() > MAX_NAME {
        return Err(format!("`{key}`: name the room type after `{EXPECT_PREFIX}` (e.g. `{EXPECT_PREFIX}guest room`), at most {MAX_NAME} characters"));
    }
    parse_expect(value).map(|_| ())
}

/// The project's expected sets: (room type words, items), and the ones that don't read.
pub(crate) fn expected_sets(pr: &ProjectRules) -> (Vec<(String, Vec<Expect>)>, Vec<(String, String)>) {
    let mut sets = Vec::new();
    let mut bad = Vec::new();
    for e in pr.list_domain(RuleDomain::Custom) {
        if !is_expect_key(&e.key) {
            continue;
        }
        match check_expect_rule(RuleDomain::Custom, &e.key, &e.active.value).and_then(|()| parse_expect(&e.active.value)) {
            Ok(items) => sets.push((room_type_of(&e.key), items)),
            Err(why) => bad.push((e.key.clone(), why)),
        }
    }
    sets.sort_by(|a, b| a.0.cmp(&b.0));
    (sets, bad)
}

// ---------------------------------------------------------------- unit types

/// A room's unit type (`unittypes`): its id, name and hand, and the type as the spec keeps it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UnitOf {
    pub id: String,
    pub name: String,
    pub hand: String,
    pub ty: Value,
    /// How the type's plan lies in this room, as the job laid it (`{rotation_deg, mirrored,
    /// view, by}`), when it was fitted.
    pub fit: Value,
}

/// The building spec's unit instances by level and room number (read once).
#[derive(Default)]
pub(crate) struct Units(HashMap<(String, String), UnitOf>);

impl Units {
    pub(crate) fn of(d: &Drawing) -> Units {
        let mut out = HashMap::new();
        let Some(spec) = d.building_spec.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok()) else { return Units(out) };
        let text = |v: &Value, k: &str| v.get(k).map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string)).unwrap_or_default();
        let types: Vec<&Value> = spec.get("unit_types").and_then(Value::as_array).into_iter().flatten().take(1_000).collect();
        for inst in spec.get("unit_instances").and_then(Value::as_array).into_iter().flatten().take(100_000) {
            let number = Some(text(inst, "number")).filter(|n| !n.is_empty()).unwrap_or_else(|| text(inst, key::ROOM));
            let id = Some(text(inst, "type")).filter(|t| !t.is_empty()).unwrap_or_else(|| text(inst, "unit_type"));
            if number.trim().is_empty() || id.is_empty() {
                continue;
            }
            let ty = types
                .iter()
                .find(|t| text(t, "id").eq_ignore_ascii_case(&id) || text(t, "tag").eq_ignore_ascii_case(&id))
                .map_or(Value::Null, |t| (*t).clone());
            let name = Some(text(&ty, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
            let hand = if text(inst, "hand").eq_ignore_ascii_case("mirrored") { "mirrored" } else { "normal" }.to_string();
            let key = (text(inst, key::LEVEL).trim().to_ascii_lowercase(), number.trim().to_ascii_lowercase());
            let fit = inst.get("fit").cloned().unwrap_or(Value::Null);
            out.entry(key).or_insert(UnitOf { id, name, hand, ty, fit });
        }
        Units(out)
    }

    /// The rectangles of every unit type's own views (sheet units), each once.
    pub(crate) fn view_rects(&self) -> Vec<[f64; 4]> {
        let mut seen: BTreeSet<[u64; 4]> = BTreeSet::new();
        let mut out = Vec::new();
        let mut types: BTreeSet<&str> = BTreeSet::new();
        for u in self.0.values() {
            if !types.insert(u.id.as_str()) {
                continue;
            }
            for r in super::validate_packet::type_view_rects(&u.ty) {
                if seen.insert(r.map(f64::to_bits)) {
                    out.push(r);
                }
            }
        }
        out
    }

    /// The unit type of room `number` on `level` (an instance with no level is any level's).
    pub(crate) fn get(&self, level: &str, number: Option<&str>) -> Option<&UnitOf> {
        let n = number.map(str::trim).filter(|n| !n.is_empty())?.to_ascii_lowercase();
        self.0.get(&(level.trim().to_ascii_lowercase(), n.clone())).or_else(|| self.0.get(&(String::new(), n)))
    }
}

/// The unit type of room `number` on `level`, from the building spec's unit instances.
pub(crate) fn unit_of(d: &Drawing, level: &str, number: Option<&str>) -> Option<UnitOf> {
    Units::of(d).get(level, number).cloned()
}

/// The expected set of a room: the longest room-type key matching its name or unit type.
fn set_for<'a>(sets: &'a [(String, Vec<Expect>)], name: Option<&str>, unit: Option<&UnitOf>) -> Option<&'a (String, Vec<Expect>)> {
    sets.iter()
        .filter(|(ty, _)| {
            name.is_some_and(|n| has_words(n, ty)) || unit.is_some_and(|u| has_words(&u.id, ty) || has_words(&u.name, ty) || words(&u.id) == *ty)
        })
        .max_by(|a, b| {
            (a.0.split('_').count(), a.0.len(), std::cmp::Reverse(&a.0)).cmp(&(b.0.split('_').count(), b.0.len(), std::cmp::Reverse(&b.0)))
        })
}

// ---------------------------------------------------------------- what is measured

/// One element the prescreen looks at: a plan element of the model, or a part the build made
/// that no plan element stands for.
#[derive(Clone, Debug)]
struct Item {
    handle: String,
    /// What it is: its own kind, else what its records, the job's tables or the project say
    /// ([`super::validate_kind`]).
    kind: String,
    /// Where `kind` came from (`element`, `stored`, `bim_type`, `legend`, `symbol_table`,
    /// `project_rule`, `unresolved`).
    kind_from: &'static str,
    /// Its BIM category (IFC class).
    category: Option<String>,
    mark: Option<String>,
    name: Option<String>,
    level: String,
    at: [f64; 2],
    /// Where the documents put it when the build moved it for the field (its `design:location`
    /// correction, Q6252): G-PRESENT finds it at either spot.
    design_at: Option<[f64; 2]>,
    /// Its mounting height (a wall item's centre), inches above the floor.
    z_in: Option<f64>,
    /// A built part's bottom and top, inches above the floor (a height measured to its top or
    /// bottom is compared there).
    z_span_in: Option<(f64, f64)>,
    mounting: Mounting,
    built: bool,
    /// The wall its record says it is on (its own `host_wall`, or its built twin's).
    host: Option<String>,
    /// A built part's plan box, feet (x by y): how deep a through-wall unit is across its wall.
    size_ft: Option<[f64; 2]>,
    /// Its own height record (`mount_height`: read off a print, a note, a legend or a schedule,
    /// or a default the job assumed).
    record: Option<vh::Record>,
    /// A built part its shape puts at the ceiling (its top within a foot of it) whose own
    /// document height puts its middle a foot or more under it (a sconce or exit sign the
    /// schedule mounts at `7'-6" AFF` under an 8' ceiling): G-HEIGHT measures it as a wall item.
    aff_documented: bool,
    /// Its symbol's point on its sheet (model coordinates): plan elements only.
    sheet_at: Option<cadaddy_geom::Vec2>,
    /// The sheet it was read from, when its record says.
    source: Option<String>,
    /// A build proposed it (only a rule or a note calls for it, no document draws it): not
    /// counted as present or as a luminaire.
    proposed: bool,
    /// Proposed by a rule alone (no document names it either): not counted for its kind
    /// (G-COVERAGE).
    rule_only: bool,
}

/// An element's mounting height as its record has it from the documents (not a rule's or a
/// default): inches, and the record's source.
#[cfg(test)]
fn documented_height(e: &cadaddy_doc::Entity) -> Option<(f64, String)> {
    let r = vh::record_of(e).filter(|r| !r.assumed)?;
    let kind = format!("{:?}", r.kind).to_ascii_lowercase();
    Some((r.inches, format!("its record: {kind} {}", r.doc).trim().to_string()))
}

impl Item {
    /// How far it is from `p` (feet): from where it stands, or from where the documents put it
    /// when the build moved it for the field.
    fn dist_to(&self, p: [f64; 2]) -> f64 {
        let d = |q: [f64; 2]| (q[0] - p[0]).hypot(q[1] - p[1]);
        self.design_at.map_or(d(self.at), |q| d(self.at).min(d(q)))
    }

    /// Does item name `n` (lower case) stand for this element?
    fn is(&self, n: &str) -> bool {
        if let Some(prefix) = n.strip_suffix('*') {
            return self.mark.as_deref().is_some_and(|m| m.to_ascii_lowercase().starts_with(prefix));
        }
        has_words(&self.kind, n)
            || self.mark.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(n))
            || self.name.as_deref().is_some_and(|x| has_words(x, n))
    }
}

/// Where an element stands by the documents when the build moved it for the field: its
/// `design:location` correction (model feet, beside its `location`), the move taken back from
/// `at` (the item's point). None when it carries no such correction.
fn design_spot(e: &cadaddy_doc::Entity, at: [f64; 2]) -> Option<[f64; 2]> {
    let ps = cadaddy_doc::props::read(&e.common.xdata);
    let xy = |k: &str| -> Option<[f64; 2]> {
        let v: Vec<f64> = ps.get(k)?.text().split(',').filter_map(|x| x.trim().parse().ok()).collect();
        match v[..] {
            [x, y, ..] if x.is_finite() && y.is_finite() => Some([x, y]),
            _ => None,
        }
    };
    let (design, now) = (xy("design:location")?, xy("location")?);
    let moved = [now[0] - design[0], now[1] - design[1]];
    (moved[0].hypot(moved[1]) > 1e-9).then(|| [at[0] - moved[0], at[1] - moved[1]])
}

/// The plan elements of the model and the parts the build made that no plan element stands for,
/// each with its kind resolved.
fn items(d: &Drawing, sp: &BuildingSpec, model: &Model, frame: &Frame, kinds: &Kinds) -> Vec<Item> {
    let mut out: Vec<Item> = model
        .elements
        .iter()
        .take(MAX_ELEMENTS)
        .map(|e| {
            let ent = cadaddy_doc::Handle::parse_hex(&e.id).and_then(|h| d.model.get(h)).map(|a| a.as_ref());
            let r = kinds.resolve(&e.kind, e.mark.as_deref().or(e.tag.as_deref()), ent);
            Item {
                handle: e.id.clone(),
                mounting: if e.mounting == Mounting::Unknown { v::mounting_of(&r.kind) } else { e.mounting },
                kind: r.kind,
                kind_from: r.from,
                category: r.category,
                mark: e.mark.clone(),
                name: e.fields.get("description").or_else(|| e.fields.get("name")).cloned(),
                level: e.level.clone(),
                at: e.at,
                design_at: ent.and_then(|x| design_spot(x, e.at)),
                z_in: e.z_in,
                z_span_in: None,
                built: false,
                host: ent.and_then(stored_host),
                size_ft: None,
                record: ent.and_then(vh::record_of),
                aff_documented: false,
                sheet_at: ent.and_then(|x| vh::sheet_point(d, x)),
                source: e.source.clone().filter(|s| !s.trim().is_empty()),
                proposed: ent.is_some_and(inferred_work),
                rule_only: ent.is_some_and(rule_only_work),
            }
        })
        .collect();
    let plan: BTreeSet<String> = model.elements.iter().map(|e| e.id.to_ascii_uppercase()).collect();
    // A plan element's built twin may hold its host wall, and its bottom and top.
    let mut twin_host: HashMap<String, String> = HashMap::new();
    let mut twin_span: HashMap<String, (f64, f64)> = HashMap::new();
    const MEP_KINDS: [&str; 6] = ["equipment", "fixture", "device", "light_fixture", "plumbing_fixture", "terminal"];
    let upf = frame.upf();
    for e in d.model.iter().take(MAX_ENTITIES) {
        if out.len() >= MAX_ELEMENTS {
            break;
        }
        if super::wallgen::made_as(e).is_none() {
            continue;
        }
        if let Some(src) = super::bimlook::made_source(e).map(|h| h.hex().to_ascii_uppercase()).filter(|h| plan.contains(h)) {
            if let Some(h) = stored_host(e) {
                twin_host.insert(src.clone(), h);
            }
            let floor = super::elemprops::level_of(e).and_then(|l| sp.level(&l).map(|l| l.elevation_ft));
            if let (EntityKind::Mesh(m), Some(floor)) = (&e.kind, floor)
                && !m.vertices.is_empty()
            {
                let (z0, z1) = m.vertices.iter().take(1_000_000).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.z), b.max(p.z)));
                let (lo, hi) = ((z0 / upf - floor) * 12.0, (z1 / upf - floor) * 12.0);
                if lo.is_finite() && hi.is_finite() && hi >= lo {
                    twin_span.insert(src, (lo, hi));
                }
            }
            continue;
        }
        let Some(kind) = super::elemprops::element_kind(e).filter(|k| MEP_KINDS.contains(&k.as_str())) else { continue };
        // (A built luminaire or plumbing fixture is a device the build made too.)
        let device = Kind::text_is_any(kind.as_str(), &[Kind::Device, Kind::LightFixture, Kind::PlumbingFixture]);
        let kind = super::elemprops::reported_kind(e, kind);
        let Some(level) = super::elemprops::level_of(e) else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let at = frame.built_on(&level, e, b.center());
        let (floor, ceiling) = sp.level(&level).map_or((0.0, 9.0), |l| (l.elevation_ft, if l.ceiling_ft > 0.0 { l.ceiling_ft } else { l.height_ft }));
        let (z_in, z_span_in, height_mounting) = match &e.kind {
            EntityKind::Mesh(m) if !m.vertices.is_empty() => {
                let (z0, z1) = m.vertices.iter().take(1_000_000).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.z), b.max(p.z)));
                let (lo, hi) = ((z0 / upf - floor) * 12.0, (z1 / upf - floor) * 12.0);
                if !lo.is_finite() || !hi.is_finite() {
                    (None, None, Mounting::Other)
                } else if hi >= ceiling * 12.0 - CEILING_BAND_IN {
                    (Some(lo), Some((lo, hi)), Mounting::Ceiling)
                } else if lo <= 6.0 {
                    (Some(lo), Some((lo, hi)), Mounting::Floor)
                } else {
                    (Some((lo + hi) / 2.0), Some((lo, hi)), Mounting::Wall)
                }
            }
            _ => (None, None, Mounting::Other),
        };
        // A part mounted on another element (`MOUNTED_ON`) is on it, whatever its height.
        let mounting = if mounted_on(e).is_some() { Mounting::Other } else { height_mounting };
        // A built part's height record is its own, else the plan element's it was built from.
        let record = vh::record_of(e).or_else(|| super::bimlook::made_source(e).and_then(|h| d.model.get(h)).and_then(|x| vh::record_of(x)));
        // A ceiling-band part its documents mount lower on a wall, and a device its documents
        // mount low on a wall (a receptacle in a unit's sub-base, its box near the floor): judged
        // at their middle against those documents.
        let aff_documented = (mounting == Mounting::Ceiling
            && record.as_ref().is_some_and(|r| !r.assumed && r.inches <= ceiling * 12.0 - CEILING_BAND_IN))
            || (mounting == Mounting::Floor && device && record.as_ref().is_some_and(|r| !r.assumed));
        let c = super::bimlook::classify(d, e);
        let mark = super::validate_kind::mark_of(e);
        let r = kinds.resolve(kind.as_str(), mark.as_deref(), Some(e));
        out.push(Item {
            handle: e.handle.hex(),
            kind: r.kind,
            kind_from: r.from,
            category: r.category,
            mark,
            // What it is in words: its type as read (`water closet WC-1`), else its class's.
            name: cadaddy_doc::props::read(&e.common.xdata)
                .get("type")
                .map(|p| p.text())
                .filter(|t| !t.trim().is_empty())
                .or_else(|| c.map(|c| c.ty)),
            level,
            design_at: design_spot(e, at),
            at,
            z_in,
            z_span_in,
            mounting,
            built: true,
            host: stored_host(e),
            size_ft: Some([b.width() / upf, b.height() / upf]).filter(|s| s.iter().all(|v| v.is_finite() && *v >= 0.0)),
            record,
            aff_documented,
            sheet_at: None,
            source: None,
            proposed: inferred_work(e),
            rule_only: rule_only_work(e),
        });
    }
    for it in out.iter_mut().filter(|it| !it.built) {
        let key = it.handle.to_ascii_uppercase();
        if it.host.is_none() {
            it.host = twin_host.get(&key).cloned();
        }
        it.z_span_in = twin_span.get(&key).copied();
    }
    out
}

/// The property naming the element a built part is mounted on (a valve's switch: the valve).
const MOUNTED_ON: &str = "MOUNTED_ON";

/// The element a built part says it is mounted on (`MOUNTED_ON`), if any.
fn mounted_on(e: &cadaddy_doc::Entity) -> Option<&str> {
    super::bimlook::made_prop(e, MOUNTED_ON).filter(|t| !t.trim().is_empty())
}

/// Whether the build filled an element in by a rule, no document drawing it (Q6216: the model's
/// provenance `inferred`, a note's or a rule's proposal among it): no print shows it, so it is
/// neither present nor extra against the prints.
fn inferred_work(e: &cadaddy_doc::Entity) -> bool {
    super::provenance::of_element(e).is_some_and(|(m, _)| m == cadaddy_walk3d::Made::Inferred)
}

/// Whether only a rule calls for an element (no document names it either): no evidence the
/// documents' kind is in the model.
fn rule_only_work(e: &cadaddy_doc::Entity) -> bool {
    super::bimlook::made_by_rule_only(e) || (inferred_work(e) && !super::bimlook::made_proposed(e))
}

/// The tolerance `name` of a rule, else `default`.
fn tol(r: &Effective, name: &str, default: f64) -> f64 {
    r.rule.tolerance.get(name).copied().filter(|t| t.is_finite() && *t >= 0.0).unwrap_or(default)
}

/// What the prescreen found.
pub(crate) struct Screened {
    /// Problems first (by severity), then passes; each a finding.
    pub findings: Vec<Value>,
    /// Per rule: verdict → count.
    pub checked: BTreeMap<String, BTreeMap<String, u64>>,
    pub elements: usize,
    pub rooms: usize,
    /// Room names (or types) with no expected set.
    pub without_set: BTreeSet<String>,
    pub disabled: Vec<String>,
    pub bad_sets: Vec<(String, String)>,
    /// The elements no rule naming kinds applies to (only the rules for every element do):
    /// how many, by kind and by mark, and the first few.
    pub unmatched: Unmatched,
    /// Per rule: elements it applies to but could not measure, by why.
    pub unmeasured: BTreeMap<String, BTreeMap<String, u64>>,
    /// G-PRESENT's counts per room type and per level.
    pub present: Present,
    /// The elements in no area of their level (outside every room, more than a foot off any
    /// room's wall line): each with the nearest area and how far off it is (Q6160).
    pub no_room: Vec<Value>,
    /// G-PRODUCT's and G-PRODUCT-CODE's counts per kind and per field.
    pub products: super::validate_product::Tally,
    /// G-COVERAGE's table: every kind the documents define, its plan marks and model count.
    pub coverage: Option<Value>,
    /// E-LUM-SCHEDULE's table: per fixture type its plan and model counts, schedule row,
    /// submittal product and verdicts; what was read; the build's RFIs confirmed and disputed.
    pub fixtures: Option<Value>,
    /// The document authority the job's notes state (Q6563, [`vg::Governing`]): the sheets
    /// sending their spots or heights to the architecture's plans and what those plans gave.
    pub governing: Option<Value>,
}

/// G-PRESENT's counts: rooms checked and verdicts, per room type and per level, and the rooms
/// by what gave their set.
#[derive(Clone, Debug, Default)]
pub(crate) struct Present {
    by_type: BTreeMap<String, BTreeMap<&'static str, u64>>,
    by_level: BTreeMap<String, BTreeMap<&'static str, u64>>,
    by_basis: BTreeMap<&'static str, u64>,
}

impl Present {
    /// Kinds of rows listed per table, at most.
    const MAX_ROWS: usize = 60;

    fn empty() -> BTreeMap<&'static str, u64> {
        [("rooms", 0), ("pass", 0), ("missing", 0), ("extra", 0), ("unsure", 0)].into_iter().collect()
    }
    /// A room checked, once, and what gave its set (each source once).
    fn room(&mut self, room_type: &str, level: &str, basis: &'static str, first: bool) {
        *self.by_basis.entry(basis).or_default() += 1;
        if first {
            *self.by_type.entry(room_type.to_string()).or_insert_with(Self::empty).entry("rooms").or_default() += 1;
            *self.by_level.entry(level.to_string()).or_insert_with(Self::empty).entry("rooms").or_default() += 1;
        }
    }
    fn add(&mut self, room_type: &str, level: &str, verdict: &'static str) {
        *self.by_type.entry(room_type.to_string()).or_insert_with(Self::empty).entry(verdict).or_default() += 1;
        *self.by_level.entry(level.to_string()).or_insert_with(Self::empty).entry(verdict).or_default() += 1;
    }
    pub(crate) fn to_json(&self) -> Value {
        let table = |m: &BTreeMap<String, BTreeMap<&'static str, u64>>| -> serde_json::Map<String, Value> {
            m.iter().take(Self::MAX_ROWS).map(|(k, v)| (k.clone(), json!(v))).collect()
        };
        json!({"by_room_type": table(&self.by_type), "by_level": table(&self.by_level), "rooms_by_basis": self.by_basis})
    }
}

/// Elements no rule naming kinds applies to.
#[derive(Clone, Debug, Default)]
pub(crate) struct Unmatched {
    pub elements: u64,
    pub kinds: BTreeMap<String, u64>,
    pub marks: BTreeMap<String, u64>,
    pub handles: Vec<String>,
}

impl Unmatched {
    /// Handles listed, at most.
    const MAX_HANDLES: usize = 20;

    fn add(&mut self, kind: &str, mark: Option<&str>, handle: &str) {
        self.elements += 1;
        *self.kinds.entry(kind.to_string()).or_default() += 1;
        *self.marks.entry(mark.map_or_else(|| "(none)".to_string(), str::to_string)).or_default() += 1;
        if self.handles.len() < Self::MAX_HANDLES {
            self.handles.push(handle.to_string());
        }
    }

    /// Kinds and marks listed, at most (the most common).
    const MAX_LISTED: usize = 30;

    pub(crate) fn to_json(&self) -> Value {
        let top = |m: &BTreeMap<String, u64>| -> serde_json::Map<String, Value> {
            let mut v: Vec<(&String, &u64)> = m.iter().collect();
            v.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            v.into_iter().take(Self::MAX_LISTED).map(|(k, n)| (k.clone(), json!(n))).collect()
        };
        json!({
            "elements": self.elements,
            "kinds": top(&self.kinds),
            "marks": top(&self.marks),
            "handles": self.handles,
            "why": if self.elements == 0 { Value::Null } else { json!(format!("no rule but the ones for every element applies to these kinds; name what each mark is with the project rule `{}<mark>` (domain custom), e.g. `{}REC = receptacle`", super::validate_kind::KIND_PREFIX, super::validate_kind::KIND_PREFIX)) },
        })
    }
}

impl Screened {
    pub(crate) fn problems(&self) -> usize {
        self.findings.iter().filter(|f| f["verdict"] != "pass").count()
    }
    /// Conflicts listed in a run's summary, at most.
    const MAX_CONFLICTS: usize = 20;

    pub(crate) fn summary(&self) -> Value {
        // The documents' disagreements (the prescreen's own and the job's review items): carried
        // into the run, so it starts from them.
        let conflicts: Vec<&Value> = self.findings.iter().filter(|f| f["verdict"] == "conflict").collect();
        let listed: Vec<Value> = conflicts
            .iter()
            .take(Self::MAX_CONFLICTS)
            .map(|f| json!({"rule": f["rule"], "handle": f["handle"], "area": f["area"], "issue": f["issue"], "documents": f["documents"], "source": f["source"]}))
            .collect();
        json!({
            "call": CMD,
            "problems": self.problems(),
            "checked": self.checked,
            "unmatched": self.unmatched.elements,
            "rooms_without_set": self.without_set.len(),
            "present": self.present.to_json(),
            "conflicts": {"total": conflicts.len(), "from_build": conflicts.iter().filter(|f| f["source"] == "build").count(), "items": listed},
            "products": if self.products.is_empty() { Value::Null } else { self.products.to_json() },
        })
    }
}

/// What is screened: the model, its frame and the areas in scope.
pub(crate) struct Scope<'a> {
    pub d: &'a Drawing,
    pub sp: &'a BuildingSpec,
    pub model: &'a Model,
    pub frame: &'a Frame,
    pub prints: Option<&'a Prints>,
    pub rules: &'a [Effective],
    pub areas: &'a [Area],
    /// The whole of the areas' levels (scope level or building), not only inside the areas.
    pub whole_levels: bool,
    /// Only these rules (empty: all three).
    pub only: &'a [String],
    /// The job's gear submittals, re-read ([`super::validate_gear::read_docs`]).
    pub gear_docs: Option<&'a super::validate_gear::GearDocs>,
    /// The routed conduit's rules run ([`super::validate_conduit`]): a whole-model read, so a
    /// packet's screen of one area leaves them to the run.
    pub conduit: bool,
    /// `conduit.takeoff`'s lines for E-TAKEOFF ([`super::validate_conduit::read_takeoff`]).
    pub conduit_takeoff: Option<&'a Value>,
    /// The value-engineering study and price book ([`super::validate_value::read`]); its rules
    /// run with the conduit's (whole-model reads).
    pub value: Option<&'a super::validate_value::Inputs>,
    /// The job's equipment submittals, re-read ([`super::validate_equip::read_docs`]).
    pub equip_docs: Option<&'a super::validate_equip::EquipDocs>,
    /// The fixture schedule and lighting submittals, re-read ([`super::validate_fixtures::read_docs`]).
    pub fixture_docs: Option<&'a super::validate_fixtures::FixtureDocs>,
    /// The panel schedules read again and the wire-length tables
    /// ([`super::validate_conduit::ScheduleDocs::read`]), for E-DERATE and E-VDROP.
    pub conduit_docs: Option<&'a super::validate_conduit::ScheduleDocs>,
}

/// Run the three checks over a scope.
pub(crate) fn screen(sc: &Scope) -> Screened {
    let rule = |id: &str| sc.rules.iter().find(|r| r.rule.id == id).filter(|_| sc.only.is_empty() || sc.only.iter().any(|o| o == id));
    let disabled: Vec<String> = RULES.iter().filter(|id| rule(id).is_some_and(|r| !r.enabled)).map(|s| s.to_string()).collect();
    let on = |id: &str| rule(id).filter(|r| r.enabled);
    let levels: BTreeSet<String> = sc.areas.iter().map(|a| a.level.to_ascii_lowercase()).collect();
    let mut by_level: HashMap<String, Vec<&Area>> = HashMap::new();
    for a in sc.areas {
        by_level.entry(a.level.to_ascii_lowercase()).or_default().push(a);
    }
    // Every area of the scope's levels (the scope's own when it is whole levels): whose wall line
    // an element is on is decided among all of them, the nearest room winning.
    let level_areas: Vec<Area> = if sc.whole_levels { Vec::new() } else { super::validate_packet::model_areas(sc.d, sc.frame) };
    let mut all_by_level: HashMap<String, Vec<&Area>> = HashMap::new();
    for a in &level_areas {
        all_by_level.entry(a.level.to_ascii_lowercase()).or_default().push(a);
    }
    // An element's area: the one whose outline holds it on its level, else (a wall device in the
    // wall's thickness, just outside the outline) the area on whose wall line it is, within a
    // foot, when that area is in scope (Q6160).
    let area_of = |it: &Item| -> Option<&Area> {
        let key = it.level.to_ascii_lowercase();
        let list = by_level.get(&key)?;
        if let Some(a) = list.iter().find(|a| inside(a.bbox, it.at) && (a.outline.len() < 3 || point_in(&a.outline, it.at))) {
            return Some(*a);
        }
        let near = all_by_level.get(&key).unwrap_or(list);
        let home = near.get(super::validate_packet::home_of(near, it.at)?)?;
        list.iter().find(|a| a.id == home.id).copied()
    };
    let kinds = Kinds::of(sc.d, sc.sp, sc.prints);
    let all = items(sc.d, sc.sp, sc.model, sc.frame, &kinds);
    let mine: Vec<(&Item, Option<&Area>)> = all
        .iter()
        .filter(|it| levels.contains(&it.level.to_ascii_lowercase()))
        .map(|it| (it, area_of(it)))
        .filter(|(it, a)| {
            a.is_some()
                || sc.whole_levels
                || by_level.get(&it.level.to_ascii_lowercase()).is_some_and(|l| l.iter().any(|x| inside(grow(x.bbox, 0.5), it.at)))
        })
        .collect();
    let mut walls: HashMap<String, Vec<&ModelWall>> = HashMap::new();
    for w in &sc.model.walls {
        walls.entry(w.level.to_ascii_lowercase()).or_default().push(w);
    }
    let mut spans: HashMap<String, Vec<&WallSpan>> = HashMap::new();
    for w in &sc.model.wall_spans {
        spans.entry(w.wall.level.to_ascii_lowercase()).or_default().push(w);
    }
    let mut findings: Vec<(u8, Value)> = Vec::new();
    let mut checked: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    // Every rule run is listed, with its counts (0 when it found nothing to check).
    for (id, verdicts) in [
        ("G-HOST", &["pass", "fail"][..]),
        ("G-HEIGHT", &["pass", "fail", "default"][..]),
        (super::underceiling::CHECK, &super::underceiling::VERDICTS[..]),
        ("G-PRESENT", &["pass", "missing", "extra", "unsure"][..]),
        (super::validate_tr::RULE, &["pass", "fail", "unsure"][..]),
        (super::walllayout::RULE, &["pass", "fail", "unsure"][..]),
        (super::validate_keynote::RULE, &super::validate_keynote::VERDICTS[..]),
        (super::validate_underground::RULE, &super::validate_underground::VERDICTS[..]),
        (super::validate_gear::SPACE, &super::validate_gear::VERDICTS[..]),
        (super::validate_gear::FILL, &super::validate_gear::VERDICTS[..]),
        (super::validate_gear::SIZE, &super::validate_gear::VERDICTS[..]),
        (super::validate_gear::BATH, &super::validate_gear::BATH_VERDICTS[..]),
        (super::validate_conduit::CONTINUITY, &super::validate_conduit::VERDICTS[..]),
        (super::validate_conduit::FILL, &super::validate_conduit::VERDICTS[..]),
        (super::validate_conduit::BOX_FILL, &super::validate_conduit::VERDICTS[..]),
        (super::validate_conduit::DERATE, &super::validate_conduit::VERDICTS[..]),
        (super::validate_conduit::VDROP, &super::validate_conduit::VERDICTS[..]),
        (super::validate_conduit::METHOD, &super::validate_conduit::VERDICTS[..]),
        (super::validate_conduit::CLASH, &super::validate_conduit::VERDICTS[..]),
        (super::validate_conduit::TAKEOFF, &super::validate_conduit::VERDICTS[..]),
        (super::validate_coverage::RULE, &super::validate_coverage::VERDICTS[..]),
        (super::validate_value::TIER, &super::validate_value::VERDICTS[..]),
        (super::validate_value::AREA, &super::validate_value::VERDICTS[..]),
        (super::validate_value::COST, &super::validate_value::VERDICTS[..]),
        (super::validate_value::RFI, &super::validate_value::VERDICTS[..]),
        (super::validate_value::DESIGN, &super::validate_value::VERDICTS[..]),
        (super::validate_equip::RULE, &super::validate_equip::VERDICTS[..]),
        (super::validate_fixtures::RULE, &super::validate_fixtures::VERDICTS[..]),
    ] {
        if on(id).is_some() {
            checked.insert(id.to_string(), verdicts.iter().map(|v| (v.to_string(), 0)).collect());
        }
    }
    let mut unmeasured: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut unmatched = Unmatched::default();
    let specific: Vec<&Effective> = sc.rules.iter().filter(|r| r.enabled && r.rule.names_kinds()).collect();
    for (it, _) in &mine {
        if !specific.iter().any(|r| r.rule.applies_to_element(&it.kind, it.category.as_deref(), it.mark.as_deref())) {
            unmatched.add(&it.kind, it.mark.as_deref(), &it.handle);
        }
    }
    // The one applicability table (Q6263) the packet, the report and the status use: here an
    // item is drawn when its symbol's point on a sheet is known (the prescreen is what names
    // the others).
    let applies = |r: &Effective, it: &Item| {
        let subject = super::validate_rules::Subject {
            kind: it.kind.clone(),
            category: it.category.clone(),
            mark: it.mark.clone(),
            element: true,
            drawn: it.sheet_at.is_some(),
            named: BTreeSet::new(),
        };
        r.rule.asks(&subject)
    };
    let mut tally = |rule: &str, verdict: &str| *checked.entry(rule.to_string()).or_default().entry(verdict.to_string()).or_default() += 1;
    let sev_rank = |s: &str| match s {
        "high" => 0u8,
        "medium" => 1,
        _ => 2,
    };
    let base = |r: &Effective, it: &Item, a: Option<&Area>, verdict: &str, issue: String, expected: String, found: String, measured: Value| {
        let id = format!("PS-{}", hash8(&format!("{}|{}|{verdict}", r.rule.id, it.handle)));
        json!({
            "id": id,
            "rule": r.rule.id,
            "handle": it.handle,
            key::KIND: it.kind,
            "kind_from": it.kind_from,
            "mark": it.mark,
            "built": it.built,
            "verdict": verdict,
            "issue": issue,
            "expected": expected,
            "found": found,
            "measured": measured,
            "evidence": [],
            key::CONFIDENCE: 1.0,
            "severity": r.rule.severity,
            "area": a.map(|a| a.id.clone()),
            key::LEVEL: it.level,
            "at": pt([r2(it.at[0]), r2(it.at[1])]),
            "source": "prescreen",
        })
    };
    // G-HOST: the wall face.
    if let Some(r) = on("G-HOST") {
        let t = tol(r, "plan_in", 6.0);
        // Site gear (the utility's pad-mounted transformer, Q6307) stands outside on its pad: no
        // wall hosts it.
        let site: BTreeSet<String> =
            sc.sp.mep.equipment.iter().filter(|e| super::utilityxfmr::is_site(e)).map(|e| e.tag.trim().to_ascii_uppercase()).collect();
        let site_handles: BTreeSet<String> = if site.is_empty() {
            BTreeSet::new()
        } else {
            sc.d.model
                .iter()
                .filter(|e| super::bimlook::made_tag(e, key::KIND) == Some("equipment"))
                .filter(|e| super::bimlook::made_tag(e, "tag").is_some_and(|t| site.contains(&t.trim().to_ascii_uppercase())))
                .map(|e| e.handle.hex().to_ascii_uppercase())
                .collect()
        };
        let on_site = |it: &Item| !site_handles.is_empty() && site_handles.contains(&it.handle.to_ascii_uppercase());
        // A part mounted on another element (a valve's tamper switch, Q6811: `MOUNTED_ON`) hangs
        // on it, not on a wall.
        let on_element: BTreeSet<String> = if sc.sp.mep.equipment.iter().any(|e| e.properties.contains_key(MOUNTED_ON)) {
            sc.d.model.iter().filter(|e| mounted_on(e).is_some()).map(|e| e.handle.hex().to_ascii_uppercase()).collect()
        } else {
            BTreeSet::new()
        };
        let mounted = |it: &Item| !on_element.is_empty() && on_element.contains(&it.handle.to_ascii_uppercase());
        let carried = mine.iter().filter(|(it, _)| mounted(it) && applies(r, it)).count() as u64;
        if carried > 0 {
            *unmeasured
                .entry(r.rule.id.clone())
                .or_default()
                .entry("mounted on another element (a valve, a piece of equipment): no wall hosts it".into())
                .or_default() += carried;
        }
        let outdoors = mine.iter().filter(|(it, _)| on_site(it) && applies(r, it)).count() as u64;
        if outdoors > 0 {
            *unmeasured
                .entry(r.rule.id.clone())
                .or_default()
                .entry("site equipment on its pad outside the building: no wall hosts it".into())
                .or_default() += outdoors;
        }
        // A kind whose mounting nothing says (a fire alarm device: a wall horn or a ceiling
        // detector) is not measured against a wall; the judge checks its host.
        let unknown = mine.iter().filter(|(it, _)| it.mounting == Mounting::Other && !mounted(it) && applies(r, it)).count() as u64;
        if unknown > 0 {
            *unmeasured
                .entry(r.rule.id.clone())
                .or_default()
                .entry("mounting not known (wall or ceiling): the judge checks its host".into())
                .or_default() += unknown;
        }
        // A through-wall unit (M-THROUGH-WALL, Q6546) is in its wall when its box goes through it.
        let through_wall = super::throughwall::Rule::load();
        for (it, a) in mine.iter().filter(|(it, _)| !matches!(it.mounting, Mounting::Ceiling | Mounting::Other) && !on_site(it) && applies(r, it)) {
            let lv = it.level.to_ascii_lowercase();
            let h = host_of(
                it.at,
                it.z_in,
                it.host.as_deref(),
                walls.get(&lv).map_or(&[][..], Vec::as_slice),
                spans.get(&lv).map_or(&[][..], Vec::as_slice),
                t,
            );
            let its = if h.from == "stored" { "its host wall" } else { "wall" };
            let through = if through_wall.names(&it.kind) {
                let wall_of = |id: &str| {
                    walls
                        .get(&lv)
                        .into_iter()
                        .flatten()
                        .copied()
                        .chain(spans.get(&lv).into_iter().flatten().map(|s| &s.wall))
                        .find(|w| w.id.eq_ignore_ascii_case(id))
                };
                h.face.as_ref().or(h.opening.as_ref().map(|o| &o.0)).and_then(|f| through_wall_span(f, wall_of(&f.wall)?, it.size_ft?, t))
            } else {
                None
            };
            let (verdict, issue, found) = if let Some(x) = &through {
                (
                    "pass",
                    format!(
                        "{} goes through {its} {}: its sleeve through the wall's {:.2} in, its cabinet {:.1} in into the room past the {} face",
                        it.kind, x.wall, x.thickness_in, x.cabinet_in, x.face
                    ),
                    format!("through wall {} ({:.1} in past its {} face)", x.wall, x.cabinet_in, x.face),
                )
            } else {
                match (&h.opening, &h.face) {
                    (Some((f, bottom, top)), _) => (
                        "fail",
                        format!(
                            "{} is on the {} face line of wall {} but in the opening under it: the wall there spans {:.0} to {:.0} in above the floor, the {} is at {:.1} in",
                            it.kind,
                            f.face,
                            f.wall,
                            bottom,
                            top,
                            it.kind,
                            it.z_in.unwrap_or(0.0)
                        ),
                        format!(
                            "in the opening of wall {} ({:.1} in off its {} face line; the wall there starts {:.0} in above the floor)",
                            f.wall, f.off_face_in, f.face, bottom
                        ),
                    ),
                    (None, Some(f)) if f.off_face_in.abs() <= t => (
                        "pass",
                        match &h.stored_elsewhere {
                            Some((other, _, _)) => format!("on the {} face of wall {} (its record names wall {other})", f.face, f.wall),
                            None => format!("on the {} face of {its} {}", f.face, f.wall),
                        },
                        format!("{:.1} in off the face", f.off_face_in),
                    ),
                    (None, Some(f)) => (
                        "fail",
                        if f.off_face_in > 0.0 {
                            format!("{} floats {:.1} in in front of the {} face of {its} {}", it.kind, f.off_face_in, f.face, f.wall)
                        } else {
                            format!("{} is buried {:.1} in inside {its} {}", it.kind, -f.off_face_in, f.wall)
                        },
                        format!("{:.1} in off the {} face of {its} {}", f.off_face_in, f.face, f.wall),
                    ),
                    (None, None) => (
                        "fail",
                        format!("{} has no wall within {HOST_SEARCH_FT} ft: it floats", it.kind),
                        format!("no wall within {HOST_SEARCH_FT} ft"),
                    ),
                }
            };
            let measured = h.to_json(it.z_in);
            tally(&r.rule.id, verdict);
            let mut f = base(r, it, *a, verdict, issue, format!("on a wall face, within {t} in"), found, measured);
            f["tolerance_in"] = json!(t);
            findings.push((if verdict == "pass" { 9 } else { sev_rank(&r.rule.severity) }, f));
        }
    }
    let units = if ["G-PRESENT", "G-HEIGHT", super::walllayout::RULE, super::validate_tr::RULE, super::validate_product::CODE]
        .iter()
        .any(|id| on(id).is_some())
    {
        Units::of(sc.d)
    } else {
        Units(HashMap::new())
    };
    // The document authority the job's own notes state (Q6563): where a sheet's notes send its
    // devices' locations or heights to the architecture's drawings, the architecture's unit
    // plans govern (their spots and the AFF notes on them, read here); that sheet's own spots
    // and notes are reference, the defaults last.
    let gov = if on("G-HEIGHT").is_some() || on("G-PRESENT").is_some() || on(super::walllayout::RULE).is_some() {
        governing(sc, &mine, &units)
    } else {
        vg::Governing::default()
    };
    // G-HEIGHT: the height above the floor against the documents.
    if let Some(r) = on("G-HEIGHT") {
        let t = tol(r, "height_in", 2.0);
        let marks: BTreeSet<String> = all.iter().filter_map(|it| it.mark.as_deref()).map(|m| m.trim().to_ascii_uppercase()).collect();
        let mut docs = DocHeights::of(sc.d, sc.sp, &marks);
        let points: Vec<(String, String, cadaddy_geom::Vec2)> =
            mine.iter().filter(|(it, _)| !it.built).filter_map(|(it, _)| it.sheet_at.map(|p| (it.handle.clone(), it.kind.clone(), p))).collect();
        docs.tie(&points);
        // The room an element is in, for an elevation titled with one: its area, else (a device
        // in a wall) the room whose outline is nearest within a foot.
        let room_near = |it: &Item, a: Option<&Area>| -> Option<String> {
            if let Some(n) = a.and_then(|a| a.number.clone()) {
                return Some(n);
            }
            let list = by_level.get(&it.level.to_ascii_lowercase())?;
            let mut near: Vec<(f64, &Area)> = list
                .iter()
                .filter(|x| x.kind != "zone" && x.number.is_some() && x.outline.len() >= 3)
                .filter_map(|x| {
                    let n = x.outline.len();
                    let d = (0..n)
                        .filter_map(|i| Some(seg_dist(it.at, *x.outline.get(i)?, *x.outline.get((i + 1) % n)?).0))
                        .fold(f64::INFINITY, f64::min);
                    (d <= 1.0).then_some((d, *x))
                })
                .collect();
            near.sort_by(|p, q| p.0.total_cmp(&q.0));
            match (near.first(), near.get(1)) {
                (Some(f), Some(s)) if (s.0 - f.0).abs() < 1e-6 && s.1.number != f.1.number => None,
                (Some(f), _) => f.1.number.clone(),
                _ => None,
            }
        };
        let mut why_kind: BTreeMap<String, u64> = BTreeMap::new();
        let mut skip = |why: String| *why_kind.entry(why).or_default() += 1;
        // A device the build set at its gang's one height (Q6335: one box, one plate), its own
        // design height kept beside: its gang-mates by handle, to measure it at theirs.
        let mates = gang_mates(sc.d);
        let ask_of = |it: &Item, a: Option<&Area>| -> Option<vh::Found> {
            // 1. The governing plan's AFF note on its symbol.
            if let Some(f) = gov.height(&it.handle) {
                return Some(f);
            }
            let room = room_near(it, a);
            let ask = vh::Ask {
                handle: &it.handle,
                kind: &it.kind,
                mark: it.mark.as_deref(),
                room_number: room.as_deref(),
                room_name: a.and_then(|a| a.name.as_deref()),
                trade: super::validate_packet::trade_of_kind(&it.kind, sc.rules),
                record: it.record.as_ref(),
                name: it.name.as_deref(),
                ada: vh::is_ada(it.mark.as_deref(), it.name.as_deref()),
            };
            // Its sheet sends its heights to the architecture: the architecture's elevation of
            // its room before its own sheet's notes (reference) and the defaults.
            if gov.defer_of(sheet_of(sc.d, it).as_deref()).is_some_and(|(_, d)| d.heights)
                && let Some(f) = docs.elevation_of(&ask, false)
            {
                return Some(f);
            }
            docs.expected(&ask, sc.prints, &sc.d.project_rules)
        };
        let at_datum = |it: &Item, z: f64, want: &vh::Found| -> (f64, bool) {
            match (want.datum, it.z_span_in) {
                (vh::Datum::Top, Some((_, hi))) => (hi, false),
                (vh::Datum::Bottom, Some((lo, _))) => (lo, false),
                (vh::Datum::Centre, _) => (z, false),
                (_, None) => (z, true),
            }
        };
        for (it, a) in mine.iter().filter(|(it, _)| (it.mounting == Mounting::Wall || it.aff_documented) && applies(r, it)) {
            // A wall item's middle; a ceiling-band part its documents mount on a wall, its middle too.
            let z = if it.aff_documented { it.z_span_in.map(|(lo, hi)| (lo + hi) / 2.0) } else { it.z_in };
            let Some(z) = z else {
                skip("no height in the model".to_string());
                continue;
            };
            let origin = vh::model_origin(it.record.as_ref());
            let Some(want) = ask_of(it, *a) else {
                let kind = it.kind.replace('_', " ");
                if origin == Some("default") {
                    // A height nobody documented: reported as the default it is.
                    skip(format!("{kind}: no height in any document or project rule; its model height is a default"));
                    tally(&r.rule.id, "default");
                    let said = it.record.as_ref().map(|x| x.doc.trim().to_string()).filter(|x| !x.is_empty());
                    let issue = format!(
                        "{kind} at {z:.1} in AFF: a default height{}, not from any document",
                        said.as_deref().map_or_else(String::new, |x| format!(" ({})", x.chars().take(80).collect::<String>()))
                    );
                    let measured = json!({"aff_in": r2(z), "expected_in": null, "model_height_from": "default", "model_height_note": said});
                    let mut f = base(
                        r,
                        it,
                        *a,
                        "default",
                        issue,
                        format!(
                            "a height from the documents (an AFF note, the interior elevation, the legend, a schedule, the general notes) or a project rule {}{}",
                            vh::HEIGHT_PREFIX,
                            it.mark.as_deref().unwrap_or(&it.kind)
                        ),
                        format!("{z:.1} in AFF (a default)"),
                        measured,
                    );
                    f["severity"] = json!("low");
                    findings.push((2, f));
                } else {
                    skip(format!(
                        "{kind}: no height in any document (an AFF note by it, an interior elevation, the legend, a schedule, the general notes) or project rule {}<mark|kind>",
                        vh::HEIGHT_PREFIX
                    ));
                }
                continue;
            };
            // A height to its top (or bottom) is compared at its top (bottom): a plan element's
            // built part's. With no built part the model holds only its middle: compared there,
            // and said so.
            let (zw, at_middle) = at_datum(it, z, &want);
            let off = zw - want.inches;
            // Off its own documents' height but set at its gang's: measured at the gang-mate's.
            let gang = (off.abs() > t).then(|| mates.get(&it.handle)).flatten().filter(|_| set_at_gang_height(sc.d, &it.handle)).and_then(|ms| {
                ms.iter().find_map(|m| {
                    let (mi, ma) = mine.iter().find(|(x, _)| x.handle == *m)?;
                    let mw = ask_of(mi, *ma)?;
                    let (mz, _) = at_datum(it, z, &mw);
                    ((mz - mw.inches).abs() <= t).then(|| (mi.kind.replace('_', " "), mi.handle.clone(), mw))
                })
            });
            let (z, want, off) = match &gang {
                Some((_, _, mw)) => {
                    let (mz, _) = at_datum(it, z, mw);
                    (mz, mw.clone(), mz - mw.inches)
                }
                None => (zw, want, off),
            };
            let verdict = if off.abs() <= t { "pass" } else { "fail" };
            tally(&r.rule.id, verdict);
            let src = &match &gang {
                Some((kind, h, _)) => {
                    format!("{} (set at the height of the {kind} {h} ganged with it in one box; its own height kept as its design value)", want.what)
                }
                None => want.what.clone(),
            };
            let defaulted = if origin == Some("default") { "; its model height is a default, not from a document" } else { "" };
            let issue = if verdict == "pass" {
                format!("{} at {:.1} in AFF as {src} gives{defaulted}", it.kind, z)
            } else {
                format!("{} is at {:.1} in AFF; {src} gives {:.1} in{defaulted}", it.kind, z, want.inches)
            };
            let measured = json!({
                "aff_in": r2(z),
                "to": want.datum.name(),
                "expected_in": r2(want.inches),
                "off_in": r2(off),
                "expected_from": src,
                "expected_source": want.to_json(),
                "model_height_from": origin.unwrap_or("model"),
            });
            let mut measured = measured;
            if let Some((sheet, d)) = gov.defer_of(sheet_of(sc.d, it).as_deref()).filter(|(_, d)| d.heights) {
                let governing = gov.height(&it.handle).is_some() || want.from == "elevation";
                measured["authority"] = json!({
                    key::LEVEL: if governing { "governing" } else { "reference" },
                    "why": format!("{sheet} sends its devices' heights to the architecture's drawings: \"{}\"", d.note),
                    "governing_spot": gov.spot(&it.handle).map(vg::Spot::to_json),
                });
            }
            if at_middle {
                measured["compared_at"] =
                    json!(format!("its middle: the height is measured {}, and the model holds no built part of it", want.datum.words()));
            }
            let mut f = base(r, it, *a, verdict, issue, format!("{:.1} in AFF (±{t} in)", want.inches), format!("{z:.1} in AFF"), measured);
            f["tolerance_in"] = json!(t);
            f["expected_source"] = want.to_json();
            findings.push((if verdict == "pass" { 9 } else { sev_rank(&r.rule.severity) }, f));
        }
        // Why, kind by kind (the most common first when there are many kinds).
        let mut whys: Vec<(String, u64)> = why_kind.into_iter().collect();
        whys.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
        let listed = unmeasured.entry(r.rule.id.clone()).or_default();
        for (i, (why, n)) in whys.into_iter().enumerate() {
            let key = if i < vh::MAX_KINDS_LISTED { why } else { "other kinds: no height in any document or project rule".to_string() };
            *listed.entry(key).or_default() += n;
        }
        if listed.is_empty() {
            unmeasured.remove(&r.rule.id);
        }
    }
    // G-CEILING-CLEAR (Q6520): a wall-mounted element's top under its room's finished ceiling,
    // by its clearance; none in the plenum.
    if let Some(r) = on(super::underceiling::CHECK) {
        let t = tol(r, "height_in", 0.5);
        let read: HashMap<String, super::underceiling::Measured> =
            super::underceiling::measure(sc.d, sc.sp, None).into_iter().map(|m| (m.handle.hex(), m)).collect();
        for (it, a) in mine.iter().filter(|(it, _)| it.built && applies(r, it)) {
            let Some(m) = read.get(&it.handle) else { continue };
            let kind = it.kind.replace('_', " ");
            let (verdict, issue, expected) = match (m.ceiling_in, m.allowed_top_in()) {
                (Some(c), Some(allowed)) => {
                    let over = m.top_in - allowed;
                    let verdict = if over > t { "fail" } else { "pass" };
                    let issue = if m.above_ceiling() {
                        format!(
                            "{kind}'s top at {:.1} in AFF is {:.1} in above its room's ceiling ({:.1} in, {}): in the plenum",
                            m.top_in,
                            m.top_in - c,
                            c,
                            m.ceiling_from
                        )
                    } else if verdict == "fail" {
                        format!(
                            "{kind}'s top at {:.1} in AFF is {:.1} in under its room's ceiling ({:.1} in), less than its {:.1} in clearance",
                            m.top_in,
                            c - m.top_in,
                            c,
                            m.clearance_in
                        )
                    } else {
                        format!(
                            "{kind}'s top at {:.1} in AFF is under its room's ceiling ({:.1} in, {}) by its clearance",
                            m.top_in, c, m.ceiling_from
                        )
                    };
                    (verdict, issue, format!("its top at most {:.1} in AFF ({:.1} in under the {:.1} in ceiling)", allowed, m.clearance_in, c))
                }
                _ => ("unsure", format!("{kind}: no ceiling known over it"), "its top under its room's ceiling".to_string()),
            };
            tally(&r.rule.id, verdict);
            let mut measured = m.to_json();
            measured["above_ceiling"] = json!(m.above_ceiling());
            let mut f = base(r, it, *a, verdict, issue, expected, format!("its top at {:.1} in AFF", m.top_in), measured);
            f["tolerance_in"] = json!(t);
            findings.push((if verdict == "pass" { 9 } else { sev_rank(&r.rule.severity) }, f));
        }
    }
    let product_on = super::validate_product::RULES.iter().any(|id| on(id).is_some());
    // An element on its room's wall line (just outside the outline) is that room's, as in the
    // packets: the nearest room of its level within a foot, when that room is in scope.
    let lighting_on = super::validate_lighting::RULES.iter().any(|id| on(id).is_some());
    let fixtures_on = on(super::validate_fixtures::RULE).is_some();
    let level_rooms: Vec<Area> =
        if (on(super::validate_tr::RULE).is_some() || lighting_on || product_on || fixtures_on) && mine.iter().any(|(_, a)| a.is_none()) {
            super::validate_packet::model_areas(sc.d, sc.frame)
        } else {
            Vec::new()
        };
    let mut rooms_of: HashMap<String, Vec<&Area>> = HashMap::new();
    for a in &level_rooms {
        rooms_of.entry(a.level.to_ascii_lowercase()).or_default().push(a);
    }
    let on_wall_line = |it: &Item| -> Option<&Area> {
        let list = rooms_of.get(&it.level.to_ascii_lowercase())?;
        let home = list.get(super::validate_packet::home_of(list, it.at)?)?;
        sc.areas.iter().find(|a| a.id == home.id)
    };
    // E-RECEPT-TR: each receptacle where the code wants tamper-resistant ones.
    if let Some(r) = on(super::validate_tr::RULE)
        && let Some(code) = &r.rule.code
    {
        use super::validate_tr::{self as vt, Subject};
        let facts = vt::Facts::of(sc.d, sc.sp, &kinds, sc.prints);
        let by_id: HashMap<String, &v::Element> = sc.model.elements.iter().take(MAX_ELEMENTS).map(|e| (e.id.to_ascii_uppercase(), e)).collect();
        let print_units: HashMap<(String, String), &str> = sc
            .prints
            .map_or(&[][..], |p| p.rooms.as_slice())
            .iter()
            .take(MAX_ELEMENTS)
            .filter_map(|pr| Some(((pr.level.trim().to_ascii_lowercase(), pr.number.trim().to_ascii_lowercase()), pr.unit_type.as_deref()?)))
            .collect();
        let mut needs: HashMap<String, Option<String>> = HashMap::new();
        for (it, a) in mine.iter().filter(|(it, _)| applies(r, it)) {
            let mut skip = |why: &str| *unmeasured.entry(r.rule.id.clone()).or_default().entry(why.to_string()).or_default() += 1;
            let Some(a) = a.or_else(|| on_wall_line(it)) else {
                skip("not in a room: whether the code wants it tamper-resistant is not known");
                continue;
            };
            let why_room = needs
                .entry(a.id.clone())
                .or_insert_with(|| {
                    let pu = a.number.as_deref().and_then(|n| print_units.get(&(a.level.trim().to_ascii_lowercase(), n.trim().to_ascii_lowercase())));
                    vt::required_in(code, a, units.get(&a.level, a.number.as_deref()), pu.copied())
                })
                .clone();
            let el = by_id.get(&it.handle.to_ascii_uppercase()).copied();
            let ent = cadaddy_doc::Handle::parse_hex(&it.handle).and_then(|h| sc.d.model.get(h)).map(|x| x.as_ref());
            // The code's rooms, and the documents' own ask: its keynote. Neither: the rule
            // doesn't apply.
            let why_room = match (why_room, vt::asked_by_keynote(sc.d, ent)) {
                (Some(w), Some(k)) => format!("{w}; {k}"),
                (Some(w), None) => w,
                (None, Some(k)) => k,
                (None, None) => continue,
            };
            let subject = Subject {
                mark: it.mark.as_deref(),
                tag: el.and_then(|e| e.tag.as_deref()),
                name: it.name.as_deref(),
                fields: el.map(|e| &e.fields),
                entity: ent,
            };
            if vt::outside_ratings(code, &subject).is_some() {
                continue;
            }
            let fact = facts.fact(&subject);
            let verdict = match fact.tr {
                Some(true) => "pass",
                Some(false) => "fail",
                None => "unsure",
            };
            if verdict == "unsure" {
                skip(vt::NOT_STATED);
            }
            tally(&r.rule.id, verdict);
            let issue = match verdict {
                "pass" => format!("{} is tamper-resistant: {}", it.kind, fact.source),
                "fail" => format!("{} is not tamper-resistant ({}), but {why_room} wants it so", it.kind, fact.source),
                _ => format!("{}: {why_room} wants it tamper-resistant", vt::NOT_STATED),
            };
            let found = match fact.tr {
                Some(true) => "tamper-resistant".to_string(),
                Some(false) => "not tamper-resistant".to_string(),
                None => "not stated".to_string(),
            };
            let measured =
                json!({"tamper_resistant": fact.tr, "from": fact.from, "source": fact.source, "required_because": why_room, "code": code.cite});
            let f = base(r, it, Some(a), verdict, issue, format!("tamper-resistant ({})", code.cite), found, measured);
            let rank = match verdict {
                "pass" => 9,
                "unsure" => 5,
                _ => sev_rank(&r.rule.severity),
            };
            findings.push((rank, f));
        }
    }
    // The lighting rules (E-LUM-*, E-SWITCH-*).
    let mut lighting: Option<super::validate_lighting::Found> = None;
    let mut product: Option<super::validate_product::Found> = None;
    let mut fixtures: Option<super::validate_fixtures::Checked> = None;
    if lighting_on || product_on || fixtures_on {
        use super::validate_lighting as vl;
        let by_id: HashMap<String, &v::Element> = sc.model.elements.iter().take(MAX_ELEMENTS).map(|e| (e.id.to_ascii_uppercase(), e)).collect();
        let lits: Vec<vl::Lit> = mine
            .iter()
            // A proposed object (no document draws it) is no luminaire the plans show.
            .filter(|(it, _)| !(lighting_on && it.proposed))
            .map(|(it, a)| vl::Lit {
                handle: &it.handle,
                kind: &it.kind,
                kind_from: it.kind_from,
                category: it.category.as_deref(),
                mark: it.mark.as_deref(),
                name: it.name.as_deref(),
                level: &it.level,
                at: it.at,
                built: it.built,
                fields: by_id.get(&it.handle.to_ascii_uppercase()).map(|e| &e.fields),
                entity: cadaddy_doc::Handle::parse_hex(&it.handle).and_then(|h| sc.d.model.get(h)).map(|x| x.as_ref()),
                room: a.or_else(|| on_wall_line(it)),
            })
            .collect();
        if lighting_on {
            let inp = vl::Input {
                d: sc.d,
                sp: sc.sp,
                frame: sc.frame,
                prints: sc.prints,
                kinds: &kinds,
                rules: sc.rules,
                areas: sc.areas,
                only: sc.only,
                fixture_docs: sc.fixture_docs,
            };
            lighting = Some(vl::screen(&inp, &lits));
        }
        // The products (G-PRODUCT, G-PRODUCT-CODE).
        if product_on {
            let inp = super::validate_product::Input { d: sc.d, sp: sc.sp, prints: sc.prints, rules: sc.rules, only: sc.only, units: &units };
            product = Some(super::validate_product::screen(&inp, &lits));
        }
        // The fixture schedule and the lighting submittals, re-read (E-LUM-SCHEDULE).
        if let Some(r) = on(super::validate_fixtures::RULE) {
            let building =
                sc.whole_levels && super::validate_packet::model_areas(sc.d, sc.frame).iter().all(|a| levels.contains(&a.level.to_ascii_lowercase()));
            let cx = super::validate_fixtures::Ctx { d: sc.d, sp: sc.sp, prints: sc.prints, docs: sc.fixture_docs, building };
            fixtures = Some(super::validate_fixtures::check(&cx, r, &lits));
        }
    }
    // G-LAYOUT: each wall device placed relative to its named face (Q6174): its face, its
    // height (hard), its along-face offset (soft: solved in the framing), its ties to casework and
    // appliances, and its plate's fit. Only devices bim.layout.rehost placed are read.
    if let Some(r) = on(super::walllayout::RULE) {
        let want: std::collections::HashSet<String> = mine.iter().map(|(it, _)| it.handle.to_ascii_uppercase()).collect();
        let found = super::walllayout::checks(sc.d, sc.sp, Some(&want));
        for (it, a) in &mine {
            let Some(list) = found.get(&it.handle.to_ascii_uppercase()) else { continue };
            for c in list {
                tally(&r.rule.id, c.verdict);
                let mut f = base(r, it, *a, c.verdict, c.issue.clone(), c.expected.clone(), c.found.clone(), c.measured.clone());
                f["id"] = json!(format!("PS-{}", hash8(&format!("{}|{}|{}|{}", r.rule.id, it.handle, c.check, c.verdict))));
                f["check"] = json!(c.check);
                findings.push((if c.verdict == "pass" { 9 } else { sev_rank(&r.rule.severity) }, f));
            }
        }
        // Where the governing plan puts each device whose own sheet sends its locations there
        // (Q6563): the target is the document's spot, never the model's own position.
        let t = tol(r, "plan_in", 6.0);
        for (it, a) in &mine {
            let Some(g) = gov.spot(&it.handle).filter(|g| g.defer.locations) else { continue };
            let off_in = g.off_ft * 12.0;
            let verdict = if off_in <= t + 1e-6 { "pass" } else { "fail" };
            tally(&r.rule.id, verdict);
            let issue = if verdict == "pass" {
                format!("{} where the governing plan {} shows it ({:.1} in off)", it.kind, g.view, off_in)
            } else {
                format!(
                    "{} is {} from where the governing plan {} shows it; {} (its own sheet's spot is reference only)",
                    it.kind,
                    super::walllayout::ft_in(off_in),
                    g.view,
                    g.why()
                )
            };
            let mut measured = g.to_json();
            measured["tolerance_in"] = json!(t);
            measured["target"] = json!("document");
            let mut f = base(
                r,
                it,
                *a,
                verdict,
                issue,
                format!("at [{:.2}, {:.2}] ft as {} shows it, within {t} in", g.at[0], g.at[1], g.view),
                format!("{} off", super::walllayout::ft_in(off_in)),
                measured,
            );
            f["id"] = json!(format!("PS-{}", hash8(&format!("{}|{}|governing|{verdict}", r.rule.id, it.handle))));
            f["check"] = json!("governing");
            f["expected_source"] = json!({"sheet": g.sheet, "view": g.view, "at": [r2(g.sheet_at[0]), r2(g.sheet_at[1])], "from": "governing_plan"});
            findings.push((if verdict == "pass" { 9 } else { sev_rank(&r.rule.severity) }, f));
        }
    }
    // What G-COVERAGE reads off the prints (every plan tag, legend symbol and keynote marker of
    // each kind the documents define), read once: G-PRESENT reads its marks too.
    use super::validate_coverage as vc;
    let cov_on = on("G-PRESENT").is_some() || on(vc::RULE).is_some();
    let census: Vec<vc::Census> = if cov_on {
        all.iter()
            .filter(|it| !it.rule_only)
            .map(|it| vc::Census {
                handle: it.handle.clone(),
                kind: it.kind.clone(),
                mark: it.mark.clone(),
                name: it.name.clone(),
                level: it.level.clone(),
                source: it.source.clone(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let cov_inp = vc::Input { d: sc.d, sp: sc.sp, frame: sc.frame, areas: sc.areas, whole_levels: sc.whole_levels, census: &census };
    let reading = cov_on.then(|| vc::read(&cov_inp));
    let kinds_of = reading.as_ref().map(|rd| vc::assigned(&cov_inp, rd));
    // G-PRESENT: each room's expected set — what its unit type's enlarged plans (else its
    // level's trade plans) show in it, and its room type's project-rule set.
    let (sets, bad_sets) = expected_sets(&sc.d.project_rules);
    let mut rooms = 0usize;
    let mut without_set = BTreeSet::new();
    let mut room_ids = BTreeSet::new();
    let mut present = Present::default();
    if let Some(r) = on("G-PRESENT") {
        let tol_ft = tol(r, "plan_in", 6.0) / 12.0;
        let symbols = vp::Symbols::of(sc.d, sc.sp, sc.frame, &kinds, sc.rules);
        // The unit types' views, each measured on its room's walls for its turn (Q6339).
        let unit_views = super::validate_packet::UnitViews::of(sc.d, &units.view_rects(), sc.frame.upf(), symbols.marks());
        let measure = |level: &str, view: [f64; 4], room: [f64; 4]| unit_views.turn(view, sc.model, level, room);
        // The prints' marks of each kind (G-COVERAGE's reading): an element no symbol the job
        // read stands for, with a mark of its own kind by it, is one the prints show.
        let (stands, of_kind) = reading.as_ref().zip(kinds_of.as_ref()).map(|(rd, asg)| vc::stands(rd, asg)).unwrap_or_default();
        let mark_ft = tol(r, "mark_ft", vp::MARK_REACH_FT);
        let mut stands_at: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, st) in stands.iter().enumerate() {
            stands_at.entry(st.level.to_ascii_lowercase()).or_default().push(i);
        }
        let mut stand_used: BTreeSet<usize> = BTreeSet::new();
        let mut proposed_skipped = 0u64;
        let base_of = |id: &str| id.split('#').next().unwrap_or(id).to_string();
        let mut by_room: HashMap<String, Vec<&Item>> = HashMap::new();
        for (it, a) in &mine {
            match a {
                Some(a) => by_room.entry(base_of(&a.id)).or_default().push(*it),
                // On a wall (a device the build put on the wall's line, outside every room's
                // outline): the room on its side of the wall, a step past the wall's face.
                None => {
                    let side = walls.get(&it.level.to_ascii_lowercase()).and_then(|ws| {
                        let (dd, q, w) = ws
                            .iter()
                            .map(|w| {
                                let (dd, q) = seg_dist(it.at, w.a, w.b);
                                (dd, q, *w)
                            })
                            .filter(|x| x.0.is_finite())
                            .min_by(|x, y| x.0.total_cmp(&y.0))?;
                        let n = [it.at[0] - q[0], it.at[1] - q[1]];
                        let len = n[0].hypot(n[1]);
                        if dd > vp::WALL_REACH_FT || len < 1e-3 {
                            return None;
                        }
                        let step = (w.thickness_in / 24.0).max(0.0) + 0.3;
                        let p = [q[0] + n[0] / len * step, q[1] + n[1] / len * step];
                        by_level
                            .get(&it.level.to_ascii_lowercase())?
                            .iter()
                            .find(|x| x.kind != "zone" && inside(x.bbox, p) && (x.outline.len() < 3 || point_in(&x.outline, p)))
                            .copied()
                    });
                    if let Some(x) = side {
                        by_room.entry(base_of(&x.id)).or_default().push(*it);
                    }
                }
            }
        }
        let mut parts_of: HashMap<String, Vec<&Area>> = HashMap::new();
        for a in sc.areas.iter().filter(|a| a.kind != "zone") {
            parts_of.entry(base_of(&a.id)).or_default().push(a);
        }
        for a in sc.areas.iter().filter(|a| a.kind != "zone") {
            let room_id = base_of(&a.id);
            if !room_ids.insert(room_id.clone()) {
                continue;
            }
            rooms += 1;
            let parts: &[&Area] = parts_of.get(&room_id).map_or(&[], Vec::as_slice);
            let unit = units.get(&a.level, a.number.as_deref());
            // A proposed element (only a rule or a note calls for it) is not counted.
            let held_all: &[&Item] = by_room.get(&room_id).map_or(&[], Vec::as_slice);
            proposed_skipped += held_all.iter().filter(|it| it.proposed).count() as u64;
            let held_own: Vec<&Item> = held_all.iter().copied().filter(|it| !it.proposed).collect();
            let held: &[&Item] = &held_own;
            let room_label = a.number.as_deref().map_or_else(|| room_id.clone(), |n| format!("{} {n}", a.name.as_deref().unwrap_or(key::ROOM)));
            let room_type = unit.map(|u| u.name.clone()).or_else(|| a.name.clone()).unwrap_or_else(|| key::ROOM.into()).trim().to_ascii_lowercase();
            let mut counted = false;
            // 1. What the prints show in the room.
            let printed = if symbols.is_empty() {
                None
            } else {
                let look: Vec<vp::Held> = held.iter().map(|it| vp::Held { kind: &it.kind, mark: it.mark.as_deref(), at: it.at }).collect();
                unit.and_then(|u| symbols.enlarged(parts, u, &look, tol_ft, &measure)).or_else(|| symbols.trade_plans(parts, tol_ft))
            };
            if let Some(set) = &printed {
                present.room(&room_type, &a.level, set.basis, !counted);
                counted = true;
                let held_trade: Vec<&'static str> = held.iter().map(|it| super::validate_packet::trade_of_kind(&it.kind, sc.rules)).collect();
                // Each expected symbol to its nearest element of the same kind within the
                // tolerance, nearest pairs first.
                // A symbol of a sheet whose spots are reference only is the room's element of
                // its kind wherever it is in the room (after the pairs within the tolerance).
                let mut pairs: Vec<(bool, f64, usize, usize)> = Vec::new();
                for (i, ex) in set.items.iter().enumerate() {
                    let Some(sym) = symbols.syms.get(ex.sym) else { continue };
                    for (j, it) in held.iter().enumerate() {
                        let dd = it.dist_to(ex.at);
                        if (dd <= tol_ft || ex.reference_only.is_some())
                            && vp::same_kind(&sym.kind, sym.mark.as_deref(), &it.kind, it.mark.as_deref())
                        {
                            pairs.push((dd > tol_ft, dd, i, j));
                        }
                    }
                }
                pairs.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.cmp(&y.2)).then(x.3.cmp(&y.3)));
                let mut got: HashMap<usize, (usize, f64)> = HashMap::new();
                let mut taken: BTreeSet<usize> = BTreeSet::new();
                let (mut doubted, mut not_judged, mut own_source) = (0u64, 0u64, 0u64);
                for (_, dd, i, j) in pairs {
                    if got.contains_key(&i) || taken.contains(&j) {
                        continue;
                    }
                    got.insert(i, (j, dd));
                    taken.insert(j);
                }
                let sources = json!(set.sources);
                let tol_in = r2(tol_ft * 12.0);
                for (i, ex) in set.items.iter().enumerate() {
                    let Some(sym) = symbols.syms.get(ex.sym) else { continue };
                    let what = match &sym.mark {
                        Some(m) if !sym.kind.eq_ignore_ascii_case(m) => format!("{} ({m})", sym.kind.replace('_', " ")),
                        _ => sym.kind.replace('_', " "),
                    };
                    let shown_on = ex.view.clone().unwrap_or_else(|| ex.from.clone());
                    let sheet_at = sym.sheet_at.map(|p| pt([r2(p[0]), r2(p[1])]));
                    let source = json!({"sheet": ex.sheet, "view": ex.view, "at": sheet_at, "from": set.basis});
                    let matched = got.get(&i).and_then(|(j, dd)| held.get(*j).map(|it| (*it, *dd)));
                    // Where an unregistered (or loosely fitted) sheet puts a symbol is no measure:
                    // unsure, found or not.
                    // A view laid by a turn that isn't measured: what it shows and the room
                    // lacks is unsure (Q6339); what the room has passes.
                    let doubt = ex.doubt.clone().or_else(|| ex.turn_doubt.clone().filter(|_| matched.is_none()));
                    let verdict = match (&doubt, matched.is_some()) {
                        (Some(_), _) => "unsure",
                        (None, true) => "pass",
                        (None, false) => "missing",
                    };
                    tally(&r.rule.id, verdict);
                    present.add(&room_type, &a.level, verdict);
                    let key = sym.sheet_at.or(sym.plan.as_ref().map(|p| p.1)).unwrap_or(ex.at);
                    let id = format!("PS-{}", hash8(&format!("G-PRESENT|{room_id}|{}|{:.1},{:.1}|{verdict}", ex.sheet, key[0], key[1])));
                    let mut measured = json!({
                        "basis": set.basis, "room_type": room_type, "unit_type": unit.map(|u| u.id.clone()), "symbol": what,
                        key::KIND: sym.kind, "kind_from": sym.kind_from, "mark": sym.mark, "sheet": ex.sheet, "view": ex.view, "sheet_at": sheet_at,
                        "expected_at": pt([r2(ex.at[0]), r2(ex.at[1])]), "tolerance_in": tol_in,
                    });
                    if !sym.sheet.trim().is_empty() && !sym.sheet.eq_ignore_ascii_case(&ex.sheet) {
                        measured["read_as_sheet"] = json!(sym.sheet);
                    }
                    // The element read from this very symbol (its sheet point is the symbol's), or
                    // placed straight from it (on the symbol's point to a thousandth of an inch, a
                    // built part with no sheet point of its own): its distance to it is no measure.
                    let own = matched.is_some_and(|(it, dd)| {
                        dd * 12.0 < OWN_SOURCE_IN
                            || sym.sheet_at.zip(it.sheet_at).is_some_and(|(p, q)| {
                                let scale = 1.0 + p[0].abs().max(p[1].abs());
                                (p[0] - q.x).hypot(p[1] - q.y) <= 1e-9 * scale
                            })
                    });
                    let (issue, found, handle) = match matched {
                        _ if doubt.is_some() => {
                            doubted += 1;
                            let why = doubt.clone().unwrap_or_default();
                            measured["position_doubt"] = json!(why);
                            if let Some((it, dd)) = matched {
                                measured["nearest_in"] = json!(r2(dd * 12.0));
                                measured["nearest"] = json!(it.handle);
                            }
                            (
                                format!("{shown_on} shows a {what} in {room_label}, but {why}: not judged on its place"),
                                matched.map_or_else(
                                    || "nothing of that kind near where the sheet is laid".to_string(),
                                    |(it, _)| format!("a {} near it", it.kind),
                                ),
                                matched.map(|(it, _)| it.handle.clone()),
                            )
                        }
                        // Its sheet sends its spots to the architecture's plan, which places this
                        // element (Q6563): judged there (G-LAYOUT `governing`), said here.
                        Some((it, _)) if ex.reference_only.is_some() && gov.spot(&it.handle).is_some_and(|g| g.defer.locations) => {
                            let g = gov.spot(&it.handle).map(vg::Spot::to_json).unwrap_or_default();
                            let off = g["off_in"].as_f64().unwrap_or_default();
                            let view = g["view"].as_str().unwrap_or_default().to_string();
                            measured["governing"] = g;
                            (
                                format!(
                                    "{room_label} has the {what} {shown_on} shows; its place is judged against the governing plan {view} ({off:.1} in off it): the sheet's spots are reference only"
                                ),
                                format!("a {} in the room, {off:.1} in off the governing plan's spot", it.kind),
                                Some(it.handle.clone()),
                            )
                        }
                        Some((it, dd)) if ex.reference_only.is_some() => {
                            not_judged += 1;
                            measured["position_not_judged"] = json!(format!(
                                "{} says its spots are reference only: \"{}\"",
                                ex.sheet,
                                ex.reference_only.clone().unwrap_or_default()
                            ));
                            measured["off_in_not_judged"] = json!(r2(dd * 12.0));
                            (
                                format!(
                                    "{room_label} has the {what} {shown_on} shows (its place is not judged: the sheet's spots are reference only)"
                                ),
                                format!("a {} in the room", it.kind),
                                Some(it.handle.clone()),
                            )
                        }
                        Some((it, _)) if own => {
                            own_source += 1;
                            measured["compared_to"] =
                                json!("its own source: the element was read from this symbol, so its place is not measured here");
                            (
                                format!(
                                    "{room_label} has the {what} {shown_on} shows (the element read from it; its place is not measured against its own source)"
                                ),
                                format!("the {} read from this symbol", it.kind),
                                Some(it.handle.clone()),
                            )
                        }
                        Some((it, dd)) => {
                            measured["off_in"] = json!(r2(dd * 12.0));
                            (
                                format!("{room_label} has the {what} {shown_on} shows"),
                                format!("{} {:.1} in off", it.kind, dd * 12.0),
                                Some(it.handle.clone()),
                            )
                        }
                        None => (
                            format!("{shown_on} shows a {what} in {room_label}; the model has none of that kind within {tol_in} in of it"),
                            "nothing of that kind there".to_string(),
                            None,
                        ),
                    };
                    let f = json!({
                        "id": id,
                        "rule": r.rule.id,
                        "handle": handle,
                        key::KIND: sym.kind,
                        "mark": sym.mark,
                        "verdict": verdict,
                        "issue": issue,
                        "expected": format!("a {what} where {shown_on} shows it"),
                        "found": found,
                        "measured": measured,
                        "expected_source": source,
                        "evidence": [],
                        key::CONFIDENCE: 1.0,
                        "severity": r.rule.severity,
                        "area": room_id,
                        key::LEVEL: a.level,
                        "at": pt([r2(ex.at[0]), r2(ex.at[1])]),
                        "source": "prescreen",
                    });
                    findings.push((if verdict == "pass" { 9 } else { sev_rank(&r.rule.severity) }, f));
                }
                // Elements no symbol the job read stands for, with a plan mark of their own kind
                // (a tag, a legend symbol, a keynote marker) within `mark_ft`: nearest pairs
                // first, each mark once.
                // Only an element that would be called extra: of a trade those plans show, read
                // from a sheet compared here.
                let mut by_mark: Vec<(f64, usize, usize)> = Vec::new();
                for (j, it) in held.iter().enumerate() {
                    let trade = held_trade.get(j).copied().unwrap_or("general");
                    if taken.contains(&j) || !set.trades.contains(trade) {
                        continue;
                    }
                    let source_sheet = it.source.clone().or_else(|| print_sheet(sc.d, &it.handle, sc.frame.upf()));
                    if !set.compares(source_sheet.as_deref()) {
                        continue;
                    }
                    let h = it.handle.to_ascii_uppercase();
                    for &si in stands_at.get(&it.level.to_ascii_lowercase()).map_or(&[][..], Vec::as_slice) {
                        let Some(st) = stands.get(si) else { continue };
                        let dd = (it.at[0] - st.at[0]).hypot(it.at[1] - st.at[1]);
                        if dd <= mark_ft && !stand_used.contains(&si) && of_kind.get(st.def).is_some_and(|k| k.contains(&h)) {
                            by_mark.push((dd, j, si));
                        }
                    }
                }
                by_mark.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
                let mut marked: HashMap<usize, (usize, f64)> = HashMap::new();
                for (dd, j, si) in by_mark {
                    if marked.contains_key(&j) || stand_used.contains(&si) {
                        continue;
                    }
                    stand_used.insert(si);
                    marked.insert(j, (si, dd));
                }
                let mut marked_list: Vec<(&usize, &(usize, f64))> = marked.iter().collect();
                marked_list.sort_by_key(|x| *x.0);
                for (j, (si, dd)) in marked_list {
                    let (Some(it), Some(st)) = (held.get(*j), stands.get(*si)) else { continue };
                    tally(&r.rule.id, "pass");
                    present.add(&room_type, &a.level, "pass");
                    let what = match &it.mark {
                        Some(m) if !it.kind.eq_ignore_ascii_case(m) => format!("{} ({m})", it.kind.replace('_', " ")),
                        _ => it.kind.replace('_', " "),
                    };
                    let mut f = base(
                        r,
                        it,
                        Some(a),
                        "pass",
                        format!("{room_label} has the {what} {} shows there ({} of {})", st.sheet, st.how, st.what),
                        format!("a {what} where {} marks it", st.sheet),
                        format!("{} {:.1} ft from the mark", it.kind, dd),
                        json!({"basis": "plan_mark", "room_type": room_type, "unit_type": unit.map(|u| u.id.clone()), "mark": {"sheet": st.sheet, "sheet_at": pt(st.sheet_at), "how": st.how, key::KIND: st.what, "at": pt([r2(st.at[0]), r2(st.at[1])])}, "off_ft": r2(*dd), "reach_ft": r2(mark_ft), "read_by": "G-COVERAGE's reading of the plans"}),
                    );
                    f["id"] = json!(format!("PS-{}", hash8(&format!("G-PRESENT|{}|pass", it.handle))));
                    f["area"] = json!(room_id);
                    findings.push((9, f));
                }
                // Elements of the trades those plans show that no symbol stands for.
                let mut uncompared: BTreeMap<String, u64> = BTreeMap::new();
                for (j, it) in held.iter().enumerate() {
                    let trade = held_trade.get(j).copied().unwrap_or("general");
                    if taken.contains(&j) || marked.contains_key(&j) || !set.trades.contains(trade) {
                        continue;
                    }
                    let source_sheet = it.source.clone().or_else(|| print_sheet(sc.d, &it.handle, sc.frame.upf()));
                    // Read from a sheet not placed on this level's plan (nor the room's type's
                    // view): what that sheet shows was not compared, so it is not called extra.
                    if !set.compares(source_sheet.as_deref()) {
                        let sheet = source_sheet.as_deref().unwrap_or_default();
                        *uncompared
                            .entry(format!("elements read from {sheet}, a sheet not placed on its level's plan: not compared"))
                            .or_default() += 1;
                        continue;
                    }
                    tally(&r.rule.id, "extra");
                    present.add(&room_type, &a.level, "extra");
                    let what = match &it.mark {
                        Some(m) if !it.kind.eq_ignore_ascii_case(m) => format!("{} ({m})", it.kind.replace('_', " ")),
                        _ => it.kind.replace('_', " "),
                    };
                    let from = source_sheet.as_deref().map(|s| format!(" (read from {s})")).unwrap_or_default();
                    let mut f = base(
                        r,
                        it,
                        Some(a),
                        "extra",
                        format!("{room_label} has a {what}{from} that no {trade} plan compared here shows there"),
                        format!("only what the {trade} plans show"),
                        format!("a {what} no symbol stands for"),
                        json!({"basis": set.basis, "room_type": room_type, "unit_type": unit.map(|u| u.id.clone()), "trade": trade, "source_sheet": source_sheet, "sources": sources, "tolerance_in": tol_in}),
                    );
                    f["id"] = json!(format!("PS-{}", hash8(&format!("G-PRESENT|{}|extra", it.handle))));
                    f["area"] = json!(room_id);
                    f["severity"] = json!("low");
                    findings.push((2, f));
                }
                let notes = unmeasured.entry(r.rule.id.clone()).or_default();
                for (why, n) in std::mem::take(&mut uncompared) {
                    *notes.entry(why).or_default() += n;
                }
                if set.doubled > 0 {
                    *notes.entry("symbols two views or sheets show, counted once".into()).or_default() += set.doubled as u64;
                }
                for (n, why) in [
                    (doubted, "symbols of a sheet not registered on its level's plan, or loosely fitted: unsure, their place not measured"),
                    (not_judged, "symbols of a sheet whose notes make its spots reference only: present judged, place not"),
                    (own_source, "symbols matched to the element read from them: present judged, place not measured against its own source"),
                ] {
                    if n > 0 {
                        *notes.entry(why.into()).or_default() += n;
                    }
                }
                if set.foreign > 0 {
                    *notes.entry("symbols whose tag reads as another trade's kind than their sheet's, not expected".into()).or_default() +=
                        set.foreign as u64;
                }
                if notes.is_empty() {
                    unmeasured.remove(&r.rule.id);
                }
            }
            // 1b. The governing plan's noted spots no element of the sheets that send their
            // spots there took (Q6563): what the governing plan shows that the room may lack.
            for l in gov.loose.iter().filter(|l| l.room == room_id) {
                if !counted {
                    present.room(&room_type, &a.level, "governing_plan", true);
                    counted = true;
                }
                tally(&r.rule.id, "unsure");
                present.add(&room_type, &a.level, "unsure");
                let id = format!("PS-{}", hash8(&format!("G-PRESENT|{room_id}|governing|{:.1},{:.1}", l.sheet_at[0], l.sheet_at[1])));
                let from = l.from.join(", ");
                findings.push((
                    sev_rank(&r.rule.severity),
                    json!({
                        "id": id,
                        "rule": r.rule.id,
                        "verdict": "unsure",
                        "issue": format!(
                            "the governing plan {} shows a device with \"{}\" in {room_label}; no element read from {from} (whose spots are reference only) was paired with it within {} ft",
                            l.view, l.note.text, vg::PAIR_FT
                        ),
                        "expected": format!("a device where {} shows it", l.view),
                        "found": "nothing of the sheets it governs near it",
                        "measured": {"basis": "governing_plan", "room_type": room_type, "unit_type": unit.map(|u| u.id.clone()), "sheet": l.sheet, "view": l.view,
                            "sheet_at": pt([r2(l.sheet_at[0]), r2(l.sheet_at[1])]), "expected_at": pt([r2(l.at[0]), r2(l.at[1])]),
                            "note": {"text": l.note.text, "in": r2(l.note.inches), "by": l.note.by}, "reference_sheets": l.from},
                        "expected_source": {"sheet": l.sheet, "view": l.view, "at": pt([r2(l.sheet_at[0]), r2(l.sheet_at[1])]), "from": "governing_plan"},
                        "evidence": [],
                        key::CONFIDENCE: 1.0,
                        "severity": r.rule.severity,
                        "area": room_id,
                        key::LEVEL: a.level,
                        "at": pt([r2(l.at[0]), r2(l.at[1])]),
                        "source": "prescreen",
                    }),
                ));
            }
            // 2. The room type's project-rule set (counts).
            if let Some((ty, set)) = set_for(&sets, a.name.as_deref(), unit) {
                present.room(&room_type, &a.level, "project_rule", !counted);
                counted = true;
                for ex in set {
                    let found: Vec<&&Item> =
                        held.iter().filter(|it| ex.names.iter().any(|n| it.is(n)) && ex.mount.is_none_or(|m| it.mounting == m)).collect();
                    let n = found.len() as u32;
                    let verdict = if n < ex.count {
                        "missing"
                    } else if !ex.at_least && n > ex.count {
                        "extra"
                    } else {
                        "pass"
                    };
                    tally(&r.rule.id, verdict);
                    present.add(&room_type, &a.level, verdict);
                    let issue = match verdict {
                        "missing" => format!("{room_label} holds {n} of the {} its type ({}) expects", ex.label(), ty.replace('_', " ")),
                        "extra" => format!("{room_label} holds {n} where its type ({}) expects {}", ty.replace('_', " "), ex.label()),
                        _ => format!("{room_label} holds {}", ex.label()),
                    };
                    let handles: Vec<&str> = found.iter().take(50).map(|it| it.handle.as_str()).collect();
                    let id = format!("PS-{}", hash8(&format!("G-PRESENT|{room_id}|{}|{verdict}", ex.text)));
                    let centre = [(a.bbox[0] + a.bbox[2]) / 2.0, (a.bbox[1] + a.bbox[3]) / 2.0];
                    let f = json!({
                        "id": id,
                        "rule": r.rule.id,
                        "verdict": verdict,
                        "issue": issue,
                        "expected": ex.label(),
                        "found": format!("{n}"),
                        "measured": {"basis": "project_rule", "room_type": ty.replace('_', " "), "item": ex.text, "count": n, "handles": handles, "unit_type": unit.map(|u| u.id.clone())},
                        "evidence": [],
                        key::CONFIDENCE: 1.0,
                        "severity": if verdict == "extra" { "low".to_string() } else { r.rule.severity.clone() },
                        "area": room_id,
                        key::LEVEL: a.level,
                        "at": pt([r2(centre[0]), r2(centre[1])]),
                        "source": "prescreen",
                    });
                    let rank = match verdict {
                        "pass" => 9,
                        "extra" => 2,
                        _ => sev_rank(&r.rule.severity),
                    };
                    findings.push((rank, f));
                }
            }
            if !counted {
                without_set.insert(a.name.clone().or_else(|| unit.map(|u| u.name.clone())).unwrap_or_else(|| room_id.clone()));
            }
        }
        if proposed_skipped > 0 {
            *unmeasured
                .entry(r.rule.id.clone())
                .or_default()
                .entry("elements a build proposed (only a rule or a note calls for them, no document draws them): not counted".into())
                .or_default() += proposed_skipped;
        }
    }
    // G-KEYNOTE: what each keynote marker's note calls for, at the marker.
    if let Some(r) = on(super::validate_keynote::RULE) {
        use super::validate_keynote as vk;
        let things: Vec<vk::Thing> = all
            .iter()
            .map(|it| vk::Thing {
                handle: &it.handle,
                kind: &it.kind,
                name: it.name.as_deref(),
                mark: it.mark.as_deref(),
                level: &it.level,
                at: it.at,
            })
            .collect();
        let sizes: HashMap<String, String> = sc
            .model
            .elements
            .iter()
            .take(MAX_ELEMENTS)
            .filter_map(|e| Some((e.id.to_ascii_uppercase(), e.fields.get("size").or_else(|| e.fields.get("dimensions"))?.clone())))
            .collect();
        let cx = vk::Ctx { d: sc.d, sp: sc.sp, model: sc.model, prints: sc.prints, frame: sc.frame, areas: sc.areas, whole_levels: sc.whole_levels };
        let got = vk::check(&cx, r, &things, &sizes);
        for (rank, verdict, f) in got.findings {
            tally(vk::RULE, verdict);
            findings.push((rank, f));
        }
        let notes = unmeasured.entry(vk::RULE.to_string()).or_default();
        for (why, n) in got.unmeasured {
            *notes.entry(why).or_default() += n;
        }
        if notes.is_empty() {
            unmeasured.remove(vk::RULE);
        }
    }
    // G-UNDERGROUND: the documents' buried work against the model and the underground sheets.
    if let Some(r) = on(super::validate_underground::RULE) {
        use super::validate_underground as vu;
        let cx = super::validate_keynote::Ctx {
            d: sc.d,
            sp: sc.sp,
            model: sc.model,
            prints: sc.prints,
            frame: sc.frame,
            areas: sc.areas,
            whole_levels: sc.whole_levels,
        };
        let got = vu::check(&cx, r);
        for (rank, verdict, f) in got.findings {
            tally(vu::RULE, verdict);
            findings.push((rank, f));
        }
        if !got.unmeasured.is_empty() {
            let notes = unmeasured.entry(vu::RULE.to_string()).or_default();
            for (why, n) in got.unmeasured {
                *notes.entry(why).or_default() += n;
            }
        }
    }
    // The gear: working space, fill and lugs, size, recomputed from the documents.
    {
        use super::validate_gear as vg;
        let (sp_on, fill_on, size_on, bath_on) = (on(vg::SPACE), on(vg::FILL), on(vg::SIZE), on(vg::BATH));
        if sp_on.is_some() || fill_on.is_some() || size_on.is_some() || bath_on.is_some() {
            let cx =
                vg::Ctx { d: sc.d, sp: sc.sp, model: sc.model, frame: sc.frame, areas: sc.areas, whole_levels: sc.whole_levels, docs: sc.gear_docs };
            let got = vg::check(&cx, sp_on, fill_on, size_on, bath_on);
            for (rank, rule, verdict, f) in got.findings {
                tally(rule, verdict);
                findings.push((rank, f));
            }
            for (rule, whys) in got.unmeasured {
                let into = unmeasured.entry(rule).or_default();
                for (w, n) in whys {
                    *into.entry(w).or_default() += n;
                }
            }
        }
    }
    // The routed conduit: continuity, fill, box fill, derating, voltage drop, method, clashes and
    // the takeoff, recounted from the model's pieces.
    if sc.conduit {
        use super::validate_conduit as vc;
        let which = vc::On::of(|id| on(id));
        let cx = vc::Ctx {
            d: sc.d,
            sp: sc.sp,
            frame: sc.frame,
            areas: sc.areas,
            whole_levels: sc.whole_levels,
            takeoff: sc.conduit_takeoff,
            docs: sc.conduit_docs.unwrap_or(&vc::NO_DOCS),
        };
        let got = vc::check(&cx, which);
        for (rank, rule, verdict, f) in got.findings {
            tally(rule, verdict);
            findings.push((rank, f));
        }
        for (rule, whys) in got.unmeasured {
            let into = unmeasured.entry(rule).or_default();
            for (w, n) in whys {
                *into.entry(w).or_default() += n;
            }
        }
    }
    // G-COVERAGE: kind by kind, the prints' marks against the model's elements.
    let mut coverage = None;
    if let (Some(r), Some(rd), Some(asg)) = (on(vc::RULE), reading.as_ref(), kinds_of.as_ref()) {
        let got = vc::check(&cov_inp, r, rd, asg);
        for (rank, verdict, f) in got.findings {
            tally(vc::RULE, verdict);
            findings.push((rank, f));
        }
        if !got.unmeasured.is_empty() {
            let notes = unmeasured.entry(vc::RULE.to_string()).or_default();
            for (why, n) in got.unmeasured {
                *notes.entry(why).or_default() += n;
            }
        }
        coverage = Some(got.table);
    }
    // The value-engineering recommendations: tiers, areas, savings, RFIs, the design unchanged.
    if sc.conduit {
        use super::validate_value as vv;
        let which = vv::On::of(|id| on(id));
        let cx = vv::Ctx { d: sc.d, sp: sc.sp, frame: sc.frame, areas: sc.areas, whole_levels: sc.whole_levels, inputs: sc.value };
        let got = vv::check(&cx, which);
        for (rank, rule, verdict, f) in got.findings {
            tally(rule, verdict);
            findings.push((rank, f));
        }
        for (rule, whys) in got.unmeasured {
            let into = unmeasured.entry(rule).or_default();
            for (w, n) in whys {
                *into.entry(w).or_default() += n;
            }
        }
    }
    // Equipment connections against their submittals and the code (E-EQUIP-ELEC).
    if let Some(r) = on(super::validate_equip::RULE) {
        use super::validate_equip as ve;
        let cx = ve::Ctx { sp: sc.sp, docs: sc.equip_docs, frame: sc.frame, areas: sc.areas, whole: sc.whole_levels };
        let got = ve::check(&cx, r);
        for (rank, verdict, f) in got.findings {
            tally(ve::RULE, verdict);
            findings.push((rank, f));
        }
        if !got.unmeasured.is_empty() {
            let notes = unmeasured.entry(ve::RULE.to_string()).or_default();
            for (why, n) in got.unmeasured {
                *notes.entry(why).or_default() += n;
            }
        }
    }
    // The fixture schedule's checks (E-LUM-SCHEDULE).
    let mut fixture_table = None;
    if let Some(got) = fixtures {
        use super::validate_fixtures as vf;
        for (rank, verdict, f) in got.findings {
            tally(vf::RULE, verdict);
            findings.push((rank, f));
        }
        if !got.unmeasured.is_empty() {
            let notes = unmeasured.entry(vf::RULE.to_string()).or_default();
            for (why, n) in got.unmeasured {
                *notes.entry(why).or_default() += n;
            }
        }
        if !got.table.is_null() {
            fixture_table = Some(got.table);
        }
    }
    let mut products = super::validate_product::Tally::default();
    if let Some(found) = product {
        for (rule, verdicts) in found.checked {
            let into = checked.entry(rule).or_default();
            for (v, n) in verdicts {
                *into.entry(v).or_default() += n;
            }
        }
        for (rule, whys) in found.unmeasured {
            let into = unmeasured.entry(rule).or_default();
            for (w, n) in whys {
                *into.entry(w).or_default() += n;
            }
        }
        findings.extend(found.findings);
        products = found.tally;
    }
    if let Some(lit) = lighting {
        for (rule, verdicts) in lit.checked {
            let into = checked.entry(rule).or_default();
            for (v, n) in verdicts {
                *into.entry(v).or_default() += n;
            }
        }
        for (rule, whys) in lit.unmeasured {
            let into = unmeasured.entry(rule).or_default();
            for (w, n) in whys {
                *into.entry(w).or_default() += n;
            }
        }
        findings.extend(lit.findings);
    }
    // Each finding on an element carries what it is by the documents and what the build
    // corrected; a fail that is only the correction itself is judged on its basis (Q6259).
    super::validate_basis::Basis::of(sc.d).screen(&mut findings, &mut checked);
    findings.sort_by(|a, b| {
        let k = |f: &Value| {
            (
                f["rule"].as_str().unwrap_or_default().to_string(),
                f["area"].as_str().unwrap_or_default().to_string(),
                f["id"].as_str().unwrap_or_default().to_string(),
            )
        };
        a.0.cmp(&b.0).then_with(|| k(&a.1).cmp(&k(&b.1)))
    });
    let no_room = no_room_list(&mine, &by_level);
    Screened {
        no_room,
        findings: findings.into_iter().map(|(_, f)| f).collect(),
        checked,
        elements: mine.len(),
        rooms,
        without_set,
        disabled,
        bad_sets,
        unmatched,
        unmeasured,
        present,
        products,
        coverage,
        fixtures: fixture_table,
        governing: (!gov.defers.is_empty()).then(|| gov.to_json()),
    }
}

/// Fixture types listed in an answer's table, at most (all of them in the `path` file).
const FIXTURE_ROWS: usize = 60;

/// E-LUM-SCHEDULE's table in brief: the types (at most [`FIXTURE_ROWS`]) without each row's
/// cells, what was read, the RFIs.
fn fixtures_brief(t: &Value) -> Value {
    let types: Vec<Value> = t["types"].as_array().into_iter().flatten().take(FIXTURE_ROWS).cloned().collect();
    json!({
        "types": types,
        "types_total": t["types"].as_array().map_or(0, Vec::len),
        "schedule": {"tables": t["schedule"]["tables"].as_array().map_or(0, Vec::len), "types": t["schedule"]["types"], "pages_read": t["schedule"]["pages_read"], "no_substitutions": t["schedule"]["no_substitutions"]},
        "submittals": {"files": t["submittals"]["files"].as_array().map_or(0, Vec::len), "types": t["submittals"]["types"]},
        "plan_from": t["plan_from"],
        "rfis": t["rfis"],
    })
}

/// Kinds listed in an answer's coverage table, at most (all of them in the `path` file).
const COVERAGE_ROWS: usize = 40;

/// G-COVERAGE's table in brief: how many kinds by verdict, the first rows (zero-element kinds
/// first) with their plan marks by sheet and model count.
fn coverage_brief(t: &Value) -> Value {
    let kinds = t["kinds"].as_array().map_or(&[][..], Vec::as_slice);
    let mut by: BTreeMap<String, u64> = BTreeMap::new();
    for k in kinds {
        *by.entry(k["verdict"].as_str().unwrap_or("?").to_string()).or_default() += 1;
    }
    let zero = kinds.iter().filter(|k| k["verdict"] == "fail" && k["model"] == 0).count();
    let rows: Vec<Value> = kinds
        .iter()
        .filter(|k| k["verdict"] != "not_marked")
        .take(COVERAGE_ROWS)
        .map(|k| json!({key::KIND: k[key::KIND], "name": k["name"], "plan_marks": k["plan_marks"], "by_sheet": k["by_sheet"], "model": k["model"], "verdict": k["verdict"]}))
        .collect();
    json!({
        "kinds_defined": t["kinds_defined"],
        "by_verdict": by,
        "zero_in_model": zero,
        "unexplained_groups": t["unexplained_groups"].as_array().map_or(0, Vec::len),
        "kinds": rows,
    })
}

/// Elements listed in no area, at most.
const MAX_NO_ROOM: usize = 2_000;

/// The elements in no area of their level: handle, kind, level, point and the nearest area of
/// the level with its distance (feet), nearest-first by level.
fn no_room_list(mine: &[(&Item, Option<&Area>)], by_level: &HashMap<String, Vec<&Area>>) -> Vec<Value> {
    let mut out: Vec<(String, f64, Value)> = mine
        .iter()
        .filter(|(_, a)| a.is_none())
        .take(MAX_NO_ROOM)
        .map(|(it, _)| {
            let nearest = by_level
                .get(&it.level.to_ascii_lowercase())
                .into_iter()
                .flatten()
                .filter_map(|a| {
                    let d = a
                        .outline
                        .iter()
                        .zip(a.outline.iter().cycle().skip(1))
                        .take(10_000)
                        .map(|(x, y)| seg_dist(it.at, *x, *y).0)
                        .fold(f64::INFINITY, f64::min);
                    d.is_finite().then_some((a, d))
                })
                .min_by(|x, y| x.1.total_cmp(&y.1));
            let off = nearest.map_or(f64::INFINITY, |(_, d)| d);
            let v = json!({
                "handle": it.handle,
                key::KIND: it.kind,
                key::LEVEL: it.level,
                "at": pt([r2(it.at[0]), r2(it.at[1])]),
                "nearest_area": nearest.map(|(a, _)| a.id.clone()),
                "off_ft": nearest.map(|(_, d)| r2(d)),
            });
            (it.level.clone(), off, v)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    out.into_iter().map(|(_, _, v)| v).collect()
}

/// The sheet an element's properties say they were read from (its first print-sourced one).
/// The sheet an element was read from: its provenance's source, else its `sheet` record.
fn sheet_of(d: &Drawing, it: &Item) -> Option<String> {
    if let Some(s) = it.source.clone() {
        return Some(s);
    }
    let e = cadaddy_doc::Handle::parse_hex(&it.handle).and_then(|h| d.model.get(h))?;
    cadaddy_doc::props::read(&e.common.xdata).get("sheet").map(|p| p.text()).filter(|t| !t.trim().is_empty())
}

/// The governing documents of the typical rooms in scope ([`vg::Governing`]): read only when a
/// sheet's notes send its devices' locations or heights to the architecture's drawings.
fn governing(sc: &Scope, mine: &[(&Item, Option<&Area>)], units: &Units) -> vg::Governing {
    let texts = vh::texts(sc.d);
    let defers = vg::deferrals(sc.sp, &texts);
    if defers.is_empty() {
        return vg::Governing { defers, ..vg::Governing::default() };
    }
    let base_of = |id: &str| id.split('#').next().unwrap_or(id).to_string();
    // The wall items read from a sheet, by room.
    let mut cands: Vec<vg::Candidate> = Vec::new();
    let mut by_room: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (it, a) in mine.iter().filter(|(it, _)| !it.built && it.mounting != Mounting::Ceiling) {
        let (Some(a), Some(sheet)) = (a, sheet_of(sc.d, it)) else { continue };
        by_room.entry(base_of(&a.id)).or_default().push(cands.len());
        cands.push(vg::Candidate { handle: &it.handle, kind: &it.kind, at: it.at, sheet });
    }
    let mut rooms: Vec<vg::RoomIn> = Vec::new();
    for (id, members) in by_room {
        let parts: Vec<&Area> = sc.areas.iter().filter(|a| a.kind != "zone" && base_of(&a.id) == id).collect();
        let Some(first) = parts.first() else { continue };
        let Some(unit) = units.get(&first.level, first.number.as_deref()) else { continue };
        let Some(bbox) = parts.iter().map(|a| a.bbox).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]) else {
            continue;
        };
        rooms.push(vg::RoomIn { id, level: first.level.clone(), unit, outlines: parts.iter().map(|a| a.outline.clone()).collect(), bbox, members });
    }
    if rooms.is_empty() {
        return vg::Governing { defers, ..vg::Governing::default() };
    }
    let upf = sc.frame.upf();
    let views = super::validate_packet::UnitViews::of(sc.d, &units.view_rects(), upf, Vec::new());
    let measure = |level: &str, view: [f64; 4], room: [f64; 4]| views.turn(view, sc.model, level, room);
    vg::Governing::of(sc.d, sc.sp, upf, &texts, defers, &cands, &rooms, &measure)
}

fn print_sheet(d: &Drawing, handle: &str, upf: f64) -> Option<String> {
    let e = cadaddy_doc::Handle::parse_hex(handle).and_then(|h| d.model.get(h))?;
    let kind = super::elemprops::element_kind(e).unwrap_or_else(|| "device".into());
    super::elemprops::effective(e, &kind, upf)
        .into_iter()
        .take(200)
        .filter(|(_, pr, _)| pr.has_value() && pr.source.kind == cadaddy_doc::props::SourceKind::Print)
        .find_map(|(_, pr, _)| pr.source.doc.filter(|s| !s.trim().is_empty()).map(|s| s.chars().take(60).collect()))
}

// ---------------------------------------------------------------- the command

/// What [`screen_session`] screened: the drawing, its spec and model, the scope and the findings.
pub(crate) struct Screen {
    pub doc: std::sync::Arc<Drawing>,
    pub sp: BuildingSpec,
    pub model: Model,
    pub key: Value,
    pub areas: Vec<Area>,
    pub out: Screened,
}

/// Screen the active drawing over the scope `p` names (the whole building when it names none),
/// with the rules `only` (empty: all): what `validate.prescreen` lists, for other callers too
/// (the review list ranked by impact).
pub(crate) fn screen_session(s: &mut Session, p: &Value, only: &[String]) -> Result<Screen> {
    let doc = std::sync::Arc::clone(&s.state()?.doc);
    let d: &Drawing = &doc;
    let (sp, _) = current(s, CMD)?;
    let (model, frame) = model_of(d, &sp);
    // The scope: as `validate` takes it, inferred from what is given.
    let (key, areas) = super::validate_run::scope_areas(s, CMD, p, d, &sp, &model, &frame)?;
    let whole = matches!(key["scope"].as_str(), Some("building" | key::LEVEL));
    let (rules, _) = vr::effective(&d.project_rules).map_err(|e| bad(CMD, e))?;
    let prints: Option<Prints> = prints_of(&sp).cloned().or_else(|| super::validate::prints_from_job(s, &frame));
    let gear_docs = if super::validate_gear::wanted(&rules, only) { super::validate_gear::read_docs(s, &sp) } else { None };
    let conduit_takeoff = super::validate_conduit::read_takeoff(s, &rules, only);
    let value = super::validate_value::read(s, p, &rules, only).map_err(|e| bad(CMD, e))?;
    let equip_docs = if super::validate_equip::wanted(&rules, only) { super::validate_equip::read_docs(s, &sp) } else { None };
    let wants = |id: &str| rules.iter().any(|r| r.enabled && r.rule.id == id) && (only.is_empty() || only.iter().any(|o| o.eq_ignore_ascii_case(id)));
    // E-LUM-TYPE reads the schedule Validate re-reads too (beside the build's and the prints').
    let fixture_docs = (super::validate_fixtures::wanted(&rules, only) || wants(super::validate_lighting::TYPE))
        .then(|| super::validate_fixtures::read_docs(s, d, &sp));
    let conduit_docs = (wants(super::validate_conduit::DERATE) || wants(super::validate_conduit::VDROP))
        .then(|| super::validate_conduit::ScheduleDocs::read(s, d, &sp));
    let sc = Scope {
        d,
        sp: &sp,
        model: &model,
        frame: &frame,
        prints: prints.as_ref(),
        rules: &rules,
        areas: &areas,
        whole_levels: whole,
        only,
        gear_docs: gear_docs.as_ref(),
        conduit: true,
        conduit_takeoff: conduit_takeoff.as_ref(),
        value: value.as_ref(),
        equip_docs: equip_docs.as_ref(),
        fixture_docs: fixture_docs.as_ref(),
        conduit_docs: conduit_docs.as_ref(),
    };
    let out = screen(&sc);
    Ok(Screen { doc, sp, model, key, areas, out })
}

fn run_prescreen(s: &mut Session, p: &Value) -> Result<Value> {
    prescreen(s, p, false).map(|(r, _)| r)
}

/// The prescreen's answer and, with `keep`, every finding it listed (as its `path` file holds
/// them, at most [`MAX_WRITTEN`]): the accuracy measure (`validate.measure`) reads them whole
/// without a file between.
pub(crate) fn prescreen(s: &mut Session, p: &Value, keep: bool) -> Result<(Value, Vec<Value>)> {
    let start = web_time::Instant::now();
    let cursor = p.get("cursor").and_then(Value::as_u64).map_or(0, |c| c.min(10_000_000) as usize);
    let limit = match p.get("limit") {
        None | Some(Value::Null) => DEFAULT_LIMIT,
        Some(l) => l
            .as_u64()
            .map(|l| (l as usize).clamp(1, MAX_LIMIT))
            .ok_or_else(|| bad(CMD, format!("`limit` is a whole number from 1 to {MAX_LIMIT}")))?,
    };
    let only: Vec<String> = match p.get("rules") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .take(RULES.len() * 2)
            .map(|r| {
                r.as_str()
                    .map(|x| x.trim().to_ascii_uppercase())
                    .filter(|x| RULES.contains(&x.as_str()))
                    .ok_or_else(|| bad(CMD, format!("unknown prescreen rule {r} ({})", RULES.join(", "))))
            })
            .collect::<Result<Vec<_>>>()?,
        Some(_) => return Err(bad(CMD, format!("`rules` is a list of {}", RULES.join(", ")))),
    };
    let all = bool_or(p, "all", false);
    let path = str_param(p, "path").map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
    if let Some(f) = &path {
        super::exchange::guard_output(s, CMD, p, f)?;
    }
    let Screen { doc, sp, model, key, areas, out } = screen_session(s, p, &only)?;
    let d: &Drawing = &doc;
    let wall_list = walls_summary(&model, &areas);
    // Every built element outside its level's footprint (the scope's levels): none may be there
    // unsaid.
    let levels_in: BTreeSet<String> = areas.iter().map(|a| a.level.to_ascii_lowercase()).collect();
    let outside: Vec<Value> = super::propfill::outside_floors(d, &sp)
        .into_iter()
        .filter(|o| levels_in.contains(&o.level.to_ascii_lowercase()))
        .map(|o| {
            let mut v = o.to_json();
            let flagged = d.model.get(o.handle).and_then(|e| cadaddy_doc::props::read(&e.common.xdata).get(key::MISPLACED).map(|p| p.text()));
            v["flagged"] = json!(flagged);
            v
        })
        .collect();
    let mut outside_parts: BTreeMap<String, u64> = BTreeMap::new();
    for o in &outside {
        *outside_parts.entry(o["part"].as_str().unwrap_or("").to_string()).or_default() += 1;
    }
    let outside_floors = json!({
        "count": outside.len(),
        "flagged": outside.iter().filter(|o| !o["flagged"].is_null()).count(),
        "by_part": outside_parts,
    });
    let listed: Vec<&Value> = out.findings.iter().filter(|f| all || f["verdict"] != "pass").collect();
    let total = listed.len();
    let mut written = Value::Null;
    if let Some(f) = &path {
        let mut of = outside_floors.clone();
        of["elements"] = json!(outside.iter().take(MAX_WRITTEN).collect::<Vec<_>>());
        let body = json!({"scope": key, "checked": out.checked, "unmatched": out.unmatched.to_json(), "unmeasured": out.unmeasured, "walls": wall_list, "outside_floors": of, "no_room": out.no_room, "coverage": out.coverage, "fixtures": out.fixtures, "findings": listed.iter().take(MAX_WRITTEN).collect::<Vec<_>>()});
        let text = serde_json::to_string_pretty(&body).map_err(|e| bad(CMD, e.to_string()))?;
        super::exchange::write_file(CMD, f, text.as_bytes())?;
        written = json!(f);
    }
    let mut page: Vec<Value> = listed.iter().skip(cursor).take(limit).map(|f| (*f).clone()).collect();
    let mut r = json!({
        "scope": key,
        "areas": areas.len(),
        "rooms": out.rooms,
        "elements": out.elements,
        "checked": out.checked,
        "unmatched": out.unmatched.to_json(),
        "unmeasured": out.unmeasured,
        "walls": wall_list,
        "outside_floors": outside_floors,
        "total": total,
        "problems": out.problems(),
        "cursor": cursor,
        "findings": [],
        "rooms_without_set": out.without_set.iter().take(20).collect::<Vec<_>>(),
        "no_room": {"elements": out.no_room.len(), "first": out.no_room.iter().take(10).collect::<Vec<_>>()},
        "present": out.present.to_json(),
        "products": if out.products.is_empty() { Value::Null } else { out.products.to_json() },
        "coverage": out.coverage.as_ref().map(coverage_brief),
        "fixtures": out.fixtures.as_ref().map(fixtures_brief),
        "governing": out.governing,
        "disabled": out.disabled,
        "ms": start.elapsed().as_millis() as u64,
    });
    if !out.bad_sets.is_empty() {
        r["bad_sets"] = json!(out.bad_sets.iter().take(20).map(|(k, why)| json!({"key": k, "why": why})).collect::<Vec<_>>());
    }
    if !written.is_null() {
        r["path"] = written;
    }
    // A page that fits the answer.
    loop {
        r["findings"] = json!(page);
        let shown = page.len();
        if cursor + shown < total {
            r["next"] = json!({"cursor": cursor + shown});
        } else if let Some(o) = r.as_object_mut() {
            o.remove("next");
        }
        if shown <= 1 || r.to_string().len() <= ANSWER_MAX {
            break;
        }
        page.truncate(shown - 1);
    }
    if r.to_string().len() > ANSWER_MAX {
        r["rooms_without_set"] = json!(out.without_set.len());
        r["no_room"] = json!({"elements": out.no_room.len()});
    }
    let kept: Vec<Value> = if keep { listed.iter().take(MAX_WRITTEN).map(|f| (*f).clone()).collect() } else { Vec::new() };
    Ok((r, kept))
}

/// The walls G-HOST measures against on the scope's levels: the pieces standing on the floor,
/// the pieces over an opening, and the walls that can't be measured, with why (the first few).
fn walls_summary(model: &Model, areas: &[Area]) -> Value {
    let levels: BTreeSet<String> = areas.iter().map(|a| a.level.to_ascii_lowercase()).collect();
    let on = |l: &str| levels.contains(&l.to_ascii_lowercase());
    let mut why: BTreeMap<&str, u64> = BTreeMap::new();
    let mut first: Vec<Value> = Vec::new();
    for u in model.unmeasured_walls.iter().filter(|u| on(&u.level)) {
        *why.entry(u.why.as_str()).or_default() += 1;
        if first.len() < 10 {
            first.push(json!({"handle": u.id, key::LEVEL: u.level, "at": pt([r2(u.at[0]), r2(u.at[1])]), "why": u.why}));
        }
    }
    let elements: BTreeSet<&str> = model
        .walls
        .iter()
        .filter(|w| on(&w.level))
        .map(|w| w.id.as_str())
        .chain(model.wall_spans.iter().filter(|s| on(&s.wall.level)).map(|s| s.wall.id.as_str()))
        .chain(model.unmeasured_walls.iter().filter(|u| on(&u.level)).map(|u| u.id.as_str()))
        .collect();
    json!({
        "elements": elements.len(),
        "pieces": model.walls.iter().filter(|w| on(&w.level)).count(),
        "over_openings": model.wall_spans.iter().filter(|s| on(&s.wall.level)).count(),
        "unmeasured": {"walls": why.values().sum::<u64>(), "why": why, "first": first},
    })
}

/// Each device in a ganged box (a box atom's `devices`): the other devices in it, by handle.
fn gang_mates(d: &Drawing) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for e in d.model.iter().take(2_000_000) {
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let Some(list) = ps.get("devices").map(|p| p.text()).filter(|_| ps.get("atom").is_some()) else { continue };
        let hs: Vec<String> = list.split(',').map(|h| h.trim().to_ascii_uppercase()).filter(|h| !h.is_empty()).take(16).collect();
        for h in &hs {
            out.entry(h.clone()).or_default().extend(hs.iter().filter(|x| *x != h).cloned());
        }
    }
    out
}

/// Whether the build set a device at its gang's height (its `mount_height` corrected, its own
/// kept as `design:mount_height`).
fn set_at_gang_height(d: &Drawing, handle: &str) -> bool {
    cadaddy_doc::Handle::parse_hex(handle).and_then(|h| d.model.get(h)).is_some_and(|e| {
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        ps.get("design:mount_height").is_some() && ps.get("correction:mount_height").is_some_and(|c| c.text().contains("ganged"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(id: &str, a: [f64; 2], b: [f64; 2], t: f64) -> ModelWall {
        ModelWall { id: id.into(), level: "L1".into(), a, b, thickness_in: t, stud_in: None, wall_type: Some("Partition".into()) }
    }

    #[test]
    fn host_of_reads_the_stored_host_then_the_wall_there_at_its_height() {
        // W1 along y = 0 (6"), with a door from x 4 to 7 under its header D1 (from 84"); W2 a
        // partition 2' north.
        let walls =
            [wall("W1", [0.0, 0.25], [4.0, 0.25], 6.0), wall("W1", [7.0, 0.25], [10.0, 0.25], 6.0), wall("W2", [0.0, 2.75], [10.0, 2.75], 6.0)];
        let header = WallSpan { wall: wall("W1", [4.0, 0.25], [7.0, 0.25], 6.0), bottom_in: 84.0, top_in: 108.0 };
        let ws: Vec<&ModelWall> = walls.iter().collect();
        let ss = [&header];
        // Beside the door, at 18": on W1.
        let h = host_of([2.0, 0.55], Some(18.0), None, &ws, &ss, 6.0);
        assert_eq!((h.face.as_ref().map(|f| f.wall.as_str()), h.from, h.opening.is_none()), (Some("W1"), "nearest", true), "{h:?}");
        // Under the header at 18": in the opening.
        let h = host_of([5.5, 0.55], Some(18.0), None, &ws, &ss, 6.0);
        let (f, bottom, _) = h.opening.clone().unwrap_or_else(|| panic!("{h:?}"));
        assert_eq!(f.wall, "W1");
        assert!((f.off_face_in - 0.6).abs() < 1e-6 && bottom == 84.0, "{h:?}");
        // Over the door at 90": on the header.
        let h = host_of([5.5, 0.55], Some(90.0), None, &ws, &ss, 6.0);
        assert!(h.opening.is_none() && h.face.as_ref().is_some_and(|f| f.wall == "W1" && f.off_face_in.abs() < 1.0), "{h:?}");
        // No height known: the header counts.
        let h = host_of([5.5, 0.55], None, None, &ws, &ss, 6.0);
        assert!(h.opening.is_none() && h.face.is_some(), "{h:?}");
        // Its record names W2, which it is on: measured to W2 even where W1 is nearer.
        let h = host_of([2.0, 2.45], Some(18.0), Some("w2"), &ws, &ss, 6.0);
        assert_eq!((h.face.as_ref().map(|f| f.wall.as_str()), h.from), (Some("W2"), "stored"), "{h:?}");
        // Its record names W2, but it is on W1: on W1, the record noted.
        let h = host_of([2.0, 0.55], Some(18.0), Some("W2"), &ws, &ss, 6.0);
        assert_eq!((h.face.as_ref().map(|f| f.wall.as_str()), h.from), (Some("W1"), "nearest"), "{h:?}");
        assert_eq!(h.stored_elsewhere.as_ref().map(|s| s.0.as_str()), Some("W2"), "{h:?}");
        // Its record names a wall the model doesn't have: the nearest, the record noted.
        let h = host_of([2.0, 0.55], Some(18.0), Some("ABC"), &ws, &ss, 6.0);
        assert_eq!((h.face.as_ref().map(|f| f.wall.as_str()), h.stored_missing.as_deref()), (Some("W1"), Some("ABC")), "{h:?}");
        // Floating 1.5' off its stored host with nothing nearer: measured to the host.
        let h = host_of([2.0, 1.25], Some(18.0), Some("W2"), &ws, &ss, 6.0);
        assert_eq!((h.face.as_ref().map(|f| f.wall.as_str()), h.from), (Some("W2"), "stored"), "{h:?}");
        assert!(h.face.as_ref().is_some_and(|f| f.off_face_in > 6.0), "{h:?}");
    }

    #[test]
    fn the_nearest_face_is_measured_signed_from_the_face() {
        let ws = [wall("W1", [0.0, 0.0], [20.0, 0.0], 6.0), wall("W2", [0.0, 0.0], [0.0, 20.0], 6.0)];
        // On the north face of W1 (3 in from the centreline).
        let f = nearest_wall([5.0, 0.25], &ws, 10.0).unwrap();
        assert_eq!(f.wall, "W1");
        assert_eq!(f.face, "north");
        assert!(f.off_face_in.abs() < 1e-6, "{f:?}");
        assert!((f.along_ft - 5.0).abs() < 1e-9);
        // Two feet into the room.
        let f = nearest_wall([5.0, 2.25], &ws, 10.0).unwrap();
        assert!((f.off_face_in - 24.0).abs() < 1e-6, "{f:?}");
        // Inside the wall: negative.
        let f = nearest_wall([5.0, -0.1], &ws, 10.0).unwrap();
        assert_eq!(f.face, "south");
        assert!(f.off_face_in < 0.0);
        // The nearer of two walls; none past the reach.
        assert_eq!(nearest_wall([0.5, 8.0], &ws, 10.0).unwrap().wall, "W2");
        assert!(nearest_wall([50.0, 50.0], &ws, 10.0).is_none());
    }

    #[test]
    fn expected_sets_read_and_bad_ones_are_refused() {
        let set = parse_expect("panel=1; ptac=1; exhaust_fan|ef@ceiling=1, receptacle=4+").unwrap();
        assert_eq!(set.len(), 4);
        assert_eq!(set[2].names, vec!["exhaust_fan", "ef"]);
        assert_eq!(set[2].mount, Some(Mounting::Ceiling));
        assert!(set[3].at_least && set[3].count == 4);
        assert_eq!(set[2].label(), "1 exhaust_fan or ef in the ceiling");
        for bad in ["", "ptac", "ptac=x", "ptac=-1", "ptac=5000", "ptac@roof=1", "=1", "|=1"] {
            assert!(parse_expect(bad).is_err(), "{bad}");
        }
        assert!(check_expect_rule(RuleDomain::Custom, "prescreen.expect.guest room", "ptac=1").is_ok());
        assert!(check_expect_rule(RuleDomain::Tolerance, "prescreen.expect.guest room", "ptac=1").is_err());
        assert!(check_expect_rule(RuleDomain::Custom, "prescreen.expect.", "ptac=1").is_err());
        assert_eq!(room_type_of("prescreen.expect.Guest Room"), "guest_room");
    }

    #[test]
    fn the_longest_matching_room_type_wins() {
        let sets = vec![("room".to_string(), parse_expect("receptacle=1").unwrap()), ("guest_room".to_string(), parse_expect("ptac=1").unwrap())];
        assert_eq!(set_for(&sets, Some("GUEST ROOM"), None).map(|s| s.0.as_str()), Some("guest_room"));
        assert_eq!(set_for(&sets, Some("Storage Room"), None).map(|s| s.0.as_str()), Some("room"));
        assert!(set_for(&sets, Some("Office"), None).is_none());
        let unit = UnitOf { id: "ut-king".into(), name: "Guest Room King".into(), hand: "normal".into(), ty: Value::Null, fit: Value::Null };
        assert_eq!(set_for(&sets, Some("UNIT 214"), Some(&unit)).map(|s| s.0.as_str()), Some("guest_room"));
    }

    /// A hotel's worth (6 levels, 600 rooms, 15,000 elements, 2,400 walls) is screened in
    /// well under the 30 s a whole building may take (the model read is `bim.validate`'s own).
    #[test]
    fn a_hotel_sized_model_is_screened_fast() {
        use cadaddy_doc::projrules::RuleValue;
        use cadaddy_walk3d::validate::Element;
        let sp = BuildingSpec::from_json(
            &json!({"units_per_foot": 12, "levels": (1..=6).map(|i| json!({"name": format!("L{i}"), "elevation_ft": (i - 1) * 10, "height_ft": 10, "ceiling_ft": 9})).collect::<Vec<_>>()})
                .to_string(),
        )
        .unwrap();
        let mut d = Drawing::default();
        d.project_rules.set(RuleDomain::Custom, "prescreen.expect.guest room", RuleValue::new("ptac=1; receptacle=4+; switch=1"), "test");
        d.project_rules.set(RuleDomain::MountingHeight, "receptacle/general", RuleValue::new("18"), "test");
        let frame = Frame::of_spec(&d, &sp);
        let mut model = Model::default();
        let mut areas = Vec::new();
        for l in 1..=6 {
            let level = format!("L{l}");
            for r in 0..100 {
                let (x0, y0) = (f64::from(r % 20) * 15.0, f64::from(r / 20) * 12.0);
                let b = [x0, y0, x0 + 15.0, y0 + 12.0];
                areas.push(Area {
                    id: format!("{level}/{l}{r:02}"),
                    kind: "room",
                    level: level.clone(),
                    number: Some(format!("{l}{r:02}")),
                    name: Some("Guest Room".into()),
                    room: None,
                    stretch: None,
                    outline: vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]],
                    bbox: b,
                });
                for (k, (a, bb)) in [
                    ([x0, y0], [x0 + 15.0, y0]),
                    ([x0, y0], [x0, y0 + 12.0]),
                    ([x0 + 15.0, y0], [x0 + 15.0, y0 + 12.0]),
                    ([x0, y0 + 12.0], [x0 + 15.0, y0 + 12.0]),
                ]
                .into_iter()
                .enumerate()
                {
                    model.walls.push(ModelWall {
                        id: format!("W{l}-{r}-{k}"),
                        level: level.clone(),
                        a,
                        b: bb,
                        thickness_in: 5.0,
                        stud_in: None,
                        wall_type: None,
                    });
                }
                for e in 0..25 {
                    let kind = ["receptacle", "switch", "ptac", "data_outlet", "thermostat"][e % 5];
                    let t = f64::from(e as u32) / 25.0;
                    model.elements.push(Element {
                        id: format!("{l:X}{r:03X}{e:02X}"),
                        kind: kind.into(),
                        level: level.clone(),
                        at: [x0 + 0.5 + 14.0 * t, y0 + 0.3 + if e % 2 == 0 { 0.0 } else { 3.0 }],
                        z_in: Some(18.0),
                        mounting: Mounting::Wall,
                        ..Element::default()
                    });
                }
            }
        }
        let (rules, _) = vr::effective(&d.project_rules).unwrap();
        let t = web_time::Instant::now();
        let out = screen(&Scope {
            d: &d,
            sp: &sp,
            model: &model,
            frame: &frame,
            prints: None,
            gear_docs: None,
            conduit: true,
            conduit_takeoff: None,
            value: None,
            equip_docs: None,
            fixture_docs: None,
            conduit_docs: None,
            rules: &rules,
            areas: &areas,
            whole_levels: true,
            only: &[],
        });
        let ms = t.elapsed().as_millis();
        assert_eq!(out.rooms, 600);
        assert_eq!(out.elements, 15_000);
        let host = out.checked.get("G-HOST").map_or(0, |m| m.values().sum::<u64>());
        assert!(host >= 9_000, "{:?}", out.checked);
        assert!(out.checked.get("G-HEIGHT").is_some_and(|m| m.get("pass").copied().unwrap_or(0) > 0), "{:?}", out.checked);
        assert_eq!(out.checked.get("G-PRESENT").map_or(0, |m| m.values().sum::<u64>()), 1_800);
        assert!(ms < 10_000, "screened in {ms} ms");
        eprintln!("hotel-sized prescreen: {ms} ms, {} findings", out.findings.len());
    }

    /// The kinds the PDF→BIM job builds each get a rule of their own (none is `unmatched`), and a
    /// device whose mounting nothing says is not measured against a wall.
    #[test]
    fn the_jobs_kinds_all_have_rules() {
        use cadaddy_walk3d::validate::Element;
        let sp = BuildingSpec::from_json(
            &json!({"units_per_foot": 12, "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9}]}).to_string(),
        )
        .unwrap();
        let d = Drawing::default();
        let frame = Frame::of_spec(&d, &sp);
        let mut model = Model::default();
        for (k, (a, b)) in
            [([0.0, 0.0], [20.0, 0.0]), ([20.0, 0.0], [20.0, 12.0]), ([20.0, 12.0], [0.0, 12.0]), ([0.0, 12.0], [0.0, 0.0])].into_iter().enumerate()
        {
            model.walls.push(ModelWall { id: format!("W{k}"), level: "L1".into(), a, b, thickness_in: 6.0, stud_in: None, wall_type: None });
        }
        let kinds = [
            ("fire_alarm_device", Mounting::Unknown),
            ("horn_strobe", Mounting::Wall),
            ("ptac", Mounting::Unknown),
            ("equipment_connection", Mounting::Unknown),
            ("occupancy_sensor", Mounting::Unknown),
            ("plumbing_fixture", Mounting::Unknown),
            ("return_grille", Mounting::Unknown),
            ("exhaust_grille", Mounting::Unknown),
            ("exhaust_fan", Mounting::Unknown),
        ];
        for (i, (kind, mounting)) in kinds.iter().enumerate() {
            model.elements.push(Element {
                id: format!("E{i:02X}"),
                kind: kind.to_string(),
                level: "L1".into(),
                at: [1.0 + 2.0 * i as f64, 0.25],
                z_in: Some(80.0),
                mounting: *mounting,
                ..Element::default()
            });
        }
        let b = [0.0, 0.0, 20.0, 12.0];
        let areas = vec![Area {
            id: "L1/101".into(),
            kind: "room",
            level: "L1".into(),
            number: Some("101".into()),
            name: Some("Room".into()),
            room: None,
            stretch: None,
            outline: vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]],
            bbox: b,
        }];
        let (rules, _) = vr::effective(&d.project_rules).unwrap();
        let out = screen(&Scope {
            d: &d,
            sp: &sp,
            model: &model,
            frame: &frame,
            prints: None,
            gear_docs: None,
            conduit: true,
            conduit_takeoff: None,
            value: None,
            equip_docs: None,
            fixture_docs: None,
            conduit_docs: None,
            rules: &rules,
            areas: &areas,
            whole_levels: false,
            only: &[],
        });
        assert_eq!(out.elements, kinds.len());
        assert_eq!(out.unmatched.elements, 0, "every kind has a rule: {:?}", out.unmatched.kinds);
        // The horn strobe is measured on its wall; the fire alarm device of no mounting is left to the judge.
        let measured: Vec<&str> = out.findings.iter().filter(|f| f["rule"] == "G-HOST").filter_map(|f| f["handle"].as_str()).collect();
        assert!(measured.contains(&"E01") && !measured.contains(&"E00"), "{measured:?}");
        let why = out.unmeasured.get("G-HOST").map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
        assert!(why.iter().any(|w| w.contains("mounting not known")), "{:?}", out.unmeasured);
    }

    #[test]
    fn an_elements_printed_height_is_its_documented_height_a_default_is_not() {
        use cadaddy_doc::props::{Prop, Props, Source, SourceKind};
        let with = |kind: SourceKind, doc: &str| {
            let mut store = Props::default();
            store.set("mount_height", Prop::new(44.0, Source::from_doc(kind, doc)).with_unit("in"));
            let mut e = cadaddy_doc::Entity::new(
                cadaddy_doc::Handle(1),
                cadaddy_doc::EntityKind::Line(cadaddy_doc::Line {
                    a: cadaddy_geom::Vec3::new(0.0, 0.0, 0.0),
                    b: cadaddy_geom::Vec3::new(1.0, 0.0, 0.0),
                }),
            );
            e.common.xdata = cadaddy_doc::props::write(&[], &store).into();
            e
        };
        let noted = documented_height(&with(SourceKind::Note, "44\" AFF on E-6")).unwrap();
        assert!((noted.0 - 44.0).abs() < 1e-9 && noted.1.contains("E-6"), "{noted:?}");
        assert_eq!(documented_height(&with(SourceKind::Default, "the usual height")), None);
        assert_eq!(documented_height(&with(SourceKind::Rule, "project rule")), None);
    }

    #[test]
    fn items_match_by_kind_words_marks_and_patterns() {
        let it = Item {
            handle: "1A".into(),
            kind: "gfci_receptacle".into(),
            kind_from: "element",
            category: None,
            mark: Some("EF-2".into()),
            name: Some("Duplex Receptacle".into()),
            level: "L1".into(),
            at: [0.0, 0.0],
            design_at: None,
            z_in: None,
            z_span_in: None,
            mounting: Mounting::Wall,
            built: false,
            host: None,
            size_ft: None,
            record: None,
            aff_documented: false,
            sheet_at: None,
            source: None,
            proposed: false,
            rule_only: false,
        };
        assert!(it.is("receptacle") && it.is("ef-2") && it.is("ef-*") && it.is("duplex"));
        assert!(!it.is("ptac") && !it.is("e*x") && !it.is("panel"));
        // Moved for the field (Q6252): found where it stands and where the documents put it.
        let moved = Item { at: [2.0, 0.0], design_at: Some([0.0, 0.0]), ..it };
        assert!(moved.dist_to([0.1, 0.0]) < 0.2 && moved.dist_to([2.0, 0.1]) < 0.2);
    }

    #[test]
    fn a_device_moved_for_the_field_keeps_its_design_spot() {
        use cadaddy_doc::props::{Prop, Props, Source};
        let mut ps = Props::default();
        ps.set("location", Prop::new("12.00, 5.00, 1.50", Source::computed()));
        let mut e = cadaddy_doc::Entity::new(
            cadaddy_doc::Handle(0x2A),
            cadaddy_doc::EntityKind::Point(cadaddy_doc::Point { p: cadaddy_geom::Vec3::new(0.0, 0.0, 0.0), angle: 0.0 }),
        );
        e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &ps).into();
        assert_eq!(design_spot(&e, [100.0, 50.0]), None, "no correction: no design spot");
        ps.set("design:location", Prop::new("10.00, 5.00, 1.50", Source::computed()));
        e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &ps).into();
        // Moved 2 ft along x: its design spot is 2 ft back from its point, in the item's frame.
        assert_eq!(design_spot(&e, [100.0, 50.0]), Some([98.0, 50.0]));
    }
}
