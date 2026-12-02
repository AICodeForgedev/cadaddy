//! Every row of a door schedule is one door (Q6874). A door schedule drawn as text under a
//! header of four lines, its marks written from the left edge of a wide mark cell under a
//! centred `DOOR #`, gives all its rows with their sizes, and a detail callout column (`FRAME
//! DETAIL` over `HEAD`, `JAMB`, `SILL`) gives no frame. On the plan a door tag drawn as an open
//! outline that comes round to its start, or as a masking wipeout, is a tag; a room's number
//! boxed under its name, or with its name after it, is the room's, never a second door of that
//! mark. The build makes one
//! door per row at its tag, as high as its row says.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Common, EntityKind, Mesh, Space, Wipeout};
use cadaddy_engine::geom::Vec2;
use serde_json::{Value, json};

fn text(s: &mut Session, at: [f64; 2], t: &str, h: f64) {
    s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
}

fn door_rows(r: &Value) -> Vec<Value> {
    r["schedules"].as_array().unwrap().iter().filter(|x| x["kind"] == "door").flat_map(|x| x["rows"].as_array().unwrap().clone()).collect()
}

fn row<'a>(rows: &'a [Value], mark: &str) -> &'a Value {
    rows.iter().find(|r| r["mark"] == mark).unwrap_or_else(|| panic!("{mark}: {rows:?}"))
}

/// A door and frame schedule of four header lines: group headings (`PANEL`, `FRAME`,
/// `HARDWARE`) over headings centred on their cells (`DIMENSIONS` over `W`, `H`, `T`; `NO. OF`
/// over `PANELS`; `FRAME DETAIL` over `JAMB`; `FIRE` over `RATING`), the mark heading `DOOR #` on
/// the lowest line centred over a wide cell whose marks start at its left edge. `ox`, `oy`: where
/// it stands.
fn four_line_schedule(s: &mut Session, ox: f64, oy: f64) {
    let h = 4.42;
    let mut put = |x: f64, y: f64, t: &str| text(s, [ox + x, oy + y], t, h);
    put(311.0, 99.3, "DOOR AND FRAME SCHEDULE");
    for (x, t) in [(238.5, "PANEL"), (489.9, "FRAME"), (651.4, "HARDWARE")] {
        put(x, 89.5, t);
    }
    put(620.5, 84.4, "FIRE");
    for (x, t) in [(139.4, "DIMENSIONS"), (219.2, "NO. OF"), (534.5, "FRAME DETAIL"), (707.8, "NOTES")] {
        put(x, 80.6, t);
    }
    put(615.1, 77.0, "RATING");
    for (x, t) in [
        (55.3, "ROOM NAME"),
        (259.4, "TYPE"),
        (287.5, "MATERIAL"),
        (329.0, "FINISH"),
        (360.3, "GLAZING"),
        (402.5, "TYPE"),
        (431.9, "MATERIAL"),
        (475.4, "FINISH"),
        (646.1, "HARDWARE SET"),
    ] {
        put(x, 76.1, t);
    }
    put(219.0, 72.5, "PANELS");
    for (x, t) in [(10.0, "DOOR #"), (119.1, "W"), (156.0, "H"), (192.7, "T"), (511.5, "HEAD"), (546.4, "JAMB"), (585.1, "SILL")] {
        put(x, 71.7, t);
    }
    // The rows: mark, room, W, H, T, panels, door type, material, finish, glazing, frame type,
    // material, finish, head, jamb, sill details, hardware set, note.
    let rows: [(f64, [&str; 18]); 4] = [
        (
            53.7,
            [
                "100", "HALL", "3' - 0\"", "8' - 0\"", "0' - 2\"", "1", "S", "AL", "BK", "G-9", "", "AL", "BK", "5/A-901", "5/A-901", "2/A-901",
                "SET 1", "",
            ],
        ),
        (
            44.8,
            [
                "101",
                "HALL",
                "6' - 0\"",
                "8' - 0\"",
                "0' - 1 3/4\"",
                "2",
                "S / S",
                "AL",
                "BK",
                "G-9",
                "",
                "AL",
                "BK",
                "5/A-901",
                "5/A-901",
                "2/A-901",
                "SET 2",
                "",
            ],
        ),
        (
            35.8,
            ["103", "STORAGE", "3' - 0\"", "8' - 0\"", "0' - 1 3/4\"", "1", "F", "HM", "X-2", "", "1", "HM", "X-2", "", "", "2/A-901", "SET 6", ""],
        ),
        (
            26.9,
            [
                "108",
                "SERVICE",
                "3' - 0\"",
                "7' - 0\"",
                "0' - 1 3/4\"",
                "1",
                "F",
                "HM",
                "X-3",
                "",
                "1",
                "HM",
                "X-3",
                "3/A-902",
                "1/A-902",
                "",
                "SET 4",
                "3",
            ],
        ),
    ];
    let xs = [0.0, 56.0, 114.4, 150.3, 180.8, 228.2, 260.8, 298.2, 333.8, 365.8, 407.4, 441.4, 479.8, 506.1, 541.0, 578.2, 653.4, 715.4];
    for (y, cells) in rows {
        for (x, c) in xs.iter().zip(cells) {
            if !c.is_empty() {
                put(*x, y, c);
            }
        }
    }
    // A legend and notes printed beside the table are none of it.
    put(934.6, 99.5, "DOOR AND WINDOW FINISH LEGEND");
    put(890.0, 81.0, "BK");
    put(903.0, 81.0, "BLACK");
    put(930.0, 27.0, "A. VERIFY EVERY OPENING IN THE FIELD");
}

