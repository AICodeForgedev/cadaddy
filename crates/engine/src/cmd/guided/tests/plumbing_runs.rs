use super::*;

#[test]
fn the_plumbing_plans_stacks_are_risers_where_their_leaders_end() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    // P-7: a two-line label with its leader to the stack, a one-line one, and a label with no
    // leader (no place to put it).
    let t = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 4.6})).unwrap();
    };
    t(&mut s, [100.0, 200.0], "3\" WASTE");
    t(&mut s, [100.0, 193.0], "STACK VENT");
    s.execute("line", &json!({"points": [[98.0, 196.0], [70.0, 160.0]]})).unwrap();
    t(&mut s, [300.0, 200.0], "2\" VENT STACK");
    s.execute("line", &json!({"points": [[298.0, 202.0], [280.0, 240.0]]})).unwrap();
    t(&mut s, [500.0, 200.0], "4\" WASTE STACK");
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-7".into(),
        level: "3".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-7".into(), lo, hi }];
    let stacks = plumbing_stacks(s.doc().unwrap(), &job);
    assert_eq!(stacks.len(), 2, "{stacks:?}");
    let san = stacks.iter().find(|st| st.leg == "SAN").unwrap();
    assert_eq!(san.at, [70.0, 160.0]);
    assert_eq!(san.tag, "3\" WASTE STACK VENT (3\")");
    let vent = stacks.iter().find(|st| st.leg == "V").unwrap();
    assert_eq!(vent.at, [280.0, 240.0]);
    // As risers through the storey: a sanitary system made, each its size, floor to floor.
    let mut sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 3", "elevation_ft": 24.0, "height_ft": 10.0, "ceiling_ft": 8.0}],
        "mep": {"systems": [{"name": "V", "kind": "pipe", "layer": "P-V", "size_in": [2.0, 0.0], "bottom_ft": 10.0}]}
    }))
    .unwrap();
    let placed: Vec<super::super::readers::ReadDevice> = stacks
        .into_iter()
        .map(|mut st| {
            st.level = "Level 3".into();
            st
        })
        .collect();
    assert_eq!(stacks_as_risers(&mut sp, &placed), 2);
    assert!(sp.mep.systems.iter().any(|y| y.name == "SAN"));
    let r = sp.mep.runs.iter().find(|r| r.system == "SAN").unwrap();
    assert_eq!((r.points.len(), r.size_in[0], r.top_ft), (1, 3.0, Some(10.0)));
    assert!(sp.check().iter().all(|i| !i.path.starts_with("mep.runs")), "{:?}", sp.check());
}

