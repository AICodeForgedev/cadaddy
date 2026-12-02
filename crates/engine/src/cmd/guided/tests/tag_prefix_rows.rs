//! Q6878: a plumbing plan's fixture tags build their fixtures with no schedule row read for them.

use super::*;

fn plumbing_sheet(job: &mut GuidedJob, number: &str, lo: u64, hi: u64) {
    job.sheet_regions.push(SheetRegion {
        number: number.into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 4000.0, 3000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    job.sheet_spans.push(SheetSpan { sheet: format!("{number}/1"), lo, hi });
}

#[test]
fn tag_letters_are_a_fixture_marks_shape_only() {
    for (tag, want) in [("WC-1", Some("WC")), ("HB2", Some("HB")), ("EWH-3", Some("EWH")), ("LAV-2A", Some("LAV")), ("FD12", Some("FD"))] {
        assert_eq!(fixture_tag_letters(tag), want, "{tag}");
    }
    for tag in ["WC", "WATER", "WC-", "WC-1234", "WC-1AB", "2\" CW", "wc-1", "ABCDE-1", ""] {
        assert_eq!(fixture_tag_letters(tag), None, "{tag}");
    }
}

#[test]
fn a_note_naming_the_letters_names_their_fixture() {
    let names = ["FLOOR DRAIN", "FLOOR SINK", "WATER HEATER", "ELECTRIC WATER HEATER", "HOSE BIBB"];
    let notes = vec![
        "INSTALL TANK TYPE ELECTRIC WATER HEATER (QW-X) ON A STAND.".to_string(),
        "PROVIDE FLOOR SINK (FD-1) AT THE COOLER; SEE DETAIL (3/P-5).".to_string(),
        "ROUTE TO THE NEAREST VENT (V-2).".to_string(),
    ];
    let noted = noted_fixtures(&notes, &names);
    assert_eq!(noted.get("QW").map(|(n, _)| n.as_str()), Some("ELECTRIC WATER HEATER"), "the longest name the words end with: {noted:?}");
    assert_eq!(noted.get("FD").map(|(n, _)| n.as_str()), Some("FLOOR SINK"), "{noted:?}");
    assert!(noted.get("FD").is_some_and(|(_, said)| said == "FLOOR SINK (FD-1)"), "{noted:?}");
    assert!(!noted.contains_key("V"), "words naming no fixture name nothing: {noted:?}");
    assert!(!noted.contains_key("P"), "{noted:?}");
}

/// The plan tags fixtures with no schedule read (and one tag the read schedule lists): every tag
/// of the trade's letters gets its row, inferred with its basis; a note overrides the letters; the
/// sheet's own number, the set's other sheet numbers, a known mark and words are no tags.
#[test]
fn plan_tags_with_no_schedule_row_build_their_fixtures_by_their_letters() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    let t = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 4.5})).unwrap();
    };
    // Two buildings' worth of one plan: water closets in both tag styles, a lavatory, floor
    // drains a note calls floor sinks, hose bibbs, a mark the read schedule lists already.
    for (i, v) in ["WC-1", "WC-1", "WC2", "LAV-1", "FD-1", "FD-1", "HB-1", "UR-3", "QX-9"].iter().enumerate() {
        t(&mut s, [100.0 + 150.0 * i as f64, 400.0], v);
    }
    // Not tags: the sheet's own number, another sheet's number, a size, a word.
    t(&mut s, [3500.0, 100.0], "S-1");
    t(&mut s, [3500.0, 200.0], "P-1");
    t(&mut s, [1000.0, 900.0], "2\" CW");
    t(&mut s, [1000.0, 1000.0], "WC");
    t(&mut s, [1000.0, 1100.0], "PROVIDE FLOOR SINK (FD-X) AT EACH TOILET ROOM.");
    let hi = s.doc().unwrap().handseed;
    plumbing_sheet(&mut job, "P-1", lo, hi);
    job.sheets = Some(json!({"sheets": [{"number": "S-1", "discipline": "S", "type": "plan", "title": "FOUNDATION PLAN"}]}));
    let known: BTreeSet<String> = ["QX-9".to_string(), "UR-3".to_string()].into_iter().collect();
    let rows = rows_by_tag_prefix(s.doc().unwrap(), &job, &known);
    let got: BTreeMap<&str, &str> = rows.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str())).collect();
    let want: BTreeMap<&str, &str> =
        [("FD-1", "FLOOR SINK"), ("HB-1", "HOSE BIBB"), ("LAV-1", "LAVATORY"), ("WC-1", "WATER CLOSET"), ("WC2", "WATER CLOSET")]
            .into_iter()
            .collect();
    assert_eq!(got, want, "{rows:#?}");
    assert!(rows.basis.values().all(|b| b.starts_with(TAG_PREFIX_BASIS)), "{:?}", rows.basis);
    assert!(rows.basis.get("FD-1").is_some_and(|b| b.contains("note") && b.contains("FLOOR SINK (FD-X)")), "{:?}", rows.basis);
    assert!(rows.basis.get("WC-1").is_some_and(|b| b.contains("plumbing.fixture_by_tag_prefix")), "{:?}", rows.basis);
    // The rows build one fixture per tag lettered on the plan.
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: rows.rows.clone(), ..Default::default() };
    let found = plumbing_fixtures(s.doc().unwrap(), &job, &schedule);
    let mut tags: Vec<&str> = found.iter().map(|f| f.tag.as_str()).collect();
    tags.sort_unstable();
    assert_eq!(tags, ["FD-1", "FD-1", "HB-1", "LAV-1", "WC-1", "WC-1", "WC2"], "{found:#?}");
    // One RFI lists them, once however many builds raise it.
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    let id = prefix_rows_rfi(&mut sp, &rows);
    assert!(id.is_some());
    let _ = prefix_rows_rfi(&mut sp, &rows);
    assert_eq!(sp.rfis.len(), 1, "{:?}", sp.rfis);
    assert!(sp.rfis.first().is_some_and(|r| r.issue.contains("WC2 (water closet)") && r.issue.contains("FD-1 (floor sink)")), "{:?}", sp.rfis);
}

