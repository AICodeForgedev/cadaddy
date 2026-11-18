//! Q6795: toilet accessories go on a wall face of their room, beside the fixture their kind is
//! set by, at the sheets' mounting height (else the code's or trade practice's), never at the
//! room's centre; a submittal line spaced as a PDF's text keeps it (`1  EACH  -  TAG: MODEL`).
//! A made-up guest bath: 6" walls round 0.5–7.5' by 0.5–9.5', a water closet and a lavatory
//! on the bottom wall, a tub along the top wall from the left wall.

use cadaddy_engine::Session;
use cadaddy_engine::doc::EntityKind;
use serde_json::{Value, json};

/// The inner wall faces, inches: left, right, bottom, top.
const FACES: [f64; 4] = [6.0, 90.0, 6.0, 114.0];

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

fn built() -> Session {
    let mut s = Session::new();
    walled_room(&mut s, 0.0, 8.0, 10.0, "101");
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "rooms": [{"name": "KING", "number": "101", "level": "L1"}],
        "unit_instances": [{"number": "101", "level": "L1", "type": "KING-A"}],
        "tags": [
            fixture(1, "PX-1", [2.0, 1.67], "WATER CLOSET, FLOOR MOUNTED"),
            fixture(2, "PX-2", [6.5, 1.25], "LAVATORY, WALL HUNG"),
            fixture(3, "PX-3", [3.0, 8.25], "BATHTUB 60X30"),
        ],
        // The sheets' mounting list: the shower rod's height.
        "mount_notes": [{"sheet": "G-1", "subject": "SHOWER ROD", "inches": 75.0, "datum": "centre", "text": "SHOWER ROD (FROM FLOOR TO C.L.): STANDARD = 75\""}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    let dir = std::env::temp_dir().join(format!("cadaddy-accwalls-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body = "--- page 1 of 4 ---\nTA-1:  AB10   QTY-1\nCollection\nTissue Holder\n--- page 2 of 4 ---\nTA-2:  CD20   QTY-1\n24\" Towel bar\n--- page 3 of 4 ---\nTA-3:  EF30   QTY-1\nCurved Shower Rod\n--- page 4 of 4 ---\n1  EACH  -  TA-4: GB   42 SS\nStainless Steel\nGrab Bar\n";
    std::fs::write(dir.join("Sample Guest Bath Accessories.txt"), body).unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).expect("docs");
    let _ = std::fs::remove_dir_all(&dir);
    s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).expect("atoms");
    s
}

/// Each accessory piece: its item and its body's box (lo, hi), inches.
fn pieces(s: &Session) -> Vec<(String, [f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:accessory"))
        .map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { panic!("an accessory is a mesh") };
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

/// Which inner face a box lies against (within half an inch), if one.
fn against(lo: [f64; 3], hi: [f64; 3]) -> Option<usize> {
    let [l, r, b, t] = FACES;
    [(lo[0] - l).abs(), (hi[0] - r).abs(), (lo[1] - b).abs(), (hi[1] - t).abs()].iter().position(|d| *d < 0.5)
}

#[test]
fn accessories_go_on_their_rooms_walls_by_their_fixtures_at_their_heights() {
    let s = built();
    let all = pieces(&s);
    let one = |tag: &str| {
        let v: Vec<&(String, [f64; 3], [f64; 3])> = all.iter().filter(|p| p.0.contains(tag)).collect();
        assert_eq!(v.len(), 1, "one {tag}: {all:?}");
        let p = v[0];
        (p.1, p.2)
    };
    assert_eq!(all.len(), 4, "the four accessories, the grab bar's spaced `EACH` line too: {all:?}");
    for (item, lo, hi) in &all {
        assert!(against(*lo, *hi).is_some(), "{item} touches a wall face of its room: {lo:?} {hi:?}");
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        assert!((c[0] - 48.0).abs() > 6.0 || (c[1] - 60.0).abs() > 6.0, "{item} is not at the room's centre: {c:?}");
    }
    // The tissue holder: on the wall beside the water closet (the left one), 36 in out from the
    // wall behind it, at 24 in (the code's, no sheet note) to its centre.
    let (lo, hi) = one("TA-1");
    assert_eq!(against(lo, hi), Some(0), "tissue on the left wall: {lo:?} {hi:?}");
    assert!(((lo[1] + hi[1]) / 2.0 - (6.0 + 36.0)).abs() < 1.0, "36 in out: {lo:?} {hi:?}");
    assert!(((lo[2] + hi[2]) / 2.0 - 24.0).abs() < 0.6, "24 in up: {lo:?} {hi:?}");
    // The 42 in grab bar: the same side wall, its top at 34 in, 42 in long out from the back.
    let (lo, hi) = one("TA-4");
    assert_eq!(against(lo, hi), Some(0), "grab bar on the side wall: {lo:?} {hi:?}");
    assert!((hi[2] - 34.0).abs() < 0.6 && (hi[1] - lo[1] - 42.0).abs() < 1.0, "{lo:?} {hi:?}");
    // The shower rod: across the tub's open side from the left wall, at the sheet's 75 in.
    let (lo, hi) = one("TA-3");
    assert!((lo[0] - FACES[0]).abs() < 0.6 && (hi[0] - 66.0).abs() < 2.0, "from the end wall to the tub's end: {lo:?} {hi:?}");
    assert!(((lo[1] + hi[1]) / 2.0 - (114.0 - 30.0 + 2.0)).abs() < 2.0, "at the tub's front edge: {lo:?} {hi:?}");
    assert!(((lo[2] + hi[2]) / 2.0 - 75.0).abs() < 0.6, "the sheet's mounting height: {lo:?} {hi:?}");
    // The towel bar: over the water closet (the lavatory faces no wall within 6'), at 48 in.
    let (lo, hi) = one("TA-2");
    assert_eq!(against(lo, hi), Some(2), "on the wall behind the water closet: {lo:?} {hi:?}");
    assert!(((lo[0] + hi[0]) / 2.0 - 24.0).abs() < 2.0 && ((lo[2] + hi[2]) / 2.0 - 48.0).abs() < 0.6, "{lo:?} {hi:?}");
}

#[test]
fn a_quantity_short_of_the_rooms_goes_to_the_class_it_matches() {
    // Three units, one accessible: a quantity of 2 is the two standard units' (one each), a
    // quantity of 1 the accessible unit's.
    let mut s = Session::new();
    for (i, ox) in [0.0, 20.0, 40.0].into_iter().enumerate() {
        walled_room(&mut s, ox, 10.0, 10.0, &format!("10{}", i + 1));
    }
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "rooms": [{"name": "KING", "number": "101", "level": "L1"}, {"name": "KING", "number": "102", "level": "L1"}, {"name": "KING", "number": "103", "level": "L1"}],
        "unit_instances": [
            {"number": "101", "level": "L1", "type": "KING-A"},
            {"number": "102", "level": "L1", "type": "KING-A"},
            {"number": "103", "level": "L1", "type": "KING-ADA"}
        ],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    let dir = std::env::temp_dir().join(format!("cadaddy-accclass-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Sample Guest Bath Accessories.txt"), "TA-5: R1 QTY-2\nShower Rod\n--- page 2 of 2 ---\nTA-6: G1 QTY-1\nGrab Bar\n")
        .unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).expect("docs");
    let _ = std::fs::remove_dir_all(&dir);
    s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).expect("atoms");
    let mut rooms = |item: &str| {
        let r = s.execute("bim.count", &json!({"trade": "specialties", "kind": "accessory", "item": item, "group_by": "room"})).unwrap();
        let mut v: Vec<(String, f64)> = r["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| (x["room"].as_str().unwrap_or("").to_string(), x["count"].as_f64().unwrap_or(0.0)))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    assert_eq!(rooms("TA-5"), vec![("KING 101".to_string(), 1.0), ("KING 102".to_string(), 1.0)], "one rod in each standard unit");
    assert_eq!(rooms("TA-6"), vec![("KING 103".to_string(), 1.0)], "the grab bar in the accessible unit");
}
