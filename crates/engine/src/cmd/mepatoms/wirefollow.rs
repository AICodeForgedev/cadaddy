//! A run's wires follow its raceway (Q6851).
//!
//! The build lays a run's conductors (each phase, neutral and ground one piece spanning the run)
//! along the run's path, box to box, through the sticks it cut from the same path. A person who
//! then lays the sticks again by hand (moves one, cuts it again, takes it out and lays new
//! straight pieces round an opening) used to leave the conductors on the old path: on a corrected
//! 4-storey model 387 conductors of 127 re-laid receptacle runs still crossed window glass. In
//! the field the wire is pulled after the raceway is complete between its boxes (NEC 300.18(A)),
//! so it is wherever the raceway is. Now:
//!
//! - **After every command** that moved, made, copied or erased a stick of a run, the wires of
//!   that run (and of no other) are laid again along the run's sticks as they now stand: from
//!   the wire's own end in its box, stick to stick, to its other end. Each wire's length changes
//!   by what its path gained or lost (its makeup at the boxes is kept), the length the build
//!   gave it is kept beside (`design:length_ft`) with the reason (`relaid`). A gap left between
//!   the sticks (a raceway not closed) is crossed straight and the wire says so (`review`).
//! - **A wire the command moved itself** (a person laid it by hand) stays as the person left it,
//!   and a run the command laid out itself (a build, a routing: its wires made with its sticks)
//!   is left as laid.
//! - **`conduit.rewire`** lays one run's conductors again along its present raceway (named by
//!   the run or any piece of it), or every run whose conductors leave their raceway (`all`), no
//!   other run touched: for a model edited before the wires followed.
//! - **The check** ([`check`]): every wire lies inside its run's sticks end to end (each corner
//!   and every few inches along it within the stick's radius and 1/4 in).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::Vec3;
use serde_json::{Value, json};

use super::super::propfill::WithNote;
use super::super::{CommandSpec, bad, bool_param};
use crate::{Result, Session};

/// Most model pieces looked at, runs followed in one command, sticks and wires of one run, points
/// of one laid wire, samples kept (hostile models).
const MAX_PIECES: usize = 2_000_000;
const MAX_RUNS: usize = 100_000;
const MAX_STICKS: usize = 2_000;
const MAX_WIRES: usize = 2_000;
const MAX_POINTS: usize = 20_000;
const MAX_SAMPLES: usize = 12;
/// Most points the check looks at along one wire.
const MAX_ALONG: usize = 64;
/// The rule every change here cites.
pub(crate) const RULE: &str = "a run's conductors are pulled through its raceway once it is complete between its boxes: laid again along its sticks whenever a stick of the run is moved, cut again, copied or erased (NEC 300.18(A); Q6851)";
/// The words of the review on a wire whose raceway has a gap (a review this pass wrote itself
/// begins with them, so a later pass can take it back).
const GAP_WORDS: &str = "its raceway is not closed between its boxes";
const GONE_WORDS: &str = "its raceway was taken away";

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

fn part(e: &Entity) -> Option<&str> {
    super::super::bimlook::made_tag(e, "part")
}

fn is_stick(e: &Entity) -> bool {
    part(e) == Some("atom:conduit")
}

fn is_wire(e: &Entity) -> bool {
    part(e) == Some("atom:wire")
}

/// The run a piece was cut with, read cheaply: its build id (`<run>/<kind><n>`) before the last
/// `/`; a piece with no build id, its `run` property.
fn run_key(e: &Entity) -> Option<String> {
    if let Some((r, _)) = super::super::bimlook::made_tag(e, "mepid").and_then(|id| id.rsplit_once('/'))
        && !r.trim().is_empty()
    {
        return Some(r.to_string());
    }
    let r = text(&props::read(&e.common.xdata), "run");
    (!r.trim().is_empty()).then_some(r)
}

/// Whether a wire is a pigtail (it stays in its box: no run's conductor).
fn is_pigtail(e: &Entity) -> bool {
    props::read(&e.common.xdata).get("pigtail_of").is_some()
}

