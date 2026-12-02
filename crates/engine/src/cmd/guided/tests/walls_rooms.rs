use super::*;

#[test]
fn the_documents_key_count_is_read_and_gates_the_guest_rooms() {
    assert_eq!(stated_keys("NEW 120 KEY HOTEL"), Some(120));
    assert_eq!(stated_keys("A 4-STORY, 96-KEY MOTEL"), Some(96));
    assert_eq!(stated_keys("GUEST ROOMS: 58"), Some(58));
    assert_eq!(stated_keys("TOTAL KEYS 40"), Some(40));
    assert_eq!(stated_keys("40 GUESTROOMS ON 3 FLOORS"), Some(40));
    // Keys for locks and panels, a room count of something else: none.
    assert_eq!(stated_keys("PROVIDE 2 KEYS PER LOCK"), None);
    assert_eq!(stated_keys("PANELBOARD DOOR WITH 2 KEYS - HOTEL STANDARD"), None);
    assert_eq!(stated_keys("2 ROOMS"), None);
    assert_eq!(stated_keys("SEE SHEET A-901"), None);
    let room = |name: &str, number: &str, level: &str| json!({"name": name, "number": number, "level": level});
    let rooms = vec![
        room("KING", "5001", "1"),
        room("DOUBLE KING", "5002", "1"),
        room("SUITE ADA", "5003", "1"),
        room("LOBBY", "5004", "1"),
        room("CORRIDOR", "5000", "1"),
        // A laundry for the guests and a note naming the guest rooms are no keys.
        room("GUEST", "5005", "1"),
        room("FOR GUEST ROOM LAYOUTS SEE", "", "1"),
    ];
    assert!(guest_room_name("GUEST ROOM") && guest_room_name("GUESTROOM 2") && guest_room_name("KING SUITE"));
    assert!(!guest_room_name("GUEST LAUNDRY") && !guest_room_name("LOBBY"));
    let stated = vec![
        (3, "G-901".to_string(), "NEW 3 KEY INN".to_string()),
        (3, "A-901".to_string(), "3 GUEST ROOMS".to_string()),
        (4, "X".to_string(), "4 GUEST ROOMS".to_string()),
    ];
    let g = keys_gate(&stated, &rooms).unwrap_or_default();
    assert_eq!(g["stated"], 3, "{g}");
    assert_eq!(g["source"]["sheet"], "G-901");
    assert_eq!(g["other_counts"], json!([4]));
    assert_eq!(g["guest_rooms"], 3);
    assert_eq!(g["gate"], "pass");
    // A guest room merged into its neighbour or left unnumbered fails the gate.
    let mut short = rooms.clone();
    short.remove(0);
    short.push(room("KING", "", "1"));
    let g = keys_gate(&stated[..1], &short).unwrap_or_default();
    assert_eq!((g["guest_rooms"].as_u64(), g["numbered"].as_u64(), g["unnumbered"].as_u64()), (Some(3), Some(2), Some(1)), "{g}");
    assert_eq!(g["gate"], "fail");
    assert!(keys_gate(&[], &rooms).is_none());
}

/// fix-room-enlarged-view-copied-up: a view title giving room numbers (or a room on a floor)
/// names those rooms, not their type, unless it says it is typical.
#[test]
fn a_view_titled_for_its_rooms_is_theirs_not_its_types() {
    assert_eq!(titled_room_numbers("ENLARGED STORAGE ROOM #201"), ["201"]);
    assert_eq!(titled_room_numbers("Enlarged Storage Rooms 201, 301 and 401"), ["201", "301", "401"]);
    assert_eq!(titled_room_numbers("POWER PLAN - RM 12A"), ["12A"]);
    assert_eq!(titled_room_numbers("ENLARGED STORAGE #305 - 1/4\" = 1'-0\""), ["305"]);
    assert!(titled_room_numbers("ENLARGED STORAGE - LEVEL 02").is_empty(), "a level's number is no room's");
    assert!(titled_room_numbers("2ND FLOOR STORAGE ROOM").is_empty());
    assert!(titled_room_numbers("ROOM 201 ELEVATION 3").len() == 1, "only the number after ROOM");
    for (title, named) in [
        ("ENLARGED STORAGE ROOM #201", true),
        ("ELECTRICAL - 2ND FLOOR - STORAGE ROOM", true),
        ("TYPICAL STORAGE ROOM #201", false),
        ("STORAGE ROOM 201 (TYP.)", false),
        ("ENLARGED STORAGE ROOM", false),
        ("ENLARGED STUDIO K", false),
    ] {
        assert_eq!(names_its_rooms(title), named, "{title}");
    }
    let storage: BTreeSet<String> = BTreeSet::from(["STORAGE".to_string()]);
    let types = BTreeSet::from([storage.clone()]);
    let vocabulary = storage.clone();
    assert_eq!(view_room_type("ENLARGED STORAGE ROOM #201", &types, &vocabulary), None);
    assert_eq!(view_room_type("TYPICAL STORAGE ROOM", &types, &vocabulary), Some(storage.clone()));
    assert_eq!(view_room_type("ENLARGED STORAGE", &types, &vocabulary), Some(storage.clone()));
    // Q6952: a view titled by its side of the site is that building's own plan, not one standing
    // for every room of the type, unless it says it is typical.
    assert_eq!(view_room_type("S.STORAGE ELECT PLAN", &types, &vocabulary), None);
    assert_eq!(view_room_type("NORTH STORAGE PLAN", &types, &vocabulary), None);
    assert_eq!(view_room_type("TYPICAL STORAGE - NORTH WING", &types, &vocabulary), Some(storage.clone()));
    assert_eq!(view_room_type("ENLARGED STORAGE N.T.S.", &types, &vocabulary), Some(storage.clone()));
    // An elevation's side is its wall's.
    assert_eq!(view_room_type("STORAGE - EAST WALL", &types, &vocabulary), Some(storage.clone()));
    assert_eq!(view_room_type("STORAGE NORTH ELEVATION", &types, &vocabulary), Some(storage));
    let sq = vec![cadaddy_geom::Vec2::new(0.0, 0.0), cadaddy_geom::Vec2::new(10.0, 0.0), cadaddy_geom::Vec2::new(10.0, 10.0)];
    let rooms: Vec<JobRoom> = [("201", "2"), ("301", "3"), ("401", "4")]
        .iter()
        .map(|(n, l)| ("STORAGE".to_string(), (*l).to_string(), sq.clone(), (*n).to_string()))
        .collect();
    assert_eq!(rooms_of_view("ENLARGED STORAGE ROOM #201", &rooms), [0]);
    assert_eq!(rooms_of_view("ENLARGED STORAGE ROOMS 201 AND 401", &rooms), [0, 2]);
    assert_eq!(rooms_of_view("ELECTRICAL - 3RD FLOOR - STORAGE ROOM", &rooms), [1]);
    assert!(rooms_of_view("ENLARGED STORAGE ROOM #999", &rooms).is_empty());
}

/// Q6721: each room is laid from the plan of its own unit type, an accessible variant's
/// included: the accessible unit (here the only one of its kind) takes the accessible plan's
/// receptacle where that plan draws it, the typical units the typical plan's only. Where the
/// job's rooms don't say which units are accessible, the accessible plan is never laid into
/// the plain type's rooms.
#[test]
fn an_accessible_units_plan_goes_into_its_own_rooms_never_the_typical_ones() {
    let (s, job, read) = variant_plans_set("ENLARGED QUEEN", "ENLARGED ACC. QUEEN", &["QUEEN", "QUEEN", "QUEEN ADA"]);
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    // Each room's devices, and whether each is within 6 in of where its type's plan draws it
    // (the check the finding names).
    let of = |room: &str, want: &[(&str, [f64; 2])]| -> bool {
        let mut got: Vec<(&str, [f64; 2])> = stamped.devices.iter().filter(|d| d.room == room).map(|d| (d.handle.as_str(), d.at)).collect();
        got.sort_by(|a, b| a.0.cmp(b.0));
        got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1[0] - w.1[0]).hypot(g.1[1] - w.1[1]) <= 6.0)
    };
    let typ = |x: f64| [("TYP", [x + 20.0, 20.0]), ("TYP2", [x + 130.0, 140.0])];
    assert!(of("201", &typ(10_000.0)) && of("202", &typ(10_400.0)), "{:?} {:?}", stamped.devices, stamped.report);
    assert!(of("203", &[("ACC", [10_920.0, 260.0])]), "the accessible unit from its own plan: {:?} {:?}", stamped.devices, stamped.report);
    // No room says it is the accessible one: its plan goes into none of the queens.
    let (s, job, read) = variant_plans_set("ENLARGED QUEEN", "ENLARGED ACC. QUEEN", &["QUEEN", "QUEEN"]);
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    assert!(stamped.devices.iter().all(|d| d.handle != "ACC"), "{:?}", stamped.devices);
    assert_eq!(stamped.devices.len(), 4, "the typical plan's two in each queen: {:?}", stamped.report);
    // An accessible variant typed by another of the rules' words (ACCESSIBLE): the same.
    let (types, vocabulary) = room_types_of(["KING", "KING", "KING ACCESSIBLE"].into_iter());
    assert_eq!(view_room_type("ENLARGED ACCESSIBLE KING", &types, &vocabulary), Some(type_words("ADA KING", None)));
    assert_eq!(view_room_type("ENLARGED KING", &types, &vocabulary), Some(type_words("KING", None)));
    let (types, vocabulary) = room_types_of(["KING", "KING"].into_iter());
    assert_eq!(view_room_type("ENLARGED ADA KING", &types, &vocabulary), None, "no accessible king: no type of the job's");
    // One lobby is still no type (only a variant of a type is a type alone).
    let (types, _) = room_types_of(["KING", "KING", "LOBBY", "LOBBY ADA"].into_iter());
    assert_eq!(types.len(), 1, "{types:?}");
}

/// Q6351: a guest room of a type no typical-room plan is drawn for (a wider unit of a typical
/// type, its name the type's words and more) had no unit panel: it takes the panel the type's
/// plan letters (derived, its basis said), laid into it as the plan lays into its own rooms,
/// and none of the plan's devices (the floor's plans show those). A room of a type of its own
/// (not a variant) takes nothing, and the unit-panel check lists it.
#[test]
fn a_guest_room_of_a_variant_type_takes_its_types_unit_panel() {
    let (s, job, read) = variant_rooms_set("UNIT POWER PLAN - KING", "KING CORNER");
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    let devices: BTreeSet<&str> = stamped.devices.iter().map(|d| d.room.as_str()).collect();
    assert_eq!(devices, BTreeSet::from(["501", "601"]), "the view's devices only in its own type's rooms: {:?}", stamped.report);
    let panelled: Vec<&str> = stamped.panels.iter().filter(|(_, at)| !at.is_empty()).map(|(r, _)| r.as_str()).collect();
    assert_eq!(panelled, ["501", "503", "601", "603"], "{:?}", stamped.panels);
    assert!(["503", "603"].iter().all(|r| stamped.rooms.get(*r).is_some_and(|(_, _, typical)| *typical)), "{:?}", stamped.rooms.keys());
    assert_eq!(stamped.derived_panels.keys().map(String::as_str).collect::<Vec<_>>(), ["503", "603"]);
    assert!(stamped.derived_panels.values().all(|b| b.starts_with("derived") && b.contains("E-907 UNIT POWER PLAN - KING")));
    // Each in its own room.
    for (room, at) in &stamped.panels {
        let (_, outline, _) = stamped.rooms.get(room).unwrap();
        let b = cadaddy_geom::Bounds2::from_points(outline.iter().copied());
        assert!(
            at.iter().all(|(_, p)| p[0] >= b.min.x - 1.0 && p[0] <= b.max.x + 1.0 && p[1] >= b.min.y - 1.0 && p[1] <= b.max.y + 1.0),
            "{room}: {at:?}"
        );
    }
    // The panels built from them: the variant rooms' derived, the rest as before.
    let (mut gear, _) = super::super::printcond::room_panel_equipment(&stamped.panels, &stamped.rooms, 12.0);
    mark_derived_panels(&mut gear, &stamped.derived_panels);
    let status = |room: &str| {
        gear.iter().find(|g| g.properties.get("ROOM").map(String::as_str) == Some(room)).and_then(|g| g.properties.get("STATUS").cloned())
    };
    assert_eq!((status("501"), status("503").as_deref()), (None, Some("derived")));
    assert_eq!(gear.iter().find(|g| g.properties.get("ROOM").map(String::as_str) == Some("603")).map(|g| g.tag.as_str()), Some("U-603"));
    let check = unit_panel_check(&job, &gear, &stamped.rooms);
    assert_eq!((check["units"].as_u64(), check["units_with_panel"].as_u64()), (Some(4), Some(4)), "{check:#}");
    assert_eq!(check["by_level"]["Level 5"], json!({"units": 2, "with_panel": 2}), "{check:#}");
    // A type of its own no plan is drawn for (not a variant of one): no panel, and listed.
    let (s, mut job, read) = variant_rooms_set("UNIT POWER PLAN - KING", "STUDIO");
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    assert!(stamped.derived_panels.is_empty() && !stamped.panels.contains_key("503"), "{:?}", stamped.panels);
    let (gear, _) = super::super::printcond::room_panel_equipment(&stamped.panels, &stamped.rooms, 12.0);
    let check = unit_panel_check(&job, &gear, &stamped.rooms);
    let missing: Vec<&str> = check["units_without_panel"].as_array().unwrap().iter().filter_map(|v| v["room"].as_str()).collect();
    assert_eq!(missing, ["503", "603"], "{check:#}");
    assert_eq!(check["stated_keys"].as_u64(), Some(5));
    unit_panel_findings(&mut job, &check);
    let said: Vec<&str> = job.findings.iter().map(|f| f.description.as_str()).collect();
    assert!(said.iter().any(|d| d.starts_with("2 guest unit(s) without a unit panel: 503, 603")), "{said:?}");
    assert!(said.iter().any(|d| d.contains("5 keys stated, 4 units read")), "{said:?}");
}

