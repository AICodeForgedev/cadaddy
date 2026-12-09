//! Rooms become model elements (Q5291): `model.build` makes each room a `room` element of the
//! level whose plan it was read on (name, number, area, ceiling, floor finish, outline), listed
//! in `bim.tree`, `rooms.list` and the takeoff (`bim.bom`, `bim.takeoff`). A note sentence is
//! never a room; a room traced in an enlarged view of the plan (its walls are not built) is
//! no room and no second copy of the plan's room.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, x0: f64, y0: f64, x1: f64, y1: f64) {
    line(s, [x0, y0], [x1, y0]);
    line(s, [x1, y0], [x1, y1]);
    line(s, [x1, y1], [x0, y1]);
    line(s, [x0, y1], [x0, y0]);
}

fn text(s: &mut Session, at: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": at, "text": t, "height": 6})).unwrap();
}

/// A 40' × 30' floor (inches) at (`ox`, `oy`), `scale` times: 6" outside walls and a 4" partition
/// from wall to wall at 20', so two closed rooms; `tags` written in the west and east rooms.
fn floor(s: &mut Session, ox: f64, oy: f64, scale: f64, west: &[&str], east: &[&str]) {
    let p = |x: f64, y: f64| [ox + x * scale, oy + y * scale];
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    let r = |s: &mut Session, a: [f64; 2], b: [f64; 2]| rect(s, a[0], a[1], b[0], b[1]);
    r(s, p(0.0, 0.0), p(480.0, 360.0));
    r(s, p(6.0, 6.0), p(474.0, 354.0));
    for x in [238.0, 242.0] {
        line(s, p(x, 6.0), p(x, 354.0));
    }
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    for (i, t) in west.iter().enumerate() {
        text(s, p(100.0, 220.0 - 30.0 * i as f64), t);
    }
    for (i, t) in east.iter().enumerate() {
        text(s, p(340.0, 220.0 - 30.0 * i as f64), t);
    }
}

/// The office (a 20' × 15' part of the plan) drawn at twice the scale at (`ox`, `oy`): its 6"
/// walls read 12", tagged OFFICE 101 again (an enlarged plan beside the floor plan).
fn enlarged_office(s: &mut Session, ox: f64, oy: f64) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    rect(s, ox, oy, ox + 480.0, oy + 360.0);
    rect(s, ox + 12.0, oy + 12.0, ox + 468.0, oy + 348.0);
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    text(s, [ox + 200.0, oy + 200.0], "OFFICE");
    text(s, [ox + 200.0, oy + 160.0], "101");
}

const L1: [f64; 4] = [-200.0, -200.0, 2400.0, 1200.0];
const L2: [f64; 4] = [-200.0, 1800.0, 2400.0, 3200.0];

/// Level 1: OFFICE 101 and STORAGE 102, a note sentence in the office, and an enlarged plan of
/// the office beside it. Level 2:
/// GUEST ROOM 201, and a room with only a note in it. A closed room off every level's plan.
fn job() -> Session {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["OFFICE", "101", "PROVIDE BLOCKING AT ALL TV MOUNTS."], &["STORAGE", "102"]);
    enlarged_office(&mut s, 1000.0, 0.0);
    floor(&mut s, 0.0, 2000.0, 1.0, &["GUEST ROOM", "201"], &["SEE NOTE 4, TYP."]);
    floor(&mut s, 6000.0, 0.0, 1.0, &["LOBBY"], &[]);
    s
}

fn draft(s: &mut Session) {
    let levels = json!([
        {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1},
        {"name": "Level 2", "elevation_ft": 10.0, "height_ft": 10.0, "ceiling_ft": 8.0, "region": L2}
    ]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels, "stack": true})).unwrap();
}

fn built() -> (Session, Value) {
    let mut s = job();
    draft(&mut s);
    let r = s.execute("model.build", &json!({})).unwrap();
    (s, r)
}

fn rooms_of<'a>(tree: &'a Value, level: &str) -> Option<&'a Value> {
    let lv = tree["levels"].as_array()?.iter().find(|l| l["name"] == json!(level))?;
    lv["trades"].as_array()?.iter().filter_map(|t| t["categories"].as_array()).flatten().find(|c| c["name"] == json!("Rooms"))
}

#[test]
fn rooms_are_model_elements_on_their_levels() {
    let (mut s, r) = built();
    assert_eq!(r["rooms"], json!(3), "OFFICE, STORAGE, GUEST ROOM only: {r}");
    assert_eq!(r["roomsByLevel"], json!({"Level 1": 2, "Level 2": 1}), "{r}");
    // bim.tree: Level ▸ Architecture ▸ Rooms.
    let tree = s.execute("bim.tree", &json!({})).unwrap();
    assert_eq!(rooms_of(&tree, "Level 1").map(|c| c["count"].clone()), Some(json!(2)), "{tree}");
    assert_eq!(rooms_of(&tree, "Level 2").map(|c| c["count"].clone()), Some(json!(1)), "{tree}");
    let types: Vec<String> =
        rooms_of(&tree, "Level 1").unwrap()["types"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(types, vec!["Office", "Storage"]);
    // rooms.list reads the elements: names, numbers, levels, areas.
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 3, "{list}");
    let get = |n: &str| rooms.iter().find(|x| x["number"] == json!(n)).unwrap_or_else(|| panic!("room {n}: {list}"));
    assert_eq!((get("101")["name"].clone(), get("101")["level"].clone()), (json!("Office"), json!("Level 1")));
    assert_eq!((get("102")["name"].clone(), get("102")["level"].clone()), (json!("Storage"), json!("Level 1")));
    assert_eq!((get("201")["name"].clone(), get("201")["level"].clone()), (json!("Guest Room"), json!("Level 2")));
    // 19'-4" × 29' inside: the plan's room, not the enlarged view's (four times that).
    let area = get("101")["areaSqFt"].as_f64().unwrap();
    assert!((area - 232.0 * 348.0 / 144.0).abs() < 1.0, "{area}");
    assert!((get("201")["ceilingFt"].as_f64().unwrap() - 8.0).abs() < 1e-6, "{list}");
    // Stacked: the second floor's room moved with its level over the first's.
    assert!(get("201")["at"][1].as_f64().unwrap() < 400.0, "{list}");
    // One element: bim.element knows it as a room with its area.
    let h = rooms_of(&tree, "Level 2").unwrap()["types"][0]["elements"][0]["handle"].as_str().unwrap().to_string();
    let el = s.execute("bim.element", &json!({"handle": h})).unwrap();
    assert!(el.to_string().contains("Rooms"), "{el}");
}

#[test]
fn rooms_are_in_the_takeoff() {
    let (mut s, _) = built();
    let bom = s.execute("bim.bom", &json!({"group_by": "level"})).unwrap();
    let lines: Vec<&Value> = bom["lines"].as_array().unwrap().iter().filter(|l| l["category"] == json!("rooms")).collect();
    let line = |item: &str, level: &str| {
        lines.iter().find(|l| l["item"] == json!(item) && l["level"] == json!(level)).unwrap_or_else(|| panic!("{item} on {level}: {lines:?}"))
    };
    assert_eq!(line("Room", "Level 1")["net"].as_f64(), Some(2.0));
    assert_eq!(line("Room", "Level 2")["net"].as_f64(), Some(1.0));
    let one = 232.0 * 348.0 / 144.0;
    assert!((line("Room floor area", "Level 1")["net"].as_f64().unwrap() - 2.0 * one).abs() < 2.0, "{lines:?}");
    assert!((line("Room ceiling area", "Level 2")["net"].as_f64().unwrap() - one).abs() < 1.0, "{lines:?}");
    assert_eq!(line("Room ceiling area", "Level 2")["size"], json!("8'-0\" ceiling"));
    assert!(line("Room", "Level 1")["elements"].as_array().is_some_and(|e| e.len() == 2), "{lines:?}");
    // bim.takeoff links the room lines to the room elements of their level.
    let t = s.execute("bim.takeoff", &json!({"group_by": "level", "filter": {"category": "rooms"}})).unwrap();
    let text = t.to_string();
    assert!(text.contains("Level 1") && text.contains("Level 2") && text.contains("Room floor area"), "{t}");
}

