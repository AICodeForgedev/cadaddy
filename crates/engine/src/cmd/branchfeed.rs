//! Branch circuits laid out as feeders (Q6749): a circuit that leaves its panel on a breaker of
//! the panel's schedule and ends at a load (a charger, a sign, a pole's base, any equipment with
//! no schedule of its own that feeds nothing on) is that panel's branch circuit, however the
//! documents drew it (a one-line's line to the load, a feeder row naming it) and however its
//! conductors were first sized (a one-line tag, the code's size for the load's rating).
//!
//! - [`branch_of`]: the panel breaker a feeder is: the load's own circuit (its `CIRCUIT`
//!   property), the feeder's tag when it is a circuit of its panel (`LP2-11`), or the panel's row
//!   naming the load.
//! - [`correct`]: each such feeder's conductors are at least the schedule's wire and what its
//!   breaker allows (NEC 240.4, Table 310.16), its ground by NEC Table 250.122, its raceway by
//!   fill; a load standing on the site is fed below grade. A corrected feeder keeps its design
//!   makeup beside the built one, with the reason and the rule; nothing is changed silently.
//! - The atoms carry the circuit on every piece of its raceway and conductors
//!   ([`super::mepatoms::build`]).
//!
//! The rule texts are `ugcircuit.json`'s (`branch_feeder_source`, `site_bottom_source`); the
//! breaker's least conductor and the voltage-drop sizes `conduitroute.json`'s; the ground table
//! `onelinegear.json`'s.

use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, Feeder};
use serde_json::{Value, json};

/// Feeders looked at, at most (hostile specs).
const MAX_FEEDERS: usize = 20_000;
/// Words of a schedule row's description looked at, at most.
const MAX_WORDS: usize = 64;

/// The panel breaker a feeder is: its label (`LP2-11`, the panel and the breaker's first
/// number), and how that was found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Branch {
    pub label: String,
    pub panel: String,
    pub how: String,
}

/// Whether `to` is the tag of a load: no panel schedule of its own (nor a typical panel's copy,
/// `U-101` of schedule `U`), no feeder leaving it, and no distribution gear of that tag (a
/// disconnect alone in a branch circuit is still on it).
fn is_load(sp: &BuildingSpec, to: &str) -> bool {
    let up = to.trim().to_ascii_uppercase();
    if up.is_empty() {
        return false;
    }
    let scheduled = sp.mep.panel_schedules.iter().any(|p| {
        let p = p.panel.trim().to_ascii_uppercase();
        !p.is_empty() && (p == up || up.strip_prefix(&p).is_some_and(|x| x.starts_with('-')))
    });
    let feeds_on = sp.mep.feeders.iter().take(MAX_FEEDERS).any(|g| g.from.trim().eq_ignore_ascii_case(&up));
    let gear = sp
        .mep
        .equipment
        .iter()
        .any(|e| e.tag.trim().eq_ignore_ascii_case(&up) && super::gear::is_gear(e) && !e.kind.eq_ignore_ascii_case("disconnect"));
    !scheduled && !feeds_on && !gear
}

/// The words of a schedule row's description, upper case (`VEHICLE CHARGER VC-3` → `VEHICLE`, `CHARGER`,
/// `VC-3`).
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '/'))
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_uppercase)
        .take(MAX_WORDS)
        .collect()
}

