//! Site loads (Q6677): a load standing on the site (outside the building, at grade: a pole's or a
//! sign's connection, a site luminaire) is carried by its site or underground raceway, never by
//! building branch raceway laid out across the site.
//!
//! - [`split`]: the devices of the slab level that stand more than the rules' distance outside its
//!   footprint (its floors and shell, [`super::super::propfill::Footprints`]) are taken out of the
//!   branch routing.
//! - [`feed`]: each such load's circuit is carried by the buried run already there for it (a run
//!   whose id names the circuit, [`super::super::ugcircuit::carrying_run`], or a buried conduit
//!   reaching the load); with none, a buried run is proposed out of its panel under the slab, on
//!   below grade at the cover NEC 300.5 asks to the load, stubbed up at both ends (inferred, its
//!   basis the rules'), never an aerial run. A circuit's loads are reached by one path.
//! - [`outside_branch`]: the check: the routed branch runs that reach out of the building.
//!
//! The distances are rules data (`conduitroute.json` `site`), the cover, the stub-ups and the
//! least raceway the site work's and the underground plan's rules.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet};

use cadaddy_doc::Drawing;
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{BuildingSpec, Made, MepRun};
use serde_json::{Value, json};

use super::{Dev, GearEl, RouteRules};

/// What a proposed site run's source starts with: the router's own, replaced by every routing.
pub(crate) const PROPOSAL_SOURCE: &str = "route site circuit ";
/// Site loads looked at, at most.
const MAX_LOADS: usize = 2_000;
/// Rows listed in the report, at most.
const MAX_LISTED: usize = 200;

/// The rules' numbers (`conduitroute.json` `site`).
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct SiteRules {
    /// A load farther than this outside the building's footprint (feet) stands on the site.
    pub beyond_ft: f64,
    /// A buried conduit this near a load (feet) reaches it.
    pub reach_ft: f64,
    /// A routed branch piece no farther than this outside the building's footprint (feet: a wall
    /// thickness and a box) is the building's; farther out, it is out across the site.
    pub wall_ft: f64,
    pub source: String,
}

/// Whether a run is a site run the routing proposed (every routing proposes its own again).
pub(crate) fn is_proposal(r: &MepRun) -> bool {
    r.system == super::super::ugplan::E_UG && r.source_sheet.starts_with(PROPOSAL_SOURCE)
}

/// A device standing on the site, and how far outside the building's footprint (feet).
pub(super) struct SiteLoad {
    pub dev: Dev,
    pub outside_ft: f64,
}

/// The devices of the slab level more than the rules' distance outside its footprint, taken out
/// of `devs` (their order kept). None when the level has no footprint: nothing is judged then.
pub(super) fn split(d: &Drawing, sp: &BuildingSpec, devs: &mut Vec<Dev>, rl: &RouteRules, upf: f64) -> Vec<SiteLoad> {
    let Some(slab) = super::super::ugplan::slab_level(sp) else { return Vec::new() };
    let fps = super::super::propfill::Footprints::of(d, sp);
    if !fps.has(&slab) {
        return Vec::new();
    }
    let beyond = rl.site.beyond_ft.max(0.0) * upf;
    let mut out = Vec::new();
    let mut keep = Vec::with_capacity(devs.len());
    for dv in devs.drain(..) {
        let off = if super::same_level(&dv.level, &slab) && out.len() < MAX_LOADS { fps.outside(&slab, dv.at) } else { None };
        match off {
            Some(o) if o.is_finite() && o > beyond => out.push(SiteLoad { dev: dv, outside_ft: o / upf }),
            _ => keep.push(dv),
        }
    }
    *devs = keep;
    out
}

/// The site loads' raceway: each circuit carried by its buried run, or one proposed below grade.
pub(super) struct Fed {
    pub runs: Vec<MepRun>,
    pub report: Value,
    /// The circuits (level and label, lower and upper case) whose loads are all the site's: not
    /// routed through the building, and no question for want of a device.
    pub circuits: BTreeSet<(String, String)>,
}

