//! Plumbing as it is built (Q6161): drainage that falls and runs under the lowest slab, stacks
//! that are one riser from the floor they start on to the floor they end on, and each fixture
//! connected to its waste, vent and water lines.
//!
//! The numbers (slopes, the invert where the plans print none, how far a fixture's connection
//! reaches, which lines each kind of fixture takes) are rules data: `plumbing.json`, each with its
//! code section or marked a company default.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_doc::props::{self, Prop, Source, SourceKind};
use cadaddy_doc::{Drawing, Handle};
use cadaddy_geom::{Bounds2, Vec2};
use cadaddy_walk3d::{BuildingSpec, Level};
use serde::Deserialize;
use serde_json::{Value, json};

use super::propfill::WithNote;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Rules {
    drainage_systems: Vec<String>,
    least_drain: LeastDrain,
    least_vent: LeastVent,
    drainage_slope: Vec<Slope>,
    below_slab_invert_in: f64,
    below_slab_why: String,
    /// A drain no plan draws, above grade: its top this far under the finished floor it serves
    /// (the floor's deck), inside the floor/ceiling assembly, and why.
    in_floor_top_in: f64,
    in_floor_why: String,
    /// The vent systems, and how far over its storey's ceiling a vent no plan draws that was laid
    /// under the ceiling runs (inches), and why.
    vent_systems: Vec<String>,
    vent_above_ceiling_in: f64,
    vent_why: String,
    stack_join_ft: f64,
    connect_reach_ft: f64,
    needs: Vec<Need>,
    /// Which of its lines a fixture's schedule row decides ([`fixture_services`]).
    schedule_services: ScheduleServices,
    system_names: BTreeMap<String, String>,
    /// The systems whose drawn pipe on a storey means fixtures there (`fixture_systems_basis`).
    fixture_systems: Vec<String>,
    /// Each fixture connection's vertical leg ([`fixture_legs`]).
    fixture_legs: LegRules,
    /// The stacks a storey's drains no stack serves are carried down by ([`drain_stacks`]).
    drain_stacks: DrainStackRules,
    /// How a stack or riser tag is read ([`stack_tag`]).
    stack_tags: StackTagRules,
    /// Each vent stack's base, top and storeys ([`vent_stacks`], [`vent_stack_bases`]).
    vent_stacks: VentStackRules,
    /// Which pipes drain by gravity, their least falls and how slope notes are read
    /// ([`DrainSlopes`], [`fall_to_outlets`]).
    gravity: GravityRules,
}

/// The rules data of the gravity pipes (`plumbing.json` `gravity`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GravityRules {
    /// The services (walk3d `pipe_services.json` keys) that drain by gravity.
    services: Vec<String>,
    /// The least fall of a service the drainage table doesn't set.
    service_slopes: Vec<ServiceSlope>,
    /// A drain's end this close to another drain of its service (feet) joins it.
    join_ft: f64,
    join_basis: String,
    /// The equipment kinds a condensate drain falls away from, and how near (feet) its end is at one.
    upstream_equipment_kinds: Vec<String>,
    equipment_reach_ft: f64,
    outlet_basis: String,
    notes: SlopeNoteRules,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ServiceSlope {
    service: String,
    in_per_ft: f64,
    source: String,
}

/// How a slope note is read ([`slope_notes`]).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SlopeNoteRules {
    hit_words: Vec<String>,
    per_foot: Vec<String>,
    percent: Vec<String>,
    service_words: Vec<ServiceWords>,
    /// The services a note naming none is about.
    unnamed_services: Vec<String>,
    /// A note with one of these is about something else (a roof, a duct, the site) ...
    not_words: Vec<String>,
    /// ... and with one of these, unless it names a pipe's service (a floor sloped to its drain).
    unnamed_not_words: Vec<String>,
    larger_words: Vec<String>,
    smaller_words: Vec<String>,
    /// A fall steeper than this (in/ft) is not a pipe's slope.
    max_in_per_ft: f64,
    basis: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ServiceWords {
    service: String,
    words: Vec<String>,
}

/// The rules data of [`drain_stacks`] (`plumbing.json` `drain_stacks`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct DrainStackRules {
    systems: Vec<String>,
    /// A storey's drains this close to a stack (feet) are joined to it by an arm.
    reach_ft: f64,
    min_size_in: f64,
    basis: String,
    arm_basis: String,
    /// The lines whose stacks are offset to the stack the floor below draws ([`descend`]).
    offset_systems: Vec<String>,
    /// How far (feet, on the plan) a stack is offset to the one the floor below draws.
    offset_reach_ft: f64,
    offset_basis: String,
}

/// The rules data of [`vent_stacks`] (`plumbing.json` `vent_stacks`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VentStackRules {
    /// The vent lines whose stacks are built.
    systems: Vec<String>,
    /// The drainage lines a vent stack vents (its base connects to their stack).
    pair_systems: Vec<String>,
    /// How far (feet, on the plan) from a vent stack the drainage stack it vents stands.
    pair_reach_ft: f64,
    /// How far (feet, on the plan) from a vent stack a storey's drains stand for it to be that
    /// storey's wet wall (the stack goes on down through it).
    wet_wall_reach_ft: f64,
    /// How far over the roof (inches) a vent stack through it ends.
    through_roof_in: f64,
    base_basis: String,
    down_basis: String,
    branch_basis: String,
    roof_basis: String,
}

/// What a vent stack's height source says once [`vent_stacks`] or [`vent_stack_bases`] has
/// started it at its connection (a rerun leaves it).
const VENT_BASE: &str = "vent stack base:";

/// How the height source of the level arm joining a vent stack's base to its drain begins.
const VENT_BASE_ARM: &str = "inferred (vent stack base";

/// How the height source of a stack offset [`drain_stacks`] lays in begins.
pub(crate) const OFFSET_SOURCE: &str = "inferred (stack offset";

/// Where a stack carried down from a storey stops ([`descend`]): the storey it stands on (index
/// into the storeys), the drawn stack of the storey under that one it is offset to (on the plan of
/// the storey it stands on, and that storey's name), and how many floors it passes whose plans
/// draw a stack of its line, none at its place.
struct Descent {
    stand: usize,
    target: Option<([f64; 2], String)>,
    through_undrawn: usize,
}

/// A stack of `system` going down from storey `from` at `p` (on its plan): on each storey under it,
/// it goes on down where that storey's plan draws a stack of the line at its place (within
/// `join`), or where the storey has drains of its own there (`drains_near`: a wet wall); else,
/// where the storey draws a stack of the line within `offset_reach`, it stops on the storey above
/// that one and is offset there to the nearest (`drawn`: storey index, point on its plan, system).
/// `levels`: the storeys lowest first (name, elevation, plan anchor).
#[allow(clippy::too_many_arguments)]
fn descend(
    levels: &[(String, f64, Vec2)],
    drawn: &[(usize, [f64; 2], String)],
    drains_near: &dyn Fn(usize, [f64; 2]) -> bool,
    from: usize,
    p: [f64; 2],
    system: &str,
    join: f64,
    offset_reach: f64,
) -> Descent {
    let mut out = Descent { stand: 0, target: None, through_undrawn: 0 };
    let Some((_, _, a_from)) = levels.get(from) else { return out };
    for l in (0..from).rev() {
        let Some((name, _, a_l)) = levels.get(l) else { break };
        let q = [p[0] - a_from.x + a_l.x, p[1] - a_from.y + a_l.y];
        let nearest = drawn
            .iter()
            .filter(|(k, _, sys)| *k == l && sys == system)
            .map(|(_, t, _)| ((t[0] - q[0]).hypot(t[1] - q[1]), *t))
            .min_by(|x, y| x.0.total_cmp(&y.0));
        if nearest.is_some_and(|(d, _)| d <= join) || drains_near(l, q) {
            continue;
        }
        match nearest {
            Some((d, t)) if d <= offset_reach => {
                let Some((_, _, a_up)) = levels.get(l + 1) else { break };
                out.stand = l + 1;
                out.target = Some(([t[0] - a_l.x + a_up.x, t[1] - a_l.y + a_up.y], name.clone()));
                return out;
            }
            Some(_) => out.through_undrawn += 1,
            None => {}
        }
    }
    out
}

/// The rules data of [`stack_tag`] (`plumbing.json` `stack_tags`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StackTagRules {
    systems: Vec<StackTagSystem>,
    /// A line written out in words (`HOT WATER RETURN`, `COLD WATER`), its line's name; the first
    /// that reads wins (the longer before the shorter they begin).
    phrases: Vec<StackTagPhrase>,
    up_words: Vec<String>,
    down_words: Vec<String>,
    /// The words that lead the floors a riser reaches (`UP TO 5TH AND 6TH`) ...
    to_words: Vec<String>,
    /// ... and the floor it comes from (`UP FROM THE 2ND FLOOR`).
    from_words: Vec<String>,
    /// The words that join floors (`5TH AND 6TH`, `2ND, 3RD`).
    and_words: Vec<String>,
    /// The words naming a floor (`FLOOR`, `LEVEL`): `LEVEL 3`, `3RD FLOOR`.
    floor_words: Vec<String>,
    /// The words that put its end at a floor's ceiling (`UP TO 4TH FLOOR CEILING`).
    ceiling_words: Vec<String>,
    /// Words passed over among the floors (`UP TO THE 4TH FLOOR`).
    skip_words: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StackTagPhrase {
    phrase: String,
    system: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StackTagSystem {
    words: Vec<String>,
    system: String,
}

/// A stack or riser tag read ([`stack_tag`]): its line, its size (inches), and whether it goes
/// down from the storey it is lettered on (`DN`) rather than up through it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StackTag {
    pub system: String,
    pub size_in: f64,
    pub down: bool,
    /// The floors (by number) the words say it goes to (`UP TO 5TH AND 6TH`): it ends at the
    /// highest (the lowest going down). Empty: through its own storey.
    pub to_floors: Vec<u32>,
    /// The floor (by number) the words say it comes from (`UP FROM THE 2ND FLOOR`): the
    /// storey it is lettered on is where it arrives.
    pub from_floor: Option<u32>,
    /// It ends (or starts, coming from a floor) at that floor's ceiling, as the words say.
    pub at_ceiling: bool,
}

/// A pipe size at the start of a label: `4"`, `1-1/2"`, `1 1/2"`, `4 IN`, `4IN` (inches; at most
/// 12).
fn leading_size(label: &str) -> Option<(f64, &str)> {
    let t = label.trim_start();
    let (num, rest) = if let Some((n, r)) = t.split_once('"') {
        (n, r)
    } else {
        let digits_end = t.find(|c: char| !(c.is_ascii_digit() || c == '/' || c == '-' || c == ' ' || c == '.'))?;
        let (n, r) = t.split_at(digits_end);
        let r = r.strip_prefix("IN").filter(|r| r.is_empty() || r.starts_with(|c: char| !c.is_ascii_alphanumeric()))?;
        (n, r)
    };
    let num = num.trim().replace('-', " ");
    if num.is_empty() || num.len() > 12 {
        return None;
    }
    let mut total = 0.0;
    for part in num.split_whitespace().take(2) {
        total += match part.split_once('/') {
            Some((a, b)) => a.parse::<f64>().ok()? / b.parse::<f64>().ok().filter(|b| *b > 0.0)?,
            None => part.parse::<f64>().ok()?,
        };
    }
    (total > 0.0 && total <= 12.0).then_some((total, rest))
}

/// A stack or riser tag (`4" SAN UP`, `3" WASTE STACK VENT`, `2" CW UP`, `4 IN W DN`, any case):
/// a size, then a word naming its line and a word naming its direction (rules data
/// `stack_tags`). The first line word wins (`W&V` is a waste stack). `None`: not a stack tag.
pub(crate) fn stack_tag(label: &str) -> Option<StackTag> {
    let up = label.to_ascii_uppercase();
    let (size_in, rest) = leading_size(&up)?;
    let r = rules();
    let st = &r.stack_tags;
    let words: Vec<&str> = rest.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(MAX_TAG_WORDS).collect();
    // The line: a word naming it, else one written out (`3" HOT WATER UP`), whichever comes first.
    let by_word =
        words.iter().enumerate().find_map(|(i, w)| st.systems.iter().find(|s| s.words.iter().any(|x| x == w)).map(|s| (i, s.system.clone())));
    let by_phrase = st
        .phrases
        .iter()
        .filter_map(|p| {
            let ph: Vec<&str> = p.phrase.split_whitespace().collect();
            (!ph.is_empty()).then(|| words.windows(ph.len()).position(|w| w == ph.as_slice()).map(|i| (i, p.system.clone()))).flatten()
        })
        .min_by_key(|(i, _)| *i);
    let system = match (by_word, by_phrase) {
        (Some(w), Some(p)) => {
            if p.0 <= w.0 {
                p.1
            } else {
                w.1
            }
        }
        (Some(w), None) => w.1,
        (None, Some(p)) => p.1,
        (None, None) => return None,
    };
    let down = words.iter().any(|w| st.down_words.iter().any(|x| x == w));
    let upward = words.iter().any(|w| st.up_words.iter().any(|x| x == w));
    if !(down || upward) {
        return None;
    }
    let has = |list: &[String], w: &str| list.iter().any(|x| x == w);
    // The floors after `TO` (`5TH AND 6TH`, `LEVEL 3`, `THE 4TH`) and the one after `FROM`.
    let floors_after = |lead: &[String]| -> Vec<u32> {
        let mut out = Vec::new();
        let Some(i) = words.iter().position(|w| has(lead, w)) else { return out };
        let mut k = i + 1;
        while let Some(w) = words.get(k) {
            if let Some(n) = super::waterfill::floor_number(w, true) {
                out.push(n);
            } else if has(&st.floor_words, w)
                && let Some(n) = words.get(k + 1).and_then(|x| super::waterfill::floor_number(x, false))
            {
                // `LEVEL 3`, `FLOOR 4`.
                out.push(n);
                k += 1;
            } else if !(has(&st.and_words, w) || has(&st.floor_words, w) || has(&st.skip_words, w)) {
                break;
            }
            k += 1;
            if out.len() >= MAX_TAG_WORDS {
                break;
            }
        }
        out
    };
    let to_floors = floors_after(&st.to_words);
    let from_floor = floors_after(&st.from_words).first().copied();
    let at_ceiling = words.iter().any(|w| has(&st.ceiling_words, w));
    Some(StackTag { system, size_in, down: down && !upward, to_floors, from_floor, at_ceiling })
}

/// A storey's floor number by its name (`Level 3`, `3RD FLOOR`): `None` for a roof, a basement
/// or a name with no number.
pub(crate) fn storey_number(name: &str) -> Option<u32> {
    let (n, kind) = cadaddy_walk3d::levels::canonical_level(name)?;
    (kind == cadaddy_walk3d::levels::DatumKind::Floor).then_some(())?;
    n.strip_prefix("LEVEL ")?.trim().parse().ok()
}

/// Words of a stack or riser tag looked at, at most.
const MAX_TAG_WORDS: usize = 24;

/// The rules data of the fixtures' vertical legs (`plumbing.json` `fixture_legs`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LegRules {
    /// The systems whose leg is dropped from the run to the fixture's supply rough-in.
    water: Vec<String>,
    /// The systems whose leg runs from the trap arm down to the drain.
    waste: Vec<String>,
    /// The systems whose leg runs from the trap arm up to the vent run.
    vent: Vec<String>,
    rough_in: Vec<RoughIn>,
    rough_in_basis: String,
    leg_basis: String,
    riser_basis: String,
    /// A leg shorter than this (inches) is no leg: the run is at the fixture's rough-in.
    min_leg_in: f64,
    /// A run this close to the fixture (feet) is at it: its leg stands on the run.
    joint_ft: f64,
    /// How far from a fixture's point (inches) the face of the wall behind it is looked for: its
    /// water and vent legs (its waste's too, but for a floor outlet) stand in that wall.
    wall_reach_in: f64,
    /// A waste rough-in at or under this (inches over the floor) is a floor outlet: its leg drops
    /// through the floor at the fixture's outlet, not in the wall.
    floor_outlet_in: f64,
    /// How near a wall's end (inches) a leg in it may stand.
    end_clear_in: f64,
    /// Where each of these lines' legs stands along the wall from the fixture's centre (inches, +
    /// to the right as one faces the wall): hot on the left, cold on the right, the waste and
    /// vent keeping the centre.
    spread_in: BTreeMap<String, f64>,
    wall_basis: String,
    /// The longest level arm (feet) joining a fixture's leg to a run or riser of its line; a
    /// fixture farther from every one is not joined (a gap asked about, Q6883), and why.
    arm_max_ft: f64,
    arm_max_basis: String,
}

/// A fixture's usual rough-in heights by the words of its name (inches above its floor).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RoughIn {
    words: Vec<String>,
    supply_in: f64,
    waste_in: f64,
}

impl LegRules {
    /// The rough-in heights (feet over the floor: supply, trap arm) of a fixture by its words: the
    /// first row whose words it has (one with none: any).
    fn rough_for(&self, words: &str) -> Option<(f64, f64)> {
        let up = format!(" {} ", words.to_ascii_uppercase());
        self.rough_in
            .iter()
            .find(|r| r.words.is_empty() || r.words.iter().any(|w| up.contains(&w.to_ascii_uppercase())))
            .filter(|r| r.supply_in.is_finite() && r.waste_in.is_finite())
            .map(|r| (r.supply_in.max(0.0) / 12.0, r.waste_in.max(0.0) / 12.0))
    }
}

#[derive(Debug, Default, Deserialize)]
struct Slope {
    max_size_in: f64,
    in_per_ft: f64,
    source: String,
}

#[derive(Debug, Default, Deserialize)]
struct Need {
    words: Vec<String>,
    systems: Vec<String>,
}

/// The rules data of the lines a fixture's schedule row decides (`plumbing.json`
/// `schedule_services`, Q6877).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ScheduleServices {
    /// Each system and the schedule's connection columns that give it (`SAN` → `waste`, `trap`).
    columns: BTreeMap<String, Vec<String>>,
    /// The systems a fixture keeps where its row leaves the column blank, the name rule giving it
    /// them, and why (code: a fixture's waste).
    required: Vec<String>,
    required_basis: String,
    basis: String,
    /// The fixtures whose drain is the storm system's: their row's drain columns give it.
    storm: StormFixtures,
}

/// The fixtures a schedule lists whose drain is storm, not sanitary (`schedule_services.storm`):
/// by their words, the drain system their row's columns give and the one it is instead.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StormFixtures {
    words: Vec<String>,
    drain: String,
    system: String,
    basis: String,
}

/// The lines a fixture takes ([`fixture_services`]) and how they were decided.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Services {
    /// The systems (`SAN`, `V`, `CW`, `HW`) it is connected to.
    pub(crate) lines: Vec<String>,
    /// Whether its schedule row decided them (it fills a connection column), else the name rule.
    pub(crate) by_row: bool,
    /// The name rule's lines its row's blank cell (`-`) makes no connection.
    pub(crate) none: Vec<String>,
    /// The lines its row's cells give that the name rule doesn't (a floor sink's trap primer).
    pub(crate) added: Vec<String>,
    /// The name rule's lines its row leaves blank that the code keeps ([`ScheduleServices::required`]).
    pub(crate) kept: Vec<String>,
    /// Whether its drain columns gave its storm line (a roof drain's, a downspout's).
    pub(crate) storm: bool,
}

/// The lines (systems) a fixture takes (Q6877). Where its schedule row fills any connection column
/// they are the services its row fills: a column the schedule has (`columns`, from
/// `FixtureSchedule::connection_columns`) left blank (`-`, `—`, `N/A`) in its row is no connection
/// of that service, unless the code requires it (rules data: its waste), and a filled one is a
/// connection even where its name gives it none; a service the schedule has no column for is
/// the name's. A fixture with no row, or a row that fills no connection column, takes its name's
/// lines ([`fixture_lines`]: code and trade practice).
pub(crate) fn fixture_services(
    words: &str,
    row: Option<&cadaddy_mepfix::fixture_schedule::ScheduledFixture>,
    columns: &BTreeSet<String>,
) -> Services {
    let r = rules();
    let base = needs(&r, words).to_vec();
    let ss = &r.schedule_services;
    // A storm fixture's drain columns give its storm line (rules data), not the sanitary.
    let up = words.to_ascii_uppercase();
    let storm = !ss.storm.system.is_empty() && ss.storm.words.iter().any(|w| up.contains(&w.to_ascii_uppercase()));
    let map: BTreeMap<String, &Vec<String>> =
        ss.columns.iter().map(|(sys, cols)| (if storm && *sys == ss.storm.drain { ss.storm.system.clone() } else { sys.clone() }, cols)).collect();
    let fills = |sys: &str| row.is_some_and(|row| map.get(sys).is_some_and(|cols| cols.iter().any(|c| row.fills(c))));
    let has_column = |sys: &str| map.get(sys).is_some_and(|cols| cols.iter().any(|c| columns.contains(c)));
    if !map.keys().any(|sys| fills(sys)) {
        return Services { lines: base, ..Services::default() };
    }
    let mut out = Services { by_row: true, storm, ..Services::default() };
    for sys in &base {
        if !map.contains_key(sys) || fills(sys) || !has_column(sys) {
            out.lines.push(sys.clone());
        } else if ss.required.contains(sys) {
            out.kept.push(sys.clone());
            out.lines.push(sys.clone());
        } else {
            out.none.push(sys.clone());
        }
    }
    for sys in map.keys() {
        if fills(sys) && !base.contains(sys) {
            out.added.push(sys.clone());
            out.lines.push(sys.clone());
        }
    }
    out
}

/// Each plumbing fixture of the model whose schedule row (by its `type_mark`) decides its lines
/// ([`fixture_services`], Q6877) records them as `services`, with the row's blank cells and the
/// waste the code keeps noted, so [`connect`] joins it to those and asks about no other. A
/// fixture its row doesn't decide keeps none (its kind's lines). How many were stamped.
pub(crate) fn stamp_services(d: &mut Drawing, schedule: &cadaddy_mepfix::fixture_schedule::FixtureSchedule) -> usize {
    let columns = schedule.connection_columns();
    let (_, kept_basis, storm_basis) = fixture_services_basis();
    let mut writes: Vec<(Handle, Option<Prop>)> = Vec::new();
    for e in d.model.iter().take(MAX_ITEMS) {
        let ps = props::read(&e.common.xdata);
        if ps.get(key::KIND).map(Prop::text).as_deref() != Some("plumbing_fixture") {
            continue;
        }
        let tag = ps.get(key::TYPE_MARK).map(Prop::text).unwrap_or_default();
        let tag = tag.trim();
        let row = (!tag.is_empty()).then(|| schedule.rows.iter().find(|r| r.tag.trim().eq_ignore_ascii_case(tag))).flatten();
        let services = row.map(|r| fixture_services(&format!("{tag} {} {}", r.fixture, r.description), Some(r), &columns));
        let prop = services.filter(|s| s.by_row && !s.lines.is_empty()).map(|s| {
            let mut notes: Vec<String> = Vec::new();
            if !s.none.is_empty() {
                notes.push(format!("no connection (its schedule row's cell blank): {}", s.none.join(", ")));
            }
            if !s.kept.is_empty() {
                notes.push(format!("kept where its schedule row's cell is blank: {} ({kept_basis})", s.kept.join(", ")));
            }
            if s.storm {
                notes.push(format!("its drain is the storm line ({storm_basis})"));
            }
            let p = Prop::new(s.lines.join(" "), Source::from_doc(SourceKind::Schedule, "plumbing fixture schedule"));
            if notes.is_empty() { p } else { p.with_note(&notes.join("; ")) }
        });
        if prop.is_some() || ps.get("services").is_some() {
            writes.push((e.handle, prop));
        }
    }
    let mut stamped = 0usize;
    for (h, prop) in writes {
        stamped += usize::from(prop.is_some());
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            match prop {
                Some(p) => {
                    ps.set("services", p);
                }
                None => {
                    ps.remove("services");
                }
            }
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
    stamped
}

/// Why [`fixture_services`] decides a fixture's lines as it does: the rule, and the code that
/// keeps a blank cell's waste.
pub(crate) fn fixture_services_basis() -> (String, String, String) {
    let r = rules();
    (r.schedule_services.basis, r.schedule_services.required_basis, r.schedule_services.storm.basis)
}

const RULES: &str = include_str!("plumbing.json");

/// The least drain (`least_drain`, Q6872): no drainage line (`systems`) is smaller than
/// `size_in`; a line read as one smaller is `service`, by `source`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LeastDrain {
    pub size_in: f64,
    pub systems: Vec<String>,
    pub service: String,
    pub source: String,
}

/// The least drain of the rules data, read once (the pipe reader asks it of every run).
pub(crate) fn least_drain() -> &'static LeastDrain {
    static L: std::sync::OnceLock<LeastDrain> = std::sync::OnceLock::new();
    L.get_or_init(|| rules().least_drain)
}

/// The least vent (`least_vent`, Q6963): no vent (`systems`) is smaller than `size_in`, by
/// `source`; a line read as one smaller is no vent.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LeastVent {
    pub size_in: f64,
    pub systems: Vec<String>,
    pub source: String,
}

/// The least vent of the rules data, read once (the pipe readers ask it of every run).
pub(crate) fn least_vent() -> &'static LeastVent {
    static L: std::sync::OnceLock<LeastVent> = std::sync::OnceLock::new();
    L.get_or_init(|| rules().least_vent)
}

/// The drainage systems of the rules data (`SAN`, `ST`): a vent's stack vent is a riser of one.
pub(crate) fn drainage_systems() -> Vec<String> {
    rules().drainage_systems
}

fn rules() -> Rules {
    serde_json::from_str(RULES).unwrap_or_default()
}

/// Most runs and elements looked at.
const MAX_ITEMS: usize = 500_000;

/// What the lowest floor's drainage stack says of its length below the slab: the underground
/// plan's stack base carries it to the building drain.
pub(crate) const STACK_GOES_BELOW: &str = "on below the slab to the building drain: the underground plan's stack base";

/// The drainage fall IPC 704.1 sets for a pipe of `size_in`, and its source.
fn slope_for(r: &Rules, size_in: f64) -> Option<(f64, &str)> {
    r.drainage_slope.iter().find(|s| size_in <= s.max_size_in + 1e-9).map(|s| (s.in_per_ft, s.source.as_str()))
}

/// The gravity rules data, read once (the note reader asks it of every line of a sheet).
fn gravity() -> &'static GravityRules {
    static G: std::sync::OnceLock<GravityRules> = std::sync::OnceLock::new();
    G.get_or_init(|| rules().gravity)
}

/// How a gravity run's height source goes on to say the fall it is built with (`; falls 0.25
/// in/ft …`, as the site services' gravity lines say theirs).
pub(crate) const FALLS_MARK: &str = "; falls ";

/// A slope note read off the documents: the fall it asks (inches per foot), the services it is
/// about (walk3d pipe service keys), the pipe sizes (inches) it is limited to, the note and its
/// sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SlopeNote {
    pub services: Vec<String>,
    pub min_size_in: Option<f64>,
    pub max_size_in: Option<f64>,
    pub in_per_ft: f64,
    pub text: String,
    pub sheet: String,
}

/// Most slope notes kept, and the longest note read (characters).
const MAX_SLOPE_NOTES: usize = 200;
const MAX_NOTE_CHARS: usize = 2_000;

/// Whether `phrase` (upper case, its words split at anything not a letter or digit) stands in
/// `words` as whole words one after the other.
fn has_phrase(words: &[&str], phrase: &str) -> bool {
    let p: Vec<&str> = phrase.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    !p.is_empty() && words.windows(p.len()).any(|w| w == p.as_slice())
}

/// Upper-case words of a text (split at anything not a letter or digit).
fn upper_words(up: &str) -> Vec<&str> {
    up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect()
}

/// Whether a line of a sheet may belong to a slope note: a slope word, or a fall per foot
/// (`keynotes::notes_matching` joins the note's lines round it).
pub(crate) fn slope_line(t: &str) -> bool {
    let n = &gravity().notes;
    let up = t.to_ascii_uppercase();
    let words = upper_words(&up);
    n.hit_words.iter().any(|h| words.contains(&h.as_str()))
        || n.per_foot.iter().any(|p| up.contains(p.as_str()))
        || (up.chars().any(|c| c.is_ascii_digit()) && n.percent.iter().any(|p| up.contains(p.as_str())))
}

/// The number a text ends with (`1/8`, `1 1/2`, `.125`, `2`), and where it starts.
fn trailing_number(s: &str) -> Option<(f64, usize)> {
    let t = s.trim_end();
    let start = t.rfind(|c: char| !(c.is_ascii_digit() || c == '/' || c == '.')).map_or(0, |i| i + 1);
    let last = t.get(start..)?;
    let num = |w: &str| -> Option<f64> {
        match w.split_once('/') {
            Some((a, b)) => Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok().filter(|b| *b > 0.0)?),
            None => w.parse::<f64>().ok(),
        }
    };
    let v = num(last).filter(|v| v.is_finite() && *v > 0.0)?;
    // A whole number before a fraction: `1 1/2`.
    if last.contains('/') {
        let before = t.get(..start)?.trim_end();
        let ws = before.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + 1);
        if ws < before.len()
            && t.get(ws..start).is_some_and(|g| g.ends_with(' ') || g.ends_with('-'))
            && let Some(whole) = before.get(ws..).and_then(|w| w.parse::<f64>().ok())
        {
            return Some((whole + v, ws));
        }
    }
    Some((v, start))
}

/// The text before a fall's or a size's unit with the unit words and marks it may carry taken
/// off (`1/8" `, `1/8 IN`, `1/4 INCH MIN`): the number is what is left at its end.
fn before_unit(s: &str) -> &str {
    let mut t = s.trim_end();
    for _ in 0..4 {
        let next = t.trim_end_matches(['"', '\u{201d}', '.', ' ', '-']);
        let next = ["INCHES", "INCH", "IN", "MINIMUM", "MIN", "DIA", "Ø"].iter().find_map(|u| next.strip_suffix(u)).unwrap_or(next);
        if next.len() == t.len() {
            break;
        }
        t = next;
    }
    t
}

