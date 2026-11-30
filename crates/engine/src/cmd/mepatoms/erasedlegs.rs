//! A leg of a run erased by hand stays erased (Q6926).
//!
//! The spec keeps each routed run's path, and every re-cut of the pieces ([`cut_pieces`], after
//! `conduit.reroute_run`, `conduit.add_run`, `conduit.run_edits`, `conduit.reroute`, a reseat)
//! cuts every run again from it. A stick a person or an agent erased afterwards came back from
//! the stored path with a new handle: on a whole building one rerouted run brought back 8 sticks
//! and their fittings, 3 of them on an erased riser line, 2 exposed in a guest room. Now:
//!
//! - **An erased stick is recorded with its run** ([`after_command`]): a command that took a
//!   run's stick away and laid none itself (a plain ERASE, `element.delete`, a cut of the model)
//!   keeps the stick's line under its run's name (`route/erased-legs.json`).
//! - **A re-cut lays only the run's current sticks** ([`leave_out`]): a new stick of that run
//!   lying along an erased leg is not laid, nor the fittings, straps and boxes that would hold
//!   only it; the run's wires stay as the cut laid them (their raceway has the gap the person
//!   left). A run laid again by name (`conduit.reroute_run`) is laid whole: its old erasures go
//!   with its old path.
//! - **The current sticks win** ([`current`]): a leg a stick of the run lies along again (OOPS,
//!   a stick put back) is no longer erased. A stick made by hand (a copy, `element.add`) stays
//!   through the cut, and nothing is laid again where it stands. The spec's path stays as the
//!   design's; the record is the correction beside it.
//!
//! [`cut_pieces`]: super::super::conduitroute::cut_pieces

use std::collections::{BTreeSet, HashMap, HashSet};

use cadaddy_doc::props::{self, Prop};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::Vec3;
use cadaddy_mepfix::key;
use serde::{Deserialize, Serialize};

/// Where the erased legs are kept among the drawing's embedded files.
pub(crate) const FILE: &str = "route/erased-legs.json";
/// The rule every leg left out cites.
pub(crate) const RULE: &str = "a run re-cut lays only the run's current sticks: a leg whose sticks were erased is gone and is never laid again from the stored run path (Q6926)";
/// Most legs kept, points kept of one leg, pieces looked at in one pass (hostile models).
const MAX_LEGS: usize = 50_000;
const MAX_POINTS: usize = 64;
const MAX_LOOK: usize = 2_000_000;
/// The pieces that make a run's travel: a leg is theirs.
const STICKS: [&str; 2] = ["conduit", "cable"];
/// How much of a stick's length lying along a leg makes it that leg's (a share).
const ALONG_SHARE: f64 = 0.5;
/// Points each straight piece of a stick is looked at (its ends among them).
const SAMPLES: usize = 8;

/// One erased leg: the run it was of (its name before the chain's `#`), its centreline (drawing
/// units, the model as it stands) and its radius.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Leg {
    pub run: String,
    pub pts: Vec<[f64; 3]>,
    pub r: f64,
}

fn text(e: &Entity, k: &str) -> String {
    props::read(&e.common.xdata).get(k).map(Prop::text).unwrap_or_default()
}

