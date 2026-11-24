//! Q6851 fix-wires-follow-relaid-conduit: a run's wires follow its raceway. A stick laid again by
//! hand (moved round an opening, new straight pieces copied in to close the detour) takes the
//! run's conductors with it: every wire lies inside its run's sticks end to end, its length
//! follows its path, and no other run's wires change. `conduit.rewire` lays one run's (or every
//! failing run's) conductors back along its raceway. A raceway that no longer joins the run's
//! boxes leaves the wires where they were, for review (Q6861).

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop, Props, Source};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Mesh, MeshFace, Space};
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

/// A body of tubes of `sides` sides as its centreline legs (each tube's two ring centres).
fn legs(e: &Entity, sides: usize) -> Vec<(Vec3, Vec3)> {
    let EntityKind::Mesh(m) = &e.kind else { return Vec::new() };
    let ring = |vs: &[Vec3]| vs.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, v| a + *v) * (1.0 / vs.len().max(1) as f64);
    m.vertices.chunks(2 * sides).filter(|c| c.len() == 2 * sides).map(|c| (ring(&c[..sides]), ring(&c[sides..]))).collect()
}

fn check(s: &Session) -> Value {
    cadaddy_engine::cmd::mepatoms::wire_check(s.doc().expect("doc"))
}

fn length(e: &Entity) -> f64 {
    text(&ps(e), "length_ft").parse().unwrap_or(f64::NAN)
}

fn wires_of<'a>(d: &'a Drawing, run: &str) -> Vec<&'a Entity> {
    atoms(d, "wire").into_iter().filter(|w| text(&ps(w), "run") == run && ps(w).get("pigtail_of").is_none()).collect()
}