#[test]
fn a_keynoted_riser_stands_at_the_symbol_its_bubble_marks_and_reaches_the_floors_its_note_names() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    let t = |s: &mut crate::Session, at: [f64; 2], v: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": v, "height": h})).unwrap();
    };
    let line = |s: &mut crate::Session, pts: &[[f64; 2]]| {
        s.execute("pline", &json!({"points": pts})).unwrap();
    };
    // A circle drawn as a closed polygon of `n` sides (as a print's import makes it).
    let round = |s: &mut crate::Session, c: [f64; 2], r: f64, n: usize| {
        let pts: Vec<[f64; 2]> = (0..n)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
            .collect();
        s.execute("pline", &json!({"points": pts, "closed": true})).unwrap();
    };
    // The sheet's keynote list (its riser notes say where they go, not where they stand), a
    // rule beside its lines (no leader of a label).
    t(&mut s, [1500.0, 1300.0], "PLUMBING KEY NOTES", 15.0);
    t(&mut s, [1500.0, 1280.0], "1.", 9.0);
    t(&mut s, [1515.0, 1280.0], "2\" HOT WATER RISER UP TO THE 3RD FLOOR CEILING", 9.0);
    t(&mut s, [1500.0, 1265.0], "2.", 9.0);
    t(&mut s, [1515.0, 1265.0], "2\" HOT WATER RISER, UP FROM THE 1ST FLOOR", 9.0);
    t(&mut s, [1500.0, 1250.0], "3.", 9.0);
    t(&mut s, [1515.0, 1250.0], "PROVIDE AN ISOLATION VALVE AT EACH BRANCH.", 9.0);
    line(&mut s, &[[1490.0, 1290.0], [1700.0, 1290.0]]);
    // The first floor: bubble 1 by the main's label, whose leader points at the riser circle
    // where the main ends; a fixture's small circle nearer the bubble, nothing pointing at it.
    t(&mut s, [200.0, 300.0], "1", 9.0);
    round(&mut s, [202.7, 304.5], 11.0, 33);
    t(&mut s, [215.0, 301.0], "2\" HW", 9.0);
    line(&mut s, &[[268.0, 304.0], [330.0, 280.0]]);
    round(&mut s, [331.0, 271.0], 1.3, 8);
    line(&mut s, &[[331.0, 272.3], [331.0, 290.0], [800.0, 290.0]]);
    round(&mut s, [240.0, 280.0], 1.3, 8);
    line(&mut s, &[[241.3, 280.0], [262.0, 280.0]]);
    // The third floor: bubble 2, its label's leader to the main's corner; the riser circle
    // where the main turns down to it, the nearest of the circles a pipe ends at.
    t(&mut s, [200.0, 1000.0], "2", 9.0);
    round(&mut s, [202.7, 1004.5], 11.0, 33);
    t(&mut s, [215.0, 1012.0], "2\" HW", 9.0);
    line(&mut s, &[[214.0, 1013.0], [250.0, 991.0]]);
    round(&mut s, [230.0, 975.0], 1.3, 8);
    line(&mut s, &[[230.0, 976.3], [230.0, 990.0], [600.0, 990.0]]);
    round(&mut s, [370.0, 1004.0], 1.3, 8);
    line(&mut s, &[[371.3, 1004.0], [390.0, 1004.0]]);
    // A callout bubble numbered 1 (its sheet's number under it): no keynote's.
    t(&mut s, [900.0, 300.0], "1", 9.0);
    t(&mut s, [896.0, 288.0], "P-601", 9.0);
    round(&mut s, [902.7, 300.0], 16.0, 33);
    let hi = s.doc().unwrap().handseed;
    let region = |level: &str, rect: [f64; 4]| SheetRegion {
        number: "P-104".into(),
        level: level.into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect,
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("1", [0.0, 0.0, 1400.0, 690.0]), region("3", [0.0, 700.0, 1400.0, 1400.0])];
    job.sheet_spans = vec![SheetSpan { sheet: "P-104".into(), lo, hi }];
    let stacks = plumbing_stacks(s.doc().unwrap(), &job);
    assert_eq!(stacks.len(), 2, "two risers, each at its symbol; the list's own lines no label's: {stacks:?}");
    let first = stacks.iter().find(|st| st.level == "1").unwrap();
    assert_eq!((first.leg.as_str(), first.at), ("HW", [331.0, 271.0]), "where the leader points, not the nearer circle: {first:?}");
    assert!(first.tag.contains("UP TO THE 3RD FLOOR CEILING") && first.tag.ends_with("(2\")"), "{first:?}");
    let third = stacks.iter().find(|st| st.level == "3").unwrap();
    assert_eq!((third.leg.as_str(), third.at), ("HW", [230.0, 975.0]), "{third:?}");
    assert!(third.tag.contains("UP FROM THE 1ST"), "{third:?}");
    // As risers: up from the first floor's main to the third floor's ceiling, standing at the
    // third floor plan's symbol there; the third floor's note is that riser, not another.
    let mut sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.5, "ceiling_ft": 8.5, "base": [0.0, 0.0]},
            {"name": "Level 2", "elevation_ft": 10.5, "height_ft": 9.0, "ceiling_ft": 7.5, "base": [0.0, 350.0]},
            {"name": "Level 3", "elevation_ft": 19.5, "height_ft": 9.0, "ceiling_ft": 7.5, "base": [0.0, 700.0]}
        ],
        "mep": {
            "systems": [{"name": "HW", "kind": "pipe", "layer": "P-HW", "size_in": [1.0, 0.0], "bottom_ft": 9.0}],
            "runs": [
                {"system": "HW", "level": "Level 1", "points": [[331.0, 271.0], [331.0, 290.0], [800.0, 290.0]], "size_in": [2.5, 0.0], "bottoms_ft": [9.0, 9.0]},
                {"system": "HW", "level": "Level 3", "points": [[226.0, 972.0], [226.0, 987.0], [600.0, 987.0]], "size_in": [2.5, 0.0], "bottoms_ft": [7.0, 7.0]},
                {"system": "HW", "level": "Level 3", "points": [[232.0, 978.0], [245.0, 978.0]], "size_in": [2.5, 0.0], "bottoms_ft": [7.0]}
            ]
        }
    }))
    .unwrap();
    let placed: Vec<super::super::readers::ReadDevice> = stacks
        .into_iter()
        .map(|mut st| {
            st.level = format!("Level {}", st.level);
            st
        })
        .collect();
    assert_eq!(stacks_as_risers(&mut sp, &placed), 1);
    let risers: Vec<&cadaddy_walk3d::MepRun> = sp.mep.runs.iter().filter(|r| r.top_ft.is_some()).collect();
    assert_eq!(risers.len(), 1, "{risers:?}");
    let r = risers[0];
    assert_eq!((r.level.as_str(), r.points.as_slice(), r.bottoms_ft.as_slice()), ("Level 1", &[[331.0, 271.0]][..], &[9.0][..]));
    assert!(r.top_ft.is_some_and(|t| (t - 27.0).abs() < 1e-9), "to the third floor's ceiling (19.5 + 7.5): {r:?}");
    assert!(r.height_source.contains("Level 3 ceiling"), "{r:?}");
    // Placed 5 in off the third floor's main drawn into the symbol: at the main's end (not the
    // nearer end of a scrap of pipe a foot long).
    assert_eq!(r.storey_points.get("Level 3"), Some(&[226.0, 972.0]), "{r:?}");
    assert!(sp.check().iter().all(|i| !i.path.starts_with("mep.runs")), "{:?}", sp.check());
}

/// Q6981: a plan draws a stack as a point and letters its size. A stack whose note names no
/// floors gets its length from the build (through its storey), so it is inferred, with the rule
/// as its basis, and the takeoff never counts it as pipe the plans draw. A riser whose note names
/// the floors it reaches stays drawn.
#[test]
fn a_stack_lettered_at_a_point_is_inferred_pipe_unless_its_note_names_its_floors() {
    let mut sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0},
            {"name": "Level 3", "elevation_ft": 24.0, "height_ft": 10.0, "ceiling_ft": 8.0}
        ],
        "mep": {"systems": [
            {"name": "V", "kind": "pipe", "layer": "P-V", "size_in": [2.0, 0.0], "bottom_ft": 10.0},
            {"name": "HW", "kind": "pipe", "layer": "P-HW", "size_in": [1.0, 0.0], "bottom_ft": 9.0}
        ]}
    }))
    .unwrap();
    let stack = |tag: &str, leg: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: "P-1".into(),
        level: "Level 1".into(),
        leg: leg.into(),
        kind: cadaddy_mepfix::kind::Kind::PlumbingStackWords,
        ..Default::default()
    };
    let placed =
        vec![stack("3\" VENT UP (3\")", "V", [100.0, 100.0]), stack("2\" HOT WATER RISER UP TO THE 3RD FLOOR CEILING (2\")", "HW", [300.0, 100.0])];
    assert_eq!(stacks_as_risers(&mut sp, &placed), 2);
    let vent = sp.mep.runs.iter().find(|r| r.system == "V").unwrap();
    assert_eq!((vent.size_in[0], vent.top_ft), (3.0, Some(12.0)), "through its storey: {vent:?}");
    let (made, basis) = super::super::super::provenance::of_run(vent);
    assert_eq!(made, cadaddy_walk3d::Made::Inferred, "its length is the build's, not the plan's: {vent:?}");
    assert!(basis.starts_with(STACK_RULE) && basis.contains("lettered at a point on P-1"), "{basis}");
    let riser = sp.mep.runs.iter().find(|r| r.system == "HW").unwrap();
    assert_eq!(riser.top_ft, Some(32.0), "to the third floor's ceiling (24 + 8): {riser:?}");
    assert_eq!(super::super::super::provenance::made_of_run(riser), cadaddy_walk3d::Made::Drawn, "its note names its floors: {riser:?}");
    assert!(!super::super::super::provenance::rule(STACK_RULE).basis.is_empty(), "the rule is in the rules data");
}

