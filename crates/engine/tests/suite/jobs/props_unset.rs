//! Q6936: a property key can be taken off an element. `bim.props.set` takes `unset: [key]` (the
//! keys come off) and `replace: true` (the values given are all the element keeps), and `copy`
//! takes `props` (the copies carry exactly these, not their source's keys) and `layer`. A piece
//! made by copying a similar one and re-propping it then carries the target's keys only, and a
//! takeoff by a key counts only the pieces that have it. A generated element's unset is an
//! override: kept through a rebuild, put back on revert. Made-up models: conduit pieces on a
//! feeder layer and a branch layer, and one built room.

use crate::helper::serial;
use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop, Props, Source};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line, Mesh, MeshFace, RawTag};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// A conduit piece as the build makes them: a box (feet; the drawing is in inches) with the
/// build's tag and its property store.
fn piece(d: &mut Drawing, layer: &str, x: f64, ps: &[(&str, Value)]) -> Handle {
    let v = |x: f64, y: f64, z: f64| Vec3 { x: x * 12.0, y: y * 12.0, z: z * 12.0 };
    let (lo, hi) = ([x, 0.0, 9.0], [x + 10.0, 0.1, 9.1]);
    let vertices = vec![
        v(lo[0], lo[1], lo[2]),
        v(hi[0], lo[1], lo[2]),
        v(hi[0], hi[1], lo[2]),
        v(lo[0], hi[1], lo[2]),
        v(lo[0], lo[1], hi[2]),
        v(hi[0], lo[1], hi[2]),
        v(hi[0], hi[1], hi[2]),
        v(lo[0], hi[1], hi[2]),
    ];
    let f = |a: [u32; 4]| MeshFace { v: a.to_vec(), hidden: 0 };
    let faces = vec![f([0, 3, 2, 1]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])];
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Mesh(Mesh { vertices, faces, ..Default::default() }));
    e.common.layer = layer.into();
    let x = vec![
        RawTag { code: 1001, value: "CADADDY_WALLGEN".into() },
        RawTag { code: 1000, value: "conduit".into() },
        RawTag { code: 1000, value: "L1".into() },
        RawTag { code: 1000, value: format!("{:X}", 0x900 + h.0) },
    ];
    let mut store = Props::default();
    for (k, val) in ps {
        store.set(k, Prop::new(val.clone(), Source::print("Sample Sheet E-201", None)));
    }
    e.common.xdata = props::write(&x, &store).into();
    d.ensure_layer(layer);
    d.model.push(e);
    h
}

/// Piece A of feeder F1 (with a blank circuit) and branch piece B of circuit C-1 (its circuit
/// links derived).
fn pieces() -> (Session, Handle, Handle) {
    let mut d = Drawing::new_imperial();
    let a = piece(
        &mut d,
        "E-FEEDER",
        0.0,
        &[("feeder", json!("F1")), ("conductors_of_feeder", json!("4 per set")), ("circuit", json!("")), ("size", json!("2\""))],
    );
    let b = piece(&mut d, "E-BRANCH", 20.0, &[("circuit", json!("C-1")), ("wire", json!("2#12 + 1#12G")), ("size", json!("3/4\""))]);
    let mut s = Session::empty();
    s.open_drawing(d, "Props Unset", None);
    // B linked to its circuit's panel, as a built piece is.
    s.execute("bim.props.set", &json!({"handle": b.hex(), "key": "circuit", "value": "C-1"})).expect("link B");
    (s, a, b)
}

fn props_of(s: &mut Session, h: &str) -> Value {
    s.execute("bim.props.get", &json!({"handle": h})).unwrap_or_else(|e| panic!("get {h}: {e}"))["elements"][0].clone()
}

/// An element's keys (stored and derived), sorted.
fn keys(s: &mut Session, h: &str) -> Vec<String> {
    let mut k: Vec<String> = props_of(s, h)["order"].as_array().expect("order").iter().filter_map(Value::as_str).map(str::to_string).collect();
    k.sort();
    k
}

/// B's own values as a `props` object (what a person copies from it).
fn values(s: &mut Session, h: &str) -> Value {
    let g = props_of(s, h);
    let m: serde_json::Map<String, Value> =
        g["props"].as_object().expect("props").iter().filter(|(_, p)| p["stored"] == true).map(|(k, p)| (k.clone(), p["value"].clone())).collect();
    Value::Object(m)
}

fn copy(s: &mut Session, p: Value) -> String {
    let r = s.execute("copy", &p).unwrap_or_else(|e| panic!("copy {p}: {e}"));
    r["handles"][0].as_str().expect("the copy").to_string()
}

fn layer_of(s: &Session, h: &str) -> String {
    let d = s.doc().expect("doc");
    d.model.get(Handle::parse_hex(h).expect("hex")).map(|e| e.common.layer.to_string()).unwrap_or_default()
}

