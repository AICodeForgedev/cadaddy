//! In-line devices on their pipe (Q6967): a pump, valve, strainer, backflow preventer or meter
//! drawn on a pipe is part of it, so the build sets it there: its body centred on the pipe's
//! axis, its long side along the pipe, at the pipe's height, at its design place along the run.
//!
//! - Which devices: those whose own name or kind says in-line (`inline.json` `words`, none of
//!   `not_words`: a booster or sump pump system, a fixture's own valve stand on their own).
//! - Which pipe: a pressure pipe of its level within the rules' reach of where it is drawn (never
//!   a drain, vent or flue, never a run that falls), of its own system where it names one
//!   (a recirculation pump: the recirculating piping first), else the nearest.
//! - Its height: the pipe's centreline, unless the documents print the device's own height and
//!   the pipe's is only a default; then the printed height stays and the difference is reported.
//! - Nothing moves silently: each device keeps its design place beside the corrected one
//!   (`corrections`), with the reason and the rule. A device in reach of no pipe is reported,
//!   left where it is drawn.
//!
//! Every value comes from `inline.json` (rules data with its source) or from the spec.

use std::collections::{BTreeMap, BTreeSet};

use cadaddy_geom::Vec2;
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, MepEquipment, MepKind, MepRun, RunCorrection};
use serde::Deserialize;
use serde_json::{Value, json};

const RULES: &str = include_str!("inline.json");

/// Devices looked at in one pass, at most (hostile input).
const MAX_DEVICES: usize = 100_000;
/// Runs looked at in one pass, at most.
const MAX_RUNS: usize = 500_000;
/// Points of one run looked at, at most.
const MAX_RUN_POINTS: usize = 10_000;
/// Devices listed in a report, at most.
const MAX_LISTED: usize = 200;

/// Words that send a device to some systems first.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SystemsByWords {
    pub words: Vec<String>,
    pub systems: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub source: String,
    pub words: Vec<String>,
    pub not_words: Vec<String>,
    pub words_source: String,
    pub systems_by_words: Vec<SystemsByWords>,
    pub systems_by_words_source: String,
    pub not_systems: Vec<String>,
    pub not_systems_source: String,
    pub reach_in: f64,
    pub reach_source: String,
    pub moved_in: f64,
    pub documented_height_words: Vec<String>,
    pub undocumented_height_words: Vec<String>,
    pub documented_height_source: String,
    pub documented_pipe_height: Vec<String>,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// The words a device is named by: its kind and the names its documents give it (never its
/// description: a fixture's description lists its valves).
fn name_words(e: &MepEquipment) -> String {
    let mut s = e.kind.replace('_', " ");
    for k in ["FIXTURE", "NAME", "DOCUMENTS_CALL_IT", "CALLOUT", "TYPE"] {
        if let Some(v) = e.properties.get(k) {
            s.push(' ');
            s.push_str(v);
        }
    }
    s.to_ascii_uppercase()
}