/// Q6705: a bare number the fit leaves at its tag (no fixture of its family drawn within
/// reach) on a level whose plans draw the fixtures is a note's number; a lettered tag left so
/// stays, and so does a bare number on a level where nothing was fitted.
#[test]
fn a_bare_number_with_no_fixture_drawn_beside_it_is_a_notes_number() {
    let dv = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        handle: format!("H{tag}{}", at[0]),
        sheet: "P-2".into(),
        kind: "plumbing fixture".into(),
        ..Default::default()
    };
    let fit = |d: &super::super::readers::ReadDevice, level: &str, drawn: bool| super::super::fixturefit::Fit {
        handle: d.handle.clone(),
        tag_at: d.at,
        at: d.at,
        provenance: if drawn { "drawn" } else { "inferred" },
        basis: String::new(),
        outline: None,
        level: level.into(),
        family: "water closet".into(),
        drain: None,
        drain_ends: None,
        facing: None,
    };
    let devices = vec![dv("3", [0.0, 0.0]), dv("3", [50.0, 0.0]), dv("WC-1", [90.0, 0.0]), dv("3", [500.0, 0.0])];
    let fits = vec![
        fit(&devices[0], "Level 1", true),
        fit(&devices[1], "Level 1", false),
        fit(&devices[2], "Level 1", false),
        fit(&devices[3], "Level 2", false),
    ];
    let gone = numbered_marks_off_fixtures(&devices, &fits, 8.0);
    assert_eq!(gone.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1], "{gone:?}");
}

#[test]
fn a_plumbing_fixture_schedule_on_another_trades_sheet_names_the_plumbing_plans_tags() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let t = |s: &mut crate::Session, at: [f64; 2], v: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": v, "height": h})).unwrap();
    };
    // A-601, the architectural schedules sheet: a luminaire schedule (its MARK and FIXTURE
    // columns read like a fixture schedule's) and, beside it, the plumbing fixture schedule.
    let a_lo = s.doc().unwrap().handseed;
    t(&mut s, [100.0, 1000.0], "LIGHT FIXTURE SCHEDULE", 4.0);
    for (x, v) in [(100.0, "MARK"), (120.0, "FIXTURE"), (170.0, "MANUFACTURER")] {
        t(&mut s, [x, 990.0], v, 2.0);
    }
    for (y, mark, what) in [(985.0, "A", "DOWNLIGHT"), (980.0, "B", "WALL SCONCE")] {
        t(&mut s, [100.0, y], mark, 2.0);
        t(&mut s, [118.0, y], what, 2.0);
        t(&mut s, [168.0, y], "MAKER ONE", 2.0);
    }
    t(&mut s, [600.0, 1000.0], "PLUMBING FIXTURE SCHEDULE", 4.0);
    for (x, v) in [(600.0, "TAG"), (620.0, "FIXTURE"), (670.0, "MANUFACTURER")] {
        t(&mut s, [x, 990.0], v, 2.0);
    }
    for (y, tag, what) in [(985.0, "WC-1", "WATER CLOSET"), (980.0, "LV-1", "LAVATORY")] {
        t(&mut s, [600.0, y], tag, 2.0);
        t(&mut s, [618.0, y], what, 2.0);
        t(&mut s, [668.0, y], "MAKER TWO", 2.0);
    }
    let a_hi = s.doc().unwrap().handseed;
    // P-201, the plumbing plan: its fixtures' tags.
    for (x, tag) in [(5100.0, "WC-1"), (5300.0, "LV-1"), (5500.0, "WC-1")] {
        t(&mut s, [x, 100.0], tag, 2.0);
    }
    let p_hi = s.doc().unwrap().handseed;
    let region = |n: &str, discipline: &str, kind: &str, x: f64| SheetRegion {
        number: n.into(),
        level: "2".into(),
        discipline: discipline.into(),
        kind: kind.into(),
        rect: [x, 0.0, x + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("A-601", "A", "schedule", 0.0), region("P-201", "P", "plan", 5000.0)];
    job.sheet_spans = vec![SheetSpan { sheet: "A-601".into(), lo: a_lo, hi: a_hi }, SheetSpan { sheet: "P-201".into(), lo: a_hi, hi: p_hi }];
    let (schedule, _, sheet) = plumbing_schedule_docs(s.doc().unwrap(), &job).expect("the plumbing fixture schedule on A-601");
    let tags: Vec<(&str, &str)> = schedule.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str())).collect();
    assert_eq!(tags, [("WC-1", "WATER CLOSET"), ("LV-1", "LAVATORY")], "not the luminaire schedule beside it");
    assert_eq!(sheet, "A-601");
    let found = plumbing_fixtures(s.doc().unwrap(), &job, &schedule);
    assert_eq!(found.iter().filter(|f| f.sheet == "P-201").count(), 3, "{found:?}");
}

#[test]
fn piped_levels_with_no_fixture_are_a_job_finding() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    fixtureless_finding(&mut job, &json!({"fixture_elements": 0, "fixtureless_levels": {}}), "x");
    assert!(job.findings.is_empty(), "no piped level without fixtures: no finding");
    let report = json!({"fixture_elements": 0, "fixtureless_levels": {"Level 2": {"CW": 120.4, "SAN": 80.0}, "Level 3": {"HW": 40.0}}});
    fixtureless_finding(&mut job, &report, "no plumbing fixture schedule was found (4 pages looked at)");
    let f = job.findings.first().expect("a finding");
    assert!(f.description.contains("No plumbing fixtures") && f.description.contains("2 levels"), "{}", f.description);
    assert!(f.why.contains("Level 2 (CW 120 ft, SAN 80 ft)") && f.why.contains("no plumbing fixture schedule was found"), "{}", f.why);
    assert_eq!(f.severity, 3);
}

