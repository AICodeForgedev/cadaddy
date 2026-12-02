//! The fill-in pass (Q6216; owner 11-05: the field built the building already: what the drawings
//! leave out it settles from the code and trade practice). After the documents' work is in the
//! spec, each object with no drawn connection is connected the way the field connects it, by the
//! trade practice rules (`tradepractice.json`), every run laid in marked inferred with its rule as
//! its basis ([`super::provenance`]), never drawn:
//! - a plumbing fixture's waste and vent (`P-BRANCH-WASTE`, `P-BRANCH-VENT`) where no drain or
//!   vent line of its floor is in reach (its water: [`super::waterfill`], `P-BRANCH-WATER`);
//! - an air terminal's branch duct (`M-BRANCH-DUCT`) where no duct of its system reaches it;
//! - a power device's circuit and homerun (`E-UNCIRCUITED`: in the conduit routing).
//!
//! Each run is laid by [`super::waterfill::infer`]: off the nearest run of its system at right
//! angles, the run carried on past its end, off a riser along one axis then the other.
//!
//! [`connections`] is the one measure of what is connected, per trade: fixtures to their lines,
//! devices to a panel, terminals to a duct.

use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use cadaddy_doc::props::{self, Prop};
use cadaddy_doc::{Drawing, Handle};
use cadaddy_walk3d::{BuildingSpec, MepKind, MepRun};
use serde_json::{Value, json};

use super::provenance::PracticeRule;
use super::waterfill::{FillRules, Need};

/// Most fixtures, terminals and runs looked at per floor (hostile models).
const MAX_ITEMS: usize = 20_000;
/// Most elements the connection measure walks.
const MAX_ELEMENTS: usize = 3_000_000;
/// Most unconnected items listed by name.
const MAX_LISTED: usize = 40;

/// A plumbing fixture as the fill-in sees it: its point, its tag, the words of its schedule row
/// and the lines it takes.
#[derive(Clone, Debug)]
pub(crate) struct FixtureAt {
    pub at: [f64; 2],
    pub what: String,
    pub words: String,
    pub lines: Vec<String>,
    /// Its drainage branch sizes its documents give (schedule row, rough-in table), by system,
    /// with their source ([`FillRules::doc_sizes_of`]): they size its branch before the rule's.
    pub sizes: BTreeMap<String, (f64, String)>,
    /// `at` is its drain connection ([`super::fixturefit::drain_at`]: a tub's drain end), not
    /// only its point: a drain line joins it only within the rule's `join_at_drain_ft` of it.
    pub at_drain: bool,
}

/// What one system's fill-in on one floor laid in.
#[derive(Debug, Default)]
pub(crate) struct Filled {
    pub needs: usize,
    pub served: usize,
    pub runs: Vec<MepRun>,
    pub unserved: Vec<String>,
    /// Return grilles no return duct of their floor reaches: they return through the ceiling
    /// plenum (`M-RETURN-PLENUM`), nothing laid.
    pub plenum: Vec<String>,
}

impl Filled {
    pub(crate) fn feet(&self, upf: f64) -> f64 {
        let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
        self.runs.iter().map(|r| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>()).sum::<f64>() / upf
    }
}

/// The waterfill rules for laying `rule`'s runs of system `sys`.
fn fill_rules(rule: &PracticeRule, sys: &str) -> FillRules {
    let mut ru = super::waterfill::rules();
    ru.water = vec![sys.to_string()];
    ru.fixture_lines = vec![sys.to_string()];
    ru.branch_basis = rule.basis_for("");
    if rule.default_size_in > 0.0 {
        ru.branch_size_in = rule.default_size_in;
    }
    if rule.reach_ft > 0.0 {
        ru.reach_ft = rule.reach_ft;
    }
    ru
}

/// Whether a run of `sys` (or, `also`, a riser of one of those systems: a vent's stack vent) is
/// within `d` of `p`.
fn reached(runs: &[&MepRun], sys: &str, also: &[String], p: [f64; 2], d: f64) -> bool {
    runs.iter().filter(|r| r.system == sys || (r.top_ft.is_some() && also.contains(&r.system))).any(|r| match r.points.as_slice() {
        [q] => (q[0] - p[0]).hypot(q[1] - p[1]) <= d,
        pts => pts.windows(2).any(|w| super::waterfill::to_segment(p, w[0], w[1]).0 <= d),
    })
}

/// Each line of `rule`'s systems a floor's fixtures take with nothing of theirs within the rule's
/// connect reach (a fixture at its known drain connection: its `join_at_drain_ft`; a vent: nor a
/// riser of `stack_vents`, the waste stack it is vented through), laid
/// in from the floor's runs of that system (`floor_runs`) by the rule: a branch the fixture's size
/// by its schedule words, marked inferred with the rule's basis. Per system.
pub(crate) fn fixture_lines(
    level: &str,
    floor_runs: &[&MepRun],
    fixtures: &[FixtureAt],
    rule: &PracticeRule,
    stack_vents: &[String],
    upf: f64,
) -> BTreeMap<String, Filled> {
    let mut out = BTreeMap::new();
    if !(upf.is_finite() && upf > 0.0) {
        return out;
    }
    let reach = rule.connect_reach_ft.max(0.0) * upf;
    // A fixture whose drain connection is known is joined only by a line that comes to it (a
    // drain line a few feet off is not its arm, Q6757); one known by its point alone, within the
    // connect reach (its point is only about where it is).
    let at_drain = super::provenance::rule_data(&rule.id)
        .get("join_at_drain_ft")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(reach, |v| (v * upf).min(reach));
    for sys in &rule.systems {
        let needs: Vec<Need> = fixtures
            .iter()
            .take(MAX_ITEMS)
            .filter(|f| f.lines.iter().any(|l| l == sys))
            .filter(|f| !reached(floor_runs, sys, stack_vents, f.at, if f.at_drain { at_drain } else { reach }))
            .map(|f| Need {
                system: sys.clone(),
                pts: vec![f.at],
                what: format!("fixture {}", f.what),
                size_in: f.sizes.get(sys).map_or_else(|| rule.size_for(&f.words), |z| z.0),
                segs: Vec::new(),
                size_basis: f.sizes.get(sys).map_or_else(|| rule.id.clone(), |z| z.1.clone()),
                drawn: true,
                exact: f.at_drain,
            })
            .collect();
        if needs.is_empty() {
            continue;
        }
        let n = needs.len();
        let mains: Vec<&MepRun> = floor_runs.iter().copied().filter(|r| r.system == *sys).take(MAX_ITEMS).collect();
        let ru = fill_rules(rule, sys);
        let inf = super::waterfill::infer(level, &mains, floor_runs, needs, upf, &ru);
        out.insert(sys.clone(), Filled { needs: n, served: inf.served, runs: inf.runs, unserved: inf.unserved, plenum: Vec::new() });
    }
    out
}

