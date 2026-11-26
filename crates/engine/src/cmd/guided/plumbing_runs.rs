//! Plumbing: fixtures, water and drain, stacks, risers and fixture legs.

use super::*;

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
        .filter(|dv| dv.kind == "plumbing fixture")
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
            values: Some(json!({"level": level, "storey": storey_key(level), "from": from, "from_storey": from.map(storey_key)})),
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
        let (Some(level), Some(sys)) = (v["level"].as_str(), v["system"].as_str()) else { continue };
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
    for d in devices.iter().filter(|d| d.kind == "plumbing fixture") {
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
            .filter(|d| d.kind == "plumbing fixture" && storey_key(&d.level) == *key)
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
            json!({"needs": n_needs, "served": inf.served, "runs": inf.runs.len(), "ft": ft, "unserved": inf.unserved, "no_water_plan": planless, "fed_from": fed_from.map(|f| &f.0), "fed_lines": fed_lines, "drawn_left_to_legs": to_legs, "outside": outside}),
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

/// The finding on the storeys whose plans draw water or sanitary pipe and that got no plumbing
/// fixture (`fixtureless_levels` of [`super::plumbing::connect`]'s report): pipe that serves
/// fixtures and none built is a gap the job says, never a quiet zero. `read` says what the job
/// found to build fixtures from (the schedule, the plans' tags).
pub(super) fn fixtureless_finding(job: &mut GuidedJob, report: &Value, read: &str) {
    let Some(levels) = report.get("fixtureless_levels").and_then(Value::as_object).filter(|m| !m.is_empty()) else { return };
    let fixtures = report.get("fixture_elements").and_then(Value::as_u64).unwrap_or(0);
    let per: Vec<String> = levels
        .iter()
        .take(MAX_FIXTURELESS_LISTED)
        .map(|(level, by)| {
            let systems: Vec<String> =
                by.as_object().into_iter().flatten().map(|(sys, ft)| format!("{sys} {:.0} ft", ft.as_f64().unwrap_or(0.0))).collect();
            format!("{} ({})", if level.is_empty() { "no level" } else { level }, systems.join(", "))
        })
        .collect();
    let more = levels.len().saturating_sub(MAX_FIXTURELESS_LISTED);
    let title = if fixtures == 0 {
        format!("No plumbing fixtures built beside drawn water and sanitary pipe on {} levels", levels.len())
    } else {
        format!("{} levels with drawn water or sanitary pipe have no plumbing fixture", levels.len())
    };
    progress_line(&format!("  levels with drawn water or sanitary pipe and no plumbing fixture: {}", per.join("; ")));
    job.add_finding(
        StageName::BimBuild,
        &title,
        &format!(
            "Drawn pipe that serves fixtures, with no fixture on its level: {}{}. Plumbing fixtures in the model: {fixtures}; {read}",
            per.join("; "),
            if more > 0 { format!(" and {more} more") } else { String::new() }
        ),
        if fixtures == 0 { 3 } else { 2 },
        vec![
            "Check that the plumbing fixture schedule was read (its sheet and title) and that the plumbing plans' fixture tags match its marks"
                .into(),
            "Where the plumbing plans tag no fixtures, place them from the architectural plans' fixture symbols".into(),
        ],
        None,
        false,
    );
}

/// The job's plumbing sheets (their numbers, upper case, as [`sheet_key`] gives them): the
/// sheets numbered as plumbing ones, the ones classify gave the plumbing discipline, and the ones
/// whose title names the plumbing trade (`sheets.title_discipline`): a plumbing plan whose
/// number was read as another trade's, or that carries no trade letter, is still a plumbing plan.
pub(super) fn plumbing_sheets(job: &GuidedJob) -> BTreeSet<String> {
    let p = |d: &str| d.eq_ignore_ascii_case("P");
    let mut out: BTreeSet<String> =
        job.sheet_spans.iter().map(|sp| sheet_key(&sp.sheet)).filter(|k| p(&cadaddy_mepfix::sheet_facts::discipline_of(k))).collect();
    for c in job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).into_iter().flatten() {
        let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        let number = sheet_key(text("number"));
        if !number.is_empty() && (p(text("discipline")) || infer_discipline_from_title(text("title")).is_some_and(p)) {
            out.insert(number);
        }
    }
    out.extend(job.sheet_regions.iter().filter(|r| p(&r.discipline)).map(|r| sheet_key(&r.number)));
    out
}

/// The sheets plumbing fixture tags are read on (Q6893): the plumbing sheets ([`plumbing_sheets`])
/// save the architectural series' (an architect's `DIMENSIONED PLUMBING PLAN` locates the
/// fixtures the plumbing plan tags, under its own notes' numbers), and the combined trades' plans
/// titled so (`sheets.combined_mep_title_words`: an `MEP ROOF PLAN` tags the roof's hydrant).
pub(super) fn fixture_tag_sheets(job: &GuidedJob) -> BTreeSet<String> {
    let mut out = plumbing_sheets(job);
    out.retain(|k| !cadaddy_mepfix::sheet_facts::discipline_of(k).eq_ignore_ascii_case("A"));
    let combined = cadaddy_mepfix::wordrules::words("sheets.combined_mep_title_words");
    for c in job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).into_iter().flatten() {
        let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        let number = sheet_key(text("number"));
        // The title's words, spaced, so a designation is matched whole (`MEP`, not a word's start).
        let words: Vec<String> = text("title")
            .to_ascii_uppercase()
            .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '/' || ch == '&' || ch == '.'))
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        let title = format!(" {} ", words.join(" "));
        if !number.is_empty() && combined.iter().any(|w| title.contains(&format!(" {w} "))) {
            out.insert(number);
        }
    }
    out
}

/// The set's plumbing fixture schedule: on a plumbing sheet that isn't a plan, else on a
/// plumbing plan, else under a plumbing fixture schedule's title on any other trade's sheet
/// (`schedules.plumbing_fixture_titles`: an architectural sheet's schedules, a combined schedules
/// sheet, a plumbing sheet classify gave another trade's number), loaded or read again from its
/// file. A sheet whose own title names a plumbing fixture schedule is read whole as one, whatever
/// its table's header (Q6705). A schedule an agent read off a sheet's picture (a schedule printed
/// as an image: [`picture_plumbing_schedules`]) is taken first. With the page it is on, its sheet
/// and how many pages were looked at.
///
/// A tag the plumbing trade's own fixture tables list (its sheets that aren't plans:
/// [`cadaddy_mepfix::equip_reader::fixture_names`]) that the schedule found has no row for (a
/// copy of the schedule on another trade's sheet printing that row with no name) joins it, named
/// as that table names it (Q6894; [`find_plumbing_schedule_added`] says which).
pub(super) fn find_plumbing_schedule(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> (Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, cadaddy_doc::Drawing, String)>, usize) {
    let (found, looked, _) = find_plumbing_schedule_added(d, job);
    (found, looked)
}

/// [`find_plumbing_schedule`], with the rows the plumbing tables added (each: tag, name, and the
/// sheet and table naming it).
#[allow(clippy::type_complexity)]
pub(super) fn find_plumbing_schedule_added(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> (
    Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, cadaddy_doc::Drawing, String)>,
    usize,
    Vec<cadaddy_mepfix::equip_reader::ListedFixture>,
) {
    let (mut found, looked) = find_plumbing_schedule_read(d, job);
    let mut added = Vec::new();
    if let Some((sch, _, _)) = &mut found {
        let mut tables = Vec::new();
        for (number, page) in non_plan_pages(job, "P") {
            tables.extend(cadaddy_mepfix::equip_reader::read_tables(&page, &number));
        }
        added = add_listed_fixtures(sch, &cadaddy_mepfix::equip_reader::fixture_names(&tables));
    }
    (found, looked, added)
}

/// The fixtures `listed` names that `sch` has no row for, added to it (each its listed name and
/// remarks): those added.
pub(super) fn add_listed_fixtures(
    sch: &mut cadaddy_mepfix::fixture_schedule::FixtureSchedule,
    listed: &[cadaddy_mepfix::equip_reader::ListedFixture],
) -> Vec<cadaddy_mepfix::equip_reader::ListedFixture> {
    let have: BTreeSet<String> = sch.rows.iter().map(|r| r.tag.trim().to_ascii_uppercase()).collect();
    let mut added = Vec::new();
    for f in listed {
        if have.contains(&f.tag) || sch.rows.len() >= MAX_LISTED_ROWS {
            continue;
        }
        sch.rows.push(cadaddy_mepfix::fixture_schedule::ScheduledFixture {
            tag: f.tag.clone(),
            fixture: f.fixture.clone(),
            remarks: f.remarks.clone(),
            ..Default::default()
        });
        added.push(f.clone());
    }
    added
}

/// Most rows a plumbing fixture schedule is grown to by [`add_listed_fixtures`].
const MAX_LISTED_ROWS: usize = 2_000;

/// [`find_plumbing_schedule`] before the plumbing tables' rows join it.
fn find_plumbing_schedule_read(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> (Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, cadaddy_doc::Drawing, String)>, usize) {
    use cadaddy_mepfix::fixture_schedule as fsch;
    if let Some((s, sheet)) = super::strokesheets::answered_plumbing(job) {
        return (Some((s, cadaddy_doc::Drawing::default(), sheet)), 0);
    }
    let plumbing = plumbing_sheets(job);
    let titled = plumbing_schedule_sheets(job);
    // A page read as the set's lettering gives it; on a sheet titled for the schedule, read whole
    // as a titled schedule's.
    let read_page = |name: &str, page: &cadaddy_doc::Drawing| {
        fsch::read(page).or_else(|| if titled.contains(&sheet_key(name)) { fsch::read_titled(page) } else { None })
    };
    let mut looked = 0usize;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    // The plumbing sheets that aren't plans: the plumbing trade's, then the ones titled as
    // plumbing sheets under another trade's letter.
    let mut pages = non_plan_pages(job, "P");
    pages.extend(pages_where(job, &|number: &str, d: &str, kind: &str, _title: &str| {
        !kind.contains("plan") && !d.eq_ignore_ascii_case("P") && plumbing.contains(&sheet_key(number))
    }));
    for (name, page) in pages {
        looked += 1;
        seen.insert(sheet_key(&name));
        if let Some(s) = read_page(&name, &page) {
            return (Some((s, page, name)), looked);
        }
    }
    // The loaded plumbing sheets, then every other loaded sheet that prints the title.
    let refs = job_sheet_refs(job);
    // (a plan read in its plan's view only is read whole here: its schedules print beside the
    // plan, Q6895)
    let mut whole = |r: &&super::printmep::SheetRef| seen.insert(sheet_key(&r.number));
    for r in refs
        .iter()
        .filter(|r| r.discipline.eq_ignore_ascii_case("P") || plumbing.contains(&sheet_key(&r.number)) || titled.contains(&sheet_key(&r.number)))
        .filter(|r| whole(r))
        .take(MAX_LEGEND_SHEETS)
    {
        looked += 1;
        let sd = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        if let Some(s) = read_page(&r.number, &sd) {
            return (Some((s, sd, r.number.clone())), looked);
        }
    }
    let mut loaded = |r: &&super::printmep::SheetRef| r.view.is_none() && seen.insert(sheet_key(&r.number));
    let titles: Vec<(u64, cadaddy_geom::Vec2)> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.rotation.abs() < 0.05 && fsch::is_plumbing_title(&t.value) => Some((e.handle.0, t.insert.xy())),
            _ => None,
        })
        .take(MAX_LEGEND_SHEETS * 4)
        .collect();
    if !titles.is_empty() {
        for r in refs.iter().filter(|r| loaded(r)) {
            let [x0, y0, x1, y1] = r.rect;
            let here = titles.iter().any(|(h, at)| match r.span {
                Some((lo, hi)) => *h >= lo && *h < hi,
                None => at.x >= x0 && at.x <= x1 && at.y >= y0 && at.y <= y1,
            });
            if !here {
                continue;
            }
            looked += 1;
            let sd = super::printmep::sheet_drawing(d, r);
            if let Some(s) = fsch::read_under_title(&sd) {
                return (Some((s, sd, r.number.clone())), looked);
            }
        }
    }
    // The other trades' schedule sheets the drawing doesn't hold, read again from their files.
    let held: BTreeSet<String> = refs.iter().map(|r| sheet_key(&r.number)).collect();
    let others = pages_where(job, &|number: &str, _d: &str, kind: &str, title: &str| {
        let key = sheet_key(number);
        !held.contains(&key)
            && !seen.contains(&key)
            && (!kind.contains("plan") || fsch::is_plumbing_title(title))
            && (kind == "schedule" || title.to_ascii_uppercase().contains("SCHEDULE") || fsch::is_plumbing_title(title))
    });
    for (name, page) in others {
        looked += 1;
        let found = fsch::read_under_title(&page).or_else(|| if titled.contains(&sheet_key(&name)) { fsch::read_titled(&page) } else { None });
        if let Some(s) = found {
            return (Some((s, page, name)), looked);
        }
    }
    (None, looked)
}

