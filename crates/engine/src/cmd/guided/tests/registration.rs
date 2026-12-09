use super::*;

/// A registered enlarged view's devices move onto the overall plan where its callout points;
/// a typical room's view's don't: they are stamped into every room of the type.
#[test]
fn a_typical_rooms_view_keeps_its_devices_for_every_room_of_its_type() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    // The job's rooms carry the type (two rooms of it): its view's title names it.
    let room =
        |n: &str, x: f64| json!({"name": "DOUBLE QUEEN", "number": n, "level": "1", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("101", 5000.0), room("102", 5200.0)]}));
    }
    let view = |title: &str, h: &str| cadaddy_mepfix::printlinks::Enlarged {
        sheet: "E-6".into(),
        title: title.into(),
        registered: true,
        devices: 1,
        device_handles: vec![h.into()],
        fit: Some(cadaddy_mepfix::tagid::Sim { tx: 1000.0, ..cadaddy_mepfix::tagid::Sim::IDENTITY }),
        ..Default::default()
    };
    let links = cadaddy_mepfix::printlinks::SheetLinks {
        enlarged: vec![view("ENLARGED DOUBLE QUEEN", "A1"), view("ENLARGED FLOOR PLAN - LOBBY", "B2")],
        ..Default::default()
    };
    let dev = |h: &str| super::super::readers::ReadDevice {
        tag: "H".into(),
        at: [10.0, 10.0],
        sheet: "E-6".into(),
        handle: h.into(),
        ..Default::default()
    };
    let mut census = DeviceCensus { placed: vec![dev("A1"), dev("B2")], ..Default::default() };
    let (moved, _) = enlarged_authority(&job, &links, &mut census);
    assert_eq!(moved, 1);
    let at = |h: &str| census.placed.iter().find(|d| d.handle == h).map(|d| d.at);
    assert_eq!((at("A1"), at("B2")), (Some([10.0, 10.0]), Some([1010.0, 10.0])));
}

/// Q6700: the devices of an enlarged view on a sheet that names no level take the level its
/// view registered onto, or the level the sheet map gave a view that registered nowhere; a
/// smaller view's inside it (registered nowhere, no level), a device that has a level and one
/// of another sheet keep theirs.
#[test]
fn devices_of_an_enlarged_view_of_no_level_take_the_level_it_registered_onto() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let view = |detail: &str, registered: bool, reach: [f64; 4]| cadaddy_mepfix::printlinks::Enlarged {
        sheet: "E-9".into(),
        overall_sheet: "E-1".into(),
        detail: detail.into(),
        title: "ENLARGED CORE POWER PLAN".into(),
        level: if registered { "1".into() } else { String::new() },
        registered,
        devices: 2,
        fit: Some(cadaddy_mepfix::tagid::Sim { tx: 1000.0, ..cadaddy_mepfix::tagid::Sim::IDENTITY }),
        reach: Some(reach),
        inner: if registered { vec![[60.0, 60.0, 90.0, 90.0]] } else { Vec::new() },
        ..Default::default()
    };
    // A view of another sheet that registered nowhere, its level its sheet's other views'.
    let elsewhere =
        cadaddy_mepfix::printlinks::Enlarged { sheet: "E-7".into(), level: "1".into(), reach: Some([0.0, 0.0, 50.0, 50.0]), ..Default::default() };
    let links = cadaddy_mepfix::printlinks::SheetLinks {
        enlarged: vec![view("1", true, [0.0, 0.0, 100.0, 100.0]), view("2", false, [60.0, 60.0, 90.0, 90.0]), elsewhere],
        ..Default::default()
    };
    job.links = Some(super::super::printset::links_summary(&links));
    let dev = |h: &str, sheet: &str, at: [f64; 2], level: &str| super::super::readers::ReadDevice {
        tag: "A".into(),
        at,
        sheet: sheet.into(),
        level: level.into(),
        handle: h.into(),
        ..Default::default()
    };
    let mut devices = vec![
        dev("1", "E-9", [10.0, 10.0], ""),
        dev("2", "E-9", [70.0, 70.0], ""),
        dev("3", "E-9", [20.0, 20.0], "2"),
        dev("4", "E-8", [10.0, 10.0], ""),
        dev("5", "E-7", [10.0, 10.0], ""),
    ];
    assert_eq!(levels_from_enlarged(&job, &mut devices), 2);
    let levels: Vec<&str> = devices.iter().map(|d| d.level.as_str()).collect();
    assert_eq!(levels, ["1", "", "2", "", "1"]);
}

/// Q6615: an elevator pit plan's and a hoistway (shaft) plan's devices are marked for the
/// pit and the top of the hoistway as they move onto the plan they registered on (placed there
/// when they go into the model); another enlarged view's are not.
#[test]
fn an_elevator_pit_or_shaft_views_devices_are_marked_for_the_pit_or_the_top() {
    let job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let view = |detail: &str, title: &str, h: &str| cadaddy_mepfix::printlinks::Enlarged {
        sheet: "Q-9".into(),
        detail: detail.into(),
        title: title.into(),
        registered: true,
        devices: 1,
        device_handles: vec![h.into()],
        fit: Some(cadaddy_mepfix::tagid::Sim { tx: 1000.0, ..cadaddy_mepfix::tagid::Sim::IDENTITY }),
        ..Default::default()
    };
    let links = cadaddy_mepfix::printlinks::SheetLinks {
        enlarged: vec![
            view("4", "PIT PLAN - ELEVATOR 2", "A1"),
            view("3", "ELEV SHAFT - POWER AND SIGNAL", "B2"),
            view("1", "POWER PLAN - WEST WING", "C3"),
        ],
        ..Default::default()
    };
    let dev = |h: &str| super::super::readers::ReadDevice {
        tag: "D".into(),
        at: [10.0, 10.0],
        sheet: "Q-9".into(),
        handle: h.into(),
        ..Default::default()
    };
    let mut census = DeviceCensus { placed: vec![dev("A1"), dev("B2"), dev("C3")], ..Default::default() };
    let (moved, _) = enlarged_authority(&job, &links, &mut census);
    assert_eq!(moved, 3);
    let of = |h: &str| census.placed.iter().find(|d| d.handle == h).map(|d| (d.hoistway.clone(), d.hoistway_view.clone())).unwrap_or_default();
    assert_eq!(of("A1"), ("pit".to_string(), "Q-9 view 4 \"PIT PLAN - ELEVATOR 2\"".to_string()));
    assert_eq!(of("B2").0, "top");
    assert_eq!(of("C3"), (String::new(), String::new()));
}

/// An enlarged view of a part of a floor that registers onto no plan is named in a finding with
/// its devices (Q6549), never dropped silently; a registered view, a typical room's view
/// (stamped into its rooms) and a view showing no devices are not.
#[test]
fn an_enlarged_view_that_does_not_register_is_named_in_a_finding() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let room =
        |n: &str, x: f64| json!({"name": "STUDIO SUITE", "number": n, "level": "1", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 5000.0), room("202", 5200.0)]}));
    }
    let view = |detail: &str, title: &str, registered: bool, devices: usize| cadaddy_mepfix::printlinks::Enlarged {
        sheet: "E-9".into(),
        detail: detail.into(),
        title: title.into(),
        level: "1".into(),
        registered,
        devices,
        ..Default::default()
    };
    let links = cadaddy_mepfix::printlinks::SheetLinks {
        enlarged: vec![
            view("1", "ELECTRICAL - FIRST FLOOR - COMMON AREA", false, 12),
            view("2", "ENLARGED STUDIO SUITE", false, 7),
            view("3", "ELECTRICAL - FIRST FLOOR - ELECTRIC ROOM", true, 9),
            view("4", "ELECTRICAL - FIRST FLOOR - STAIR", false, 0),
        ],
        ..Default::default()
    };
    let named = unregistered_enlarged(&mut job, &links);
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!((named[0]["detail"].as_str(), named[0]["devices"].as_u64()), (Some("1"), Some(12)));
    let f = job.findings.iter().find(|f| f.description.contains("did not register")).map(|f| f.why.clone()).unwrap_or_default();
    assert!(f.contains("E-9 view 1 \"ELECTRICAL - FIRST FLOOR - COMMON AREA\": 12 devices"), "{f}");
    assert!(!f.contains("STUDIO SUITE") && !f.contains("ELECTRIC ROOM") && !f.contains("STAIR"), "{f}");
    // Every view registered: no finding.
    let mut job2 = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let all = cadaddy_mepfix::printlinks::SheetLinks {
        enlarged: vec![view("3", "ELECTRICAL - FIRST FLOOR - ELECTRIC ROOM", true, 9)],
        ..Default::default()
    };
    assert!(unregistered_enlarged(&mut job2, &all).is_empty());
    assert!(job2.findings.is_empty());
}

/// Q6442: building the level-plan placer reads each sheet's views once, in one walk of the
/// model for all the sheets, and a second placer of the same build (the architect's objects
/// after the MEP plans') reads none again: not once per level plan and again per placer.
#[test]
fn the_placer_reads_the_sheets_views_in_one_walk_shared_by_every_level_and_placer() {
    let (s, sp) = many_level_set(20, 50);
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    SHEET_VIEW_WALKS.with(|c| c.set(0));
    // The build's placers share one reading of the sheets' views.
    let views = SheetViews::default();
    let (first, _) = arch_placer(d, &sp, &[], Vec::new(), &[], "A", &views, Default::default());
    let (second, _) = arch_placer(d, &sp, &[], Vec::new(), &[], "A", &views, Default::default());
    let walks = SHEET_VIEW_WALKS.with(std::cell::Cell::get);
    assert!(walks <= 1, "the model was walked {walks} times for sheets' views by two placers of 20 levels");
    // The placers still place: a point on level 3's plan stays on it.
    let p = [2.0 * 2000.0 + 300.0, 400.0];
    assert_eq!(first(p, "Level 3").map(|m| m.apply(p)), second(p, "Level 3").map(|m| m.apply(p)));
}

/// Q6007: a made-up electrical plan (level 1, inches) with a fixture schedule, three A
/// fixtures on circuit D-7 (a homerun arrow at the last one), two B fixtures on D-9 (no
/// homerun), and panel D drawn as a box lettered D. The job reads the circuits, routes
/// each (estimated), and the takeoff has their conduit, wire and boxes by level and circuit.
#[test]
fn a_mechanical_plans_reading_is_placed_by_its_own_sheets_fit_and_a_few_stretched_tags_are_no_fit() {
    // Three sheets of one size on one level. M-101 draws its plan 60 units right of and 30 up
    // from where A-101 draws it on its page; both print ten room numbers. M-102 prints five of
    // them stretched 11% and turned 3 degrees (five tags matched wrongly).
    let mut s = crate::Session::new();
    let rooms: Vec<(String, [f64; 2])> =
        (0..10_u32).map(|i| ((101 + i).to_string(), [100.0 + 160.0 * f64::from(i % 5), 200.0 + 300.0 * f64::from(i / 5)])).collect();
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let (k, turn) = (1.11_f64, 3.0_f64.to_radians());
        for (i, (n, p)) in rooms.iter().enumerate() {
            d.add(&Space::Model, common(), EntityKind::Text(text(n, p[0], p[1], 6.0))).ok();
            d.add(&Space::Model, common(), EntityKind::Text(text(n, p[0] + 2060.0, p[1] + 30.0, 6.0))).ok();
            if i < 5 {
                let q = [4000.0 + k * (p[0] * turn.cos() - p[1] * turn.sin()), k * (p[0] * turn.sin() + p[1] * turn.cos())];
                d.add(&Space::Model, common(), EntityKind::Text(text(n, q[0], q[1], 6.0))).ok();
            }
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [0, 0, 1000, 800]}],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 1000, 800]},
            {"number": "M-101", "discipline": "M", "level": "Level 1", "rect": [2000, 0, 3000, 800]},
            {"number": "M-102", "discipline": "M", "level": "Level 1", "rect": [4000, 0, 5000, 800]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let (place, _) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let at = |p: [f64; 2]| place(p, "Level 1").map(|m| m.apply(p)).map(|q| [q[0].round(), q[1].round()]);
    // A duct's point where M-101 draws it lands where A-101 has that spot, by M-101's tags.
    assert_eq!(at([2560.0, 430.0]), Some([500.0, 400.0]));
    // Moved onto A-101 by the sheets' corners first (as the reading was before), A-101's own
    // frame placed it: 60 and 30 units off, away from M-101's devices.
    assert_eq!(at([560.0, 430.0]), Some([560.0, 430.0]));
    // M-102's five stretched, turned tags are no fit: its frame places it, not them.
    assert_eq!(at([4500.0, 400.0]), Some([500.0, 400.0]));
}

