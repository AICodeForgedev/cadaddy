//! Q6725 fix-box-stays-when-device-moves: a device moved by hand (`element.move`, `3dmove`, a
//! turn onto another wall) takes its outlet box, plaster ring and drop with it; a gang whose
//! devices move apart splits, each group in a box of its own gangs.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle};
use serde_json::json;

use crate::mepatoms::room_with;

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn text(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn extent(e: &Entity) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    if let EntityKind::Mesh(m) = &e.kind {
        for v in &m.vertices {
            for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                lo[k] = lo[k].min(c);
                hi[k] = hi[k].max(c);
            }
        }
    }
    (lo, hi)
}

fn centre(e: &Entity) -> [f64; 3] {
    let (lo, hi) = extent(e);
    [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0]
}

/// How far point `p` stands outside box extent `b` (0 inside), drawing units (inches).
fn outside(p: [f64; 3], b: &([f64; 3], [f64; 3])) -> f64 {
    (0..3).map(|k| (b.0[k] - p[k]).max(p[k] - b.1[k]).max(0.0)).map(|v| v * v).sum::<f64>().sqrt()
}

fn atoms<'a>(d: &'a Drawing, kind: &str) -> Vec<&'a Entity> {
    d.model.iter().filter(|e| text(&ps(e), "atom") == kind).map(|e| e.as_ref()).collect()
}

fn devices(d: &Drawing) -> Vec<&Entity> {
    d.model.iter().filter(|e| made_as(e).as_deref() == Some("device")).map(|e| e.as_ref()).collect()
}

/// The devices a box holds: its `devices` (a gang), else its `box_of`.
fn held(b: &Entity) -> Vec<Handle> {
    let p = ps(b);
    let list = text(&p, "devices");
    let list = if list.trim().is_empty() { text(&p, "box_of") } else { list };
    list.split([',', ' ']).filter_map(|t| Handle::parse_hex(t.trim())).collect()
}

/// For each device: the boxes holding it and how far its centre stands from the nearest one's
/// body (inches).
fn device_boxes(d: &Drawing) -> Vec<(Handle, usize, f64)> {
    let boxes = atoms(d, "box");
    devices(d)
        .iter()
        .map(|dev| {
            let mine: Vec<&&Entity> = boxes.iter().filter(|b| held(b).contains(&dev.handle)).collect();
            let far = mine.iter().map(|b| outside(centre(dev), &extent(b))).fold(f64::INFINITY, f64::min);
            (dev.handle, mine.len(), far)
        })
        .collect()
}

/// Each ring: how far it stands from the box it is on (inches).
fn ring_gaps(d: &Drawing) -> Vec<f64> {
    atoms(d, "ring")
        .iter()
        .map(|r| {
            let on: Vec<Handle> = text(&ps(r), "connects").split([',', ' ']).filter_map(|t| Handle::parse_hex(t.trim())).collect();
            on.iter()
                .filter_map(|h| d.model.get(*h))
                .filter(|b| text(&ps(b), "atom") == "box")
                .map(|b| outside(centre(r), &extent(b)))
                .fold(f64::INFINITY, f64::min)
        })
        .collect()
}

fn two_switches() -> (Session, Vec<Handle>, f64) {
    let s = room_with(&[("switch", 5.0, 0.8, 48.0), ("switch", 5.5, 0.8, 48.0)]);
    let d = s.doc().expect("doc");
    let boxes = atoms(d, "box");
    assert_eq!(boxes.len(), 1, "the two switches share one box");
    assert_eq!(text(&ps(boxes[0]), "gang"), "2", "a 2 gang box");
    let at = device_boxes(d);
    assert!(at.iter().all(|x| x.1 == 1), "{at:?}");
    let base = at.iter().map(|x| x.2).fold(0.0, f64::max);
    let mut devs: Vec<(f64, Handle)> = devices(d).iter().map(|e| (centre(e)[0], e.handle)).collect();
    devs.sort_by(|a, b| a.0.total_cmp(&b.0));
    (s, devs.into_iter().map(|x| x.1).collect(), base)
}

fn assert_followed(s: &Session, base: f64, why: &str) {
    let d = s.doc().expect("doc");
    for (h, n, far) in device_boxes(d) {
        assert_eq!(n, 1, "{why}: device {} has {n} boxes", h.hex());
        assert!(far <= base + 1.0, "{why}: device {} stands {far:.2} in from its box (built {base:.2})", h.hex());
    }
    for g in ring_gaps(d) {
        assert!(g <= 1.0, "{why}: a ring {g:.2} in off its box");
    }
}

