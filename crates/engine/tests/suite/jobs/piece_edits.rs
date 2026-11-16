//! Q6723: a hand edit of a routed piece's body (3DMOVE, a grip stretch, ROTATE, SCALE, a move a
//! rebuild puts back) leaves its `start`, `end`, `length_ft` (a cable's `run_ft`), its elevation
//! and the count index as the body now stands, and `bim.atoms.edit` of a bent stick's length
//! keeps its bend (or refuses, saying why).

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop};
use cadaddy_engine::doc::{Entity, EntityKind};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

use super::mepatoms::building;

/// A piece's body's centreline, read off its rings here (the test's own reading): each tube of
/// `s` sides is two rings of `s` points; a ring's centre is a point of the line.
fn line_of(e: &Entity) -> Vec<Vec3> {
    let EntityKind::Mesh(m) = &e.kind else { return Vec::new() };
    let s = m.faces.last().map_or(0, |f| f.v.len());
    if s < 3 {
        return Vec::new();
    }
    let mut out: Vec<Vec3> = Vec::new();
    for ring in m.vertices.chunks(s) {
        let c = ring.iter().fold(Vec3::ZERO, |a, p| a + *p) * (1.0 / ring.len() as f64);
        if out.last().is_none_or(|q| (*q - c).len() > 1e-6) {
            out.push(c);
        }
    }
    out
}

fn line_in(l: &[Vec3]) -> f64 {
    l.windows(2).map(|w| (w[1] - w[0]).len()).sum()
}

fn turns(l: &[Vec3]) -> usize {
    l.windows(3)
        .filter(|w| {
            let (u, v) = (w[1] - w[0], w[2] - w[1]);
            (u.dot(v) / (u.len() * v.len())).clamp(-1.0, 1.0).acos().to_degrees() >= 1.0
        })
        .count()
}

fn entity(s: &Session, h: &str) -> Entity {
    let d = s.doc().expect("doc");
    d.model.iter().find(|e| e.handle.hex() == h).map(|e| (**e).clone()).expect("the piece")
}

fn props_of(s: &Session, h: &str) -> props::Props {
    props::read(&entity(s, h).common.xdata)
}

fn num(ps: &props::Props, k: &str) -> f64 {
    ps.get(k).map(Prop::text).and_then(|t| t.parse::<f64>().ok()).unwrap_or(f64::NAN)
}

fn point(ps: &props::Props, k: &str) -> Vec3 {
    let v: Vec<f64> = ps.get(k).map(Prop::text).unwrap_or_default().split(',').filter_map(|x| x.trim().parse().ok()).collect();
    Vec3::new(v.first().copied().unwrap_or(f64::NAN), v.get(1).copied().unwrap_or(f64::NAN), v.get(2).copied().unwrap_or(f64::NAN))
}

/// The handles of the model's pieces of `kind`, with `key` = `value`.
fn atoms(s: &Session, kind: &str, key: &str, value: &str) -> Vec<String> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| {
            let ps = props::read(&e.common.xdata);
            ps.get("atom").map(Prop::text).as_deref() == Some(kind) && ps.get(key).map(Prop::text).as_deref() == Some(value)
        })
        .map(|e| e.handle.hex())
        .collect()
}

/// The spec's CHECK: the stick's `start`/`end` are its body's centreline ends within 0.1 in
/// (the fixture is in inches), and its `length_ft` the body's length within 0.1 in.
fn assert_props_on_body(s: &Session, h: &str, step: &str) {
    let e = entity(s, h);
    let ps = props::read(&e.common.xdata);
    let l = line_of(&e);
    let (Some(a), Some(b)) = (l.first().copied(), l.last().copied()) else { panic!("{step}: {h} has no body") };
    let (ps0, ps1) = (point(&ps, "start"), point(&ps, "end"));
    assert!((ps0 - a).len() <= 0.1, "{step}: {h} start {ps0:?} but its body starts at {a:?}");
    assert!((ps1 - b).len() <= 0.1, "{step}: {h} end {ps1:?} but its body ends at {b:?}");
    let ft = num(&ps, "length_ft");
    assert!((ft * 12.0 - line_in(&l)).abs() <= 0.1, "{step}: {h} length_ft {ft} but its body is {} in", line_in(&l));
}

fn count_agrees(s: &mut Session, step: &str) -> Value {
    let c = s.execute("bim.count", &json!({"kind": "conduit", "verify": true})).expect("count");
    assert_eq!(c["verify"]["matches"], json!(true), "{step}: the stored index is not a recount: {c}");
    c
}

