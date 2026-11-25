use super::*;

/// fix-room-enlarged-view-copied-up: an enlarged view titled for one room (by its number) goes
/// into that room only; the rooms of its name on the floors above keep their own floor's
/// devices and circuits. A title listing rooms goes into those it lists.
#[test]
fn a_one_room_enlarged_view_is_not_copied_to_the_rooms_above() {
    let (s, job, read, _) = one_room_view_set("ENLARGED STORAGE ROOM #201");
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    let mut rooms: Vec<(&str, &str, &str)> = stamped.devices.iter().map(|d| (d.room.as_str(), d.level.as_str(), d.circuit.as_str())).collect();
    rooms.sort_unstable();
    assert_eq!(rooms, [("201", "Level 2", ""), ("201", "Level 2", "P1-15,17"), ("201", "Level 2", "P1-4")], "{:?}", stamped.report);
    assert!(stamped.devices.iter().all(|d| d.template.is_empty()), "a view of its own room is no template");
    assert_eq!(stamped.report.keys().collect::<Vec<_>>(), ["E-7 ENLARGED STORAGE ROOM #201"]);
    // Listed: into each room it names.
    let (s, job, read, _) = one_room_view_set("ENLARGED STORAGE ROOMS 201 AND 401");
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    let rooms: BTreeMap<&str, usize> = stamped.devices.iter().fold(BTreeMap::new(), |mut m, d| {
        *m.entry(d.room.as_str()).or_default() += 1;
        m
    });
    assert_eq!(rooms, BTreeMap::from([("201", 3), ("401", 3)]));
}

/// Q6834: a typical view is laid into each room of its type by fitting its own linework to
/// the room's, to a fraction of an inch: every device it draws lands where the room's own
/// drawing has that spot (a mirrored unit's mirrored), not on the six-inch grid the fit's
/// vote is counted on (that left them up to 3 in off each way, and a laying a wall face over
/// scored as well). Each device keeps the fit and its residual.
#[test]
fn a_typical_view_lands_on_each_rooms_own_linework_to_a_fraction_of_an_inch() {
    let rooms = [([10_003.5, 2.25], false), ([10_407.25, 3.75], true), ([10_811.0, -1.5], false)];
    let (s, job, read) = unit_fit_set(&rooms, true, false);
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    assert_eq!(stamped.devices.len(), 9, "{:?} {:?}", stamped.report, stamped.devices);
    for (i, (o, mirrored)) in rooms.iter().enumerate() {
        let room = format!("2{:02}", i + 1);
        for (handle, _, p) in UNIT_DEVICES {
            let want = unit_point(*o, *mirrored, p);
            let got = stamped.devices.iter().find(|d| d.room == room && d.handle == handle).map(|d| d.at);
            assert!(
                got.is_some_and(|g| (g[0] - want[0]).hypot(g[1] - want[1]) <= 0.25),
                "room {room} {handle}: {got:?} vs {want:?}; {:?}",
                stamped.fits
            );
        }
    }
    // Each laying is on the linework with its residual, none asked about; the devices say so.
    assert_eq!(stamped.fits.len(), 3, "{:?}", stamped.fits);
    assert!(stamped.fits.iter().all(|f| f.fit.fine.is_some_and(|q| q.residual_in < 0.25) && !f.asked()), "{:?}", stamped.fits);
    assert!(stamped.devices.iter().all(|d| d.registration.contains("residual") && !d.registration.contains("asked")), "{:?}", stamped.devices);
    assert!(stamped.devices.iter().filter(|d| d.room == "202").all(|d| d.registration.contains("mirrored")), "{:?}", stamped.devices);
}

/// Q6834: a unit that reads the same every way (its walls only) gives the linework no turn to
/// choose: the devices are laid by the best fit, each noting the other turn, and the job asks
/// (one question for the view, its rooms listed, keeping the fit by default); never a silent
/// pick. A door swing drawn in the view and on the floor settles it, the swing's turn taken.
#[test]
fn a_symmetric_unit_is_asked_about_unless_its_door_swings_settle_the_turn() {
    let rooms = [([10_003.5, 2.25], false), ([10_407.25, 3.75], true)];
    let (s, mut job, read) = unit_fit_set(&rooms, false, false);
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    assert!(!stamped.fits.is_empty() && stamped.fits.iter().all(ViewFit::asked), "{:?}", stamped.fits);
    assert!(stamped.devices.iter().all(|d| d.registration.contains("asked")), "{:?}", stamped.devices);
    ask_view_fits(&mut job, &stamped.fits);
    let asked: Vec<&Question> = job.stages.iter().flat_map(|st| &st.questions).filter(|q| q.question.starts_with(VIEW_FIT_QUESTION)).collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].default.as_deref(), Some(VIEW_FIT_KEEP));
    let listed =
        asked[0].evidence.as_ref().and_then(|e| e.values.as_ref()).and_then(|v| v.get("rooms")).and_then(Value::as_array).map_or(0, Vec::len);
    assert_eq!(listed, 2);
    // Asked once: a second pass adds no other question.
    ask_view_fits(&mut job, &stamped.fits);
    assert_eq!(job.stages.iter().flat_map(|st| &st.questions).filter(|q| q.question.starts_with(VIEW_FIT_QUESTION)).count(), 1);
    // The entry's door swing in the view and on the floor: the turn is the swing's.
    let (s, job, read) = unit_fit_set(&rooms, false, true);
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    assert!(stamped.fits.iter().all(|f| !f.asked() && f.note.contains("the door swings chose")), "{:?}", stamped.fits);
    for (i, (o, mirrored)) in rooms.iter().enumerate() {
        let room = format!("2{:02}", i + 1);
        for (handle, _, p) in UNIT_DEVICES {
            let want = unit_point(*o, *mirrored, p);
            let got = stamped.devices.iter().find(|d| d.room == room && d.handle == handle).map(|d| d.at);
            assert!(got.is_some_and(|g| (g[0] - want[0]).hypot(g[1] - want[1]) <= 0.25), "room {room} {handle}: {got:?} vs {want:?}");
        }
    }
}

/// fix-room-enlarged-view-copied-up: a typical view goes into every room of its type; where a
/// room's own floor plan tags the view's device there, the room takes that plan's circuit (its
/// floor's panel), the view's label kept in the basis; a view's label no schedule row or plan of
/// the room's level supports is asked about; one its own level's schedule row names is not.
#[test]
fn a_typical_views_labels_give_way_to_the_rooms_own_floor_plan() {
    let (s, job, read, at) = one_room_view_set("TYPICAL STORAGE ROOM");
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    // Level 3's plan tags room 301's receptacle on its own panel.
    let floor = vec![super::super::readers::ReadDevice {
        tag: "6-20R".into(),
        kind: "receptacle".into(),
        circuit: "P2-19,21".into(),
        at: at(10_400.0),
        sheet: "E-103".into(),
        level: "Level 3".into(),
        handle: "F00".into(),
        ..Default::default()
    }];
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &floor, &unplaced);
    let circuit = |st: &[super::super::readers::ReadDevice], room: &str, tag: &str| {
        st.iter().find(|d| d.room == room && d.tag == tag).map(|d| d.circuit.clone()).unwrap_or_default()
    };
    assert_eq!(stamped.devices.len(), 9, "{:?}", stamped.devices);
    assert!(stamped.devices.iter().all(|d| d.template == "E-7 TYPICAL STORAGE ROOM"));
    assert_eq!(circuit(&stamped.devices, "301", "6-20R"), "P2-19,21");
    assert_eq!(circuit(&stamped.devices, "401", "6-20R"), "P1-15,17", "no plan of its floor tags it");
    assert_eq!(stamped.duplicates.keys().copied().collect::<Vec<_>>(), [0], "the floor plan's own is that copy");
    let basis = stamped.devices.iter().find(|d| d.room == "301" && d.tag == "6-20R").map(|d| d.circuit_basis.clone()).unwrap_or_default();
    assert!(basis.contains("E-103") && basis.contains("P2-19,21") && basis.contains("P1-15,17"), "{basis}");
    let row = |n: &str, what: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: what.into(), poles: 1, ..Default::default() };
    let schedule = |panel: &str, rows: Vec<cadaddy_walk3d::PanelCircuit>| cadaddy_walk3d::PanelSchedule {
        panel: panel.into(),
        source: "E-601".into(),
        circuits: rows,
        ..Default::default()
    };
    let schedules = vec![
        schedule("P1", vec![row("4", "SECOND FLOOR STORAGE EXHAUST FAN"), row("15", "SECOND FLOOR STORAGE RECEPTACLE")]),
        schedule("P2", vec![row("19", "THIRD FLOOR STORAGE RECEPTACLE"), row("1", "THIRD FLOOR STORAGE EXHAUST FAN")]),
    ];
    let got = template_label_review(&mut stamped.devices, &floor, &schedules);
    let review =
        |room: &str, tag: &str| stamped.devices.iter().find(|d| d.room == room && d.tag == tag).map(|d| d.circuit_review.clone()).unwrap_or_default();
    // 201's labels are its own floor's rows; 301's receptacle took its floor plan's; 301's fan
    // takes level 3's row for the same use; 401's two have no row of their level: asked.
    assert_eq!(got, (1, 2), "{:?}", stamped.devices.iter().map(|d| (&d.room, &d.tag, &d.circuit, &d.circuit_review)).collect::<Vec<_>>());
    assert!(review("201", "6-20R").is_empty() && review("201", "EF").is_empty());
    assert_eq!((circuit(&stamped.devices, "201", "EF"), circuit(&stamped.devices, "301", "EF")), ("P1-4".to_string(), "P2-1".to_string()));
    let fan = stamped.devices.iter().find(|d| d.room == "301" && d.tag == "EF").map(|d| d.circuit_basis.clone()).unwrap_or_default();
    assert!(fan.contains("THIRD FLOOR STORAGE EXHAUST FAN") && fan.contains("P1-4"), "{fan}");
    assert!(review("301", "6-20R").is_empty() && review("301", "EF").is_empty());
    let r = review("401", "6-20R");
    assert!(r.contains("P1-15,17") && r.contains("level Level 4") && r.contains("SECOND FLOOR STORAGE RECEPTACLE"), "{r}");
    assert!(!review("401", "EF").is_empty());
    assert_eq!(row_use_words("SECOND FLOOR STORAGE EXHAUST FAN"), row_use_words("STORAGE EXHAUST FAN - 3RD FLOOR"));
    // A typical panel (one in every room) supports its view's labels anywhere; a panel with no
    // schedule read is not judged.
    let mut again = stamp_typical_rooms(s.doc().unwrap(), &job, &floor, &unplaced).devices;
    let typical = vec![cadaddy_walk3d::PanelSchedule { typical_of: Some(3), ..schedule("P1", vec![row("15", "RECEPTACLE")]) }];
    assert_eq!(template_label_review(&mut again, &floor, &typical), (0, 0));
    assert_eq!(template_label_review(&mut again, &floor, &[]), (0, 0));
}

/// Q6247: a typical room's view puts a keynote by a receptacle (`30A/2P RECEPTACLE FOR PTAC
/// …`): the receptacle stamped into each room of the view's type at that spot takes the note,
/// the room's other receptacle doesn't.
#[test]
fn a_typical_views_keynote_goes_to_its_receptacle_in_every_room() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // The unit's linework (as in the height notes' test), at `o`, turned half round with `turned`.
    let unit = |s: &mut crate::Session, o: [f64; 2], turned: bool| {
        let p = |x: f64, y: f64| if turned { [o[0] + 144.0 - x, o[1] + 288.0 - y] } else { [o[0] + x, o[1] + y] };
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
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
    unit(&mut s, v, false);
    // Two receptacles in the view; keynote 4's marker by the first.
    s.execute("circle", &json!({"center": [v[0] + 20.0, v[1] + 20.0], "radius": 4.0})).unwrap();
    s.execute("circle", &json!({"center": [v[0] + 120.0, v[1] + 270.0], "radius": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 27.0, v[1] + 12.0], "text": "4", "height": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "ENLARGED STUDIO K", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    // The sheet's keynotes.
    for (y, x, text) in [
        (1300.0, 1500.0, "ELECTRICAL KEYNOTES:"),
        (1290.0, 1500.0, "4."),
        (1290.0, 1512.0, "30A/2P RECEPTACLE FOR PTAC. MOUNT HORIZONTALLY UNDER"),
        (1284.0, 1512.0, "THE UNIT IN ITS SUB-BASE."),
        (1278.0, 1500.0, "5."),
        (1278.0, 1512.0, "PROVIDE A BLANK PLATE."),
    ] {
        s.execute("text", &json!({"at": [x0 + x, y], "text": text, "height": 4.0})).unwrap();
    }
    let hi = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0], false);
    unit(&mut s, [10_400.0, 0.0], true);
    job.sheet_regions = vec![SheetRegion {
        number: "E-9".into(),
        level: "T".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-9".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "STUDIO K", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_400.0)]}));
    }
    let device = |at: [f64; 2]| super::super::readers::ReadDevice {
        tag: "REC".into(),
        kind: "receptacle".into(),
        at,
        sheet: "E-9".into(),
        level: "T".into(),
        ..Default::default()
    };
    // (A view stamps with three devices or more: a switch too.)
    let switch = super::super::readers::ReadDevice { tag: "S".into(), kind: "switch".into(), ..device([v[0] + 130.0, v[1] + 120.0]) };
    let read = [device([v[0] + 20.0, v[1] + 20.0]), device([v[0] + 120.0, v[1] + 270.0]), switch];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    assert_eq!(stamped.len(), 6, "{stamped:?}");
    let (markers, set) = typical_keynotes(s.doc().unwrap(), &job, &mut stamped);
    assert_eq!((markers, set), (1, 2), "{stamped:?}");
    for room in ["201", "202"] {
        let mut notes: Vec<&str> = stamped.iter().filter(|d| d.room == room && d.kind == "receptacle".into()).map(|d| d.keynote.as_str()).collect();
        assert!(
            stamped.iter().filter(|d| d.room == room && d.kind == "switch".into()).all(|d| d.keynote.is_empty()),
            "a switch takes no receptacle's note"
        );
        notes.sort_unstable();
        assert_eq!(notes.len(), 2, "room {room}: {stamped:?}");
        assert!(notes[0].is_empty(), "room {room}: the other receptacle has no note");
        assert!(
            notes[1].starts_with("E-9 keynote 4: 30A/2P RECEPTACLE FOR PTAC. MOUNT HORIZONTALLY UNDER THE UNIT IN ITS SUB-BASE."),
            "{}",
            notes[1]
        );
    }
}

/// Q6249: a typical room's view puts keynotes by its devices that ask something of them (a
/// receptacle's USB ports, the switches ganged, a data outlet's 1" conduit): in each room of
/// the view's type the device stamped at each marker takes its note (every switch by the gang
/// marker, one key a room), and the model's devices carry what the notes ask, the keynote
/// their source.
#[test]
fn a_typical_views_device_keynotes_go_to_their_devices_in_every_room() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let unit = |s: &mut crate::Session, o: [f64; 2], turned: bool| {
        let p = |x: f64, y: f64| if turned { [o[0] + 144.0 - x, o[1] + 288.0 - y] } else { [o[0] + x, o[1] + y] };
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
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
    unit(&mut s, v, false);
    // The devices' symbols; the markers: 6 by the desk receptacle, 7 between the two
    // switches 6.5" apart, 8 by the data outlet.
    for c in [[20.0, 20.0], [120.0, 270.0], [130.0, 120.0], [130.0, 126.5], [60.0, 200.0]] {
        s.execute("circle", &json!({"center": [v[0] + c[0], v[1] + c[1]], "radius": 3.0})).unwrap();
    }
    for (x, y, t) in [(27.0, 12.0, "6"), (112.0, 121.0, "7"), (67.0, 190.0, "8")] {
        s.execute("text", &json!({"at": [v[0] + x, v[1] + y], "text": t, "height": 4.0})).unwrap();
    }
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "ENLARGED STUDIO K", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    for (y, x, text) in [
        (1300.0, 1500.0, "ELECTRICAL KEYNOTES:"),
        (1290.0, 1500.0, "6."),
        (1290.0, 1512.0, "DESK RECEPTACLE WITH USB AND USB-C PORTS."),
        (1278.0, 1500.0, "7."),
        (1278.0, 1512.0, "SWITCHES TO BE GANGED TOGETHER."),
        (1266.0, 1500.0, "8."),
        (1266.0, 1512.0, "1\" LOW VOLTAGE CONDUIT, DATA BOX TO HALL CEILING."),
    ] {
        s.execute("text", &json!({"at": [x0 + x, y], "text": text, "height": 4.0})).unwrap();
    }
    let hi = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0], false);
    unit(&mut s, [10_400.0, 0.0], true);
    job.sheet_regions = vec![SheetRegion {
        number: "Q-9".into(),
        level: "T".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "Q-9".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "STUDIO K", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_400.0)]}));
    }
    let device = |tag: &str, kind: &str, c: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: kind.into(),
        at: [v[0] + c[0], v[1] + c[1]],
        sheet: "Q-9".into(),
        level: "T".into(),
        ..Default::default()
    };
    let read = [
        device("REC", "receptacle", [20.0, 20.0]),
        device("REC", "receptacle", [120.0, 270.0]),
        device("S", "switch", [130.0, 120.0]),
        device("S", "switch", [130.0, 126.5]),
        device("D", "data outlet", [60.0, 200.0]),
    ];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    assert_eq!(stamped.len(), 10, "{stamped:?}");
    let (markers, set) = typical_keynotes(s.doc().unwrap(), &job, &mut stamped);
    // 3 markers; a room: the receptacle, both switches, the data outlet.
    assert_eq!((markers, set), (3, 8), "{stamped:?}");
    let mut keys = BTreeSet::new();
    for room in ["201", "202"] {
        let mine: Vec<&super::super::readers::ReadDevice> = stamped.iter().filter(|d| d.room == room).collect();
        let notes = |kind: &str| -> Vec<String> { mine.iter().filter(|d| d.kind.as_str() == kind).flat_map(|d| d.keynotes.clone()).collect() };
        assert_eq!(notes("receptacle"), ["Q-9 keynote 6: DESK RECEPTACLE WITH USB AND USB-C PORTS."], "room {room}: one receptacle, its note");
        assert_eq!(notes("data outlet").len(), 1, "room {room}");
        let sw: Vec<&&super::super::readers::ReadDevice> = mine.iter().filter(|d| d.kind == "switch".into()).collect();
        assert_eq!(sw.len(), 2);
        assert!(sw.iter().all(|d| !d.gang.is_empty() && d.gang == sw[0].gang), "room {room}: both switches, one key: {sw:?}");
        keys.insert(sw[0].gang.clone());
    }
    assert_eq!(keys.len(), 2, "one gang a room: {keys:?}");
    // Drawn 6.5" apart, set side by side in their box (the per-gang width apart), one where
    // it was; the moved one keeps where it was drawn.
    assert_eq!(gang_together(&mut stamped, 12.0), 2);
    for room in ["201", "202"] {
        let sw: Vec<&super::super::readers::ReadDevice> = stamped.iter().filter(|d| d.room == room && d.kind == "switch".into()).collect();
        let gap = ((sw[0].at[0] - sw[1].at[0]).powi(2) + (sw[0].at[1] - sw[1].at[1]).powi(2)).sqrt();
        assert!((gap - super::super::walllayout::box_per_gang_in()).abs() < 1e-6, "room {room}: {gap}");
        assert_eq!(sw.iter().filter(|d| d.drawn_at.is_some() && d.moved.contains("its keynote gangs them")).count(), 1, "{sw:?}");
    }
    assert_eq!(gang_together(&mut stamped, 12.0), 0, "side by side already");
    // Into the model: what each note asks, the keynote its source.
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [9000, -100, 12000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    for d in stamped.iter_mut() {
        d.level = "Level 2".into();
    }
    super::super::readers::place_devices(&mut s, &stamped, "test").unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let has = |k: &str, v: &str| sp.tags.iter().filter(|t| t.fields.get(k).is_some_and(|f| f.value == v && f.source == "note")).count();
    assert_eq!(has("keynote_features", "USB, USB-C"), 2);
    assert_eq!(has("lv_conduit_in", "1"), 2);
    assert_eq!(sp.tags.iter().filter(|t| t.fields.contains_key("gang_with")).count(), 4);
}