#[test]
fn notes_enlarged_views_and_rooms_off_the_plans_are_no_rooms() {
    let (mut s, r) = built();
    let notes = r["notes"].to_string();
    assert!(notes.contains("not inside built walls"), "the enlarged view's rooms go: {notes}");
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let names: Vec<String> = list["rooms"].as_array().unwrap().iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect();
    assert!(!names.iter().any(|n| n.contains("NOTE") || n.contains("PROVIDE")), "{names:?}");
    assert!(!names.iter().any(|n| n == "LOBBY"), "a room off every level's plan is not built: {names:?}");
    // Before a build, a room off every level's region has no level (never Level 1's).
    let mut s = job();
    draft(&mut s);
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let lobby = list["rooms"].as_array().unwrap().iter().find(|x| x["name"] == json!("LOBBY")).cloned().unwrap_or_else(|| panic!("{list}"));
    assert_eq!(lobby["level"], Value::Null, "{lobby}");
    let guest = list["rooms"].as_array().unwrap().iter().find(|x| x["name"] == json!("GUEST ROOM")).cloned().unwrap();
    assert_eq!(guest["level"], json!("Level 2"));
}

#[test]
fn a_rebuild_keeps_one_element_per_room_and_clear_removes_them() {
    let (mut s, _) = built();
    // Laid out again (forced: nothing it reads changed, Q6403).
    let r = s.execute("model.build", &json!({"force": true})).unwrap();
    assert_eq!(r["rooms"], json!(3), "{r}");
    let count = |s: &Session| s.doc().unwrap().model.iter().filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room")).count();
    assert_eq!(count(&s), 3);
    s.execute("model.build", &json!({"clear": true})).unwrap();
    assert_eq!(count(&s), 0);
}

#[test]
fn hostile_room_tags_never_panic() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["", "(1)", "1. NOTE", "\u{0}\u{7f}", &"X".repeat(5000)], &["0000000", "A'-0\"", "ROOM ROOM ROOM ROOM ROOM ROOM"]);
    // A sliver and a degenerate room.
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    rect(&mut s, 600.0, 0.0, 600.001, 1e6);
    draft(&mut s);
    let r = s.execute("model.build", &json!({})).unwrap();
    assert!(r["rooms"].as_u64().is_some_and(|n| n <= 2), "{r}");
    s.execute("bim.bom", &json!({"group_by": "level"})).unwrap();
    s.execute("rooms.list", &json!({})).unwrap();
}

/// A room's tag drawn inside its own box (a tag box or a piece of furniture on the wall layer):
/// the box is no room; the room is traced again on the built walls, at its full size, and keeps
/// its name and number.
#[test]
fn a_tag_in_a_box_is_traced_again_on_the_built_walls() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["OFFICE", "101"], &[]);
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    rect(&mut s, 320.0, 150.0, 390.0, 240.0);
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    text(&mut s, [330.0, 220.0], "STORAGE");
    text(&mut s, [330.0, 190.0], "102");
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(r["rooms"], json!(2), "{r}");
    assert!(r["notes"].to_string().contains("traced again on the built walls"), "{r}");
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let storage = rooms.iter().find(|x| x["number"] == json!("102")).unwrap_or_else(|| panic!("{list}"));
    assert_eq!(storage["name"], json!("Storage"), "{list}");
    let area = storage["areaSqFt"].as_f64().unwrap();
    assert!(area > 0.9 * 232.0 * 348.0 / 144.0, "the room, not the box: {area}");
}

#[test]
fn a_room_element_holds_its_properties_once_and_keeps_user_edits_through_a_rebuild() {
    let (mut s, _) = built();
    // bim.props: each room element is a room object with its name, number, area and ceiling.
    let found = s.execute("bim.props.find", &json!({"kind": "room", "where": {"number": "101"}})).unwrap();
    assert_eq!(found["count"], json!(1), "{found}");
    let h = found["handles"][0].as_str().unwrap().to_string();
    let g = s.execute("bim.props.get", &json!({"handle": h})).unwrap();
    let props = g["elements"][0]["props"].clone();
    let props = if props.is_null() { g["props"].clone() } else { props };
    assert_eq!(props["name"]["value"], json!("Office"), "{g}");
    assert_eq!(props["level"]["value"], json!("Level 1"), "{g}");
    assert_eq!(props["area"]["unit"], json!("sf"), "{g}");
    assert!((props["area"]["value"].as_f64().unwrap() - 232.0 * 348.0 / 144.0).abs() < 1.0, "{g}");
    assert_eq!(props["ceiling_height"]["value"].as_f64(), Some(9.0), "{g}");
    // rooms.build's volumes are the rooms' 3D views: still three rooms, not six.
    let built = s.execute("rooms.build", &json!({})).unwrap();
    assert_eq!(built["built"], json!(3), "{built}");
    let all = s.execute("bim.props.find", &json!({"kind": "room"})).unwrap();
    assert_eq!(all["count"], json!(3), "{all}");
    // A person's edit stays on the room when the model is built again from the prints.
    s.execute("bim.props.set", &json!({"handle": h, "props": {"floor_finish": "VCT-1"}})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let again = s.execute("bim.props.find", &json!({"kind": "room", "where": {"floor_finish": "VCT-1"}})).unwrap();
    assert_eq!(again["count"], json!(1), "{again}");
    let h2 = again["handles"][0].as_str().unwrap().to_string();
    assert_ne!(h2, h, "the rebuild made a new element");
    let g2 = s.execute("bim.props.get", &json!({"handle": h2})).unwrap();
    assert!(g2.to_string().contains("\"user\""), "{g2}");
    assert!(g2.to_string().contains("\"101\""), "{g2}");
}

/// A room the architectural plan doesn't label (another trade's plan tags it): its spec room
/// carries where the tag is, and the build traces and numbers the room from there. A name label
/// elsewhere on the plan never claims it.
#[test]
fn a_room_only_another_trade_tags_is_traced_from_its_tag() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["STORAGE", "101"], &[]);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels, "stack": true})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([
        {"name": "STORAGE", "number": "101"},
        {"name": "STORAGE", "number": "102", "at": [340.0, 200.0]}
    ]);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let get = |n: &str| rooms.iter().find(|x| x["number"] == json!(n)).unwrap_or_else(|| panic!("room {n}: {list}"));
    // The east room, traced from the other trade's tag; the west one from its own labels.
    assert!(get("102")["at"][0].as_f64().unwrap() > 240.0, "{list}");
    assert!(get("101")["at"][0].as_f64().unwrap() < 240.0, "{list}");
    assert_eq!(rooms.len(), 2, "{list}");
}

/// Q6854: a room the floor plan doesn't label, named only on another plan of its level (its spec
/// room has a name, no number and where that plan's name puts it on the floor plan): the build
/// traces it from its name put there, and names it so.
#[test]
fn a_room_named_only_on_another_plan_of_its_level_is_traced_from_its_name_put_there() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["STORAGE", "101"], &[]);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels, "stack": true})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "STORAGE", "number": "101"}, {"name": "PRODUCTION", "at": [340.0, 200.0]}]);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let production = rooms.iter().find(|x| x["name"] == json!("PRODUCTION")).unwrap_or_else(|| panic!("{list}"));
    assert!(production["at"][0].as_f64().unwrap() > 240.0, "{list}");
    let want = 232.0 * 348.0 / 144.0;
    assert!((production["areaSqFt"].as_f64().unwrap() - want).abs() < 0.05 * want, "{list}");
    assert_eq!(rooms.len(), 2, "{list}");
}

