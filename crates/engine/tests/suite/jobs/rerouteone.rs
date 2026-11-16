//! Q6687: one run at a time on a routed model. `conduit.reroute_run` lays ONE routed run again
//! (by id, circuit, a point near it, or a device on it) through waypoints or along a path,
//! keeping its circuit, size and conductors and every other run; the edit is laid again after
//! every routing, or listed as orphaned once its device moved. `conduit.add_run` adds one feeder
//! link between two panels of a routed model. `conduit.runs` says how far each run leaves the
//! building's outline.

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Drawing, EntityKind};
use serde_json::{Value, json};

fn receptacle(n: usize, x: f64, y: f64, circuit: &str) -> Value {
    json!({"id": format!("device:L1:{n}"), "kind": "receptacle", "level": "L1", "at_ft": [x, y], "fields": {
        "type": {"value": "A", "source": "plan"},
        "symbol": {"value": format!("{:X}", 0x3A0 + n), "source": "plan"},
        "sheet": {"value": "E-101", "source": "plan"},
        "circuit": {"value": circuit, "source": "plan"},
        "mount_height_in": {"value": "18", "source": "note"}
    }})
}

fn circuit(label: &str) -> Value {
    json!({"id": format!("circuit:L1:E-101:{label}"), "kind": "circuit", "level": "L1", "at_ft": [0.0, 0.0], "fields": {
        "circuit": {"value": label, "source": "plan"},
        "panel": {"value": "LP1", "source": "plan"},
        "sheet": {"value": "E-101", "source": "plan"},
        "conductors": {"value": "2#12 + 1#12G", "source": "default"},
        "conduit": {"value": "3/4\" EMT", "source": "default"},
        "route": {"value": "estimated route", "source": "rule"}
    }})
}

/// A made-up one-storey L-shaped building (inches): a wing 40' x 20' and a wing 20' x 30' north
/// of its west half, the notch between them outside. Panel LP1 in the long wing's south-west
/// corner, panel LP2 at its east end fed from LP1 by feeder F1 (no route yet). LP1-1 feeds a
/// receptacle in each wing, LP1-3 one beside the panel.
fn job() -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let tags = vec![
        receptacle(1, 30.0, 10.0, "LP1-1"),
        receptacle(2, 10.0, 40.0, "LP1-1"),
        receptacle(3, 5.0, 15.0, "LP1-3"),
        circuit("LP1-1"),
        circuit("LP1-3"),
    ];
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]}],
        "shells": {"L1": [[0, 0, 480, 6], [474, 0, 480, 240], [240, 234, 480, 240], [234, 234, 240, 600], [0, 594, 240, 600], [0, 0, 6, 600]]},
        // The wings' floors (as corridors): the devices are inside the building.
        "circulation": [{"kind": "corridor", "level": "L1", "name": "Hall", "at": [120, 120], "rects": [[[6, 6], [474, 234]], [[6, 234], [234, 594]]]}],
        "tags": tags,
        "mep": {
            "equipment": [
                {"tag": "LP1", "kind": "panel", "level": "L1", "min": [12, 12], "max": [32, 18], "height_ft": 4, "bottom_ft": 2.5},
                {"tag": "LP2", "kind": "panel", "level": "L1", "min": [420, 200], "max": [440, 206], "height_ft": 4, "bottom_ft": 2.5}
            ],
            "feeders": [{"tag": "F1", "from": "LP1", "to": "LP2", "size": "1", "ground_size": "6", "conduits": 1, "conduit_in": 1.5, "source": "E-601"}],
            "panel_schedules": [{"panel": "LP1", "source": "E-101", "header": {"volts/phase": "208Y/120V, 3PH, 4W"}, "circuits": [
                {"number": "1", "description": "RECEPTACLES", "breaker": "20", "poles": 1, "load_va": 360.0, "source": "E-101"},
                {"number": "3", "description": "RECEPTACLES", "breaker": "20", "poles": 1, "load_va": 180.0, "source": "E-101"}
            ]}]
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

fn runs(s: &mut Session, p: Value) -> Vec<Value> {
    let r = s.execute("conduit.runs", &p).expect("runs");
    r["runs"].as_array().cloned().unwrap_or_default()
}

fn pt(v: &Value) -> [f64; 2] {
    [v[0].as_f64().unwrap_or(f64::NAN), v[1].as_f64().unwrap_or(f64::NAN)]
}

fn near(a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) <= tol
}

/// The run (of `all`) with an end within 3 ft of `at` (inches).
fn run_ending_near(all: &[Value], at: [f64; 2]) -> Option<Value> {
    all.iter()
        .filter(|r| {
            let ps = r["points"].as_array().cloned().unwrap_or_default();
            [ps.first(), ps.last()].iter().flatten().any(|p| near(pt(p), at, 36.0))
        })
        .min_by(|a, b| a["length_ft"].as_f64().unwrap_or(0.0).total_cmp(&b["length_ft"].as_f64().unwrap_or(0.0)))
        .cloned()
}

