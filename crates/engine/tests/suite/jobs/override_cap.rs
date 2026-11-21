//! Q6844: hand work on a built model has no fixed ceiling of 100,000 overrides, and an erased
//! hand-made element gives its override back. A one-level model of two rooms; its override store
//! is filled past 100,000 records (as a large model finished by hand holds), then elements are
//! placed by hand, a generated wall is moved and given a property, and placed elements are taken
//! out again by every route (ERASE, `element.delete`, OOPS bringing one back).

use std::time::Instant;

use crate::helper::{scratch, serial};
use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::overrides::{Author, Change, ElementKey, Override, Overrides, Status};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// The old fixed ceiling.
const OLD_CAP: usize = 100_000;

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
}

/// Two 20' x 10' rooms of 6" walls side by side (feet; the drawing is in inches).
fn plan() -> Drawing {
    let mut d = Drawing::new_imperial();
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    for x0 in [0.0, 20.0] {
        let o = [((0., 0.), (20., 0.)), ((20., 0.), (20., 10.)), ((20., 10.), (0., 10.)), ((0., 10.), (0., 0.))];
        let i = [((0.5, 0.5), (19.5, 0.5)), ((19.5, 0.5), (19.5, 9.5)), ((19.5, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))];
        for ((ax, ay), (bx, by)) in o.into_iter().chain(i) {
            push(&mut d, "A-WALL", EntityKind::Line(Line { a: p((ax + x0, ay)), b: p((bx + x0, by)) }));
        }
    }
    d
}