/// The slope notes in a note's text (any case, its lines joined): each fall per foot (`1/4" PER
/// FOOT`, `1/8 IN/FT`, `1%`) with the pipe sizes it is limited to (`3" AND SMALLER`, `4" AND
/// LARGER`, in the stretch of the note that is the fall's) and the services the stretch names
/// (else the note's, else the rules data's unnamed services). A note about a roof, a floor, a
/// duct or the site is none (rules data `gravity.notes`).
pub(crate) fn slope_notes(text: &str) -> Vec<SlopeNote> {
    let n = &gravity().notes;
    let up: String = text.chars().take(MAX_NOTE_CHARS).collect::<String>().to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let all_words = upper_words(&up);
    let services_in = |words: &[&str]| -> Vec<String> {
        n.service_words.iter().filter(|s| s.words.iter().any(|w| has_phrase(words, w))).map(|s| s.service.clone()).collect()
    };
    let note_services = services_in(&all_words);
    // About a roof, a duct, the site: none. About a floor sloped to its drain: none unless it
    // names a pipe's service.
    if n.not_words.iter().any(|w| has_phrase(&all_words, w))
        || (note_services.is_empty() && n.unnamed_not_words.iter().any(|w| has_phrase(&all_words, w)))
    {
        return Vec::new();
    }
    // Each fall: (where its number starts, where its unit ends, in/ft).
    let mut falls: Vec<(usize, usize, f64)> = Vec::new();
    for unit in &n.per_foot {
        let mut from = 0;
        while let Some(k) = up.get(from..).and_then(|s| s.find(unit.as_str())).map(|k| k + from) {
            from = k + unit.len().max(1);
            let Some(head) = up.get(..k) else { break };
            let head = before_unit(head);
            if let Some((v, at)) = trailing_number(head)
                && v > 0.0
                && v <= n.max_in_per_ft
                && !falls.iter().any(|(a, ..)| *a == at)
            {
                falls.push((at, from, v));
            }
        }
    }
    for unit in &n.percent {
        let mut from = 0;
        while let Some(k) = up.get(from..).and_then(|s| s.find(unit.as_str())).map(|k| k + from) {
            from = k + unit.len().max(1);
            let Some(head) = up.get(..k) else { break };
            if let Some((v, at)) = trailing_number(head.trim_end())
                && v > 0.0
                && v * 0.12 <= n.max_in_per_ft
                && !falls.iter().any(|(a, ..)| *a == at)
            {
                falls.push((at, from, v * 0.12));
            }
        }
    }
    falls.sort_by_key(|f| f.0);
    // The size limits: (where, larger (true) or smaller, size in inches).
    let mut limits: Vec<(usize, bool, f64)> = Vec::new();
    for (words, larger) in [(&n.larger_words, true), (&n.smaller_words, false)] {
        for w in words {
            let mut from = 0;
            while let Some(k) = up.get(from..).and_then(|s| s.find(w.as_str())).map(|k| k + from) {
                from = k + w.len().max(1);
                let Some(head) = up.get(..k) else { break };
                if let Some((v, _)) = trailing_number(before_unit(head)).filter(|(v, _)| *v <= 48.0) {
                    limits.push((k, larger, v));
                }
            }
        }
    }
    let mut out = Vec::new();
    for (i, &(at, _, v)) in falls.iter().enumerate() {
        // The fall's stretch of the note: from the last fall's end to the next one's start.
        let lo = if i == 0 { 0 } else { falls.get(i - 1).map_or(0, |f| f.1) };
        let hi = falls.get(i + 1).map_or(up.len(), |f| f.0);
        let stretch = up.get(lo..hi).unwrap_or("");
        let limit = limits.iter().filter(|(k, ..)| *k >= lo && *k < hi).min_by_key(|(k, ..)| k.abs_diff(at));
        let mut services = services_in(&upper_words(stretch));
        if services.is_empty() {
            services = note_services.clone();
        }
        if services.is_empty() {
            services = n.unnamed_services.clone();
        }
        out.push(SlopeNote {
            services,
            min_size_in: limit.filter(|l| l.1).map(|l| l.2),
            max_size_in: limit.filter(|l| !l.1).map(|l| l.2),
            in_per_ft: v,
            text: up.clone(),
            sheet: String::new(),
        });
    }
    out
}

/// The fall a gravity pipe is built with ([`DrainSlopes::fall`]): inches per foot, its basis, and
/// the documents' value where they ask less than the code (built at the code's, theirs kept as
/// the design value: the note's fall and its text).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fall {
    pub in_per_ft: f64,
    pub basis: String,
    pub design: Option<(f64, String)>,
}

/// The falls the documents ask of the gravity pipes ([`slope_notes`] off their sheets), over the
/// code's least falls (rules data): the documents first where they ask at least the code's.
#[derive(Clone, Debug, Default)]
pub(crate) struct DrainSlopes {
    pub notes: Vec<SlopeNote>,
}

impl DrainSlopes {
    /// The slope notes of the documents' texts (each note's text and its sheet), the same note
    /// once.
    pub(crate) fn of_notes<'a>(notes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut out: Vec<SlopeNote> = Vec::new();
        for (sheet, text) in notes {
            for mut n in slope_notes(text) {
                if out.len() >= MAX_SLOPE_NOTES {
                    break;
                }
                if !out.iter().any(|o| o.text == n.text && o.in_per_ft == n.in_per_ft && o.services == n.services) {
                    n.sheet = sheet.to_string();
                    out.push(n);
                }
            }
        }
        DrainSlopes { notes: out }
    }

    /// The fall a gravity pipe of `service` (a walk3d pipe service key) and `size_in` is built
    /// with: the documents' note for its service and size (one limited to sizes before one that
    /// isn't, the steeper of two) where it asks at least the code's least fall, else the code's
    /// (`plumbing.json`: the service's own, else the drainage table by size). `None`: not a
    /// gravity pipe.
    pub(crate) fn fall(&self, service: &str, size_in: f64) -> Option<Fall> {
        let r = rules();
        let g = gravity();
        if !g.services.iter().any(|s| s == service) {
            return None;
        }
        let (code, code_src) = match g.service_slopes.iter().find(|s| s.service == service) {
            Some(s) => (s.in_per_ft, s.source.clone()),
            None => slope_for(&r, size_in).map(|(v, s)| (v, s.to_string()))?,
        };
        let fits = |n: &&SlopeNote| {
            n.services.iter().any(|s| s == service)
                && n.min_size_in.is_none_or(|m| size_in >= m - 1e-9)
                && n.max_size_in.is_none_or(|m| size_in <= m + 1e-9)
        };
        let sized = |n: &SlopeNote| n.min_size_in.is_some() || n.max_size_in.is_some();
        let note = self.notes.iter().filter(fits).max_by(|a, b| sized(a).cmp(&sized(b)).then(a.in_per_ft.total_cmp(&b.in_per_ft)));
        let said = |n: &SlopeNote| {
            let sheet = if n.sheet.is_empty() { String::new() } else { format!("{} ", n.sheet) };
            format!("{sheet}note \"{}\"", n.text.chars().take(160).collect::<String>())
        };
        Some(match note {
            Some(n) if n.in_per_ft + 1e-9 >= code => Fall { in_per_ft: n.in_per_ft, basis: said(n), design: None },
            Some(n) => Fall {
                in_per_ft: code,
                basis: format!("{code_src}; {} asks {} in/ft: {}", said(n), n.in_per_ft, g.notes.basis),
                design: Some((n.in_per_ft, said(n))),
            },
            None => Fall { in_per_ft: code, basis: code_src, design: None },
        })
    }
}

/// Each pipe system of the spec that drains by gravity, by name: its service (a walk3d pipe
/// service key of the rules data's gravity services, by its name and layer; one of the rules
/// data's drainage systems that says nothing it carries: `sanitary`).
fn gravity_services(r: &Rules, sp: &BuildingSpec) -> HashMap<String, String> {
    let g = gravity();
    let mut out: HashMap<String, String> = HashMap::new();
    let mut names: Vec<(&str, &str)> =
        sp.mep.systems.iter().filter(|s| s.kind == cadaddy_walk3d::MepKind::Pipe).map(|s| (s.name.as_str(), s.layer.as_str())).collect();
    // A drainage system the spec lists no system for still drains.
    for d in &r.drainage_systems {
        if !sp.mep.systems.iter().any(|s| s.name == *d) {
            names.push((d.as_str(), ""));
        }
    }
    for (name, layer) in names {
        let svc = cadaddy_walk3d::pipeservice::pipe_service(name, layer);
        if g.services.iter().any(|s| s == svc) {
            out.insert(name.to_string(), svc.to_string());
        } else if r.drainage_systems.iter().any(|d| d == name) && svc.is_empty() {
            out.insert(name.to_string(), "sanitary".to_string());
        }
    }
    out
}

/// Whether a run's heights already fall along it piece by piece (the slab level's drains the
/// underground plan sloped between the plans' inverts: each piece at its depth), not by its
/// slope from its upstream end.
pub(crate) fn bottoms_carry_fall(run: &cadaddy_walk3d::MepRun) -> bool {
    run.height_source.starts_with(super::ugplan::SLAB_DRAIN_PREFIX) && run.height_source.contains(super::ugplan::SLOPED_MARK)
}

/// How far (feet) a run's `k`th segment, `len` drawing units long, falls along it: its slope over
/// its length (none where its heights carry the fall, [`bottoms_carry_fall`]).
pub(crate) fn segment_fall_ft(run: &cadaddy_walk3d::MepRun, len: f64, upf: f64) -> f64 {
    if bottoms_carry_fall(run) || !(run.slope_in_per_ft.is_finite() && len.is_finite() && upf > 0.0) {
        return 0.0;
    }
    run.slope_in_per_ft.max(0.0) / 12.0 * len / upf
}

/// A gravity run's fall set to `f` (the documents' or the code's, [`DrainSlopes::fall`]): a run no
/// plan draws takes it; a drawn one keeps a steeper fall of its own, and one flatter than `f` is
/// corrected with its own beside it. A note asking less than the code is kept as the design
/// value. Whether the fall changed.
fn set_fall(run: &mut cadaddy_walk3d::MepRun, f: &Fall) -> bool {
    let s = run.slope_in_per_ft;
    let drawn = super::waterfill::provenance(run) == super::waterfill::DRAWN;
    if s.is_finite() && s > 0.0 && drawn && s + 1e-9 >= f.in_per_ft {
        return false;
    }
    if drawn && s.is_finite() && s > 0.0 {
        correct_slope(run, &format!("{s} in/ft"), f.in_per_ft, "drawn flatter than its least fall", &f.basis);
    } else if let Some((v, said)) = &f.design {
        correct_slope(run, &format!("{v} in/ft ({said})"), f.in_per_ft, "the documents ask less than the code's least fall", &f.basis);
    }
    let changed = (run.slope_in_per_ft - f.in_per_ft).abs() > 1e-9;
    run.slope_in_per_ft = f.in_per_ft;
    changed
}

/// A run's slope correction (the design value beside the value built, the reason and the rule),
/// the one it had replaced.
fn correct_slope(run: &mut cadaddy_walk3d::MepRun, design: &str, corrected: f64, reason: &str, rule: &str) {
    let c = cadaddy_walk3d::RunCorrection {
        key: "slope".into(),
        design: design.to_string(),
        corrected: format!("{corrected} in/ft"),
        reason: reason.to_string(),
        rule: rule.to_string(),
    };
    match run.corrections.iter_mut().find(|x| x.key == "slope") {
        Some(x) => *x = c,
        None => run.corrections.push(c),
    }
}

/// The name of the building's lowest storey (the slab on grade), as [`drainage`] takes it.
pub(crate) fn lowest_storey(sp: &BuildingSpec) -> Option<String> {
    storeys(sp).first().map(|l| l.name.clone())
}

/// The building's levels lowest first (not the roof, not a level drawn in another file).
fn storeys(sp: &BuildingSpec) -> Vec<&Level> {
    let mut v: Vec<&Level> =
        sp.levels.iter().filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite() && !super::wallgen::roof_level(&sp.levels, &l.name)).collect();
    v.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    v
}

/// How far above its level's finished floor a drain's bottom may be and still be "on the floor"
/// (feet; a pipe laid at the floor reads 0).
const FLOOR_EPS_FT: f64 = 1e-3;

/// The spec's drainage runs as they are installed: each horizontal gravity run (sanitary, storm,
/// condensate: by what it carries, rules data `gravity.services`) falls at the slope the documents
/// ask, else the code's least fall for its service and size ([`DrainSlopes::fall`]; a drawn run's
/// flatter fall corrected, its own kept beside it), and the drainage systems' runs on the lowest
/// storey with no height of their own run under its slab (at the invert the rules data gives). A drain no plan draws (derived or
/// inferred) is never above the finished floor it serves: laid at or over it, it runs under the
/// slab on the lowest storey, and above grade inside the floor/ceiling assembly under the floor
/// (its top under the deck: rules data `in_floor_top_in`; not below the ceiling of the storey
/// under it, from the levels), its height source saying so after its provenance; a vent no plan
/// draws laid under its storey's ceiling runs over it (rules data `vent_above_ceiling_in`), above
/// the flood rims of the fixtures it serves. What changed.
pub(crate) fn drainage(sp: &mut BuildingSpec, slopes: &DrainSlopes) -> Value {
    let r = rules();
    let services = gravity_services(&r, sp);
    let lowest = storeys(sp).first().map(|l| l.name.clone());
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let invert_ft = r.below_slab_invert_in / 12.0;
    // Each storey above the lowest: the depth of the floor/ceiling assembly under its floor (its
    // floor down to the ceiling of the storey below), where the levels give it.
    let floor_space: HashMap<String, Option<f64>> = {
        let st = storeys(sp);
        st.iter()
            .zip(st.iter().skip(1))
            .map(|(below, l)| {
                let d = l.elevation_ft - (below.elevation_ft + below.ceiling_ft);
                (l.name.trim().to_ascii_uppercase(), (d.is_finite() && d > 0.0).then_some(d))
            })
            .collect()
    };
    // Each storey's ceiling and floor-to-floor height (feet over its floor).
    let storey_space: HashMap<String, (f64, f64)> = storeys(sp)
        .iter()
        .filter(|l| l.ceiling_ft.is_finite() && l.height_ft.is_finite() && l.ceiling_ft > 0.0 && l.height_ft > l.ceiling_ft)
        .map(|l| (l.name.trim().to_ascii_uppercase(), (l.ceiling_ft, l.height_ft)))
        .collect();
    let (mut sloped, mut below, mut below_ft, mut in_floor, mut in_floor_ft) = (0usize, 0usize, 0.0, 0usize, 0.0);
    let (mut vents_up, mut vents_up_ft) = (0usize, 0.0);
    let mut by_slope: BTreeMap<String, usize> = BTreeMap::new();
    for run in sp.mep.runs.iter_mut().take(MAX_ITEMS) {
        // A fixture's arm at its rough-in ([`fixture_legs`]) is where the field sets it.
        if run.height_source.starts_with(ARM_SOURCE) {
            continue;
        }
        // A vent no plan draws laid under its storey's ceiling (on the floor, through the room):
        // over the ceiling, above the fixtures' flood rims, as the field runs it.
        // (Not a vent stack's base arm: it runs into the drain under the lowest branch.)
        if run.top_ft.is_none()
            && r.vent_systems.contains(&run.system)
            && run.points.len() >= 2
            && !run.height_source.starts_with(VENT_BASE_ARM)
            && super::waterfill::provenance(run) != super::waterfill::DRAWN
            && let Some((ceiling, height)) = storey_space.get(&run.level.trim().to_ascii_uppercase())
            && run.bottoms_ft.iter().any(|b| *b < *ceiling)
        {
            let size_ft = run.size_in[0].max(0.0) / 12.0;
            let bottom = (ceiling + r.vent_above_ceiling_in.max(0.0) / 12.0).min(height - size_ft).max(*ceiling);
            run.bottoms_ft.fill(bottom);
            if run.bottoms_ft.is_empty() {
                run.bottoms_ft.push(bottom);
            }
            run.height_source = format!("{} (over the ceiling: {})", super::waterfill::provenance(run), r.vent_why);
            vents_up += 1;
            vents_up_ft += run.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf;
            continue;
        }
        if run.top_ft.is_some() {
            continue;
        }
        let Some(service) = services.get(&run.system) else { continue };
        if let Some(f) = slopes.fall(service, run.size_in[0])
            && set_fall(run, &f)
        {
            sloped += 1;
            *by_slope.entry(f.basis.chars().take(120).collect()).or_default() += 1;
        }
        if !r.drainage_systems.contains(&run.system) {
            continue;
        }
        let default = matches!(run.height_source.trim(), "" | "default");
        let made = super::waterfill::provenance(run);
        // A drain no plan draws (derived, inferred) laid at or above the floor it serves: a
        // gravity drain is built below that floor.
        let on_floor = made != super::waterfill::DRAWN && run.points.len() >= 2 && run.bottoms_ft.iter().any(|b| *b > -FLOOR_EPS_FT);
        let len_ft = run.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf;
        if (default || on_floor) && lowest.as_deref().is_some_and(|l| l.trim().eq_ignore_ascii_case(run.level.trim())) && invert_ft > 0.0 {
            for b in &mut run.bottoms_ft {
                *b = -invert_ft;
            }
            if run.bottoms_ft.is_empty() {
                run.bottoms_ft.push(-invert_ft);
            }
            run.height_source =
                if default { format!("below slab: {}", r.below_slab_why) } else { format!("{made} (below slab: {})", r.below_slab_why) };
            below += 1;
            below_ft += len_ft;
        } else if on_floor && let Some(space) = floor_space.get(&run.level.trim().to_ascii_uppercase()) {
            // Above grade: inside the floor/ceiling assembly under the floor, its top under the
            // deck, never below the ceiling of the storey under it.
            let size_ft = run.size_in[0].max(0.0) / 12.0;
            let mut bottom = -(r.in_floor_top_in.max(0.0) / 12.0 + size_ft);
            if let Some(depth) = space {
                bottom = bottom.max(-depth);
            }
            run.bottoms_ft.fill(bottom);
            if run.bottoms_ft.is_empty() {
                run.bottoms_ft.push(bottom);
            }
            run.height_source = format!("{made} (in the floor/ceiling assembly under the floor: {})", r.in_floor_why);
            in_floor += 1;
            in_floor_ft += len_ft;
        }
    }
    json!({
        "sloped": sloped, "slopes": by_slope, "below_slab": below, "below_slab_ft": (below_ft * 10.0).round() / 10.0,
        "in_floor": in_floor, "in_floor_ft": (in_floor_ft * 10.0).round() / 10.0,
        "vents_over_ceiling": vents_up, "vents_over_ceiling_ft": (vents_up_ft * 10.0).round() / 10.0,
    })
}

/// Where a level's plan sits: the point its plan's base is (the model stacks the levels by it),
/// else its region's corner.
fn anchor(l: &Level) -> Option<Vec2> {
    l.base.map(|[x, y]| Vec2::new(x, y)).or_else(|| l.region.map(|[x0, y0, x1, y1]| Vec2::new(x0.min(x1), y0.min(y1))))
}

/// The stacks as the building has them: a riser of one system at the same place (within the rules
/// data's `stack_join_ft`, on each storey's plan) on storeys one above the other is one riser from
/// the lowest of them to the top of the highest; the lowest storey's waste stack stands on its
/// floor, and the underground plan carries it on to the drain it empties into
/// ([`STACK_GOES_BELOW`]). How many stacks, and how many risers they replaced.
pub(crate) fn continuous_risers(sp: &mut BuildingSpec) -> Value {
    let r = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let levels: Vec<(String, f64, f64, Vec2)> =
        storeys(sp).into_iter().filter_map(|l| Some((l.name.clone(), l.elevation_ft, l.height_ft, anchor(l)?))).collect();
    let idx = |name: &str| levels.iter().position(|(n, ..)| n == name);
    // Only piping's stacks (a conduit's riser is the electrical's).
    let pipes: Vec<String> = sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Pipe).map(|y| y.name.clone()).collect();
    // Each riser: (run index, storey index, place on its storey's plan).
    let risers: Vec<(usize, usize, Vec2)> = sp
        .mep
        .runs
        .iter()
        .enumerate()
        .take(MAX_ITEMS)
        .filter(|(_, run)| run.top_ft.is_some() && run.points.len() == 1 && pipes.contains(&run.system))
        .filter_map(|(i, run)| {
            let li = idx(&run.level)?;
            let p = run.points.first()?;
            let (.., a) = levels.get(li)?;
            Some((i, li, Vec2::new(p[0], p[1]) - *a))
        })
        .collect();
    let reach = r.stack_join_ft * upf;
    // The riser above each one: same system, the storey above, the nearest within reach.
    let mut above: HashMap<usize, usize> = HashMap::new();
    let mut has_below: HashMap<usize, bool> = HashMap::new();
    for (i, li, p) in &risers {
        let Some(sys) = sp.mep.runs.get(*i).map(|x| x.system.as_str()) else { continue };
        let up = risers
            .iter()
            .filter(|(j, lj, _)| *lj == li + 1 && sp.mep.runs.get(*j).is_some_and(|x| x.system == sys) && !has_below.get(j).copied().unwrap_or(false))
            .map(|(j, _, q)| (*j, q.dist(*p)))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((j, _)) = up {
            above.insert(*i, j);
            has_below.insert(j, true);
        }
    }
    let drains: Vec<&str> = r.drainage_systems.iter().map(String::as_str).collect();
    let invert_ft = r.below_slab_invert_in / 12.0;
    let mut gone = vec![false; sp.mep.runs.len()];
    let (mut stacks, mut joined) = (0usize, 0usize);
    let mut storeys_by: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, li, _) in &risers {
        if has_below.get(i).copied().unwrap_or(false) {
            continue;
        }
        // Up the stack.
        let mut top = (*i, *li);
        let mut n = 1usize;
        while let Some(&j) = above.get(&top.0) {
            let Some(lj) = risers.iter().find(|(k, ..)| *k == j).map(|(_, l, _)| *l) else { break };
            if let Some(g) = gone.get_mut(j) {
                *g = true;
            }
            top = (j, lj);
            n += 1;
            if n > levels.len() {
                break;
            }
        }
        stacks += 1;
        *storeys_by.entry(n).or_default() += 1;
        let (Some((_, e0, ..)), Some((top_name, e1, ..))) = (levels.get(*li), levels.get(top.1)) else { continue };
        let top_rel = sp.mep.runs.get(top.0).and_then(|x| x.top_ft).unwrap_or(0.0);
        let (e0, e1, top_name) = (*e0, *e1, top_name.clone());
        let Some(run) = sp.mep.runs.get_mut(*i) else { continue };
        if n > 1 {
            joined += n - 1;
            run.top_ft = Some(e1 - e0 + top_rel);
            run.height_source = format!("stack from {} through {top_name}", run.level);
        }
        // The lowest floor's drainage stack goes on below its slab into the building drain. That
        // length is the underground work's (`ugplan::stack_bases`: from the drain's invert the
        // plans give there, else the rule's, up to the floor), so the stack stands on the floor
        // and says where it goes on: carried down here too, the underground plan would see a
        // stack already below the floor, and connect none (or the length would count twice).
        if *li == 0 && drains.contains(&run.system.as_str()) && invert_ft > 0.0 {
            if let Some(b) = run.bottoms_ft.first_mut()
                && *b > 0.0
            {
                *b = 0.0;
            }
            if !run.height_source.contains(STACK_GOES_BELOW) {
                run.height_source = format!("{} ({STACK_GOES_BELOW})", run.height_source);
            }
        }
    }
    let mut k = 0;
    sp.mep.runs.retain(|_| {
        let keep = !gone.get(k).copied().unwrap_or(false);
        k += 1;
        keep
    });
    json!({"stacks": stacks, "risers_joined": joined, "stacks_by_storeys": storeys_by})
}

/// A plumbing fixture as [`fixture_legs`] connects it: its storey, its plan point (sheet units),
/// its mark, the words of its schedule row, the lines it takes, and the connection sizes its
/// documents give by system (with their source).
#[derive(Clone, Debug, Default)]
pub(crate) struct LegFixture {
    pub level: String,
    pub at: [f64; 2],
    pub what: String,
    pub words: String,
    pub lines: Vec<String>,
    pub sizes: BTreeMap<String, (f64, String)>,
}

/// How the height source of a fixture's vertical leg [`fixture_legs`] lays in begins: a leg is
/// not a stack (the underground plan carries no stack base down from one).
pub(crate) const LEG_SOURCE: &str = "inferred (fixture leg:";

/// How the height source of a level arm [`fixture_legs`] lays in begins.
const ARM_SOURCE: &str = "inferred (fixture arm";

/// Most fixtures [`fixture_legs`] connects (hostile models).
const MAX_LEG_FIXTURES: usize = 100_000;
/// Most fixture lines listed by name as unserved.
const MAX_UNSERVED_LISTED: usize = 40;

/// The building's storeys lowest first: name, elevation (feet), and where its plan sits.
pub(crate) fn storey_anchors(sp: &BuildingSpec) -> Vec<(String, f64, Vec2)> {
    storeys(sp).into_iter().filter_map(|l| Some((l.name.clone(), l.elevation_ft, anchor(l)?))).collect()
}

/// How far under a storey's floor (feet: its floor/ceiling assembly) a riser from below may end
/// and still serve the storey (a stack carried up to the storey's drains in its floor).
const UNDER_FLOOR_FT: f64 = 3.0;

/// The risers on `storey`: its own, and those from another storey reaching it (up into its floor
/// assembly, [`UNDER_FLOOR_FT`]: a stack is one riser from the lowest storey it serves, [`continuous_risers`]),
/// each at its place on the storey's plan (its `storey_points` there, else carried by the levels'
/// anchors) with its height span over the storey's floor: (run, point, low, high).
fn storey_risers(
    sp: &BuildingSpec,
    levels: &[(String, f64, Vec2)],
    storey: &str,
    same_floor: &dyn Fn(&str, &str) -> bool,
) -> Vec<(usize, [f64; 2], f64, f64)> {
    let here = levels.iter().find(|(n, ..)| same_floor(n, storey));
    sp.mep
        .runs
        .iter()
        .enumerate()
        .take(MAX_ITEMS)
        .filter_map(|(i, run)| {
            let top = run.top_ft.filter(|t| t.is_finite())?;
            let [p] = run.points.as_slice() else { return None };
            let lo = run.bottoms_ft.first().copied().filter(|b| b.is_finite()).unwrap_or(0.0);
            let (lo, hi) = (lo.min(top), lo.max(top));
            if same_floor(&run.level, storey) {
                return Some((i, *p, lo, hi));
            }
            let (name, e, a) = here?;
            let (_, e0, a0) = levels.iter().find(|(n, ..)| *n == run.level)?;
            let (lo, hi) = (e0 + lo - e, e0 + hi - e);
            if hi < -UNDER_FLOOR_FT || lo > 0.0 {
                return None;
            }
            let at = run.storey_points.get(name).copied().unwrap_or_else(|| {
                let q = Vec2::new(p[0], p[1]) - *a0 + *a;
                [q.x, q.y]
            });
            Some((i, at, lo, hi))
        })
        .collect()
}

/// A run laid in by [`fixture_legs`] on storey `level`: `template`'s system and sheet, the rest its own.
fn leg_run(
    template: &cadaddy_walk3d::MepRun,
    level: &str,
    points: Vec<[f64; 2]>,
    size_in: f64,
    bottom_ft: f64,
    top_ft: Option<f64>,
) -> cadaddy_walk3d::MepRun {
    let mut r = template.clone();
    r.level = level.to_string();
    r.points = points;
    r.size_in = [size_in, 0.0];
    r.bottoms_ft = vec![bottom_ft];
    r.top_ft = top_ft;
    r.objects.clear();
    r.id.clear();
    r.encased = false;
    r.reviewed = false;
    r.edited_by.clear();
    r.slope_in_per_ft = 0.0;
    r.corrections.clear();
    r.storey_points.clear();
    r
}

/// A wall of a storey's plan as [`fixture_legs`] stands legs in it: its centreline's ends (sheet
/// units) and its thickness.
#[derive(Clone, Debug)]
pub(crate) struct PlanWall {
    pub level: String,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub thick: f64,
}

/// The wall behind a fixture ([`wall_behind`]): its centreline from `a` along `u`, the foot of the
/// fixture's point on it at `t`, which way along it is to the right as one faces it from the
/// fixture (`right`: ±1 along `u`), and the span of `t` a leg may stand on.
struct Behind {
    a: [f64; 2],
    u: [f64; 2],
    t: f64,
    right: f64,
    span: [f64; 2],
}

impl Behind {
    /// The point in the wall's middle `off` (sheet units, + to the right) along it from the foot.
    fn at(&self, off: f64) -> [f64; 2] {
        let t = (self.t + self.right * off).clamp(self.span[0], self.span[1]);
        [self.a[0] + self.u[0] * t, self.a[1] + self.u[1] * t]
    }
}

/// The wall behind a fixture at `at`: of the storey's walls whose centreline `at` faces (its foot
/// on the wall), the one whose face is nearest, within `reach` (within an inch of another: the
/// longer, a wet wall running on). A leg in it stands no nearer than `end_clear` to its ends.
fn wall_behind(walls: &[&PlanWall], at: [f64; 2], reach: f64, inch: f64, end_clear: f64) -> Option<Behind> {
    let mut best: Option<(f64, f64, Behind)> = None;
    for w in walls {
        let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
        let len = dx.hypot(dy);
        if !(len.is_finite() && len > 1e-9 && w.thick.is_finite()) {
            continue;
        }
        let u = [dx / len, dy / len];
        let t = (at[0] - w.a[0]) * u[0] + (at[1] - w.a[1]) * u[1];
        if !(0.0..=len).contains(&t) {
            continue;
        }
        let foot = [w.a[0] + u[0] * t, w.a[1] + u[1] * t];
        let (nx, ny) = (foot[0] - at[0], foot[1] - at[1]);
        let d = nx.hypot(ny);
        let face = (d - w.thick.max(0.0) / 2.0).max(0.0);
        if face > reach {
            continue;
        }
        // Facing the wall from the fixture (a point on its middle line faces it either way).
        let n = if d > 1e-9 { [nx / d, ny / d] } else { [-u[1], u[0]] };
        let right = if n[1] * u[0] - n[0] * u[1] >= 0.0 { 1.0 } else { -1.0 };
        let span = if len > 2.0 * end_clear { [end_clear, len - end_clear] } else { [len / 2.0, len / 2.0] };
        let better = best.as_ref().is_none_or(|(f, l, _)| face < f - inch || (face <= f + inch && len > *l));
        if better {
            best = Some((face, len, Behind { a: w.a, u, t, right, span }));
        }
    }
    best.map(|(_, _, b)| b)
}

/// The point of `run` (a level run) nearest `p`: how far, where, and its centre's height there
/// (feet over its floor: its bottom fallen along the segment, plus half its size).
fn nearest_on_run(run: &cadaddy_walk3d::MepRun, p: [f64; 2], upf: f64) -> Option<(f64, [f64; 2], f64)> {
    let mut best: Option<(f64, [f64; 2], f64)> = None;
    for (k, w) in run.points.windows(2).enumerate() {
        let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
        let (d, q, u) = super::waterfill::to_segment(p, *a, *b);
        if best.is_some_and(|x| d >= x.0) {
            continue;
        }
        let bottom = run.bottoms_ft.get(k).or(run.bottoms_ft.last()).copied().unwrap_or(0.0);
        let seg = (b[0] - a[0]).hypot(b[1] - a[1]) / upf;
        let fall = segment_fall_ft(run, seg * upf * u, upf);
        let z = bottom - fall + run.size_in[0].max(0.0) / 24.0;
        if z.is_finite() {
            best = Some((d, q, z));
        }
    }
    best
}

/// The lines [`fixture_legs`] lists as too far from a run of theirs to join, at most.
pub(crate) const MAX_FAR_LISTED: usize = 2_000;

