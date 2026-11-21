//! Q6850: the finish and accessory items a typical unit's sheets tag are built in every room of
//! its type, where the trade installs them: a window sill at each window its code stands at, a
//! backsplash over the counter run between the elevation's dimensioned heights, a curtain set on
//! the rod line of a tub/shower with no door, and a tub/shower module's own walls on the tub's
//! back and ends up to its cut sheet's height. Three made-up guest rooms side by side, each 8' x
//! 11' inside 6" walls: a 4' window in its bottom wall, a 60" tub/shower in an alcove along its
//! top wall, a kitchen sink against its right wall.

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// The rooms' left edges (feet).
const ROOMS: [f64; 3] = [0.0, 10.0, 20.0];

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
}

fn line(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    push(d, layer, EntityKind::Line(Line { a: p(a), b: p(b) }));
}

/// One room at `ox` (feet): 6" walls round 0.5–8.5' by 0.5–11.5', a 4' window from 3' to 7' in
/// its bottom wall (jambs and glazing drawn), the tub alcove's 6" end wall at 5.5–6' from the
/// top wall down 2.5'.
fn room(d: &mut Drawing, ox: f64) {
    let x = |v: f64| ox + v;
    for (y, x0, x1) in [(0.0, 0.0, 9.0), (0.5, 0.5, 8.5)] {
        line(d, "A-WALL", (x(x0), y), (x(3.0), y));
        line(d, "A-WALL", (x(7.0), y), (x(x1), y));
    }
    for jx in [3.0, 7.0] {
        line(d, "A-WALL", (x(jx), 0.0), (x(jx), 0.5));
    }
    for gy in [0.2, 0.3] {
        line(d, "A-GLAZ", (x(3.0), gy), (x(7.0), gy));
    }
    for (a, b) in [((9.0, 0.0), (9.0, 12.0)), ((9.0, 12.0), (0.0, 12.0)), ((0.0, 12.0), (0.0, 0.0))] {
        line(d, "A-WALL", (x(a.0), a.1), (x(b.0), b.1));
    }
    for (a, b) in [((8.5, 0.5), (8.5, 11.5)), ((8.5, 11.5), (6.0, 11.5)), ((5.5, 11.5), (0.5, 11.5)), ((0.5, 11.5), (0.5, 0.5))] {
        line(d, "A-WALL", (x(a.0), a.1), (x(b.0), b.1));
    }
    // The alcove's end wall.
    for (a, b) in [((5.5, 11.5), (5.5, 9.0)), ((5.5, 9.0), (6.0, 9.0)), ((6.0, 9.0), (6.0, 11.5))] {
        line(d, "A-WALL", (x(a.0), a.1), (x(b.0), b.1));
    }
}

/// A read plumbing fixture: its mark, where (feet) and what its schedule calls it.
fn fixture(n: usize, mark: &str, at: [f64; 2], what: &str) -> Value {
    json!({
        "id": format!("device:L1:{:.1},{:.1}:{mark}-{n}", at[0], at[1]),
        "kind": "plumbing_fixture", "level": "L1", "at_ft": at,
        "fields": {
            "type": {"value": mark, "source": "plan"},
            "sheet": {"value": "X-1", "source": "plan"},
            "symbol": {"value": format!("{:X}", 0x900 + n), "source": "plan"},
            "device_type": {"value": format!("{} {mark}", what.to_ascii_lowercase()), "source": "plan"},
            "fixture": {"value": what, "source": "schedule"},
        }
    })
}

/// The codes the job reads off the typical's sheets (`trades.unit_codes`): the sill's code laid
/// into rooms 101 and 102 by their view (103's view did not lie on it), the backsplash's code on
/// the type's elevation with its dimensioned band and run.
fn unit_codes() -> Value {
    // (The job names a level by its sheets' code.)
    let rooms = |n: &[&str]| n.iter().map(|r| json!({"room": r, "level": "1"})).collect::<Vec<_>>();
    json!({
        "plan": [
            {"code": "XS-101", "kind": "window_sill", "at": "window", "by": "note", "material": "QUARTZ",
             "said": "A-801 note: PROVIDE QUARTZ COUNTERTOP AT WINDOW SILL", "sheet": "A-801", "view": "UNIT PLAN - KING",
             "rooms": [{"room": "101", "level": "1", "plan_at": [60.0, 9.6]}, {"room": "102", "level": "1", "plan_at": [180.0, 9.6]}],
             "type_rooms": rooms(&["101", "102", "103"])},
            // A code standing by no window (a chair's): no sill.
            {"code": "XF-213", "kind": "window_sill", "at": "window", "by": "note", "material": "",
             "said": "A-801 note: PROVIDE QUARTZ COUNTERTOP AT WINDOW SILL", "sheet": "A-801", "view": "UNIT PLAN - KING",
             "rooms": [{"room": "101", "level": "1", "plan_at": [54.0, 78.0]}], "type_rooms": rooms(&["101", "102", "103"])}
        ],
        "elevation": [
            {"code": "WS-001", "kind": "backsplash", "at": "counter", "by": "legend", "material": "",
             "said": "A-001 legend: WS-001 BACKSPLASH @ KITCHENETTES", "sheet": "A-801", "view": "KING - ENTRY WALL",
             "band_in": [34.0, 54.0], "band_by": "A-801 KING - ENTRY WALL: the height dimensions 34 to 54 in over its floor line",
             "width_in": 48.0, "type_rooms": rooms(&["101", "102", "103"])}
        ]
    })
}