/// Q6606: a floor plan sheet that also draws the floor at 73% below it (a key plan), and a
/// fire alarm sheet of another size whose only view is the floor's screened (grey) background
/// at the plan's printed scale, elsewhere on its page: no tags, grids or frame to place it by. Over every scale the
/// background lies as well on the key plan as on the floor (a coin flip a few lines decide);
/// the scale the sheets print settles it.
#[test]
fn a_background_view_tied_with_a_key_plan_at_another_scale_is_placed_by_the_printed_scale() {
    let mut s = crate::Session::new();
    // A 200' x 60' floor: two rows of rooms of different sizes and door places either side of
    // a corridor.
    let floor = |at: [f64; 2], k: f64| -> Vec<([f64; 2], [f64; 2])> {
        let mut segs = vec![([0.0, 0.0], [2400.0, 0.0]), ([0.0, 720.0], [2400.0, 720.0])];
        let room = |segs: &mut Vec<([f64; 2], [f64; 2])>, x: f64, y: f64, w: f64, h: f64, door: f64| {
            segs.extend([
                ([x, y], [x + door, y]),
                ([x + door + 36.0, y], [x + w, y]),
                ([x + w, y], [x + w, y + h]),
                ([x + w, y + h], [x, y + h]),
                ([x, y + h], [x, y]),
            ]);
        };
        let mut x = 0.0;
        for (i, w) in [180.0, 240.0, 156.0, 300.0, 204.0, 168.0, 276.0, 192.0, 228.0, 216.0].iter().enumerate() {
            room(&mut segs, x, 360.0, *w, 360.0, 24.0 + 12.0 * i as f64);
            room(&mut segs, x, 0.0, *w, 300.0, 30.0 + 9.0 * i as f64);
            x += w;
        }
        segs.into_iter().map(|(a, b)| ([at[0] + a[0] * k, at[1] + a[1] * k], [at[0] + b[0] * k, at[1] + b[1] * k])).collect()
    };
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let grey = cadaddy_doc::color::Color::True(cadaddy_doc::color::Rgb(160, 160, 160));
        let lines = floor([200.0, 1100.0], 1.0)
            .into_iter()
            .chain(floor([300.0, 150.0], 0.73))
            .map(|l| (l, cadaddy_doc::color::Color::ByLayer))
            .chain(floor([10500.0, 1300.0], 1.0).into_iter().map(|l| (l, grey)));
        // Each wall in 2' strokes, as a print's linework comes in.
        for ((a, b), color) in lines {
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 24.0).ceil().max(1.0);
            for i in 0..n as usize {
                let at = |f: f64| Vec3::new(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, 0.0);
                d.add(
                    &Space::Model,
                    Common { layer: "PDF".into(), color, ..Common::default() },
                    EntityKind::Line(cadaddy_doc::Line { a: at(i as f64 / n), b: at((i + 1) as f64 / n) }),
                )
                .ok();
            }
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [100, 50, 2700, 1900]}],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 3000, 2000]},
            {"number": "FA-101", "discipline": "FA", "level": "Level 1", "rect": [10000, 0, 13600, 2400]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    // A smoke detector in the fourth room drawn on the fire alarm sheet lands in that room on
    // the floor plan (to the linework's resolution: its lines are compared a foot or two apart).
    let p = [10500.0 + 700.0, 1300.0 + 540.0];
    let got = place(p, "Level 1").map(|m| m.apply(p)).unwrap_or_else(|| panic!("not placed: {:#?}", log.lock().map(|l| l.clone())));
    assert!((got[0] - 900.0).abs() < 18.0 && (got[1] - 1640.0).abs() < 18.0, "{got:?}: {:#?}", log.lock().map(|l| l.clone()));
}