/// A unit's trace that leaked through the wall into its neighbour (two units wide) is cut back
/// to its own half; the neighbour, and a room no smaller one is inside, stay.
#[test]
fn a_room_trace_that_took_in_its_neighbour_is_cut_back() {
    let v = |x: f64, y: f64| cadaddy_geom::Vec2::new(x, y);
    let rect = |x0: f64, x1: f64| vec![v(x0, 0.0), v(x1, 0.0), v(x1, 360.0), v(x0, 360.0)];
    let mut rooms: Vec<JobRoom> = vec![
        ("DOUBLE Q".into(), "3".into(), rect(0.0, 144.0), "326".into()),
        ("DOUBLE Q".into(), "3".into(), rect(6.0, 294.0), "328".into()),
        ("DOUBLE Q".into(), "3".into(), rect(300.0, 444.0), "330".into()),
        ("LOBBY".into(), "1".into(), rect(0.0, 900.0), "141".into()),
    ];
    trim_swallowed(&mut rooms);
    let xs = |i: usize| rooms.get(i).map(|r| r.2.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p.x), a.1.max(p.x))));
    assert_eq!(xs(1), Some((144.0, 294.0)), "328 cut back to its own half");
    assert_eq!(xs(0), Some((0.0, 144.0)));
    assert_eq!(xs(2), Some((300.0, 444.0)));
    assert_eq!(xs(3), Some((0.0, 900.0)), "another level's room");
    // A trace that took in part of its neighbour (the neighbour reaching in from its side, no
    // smaller one inside) is cut back to where the neighbour ends.
    let mut rooms: Vec<JobRoom> =
        vec![("DOUBLE Q".into(), "2".into(), rect(0.0, 144.0), "230".into()), ("DOUBLE Q".into(), "2".into(), rect(64.0, 294.0), "232".into())];
    trim_swallowed(&mut rooms);
    assert_eq!(xs(1), Some((144.0, 294.0)), "232 cut back to where 230 ends");
    assert_eq!(xs(0), Some((0.0, 144.0)));
}

/// A made-up job of two plan sheets side by side, levels 1 and 2, each with a fixture
/// schedule (types A, B) and junk tags. Every device the devices stage counts becomes one
/// model element on its sheet's level and one BOM unit (Q5271 MUSTS 1, 2, 4, 5).
#[test]
fn a_typical_room_plans_title_names_its_room_type() {
    let words = |t: &str| type_words(t, None);
    let vocabulary: BTreeSet<String> = ["DOUBLE Q", "SINGLE Q", "SINGLE Q ADA"].iter().flat_map(|n| words(n)).collect();
    let title = |t: &str| type_words(t, Some(&vocabulary));
    assert_eq!(title("ENLARGED DOUBLE QUEEN"), words("DOUBLE Q"));
    assert_eq!(title("UNIT ELECTRICAL PLAN - SINGLE QUEEN"), words("SINGLE Q"));
    assert_eq!(title("ENLARGED QUEEN"), words("SINGLE Q"), "a QUEEN room is the single one");
    assert_eq!(title("ENLARGED ACC. QUEEN"), words("SINGLE Q ADA"));
    assert_ne!(title("ENLARGED ACC. DOUBLE QUEEN"), words("DOUBLE Q"));
    assert!(title("ELECTRICAL - 1ST FLOOR - MEP ROOM").is_empty());
}

#[test]
fn a_typical_floors_room_takes_the_number_of_the_same_room_above_it() {
    let v = cadaddy_geom::Vec2::new;
    let room = |h: u64, level: &str, name: &str, number: Option<&str>, x: f64| super::super::bspec::RoomElement {
        handle: cadaddy_doc::Handle(h),
        level: level.into(),
        name: name.into(),
        number: number.map(String::from),
        area_sf: 200.0,
        printed_sf: None,
        ceiling_ft: 9.0,
        finish: None,
        finish_source: String::new(),
        source: cadaddy_doc::Handle(0),
        outline: vec![v(x, 0.0), v(x + 120.0, 0.0), v(x + 120.0, 240.0), v(x, 240.0)],
        z: 0.0,
    };
    let rooms = [
        room(1, "Level 3", "SINGLE Q", Some("305"), 0.0),
        room(2, "Level 2", "SINGLE Q", None, 6.0),
        // Another kind of room over it, and one a bay over: no number from them.
        room(3, "Level 4", "DOUBLE Q", None, 0.0),
        room(4, "Level 4", "SINGLE Q", None, 400.0),
        // 205 is already a room of level 2's: never twice.
        room(5, "Level 3", "SINGLE Q", Some("306"), 1000.0),
        room(6, "Level 2", "SINGLE Q", None, 1000.0),
        room(7, "Level 2", "STORAGE", Some("206"), 3000.0),
        // Known by its number alone above; the same room traced a little bigger below.
        room(8, "Level 3", "Room 309", Some("309"), 2000.0),
        room(9, "Level 2", "SINGLE Q", None, 2004.0),
        // Traced without its bathroom (60 shorter) below: the middles 2.5' apart, each in the other.
        room(10, "Level 3", "SINGLE Q", Some("331"), 4000.0),
        room(11, "Level 2", "SINGLE Q", None, 4000.0),
    ];
    let mut rooms = rooms.to_vec();
    rooms[8].area_sf = 250.0;
    rooms[10].outline = vec![v(4000.0, 0.0), v(4120.0, 0.0), v(4120.0, 180.0), v(4000.0, 180.0)];
    rooms[10].area_sf = 150.0;
    assert_eq!(
        stacked_numbers(&rooms, 12.0),
        vec![(cadaddy_doc::Handle(2), "205".to_string()), (cadaddy_doc::Handle(9), "209".to_string()), (cadaddy_doc::Handle(11), "231".to_string())]
    );
}

#[test]
fn a_number_a_room_of_the_level_has_is_not_given_again() {
    let room = |level: &str, name: &str, number: Option<&str>| super::super::bspec::RoomElement {
        handle: cadaddy_doc::Handle(1),
        level: level.into(),
        name: name.into(),
        number: number.map(String::from),
        area_sf: 100.0,
        printed_sf: None,
        ceiling_ft: 9.0,
        finish: None,
        finish_source: String::new(),
        source: cadaddy_doc::Handle(0),
        outline: Vec::new(),
        z: 0.0,
    };
    let rooms = [room("Level 1", "CORRIDOR", Some("100")), room("Level 1", "Room 102", Some("102")), room("Level 2", "CORRIDOR", None)];
    // The corridor's other piece doesn't take 100 again; level 2's corridor may.
    assert!(number_taken(&rooms, "1", "100") && number_taken(&rooms, "Level 1", " 100 "));
    assert!(!number_taken(&rooms, "Level 2", "100") && !number_taken(&rooms, "Level 1", "101"));
    // A "Room 102" traced from the label is the room 102 goes to.
    assert!(!number_taken(&rooms, "Level 1", "102"));
}

#[test]
fn a_run_through_the_elevator_shaft_is_a_clash_and_one_beside_it_is_not() {
    let shaft = cadaddy_walk3d::Circulation {
        kind: cadaddy_walk3d::CirculationKind::Hoistway,
        level: "Level 2".into(),
        name: "ELEV.".into(),
        at: [100.0, 100.0],
        rects: vec![[[60.0, 60.0], [156.0, 156.0]]],
    };
    let corridor =
        cadaddy_walk3d::Circulation { kind: cadaddy_walk3d::CirculationKind::Corridor, rects: vec![[[0.0, 0.0], [600.0, 60.0]]], ..shaft.clone() };
    let run = |level: &str, points: Vec<[f64; 2]>| -> cadaddy_walk3d::MepRun {
        serde_json::from_value(json!({"system": "SA", "level": level, "points": points, "size_in": [12, 8], "bottoms_ft": [9]})).unwrap()
    };
    let runs = [
        // Straight through the shaft.
        run("2", vec![[0.0, 100.0], [300.0, 100.0]]),
        // Along the face of its wall (inside the clearance), and past it.
        run("Level 2", vec![[0.0, 59.0], [300.0, 59.0], [300.0, 300.0]]),
        run("Level 2", vec![[0.0, 160.0], [300.0, 160.0]]),
        // Through it, but on another floor.
        run("Level 3", vec![[100.0, 0.0], [100.0, 300.0]]),
        // A corner of it cut by the last leg.
        run("Level 2", vec![[0.0, 0.0], [40.0, 40.0], [140.0, 200.0]]),
        // Down the corridor: allowed.
        run("Level 2", vec![[0.0, 30.0], [600.0, 30.0]]),
    ];
    assert_eq!(runs_through_hoistways(&runs, &[shaft, corridor], 12.0), vec![0, 4]);
}

#[test]
fn a_shell_holding_half_its_floors_rooms_is_not_the_building() {
    let v = cadaddy_geom::Vec2::new;
    // The west half of a 100' x 50' floor enclosed; rooms along its whole length.
    let half = [[v(0.0, 0.0), v(600.0, 600.0)]];
    let whole = [[v(0.0, 0.0), v(1200.0, 600.0)]];
    let rooms: Vec<[f64; 2]> = (0..10).map(|i| [60.0 + f64::from(i) * 120.0, 300.0]).collect();
    assert_eq!(shell_holds_rooms(&half, &rooms), (false, 5));
    assert_eq!(shell_holds_rooms(&whole, &rooms), (true, 10));
    assert_eq!(shell_holds_rooms(&half, &[]), (true, 0));
}

/// Q6285: every room the rooms stage kept with an outline is in the model after the build:
/// one the build's trace missed is built from the stage's trace; one that can't be is
/// reported with why.
#[test]
fn a_kept_room_the_build_missed_is_built_or_reported_with_why() {
    let mut s = Session::empty();
    s.execute("new", &json!({})).unwrap();
    let sp = cadaddy_walk3d::BuildingSpec::from_json(
        &json!({
            "units_per_foot": 12.0,
            "levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "attr": "1"},
                {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "attr": "2"},
            ],
        })
        .to_string(),
    )
    .unwrap();
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let v = cadaddy_geom::Vec2::new;
    let square = |x: f64, y: f64| vec![v(x, y), v(x + 144.0, y), v(x + 144.0, y + 144.0), v(x, y + 144.0)];
    // The build made room 101 (traced from its own label, a little off the stage's trace).
    let built = super::super::bspec::add_room_element(
        s.doc_mut().unwrap(),
        &sp,
        "Level 1",
        &square(2.0, 2.0),
        "OFFICE",
        v(0.0, 0.0),
        &["number:101".to_string()],
    );
    assert!(built.is_some());
    let room = |name: &str, number: &str, level: &str, x: f64| {
        let o: Vec<[f64; 2]> = square(x, 0.0).iter().map(|p| [p.x, p.y]).collect();
        json!({"name": name, "number": number, "level": level, "sheet": "A-1", "at": [x + 20.0, 70.0], "outline": o})
    };
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let mut trade = room("JANITOR", "105", "1", 600.0);
    trade["other_trade"] = json!(true);
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [
            room("OFFICE", "101", "1", 0.0),
            room("STORAGE", "102", "1", 200.0),
            room("LOBBY", "", "", 400.0),
            room("SUITE", "701", "7", 400.0),
            room("LAUNDRY", "", "1", 2000.0),
            trade,
        ]}));
    }
    let shells = vec![("Level 1".to_string(), vec![[v(0.0, 0.0), v(1000.0, 1000.0)]])];
    let (n, not_built) = build_kept_rooms(&mut s, &job, Some(&shells)).unwrap();
    assert_eq!(n, 1, "STORAGE built from its trace");
    let rooms = super::super::bspec::room_elements(s.doc().unwrap());
    let mut got: Vec<(String, Option<String>)> = rooms.iter().map(|r| (r.name.clone(), r.number.clone())).collect();
    got.sort();
    assert_eq!(got, vec![("OFFICE".to_string(), Some("101".to_string())), ("STORAGE".to_string(), Some("102".to_string()))]);
    let why: Vec<(String, String)> =
        not_built.iter().map(|r| (r["name"].as_str().unwrap_or("").to_string(), r["why"].as_str().unwrap_or("").to_string())).collect();
    assert_eq!(
        why,
        vec![
            ("LOBBY".to_string(), "its plan has no level".to_string()),
            ("SUITE".to_string(), "level 7 is not a level of the model".to_string()),
            ("LAUNDRY".to_string(), "outside the exterior walls of Level 1".to_string()),
        ]
    );
    // Asked again: nothing more to build (the rooms are in the model now).
    let (again, _) = build_kept_rooms(&mut s, &job, Some(&shells)).unwrap();
    assert_eq!(again, 0);
}

/// Q6535: a room element whose trace ran over the next room (an opening its floor trace
/// didn't close) doesn't hide that room: it is laid again on its own floor-plan trace and the
/// room it ran over is built; with no trace of its own to lay it on, the room is reported.
#[test]
fn a_room_another_rooms_trace_ran_over_is_built_and_that_room_laid_on_its_own_trace() {
    let sp = cadaddy_walk3d::BuildingSpec::from_json(
        &json!({"units_per_foot": 12.0, "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "attr": "1"}]}).to_string(),
    )
    .unwrap();
    let v = cadaddy_geom::Vec2::new;
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)];
    let pts = |o: &[cadaddy_geom::Vec2]| -> Vec<[f64; 2]> { o.iter().map(|p| [p.x, p.y]).collect() };
    // The floor plan: a hall (0..240) open to a study beside it (240..480); the build's trace
    // of the hall ran through the opening over both.
    let setup = |hall_traced: bool| {
        let mut s = Session::empty();
        s.execute("new", &json!({})).unwrap();
        s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
        let over = super::super::bspec::add_room_element(
            s.doc_mut().unwrap(),
            &sp,
            "Level 1",
            &rect(0.0, 0.0, 480.0, 240.0),
            "HALL",
            v(0.0, 0.0),
            &["number:201".to_string(), "finish:CPT-1".to_string()],
        );
        assert!(over.is_some());
        // A closet inside the study's box, beside its label: no room over it.
        let closet = super::super::bspec::add_room_element(
            s.doc_mut().unwrap(),
            &sp,
            "Level 1",
            &rect(250.0, 10.0, 280.0, 40.0),
            "CLOSET",
            v(0.0, 0.0),
            &["number:203".to_string()],
        );
        assert!(closet.is_some());
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let mut rooms = vec![
            json!({"name": "STUDY", "number": "202", "level": "1", "sheet": "A-1", "at": [360.0, 120.0], "outline": pts(&rect(240.0, 0.0, 480.0, 240.0))}),
        ];
        if hall_traced {
            rooms.push(json!({"name": "HALL", "number": "201", "level": "1", "sheet": "A-1", "at": [120.0, 120.0], "outline": pts(&rect(0.0, 0.0, 240.0, 240.0))}));
        }
        if let Some(st) = job.stage_mut(StageName::Rooms) {
            st.result = Some(json!({ "rooms": rooms }));
        }
        (s, job)
    };
    let shells = vec![("Level 1".to_string(), vec![[v(-10.0, -10.0), v(1000.0, 1000.0)]])];
    let (mut s, job) = setup(true);
    let (n, not_built) = build_kept_rooms(&mut s, &job, Some(&shells)).unwrap();
    assert_eq!((n, not_built.len()), (1, 0), "{not_built:?}");
    let mut rooms: Vec<(String, Option<String>, f64)> = super::super::bspec::room_elements(s.doc().unwrap())
        .into_iter()
        .map(|r| (r.name.clone(), r.number.clone(), cadaddy_geom::shoelace(&r.outline).abs()))
        .collect();
    rooms.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        rooms,
        vec![
            ("CLOSET".to_string(), Some("203".to_string()), 30.0 * 30.0),
            ("HALL".to_string(), Some("201".to_string()), 240.0 * 240.0),
            ("STUDY".to_string(), Some("202".to_string()), 240.0 * 240.0)
        ]
    );
    // The hall laid again keeps its tags.
    let hall = s.doc().unwrap().model.iter().find(|e| super::super::bspec::room_tag(e, "number:") == Some("201")).cloned().unwrap();
    assert_eq!(super::super::bspec::room_tag(&hall, "finish:"), Some("CPT-1"));
    assert!(super::super::bspec::room_tag(&hall, "basis:").is_some_and(|b| b.contains("ran over room 202")));
    // No trace of the hall's own: the study is reported, the hall left as it is.
    let (mut s, job) = setup(false);
    let (n, not_built) = build_kept_rooms(&mut s, &job, Some(&shells)).unwrap();
    assert_eq!(n, 0);
    assert!(not_built.first().and_then(|r| r["why"].as_str()).is_some_and(|w| w.contains("inside room HALL 201")), "{not_built:?}");
}