/// The takeoff's conduit lines by feeder: (feeder, count).
fn by_feeder(s: &mut Session) -> Vec<(String, u64)> {
    let r = s.execute("bim.takeoff", &json!({"group_by": ["feeder"], "filter": {"kind": "conduit"}})).expect("takeoff");
    let mut out: Vec<(String, u64)> = r["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .map(|l| (l["group"]["feeder"].as_str().unwrap_or_default().to_string(), l["count"].as_u64().unwrap_or(0)))
        .collect();
    out.sort();
    out
}

#[test]
fn a_copy_re_propped_in_replace_mode_carries_exactly_the_targets_keys() {
    let (mut s, a, b) = pieces();
    let (a, b) = (a.hex(), b.hex());
    let want = values(&mut s, &b);
    // The report's way: copy A, set B's values on the copy. A plain set keeps A's other keys.
    let c = copy(&mut s, json!({"handles": [a], "delta": [0.0, 120.0]}));
    s.execute("bim.props.set", &json!({"handle": c, "props": want})).expect("set");
    assert_eq!(props_of(&mut s, &c)["props"]["feeder"]["value"], "F1", "a plain set leaves the source's keys");
    assert_eq!(by_feeder(&mut s), vec![("(none)".into(), 1), ("F1".into(), 2)], "so the copy counts in F1's takeoff");
    // Replace mode: the copy holds exactly B's keys.
    let r = s.execute("bim.props.set", &json!({"handle": c, "props": want, "replace": true})).expect("replace");
    assert_eq!(r["removed"], 2, "feeder and conductors_of_feeder came off: {r}");
    assert_eq!(keys(&mut s, &c), keys(&mut s, &b), "the copy's key list is the target's");
    assert_eq!(props_of(&mut s, &c)["props"]["circuit"]["value"], "C-1");
    // F1's takeoff counts only A.
    assert_eq!(by_feeder(&mut s), vec![("(none)".into(), 2), ("F1".into(), 1)]);
    let f1 = s.execute("bim.props.find", &json!({"kind": "conduit", "where": {"feeder": "exists"}})).expect("find");
    assert_eq!(f1["handles"], json!([a]), "only A is on a feeder");
    // The source is untouched.
    assert_eq!(props_of(&mut s, &a)["props"]["feeder"]["value"], "F1");
}

#[test]
fn copy_takes_the_copies_props_and_layer() {
    let (mut s, a, b) = pieces();
    let (a, b) = (a.hex(), b.hex());
    let want = values(&mut s, &b);
    let r = s.execute("copy", &json!({"handles": [a], "delta": [0.0, 120.0], "count": 2, "props": want, "layer": "E-BRANCH"})).expect("copy");
    assert_eq!(r["propped"], 2, "{r}");
    for c in r["handles"].as_array().expect("handles").iter().filter_map(Value::as_str) {
        assert_eq!(keys(&mut s, c), keys(&mut s, &b), "copy {c} carries B's keys only");
        assert_eq!(layer_of(&s, c), "E-BRANCH");
        assert_eq!(props_of(&mut s, c)["props"]["circuit"]["source"]["kind"], "user");
    }
    assert_eq!(layer_of(&s, &a), "E-FEEDER", "the source stays on its layer");
    assert_eq!(by_feeder(&mut s), vec![("(none)".into(), 3), ("F1".into(), 1)]);
    // One undo takes the copies back.
    s.execute("undo", &json!({})).expect("undo");
    assert_eq!(s.execute("bim.props.find", &json!({"kind": "conduit"})).expect("find")["count"], 2);
}

#[test]
fn unset_takes_keys_off_and_a_batch_step_can_too() {
    let (mut s, a, b) = pieces();
    let (a, b) = (a.hex(), b.hex());
    let r = s.execute("bim.props.set", &json!({"handle": a, "unset": ["conductors_of_feeder", "circuit", "no_such_key"]})).expect("unset");
    assert_eq!(r["removed"], 2, "{r}");
    let k = keys(&mut s, &a);
    assert!(!k.contains(&"conductors_of_feeder".to_string()) && !k.contains(&"circuit".to_string()), "{k:?}");
    assert!(k.contains(&"feeder".to_string()), "{k:?}");
    // Set and unset in one call.
    s.execute("bim.props.set", &json!({"handle": b, "props": {"feeder": "F2"}, "unset": ["wire"]})).expect("set + unset");
    let g = props_of(&mut s, &b);
    assert!(g["props"].get("wire").is_none() && g["props"]["feeder"]["value"] == "F2", "{g}");
    // A batch step takes keys off the elements it finds.
    let r =
        s.execute("bim.props.batch", &json!({"steps": [{"kind": "conduit", "where": {"feeder": "exists"}, "unset": ["feeder"]}]})).expect("batch");
    assert_eq!(r["set"], 2, "{r}");
    assert_eq!(s.execute("bim.props.find", &json!({"kind": "conduit", "where": {"feeder": "exists"}})).expect("find")["count"], 0);
}

#[test]
fn bad_unset_and_replace_calls_are_refused_and_change_nothing() {
    let (mut s, a, _) = pieces();
    let a = a.hex();
    let before = props_of(&mut s, &a);
    for (cmd, p) in [
        ("bim.props.set", json!({"handle": a, "props": {"feeder": "F2"}, "unset": ["FEEDER"]})),
        ("bim.props.set", json!({"handle": a, "replace": true})),
        ("bim.props.set", json!({"handle": a, "replace": true, "unset": ["feeder"]})),
        ("bim.props.set", json!({"handle": a, "replace": "yes", "props": {"size": "1\""}})),
        ("bim.props.set", json!({"handle": a, "unset": "feeder"})),
        ("bim.props.set", json!({"handle": a, "unset": [""]})),
        ("bim.props.set", json!({"handle": a, "unset": [7]})),
        ("bim.props.set", json!({"handle": a, "unset": ["k".repeat(100)]})),
        ("bim.props.set", json!({"handle": a, "unset": vec!["k"; 300]})),
        ("bim.props.batch", json!({"steps": [{"kind": "conduit", "props": {"feeder": "F2"}, "unset": ["feeder"]}]})),
        ("copy", json!({"handles": [a], "delta": [0.0, 12.0], "props": "feeder"})),
        ("copy", json!({"handles": [a], "delta": [0.0, 12.0], "layer": "NO-SUCH-LAYER"})),
        ("copy", json!({"handles": [a], "delta": [0.0, 12.0], "props": {"level": "L9"}})),
    ] {
        assert!(s.execute(cmd, &p).is_err(), "{cmd} {p} is refused");
    }
    assert_eq!(props_of(&mut s, &a), before);
    assert_eq!(s.execute("bim.props.find", &json!({"kind": "conduit"})).expect("find")["count"], 2, "no copy was made");
    // Copy props on something that is not an element of the model.
    let line = {
        let d = s.doc_mut().expect("doc");
        let h = Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        d.model.push(Entity::new(h, EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3 { x: 12.0, y: 0.0, z: 0.0 } })));
        h.hex()
    };
    assert!(s.execute("copy", &json!({"handles": [line], "delta": [0.0, 12.0], "props": {"circuit": "C-2"}})).is_err());
}

