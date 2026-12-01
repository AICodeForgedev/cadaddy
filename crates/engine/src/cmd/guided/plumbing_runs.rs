//! Plumbing: fixtures, water and drain, stacks, risers and fixture legs.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

/// One unit type's plumbing set (Q6317): its rooms and the bath fixtures by kind most of them hold.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(super) struct UnitPlumbingSet {
    pub(super) unit_type: String,
    pub(super) rooms: usize,
    pub(super) set: BTreeMap<String, usize>,
    /// How many of its rooms hold that set.
    pub(super) holding: usize,
}

/// A room of a unit type whose plumbing is not its type's set (Q6317): what it holds, the set's
/// kinds it has none of, and the kinds it holds another number of (`2 water closet (set 1)`, or
/// `1 shower (set 0)` for a kind the set hasn't), with how many of the type's rooms hold the set
/// (the set is what most hold, not what the plans must show: a reader sees how sure it is).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(super) struct UnitPlumbingOff {
    pub(super) room: String,
    pub(super) level: String,
    pub(super) unit_type: String,
    pub(super) holds: BTreeMap<String, usize>,
    pub(super) type_set: BTreeMap<String, usize>,
    pub(super) missing: Vec<String>,
    pub(super) counts_off: Vec<String>,
    pub(super) type_rooms: usize,
    pub(super) type_holding: usize,
}

impl UnitPlumbingOff {
    /// `Level 3 room 517 (SUITE TWIN): no lavatory; 2 water closet (set 1) (its type's set, held by
    /// 40 of 42 rooms: 1 lavatory, 1 tub, 1 water closet)`.
    pub(super) fn line(&self) -> String {
        let mut said = Vec::new();
        if !self.missing.is_empty() {
            said.push(format!("no {}", self.missing.join(", ")));
        }
        if !self.counts_off.is_empty() {
            said.push(self.counts_off.join(", "));
        }
        let set: Vec<String> = self.type_set.iter().map(|(k, n)| format!("{n} {k}")).collect();
        format!(
            "{} room {} ({}): {} (its type's set, held by {} of {} rooms: {})",
            self.level,
            self.room,
            self.unit_type,
            said.join("; "),
            self.type_holding,
            self.type_rooms,
            set.join(", ")
        )
    }
}

/// The per-unit-type plumbing check (Q6317): the units of one type carry one plumbing set, their
/// enlarged plan's (a mirrored unit the same set). For each type of room to sleep in (a guest room,
/// a dwelling unit: [`sleeping_room`]) with two rooms or more, each room's bath fixtures by kind
/// (the family its schedule row's fixture names, `names`: tag → fixture; [`super::fixturefit::family_of`];
/// floor drains, cleanouts and stacks are no bath fixture) against the set most of its rooms hold
/// (of two sets as common, the fuller: a fixture lost is likelier than one added). A room's
/// fixtures are the ones the build booked to it, else the ones inside its outline, on its storey.
/// Each type's set, and every room off its type's.
pub(super) fn unit_plumbing_check(
    job: &GuidedJob,
    devices: &[super::readers::ReadDevice],
    names: &BTreeMap<String, String>,
) -> (Vec<UnitPlumbingSet>, Vec<UnitPlumbingOff>) {
    let rules = super::fixturefit::rules();
    let rooms = job_rooms(job);
    let (types, _) = room_types(&rooms);
    let fixtures: Vec<(&super::readers::ReadDevice, String)> = devices
        .iter()
        .filter(|dv| dv.kind == Kind::PlumbingFixtureWords)
        .filter_map(|dv| {
            let name = names.get(dv.tag.trim())?;
            Some((dv, super::fixturefit::family_of(rules, name)?.1.fixture.clone()))
        })
        .take(MAX_STAMPED)
        .collect();
    let (mut sets, mut off) = (Vec::new(), Vec::new());
    if fixtures.is_empty() {
        return (sets, off);
    }
    for words in types.iter().filter(|w| sleeping_room(w)) {
        let label = words.iter().cloned().collect::<Vec<_>>().join(" ");
        let held: Vec<(String, String, BTreeMap<String, usize>)> = rooms
            .iter()
            .enumerate()
            .filter(|(_, (name, ..))| type_words(name, None) == *words)
            .take(MAX_STAMPED)
            .map(|(i, (name, level, outline, number))| {
                let room = stamped_room(name, number, i);
                let mut by: BTreeMap<String, usize> = BTreeMap::new();
                for (dv, kind) in &fixtures {
                    let mine = same_storey(&dv.level, level)
                        && if dv.room.trim().is_empty() {
                            cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]))
                        } else {
                            dv.room == room
                        };
                    if mine {
                        *by.entry(kind.clone()).or_default() += 1;
                    }
                }
                (room, level.clone(), by)
            })
            .collect();
        if held.len() < 2 {
            continue;
        }
        let mut count: BTreeMap<&BTreeMap<String, usize>, usize> = BTreeMap::new();
        for (_, _, by) in &held {
            *count.entry(by).or_default() += 1;
        }
        let total = |m: &BTreeMap<String, usize>| m.values().sum::<usize>();
        let Some((set, holding)) = count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(total(a.0).cmp(&total(b.0))).then(b.0.cmp(a.0))) else {
            continue;
        };
        // A type none of whose rooms the plans give a bath fixture (none has a schedule): nothing to hold to.
        if set.is_empty() {
            continue;
        }
        let set = set.clone();
        for (room, level, by) in &held {
            if *by == set {
                continue;
            }
            let missing: Vec<String> = set.keys().filter(|k| !by.contains_key(*k)).cloned().collect();
            let counts_off: Vec<String> = by
                .iter()
                .filter_map(|(k, n)| {
                    let m = set.get(k).copied().unwrap_or(0);
                    (*n != m && *n > 0).then(|| format!("{n} {k} (set {m})"))
                })
                .collect();
            off.push(UnitPlumbingOff {
                room: room.clone(),
                level: level.clone(),
                unit_type: label.clone(),
                holds: by.clone(),
                type_set: set.clone(),
                missing,
                counts_off,
                type_rooms: held.len(),
                type_holding: holding,
            });
        }
        sets.push(UnitPlumbingSet { unit_type: label, rooms: held.len(), set, holding });
    }
    (sets, off)
}

/// The levels whose plans draw drainage (sanitary, or the vents of a waste and vent plan: fixtures
/// drained there) but no domestic water (cold, hot, hot-water return), in order of first
/// appearance. A roof's vents and storm drains alone need no water (`roof`: whether a level is
/// the roof). `floor_plan`: whether a run was read from a floor's plan; a typical room's enlarged
/// plan draws that room's branches, not the floor's water (its mains).
pub(super) fn levels_without_water(
    runs: &[cadaddy_walk3d::MepRun],
    floor_plan: &dyn Fn(&cadaddy_walk3d::MepRun) -> bool,
    roof: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut order: Vec<&str> = Vec::new();
    let mut water: BTreeSet<&str> = BTreeSet::new();
    for r in runs {
        let drained = r.system == "SAN" || (r.system == "V" && !roof(&r.level));
        if drained && !order.contains(&r.level.as_str()) {
            order.push(&r.level);
        }
        if cadaddy_mepfix::wordrules::words("pipes.water_systems").contains(&r.system.as_str()) && floor_plan(r) {
            water.insert(&r.level);
        }
    }
    order.into_iter().filter(|l| !water.contains(l)).map(str::to_string).collect()
}

/// A level's storey: the digits of its name (`Level 2`, `2`, `L2` are one storey), else its name.
pub(super) fn storey_key(l: &str) -> String {
    let d: String = l.chars().filter(char::is_ascii_digit).collect();
    if d.is_empty() { l.trim().to_ascii_uppercase() } else { d }
}

/// Whether two level names are one storey ([`storey_key`]).
pub(crate) fn same_storey(a: &str, b: &str) -> bool {
    storey_key(a) == storey_key(b)
}

/// The rooms of a storey for [`super::waterfill`]: each one's type words and outline.
pub(super) fn area_rooms(rooms: &[JobRoom], storey: &str) -> Vec<super::waterfill::AreaRoom> {
    rooms
        .iter()
        .filter(|(_, l, ..)| storey_key(l) == storey)
        .map(|(name, _, o, number)| super::waterfill::AreaRoom {
            words: type_words(name, None),
            outline: o.iter().map(|p| [p.x, p.y]).collect(),
            label: if number.is_empty() { name.clone() } else { format!("{name} {number}") },
        })
        .collect()
}

/// Each room's rooms on the other storeys that it stacks with ([`super::waterfill::stacked_rooms`]:
/// the same type at the same place once the two floors' plans are laid over each other), in the
/// rules data's order (`stack_on`: the storeys below, nearest first, then above): each by its
/// place in `rooms` with the move that takes a point of it onto this room's floor. A room of a
/// storey that stacks with none has none: another floor's room is never this one's.
pub(super) fn room_stacking(rooms: &[JobRoom], upf: f64, stack_on: &[String]) -> Vec<Vec<(usize, [f64; 2])>> {
    let mut out: Vec<Vec<(usize, [f64; 2])>> = vec![Vec::new(); rooms.len()];
    let mut storeys: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, (_, level, _, _)) in rooms.iter().enumerate() {
        storeys.entry(storey_key(level)).or_default().push(i);
    }
    if storeys.len() < 2 {
        return out;
    }
    let area = |idx: &[usize]| -> Vec<super::waterfill::AreaRoom> {
        idx.iter()
            .filter_map(|i| rooms.get(*i))
            .map(|(name, _, o, number)| super::waterfill::AreaRoom {
                words: type_words(name, None),
                outline: o.iter().map(|p| [p.x, p.y]).collect(),
                label: if number.is_empty() { name.clone() } else { format!("{name} {number}") },
            })
            .collect()
    };
    let height = |k: &str| k.parse::<f64>().ok();
    for (here, mine_idx) in &storeys {
        let mine = area(mine_idx);
        // The other storeys in the rules' order: below (nearest first), then above.
        let mut order: Vec<&String> = Vec::new();
        for side in stack_on {
            let mut v: Vec<(f64, &String)> = storeys
                .keys()
                .filter(|k| *k != here)
                .filter_map(|k| Some((height(k)? - height(here)?, k)))
                .filter(|(d, _)| if side == "below" { *d < 0.0 } else { side == "above" && *d > 0.0 })
                .collect();
            v.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
            order.extend(v.into_iter().map(|(_, k)| k).filter(|k| !order.contains(k)).collect::<Vec<_>>());
        }
        for there in order {
            let Some(their_idx) = storeys.get(there) else { continue };
            let Some((off, pairs)) = super::waterfill::stacked_rooms(&mine, &area(their_idx), upf) else { continue };
            for (a, hit) in pairs.iter().enumerate() {
                if let (Some(i), Some(j)) = (mine_idx.get(a), hit.and_then(|h| their_idx.get(h)))
                    && let Some(slot) = out.get_mut(*i)
                {
                    slot.push((*j, off));
                }
            }
        }
    }
    out
}