/// Q6641: one architectural sheet prints the floor plan (the level's plan), the same floor's
/// reflected ceiling plan under it at the same scale, and a roof plan beside it that draws the
/// building's walls too. A light in the ceiling plan's fourth room lands in that room on the
/// floor plan (its view fitted onto the plan beside it by its linework); a mark in the roof
/// plan stays off the storey however well its lines lie on the plan (rule data
/// `sheets.other_level_view_title_words`). The sheet's frame put the ceiling plan's lights off
/// the building and the sheet can't be fitted onto itself: all were left out.
#[test]
fn a_ceiling_plan_beside_the_floor_plan_on_its_sheet_is_fitted_onto_it_and_a_roof_plan_is_not() {
    let mut s = crate::Session::new();
    let k = 0.25;
    // A 50' x 15' floor: two rows of rooms of different sizes and door places either side of
    // a corridor (each wall in 2' strokes, as a print's linework comes in).
    let floor = |at: [f64; 2]| -> Vec<([f64; 2], [f64; 2])> {
        let mut segs = vec![([0.0, 0.0], [2400.0, 0.0]), ([0.0, 720.0], [2400.0, 720.0])];
        let room = |segs: &mut Vec<([f64; 2], [f64; 2])>, x: f64, y: f64, w: f64, h: f64, door: f64| {
            segs.extend([
                ([x, y], [x + door, y]),
                ([x + door + 36.0, y], [x + w, y]),
                ([x + w, y], [x + w, y + h]),
                ([x + w, y + h], [x, y + h]),
                ([x, y + h], [x, y]),
            ]);
        };
        let mut x = 0.0;
        for (i, w) in [180.0, 240.0, 156.0, 300.0, 204.0, 168.0, 276.0, 192.0, 228.0, 216.0].iter().enumerate() {
            room(&mut segs, x, 360.0, *w, 360.0, 24.0 + 12.0 * i as f64);
            room(&mut segs, x, 0.0, *w, 300.0, 30.0 + 9.0 * i as f64);
            x += w;
        }
        segs.into_iter().map(|(a, b)| ([at[0] + a[0] * k, at[1] + a[1] * k], [at[0] + b[0] * k, at[1] + b[1] * k])).collect()
    };
    let (plan_at, rcp_at, roof_at) = ([300.0, 1300.0], [300.0, 400.0], [1700.0, 1300.0]);
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let mut segs = floor(plan_at);
        segs.extend(floor(rcp_at));
        segs.extend(floor(roof_at));
        // The ceiling plan's own lines: a ceiling grid in the corridor; the roof's eaves.
        for i in 0..12 {
            let x = rcp_at[0] + 48.0 * f64::from(i);
            segs.push(([x, rcp_at[1] + 76.0], [x, rcp_at[1] + 88.0]));
        }
        segs.push(([roof_at[0] - 24.0, roof_at[1] - 24.0], [roof_at[0] + 624.0, roof_at[1] - 24.0]));
        segs.push(([roof_at[0] - 24.0, roof_at[1] + 204.0], [roof_at[0] + 624.0, roof_at[1] + 204.0]));
        for (a, b) in segs {
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 24.0).ceil().max(1.0);
            for i in 0..n as usize {
                let at = |f: f64| Vec3::new(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, 0.0);
                d.add(
                    &Space::Model,
                    Common { layer: "PDF".into(), ..Common::default() },
                    EntityKind::Line(cadaddy_doc::Line { a: at(i as f64 / n), b: at((i + 1) as f64 / n) }),
                )
                .ok();
            }
        }
        // Each view's title and scale under it.
        for (at, number, title) in [(plan_at, "1", "FLOOR PLAN"), (rcp_at, "2", "REFLECTED CEILING PLAN"), (roof_at, "3", "ROOF PLAN")] {
            for (v, x, y, h) in [
                (number, at[0] - 12.0, at[1] - 60.0, 14.0),
                (title, at[0] + 20.0, at[1] - 48.0, 14.0),
                ("SCALE:  1/4\" = 1'-0\"", at[0] + 20.0, at[1] - 64.0, 8.0),
            ] {
                d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Text(text(v, x, y, h))).ok();
            }
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [250, 1200, 950, 1520]}],
        "sheets": [{"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 2600, 1800]}]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let logged = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // A light in the ceiling plan's fourth room: in that room on the floor plan (to the
    // linework's resolution: its lines are compared a few inches apart).
    let (dx, dy) = (700.0 * k, 540.0 * k);
    let p = [rcp_at[0] + dx, rcp_at[1] + dy];
    let got = place(p, "Level 1").map(|m| m.apply(p)).unwrap_or_else(|| panic!("not placed: {:#?}", logged()));
    assert!((got[0] - plan_at[0] - dx).abs() < 6.0 && (got[1] - plan_at[1] - dy).abs() < 6.0, "{got:?}: {:#?}", logged());
    assert!(logged().iter().any(|v| v["method"] == "plan view beside the plan" && v["used"] == true), "{:#?}", logged());
    // A point in the floor plan itself stays where it is.
    let q = [plan_at[0] + dx, plan_at[1] + dy];
    assert_eq!(place(q, "Level 1").map(|m| m.apply(q)), Some(q));
    // A mark on the roof plan: another level's view, never put on the storey.
    assert_eq!(place([roof_at[0] + dx, roof_at[1] + dy], "Level 1"), None, "{:#?}", logged());
}

/// Q6679: once the build trusts its level's shell (the exterior walls close), a registered
/// trade sheet's marks on the floor plan outside the enclosed walls (a patio, an entry canopy)
/// were left out as "no registration puts this sheet's view onto its level's plan", although
/// the placer had reported the sheet's registration used: each point had to land within 5 ft of
/// the shell, and every way that placed it was refused for it. Here the shell holds the
/// building's lower part only (its upper bay a patio): the mechanical sheet's frame places it,
/// a diffuser in the patio lands there; a mark in its title strip lands off the plan and stays
/// out, said as the registered sheet's mark off the plan, never as no registration; another
/// building's sheet the placer registered nowhere is said as no registration of its view.
#[test]
fn a_registered_sheets_marks_outside_the_walls_on_the_floor_plan_are_placed_by_its_registration() {
    let (s, sp) = frame_sheets();
    let shell = vec![("Level 1".to_string(), vec![[cadaddy_geom::Vec2::new(100.0, 150.0), cadaddy_geom::Vec2::new(1300.0, 700.0)]])];
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &shell, Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let logged = || log.lock().map(|l| l.clone()).unwrap_or_default();
    let at = |p: [f64; 2]| place(p, "Level 1").map(|m| m.apply(p));
    // Inside the walls, as before.
    let inside = at([2600.0, 400.0]).unwrap_or_else(|| panic!("M-101 not placed: {:#?}", logged()));
    assert!((inside[0] - 600.0).abs() < 1.0 && (inside[1] - 400.0).abs() < 1.0, "{inside:?}");
    // In the patio, 12.5 ft past the walls, on the floor plan: placed by the same registration.
    let patio = at([2600.0, 850.0]).unwrap_or_else(|| panic!("the patio's diffuser left out: {:#?}", logged()));
    assert!((patio[0] - 600.0).abs() < 1.0 && (patio[1] - 850.0).abs() < 1.0, "{patio:?}");
    // The title strip: off the plan, left out.
    assert_eq!(at([3600.0, 500.0]), None, "{:#?}", logged());
    assert_eq!(at([4500.0, 400.0]), None, "{:#?}", logged());
    let said = logged();
    let strip = unplaced_why(&said, "M-101", "Level 1", &view_said("M-101", [3600.0, 500.0], &TitledViews::default()));
    assert!(strip.contains("M-101 is registered onto level Level 1's plan (by frame") && !strip.contains("no registration"), "{strip}");
    assert!(strip.contains("no view of M-101 its titles name"), "{strip}");
    let other = unplaced_why(
        &said,
        "E-101",
        "Level 1",
        &view_said("E-101", [4500.0, 400.0], &(vec![([4060.0, 100.0, 5450.0, 1060.0], "FLOOR PLAN".to_string())], Vec::new())),
    );
    assert!(other.starts_with("no registration puts E-101's marks there onto level Level 1's architectural plan"), "{other}");
    assert!(other.contains("E-101's view \"FLOOR PLAN\" [4060, 100, 5450, 1060]"), "{other}");
}

/// Q6679: a point on its level's plan outside the walls (a patio) is on the floor; past the
/// plan and the walls it is off the building; a level with no shell keeps all.
#[test]
fn a_point_on_its_levels_plan_outside_the_walls_is_on_the_floor() {
    let shell = vec![("Level 1".to_string(), vec![[cadaddy_geom::Vec2::new(100.0, 150.0), cadaddy_geom::Vec2::new(1300.0, 700.0)]])];
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [60, 100, 1450, 1060]},
            {"name": "Level 2", "elevation_ft": 12.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [3060, 100, 4450, 1060]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let regions = level_plan_regions(&sp);
    assert!(!off_the_floor(&shell, &regions, "Level 1", [600.0, 850.0], 12.0));
    assert!(!off_the_floor(&shell, &regions, "1", [600.0, 720.0], 12.0));
    assert!(off_the_floor(&shell, &regions, "Level 1", [1600.0, 500.0], 12.0));
    // On another level's plan is not on this one's.
    assert!(off_the_floor(&shell, &regions, "Level 1", [3600.0, 500.0], 12.0));
    assert!(!off_the_floor(&shell, &regions, "Level 2", [9000.0, 500.0], 12.0));
}

#[test]
fn a_sheet_of_another_building_in_the_same_title_block_is_not_stacked_on_the_plan() {
    let (s, sp) = frame_sheets();
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let at = |p: [f64; 2]| place(p, "Level 1").map(|m| m.apply(p));
    // The mechanical plan draws the floor plan's walls where the floor plan's sheet has them:
    // its frame holds.
    let m = at([2500.0, 400.0]).unwrap_or_else(|| panic!("M-101 not placed: {:#?}", log.lock().map(|l| l.clone())));
    assert!((m[0] - 500.0).abs() < 1.0 && (m[1] - 400.0).abs() < 1.0, "{m:?}");
    // Another building's plan in the same title block: its frame would stack it on building
    // one, and its linework lies on nothing there: left out, never built off the building.
    assert_eq!(at([4500.0, 400.0]), None, "{:#?}", log.lock().map(|l| l.clone()));
    // Building one drawn elsewhere on its page: its linework puts it where it belongs (to the
    // linework's resolution: its lines are compared a foot or two apart).
    let e = at([6560.0, 436.0]).unwrap_or_else(|| panic!("E-102 not placed: {:#?}", log.lock().map(|l| l.clone())));
    assert!((e[0] - 500.0).abs() < 15.0 && (e[1] - 400.0).abs() < 15.0, "{e:?}");
    // Another building's unit of the same type: its walls lie on the plan's, its title names
    // another building: left out.
    assert_eq!(at([10500.0, 400.0]), None, "{:#?}", log.lock().map(|l| l.clone()));
    // Each judgement is in the log with its transform and its score.
    let l = log.lock().map(|l| l.clone()).unwrap_or_default();
    assert!(
        entry_why(&l, "E-103").contains("BUILDING 1 against BUILDING 2") || entry_why(&l, "E-103").contains("BUILDING 2 against BUILDING 1"),
        "{l:#?}"
    );
    let entry = |sheet: &str, method: &str| l.iter().find(|v| v["sheet"] == sheet && v["method"] == method).cloned().unwrap_or(Value::Null);
    assert_eq!(entry("M-101", "frame")["used"], json!(true), "{l:#?}");
    assert_eq!(entry("E-101", "frame")["used"], json!(false), "{l:#?}");
    assert_eq!(entry("E-101", "none")["used"], json!(false), "{l:#?}");
    assert_eq!(entry("E-102", "linework")["used"], json!(true), "{l:#?}");
    assert!(entry("E-102", "linework")["score"].as_f64().is_some_and(|v| v >= super::super::sheetreg::FIT_F1), "{l:#?}");
    assert!(entry("E-102", "linework")["transform"]["tx"].as_f64().is_some_and(|v| (v + 6060.0).abs() < 15.0), "{l:#?}");
}

/// Q6644: a plumbing plan drawn over the whole floor plan (its background is building one's
/// walls, frame on frame) that adds more of its own than the background: pipe runs through
/// the rooms and a fixture schedule's table above the building. Most of its lines lie on no
/// wall, yet nearly all the plan's walls are on it: the frame holds, and its fixtures land.
#[test]
fn a_trade_sheet_drawing_more_of_its_own_than_its_underlay_is_placed_by_its_frame() {
    let (mut s, mut sp) = frame_sheets();
    // Two more sheets of nothing but the title block, so that building one's walls, drawn
    // on five sheets in one place, are no part of the template (most sheets of the size).
    for (x0, number) in [(12000.0, "G-001"), (14000.0, "G-002")] {
        sp.sheets.push(
            serde_json::from_value(json!({"number": number, "discipline": "G", "rect": [x0, 0.0, x0 + 1728.0, 1152.0]}))
                .unwrap_or_else(|e| panic!("{e}")),
        );
    }
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let mut line = |a: [f64; 2], b: [f64; 2]| {
            d.add(
                &Space::Model,
                Common { layer: "PDF".into(), ..Common::default() },
                EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
            )
            .ok();
        };
        for x0 in [12000.0, 14000.0] {
            for (a, b) in [
                ([20.0, 20.0], [1708.0, 20.0]),
                ([1708.0, 20.0], [1708.0, 1132.0]),
                ([1708.0, 1132.0], [20.0, 1132.0]),
                ([20.0, 1132.0], [20.0, 20.0]),
                ([1500.0, 20.0], [1500.0, 1132.0]),
                ([1500.0, 300.0], [1708.0, 300.0]),
                ([1500.0, 700.0], [1708.0, 700.0]),
            ] {
                line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
            }
        }
        // P-101's page (its left edge at 8000): building one's walls as A-101 draws them.
        let x0 = 8000.0;
        let mut walls = vec![
            ([100.0, 150.0], [1300.0, 150.0]),
            ([1300.0, 150.0], [1300.0, 900.0]),
            ([1300.0, 900.0], [100.0, 900.0]),
            ([100.0, 900.0], [100.0, 150.0]),
        ];
        walls.extend([270.0, 410.0, 620.0, 740.0, 950.0, 1100.0, 1210.0].iter().map(|x| ([*x, 150.0], [*x, 900.0])));
        walls.extend([300.0, 420.0, 610.0, 760.0].iter().map(|y| ([100.0, *y], [1300.0, *y])));
        let mut r = 7_u64;
        let mut next = |n: f64| {
            r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((r >> 33) as f64 / f64::from(1u32 << 31)) * n
        };
        for _ in 0..40 {
            let (x, y, l) = (100.0 + next(1200.0), 150.0 + next(750.0), 40.0 + next(80.0));
            if next(1.0) < 0.5 { walls.push(([x, y], [x + l, y])) } else { walls.push(([x, y], [x, y + l])) }
        }
        // The plumber's own: pipe runs along the rooms, and a schedule's table above the
        // building (its rows 8 apart, its columns 130).
        let mut own: Vec<([f64; 2], [f64; 2])> =
            (0..8).map(|i| ([130.0, 180.0 + 95.0 * f64::from(i)], [1270.0, 200.0 + 95.0 * f64::from(i)])).collect();
        own.extend((0..22).map(|i| ([120.0, 950.0 + 8.0 * f64::from(i)], [1420.0, 950.0 + 8.0 * f64::from(i)])));
        own.extend((0..11).map(|i| ([120.0 + 130.0 * f64::from(i), 950.0], [120.0 + 130.0 * f64::from(i), 1118.0])));
        for (a, b) in walls.iter().chain(own.iter()) {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    }
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let l = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // A fixture drawn in a room on the plumbing plan lands in that room, by the frame exactly.
    let p = place([8500.0, 400.0], "Level 1").map(|m| m.apply([8500.0, 400.0])).unwrap_or_else(|| panic!("P-101 not placed: {:#?}", l()));
    assert!((p[0] - 500.0).abs() < 1.0 && (p[1] - 400.0).abs() < 1.0, "{p:?}");
    let l = l();
    let frame = l.iter().find(|v| v["sheet"] == "P-101" && v["method"] == "frame").cloned().unwrap_or(Value::Null);
    // The case: little of the sheet on the plan, nearly all of the plan on the sheet.
    let (on_plan, plan_on) = (frame["linework_on_plan"].as_f64().unwrap_or(1.0), frame["plan_on_linework"].as_f64().unwrap_or(0.0));
    assert!(on_plan < super::super::sheetreg::FRAME_SHARE && plan_on >= 0.9, "{on_plan} {plan_on}: {l:#?}");
    assert_eq!(frame["used"], json!(true), "{l:#?}");
    // Another building's sheet in the same frame is still left out, and the mechanical plan
    // still placed.
    assert!(place([4500.0, 400.0], "Level 1").is_none(), "{l:#?}");
    assert!(place([2500.0, 400.0], "Level 1").is_some(), "{l:#?}");
}

/// Q6640: a trade sheet that prints two plan views of the floor side by side (a power plan
/// and a lighting plan, each titled, joined by a rule along their tops), no tags, grids or
/// frame to place it by. The whole sheet is twice the plan's width, so its linework had
/// nothing to weigh against the plan at the plan's scale, and its views, joined, made one
/// block: every device was left out. Each plan view is fitted on its own; a view of another
/// floor isn't put on this one.
#[test]
fn a_trade_sheet_of_two_plan_views_is_fitted_view_by_view() {
    let mut s = crate::Session::new();
    // A 200' x 60' floor: two rows of rooms of different sizes and door places either side
    // of a corridor; the floor above (the mezzanine) another plan of rooms.
    let floor = |at: [f64; 2], widths: &[f64]| -> Vec<([f64; 2], [f64; 2])> {
        let total: f64 = widths.iter().sum();
        let mut segs = vec![([0.0, 0.0], [total, 0.0]), ([0.0, 720.0], [total, 720.0])];
        let room = |segs: &mut Vec<([f64; 2], [f64; 2])>, x: f64, y: f64, w: f64, h: f64, door: f64| {
            segs.extend([
                ([x, y], [x + door, y]),
                ([x + door + 36.0, y], [x + w, y]),
                ([x + w, y], [x + w, y + h]),
                ([x + w, y + h], [x, y + h]),
                ([x, y + h], [x, y]),
            ]);
        };
        let mut x = 0.0;
        for (i, w) in widths.iter().enumerate() {
            room(&mut segs, x, 360.0, *w, 360.0, 24.0 + 12.0 * i as f64);
            room(&mut segs, x, 0.0, *w, 300.0, 30.0 + 9.0 * i as f64);
            x += w;
        }
        segs.into_iter().map(|(a, b)| ([at[0] + a[0], at[1] + a[1]], [at[0] + b[0], at[1] + b[1]])).collect()
    };
    let ground: &[f64] = &[180.0, 240.0, 156.0, 300.0, 204.0, 168.0, 276.0, 192.0, 228.0, 216.0];
    let upper: &[f64] = &[420.0, 132.0, 348.0, 288.0, 156.0, 516.0, 300.0, 240.0];
    // Sheets of one title block 10000 apart (6000 x 2000): the two levels' plans, the
    // electrical sheet, a sheet of the two floors' power plans, and two of the title block
    // alone (so that the title block is the sheets' template).
    let (power_at, light_at) = ([20500.0, 900.0], [23300.0, 900.0]);
    let (upper_at, lower_at) = ([30500.0, 900.0], [33300.0, 900.0]);
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let mut one_stroke = |a: [f64; 2], b: [f64; 2]| {
            d.add(
                &Space::Model,
                Common { layer: "PDF".into(), ..Common::default() },
                EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
            )
            .ok();
        };
        // The title block's border and rules, each one stroke; and the rule along the views'
        // tops that joins E-501's and E-502's views into one block of linework.
        let mut frame: Vec<([f64; 2], [f64; 2])> = vec![([20300.0, 1650.0], [25900.0, 1650.0]), ([30300.0, 1650.0], [35900.0, 1650.0])];
        for x0 in [0.0, 10000.0, 20000.0, 30000.0, 40000.0, 50000.0, 60000.0] {
            frame.extend([
                ([x0 + 20.0, 20.0], [x0 + 5980.0, 20.0]),
                ([x0 + 5980.0, 20.0], [x0 + 5980.0, 1980.0]),
                ([x0 + 5980.0, 1980.0], [x0 + 20.0, 1980.0]),
                ([x0 + 20.0, 1980.0], [x0 + 20.0, 20.0]),
                ([x0 + 5700.0, 20.0], [x0 + 5700.0, 1980.0]),
                ([x0 + 5700.0, 600.0], [x0 + 5980.0, 600.0]),
                ([x0 + 5700.0, 1300.0], [x0 + 5980.0, 1300.0]),
            ]);
        }
        for (a, b) in frame {
            one_stroke(a, b);
        }
        let mut segs = floor([400.0, 800.0], ground);
        segs.extend(floor([10400.0, 800.0], upper));
        segs.extend(floor(power_at, ground));
        segs.extend(floor(light_at, ground));
        segs.extend(floor(upper_at, upper));
        segs.extend(floor(lower_at, ground));
        // E-503: E-501's two views again, untitled and not joined.
        segs.extend(floor([power_at[0] + 40000.0, power_at[1]], ground));
        segs.extend(floor([light_at[0] + 40000.0, light_at[1]], ground));
        // The lighting plans' own lines: fixtures in the rooms.
        for x0 in [light_at[0], light_at[0] + 40000.0] {
            for i in 0..20 {
                let (x, y) = (x0 + 60.0 + 115.0 * f64::from(i), light_at[1] + 150.0 + 380.0 * f64::from(i % 2));
                segs.extend([([x, y], [x + 48.0, y]), ([x + 48.0, y], [x + 48.0, y + 24.0]), ([x + 48.0, y + 24.0], [x, y + 24.0])]);
            }
        }
        // Each wall in 2' strokes, as a print's linework comes in.
        for (a, b) in segs {
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 24.0).ceil().max(1.0);
            for i in 0..n as usize {
                let at = |f: f64| Vec3::new(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, 0.0);
                d.add(
                    &Space::Model,
                    Common { layer: "PDF".into(), ..Common::default() },
                    EntityKind::Line(cadaddy_doc::Line { a: at(i as f64 / n), b: at((i + 1) as f64 / n) }),
                )
                .ok();
            }
        }
        // Each view's title and scale under it.
        for (at, number, title) in [
            ([400.0, 800.0], "1", "FIRST FLOOR PLAN"),
            ([10400.0, 800.0], "1", "MEZZANINE FLOOR PLAN"),
            (power_at, "1", "POWER PLAN"),
            (light_at, "2", "LIGHTING PLAN"),
            (upper_at, "1", "MEZZANINE POWER PLAN"),
            (lower_at, "2", "FIRST FLOOR POWER PLAN"),
        ] {
            for (v, x, y, h) in [
                (number, at[0] - 30.0, at[1] - 70.0, 24.0),
                (title, at[0] + 40.0, at[1] - 56.0, 24.0),
                ("SCALE:  1/4\" = 1'-0\"", at[0] + 40.0, at[1] - 84.0, 12.0),
            ] {
                d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Text(text(v, x, y, h))).ok();
            }
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [350, 750, 2850, 1570]},
            {"name": "Mezzanine", "elevation_ft": 12.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [10350, 750, 12850, 1570]}
        ],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 6000, 2000]},
            {"number": "A-102", "discipline": "A", "level": "Mezzanine", "rect": [10000, 0, 16000, 2000]},
            {"number": "E-501", "discipline": "E", "level": "Level 1", "rect": [20000, 0, 26000, 2000]},
            {"number": "E-502", "discipline": "E", "level": "Mezzanine", "rect": [30000, 0, 36000, 2000]},
            {"number": "Z-001", "discipline": "G", "rect": [40000, 0, 46000, 2000]},
            {"number": "Z-002", "discipline": "G", "rect": [50000, 0, 56000, 2000]},
            {"number": "E-503", "discipline": "E", "level": "Level 1", "rect": [60000, 0, 66000, 2000]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let logged = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // A receptacle in the power plan's fourth room and a light in the lighting plan's: each in
    // that room on the floor plan (to the linework's resolution: its lines are sampled and
    // compared 2' apart; Q6966: with the floors the sheets draw in one place kept in their views,
    // never their template, the views' fits land 18" off in y where they landed 15" off).
    let near = 24.0;
    let (dx, dy) = (700.0, 540.0);
    for at in [power_at, light_at] {
        let p = [at[0] + dx, at[1] + dy];
        let got = place(p, "Level 1").map(|m| m.apply(p)).unwrap_or_else(|| panic!("{p:?} not placed: {:#?}", logged()));
        assert!((got[0] - 400.0 - dx).abs() < near && (got[1] - 800.0 - dy).abs() < near, "{got:?}: {:#?}", logged());
    }
    let l = logged();
    // The whole sheet had nothing to weigh, and the log says how many points each side had.
    let whole = l.iter().find(|v| v["sheet"] == "E-501" && v["method"] == "none").cloned().unwrap_or(Value::Null);
    assert!(whole["linework"].as_str().is_some_and(|w| w.contains("nothing to weigh") && w.contains("sheet points")), "{l:#?}");
    // The power plan's own fit is in the log: its title, its region, its points and the
    // plan's (the lighting plan lies on E-503's, which its blocks placed).
    assert!(
        l.iter().any(|v| v["sheet"] == "E-501"
            && v["method"] == "linework view"
            && v["view"] == "POWER PLAN"
            && v["used"] == true
            && v["region"].is_array()
            && v["view_points"].as_u64().is_some_and(|n| n >= 200)
            && v["plan_points"].as_u64().is_some_and(|n| n >= 200)),
        "{l:#?}"
    );
    // The same two views untitled and apart: the bigger block placed the sheet, and the other
    // view's devices were left off the building; each block is now a view of its own.
    for at in [power_at, light_at] {
        let p = [at[0] + 40000.0 + dx, at[1] + dy];
        let got = place(p, "Level 1").map(|m| m.apply(p)).unwrap_or_else(|| panic!("{p:?} not placed: {:#?}", logged()));
        assert!((got[0] - 400.0 - dx).abs() < near && (got[1] - 800.0 - dy).abs() < near, "{got:?}: {:#?}", logged());
    }
    assert!(
        logged().iter().any(|v| v["sheet"] == "E-503" && v["method"] == "linework view" && v["view"].is_null() && v["used"] == true),
        "{:#?}",
        logged()
    );
    // A sheet of two floors' plans filed on the mezzanine: the mezzanine's view lands on the
    // mezzanine's plan; the floor below's view is never put on the mezzanine.
    let p = [upper_at[0] + 600.0, upper_at[1] + 540.0];
    let got = place(p, "Mezzanine").map(|m| m.apply(p)).unwrap_or_else(|| panic!("{p:?} not placed: {:#?}", logged()));
    assert!((got[0] - 10400.0 - 600.0).abs() < near && (got[1] - 800.0 - 540.0).abs() < near, "{got:?}: {:#?}", logged());
    let q = [lower_at[0] + dx, lower_at[1] + dy];
    assert_eq!(place(q, "Mezzanine"), None, "{:#?}", logged());
    // Its view given to its own level (as the job splits a sheet of several levels' plans), it
    // lands on that level's plan.
    let got = place(q, "Level 1").map(|m| m.apply(q)).unwrap_or_else(|| panic!("{q:?} not placed: {:#?}", logged()));
    assert!((got[0] - 400.0 - dx).abs() < near && (got[1] - 800.0 - dy).abs() < near, "{got:?}: {:#?}", logged());
    // A view the sheet map registered on the overall plan (by the box round it) goes where
    // that registration puts it, not where its own linework would.
    let registered = EnlargedFit {
        sheet: "E-501".into(),
        reach: [power_at[0] - 100.0, power_at[1] - 100.0, power_at[0] + 2300.0, power_at[1] + 800.0],
        inner: Vec::new(),
        fit: cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [400.0 - power_at[0] + 60.0, 800.0 - power_at[1]]),
        level: String::new(),
    };
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], vec![registered], &[], "A", &SheetViews::default(), Default::default());
    let p = [power_at[0] + dx, power_at[1] + dy];
    let got = place(p, "Level 1").map(|m| m.apply(p)).unwrap_or_else(|| panic!("{p:?} not placed: {:#?}", log.lock().map(|l| l.clone())));
    assert!((got[0] - 400.0 - dx - 60.0).abs() < 1.0 && (got[1] - 800.0 - dy).abs() < 1.0, "{got:?}");
    // A view the sheet map registered for a level (its callout drawn on that level's plan), on a
    // sheet whose other views are titled for other levels (an equipment room's enlarged plan
    // among every floor's room views, Q6958): placed onto that level by its registration, and
    // onto no other level.
    let q = [lower_at[0] + dx, lower_at[1] + dy];
    let view_of = |level: &str| EnlargedFit {
        sheet: "E-502".into(),
        reach: [lower_at[0] - 100.0, lower_at[1] - 100.0, lower_at[0] + 2300.0, lower_at[1] + 800.0],
        inner: Vec::new(),
        fit: cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [10400.0 - lower_at[0], 800.0 - lower_at[1]]),
        level: level.into(),
    };
    let (place, log) = arch_placer(
        s.doc().unwrap_or_else(|e| panic!("{e}")),
        &sp,
        &[],
        vec![view_of("Mezzanine")],
        &[],
        "A",
        &SheetViews::default(),
        Default::default(),
    );
    let got = place(q, "Mezzanine").map(|m| m.apply(q)).unwrap_or_else(|| panic!("{q:?} not placed: {:#?}", log.lock().map(|l| l.clone())));
    assert!((got[0] - 10400.0 - dx).abs() < 1.0 && (got[1] - 800.0 - dy).abs() < 1.0, "{got:?}");
    let (place, _) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], vec![view_of("1")], &[], "A", &SheetViews::default(), Default::default());
    assert_eq!(place(q, "Mezzanine"), None);
    // A view titled as one of the job's room types is a typical room's plan (stamped into the
    // rooms of its type, Q6159): never fitted onto the floor as a view of its own.
    let power = BTreeSet::from(["POWER".to_string()]);
    let (place, log) = arch_placer(
        s.doc().unwrap_or_else(|e| panic!("{e}")),
        &sp,
        &[],
        Vec::new(),
        &[],
        "A",
        &SheetViews::default(),
        (BTreeSet::from([power.clone()]), power),
    );
    let p = [power_at[0] + dx, power_at[1] + dy];
    assert_eq!(place(p, "Level 1"), None, "{:#?}", log.lock().map(|l| l.clone()));
}