/// Q6854: a plan that names its rooms with no numbers (`rooms.list` `unnumbered_names`): a name
/// with no room word is a room's when it traces one, and an equipment mark under it (`EQ15`)
/// numbers no room. Read as a floor plan's names, the same name needs a number.
#[test]
fn a_plan_naming_its_rooms_with_no_numbers_reads_them_with_unnumbered_names() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["PRODUCTION"], &["COOLER", "EQ15"]);
    let region = json!([[-100.0, -100.0, 600.0, 500.0]]);
    let plain = s.execute("rooms.list", &json!({"outline": false, "regions": region})).unwrap();
    assert!(!plain["rooms"].as_array().unwrap().iter().any(|r| r["name"] == json!("PRODUCTION")), "{plain}");
    let unnumbered = s.execute("rooms.list", &json!({"outline": false, "regions": region, "unnumbered_names": true})).unwrap();
    let rooms = unnumbered["rooms"].as_array().unwrap();
    for name in ["PRODUCTION", "COOLER"] {
        let r = rooms.iter().find(|r| r["name"] == json!(name)).unwrap_or_else(|| panic!("{name}: {unnumbered}"));
        assert!(r["number"].as_str().is_none_or(|n| n.is_empty()), "{unnumbered}");
    }
    assert_eq!(rooms.len(), 2, "{unnumbered}");
}

/// A corridor, stair or hoistway of the spec's circulation (traced before the rooms) is the room
/// its traced floor is: lines across it don't cut it, it keeps its number even when its number
/// tag sits on a piece of it past a wall line (no "Room 100" there), and a stair's DN is no room.
#[test]
fn a_corridor_of_the_circulation_is_its_floors_room_whatever_lines_cross_it() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["STORAGE", "101"], &[]);
    // Across the east room: lines on the wall layer; the corridor traced west of the one at 330.
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    line(&mut s, [330.0, 6.0], [330.0, 354.0]);
    line(&mut s, [242.0, 120.0], [330.0, 120.0]);
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    text(&mut s, [280.0, 200.0], "CORRIDOR");
    text(&mut s, [400.0, 150.0], "100");
    text(&mut s, [420.0, 60.0], "DN");
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels, "stack": true})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "STORAGE", "number": "101"}, {"name": "CORRIDOR", "number": "100"}]);
    spec["circulation"] =
        json!([{"kind": "corridor", "level": "Level 1", "name": "CORRIDOR", "at": [280.0, 200.0], "rects": [[[242.0, 6.0], [330.0, 354.0]]]}]);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let corridor = rooms.iter().find(|x| x["number"] == json!("100")).unwrap_or_else(|| panic!("{list}"));
    assert_eq!(corridor["name"], json!("CORRIDOR"), "{list}");
    let want = 88.0 * 348.0 / 144.0;
    assert!((corridor["areaSqFt"].as_f64().unwrap() - want).abs() < 0.01 * want, "{list}");
    // The storage room, and nothing traced from DN or the corridor's number tag past the line.
    assert!(rooms.iter().any(|x| x["number"] == json!("101")), "{list}");
    assert_eq!(rooms.len(), 2, "{list}");
}

/// Rooms as a guided job's rooms stage hands them on (no level, no place): the second floor's
/// SINGLE Q ADA 220, and the first floor's 118 known only by its number. The first floor's room
/// printed SINGLE Q ADA 118 is 118: the other floor's room of that name doesn't take it.
#[test]
fn a_unit_type_name_on_two_floors_takes_no_number_from_the_other_floor() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["SINGLE Q ADA", "118"], &[]);
    floor(&mut s, 0.0, 2000.0, 1.0, &["SINGLE Q ADA", "220"], &[]);
    draft(&mut s);
    let mut sp: Value = serde_json::from_str(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    sp["rooms"] = json!([{"name": "", "number": "118"}, {"name": "SINGLE Q ADA", "number": "220"}]);
    s.doc_mut().unwrap().building_spec = Some(sp.to_string()).into();
    s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let on = |level: &str| -> Vec<String> {
        list["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["level"] == json!(level))
            .filter_map(|r| r["number"].as_str().map(str::to_string))
            .collect()
    };
    assert_eq!(on("Level 1"), vec!["118".to_string()], "{list}");
    assert_eq!(on("Level 2"), vec!["220".to_string()], "{list}");
}

/// A 40' × 30' floor (inches) whose south side is storefront: a 3" frame drawn as two thin lines,
/// broken into lites by a 2" mullion slot each (the mullion a small box in the slot), and a
/// corner post at each end that the 6" side walls and the frame stop short of. A 4" partition
/// with a door parts it into two rooms; each room's tag sits in a tag box, so the room is traced
/// on the built walls (Q6297).
fn storefront_floor(s: &mut Session) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    // North wall, and the side walls down to 12" above the storefront's line.
    for y in [354.0, 360.0] {
        line(s, [0.0, y], [480.0, y]);
    }
    for x in [0.0, 6.0, 474.0, 480.0] {
        line(s, [x, 12.0], [x, if x == 0.0 || x == 480.0 { 360.0 } else { 354.0 }]);
    }
    // The partition, with a 3' door between the rooms (its leaf drawn standing open).
    for x in [238.0, 242.0] {
        line(s, [x, 4.0], [x, 150.0]);
        line(s, [x, 186.0], [x, 354.0]);
    }
    s.execute("arc", &json!({"center": [240.0, 150.0], "radius": 36.0, "start": 0.0, "end": 90.0})).unwrap();
    // Corner posts, apart from the walls and the frame.
    rect(s, 0.5, 0.5, 5.5, 5.5);
    rect(s, 474.5, 0.5, 479.5, 5.5);
    // The frame from 8" to 472": twelve lites, eleven 2" mullion slots.
    let (start, end, slot, lites) = (8.0, 472.0, 2.0, 12usize);
    let lite = (end - start - slot * (lites - 1) as f64) / lites as f64;
    for i in 0..lites {
        let x0 = start + i as f64 * (lite + slot);
        for y in [1.0, 4.0] {
            line(s, [x0, y], [x0 + lite, y]);
        }
        if i + 1 < lites {
            rect(s, x0 + lite + 0.25, 1.5, x0 + lite + slot - 0.25, 3.5);
        }
    }
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    for (x, name, number) in [(80.0, "LOUNGE", "110"), (320.0, "SHOP", "120")] {
        s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
        rect(s, x - 10.0, 150.0, x + 60.0, 240.0);
        s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
        text(s, [x, 220.0], name);
        text(s, [x, 190.0], number);
    }
}

/// Q6297: a room bounded by storefront glazing (thin parallel lines between wall ends, mullion
/// slots, corner posts) closes like one bounded by walls, and a door closes its opening: both
/// rooms are built, each at its own full size.
#[test]
fn a_room_bounded_by_storefront_glazing_closes_like_a_walled_room() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    storefront_floor(&mut s);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert!(!r["notes"].to_string().contains("not inside built walls"), "{r}");
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    for number in ["110", "120"] {
        let room = rooms.iter().find(|x| x["number"] == json!(number)).unwrap_or_else(|| panic!("room {number}: {list}"));
        let area = room["areaSqFt"].as_f64().unwrap();
        // Each room about 19'-9" × 28'-11": the room, not its tag box.
        assert!(area > 0.85 * 232.0 * 348.0 / 144.0 && area < 1.1 * 238.0 * 354.0 / 144.0, "room {number}: {area} sf: {list}");
    }
}