/// The panel breaker feeder `f` is, when it is a branch circuit of its source panel (module docs).
pub(crate) fn branch_of(sp: &BuildingSpec, f: &Feeder) -> Option<Branch> {
    let (from, to) = (f.from.trim(), f.to.trim());
    if from.is_empty() || !is_load(sp, to) {
        return None;
    }
    let sched = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(from))?;
    let panel = sched.panel.trim().to_string();
    let row = |n: &str| sched.circuits.iter().find(|c| c.number.trim() == n.trim());
    let of_panel = |label: &str| -> Option<String> {
        let (p, nums) = super::printcond::parse_circuit(label)?;
        let first = nums.split(',').next()?.trim().to_string();
        (p.eq_ignore_ascii_case(&panel) && row(&first).is_some()).then_some(first)
    };
    let made = |n: String, how: String| Branch { label: format!("{panel}-{n}"), panel: panel.clone(), how };
    // The load's own circuit, as its element carries it.
    for e in sp.mep.equipment.iter().filter(|e| e.tag.trim().eq_ignore_ascii_case(to)) {
        let circuit = e.properties.iter().find(|(k, _)| k.eq_ignore_ascii_case(key::CIRCUIT)).map(|(_, v)| v.as_str()).unwrap_or_default();
        if let Some(n) = circuit.split([',', ';']).find_map(|c| of_panel(c.trim())) {
            return Some(made(n, format!("{to}'s circuit {}", circuit.trim())));
        }
    }
    // The feeder's tag is a circuit of its panel.
    if let Some(n) = of_panel(&f.tag) {
        return Some(made(n, format!("its tag {} is a circuit of panel {panel}", f.tag.trim())));
    }
    // The panel's row naming the load (a row whose wire column names a feeder is that feeder's).
    let up = to.to_ascii_uppercase();
    sched
        .circuits
        .iter()
        .find(|c| !c.wire.trim().to_ascii_uppercase().starts_with("FEEDER") && words(&c.description).contains(&up))
        .map(|c| made(c.number.trim().to_string(), format!("panel {panel}'s circuit {} names {to}", c.number.trim())))
}

/// The ground table's size for a `trip` amp breaker (NEC Table 250.122), bare (`10`).
fn ground_for(trip: f64) -> Option<String> {
    super::onelinegear::rules().egc_table.iter().find(|(max, _)| trip <= *max + 1e-9).map(|(_, g)| g.trim_start_matches('#').to_string())
}

/// A conductor size as the tables key it (`#6` → `6`, `1/0`).
fn bare(size: &str) -> String {
    size.trim().trim_start_matches('#').trim().to_string()
}

/// Whether size `a` is smaller than `b` (by area; a size not read is smaller).
fn smaller(a: &str, b: &str) -> bool {
    match (super::gear::cmil(a), super::gear::cmil(b)) {
        (Some(x), Some(y)) => x < y,
        (None, Some(_)) => true,
        _ => false,
    }
}

/// The makeup of `f` as the field reads it (`3#8 + 1#10G`).
fn makeup(f: &Feeder) -> String {
    let mut parts = vec![format!("{}#{}", f.phases, bare(&f.size))];
    if f.neutrals > 0 {
        let n = if f.neutral_size.trim().is_empty() { bare(&f.size) } else { bare(&f.neutral_size) };
        parts.push(format!("{}#{n}N", f.neutrals));
    }
    if f.grounds > 0 && !f.ground_size.trim().is_empty() {
        parts.push(format!("{}#{}G", f.grounds, bare(&f.ground_size)));
    }
    let sets = if f.sets > 1 { format!("{} sets of ", f.sets) } else { String::new() };
    format!("{sets}{}", parts.join(" + "))
}

/// Whether the load `to` stands on the site (site work's equipment, outside the building).
fn on_site(sp: &BuildingSpec, to: &str) -> bool {
    sp.mep.equipment.iter().any(|e| e.tag.trim().eq_ignore_ascii_case(to.trim()) && super::utilityxfmr::is_site(e))
}