/// Q6249: the plans' keynotes by devices read off a floor plan (each its symbol): a floor
/// box note's receptacle becomes a floor box, a ceiling antenna box note's junction box goes
/// to the ceiling and drops the circuit label read by it (the read value kept, with why),
/// a gang note's two switches share a key, a note reaching no device of its kind is none.
#[test]
fn a_plans_device_keynotes_go_to_the_devices_their_markers_point_at() {
    let mut s = crate::Session::new();
    let sym = |s: &mut crate::Session, c: [f64; 2]| -> String {
        s.execute("circle", &json!({"center": c, "radius": 3.0})).unwrap();
        s.doc().unwrap().model.iter().last().map(|e| e.handle.hex()).unwrap_or_default()
    };
    let rec = sym(&mut s, [100.0, 100.0]);
    let jb = sym(&mut s, [300.0, 100.0]);
    let s1 = sym(&mut s, [500.0, 100.0]);
    let s2 = sym(&mut s, [506.5, 100.0]);
    let far = sym(&mut s, [900.0, 100.0]);
    // A receptacle under the switches, by the gang marker: not of their family.
    let low = sym(&mut s, [503.0, 84.0]);
    for (x, y, t) in [(108.0, 92.0, "2"), (308.0, 92.0, "4"), (495.0, 108.0, "5"), (1500.0, 100.0, "9")] {
        s.execute("text", &json!({"at": [x, y], "text": t, "height": 4.0})).unwrap();
    }
    for (y, x, text) in [
        (800.0, 1500.0, "ELECTRICAL KEYNOTES:"),
        (790.0, 1500.0, "2."),
        (790.0, 1512.0, "RUN CONDUIT BELOW THE SLAB TO THIS FLOOR BOX RECEPTACLE."),
        (778.0, 1500.0, "4."),
        (778.0, 1512.0, "PAGING SYSTEM ANTENNA IN THE CEILING HERE. PROVIDE 6\"X6\"X4\" JUNCTION BOX."),
        (766.0, 1500.0, "5."),
        (766.0, 1512.0, "SET THESE SWITCHES GANGED IN A COMMON BOX."),
        (754.0, 1500.0, "9."),
        (754.0, 1512.0, "DESK RECEPTACLE WITH USB PORTS."),
    ] {
        s.execute("text", &json!({"at": [x, y], "text": text, "height": 4.0})).unwrap();
    }
    let d = s.doc().unwrap().clone();
    let dev = |h: &str, tag: &str, kind: &str, x: f64, circuit: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: kind.into(),
        at: [x, 100.0],
        sheet: "Q-9".into(),
        level: "Level 1".into(),
        handle: h.into(),
        circuit: circuit.into(),
        ..Default::default()
    };
    let mut out = vec![
        dev(&rec, "REC", "receptacle", 100.0, "Q-1"),
        dev(&jb, "J", "junction box", 300.0, "Q-3"),
        dev(&s1, "S", "switch", 500.0, "Q-3"),
        dev(&s2, "S", "switch", 506.5, "Q-3"),
        dev(&far, "REC", "receptacle", 900.0, "Q-1"),
        dev(&low, "REC", "receptacle", 503.0, "Q-1"),
    ];
    let noted = keynoted_devices(&d, &[("Q-9".to_string(), d.clone())], &mut [&mut out[..]]);
    assert_eq!(noted.values().sum::<usize>(), 4, "{noted:?} {out:?}");
    let [r, j, a, b, f, lo] = &out[..] else { panic!() };
    assert!(lo.keynotes.is_empty() && lo.gang.is_empty(), "a gang note's devices are the nearest one's family: {lo:?}");
    assert!(r.keynotes.first().is_some_and(|k| k.starts_with("Q-9 keynote 2:")), "{r:?}");
    assert!(j.keynotes.first().is_some_and(|k| k.starts_with("Q-9 keynote 4:")), "{j:?}");
    assert!(!a.gang.is_empty() && a.gang == b.gang && a.keynotes == b.keynotes, "{a:?} {b:?}");
    assert!(f.keynotes.is_empty(), "the marker 9 reaches no device");
    assert_eq!(gang_together(&mut out, 12.0), 1);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 3000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    super::super::readers::place_devices(&mut s, &out, "test").unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let f = |h: &str, k: &str| {
        sp.tags.iter().find(|t| t.fields.get("symbol").is_some_and(|f| f.value == *h)).and_then(|t| t.fields.get(k)).map(|f| f.value.clone())
    };
    assert_eq!((f(&rec, "mount").as_deref(), f(&rec, "circuit").as_deref()), (Some("floor"), Some("Q-1")));
    assert!(f(&rec, "device_type").is_some_and(|t| t.starts_with("floor box")), "{:?}", f(&rec, "device_type"));
    assert_eq!((f(&jb, "mount").as_deref(), f(&jb, "circuit"), f(&jb, "circuit_read").as_deref()), (Some("ceiling"), None, Some("Q-3")));
    assert!(f(&jb, "correction").is_some_and(|c| c.contains("antenna box")), "{:?}", f(&jb, "correction"));
    assert_eq!(f(&s1, "gang_with"), f(&s2, "gang_with"));
    assert!(f(&s1, "gang_with").is_some());
    assert!(f(&s1, "design_at").or(f(&s2, "design_at")).is_some(), "the moved switch keeps where it was drawn");
    assert_eq!(f(&far, "keynotes"), None);
    // The elements: the floor box flush in the floor, the antenna box at the ceiling on no
    // circuit, each saying its keynote (the note the source).
    super::super::propfill::rebuild_devices(&mut s, "test").unwrap_or_else(|e| panic!("{e}"));
    let found = s.execute("bim.props.find", &json!({"kind": "device"})).unwrap_or_else(|e| panic!("{e}"));
    let got = s.execute("bim.props.get", &json!({"handles": found["handles"]})).unwrap_or_else(|e| panic!("{e}"));
    let els = got["elements"].as_array().cloned().unwrap_or_default();
    let by_note = |n: &str| els.iter().find(|e| e["props"]["keynotes"]["value"].as_str().is_some_and(|k| k.contains(n))).cloned().unwrap_or_default();
    let floor = by_note("FLOOR BOX");
    assert_eq!(floor["props"]["mount"]["value"], "floor", "{floor:#}");
    assert_eq!(floor["props"]["mount"]["source"]["kind"], "note", "{floor:#}");
    assert!(floor["props"]["mount_height"]["value"].as_f64().is_some_and(|h| h.abs() < 1e-6), "flush in the floor: {floor:#}");
    let jbox = by_note("ANTENNA");
    assert_eq!(jbox["props"]["mount"]["value"], "ceiling", "{jbox:#}");
    assert!(jbox["props"].get("circuit").is_none_or(|c| c["value"].as_str().is_none_or(str::is_empty)), "{jbox:#}");
    assert_eq!(jbox["props"]["circuit_read"]["value"], "Q-3", "{jbox:#}");
    assert!(jbox["props"]["mount_height"]["value"].as_f64().is_some_and(|h| h > 96.0), "at the ceiling (9 ft): {jbox:#}");
    let sw = by_note("GANGED");
    assert_eq!(sw["props"]["gang_with"]["source"]["kind"], "note", "{sw:#}");
}

/// The note as a sheet prints it: its heading, then each item's name and height in two
/// columns, down to the next numbered note.
#[test]
fn a_two_column_mounting_height_note_is_read_row_by_row() {
    let mut d = cadaddy_doc::Drawing::default();
    let rows: [(&str, f64, f64); 9] = [
        ("17.ELECTRICAL DEVICE MOUNTED HEIGHTS (UNO):", 34.6, 17.5),
        ("PANELBOARDS", 35.1, 17.4),
        ("6'-6\" AFF TO TOP", 36.8, 17.4),
        ("TOGGLE SWITCH", 35.1, 17.2),
        ("4'-0\" AFF TO TOP", 36.8, 17.2),
        ("RECEPTACLES", 35.1, 17.1),
        ("1'-6\" CENTERLINE", 36.8, 17.1),
        ("18.THERMOSTATS SHALL BE 5'-0\" AFF", 34.6, 16.9),
        ("TV OUTLETS 6'-0\" AFF", 35.1, 16.7),
    ];
    for (v, x, y) in rows {
        let t = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(x, y, 0.0),
            align_pt: None,
            height: 0.1,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::default(),
            valign: cadaddy_doc::VAlign::default(),
        };
        d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Text(t)).ok();
    }
    let got: Vec<(&str, f64)> = typical_mounting_heights(&[("E-1".into(), d)]).iter().map(|t| (t.kind, t.inches)).collect();
    // The next note's thermostat and what follows it are not this note's.
    assert_eq!(got, vec![("panel", 75.75), ("switch", 45.75), ("receptacle", 18.0)]);
}

/// A general note's typical mounting heights, item by item, to each one's centre; a device takes
/// the height as written when the words say what it is measured to (its top, its bottom).
#[test]
fn a_general_notes_typical_heights_are_read_item_by_item() {
    assert_eq!(typical_item("TOGGLE SWITCH 4'-0\" AFF TO TOP", "E-1").map(|t| (t.kind, t.inches)), Some(("switch", 45.75)));
    assert_eq!(typical_item("RECEPTACLES 1'-6\" CENTERLINE", "E-1").map(|t| (t.kind, t.inches)), Some(("receptacle", 18.0)));
    assert_eq!(typical_item("VOICE/DATA OUTLETS 1'-6\" CENTERLINE", "E-1").map(|t| t.kind), Some("low_voltage_outlet"));
    assert_eq!(typical_item("EMERGENCY LIGHTS 7'-6\" AFF TO BOTTOM", "E-1").map(|t| (t.kind, t.inches)), Some(("emergency light", 92.25)));
    assert_eq!(typical_item("PANELBOARDS 6'-6\" AFF TO TOP", "E-1").map(|t| (t.kind, t.given_in, t.to)), Some(("panel", 78.0, "top")));
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    let tag = |id: &str, kind: &str, mark: &str| {
        let mut t = cadaddy_walk3d::tags::ElementTag { id: id.into(), kind: kind.into(), ..Default::default() };
        t.set("type", mark, "plan");
        t
    };
    let mut noted = tag("device:b", "receptacle", "REC");
    noted.set("mount_height_in", "44", "note");
    sp.tags = vec![tag("device:a", "receptacle", "REC"), noted, tag("device:c", "switch", "S"), tag("device:d", "device", "E")];
    sp.mep.fixture_schedule = vec![cadaddy_walk3d::FixtureType { tag: "E".into(), description: "EMERGENCY LIGHT".into(), ..Default::default() }];
    let typical: Vec<TypicalHeight> = ["RECEPTACLES 1'-6\" CENTERLINE", "TOGGLE SWITCH 4'-0\" AFF TO TOP", "EMERGENCY LIGHTS 7'-6\" AFF TO BOTTOM"]
        .iter()
        .filter_map(|i| typical_item(i, "E-1"))
        .collect();
    assert_eq!(apply_typical_heights(&mut sp, &typical), 3);
    let h = |id: &str| sp.tags.iter().find(|t| t.id == id).and_then(|t| t.fields.get("mount_height_in")).map(|f| f.value.clone());
    assert_eq!(
        (h("device:a"), h("device:b"), h("device:c"), h("device:d")),
        (Some("18".into()), Some("44".into()), Some("48".into()), Some("90".into()))
    );
}