#[test]
fn a_moved_stretched_turned_or_scaled_stick_keeps_its_ends_and_length_on_its_body() {
    let mut s = building(None);
    let sticks = atoms(&s, "conduit", "size", "1\"");
    assert_eq!(sticks.len(), 4, "the 37' run of 1\" EMT: {sticks:?}");
    for h in &sticks {
        assert_props_on_body(&s, h, "built");
    }
    let ft0 = count_agrees(&mut s, "built")["length_ft"].as_f64().unwrap_or(0.0);

    // 3DMOVE 12 in up: its ends follow and it stands a foot higher.
    let h = &sticks[0];
    let (z0, len0) = (num(&props_of(&s, h), "elevation"), num(&props_of(&s, h), "length_ft"));
    s.execute("3dmove", &json!({"handles": [h], "delta": [0, 0, 12]})).expect("3dmove");
    assert_props_on_body(&s, h, "3dmove");
    let ps = props_of(&s, h);
    assert!((num(&ps, "elevation") - z0 - 1.0).abs() < 0.011, "{z0} → {}", num(&ps, "elevation"));
    assert_eq!(num(&ps, "length_ft"), len0);
    count_agrees(&mut s, "3dmove");

    // A grip stretch of the far ring 12 in along it: a foot longer, and the index says so.
    let h = &sticks[1];
    let ps = props_of(&s, h);
    let (a, b, len1) = (point(&ps, "start"), point(&ps, "end"), num(&ps, "length_ft"));
    let u = (b - a) * (1.0 / (b - a).len());
    let n = match &entity(&s, h).kind {
        EntityKind::Mesh(m) => m.vertices.len(),
        _ => 0,
    };
    let grips: Vec<Value> = (n / 2..n).map(|i| json!([h, i])).collect();
    s.execute("grip.stretch", &json!({"grips": grips, "delta": [u.x * 12.0, u.y * 12.0]})).expect("grip.stretch");
    assert_props_on_body(&s, h, "grip.stretch");
    assert!((num(&props_of(&s, h), "length_ft") - len1 - 1.0).abs() < 0.01);
    let ft1 = count_agrees(&mut s, "grip.stretch")["length_ft"].as_f64().unwrap_or(0.0);
    assert!((ft1 - ft0 - 1.0).abs() < 0.01, "the takeoff's conduit grew by the stretch: {ft0} → {ft1}");

    // ROTATE a quarter turn about its start: same length, its end swung round.
    let h = &sticks[2];
    let ps = props_of(&s, h);
    let (a, len2) = (point(&ps, "start"), num(&ps, "length_ft"));
    s.execute("rotate", &json!({"handles": [h], "base": [a.x, a.y], "angle": 90})).expect("rotate");
    assert_props_on_body(&s, h, "rotate");
    assert!((num(&props_of(&s, h), "length_ft") - len2).abs() < 0.01);

    // SCALE 2 about its start: twice as long.
    let h = &sticks[3];
    let ps = props_of(&s, h);
    let (a, len3) = (point(&ps, "start"), num(&ps, "length_ft"));
    s.execute("scale", &json!({"handles": [h], "base": [a.x, a.y], "factor": 2})).expect("scale");
    assert_props_on_body(&s, h, "scale");
    assert!((num(&props_of(&s, h), "length_ft") - 2.0 * len3).abs() < 0.01);
    count_agrees(&mut s, "scale");

    // Undone, each is as built again.
    for _ in 0..4 {
        s.execute("undo", &json!({})).expect("undo");
    }
    for h in &sticks {
        assert_props_on_body(&s, h, "undone");
    }
    count_agrees(&mut s, "undone");
}