/// Every run's id and points, but the one named.
fn others(all: &[Value], but: &str) -> Vec<(String, Value)> {
    let mut v: Vec<(String, Value)> =
        all.iter().filter(|r| r["run"] != json!(but)).map(|r| (r["run"].as_str().unwrap_or_default().to_string(), r["points"].clone())).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// The pieces of circuit `c` by kind (atom), sorted.
fn pieces(s: &mut Session, c: &str) -> Vec<String> {
    let d = s.doc().expect("doc");
    let mut out: Vec<String> = d
        .model
        .iter()
        .map(|e| cadaddy_engine::doc::props::read(&e.common.xdata))
        .filter(|p| p.get("circuit").map(|x| x.text()).as_deref() == Some(c))
        .filter_map(|p| p.get("atom").map(|x| x.text()))
        .collect();
    out.sort();
    out
}

/// The takeoff's lines of every circuit but `but` (kind, item, size, quantity), sorted.
fn takeoff_but(s: &mut Session, but: &str) -> Vec<String> {
    let t = s.execute("conduit.takeoff", &json!({"group_by": ["circuit"], "price": false})).expect("takeoff");
    let mut v: Vec<String> = t["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| {
            l["circuit"]
                .as_str()
                .is_some_and(|c| !c.is_empty() && !c.split(',').any(|x| x.trim() == but.trim_start_matches("LP1-") || x.trim() == but))
        })
        .map(|l| format!("{} | {} | {} | {} | {:.2}", l["circuit"], l["kind"], l["item"], l["size"], l["qty"].as_f64().unwrap_or(0.0)))
        .collect();
    v.sort();
    v
}

/// The device of circuit `c` farthest north: its handle and plan centre (inches).
fn north_device(s: &mut Session, c: &str) -> (String, [f64; 2]) {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| {
            let p = cadaddy_engine::doc::props::read(&e.common.xdata);
            p.get("kind").map(|x| x.text()).as_deref() == Some("receptacle") && p.get("circuit").map(|x| x.text()).as_deref() == Some(c)
        })
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let n = m.vertices.len().max(1) as f64;
            let (x, y) = m.vertices.iter().fold((0.0, 0.0), |a, v| (a.0 + v.x, a.1 + v.y));
            Some((e.handle.hex(), [x / n, y / n]))
        })
        .max_by(|a, b| a.1[1].total_cmp(&b.1[1]))
        .expect("a device of the circuit")
}

fn square(points: &Value) -> bool {
    let ps: Vec<[f64; 2]> = points.as_array().into_iter().flatten().map(pt).collect();
    ps.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 1e-6 || (w[0][1] - w[1][1]).abs() < 1e-6)
}