/// Q6856: a room the stage traced round a corner of the building (a patio wrapping two sides)
/// has its box's middle on a room inside the building, though the middle is no point of the
/// patio. The patio is built, and the room inside keeps its own floor: it is not laid again on
/// its rooms-stage trace (a sliver round its tag) as though its floor ran over the patio.
#[test]
fn a_room_traced_round_a_corner_runs_over_no_room_holding_its_box_middle() {
    let sp = cadaddy_walk3d::BuildingSpec::from_json(
        &json!({"units_per_foot": 12.0, "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "attr": "1"}]}).to_string(),
    )
    .unwrap();
    let v = cadaddy_geom::Vec2::new;
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)];
    let pts = |o: &[cadaddy_geom::Vec2]| -> Vec<[f64; 2]> { o.iter().map(|p| [p.x, p.y]).collect() };
    let mut s = Session::empty();
    s.execute("new", &json!({})).unwrap();
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    // A work room at the building's south-east corner (360..480 x 0..120).
    let room = super::super::bspec::add_room_element(
        s.doc_mut().unwrap(),
        &sp,
        "Level 1",
        &rect(360.0, 0.0, 480.0, 120.0),
        "WORK ROOM",
        v(0.0, 0.0),
        &["number:204".to_string()],
    );
    assert!(room.is_some());
    // The patio, 120" wide, wraps the building's south and east sides: its box 240..600 x
    // -120..240 has its middle (420, 60) in the work room; its tag south of the building.
    let patio = vec![v(240.0, -120.0), v(600.0, -120.0), v(600.0, 240.0), v(480.0, 240.0), v(480.0, 0.0), v(240.0, 0.0)];
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": [
            {"name": "PATIO", "number": "201", "level": "1", "sheet": "A-1", "at": [300.0, -60.0], "outline": pts(&patio)},
            {"name": "WORK ROOM", "number": "204", "level": "1", "sheet": "A-1", "at": [420.0, 60.0], "outline": pts(&rect(400.0, 40.0, 440.0, 80.0))},
        ] }));
    }
    let shells = vec![("Level 1".to_string(), vec![[v(-10.0, -10.0), v(1000.0, 1000.0)]])];
    let (n, not_built) = build_kept_rooms(&mut s, &job, Some(&shells)).unwrap();
    assert_eq!((n, not_built.len()), (1, 0), "the patio built: {not_built:?}");
    let mut got: Vec<(String, f64)> = super::super::bspec::room_elements(s.doc().unwrap())
        .into_iter()
        .map(|r| (r.name.clone(), cadaddy_geom::shoelace(&r.outline).abs()))
        .collect();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        got,
        vec![("PATIO".to_string(), cadaddy_geom::shoelace(&patio).abs()), ("WORK ROOM".to_string(), 120.0 * 120.0)],
        "the work room keeps its own floor"
    );
}

#[test]
fn a_roof_plan_reads_no_rooms_but_a_one_level_set_named_roof_does() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions.push(region("A-101", "1", "A", "plan", 0.0));
    job.sheet_regions.push(region("A-102", "2", "A", "plan", 200.0));
    job.sheet_regions.push(region("A-103", "R", "A", "plan", 400.0));
    job.sheet_regions.push(region("A-104", "LOW ROOF", "A", "plan", 600.0));
    let roof = roof_plan_test(&job);
    let roofs: Vec<&str> = job.sheet_regions.iter().filter(|r| roof(r)).map(|r| r.number.as_str()).collect();
    assert_eq!(roofs, ["A-103", "A-104"]);
    // One level, named so: still the building's storey.
    let mut one = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    one.sheet_regions.push(region("A-1", "ROOF", "A", "plan", 0.0));
    let roof = roof_plan_test(&one);
    assert!(one.sheet_regions.iter().all(|r| !roof(r)));
}

#[test]
fn a_tiny_room_with_a_bigger_rooms_number_is_a_scrap() {
    let room = |h: u64, level: &str, number: Option<&str>, area_sf: f64| super::super::bspec::RoomElement {
        handle: cadaddy_doc::Handle(h),
        level: level.into(),
        name: "Room".into(),
        number: number.map(String::from),
        area_sf,
        printed_sf: None,
        ceiling_ft: 9.0,
        finish: None,
        finish_source: String::new(),
        source: cadaddy_doc::Handle(0),
        outline: Vec::new(),
        z: 0.0,
    };
    let rooms = [
        room(1, "Level 1", Some("119"), 206.0),
        room(2, "Level 1", Some("119"), 9.0),
        // A closet of its own number, and another floor's 119-sized sliver: rooms.
        room(3, "Level 1", Some("120A"), 6.0),
        room(4, "Level 2", Some("119"), 4.0),
        room(5, "Level 1", None, 3.0),
        // A 13 sf sliver of 119; an unnumbered sliver named as a bigger room of its level.
        room(6, "Level 1", Some("119"), 13.0),
    ];
    assert_eq!(numbered_scraps(&rooms), vec![cadaddy_doc::Handle(2), cadaddy_doc::Handle(6)]);
    let mut named = rooms.to_vec();
    named[4].name = "SINGLE Q ADA".into();
    named[0].name = "SINGLE Q ADA".into();
    assert!(numbered_scraps(&named).contains(&cadaddy_doc::Handle(5)), "an unnumbered sliver named as room 119");
}

#[test]
fn a_tag_by_a_rooms_door_is_near_that_room() {
    let v = cadaddy_geom::Vec2::new;
    let room = [v(0.0, 0.0), v(120.0, 0.0), v(120.0, 120.0), v(0.0, 120.0)];
    // Two feet outside its door wall, and inside (the nearest wall a foot away).
    assert!((edge_distance(&room, v(60.0, -24.0)) - 24.0).abs() < 1e-9);
    assert!((edge_distance(&room, v(60.0, 12.0)) - 12.0).abs() < 1e-9);
    assert!(edge_distance(&[], v(0.0, 0.0)).is_infinite());
}

#[test]
fn a_views_title_names_its_one_room() {
    use cadaddy_geom::Vec2;
    let sq = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)];
    let rooms = vec![
        ("MECH".to_string(), "1".to_string(), sq.clone(), "130".to_string()),
        ("BOH".to_string(), "2".to_string(), sq.clone(), "237".to_string()),
        ("STORAGE".to_string(), "1".to_string(), sq.clone(), "131".to_string()),
        ("STORAGE".to_string(), "2".to_string(), sq.clone(), "231".to_string()),
    ];
    assert_eq!(room_of_view("ENLARGED BOH ROOM #237", &rooms), Some(1), "by its number");
    assert_eq!(room_of_view("ELECTRICAL - 1ST FLOOR - MEP ROOM", &rooms), Some(0), "by its name");
    assert_eq!(room_of_view("ELECTRICAL - 2ND FLOOR - STORAGE ROOM", &rooms), Some(3), "two of the name: the floor says which");
    assert_eq!(room_of_view("ELECTRICAL - 1ST FLOOR - CORE AREA", &rooms), None, "no room named");
    assert_eq!(room_of_view("ENLARGED QUEEN", &rooms), None);
}

#[test]
fn a_typical_queen_or_suite_is_a_room_to_sleep_in() {
    for (title, sleeping) in [("ENLARGED QUEEN", true), ("ENLARGED ACC. DOUBLE QUEEN", true), ("TYPICAL SUITE", true), ("TYPICAL RESTROOM", false)] {
        assert_eq!(sleeping_room(&type_words(title, None)), sleeping, "{title}");
    }
}

#[test]
fn a_typical_rooms_interior_elevation_reads_its_faceplates_and_luminaires_over_the_floor() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let boxed = |s: &mut crate::Session, c: [f64; 2], w: f64, h: f64| {
        let (x0, y0, x1, y1) = (c[0] - w / 2.0, c[1] - h / 2.0, c[0] + w / 2.0, c[1] + h / 2.0);
        s.execute("pline", &json!({"vertices": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], "closed": true})).unwrap();
    };
    // The architecture's sheet: one wall's interior elevation (12' long, 8' high, at the plans'
    // scale), its F.F. level marker at the floor line's left end, two faceplates, a wall
    // luminaire's bar its tag's leader points at, and a shelf (a bar no tag points at).
    let x0 = 7000.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let e = [x0 + 300.0, 200.0];
    for (a, b) in [
        ((0.0, 0.0), (144.0, 0.0)),
        ((144.0, 0.0), (144.0, 96.0)),
        ((144.0, 96.0), (0.0, 96.0)),
        ((0.0, 96.0), (0.0, 0.0)),
        ((20.0, 30.0), (60.0, 30.0)),
    ] {
        line(&mut s, [e[0] + a.0, e[1] + a.1], [e[0] + b.0, e[1] + b.1]);
    }
    s.execute("circle", &json!({"center": [e[0] - 12.0, e[1]], "radius": 3.0})).unwrap();
    s.execute("text", &json!({"at": [e[0] - 20.0, e[1] + 4.0], "text": "F.F.", "height": 2.5})).unwrap();
    boxed(&mut s, [e[0] + 30.0, e[1] + 18.0], 2.75, 4.5);
    boxed(&mut s, [e[0] + 100.0, e[1] + 44.0], 2.75, 4.5);
    boxed(&mut s, [e[0] + 72.0, e[1] + 60.0], 30.0, 2.0);
    boxed(&mut s, [e[0] + 120.0, e[1] + 70.0], 30.0, 2.0);
    s.execute("text", &json!({"at": [e[0] + 100.0, e[1] + 80.0], "text": "X-1", "height": 2.5})).unwrap();
    line(&mut s, [e[0] + 99.0, e[1] + 80.5], [e[0] + 87.5, e[1] + 60.5]);
    s.execute("text", &json!({"at": [e[0], e[1] - 19.0], "text": "TWIN SUITE - BED WALL", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [e[0], e[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "A-77".into(),
        level: "T".into(),
        discipline: "A".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "A-77".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_400.0)]}));
    }
    let rooms = job_rooms(&job);
    let (types, vocabulary) = room_types(&rooms);
    let elevations = typical_elevations(s.doc().unwrap(), &job, &types, &vocabulary);
    assert_eq!(elevations.len(), 1, "{:?}", elevations.iter().map(|e| (&e.title, &e.items)).collect::<Vec<_>>());
    let e = &elevations[0];
    assert_eq!((e.sheet.as_str(), e.title.as_str()), ("A-77", "TWIN SUITE - BED WALL"));
    // Its wall end to end on the floor line; the two faceplates and the tagged bar (not the
    // shelf), each along from the wall's left end and its middle over the floor.
    assert!((e.width - 144.0).abs() < 1.0, "{}", e.width);
    let got: Vec<(i64, i64, bool)> = e.items.iter().map(|i| (i.along.round() as i64, i.aff.round() as i64, i.luminaire)).collect();
    assert_eq!(got, [(30, 18, false), (100, 44, false), (72, 60, true)], "{:?}", e.items);
}

/// Q6317: a one-room plan (a mechanical room's, its trace leaked and its area laid round its
/// tag) whose area reaches over the bath of the guest unit beside it is the authority for its
/// own room only: the unit's fixtures, booked to the unit by its footprint, stay; the overall
/// plan's devices in the area that no other room holds still go to the room plan.
#[test]
fn a_one_room_plan_is_the_authority_for_its_room_only() {
    let area = |x0: f64, y0: f64, x1: f64, y1: f64| {
        vec![cadaddy_geom::Vec2::new(x0, y0), cadaddy_geom::Vec2::new(x1, y0), cadaddy_geom::Vec2::new(x1, y1), cadaddy_geom::Vec2::new(x0, y1)]
    };
    let authority = vec![("Level 5".to_string(), area(4_000.0, 600.0, 4_360.0, 770.0), "590".to_string())];
    let dv = |tag: &str, room: &str, level: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        room: room.into(),
        level: level.into(),
        at,
        kind: "plumbing fixture".into(),
        ..Default::default()
    };
    let over = |d: &super::super::readers::ReadDevice| room_plan_over(&authority, d).map(|a| a.2.clone());
    // The unit's water closet and lavatory, booked to unit 517, under the leaked area: the unit's.
    assert_eq!(over(&dv("WC-1", "517", "Level 5", [4_030.0, 650.0])), None);
    assert_eq!(over(&dv("LAV-1", "517", "Level 5", [4_080.0, 700.0])), None);
    // A device of the overall plan in no room there, and one booked to the room itself: the room plan's.
    assert_eq!(over(&dv("FD-1", "", "Level 5", [4_200.0, 700.0])).as_deref(), Some("590"));
    assert_eq!(over(&dv("FD-2", "590", "Level 5", [4_250.0, 700.0])).as_deref(), Some("590"));
    // Another floor, or outside the area: none.
    assert_eq!(over(&dv("FD-1", "", "Level 6", [4_200.0, 700.0])), None);
    assert_eq!(over(&dv("FD-1", "", "Level 5", [4_500.0, 700.0])), None);
}

#[test]
fn a_branchs_part_in_a_room_is_cut_where_it_leaves() {
    let inside = |p: &[f64; 2]| p[0] >= 0.0 && p[0] <= 100.0 && p[1] >= 0.0 && p[1] <= 100.0;
    // Whole: one piece, as it is.
    let all = [[10.0, 10.0], [90.0, 10.0], [90.0, 90.0]];
    assert_eq!(end_pieces(&all, &inside), vec![(0, all.to_vec())]);
    // Out at its far end: up to the edge.
    let out = end_pieces(&[[10.0, 10.0], [50.0, 10.0], [150.0, 10.0]], &inside);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, 0);
    assert_eq!(out[0].1.len(), 3);
    assert!((out[0].1[2][0] - 100.0).abs() < 0.1, "{out:?}");
    // In from outside at its start: the piece from the edge, its first segment the second.
    let back = end_pieces(&[[-50.0, 50.0], [-10.0, 50.0], [60.0, 50.0], [60.0, 80.0]], &inside);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].0, 1);
    assert!(back[0].1[0][0].abs() < 0.1 && back[0].1.len() == 3, "{back:?}");
    // Passing by (both ends outside), a point, nothing at all, NaN: nothing.
    assert!(end_pieces(&[[-50.0, 50.0], [150.0, 50.0]], &inside).is_empty());
    assert!(end_pieces(&[[50.0, 50.0]], &inside).is_empty());
    assert!(end_pieces(&[], &inside).is_empty());
    assert!(end_pieces(&[[f64::NAN, 50.0], [150.0, 50.0]], &inside).is_empty());
}

