//! Q6917: a truss's body is built from its profile, never one solid box of its envelope (span x
//! overall height x plies) unless it is a flat parallel-chord truss.
//!
//! The made-up case of the finding: mono "kicker" trusses carry a sloped roof from a parapet down
//! to the flat deck, 3' span, heel 4", top chord 45 degrees up to the parapet face, 24" on
//! centre. Placed by hand (`element.add`), each is its chords and webs under the sloped
//! sheathing laid on its top chords; drawn on a truss layout, each is its chords and webs under
//! the deck it carries, its high end against the parapet. Nothing of a truss is above the roof
//! sheathing's underside or under its bearing.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{EntityKind, Handle, props};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// One storey, 10' to its roof bearing (12 units a foot, the drawing in inches).
fn storey() -> Session {
    let mut s = Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}]
        }}),
    )
    .unwrap();
    s
}

fn verts(s: &Session, h: &str) -> Vec<Vec3> {
    let d = s.doc().unwrap();
    let e = Handle::parse_hex(h).and_then(|h| d.model.get(h)).unwrap_or_else(|| panic!("no element {h}"));
    match &e.kind {
        EntityKind::Mesh(m) => m.vertices.clone(),
        k => panic!("{h} is no mesh: {k:?}"),
    }
}

fn prop(s: &Session, h: &str, k: &str) -> String {
    let d = s.doc().unwrap();
    Handle::parse_hex(h)
        .and_then(|h| d.model.get(h))
        .map(|e| props::read(&e.common.xdata).get(k).map(props::Prop::text).unwrap_or_default())
        .unwrap_or_default()
}

fn handles(r: &Value) -> Vec<String> {
    r["elements"].as_array().unwrap_or_else(|| panic!("{r}")).iter().filter_map(|h| h.as_str().map(str::to_string)).collect()
}

fn top(v: &[Vec3], keep: impl Fn(&Vec3) -> bool) -> f64 {
    v.iter().filter(|p| keep(p)).map(|p| p.z).fold(f64::NEG_INFINITY, f64::max)
}

/// Four kickers by hand, each from x 17' (its low end) to the parapet face at x 20', 40" tall,
/// bearing at 10': each is under the 45 degree plane from its heel (the rule's 4" when it gives
/// none) to its 40" at the parapet, and above its bearing; a flat truss stays its envelope.
#[test]
fn a_mono_truss_placed_by_hand_is_its_chords_and_webs_under_its_slope() {
    let mut s = storey();
    let r = s
        .execute(
            "element.add",
            &json!({"family": "truss", "type": "MK3 MONO", "level": "L1", "unit": "ft", "start": [17, 2], "end": [20, 2],
                "size_in": [1.5, 40], "bottom_ft": 10, "repeat": {"count": 4, "spacing_in": 24}}),
        )
        .unwrap();
    let hs = handles(&r);
    assert_eq!(hs.len(), 4, "{r}");
    // The sheathing's underside on the top chords: 4" over the bearing at x 204", 40" at 240".
    let plane = |x: f64| 120.0 + 4.0 + (x - 204.0);
    for h in &hs {
        let v = verts(&s, h);
        let over = v.iter().map(|p| p.z - plane(p.x)).fold(f64::NEG_INFINITY, f64::max);
        let under = v.iter().map(|p| p.z - 120.0).fold(f64::INFINITY, f64::min);
        // Before the fix: one box 40" tall from end to end, 36" through the sheathing at its heel.
        eprintln!("{h}: {} vertices, {over:.2}\" over the sheathing, {under:.2}\" under the bearing", v.len());
        assert!(over <= 1e-6, "{h}: {over}\" through the sloped sheathing");
        assert!(under >= -1e-6, "{h}: {under}\" under its bearing");
        assert!(v.len() > 8, "{h}: its chords and webs, not one box: {} vertices", v.len());
        assert!((top(&v, |p| p.x > 239.0) - 160.0).abs() < 1e-6, "{h}: its full height at the parapet face");
        assert!(top(&v, |p| p.x < 205.0) <= 124.0 + 1.0 + 1e-6, "{h}: its heel at the low end");
        assert_eq!(prop(&s, h, "truss_profile"), "mono");
        assert_eq!(prop(&s, h, "heel").parse::<f64>().ok(), Some(4.0));
    }
    // The design's heel and lumber, its high end at its start: mirrored, a 2x6 top chord.
    let h = &hs[0];
    s.execute("element.edit", &json!({"handle": h, "truss": {"heel_in": 6, "high_end": "start", "top_chord": "2x6"}})).unwrap();
    let v = verts(&s, h);
    assert!((top(&v, |p| p.x < 205.0) - 160.0).abs() < 1e-6, "high at its start");
    assert!(top(&v, |p| p.x > 239.0) <= 126.0 + 1e-6, "its 6\" heel at its end");
    assert_eq!(prop(&s, h, "heel").parse::<f64>().ok(), Some(6.0));
    // A pitch instead of a heel: the heel is what the rise leaves (40" less 12/12 over 30").
    let r = s
        .execute(
            "element.add",
            &json!({"family": "truss", "level": "L1", "unit": "ft", "start": [0, 20], "end": [2.5, 20], "size_in": [1.5, 40], "bottom_ft": 10,
                "truss": {"profile": "mono", "pitch": 12}}),
        )
        .unwrap();
    let v = verts(&s, &handles(&r)[0]);
    assert!(top(&v, |p| p.x < 1.0) <= 130.0 + 1e-6, "{:?}", top(&v, |p| p.x < 1.0));
    // A flat (parallel-chord) truss is its envelope.
    let r = s
        .execute(
            "element.add",
            &json!({"family": "truss", "type": "FLAT", "level": "L1", "unit": "ft", "start": [0, 30], "end": [20, 30], "size_in": [1.5, 24], "bottom_ft": 10}),
        )
        .unwrap();
    assert_eq!(verts(&s, &handles(&r)[0]).len(), 8, "a flat truss is one box");
    // Bad profile values are refused.
    let bad = |s: &mut Session, t: Value| {
        s.execute("element.add", &json!({"family": "truss", "level": "L1", "start": [0, 0], "end": [36, 0], "size_in": [1.5, 40], "truss": t}))
            .is_err()
    };
    assert!(bad(&mut s, json!({"high_end": "middle"})));
    assert!(bad(&mut s, json!({"heel_in": -1})));
    assert!(bad(&mut s, json!({"top_chord": "lots"})));
    assert!(bad(&mut s, json!("mono")));
}