/// The plumbing fixtures the model builds, each its level, its mark and its plan point (drawing
/// units): the spec's fixture tags (the read ones and any set by a rule, such as the copies laid
/// into the rooms of their type), then each read fixture (`read`) no tag of its level stands
/// within a foot of. A mark-less tag goes by its fixture name.
pub(crate) fn built_fixtures(sp: &BuildingSpec, read: &[super::readers::ReadDevice]) -> Vec<(String, String, [f64; 2])> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let field = |t: &cadaddy_walk3d::tags::ElementTag, k: &str| t.fields.get(k).map(|f| f.value.trim().to_string()).filter(|v| !v.is_empty());
    let mut out: Vec<(String, String, [f64; 2])> = sp
        .tags
        .iter()
        .filter(|t| t.kind.replace('_', " ").eq_ignore_ascii_case("plumbing fixture") && t.at_ft.iter().all(|v| v.is_finite()))
        .take(MAX_ITEMS * 5)
        .map(|t| {
            let mark = field(t, "type").or_else(|| field(t, "fixture")).or_else(|| field(t, key::DEVICE_TYPE)).unwrap_or_default();
            (t.level.clone(), mark, [t.at_ft[0] * upf, t.at_ft[1] * upf])
        })
        .collect();
    let n_tags = out.len();
    for d in read.iter().filter(|d| d.kind == Kind::PlumbingFixtureWords).take(MAX_ITEMS * 5) {
        let standing =
            out.iter().take(n_tags).any(|(l, _, p)| super::guided::same_storey(l, &d.level) && (p[0] - d.at[0]).hypot(p[1] - d.at[1]) <= upf);
        if !standing {
            out.push((d.level.clone(), d.tag.clone(), d.at));
        }
    }
    out
}

/// Whether a terminal is an air terminal (a sprinkler head is fire protection's).
fn air_terminal(kind: &str) -> bool {
    !kind.to_ascii_lowercase().contains("sprinkler")
}

/// The duct systems of the spec.
fn duct_systems(sp: &BuildingSpec) -> Vec<&str> {
    sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct).map(|s| s.name.as_str()).collect()
}

/// Whether a terminal returns air (its kind says so, or its system is a return duct system): one
/// no return duct reaches returns through the ceiling plenum.
fn returns_air(sp: &BuildingSpec, kind: &str, system: &str) -> bool {
    kind.to_ascii_lowercase().contains("return")
        || sp.mep.systems.iter().any(|y| y.name == system && y.duct_type == Some(cadaddy_walk3d::DuctType::Return))
}

/// The duct systems that say no air of their own (`M-DUCT`: a duct the reader found no system
/// for): their drawn ducts may be any terminal's.
fn untyped_ducts(sp: &BuildingSpec) -> Vec<&str> {
    sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct && s.duct_type.is_none()).map(|s| s.name.as_str()).collect()
}

/// Whether a run was laid in by a rule (inferred), not drawn or derived from a document.
fn inferred_run(r: &MepRun) -> bool {
    super::provenance::made_of_run(r) == cadaddy_walk3d::Made::Inferred
}

/// The ducts of `level` (`same_floor`) a terminal of system `sys` may be connected from, each as
/// a run of `sys`: its system's, and the drawn ones of a duct system that says no air of its own
/// (`untyped`). `all`: every duct of the floor, whatever it carries (what no inferred duct may run
/// along, Q6882).
fn floor_ducts(
    sp: &BuildingSpec,
    sys: &str,
    level: &str,
    untyped: &[&str],
    ducts: &[&str],
    all: bool,
    same_floor: &dyn Fn(&str, &str) -> bool,
) -> Vec<MepRun> {
    sp.mep
        .runs
        .iter()
        .filter(|r| {
            r.system == sys
                || (untyped.contains(&r.system.as_str()) && !inferred_run(r))
                || (all && ducts.contains(&r.system.as_str()) && !inferred_run(r))
        })
        .filter(|r| same_floor(&r.level, level))
        .take(MAX_ITEMS)
        .map(|r| {
            let mut c = r.clone();
            c.system = sys.to_string();
            c
        })
        .collect()
}