#[test]
fn stray_wall_pieces_outside_the_face_dont_shift_a_storey_off_the_stack() {
    let mut s = stray_piece_storeys();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let (shells, _, corners) = building_shells(&s, &sp, &job);
    assert_eq!(shells.len(), 3, "{shells:?}");
    // The strays are read as walls and pull the whole plate's corner out (what the storeys
    // were stacked by before Q6735): Level 1's 6' south, Level 3's 3' west.
    let rect_corner = |l: &str| {
        let (_, r) = shells.iter().find(|(n, _)| n == l).unwrap();
        r.iter().fold([f64::INFINITY; 2], |c, [a, b]| [c[0].min(a.x).min(b.x), c[1].min(a.y).min(b.y)])
    };
    let read = |l: &str| super::super::wallgen::planned_walls(s.doc().unwrap(), &sp, l);
    let outside =
        |l: &str| read(l).into_iter().filter(|(a, b, _)| a.y.min(b.y) < 0.0 || a.x.min(b.x) < 4000.0 * 2.0 - 8.0 && a.x > 7000.0).collect::<Vec<_>>();
    assert!(rect_corner("Level 1")[1] < -60.0, "{:?}: read outside {:?}", rect_corner("Level 1"), outside("Level 1"));
    assert!(rect_corner("Level 3")[0] < 8000.0 - 30.0, "{:?}: read outside {:?}", rect_corner("Level 3"), outside("Level 3"));
    let report = stack_storeys(&mut s, &mut job, &shells, &corners).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let base = |l: &str| sp.level(l).and_then(|x| x.base).unwrap();
    // Every storey's rooms overlay the storey under it within 3": the same room number is at
    // the same place in the building.
    for i in 1..3 {
        let (lo, hi) = (base(&format!("Level {i}")), base(&format!("Level {}", i + 1)));
        let off = [(hi[0] - lo[0]) - 4000.0, hi[1] - lo[1]];
        assert!(off[0].hypot(off[1]) <= 3.0, "Level {} lies {off:?} off Level {i}; {report:?}", i + 1);
    }
    assert_eq!(report.len(), 3, "each storey's place reported: {report:?}");
    assert!(report.iter().all(|r| r.contains(" by ") && r.contains("off that corner")), "{report:?}");
    // Nothing left to ask: every stack is confirmed.
    let asked = job.stage(StageName::BimBuild).map_or(0, |st| st.questions.len());
    assert_eq!(asked, 0, "{report:?}");
}

#[test]
fn a_stack_whose_rooms_lie_feet_off_is_restacked_by_them() {
    // The same storeys, Level 2's corner given 6' south of its own (as a stray piece outside
    // its face would): its rooms put it back, and Level 3 stays on it.
    let mut s = stray_piece_storeys();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let (shells, _, mut corners) = building_shells(&s, &sp, &job);
    for (l, c) in corners.iter_mut() {
        if l == "Level 2" {
            c.y -= 72.0;
        }
    }
    let report = stack_storeys(&mut s, &mut job, &shells, &corners).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let base = |l: &str| sp.level(l).and_then(|x| x.base).unwrap();
    for i in 1..3 {
        let (lo, hi) = (base(&format!("Level {i}")), base(&format!("Level {}", i + 1)));
        let off = [(hi[0] - lo[0]) - 4000.0, hi[1] - lo[1]];
        assert!(off[0].hypot(off[1]) <= 3.0, "Level {} lies {off:?} off Level {i}; {report:?}", i + 1);
    }
    // Placed by the rooms about 6' north of the corner it was given (within the 3" a cell of
    // the walls' raster leaves between the storeys' corners).
    let level2 = report.iter().find(|r| r.starts_with("Level 2 by the rooms under it, (")).unwrap_or_else(|| panic!("{report:?}"));
    let dy: f64 = level2.split(", ").nth(2).and_then(|v| v.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()).unwrap_or(0.0);
    assert!((dy - 6.0).abs() <= 0.25, "{report:?}");
}

#[test]
fn a_storey_drawn_a_foot_off_lines_up_on_the_rooms_of_the_one_under_it() {
    // Level 2's twelve rooms at their places; Level 3's sheet the same rooms 12 units (1')
    // right and 6 up of where its shell corner (its base) puts them.
    let mut s = crate::Session::new();
    for k in 0..12 {
        let (x, y) = (100.0 + 150.0 * f64::from(k % 6), 100.0 + 300.0 * f64::from(k / 6));
        s.execute("text", &json!({"at": [x, y], "text": format!("2{:02}", k + 1), "height": 8})).unwrap();
        s.execute("text", &json!({"at": [x + 5000.0 + 12.0, y + 6.0], "text": format!("3{:02}", k + 1), "height": 8})).unwrap();
    }
    // A stray number on Level 3 (a key note) doesn't move it.
    s.execute("text", &json!({"at": [5400.0, 900.0], "text": "399", "height": 8})).unwrap();
    let mut sp = cadaddy_walk3d::BuildingSpec::from_json(
        r#"{"version": 1, "units_per_foot": 12, "levels": [
                {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "region": [0, 0, 1200, 1000], "base": [0, 0]},
                {"name": "Level 3", "elevation_ft": 20, "height_ft": 10, "region": [5000, 0, 6200, 1000], "base": [5000, 0]}
            ]}"#,
    )
    .expect("spec");
    let got = register_storeys_by_rooms(s.doc().unwrap(), &mut sp, true);
    assert_eq!(got.moved.len(), 1, "{:?}", got.moved);
    assert_eq!(got.placed, vec!["Level 3".to_string()]);
    let b = sp.level("Level 3").and_then(|l| l.base).expect("base");
    assert!((b[0] - 5012.0).abs() < 1e-6 && (b[1] - 6.0).abs() < 1e-6, "{b:?}");
    assert_eq!(sp.level("Level 2").and_then(|l| l.base), Some([0.0, 0.0]), "the one under it stays");
    // Lined up already: nothing moves, and the check measures it on.
    assert!(register_storeys_by_rooms(s.doc().unwrap(), &mut sp, true).moved.is_empty());
    let check = register_storeys_by_rooms(s.doc().unwrap(), &mut sp.clone(), false);
    assert!(check.off.len() == 1 && check.off[0].2 < 0.01, "{:?}", check.off);
    // Q6735: a stack 5' off (a stray piece pulled its corner) is restacked by its rooms, not
    // left off as another floor; measuring alone moves nothing.
    if let Some(l) = sp.levels.iter_mut().find(|l| l.name == "Level 3") {
        l.base = Some([5000.0 - 60.0, 0.0]);
    }
    let check = register_storeys_by_rooms(s.doc().unwrap(), &mut sp, false);
    assert!(check.off.len() == 1 && (check.off[0].2 - (72.0f64.hypot(6.0) / 12.0)).abs() < 0.01, "{:?}", check.off);
    assert_eq!(sp.level("Level 3").and_then(|l| l.base), Some([4940.0, 0.0]));
    let got = register_storeys_by_rooms(s.doc().unwrap(), &mut sp, true);
    assert!(got.moved.len() == 1 && got.moved[0].contains("restacked"), "{:?} {:?}", got.moved, got.not);
    let b = sp.level("Level 3").and_then(|l| l.base).expect("base");
    assert!((b[0] - 5012.0).abs() < 1e-6 && (b[1] - 6.0).abs() < 1e-6, "{b:?}");
    // Too few rooms agreeing (two): left where it is.
    let mut few = crate::Session::new();
    for k in 0..2 {
        let x = 100.0 + 150.0 * f64::from(k);
        few.execute("text", &json!({"at": [x, 100.0], "text": format!("2{:02}", k + 1), "height": 8})).unwrap();
        few.execute("text", &json!({"at": [x + 5000.0 + 60.0, 100.0], "text": format!("3{:02}", k + 1), "height": 8})).unwrap();
    }
    let mut sp2 = sp.clone();
    if let Some(l) = sp2.levels.iter_mut().find(|l| l.name == "Level 3") {
        l.base = Some([5000.0, 0.0]);
    }
    let got = register_storeys_by_rooms(few.doc().unwrap(), &mut sp2, true);
    assert!(got.moved.is_empty() && got.placed.is_empty(), "{:?}", got.moved);
}

#[test]
fn a_circuits_route_in_a_typical_rooms_view_is_left_to_the_rooms_own_circuits() {
    use cadaddy_doc::{Drawing, Line};
    use cadaddy_geom::Vec2;
    let mut d = Drawing::default();
    let line = |d: &mut Drawing, a: (f64, f64), b: (f64, f64)| {
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })).ok();
    };
    // A sheet's border, and two views side by side on it: a room's walls with a title and a
    // scale under it.
    line(&mut d, (0.0, 0.0), (2400.0, 0.0));
    line(&mut d, (2400.0, 0.0), (2400.0, 1600.0));
    line(&mut d, (2400.0, 1600.0), (0.0, 1600.0));
    line(&mut d, (0.0, 1600.0), (0.0, 0.0));
    for (x0, title) in [(100.0, "ENLARGED QUEEN"), (900.0, "ENLARGED BOH ROOM #237")] {
        line(&mut d, (x0, 90.0), (x0 + 600.0, 90.0));
        line(&mut d, (x0 + 600.0, 90.0), (x0 + 600.0, 510.0));
        line(&mut d, (x0 + 600.0, 510.0), (x0, 510.0));
        line(&mut d, (x0, 510.0), (x0, 90.0));
        line(&mut d, (x0 + 300.0, 90.0), (x0 + 300.0, 510.0));
        d.add(&Space::Model, Common::default(), EntityKind::Text(text(title, x0 + 13.0, 71.0, 7.4))).ok();
        d.add(&Space::Model, Common::default(), EntityKind::Text(text("SCALE:  1/4\" = 1'-0\"", x0 + 13.0, 62.0, 4.6))).ok();
    }
    let sq = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)];
    let rooms: Vec<JobRoom> = vec![
        ("QUEEN".to_string(), "2".to_string(), sq.clone(), "201".to_string()),
        ("QUEEN".to_string(), "3".to_string(), sq.clone(), "301".to_string()),
        ("BOH".to_string(), "2".to_string(), sq.clone(), "237".to_string()),
    ];
    let (types, vocabulary) = room_types(&rooms);
    let texts = cadaddy_mepfix::sheet_facts::texts(&d);
    let (views, one_room) = room_views(&d, &texts, &types, &vocabulary, &rooms);
    assert_eq!(views.iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), ["ENLARGED QUEEN"], "{views:?}");
    assert_eq!(one_room.iter().map(|v| (v.0.as_str(), v.2)).collect::<Vec<_>>(), [("ENLARGED BOH ROOM #237", 2)]);
    // An estimated route starting in either view is the rooms'; one elsewhere on the sheet, or
    // drawn conduit, is the floor's.
    let regions: BTreeMap<String, Vec<[f64; 4]>> =
        [("E-6".to_string(), views.iter().map(|v| v.1).chain(one_room.iter().map(|v| v.1)).collect())].into_iter().collect();
    let run = |system: &str, sheet: &str, at: [f64; 2]| super::super::printcond::run(system, "2", sheet, vec![at, [at[0] + 10.0, at[1]]], 0.75, 9.0);
    let est = super::super::printcond::CIRCUIT_SYSTEM;
    assert!(in_room_view(&run(est, "E-6", [300.0, 300.0]), &regions));
    assert!(in_room_view(&run(est, "E-6/1", [1000.0, 300.0]), &regions), "the sheet's view number aside");
    assert!(!in_room_view(&run(est, "E-6", [800.0, 300.0]), &regions), "between the views");
    assert!(!in_room_view(&run(est, "E-3", [300.0, 300.0]), &regions), "another sheet");
    assert!(!in_room_view(&run(super::super::printcond::DRAWN_SYSTEM, "E-6", [300.0, 300.0]), &regions), "drawn conduit");
}

/// Q6037: building_levels excludes non-building disciplines in the fallback.
#[test]
fn building_levels_exclude_life_safety_and_general() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    // No A plans — fallback should NOT pick Life Safety (SL) or General (G) plans.
    job.sheet_regions = vec![
        region("SL-111", "1", "SL", "plan", 0.0),
        region("SL-112", "2", "SL", "plan", 200.0),
        region("E-101", "1", "E", "plan", 400.0),
        region("E-102", "2", "E", "plan", 600.0),
    ];
    let levels = building_levels(&job);
    // Should pick E (Electrical), not SL (Life Safety).
    for lv in &levels {
        let name = lv.get("name").and_then(Value::as_str).unwrap_or("");
        assert!(!name.is_empty(), "level has a name");
    }
    // Verify SL sheets are not used as building level sources.
    let sheets: Vec<_> = levels.iter().filter_map(|l| l.get("sheet").and_then(Value::as_str)).collect();
    assert!(sheets.iter().all(|s| !s.starts_with("SL-")), "no SL sheets in building levels: {sheets:?}");
}

#[test]
fn the_building_levels_are_the_architectural_floor_plans() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![
        region("E-102", "2", "E", "plan", 0.0),
        region("A112", "2", "A", "plan", 200.0),
        region("A111", "1", "A", "plan", 400.0),
        region("A121", "1", "A", "enlarged_plan", 600.0),
        region("A111B", "1", "A", "plan", 800.0),
        region("A113", "3", "A", "plan", 1000.0),
        region("M-101", "1", "M", "plan", 1200.0),
    ];
    job.index = Some(json!({"levels": [
        {"name": "1", "elevation_ft": 0.0, "height_ft": 12.0},
        {"name": "2", "elevation_ft": 12.0, "height_ft": 10.5},
        {"name": "3", "elevation_ft": 22.5}
    ]}));
    let levels = building_levels(&job);
    let names: Vec<&str> = levels.iter().filter_map(|l| l["name"].as_str()).collect();
    assert_eq!(names, ["Level 1", "Level 2", "Level 3"], "{levels:?}");
    // Each level's region is its A plan's rectangle (the first of the level), never E/M.
    let x0: Vec<f64> = levels.iter().filter_map(|l| l["region"][0].as_f64()).collect();
    assert_eq!(x0, [400.0, 200.0, 1000.0]);
    // Heights from the index; the top level's floor to floor is not read, so it is a guess.
    assert_eq!((levels[0]["elevation_ft"].as_f64(), levels[0]["height_ft"].as_f64()), (Some(0.0), Some(12.0)));
    assert_eq!((levels[1]["elevation_ft"].as_f64(), levels[1]["height_ft"].as_f64()), (Some(12.0), Some(10.5)));
    assert!(levels[0].get("guess").is_none() && levels[1].get("guess").is_none(), "{levels:?}");
    assert_eq!(levels[2]["elevation_ft"].as_f64(), Some(22.5));
    assert!(levels[2]["guess"].as_str().is_some_and(|g| g.contains("A113")), "{levels:?}");

    // No index heights: stacked at the default storey, every one a guess.
    job.index = None;
    let levels = building_levels(&job);
    let el: Vec<f64> = levels.iter().filter_map(|l| l["elevation_ft"].as_f64()).collect();
    assert_eq!(el, [0.0, DEFAULT_STOREY_FT, 2.0 * DEFAULT_STOREY_FT]);
    assert!(levels.iter().all(|l| l["guess"].is_string()));

    // Only E/M plans: no building levels (the build reads what was imported, as before).
    job.sheet_regions = vec![region("E-104", "4", "E", "plan", 0.0)];
    assert!(building_levels(&job).is_empty());
}