/// The floors a level with no water plan may be piped like, in the rules data's order (`below`:
/// the storeys under it, nearest first; `above`: over it): each with drawn floor-plan water
/// (`floor_plan`), its rooms and those runs.
pub(super) fn water_sources(
    sp: &cadaddy_walk3d::BuildingSpec,
    rooms: &[JobRoom],
    level: &str,
    floor_plan: &dyn Fn(&cadaddy_walk3d::MepRun) -> bool,
    fill: &super::waterfill::FillRules,
) -> Vec<super::waterfill::Source> {
    // Each storey's height: its level's elevation, else the number in its name.
    let height = |key: &str| {
        sp.levels
            .iter()
            .filter(|l| l.elevation_ft.is_finite() && storey_key(&l.name) == key)
            .map(|l| l.elevation_ft)
            .next()
            .or_else(|| key.parse::<f64>().ok())
    };
    let here = storey_key(level);
    let Some(h) = height(&here) else { return Vec::new() };
    let mut with: BTreeMap<String, (String, Vec<cadaddy_walk3d::MepRun>)> = BTreeMap::new();
    for r in sp.mep.runs.iter().filter(|r| fill.water.contains(&r.system) && floor_plan(r)) {
        let k = storey_key(&r.level);
        if k != here {
            with.entry(k).or_insert_with(|| (r.level.clone(), Vec::new())).1.push(r.clone());
        }
    }
    let mut out = Vec::new();
    for side in &fill.stack_on {
        let mut v: Vec<(f64, &String)> = with
            .keys()
            .filter_map(|k| Some((height(k)? - h, k)))
            .filter(|(d, _)| if side == "below" { *d < 0.0 } else { side == "above" && *d > 0.0 })
            .collect();
        v.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        for (_, k) in v {
            if let Some((name, runs)) = with.get(k) {
                out.push(super::waterfill::Source { level: name.clone(), rooms: area_rooms(rooms, k), runs: runs.clone() });
            }
        }
    }
    out
}

/// What a water feed question begins with (the level follows), for its answer to be learned.
pub(super) const WATER_FEED_QUESTION: &str = "Water mains for ";
/// The learned rule of a water feed answer: this and the storey key; its value `typical:<storey>`
/// or `fed:<storey>`.
pub(super) const WATER_FEED_RULE: &str = "water_feed:";
/// A water feed question's default: no mains derived until it is answered.
pub(super) const WATER_FEED_LEAVE: &str = "Leave its water mains out until the engineer says";

/// The building's storeys ([`storey_key`]) lowest first, by their levels' elevations (else the
/// number in their names); a roof is no storey. What a note's `FLOOR ABOVE` counts by.
pub(super) fn storeys_by_height(sp: &cadaddy_walk3d::BuildingSpec) -> Vec<String> {
    let mut v: Vec<(f64, String)> = Vec::new();
    let names = sp.levels.iter().map(|l| &l.name).chain(sp.mep.runs.iter().map(|r| &r.level));
    for name in names.filter(|n| !super::wallgen::roof_level(&sp.levels, n)) {
        let k = storey_key(name);
        if v.iter().any(|(_, x)| *x == k) {
            continue;
        }
        let h = sp
            .levels
            .iter()
            .filter(|l| l.elevation_ft.is_finite() && storey_key(&l.name) == k)
            .map(|l| l.elevation_ft)
            .next()
            .or_else(|| k.parse::<f64>().ok().filter(|h| h.is_finite()));
        if let Some(h) = h {
            v.push((h, k));
        }
        if v.len() >= MAX_STOREYS {
            break;
        }
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, k)| k).collect()
}

/// Storeys counted at most.
pub(super) const MAX_STOREYS: usize = 500;
/// Plumbing notes read for the water feed, at most.
pub(super) const MAX_FEED_NOTES_READ: usize = 2_000;

/// The slope notes of the plumbing and mechanical sheets (Q6760): each of their notes with a fall
/// per foot ([`super::plumbing::slope_notes`]), joined whole ([`super::keynotes::notes_matching`]),
/// off the job's drawing (by each sheet's region) and off the notes and details sheets it doesn't
/// hold (read again from their files).
pub(super) fn drain_slope_notes(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> super::plumbing::DrainSlopes {
    let trade = |x: &str| x.eq_ignore_ascii_case("P") || x.eq_ignore_ascii_case("M");
    let regions: Vec<&SheetRegion> = job.sheet_regions.iter().filter(|r| trade(&r.discipline)).take(MAX_LEVELS_REPORTED * 8).collect();
    let mut by_sheet: BTreeMap<String, Vec<cadaddy_mepfix::sheet_facts::TextItem>> = BTreeMap::new();
    if !regions.is_empty() {
        for e in d.model.iter().take(MAX_ENTITIES_SCANNED) {
            let (value, at, height, rotation) = match &e.kind {
                cadaddy_doc::EntityKind::Text(t) => (&t.value, t.insert.xy(), t.height, t.rotation),
                cadaddy_doc::EntityKind::MText(t) => (&t.contents, t.insert.xy(), t.height, t.rotation),
                _ => continue,
            };
            if value.trim().is_empty() || !at.is_finite() || !height.is_finite() || height <= 0.0 {
                continue;
            }
            let Some(r) = regions.iter().find(|r| r.in_area([at.x, at.y])) else { continue };
            let texts = by_sheet.entry(r.number.clone()).or_default();
            if texts.len() < MAX_FEED_SHEET_TEXTS {
                texts.push(cadaddy_mepfix::sheet_facts::TextItem {
                    value: value.trim().to_string(),
                    at,
                    height,
                    rotation: if rotation.is_finite() { rotation } else { 0.0 },
                });
            }
        }
    }
    let mut notes: Vec<(String, String)> = Vec::new();
    for (sheet, texts) in &by_sheet {
        for (_, text) in super::keynotes::notes_matching(texts, super::plumbing::slope_line) {
            notes.push((sheet.clone(), text));
        }
    }
    let held: BTreeSet<&str> = job.sheet_regions.iter().map(|r| r.number.as_str()).collect();
    let want = |number: &str, discipline: &str, kind: &str, title: &str| {
        let (kind, title) = (kind.to_ascii_lowercase(), title.to_ascii_uppercase());
        trade(discipline)
            && !held.contains(number)
            && (kind.contains("note") || kind.contains("detail") || title.contains("NOTES") || title.contains("DETAILS"))
    };
    for (sheet, page) in pages_where(job, &want) {
        let texts = cadaddy_mepfix::sheet_facts::texts(&page);
        for (_, text) in super::keynotes::notes_matching(&texts, super::plumbing::slope_line) {
            notes.push((sheet.clone(), text));
        }
    }
    super::plumbing::DrainSlopes::of_notes(notes.iter().map(|(a, b)| (a.as_str(), b.as_str())))
}

/// The findings of the gravity pipes' falls (Q6760): the drains falling with no outlet found or
/// toward one assumed, those hanging under the ceiling of the storey below once sloped, and any
/// still flatter than their documents or code ask.
pub(super) fn slope_findings(job: &mut GuidedJob, falls: &Value, check: &Value) {
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let assumed = falls.get("outlets").and_then(|o| o.get("assumed")).and_then(Value::as_u64).unwrap_or(0);
    let listed = |v: &Value, k: &str| {
        v.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(12).collect::<Vec<_>>().join("; ")
    };
    if assumed + n(falls, "no_outlet") + n(falls, "under_the_ceiling_below") > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "Gravity drains: {} fall toward an outlet assumed, {} with none found, {} under the ceiling of the storey below once sloped",
                assumed,
                n(falls, "no_outlet"),
                n(falls, "under_the_ceiling_below")
            ),
            &format!(
                "Every gravity drain is built falling toward its outlet at its documents' or code's slope; where no stack, riser or laid drain takes it, toward the free end of its largest pipe. {}",
                listed(falls, "under_the_ceiling_below_listed")
            ),
            2,
            vec!["Check the assumed outlets against the riser diagrams; reroute or offset the drains that drop under the ceiling below".into()],
            None,
            false,
        );
    }
    if n(check, "flatter_than_required") + n(check, "rising_along_flow") > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "Gravity pipes flatter than required: {} (rising along their flow: {})",
                n(check, "flatter_than_required"),
                n(check, "rising_along_flow")
            ),
            &listed(check, "listed"),
            2,
            vec!["Each gravity pipe needs at least the slope its notes or the code ask".into()],
            None,
            false,
        );
    }
}

/// The plumbing sheets' notes on the job's drawing that may say how a floor's water is fed
/// ([`super::waterfill::feed_line`]), each joined whole ([`super::keynotes::notes_matching`]),
/// with the storeys of the plan they are on: a note in one view of a sheet of several plans is
/// that view's level's, one beside them every level's of the sheet; a sheet of no level (general
/// notes) gives none (a note of every floor).
pub(super) fn plumbing_feed_notes(
    d: &cadaddy_doc::Drawing,
    regions: &[SheetRegion],
    fw: &super::waterfill::FeedWords,
) -> Vec<super::waterfill::FeedNote> {
    plumbing_notes_where(d, regions, &|t| super::waterfill::feed_line(t, fw))
}

