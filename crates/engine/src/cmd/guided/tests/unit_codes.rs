use super::*;

/// Q6850: the typical unit's sheet tags a code at its window on the finish plan (its sheet's note
/// calls for quartz window sills) and a code on its kitchenette elevation that a legend row calls
/// a backsplash, over a counter dimensioned 2'-10" with a 1'-8" band over it. The plan code goes
/// into every room of the type its view lies on, at the same spot in the room; the elevation code
/// to every room of the type with its band (34 to 54 in) and its run (the counter line's 48 in).
#[test]
fn a_typical_units_finish_codes_are_read_into_its_rooms() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The unit's linework (12' x 24', a cross wall every 4', stubs that tell its ends apart).
    let unit = |s: &mut crate::Session, o: [f64; 2]| {
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
        }
    };
    let xa = 7000.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [xa + a[0], a[1]], [xa + b[0], b[1]]);
    }
    // The finish plan: the sill's code by the south wall, a chair's code in the middle.
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    text(&mut s, [w[0] + 60.0, w[1] + 4.0], "XS-101", 4.0);
    text(&mut s, [w[0] + 70.0, w[1] + 150.0], "XF-213", 4.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT FINISH PLAN - TWIN SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    // Its general notes, one wrapped over two lines.
    text(&mut s, [xa + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xa + 1200.0, 880.0], "12. PROVIDE QUARTZ COUNTERTOP AT", 4.0);
    text(&mut s, [xa + 1205.0, 872.0], "KITCHENETTE, WINDOW SILL, AND BATH", 4.0);
    // A finish legend row, its code printed spaced.
    text(&mut s, [xa + 1200.0, 600.0], "WS - 001", 4.0);
    text(&mut s, [xa + 1240.0, 600.0], "BACKSPLASH @ KITCHENETTES", 4.0);
    text(&mut s, [xa + 1400.0, 600.0], "MAKER PANEL CO", 4.0);
    // The kitchenette's elevation: its wall, the counter's top line 34 in up and 48 in long, the
    // code over it, the heights dimensioned up its left side.
    let el = [xa + 1000.0, 200.0];
    for (a, b) in [
        ((0.0, 0.0), (288.0, 0.0)),
        ((288.0, 0.0), (288.0, 96.0)),
        ((288.0, 96.0), (0.0, 96.0)),
        ((0.0, 96.0), (0.0, 0.0)),
        ((20.0, 34.0), (68.0, 34.0)),
    ] {
        line(&mut s, [el[0] + a.0, el[1] + a.1], [el[0] + b.0, el[1] + b.1]);
    }
    s.execute("circle", &json!({"center": [el[0] - 12.0, el[1]], "radius": 3.0})).unwrap();
    text(&mut s, [el[0] - 20.0, el[1] + 4.0], "F.F.", 2.5);
    text(&mut s, [el[0] + 30.0, el[1] + 42.0], "WS-001", 2.5);
    for (y, v) in [(12.0, "2' - 10\""), (40.0, "1' - 8\""), (60.0, "1' - 8\"")] {
        s.execute("text", &json!({"at": [el[0] + 10.0, el[1] + y], "text": v, "height": 2.5, "rotation": 90.0})).unwrap();
    }
    // (And the overall height to the cabinets' top beside them: no band of its own.)
    s.execute("text", &json!({"at": [el[0] + 2.0, el[1] + 30.0], "text": "6' - 2\"", "height": 2.5, "rotation": 90.0})).unwrap();
    text(&mut s, [el[0], el[1] - 19.0], "TWIN SUITE - ENTRY WALL", 7.4);
    text(&mut s, [el[0], el[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi = s.doc().unwrap().handseed;
    // Two rooms of the type drawn on the floor, a third not drawn (no view lies on it).
    unit(&mut s, [10_000.0, 0.0]);
    unit(&mut s, [20_000.0, 0.0]);
    job.sheet_regions = vec![SheetRegion {
        number: "A-77".into(),
        level: "T".into(),
        discipline: "A".into(),
        kind: "enlarged_plan".into(),
        rect: [xa, 0.0, xa + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "A-77".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 20_000.0), room("203", 30_000.0)]}));
    }
    let r = super::super::unit_codes::code_rules();
    let (plan, elevation, _) = super::super::unit_codes::read_codes(s.doc().unwrap(), &job, &r);
    // The sill's code: a window sill by the sheet's note, quartz, at the same spot in both drawn
    // rooms; every room of the type listed.
    let sill = plan.iter().find(|c| c["code"] == "XS-101").unwrap_or_else(|| panic!("{plan:?}"));
    assert_eq!(
        (sill["kind"].as_str(), sill["by"].as_str(), sill["material"].as_str()),
        (Some("window_sill"), Some("note"), Some("QUARTZ")),
        "{sill}"
    );
    assert!(sill["said"].as_str().is_some_and(|t| t.contains("WINDOW SILL") && t.contains("QUARTZ COUNTERTOP")), "{sill}");
    let rooms = sill["rooms"].as_array().expect("rooms");
    assert_eq!(rooms.len(), 2, "{sill}");
    for rv in rooms {
        let at = rv["plan_at"].as_array().expect("at");
        let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        let ox = if rv["room"] == "201" { 10_000.0 } else { 20_000.0 };
        assert!((x - (ox + 69.6)).abs() < 6.0 && (y - 4.0).abs() < 6.0, "by the south wall where the view prints it, on the floor's plan: {rv}");
    }
    assert_eq!(sill["type_rooms"].as_array().map(Vec::len), Some(3), "{sill}");
    // The note's own entry for the type: its rooms' windows have sills where no code stands by
    // them.
    let note = plan.iter().find(|c| c["code"] == "").unwrap_or_else(|| panic!("{plan:?}"));
    assert_eq!((note["kind"].as_str(), note["by"].as_str()), (Some("window_sill"), Some("note")), "{note}");
    assert_eq!(note["type_rooms"].as_array().map(Vec::len), Some(3), "{note}");
    // The backsplash: by its legend row, its band from the dimensions round it, its run the
    // counter line's, for every room of the type.
    let bs = elevation.iter().find(|c| c["code"] == "WS-001").unwrap_or_else(|| panic!("{elevation:?}"));
    assert_eq!((bs["kind"].as_str(), bs["by"].as_str()), (Some("backsplash"), Some("legend")), "{bs}");
    assert!(bs["said"].as_str().is_some_and(|t| t.contains("BACKSPLASH @ KITCHENETTES")), "{bs}");
    assert_eq!(bs["band_in"], json!([34.0, 54.0]), "{bs}");
    assert_eq!(bs["width_in"], json!(48.0), "{bs}");
    assert_eq!(bs["type_rooms"].as_array().map(Vec::len), Some(3), "{bs}");
    // Codes of another kind's place, or with no legend, are no backsplash.
    assert!(!elevation.iter().any(|c| c["kind"] == "window_sill"), "{elevation:?}");
}