/// A mezzanine is a level inside the storey under it (Q6322): ranked over its floor, at its
/// own mark, else halfway up the storey keeping the code's clear height under it; the floor's
/// storey runs past it to the next storey.
#[test]
fn a_mezzanine_is_a_level_inside_the_storey_under_it() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![
        region("A103", "R", "A", "plan", 0.0),
        region("A102", "M", "A", "plan", 200.0),
        region("A101", "1", "A", "plan", 400.0),
        region("E102", "M", "E", "plan", 600.0),
    ];
    job.index = Some(json!({"levels": [
        {"name": "1", "elevation_ft": 0.0, "height_ft": 22.0},
        {"name": "M", "elevation_ft": 10.5, "height_ft": 11.5},
        {"name": "R", "elevation_ft": 22.0}
    ]}));
    let levels = building_levels(&job);
    let row = |l: &Value| (l["name"].as_str().unwrap_or("").to_string(), l["elevation_ft"].as_f64(), l["height_ft"].as_f64());
    let rows: Vec<_> = levels.iter().map(row).collect();
    assert_eq!(
        rows.get(..2),
        Some(&[("Level 1".to_string(), Some(0.0), Some(22.0)), ("Mezzanine".to_string(), Some(10.5), Some(11.5))][..]),
        "{levels:?}"
    );
    assert_eq!(rows.get(2).map(|r| (r.0.as_str(), r.1)), Some(("Roof", Some(22.0))), "{levels:?}");
    assert!(levels[0].get("guess").is_none() && levels[1].get("guess").is_none(), "{levels:?}");
    // The mezzanine's region is its own plan's (a partial floor), not the floor's.
    assert_eq!(levels[1]["region"][0].as_f64(), Some(200.0));

    // Nothing read: the storey holds the clear height under and over the mezzanine, which is
    // set over its floor's clear height and marked a guess with its rule.
    job.index = None;
    let levels = building_levels(&job);
    let rule = super::super::provenance::rule("A-MEZZANINE");
    let storey = 2.0 * rule.clear_ft + rule.default_size_in / 12.0;
    assert!(storey > DEFAULT_STOREY_FT, "{storey}");
    let el: Vec<f64> = levels.iter().filter_map(|l| l["elevation_ft"].as_f64()).collect();
    assert_eq!(el, [0.0, rule.clear_ft + rule.default_size_in / 12.0, storey], "{levels:?}");
    assert_eq!(levels[1]["height_ft"].as_f64(), Some(rule.clear_ft));
    assert!(levels[1]["guess"].as_str().is_some_and(|g| g.contains("mezzanine") && g.contains("A-MEZZANINE")), "{levels:?}");
    // A mark over the storey's top is no mezzanine's: halfway all the same.
    job.index = Some(json!({"levels": [
        {"name": "1", "elevation_ft": 0.0, "height_ft": 20.0},
        {"name": "M", "elevation_ft": 31.0},
        {"name": "R", "elevation_ft": 20.0}
    ]}));
    let levels = building_levels(&job);
    assert_eq!(levels[1]["elevation_ft"].as_f64(), Some(10.0), "{levels:?}");
    assert!(levels[1]["guess"].is_string(), "{levels:?}");
}

#[test]
fn building_levels_keep_their_order_and_come_from_any_floor_plans() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![
        region("A111", "1", "A", "plan", 0.0),
        region("A112", "2", "A", "plan", 200.0),
        region("A113", "3", "A", "plan", 400.0),
        region("A114", "4", "A", "plan", 600.0),
        region("C-101", "SITE", "C", "plan", 800.0),
    ];
    // A site spot elevation read as the first floor (147'-0") is over Levels 2-4.
    job.index = Some(json!({"levels": [
        {"name": "1", "elevation_ft": 147.0},
        {"name": "2", "elevation_ft": 12.0, "height_ft": 11.0},
        {"name": "3", "elevation_ft": 23.0, "height_ft": 11.0},
        {"name": "4", "elevation_ft": 34.0}
    ]}));
    let levels = building_levels(&job);
    let names: Vec<&str> = levels.iter().filter_map(|l| l["name"].as_str()).collect();
    assert_eq!(names, ["Level 1", "Level 2", "Level 3", "Level 4"], "{levels:?}");
    let el: Vec<f64> = levels.iter().filter_map(|l| l["elevation_ft"].as_f64()).collect();
    // The one reading out of order goes; Level 1 sits a storey under Level 2.
    assert_eq!(el, [12.0 - DEFAULT_STOREY_FT, 12.0, 23.0, 34.0], "{levels:?}");
    assert!(levels[0]["guess"].as_str().is_some_and(|g| g.contains("147'-0\", breaks the levels' order")), "{levels:?}");
    assert!(levels[1].get("guess").is_none() && levels[2].get("guess").is_none(), "{levels:?}");

    // Electrical and mechanical plans only: the discipline with the most floors gives the
    // levels, each on its own plan's region (never one level for the whole drawing).
    job.index = None;
    job.sheet_regions = vec![
        region("E-101", "1", "E", "plan", 0.0),
        region("E-102", "2", "E", "plan", 200.0),
        region("E-103", "3", "E", "plan", 400.0),
        region("E-104", "4", "E", "plan", 600.0),
        region("M-101", "1", "M", "plan", 800.0),
        region("M-102", "2", "M", "plan", 1000.0),
        region("E-001", "SITE", "E", "plan", 1200.0),
    ];
    let levels = building_levels(&job);
    let names: Vec<&str> = levels.iter().filter_map(|l| l["name"].as_str()).collect();
    assert_eq!(names, ["Level 1", "Level 2", "Level 3", "Level 4"], "{levels:?}");
    let x0: Vec<f64> = levels.iter().filter_map(|l| l["region"][0].as_f64()).collect();
    assert_eq!(x0, [0.0, 200.0, 400.0, 600.0]);
}

#[test]
fn a_room_read_on_several_sheets_of_a_level_is_one_room() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![region("E-103", "3", "E", "plan", 0.0), region("A113", "3", "A", "plan", 200.0)];
    let mut rooms = json!({"rooms": [
        {"name": "KING", "number": "301", "level": "3", "sheet": "E-103", "area": 1.0},
        {"name": "KING", "number": "301", "level": "3", "sheet": "A113", "area": 2.0},
        {"name": "KING", "number": "302", "level": "3", "sheet": "A113"},
        {"name": "KING", "number": "301", "level": "4", "sheet": "A114"},
        {"name": "CORRIDOR", "level": "3", "sheet": "E-103"},
        {"name": "CORRIDOR", "level": "3", "sheet": "A113"}
    ]});
    assert_eq!(one_room_per_number(&job, &mut rooms), 1);
    let list = rooms["rooms"].as_array().cloned().unwrap_or_default();
    assert_eq!(list.len(), 5, "{list:?}");
    // The architectural sheet's reading is the one kept.
    let r301: Vec<&Value> = list.iter().filter(|r| r["number"] == "301" && r["level"] == "3").collect();
    assert_eq!(r301.len(), 1);
    assert_eq!(r301[0]["sheet"], "A113");
}

#[test]
fn rooms_in_title_blocks_on_site_sheets_and_other_disciplines_go() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let mut a = region("A111", "1", "A", "plan", 0.0);
    a.area = Some([2.0, 2.0, 80.0, 78.0]);
    a.title_block = Some([82.0, 2.0, 98.0, 78.0]);
    let mut site = region("C101", "", "C", "plan", 200.0);
    site.not_built = "site/civil".into();
    job.sheet_regions = vec![a, region("E101", "1", "E", "plan", 400.0), region("E102", "2", "E", "plan", 600.0), site];
    let mut rooms = json!({"rooms": [
        {"name": "OFFICE", "number": "101", "at": [20.0, 20.0]},
        {"name": "ACME DESIGN GROUP", "at": [90.0, 40.0]},
        {"name": "LOBBY", "at": [99.5, 79.5]},
        {"name": "PLAZA", "at": [250.0, 40.0]},
        {"name": "OFFICE", "at": [420.0, 40.0]},
        {"name": "STORAGE", "at": [620.0, 40.0]},
        {"name": "FIRST FLOOR PLAN", "at": [30.0, 10.0]},
        {"name": "DRAWN BY: JD", "at": [30.0, 30.0]},
        {"name": "KING SUITE", "number": "102", "at": [40.0, 40.0]},
        {"name": "KING SUITE", "number": "104", "at": [430.0, 40.0]},
        {"name": "-4--P- -I--Y-", "number": "135", "at": [440.0, 40.0]},
        {"name": "22 40 OO", "at": [50.0, 50.0]}
    ]});
    let dropped = rooms_off_the_building(&job, &mut rooms);
    let names: Vec<&str> = rooms["rooms"].as_array().unwrap().iter().filter_map(|r| r["name"].as_str()).collect();
    // Level 2 has no A plan here: its electrical plan's rooms stay. On level 1 the
    // electrical plan's numbered room the A plan's reading missed stays (one per number is
    // kept later); its unnumbered OFFICE (a legend's, a note's) goes.
    assert_eq!(names, ["OFFICE", "STORAGE", "KING SUITE", "KING SUITE"], "{dropped}");
    assert_eq!(dropped, json!({"title_block_or_border": 2, "site_or_no_level": 1, "other_discipline": 1, "not_a_room_name": 4}));
}

#[test]
fn a_room_name_reads_as_words() {
    for good in ["LOBBY", "IDF", "WC", "CORR", "KING ROOM", "Office", "STAIR 2"] {
        assert!(legible_room_name(good), "{good}");
    }
    for bad in ["-4-----P- -I-----Y-", "Xb", "D D", "22 40 OO", "-J--L---", "G L", "", "12"] {
        assert!(!legible_room_name(bad), "{bad}");
    }
}

/// Q6324: room names come only from inside the architectural floor plans' views. A print set
/// with no floor plan view to read names no room (its notes, schedules and title blocks were
/// traced as one storey's names), and the stage reports the texts kept and dropped by reason.
#[test]
fn room_names_come_only_from_the_floor_plans_views() {
    let room = |s: &mut crate::Session, x: f64, name: &str| {
        s.execute("pline", &json!({"vertices": [[x + 10.0, 10.0], [x + 90.0, 10.0], [x + 90.0, 70.0], [x + 10.0, 70.0]], "closed": true})).unwrap();
        s.execute("text", &json!({"at": [x + 30.0, 40.0], "text": name, "height": 3})).unwrap();
    };
    let names =
        |r: &Value| -> Vec<String> { r["rooms"].as_array().into_iter().flatten().filter_map(|x| x["name"].as_str().map(str::to_string)).collect() };
    for with_plan in [true, false] {
        let mut s = crate::Session::new();
        room(&mut s, 0.0, "OFFICE");
        // A notes sheet's and a details sheet's texts, each in a closed box.
        room(&mut s, 200.0, "STORAGE");
        room(&mut s, 400.0, "LOBBY");
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
        job.auto = true;
        job.sheets = Some(json!({"sheets": []}));
        job.sheets_loaded = true;
        job.sheet_regions = vec![
            region("A-101", "1", "A", if with_plan { "plan" } else { "details" }, 0.0),
            region("G-001", "", "G", "general", 200.0),
            region("A-501", "", "A", "details", 400.0),
        ];
        let r = run_rooms(&mut s, &mut job).expect("rooms");
        if let Some(st) = job.stage_mut(StageName::Rooms) {
            st.result = Some(r.clone());
        }
        let c = &r["name_candidates"];
        if with_plan {
            assert_eq!(names(&r), ["OFFICE"], "{r}");
            assert_eq!(c["read_on"], "architectural floor plans", "{c}");
            assert_eq!((c["kept"].as_u64(), c["outside_plan_views"].as_u64()), (Some(1), Some(2)), "{c}");
        } else {
            assert!(names(&r).is_empty(), "no floor plan view: no room names, not the whole set's texts: {r}");
            assert!(c["read_on"].as_str().is_some_and(|w| w.starts_with("none")), "{c}");
        }
        let report = room_names_summary(&job);
        assert_eq!(&report, c, "the job's report gives the rooms stage's candidates");
    }
}

/// Q6582: a room spot check gives the room's area as `rooms.list` reads it (it said 0 sq ft
/// for every room, so auto mode's guard rejected them all and left them open).
#[test]
fn a_room_spot_check_gives_its_traced_area() {
    let mut s = crate::Session::new();
    s.execute("pline", &json!({"vertices": [[10.0, 10.0], [90.0, 10.0], [90.0, 70.0], [10.0, 70.0]], "closed": true})).unwrap();
    s.execute("text", &json!({"at": [30.0, 40.0], "text": "OFFICE", "height": 3})).unwrap();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    job.auto = true;
    job.sheets = Some(json!({"sheets": []}));
    job.sheets_loaded = true;
    job.sheet_regions = vec![region("A-101", "1", "A", "plan", 0.0)];
    let r = run_rooms(&mut s, &mut job).expect("rooms");
    let traced = r["rooms"].as_array().and_then(|a| a.iter().find(|x| x["name"] == "OFFICE")).and_then(|x| x["areaSqFt"].as_f64());
    let traced = traced.unwrap_or_else(|| panic!("OFFICE traced: {r}"));
    assert!(traced > 10.0, "{r}");
    auto_answer(&mut job, StageName::Rooms);
    let samples: Vec<Question> = job.stage(StageName::Rooms).map(|st| st.verify.clone()).unwrap_or_default();
    let q = samples.iter().find(|q| q.question.contains("OFFICE")).unwrap_or_else(|| panic!("a spot check of OFFICE: {samples:#?}"));
    assert!(q.question.contains(&format!("{traced:.0} sq ft")), "{}", q.question);
    assert!(!q.question.contains(": 0 sq ft"), "{}", q.question);
    assert_eq!((q.answered_by.as_deref(), q.answer.clone()), (Some("default"), Some(json!("Correct"))), "a real room's default is taken: {q:#?}");
}