/// A tag the read schedule lists keeps its row; only the tags it doesn't list are named by their
/// letters (a schedule that read some rows, not all).
#[test]
fn a_read_schedule_keeps_its_rows_and_only_the_rest_are_inferred() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    for (x, v) in [(100.0, "WC-1"), (300.0, "WC-2"), (500.0, "MS-1")] {
        s.execute("text", &json!({"at": [x, 100.0], "text": v, "height": 3.0})).unwrap();
    }
    let hi = s.doc().unwrap().handseed;
    plumbing_sheet(&mut job, "P-7", lo, hi);
    let known: BTreeSet<String> = ["WC-1".to_string()].into_iter().collect();
    let rows = rows_by_tag_prefix(s.doc().unwrap(), &job, &known);
    let got: Vec<(&str, &str)> = rows.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str())).collect();
    assert_eq!(got, [("MS-1", "MOP SINK"), ("WC-2", "WATER CLOSET")], "{rows:#?}");
    // Not on a plumbing sheet: nothing.
    job.sheet_regions.clear();
    job.sheet_spans = vec![SheetSpan { sheet: "A-101/1".into(), lo, hi }];
    assert!(rows_by_tag_prefix(s.doc().unwrap(), &job, &BTreeSet::new()).rows.is_empty());
}

/// The fixtures their letters named say so in the model: made inferred, the basis, the rule's
/// source; a schedule's row keeps the schedule's.
#[test]
fn an_inferred_rows_fixture_is_marked_inferred_in_the_spec() {
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    for (id, mark) in [("device:1", "WC-1"), ("device:2", "P-1")] {
        let mut t = cadaddy_walk3d::tags::ElementTag { id: id.into(), kind: "plumbing_fixture".into(), ..Default::default() };
        t.set("type", mark, "plan");
        sp.tags.push(t);
    }
    let rows = vec![
        cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: "WC-1".into(), fixture: "WATER CLOSET".into(), ..Default::default() },
        cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: "P-1".into(), fixture: "LAVATORY".into(), ..Default::default() },
    ];
    let inferred: BTreeMap<String, String> = [("WC-1".to_string(), format!("{TAG_PREFIX_BASIS}: WC ..."))].into_iter().collect();
    assert_eq!(super::super::readers::plumbing_onto_fixtures(&mut sp, &rows, &inferred), 2);
    let field = |id: &str, k: &str| sp.tags.iter().find(|t| t.id == id).and_then(|t| t.fields.get(k)).map(|f| (f.value.clone(), f.source.clone()));
    assert_eq!(field("device:1", "made").map(|f| f.0), Some("inferred".to_string()));
    assert!(field("device:1", "basis").is_some_and(|f| f.0.starts_with(TAG_PREFIX_BASIS)));
    assert_eq!(field("device:1", "fixture").map(|f| f.1), Some("rule".to_string()));
    assert_eq!(field("device:2", "fixture").map(|f| f.1), Some("schedule".to_string()));
    assert!(field("device:2", "made").is_none());
}

