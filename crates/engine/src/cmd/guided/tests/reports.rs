use super::*;

#[test]
fn explain_works_before_a_job_starts() {
    let mut s = Session::new();
    let one = cmd_explain(&mut s, &json!({"stage": "classify"})).unwrap();
    assert_eq!((one["stage"].as_str(), one["status"].as_str()), (Some("classify"), Some("NotStarted")));
    assert!(one["description"].as_str().is_some_and(|d| !d.is_empty()));
    let all = cmd_explain(&mut s, &json!({})).unwrap();
    assert_eq!(all["stages"].as_array().map(Vec::len), Some(StageName::ALL.len()));
}

/// A made-up two-level job's radio-coverage keynotes (worded unlike any real set): an antenna
/// note (a 6x6x4 box, 3/4" conduit with pull string along the corridor over its gypsum ceiling,
/// a 1-hour wall rating), a riser note (10x10x4 box, 1-1/4" between the floors' riser boxes,
/// floors kept 2-hour) and a power note with no work. On level 1 one antenna marker points at
/// a junction box the plan shows, one at nothing; each level has its riser marker.
#[test]
fn keynotes_build_a_radio_system_its_conduit_its_power_and_what_is_undecided() {
    use cadaddy_walk3d::tags::ElementTag;
    use cadaddy_walk3d::{BuildingSpec, Circulation, CirculationKind, PanelCircuit, PanelSchedule};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    // The plans' symbols in the drawing (sheet E-101 at x 1000.., E-102 at x 5000.., plans at x 0..).
    let mut sym = |x: f64, y: f64| -> String {
        let Ok(d) = s.doc_mut() else { panic!("no drawing") };
        let h = d.add(&Space::Model, Common::default(), EntityKind::Circle(Circle { center: Vec3::new(x, y, 0.0), radius: 3.0 }));
        h.map(|h| h.hex()).unwrap_or_default()
    };
    let dev = |id: &str, kind: &str, level: &str, sheet: &str, symbol: String, plan: [f64; 2]| {
        let mut t = ElementTag {
            id: format!("device:{id}"),
            kind: kind.into(),
            level: level.into(),
            at_ft: [plan[0] / 12.0, plan[1] / 12.0],
            ..Default::default()
        };
        t.set("symbol", symbol, "print");
        t.set("sheet", sheet, "print");
        t
    };
    let tags = vec![
        dev("1", "receptacle", "1", "E-101", sym(1650.0, 300.0), [650.0, 300.0]),
        dev("2", "junction_box", "1", "E-101", sym(2006.0, 128.0), [1006.0, 128.0]),
        dev("3", "receptacle", "2", "E-102", sym(5650.0, 300.0), [650.0, 300.0]),
    ];
    let mut sp = BuildingSpec {
        units_per_foot: 12.0,
        levels: serde_json::from_value(json!([
            {"name": "1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0},
            {"name": "2", "elevation_ft": 10.0, "height_ft": 10.0, "ceiling_ft": 9.0}
        ]))
        .unwrap_or_else(|e| panic!("{e}")),
        tags,
        ..Default::default()
    };
    for l in ["1", "2"] {
        sp.circulation.push(Circulation {
            kind: CirculationKind::Corridor,
            level: l.into(),
            name: "CORRIDOR".into(),
            at: [600.0, 130.0],
            rects: vec![[[0.0, 100.0], [1200.0, 160.0]]],
        });
    }
    sp.ceiling_types = serde_json::from_value(json!([{"name": "GB-1", "kind": "gypsum"}])).unwrap_or_else(|e| panic!("{e}"));
    sp.rcp.ceilings = serde_json::from_value(json!([
        {"level": "1", "outline": [[0, 100], [1200, 100], [1200, 160], [0, 160]], "height_ft": 8.5, "ceiling_type": "GB-1"}
    ]))
    .unwrap_or_else(|e| panic!("{e}"));
    let circuit =
        |n: &str, what: &str| PanelCircuit { number: n.into(), description: what.into(), breaker: "20".into(), poles: 1, ..Default::default() };
    sp.mep.panel_schedules = vec![PanelSchedule {
        panel: "P1".into(),
        source: "E-601".into(),
        circuits: vec![circuit("5", "ABDAL PUMP"), circuit("7", "BDA SYSTEM")],
        ..Default::default()
    }];
    if let Ok(d) = s.doc_mut() {
        d.building_spec = Some(sp.to_json()).into();
        // The junction box the plan shows, as the build made it (linked to its device).
        let mut x = super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "1", cadaddy_doc::Handle(0));
        x.push(cadaddy_doc::RawTag { code: 1000, value: "devid:device:2".into() });
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, cadaddy_geom::Vec2::new(1002.0, 128.0), cadaddy_geom::Vec2::new(1010.0, 128.0), 8.0, 100.0, 104.0);
        d.add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).ok();
        // The receptacle a floor-box note's marker points at, as built.
        let mut x = super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "1", cadaddy_doc::Handle(0));
        x.push(cadaddy_doc::RawTag { code: 1000, value: "devid:device:1".into() });
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, cadaddy_geom::Vec2::new(646.0, 300.0), cadaddy_geom::Vec2::new(654.0, 300.0), 3.0, 0.0, 4.0);
        d.add(&Space::Model, Common { xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).ok();
    }
    let antenna: [&str; 4] = [
        "BDA SYSTEM CEILING ANTENNA. PROVIDE 6\"X6\"X4\" JUNCTION BOX WHERE THE",
        "SYSTEM VENDOR DIRECTS. RUN 3/4\" CONDUIT WITH PULL STRING",
        "ABOVE THE GYPSUM CEILING ALONG THE CORRIDOR. KEEP THE",
        "ONE-HOUR RATING OF WALLS.",
    ];
    let riser: [&str; 2] = [
        "BDA SYSTEM RISER BOX, 10\"X10\"X4\" JUNCTION BOX. RUN 1-1/4\" CONDUIT BETWEEN",
        "EACH FLOOR'S RISER BOX. MAINTAIN 2 HR FIRE RATING OF FLOORS.",
    ];
    let power: [&str; 1] = ["POWER FOR BDA SYSTEM. RUN IT TO THE ROOF AND COORDINATE WITH THE VENDOR."];
    let floor_box: [&str; 1] = ["RUN CONDUIT UNDER SLAB TO THE FLOOR BOX."];
    let notes: Vec<(&str, &[&str])> = vec![("3", &antenna), ("7", &riser), ("9", &power), ("12", &floor_box)];
    let pages = vec![
        (
            "E-101".to_string(),
            keynote_page(1000.0, &notes, &[("3", 2000.0, 130.0), ("3", 1600.0, 130.0), ("7", 1100.0, 130.0), ("12", 1690.0, 320.0)]),
        ),
        ("E-102".to_string(), keynote_page(5000.0, &notes, &[("7", 5104.0, 132.0)])),
    ];
    let mut result = json!({});
    keynote_step(&mut s, &mut job, &pages, &mut result).unwrap_or_else(|e| panic!("{e}"));
    let kn = &result["keynotes"];
    // Every note of each sheet's list, its markers counted.
    assert_eq!(kn["lists"].as_array().map(Vec::len), Some(2), "{kn:#}");
    assert_eq!(kn["lists"][0]["notes"][0]["markers"], json!(2), "{kn:#}");
    assert_eq!(kn["lists"][0]["notes"][2]["builds"], json!(false), "the power note builds nothing: {kn:#}");
    assert_eq!(kn["markers"], json!({"E-101": 4, "E-102": 1}));
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    // The boxes: the junction box the plan shows is the antenna box; the others are added at
    // their markers, each of its kind and size, at the ceiling.
    assert_eq!(sp.tags.iter().find(|t| t.id == "device:2").map(|t| t.kind.as_str()), Some("bda_antenna_box"));
    // That box is a ceiling box: in the ceiling (the level's 9'), not at the wall height the
    // plan's junction box was built at (Q6250).
    assert_eq!(sp.tags.iter().find(|t| t.id == "device:2").and_then(|t| t.fields.get("mount")).map(|f| f.value.as_str()), Some("ceiling"));
    {
        let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
        let jb = d.model.iter().find(|e| super::super::bimlook::made_tag(e, "devid") == Some("device:2")).unwrap_or_else(|| panic!("the box"));
        let cadaddy_doc::EntityKind::Mesh(m) = &jb.kind else { panic!("a mesh") };
        let top = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((top - 108.0).abs() < 1e-6, "its top at the level's 9' ceiling: {top}");
        let p = cadaddy_doc::props::read(&jb.common.xdata);
        assert_eq!(p.get("mounting").map(|v| v.text()), Some("ceiling".to_string()));
        assert_eq!(p.get("mount_height").and_then(|v| v.value.as_f64()), Some(108.0), "{p:?}");
    }
    let mut kinds: Vec<(String, String, String)> =
        sp.mep.equipment.iter().map(|e| (e.level.clone(), e.kind.clone(), e.properties.get("size").cloned().unwrap_or_default())).collect();
    kinds.sort();
    assert_eq!(
        kinds,
        [
            ("1".to_string(), "bda_antenna_box".to_string(), "6\"x6\"x4\"".to_string()),
            ("1".into(), "bda_riser_box".into(), "10\"x10\"x4\"".into()),
            ("2".into(), "bda_riser_box".into(), "10\"x10\"x4\"".into())
        ]
    );
    let riser_box = sp.mep.equipment.iter().find(|e| e.kind == "bda_riser_box" && e.level == "1").unwrap_or_else(|| panic!("riser box"));
    assert!((riser_box.bottom_ft - 8.5).abs() < 1e-9, "at the RCP's ceiling there: {}", riser_box.bottom_ft);
    assert!(riser_box.sources.get("size").is_some_and(|v| v == "E-101 keynote 7") && riser_box.title.contains("RISER BOX"), "{riser_box:?}");
    // The conduit: its own system; a 1-1/4" riser from level 1's box to level 2's; 3/4" from
    // each antenna to the riser box along the corridor, over its hard lid.
    let runs: Vec<&cadaddy_walk3d::MepRun> = sp.mep.runs.iter().filter(|r| r.system == "E-BDA").collect();
    assert!(sp.mep.systems.iter().any(|y| y.name == "E-BDA" && y.show), "{:?}", sp.mep.systems);
    let up: Vec<&&cadaddy_walk3d::MepRun> = runs.iter().filter(|r| r.top_ft.is_some()).collect();
    assert_eq!(up.len(), 1, "{runs:#?}");
    assert_eq!((up[0].level.as_str(), up[0].size_in[0]), ("1", 1.25));
    assert!(up[0].top_ft.is_some_and(|t| (t - 19.0).abs() < 1e-9), "up to level 2's ceiling: {:?}", up[0].top_ft);
    let across: Vec<&&cadaddy_walk3d::MepRun> = runs.iter().filter(|r| r.top_ft.is_none()).collect();
    assert_eq!(across.len(), 2, "{runs:#?}");
    for r in &across {
        assert_eq!(r.size_in[0], 0.75);
        // Along the corridor's lane, square, ending on the riser box.
        assert!(r.points.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 1e-6 || (w[0][1] - w[1][1]).abs() < 1e-6), "{r:?}");
        assert!(r.points.iter().any(|p| (p[1] - 115.0).abs() < 1e-6), "on the corridor's lane: {r:?}");
        assert_eq!(r.points.last(), Some(&[100.0, 130.0]));
        assert!(r.bottoms_ft.iter().all(|b| *b > 8.5), "above the corridor's ceiling: {r:?}");
    }
    // The rated floor the riser passes, rated as the note keeps it (no assembly says).
    let pens = kn["penetrations"].as_array().cloned().unwrap_or_default();
    assert_eq!(pens.len(), 1, "{kn:#}");
    assert_eq!((pens[0]["kind"].as_str(), pens[0]["floor"].as_str(), pens[0]["rating"].as_str()), (Some("floor"), Some("2"), Some("2-hour")));
    assert!(pens[0]["firestop"].as_str().is_some_and(|f| f.contains("1-1/4\"") && f.contains("2-hour")), "{}", pens[0]);
    // Counts per level.
    assert_eq!(kn["by_level"]["1"]["antenna_boxes"], json!(2), "{kn:#}");
    assert_eq!(kn["by_level"]["1"]["riser_boxes"], json!(1));
    assert_eq!(kn["by_level"]["2"]["riser_boxes"], json!(1));
    assert_eq!(kn["by_level"]["1"]["rated_penetrations"], json!(1));
    assert!(kn["by_level"]["1"]["conduit_ft"]["3/4\""].as_f64().is_some_and(|f| f > 100.0), "{kn:#}");
    assert!(kn["hard_lid_ft"]["hard_lid"].as_f64().is_some_and(|f| f > 100.0), "{kn:#}");
    // Its head-end's power from the schedule; where the head-end and the donor antenna go, undecided.
    let parts = &kn["systems"]["BDA"]["parts"];
    assert_eq!(parts[0]["fed_from"], json!("panel P1, circuit 7"), "{kn:#}");
    assert_eq!(parts[0]["power"]["circuits"].as_array().map(Vec::len), Some(1), "not ABDAL PUMP: {kn:#}");
    let undecided: Vec<(&str, &str)> = kn["undecided"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|u| (u["part"].as_str().unwrap_or_default(), u["what"].as_str().unwrap_or_default()))
        .collect();
    assert_eq!(undecided, [("head_end", "location"), ("donor_antenna", "location")], "{kn:#}");
    assert!(kn["undecided"][1]["why"].as_str().is_some_and(|w| w.contains("E-101 keynote 9")), "{kn:#}");
    assert!(job.findings.iter().any(|f| f.description.contains("undecided")), "a finding says so");
    // Each conduit piece built says its note, its route and its pull tape.
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let pieces: Vec<cadaddy_doc::props::Props> = d
        .model
        .iter()
        .filter(|e| super::super::bimlook::made_tag(e, "system") == Some("E-BDA"))
        .map(|e| cadaddy_doc::props::read(&e.common.xdata))
        .collect();
    assert!(!pieces.is_empty());
    assert!(pieces.iter().all(|p| p.get("keynote_sheet").is_some() && p.get("keynote_number").is_some() && p.get("keynote").is_some()), "{pieces:?}");
    // Each box says its note and kind: those added, and the plan's junction box that is one.
    let boxes: Vec<cadaddy_doc::props::Props> = d
        .model
        .iter()
        .filter(|e| {
            super::super::bimlook::made_tag(e, "tag").is_some_and(|t| t.starts_with("BDA-JB-"))
                || super::super::bimlook::made_tag(e, "devid") == Some("device:2")
        })
        .map(|e| cadaddy_doc::props::read(&e.common.xdata))
        .collect();
    assert_eq!(boxes.len(), 4);
    let said = |p: &cadaddy_doc::props::Props, k: &str| p.get(k).map(|v| v.text()).unwrap_or_default();
    let mut box_kinds: Vec<(String, String)> = boxes.iter().map(|p| (said(p, "kind"), said(p, "keynote_number"))).collect();
    box_kinds.sort();
    assert_eq!(
        box_kinds,
        [
            ("bda_antenna_box".to_string(), "3".to_string()),
            ("bda_antenna_box".into(), "3".into()),
            ("bda_riser_box".into(), "7".into()),
            ("bda_riser_box".into(), "7".into())
        ]
    );
    assert!(boxes.iter().all(|p| said(p, "keynote_sheet").starts_with("E-10") && said(p, "keynote").contains("BDA SYSTEM")), "{boxes:?}");
    // A floor-box note's receptacle says its note, and stays a receptacle on its floor.
    let rec = d
        .model
        .iter()
        .find(|e| super::super::bimlook::made_tag(e, "devid") == Some("device:1"))
        .map(|e| cadaddy_doc::props::read(&e.common.xdata))
        .unwrap_or_else(|| panic!("the receptacle"));
    assert_eq!(
        (said(&rec, "keynote_number"), said(&rec, "kind"), said(&rec, "mounting")),
        ("12".to_string(), String::new(), String::new()),
        "{rec:?}"
    );
    assert!(
        pieces.iter().any(|p| p.get("pull_tape").map(|v| v.text()).as_deref() == Some("yes")
            && p.get("route").is_some_and(|r| r.text().contains("along the corridor")))
    );
    // The job's summary carries the counts per level, the power and what is undecided.
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.result = Some(result.clone());
    }
    let sum = keynote_summary(&job);
    for st in job.stages.iter_mut() {
        st.status = StageStatus::Done;
    }
    assert_eq!(job_status_value(&job, None)["keynote_systems"], sum, "the job's status carries it");
    assert_eq!((sum["by_level"]["2"]["riser_boxes"].clone(), sum["rated_penetrations"].clone()), (json!(1), json!(1)), "{sum:#}");
    assert_eq!(sum["fed_from"]["BDA"], json!(["panel P1, circuit 7"]));
    assert_eq!(sum["undecided"].as_array().map(Vec::len), Some(2));
}