/// A 40' × 30' floor (inches), walls all round, a partition from the north wall that stops 4'
/// short of the south wall (an open passage, no door, no wall across), a room each side, each
/// tag in a tag box (traced on the built walls).
fn open_passage_floor(s: &mut Session) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    for (a, b) in [([0.0, 0.0], [480.0, 0.0]), ([6.0, 6.0], [474.0, 6.0]), ([0.0, 360.0], [480.0, 360.0]), ([6.0, 354.0], [474.0, 354.0])] {
        line(s, a, b);
    }
    for (a, b) in [([0.0, 0.0], [0.0, 360.0]), ([6.0, 6.0], [6.0, 354.0]), ([480.0, 0.0], [480.0, 360.0]), ([474.0, 6.0], [474.0, 354.0])] {
        line(s, a, b);
    }
    for x in [237.0, 243.0] {
        line(s, [x, 54.0], [x, 354.0]);
    }
    line(s, [237.0, 54.0], [243.0, 54.0]);
    for (x, name, number) in [(80.0, "READING", "130"), (320.0, "GAMES", "140")] {
        rect(s, x - 10.0, 150.0, x + 60.0, 240.0);
        s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
        text(s, [x, 220.0], name);
        text(s, [x, 190.0], number);
        s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    }
}

/// Q6297: two rooms joined by an open passage (a partition stopping short, no door) are each
/// built, each closed where its walls' lines end (a room separation line across the passage),
/// not one room over both nor none.
#[test]
fn rooms_joined_by_an_open_passage_end_where_their_walls_end() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    open_passage_floor(&mut s);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    for number in ["130", "140"] {
        let room = rooms.iter().find(|x| x["number"] == json!(number)).unwrap_or_else(|| panic!("room {number}: {list} {r}"));
        let area = room["areaSqFt"].as_f64().unwrap();
        // Each about 19'-5" × 29': its own half, not the whole floor.
        assert!(area > 0.85 * 231.0 * 348.0 / 144.0 && area < 1.1 * 237.0 * 348.0 / 144.0, "room {number}: {area} sf: {list}");
    }
}

/// A 60' × 30' floor (inches) whose north side steps in 6' round a storefront 18' wide (a canopy
/// over the entry, open to the north, x 240–456, y 288–360), its storefront wall with a 3'-6"
/// door gap; a corridor along the south behind a 4" partition with a door; the rest one room.
fn canopy_notch_floor(s: &mut Session) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    let outer = [[0.0, 0.0], [720.0, 0.0], [720.0, 360.0], [456.0, 360.0], [456.0, 288.0], [240.0, 288.0], [240.0, 360.0], [0.0, 360.0]];
    let inner = [[6.0, 6.0], [714.0, 6.0], [714.0, 354.0], [462.0, 354.0], [462.0, 282.0], [234.0, 282.0], [234.0, 354.0], [6.0, 354.0]];
    for ring in [outer, inner] {
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            // The storefront's door gap, x 324–366.
            if a[1] == b[1] && (a[1] == 288.0 || a[1] == 282.0) {
                line(s, a, [366.0, a[1]]);
                line(s, [324.0, a[1]], b);
            } else {
                line(s, a, b);
            }
        }
    }
    // The corridor's partition at y 96–100, a 3' door at x 600–636.
    for y in [96.0, 100.0] {
        line(s, [6.0, y], [600.0, y]);
        line(s, [636.0, y], [714.0, y]);
    }
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    text(s, [300.0, 50.0], "CORRIDOR");
    text(s, [100.0, 200.0], "CAFE");
    text(s, [100.0, 170.0], "190");
}

/// Q6342: a room traced on its storey's floor stops at the storefront: the canopy notch outside
/// it (open to the outside, taken into the building's shell, floor no label traced) is not the
/// room's, though it lies behind the room's own door.
#[test]
fn a_room_stops_at_its_storefront_not_at_the_canopy_outside_it() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    canopy_notch_floor(&mut s);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels, "stack": true})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "CAFE", "number": "190"}, {"name": "CORRIDOR", "number": "100"}]);
    spec["circulation"] =
        json!([{"kind": "corridor", "level": "Level 1", "name": "CORRIDOR", "at": [300.0, 50.0], "rects": [[[6.0, 6.0], [714.0, 96.0]]]}]);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": true})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let room = rooms.iter().find(|x| x["number"] == json!("190")).unwrap_or_else(|| panic!("{list} {r}"));
    // Inside its walls: 59' × 15'-2" north of the corridor, and the 19' and 21' wings each side of
    // the notch, 6' deep; the notch (18' × 6', 108 sf) not.
    let want = (708.0 * 182.0 + 228.0 * 72.0 + 252.0 * 72.0) / 144.0;
    let area = room["areaSqFt"].as_f64().unwrap();
    assert!(area > 0.9 * want && area < want + 30.0, "{area} sf, not {want:.0}: {list}");
    let top = room["outline"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p[0].as_f64().is_some_and(|x| x > 250.0 && x < 446.0))
        .filter_map(|p| p[1].as_f64())
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(top < 290.0, "the room reaches y {top} over the canopy: {list}");
}

/// A small building (inches), 40' × 24', 6" outside walls with a 10' opening in the south wall
/// (x 60–180: a service opening, or a storefront whose glazing reads as no window), a 4"
/// partition at x 238–242 with a 3' door (its leaf drawn standing open) between the two rooms,
/// and a dimension string along the south side whose extension lines cross the wall. No corridor,
/// stair or hoistway: the storey has a shell and no circulation.
fn small_shell_floor(s: &mut Session) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    // South wall, both faces, broken for the opening.
    for y in [0.0, 6.0] {
        let x0 = if y == 0.0 { 0.0 } else { 6.0 };
        let x1 = if y == 0.0 { 480.0 } else { 474.0 };
        line(s, [x0, y], [60.0, y]);
        line(s, [180.0, y], [x1, y]);
    }
    line(s, [60.0, 0.0], [60.0, 6.0]);
    line(s, [180.0, 0.0], [180.0, 6.0]);
    for (a, b) in [([0.0, 288.0], [480.0, 288.0]), ([6.0, 282.0], [474.0, 282.0])] {
        line(s, a, b);
    }
    for (a, b) in [([0.0, 0.0], [0.0, 288.0]), ([6.0, 6.0], [6.0, 282.0]), ([480.0, 0.0], [480.0, 288.0]), ([474.0, 6.0], [474.0, 282.0])] {
        line(s, a, b);
    }
    // The partition with its door, x 238–242, the door y 120–156.
    for x in [238.0, 242.0] {
        line(s, [x, 6.0], [x, 120.0]);
        line(s, [x, 156.0], [x, 282.0]);
    }
    s.execute("arc", &json!({"center": [240.0, 120.0], "radius": 36.0, "start": 0.0, "end": 90.0})).unwrap();
    line(s, [240.0, 120.0], [276.0, 120.0]);
    // A dimension string 3' south of the building, its extension lines up across the wall.
    s.execute("layer.new", &json!({"name": "A-ANNO-DIMS", "current": true})).unwrap();
    line(s, [0.0, -36.0], [480.0, -36.0]);
    for x in [0.0, 60.0, 180.0, 240.0, 480.0] {
        line(s, [x, -42.0], [x, 12.0]);
    }
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    for (x, name, number) in [(80.0, "SERVICE", "100"), (330.0, "OFFICE", "101")] {
        text(s, [x, 180.0], name);
        text(s, [x, 150.0], number);
    }
}