/// The plumbing fixture tag the set's legend draws ([`super::fixturetags::legend_tag`]), looked
/// for when the schedule marks its fixtures with bare numbers or letters (Q6893): on the
/// schedule's page (`page`, of sheet `sheet`), the loaded plumbing sheets, then the sheets that
/// aren't plans of the piping trades (`piping_legend_disciplines`) and of the mechanical series
/// (a small set's combined MEP legend), read again from their files.
pub(super) fn fixture_tag_legend(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    schedule: &cadaddy_mepfix::fixture_schedule::FixtureSchedule,
    page: &cadaddy_doc::Drawing,
    sheet: &str,
) -> Option<super::fixturetags::LegendTag> {
    use super::fixturetags as ft;
    if !schedule.rows.iter().any(|r| ft::is_bare_mark(&r.tag)) {
        return None;
    }
    let plumbing = plumbing_sheets(job);
    if let Some(t) = ft::legend_tag(sheet, page, plumbing.contains(&sheet_key(sheet))) {
        return Some(t);
    }
    let mut seen: BTreeSet<String> = BTreeSet::from([sheet_key(sheet)]);
    for r in job_sheet_refs(job).iter().filter(|r| plumbing.contains(&sheet_key(&r.number))).take(MAX_LEGEND_SHEETS) {
        if !seen.insert(sheet_key(&r.number)) {
            continue;
        }
        let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        if let Some(t) = ft::legend_tag(&r.number, &sub, true) {
            return Some(t);
        }
    }
    let piping = super::symtable::piping_legend_disciplines();
    let rank = |number: &str, discipline: &str, _: &str, _: &str| {
        let dsc = discipline.trim().to_ascii_uppercase();
        if seen.contains(&sheet_key(number)) {
            None
        } else if piping.contains(&dsc) {
            Some(0)
        } else {
            dsc.starts_with('M').then_some(1)
        }
    };
    sheet_pages_ranked(job, &rank, false, MAX_PAGES_READ_AGAIN, &BTreeSet::new())
        .into_iter()
        .find_map(|(n, page)| ft::legend_tag(&n, &page, plumbing.contains(&sheet_key(&n))))
}