/// Whether `words` (upper case) contain `w` as whole words.
fn has_words(words: &str, w: &str) -> bool {
    let w = w.trim().to_ascii_uppercase();
    if w.is_empty() {
        return false;
    }
    words.match_indices(&w).any(|(i, _)| {
        let before = words.get(..i).and_then(|s| s.chars().next_back());
        let after = words.get(i + w.len()..).and_then(|s| s.chars().next());
        !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// Whether a device is in-line by its own name or kind.
pub(crate) fn is_inline(e: &MepEquipment) -> bool {
    let r = rules();
    let w = name_words(e);
    r.words.iter().any(|x| has_words(&w, x)) && !r.not_words.iter().any(|x| has_words(&w, x))
}

/// The systems a device goes into first: its words' (a recirculation pump's), then its own.
fn wanted_systems(e: &MepEquipment) -> Vec<String> {
    let r = rules();
    let w = name_words(e);
    let mut out: Vec<String> = Vec::new();
    for sw in &r.systems_by_words {
        if sw.words.iter().any(|x| has_words(&w, x)) {
            out.extend(sw.systems.iter().map(|y| y.to_ascii_uppercase()));
        }
    }
    for y in e.properties.get("SYSTEM").into_iter().chain(e.properties.get("SERVICE")).chain(e.systems.iter()) {
        let y = y.trim().to_ascii_uppercase();
        if !y.is_empty() && !out.contains(&y) {
            out.push(y);
        }
    }
    out
}

/// A place on a pipe.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OnPipe {
    pub run: usize,
    pub seg: usize,
    /// The nearest point of its axis (sheet units).
    pub at: Vec2,
    /// The axis's direction there (unit; a riser: zero).
    pub dir: Vec2,
    /// How far the device was drawn from it (sheet units).
    pub off: f64,
    /// Its centreline height there (feet above its level's floor), and whether a document gives it.
    pub mid_ft: f64,
    pub documented: bool,
    pub system: String,
    pub size_in: f64,
}

/// Whether a run is pressure piping a device can be in.
fn pressure_pipe(r: &MepRun, pipes: &BTreeSet<String>) -> bool {
    let sys = r.system.trim().to_ascii_uppercase();
    // A prefixed system (`P-UG-SAN`: the underground plan's sanitary) is its code's.
    let code = sys.rsplit('-').next().unwrap_or(sys.as_str());
    pipes.contains(&sys)
        && r.slope_in_per_ft <= 0.0
        && !rules().not_systems.iter().any(|n| n.eq_ignore_ascii_case(&sys) || n.eq_ignore_ascii_case(code))
        && r.size_in.first().is_some_and(|s| s.is_finite() && *s > 0.0)
}

fn same_level(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The pipe a device drawn at `p` on `level` is in: within `reach` (sheet units), of the first
/// of `want` that has one in reach, else the nearest.
pub(crate) fn pipe_for(runs: &[MepRun], pipes: &BTreeSet<String>, level: &str, p: Vec2, want: &[String], reach: f64) -> Option<OnPipe> {
    let documented: Vec<String> = rules().documented_pipe_height.iter().map(|w| w.to_ascii_lowercase()).collect();
    let mut cands: Vec<OnPipe> = Vec::new();
    for (ri, r) in runs.iter().enumerate().take(MAX_RUNS) {
        if !same_level(&r.level, level) || !pressure_pipe(r, pipes) {
            continue;
        }
        let size = r.size_in.first().copied().unwrap_or(0.0);
        let doc = documented.iter().any(|w| r.height_source.to_ascii_lowercase().starts_with(w.as_str()));
        let pts: Vec<Vec2> = r.points.iter().take(MAX_RUN_POINTS).map(|q| Vec2::new(q[0], q[1])).collect();
        if let (Some(top), Some(q)) = (r.top_ft, pts.first()) {
            let off = (p - *q).len();
            let bottom = r.bottoms_ft.first().copied().unwrap_or(f64::NAN);
            if off.is_finite() && off <= reach && bottom.is_finite() && top.is_finite() {
                // A riser's height: the device's own, inside the riser (see [`set_on_pipe`]).
                cands.push(OnPipe {
                    run: ri,
                    seg: 0,
                    at: *q,
                    dir: Vec2::ZERO,
                    off,
                    mid_ft: f64::NAN,
                    documented: doc,
                    system: r.system.clone(),
                    size_in: size,
                });
            }
            continue;
        }
        let Some((seg, q, off)) = super::doc_objects::nearest_on_run(&pts, p, reach) else { continue };
        let (Some(a), Some(b)) = (pts.get(seg), pts.get(seg + 1)) else { continue };
        let ab = *b - *a;
        let l = ab.len();
        if l <= 1e-9 {
            continue;
        }
        let Some(bottom) = r.bottoms_ft.get(seg).or(r.bottoms_ft.last()).copied().filter(|v| v.is_finite()) else { continue };
        cands.push(OnPipe {
            run: ri,
            seg,
            at: q,
            dir: ab * (1.0 / l),
            off,
            mid_ft: bottom + size / 24.0,
            documented: doc,
            system: r.system.clone(),
            size_in: size,
        });
    }
    let rank = |c: &OnPipe| want.iter().position(|w| w.eq_ignore_ascii_case(c.system.trim())).unwrap_or(want.len());
    cands.into_iter().min_by(|a, b| rank(a).cmp(&rank(b)).then(a.off.total_cmp(&b.off)))
}

/// Whether the documents give a device's own height (`as printed (AFF)`, a note's, a detail's).
fn height_documented(e: &MepEquipment) -> bool {
    let r = rules();
    let src = ["height", "elevation"].iter().filter_map(|k| e.sources.get(*k)).map(|s| s.to_ascii_uppercase()).collect::<Vec<_>>().join(" | ");
    !r.undocumented_height_words.iter().any(|w| has_words(&src, w)) && r.documented_height_words.iter().any(|w| has_words(&src, w))
}

fn ft_in(ft: f64) -> String {
    let inches = (ft * 12.0).round();
    let sign = if inches < 0.0 { "-" } else { "" };
    let a = inches.abs() as i64;
    format!("{sign}{}'-{}\"", a / 12, a % 12)
}

/// What setting one device on its pipe did: its plan move (sheet units), its height change
/// (feet), the pipe's system, and the pipe's centreline where the device's documented height
/// was kept instead.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hosted {
    pub moved: f64,
    pub dz_ft: f64,
    pub system: String,
    pub kept_height: Option<f64>,
}

/// `e` set on the pipe `on`: centred on its axis, its long side along it, at its centreline (or
/// its documented height kept), the design place kept beside the corrected one.
pub(crate) fn set_on_pipe(e: &mut MepEquipment, on: &OnPipe, run_label: &str, upf: f64) -> Hosted {
    let r = rules();
    let (w, d) = ((e.max[0] - e.min[0]).abs(), (e.max[1] - e.min[1]).abs());
    let centre = Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
    let (along, across) = (w.max(d), w.min(d));
    let (hx, hy) = if on.dir == Vec2::ZERO {
        (w / 2.0, d / 2.0)
    } else {
        let (dx, dy) = (on.dir.x.abs(), on.dir.y.abs());
        (dx * along / 2.0 + dy * across / 2.0, dy * along / 2.0 + dx * across / 2.0)
    };
    let h = e.height_ft.max(0.0);
    let design_mid = e.bottom_ft + h / 2.0;
    let documented_height = height_documented(e);
    // A riser: the device stays at its own height, inside the riser's span.
    let pipe_mid = if on.mid_ft.is_finite() { on.mid_ft } else { design_mid };
    let (mid, kept) = if documented_height && !on.documented && (pipe_mid - design_mid).abs() * 12.0 > r.moved_in {
        (design_mid, Some(pipe_mid))
    } else {
        (pipe_mid, None)
    };
    let moved = (on.at - centre).len();
    let dz = mid - design_mid;
    let design = format!("({:.1}, {:.1}), bottom {}", centre.x, centre.y, ft_in(e.bottom_ft));
    e.min = [on.at.x - hx, on.at.y - hy];
    e.max = [on.at.x + hx, on.at.y + hy];
    e.bottom_ft = mid - h / 2.0;
    if !e.systems.iter().any(|y| y.eq_ignore_ascii_case(&on.system)) {
        e.systems.push(on.system.clone());
    }
    let size = if on.size_in > 0.0 { format!("{}\" ", trim_num(on.size_in)) } else { String::new() };
    let pipe = format!("{size}{} {run_label}", on.system);
    let axis = if on.dir == Vec2::ZERO {
        "upright, in its riser".to_string()
    } else {
        format!("along its pipe, {:.0} deg", on.dir.y.atan2(on.dir.x).to_degrees().rem_euclid(180.0))
    };
    e.properties.insert("ON_PIPE".into(), pipe.clone());
    e.properties.insert("AXIS".into(), axis);
    let pos = e.sources.get("position").cloned().unwrap_or_default();
    e.sources.insert("position".into(), format!("{pos}; in its pipe {pipe}, centred on its axis ({})", r.source));
    match kept {
        Some(p) => {
            e.properties.insert(
                "REVIEW".into(),
                format!(
                    "its documents give its height ({} to its middle); its pipe's height is a default ({}): the pipe and the device disagree by {:.0} in, check the pipe's height",
                    ft_in(design_mid),
                    ft_in(p),
                    ((p - design_mid) * 12.0).abs()
                ),
            );
        }
        None => {
            e.sources.insert("elevation".into(), format!("its pipe's centreline ({pipe}, {})", ft_in(mid)));
        }
    }
    if moved > r.moved_in / 12.0 * upf || dz.abs() * 12.0 > r.moved_in {
        let corrected = format!("({:.1}, {:.1}), bottom {}", on.at.x, on.at.y, ft_in(e.bottom_ft));
        e.corrections.retain(|c| c.key != "position");
        e.corrections.push(RunCorrection {
            key: "position".into(),
            design,
            corrected,
            reason: format!(
                "an in-line device is part of its pipe: drawn {:.1} in off the axis of {pipe} and {:.1} in {} its centreline, set on it",
                on.off / upf * 12.0,
                dz.abs() * 12.0,
                if dz >= 0.0 { "below" } else { "above" }
            ),
            rule: r.source.clone(),
        });
    }
    Hosted { moved, dz_ft: dz, system: on.system.clone(), kept_height: kept }
}

fn trim_num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The pipe systems of a spec (upper case).
fn pipe_systems(sp: &BuildingSpec) -> BTreeSet<String> {
    sp.mep.systems.iter().filter(|y| y.kind == MepKind::Pipe).map(|y| y.name.trim().to_ascii_uppercase()).collect()
}

/// Every in-line device of `sp` (only those `only` names, when given) set on its pipe; the
/// connection boxes made for one (`FOR` its tag) moved with it. A report of what was done.
pub(crate) fn host_all(sp: &mut BuildingSpec, only: Option<&BTreeSet<String>>) -> Value {
    let r = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let reach = r.reach_in / 12.0 * upf;
    let pipes = pipe_systems(sp);
    let mut on = 0usize;
    let mut moved = 0usize;
    let mut kept_height = 0usize;
    let mut no_pipe: Vec<Value> = Vec::new();
    let mut moved_list: Vec<Value> = Vec::new();
    let mut by_system: BTreeMap<String, usize> = BTreeMap::new();
    let mut shifts: BTreeMap<String, Vec2> = BTreeMap::new();
    let mut max_off_in = 0.0f64;
    let picked: Vec<usize> = sp
        .mep
        .equipment
        .iter()
        .enumerate()
        .take(MAX_DEVICES)
        .filter(|(_, e)| only.is_none_or(|o| o.contains(&e.tag.trim().to_ascii_uppercase())) && is_inline(e))
        .map(|(i, _)| i)
        .collect();
    for i in picked {
        let Some(e) = sp.mep.equipment.get(i) else { continue };
        let centre = Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
        if !centre.x.is_finite() || !centre.y.is_finite() {
            continue;
        }
        let want = wanted_systems(e);
        let found = pipe_for(&sp.mep.runs, &pipes, &e.level, centre, &want, reach);
        let label = found
            .as_ref()
            .and_then(|f| sp.mep.runs.get(f.run))
            .map(|run| if run.id.is_empty() { format!("run {}", found.as_ref().map_or(0, |f| f.run) + 1) } else { run.id.clone() })
            .unwrap_or_default();
        let Some(e) = sp.mep.equipment.get_mut(i) else { continue };
        let Some(f) = found else {
            e.properties.insert(
                "REVIEW".into(),
                format!(
                    "an in-line device in no pipe: no pressure pipe of its level within {} in of where it is drawn; left there",
                    trim_num(r.reach_in)
                ),
            );
            if no_pipe.len() < MAX_LISTED {
                no_pipe.push(json!({"tag": e.tag, key::KIND: e.kind, key::LEVEL: e.level, "at": [centre.x, centre.y]}));
            }
            continue;
        };
        max_off_in = max_off_in.max(f.off / upf * 12.0);
        {
            let Hosted { moved: m, dz_ft, system, kept_height: k } = set_on_pipe(e, &f, &label, upf);
            on += 1;
            *by_system.entry(system).or_default() += 1;
            if k.is_some() {
                kept_height += 1;
            }
            if m > r.moved_in / 12.0 * upf || dz_ft.abs() * 12.0 > r.moved_in {
                moved += 1;
                if moved_list.len() < MAX_LISTED {
                    moved_list.push(json!({"tag": e.tag, key::KIND: e.kind, "plan_in": (m / upf * 12.0 * 10.0).round() / 10.0, "height_in": (dz_ft * 12.0 * 10.0).round() / 10.0}));
                }
                shifts.insert(e.tag.trim().to_ascii_uppercase(), f.at - centre);
            }
        }
    }
    // A device's connection box beside it moves with it.
    let mut boxes = 0usize;
    for b in sp.mep.equipment.iter_mut().take(MAX_DEVICES) {
        let Some(d) = b.properties.get("FOR").map(|t| t.trim().to_ascii_uppercase()).and_then(|t| shifts.get(&t).copied()) else { continue };
        if b.properties.get("DOC_OBJECT").map(String::as_str) != Some("connection") {
            continue;
        }
        b.min = [b.min[0] + d.x, b.min[1] + d.y];
        b.max = [b.max[0] + d.x, b.max[1] + d.y];
        boxes += 1;
    }
    json!({
        "rule": r.source,
        "on_pipe": on,
        "moved": moved,
        "height_kept_documented": kept_height,
        "in_no_pipe": no_pipe.len(),
        "in_no_pipe_list": no_pipe,
        "moved_list": moved_list,
        "by_system": by_system,
        "farthest_drawn_in": (max_off_in * 10.0).round() / 10.0,
        "connection_boxes_moved": boxes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::MepSystem;

    fn sys(name: &str, kind: MepKind) -> MepSystem {
        MepSystem { name: name.into(), layer: name.into(), kind, size_in: [1.0, 0.0], bottom_ft: 9.0, show: true, duct_type: None, color_index: 0 }
    }

    fn run(system: &str, pts: &[[f64; 2]], size: f64, bottom: f64) -> MepRun {
        MepRun {
            system: system.into(),
            level: "Level 1".into(),
            points: pts.to_vec(),
            size_in: [size, 0.0],
            bottoms_ft: vec![bottom; pts.len().saturating_sub(1).max(1)],
            objects: vec![],
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "default".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: "P-401".into(),
            slope_in_per_ft: 0.0,
            made: Default::default(),
            basis: String::new(),
            corrections: vec![],
            storey_points: Default::default(),
        }
    }

    fn device(tag: &str, kind: &str, name: &str, c: [f64; 2], size: f64, bottom: f64) -> MepEquipment {
        let mut e = MepEquipment {
            tag: tag.into(),
            kind: kind.into(),
            level: "Level 1".into(),
            min: [c[0] - size / 2.0, c[1] - size / 2.0],
            max: [c[0] + size / 2.0, c[1] + size / 2.0],
            bottom_ft: bottom,
            height_ft: 10.0 / 12.0,
            ..Default::default()
        };
        e.properties.insert("NAME".into(), name.into());
        e.sources.insert("elevation".into(), "rules data: ceiling_below mount".into());
        e
    }

    fn spec(runs: Vec<MepRun>, eq: Vec<MepEquipment>) -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        for (n, k) in [
            ("CW", MepKind::Pipe),
            ("HW", MepKind::Pipe),
            ("HWR", MepKind::Pipe),
            ("SAN", MepKind::Pipe),
            ("P-UG-SAN", MepKind::Pipe),
            ("SA", MepKind::Duct),
        ] {
            sp.mep.systems.push(sys(n, k));
        }
        sp.mep.runs = runs;
        sp.mep.equipment = eq;
        sp
    }

    fn mid(e: &MepEquipment) -> (Vec2, f64) {
        (Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0), e.bottom_ft + e.height_ft / 2.0)
    }

    /// The RULE: a pump drawn beside its pipe (a tag's spot, hung by its mount rule) is centred
    /// on the pipe's axis at its height, its design place kept; the pump of a recirculation
    /// system goes into the recirculating pipe, not the nearer cold water.
    #[test]
    fn an_inline_pump_drawn_by_its_pipe_is_set_on_the_pipes_axis_at_its_height() {
        let runs = vec![
            run("CW", &[[0.0, 0.0], [0.0, 200.0]], 3.0, 9.75),
            run("HWR", &[[12.0, 0.0], [12.0, 200.0]], 0.75, 9.5),
            run("SAN", &[[6.0, 0.0], [6.0, 200.0]], 4.0, -1.5),
        ];
        let p = device("CP-1", "recirculation_pump", "recirculation pump", [5.0, 100.0], 8.0, 6.67);
        let mut sp = spec(runs, vec![p]);
        let rep = host_all(&mut sp, None);
        let e = &sp.mep.equipment[0];
        let (c, z) = mid(e);
        assert!((c.x - 12.0).abs() < 1e-9 && (c.y - 100.0).abs() < 1e-9, "{c:?}");
        assert!((z - (9.5 + 0.75 / 24.0)).abs() < 1e-9, "{z}");
        assert_eq!(rep["on_pipe"], 1);
        assert_eq!(e.properties.get("AXIS").map(String::as_str), Some("along its pipe, 90 deg"));
        let corr = e.corrections.iter().find(|c| c.key == "position").expect("its design place is kept");
        assert!(corr.design.starts_with("(5.0, 100.0)"), "{}", corr.design);
        assert!(e.systems.contains(&"HWR".to_string()));
    }

    /// A device with no pipe of its kind within reach is left where drawn and reported, never
    /// set into a drain; a booster pump system stands on its own.
    #[test]
    fn a_device_with_no_pressure_pipe_in_reach_is_reported_and_a_booster_system_is_not_inline() {
        let runs = vec![
            run("SAN", &[[0.0, 0.0], [0.0, 200.0]], 4.0, -1.5),
            run("P-UG-SAN", &[[3.0, 0.0], [3.0, 200.0]], 4.0, -1.5),
            run("CW", &[[100.0, 0.0], [100.0, 200.0]], 2.0, 9.0),
        ];
        let v = device("V-1", "valve", "ball valve", [2.0, 50.0], 4.0, 8.0);
        let mut b = device("XP-4", "pump", "", [99.0, 50.0], 30.0, 0.0);
        b.properties.insert("FIXTURE".into(), "BOOSTER PUMP".into());
        let mut sp = spec(runs, vec![v.clone(), b.clone()]);
        let rep = host_all(&mut sp, None);
        assert_eq!(rep["on_pipe"], 0);
        assert_eq!(rep["in_no_pipe"], 1);
        assert_eq!(sp.mep.equipment[0].min, v.min);
        assert!(sp.mep.equipment[0].properties.contains_key("REVIEW"));
        assert_eq!(sp.mep.equipment[1], b);
    }

    /// A valve on a diagonal pipe is turned to it: its long side along the pipe; a valve whose
    /// height the documents print keeps it, the pipe's default height reported against it.
    #[test]
    fn a_valve_is_turned_to_its_pipe_and_a_printed_height_is_kept_and_reported() {
        let runs = vec![run("CW", &[[0.0, 0.0], [100.0, 100.0]], 2.0, 9.0)];
        let mut v = device("V-1", "valve", "gate valve", [50.0, 52.0], 4.0, 4.0);
        v.min = [46.0, 51.0];
        v.max = [54.0, 53.0];
        v.sources.clear();
        v.sources.insert("height".into(), "as printed (AFF)".into());
        let mut sp = spec(runs, vec![v]);
        host_all(&mut sp, None);
        let e = &sp.mep.equipment[0];
        let (c, z) = mid(e);
        assert!((c.x - 51.0).abs() < 1e-9 && (c.y - 51.0).abs() < 1e-9, "{c:?}");
        assert!((z - (4.0 + 5.0 / 12.0)).abs() < 1e-9, "{z}");
        assert!(e.properties.get("REVIEW").is_some_and(|t| t.contains("check the pipe's height")));
        // 8 x 2 turned 45 deg: (8 + 2) / 2 / sqrt 2 each way.
        let half = (e.max[0] - e.min[0]) / 2.0;
        assert!((half - 5.0 / 2f64.sqrt()).abs() < 1e-9, "{half}");
    }

    /// A height a rule or default gave (its words mentioning a detail that sets none) is no
    /// documented height: the valve goes to its pipe's centreline.
    #[test]
    fn a_default_height_that_speaks_of_a_detail_is_not_a_documented_one() {
        let runs = vec![run("HW", &[[0.0, 0.0], [200.0, 0.0]], 1.0, 9.0)];
        let mut v = device("V-2", "isolation_valve", "isolation valve", [50.0, 3.0], 3.0, 8.0);
        v.sources.clear();
        v.sources
            .insert("height".into(), "plenum: trade practice (company default): hung 3 in over the ceiling where no detail sets its height".into());
        let mut sp = spec(runs, vec![v]);
        host_all(&mut sp, None);
        let (_, z) = mid(&sp.mep.equipment[0]);
        assert!((z - (9.0 + 1.0 / 24.0)).abs() < 1e-9, "{z}");
        assert!(!sp.mep.equipment[0].properties.contains_key("REVIEW"));
    }

    /// Only the tags asked for move, and a pump's connection box moves with it.
    #[test]
    fn only_the_named_devices_move_and_their_connection_box_goes_with_them() {
        let runs = vec![run("HW", &[[0.0, 0.0], [200.0, 0.0]], 1.0, 9.0)];
        let a = device("CP-1", "recirculation_pump", "recirculation pump", [50.0, 10.0], 8.0, 6.0);
        let b = device("CP-2", "recirculation_pump", "recirculation pump", [150.0, 10.0], 8.0, 6.0);
        let mut bx = device("BOX-1", "equipment_power_box", "", [60.0, 10.0], 4.0, 6.0);
        bx.properties.insert("FOR".into(), "CP-1".into());
        bx.properties.insert("DOC_OBJECT".into(), "connection".into());
        let mut sp = spec(runs, vec![a, b.clone(), bx]);
        let only: BTreeSet<String> = ["CP-1".to_string()].into();
        let rep = host_all(&mut sp, Some(&only));
        assert_eq!(rep["on_pipe"], 1);
        assert_eq!(sp.mep.equipment[1], b);
        let (c, _) = mid(&sp.mep.equipment[2]);
        assert!((c.x - 60.0).abs() < 1e-9 && c.y.abs() < 1e-9, "{c:?}");
    }

    #[test]
    fn in_line_words_are_whole_words() {
        let mut e = device("X", "equipment", "", [0.0, 0.0], 1.0, 0.0);
        e.properties.insert("FIXTURE".into(), "VALVETRONIC".into());
        assert!(!is_inline(&e));
        e.properties.insert("FIXTURE".into(), "WATER VALVE".into());
        assert!(is_inline(&e));
        e.kind = "heat_pump".into();
        e.properties.clear();
        assert!(!is_inline(&e));
    }

    /// Q6983: the in-line kinds a fixture schedule's rows name (a water valve, a thermostatic
    /// mixing valve, a backflow preventer, a water meter: rules data `equipment.kind_by_row_words`)
    /// are in-line by their kind and name: each set in its water pipe, on its axis at its
    /// centreline, never in the waste beside it.
    #[test]
    fn a_scheduled_valve_or_meter_row_is_set_in_its_water_pipe() {
        let runs = vec![run("CW", &[[0.0, 0.0], [600.0, 0.0]], 3.0, 9.0), run("SAN", &[[0.0, 20.0], [600.0, 20.0]], 3.0, 9.0)];
        let eq = vec![
            device("XV", "water_valve", "WATER VALVE", [100.0, 12.0], 6.0, 5.0),
            device("MV-2", "mixing_valve", "THERMOSTATIC MIXING VALVE", [250.0, 10.0], 12.0, 5.0),
            device("RPZ-1", "backflow_preventer", "BACKFLOW PREVENTER", [400.0, 8.0], 24.0, 1.0),
            device("M-9", "water_meter", "WATER METER", [550.0, 9.0], 15.0, 1.0),
        ];
        let mut sp = spec(runs, eq);
        let rep = host_all(&mut sp, None);
        assert_eq!(rep["on_pipe"], json!(4), "{rep:#}");
        for e in &sp.mep.equipment {
            let (c, mid) = mid(e);
            assert!(c.y.abs() < 1e-6, "{} on the CW axis: {c:?}", e.tag);
            assert!((mid - (9.0 + 3.0 / 24.0)).abs() < 1e-6, "{} at its centreline: {mid}", e.tag);
            assert!(e.systems.iter().any(|y| y == "CW"), "{}: {:?}", e.tag, e.systems);
        }
    }

    /// Q6983: a domestic water device is in the water it serves, never the sprinkler pipe or the
    /// drain passing it. The runs ending by a water valve drawn 2 in off a sprinkler pipe (and 15
    /// in off its cold water) and by a mixing valve beside a drain joined them to both; their own
    /// systems by their kind (rules data `equipment.systems_by_kind`) take the others off, so the
    /// valve goes into the cold water and the mixing valve into the hot (before: the sprinkler
    /// pipe, the nearer).
    #[test]
    fn a_water_valve_goes_into_its_water_not_the_nearer_sprinkler_pipe() {
        let runs = vec![
            run("FP", &[[0.0, 0.0], [600.0, 0.0]], 1.0, 9.0),
            run("CW", &[[0.0, 15.0], [600.0, 15.0]], 3.0, 8.5),
            run("HW", &[[0.0, -10.0], [600.0, -10.0]], 3.0, 8.5),
            run("SAN", &[[300.0, 2.0], [300.0, 60.0]], 2.0, 0.0),
        ];
        let mut wv = device("XV", "water_valve", "WATER VALVE", [100.0, 2.0], 6.0, 8.5);
        wv.systems = vec!["FP".into(), "CW".into()];
        let mut mv = device("MV-2", "mixing_valve", "THERMOSTATIC MIXING VALVE", [300.0, -2.0], 12.0, 8.5);
        mv.systems = vec!["SAN".into(), "HW".into()];
        let mut sp = spec(runs, vec![wv, mv]);
        sp.mep.systems.push(sys("FP", MepKind::Pipe));
        for e in &mut sp.mep.equipment {
            e.sources.insert("schedule".into(), "P-0 PLUMBING FIXTURE SCHEDULE".into());
        }
        let owned = crate::cmd::schedequip::own_systems(&mut sp);
        assert_eq!(owned.changed, 2, "{owned:?}");
        assert_eq!(sp.mep.equipment[0].systems, ["CW"], "the sprinkler pipe taken off");
        assert_eq!(sp.mep.equipment[1].systems, ["HW"], "the drain taken off");
        let rep = host_all(&mut sp, None);
        assert_eq!(rep["on_pipe"], json!(2), "{rep:#}");
        let (c, _) = mid(&sp.mep.equipment[0]);
        assert!((c.y - 15.0).abs() < 1e-6, "the water valve on the CW axis: {c:?}");
        let (c, _) = mid(&sp.mep.equipment[1]);
        assert!((c.y + 10.0).abs() < 1e-6, "the mixing valve on the HW axis: {c:?}");
    }
}
