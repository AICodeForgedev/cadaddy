//! Q6711: window types read the way sets print them. A window schedule whose title sits over a
//! two-line header, with a row shared by two types (`1 & 2`), a SILL HEIGHT column and a comment
//! wrapping onto a line of its own; and window types drawn as elevations (a graphical schedule,
//! storefront elevations): each mark's overall width and height read off its dimensions, its sill
//! at the floor when it stands on a level mark. Before, the schedule was read as a door schedule
//! cut after its first row, and the elevations gave nothing (every window took 5'-0").

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn text(s: &mut Session, at: [f64; 2], t: &str, h: f64) {
    s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
}

fn turned(s: &mut Session, at: [f64; 2], t: &str, h: f64) {
    s.execute("text", &json!({"at": at, "text": t, "height": h, "rotation": 90})).unwrap();
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

fn window_rows(r: &Value) -> Vec<Value> {
    r["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["kind"] == "window")
        .flat_map(|x| x["rows"].as_array().cloned().unwrap_or_default())
        .collect()
}

fn row<'a>(rows: &'a [Value], mark: &str) -> &'a Value {
    rows.iter().find(|r| r["mark"] == mark).unwrap_or_else(|| panic!("{mark}: {rows:#?}"))
}

#[test]
fn a_window_schedule_under_a_two_line_header_with_wrapped_rows_is_read_whole() {
    let mut s = Session::new();
    let h = 6.0;
    // The title seven lines over the header (a two-line header and a gap under the title).
    text(&mut s, [760.0, 343.0], "WINDOW SCHEDULE", 8.0);
    text(&mut s, [700.0, 311.0], "WINDOW", h);
    for (x, t) in [(700.0, "MARK"), (760.0, "WIDTH"), (820.0, "HEIGHT"), (880.0, "SILL HEIGHT"), (960.0, "COMMENTS")] {
        text(&mut s, [x, 300.0], t, h);
    }
    // A row shared by two types, its comment wrapping onto a second line just under it.
    for (x, t) in [(700.0, "1 & 2"), (760.0, "4'-0\""), (820.0, "3'-8\""), (880.0, "2'-8\""), (960.0, "PROVIDE A SERVICE WINDOW")] {
        text(&mut s, [x, 276.0], t, h);
    }
    text(&mut s, [960.0, 271.2], "WITH A SELF CLOSER", h);
    for (x, t) in [(700.0, "3"), (760.0, "8'-0\""), (820.0, "2'-0\""), (880.0, "5'-0\""), (960.0, "FIXED")] {
        text(&mut s, [x, 252.0], t, h);
    }
    for (x, t) in [(700.0, "4"), (760.0, "16'-0\""), (820.0, "4'-0\""), (880.0, "8'-0\"")] {
        text(&mut s, [x, 228.0], t, h);
    }
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let rows = window_rows(&r);
    let got: Vec<(String, f64, f64, f64)> = rows
        .iter()
        .map(|r| {
            let f = |k: &str| r[k].as_f64().unwrap_or(-1.0);
            (r["mark"].as_str().unwrap_or("").to_string(), f("width_in"), f("height_in"), (f("sill_ft") * 12.0).round())
        })
        .collect();
    assert_eq!(
        got,
        [("1".into(), 48.0, 44.0, 32.0), ("2".into(), 48.0, 44.0, 32.0), ("3".into(), 96.0, 24.0, 60.0), ("4".into(), 192.0, 48.0, 96.0)],
        "{r:#}"
    );
    assert!(r["schedules"].as_array().unwrap().iter().all(|x| x["kind"] != "door"), "no door schedule: {r:#}");
}

/// A type drawn as an elevation: its outline (`x0`,`y0` – `x1`,`y1`), its overall width
/// dimensioned above it and its height beside it (figures on their dimension lines, ticks at
/// the ends).
fn elevation(s: &mut Session, x0: f64, y0: f64, x1: f64, y1: f64, width: &str, height: &str) {
    rect(s, [x0, y0], [x1, y1]);
    let (dy, dx) = (y1 + 26.0, x0 - 25.0);
    line(s, [x0, dy], [x1, dy]);
    for x in [x0, x1] {
        line(s, [x, y1 + 4.0], [x, dy + 4.0]);
    }
    text(s, [x0 + 0.3 * (x1 - x0), dy + 2.0], width, 4.0);
    line(s, [dx, y0], [dx, y1]);
    for y in [y0, y1] {
        line(s, [x0 - 4.0, y], [dx - 4.0, y]);
    }
    turned(s, [dx - 4.0, y0 + 0.3 * (y1 - y0)], height, 4.0);
}