/// Each air terminal with no duct of its system within the rule's connect reach on its floor
/// (`same_floor`), a branch duct laid to it off the nearest duct of its system there (the rule's
/// reach): its neck size (else the rule's size for its kind), at the duct's height, marked
/// inferred with the rule's basis. Per floor and system.
/// Q6882: a drawn duct the reader found no system for (`M-DUCT`) is a duct of the terminal's
/// system here (it starts at the nearest drawn duct, never only at the one by the fan); no
/// inferred piece runs along any drawn duct of the floor (within the widest one's width: where its
/// path meets a drawn run it joins it, only the missing part is laid); and a main carried on past
/// its end to the terminal is laid at the terminal's size (`carry_at_need_size`).
pub(crate) fn terminal_ducts(sp: &BuildingSpec, rule: &PracticeRule, same_floor: &dyn Fn(&str, &str) -> bool) -> BTreeMap<(String, String), Filled> {
    let mut out = BTreeMap::new();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let ducts = duct_systems(sp);
    let untyped = untyped_ducts(sp);
    let reach = rule.connect_reach_ft.max(0.0) * upf;
    let mut groups: BTreeMap<(String, String), Vec<Need>> = BTreeMap::new();
    for t in sp.mep.terminals.iter().take(MAX_ITEMS).filter(|t| air_terminal(&t.terminal_kind) && ducts.contains(&t.system.as_str())) {
        let floor = floor_ducts(sp, &t.system, &t.level, &untyped, &ducts, false, same_floor);
        let floor: Vec<&MepRun> = floor.iter().collect();
        if reached(&floor, &t.system, &[], t.at, reach) {
            continue;
        }
        let size = if t.size_in[0].is_finite() && t.size_in[0] > 0.0 { t.size_in[0] } else { rule.size_for(&t.terminal_kind.replace('_', " ")) };
        groups.entry((t.level.clone(), t.system.clone())).or_default().push(Need {
            system: t.system.clone(),
            pts: vec![t.at],
            what: format!("{} at {:.0},{:.0} ft", t.terminal_kind.replace('_', " "), t.at[0] / upf, t.at[1] / upf),
            size_in: size,
            segs: Vec::new(),
            size_basis: String::new(),
            drawn: t.made.is_drawn(),
            exact: false,
        });
    }
    for ((level, sys), needs) in groups {
        let n = needs.len();
        let mains = floor_ducts(sp, &sys, &level, &untyped, &ducts, false, same_floor);
        let mains: Vec<&MepRun> = mains.iter().collect();
        let along = floor_ducts(sp, &sys, &level, &untyped, &ducts, true, same_floor);
        let along: Vec<&MepRun> = along.iter().collect();
        let mut ru = fill_rules(rule, &sys);
        // A duct's branch is never larger than the duct it leaves, and its main is carried on
        // only to a terminal a document draws (Q6554), at the terminal's size (Q6882).
        let data = super::provenance::rule_data(&rule.id);
        ru.main_to_drawn_only = data.get("main_to_drawn_only").and_then(Value::as_bool).unwrap_or(false);
        ru.branch_within_run_basis = data.get("branch_within_run_basis").and_then(Value::as_str).unwrap_or_default().chars().take(400).collect();
        ru.carry_at_need_size = data.get("carry_at_need_size").and_then(Value::as_bool).unwrap_or(false);
        // Along a drawn duct: within the widest one's width of its line.
        let widest = along.iter().map(|r| r.size_in[0]).filter(|w| w.is_finite() && *w > 0.0).fold(0.0, f64::max);
        ru.along_ft = ru.along_ft.max((widest / 12.0).min(MAX_ALONG_FT));
        let inf = super::waterfill::infer(&level, &mains, &along, needs, upf, &ru);
        // A return grille no return duct reaches returns through the plenum (the usual; a ducted
        // return is the alternative).
        let (plenum, unserved): (Vec<String>, Vec<String>) = inf.unserved.into_iter().partition(|u| returns_air(sp, u, &sys));
        out.insert((level, sys), Filled { needs: n, served: inf.served, runs: inf.runs, unserved, plenum });
    }
    out
}

/// The widest a drawn duct counts for what an inferred piece may not run along (feet).
const MAX_ALONG_FT: f64 = 6.0;
/// Inferred duct shorter than this left beside a drawn duct is dropped with it (feet).
const MIN_LEFT_FT: f64 = 0.5;
/// Most samples taken along one inferred segment.
const MAX_SAMPLES: usize = 20_000;

