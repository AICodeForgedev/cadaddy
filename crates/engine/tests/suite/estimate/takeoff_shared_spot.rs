//! Devices that share a spot or a box (fix-takeoff-devices-sharing-spot-miscounted): the takeoff
//! counts each built element once, by its own mark. Several devices built on one point (a placer
//! that pulls lights onto the nearest point of a wall gives them one spec id) gave a line per
//! mark for every element there (3 types on one spot: 9 lines, each counting the spot's every
//! element); devices whose spec tag is gone (re-read after the build) were on no line. Made-up
//! plan only.

use std::collections::BTreeSet;

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn level() -> Value {
    json!([{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9}])
}

/// A luminaire of mark `mark` drawn at `at` with spec id `id`, as the site placer tags one.
fn light(id: &str, mark: &str, at: [f64; 2]) -> Value {
    json!({"id": id, "kind": "device", "level": "Level 1", "at_ft": at, "fields": {
        "type": {"value": mark, "source": "plan"}, "device_type": {"value": format!("luminaire {mark}"), "source": "schedule"},
        "device_kind": {"value": "luminaire", "source": "schedule"}, "symbol": {"value": "", "source": "plan"}}})
}

/// A duplex receptacle of mark `mark` at `at` with spec id `id`.
fn receptacle(id: &str, mark: &str, at: [f64; 2]) -> Value {
    json!({"id": id, "kind": "receptacle", "level": "Level 1", "at_ft": at, "fields": {
        "type": {"value": mark, "source": "plan"}, "device_type": {"value": "duplex receptacle", "source": "legend"},
        "symbol": {"value": "", "source": "plan"}}})
}

fn build(s: &mut Session, tags: Vec<Value>) {
    let spec = json!({"units_per_foot": 12, "levels": level(), "tags": tags});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({"route": false})).expect("build");
}

fn handles(l: &Value) -> Vec<String> {
    l["elements"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

/// The built device elements of `kind`, as `bim.props.find` finds them.
fn found(s: &mut Session, kind: &str) -> usize {
    let r = s.execute("bim.props.find", &json!({"kind": kind})).expect("find");
    r["count"].as_u64().map_or_else(|| r["elements"].as_array().map_or(0, Vec::len), |n| n as usize)
}

/// The takeoff's lines whose item starts `item`, and checks that hold on every takeoff: each
/// element on one line only, each line's `element_count` its list's length and its qty its
/// elements, and every built device on a line with no quantity gap.
fn lines_of(t: &Value, item: &str) -> Vec<Value> {
    let ls: Vec<Value> = t["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["item"].as_str().is_some_and(|i| i.starts_with(item)) && l["category"] == "devices")
        .cloned()
        .collect();
    let mut seen = BTreeSet::new();
    for l in &ls {
        let hs = handles(l);
        assert_eq!(l["element_count"].as_u64(), Some(hs.len() as u64), "{l}");
        assert_eq!(l["qty"].as_f64(), Some(hs.len() as f64), "each element once: {l}");
        for h in hs {
            assert!(seen.insert(h.clone()), "{h} on two lines: {t}");
        }
    }
    assert_eq!(t["devices"]["not_on_a_line"], 0, "{}", t["devices"]);
    assert!(t["devices"]["qty_gap"].is_null(), "{}", t["devices"]);
    ls
}

/// (a) Three luminaire types on one point, one spec id between them (as a placer that pulls
/// them onto one point of a wall gives them): one line per type, each its own elements.
#[test]
fn devices_of_three_types_on_one_point_are_one_line_per_type() {
    let mut s = Session::new();
    let id = "device:Level 1:40.0,0.0";
    build(&mut s, vec![light(id, "XA", [40.0, 0.0]), light(id, "XB", [40.0, 0.0]), light(id, "XC", [40.0, 0.0]), light(id, "XC", [40.0, 0.0])]);
    assert_eq!(found(&mut s, "light_fixture"), 4, "four built");
    let t = s.execute("bim.takeoff", &json!({})).expect("takeoff");
    let ls = lines_of(&t, "luminaire");
    let by_item: Vec<(String, f64, String)> = ls
        .iter()
        .map(|l| {
            (
                l["item"].as_str().unwrap_or_default().to_string(),
                l["qty"].as_f64().unwrap_or(0.0),
                l["type_mark"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    assert_eq!(by_item.len(), 3, "one line per type: {by_item:?}");
    for (item, qty, mark) in &by_item {
        // No line counts one type under another's mark.
        assert_eq!(item, &format!("luminaire {mark}"), "{by_item:?}");
        assert_eq!(*qty, if mark == "XC" { 2.0 } else { 1.0 }, "{by_item:?}");
    }
    assert_eq!(by_item.iter().map(|x| x.1).sum::<f64>(), 4.0, "the lines sum to the elements: {by_item:?}");
}

/// (b) Four receptacles on one spot (one box): four on the takeoff; still four, by their own
/// mark, when the spec is read again and their tags are gone; (c) none off a line.
#[test]
fn four_receptacles_in_one_box_count_four_even_when_their_tags_are_gone() {
    let mut s = Session::new();
    let at = [12.0, 0.5];
    let tags: Vec<Value> = (0..4).map(|i| receptacle(&format!("device:Level 1:12.0,0.5:Q{i}"), "QD", at)).collect();
    build(&mut s, tags);
    assert_eq!(found(&mut s, "receptacle").max(found(&mut s, "device")), 4, "four built");
    let t = s.execute("bim.takeoff", &json!({})).expect("takeoff");
    let ls = lines_of(&t, "duplex receptacle");
    assert_eq!(ls.iter().filter_map(|l| l["qty"].as_f64()).sum::<f64>(), 4.0, "{ls:?}");
    // The spec read again: the devices' tags replaced by one at another point (their ids gone).
    let spec = json!({"units_per_foot": 12, "levels": level(), "tags": [receptacle("device:Level 1:30.0,0.5", "QD", [30.0, 0.5])]});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec again");
    let t = s.execute("bim.takeoff", &json!({})).expect("takeoff again");
    let ls = lines_of(&t, "duplex receptacle");
    assert_eq!(ls.iter().filter_map(|l| l["qty"].as_f64()).sum::<f64>(), 4.0, "the built four, by their own reading: {ls:?}");
    assert_eq!(t["devices"]["built"], 4, "{}", t["devices"]);
}