/// The set's sheets whose own title (as classify read it) names a plumbing fixture schedule
/// ([`cadaddy_mepfix::fixture_schedule::is_plumbing_title`]): their numbers, as [`sheet_key`]
/// gives them.
pub(super) fn plumbing_schedule_sheets(job: &GuidedJob) -> BTreeSet<String> {
    job.sheets
        .as_ref()
        .and_then(|v| v.get("sheets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.get("title").and_then(Value::as_str).is_some_and(cadaddy_mepfix::fixture_schedule::is_plumbing_title))
        .filter_map(|c| c.get("number").and_then(Value::as_str).map(sheet_key))
        .filter(|k| !k.is_empty())
        .collect()
}

/// No plumbing fixture schedule read off the set while a sheet is titled for one: each such sheet
/// where a raster image covers a good part of it (a schedule printed as a picture: no text to
/// read, [`raster_sheets`]) is asked at the agent checkpoint to be read off its picture
/// ([`super::strokesheets::ask_picture_table`]); the answer is the schedule the next build takes
/// ([`find_plumbing_schedule`]). The sheets asked for.
pub(super) fn picture_plumbing_schedules(job: &mut GuidedJob) -> Vec<String> {
    let titled = plumbing_schedule_sheets(job);
    if titled.is_empty() {
        return Vec::new();
    }
    let numbers: Vec<&str> = titled.iter().map(String::as_str).collect();
    let rasters = raster_sheets(job, &numbers);
    let mut asked = Vec::new();
    for (number, share) in rasters {
        super::strokesheets::ask_picture_table(job, &number, "plumbing fixture schedule", share);
        asked.push(number);
    }
    asked
}

/// The set's plumbing fixture schedule (as [`find_plumbing_schedule`] finds it), its sheet and the
/// rough-in table: on the schedule's sheet, else on another plumbing sheet that isn't a plan.
pub(crate) fn plumbing_schedule_docs(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, Vec<cadaddy_mepfix::fixture_schedule::ConnectionRow>, String)> {
    let (schedule, page, sheet) = find_plumbing_schedule(d, job).0?;
    let connections = rough_in_table(job, &page);
    Some((schedule, connections, sheet))
}

/// The set's rough-in table: on the fixture schedule's page, else on another plumbing sheet that
/// isn't a plan.
pub(super) fn rough_in_table(job: &GuidedJob, page: &cadaddy_doc::Drawing) -> Vec<cadaddy_mepfix::fixture_schedule::ConnectionRow> {
    use cadaddy_mepfix::fixture_schedule as fsch;
    let connections = fsch::read_connections_on(page);
    if !connections.is_empty() {
        return connections;
    }
    non_plan_pages(job, "P").iter().map(|(_, page)| fsch::read_connections_on(page)).find(|c| !c.is_empty()).unwrap_or_default()
}

/// A fixture's waste and vent sizes its documents give, by system ([`super::waterfill::FillRules::doc_sizes_ranked`]):
/// its schedule row's own size columns, else (system by system) the rough-in table's row for its
/// name; below grade (`below_grade`: on the lowest storey) the below-grade waste column first,
/// whichever document prints it: a below-grade size in the rough-in table outranks the
/// schedule row's plain waste size, which is the size above grade (Q6761: a lavatory's waste
/// stub under the slab at the table's 2 in below grade, not the row's 1-1/2 in).
pub(crate) fn fixture_doc_sizes(
    fill: &super::waterfill::FillRules,
    products: &super::plumbproducts::Rules,
    row: Option<&cadaddy_mepfix::fixture_schedule::ScheduledFixture>,
    rough_in: &[cadaddy_mepfix::fixture_schedule::ConnectionRow],
    below_grade: bool,
) -> BTreeMap<String, (f64, String)> {
    let Some(row) = row else { return BTreeMap::new() };
    let mut out = fill.doc_sizes_ranked(&row.connections, below_grade, &format!("the fixture schedule's {} row", row.tag.trim()));
    if let Some((cr, _)) = super::plumbproducts::connection_row(products, rough_in, &row.fixture, &row.description) {
        for (k, v) in fill.doc_sizes_ranked(&cr.sizes, below_grade, &format!("the rough-in table's {} row", cr.fixture.trim())) {
            match out.get(&k) {
                // Above grade the row's own sizes stand; below grade the column the rules try
                // first (the below-grade one) wins, the row's on a tie.
                Some(have) if !below_grade || have.0 <= v.0 => {}
                _ => {
                    out.insert(k, v);
                }
            }
        }
    }
    out.into_iter().map(|(k, (_, v, why))| (k, (v, why))).collect()
}

/// Most plumbing fixtures read from a set's plans.
pub(super) const MAX_FIXTURES: usize = 20_000;
/// Lettered numbers (a numbered schedule's tags on the plans) checked against the plans' grid
/// bubbles, at most: each check looks at the whole drawing once.
pub(super) const MAX_NUMBERED_BUBBLE_CHECKS: usize = 400;
/// A fixture tag this many of its letter heights or nearer a riser or isometric diagram (outside
/// every plan view) labels the diagram's symbol, not a fixture of the plan (Q6896).
pub(super) const DIAGRAM_TAG_REACH: f64 = 6.0;

/// Numbers past a numbered schedule's last mark a shape must hold to be taken for its sheet's
/// note markers' shape (Q6755).
pub(super) const NOTE_SHAPE_VOTES: usize = 2;
/// Bare numbers of one sheet looked at as views' callouts, at most (a guard on hostile files).
pub(super) const MAX_TAGS_PER_SHEET: usize = 4_000;
/// Rooms listed by name in a report where nothing furnishes them, at most.
pub(super) const MAX_ALONE_LISTED: usize = 20;

/// [`plumbing_fixtures_in`] with the sheets' views read afresh: the fixtures only.
#[cfg(test)]
pub(super) fn plumbing_fixtures(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    schedule: &cadaddy_mepfix::fixture_schedule::FixtureSchedule,
) -> Vec<super::readers::ReadDevice> {
    plumbing_fixtures_in(d, job, schedule, &SheetViews::default(), None).0
}

/// The plumbing fixtures the plumbing plans tag: each tag the schedule lists, lettered on a
/// plumbing sheet, as a device of kind `plumbing fixture` where it is printed. Not the sheet's own
/// number in its title block (P-2 is a sheet and a lavatory), nor lettering larger than a tag's.
/// Not a tag in a view of its sheet that is no plan (a riser or isometric diagram, a schedule, a
/// detail: `views`, the sheets' views read once for the build): that view draws the plan's
/// fixtures again, never more of them (Q6705). Not a bare number the sheet's keynote list numbers
/// that is printed as its keynote marker, where its schedule row's fixture is of no family the
/// architectural plans draw (a drawn one is kept for the fit to judge: [`numbered_marks_off_fixtures`]).
/// Where the plumbing legend draws the fixtures' tag (`tag`, [`super::fixturetags::legend_tag`]),
/// a bare mark (a number, a letter: [`super::fixturetags::is_bare_mark`]) is a fixture's only
/// in that tag's outline, about its size: not in a hexagon, a circle or a diamond, not lettered
/// plain (Q6893). With the marks left out and why (handle, reason).
pub(super) fn plumbing_fixtures_in(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    schedule: &cadaddy_mepfix::fixture_schedule::FixtureSchedule,
    views: &SheetViews,
    tag: Option<&super::fixturetags::LegendTag>,
) -> (Vec<super::readers::ReadDevice>, Vec<(String, String)>) {
    let tags: BTreeSet<&str> = schedule.rows.iter().map(|r| r.tag.as_str()).collect();
    let plumbing = fixture_tag_sheets(job);
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| plumbing.contains(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    // A detail callout's bubble (`7` over `P-7`) names a sheet of the set under its view number: not
    // a fixture, though the schedule has a P-7 and the bubble is the tags' own hexagon.
    let sheet_numbers: BTreeSet<String> = job
        .sheet_regions
        .iter()
        .map(|r| r.number.split('/').next().unwrap_or(&r.number).trim().to_ascii_uppercase())
        .chain(
            job.sheets
                .as_ref()
                .and_then(|v| v.get("sheets"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.get("number").and_then(Value::as_str).map(|n| n.trim().to_ascii_uppercase())),
        )
        .collect();
    let view_numbers: Vec<(cadaddy_geom::Vec2, &str)> = d
        .model
        .iter()
        .filter(|e| spans.iter().any(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)))
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if (1..=2).contains(&t.value.trim().len()) && t.value.trim().chars().all(|c| c.is_ascii_digit()) => {
                Some((t.insert.xy(), sheet_of_handle(&spans, e.handle.0)))
            }
            _ => None,
        })
        .take(MAX_FIXTURES)
        .collect();
    let callout = |value: &str, t: &cadaddy_doc::Text, sheet: &str| {
        let h = t.height.max(1e-6);
        sheet_numbers.contains(&value.to_ascii_uppercase())
            && view_numbers.iter().any(|(p, s)| *s == sheet && (p.x - t.insert.x).abs() <= 3.0 * h && p.y > t.insert.y && p.y - t.insert.y <= 4.0 * h)
    };
    let mut found: Vec<(String, [f64; 2], f64, String, cadaddy_doc::Handle)> = Vec::new();
    // The lettered numbers among them (a numbered schedule's tags), by index.
    let mut numbered: Vec<usize> = Vec::new();
    for e in d.model.iter() {
        // Lettered, or a tag symbol's attribute (the hexagon P-1 by a water closet).
        let (lettered, symbol): (Vec<&cadaddy_doc::Text>, bool) = match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => (vec![t], false),
            cadaddy_doc::EntityKind::Insert(ins) => (ins.attribs.iter().take(8).map(|a| &a.text).collect(), true),
            _ => continue,
        };
        let Some((sheet, _, _)) = spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)) else { continue };
        for t in lettered {
            // A tag lettered in quotes or brackets is the mark inside them (Q6745).
            let value = cadaddy_walk3d::marks::bare_mark(&t.value);
            // The sheet's own number lettered on it (its title block's, a reference to it) is no
            // fixture; a tag symbol's of that mark is one (a sheet whose number is also a fixture
            // mark tags its floors' own fixtures with it: never left to another floor's).
            if !(tags.contains(value) && t.height.is_finite() && t.height > 0.0 && t.insert.is_finite())
                || (!symbol && sheet_key(sheet) == value)
                || callout(value, t, sheet)
            {
                continue;
            }
            found.push((value.to_string(), [t.insert.x, t.insert.y], t.height, sheet.to_string(), e.handle));
            if !symbol && cadaddy_mepfix::fixture_schedule::is_numbered_tag(value) {
                numbered.push(found.len() - 1);
            }
        }
        if found.len() >= MAX_FIXTURES {
            break;
        }
    }
    // A schedule that numbers its fixtures (`1`, `2`): a number lettered at a grid bubble of that
    // label is the plan's grid, not a fixture's tag (fix-schedule-plan-mark-header-unread).
    if !numbered.is_empty() {
        let points: Vec<(cadaddy_geom::Vec2, String)> = numbered
            .iter()
            .take(MAX_NUMBERED_BUBBLE_CHECKS)
            .filter_map(|i| found.get(*i))
            .map(|f| (cadaddy_geom::Vec2::new(f.1[0], f.1[1]), f.0.clone()))
            .collect();
        let at_bubble = super::grids::at_grid_bubbles(d, &points, super::elemprops::units_per_foot(d) / 12.0);
        let grids: BTreeSet<usize> = numbered.iter().take(MAX_NUMBERED_BUBBLE_CHECKS).zip(&at_bubble).filter(|(_, b)| **b).map(|(i, _)| *i).collect();
        if !grids.is_empty() {
            found = found.into_iter().enumerate().filter(|(i, _)| !grids.contains(i)).map(|(_, f)| f).collect();
        }
    }
    let mut left: Vec<(String, String)> = Vec::new();
    // Each plumbing sheet's rectangles (a several-view sheet's views share its sheet's).
    let inside = |r: &[f64; 4], p: &[f64; 2]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
    let mut rects: BTreeMap<String, Vec<[f64; 4]>> = BTreeMap::new();
    for r in job.sheet_regions.iter().filter(|r| plumbing.contains(&sheet_key(&r.number))) {
        let list = rects.entry(sheet_key(&r.number)).or_default();
        if !list.iter().any(|q| q.map(f64::to_bits) == r.rect.map(f64::to_bits)) && r.rect.iter().all(|v| v.is_finite()) {
            list.push(r.rect);
        }
    }
    // A tag in a view that isn't a plan is that view's (a riser diagram tags the plan's fixtures
    // again); a point in a plan view's region stays the plan's.
    let mut sheet_views: BTreeMap<[u64; 4], TitledViews> = BTreeMap::new();
    // A diagram titled with no scale line under its title (a riser or isometric diagram drawn to
    // no scale, beside the plan on its sheet: Q6755) is no plan either.
    let tagged_sheets: BTreeSet<String> = found.iter().map(|f| sheet_key(&f.3)).collect();
    let mut diagrams: BTreeMap<String, Vec<[f64; 4]>> = BTreeMap::new();
    // Each sheet once: a sheet read in its plan's view keeps its whole rectangle (`view` is the
    // plan's), and a sheet of several views is listed once per view.
    let mut looked: BTreeSet<String> = BTreeSet::new();
    for r in job_sheet_refs(job)
        .iter()
        .filter(|r| tagged_sheets.contains(&sheet_key(&r.number)) && looked.insert(sheet_key(&r.number)))
        .take(MAX_LEGEND_SHEETS)
    {
        // The whole sheet (a sheet read in its plan's view is cut to it otherwise).
        let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        // The pipe read's diagrams (Q6896): the same regions cut its runs, so the two agree.
        let found_here = super::printmep::diagram_regions(&sub);
        if !found_here.is_empty() {
            diagrams.entry(sheet_key(&r.number)).or_default().extend(found_here);
        }
    }
    found.retain(|(tag, at, h, sheet, handle)| {
        let Some(rect) = rects.get(&sheet_key(sheet)).and_then(|rs| rs.iter().find(|r| inside(r, at))) else { return true };
        let (plans, others) = sheet_views.entry(rect.map(f64::to_bits)).or_insert_with(|| own_views_titled(views, d, rect));
        // An isometric's tag stands beside the symbol it labels, past the diagram's linework (a
        // trench drain's grate is a fill, Q6896): within reach of the diagram it is the diagram's.
        let reach = DIAGRAM_TAG_REACH * h.max(0.0);
        let near = |g: &[f64; 4]| inside(&[g[0] - reach, g[1] - reach, g[2] + reach, g[3] + reach], at);
        let in_diagram = diagrams.get(&sheet_key(sheet)).is_some_and(|gs| gs.iter().any(near));
        if plans.iter().any(|(r, _)| inside(r, at)) || !(in_diagram || others.iter().any(|r| inside(r, at))) {
            return true;
        }
        left.push((
            handle.hex(),
            format!("the {tag} tag is in a view of {sheet} that is no plan (a riser or isometric diagram, a schedule, a detail): it tags a fixture the plan shows, not another"),
        ));
        false
    });
    // A bare number its sheet's keynote list numbers, printed as its keynote marker, is a note:
    // unless its row's fixture is one the architectural plans draw (the fit then says whether a
    // fixture is drawn beside it).
    let rules = super::fixturefit::rules();
    let drawn_family =
        |tag: &str| schedule.rows.iter().find(|r| r.tag.trim() == tag).is_some_and(|r| super::fixturefit::family_of(rules, &r.fixture).is_some());
    let numbered_sheets: BTreeSet<String> = found
        .iter()
        .filter(|f| cadaddy_mepfix::fixture_schedule::is_numbered_tag(&f.0) && !drawn_family(&f.0))
        .map(|f| sheet_key(&f.3))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .take(MAX_LEGEND_SHEETS)
        .collect();
    if !numbered_sheets.is_empty() {
        let mut markers: Vec<(String, [f64; 2], String)> = Vec::new();
        for r in job_sheet_refs(job).iter().filter(|r| r.view.is_none() && numbered_sheets.contains(&sheet_key(&r.number))) {
            let sub = super::printmep::sheet_drawing(d, r);
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            let lists = super::keynotes::lists(&texts);
            if lists.is_empty() {
                continue;
            }
            let segs = super::keynotes::sheet_segments(&sub, r.rect);
            for list in &lists {
                markers.extend(super::keynotes::tags(&texts, &segs, &[], &[], &[], list).into_iter().map(|(n, c)| (n, c, sheet_key(&r.number))));
            }
        }
        found.retain(|(tag, at, h, sheet, handle)| {
            if !cadaddy_mepfix::fixture_schedule::is_numbered_tag(tag) || drawn_family(tag) {
                return true;
            }
            // The marker's middle (a text anchors at its baseline's start).
            let c = [at[0] + 0.3 * h * tag.len() as f64, at[1] + 0.5 * h];
            let note = markers.iter().any(|(n, m, s)| n == tag && *s == sheet_key(sheet) && (m[0] - c[0]).hypot(m[1] - c[1]) <= 0.5 * h);
            if note {
                left.push((handle.hex(), format!("the {tag} on {sheet} is the sheet's keynote {tag}'s marker, not a fixture's tag")));
            }
            !note
        });
    }
    // A bare number drawn in the shape its sheet draws its notes' markers in is a note's, not a
    // fixture's mark (Q6755: fixture marks in boxes, plan notes in hexagons, both numbered from
    // 1). The notes' shape is the one holding numbers past the schedule's last mark (no fixture
    // has them): at least [`NOTE_SHAPE_VOTES`] of them, of a note's one or two digits and about
    // as tall as the sheet's fixture marks; a sheet where both shapes hold such numbers is left
    // as it is.
    let last_mark = schedule
        .rows
        .iter()
        .filter(|r| cadaddy_mepfix::fixture_schedule::is_numbered_tag(&r.tag))
        .filter_map(|r| r.tag.trim().parse::<u32>().ok())
        .max();
    fixture_tags_after_last_mark(last_mark, &mut found, job, d, &mut left);
    // A table's column of marks printed on the plan sheet (a rough-in table's MARK column) is no
    // fixture (Q6893).
    let column = table_key_columns(&found);
    if !column.is_empty() {
        let mut k = 0usize;
        found.retain(|(mark, _, _, sheet, handle)| {
            let keep = !column.contains(&k);
            k += 1;
            if !keep {
                left.push((
                    handle.hex(),
                    format!("the {mark} on {sheet} is one of a column of different marks lettered one under another: a table's key column (a schedule's, a rough-in table's), not a fixture's tag"),
                ));
            }
            keep
        });
    }
    // A bare mark outside the legend's fixture tag is another symbol's number (Q6893).
    if let Some(tag) = tag {
        found = in_legend_tags(d, job, tag, found, &mut left);
    }
    // One tag with a leader to each of several fixtures (two washer boxes drawn, one tag between
    // them) names every one (Q6761).
    let found = fixtures_on_leaders(d, &spans, found);
    let mut heights: Vec<f64> = found.iter().map(|f| f.2).collect();
    heights.sort_by(f64::total_cmp);
    let usual = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
    let fixtures = found
        .into_iter()
        .filter(|(_, _, h, _, _)| *h <= 2.0 * usual)
        .map(|(tag, at, _, sheet, handle)| super::readers::ReadDevice {
            level: job.level_at(at).map_or_else(String::new, |r| r.level.clone()),
            tag,
            at,
            sheet,
            handle: handle.hex(),
            kind: "plumbing fixture".into(),
            ..Default::default()
        })
        .collect();
    (fixtures, left)
}