/// Q6099: an enlarged RCP sheet imported before an enlarged plan (its view titled with the
/// same room type, every later sheet a sheet's width further right) takes none of the plan's
/// devices and moves none: each room of the type gets them, the floor plan's own of a tag in a
/// room standing for that many.
#[test]
fn a_typical_rooms_ceiling_plan_sets_each_rooms_ceiling_with_its_source() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let unit = |s: &mut crate::Session, o: [f64; 2], turned: bool| {
        let p = |x: f64, y: f64| if turned { [o[0] + 144.0 - x, o[1] + 288.0 - y] } else { [o[0] + x, o[1] + y] };
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, p(ax, ay), p(bx, by));
        }
    };
    // The A-6 sheet: the unit's ceiling plan, 9'-0" in the room, 8'-0" in the bath (y < 100).
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    unit(&mut s, v, false);
    // Each in its ceiling tag (the type letter over it); a dimension string is no height.
    s.execute("text", &json!({"at": [v[0] + 70.0, v[1] + 230.0], "text": "9'-0\"", "height": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 72.0, v[1] + 236.0], "text": "D", "height": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 20.0, v[1] + 30.0], "text": "8'-0\" AFF", "height": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 22.0, v[1] + 36.0], "text": "A", "height": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 30.0, v[1] + 160.0], "text": "10' - 1\"", "height": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "UNIT RCP - DOUBLE QUEEN", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0], false);
    unit(&mut s, [10_400.0, 0.0], true);
    job.sheet_regions = vec![SheetRegion {
        number: "A-6".into(),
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
    job.sheet_spans = vec![SheetSpan { sheet: "A-6".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "DOUBLE QUEEN", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_400.0)]}));
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 2", "elevation_ft": 12.0, "height_ft": 10.0, "ceiling_ft": 8.5}]
    }))
    .unwrap();
    // The floor's spaces: each room's bath (its end with the stub at 100") and the rest.
    let mut area_at = |_: &str, q: cadaddy_geom::Vec2| -> Option<Vec<[[f64; 2]; 2]>> {
        let r = |x0: f64, y0: f64, x1: f64, y1: f64| Some(vec![[[x0, y0], [x1, y1]]]);
        match (q.x, q.y) {
            (x, y) if (10_000.0..=10_144.0).contains(&x) && y < 100.0 => r(10_000.0, 0.0, 10_144.0, 100.0),
            (x, _) if (10_000.0..=10_144.0).contains(&x) => r(10_000.0, 100.0, 10_144.0, 288.0),
            (x, y) if (10_400.0..=10_544.0).contains(&x) && y > 188.0 => r(10_400.0, 188.0, 10_544.0, 288.0),
            (x, _) if (10_400.0..=10_544.0).contains(&x) => r(10_400.0, 0.0, 10_544.0, 188.0),
            _ => None,
        }
    };
    let (areas, read) = typical_rcp_areas_on(s.doc().unwrap(), &sp, &job, &mut area_at);
    assert_eq!((read, areas.len()), (2, 4), "{areas:?}");
    for n in ["201", "202"] {
        let mine: Vec<_> = areas.iter().filter(|a| a.room.as_deref() == Some(n)).collect();
        assert_eq!(mine.len(), 1, "room {n}: its one main area {areas:?}");
        assert!((mine[0].height_ft - 9.0).abs() < 1e-9, "room {n}: {:?}", mine[0]);
        assert_eq!(mine[0].source.as_deref(), Some("9'-0\" ceiling tag on A-6 UNIT RCP - DOUBLE QUEEN"));
    }
    // The baths: 8', in no room's name (the room keeps its own height).
    let baths: Vec<_> = areas.iter().filter(|a| a.room.is_none()).collect();
    assert!(baths.len() == 2 && baths.iter().all(|a| (a.height_ft - 8.0).abs() < 1e-9), "{areas:?}");
    let turned_bath =
        baths.iter().any(|a| a.outline.iter().any(|p| p[0] >= 10_400.0 && p[1] >= 188.0 - 1e-6) && a.outline.iter().all(|p| p[1] >= 188.0 - 1e-6));
    assert!(turned_bath, "the turned room's bath is at its other end: {baths:?}");
}

/// Q6250: each ceiling light of a typical room goes where its type's ceiling plan draws it
/// (the view laid into each room by its linework, a turned room's turned), the electrical
/// plan's place kept as the design value; one already there, a wall light, one past the
/// rule's reach and one in no room of the type stay.
#[test]
fn a_typical_rooms_ceiling_lights_go_where_its_ceiling_plan_draws_them() {
    use cadaddy_doc::props::{self, Prop, Source};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let unit = |s: &mut crate::Session, o: [f64; 2], turned: bool| {
        let p = |x: f64, y: f64| if turned { [o[0] + 144.0 - x, o[1] + 288.0 - y] } else { [o[0] + x, o[1] + y] };
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, p(ax, ay), p(bx, by));
        }
    };
    // The A-6 sheet: the unit's ceiling plan with a 6" downlight and a 15" flush mount.
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    unit(&mut s, v, false);
    s.execute("circle", &json!({"center": [v[0] + 40.0, v[1] + 150.0], "radius": 3.0})).unwrap();
    s.execute("circle", &json!({"center": [v[0] + 100.0, v[1] + 240.0], "radius": 7.5})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "UNIT RCP - STUDIO", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0], false);
    unit(&mut s, [10_400.0, 0.0], true);
    job.sheet_regions = vec![SheetRegion {
        number: "A-6".into(),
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
    job.sheet_spans = vec![SheetSpan { sheet: "A-6".into(), lo, hi }];
    let room =
        |n: &str, x: f64| json!({"name": "STUDIO", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_400.0)]}));
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1,
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 2", "elevation_ft": 12.0, "height_ft": 10.0, "ceiling_ft": 8.5}]
    }))
    .unwrap();
    // The built luminaires, as the electrical plan placed them (4" boxes at the ceiling).
    let lum = |s: &mut crate::Session, at: [f64; 2], mounting: &str| -> cadaddy_doc::Handle {
        let d = s.doc_mut().unwrap();
        let mut ps = props::Props::default();
        ps.set("kind", Prop::new("luminaire", Source::computed()));
        ps.set("mounting", Prop::new(mounting, Source::computed()));
        ps.set("location", Prop::new(format!("{:.2}, {:.2}, {:.2}", at[0] / 12.0, at[1] / 12.0, 12.0 + 98.0 / 12.0), Source::computed()));
        let x = props::write(&super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "Level 2", cadaddy_doc::Handle(0)), &ps);
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(
            &mut m,
            cadaddy_geom::Vec2::new(at[0] - 2.0, at[1]),
            cadaddy_geom::Vec2::new(at[0] + 2.0, at[1]),
            4.0,
            242.0,
            246.0,
        );
        d.add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap()
    };
    let a = lum(&mut s, [10_052.0, 170.0], "ceiling"); // 23" off 201's downlight
    let b = lum(&mut s, [10_100.0, 241.0], "ceiling"); // at 201's flush mount
    let w = lum(&mut s, [10_040.0, 152.0], "wall"); // a wall light by the downlight
    let c = lum(&mut s, [10_480.0, 120.0], "ceiling"); // 30" off 202's (turned) downlight
    let far = lum(&mut s, [10_444.0, 150.0], "ceiling"); // 8.5' from 202's flush mount
    let out = lum(&mut s, [10_300.0, 100.0], "ceiling"); // in no room of the type
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let centre = |s: &crate::Session, h: cadaddy_doc::Handle| -> [f64; 2] {
        let d = s.doc().unwrap();
        let (bx, _, _) = super::super::propfill::extent(d, d.model.get(h).unwrap()).unwrap();
        [(bx.center().x * 100.0).round() / 100.0, (bx.center().y * 100.0).round() / 100.0]
    };
    let before: Vec<[f64; 2]> = [b, w, far, out].iter().map(|h| centre(&s, *h)).collect();
    let r = rcp_light_step(&mut s, &job).unwrap();
    assert_eq!((r["lights"].clone(), r["moved"].clone(), r["at_their_rcp_spot"].clone()), (json!(4), json!(2), json!(1)), "{r}");
    let near = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) <= 0.25;
    assert!(near(centre(&s, a), [10_040.0, 150.0]), "201's downlight where its ceiling plan draws it: {:?}", centre(&s, a));
    assert!(near(centre(&s, c), [10_504.0, 138.0]), "202 is turned: its downlight turned with it: {:?}", centre(&s, c));
    assert_eq!([b, w, far, out].iter().map(|h| centre(&s, *h)).collect::<Vec<_>>(), before, "the others stay");
    // The electrical plan's place kept beside the installed one, with the reason and the rule.
    let d = s.doc().unwrap();
    let ps = props::read(&d.model.get(a).unwrap().common.xdata);
    let at: Vec<f64> = ps.get("location").map(Prop::text).unwrap_or_default().split(',').filter_map(|v| v.trim().parse().ok()).collect();
    assert!(at.len() == 3 && (at[0] - 836.67).abs() < 0.03 && (at[1] - 12.5).abs() < 0.03 && (at[2] - 20.17).abs() < 1e-9, "{ps:?}");
    assert_eq!(ps.get("design:location").map(Prop::text).as_deref(), Some("837.67, 14.17, 20.17"), "{ps:?}");
    let why = ps.get("correction:location").map(Prop::text).unwrap_or_default();
    assert!(why.starts_with("E-RCP-LIGHT") && why.contains("A-6 UNIT RCP - STUDIO"), "{why}");
}

/// Q6250: the turn of a typical ceiling plan a room takes.
#[test]
fn a_rooms_ceiling_plan_turn_is_the_one_its_lights_and_luminaires_agree_with() {
    use cadaddy_geom::Vec2;
    let p = Vec2::new;
    // Turn 2 lays both lights in the room, turn 0 only one: turn 2, though the linework
    // prefers 0 and turn 0's light is right by a luminaire.
    let lights = [(0, p(10.0, 10.0)), (2, p(50.0, 50.0)), (2, p(90.0, 20.0))];
    assert_eq!(pick_rcp_turn(&lights, &[p(10.0, 11.0)], 36.0, Some(0)), Some(2));
    // Both lay both lights inside: the luminaires agree with more of turn 2's.
    let lights = [(0, p(10.0, 10.0)), (0, p(200.0, 10.0)), (2, p(50.0, 50.0)), (2, p(90.0, 20.0))];
    assert_eq!(pick_rcp_turn(&lights, &[p(52.0, 50.0), p(91.0, 22.0), p(11.0, 10.0)], 36.0, Some(0)), Some(2));
    // As many agree either way: the linework's turn, though turn 2's are nearer.
    assert_eq!(pick_rcp_turn(&lights, &[p(30.0, 10.0), p(51.0, 50.0)], 36.0, Some(0)), Some(0));
    // No linework preference: the nearer.
    assert_eq!(pick_rcp_turn(&lights, &[p(30.0, 10.0), p(51.0, 50.0)], 36.0, None), Some(2));
    assert_eq!(pick_rcp_turn(&[], &[], 36.0, Some(0)), None);
}

/// Q6250: a ceiling plan whose linework reads the same turned half round (a plain room) is
/// laid into a turned room the way the luminaires the plans put there agree with.
#[test]
fn a_symmetric_ceiling_plan_is_turned_the_way_the_rooms_luminaires_are() {
    use cadaddy_doc::props::{self, Prop, Source};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // A 12' x 24' room with a line every 4' across: the same turned or mirrored.
    let unit = |s: &mut crate::Session, o: [f64; 2]| {
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        for ((ax, ay), (bx, by)) in segs {
            line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
        }
    };
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    unit(&mut s, v);
    s.execute("circle", &json!({"center": [v[0] + 40.0, v[1] + 150.0], "radius": 3.0})).unwrap();
    s.execute("circle", &json!({"center": [v[0] + 100.0, v[1] + 240.0], "radius": 3.0})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "UNIT RCP - STUDIO", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    unit(&mut s, [10_400.0, 0.0]);
    job.sheet_regions = vec![SheetRegion {
        number: "A-6".into(),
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
    job.sheet_spans = vec![SheetSpan { sheet: "A-6".into(), lo, hi }];
    let room =
        |n: &str, x: f64| json!({"name": "STUDIO", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    // The rooms stage traced 201 without its north-east corner; the built room has it.
    let r201 = json!({"name": "STUDIO", "number": "201", "level": "Level 2", "outline": [[10_000, 0], [10_144, 0], [10_144, 144], [10_072, 144], [10_072, 288], [10_000, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [r201, room("202", 10_400.0)]}));
    }
    {
        let v3 = |x: f64, y: f64| cadaddy_geom::Vec3::new(x, y, 144.0);
        let m = cadaddy_doc::Mesh {
            vertices: vec![v3(10_000.0, 0.0), v3(10_144.0, 0.0), v3(10_144.0, 288.0), v3(10_000.0, 288.0)],
            faces: vec![cadaddy_doc::MeshFace { v: vec![0, 1, 2], hidden: 0 }, cadaddy_doc::MeshFace { v: vec![0, 2, 3], hidden: 0 }],
            kind: cadaddy_doc::MeshKind::Polyface,
        };
        let t = |v: &str| cadaddy_doc::RawTag { code: 1000, value: v.into() };
        let x = vec![
            cadaddy_doc::RawTag { code: 1001, value: super::super::wallgen::APP.into() },
            t("room"),
            t("Level 2"),
            t("0"),
            t("number:201"),
            t("ceiling_ft:8.50"),
        ];
        s.doc_mut().unwrap().add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap();
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1, "units_per_foot": 12.0,
        "levels": [{"name": "Level 2", "elevation_ft": 12.0, "height_ft": 10.0, "ceiling_ft": 8.5}]
    }))
    .unwrap();
    let lum = |s: &mut crate::Session, at: [f64; 2], room: &str| -> cadaddy_doc::Handle {
        let d = s.doc_mut().unwrap();
        let mut ps = props::Props::default();
        if !room.is_empty() {
            ps.set("room", Prop::new(room, Source::computed()));
        }
        ps.set("kind", Prop::new("luminaire", Source::computed()));
        ps.set("mounting", Prop::new("ceiling", Source::computed()));
        ps.set("location", Prop::new(format!("{:.2}, {:.2}, 20.17", at[0] / 12.0, at[1] / 12.0), Source::computed()));
        let x = props::write(&super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "Level 2", cadaddy_doc::Handle(0)), &ps);
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(
            &mut m,
            cadaddy_geom::Vec2::new(at[0] - 2.0, at[1]),
            cadaddy_geom::Vec2::new(at[0] + 2.0, at[1]),
            4.0,
            242.0,
            246.0,
        );
        d.add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap()
    };
    // Room 202's plan is the unit turned half round: its lights 10" from where it puts them.
    let a = lum(&mut s, [10_498.0, 130.0], "");
    let b = lum(&mut s, [10_450.0, 56.0], "");
    // 201's flush mount is in the corner its stage outline lost; its luminaire, by it, is 201's.
    let c = lum(&mut s, [10_104.0, 230.0], "201");
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let r = rcp_light_step(&mut s, &job).unwrap();
    assert_eq!(r["moved"], json!(3), "{r}");
    let centre = |s: &crate::Session, h: cadaddy_doc::Handle| -> [f64; 2] {
        let d = s.doc().unwrap();
        let (bx, _, _) = super::super::propfill::extent(d, d.model.get(h).unwrap()).unwrap();
        [bx.center().x, bx.center().y]
    };
    let near = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) <= 0.25;
    assert!(near(centre(&s, a), [10_504.0, 138.0]), "{:?}", centre(&s, a));
    assert!(near(centre(&s, b), [10_444.0, 48.0]), "{:?}", centre(&s, b));
    assert!(near(centre(&s, c), [10_100.0, 240.0]), "{:?}", centre(&s, c));
}

#[test]
fn a_typical_rooms_elevations_measure_its_ceiling() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // A-8 (its plans at 3/8"): "DOUBLE QUEEN - BED WALL" at 1/2", so a third bigger: the wall
    // 12' wide, its floor line and its ceiling line 7'-10" over it run out to their markers.
    let z = 4.0 / 3.0;
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    for (a, b) in [
        ((0.0, 0.0), (144.0, 0.0)),
        ((144.0, 0.0), (144.0, 94.0)),
        ((144.0, 94.0), (0.0, 94.0)),
        ((0.0, 94.0), (0.0, 0.0)),
        ((144.0, 0.0), (180.0, 0.0)),
        ((144.0, 94.0), (180.0, 94.0)),
        ((20.0, 30.0), (60.0, 30.0)),
    ] {
        line(&mut s, [v[0] + z * a.0, v[1] + z * a.1], [v[0] + z * b.0, v[1] + z * b.1]);
    }
    let label = |s: &mut crate::Session, x: f64, y: f64, t: &str| {
        s.execute("text", &json!({"at": [v[0] + z * x, v[1] + z * y], "text": t, "height": 3.0})).unwrap();
    };
    label(&mut s, 150.0, 96.0, "B.O. CEILING");
    label(&mut s, 150.0, 91.0, "RE: PLANS");
    label(&mut s, 150.0, 2.0, "F.F.");
    label(&mut s, 150.0, -3.0, "VARIES");
    let p = [x0 + 1000.0, 300.0];
    for (a, b) in [
        ((0.0, 0.0), (144.0, 0.0)),
        ((144.0, 0.0), (144.0, 288.0)),
        ((144.0, 288.0), (0.0, 288.0)),
        ((0.0, 288.0), (0.0, 0.0)),
        ((0.0, 100.0), (60.0, 100.0)),
    ] {
        line(&mut s, [p[0] + a.0, p[1] + a.1], [p[0] + b.0, p[1] + b.1]);
    }
    // Its title wrapped: only its second line reads as the title.
    s.execute("text", &json!({"at": [p[0], p[1] - 19.0], "text": "DOUBLE QUEEN", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [p[0], p[1] - 28.0], "text": "SCALE: 3/8\" = 1'-0\"", "height": 4.6})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "DOUBLE QUEEN - BED WALL", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/2\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "A-8".into(),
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
    job.sheet_spans = vec![SheetSpan { sheet: "A-8".into(), lo, hi }];
    // The set's classification read one of the elevations' scales: the sheet's plan says 3/8".
    job.sheets = Some(json!({"sheets": [{"number": "A-8", "discipline": "A", "type": "enlarged_plan", "scale": "1/2\" = 1'-0\""}]}));
    let room = |n: &str, x: f64| json!({"name": "DOUBLE QUEEN", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_400.0)]}));
    }
    let m = typical_elevation_heights(s.doc().unwrap(), &job);
    assert_eq!(m.len(), 1, "{m:?}");
    let (words, ft, source) = &m[0];
    assert_eq!(*words, type_words("DOUBLE QUEEN", None));
    assert!((ft - 94.0 / 12.0).abs() < 1e-9, "{m:?}");
    assert_eq!(source, "7'-10\" measured on A-8 DOUBLE QUEEN - BED WALL (F.F. to B.O. CEILING)");
}