/// Q6914: a typical unit's finish plan tags `TH-1` off its entry door with a leader whose tip is
/// in the door's opening, and a legend row tells TH-1 a marble threshold (a one-digit code is a
/// finish code where the set tells what it is); `TH-002` is printed with no legend row (its
/// letters are a threshold's, its product undefined); `P-3` is a fixture's tag its schedule names,
/// no finish code. The threshold's point is its leader's tip, laid into every room of the type
/// its view lies on.
#[test]
fn a_threshold_code_is_read_at_its_leaders_tip_in_a_door_opening() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The unit (as the sill test's): 12' x 24', cross lines every 4', stubs telling its ends.
    let unit = |s: &mut crate::Session, o: [f64; 2]| {
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
        }
    };
    let xa = 7000.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [xa + a[0], a[1]], [xa + b[0], b[1]]);
    }
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    // TH-1 printed up in the room, its leader slanting down to the entry in the south wall.
    text(&mut s, [w[0] + 100.0, w[1] + 20.0], "TH-1", 4.0);
    line(&mut s, [w[0] + 99.0, w[1] + 19.0], [w[0] + 120.0, w[1] + 0.5]);
    // TH-002 by the north wall (no leader), P-3 in the middle.
    text(&mut s, [w[0] + 40.0, w[1] + 280.0], "TH-002", 4.0);
    text(&mut s, [w[0] + 70.0, w[1] + 150.0], "P-3", 4.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT FINISH PLAN - TWIN SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    // The legend rows.
    text(&mut s, [xa + 1200.0, 600.0], "TH-1", 4.0);
    text(&mut s, [xa + 1240.0, 600.0], "MARBLE THRESHOLD AT UNIT ENTRY", 4.0);
    text(&mut s, [xa + 1200.0, 560.0], "P-3", 4.0);
    text(&mut s, [xa + 1240.0, 560.0], "WATER CLOSET TANK TYPE", 4.0);
    let hi = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    unit(&mut s, [20_000.0, 0.0]);
    job.sheet_regions = vec![SheetRegion {
        number: "A-77".into(),
        level: "T".into(),
        discipline: "A".into(),
        kind: "enlarged_plan".into(),
        rect: [xa, 0.0, xa + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "A-77".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 20_000.0)]}));
    }
    let r = super::super::unit_codes::code_rules();
    let (plan, _, unread) = super::super::unit_codes::read_codes(s.doc().unwrap(), &job, &r);
    let th = plan.iter().find(|c| c["code"] == "TH-1").unwrap_or_else(|| panic!("{plan:?}"));
    assert_eq!(
        (th["kind"].as_str(), th["at"].as_str(), th["by"].as_str(), th["material"].as_str()),
        (Some("threshold"), Some("door"), Some("legend"), Some("MARBLE")),
        "{th}"
    );
    let rooms = th["rooms"].as_array().expect("rooms");
    assert_eq!(rooms.len(), 2, "{th}");
    for rv in rooms {
        let at = rv["plan_at"].as_array().expect("at");
        let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        let ox = if rv["room"] == "201" { 10_000.0 } else { 20_000.0 };
        assert!((x - (ox + 120.0)).abs() < 2.0 && (y - 0.5).abs() < 2.0, "at its leader's tip in the entry, not where it is printed: {rv}");
    }
    let th2 = plan.iter().find(|c| c["code"] == "TH-002").unwrap_or_else(|| panic!("{plan:?}"));
    assert_eq!((th2["kind"].as_str(), th2["by"].as_str()), (Some("threshold"), Some("letters")), "{th2}");
    assert!(th2["said"].as_str().is_some_and(|t| t.contains("no legend row")), "{th2}");
    assert!(!plan.iter().any(|c| c["code"] == "P-3") && !unread.contains("P-3"), "a fixture's tag: {plan:?} {unread:?}");
}
