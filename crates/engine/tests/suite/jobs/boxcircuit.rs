//! Q6807 fix-box-circuit-not-from-devices: an outlet box's (and its plaster ring's) circuit and
//! panel tags are the set of the circuits of the devices in it, derived again after every device
//! circuit edit, move between boxes, copy and erase; a gang of devices on two circuits carries
//! both.

use std::collections::BTreeSet;

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn text(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn wall_line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
    e.common.layer = "A-WALL".into();
    d.model.push(e);
}

/// A 20' x 10' room of 6" walls with `devices` (kind, x ft, y ft, mount height in, circuit).
fn room(devices: &[(&str, f64, f64, f64, &str)]) -> Session {
    let mut d = Drawing::new_imperial();
    let o = [((0., 0.), (20., 0.)), ((20., 0.), (20., 10.)), ((20., 10.), (0., 10.)), ((0., 10.), (0., 0.))];
    let i = [((0.5, 0.5), (19.5, 0.5)), ((19.5, 0.5), (19.5, 9.5)), ((19.5, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))];
    for (a, b) in o.into_iter().chain(i) {
        wall_line(&mut d, a, b);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let tags: Vec<Value> = devices
        .iter()
        .map(|(kind, x, y, h, circuit)| {
            json!({"id": format!("device:L1:{x},{y}"), "kind": kind, "level": "L1", "at_ft": [x, y], "fields": {
                "symbol": {"value": "1F0", "source": "plan"}, "sheet": {"value": "E-101", "source": "plan"},
                "circuit": {"value": circuit, "source": "plan"}, "mount_height_in": {"value": h.to_string(), "source": "note"}
            }})
        })
        .collect();
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "tags": tags
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

fn atoms<'a>(d: &'a Drawing, kind: &str) -> Vec<&'a Entity> {
    d.model.iter().filter(|e| text(&ps(e), "atom") == kind).map(|e| e.as_ref()).collect()
}

fn devices(d: &Drawing) -> Vec<&Entity> {
    d.model.iter().filter(|e| made_as(e).as_deref() == Some("device")).map(|e| e.as_ref()).collect()
}

/// A tag list as a set: labels are joined by a comma and a space (a label's own poles by a bare
/// comma, `LP1-1,3`).
fn set_of(t: &str) -> BTreeSet<String> {
    t.split(", ").map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect()
}

/// The device named `x ft` along the model (its plan centre).
fn device_at(d: &Drawing, x_ft: f64, y_ft: f64) -> Handle {
    devices(d).into_iter().min_by(|a, b| dist(a, x_ft, y_ft).total_cmp(&dist(b, x_ft, y_ft))).map(|e| e.handle).expect("a device")
}

fn dist(e: &Entity, x_ft: f64, y_ft: f64) -> f64 {
    let EntityKind::Mesh(m) = &e.kind else { return f64::INFINITY };
    let n = m.vertices.len().max(1) as f64;
    let (sx, sy) = m.vertices.iter().fold((0.0, 0.0), |a, v| (a.0 + v.x, a.1 + v.y));
    ((sx / n - x_ft * 12.0).powi(2) + (sy / n - y_ft * 12.0).powi(2)).sqrt()
}

fn box_of(d: &Drawing, dev: Handle) -> Handle {
    Handle::parse_hex(text(&ps(d.model.get(dev).expect("device")), "box").trim()).expect("the device names its box")
}

/// The CHECK: for every box a device names, the box's circuits (and panels) are the set of its
/// devices' circuits (panels), and every ring on it carries the box's. The mismatches, in words.
fn mismatches(d: &Drawing) -> Vec<String> {
    let mut out = Vec::new();
    for b in atoms(d, "box") {
        let bp = ps(b);
        let mine: Vec<Props> = devices(d).iter().map(|e| ps(e)).filter(|p| text(p, "box").trim() == b.handle.hex()).collect();
        if mine.is_empty() {
            continue;
        }
        let want: BTreeSet<String> = mine.iter().map(|p| text(p, "circuit").trim().to_string()).filter(|c| !c.is_empty()).collect();
        let panels: BTreeSet<String> = mine.iter().map(|p| text(p, "panel").trim().to_string()).filter(|c| !c.is_empty()).collect();
        if set_of(&text(&bp, "circuit")) != want {
            out.push(format!("box {}: circuit {:?}, its devices {want:?}", b.handle.hex(), text(&bp, "circuit")));
        }
        if set_of(&text(&bp, "panel")) != panels {
            out.push(format!("box {}: panel {:?}, its devices {panels:?}", b.handle.hex(), text(&bp, "panel")));
        }
        for r in atoms(d, "ring") {
            let rp = ps(r);
            let on = text(&rp, "connects").split([',', ' ']).any(|t| t.trim() == b.handle.hex());
            if on && (text(&rp, "circuit") != text(&bp, "circuit") || text(&rp, "panel") != text(&bp, "panel")) {
                out.push(format!(
                    "ring {} on box {}: circuit {:?} panel {:?}",
                    r.handle.hex(),
                    b.handle.hex(),
                    text(&rp, "circuit"),
                    text(&rp, "panel")
                ));
            }
        }
    }
    out
}