/// Letters the trade uses for two things: a `WH` tag among hot water, gas and an expansion tank is
/// a water heater; one on an outside wall with cold water only is a wall hydrant, the other reading
/// noted in its basis.
#[test]
fn ambiguous_letters_are_read_by_what_is_lettered_beside_the_tag() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    let t = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 4.0})).unwrap();
    };
    // A mechanical room: two heaters, their pipes and tank lettered by them.
    t(&mut s, [100.0, 100.0], "WH-7");
    t(&mut s, [130.0, 110.0], "1 1/2\" HW");
    t(&mut s, [100.0, 140.0], "WH-8");
    t(&mut s, [80.0, 160.0], "ET-2");
    // Far off along the outside wall: a hydrant with its cold water.
    t(&mut s, [2000.0, 100.0], "WH-9");
    t(&mut s, [2030.0, 110.0], "3/4\" CW");
    let hi = s.doc().unwrap().handseed;
    plumbing_sheet(&mut job, "P-7", lo, hi);
    let rows = rows_by_tag_prefix(s.doc().unwrap(), &job, &BTreeSet::new());
    let got: BTreeMap<&str, &str> = rows.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str())).collect();
    let want: BTreeMap<&str, &str> = [("WH-7", "WATER HEATER"), ("WH-8", "WATER HEATER"), ("WH-9", "WALL HYDRANT")].into_iter().collect();
    assert_eq!(got, want, "{rows:#?}");
    assert!(rows.basis.get("WH-7").is_some_and(|b| b.contains("HW") && b.contains("plumbing.tag_prefix_by_context")), "{:?}", rows.basis);
    assert!(rows.basis.get("WH-9").is_some_and(|b| b.contains("may name a water heater")), "{:?}", rows.basis);
}

/// A numbered equipment mark no schedule lists, lettered on the water, gas and waste plans of one
/// level, is one unit; one plan lettering it twice is two; fixtures are never merged so.
#[test]
fn an_equipment_mark_on_several_plans_of_a_level_is_one_unit() {
    let rows = TagPrefixRows {
        rows: vec![
            cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: "WH-4".into(), fixture: "WATER HEATER".into(), ..Default::default() },
            cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: "WC-3".into(), fixture: "WATER CLOSET".into(), ..Default::default() },
        ],
        ..Default::default()
    };
    let dv = |tag: &str, sheet: &str, level: &str, h: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        sheet: sheet.into(),
        level: level.into(),
        handle: h.into(),
        kind: "plumbing fixture".into(),
        ..Default::default()
    };
    let mut fixtures = vec![
        dv("WH-4", "P-7", "Level 1", "A1"),
        dv("WH-4", "P-8", "Level 1", "A2"),
        dv("WH-4", "P-9", "Level 1", "A3"),
        dv("WH-4", "P-7", "Level 1", "A4"),
        dv("WH-4", "P-17", "Level 2", "A5"),
        dv("WC-3", "P-7", "Level 1", "B1"),
        dv("WC-3", "P-8", "Level 1", "B2"),
    ];
    let gone = one_unit_per_mark(&mut fixtures, &rows);
    let kept: Vec<&str> = fixtures.iter().map(|f| f.handle.as_str()).collect();
    assert_eq!(kept, ["A1", "A4", "A5", "B1", "B2"], "{gone:?}");
    assert_eq!(gone.iter().map(|g| (g.0.as_str(), g.1.as_str())).collect::<Vec<_>>(), [("A2", "A1"), ("A3", "A1")]);
}