/// Q6413: a small building with no corridor, stair or hoistway still traces its rooms on its
/// floor, inside its shell, doors shut: a room open to the outside through an opening its walls
/// leave in the outside wall is built at its size inside the walls (not dropped as a tag "not
/// inside built walls", nor traced round its tag through the opening).
#[test]
fn a_small_buildings_rooms_are_traced_on_its_floor_without_circulation() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    small_shell_floor(&mut s);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "SERVICE", "number": "100"}, {"name": "OFFICE", "number": "101"}]);
    // The guided job keeps the storey's shell (its walls close round the building); no
    // circulation is traced on it.
    spec["shells"] = json!({"Level 1": [[0.0, 0.0, 480.0, 288.0]]});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    // Each room inside its walls: 19'-4" × 23' west, 19'-4" × 23' east (the door's opening and
    // the outside opening shut at their walls' faces, give or take the wall's depth).
    for number in ["100", "101"] {
        let room = rooms.iter().find(|x| x["number"] == json!(number)).unwrap_or_else(|| panic!("room {number}: {list} {r}"));
        let area = room["areaSqFt"].as_f64().unwrap();
        let want = 232.0 * 276.0 / 144.0;
        assert!(area > 0.9 * want && area < 1.1 * want, "room {number}: {area} sf, not about {want:.0}: {list}");
    }
    assert_eq!(rooms.len(), 2, "{list}");
    assert!(!r["notes"].to_string().contains("not inside built walls"), "{r}");
}

/// A 60' × 30' floor (inches), 6" outside walls; a 4" partition from the north wall at x 360
/// that stops 24' short of the south wall (a 5' stub): the two rooms either side of it are open
/// to each other wider than the stub's line runs on to close, each tagged with its name and
/// number. No corridor, stair or hoistway.
fn open_plan_floor(s: &mut Session) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    rect(s, 0.0, 0.0, 720.0, 360.0);
    rect(s, 6.0, 6.0, 714.0, 354.0);
    line(s, [358.0, 294.0], [358.0, 354.0]);
    line(s, [362.0, 294.0], [362.0, 354.0]);
    line(s, [358.0, 294.0], [362.0, 294.0]);
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    for (x, name, number) in [(100.0, "DINING", "110"), (600.0, "SERVERY", "120")] {
        text(s, [x, 200.0], name);
        text(s, [x, 170.0], number);
    }
    // The dining room's printed area under its tag, and a number no room of the spec has (a
    // keynote's) in the servery.
    text(s, [100.0, 140.0], "870 SF");
    text(s, [600.0, 80.0], "130");
}

/// Q6708: two numbered rooms open to each other (no door, no wall across, no wall line that
/// closes the opening) trace as one floor. Each is built on its own part of it, divided between
/// their tags, named by the label on its part, with its basis: not one room over both with the
/// other's number left without a room (and later laid on a box round its tag). A stray number
/// divides nothing. The area printed in a room is kept beside its traced one.
#[test]
fn rooms_open_to_each_other_share_out_the_floor_between_their_tags() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    open_plan_floor(&mut s);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "DINING", "number": "110"}, {"name": "SERVERY", "number": "120"}]);
    spec["shells"] = json!({"Level 1": [[0.0, 0.0, 720.0, 360.0]]});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    // The floor inside the walls: 59' × 29' less the stub; nothing narrows between the tags, so
    // each room is about half of it.
    let floor = 708.0 * 348.0 / 144.0;
    let mut total = 0.0;
    for (number, name) in [("110", "DINING"), ("120", "SERVERY")] {
        let room = rooms.iter().find(|x| x["number"] == json!(number)).unwrap_or_else(|| panic!("room {number}: {list} {r}"));
        assert_eq!(room["name"], json!(name), "{list}");
        let area = room["areaSqFt"].as_f64().unwrap();
        assert!(area > 0.4 * floor && area < 0.6 * floor, "room {number}: {area} sf of the {floor:.0} sf floor: {list}");
        total += area;
    }
    assert!(total > 0.97 * floor && total <= floor + 1.0, "the rooms cover {total} of {floor:.0} sf: {list}");
    assert_eq!(rooms.len(), 2, "{list}");
    assert!(r["notes"].to_string().contains("divided from the floor they share"), "{r}");
    // The room made by dividing says how: derived, the floor divided between the tags.
    let d = s.doc().unwrap();
    let tags: Vec<Vec<String>> = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room"))
        .map(|e| e.common.xdata.iter().map(|t| t.value.clone()).collect())
        .collect();
    let derived: Vec<&Vec<String>> = tags.iter().filter(|x| x.iter().any(|t| t == "status:derived")).collect();
    assert_eq!(derived.len(), 1, "{tags:?}");
    assert!(derived.iter().all(|x| x.iter().any(|t| t.starts_with("basis:") && t.contains("narrowest place between their tags"))), "{tags:?}");
    assert!(derived.iter().all(|x| x.iter().any(|t| t == "number:120")), "the room divided off is the second number's: {tags:?}");
    let printed: Vec<String> = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room"))
        .flat_map(|e| e.common.xdata.iter().filter(|t| t.value.starts_with("printed_area_sf:")).map(|t| t.value.clone()).collect::<Vec<_>>())
        .collect();
    assert_eq!(printed, ["printed_area_sf:870.00"], "the dining room's printed area");
}

/// A 60' × 30' building (inches, its walls on A-WALL) with DINING 110 inside, and east of it a
/// patio 30' × 20', PATIO 130, its label off the building's shell: outlined by a dashed line (9"
/// dashes) on an annotation layer, a grid line each way run across it and the plan, and a
/// dimension string under it whose middle extension line runs up through it.
fn patio_plan(s: &mut Session) {
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    s.execute("layer.new", &json!({"name": "A-ANNO"})).unwrap();
    rect(s, 0.0, 0.0, 720.0, 360.0);
    rect(s, 6.0, 6.0, 714.0, 354.0);
    s.execute("layer.current", &json!({"name": "A-ANNO"})).unwrap();
    let dashed = |s: &mut Session, a: [f64; 2], b: [f64; 2]| {
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let mut t = 0.0;
        while t < len {
            let e = (t + 9.0).min(len);
            line(s, [a[0] + u[0] * t, a[1] + u[1] * t], [a[0] + u[0] * e, a[1] + u[1] * e]);
            t += 13.5;
        }
    };
    dashed(s, [720.0, 0.0], [1080.0, 0.0]);
    dashed(s, [1080.0, 0.0], [1080.0, 240.0]);
    dashed(s, [720.0, 240.0], [1080.0, 240.0]);
    // Grid lines across the plan (a reference line is no edge).
    line(s, [900.0, -200.0], [900.0, 560.0]);
    line(s, [-200.0, 120.0], [1300.0, 120.0]);
    // A dimension string under the patio, its middle extension line up into it.
    line(s, [720.0, -60.0], [810.0, -60.0]);
    line(s, [810.0, -60.0], [1080.0, -60.0]);
    text(s, [750.0, -54.0], "7'-6\"");
    text(s, [930.0, -54.0], "22'-6\"");
    line(s, [810.0, -66.0], [810.0, 200.0]);
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    text(s, [300.0, 200.0], "DINING");
    text(s, [300.0, 170.0], "110");
    text(s, [960.0, 180.0], "PATIO");
    text(s, [960.0, 160.0], "130");
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "DINING", "number": "110"}, {"name": "PATIO", "number": "130"}]);
    spec["shells"] = json!({"Level 1": [[0.0, 0.0, 720.0, 360.0]]});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
}

/// The model's room elements' tags (xdata values) whose number is `number`.
fn room_tags(s: &Session, number: &str) -> Vec<String> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room"))
        .map(|e| e.common.xdata.iter().map(|t| t.value.clone()).collect::<Vec<_>>())
        .find(|x| x.iter().any(|t| *t == format!("number:{number}")))
        .unwrap_or_default()
}