/// Q6317: job.report carries the build's unit plumbing check (null before the build).
#[test]
fn the_report_lists_the_units_off_their_plumbing_set() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    assert_eq!(unit_plumbing_summary(&job), Value::Null);
    let check = json!({"types": [{"unit_type": "SUITE TWIN", "rooms": 7, "set": {"tub": 1}, "holding": 6}],
        "rooms_off": [{"room": "672", "level": "6", "missing": ["tub"]}]});
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.result = Some(json!({"devices": {"unit_plumbing": check.clone()}}));
    }
    assert_eq!(unit_plumbing_summary(&job), check);
}

#[test]
fn unplaced_estimated_route_pieces_are_said_apart_from_drawn_runs() {
    let mut unplaced: BTreeMap<(bool, String), (usize, f64)> = BTreeMap::new();
    unplaced.insert((false, "M-201 on Level 1".into()), (2, 30.04));
    unplaced.insert((true, "E-201 on Level 1".into()), (5, 120.0));
    unplaced.insert((true, "E-201 on Level 2 one end".into()), (1, 9.0));
    // M-201's registration puts its run off the plan (Q6679): said so, not as no registration.
    let why: BTreeMap<(bool, String), String> = [(
        (false, "M-201 on Level 1".to_string()),
        "M-201 is registered onto level Level 1's plan (by frame), and that puts this mark off it".to_string(),
    )]
    .into_iter()
    .collect();
    let (lines, out) = unplaced_runs_report(&unplaced, &why);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("  MEP runs not placeable by sheet: M-201 on Level 1: 2 (30 ft)"), "{lines:?}");
    assert!(!lines[0].contains("E-201"), "no estimated piece among the drawn runs: {lines:?}");
    assert!(
        lines[1].starts_with("  estimated circuit route pieces (drawn on no print) not placeable by sheet: E-201 on Level 1: 5 (120 ft)"),
        "{lines:?}"
    );
    assert_eq!(out.len(), 3);
    let what = |w: &str| out.iter().filter(|o| o["where"] == json!(w)).map(|o| o["what"].as_str().unwrap_or("")).collect::<Vec<_>>();
    assert_eq!(what("M-201 on Level 1"), ["mep_runs"]);
    assert_eq!(what("E-201 on Level 2 one end"), ["estimated_circuit_routes"]);
    assert!(out.iter().all(|o| o["why"].as_str().is_some_and(|w| !w.is_empty())));
    assert_eq!(out.iter().find(|o| o["what"] == json!("mep_runs")).map(|o| o["feet"].clone()), Some(json!(30.0)));
    let said = out.iter().find(|o| o["what"] == json!("mep_runs")).and_then(|o| o["why"].as_str()).unwrap_or("");
    assert!(said.starts_with("M-201 is registered onto level Level 1's plan (by frame)") && !said.contains("no registration"), "{said}");
    // Only estimated pieces left out: no line about drawn runs at all.
    let only: BTreeMap<(bool, String), (usize, f64)> = [((true, "E-201 on Level 1".to_string()), (1, 1.0))].into_iter().collect();
    let (lines, _) = unplaced_runs_report(&only, &BTreeMap::new());
    assert!(lines.len() == 1 && lines[0].contains("estimated circuit route pieces"), "{lines:?}");
    assert!(unplaced_runs_report(&BTreeMap::new(), &BTreeMap::new()).0.is_empty());
}