/// The run a stick or a wire belongs to; none for a pigtail or a piece of no run.
fn run_of(e: &Entity) -> Option<String> {
    if is_wire(e) && is_pigtail(e) {
        return None;
    }
    run_key(e)
}

/// A body of tubes as its centreline (each tube's ring centres, a corner two tubes share once),
/// its radius and its tubes' sides.
fn line_of(e: &Entity) -> Option<(Vec<Vec3>, f64, u32)> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let (segs, r, sides) = super::follow::segments(m)?;
    let mut pts: Vec<Vec3> = Vec::with_capacity(segs.len() + 1);
    for (a, b) in segs {
        if pts.last().is_none_or(|q| (*q - a).len() > 1e-6 * (1.0 + a.len())) {
            pts.push(a);
        }
        pts.push(b);
    }
    (pts.len() >= 2).then_some((pts, r, sides))
}

fn path_len(pts: &[Vec3]) -> f64 {
    pts.windows(2).map(|w| if let [a, b] = w { (*b - *a).len() } else { 0.0 }).sum()
}

fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    super::supportfollow::to_segment(p, a, b).0
}

fn to_line(p: Vec3, line: &[Vec3]) -> f64 {
    match line {
        [one] => (p - *one).len(),
        _ => line.windows(2).map(|w| if let [a, b] = w { to_segment(p, *a, *b) } else { f64::INFINITY }).fold(f64::INFINITY, f64::min),
    }
}

/// A wire's path laid along its raceway: its points, and the gaps (drawing units) it crosses
/// between sticks wider than the joint tolerance.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Laid {
    pub pts: Vec<Vec3>,
    pub gaps: Vec<f64>,
}

/// The path through every stick of `lines` (each a centreline) from the raceway's end nearest
/// `from` (where the wire starts), stick to stick by the nearest end: each next stick the one
/// whose end is nearest where the last one ended, turned to run on from there. Ends within `tol`
/// of each other are one joint; a wider step is a gap, crossed straight. The wire runs the whole
/// raceway, box to box: its ends are the raceway's. `None`: no sticks.
pub(crate) fn stitch(lines: &[Vec<Vec3>], from: Vec3, tol: f64) -> Option<Laid> {
    let lines: Vec<&Vec<Vec3>> = lines.iter().filter(|l| l.len() >= 2).take(MAX_STICKS).collect();
    if lines.is_empty() {
        return None;
    }
    let ends = |l: &Vec<Vec3>| (l.first().copied().unwrap_or(Vec3::ZERO), l.last().copied().unwrap_or(Vec3::ZERO));
    let mut used = vec![false; lines.len()];
    let mut out = Laid::default();
    let mut at = from;
    for _ in 0..lines.len() {
        // The unused stick with an end nearest `at`: (index, reversed, distance).
        let mut best: Option<(usize, bool, f64)> = None;
        for (i, l) in lines.iter().enumerate() {
            if used.get(i).copied().unwrap_or(true) {
                continue;
            }
            let (a, b) = ends(l);
            for (rev, p) in [(false, a), (true, b)] {
                let dd = (p - at).len();
                if best.is_none_or(|x| dd < x.2) {
                    best = Some((i, rev, dd));
                }
            }
        }
        let Some((i, rev, dd)) = best else { break };
        if let Some(u) = used.get_mut(i) {
            *u = true;
        }
        if !out.pts.is_empty() && dd > tol {
            out.gaps.push(dd);
        }
        let Some(l) = lines.get(i) else { continue };
        let pts: Vec<Vec3> = if rev { l.iter().rev().copied().collect() } else { l.to_vec() };
        for p in pts {
            if out.pts.last().is_none_or(|q| (*q - p).len() > 1e-6 * (1.0 + p.len())) && out.pts.len() < MAX_POINTS {
                out.pts.push(p);
            }
        }
        at = out.pts.last().copied().unwrap_or(at);
    }
    (out.pts.len() >= 2).then_some(out)
}

