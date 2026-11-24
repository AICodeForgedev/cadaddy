//! Q6861 fix-wirefollow-copied-sticks-cross-building: a wire follows the raceway that joins ITS
//! two boxes, whatever build id the sticks carry. Re-laying a run by hand usually means copying a
//! clean stick of another run in place and reshaping it: the copy keeps its source run's id. A
//! later nudge of any stick must not stitch the source run's wires through that copy (across the
//! building), nor jump the run's own wires across a gap: every wire stays in its raceway, its
//! length unchanged.

use std::collections::BTreeMap;

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Space};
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

fn check(s: &Session) -> Value {
    cadaddy_engine::cmd::mepatoms::wire_check(s.doc().expect("doc"))
}

/// Each run's conductors (no pigtails): handle → (run, length, body's low and high corners).
fn conductors(d: &Drawing) -> BTreeMap<Handle, (String, f64, [f64; 6])> {
    atoms(d, "wire")
        .into_iter()
        .filter(|w| ps(w).get("pigtail_of").is_none())
        .map(|w| {
            let EntityKind::Mesh(m) = &w.kind else { panic!("a wire is a mesh") };
            let mut b = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
            for v in &m.vertices {
                b = [b[0].min(v.x), b[1].min(v.y), b[2].min(v.z), b[3].max(v.x), b[4].max(v.y), b[5].max(v.z)];
            }
            (w.handle, (text(&ps(w), "run"), text(&ps(w), "length_ft").parse().unwrap_or(f64::NAN), b))
        })
        .collect()
}

/// The runs' sticks, by run.
fn sticks(d: &Drawing) -> BTreeMap<String, Vec<Handle>> {
    let mut out: BTreeMap<String, Vec<Handle>> = BTreeMap::new();
    for e in atoms(d, "conduit") {
        out.entry(text(&ps(e), "run")).or_default().push(e.handle);
    }
    out
}

fn nudge(s: &mut Session, h: Handle) {
    s.execute("3dmove", &json!({"handles": [h.hex()], "delta": [0.0, 0.0, 0.01]})).expect("nudge");
    s.execute("3dmove", &json!({"handles": [h.hex()], "delta": [0.0, 0.0, -0.01]})).expect("nudge back");
}

/// Three receptacles on a made-up room's south wall: two box-to-box branch runs and the home run
/// to the panel (3 sticks: down the wall, across the ceiling, up to the panel).
fn three_receptacles() -> Session {
    routed_room(&[("receptacle", 8.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0), ("receptacle", 16.0, 0.8, 18.0)])
}

#[test]
fn a_stick_copied_from_another_run_into_a_runs_path_carries_no_wire_across_the_building() {
    let mut s = three_receptacles();
    let d = s.doc().expect("doc");
    let built = conductors(d);
    let runs = sticks(d);
    let wired = |r: &String| built.values().any(|w| &w.0 == r);
    // B: a run of 3 sticks or more with conductors; A: another run with conductors.
    let (b_run, b_sticks) = runs.iter().find(|(r, v)| v.len() >= 3 && wired(r)).map(|(r, v)| (r.clone(), v.clone())).expect("a run of 3 sticks");
    let (a_run, a_sticks) =
        runs.iter().find(|(r, v)| **r != b_run && !v.is_empty() && wired(r)).map(|(r, v)| (r.clone(), v.clone())).expect("another run");
    assert_eq!(check(&s)["wiresOutside"], json!(0), "as built every wire lies in its raceway: {}", check(&s));
    let middle = *b_sticks.get(1).expect("B's middle stick");
    // A clean stick of A copied in place of B's middle stick and reshaped to it (the copy keeps
    // A's build id and run), then B's own stick there erased.
    let copy = {
        let d = s.doc_mut().expect("doc");
        let source = d.model.get(*a_sticks.first().expect("a stick of A")).expect("A's stick").clone();
        let shape = d.model.get(middle).expect("B's stick").kind.clone();
        d.add(&Space::Model, source.common.clone(), shape).expect("the copy")
    };
    s.execute("erase", &json!({"handles": [middle.hex()]})).expect("erase B's own stick");
    // Every stick of both runs and the copy nudged 0.01 in and back, one at a time.
    for h in b_sticks.iter().filter(|h| **h != middle).chain(&a_sticks).chain([&copy]) {
        nudge(&mut s, *h);
    }
    let d = s.doc().expect("doc");
    let now = conductors(d);
    let mut crossing = Vec::new();
    for (h, (run, was, b0)) in &built {
        let Some((_, len, b1)) = now.get(h) else { panic!("wire {} of {run} is kept", h.hex()) };
        let w = d.model.get(*h).expect("wire");
        let grew = (0..3).map(|k| (b0[k] - b1[k]).max(b1[k + 3] - b0[k + 3])).fold(0.0, f64::max);
        if (len - was).abs() > 0.01 || grew > 0.5 || text(&ps(w), "review").contains("not closed") {
            crossing.push(format!("{} of {run}: {was:.2} ft -> {len:.2} ft, body grew {grew:.1} in, review {:?}", h.hex(), text(&ps(w), "review")));
        }
    }
    assert!(crossing.is_empty(), "no wire left its raceway or changed length (A {a_run}, B {b_run}):\n{}", crossing.join("\n"));
    let c = check(&s);
    assert_eq!(c["wiresOutside"], json!(0), "every wire lies inside the sticks that join its boxes: {c}");
}