/// The `sequence` goal runs everything through clash detection, then builds the
/// construction sequence onto the model (Q6014 MUST 5).
#[test]
fn sequence_goal_builds_the_sequence_after_clash() {
    let mut s = Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 13, "ceiling_ft": 9, "region": [-1000, -1000, 1000, 1000], "base": [0, 0]}],
            "mep": {
                "systems": [{"name": "M-SUPPLY", "layer": "M-DUCT-SUPP", "kind": "duct", "size_in": [12, 12], "bottom_ft": 10}],
                "runs": [{"system": "M-SUPPLY", "level": "L1", "points": [[0, 120], [480, 120]], "size_in": [12, 12], "bottoms_ft": [10]}]
            }
        }}),
    )
    .unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Sequence);
    assert!(job.stages.iter().all(|st| st.status != StageStatus::Skipped), "every stage runs for a sequence");
    let out = run_clash(&mut s, &mut job).unwrap();
    assert!(out["sequence"]["activities"].as_u64().unwrap_or(0) >= 1, "{out}");
    assert!(out["sequence"].get("list").is_none(), "the summary, not every activity");
    assert!(out["sequence_conflicts"]["ok"].is_boolean(), "{out}");
    assert!(!s.doc().unwrap().schedule4d.as_deref().unwrap_or_default().is_empty(), "the sequence is the drawing's 4D schedule");
    // Other goals don't sequence.
    let mut clash = GuidedJob::new("/tmp/prints", JobGoal::Clash);
    assert!(run_clash(&mut s, &mut clash).unwrap().get("sequence").is_none());
}

