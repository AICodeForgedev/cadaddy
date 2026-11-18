//! Q6819 fix-raceway-supports-not-relaid: a raceway's supports belong to its sticks. A drop laid
//! again (its device moved along the wall, its wall's face moved) takes its straps along: none
//! is left where the old drop stood, and one stands within 3 ft of the box (NEC 358.30(A)).

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

use crate::boxfollow::routed_room;

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn text(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn atoms<'a>(d: &'a Drawing, kind: &str) -> Vec<&'a Entity> {
    d.model.iter().filter(|e| text(&ps(e), "atom") == kind).map(|e| e.as_ref()).collect()
}

fn centre(e: &Entity) -> Vec3 {
    let EntityKind::Mesh(m) = &e.kind else { return Vec3::new(f64::NAN, f64::NAN, f64::NAN) };
    let n = m.vertices.len().max(1) as f64;
    let s = m.vertices.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, v| a + *v);
    s * (1.0 / n)
}

/// A stick's centreline: the middle of each ring of its tubes (8 sides, two rings a tube).
fn centreline(e: &Entity) -> Vec<(Vec3, Vec3)> {
    let EntityKind::Mesh(m) = &e.kind else { return Vec::new() };
    let ring = |vs: &[Vec3]| vs.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, v| a + *v) * (1.0 / vs.len().max(1) as f64);
    m.vertices.chunks(16).filter(|c| c.len() == 16).map(|c| (ring(&c[..8]), ring(&c[8..]))).collect()
}