/// Q6855: a patio's label stands outside the building's shell. Its room is bounded by its drawn
/// edge (here a dashed outline on an annotation layer) and the building's face it touches: not by
/// the grid lines or a dimension's extension line run across it, and never by the plan's border.
#[test]
fn a_patio_is_traced_to_its_drawn_outline_and_the_building_face() {
    let mut s = Session::new();
    patio_plan(&mut s);
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let patio = rooms.iter().find(|x| x["number"] == json!("130")).unwrap_or_else(|| panic!("no patio: {list} {r}"));
    assert_eq!(patio["name"], json!("PATIO"), "{list}");
    let area = patio["areaSqFt"].as_f64().unwrap();
    assert!((area - 600.0).abs() <= 0.05 * 600.0, "the patio is 30' x 20' = 600 sf, traced {area} sf: {list}");
    // Drawn, not derived.
    assert!(!room_tags(&s, "130").iter().any(|t| t == "status:derived"), "{:?}", room_tags(&s, "130"));
    // The room inside is untouched.
    let dining = rooms.iter().find(|x| x["number"] == json!("110")).unwrap_or_else(|| panic!("{list}"));
    let inside = 708.0 * 348.0 / 144.0;
    assert!((dining["areaSqFt"].as_f64().unwrap() - inside).abs() <= 0.03 * inside, "{list}");
}

/// Grid lines A (x 0), B (720), C (1200) bubbled below and 1 (y 0), 2 (360) bubbled at the left,
/// drawn at `o` (inches): the plan's and the partial plan's.
fn patio_grids(s: &mut Session, o: [f64; 2]) {
    let p = |x: f64, y: f64| [o[0] + x, o[1] + y];
    for (x, label) in [(0.0, "A"), (720.0, "B"), (1200.0, "C")] {
        line(s, p(x, -150.0 + 18.0), p(x, 450.0));
        s.execute("circle", &json!({"center": p(x, -150.0), "radius": 18.0})).unwrap();
        text(s, p(x - 3.0, -153.0), label);
    }
    for (y, label) in [(0.0, "1"), (360.0, "2")] {
        line(s, p(-150.0 + 18.0, y), p(1300.0, y));
        s.execute("circle", &json!({"center": p(-150.0, y), "radius": 18.0})).unwrap();
        text(s, p(-153.0, y - 3.0), label);
    }
}

/// A 60' × 30' building (inches) with DINING 110 inside, and east of it a patio's label, PATIO
/// 130, off the shell: the floor plan (sheet A-101) draws nothing round the patio. With `partial`,
/// a partial plan of the same level on a sheet of its own (A-102, 3000" east of the plan) draws the
/// building's face, the same grids and label, and the patio's slab edge 25' × 20' (dashed, 9"
/// dashes) from 2'-6" to 22'-6" up the building's east face.
fn patio_on_partial_plan(s: &mut Session, partial: bool) {
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    s.execute("layer.new", &json!({"name": "A-ANNO"})).unwrap();
    s.execute("layer.new", &json!({"name": "S-GRID"})).unwrap();
    rect(s, 0.0, 0.0, 720.0, 360.0);
    rect(s, 6.0, 6.0, 714.0, 354.0);
    let partial_at = [3000.0, 0.0];
    if partial {
        line(s, [partial_at[0] + 720.0, -6.0], [partial_at[0] + 720.0, 366.0]);
        line(s, [partial_at[0] + 714.0, -6.0], [partial_at[0] + 714.0, 366.0]);
        s.execute("layer.current", &json!({"name": "A-ANNO"})).unwrap();
        let dashed = |s: &mut Session, a: [f64; 2], b: [f64; 2]| {
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let mut t = 0.0;
            while t < len {
                let e = (t + 9.0).min(len);
                line(s, [a[0] + u[0] * t, a[1] + u[1] * t], [a[0] + u[0] * e, a[1] + u[1] * e]);
                t += 13.5;
            }
        };
        let q = |x: f64, y: f64| [partial_at[0] + x, partial_at[1] + y];
        dashed(s, q(720.0, 30.0), q(1020.0, 30.0));
        dashed(s, q(1020.0, 30.0), q(1020.0, 270.0));
        dashed(s, q(720.0, 270.0), q(1020.0, 270.0));
    }
    s.execute("layer.current", &json!({"name": "S-GRID"})).unwrap();
    patio_grids(s, [0.0, 0.0]);
    if partial {
        patio_grids(s, partial_at);
    }
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    text(s, [300.0, 200.0], "DINING");
    text(s, [300.0, 170.0], "110");
    text(s, [860.0, 160.0], "PATIO");
    text(s, [860.0, 140.0], "130");
    if partial {
        text(s, [partial_at[0] + 860.0, 160.0], "PATIO");
        text(s, [partial_at[0] + 860.0, 140.0], "130");
    }
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "DINING", "number": "110"}, {"name": "PATIO", "number": "130"}]);
    spec["shells"] = json!({"Level 1": [[0.0, 0.0, 720.0, 360.0]]});
    spec["sheets"] = json!([
        {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": L1},
        {"number": "A-102", "discipline": "A", "level": "Level 1", "rect": [2800.0, -200.0, 5400.0, 1200.0]}
    ]);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
}

/// Q6855: a patio's label stands off the building on the floor plan, which draws no slab edge,
/// railing or fence round it; a partial plan of the same level on another sheet (a patio plan)
/// draws its slab edge. That plan, put onto the floor plan by the grid lines both show where it
/// letters the same label, bounds the patio: 25' × 20' = 500 sf beside the building's face.
/// Without it the patio is no room (never the floor plan's border).
#[test]
fn a_patio_the_plan_draws_no_edge_round_is_traced_on_its_partial_plan() {
    let mut s = Session::new();
    patio_on_partial_plan(&mut s, true);
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let patio = rooms.iter().find(|x| x["number"] == json!("130")).unwrap_or_else(|| panic!("no patio: {list} {r}"));
    let area = patio["areaSqFt"].as_f64().unwrap();
    assert!((area - 500.0).abs() <= 0.05 * 500.0, "the patio is 25' x 20' = 500 sf, traced {area} sf: {list}");
    assert!(room_tags(&s, "130").iter().any(|t| t == "space:exterior"), "{:?}", room_tags(&s, "130"));
    let dining = rooms.iter().find(|x| x["number"] == json!("110")).unwrap_or_else(|| panic!("{list}"));
    let inside = 708.0 * 348.0 / 144.0;
    assert!((dining["areaSqFt"].as_f64().unwrap() - inside).abs() <= 0.03 * inside, "{list}");

    let mut s = Session::new();
    patio_on_partial_plan(&mut s, false);
    s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    assert!(!list["rooms"].as_array().unwrap().iter().any(|x| x["number"] == json!("130")), "{list}");
}