#[test]
fn the_typical_rooms_become_unit_types_with_their_views_and_each_rooms_hand() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // The unit's linework at `o`: as drawn, turned half round, or mirrored (east to west).
    let unit = |s: &mut crate::Session, o: [f64; 2], how: u8| {
        let p = |x: f64, y: f64| match how {
            1 => [o[0] + 144.0 - x, o[1] + 288.0 - y],
            2 => [o[0] + 144.0 - x, o[1] + y],
            3 => [o[0] + x, o[1] + 288.0 - y],
            _ => [o[0] + x, o[1] + y],
        };
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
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
    unit(&mut s, v, 0);
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "UNIT PLAN - DOUBLE QUEEN", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let e = [x0 + 1000.0, 300.0];
    for (a, b) in [((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 94.0)), ((144.0, 94.0), (0.0, 94.0)), ((0.0, 94.0), (0.0, 0.0))] {
        line(&mut s, [e[0] + a.0, e[1] + a.1], [e[0] + b.0, e[1] + b.1]);
    }
    s.execute("text", &json!({"at": [e[0], e[1] - 19.0], "text": "DOUBLE QUEEN - BED WALL", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [e[0], e[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0], 0);
    unit(&mut s, [10_400.0, 0.0], 1);
    unit(&mut s, [10_800.0, 0.0], 2);
    unit(&mut s, [11_600.0, 0.0], 3);
    job.sheet_regions = vec![SheetRegion {
        number: "A-8".into(),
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
    job.sheet_spans = vec![SheetSpan { sheet: "A-8".into(), lo, hi }];
    let room = |n: &str, x: f64, name: &str| json!({"name": name, "number": n, "level": "2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(
            json!({"rooms": [room("201", 10_000.0, "DOUBLE QUEEN"), room("202", 10_400.0, "DOUBLE QUEEN"), room("203", 10_800.0, "DOUBLE QUEEN"), room("200", 11_200.0, "CORRIDOR"), room("204", 11_600.0, "DOUBLE QUEEN")]}),
        );
    }
    let (types, instances) = job_unit_types(s.doc().unwrap(), &job);
    assert_eq!(types.len(), 1, "{types:?}");
    let views: Vec<&str> = types[0]["views"].as_array().unwrap().iter().filter_map(|v| v["title"].as_str()).collect();
    assert!(views.contains(&"UNIT PLAN - DOUBLE QUEEN") && views.contains(&"DOUBLE QUEEN - BED WALL"), "{views:?}");
    let of = |n: &str| instances.iter().find(|i| i["number"] == n).unwrap().clone();
    assert_eq!((of("201")["hand"].clone(), of("201")["fit"]["rotation_deg"].clone()), (json!("normal"), json!(0.0)), "{instances:?}");
    assert_eq!((of("202")["hand"].clone(), of("202")["fit"]["rotation_deg"].clone()), (json!("normal"), json!(180.0)), "{instances:?}");
    assert_eq!(of("203")["hand"], json!("mirrored"), "{instances:?}");
    // Flipped top to bottom (the hotel's 101 and 427): mirrored and turned half round, not
    // only turned.
    assert_eq!((of("204")["hand"].clone(), of("204")["fit"]["rotation_deg"].clone()), (json!("mirrored"), json!(180.0)), "{instances:?}");
    assert!(instances.iter().all(|i| i["type"] == types[0]["id"]), "no corridor unit: {instances:?}");
}

/// Q6705: a walk-in cooler takes no plumbing fixture set from the other rooms of its name
/// (none is set in a refrigerated room); rooms of a unit type still do.
#[test]
fn no_fixture_set_goes_into_a_walk_in_cooler() {
    let fixture = |tag: &str, level: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        level: level.into(),
        sheet: "P-201".into(),
        kind: "plumbing fixture".into(),
        handle: format!("{tag}{level}"),
        ..Default::default()
    };
    let placed = vec![fixture("WC-1", "Level 4", [30_020.0, 40.0]), fixture("SK-1", "Level 4", [30_100.0, 200.0])];
    let (s, job) = stacked_floors();
    let (units, _) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &[], &BTreeMap::new());
    assert!(!units.is_empty(), "the unit type's rooms take the set");
    let (s, mut job) = stacked_floors();
    if let Some(st) = job.stage_mut(StageName::Rooms)
        && let Some(rooms) = st.result.as_mut().and_then(|r| r.get_mut("rooms")).and_then(Value::as_array_mut)
    {
        for r in rooms {
            r["name"] = json!("WALK-IN COOLER");
        }
    }
    let (copies, report) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &[], &BTreeMap::new());
    assert!(copies.is_empty(), "{copies:?} {report:?}");
    assert!(no_fixture_room("WALK-IN COOLER") && no_fixture_room("Walk-In") && no_fixture_room("FREEZER 2"));
    assert!(!no_fixture_room("KING WALK-IN SHOWER") && !no_fixture_room("RESTROOM") && !no_fixture_room("TWIN SUITE"));
}

#[test]
fn a_typical_rooms_height_notes_go_to_its_devices_in_every_room() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // The unit's linework (12' x 24', a cross wall every 4', a stub that tells its ends apart),
    // at `o`, turned half round with `turned`.
    let unit = |s: &mut crate::Session, o: [f64; 2], turned: bool| {
        let p = |x: f64, y: f64| if turned { [o[0] + 144.0 - x, o[1] + 288.0 - y] } else { [o[0] + x, o[1] + y] };
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, p(ax, ay), p(bx, by));
        }
    };
    // The E-6 sheet: its border, the view, a receptacle's circle with "44\" AFF" beside it, a
    // switch's circle with a leader from "SHELF 65\" AFF".
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    unit(&mut s, v, false);
    s.execute("circle", &json!({"center": [v[0] + 20.0, v[1] + 20.0], "radius": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 27.0, v[1] + 18.0], "text": "44\" AFF", "height": 4.0})).unwrap();
    s.execute("circle", &json!({"center": [v[0] + 130.0, v[1] + 120.0], "radius": 4.0})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 40.0, v[1] + 150.0], "text": "SHELF 65\" AFF", "height": 4.0})).unwrap();
    line(&mut s, [v[0] + 86.0, v[1] + 152.0], [v[0] + 130.0, v[1] + 124.0]);
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": "ENLARGED DOUBLE QUEEN", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    // The floor: room 201 as drawn, room 202 across the corridor (turned half round).
    unit(&mut s, [10_000.0, 0.0], false);
    unit(&mut s, [10_400.0, 0.0], true);
    job.sheet_regions = vec![SheetRegion {
        number: "E-6".into(),
        level: "T".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-6".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "DOUBLE QUEEN", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_400.0)]}));
    }
    let device = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: "E-6".into(),
        level: "T".into(),
        ..Default::default()
    };
    let read = [device("A", [v[0] + 20.0, v[1] + 20.0]), device("S", [v[0] + 130.0, v[1] + 120.0]), device("A", [v[0] + 120.0, v[1] + 270.0])];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    assert_eq!(stamped.len(), 6, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!((heights.notes, heights.set, heights.moved), (2, 4, 0), "{stamped:?}");
    for room in ["201", "202"] {
        let h = |tag: &str| -> Vec<Option<f64>> { stamped.iter().filter(|d| d.room == room && d.tag == tag).map(|d| d.aff_in).collect() };
        assert_eq!(h("S"), [Some(65.0)], "room {room}: {stamped:?}");
        let mut a = h("A");
        a.sort_by(|x, y| x.unwrap_or(0.0).total_cmp(&y.unwrap_or(0.0)));
        assert_eq!(a, [None, Some(44.0)], "room {room}: the other receptacle has no note");
    }
}