fn built() -> Session {
    let mut s = Session::empty();
    s.open_drawing(plan(), "Sample Floor Plan", None);
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// The store `s` holds plus `n` earlier hand edits of elements long gone (each a moved element
/// of a part no build makes here, kept as a record: listed, never dropped), as a model brought to
/// completion by hand holds them.
fn fill(s: &mut Session, n: usize) {
    let d = s.doc_mut().expect("doc");
    let mut o = d.overrides.as_deref().and_then(|t| Overrides::from_json(t).ok()).unwrap_or_default();
    for k in 0..n {
        let Some(id) = o.take_id() else { break };
        o.items.push(Override {
            id,
            author: Author::Agent,
            note: None,
            change: Change::Move { delta: [0.75, 0.0, 0.0] },
            target: Some(ElementKey { part: "subfloor".into(), level: "L9".into(), source: format!("{:X}", 0x10_0000 + k), at: [k as f64, 1.0] }),
            area: [k as f64, 0.0, k as f64 + 1.0, 1.0],
            area_sig: 1,
            status: Status::Active,
            applied: None,
        });
    }
    d.overrides = o.to_json().ok().into();
}

/// How many overrides the drawing keeps, and how many of them are `kind`.
fn count(s: &mut Session, kind: &str) -> (usize, usize) {
    let all = s.execute("override.list", &json!({})).expect("list");
    let c = &all["counts"];
    let total = ["active", "review", "orphaned"].iter().map(|k| c[k].as_u64().unwrap_or(0) as usize).sum();
    let of = s.execute("override.list", &json!({"kind": kind})).expect("list kind");
    (total, of["overrides"].as_array().map_or(0, Vec::len))
}

fn handles(v: &Value) -> Vec<String> {
    v["elements"].as_array().map(|a| a.iter().filter_map(|h| h.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn a_wall(s: &Session) -> String {
    let d = s.doc().expect("doc");
    d.model.iter().find(|e| made_as(e).as_deref() == Some("wall")).map(|e| e.handle.hex()).expect("a generated wall")
}

#[test]
fn hand_work_goes_on_past_a_hundred_thousand_overrides() {
    let _g = serial();
    let mut s = built();
    // Just under the old ceiling: what one hand placement costs with a store that large.
    fill(&mut s, OLD_CAP - 10);
    let t = Instant::now();
    s.execute("element.add", &json!({"family": "chair", "level": "L1", "at": [3, 5], "unit": "ft"})).expect("under the old cap");
    eprintln!("element.add with {} overrides: {:.0} ms", OLD_CAP - 10, t.elapsed().as_secs_f64() * 1000.0);
    s.execute("override.revert", &json!({"id": OLD_CAP - 9})).expect("revert");
    fill(&mut s, 10);
    let (before, _) = count(&mut s, "add");
    assert!(before >= OLD_CAP, "{before}");
    // A piece placed by hand: recorded, not refused.
    let t = Instant::now();
    let r = s.execute("element.add", &json!({"family": "chair", "level": "L1", "at": [5, 5], "unit": "ft"}));
    eprintln!("element.add with {before} overrides: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    let r = r.unwrap_or_else(|e| panic!("element.add past {OLD_CAP} overrides: {e}"));
    assert!(r["element"]["override"].as_str().is_some_and(|l| l.starts_with("OV-")), "{r}");
    assert_eq!(count(&mut s, "add"), (before + 1, 1));
    // A generated wall moved and given a property: each recorded too.
    let w = a_wall(&s);
    s.execute("override.add", &json!({"handle": w, "kind": "move", "delta": [0, 3, 0]})).unwrap_or_else(|e| panic!("move past the old cap: {e}"));
    s.execute("bim.props.set", &json!({"handle": w, "key": "fire_rating", "value": "1 HR"}))
        .unwrap_or_else(|e| panic!("props past the old cap: {e}"));
    assert_eq!(count(&mut s, "props").1, 1);
    assert_eq!(count(&mut s, "add").0, before + 3);
    // And a run of copies side by side, every one recorded.
    let r = s
        .execute("element.add", &json!({"family": "chair", "level": "L1", "at": [25, 3], "unit": "ft", "repeat": {"count": 20, "spacing_in": 18}}))
        .expect("repeat");
    assert_eq!(handles(&r).len(), 20, "{r}");
    assert_eq!(count(&mut s, "add"), (before + 23, 21));
}

#[test]
fn an_erased_hand_made_element_gives_its_override_back() {
    let _g = serial();
    let mut s = built();
    let base = count(&mut s, "add").0;
    let r = s
        .execute("element.add", &json!({"family": "chair", "level": "L1", "at": [2, 3], "unit": "ft", "repeat": {"count": 10, "spacing_in": 18}}))
        .expect("place");
    let hs = handles(&r);
    assert_eq!(hs.len(), 10, "{r}");
    assert_eq!(count(&mut s, "add"), (base + 10, 10));
    // ERASE (by handles, as an agent calls it) gives the overrides of what it took out back.
    let e = s.execute("erase", &json!({"handles": &hs[..4]})).expect("erase");
    assert_eq!(e["erased"], json!(4), "{e}");
    assert_eq!(count(&mut s, "add"), (base + 6, 6), "after ERASE");
    // ERASE at the command line, the selection made first.
    s.set_selection(vec![Handle::parse_hex(&hs[4]).expect("hex")]);
    s.cmdline("erase").expect("erase typed");
    assert_eq!(count(&mut s, "add"), (base + 5, 5), "after a typed ERASE");
    // element.delete gives its override back too.
    s.execute("element.delete", &json!({"handle": hs[5]})).expect("element.delete");
    assert_eq!(count(&mut s, "add"), (base + 4, 4), "after element.delete");
    // OOPS brings the typed ERASE's chair back: it is recorded again (else no override keeps it).
    s.cmdline("oops").expect("oops");
    assert!(s.doc().expect("doc").model.get(Handle::parse_hex(&hs[4]).expect("hex")).is_some(), "OOPS brought the chair back");
    assert_eq!(count(&mut s, "add"), (base + 5, 5), "after OOPS");
    // A rebuild keeps exactly the chairs still placed, each with one override.
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let kept = 5;
    assert_eq!(count(&mut s, "add"), (base + kept, kept), "after the rebuild");
    let l = s.execute("element.list", &json!({"family": "chair"})).expect("list");
    assert_eq!(l["total"].as_u64(), Some(kept as u64), "{l}");
    // Hiding the overrides takes the placed pieces out without erasing them: shown again, each
    // is back with its override.
    s.execute("override.show", &json!({"on": false})).expect("hide");
    assert_eq!(count(&mut s, "add"), (base + kept, kept), "hidden");
    s.execute("override.show", &json!({"on": true})).expect("show");
    assert_eq!(count(&mut s, "add"), (base + kept, kept), "shown again");
    let l = s.execute("element.list", &json!({"family": "chair"})).expect("list");
    assert_eq!(l["total"].as_u64(), Some(kept as u64), "{l}");
    // Placing and erasing again and again costs nothing in the end (re-typing mistyped pieces).
    for k in 0..30 {
        let r = s.execute("element.add", &json!({"family": "chair", "level": "L1", "at": [30, 2 + k % 6], "unit": "ft"})).expect("again");
        let h = r["element"]["handle"].as_str().expect("handle").to_string();
        s.execute("erase", &json!({"handles": [h]})).expect("erase again");
    }
    assert_eq!(count(&mut s, "add"), (base + kept, kept), "after 30 place-and-erase rounds");
    // A hand-drawn object registered as a missing item (override.add kind add), then erased.
    let line = s.execute("line", &json!({"points": [[60, 60], [90, 60]]})).expect("line");
    let h = line["handles"][0].as_str().or_else(|| line["handle"].as_str()).map(str::to_string).expect("line handle");
    s.execute("override.add", &json!({"handle": h, "kind": "add"})).expect("registered");
    assert_eq!(count(&mut s, "add"), (base + kept + 1, kept + 1), "registered");
    s.execute("erase", &json!({"handles": [h]})).expect("erase line");
    assert_eq!(count(&mut s, "add"), (base + kept, kept), "an erased registered object gives its override back");
}

#[test]
fn pieces_placed_and_erased_inside_one_script_leave_no_override_behind() {
    let _g = serial();
    let mut s = built();
    let base = count(&mut s, "add").0;
    // A script (one outer command, as a batch of agent calls or a replay runs) placing a piece
    // and erasing it again, ten times over, and keeping one more.
    let dir = scratch("q6844-script");
    let mut text = String::new();
    for k in 0..10 {
        // The 20 in chair at (3 + k, 4) ft, taken out by a window round it (inches).
        let x = 36 + 12 * k;
        text.push_str(&format!(
            "element.add {{\"family\": \"chair\", \"level\": \"L1\", \"at\": [{}, 4], \"unit\": \"ft\"}}\nerase\nW\n{},34\n{},62\n\n",
            3 + k,
            x - 14,
            x + 14
        ));
    }
    text.push_str("element.add {\"family\": \"chair\", \"level\": \"L1\", \"at\": [30, 4], \"unit\": \"ft\"}\n");
    let path = dir.join("retype.scr");
    std::fs::write(&path, text).expect("script");
    s.settings.trustedpaths = dir.to_string_lossy().into_owned();
    s.execute("script", &json!({"path": path.to_string_lossy()})).expect("script");
    let l = s.execute("element.list", &json!({"family": "chair"})).expect("list");
    let after_script = (l["total"].as_u64(), count(&mut s, "add"));
    // And a rebuild doesn't bring the erased ones back.
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let l = s.execute("element.list", &json!({"family": "chair"})).expect("list");
    let rebuilt = (l["total"].as_u64(), count(&mut s, "add"));
    eprintln!("chairs, (overrides, adds): after the script {after_script:?}, after a rebuild {rebuilt:?}");
    assert_eq!(after_script, (Some(1), (base + 1, 1)), "one chair kept, the erased pieces' overrides given back");
    assert_eq!(rebuilt, (Some(1), (base + 1, 1)), "the rebuild keeps one chair: {l}");
}