#[test]
fn one_run_is_laid_again_through_a_waypoint_keeping_its_circuit_and_every_other_run() {
    let mut s = job();
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    let all0 = runs(&mut s, json!({"points": true, "max": 5000}));
    assert!(!all0.is_empty(), "routed runs in the spec");
    let lp13 = pieces(&mut s, "LP1-3");
    assert!(!lp13.is_empty(), "LP1-3 has its pieces");
    let takeoff0 = takeoff_but(&mut s, "LP1-1");
    assert!(!takeoff0.is_empty(), "the other circuit's takeoff lines");
    // The conductors the routing brought into each box are kept for a later cut.
    assert!(s.doc().expect("doc").embedded.contains_key("route/box-pending.json"));
    // The leg to the receptacle in the north wing.
    let target = run_ending_near(&runs(&mut s, json!({"circuit": "LP1-1", "points": true})), [120.0, 480.0]).expect("a run to the north receptacle");
    let id = target["run"].as_str().expect("id").to_string();
    let size = target["size_in"].clone();

    // Laid across the notch (a path as given): it leaves the outline, and conduit.runs says by
    // how much.
    let r = s
        .execute("conduit.reroute_run", &json!({"circuit": "LP1-1", "at": [120, 470], "path": [[360, 360]], "reason": "test: across the notch"}))
        .expect("path");
    assert_eq!(r["run"]["run"], json!(id), "{r:#}");
    assert!(r["run"]["outside_ft"].as_f64().unwrap_or(0.0) >= 9.0, "{r:#}");
    let out = s.execute("conduit.runs", &json!({"outside": true})).expect("outside");
    assert_eq!(out["outside"]["runs"], json!(1), "{out:#}");
    assert_eq!(out["runs"][0]["run"], json!(id), "{out:#}");

    // Through a waypoint in the north wing: square, inside, its circuit and size kept.
    let r = s.execute("conduit.reroute_run", &json!({"run": id, "through": [[60, 300]], "by": "agent"})).expect("through");
    assert_eq!(r["run"]["run"], json!(id), "{r:#}");
    assert_eq!(r["run"]["circuit"], json!("circuit:L1:E-101:LP1-1"), "{r:#}");
    assert_eq!(r["run"]["size_in"], size, "{r:#}");
    assert_eq!(r["run"]["outside_ft"].as_f64(), Some(0.0), "{r:#}");
    assert!(r["before"]["outside_ft"].as_f64().unwrap_or(0.0) >= 9.0, "{r:#}");
    assert!(square(&r["run"]["points"]), "{r:#}");
    let pts = r["run"]["points"].as_array().cloned().unwrap_or_default();
    assert!(
        pts.iter().any(|p| near(pt(p), [60.0, 300.0], 0.5))
            || pts.windows(2).any(|w| {
                let (a, b) = (pt(&w[0]), pt(&w[1]));
                (a[0] - 60.0).abs() < 0.5 && (b[0] - 60.0).abs() < 0.5 && 300.0 >= a[1].min(b[1]) && 300.0 <= a[1].max(b[1])
                    || (a[1] - 300.0).abs() < 0.5 && (b[1] - 300.0).abs() < 0.5 && 60.0 >= a[0].min(b[0]) && 60.0 <= a[0].max(b[0])
            }),
        "through the waypoint: {pts:?}"
    );
    // Its ends (the panel, the box) stay where they were.
    let (t0, t1) = (target["points"].as_array().cloned().unwrap_or_default(), pts.clone());
    assert!(near(pt(&t0[0]), pt(&t1[0]), 0.01) && near(pt(t0.last().expect("end")), pt(t1.last().expect("end")), 0.01));
    // Every other run as it was; the other circuit's pieces as they were.
    let all1 = runs(&mut s, json!({"points": true, "max": 5000}));
    assert_eq!(others(&all1, &id), others(&all0, &id));
    assert_eq!(r["other_runs_kept"].as_u64(), Some(all0.len() as u64 - 1), "{r:#}");
    assert_eq!(pieces(&mut s, "LP1-3"), lp13);
    // Its sizes and quantities too (boxes, wire, raceway, supports).
    assert_eq!(takeoff_but(&mut s, "LP1-1"), takeoff0);
    assert!(pieces(&mut s, "LP1-1").iter().any(|p| p == "wire"), "the circuit's wire is cut again");
    // The routed path is kept beside the one laid.
    let spec = s.execute("bspec.get", &json!({})).expect("spec");
    let spec = spec.get("spec").cloned().unwrap_or(spec);
    let run = spec["mep"]["runs"].as_array().into_iter().flatten().find(|r| r["id"] == json!(id)).cloned().expect("run in spec");
    let corr = run["corrections"].as_array().cloned().unwrap_or_default();
    assert!(corr.iter().any(|c| c["key"] == json!("route") && c["rule"] == json!("run edit RR-2 (agent)")), "{run:#}");

    // A whole routing again: the edits are laid again over it.
    s.execute("conduit.reroute", &json!({})).expect("reroute again");
    let rep = s.execute("conduit.route", &json!({})).expect("report");
    assert_eq!(rep["run_edits"]["orphaned"], json!(0), "{:#}", rep["run_edits"]);
    assert_eq!(rep["run_edits"]["applied"], json!(2), "{:#}", rep["run_edits"]);
    let again = run_ending_near(&runs(&mut s, json!({"circuit": "LP1-1", "points": true})), [120.0, 480.0]).expect("the run");
    assert_eq!(again["points"], json!(pts), "{again:#}");
    assert_eq!(others(&runs(&mut s, json!({"points": true, "max": 5000})), &id), others(&all0, &id));

    // The receptacle moves: the edits no longer land (orphaned, listed, never misapplied); that
    // run alone is laid again by the device's handle through a waypoint.
    let (h, at) = north_device(&mut s, "LP1-1");
    s.execute("move", &json!({"handles": [h], "delta": [-24, 0]})).expect("move");
    s.execute("conduit.reroute", &json!({})).expect("reroute after the move");
    let rep = s.execute("conduit.route", &json!({})).expect("report");
    assert_eq!(rep["run_edits"]["orphaned"], json!(2), "{:#}", rep["run_edits"]);
    let ed = s.execute("conduit.run_edits", &json!({})).expect("edits");
    assert!(ed["edits"].as_array().into_iter().flatten().all(|e| e["status"] == json!("orphaned")), "{ed:#}");
    let before = runs(&mut s, json!({"points": true, "max": 5000}));
    let r = s.execute("conduit.reroute_run", &json!({"handle": h, "through": [[60, 300]]})).expect("by the device");
    assert_eq!(r["run"]["circuit"], json!("circuit:L1:E-101:LP1-1"), "{r:#}");
    assert_eq!(r["run"]["outside_ft"].as_f64(), Some(0.0), "{r:#}");
    let moved_end = pt(r["run"]["points"].as_array().and_then(|p| p.last()).expect("end"));
    assert!(near(moved_end, [at[0] - 24.0, at[1]], 24.0), "ends at the moved box: {moved_end:?} vs {at:?}");
    let rid = r["run"]["run"].as_str().unwrap_or_default().to_string();
    assert_eq!(others(&runs(&mut s, json!({"points": true, "max": 5000})), &rid), others(&before, &rid));
}