/// Every plumbing fixture connection's vertical leg to the run that serves it (the plans draw the
/// mains and branches in plan; the field drops each line to the fixture): for each line a fixture
/// takes (rules data `needs`), the nearest run of its system on the fixture's storey within the
/// connect reach. A water leg drops from the run's height to the fixture's supply rough-in, a
/// waste leg from the trap arm down to the drain, a vent leg from the trap arm up to the vent run.
///
/// Where the trade runs it (Q6793): a water, vent or trap-arm waste leg stands in the wall behind
/// the fixture (`walls`, the storey's plan walls: the nearest face within `wall_reach_in`), in its
/// middle at the fixture's point projected onto it (hot and cold either side, `spread_in`),
/// joined to the fixture by a level stub-out at its rough-in (a waste's trap arm falling to the
/// wall); only a floor outlet's waste (`floor_outlet_in`: a water closet's, a tub's
/// drain) drops at the fixture's point. A fixture with no wall in reach keeps its legs at its
/// point, counted `free_standing` and listed.
///
/// A leg at the fixture stands on the run where the run passes it (within `joint_ft`); one in the
/// wall where the run passes within an inch. Else it is joined to the run by a level arm at the
/// run's height (a drain's falling to it at the code's slope). A stack or riser of the line nearer
/// than any run is joined by a level arm at the fixture's rough-in. A vent with no vent run in
/// reach is vented through its waste stack (a stack vent: nothing laid). The rough-in heights and
/// the reasons are rules data (`fixture_legs`); each size is the fixture's documents' connection
/// size, else the code's fixture branch size. Every run laid in is marked inferred with its basis;
/// a leg or arm already there (a rerun) is not laid twice. `same_floor`: whether two level names
/// are one storey. A gravity line's arm falls at its documents' or code's fall (`slopes`, Q6760).
/// A line whose nearest run or riser is farther than the longest arm (`arm_max_ft`) is joined to
/// none, nothing laid: listed in `far` (with those no run reaches at all) to be asked about, never
/// a branch invented (Q6883). The counts.
pub(crate) fn fixture_legs(
    sp: &mut BuildingSpec,
    fixtures: &[LegFixture],
    walls: &[PlanWall],
    same_floor: &dyn Fn(&str, &str) -> bool,
    slopes: &DrainSlopes,
) -> Value {
    let r = rules();
    let services = gravity_services(&r, sp);
    let lr = &r.fixture_legs;
    let fill = super::waterfill::rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let inch = upf / 12.0;
    let reach = r.connect_reach_ft.max(0.0) * upf;
    let joint = lr.joint_ft.max(0.0) * upf;
    let min_leg = lr.min_leg_in.max(0.0) / 12.0;
    let wall_reach = lr.wall_reach_in.max(0.0) * inch;
    let end_clear = lr.end_clear_in.max(0.0) * inch;
    let arm_max = if lr.arm_max_ft.is_finite() && lr.arm_max_ft > 0.0 { lr.arm_max_ft * upf } else { f64::INFINITY };
    let dist = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    // The pipe runs by their storey name (a handful of names; each fixture's storey's are looked
    // up once by name).
    let mut by_level: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, run) in sp.mep.runs.iter().enumerate().take(MAX_ITEMS) {
        by_level.entry(run.level.as_str()).or_default().push(i);
    }
    let mut floor_runs: HashMap<String, Vec<usize>> = HashMap::new();
    let mut floor_walls: HashMap<String, Vec<&PlanWall>> = HashMap::new();
    let levels = storey_anchors(sp);
    let mut floor_risers: HashMap<String, Vec<(usize, [f64; 2], f64, f64)>> = HashMap::new();
    let (mut legs, mut arms, mut to_risers, mut stack_vented, mut already) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut in_wall_legs, mut free_legs, mut stubs) = (0usize, 0usize, 0usize);
    let mut legs_ft: BTreeMap<String, f64> = BTreeMap::new();
    let mut arms_ft: BTreeMap<String, f64> = BTreeMap::new();
    let mut stubs_ft: BTreeMap<String, f64> = BTreeMap::new();
    let mut legs_by_level: BTreeMap<String, usize> = BTreeMap::new();
    let mut unserved: Vec<String> = Vec::new();
    let mut free_listed: Vec<String> = Vec::new();
    let mut n_unserved = 0usize;
    // The lines no run of theirs comes within the longest arm of (Q6883): each its level, fixture,
    // line, how far off its nearest run is (none in reach: null) and where its leg would stand.
    let mut far: Vec<Value> = Vec::new();
    let mut n_far = 0usize;
    let mut laid: Vec<cadaddy_walk3d::MepRun> = Vec::new();
    let rough_note = "rough-in by plumbing.json fixture_legs (company default)";
    let wall_leg_basis = format!("{} {}", lr.leg_basis, lr.wall_basis);
    for f in fixtures.iter().take(MAX_LEG_FIXTURES) {
        let Some((supply_ft, trap_ft)) = lr.rough_for(&f.words) else { continue };
        let on: &Vec<usize> = floor_runs
            .entry(f.level.clone())
            .or_insert_with(|| by_level.iter().filter(|(l, _)| same_floor(l, &f.level)).flat_map(|(_, v)| v.iter().copied()).collect());
        let risers_here: &Vec<(usize, [f64; 2], f64, f64)> =
            floor_risers.entry(f.level.clone()).or_insert_with(|| storey_risers(sp, &levels, &f.level, same_floor));
        let walls_here: &Vec<&PlanWall> =
            floor_walls.entry(f.level.clone()).or_insert_with(|| walls.iter().filter(|w| same_floor(&w.level, &f.level)).take(MAX_ITEMS).collect());
        // The wall behind the fixture.
        let behind = wall_behind(walls_here, f.at, wall_reach, inch, end_clear);
        // The storey's name as its runs give it (else the fixture's).
        let floor_name = on.iter().filter_map(|&i| sp.mep.runs.get(i)).map(|x| x.level.clone()).next().unwrap_or_else(|| f.level.clone());
        for sys in &f.lines {
            let (rough_ft, role) = if lr.water.contains(sys) {
                (supply_ft, "water")
            } else if lr.waste.contains(sys) {
                (trap_ft, "waste")
            } else if lr.vent.contains(sys) {
                (trap_ft, "vent")
            } else {
                continue;
            };
            let (size_in, size_source) = match f.sizes.get(sys) {
                Some((z, why)) if z.is_finite() && *z > 0.0 => (*z, why.clone()),
                _ => match fill.size_for(sys, &f.words) {
                    Some((z, why)) => (z, why.to_string()),
                    None => (fill.branch_size_in.max(0.25), fill.branch_basis.clone()),
                },
            };
            let half_ft = size_in / 24.0;
            // A gravity line's arm falls at its documents' or code's fall (Q6760).
            let fall = services.get(sys).and_then(|svc| slopes.fall(svc, size_in));
            let slope = fall.as_ref().map_or(0.0, |f| f.in_per_ft);
            let drain = slope > 0.0;
            let falls = fall.as_ref().map_or_else(String::new, |f| format!("{FALLS_MARK}{slope}{FALLS_TOWARD}its run{FALLS_BASIS}{}", f.basis));
            let what = if f.what.trim().is_empty() { "fixture".to_string() } else { f.what.trim().to_string() };
            // Where its leg stands: in the wall behind the fixture, but for a floor outlet's waste.
            let floor_outlet = role == "waste" && rough_ft * 12.0 <= lr.floor_outlet_in + 1e-9;
            let wall_at = if floor_outlet { None } else { behind.as_ref().map(|b| b.at(lr.spread_in.get(sys).copied().unwrap_or(0.0) * inch)) };
            let base = wall_at.unwrap_or(f.at);
            let in_wall = wall_at.is_some();
            // A run this near the leg's place is at it.
            let near = if in_wall { inch } else { joint };
            // The stub-out from the fixture to its leg in the wall (a vent rises off the trap arm
            // in the wall: none of its own); a trap arm falls to the wall.
            let stub_len = dist(f.at, base);
            let stub = in_wall && role != "vent" && stub_len > inch;
            let rough_w = if stub && drain { rough_ft - slope / 12.0 * stub_len / upf } else { rough_ft };
            // The nearest level run of the line on the fixture's storey (its height there, at its
            // centre), and the nearest riser of it.
            let mut best: Option<(f64, [f64; 2], f64, usize)> = None;
            let mut riser: Option<(f64, [f64; 2], f64, f64, usize)> = None;
            for &(i, p, lo, hi) in risers_here {
                if sp.mep.runs.get(i).is_none_or(|x| x.system != *sys) {
                    continue;
                }
                let d = dist(p, f.at);
                if d <= reach && riser.is_none_or(|b| d < b.0) {
                    riser = Some((d, p, lo, hi, i));
                }
            }
            for &i in on {
                let Some(run) = sp.mep.runs.get(i) else { continue };
                // (A vent stack's base arm, under its lowest branch, takes no fixture's line.)
                if run.system != *sys || run.top_ft.is_some() || run.points.len() < 2 || run.height_source.starts_with(VENT_BASE_ARM) {
                    continue;
                }
                if let Some((d, q, z)) = nearest_on_run(run, f.at, upf)
                    && d <= reach
                    && best.is_none_or(|b| d < b.0)
                {
                    best = Some((d, q, z, i));
                }
            }
            // A leg of the line already standing at `p` from `lo` to `hi` (a rerun).
            let standing = |p: [f64; 2], lo: f64, hi: f64, laid: &[cadaddy_walk3d::MepRun]| {
                let at = |run: &cadaddy_walk3d::MepRun| {
                    run.system == *sys
                        && run.points.len() == 1
                        && run.points.first().is_some_and(|q| dist(*q, p) <= near.max(1e-6))
                        && run.top_ft.is_some_and(|t| t >= hi - min_leg)
                        && run.bottoms_ft.first().is_some_and(|b| *b <= lo + min_leg)
                };
                on.iter().filter_map(|&i| sp.mep.runs.get(i)).any(at) || laid.iter().filter(|x| same_floor(&x.level, &f.level)).any(at)
            };
            // The stub-out, from the fixture's connection to its leg in the wall.
            let stub_run = |template: &cadaddy_walk3d::MepRun| {
                let mut s = leg_run(template, &floor_name, vec![f.at, base], size_in, rough_ft - half_ft, None);
                s.slope_in_per_ft = slope;
                s.size_source = size_source.clone();
                s.height_source = format!(
                    "{ARM_SOURCE}, {what}'s {sys} stub-out from its {role} rough-in {:.0} in to its leg in the wall behind it, {rough_note}){falls}",
                    rough_ft * 12.0
                );
                super::provenance::set_run(&mut s, cadaddy_walk3d::Made::Inferred, lr.wall_basis.clone());
                s
            };
            // A leg laid: counted where it stands.
            let mut count_leg = |lo: f64, hi: f64| {
                *legs_ft.entry(sys.clone()).or_default() += hi - lo;
                *legs_by_level.entry(f.level.clone()).or_default() += 1;
                legs += 1;
                if in_wall {
                    in_wall_legs += 1;
                } else if !floor_outlet {
                    free_legs += 1;
                    if free_listed.len() < MAX_UNSERVED_LISTED {
                        free_listed.push(format!("{} {what} {sys}: no wall within {:.0} in of it", f.level, lr.wall_reach_in));
                    }
                }
            };
            match (best, riser) {
                // A stack or riser of the line nearer than any level run: a level arm at the
                // fixture's rough-in (within the riser's height) joins it.
                (b, Some((d, p, lo, hi, i))) if b.is_none_or(|b| d < b.0) => {
                    let Some(template) = sp.mep.runs.get(i) else { continue };
                    let z = rough_w.clamp(lo, hi);
                    // Farther than the longest arm: a gap asked about, nothing laid (Q6883).
                    let d = dist(base, p);
                    if d > near && d > arm_max {
                        n_far += 1;
                        if far.len() < MAX_FAR_LISTED {
                            far.push(json!({key::LEVEL: f.level, "what": what, key::SYSTEM: sys, "ft": (d / upf * 10.0).round() / 10.0, "at": base}));
                        }
                        continue;
                    }
                    if stub {
                        let s = stub_run(template);
                        *stubs_ft.entry(sys.clone()).or_default() += stub_len / upf;
                        stubs += 1;
                        laid.push(s);
                    }
                    if d > near {
                        let fall = slope / 12.0 * d / upf;
                        let mut arm = leg_run(template, &floor_name, vec![base, p], size_in, z + fall - half_ft, None);
                        arm.slope_in_per_ft = slope;
                        arm.size_source = size_source.clone();
                        arm.height_source =
                            format!("{ARM_SOURCE} to its {sys} riser: {what} at its {role} rough-in {:.0} in, {rough_note}){falls}", rough_ft * 12.0);
                        super::provenance::set_run(&mut arm, cadaddy_walk3d::Made::Inferred, lr.riser_basis.clone());
                        *arms_ft.entry(sys.clone()).or_default() += d / upf;
                        arms += 1;
                        laid.push(arm);
                    }
                    // A rough-in above or below the riser: the leg to it.
                    if (rough_w - z).abs() >= min_leg {
                        let (lo, hi) = (rough_w.min(z), rough_w.max(z));
                        if standing(base, lo, hi, &laid) {
                            already += 1;
                        } else {
                            let mut leg = leg_run(template, &floor_name, vec![base], size_in, lo, Some(hi));
                            leg.size_source = size_source.clone();
                            leg.height_source = format!("{LEG_SOURCE} {what} {sys} from its rough-in {:.0} in, {rough_note})", rough_ft * 12.0);
                            let basis = if in_wall { wall_leg_basis.clone() } else { lr.leg_basis.clone() };
                            super::provenance::set_run(&mut leg, cadaddy_walk3d::Made::Inferred, basis);
                            count_leg(lo, hi);
                            laid.push(leg);
                        }
                    }
                    to_risers += 1;
                }
                (Some((_, _, _, i)), _) => {
                    let Some(template) = sp.mep.runs.get(i) else { continue };
                    // The fixture's own arm or stub-out, laid by an earlier pass: connected already.
                    if template.height_source.starts_with(ARM_SOURCE)
                        && template.points.first().is_some_and(|p| dist(*p, base) <= near.max(1e-6) || dist(*p, f.at) <= joint.max(1e-6))
                    {
                        already += 1;
                        continue;
                    }
                    // Where the run passes the leg's place.
                    let Some((d, q, z_run)) = nearest_on_run(template, base, upf) else { continue };
                    // Farther than the longest arm: a gap asked about, nothing laid (Q6883).
                    if d > near && d > arm_max {
                        n_far += 1;
                        if far.len() < MAX_FAR_LISTED {
                            far.push(json!({key::LEVEL: f.level, "what": what, key::SYSTEM: sys, "ft": (d / upf * 10.0).round() / 10.0, "at": base}));
                        }
                        continue;
                    }
                    if stub {
                        let s = stub_run(template);
                        *stubs_ft.entry(sys.clone()).or_default() += stub_len / upf;
                        stubs += 1;
                        laid.push(s);
                    }
                    // The run passes the leg: the leg stands on it (one in the wall stays there).
                    // Else a level arm at the run's height (a drain's falling to it) from the
                    // leg to the run.
                    let (leg_at, z_join) = if d <= near {
                        (if in_wall { base } else { q }, z_run)
                    } else {
                        let fall = slope / 12.0 * d / upf;
                        let z = z_run + fall;
                        let mut arm = leg_run(template, &floor_name, vec![base, q], size_in, z - half_ft, None);
                        arm.slope_in_per_ft = slope;
                        arm.size_source = size_source.clone();
                        arm.height_source = format!("{ARM_SOURCE} from {what}'s {sys} leg to its run, at the run's height){falls}");
                        super::provenance::set_run(&mut arm, cadaddy_walk3d::Made::Inferred, lr.leg_basis.clone());
                        *arms_ft.entry(sys.clone()).or_default() += d / upf;
                        arms += 1;
                        laid.push(arm);
                        (base, z)
                    };
                    if (rough_w - z_join).abs() < min_leg {
                        continue;
                    }
                    let (lo, hi) = (rough_w.min(z_join), rough_w.max(z_join));
                    if standing(leg_at, lo, hi, &laid) {
                        already += 1;
                        continue;
                    }
                    let mut leg = leg_run(template, &floor_name, vec![leg_at], size_in, lo, Some(hi));
                    leg.size_source = size_source.clone();
                    leg.height_source = format!("{LEG_SOURCE} {what} {sys} from its rough-in {:.0} in to its run, {rough_note})", rough_ft * 12.0);
                    let basis = if in_wall { wall_leg_basis.clone() } else { lr.leg_basis.clone() };
                    super::provenance::set_run(&mut leg, cadaddy_walk3d::Made::Inferred, basis);
                    count_leg(lo, hi);
                    laid.push(leg);
                }
                (None, _) => {
                    // A vent with no vent run in reach: vented through the waste stack it drains
                    // to (a stack vent).
                    let stack = role == "vent"
                        && risers_here
                            .iter()
                            .any(|&(i, p, ..)| sp.mep.runs.get(i).is_some_and(|x| r.drainage_systems.contains(&x.system)) && dist(p, f.at) <= reach);
                    if stack {
                        stack_vented += 1;
                    } else {
                        n_unserved += 1;
                        if unserved.len() < MAX_UNSERVED_LISTED {
                            unserved.push(format!("{} {what} {sys}: no {sys} run within {:.0} ft", f.level, r.connect_reach_ft));
                        }
                        n_far += 1;
                        if far.len() < MAX_FAR_LISTED {
                            far.push(json!({key::LEVEL: f.level, "what": what, key::SYSTEM: sys, "ft": null, "at": base}));
                        }
                    }
                }
            }
        }
    }
    let round = |m: BTreeMap<String, f64>| m.into_iter().map(|(k, v)| (k, (v * 10.0).round() / 10.0)).collect::<BTreeMap<_, _>>();
    sp.mep.runs.extend(laid);
    json!({
        "legs": legs, "legs_ft": round(legs_ft), "legs_by_level": legs_by_level,
        "in_wall": in_wall_legs, "free_standing": free_legs, "free_listed": free_listed,
        "stub_outs": stubs, "stub_outs_ft": round(stubs_ft),
        "arms": arms, "arms_ft": round(arms_ft), "to_risers": to_risers, "stack_vented": stack_vented,
        "already": already, "unserved": n_unserved, "unserved_listed": unserved,
        "beyond_arm": n_far, "arm_max_ft": lr.arm_max_ft, "arm_max_basis": lr.arm_max_basis, "far": far,
        "basis": format!("{} {} {}", lr.leg_basis, lr.wall_basis, lr.rough_in_basis),
    })
}

/// A box of equipment as [`legs_clear_of_boxes`] keeps legs out of it: its storey, its low and
/// high plan corners (sheet units), and its bottom and top (feet over its floor).
pub(crate) type GearBox = (String, [f64; 2], [f64; 2], [f64; 2]);

/// Pipes placed by inference never displace equipment the drawings place (Q6793): each inferred
/// fixture leg ([`fixture_legs`]) standing in a box of equipment (`boxes`, at its height) moves
/// clear of it along the box's long side (the wall it hangs on) past its nearer end, an inch and
/// half the pipe clear; the inferred arms and stub-outs of its line ending at it go with it. How
/// many legs moved.
pub(crate) fn legs_clear_of_boxes(sp: &mut BuildingSpec, boxes: &[GearBox], same_floor: &dyn Fn(&str, &str) -> bool) -> usize {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let inch = upf / 12.0;
    let inferred = |run: &cadaddy_walk3d::MepRun| super::waterfill::provenance(run) == super::waterfill::INFERRED;
    let mut moved: Vec<(String, String, [f64; 2], [f64; 2])> = Vec::new();
    for run in sp.mep.runs.iter_mut().take(MAX_ITEMS) {
        if !run.height_source.starts_with(LEG_SOURCE) || !inferred(run) {
            continue;
        }
        let (Some(top), Some(bottom)) = (run.top_ft, run.bottoms_ft.first().copied()) else { continue };
        let [p] = run.points.as_slice() else { continue };
        let r = run.size_in[0].max(0.0) / 2.0 * inch;
        let mut q = *p;
        // Off one box and maybe into the next: a few tries.
        for _ in 0..4 {
            let hit = boxes.iter().find(|(l, lo, hi, z)| {
                same_floor(l, &run.level)
                    && z[0] < top
                    && z[1] > bottom
                    && q[0] > lo[0] - r
                    && q[0] < hi[0] + r
                    && q[1] > lo[1] - r
                    && q[1] < hi[1] + r
            });
            let Some((_, lo, hi, _)) = hit else { break };
            let k = usize::from(hi[0] - lo[0] < hi[1] - lo[1]);
            let (Some(l), Some(h), Some(v)) = (lo.get(k), hi.get(k), q.get(k).copied()) else { break };
            let (a, b) = (l - r - inch, h + r + inch);
            if let Some(x) = q.get_mut(k) {
                *x = if (v - a).abs() <= (b - v).abs() { a } else { b };
            }
        }
        if (q[0] - p[0]).hypot(q[1] - p[1]) > 1e-9 {
            moved.push((run.level.clone(), run.system.clone(), *p, q));
            run.points = vec![q];
        }
    }
    if moved.is_empty() {
        return 0;
    }
    let same = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= 0.01 * inch;
    for run in sp.mep.runs.iter_mut().take(MAX_ITEMS) {
        if !run.height_source.starts_with(ARM_SOURCE) || !inferred(run) {
            continue;
        }
        for (level, system, from, to) in &moved {
            if run.system == *system && run.level == *level {
                for p in run.points.iter_mut().filter(|p| same(p, from)) {
                    *p = *to;
                }
            }
        }
    }
    moved.len()
}

/// Most drains of one storey [`drain_stacks`] groups (each pair is compared).
const MAX_STOREY_DRAINS: usize = 4_000;

/// A drain's centre height at its `k`th vertex (feet over its floor): its bottom there (the
/// segment's from that vertex, the last one's at the end, fallen along it) plus half its size.
fn drain_centre_at(run: &cadaddy_walk3d::MepRun, k: usize, upf: f64) -> f64 {
    let seg = k.min(run.points.len().saturating_sub(2));
    let bottom = run.bottoms_ft.get(seg).or(run.bottoms_ft.last()).copied().unwrap_or(0.0);
    let fall = if k > seg {
        match (run.points.get(seg), run.points.get(seg + 1)) {
            (Some(a), Some(b)) => segment_fall_ft(run, (b[0] - a[0]).hypot(b[1] - a[1]), upf),
            _ => 0.0,
        }
    } else {
        0.0
    };
    bottom - fall + run.size_in[0].max(0.0) / 24.0
}

