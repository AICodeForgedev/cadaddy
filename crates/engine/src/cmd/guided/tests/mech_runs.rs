use super::*;

/// Q6247: a receptacle its keynote makes a unit's is that unit's only connection: the unit
/// panel's schedule adds no second one for its room, nor for a room whose plan draws a device
/// on the unit's circuit; the receptacle goes under the unit, in its sub-base, the unit on
/// the sub-base. One its plan puts farther off than the unit is long is left as drawn.
#[test]
fn a_keynoted_receptacle_is_its_units_only_connection_under_it() {
    let schedules = vec![cadaddy_walk3d::PanelSchedule {
        panel: "Q".into(),
        typical_of: Some(10),
        source: "E-9".into(),
        circuits: vec![cadaddy_walk3d::PanelCircuit { number: "7".into(), description: "ROOM UNIT PTAC".into(), poles: 2, ..Default::default() }],
        ..Default::default()
    }];
    let unit = |room: &str, x: f64| {
        let mut e = cadaddy_walk3d::MepEquipment {
            tag: "PTAC-2".into(),
            kind: "ptac".into(),
            level: "Level 2".into(),
            min: [x, 0.0],
            max: [x + 42.0, 12.0],
            height_ft: 16.0 / 12.0,
            ..Default::default()
        };
        e.properties.insert("room".into(), room.into());
        e
    };
    let mut equipment = vec![unit("201", 0.0), unit("202", 500.0), unit("203", 1000.0), unit("204", 1500.0)];
    let note = "E-9 keynote 4: 30A/2P RECEPTACLE FOR PTAC. MOUNT HORIZONTALLY UNDER THE UNIT IN ITS SUB-BASE.";
    let rec = |room: &str, at: [f64; 2], keynote: &str| super::super::readers::ReadDevice {
        tag: "REC".into(),
        kind: "receptacle".into(),
        at,
        level: "Level 2".into(),
        room: room.into(),
        circuit: "Q-7,9".into(),
        keynote: keynote.into(),
        ..Default::default()
    };
    // 201: the keynoted receptacle just past the unit's end; 202: a plain one on the unit's
    // circuit; 203: a keynoted one far off; 204: nothing.
    let mut devs = vec![rec("201", [46.0, 3.0], note), rec("202", [520.0, 1.0], ""), rec("203", [1300.0, 200.0], note)];
    let added = scheduled_connections(&schedules, &equipment, &devs);
    assert_eq!(added.iter().map(|d| d.room.as_str()).collect::<Vec<_>>(), ["204"], "{added:?}");
    assert_eq!(connect_to_equipment(&equipment, &mut devs, 180.0), 1);
    let [a, b, c] = &devs[..] else { panic!("{devs:?}") };
    assert_eq!((a.equipment.as_str(), a.at, a.aff_in), ("PTAC-2", [42.0, 3.0], Some(2.0)), "{a:?}");
    assert!(a.aff_note.starts_with(note) && a.aff_note.contains("sub-base") && a.aff_note.contains("0.3 ft from where"), "{}", a.aff_note);
    assert_eq!((b.equipment.as_str(), b.at, b.aff_in), ("", [520.0, 1.0], None), "a plain receptacle stays as it is");
    assert_eq!((c.equipment.as_str(), c.at, c.aff_in), ("", [1300.0, 200.0], None), "drawn far off: left as drawn");
    // The unit the linked receptacle is under sits on its sub-base; the others stay.
    assert_eq!(seat_on_sub_bases(&mut equipment, devs.iter()), 1);
    let bottoms: Vec<f64> = equipment.iter().map(|e| (e.bottom_ft * 12.0 * 100.0).round() / 100.0).collect();
    assert_eq!(bottoms, [4.0, 0.0, 0.0, 0.0]);
    assert!(equipment[0].sources.get("height").is_some_and(|h| h.contains("sub-base") && h.contains("keynote 4")), "{:?}", equipment[0].sources);
    // Seated already: the receptacle half way up the sub-base under it, the unit unmoved.
    let (h, why) = under_unit_height_in(&super::super::keynotes::equipment_receptacle(note).unwrap(), &equipment[0]);
    assert_eq!(h, 2.0, "{why}");
    assert_eq!(seat_on_sub_bases(&mut equipment, devs.iter()), 0);
    // Seated by the mounting rule (Q6494): the keynote becomes its source, the unit unmoved.
    equipment[0].sources.insert("height".into(), stamped_unit_mount("ptac", 9.0).1);
    assert_eq!(seat_on_sub_bases(&mut equipment, devs.iter()), 1);
    assert!((equipment[0].bottom_ft * 12.0 - 4.0).abs() < 1e-9);
    assert!(equipment[0].sources.get("height").is_some_and(|h| h.contains("keynote 4")), "{:?}", equipment[0].sources);
    // Under a unit standing high enough already, with no sub-base said: half way under it.
    let high = cadaddy_walk3d::MepEquipment { bottom_ft: 1.0, ..unit("205", 0.0) };
    let under = super::super::keynotes::equipment_receptacle("15A/2P RECEPTACLE FOR PTAC, BELOW THE UNIT").unwrap();
    assert_eq!(under_unit_height_in(&under, &high).0, 6.0);
}