/// Q6037: warnings are strings, never char lists.
#[test]
fn job_warnings_are_strings() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![{
        let mut r = region("E-101", "1", "E", "plan", 0.0);
        r.not_built = "no level".to_string();
        r
    }];
    // Add an auto-guard rejected question.
    let q = Question {
        id: "test-q".into(),
        stage: StageName::Classify,
        question: "Is this the right room?".into(),
        why: String::new(),
        choices: vec!["Yes".into(), "No".into()],
        evidence: None,
        default: Some("Yes".into()),
        answer_schema: None,
        answer: Some(Value::String("Rejected".into())),
        answered_by: Some("auto_guard".into()),
        answered_at: None,
        kind: QuestionKind::Doubt,
    };
    if let Some(st) = job.stage_mut(StageName::Classify) {
        st.questions.push(q);
    }
    let warnings = job_warnings(&job, None);
    for w in &warnings {
        if let Some(detail) = w.get("detail") {
            assert!(detail.is_string(), "warning detail must be a string, got: {detail}");
        }
    }
}

/// Q6021 MUST 3: job warnings and done_with_warnings status.
#[test]
fn job_report_warns_on_zero_rooms_and_empty_devices() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    // Rooms stage done with 0 rooms.
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.status = StageStatus::Done;
        st.result = Some(json!({"count": 0, "rooms": []}));
    }
    // Devices stage done with 0 devices.
    if let Some(st) = job.stage_mut(StageName::Devices) {
        st.status = StageStatus::Done;
        st.result = Some(json!({"count": 0}));
    }
    // Mark other stages skipped so is_done() returns true.
    for st in &mut job.stages {
        if st.status == StageStatus::Pending {
            st.status = StageStatus::Skipped;
        }
    }
    assert!(job.is_done());

    let warnings = job_warnings(&job, None);
    assert!(warnings.iter().any(|w| w["warning"] == "0 rooms"), "expected 0-rooms warning: {warnings:?}");
    assert!(warnings.iter().any(|w| w["warning"] == "devices not in model"), "expected devices warning: {warnings:?}");
    assert_eq!(done_status(&job, &warnings), "done_with_warnings");

    // Without warnings: plain "done".
    let empty_warnings: Vec<Value> = Vec::new();
    assert_eq!(done_status(&job, &empty_warnings), "done");
}