/// The stacks the storeys above the lowest drain down by: each connected set of a storey's drains
/// (rules data `drain_stacks.systems`; runs whose ends touch another's path within `joint_ft`)
/// that no stack or riser of their system on the storey (its own, or one passing through it)
/// reaches is carried down by a stack at its point nearest the lowest storey's drains (the
/// building drain; else at its lowest invert), standing on the lowest floor ([`STACK_GOES_BELOW`])
/// up to the drain's height, as large as its largest drain and at least the rules data's
/// `min_size_in`; a set within `reach_ft` of a stack is joined to it by a level arm falling to it.
/// The storeys are taken from the top down, so a lower storey's drains under a stack already
/// carried down are joined to it, not given a second one.
///
/// A stack exists on a floor only where that floor's plan draws one (Q6758): a stack carried down
/// stops over a floor whose plan draws a stack of its line elsewhere (and has no drains of its own
/// at the stack's place) and is offset in the floor space above it to the nearest one drawn
/// there ([`descend`], rules data `offset_reach_ft`); a stack the plans draw that ends on its floor
/// over such a floor is offset to it the same way, from a drop at its foot. A stack that still
/// passes a floor drawing its line elsewhere only is counted (`through_undrawn`). Every run laid
/// in is marked inferred with its basis. The counts.
pub(crate) fn drain_stacks(sp: &mut BuildingSpec, same_floor: &dyn Fn(&str, &str) -> bool, slopes: &DrainSlopes) -> Value {
    let r = rules();
    let services = gravity_services(&r, sp);
    let ds = &r.drain_stacks;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let joint = r.fixture_legs.joint_ft.max(0.0) * upf;
    let join = r.stack_join_ft.max(0.0) * upf;
    let reach = ds.reach_ft.max(0.0) * upf;
    let levels = storey_anchors(sp);
    let Some((lowest, e_low, a_low)) = levels.first().cloned() else { return json!({"stacks": 0}) };
    let drain = |run: &cadaddy_walk3d::MepRun| ds.systems.contains(&run.system) && run.top_ft.is_none() && run.points.len() >= 2;
    // The building drain: the lowest storey's drains, on its plan.
    let building: Vec<([f64; 2], [f64; 2])> = sp
        .mep
        .runs
        .iter()
        .take(MAX_ITEMS)
        .filter(|x| drain(x) && same_floor(&x.level, &lowest))
        .flat_map(|x| x.points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>())
        .collect();
    let (mut stacks, mut joined, mut served) = (0usize, 0usize, 0usize);
    let mut stack_ft = 0.0;
    let mut by_storey: BTreeMap<String, usize> = BTreeMap::new();
    let (mut offsets, mut offset_ft, mut through_undrawn) = (0usize, 0.0, 0usize);
    let offset_reach = ds.offset_reach_ft.max(0.0) * upf;
    let dist = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    let plan_len = |pts: &[[f64; 2]]| pts.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>() / upf;
    // The stacks each storey's plan draws: drawn risers of the offset lines on their own storey.
    let drawn: Vec<(usize, [f64; 2], String)> = sp
        .mep
        .runs
        .iter()
        .take(MAX_ITEMS)
        .filter(|x| {
            x.points.len() == 1
                && x.top_ft.is_some()
                && ds.offset_systems.contains(&x.system)
                && super::waterfill::provenance(x) == super::waterfill::DRAWN
                && !x.height_source.starts_with(LEG_SOURCE)
        })
        .filter_map(|x| Some((levels.iter().position(|(n, ..)| same_floor(n, &x.level))?, *x.points.first()?, x.system.clone())))
        .collect();
    // Each storey's floor space (feet: its floor down to the ceiling of the storey under it), and
    // where a pipe laid in it runs: its top under the deck, never below that ceiling.
    let depth: Vec<Option<f64>> = levels
        .iter()
        .enumerate()
        .map(|(k, (_, e_k, _))| {
            let (_, e_below, _) = levels.get(k.checked_sub(1)?)?;
            let ceiling = storeys(sp).into_iter().find(|l| l.elevation_ft == *e_below).map(|l| l.ceiling_ft)?;
            let d = e_k - (e_below + ceiling);
            (d.is_finite() && d > 0.0).then_some(d)
        })
        .collect();
    let in_floor = |k: usize, size_in: f64| {
        let b = -(r.in_floor_top_in.max(0.0) + size_in.max(0.0)) / 12.0;
        depth.get(k).copied().flatten().map_or(b, |d| b.max(-d))
    };
    // A stack the plans draw ending on its storey's floor, where the storey under it draws the
    // stack of its line elsewhere and none at its place: it goes on by an offset in the floor
    // space to the nearest one drawn there (the riser diagram's offset), from a drop at its foot.
    let mut laid: Vec<cadaddy_walk3d::MepRun> = Vec::new();
    for (si, (sname, e_s, a_s)) in levels.iter().enumerate().skip(1) {
        let Some((lname, e_l, a_l)) = si.checked_sub(1).and_then(|l| levels.get(l)) else { continue };
        for x in sp.mep.runs.iter().take(MAX_ITEMS) {
            let (Some(_), [p]) = (x.top_ft, x.points.as_slice()) else { continue };
            if !(same_floor(&x.level, sname)
                && ds.offset_systems.contains(&x.system)
                && super::waterfill::provenance(x) == super::waterfill::DRAWN
                && !x.height_source.starts_with(LEG_SOURCE)
                && x.bottoms_ft.first().copied().unwrap_or(0.0) > -FLOOR_EPS_FT)
            {
                continue;
            }
            let q = [p[0] - a_s.x + a_l.x, p[1] - a_s.y + a_l.y];
            // Carried on below already: a stack of its line at its place on the storey under it,
            // up to this floor; or its offset laid (a rerun).
            let continued = sp.mep.runs.iter().take(MAX_ITEMS).any(|y| {
                y.system == x.system
                    && same_floor(&y.level, lname)
                    && y.top_ft.is_some_and(|t| t >= e_s - e_l - UNDER_FLOOR_FT)
                    && matches!(y.points.as_slice(), [t] if dist(*t, q) <= join)
            });
            let done = sp.mep.runs.iter().take(MAX_ITEMS).any(|y| {
                y.system == x.system
                    && y.level == x.level
                    && y.top_ft.is_none()
                    && y.height_source.starts_with(OFFSET_SOURCE)
                    && y.points.first().is_some_and(|t| dist(*t, *p) <= join)
            });
            if continued || done {
                continue;
            }
            let Some((d, t)) = drawn
                .iter()
                .filter(|(k, _, sys)| *k + 1 == si && *sys == x.system)
                .map(|(_, t, _)| (dist(*t, q), *t))
                .min_by(|u, v| u.0.total_cmp(&v.0))
            else {
                continue;
            };
            if d <= join || d > offset_reach {
                continue;
            }
            let to = [t[0] - a_l.x + a_s.x, t[1] - a_l.y + a_s.y];
            let size = x.size_in[0].max(0.0);
            let b = in_floor(si, size);
            let mut drop = leg_run(x, &x.level, vec![*p], size, b, Some(0.0));
            drop.height_source = format!("{OFFSET_SOURCE}: the drop from the stack's foot on {sname} to its offset)");
            super::provenance::set_run(&mut drop, cadaddy_walk3d::Made::Inferred, ds.offset_basis.clone());
            let mut off = leg_run(x, &x.level, vec![*p, to], size, b, None);
            off.slope_in_per_ft = slope_for(&r, size).map_or(0.0, |s| s.0);
            off.height_source = format!("{OFFSET_SOURCE} in the floor space under {sname} to the stack {lname}'s plan draws)");
            super::provenance::set_run(&mut off, cadaddy_walk3d::Made::Inferred, ds.offset_basis.clone());
            offsets += 1;
            offset_ft += plan_len(&off.points);
            laid.push(drop);
            laid.push(off);
        }
    }
    sp.mep.runs.extend(laid);
    for (storey, e, a) in levels.iter().skip(1).rev() {
        let mine: Vec<usize> = sp
            .mep
            .runs
            .iter()
            .enumerate()
            .take(MAX_ITEMS)
            .filter(|(_, x)| drain(x) && same_floor(&x.level, storey))
            .map(|(i, _)| i)
            .take(MAX_STOREY_DRAINS)
            .collect();
        if mine.is_empty() {
            continue;
        }
        // Group the storey's drains: two touch where an end of one is on the other's path.
        let mut parent: Vec<usize> = (0..mine.len()).collect();
        fn find(p: &mut [usize], mut i: usize) -> usize {
            while let Some(&q) = p.get(i) {
                if q == i {
                    break;
                }
                let up = p.get(q).copied().unwrap_or(q);
                if let Some(x) = p.get_mut(i) {
                    *x = up;
                }
                i = q;
            }
            i
        }
        let touches = |x: &cadaddy_walk3d::MepRun, y: &cadaddy_walk3d::MepRun| {
            let ends = |u: &cadaddy_walk3d::MepRun| [u.points.first().copied(), u.points.last().copied()];
            ends(x).into_iter().flatten().any(|p| y.points.windows(2).any(|w| super::waterfill::to_segment(p, w[0], w[1]).0 <= joint))
                || ends(y).into_iter().flatten().any(|p| x.points.windows(2).any(|w| super::waterfill::to_segment(p, w[0], w[1]).0 <= joint))
        };
        for (ia, &i) in mine.iter().enumerate() {
            for (ib, &j) in mine.iter().enumerate().skip(ia + 1) {
                let (Some(x), Some(y)) = (sp.mep.runs.get(i), sp.mep.runs.get(j)) else { continue };
                if touches(x, y) {
                    let (ra, rb) = (find(&mut parent, ia), find(&mut parent, ib));
                    if let Some(v) = parent.get_mut(ra) {
                        *v = rb;
                    }
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (ia, &i) in mine.iter().enumerate() {
            groups.entry(find(&mut parent, ia)).or_default().push(i);
        }
        let risers: Vec<(usize, [f64; 2], f64, f64)> = storey_risers(sp, &levels, storey, same_floor)
            .into_iter()
            .filter(|(i, ..)| sp.mep.runs.get(*i).is_some_and(|x| ds.systems.contains(&x.system)))
            .collect();
        let floor_name = mine.first().and_then(|&i| sp.mep.runs.get(i)).map_or_else(|| storey.clone(), |x| x.level.clone());
        let from = levels.iter().position(|(n, ..)| n == storey).unwrap_or(0);
        // A storey's own drains at a place (not the arms and offsets laid here): a wet wall a
        // stack from above may pass down through.
        let drains_near = |l: usize, q: [f64; 2]| {
            let Some((name, ..)) = levels.get(l) else { return false };
            sp.mep.runs.iter().take(MAX_ITEMS).any(|x| {
                drain(x)
                    && same_floor(&x.level, name)
                    && !x.height_source.starts_with(OFFSET_SOURCE)
                    && !x.height_source.starts_with(ARM_SOURCE)
                    && x.points.windows(2).any(|w| super::waterfill::to_segment(q, w[0], w[1]).0 <= reach)
            })
        };
        let mut laid: Vec<cadaddy_walk3d::MepRun> = Vec::new();
        for group in groups.values() {
            // The nearest stack or riser to the group: (distance, riser point, point on the
            // group's path, the drain's centre there, the drain, the riser's span).
            let mut near: Option<(f64, [f64; 2], [f64; 2], f64, usize, f64, f64)> = None;
            for &i in group {
                let Some(x) = sp.mep.runs.get(i) else { continue };
                for (k, w) in x.points.windows(2).enumerate() {
                    for &(_, p, lo, hi) in &risers {
                        let (d, q, u) = super::waterfill::to_segment(p, w[0], w[1]);
                        if near.is_none_or(|n| d < n.0) {
                            let bottom = x.bottoms_ft.get(k).or(x.bottoms_ft.last()).copied().unwrap_or(0.0);
                            let seg = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) / upf;
                            let z = bottom - segment_fall_ft(x, seg * upf * u, upf) + x.size_in[0].max(0.0) / 24.0;
                            near = Some((d, p, q, z, i, lo, hi));
                        }
                    }
                }
            }
            match near {
                Some((d, ..)) if d <= join => served += 1,
                Some((d, p, q, z, i, lo, hi)) if d <= reach => {
                    let Some(template) = sp.mep.runs.get(i) else { continue };
                    let size = template.size_in[0].max(0.0);
                    let slope = services.get(&template.system).and_then(|svc| slopes.fall(svc, size)).map_or(0.0, |f| f.in_per_ft);
                    let z = z.clamp(lo, hi);
                    let mut arm = leg_run(template, &floor_name, vec![q, p], size, z - size / 24.0, None);
                    arm.slope_in_per_ft = slope;
                    arm.height_source = format!("{ARM_SOURCE} from {storey}'s drains to the stack beside them)");
                    super::provenance::set_run(&mut arm, cadaddy_walk3d::Made::Inferred, ds.arm_basis.clone());
                    laid.push(arm);
                    joined += 1;
                }
                _ => {
                    // The group's point nearest the building drain (on the lowest storey's plan),
                    // else its lowest; its drain's centre there.
                    let mut best: Option<(f64, [f64; 2], f64, usize)> = None;
                    for &i in group {
                        let Some(x) = sp.mep.runs.get(i) else { continue };
                        for (k, v) in x.points.iter().enumerate() {
                            let z = drain_centre_at(x, k, upf);
                            let on_low = [v[0] - a.x + a_low.x, v[1] - a.y + a_low.y];
                            let score = if building.is_empty() {
                                z
                            } else {
                                building.iter().map(|(p, q)| super::waterfill::to_segment(on_low, *p, *q).0).fold(f64::INFINITY, f64::min)
                            };
                            if z.is_finite() && best.is_none_or(|b| score < b.0) {
                                best = Some((score, *v, z, i));
                            }
                        }
                    }
                    let Some((_, v, z, i)) = best else { continue };
                    let Some(template) = sp.mep.runs.get(i) else { continue };
                    let top = e - e_low + z;
                    if !(top.is_finite() && top > 0.0) {
                        continue;
                    }
                    let size = group
                        .iter()
                        .filter_map(|&i| sp.mep.runs.get(i))
                        .map(|x| x.size_in[0])
                        .filter(|z| z.is_finite())
                        .fold(ds.min_size_in.max(0.0), f64::max);
                    // Down the floors under it: offset to the stack a floor draws elsewhere, never
                    // down through its rooms where it draws none ([`descend`]).
                    let down = if ds.offset_systems.contains(&template.system) {
                        descend(&levels, &drawn, &drains_near, from, v, &template.system, join, offset_reach)
                    } else {
                        Descent { stand: 0, target: None, through_undrawn: 0 }
                    };
                    through_undrawn += down.through_undrawn;
                    if let Some((t, below)) = down.target
                        && let Some((stand_name, e_stand, a_stand)) = levels.get(down.stand)
                    {
                        let slope = slope_for(&r, size).map_or(0.0, |s| s.0);
                        let (start, bottom, level) = if down.stand == from {
                            // On the drains' own floor: from their path's point nearest the drawn
                            // stack, at the drain's height there.
                            let mut best: Option<(f64, [f64; 2], f64)> = None;
                            for &i in group {
                                let Some(x) = sp.mep.runs.get(i) else { continue };
                                for (k, w) in x.points.windows(2).enumerate() {
                                    let (d, q, u) = super::waterfill::to_segment(t, w[0], w[1]);
                                    if best.is_none_or(|b| d < b.0) {
                                        let b = x.bottoms_ft.get(k).or(x.bottoms_ft.last()).copied().unwrap_or(0.0);
                                        let seg = dist(w[0], w[1]) / upf;
                                        best = Some((d, q, b - x.slope_in_per_ft.max(0.0) / 12.0 * seg * u + x.size_in[0].max(0.0) / 24.0));
                                    }
                                }
                            }
                            let Some((_, q, zq)) = best else { continue };
                            (q, zq - size / 24.0, floor_name.clone())
                        } else {
                            // A stack from the drains down to the floor space it is offset in.
                            let b = in_floor(down.stand, size);
                            let at = [v[0] - a.x + a_stand.x, v[1] - a.y + a_stand.y];
                            let top = e - e_stand + z;
                            if !(top.is_finite() && top > b) {
                                continue;
                            }
                            let mut stack = leg_run(template, stand_name, vec![at], size, b, Some(top));
                            stack.height_source = format!(
                                "inferred (stack from {storey}'s drains down to the floor space under {stand_name}, offset there to the stack {below}'s plan draws)"
                            );
                            super::provenance::set_run(&mut stack, cadaddy_walk3d::Made::Inferred, ds.basis.clone());
                            laid.push(stack);
                            stacks += 1;
                            stack_ft += top - b;
                            *by_storey.entry(storey.clone()).or_default() += 1;
                            (at, b, stand_name.clone())
                        };
                        let mut off = leg_run(template, &level, vec![start, t], size, bottom, None);
                        off.slope_in_per_ft = slope;
                        off.height_source = format!("{OFFSET_SOURCE} in the floor space under {stand_name} to the stack {below}'s plan draws)");
                        super::provenance::set_run(&mut off, cadaddy_walk3d::Made::Inferred, ds.offset_basis.clone());
                        offsets += 1;
                        offset_ft += plan_len(&off.points);
                        laid.push(off);
                        continue;
                    }
                    let at = [v[0] - a.x + a_low.x, v[1] - a.y + a_low.y];
                    let mut stack = leg_run(template, &lowest, vec![at], size, 0.0, Some(top));
                    stack.height_source = format!("inferred (stack from {storey}'s drains down to the lowest floor; {STACK_GOES_BELOW})");
                    super::provenance::set_run(&mut stack, cadaddy_walk3d::Made::Inferred, ds.basis.clone());
                    laid.push(stack);
                    stacks += 1;
                    stack_ft += top;
                    *by_storey.entry(storey.clone()).or_default() += 1;
                }
            }
        }
        // Laid now, so the storeys below see these stacks passing through them.
        sp.mep.runs.extend(laid);
    }
    json!({
        "stacks": stacks, "stacks_ft": (stack_ft * 10.0).round() / 10.0, "by_storey": by_storey,
        "joined_by_arm": joined, "served_already": served, "basis": ds.basis,
        "offsets": offsets, "offsets_ft": (offset_ft * 10.0).round() / 10.0, "through_undrawn": through_undrawn,
        "offset_basis": ds.offset_basis,
    })
}

/// A storey of [`vent_stacks`]: its name, elevation and height (feet), and where its plan sits.
struct VentStorey {
    name: String,
    elevation: f64,
    height: f64,
    anchor: Vec2,
}

/// The building's storeys lowest first as [`vent_stacks`] walks them, and the roof's elevation
/// (the level over the top storey, else the top storey's top).
fn vent_storeys(sp: &BuildingSpec) -> (Vec<VentStorey>, Option<f64>) {
    let list: Vec<VentStorey> = storeys(sp)
        .into_iter()
        .filter_map(|l| Some(VentStorey { name: l.name.clone(), elevation: l.elevation_ft, height: l.height_ft, anchor: anchor(l)? }))
        .collect();
    let roof = list.last().map(|top| {
        sp.levels
            .iter()
            .filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite() && l.elevation_ft > top.elevation + 0.5)
            .map(|l| l.elevation_ft)
            .fold(f64::INFINITY, f64::min)
    });
    let roof = roof.filter(|r| r.is_finite()).or_else(|| list.last().map(|t| t.elevation + t.height).filter(|r| r.is_finite()));
    (list, roof)
}

/// Whether a run is a stack of one of `systems`: a vertical run (one plan point, a top) that is
/// no fixture's leg.
pub(crate) fn is_stack_of(systems: &[String], run: &cadaddy_walk3d::MepRun) -> bool {
    systems.contains(&run.system)
        && run.points.len() == 1
        && run.top_ft.is_some_and(f64::is_finite)
        && !run.height_source.starts_with(LEG_SOURCE)
        && !run.height_source.starts_with(ARM_SOURCE)
}

/// The storey (index) whose floor an absolute height stands on or over: the highest one at or
/// under it.
fn storey_at(levels: &[VentStorey], z: f64) -> Option<usize> {
    levels.iter().rposition(|l| l.elevation <= z + FLOOR_EPS_FT).or(if levels.is_empty() { None } else { Some(0) })
}

/// A vent stack's change against what was drawn, kept beside the design value with its reason
/// (a drawn stack only: one the build laid has no design value).
fn vent_correction(run: &mut cadaddy_walk3d::MepRun, key: &str, design: String, corrected: String, reason: String) {
    if run.made.is_drawn() && design != corrected {
        run.corrections.retain(|c| c.key != key);
        run.corrections.push(cadaddy_walk3d::RunCorrection { key: key.into(), design, corrected, reason, rule: "P-VENT-STACK".into() });
    }
}

/// The vent stacks as they are installed (fix-vent-stack-no-floor-branches): a vent stack of the
/// rules data's vent lines (`vent_stacks`) that starts on a storey's floor
///
/// - goes on down through each storey under it where the drainage stack it vents (one of the
///   `pair_systems` within `pair_reach_ft` on the plan) or that storey's own drains (within
///   `wet_wall_reach_ft`: a wet wall) stand at its place, so every storey's fixture vents join it
///   on their own storey ([`fixture_legs`] finds it there); a vent stack of the line it meets on
///   the way (within `stack_join_ft`) is one stack with it;
/// - starts at its connection: into the drainage stack it vents below that stack's lowest branch
///   (on the slab storey under the slab, at the rules' invert; upstairs in the floor under the
///   storey), else into the storey's drain at its place, by a level arm where the two stand
///   apart; one with neither is started at its lowest vent branch afterwards
///   ([`vent_stack_bases`]);
/// - goes up through the roof (`through_roof_in` over it), but for one ending on a lower storey
///   at a vent run there (it joins that run).
///
/// A stack that starts over its storey's floor (a riser from a run) keeps its base. A drawn
/// stack keeps its design values beside the built ones (`corrections`); every arm laid in is
/// inferred with its basis. `same_floor`: whether two level names are one storey. The counts.
pub(crate) fn vent_stacks(sp: &mut BuildingSpec, same_floor: &dyn Fn(&str, &str) -> bool) -> Value {
    let r = rules();
    let vs = &r.vent_stacks;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let (levels, roof) = vent_storeys(sp);
    if levels.is_empty() || vs.systems.is_empty() {
        return json!({"stacks": 0});
    }
    let idx = |name: &str| levels.iter().position(|l| same_floor(&l.name, name));
    let join = r.stack_join_ft.max(0.0) * upf;
    let pair = vs.pair_reach_ft.max(0.0) * upf;
    let wet = vs.wet_wall_reach_ft.max(0.0) * upf;
    let inch = upf / 12.0;
    let next_floor = |k: usize| levels.get(k + 1).map_or_else(|| roof.unwrap_or(f64::INFINITY), |l| l.elevation);
    // A run's span (absolute feet) and its place on its storey's plan (off the storey's anchor).
    let span = |run: &cadaddy_walk3d::MepRun| -> Option<(usize, Vec2, f64, f64)> {
        let k = idx(&run.level)?;
        let l = levels.get(k)?;
        let p = run.points.first()?;
        let top = run.top_ft.filter(|t| t.is_finite())?;
        let lo = run.bottoms_ft.first().copied().filter(|b| b.is_finite()).unwrap_or(0.0);
        Some((k, Vec2::new(p[0], p[1]) - l.anchor, l.elevation + lo.min(top), l.elevation + lo.max(top)))
    };
    // The drainage stacks a vent stack may vent: (place, low, high, size).
    let drains_v: Vec<(Vec2, f64, f64, f64)> = sp
        .mep
        .runs
        .iter()
        .take(MAX_ITEMS)
        .filter(|x| is_stack_of(&vs.pair_systems, x))
        .filter_map(|x| span(x).map(|(_, p, lo, hi)| (p, lo, hi, x.size_in[0])))
        .collect();
    // Each storey's own drains (level runs of the drainage lines).
    let mut drains_h: Vec<Vec<usize>> = vec![Vec::new(); levels.len()];
    for (i, x) in sp.mep.runs.iter().enumerate().take(MAX_ITEMS) {
        if vs.pair_systems.contains(&x.system)
            && x.top_ft.is_none()
            && x.points.len() >= 2
            && let Some(v) = idx(&x.level).and_then(|k| drains_h.get_mut(k))
        {
            v.push(i);
        }
    }
    // The drainage stack at a place passing storey `k`, nearest.
    let pair_at = |k: usize, p: Vec2| {
        let (e, e_next) = (levels.get(k).map_or(f64::INFINITY, |l| l.elevation), next_floor(k));
        drains_v
            .iter()
            .filter(|(q, lo, hi, _)| q.dist(p) <= pair && *lo < e_next - FLOOR_EPS_FT && *hi > e + FLOOR_EPS_FT)
            .min_by(|a, b| a.0.dist(p).total_cmp(&b.0.dist(p)))
            .copied()
    };
    // Storey `k`'s drain at a place: the nearest point of one within reach, its centre's height.
    let drain_at = |runs: &[cadaddy_walk3d::MepRun], k: usize, p: Vec2| {
        let l = levels.get(k)?;
        let at = [p.x + l.anchor.x, p.y + l.anchor.y];
        drains_h.get(k)?.iter().filter_map(|&i| nearest_on_run(runs.get(i)?, at, upf)).filter(|(d, ..)| *d <= wet).min_by(|a, b| a.0.total_cmp(&b.0))
    };
    // The vent stacks, lowest first: (run, storey of its base, place, low, high).
    let mut stacks: Vec<(usize, usize, Vec2, f64, f64)> = sp
        .mep
        .runs
        .iter()
        .enumerate()
        .take(MAX_ITEMS)
        .filter(|(_, x)| is_stack_of(&vs.systems, x))
        .filter_map(|(i, x)| {
            let (_, p, lo, hi) = span(x)?;
            Some((i, storey_at(&levels, lo)?, p, lo, hi))
        })
        .collect();
    stacks.sort_by(|a, b| a.3.total_cmp(&b.3));
    let mut gone = vec![false; sp.mep.runs.len()];
    let (mut down, mut down_ft, mut merged) = (0usize, 0.0, 0usize);
    let (mut on_stack, mut on_drain, mut to_branch, mut kept) = (0usize, 0usize, 0usize, 0usize);
    let (mut roofed, mut roof_ft, mut at_runs) = (0usize, 0.0, 0usize);
    let mut laid: Vec<cadaddy_walk3d::MepRun> = Vec::new();
    let mut by_storey: BTreeMap<String, usize> = BTreeMap::new();
    for k in 0..stacks.len() {
        let Some(&(i, bs, p, lo, hi)) = stacks.get(k) else { continue };
        if gone.get(i).copied().unwrap_or(true) {
            continue;
        }
        let Some(run) = sp.mep.runs.get(i) else { continue };
        let (design_level, design_lo, design_hi) = (run.level.clone(), lo, hi);
        let Some(base_storey) = levels.get(bs) else { continue };
        // A riser from a run over its floor keeps its base.
        let on_floor = lo - base_storey.elevation <= 1.0 && !run.height_source.contains(VENT_BASE);
        // Down through the storeys under it.
        let mut low = bs;
        let mut into: Option<usize> = None;
        if on_floor {
            for l in (0..bs).rev() {
                let floor_above = next_floor(l);
                // A vent stack of the line at its place reaching up to it: one stack with it.
                if let Some(&(j, ..)) = stacks.iter().find(|(j, js, q, _, jhi)| {
                    *j != i && *js <= l && !gone.get(*j).copied().unwrap_or(true) && q.dist(p) <= join && *jhi >= floor_above - UNDER_FLOOR_FT
                }) {
                    into = Some(j);
                    break;
                }
                if pair_at(l, p).is_some() || drain_at(&sp.mep.runs, l, p).is_some() {
                    low = l;
                } else {
                    break;
                }
            }
        }
        if let Some(j) = into {
            // Joined to the stack under it: that stack goes on up to this one's top.
            let Some(l_j) = sp.mep.runs.get(j).and_then(|x| idx(&x.level)).and_then(|k| levels.get(k)) else { continue };
            let e_j = l_j.elevation;
            if let Some(x) = sp.mep.runs.get_mut(j)
                && x.top_ft.is_some_and(|t| e_j + t < hi)
            {
                let design = x.top_ft.map(|t| format!("{:.2} ft", e_j + t)).unwrap_or_default();
                x.top_ft = Some(hi - e_j);
                vent_correction(
                    x,
                    "top",
                    design,
                    format!("{hi:.2} ft"),
                    format!("one stack with the vent stack over it at its place on {design_level}"),
                );
            }
            if let Some(g) = gone.get_mut(i) {
                *g = true;
            }
            if let Some(s) = stacks.iter_mut().find(|s| s.0 == j) {
                s.4 = s.4.max(hi);
            }
            merged += 1;
            continue;
        }
        let Some(ls) = levels.get(low) else { continue };
        let at = [p.x + ls.anchor.x, p.y + ls.anchor.y];
        let mut new_lo = lo;
        let mut how: Vec<String> = Vec::new();
        if low < bs {
            down += 1;
            down_ft += lo - ls.elevation;
            new_lo = ls.elevation;
            how.push(format!("carried down to {} by the drainage it vents ({})", ls.name, vs.down_basis));
        }
        // Its base: the drainage stack it vents, else the storey's drain at its place.
        let size = run.size_in[0].max(0.0);
        let mut arm_to: Option<([f64; 2], f64, String)> = None;
        if on_floor {
            if let Some((q, d_lo, _, d_size)) = pair_at(low, p) {
                let below = if low == 0 {
                    ls.elevation - r.below_slab_invert_in.max(0.0) / 12.0
                } else {
                    ls.elevation - (r.in_floor_top_in.max(0.0) + d_size.max(0.0)) / 12.0
                };
                // Never under the foot of a drainage stack that ends in the floor (an offset's).
                let z = if d_lo < ls.elevation - FLOOR_EPS_FT { below.max(d_lo) } else { below };
                new_lo = z;
                let where_ = if low == 0 { "under the slab" } else { "in the floor under it" };
                how.push(format!("{VENT_BASE} into the drainage stack it vents below its lowest branch, {where_} ({})", vs.base_basis));
                arm_to = Some(([q.x + ls.anchor.x, q.y + ls.anchor.y], z, "the drainage stack it vents".into()));
                on_stack += 1;
            } else if let Some((_, q, zc)) = drain_at(&sp.mep.runs, low, p) {
                new_lo = ls.elevation + zc;
                how.push(format!("{VENT_BASE} into the drain at its foot ({})", vs.base_basis));
                arm_to = Some((q, new_lo, "the drain at its foot".into()));
                on_drain += 1;
            } else {
                to_branch += 1;
            }
        } else {
            kept += 1;
        }
        // Up through the roof, but for one ending on a lower storey at a vent run there.
        let mut new_hi = hi;
        if let Some(roof) = roof
            && hi < roof - FLOOR_EPS_FT
        {
            let ts = storey_at(&levels, hi - FLOOR_EPS_FT).unwrap_or(bs);
            let top_storey = ts + 1 >= levels.len();
            let header = !top_storey
                && levels.get(ts).is_some_and(|l| {
                    let at_top = [p.x + l.anchor.x, p.y + l.anchor.y];
                    sp.mep.runs.iter().take(MAX_ITEMS).any(|x| {
                        vs.systems.contains(&x.system)
                            && x.top_ft.is_none()
                            && x.points.len() >= 2
                            && same_floor(&x.level, &l.name)
                            && nearest_on_run(x, at_top, upf).is_some_and(|(d, _, z)| d <= join && (l.elevation + z - hi).abs() <= 1.0)
                    })
                });
            if header {
                at_runs += 1;
            } else {
                new_hi = roof + vs.through_roof_in.max(0.0) / 12.0;
                roofed += 1;
                roof_ft += new_hi - hi;
                how.push(format!("up through the roof ({})", vs.roof_basis));
            }
        }
        let Some(run) = sp.mep.runs.get_mut(i) else { continue };
        if low < bs || (new_lo - lo).abs() > FLOOR_EPS_FT || (new_hi - hi).abs() > FLOOR_EPS_FT {
            // It stays filed under the storey whose plan draws it (its place there; the storeys
            // it passes carry it onto theirs, as a riser down does), its span from it.
            let e_own = idx(&run.level).and_then(|k| levels.get(k)).map_or(ls.elevation, |l| l.elevation);
            run.bottoms_ft = vec![new_lo - e_own];
            run.top_ft = Some(new_hi - e_own);
            if !how.is_empty() {
                run.height_source = format!("{} ({})", run.height_source, how.join("; "));
            }
            let reason = how.join("; ");
            if (new_lo - design_lo).abs() > FLOOR_EPS_FT {
                vent_correction(
                    run,
                    "bottom",
                    format!("{design_lo:.2} ft (on the {design_level} floor)"),
                    format!("{new_lo:.2} ft ({})", ls.name),
                    reason.clone(),
                );
            }
            if (new_hi - design_hi).abs() > FLOOR_EPS_FT {
                vent_correction(run, "top", format!("{design_hi:.2} ft"), format!("{new_hi:.2} ft"), reason);
            }
            *by_storey.entry(ls.name.clone()).or_default() += 1;
        }
        if let Some(s) = stacks.get_mut(k) {
            (s.3, s.4) = (new_lo, new_hi);
        }
        if let Some((q, z, what)) = arm_to
            && (q[0] - at[0]).hypot(q[1] - at[1]) > inch
        {
            let template = run.clone();
            let mut arm = leg_run(&template, &ls.name, vec![at, q], size, z - ls.elevation - size / 24.0, None);
            arm.height_source = format!("{VENT_BASE_ARM}: into {what} below its lowest branch)");
            arm.storey_points.clear();
            arm.corrections.clear();
            super::provenance::set_run(&mut arm, cadaddy_walk3d::Made::Inferred, vs.base_basis.clone());
            laid.push(arm);
        }
    }
    let mut k = 0;
    sp.mep.runs.retain(|_| {
        let keep = !gone.get(k).copied().unwrap_or(false);
        k += 1;
        keep
    });
    let arms = laid.len();
    sp.mep.runs.extend(laid);
    json!({
        "stacks": stacks.len() - merged, "carried_down": down, "carried_down_ft": (down_ft * 10.0).round() / 10.0,
        "joined_to_stack_below": merged, "base_on_drainage_stack": on_stack, "base_on_drain": on_drain,
        "base_arms": arms, "base_at_branch_pending": to_branch, "riser_from_run_kept": kept,
        "through_roof": roofed, "through_roof_ft": (roof_ft * 10.0).round() / 10.0, "ending_at_vent_run": at_runs,
        "by_storey": by_storey,
    })
}

/// After the fixture legs ([`fixture_legs`]): each vent stack [`vent_stacks`] could start at no
/// drain starts at its lowest vent branch (a fixture's vent arm joining it), its design base kept
/// beside it; one with no branch either is an open end, counted and listed (an error to correct).
/// Every vent stack's branches by storey: how many fixture vents join it on each.
pub(crate) fn vent_stack_bases(sp: &mut BuildingSpec, same_floor: &dyn Fn(&str, &str) -> bool) -> Value {
    let r = rules();
    let vs = &r.vent_stacks;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let (levels, _) = vent_storeys(sp);
    let idx = |name: &str| levels.iter().position(|l| same_floor(&l.name, name));
    let near = upf / 12.0;
    // The vent arms laid to a riser: (storey, end on its plan, centre height absolute).
    let arms: Vec<(usize, [f64; 2], f64)> = sp
        .mep
        .runs
        .iter()
        .take(MAX_ITEMS)
        .filter(|x| vs.systems.contains(&x.system) && x.top_ft.is_none() && x.points.len() == 2 && x.height_source.starts_with(ARM_SOURCE))
        .filter_map(|x| {
            let k = idx(&x.level)?;
            let e = levels.get(k)?.elevation;
            Some((k, *x.points.last()?, e + x.bottoms_ft.first().copied().unwrap_or(0.0) + x.size_in[0].max(0.0) / 24.0))
        })
        .collect();
    let (mut based, mut open) = (0usize, 0usize);
    let mut open_listed: Vec<String> = Vec::new();
    let mut branches: BTreeMap<String, usize> = BTreeMap::new();
    let mut per_stack: Vec<usize> = Vec::new();
    for x in sp.mep.runs.iter_mut().take(MAX_ITEMS) {
        if !is_stack_of(&vs.systems, x) {
            continue;
        }
        let Some(k) = idx(&x.level) else { continue };
        let Some(l) = levels.get(k) else { continue };
        let (Some(p), Some(top)) = (x.points.first().copied(), x.top_ft) else { continue };
        let lo = x.bottoms_ft.first().copied().unwrap_or(0.0);
        let (lo_abs, hi_abs) = (l.elevation + lo.min(top), l.elevation + lo.max(top));
        // Its branches: the vent arms ending at it on each storey it passes.
        let mut lowest: Option<f64> = None;
        let mut n = 0usize;
        for (s, end, z) in &arms {
            let Some(ls) = levels.get(*s) else { continue };
            let here = x.storey_points.get(&ls.name).copied().unwrap_or([p[0] - l.anchor.x + ls.anchor.x, p[1] - l.anchor.y + ls.anchor.y]);
            if (end[0] - here[0]).hypot(end[1] - here[1]) <= near && *z >= lo_abs - 0.5 && *z <= hi_abs + 0.5 {
                *branches.entry(ls.name.clone()).or_default() += 1;
                n += 1;
                lowest = Some(lowest.map_or(*z, |m: f64| m.min(*z)));
            }
        }
        per_stack.push(n);
        // Started at a drain already, or a riser from a run over its storey's floor.
        let floor = storey_at(&levels, lo_abs).and_then(|s| levels.get(s)).map_or(l.elevation, |s| s.elevation);
        if x.height_source.contains(VENT_BASE) || lo_abs - floor > 1.0 {
            continue;
        }
        match lowest {
            Some(z) => {
                if (z - lo_abs).abs() > FLOOR_EPS_FT && z < hi_abs {
                    let design = format!("{lo_abs:.2} ft (on the {} floor)", l.name);
                    x.bottoms_ft = vec![z - l.elevation];
                    vent_correction(x, "bottom", design, format!("{z:.2} ft"), format!("started at its lowest vent branch ({})", vs.branch_basis));
                }
                x.height_source = format!("{} ({VENT_BASE} at its lowest vent branch, {})", x.height_source, vs.branch_basis);
                based += 1;
            }
            None => {
                open += 1;
                if open_listed.len() < MAX_UNSERVED_LISTED {
                    open_listed.push(format!(
                        "{} at {:.1},{:.1} ft: no drain at its foot and no vent branch joins it",
                        l.name,
                        p[0] / upf,
                        p[1] / upf
                    ));
                }
            }
        }
    }
    json!({
        "stacks": per_stack.len(), "base_at_branch": based, "open_ends": open, "open_listed": open_listed,
        "branches_by_storey": branches, "stacks_with_no_branch": per_stack.iter().filter(|n| **n == 0).count(),
        "basis": vs.branch_basis,
    })
}

/// How [`fall_to_outlets`] says which way a run falls, after its fall per foot, and then the
/// fall's basis (the documents' note or the code).
const FALLS_TOWARD: &str = " in/ft toward ";
const FALLS_BASIS: &str = "; slope basis: ";

/// Most drains of one storey and service [`fall_to_outlets`] joins into networks (each pair is
/// compared), and the most fall constraints one run takes.
const MAX_NETWORK_DRAINS: usize = 6_000;
const MAX_JOINS_PER_RUN: usize = 500;

/// A run's heights that another step already made fall along it (the underground plan's sloped
/// slab drains, the site services' gravity lines): a drain that empties into it, not one to lay.
fn falls_fixed(run: &cadaddy_walk3d::MepRun) -> bool {
    bottoms_carry_fall(run) || (run.height_source.contains(FALLS_MARK) && !run.height_source.contains(FALLS_TOWARD))
}

/// The nearest point to `p` on a path (`cum`: the length to each of its points): distance, the
/// point, and its length along the path.
fn on_path(pts: &[[f64; 2]], cum: &[f64], p: [f64; 2]) -> (f64, [f64; 2], f64) {
    let mut best = (f64::INFINITY, p, 0.0);
    for (k, w) in pts.windows(2).enumerate() {
        let (d, q, u) = super::waterfill::to_segment(p, w[0], w[1]);
        if d < best.0 {
            let l = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
            best = (d, q, cum.get(k).copied().unwrap_or(0.0) + u * l);
        }
    }
    best
}

/// The lengths along a path to each of its points.
fn cum_lengths(pts: &[[f64; 2]]) -> Vec<f64> {
    let mut out = Vec::with_capacity(pts.len());
    let mut acc = 0.0;
    out.push(0.0);
    for w in pts.windows(2) {
        acc += (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        out.push(acc);
    }
    out
}

/// Every gravity drain falls toward its outlet (Q6760): each storey's horizontal gravity runs of
/// one service (sanitary, storm, condensate) joined where an end comes within the rules data's
/// `join_ft` of another's path are a network; its outlets are the ends at a stack or riser of the
/// service that goes on below them (a lowest-floor stack carried on below the slab too) and the
/// ends on a drain whose fall another step laid ([`falls_fixed`]); a network with none falls
/// toward the free end of its largest pipe farthest from what flows into it (a stack standing on
/// it, a unit whose condensate it drains: rules data `upstream_equipment_kinds`), said so. Each
/// run is turned to run from its upstream end to its outlet end, and its bottoms laid from its
/// upstream end falling at its slope, never above the height it had, and low enough that every
/// drain emptying into it arrives at or above its invert there (a branch's invert, not under the
/// main's). Each run's height source says its fall, toward what and on what basis. Then the
/// runs whose lowest point is under the ceiling of the storey below (above grade) are counted.
/// What was done.
pub(crate) fn fall_to_outlets(sp: &mut BuildingSpec, same_floor: &dyn Fn(&str, &str) -> bool, slopes: &DrainSlopes) -> Value {
    let r = rules();
    let g = gravity();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let join = g.join_ft.max(0.0) * upf;
    let eq_reach = g.equipment_reach_ft.max(0.0) * upf;
    let services = gravity_services(&r, sp);
    let levels = storey_anchors(sp);
    let storey_of = |level: &str| levels.iter().position(|(n, ..)| same_floor(n, level));
    // Each storey above the lowest: how deep the floor/ceiling assembly under its floor is.
    let floor_space: Vec<Option<f64>> = {
        let st = storeys(sp);
        levels
            .iter()
            .map(|(name, ..)| {
                let i = st.iter().position(|l| l.name == *name)?;
                let (below, l) = (st.get(i.checked_sub(1)?)?, st.get(i)?);
                let d = l.elevation_ft - (below.elevation_ft + below.ceiling_ft);
                (d.is_finite() && d > 0.0).then_some(d)
            })
            .collect()
    };
    // The members by storey (its index; none: the level's own name) and service; the drains whose
    // fall is laid already, the same way.
    type Key = (Option<usize>, String, String);
    let mut groups: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
    let mut fixed: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
    for (i, run) in sp.mep.runs.iter().enumerate().take(MAX_ITEMS) {
        if run.top_ft.is_some() || run.points.len() < 2 || !run.points.iter().flatten().all(|c| c.is_finite()) {
            continue;
        }
        let Some(svc) = services.get(&run.system) else { continue };
        let st = storey_of(&run.level);
        let key = (st, if st.is_none() { run.level.clone() } else { String::new() }, svc.clone());
        if falls_fixed(run) {
            fixed.entry(key).or_default().push(i);
        } else {
            groups.entry(key).or_default().push(i);
        }
    }
    // The units a condensate drain falls away from, by storey.
    let units: Vec<(Option<usize>, [f64; 2], [f64; 2])> = sp
        .mep
        .equipment
        .iter()
        .take(MAX_ITEMS)
        .filter(|e| g.upstream_equipment_kinds.iter().any(|k| k.eq_ignore_ascii_case(e.kind.trim())))
        .map(|e| (storey_of(&e.level), e.min, e.max))
        .collect();
    let (mut runs_n, mut reversed, mut lowered, mut no_way, mut below_ceiling) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut lowered_most = 0.0_f64;
    let mut outlets: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_service: BTreeMap<String, usize> = BTreeMap::new();
    let mut below_listed: Vec<String> = Vec::new();
    for ((st, own_level, svc), members) in &groups {
        let members: Vec<usize> = members.iter().copied().take(MAX_NETWORK_DRAINS).collect();
        let n = members.len();
        let run_of = |m: usize| members.get(m).and_then(|&i| sp.mep.runs.get(i));
        let pts: Vec<Vec<[f64; 2]>> = (0..n).map(|m| run_of(m).map(|x| x.points.clone()).unwrap_or_default()).collect();
        let cum: Vec<Vec<f64>> = pts.iter().map(|p| cum_lengths(p)).collect();
        let len = |m: usize| cum.get(m).and_then(|c| c.last()).copied().unwrap_or(0.0);
        let end_pt = |m: usize, e: usize| pts.get(m).and_then(|p| if e == 0 { p.first() } else { p.last() }).copied();
        // Each run's bounds grown by the reach, for the pairs worth comparing.
        let bounds: Vec<[f64; 4]> = pts
            .iter()
            .map(|p| {
                let (mut b0, mut b1) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                for q in p {
                    b0 = [b0[0].min(q[0]), b0[1].min(q[1])];
                    b1 = [b1[0].max(q[0]), b1[1].max(q[1])];
                }
                [b0[0] - join, b0[1] - join, b1[0] + join, b1[1] + join]
            })
            .collect();
        let near = |b: &[f64; 4], p: [f64; 2]| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3];
        // Where an end of one run is on another's path: (run, its end, the other, the point on
        // the other, the length along the other to it).
        let mut contacts: Vec<(usize, usize, usize, [f64; 2], f64)> = Vec::new();
        for a in 0..n {
            for e in 0..2 {
                let Some(p) = end_pt(a, e) else { continue };
                for b in (0..n).filter(|b| *b != a) {
                    if !bounds.get(b).is_some_and(|bb| near(bb, p)) {
                        continue;
                    }
                    let (Some(pb), Some(cb)) = (pts.get(b), cum.get(b)) else { continue };
                    let (d, q, s) = on_path(pb, cb, p);
                    if d <= join {
                        contacts.push((a, e, b, q, s));
                    }
                }
            }
        }
        // The stacks and risers of the service on the storey (not a fixture's leg: it empties
        // into the drain), and the drains whose fall is laid already.
        let storey_name = st.and_then(|i| levels.get(i)).map(|(nm, ..)| nm.clone());
        let risers: Vec<(usize, [f64; 2], f64, f64)> = match &storey_name {
            Some(name) => storey_risers(sp, &levels, name, same_floor),
            None => sp
                .mep
                .runs
                .iter()
                .enumerate()
                .take(MAX_ITEMS)
                .filter(|(_, x)| x.level == *own_level && x.top_ft.is_some() && x.points.len() == 1)
                .filter_map(|(i, x)| Some((i, *x.points.first()?, x.bottoms_ft.first().copied().unwrap_or(0.0), x.top_ft.unwrap_or(0.0))))
                .collect(),
        }
        .into_iter()
        .filter(|(i, ..)| sp.mep.runs.get(*i).is_some_and(|x| services.get(&x.system) == Some(svc) && !x.height_source.starts_with(LEG_SOURCE)))
        .collect();
        let receivers: Vec<(Vec<[f64; 2]>, Vec<f64>)> = fixed
            .get(&(*st, own_level.clone(), svc.clone()))
            .into_iter()
            .flatten()
            .filter_map(|&i| sp.mep.runs.get(i))
            .map(|x| (x.points.clone(), cum_lengths(&x.points)))
            .collect();
        // Each end: an outlet (a riser going on below it, a laid drain), an inlet's place (a
        // riser standing on it), or neither.
        let end_z = |m: usize, e: usize| -> f64 {
            let Some(x) = run_of(m) else { return 0.0 };
            if e == 0 {
                return x.bottoms_ft.first().copied().unwrap_or(0.0);
            }
            let k = x.points.len().saturating_sub(2);
            let l = pts.get(m).and_then(|p| Some((*p.get(k)?, *p.get(k + 1)?))).map_or(0.0, |(a, b)| (b[0] - a[0]).hypot(b[1] - a[1]));
            x.bottoms_ft.get(k).or(x.bottoms_ft.last()).copied().unwrap_or(0.0) - segment_fall_ft(x, l, upf)
        };
        let mut outlet_of: Vec<[Option<&'static str>; 2]> = vec![[None, None]; n];
        let mut inlets: Vec<[f64; 2]> = Vec::new();
        for m in 0..n {
            for e in 0..2 {
                let Some(p) = end_pt(m, e) else { continue };
                let z = end_z(m, e);
                for &(i, rp, lo, _) in &risers {
                    if (rp[0] - p[0]).hypot(rp[1] - p[1]) > join {
                        continue;
                    }
                    let below = lo < z - 1.0 / 12.0 || sp.mep.runs.get(i).is_some_and(|x| x.height_source.contains(STACK_GOES_BELOW));
                    if below {
                        if let Some(o) = outlet_of.get_mut(m).and_then(|o| o.get_mut(e)) {
                            *o = Some("stack or riser");
                        }
                    } else {
                        inlets.push(rp);
                    }
                }
                if outlet_of.get(m).and_then(|o| o.get(e)).copied().flatten().is_none()
                    && receivers.iter().any(|(rp, rc)| on_path(rp, rc, p).0 <= join)
                    && let Some(o) = outlet_of.get_mut(m).and_then(|o| o.get_mut(e))
                {
                    *o = Some("drain laid already");
                }
            }
        }
        for (ust, lo, hi) in &units {
            if ust == st || (st.is_none() && ust.is_none()) {
                inlets.push([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]);
            }
        }
        let at_unit = |p: [f64; 2]| {
            units.iter().filter(|(ust, ..)| ust == st).any(|(_, lo, hi)| {
                let dx = (lo[0].min(hi[0]) - p[0]).max(p[0] - lo[0].max(hi[0])).max(0.0);
                let dy = (lo[1].min(hi[1]) - p[1]).max(p[1] - lo[1].max(hi[1])).max(0.0);
                dx.hypot(dy) <= eq_reach
            })
        };
        // The networks.
        let mut parent: Vec<usize> = (0..n).collect();
        fn root(p: &mut [usize], mut i: usize) -> usize {
            let mut steps = 0usize;
            while let Some(&q) = p.get(i) {
                if q == i || steps > p.len() {
                    break;
                }
                let up = p.get(q).copied().unwrap_or(q);
                if let Some(x) = p.get_mut(i) {
                    *x = up;
                }
                i = q;
                steps += 1;
            }
            i
        }
        for &(a, _, b, ..) in &contacts {
            let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
            if let Some(v) = parent.get_mut(ra) {
                *v = rb;
            }
        }
        let comp: Vec<usize> = (0..n).map(|m| root(&mut parent, m)).collect();
        // A network with no outlet: the free end (on no other run, at no unit) of its largest
        // pipe farthest from what flows into it.
        let free = |m: usize, e: usize| !contacts.iter().any(|c| c.0 == m && c.1 == e) && end_pt(m, e).is_some_and(|p| !at_unit(p));
        let mut assumed: Vec<(usize, usize)> = Vec::new();
        let comps: BTreeSet<usize> = comp.iter().copied().collect();
        for c in comps {
            let mine: Vec<usize> = (0..n).filter(|m| comp.get(*m) == Some(&c)).collect();
            if mine.iter().any(|&m| outlet_of.get(m).is_some_and(|o| o.iter().any(Option::is_some))) {
                continue;
            }
            let size = |m: usize| run_of(m).map_or(0.0, |x| x.size_in[0]);
            let biggest = mine.iter().map(|&m| size(m)).fold(0.0_f64, f64::max);
            let far = |p: [f64; 2]| inlets.iter().map(|q| (q[0] - p[0]).hypot(q[1] - p[1])).fold(f64::INFINITY, f64::min);
            let pick =
                mine.iter().filter(|&&m| size(m) + 1e-9 >= biggest).flat_map(|&m| [(m, 1usize), (m, 0usize)]).filter(|&(m, e)| free(m, e)).max_by(
                    |a, b| {
                        let (fa, fb) = (end_pt(a.0, a.1).map_or(0.0, far), end_pt(b.0, b.1).map_or(0.0, far));
                        let (fa, fb) = (if fa.is_finite() { fa } else { 0.0 }, if fb.is_finite() { fb } else { 0.0 });
                        fa.total_cmp(&fb).then(b.0.cmp(&a.0)).then(a.1.cmp(&b.1))
                    },
                );
            match pick {
                Some(p) => assumed.push(p),
                None => no_way += mine.len(),
            }
        }
        // Each run's outlet end, from the outlets up the networks: (end, the run it empties into
        // and the point on that run's path).
        let mut down: Vec<Option<usize>> = vec![None; n];
        let mut into: Vec<Option<(usize, [f64; 2])>> = vec![None; n];
        let mut order: Vec<usize> = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        let mut kind_of: Vec<&'static str> = vec!["none found"; n];
        for m in 0..n {
            for e in [1usize, 0] {
                if down.get(m).copied().flatten().is_none()
                    && let Some(k) = outlet_of.get(m).and_then(|o| o.get(e)).copied().flatten()
                {
                    if let Some(d) = down.get_mut(m) {
                        *d = Some(e);
                    }
                    if let Some(x) = kind_of.get_mut(m) {
                        *x = k;
                    }
                    queue.push_back(m);
                }
            }
        }
        for &(m, e) in &assumed {
            if down.get(m).copied().flatten().is_none() {
                if let Some(d) = down.get_mut(m) {
                    *d = Some(e);
                }
                if let Some(x) = kind_of.get_mut(m) {
                    *x = "assumed";
                }
                queue.push_back(m);
            }
        }
        while let Some(p) = queue.pop_front() {
            order.push(p);
            let pd = down.get(p).copied().flatten().unwrap_or(1);
            let pk = kind_of.get(p).copied().unwrap_or("none found");
            for &(a, e, b, q, s) in &contacts {
                // An end of another run on this one: that run empties into it there.
                if b == p && down.get(a).copied().flatten().is_none() {
                    if let Some(d) = down.get_mut(a) {
                        *d = Some(e);
                    }
                    if let Some(x) = into.get_mut(a) {
                        *x = Some((p, q));
                    }
                    if let Some(x) = kind_of.get_mut(a) {
                        *x = pk;
                    }
                    queue.push_back(a);
                }
                // This one's upstream end on another's path: that run empties into it at its end,
                // falling to it from its nearer end.
                if a == p && e != pd && down.get(b).copied().flatten().is_none() {
                    let half = len(b) / 2.0;
                    if let Some(d) = down.get_mut(b) {
                        *d = Some(if s <= half { 0 } else { 1 });
                    }
                    if let (Some(x), Some(at)) = (into.get_mut(b), end_pt(p, e)) {
                        *x = Some((p, at));
                    }
                    if let Some(x) = kind_of.get_mut(b) {
                        *x = pk;
                    }
                    queue.push_back(b);
                }
            }
        }
        // Turned to fall from first to last point; then laid from the upstream runs down.
        let mut new_pts: Vec<Vec<[f64; 2]>> = pts.clone();
        let mut new_b: Vec<Vec<f64>> = (0..n).map(|m| run_of(m).map(|x| x.bottoms_ft.clone()).unwrap_or_default()).collect();
        for m in 0..n {
            if down.get(m).copied().flatten() == Some(0) {
                if let Some(p) = new_pts.get_mut(m) {
                    p.reverse();
                }
                if let Some(b) = new_b.get_mut(m) {
                    b.reverse();
                }
                reversed += 1;
            }
        }
        let new_cum: Vec<Vec<f64>> = new_pts.iter().map(|p| cum_lengths(p)).collect();
        // What empties into each run: (length along it, the invert it arrives at).
        let mut joins: Vec<Vec<(f64, f64)>> = vec![Vec::new(); n];
        let laid_order: Vec<usize> = order.iter().rev().copied().chain((0..n).filter(|m| !order.contains(m))).collect();
        for m in laid_order {
            let Some(x) = run_of(m) else { continue };
            let s = if x.slope_in_per_ft.is_finite() && x.slope_in_per_ft > 0.0 {
                x.slope_in_per_ft
            } else {
                slopes.fall(svc, x.size_in[0]).map_or(0.0, |f| f.in_per_ft)
            };
            let (Some(p), Some(c), Some(b)) = (new_pts.get(m), new_cum.get(m), new_b.get_mut(m)) else { continue };
            let seg_fall = |k: usize| -> f64 {
                let l = c.get(k + 1).copied().unwrap_or(0.0) - c.get(k).copied().unwrap_or(0.0);
                s / 12.0 * l / upf
            };
            let before = b.iter().copied().fold(f64::INFINITY, f64::min);
            let first_top = b.first().copied().unwrap_or(0.0);
            if b.len() + 1 != p.len() {
                *b = vec![first_top; p.len().saturating_sub(1).max(1)];
            }
            for k in 1..b.len() {
                let up = b.get(k - 1).copied().unwrap_or(0.0) - seg_fall(k - 1);
                if let Some(v) = b.get_mut(k) {
                    *v = v.min(up);
                }
            }
            let mut js = joins.get(m).cloned().unwrap_or_default();
            js.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (at, inv) in js.into_iter().take(MAX_JOINS_PER_RUN) {
                let k = c.windows(2).position(|w| at <= w[1] + 1e-9).unwrap_or(0).min(b.len().saturating_sub(1));
                let here = b.get(k).copied().unwrap_or(0.0) - s / 12.0 * (at - c.get(k).copied().unwrap_or(0.0)).max(0.0) / upf;
                if here > inv + 1e-9 {
                    if let Some(v) = b.get_mut(k) {
                        *v -= here - inv;
                    }
                    for j in k + 1..b.len() {
                        let up = b.get(j - 1).copied().unwrap_or(0.0) - seg_fall(j - 1);
                        if let Some(v) = b.get_mut(j) {
                            *v = v.min(up);
                        }
                    }
                }
            }
            let last = b.len().saturating_sub(1);
            let out = b.get(last).copied().unwrap_or(0.0) - seg_fall(last);
            let after = b.iter().copied().fold(f64::INFINITY, f64::min);
            if after < before - 1e-6 && first_top - b.first().copied().unwrap_or(first_top) > 1e-6 {
                lowered += 1;
                lowered_most = lowered_most.max(first_top - b.first().copied().unwrap_or(first_top));
            }
            if let Some((t, at)) = into.get(m).copied().flatten()
                && let (Some(tp), Some(tc)) = (new_pts.get(t), new_cum.get(t))
            {
                let (_, _, s_at) = on_path(tp, tc, at);
                if let Some(j) = joins.get_mut(t) {
                    j.push((s_at, out));
                }
            }
        }
        // Back into the spec.
        for m in 0..n {
            let Some(&i) = members.get(m) else { continue };
            // The fall's basis: the documents' or the code's that gave this fall; else the one
            // an earlier pass said (a later pass knows no notes).
            let s_basis = sp.mep.runs.get(i).map_or_else(String::new, |x| {
                let said = x.height_source.split_once(FALLS_BASIS).map(|(_, b)| b.to_string());
                match slopes.fall(svc, x.size_in[0]) {
                    Some(f) if (f.in_per_ft - x.slope_in_per_ft).abs() < 1e-9 && (said.is_none() || !slopes.notes.is_empty()) => f.basis,
                    _ => said.unwrap_or_else(|| "the fall it was laid at".to_string()),
                }
            });
            let kind = kind_of.get(m).copied().unwrap_or("none found");
            let (Some(p), Some(b)) = (new_pts.get(m).cloned(), new_b.get(m).cloned()) else { continue };
            let Some(x) = sp.mep.runs.get_mut(i) else { continue };
            x.points = p;
            x.bottoms_ft = b;
            if !(x.slope_in_per_ft.is_finite() && x.slope_in_per_ft > 0.0) {
                x.slope_in_per_ft = slopes.fall(svc, x.size_in[0]).map_or(0.0, |f| f.in_per_ft);
            }
            if let Some(k) = x.height_source.find(FALLS_MARK) {
                x.height_source.truncate(k);
            }
            let toward = match kind {
                "assumed" => format!("the free end of its network's largest pipe ({})", g.outlet_basis),
                "none found" => "its last drawn point (no outlet found)".to_string(),
                k => format!("its outlet: a {k} ({})", g.outlet_basis),
            };
            x.height_source = format!("{}{FALLS_MARK}{}{FALLS_TOWARD}{toward}{FALLS_BASIS}{s_basis}", x.height_source, x.slope_in_per_ft);
            runs_n += 1;
            *outlets.entry(kind).or_default() += 1;
            *by_service.entry(svc.clone()).or_default() += 1;
            // Above grade: under the ceiling of the storey below?
            if let Some(depth) = st.and_then(|i| floor_space.get(i)).copied().flatten() {
                let lowest = x.bottoms_ft.iter().copied().fold(f64::INFINITY, f64::min);
                if lowest < -depth - 1e-6 {
                    below_ceiling += 1;
                    if below_listed.len() < MAX_UNSERVED_LISTED {
                        below_listed.push(format!(
                            "{} {} {:.0}\" run: {:.1} in under the ceiling below",
                            x.level,
                            x.system,
                            x.size_in[0],
                            (-depth - lowest) * 12.0
                        ));
                    }
                }
            }
        }
    }
    json!({
        "runs": runs_n, "by_service": by_service, "outlets": outlets, "reversed": reversed,
        "lowered": lowered, "lowered_most_in": (lowered_most * 12.0 * 10.0).round() / 10.0,
        "no_outlet": no_way, "under_the_ceiling_below": below_ceiling, "under_the_ceiling_below_listed": below_listed,
        "join_basis": g.join_basis,
    })
}

/// The last pass over the gravity drains before the model is built (Q6760): a gravity run no
/// step has given a fall yet (one laid after the job's drainage step: the underground plan's)
/// takes the code's least fall (the documents' falls were set by that step), then every network
/// falls toward its outlet again ([`fall_to_outlets`]) after what later steps moved (the gear's
/// dedicated space, re-routed arms); a rerun changes nothing. Whether a run changed, and what
/// was done.
pub(crate) fn settle_falls(sp: &mut BuildingSpec, same_floor: &dyn Fn(&str, &str) -> bool) -> (bool, Value) {
    let r = rules();
    let services = gravity_services(&r, sp);
    if services.is_empty() {
        return (false, json!({"runs": 0}));
    }
    let slopes = DrainSlopes::default();
    let shape = |sp: &BuildingSpec| -> Vec<(Vec<[f64; 2]>, Vec<f64>, f64, String)> {
        sp.mep
            .runs
            .iter()
            .take(MAX_ITEMS)
            .filter(|x| services.contains_key(&x.system))
            .map(|x| (x.points.clone(), x.bottoms_ft.clone(), x.slope_in_per_ft, x.height_source.clone()))
            .collect()
    };
    let before = shape(sp);
    let mut given = 0usize;
    for run in sp.mep.runs.iter_mut().take(MAX_ITEMS) {
        if run.top_ft.is_some() || (run.slope_in_per_ft.is_finite() && run.slope_in_per_ft > 0.0) {
            continue;
        }
        if let Some(f) = services.get(&run.system).and_then(|svc| slopes.fall(svc, run.size_in[0]))
            && set_fall(run, &f)
        {
            given += 1;
        }
    }
    let mut out = fall_to_outlets(sp, same_floor, &slopes);
    out["given_a_fall"] = json!(given);
    (shape(sp) != before, out)
}

/// The last `n_new` runs of `sp` (laid after the model was built: the underground plan's, the
/// site's) settled with the rest of the spec ([`settle_falls`]), only their own falls taken (what
/// is built already stays as built). `None`: none of them drains by gravity.
pub(crate) fn settle_new_falls(sp: &mut BuildingSpec, n_new: usize, same_floor: &dyn Fn(&str, &str) -> bool) -> Option<Vec<cadaddy_walk3d::MepRun>> {
    let r = rules();
    let services = gravity_services(&r, sp);
    let first = sp.mep.runs.len().checked_sub(n_new)?;
    if !sp.mep.runs.get(first..)?.iter().any(|x| services.contains_key(&x.system) && x.top_ft.is_none()) {
        return None;
    }
    let mut trial = sp.clone();
    settle_falls(&mut trial, same_floor);
    let settled: Vec<cadaddy_walk3d::MepRun> = trial.mep.runs.get(first..)?.to_vec();
    if settled.len() != n_new {
        return None;
    }
    sp.mep.runs.truncate(first);
    sp.mep.runs.extend(settled.iter().cloned());
    Some(settled)
}

/// The gravity pipes' falls against what they need (the CHECK of Q6760): each horizontal
/// gravity run (by what it carries) whose fall per foot is under its documents' or code's
/// ([`DrainSlopes::fall`]), and each that rises along its flow. Runs whose heights carry their
/// fall piece by piece are measured from their heights.
pub(crate) fn slope_check(sp: &BuildingSpec, slopes: &DrainSlopes) -> Value {
    let r = rules();
    let services = gravity_services(&r, sp);
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let (mut n, mut flat, mut rising) = (0usize, 0usize, 0usize);
    let mut listed: Vec<String> = Vec::new();
    let mut by: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for run in sp.mep.runs.iter().take(MAX_ITEMS) {
        if run.top_ft.is_some() || run.points.len() < 2 {
            continue;
        }
        let Some(svc) = services.get(&run.system) else { continue };
        let Some(f) = slopes.fall(svc, run.size_in[0]) else { continue };
        n += 1;
        let cum = cum_lengths(&run.points);
        let len = cum.last().copied().unwrap_or(0.0);
        // The fall it is built with: from its heights where they carry it, else its slope.
        let s = if bottoms_carry_fall(run) {
            let (a, b) = (run.bottoms_ft.first().copied().unwrap_or(0.0), run.bottoms_ft.last().copied().unwrap_or(0.0));
            if len > 0.0 { (a - b).abs() * 12.0 / (len / upf) } else { 0.0 }
        } else {
            run.slope_in_per_ft
        };
        let e = by.entry(svc.clone()).or_default();
        e.0 += 1;
        if s + 1e-9 < f.in_per_ft {
            flat += 1;
            e.1 += 1;
            if listed.len() < MAX_UNSERVED_LISTED {
                listed.push(format!("{} {} {}\" run: {s} in/ft, needs {} ({})", run.level, run.system, run.size_in[0], f.in_per_ft, f.basis));
            }
        }
        if !bottoms_carry_fall(run) {
            let ends: Vec<(f64, f64)> = run
                .bottoms_ft
                .iter()
                .enumerate()
                .map(|(k, b)| (*b, b - segment_fall_ft(run, cum.get(k + 1).copied().unwrap_or(0.0) - cum.get(k).copied().unwrap_or(0.0), upf)))
                .collect();
            if ends.windows(2).any(|w| w[1].0 > w[0].1 + 1e-6) {
                rising += 1;
            }
        }
    }
    json!({
        "gravity_runs": n, "flatter_than_required": flat, "rising_along_flow": rising,
        "by_service": by.into_iter().map(|(k, (a, b))| (k, json!({"runs": a, "flatter": b}))).collect::<serde_json::Map<String, Value>>(),
        "listed": listed,
    })
}

/// A plumbing element of the model: handle, system, level, plan bounds, and whether it is a riser.
struct PipeEl {
    handle: Handle,
    system: String,
    level: String,
    b: Bounds2,
    riser: bool,
    /// What it is: drawn, or filled in where no plan draws it (`status:derived`, `status:inferred`).
    provenance: &'static str,
}

/// The lines (systems) a fixture takes, by the words of its schedule name (rules data `needs`).
fn needs<'a>(r: &'a Rules, words: &str) -> &'a [String] {
    let up = format!(" {} ", words.to_ascii_uppercase());
    // The first entry whose word the words hold, unless another's word they hold holds that one
    // (a FLOOR SINK is no SINK, Q6883).
    let hits: Vec<(String, &Need)> =
        r.needs.iter().flat_map(|n| n.words.iter().map(move |w| (w.to_ascii_uppercase(), n))).filter(|(w, _)| up.contains(w.as_str())).collect();
    let Some((first, mut pick)) = hits.first().map(|(w, n)| (w.clone(), *n)) else { return &[] };
    let mut word = first;
    while let Some((w, n)) = hits.iter().find(|(w, _)| w.len() > word.len() && w.contains(word.as_str())) {
        word.clone_from(w);
        pick = n;
    }
    pick.systems.as_slice()
}