/// Whether two paths are the same within `eps`: each one's points and the middle of each of its
/// legs on the other.
fn same_path(a: &[Vec3], b: &[Vec3], eps: f64) -> bool {
    let on = |x: &[Vec3], y: &[Vec3]| {
        x.iter().all(|p| to_line(*p, y) <= eps) && x.windows(2).all(|w| if let [p, q] = w { to_line((*p + *q) * 0.5, y) <= eps } else { true })
    };
    on(a, b) && on(b, a)
}

fn feet_text(v: f64) -> String {
    format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Wire `e` laid along `laid`: its new body and properties; `None` when it already lies there.
fn relaid_wire(e: &Entity, laid: &Laid, upf: f64) -> Option<(Mesh, Props)> {
    let (old, r, sides) = line_of(e)?;
    let mut ps = props::read(&e.common.xdata);
    let review = text(&ps, "review");
    let ours = review.starts_with(GAP_WORDS) || review.starts_with(GONE_WORDS);
    let eps = upf / 96.0;
    if same_path(&old, &laid.pts, eps) && (ours || review.is_empty()) == laid.gaps.is_empty() {
        return None;
    }
    let (old_len, new_len) = (path_len(&old), path_len(&laid.pts));
    let len_ft = text(&ps, "length_ft").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(old_len / upf);
    // Its makeup at the boxes (what its length holds beyond its path) kept.
    let makeup = (len_ft - old_len / upf).max(0.0);
    let ft = new_len / upf + makeup;
    if ps.get("design:length_ft").is_none() {
        ps.set(
            "design:length_ft",
            Prop::new(feet_text(len_ft), Source::computed())
                .with_unit("ft")
                .with_note("its length as the run was first laid, before its raceway was laid again"),
        );
    }
    ps.set("length_ft", Prop::new(feet_text(ft), Source::computed()).with_unit("ft"));
    ps.set("relaid", Prop::new(format!("laid again along its raceway as it now runs ({:.1} ft -> {:.1} ft)", len_ft, ft), super::rule_source(RULE)));
    if laid.gaps.is_empty() {
        if ours {
            ps.remove("review");
        }
    } else {
        let widest = laid.gaps.iter().copied().fold(0.0, f64::max);
        ps.set(
            "review",
            Prop::new(
                format!(
                    "{GAP_WORDS}: {} gap(s) between its sticks, the widest {:.1} in; the conductors cross them straight until the raceway is closed",
                    laid.gaps.len(),
                    widest / upf * 12.0
                ),
                super::rule_source(RULE),
            ),
        );
    }
    let segs: Vec<(Vec3, Vec3)> = laid.pts.windows(2).filter_map(|w| if let [a, b] = w { Some((*a, *b)) } else { None }).collect();
    let mesh = super::follow::tubes(&segs, r, sides);
    if mesh.faces.is_empty() {
        return None;
    }
    // Its height follows its body (over the floor its old body and elevation gave).
    if let (Some(el), Some((z0, z1)), Some((o0, _))) = (
        text(&ps, "elevation").parse::<f64>().ok().filter(|v| v.is_finite()),
        super::build::z_range(&mesh),
        e_mesh(e).and_then(super::build::z_range),
    ) {
        let floor = o0 - el * upf;
        for (k, p) in super::build::elevation_props(z0, z1, floor, upf, false, &Source::computed()) {
            ps.set(k, p);
        }
    }
    Some((mesh, ps))
}

fn e_mesh(e: &Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

/// The sticks and wires of runs, by run name.
#[derive(Default)]
struct Runs {
    sticks: BTreeMap<String, Vec<Handle>>,
    wires: BTreeMap<String, Vec<Handle>>,
}

/// The sticks and wires of the runs `want` (every run: `None`), one look over the model.
fn runs_of(d: &Drawing, want: Option<&BTreeSet<String>>) -> Runs {
    let mut out = Runs::default();
    for e in d.model.iter().take(MAX_PIECES) {
        let (stick, wire) = (is_stick(e), is_wire(e));
        if !(stick || wire) {
            continue;
        }
        let Some(r) = run_key(e) else { continue };
        if want.is_some_and(|w| !w.contains(&r)) || (wire && is_pigtail(e)) {
            continue;
        }
        let list = if stick { out.sticks.entry(r).or_default() } else { out.wires.entry(r).or_default() };
        if list.len() < MAX_STICKS.max(MAX_WIRES) {
            list.push(e.handle);
        }
    }
    out
}

/// How far apart two stick ends may stand and still be one joint (drawing units).
fn joint_tol(upf: f64, r: f64) -> f64 {
    let t = super::rules().joint_tol_in;
    let t = if t.is_finite() { t.max(0.0) } else { 1.0 };
    (t / 12.0 * upf).max(r * 2.0) + upf / 48.0
}

/// What laying runs' wires again did.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Rewired {
    pub runs: usize,
    pub wires: usize,
    /// Wires left crossing a gap in their raceway, and wires whose raceway is gone.
    pub gaps: usize,
    pub no_raceway: usize,
    pub ft_before: f64,
    pub ft_after: f64,
}

impl Rewired {
    pub(crate) fn json(&self) -> Value {
        json!({
            "runs": self.runs, "wiresRelaid": self.wires, "wiresAcrossGaps": self.gaps, "wiresNoRaceway": self.no_raceway,
            "wireFtBefore": (self.ft_before * 10.0).round() / 10.0, "wireFtAfter": (self.ft_after * 10.0).round() / 10.0, "rule": RULE,
        })
    }
}

/// One wire's new body and properties.
type Change = (Handle, Mesh, Props);

/// The wires of `runs` laid again along their sticks in `d`, but `skip` (wires a person laid by
/// hand): what it does and the changes ([`apply`] writes them).
fn plan(d: &Drawing, runs: &Runs, skip: &HashSet<Handle>) -> (Rewired, Vec<Change>) {
    let upf = super::follow::upf_of(d);
    let mut done = Rewired::default();
    let mut changes: Vec<Change> = Vec::new();
    for (run, wires) in runs.wires.iter().take(MAX_RUNS) {
        let mut lines: Vec<Vec<Vec3>> = Vec::new();
        let mut r = 0.0_f64;
        for h in runs.sticks.get(run).into_iter().flatten() {
            if let Some((l, rr, _)) = d.model.get(*h).and_then(|e| line_of(e)) {
                r = r.max(rr);
                lines.push(l);
            }
        }
        let tol = joint_tol(upf, r);
        let mut any = false;
        for h in wires.iter().take(MAX_WIRES) {
            if skip.contains(h) {
                continue;
            }
            let Some(e) = d.model.get(*h) else { continue };
            let Some((old, _, _)) = line_of(e) else { continue };
            let Some(from) = old.first().copied() else { continue };
            let Some(laid) = stitch(&lines, from, tol) else {
                // Every stick of its run taken away: the wire left, said so.
                let mut ps = props::read(&e.common.xdata);
                if text(&ps, "review").is_empty() {
                    ps.set("review", Prop::new(format!("{GONE_WORDS}: no stick of its run is left"), super::rule_source(RULE)));
                    if let Some(m) = e_mesh(e) {
                        changes.push((*h, m.clone(), ps));
                    }
                    done.no_raceway += 1;
                }
                continue;
            };
            let Some((m, ps)) = relaid_wire(e, &laid, upf) else { continue };
            let was = text(&props::read(&e.common.xdata), "length_ft").parse::<f64>().unwrap_or(0.0);
            let now = text(&ps, "length_ft").parse::<f64>().unwrap_or(0.0);
            done.ft_before += was;
            done.ft_after += now;
            done.wires += 1;
            done.gaps += usize::from(!laid.gaps.is_empty());
            any = true;
            changes.push((*h, m, ps));
        }
        done.runs += usize::from(any);
    }
    (done, changes)
}

fn apply(d: &mut Drawing, changes: Vec<Change>) {
    for (h, m, ps) in changes {
        let _ = d.modify_entity(h, |e| {
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
            e.kind = EntityKind::Mesh(m);
        });
    }
}

/// The wires the command made or moved itself (read before any follow-up changes the model).
pub(crate) fn touched_wires(before: &Drawing, d: &Drawing) -> HashSet<Handle> {
    let (added, modified, _) = before.model.changes(&d.model);
    added.iter().chain(modified.iter()).take(MAX_PIECES).filter(|h| d.model.get(**h).is_some_and(|e| is_wire(e))).copied().collect()
}

/// After a command (and the follow-ups before this one): the wires of every run a stick of which
/// was moved, made, copied or erased laid again along the run's sticks; `hand`: the wires the
/// command made or moved itself.
pub(crate) fn after_command(s: &mut Session, before: &Drawing, hand: &HashSet<Handle>) {
    let Ok(st) = s.state() else { return };
    let d = st.doc.clone();
    let (added, modified, erased) = before.model.changes(&d.model);
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    for h in modified.iter().take(MAX_PIECES) {
        let (Some(a), Some(b)) = (before.model.get(*h), d.model.get(*h)) else { continue };
        if !is_stick(b) {
            continue;
        }
        let same = match (e_mesh(a), e_mesh(b)) {
            (Some(x), Some(y)) => x.vertices == y.vertices,
            _ => true,
        };
        if !same && let Some(r) = run_of(b) {
            seeds.insert(r);
        }
    }
    // Runs whose wires were made with them (a build, a routing, a split box's joining run) are
    // laid out already.
    let mut laid_out: HashSet<String> = HashSet::new();
    for h in added.iter().take(MAX_PIECES) {
        let Some(e) = d.model.get(*h) else { continue };
        if is_wire(e) {
            if let Some(r) = run_of(e) {
                laid_out.insert(r);
            }
        } else if is_stick(e)
            && let Some(r) = run_of(e)
        {
            seeds.insert(r);
        }
    }
    for h in erased.iter().take(MAX_PIECES) {
        if let Some(e) = before.model.get(*h).filter(|e| is_stick(e))
            && let Some(r) = run_of(e)
        {
            seeds.insert(r);
        }
    }
    seeds.retain(|r| !laid_out.contains(r));
    if seeds.is_empty() {
        return;
    }
    let runs = runs_of(&d, Some(&seeds));
    if runs.wires.is_empty() {
        return;
    }
    let (done, changes) = plan(&d, &runs, hand);
    if changes.is_empty() {
        return;
    }
    let Ok(dm) = s.doc_mut() else { return };
    apply(dm, changes);
    s.echo(format!(
        "{} run(s)' wires laid again along their raceway: {} wire(s), {:.1} ft -> {:.1} ft{}",
        done.runs,
        done.wires,
        done.ft_before,
        done.ft_after,
        if done.gaps > 0 { format!("; {} cross a gap between sticks (a review)", done.gaps) } else { String::new() }
    ));
}

/// What the check found.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Checked {
    pub runs: usize,
    pub wires: usize,
    /// Wires leaving their run's sticks somewhere along them, and how far (feet, sampled).
    pub outside: usize,
    pub outside_ft: f64,
    /// Wires of a run with no stick left.
    pub no_raceway: usize,
    /// The runs whose wires leave their sticks.
    pub runs_outside: BTreeSet<String>,
    pub samples: Vec<String>,
}