/// Q6856: two numbered rooms in one open hall (no wall, stub or opening between them), each
/// printing its area under its tag (520 and 1,190 sq ft of the 1,711 the hall has). Nothing
/// narrows between them, so the floor is parted by a straight line where each room comes to its
/// printed area, not halfway between the tags (by distance the dining room took about 830 sq
/// ft). A hall whose second room prints no area is still divided by distance.
#[test]
fn rooms_open_to_each_other_are_parted_to_the_areas_they_print() {
    let build = |servery_area: Option<&str>| {
        let mut s = Session::new();
        s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
        s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
        rect(&mut s, 0.0, 0.0, 720.0, 360.0);
        rect(&mut s, 6.0, 6.0, 714.0, 354.0);
        s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
        for (x, name, number) in [(100.0, "DINING", "110"), (600.0, "SERVERY", "120")] {
            text(&mut s, [x, 200.0], name);
            text(&mut s, [x, 170.0], number);
        }
        text(&mut s, [100.0, 140.0], "520 SF");
        if let Some(a) = servery_area {
            text(&mut s, [600.0, 140.0], a);
        }
        let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
        s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
        let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
        spec["rooms"] = json!([{"name": "DINING", "number": "110"}, {"name": "SERVERY", "number": "120"}]);
        spec["shells"] = json!({"Level 1": [[0.0, 0.0, 720.0, 360.0]]});
        s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
        let r = s.execute("model.build", &json!({})).unwrap();
        let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
        let area = |number: &str| {
            list["rooms"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["number"] == json!(number))
                .and_then(|x| x["areaSqFt"].as_f64())
                .unwrap_or_else(|| panic!("room {number}: {list} {r}"))
        };
        let basis: Vec<String> = s
            .doc()
            .unwrap()
            .model
            .iter()
            .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room"))
            .flat_map(|e| e.common.xdata.iter().filter(|t| t.value.starts_with("basis:")).map(|t| t.value.clone()).collect::<Vec<_>>())
            .collect();
        (area("110"), area("120"), list.clone(), basis)
    };
    let floor = 708.0 * 348.0 / 144.0;
    let (dining, servery, list, basis) = build(Some("1,190 SF"));
    assert!(basis.iter().any(|b| b.contains("divided to the areas printed in their tags")), "{basis:?}");
    assert!((dining + servery - floor).abs() <= 0.03 * floor, "the rooms cover {dining} + {servery} of {floor:.0} sf: {list}");
    for (got, printed) in [(dining, 520.0), (servery, 1190.0)] {
        let want = printed / 1710.0 * floor;
        assert!((got - want).abs() <= 0.075 * want, "{got} sf, its printed share {want:.0} sf: {list}");
    }
    // The servery prints no area: by distance, about half each.
    let (dining, servery, list, basis) = build(None);
    assert!(basis.iter().all(|b| !b.contains("areas printed")), "{basis:?}");
    assert!((dining - servery).abs() <= 0.1 * floor, "{dining} / {servery}: {list}");
}

/// Q6365: linework read as letters on a print (`JL TL YL KJ`, `Kkkkkkkk`) is no room's name. Read
/// first in its room, it kept the room from its numbered tag's name; alone with a number, it
/// named that room. The plan's own tag names its room; a junk label names none.
#[test]
fn linework_read_as_letters_names_no_room() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    floor(&mut s, 0.0, 0.0, 1.0, &["JL TL YL KJ", "TAKEOUT", "102"], &["Kkkkkkkkkkkkkkkkkkkkkk", "48"]);
    draft(&mut s);
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms: Vec<(String, String)> = list["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["name"].as_str().unwrap_or("").to_string(), x["number"].as_str().unwrap_or("").to_string()))
        .collect();
    assert!(rooms.iter().any(|(n, m)| n.eq_ignore_ascii_case("takeout") && m == "102"), "the tag names its room: {rooms:?} {r}");
    assert!(!rooms.iter().any(|(n, _)| n.to_ascii_uppercase().contains("YL") || n.to_ascii_uppercase().contains("KKK")), "{rooms:?}");
}

/// A 60' × 30' building (inches), 6" outside walls, no corridor, stair or hoistway. KITCHEN 1230
/// west of a 4" partition at x 398–402 with a 3'-6" open passage (y 60–102, no door) that the
/// floor trace closes as a door gap. East of it a work area and back corridor no label names
/// (x 402–714, y 6–198), the back door (3', y 60–96) in its east wall, its leaf drawn open, and
/// north of a 4" partition (its 3' door at x 420–456) WALK-IN 1240. `marks`: the door marks
/// written by the back door, smaller than the room tags.
fn back_of_house_floor(s: &mut Session, marks: &[&str]) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    for (a, b) in [([0.0, 0.0], [720.0, 0.0]), ([6.0, 6.0], [714.0, 6.0]), ([0.0, 360.0], [720.0, 360.0]), ([6.0, 354.0], [714.0, 354.0])] {
        line(s, a, b);
    }
    line(s, [0.0, 0.0], [0.0, 360.0]);
    line(s, [6.0, 6.0], [6.0, 354.0]);
    // The east wall, broken for the back door.
    for x in [714.0, 720.0] {
        let y0 = if x == 720.0 { 0.0 } else { 6.0 };
        let y1 = if x == 720.0 { 360.0 } else { 354.0 };
        line(s, [x, y0], [x, 60.0]);
        line(s, [x, 96.0], [x, y1]);
    }
    line(s, [714.0, 60.0], [720.0, 60.0]);
    line(s, [714.0, 96.0], [720.0, 96.0]);
    s.execute("arc", &json!({"center": [714.0, 96.0], "radius": 36.0, "start": 180.0, "end": 270.0})).unwrap();
    line(s, [714.0, 96.0], [678.0, 96.0]);
    // The kitchen's partition with its open passage.
    for x in [398.0, 402.0] {
        line(s, [x, 6.0], [x, 60.0]);
        line(s, [x, 102.0], [x, 354.0]);
    }
    line(s, [398.0, 60.0], [402.0, 60.0]);
    line(s, [398.0, 102.0], [402.0, 102.0]);
    // The walk-in's partition with its door.
    for y in [198.0, 202.0] {
        line(s, [402.0, y], [420.0, y]);
        line(s, [456.0, y], [714.0, y]);
    }
    line(s, [420.0, 198.0], [420.0, 202.0]);
    line(s, [456.0, 198.0], [456.0, 202.0]);
    // One text layer for the tags and the marks (no room tag layer: every number is read).
    s.execute("layer.new", &json!({"name": "A-ANNO-TEXT", "current": true})).unwrap();
    for (x, y, name, number) in [(150.0, 200.0, "KITCHEN", "1230"), (520.0, 290.0, "WALK-IN", "1240")] {
        text(s, [x, y], name);
        text(s, [x, y - 30.0], number);
    }
    for (i, m) in marks.iter().enumerate() {
        s.execute("text", &json!({"at": [680.0, 110.0 + 12.0 * i as f64], "text": m, "height": 4})).unwrap();
    }
}

fn back_of_house_rooms(marks: &[&str]) -> (Value, Value) {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    back_of_house_floor(&mut s, marks);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 10.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "KITCHEN", "number": "1230"}, {"name": "WALK-IN", "number": "1240"}]);
    spec["shells"] = json!({"Level 1": [[0.0, 0.0, 720.0, 360.0]]});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let mut r = s.execute("model.build", &json!({})).unwrap();
    // Each room element's provenance tags, by its number.
    let d = s.doc().unwrap();
    let tags: Vec<Vec<String>> = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room"))
        .map(|e| e.common.xdata.iter().map(|t| t.value.clone()).collect())
        .collect();
    r["roomTags"] = json!(tags);
    (s.execute("rooms.list", &json!({"outline": false})).unwrap(), r)
}

fn area_of(list: &Value, number: &str) -> f64 {
    list["rooms"].as_array().unwrap().iter().find(|x| x["number"] == json!(number)).and_then(|x| x["areaSqFt"].as_f64()).unwrap_or(0.0)
}

