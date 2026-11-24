//! Q6835: every built door gets its hardware, whatever the documents give. A door no document
//! read gives a set takes the trade-practice set (hinges by its height, a lever lockset, a stop),
//! inferred and asked about; a specification's sets reach the doors they list (by number, mark or
//! type) and the doors whose schedule row names them; the pieces are found as `door_hardware`
//! elements, as the ones placed by hand are. A made-up one-storey building only.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;

/// A 40' x 24' storey at `ox`: exterior walls, a partition at 20' with a 3' door (84" high) from
/// 100" to 136", two numbered rooms.
fn storey(s: &mut Session, ox: f64, n: u32) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + 480.0, 288.0]);
    rect(s, [ox + T, T], [ox + 480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(s, [ox + 240.0 + dx, T], [ox + 240.0 + dx, 100.0]);
        line(s, [ox + 240.0 + dx, 136.0], [ox + 240.0 + dx, 288.0 - T]);
    }
    s.execute("arc", &json!({"center": [ox + 240.0, 100.0], "radius": 36.0, "start": 0.0, "end": 90.0})).unwrap();
    layer(s, "A-ROOM-NAME");
    for (x, t) in [(120.0, format!("{n}A1")), (360.0, format!("{n}A2"))] {
        s.execute("text", &json!({"at": [ox + x, 144.0], "text": t, "height": 6.0})).unwrap();
    }
}

/// One storey, built.
fn building() -> (Session, Value) {
    building_of(1)
}