/// Q6582: a room tag whose room traces to nothing (0 sq ft) is one finding with its sheet and
/// place, never a "name and area right?" spot check.
#[test]
fn a_tag_with_no_enclosed_room_is_one_finding_not_a_spot_check() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let rooms = vec![
        json!({"name": "OFFICE", "number": "101", "areaSqFt": 120.0, "at": [10.0, 10.0], "sheet": "A-101"}),
        json!({"name": "STORAGE", "number": "102", "areaSqFt": 0.0, "at": [50.0, 40.0], "sheet": "A-101", "level": "1"}),
        json!({"name": "CLOSET", "number": "103", "at": [70.0, 40.0], "sheet": "A-101"}),
    ];
    tags_with_no_room(&mut job, &rooms);
    let said: Vec<&JobFinding> = job.findings.iter().filter(|f| f.description.contains("with no enclosed room")).collect();
    assert_eq!(said.len(), 1, "{:#?}", job.findings);
    let d = &said[0].description;
    assert!(d.starts_with("2 room tag(s) with no enclosed room: 102 'STORAGE' on A-101 at (50, 40); 103 'CLOSET' on A-101"), "{d}");
    assert!(!d.contains("OFFICE"), "{d}");
    assert_eq!(room_sq_ft(&rooms[0]), 120.0);
    assert_eq!(room_sq_ft(&json!({"area_sqft": 80.0})), 80.0);
    assert_eq!(room_sq_ft(&rooms[2]), 0.0);
}

#[test]
fn floor_to_floor_answers_are_read_in_feet() {
    assert_eq!(parse_feet("12'-0\""), Some(12.0));
    assert_eq!(parse_feet("11'-6\" (typical)"), Some(11.5));
    assert_eq!(parse_feet("10'-0\" (typical commercial)"), Some(10.0));
    assert_eq!(parse_feet("13 ft"), Some(13.0));
    assert_eq!(parse_feet("9.5"), Some(9.5));
    for bad in ["", "tall", "0", "-3", "1000", "NaN'"] {
        assert_eq!(parse_feet(bad), None, "{bad}");
    }
    // A floor to floor answer is the building's.
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![region("A-101", "1", "A", "plan", 0.0), region("A-102", "2", "A", "plan", 200.0)];
    job.storey_ft = Some(12.0);
    let levels = building_levels(&job);
    assert_eq!(levels.get(1).and_then(|l| l["elevation_ft"].as_f64()), Some(12.0));
    assert!(levels.iter().all(|l| l.get("guess").is_none()), "{levels:?}");
}

/// Answers about rooms and devices become rules the re-run applies.
#[test]
fn room_and_device_answers_become_rules() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let room = |n: &str, name: &str| json!({"number": n, "name": name});
    let mut q = |stage, kind, text: &str, values: Value, answer: Value| {
        let id = ask(&mut job, stage, kind, text, Some("Correct"));
        let mut q =
            job.stages.iter().flat_map(|st| st.questions.iter().chain(&st.verify).chain(&st.completeness)).find(|q| q.id == id).cloned().expect("q");
        q.evidence = zero_evidence(&[]).or(Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(values),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }));
        q.answer = Some(answer);
        answer_effect(&mut job, &q).unwrap()
    };
    let (rerun, _) =
        q(StageName::Rooms, QuestionKind::Verify, "Room 101 'STAIR' right?", json!({"number": "101", "room": "STAIR"}), json!("Not a room"));
    assert_eq!(rerun, Some(StageName::Rooms));
    let (rerun, _) = q(StageName::Rooms, QuestionKind::Verify, "Room 102 'KNG' right?", json!({"number": "102", "room": "KNG"}), json!("KING SUITE"));
    assert_eq!(rerun, Some(StageName::Rooms));
    let (rerun, effect) = q(StageName::Rooms, QuestionKind::Verify, "Room 103 right?", json!({"number": "103", "room": "X"}), json!("Correct"));
    assert_eq!((rerun, effect.as_str()), (None, "kept what the job read"));
    let (rerun, _) = q(
        StageName::Devices,
        QuestionKind::Completeness,
        "Unknown symbol tag 'XQ' printed by 4 symbols",
        json!({"description": "XQ"}),
        json!({"device_type": "occupancy sensor"}),
    );
    assert_eq!(rerun, Some(StageName::Devices));
    let (rerun, _) =
        q(StageName::Devices, QuestionKind::Verify, "Device 'L4' detected as L4 — type right?", json!({"tag": "L4"}), json!("Not a device"));
    assert_eq!(rerun, Some(StageName::Devices));
    let (rerun, _) = q(StageName::Levels, QuestionKind::Doubt, "What is the floor-to-floor height for levels 1, 2?", json!({}), json!("12'-0\""));
    assert_eq!((rerun, job.storey_ft), (Some(StageName::BimBuild), Some(12.0)));

    let mut rooms = json!({"rooms": [room("101", "STAIR"), room("102", "KNG"), room("103", "X")]});
    assert_eq!(apply_room_answers(&job, &mut rooms), (1, 1));
    assert_eq!(rooms["rooms"], json!([room("102", "KING SUITE"), room("103", "X")]));
    let keys: Vec<(&str, &str)> = job.rules.iter().map(|r| (r.key.as_str(), r.value.as_str())).collect();
    assert!(keys.contains(&("symbol:XQ", "device:occupancy sensor")) && keys.contains(&("tag:L4", "not_device")), "{keys:?}");
}

/// A level answer is no longer "kept what the job read": an elevation builds the model at
/// it (over the readings, in order or not), a name renames, "Correct" makes it the user's.
#[test]
fn a_level_answer_moves_the_level_and_correct_confirms_it() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions =
        vec![region("A-101", "1", "A", "plan", 0.0), region("A-102", "2", "A", "plan", 200.0), region("A-103", "3", "A", "plan", 400.0)];
    let mut q = level_question(&mut job, "2", Some(10.0));
    q.answer = Some(json!("Wrong elevation: 14'-0\""));
    let (rerun, effect) = answer_effect(&mut job, &q).unwrap();
    assert_eq!(rerun, Some(StageName::BimBuild), "{effect}");
    assert!(effect.contains("14'"), "{effect}");
    let levels = building_levels(&job);
    let el: Vec<f64> = levels.iter().filter_map(|l| l["elevation_ft"].as_f64()).collect();
    assert_eq!(el, vec![0.0, 14.0, 24.0], "{levels:?}");
    // Level 1 stays at 0 and reaches the elevation given for level 2.
    assert_eq!(levels.first().and_then(|l| l["height_ft"].as_f64()), Some(14.0), "{levels:?}");
    let mut q = level_question(&mut job, "Level 1", None);
    q.answer = Some(json!("-2'-0\""));
    assert_eq!(answer_effect(&mut job, &q).unwrap().0, Some(StageName::BimBuild));
    let first = building_levels(&job).first().cloned().unwrap_or_default();
    assert_eq!((first["elevation_ft"].as_f64(), first["height_ft"].as_f64()), (Some(-2.0), Some(16.0)));

    let mut q = level_question(&mut job, "Level 3", Some(20.0));
    q.answer = Some(json!("Correct"));
    let (rerun, effect) = answer_effect(&mut job, &q).unwrap();
    assert_eq!((rerun, effect.as_str()), (None, "level Level 3 confirmed by you (source user)"));
    assert!(job.level_answers.get("LEVEL 3").is_some_and(|a| a.confirmed));

    let mut q = level_question(&mut job, "1", None);
    q.answer = Some(json!({"name": "Ground Floor"}));
    // "1" and "Level 1" are the same level: one answer, the elevation kept.
    let (rerun, effect) = answer_effect(&mut job, &q).unwrap();
    assert_eq!((rerun, effect.as_str()), (None, "level 1 is named Ground Floor"));
    assert_eq!(job.level_answers.get("LEVEL 1"), Some(&LevelAnswer { elevation_ft: Some(-2.0), name: Some("Ground Floor".into()), confirmed: true }));
    assert_eq!(building_levels(&job).first().and_then(|l| l["elevation_ft"].as_f64()), Some(-2.0));
    // A level answer that says nothing usable says how to answer: refused, or recorded when
    // it is one of the question's choices.
    let mut q = level_question(&mut job, "1", None);
    q.answer = Some(json!("Wrong elevation"));
    let why = answer_effect(&mut job, &q).unwrap_err();
    assert!(why.contains("answer with an elevation"), "{why}");
    q.choices = vec!["Correct".into(), "Wrong name".into(), "Wrong elevation".into()];
    let (rerun, effect) = answer_effect(&mut job, &q).unwrap();
    assert!(rerun.is_none() && effect.contains("answer with an elevation"), "{effect}");
}

/// Q6854: a made-up level whose floor plan A-101 (the job's level plan) names no room, and whose
/// equipment plan A-102 draws the same two rooms and names them with no numbers: PRODUCTION (no
/// room word) and COOLER over its equipment mark EQ15. Both are read on A-102 as rooms of the
/// level, marked as read on another sheet (placed by the build), with no number from the mark
/// and the middle of the room the sheet traces them in. Its code plan A-103 names no room. A
/// level whose floor plan names a room reads no other plan.
#[test]
fn a_levels_rooms_named_only_on_its_other_plan_are_read_there() {
    use cadaddy_doc::{Common, EntityKind, Line, Space, geom::Vec3};
    let mut s = crate::Session::new();
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let wall = || Common { layer: "A-WALL".into(), ..Common::default() };
        let tag = || Common { layer: "A-AREA-IDEN".into(), ..Common::default() };
        for ox in [0.0, 2000.0, 4000.0] {
            let mut line = |a: [f64; 2], b: [f64; 2]| {
                let l = Line { a: Vec3::new(ox + a[0], a[1], 0.0), b: Vec3::new(ox + b[0], b[1], 0.0) };
                d.add(&Space::Model, wall(), EntityKind::Line(l)).ok();
            };
            for [a, b] in [
                [[100.0, 100.0], [700.0, 100.0]],
                [[700.0, 100.0], [700.0, 400.0]],
                [[700.0, 400.0], [100.0, 400.0]],
                [[100.0, 400.0], [100.0, 100.0]],
            ] {
                line(a, b);
            }
            line([400.0, 100.0], [400.0, 400.0]);
        }
        // (A-103, the level's code plan, labels its spaces too.)
        for (v, x, y) in [("PRODUCTION", 2150.0, 250.0), ("COOLER", 2500.0, 260.0), ("EQ15", 2500.0, 240.0), ("OFFICE", 4150.0, 250.0)] {
            d.add(&Space::Model, tag(), EntityKind::Text(text(v, x, y, 6.0))).ok();
        }
    }
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 800.0], ..region("A-101", "1", "A", "plan", 0.0) });
    job.sheet_regions.push(SheetRegion { rect: [2000.0, 0.0, 3000.0, 800.0], ..region("A-102", "1", "A", "plan", 2000.0) });
    job.sheet_regions.push(SheetRegion { rect: [4000.0, 0.0, 5000.0, 800.0], ..region("A-103", "1", "A", "plan", 4000.0) });
    job.sheets = Some(json!({"sheets": [
        {"number": "A-101", "title": "FLOOR PLAN", "discipline": "A", "type": "plan", "level": "1"},
        {"number": "A-102", "title": "EQUIPMENT PLAN", "discipline": "A", "type": "plan", "level": "1"},
        {"number": "A-103", "title": "CODE PLAN", "discipline": "A", "type": "plan", "level": "1"}
    ]}));
    let read = [[0.0, 0.0, 1000.0, 800.0]];
    let mut result = json!({"rooms": []});
    let n = rooms_on_other_plans(&mut s, &job, &mut result, &read).unwrap_or_else(|e| panic!("{e}"));
    let rooms = result["rooms"].as_array().cloned().unwrap_or_default();
    // (Nothing from the code plan.)
    assert_eq!(n, 2, "{result}");
    let named = |name: &str| rooms.iter().find(|r| r["name"] == json!(name)).cloned().unwrap_or_else(|| panic!("{name}: {result}"));
    for (name, west) in [("PRODUCTION", true), ("COOLER", false)] {
        let r = named(name);
        assert_eq!((r["sheet"].as_str(), r["level"].as_str()), (Some("A-102"), Some("1")), "{r}");
        assert!(r["other_sheet"] == json!(true) && r["other_trade"] == json!(true), "{r}");
        assert!(r["number"].as_str().is_none_or(|n| n.is_empty()), "an equipment mark numbers no room: {r}");
        let x = r["inside"][0].as_f64().unwrap_or_else(|| panic!("{r}"));
        assert!(if west { x > 2100.0 && x < 2400.0 } else { x > 2400.0 && x < 2700.0 }, "{r}");
        assert!(r.get("outline").is_none(), "{r}");
    }
    // The floor plan named a room of the level: its other plan isn't read.
    let mut named_level = json!({"rooms": [{"name": "OFFICE", "number": "101", "level": "1", "sheet": "A-101", "at": [200.0, 250.0]}]});
    assert_eq!(rooms_on_other_plans(&mut s, &job, &mut named_level, &read).unwrap_or_else(|e| panic!("{e}")), 0);
    assert_eq!(named_level["rooms"].as_array().map(Vec::len), Some(1));
}

#[test]
fn a_room_tag_no_outline_traces_round_is_a_room_of_the_stage() {
    // Q6899: the tags `rooms.list` read in the plans' tag style with no outline round them go
    // into the stage's rooms, untraced; a number a room has is not added again, and a room traced
    // with no number round the tag takes its number.
    let mut result = json!({
        "rooms": [
            {"name": "OFFICE", "number": "101", "at": [10.0, 10.0], "areaSqFt": 100.0, "outline": [[0, 0], [20, 0], [20, 20], [0, 20]]},
            {"name": "KITCHEN", "number": null, "at": [50.0, 10.0], "areaSqFt": 100.0, "outline": [[40, 0], [60, 0], [60, 20], [40, 20]]},
        ],
        "count": 2,
        "untraced": [
            {"name": "OFFICE", "number": "101", "at": [12.0, 8.0]},
            {"name": "KITCHEN", "number": "109", "at": [51.0, 9.0]},
            {"name": "PREP", "number": "110", "at": [90.0, 10.0], "basis": "its room tag"},
            {"name": "", "number": "", "at": [95.0, 10.0]},
        ],
    });
    assert_eq!(add_untraced_tags(&mut result), 1);
    assert!(result.get("untraced").is_none(), "taken in: {result}");
    let rooms = result["rooms"].as_array().cloned().unwrap_or_default();
    let numbers: Vec<(&str, &str, bool)> =
        rooms.iter().map(|r| (r["name"].as_str().unwrap_or(""), r["number"].as_str().unwrap_or(""), untraced_tag(r))).collect();
    assert_eq!(numbers, [("OFFICE", "101", false), ("KITCHEN", "109", false), ("PREP", "110", true)]);
    assert_eq!(result["count"], json!(3));
    // Untraced rooms say no enclosed room on the plan: no "tag with no enclosed room" finding (the
    // build traces them on the floor).
    assert_eq!(rooms.iter().filter(|r| room_sq_ft(r) <= 0.0).count(), 1);
    // Nothing to take in, or no rooms list: nothing.
    assert_eq!(add_untraced_tags(&mut json!({"rooms": []})), 0);
    assert_eq!(add_untraced_tags(&mut json!({"untraced": [{"number": "1"}]})), 0);
}