fn set(s: &mut Session, h: Handle, k: &str, v: &str) {
    s.execute("bim.props.set", &json!({"handles": [h.hex()], "key": k, "value": v})).expect("set");
}

fn circuits_of_box(d: &Drawing, b: Handle) -> BTreeSet<String> {
    set_of(&text(&ps(d.model.get(b).expect("box")), "circuit"))
}

fn names(xs: &[&str]) -> BTreeSet<String> {
    xs.iter().map(|x| x.to_string()).collect()
}

/// Two receptacles side by side on circuits 1 and 3 (one 2 gang box), a lone receptacle on 1,
/// and one on 7 on the far wall.
fn sample() -> Session {
    room(&[
        ("receptacle", 12.0, 0.8, 18.0, "LP1-1"),
        ("receptacle", 13.0, 0.8, 18.0, "LP1-3"),
        ("receptacle", 4.0, 0.8, 18.0, "LP1-1"),
        ("receptacle", 10.0, 9.2, 18.0, "LP1-7"),
    ])
}

#[test]
fn a_gang_of_devices_on_two_circuits_carries_both() {
    let s = sample();
    let d = s.doc().expect("doc");
    let (a, b) = (device_at(d, 12.0, 0.8), device_at(d, 13.0, 0.8));
    assert_eq!(box_of(d, a), box_of(d, b), "the two receptacles share one 2 gang box");
    assert_eq!(circuits_of_box(d, box_of(d, a)), names(&["LP1-1", "LP1-3"]));
    assert_eq!(mismatches(d), Vec::<String>::new());
}

#[test]
fn a_device_circuit_edit_retags_its_box_and_ring() {
    let mut s = sample();
    let (b, gang) = {
        let d = s.doc().expect("doc");
        let b = device_at(d, 13.0, 0.8);
        (b, box_of(d, b))
    };
    set(&mut s, b, "circuit", "LP1-5");
    let d = s.doc().expect("doc");
    assert_eq!(circuits_of_box(d, gang), names(&["LP1-1", "LP1-5"]));
    assert_eq!(mismatches(d), Vec::<String>::new());
    // Another panel: the box's panels are both.
    set(&mut s, b, "circuit", "LP2-5");
    set(&mut s, b, "panel", "LP2");
    let d = s.doc().expect("doc");
    assert_eq!(circuits_of_box(d, gang), names(&["LP1-1", "LP2-5"]));
    assert_eq!(set_of(&text(&ps(d.model.get(gang).expect("box")), "panel")), names(&["LP1", "LP2"]));
    assert_eq!(mismatches(d), Vec::<String>::new());
}

#[test]
fn a_device_moved_into_another_box_retags_both_boxes() {
    let mut s = sample();
    let (lone1, far7, box1, box7) = {
        let d = s.doc().expect("doc");
        let (l, f) = (device_at(d, 4.0, 0.8), device_at(d, 10.0, 9.2));
        (l, f, box_of(d, l), box_of(d, f))
    };
    assert_ne!(box1, box7);
    // The circuit 7 device set into the box made for the circuit 1 device.
    set(&mut s, far7, "box", &box1.hex());
    let d = s.doc().expect("doc");
    assert_eq!(box_of(d, lone1), box1);
    assert_eq!(circuits_of_box(d, box1), names(&["LP1-1", "LP1-7"]), "the box holds devices on 1 and 7");
    assert_eq!(mismatches(d), Vec::<String>::new());
}

#[test]
fn an_erased_or_copied_device_retags_its_box() {
    let mut s = sample();
    let (b, gang) = {
        let d = s.doc().expect("doc");
        let b = device_at(d, 13.0, 0.8);
        (b, box_of(d, b))
    };
    // A copy of a device is not in its source's box (the routing gives it its own).
    let a = device_at(s.doc().expect("doc"), 12.0, 0.8);
    let copy = s.execute("copy", &json!({"handles": [a.hex()], "delta": [0.0, 96.0]})).expect("copy")["handles"][0]
        .as_str()
        .and_then(Handle::parse_hex)
        .expect("the copy");
    set(&mut s, copy, "circuit", "LP1-9");
    let d = s.doc().expect("doc");
    assert_eq!(circuits_of_box(d, gang), names(&["LP1-1", "LP1-3"]), "the copy's circuit is not the source box's");
    assert_eq!(mismatches(d), Vec::<String>::new());
    // The circuit 3 device erased: the gang box holds circuit 1 only.
    s.execute("erase", &json!({"handles": [b.hex()]})).expect("erase");
    let d = s.doc().expect("doc");
    if d.model.get(gang).is_some() {
        assert_eq!(circuits_of_box(d, gang), names(&["LP1-1"]));
    }
    assert_eq!(mismatches(d), Vec::<String>::new());
}