fn to_path(p: Vec3, path: &[(Vec3, Vec3)]) -> f64 {
    path.iter()
        .map(|(a, b)| {
            let d = *b - *a;
            let l2 = d.dot(d);
            let t = if l2 > 1e-12 { ((p - *a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
            (p - (*a + d * t)).len()
        })
        .fold(f64::INFINITY, f64::min)
}

fn handles(t: &str) -> Vec<Handle> {
    t.split([',', ' ']).filter_map(|x| Handle::parse_hex(x.trim())).collect()
}

/// Each strap: how far (inches) it stands off the stick it names.
fn strap_offsets(d: &Drawing) -> Vec<f64> {
    atoms(d, "strap")
        .iter()
        .map(|s| {
            let stick = handles(&text(&ps(s), "connects")).into_iter().filter_map(|h| d.model.get(h)).find(|e| text(&ps(e), "atom") == "conduit");
            stick.map_or(f64::INFINITY, |st| to_path(centre(s), &centreline(st)))
        })
        .collect()
}

/// How far along its raceway (inches) the nearest strap stands from the end of a stick in box
/// `bx` (within 6 in of the box's middle in plan and 1 ft in height), over the sticks that end
/// there.
fn strap_from_box(d: &Drawing, bx: Vec3) -> f64 {
    let mut best = f64::INFINITY;
    for st in atoms(d, "conduit") {
        let mut line = centreline(st);
        let (Some(first), Some(last)) = (line.first().map(|x| x.0), line.last().map(|x| x.1)) else { continue };
        let near = |p: Vec3| (p.x - bx.x).hypot(p.y - bx.y) <= 6.0 && (p.z - bx.z).abs() <= 12.0;
        if near(last) && !near(first) {
            line = line.into_iter().rev().map(|(a, b)| (b, a)).collect();
        } else if !near(first) {
            continue;
        }
        let straps: Vec<Vec3> =
            atoms(d, "strap").iter().filter(|s| handles(&text(&ps(s), "connects")).contains(&st.handle)).map(|s| centre(s)).collect();
        let mut s0 = 0.0;
        for (a, b) in &line {
            let dv = *b - *a;
            let len = dv.len();
            for p in &straps {
                let t = if len > 1e-9 { ((*p - *a).dot(dv) / (len * len)).clamp(0.0, 1.0) } else { 0.0 };
                if (*p - (*a + dv * t)).len() <= 0.5 {
                    best = best.min(s0 + t * len);
                }
            }
            s0 += len;
        }
    }
    best
}

fn check(s: &Session) -> Value {
    cadaddy_engine::cmd::mepatoms::support_check(s.doc().expect("doc"))
}

fn assert_clean(s: &Session, why: &str) {
    let c = check(s);
    assert_eq!(c["supportsOffStick"], json!(0), "{why}: {c}");
    assert_eq!(c["boxEndsUnsupported"], json!(0), "{why}: {c}");
    assert_eq!(c["joinsInStick"], json!(0), "{why}: {c}");
    let d = s.doc().expect("doc");
    let off: Vec<f64> = strap_offsets(d).into_iter().filter(|x| *x > 0.5).collect();
    assert!(off.is_empty(), "{why}: straps off their sticks (in): {off:?}");
    for b in atoms(d, "box") {
        let up = strap_from_box(d, centre(b));
        assert!(up <= 36.25, "{why}: the nearest strap stands {up:.1} in along the raceway from a box");
    }
}

/// Two receptacles 4 ft apart on the south wall of a made-up room, joined through the wall
/// (EMT), the west one's drop from the ceiling space routed to the room's panel.
fn two_receptacles() -> Session {
    let s = routed_room(&[("receptacle", 8.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0)]);
    let d = s.doc().expect("doc");
    assert!(!atoms(d, "strap").is_empty(), "the raceways are strapped: {}", check(&s));
    assert_clean(&s, "as built");
    s
}

/// The receptacles, west to east.
fn receptacles(d: &Drawing) -> Vec<Handle> {
    let mut v: Vec<(f64, Handle)> =
        d.model.iter().filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device")).map(|e| (centre(e).x, e.handle)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|x| x.1).collect()
}

#[test]
fn a_receptacle_moved_along_its_wall_takes_its_raceway_straps_along() {
    let mut s = two_receptacles();
    let d = s.doc().expect("doc");
    let old: Vec<(Handle, Vec3)> = atoms(d, "strap").iter().map(|e| (e.handle, centre(e))).collect();
    let east = *receptacles(d).last().expect("receptacle");
    s.execute("element.move", &json!({"handle": east.hex(), "delta_ft": [2.0, 0.0]})).expect("move");
    let d = s.doc().expect("doc");
    assert!(atoms(d, "conduit").iter().any(|e| !text(&ps(e), "relaid").is_empty()), "the raceway's end was laid again");
    assert_clean(&s, "receptacle moved 24 in along its wall");
    // The run between the two is now 2 ft longer: its strap is no longer at its old station.
    let now: Vec<(Handle, Vec3)> = atoms(d, "strap").iter().map(|e| (e.handle, centre(e))).collect();
    let stayed = old.iter().filter(|(h, p)| now.iter().any(|(g, q)| g == h && (*q - *p).len() < 0.25)).count();
    assert!(stayed < old.len(), "some strap of the re-laid raceway moved: {old:?} -> {now:?}");
    // Every strap is the raceway's own, with its rule and station.
    for st in atoms(d, "strap") {
        let p = ps(st);
        assert!(!text(&p, "station_ft").is_empty(), "{p:?}");
        assert!(text(&p, "source_rule").contains("358.30"), "{p:?}");
    }
}

#[test]
fn a_drop_whose_wall_face_moved_keeps_a_strap_within_3_ft_of_its_box() {
    let mut s = two_receptacles();
    // The south wall's inner face moved 1 in into the room: the receptacle and its drop with it.
    let d = s.doc().expect("doc");
    let wall = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall"))
        .min_by(|a, b| centre(a).y.total_cmp(&centre(b).y))
        .map(|e| e.handle)
        .expect("south wall");
    let dev = *receptacles(d).last().expect("receptacle");
    let was = centre(d.model.get(dev).expect("receptacle"));
    s.execute("3dmove", &json!({"handles": [wall.hex()], "delta": [0.0, 1.0, 0.0]})).expect("move wall");
    let d = s.doc().expect("doc");
    let now = centre(d.model.get(dev).expect("receptacle"));
    assert!((now.y - was.y - 1.0).abs() < 0.05, "the receptacle followed its wall's face: {was:?} -> {now:?}");
    assert_clean(&s, "wall face moved 1 in");
}

#[test]
fn a_gang_split_by_a_move_has_its_joining_raceway_strapped() {
    let mut s = routed_room(&[("switch", 10.0, 0.8, 48.0), ("switch", 10.5, 0.8, 48.0)]);
    assert_clean(&s, "as built");
    let east = *receptacles(s.doc().expect("doc")).last().expect("switch");
    s.execute("element.move", &json!({"handle": east.hex(), "delta_ft": [5.0, 0.0]})).expect("move");
    let c = check(&s);
    assert_eq!(c["supportsOffStick"], json!(0), "{c}");
    assert_eq!(c["boxEndsUnsupported"], json!(0), "{c}");
    let d = s.doc().expect("doc");
    let off: Vec<f64> = strap_offsets(d).into_iter().filter(|x| *x > 0.5).collect();
    assert!(off.is_empty(), "straps off their sticks (in): {off:?}");
    // The raceway joining the split box to the box it left is strapped like any other.
    let split = atoms(d, "box").into_iter().find(|b| ps(b).get("split_from").is_some()).expect("the split box");
    let join = atoms(d, "conduit").into_iter().find(|e| handles(&text(&ps(e), "connects")).contains(&split.handle)).expect("the joining raceway");
    let held = atoms(d, "strap").iter().filter(|st| handles(&text(&ps(st), "connects")).contains(&join.handle)).count();
    assert!(held >= 1, "the joining raceway is strapped: {}", text(&ps(join), "connects"));
}

/// A tube of a ceiling stick (over 8 ft up, not `not`) running along `axis` (0: x, 1: y), at
/// least `min` inches long (`first`: its stick's first tube): the stick, the tube's ends.
fn ceiling_tube(d: &Drawing, axis: usize, min: f64, not: Option<Handle>, first: bool) -> Option<(Handle, Vec3, Vec3)> {
    atoms(d, "conduit").into_iter().filter(|e| Some(e.handle) != not).find_map(|e| {
        centreline(e).into_iter().take(if first { 1 } else { usize::MAX }).find_map(|(a, b)| {
            let v = b - a;
            let along = if axis == 0 { v.x.abs() } else { v.y.abs() };
            (a.z > 96.0 && (b.z - a.z).abs() < 0.5 && along >= min && along > 0.99 * v.len()).then_some((e.handle, a, b))
        })
    })
}

#[test]
fn a_branch_laid_into_a_runs_stick_is_joined_by_a_junction_box() {
    let mut s = two_receptacles();
    let d = s.doc().expect("doc");
    let (run, a, b) = ceiling_tube(d, 0, 36.0, None, false).expect("a ceiling stick along x");
    let (branch, p, _) = ceiling_tube(d, 1, 24.0, Some(run), true).expect("another ceiling stick starting along y");
    let run_len: f64 = text(&ps(d.model.get(run).expect("run")), "length_ft").parse().expect("length");
    let boxes = atoms(d, "box").len();
    // A copy of the stick along y laid so its end is in the middle of the run's stick: a branch
    // drawn into the run with no box or fitting there.
    let m = (a + b) * 0.5;
    let delta = m - p;
    let copy = s.execute("copy", &json!({"handles": [branch.hex()], "delta": [delta.x, delta.y, delta.z]})).expect("copy")["handles"][0]
        .as_str()
        .and_then(Handle::parse_hex)
        .expect("the copy");
    let c = check(&s);
    assert_eq!(c["joinsInStick"], json!(0), "the branch is joined at a box, not inside the run's stick: {c}");
    let d = s.doc().expect("doc");
    let jb: Vec<&Entity> = atoms(d, "box").into_iter().filter(|e| text(&ps(e), "junction") == "3").collect();
    assert_eq!(atoms(d, "box").len(), boxes + 1, "one junction box made");
    let jb = jb.first().expect("a junction box joining the three");
    let jp = ps(jb);
    assert!(text(&jp, "item").contains("4\" square"), "{jp:?}");
    assert!(!text(&jp, "design:join").is_empty(), "what was drawn is kept beside the correction: {jp:?}");
    assert!(jb.common.xdata.iter().any(|t| t.value == "status:inferred"), "the box is inferred, never passing for drawn");
    assert!((centre(jb) - m).len() <= 3.0, "the box stands where the branch met the run: {:?} vs {m:?}", centre(jb));
    // The run is cut at the box: its stick ends there, the rest a stick of its own; the box holds
    // a connector from each of the three.
    let now: f64 = text(&ps(d.model.get(run).expect("run")), "length_ft").parse().expect("length");
    assert!(now < run_len - 0.5, "the run's stick cut back to the box: {run_len} -> {now}");
    let conns: Vec<Handle> = handles(&text(&jp, "connects"));
    let joined: Vec<Handle> = conns
        .iter()
        .filter_map(|c| d.model.get(*c))
        .filter(|c| text(&ps(c), "atom") == "connector")
        .flat_map(|c| handles(&text(&ps(c), "connects")))
        .filter(|h| d.model.get(*h).is_some_and(|e| text(&ps(e), "atom") == "conduit"))
        .collect();
    assert_eq!(joined.len(), 3, "three raceways into the box: {joined:?}");
    assert!(joined.contains(&run) && joined.contains(&copy), "{joined:?}");
    // The cut pieces and the branch keep their supports on them.
    let off: Vec<f64> = strap_offsets(d).into_iter().filter(|x| *x > 0.5).collect();
    assert!(off.is_empty(), "straps off their sticks (in): {off:?}");
}