impl Checked {
    pub(crate) fn json(&self) -> Value {
        json!({
            "runs": self.runs, "wires": self.wires, "wiresOutside": self.outside, "wireFtOutside": (self.outside_ft * 10.0).round() / 10.0,
            "runsOutside": self.runs_outside.len(), "wiresNoRaceway": self.no_raceway, "samples": self.samples, "rule": RULE,
        })
    }
}

/// The check of runs `runs` of `d`: every wire inside its run's sticks (module doc).
fn check_runs(d: &Drawing, runs: &Runs) -> Checked {
    let upf = super::follow::upf_of(d);
    let mut out = Checked::default();
    for (run, wires) in runs.wires.iter().take(MAX_RUNS) {
        let sticks: Vec<(Vec<Vec3>, f64)> =
            runs.sticks.get(run).into_iter().flatten().filter_map(|h| d.model.get(*h).and_then(|e| line_of(e))).map(|(l, r, _)| (l, r)).collect();
        out.runs += 1;
        let mut bad_run = false;
        for h in wires.iter().take(MAX_WIRES) {
            let Some((line, _, _)) = d.model.get(*h).and_then(|e| line_of(e)) else { continue };
            out.wires += 1;
            if sticks.is_empty() {
                out.no_raceway += 1;
                continue;
            }
            let inside = |p: Vec3| sticks.iter().any(|(l, r)| to_line(p, l) <= *r + upf / 48.0);
            // Each corner, and points along each leg (at most MAX_ALONG along the wire).
            let total = path_len(&line);
            let step = (upf / 4.0).max(total / MAX_ALONG as f64).max(1e-9);
            let mut off = 0.0;
            let mut first_off: Option<Vec3> = None;
            for w in line.windows(2) {
                let [a, b] = w else { continue };
                let len = (*b - *a).len();
                let n = ((len / step).ceil() as usize).clamp(1, MAX_ALONG);
                for k in 0..=n {
                    let p = *a + (*b - *a) * (k as f64 / n as f64);
                    if !inside(p) {
                        if k < n {
                            off += len / n as f64;
                        }
                        first_off.get_or_insert(p);
                    }
                }
            }
            if let Some(p) = first_off {
                out.outside += 1;
                out.outside_ft += off / upf;
                bad_run = true;
                if out.samples.len() < MAX_SAMPLES {
                    out.samples.push(format!(
                        "run {run}: wire {} leaves its raceway at {:.1},{:.1},{:.1} ft",
                        h.hex(),
                        p.x / upf,
                        p.y / upf,
                        p.z / upf
                    ));
                }
            }
        }
        if bad_run {
            out.runs_outside.insert(run.clone());
        }
    }
    out
}