/// fix-plan-scale-ratio-none-means-one: a trade's sheet whose import recorded no plan print
/// scale (one scale note: it stands at the job's units per foot) is fitted onto a level's plan
/// that came in at half the job's units per foot at their ratio, a half, and its work is
/// placed; before the fix it was tried one to one, found no fit and was left out. A plan and
/// a sheet both at the job's scale stay one to one; the log says the ratio each fit was tried at.
#[test]
fn a_sheet_of_one_scale_note_fits_an_off_scale_plan_at_their_ratio() {
    let (s, sp) = off_scale_plan_sheets(1.0, 2.0);
    let (place, log) = arch_placer(
        s.doc().unwrap_or_else(|e| panic!("{e}")),
        &sp,
        &[],
        Vec::new(),
        &[("A-401".to_string(), 6.0)],
        "A",
        &SheetViews::default(),
        Default::default(),
    );
    let at = |p: [f64; 2]| place(p, "Roof").map(|m| m.apply(p));
    let l = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // The trade sheet's (500, 400) of the walls, drawn twice the plan's size.
    let m = at([5000.0, 800.0]).unwrap_or_else(|| panic!("M-401 not placed: {:#?}", l()));
    assert!((m[0] - 500.0).abs() < 15.0 && (m[1] - 400.0).abs() < 15.0, "{m:?}");
    let entry = |sheet: &str| l().into_iter().find(|v| v["sheet"] == sheet && v["method"] == "linework").unwrap_or(Value::Null);
    assert_eq!(entry("M-401")["used"], json!(true), "{:#?}", l());
    assert_eq!(entry("M-401")["ratio"], json!(0.5), "{:#?}", l());
    assert!(entry("M-401")["scale"].as_f64().is_some_and(|k| (k - 0.5).abs() < 0.02), "{:#?}", l());

    // Both at the job's scale: one to one, as before.
    let (s, sp) = off_scale_plan_sheets(1.0, 1.0);
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let p = [4500.0, 400.0];
    let m = place(p, "Roof").map(|m| m.apply(p)).unwrap_or_else(|| panic!("M-401 not placed: {:#?}", log.lock().map(|l| l.clone())));
    assert!((m[0] - 500.0).abs() < 15.0 && (m[1] - 400.0).abs() < 15.0, "{m:?}");
}