/// Q6855: a room outside the building by design (a patio traced to its slab edge beside the
/// shell) stays when the rooms outside the shell are dropped; another room out there goes.
#[test]
fn a_patio_beside_the_shell_is_not_dropped_as_outside_it() {
    let mut s = Session::empty();
    s.execute("new", &json!({})).unwrap();
    let sp = cadaddy_walk3d::BuildingSpec::from_json(
        &json!({"units_per_foot": 12.0, "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "attr": "1"}]}).to_string(),
    )
    .unwrap();
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let v = cadaddy_geom::Vec2::new;
    let square = |x: f64, y: f64| vec![v(x, y), v(x + 144.0, y), v(x + 144.0, y + 144.0), v(x, y + 144.0)];
    let d = s.doc_mut().unwrap();
    let patio = super::super::bspec::add_room_element(
        d,
        &sp,
        "Level 1",
        &square(1100.0, 0.0),
        "PATIO",
        v(0.0, 0.0),
        &["number:130".to_string(), "space:exterior".to_string()],
    );
    let stray = super::super::bspec::add_room_element(d, &sp, "Level 1", &square(1100.0, 400.0), "NOTES", v(0.0, 0.0), &[]);
    assert!(patio.is_some() && stray.is_some());
    let shells = vec![("Level 1".to_string(), vec![[v(0.0, 0.0), v(1000.0, 1000.0)]])];
    assert_eq!(drop_rooms_outside_shell(&mut s, &shells).unwrap(), 1);
    let left: Vec<String> = super::super::bspec::room_elements(s.doc().unwrap()).iter().map(|r| r.name.clone()).collect();
    assert_eq!(left, vec!["PATIO".to_string()]);
}

/// Q6898: a one-storey building's ceiling plan, 5000" right of its floor plan, five 200" rooms
/// in a row (101-105), each numbered on both, with its title lettered `title_h` high over its
/// scale line (4.6). Its height tags: `10' - 0"` with `A.F.F.` beside it in 101 and 102, `8' - 0"`
/// in 103, `ACT-2` over `9' - 10"` in 104; a bare dimension `9' - 6"` and a note's
/// `6'-6" A.F.F.` in 105. And the RCP sheet and the building's spec. `plan`: the floor plan
/// draws the rooms' walls and prints no numbers (the RCP only lies on it by its linework).
fn one_storey_rcp(title: &str, title_h: f64, plan: bool) -> (crate::Session, SheetRegion, cadaddy_walk3d::BuildingSpec) {
    let mut s = crate::Session::new();
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    let rooms = ["101", "102", "103", "104", "105"];
    let rcp_x = 5000.0;
    for (i, n) in rooms.iter().enumerate() {
        let x = 200.0 * i as f64 + 100.0;
        if !plan {
            text(&mut s, [x, 140.0 + 10.0 * i as f64], n, 4.6);
        }
        text(&mut s, [rcp_x + x, 140.0 + 10.0 * i as f64], n, 4.6);
    }
    // The rooms' walls in short pieces (a view's linework), inside the sheet's border; on the
    // floor plan too when it draws them. A notch in 103 tells the rooms apart.
    for ox in if plan { vec![0.0, rcp_x] } else { vec![rcp_x] } {
        let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("line", &json!({"points": [[ox + a[0], a[1]], [ox + b[0], b[1]]]})).unwrap();
        };
        for i in 0..5 {
            let x = 200.0 * f64::from(i);
            line(&mut s, [x, 0.0], [x + 200.0, 0.0]);
            line(&mut s, [x, 200.0], [x + 200.0, 200.0]);
        }
        for i in 0..6 {
            let x = 200.0 * f64::from(i);
            line(&mut s, [x, 0.0], [x, 100.0]);
            line(&mut s, [x, 100.0], [x, 200.0]);
        }
        line(&mut s, [400.0, 130.0], [470.0, 130.0]);
        line(&mut s, [470.0, 130.0], [470.0, 200.0]);
    }
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [[rcp_x + a[0], a[1]], [rcp_x + b[0], b[1]]]})).unwrap();
    };
    for (a, b) in [
        ([-100.0, -100.0], [1300.0, -100.0]),
        ([1300.0, -100.0], [1300.0, 400.0]),
        ([1300.0, 400.0], [-100.0, 400.0]),
        ([-100.0, 400.0], [-100.0, -100.0]),
    ] {
        line(&mut s, a, b);
    }
    for (x, h) in [(80.0, "10' - 0\""), (280.0, "10' - 0\""), (480.0, "8' - 0\"")] {
        text(&mut s, [rcp_x + x, 60.0], h, 4.6);
        text(&mut s, [rcp_x + x + 22.0, 60.0], "A.F.F.", 4.6);
    }
    text(&mut s, [rcp_x + 680.0, 60.0], "9' - 10\"", 4.6);
    text(&mut s, [rcp_x + 681.0, 67.0], "ACT-2", 4.6);
    text(&mut s, [rcp_x + 880.0, 60.0], "9' - 6\"", 4.6);
    text(&mut s, [rcp_x + 860.0, 100.0], "6'-6\"", 4.6);
    text(&mut s, [rcp_x + 860.0, 93.0], "A.F.F.", 4.6);
    text(&mut s, [rcp_x + 100.0, -40.0], title, title_h);
    text(&mut s, [rcp_x + 100.0, -48.0], "1/4\" = 1'-0\"", 4.6);
    text(&mut s, [rcp_x + 1100.0, -40.0], "REFLECTED CEILING PLAN", 4.6);
    let sheet = SheetRegion {
        number: "A105".into(),
        level: String::new(),
        discipline: "A".into(),
        kind: "rcp".into(),
        rect: [rcp_x - 100.0, -100.0, rcp_x + 1300.0, 400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    let room = |n: &str, i: usize| {
        let x = 200.0 * i as f64;
        json!({"kind": "corridor", "level": "Level 1", "name": n, "at": [x + 100.0, 100.0], "rects": [[[x, 0.0], [x + 200.0, 200.0]]]})
    };
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 27.0, "ceiling_ft": 9.0, "region": [-50.0, -50.0, 1050.0, 250.0]},
            {"name": "Roof", "elevation_ft": 27.0, "height_ft": 10.0, "ceiling_ft": 8.0}
        ],
        "circulation": rooms.iter().enumerate().map(|(i, n)| room(n, i)).collect::<Vec<_>>()
    }))
    .unwrap();
    (s, sheet, sp)
}

/// The heights each room's ceiling area got.
fn rcp_heights(areas: &[cadaddy_walk3d::CeilingArea]) -> Vec<(Option<&str>, f64)> {
    areas.iter().map(|a| (a.room.as_deref(), (a.height_ft * 12.0).round() / 12.0)).collect()
}

/// Q6898: a one-storey building's ceiling plan whose view title is lettered no larger than the
/// scale line under it (no view title is read on the sheet) is read whole, on the level its RCP
/// title names: each height printed as a ceiling tag sets its room's area; a bare dimension and a
/// note's mounting height are none.
#[test]
fn a_ceiling_plan_no_view_title_reads_is_read_whole() {
    let (s, sheet, sp) = one_storey_rcp("LEVEL 1 - FF - REFLECTED CEILING PLAN", 4.6, false);
    // No view title read: before Q6898 the sheet gave nothing, and said nothing.
    let texts = cadaddy_mepfix::sheet_facts::texts(s.doc().unwrap());
    assert!(
        !cadaddy_mepfix::sheet_facts::view_titles(s.doc().unwrap(), &texts).iter().any(|v| v.title.contains("REFLECTED")),
        "the test needs an RCP no view title reads"
    );
    let (areas, read) = rcp_ceiling_areas(s.doc().unwrap(), &sp, &[&sheet], &[]);
    assert_eq!(rcp_heights(&areas), [(Some("101"), 10.0), (Some("102"), 10.0), (Some("103"), 8.0), (Some("104"), 9.0 + 10.0 / 12.0)], "{read:?}");
    assert!(areas.iter().all(|a| a.level == "Level 1"));
    let src = areas[0].source.clone().unwrap_or_default();
    assert!(src.contains("A105 LEVEL 1 - FF - REFLECTED CEILING PLAN") && src.contains("read whole"), "{src}");
    assert!(
        read.iter().any(|l| l.contains("4 ceiling areas from 4 height tags") && l.ends_with("101 10'-0\", 102 10'-0\", 103 8'-0\", 104 9'-10\"")),
        "{read:?}"
    );
    // A storey with no floor grid and no circulation: each tag's room as the rooms stage traced it.
    let mut bare = sp.clone();
    bare.circulation.clear();
    let traced: Vec<(String, Vec<[f64; 2]>, String)> = (0..5)
        .map(|i| {
            let x = 200.0 * f64::from(i);
            ("Level 1".to_string(), vec![[x, 0.0], [x + 200.0, 0.0], [x + 200.0, 200.0], [x, 200.0]], format!("10{}", i + 1))
        })
        .collect();
    let (none, _) = rcp_ceiling_areas(s.doc().unwrap(), &bare, &[&sheet], &[]);
    assert!(none.is_empty(), "{none:?}");
    let (areas, read) = rcp_ceiling_areas(s.doc().unwrap(), &bare, &[&sheet], &traced);
    assert_eq!(rcp_heights(&areas), [(Some("101"), 10.0), (Some("102"), 10.0), (Some("103"), 8.0), (Some("104"), 9.0 + 10.0 / 12.0)], "{read:?}");
}

/// Q6898: a ceiling plan view titled with no level (`REFLECTED CEILING PLAN`) in a one-storey
/// building is its one storey's, read as strictly as a sheet read whole.
#[test]
fn a_ceiling_plan_titled_with_no_level_is_the_one_storeys() {
    let (s, sheet, sp) = one_storey_rcp("REFLECTED CEILING PLAN", 7.4, false);
    let texts = cadaddy_mepfix::sheet_facts::texts(s.doc().unwrap());
    let views = cadaddy_mepfix::sheet_facts::view_titles(s.doc().unwrap(), &texts);
    assert!(views.iter().any(|v| v.title == "REFLECTED CEILING PLAN" && v.region.is_some()), "the test needs a titled RCP view: {views:?}");
    let (areas, read) = rcp_ceiling_areas(s.doc().unwrap(), &sp, &[&sheet], &[]);
    assert_eq!(rcp_heights(&areas), [(Some("101"), 10.0), (Some("102"), 10.0), (Some("103"), 8.0), (Some("104"), 9.0 + 10.0 / 12.0)], "{read:?}");
    assert!(areas.iter().all(|a| a.level == "Level 1" && a.source.as_deref().is_some_and(|x| !x.contains("read whole"))), "{areas:?}");
    // Two storeys: a title naming no level is no storey's.
    let mut two = sp.clone();
    two.levels.insert(1, serde_json::from_value(json!({"name": "Level 2", "elevation_ft": 14.0, "height_ft": 13.0, "ceiling_ft": 9.0})).unwrap());
    two.levels[0].height_ft = 14.0;
    let (areas, read) = rcp_ceiling_areas(s.doc().unwrap(), &two, &[&sheet], &[]);
    assert!(areas.is_empty(), "{areas:?}");
    assert!(read.iter().any(|l| l.contains("REFLECTED CEILING PLAN: no level")), "{read:?}");
}

/// Q6898: a ceiling plan whose room numbers don't register it on the floor plan (here the plan
/// prints none) is laid on the plan by its linework, one to one.
#[test]
fn a_ceiling_plan_the_room_numbers_dont_register_is_laid_by_its_linework() {
    let (s, sheet, sp) = one_storey_rcp("LEVEL 1 - FF - REFLECTED CEILING PLAN", 4.6, true);
    let (areas, read) = rcp_ceiling_areas(s.doc().unwrap(), &sp, &[&sheet], &[]);
    assert_eq!(rcp_heights(&areas), [(Some("101"), 10.0), (Some("102"), 10.0), (Some("103"), 8.0), (Some("104"), 9.0 + 10.0 / 12.0)], "{read:?}");
    assert!(read.iter().any(|l| l.contains("laid on the plan by its linework")), "{read:?}");
}

/// Q6853: one storey's plan (inches): an 80' x 50' building of 8" walls drawn as face pairs, its
/// back of house closed off by a partition 30' up with a 3' door gap. With `storefront`, its
/// south face is open for 30' (x 25-55') with no wall across it. The rooms stage's rooms (name,
/// number, label point) on Level 1. The session, its spec stored, and the job.
fn open_front_storey(storefront: bool, rooms: &[(&str, &str, [f64; 2])]) -> (crate::Session, GuidedJob) {
    use cadaddy_doc::{Drawing, Entity, Line};
    let mut d = Drawing::default();
    let line = |d: &mut Drawing, a: (f64, f64), b: (f64, f64)| {
        let h = cadaddy_doc::Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        let mut e = Entity::new(h, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
        e.common.layer = "A-WALL".into();
        d.model.push(e);
    };
    // The south face: whole, or two pieces either side of the storefront, capped at its ends.
    if storefront {
        line(&mut d, (0.0, 0.0), (300.0, 0.0));
        line(&mut d, (8.0, 8.0), (300.0, 8.0));
        line(&mut d, (300.0, 0.0), (300.0, 8.0));
        line(&mut d, (660.0, 0.0), (960.0, 0.0));
        line(&mut d, (660.0, 8.0), (952.0, 8.0));
        line(&mut d, (660.0, 0.0), (660.0, 8.0));
    } else {
        line(&mut d, (0.0, 0.0), (960.0, 0.0));
        line(&mut d, (8.0, 8.0), (952.0, 8.0));
    }
    line(&mut d, (960.0, 0.0), (960.0, 600.0));
    line(&mut d, (952.0, 8.0), (952.0, 592.0));
    line(&mut d, (960.0, 600.0), (0.0, 600.0));
    line(&mut d, (952.0, 592.0), (8.0, 592.0));
    line(&mut d, (0.0, 600.0), (0.0, 0.0));
    line(&mut d, (8.0, 592.0), (8.0, 8.0));
    // The back of house's partition, its door gap at x 450-486.
    for (x0, x1) in [(8.0, 450.0), (486.0, 952.0)] {
        line(&mut d, (x0, 360.0), (x1, 360.0));
        line(&mut d, (x0, 368.0), (x1, 368.0));
    }
    line(&mut d, (450.0, 360.0), (450.0, 368.0));
    line(&mut d, (486.0, 360.0), (486.0, 368.0));
    let mut s = crate::Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "region": [-400, -400, 1360, 1000]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "CMU-8"}],
        "wall_types": [{"name": "CMU-8", "thickness_in": 8}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let rooms: Vec<Value> = rooms.iter().map(|(name, number, at)| json!({"name": name, "number": number, "level": "1", "at": at})).collect();
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": rooms }));
    }
    (s, job)
}