#[test]
fn a_device_moved_along_its_wall_out_of_its_gang_gets_a_box_of_its_own() {
    let (mut s, devs, base) = two_switches();
    let moved = devs[1];
    s.execute("element.move", &json!({"handle": moved.hex(), "delta_ft": [4.0, 0.0]})).expect("move");
    assert_followed(&s, base, "element.move 4 ft");
    let d = s.doc().expect("doc");
    let boxes = atoms(d, "box");
    assert_eq!(boxes.len(), 2, "the gang split: one box per group");
    assert!(boxes.iter().all(|b| text(&ps(b), "gang").is_empty()), "each a 1 gang box now");
    assert_eq!(atoms(d, "ring").len(), 2, "a ring on each box");
    // The device's box prop names the box it is in.
    for h in &devs {
        let b = Handle::parse_hex(&text(&ps(d.model.get(*h).expect("device")), "box")).expect("box prop");
        assert!(held(d.model.get(b).expect("box")).contains(h));
    }
}

#[test]
fn both_devices_of_a_gang_moved_together_take_the_one_box_along() {
    let (mut s, devs, base) = two_switches();
    s.execute("3dmove", &json!({"handles": devs.iter().map(|h| h.hex()).collect::<Vec<_>>(), "delta": [36.0, 0.0, 0.0]})).expect("3dmove");
    assert_followed(&s, base, "3dmove of the gang");
    let d = s.doc().expect("doc");
    assert_eq!(atoms(d, "box").len(), 1, "still one 2 gang box");
    assert_eq!(text(&ps(atoms(d, "box")[0]), "gang"), "2");
}

#[test]
fn a_lone_device_moved_by_3dmove_takes_its_box_ring_and_drop() {
    let mut s = room_with(&[("receptacle", 10.0, 9.2, 18.0)]);
    let base = device_boxes(s.doc().expect("doc")).iter().map(|x| x.2).fold(0.0, f64::max);
    let dev = devices(s.doc().expect("doc"))[0].handle;
    s.execute("3dmove", &json!({"handles": [dev.hex()], "delta": [-48.0, 0.0, 6.0]})).expect("3dmove");
    assert_followed(&s, base, "3dmove 4 ft and up 6 in");
}

#[test]
fn a_device_moved_and_turned_onto_another_wall_turns_its_box_to_that_face() {
    let mut s = room_with(&[("receptacle", 10.0, 9.2, 18.0)]);
    let base = device_boxes(s.doc().expect("doc")).iter().map(|x| x.2).fold(0.0, f64::max);
    let dev = devices(s.doc().expect("doc"))[0].handle;
    // From the north wall's face (y 9.5 ft) to the east wall's (x 19.5 ft), turned a quarter.
    let c = centre(s.doc().expect("doc").model.get(dev).expect("dev"));
    s.execute("3drotate", &json!({"handles": [dev.hex()], "base": [c[0], c[1], c[2]], "axis": "z", "angle": -90.0})).expect("rotate");
    let c2 = centre(s.doc().expect("doc").model.get(dev).expect("dev"));
    s.execute("3dmove", &json!({"handles": [dev.hex()], "delta": [19.5 * 12.0 - c2[0] - (9.5 * 12.0 - c[1]), 5.0 * 12.0 - c2[1], 0.0]}))
        .expect("3dmove");
    assert_followed(&s, base, "turned onto the east wall");
}

