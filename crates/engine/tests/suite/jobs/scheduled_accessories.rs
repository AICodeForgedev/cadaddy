//! Q6798: a print set's accessory, partition and countertop schedules reach the model. The rows
//! read off a sheet (`accessories.read` with `apply`) are laid by `bim.atoms.build`: each
//! accessory by each fixture its kind is set by in the toilet rooms (a tissue holder by each water
//! closet, a soap dispenser and a mirror by the lavatory, a lengthless grab bar row the side and
//! rear bars at one water closet), the partitions by the room's stall layout (a compartment round
//! each water closet), a countertop in the room its sheet names; a row not used is not built.
//! A made-up shop: a toilet room 0.5–13.5' by 0.5–9.5' (two water closets and a urinal on its
//! bottom wall, a lavatory on its top wall) and a kitchen beside it.

use cadaddy_engine::Session;
use cadaddy_engine::doc::EntityKind;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

/// A room of 6" walls round `ox + 0.5`–`ox + w - 0.5` by 0.5–`h - 0.5` feet, its number at its
/// middle.
fn walled_room(s: &mut Session, ox: f64, w: f64, h: f64, number: &str) {
    layer(s, "A-WALL");
    for (a, b) in [((ox, 0.0), (ox + w, h)), ((ox + 0.5, 0.5), (ox + w - 0.5, h - 0.5))] {
        let v = |x: f64, y: f64| json!([x * 12.0, y * 12.0]);
        s.execute("pline", &json!({"vertices": [v(a.0, a.1), v(b.0, a.1), v(b.0, b.1), v(a.0, b.1)], "closed": true})).unwrap();
    }
    layer(s, "A-ROOM-NAME");
    s.execute("text", &json!({"at": [(ox + w / 2.0) * 12.0, h / 2.0 * 12.0], "text": number, "height": 6.0})).unwrap();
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

/// The schedules as a sheet prints them, far off the plan: an accessory schedule and a countertop
/// schedule, the sheet's title naming the kitchen.
fn schedules(s: &mut Session) {
    layer(s, "A-ANNO-SCHED");
    let mut t = |x: f64, y: f64, v: &str| {
        s.execute("text", &json!({"at": [x, y], "text": v, "height": 3.0})).unwrap();
    };
    let (x0, y0) = (3000.0, 3000.0);
    t(x0 + 20.0, y0, "ACCESSORY SCHEDULE");
    t(x0, y0 - 12.0, "MARK");
    t(x0 + 20.0, y0 - 12.0, "DESCRIPTION");
    let rows = [
        ("SX-1", "SOAP DISPENSER, SURFACE MOUNTED"),
        ("SX-2", "TOILET TISSUE DISPENSER, TWIN ROLL"),
        ("SX-3", "MIRROR 18x36, STAINLESS FRAME, BOTTOM OF REFLECTIVE SURFACE AT 38\" A.F.F."),
        ("SX-4", "GRAB BARS AT WATER CLOSET, SEE DETAIL"),
        ("SX-5", "ROBE HOOK (NOT APPLICABLE)"),
        ("SX-6", "SOLID PLASTIC TOILET PARTITIONS, FLOOR MOUNTED, OVERHEAD BRACED"),
    ];
    let mut y = y0 - 24.0;
    for (m, d) in rows {
        t(x0, y, m);
        t(x0 + 20.0, y, d);
        y -= 6.0;
    }
    let (x1, y1) = (x0, y0 - 120.0);
    t(x1 + 20.0, y1, "COUNTERTOP SCHEDULE");
    t(x1, y1 - 12.0, "MARK");
    t(x1 + 20.0, y1 - 12.0, "DESCRIPTION");
    t(x1, y1 - 24.0, "CX-1");
    t(x1 + 20.0, y1 - 24.0, "SOLID SURFACE COUNTERTOP WITH 4\" BACKSPLASH");
    t(x0 + 400.0, y0 - 300.0, "INTERIOR ELEVATIONS (KITCHEN)");
}

fn built() -> (Session, Value) {
    let mut s = Session::new();
    walled_room(&mut s, 0.0, 14.0, 10.0, "101");
    walled_room(&mut s, 14.0, 12.0, 10.0, "102");
    schedules(&mut s);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "rooms": [{"name": "TOILET ROOM", "number": "101", "level": "L1"}, {"name": "KITCHEN", "number": "102", "level": "L1"}],
        "tags": [
            fixture(1, "PX-1", [2.0, 1.67], "WATER CLOSET, FLOOR MOUNTED"),
            fixture(2, "PX-1", [5.0, 1.67], "WATER CLOSET, FLOOR MOUNTED"),
            fixture(3, "PX-2", [8.5, 1.1], "URINAL, WALL HUNG"),
            fixture(4, "PX-3", [7.0, 8.75], "LAVATORY, WALL HUNG"),
        ],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    let read = s.execute("accessories.read", &json!({"sheet": "X-5", "apply": true})).expect("read");
    s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).expect("atoms");
    (s, read)
}