/// The fixture tags a plumbing plan letters after its last mark's column, kept where they lie by a drawn fixture (a step of [`plumbing_fixtures_in`]).
fn fixture_tags_after_last_mark(
    last_mark: Option<u32>,
    found: &mut Vec<(String, [f64; 2], f64, String, cadaddy_doc::Handle)>,
    job: &GuidedJob,
    d: &cadaddy_doc::Drawing,
    left: &mut Vec<(String, String)>,
) {
    if let Some(last) = last_mark {
        let marks_on: BTreeMap<String, Vec<f64>> =
            found.iter().filter(|f| cadaddy_mepfix::fixture_schedule::is_numbered_tag(&f.0)).fold(BTreeMap::new(), |mut m, f| {
                m.entry(sheet_key(&f.3)).or_insert_with(Vec::new).push(f.2);
                m
            });
        let middle_of = |at: &[f64; 2], h: f64, v: &str| cadaddy_geom::Vec2::new(at[0] + 0.3 * h * v.trim().len() as f64, at[1] + 0.5 * h);
        let mut shapes: BTreeMap<String, (super::keynotes::Enclosure, Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>)> = BTreeMap::new();
        let mut callouts: BTreeMap<String, Vec<[f64; 2]>> = BTreeMap::new();
        let mut looked: BTreeSet<String> = BTreeSet::new();
        for r in job_sheet_refs(job)
            .iter()
            .filter(|r| marks_on.contains_key(&sheet_key(&r.number)) && looked.insert(sheet_key(&r.number)))
            .take(MAX_LEGEND_SHEETS)
        {
            let Some(hs) = marks_on.get(&sheet_key(&r.number)) else { continue };
            let mut hs = hs.clone();
            hs.sort_by(f64::total_cmp);
            let usual = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
            if !(usual.is_finite() && usual > 0.0) {
                continue;
            }
            let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            let segs = super::keynotes::sheet_segments(&sub, r.rect);
            // A view's or detail's callout: its number with a sheet's number right under it (`3`
            // over `P2` in the bubble beside a detail's title).
            let called: Vec<[f64; 2]> = texts
                .iter()
                .filter(|t| t.rotation.abs() < 0.05 && cadaddy_mepfix::fixture_schedule::is_numbered_tag(&t.value))
                .filter(|t| {
                    texts.iter().any(|o| {
                        o.at.y < t.at.y
                            && t.at.y - o.at.y < 3.0 * t.height
                            && (o.at.x - t.at.x).abs() < 2.0 * t.height
                            && cadaddy_mepfix::sheet_facts::is_sheet_number(&o.value)
                    })
                })
                .map(|t| [t.at.x, t.at.y])
                .take(MAX_TAGS_PER_SHEET)
                .collect();
            if !called.is_empty() {
                callouts.insert(sheet_key(&r.number), called);
            }
            let mut votes: BTreeMap<super::keynotes::Enclosure, usize> = BTreeMap::new();
            for t in texts.iter().filter(|t| t.rotation.abs() < 0.05 && (0.75 * usual..=1.33 * usual).contains(&t.height)) {
                let v = t.value.trim();
                if !(1..=2).contains(&v.len()) || !v.chars().all(|c| c.is_ascii_digit()) || v.parse::<u32>().is_ok_and(|n| n <= last) {
                    continue;
                }
                if let Some(shape) = super::keynotes::enclosure(middle_of(&[t.at.x, t.at.y], t.height, v), t.height, &segs) {
                    *votes.entry(shape).or_default() += 1;
                }
            }
            let won: Vec<super::keynotes::Enclosure> = votes.iter().filter(|(_, n)| **n >= NOTE_SHAPE_VOTES).map(|(s, _)| *s).collect();
            if let [one] = won.as_slice() {
                shapes.insert(sheet_key(&r.number), (*one, segs));
            }
        }
        if !callouts.is_empty() {
            found.retain(|(tag, at, h, sheet, handle)| {
                let called = cadaddy_mepfix::fixture_schedule::is_numbered_tag(tag)
                    && callouts
                        .get(&sheet_key(sheet))
                        .is_some_and(|cs| cs.iter().any(|c| (c[0] - at[0]).abs() <= 0.5 * h && (c[1] - at[1]).abs() <= 0.5 * h));
                if called {
                    left.push((handle.hex(), format!("the {tag} on {sheet} has a sheet's number under it: a view's callout, not a fixture's mark")));
                }
                !called
            });
        }
        if !shapes.is_empty() {
            found.retain(|(tag, at, h, sheet, handle)| {
                let Some((shape, segs)) = shapes.get(&sheet_key(sheet)) else { return true };
                if !cadaddy_mepfix::fixture_schedule::is_numbered_tag(tag) || super::keynotes::enclosure(middle_of(at, *h, tag), *h, segs) != Some(*shape) {
                    return true;
                }
                left.push((
                    handle.hex(),
                    format!(
                        "the {tag} on {sheet} is drawn in a {}, the shape {sheet} draws its notes' markers in (numbers past the schedule's last mark {last} are drawn so): a note's marker, not a fixture's mark",
                        shape.name()
                    ),
                ));
                false
            });
        }
    }
}

/// What a fixture row read off no schedule is built on (Q6878): said on every fixture it makes.
pub(super) const TAG_PREFIX_BASIS: &str = "tag prefix, no schedule row read";
/// Distinct plan tags given a row by their letters, at most (a guard on hostile files).
pub(super) const MAX_PREFIX_TAGS: usize = 2_000;
/// Lettering with a bracket looked at for a note naming a tag's letters, at most.
pub(super) const MAX_PREFIX_NOTES: usize = 4_000;
/// Lettering of the plumbing sheets kept for the words beside a tag, at most.
pub(super) const MAX_PREFIX_LETTERING: usize = 400_000;
/// Places of one tag whose neighbouring words are looked at, at most.
const MAX_CONTEXT_PLACES: usize = 8;
/// Words lettered within this many of a tag's heights are beside it.
const CONTEXT_REACH_H: f64 = 15.0;
/// Words of a note looked at before its bracketed tag, at most.
const MAX_NOTE_WORDS: usize = 12;

/// The rows the plumbing plans' fixture tags stand for where no schedule row is read for them
/// ([`rows_by_tag_prefix`]): one per tag, each tag's basis and the sheets lettering it.
#[derive(Clone, Debug, Default)]
pub(super) struct TagPrefixRows {
    pub rows: Vec<cadaddy_mepfix::fixture_schedule::ScheduledFixture>,
    /// By tag: why its row says what it is (its letters by the rules data, or its plan's note).
    pub basis: BTreeMap<String, String>,
    /// By tag: the sheets lettering it.
    pub sheets: BTreeMap<String, BTreeSet<String>>,
    /// The tag letters a plan's note named (letters → fixture), overriding the rules data.
    pub noted: BTreeMap<String, String>,
}

impl TagPrefixRows {
    /// The rows as the job keeps them ([`GuidedJob::plan_tag_fixtures`]).
    pub(super) fn to_job(&self) -> Vec<PlanTagFixture> {
        self.rows
            .iter()
            .map(|r| PlanTagFixture {
                tag: r.tag.clone(),
                fixture: r.fixture.clone(),
                basis: self.basis.get(&r.tag).cloned().unwrap_or_default(),
                sheets: self.sheets.get(&r.tag).map(|s| s.iter().cloned().collect()).unwrap_or_default(),
            })
            .collect()
    }

    /// The rows the devices stage kept on the job ([`Self::to_job`]).
    pub(super) fn from_job(rows: &[PlanTagFixture]) -> Self {
        let mut out = Self::default();
        for r in rows.iter().take(MAX_PREFIX_TAGS) {
            out.rows.push(cadaddy_mepfix::fixture_schedule::ScheduledFixture {
                tag: r.tag.clone(),
                fixture: r.fixture.clone(),
                ..Default::default()
            });
            out.basis.insert(r.tag.clone(), r.basis.clone());
            out.sheets.insert(r.tag.clone(), r.sheets.iter().cloned().collect());
        }
        out
    }
}

/// The plumbing fixtures the plans' tags build where no schedule row lists them (Q6878), read by
/// the devices stage so that it counts them like every other device it reads (Q6916): one source
/// for the stage's count and the model. The rows ([`rows_by_tag_prefix`], `known` the marks
/// the set's read schedules, legends and devices already name), their fixtures where the
/// plumbing plans letter them ([`plumbing_fixtures_in`]), each made inferred with its basis, one
/// unit per equipment mark per level ([`one_unit_per_mark`]); and the tags left out (handle, kept
/// handle or none, why).
pub(super) fn plan_tag_fixtures(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    known: &BTreeSet<String>,
) -> (TagPrefixRows, Vec<super::readers::ReadDevice>, Vec<[String; 3]>) {
    let rows = rows_by_tag_prefix(d, job, known);
    if rows.rows.is_empty() {
        return (rows, Vec::new(), Vec::new());
    }
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: rows.rows.clone(), ..Default::default() };
    let (mut fixtures, not_fixtures) = plumbing_fixtures_in(d, job, &schedule, &SheetViews::default(), None);
    for f in &mut fixtures {
        if let Some(why) = rows.basis.get(&f.tag) {
            f.made = "inferred".into();
            f.derived = why.clone();
        }
    }
    let mut left: Vec<[String; 3]> = one_unit_per_mark(&mut fixtures, &rows).into_iter().map(|(gone, kept, why)| [gone, kept, why]).collect();
    left.extend(not_fixtures.into_iter().map(|(handle, why)| [handle, String::new(), why]));
    (rows, fixtures, left)
}

/// A plan tag's letters when it is shaped like a plumbing fixture's mark: one to four capitals,
/// a dash or none, one to three digits and at most one letter after them (`WC-1`, `HB2`,
/// `EWH-3`, `LV-2A`). Not a word, a size or a sheet's long number.
pub(super) fn fixture_tag_letters(tag: &str) -> Option<&str> {
    let t = tag.trim();
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    if !(1..=4).contains(&letters) {
        return None;
    }
    let head = t.get(..letters)?;
    let rest = t.get(letters..)?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let tail = rest.get(digits..)?;
    ((1..=3).contains(&digits) && (tail.is_empty() || (tail.len() == 1 && tail.chars().all(|c| c.is_ascii_uppercase())))).then_some(head)
}

/// A fixture's name in lower case after its article (`an electric water heater`, `a lavatory`).
fn with_article(name: &str) -> String {
    let n = name.trim().to_ascii_lowercase();
    let an = n.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {n}", if an { "an" } else { "a" })
}