/// Rule (Q6882): no inferred duct lies on a drawn one. Each stretch of an inferred duct run that
/// runs along (within 10 degrees of its line) a drawn or derived duct of its floor (`same_floor`),
/// within both ducts' half widths of its centreline, is dropped: that duct is drawn there. What is
/// left of the run stays (pieces of at least [`MIN_LEFT_FT`]). Returns the runs cut, the feet
/// dropped and where.
pub(crate) fn drop_inferred_on_drawn(sp: &mut BuildingSpec, same_floor: &dyn Fn(&str, &str) -> bool) -> Value {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let ducts: Vec<String> = duct_systems(sp).into_iter().map(str::to_string).collect();
    let is_duct = |r: &MepRun| ducts.contains(&r.system) && r.points.len() >= 2;
    // The drawn ducts' segments: level, ends, half width (drawing units).
    let drawn: Vec<(String, [f64; 2], [f64; 2], f64)> = sp
        .mep
        .runs
        .iter()
        .filter(|r| is_duct(r) && !inferred_run(r))
        .take(MAX_ITEMS)
        .flat_map(|r| {
            let half = if r.size_in[0].is_finite() && r.size_in[0] > 0.0 { r.size_in[0] / 24.0 * upf } else { 0.0 };
            r.points.windows(2).map(move |w| (r.level.clone(), w[0], w[1], half))
        })
        .take(MAX_ITEMS * 4)
        .collect();
    let sin_max = 10f64.to_radians().sin();
    let (mut cut, mut ft) = (0usize, 0.0f64);
    let mut listed: Vec<String> = Vec::new();
    if drawn.is_empty() {
        return json!({"runs_cut": 0, "dropped_ft": 0.0, "where": []});
    }
    let runs = std::mem::take(&mut sp.mep.runs);
    let mut kept: Vec<MepRun> = Vec::with_capacity(runs.len());
    for r in runs {
        if !(is_duct(&r) && inferred_run(&r)) {
            kept.push(r);
            continue;
        }
        let half = if r.size_in[0].is_finite() && r.size_in[0] > 0.0 { r.size_in[0] / 24.0 * upf } else { 0.0 };
        let near: Vec<&(String, [f64; 2], [f64; 2], f64)> = drawn.iter().filter(|d| same_floor(&d.0, &r.level)).collect();
        // Each segment's open stretches (not on a drawn duct), joined across its vertices.
        let mut pieces: Vec<(Vec<[f64; 2]>, Vec<f64>)> = Vec::new();
        let mut cur: (Vec<[f64; 2]>, Vec<f64>) = (Vec::new(), Vec::new());
        let mut cur_seg: Option<usize> = None;
        let mut on_ft = 0.0;
        for (i, w) in r.points.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let bottom = r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(0.0);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            if !(len.is_finite() && len > 0.0) {
                continue;
            }
            let lying: Vec<&&(String, [f64; 2], [f64; 2], f64)> = near
                .iter()
                .filter(|(_, p, q, _)| {
                    let (ex, ey) = (q[0] - p[0], q[1] - p[1]);
                    let l = ex.hypot(ey);
                    l > 0.0 && (dx * ey - dy * ex).abs() / (len * l) <= sin_max
                })
                .collect();
            let on = |m: [f64; 2]| {
                lying.iter().any(|(_, p, q, h)| {
                    let (d, _, u) = super::waterfill::to_segment(m, *p, *q);
                    u > 1e-9 && u < 1.0 - 1e-9 && d <= (h + half).max(1e-9)
                })
            };
            let step = (0.25 * upf).max(1e-9);
            let n = ((len / step).ceil() as usize).clamp(1, MAX_SAMPLES);
            let at = |t: f64| [a[0] + dx * t, a[1] + dy * t];
            for k in 0..n {
                let (t0, t1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
                if !lying.is_empty() && on(at((t0 + t1) / 2.0)) {
                    on_ft += len / n as f64 / upf;
                    let done = std::mem::take(&mut cur);
                    if done.0.len() >= 2 {
                        pieces.push(done);
                    }
                    cur_seg = None;
                    continue;
                }
                if cur.0.is_empty() {
                    cur.0.push(at(t0));
                }
                if cur_seg == Some(i) {
                    if let Some(last) = cur.0.last_mut() {
                        *last = at(t1);
                    }
                } else {
                    cur.0.push(at(t1));
                    cur.1.push(bottom);
                    cur_seg = Some(i);
                }
            }
        }
        if cur.0.len() >= 2 {
            pieces.push(cur);
        }
        if on_ft <= 1e-6 {
            kept.push(r);
            continue;
        }
        cut += 1;
        ft += on_ft;
        if listed.len() < MAX_LISTED {
            listed.push(format!("{} {} {:.1} ft", r.level, r.system, on_ft));
        }
        for (pts, bottoms) in pieces {
            let l: f64 = pts.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf;
            if l < MIN_LEFT_FT {
                ft += l;
                continue;
            }
            let mut c = r.clone();
            c.bottoms_ft = if bottoms.len() + 1 == pts.len() {
                bottoms
            } else {
                vec![r.bottoms_ft.first().copied().unwrap_or(0.0); pts.len().saturating_sub(1).max(1)]
            };
            c.points = pts;
            kept.push(c);
        }
    }
    sp.mep.runs = kept;
    json!({"runs_cut": cut, "dropped_ft": (ft * 10.0).round() / 10.0, "where": listed})
}

// ─── The measure ─────────────────────────────────────────────────────────────

#[derive(Default)]
struct Tally {
    total: usize,
    connected: usize,
    by_level: BTreeMap<String, usize>,
    listed: Vec<String>,
}

impl Tally {
    fn add(&mut self, ok: bool, level: &str, what: impl FnOnce() -> String) {
        self.total += 1;
        if ok {
            self.connected += 1;
        } else {
            *self.by_level.entry(level.to_string()).or_default() += 1;
            if self.listed.len() < MAX_LISTED {
                self.listed.push(what());
            }
        }
    }
    fn json(&self, of: &str) -> Value {
        json!({of: self.total, "connected": self.connected, "unconnected": self.total - self.connected, "unconnected_by_level": self.by_level, "unconnected_first": self.listed})
    }
}

/// Whether a device kind takes power: a power device of the routing's rules, a luminaire or sign.
fn takes_power(kind: &str) -> bool {
    let k = kind.to_ascii_lowercase().replace('_', " ");
    super::conduitroute::gap::is_power_device(&k)
        || ["luminaire", "light", "fixture", "exit", "fan"].iter().any(|w| k.contains(w)) && !k.contains("plumbing")
}