/// The roof framing's members a label marks: their tags and vertices.
fn marked(s: &Session, label: &str) -> Vec<(Vec<String>, Vec<Vec3>)> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("roof-framing"))
        .filter(|e| e.common.xdata.iter().any(|t| t.value == format!("mark:{label}")))
        .filter_map(|e| match &e.kind {
            EntityKind::Mesh(m) => Some((e.common.xdata.iter().map(|t| t.value.clone()).collect(), m.vertices.clone())),
            _ => None,
        })
        .collect()
}

/// The layout of the truss layout test with a row of kickers MK1 along the north edge (3' from
/// 57' to the edge at 60', every 2'), its design a mono 40" tall with a 5" heel; the roof framed
/// 24" deep bearing at 10', the deck on it: its underside at 12'.
fn kicker_layout() -> Value {
    let mut l = super::trusslayout::layout();
    let p = |x: f64, y: f64| [2.0 + x / 8.0, 2.0 + y / 8.0];
    let mut x = 5.0;
    let mut k = 0;
    while x <= 95.0 + 1e-9 {
        l["pages"][0]["trusses"].as_array_mut().unwrap().push(json!({"label": "MK1", "a": p(x, 57.0), "b": p(x, 60.0), "labelled": k % 4 == 0}));
        x += 2.0;
        k += 1;
    }
    l["designs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"label": "MK1", "qty": 46, "ply": 1, "kind": "mono", "type_text": "MONO", "height_in": 40, "heel_in": 5, "page": 10}));
    l
}

#[test]
fn a_mono_truss_a_layout_draws_is_built_from_its_profile_under_the_deck() {
    let (bear, deck) = (120.0, 144.0);
    let edge = 720.0;
    for parapet in [Some(4.0), None] {
        let mut s = super::trusslayout::building_with(Some(kicker_layout()), parapet);
        let r = s.execute("model.build", &json!({})).unwrap();
        let k = marked(&s, "MK1");
        assert_eq!(k.len(), 46, "{}", r["trussLayout"]);
        for (x, v) in &k {
            let over = v.iter().map(|p| p.z - deck).fold(f64::NEG_INFINITY, f64::max);
            let under = v.iter().map(|p| p.z - bear).fold(f64::INFINITY, f64::min);
            // Before the fix: a box from the bearing up to its 40", 16" through the deck.
            assert!(over <= 1e-6 && under >= -1e-6, "{over} over the deck, {under} under the bearing: {x:?}");
            assert!(v.len() > 8, "its chords and webs: {}", v.len());
            assert!(x.iter().any(|t| t == "profile:mono") && x.iter().any(|t| t == "heel_in:5"), "{x:?}");
            let (inner, outer) = (top(v, |p| p.y < edge - 35.0), top(v, |p| p.y > edge - 1.0));
            match parapet {
                // A kicker: high against the parapet, its 5" heel at the inner end.
                Some(_) => {
                    assert!(inner <= bear + 5.0 + 1e-6 && (outer - deck).abs() < 1e-6, "{inner} {outer}: {x:?}");
                    assert!(x.iter().any(|t| t.starts_with("profile_basis:mono") && t.contains("against the parapet")), "{x:?}");
                }
                // No parapet: a lean-to, high at its inner end.
                None => assert!(outer <= bear + 5.0 + 1e-6 && (inner - deck).abs() < 1e-6, "{inner} {outer}: {x:?}"),
            }
        }
        // The commons rise to mid-span under the deck; the flats stay their envelope.
        for (x, v) in marked(&s, "CT1") {
            assert!(x.iter().any(|t| t == "profile:peak"), "{x:?}");
            assert!(v.iter().all(|p| p.z <= deck + 1e-6 && p.z >= bear - 1e-6));
        }
        assert!(marked(&s, "FL01").iter().all(|(_, v)| v.len() == 8));
    }
}