#[test]
fn a_storefront_side_with_no_wall_across_it_still_gives_the_storey_its_shell() {
    // Three rooms in the back of house, three in the front open to the storefront, a patio
    // outside it: the walls alone close round the back (3 of 7 rooms) and the storey had no
    // shell, so its rooms were traced round their tags on the plan's linework.
    let rooms = [
        ("KITCHEN", "101", [150.0, 480.0]),
        ("OFFICE", "102", [480.0, 480.0]),
        ("STORAGE", "103", [800.0, 480.0]),
        ("DINING", "104", [150.0, 180.0]),
        ("BAR", "105", [480.0, 180.0]),
        ("LOBBY", "106", [800.0, 180.0]),
        ("PATIO", "107", [480.0, -150.0]),
    ];
    let (mut s, mut job) = open_front_storey(true, &rooms);
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let (shells, _, corners) = building_shells(&s, &sp, &job);
    let (_, rects) = shells.iter().find(|(l, _)| l == "Level 1").unwrap_or_else(|| panic!("Level 1 has no shell: {shells:?}"));
    let sf = rects.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum::<f64>() / 144.0;
    // The shell is the whole building, closed across the storefront (80' x 50').
    assert!((sf - 4000.0).abs() < 0.04 * 4000.0, "{sf} sf: {rects:?}");
    let held = |at: [f64; 2]| rects.iter().any(|[a, b]| at[0] >= a.x && at[0] <= b.x && at[1] >= a.y && at[1] <= b.y);
    assert!(rooms.iter().filter(|r| r.0 != "PATIO").all(|r| held(r.2)), "{rects:?}");
    assert!(!held([480.0, -150.0]), "the patio is outside the shell");
    // The shell goes to the spec, and the front rooms are traced on its floor, closed across the
    // storefront: the dining room's floor is the front of the house, not a box round its tag.
    stack_storeys(&mut s, &mut job, &shells, &corners).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let mut floors = super::super::wallgen::room_floors(s.doc().unwrap(), &sp, "Level 1").expect("Level 1 has a floor");
    let (_, front) = floors.room_at(cadaddy_geom::Vec2::new(150.0, 180.0)).expect("the dining room's floor");
    let front_sf = front.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum::<f64>() / 144.0;
    assert!(front_sf > 1800.0 && front_sf < 80.0 * 30.0 * 1.04, "{front_sf} sf");
    assert!(front.iter().all(|[a, _]| a.y >= -1.0), "the floor stops at the storefront: {front:?}");
}

#[test]
fn exterior_rooms_and_labels_past_the_walls_count_for_no_shell() {
    // A closed building with four rooms, a covered patio and two numbers past its walls (a site
    // plan's keyed notes): the shell holds every room of the building.
    let rooms = [
        ("KITCHEN", "101", [150.0, 480.0]),
        ("OFFICE", "102", [800.0, 480.0]),
        ("DINING", "103", [150.0, 180.0]),
        ("BAR", "104", [800.0, 180.0]),
        ("COVERED PATIO", "105", [480.0, -150.0]),
        ("", "21", [200.0, -300.0]),
        ("", "22", [1200.0, 300.0]),
    ];
    let (s, job) = open_front_storey(false, &rooms);
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let (shells, _, _) = building_shells(&s, &sp, &job);
    assert!(shells.iter().any(|(l, _)| l == "Level 1"), "4 of 7 labels inside, the others outside the building: {shells:?}");
    // But walls round a small part with most labels past them are no building: they all count.
    let rooms =
        [("KITCHEN", "101", [150.0, 480.0]), ("DINING", "103", [1100.0, 180.0]), ("BAR", "104", [1200.0, 180.0]), ("LOBBY", "106", [1300.0, 180.0])];
    let (s, job) = open_front_storey(false, &rooms);
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    assert!(building_shells(&s, &sp, &job).0.is_empty(), "1 of 4 labels is no building");
    // The exterior words are a space's name's words.
    assert!(
        exterior_room_name("Patio")
            && exterior_room_name("COVERED PATIO")
            && exterior_room_name("Roof deck")
            && exterior_room_name("OUTDOOR SEATING")
    );
    // (The list is shared with Q6855's outdoor rooms, which name the plural too.)
    assert!(exterior_room_name("PATIOS"));
    assert!(!exterior_room_name("DINING") && !exterior_room_name("") && !exterior_room_name("DECKING STORAGE"));
}

#[test]
fn two_rooms_sharing_a_number_on_one_plan_are_two_rooms() {
    // Q6941: a plan tags two rooms side by side with one number and two names, each in its own
    // closed loop. A shared number is no copy: both are kept.
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![region("A-201", "2", "A", "plan", 0.0), region("E-201", "2", "E", "plan", 200.0)];
    let square = |x: f64| json!([[x, 0.0], [x + 60.0, 0.0], [x + 60.0, 60.0], [x, 60.0]]);
    let mut rooms = json!({"rooms": [
        {"name": "SERVING", "number": "207", "level": "2", "sheet": "A-201", "at": [30.0, 30.0], "outline": square(0.0)},
        {"name": "ALCOVE", "number": "207", "level": "2", "sheet": "A-201", "at": [90.0, 30.0], "outline": square(60.0)},
        // The same tag read again (no name, or its own name): a copy.
        {"name": "", "number": "207", "level": "2", "sheet": "A-201", "at": [30.0, 30.0]},
        {"name": "ALCOVE", "number": "207", "level": "2", "sheet": "A-201", "at": [91.0, 31.0]},
        // Another trade's plan tagging one of them: a copy.
        {"name": "STORAGE", "number": "207", "level": "2", "sheet": "E-201", "at": [230.0, 30.0]}
    ]});
    assert_eq!(one_room_per_number(&job, &mut rooms), 3);
    let list = rooms["rooms"].as_array().cloned().unwrap_or_default();
    let names: Vec<&str> = list.iter().filter_map(|r| r["name"].as_str()).collect();
    assert_eq!(names, ["SERVING", "ALCOVE"], "{list:?}");

    // Two names whose labels sit in one loop (a room's name and a second line of it): one room.
    let mut rooms = json!({"rooms": [
        {"name": "SERVING", "number": "207", "level": "2", "sheet": "A-201", "at": [30.0, 30.0], "outline": square(0.0)},
        {"name": "LINE", "number": "207", "level": "2", "sheet": "A-201", "at": [30.0, 20.0]}
    ]});
    assert_eq!(one_room_per_number(&job, &mut rooms), 1);
    // Two untraced tags of one number and two names at two places on one plan: two rooms.
    let mut rooms = json!({"rooms": [
        {"name": "SERVING", "number": "207", "level": "2", "sheet": "A-201", "at": [30.0, 30.0]},
        {"name": "ALCOVE", "number": "207", "level": "2", "sheet": "A-201", "at": [90.0, 30.0]}
    ]});
    assert_eq!(one_room_per_number(&job, &mut rooms), 0);
}

/// Q6941: the stage traced two rooms of one number (two names, two loops); the build made only
/// the first. The second is built from its trace: a shared number is no duplicate.
#[test]
fn a_kept_room_sharing_its_number_with_a_built_room_is_built() {
    let sp = cadaddy_walk3d::BuildingSpec::from_json(
        &json!({"units_per_foot": 12.0, "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "attr": "1"}]}).to_string(),
    )
    .unwrap();
    let v = cadaddy_geom::Vec2::new;
    let square = |x: f64| vec![v(x, 0.0), v(x + 144.0, 0.0), v(x + 144.0, 144.0), v(x, 144.0)];
    let pts = |o: &[cadaddy_geom::Vec2]| -> Vec<[f64; 2]> { o.iter().map(|p| [p.x, p.y]).collect() };
    let room =
        |name: &str, x: f64| json!({"name": name, "number": "207", "level": "1", "sheet": "A-1", "at": [x + 72.0, 72.0], "outline": pts(&square(x))});
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("SERVING", 0.0), room("ALCOVE", 144.0)]}));
    }
    let shells = vec![("Level 1".to_string(), vec![[v(-10.0, -10.0), v(400.0, 400.0)]])];
    // The build's room of the number: by the first room's name, or by its number alone.
    for built_name in ["SERVING", "Room 207"] {
        let mut s = Session::empty();
        s.execute("new", &json!({})).unwrap();
        s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
        let first = super::super::bspec::add_room_element(
            s.doc_mut().unwrap(),
            &sp,
            "Level 1",
            &square(0.0),
            built_name,
            v(0.0, 0.0),
            &["number:207".to_string()],
        );
        assert!(first.is_some());
        // Two tags of the number read, one room built: the one room answers one tag only.
        assert_eq!(tags_read_vs_built(&s, &job).get("1"), Some(&(2, 1)), "{built_name}");
        let (n, not_built) = build_kept_rooms(&mut s, &job, Some(&shells)).unwrap();
        assert_eq!(n, 1, "{built_name}: ALCOVE built from its trace ({not_built:?})");
        assert_eq!(tags_read_vs_built(&s, &job).get("1"), Some(&(2, 2)), "{built_name}");
        let mut got: Vec<(String, Option<String>)> =
            super::super::bspec::room_elements(s.doc().unwrap()).iter().map(|r| (r.name.clone(), r.number.clone())).collect();
        got.sort();
        assert_eq!(got, vec![("ALCOVE".to_string(), Some("207".to_string())), (built_name.to_string(), Some("207".to_string()))]);
        // Asked again: nothing more to build.
        assert_eq!(build_kept_rooms(&mut s, &job, Some(&shells)).unwrap().0, 0);
    }
}

/// Q6941: a kept room in a corner of a built room whose own stage trace is a scrap (a loop
/// through the plan's clutter): the built room is not laid on the scrap; the kept room's loop is
/// cut out of it, and both are built.
#[test]
fn a_kept_room_in_a_corner_of_a_built_room_is_cut_out_of_it_not_laid_on_a_scrap() {
    let sp = cadaddy_walk3d::BuildingSpec::from_json(
        &json!({"units_per_foot": 12.0, "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "attr": "1"}]}).to_string(),
    )
    .unwrap();
    let v = cadaddy_geom::Vec2::new;
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)];
    let pts = |o: &[cadaddy_geom::Vec2]| -> Vec<[f64; 2]> { o.iter().map(|p| [p.x, p.y]).collect() };
    let mut s = Session::empty();
    s.execute("new", &json!({})).unwrap();
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    // The build's dining room ran on into the alcove in its corner (800 sf).
    let dining = rect(0.0, 0.0, 480.0, 240.0);
    let built =
        super::super::bspec::add_room_element(s.doc_mut().unwrap(), &sp, "Level 1", &dining, "DINING", v(0.0, 0.0), &["number:300".to_string()]);
    assert!(built.is_some());
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [
            // The stage's trace of the dining room: a 25 sf scrap round its label.
            {"name": "DINING", "number": "300", "level": "1", "sheet": "A-1", "at": [30.0, 30.0], "outline": pts(&rect(0.0, 0.0, 60.0, 60.0))},
            {"name": "ALCOVE", "number": "307", "level": "1", "sheet": "A-1", "at": [440.0, 36.0], "outline": pts(&rect(400.0, 0.0, 480.0, 72.0))}
        ]}));
    }
    let shells = vec![("Level 1".to_string(), vec![[v(-10.0, -10.0), v(500.0, 300.0)]])];
    let (n, not_built) = build_kept_rooms(&mut s, &job, Some(&shells)).unwrap();
    assert_eq!(n, 1, "ALCOVE built ({not_built:?})");
    let rooms = super::super::bspec::room_elements(s.doc().unwrap());
    let sf = |name: &str| rooms.iter().find(|r| r.name == name).map(|r| (cadaddy_geom::shoelace(&r.outline).abs() / 144.0).round());
    assert_eq!(sf("ALCOVE"), Some(40.0));
    // 800 sf less the alcove's 40: the dining room keeps its floor, not the scrap's 25 sf.
    assert_eq!(sf("DINING"), Some(760.0), "{:?}", rooms.iter().map(|r| (&r.name, &r.outline)).collect::<Vec<_>>());
}

/// Q6941: a room cut out of the floor it lies in, the floor going round another room (a hole
/// joined to its outline) and round a column in the cut room: the floor keeps its hole and
/// leaves the column's bit out; a room beside the floor, or one that would split it, is not cut.
#[test]
fn a_room_is_cut_out_of_a_floor_with_a_hole_as_one_outline() {
    let v = cadaddy_geom::Vec2::new;
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)];
    // 0..480 x 0..240 round the room at 100..160 (joined at its corner), the alcove in its corner
    // with a column's box its trace went round (a slit in to it and back).
    let mut host = rect(0.0, 0.0, 480.0, 240.0);
    let hole: Vec<_> = rect(100.0, 100.0, 160.0, 160.0).into_iter().rev().collect();
    host = keyhole(host, &[hole]);
    let alcove = vec![
        v(400.0, 0.0),
        v(480.0, 0.0),
        v(480.0, 72.0),
        v(440.0, 72.0),
        v(440.0, 40.0),
        v(430.0, 40.0),
        v(430.0, 30.0),
        v(440.0, 30.0),
        v(440.0, 72.0),
        v(400.0, 72.0),
    ];
    let cut = carve_room(&host, &alcove).unwrap_or_default();
    let sf = cadaddy_geom::shoelace(&cut).abs() / 144.0;
    // 800 sf less the other room's 25 and the alcove's 40 (the column's bit, under 1 sf, not kept).
    assert!((sf - 735.0).abs() < 1.0, "{sf} {cut:?}");
    assert!(!cadaddy_geom::point_in_polygon(&cut, v(130.0, 130.0)), "the other room stays out");
    assert!(!cadaddy_geom::point_in_polygon(&cut, v(460.0, 36.0)), "the alcove is cut out");
    assert!(cadaddy_geom::point_in_polygon(&cut, v(240.0, 200.0)));
    // Beside the floor (not in it), or across it (two pieces left): not cut.
    assert!(carve_room(&host, &rect(480.0, 0.0, 560.0, 72.0)).is_none());
    assert!(carve_room(&host, &rect(200.0, -10.0, 260.0, 250.0)).is_none());
}
