//! Q6842: a copied element re-typed by its properties reports its own type and size. A copy of
//! one element keeps the source's build record (type, size) until it is re-typed; once
//! `bim.props.set` or `bim.atoms.edit` sets its type, item or size, `bim.element`, the tree and
//! the takeoff report the new member, a rebuild keeps it, and the source is untouched. Made-up
//! one-level models: a framing member, a post and a piece of equipment, each copied and re-typed.

use crate::helper::serial;
use cadaddy_engine::Session;
use cadaddy_engine::cmd::bimlook;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
}

/// One 24' x 16' room of 6" walls (feet; the drawing is in inches).
fn built() -> Session {
    let mut d = Drawing::new_imperial();
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let o = [((0., 0.), (24., 0.)), ((24., 0.), (24., 16.)), ((24., 16.), (0., 16.)), ((0., 16.), (0., 0.))];
    let i = [((0.5, 0.5), (23.5, 0.5)), ((23.5, 0.5), (23.5, 15.5)), ((23.5, 15.5), (0.5, 15.5)), ((0.5, 15.5), (0.5, 0.5))];
    for (a, b) in o.into_iter().chain(i) {
        push(&mut d, "A-WALL", EntityKind::Line(Line { a: p(a), b: p(b) }));
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Copy Retype", None);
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

fn add(s: &mut Session, p: Value) -> String {
    let r = s.execute("element.add", &p).unwrap_or_else(|e| panic!("element.add {p}: {e}"));
    r["element"]["handle"].as_str().expect("a handle").to_string()
}

fn copy(s: &mut Session, h: &str, dy_in: f64) -> String {
    let r = s.execute("copy", &json!({"handles": [h], "delta": [0.0, dy_in]})).expect("copy");
    r["handles"][0].as_str().expect("the copy").to_string()
}

fn element(s: &mut Session, h: &str) -> Value {
    s.execute("bim.element", &json!({"handle": h})).unwrap_or_else(|e| panic!("bim.element {h}: {e}"))
}

fn tag(s: &Session, h: &str, key: &str) -> Option<String> {
    let d = s.doc().ok()?;
    let e = d.model.get(Handle::parse_hex(h)?)?;
    bimlook::made_tag(e, key).map(str::to_string)
}

/// The types `bim.tree` files the model's elements under, with their counts.
fn tree_types(s: &mut Session) -> String {
    s.execute("bim.tree", &json!({"depth": 9})).map(|v| v.to_string()).unwrap_or_default()
}

#[test]
fn a_copied_member_retyped_by_its_properties_reports_the_new_type_and_size() {
    let _g = serial();
    let mut s = built();
    let src = add(
        &mut s,
        json!({"family": "joist", "level": "L1", "start": [1, 4], "end": [23, 4], "unit": "ft", "type": "16 in I-joist", "size_in": [2.5, 16]}),
    );
    let src_el = element(&mut s, &src);
    assert_eq!(src_el["type"], "16 in I-joist", "{src_el}");
    // A copy re-typed by bim.props.set.
    let c1 = copy(&mut s, &src, 16.0);
    assert_eq!(element(&mut s, &c1)["type"], "16 in I-joist", "a fresh copy is what it was copied from");
    s.execute("bim.props.set", &json!({"handle": c1, "props": {"type": "2x8 joist", "item": "2x8 joist", "size": "2x8"}})).expect("props.set");
    let el = element(&mut s, &c1);
    assert_eq!(el["type"], "2x8 joist", "{el}");
    assert_eq!(el["size"], "2x8", "{el}");
    // A copy re-typed by bim.atoms.edit.
    let c2 = copy(&mut s, &src, 32.0);
    s.execute("bim.atoms.edit", &json!({"handle": c2, "size": "2x8", "type": "2x8 joist"})).expect("atoms.edit");
    let el = element(&mut s, &c2);
    assert_eq!(el["type"], "2x8 joist", "{el}");
    assert_eq!(el["size"], "2x8", "{el}");
    // Only the item set (what it is bought as): the type follows it.
    let c3 = copy(&mut s, &src, 48.0);
    s.execute("bim.props.set", &json!({"handle": c3, "key": "item", "value": "2x8 joist"})).expect("item");
    assert_eq!(element(&mut s, &c3)["type"], "2x8 joist");
    // The source is still what it was.
    let src_el = element(&mut s, &src);
    assert_eq!(src_el["type"], "16 in I-joist", "{src_el}");
    assert_eq!(tag(&s, &src, "size").as_deref(), src_el["size"].as_str(), "{src_el}");
    // The tree files the copies under their own type.
    let tree = tree_types(&mut s);
    assert!(tree.contains("2x8 joist"), "{tree}");
}

#[test]
fn a_copied_post_and_unit_retyped_keep_their_type_through_a_rebuild() {
    let _g = serial();
    let mut s = built();
    let stud = add(&mut s, json!({"family": "column", "level": "L1", "at": [6, 8], "unit": "ft", "type": "2x6 wood stud", "size_in": [1.5, 5.5]}));
    let unit = add(
        &mut s,
        json!({"family": "equipment", "kind": "fan_coil", "level": "L1", "at": [12, 8], "unit": "ft", "type": "Fan coil small", "size_in": [24, 24, 12], "bottom_ft": 7}),
    );
    let post = copy(&mut s, &stud, 48.0);
    let unit2 = copy(&mut s, &unit, 48.0);
    s.execute("bim.props.set", &json!({"handle": post, "props": {"type": "Engineered post", "size": "5 1/4x5 1/4"}})).expect("post");
    s.execute("bim.props.set", &json!({"handle": unit2, "key": "type", "value": "Fan coil large"})).expect("unit");
    for (h, ty) in [(&post, "Engineered post"), (&unit2, "Fan coil large"), (&stud, "2x6 wood stud"), (&unit, "Fan coil small")] {
        let el = element(&mut s, h);
        assert_eq!(el["type"], ty, "{h}: {el}");
    }
    assert_eq!(element(&mut s, &post)["size"], "5 1/4x5 1/4");
    // A rebuild of the model keeps the copies and what they were re-typed to.
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let d = s.doc().expect("doc");
    let types: Vec<String> = d.model.iter().filter_map(|e| bimlook::made_tag(e, "type").map(str::to_string)).collect();
    for ty in ["Engineered post", "Fan coil large", "2x6 wood stud", "Fan coil small"] {
        assert!(types.iter().any(|t| t == ty), "{ty} after the rebuild: {types:?}");
    }
}

#[test]
fn clearing_a_type_property_leaves_the_built_type() {
    let _g = serial();
    let mut s = built();
    let src = add(&mut s, json!({"family": "column", "level": "L1", "at": [6, 8], "unit": "ft", "type": "2x6 wood stud", "size_in": [1.5, 5.5]}));
    let c = copy(&mut s, &src, 48.0);
    s.execute("bim.props.set", &json!({"handle": c, "key": "type", "value": null})).expect("clear");
    assert_eq!(element(&mut s, &c)["type"], "2x6 wood stud");
    // A size too long for a build tag is refused by nothing but kept whole in the store; the
    // record takes it cut to the tag's length, never panicking.
    let long = "x".repeat(900);
    s.execute("bim.props.set", &json!({"handle": c, "key": "size", "value": long})).expect("long size");
    let sz = element(&mut s, &c)["size"].as_str().unwrap_or_default().to_string();
    assert!(!sz.is_empty() && sz.len() <= 250, "{}", sz.len());
}

#[test]
fn a_generated_element_retyped_by_override_takes_its_built_type_back_on_revert() {
    let _g = serial();
    let mut s = built();
    let wall = {
        let d = s.doc().expect("doc");
        d.model.iter().find(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall")).map(|e| e.handle.hex()).expect("a built wall")
    };
    let was = element(&mut s, &wall)["type"].clone();
    let r = s.execute("bim.props.set", &json!({"handle": wall, "key": "type", "value": "Retyped wall"})).expect("set");
    assert!(r["elements"][0]["override"].is_string(), "a generated element's edit is an override: {r}");
    assert_eq!(element(&mut s, &wall)["type"], "Retyped wall");
    assert_eq!(tag(&s, &wall, "built_type").map(Value::from), Some(was.clone()), "the type it was built as is kept beside it");
    // A rebuild puts the re-type back on the element it regenerates.
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let d = s.doc().expect("doc");
    assert!(d.model.iter().any(|e| bimlook::made_tag(e, "type") == Some("Retyped wall")), "the re-type is kept through the rebuild");
    // Taking the override back puts the built type back.
    let ovs = s.execute("override.list", &json!({"kind": "props"})).expect("list");
    let id = ovs["overrides"][0]["id"].clone();
    s.execute("override.revert", &json!({"id": id})).expect("revert");
    let d = s.doc().expect("doc");
    assert!(!d.model.iter().any(|e| bimlook::made_tag(e, "type") == Some("Retyped wall")), "reverted");
    let back = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| bimlook::made_tag(e, "type"))
        .any(|t| was == t);
    assert!(back, "the built type {was} is back");
    assert!(!d.model.iter().any(|e| bimlook::made_tag(e, "built_type").is_some()), "as built again: no re-type kept");
}