fn mesh_of(e: &Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

/// What a piece of the electrical model is (`conduit`, `strap`, …), by its build tag.
fn kind_of(e: &Entity) -> Option<&str> {
    super::super::bimlook::made_tag(e, "part").and_then(|p| p.strip_prefix("atom:"))
}

fn is_stick(e: &Entity) -> bool {
    kind_of(e).is_some_and(|k| STICKS.contains(&k))
}

/// A piece's run as the spec names it: its `run` before the chain's place (`…#2`).
pub(crate) fn run_base(run: &str) -> &str {
    run.rsplit_once('#').map_or(run, |(b, k)| if k.chars().all(|c| c.is_ascii_digit()) { b } else { run })
}

/// A stick's leg: its run and its centreline. `None`: no run, or not a body of tubes.
fn leg_of(e: &Entity) -> Option<Leg> {
    let run = text(e, "run");
    let base = run_base(run.trim());
    if base.is_empty() {
        return None;
    }
    let (segs, r, _) = super::follow::segments(mesh_of(e)?)?;
    let mut pts: Vec<[f64; 3]> = Vec::new();
    for (a, b) in segs.iter().take(MAX_POINTS) {
        if pts.last().is_none_or(|q| (Vec3::new(q[0], q[1], q[2]) - *a).len() > 1e-9) {
            pts.push([a.x, a.y, a.z]);
        }
        pts.push([b.x, b.y, b.z]);
    }
    (pts.len() >= 2 && pts.iter().flatten().all(|v| v.is_finite())).then(|| Leg { run: base.to_string(), pts, r })
}

fn line(l: &Leg) -> Vec<Vec3> {
    l.pts.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect()
}

/// The legs `d` keeps erased.
pub(crate) fn stored(d: &Drawing) -> Vec<Leg> {
    d.embedded.get(FILE).and_then(|b| serde_json::from_slice::<Vec<Leg>>(b).ok()).unwrap_or_default().into_iter().take(MAX_LEGS).collect()
}

/// Keep `legs` as `d`'s erased legs (none: the file goes).
pub(crate) fn store(d: &mut Drawing, legs: &[Leg]) {
    if legs.is_empty() {
        d.embedded.remove(FILE);
        return;
    }
    if let Ok(b) = serde_json::to_vec(&legs[..legs.len().min(MAX_LEGS)]) {
        d.embedded.insert(FILE.into(), std::sync::Arc::new(b));
    }
}

/// The share of centreline `pts` lying within `tol` of centreline `of`.
fn share_along(pts: &[Vec3], of: &[Vec3], tol: f64) -> f64 {
    let near = |p: Vec3| of.windows(2).any(|w| matches!(w, [a, b] if super::supportfollow::to_segment(p, *a, *b).0 <= tol));
    let (mut on, mut all) = (0.0, 0.0);
    for w in pts.windows(2) {
        let [a, b] = w else { continue };
        let len = (*b - *a).len();
        if !(len > 1e-9 && len.is_finite()) {
            continue;
        }
        let hits = (0..=SAMPLES).filter(|k| near(*a + (*b - *a) * (*k as f64 / SAMPLES as f64))).count();
        on += len * hits as f64 / (SAMPLES + 1) as f64;
        all += len;
    }
    if all > 0.0 { on / all } else { 0.0 }
}

/// The tolerance two centrelines of sticks of radii `r1` and `r2` lie along each other within
/// (a quarter inch past the larger radius).
fn tol(r1: f64, r2: f64, upf: f64) -> f64 {
    r1.max(r2) + upf / 48.0
}

/// The sticks a command erased while laying no piece of its own: the legs to keep erased. A
/// command that laid pieces itself (a build, a routing, a re-cut, a copy) is laying the runs, not
/// taking legs out.
pub(crate) fn erased_by_hand(before: &Drawing, now: &Drawing) -> Vec<Leg> {
    let (added, _, erased) = before.model.changes(&now.model);
    if erased.is_empty()
        || !erased.iter().take(MAX_LOOK).any(|h| before.model.get(*h).is_some_and(|e| is_stick(e)))
        || added.iter().take(MAX_LOOK).any(|h| now.model.get(*h).is_some_and(|e| super::is_atom(e)))
    {
        return Vec::new();
    }
    // A stick made by hand was never on the stored path: nothing would lay it again.
    erased
        .iter()
        .take(MAX_LOOK)
        .filter_map(|h| before.model.get(*h))
        .filter(|e| is_stick(e) && !super::super::overrides::hand_made(e))
        .filter_map(|e| leg_of(e))
        .collect()
}

/// After a command: the sticks it erased by hand (read before any follow-up) kept with their runs.
pub(crate) fn after_command(d: &mut Drawing, legs: Vec<Leg>) {
    if legs.is_empty() {
        return;
    }
    let mut all = stored(d);
    for l in legs {
        if all.len() >= MAX_LEGS {
            break;
        }
        if !all.contains(&l) {
            all.push(l);
        }
    }
    store(d, &all);
}

/// The legs a re-cut leaves out: those erased by hand (kept in the drawing) and those a stick
/// made by hand holds (it stays through the cut).
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Legs {
    pub erased: Vec<Leg>,
    pub held: Vec<Leg>,
}

/// `d`'s legs as its sticks stand now (before a re-cut takes them away): an erased leg most of
/// which a stick of its run the cut lays again lies along is no longer erased; one a stick made
/// by hand lies along stays left out (that stick is the run's there). The runs `laid` (laid again
/// by name) lose their erased legs.
pub(crate) fn current(d: &Drawing, laid: &[String], upf: f64) -> Legs {
    let legs = stored(d);
    let mut held: Vec<Leg> = Vec::new();
    let mut sticks: HashMap<String, Vec<Leg>> = HashMap::new();
    let runs: HashSet<&str> = legs.iter().map(|l| l.run.as_str()).collect();
    for e in d.model.iter().take(MAX_LOOK).filter(|e| is_stick(e)) {
        let hand = super::super::overrides::hand_made(e);
        if !hand && !runs.contains(run_base(text(e, "run").trim())) {
            continue;
        }
        let Some(l) = leg_of(e) else { continue };
        if hand {
            held.push(l);
        } else {
            sticks.entry(l.run.clone()).or_default().push(l);
        }
    }
    let erased = legs
        .into_iter()
        .filter(|l| !laid.iter().any(|r| run_base(r) == l.run))
        .filter(|l| {
            let pts = line(l);
            !sticks.get(&l.run).into_iter().flatten().any(|s| share_along(&pts, &line(s), tol(l.r, s.r, upf)) >= ALONG_SHARE)
        })
        .collect();
    Legs { erased, held }
}

/// What a re-cut left out.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct LeftOut {
    pub sticks: usize,
    pub pieces: usize,
    /// Every piece not laid (the sticks among them).
    pub handles: Vec<Handle>,
}