/// The plumbing sheets' notes on the job's drawing with a line `hit` says yes to, each joined
/// whole ([`super::keynotes::notes_matching`]), with the storeys of the plan they are on (as
/// [`plumbing_feed_notes`] gives them).
pub(super) fn plumbing_notes_where(d: &cadaddy_doc::Drawing, regions: &[SheetRegion], hit: &dyn Fn(&str) -> bool) -> Vec<super::waterfill::FeedNote> {
    let plumbing: Vec<&SheetRegion> = regions.iter().filter(|r| r.discipline.eq_ignore_ascii_case("P")).take(MAX_LEVELS_REPORTED * 8).collect();
    if plumbing.is_empty() {
        return Vec::new();
    }
    let storeys = |r: &SheetRegion| -> Vec<String> {
        if r.not_built.is_empty() { r.all_levels().iter().map(|l| storey_key(&level_name(l))).collect() } else { Vec::new() }
    };
    // By sheet and view (none: off every view of the sheet): the storeys and the lines of text.
    let mut groups: BTreeMap<(String, Option<usize>), (BTreeSet<String>, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> = BTreeMap::new();
    for e in d.model.iter().take(MAX_ENTITIES_SCANNED) {
        let (value, at, height, rotation) = match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => (&t.value, t.insert.xy(), t.height, t.rotation),
            cadaddy_doc::EntityKind::MText(t) => (&t.contents, t.insert.xy(), t.height, t.rotation),
            _ => continue,
        };
        let p = [at.x, at.y];
        if value.trim().is_empty() || !at.is_finite() || !height.is_finite() || height <= 0.0 {
            continue;
        }
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for r in plumbing.iter().filter(|r| r.in_area(p)) {
            if !seen.insert(r.number.as_str()) {
                continue;
            }
            let same: Vec<(usize, &&SheetRegion)> = plumbing.iter().enumerate().filter(|(_, o)| o.number == r.number).collect();
            let view = same.iter().find(|(_, o)| o.view.is_some() && o.in_view(p)).map(|(i, _)| *i);
            let on: BTreeSet<String> = match view.and_then(|i| plumbing.get(i)) {
                Some(v) => storeys(v).into_iter().collect(),
                None => same.iter().flat_map(|(_, o)| storeys(o)).collect(),
            };
            let g = groups.entry((r.number.clone(), view)).or_insert_with(|| (on, Vec::new()));
            if g.1.len() < MAX_FEED_SHEET_TEXTS {
                g.1.push(cadaddy_mepfix::sheet_facts::TextItem {
                    value: value.trim().to_string(),
                    at,
                    height,
                    rotation: if rotation.is_finite() { rotation } else { 0.0 },
                });
            }
        }
    }
    let mut out: Vec<super::waterfill::FeedNote> = Vec::new();
    for ((sheet, _), (on, texts)) in groups {
        for (_, text) in super::keynotes::notes_matching(&texts, hit) {
            if out.len() < MAX_FEED_NOTES_READ && !out.iter().any(|n| n.sheet == sheet && n.text == text) {
                out.push(super::waterfill::FeedNote { sheet: sheet.clone(), on: on.iter().cloned().collect(), text });
            }
        }
    }
    out
}

/// Entities of the job's drawing looked at for plumbing notes, at most.
pub(super) const MAX_ENTITIES_SCANNED: usize = 4_000_000;
/// Lines of text of one sheet's view read for its notes, at most.
pub(super) const MAX_FEED_SHEET_TEXTS: usize = 50_000;

/// The plumbing general-note sheets' notes on the water feed (sheets the job's drawing doesn't
/// hold: read again from their files), each a note of every floor.
pub(super) fn general_feed_notes(job: &GuidedJob, fw: &super::waterfill::FeedWords) -> Vec<super::waterfill::FeedNote> {
    general_notes_where(job, &|t| super::waterfill::feed_line(t, fw))
}

/// The plumbing general-note sheets' notes with a line `hit` says yes to (sheets the job's
/// drawing doesn't hold: read again from their files), each a note of every floor.
pub(super) fn general_notes_where(job: &GuidedJob, hit: &dyn Fn(&str) -> bool) -> Vec<super::waterfill::FeedNote> {
    let held: BTreeSet<&str> = job.sheet_regions.iter().map(|r| r.number.as_str()).collect();
    let notes = |number: &str, discipline: &str, kind: &str, title: &str| {
        discipline.eq_ignore_ascii_case("p") && !held.contains(number) && (kind.contains("note") || title.to_ascii_uppercase().contains("NOTES"))
    };
    let mut out = Vec::new();
    for (sheet, page) in pages_where(job, &notes) {
        let texts = cadaddy_mepfix::sheet_facts::texts(&page);
        for (_, text) in super::keynotes::notes_matching(&texts, hit) {
            if out.len() < MAX_FEED_NOTES_READ {
                out.push(super::waterfill::FeedNote { sheet: sheet.clone(), on: Vec::new(), text });
            }
        }
    }
    out
}

/// How a floor whose plans draw no water gets it (Q6738).
pub(super) enum PlanlessWater {
    /// Another floor's service feeds it (`from`: that floor, `basis`: the note and the rule): no
    /// mains on it.
    Fed { from: String, basis: String },
    /// A typical floor of another: that floor's drawn mains copied where the rooms stack
    /// ([`super::waterfill::derive`]; `None`: no like rooms to lay the plans over by).
    Copied { derived: Option<super::waterfill::Derived>, basis: String },
    /// No plan or note says: asked (`from`: the floor it would be piped like), nothing copied.
    Asked { from: Option<String> },
}

/// How the floor `level`, whose plans draw no water, gets it: an answer the job learned
/// (`learned`: `typical:<storey>` or `fed:<storey>`), else what the plumbing notes say
/// ([`super::waterfill::feed_of`]): fed from another floor's service, no mains copied; a typical
/// floor of another whose drawn mains are copied where the rooms stack; or, said by neither,
/// asked, never copied by default.
pub(super) fn planless_water(
    sp: &cadaddy_walk3d::BuildingSpec,
    rooms: &[JobRoom],
    level: &str,
    notes: &[super::waterfill::FeedNote],
    learned: Option<&str>,
    floor_plan: &dyn Fn(&cadaddy_walk3d::MepRun) -> bool,
    fill: &super::waterfill::FillRules,
) -> PlanlessWater {
    use super::waterfill::Feed;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let key = storey_key(level);
    let feed = match learned.and_then(|v| v.split_once(':')) {
        Some(("fed", k)) => Feed::FedFrom { storey: k.to_string(), note: "the job's answer".into() },
        Some(("typical", k)) => Feed::Typical { storey: k.to_string(), note: "the job's answer".into() },
        _ => {
            let drawn: BTreeSet<String> =
                sp.mep.runs.iter().filter(|r| fill.water.contains(&r.system) && floor_plan(r)).map(|r| storey_key(&r.level)).collect();
            super::waterfill::feed_of(&key, &storeys_by_height(sp), &drawn, notes, fill)
        }
    };
    let sources = water_sources(sp, rooms, level, floor_plan, fill);
    let name_of = |k: &str| {
        sources
            .iter()
            .map(|s| &s.level)
            .chain(sp.levels.iter().map(|l| &l.name))
            .find(|n| storey_key(n) == k)
            .map_or_else(|| k.to_string(), Clone::clone)
    };
    match feed {
        Feed::FedFrom { storey, note } => PlanlessWater::Fed { from: name_of(&storey), basis: format!("{note}; {}", fill.feed.serve_basis) },
        Feed::Typical { storey, note } => {
            let basis = format!("{note}; {}", fill.feed.typical_basis);
            let from: Vec<super::waterfill::Source> = sources.into_iter().filter(|s| storey_key(&s.level) == storey).collect();
            let mut derived = super::waterfill::derive(&area_rooms(rooms, &key), level, &from, upf, fill);
            for r in derived.iter_mut().flat_map(|d| d.runs.iter_mut()) {
                let b = format!("{}; {note}", r.basis);
                r.size_source.clone_from(&b);
                super::provenance::set_run(r, r.made, b);
            }
            PlanlessWater::Copied { derived, basis: format!("{basis}; {}", fill.stack_basis) }
        }
        Feed::Unsaid => PlanlessWater::Asked { from: sources.first().map(|s| s.level.clone()) },
    }
}