/// The point of `pts` (a path) nearest `p`, and how far.
fn nearest_on(pts: &[[f64; 2]], p: Vec2) -> f64 {
    let v = |q: &[f64; 2]| Vec2::new(q[0], q[1]);
    match pts {
        [] => f64::INFINITY,
        [a] => v(a).dist(p),
        _ => pts.windows(2).filter_map(|w| Some(super::seg_dist(p, v(w.first()?), v(w.get(1)?)))).fold(f64::INFINITY, f64::min),
    }
}

/// The buried conduit already there for a load: a run whose id names its circuit, else one on the
/// slab level below grade reaching it (`reach`, drawing units). Its id.
fn carried<'a>(sp: &'a BuildingSpec, slab: &str, label: &str, at: Vec2, reach: f64) -> Option<&'a str> {
    if let Some(id) = super::super::ugcircuit::carrying_run(sp, label, &is_proposal) {
        return Some(id);
    }
    let ug = |r: &MepRun| super::super::ugplan::ug_system(&r.system) || super::super::ugplan::below_slab(sp, r);
    sp.mep
        .runs
        .iter()
        .take(super::MAX_RUNS)
        .filter(|r| super::same_level(&r.level, slab) && ug(r) && !is_proposal(r) && !super::super::ugplan::is_feeder_run(r))
        .find(|r| nearest_on(&r.points, at) <= reach)
        .map(|r| r.id.as_str())
}