/// After a re-cut made `made`: the new sticks lying along a leg of their run `legs` leaves out
/// taken out again, with the pieces that would hold only them (their straps, bends, couplings and
/// connectors, a box joining only them). The count index follows. The erased legs are stored as
/// the drawing's.
pub(crate) fn leave_out(d: &mut Drawing, legs: &Legs, made: &[Handle], upf: f64) -> LeftOut {
    store(d, &legs.erased);
    if legs.erased.is_empty() && legs.held.is_empty() {
        return LeftOut::default();
    }
    let mut by_run: HashMap<&str, Vec<(Vec<Vec3>, f64)>> = HashMap::new();
    for l in legs.erased.iter().chain(&legs.held) {
        by_run.entry(l.run.as_str()).or_default().push((line(l), l.r));
    }
    let mine: HashSet<Handle> = made.iter().copied().collect();
    let mut out: BTreeSet<Handle> = BTreeSet::new();
    for h in made.iter().take(MAX_LOOK) {
        let Some(e) = d.model.get(*h) else { continue };
        if !is_stick(e) {
            continue;
        }
        let Some(s) = leg_of(e) else { continue };
        let Some(erased) = by_run.get(s.run.as_str()) else { continue };
        let pts = line(&s);
        if erased.iter().any(|(l, r)| share_along(&pts, l, tol(s.r, *r, upf)) >= ALONG_SHARE) {
            out.insert(*h);
        }
    }
    let sticks = out.len();
    if sticks == 0 {
        return LeftOut::default();
    }
    let more = holding_only(d, &out, &mine);
    out.extend(more);
    // Out of the model and the count index; the pieces kept no longer name what went.
    let gone: Vec<Handle> = out.iter().copied().collect();
    let mut kept_near: BTreeSet<Handle> = BTreeSet::new();
    let mut ix = super::stored(d);
    for h in &gone {
        let Some(e) = d.model.get(*h) else { continue };
        kept_near.extend(super::connects_of(e).into_iter().filter(|c| !out.contains(c)));
        if let Some(ix) = ix.as_mut()
            && let Some((k, m)) = super::counted(e)
        {
            ix.remove(&k, &m);
        }
        d.remove_entity(*h);
    }
    for h in kept_near {
        let Some(e) = d.model.get(h) else { continue };
        let cn = super::connects_of(e);
        if !cn.iter().any(|c| out.contains(c)) {
            continue;
        }
        let kept: Vec<String> = cn.iter().filter(|c| !out.contains(c)).map(|c| c.hex()).collect();
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            let source = ps.get(key::CONNECTS).map(|p| p.source.clone()).unwrap_or_else(props::Source::computed);
            ps.set(key::CONNECTS, Prop::new(kept.join(","), source));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
    if let Some(ix) = ix {
        super::store(d, &ix);
    }
    LeftOut { sticks, pieces: gone.len(), handles: gone }
}

/// The pieces of the cut (`mine`) that would hold only what goes (`out`): a strap, bend or
/// coupling on nothing else, a locknut on such a connector, a box whose every connector joins
/// only what goes. A device, a ring on a device's box, a piece the cut didn't make or a wire
/// keeps a piece. Looked at around what goes only.
fn holding_only(d: &Drawing, out: &BTreeSet<Handle>, mine: &HashSet<Handle>) -> BTreeSet<Handle> {
    let cache: std::cell::RefCell<HashMap<Handle, Vec<Handle>>> = Default::default();
    let connects = |h: Handle| -> Vec<Handle> {
        cache.borrow_mut().entry(h).or_insert_with(|| d.model.get(h).map(|e| super::connects_of(e)).unwrap_or_default()).clone()
    };
    let kind = |h: Handle| d.model.get(h).and_then(|e| kind_of(e).map(str::to_string)).unwrap_or_default();
    let mut gone: BTreeSet<Handle> = out.clone();
    let mut more: BTreeSet<Handle> = BTreeSet::new();
    for _ in 0..8 {
        // Two pieces away from what goes: a box behind the connector on a stick that goes.
        let mut near: BTreeSet<Handle> = BTreeSet::new();
        for g in &gone {
            for c in connects(*g) {
                near.insert(c);
                near.extend(connects(c));
            }
        }
        let mut grew = false;
        for h in near.into_iter().take(MAX_LOOK) {
            if gone.contains(&h) || !mine.contains(&h) {
                continue;
            }
            let k = kind(h);
            if k.is_empty() || k == "wire" || STICKS.contains(&k.as_str()) {
                continue;
            }
            let cn = connects(h);
            // What hangs on `x` only (or on what goes besides): a leaf of it. A stick is a run's,
            // never a leaf.
            let leaf_of = |x: Handle, of: Handle| {
                mine.contains(&x) && !STICKS.contains(&kind(x).as_str()) && connects(x).iter().all(|y| *y == of || gone.contains(y))
            };
            let only = if k == "box" {
                // A box joining only what goes: each of its connectors on it and on what goes.
                !cn.is_empty()
                    && cn.iter().all(|c| {
                        gone.contains(c) || (mine.contains(c) && connects(*c).iter().all(|y| *y == h || gone.contains(y) || leaf_of(*y, *c)))
                    })
                    && cn.iter().any(|c| connects(*c).iter().any(|y| out.contains(y)))
            } else {
                cn.iter().any(|c| gone.contains(c)) && cn.iter().all(|c| gone.contains(c) || leaf_of(*c, h))
            };
            if only {
                gone.insert(h);
                more.insert(h);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    more
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn a_run_is_named_without_its_place_in_the_chain() {
        assert_eq!(run_base("circuit:L1:home:LP1:0#home@96.00,3.00#0"), "circuit:L1:home:LP1:0#home@96.00,3.00");
        assert_eq!(run_base("circuit:L1:E-101:LP1-1#1@96.00,3.00#12"), "circuit:L1:E-101:LP1-1#1@96.00,3.00");
        assert_eq!(run_base("feeder:F1@MDP"), "feeder:F1@MDP");
        assert_eq!(run_base(""), "");
    }

    /// A piece of kind `kind` of run `run` (`R#0`), its body a tube from `a` to `b`.
    fn piece(d: &mut Drawing, kind: &str, a: Vec3, b: Vec3) -> Handle {
        let t = |code: i32, v: &str| cadaddy_doc::RawTag { code, value: v.to_string() };
        let tags =
            vec![t(1001, super::super::super::wallgen::APP), t(1000, "mep"), t(1000, "L1"), t(1000, "0"), t(1000, &format!("part:atom:{kind}"))];
        let mut ps = props::Props::default();
        ps.set(super::super::ATOM_KEY, Prop::new(kind, props::Source::computed()));
        ps.set("run", Prop::new("R#0", props::Source::computed()));
        let common = cadaddy_doc::Common { xdata: props::write(&tags, &ps).into(), ..Default::default() };
        let m = super::super::follow::tubes(&[(a, b)], 0.5, 8);
        d.add(&cadaddy_doc::Space::Model, common, EntityKind::Mesh(m)).expect("add")
    }

    fn join(d: &mut Drawing, h: Handle, to: &[Handle]) {
        let list: Vec<String> = to.iter().map(|x| x.hex()).collect();
        d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set("connects", Prop::new(list.join(","), props::Source::computed()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        })
        .expect("join");
    }

    #[test]
    fn a_left_out_stick_takes_what_holds_only_it_and_the_rest_keep_their_joints() {
        let mut d = Drawing::new_imperial();
        let z = 100.0;
        let [a, b, c] = [0.0, 120.0, 240.0].map(|x| piece(&mut d, "conduit", v(x, 0.0, z), v(x + 120.0, 0.0, z)));
        // A riser down from a junction box on B's leg, erased too.
        let riser = piece(&mut d, "conduit", v(180.0, 6.0, z), v(180.0, 6.0, 0.0));
        let ab = piece(&mut d, "coupling", v(119.0, 0.0, z), v(121.0, 0.0, z));
        let bc = piece(&mut d, "coupling", v(239.0, 0.0, z), v(241.0, 0.0, z));
        let strap = piece(&mut d, "strap", v(150.0, 0.0, z), v(151.0, 0.0, z));
        let bend = piece(&mut d, "bend", v(200.0, 0.0, z), v(201.0, 0.0, z));
        let jbox = piece(&mut d, "box", v(178.0, 3.0, z), v(182.0, 3.0, z));
        let (c1, n1, c2) = (
            piece(&mut d, "connector", v(179.0, 1.0, z), v(181.0, 1.0, z)),
            piece(&mut d, "locknut", v(179.0, 1.5, z), v(181.0, 1.5, z)),
            piece(&mut d, "connector", v(180.0, 6.0, z - 1.0), v(180.0, 6.0, z - 3.0)),
        );
        // A device's box at C's far end (the device is no piece of the cut), its connector on B.
        let device = d
            .add(
                &cadaddy_doc::Space::Model,
                cadaddy_doc::Common::default(),
                EntityKind::Point(cadaddy_doc::Point { p: v(0.0, 0.0, 0.0), angle: 0.0 }),
            )
            .expect("device");
        let dbox = piece(&mut d, "box", v(90.0, 0.0, z), v(94.0, 0.0, z));
        let c3 = piece(&mut d, "connector", v(122.0, 0.0, z), v(124.0, 0.0, z));
        let wire = piece(&mut d, "wire", v(0.0, 0.0, z), v(360.0, 0.0, z));
        join(&mut d, a, &[ab]);
        join(&mut d, b, &[ab, bc, strap, bend, c1, c3]);
        join(&mut d, c, &[bc]);
        join(&mut d, riser, &[c2]);
        join(&mut d, ab, &[a, b]);
        join(&mut d, bc, &[b, c]);
        join(&mut d, strap, &[b]);
        join(&mut d, bend, &[b]);
        join(&mut d, jbox, &[c1, c2]);
        join(&mut d, c1, &[jbox, b, n1]);
        join(&mut d, n1, &[c1]);
        join(&mut d, c2, &[jbox, riser]);
        join(&mut d, dbox, &[device, c3]);
        join(&mut d, c3, &[dbox, b]);
        join(&mut d, wire, &[c1, c2]);
        let made: Vec<Handle> = d.model.handles().into_iter().filter(|h| *h != device).collect();
        let leg = |p: &[Vec3]| Leg { run: "R".into(), pts: p.iter().map(|q| [q.x, q.y, q.z]).collect(), r: 0.5 };
        let legs = Legs { erased: vec![leg(&[v(120.0, 0.0, z), v(240.0, 0.0, z)]), leg(&[v(180.0, 6.0, z), v(180.0, 6.0, 0.0)])], held: Vec::new() };
        let left = leave_out(&mut d, &legs, &made, 12.0);
        assert_eq!(left.sticks, 2, "{left:?}");
        let mut gone = left.handles.clone();
        gone.sort();
        let mut want = vec![b, riser, strap, bend, jbox, c1, n1, c2];
        want.sort();
        assert_eq!(gone, want, "the sticks, their strap and bend, the box joining only them with its connectors");
        for h in [a, c, ab, bc, dbox, c3, wire, device] {
            assert!(d.model.get(h).is_some(), "{} kept", h.hex());
        }
        let cn = |h: Handle| d.model.get(h).map(|e| super::super::connects_of(e)).unwrap_or_default();
        assert_eq!(cn(ab), vec![a], "a joint kept names only what is left");
        assert_eq!(cn(c3), vec![dbox]);
        // The record is the drawing's; nothing erased: nothing left out.
        assert_eq!(stored(&d), legs.erased);
        assert_eq!(leave_out(&mut d, &Legs::default(), &[a, c], 12.0), LeftOut::default());
        assert!(!d.embedded.contains_key(FILE));
    }

    #[test]
    fn a_stick_lies_along_a_leg_by_the_share_of_its_length_within_the_tolerance() {
        let leg = [v(0.0, 0.0, 100.0), v(120.0, 0.0, 100.0)];
        // The same line, a hair off.
        assert!(share_along(&[v(0.0, 0.1, 100.0), v(120.0, 0.1, 100.0)], &leg, 0.5) > 0.99);
        // Half of it past the leg's end.
        let half = share_along(&[v(60.0, 0.0, 100.0), v(180.0, 0.0, 100.0)], &leg, 0.5);
        assert!((0.4..0.65).contains(&half), "{half}");
        // A parallel stick a foot over, and a riser at the leg's end.
        assert_eq!(share_along(&[v(0.0, 12.0, 100.0), v(120.0, 12.0, 100.0)], &leg, 0.5), 0.0);
        assert!(share_along(&[v(120.0, 0.0, 100.0), v(120.0, 0.0, 0.0)], &leg, 0.5) < 0.2);
        // Nothing to measure.
        assert_eq!(share_along(&[v(1.0, 1.0, 1.0)], &leg, 0.5), 0.0);
        assert_eq!(share_along(&[v(f64::NAN, 0.0, 0.0), v(1.0, 0.0, 0.0)], &leg, 0.5), 0.0);
    }
}