/// A question: how the floor `level`, whose plans draw no water and which no plan or note
/// settles, is fed: a typical floor of `from` (its mains copied where the rooms stack) or fed
/// from its service (no mains). Its default leaves the mains out, so a job running on its own
/// copies nothing the documents don't say; answered, the build runs again with it.
pub(super) fn water_feed_question(job: &mut GuidedJob, level: &str, from: Option<&str>, why: &str) {
    let text = format!("{WATER_FEED_QUESTION}{level}");
    if job.stages.iter().flat_map(|st| &st.questions).any(|q| q.question.starts_with(&text)) {
        return;
    }
    let mut choices: Vec<String> = Vec::new();
    if let Some(f) = from {
        choices.push(format!("Typical of {f}: repeat its drawn mains"));
        choices.push(format!("Fed from {f}'s service: no mains on this floor"));
    }
    choices.push(WATER_FEED_LEAVE.into());
    let qid = job.next_qid(StageName::BimBuild);
    let q = Question {
        id: qid,
        stage: StageName::BimBuild,
        question: format!(
            "{text}: its plumbing plans draw its drainage but no domestic water, and no plan or note says whether it repeats another floor's water mains (a typical floor) or is fed from another floor's manifolds or riser. Which is it?"
        ),
        why: why.to_string(),
        choices,
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(json!({key::LEVEL: level, "storey": storey_key(level), "from": from, "from_storey": from.map(storey_key)})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some(WATER_FEED_LEAVE.into()),
        answer_schema: None,
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    job.add_question_to_worklist(&q);
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.questions.push(q);
    }
}

/// The rule a water feed question's answer teaches (`water_feed:<storey>` → `typical:<from>` or
/// `fed:<from>`); `None`: the answer leaves the mains out (or isn't one of its choices).
pub(super) fn water_feed_learned(q: &Question, answer: &Value) -> Option<(String, String)> {
    if q.stage != StageName::BimBuild || !q.question.starts_with(WATER_FEED_QUESTION) {
        return None;
    }
    let text = answer.as_str()?.trim();
    let values = q.evidence.as_ref()?.values.as_ref()?;
    let storey = values.get("storey").and_then(Value::as_str)?;
    let from = values.get("from_storey").and_then(Value::as_str)?;
    let how = if text.starts_with("Typical") {
        "typical"
    } else if text.starts_with("Fed from") {
        "fed"
    } else {
        return None;
    };
    Some((format!("{WATER_FEED_RULE}{storey}"), format!("{how}:{from}")))
}

/// Where the building stands, for the plumbing fill-in (Q6883): each level's footprint
/// ([`super::propfill::Footprints`]: its floors, shell and corridors) and the rules' margin past
/// it (`fill_in.outside_ft`). A fixture read farther out is misplaced: no pipe is inferred to it.
pub(super) struct BuildingFootprint {
    fps: Option<super::propfill::Footprints>,
    levels: Vec<String>,
    upf: f64,
    margin_ft: f64,
}

impl BuildingFootprint {
    /// The footprints of `d`'s built floors and `sp`'s shells.
    #[cfg(test)]
    pub(super) fn of(d: &cadaddy_doc::Drawing, sp: &cadaddy_walk3d::BuildingSpec) -> Self {
        Self::of_shells(d, sp, &[], &[])
    }

    /// [`Self::of`] with the shells and circulation the build traced off the plans before
    /// `model.build` puts them in the spec (`shells`: each level's rectangles).
    pub(super) fn of_shells(
        d: &cadaddy_doc::Drawing,
        sp: &cadaddy_walk3d::BuildingSpec,
        shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
        circulation: &[cadaddy_walk3d::Circulation],
    ) -> Self {
        let mut held = cadaddy_walk3d::BuildingSpec {
            levels: sp.levels.clone(),
            shells: sp.shells.clone(),
            circulation: if sp.circulation.is_empty() { circulation.to_vec() } else { sp.circulation.clone() },
            ..cadaddy_walk3d::BuildingSpec::default()
        };
        for (level, rects) in shells {
            held.shells.entry(level.clone()).or_insert_with(|| rects.iter().map(|[a, b]| [a.x, a.y, b.x, b.y]).collect());
        }
        Self {
            fps: Some(super::propfill::Footprints::of(d, &held)),
            levels: sp.levels.iter().map(|l| l.name.clone()).collect(),
            upf: if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 },
            margin_ft: super::waterfill::rules().outside_ft.max(0.0),
        }
    }

    /// No footprint to judge by (no drawing): nothing is outside.
    pub(super) fn none() -> Self {
        Self { fps: None, levels: Vec::new(), upf: 12.0, margin_ft: 0.0 }
    }

    /// How far (feet) the plan point `at` of `level` is outside its level's footprint (the level
    /// as the building names it, by its storey), when farther than the margin; `None` inside or
    /// near it, or with no footprint to judge by.
    pub(super) fn outside_ft(&self, level: &str, at: [f64; 2]) -> Option<f64> {
        let fps = self.fps.as_ref()?;
        let p = cadaddy_geom::Vec2::new(at[0], at[1]);
        let off =
            std::iter::once(level).chain(self.levels.iter().filter(|l| same_storey(l, level)).map(String::as_str)).find_map(|l| fps.outside(l, p))?;
        let ft = off / self.upf;
        (ft.is_finite() && ft > self.margin_ft).then_some(ft)
    }
}

/// The RFI topic of a fixture line no run of it comes near (Q6883).
pub(super) const FAR_FROM_RUN_TOPIC: &str = "plumbing: fixture far from its line's runs";
/// RFIs raised for such lines, at most (one per level and line).
const MAX_FAR_RFIS: usize = 200;
/// Fixtures named in one such RFI, at most.
const MAX_FAR_NAMED: usize = 30;

/// One RFI per level and line for the fixture lines [`super::plumbing::fixture_legs`] found no run
/// of theirs within the longest arm of (`far`: its `far` list): the plans draw the line, so no
/// branch was invented to them; which branch serves them is asked. Their ids.
pub(super) fn far_from_run_rfis(sp: &mut cadaddy_walk3d::BuildingSpec, far: &[Value], arm_max_ft: f64, basis: &str) -> Vec<String> {
    let mut by: BTreeMap<(String, String), Vec<&Value>> = BTreeMap::new();
    for v in far.iter().take(super::plumbing::MAX_FAR_LISTED) {
        let (Some(level), Some(sys)) = (v[key::LEVEL].as_str(), v[key::SYSTEM].as_str()) else { continue };
        // The level as the building names it (a fixture's may be its storey's number alone).
        let level = sp.levels.iter().find(|l| same_storey(&l.name, level)).map_or(level, |l| l.name.as_str());
        by.entry((level.to_string(), sys.to_string())).or_default().push(v);
    }
    let mut ids = Vec::new();
    for ((level, sys), list) in by.into_iter().take(MAX_FAR_RFIS) {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("far-from-run|{}|{}", storey_key(&level), sys.to_ascii_uppercase()).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-P{:08x}", h as u32);
        let named: Vec<String> = list
            .iter()
            .take(MAX_FAR_NAMED)
            .map(|v| {
                let what = v["what"].as_str().unwrap_or("fixture");
                match v["ft"].as_f64() {
                    Some(ft) => format!("{what} ({ft:.0} ft off)"),
                    None => format!("{what} (none in reach)"),
                }
            })
            .collect();
        let at = list.first().and_then(|v| Some([v["at"].get(0)?.as_f64()?, v["at"].get(1)?.as_f64()?])).unwrap_or([0.0, 0.0]);
        let kind = cadaddy_walk3d::RfiKind::Requirement;
        let rfi = cadaddy_walk3d::Rfi {
            id: id.clone(),
            kind: Some(kind),
            severity: kind.severity(),
            level: level.clone(),
            at,
            about: format!("{level} {sys}: fixtures no {sys} run reaches"),
            issue: format!(
                "{} {sys} connection(s) on {level} have no {sys} run within {arm_max_ft:.0} ft: {}{}. Basis: {basis}.",
                list.len(),
                named.join(", "),
                if list.len() > named.len() { ", ..." } else { "" }
            ),
            assumed: "No branch invented: each fixture's line left unconnected until the plans show the branch that serves it.".to_string(),
            proposed: Some(format!("Show the {sys} branches to these fixtures on the {level} plumbing plan (or confirm where each connects)")),
            topic: FAR_FROM_RUN_TOPIC.to_string(),
            ..cadaddy_walk3d::Rfi::default()
        };
        let room = sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS;
        match sp.rfis.iter_mut().find(|r| r.id == id) {
            Some(old) => {
                old.issue = rfi.issue;
                old.at = rfi.at;
            }
            None if room => sp.rfis.push(rfi),
            None => continue,
        }
        ids.push(id);
    }
    ids
}