#[test]
fn an_electrical_plan_that_sends_locations_and_heights_to_the_architecture_takes_the_architectures_symbols() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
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
    let sheet = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The electrical sheet: the unit with a receptacle by the west wall (its own "18\" AFF"
    // by it) and a switch by the east wall, and a general note sending locations and heights
    // to the architecture's drawings.
    let (xe, xa) = (4234.0, 7000.0);
    let lo_e = s.doc().unwrap().handseed;
    sheet(&mut s, xe);
    let v = [xe + 300.0, 200.0];
    unit(&mut s, v);
    s.execute("circle", &json!({"center": [v[0] + 8.0, v[1] + 20.0], "radius": 4.0})).unwrap();
    text(&mut s, [v[0] + 15.0, v[1] + 18.0], "18\" AFF", 4.0);
    text(&mut s, [v[0], v[1] - 19.0], "ENLARGED TWIN SUITE", 7.4);
    text(&mut s, [v[0], v[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    text(&mut s, [xe + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xe + 1200.0, 880.0], "1. SEE ARCHITECTURAL PLANS FOR DEVICE LOCATIONS AND", 4.0);
    text(&mut s, [xe + 1205.0, 872.0], "MOUNTING HEIGHTS.", 4.0);
    let hi_e = s.doc().unwrap().handseed;
    // The architecture's enlarged plan of the unit: the receptacle 40 in further north on its
    // wall ("44\" AFF"), the switch 20 in further north on its wall ("38\" AFF"), and a noted
    // symbol on the south wall nearer the receptacle than its own symbol is (another wall's).
    let lo_a = s.doc().unwrap().handseed;
    sheet(&mut s, xa);
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    for (c, note, at) in
        [([8.0, 60.0], "44\" AFF", [15.0, 58.0]), ([136.0, 150.0], "38\" AFF", [112.0, 148.0]), ([40.0, 8.0], "60\" AFF", [48.0, 10.0])]
    {
        s.execute("circle", &json!({"center": [w[0] + c[0], w[1] + c[1]], "radius": 4.0})).unwrap();
        text(&mut s, [w[0] + at[0], w[1] + at[1]], note, 4.0);
    }
    // A microwave's receptacle symbol right by the switch, its note a label line over the
    // height with the leader from the label (a tick by the label, then down to the symbol):
    // an appliance's height, never the switch's.
    s.execute("circle", &json!({"center": [w[0] + 136.0, w[1] + 125.0], "radius": 4.0})).unwrap();
    text(&mut s, [w[0] + 60.0, w[1] + 140.0], "MICROWAVE", 4.0);
    text(&mut s, [w[0] + 60.0, w[1] + 133.6], "65\" AFF", 4.0);
    s.execute("pline", &json!({"vertices": [[w[0] + 132.0, w[1] + 125.0], [w[0] + 52.0, w[1] + 142.0], [w[0] + 59.6, w[1] + 142.0]]})).unwrap();
    // A reading of strokes as a giant "44\" AFF" by the north wall: no note.
    text(&mut s, [w[0] + 70.0, w[1] + 270.0], "44\" AFF", 40.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT PLAN - TWIN SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    // Its interior elevation of the east wall (seen from inside: the north end at its left):
    // the faceplates of the switch and of the microwave's receptacle, and the wall luminaire's
    // bar 60 in up, 88 in from the north end, its tag's leader on it.
    let el = [xa + 1000.0, 200.0];
    for (a, b) in [
        ((0.0, 0.0), (288.0, 0.0)),
        ((288.0, 0.0), (288.0, 96.0)),
        ((288.0, 96.0), (0.0, 96.0)),
        ((0.0, 96.0), (0.0, 0.0)),
        ((20.0, 30.0), (60.0, 30.0)),
    ] {
        line(&mut s, [el[0] + a.0, el[1] + a.1], [el[0] + b.0, el[1] + b.1]);
    }
    s.execute("circle", &json!({"center": [el[0] - 12.0, el[1]], "radius": 3.0})).unwrap();
    text(&mut s, [el[0] - 20.0, el[1] + 4.0], "F.F.", 2.5);
    let boxed = |s: &mut crate::Session, c: [f64; 2], w: f64, h: f64| {
        let (x0, y0, x1, y1) = (c[0] - w / 2.0, c[1] - h / 2.0, c[0] + w / 2.0, c[1] + h / 2.0);
        s.execute("pline", &json!({"vertices": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], "closed": true})).unwrap();
    };
    boxed(&mut s, [el[0] + 138.0, el[1] + 38.0], 2.75, 4.5);
    boxed(&mut s, [el[0] + 163.0, el[1] + 65.0], 2.75, 4.5);
    boxed(&mut s, [el[0] + 88.0, el[1] + 60.0], 30.0, 2.0);
    text(&mut s, [el[0] + 120.0, el[1] + 80.0], "X-1", 2.5);
    line(&mut s, [el[0] + 119.0, el[1] + 80.5], [el[0] + 103.5, el[1] + 60.5]);
    text(&mut s, [el[0], el[1] - 19.0], "TWIN SUITE - EAST WALL", 7.4);
    text(&mut s, [el[0], el[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi_a = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    let region = |number: &str, discipline: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: discipline.into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    // The electrical sheet first: its own note must not win.
    job.sheet_regions = vec![region("E-41", "E", xe), region("A-77", "A", xa)];
    job.sheet_spans = vec![SheetSpan { sheet: "E-41".into(), lo: lo_e, hi: hi_e }, SheetSpan { sheet: "A-77".into(), lo: lo_a, hi: hi_a }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 20_000.0)]}));
    }
    // (A second room of the type, not drawn on the floor: no fit there, nothing stamped.)
    let device = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: "E-41".into(),
        level: "T".into(),
        ..Default::default()
    };
    // (And a data outlet the notes don't speak of, by the north wall, and a wall luminaire by
    // the east wall.)
    let mut sconce = device("F1", [v[0] + 140.0, v[1] + 205.0]);
    sconce.kind = "wall luminaire".into();
    let read = [device("A", [v[0] + 8.0, v[1] + 20.0]), device("S", [v[0] + 136.0, v[1] + 130.0]), device("D", [v[0] + 72.0, v[1] + 280.0]), sconce];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    stamped.retain(|d| d.room == "201");
    assert_eq!(stamped.len(), 4, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!(heights.deferring_sheets, ["E-41"], "{heights:?}");
    let get = |tag: &str| stamped.iter().find(|d| d.tag == tag).unwrap_or_else(|| panic!("{tag}: {stamped:?}"));
    // The receptacle: the architecture's 44 in (not its own sheet's 18 in), at the
    // architecture's symbol, its electrical spot kept.
    let a = get("A");
    assert_eq!(a.aff_in, Some(44.0), "{a:?}");
    assert!(a.aff_note.contains("A-77") && a.aff_note.contains("SEE ARCHITECTURAL PLANS"), "{a:?}");
    assert!((a.at[0] - 10_008.0).abs() < 4.0 && (a.at[1] - 60.0).abs() < 4.0, "{a:?}");
    // (Its electrical spot where its own view, laid on the room's lines, draws it: Q6834.)
    assert!(a.located.contains("A-77") && a.located.contains("ft away at [834.00, 1.67] ft"), "{a:?}");
    // The switch: 38 in at its symbol; the south wall's note has no device on its wall.
    let sw = get("S");
    assert_eq!(sw.aff_in, Some(38.0), "{sw:?}");
    assert!((sw.at[0] - 10_136.0).abs() < 4.0 && (sw.at[1] - 150.0).abs() < 4.0, "{sw:?}");
    assert_eq!(get("D").aff_in, None, "{stamped:?}");
    // The wall luminaire: the height its bar is drawn at on the east wall's elevation.
    let f1 = get("F1");
    assert_eq!(f1.aff_in, Some(60.0), "{f1:?} {heights:?}");
    assert!(f1.aff_note.contains("A-77 TWIN SUITE - EAST WALL"), "{f1:?}");
    assert_eq!((heights.elevations, heights.from_elevations), (1, 1), "{heights:?}");
    assert!(get("D").located.is_empty(), "{stamped:?}");
    assert_eq!((heights.from_architecture, heights.moved), (2, 2), "{heights:?}");
}

/// Q6675: devices the electrical plan draws apart (27 in: beyond the gang reach) that the
/// governing architectural plan letters as one gang under one height note (`S-S` under
/// `48" AFF`, no round symbol) all take that note's height, the architecture's spot (side by side
/// along their wall, the box's per-gang width apart, in the order drawn) and one gang key, which
/// goes into the model; a lone mark, or lettering nearer another note, gangs nothing.
#[test]
fn devices_one_architectural_note_letters_as_one_gang_take_its_height_spot_and_one_gang_key() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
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
    let sheet = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The electrical sheet: the unit, and a general note sending locations and heights to the
    // architecture's drawings.
    let (xe, xa) = (4234.0, 7000.0);
    let lo_e = s.doc().unwrap().handseed;
    sheet(&mut s, xe);
    let v = [xe + 300.0, 200.0];
    unit(&mut s, v);
    s.execute("circle", &json!({"center": [v[0] + 8.0, v[1] + 20.0], "radius": 4.0})).unwrap();
    text(&mut s, [v[0] + 15.0, v[1] + 18.0], "18\" AFF", 4.0);
    text(&mut s, [v[0], v[1] - 19.0], "ENLARGED TWIN SUITE", 7.4);
    text(&mut s, [v[0], v[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    text(&mut s, [xe + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xe + 1200.0, 880.0], "1. SEE ARCHITECTURAL PLANS FOR DEVICE LOCATIONS AND", 4.0);
    text(&mut s, [xe + 1205.0, 872.0], "MOUNTING HEIGHTS.", 4.0);
    let hi_e = s.doc().unwrap().handseed;
    // The architecture's enlarged plan: `S-S` lettered under one `48" AFF` by the east wall
    // between the two switches; a lone `S` under a `44" AFF` by the west wall; and an `S-S`
    // lettered nearer a `40" AFF` by the north stub than the `30" AFF` over it.
    let lo_a = s.doc().unwrap().handseed;
    sheet(&mut s, xa);
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    text(&mut s, [w[0] + 112.0, w[1] + 168.0], "48\" AFF", 4.0);
    text(&mut s, [w[0] + 120.0, w[1] + 161.0], "S-S", 4.0);
    text(&mut s, [w[0] + 10.0, w[1] + 68.0], "44\" AFF", 4.0);
    text(&mut s, [w[0] + 14.0, w[1] + 61.0], "S", 4.0);
    text(&mut s, [w[0] + 104.0, w[1] + 236.0], "30\" AFF", 4.0);
    text(&mut s, [w[0] + 106.0, w[1] + 222.0], "S-S", 4.0);
    text(&mut s, [w[0] + 104.0, w[1] + 217.0], "40\" AFF", 4.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT PLAN - TWIN SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi_a = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    let region = |number: &str, discipline: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: discipline.into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("E-41", "E", xe), region("A-77", "A", xa)];
    job.sheet_spans = vec![SheetSpan { sheet: "E-41".into(), lo: lo_e, hi: hi_e }, SheetSpan { sheet: "A-77".into(), lo: lo_a, hi: hi_a }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        // (A second room of the type, not drawn on the floor: no fit there, nothing stamped.)
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 20_000.0)]}));
    }
    let device = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: "switch".into(),
        at,
        sheet: "E-41".into(),
        level: "T".into(),
        ..Default::default()
    };
    // The electrical plan's switches: a three-way and a dimmer 27 in apart on the east wall, one
    // switch by the west wall, and two by the north stub.
    let mut rec = device("A", [v[0] + 8.0, v[1] + 20.0]);
    rec.kind = "receptacle".into();
    let read = [
        rec,
        device("S3", [v[0] + 136.0, v[1] + 150.0]),
        device("SD", [v[0] + 136.0, v[1] + 177.0]),
        device("S", [v[0] + 8.0, v[1] + 60.0]),
        device("SA", [v[0] + 120.0, v[1] + 216.0]),
        device("SB", [v[0] + 132.0, v[1] + 216.0]),
    ];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    stamped.retain(|d| d.room == "201");
    assert_eq!(stamped.len(), 6, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!(heights.deferring_sheets, ["E-41"], "{heights:?}");
    let get = |tag: &str| stamped.iter().find(|d| d.tag == tag).unwrap_or_else(|| panic!("{tag}: {stamped:?}"));
    // The three-way and the dimmer: one gang under the 48 in note.
    let (s3, sd) = (get("S3"), get("SD"));
    for d in [s3, sd] {
        assert_eq!(d.aff_in, Some(48.0), "{d:?}");
        assert!(d.aff_note.contains("A-77") && d.aff_note.contains("gang of 2"), "{d:?}");
        assert!(d.located.contains("A-77") && d.located.contains("gang of 2"), "{d:?}");
    }
    assert!(!s3.gang.is_empty() && s3.gang == sd.gang, "{s3:?} {sd:?}");
    // Side by side along the east wall at the lettering (about x 125, y 163 on the sheet), the
    // per-gang width apart, the three-way south of the dimmer as drawn.
    let step = super::super::walllayout::box_per_gang_in();
    assert!((s3.at[0] - sd.at[0]).abs() < 1e-6 && (s3.at[0] - 10_125.0).abs() < 3.0, "{s3:?} {sd:?}");
    assert!((sd.at[1] - s3.at[1] - step).abs() < 1e-6, "{s3:?} {sd:?}");
    assert!(((s3.at[1] + sd.at[1]) / 2.0 - 163.0).abs() < 3.0, "{s3:?} {sd:?}");
    // A lone mark: its note, no gang.
    let lone = get("S");
    assert_eq!(lone.aff_in, Some(44.0), "{lone:?}");
    assert!(lone.gang.is_empty(), "{lone:?}");
    // The lettering nearer the 40 in note is its gang, not the 30 in note's.
    let (sa, sb) = (get("SA"), get("SB"));
    assert_eq!((sa.aff_in, sb.aff_in), (Some(40.0), Some(40.0)), "{sa:?} {sb:?}");
    assert!(!sa.gang.is_empty() && sa.gang == sb.gang && sa.gang != s3.gang, "{sa:?} {sb:?}");
    assert_eq!(heights.lettered_gangs, 2, "{heights:?}");
    // Already side by side: the keynote gang step leaves them.
    assert_eq!(gang_together(&mut stamped, 12.0), 0);
    // Into the model: one gang key, from the plan.
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [9000, -100, 12000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    for d in stamped.iter_mut() {
        d.level = "Level 2".into();
    }
    super::super::readers::place_devices(&mut s, &stamped, "test").unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let keys: Vec<&str> = sp.tags.iter().filter_map(|t| t.fields.get("gang_with").filter(|f| f.source == "plan").map(|f| f.value.as_str())).collect();
    assert_eq!(keys.len(), 4, "{keys:?}");
    assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), 2, "{keys:?}");
    // The elements carry it, the plan its source: the gang steps see one key.
    super::super::propfill::rebuild_devices(&mut s, "test").unwrap_or_else(|e| panic!("{e}"));
    let found = s.execute("bim.props.find", &json!({"kind": "device"})).unwrap_or_else(|e| panic!("{e}"));
    let got = s.execute("bim.props.get", &json!({"handles": found["handles"]})).unwrap_or_else(|e| panic!("{e}"));
    let els = got["elements"].as_array().cloned().unwrap_or_default();
    let key_of =
        |mark: &str| els.iter().find(|e| e["props"]["type_mark"]["value"] == mark).map(|e| e["props"]["gang_with"].clone()).unwrap_or_default();
    let (k3, kd) = (key_of("S3"), key_of("SD"));
    assert!(k3["value"].as_str().is_some_and(|k| k.contains("gang of 2")) && k3["value"] == kd["value"], "{k3:#} {kd:#}");
    assert_eq!(k3["source"]["kind"], "print", "{k3:#}");
}

#[test]
fn a_plans_lettering_of_several_switch_marks_is_one_gang() {
    assert_eq!(gang_marks("S-S"), Some((2, "switch")));
    assert_eq!(gang_marks("$$"), Some((2, "switch")));
    assert_eq!(gang_marks("$ $ $"), Some((3, "switch")));
    for none in ["S", "SD", "S-O", "48\" AFF", "", "-"] {
        assert_eq!(gang_marks(none), None, "{none}");
    }
}

#[test]
fn a_device_the_architectures_enlarged_plan_dimensions_takes_the_dimensioned_spot_not_its_drawn_symbol() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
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
    let sheet = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The electrical sheet: the unit with a receptacle by the west wall (its own "18\" AFF"
    // by it) and a switch by the east wall, and a general note sending locations and heights
    // to the architecture's drawings.
    let (xe, xa) = (4234.0, 7000.0);
    let lo_e = s.doc().unwrap().handseed;
    sheet(&mut s, xe);
    let v = [xe + 300.0, 200.0];
    unit(&mut s, v);
    s.execute("circle", &json!({"center": [v[0] + 8.0, v[1] + 20.0], "radius": 4.0})).unwrap();
    text(&mut s, [v[0] + 15.0, v[1] + 18.0], "18\" AFF", 4.0);
    text(&mut s, [v[0], v[1] - 19.0], "ENLARGED TWIN SUITE", 7.4);
    text(&mut s, [v[0], v[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    text(&mut s, [xe + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xe + 1200.0, 880.0], "1. SEE ARCHITECTURAL PLANS FOR DEVICE LOCATIONS AND", 4.0);
    text(&mut s, [xe + 1205.0, 872.0], "MOUNTING HEIGHTS.", 4.0);
    let hi_e = s.doc().unwrap().handseed;
    // The architecture's enlarged plan of the unit: the receptacle 40 in further north on its
    // wall ("44\" AFF"), the switch 20 in further north on its wall ("38\" AFF"), and a noted
    // symbol on the south wall nearer the receptacle than its own symbol is (another wall's).
    let lo_a = s.doc().unwrap().handseed;
    sheet(&mut s, xa);
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    for (c, note, at) in
        [([8.0, 60.0], "44\" AFF", [15.0, 58.0]), ([136.0, 150.0], "38\" AFF", [112.0, 148.0]), ([40.0, 8.0], "60\" AFF", [48.0, 10.0])]
    {
        s.execute("circle", &json!({"center": [w[0] + c[0], w[1] + c[1]], "radius": 4.0})).unwrap();
        text(&mut s, [w[0] + at[0], w[1] + at[1]], note, 4.0);
    }
    // Q6605: a dimension string west of the unit from the south wall's face to the
    // receptacle's symbol says 5'-6": the symbol (drawn 60 in up) is 6 in short of its spot.
    let dl = w[0] - 30.0;
    line(&mut s, [dl, w[1] - 3.0], [dl, w[1] + 63.0]);
    for y in [0.0, 60.0] {
        line(&mut s, [dl - 1.5, w[1] + y - 1.5], [dl + 1.5, w[1] + y + 1.5]);
        line(&mut s, [dl - 3.0, w[1] + y], [w[0] - 2.0, w[1] + y]);
    }
    line(&mut s, [w[0] - 2.0, w[1] + 60.0], [w[0] + 3.0, w[1] + 60.0]);
    s.execute("text", &json!({"at": [dl - 1.0, w[1] + 22.0], "text": "5'-6\"", "height": 4.0, "rotation": 90.0})).unwrap();
    // A microwave's receptacle symbol right by the switch, its note a label line over the
    // height with the leader from the label (a tick by the label, then down to the symbol):
    // an appliance's height, never the switch's.
    s.execute("circle", &json!({"center": [w[0] + 136.0, w[1] + 125.0], "radius": 4.0})).unwrap();
    text(&mut s, [w[0] + 60.0, w[1] + 140.0], "MICROWAVE", 4.0);
    text(&mut s, [w[0] + 60.0, w[1] + 133.6], "65\" AFF", 4.0);
    s.execute("pline", &json!({"vertices": [[w[0] + 132.0, w[1] + 125.0], [w[0] + 52.0, w[1] + 142.0], [w[0] + 59.6, w[1] + 142.0]]})).unwrap();
    // A reading of strokes as a giant "44\" AFF" by the north wall: no note.
    text(&mut s, [w[0] + 70.0, w[1] + 270.0], "44\" AFF", 40.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT PLAN - TWIN SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    // Its interior elevation of the east wall (seen from inside: the north end at its left):
    // the faceplates of the switch and of the microwave's receptacle, and the wall luminaire's
    // bar 60 in up, 88 in from the north end, its tag's leader on it.
    let el = [xa + 1000.0, 200.0];
    for (a, b) in [
        ((0.0, 0.0), (288.0, 0.0)),
        ((288.0, 0.0), (288.0, 96.0)),
        ((288.0, 96.0), (0.0, 96.0)),
        ((0.0, 96.0), (0.0, 0.0)),
        ((20.0, 30.0), (60.0, 30.0)),
    ] {
        line(&mut s, [el[0] + a.0, el[1] + a.1], [el[0] + b.0, el[1] + b.1]);
    }
    s.execute("circle", &json!({"center": [el[0] - 12.0, el[1]], "radius": 3.0})).unwrap();
    text(&mut s, [el[0] - 20.0, el[1] + 4.0], "F.F.", 2.5);
    let boxed = |s: &mut crate::Session, c: [f64; 2], w: f64, h: f64| {
        let (x0, y0, x1, y1) = (c[0] - w / 2.0, c[1] - h / 2.0, c[0] + w / 2.0, c[1] + h / 2.0);
        s.execute("pline", &json!({"vertices": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], "closed": true})).unwrap();
    };
    boxed(&mut s, [el[0] + 138.0, el[1] + 38.0], 2.75, 4.5);
    boxed(&mut s, [el[0] + 163.0, el[1] + 65.0], 2.75, 4.5);
    boxed(&mut s, [el[0] + 88.0, el[1] + 60.0], 30.0, 2.0);
    text(&mut s, [el[0] + 120.0, el[1] + 80.0], "X-1", 2.5);
    line(&mut s, [el[0] + 119.0, el[1] + 80.5], [el[0] + 103.5, el[1] + 60.5]);
    text(&mut s, [el[0], el[1] - 19.0], "TWIN SUITE - EAST WALL", 7.4);
    text(&mut s, [el[0], el[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi_a = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    let region = |number: &str, discipline: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: discipline.into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    // The electrical sheet first: its own note must not win.
    job.sheet_regions = vec![region("E-41", "E", xe), region("A-77", "A", xa)];
    job.sheet_spans = vec![SheetSpan { sheet: "E-41".into(), lo: lo_e, hi: hi_e }, SheetSpan { sheet: "A-77".into(), lo: lo_a, hi: hi_a }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 20_000.0)]}));
    }
    // (A second room of the type, not drawn on the floor: no fit there, nothing stamped.)
    let device = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: "E-41".into(),
        level: "T".into(),
        ..Default::default()
    };
    // (And a data outlet the notes don't speak of, by the north wall, and a wall luminaire by
    // the east wall.)
    let mut sconce = device("F1", [v[0] + 140.0, v[1] + 205.0]);
    sconce.kind = "wall luminaire".into();
    let read = [device("A", [v[0] + 8.0, v[1] + 20.0]), device("S", [v[0] + 136.0, v[1] + 130.0]), device("D", [v[0] + 72.0, v[1] + 280.0]), sconce];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    stamped.retain(|d| d.room == "201");
    assert_eq!(stamped.len(), 4, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!(heights.deferring_sheets, ["E-41"], "{heights:?}");
    let get = |tag: &str| stamped.iter().find(|d| d.tag == tag).unwrap_or_else(|| panic!("{tag}: {stamped:?}"));
    // The receptacle: the architecture's 44 in, at the dimensioned 66 in up the west wall (its
    // symbol is drawn at 60), and it says so; the switch stays at its undimensioned symbol.
    let a = get("A");
    assert_eq!(a.aff_in, Some(44.0), "{a:?}");
    // (Drawn, it would stand at ~61 in: the symbol plus the stamp's own offset of the device
    // from its symbol.)
    assert!((a.at[0] - 10_008.0).abs() < 4.0 && (a.at[1] - 66.0).abs() < 2.0, "{a:?} {heights:?}");
    assert!(a.located.contains("dimensioned 5'-6\"") && a.located.contains("A-77"), "{a:?}");
    let sw = get("S");
    assert!((sw.at[1] - 150.0).abs() < 4.0 && !sw.located.contains("dimensioned"), "{sw:?}");
    assert_eq!((heights.moved, heights.dimensioned), (2, 1), "{heights:?}");
}

#[test]
fn an_appliance_note_goes_to_the_receptacle_on_its_appliances_circuit_not_the_nearest() {
    // Q6344: the architecture's plan names each kitchenette receptacle's appliance
    // (`MICROWAVE 65" AFF`, `COOKTOP 30" AFF`); the electrical plan prints each receptacle's
    // circuit, and the panel schedule says what each circuit feeds. A note goes to the
    // receptacle on its appliance's circuit, not to whichever one stamps nearest its symbol
    // (the dishwasher's receptacle under the microwave's note).
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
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
    let sheet = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The electrical sheet: the unit, and its general note sending locations and heights to
    // the architecture's drawings.
    let (xe, xa) = (4234.0, 7000.0);
    let lo_e = s.doc().unwrap().handseed;
    sheet(&mut s, xe);
    let v = [xe + 300.0, 200.0];
    unit(&mut s, v);
    text(&mut s, [v[0], v[1] - 19.0], "ENLARGED STUDIO SUITE", 7.4);
    text(&mut s, [v[0], v[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    text(&mut s, [xe + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xe + 1200.0, 880.0], "1. SEE ARCHITECTURAL PLANS FOR DEVICE LOCATIONS AND", 4.0);
    text(&mut s, [xe + 1205.0, 872.0], "MOUNTING HEIGHTS.", 4.0);
    let hi_e = s.doc().unwrap().handseed;
    // The architecture's plan: on the east wall the microwave's receptacle (its symbol right
    // where the electrical plan drew the dishwasher's) and the cooktop's (right where it drew
    // the microwave's), each its label over its height.
    let lo_a = s.doc().unwrap().handseed;
    sheet(&mut s, xa);
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    for (y, label, height) in [(125.0, "MICROWAVE", "65\" AFF"), (163.0, "COOKTOP", "30\" AFF")] {
        s.execute("circle", &json!({"center": [w[0] + 136.0, w[1] + y], "radius": 4.0})).unwrap();
        text(&mut s, [w[0] + 110.0, w[1] + y + 4.4], label, 4.0);
        text(&mut s, [w[0] + 110.0, w[1] + y - 2.0], height, 4.0);
    }
    // And a counter receptacle's plain height note, its symbol nearer the electrical plan's
    // microwave receptacle than the microwave's own note is.
    s.execute("circle", &json!({"center": [w[0] + 136.0, w[1] + 150.0], "radius": 4.0})).unwrap();
    text(&mut s, [w[0] + 110.0, w[1] + 148.0], "44\" AFF", 4.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT PLAN - STUDIO SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi_a = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    let region = |number: &str, discipline: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: discipline.into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("E-41", "E", xe), region("A-77", "A", xa)];
    job.sheet_spans = vec![SheetSpan { sheet: "E-41".into(), lo: lo_e, hi: hi_e }, SheetSpan { sheet: "A-77".into(), lo: lo_a, hi: hi_a }];
    // (A second room of the type, not drawn on the floor: a typical room is one of several.)
    let room = |n: &str, x: f64| json!({"name": "STUDIO SUITE", "number": n, "level": "Level 3", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("1801", 10_000.0), room("1802", 20_000.0)]}));
    }
    // The electrical plan's three east-wall receptacles, each with its circuit: the
    // dishwasher's under the microwave's note, the microwave's under the cooktop's, the
    // range's further north.
    let device = |circuit: &str, y: f64| super::super::readers::ReadDevice {
        tag: "REC".into(),
        at: [v[0] + 136.0, v[1] + y],
        sheet: "E-41".into(),
        level: "T".into(),
        circuit: circuit.into(),
        kind: "receptacle".into(),
        ..Default::default()
    };
    // (The range's is drawn on the west wall, 11 ft from the cooktop's spot: its circuit
    // says it is the cooktop's receptacle all the same.)
    let mut range = device("U-6", 200.0);
    range.at = [v[0] + 8.0, v[1] + 200.0];
    let read = [device("U-5", 128.0), device("U-2", 160.0), range];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let row = |n: &str, what: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: what.into(), ..Default::default() };
    let schedules = [cadaddy_walk3d::PanelSchedule {
        panel: "U".into(),
        circuits: vec![row("2", "MICROWAVE"), row("4", "BATH RCPT AND LIGHTS"), row("5", "DISHWASHER"), row("6", "RANGE")],
        ..Default::default()
    }];
    let fresh = || {
        let mut st = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
        st.retain(|d| d.room == "1801");
        st
    };
    let mut stamped = fresh();
    assert_eq!(stamped.len(), 3, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &schedules);
    let aff = |st: &[super::super::readers::ReadDevice], c: &str| st.iter().find(|d| d.circuit == c).and_then(|d| d.aff_in);
    assert_eq!(aff(&stamped, "U-2"), Some(65.0), "the microwave's circuit takes the microwave's note: {stamped:?} {heights:?}");
    assert_eq!(aff(&stamped, "U-6"), Some(30.0), "the range's circuit takes the cooktop's: {stamped:?}");
    assert_eq!(aff(&stamped, "U-5"), Some(44.0), "the dishwasher's takes neither appliance's, the counter's note: {stamped:?}");
    let mw = stamped.iter().find(|d| d.circuit == "U-2").unwrap();
    assert!((mw.at[1] - 125.0).abs() < 4.0, "at the microwave's symbol: {mw:?}");
    let rg = stamped.iter().find(|d| d.circuit == "U-6").unwrap();
    assert!((rg.at[0] - 10_136.0).abs() < 4.0 && (rg.at[1] - 163.0).abs() < 4.0, "at the cooktop's symbol: {rg:?}");
    // With no schedule to tell them apart, the nearest on its wall pairs as before.
    let mut stamped = fresh();
    typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!((aff(&stamped, "U-5"), aff(&stamped, "U-2"), aff(&stamped, "U-6")), (Some(65.0), Some(30.0), None), "{stamped:?}");
}