/// A note's words: capitals, letters and digits only.
fn note_words(s: &str) -> Vec<String> {
    s.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The fixtures a plan's notes or legend name for tag letters: a bracketed tag of those letters
/// (`(HB-1)`, `(EWH-X)`, `(FD-#)`) right after words ending with one of `names` (the longest
/// that fits: `... TANKLESS ELECTRIC WATER HEATER (EWH-X)` names `ELECTRIC WATER HEATER`). By
/// letters: the name and the note's words that say so.
pub(super) fn noted_fixtures(notes: &[String], names: &[&str]) -> BTreeMap<String, (String, String)> {
    let named: Vec<(&str, Vec<String>)> = names.iter().map(|n| (*n, note_words(n))).filter(|(_, w)| !w.is_empty()).collect();
    let mut out: BTreeMap<String, (String, String)> = BTreeMap::new();
    for note in notes.iter().take(MAX_PREFIX_NOTES) {
        let mut rest = note.as_str();
        let mut before_all = String::new();
        while let Some((before, after)) = rest.split_once('(') {
            before_all.push_str(before);
            let Some((inside, next)) = after.split_once(')') else { break };
            rest = next;
            let inside = inside.trim().to_ascii_uppercase();
            // `EWH-X`, `FD-#`, `HB-N`: the letters with a placeholder for the number.
            let generic = inside
                .rsplit_once('-')
                .filter(|(_, n)| cadaddy_mepfix::wordrules::words("plumbing.tag_number_placeholders").contains(n))
                .map(|(l, _)| l.to_string());
            let letters = match generic {
                Some(l) if (1..=4).contains(&l.len()) && l.chars().all(|c| c.is_ascii_uppercase()) => l,
                _ => match fixture_tag_letters(&inside) {
                    Some(l) => l.to_string(),
                    None => continue,
                },
            };
            let words = note_words(&before_all);
            let words = words.get(words.len().saturating_sub(MAX_NOTE_WORDS)..).unwrap_or(&[]);
            let best = named.iter().filter(|(_, w)| words.ends_with(w)).max_by_key(|(_, w)| w.len());
            if let Some((name, w)) = best
                && !out.contains_key(&letters)
            {
                let said = format!("{} ({inside})", w.join(" "));
                out.insert(letters, ((*name).to_string(), said));
            }
            before_all.clear();
        }
    }
    out
}

/// The rows the plumbing plans' fixture tags stand for where no schedule row is read for them
/// (Q6878): a tag shaped like a fixture's mark ([`fixture_tag_letters`]) whose letters are a
/// plumbing abbreviation of the trade (`plumbing.fixture_by_tag_prefix`, rules data: `WC` a water
/// closet, `FD` a floor drain), lettered on a plumbing sheet and not one of `known` (a read
/// schedule's rows, the equipment and other schedules' marks), gets a row of that fixture. A note
/// or legend of the plumbing sheets naming the letters (`HOSE BIBB (HB-1)`) overrides the rules
/// data. Not a sheet's number. Each row's basis says it was read off no schedule.
pub(super) fn rows_by_tag_prefix(d: &cadaddy_doc::Drawing, job: &GuidedJob, known: &BTreeSet<String>) -> TagPrefixRows {
    let table = cadaddy_mepfix::wordrules::pairs("plumbing.fixture_by_tag_prefix");
    let mut out = TagPrefixRows::default();
    if table.is_empty() {
        return out;
    }
    let plumbing = plumbing_sheets(job);
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| plumbing.contains(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    if spans.is_empty() {
        return out;
    }
    let sheet_numbers: BTreeSet<String> = job
        .sheet_regions
        .iter()
        .map(|r| sheet_key(&r.number))
        .chain(
            job.sheets
                .as_ref()
                .and_then(|v| v.get("sheets"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.get("number").and_then(Value::as_str).map(sheet_key)),
        )
        .collect();
    let mut notes: Vec<String> = Vec::new();
    // Each tag: its sheets and where it is lettered (sheet, point, height), a few places.
    let mut tags: BTreeMap<String, (BTreeSet<String>, Vec<(String, cadaddy_geom::Vec2, f64)>)> = BTreeMap::new();
    // Each plumbing sheet's lettering (value, point), for the words beside a tag.
    let mut lettering: BTreeMap<&str, Vec<(String, cadaddy_geom::Vec2)>> = BTreeMap::new();
    let mut lettered_count = 0usize;
    for e in d.model.iter() {
        let Some((sheet, _, _)) = spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)) else { continue };
        let lettered: Vec<(&str, cadaddy_geom::Vec2, f64)> = match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => vec![(t.value.as_str(), t.insert.xy(), t.height)],
            cadaddy_doc::EntityKind::MText(t) => vec![(t.contents.as_str(), t.insert.xy(), t.height)],
            cadaddy_doc::EntityKind::Insert(ins) => {
                ins.attribs.iter().take(8).map(|a| (a.text.value.as_str(), a.text.insert.xy(), a.text.height)).collect()
            }
            _ => continue,
        };
        for (v, at, h) in lettered {
            if v.contains('(') && notes.len() < MAX_PREFIX_NOTES {
                notes.push(v.to_ascii_uppercase());
            }
            if lettered_count < MAX_PREFIX_LETTERING && at.is_finite() {
                lettered_count += 1;
                lettering.entry(sheet).or_default().push((v.to_ascii_uppercase(), at));
            }
            let value = cadaddy_walk3d::marks::bare_mark(v);
            let Some(letters) = fixture_tag_letters(value) else { continue };
            let key = sheet_key(value);
            if !table.iter().any(|(p, _)| *p == letters)
                || known.contains(&value.to_ascii_uppercase())
                || sheet_numbers.contains(&key)
                || sheet_key(sheet) == key
            {
                continue;
            }
            if tags.len() >= MAX_PREFIX_TAGS && !tags.contains_key(value) {
                continue;
            }
            let entry = tags.entry(value.to_string()).or_default();
            entry.0.insert((*sheet).to_string());
            if entry.1.len() < MAX_CONTEXT_PLACES && at.is_finite() && h.is_finite() && h > 0.0 {
                entry.1.push(((*sheet).to_string(), at, h));
            }
        }
    }
    if tags.is_empty() {
        return out;
    }
    let mut names: Vec<&str> = table.iter().map(|(_, n)| *n).collect();
    names.sort_unstable();
    names.dedup();
    let noted = noted_fixtures(&notes, &names);
    let by_context = cadaddy_mepfix::wordrules::rules("plumbing.tag_prefix_by_context");
    for (tag, (sheets, places)) in tags {
        let Some(letters) = fixture_tag_letters(&tag) else { continue };
        // Letters the trade uses for two things (`WH`: a wall hydrant, a water heater): the words
        // lettered beside the tag (within [`CONTEXT_REACH_H`] of its height) say which.
        let ruled = if by_context.iter().any(|r| r.also == letters) {
            let mut words: BTreeSet<String> = BTreeSet::new();
            for (sheet, at, h) in &places {
                for (v, p) in lettering.get(sheet.as_str()).into_iter().flatten() {
                    let dd = (*p - *at).len();
                    if dd > 1e-9 && dd <= CONTEXT_REACH_H * h {
                        words.extend(note_words(v));
                    }
                }
            }
            by_context.iter().find(|r| r.also == letters && r.matches(|w| words.contains(w))).map(|r| {
                let seen: Vec<&str> = r.any.iter().copied().filter(|w| words.contains(*w)).take(4).collect();
                (r.value, seen.join(", "))
            })
        } else {
            None
        };
        let (fixture, why) = match (noted.get(letters), ruled) {
            (Some((name, said)), _) => {
                (name.clone(), format!("{TAG_PREFIX_BASIS}: {letters} is {} by the plan's note \"{said}\"", with_article(name)))
            }
            (None, Some((name, seen))) => (
                name.to_string(),
                format!(
                    "{TAG_PREFIX_BASIS}: {letters} is {} here by what is lettered beside it ({seen}; rules data plumbing.tag_prefix_by_context)",
                    with_article(name)
                ),
            ),
            (None, None) => match table.iter().find(|(p, _)| *p == letters) {
                Some((_, name)) => {
                    // The other reading the trade gives the same letters, noted beside the one taken.
                    let other: Vec<String> = by_context.iter().filter(|r| r.also == letters).map(|r| with_article(r.value)).take(2).collect();
                    let alternative = if other.is_empty() {
                        String::new()
                    } else {
                        format!("; the same letters may name {} (nothing lettered beside it says so)", other.join(" or "))
                    };
                    (
                        (*name).to_string(),
                        format!(
                            "{TAG_PREFIX_BASIS}: {letters} is the trade's abbreviation for {} (rules data plumbing.fixture_by_tag_prefix){alternative}",
                            with_article(name)
                        ),
                    )
                }
                None => continue,
            },
        };
        out.rows.push(cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: tag.clone(), fixture, ..Default::default() });
        out.basis.insert(tag.clone(), why);
        out.sheets.insert(tag, sheets);
    }
    out.noted = noted.into_iter().map(|(l, (n, _))| (l, n)).collect();
    out
}

/// The fixtures read from tags [`rows_by_tag_prefix`] named a piece of equipment (a water heater:
/// `plumbing.equipment_fixture_words`), one per tag and level: a numbered equipment mark names one
/// unit, lettered again on each plan that shows it (the water, gas and waste plans), never one unit
/// per plan (Q6878). The first plan's are kept (that plan lettering the mark twice is two units); each
/// one left out (its handle, the kept one's, why).
pub(super) fn one_unit_per_mark(fixtures: &mut Vec<super::readers::ReadDevice>, rows: &TagPrefixRows) -> Vec<(String, String, String)> {
    let words = cadaddy_mepfix::wordrules::words("plumbing.equipment_fixture_words");
    let units: BTreeSet<&str> = rows
        .rows
        .iter()
        .filter(|r| {
            let f = r.fixture.to_ascii_uppercase();
            words.iter().any(|w| f.contains(w))
        })
        .map(|r| r.tag.as_str())
        .collect();
    if units.is_empty() {
        return Vec::new();
    }
    let mut first: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let mut gone: Vec<(String, String, String)> = Vec::new();
    fixtures.retain(|f| {
        if !units.contains(f.tag.as_str()) {
            return true;
        }
        match first.get(&(f.tag.clone(), f.level.clone())) {
            None => {
                first.insert((f.tag.clone(), f.level.clone()), (f.handle.clone(), f.sheet.clone()));
                true
            }
            // The same plan lettering it again (two units of one mark, a tag with two leaders): kept.
            Some((_, sheet)) if sheet_key(sheet) == sheet_key(&f.sheet) => true,
            Some((kept, sheet)) => {
                gone.push((
                    f.handle.clone(),
                    kept.clone(),
                    format!("one unit with the {} tag on {sheet}: a numbered equipment mark lettered again on {}", f.tag, f.sheet),
                ));
                false
            }
        }
    });
    gone
}

/// Tags one RFI lists by name, at most.
const MAX_RFI_TAGS: usize = 60;

/// The one RFI asking for the schedule rows of the plan tags [`rows_by_tag_prefix`] named by
/// their letters (an earlier build's is brought up to date): its id, `None` with no such tags or
/// no room in the list.
pub(super) fn prefix_rows_rfi(sp: &mut cadaddy_walk3d::BuildingSpec, rows: &TagPrefixRows) -> Option<String> {
    if rows.rows.is_empty() {
        return None;
    }
    let id = "RFI-PFX-TAGS".to_string();
    let listed: Vec<String> = rows.rows.iter().take(MAX_RFI_TAGS).map(|r| format!("{} ({})", r.tag, r.fixture.to_ascii_lowercase())).collect();
    let more = rows.rows.len().saturating_sub(MAX_RFI_TAGS);
    let sheets: BTreeSet<String> = rows.sheets.values().flatten().cloned().collect();
    let kind = cadaddy_walk3d::RfiKind::Requirement;
    let rfi = cadaddy_walk3d::Rfi {
        id: id.clone(),
        kind: Some(kind),
        severity: kind.severity(),
        sheets: sheets.iter().take(20).cloned().collect(),
        about: "plumbing fixture tags with no schedule row".to_string(),
        issue: format!(
            "The plumbing plans tag {} fixture mark(s) that no plumbing fixture schedule row was read for: {}{}.",
            rows.rows.len(),
            listed.join(", "),
            if more > 0 { format!(" and {more} more") } else { String::new() }
        ),
        assumed: format!(
            "Each tag is built as the fixture its letters name by the trade's usual abbreviations (or the plan's own note), marked inferred ({TAG_PREFIX_BASIS}); its maker, model and connection sizes come from the code's defaults until a schedule gives them."
        ),
        proposed: Some("Send the plumbing fixture schedule (or confirm each tag's fixture)".to_string()),
        topic: "plumbing fixtures: tags with no schedule row".to_string(),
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
        None => return None,
    }
    Some(id)
}

/// Different marks in one column a table's key column has, at least: a plan tags a row of
/// fixtures with one mark again and again, a table lists each mark once.
pub(super) const TABLE_COLUMN_MARKS: usize = 4;