/// Q6801: one consultant's lighting and power plans draw the floor's background in the same
/// spot of their pages. The level's plan sheet draws the floor twice (its plan, and the same
/// walls again above it, off the building: a key plan at the plan's scale), each with lines
/// of its own beside it. The power plan's own lines beside the floor match the plan's, so its
/// linework fit lands; the lighting plan's match those beside the copy, so its own fit is
/// decisive and lands every device off the building. The lighting plan takes the power
/// plan's placement instead; the power plan keeps its own.
#[test]
fn a_sheet_whose_own_fit_lands_off_the_building_takes_its_same_background_siblings_placement() {
    let mut s = crate::Session::new();
    let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        d.add(
            &Space::Model,
            Common { layer: "PDF".into(), ..Common::default() },
            EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
        )
        .ok();
    };
    // The floor's walls: outline, partitions at uneven spacing and short stubs by a fixed
    // sequence (it fits itself in one place only).
    let mut walls: Vec<([f64; 2], [f64; 2])> = vec![
        ([100.0, 150.0], [1300.0, 150.0]),
        ([1300.0, 150.0], [1300.0, 750.0]),
        ([1300.0, 750.0], [100.0, 750.0]),
        ([100.0, 750.0], [100.0, 150.0]),
    ];
    walls.extend([270.0, 410.0, 620.0, 740.0, 950.0, 1100.0, 1210.0].map(|x| ([x, 150.0], [x, 750.0])));
    walls.extend([300.0, 420.0, 610.0].map(|y| ([100.0, y], [1300.0, y])));
    let mut r: u64 = 7;
    let mut next = |n: f64| {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((r >> 33) as f64 / f64::from(1u32 << 31)) * n
    };
    for _ in 0..40 {
        let (x, y, l) = (100.0 + next(1200.0), 150.0 + next(600.0), 40.0 + next(80.0));
        walls.push(if next(1.0) < 0.5 { ([x, y], [x + l, y]) } else { ([x, y], [x, y + l]) });
    }
    // Beside the floor: level lines (a canopy's edges); beside its copy, upright ones.
    let beside: Vec<([f64; 2], [f64; 2])> = [200.0, 340.0, 470.0, 690.0].iter().map(|y| ([1500.0, *y], [2000.0, *y])).collect();
    let beside_copy: Vec<([f64; 2], [f64; 2])> = [1540.0, 1690.0, 1810.0, 1960.0].iter().map(|x| ([*x, 1050.0], [*x, 1550.0])).collect();
    let up = 900.0;
    let moved = |segs: &[([f64; 2], [f64; 2])], dx: f64, dy: f64| -> Vec<([f64; 2], [f64; 2])> {
        segs.iter().map(|(a, b)| ([a[0] + dx, a[1] + dy], [b[0] + dx, b[1] + dy])).collect()
    };
    // (sheet's left edge, its lines). The trade sheets draw the floor 150 right and 100 up of
    // where the plan sheet does (another page layout: their frame puts nothing on the plan).
    let (sx, sy) = (150.0, 100.0);
    let mut plan = walls.clone();
    plan.extend(moved(&walls, 0.0, up));
    plan.extend(beside.iter().copied());
    plan.extend(beside_copy.iter().copied());
    let mut power = moved(&walls, sx, sy);
    power.extend(moved(&beside, sx, sy));
    let mut lighting = moved(&walls, sx, sy);
    lighting.extend(moved(&beside_copy, sx, sy - up));
    let sheets: [(f64, Vec<([f64; 2], [f64; 2])>); 5] =
        [(0.0, plan), (4000.0, power), (8000.0, lighting), (12000.0, Vec::new()), (16000.0, Vec::new())];
    for (x0, own) in &sheets {
        // The title block: a border, the title strip and its boxes.
        for (a, b) in [
            ([20.0, 20.0], [2980.0, 20.0]),
            ([2980.0, 20.0], [2980.0, 1980.0]),
            ([2980.0, 1980.0], [20.0, 1980.0]),
            ([20.0, 1980.0], [20.0, 20.0]),
            ([2700.0, 20.0], [2700.0, 1980.0]),
            ([2700.0, 600.0], [2980.0, 600.0]),
            ([2700.0, 1300.0], [2980.0, 1300.0]),
        ] {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        for (a, b) in own {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [60, 100, 2300, 1700]}],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 3000, 2000]},
            {"number": "E-111", "discipline": "E", "level": "Level 1", "rect": [4000, 0, 7000, 2000]},
            {"number": "E-121", "discipline": "E", "level": "Level 1", "rect": [8000, 0, 11000, 2000]},
            {"number": "P-101", "discipline": "P", "level": "Level 1", "rect": [12000, 0, 15000, 2000]},
            {"number": "M-101", "discipline": "M", "level": "Level 1", "rect": [16000, 0, 19000, 2000]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let shells = vec![("Level 1".to_string(), vec![[cadaddy_geom::Vec2::new(100.0, 150.0), cadaddy_geom::Vec2::new(1300.0, 750.0)]])];
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &shells, Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let l = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // A luminaire drawn at the floor's (700, 450) on each trade sheet.
    let on = |x0: f64| [x0 + 700.0 + sx, 450.0 + sy];
    let at = |p: [f64; 2]| place(p, "Level 1").map(|m| m.apply(p));
    let power_at = at(on(4000.0)).unwrap_or_else(|| panic!("E-111 not placed: {:#?}", l()));
    assert!((power_at[0] - 700.0).abs() < 15.0 && (power_at[1] - 450.0).abs() < 15.0, "{power_at:?}");
    // The lighting plan's own fit is decisive, and lands on the copy above the floor.
    let own = l().into_iter().find(|v| v["sheet"] == "E-121" && v["method"] == "linework").unwrap_or(Value::Null);
    let lighting_at = at(on(8000.0)).unwrap_or_else(|| panic!("E-121 not placed (its own fit {own:#?}): {:#?}", l()));
    assert!((lighting_at[0] - 700.0).abs() < 15.0 && (lighting_at[1] - 450.0).abs() < 15.0, "{lighting_at:?}: {:#?}", l());
    let own = l().into_iter().find(|v| v["sheet"] == "E-121" && v["method"] == "linework").unwrap_or(Value::Null);
    assert!(own["transform"]["ty"].as_f64().is_some_and(|ty| (ty - (up - sy)).abs() < 15.0), "its own fit is the copy's: {own:#?}");
    let sibling = l().into_iter().find(|v| v["sheet"] == "E-121" && v["method"] == "sibling").unwrap_or(Value::Null);
    assert_eq!(sibling["onto"], json!("E-111"), "{:#?}", l());
    assert_eq!(sibling["own_fit"]["used"], json!(false), "{sibling:#?}");
    assert!(sibling["on_building"].as_f64() > sibling["own_fit"]["on_building"].as_f64(), "{sibling:#?}");
    // The power plan keeps its own fit: no sibling placement for it.
    assert!(!l().iter().any(|v| v["sheet"] == "E-111" && v["method"] == "sibling"), "{:#?}", l());
}

#[test]
fn a_sibling_beats_an_own_fit_only_landing_twice_as_much_and_clearly_more() {
    assert!(sibling_lands_better(Some(0.35), 0.94));
    assert!(sibling_lands_better(Some(0.0), 0.3));
    // Near each other: the sheet's own fit stays.
    assert!(!sibling_lands_better(Some(0.5), 0.65));
    assert!(!sibling_lands_better(Some(0.1), 0.19));
    // Twice as much, but a few points only.
    assert!(!sibling_lands_better(Some(0.05), 0.15));
    // Too little linework to tell.
    assert!(!sibling_lands_better(None, 1.0));
}

#[test]
fn a_fit_on_a_few_tags_must_be_one_to_one_and_square() {
    // Many tags: a sheet a little off its printed scale or turned a little.
    assert!(tag_fit_holds(26, 1.0, 0.5));
    assert!(tag_fit_holds(10, 0.975, 0.6));
    assert!(tag_fit_holds(16, 0.996, -1.2));
    // A few: only one to one and square.
    assert!(tag_fit_holds(5, 1.01, 0.4));
    assert!(!tag_fit_holds(5, 1.112, 2.9));
    assert!(!tag_fit_holds(6, 1.0, 2.0));
    assert!(!tag_fit_holds(7, 0.93, 0.0));
    assert_eq!(tag_fit_why_not(5, 1.112, 1.0), Some("a few tags that need a stretch or a turn"));
    // A quarter turn is square (a sheet drawn turned); many tags are their own word.
    assert!(tag_fit_holds(5, 1.0, 90.2));
    assert!(tag_fit_holds(12, 1.0, 4.0));
    // Too few, too far off, or not a number: never.
    assert!(!tag_fit_holds(3, 1.0, 0.0));
    assert!(!tag_fit_holds(40, 1.3, 0.0));
    assert!(!tag_fit_holds(40, f64::NAN, 0.0));
    assert!(!tag_fit_holds(5, 1.0, f64::NAN));
}

/// Q6159: a typical room's view is one whose title names a room type the job's rooms carry (or
/// says it is a unit's, a typical one or a room's), whatever the types are called.
#[test]
fn a_room_view_is_known_by_the_jobs_room_types() {
    let names = ["STUDIO KING", "STUDIO KING", "LOFT", "LOFT", "LOBBY"];
    let rooms: Vec<JobRoom> = names
        .iter()
        .map(|n| {
            (
                n.to_string(),
                "2".to_string(),
                vec![cadaddy_geom::Vec2::new(0.0, 0.0), cadaddy_geom::Vec2::new(1.0, 0.0), cadaddy_geom::Vec2::new(1.0, 1.0)],
                String::new(),
            )
        })
        .collect();
    let (types, vocabulary) = room_types(&rooms);
    let is = |t: &str| room_view(t, &types, &vocabulary);
    assert!(is("ENLARGED STUDIO KING") && is("POWER PLAN - LOFT") && is("TYPICAL UNIT PLAN"));
    assert!(!is("ENLARGED LOBBY"), "one lobby is no type");
    assert!(!is("ENLARGED PLAN - LEVEL 2 EAST") && !is("ELECTRICAL - 1ST FLOOR - CORE AREA"));
}

#[test]
fn a_typical_rooms_device_lands_at_the_same_place_in_each_room() {
    // A 12' x 24' view (inches) and a room the same way round, then one turned a quarter.
    let view = [0.0, 0.0, 144.0, 288.0];
    assert_eq!(into_room([36.0, 72.0], view, [1000.0, 0.0, 1144.0, 288.0]), Some([1036.0, 72.0]));
    assert_eq!(into_room([36.0, 72.0], view, [0.0, 0.0, 288.0, 144.0]), Some([72.0, 108.0]));
    assert_eq!(into_room([36.0, 72.0], [0.0, 0.0, 0.0, 288.0], view), None);
}

#[test]
fn a_typical_view_goes_into_each_room_the_way_its_doors_face() {
    use cadaddy_geom::Vec2;
    // A 12' x 24' unit drawn entry-down: its entry door's hinge at (24, 6), the bath door's at
    // (110, 60), a receptacle at (6, 200) on the west wall by the window end.
    let view = [0.0, 0.0, 144.0, 288.0];
    let swings = [Vec2::new(24.0, 6.0), Vec2::new(110.0, 60.0)];
    // Across the corridor the same unit faces the other way: turned half round.
    let room = [1000.0, 0.0, 1144.0, 288.0];
    let turned: Vec<Vec2> = swings.iter().map(|h| Vec2::new(room[0] + room[2] - room[0] - h.x, room[1] + 288.0 - h.y)).collect();
    let k = room_turn(view, room, &swings, &turned);
    assert_eq!(k, 2);
    assert_eq!(into_room_turned([6.0, 200.0], view, room, k), Some([1138.0, 88.0]), "on the east wall, by the window end");
    // Its mirror twin beside it (the entry hinge on the other side): mirrored.
    let mirrored: Vec<Vec2> = swings.iter().map(|h| Vec2::new(room[0] + 144.0 - h.x, h.y)).collect();
    let k = room_turn(view, room, &swings, &mirrored);
    assert_eq!(into_room_turned([24.0, 6.0], view, room, k), Some([1120.0, 6.0]), "turn {k}");
    // No swings to go by: the plain way.
    assert_eq!(room_turn(view, room, &[], &turned), 0);
}