fn built(codes: bool, module: bool) -> Session {
    let mut d = Drawing::new_imperial();
    for ox in ROOMS {
        room(&mut d, ox);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Guest Rooms", None);
    // Each room's number at its middle.
    if s.execute("layer.new", &json!({"name": "A-ROOM-NAME", "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": "A-ROOM-NAME"})).unwrap();
    }
    for (i, ox) in ROOMS.iter().enumerate() {
        s.execute("text", &json!({"at": [(ox + 4.5) * 12.0, 6.0 * 12.0], "text": format!("10{}", i + 1), "height": 6.0})).unwrap();
    }
    let mut tags = Vec::new();
    for (i, ox) in ROOMS.iter().enumerate() {
        tags.push(fixture(i * 2, "TS-1", [ox + 3.0, 10.25], "TUB SHOWER"));
        tags.push(fixture(i * 2 + 1, "SK-1", [ox + 7.6, 5.0], "KITCHEN SINK"));
    }
    let rooms: Vec<Value> = ["101", "102", "103"].iter().map(|n| json!({"name": "KING", "number": n, "level": "L1"})).collect();
    let units: Vec<Value> = ["101", "102", "103"].iter().map(|n| json!({"number": n, "level": "L1", "type": "KING"})).collect();
    let mut spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-120, -120, 3600, 1600], "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}, {"layer": "A-GLAZ", "role": "window"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "rooms": rooms,
        "unit_instances": units,
        "tags": tags,
    });
    if codes {
        spec["trades"] = json!({"unit_codes": unit_codes()});
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    if module {
        // The tubs' products as the plumbing submittal reads them: a module with its 3 walls,
        // 74 1/4 in tall.
        let tubs: Vec<String> = s
            .doc()
            .unwrap()
            .model
            .iter()
            .filter(|e| {
                let ps = cadaddy_engine::doc::props::read(&e.common.xdata);
                ps.get("type_mark").map(|p| p.text()).as_deref() == Some("TS-1")
            })
            .map(|e| e.handle.hex())
            .collect();
        assert_eq!(tubs.len(), 3, "three tubs built");
        for h in tubs {
            s.execute("bim.props.set", &json!({"handle": h, "props": {"surround_walls": "3", "surround_height_in": "74.25"}})).expect("props");
        }
    }
    s.execute("bim.atoms.build", &json!({"trades": ["specialties", "finishes"]})).expect("atoms");
    s
}

/// The trade pieces whose type has `item`: (type, box lo, box hi), inches.
fn pieces(s: &Session, item: &str) -> Vec<(String, [f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "atom"))
        .filter_map(|e| {
            let ty = e.common.xdata.iter().map(|t| t.value.to_string()).find(|v| v.starts_with("type:"))?;
            if !ty.contains(item) {
                return None;
            }
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            Some((ty, lo, hi))
        })
        .collect()
}

/// Each built window's box (inches).
fn windows(s: &Session) -> Vec<([f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("window"))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            Some((lo, hi))
        })
        .collect()
}