#[test]
fn a_circuits_schedule_line_says_which_appliance_it_feeds() {
    let row = |n: &str, what: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: what.into(), ..Default::default() };
    let schedules = [cadaddy_walk3d::PanelSchedule {
        panel: "U".into(),
        circuits: vec![
            row("2", "MICROWAVE"),
            row("4", "COOKTOP"),
            row("5", "DISHWASHER (GROUND FLOOR ONLY)"),
            row("7", "RANGE HOOD EXHAUST"),
            row("9", "ROOM RCPT AND LIGHTING"),
        ],
        ..Default::default()
    }];
    let a = |c: &str| circuit_appliance(c, &schedules);
    assert_eq!(a("U-2"), "microwave");
    assert_eq!(a("U-4"), "range", "a cooktop is on the range's circuit");
    assert_eq!(a("U-5,a"), "dishwasher", "a leg is no circuit");
    assert_eq!(a("U-31-5"), "dishwasher", "a unit's copy of the typical panel");
    assert_eq!(a("U-7"), "range_hood", "a range hood's exhaust is no range");
    assert_eq!(appliance_named("RANGE EXHAUST 52\" AFF"), "range_hood");
    assert_eq!(appliance_named("MICROWAVE BELOW 24\" AFF"), "microwave");
    assert_eq!((a("U-9"), a("U-11"), a("Q-2"), a("")), (String::new(), String::new(), String::new(), String::new()));
    assert_eq!(appliance_named(" MICROWAVE 65\" AFF "), "microwave");
    assert_eq!(appliance_named("DISHWASHER"), "dishwasher");
    assert_eq!(appliance_named("CLOTHES WASHER"), "washer");
    assert_eq!(appliance_named("44\" AFF"), "");
    let all = ["microwave".to_string(), String::new(), "dishwasher".to_string()];
    assert!(appliance_fits("microwave", "microwave", &all));
    assert!(!appliance_fits("microwave", "", &all), "the room has the microwave's receptacle");
    assert!(!appliance_fits("range", "dishwasher", &all), "never another appliance's");
    assert!(appliance_fits("range", "", &all), "no range circuit in the room: an unnamed one");
    assert!(appliance_fits("", "dishwasher", &all), "a note naming no appliance it knows");
}

#[test]
fn an_enlarged_plan_after_an_enlarged_rcp_stamps_every_room_of_its_type() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    // One view per sheet: a 144 x 288 plan, its title over a SCALE line under it.
    let sheet = |s: &mut crate::Session, x0: f64, title: &str| -> (u64, u64) {
        let lo = s.doc().unwrap().handseed;
        let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("line", &json!({"points": [a, b]})).unwrap();
        };
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        let (vx, vy) = (x0 + 300.0, 200.0);
        for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
            line(s, [vx + a[0], vy + a[1]], [vx + b[0], vy + b[1]]);
        }
        for k in 1..6 {
            line(s, [vx, vy + 48.0 * f64::from(k)], [vx + 144.0, vy + 48.0 * f64::from(k)]);
        }
        s.execute("text", &json!({"at": [vx, vy - 19.0], "text": title, "height": 7.4})).unwrap();
        s.execute("text", &json!({"at": [vx, vy - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
        (lo, s.doc().unwrap().handseed)
    };
    let rcp = sheet(&mut s, 0.0, "ENLARGED DOUBLE QUEEN RCP");
    let plan = sheet(&mut s, 4234.0, "ENLARGED DOUBLE QUEEN");
    let region = |number: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: number.chars().take(1).collect(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![SheetRegion { kind: "rcp".into(), ..region("A621", 0.0) }, region("E-6", 4234.0)];
    job.sheet_spans = vec![SheetSpan { sheet: "A621".into(), lo: rcp.0, hi: rcp.1 }, SheetSpan { sheet: "E-6".into(), lo: plan.0, hi: plan.1 }];
    // Two DOUBLE QUEEN rooms on Level 2, the floor plan's own receptacle in the first.
    let room = |n: &str, x: f64| json!({"name": "DOUBLE QUEEN", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_200.0)]}));
    }
    let device = |tag: &str, at: [f64; 2], sheet: &str, level: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: sheet.into(),
        level: level.into(),
        ..Default::default()
    };
    // The floor plan's own copy of one receptacle in room 201, where the enlarged plan's lands
    // (on the room's panel): it stands for it. A corridor's on a house panel by another: not.
    let on = |mut d: super::super::readers::ReadDevice, circuit: &str| {
        d.circuit = circuit.into();
        d
    };
    let placed = vec![on(device("A", [10_020.0, 20.0], "E-2", "Level 2"), "G-5"), on(device("A", [10_120.0, 20.0], "E-2", "Level 2"), "H-3")];
    // The enlarged plan's three receptacles and a switch, in its view.
    let read: Vec<_> = [("A", [4534.0 + 20.0, 220.0]), ("A", [4534.0 + 120.0, 220.0]), ("A", [4534.0 + 20.0, 460.0]), ("S", [4534.0 + 130.0, 300.0])]
        .iter()
        .map(|(t, at)| on(device(t, *at, "E-6", "T"), if *t == "A" { "G-5" } else { "" }))
        .collect();
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &placed, &unplaced);
    let in_room = |n: &str, tag: &str| stamped.devices.iter().filter(|d| d.room.contains(n) && d.tag == tag).count();
    assert_eq!((in_room("201", "A"), in_room("202", "A")), (3, 3), "{:?}", stamped.report);
    assert_eq!((in_room("201", "S"), in_room("202", "S")), (1, 1));
    assert_eq!(stamped.report.get("E-6 ENLARGED DOUBLE QUEEN"), Some(&8), "{:?}", stamped.report);
    // The floor plan's copy where one landed is its duplicate; the corridor's is not.
    assert_eq!(stamped.duplicates.keys().copied().collect::<BTreeSet<_>>(), BTreeSet::from([0]), "{:?}", stamped.duplicates);
    assert!(!stamped.report.keys().any(|k| k.contains("A621") || k.contains("no typical-room view")), "{:?}", stamped.report);
    // Each one inside its room.
    for d in &stamped.devices {
        let x0 = if d.room.contains("201") { 10_000.0 } else { 10_200.0 };
        assert!(d.at[0] >= x0 && d.at[0] <= x0 + 144.0 && d.at[1] >= 0.0 && d.at[1] <= 288.0, "{d:?}");
    }
}