/// The pipes an enlarged plan draws in one room of a type go into the other rooms of the type
/// that hold none of that system, laid in as the room's linework lies: a room with its own
/// line of a system keeps it alone, a pipe going on out of the room goes in up to its wall, a
/// main passing by isn't the room's, the room the plan draws gets no second copy, and a room of
/// the name but another size gets none.
#[test]
fn a_level_with_no_water_plan_is_piped_like_the_storey_below_first_then_above() {
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10},
            {"name": "Level 2", "elevation_ft": 10, "height_ft": 10},
            {"name": "Level 3", "elevation_ft": 20, "height_ft": 10},
            {"name": "Level 4", "elevation_ft": 30, "height_ft": 10},
            {"name": "Level 5", "elevation_ft": 40, "height_ft": 10},
        ],
        "mep": {"runs": [
            {"system": "CW", "level": "Level 1", "points": [[0, 0], [10, 0]], "size_in": [2, 0], "bottoms_ft": [9]},
            {"system": "HW", "level": "3", "points": [[0, 0], [10, 0]], "size_in": [2, 0], "bottoms_ft": [9]},
            {"system": "CW", "level": "Level 5", "points": [[0, 0], [10, 0]], "size_in": [2, 0], "bottoms_ft": [9]},
            // Read from a typical room's enlarged plan: no floor's water.
            {"system": "CW", "level": "Level 2", "points": [[0, 0], [10, 0]], "size_in": [2, 0], "bottoms_ft": [9], "source_sheet": "P-99"},
            {"system": "SAN", "level": "Level 4", "points": [[0, 0], [10, 0]], "size_in": [4, 0], "bottoms_ft": [9]},
        ]},
    }))
    .expect("spec");
    let fill = super::super::waterfill::rules();
    let plan = |r: &cadaddy_walk3d::MepRun| r.source_sheet != "P-99";
    let names = |v: Vec<super::super::waterfill::Source>| v.into_iter().map(|s| s.level).collect::<Vec<_>>();
    // Level 4: Level 3 under it (its runs name it "3"), then Level 1; then Level 5 over it.
    assert_eq!(names(water_sources(&sp, &[], "Level 4", &plan, &fill)), ["3", "Level 1", "Level 5"]);
    // Level 2: its own enlarged-plan water is no source; Level 1, then 3 and 5.
    assert_eq!(names(water_sources(&sp, &[], "Level 2", &plan, &fill)), ["Level 1", "3", "Level 5"]);
    // The lowest: only those over it.
    assert_eq!(names(water_sources(&sp, &[], "Level 1", &plan, &fill)), ["3", "Level 5"]);
    assert!(water_sources(&sp, &[], "Mezzanine", &plan, &fill).is_empty(), "no height known: no order");
    assert_eq!(storey_key("Level 12"), "12");
    assert_eq!(storey_key(" roof "), "ROOF");
}