/// The lines (systems) a fixture takes by the words of its tag and schedule row, and how far its
/// connection reaches (feet): rules data.
pub(crate) fn fixture_lines(words: &str) -> (Vec<String>, f64) {
    let r = rules();
    (needs(&r, words).to_vec(), r.connect_reach_ft)
}

/// The storeys above `level` a riser from `z0` to `z1` (drawing units) passes through (more than
/// a foot into each), and how far each one's plan is from `level`'s (their anchors).
fn storeys_passed(sp: &BuildingSpec, level: &str, z0: f64, z1: f64) -> Vec<(String, Vec2)> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let all = storeys(sp);
    let Some(own) = all.iter().find(|l| l.name == level).and_then(|l| anchor(l)) else { return Vec::new() };
    all.iter()
        .filter(|l| l.name != level && z1.is_finite() && z0.is_finite())
        .filter(|l| {
            let (lo, hi) = (l.elevation_ft * upf, (l.elevation_ft + l.height_ft) * upf);
            z0.max(lo) + upf < z1.min(hi)
        })
        .filter_map(|l| Some((l.name.clone(), anchor(l)? - own)))
        .collect()
}

fn bounds_dist(b: &Bounds2, p: Vec2) -> f64 {
    let dx = (b.min.x - p.x).max(0.0).max(p.x - b.max.x);
    let dy = (b.min.y - p.y).max(0.0).max(p.y - b.max.y);
    dx.hypot(dy)
}