/// The check of every run of `d` (module doc).
pub(crate) fn check(d: &Drawing) -> Checked {
    check_runs(d, &runs_of(d, None))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new("conduit.rewire", "Rewire Run", run_rewire).params(
        "{run?: name (a piece's `run` property), handle?: hex (any piece of the run: a stick, a fitting, a wire), all?: bool (every run whose wires leave their raceway), dry_run?: bool} → {runs: [name], rewired: {runs, wiresRelaid, wiresAcrossGaps, wiresNoRaceway, wireFtBefore, wireFtAfter}, check: {before, after (none on a dry run)}}: the conductors of one run laid again along its raceway as it now stands (box to box, through its sticks), every other run untouched; each wire's length follows its path (its makeup kept), the build's length kept beside it (`design:length_ft`) with the reason (`relaid`); a gap between sticks is crossed straight and marked for review. The wires follow their sticks after every edit by themselves: this is for a model edited before they did",
    )]
}

fn run_rewire(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "conduit.rewire";
    let all = bool_param(C, p, "all")?.unwrap_or(false);
    let dry = bool_param(C, p, "dry_run")?.unwrap_or(false);
    let run = match p.get("run") {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) if !t.trim().is_empty() && t.len() <= 300 => Some(t.trim().to_string()),
        Some(_) => return Err(bad(C, "`run` must be a run's name (up to 300 characters)")),
    };
    let handle = match p.get("handle") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str().and_then(Handle::parse_hex).ok_or_else(|| bad(C, "`handle` must be a hex handle"))?),
    };
    let d = s.doc()?;
    let want: BTreeSet<String> = match (run, handle, all) {
        (Some(r), None, false) => BTreeSet::from([r]),
        (None, Some(h), false) => {
            let e = d.model.get(h).ok_or_else(|| bad(C, format!("there is no object {} in the model", h.hex())))?;
            let r = run_of(e).ok_or_else(|| bad(C, format!("{} is not a piece of a run (no `run` property)", h.hex())))?;
            BTreeSet::from([r])
        }
        (None, None, true) => check(d).runs_outside,
        _ => return Err(bad(C, "name one run (`run` or `handle`), or give `all: true`")),
    };
    let runs = runs_of(d, Some(&want));
    if !all && runs.wires.is_empty() && runs.sticks.is_empty() {
        return Err(bad(C, format!("no piece of the model is on run {}", want.iter().next().cloned().unwrap_or_default())));
    }
    let before = check_runs(d, &runs);
    let (done, changes) = plan(d, &runs, &HashSet::new());
    let (done, after) = if dry {
        (done, None)
    } else if changes.is_empty() {
        (done, Some(before.clone()))
    } else {
        let dm = s.doc_mut()?;
        apply(dm, changes);
        let after = check_runs(dm, &runs);
        if done.wires + done.no_raceway > 0 {
            s.touch();
            s.echo(format!("{} run(s)' wires laid again along their raceway: {} wire(s)", done.runs, done.wires));
        }
        (done, Some(after))
    };
    Ok(json!({
        "runs": want.iter().take(5_000).collect::<Vec<_>>(),
        "rewired": done.json(),
        "check": {"before": before.json(), "after": after.map(|a| a.json())},
        "dry_run": dry,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn a_detour_is_stitched_stick_to_stick_whatever_way_each_was_drawn() {
        // Round an opening: in along x, up and over, back down, out along x; the middle sticks
        // drawn backwards and listed out of order.
        let lines = vec![
            vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)],
            vec![v(10.0, 18.0, 0.0), v(30.0, 18.0, 0.0)],
            vec![v(10.0, 0.0, 0.0), v(10.0, 18.0, 0.0)],
            vec![v(40.0, 0.0, 0.0), v(30.0, 0.0, 0.0)],
            vec![v(30.0, 0.0, 0.0), v(30.0, 18.0, 0.0)],
        ];
        let l = stitch(&lines, v(0.0, 0.0, 0.0), 1.0).expect("laid");
        assert!(l.gaps.is_empty(), "{l:?}");
        assert_eq!(l.pts, vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 18.0, 0.0), v(30.0, 18.0, 0.0), v(30.0, 0.0, 0.0), v(40.0, 0.0, 0.0)]);
        assert!((path_len(&l.pts) - 76.0).abs() < 1e-9);
        // Started from the other end (a wire drawn the other way), the same path reversed; a wire
        // moved off its raceway still starts at the raceway's end nearest it.
        let r = stitch(&lines, v(41.0, -24.0, -24.0), 1.0).expect("laid");
        assert_eq!(r.pts, l.pts.iter().rev().copied().collect::<Vec<_>>());
    }

    #[test]
    fn a_gap_between_sticks_is_crossed_and_counted() {
        let lines = vec![vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)], vec![v(16.0, 0.0, 0.0), v(30.0, 0.0, 0.0)]];
        let l = stitch(&lines, v(0.0, 0.0, 0.0), 1.0).expect("laid");
        assert_eq!(l.gaps, vec![6.0]);
        assert_eq!(l.pts.len(), 4);
        // A joint within the tolerance is no gap.
        let lines = vec![vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)], vec![v(10.5, 0.0, 0.0), v(30.0, 0.0, 0.0)]];
        assert!(stitch(&lines, v(0.0, 0.0, 0.0), 1.0).expect("laid").gaps.is_empty());
        assert!(stitch(&[], v(0.0, 0.0, 0.0), 1.0).is_none());
    }

    #[test]
    fn the_same_path_drawn_with_extra_points_is_the_same() {
        let a = vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 5.0, 0.0)];
        let b = vec![v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 5.0, 0.0)];
        assert!(same_path(&a, &b, 0.1));
        let c = vec![v(0.0, 0.0, 0.0), v(10.0, 5.0, 0.0)];
        assert!(!same_path(&a, &c, 0.1));
    }
}