/// `storeys` storeys drawn side by side (2000" apart) and stacked into one building, built.
fn building_of(storeys: u32) -> (Session, Value) {
    let mut s = Session::new();
    let mut levels = Vec::new();
    let mut walls = Vec::new();
    let mut rooms = Vec::new();
    for i in 0..storeys {
        let ox = 2000.0 * f64::from(i);
        let n = 9 - i;
        storey(&mut s, ox, n);
        let name = (i + 1).to_string();
        levels.push(json!({"name": name, "elevation_ft": 10 * i, "height_ft": 10, "ceiling_ft": 9, "region": [ox - 100.0, -100, ox + 1000.0, 1000]}));
        walls.push(json!({"level": name, "a": [ox + 240.0, T], "b": [ox + 240.0, 288.0 - T], "wall_type": "P1"}));
        rooms.push(json!({"name": "OFFICE", "number": format!("{n}A1"), "level": name}));
        rooms.push(json!({"name": "OFFICE", "number": format!("{n}A2"), "level": name}));
    }
    let spec = json!({
        "version": 1, "units_per_foot": 12, "stack": storeys > 1,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": 7.25, "from": "pairs"}, {"name": "P1", "thickness_in": 4.875, "from": "pairs"}],
        "walls": walls,
        "rooms": rooms
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    (s, r)
}

/// The plan centres of the built elements of a part, or of a trade piece's kind, by level.
fn centres(s: &Session, part: &str, atom: Option<&str>) -> Vec<(String, [f64; 2])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some(part))
        .filter(|e| atom.is_none_or(|a| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{a}"))))
        .filter_map(|e| {
            let level = e.common.xdata.iter().map(|t| t.value.to_string()).nth(2)?;
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let n = m.vertices.len().max(1) as f64;
            Some((level, [m.vertices.iter().map(|v| v.x).sum::<f64>() / n, m.vertices.iter().map(|v| v.y).sum::<f64>() / n]))
        })
        .collect()
}

fn found(s: &mut Session, q: Value) -> Vec<String> {
    let r = s.execute("bim.props.find", &q).unwrap();
    r["handles"].as_array().unwrap().iter().filter_map(|h| h.as_str().map(str::to_string)).collect()
}

fn count(s: &mut Session, kind: &str) -> f64 {
    s.execute("bim.count", &json!({"trade": "openings", "kind": kind})).unwrap()["count"].as_f64().unwrap_or(0.0)
}

fn door(s: &mut Session) -> String {
    let doors = found(s, json!({"kind": "door"}));
    assert_eq!(doors.len(), 1, "one door built: {doors:?}");
    doors[0].clone()
}

/// The sets of a made-up specification: 7.1 lists its doors by mark, 8.1 by none (a door
/// schedule names it).
fn spec_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadaddy-q6835-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = "--- page 1 of 1 ---\nSECTION 087100 - DOOR HARDWARE\nHardware Set#:   7.1\nSingle: Q11, Q12A\n\
Qty   UOM  Manf   Item Type   Item Series/Description   Finish\n\
3.0   EA   MK1   Hinge - Std Wt   H-45 4.5x4.5   F1\n\
1.0   EA   MK2   Privacy Set   P-20   F2\n\
1.0   EA   MK3   Wall Stop   S-9   F3\n\
1.0   EA   MK4   Closer   CL-7   F4\n\
Hardware Set#:   8.1\nSingle: Q40\n\
Qty   UOM  Manf   Item Type   Item Series/Description   Finish\n\
4.0   EA   MK1   Hinge - Heavy Wt   H-50 4.5x4.5   F1\n\
1.0   EA   MK5   Storeroom Lockset   L-80   F2\n";
    std::fs::write(dir.join("Sample Door Hardware.txt"), text).unwrap();
    dir
}

/// No document gives the door a set: it takes the trade-practice set, each item its own inferred
/// piece, the build's report counts it and asks about it, and the finder takes them as
/// `door_hardware` (Q6835: none of this was built before; the door had one "set" piece).
#[test]
fn a_door_with_no_set_read_takes_the_trade_practice_set_inferred_and_asked() {
    let (mut s, r) = building();
    let hw = &r["tradeChecks"]["doorHardware"];
    assert_eq!((hw["doors"].clone(), hw["sets_read"].clone(), hw["trade_practice_set"].clone()), (json!(1), json!(0), json!(1)), "{hw}");
    // An 84" leaf: three hinges (one per 30" of height), a lever lockset, a stop.
    assert_eq!((count(&mut s, "hinge"), count(&mut s, "lockset"), count(&mut s, "stop")), (3.0, 1.0, 1.0));
    assert_eq!(hw["items_trade_practice"], json!(5), "{hw}");
    let notes = r["tradeNotes"].to_string();
    assert!(notes.contains("RFI: 1 door(s)") && notes.contains("trade-practice set"), "{notes}");
    // Each is inferred, its basis the rule; found as door hardware with the hand-placed family.
    let items = found(&mut s, json!({"kind": "door_hardware"}));
    assert_eq!(items.len(), 5, "{items:?}");
    let doc = s.doc().unwrap();
    for h in &items {
        let e = doc.model.get(cadaddy_doc::Handle::parse_hex(h).unwrap()).unwrap();
        let tags: Vec<String> = e.common.xdata.iter().map(|t| t.value.to_string()).collect();
        assert!(tags.iter().any(|t| t == "status:inferred"), "inferred: {tags:?}");
        assert!(tags.iter().any(|t| t.starts_with("basis:") && t.contains("DHI")), "its basis: {tags:?}");
    }
    // The job's summary of the build names the part, its counts and why.
    let f = cadaddy_engine::cmd::guided::furnishings_summary(&r);
    assert_eq!(f["door_hardware"]["items_built"], json!(5), "{f}");
    assert!(f["door_hardware"]["why"].as_str().unwrap().contains("trade-practice set"), "{f}");
    assert!(f["furniture"]["why_none"].as_str().unwrap().contains("no furniture read"), "{f}");
}

/// A specification's set reaches the door it lists by mark (its type), and the door whose
/// schedule row names the set by its short number (`8` for the specification's 8.1).
#[test]
fn a_specifications_sets_reach_the_doors_they_list_and_the_doors_their_rows_name() {
    let (mut s, _) = building();
    let dir = spec_dir();
    let read = s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    assert_eq!(read["facts"].as_array().unwrap().iter().filter(|f| f["key"] == json!("openings.door_set")).count(), 3, "{read}");
    let d = door(&mut s);
    // The door's type is a mark set 7.1 lists.
    s.execute("bim.props.set", &json!({"handle": d, "key": "type", "value": "Q12A"})).unwrap();
    let r = s.execute("bim.atoms.build", &json!({"trades": ["openings"]})).unwrap();
    let hw = &r["checks"]["doorHardware"];
    assert_eq!((hw["set_by_door_list"].clone(), hw["trade_practice_set"].clone()), (json!(1), json!(0)), "{r}");
    assert_eq!((count(&mut s, "hinge"), count(&mut s, "lockset"), count(&mut s, "stop"), count(&mut s, "closer")), (3.0, 1.0, 1.0, 1.0));
    assert_eq!(found(&mut s, json!({"kind": "door_hardware", "where": {"set": "7.1"}})).len(), 6);
    // Its door schedule row names set 8 (and its type no longer lists it): set 8.1's items.
    s.execute("bim.props.set", &json!({"handle": d, "props": {"type": "B", "hardware_set": "8"}})).unwrap();
    let r = s.execute("bim.atoms.build", &json!({"trades": ["openings"]})).unwrap();
    assert_eq!(r["checks"]["doorHardware"]["set_by_door_schedule"], json!(1), "{r}");
    assert_eq!((count(&mut s, "hinge"), count(&mut s, "lockset"), count(&mut s, "stop")), (4.0, 1.0, 0.0));
    // A door no list or row names is not handed a listed set: the trade-practice set.
    s.execute("bim.props.set", &json!({"handle": d, "props": {"hardware_set": null}})).unwrap();
    let r = s.execute("bim.atoms.build", &json!({"trades": ["openings"]})).unwrap();
    assert_eq!(r["checks"]["doorHardware"]["trade_practice_set"], json!(1), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Laid again after the build (as the job does), an upper storey's door hardware stands on its
/// door, where the stacked building has it: the door's recorded opening and swing are on its
/// level's own plan (Q6835: the pieces stood there, 2000" off their doors).
#[test]
fn hardware_laid_again_after_stacking_stands_on_its_door() {
    let (mut s, _) = building_of(2);
    let doors = centres(&s, "door", None);
    assert_eq!(doors.len(), 2, "{doors:?}");
    assert!(doors.iter().all(|(_, c)| c[0] < 600.0), "the upper door is stacked over the lowest plan: {doors:?}");
    s.execute("bim.atoms.build", &json!({"trades": ["openings"]})).unwrap();
    let hinges = centres(&s, "atom", Some("hinge"));
    assert_eq!(hinges.len(), 6, "three on each door: {hinges:?}");
    for (level, h) in &hinges {
        let (_, d) = doors.iter().find(|(l, _)| l == level).unwrap();
        assert!((h[0] - d[0]).abs() < 48.0 && (h[1] - d[1]).abs() < 48.0, "level {level}'s hinge {h:?} on its door {d:?}");
    }
}

/// A piece of a door's hardware as a model saved before the family was a trade's piece holds it
/// (placed by hand as a generic element of that name): its element kind is the family's name, not
/// an atom's. Placed here as a generic element and renamed to that shape.
fn legacy_piece(s: &mut Session, family: &str, at: [f64; 2]) -> String {
    let r = s.execute("element.add", &json!({"family": "legacy_piece", "at": at, "level": "1"})).unwrap();
    let h = r["element"]["handle"].as_str().unwrap().to_string();
    let d = s.doc_mut().unwrap();
    let handle = cadaddy_doc::Handle::parse_hex(&h).unwrap();
    let mut e = (**d.model.get(handle).unwrap()).clone();
    for t in e.common.xdata.iter_mut() {
        t.value = t.value.replace("legacy_piece", family);
    }
    assert!(d.model.replace(e));
    h
}

/// A kind that names a trade's piece family finds both shapes of its pieces (Q6838): the atoms
/// that carry it as their family (laid by the build, placed by hand now) and the elements whose
/// kind is that name (placed before the family was a piece). A find, a set and a batch step by
/// that kind each reach all of them; asking for atoms or for the family still answers as before.
#[test]
fn a_piece_family_kind_finds_its_atoms_and_the_elements_of_that_kind() {
    let (mut s, _) = building();
    let atoms = found(&mut s, json!({"kind": "door_hardware"}));
    assert_eq!(atoms.len(), 5, "the trade-practice set's atoms: {atoms:?}");
    let old = [legacy_piece(&mut s, "door_hardware", [244.0, 118.0]), legacy_piece(&mut s, "door_hardware", [236.0, 118.0])];
    let kind_of = |s: &mut Session, h: &str| s.execute("bim.props.get", &json!({"handle": h})).unwrap()["elements"][0]["kind"].clone();
    assert_eq!(kind_of(&mut s, &old[0]), json!("door_hardware"), "the old shape: an element of that kind");
    // One more placed by hand on the door now: an atom of the family.
    let d = door(&mut s);
    let added = s.execute("element.add", &json!({"family": "door_hardware", "kind": "closer", "host": d})).unwrap();
    assert_eq!(kind_of(&mut s, added["element"]["handle"].as_str().unwrap()), json!("atom"));
    let all = found(&mut s, json!({"kind": "door_hardware"}));
    assert_eq!(all.len(), 8, "5 laid + 1 placed now + 2 old elements: {all:?}");
    assert!(old.iter().all(|h| all.contains(h)), "the old elements are found: {all:?}");
    // Its name in other words and a `where` beside it narrow the union, not drop half of it.
    assert_eq!(found(&mut s, json!({"kind": "Door Hardware"})).len(), 8);
    assert_eq!(found(&mut s, json!({"kind": "door_hardware", "where": {"family": "door_hardware"}})).len(), 8);
    // Asking for the atoms or by family answers as it did.
    assert_eq!(found(&mut s, json!({"where": {"family": "door_hardware"}})).len(), 8);
    assert_eq!(found(&mut s, json!({"kind": "atom", "where": {"family": "door_hardware"}})).len(), 6);
    // A set by that kind reaches every one (a 0-match set aborts a scripted replay).
    let set = s.execute("bim.props.set", &json!({"filter": {"kind": "door_hardware"}, "key": "finish", "value": "F9"})).unwrap();
    assert_eq!(set["set"], json!(8), "{set}");
    assert_eq!(found(&mut s, json!({"kind": "door_hardware", "where": {"finish": "F9"}})).len(), 8);
    let batch = s.execute("bim.props.batch", &json!({"steps": [{"kind": "door_hardware", "props": {"finish": "F8"}}]})).unwrap();
    assert_eq!(batch["found"], json!(8), "{batch}");
    // A kind that names no piece family is matched as it was.
    assert_eq!(found(&mut s, json!({"kind": "door"})).len(), 1);
}