/// Each specialties piece of a part: its item and its body's box (lo, hi), inches.
fn pieces(s: &Session, part: &str) -> Vec<(String, [f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    let want = format!("part:atom:{part}");
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == want.as_str()))
        .map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { panic!("a piece is a mesh") };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let item = e.common.xdata.iter().map(|t| t.value.to_string()).find(|v| v.starts_with("type:")).unwrap_or_default();
            (item, lo, hi)
        })
        .collect()
}

#[test]
fn a_print_schedules_accessories_partitions_and_counters_are_built_in_their_rooms() {
    let (s, read) = built();
    let by = &read["by_trade"];
    assert_eq!((by["accessory"].as_u64(), by["partition"].as_u64(), by["countertop"].as_u64()), (Some(5), Some(1), Some(1)), "{read:#}");
    assert_eq!(read["kept"]["kept"].as_u64(), Some(6), "the row not used is not kept: {read:#}");
    let acc = pieces(&s, "accessory");
    let count = |mark: &str| acc.iter().filter(|p| p.0.contains(mark)).count();
    // A soap dispenser and a mirror by the one lavatory, a tissue holder by each water closet, the
    // two grab bars at one water closet, no robe hook.
    assert_eq!((count("SX-1"), count("SX-2"), count("SX-3"), count("SX-4"), count("SX-5")), (1, 2, 1, 2, 0), "{acc:#?}");
    // All of them in the toilet room (x 6–162 in), none in the kitchen.
    for (item, lo, hi) in &acc {
        assert!(lo[0] >= 5.0 && hi[0] <= 163.0 && lo[1] >= 5.0 && hi[1] <= 115.0, "{item} in the toilet room: {lo:?} {hi:?}");
    }
    // The mirror's bottom at the row's own 38 in, over the lavatory on the top wall.
    let mirror = acc.iter().find(|p| p.0.contains("SX-3")).unwrap();
    assert!((mirror.1[2] - 38.0).abs() < 0.6, "the schedule's height: {mirror:?}");
    assert!((mirror.2[1] - 114.0).abs() < 0.6, "on the wall behind the lavatory: {mirror:?}");
    // The grab bars: one 42 in, one 36 in.
    let mut lens: Vec<f64> =
        acc.iter().filter(|p| p.0.contains("SX-4")).map(|p| ((p.2[0] - p.1[0]).max(p.2[1] - p.1[1]) * 10.0).round() / 10.0).collect();
    lens.sort_by(f64::total_cmp);
    assert_eq!(lens, [36.0, 42.0], "{acc:#?}");
    // A compartment round each water closet, none round the urinal (a panel of the compartment
    // beside it), on the bottom wall and 60 in deep.
    let parts = pieces(&s, "partition");
    assert_eq!(parts.len(), 2, "{parts:#?}");
    for (_, lo, hi) in &parts {
        // Each one's front 60 in out from the back wall (a panel shared by two is one's own).
        assert!((hi[1] - 66.5).abs() < 1.0, "its front 60 in out: {lo:?} {hi:?}");
        assert!((lo[2] - 12.0).abs() < 0.6 && (hi[2] - 70.0).abs() < 0.6, "panels 58 in high on 12 in legs: {lo:?} {hi:?}");
    }
    // Together: from the side wall to past the second water closet, the panels from the back wall.
    let x0 = parts.iter().map(|p| p.1[0]).fold(f64::INFINITY, f64::min);
    let x1 = parts.iter().map(|p| p.2[0]).fold(f64::NEG_INFINITY, f64::max);
    let y0 = parts.iter().map(|p| p.1[1]).fold(f64::INFINITY, f64::min);
    assert!((x0 - 6.0).abs() < 1.0 && x1 > 60.0 && x1 < 102.0 && (y0 - 6.0).abs() < 1.0, "{parts:#?}");
    // The countertop: in the kitchen its sheet names (x 174–306 in), its top at 36 in.
    let tops = pieces(&s, "casework");
    assert_eq!(tops.len(), 1, "{tops:#?}");
    let (item, lo, hi) = &tops[0];
    assert!(item.contains("CX-1") || item.contains("ountertop"), "{item}");
    assert!(lo[0] >= 173.0 && hi[0] <= 307.0, "in the kitchen: {lo:?} {hi:?}");
    assert!((hi[2] - 36.0).abs() < 0.6, "top at 36 in: {lo:?} {hi:?}");
}