/// The water, waste and vent the drawings leave out, inferred ([`super::waterfill::infer`]) once
/// the derived mains and the rooms' pipes are in: on every floor, each fixture (the plumbing
/// plans' fixtures, its lines by its schedule row) with no pipe of a line it takes in reach, run
/// from the nearest pipe of that system there (a drainage branch at the code's fixture drain or
/// vent size); on the floors with no water plan (`levels`, as the derive
/// step found them, before other floors' room pipes were laid into their rooms) also each room's
/// branches joined to no main, all of it from their mains and risers only. Each floor's result is
/// a finding (what was inferred, on what basis, what is still unconnected). A fitted fixture's
/// (`fits`) drainage and vent are joined at its drain connection ([`super::fixturefit::drain_at`]:
/// a tub's drain end, its water too).
///
/// The documents first (Q6883): a line a plan of the floor draws ([`super::waterfill::drawn_systems`])
/// is inferred there for no fixture (but a floor with no water plan's water, which its derived
/// mains carry): each fixture's leg and arm to it are [`fixture_legs_step`]'s, a fixture farther
/// off asked about. A fixture outside the building's footprint (`fp`) is misplaced: none of its
/// lines is inferred, it is listed. The counts by floor.
pub(super) fn infer_missing_water(
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    fp: &BuildingFootprint,
    levels: &[String],
    fed: &BTreeMap<String, (String, String)>,
    devices: &[super::readers::ReadDevice],
    fits: &[super::fixturefit::Fit],
    schedule: Option<&cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    rough_in: &[cadaddy_mepfix::fixture_schedule::ConnectionRow],
) -> Value {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let fill = super::waterfill::rules();
    let products = super::plumbproducts::rules();
    let lowest = super::plumbing::lowest_storey(sp).map(|l| storey_key(&l));
    let (_, reach_ft) = super::plumbing::fixture_lines("");
    let columns = schedule.map(cadaddy_mepfix::fixture_schedule::FixtureSchedule::connection_columns).unwrap_or_default();
    // Each floor with fixtures, by its storey, named as its runs name it where it has no water
    // plan, else as the building's levels do (else its runs, else its fixtures).
    let mut floors: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for d in devices.iter().filter(|d| d.kind == Kind::PlumbingFixtureWords) {
        let key = storey_key(&d.level);
        if floors.contains_key(&key) {
            continue;
        }
        let name = sp
            .levels
            .iter()
            .map(|l| &l.name)
            .chain(sp.mep.runs.iter().map(|r| &r.level))
            .find(|n| storey_key(n) == key)
            .map_or_else(|| d.level.clone(), Clone::clone);
        floors.insert(key, (name, false));
    }
    for l in levels {
        floors.insert(storey_key(l), (l.clone(), true));
    }
    let mut out = serde_json::Map::new();
    for (key, (level, planless)) in &floors {
        // A fixture outside the building (Q6883): misplaced, nothing inferred to it.
        let mut outside: Vec<String> = Vec::new();
        // A fixture with its drain connection apart from its point (a tub's drain end, Q6757):
        // its waste and vent (a tub's water too) are joined there, its other lines at its point.
        let mut drain_points: Vec<[f64; 2]> = Vec::new();
        let fixtures: Vec<super::waterfill::Fixture> = devices
            .iter()
            .filter(|d| d.kind == Kind::PlumbingFixtureWords && storey_key(&d.level) == *key)
            .filter(|d| match fp.outside_ft(&d.level, d.at) {
                Some(ft) => {
                    if outside.len() < MAX_OUTSIDE_LISTED {
                        outside.push(format!("{} ({ft:.0} ft out)", d.tag.trim()));
                    }
                    false
                }
                None => true,
            })
            .flat_map(|d| {
                let (row, words, services) = fixture_row_services(schedule, &columns, &d.tag);
                let lines = services.lines;
                let sizes = fixture_doc_sizes(&fill, &products, row, rough_in, lowest.as_deref() == Some(key.as_str()));
                let drain = super::fixturefit::drain_at(fits, &d.level, d.at, 0.01 * upf, &|a, b| storey_key(a) == storey_key(b));
                match drain {
                    Some(dr) => {
                        drain_points.push(dr.at);
                        let (at_drain, at_point): (Vec<String>, Vec<String>) =
                            lines.into_iter().partition(|l| fill.drainage.contains(l) || (dr.water_too && fill.water.contains(l)));
                        [(dr.at, at_drain), (d.at, at_point)]
                            .into_iter()
                            .filter(|(_, l)| !l.is_empty())
                            .map(|(at, lines)| super::waterfill::Fixture {
                                at,
                                what: d.tag.clone(),
                                lines,
                                words: words.clone(),
                                sizes: sizes.clone(),
                            })
                            .collect::<Vec<_>>()
                    }
                    None => vec![super::waterfill::Fixture { at: d.at, what: d.tag.clone(), lines, words, sizes }],
                }
            })
            .collect();
        let on: Vec<&cadaddy_walk3d::MepRun> = sp.mep.runs.iter().filter(|r| storey_key(&r.level) == *key).collect();
        let mut needs = super::waterfill::needs(&on, &fixtures, reach_ft, upf, &fill, *planless);
        // A line to a fixture's known drain connection is laid however short it is.
        for n in &mut needs {
            n.exact = n.pts.len() == 1 && n.pts.first().is_some_and(|p| drain_points.contains(p));
        }
        // A floor another floor's service feeds (a note says so, Q6738): its water lines are
        // that service's, none laid on it.
        let fed_from = fed.get(key).filter(|_| *planless);
        let all = needs.len();
        if fed_from.is_some() {
            needs.retain(|n| !fill.water.contains(&n.system));
        }
        let fed_lines = all - needs.len();
        // A line a plan of the floor draws: no branch inferred, only each fixture's leg and arm
        // to it (Q6883); a floor with no water plan keeps its water's (its derived mains').
        let drawn = super::waterfill::drawn_systems(on.iter().copied());
        let before = needs.len();
        needs.retain(|n| !drawn.contains(&n.system) || (*planless && fill.water.contains(&n.system)));
        let to_legs = before - needs.len();
        if !outside.is_empty() {
            progress_line(&format!(
                "  {level}: plumbing fixtures outside the building's footprint, nothing inferred to them: {}",
                outside.join(", ")
            ));
            job.add_finding(
                StageName::BimBuild,
                &format!("Plumbing fixtures outside {level}'s footprint: {} not piped", outside.len()),
                &format!("{}: {}. Basis: {}.", outside.len(), outside.join(", "), fill.outside_basis),
                2,
                vec!["Check each fixture's tag and its sheet's registration onto the plan; place it in the building or leave it out".into()],
                None,
                false,
            );
        }
        let n_needs = needs.len();
        if n_needs == 0 {
            if to_legs + outside.len() > 0 {
                out.insert(level.clone(), json!({"needs": 0, "drawn_left_to_legs": to_legs, "outside": outside, "no_water_plan": planless}));
            }
            continue;
        }
        // A floor with no water plan: its water from its mains and risers; else (and its
        // drainage, which its plans draw) from any of its pipes.
        let mains: Vec<&cadaddy_walk3d::MepRun> =
            on.iter().copied().filter(|r| !*planless || !fill.water.contains(&r.system) || super::waterfill::is_main(r)).collect();
        // The floor's electrical gear: its dedicated space (NEC 110.26(E)(1)), from the floor to
        // 6 ft over it or the floor's height, kept clear of the pipe filled in.
        let storey_ft = sp.level(level).map(|l| l.height_ft).filter(|h| h.is_finite() && *h > 0.0);
        let keep: Vec<super::waterfill::KeepOut> = sp
            .mep
            .equipment
            .iter()
            .filter(|e| storey_key(&e.level) == *key && super::validate_gear::is_gear(e))
            .filter(|e| e.min.iter().chain(&e.max).all(|v| v.is_finite()) && e.bottom_ft.is_finite() && e.height_ft.is_finite())
            .map(|e| {
                let top = e.bottom_ft + e.height_ft + 6.0;
                super::waterfill::KeepOut {
                    min: [e.min[0].min(e.max[0]), e.min[1].min(e.max[1])],
                    max: [e.min[0].max(e.max[0]), e.min[1].max(e.max[1])],
                    top_ft: storey_ft.map_or(top, |h| h.min(top)),
                    what: e.tag.clone(),
                }
            })
            .collect();
        let inf = super::waterfill::infer_clear(level, &mains, &on, needs, upf, &fill, &keep);
        let mut ft: BTreeMap<String, f64> = BTreeMap::new();
        for r in &inf.runs {
            *ft.entry(r.system.clone()).or_default() += r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf;
        }
        let ft_s: Vec<String> = ft.iter().map(|(k, v)| format!("{k} {v:.0} ft")).collect();
        progress_line(&format!(
            "  {level}: water, waste and vent inferred where no plan draws it: {} of {n_needs} lines run from the nearest pipe ({} runs: {}; {} offset clear of gear's dedicated space); left: {:?}; {to_legs} lines of what its plans draw ({}) left to the fixtures' legs; {} fixtures outside the building",
            inf.served,
            inf.runs.len(),
            ft_s.join(", "),
            inf.cleared,
            inf.unserved,
            drawn.iter().cloned().collect::<Vec<_>>().join(", "),
            outside.len()
        ));
        let where_ = if *planless {
            format!("No plan draws {level}'s water where its rooms don't stack on another floor's")
        } else {
            format!("{level}'s plans draw no pipe within {reach_ft:.0} ft of these fixtures' lines")
        };
        job.add_finding(
            StageName::BimBuild,
            &format!("Water, waste and vent inferred for {level}"),
            &format!(
                "{where_}: {} fixture or room branch lines are run from the nearest pipe of their system ({}), marked inferred, never reported as drawn. Basis: {}; {}; {}. {to_legs} lines of what its plans draw left to the fixtures' legs: {}.{}",
                inf.served,
                if ft_s.is_empty() { "nothing laid".to_string() } else { ft_s.join(", ") },
                fill.main_basis,
                fill.branch_basis,
                fill.drain_basis,
                fill.drawn_basis,
                if inf.unserved.is_empty() {
                    String::new()
                } else {
                    format!(" No pipe of their system within {:.0} ft, still unconnected: {}", fill.reach_ft, inf.unserved.join("; "))
                }
            ),
            if inf.unserved.is_empty() { 1 } else { 2 },
            vec!["Check the inferred branches against the enlarged details' typical connection".into()],
            None,
            false,
        );
        out.insert(
            level.clone(),
            json!({"needs": n_needs, "served": inf.served, "runs": inf.runs.len(), "ft": ft, "unserved": inf.unserved, "no_water_plan": planless, key::FED_FROM: fed_from.map(|f| &f.0), "fed_lines": fed_lines, "drawn_left_to_legs": to_legs, "outside": outside}),
        );
        sp.mep.runs.extend(inf.runs);
    }
    Value::Object(out)
}

/// The vent stacks' finding ([`super::plumbing::vent_stacks`], [`super::plumbing::vent_stack_bases`]):
/// what was carried down, where each starts and ends, the fixture vents joining them by storey,
/// and every open end left (an error to correct).
pub(super) fn vent_stack_finding(job: &mut GuidedJob, vents: &Value, bases: &Value) {
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let f = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    if n(vents, "stacks") == 0 {
        return;
    }
    let open = n(bases, "open_ends");
    let listed: Vec<&str> = bases.get("open_listed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(20).collect();
    job.add_finding(
        StageName::BimBuild,
        &format!(
            "Vent stacks built: {} stacks, {} carried down through the storeys whose drainage they vent ({:.0} ft), {} carried up through the roof ({:.0} ft); {} open vent ends",
            n(vents, "stacks"),
            n(vents, "carried_down"),
            f(vents, "carried_down_ft"),
            n(vents, "through_roof"),
            f(vents, "through_roof_ft"),
            open
        ),
        &format!(
            "Each starts at its connection: {} into the drainage stack they vent below its lowest branch, {} into the drain at their foot, {} at their lowest vent branch; {} joined to the vent stack under them; {} risers from a vent run kept; {} ending at a vent run on a lower storey. Fixture vents joining a vent stack, by storey: {}; stacks no fixture vent joins: {}. A drawn stack keeps its design base and top beside the built ones. Basis: {}{}",
            n(vents, "base_on_drainage_stack"),
            n(vents, "base_on_drain"),
            n(bases, "base_at_branch"),
            n(vents, "joined_to_stack_below"),
            n(vents, "riser_from_run_kept"),
            n(vents, "ending_at_vent_run"),
            bases.get("branches_by_storey").map(Value::to_string).unwrap_or_default(),
            n(bases, "stacks_with_no_branch"),
            bases.get("basis").and_then(Value::as_str).unwrap_or(""),
            if listed.is_empty() { String::new() } else { format!(". Open vent ends ({open}): {}", listed.join("; ")) }
        ),
        if open == 0 { 1 } else { 2 },
        vec!["Check each vent stack's base and roof termination against the plumbing riser diagram".into()],
        None,
        false,
    );
}

/// Fixtures outside the building listed by one floor, at most.
const MAX_OUTSIDE_LISTED: usize = 40;

/// A built fixture's schedule row (by its tag), the words its lines are found by (its tag, the
/// row's fixture and description) and its lines ([`super::plumbing::fixture_services`]: the
/// services its row fills, else its kind's, Q6877). `columns` are the schedule's connection columns.
pub(super) fn fixture_row_services<'a>(
    schedule: Option<&'a cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    columns: &BTreeSet<String>,
    tag: &str,
) -> (Option<&'a cadaddy_mepfix::fixture_schedule::ScheduledFixture>, String, super::plumbing::Services) {
    let row = schedule.and_then(|s| s.rows.iter().find(|r| r.tag.eq_ignore_ascii_case(tag.trim())));
    let words = row.map_or_else(|| tag.to_string(), |r| format!("{tag} {} {}", r.fixture, r.description));
    let services = super::plumbing::fixture_services(&words, row, columns);
    (row, words, services)
}

/// How the built fixtures' lines were decided, by fixture tag (the log of [`fixture_legs_step`]):
/// by their schedule row or by their kind, and the row's blank cells taken as no connection, the
/// lines its cells add and the waste the code keeps.
#[derive(Default)]
struct ServicesLog {
    by_row: BTreeSet<String>,
    by_kind: BTreeSet<String>,
    none: BTreeSet<String>,
    added: BTreeSet<String>,
    kept: BTreeSet<String>,
    storm: BTreeSet<String>,
    fixtures_by_row: usize,
    fixtures_by_kind: usize,
}

