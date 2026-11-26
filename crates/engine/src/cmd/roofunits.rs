//! Rooftop units a floor plan tags (Q6897): a unit that stands on the roof (by its mark,
//! `equipment.rooftop_marks`, its kind, or its schedule row's location, `equipment.rooftop_words`;
//! a row whose location names a place inside the building, `equipment.indoor_words`, keeps it
//! where it is) is never built on the floor below. A floor plan's mechanical drawing prints the
//! unit's tag at the duct drops it feeds to say which unit serves them:
//!
//! - when the roof has the unit (its roof plan's reading), the floor's reading is that unit's
//!   drop, not a second unit: it is taken out, the drop recorded on the roof unit;
//! - when no roof plan places it (the roof sheet does not line up, or draws no tag), it is moved
//!   onto the roof over the spot the floor plan tags (the unit stands over its drops), inferred
//!   by `M-ROOF-UNIT`, and said so for the roof plan to be checked;
//! - either way the drawn ducts ending at the tag get their drop: an inferred riser from where
//!   the duct ends up to the roof, the drawn duct's size and system (`M-ROOF-UNIT`).
//!
//! One scheduled tag is one rooftop unit: the same tag read on two levels is built once.

use super::provenance::{self, PracticeRule};
use cadaddy_mepfix::equip_reader::Scheduled;
use cadaddy_walk3d::{BuildingSpec, Made, MepEquipment, MepKind, MepRun};
use std::collections::BTreeSet;

/// The trade practice rule a rooftop unit's place and drops come from.
pub(crate) const RULE: &str = "M-ROOF-UNIT";
/// How far from a floor plan's tag a drawn duct may end and still be the unit's drop, feet
/// (beyond the tag's own box).
const DROP_REACH_FT: f64 = 4.0;
/// Units looked at, at most (hostile input).
const MAX_UNITS: usize = 5_000;
/// Drops built per unit, at most (a supply and a return, an outside air and an exhaust).
const MAX_DROPS: usize = 4;

/// What [`to_roof`] did.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct RoofUnits {
    /// Floor plans' readings of units the roof has (`RTU-1 (Level 1, M-1)`): taken out.
    pub dropped: Vec<String>,
    /// Rooftop units only a floor plan tags, now on the roof over that spot.
    pub moved: Vec<String>,
    /// Ducts from a floor's drawn duct up to the unit above.
    pub drops: usize,
    /// Rooftop units left on their floor: no roof above them, or no way to carry the spot.
    pub kept: Vec<String>,
}

impl RoofUnits {
    pub(crate) fn is_empty(&self) -> bool {
        self.dropped.is_empty() && self.moved.is_empty() && self.kept.is_empty() && self.drops == 0
    }

    pub(crate) fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "floor_readings_of_roof_units_taken_out": self.dropped.iter().take(50).collect::<Vec<_>>(),
            "moved_to_the_roof": self.moved.iter().take(50).collect::<Vec<_>>(),
            "drops_built": self.drops,
            "left_on_their_floor": self.kept.iter().take(50).collect::<Vec<_>>(),
        })
    }
}

/// A tag's letters (`RTU` of `RTU-1`, `KEF` of `KEF 2`).
fn letters(tag: &str) -> String {
    tag.trim().chars().take_while(char::is_ascii_alphabetic).take(8).flat_map(|c| c.to_uppercase()).collect()
}

/// Whether `text` has `word` as a whole word (or words).
fn has_word(text: &str, word: &str) -> bool {
    let (t, w) = (format!(" {} ", spaced(text)), format!(" {} ", spaced(word)));
    !w.trim().is_empty() && t.contains(&w)
}

/// `text` in capitals with every run of non-alphanumerics one space.
fn spaced(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect::<Vec<_>>().join(" ")
}