/// Q6697: a typical room's through-wall unit goes in each room's own outside wall: one room
/// as the view, one whose facade steps 3 ft out, one set 3 ft in. The view lays each unit
/// at the room type's wall line (3 ft into the room, or 3 ft outside the building); seated,
/// each goes through its own room's outside wall, the step said on it.
#[test]
fn a_typical_rooms_through_wall_unit_goes_in_each_rooms_own_outside_wall() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // The unit's linework at `o`, its outside wall line `out` inches below its y = 0 (the
    // view and the rooms alike, but for that wall).
    let unit = |s: &mut crate::Session, o: [f64; 2], out: f64| {
        let p = |x: f64, y: f64| [o[0] + x, o[1] + y];
        let mut segs =
            vec![((0.0, -out), (144.0, -out)), ((144.0, -out), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, -out))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, p(ax, ay), p(bx, by));
        }
    };
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    unit(&mut s, v, 0.0);
    // The unit: a 42 x 14 in box, its back on the outside wall line, tagged.
    let (ux, uw, ud) = (50.0, 42.0, 14.0);
    let corners = |o: [f64; 2]| json!([[o[0] + ux, o[1]], [o[0] + ux + uw, o[1]], [o[0] + ux + uw, o[1] + ud], [o[0] + ux, o[1] + ud]]);
    s.execute("pline", &json!({"vertices": corners(v), "closed": true})).unwrap();
    s.execute("text", &json!({"at": [v[0] + ux + 10.0, v[1] + 30.0], "text": "PTAC", "height": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "MECH ENLARGED STUDIO K", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    // Three rooms of the type on the floor: as the view; its outside wall 36 in further out;
    // 36 in set in.
    let rooms = [("R1", 10_000.0, 0.0), ("R2", 10_400.0, 36.0), ("R3", 10_800.0, -36.0)];
    for (_, x, out) in rooms {
        unit(&mut s, [x, 0.0], out);
    }
    job.sheet_regions = vec![SheetRegion {
        number: "M-9".into(),
        level: "T".into(),
        discipline: "M".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "M-9".into(), lo, hi }];
    let room = |n: &str, x: f64, out: f64| json!({"name": "STUDIO K", "number": n, "level": "Level 2", "outline": [[x, -out], [x + 144.0, -out], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": rooms.iter().map(|(n, x, out)| room(n, *x, *out)).collect::<Vec<_>>()}));
    }
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    sp.levels = vec![cadaddy_walk3d::Level {
        name: "Level 2".into(),
        elevation_ft: 12.0,
        height_ft: 12.0,
        ceiling_ft: 9.0,
        region: None,
        base: None,
        attr: None,
        sheet: None,
    }];
    let mech = stamp_typical_mech(s.doc().unwrap(), &sp, &job);
    let units: Vec<&cadaddy_walk3d::MepEquipment> = mech.equipment.iter().filter(|e| e.kind == "ptac").collect();
    assert_eq!(units.len(), 3, "{:?}", mech.report);
    // The rooms' walls as built: each facade 8 in thick outside its room's face, the
    // partitions between them, the corridor wall.
    let piece = |h: u64, x0: f64, y0: f64, x1: f64, y1: f64| -> super::super::propfill::WallPiece {
        let p = cadaddy_geom::Vec2::new;
        (Some("Level 2".into()), cadaddy_doc::Handle(h), vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)], [0.0, 120.0])
    };
    let mut walls = Vec::new();
    for (i, (_, x, out)) in rooms.iter().enumerate() {
        walls.push(piece(10 + i as u64, *x, -out - 8.0, x + 144.0, -out));
        walls.push(piece(20 + i as u64, x - 8.0, -44.0, *x, 296.0));
        walls.push(piece(30 + i as u64, x + 144.0, -44.0, x + 152.0, 296.0));
    }
    walls.push(piece(40, 9_990.0, 288.0, 11_000.0, 296.0));
    let tw = super::super::throughwall::Rule::load();
    // Each unit's back off its own room's outside wall face, seated (inches; + into the room).
    let mut off: Vec<(&str, f64)> = Vec::new();
    for (n, x, out) in rooms {
        let e = units.iter().find(|e| e.properties.get("room").map(String::as_str) == Some(n)).unwrap_or_else(|| panic!("room {n}"));
        match super::super::throughwall::seat(&tw, e, "Level 2", &walls, None, 12.0, 12.0) {
            super::super::throughwall::Seated::In(st) => {
                // The sleeve's outside end on the facade's outside face: the unit's back.
                let back = st.unit.a.y - st.unit.depth / 2.0;
                off.push((n, back - (-out - 8.0)));
                // Along the wall where the view puts it (to the fit's 6 in).
                assert!((st.unit.a.x.min(st.unit.b.x) - (x + ux)).abs() <= 6.0 && (st.unit.a.x - st.unit.b.x).abs() - uw < 0.5, "{n}: {st:?}");
                assert_eq!(st.stepped.is_some(), out != 0.0, "{n}: {st:?}");
            }
            super::super::throughwall::Seated::Review(_) => off.push((n, f64::NAN)),
        }
    }
    assert!(off.iter().all(|(_, d)| d.abs() <= 2.0), "backs off their own room's outside wall (in; NaN: not through a wall): {off:?}");
    // Each says where it was laid: the typical room's view.
    assert!(units.iter().all(|e| e.sources.get("position").is_some_and(|p| p.starts_with(super::super::throughwall::TYPICAL_POSITION))));
}

#[test]
fn an_exhaust_fans_duct_follows_the_route_its_view_draws_to_the_wall_cap() {
    for k in [1.0, 2.0] {
        let (labels, shapes, circles, segs) = ducted_fan_view(k);
        let items = mech_items(&labels, &shapes, &circles, &segs, k);
        let ef = items.iter().find(|i| i.kind == "exhaust_fan").unwrap_or_else(|| panic!("{items:?}"));
        let (route, made, basis) = fan_duct_route(ef, k, "SAMPLE ROOM").unwrap_or_else(|| panic!("{ef:?}"));
        let near = |a: [f64; 2], x: f64, y: f64| (a[0] - x * k).abs() <= 0.6 * k && (a[1] - y * k).abs() <= 0.6 * k;
        // Up from the fan along the drawn duct's centreline, the turn where the drawing turns,
        // then east to the cap: not the shorter leg first along the fan's line.
        assert_eq!(route.len(), 3, "k {k}: {route:?}");
        assert!(near(route[0], 106.25, 206.0), "k {k}: starts at the fan on the duct's line: {route:?}");
        assert!(near(route[1], 106.25, 267.25), "k {k}: turns where the drawn duct turns: {route:?}");
        assert!(near(route[2], 136.0, 267.25), "k {k}: ends at the wall cap: {route:?}");
        assert_eq!(made, cadaddy_walk3d::Made::Drawn, "{basis}");
        assert_eq!(ef.size_in, Some((4.0, "tag")), "the size printed along it");
    }
}

#[test]
fn a_fans_duct_crosses_a_neck_at_the_fan_and_a_curved_last_run_to_its_cap() {
    // A made-up view: the fan (14" x 12"), a neck drawn as curves for 10" below it, one
    // straight 4.4" duct south 30", then the elbow and the run west to the wall cap drawn as
    // curves only (short pieces); the cap 26" west of the duct's end.
    let rect = |a: [f64; 2], b: [f64; 2]| vec![(a, [b[0], a[1]]), ([b[0], a[1]], b), (b, [a[0], b[1]]), ([a[0], b[1]], a)];
    let mut segs: Vec<ViewSeg> = rect([300.0, 500.0], [314.0, 512.0]);
    segs.push(([309.0, 490.0], [309.0, 460.0]));
    segs.push(([313.4, 460.0], [313.4, 490.0]));
    segs.extend((0..12).map(f64::from).map(|i| ([309.0 - i * 2.0, 460.0 - i * 0.3], [307.0 - i * 2.0, 459.7 - i * 0.3])));
    let shapes = vec![([300.0, 500.0], [314.0, 512.0], true)];
    let labels = vec![("EF".to_string(), [318.0, 514.0])];
    let circles = vec![([285.0, 458.0], 2.0), ([285.0, 464.0], 2.0), ([285.0, 470.0], 2.0)];
    let items = mech_items(&labels, &shapes, &circles, &segs, 1.0);
    let ef = items.iter().find(|i| i.kind == "exhaust_fan").unwrap_or_else(|| panic!("{items:?}"));
    let near = |a: [f64; 2], x: f64, y: f64| (a[0] - x).abs() <= 0.6 && (a[1] - y).abs() <= 0.6;
    assert_eq!(ef.route.len(), 3, "{ef:?}");
    assert!(near(ef.route[0], 311.2, 506.0), "{ef:?}");
    assert!(near(ef.route[1], 311.2, 458.0), "square turn level with the cap: {ef:?}");
    assert!(near(ef.route[2], 285.0, 458.0), "{ef:?}");
    assert_eq!(ef.size_in, Some((4.0, "drawn width")));
}

#[test]
fn a_trace_that_wanders_through_other_linework_is_not_the_fans_duct() {
    // From the fan a 4" pair runs south, then pairs of the same width zigzag east and west
    // (shelving, a bench) before ending by louvre circles beside the fan: no duct runs so.
    let rect = |a: [f64; 2], b: [f64; 2]| vec![(a, [b[0], a[1]]), ([b[0], a[1]], b), (b, [a[0], b[1]]), ([a[0], b[1]], a)];
    let mut segs: Vec<ViewSeg> = rect([0.0, 0.0], [12.0, 12.0]);
    let mut y = -2.0;
    let mut x = 6.0;
    for i in 0..6 {
        // South 20", then 40" east or west, alternating.
        segs.push(([x - 2.0, y], [x - 2.0, y - 20.0]));
        segs.push(([x + 2.0, y], [x + 2.0, y - 20.0]));
        y -= 26.0;
        let to = if i % 2 == 0 { x + 40.0 } else { x - 40.0 };
        segs.push(([x.min(to) + 4.0, y + 2.0], [x.max(to) - 4.0, y + 2.0]));
        segs.push(([x.min(to) + 4.0, y - 2.0], [x.max(to) - 4.0, y - 2.0]));
        x = to;
        y -= 6.0;
    }
    let circles = vec![([x, y - 4.0], 2.0), ([x + 5.0, y - 4.0], 2.0), ([x - 5.0, y - 4.0], 2.0)];
    let shapes = vec![([0.0, 0.0], [12.0, 12.0], true)];
    let labels = vec![("EF".to_string(), [14.0, 14.0])];
    let items = mech_items(&labels, &shapes, &circles, &segs, 1.0);
    let ef = items.iter().find(|i| i.kind == "exhaust_fan").unwrap_or_else(|| panic!("{items:?}"));
    assert!(ef.route.is_empty(), "{ef:?}");
}

#[test]
fn a_fan_with_no_drawn_duct_to_follow_gets_one_laid_to_its_cap_and_marked_inferred() {
    let (labels, shapes, circles, _) = ducted_fan_view(1.0);
    let items = mech_items(&labels, &shapes, &circles, &[], 1.0);
    let ef = items.iter().find(|i| i.kind == "exhaust_fan").unwrap_or_else(|| panic!("{items:?}"));
    let (route, made, basis) = fan_duct_route(ef, 1.0, "SAMPLE ROOM").unwrap_or_else(|| panic!("{ef:?}"));
    assert_eq!(made, cadaddy_walk3d::Made::Inferred);
    assert!(basis.contains("no drawn duct") && basis.contains("SAMPLE ROOM"), "{basis}");
    assert_eq!(route.len(), 3, "{route:?}");
    // A drawn duct that never reaches a cap is not followed either.
    let (labels, shapes, _, segs) = ducted_fan_view(1.0);
    let items = mech_items(&labels, &shapes, &[], &segs, 1.0);
    let ef = items.iter().find(|i| i.kind == "exhaust_fan").unwrap_or_else(|| panic!("{items:?}"));
    assert!(ef.route.is_empty() && fan_duct_route(ef, 1.0, "SAMPLE ROOM").is_none(), "{ef:?}");
}

#[test]
fn a_wall_cap_drawn_with_round_outlines_still_ends_the_fans_duct() {
    // Two true circles; the rest of the louvre drawn as round outlines (the caller reads
    // those as circles), so three make a cap.
    let (labels, shapes, mut circles, segs) = ducted_fan_view(1.0);
    circles.truncate(3);
    circles.push(([136.0, 268.0], 2.2));
    let items = mech_items(&labels, &shapes, &circles, &segs, 1.0);
    let ef = items.iter().find(|i| i.kind == "exhaust_fan").unwrap_or_else(|| panic!("{items:?}"));
    assert_eq!(ef.route.len(), 3, "{ef:?}");
    assert_eq!(duct_size_label("6\" Ø"), Some(6.0));
    assert_eq!(duct_size_label("4\"ø"), Some(4.0));
    assert_eq!(duct_size_label("4\"x6\""), None);
    assert_eq!(duct_size_label("10'"), None);
}

#[test]
fn a_louvre_circle_traced_as_a_polyline_is_round_and_a_short_duct_outline_is_not() {
    let v = |x: f64, y: f64| cadaddy_geom::PolyVertex { p: cadaddy_geom::Vec2::new(x, y), ..Default::default() };
    // A 4.4" circle as 16 points, at 2 units per inch.
    let circle: Vec<cadaddy_geom::PolyVertex> =
        (0..16).map(|i| f64::from(i) * std::f64::consts::TAU / 16.0).map(|a| v(500.0 + 4.4 * a.cos(), 80.0 + 4.4 * a.sin())).collect();
    let (c, r) = round_outline(&circle, true, 2.0).unwrap_or_else(|| panic!("round"));
    assert!((c[0] - 500.0).abs() < 1e-6 && (c[1] - 80.0).abs() < 1e-6 && (r - 4.4).abs() < 0.1, "{c:?} {r}");
    assert!(round_outline(&circle, false, 2.0).is_none(), "open is no outline");
    // A 5" x 4.4" duct piece with rounded ends: as wide as it is long, but not round.
    let mut piece = vec![v(0.0, 0.0), v(5.0, 0.0)];
    piece.extend(
        (1..8).map(|i| f64::from(i) * std::f64::consts::PI / 8.0 - std::f64::consts::FRAC_PI_2).map(|a| v(5.0 + 0.6 * a.cos(), 2.2 + 2.2 * a.sin())),
    );
    piece.extend([v(5.0, 4.4), v(0.0, 4.4)]);
    assert!(round_outline(&piece, true, 1.0).is_none(), "{piece:?}");
    // A dot is no louvre.
    let dot: Vec<cadaddy_geom::PolyVertex> = circle.iter().map(|p| v(p.p.x / 40.0, p.p.y / 40.0)).collect();
    assert!(round_outline(&dot, true, 1.0).is_none());
}

#[test]
fn a_duct_already_laid_along_a_fans_drawn_duct_is_that_duct_and_counted_once() {
    let systems: Vec<cadaddy_walk3d::MepSystem> = ["EA", "SA", "M-DUCT", "CW"]
        .iter()
        .filter_map(|n| {
            serde_json::from_value(
                json!({"name": n, "layer": n, "kind": if *n == "CW" { "pipe" } else { "duct" }, "size_in": [4.0, 0.0], "bottom_ft": 8.0}),
            )
            .ok()
        })
        .collect();
    assert_eq!(systems.len(), 4);
    let run = |system: &str, points: Vec<[f64; 2]>, made: cadaddy_walk3d::Made| {
        let mut r: cadaddy_walk3d::MepRun =
            serde_json::from_value(json!({"system": system, "level": "Level 1", "points": points, "size_in": [4.0, 0.0], "bottoms_ft": []}))
                .unwrap_or_else(|e| panic!("{e}"));
        r.made = made;
        r
    };
    let fan = vec![run("EA", vec![[0.0, 0.0], [0.0, 120.0], [40.0, 120.0]], cadaddy_walk3d::Made::Drawn)];
    let mut runs = vec![
        run("M-DUCT", vec![[2.0, 3.0], [2.0, 118.0]], cadaddy_walk3d::Made::Drawn),
        run("SA", vec![[1.0, 119.0], [39.0, 121.0], [3.0, 2.0]], cadaddy_walk3d::Made::Drawn),
        run("SA", vec![[300.0, 0.0], [300.0, 120.0]], cadaddy_walk3d::Made::Drawn),
        run("CW", vec![[1.0, 1.0], [1.0, 110.0]], cadaddy_walk3d::Made::Drawn),
        run("M-DUCT", vec![[0.0, 2.0], [0.0, 400.0]], cadaddy_walk3d::Made::Drawn),
    ];
    let (gone, by) = drop_fan_duct_repeats(&mut runs, &systems, &fan, 12.0);
    assert_eq!(gone, 2, "{runs:?}");
    assert_eq!(by.get("SA"), Some(&1));
    assert_eq!(by.get("M-DUCT"), Some(&1));
    assert_eq!(runs.len(), 3);
    // One followed on a typical room's view and laid into its room (derived) is the same.
    let copied = vec![run("EA", vec![[0.0, 0.0], [0.0, 120.0]], cadaddy_walk3d::Made::Derived)];
    let mut runs = vec![run("M-DUCT", vec![[2.0, 3.0], [2.0, 118.0]], cadaddy_walk3d::Made::Drawn)];
    assert_eq!(drop_fan_duct_repeats(&mut runs, &systems, &copied, 12.0).0, 1);
    // A fan's duct laid by rule (not followed on a drawing) takes nothing away.
    let laid = vec![run("EA", vec![[0.0, 0.0], [0.0, 120.0]], cadaddy_walk3d::Made::Inferred)];
    let mut runs = vec![run("M-DUCT", vec![[2.0, 3.0], [2.0, 118.0]], cadaddy_walk3d::Made::Drawn)];
    assert_eq!(drop_fan_duct_repeats(&mut runs, &systems, &laid, 12.0).0, 0);
}

#[test]
fn a_typical_rooms_ptac_is_laid_in_on_its_sub_base_not_on_the_floor() {
    let (bottom, said) = stamped_unit_mount("ptac", 9.0);
    assert!((bottom - 4.0 / 12.0).abs() < 1e-9, "{bottom}");
    assert!(said.starts_with("M-EQUIP-MOUNT"), "{said}");
    // A kind no mounting names stays on the floor, said so.
    assert_eq!(stamped_unit_mount("water_heater", 9.0), (0.0, "rule: on the floor, 16\" high".to_string()));
}

#[test]
fn a_typical_rooms_mechanical_view_gives_its_ptac_and_exhaust_fan() {
    // As M-5's MECH ENLARGED DOUBLE QUEEN draws them (inches): the PTAC tag and its type, the
    // PTAC (42" x 12") at the window, a nightstand-sized box, the exhaust fan with no tag (a
    // box in a box) and its wall cap's four louvre circles; a toilet's two circles.
    let labels = vec![
        ("PTAC".to_string(), [52316.0, 1323.0]),
        ("1".to_string(), [52326.0, 1318.0]),
        ("T".to_string(), [52427.0, 1111.0]),
        ("10".to_string(), [52333.0, 1013.0]),
    ];
    let shape = |c: [f64; 2], w: f64, h: f64, closed: bool| ([c[0] - w / 2.0, c[1] - h / 2.0], [c[0] + w / 2.0, c[1] + h / 2.0], closed);
    let shapes = vec![
        shape([52362.0, 1333.0], 41.9, 12.3, false),
        shape([52302.0, 1273.0], 16.0, 26.0, true),
        shape([52308.0, 1067.0], 13.8, 11.5, true),
        shape([52308.0, 1067.0], 13.8, 11.5, true),
        shape([52308.0, 1067.0], 14.9, 13.3, true),
        shape([52308.0, 1112.0], 23.7, 26.8, true),
    ];
    let circles = vec![
        ([52288.0, 1023.0], 2.0),
        ([52288.0, 1028.0], 2.0),
        ([52287.0, 1034.0], 2.0),
        ([52287.0, 1040.0], 2.0),
        ([52329.0, 1111.0], 3.5),
        ([52329.0, 1103.0], 3.5),
    ];
    let items = mech_items(&labels, &shapes, &circles, &[], 1.0);
    assert_eq!(items.len(), 2, "{items:?}");
    let ptac = items.iter().find(|i| i.kind == "ptac").unwrap();
    assert_eq!(ptac.tag, "PTAC-1");
    assert!((ptac.hi[0] - ptac.lo[0] - 41.9).abs() < 1e-6, "{ptac:?}");
    let ef = items.iter().find(|i| i.kind == "exhaust_fan").unwrap();
    assert!(((ef.lo[0] + ef.hi[0]) / 2.0 - 52308.0).abs() < 1e-6 && ((ef.lo[1] + ef.hi[1]) / 2.0 - 1067.0).abs() < 1e-6, "{ef:?}");
    let cap = ef.cap.unwrap();
    assert!((cap[0] - 52287.5).abs() < 0.6 && (cap[1] - 1031.25).abs() < 0.6, "{cap:?}");
    // With an EF tag the fan is the square by it.
    let mut tagged = labels.clone();
    tagged.push(("EF-3".to_string(), [52320.0, 1080.0]));
    tagged.push(("EF".to_string(), [52296.0, 1050.0]));
    let items = mech_items(&tagged, &shapes, &circles, &[], 1.0);
    assert!(items.iter().any(|i| i.kind == "exhaust_fan" && i.tag == "EF-3"), "{items:?}");
    assert_eq!(items.iter().filter(|i| i.kind == "exhaust_fan").count(), 1, "one fan tagged twice: {items:?}");
    // A typical room's connection tags go to its equipment.
    let eq = cadaddy_walk3d::MepEquipment {
        tag: "EF".into(),
        kind: "exhaust_fan".into(),
        level: "Level 3".into(),
        min: [10.0, 10.0],
        max: [24.0, 22.0],
        bottom_ft: 7.0 + 10.0 / 12.0,
        properties: [("room".to_string(), "315".to_string())].into_iter().collect(),
        ..Default::default()
    };
    let mut devs = vec![super::super::readers::ReadDevice {
        tag: "EF".into(),
        at: [100.0, 100.0],
        level: "Level 3".into(),
        room: "315".into(),
        ..Default::default()
    }];
    assert_eq!(connect_to_equipment(std::slice::from_ref(&eq), &mut devs, 180.0), 1);
    assert_eq!(devs[0].at, [17.0, 16.0]);
    assert_eq!(devs[0].aff_in, Some(94.0));
    // A tag on the overall plan (no room yet): the nearest fan within reach, none past it.
    let mut far = vec![super::super::readers::ReadDevice { tag: "EF".into(), at: [17.0, 300.0], level: "Level 3".into(), ..Default::default() }];
    assert_eq!(connect_to_equipment(std::slice::from_ref(&eq), &mut far, 180.0), 0);
    let mut near = vec![super::super::readers::ReadDevice { tag: "EF".into(), at: [17.0, 120.0], level: "Level 3".into(), ..Default::default() }];
    assert_eq!(connect_to_equipment(&[eq], &mut near, 180.0), 1);
    assert_eq!(near[0].at, [17.0, 16.0]);
}

/// Q6159: a mechanical plan's mark of a fan is the fan (built as equipment), not a device; the
/// electrical plan's mark of it is its connection and stays, as do the mechanical plan's other
/// devices.
#[test]
fn a_mechanical_plans_fan_mark_is_no_device() {
    let dv = |tag: &str, sheet: &str| super::super::readers::ReadDevice { tag: tag.into(), sheet: sheet.into(), ..Default::default() };
    let mut v = vec![dv("EF", "M-9"), dv("EF-2", "M-9/1"), dv("PTAC-1", "M-9"), dv("T", "M-9"), dv("EF", "E-9"), dv("REC", "E-9")];
    assert_eq!(drop_equipment_marks(&mut v), 3);
    let left: Vec<String> = v.iter().map(|d| format!("{} {}", d.tag, d.sheet)).collect();
    assert_eq!(left, ["T M-9", "EF E-9", "REC E-9"]);
}