/// Fixture tags (or tag and line) a services log lists, at most per list.
const MAX_SERVICES_LISTED: usize = 40;

impl ServicesLog {
    fn add(&mut self, tag: &str, s: &super::plumbing::Services) {
        let tag = tag.trim().to_string();
        if s.by_row {
            self.fixtures_by_row += 1;
            self.by_row.insert(tag.clone());
        } else {
            self.fixtures_by_kind += 1;
            self.by_kind.insert(tag.clone());
        }
        if s.storm {
            self.storm.insert(tag.clone());
        }
        for (set, lines) in [(&mut self.none, &s.none), (&mut self.added, &s.added), (&mut self.kept, &s.kept)] {
            set.extend(lines.iter().map(|l| format!("{tag} {l}")));
        }
    }

    fn to_json(&self) -> Value {
        let list = |s: &BTreeSet<String>| s.iter().take(MAX_SERVICES_LISTED).cloned().collect::<Vec<_>>();
        let (basis, kept_basis, storm_basis) = super::plumbing::fixture_services_basis();
        json!({
            "by_schedule_row": {"fixtures": self.fixtures_by_row, "tags": list(&self.by_row)},
            "by_kind_no_row_connections": {"fixtures": self.fixtures_by_kind, "tags": list(&self.by_kind)},
            "no_connection_blank_cell": list(&self.none),
            "added_by_row": list(&self.added),
            "kept_by_code_blank_cell": list(&self.kept),
            "drain_to_storm": list(&self.storm),
            "storm_basis": storm_basis,
            "basis": basis,
            "kept_basis": kept_basis,
        })
    }
}

/// Each built plumbing fixture's vertical legs to the runs that serve it
/// ([`super::plumbing::fixture_legs`]): the fixtures the model builds (the spec's fixture tags and
/// the read ones no tag stands for), their lines by their schedule row, each leg sized from the
/// row's connection columns (water `cw`/`hw`; waste and vent as the fill-in sizes them: the row,
/// else the rough-in table's row); a fitted fixture's (`fits`) waste and vent at its drain
/// connection ([`super::fixturefit::drain_at`]: a tub's drain end). Each leg stands in the wall
/// behind its fixture: the walls of `d`'s plans ([`fixture_walls`]; none without a drawing). A
/// finding says what was laid, on what basis, and what no run of its line reaches. A fixture
/// outside the building's footprint (`fp`) takes no leg (Q6883); a line with no run of it within
/// the longest arm is asked about, one RFI per level and line ([`far_from_run_rfis`]). The counts.
pub(super) fn fixture_legs_step(
    job: &mut GuidedJob,
    d: Option<&cadaddy_doc::Drawing>,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    fp: &BuildingFootprint,
    devices: &[super::readers::ReadDevice],
    fits: &[super::fixturefit::Fit],
    schedule: Option<&cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    rough_in: &[cadaddy_mepfix::fixture_schedule::ConnectionRow],
    slopes: &super::plumbing::DrainSlopes,
) -> Value {
    let (fill, products) = (super::waterfill::rules(), super::plumbproducts::rules());
    let lowest = super::plumbing::lowest_storey(sp).map(|l| storey_key(&l));
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut outside = 0usize;
    let columns = schedule.map(cadaddy_mepfix::fixture_schedule::FixtureSchedule::connection_columns).unwrap_or_default();
    let mut services_log = ServicesLog::default();
    let fixtures: Vec<super::plumbing::LegFixture> = super::fillin::built_fixtures(sp, devices)
        .into_iter()
        .take(100_000)
        .filter(|(level, _, at)| {
            let out = fp.outside_ft(level, *at).is_some();
            outside += usize::from(out);
            !out
        })
        .flat_map(|(level, tag, at)| {
            let (row, words, services) = fixture_row_services(schedule, &columns, &tag);
            services_log.add(&tag, &services);
            let lines = services.lines;
            let mut sizes = fixture_doc_sizes(&fill, &products, row, rough_in, lowest.as_deref() == Some(storey_key(&level).as_str()));
            if let Some(row) = row {
                for (sys, col) in [("CW", "cw"), ("HW", "hw")] {
                    if let Some(v) = row.connections.get(col).and_then(|c| super::propuse::codes::inches(c)).filter(|v| *v > 0.0 && *v <= 12.0) {
                        sizes.insert(sys.to_string(), (v, format!("the fixture schedule's {} row, {col} column", row.tag.trim())));
                    }
                }
            }
            // A fixture's drain connection apart from its point (a tub's drain end, Q6757): its
            // waste and vent legs (a tub's water too) stand there, its other lines' at its point.
            match super::fixturefit::drain_at(fits, &level, at, 0.01 * upf, &|a, b| storey_key(a) == storey_key(b)) {
                Some(dr) => {
                    let (at_drain, at_point): (Vec<String>, Vec<String>) =
                        lines.into_iter().partition(|l| fill.drainage.contains(l) || (dr.water_too && fill.water.contains(l)));
                    [(dr.at, at_drain), (at, at_point)]
                        .into_iter()
                        .filter(|(_, l)| !l.is_empty())
                        .map(|(at, lines)| super::plumbing::LegFixture {
                            level: level.clone(),
                            at,
                            what: tag.clone(),
                            words: words.clone(),
                            lines,
                            sizes: sizes.clone(),
                        })
                        .collect::<Vec<_>>()
                }
                None => vec![super::plumbing::LegFixture { level, at, what: tag, words, lines, sizes }],
            }
        })
        .collect();
    if fixtures.is_empty() {
        return json!({"legs": 0, "arms": 0, "services": services_log.to_json()});
    }
    let walls = d.map(|d| fixture_walls(d, sp, &fixtures)).unwrap_or_default();
    let mut out = super::plumbing::fixture_legs(sp, &fixtures, &walls, &same_storey, slopes);
    out["services"] = services_log.to_json();
    let far: Vec<Value> = out.get("far").and_then(Value::as_array).cloned().unwrap_or_default();
    let arm_max_ft = out.get("arm_max_ft").and_then(Value::as_f64).unwrap_or(0.0);
    let arm_basis = out.get("arm_max_basis").and_then(Value::as_str).unwrap_or("").to_string();
    let rfis = far_from_run_rfis(sp, &far, arm_max_ft, &arm_basis);
    out["outside_not_piped"] = json!(outside);
    out["far_rfis"] = json!(rfis.len());
    if let Some(o) = out.as_object_mut() {
        o.remove("far");
    }
    let n = |k: &str| out.get(k).and_then(Value::as_u64).unwrap_or(0);
    if n("legs") + n("arms") + n("unserved") + n("beyond_arm") > 0 {
        let ft = |k: &str| {
            out.get(k)
                .and_then(Value::as_object)
                .map(|m| m.iter().map(|(s, v)| format!("{s} {:.0} ft", v.as_f64().unwrap_or(0.0))).collect::<Vec<_>>().join(", "))
                .unwrap_or_default()
        };
        let listed: Vec<&str> =
            out.get("unserved_listed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(20).collect();
        let free: Vec<&str> = out.get("free_listed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(20).collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("Fixture legs inferred: {} vertical legs ({}), {} arms to their runs ({})", n("legs"), ft("legs_ft"), n("arms"), ft("arms_ft")),
            &format!(
                "Each fixture line is carried vertically from the fixture's rough-in to the run that serves it, marked inferred, never reported as drawn ({} lines joined to a stack or riser, {} vented through their waste stack). {} legs stand in the wall behind their fixture, joined to it by {} stub-outs ({}). {} lines with no run of theirs within {arm_max_ft:.0} ft are not joined, asked in {} RFIs ({arm_basis}); {} fixtures outside the building take no leg. Basis: {}.{}{}",
                n("to_risers"),
                n("stack_vented"),
                n("in_wall"),
                n("stub_outs"),
                ft("stub_outs_ft"),
                n("beyond_arm"),
                rfis.len(),
                outside,
                out.get("basis").and_then(Value::as_str).unwrap_or(""),
                if listed.is_empty() { String::new() } else { format!(" No run of the line within reach, still unconnected ({}): {}", n("unserved"), listed.join("; ")) },
                if free.is_empty() { String::new() } else { format!(" No wall behind the fixture, the leg stands at it ({}): {}", n("free_standing"), free.join("; ")) }
            ),
            if n("unserved") + n("free_standing") + n("beyond_arm") == 0 { 1 } else { 2 },
            vec!["Check the rough-in heights against the fixtures' cut sheets and the enlarged plans' details".into()],
            None,
            false,
        );
    }
    out
}

/// The plumbing pipe the build inferred (Q6883), in feet: vertical (legs, stacks, risers) and
/// horizontal, each by system and by why it was laid (a fixture's leg, arm or stub-out, a branch
/// or main filled in where no plan draws the line, a stack or vent stack carried, else its
/// height source's first words).
pub(super) fn inferred_pipe_report(sp: &cadaddy_walk3d::BuildingSpec) -> Value {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let fill = super::waterfill::rules();
    let plumbing: BTreeSet<&str> = fill.water.iter().chain(&fill.drainage).chain(std::iter::once(&fill.vent)).map(String::as_str).collect();
    let why = |r: &cadaddy_walk3d::MepRun| -> String {
        let h = r.height_source.as_str();
        if h.starts_with(super::plumbing::LEG_SOURCE) {
            "fixture leg".into()
        } else if h.contains("stub-out") {
            "fixture stub-out".into()
        } else if h.contains("fixture arm") {
            "fixture arm".into()
        } else if r.size_source.contains(&fill.main_basis) && !fill.main_basis.is_empty() {
            "main carried on (no plan draws the line)".into()
        } else if r.size_source.contains("inferred:") {
            "branch filled in (no plan draws the line)".into()
        } else if h.contains("stack") || h.contains("riser") {
            "stack or riser".into()
        } else {
            h.split([':', '(', ';']).next().unwrap_or("").trim().chars().take(40).collect()
        }
    };
    let (mut vertical, mut horizontal): (BTreeMap<String, f64>, BTreeMap<String, f64>) = (BTreeMap::new(), BTreeMap::new());
    let (mut v_why, mut h_why): (BTreeMap<String, f64>, BTreeMap<String, f64>) = (BTreeMap::new(), BTreeMap::new());
    for r in sp.mep.runs.iter().take(MAX_ITEMS_REPORTED) {
        if !plumbing.contains(r.system.as_str()) || super::waterfill::provenance(r) != super::waterfill::INFERRED {
            continue;
        }
        let rise = match (r.top_ft, r.bottoms_ft.first()) {
            (Some(t), Some(b)) if r.points.len() < 2 && t.is_finite() && b.is_finite() => (t - b).abs(),
            _ => 0.0,
        };
        let run = r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).filter(|l| l.is_finite()).sum::<f64>() / upf;
        if rise > 0.0 {
            *vertical.entry(r.system.clone()).or_default() += rise;
            *v_why.entry(why(r)).or_default() += rise;
        }
        if run > 0.0 {
            *horizontal.entry(r.system.clone()).or_default() += run;
            *h_why.entry(why(r)).or_default() += run;
        }
    }
    let round = |m: BTreeMap<String, f64>| m.into_iter().map(|(k, v)| (k, (v * 10.0).round() / 10.0)).collect::<BTreeMap<_, _>>();
    let total = |m: &BTreeMap<String, f64>| (m.values().sum::<f64>() * 10.0).round() / 10.0;
    json!({
        "vertical_ft": total(&vertical), "horizontal_ft": total(&horizontal),
        "vertical_by_system": round(vertical), "horizontal_by_system": round(horizontal),
        "vertical_by_reason": round(v_why), "horizontal_by_reason": round(h_why),
    })
}