#[test]
fn every_room_of_the_type_gets_its_tagged_finish_and_accessory_items() {
    let mut s = built(true, true);
    // Laid again (as the job does once the rooms are final and again with the products): the
    // same pieces, none twice.
    s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).expect("again");
    let wins = windows(&s);
    assert_eq!(wins.len(), 3, "a window a room: {wins:?}");
    // A sill at each room's window, all marked with the code the typical prints at its window
    // (the chair's code marks none; 103, whose view did not lie on it, takes the typical's): its
    // top at the window's sill, along its opening, out past the wall's room face by the overhang.
    let sills = pieces(&s, "window sill");
    assert_eq!(sills.len(), 3, "{sills:?}");
    assert_eq!(sills.iter().filter(|p| p.0.contains("XS-101")).count(), 3, "{sills:?}");
    assert!(!sills.iter().any(|p| p.0.contains("XF-213")), "{sills:?}");
    for (ty, lo, hi) in &sills {
        assert!(ty.contains("quartz"), "{ty}");
        let w = wins.iter().find(|(wl, wh)| (wl[0] + wh[0]) / 2.0 > lo[0] && (wl[0] + wh[0]) / 2.0 < hi[0]).expect("its window");
        assert!((hi[2] - w.0[2]).abs() < 0.01, "top at the sill: {lo:?} {hi:?} {w:?}");
        assert!((hi[2] - lo[2] - 0.75).abs() < 0.01, "3/4 in thick");
        assert!((hi[0] - lo[0] - (w.1[0] - w.0[0])).abs() < 0.5, "the opening's width: {lo:?} {hi:?} {w:?}");
        // The wall's room face is at 6 in; the sill's front 1 in past it.
        assert!((hi[1] - 7.0).abs() < 0.6, "front past the room face: {lo:?} {hi:?}");
    }
    // A backsplash over each room's counter run (its kitchen sink's wall), 34 to 54 in, 48 in long.
    let splash = pieces(&s, "backsplash");
    assert_eq!(splash.len(), 3, "{splash:?}");
    for (ty, lo, hi) in &splash {
        assert!(ty.contains("WS-001"), "{ty}");
        assert!((lo[2] - 34.0).abs() < 0.01 && (hi[2] - 54.0).abs() < 0.01, "{lo:?} {hi:?}");
        assert!((hi[1] - lo[1] - 48.0).abs() < 0.6, "48 in along the wall: {lo:?} {hi:?}");
        let ox = ROOMS.iter().find(|ox| lo[0] > **ox * 12.0 && lo[0] < (**ox + 9.0) * 12.0).expect("its room");
        assert!((hi[0] - (ox + 8.5) * 12.0).abs() < 0.3, "on the right wall's face: {lo:?} {hi:?}");
    }
    // The curtain set of each tub/shower: curtain, liner, hooks across its open side, from the
    // left wall to the alcove's end wall; the hooks under the rod at 78 in, the curtain to the rim.
    for part in ["shower curtain liner", "shower curtain hooks"] {
        assert_eq!(pieces(&s, part).len(), 3, "{part}");
    }
    let curtains: Vec<_> = pieces(&s, "shower curtain").into_iter().filter(|p| !p.0.contains("liner") && !p.0.contains("hooks")).collect();
    assert_eq!(curtains.len(), 3, "{curtains:?}");
    for (_, lo, hi) in &curtains {
        let ox = ROOMS.iter().find(|ox| lo[0] >= **ox * 12.0 - 1.0 && lo[0] < (**ox + 9.0) * 12.0).expect("its room") * 12.0;
        assert!((lo[0] - (ox + 6.0)).abs() < 0.6 && (hi[0] - (ox + 66.0)).abs() < 0.6, "end wall to end wall: {lo:?} {hi:?}");
        assert!((hi[2] - 75.0).abs() < 0.01, "3 in of hooks under the 78 in rod: {lo:?} {hi:?}");
        assert!(lo[2] > 10.0 && lo[2] < 30.0, "down to the tub's rim: {lo:?} {hi:?}");
    }
    // The module's own walls: on its back and both ends, 74 1/4 in tall.
    let walls = pieces(&s, "wall set panel");
    assert_eq!(walls.len(), 9, "back and two ends a tub: {walls:?}");
    for (_, lo, hi) in &walls {
        assert!((hi[2] - lo[2] - 74.25).abs() < 0.01, "{lo:?} {hi:?}");
    }
    let backs = walls.iter().filter(|p| p.0.contains("(back)")).count();
    assert_eq!(backs, 3);
}

#[test]
fn nothing_is_built_without_the_documents_saying_so() {
    // No codes read and no unit walls: the tubs still get their curtain sets (trade practice: a
    // tub/shower with no door), nothing else.
    let s = built(false, false);
    assert!(pieces(&s, "window sill").is_empty() && pieces(&s, "backsplash").is_empty() && pieces(&s, "wall set panel").is_empty());
    assert_eq!(pieces(&s, "shower curtain liner").len(), 3);
}