#[test]
fn a_registered_views_devices_move_by_where_they_are() {
    use cadaddy_mepfix::printlinks::{Enlarged, SheetLinks};
    let view = |title: &str, reach: [f64; 4], handles: &[&str]| Enlarged {
        sheet: "E-6".into(),
        title: title.into(),
        level: "1".into(),
        registered: true,
        devices: handles.len(),
        device_handles: handles.iter().map(|h| h.to_string()).collect(),
        fit: Some(cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [1000.0, 0.0])),
        reach: Some(reach),
        ..Enlarged::default()
    };
    let links = SheetLinks {
        enlarged: vec![
            view("1ST FLOOR - CORE AREA", [0.0, 0.0, 100.0, 100.0], &["10"]),
            view("ENLARGED STUDIO", [200.0, 0.0, 300.0, 100.0], &["20"]),
        ],
        ..SheetLinks::default()
    };
    let dv = |tag: &str, handle: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: "E-6".into(),
        level: "1".into(),
        handle: handle.into(),
        ..Default::default()
    };
    let mut census = DeviceCensus {
        placed: vec![
            dv("A", "10", [10.0, 10.0]),
            // A switch read at its designation (no symbol), in the core area: it moves too.
            dv("SD", "", [20.0, 20.0]),
            // Outside every view: stays.
            dv("J", "", [150.0, 50.0]),
            // In a typical room's view (the job's rooms are studios): left for the stamping,
            // its symbols too.
            dv("SD", "", [250.0, 50.0]),
            dv("A", "20", [260.0, 40.0]),
        ],
        ..DeviceCensus::default()
    };
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let room =
        |n: &str, x: f64| json!({"name": "STUDIO", "number": n, "level": "1", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("101", 5000.0), room("102", 5200.0)]}));
    }
    let (moved, _) = enlarged_authority(&job, &links, &mut census);
    assert_eq!(moved, 2);
    let at: Vec<[f64; 2]> = census.placed.iter().map(|d| d.at).collect();
    assert_eq!(at, [[1010.0, 10.0], [1020.0, 20.0], [150.0, 50.0], [250.0, 50.0], [260.0, 40.0]]);
}

/// Q6250: a typical view laid 15" off by the floor's lines goes onto the room's outline: its
/// inner faces meet the room's, not its walls' outer faces or the furniture.
#[test]
fn a_rooms_outline_sets_a_typical_views_offset() {
    use cadaddy_geom::Vec2;
    let mut pts: Vec<Vec2> = Vec::new();
    let mut rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let c = [Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        for (a, b) in c.iter().zip(c.iter().cycle().skip(1)) {
            for i in 0..=24 {
                pts.push(*a + (*b - *a) * (f64::from(i) / 24.0));
            }
        }
    };
    rect(0.0, 0.0, 144.0, 288.0); // the inner faces
    rect(-6.0, -6.0, 150.0, 294.0); // the walls' outer faces
    rect(30.0, 100.0, 90.0, 180.0); // a bed
    let from = Vec2::new(72.0, 144.0);
    let room = [Vec2::new(5000.0, 1000.0), Vec2::new(5144.0, 1000.0), Vec2::new(5144.0, 1288.0), Vec2::new(5000.0, 1288.0)];
    let right = Vec2::new(5072.0, 1144.0);
    let off = RoomFit { k: 0, from, to: right + Vec2::new(15.0, -13.0), rigid: true, fine: None, ties: 0 };
    let got = outline_fit(off, &pts, &room, 24.0, 0.5);
    assert!(got.to.dist(right) < 0.5, "{:?}", got.to);
    // Turned half round, the same.
    let turned = RoomFit { k: 2, ..off };
    assert!(outline_fit(turned, &pts, &room, 24.0, 0.5).to.dist(right) < 0.5);
    // An outline that says nothing (too few corners): the fit as it was.
    assert_eq!(outline_fit(off, &pts, &room[..2], 24.0, 0.5).to, off.to);
}

#[test]
fn a_one_room_plans_room_whose_trace_leaked_is_laid_round_its_tag() {
    use cadaddy_doc::{Drawing, Line};
    use cadaddy_geom::Vec2;
    let mut d = Drawing::default();
    let mut line = |a: Vec2, b: Vec2| {
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) })).ok();
    };
    // The room (12' x 27') in its own terms: its walls, a partition and a box in a corner.
    let room: [((f64, f64), (f64, f64)); 9] = [
        ((0.0, 0.0), (144.0, 0.0)),
        ((144.0, 0.0), (144.0, 324.0)),
        ((144.0, 324.0), (0.0, 324.0)),
        ((0.0, 324.0), (0.0, 0.0)),
        ((0.0, 100.0), (90.0, 100.0)),
        ((100.0, 250.0), (130.0, 250.0)),
        ((130.0, 250.0), (130.0, 300.0)),
        ((130.0, 300.0), (100.0, 300.0)),
        ((100.0, 300.0), (100.0, 250.0)),
    ];
    // On the floor plan at (5000, 1000), a plain room beside it; on the one-room plan a
    // quarter turned, far off on its sheet.
    let plan = |p: (f64, f64)| Vec2::new(5000.0 + p.0, 1000.0 + p.1);
    let sheet = |p: (f64, f64)| Vec2::new(20_000.0 + p.1, 144.0 - p.0);
    for (a, b) in room {
        line(plan(a), plan(b));
        line(sheet(a), sheet(b));
    }
    for (a, b) in [((4850.0, 1000.0), (4994.0, 1000.0)), ((4994.0, 1000.0), (4994.0, 1324.0)), ((4994.0, 1324.0), (4850.0, 1324.0))] {
        line(Vec2::new(a.0, a.1), Vec2::new(b.0, b.1));
    }
    let view = [19_980.0, -20.0, 20_344.0, 164.0];
    let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = super::super::bspec::plan_objects(&d)
        .into_iter()
        .filter(|e| super::super::bspec::centre(&d, e).is_some_and(|c| c.x >= view[0] && c.x <= view[2] && c.y >= view[1] && c.y <= view[3]))
        .collect();
    let lines = super::super::grids::line_samples(&mine, 12.0);
    let unit = [20_000.0, 0.0, 20_324.0, 144.0];
    // The trace ran out under the tag into the rooms beside it: wider than the view either way.
    let leaked = [4500.0, 900.0, 5150.0, 1100.0];
    let tag = Vec2::new(5050.0, 1150.0);
    let (fit, outline) = one_room_round_its_tag(&d, &lines, view, unit, leaked, tag, 36.0, 6.0).expect("laid round its tag");
    let b = outline.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
        [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
    });
    for (got, want) in b.iter().zip([5000.0, 1000.0, 5144.0, 1324.0]) {
        assert!((got - want).abs() <= 6.0, "{b:?} for {fit:?}");
    }
    // The box in the room's corner lands on the plan's box.
    let q = place_in_room([20_275.0, 29.0], view, b, fit).expect("rigid");
    assert!(plan((115.0, 275.0)).dist(Vec2::new(q[0], q[1])) <= 6.0, "{q:?}");
    // A trace the view could draw is the room's outline: left alone.
    assert!(one_room_round_its_tag(&d, &lines, view, unit, [5000.0, 1000.0, 5144.0, 1324.0], tag, 36.0, 6.0).is_none());
}

#[test]
fn a_rooms_point_goes_back_to_the_view_for_every_turn() {
    // Room to view to another room: each of the eight turns undone exactly.
    let view = [0.0, 0.0, 144.0, 288.0];
    for k in 0..8u8 {
        let fit =
            RoomFit { k, from: cadaddy_geom::Vec2::new(72.0, 144.0), to: cadaddy_geom::Vec2::new(10_072.0, 144.0), rigid: true, fine: None, ties: 0 };
        for p in [[10.0, 20.0], [130.0, 270.0], [72.0, 0.0]] {
            let q = place_in_room(p, view, [10_000.0, 0.0, 10_144.0, 288.0], fit).unwrap();
            let back = view_point(q, fit).unwrap();
            assert!((back[0] - p[0]).abs() < 1e-9 && (back[1] - p[1]).abs() < 1e-9, "k {k}: {p:?} -> {q:?} -> {back:?}");
        }
    }
    // A fit by shares of the box can't be undone.
    let loose = RoomFit { k: 0, from: cadaddy_geom::Vec2::new(0.0, 0.0), to: cadaddy_geom::Vec2::new(0.0, 0.0), rigid: false, fine: None, ties: 0 };
    assert!(view_point([1.0, 1.0], loose).is_none());
}