/// Runs [`inferred_pipe_report`] looks at, at most.
const MAX_ITEMS_REPORTED: usize = 500_000;

/// The walls of the fixtures' storeys as `model.build` reads them off the plans
/// ([`super::wallgen::planned_walls`]): centrelines and thicknesses, each under its fixtures'
/// storey name (the storey's own name in the levels when the fixtures write it another way).
pub(super) fn fixture_walls(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    fixtures: &[super::plumbing::LegFixture],
) -> Vec<super::plumbing::PlanWall> {
    let mut out = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for f in fixtures {
        if !seen.insert(storey_key(&f.level)) {
            continue;
        }
        let names = std::iter::once(f.level.clone()).chain(sp.levels.iter().filter(|l| same_storey(&l.name, &f.level)).map(|l| l.name.clone()));
        let read = names.map(|n| super::wallgen::planned_walls(d, sp, &n)).find(|w| !w.is_empty()).unwrap_or_default();
        out.extend(read.into_iter().map(|(a, b, thick)| super::plumbing::PlanWall { level: f.level.clone(), a: [a.x, a.y], b: [b.x, b.y], thick }));
    }
    out
}

/// The fittings a plumbing note asks for at every stack (Q6919, [`super::stackfit`]): the
/// plumbing sheets' notes on the job's drawing and its general-note sheets read for one ("provide
/// a wall cleanout at the base of each waste stack, 12 in above floor"); one fitting at each stack
/// base it names, on the face of the wall that holds the stack (the walls of the storey's plan,
/// [`super::wallgen::planned_walls`]), at its height, and never two at one stack (a mirrored
/// room's copy on the wall's other face, a neighbour's wall). `schedule`: its rows' words name the
/// fitting's marks. What it did, and a finding naming the stacks and the note.
pub(super) fn stack_fittings_step(
    s: &mut Session,
    job: &mut GuidedJob,
    schedule: Option<&cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
) -> Result<Value> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(Value::Null) };
    let hit = |t: &str| super::stackfit::note_line(t);
    let mut read = plumbing_notes_where(s.doc()?, &job.sheet_regions, &hit);
    read.extend(general_notes_where(job, &hit));
    let notes = super::stackfit::per_stack_notes(&read);
    // The walls of the storeys whose stacks a note names (only those are fitted).
    let mut walls: Vec<super::plumbing::PlanWall> = Vec::new();
    if !notes.is_empty() {
        let systems: BTreeSet<&str> = notes.iter().flat_map(|n| n.systems.iter().map(String::as_str)).collect();
        let levels: BTreeSet<String> =
            sp.mep.runs.iter().take(500_000).filter(|r| r.top_ft.is_some() && systems.contains(r.system.as_str())).map(|r| r.level.clone()).collect();
        for level in levels.iter().take(MAX_LEVELS_REPORTED) {
            let read = super::wallgen::planned_walls(s.doc()?, &sp, level);
            walls.extend(read.into_iter().map(|(a, b, thick)| super::plumbing::PlanWall {
                level: level.clone(),
                a: [a.x, a.y],
                b: [b.x, b.y],
                thick,
            }));
        }
    }
    let row_words: BTreeMap<String, String> = schedule
        .map(|sch| sch.rows.iter().map(|r| (r.tag.trim().to_ascii_uppercase(), format!("{} {}", r.fixture, r.description))).collect())
        .unwrap_or_default();
    let out = super::stackfit::fit_stacks(&mut sp, &notes, &walls, &row_words, &same_storey);
    let fittings: Vec<&Value> = out.get("fittings").and_then(Value::as_array).into_iter().flatten().collect();
    let n = |f: &Value, k: &str| f.get(k).and_then(Value::as_u64).unwrap_or(0);
    let changed = out.get("relaid").and_then(Value::as_u64).unwrap_or(0) > 0
        || fittings.iter().any(|f| n(f, "added") + n(f, "removed") + n(f, "heights_from_note") > 0);
    if changed {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    for f in &fittings {
        let said: Vec<&str> = f.get("notes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(4).collect();
        if said.is_empty() && n(f, "removed") == 0 {
            continue;
        }
        let kind = f.get("fitting").and_then(Value::as_str).unwrap_or("fitting");
        let list =
            |k: &str| f.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(20).collect::<Vec<_>>().join("; ");
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "{kind}s at the stack bases: {} of {} noted stack bases have one ({} laid in by the note, {} as the plans show them); {} shown twice at one stack taken out",
                n(f, "at_noted_bases"),
                n(f, "noted_bases"),
                n(f, "added"),
                n(f, "kept_from_plans"),
                n(f, "removed")
            ),
            &format!(
                "{}. Each laid in is marked derived, the note its basis, never reported as drawn. Notes: {}. Laid in: {}. Taken out ({}): {}.",
                f.get("basis").and_then(Value::as_str).unwrap_or(""),
                if said.is_empty() { "none (only the doubles taken out)".to_string() } else { said.join(" | ") },
                list("added_listed"),
                f.get("one_basis").and_then(Value::as_str).unwrap_or(""),
                list("removed_listed")
            ),
            1,
            vec![format!("Check the {kind}s at the stacks against the plumbing riser diagram and the wet walls' access")],
            None,
            false,
        );
    }
    Ok(out)
}