/// Each feeder that is a branch circuit of its panel sized as one (module docs): one line per
/// such feeder (its circuit, kept or corrected, the design and built makeups, why).
pub(crate) fn correct(sp: &mut BuildingSpec) -> Vec<Value> {
    let r = super::ugcircuit::rules();
    let rl = super::conduitroute::rules();
    let found: Vec<(usize, Branch)> =
        sp.mep.feeders.iter().enumerate().take(MAX_FEEDERS).filter_map(|(i, f)| branch_of(sp, f).map(|b| (i, b))).collect();
    let mut out = Vec::new();
    for (i, b) in found {
        let Some(brk) = super::ugcircuit::breakers(sp, &b.label).into_iter().next() else { continue };
        let Some(f) = sp.mep.feeders.get(i) else { continue };
        let site = on_site(sp, &f.to);
        // The least conductor its breaker allows, the schedule's wire where it prints a larger.
        let ccc = brk.poles + u32::from(brk.poles == 1);
        let smallest = rl.vdrop.sizes.first().cloned().unwrap_or_else(|| "14".into());
        let (least, least_why) = match brk.trip {
            Some(t) => super::conduitroute::size::breaker_minimum(&smallest, ccc, Some(t), rl).unwrap_or_else(|| (smallest.clone(), String::new())),
            None => (smallest.clone(), String::new()),
        };
        let (need, need_why) = match &brk.wire {
            Some(w) if !smaller(w, &least) => (w.clone(), format!("#{w}, the schedule's wire ({})", brk.source)),
            Some(w) => (
                least.clone(),
                format!("#{least} for its {:.0} A breaker, over the schedule's #{w} ({}; {least_why})", brk.trip.unwrap_or(0.0), brk.source),
            ),
            None => {
                (least.clone(), format!("#{least} for its {:.0} A breaker ({}; {least_why})", brk.trip.unwrap_or(rl.vdrop.breaker_a), brk.source))
            }
        };
        let ground_need = brk.trip.and_then(ground_for).map(|g| if smaller(&need, &g) { need.clone() } else { g });
        let short_phase = smaller(&f.size, &need);
        let short_ground = f.grounds == 0 || ground_need.as_ref().is_some_and(|g| smaller(&f.ground_size, g));
        let short_neutral = !f.neutral_size.trim().is_empty() && f.neutrals > 0 && smaller(&f.neutral_size, &need);
        let aerial = site && !(f.entry.eq_ignore_ascii_case("bottom") && f.from_entry.eq_ignore_ascii_case("bottom"));
        let mut row = json!({
            "feeder": format!("{} {}→{}", f.tag, f.from, f.to),
            key::CIRCUIT: b.label,
            "found_by": b.how,
            "breaker": brk.source,
            "needs": need_why,
            "source": r.branch_feeder_source,
        });
        if !(short_phase || short_ground || short_neutral || aerial) {
            row["kept"] = json!(makeup(f));
            out.push(row);
            continue;
        }
        let design = makeup(f);
        let design_entries = format!("{}/{}", if f.from_entry.is_empty() { "top" } else { f.from_entry.as_str() }, f.entry);
        let Some(f) = sp.mep.feeders.get_mut(i) else { continue };
        let mut why: Vec<String> = Vec::new();
        if short_phase {
            why.push(format!("its conductors #{} under {need_why}", bare(&f.size)));
            f.size.clone_from(&need);
        }
        if short_neutral {
            f.neutral_size.clone_from(&need);
        }
        if short_ground && let Some(g) = &ground_need {
            why.push(format!("ground #{} under #{g} for its {:.0} A breaker (NEC Table 250.122)", bare(&f.ground_size), brk.trip.unwrap_or(0.0)));
            f.ground_size.clone_from(g);
            f.grounds = f.grounds.max(1);
        }
        // The raceway by fill, never smaller than it was.
        let material =
            if site || f.entry.eq_ignore_ascii_case("bottom") { r.material.trim() } else { super::onelinegear::rules().code_conduit.trim() };
        let material = if material.is_empty() { "EMT" } else { material };
        let parts: Vec<(u32, String, bool)> = [
            (f.phases.saturating_add(f.neutrals), bare(&f.size), false),
            (f.grounds, bare(if f.ground_size.trim().is_empty() { &f.size } else { &f.ground_size }), true),
        ]
        .into_iter()
        .filter(|p| p.0 > 0)
        .collect();
        let was_in = if f.conduit_in.is_finite() && f.conduit_in > 0.0 { f.conduit_in } else { 0.0 };
        if let Some((t, _, _)) = super::conduitroute::fill_size(&parts, material, was_in.max(r.min_in), rl)
            && t > was_in + 1e-9
        {
            why.push(format!("its conduit {was_in}\" too small for them: {t}\" by fill ({})", rl.fill.source));
            f.conduit_in = t;
        }
        if aerial {
            why.push(format!("its route out of the building: {design_entries} entries, now bottom/bottom ({})", r.site_bottom_source));
            f.entry = "bottom".into();
            f.from_entry = "bottom".into();
        }
        let built = makeup(f);
        f.source = format!(
            "{}; corrected as branch circuit {} ({}): design {design}, built {built}: {} ({})",
            f.source,
            b.label,
            b.how,
            why.join("; "),
            r.branch_feeder_source
        )
        .trim_start_matches("; ")
        .to_string();
        row["design"] = json!(design);
        row["built"] = json!(built);
        row["corrected"] = json!(why);
        out.push(row);
    }
    out
}