#[test]
fn window_types_drawn_as_elevations_give_their_marks_sizes() {
    let mut s = Session::new();
    // W-1: a 10' x 12' storefront standing on the floor's level mark; W-2: 4' x 6' up the wall.
    elevation(&mut s, 0.0, 0.0, 120.0, 144.0, "10'-0\" R.O.", "12'-0\" R.O.");
    text(&mut s, [130.0, -2.0], "LEVEL 1", 4.0);
    text(&mut s, [40.0, -20.0], "W-1", 6.0);
    text(&mut s, [36.0, -30.0], "STOREFRONT", 4.0);
    text(&mut s, [50.0, 70.0], "GL-1", 4.0);
    elevation(&mut s, 300.0, 36.0, 348.0, 108.0, "4'-0\"", "6'-0\"");
    text(&mut s, [312.0, 16.0], "W-2", 6.0);
    // A note's figure on no dimension line, and a dimension at another scale, are no sizes.
    text(&mut s, [500.0, 300.0], "12'-0\" CLG", 4.0);
    line(&mut s, [500.0, 200.0], [520.0, 200.0]);
    text(&mut s, [505.0, 202.0], "9'-0\"", 4.0);
    // W-3: 5' x 5' over a 2'-0" sill dimensioned down to the slab.
    elevation(&mut s, 700.0, 30.0, 760.0, 90.0, "5'-0\"", "5'-0\"");
    line(&mut s, [675.0, 6.0], [675.0, 30.0]);
    line(&mut s, [696.0, 6.0], [671.0, 6.0]);
    turned(&mut s, [671.0, 10.0], "2'-0\"", 4.0);
    text(&mut s, [705.0, 4.0], "T.O. SLAB", 4.0);
    text(&mut s, [712.0, -6.0], "W-3", 6.0);
    // The sheet is titled for window types (Q6910: elsewhere only a region titled so is read).
    let r = s.execute("schedules.read", &json!({"elevations": true, "title": "WINDOW TYPES"})).unwrap();
    let rows = window_rows(&r);
    assert_eq!(rows.len(), 3, "{r:#}");
    let w3 = row(&rows, "W-3");
    assert_eq!((w3["width_in"].clone(), w3["height_in"].clone(), w3["sill_ft"].clone()), (json!(60.0), json!(60.0), json!(2.0)), "{w3}");
    let w1 = row(&rows, "W-1");
    assert_eq!((w1["width_in"].clone(), w1["height_in"].clone(), w1["sill_ft"].clone()), (json!(120.0), json!(144.0), json!(0.0)), "{w1}");
    assert_eq!(w1["frame"], json!("STOREFRONT"), "{w1}");
    let w2 = row(&rows, "W-2");
    assert_eq!((w2["width_in"].clone(), w2["height_in"].clone()), (json!(48.0), json!(72.0)), "{w2}");
    assert!(w2.get("sill_ft").is_none(), "no floor mark under W-2: {w2}");
    // Not asked: the elevations are not read.
    let r = s.execute("schedules.read", &json!({})).unwrap();
    assert!(window_rows(&r).is_empty(), "{r:#}");
}

#[test]
fn a_storefront_elevation_sheet_types_by_its_tags_not_its_callouts() {
    let mut s = Session::new();
    // A storefront elevation tagged 01 in a circle; a detail callout bubble (its number over a
    // sheet number) inside the same elevation is no type.
    elevation(&mut s, 0.0, 0.0, 180.0, 124.0, "15'-0\"", "10'-4\"");
    s.execute("circle", &json!({"center": [60.0, 62.0], "radius": 7.0})).unwrap();
    text(&mut s, [55.0, 60.0], "01", 4.0);
    s.execute("circle", &json!({"center": [140.0, 40.0], "radius": 9.0})).unwrap();
    text(&mut s, [138.0, 42.0], "3", 4.0);
    text(&mut s, [132.0, 34.0], "A501", 4.0);
    let r = s.execute("schedules.read", &json!({"elevations": true, "title": "STOREFRONT ELEVATIONS"})).unwrap();
    let rows = window_rows(&r);
    assert_eq!(rows.iter().map(|r| r["mark"].as_str().unwrap_or("")).collect::<Vec<_>>(), ["01"], "{r:#}");
    let t = row(&rows, "01");
    assert_eq!((t["width_in"].clone(), t["height_in"].clone(), t["frame"].clone()), (json!(180.0), json!(124.0), json!("STOREFRONT")), "{t}");
}

