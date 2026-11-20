//! Door schedules drawn as text with headings on two or three lines (Q6699): a heading stacked on
//! two lines (`DOOR` over `NO.`, `FRAME` over `TYPE`, `HARD-` over `WARE`), one centred between
//! them (`DOOR SIZE`), a mark heading centred over a lower line of headings (`SIZE` over `WIDTH`
//! and `HEIGHT`), a group heading over several columns (`DIMENSIONS` over `W` and `H`), and room
//! names written from their cell's left edge under a centred heading. Each is read into its rows.

use cadaddy_engine::Session;
use serde_json::{Value, json};

const H: f64 = 6.0;
/// A text's width at height `H` as the reader estimates it (0.6 of its height per character).
fn w(t: &str) -> f64 {
    0.6 * H * t.chars().count() as f64
}

fn text(s: &mut Session, at: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": at, "text": t, "height": H})).unwrap();
}

/// `t` centred on `cx`.
fn centred(s: &mut Session, cx: f64, y: f64, t: &str) {
    text(s, [cx - w(t) / 2.0, y], t);
}

fn door_rows(r: &Value) -> Vec<Value> {
    r["schedules"].as_array().unwrap().iter().filter(|x| x["kind"] == "door").flat_map(|x| x["rows"].as_array().unwrap().clone()).collect()
}

fn row<'a>(rows: &'a [Value], mark: &str) -> &'a Value {
    rows.iter().find(|r| r["mark"] == mark).unwrap_or_else(|| panic!("{mark}: {rows:?}"))
}

#[test]
fn a_two_line_heading_and_room_names_from_the_cells_edge_are_read() {
    let mut s = Session::new();
    text(&mut s, [100.0, 400.0], "DOOR SCHEDULE");
    // Cells: mark 0-40, room 40-140, size 140-220, door type 220-260, frame type 260-300,
    // hardware 300-340; headings centred, two lines (370 over 362), one-line ones between.
    centred(&mut s, 20.0, 370.0, "DOOR");
    centred(&mut s, 20.0, 362.0, "NO.");
    centred(&mut s, 90.0, 366.0, "ROOM NAME");
    centred(&mut s, 180.0, 366.0, "DOOR SIZE");
    centred(&mut s, 240.0, 370.0, "DOOR");
    centred(&mut s, 240.0, 362.0, "TYPE");
    centred(&mut s, 280.0, 370.0, "FRAME");
    centred(&mut s, 280.0, 362.0, "TYPE");
    centred(&mut s, 320.0, 370.0, "HARD-");
    centred(&mut s, 320.0, 362.0, "WARE");
    for (y, mark, room, size, ty, frame, hw) in [
        (345.0, "100", "CLOSET", "3'-0\" X 7'-0\"", "A", "HM", "1.0"),
        (333.0, "101", "STORAGE", "2'-8\" X 7'-0\"", "B", "WD", "2.0"),
        (321.0, "102", "OFFICE", "3'-6\" X 7'-0\"", "A", "HM", "3.0"),
    ] {
        centred(&mut s, 20.0, y, mark);
        text(&mut s, [44.0, y], room);
        centred(&mut s, 180.0, y, size);
        centred(&mut s, 240.0, y, ty);
        centred(&mut s, 280.0, y, frame);
        centred(&mut s, 320.0, y, hw);
    }
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let rows = door_rows(&r);
    assert_eq!(rows.len(), 3, "{r}");
    assert_eq!(
        row(&rows, "100"),
        &json!({"kind": "door", "mark": "100", "width_in": 36.0, "height_in": 84.0, "type": "A", "frame": "HM", "hardware": "1.0"})
    );
    assert_eq!((row(&rows, "101")["width_in"].clone(), row(&rows, "101")["frame"].clone()), (json!(32.0), json!("WD")));
    assert_eq!(row(&rows, "102")["width_in"], json!(42.0));
}

#[test]
fn a_mark_heading_centred_over_a_lower_line_of_headings_is_read() {
    let mut s = Session::new();
    centred(&mut s, 150.0, 400.0, "DOOR SCHEDULE");
    // `#` centred on the header's two lines; SIZE over WIDTH and HEIGHT; HARDWARE centred too.
    centred(&mut s, 10.0, 366.0, "#");
    centred(&mut s, 60.0, 370.0, "SIZE");
    centred(&mut s, 45.0, 362.0, "WIDTH");
    centred(&mut s, 75.0, 362.0, "HEIGHT");
    centred(&mut s, 140.0, 366.0, "HARDWARE");
    for (y, mark, wd, ht, hw) in [(345.0, "01", "3'-0\"", "7'-0\"", "GROUP 1"), (333.0, "02", "2'-6\"", "6'-8\"", "GROUP 2")] {
        centred(&mut s, 10.0, y, mark);
        centred(&mut s, 45.0, y, wd);
        centred(&mut s, 75.0, y, ht);
        centred(&mut s, 140.0, y, hw);
    }
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let rows = door_rows(&r);
    assert_eq!(rows.len(), 2, "{r}");
    assert_eq!(row(&rows, "01"), &json!({"kind": "door", "mark": "01", "width_in": 36.0, "height_in": 84.0, "hardware": "GROUP 1"}));
    assert_eq!((row(&rows, "02")["width_in"].clone(), row(&rows, "02")["height_in"].clone()), (json!(30.0), json!(80.0)));
}

#[test]
fn a_group_heading_over_several_columns_names_none_of_them() {
    let mut s = Session::new();
    centred(&mut s, 120.0, 410.0, "DOOR AND FRAME SCHEDULE");
    // DIMENSIONS over W and H, FRAME over TYPE and FINISH: the lower line names the columns.
    centred(&mut s, 90.0, 372.0, "DIMENSIONS");
    centred(&mut s, 190.0, 372.0, "FRAME");
    text(&mut s, [2.0, 362.0], "DOOR #");
    centred(&mut s, 75.0, 362.0, "W");
    centred(&mut s, 105.0, 362.0, "H");
    centred(&mut s, 180.0, 362.0, "TYPE");
    centred(&mut s, 205.0, 362.0, "FINISH");
    for (y, mark, wd, ht, ty, fin) in [(345.0, "1", "3' - 0\"", "8' - 0\"", "HM", "P-1"), (333.0, "2", "6' - 0\"", "8' - 0\"", "AL", "DB")] {
        text(&mut s, [4.0, y], mark);
        centred(&mut s, 75.0, y, wd);
        centred(&mut s, 105.0, y, ht);
        centred(&mut s, 180.0, y, ty);
        centred(&mut s, 205.0, y, fin);
    }
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let rows = door_rows(&r);
    assert_eq!(rows.len(), 2, "{r}");
    assert_eq!(row(&rows, "1")["width_in"], json!(36.0));
    assert_eq!(row(&rows, "2")["width_in"], json!(72.0));
    assert_eq!(row(&rows, "2")["height_in"], json!(96.0));
    // The type column under FRAME is the frame's type here only by its own word: TYPE.
    assert_eq!(row(&rows, "1")["type"], json!("HM"));
}