/// Every wire's body, by handle, of the runs other than `run`.
fn other_wires(d: &Drawing, run: &str) -> Vec<(Handle, Vec<Vec3>)> {
    let mut v: Vec<(Handle, Vec<Vec3>)> = atoms(d, "wire")
        .into_iter()
        .filter(|w| text(&ps(w), "run") != run)
        .map(|w| {
            let EntityKind::Mesh(m) = &w.kind else { return (w.handle, Vec::new()) };
            (w.handle, m.vertices.clone())
        })
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// A stick in the ceiling space (every leg level, over 8 ft up) of a run with wires, whose two
/// ends meet the run's other sticks: the stick, its run, its first and last points.
fn ceiling_stick(d: &Drawing) -> (Handle, String, Vec3, Vec3) {
    let sticks = atoms(d, "conduit");
    let ends_of = |e: &Entity| {
        let l = legs(e, 8);
        Some((l.first()?.0, l.last()?.1))
    };
    sticks
        .iter()
        .find_map(|e| {
            let run = text(&ps(e), "run");
            let l = legs(e, 8);
            let level = !l.is_empty() && l.iter().all(|(a, b)| a.z > 96.0 && (b.z - a.z).abs() < 0.5);
            let (a, b) = ends_of(e)?;
            let meets = |p: Vec3| {
                sticks.iter().any(|o| {
                    o.handle != e.handle && text(&ps(o), "run") == run && ends_of(o).is_some_and(|(x, y)| (x - p).len() < 0.5 || (y - p).len() < 0.5)
                })
            };
            (level && meets(a) && meets(b) && !wires_of(d, &run).is_empty()).then_some((e.handle, run, a, b))
        })
        .expect("a level ceiling stick between two others of a run with wires")
}

/// A straight piece of stick `like`'s run laid in by hand from `a` to `b` (its body a tube of
/// the stick's own size; its other properties the stick's).
fn lay_piece(s: &mut Session, like: Handle, a: Vec3, b: Vec3) -> Handle {
    let d = s.doc_mut().expect("doc");
    let e = d.model.get(like).expect("stick").clone();
    let EntityKind::Mesh(m) = &e.kind else { panic!("a stick is a mesh") };
    let (c0, _) = *legs(&e, 8).first().expect("a tube");
    let r = (m.vertices[0] - c0).len();
    let u = (b - a) * (1.0 / (b - a).len());
    let helper = if u.z.abs() < 0.9 { Vec3::new(0.0, 0.0, 1.0) } else { Vec3::new(1.0, 0.0, 0.0) };
    let n1 = u.cross(helper);
    let n1 = n1 * (1.0 / n1.len());
    let n2 = u.cross(n1);
    let mut vertices = Vec::new();
    for end in [a, b] {
        for k in 0..8 {
            let t = k as f64 * std::f64::consts::TAU / 8.0;
            vertices.push(end + n1 * (r * t.cos()) + n2 * (r * t.sin()));
        }
    }
    let mut faces: Vec<MeshFace> = (0..8u32).map(|k| MeshFace { v: vec![k, (k + 1) % 8, 8 + (k + 1) % 8, 8 + k], hidden: 0 }).collect();
    faces.push(MeshFace { v: (0..8u32).rev().collect(), hidden: 0 });
    faces.push(MeshFace { v: (8..16u32).collect(), hidden: 0 });
    let mut p = ps(&e);
    p.remove("connects");
    p.set("start", Prop::new(format!("{},{},{}", a.x, a.y, a.z), Source::computed()));
    p.set("end", Prop::new(format!("{},{},{}", b.x, b.y, b.z), Source::computed()));
    p.set("length_ft", Prop::new(format!("{}", (b - a).len() / 12.0), Source::computed()));
    let mut common = e.common.clone();
    common.xdata = props::write(&e.common.xdata, &p).into();
    let mesh = Mesh { vertices, faces, kind: m.kind };
    d.add(&Space::Model, common, EntityKind::Mesh(mesh)).expect("add")
}

/// Two receptacles 4 ft apart on the south wall of a made-up room, joined through the wall
/// (EMT), the west one's drop from the ceiling space routed to the room's panel.
fn two_receptacles() -> Session {
    let s = routed_room(&[("receptacle", 8.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0)]);
    let c = check(&s);
    assert!(c["wires"].as_u64().unwrap_or(0) >= 3, "the runs carry their conductors: {c}");
    assert_eq!(c["wiresOutside"], json!(0), "as built every wire lies in its raceway: {c}");
    s
}

#[test]
fn a_runs_wires_follow_its_sticks_laid_round_an_opening() {
    let mut s = two_receptacles();
    let d = s.doc().expect("doc");
    let (stick, run, a, b) = ceiling_stick(d);
    let others = other_wires(d, &run);
    let before: Vec<(Handle, f64)> = wires_of(d, &run).iter().map(|w| (w.handle, length(w))).collect();
    // The raceway laid 12 in lower to pass under what stood on its line: a straight piece down
    // from each end, the stick copied 12 in lower and the old one erased.
    let down = Vec3::new(0.0, 0.0, -12.0);
    lay_piece(&mut s, stick, a, a + down);
    lay_piece(&mut s, stick, b, b + down);
    s.execute("copy", &json!({"handles": [stick.hex()], "delta": [0.0, 0.0, -12.0]})).expect("copy");
    s.execute("erase", &json!({"handles": [stick.hex()]})).expect("erase");
    let c = check(&s);
    assert_eq!(c["wiresOutside"], json!(0), "every wire lies inside its run's sticks end to end: {c}");
    let d = s.doc().expect("doc");
    for (h, was) in &before {
        let w = d.model.get(*h).expect("the wire is kept (same handle)");
        let p = ps(w);
        let now = length(w);
        assert!((now - was - 2.0).abs() < 0.05, "its length grew by the two 12 in pieces: {was} -> {now}");
        assert!(!text(&p, "relaid").is_empty(), "the reason is on it: {p:?}");
        let design: f64 = text(&p, "design:length_ft").parse().expect("the build's length kept beside");
        assert!((design - was).abs() < 1e-3, "{design} vs {was}");
        assert!(text(&p, "review").is_empty(), "no gap in the raceway: {p:?}");
        assert!(legs(w, 3).iter().any(|(q, _)| (q.z - (a.z - 12.0)).abs() < 0.25), "the wire runs along the lowered stick");
    }
    assert_eq!(other_wires(d, &run), others, "no other run's wires changed");
}

#[test]
fn a_stick_moved_off_its_line_leaves_its_wires_where_they_were_for_review() {
    let mut s = two_receptacles();
    let d = s.doc().expect("doc");
    let (stick, run, _, _) = ceiling_stick(d);
    let others = other_wires(d, &run);
    let built: Vec<(Handle, Vec<Vec3>, f64)> = wires_of(d, &run)
        .iter()
        .map(|w| {
            let EntityKind::Mesh(m) = &w.kind else { panic!("a wire is a mesh") };
            (w.handle, m.vertices.clone(), length(w))
        })
        .collect();
    // Only the stick moved down a foot: its ends stand off the sticks either side of it, so no
    // chain of sticks joins the run's boxes (Q6861: never a straight jump across the gap).
    s.execute("3dmove", &json!({"handles": [stick.hex()], "delta": [0.0, 0.0, -12.0]})).expect("move");
    let d = s.doc().expect("doc");
    for (h, body, len) in &built {
        let w = d.model.get(*h).expect("wire");
        let p = ps(w);
        assert!(text(&p, "review").contains("not closed"), "the gap is a review on the wire: {p:?}");
        let EntityKind::Mesh(m) = &w.kind else { panic!("a wire is a mesh") };
        assert_eq!(&m.vertices, body, "the wire is left exactly where it was");
        assert!((length(w) - len).abs() < 1e-9, "its length is unchanged: {len} -> {}", length(w));
    }
    assert_eq!(other_wires(d, &run), others, "no other run's wires changed");
    // Put back where it was: the raceway is closed again and the review goes.
    s.execute("3dmove", &json!({"handles": [stick.hex()], "delta": [0.0, 0.0, 12.0]})).expect("move back");
    let d = s.doc().expect("doc");
    for w in wires_of(d, &run) {
        assert!(text(&ps(w), "review").is_empty(), "{:?}", ps(w));
    }
    assert_eq!(check(&s)["wiresOutside"], json!(0), "{}", check(&s));
}

#[test]
fn conduit_rewire_lays_a_runs_wires_back_in_its_raceway_and_no_other() {
    let mut s = two_receptacles();
    let d = s.doc().expect("doc");
    let (stick, run, _, _) = ceiling_stick(d);
    let others = other_wires(d, &run);
    let ws: Vec<String> = wires_of(d, &run).iter().map(|w| w.handle.hex()).collect();
    let lengths: Vec<f64> = wires_of(d, &run).iter().map(|w| length(w)).collect();
    // A person moved the run's wires themselves (out of the raceway): left as moved.
    s.execute("3dmove", &json!({"handles": ws, "delta": [0.0, 24.0, -24.0]})).expect("move the wires");
    let c = check(&s);
    assert_eq!(c["wiresOutside"], json!(ws.len()), "the moved wires are out of their raceway, and the pass left them: {c}");
    // A dry run says what it would do and changes nothing.
    let dry = s.execute("conduit.rewire", &json!({"all": true, "dry_run": true})).expect("dry run");
    assert_eq!(dry["rewired"]["wiresRelaid"], json!(ws.len()), "{dry}");
    assert_eq!(check(&s)["wiresOutside"], json!(ws.len()));
    // Named by one of its sticks: only its wires laid again.
    let out = s.execute("conduit.rewire", &json!({"handle": stick.hex()})).expect("rewire");
    assert_eq!(out["runs"], json!([run]), "{out}");
    assert_eq!(out["rewired"]["wiresRelaid"], json!(ws.len()), "{out}");
    assert_eq!(out["check"]["after"]["wiresOutside"], json!(0), "{out}");
    assert_eq!(check(&s)["wiresOutside"], json!(0), "{}", check(&s));
    let d = s.doc().expect("doc");
    let now: Vec<f64> = wires_of(d, &run).iter().map(|w| length(w)).collect();
    for (a, b) in lengths.iter().zip(&now) {
        assert!((a - b).abs() < 0.05, "back in its own raceway, its length is the build's: {lengths:?} -> {now:?}");
    }
    assert_eq!(other_wires(d, &run), others, "no other run's wires changed");
    // Nothing more to do: a second call changes nothing; a bad request is refused.
    let again = s.execute("conduit.rewire", &json!({"run": run})).expect("again");
    assert_eq!(again["rewired"]["wiresRelaid"], json!(0), "{again}");
    assert!(s.execute("conduit.rewire", &json!({})).is_err());
    assert!(s.execute("conduit.rewire", &json!({"run": "no such run"})).is_err());
}