/// The kinds never moved: a unit's support (moved with it by its own pass), a control (on the
/// floor it is drawn on), electrical gear.
fn movable(kind: &str) -> bool {
    !matches!(
        kind,
        "roof_curb" | "equipment_stand" | "thermostat" | "space_sensor" | "humidistat" | "co2_sensor" | "control" | "panel" | "pull_box" | "pole"
    )
}

/// The words of a schedule row (or a unit's own properties) that say where it stands: its
/// location, mounting, type and service columns.
fn place_words(props: &std::collections::BTreeMap<String, String>) -> String {
    props
        .iter()
        .filter(|(k, _)| {
            let k = k.to_ascii_uppercase();
            ["LOCATION", "MOUNT", "INSTALL", "TYPE", "AREA SERVED", "SERVICE", "DESCRIPTION"].iter().any(|w| k.contains(w))
        })
        .map(|(_, v)| v.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `e` stands on the roof: its schedule row (or its own properties) says the roof; else
/// not where the row says a place inside the building; else by its mark or its kind (`rtu`).
pub(crate) fn rooftop(e: &MepEquipment, rows: &[Scheduled]) -> bool {
    if !movable(&e.kind) || e.tag.trim().is_empty() {
        return false;
    }
    let key = cadaddy_mepfix::duct_reader::mark_key(&e.tag);
    let row = rows.iter().find(|r| !r.tag.trim().is_empty() && cadaddy_mepfix::duct_reader::mark_key(&r.tag) == key);
    let place = format!("{} {}", row.map(|r| place_words(&r.properties)).unwrap_or_default(), place_words(&e.properties));
    if cadaddy_mepfix::wordrules::words("equipment.rooftop_words").iter().any(|w| has_word(&place, w)) {
        return true;
    }
    if cadaddy_mepfix::wordrules::words("equipment.indoor_words").iter().any(|w| has_word(&place, w)) {
        return false;
    }
    let l = letters(&e.tag);
    e.kind == "rtu" || (!l.is_empty() && cadaddy_mepfix::wordrules::words("equipment.rooftop_marks").iter().any(|m| m.eq_ignore_ascii_case(&l)))
}

/// The roof over `level`: the lowest roof level at or above it, else none.
fn roof_over(sp: &BuildingSpec, level: &str) -> Option<String> {
    let at = sp.level(level).map_or(f64::NEG_INFINITY, |l| l.elevation_ft);
    sp.levels
        .iter()
        .filter(|l| super::schedequip::is_roof(&l.name) && !l.name.eq_ignore_ascii_case(level) && (!at.is_finite() || l.elevation_ft >= at))
        .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
        .map(|l| l.name.clone())
}

/// Whether a drawn duct of `system` can be a drop of a unit of `kind`: an exhaust fan's are its
/// exhaust (or an unnamed duct), any other unit's never an exhaust duct.
fn serves(kind: &str, system: &str) -> bool {
    let exhaust = system.eq_ignore_ascii_case("EA");
    if matches!(kind, "exhaust_fan" | "fan") { exhaust || !["SA", "RA", "OA"].iter().any(|s| system.eq_ignore_ascii_case(s)) } else { !exhaust }
}

fn centre(e: &MepEquipment) -> [f64; 2] {
    [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]
}

fn half_span(e: &MepEquipment) -> f64 {
    let h = (e.max[0] - e.min[0]).hypot(e.max[1] - e.min[1]) / 2.0;
    if h.is_finite() { h.max(0.0) } else { 0.0 }
}

/// How far apart in plan (beyond the two boxes) a floor's reading and the roof's unit of its tag
/// may be and still be one unit, feet.
const SAME_SPOT_FT: f64 = 3.0;

/// Whether the roof `roof` has a unit of `e`'s tag right over it (their plans lined up by their
/// origins): within [`SAME_SPOT_FT`] beyond the two boxes.
fn roof_copy_over(sp: &BuildingSpec, e: &MepEquipment, roof: &str, upf: f64) -> bool {
    let Some((b_from, b_roof)) = super::schedequip::origins(sp, &e.level, roof) else { return false };
    let c = centre(e);
    let over = [c[0] - b_from[0] + b_roof[0], c[1] - b_from[1] + b_roof[1]];
    let key = cadaddy_mepfix::duct_reader::mark_key(&e.tag);
    sp.mep.equipment.iter().any(|o| {
        if !o.level.eq_ignore_ascii_case(roof) || cadaddy_mepfix::duct_reader::mark_key(&o.tag) != key {
            return false;
        }
        let p = centre(o);
        let d = (p[0] - over[0]).hypot(p[1] - over[1]);
        d.is_finite() && d <= half_span(e) + half_span(o) + SAME_SPOT_FT * upf
    })
}

/// The marks ([`cadaddy_mepfix::duct_reader::mark_key`]) of the units the roof plans read,
/// whether or not their sheet could be put onto the roof's plan: taken before the placing.
pub(crate) fn roof_marks(equipment: &[MepEquipment]) -> BTreeSet<String> {
    equipment
        .iter()
        .take(MAX_UNITS)
        .filter(|e| super::schedequip::is_roof(&e.level) && movable(&e.kind) && !e.tag.trim().is_empty())
        .map(|e| cadaddy_mepfix::duct_reader::mark_key(&e.tag))
        .collect()
}

/// The rooftop units the floor plans tag, onto the roof (see the module doc); the drops from the
/// floors' drawn ducts to them. `rows`: the schedules' rows (a unit's location); `roof_read`:
/// the marks the roof plans read ([`roof_marks`], before their sheets were placed): a tag the
/// floors print once that the roof plan reads too is the roof's unit, though the roof's reading
/// could not be placed (its sheet did not line up).
pub(crate) fn to_roof(sp: &mut BuildingSpec, rows: &[Scheduled], roof_read: &BTreeSet<String>) -> RoofUnits {
    let mut out = RoofUnits::default();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let rule = provenance::rule(RULE);
    let n = sp.mep.equipment.len().min(MAX_UNITS);
    // How many times the floors' plans read each mark (a typical room's fan is read in many).
    let mut on_floors: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for e in sp.mep.equipment.iter().take(n) {
        if !super::schedequip::is_roof(&e.level) && movable(&e.kind) && !e.tag.trim().is_empty() {
            *on_floors.entry(cadaddy_mepfix::duct_reader::mark_key(&e.tag)).or_default() += 1;
        }
    }
    // The tags each roof level has, by mark.
    let on_roof: BTreeSet<(String, String)> = sp
        .mep
        .equipment
        .iter()
        .take(n)
        .filter(|e| super::schedequip::is_roof(&e.level) && movable(&e.kind) && !e.tag.trim().is_empty())
        .map(|e| (e.level.to_ascii_lowercase(), cadaddy_mepfix::duct_reader::mark_key(&e.tag)))
        .collect();
    let mut gone: BTreeSet<usize> = BTreeSet::new();
    let mut moved_tags: BTreeSet<(String, String)> = BTreeSet::new();
    let mut drops: Vec<MepRun> = Vec::new();
    for i in 0..n {
        let Some(e) = sp.mep.equipment.get(i) else { continue };
        if super::schedequip::is_roof(&e.level) || !movable(&e.kind) || e.tag.trim().is_empty() {
            continue;
        }
        let mark = cadaddy_mepfix::duct_reader::mark_key(&e.tag);
        let up = rooftop(e, rows) || (roof_read.contains(&mark) && on_floors.get(&mark).copied() == Some(1));
        let what = format!("{} ({}, {})", e.tag.trim(), e.level, e.sources.get("sheet").map_or("?", String::as_str));
        let Some(roof) = roof_over(sp, &e.level) else {
            if up {
                out.kept.push(format!("{what}: no roof level over it"));
            }
            continue;
        };
        let key = (roof.to_ascii_lowercase(), cadaddy_mepfix::duct_reader::mark_key(&e.tag));
        let roof_has = on_roof.contains(&key) || moved_tags.contains(&key);
        // Any other unit: the roof's unit of its tag right over it (a roof fan its floor plan
        // tags at its duct) is that unit, read twice.
        if !(up || (roof_has && roof_copy_over(sp, e, &roof, upf))) {
            continue;
        }
        let floor = e.clone();
        let unit_drops = drops_for(sp, &floor, &roof, &rule, upf);
        if roof_has {
            // The roof's unit; this reading marks its drop.
            gone.insert(i);
            if let Some(r) = sp
                .mep
                .equipment
                .iter_mut()
                .take(n)
                .find(|o| o.level.eq_ignore_ascii_case(&roof) && cadaddy_mepfix::duct_reader::mark_key(&o.tag) == key.1)
            {
                let c = centre(&floor);
                r.sources.entry("floor_tag".to_string()).or_insert_with(|| {
                    format!(
                        "{} tags it on {} at ({:.0}, {:.0}): its duct drop, the unit itself on the roof",
                        floor.sources.get("sheet").map_or("a floor plan", String::as_str),
                        floor.level,
                        c[0],
                        c[1]
                    )
                });
            }
            out.dropped.push(what);
        } else {
            let Some((b_from, b_roof)) = super::schedequip::origins(sp, &floor.level, &roof) else {
                out.kept.push(format!("{what}: its floor's plan and the roof's can't be lined up"));
                continue;
            };
            let d = [b_roof[0] - b_from[0], b_roof[1] - b_from[1]];
            if !d.iter().all(|v| v.is_finite()) {
                out.kept.push(format!("{what}: its floor's plan and the roof's can't be lined up"));
                continue;
            }
            let Some(u) = sp.mep.equipment.get_mut(i) else { continue };
            let from_level = std::mem::replace(&mut u.level, roof.clone());
            u.min = [u.min[0] + d[0], u.min[1] + d[1]];
            u.max = [u.max[0] + d[0], u.max[1] + d[1]];
            u.bottom_ft = 0.0;
            u.height_ft = cadaddy_mepfix::equip_reader::rule_size(&u.kind)[2];
            let sheet = u.sources.get("sheet").cloned().unwrap_or_default();
            u.sources.insert(
                "position".to_string(),
                format!(
                    "inferred: a rooftop unit {sheet} tags on {from_level} (at its duct drop or by its sensor), set on the roof over that spot; no roof plan places it (verify on the roof plan)"
                ),
            );
            u.sources.insert("elevation".to_string(), "on the roof (its curb or stand under it)".to_string());
            u.sources.insert("height".to_string(), "rule: the usual height of its kind".to_string());
            u.properties.insert("STATUS".to_string(), Made::Inferred.as_str().to_string());
            u.properties.insert("BASIS".to_string(), rule.basis_for(&format!("{} tagged on {from_level} ({sheet})", u.tag.trim())));
            moved_tags.insert(key);
            out.moved.push(what);
        }
        out.drops += unit_drops.len();
        drops.extend(unit_drops);
    }
    if !gone.is_empty() {
        let mut k = 0usize;
        sp.mep.equipment.retain(|_| {
            let keep = !gone.contains(&k);
            k += 1;
            keep
        });
    }
    sp.mep.runs.extend(drops);
    out
}

/// The drops from the drawn ducts on `floor`'s level ending at its tag up to the roof `roof`:
/// for each duct system one riser where its nearest duct ends, that duct's size (inferred by
/// `rule`). None where a riser stands there already.
fn drops_for(sp: &BuildingSpec, floor: &MepEquipment, roof: &str, rule: &PracticeRule, upf: f64) -> Vec<MepRun> {
    let (Some(lv), Some(rf)) = (sp.level(&floor.level), sp.level(roof)) else { return Vec::new() };
    let deck = rf.elevation_ft - lv.elevation_ft;
    if !deck.is_finite() || deck <= 0.0 {
        return Vec::new();
    }
    // Up through the roof and the unit's curb (M-ROOF-CURB's stock height) into the unit.
    let curb_ft = provenance::rule("M-ROOF-CURB").default_size_in / 12.0;
    let curb_ft = if curb_ft.is_finite() && curb_ft > 0.0 { curb_ft } else { 14.0 / 12.0 };
    let ducts: BTreeSet<&str> = sp.mep.systems.iter().filter(|y| y.kind == MepKind::Duct).map(|y| y.name.as_str()).collect();
    let c = centre(floor);
    let half = ((floor.max[0] - floor.min[0]).hypot(floor.max[1] - floor.min[1]) / 2.0).max(0.0);
    let reach = half + DROP_REACH_FT * upf;
    // Each system's nearest duct end within reach: (system, distance, run, at the start).
    let mut best: Vec<(String, f64, usize, bool)> = Vec::new();
    for (k, r) in sp.mep.runs.iter().enumerate() {
        if !r.level.eq_ignore_ascii_case(&floor.level) || !ducts.contains(r.system.as_str()) || r.top_ft.is_some() || !serves(&floor.kind, &r.system)
        {
            continue;
        }
        for (start, p) in [(true, r.points.first()), (false, r.points.last())] {
            let Some(p) = p else { continue };
            let dist = (p[0] - c[0]).hypot(p[1] - c[1]);
            if !dist.is_finite() || dist > reach {
                continue;
            }
            match best.iter_mut().find(|b| b.0 == r.system) {
                Some(b) if dist < b.1 => *b = (r.system.clone(), dist, k, start),
                Some(_) => {}
                None => best.push((r.system.clone(), dist, k, start)),
            }
        }
    }
    best.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = Vec::new();
    for (system, _, k, start) in best.into_iter().take(MAX_DROPS) {
        let Some(r) = sp.mep.runs.get(k) else { continue };
        let (Some(at), Some(bottom)) =
            (if start { r.points.first() } else { r.points.last() }, if start { r.bottoms_ft.first() } else { r.bottoms_ft.last() })
        else {
            continue;
        };
        let near = 0.5 * upf;
        let riser_there = sp.mep.runs.iter().any(|o| {
            o.top_ft.is_some()
                && o.system == system
                && o.level.eq_ignore_ascii_case(&floor.level)
                && o.points.first().is_some_and(|q| (q[0] - at[0]).hypot(q[1] - at[1]) <= near)
        });
        if riser_there || !bottom.is_finite() || *bottom < 0.0 {
            continue;
        }
        // From the duct's bottom up through the roof deck (or the duct's top, where the drawn duct
        // is at the deck already) and the curb.
        let top = deck.max(bottom + r.size_in[1].max(r.size_in[0]).max(0.0) / 12.0) + curb_ft;
        if !top.is_finite() {
            continue;
        }
        let mut d = r.clone();
        d.points = vec![*at];
        d.bottoms_ft = vec![*bottom];
        d.top_ft = Some(top);
        d.objects.clear();
        d.id = format!("{} drop {system}", floor.tag.trim());
        d.corrections.clear();
        d.storey_points.clear();
        d.slope_in_per_ft = 0.0;
        d.reviewed = false;
        d.edited_by.clear();
        d.height_source = "rule: from the drawn duct's end up through the roof to the unit's curb".to_string();
        provenance::set_run(
            &mut d,
            Made::Inferred,
            rule.basis_for(&format!("{}'s {system} drop, the size of the drawn duct ending at its tag on {}", floor.tag.trim(), floor.level)),
        );
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::{Level, MepSystem};
    use std::collections::BTreeMap;

    fn level(name: &str, elevation_ft: f64, base: [f64; 2]) -> Level {
        Level { name: name.into(), elevation_ft, height_ft: 14.0, ceiling_ft: 9.0, region: None, base: Some(base), attr: None, sheet: None }
    }

    fn unit(tag: &str, kind: &str, level: &str, at: [f64; 2], sheet: &str) -> MepEquipment {
        let mut sources = BTreeMap::new();
        sources.insert("sheet".to_string(), sheet.to_string());
        MepEquipment {
            tag: tag.into(),
            kind: kind.into(),
            level: level.into(),
            min: [at[0] - 24.0, at[1] - 24.0],
            max: [at[0] + 24.0, at[1] + 24.0],
            height_ft: 4.5,
            sources,
            ..MepEquipment::default()
        }
    }

    fn duct(system: &str, level: &str, points: Vec<[f64; 2]>) -> MepRun {
        let n = points.len().saturating_sub(1);
        serde_json::from_value(serde_json::json!({
            "system": system, "level": level, "points": points, "size_in": [14.0, 10.0], "bottoms_ft": vec![10.0; n],
            "source_sheet": "M-1", "size_source": "tag"
        }))
        .expect("run")
    }

    /// A one-storey building with a roof 16 ft up, its roof plan drawn 1000 units to the right
    /// of the floor plan; supply and return ducts drawn on the floor up to (100, 100).
    fn building() -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        sp.levels = vec![level("Level 1", 0.0, [0.0, 0.0]), level("Roof", 16.0, [1000.0, 0.0])];
        for name in ["SA", "RA"] {
            sp.mep.systems.push(MepSystem {
                name: name.into(),
                layer: format!("M-{name}"),
                kind: MepKind::Duct,
                size_in: [14.0, 10.0],
                bottom_ft: 10.0,
                show: true,
                duct_type: None,
                color_index: 0,
            });
        }
        sp.mep.runs.push(duct("SA", "Level 1", vec![[400.0, 110.0], [110.0, 110.0]]));
        sp.mep.runs.push(duct("RA", "Level 1", vec![[400.0, 80.0], [95.0, 80.0]]));
        sp
    }

    #[test]
    fn a_floor_plans_tag_of_a_unit_the_roof_has_is_its_drop_not_a_second_unit() {
        let mut sp = building();
        sp.mep.equipment.push(unit("RTU-1", "rtu", "Level 1", [100.0, 100.0], "M-1"));
        sp.mep.equipment.push(unit("RTU-1", "rtu", "Roof", [1100.0, 100.0], "M-2"));
        let got = to_roof(&mut sp, &[], &BTreeSet::new());
        assert_eq!(got.dropped, ["RTU-1 (Level 1, M-1)"]);
        assert!(got.moved.is_empty());
        let units: Vec<(&str, &str)> = sp.mep.equipment.iter().map(|e| (e.tag.as_str(), e.level.as_str())).collect();
        assert_eq!(units, [("RTU-1", "Roof")], "one unit per tag, on the roof");
        assert!(sp.mep.equipment[0].sources.get("floor_tag").is_some_and(|s| s.contains("M-1")));
        // The supply and return drops from the drawn ducts' ends up to the roof, inferred.
        let risers: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.top_ft.is_some()).collect();
        assert_eq!(risers.len(), 2, "{risers:#?}");
        for r in &risers {
            assert_eq!(r.made, Made::Inferred);
            assert!(r.basis.starts_with(RULE), "{}", r.basis);
            // Through the 16 ft roof deck and the stock 14 in curb.
            assert!(r.top_ft.is_some_and(|t| (t - (16.0 + 14.0 / 12.0)).abs() < 1e-9), "{:?}", r.top_ft);
            assert_eq!(r.size_in, [14.0, 10.0]);
            assert!(r.shape_ok());
        }
        let mut at: Vec<[f64; 2]> = risers.iter().map(|r| r.points[0]).collect();
        at.sort_by(|a, b| a[1].total_cmp(&b[1]));
        assert_eq!(at, [[95.0, 80.0], [110.0, 110.0]]);
    }

    #[test]
    fn any_unit_the_roof_has_right_over_its_floor_tag_is_one_unit() {
        // An exhaust fan the roof plan draws where the floor plan tags its duct: one fan, on the
        // roof. A fan of the same tag the roof has elsewhere is another unit: both stay.
        let mut sp = building();
        sp.mep.equipment.push(unit("EF-1", "exhaust_fan", "Level 1", [300.0, 300.0], "M-1"));
        sp.mep.equipment.push(unit("EF-1", "exhaust_fan", "Roof", [1310.0, 300.0], "M-2"));
        sp.mep.equipment.push(unit("EF-2", "exhaust_fan", "Level 1", [300.0, 600.0], "M-1"));
        sp.mep.equipment.push(unit("EF-2", "exhaust_fan", "Roof", [1900.0, 900.0], "M-2"));
        let got = to_roof(&mut sp, &[], &BTreeSet::new());
        assert_eq!(got.dropped, ["EF-1 (Level 1, M-1)"]);
        let mut units: Vec<(&str, &str)> = sp.mep.equipment.iter().map(|e| (e.tag.as_str(), e.level.as_str())).collect();
        units.sort();
        assert_eq!(units, [("EF-1", "Roof"), ("EF-2", "Level 1"), ("EF-2", "Roof")]);
    }

    #[test]
    fn a_rooftop_unit_only_a_floor_plan_tags_goes_on_the_roof_over_that_spot() {
        let mut sp = building();
        let mut fan = unit("KEF-2", "exhaust_fan", "Level 1", [100.0, 100.0], "M-1");
        fan.bottom_ft = 8.0;
        sp.mep.equipment.push(fan);
        // An indoor fan and a unit whose schedule puts it in a room stay where they are.
        sp.mep.equipment.push(unit("EF-1", "exhaust_fan", "Level 1", [300.0, 300.0], "M-1"));
        sp.mep.equipment.push(unit("MAU-1", "ventilation_unit", "Level 1", [500.0, 300.0], "M-1"));
        let mut row = Scheduled { tag: "MAU-1".into(), kind: "ventilation_unit".into(), ..Scheduled::default() };
        row.properties.insert("LOCATION".into(), "MECH ROOM B".into());
        let got = to_roof(&mut sp, &[row], &BTreeSet::new());
        assert_eq!(got.moved, ["KEF-2 (Level 1, M-1)"]);
        let fan = sp.mep.equipment.iter().find(|e| e.tag == "KEF-2").expect("fan");
        assert_eq!(fan.level, "Roof");
        assert_eq!(centre(fan), [1100.0, 100.0], "over its floor tag, on the roof's plan");
        assert_eq!(fan.bottom_ft, 0.0);
        assert_eq!(fan.properties.get("STATUS").map(String::as_str), Some("inferred"));
        assert!(fan.properties.get("BASIS").is_some_and(|b| b.starts_with(RULE)));
        for t in ["EF-1", "MAU-1"] {
            assert_eq!(sp.mep.equipment.iter().find(|e| e.tag == t).map(|e| e.level.as_str()), Some("Level 1"), "{t}");
        }
        // The same tag on a second floor plan is that unit again: built once.
        let mut sp2 = building();
        sp2.levels.insert(1, level("Mezzanine", 10.0, [0.0, 0.0]));
        sp2.mep.equipment.push(unit("RTU-3", "rtu", "Level 1", [100.0, 100.0], "M-1"));
        sp2.mep.equipment.push(unit("RTU-3", "rtu", "Mezzanine", [100.0, 100.0], "M-3"));
        let got = to_roof(&mut sp2, &[], &BTreeSet::new());
        assert_eq!((got.moved.len(), got.dropped.len()), (1, 1), "{got:?}");
        assert_eq!(sp2.mep.equipment.iter().filter(|e| e.tag == "RTU-3").count(), 1);
    }

    #[test]
    fn a_tag_the_floors_print_once_and_the_roof_plan_reads_is_the_roof_unit_though_its_reading_was_not_placed() {
        // The roof plan reads EF-3 (its sheet did not line up, so its reading is not placed);
        // the floor plan prints EF-3 once, at its duct: the fan goes on the roof over that spot.
        // A bath fan every room's plan tags (EF-4 twice on the floors) is each room's own fan.
        let mut sp = building();
        sp.mep.equipment.push(unit("EF-3", "exhaust_fan", "Level 1", [100.0, 100.0], "M-1"));
        sp.mep.equipment.push(unit("EF-4", "exhaust_fan", "Level 1", [300.0, 300.0], "M-1"));
        sp.mep.equipment.push(unit("EF-4", "exhaust_fan", "Level 1", [600.0, 300.0], "M-1"));
        let read: BTreeSet<String> = ["EF3", "EF4"].iter().map(|s| s.to_string()).collect();
        let got = to_roof(&mut sp, &[], &read);
        assert_eq!(got.moved, ["EF-3 (Level 1, M-1)"]);
        let levels: Vec<(&str, &str)> = sp.mep.equipment.iter().map(|e| (e.tag.as_str(), e.level.as_str())).collect();
        assert_eq!(levels, [("EF-3", "Roof"), ("EF-4", "Level 1"), ("EF-4", "Level 1")]);
        // Its exhaust drop only: the supply and return ducts by its tag are no fan's.
        assert_eq!(got.drops, 0, "no exhaust duct ends at its tag");
        assert_eq!(roof_marks(&[unit("RTU-9", "rtu", "Roof", [0.0, 0.0], "M-2")]).into_iter().collect::<Vec<_>>(), ["RTU9"]);
    }

    #[test]
    fn a_schedule_row_on_the_roof_moves_any_mark_and_no_roof_keeps_the_unit() {
        let mut sp = building();
        sp.mep.equipment.push(unit("F-4", "fan", "Level 1", [100.0, 100.0], "M-1"));
        let mut row = Scheduled { tag: "F-4".into(), kind: "fan".into(), ..Scheduled::default() };
        row.properties.insert("MOUNTING".into(), "ROOF CURB".into());
        assert_eq!(to_roof(&mut sp, &[row], &BTreeSet::new()).moved.len(), 1);
        // No roof level: nothing to move it to; it stays, said so.
        let mut sp = building();
        sp.levels.truncate(1);
        sp.mep.equipment.push(unit("RTU-1", "rtu", "Level 1", [100.0, 100.0], "M-1"));
        let got = to_roof(&mut sp, &[], &BTreeSet::new());
        assert_eq!(got.kept.len(), 1);
        assert_eq!(sp.mep.equipment[0].level, "Level 1");
        // A stamp's or a sensor's equipment never moves (a control stays on its wall).
        assert!(!rooftop(&unit("S", "space_sensor", "Level 1", [0.0, 0.0], "M-1"), &[]));
        assert!(!rooftop(&unit("RTU-1", "roof_curb", "Level 1", [0.0, 0.0], "M-1"), &[]));
        // A condensing unit stands on the roof or at grade: only its row's location says which.
        let cu = unit("CU-2", "condensing_unit", "Level 1", [0.0, 0.0], "M-1");
        assert!(!rooftop(&cu, &[]));
        let mut row = Scheduled { tag: "CU-2".into(), kind: "condensing_unit".into(), ..Scheduled::default() };
        row.properties.insert("LOCATION".into(), "ROOF".into());
        assert!(rooftop(&cu, &[row]));
        assert!(!rooftop(&unit("CUH-2", "unit_heater", "Level 1", [0.0, 0.0], "M-1"), &[]));
    }
}