/// The fixture tags of `found` (their indexes) that are a table's key column, not tags on the
/// plan (Q6893: a rough-in table's MARK | CW | HW | WASTE | VENT printed on each plumbing plan):
/// [`TABLE_COLUMN_MARKS`] different marks or more lettered one under another on one sheet, as
/// tall as one another, their middles in line within half a letter, each within a few lines of
/// the next (a row the plans tag no fixture with leaves a gap), never one mark twice.
pub(super) fn table_key_columns(found: &[FixtureTag]) -> BTreeSet<usize> {
    let mut out: BTreeSet<usize> = BTreeSet::new();
    let middle = |f: &FixtureTag| super::fixturetags::middle(cadaddy_geom::Vec2::new(f.1[0], f.1[1]), f.2, &f.0);
    // By sheet, top to bottom.
    let mut by_sheet: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, f) in found.iter().enumerate().filter(|(_, f)| f.2.is_finite() && f.2 > 0.0 && f.1.iter().all(|v| v.is_finite())) {
        by_sheet.entry(sheet_key(&f.3)).or_default().push(i);
    }
    for list in by_sheet.values() {
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for &start in list {
            if used.contains(&start) {
                continue;
            }
            let Some(first) = found.get(start) else { continue };
            let h = first.2;
            let x = middle(first).x;
            // The column down from this tag: the nearest tag below in line each time.
            let mut chain: Vec<usize> = vec![start];
            let mut at = first.1[1];
            loop {
                let next = list
                    .iter()
                    .filter_map(|&j| Some((j, found.get(j)?)))
                    .filter(|(j, f)| {
                        !chain.contains(j)
                            && (f.2 - h).abs() <= 0.15 * h
                            && (middle(f).x - x).abs() <= 0.5 * h
                            && f.1[1] < at - 0.5 * h
                            && at - f.1[1] <= 7.0 * h
                    })
                    .max_by(|a, b| a.1.1[1].total_cmp(&b.1.1[1]));
                let Some((j, f)) = next else { break };
                chain.push(j);
                at = f.1[1];
                if chain.len() > MAX_TAGS_PER_SHEET {
                    break;
                }
            }
            used.extend(chain.iter().copied());
            let marks: BTreeSet<&str> = chain.iter().filter_map(|j| found.get(*j)).map(|f| f.0.as_str()).collect();
            if chain.len() >= TABLE_COLUMN_MARKS && marks.len() == chain.len() {
                out.extend(chain);
            }
        }
    }
    out
}

/// The fixture tags of `found` with the bare marks (a number, a letter) not drawn in the legend's
/// fixture tag (`tag`: its kind of outline, about its size) left out into `left`, each with why:
/// a number in a hexagon is a plan note's, in a circle a detail's, lettered with no outline a
/// table's or a dimension's (Q6893).
pub(super) fn in_legend_tags(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    tag: &super::fixturetags::LegendTag,
    found: Vec<FixtureTag>,
    left: &mut Vec<(String, String)>,
) -> Vec<FixtureTag> {
    use super::fixturetags as ft;
    // Each sheet's pieces once, for so many sheets at most (not so many tags).
    let sheets: BTreeSet<String> = found
        .iter()
        .filter(|f| ft::is_bare_mark(&f.0))
        .map(|f| sheet_key(&f.3))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .take(MAX_LEGEND_SHEETS)
        .collect();
    if sheets.is_empty() {
        return found;
    }
    let mut pieces: BTreeMap<String, ft::Pieces> = BTreeMap::new();
    for r in job_sheet_refs(job).iter().filter(|r| sheets.contains(&sheet_key(&r.number))) {
        if pieces.contains_key(&sheet_key(&r.number)) {
            continue;
        }
        let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        pieces.insert(sheet_key(&r.number), ft::Pieces::of(&sub, r.rect));
    }
    found
        .into_iter()
        .filter(|(mark, at, h, sheet, handle)| {
            if !ft::is_bare_mark(mark) {
                return true;
            }
            let Some(p) = pieces.get(&sheet_key(sheet)) else { return true };
            let o = ft::outline(ft::middle(cadaddy_geom::Vec2::new(at[0], at[1]), *h, mark), *h, p);
            if tag.takes(o.as_ref(), mark.trim().chars().count()) {
                return true;
            }
            let drawn = match &o {
                Some(o) => format!("in a {} {:.1} x {:.1} letters high", o.kind.name(), o.w, o.h),
                None => "lettered with no outline round it".to_string(),
            };
            left.push((
                handle.hex(),
                format!(
                    "the {mark} on {sheet} is {drawn}, not in the legend's plumbing fixture tag ({}): another symbol's number, not a fixture's mark",
                    tag.said()
                ),
            ));
            false
        })
        .collect()
}

/// A plumbing fixture tag as [`plumbing_fixtures_in`] finds it: its mark, where it is lettered,
/// its height, its sheet and the object it was read from.
pub(super) type FixtureTag = (String, [f64; 2], f64, String, cadaddy_doc::Handle);

/// Plumbing sheets whose objects are opened for fixture tags' leaders, at most.
pub(super) const MAX_LEADER_SHEETS: usize = 400;

/// The fixture tags with every tag drawn with leaders to two fixtures or more made one fixture
/// of its mark at each leader's end (Q6761: a `P-8` tag between two washer boxes, a leader to
/// each, is two washers). It is the drafting convention, not one set's: a tag names what its
/// leaders point at, each leader one fixture. A tag with one leader, or none, stays where it is
/// lettered: the fit carries it onto the drawn fixture beside it. Leaders are followed as
/// [`super::labelspot::Leaders`] follows a device tag's (slanted, not a wall's face, not ending on
/// other lettering), a symbol block the import made round the tag opened for its leader pieces.
pub(super) fn fixtures_on_leaders(d: &cadaddy_doc::Drawing, spans: &[(&str, u64, u64)], found: Vec<FixtureTag>) -> Vec<FixtureTag> {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let sheets: BTreeSet<&str> = found.iter().map(|f| f.3.as_str()).take(MAX_LEADER_SHEETS).collect();
    if sheets.is_empty() {
        return found;
    }
    let drawn = super::labelspot::drawn_copies(d);
    // Each sheet's leader pieces and lettering, in one pass over the model.
    let mut pieces: BTreeMap<&str, Vec<cadaddy_doc::EntityKind>> = BTreeMap::new();
    let mut lettering: BTreeMap<&str, Vec<TextItem>> = BTreeMap::new();
    for e in d.model.iter() {
        let Some((sheet, _, _)) = spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)) else { continue };
        if !sheets.contains(sheet) {
            continue;
        }
        let item = match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => Some((t.value.clone(), t.insert, t.height, t.rotation)),
            cadaddy_doc::EntityKind::MText(t) => Some((t.contents.clone(), t.insert, t.height, t.rotation)),
            _ => None,
        };
        match item {
            Some((value, at, height, rotation)) => {
                if !value.trim().is_empty() && at.is_finite() && height.is_finite() && height > 0.0 {
                    let rotation = if rotation.is_finite() { rotation } else { 0.0 };
                    lettering.entry(sheet).or_default().push(TextItem { value, at: at.xy(), height, rotation });
                }
            }
            None => super::labelspot::leader_pieces(d, e, &drawn, pieces.entry(sheet).or_default()),
        }
    }
    let mut out: Vec<FixtureTag> = Vec::with_capacity(found.len());
    let mut leaders: BTreeMap<&str, super::labelspot::Leaders> = BTreeMap::new();
    for f in &found {
        let (tag, at, h, sheet, _) = f;
        let label = TextItem { value: tag.clone(), at: cadaddy_geom::Vec2::new(at[0], at[1]), height: *h, rotation: 0.0 };
        let ls = leaders.entry(sheet.as_str()).or_insert_with(|| {
            let page: Vec<&TextItem> = lettering.get(sheet.as_str()).into_iter().flatten().collect();
            super::labelspot::Leaders::of(pieces.get(sheet.as_str()).into_iter().flatten(), 4.0 * h.max(1e-6)).with_lettering(&page)
        });
        let ends = ls.leader_ends(&label, &[]);
        if ends.len() < 2 || out.len().saturating_add(ends.len()) > MAX_FIXTURES {
            out.push(f.clone());
            continue;
        }
        out.extend(ends.into_iter().map(|p| (tag.clone(), [p.x, p.y], *h, sheet.clone(), f.4)));
    }
    out
}

/// The plumbing fixtures of `devices` tagged with a bare number (a numbered schedule's) that the
/// fit left at their tags (`fits`: no fixture of their row's family drawn within reach) on a
/// level where the fit did put others onto drawn fixtures, so the plans there draw them: a bare
/// number with no fixture beside it is a note's number (a keynote's, a detail's), never a
/// fixture's tag (Q6705). Their indexes in `devices`, each with why.
pub(super) fn numbered_marks_off_fixtures(
    devices: &[super::readers::ReadDevice],
    fits: &[super::fixturefit::Fit],
    reach_ft: f64,
) -> Vec<(usize, String)> {
    let drawn_levels: BTreeSet<&str> = fits.iter().filter(|f| f.provenance == "drawn").map(|f| f.level.as_str()).collect();
    let near = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).abs() <= 1e-6 && (a[1] - b[1]).abs() <= 1e-6;
    devices
        .iter()
        .enumerate()
        .filter(|(_, dv)| dv.kind == "plumbing fixture" && cadaddy_mepfix::fixture_schedule::is_numbered_tag(&dv.tag))
        .filter_map(|(i, dv)| {
            let fit = fits.iter().find(|f| f.handle.eq_ignore_ascii_case(&dv.handle) && near(&f.at, &dv.at))?;
            (fit.provenance != "drawn" && drawn_levels.contains(fit.level.as_str())).then(|| {
                (
                    i,
                    format!(
                        "the bare number {} on {} has no {} drawn within {reach_ft} ft where the plans of its level draw the fixtures: a note's number, not a fixture's tag",
                        dv.tag, dv.sheet, fit.family
                    ),
                )
            })
        })
        .collect()
}