/// Q6159: every symbol of a typical room's plan goes into every room of its type, the ones the
/// device reading left too: the legend's symbols drawn loose in the view (a block in one
/// legend row, loose lines in another; turned in the view), the circuit labels no read device
/// took (a fixture mark over one, the legend's switch-leg rule, a receptacle's GFCI), a label
/// naming two switches. The views' devices are never placed by the sheet's registration, and
/// the per-type table counts each kind against the views.
#[test]
fn a_typical_views_loose_symbols_and_labels_go_into_every_room_of_its_type() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let text = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 5.0})).unwrap();
    };
    // A receptacle drawn the plan's way: a circle, two bars through it, a stub to its wall
    // (turned `k` quarters, at `o`).
    let duplex = |s: &mut crate::Session, o: [f64; 2], k: u8| {
        let p = |x: f64, y: f64| {
            let (x, y) = match k % 4 {
                1 => (-y, x),
                2 => (-x, -y),
                3 => (y, -x),
                _ => (x, y),
            };
            [o[0] + x, o[1] + y]
        };
        s.execute("circle", &json!({"center": p(0.0, 0.0), "radius": 3.0})).unwrap();
        for (a, b) in [((-1.5, -3.5), (-1.5, 3.5)), ((1.5, -3.5), (1.5, 3.5)), ((3.0, 0.0), (6.0, 0.0))] {
            s.execute("line", &json!({"points": [p(a.0, a.1), p(b.0, b.1)]})).unwrap();
        }
    };
    // A special purpose one: a circle, a fork in it, a base bar under it.
    let special = |s: &mut crate::Session, o: [f64; 2], k: u8| {
        let p = |x: f64, y: f64| {
            let (x, y) = match k % 4 {
                1 => (-y, x),
                2 => (-x, -y),
                3 => (y, -x),
                _ => (x, y),
            };
            [o[0] + x, o[1] + y]
        };
        s.execute("circle", &json!({"center": p(0.0, 1.0), "radius": 3.5})).unwrap();
        for (a, b) in [((0.0, 1.0), (2.5, 3.5)), ((0.0, 1.0), (-2.5, 3.5)), ((0.0, 1.0), (0.0, -5.0)), ((-2.0, -5.0), (2.0, -5.0))] {
            s.execute("line", &json!({"points": [p(a.0, a.1), p(b.0, b.1)]})).unwrap();
        }
    };
    let outlet = |s: &mut crate::Session, o: [f64; 2]| {
        s.execute("pline", &json!({"vertices": [o, [o[0] + 7.0, o[1]], [o[0] + 3.5, o[1] + 6.0]], "closed": true})).unwrap();
    };
    let border = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            s.execute("line", &json!({"points": [[x0 + a[0], a[1]], [x0 + b[0], b[1]]]})).unwrap();
        }
    };
    // E-8: the legend. Its duplex is a block, its other symbols loose lines.
    let lo8 = s.doc().unwrap().handseed;
    border(&mut s, 0.0);
    text(&mut s, [100.0, 1300.0], "SYMBOL");
    text(&mut s, [160.0, 1300.0], "DESCRIPTION");
    let b0 = s.doc().unwrap().handseed;
    duplex(&mut s, [0.0, 0.0], 0);
    let handles: Vec<String> = s.doc().unwrap().model.iter().filter(|e| e.handle.0 >= b0).map(|e| e.handle.hex()).collect();
    s.execute("block", &json!({"name": "LEGEND-RCPT", "base": [0, 0], "handles": handles})).unwrap();
    s.execute("insert", &json!({"name": "LEGEND-RCPT", "at": [110.0, 1272.0]})).unwrap();
    text(&mut s, [160.0, 1270.0], "DUPLEX RECEPTACLE - 20A");
    special(&mut s, [110.0, 1252.0], 0);
    text(&mut s, [160.0, 1250.0], "SPECIAL PURPOSE RECEPTACLE");
    text(&mut s, [160.0, 1210.0], "LOWER CASE LETTER BY A CIRCUIT IS THE FIXTURE'S SWITCH LEG");
    // Beside it the low voltage devices' table.
    text(&mut s, [600.0, 1300.0], "SYMBOL");
    text(&mut s, [660.0, 1300.0], "DESCRIPTION - LOW VOLTAGE DEVICES");
    outlet(&mut s, [606.0, 1269.0]);
    text(&mut s, [660.0, 1270.0], "DATA OUTLET");
    let hi8 = s.doc().unwrap().handseed;
    // E-9: the unit's enlarged plan.
    let x0 = 4234.0;
    let lo9 = s.doc().unwrap().handseed;
    border(&mut s, x0);
    let (vx, vy) = (x0 + 300.0, 200.0);
    for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
        line(&mut s, [vx + a[0], vy + a[1]], [vx + b[0], vy + b[1]]);
    }
    s.execute("text", &json!({"at": [vx, vy - 19.0], "text": "ENLARGED STUDIO KING", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [vx, vy - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    // On the window wall a special purpose receptacle turned a quarter, its circuit on a
    // leader below a keynote; a data outlet with its mark; a duplex turned half round with its
    // circuit and GFCI by it; a fixture's mark over its circuit; a circuit with a leg alone; a
    // label naming two switches; a receptacle the device reading took (its block), by its label.
    special(&mut s, [vx + 70.0, vy + 280.0], 1);
    text(&mut s, [vx + 60.0, vy + 245.0], "K-13,15");
    outlet(&mut s, [vx + 130.0, vy + 150.0]);
    text(&mut s, [vx + 122.0, vy + 162.0], "2X");
    duplex(&mut s, [vx + 20.0, vy + 60.0], 2);
    text(&mut s, [vx + 28.0, vy + 62.0], "K-4");
    text(&mut s, [vx + 28.0, vy + 55.0], "GFCI");
    text(&mut s, [vx + 70.0, vy + 108.0], "H9");
    text(&mut s, [vx + 70.0, vy + 100.0], "K-1,a");
    text(&mut s, [vx + 10.0, vy + 200.0], "K-1,d");
    text(&mut s, [vx + 100.0, vy + 15.0], "3,D,a");
    text(&mut s, [vx + 116.0, vy + 32.0], "K-1");
    // A data outlet drawn inside a symbol block no device was read from; a TV outlet's block
    // drawn twice, read once (by its mark) as a device.
    let block_of = |s: &mut crate::Session, name: &str, draw: &dyn Fn(&mut crate::Session)| {
        let b0 = s.doc().unwrap().handseed;
        draw(s);
        let handles: Vec<String> = s.doc().unwrap().model.iter().filter(|e| e.handle.0 >= b0).map(|e| e.handle.hex()).collect();
        s.execute("block", &json!({"name": name, "base": [0, 0], "handles": handles})).unwrap();
    };
    let insert = |s: &mut crate::Session, name: &str, at: [f64; 2]| -> String {
        s.execute("insert", &json!({"name": name, "at": at})).unwrap();
        s.doc().unwrap().model.iter().last().map(|e| e.handle.hex()).unwrap_or_default()
    };
    block_of(&mut s, "VIEW-OUTLET", &|s| outlet(s, [0.0, 0.0]));
    insert(&mut s, "VIEW-OUTLET", [vx + 40.0, vy + 150.0]);
    block_of(&mut s, "VIEW-TV", &|s| {
        s.execute("circle", &json!({"center": [0.0, 0.0], "radius": 4.0})).unwrap();
        s.execute("line", &json!({"points": [[4.0, 0.0], [7.0, 0.0]]})).unwrap();
    });
    let tv_read = insert(&mut s, "VIEW-TV", [vx + 135.0, vy + 120.0]);
    insert(&mut s, "VIEW-TV", [vx + 135.0, vy + 220.0]);
    let hi9 = s.doc().unwrap().handseed;
    let region = |number: &str, x0: f64, kind: &str| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: "E".into(),
        kind: kind.into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("E-8", 0.0, "legend"), region("E-9", x0, "enlarged_plan")];
    job.sheet_spans = vec![SheetSpan { sheet: "E-8".into(), lo: lo8, hi: hi8 }, SheetSpan { sheet: "E-9".into(), lo: lo9, hi: hi9 }];
    job.luminaire_types = vec!["H9".into()];
    let room =
        |n: &str, x: f64| json!({"name": "STUDIO KING", "number": n, "level": "3", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("301", 10_000.0), room("302", 10_200.0)]}));
    }
    let read = super::super::readers::ReadDevice {
        tag: "REC".into(),
        at: [vx + 120.0, vy + 40.0],
        sheet: "E-9".into(),
        level: "T".into(),
        circuit: "K-1".into(),
        kind: "receptacle".into(),
        handle: "9999".into(),
        ..Default::default()
    };
    // (The TV read off the view was moved onto a floor's plan by an earlier reading.)
    let tv = super::super::readers::ReadDevice {
        tag: "TV".into(),
        at: [90_000.0, 50.0],
        sheet: "E-9".into(),
        level: "T".into(),
        kind: "low voltage outlet".into(),
        handle: tv_read,
        ..Default::default()
    };
    job.devices = vec![read.clone(), tv];
    let d = s.doc().unwrap();
    // Put back where its symbol is drawn on the view.
    assert_eq!(restore_typical_symbols(d, &mut job), 1);
    let back = job.devices.iter().find(|dv| dv.tag == "TV").map(|dv| dv.at);
    assert!(back.is_some_and(|p| (p[0] - (vx + 136.5)).abs() < 2.0 && (p[1] - (vy + 120.0)).abs() < 2.0), "{back:?}");
    assert_eq!(restore_typical_symbols(d, &mut job), 0);
    let pages = legend_pages(d, &job);
    let typical = typical_view_marks(d, &job, &pages);
    let mut got: Vec<String> = typical.added.iter().map(|dv| format!("{} {} {}", dv.tag, super::super::unitmarks::kind_of(dv), dv.circuit)).collect();
    got.sort();
    assert_eq!(
        got,
        [
            "2X data_outlet ",
            "DATA_OUTLET data_outlet ",
            "GFCI receptacle K-4",
            "H9 luminaire K-1,a",
            "LUMINAIRE luminaire K-1,d",
            "REC receptacle K-13,15",
            "S3D switch ",
            "TV low voltage outlet "
        ],
        "{:#?}",
        typical.added
    );
    // Each a legend row's, a list's or a designation's, where its symbol is drawn.
    let special_at = typical.added.iter().find(|dv| dv.circuit == "K-13,15").map(|dv| dv.at);
    assert!(special_at.is_some_and(|p| (p[0] - (vx + 69.0)).abs() < 3.0 && (p[1] - (vy + 280.0)).abs() < 3.0), "{special_at:?}");
    assert!(typical.added.iter().all(|dv| !dv.kind_source.is_empty()));
    assert!(typical.added.iter().any(|dv| dv.kind_source == "E-8 legend: SPECIAL PURPOSE RECEPTACLE"));
    // The view's devices are its rooms', never the floor's by the sheet's registration.
    assert!(typical.holds(&read) && !typical.holds(&super::super::readers::ReadDevice { at: [x0 + 10.0, 10.0], ..read.clone() }));
    // The TV where its block's second copy is drawn, by what the first was read as.
    let tv_at = typical.added.iter().find(|dv| dv.tag == "TV").map(|dv| dv.at);
    assert!(tv_at.is_some_and(|p| (p[0] - (vx + 136.5)).abs() < 2.0 && (p[1] - (vy + 220.0)).abs() < 2.0), "{tv_at:?}");
    // Into each room of the type: all ten, the same kinds the view shows (its 3-way dimmer
    // one switch).
    let mut all = job.devices.clone();
    all.extend(typical.added.iter().cloned());
    let unplaced: Vec<&super::super::readers::ReadDevice> = all.iter().collect();
    job.devices = all.clone();
    let stamped = stamp_typical_rooms(d, &job, &[], &unplaced);
    for n in ["301", "302"] {
        assert_eq!(stamped.devices.iter().filter(|dv| dv.room == n).count(), 10, "room {n}: {:?}", stamped.devices);
    }
    let table = unit_type_table(&job, &typical, &stamped.devices, &[]);
    let line = table.iter().find(|l| l.unit_type == "KING-STUDIO");
    assert!(line.is_some_and(|l| l.rooms == 2 && l.kinds.values().all(|k| k.sheets > 0 && k.fewest == k.sheets && k.most == k.sheets)), "{table:?}");
    assert_eq!(line.map(|l| l.kinds.values().map(|k| k.sheets).sum::<usize>()), Some(10));
    // A device two trades' plans showed at one place is held once for both: a room whose
    // copy merged with another trade's holds it all the same.
    let mut fewer = stamped.devices.clone();
    let at = fewer.iter().position(|dv| dv.room == "301" && dv.tag == "TV");
    let Some(gone) = at.map(|i| fewer.remove(i)) else { panic!("a TV in 301") };
    let short = unit_type_table(&job, &typical, &fewer, &[]);
    let tv = |t: &[super::super::unitmarks::TypeLine]| t.first().and_then(|l| l.kinds.get("low voltage outlet")).map(|k| k.rooms_short);
    assert_eq!(tv(&short), Some(1));
    assert_eq!(tv(&unit_type_table(&job, &typical, &fewer, &[gone])), Some(0));
    // Read again with what it read: nothing new.
    assert!(typical_view_marks(d, &job, &pages).added.is_empty());
}

/// Q6159: a device the floor's plans show in a typical room is the typical plan's copy of the
/// same mark AND kind nearest it (the copy stays, the floor plan's device is its duplicate); a
/// floor plan's device of another kind under the same mark (a fire alarm plan's smoke detector
/// `S`) is no switch `S`'s duplicate.
#[test]
fn a_floor_plans_device_stands_for_the_nearest_typical_copy_of_its_kind() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let (vx, vy) = (x0 + 300.0, 200.0);
    for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
        line(&mut s, [vx + a[0], vy + a[1]], [vx + b[0], vy + b[1]]);
    }
    s.execute("text", &json!({"at": [vx, vy - 19.0], "text": "ENLARGED STUDIO KING", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [vx, vy - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "E-9".into(),
        level: "T".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-9".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "STUDIO KING", "number": n, "level": "Level 3", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("301", 10_000.0), room("302", 10_200.0)]}));
    }
    let device = |tag: &str, kind: &str, at: [f64; 2], sheet: &str, level: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: kind.into(),
        at,
        sheet: sheet.into(),
        level: level.into(),
        ..Default::default()
    };
    // The typical plan: two receptacles along the bottom wall, a switch.
    let read = [
        device("R1", "receptacle", [vx + 20.0, vy + 20.0], "E-9", "T"),
        device("R1", "receptacle", [vx + 120.0, vy + 20.0], "E-9", "T"),
        device("S", "switch", [vx + 130.0, vy + 100.0], "E-9", "T"),
    ];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    // Where the copies land with nothing on the floor's plans: three in each room.
    let alone = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    let at = |n: &str, tag: &str| -> Vec<[f64; 2]> { alone.devices.iter().filter(|d| d.room == n && d.tag == tag).map(|d| d.at).collect() };
    let (switch, recs) = (at("301", "S"), at("302", "R1"));
    assert_eq!((switch.len(), recs.len()), (1, 2), "{:?}", alone.devices);
    let (Some(sw), Some(far), Some(near)) = (switch.first(), recs.first(), recs.get(1)) else { panic!("copies") };
    // The floor's plans: a smoke detector marked S on 301's switch; in 302 a receptacle a
    // foot from one of the two.
    let placed = vec![device("S", "fire alarm device", *sw, "E-3", "Level 3"), device("R1", "receptacle", [far[0] + 12.0, far[1]], "E-3", "Level 3")];
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &placed, &unplaced);
    let of = |n: &str, tag: &str| -> Vec<[f64; 2]> { stamped.devices.iter().filter(|d| d.room == n && d.tag == tag).map(|d| d.at).collect() };
    assert_eq!(of("301", "S").len(), 1, "the smoke detector takes no switch: {:?}", stamped.devices);
    assert_eq!(of("301", "R1").len(), 2);
    assert_eq!(of("302", "S").len(), 1);
    // 302 keeps both copies; the floor's receptacle by the far one is that copy's duplicate.
    assert_eq!(of("302", "R1"), vec![*far, *near], "every typical copy stays");
    assert_eq!(stamped.duplicates.keys().copied().collect::<BTreeSet<_>>(), BTreeSet::from([1]), "{:?}", stamped.duplicates);
    assert_eq!(stamped.report.get("E-9 ENLARGED STUDIO KING"), Some(&6), "{:?}", stamped.report);
}

#[test]
fn a_rooms_fixtures_come_from_its_own_floors_plans_or_the_room_it_stacks_with() {
    let (s, job) = stacked_floors();
    let fixture = |tag: &str, level: &str, at: [f64; 2], sheet: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        level: level.into(),
        sheet: sheet.into(),
        kind: "plumbing fixture".into(),
        handle: format!("{tag}{level}"),
        ..Default::default()
    };
    let placed = vec![
        // Floor 3's plan letters a water closet, a lavatory and a sink in room 371.
        fixture("WC-1", "Level 3", [10_020.0, 40.0], "P-201/3"),
        fixture("LAV-1", "Level 3", [10_100.0, 40.0], "P-201/3"),
        fixture("SK-2", "Level 3", [10_100.0, 200.0], "P-201/3"),
        // Floor 4's own plan letters room 471 otherwise: a water closet and a sink of its own type.
        fixture("WC-1", "Level 4", [30_020.0, 40.0], "P-371/4"),
        fixture("SK-1", "Level 4", [30_100.0, 200.0], "P-371/4"),
    ];
    let (copies, report) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &[], &BTreeMap::new());
    let mut got: Vec<(String, String, bool)> = copies.iter().map(|c| (c.room.clone(), c.tag.clone(), !c.derived.is_empty())).collect();
    got.sort();
    let mut want: Vec<(String, String, bool)> = [
        // Floor 3's other room: floor 3's set.
        ("372", "WC-1", false),
        ("372", "SK-2", false),
        ("372", "LAV-1", false),
        // Floor 4's other room: floor 4's set, never floor 3's lavatory or sink.
        ("472", "WC-1", false),
        ("472", "SK-1", false),
        // Floor 6 (no plan of its own): the rooms of floor 4 they stand on, marked derived.
        ("671", "WC-1", true),
        ("671", "SK-1", true),
        ("672", "WC-1", true),
        ("672", "SK-1", true),
    ]
    .iter()
    .map(|(r, t, d)| (r.to_string(), t.to_string(), *d))
    .collect();
    want.sort();
    assert_eq!(got, want, "{report:?}");
    // Room 471 has floor 4's plan's fixtures only: no tag of floor 3's goes in with them.
    assert!(!copies.iter().any(|c| c.room == "471"), "{report:?}");
    // The turned room on floor 5 stacks with none: nothing goes in it.
    assert!(!copies.iter().any(|c| c.room == "571"), "{report:?}");
    // A derived copy is where the room it stands on has it, on its own floor, saying so.
    let w = copies.iter().find(|c| c.room == "671" && c.tag == "SK-1").unwrap();
    assert!((w.at[0] - 50_100.0).abs() < 1e-6 && (w.at[1] - 200.0).abs() < 1e-6, "{:?}", w.at);
    assert_eq!((w.level.as_str(), w.sheet.as_str()), ("6", "P-371/4"));
    assert!(w.derived.starts_with("derived from 4: room 471") && w.derived.contains("trade practice"), "{}", w.derived);
}