/// A 20' x 10' room of 6" walls, panel LP1 in it, the devices given (kind, x ft, y ft, height in)
/// on its circuit LP1-1, routed by the build.
pub(crate) fn routed_room(devs: &[(&str, f64, f64, f64)]) -> Session {
    let mut d = Drawing::new_imperial();
    let o = [((0., 0.), (20., 0.)), ((20., 0.), (20., 10.)), ((20., 10.), (0., 10.)), ((0., 10.), (0., 0.))];
    let i = [((0.5, 0.5), (19.5, 0.5)), ((19.5, 0.5), (19.5, 9.5)), ((19.5, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))];
    for (a, b) in o.into_iter().chain(i) {
        crate::conduitroute::wall_line(&mut d, a, b);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let mut tags: Vec<serde_json::Value> = devs
        .iter()
        .enumerate()
        .map(|(n, (kind, x, y, h))| {
            json!({"id": format!("device:L1:{n}"), "kind": kind, "level": "L1", "at_ft": [x, y], "fields": {
                "symbol": {"value": format!("{:X}", 0x1F0 + n), "source": "plan"}, "sheet": {"value": "E-101", "source": "plan"},
                "circuit": {"value": "LP1-1", "source": "plan"}, "mount_height_in": {"value": h.to_string(), "source": "note"}
            }})
        })
        .collect();
    tags.push(json!({"id": "circuit:L1:E-101:LP1-1", "kind": "circuit", "level": "L1", "at_ft": [0.0, 0.0], "fields": {
        "circuit": {"value": "LP1-1", "source": "plan"}, "panel": {"value": "LP1", "source": "plan"},
        "sheet": {"value": "E-101", "source": "plan"}, "conductors": {"value": "2#12 + 1#12G", "source": "default"},
        "conduit": {"value": "3/4\" EMT", "source": "default"}, "route": {"value": "estimated route", "source": "rule"}
    }}));
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "tags": tags,
        "mep": {"systems": [], "runs": [], "equipment": [
            {"tag": "LP1", "kind": "panel", "level": "L1", "min": [12, 101], "max": [32, 113], "height_ft": 4, "bottom_ft": 2.5,
             "enclosure": {"top_entry_in": [10.0, 4.0], "bottom_entry_in": [10.0, 4.0], "gutter_in": [0.0, 0.0]}}
        ]}
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// Each conduit piece's two ends (`start`, `end`).
fn stick_ends(d: &Drawing) -> Vec<(Handle, [f64; 3], [f64; 3])> {
    let p3 = |t: String| -> Option<[f64; 3]> {
        let v: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        match v[..] {
            [x, y, z] => Some([x, y, z]),
            _ => None,
        }
    };
    atoms(d, "conduit").iter().filter_map(|e| Some((e.handle, p3(text(&ps(e), "start"))?, p3(text(&ps(e), "end"))?))).collect()
}

/// How many conduit ends land in each box (within 2 in of its body).
fn ends_in_boxes(d: &Drawing) -> Vec<(Handle, usize)> {
    let ends = stick_ends(d);
    atoms(d, "box")
        .iter()
        .map(|b| {
            let x = extent(b);
            (b.handle, ends.iter().flat_map(|(_, a, e)| [*a, *e]).filter(|p| outside(*p, &x) <= 2.0).count())
        })
        .collect()
}

/// Conduit ends that meet nothing: no other piece's end and no box within 2 in (the panel's
/// ends excepted: `skip_below_x`).
fn open_ends(d: &Drawing) -> usize {
    let ends = stick_ends(d);
    let boxes: Vec<([f64; 3], [f64; 3])> = atoms(d, "box").iter().map(|b| extent(b)).collect();
    let all: Vec<(usize, [f64; 3])> = ends.iter().enumerate().flat_map(|(i, (_, a, e))| [(i, *a), (i, *e)]).collect();
    let near = |p: [f64; 3], q: [f64; 3]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt() <= 2.0;
    all.iter()
        .filter(|(i, p)| {
            let other_end = all.iter().any(|(j, q)| j != i && near(*p, *q));
            let in_box = boxes.iter().any(|b| outside(*p, b) <= 2.0);
            // The homerun's end at the panel (made-up panel at x 1'-2.67').
            let at_panel = p[0] <= 33.0 && p[1] >= 100.0;
            !other_end && !in_box && !at_panel
        })
        .count()
}

#[test]
fn a_routed_device_moved_takes_its_drop_and_the_raceway_end_is_laid_again() {
    let mut s = routed_room(&[("receptacle", 10.0, 0.8, 18.0)]);
    let (base, dev, was, len0) = {
        let d = s.doc().expect("doc");
        let base = device_boxes(d).iter().map(|x| x.2).fold(0.0, f64::max);
        let b = atoms(d, "box")[0];
        let len: f64 = atoms(d, "conduit").iter().filter_map(|e| text(&ps(e), "length_ft").parse::<f64>().ok()).sum();
        assert!(ends_in_boxes(d).iter().all(|x| x.1 >= 1), "routed: a raceway lands in the box");
        assert_eq!(open_ends(d), 0, "routed: every conduit end meets something: {:?}", stick_ends(d));
        (base, devices(d)[0].handle, extent(b), len)
    };
    s.execute("element.move", &json!({"handle": dev.hex(), "delta_ft": [4.0, 0.0]})).expect("move");
    assert_followed(&s, base, "routed receptacle moved 4 ft");
    let d = s.doc().expect("doc");
    assert!(ends_in_boxes(d).iter().all(|x| x.1 >= 1), "the raceway still lands in the moved box: {:?}", stick_ends(d));
    assert_eq!(open_ends(d), 0, "every conduit end still meets something: {:?}", stick_ends(d));
    // No conduit ends where the box was.
    let left: Vec<_> = stick_ends(d).into_iter().filter(|(_, a, e)| outside(*a, &was) <= 2.0 || outside(*e, &was) <= 2.0).collect();
    assert!(left.is_empty(), "a conduit still ends at the box's old spot: {left:?}");
    // The run is 4 ft longer, and says why.
    let len: f64 = atoms(d, "conduit").iter().filter_map(|e| text(&ps(e), "length_ft").parse::<f64>().ok()).sum();
    assert!((len - len0 - 4.0).abs() < 0.1, "{len0} ft → {len} ft");
    assert!(atoms(d, "conduit").iter().any(|e| text(&ps(e), "relaid").contains("moved by hand")));
    assert!(atoms(d, "wire").iter().filter(|e| text(&ps(e), "relaid").contains("moved by hand")).count() >= 2, "its conductors laid again with it");
    // The box keeps where the router made it beside where it is now.
    let b = atoms(d, "box")[0];
    assert!(ps(b).get("design:location").is_some(), "the box's design location kept");
}

/// Route two switches ganged in one box, move one (`which`: 0 the west one, 1 the east) 5 ft
/// east, and check the split.
fn split_one(which: usize) {
    let mut s = routed_room(&[("switch", 10.0, 0.8, 48.0), ("switch", 10.5, 0.8, 48.0)]);
    let (base, devs) = {
        let d = s.doc().expect("doc");
        assert_eq!(atoms(d, "box").len(), 1, "one box for the two");
        assert_eq!(open_ends(d), 0, "routed: every conduit end meets something");
        let mut devs: Vec<(f64, Handle)> = devices(d).iter().map(|e| (centre(e)[0], e.handle)).collect();
        devs.sort_by(|a, b| a.0.total_cmp(&b.0));
        (device_boxes(d).iter().map(|x| x.2).fold(0.0, f64::max), devs.into_iter().map(|x| x.1).collect::<Vec<_>>())
    };
    s.execute("element.move", &json!({"handle": devs[which].hex(), "delta_ft": [5.0, 0.0]})).expect("move");
    assert_followed(&s, base, "routed gang split");
    let d = s.doc().expect("doc");
    let boxes = atoms(d, "box");
    assert_eq!(boxes.len(), 2, "split in two");
    assert!(ends_in_boxes(d).iter().all(|x| x.1 >= 1), "a raceway into each box: {:?}", ends_in_boxes(d));
    assert_eq!(open_ends(d), 0, "every conduit end meets something: {:?}", stick_ends(d));
    // The box split off is the moved device's, inferred, with its basis; the one that stayed
    // keeps the box and its raceway where they were.
    let split = boxes.iter().find(|b| ps(b).get("split_from").is_some()).expect("the split box");
    assert_eq!(held(split), vec![devs[which]], "the moved device takes the new box");
    assert!(split.common.xdata.iter().any(|t| t.value == "status:inferred"), "the split box is inferred");
    assert!(split.common.xdata.iter().any(|t| t.value.starts_with("basis:") && t.value.contains("moved apart by hand")), "with its basis");
    // The box that stayed is sized for its one device and centred on it: its raceway's ends
    // follow by inches only.
    for e in atoms(d, "conduit") {
        let r = text(&ps(e), "relaid");
        let added = r.split('(').nth(1).and_then(|t| t.split(' ').next()).and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
        assert!(r.is_empty() || added <= 6.0, "the stayed box's raceway laid again by {added} in: {r}");
    }
    // Each box a 1 gang one now, and its ring.
    assert!(boxes.iter().all(|b| ps(b).get("gang").is_none()), "{:?}", boxes.iter().map(|b| text(&ps(b), "item")).collect::<Vec<_>>());
    // Wires go to the new box with the raceway.
    let wires_in = atoms(d, "wire").iter().filter(|w| text(&ps(w), "connects").contains(&split.handle.hex())).count();
    assert!(wires_in >= 2, "its conductors with it: {wires_in}");
}

#[test]
fn a_routed_gang_split_by_a_move_joins_the_new_box_by_a_raceway() {
    split_one(1);
}

#[test]
fn the_gangs_main_device_moved_away_leaves_the_box_to_the_one_that_stayed() {
    split_one(0);
}

#[test]
fn the_split_stays_split_when_the_circuits_are_routed_again() {
    let mut s = routed_room(&[("switch", 10.0, 0.8, 48.0), ("switch", 10.5, 0.8, 48.0)]);
    let devs: Vec<Handle> = {
        let d = s.doc().expect("doc");
        let mut v: Vec<(f64, Handle)> = devices(d).iter().map(|e| (centre(e)[0], e.handle)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().map(|x| x.1).collect()
    };
    let base = device_boxes(s.doc().expect("doc")).iter().map(|x| x.2).fold(0.0, f64::max);
    s.execute("element.move", &json!({"handle": devs[1].hex(), "delta_ft": [5.0, 0.0]})).expect("move");
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    assert_followed(&s, base, "after conduit.reroute");
    assert_eq!(atoms(s.doc().expect("doc"), "box").len(), 2);
}

#[test]
fn a_chained_receptacle_moved_keeps_the_runs_to_its_neighbours_joined() {
    // Three receptacles on one circuit along a wall, the router chains box to box; the middle
    // one moved 18" (out from between its neighbours' runs): both runs into its box follow it,
    // the neighbours' boxes and their ends stay, and every end still meets something.
    let mut s = routed_room(&[("receptacle", 6.0, 0.8, 18.0), ("receptacle", 9.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0)]);
    let (base, mid, others) = {
        let d = s.doc().expect("doc");
        assert_eq!(open_ends(d), 0, "routed: every conduit end meets something: {:?}", stick_ends(d));
        let mut v: Vec<(f64, Handle)> = devices(d).iter().map(|e| (centre(e)[0], e.handle)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let others: Vec<([f64; 3], [f64; 3])> = atoms(d, "box").iter().filter(|b| !held(b).contains(&v[1].1)).map(|b| extent(b)).collect();
        (device_boxes(d).iter().map(|x| x.2).fold(0.0, f64::max), v[1].1, others)
    };
    s.execute("element.move", &json!({"handle": mid.hex(), "delta_ft": [1.5, 0.0]})).expect("move");
    assert_followed(&s, base, "chained receptacle moved");
    let d = s.doc().expect("doc");
    assert_eq!(open_ends(d), 0, "every conduit end still meets something: {:?}", stick_ends(d));
    let still: Vec<([f64; 3], [f64; 3])> = atoms(d, "box").iter().filter(|b| !held(b).contains(&mid)).map(|b| extent(b)).collect();
    assert_eq!(still, others, "the neighbours' boxes stay");
}

#[test]
fn equipment_fed_in_its_own_compartment_takes_its_raceway_end_along() {
    // No box: the run lands in the unit's own wiring compartment. Moved 3 ft along its wall, the
    // run's end is laid again into it.
    let mut s = routed_room(&[("equipment_connection", 10.0, 0.8, 24.0)]);
    let dev = {
        let d = s.doc().expect("doc");
        assert!(atoms(d, "box").is_empty(), "no box at the equipment");
        let dv = devices(d)[0];
        let body = extent(dv);
        assert!(stick_ends(d).iter().flat_map(|(_, a, e)| [*a, *e]).any(|p| outside(p, &body) <= 2.0), "routed into the unit");
        dv.handle
    };
    let was = centre(s.doc().expect("doc").model.get(dev).expect("dev"));
    s.execute("element.move", &json!({"handle": dev.hex(), "delta_ft": [3.0, 0.0]})).expect("move");
    let d = s.doc().expect("doc");
    let now = centre(d.model.get(dev).expect("dev"));
    assert!((now[0] - was[0] - 36.0).abs() < 0.01, "moved: {was:?} → {now:?}");
    assert!(atoms(d, "conduit").iter().any(|e| text(&ps(e), "relaid").contains("moved by hand")), "its raceway end laid again");
    // The run still ends at the unit: a conduit end within its body (2 in).
    let body = extent(d.model.get(dev).expect("dev"));
    assert!(stick_ends(d).iter().flat_map(|(_, a, e)| [*a, *e]).any(|p| outside(p, &body) <= 2.0), "{:?} {body:?}", stick_ends(d));
}