/// Q6887: a mezzanine's lighting plan, its one titled view, printed beside its schedules (a
/// table a few feet off the plan), and a kitchen equipment sheet filed on the mezzanine for the
/// small mezzanine view it prints beside the floor below's kitchen plan. The lighting sheet was
/// the whole sheet's linework (nothing to weigh against the small plan, its plan and schedules one
/// block, its one view taking all of it): every device was left out. The kitchen sheet's frame
/// laid its kitchen plan on the mezzanine's walls (the mezzanine sits over a part of the floor
/// and shares its walls). Now the lighting plan is fitted on its own extent, the mezzanine's
/// equipment view by itself, and the kitchen plan never goes onto the mezzanine.
#[test]
fn a_level_is_registered_by_the_view_its_title_names_never_by_another_levels_plan() {
    let mut s = crate::Session::new();
    // A floor of rooms either side of a line, each of its own width and door place.
    let floor = |at: [f64; 2], widths: &[f64]| -> Vec<([f64; 2], [f64; 2])> {
        let total: f64 = widths.iter().sum();
        let mut segs = vec![([0.0, 0.0], [total, 0.0]), ([0.0, 720.0], [total, 720.0])];
        let mut x = 0.0;
        for (i, w) in widths.iter().enumerate() {
            for (y, h, door) in [(360.0, 360.0, 24.0 + 12.0 * i as f64), (0.0, 300.0, 30.0 + 9.0 * i as f64)] {
                segs.extend([
                    ([x, y], [x + door, y]),
                    ([x + door + 36.0, y], [x + w, y]),
                    ([x + w, y], [x + w, y + h]),
                    ([x + w, y + h], [x, y + h]),
                    ([x, y + h], [x, y]),
                ]);
            }
            x += w;
        }
        segs.into_iter().map(|(a, b)| ([at[0] + a[0], at[1] + a[1]], [at[0] + b[0], at[1] + b[1]])).collect()
    };
    // The ground floor; the mezzanine over its first four rooms (the same walls).
    let ground: &[f64] = &[180.0, 240.0, 156.0, 300.0, 204.0, 168.0, 276.0, 192.0, 228.0, 216.0];
    let mezz = ground.get(..4).unwrap_or_default();
    // Sheets of one title block 10000 apart (6000 x 2000): the two levels' plans (each where the
    // page puts it), the lighting plan (elsewhere on its page), the kitchen sheet (its kitchen
    // plan where the floor plans are, its mezzanine view to the right), two of the title block.
    let light_at = [20800.0, 900.0];
    let (kitchen_at, upper_at) = ([30400.0, 800.0], [33300.0, 800.0]);
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        // The title block's border and rules, each one stroke.
        for x0 in [0.0, 10000.0, 20000.0, 30000.0, 40000.0, 50000.0] {
            for (a, b) in [
                ([x0 + 20.0, 20.0], [x0 + 5980.0, 20.0]),
                ([x0 + 5980.0, 20.0], [x0 + 5980.0, 1980.0]),
                ([x0 + 5980.0, 1980.0], [x0 + 20.0, 1980.0]),
                ([x0 + 20.0, 1980.0], [x0 + 20.0, 20.0]),
                ([x0 + 5700.0, 20.0], [x0 + 5700.0, 1980.0]),
                ([x0 + 5700.0, 600.0], [x0 + 5980.0, 600.0]),
                ([x0 + 5700.0, 1300.0], [x0 + 5980.0, 1300.0]),
            ] {
                d.add(
                    &Space::Model,
                    Common { layer: "PDF".into(), ..Common::default() },
                    EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
                )
                .ok();
            }
        }
        let mut segs = floor([400.0, 800.0], ground);
        segs.extend(floor([10400.0, 800.0], mezz));
        segs.extend(floor(light_at, mezz));
        segs.extend(floor(kitchen_at, ground));
        segs.extend(floor(upper_at, mezz));
        // The lighting plan's schedules: a table 50 (4') right of the plan, wider than it.
        let x0 = light_at[0] + mezz.iter().sum::<f64>() + 50.0;
        segs.extend((0..60).map(|i| ([x0, light_at[1] + 12.0 * f64::from(i)], [x0 + 2400.0, light_at[1] + 12.0 * f64::from(i)])));
        segs.extend((0..16).map(|i| ([x0 + 160.0 * f64::from(i), light_at[1]], [x0 + 160.0 * f64::from(i), light_at[1] + 708.0])));
        // Each line in 2' strokes, as a print's linework comes in.
        for (a, b) in segs {
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 24.0).ceil().max(1.0);
            for i in 0..n as usize {
                let at = |f: f64| Vec3::new(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, 0.0);
                d.add(
                    &Space::Model,
                    Common { layer: "PDF".into(), ..Common::default() },
                    EntityKind::Line(cadaddy_doc::Line { a: at(i as f64 / n), b: at((i + 1) as f64 / n) }),
                )
                .ok();
            }
        }
        // Each view's title and scale under it.
        for (at, number, title) in [
            ([400.0, 800.0], "1", "FIRST FLOOR PLAN"),
            ([10400.0, 800.0], "1", "MEZZANINE FLOOR PLAN"),
            (light_at, "1", "MEZZANINE LIGHTING PLAN"),
            (kitchen_at, "1", "KITCHEN EQUIPMENT PLAN"),
            (upper_at, "2", "MEZZANINE EQUIPMENT PLAN"),
        ] {
            for (v, x, y, h) in [
                (number, at[0] - 30.0, at[1] - 70.0, 24.0),
                (title, at[0] + 40.0, at[1] - 56.0, 24.0),
                ("SCALE:  1/4\" = 1'-0\"", at[0] + 40.0, at[1] - 84.0, 12.0),
            ] {
                d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Text(text(v, x, y, h))).ok();
            }
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [350, 750, 2650, 1570]},
            {"name": "Mezzanine", "elevation_ft": 12.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [10350, 750, 13000, 1570]}
        ],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 6000, 2000]},
            {"number": "A-120", "discipline": "A", "level": "Mezzanine", "rect": [10000, 0, 16000, 2000]},
            {"number": "E-305", "discipline": "E", "level": "Mezzanine", "rect": [20000, 0, 26000, 2000]},
            {"number": "Q-305", "discipline": "K", "level": "Mezzanine", "rect": [30000, 0, 36000, 2000]},
            {"number": "Z-001", "discipline": "G", "rect": [40000, 0, 46000, 2000]},
            {"number": "Z-002", "discipline": "G", "rect": [50000, 0, 56000, 2000]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let logged = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // A light in the lighting plan's second room lands in that room of the mezzanine, by the
    // plan's own fit (the device pass names the level by its code), to the linework's resolution
    // (its lines are sampled every 2').
    let (dx, dy) = (300.0, 540.0);
    for level in ["Mezzanine", "M"] {
        let p = [light_at[0] + dx, light_at[1] + dy];
        let got = place(p, level).map(|m| m.apply(p)).unwrap_or_else(|| panic!("{p:?} not placed on {level}: {:#?}", logged()));
        assert!((got[0] - 10400.0 - dx).abs() < 24.0 && (got[1] - 800.0 - dy).abs() < 24.0, "{got:?}: {:#?}", logged());
    }
    // A tag on the schedule beside the plan is none of the plan's: the plan's fit doesn't place it
    // (it would land on the mezzanine's plan region, past its walls).
    let t = [light_at[0] + 1300.0, light_at[1] + 400.0];
    assert_eq!(place(t, "Mezzanine"), None, "{:#?}", logged());
    assert!(
        logged()
            .iter()
            .any(|v| v["sheet"] == "E-305" && v["method"] == "linework view" && v["view"] == "MEZZANINE LIGHTING PLAN" && v["used"] == true),
        "{:#?}",
        logged()
    );
    // The kitchen plan's second room is under the mezzanine on the page, yet never on it.
    let q = [kitchen_at[0] + dx, kitchen_at[1] + dy];
    assert_eq!(place(q, "Mezzanine"), None, "{:#?}", logged());
    assert_eq!(place(q, "M"), None, "{:#?}", logged());
    // The mezzanine's equipment view lands on the mezzanine by its own fit; the log says the
    // sheet is placed onto the mezzanine by that view alone, and no sheet went through it.
    let r = [upper_at[0] + dx, upper_at[1] + dy];
    let got = place(r, "Mezzanine").map(|m| m.apply(r)).unwrap_or_else(|| panic!("{r:?} not placed: {:#?}", logged()));
    assert!((got[0] - 10400.0 - dx).abs() < 24.0 && (got[1] - 800.0 - dy).abs() < 24.0, "{got:?}: {:#?}", logged());
    let l = logged();
    assert!(
        l.iter().any(|v| v["sheet"] == "Q-305"
            && v["level"] == "Mezzanine"
            && v["method"] == "views by level"
            && v["level_views"] == json!(["MEZZANINE EQUIPMENT PLAN"])
            && v["other_views"] == json!(["KITCHEN EQUIPMENT PLAN"])),
        "{l:#?}"
    );
    assert!(!l.iter().any(|v| v["method"] == "sibling" && v["onto"] == "Q-305"), "{l:#?}");
    // Asked for the floor below, the kitchen plan goes there.
    let got = place(q, "Level 1").map(|m| m.apply(q)).unwrap_or_else(|| panic!("{q:?} not placed on Level 1: {:#?}", logged()));
    assert!((got[0] - 400.0 - dx).abs() < 18.0 && (got[1] - 800.0 - dy).abs() < 18.0, "{got:?}: {:#?}", logged());
}

/// Q6887: the level codes a level's name gives, and what a sheet's view titles say of each of
/// its points.
#[test]
fn view_titles_say_which_level_a_sheets_point_may_go_onto() {
    let codes = |l: &str| level_codes(l).into_iter().collect::<Vec<_>>();
    assert_eq!(codes("Level 1"), vec!["1"]);
    assert_eq!(codes("Mezzanine"), vec!["M"]);
    assert_eq!(codes("M"), vec!["M"]);
    assert_eq!(codes("Roof"), vec!["R"]);
    assert!(codes("Penthouse").is_empty());
    let square = |x0: f64, side: f64| -> Vec<cadaddy_geom::Vec2> {
        (0..400).map(|k| cadaddy_geom::Vec2::new(x0 + side * f64::from(k % 20) / 20.0, side * f64::from(k / 20) / 20.0)).collect()
    };
    let view = |x0: f64, side: f64, title: Option<&str>| SheetCut {
        seed: [x0, 0.0, x0 + side, side],
        title: title.map(str::to_string),
        plan: true,
        pts: square(x0, side),
        whole: false,
        drawn: [x0, 0.0, x0 + side, side],
    };
    let plan = square(0.0, 900.0);
    let m = level_codes("Mezzanine");
    // A mezzanine view beside the floor below's kitchen plan (no level in its title, a floor's size).
    let cut = vec![view(0.0, 2000.0, Some("KITCHEN EQUIPMENT PLAN")), view(3000.0, 900.0, Some("MEZZANINE EQUIPMENT PLAN"))];
    assert_eq!(view_level(&cut, view_at(&cut, [3100.0, 100.0]), &m, &plan), ViewLevel::ViewOnly);
    assert_eq!(view_level(&cut, view_at(&cut, [100.0, 100.0]), &m, &plan), ViewLevel::Never);
    assert_eq!(view_level(&cut, None, &m, &plan), ViewLevel::Never);
    // Beside an enlarged view of a few of its rooms instead, the sheet is free.
    let cut = vec![view(0.0, 300.0, Some("ENLARGED TOILET PLAN")), view(3000.0, 900.0, Some("MEZZANINE LIGHTING PLAN"))];
    assert_eq!(view_level(&cut, view_at(&cut, [100.0, 100.0]), &m, &plan), ViewLevel::Free);
    assert_eq!(view_level(&cut, view_at(&cut, [3100.0, 100.0]), &m, &plan), ViewLevel::Free);
    // A view titled for another level never goes onto this one; a level of no known code is free.
    let cut = vec![view(0.0, 900.0, Some("FIRST FLOOR POWER PLAN"))];
    assert_eq!(view_level(&cut, view_at(&cut, [100.0, 100.0]), &m, &plan), ViewLevel::Never);
    assert_eq!(view_level(&cut, view_at(&cut, [100.0, 100.0]), &level_codes("Level 1"), &plan), ViewLevel::Free);
    assert_eq!(view_level(&cut, view_at(&cut, [100.0, 100.0]), &level_codes("Penthouse"), &plan), ViewLevel::Free);
    // A view whose title is an OCR reading of a few strokes is no other level's plan.
    let cut = vec![view(0.0, 2000.0, Some("1.\"\"")), view(3000.0, 900.0, Some("MEZZANINE EQUIPMENT PLAN"))];
    assert_eq!(view_level(&cut, view_at(&cut, [3100.0, 100.0]), &m, &plan), ViewLevel::Free);
    // A point in a view's drawing beyond its title's region is that view's.
    let mut cut = vec![view(0.0, 2000.0, Some("KITCHEN EQUIPMENT PLAN")), view(3000.0, 900.0, Some("MEZZANINE EQUIPMENT PLAN"))];
    if let Some(v) = cut.get_mut(1) {
        v.seed = [3000.0, 0.0, 3900.0, 300.0];
    }
    assert_eq!(view_at(&cut, [3100.0, 800.0]), Some(1));
}