/// fix-water-mains-on-floor-fed-from-below (Q6738): four stacked floors of the same rooms,
/// their plumbing plans drawing the cold and hot water mains on floors 1 and 3 only, and the
/// drainage on all. Floors 1 and 3's plans note (on two lines) that their manifolds serve the
/// floor above too: floors 2 and 4 get no copied mains (the job copied floor 1's onto 2 and
/// floor 3's onto 4). A typical-floor note copies them; no note asks and copies nothing; an
/// answer is taken over the notes.
#[test]
fn a_floor_a_note_says_the_floor_below_feeds_gets_no_copied_water_mains() {
    // Floor k's plan lies 600' east of floor k-1's: six 12' x 15' studios over a 5' corridor.
    let floor_rooms = |k: usize| -> Vec<JobRoom> {
        let x0 = 600.0 * (k - 1) as f64;
        let rect = |x: f64, y: f64, w: f64, h: f64| {
            [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].iter().map(|(a, b)| cadaddy_geom::Vec2::new(a * 12.0, b * 12.0)).collect::<Vec<_>>()
        };
        let mut v: Vec<JobRoom> =
            (0..6).map(|i| ("STUDIO".to_string(), format!("Level {k}"), rect(x0 + 12.0 * i as f64, 5.0, 12.0, 15.0), format!("{k}0{i}"))).collect();
        v.push(("CORRIDOR".into(), format!("Level {k}"), rect(x0, 0.0, 72.0, 5.0), format!("{k}99")));
        v
    };
    let rooms: Vec<JobRoom> = (1..=4).flat_map(floor_rooms).collect();
    let mut runs = Vec::new();
    for k in 1..=4 {
        let x0 = 600.0 * (k - 1) as f64 * 12.0;
        runs.push(json!({"system": "SAN", "level": format!("Level {k}"), "points": [[x0 + 30.0, 120.0], [x0 + 800.0, 120.0]], "size_in": [4, 0], "bottoms_ft": [0]}));
        if k % 2 == 1 {
            for (sys, y) in [("CW", 24.0), ("HW", 36.0)] {
                runs.push(json!({"system": sys, "level": format!("Level {k}"), "points": [[x0 + 12.0, y], [x0 + 852.0, y]], "size_in": [1.5, 0], "bottoms_ft": [9]}));
            }
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1, "units_per_foot": 12,
        "levels": (1..=4).map(|k| json!({"name": format!("Level {k}"), "elevation_ft": 10 * (k - 1), "height_ft": 10})).collect::<Vec<_>>(),
        "mep": {"runs": runs},
    }))
    .expect("spec");
    let fill = super::super::waterfill::rules();
    let floor_plan = |r: &cadaddy_walk3d::MepRun| super::super::waterfill::provenance(r) == super::super::waterfill::DRAWN;
    let plain = |s: &str| s.to_string();
    assert_eq!(levels_without_water(&sp.mep.runs, &floor_plan, &|_: &str| false), ["Level 2", "Level 4"].map(plain));
    // The plumbing plans (one sheet a floor, on the job's drawing), the notes off the plans.
    let mut d = cadaddy_doc::Drawing::default();
    let regions: Vec<SheetRegion> = (1..=4)
        .map(|k| SheetRegion {
            rect: [k as f64 * 10_000.0, 0.0, k as f64 * 10_000.0 + 3_000.0, 2_000.0],
            ..region(&format!("P-10{k}"), &k.to_string(), "P", "plan", 0.0)
        })
        .collect();
    let note = |d: &mut cadaddy_doc::Drawing, k: usize, y: f64, lines: &[&str]| {
        for (i, l) in lines.iter().enumerate() {
            let t = text(l, k as f64 * 10_000.0 + 2_000.0, y - 14.0 * i as f64, 9.0);
            d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Text(t)).ok();
        }
    };
    let ft = |runs: &[cadaddy_walk3d::MepRun]| {
        runs.iter().map(|r| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>()).sum::<f64>() / 12.0
    };
    let water = |notes: &[super::super::waterfill::FeedNote], level: &str, learned: Option<&str>| -> (String, f64) {
        match planless_water(&sp, &rooms, level, notes, learned, &floor_plan, &fill) {
            PlanlessWater::Fed { from, basis } => {
                assert!(basis.contains("P-10") || basis.contains("answer"), "{basis}");
                (format!("fed from {from}"), 0.0)
            }
            PlanlessWater::Copied { derived, .. } => {
                let d = derived.expect("the rooms stack");
                (format!("copied from {}", d.from), ft(&d.runs))
            }
            PlanlessWater::Asked { from } => (format!("asked ({})", from.unwrap_or_default()), 0.0),
        }
    };
    // The manifold floors' notes (wrapped onto two lines): fed from the floor below. CW + HW
    // on floors 2 and 4: 0 ft (the job copied 140 ft onto each).
    let mut manifolds = cadaddy_doc::Drawing::default();
    for k in [1, 3] {
        note(&mut manifolds, k, 1_500.0, &["1. MANIFOLDS ON THIS FLOOR SERVE THIS", "FLOOR AND THE FLOOR ABOVE."]);
    }
    let fed = plumbing_feed_notes(&manifolds, &regions, &fill.feed);
    assert_eq!(fed.len(), 2, "{fed:?}");
    assert_eq!(water(&fed, "Level 2", None), ("fed from Level 1".into(), 0.0));
    assert_eq!(water(&fed, "Level 4", None), ("fed from Level 3".into(), 0.0));
    // No note: asked, nothing copied.
    let none = plumbing_feed_notes(&d, &regions, &fill.feed);
    assert!(none.is_empty(), "{none:?}");
    assert_eq!(water(&none, "Level 2", None), ("asked (Level 1)".into(), 0.0));
    assert_eq!(water(&none, "Level 4", None), ("asked (Level 3)".into(), 0.0));
    // An answer is taken: floor 2 typical of floor 1 (its two mains copied, 70' each where the
    // rooms stack), or fed from it.
    let (how, copied) = water(&none, "Level 2", Some("typical:1"));
    assert_eq!(how, "copied from Level 1");
    assert!(copied > 100.0, "{copied}");
    assert_eq!(water(&none, "Level 2", Some("fed:1")).0, "fed from Level 1");
    // A typical-floor note on floor 1's plan naming floor 2: copied there; floor 4 still asked.
    note(&mut d, 1, 1_000.0, &["DOMESTIC WATER PIPING TYPICAL", "FOR LEVEL 2."]);
    let typical = plumbing_feed_notes(&d, &regions, &fill.feed);
    assert_eq!(typical.len(), 1, "{typical:?}");
    assert_eq!(typical[0].on, ["1"]);
    assert_eq!(water(&typical, "Level 2", None).0, "copied from Level 1");
    assert_eq!(water(&typical, "Level 4", None).0, "asked (Level 3)");
    // The manifold floors' notes beside the typical note: fed from the floor below wins.
    note(&mut d, 1, 1_500.0, &["1. MANIFOLDS ON THIS FLOOR SERVE THIS", "FLOOR AND THE FLOOR ABOVE."]);
    note(&mut d, 3, 1_500.0, &["1. MANIFOLDS ON THIS FLOOR SERVE THIS", "FLOOR AND THE FLOOR ABOVE."]);
    let notes = plumbing_feed_notes(&d, &regions, &fill.feed);
    assert!(notes.iter().any(|n| n.on == ["3"] && n.text.contains("FLOOR ABOVE")), "{notes:?}");
    assert_eq!(water(&notes, "Level 2", None), ("fed from Level 1".into(), 0.0));
    assert_eq!(water(&notes, "Level 4", None), ("fed from Level 3".into(), 0.0));
    // The job's answer is taken over the notes.
    assert_eq!(water(&notes, "Level 4", Some("typical:3")).0, "copied from Level 3");
    // The storeys a note's ABOVE counts by.
    assert_eq!(storeys_by_height(&sp), ["1", "2", "3", "4"].map(plain));
}

/// A water feed question's answer is learned as the floor's rule; its default leaves the
/// mains out and teaches nothing.
#[test]
fn a_water_feed_answer_is_learned_for_its_floor() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    water_feed_question(&mut job, "Level 2", Some("Level 1"), "why");
    water_feed_question(&mut job, "Level 2", Some("Level 1"), "why");
    let qs: Vec<Question> = job.stages.iter().flat_map(|st| st.questions.clone()).filter(|q| q.question.starts_with(WATER_FEED_QUESTION)).collect();
    assert_eq!(qs.len(), 1, "asked once");
    let q = &qs[0];
    assert_eq!(q.default.as_deref(), Some(WATER_FEED_LEAVE));
    assert_eq!(q.choices.len(), 3, "{:?}", q.choices);
    assert_eq!(water_feed_learned(q, &json!(q.choices[0])), Some(("water_feed:2".to_string(), "typical:1".to_string())));
    assert_eq!(water_feed_learned(q, &json!(q.choices[1])), Some(("water_feed:2".to_string(), "fed:1".to_string())));
    assert_eq!(water_feed_learned(q, &json!(WATER_FEED_LEAVE)), None);
}