/// The stacks and risers the plumbing plans letter (`3" WASTE` over `STACK VENT`, `2" VENT
/// STACK`, `4" SAN UP`, `2" CW UP`: [`super::plumbing::stack_tag`]): each where its leader ends,
/// as an item of kind `plumbing stack` (tag: its size and words, leg: its system), placed and laid
/// into the rooms like the fixtures.
pub(super) fn plumbing_stacks(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<super::readers::ReadDevice> {
    let plumbing = plumbing_sheets(job);
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| plumbing.contains(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    let sheet_of = |h: u64| spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&h)).map(|(s, _, _)| *s);
    let mut texts: Vec<(String, cadaddy_geom::Vec2, f64, &str)> = Vec::new();
    let mut segs: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2, &str)> = Vec::new();
    // For the keynoted risers: each sheet's lettering as the keynote lists are read off it, its
    // small round shapes (a riser's symbol, a keynote's bubble: middle, radius), the ends of its
    // open lines (a leader's) and every point drawn (what touches a riser's symbol).
    let mut items: BTreeMap<&str, Vec<cadaddy_mepfix::sheet_facts::TextItem>> = BTreeMap::new();
    let mut rounds: Vec<(cadaddy_geom::Vec2, f64, &str, u64)> = Vec::new();
    let mut open_ends: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2, &str)> = Vec::new();
    let mut drawn: Vec<(cadaddy_geom::Vec2, &str, u64)> = Vec::new();
    for e in d.model.iter() {
        let Some(sheet) = sheet_of(e.handle.0) else { continue };
        match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.height.is_finite() && t.height > 0.0 && t.insert.is_finite() && texts.len() < MAX_FIXTURES => {
                texts.push((t.value.trim().to_ascii_uppercase(), t.insert.xy(), t.height, sheet));
                items.entry(sheet).or_default().push(cadaddy_mepfix::sheet_facts::TextItem {
                    value: t.value.trim().to_string(),
                    at: t.insert.xy(),
                    height: t.height,
                    rotation: if t.rotation.is_finite() { t.rotation } else { 0.0 },
                });
            }
            cadaddy_doc::EntityKind::Line(l) if segs.len() < MAX_LEADER_PIECES => {
                segs.push((l.a.xy(), l.b.xy(), sheet));
                open_ends.push((l.a.xy(), l.b.xy(), sheet));
                drawn.extend([(l.a.xy(), sheet, e.handle.0), (l.b.xy(), sheet, e.handle.0)]);
            }
            cadaddy_doc::EntityKind::LwPolyline(pl) if segs.len() < MAX_LEADER_PIECES => {
                if !pl.closed && pl.vertices.len() <= 8 {
                    segs.extend(pl.vertices.windows(2).filter_map(|w| Some((w.first()?.p, w.get(1)?.p, sheet))));
                    if let (Some(a), Some(b)) = (pl.vertices.first(), pl.vertices.last()) {
                        open_ends.push((a.p, b.p, sheet));
                    }
                }
                let pts: Vec<cadaddy_geom::Vec2> = pl.vertices.iter().take(MAX_ROUND_VERTICES).map(|v| v.p).collect();
                if pl.closed
                    && let Some((c, r)) = round_shape(&pts)
                {
                    rounds.push((c, r, sheet, e.handle.0));
                }
                drawn.extend(pts.into_iter().map(|p| (p, sheet, e.handle.0)));
            }
            cadaddy_doc::EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 && c.center.is_finite() => {
                rounds.push((c.center.xy(), c.radius, sheet, e.handle.0));
            }
            _ => {}
        }
    }
    // The plumbing keynote lists (`PLUMBING KEY NOTES`): a riser's note's words are lettered
    // there, not where the riser is, and no label of the plan reads them as one.
    let lists: BTreeMap<&str, Vec<super::keynotes::List>> = items
        .iter()
        .map(|(sheet, t)| (*sheet, super::keynotes::lists_under(t, super::keynotes::keynote_heading)))
        .filter(|(_, l)| !l.is_empty())
        .collect();
    let in_list = |sheet: &str, p: cadaddy_geom::Vec2| {
        lists.get(sheet).is_some_and(|ls| ls.iter().any(|l| p.x >= l.area[0] && p.x <= l.area[2] && p.y >= l.area[1] && p.y <= l.area[3]))
    };
    texts.retain(|(_, at, _, sheet)| !in_list(sheet, *at));
    // `3"`, `1 1/2"`, `4"` at the start: the pipe size.
    let size_of = |t: &str| -> Option<f64> {
        let (num, _) = t.split_once('"')?;
        let num = num.trim().replace('-', " ");
        let mut total = 0.0;
        for part in num.split_whitespace().take(2) {
            total += match part.split_once('/') {
                Some((a, b)) => a.parse::<f64>().ok()? / b.parse::<f64>().ok().filter(|b| *b > 0.0)?,
                None => part.parse::<f64>().ok()?,
            };
        }
        (total > 0.0 && total <= 12.0).then_some(total)
    };
    let mut out = Vec::new();
    for (value, at, h, sheet) in &texts {
        let Some(size) = size_of(value) else { continue };
        // Its second line (`STACK VENT` under `3" WASTE`).
        let under = texts.iter().find(|(v, p, _, s2)| {
            s2 == sheet && v.starts_with("STACK") && (p.x - at.x).abs() <= 2.0 * h && at.y - p.y > 0.0 && at.y - p.y <= 2.2 * h
        });
        let label = match under {
            Some((v, ..)) => format!("{value} {v}"),
            None => value.clone(),
        };
        // A size, its line and its direction (`3" WASTE` over `STACK VENT`, `4" SAN UP`, `2" CW UP`).
        let Some(tag) = super::plumbing::stack_tag(&label) else { continue };
        let width = 0.8 * h * label.chars().count().min(24) as f64;
        let lo = cadaddy_geom::Vec2::new(at.x - 1.5 * h, under.map_or(at.y, |u| u.1.y) - 1.5 * h);
        let hi = cadaddy_geom::Vec2::new(at.x + width + 1.5 * h, at.y + 2.5 * h);
        let near = |p: cadaddy_geom::Vec2| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
        // Its leader: a straight piece from the label out, to its far end.
        let Some(end) = segs
            .iter()
            .filter(|(_, _, s2)| s2 == sheet)
            .filter_map(|(a, b, _)| match (near(*a), near(*b)) {
                (true, false) => Some(*b),
                (false, true) => Some(*a),
                _ => None,
            })
            .max_by(|p, q| p.dist(*at).total_cmp(&q.dist(*at)))
            .filter(|e| e.dist(*at) <= 40.0 * h)
        else {
            continue;
        };
        let system = tag.system;
        out.push(super::readers::ReadDevice {
            tag: format!("{label} ({size}\")"),
            at: [end.x, end.y],
            sheet: (*sheet).to_string(),
            level: job.level_at([end.x, end.y]).map_or_else(String::new, |r| r.level.clone()),
            kind: "plumbing stack".into(),
            leg: system,
            ..Default::default()
        });
        if out.len() >= MAX_FIXTURES {
            break;
        }
    }
    // The risers a keynote calls for (`3" HOT WATER RISER UP TO THE 5TH FLOOR CEILING`): at the riser
    // symbol its tag marks on the plan.
    for (sheet, ls) in &lists {
        let Some(sheet_items) = items.get(sheet) else { continue };
        for list in ls {
            for note in &list.notes {
                let Some(tag) = super::plumbing::stack_tag(&note.text) else { continue };
                for at in keynote_bubbles(sheet_items, &rounds, sheet, list, &note.number) {
                    let Some(symbol) = riser_symbol(at, list.number_h, sheet, &rounds, &open_ends, &drawn, sheet_items) else { continue };
                    // A label of the plan already standing the riser there.
                    if out.iter().any(|o| o.sheet == *sheet && o.leg == tag.system && (o.at[0] - symbol.x).hypot(o.at[1] - symbol.y) <= list.number_h)
                    {
                        continue;
                    }
                    out.push(super::readers::ReadDevice {
                        tag: format!("{} ({}\")", note.text.trim().trim_end_matches('.').to_ascii_uppercase(), tag.size_in),
                        at: [symbol.x, symbol.y],
                        sheet: (*sheet).to_string(),
                        level: job.level_at([symbol.x, symbol.y]).map_or_else(String::new, |r| r.level.clone()),
                        kind: "plumbing stack".into(),
                        leg: tag.system.clone(),
                        ..Default::default()
                    });
                    if out.len() >= MAX_FIXTURES {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Vertices of a closed outline looked at for a round shape, at most.
pub(super) const MAX_ROUND_VERTICES: usize = 400;

/// A closed outline that is a circle drawn as a polygon (a symbol's: a riser's, a keynote's
/// bubble): six vertices or more, every one about as far from their middle. Its middle and radius.
pub(super) fn round_shape(pts: &[cadaddy_geom::Vec2]) -> Option<(cadaddy_geom::Vec2, f64)> {
    if pts.len() < 6 || pts.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
        return None;
    }
    let n = pts.len() as f64;
    let c = pts.iter().fold(cadaddy_geom::Vec2::ZERO, |a, p| a + *p) * (1.0 / n);
    let (lo, hi) = pts.iter().map(|p| p.dist(c)).fold((f64::INFINITY, 0.0f64), |(lo, hi), r| (lo.min(r), hi.max(r)));
    (lo > 1e-9 && hi <= 1.25 * lo).then_some((c, (lo + hi) / 2.0))
}

/// Where a keynote's number is tagged on its sheet in a bubble (a round shape about its middle,
/// one to three of its heights across each way, no other lettering in it): the bubble's middle.
/// Not the list's own number, nor a callout's (a sheet number under it in the bubble).
pub(super) fn keynote_bubbles(
    items: &[cadaddy_mepfix::sheet_facts::TextItem],
    rounds: &[(cadaddy_geom::Vec2, f64, &str, u64)],
    sheet: &str,
    list: &super::keynotes::List,
    number: &str,
) -> Vec<cadaddy_geom::Vec2> {
    let [ax0, ay0, ax1, ay1] = list.area;
    let mut out: Vec<cadaddy_geom::Vec2> = Vec::new();
    for t in items.iter().filter(|t| t.rotation.abs() < 0.05 && t.value.trim() == number) {
        let h = t.height;
        if !(h >= 0.6 * list.number_h && h <= 1.6 * list.number_h) || (t.at.x >= ax0 && t.at.x <= ax1 && t.at.y >= ay0 && t.at.y <= ay1) {
            continue;
        }
        let mid = cadaddy_geom::Vec2::new(t.at.x + 0.3 * h * number.len() as f64, t.at.y + 0.5 * h);
        let Some(&(c, r, ..)) = rounds.iter().find(|(c, r, s, _)| *s == sheet && c.dist(mid) <= 0.7 * h && *r >= 0.8 * h && *r <= 2.5 * h) else {
            continue;
        };
        // Its own number alone in it.
        if items.iter().any(|o| o.at.dist(c) < r && o.value.trim() != number && o.value.trim().chars().any(|ch| ch.is_ascii_alphanumeric())) {
            continue;
        }
        if !out.iter().any(|o| o.dist(c) < r) {
            out.push(c);
        }
    }
    out
}

/// How far from its keynote's bubble (the bubble's number heights) a riser's symbol may be.
pub(super) const RISER_SYMBOL_REACH: f64 = 20.0;

/// The riser symbol a keynote's bubble at `at` marks: a small round shape (under half the number's
/// height `h` in radius) that something drawn touches (the pipe that turns up or down in it),
/// within reach of the bubble: the one a leader from the lettering beside the bubble points at,
/// else the nearest. Its middle.
pub(super) fn riser_symbol(
    at: cadaddy_geom::Vec2,
    h: f64,
    sheet: &str,
    rounds: &[(cadaddy_geom::Vec2, f64, &str, u64)],
    open_ends: &[(cadaddy_geom::Vec2, cadaddy_geom::Vec2, &str)],
    drawn: &[(cadaddy_geom::Vec2, &str, u64)],
    items: &[cadaddy_mepfix::sheet_facts::TextItem],
) -> Option<cadaddy_geom::Vec2> {
    if !(h.is_finite() && h > 0.0) {
        return None;
    }
    let reach = RISER_SYMBOL_REACH * h;
    // The lettering beside the bubble (its label: `3" HW`), and the leaders from it.
    let label: Vec<cadaddy_geom::Vec2> = items.iter().filter(|t| t.at.dist(at) <= 4.0 * h).map(|t| t.at).collect();
    let near_label = |p: cadaddy_geom::Vec2| p.dist(at) <= 10.0 * h || label.iter().any(|l| l.dist(p) <= 12.0 * h);
    let tips: Vec<cadaddy_geom::Vec2> = open_ends
        .iter()
        .filter(|(_, _, s)| *s == sheet)
        .filter_map(|(a, b, _)| match (near_label(*a), near_label(*b)) {
            (true, false) => Some(*b),
            (false, true) => Some(*a),
            _ => None,
        })
        .collect();
    rounds
        .iter()
        .filter(|(c, r, s, _)| *s == sheet && *r <= 0.5 * h && *r >= 0.02 * h && c.dist(at) <= reach)
        .filter(|(c, r, _, me)| drawn.iter().any(|(p, s, k)| *s == sheet && k != me && (p.dist(*c) - *r).abs() <= 0.3 * h))
        // Nothing lettered in it (an outlet's or a fixture's mark).
        .filter(|(c, r, ..)| !items.iter().any(|t| t.height >= 0.3 * h && t.at.dist(*c) <= *r))
        .map(|(c, r, ..)| {
            let pointed = tips.iter().any(|t| t.dist(*c) <= *r + h);
            (*c, if pointed { 0u8 } else { 1u8 }, c.dist(at))
        })
        .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map(|(c, ..)| c)
}

/// The breaker labels the electrical plans letter for the feeders to a typical panel (`SB2-5`
/// in a unit: the breaker feeding that unit's stack; `breakers`: [`super::gearbuild::typical_breakers`]),
/// each where it is lettered on its sheet, as an item of kind `feeder label` (tag: the label),
/// to be placed as the devices are (Q6436).
pub(super) fn feeder_label_marks(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    breakers: &BTreeMap<(String, u32), String>,
) -> Vec<super::readers::ReadDevice> {
    let e = |k: &str| cadaddy_mepfix::sheet_facts::discipline_of(k).eq_ignore_ascii_case("E");
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| e(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    if spans.is_empty() || breakers.is_empty() {
        return Vec::new();
    }
    let sheet_of = |h: u64| spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&h)).map(|(s, _, _)| *s);
    let mut out: Vec<super::readers::ReadDevice> = Vec::new();
    for ent in d.model.iter() {
        let Some(sheet) = sheet_of(ent.handle.0) else { continue };
        let (value, at, h, aligned) = match &ent.kind {
            cadaddy_doc::EntityKind::Text(t) => (t.value.trim(), t.align_pt.unwrap_or(t.insert).xy(), t.height, t.align_pt.is_some()),
            cadaddy_doc::EntityKind::MText(t) => (t.contents.trim(), t.insert.xy(), t.height, false),
            _ => continue,
        };
        if !(h.is_finite() && h > 0.0 && at.x.is_finite() && at.y.is_finite()) {
            continue;
        }
        let Some(key) = super::gearbuild::breaker_label(value) else { continue };
        if !breakers.contains_key(&key) {
            continue;
        }
        // Its middle (an unaligned text's insert is its lower left corner).
        let mid = if aligned { at } else { cadaddy_geom::Vec2::new(at.x + 0.3 * h * value.chars().count() as f64, at.y + 0.5 * h) };
        if out.iter().any(|o| o.sheet == sheet && o.tag.eq_ignore_ascii_case(value) && (o.at[0] - mid.x).hypot(o.at[1] - mid.y) < h) {
            continue;
        }
        out.push(super::readers::ReadDevice {
            tag: value.to_ascii_uppercase(),
            at: [mid.x, mid.y],
            sheet: sheet.to_string(),
            level: job.level_at([mid.x, mid.y]).map_or_else(String::new, |r| r.level.clone()),
            kind: "feeder label".into(),
            ..Default::default()
        });
        if out.len() >= MAX_FIXTURES {
            break;
        }
    }
    out
}

/// The stacks ([`plumbing_stacks`]), placed, as risers through their storey: the system (a
/// sanitary one made when the spec has none) and size their label gives. How many.
pub(super) fn stacks_as_risers(sp: &mut cadaddy_walk3d::BuildingSpec, stacks: &[super::readers::ReadDevice]) -> usize {
    if stacks.iter().any(|st| st.leg == "SAN")
        && !sp.mep.systems.iter().any(|y| y.name == "SAN")
        && let Ok(sys) = serde_json::from_value(
            json!({"name": "SAN", "kind": "pipe", "layer": "P-SAN", "size_in": [3.0, 0.0], "bottom_ft": 0.0, "color_index": 30, "show": true}),
        )
    {
        sp.mep.systems.push(sys);
    }
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // A riser lettered as arriving from another floor goes last: the riser from that floor, its
    // own note's, may stand by then.
    let arrives =
        |st: &&super::readers::ReadDevice| super::plumbing::stack_tag(&st.tag).is_some_and(|t| t.from_floor.is_some() && t.to_floors.is_empty());
    let (late, early): (Vec<&super::readers::ReadDevice>, Vec<&super::readers::ReadDevice>) = stacks.iter().partition(arrives);
    // (The storeys looked up while the runs change.)
    let levels: Vec<cadaddy_walk3d::Level> = sp.levels.clone();
    let mut n = 0usize;
    for st in early.into_iter().chain(late) {
        let Some(lv) = sp
            .level_matching(&st.level)
            .and_then(|i| levels.get(i))
            .or_else(|| levels.iter().find(|l| !digits(&st.level).is_empty() && digits(&l.name) == digits(&st.level)))
        else {
            continue;
        };
        let (name, top, elevation) = (lv.name.clone(), lv.height_ft, lv.elevation_ft);
        let here_anchor = level_anchor(lv);
        if !(sp.mep.systems.iter().any(|y| y.name == st.leg) && top.is_finite() && top > 0.0) {
            continue;
        }
        let size = st.tag.rsplit_once('(').and_then(|(_, r)| r.trim_end_matches(')').trim_end_matches('"').parse::<f64>().ok()).unwrap_or(3.0);
        let tag = super::plumbing::stack_tag(&st.tag);
        // The storeys (plans of their own) by the floor number their names give.
        let named = |k: u32| {
            levels.iter().filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite()).find(|l| super::plumbing::storey_number(&l.name) == Some(k))
        };
        // Where a storey's water runs: over its ceiling.
        let ceiling_of = |l: &cadaddy_walk3d::Level| {
            if l.ceiling_ft.is_finite() && l.ceiling_ft > 0.0 && l.ceiling_ft < l.height_ft { l.ceiling_ft } else { l.height_ft }
        };
        // A tag that says down (`DN`) is a riser down to the storey below; else up through its own.
        let below = levels
            .iter()
            .filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite() && l.elevation_ft < elevation)
            .map(|l| elevation - l.elevation_ft)
            .fold(f64::INFINITY, f64::min);
        // The main it turns up or down from on its storey: a pipe of its system ending at it.
        // A riser a note sends to other floors stands where that main is drawn into its symbol
        // (the two are one sheet's: a registration of the symbol off the pipe's is not the riser's).
        let names_floors = tag.as_ref().is_some_and(|t| !t.to_floors.is_empty() || t.from_floor.is_some());
        let main_end = sp
            .mep
            .runs
            .iter()
            .filter(|r| r.level == name && r.system == st.leg && r.top_ft.is_none() && r.points.len() >= 2)
            // A main, not a scrap (a fitting's or a label's few inches read as pipe).
            .filter(|r| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() >= RISER_MAIN_MIN_FT * upf)
            .flat_map(|r| {
                let first = r.points.first().map(|p| (*p, r.bottoms_ft.first().copied().unwrap_or(0.0)));
                let last = r.points.last().map(|p| (*p, r.bottoms_ft.last().copied().unwrap_or(0.0)));
                [first, last].into_iter().flatten()
            })
            .map(|(p, b)| ((p[0] - st.at[0]).hypot(p[1] - st.at[1]), p, b))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let snap = if names_floors { RISER_SNAP_FT } else { RISER_MAIN_REACH_FT } * upf;
        let main_end = main_end.filter(|(d, ..)| *d <= snap);
        let at = match main_end {
            Some((_, p, _)) if names_floors => p,
            _ => st.at,
        };
        let main_height = main_end.map(|(.., b)| b).filter(|b| b.is_finite() && *b >= 0.0 && *b < top);
        let snapped = if at == st.at { String::new() } else { format!(", at the end of the {} main drawn into its symbol", st.leg) };
        let (bottom, top, how) = match &tag {
            // Arriving from a floor below (`UP FROM THE 2ND FLOOR`): that floor's riser,
            // standing here at this plan's symbol; else a riser up from that floor's ceiling.
            Some(t) if !t.down && t.to_floors.is_empty() && t.from_floor.is_some() => {
                let Some(from) = t.from_floor.and_then(named).filter(|f| f.elevation_ft < elevation - 1.0) else { continue };
                let (from_name, from_elev, from_ceiling, from_anchor) = (from.name.clone(), from.elevation_ft, ceiling_of(from), level_anchor(from));
                let here = cadaddy_geom::Vec2::new(at[0], at[1]) - here_anchor;
                let rising = sp
                    .mep
                    .runs
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.level == from_name && r.system == st.leg && r.points.len() == 1)
                    .filter(|(_, r)| r.top_ft.is_some_and(|t| from_elev + t >= elevation - 0.5))
                    .filter_map(|(i, r)| {
                        let p = r.points.first()?;
                        Some((i, (cadaddy_geom::Vec2::new(p[0], p[1]) - from_anchor).dist(here)))
                    })
                    .filter(|(_, d)| *d <= RISER_FROM_REACH_FT * upf)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i);
                if let Some(r) = rising.and_then(|i| sp.mep.runs.get_mut(i)) {
                    r.storey_points.insert(name.clone(), at);
                    continue;
                }
                (
                    from_elev - elevation + from_ceiling,
                    ceiling_of(lv),
                    format!("riser up from the {from_name} ceiling, as its note says ({}){snapped}", st.sheet),
                )
            }
            // Up to the floors it names (`UP TO 5TH AND 6TH`): to the highest one's ceiling.
            Some(t) if !t.down && !t.to_floors.is_empty() => {
                match t
                    .to_floors
                    .iter()
                    .filter_map(|k| named(*k))
                    .filter(|l| l.elevation_ft > elevation + 1.0)
                    .max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
                {
                    Some(l) => (
                        main_height.unwrap_or(0.0),
                        l.elevation_ft - elevation + ceiling_of(l),
                        format!("riser up to the {} ceiling, as its note says ({}){snapped}", l.name, st.sheet),
                    ),
                    None => (0.0, top, "stack through the storey".to_string()),
                }
            }
            // Down to the floor it names: to that floor's ceiling.
            Some(t) if t.down && !t.to_floors.is_empty() => {
                match t
                    .to_floors
                    .iter()
                    .filter_map(|k| named(*k))
                    .filter(|l| l.elevation_ft < elevation - 1.0)
                    .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
                {
                    Some(l) => (
                        l.elevation_ft - elevation + ceiling_of(l),
                        main_height.unwrap_or(0.0).max(0.0),
                        format!("riser down to the {} ceiling, as its note says ({}){snapped}", l.name, st.sheet),
                    ),
                    None if below.is_finite() && below > 0.0 => (-below, 0.0, "riser down to the storey below".to_string()),
                    None => (0.0, top, "stack through the storey".to_string()),
                }
            }
            Some(t) if t.down && below.is_finite() && below > 0.0 => (-below, 0.0, "riser down to the storey below".to_string()),
            _ => (0.0, top, "stack through the storey".to_string()),
        };
        if !(top.is_finite() && bottom.is_finite() && top > bottom) {
            continue;
        }
        let Ok(run) = serde_json::from_value::<cadaddy_walk3d::MepRun>(json!({
            "system": st.leg, "level": name, "points": [at], "size_in": [size, 0.0], "bottoms_ft": [bottom], "top_ft": top,
            "height_source": how, "size_source": "tag", "source_sheet": st.sheet,
        })) else {
            continue;
        };
        sp.mep.runs.push(run);
        n += 1;
    }
    n
}

/// How far (feet) from a riser the main it turns up or down from may end.
pub(super) const RISER_MAIN_REACH_FT: f64 = 3.0;
/// How far (feet) from the symbol a riser a note sends to other floors is placed at the main of
/// its system drawn into it (where the symbol and the pipe are registered apart).
pub(super) const RISER_SNAP_FT: f64 = 5.0;
/// The shortest run (feet) a riser is placed at the end of: a main, not a scrap.
pub(super) const RISER_MAIN_MIN_FT: f64 = 4.0;
/// How far apart (feet, on their plans) a riser lettered as arriving from a floor and that
/// floor's riser up may stand and be one riser.
pub(super) const RISER_FROM_REACH_FT: f64 = 10.0;