/// Q6916: the devices stage reads the plan tags' fixtures, so its count and the model's are one
/// reading: each fixture inferred with its basis, and the rows kept on the job for the build. A
/// mark the set's schedules list (a water heater in an architectural sheet's casework and plumbing
/// fixture schedule, which types no device) is that row's: no fixture is inferred for it.
#[test]
fn the_devices_stage_reads_the_plan_tags_fixtures_and_a_listed_mark_is_none() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    for (x, v) in [(100.0, "WC-4"), (600.0, "WC-4"), (1100.0, "WH-2")] {
        s.execute("text", &json!({"at": [x, 100.0], "text": v, "height": 3.0})).unwrap();
    }
    let hi = s.doc().unwrap().handseed;
    plumbing_sheet(&mut job, "P-7", lo, hi);
    // Before: no schedule names WH-2, so its letters make it a wall hydrant.
    let unlisted = plan_tag_devices(&s, &job, &DeviceCensus::default()).unwrap();
    assert!(unlisted.rows.rows.iter().any(|r| r.tag == "WH-2" && r.fixture == "WALL HYDRANT"), "{:?}", unlisted.rows.rows);
    // A schedule the census read lists it: only the water closets are inferred.
    let census = DeviceCensus { listed_marks: ["WH-2".to_string()].into_iter().collect(), ..Default::default() };
    let read = plan_tag_devices(&s, &job, &census).unwrap();
    let rows: Vec<(&str, &str)> = read.rows.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str())).collect();
    assert_eq!(rows, [("WC-4", "WATER CLOSET")]);
    assert_eq!(read.fixtures.len(), 2, "one fixture per tag lettered: {:#?}", read.fixtures);
    assert!(read.fixtures.iter().all(|f| f.made == "inferred" && f.derived.starts_with(TAG_PREFIX_BASIS) && f.kind == "plumbing fixture".into()));
    assert!(read.left.is_empty(), "{:?}", read.left);
    // A fixture the census read already is no plan tag's fixture either; another trade's device
    // of that mark is left to the build (the plumbing fixture's mark wins there).
    let placed = |kind: &str| super::super::readers::ReadDevice { tag: "WC-4".into(), kind: kind.into(), ..Default::default() };
    let census =
        |kind: &str| DeviceCensus { listed_marks: ["WH-2".to_string()].into_iter().collect(), placed: vec![placed(kind)], ..Default::default() };
    assert!(plan_tag_devices(&s, &job, &census("plumbing fixture")).unwrap().rows.rows.is_empty());
    assert_eq!(plan_tag_devices(&s, &job, &census("receptacle")).unwrap().rows.rows.len(), 1);
    // The job keeps the rows for the build, which reads them back as they were.
    let kept = read.rows.to_job();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept.first().map(|k| k.sheets.clone()), Some(vec!["P-7/1".to_string()]));
    let back = TagPrefixRows::from_job(&kept);
    assert_eq!(back.basis, read.rows.basis);
    assert_eq!(back.rows, read.rows.rows);
}

/// Q6916: a plan tag's fixture the devices stage built whose mark the equipment schedules list
/// by the time of the build is that equipment's: the build leaves it out of the devices with its
/// fate said and drops its row; the others keep their fixtures with their fates.
#[test]
fn a_plan_tag_the_equipment_schedules_list_is_left_to_the_equipment() {
    let mut s = crate::Session::new();
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    sp.mep.equipment.push(cadaddy_walk3d::MepEquipment { tag: "WH-2".into(), kind: "water_heater".into(), ..Default::default() });
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let row = |tag: &str, fixture: &str| PlanTagFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        basis: format!("{TAG_PREFIX_BASIS}: ..."),
        sheets: vec!["P-7/1".into()],
    };
    job.plan_tag_fixtures = vec![row("WC-4", "WATER CLOSET"), row("WH-2", "WALL HYDRANT")];
    job.plan_tag_left = vec![["C3".into(), "C1".into(), "one unit".into()]];
    let dv = |tag: &str, h: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        handle: h.into(),
        kind: "plumbing fixture".into(),
        made: "inferred".into(),
        ..Default::default()
    };
    job.devices = vec![
        dv("WC-4", "C1"),
        dv("WH-2", "C2"),
        super::super::readers::ReadDevice { tag: "WH-2".into(), handle: "C9".into(), kind: "receptacle".into(), ..Default::default() },
    ];
    let rows = plan_tag_rows_for_build(&s, &mut job);
    assert_eq!(rows.rows.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>(), ["WC-4"]);
    assert!(!rows.basis.contains_key("WH-2"));
    let left: Vec<&str> = job.devices.iter().map(|d| d.handle.as_str()).collect();
    assert_eq!(left, ["C1", "C9"], "only the inferred fixture goes");
    assert!(
        job.mark_fates.get("C1").is_some_and(|f| f.object && f.reason.contains("a plumbing fixture tag (WC-4)")),
        "{:?}",
        job.mark_fates.get("C1")
    );
    assert!(job.mark_fates.get("C2").is_some_and(|f| f.reason.contains("equipment schedules")), "{:?}", job.mark_fates.get("C2"));
    assert_eq!(job.mark_fates.get("C3").map(|f| f.same_as.as_str()), Some("C1"));
}