#[test]
fn a_level_with_sanitary_but_no_water_drawn_is_named() {
    let run = |system: &str, level: &str| cadaddy_walk3d::MepRun {
        system: system.into(),
        level: level.into(),
        points: vec![[0.0, 0.0], [10.0, 0.0]],
        size_in: [2.0, 0.0],
        bottoms_ft: vec![0.0],
        objects: Vec::new(),
        id: String::new(),
        encased: false,
        size_source: "tag".into(),
        height_source: "default".into(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: None,
        source_sheet: "P-9".into(),
        slope_in_per_ft: 0.0,
        made: Default::default(),
        basis: String::new(),
        corrections: Vec::new(),
        storey_points: Default::default(),
    };
    let runs = vec![
        run("SAN", "Level 1"),
        run("CW", "Level 1"),
        run("SAN", "Level 2"),
        run("V", "Level 2"),
        run("HW", "Level 3"),
        run("SAN", "Level 3"),
        run("SAN", "Level 4"),
        // A waste and vent plan read only for its vents: drained there all the same.
        run("V", "Level 5"),
        run("V", "Roof"),
        run("ST", "Roof"),
    ];
    let any = |_: &cadaddy_walk3d::MepRun| true;
    let roof = |l: &str| l == "Roof";
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(levels_without_water(&runs, &any, &roof), names(&["Level 2", "Level 4", "Level 5"]));
    assert!(levels_without_water(&[], &any, &roof).is_empty());
    // All of it read from a typical room's enlarged plan (P-9 here): no floor's water plan.
    let floor_plan = |r: &cadaddy_walk3d::MepRun| r.source_sheet != "P-9";
    assert_eq!(levels_without_water(&runs, &floor_plan, &roof), names(&["Level 1", "Level 2", "Level 3", "Level 4", "Level 5"]));
}

#[test]
fn a_typical_rooms_drawn_pipes_go_into_the_rooms_of_its_type() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // A 144 x 288 room's linework at (x, y): its walls, five lines across and a short one in
    // one corner (so a turn or a mirror can't fit as well).
    let room_lines = |s: &mut crate::Session, x: f64, y: f64| {
        for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
            line(s, [x + a[0], y + a[1]], [x + b[0], y + b[1]]);
        }
        for k in 1..6 {
            line(s, [x, y + 48.0 * f64::from(k)], [x + 144.0, y + 48.0 * f64::from(k)]);
        }
        line(s, [x, y + 24.0], [x + 60.0, y + 24.0]);
    };
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [4234.0 + a[0], a[1]], [4234.0 + b[0], b[1]]);
    }
    room_lines(&mut s, 4534.0, 200.0);
    s.execute("text", &json!({"at": [4534.0, 181.0], "text": "ENLARGED TWIN SUITE", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [4534.0, 172.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    room_lines(&mut s, 4834.0, 200.0);
    s.execute("text", &json!({"at": [4834.0, 181.0], "text": "ENLARGED HALL", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [4834.0, 172.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-9".into(),
        level: "T".into(),
        discipline: "P".into(),
        kind: "enlarged_plan".into(),
        rect: [4234.0, 0.0, 6234.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-9".into(), lo, hi }];
    // Three rooms of the type on the floor's plan (their level written "3").
    for x in [10_000.0, 10_200.0, 10_400.0, 10_600.0, 10_744.0, 11_000.0] {
        room_lines(&mut s, x, 0.0);
    }
    let room =
        |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "3", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        // A fourth of the name twice as wide (a corridor's or a suite's layout): not the type's.
        let wide = json!({"name": "TWIN SUITE", "number": "304", "level": "3", "outline": [[10_600, 0], [10_888, 0], [10_888, 288], [10_600, 288]]});
        // A hall, one on each floor, the same on both: none of the type's pipes go from one
        // to the other.
        let hall = |n: &str, level: &str| json!({"name": "HALL", "number": n, "level": level, "outline": [[11_000, 0], [11_144, 0], [11_144, 288], [11_000, 288]]});
        st.result =
            Some(json!({"rooms": [room("301", 10_000.0), room("302", 10_200.0), room("303", 10_400.0), wide, hall("H3", "3"), hall("H4", "4")]}));
    }
    let run = |system: &str, points: Vec<[f64; 2]>| cadaddy_walk3d::MepRun {
        system: system.into(),
        level: "Level 3".into(),
        points,
        size_in: [2.0, 0.0],
        bottoms_ft: vec![0.0],
        objects: vec!["1A".into()],
        id: "R7".into(),
        encased: false,
        size_source: "tag".into(),
        height_source: "default".into(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: None,
        source_sheet: "P-9".into(),
        slope_in_per_ft: 0.0,
        made: Default::default(),
        basis: String::new(),
        corrections: Vec::new(),
        storey_points: Default::default(),
    };
    let runs = vec![
        // Room 301 as the enlarged plan draws it: waste, vent, and a water line on out to the main.
        run("SAN", vec![[10_020.0, 20.0], [10_020.0, 260.0]]),
        run("V", vec![[10_030.0, 100.0], [10_060.0, 100.0]]),
        run("CW", vec![[10_100.0, 50.0], [10_100.0, 400.0]]),
        // The main along the rooms' walls, its ends outside them all: none of it is a room's.
        run("HW", vec![[9_900.0, -10.0], [11_400.0, -10.0]]),
        // Room 302's own waste line.
        run("SAN", vec![[10_220.0, 30.0], [10_220.0, 200.0]]),
        // Not a pipe.
        run("SA", vec![[10_430.0, 30.0], [10_430.0, 200.0]]),
        // The third floor's hall's water line.
        run("CW", vec![[11_020.0, 20.0], [11_020.0, 260.0]]),
    ];
    let (copies, report) = copy_room_pipes(s.doc().unwrap(), &job, &runs, &|r| r.system != "SA");
    let got: Vec<(String, f64)> = copies.iter().map(|r| (r.system.clone(), (r.points[0][0] / 200.0).floor() * 200.0)).collect();
    assert_eq!(got.len(), 5, "{got:?} {report:?}");
    for want in [("V", 10_200.0), ("CW", 10_200.0), ("SAN", 10_400.0), ("V", 10_400.0), ("CW", 10_400.0)] {
        assert!(got.contains(&(want.0.into(), want.1)), "{want:?} {got:?}");
    }
    // The water line's part in the room, cut at its wall (and the margin round it).
    let cw = copies.iter().find(|r| r.system == "CW" && r.points[0][0] > 10_400.0).unwrap();
    let top = cw.points.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    assert!(top > 288.0 && top <= 288.0 + 18.0 + 7.0, "{:?}", cw.points);
    assert_eq!(cw.bottoms_ft.len(), cw.points.len() - 1);
    assert_eq!(report.values().copied().collect::<Vec<_>>(), vec![2], "{report:?}");
    let san = copies.iter().find(|r| r.system == "SAN").unwrap();
    assert_eq!((san.level.as_str(), san.id.as_str(), san.source_sheet.as_str()), ("Level 3", "", "P-9"));
    for (p, q) in san.points.iter().zip([[10_420.0, 20.0], [10_420.0, 260.0]]) {
        assert!((p[0] - q[0]).abs() < 7.0 && (p[1] - q[1]).abs() < 7.0, "{:?}", san.points);
    }
}

/// Q6317: the units of one type carry one plumbing set; each room holding another is named
/// with what it lacks or holds twice, by the fixtures' kinds (a mirrored or turned unit the
/// same set; a floor drain is no bath fixture).
#[test]
fn units_of_one_type_off_their_plumbing_set_are_named_room_by_room() {
    let (_s, job) = stacked_floors();
    let names: BTreeMap<String, String> =
        [("WC-1", "WATER CLOSET"), ("LAV-1", "LAVATORY"), ("TB-1", "BATHTUB"), ("SH-1", "SHOWER"), ("FD-1", "FLOOR DRAIN")]
            .iter()
            .map(|(t, n)| (t.to_string(), n.to_string()))
            .collect();
    let fixture = |tag: &str, level: &str, room: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        level: level.into(),
        room: room.into(),
        kind: "plumbing fixture".into(),
        ..Default::default()
    };
    let bath = |level: &str, room: &str, x: f64| {
        vec![
            fixture("WC-1", level, room, [x + 20.0, 40.0]),
            fixture("LAV-1", level, room, [x + 100.0, 40.0]),
            fixture("TB-1", level, room, [x + 60.0, 20.0]),
        ]
    };
    let mut devices = Vec::new();
    // 371 booked, 372 by its outline; floor 4's: 471 whole, 472 a water closet read twice.
    devices.extend(bath("Level 3", "371", 10_000.0));
    devices.extend(bath("Level 3", "", 10_200.0));
    devices.extend(bath("Level 4", "471", 30_000.0));
    devices.extend(bath("Level 4", "472", 30_200.0));
    devices.push(fixture("WC-1", "Level 4", "472", [30_230.0, 60.0]));
    // Floor 6: 671 lost its water closet (a floor drain is no bath fixture), 672 has none.
    devices.extend(bath("Level 6", "671", 40_000.0).into_iter().filter(|f| f.tag != "WC-1"));
    devices.push(fixture("FD-1", "Level 6", "671", [40_060.0, 100.0]));
    // ... and holds a shower its type's set has none of.
    devices.push(fixture("SH-1", "Level 6", "671", [40_100.0, 100.0]));
    // 571, turned, has the set: so does the turned unit.
    devices.extend(bath("Level 5", "571", 40_000.0));
    // A receptacle in 672 is no plumbing.
    devices.push(super::super::readers::ReadDevice {
        tag: "A".into(),
        at: [40_220.0, 40.0],
        level: "Level 6".into(),
        room: "672".into(),
        kind: "receptacle".into(),
        ..Default::default()
    });
    let (sets, off) = unit_plumbing_check(&job, &devices, &names);
    let want_set: BTreeMap<String, usize> = [("lavatory", 1), ("tub", 1), ("water closet", 1)].iter().map(|(k, n)| (k.to_string(), *n)).collect();
    assert_eq!(sets, vec![UnitPlumbingSet { unit_type: "SUITE TWIN".into(), rooms: 7, set: want_set.clone(), holding: 4 }], "{off:?}");
    let got: Vec<(&str, Vec<String>, Vec<String>)> = off.iter().map(|o| (o.room.as_str(), o.missing.clone(), o.counts_off.clone())).collect();
    assert_eq!(
        got,
        vec![
            ("472", vec![], vec!["2 water closet (set 1)".to_string()]),
            ("671", vec!["water closet".to_string()], vec!["1 shower (set 0)".to_string()]),
            ("672", vec!["lavatory".to_string(), "tub".to_string(), "water closet".to_string()], vec![]),
        ]
    );
    let line = off.iter().find(|o| o.room == "672").map(UnitPlumbingOff::line).unwrap_or_default();
    assert_eq!(
        line,
        "6 room 672 (SUITE TWIN): no lavatory, tub, water closet (its type's set, held by 4 of 7 rooms: 1 lavatory, 1 tub, 1 water closet)"
    );
    let line = off.iter().find(|o| o.room == "671").map(UnitPlumbingOff::line).unwrap_or_default();
    assert!(line.contains(": no water closet; 1 shower (set 0) (its type's set"), "{line}");
    // No schedule naming the tags: nothing to judge.
    assert_eq!(unit_plumbing_check(&job, &devices, &BTreeMap::new()), (Vec::new(), Vec::new()));
}

#[test]
fn a_rooms_pipes_come_from_its_own_floors_plans_or_the_room_it_stacks_with() {
    let (s, job) = stacked_floors();
    let run = |system: &str, level: &str, points: Vec<[f64; 2]>| cadaddy_walk3d::MepRun {
        system: system.into(),
        level: level.into(),
        points,
        size_in: [2.0, 0.0],
        bottoms_ft: vec![0.0],
        objects: Vec::new(),
        id: String::new(),
        encased: false,
        size_source: "tag".into(),
        height_source: "default".into(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: None,
        source_sheet: "P-9".into(),
        slope_in_per_ft: 0.0,
        made: Default::default(),
        basis: String::new(),
        corrections: Vec::new(),
        storey_points: Default::default(),
    };
    let runs = vec![
        // Floor 3 draws room 371's waste and vent; floor 4 only room 471's vent.
        run("SAN", "Level 3", vec![[10_020.0, 20.0], [10_020.0, 260.0]]),
        run("V", "Level 3", vec![[10_030.0, 100.0], [10_060.0, 100.0]]),
        run("V", "Level 4", vec![[30_120.0, 30.0], [30_120.0, 200.0]]),
    ];
    let (copies, report) = copy_room_pipes(s.doc().unwrap(), &job, &runs, &|_| true);
    let room_of = |r: &cadaddy_walk3d::MepRun| ((r.points[0][0] - 10_000.0) / 200.0).floor() as i64;
    let mut got: Vec<(String, i64, String, String)> =
        copies.iter().map(|r| (r.level.clone(), room_of(r), r.system.clone(), super::super::waterfill::provenance(r).to_string())).collect();
    got.sort();
    let mut want: Vec<(String, i64, String, String)> = [
        // Room 372: floor 3's set.
        ("Level 3", 1, "SAN", "drawn"),
        ("Level 3", 1, "V", "drawn"),
        // Floor 4: its own vent in 472; its waste from the room under each, derived; never floor 3's vent.
        ("Level 4", 100, "SAN", "derived"),
        ("Level 4", 101, "SAN", "derived"),
        ("Level 4", 101, "V", "drawn"),
        // Floor 6 (nothing drawn): the rooms of floor 4 under them, derived.
        ("6", 200, "SAN", "derived"),
        ("6", 200, "V", "derived"),
        ("6", 201, "SAN", "derived"),
        ("6", 201, "V", "derived"),
    ]
    .iter()
    .map(|(l, r, y, p)| (l.to_string(), *r, y.to_string(), p.to_string()))
    .collect();
    want.sort();
    assert_eq!(got, want, "{report:?}");
    let san = copies.iter().find(|r| r.system == "SAN" && room_of(r) == 100).unwrap();
    assert!(san.size_source.starts_with("derived from 3: room 371"), "{}", san.size_source);
    for (p, q) in san.points.iter().zip([[30_020.0, 20.0], [30_020.0, 260.0]]) {
        assert!((p[0] - q[0]).abs() < 1e-6 && (p[1] - q[1]).abs() < 1e-6, "{:?}", san.points);
    }
    // The turned room on floor 5: none.
    assert!(!copies.iter().any(|r| r.points[0][0] >= 40_000.0 && r.points[0][0] < 40_300.0), "{got:?}");
}

/// Q6919: a plumbing note asking for a wall cleanout at the base of each stack puts one at every
/// stack base, not only where a tag is drawn, and never two at one stack (a mirrored room's copy
/// on the other face of the wall they share).
#[test]
fn a_cleanout_note_fits_every_stack_base_once() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    // Two mirrored rooms (inch drawing) sharing the wall x = 240; four waste stacks each, standing
    // on the floor over the under-slab main; a vent stack beside them.
    let mut runs = Vec::new();
    for (x, y) in [(240.0, 60.0), (240.0, 120.0), (60.0, 360.0), (120.0, 360.0), (240.0, 240.0), (240.0, 300.0), (420.0, 360.0), (360.0, 360.0)] {
        runs.push(json!({"system": "SAN", "level": "Level 1", "points": [[x, y]], "size_in": [3, 0], "bottoms_ft": [0], "top_ft": 9, "height_source": "drawn"}));
    }
    runs.push(json!({"system": "V", "level": "Level 1", "points": [[30.0, 360.0]], "size_in": [2, 0], "bottoms_ft": [0], "top_ft": 9}));
    // The plans tag a cleanout at one stack of room A; room B's copy of the template put two at
    // its first stack, one on each face of the shared wall.
    let wco = |id: &str, x: f64, y: f64, status: Option<&str>| {
        let mut f = json!({"type": {"value": "WCO", "source": "plan"}, "device_type": {"value": "plumbing fixture WCO", "source": "plan"}, "symbol": {"value": id, "source": "plan"}});
        if let Some(st) = status {
            f["status"] = json!({"value": st, "source": "rule"});
        }
        json!({"id": format!("device:Level 1:{id}"), "kind": "plumbing_fixture", "level": "Level 1", "at_ft": [x / 12.0, y / 12.0], "fields": f})
    };
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "base": [0, 0]}],
        "mep": {"runs": runs},
        "tags": [wco("1A", 236.0, 60.0, None), wco("1B", 236.0, 240.0, Some("derived")), wco("1C", 244.0, 240.0, Some("derived"))],
    }))
    .expect("spec");
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    // The plumbing plan's general note, wrapped onto two lines.
    job.sheet_regions = vec![SheetRegion { rect: [10_000.0, 0.0, 13_000.0, 2_000.0], ..region("P-101", "1", "P", "plan", 0.0) }];
    for (i, l) in ["3. PROVIDE WALL CLEANOUT AT BASE OF EACH WASTE STACK,", "12 IN ABOVE FLOOR."].iter().enumerate() {
        let t = text(l, 12_000.0, 1_500.0 - 14.0 * i as f64, 9.0);
        s.doc_mut().unwrap().add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Text(t)).ok();
    }
    let out = stack_fittings_step(&mut s, &mut job, None).expect("step");
    let cleanouts = |s: &crate::Session| -> Vec<cadaddy_walk3d::tags::ElementTag> {
        let sp = cadaddy_walk3d::BuildingSpec::from_json(s.doc().unwrap().building_spec.as_deref().unwrap_or("")).expect("model");
        sp.tags.into_iter().filter(|t| t.fields.get("type").is_some_and(|f| f.value == "WCO")).collect()
    };
    let all = cleanouts(&s);
    // Cleanouts = stack bases: 8 (was 3, two of them on one stack).
    assert_eq!(all.len(), 8, "{out}\n{all:#?}");
    assert_eq!(out["fittings"][0]["noted_bases"], 8, "{out}");
    assert_eq!(out["fittings"][0]["removed"], 1, "{out}");
    assert!(all.iter().all(|t| t.fields.get("mount_height_in").is_some_and(|f| f.value == "12")), "{all:#?}");
    assert!(job.findings.iter().any(|f| f.description.contains("8 of 8")), "{:#?}", job.findings);
    // Run again (a rerun of the build): the same.
    stack_fittings_step(&mut s, &mut job, None).expect("step");
    assert_eq!(cleanouts(&s).len(), 8);
}