fn pline(s: &mut Session, pts: &[[f64; 2]]) {
    s.execute("pline", &json!({"vertices": pts, "closed": true})).unwrap();
}

/// A hexagon tag round a mark lettered at `at`, `h` high.
fn hex_tag(s: &mut Session, at: [f64; 2], mark: &str, h: f64) {
    text(s, at, mark, h);
    let (cx, cy, r) = (at[0] + 0.35 * h * mark.len() as f64, at[1] + 0.5 * h, 1.2 * h);
    let pts: Vec<[f64; 2]> = (0..6)
        .map(|i| {
            let a = std::f64::consts::FRAC_PI_3 * i as f64 + std::f64::consts::FRAC_PI_6;
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect();
    pline(s, &pts);
}

/// An across dimension over `x0`..`x1` at height `y`, its extension lines down to `from`.
fn across_dim(s: &mut Session, x0: f64, x1: f64, y: f64, from: f64, figure: &str) {
    line(s, [x0 - 3.0, y], [x1 + 3.0, y]);
    for x in [x0, x1] {
        line(s, [x, from + 2.0], [x, y + 4.0]);
    }
    text(s, [x0 + 0.3 * (x1 - x0), y + 2.0], figure, 4.0);
}

/// An up dimension over `y0`..`y1` at `x`, right of the object it measures (its extension lines
/// run back to `from`).
fn up_dim(s: &mut Session, x: f64, y0: f64, y1: f64, from: f64, figure: &str) {
    line(s, [x, y0 - 3.0], [x, y1 + 3.0]);
    for y in [y0, y1] {
        line(s, [from + 2.0, y], [x + 4.0, y]);
    }
    turned(s, [x - 4.0, y0 + 0.3 * (y1 - y0)], figure, 4.0);
}

/// Q6910: a sheet of interior elevations and finishes prints no window types. Its elevations'
/// bubble numbers (`04`), its finish codes (`PT-4`) and a letter of the title block's spaced-out
/// lettering (`J`) are tagged in outlines and dimensioned like a window type's, yet none is one:
/// only a region titled for window types is read. Before, each came back as a window type and
/// typed windows across the plans.
#[test]
fn interior_elevations_and_finish_codes_are_no_window_types() {
    let mut s = Session::new();
    elevation(&mut s, 0.0, 0.0, 28.0, 58.0, "2'-4\"", "4'-10\"");
    s.execute("circle", &json!({"center": [14.0, 29.0], "radius": 6.0})).unwrap();
    text(&mut s, [11.2, 27.0], "04", 4.0);
    elevation(&mut s, 200.0, 0.0, 267.0, 58.0, "5'-7\"", "4'-10\"");
    s.execute("circle", &json!({"center": [233.0, 29.0], "radius": 8.0})).unwrap();
    text(&mut s, [226.0, 27.0], "PT-4", 4.0);
    // A word spaced out letter by letter, its J boxed, under a 4'-0" x 5'-0" outline.
    elevation(&mut s, 400.0, 0.0, 448.0, 60.0, "4'-0\"", "5'-0\"");
    for (i, c) in ["P", "R", "O", "J", "E", "C", "T"].iter().enumerate() {
        text(&mut s, [400.0 + 8.0 * i as f64, -20.0], c, 4.0);
    }
    rect(&mut s, [422.0, -23.0], [430.0, -14.0]);
    let r = s.execute("schedules.read", &json!({"elevations": true, "title": "INTERIOR ELEVATIONS, FINISH SCHEDULE, AND DETAILS"})).unwrap();
    assert!(window_rows(&r).is_empty(), "{r:#}");
    // Read as a sheet titled for window types, the finish code and the spaced-out letter still
    // name no type (a number in a circle with no view title by it is a type's tag there: sets
    // number their storefront types so).
    let r = s.execute("schedules.read", &json!({"elevations": true, "title": "WINDOW TYPES"})).unwrap();
    let marks: Vec<String> = window_rows(&r).iter().map(|r| r["mark"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(marks, ["04"], "{r:#}");
}

/// Q6910: a floor plan sheet that draws its window schedule as elevations in a panel titled
/// `WINDOW SCHEDULE`. Each type's height is its own dimension, with its sill dimensioned under
/// it and an overall floor-to-head dimension beside both (the overall is no window's height);
/// its mark is in a hexagon under it, the same letters the plan's tags print again and again.
/// A storefront frame drawn down to the floor keeps its overall height. Only the panel is read:
/// the plan's dimensioned outline and its finish tag are no types.
/// Before, the plan's tags made every mark "repeated" (none read), the heights were the
/// floor-to-head figures and the plan's tag gave a type.
#[test]
fn a_window_schedule_panel_on_a_plan_sheet_gives_its_types() {
    let mut s = Session::new();
    // The panel: its border, its title.
    pline(&mut s, &[[0.0, 0.0], [600.0, 0.0], [600.0, 300.0], [0.0, 300.0]]);
    text(&mut s, [200.0, 270.0], "WINDOW SCHEDULE", 10.0);
    // A: 4'-0" x 6'-0" over a 2'-10" sill, 8'-10" to its head.
    rect(&mut s, [40.0, 60.0], [88.0, 132.0]);
    across_dim(&mut s, 40.0, 88.0, 158.0, 132.0, "4'-0\"");
    up_dim(&mut s, 100.0, 60.0, 132.0, 88.0, "6'-0\"");
    up_dim(&mut s, 100.0, 26.0, 60.0, 88.0, "2'-10\"");
    up_dim(&mut s, 112.0, 26.0, 132.0, 88.0, "8'-10\"");
    line(&mut s, [30.0, 26.0], [98.0, 26.0]);
    hex_tag(&mut s, [60.0, 8.0], "A", 6.0);
    // B: 10'-0" x 5'-8" over a 3'-2" sill, 8'-10" to its head.
    rect(&mut s, [200.0, 64.0], [320.0, 132.0]);
    across_dim(&mut s, 200.0, 320.0, 158.0, 132.0, "10'-0\"");
    up_dim(&mut s, 332.0, 64.0, 132.0, 320.0, "5'-8\"");
    up_dim(&mut s, 332.0, 26.0, 64.0, 320.0, "3'-2\"");
    up_dim(&mut s, 344.0, 26.0, 132.0, 320.0, "8'-10\"");
    line(&mut s, [190.0, 26.0], [330.0, 26.0]);
    hex_tag(&mut s, [258.0, 8.0], "B", 6.0);
    // C: a storefront frame drawn from the floor, a transom over its lower lites: its lower
    // lites' and transom's figures add up to its overall too, yet its height is the overall.
    rect(&mut s, [420.0, 26.0], [500.0, 132.0]);
    line(&mut s, [420.0, 90.0], [500.0, 90.0]);
    across_dim(&mut s, 420.0, 500.0, 158.0, 132.0, "6'-8\"");
    up_dim(&mut s, 512.0, 90.0, 132.0, 500.0, "3'-6\"");
    up_dim(&mut s, 512.0, 26.0, 90.0, 500.0, "5'-4\"");
    up_dim(&mut s, 524.0, 26.0, 132.0, 500.0, "8'-10\"");
    hex_tag(&mut s, [458.0, 8.0], "C", 6.0);
    // The floor plan beside the panel: tags A and B again and again, a dimensioned outline
    // with a finish tag in it.
    rect(&mut s, [800.0, 400.0], [1400.0, 900.0]);
    for (i, m) in ["A", "A", "A", "B", "B"].iter().enumerate() {
        hex_tag(&mut s, [820.0 + 110.0 * i as f64, 380.0], m, 6.0);
    }
    elevation(&mut s, 1000.0, 500.0, 1300.0, 800.0, "25'-0\"", "25'-0\"");
    s.execute("circle", &json!({"center": [1150.0, 650.0], "radius": 7.0})).unwrap();
    text(&mut s, [1147.0, 648.0], "CG", 4.0);
    line(&mut s, [1990.0, 1190.0], [2000.0, 1200.0]);
    let r = s.execute("schedules.read", &json!({"elevations": true, "title": "FLOOR PLAN / DETAILS / SCHEDULES"})).unwrap();
    let rows = window_rows(&r);
    let got: Vec<(String, f64, f64, f64)> = rows
        .iter()
        .map(|r| {
            let f = |k: &str| r[k].as_f64().unwrap_or(-1.0);
            (r["mark"].as_str().unwrap_or("").to_string(), f("width_in"), f("height_in"), (f("sill_ft") * 12.0).round())
        })
        .collect();
    assert_eq!(got, [("A".into(), 48.0, 72.0, 34.0), ("B".into(), 120.0, 68.0, 38.0), ("C".into(), 80.0, 106.0, -12.0)], "{r:#}");
}

/// Q6881: an OCR reading the PDF import kept for review (a lone letter misread off a hatch or a
/// corner) is no opening tag, even in a tag circle; the same mark on a drawing layer is one.
#[test]
fn an_ocr_reading_kept_for_review_is_no_window_tag() {
    let mut s = Session::new();
    for (x, layer) in [(100.0, "A-ANNO"), (300.0, cadaddy_io::pdf_read::OCR_REVIEW_LAYER)] {
        s.execute("layer.new", &json!({"name": layer, "current": true})).unwrap();
        s.execute("circle", &json!({"center": [x, 100.0], "radius": 6.0})).unwrap();
        text(&mut s, [x - 2.0, 97.0], "1", 6.0);
    }
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let tags: Vec<(String, f64)> =
        r["tags"].as_array().unwrap().iter().map(|t| (t["mark"].as_str().unwrap_or("").to_string(), t["at"][0].as_f64().unwrap_or(0.0))).collect();
    assert_eq!(tags, [("1".to_string(), 98.0)], "{r:#}");
}

/// Q6955: a schedule's quantity is read: a `QTY` column of a window schedule (any column
/// order), and a type elevation's `QTY: n` label by its mark, each label its nearest mark's. A
/// row giving none has none (the build counts it once).
#[test]
fn window_quantities_are_read_off_the_schedule_and_the_elevations() {
    let mut s = Session::new();
    let h = 6.0;
    text(&mut s, [700.0, 330.0], "WINDOW SCHEDULE", 8.0);
    for (x, t) in [(700.0, "MARK"), (760.0, "QTY"), (820.0, "WIDTH"), (880.0, "HEIGHT")] {
        text(&mut s, [x, 300.0], t, h);
    }
    for (y, m, q) in [(276.0, "A", "3"), (252.0, "B", ""), (228.0, "C", "(2)")] {
        text(&mut s, [700.0, y], m, h);
        if !q.is_empty() {
            text(&mut s, [760.0, y], q, h);
        }
        text(&mut s, [820.0, y], "4'-0\"", h);
        text(&mut s, [880.0, y], "3'-0\"", h);
    }
    let r = s.execute("schedules.read", &json!({})).unwrap();
    let rows = window_rows(&r);
    let qty = |m: &str| row(&rows, m).get("qty").cloned();
    assert_eq!((qty("A"), qty("B"), qty("C")), (Some(json!(3)), None, Some(json!(2))), "{r:#}");
    assert_eq!(row(&rows, "A")["width_in"], json!(48.0), "the quantity column moves no size: {r:#}");

    // Elevations: W-1 with `QTY: 2` under its mark, W-2 with `QTY. 1`, W-3 with none.
    let mut s = Session::new();
    elevation(&mut s, 0.0, 0.0, 120.0, 144.0, "10'-0\"", "12'-0\"");
    text(&mut s, [40.0, -20.0], "W-1", 6.0);
    text(&mut s, [36.0, -30.0], "QTY: 2", 4.0);
    elevation(&mut s, 300.0, 36.0, 348.0, 108.0, "4'-0\"", "6'-0\"");
    text(&mut s, [312.0, 16.0], "W-2", 6.0);
    text(&mut s, [310.0, 6.0], "QTY. 1", 4.0);
    elevation(&mut s, 700.0, 30.0, 760.0, 90.0, "5'-0\"", "5'-0\"");
    text(&mut s, [712.0, 10.0], "W-3", 6.0);
    let r = s.execute("schedules.read", &json!({"elevations": true, "title": "WINDOW TYPES"})).unwrap();
    let rows = window_rows(&r);
    let qty = |m: &str| row(&rows, m).get("qty").cloned();
    assert_eq!((qty("W-1"), qty("W-2"), qty("W-3")), (Some(json!(2)), Some(json!(1)), None), "{r:#}");
}