#[test]
fn a_bent_stick_edited_keeps_its_bend_and_a_hand_move_is_put_back_with_its_props() {
    let mut s = building(None);
    // The home run turns down into the drop: 3/4" EMT bent by hand, the bend inside one stick.
    let bent: Vec<String> = atoms(&s, "conduit", "circuit", "LP1-3").into_iter().filter(|h| turns(&line_of(&entity(&s, h))) == 1).collect();
    assert_eq!(bent.len(), 1, "one stick with the field bend in it");
    let h = &bent[0];
    assert_props_on_body(&s, h, "built");
    let line = line_of(&entity(&s, h));
    let len = num(&props_of(&s, h), "length_ft");

    // A foot longer: the bend stays where it is, the last leg grows.
    let e = s.execute("bim.atoms.edit", &json!({"handle": h, "length_ft": len + 1.0})).expect("edit");
    assert_eq!(e["bends"], json!({"before": 1, "after": 1}), "{e}");
    let line2 = line_of(&entity(&s, h));
    assert_eq!(turns(&line2), 1, "the bend is kept: {line2:?}");
    assert!((line2[0] - line[0]).len() < 1e-6 && (line2[1] - line[1]).len() < 1e-6, "{line:?} → {line2:?}");
    assert_props_on_body(&s, h, "bim.atoms.edit");
    count_agrees(&mut s, "bim.atoms.edit");

    // So short the bend would be cut off: refused, saying why; nothing changes.
    let to_bend = (line[1] - line[0]).len() / 12.0;
    let err = s.execute("bim.atoms.edit", &json!({"handle": h, "length_ft": to_bend * 0.5})).expect_err("refused");
    assert!(err.to_string().contains("bend"), "{err}");
    assert_eq!(turns(&line_of(&entity(&s, h))), 1);

    // 3DMOVE it 2 ft along x: its ends follow and the bend goes with it.
    s.execute("3dmove", &json!({"handles": [h], "delta": [24, 0, 0]})).expect("3dmove");
    assert_props_on_body(&s, h, "3dmove bent");
    assert_eq!(turns(&line_of(&entity(&s, h))), 1);

    // A straight stick moved by hand: the rebuild moves it again, its props with it.
    let straight = atoms(&s, "conduit", "size", "1\"");
    let k = &straight[0];
    s.execute("3dmove", &json!({"handles": [k], "delta": [0, 18, 6]})).expect("3dmove");
    assert_props_on_body(&s, k, "moved");
    let moved_to = point(&props_of(&s, k), "start");
    s.execute("model.build", &json!({"force": true, "route": false})).expect("rebuild");
    let all = atoms(&s, "conduit", "size", "1\"");
    let back = all.iter().find(|x| (point(&props_of(&s, x), "start") - moved_to).len() <= 0.1);
    let back = back.unwrap_or_else(|| panic!("the moved stick is put back where it was moved, its start with it ({moved_to:?})"));
    for x in &all {
        assert_props_on_body(&s, x, "rebuilt");
    }
    assert_props_on_body(&s, back, "put back");
    count_agrees(&mut s, "rebuilt");
}

#[test]
fn a_cable_moved_or_stretched_keeps_its_length_and_height_on_its_body() {
    let mut s = building(Some("NM cable"));
    let cables = atoms(&s, "cable", "circuit", "LP1-3");
    assert_eq!(cables.len(), 1);
    let h = &cables[0];
    let ps = props_of(&s, h);
    let (len, run, z) = (num(&ps, "length_ft"), num(&ps, "run_ft"), num(&ps, "elevation"));
    s.execute("3dmove", &json!({"handles": [h], "delta": [0, 0, -6]})).expect("3dmove");
    let ps = props_of(&s, h);
    assert_eq!((num(&ps, "length_ft"), num(&ps, "run_ft")), (len, run), "a move doesn't lengthen it");
    assert!((num(&ps, "elevation") - z + 0.5).abs() < 0.011, "{z} → {}", num(&ps, "elevation"));
    // Its box end pulled 3 ft over in plan: what its body gained, its length and run gain.
    let body0 = line_in(&line_of(&entity(&s, h)));
    let n = match &entity(&s, h).kind {
        EntityKind::Mesh(m) => m.vertices.len(),
        _ => 0,
    };
    let s_ = match &entity(&s, h).kind {
        EntityKind::Mesh(m) => m.faces.last().map_or(0, |f| f.v.len()),
        _ => 0,
    };
    let grips: Vec<Value> = (n - s_..n).map(|i| json!([h, i])).collect();
    s.execute("grip.stretch", &json!({"grips": grips, "delta": [0, 36]})).expect("grip.stretch");
    let gained = (line_in(&line_of(&entity(&s, h))) - body0) / 12.0;
    assert!(gained > 0.5, "{gained}");
    let ps = props_of(&s, h);
    assert!((num(&ps, "length_ft") - len - gained).abs() < 0.01, "{len} + {gained} → {}", num(&ps, "length_ft"));
    assert!((num(&ps, "run_ft") - run - gained).abs() < 0.011, "{run} + {gained} → {}", num(&ps, "run_ft"));
    let c = s.execute("bim.count", &json!({"kind": "cable", "verify": true})).expect("count");
    assert_eq!(c["verify"]["matches"], json!(true), "{c}");
}