/// Q6857: a doorless work area and back corridor no label names, open to the kitchen through a
/// passage the floor trace closes as a door gap and holding the back door numbered after the
/// kitchen (1230), is the kitchen's floor, though it also touches the walk-in through the
/// walk-in's door (two rooms round it, bigger than a bath: no other pass takes it in).
#[test]
fn a_back_corridor_holding_a_door_numbered_after_the_kitchen_is_the_kitchens() {
    let kitchen = 392.0 * 348.0 / 144.0;
    let back = 312.0 * 192.0 / 144.0;
    let walk_in = 312.0 * 152.0 / 144.0;
    for mark in ["1230", "1230A"] {
        let (list, r) = back_of_house_rooms(&[mark]);
        let area = area_of(&list, "1230");
        assert!(
            area > kitchen + 0.85 * back && area < kitchen + back + 40.0,
            "mark {mark}: kitchen {area} sf, not about {:.0}: {list} {r}",
            kitchen + back
        );
        let w = area_of(&list, "1240");
        assert!(w > 0.85 * walk_in && w < walk_in + 30.0, "the walk-in keeps its own floor: {w} sf: {list}");
        assert!(r["notes"].to_string().contains("holds a door numbered after them"), "{r}");
        // The kitchen's floor is derived there, with its basis; the walk-in's is as traced.
        let tags: Vec<Vec<String>> = serde_json::from_value(r["roomTags"].clone()).unwrap();
        let kitchen = tags.iter().find(|x| x.iter().any(|t| t == "number:1230")).unwrap_or_else(|| panic!("{tags:?}"));
        assert!(kitchen.iter().any(|t| t == "status:derived"), "{kitchen:?}");
        assert!(kitchen.iter().any(|t| t.starts_with("basis:") && t.contains(&format!("door marked {mark}"))), "{kitchen:?}");
        let walk_in = tags.iter().find(|x| x.iter().any(|t| t == "number:1240")).unwrap_or_else(|| panic!("{tags:?}"));
        assert!(!walk_in.iter().any(|t| t == "status:derived"), "{walk_in:?}");
    }
    // No mark: nothing tells whose it is; the kitchen is its own floor.
    let (list, _) = back_of_house_rooms(&[]);
    let area = area_of(&list, "1230");
    assert!(area < kitchen + 40.0, "kitchen {area} sf with no mark: {list}");
    // Marks of two rooms (a corridor serving both): neither's.
    let (list, _) = back_of_house_rooms(&["1230", "1240A"]);
    assert!(area_of(&list, "1230") < kitchen + 40.0, "{list}");
    assert!(area_of(&list, "1240") < walk_in + 30.0, "{list}");
}

/// A 40' × 20' building (inches, 6" outside walls): a dining room, a single toilet 3'-8" clear
/// between 4" partitions with a 2'-6" door gap onto the dining room, and a storage room 5'-4"
/// clear east of it. No corridor, stair or hoistway.
fn narrow_toilet_floor(s: &mut Session) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    rect(s, 0.0, 0.0, 480.0, 240.0);
    rect(s, 6.0, 6.0, 474.0, 234.0);
    for x in [358.0, 362.0] {
        line(s, [x, 6.0], [x, 96.0]);
        line(s, [x, 126.0], [x, 234.0]);
    }
    line(s, [358.0, 96.0], [362.0, 96.0]);
    line(s, [358.0, 126.0], [362.0, 126.0]);
    for x in [406.0, 410.0] {
        line(s, [x, 6.0], [x, 234.0]);
    }
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    for (at, t) in [([150.0, 140.0], "DINING"), ([150.0, 120.0], "100"), ([366.0, 170.0], "TOILET"), ([374.0, 150.0], "118")] {
        text(s, at, t);
    }
    for (at, t) in [([414.0, 170.0], "STOR"), ([426.0, 150.0], "120")] {
        text(s, at, t);
    }
}

/// Q6942: a room narrower than the door gaps' closing (a single toilet between partitions 3'-8"
/// apart) is still traced on the floor inside its walls, its door gap shut: not refused as "no
/// floor" and left out, nor merged into the room its door opens onto.
#[test]
fn a_room_narrower_than_a_doors_closing_is_traced_inside_its_walls() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    narrow_toilet_floor(&mut s);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([{"name": "DINING", "number": "100"}, {"name": "TOILET", "number": "118"}, {"name": "STOR", "number": "120"}]);
    spec["shells"] = json!({"Level 1": [[0.0, 0.0, 480.0, 240.0]]});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let area = |number: &str| {
        let room = rooms.iter().find(|x| x["number"] == json!(number)).unwrap_or_else(|| panic!("room {number}: {list} {r}"));
        room["areaSqFt"].as_f64().unwrap()
    };
    // The toilet: 3'-8" × 19'-0" inside its walls.
    let want = 44.0 * 228.0 / 144.0;
    assert!((area("118") - want).abs() < 0.25 * want, "toilet {} sf, not about {want:.0}: {list}", area("118"));
    // The dining room keeps its own floor, the toilet not in it: 29'-4" × 19'.
    let want = 352.0 * 228.0 / 144.0;
    assert!((area("100") - want).abs() < 0.1 * want, "dining {} sf, not about {want:.0}: {list}", area("100"));
    let want = 64.0 * 228.0 / 144.0;
    assert!((area("120") - want).abs() < 0.25 * want, "storage {} sf, not about {want:.0}: {list}", area("120"));
    assert_eq!(rooms.len(), 3, "{list}");
}

/// A 60' × 30' building (inches, 6" outside walls) with no partitions: an open kitchen floor
/// tagged PREP 110 (west), KITCHEN 109 (middle, its tag printed inside a counter's outline) and
/// PICKUP 108 (east). PREP's tag is drawn first.
fn open_kitchen_floor(s: &mut Session) {
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    rect(s, 0.0, 0.0, 720.0, 360.0);
    rect(s, 6.0, 6.0, 714.0, 354.0);
    // The counter round the kitchen's tag: one line, no wall's other face.
    rect(s, 330.0, 200.0, 450.0, 270.0);
    s.execute("layer.current", &json!({"name": "A-AREA-IDEN"})).unwrap();
    for (at, t) in [([100.0, 250.0], "PREP"), ([110.0, 230.0], "110"), ([360.0, 250.0], "KITCHEN"), ([370.0, 230.0], "109")] {
        text(s, at, t);
    }
    text(s, [600.0, 250.0], "PICKUP");
    text(s, [610.0, 230.0], "108");
}

/// Q6942: rooms open to each other on one floor, one of them known by a tag another trade's
/// plan puts beside its name (the spec room's `at`): each tag's room is built once with its own
/// number. The name by that tag takes its spec room (not the first spec room of another name on
/// the same floor, which left PREP 110 unbuilt and KITCHEN 109 built twice), and an outline drawn
/// round a tag out on the floor (a counter, no wall along it) is no room carved out of it.
#[test]
fn open_rooms_each_take_their_own_tags_room_and_a_counter_carves_none() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN"})).unwrap();
    open_kitchen_floor(&mut s);
    let levels = json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0, "region": L1}]);
    s.execute("bspec.draft", &json!({"store": true, "levels": levels})).unwrap();
    let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    spec["rooms"] = json!([
        {"name": "KITCHEN", "number": "109"},
        {"name": "PICKUP", "number": "108"},
        {"name": "PREP", "number": "110", "at": [110.0, 230.0]}
    ]);
    spec["shells"] = json!({"Level 1": [[0.0, 0.0, 720.0, 360.0]]});
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    let list = s.execute("rooms.list", &json!({"outline": false})).unwrap();
    let rooms = list["rooms"].as_array().unwrap();
    let floor = 708.0 * 348.0 / 144.0;
    let mut total = 0.0;
    for (number, name) in [("110", "PREP"), ("109", "KITCHEN"), ("108", "PICKUP")] {
        let of: Vec<&Value> = rooms.iter().filter(|x| x["number"] == json!(number)).collect();
        assert_eq!(of.len(), 1, "room {number} once: {list} {r}");
        assert_eq!(of[0]["name"], json!(name), "{list}");
        let area = of[0]["areaSqFt"].as_f64().unwrap();
        // Not the counter's 58 sf: a share of the open floor.
        assert!(area > 0.15 * floor, "room {number}: {area} sf of the {floor:.0} sf floor: {list}");
        total += area;
    }
    assert!(total > 0.95 * floor && total <= floor + 1.0, "the rooms cover {total} of {floor:.0} sf: {list}");
}