#[test]
fn one_feeder_link_is_added_between_two_panels_of_a_routed_model() {
    let mut s = job();
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    let all0 = runs(&mut s, json!({"points": true, "max": 5000}));
    assert!(runs(&mut s, json!({"system": "E-FEEDER"})).is_empty(), "F1 has no route yet");
    let r = s
        .execute("conduit.add_run", &json!({"from": "LP1", "to": "LP2", "through": [[300, 150]], "reason": "test: the missing feeder link"}))
        .expect("add");
    assert_eq!(r["system"], json!("feeder"), "{r:#}");
    assert_eq!(r["conduits"], json!(1), "{r:#}");
    assert_eq!(r["other_runs_kept"].as_u64(), Some(all0.len() as u64), "{r:#}");
    assert_eq!(r["run"]["size_in"].as_f64(), Some(1.5), "the feeder's conduit: {r:#}");
    assert_eq!(r["run"]["outside_ft"].as_f64(), Some(0.0), "{r:#}");
    let f = runs(&mut s, json!({"system": "E-FEEDER", "points": true}));
    assert_eq!(f.len(), 1, "{f:#?}");
    let ps = f[0]["points"].as_array().cloned().unwrap_or_default();
    let (a, b) = (pt(ps.first().expect("start")), pt(ps.last().expect("end")));
    assert!(a[0] >= 12.0 && a[0] <= 32.0 && a[1] >= 12.0 && a[1] <= 18.0, "out of LP1: {a:?}");
    assert!(b[0] >= 420.0 && b[0] <= 440.0 && b[1] >= 200.0 && b[1] <= 206.0, "into LP2: {b:?}");
    // Every branch run as it was.
    let after = runs(&mut s, json!({"points": true, "max": 5000}));
    let branch = |v: &[Value]| others(&v.iter().filter(|r| r["system"] != json!("E-FEEDER")).cloned().collect::<Vec<_>>(), "");
    assert_eq!(branch(&after), branch(&all0));
    // It lives in the spec: a routing again keeps it as given.
    s.execute("conduit.reroute", &json!({})).expect("reroute again");
    assert_eq!(runs(&mut s, json!({"system": "E-FEEDER"})).len(), 1);
    // A second link of the same feeder is refused; taken back, it goes.
    assert!(s.execute("conduit.add_run", &json!({"from": "LP1", "to": "LP2"})).is_err());
    let e = s.execute("conduit.run_edits", &json!({"revert": "RR-1"})).expect("revert");
    assert_eq!(e["reverted"]["op"], json!("add"), "{e:#}");
    assert!(runs(&mut s, json!({"system": "E-FEEDER"})).is_empty());
}

#[test]
fn hostile_or_unclear_requests_are_errors_not_panics() {
    let mut s = job();
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    for p in [
        json!({}),
        json!({"run": "no such run"}),
        json!({"circuit": "LP9-99"}),
        json!({"circuit": "LP1-1", "outside": true}),
        json!({"circuit": "LP1-1", "at": [0, 0], "through": [[1e300, 0]]}),
        json!({"circuit": "LP1-1", "at": [0, 0], "through": "x"}),
        json!({"circuit": "LP1-1", "at": [0, 0], "through": [[0, 0]], "path": [[0, 0]]}),
        json!({"circuit": "LP1-1", "at": [0, 0], "bottom_ft": "high"}),
        json!({"handle": "ZZZ"}),
    ] {
        assert!(s.execute("conduit.reroute_run", &p).is_err(), "{p}");
    }
    for p in [json!({}), json!({"from": "LP1"}), json!({"from": "LP1", "to": "NOPE"}), json!({"from": "LP1", "to": "LP2", "system": "steam"})] {
        assert!(s.execute("conduit.add_run", &p).is_err(), "{p}");
    }
    assert!(s.execute("conduit.run_edits", &json!({"revert": "RR-9"})).is_err());
}