/// What is connected, per trade (Q6216): each plumbing fixture to every line it takes (as the
/// build's connection step found it), each power-taking device to a panel (its box, raceway or
/// cable walked to gear), each air terminal to a duct of its system within the rule's reach.
pub(crate) fn connections(d: &Drawing, sp: Option<&BuildingSpec>) -> Value {
    let mut fixtures = Tally::default();
    let mut devices = Tally::default();
    // The connects graph, both ways; gear its roots.
    let mut adj: HashMap<Handle, Vec<Handle>> = HashMap::new();
    let mut gear: Vec<Handle> = Vec::new();
    let mut power: Vec<(Handle, String, String)> = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        let Some(part) = super::wallgen::made_as(e) else { continue };
        if super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment")) {
            gear.push(e.handle);
        }
        let ps = props::read(&e.common.xdata);
        let level = super::bspec::made_level(e).unwrap_or_default();
        let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default();
        if kind == "plumbing_fixture" && (ps.get(key::CONNECTS).is_some() || ps.get("unconnected").is_some()) {
            let ok = ps.get("unconnected").is_none_or(|p| !p.has_value());
            fixtures.add(ok, &level, || format!("{} {}", ps.get("tag").map(Prop::text).unwrap_or_else(|| e.handle.hex()), level));
        }
        if part.eq_ignore_ascii_case("device") && kind != "plumbing_fixture" && takes_power(&kind) {
            power.push((e.handle, level.clone(), kind.clone()));
        }
        let cs = super::mepatoms::connects_of(e);
        for c in cs {
            adj.entry(e.handle).or_default().push(c);
            adj.entry(c).or_default().push(e.handle);
        }
    }
    let mut seen: HashSet<Handle> = gear.iter().copied().collect();
    let mut queue: VecDeque<Handle> = gear.iter().copied().collect();
    while let Some(x) = queue.pop_front() {
        if seen.len() > MAX_ELEMENTS {
            break;
        }
        for n in adj.get(&x).into_iter().flatten() {
            if seen.insert(*n) {
                queue.push_back(*n);
            }
        }
    }
    let mut by_kind: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (h, level, kind) in &power {
        let ok = seen.contains(h);
        let e = by_kind.entry(kind.clone()).or_default();
        e.0 += 1;
        e.1 += usize::from(ok);
        devices.add(ok, level, || format!("{kind} {} {level}", h.hex()));
    }
    let mut terminals = Tally::default();
    let mut filled_terminals = 0usize;
    let mut by_plenum = 0usize;
    if let Some(sp) = sp {
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        let rule = super::provenance::rule("M-BRANCH-DUCT");
        let reach = rule.connect_reach_ft.max(0.0) * upf;
        let ducts = duct_systems(sp);
        for t in sp.mep.terminals.iter().take(MAX_ITEMS).filter(|t| air_terminal(&t.terminal_kind)) {
            let floor: Vec<&MepRun> =
                sp.mep.runs.iter().filter(|r| ducts.contains(&r.system.as_str()) && super::guided::same_storey(&r.level, &t.level)).collect();
            // A return grille no return duct of its floor reaches returns through the ceiling
            // plenum (`M-RETURN-PLENUM`), as the fill-in leaves it ([`terminal_ducts`]).
            let plenum = !reached(&floor, &t.system, &[], t.at, reach) && returns_air(sp, &t.terminal_kind, &t.system);
            by_plenum += usize::from(plenum);
            let own = plenum || reached(&floor, &t.system, &[], t.at, reach);
            filled_terminals += usize::from(
                own && floor
                    .iter()
                    .filter(|r| r.system == t.system && !super::provenance::made_of_run(r).is_drawn())
                    .any(|r| reached(&[*r], &t.system, &[], t.at, reach)),
            );
            terminals.add(own, &t.level, || format!("{} {} {}", t.terminal_kind, t.system, t.level));
        }
    }
    let mut e = devices.json("devices");
    e["by_kind"] = by_kind.iter().map(|(k, (n, c))| (k.clone(), json!({"devices": n, "connected": c}))).collect::<serde_json::Map<_, _>>().into();
    let mut h = terminals.json("terminals");
    h["connected_by_inferred_duct"] = json!(filled_terminals);
    h["connected_by_plenum_return"] = json!(by_plenum);
    json!({"plumbing": fixtures.json("fixtures"), "electrical": e, "hvac": h})
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::Made;

    fn run(system: &str, pts: &[[f64; 2]]) -> MepRun {
        serde_json::from_value(json!({
            "system": system, "level": "2", "points": pts.iter().map(|p| [p[0] * 12.0, p[1] * 12.0]).collect::<Vec<_>>(),
            "size_in": [4.0, 0.0], "bottoms_ft": vec![1.0; pts.len().saturating_sub(1).max(1)], "size_source": "tag", "height_source": "tag",
        }))
        .unwrap_or_else(|e| panic!("{e}"))
    }

    fn fixture(x: f64, y: f64, what: &str, words: &str) -> FixtureAt {
        FixtureAt {
            at: [x * 12.0, y * 12.0],
            what: what.into(),
            words: words.into(),
            lines: vec!["SAN".into(), "V".into(), "CW".into()],
            sizes: BTreeMap::new(),
            at_drain: false,
        }
    }

    #[test]
    fn a_fixture_no_drain_reaches_gets_its_waste_arm_and_vent_inferred_by_the_rule() {
        let main = run("SAN", &[[0.0, 0.0], [100.0, 0.0]]);
        let vent = run("V", &[[0.0, 30.0], [100.0, 30.0]]);
        let near = fixture(20.0, 5.0, "P-91", "P-91 LAVATORY");
        let far = fixture(60.0, 40.0, "P-92", "P-92 WATER CLOSET");
        let runs = [&main, &vent];
        let fixtures = [near, far];
        let w = super::super::provenance::rule("P-BRANCH-WASTE");
        let got = fixture_lines("2", &runs, &fixtures, &w, &[], 12.0);
        let san = got.get("SAN").unwrap_or_else(|| panic!("waste laid: {got:?}"));
        // The fixture 5 ft off the main is connected already; the one 40 ft off is not.
        assert_eq!((san.needs, san.served), (1, 1));
        assert!(!san.runs.is_empty());
        for r in &san.runs {
            assert_eq!(r.made, Made::Inferred, "never drawn");
            assert!(r.basis.contains("P-BRANCH-WASTE"), "{}", r.basis);
            assert_eq!(r.system, "SAN");
        }
        // The water closet's arm is 3 in., its trap's size.
        assert!(san.runs.iter().any(|r| (r.size_in[0] - 3.0).abs() < 1e-9), "{:?}", san.runs.iter().map(|r| r.size_in).collect::<Vec<_>>());
        // The branch ends at the fixture: it is reached now.
        let mut all: Vec<&MepRun> = runs.to_vec();
        all.extend(san.runs.iter());
        assert!(reached(&all, "SAN", &[], fixtures[1].at, w.connect_reach_ft * 12.0));
        // Its vent: the vent line is 10 ft from it, the near one's 25 ft.
        let v = super::super::provenance::rule("P-BRANCH-VENT");
        let got = fixture_lines("2", &runs, &fixtures, &v, &[], 12.0);
        let vv = got.get("V").unwrap_or_else(|| panic!("vent laid"));
        assert_eq!((vv.needs, vv.served), (1, 1), "the lavatory 25 ft from the vent line needs one");
        assert!(vv.runs.iter().all(|r| r.made == Made::Inferred && r.basis.contains("P-BRANCH-VENT")));
    }

    #[test]
    fn a_vent_through_its_waste_stack_needs_no_vent_line_and_out_of_reach_stays_listed() {
        let mut stack = run("SAN", &[[50.0, 50.0]]);
        stack.top_ft = Some(30.0);
        let v = super::super::provenance::rule("P-BRANCH-VENT");
        let by_stack = fixture(52.0, 50.0, "P-93", "P-93 SHOWER");
        let got = fixture_lines("2", &[&stack], std::slice::from_ref(&by_stack), &v, &["SAN".into()], 12.0);
        assert!(got.is_empty(), "a stack vent: {got:?}");
        // No vent of the floor within the rule's reach: listed, nothing laid.
        let far_vent = run("V", &[[500.0, 500.0], [600.0, 500.0]]);
        let got = fixture_lines("2", &[&far_vent], std::slice::from_ref(&by_stack), &v, &[], 12.0);
        let vv = got.get("V").unwrap_or_else(|| panic!("a need"));
        assert_eq!((vv.needs, vv.served, vv.runs.len()), (1, 0, 0));
        assert_eq!(vv.unserved.len(), 1);
    }

    #[test]
    fn the_fixtures_filled_are_the_ones_the_model_builds_copies_included() {
        // Two read fixtures; the spec holds one of them and two copies a rule set into rooms of
        // their type (one mark-less, named by its fixture). A read one no tag stands for is kept.
        let tag = |id: &str, level: &str, at: [f64; 2], fields: Value| -> cadaddy_walk3d::tags::ElementTag {
            serde_json::from_value(json!({"id": id, "kind": "plumbing_fixture", "level": level, "at_ft": at, "fields": fields}))
                .unwrap_or_else(|e| panic!("{e}"))
        };
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp.tags = vec![
            tag("device:3:a", "Level 3", [10.0, 10.0], json!({"type": {"value": "P-91", "source": "plan"}})),
            tag("device:3:copy1", "Level 3", [40.0, 10.0], json!({"type": {"value": "P-91", "source": "rule"}})),
            tag("device:3:copy2", "Level 3", [70.0, 10.0], json!({"fixture": {"value": "WATER CLOSET", "source": "rule"}})),
        ];
        let read = |tag: &str, level: &str, at: [f64; 2]| super::super::readers::ReadDevice {
            tag: tag.into(),
            at,
            level: level.into(),
            kind: "plumbing fixture".into(),
            ..Default::default()
        };
        // The first stands where its tag is (the tag says "Level 3", the reading "3"); the second
        // has no tag.
        let got = built_fixtures(&sp, &[read("P-91", "3", [120.0, 126.0]), read("P-92", "3", [1200.0, 120.0])]);
        let marks: Vec<&str> = got.iter().map(|(_, m, _)| m.as_str()).collect();
        assert_eq!(marks, ["P-91", "P-91", "WATER CLOSET", "P-92"], "{got:?}");
        assert_eq!(got.get(1).map(|f| f.2), Some([480.0, 120.0]), "a copy at its own point");
    }

    #[test]
    fn an_air_terminal_no_duct_reaches_gets_a_branch_duct_at_its_neck_size() {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp.mep.systems = vec![
            serde_json::from_value(json!({"name": "SA", "layer": "M-SUPPLY", "kind": "duct", "size_in": [12, 10], "bottom_ft": 9.0}))
                .unwrap_or_else(|e| panic!("{e}")),
        ];
        let mut duct = run("SA", &[[0.0, 0.0], [80.0, 0.0]]);
        duct.size_in = [14.0, 10.0];
        sp.mep.runs = vec![duct];
        let t = |x: f64, y: f64, neck: f64, kind: &str| -> cadaddy_walk3d::MepTerminal {
            serde_json::from_value(
                json!({"system": "SA", "level": "2", "at": [x * 12.0, y * 12.0], "size_in": [neck, 0], "bottom_ft": 9.0, "terminal_kind": kind}),
            )
            .unwrap_or_else(|e| panic!("{e}"))
        };
        sp.mep.terminals =
            vec![t(10.0, 4.0, 10.0, "supply_diffuser"), t(40.0, 25.0, 0.0, "supply_diffuser"), t(30.0, 30.0, 0.0, "sprinkler_pendent")];
        // A return grille with no return duct near it on its floor: a plenum return, nothing laid.
        let mut rg = t(70.0, 90.0, 0.0, "return_grille");
        rg.system = "RA".into();
        sp.mep.systems.push(
            serde_json::from_value(
                json!({"name": "RA", "layer": "M-RETURN", "kind": "duct", "size_in": [12, 10], "bottom_ft": 9.0, "duct_type": "return"}),
            )
            .unwrap_or_else(|e| panic!("{e}")),
        );
        let mut ra_duct = run("RA", &[[300.0, 300.0], [320.0, 300.0]]);
        ra_duct.size_in = [12.0, 10.0];
        sp.mep.runs.push(ra_duct);
        sp.mep.terminals.push(rg);
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let rule = super::super::provenance::rule("M-BRANCH-DUCT");
        let got = terminal_ducts(&sp, &rule, &same);
        let f = got.get(&("2".to_string(), "SA".to_string())).unwrap_or_else(|| panic!("{got:?}"));
        assert_eq!((f.needs, f.served), (1, 1), "the diffuser 4 ft off the duct is on it; the sprinkler is no air terminal");
        let ra = got.get(&("2".to_string(), "RA".to_string())).unwrap_or_else(|| panic!("{got:?}"));
        assert_eq!((ra.needs, ra.served, ra.unserved.len(), ra.plenum.len()), (1, 0, 0, 1), "a plenum return, no duct laid: {ra:?}");
        assert!(f.runs.iter().all(|r| r.made == Made::Inferred && r.basis.contains("M-BRANCH-DUCT") && r.system == "SA"));
        // No neck size: the rule's for its kind.
        assert!(f.runs.iter().any(|r| (r.size_in[0] - rule.default_size_in).abs() < 1e-9));
        // Measured: one of two air terminals connected before, both after.
        let before = connections(&Drawing::default(), Some(&sp));
        assert_eq!((before["hvac"]["terminals"].as_u64(), before["hvac"]["connected"].as_u64()), (Some(3), Some(2)), "{}", before["hvac"]);
        assert_eq!(before["hvac"]["connected_by_plenum_return"], json!(1));
        sp.mep.runs.extend(f.runs.iter().cloned());
        let after = connections(&Drawing::default(), Some(&sp));
        assert_eq!((after["hvac"]["connected"].as_u64(), after["hvac"]["connected_by_inferred_duct"].as_u64()), (Some(3), Some(1)));
    }

    /// Q6554: a 6" duct with a 12" neck grille beside it and an 18x18 main with a grille 20 ft
    /// past its end that no document draws (a terminal copied in by a rule) and one that is
    /// drawn. The branch is never larger than the duct it leaves; the main is carried on only to
    /// the drawn grille, the other takes a branch off its end.
    #[test]
    fn an_inferred_branch_is_never_larger_than_its_duct_and_a_main_runs_on_only_to_a_drawn_terminal() {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp.mep.systems = vec![
            serde_json::from_value(json!({"name": "RA", "layer": "M-RETURN", "kind": "duct", "size_in": [18, 18], "bottom_ft": 9.0}))
                .unwrap_or_else(|e| panic!("{e}")),
        ];
        let mut small = run("RA", &[[0.0, 0.0], [30.0, 0.0]]);
        small.size_in = [6.0, 0.0];
        let mut main = run("RA", &[[0.0, 100.0], [40.0, 100.0]]);
        main.size_in = [18.0, 18.0];
        sp.mep.runs = vec![small, main];
        let t = |x: f64, y: f64, neck: f64, made: &str| -> cadaddy_walk3d::MepTerminal {
            serde_json::from_value(json!({"system": "RA", "level": "2", "at": [x * 12.0, y * 12.0], "size_in": [neck, 0], "bottom_ft": 9.0,
                "terminal_kind": "return_grille", "made": made}))
            .unwrap_or_else(|e| panic!("{e}"))
        };
        // The 12" grille 15 ft off the 6" duct; the copied one 20 ft past the main's east end, 2 ft
        // off its line (so no tee reaches it); a drawn one the same past its west end.
        sp.mep.terminals = vec![t(15.0, 15.0, 12.0, "drawn"), t(60.0, 102.0, 10.0, "derived"), t(-20.0, 102.0, 10.0, "drawn")];
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let rule = super::super::provenance::rule("M-BRANCH-DUCT");
        let got = terminal_ducts(&sp, &rule, &same);
        let f = got.get(&("2".to_string(), "RA".to_string())).unwrap_or_else(|| panic!("{got:?}"));
        assert_eq!((f.needs, f.served), (3, 3), "{f:?}");
        let near = |r: &MepRun, x: f64, y: f64| r.points.iter().any(|p| (p[0] - x * 12.0).hypot(p[1] - y * 12.0) < 1.0);
        // Off the 6" duct: a 6" branch (the 12" neck cut down to it), saying so.
        let off_small: Vec<&MepRun> = f.runs.iter().filter(|r| near(r, 15.0, 15.0)).collect();
        assert!(!off_small.is_empty(), "{:?}", f.runs);
        for r in &off_small {
            assert_eq!(r.size_in, [6.0, 0.0], "never larger than the 6\" duct it leaves: {r:?}");
            assert!(
                r.size_source.contains("cut down to the 6\"") && r.size_source.contains("never larger than the duct it leaves"),
                "{}",
                r.size_source
            );
        }
        // No main carried on toward the grille no document draws; to the drawn one it is, at the
        // grille's 10" (never the 18x18 main's size, Q6882).
        let mains: Vec<&MepRun> = f.runs.iter().filter(|r| r.size_source.contains("main carried on")).collect();
        assert_eq!(mains.len(), 1, "one main carried on, to the drawn grille: {mains:?}");
        assert!(mains.iter().all(|r| r.size_in == [10.0, 0.0] && near(r, -20.0, 100.0)), "{mains:?}");
        assert!(!f.runs.iter().any(|r| r.size_in == [18.0, 18.0]), "{:?}", f.runs);
        let to_copied: Vec<&MepRun> = f.runs.iter().filter(|r| near(r, 60.0, 102.0)).collect();
        assert!(!to_copied.is_empty() && to_copied.iter().all(|r| r.size_in[0] <= 10.0 && r.size_in[1] == 0.0), "{to_copied:?}");
    }

    /// Q6882: a restroom exhaust trunk drawn in three sizes, the two nearest the grilles typed by
    /// no system (`M-DUCT`: the reader found none), the one at the fan `EA`; a grille 11 ft off
    /// the trunk's side, another past its far end. Before the fix the grilles were fed off the
    /// fan's 24x14 duct, carried on 26 ft along the drawn trunk at 24x14.
    #[test]
    fn a_terminal_is_fed_off_the_nearest_drawn_duct_never_along_one_and_at_its_own_size() {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        for (name, ty) in [("EA", Some("exhaust")), ("M-DUCT", None)] {
            sp.mep.systems.push(
                serde_json::from_value(
                    json!({"name": name, "layer": format!("M-{name}"), "kind": "duct", "size_in": [12, 12], "bottom_ft": 9.0, "duct_type": ty}),
                )
                .unwrap_or_else(|e| panic!("{e}")),
            );
        }
        let sized = |sys: &str, x0: f64, x1: f64, z: [f64; 2]| {
            let mut r = run(sys, &[[x0, 70.0], [x1, 70.0]]);
            r.size_in = z;
            r
        };
        sp.mep.runs =
            vec![sized("M-DUCT", 94.0, 78.0, [12.0, 10.0]), sized("M-DUCT", 98.5, 95.0, [18.0, 12.0]), sized("EA", 104.0, 99.5, [24.0, 14.0])];
        let t = |x: f64, y: f64| -> cadaddy_walk3d::MepTerminal {
            serde_json::from_value(json!({"system": "EA", "level": "2", "at": [x * 12.0, y * 12.0], "size_in": [10, 10], "bottom_ft": 8.5,
                "terminal_kind": "exhaust_grille", "made": "drawn"}))
            .unwrap_or_else(|e| panic!("{e}"))
        };
        sp.mep.terminals = vec![t(86.0, 59.0), t(74.0, 58.0)];
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let rule = super::super::provenance::rule("M-BRANCH-DUCT");
        let got = terminal_ducts(&sp, &rule, &same);
        let f = got.get(&("2".to_string(), "EA".to_string())).unwrap_or_else(|| panic!("{got:?}"));
        let said: Vec<String> = f
            .runs
            .iter()
            .map(|r| format!("{:?} {:?} {}", r.size_in, r.points.iter().map(|p| [p[0] / 12.0, p[1] / 12.0]).collect::<Vec<_>>(), r.size_source))
            .collect();
        assert_eq!((f.needs, f.served), (2, 2), "{said:?}");
        // At the grilles' size, never the fan's duct's.
        assert!(f.runs.iter().all(|r| r.size_in == [10.0, 0.0] && r.system == "EA" && r.made == Made::Inferred), "{said:?}");
        // Nothing laid along the drawn trunk (y 70 from x 78 to 104).
        let along = |r: &MepRun| {
            r.points.windows(2).any(|w| {
                (w[0][1] - 70.0 * 12.0).abs() < 1.0 && (w[1][1] - 70.0 * 12.0).abs() < 1.0 && {
                    let (a, b) = (w[0][0].min(w[1][0]) / 12.0, w[0][0].max(w[1][0]) / 12.0);
                    b.min(104.0) - a.max(78.0) > 0.1
                }
            })
        };
        assert!(!f.runs.iter().any(along), "{said:?}");
        // The one beside the trunk teed off it (11 ft down); the one past its end off the 12x10's
        // end (4 ft on, 12 ft down): about 27 ft in all, not the 38 ft over the fan's duct.
        let ft = f.feet(12.0);
        assert!((ft - 27.0).abs() < 1.0, "{ft} {said:?}");
    }

    /// Q6882 rule 3: an inferred duct piece lying on a drawn duct is dropped and reported; what
    /// runs past the drawn duct's end and off it at right angles stays.
    #[test]
    fn an_inferred_duct_lying_on_a_drawn_one_is_dropped_and_reported() {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp.mep.systems.push(
            serde_json::from_value(
                json!({"name": "EA", "layer": "M-EA", "kind": "duct", "size_in": [12, 10], "bottom_ft": 9.0, "duct_type": "exhaust"}),
            )
            .unwrap_or_else(|e| panic!("{e}")),
        );
        let mut drawn = run("EA", &[[0.0, 0.0], [40.0, 0.0]]);
        drawn.size_in = [12.0, 10.0];
        let mut laid = run("EA", &[[-10.0, 0.0], [30.0, 0.0], [30.0, 10.0]]);
        laid.size_in = [10.0, 0.0];
        laid.bottoms_ft = vec![9.0, 9.0];
        super::super::provenance::set_run(&mut laid, Made::Inferred, "inferred: test");
        let pipe = run("SAN", &[[0.0, 0.0], [40.0, 0.0]]);
        let mut pipe_laid = pipe.clone();
        super::super::provenance::set_run(&mut pipe_laid, Made::Inferred, "inferred: test");
        sp.mep.runs = vec![drawn, laid, pipe, pipe_laid];
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let report = drop_inferred_on_drawn(&mut sp, &same);
        assert_eq!(report["runs_cut"], json!(1), "{report}");
        assert!((report["dropped_ft"].as_f64().unwrap_or(0.0) - 30.0).abs() < 0.6, "{report}");
        let left: Vec<Vec<[f64; 2]>> = sp
            .mep
            .runs
            .iter()
            .filter(|r| r.system == "EA" && r.made == Made::Inferred)
            .map(|r| r.points.iter().map(|p| [(p[0] / 12.0 * 4.0).round() / 4.0, (p[1] / 12.0 * 4.0).round() / 4.0]).collect())
            .collect();
        assert_eq!(left, vec![vec![[-10.0, 0.0], [0.0, 0.0]], vec![[30.0, 0.0], [30.0, 10.0]]], "{left:?}");
        // A pipe is no duct: left alone.
        assert_eq!(sp.mep.runs.iter().filter(|r| r.system == "SAN").count(), 2);
    }
}