#[test]
fn a_four_line_header_over_marks_written_from_their_cells_edge_gives_every_row() {
    let mut s = Session::new();
    four_line_schedule(&mut s, 0.0, 0.0);
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let rows = door_rows(&r);
    let marks: Vec<&str> = rows.iter().map(|r| r["mark"].as_str().unwrap()).collect();
    assert_eq!(marks, ["100", "101", "103", "108"], "{r}");
    // Its size and type from the row; the detail callouts are no frame, head or sill.
    assert_eq!(row(&rows, "100"), &json!({"kind": "door", "mark": "100", "width_in": 36.0, "height_in": 96.0, "type": "S", "hardware": "SET 1"}));
    assert_eq!((row(&rows, "101")["width_in"].clone(), row(&rows, "101")["height_in"].clone()), (json!(72.0), json!(96.0)));
    assert_eq!((row(&rows, "103")["height_in"].clone(), row(&rows, "103")["type"].clone()), (json!(96.0), json!("F")));
    assert_eq!(row(&rows, "108"), &json!({"kind": "door", "mark": "108", "width_in": 36.0, "height_in": 84.0, "type": "F", "hardware": "SET 4"}));
}

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// A rounded tag box round `mark` at `at` (its text's start), 16 × 7: closed by its flag, or
/// drawn open with its last corner back on its first.
fn boxed(s: &mut Session, at: [f64; 2], mark: &str, closed: bool) {
    let (x0, y0, x1, y1) = (at[0] - 3.0, at[1] - 1.5, at[0] + 13.0, at[1] + 5.5);
    let mut vs = vec![[x0 + 1.0, y0], [x1 - 1.0, y0], [x1, y0 + 1.0], [x1, y1 - 1.0], [x1 - 1.0, y1], [x0 + 1.0, y1], [x0, y1 - 1.0], [x0, y0 + 1.0]];
    if !closed {
        vs.push([x0 + 1.0, y0]);
    }
    s.execute("pline", &json!({"vertices": vs, "closed": closed})).unwrap();
    text(s, at, mark, 4.0);
}

/// A tag drawn as a wipeout round `mark` (the mask's outline is its frame).
fn masked(s: &mut Session, at: [f64; 2], mark: &str) {
    let (x0, y0, x1, y1) = (at[0] - 3.0, at[1] - 1.5, at[0] + 13.0, at[1] + 5.5);
    let boundary = vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1), Vec2::new(x0, y0)];
    s.doc_mut().unwrap().add(&Space::Model, Common::default(), EntityKind::Wipeout(Wipeout { boundary })).unwrap();
    text(s, at, mark, 4.0);
}

/// Two rooms parted by a wall, no door drawn: the doors' tags by the walls (one boxed, one drawn
/// as an open outline, one masked), a room label with its number boxed under its name (the
/// number one of the door marks), and the door schedule.
fn plan() -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [480.0, 240.0]);
    rect(&mut s, [6.0, 6.0], [234.0, 234.0]);
    rect(&mut s, [246.0, 6.0], [474.0, 234.0]);
    layer(&mut s, "A-ANNO");
    boxed(&mut s, [252.0, 58.0], "100", true);
    boxed(&mut s, [252.0, 178.0], "103", false);
    masked(&mut s, [114.0, 224.0], "108");
    // Room 103's label in the left room, far from any wall: its number is no door tag; nor is
    // room 101's in the right room, its name after it on its line.
    text(&mut s, [92.0, 128.0], "STORAGE", 6.0);
    boxed(&mut s, [108.0, 117.0], "103", true);
    boxed(&mut s, [340.0, 120.0], "101", true);
    text(&mut s, [355.0, 120.0], "HALL", 4.0);
    layer(&mut s, "A-SCHED");
    four_line_schedule(&mut s, 700.0, 300.0);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 600, 600], "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    s
}

fn meshes(s: &Session, part: &str) -> Vec<Mesh> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some(part))
        .filter_map(|e| if let EntityKind::Mesh(m) = &e.kind { Some(m.clone()) } else { None })
        .collect()
}