/// Q6873: inside a registered enlarged view's boundary the overall plan's device is left out as a
/// copy only when the view shows devices of its kind; a kind it shows none of (the data outlets of
/// a data plan a power plan was registered onto) stays on the overall plan.
#[test]
fn an_overall_plans_device_of_a_kind_its_enlarged_view_shows_none_of_stays() {
    let job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let dev = |h: &str, tag: &str, kind: &str, sheet: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: kind.into(),
        at,
        sheet: sheet.into(),
        handle: h.into(),
        ..Default::default()
    };
    let links = cadaddy_mepfix::printlinks::SheetLinks {
        enlarged: vec![cadaddy_mepfix::printlinks::Enlarged {
            sheet: "E-2".into(),
            overall_sheet: "E-3".into(),
            title: "FIRST FLOOR POWER PLAN".into(),
            level: "1".into(),
            registered: true,
            devices: 1,
            device_handles: vec!["A1".into()],
            ignored_handles: vec!["B1".into(), "B2".into()],
            fit: Some(cadaddy_mepfix::tagid::Sim { tx: 1000.0, ..cadaddy_mepfix::tagid::Sim::IDENTITY }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut census = DeviceCensus {
        placed: vec![
            dev("A1", "R", "receptacle", "E-2", [10.0, 10.0]),
            dev("B1", "R", "receptacle", "E-3", [1010.0, 10.0]),
            dev("B2", "D", "data_outlet", "E-3", [1020.0, 10.0]),
        ],
        ..Default::default()
    };
    census.by_type.insert("R".into(), 2);
    census.by_type.insert("D".into(), 1);
    let (moved, dropped) = enlarged_authority(&job, &links, &mut census);
    assert_eq!((moved, dropped), (1, 1), "{:#?}", census.placed);
    let mut kept: Vec<&str> = census.placed.iter().map(|d| d.handle.as_str()).collect();
    kept.sort_unstable();
    assert_eq!(kept, ["A1", "B2"]);
    assert_eq!(census.by_type.get("D"), Some(&1));
    // The copy left out is kept aside for the symbol search's one decision (Q6920); the data
    // outlet kept is not among them.
    let left: Vec<&str> = census.enlarged_left_out.iter().map(|d| d.handle.as_str()).collect();
    assert_eq!(left, ["B1"]);
    // Two readers' names of one device are one device; a data outlet is no receptacle.
    assert!(copy_kinds("quad_receptacle", "receptacle") && copy_kinds("disconnect", "device") && copy_kinds("data_outlet", "tv_outlet"));
    assert!(!copy_kinds("data_outlet", "receptacle") && !copy_kinds("receptacle", "tv_outlet"));
}

/// Q6908: a trade sheet in the architect's title block that draws the floor 20' right on its
/// page of where the plan sheet does. The floor's long corridor walls run the building's length,
/// so laid on the plan by the frame, the sheet's corridor walls still lie on the plan's for most
/// of their length: the frame holds at about half its linework both ways, a fixture laid 20' off.
/// The sheet's own linework fit lands all of it on the building: that placement is used, the
/// frame weighed against it and logged. A frame holding alone (both ways at the sibling rule's
/// share) is still the sheet's placement, never weighed.
#[test]
fn a_trade_sheets_frame_under_the_sibling_share_gives_way_to_a_placement_landing_more() {
    let mut s = crate::Session::new();
    let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        d.add(
            &Space::Model,
            Common { layer: "PDF".into(), ..Common::default() },
            EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
        )
        .ok();
    };
    // The floor: its outline, corridor and room walls the building's length, a few cross walls
    // at uneven spacing and short stubs by a fixed sequence (it fits itself in one place only).
    let mut walls: Vec<([f64; 2], [f64; 2])> = vec![
        ([100.0, 150.0], [1300.0, 150.0]),
        ([1300.0, 150.0], [1300.0, 900.0]),
        ([1300.0, 900.0], [100.0, 900.0]),
        ([100.0, 900.0], [100.0, 150.0]),
    ];
    walls.extend([205.0, 260.0, 330.0, 385.0, 450.0, 520.0, 575.0, 640.0, 700.0, 760.0, 815.0, 860.0].map(|y| ([100.0, y], [1300.0, y])));
    walls.extend([270.0, 620.0, 950.0].map(|x| ([x, 150.0], [x, 900.0])));
    let mut r: u64 = 11;
    let mut next = |n: f64| {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((r >> 33) as f64 / f64::from(1u32 << 31)) * n
    };
    for _ in 0..40 {
        let (x, y, l) = (100.0 + next(1200.0), 150.0 + next(750.0), 40.0 + next(60.0));
        walls.push(([x, y], [x, y + l]));
    }
    // (sheet's left edge, how far its page moves the floor, whether it draws it): the plan,
    // the trade sheet 240 (20') right, and two sheets of the title block alone (so the floor,
    // on two sheets of four, is no part of the template).
    for (x0, shift, floor) in [(0.0, 0.0, true), (2000.0, 240.0, true), (4000.0, 0.0, false), (6000.0, 0.0, false)] {
        for (a, b) in [
            ([20.0, 20.0], [1708.0, 20.0]),
            ([1708.0, 20.0], [1708.0, 1132.0]),
            ([1708.0, 1132.0], [20.0, 1132.0]),
            ([20.0, 1132.0], [20.0, 20.0]),
            ([1500.0, 20.0], [1500.0, 1132.0]),
            ([1500.0, 300.0], [1708.0, 300.0]),
            ([1500.0, 700.0], [1708.0, 700.0]),
        ] {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        for (a, b) in walls.iter().filter(|_| floor) {
            line([x0 + a[0] + shift, a[1]], [x0 + b[0] + shift, b[1]]);
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [60, 100, 1450, 1060]}],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 1728, 1152]},
            {"number": "P-101", "discipline": "P", "level": "Level 1", "rect": [2000, 0, 3728, 1152]},
            {"number": "G-001", "discipline": "G", "rect": [4000, 0, 5728, 1152]},
            {"number": "G-002", "discipline": "G", "rect": [6000, 0, 7728, 1152]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let shell = vec![("Level 1".to_string(), vec![[cadaddy_geom::Vec2::new(100.0, 150.0), cadaddy_geom::Vec2::new(1300.0, 900.0)]])];
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &shell, Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let l = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // A fixture drawn in a room on the plumbing plan lands in that room on the floor plan (to
    // the linework's resolution), not 240 (20') right of it where the frame lays it.
    let p = [2000.0 + 500.0 + 240.0, 400.0];
    let got = place(p, "Level 1").map(|m| m.apply(p)).unwrap_or_else(|| panic!("P-101 not placed: {:#?}", l()));
    assert!((got[0] - 500.0).abs() < 15.0 && (got[1] - 400.0).abs() < 15.0, "{got:?}: {:#?}", l());
    let l = l();
    let entry = |method: &str| l.iter().find(|v| v["sheet"] == "P-101" && v["method"] == method).cloned().unwrap_or(Value::Null);
    // The case: the frame holds, under the sibling rule's share one way at least.
    let frame = entry("frame");
    let (on_plan, plan_on) = (frame["linework_on_plan"].as_f64().unwrap_or(0.0), frame["plan_on_linework"].as_f64().unwrap_or(0.0));
    assert!(
        super::super::sheetreg::frame_holds(on_plan, plan_on) && on_plan.min(plan_on) < super::super::sheetreg::SIBLING_SHARE,
        "{on_plan} {plan_on}: {l:#?}"
    );
    assert_eq!((frame["used"].clone(), frame["alone"].clone()), (json!(true), json!(false)), "{l:#?}");
    // Weighed: the frame lands less of the sheet's drawing on the building than its linework's fit.
    let weighed = entry("frame weighed");
    assert_eq!(weighed["used"], json!(false), "{l:#?}");
    let on = |v: &Value| v["on_building"].as_f64().unwrap_or(0.0);
    let best = weighed["others"].as_array().map_or(0.0, |o| o.iter().map(on).fold(0.0, f64::max));
    assert!(best > on(&weighed["frame"]), "{weighed:#?}");
    // The plan sheet itself: placed onto itself, never weighed.
    let q = [500.0, 400.0];
    assert_eq!(place(q, "Level 1").map(|m| m.apply(q)), Some(q));
    assert!(!l.iter().any(|v| v["sheet"] == "A-101" && v["method"] == "frame weighed"), "{l:#?}");
}

/// Q6908: a frame holding alone is at the sibling rule's share both ways; under it, it gives
/// way to another placement landing clearly more of the sheet's drawing, stays against one
/// landing about as much (a few inches apart), and stays where nothing can tell.
#[test]
fn a_frame_under_the_sibling_share_is_weighed_by_what_it_lands() {
    assert!(frame_alone(0.8, 0.95) && frame_alone(0.97, 0.8));
    assert!(!frame_alone(0.41, 0.49) && !frame_alone(0.66, 0.57) && !frame_alone(0.3, 0.95));
    assert!(frame_gives_way(Some(0.27), Some(0.49)) && frame_gives_way(Some(0.42), Some(0.53)) && frame_gives_way(Some(0.30), Some(0.35)));
    assert!(!frame_gives_way(Some(0.51), Some(0.51)) && !frame_gives_way(Some(0.58), Some(0.595)));
    assert!(!frame_gives_way(Some(0.42), Some(0.39)));
    assert!(!frame_gives_way(None, Some(0.9)) && !frame_gives_way(Some(0.3), None));
    let w = [("a", 1, Some(0.3)), ("b", 2, None), ("c", 3, Some(0.5)), ("d", 4, Some(0.5))];
    assert_eq!(most_landed(&w).map(|x| x.0), Some("c"));
    assert_eq!(most_landed::<i32>(&[]).map(|x| x.0), None);
}

/// Q6933: a trade's roof plan that draws only the roof's edge (its parapet) with its boxes on it,
/// laid somewhere else on its page than the architect's roof plan, whose parapet is hatched and
/// whose roof carries curbs and crickets the trade plan leaves out: neither its frame nor its
/// lines (a few outlines on a dense drawing) place it, and the box on the parapet's corner lands
/// on the roof's corner by the two outlines.
#[test]
fn a_roof_plan_drawing_only_the_roofs_edge_registers_by_its_outline() {
    let mut s = crate::Session::new();
    let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        d.add(
            &Space::Model,
            Common { layer: "PDF".into(), ..Common::default() },
            EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
        )
        .ok();
    };
    // The roof's edge: a long roof (55' x 17') with a wider bay at one end (9' x 24').
    let edge: Vec<([f64; 2], [f64; 2])> = vec![
        ([200.0, 400.0], [308.0, 400.0]),
        ([308.0, 400.0], [308.0, 440.0]),
        ([308.0, 440.0], [860.0, 440.0]),
        ([860.0, 440.0], [860.0, 644.0]),
        ([860.0, 644.0], [308.0, 644.0]),
        ([308.0, 644.0], [308.0, 688.0]),
        ([308.0, 688.0], [200.0, 688.0]),
        ([200.0, 688.0], [200.0, 400.0]),
    ];
    // The architect's: the edge, its parapet hatched (a line every 6") along the bay, curbs and
    // crickets on the roof, by a fixed sequence.
    let mut plan = edge.clone();
    for k in 0..60 {
        let x = 200.0 + 6.0 * f64::from(k);
        plan.push(([x.min(308.0), 400.0], [(x + 40.0).min(308.0), 440.0]));
        plan.push(([x.min(308.0), 648.0], [(x + 40.0).min(308.0), 688.0]));
    }
    let mut r: u64 = 7;
    let mut next = |n: f64| {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((r >> 33) as f64 / f64::from(1u32 << 31)) * n
    };
    for _ in 0..30 {
        let (x, y, w, h) = (340.0 + next(460.0), 460.0 + next(150.0), 20.0 + next(30.0), 20.0 + next(20.0));
        plan.extend([([x, y], [x + w, y]), ([x + w, y], [x + w, y + h]), ([x + w, y + h], [x, y + h]), ([x, y + h], [x, y])]);
        plan.push(([x, y], [x + w, y + h]));
    }
    // The trade's: the edge alone, 180 (15') right and 96 (8') down on its page, and a tag beside
    // the bay with its leader.
    let (dx, dy) = (180.0, -96.0);
    let mut trade: Vec<([f64; 2], [f64; 2])> = edge.iter().map(|(a, b)| ([a[0] + dx, a[1] + dy], [b[0] + dx, b[1] + dy])).collect();
    trade.extend([([150.0 + dx, 700.0 + dy], [170.0 + dx, 700.0 + dy]), ([170.0 + dx, 700.0 + dy], [200.0 + dx, 688.0 + dy])]);
    // Sheets of four, two with the title block alone (so the roof is no part of the template).
    for (x0, lines) in [(0.0, Some(&plan)), (2000.0, Some(&trade)), (4000.0, None), (6000.0, None)] {
        for (a, b) in [
            ([20.0, 20.0], [1708.0, 20.0]),
            ([1708.0, 20.0], [1708.0, 1132.0]),
            ([1708.0, 1132.0], [20.0, 1132.0]),
            ([20.0, 1132.0], [20.0, 20.0]),
            ([1500.0, 20.0], [1500.0, 1132.0]),
            ([1500.0, 300.0], [1708.0, 300.0]),
            ([1500.0, 700.0], [1708.0, 700.0]),
        ] {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        for (a, b) in lines.into_iter().flatten() {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0},
            {"name": "Roof", "elevation_ft": 12.0, "height_ft": 4.0, "ceiling_ft": 4.0, "region": [150, 350, 920, 740]}
        ],
        "sheets": [
            {"number": "A-201", "discipline": "A", "level": "Roof", "rect": [0, 0, 1728, 1152]},
            {"number": "E-201", "discipline": "E", "level": "Roof", "rect": [2000, 0, 3728, 1152]},
            {"number": "G-001", "discipline": "G", "rect": [4000, 0, 5728, 1152]},
            {"number": "G-002", "discipline": "G", "rect": [6000, 0, 7728, 1152]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "A", &SheetViews::default(), Default::default());
    let l = || log.lock().map(|l| l.clone()).unwrap_or_default();
    // The box on the bay's outer corner on the trade plan lands on the roof's corner.
    let p = [2000.0 + 204.0 + dx, 684.0 + dy];
    let got = place(p, "Roof").map(|m| m.apply(p)).unwrap_or_else(|| panic!("E-201 not placed: {:#?}", l()));
    assert!((got[0] - 204.0).abs() < 6.0 && (got[1] - 684.0).abs() < 6.0, "{got:?}: {:#?}", l());
    let l = l();
    let entry = l.iter().find(|v| v["sheet"] == "E-201" && v["method"] == "outline").cloned().unwrap_or(Value::Null);
    assert_eq!(entry["used"], json!(true), "{l:#?}");
    assert!(entry["score"].as_f64().unwrap_or(0.0) >= 0.3 && entry["margin"].as_f64().unwrap_or(0.0) >= 0.1, "{entry:#}");
}