/// Each plumbing fixture of the built model connected to the lines it takes (rules data `needs`:
/// a water closet its waste, vent and cold water): the nearest pipe or riser of each system on its
/// storey within the rules data's reach, its vent else the waste stack it drains to (a stack
/// vent). The fixture records each (`waste`, `vent`, `cold_water`, `hot_water`) and all of them in
/// `connects`, and each pipe the fixtures on it, so the plumbing is walked like the wiring
/// (`bim.chain`); a line it has none of within reach is listed in `unconnected`. The counts, and
/// the storeys whose drawn pipe of the rules data's `fixture_systems` (water, sanitary) got no
/// fixture at all (`fixtureless_levels`: level → system → about how many feet, risers through the
/// storey not counted).
pub(crate) fn connect(d: &mut Drawing, sp: &BuildingSpec) -> Value {
    let r = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let pipes_sys: Vec<&str> = sp.mep.systems.iter().filter(|s| s.kind == cadaddy_walk3d::MepKind::Pipe).map(|s| s.name.as_str()).collect();
    let mut pipes: Vec<PipeEl> = Vec::new();
    let mut fixtures: Vec<(Handle, String, Vec2, String, Option<Vec<String>>)> = Vec::new();
    // The built elements (the drawing also holds the prints' objects: many more).
    for e in d.model.iter().filter(|e| super::bimlook::made_tags(e).is_some()).take(MAX_ITEMS) {
        if let Some(sys) = super::bimlook::made_tag(e, key::SYSTEM).filter(|s| pipes_sys.contains(s))
            && super::bimlook::made_tag(e, key::KIND) == Some("pipe")
        {
            let Some(level) = super::bspec::made_level(e) else { continue };
            let Some((b, z0, z1)) = super::propfill::extent(d, e) else { continue };
            let riser = super::bimlook::made_tag(e, "part").is_some_and(|p| p.contains("riser")) || {
                let w = b.max - b.min;
                w.x.max(w.y) <= 1.5 * upf
            };
            let provenance = super::provenance::of_element(e).map_or(super::waterfill::DRAWN, |(m, _)| m.as_str());
            // On its storey's plan (as the model was before its levels were stacked).
            let off = super::bspec::stacked_by(e);
            let b = Bounds2 { min: b.min - off, max: b.max - off };
            // A stack is one riser from the lowest storey it serves (`continuous_risers`): it is on
            // each storey it passes through, at its place on that storey's plan.
            if riser {
                for (name, at) in storeys_passed(sp, &level, z0, z1) {
                    pipes.push(PipeEl {
                        handle: e.handle,
                        system: sys.to_string(),
                        level: name,
                        b: Bounds2 { min: b.min + at, max: b.max + at },
                        riser,
                        provenance,
                    });
                }
            }
            pipes.push(PipeEl { handle: e.handle, system: sys.to_string(), level, b, riser, provenance });
            continue;
        }
        let ps = props::read(&e.common.xdata);
        if ps.get(key::KIND).map(Prop::text).as_deref() != Some("plumbing_fixture") {
            continue;
        }
        let Some(level) = super::bspec::made_level(e) else { continue };
        let Some((b, ..)) = super::propfill::extent(d, e) else { continue };
        let off = super::bspec::stacked_by(e);
        let b = Bounds2 { min: b.min - off, max: b.max - off };
        let words =
            ["fixture", "type", key::DEVICE_TYPE, key::TYPE_MARK].iter().filter_map(|k| ps.get(k).map(Prop::text)).collect::<Vec<_>>().join(" ");
        // The lines its schedule row decided (Q6877), else its kind's.
        let services: Option<Vec<String>> =
            ps.get("services").map(|p| p.text().split_whitespace().map(str::to_string).collect::<Vec<_>>()).filter(|l| !l.is_empty());
        fixtures.push((e.handle, level, b.center(), words, services));
    }
    let reach = r.connect_reach_ft * upf;
    let cell = reach.max(1e-9);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(String, i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in pipes.iter().enumerate() {
        let (x0, y0) = key(p.b.min);
        let (x1, y1) = key(p.b.max);
        for x in x0..=x1.min(x0.saturating_add(64)) {
            for y in y0..=y1.min(y0.saturating_add(64)) {
                grid.entry((p.level.clone(), x, y)).or_default().push(i);
            }
        }
    }
    let nearest = |level: &str, at: Vec2, ok: &dyn Fn(&PipeEl) -> bool| -> Option<usize> {
        let (kx, ky) = key(at);
        let mut best: Option<(f64, usize)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &i in grid.get(&(level.to_string(), kx.saturating_add(dx), ky.saturating_add(dy))).into_iter().flatten() {
                    let Some(p) = pipes.get(i) else { continue };
                    if !ok(p) {
                        continue;
                    }
                    let d = bounds_dist(&p.b, at);
                    if d <= reach && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, i));
                    }
                }
            }
        }
        best.map(|(_, i)| i)
    };
    let mut on_pipe: HashMap<usize, Vec<Handle>> = HashMap::new();
    let mut whole = 0usize;
    // Of the whole, by the least documented pipe they are on: drawn, derived, inferred.
    let mut whole_by: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut by_system: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    // Lines on a pipe no plan draws, by system and what it is.
    let mut filled_by_system: BTreeMap<String, BTreeMap<&'static str, usize>> = BTreeMap::new();
    let mut unconnected_by_level: BTreeMap<String, usize> = BTreeMap::new();
    const ORDER: [&str; 3] = [super::waterfill::DRAWN, super::waterfill::DERIVED, super::waterfill::INFERRED];
    let rank = |p: &str| ORDER.iter().position(|o| *o == p).unwrap_or(0);
    let mut writes: Vec<(Handle, Vec<(String, Handle, String)>, Vec<String>)> = Vec::new();
    for (h, level, at, words, services) in &fixtures {
        let want = services.as_deref().unwrap_or_else(|| needs(&r, words));
        if want.is_empty() {
            continue;
        }
        let mut got: Vec<(String, Handle, String)> = Vec::new();
        let mut missing: Vec<String> = Vec::new();
        let mut worst = super::waterfill::DRAWN;
        for sys in want {
            let name = r.system_names.get(sys).cloned().unwrap_or_else(|| sys.to_ascii_lowercase());
            // A drawn pipe in reach first; one derived from another floor's plan only where none
            // is, and one inferred from a rule last.
            let mut hit = ORDER
                .iter()
                .find_map(|o| nearest(level, *at, &|p| p.system == *sys && p.provenance == *o))
                .map(|i| (i, format!("the nearest {sys} pipe")));
            // A vent: else the waste stack it drains to, carried up as the stack vent.
            if hit.is_none() && sys == "V" {
                hit = nearest(level, *at, &|p| p.riser && r.drainage_systems.contains(&p.system))
                    .map(|i| (i, "its waste stack's vent (a stack vent)".to_string()));
            }
            let e = by_system.entry(sys.clone()).or_default();
            e.1 += 1;
            match hit {
                Some((i, why)) => {
                    e.0 += 1;
                    if let Some(p) = pipes.get(i) {
                        if p.provenance != super::waterfill::DRAWN {
                            *filled_by_system.entry(sys.clone()).or_default().entry(p.provenance).or_default() += 1;
                            if rank(p.provenance) > rank(worst) {
                                worst = p.provenance;
                            }
                        }
                        let why = if p.provenance == super::waterfill::DRAWN { why } else { format!("{why} ({}: no plan draws it)", p.provenance) };
                        got.push((name, p.handle, why));
                        on_pipe.entry(i).or_default().push(*h);
                    }
                }
                None => missing.push(format!("{sys}: none within {} ft on its storey", r.connect_reach_ft)),
            }
        }
        whole += usize::from(missing.is_empty());
        if missing.is_empty() {
            *whole_by.entry(worst).or_default() += 1;
        } else {
            *unconnected_by_level.entry(level.clone()).or_default() += 1;
        }
        writes.push((*h, got, missing));
    }
    let computed = || Source::computed();
    for (h, got, missing) in &writes {
        let _ = d.modify_entity(*h, |e| {
            let mut ps = props::read(&e.common.xdata);
            for (name, ph, why) in got {
                ps.set(name, Prop::new(ph.hex(), computed()).with_note(why));
            }
            let all: Vec<String> = got.iter().map(|(_, ph, _)| ph.hex()).collect();
            if !all.is_empty() {
                ps.set(key::CONNECTS, Prop::new(all.join(","), computed()));
            }
            if missing.is_empty() {
                ps.remove("unconnected");
            } else {
                ps.set("unconnected", Prop::new(missing.join("; "), Source::from_doc(SourceKind::Rule, "plumbing.json needs")));
            }
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
    for (i, fx) in &on_pipe {
        let Some(p) = pipes.get(*i) else { continue };
        let _ = d.modify_entity(p.handle, |e| {
            let mut ps = props::read(&e.common.xdata);
            let mut all = super::mepatoms::connects_of(e);
            all.extend(fx.iter().copied());
            all.sort_unstable();
            all.dedup();
            ps.set(key::CONNECTS, Prop::new(all.iter().take(2000).map(|h| h.hex()).collect::<Vec<_>>().join(","), computed()));
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
    let by: BTreeMap<&String, Value> = by_system
        .iter()
        .map(|(k, (c, n))| {
            let f = filled_by_system.get(k);
            let of = |p: &str| f.and_then(|m| m.get(p)).copied().unwrap_or(0);
            (k, json!({"connected": c, "of": n, "to_derived": of(super::waterfill::DERIVED), "to_inferred": of(super::waterfill::INFERRED)}))
        })
        .collect();
    let n_whole = |p: &str| whole_by.get(p).copied().unwrap_or(0);
    let fixtureless = fixtureless_levels(&r, &pipes, &fixtures, upf);
    let n_pipes = |p: &str| pipes.iter().filter(|x| x.provenance == p).count();
    json!({
        "fixtures": writes.len(), "fully_connected": whole,
        "fully_connected_drawn": n_whole(super::waterfill::DRAWN),
        "fully_connected_with_derived": n_whole(super::waterfill::DERIVED),
        "fully_connected_with_inferred": n_whole(super::waterfill::INFERRED),
        "unconnected_by_level": unconnected_by_level,
        "by_system": by, "fixture_elements": fixtures.len(), "pipe_elements": pipes.len(),
        "derived_pipe_elements": n_pipes(super::waterfill::DERIVED), "inferred_pipe_elements": n_pipes(super::waterfill::INFERRED),
        "fixtureless_levels": fixtureless,
    })
}

/// The storeys with drawn pipe of the systems that serve fixtures (rules data `fixture_systems`)
/// and no plumbing fixture: level → system → about how many feet of it (each piece's longer
/// side; risers through the storey left out: a stack passes floors with nothing on it).
fn fixtureless_levels(
    r: &Rules,
    pipes: &[PipeEl],
    fixtures: &[(Handle, String, Vec2, String, Option<Vec<String>>)],
    upf: f64,
) -> BTreeMap<String, BTreeMap<String, f64>> {
    let furnished: std::collections::BTreeSet<&str> = fixtures.iter().map(|(_, level, ..)| level.as_str()).collect();
    let mut out: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for p in pipes.iter().filter(|p| {
        !p.riser && p.provenance == super::waterfill::DRAWN && r.fixture_systems.contains(&p.system) && !furnished.contains(p.level.as_str())
    }) {
        let w = p.b.max - p.b.min;
        let ft = w.x.max(w.y) / upf;
        if ft.is_finite() {
            *out.entry(p.level.clone()).or_default().entry(p.system.clone()).or_default() += ft;
        }
    }
    for by in out.values_mut() {
        for ft in by.values_mut() {
            *ft = (*ft * 10.0).round() / 10.0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::MepRun;

    fn run(system: &str, level: &str, points: Vec<[f64; 2]>, size: f64, top: Option<f64>) -> MepRun {
        serde_json::from_value(json!({
            "system": system, "level": level, "points": points, "size_in": [size, 0.0],
            "bottoms_ft": vec![0.0; points.len().saturating_sub(1).max(1)], "top_ft": top,
        }))
        .unwrap_or_else(|e| panic!("{e}"))
    }

    fn spec() -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        for (i, name) in ["Level 1", "Level 2", "Level 3"].iter().enumerate() {
            let x = 10_000.0 * i as f64;
            sp.levels.push(Level {
                name: (*name).into(),
                elevation_ft: 10.0 * i as f64,
                height_ft: 10.0,
                ceiling_ft: 9.0,
                region: Some([x, 0.0, x + 5000.0, 5000.0]),
                base: Some([x + 100.0, 100.0]),
                attr: None,
                sheet: None,
            });
        }
        sp
    }

    #[test]
    fn the_lowest_floors_drainage_runs_under_its_slab_and_falls_by_its_size() {
        let mut sp = spec();
        sp.mep.runs = vec![
            run("SAN", "Level 1", vec![[0.0, 0.0], [240.0, 0.0]], 4.0, None),
            run("SAN", "Level 2", vec![[0.0, 0.0], [240.0, 0.0]], 2.0, None),
            run("CW", "Level 1", vec![[0.0, 0.0], [240.0, 0.0]], 1.0, None),
        ];
        let out = drainage(&mut sp, &DrainSlopes::default());
        assert_eq!(out["below_slab"], 1, "{out}");
        let r = &sp.mep.runs;
        assert_eq!((r[0].slope_in_per_ft, r[1].slope_in_per_ft, r[2].slope_in_per_ft), (0.125, 0.25, 0.0));
        assert_eq!(r[0].bottoms_ft, vec![-1.5]);
        assert!(r[0].height_source.starts_with("below slab"), "{}", r[0].height_source);
        // Upstairs and pressure piping keep their heights.
        assert_eq!(r[1].bottoms_ft, vec![0.0]);
        assert_eq!(r[2].bottoms_ft, vec![0.0]);
    }

    #[test]
    fn a_drain_no_plan_draws_is_built_below_the_floor_it_serves_never_on_it() {
        use cadaddy_walk3d::Made;
        let mut sp = spec();
        let inferred = |level: &str, size: f64, bottom: f64| {
            let mut r = run("SAN", level, vec![[0.0, 0.0], [120.0, 0.0], [120.0, 60.0]], size, None);
            r.bottoms_ft = vec![bottom; 2];
            r.height_source = "inferred".into();
            super::super::provenance::set_run(&mut r, Made::Inferred, "a rule");
            r
        };
        // The levels: 10 ft floor to floor, 9 ft ceilings: a 1 ft floor/ceiling assembly.
        sp.mep.runs = vec![
            inferred("Level 1", 1.25, 0.0),
            inferred("Level 2", 1.5, 0.0),
            inferred("Level 3", 3.0, 0.125),
            // Laid in the ceiling of its own floor: still above the floor it serves.
            inferred("Level 2", 2.0, 8.5),
            // Drawn on its plan: its height is the plan's.
            run("SAN", "Level 2", vec![[0.0, 0.0], [240.0, 0.0]], 2.0, None),
            // A vent is not a gravity drain: it runs above the flood rims.
            {
                let mut v = inferred("Level 2", 1.5, 0.0);
                v.system = "V".into();
                v
            },
        ];
        let out = drainage(&mut sp, &DrainSlopes::default());
        assert_eq!((out["below_slab"].as_u64(), out["in_floor"].as_u64()), (Some(1), Some(3)), "{out}");
        let r = &sp.mep.runs;
        // On grade: under the slab, at the invert.
        assert_eq!(r[0].bottoms_ft, vec![-1.5; 2]);
        assert!(r[0].height_source.starts_with("inferred (below slab"), "{}", r[0].height_source);
        // Above grade: its top 2 in under the floor, inside the assembly.
        let b = r[1].bottoms_ft.first().copied().unwrap_or_default();
        assert!((b - -(2.0 + 1.5) / 12.0).abs() < 1e-9 && b > -1.0, "{:?}", r[1].bottoms_ft);
        assert!(r[1].height_source.starts_with("inferred (in the floor/ceiling assembly"), "{}", r[1].height_source);
        assert!(r[2].bottoms_ft.iter().all(|b| (b - -5.0 / 12.0).abs() < 1e-9), "{:?}", r[2].bottoms_ft);
        assert!(r[3].bottoms_ft.iter().all(|b| *b < 0.0 && *b >= -1.0), "{:?}", r[3].bottoms_ft);
        // The drawn run keeps its height; the vent laid on the floor runs over the 9 ft ceiling
        // (2 in over it), above the fixtures' flood rims; every drain still falls.
        assert_eq!(r[4].bottoms_ft, vec![0.0]);
        assert!(r[5].bottoms_ft.iter().all(|b| (b - (9.0 + 2.0 / 12.0)).abs() < 1e-9), "{:?}", r[5].bottoms_ft);
        assert!(r[5].height_source.starts_with("inferred (over the ceiling"), "{}", r[5].height_source);
        assert_eq!(out["vents_over_ceiling"].as_u64(), Some(1), "{out}");
        assert!(r.iter().filter(|x| x.system == "SAN").all(|x| x.slope_in_per_ft > 0.0));
        // A floor/ceiling assembly too thin for the deck and the pipe: the pipe sits on the ceiling
        // under it, not through it.
        let mut thin = spec();
        for l in thin.levels.iter_mut().filter(|l| l.elevation_ft == 0.0) {
            l.ceiling_ft = 9.75;
        }
        thin.mep.runs = vec![inferred("Level 2", 3.0, 0.0)];
        drainage(&mut thin, &DrainSlopes::default());
        assert!(thin.mep.runs[0].bottoms_ft.iter().all(|b| (b - -0.25).abs() < 1e-9), "{:?}", thin.mep.runs[0].bottoms_ft);
        // A rerun moves nothing again.
        let again = drainage(&mut sp, &DrainSlopes::default());
        assert_eq!((again["below_slab"].as_u64(), again["in_floor"].as_u64()), (Some(0), Some(0)), "{again}");
        assert_eq!(again["vents_over_ceiling"].as_u64(), Some(0), "{again}");
    }

    #[test]
    fn a_stack_on_three_floors_is_one_riser_from_the_lowest_floor() {
        let mut sp = spec();
        // The same stack on each floor's plan (an inch off on Level 3), and a vent on Level 2 only.
        sp.mep.runs = vec![
            run("SAN", "Level 1", vec![[600.0, 600.0]], 3.0, Some(10.0)),
            run("SAN", "Level 2", vec![[10_600.0, 600.0]], 3.0, Some(10.0)),
            run("SAN", "Level 3", vec![[20_601.0, 600.0]], 3.0, Some(10.0)),
            run("V", "Level 2", vec![[10_600.0, 600.0]], 2.0, Some(10.0)),
            // Another stack 10 ft away on Level 2 only.
            run("SAN", "Level 2", vec![[10_720.0, 600.0]], 3.0, Some(10.0)),
            // A conduit's riser on two floors is the electrical's: left alone.
            run("EC", "Level 1", vec![[900.0, 600.0]], 1.0, Some(10.0)),
            run("EC", "Level 2", vec![[10_900.0, 600.0]], 1.0, Some(10.0)),
        ];
        for (name, kind) in [("SAN", "pipe"), ("V", "pipe"), ("EC", "conduit")] {
            sp.mep.systems.push(
                serde_json::from_value(json!({"name": name, "kind": kind, "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                    .unwrap_or_else(|e| panic!("{e}")),
            );
        }
        let out = continuous_risers(&mut sp);
        assert_eq!(out["stacks"], 3, "{out}");
        assert_eq!(out["risers_joined"], 2);
        let san: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.system == "SAN").collect();
        assert_eq!(san.len(), 2);
        assert_eq!(san[0].level, "Level 1");
        assert_eq!(san[0].top_ft, Some(30.0));
        // It stands on the floor: its length under the slab is the underground plan's stack base.
        assert_eq!(san[0].bottoms_ft[0], 0.0);
        assert!(san[0].height_source.contains(STACK_GOES_BELOW), "{}", san[0].height_source);
        assert_eq!(sp.mep.runs.iter().filter(|r| r.system == "V").count(), 1);
        assert_eq!(sp.mep.runs.iter().filter(|r| r.system == "EC" && r.top_ft == Some(10.0)).count(), 2);
    }

    #[test]
    fn the_plumbing_rebuild_keeps_every_systems_drawn_runs() {
        // Drawn runs of every piping system on each floor, and the underground plan's, with one
        // stack on two floors. Drainage and the stacks through the floors change heights and join
        // the stack's risers; no system's runs go.
        let mut sp = spec();
        let systems = ["FP", "G", "HWR", "CW", "HW", "SAN", "V", "ST", "P-UG-SAN", "P-UG-V", "E-BRANCH"];
        for (i, level) in ["Level 1", "Level 2"].iter().enumerate() {
            let x = 10_000.0 * i as f64 + 100.0;
            for (k, sys) in systems.iter().enumerate() {
                let y = 100.0 + 50.0 * k as f64;
                sp.mep.runs.push(run(sys, level, vec![[x, y], [x + 240.0, y]], 2.0, None));
            }
            sp.mep.runs.push(run("SAN", level, vec![[x + 600.0, 600.0]], 4.0, Some(10.0)));
        }
        for (name, kind) in systems.iter().map(|s| (*s, if *s == "E-BRANCH" { "conduit" } else { "pipe" })) {
            sp.mep.systems.push(
                serde_json::from_value(json!({"name": name, "kind": kind, "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                    .unwrap_or_else(|e| panic!("{e}")),
            );
        }
        let count = |sp: &BuildingSpec| {
            let mut m: BTreeMap<String, usize> = BTreeMap::new();
            for r in sp.mep.runs.iter().filter(|r| r.top_ft.is_none()) {
                *m.entry(r.system.clone()).or_default() += 1;
            }
            m
        };
        let before = count(&sp);
        assert_eq!(before.len(), systems.len());
        drainage(&mut sp, &DrainSlopes::default());
        let joined = continuous_risers(&mut sp);
        assert_eq!(joined["risers_joined"], 1, "{joined}");
        assert_eq!(count(&sp), before, "drawn runs per system");
        assert_eq!(sp.mep.runs.iter().filter(|r| r.top_ft.is_some()).count(), 1, "the stack, one riser");
    }

    #[test]
    fn a_storey_with_drawn_water_and_waste_and_no_fixture_is_listed() {
        let r = rules();
        let b = |x0: f64, x1: f64| Bounds2 { min: Vec2::new(x0, 0.0), max: Vec2::new(x1, 1.0) };
        let pipe = |system: &str, level: &str, len_in: f64, riser: bool, provenance: &'static str| PipeEl {
            handle: Handle(1),
            system: system.into(),
            level: level.into(),
            b: b(0.0, len_in),
            riser,
            provenance,
        };
        let pipes = vec![
            pipe("CW", "Level 1", 240.0, false, super::super::waterfill::DRAWN),
            pipe("CW", "Level 2", 240.0, false, super::super::waterfill::DRAWN),
            pipe("SAN", "Level 2", 120.0, false, super::super::waterfill::DRAWN),
            pipe("SAN", "Level 2", 60.0, false, super::super::waterfill::DRAWN),
            // Not counted: vent, a stack through the storey, a pipe filled in by a rule.
            pipe("V", "Level 3", 240.0, false, super::super::waterfill::DRAWN),
            pipe("SAN", "Level 3", 120.0, true, super::super::waterfill::DRAWN),
            pipe("CW", "Level 3", 120.0, false, super::super::waterfill::INFERRED),
        ];
        let fixtures = vec![(Handle(2), "Level 1".to_string(), Vec2::new(0.0, 0.0), "WATER CLOSET".to_string(), None)];
        let got = fixtureless_levels(&r, &pipes, &fixtures, 12.0);
        assert_eq!(got.keys().collect::<Vec<_>>(), ["Level 2"], "{got:?}");
        assert_eq!(got.get("Level 2").and_then(|m| m.get("CW")).copied(), Some(20.0));
        assert_eq!(got.get("Level 2").and_then(|m| m.get("SAN")).copied(), Some(15.0));
    }

    /// Two storeys with one bathroom each, stacked (a lavatory, a water closet and a tub at the wet
    /// wall), cold and hot water mains over the corridor ceiling, a waste main under the floor, a
    /// vent over the ceiling, and a waste stack ("4 in SAN UP") at the wet wall on both plans.
    fn bathroom_stack() -> (BuildingSpec, Vec<LegFixture>) {
        let mut sp = spec();
        for (name, kind) in [("CW", "pipe"), ("HW", "pipe"), ("SAN", "pipe"), ("V", "pipe")] {
            sp.mep.systems.push(
                serde_json::from_value(json!({"name": name, "kind": kind, "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                    .unwrap_or_else(|e| panic!("{e}")),
            );
        }
        let mut fixtures = Vec::new();
        for (k, level) in ["Level 1", "Level 2"].iter().enumerate() {
            let x = 10_000.0 * k as f64;
            let level_run = |system: &str, y: f64, size: f64, bottom: f64| {
                let mut r = run(system, level, vec![[x, y], [x + 1200.0, y]], size, None);
                r.bottoms_ft = vec![bottom];
                if bottom == 0.0 {
                    r.height_source = String::new();
                }
                r
            };
            sp.mep.runs.push(level_run("CW", 560.0, 1.0, 9.3));
            sp.mep.runs.push(level_run("HW", 572.0, 0.75, 9.3));
            sp.mep.runs.push(level_run("V", 520.0, 2.0, 9.2));
            // The waste main: under the slab on the ground floor (the drainage rule puts it there),
            // drawn under the floor upstairs.
            sp.mep.runs.push(level_run("SAN", 400.0, 3.0, if k == 0 { 0.0 } else { -0.8 }));
            sp.mep.runs.push(run("SAN", level, vec![[x + 300.0, 500.0]], 4.0, Some(10.0)));
            // The tub's water branches, off the mains 13 ft from it (an arm is at most 10 ft, Q6883).
            for (system, y) in [("CW", 480.0), ("HW", 492.0)] {
                let mut r = run(system, level, vec![[x + 800.0, 560.0], [x + 800.0, y], [x + 1000.0, y]], 0.75, None);
                r.bottoms_ft = vec![9.3, 9.3];
                sp.mep.runs.push(r);
            }
            for (what, at) in [("LAVATORY", [x + 240.0, 520.0]), ("WATER CLOSET", [x + 300.0, 470.0]), ("TUB", [x + 900.0, 405.0])] {
                let (lines, _) = fixture_lines(what);
                let mut sizes = BTreeMap::new();
                if what == "LAVATORY" {
                    sizes.insert("CW".to_string(), (0.5, "the fixture schedule's L-1 row, cw column".to_string()));
                }
                fixtures.push(LegFixture { level: (*level).into(), at, what: what.into(), words: what.into(), lines, sizes });
            }
        }
        (sp, fixtures)
    }

    /// The vertical pipe of a spec by system (feet): each riser's height.
    fn vertical_ft(sp: &BuildingSpec) -> BTreeMap<String, f64> {
        let mut m: BTreeMap<String, f64> = BTreeMap::new();
        for r in sp.mep.runs.iter().filter(|r| r.points.len() == 1) {
            if let (Some(t), Some(b)) = (r.top_ft, r.bottoms_ft.first()) {
                *m.entry(r.system.clone()).or_default() += t - b;
            }
        }
        m
    }

    #[test]
    fn every_fixture_line_gets_its_vertical_leg_to_the_run_that_serves_it() {
        let (mut sp, fixtures) = bathroom_stack();
        drainage(&mut sp, &DrainSlopes::default());
        continuous_risers(&mut sp);
        // Before: the only vertical pipe is the stack (one riser through both storeys).
        let before = vertical_ft(&sp);
        assert_eq!(before.keys().collect::<Vec<_>>(), ["SAN"], "{before:?}");
        let n_before = sp.mep.runs.len();
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let out = fixture_legs(&mut sp, &fixtures, &[], &same, &DrainSlopes::default());
        let after = vertical_ft(&sp);
        // Water drops from the ceiling mains, vents rise to the vent run, the tub's waste drops to
        // the main under its floor; the lavatory and water closet drain to the stack beside them.
        for sys in ["CW", "HW", "V"] {
            assert!(after.get(sys).copied().unwrap_or(0.0) > 10.0, "{sys}: {after:?} {out}");
        }
        assert!(after.get("SAN").copied().unwrap_or(0.0) > before.get("SAN").copied().unwrap_or(0.0), "{after:?}");
        assert_eq!(out["unserved"], 0, "{out}");
        assert_eq!(out["stack_vented"], 0, "{out}");
        // The lavatory and water closet are joined to the stack on both storeys (the upstairs one
        // through the riser carried up from the ground floor).
        assert_eq!(out["to_risers"], 4, "{out}");
        let new: Vec<&cadaddy_walk3d::MepRun> = sp.mep.runs.iter().skip(n_before).collect();
        assert!(new.iter().all(|r| r.made == cadaddy_walk3d::Made::Inferred && !r.basis.is_empty()), "every leg marked inferred with its basis");
        // CHECK: each fixture's every line has vertical pipe at it or an arm from it to a riser,
        // and no fixture has only level pipe.
        let near = |p: &[f64; 2], q: &[f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) <= 12.0 + 1e-6;
        for f in &fixtures {
            for sys in &f.lines {
                let leg = new.iter().any(|r| r.system == *sys && r.top_ft.is_some() && r.points.first().is_some_and(|p| near(p, &f.at)));
                let arm_to_riser = new.iter().any(|r| {
                    r.system == *sys && r.top_ft.is_none() && r.points.first().is_some_and(|p| near(p, &f.at)) && r.height_source.contains("riser")
                });
                assert!(leg || arm_to_riser, "{} {} on {}: {out}", f.what, sys, f.level);
            }
        }
        // The lavatory's cold water leg: from its 21 in supply rough-in up to the main's centre,
        // sized from its schedule row; on the upstairs storey too, at its own plan point.
        for (level, x) in [("Level 1", 240.0), ("Level 2", 10_240.0)] {
            let leg = new
                .iter()
                .find(|r| r.system == "CW" && r.level == level && r.top_ft.is_some() && r.points.first().is_some_and(|p| near(p, &[x, 520.0])))
                .unwrap_or_else(|| panic!("{level} lavatory CW leg: {out}"));
            assert!((leg.bottoms_ft[0] - 21.0 / 12.0).abs() < 1e-9, "{:?}", leg.bottoms_ft);
            assert!((leg.top_ft.unwrap_or(0.0) - (9.3 + 1.0 / 24.0)).abs() < 1e-9, "{:?}", leg.top_ft);
            assert_eq!(leg.size_in[0], 0.5);
            assert!(leg.size_source.contains("schedule"), "{}", leg.size_source);
        }
        // The tub's waste: down from its floor drain to the main under the floor (the main passes
        // under it: the leg stands on the main), below the slab on the ground floor.
        let tub = new
            .iter()
            .find(|r| r.system == "SAN" && r.level == "Level 1" && r.top_ft.is_some() && r.points.first().is_some_and(|p| near(p, &[900.0, 405.0])))
            .unwrap_or_else(|| panic!("tub waste leg: {out}"));
        assert_eq!(tub.points[0], [900.0, 400.0], "on the main");
        assert!(tub.bottoms_ft[0] < -1.0 && tub.top_ft == Some(0.0), "{:?} {:?}", tub.bottoms_ft, tub.top_ft);
        // The water closet's waste arm to the stack: level at its floor outlet, falling to it.
        let wc = new
            .iter()
            .find(|r| {
                r.system == "SAN" && r.level == "Level 2" && r.top_ft.is_none() && r.points.first().is_some_and(|p| near(p, &[10_300.0, 470.0]))
            })
            .unwrap_or_else(|| panic!("upstairs water closet arm: {out}"));
        assert_eq!(wc.points.last(), Some(&[10_300.0, 500.0]), "to the stack on the upstairs plan");
        assert!(wc.slope_in_per_ft > 0.0 && wc.size_in[0] == 3.0, "{wc:?}");
        // A rerun lays nothing more.
        let n = sp.mep.runs.len();
        let again = fixture_legs(&mut sp, &fixtures, &[], &same, &DrainSlopes::default());
        assert_eq!((again["legs"].as_u64(), again["arms"].as_u64()), (Some(0), Some(0)), "{again}");
        assert_eq!(sp.mep.runs.len(), n);
        // The underground plan carries the stack on below the slab, never a fixture's vent leg
        // standing on the ground floor (the water closet's and tub's).
        assert_eq!(super::super::ugplan::stack_bases(&sp, true).len(), 1);
    }

    #[test]
    fn a_floor_sink_takes_the_floor_drains_lines_not_a_sinks() {
        // Q6883: FLOOR SINK holds SINK; the longer word that holds it names the fixture.
        let lines = |w: &str| fixture_lines(w).0;
        assert_eq!(lines("FS-1 FLOOR SINK JAY R. SMITH 3150Y"), ["SAN"]);
        assert_eq!(lines("S-2 SINK"), ["SAN", "V", "CW", "HW"]);
        assert_eq!(lines("L-1 LAVATORY WALL HUNG"), ["SAN", "V", "CW", "HW"]);
        // A word another entry's word only shares a part of keeps the first entry.
        assert_eq!(lines("MS-1 MOP SINK WITH HOSE"), ["SAN", "V", "CW", "HW"]);
        assert_eq!(lines("WC-1 WATER CLOSET"), ["SAN", "V", "CW"]);
        assert!(lines("X-1 ROOF HATCH").is_empty());
    }

    #[test]
    fn a_vent_with_no_vent_run_goes_through_its_stack_and_a_far_fixture_is_listed() {
        let (mut sp, mut fixtures) = bathroom_stack();
        sp.mep.runs.retain(|r| r.system != "V");
        // A fixture 30 ft from every run.
        let (lines, _) = fixture_lines("LAVATORY");
        fixtures.push(LegFixture {
            level: "Level 1".into(),
            at: [600.0, 4_600.0],
            what: "L-9".into(),
            words: "LAVATORY".into(),
            lines,
            sizes: BTreeMap::new(),
        });
        continuous_risers(&mut sp);
        let out = fixture_legs(&mut sp, &fixtures, &[], &|a: &str, b: &str| a == b, &DrainSlopes::default());
        // The lavatories and water closets beside the stack vent through it; the tubs, 50 ft off
        // it with no vent run, have no vent; the far lavatory none of its four lines.
        assert_eq!(out["stack_vented"], 4, "{out}");
        assert_eq!(out["unserved"], 2 + 4, "{out}");
        assert!(out["unserved_listed"].as_array().is_some_and(|a| a.iter().any(|s| s.as_str().is_some_and(|s| s.contains("L-9")))), "{out}");
    }

    #[test]
    fn a_stack_or_riser_tag_is_its_size_line_and_direction() {
        let t = |s: &str| stack_tag(s).map(|t| (t.system, t.size_in, t.down));
        assert_eq!(t("4\" SAN UP"), Some(("SAN".into(), 4.0, false)));
        assert_eq!(t("4 in SAN UP"), Some(("SAN".into(), 4.0, false)));
        assert_eq!(t("3\" WASTE STACK VENT"), Some(("SAN".into(), 3.0, false)), "the first line word wins");
        assert_eq!(t("2\" VENT STACK"), Some(("V".into(), 2.0, false)));
        assert_eq!(t("2-1/2\"CW UP TO 2ND FLOOR"), Some(("CW".into(), 2.5, false)));
        assert_eq!(t("4\" W&V DN"), Some(("SAN".into(), 4.0, true)));
        assert_eq!(t("1 1/2\" HWR RISER"), Some(("HWR".into(), 1.5, false)));
        // A size and a line with no direction, a direction with no size: not a stack.
        assert_eq!(t("1 1/2\" CW SUPPLY TO HYDRANT"), None);
        assert_eq!(t("SAN UP"), None);
        assert_eq!(t("4\" STORM DN"), None, "a storm leader is the roof drainage's");
        assert_eq!(t("24\" SAN UP"), None, "no pipe size");
    }

    #[test]
    fn a_riser_tag_reads_a_line_written_out_and_the_floors_it_goes_to_or_comes_from() {
        let t = |s: &str| stack_tag(s).map(|t| (t.system, t.size_in, t.down, t.to_floors, t.from_floor, t.at_ceiling));
        assert_eq!(t("3\" HOT WATER RISER UP TO THE 5TH FLOOR CEILING."), Some(("HW".into(), 3.0, false, vec![5], None, true)));
        assert_eq!(t("3\" HOT WATER UP FROM 2ND FLOOR CEILING"), Some(("HW".into(), 3.0, false, vec![], Some(2), true)));
        assert_eq!(t("1-1/4\"CW UP TO 5TH AND 6TH"), Some(("CW".into(), 1.25, false, vec![5, 6], None, false)));
        assert_eq!(t("1 1/2\" HOT WATER RETURN UP TO LEVEL 4"), Some(("HWR".into(), 1.5, false, vec![4], None, false)));
        assert_eq!(t("1\" DOMESTIC COLD WATER DN TO 1ST FLOOR"), Some(("CW".into(), 1.0, true, vec![1], None, false)));
        // The first naming of its line wins, a code or words.
        assert_eq!(t("2\" CW UP NEXT TO HOT WATER HEATER").map(|x| x.0), Some("CW".into()));
        // Written out with no direction: no riser.
        assert_eq!(t("3/4\" COLD WATER TO DRYER"), None);
        assert_eq!(storey_number("Level 3"), Some(3));
        assert_eq!(storey_number("Roof"), None);
    }

    /// Three storeys: the building drain under the ground floor's slab, and on each storey above
    /// the waste main of its rooms in the floor, 30 ft from any stack (the plans letter none).
    fn upper_drains() -> BuildingSpec {
        let mut sp = spec();
        sp.mep.systems.push(
            serde_json::from_value(json!({"name": "SAN", "kind": "pipe", "layer": "SAN", "size_in": [3.0, 0.0], "bottom_ft": 0.0}))
                .unwrap_or_else(|e| panic!("{e}")),
        );
        let mut building = run("SAN", "Level 1", vec![[100.0, 100.0], [100.0, 1300.0]], 4.0, None);
        building.bottoms_ft = vec![-1.5];
        sp.mep.runs.push(building);
        for (k, level) in ["Level 2", "Level 3"].iter().enumerate() {
            let x = 10_000.0 * (k + 1) as f64;
            // A main and a branch teed into it: one set of drains.
            let mut main = run("SAN", level, vec![[x + 1200.0, 500.0], [x + 460.0, 500.0]], 3.0, None);
            main.bottoms_ft = vec![-0.5];
            main.slope_in_per_ft = 0.125;
            let mut branch = run("SAN", level, vec![[x + 800.0, 700.0], [x + 800.0, 500.0]], 2.0, None);
            branch.bottoms_ft = vec![-0.4];
            sp.mep.runs.push(main);
            sp.mep.runs.push(branch);
        }
        sp
    }

    #[test]
    fn a_storeys_drains_no_stack_serves_go_down_by_one_to_the_building_drain() {
        let mut sp = upper_drains();
        let mut second = run("SAN", "Level 2", vec![[10_410.0, 540.0], [10_410.0, 900.0]], 2.0, None);
        second.bottoms_ft = vec![-0.4];
        sp.mep.runs.push(second);
        let same = |a: &str, b: &str| a == b;
        let n = sp.mep.runs.len();
        let out = drain_stacks(&mut sp, &same, &DrainSlopes::default());
        // One stack, laid for the top storey at its drains' end nearest the building drain; the
        // storey under it, whose drains stack with them, joins the same stack; a drain of its own
        // about 5 ft from that stack is joined to it by an arm.
        assert_eq!(out["stacks"], 1, "{out}");
        assert_eq!(out["served_already"], 1, "{out}");
        assert_eq!(out["joined_by_arm"], 1, "{out}");
        let new: Vec<&cadaddy_walk3d::MepRun> = sp.mep.runs.iter().skip(n).collect();
        let stack = new.iter().find(|r| r.top_ft.is_some()).unwrap_or_else(|| panic!("{out}"));
        assert_eq!(stack.level, "Level 1", "it stands on the lowest floor");
        assert_eq!(stack.points, vec![[460.0, 500.0]], "at the drains' end nearest the building drain, on the lowest plan");
        assert_eq!(stack.bottoms_ft, vec![0.0]);
        assert!(stack.height_source.contains(STACK_GOES_BELOW), "{}", stack.height_source);
        // Up to the top storey's drain, in its floor: 20 ft up, less the drain's depth there.
        let top = stack.top_ft.unwrap_or(0.0);
        assert!(top > 18.5 && top < 20.0, "{top}");
        assert_eq!(stack.size_in[0], 3.0);
        assert_eq!(stack.made, cadaddy_walk3d::Made::Inferred);
        let arm = new.iter().find(|r| r.top_ft.is_none()).unwrap_or_else(|| panic!("{out}"));
        assert_eq!((arm.level.as_str(), arm.points.last().copied()), ("Level 2", Some([10_460.0, 500.0])), "{arm:?}");
        // A rerun lays nothing more.
        let again = drain_stacks(&mut sp, &same, &DrainSlopes::default());
        assert_eq!((again["stacks"].as_u64(), again["joined_by_arm"].as_u64()), (Some(0), Some(0)), "{again}");
        // A stack drawn at the drains already: nothing laid.
        let mut drawn = upper_drains();
        drawn.mep.runs.push(run("SAN", "Level 1", vec![[460.0, 500.0]], 3.0, Some(30.0)));
        let out = drain_stacks(&mut drawn, &same, &DrainSlopes::default());
        assert_eq!((out["stacks"].as_u64(), out["served_already"].as_u64()), (Some(0), Some(2)), "{out}");
    }

    /// Q6758: [`upper_drains`] (typical units' drains on Levels 2 and 3, no stack lettered at
    /// them) over a ground floor of common rooms whose plan draws its one waste stack at the
    /// corridor wall, 25 ft from the units' drains, standing on the building drain.
    fn offset_stack_building() -> BuildingSpec {
        let mut sp = upper_drains();
        let mut corridor = run("SAN", "Level 1", vec![[460.0, 200.0]], 4.0, Some(10.0));
        corridor.height_source = "stack through the storey".into();
        sp.mep.runs.push(corridor);
        sp
    }

    /// The runs on `level` that are stacks (one point, a top) of `system`.
    fn stacks_on<'a>(sp: &'a BuildingSpec, level: &str, system: &str) -> Vec<&'a MepRun> {
        sp.mep.runs.iter().filter(|r| r.level == level && r.system == system && r.points.len() == 1 && r.top_ft.is_some()).collect()
    }

    #[test]
    fn a_stack_the_floor_below_draws_elsewhere_is_offset_to_in_the_floor_space_above_it() {
        let mut sp = offset_stack_building();
        let same = |a: &str, b: &str| a == b;
        let n = sp.mep.runs.len();
        continuous_risers(&mut sp);
        let out = drain_stacks(&mut sp, &same, &DrainSlopes::default());
        // The ground floor keeps the one stack its plan draws: none goes down through its rooms
        // at the units' place.
        let ground: Vec<[f64; 2]> = stacks_on(&sp, "Level 1", "SAN").iter().filter_map(|r| r.points.first().copied()).collect();
        assert_eq!(ground, vec![[460.0, 200.0]], "{out}");
        // Floors 2-3: one stack at the units, from Level 2's floor space up to Level 3's drains.
        let upper = stacks_on(&sp, "Level 2", "SAN");
        assert_eq!(upper.len(), 1, "{out}");
        let stack = upper[0];
        assert_eq!(stack.points, vec![[10_460.0, 500.0]]);
        let bottom = stack.bottoms_ft.first().copied().unwrap_or(f64::NAN);
        assert!((-1.0..0.0).contains(&bottom), "it starts in the floor space under Level 2 (1 ft over Level 1's ceiling): {bottom}");
        let top = stack.top_ft.unwrap_or(0.0);
        assert!(top > 8.5 && top < 10.0, "up to Level 3's drain in its floor: {top}");
        assert_eq!(stack.made, cadaddy_walk3d::Made::Inferred);
        // The offset: in the floor space above the ground floor, from the units' stack to the
        // drawn one, falling at the code's slope, inferred with its basis.
        let offset = sp
            .mep
            .runs
            .iter()
            .skip(n)
            .find(|r| r.top_ft.is_none() && r.points.last() == Some(&[10_460.0, 200.0]))
            .unwrap_or_else(|| panic!("no offset to the drawn stack: {out}"));
        assert_eq!((offset.level.as_str(), offset.points.first().copied()), ("Level 2", Some([10_460.0, 500.0])), "{offset:?}");
        assert!(offset.bottoms_ft.iter().all(|b| (-1.0..0.0).contains(b)), "{:?}", offset.bottoms_ft);
        assert!(offset.slope_in_per_ft > 0.0 && offset.size_in[0] >= 3.0, "{offset:?}");
        assert_eq!(offset.made, cadaddy_walk3d::Made::Inferred);
        assert!(!offset.basis.is_empty());
        assert_eq!(out["offsets"], 1, "{out}");
        // Under the slab: only the drawn stack's base.
        let bases = super::super::ugplan::stack_bases(&sp, false);
        assert_eq!(bases.iter().filter_map(|b| b.points.first().copied()).collect::<Vec<_>>(), vec![[460.0, 200.0]]);
        // A rerun lays nothing more.
        let again = drain_stacks(&mut sp, &same, &DrainSlopes::default());
        assert_eq!((again["stacks"].as_u64(), again["offsets"].as_u64(), again["joined_by_arm"].as_u64()), (Some(0), Some(0), Some(0)), "{again}");
        // The ground floor's drawn stack too far away to be the one (over the rules data's
        // reach): the stack goes down at the units as before, and the pass says it passes a
        // floor whose plan draws no stack there.
        let mut far = upper_drains();
        far.mep.runs.push(run("SAN", "Level 1", vec![[4460.0, 4500.0]], 4.0, Some(10.0)));
        continuous_risers(&mut far);
        let out = drain_stacks(&mut far, &same, &DrainSlopes::default());
        assert!(stacks_on(&far, "Level 1", "SAN").iter().any(|r| r.points == vec![[460.0, 500.0]]), "{out}");
        assert_eq!(out["through_undrawn"], 1, "{out}");
    }

    #[test]
    fn a_drawn_stack_ending_over_a_floor_that_draws_it_elsewhere_is_offset_to_it() {
        // The stack lettered at the units on Levels 2 and 3 (one riser from Level 2's floor once
        // joined), the waste and the vent; the ground floor draws both at the corridor wall.
        let mut sp = offset_stack_building();
        sp.mep.systems.push(
            serde_json::from_value(json!({"name": "V", "kind": "pipe", "layer": "V", "size_in": [2.0, 0.0], "bottom_ft": 0.0}))
                .unwrap_or_else(|e| panic!("{e}")),
        );
        for (level, x) in [("Level 2", 10_460.0), ("Level 3", 20_460.0)] {
            sp.mep.runs.push(run("SAN", level, vec![[x, 500.0]], 3.0, Some(10.0)));
            sp.mep.runs.push(run("V", level, vec![[x, 530.0]], 2.0, Some(10.0)));
        }
        sp.mep.runs.push(run("V", "Level 1", vec![[460.0, 230.0]], 2.0, Some(10.0)));
        let same = |a: &str, b: &str| a == b;
        continuous_risers(&mut sp);
        let n = sp.mep.runs.len();
        let out = drain_stacks(&mut sp, &same, &DrainSlopes::default());
        assert_eq!(out["stacks"], 0, "the drains are served by the drawn stack: {out}");
        let new: Vec<&MepRun> = sp.mep.runs.iter().skip(n).collect();
        for (system, from, to) in [("SAN", [10_460.0, 500.0], [10_460.0, 200.0]), ("V", [10_460.0, 530.0], [10_460.0, 230.0])] {
            let offset = new.iter().find(|r| r.system == system && r.top_ft.is_none()).unwrap_or_else(|| panic!("no {system} offset: {out} {new:?}"));
            assert_eq!((offset.level.as_str(), offset.points.clone()), ("Level 2", vec![from, to]), "{offset:?}");
            assert!(offset.bottoms_ft.iter().all(|b| (-1.0..0.0).contains(b)), "{:?}", offset.bottoms_ft);
            assert_eq!(offset.made, cadaddy_walk3d::Made::Inferred);
            // Its drop from the drawn stack's foot down to the offset.
            let drop = new
                .iter()
                .find(|r| r.system == system && r.top_ft.is_some() && r.points == vec![from])
                .unwrap_or_else(|| panic!("no {system} drop: {new:?}"));
            assert_eq!(drop.top_ft, Some(0.0));
            assert_eq!(drop.bottoms_ft.first().copied(), offset.bottoms_ft.first().copied());
        }
        assert_eq!(out["offsets"], 2, "{out}");
        // A rerun lays nothing more.
        let again = drain_stacks(&mut sp, &same, &DrainSlopes::default());
        assert_eq!(again["offsets"].as_u64(), Some(0), "{again}");
        // The ground floor drawing no stack at all: the drawn stack is left as it is.
        let mut silent = upper_drains();
        for (level, x) in [("Level 2", 10_460.0), ("Level 3", 20_460.0)] {
            silent.mep.runs.push(run("SAN", level, vec![[x, 500.0]], 3.0, Some(10.0)));
        }
        continuous_risers(&mut silent);
        let out = drain_stacks(&mut silent, &same, &DrainSlopes::default());
        assert_eq!(out["offsets"].as_u64().unwrap_or(0), 0, "{out}");
    }

    #[test]
    fn rough_in_heights_come_from_the_fixtures_words() {
        let r = rules();
        let lr = &r.fixture_legs;
        assert_eq!(lr.rough_for("WC-1 WATER CLOSET"), Some((8.0 / 12.0, 0.0)));
        assert_eq!(lr.rough_for("L-1 LAVATORY"), Some((21.0 / 12.0, 18.0 / 12.0)));
        assert_eq!(lr.rough_for("MS-1 MOP SINK"), Some((3.0, 0.0)), "a mop sink is a service basin, not a sink");
        assert_eq!(lr.rough_for("T-1 TUB/SHOWER").map(|r| r.1), Some(0.0));
        assert!(lr.rough_for("ANYTHING").is_some(), "a fixture no row names takes the usual one");
        assert!(!lr.leg_basis.is_empty() && !lr.rough_in_basis.is_empty() && lr.joint_ft > 0.0);
    }

    /// A schedule row that fills connection columns decides a fixture's lines (Q6877): a blank
    /// cell in a column the schedule has is no connection, the waste the code keeps; a service
    /// the schedule has no column for is the kind's; a row filling none leaves the kind's lines.
    #[test]
    fn a_schedule_row_decides_the_fixtures_lines() {
        let row = |cells: &[(&str, &str)]| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
            connections: cells.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect(),
            ..Default::default()
        };
        let cols = |c: &[&str]| c.iter().map(|s| (*s).to_string()).collect::<BTreeSet<String>>();
        let all = cols(&["waste", "vent", "cw", "hw"]);
        // A floor sink's trap primer: its cold water and its waste, no vent, no hot water.
        let fs = row(&[("waste", "-"), ("vent", "-"), ("cw", "1/2\""), ("hw", "-")]);
        let got = fixture_services("FS-9 FLOOR SINK", Some(&fs), &all);
        assert_eq!(got.lines, ["SAN", "CW"]);
        assert!(got.by_row && got.kept == ["SAN"] && got.added == ["CW"] && got.none.is_empty(), "{got:?}");
        // A sink the name gives hot water to, whose row leaves it out.
        let cold = row(&[("waste", "1-1/2\""), ("vent", "1-1/4\""), ("cw", "1/2\"")]);
        let got = fixture_services("S-3 SINK", Some(&cold), &all);
        assert_eq!(got.lines, ["SAN", "V", "CW"]);
        assert_eq!(got.none, ["HW"]);
        // A schedule with water columns only: the waste and vent stay the kind's.
        let got = fixture_services("S-3 SINK", Some(&row(&[("cw", "1/2\"")])), &cols(&["cw", "hw"]));
        assert_eq!(got.lines, ["SAN", "V", "CW"]);
        // No row, or a row that fills no connection: the kind's lines.
        for r in [None, Some(&row(&[])), Some(&row(&[("cw", "—"), ("hw", "N/A")]))] {
            let got = fixture_services("L-1 LAVATORY", r, &all);
            assert!(!got.by_row && got.lines == ["SAN", "V", "CW", "HW"], "{got:?}");
        }
        // A schedule writing `0"` for none: an interceptor's row gives its waste only.
        let rd = row(&[("waste", "4\""), ("vent", "0\""), ("cw", "0\""), ("hw", "0\"")]);
        assert_eq!(fixture_services("GI-9 GREASE INTERCEPTOR", Some(&rd), &all).lines, ["SAN"]);
        // A roof drain's or a downspout's drain column sizes its storm leader, not a waste.
        for words in ["RD-9 ROOF DRAIN", "DS-9 PRIMARY RAINWATER DOWNSPOUT"] {
            assert_eq!(fixture_services(words, Some(&rd), &all).lines, ["ST"], "{words}");
        }
        // A fixture its name gives nothing, its row giving the cold water.
        assert_eq!(fixture_services("TP-1 TRAP PRIMER", Some(&row(&[("cw", "1/2\"")])), &all).lines, ["CW"]);
    }

    /// Each built fixture its schedule row decides records the lines it is connected by (Q6877);
    /// one its row doesn't decide records none, an old record of it removed.
    #[test]
    fn a_fixtures_schedule_row_decides_the_lines_it_is_connected_by() {
        use cadaddy_doc::{Common, EntityKind, Line, Space};
        use cadaddy_mepfix::fixture_schedule::{FixtureSchedule, ScheduledFixture};
        let mut d = Drawing::default();
        let mut add = |mark: &str, old: Option<&str>| {
            let mut store = props::Props::default();
            store.set("type_mark", Prop::new(mark, Source::print("P-501", None)));
            store.set("kind", Prop::new("plumbing_fixture", Source::print("P-501", None)));
            if let Some(o) = old {
                store.set("services", Prop::new(o, Source::print("P-501", None)));
            }
            let line = Line { a: cadaddy_geom::Vec3::new(0.0, 0.0, 0.0), b: cadaddy_geom::Vec3::new(1.0, 0.0, 0.0) };
            d.add(&Space::Model, Common { xdata: props::write(&[], &store).into(), ..Common::default() }, EntityKind::Line(line))
                .unwrap_or_else(|e| panic!("{e}"))
        };
        let (fs, lav, co) = (add("FS-2", None), add("L-3", None), add("CO-1", Some("SAN V")));
        let row = |tag: &str, fixture: &str, cells: &[(&str, &str)]| ScheduledFixture {
            tag: tag.into(),
            fixture: fixture.into(),
            connections: cells.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect(),
            ..ScheduledFixture::default()
        };
        let sch = FixtureSchedule {
            rows: vec![
                row("FS-2", "FLOOR SINK", &[("cw", "1/2\"")]),
                row("L-3", "LAVATORY", &[("waste", "2\""), ("vent", "1-1/2\""), ("cw", "1/2\"")]),
                row("CO-1", "CLEANOUT", &[]),
            ],
            headers: vec!["MARK".into(), "FIXTURE".into(), "W".into(), "V".into(), "CW".into(), "HW".into()],
            ..FixtureSchedule::default()
        };
        assert_eq!(stamp_services(&mut d, &sch), 2);
        let got = |h: Handle| d.model.get(h).and_then(|e| props::read(&e.common.xdata).get("services").cloned());
        let fs_p = got(fs).unwrap_or_else(|| panic!("FS-2 services"));
        assert_eq!(fs_p.text(), "SAN CW");
        assert!(fs_p.note.as_deref().is_some_and(|n| n.contains("kept") && n.contains("IPC 301.3")), "{fs_p:?}");
        let lav_p = got(lav).unwrap_or_else(|| panic!("L-3 services"));
        assert_eq!(lav_p.text(), "SAN V CW");
        assert!(lav_p.note.as_deref().is_some_and(|n| n.contains("no connection") && n.contains("HW")), "{lav_p:?}");
        assert!(got(co).is_none(), "a row deciding nothing leaves its kind's lines");
    }

    #[test]
    fn a_fixture_takes_the_lines_its_kind_needs() {
        let r = rules();
        assert_eq!(needs(&r, "WATER CLOSET water closet WC-1 WC-1"), ["SAN", "V", "CW"]);
        assert_eq!(needs(&r, "LAVATORY lavatory L-1"), ["SAN", "V", "CW", "HW"]);
        assert_eq!(needs(&r, "FLOOR DRAIN FD"), ["SAN"]);
        assert!(needs(&r, "BOOSTER PUMP BP-9").contains(&"CW".to_string()));
        assert!(needs(&r, "SOMETHING ELSE").is_empty());
        assert_eq!(slope_for(&r, 3.0).map(|s| s.0), Some(0.125));
    }

    /// Q6760: a slope note gives its fall per foot, the services it is about (by its words, else
    /// drainage) and the sizes it is limited to; notes about a roof, a floor or a trench are none.
    #[test]
    fn slope_notes_give_their_fall_services_and_sizes() {
        let one = |t: &str| {
            let n = slope_notes(t);
            assert_eq!(n.len(), 1, "{t}: {n:?}");
            n.into_iter().next().unwrap_or_default()
        };
        // A detail's note over two lines, joined: the unit it names is a condensate maker.
        let n = one("PROVIDE A MINIMUM 1/8\" PER FOOT SLOPE AWAY FROM PTAC");
        assert_eq!((n.in_per_ft, n.services.clone(), n.min_size_in, n.max_size_in), (0.125, vec!["condensate".to_string()], None, None));
        let n = one("slope 1/4 in per ft");
        assert_eq!((n.in_per_ft, n.services.clone()), (0.25, vec!["sanitary".to_string(), "storm".to_string()]));
        assert_eq!(one("CONDENSATE DRAIN: 1/8 IN/FT MIN").services, vec!["condensate".to_string()]);
        assert!((one("ALL STORM DRAINAGE SHALL SLOPE AT 1% MINIMUM").in_per_ft - 0.12).abs() < 1e-12);
        // Two falls in one note, each with its sizes.
        let n = slope_notes("SLOPE SANITARY PIPING 3\" AND SMALLER AT 1/4\" PER FOOT AND 4\" AND LARGER AT 1/8\" PER FOOT.");
        assert_eq!(n.len(), 2, "{n:?}");
        assert_eq!((n[0].in_per_ft, n[0].max_size_in, n[0].min_size_in), (0.25, Some(3.0), None));
        assert_eq!((n[1].in_per_ft, n[1].min_size_in, n[1].max_size_in), (0.125, Some(4.0), None));
        assert!(n.iter().all(|x| x.services == vec!["sanitary".to_string()]));
        // A mixed number and a quote mark on its unit.
        assert!((one("WASTE 1 1/2\" AND SMALLER: 1/4\"/FT").in_per_ft - 0.25).abs() < 1e-12);
        // Not a pipe's: a roof, a floor sloped to its drain, a trench, no number.
        for t in [
            "ROOF SLOPE 1/4\" PER FOOT TO ROOF DRAINS",
            "SLOPE FLOOR 1/8\" PER FOOT TO FLOOR DRAIN",
            "TRENCH'S SIDE SLOPES SHALL MEET OCCUPATIONAL SAFETY AND HEALTH STANDARDS",
            "SLOPE TOP CHORD OF TRUSSES AS SHOWN ON ARCH. ROOF PLAN",
            "SLOPE DN",
        ] {
            assert!(slope_notes(t).is_empty(), "{t}");
        }
        // A floor drain's words with a pipe's service named: still the pipe's.
        assert_eq!(one("ROUTE CONDENSATE TO FLOOR DRAIN AT 1/8\" PER FT").services, vec!["condensate".to_string()]);
        // The lines a note is joined round.
        assert!(slope_line("PROVIDE A MINIMUM 1/8\" PER FOOT") && slope_line("FOOT SLOPE AWAY FROM PTAC") && !slope_line("PROVIDE A BLANK PLATE"));
        // Hostile: long and odd text.
        let _ = slope_notes(&"1/0\" PER FT 99999999999/1 IN/FT % ".repeat(2000));
        let _ = slope_notes("/FT PER FOOT % 1/ / 0.0.0 IN/FT");
    }

    /// Q6760: the fall a gravity pipe is built with: the documents' note for its service and
    /// size where it asks at least the code's least fall, else the code's (the note kept as the
    /// design value); condensate at its own; a vent is no gravity drain.
    #[test]
    fn a_gravity_pipes_fall_is_the_notes_over_the_codes_least() {
        let none = DrainSlopes::default();
        assert_eq!(none.fall("sanitary", 2.0).map(|f| f.in_per_ft), Some(0.25));
        assert_eq!(none.fall("sanitary", 4.0).map(|f| f.in_per_ft), Some(0.125));
        let cd = none.fall("condensate", 0.75).unwrap_or_else(|| panic!("condensate"));
        assert!(cd.in_per_ft == 0.125 && cd.basis.contains("IMC 307.2.2"), "{cd:?}");
        assert!(none.fall("vent", 2.0).is_none() && none.fall("cold", 1.0).is_none());
        // A note asking more than the code governs; one limited to sizes before one that isn't.
        let notes = DrainSlopes::of_notes([
            ("P-1", "SANITARY 3\" AND SMALLER 1/4\" PER FOOT"),
            ("P-1", "SLOPE ALL DRAINAGE 1/8\" PER FOOT"),
            ("P-7", "CONDENSATE 1/4 IN/FT"),
        ]);
        let f = notes.fall("sanitary", 3.0).unwrap_or_else(|| panic!("san"));
        assert!(f.in_per_ft == 0.25 && f.basis.starts_with("P-1 note") && f.design.is_none(), "{f:?}");
        assert_eq!(notes.fall("sanitary", 4.0).map(|f| f.in_per_ft), Some(0.125));
        assert_eq!(notes.fall("condensate", 0.75).map(|f| f.in_per_ft), Some(0.25));
        // A note asking less than the code: the code's built, the note kept beside it.
        let flat = DrainSlopes::of_notes([("P-1", "SANITARY WASTE PIPING 1/16\" PER FOOT")]);
        let f = flat.fall("sanitary", 2.0).unwrap_or_else(|| panic!("flat"));
        assert!(f.in_per_ft == 0.25 && f.design.as_ref().is_some_and(|(v, _)| *v == 0.0625), "{f:?}");
        let mut r = run("SAN", "Level 1", vec![[0.0, 0.0], [120.0, 0.0]], 2.0, None);
        assert!(set_fall(&mut r, &f));
        assert!(r.slope_in_per_ft == 0.25 && r.corrections.iter().any(|c| c.key == "slope" && c.design.contains("0.0625")), "{:?}", r.corrections);
        // A drawn run's own steeper fall stays; its flatter one is corrected, its own kept.
        let mut steep = run("SAN", "Level 1", vec![[0.0, 0.0], [120.0, 0.0]], 2.0, None);
        steep.slope_in_per_ft = 0.5;
        assert!(!set_fall(&mut steep, &none.fall("sanitary", 2.0).unwrap_or_else(|| panic!("san"))) && steep.slope_in_per_ft == 0.5);
        let mut drawn_flat = run("SAN", "Level 1", vec![[0.0, 0.0], [120.0, 0.0]], 2.0, None);
        drawn_flat.slope_in_per_ft = 0.1;
        assert!(set_fall(&mut drawn_flat, &none.fall("sanitary", 2.0).unwrap_or_else(|| panic!("san"))));
        assert!(drawn_flat.corrections.iter().any(|c| c.key == "slope" && c.design == "0.1 in/ft" && c.corrected == "0.25 in/ft"));
    }

    /// Q6760 (fix-drain-pipe-no-slope): a 2 in waste branch 12 ft from a lavatory to a stack with
    /// the note "slope 1/4 in per ft", and a 3/4 in condensate line 20 ft from a PTAC with a
    /// detail "1/8 in/ft min", each drawn from the wrong end: each falls toward its outlet (3 in
    /// and 2.5 in), turned to run from its upstream end, and the model built from the spec falls
    /// the same, its pieces saying their slope and inverts. Before: both built dead level.
    #[test]
    fn gravity_drains_fall_toward_their_outlets_and_are_built_falling() {
        use cadaddy_walk3d::{Made, MepEquipment, MepSystem};
        let mut sp = spec();
        let sys = |name: &str, layer: &str| -> MepSystem {
            serde_json::from_value(json!({"name": name, "layer": layer, "kind": "pipe", "size_in": [2.0, 0.0], "bottom_ft": 0.0}))
                .unwrap_or_else(|e| panic!("{e}"))
        };
        sp.mep.systems = vec![sys("SAN", "P-SAN"), sys("CD", "M-CD")];
        // Level 2's plan sits 10,000 units over from Level 1's (its base point).
        let l2 = |x: f64, y: f64| [x + 10_000.0, y];
        let mut stack = run("SAN", "Level 1", vec![[200.0, 200.0]], 4.0, Some(20.0));
        stack.height_source = format!("stack from Level 1 through Level 3 ({STACK_GOES_BELOW})");
        let inferred = |mut r: MepRun, bottom: f64| {
            r.bottoms_ft = vec![bottom];
            r.height_source = "inferred".into();
            super::super::provenance::set_run(&mut r, Made::Inferred, "a rule");
            r
        };
        // Drawn from the stack out to the lavatory, and from the far end to the PTAC.
        let branch = inferred(run("SAN", "Level 2", vec![l2(200.0, 200.0), l2(344.0, 200.0)], 2.0, None), -0.5);
        let cd = inferred(run("CD", "Level 2", vec![l2(1000.0, 500.0), l2(1240.0, 500.0)], 0.75, None), 1.0);
        sp.mep.runs = vec![stack, branch, cd];
        sp.mep.equipment = vec![MepEquipment {
            tag: "PTAC-1".into(),
            kind: "ptac".into(),
            level: "Level 2".into(),
            min: l2(1240.0, 480.0),
            max: l2(1290.0, 520.0),
            height_ft: 1.5,
            ..MepEquipment::default()
        }];
        let slopes = DrainSlopes::of_notes([("P-1", "SLOPE 1/4 IN PER FT"), ("P-7", "CONDENSATE DRAIN: 1/8 IN/FT MIN")]);
        drainage(&mut sp, &slopes);
        let out = fall_to_outlets(&mut sp, &|a: &str, b: &str| a == b, &slopes);
        assert_eq!((out["runs"].as_u64(), out["reversed"].as_u64()), (Some(2), Some(2)), "{out}");
        let end_of = |r: &MepRun| {
            let n = r.points.len();
            let l = (r.points[n - 1][0] - r.points[n - 2][0]).hypot(r.points[n - 1][1] - r.points[n - 2][1]);
            r.bottoms_ft[n - 2] - segment_fall_ft(r, l, 12.0)
        };
        let san = &sp.mep.runs[1];
        assert_eq!(san.points.last(), Some(&l2(200.0, 200.0)), "the waste branch ends at its stack");
        assert_eq!(san.slope_in_per_ft, 0.25);
        assert!(((san.bottoms_ft[0] - end_of(san)) * 12.0 - 3.0).abs() < 1e-9, "3 in of fall: {san:?}");
        assert!(san.height_source.contains("toward its outlet: a stack or riser") && san.height_source.contains("P-1 note"), "{}", san.height_source);
        let cdr = &sp.mep.runs[2];
        assert_eq!(cdr.points.first(), Some(&l2(1240.0, 500.0)), "the condensate starts at its PTAC");
        assert_eq!(cdr.slope_in_per_ft, 0.125);
        assert!(((cdr.bottoms_ft[0] - end_of(cdr)) * 12.0 - 2.5).abs() < 1e-9, "2.5 in of fall: {cdr:?}");
        assert!(cdr.height_source.contains("free end"), "{}", cdr.height_source);
        let check = slope_check(&sp, &slopes);
        assert_eq!(
            (check["gravity_runs"].as_u64(), check["flatter_than_required"].as_u64(), check["rising_along_flow"].as_u64()),
            (Some(2), Some(0), Some(0)),
            "{check}"
        );
        // A rerun turns and lowers nothing again.
        let before = sp.mep.runs.clone();
        drainage(&mut sp, &slopes);
        let again = fall_to_outlets(&mut sp, &|a: &str, b: &str| a == b, &slopes);
        assert_eq!(again["reversed"].as_u64(), Some(0), "{again}");
        assert_eq!(
            sp.mep.runs.iter().map(|r| (&r.points, &r.bottoms_ft)).collect::<Vec<_>>(),
            before.iter().map(|r| (&r.points, &r.bottoms_ft)).collect::<Vec<_>>()
        );
        // Built: each pipe falls along it, its pieces carrying their slope and inverts.
        let mut d = Drawing::default();
        super::super::mep::build(&mut d, &sp);
        let mut seen = 0;
        for e in d.model.iter() {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { continue };
            // The horizontal pipes (the stack and the fittings are short in plan).
            let xs: Vec<f64> = m.vertices.iter().map(|v| v.x).collect();
            let (x0, x1) = (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            if x1 - x0 < 100.0 {
                continue;
            }
            // The pipe's bottom at a place along it (Level 2's floor at 120 units).
            let low_at = |x: f64| m.vertices.iter().filter(|v| (v.x - x).abs() < 1e-6).map(|v| v.z).fold(f64::INFINITY, f64::min);
            let ps = props::read(&e.common.xdata);
            let (start, end) = (ps.get("invert_start").and_then(|p| p.value.as_f64()), ps.get("invert_end").and_then(|p| p.value.as_f64()));
            let slope = ps.get("slope").and_then(|p| p.value.as_f64());
            if x0 < 10_500.0 {
                // The waste branch: 3 in lower at the stack (x 10,200) than at the lavatory.
                assert!((low_at(10_344.0) - low_at(10_200.0) - 3.0).abs() < 1e-6, "waste fall {} {}", low_at(10_344.0), low_at(10_200.0));
                assert_eq!((slope, start, end), (Some(0.25), Some(-0.5), Some(-0.75)));
            } else {
                // The condensate: 2.5 in lower at its far end than at the PTAC.
                assert!((low_at(11_240.0) - low_at(11_000.0) - 2.5).abs() < 1e-6, "condensate fall {} {}", low_at(11_240.0), low_at(11_000.0));
                assert_eq!(slope, Some(0.125));
            }
            seen += 1;
        }
        assert_eq!(seen, 2, "both pipes built with their fall");
    }

    /// Q6760: the model build's last pass: a run a later step laid with no fall (a storm line
    /// the underground plan adds) takes the code's, and a sloped run a later step cut into a jog
    /// with one height per piece falls along it again, never stepping back up; a rerun changes
    /// nothing.
    #[test]
    fn the_last_pass_settles_what_later_steps_laid_or_moved() {
        use cadaddy_walk3d::MepSystem;
        let mut sp = spec();
        let sys = |name: &str, layer: &str| -> MepSystem {
            serde_json::from_value(json!({"name": name, "layer": layer, "kind": "pipe", "size_in": [2.0, 0.0], "bottom_ft": 0.0}))
                .unwrap_or_else(|e| panic!("{e}"))
        };
        sp.mep.systems = vec![sys("SAN", "P-SAN"), sys("P-UG-ST", "P-UG-ST")];
        let l2 = |x: f64, y: f64| [x + 10_000.0, y];
        let mut stack = run("SAN", "Level 1", vec![[200.0, 200.0]], 4.0, Some(20.0));
        stack.height_source = format!("stack ({STACK_GOES_BELOW})");
        // A sloped arm a later step cut into a jog, each piece at the arm's first height.
        let mut arm =
            run("SAN", "Level 2", vec![l2(400.0, 200.0), l2(300.0, 200.0), l2(300.0, 260.0), l2(200.0, 260.0), l2(200.0, 200.0)], 2.0, None);
        arm.bottoms_ft = vec![-0.4; 4];
        arm.slope_in_per_ft = 0.25;
        arm.height_source =
            format!("inferred (fixture arm to its SAN riser: LAV){FALLS_MARK}0.25{FALLS_TOWARD}its run{FALLS_BASIS}P-1 note \"SLOPE 1/4\"");
        // A storm line laid after the drainage step: level, no fall, a stub up at one end.
        let mut storm = run("P-UG-ST", "Level 1", vec![[900.0, 750.0], [900.0, 470.0]], 2.0, None);
        storm.bottoms_ft = vec![-2.0];
        let mut stub = run("P-UG-ST", "Level 1", vec![[900.0, 470.0]], 2.0, Some(0.5));
        stub.bottoms_ft = vec![-2.0];
        sp.mep.runs = vec![stack, arm, storm, stub];
        assert_eq!(slope_check(&sp, &DrainSlopes::default())["rising_along_flow"].as_u64(), Some(1));
        let (changed, out) = settle_falls(&mut sp, &|a: &str, b: &str| a == b);
        assert!(changed, "{out}");
        assert_eq!(out["given_a_fall"].as_u64(), Some(1), "{out}");
        let check = slope_check(&sp, &DrainSlopes::default());
        assert_eq!((check["flatter_than_required"].as_u64(), check["rising_along_flow"].as_u64()), (Some(0), Some(0)), "{check}");
        // The arm falls on along its jog to the stack; its note's basis is kept.
        let a = &sp.mep.runs[1];
        assert_eq!(a.points.last(), Some(&l2(200.0, 200.0)));
        assert!(a.bottoms_ft.windows(2).all(|w| w[1] < w[0]), "{:?}", a.bottoms_ft);
        assert!(a.height_source.contains("P-1 note"), "{}", a.height_source);
        // The storm line falls away from the stub standing on it, at the code's least fall.
        let st = &sp.mep.runs[2];
        assert_eq!((st.slope_in_per_ft, st.points.last()), (0.25, Some(&[900.0, 750.0])), "{st:?}");
        // A rerun changes nothing.
        let (again, _) = settle_falls(&mut sp, &|a: &str, b: &str| a == b);
        assert!(!again);
        // A storm line laid after the build: it alone takes its fall, what is built stays.
        let built = sp.mep.runs.clone();
        let mut late = run("P-UG-ST", "Level 1", vec![[600.0, 300.0], [900.0, 300.0]], 2.0, None);
        late.bottoms_ft = vec![-2.0];
        sp.mep.runs.push(late);
        let got = settle_new_falls(&mut sp, 1, &|a: &str, b: &str| a == b).unwrap_or_else(|| panic!("settled"));
        assert!(got.len() == 1 && got[0].slope_in_per_ft == 0.25 && got[0].height_source.contains(FALLS_MARK), "{got:?}");
        assert_eq!(sp.mep.runs.get(..built.len()), Some(built.as_slice()));
        assert_eq!(sp.mep.runs.last(), got.first());
        // Water laid late: nothing to settle.
        sp.mep.runs.push(run("CW", "Level 1", vec![[0.0, 0.0], [100.0, 0.0]], 1.0, None));
        assert!(settle_new_falls(&mut sp, 1, &|a: &str, b: &str| a == b).is_none());
    }

    /// One room (inches) on Level 2: a lavatory (20 in deep) and a water closet with their backs
    /// against a 2x4 partition (4.5 in with its board) along y 0, a side wall along x 0, and a
    /// sink standing in the room 7 ft off any wall; cold and hot water and the vent over the
    /// ceiling across the room, the waste main under the floor.
    fn wet_wall_room() -> (BuildingSpec, Vec<LegFixture>, Vec<PlanWall>) {
        let mut sp = spec();
        for name in ["CW", "HW", "SAN", "V"] {
            sp.mep.systems.push(
                serde_json::from_value(json!({"name": name, "kind": "pipe", "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                    .unwrap_or_else(|e| panic!("{e}")),
            );
        }
        for (system, y, size, bottom) in [("CW", 60.0, 1.0, 9.3), ("HW", 66.0, 0.75, 9.3), ("V", 54.0, 2.0, 9.2), ("SAN", 40.0, 3.0, -0.8)] {
            let mut r = run(system, "Level 2", vec![[0.0, y], [144.0, y]], size, None);
            r.bottoms_ft = vec![bottom];
            sp.mep.runs.push(r);
        }
        let fixture = |what: &str, words: &str, at: [f64; 2]| {
            let (lines, _) = fixture_lines(words);
            LegFixture { level: "Level 2".into(), at, what: what.into(), words: words.into(), lines, sizes: BTreeMap::new() }
        };
        let fixtures = vec![
            fixture("L-1", "L-1 LAVATORY", [30.0, 2.25 + 10.0]),
            fixture("WC-1", "WC-1 WATER CLOSET", [72.0, 2.25 + 14.0]),
            fixture("S-1", "S-1 SINK", [100.0, 90.0]),
        ];
        let wall = |a: [f64; 2], b: [f64; 2]| PlanWall { level: "Level 2".into(), a, b, thick: 4.5 };
        (sp, fixtures, vec![wall([0.0, 0.0], [144.0, 0.0]), wall([0.0, 0.0], [0.0, 120.0])])
    }

    /// The vertical legs laid since `n0`: system, point, bottom, top.
    fn legs_since(sp: &BuildingSpec, n0: usize) -> Vec<(String, [f64; 2], f64, f64)> {
        sp.mep.runs.iter().skip(n0).filter_map(|r| Some((r.system.clone(), *r.points.first()?, *r.bottoms_ft.first()?, r.top_ft?))).collect()
    }

    #[test]
    fn a_fixtures_water_and_vent_legs_stand_in_the_wall_behind_it_not_in_the_room() {
        let (mut sp, fixtures, walls) = wet_wall_room();
        let n0 = sp.mep.runs.len();
        let same = |a: &str, b: &str| a == b;
        let out = fixture_legs(&mut sp, &fixtures, &walls, &same, &DrainSlopes::default());
        let legs = legs_since(&sp, n0);
        let leg = |sys: &str, near: [f64; 2]| {
            legs.iter()
                .find(|(s, p, ..)| s == sys && (p[0] - near[0]).hypot(p[1] - near[1]) <= 24.0)
                .map(|(_, p, b, t)| (*p, *b, *t))
                .unwrap_or_else(|| panic!("no {sys} leg near {near:?}: {legs:?} {out}"))
        };
        let in_partition = |p: [f64; 2]| p[1].abs() <= 2.25 + 1e-9 && (0.0..=144.0).contains(&p[0]);
        // CHECK: every vertical water and vent leg of the lavatory and the water closet lies in
        // the partition, at the fixture's place along it: hot on the left, cold on the right as
        // one faces it (the sink and the side wall 30 in off take none).
        for (sys, x) in [("CW", 26.0), ("HW", 34.0), ("V", 30.0), ("SAN", 30.0)] {
            let (p, ..) = leg(sys, [30.0, 12.25]);
            assert!(in_partition(p) && (p[0] - x).abs() < 1e-9 && p[1].abs() < 1e-9, "lavatory {sys} leg at {p:?}, not in the wall at x {x}: {out}");
        }
        for (sys, x) in [("CW", 68.0), ("V", 72.0)] {
            let (p, ..) = leg(sys, [72.0, 16.25]);
            assert!(in_partition(p) && (p[0] - x).abs() < 1e-9, "water closet {sys} leg at {p:?}: {out}");
        }
        // Only the water closet's floor outlet drops at the fixture.
        let (p, b, t) = leg("SAN", [72.0, 16.25]);
        assert!(p == [72.0, 16.25] && b < 0.0 && t == 0.0, "the closet's waste through the floor at its outlet: {p:?} {b} {t}");
        // The lavatory's legs run from its rough-in: its cold water up from 21 in, its vent up and
        // its waste down from the trap arm (18 in, fallen a little to the wall).
        let (_, b, _) = leg("CW", [30.0, 12.25]);
        assert!((b - 21.0 / 12.0).abs() < 1e-9, "{b}");
        let ((_, vb, _), (_, _, st)) = (leg("V", [30.0, 12.25]), leg("SAN", [30.0, 12.25]));
        assert!((vb - 1.5).abs() < 1e-9 && st < 1.5 && st > 1.5 - 0.05, "vent from {vb}, waste to {st}");
        // Each stub-out reaches from the fixture to its leg in the wall at its rough-in.
        let stubs: Vec<&MepRun> = sp.mep.runs.iter().skip(n0).filter(|r| r.height_source.contains("stub-out")).collect();
        let stub = |sys: &str, from: [f64; 2], to: [f64; 2]| {
            stubs.iter().any(|r| r.system == sys && r.points == vec![from, to] && r.made == cadaddy_walk3d::Made::Inferred && !r.basis.is_empty())
        };
        assert!(stub("CW", [30.0, 12.25], [26.0, 0.0]) && stub("HW", [30.0, 12.25], [34.0, 0.0]), "{stubs:?}");
        assert!(stub("SAN", [30.0, 12.25], [30.0, 0.0]) && stub("CW", [72.0, 16.25], [68.0, 0.0]), "{stubs:?}");
        assert_eq!((out["in_wall"].as_u64(), out["stub_outs"].as_u64()), (Some(6), Some(4)), "{out}");
        // The sink with no wall in reach keeps its legs at it, counted and listed, never silently.
        assert_eq!(out["free_standing"], 4, "{out}");
        assert!(out["free_listed"].as_array().is_some_and(|a| a.iter().any(|s| s.as_str().is_some_and(|s| s.contains("S-1")))), "{out}");
        assert!(out["basis"].as_str().is_some_and(|b| b.contains("never stands free")), "{out}");
        // A rerun lays nothing more.
        let n1 = sp.mep.runs.len();
        let again = fixture_legs(&mut sp, &fixtures, &walls, &same, &DrainSlopes::default());
        assert_eq!(sp.mep.runs.len(), n1, "{again}");
    }

    #[test]
    fn an_inferred_leg_in_a_panel_moves_clear_of_it_and_its_stub_goes_with_it() {
        let (mut sp, fixtures, walls) = wet_wall_room();
        let n0 = sp.mep.runs.len();
        let same = |a: &str, b: &str| a == b;
        let _ = fixture_legs(&mut sp, &fixtures, &walls, &same, &DrainSlopes::default());
        // A 14 in panel recessed in the partition behind the lavatory, 4 ft to 6 ft up.
        let panel: GearBox = ("Level 2".into(), [20.0, -1.75], [34.0, 1.75], [4.0, 6.0]);
        let drawn = sp.mep.runs.get(..n0).map(<[MepRun]>::to_vec).unwrap_or_default();
        let moved = legs_clear_of_boxes(&mut sp, std::slice::from_ref(&panel), &same);
        // The lavatory's cold, hot and vent legs pass the panel's height; its waste leg, under
        // the trap arm, doesn't.
        assert_eq!(moved, 3);
        let legs = legs_since(&sp, n0);
        let inside = |p: [f64; 2]| p[0] > 20.0 - 0.5 && p[0] < 34.0 + 0.5 && p[1].abs() < 1.75 + 0.5;
        for (sys, p, b, t) in &legs {
            assert!(!(inside(*p) && *t > 4.0 && *b < 6.0), "{sys} leg still in the panel at {p:?}");
        }
        // Each along the wall past the panel's nearer end, an inch and half its pipe clear (no
        // pipe here is over 2 in).
        let past = |sys: &str, end: f64, side: f64| {
            legs.iter().find(|(s, p, ..)| s == sys && p[1].abs() < 1e-9 && (1.0 - 1e-9..=2.0 + 1e-9).contains(&((p[0] - end) * side))).map(|x| x.1)
        };
        let (Some(cw), Some(_), Some(v)) = (past("CW", 20.0, -1.0), past("HW", 34.0, 1.0), past("V", 34.0, 1.0)) else {
            panic!("not moved past the panel's nearer end: {legs:?}")
        };
        assert!(legs.iter().any(|(s, p, ..)| s == "SAN" && *p == [30.0, 0.0]), "the waste leg stays: {legs:?}");
        // The stub-outs and arms end at the legs where they stand now.
        let cw_stub =
            sp.mep.runs.iter().find(|r| r.system == "CW" && r.height_source.contains("stub-out") && r.points.first() == Some(&[30.0, 12.25]));
        assert_eq!(cw_stub.and_then(|r| r.points.last()), Some(&cw));
        assert!(sp.mep.runs.iter().skip(n0).any(|r| r.system == "V" && r.points.len() == 2 && r.points.first() == Some(&v)), "the vent's arm");
        // The drawn runs never move.
        assert_eq!(sp.mep.runs.get(..n0).map(<[MepRun]>::to_vec).unwrap_or_default(), drawn);
    }

    /// Three storeys and a roof over them; a 4 in waste stack from the lowest floor up (on below
    /// the slab), the drains of each storey's wet wall beside it, and a water closet there on each
    /// storey; the vent stack the riser diagram draws beside the waste stack, the plans marking
    /// it on the top storey only (as a stack through that storey).
    fn vent_stack_building() -> (BuildingSpec, Vec<LegFixture>) {
        let mut sp = spec();
        sp.levels.push(Level {
            name: "Roof".into(),
            elevation_ft: 32.0,
            height_ft: 0.0,
            ceiling_ft: 0.0,
            region: Some([30_000.0, 0.0, 35_000.0, 5000.0]),
            base: Some([30_100.0, 100.0]),
            attr: None,
            sheet: None,
        });
        for name in ["SAN", "V", "CW"] {
            sp.mep.systems.push(
                serde_json::from_value(json!({"name": name, "kind": "pipe", "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                    .unwrap_or_else(|e| panic!("{e}")),
            );
        }
        let mut waste = run("SAN", "Level 1", vec![[700.0, 700.0]], 4.0, Some(30.0));
        waste.height_source = format!("stack from Level 1 through Level 3 ({STACK_GOES_BELOW})");
        sp.mep.runs.push(waste);
        let mut vent = run("V", "Level 3", vec![[20_712.0, 700.0]], 2.0, Some(10.0));
        vent.height_source = "stack through the storey".into();
        sp.mep.runs.push(vent);
        let mut fixtures = Vec::new();
        for (k, level) in ["Level 1", "Level 2", "Level 3"].iter().enumerate() {
            let x = 10_000.0 * k as f64;
            let mut drain = run("SAN", level, vec![[x + 400.0, 700.0], [x + 700.0, 700.0]], 3.0, None);
            drain.bottoms_ft = vec![if k == 0 { -1.5 } else { -0.8 }];
            sp.mep.runs.push(drain);
            let (lines, _) = fixture_lines("WATER CLOSET");
            fixtures.push(LegFixture {
                level: (*level).into(),
                at: [x + 760.0, 730.0],
                what: "WATER CLOSET".into(),
                words: "WATER CLOSET".into(),
                lines,
                sizes: BTreeMap::new(),
            });
        }
        (sp, fixtures)
    }

    /// The vent arms joining a vent stack, by storey.
    fn vent_branches(sp: &BuildingSpec) -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        for r in sp.mep.runs.iter().filter(|r| r.system == "V" && r.points.len() == 2 && r.height_source.contains("to its V riser")) {
            *m.entry(r.level.clone()).or_default() += 1;
        }
        m
    }

    #[test]
    fn a_vent_stack_runs_down_through_the_storeys_it_vents_from_its_drain_to_the_roof_and_takes_each_floors_vent() {
        let same = |a: &str, b: &str| a == b;
        // Before: the vent stack stands on the top storey's floor only, so the lower storeys'
        // water closets have no vent stack to join (vented only through the waste stack).
        let (mut before, fixtures) = vent_stack_building();
        fixture_legs(&mut before, &fixtures, &[], &same, &DrainSlopes::default());
        assert_eq!(vent_branches(&before).len(), 1, "{:?}", vent_branches(&before));

        let (mut sp, fixtures) = vent_stack_building();
        let out = vent_stacks(&mut sp, &same);
        assert_eq!(
            (out["carried_down"].as_u64(), out["base_on_drainage_stack"].as_u64(), out["through_roof"].as_u64()),
            (Some(1), Some(1), Some(1)),
            "{out}"
        );
        let stacks: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.system == "V" && r.points.len() == 1).collect();
        assert_eq!(stacks.len(), 1);
        let v = stacks[0];
        // One stack from its connection into the waste stack under the lowest slab (the rule's
        // invert) up through the roof (6 in over it).
        // It stays filed under the storey whose plan draws it, at its place there.
        assert_eq!(v.level, "Level 3");
        assert_eq!(v.points, vec![[20_712.0, 700.0]]);
        assert!((v.bottoms_ft[0] + 21.5).abs() < 1e-9, "{:?}", v.bottoms_ft);
        assert!((v.top_ft.unwrap_or(0.0) - 12.5).abs() < 1e-9, "{:?}", v.top_ft);
        assert!(v.height_source.contains(VENT_BASE) && v.height_source.contains("through the roof"), "{}", v.height_source);
        // The drawn stack keeps its design base and top beside the built ones.
        let keys: Vec<&str> = v.corrections.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, vec!["bottom", "top"]);
        assert!(v.corrections[0].design.contains("20.00 ft") && v.corrections[1].design.contains("30.00 ft"), "{:?}", v.corrections);
        // The level arm from its base into the waste stack, inferred.
        let base: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.height_source.starts_with(VENT_BASE_ARM)).collect();
        assert_eq!(base.len(), 1);
        assert_eq!(base[0].points, vec![[712.0, 700.0], [700.0, 700.0]]);
        assert_eq!(base[0].made, cadaddy_walk3d::Made::Inferred);
        // Each storey's water closet vent joins it on its own storey.
        fixture_legs(&mut sp, &fixtures, &[], &same, &DrainSlopes::default());
        assert_eq!(vent_branches(&sp), BTreeMap::from([("Level 1".to_string(), 1), ("Level 2".to_string(), 1), ("Level 3".to_string(), 1)]));
        let bases = vent_stack_bases(&mut sp, &same);
        assert_eq!(bases["open_ends"], 0, "{bases}");
        assert_eq!(bases["branches_by_storey"], json!({"Level 1": 1, "Level 2": 1, "Level 3": 1}));
        // A rerun changes nothing.
        let n = sp.mep.runs.len();
        let again = vent_stacks(&mut sp, &same);
        assert_eq!(
            (again["carried_down"].as_u64(), again["through_roof"].as_u64(), again["base_arms"].as_u64()),
            (Some(0), Some(0), Some(0)),
            "{again}"
        );
        assert_eq!(sp.mep.runs.len(), n);
    }

    #[test]
    fn a_vent_stack_drawn_on_every_floor_never_stands_open_on_the_slab() {
        let same = |a: &str, b: &str| a == b;
        let (mut sp, _) = vent_stack_building();
        // The vent stack drawn on each floor's plan: one riser from the lowest floor.
        sp.mep.runs.retain(|r| r.system != "V");
        for k in 0..3 {
            sp.mep.runs.push(run("V", &format!("Level {}", k + 1), vec![[10_000.0 * k as f64 + 712.0, 700.0]], 2.0, Some(10.0)));
        }
        continuous_risers(&mut sp);
        let v = sp.mep.runs.iter().find(|r| r.system == "V").map(|r| r.bottoms_ft.clone());
        assert_eq!(v, Some(vec![0.0]), "before: on the slab");
        vent_stacks(&mut sp, &same);
        let v: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.system == "V" && r.points.len() == 1).collect();
        assert_eq!(v.len(), 1);
        assert!(v[0].bottoms_ft[0] < 0.0 && v[0].height_source.contains(VENT_BASE), "{:?} {}", v[0].bottoms_ft, v[0].height_source);
    }

    #[test]
    fn a_vent_stack_with_no_drain_at_its_foot_starts_at_its_lowest_branch_and_one_with_none_is_an_open_end() {
        let same = |a: &str, b: &str| a == b;
        let mut sp = spec();
        for name in ["SAN", "V", "CW", "HW"] {
            sp.mep.systems.push(
                serde_json::from_value(json!({"name": name, "kind": "pipe", "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                    .unwrap_or_else(|e| panic!("{e}")),
            );
        }
        // A vent stack on the two lower floors, a lavatory beside it on each; another far off with
        // nothing near it.
        sp.mep.runs.push(run("V", "Level 1", vec![[700.0, 700.0]], 2.0, Some(10.0)));
        sp.mep.runs.push(run("V", "Level 2", vec![[10_700.0, 700.0]], 2.0, Some(10.0)));
        sp.mep.runs.push(run("V", "Level 1", vec![[3000.0, 3000.0]], 2.0, Some(10.0)));
        continuous_risers(&mut sp);
        let out = vent_stacks(&mut sp, &same);
        assert_eq!(out["base_at_branch_pending"], 2, "{out}");
        let fixtures: Vec<LegFixture> = ["Level 1", "Level 2"]
            .iter()
            .enumerate()
            .map(|(k, level)| LegFixture {
                level: (*level).into(),
                at: [10_000.0 * k as f64 + 740.0, 720.0],
                what: "LAVATORY".into(),
                words: "LAVATORY".into(),
                lines: vec!["V".into()],
                sizes: BTreeMap::new(),
            })
            .collect();
        fixture_legs(&mut sp, &fixtures, &[], &same, &DrainSlopes::default());
        let bases = vent_stack_bases(&mut sp, &same);
        assert_eq!((bases["base_at_branch"].as_u64(), bases["open_ends"].as_u64()), (Some(1), Some(1)), "{bases}");
        assert_eq!(bases["open_listed"].as_array().map(Vec::len), Some(1));
        // It starts at the lavatory vent joining it on the lowest floor (its trap's height).
        let near = sp.mep.runs.iter().find(|r| r.system == "V" && r.points == vec![[700.0, 700.0]] && r.top_ft.is_some());
        let lo = near.map(|r| r.bottoms_ft[0]).unwrap_or(f64::NAN);
        assert!(lo > 1.0 && lo < 2.0, "{lo}");
        assert!(near.is_some_and(|r| r.corrections.iter().any(|c| c.key == "bottom")));
    }
}