/// One 24' x 16' room of 6" walls, built.
fn built() -> Session {
    let mut d = Drawing::new_imperial();
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let o = [((0., 0.), (24., 0.)), ((24., 0.), (24., 16.)), ((24., 16.), (0., 16.)), ((0., 16.), (0., 0.))];
    let i = [((0.5, 0.5), (23.5, 0.5)), ((23.5, 0.5), (23.5, 15.5)), ((23.5, 15.5), (0.5, 15.5)), ((0.5, 15.5), (0.5, 0.5))];
    for (a, b) in o.into_iter().chain(i) {
        let h = Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
        e.common.layer = "A-WALL".into();
        d.model.push(e);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Props Unset Built", None);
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

/// The built wall whose centre is nearest the middle of the room's south side.
fn south_wall(s: &Session) -> String {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall"))
        .map(|e| (cadaddy_engine::doc::entity_bounds(d, e, 0).center().dist(cadaddy_engine::geom::Vec2::new(12.0 * 12.0, 0.25 * 12.0)), e.handle))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, h)| h.hex())
        .expect("a built wall")
}

#[test]
fn a_generated_elements_unset_is_kept_through_a_rebuild_and_put_back_on_revert() {
    let _g = serial();
    let mut s = built();
    let w = south_wall(&s);
    s.execute("bim.props.set", &json!({"handle": w, "props": {"fire_rating": "1 HR", "finish_a": "paint"}})).expect("set");
    // Rebuilt, then the key taken off: its override sets one key and takes the other off.
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let w = south_wall(&s);
    assert_eq!(props_of(&mut s, &w)["props"]["finish_a"]["value"], "paint");
    let r = s.execute("bim.props.set", &json!({"handle": w, "unset": ["finish_a"]})).expect("unset");
    assert!(r["elements"][0]["override"].is_string(), "a generated element's unset is an override: {r}");
    let l = s.execute("override.list", &json!({"kind": "props"})).expect("list");
    let ov = l["overrides"][0].clone();
    assert_eq!((ov["props"].clone(), ov["unset"].clone()), (json!({"fire_rating": "1 HR"}), json!(["finish_a"])), "{l}");
    assert!(props_of(&mut s, &w)["props"].get("finish_a").is_none());
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let w = south_wall(&s);
    let g = props_of(&mut s, &w);
    assert!(g["props"].get("finish_a").is_none() && g["props"]["fire_rating"]["value"] == "1 HR", "kept through the rebuild: {g}");
    // Set again: no longer taken off.
    s.execute("bim.props.set", &json!({"handle": w, "key": "finish_a", "value": "tile"})).expect("set again");
    let l = s.execute("override.list", &json!({"kind": "props"})).expect("list");
    assert!(l["overrides"][0].get("unset").is_none(), "{l}");
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let w = south_wall(&s);
    assert_eq!(props_of(&mut s, &w)["props"]["finish_a"]["value"], "tile");
    // Revert: as the build made it.
    s.execute("override.revert", &json!({"id": ov["id"]})).expect("revert");
    let w = south_wall(&s);
    let g = props_of(&mut s, &w);
    assert!(g["props"].get("finish_a").is_none() && g["props"].get("fire_rating").is_none(), "{g}");
}