/// Q6629: four stacked floors of one unit plan (TWIN SUITE, 144 x 288), every floor's
/// plumbing plan drawing its rooms' fixtures and no typical view of the type, so each room
/// goes by the room it stacks with. Floor 3's tag of one room is misread (`B12`). A room's
/// own fixtures, wherever the build has them, keep the stack's copies out: floor 2's baths
/// lie beside the area their tags traced (no room's outline holds them), floor 4's first
/// room has its set from a typical view's stamping, its second its plan's tags written
/// otherwise (`LAV 1`) or a water closet of another tag. Where floors 2 and 4 have their
/// third unit, floor 3 has a closet its plan tags with the unit's name: no unit is derived
/// from it. Those two units, no plan furnishing them, take the set of floor 5's unit they
/// stack with, never within 3 ft of one drawn.
#[test]
fn a_stacked_room_takes_no_fixture_of_a_kind_it_holds() {
    let s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let fixture = |tag: &str, level: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        level: level.into(),
        sheet: format!("P-10{level}"),
        kind: "plumbing fixture".into(),
        handle: format!("{tag}@{}", at[0]),
        ..Default::default()
    };
    let room = |number: &str, level: &str, x: f64, y0: f64| json!({"name": "TWIN SUITE", "number": number, "level": level, "outline": [[x, y0], [x + 144.0, y0], [x + 144.0, 288], [x, 288]]});
    let set = |level: &str, x: f64, bath_y: f64| {
        vec![fixture("WC-1", level, [x + 20.0, bath_y]), fixture("LAV-1", level, [x + 100.0, bath_y]), fixture("SK-1", level, [x + 100.0, 200.0])]
    };
    let (two, three, four, five) = (0.0, 20_000.0, 40_000.0, 60_000.0);
    let mut rooms = Vec::new();
    let mut placed = Vec::new();
    let mut already = Vec::new();
    // Floor 3: the source, each unit's set inside its outline; its first room's tag misread.
    for (n, k) in [("B12", 0.0), ("372", 200.0)] {
        rooms.push(room(n, "3", three + 10_000.0 + k, 0.0));
        placed.extend(set("Level 3", three + 10_000.0 + k, 40.0));
    }
    // ... and a closet its plan names like the unit (40 x 60), with a mop sink, where floor 2's
    // and 4's third unit stands.
    let c = [three + 10_472.0, 144.0];
    rooms.push(json!({"name": "TWIN SUITE", "number": "3C", "level": "3",
        "outline": [[c[0] - 20.0, c[1] - 30.0], [c[0] + 20.0, c[1] - 30.0], [c[0] + 20.0, c[1] + 30.0], [c[0] - 20.0, c[1] + 30.0]]}));
    placed.push(fixture("MS-1", "Level 3", c));
    // Floor 5: three units, each with its set.
    for (n, k) in [("571", 0.0), ("572", 200.0), ("573", 400.0)] {
        rooms.push(room(n, "5", five + 10_000.0 + k, 0.0));
        placed.extend(set("Level 5", five + 10_000.0 + k, 40.0));
    }
    // Floor 2: the units traced short of their bath (y 36 up), the bath drawn below it.
    for (n, k) in [("271", 0.0), ("272", 200.0), ("273", 400.0)] {
        rooms.push(room(n, "2", two + 10_000.0 + k, 36.0));
    }
    placed.extend(set("Level 2", two + 10_000.0, 20.0));
    placed.extend(set("Level 2", two + 10_200.0, 20.0));
    // Floor 4: 471's set a typical view stamped; 472's tags written otherwise, its water
    // closet another tag of the schedule's water closets.
    for (n, k) in [("471", 0.0), ("472", 200.0), ("473", 400.0)] {
        rooms.push(room(n, "4", four + 10_000.0 + k, 0.0));
    }
    already.extend(set("Level 4", four + 10_000.0, 40.0));
    placed.push(fixture("WC-2", "Level 4", [four + 10_220.0, 40.0]));
    placed.push(fixture("LAV 1", "Level 4", [four + 10_300.0, 40.0]));
    placed.push(fixture("sk1", "Level 4", [four + 10_300.0, 200.0]));
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": rooms }));
    }
    let names: BTreeMap<String, String> =
        [("WC-1", "WATER CLOSET"), ("WC-2", "WATER CLOSET, ADA"), ("LAV-1", "LAVATORY"), ("SK-1", "SINK"), ("MS-1", "MOP SINK")]
            .iter()
            .map(|(t, n)| (t.to_string(), n.to_string()))
            .collect();
    let (copies, report) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &already, &names);
    let mut got: Vec<(String, String)> = copies.iter().map(|c| (c.room.clone(), c.tag.clone())).collect();
    got.sort();
    let mut want: Vec<(String, String)> = [("273", "LAV-1"), ("273", "SK-1"), ("273", "WC-1"), ("473", "LAV-1"), ("473", "SK-1"), ("473", "WC-1")]
        .iter()
        .map(|(r, t)| (r.to_string(), t.to_string()))
        .collect();
    want.sort();
    assert_eq!(got, want, "{report:?}");
    // Each derived from the unit it stacks with, never the closet, and never within 3 ft of a
    // fixture of its tag on its floor.
    for c in &copies {
        assert!(c.derived.starts_with("derived from 5: room 573 "), "{}", c.derived);
        let near = placed.iter().chain(&already).any(|p| {
            plain_tag(&p.tag) == plain_tag(&c.tag) && same_storey(&p.level, &c.level) && (p.at[0] - c.at[0]).hypot(p.at[1] - c.at[1]) <= 36.0
        });
        assert!(!near, "{c:?}");
    }
    // The rooms kept from a second set are counted in the report.
    assert!(report.iter().any(|(k, n)| k.contains("the room holds one of their kind") && *n >= 12), "{report:?}");
}

/// Q6632: six rooms of one type (TWIN SUITE) on one floor under a typical view, the plumbing
/// plan lettering only some. One of them is the accessible unit, typed with the standard ones:
/// its kitchen sink is the accessible variant (`S-1A`, the schedule's sink family) where the
/// others have `S-1`. Every room of the standard ones also has a bar sink (`S-2`, a sink too).
/// The set is what most of the lettered rooms share: no room takes the accessible sink, the
/// accessible unit takes no standard sink beside its own, a room lettered with its kitchen
/// sink only still takes the bar sink, and the report names the accessible sink as its room's own.
#[test]
fn one_rooms_variant_fixture_stays_out_of_its_types_set() {
    let (s, mut job) = stacked_floors();
    // The six rooms stacked_floors() draws, all typed on floor 3.
    let xs = [10_000.0, 10_200.0, 30_000.0, 30_200.0, 50_000.0, 50_200.0];
    let rooms: Vec<Value> = xs
        .iter()
        .enumerate()
        .map(|(k, x)| {
            json!({"name": "TWIN SUITE", "number": format!("37{}", k + 1), "level": "3",
            "outline": [[*x, 0], [x + 144.0, 0], [x + 144.0, 288], [*x, 288]]})
        })
        .collect();
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": rooms }));
    }
    let fixture = |tag: &str, x: f64, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at: [x + at[0], at[1]],
        level: "Level 3".into(),
        sheet: "P-201".into(),
        kind: "plumbing fixture".into(),
        handle: format!("{tag}@{x}"),
        ..Default::default()
    };
    let bath = |x: f64| vec![fixture("WC-1", x, [20.0, 40.0]), fixture("L-1", x, [100.0, 40.0]), fixture("T-1", x, [60.0, 20.0])];
    let mut placed = Vec::new();
    // 371: the accessible unit, its accessible kitchen sink where the others have theirs.
    placed.extend(bath(xs[0]));
    placed.push(fixture("S-1A", xs[0], [100.0, 200.0]));
    placed.push(fixture("S-2", xs[0], [40.0, 240.0]));
    // 372, 373: the standard set.
    for x in [xs[1], xs[2]] {
        placed.extend(bath(x));
        placed.push(fixture("S-1", x, [100.0, 200.0]));
        placed.push(fixture("S-2", x, [40.0, 240.0]));
    }
    // 374: only its kitchen sink lettered. 375, 376: none.
    placed.push(fixture("S-1", xs[3], [100.0, 200.0]));
    let names: BTreeMap<String, String> = [
        ("WC-1", "WATER CLOSET"),
        ("L-1", "LAVATORY"),
        ("T-1", "BATHTUB"),
        ("S-1", "KITCHEN SINK"),
        ("S-1A", "KITCHEN SINK, ADA"),
        ("S-2", "BAR SINK"),
    ]
    .iter()
    .map(|(t, n)| (t.to_string(), n.to_string()))
    .collect();
    let (copies, report) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &[], &names);
    let mut got: Vec<(String, String)> = copies.iter().map(|c| (c.room.clone(), c.tag.clone())).collect();
    got.sort();
    let accessible = copies.iter().filter(|c| c.tag == "S-1A").count();
    let sinks_in_371 = 2 + copies.iter().filter(|c| c.room == "371" && c.tag.starts_with('S')).count();
    eprintln!("Q6632 copies {} (accessible sinks laid {accessible}, sinks in the accessible unit {sinks_in_371}): {got:?}", copies.len());
    let mut want: Vec<(String, String)> = Vec::new();
    for t in ["WC-1", "L-1", "T-1", "S-2"] {
        want.push(("374".into(), t.into()));
    }
    for r in ["375", "376"] {
        for t in ["WC-1", "L-1", "T-1", "S-1", "S-2"] {
            want.push((r.into(), t.into()));
        }
    }
    want.sort();
    assert_eq!(got, want, "{report:?}");
    // The accessible sink is named as its room's own, the set keeping the standard one.
    let (said, n) = report.iter().find(|(k, _)| k.contains("left out of the set")).expect("the variant is reported");
    assert!(said.contains("\"S-1A\"") && said.contains("\"371\"") && *n == 1, "{report:?}");
    assert!(report.keys().any(|k| k.contains("set [") && !k.contains("S-1A")), "{report:?}");
    // The unit check after the build: one kitchen sink and one bar sink a unit, none off.
    let all: Vec<super::super::readers::ReadDevice> = placed.iter().cloned().chain(copies.iter().cloned()).collect();
    let (sets, off) = unit_plumbing_check(&job, &all, &names);
    eprintln!("Q6632 unit check: {sets:?} off {off:?}");
    assert!(off.is_empty(), "{off:?}");
    assert!(sets.iter().all(|u| u.set.get("sink") == Some(&2)), "{sets:?}");
}

/// Two source rooms, one standard and one variant: as many hold each sink, so the set keeps
/// the one found first and leaves the other to its room, never both.
#[test]
fn a_type_set_keeps_one_of_two_rival_fixtures_of_a_kind() {
    let held = RoomFixtures::new(
        &[],
        &[],
        &[],
        &[("S-1", "KITCHEN SINK"), ("S-1A", "KITCHEN SINK, ADA")].iter().map(|(t, n)| (t.to_string(), n.to_string())).collect(),
        0.0,
    );
    let dv = |tag: &str| super::super::readers::ReadDevice { tag: tag.into(), kind: "plumbing fixture".into(), ..Default::default() };
    let (wc, s1, s1a) = (dv("WC-1"), dv("S-1"), dv("S-1A"));
    let found = vec![vec![([0.0, 0.0], &wc), ([1.0, 0.0], &s1)], vec![([0.0, 0.0], &wc), ([1.0, 0.0], &s1a)]];
    let (set, left) = type_fixture_set(&found, &held);
    let tags: Vec<&str> = set.iter().map(|(_, f)| f.tag.as_str()).collect();
    assert_eq!(tags, vec!["WC-1", "S-1"]);
    assert_eq!(left.iter().map(|f| f.tag.as_str()).collect::<Vec<_>>(), vec!["S-1A"]);
    // Two of a kind every room holds together are both the set's (a kitchen and a bar sink).
    let s2 = dv("S-2");
    let both = vec![vec![([1.0, 0.0], &s1), ([2.0, 0.0], &s2)], vec![([1.0, 0.0], &s1), ([2.0, 0.0], &s2)]];
    assert_eq!(type_fixture_set(&both, &held).0.len(), 2);
}

/// fix-ceiling-heights-from-rcp-rule (Q6512): each room's ceiling height by the rule's order
/// (A-CEILING-HEIGHT). A made-up floor: R-11's own RCP tag says 9'-0" but its type's unit RCP
/// says 8'-6" (before the fix the unit RCP, read last, won); R-12 has only the unit RCP and a
/// section (both 8'-6"), its ceiling type C1 has no height in the legend; R-14's finish
/// schedule names type C2, whose legend gives 8'-0"; R-13 and R-15 have nothing, so they are
/// derived at the assembly's underside, marked inferred.
#[test]
fn room_ceiling_heights_follow_the_rule_order() {
    use super::*;
    use cadaddy_walk3d::CeilingArea;
    let mut sp = cadaddy_walk3d::BuildingSpec::from_json(
        r#"{"version":1,"units_per_foot":12,
                "levels":[{"name":"L1","elevation_ft":0,"height_ft":10,"ceiling_ft":8},{"name":"L2","elevation_ft":10,"height_ft":10,"ceiling_ft":8}],
                "ceiling_types":[{"name":"C1","description":"5/8 GYP BD"},{"name":"C2","height_ft":8.0}],
                "rooms":[
                    {"name":"Suite A","number":"R-11","level":"L1"},
                    {"name":"Suite A","number":"R-12","level":"L1"},
                    {"name":"Store","number":"R-13","level":"L1"},
                    {"name":"Office","number":"R-14","level":"L1","materials":{"ceiling":"C2 GYP BD"}},
                    {"name":"Lounge","number":"R-15","level":"L1","materials":{"ceiling":"C1"}},
                    {"name":"Corridor","level":"L2"},
                    {"name":"Lobby","number":"R-16"}
                ]}"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let area = |room: &str, ft: f64, ty: Option<&str>, src: &str| CeilingArea {
        level: "L1".into(),
        room: Some(room.into()),
        outline: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
        height_ft: ft,
        ceiling_type: ty.map(str::to_string),
        source: Some(src.into()),
        grid: None,
        guess: None,
    };
    let overall = vec![
        area("R-11", 9.0, None, "9'-0\" ceiling tag on SAMPLE FLOOR RCP"),
        area("Corridor", 8.0, None, "8'-0\" ceiling tag on SAMPLE FLOOR RCP"),
    ];
    let typical = vec![
        area("R-11", 8.5, Some("C1"), "8'-6\" ceiling tag on Q-5 SUITE A RCP"),
        area("R-12", 8.5, Some("C1"), "8'-6\" ceiling tag on Q-5 SUITE A RCP"),
    ];
    let measured = vec![(type_words("Suite A", None), 8.5, "8'-6\" measured on Q-6 SUITE A SECTION".to_string())];
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    // R-16's spec record names no level: the rooms stage found it on L1.
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [{"name": "Lobby", "number": "R-16", "level": "L1", "outline": [[0, 0], [100, 0], [100, 100], [0, 100]]}]}));
    }
    assert_eq!(spec_room_levels(&sp, &job).last().cloned().flatten().as_deref(), Some("L1"));
    let (cands, other_level) = room_ceiling_candidates(&sp, &overall, &typical, &measured, &job);
    // The corridor on L2 is not the L1 RCP's corridor.
    assert_eq!(other_level, 1);
    let rule = crate::cmd::ceilheight::Rule::load();
    let room_levels = spec_room_levels(&sp, &job);
    let settled = crate::cmd::ceilheight::settle(&mut sp, &cands, &rule, &room_levels);
    let get = |n: &str| {
        let r = sp.rooms.iter().find(|r| r.number.as_deref() == Some(n)).unwrap_or_else(|| panic!("{n}"));
        (r.ceiling_ft.unwrap_or_default(), r.ceiling_source.clone().unwrap_or_default())
    };
    let (h101, s101) = get("R-11");
    assert_eq!(h101, 9.0, "{s101}");
    assert!(s101.starts_with("room RCP: "), "{s101}");
    let (h102, s102) = get("R-12");
    assert_eq!(h102, 8.5);
    assert!(s102.starts_with("unit RCP: "), "{s102}");
    let (h104, s104) = get("R-14");
    assert_eq!(h104, 8.0);
    assert!(s104.starts_with("ceiling type legend: C2"), "{s104}");
    for n in ["R-13", "R-15"] {
        let (h, src) = get(n);
        // 10' floor to floor less the usual 24" assembly (L2's framing is not read).
        assert!((h - 8.0).abs() < 1e-9, "{n} {h}");
        assert!(src.starts_with("derived: ") && src.contains("inferred") && src.contains("A-CEILING-HEIGHT"), "{src}");
    }
    // L2's corridor: under the roof (no level over it: the usual assembly), not L1's 8'-0" tag.
    let corridor = sp.rooms.iter().find(|r| r.name == "Corridor").and_then(|r| r.ceiling_source.clone()).unwrap_or_default();
    assert!(corridor.starts_with("derived: "), "{corridor}");
    let lobby = sp.rooms.iter().find(|r| r.name == "Lobby").map(|r| (r.ceiling_ft, r.ceiling_source.clone().unwrap_or_default()));
    assert!(lobby.as_ref().is_some_and(|(h, src)| *h == Some(8.0) && src.starts_with("derived: ")), "{lobby:?}");
    assert_eq!(settled.derived.len(), 4);
    assert_eq!(settled.unset, 0);
    // R-11's unit RCP and section disagree with its own tag: reported beside it.
    assert!(settled.disagree.iter().all(|d| d.0 == "R-11") && settled.disagree.len() == 2, "{:?}", settled.disagree);
    let j = settled.to_json();
    assert_eq!(j["by_source"]["room_rcp"], json!(1));
    assert_eq!(j["by_source"]["unit_rcp"], json!(1));
    assert_eq!(j["by_source"]["legend"], json!(1));
    assert_eq!(j["by_source"]["derived"], json!(4));
}