/// Each feeder's branch circuit label by its index (the feeders that are branch circuits only).
pub(crate) fn labels(sp: &BuildingSpec) -> std::collections::HashMap<usize, Branch> {
    sp.mep.feeders.iter().enumerate().take(MAX_FEEDERS).filter_map(|(i, f)| branch_of(sp, f).map(|b| (i, b))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::{MepEquipment, PanelCircuit, PanelSchedule};

    fn circuit(n: &str, desc: &str, breaker: &str, poles: u32, wire: &str) -> PanelCircuit {
        PanelCircuit { number: n.into(), description: desc.into(), breaker: breaker.into(), poles, wire: wire.into(), ..PanelCircuit::default() }
    }

    fn equipment(tag: &str, kind: &str, site: bool, circuit: &str) -> MepEquipment {
        let mut e = MepEquipment { tag: tag.into(), kind: kind.into(), level: "Level 1".into(), ..MepEquipment::default() };
        if site {
            e.sources.insert(super::super::utilityxfmr::SITE_SOURCE.into(), "outside the building".into());
        }
        if !circuit.is_empty() {
            e.properties.insert("CIRCUIT".into(), circuit.into());
        }
        e
    }

    /// Made-up panel PQ (120/208 V): a 60 A two-pole charger row printing #6, a 40 A sign row
    /// printing #12 (under its breaker), a 20 A pole row printing #8 for the voltage drop, and a
    /// feeder row to panel PR.
    fn spec() -> BuildingSpec {
        let mut sp = BuildingSpec::default();
        sp.mep.panel_schedules = vec![
            PanelSchedule {
                panel: "PQ".into(),
                circuits: vec![
                    circuit("31", "VEHICLE CHARGER VC-3", "60/2", 2, "6"),
                    circuit("35", "PYLON SIGN", "40/1", 1, "12"),
                    circuit("37", "POLE LIGHTS", "20/1", 1, "8"),
                    circuit("39", "PANEL PR", "100/3", 3, "FEEDER F9"),
                ],
                ..PanelSchedule::default()
            },
            PanelSchedule { panel: "PR".into(), ..PanelSchedule::default() },
        ];
        sp.mep.equipment = vec![
            equipment("PQ", "panel", false, ""),
            equipment("PR", "panel", false, ""),
            equipment("VC-3", "ev_charger", true, ""),
            equipment("SG-1", "sign", true, "PQ-35"),
            equipment("PL-2", "pole", true, ""),
        ];
        let feeder = |tag: &str, to: &str, size: &str, ground: &str| Feeder {
            tag: tag.into(),
            from: "PQ".into(),
            to: to.into(),
            phases: 2,
            neutrals: 1,
            size: size.into(),
            ground_size: ground.into(),
            conduit_in: 0.75,
            source: "one-line E-9".into(),
            ..Feeder::default()
        };
        sp.mep.feeders = vec![
            // Found by the row naming the load; sized by the load's rating, under the row's #6.
            feeder("PQ-VC-3", "VC-3", "8", "10"),
            // Found by the load's own circuit; the row's #12 is under the 40 A breaker.
            feeder("XX", "SG-1", "12", "12"),
            // Found by its tag; the row's #8 (voltage drop) over the code size #10.
            feeder("PQ-37", "PL-2", "10", "10"),
            // Panel to panel: a feeder, never a branch circuit.
            Feeder { tag: "F9".into(), from: "PQ".into(), to: "PR".into(), size: "3".into(), ground_size: "8".into(), ..Feeder::default() },
        ];
        sp
    }

    #[test]
    fn a_circuit_to_a_load_is_its_panels_branch_circuit_found_three_ways() {
        let sp = spec();
        let got: Vec<Option<String>> = sp.mep.feeders.iter().map(|f| branch_of(&sp, f).map(|b| b.label)).collect();
        assert_eq!(got, vec![Some("PQ-31".to_string()), Some("PQ-35".to_string()), Some("PQ-37".to_string()), None]);
        // A load fed on to another (a disconnect ahead of a unit) is gear, not a load.
        let mut on = spec();
        on.mep.feeders.push(Feeder { tag: "X1".into(), from: "VC-3".into(), to: "Z".into(), ..Feeder::default() });
        assert!(branch_of(&on, &on.mep.feeders[0].clone()).is_none());
    }

    #[test]
    fn a_branch_feeder_takes_the_schedules_wire_and_its_breakers_least_with_the_design_beside_it() {
        let mut sp = spec();
        let rows = correct(&mut sp);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        let f = &sp.mep.feeders;
        // The charger: #6 as printed (60 A two-pole), #10 ground, below grade to the site.
        assert_eq!((f[0].size.as_str(), f[0].ground_size.as_str()), ("6", "10"), "{:?}", f[0]);
        assert_eq!((f[0].from_entry.as_str(), f[0].entry.as_str()), ("bottom", "bottom"));
        assert!(f[0].source.contains("design 2#8 + 1#8N + 1#10G") && f[0].source.contains("PQ-31"), "{}", f[0].source);
        assert!(f[0].conduit_in >= 0.75);
        // The sign: the printed #12 is under its 40 A breaker: #8, ground #10.
        assert!(!smaller(&f[1].size, "8") && f[1].ground_size == "10", "{:?}", f[1]);
        // The poles: the schedule's #8 over the one-line's #10.
        assert_eq!(f[2].size, "8", "{:?}", f[2]);
        // The panel feeder is the feeder schedule's.
        assert_eq!((f[3].size.as_str(), f[3].source.as_str()), ("3", ""));
        // Each row says the circuit, the design and the built makeup.
        assert!(rows.iter().all(|r| r["design"].is_string() && r["built"].is_string() && r["circuit"].is_string()), "{rows:#?}");
        // A second pass changes nothing more.
        let again = correct(&mut sp);
        assert!(again.iter().all(|r| r.get("kept").is_some()), "{again:#?}");
    }

    #[test]
    fn a_branch_feeder_the_documents_size_larger_is_kept() {
        let mut sp = spec();
        sp.mep.feeders[0].size = "4".into();
        sp.mep.feeders[0].ground_size = "8".into();
        sp.mep.feeders.truncate(1);
        let rows = correct(&mut sp);
        assert_eq!(rows.len(), 1);
        // Larger than needed: its conductors kept, only its route out of the building corrected.
        assert_eq!((sp.mep.feeders[0].size.as_str(), sp.mep.feeders[0].ground_size.as_str()), ("4", "8"));
        assert_eq!(sp.mep.feeders[0].entry, "bottom");
        // In the building, a larger feeder is kept as it is.
        let mut inside = spec();
        inside.mep.equipment[2].sources.clear();
        inside.mep.feeders[0].size = "4".into();
        inside.mep.feeders[0].ground_size = "8".into();
        inside.mep.feeders.truncate(1);
        let rows = correct(&mut inside);
        assert!(rows[0].get("kept").is_some() && inside.mep.feeders[0].source == "one-line E-9", "{rows:#?}");
    }
}