/// The pipes of the guest rooms the plumbing plans show (an enlarged plan draws one or two rooms
/// a floor with their waste, vent and water lines): each room of the same type and size that
/// holds no pipe of a system gets that system's pipes of the room of its type on its own floor
/// that has the most, laid in as its fixtures are ([`copy_room_fixtures`]: turned and mirrored as
/// each room is). A system its floor's plans draw in no room of the type comes from the room it
/// stacks with on another floor ([`room_stacking`]), marked derived with the basis; another
/// floor's room elsewhere is never copied. A type is a typical room's when it repeats on a floor
/// (not a corridor, one a floor). Only the
/// room's part of a pipe is copied (walls included, [`end_pieces`]): where a branch goes on to the
/// main outside, that is the floor's pipe. `runs`: the runs put onto the plans; `pipe`: whether a run's system is a pipe's.
/// The copies, and per type what was copied and into how many rooms.
pub(super) fn copy_room_pipes(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    runs: &[cadaddy_walk3d::MepRun],
    pipe: &dyn Fn(&cadaddy_walk3d::MepRun) -> bool,
) -> (Vec<cadaddy_walk3d::MepRun>, BTreeMap<String, usize>) {
    let mut out: Vec<cadaddy_walk3d::MepRun> = Vec::new();
    let mut report: BTreeMap<String, usize> = BTreeMap::new();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let pipes: Vec<&cadaddy_walk3d::MepRun> = runs.iter().filter(|r| pipe(r) && r.top_ft.is_none() && r.points.len() >= 2).collect();
    if types.is_empty() || pipes.is_empty() {
        return (out, report);
    }
    let k_in = super::perceive::units_per_inch(d);
    let upf = 12.0 * k_in;
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    // The runs' own name of each storey (a room's level may be written another way).
    let mut storey_names: BTreeMap<String, String> = BTreeMap::new();
    for r in &pipes {
        storey_names.entry(digits(&r.level)).or_insert_with(|| r.level.clone());
    }
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let grown = |b: &[f64; 4], m: f64| [b[0] - m, b[1] - m, b[2] + m, b[3] + m];
    let within = |b: &[f64; 4], p: &[f64; 2]| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3];
    let length = |r: &cadaddy_walk3d::MepRun| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>();
    // How much of a system's pipe (drawing units) lies inside `b`, sampled every half foot.
    let inside_len = |list: &[&cadaddy_walk3d::MepRun], storey: &str, system: &str, b: &[f64; 4]| {
        let mut l = 0.0;
        for r in list.iter().filter(|r| r.system == system && digits(&r.level) == storey) {
            for w in r.points.windows(2) {
                let [a, c] = w else { continue };
                let seg = (c[0] - a[0]).hypot(c[1] - a[1]);
                let n = ((seg / (0.5 * upf)).ceil() as usize).clamp(1, 2_000);
                for k in 0..n {
                    let t = (k as f64 + 0.5) / n as f64;
                    if within(b, &[a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t]) {
                        l += seg / n as f64;
                    }
                }
            }
        }
        l
    };
    // Each typed room's own pipes: wholly in its outline or its walls (not its box: a corridor's
    // box holds the floor's mains).
    let near_outline = |o: &[cadaddy_geom::Vec2], p: &[f64; 2]| {
        let q = cadaddy_geom::Vec2::new(p[0], p[1]);
        cadaddy_geom::point_in_polygon(o, q)
            || o.iter().zip(o.iter().cycle().skip(1)).any(|(a, b)| super::runtidy::seg_dist(q, *a, *b) <= ROOM_PIPE_MARGIN_FT * upf)
    };
    // A branch that ends in the room and goes on out to its main: the room's part of it.
    let in_room: Vec<Vec<cadaddy_walk3d::MepRun>> = rooms
        .iter()
        .zip(&room_boxes)
        .map(|((_, level, outline, _), b)| {
            let g = grown(b, ROOM_PIPE_MARGIN_FT * upf);
            let inside = |p: &[f64; 2]| within(&g, p) && near_outline(outline, p);
            let mut mine = Vec::new();
            for r in pipes.iter().filter(|r| digits(&r.level) == digits(level)) {
                for (first, points) in end_pieces(&r.points, &inside) {
                    let mut part = (*r).clone();
                    if points.len() != r.points.len() {
                        part.bottoms_ft =
                            (first..first + points.len() - 1).map(|i| r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(0.0)).collect();
                    }
                    part.points = points;
                    if length(&part) >= upf {
                        mine.push(part);
                    }
                }
            }
            mine
        })
        .collect();
    // A typical room's layout goes only into a room of its size (either way round).
    let same_size = |a: &[f64; 4], b: &[f64; 4]| {
        let (wa, ha, wb, hb) = (a[2] - a[0], a[3] - a[1], b[2] - b[0], b[3] - b[1]);
        let close = |x: f64, y: f64| (x - y).abs() <= ROOM_SIZE_SHARE * x.max(y);
        (close(wa, wb) && close(ha, hb)) || (close(wa, hb) && close(ha, wb))
    };
    if in_room.iter().all(Vec::is_empty) {
        return (out, report);
    }
    let views = typical_views(d, job, &types, &vocabulary, upf);
    let floor_lines = FloorLines::new(d, &room_boxes, ROOM_FIT_MARGIN_FT * upf, upf);
    let fit = |vi: &([f64; 4], Vec<cadaddy_geom::Vec2>), ri: usize| {
        let b = room_boxes.get(ri)?;
        rigid_room_fit(&vi.1, vi.0, *b, &floor_lines, ROOM_FIT_MARGIN_FT * upf, 6.0 * k_in).map(|(f, _)| f).filter(|f| f.rigid)
    };
    // The rooms each room stacks with on the other floors (rules data's order: below, then above).
    let fill = super::waterfill::rules();
    let stacking = room_stacking(&rooms, upf, &fill.stack_on);
    // What is on the plans, and each copy as it goes in: no pipe laid twice.
    let mut grid = super::runtidy::PipeGrid::new(upf);
    for r in &pipes {
        grid.add(&digits(&r.level), r);
    }
    for words in &types {
        let Some(vs) = views.get(words) else { continue };
        let of_type: Vec<usize> = (0..rooms.len()).filter(|i| rooms.get(*i).is_some_and(|r| type_words(&r.0, None) == *words)).collect();
        // A typical room repeats on a floor; a space one of a floor (its corridor) runs the floor's
        // own pipes.
        let mut per_storey: BTreeMap<String, usize> = BTreeMap::new();
        for i in &of_type {
            if let Some((_, level, _, _)) = rooms.get(*i) {
                *per_storey.entry(digits(level)).or_default() += 1;
            }
        }
        if per_storey.values().all(|n| *n < 2) {
            continue;
        }
        // Floor by floor, the type's pipes of that floor's own plans, system by system from its
        // room with the most of it, each taken back into the view (by its index in `vs`) that
        // goes into its room: the type's rooms of one hand fit one of its views, of the other hand
        // another. Another floor's rooms never make this floor's set.
        let mut storeys: Vec<String> = of_type.iter().filter_map(|i| rooms.get(*i)).map(|r| digits(&r.1)).collect();
        storeys.sort();
        storeys.dedup();
        type Set = Vec<(usize, [f64; 4], cadaddy_walk3d::MepRun)>;
        let mut sets: BTreeMap<String, (Set, BTreeSet<String>, Vec<String>)> = BTreeMap::new();
        for storey in &storeys {
            let mut by_len: Vec<usize> = of_type
                .iter()
                .copied()
                .filter(|i| rooms.get(*i).is_some_and(|r| digits(&r.1) == *storey) && in_room.get(*i).is_some_and(|f| !f.is_empty()))
                .collect();
            by_len.sort_by(|a, b| {
                let l = |i: &usize| in_room.get(*i).map_or(0.0, |v| v.iter().map(&length).sum::<f64>());
                l(b).total_cmp(&l(a))
            });
            let mut set: Set = Vec::new();
            let mut systems: BTreeSet<String> = BTreeSet::new();
            let mut sources: Vec<String> = Vec::new();
            for src in by_len {
                let mine: Vec<&cadaddy_walk3d::MepRun> = in_room.get(src).into_iter().flatten().filter(|r| !systems.contains(&r.system)).collect();
                if mine.is_empty() {
                    continue;
                }
                let Some((vi, fit_src)) = vs.iter().enumerate().find_map(|(i, v)| fit(v, src).map(|f| (i, f))) else { continue };
                let Some(src_box) = room_boxes.get(src).copied() else { continue };
                for r in mine {
                    let Some(points) = r.points.iter().map(|p| view_point(*p, fit_src)).collect::<Option<Vec<[f64; 2]>>>() else { continue };
                    let mut copy = r.clone();
                    copy.points = points;
                    set.push((vi, src_box, copy));
                }
                systems.extend(set.iter().map(|(_, _, r)| r.system.clone()));
                if let Some((_, _, _, number)) = rooms.get(src) {
                    sources.push(number.clone());
                }
            }
            if !set.is_empty() {
                sets.insert(storey.clone(), (set, systems, sources));
            }
        }
        // Every system some floor's rooms of the type hold.
        let all_systems: BTreeSet<String> = sets.values().flat_map(|(_, y, _)| y.iter().cloned()).collect();
        if all_systems.is_empty() {
            continue;
        }
        // Each room of the type: the systems it holds none of, from its floor's set; a system its
        // floor's plans draw in no room of the type comes from the room it stands on (or under) on
        // another floor (the same type at the same place: that room's own pipes of it, moved onto
        // it, marked derived), never from another floor's room elsewhere.
        let mut took = 0usize;
        let mut stacked = 0usize;
        // The pipes each room took, by the room: a room above takes the ones laid into the room it
        // stands on.
        let mut laid: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut order: Vec<usize> = of_type.clone();
        // The rooms whose floor has a set first: the rooms stacked on them take what they laid.
        order.sort_by_key(|ri| rooms.get(*ri).is_none_or(|r| !sets.contains_key(&digits(&r.1))));
        for ri in order {
            let Some((_, level, _, _)) = rooms.get(ri) else { continue };
            let b = room_boxes.get(ri).copied().unwrap_or_default();
            let storey = digits(level);
            let core = grown(&b, -upf);
            let mine = sets.get(&storey);
            let mut fits: BTreeMap<usize, Option<RoomFit>> = BTreeMap::new();
            let (mut added, mut derived) = (false, false);
            for system in &all_systems {
                let placed: Vec<&cadaddy_walk3d::MepRun> = pipes.iter().copied().chain(out.iter()).collect();
                if inside_len(&placed, &storey, system, &core) >= ROOM_HAS_PIPE_FT * upf {
                    continue;
                }
                let mut copies: Vec<cadaddy_walk3d::MepRun> = Vec::new();
                if let Some((set, _, _)) = mine.filter(|m| m.1.contains(system)) {
                    for (vi, _, r) in set.iter().filter(|(_, src_box, r)| r.system == *system && same_size(src_box, &b)) {
                        let Some(v) = vs.get(*vi) else { continue };
                        let Some(fit_t) = *fits.entry(*vi).or_insert_with(|| fit(v, ri)) else { continue };
                        let Some(points) = r.points.iter().map(|p| place_in_room(*p, v.0, b, fit_t)).collect::<Option<Vec<[f64; 2]>>>() else {
                            continue;
                        };
                        let mut copy = r.clone();
                        copy.points = points;
                        copies.push(copy);
                    }
                } else {
                    // The room it stacks with whose pipes of the system (its own floor's, or laid
                    // into it from its floor's set) are there.
                    let theirs = |rj: usize| -> Vec<cadaddy_walk3d::MepRun> {
                        in_room
                            .get(rj)
                            .into_iter()
                            .flatten()
                            .chain(laid.get(&rj).into_iter().flatten().filter_map(|k| out.get(*k)))
                            .filter(|r| r.system == *system)
                            .cloned()
                            .collect()
                    };
                    let Some((rj, off, src)) =
                        stacking.get(ri).into_iter().flatten().map(|(rj, off)| (*rj, *off, theirs(*rj))).find(|(_, _, v)| !v.is_empty())
                    else {
                        continue;
                    };
                    let (from_level, from_room) = rooms.get(rj).map(|(n, l, _, num)| (l.clone(), stamped_room(n, num, rj))).unwrap_or_default();
                    for r in src {
                        let mut copy = r;
                        copy.points = copy.points.iter().map(|p| [p[0] + off[0], p[1] + off[1]]).collect();
                        copy.height_source = super::waterfill::DERIVED.into();
                        copy.size_source = format!(
                            "derived from {from_level}: room {from_room} there is of its type at the same place, and that floor's plans draw its pipes; {}",
                            fill.room_stack_basis
                        );
                        copies.push(copy);
                    }
                    derived = true;
                }
                for mut copy in copies {
                    if grid.covered(&storey, &copy) >= ROOM_PIPE_DRAWN_SHARE {
                        continue;
                    }
                    copy.level = storey_names.get(&storey).cloned().unwrap_or_else(|| level.clone());
                    copy.id = String::new();
                    copy.objects = Vec::new();
                    grid.add(&storey, &copy);
                    laid.entry(ri).or_default().push(out.len());
                    out.push(copy);
                    added = true;
                }
            }
            took += usize::from(added && !derived);
            stacked += usize::from(added && derived);
            if out.len() >= MAX_STAMPED {
                break;
            }
        }
        let label = words.iter().cloned().collect::<Vec<_>>().join(" ");
        let said: Vec<String> = sets
            .iter()
            .map(|(storey, (set, systems, sources))| {
                let one = format!("{} pipes of {systems:?} from rooms {sources:?}", set.len());
                if sets.len() == 1 { one } else { format!("storey {storey}: {one}") }
            })
            .collect();
        report.insert(format!("{label}: {}", said.join("; ")), took);
        if stacked > 0 {
            report.insert(format!("{label}: rooms with pipes derived from the room they stack with on another floor"), stacked);
        }
    }
    (out, report)
}