fn range(m: &Mesh, axis: usize) -> (f64, f64) {
    m.vertices.iter().map(|v| [v.x, v.y, v.z][axis]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

#[test]
fn tags_drawn_open_or_masked_are_read_and_a_room_number_is_no_door_tag() {
    let mut s = plan();
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let mut tags: Vec<(String, i64)> = r["tags"]
        .as_array()
        .unwrap()
        .iter()
        // The tags naming a row (the ones that build doors).
        .filter(|t| t["row"] == true)
        .map(|t| (t["mark"].as_str().unwrap().to_string(), t["at"][1].as_f64().unwrap().round() as i64))
        .collect();
    tags.sort();
    assert_eq!(tags, [("100".to_string(), 58), ("103".to_string(), 178), ("108".to_string(), 224)], "{r}");
    // 101 is scheduled but tagged nowhere.
    assert_eq!(r["flags"]["rows_without_tag"], json!([{"kind": "door", "mark": "101"}]));
}

#[test]
fn each_tagged_row_is_built_once_as_high_as_its_row() {
    let mut s = plan();
    s.execute("schedules.read", &json!({"apply": true})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    // 100, 103 and 108 at their tags; none at room 103's label.
    assert_eq!(r["doors"], json!(3), "{r}");
    let doors = meshes(&s, "door");
    let near = |x: f64, y: f64| {
        doors
            .iter()
            .filter(|m| {
                let (xa, xb) = range(m, 0);
                let (ya, yb) = range(m, 1);
                xa - 30.0 <= x && xb + 30.0 >= x && ya - 30.0 <= y && yb + 30.0 >= y
            })
            .collect::<Vec<_>>()
    };
    let tops = |ms: &[&Mesh]| ms.iter().map(|m| range(m, 2).1.round() as i64).max();
    assert_eq!(tops(&near(240.0, 60.0)), Some(96), "100 is 8'-0\" high");
    assert_eq!(tops(&near(240.0, 180.0)), Some(96), "103 is 8'-0\" high");
    assert_eq!(tops(&near(118.0, 237.0)), Some(84), "108 is 7'-0\" high");
    assert!(near(112.0, 120.0).is_empty(), "no door at room 103's label");
}

/// Q6903: a door tag's rounded box drawn in pieces (its rounded ends as one open outline, the
/// line closing them apart) is a tag; three sides of a box left open are not, nor is a loop
/// smaller than the text over it (a glyph's strokes). Before, the pieced box was no outline: the
/// tag was lost and the door's number came from a dimension's figure beside it.
#[test]
fn a_tag_box_drawn_in_pieces_is_a_tag() {
    let mut s = Session::new();
    layer(&mut s, "A-ANNO");
    // `300`: a 22 x 7 box with rounded ends, open along its bottom, the bottom a line of its own.
    let (x0, y0) = (100.0, 100.0);
    let mut vs = vec![[x0 + 3.5, y0]];
    for i in 1..=6 {
        let a = std::f64::consts::PI * (1.5 - f64::from(i) / 6.0);
        vs.push([x0 + 3.5 + 3.5 * a.cos(), y0 + 3.5 + 3.5 * a.sin()]);
    }
    for i in 0..=6 {
        let a = std::f64::consts::PI * (0.5 - f64::from(i) / 6.0);
        vs.push([x0 + 18.5 + 3.5 * a.cos(), y0 + 3.5 + 3.5 * a.sin()]);
    }
    s.execute("pline", &json!({"vertices": vs, "closed": false})).unwrap();
    s.execute("line", &json!({"points": [[x0 + 18.5, y0], [x0 + 3.5, y0]]})).unwrap();
    text(&mut s, [x0 + 4.5, y0 + 1.2], "300", 4.5);
    // `301`: three sides of a box, open on its right.
    let (x1, y1) = (200.0, 100.0);
    s.execute("pline", &json!({"vertices": [[x1 + 22.0, y1], [x1, y1], [x1, y1 + 7.0], [x1 + 22.0, y1 + 7.0]], "closed": false})).unwrap();
    text(&mut s, [x1 + 4.5, y1 + 1.2], "301", 4.5);
    // `302` over a loop of two strokes smaller than it (an `0`'s strokes).
    let (x2, y2) = (300.0, 100.0);
    s.execute("pline", &json!({"vertices": [[x2 + 3.0, y2], [x2 + 5.0, y2], [x2 + 5.0, y2 + 4.0]], "closed": false})).unwrap();
    s.execute("pline", &json!({"vertices": [[x2 + 5.0, y2 + 4.0], [x2 + 3.0, y2 + 4.0], [x2 + 3.0, y2]], "closed": false})).unwrap();
    text(&mut s, [x2, y2], "302", 4.5);
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let mut tags: Vec<String> = r["tags"].as_array().unwrap().iter().map(|t| t["mark"].as_str().unwrap().to_string()).collect();
    tags.sort();
    assert_eq!(tags, ["300"], "{r}");
}