/// Each site load's circuit fed (see the module docs). `gear`: the router's gear (a panel's place
/// on its plan); `min`: the specification's least raceway.
pub(super) fn feed(sp: &BuildingSpec, loads: &[SiteLoad], gear: &[GearEl], rl: &RouteRules, upf: f64, min: Option<(f64, String)>) -> Fed {
    let site = super::super::sitework::rules();
    let ug = super::super::ugplan::rules();
    let mut fed = Fed { runs: Vec::new(), report: Value::Null, circuits: BTreeSet::new() };
    let Some(slab) = super::super::ugplan::slab_level(sp) else { return fed };
    // Each circuit's loads (a load with no circuit is listed, not fed).
    let mut by_circuit: BTreeMap<String, Vec<&SiteLoad>> = BTreeMap::new();
    let mut no_circuit = 0usize;
    for l in loads {
        let label = l.dev.circuit.trim().to_ascii_uppercase();
        if label.is_empty() {
            no_circuit += 1;
        } else {
            by_circuit.entry(label).or_default().push(l);
        }
    }
    let reach = rl.site.reach_ft.max(0.0) * upf;
    let floor = sp.level(&slab).map_or(0.0, |l| l.elevation_ft * upf);
    let under = ug.depths.conduit_under_slab_ft.max(0.0);
    let outline = super::super::ugplan::slab_box(sp, &slab);
    let mut rows: Vec<Value> = Vec::new();
    let (mut carried_n, mut proposed_n, mut proposed_ft, mut unfed) = (0usize, 0usize, 0.0f64, 0usize);
    for (label, ls) in &by_circuit {
        fed.circuits.insert((slab.to_ascii_lowercase(), label.clone()));
        let row = |by: &str, extra: Value| {
            let mut v = json!({
                key::CIRCUIT: label, key::LEVEL: slab, "loads": ls.len(),
                "kinds": ls.iter().map(|l| l.dev.kind.clone()).collect::<BTreeSet<_>>(),
                "outside_ft": ls.iter().map(|l| (l.outside_ft * 10.0).round() / 10.0).fold(0.0, f64::max),
                "by": by,
            });
            if let (Some(o), Value::Object(m)) = (v.as_object_mut(), extra) {
                o.extend(m);
            }
            v
        };
        // Its own buried run (by its circuit), else a buried conduit at each load.
        let by_label = super::super::ugcircuit::carrying_run(sp, label, &is_proposal);
        let at_each: Vec<Option<&str>> = ls.iter().map(|l| carried(sp, &slab, label, l.dev.at, reach)).collect();
        if let Some(id) = by_label.or_else(|| at_each.iter().all(Option::is_some).then(|| at_each.first().copied().flatten()).flatten()) {
            carried_n += 1;
            if rows.len() < MAX_LISTED {
                rows.push(row("its buried run", json!({"run": id})));
            }
            continue;
        }
        // Proposed: out of its panel under the slab to the outline nearest the first load, on
        // below grade to each load in turn (the nearest one reached next).
        let panel = super::super::printcond::parse_circuit(label).map(|(p, _)| p).unwrap_or_default();
        let pg = gear.iter().find(|g| super::same_level(&g.level, &slab) && g.tag.trim().eq_ignore_ascii_case(&panel));
        let (Some(g), Some(b)) = (pg, outline) else {
            unfed += 1;
            if rows.len() < MAX_LISTED {
                let why = if outline.is_none() { "no building outline on the slab level" } else { "its panel is not on the slab level in the model" };
                rows.push(row("not fed", json!({"why": format!("{why}: the buried run to it is not proposed; the engineer locates it")})));
            }
            continue;
        };
        let pc = [(g.lo.x + g.hi.x) / 2.0, (g.lo.y + g.hi.y) / 2.0];
        let mut order: Vec<&SiteLoad> = ls.clone();
        let first_at = |l: &SiteLoad| Vec2::new(pc[0], pc[1]).dist(l.dev.at);
        order.sort_by(|a, c| first_at(a).total_cmp(&first_at(c)));
        let Some(first) = order.first() else { continue };
        let (edge, n) = super::super::ugplan::nearest_edge(b, [first.dev.at.x, first.dev.at.y]);
        let corner = if n[0].abs() > 0.5 { [edge[0], pc[1]] } else { [pc[0], edge[1]] };
        let mut inside = vec![pc, corner, edge];
        inside.dedup_by(|a, c| (a[0] - c[0]).hypot(a[1] - c[1]) < 1e-6);
        let mut pts = inside.clone();
        pts.push([first.dev.at.x, first.dev.at.y]);
        // The rest: each from the nearest point reached so far, straight in its trench.
        let mut more: Vec<Vec<[f64; 2]>> = Vec::new();
        let mut reached: Vec<[f64; 2]> = vec![[first.dev.at.x, first.dev.at.y]];
        for l in order.iter().skip(1) {
            let p = [l.dev.at.x, l.dev.at.y];
            let from =
                reached.iter().copied().min_by(|a, c| (a[0] - p[0]).hypot(a[1] - p[1]).total_cmp(&(c[0] - p[0]).hypot(c[1] - p[1]))).unwrap_or(p);
            more.push(vec![from, p]);
            reached.push(p);
        }
        let len = |p: &[[f64; 2]]| p.windows(2).filter_map(|w| Some((w.first()?[0] - w.get(1)?[0]).hypot(w.first()?[1] - w.get(1)?[1]))).sum::<f64>();
        let length_ft = (len(&pts) + more.iter().map(|p| len(p)).sum::<f64>()) / upf;
        let (size, size_from) = match super::super::ugcircuit::size(sp, label, length_ft, min.clone()) {
            Some(sz) => (sz.size_in, sz.size_source),
            None => (site.branch_conduit_in, format!("rule: {}", site.branch_conduit_source)),
        };
        let size = if size.is_finite() && size > 0.0 { size } else { 1.0 };
        let cover = -(site.cover_in.max(0.0) + size) / 12.0;
        let below = -(under + size / 12.0);
        let why = format!(
            "proposed: circuit {label} feeds {} on the site (outside the building, at grade) with no buried run drawn to it: run below grade out of panel {} under the slab, on at {} in cover to {} ({}; {}; {}); never an aerial run",
            if ls.len() == 1 { "a load" } else { "its loads" },
            g.tag,
            super::super::sitework::ft(site.cover_in),
            if ls.len() == 1 { "it" } else { "each in turn" },
            rl.site.source,
            site.cover_source,
            ug.depths.conduit_source
        );
        let src = format!("{PROPOSAL_SOURCE}{label}");
        let mut made: Vec<MepRun> = Vec::new();
        let mut flat = super::super::printcond::run(super::super::ugplan::E_UG, &slab, &src, pts.clone(), size, below);
        let segs = pts.len().saturating_sub(1);
        // Under the slab inside the building, at its cover past the outline.
        flat.bottoms_ft = (0..segs).map(|i| if i + 1 >= inside.len() { cover } else { below }).collect();
        made.push(flat);
        for p in &more {
            made.push(super::super::printcond::run(super::super::ugplan::E_UG, &slab, &src, p.clone(), size, cover));
        }
        // Up into the panel's bottom, and up into each load's base or box.
        let panel_bottom = ((g.lo.z - floor) / upf).max(ug.stubup.conduit_top_ft);
        let mut up = super::super::printcond::run(super::super::ugplan::E_UG, &slab, &src, vec![pc], size, below);
        up.top_ft = Some(panel_bottom);
        made.push(up);
        for p in &reached {
            let mut s = super::super::printcond::run(super::super::ugplan::E_UG, &slab, &src, vec![*p], size, cover);
            s.top_ft = Some(site.stub_top_ft);
            made.push(s);
        }
        let mut ft = 0.0;
        for (k, r) in made.iter_mut().enumerate() {
            r.id = super::super::ugcircuit::run_id(&slab, label, format!("route.{k}"));
            r.size_source.clone_from(&size_from);
            r.height_source = "proposed".into();
            super::super::provenance::set_run(r, Made::Inferred, why.clone());
            let rise = match (r.top_ft, r.bottoms_ft.first()) {
                (Some(t), Some(b)) if t.is_finite() && b.is_finite() => (t - b).abs(),
                _ => 0.0,
            };
            ft += len(&r.points) / upf + rise;
        }
        proposed_n += 1;
        proposed_ft += ft;
        if rows.len() < MAX_LISTED {
            rows.push(row(
                "proposed below grade",
                json!({key::PANEL: g.tag, "length_ft": (ft * 10.0).round() / 10.0, "size_in": size, "basis": why}),
            ));
        }
        fed.runs.extend(made);
    }
    fed.report = json!({
        "loads": loads.len(),
        "circuits": by_circuit.len(),
        "carried": carried_n,
        "proposed": proposed_n,
        "proposed_ft": (proposed_ft * 10.0).round() / 10.0,
        "not_fed": unfed,
        "no_circuit": no_circuit,
        "items": rows,
        "source": rl.site.source,
    });
    fed
}

/// The routed branch runs (`system`) that reach more than a wall thickness (the rules'
/// `wall_ft`) outside their level's footprint: how many, and the farthest listed (id, feet out).
pub(super) fn outside_branch(d: &Drawing, sp: &BuildingSpec, runs: &[MepRun], system: &str, rl: &RouteRules, upf: f64) -> Value {
    let fps = super::super::propfill::Footprints::of(d, sp);
    let beyond = rl.site.wall_ft.max(0.0) * upf;
    let mut far: Vec<(f64, &str)> = runs
        .iter()
        .filter(|r| r.system == system && fps.has(&r.level))
        .filter_map(|r| {
            let o = r.points.iter().filter_map(|p| fps.outside(&r.level, Vec2::new(p[0], p[1]))).fold(0.0, f64::max);
            (o.is_finite() && o > beyond).then_some((o / upf, r.id.as_str()))
        })
        .collect();
    far.sort_by(|a, b| b.0.total_cmp(&a.0));
    json!({
        "runs": far.len(),
        "beyond_ft": rl.site.wall_ft,
        "farthest": far.iter().take(20).map(|(o, id)| json!({"run": id, "outside_ft": (o * 10.0).round() / 10.0})).collect::<Vec<_>>(),
    })
}
