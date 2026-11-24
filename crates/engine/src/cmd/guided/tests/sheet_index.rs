use super::*;

/// The sheets the project manual points a division to are typed specification in the
/// job's sheet lists (Q6295): their level goes, and they are no plans to load.
#[test]
fn the_sheets_a_manual_points_to_are_specifications_not_plans() {
    use super::*;
    use crate::cmd::products::DivisionSheet;
    let pointers = vec![
        DivisionSheet { division: "26".into(), title: "ELECTRICAL".into(), sheet: "QE-41".into() },
        DivisionSheet { division: "22".into(), title: "PLUMBING".into(), sheet: "QP41".into() },
    ];
    let mut index = json!({"sheets": [
        {"number": "QE41", "type": "unknown", "level": "1", "level_source": "default"},
        {"number": "QP41", "type": "cover"},
        {"number": "QE201", "type": "plan", "level": "1"}
    ]});
    let marked = apply_spec_sheets(&pointers, &mut index);
    assert_eq!(marked, ["QE41", "QP41"]);
    let sheets = index["sheets"].as_array().unwrap();
    assert!(is_spec_sheet(&sheets[0]) && is_spec_sheet(&sheets[1]) && !is_spec_sheet(&sheets[2]));
    assert_eq!(sheets[0]["spec_division"], "26 ELECTRICAL");
    assert_eq!(sheets[0]["level"], "", "a specification is on no level");
    assert!(sheets[0].get("level_source").is_none(), "so no level question is asked of it");
    assert_eq!(sheets[2]["type"], "plan");
    assert!(apply_spec_sheets(&pointers, &mut json!({})).is_empty());
}

/// Q6329: a set whose every sheet says it is no plan (a part drawing, schedules, a cover)
/// declines at classify; one sheet that is or may be a plan (by its type, its title, a view on
/// it, its level, an untitled page, a correction) and the set is built as before.
#[test]
fn a_set_with_no_plan_view_is_told_from_one_that_may_have_one() {
    use super::*;
    let job_of = |sheets: Value, pages: Value| {
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
        job.sheets = Some(json!({ "sheets": sheets }));
        job.index = Some(json!({ "pages": pages }));
        job
    };
    let part = json!({"number": "part.pdf#1", "title": "SUPPORT PLATE", "type": "unknown", "level": "", "file": "part.pdf", "page": 1});
    let schedules = json!({"number": "M-601", "title": "MECHANICAL SCHEDULES", "type": "schedule", "level": "", "file": "Set.pdf", "page": 2});
    let cover = json!({"number": "G-001", "title": "COVER SHEET AND SHEET INDEX", "type": "cover", "level": "", "file": "Set.pdf", "page": 1});
    let why = no_plan_views(&job_of(json!([part, schedules, cover]), json!({}))).expect("no plan view");
    assert!(why.starts_with(NO_PLAN_VIEWS), "{why}");
    for named in ["part.pdf#1 \"SUPPORT PLATE\" (unknown)", "M-601 \"MECHANICAL SCHEDULES\" (schedule)", "G-001"] {
        assert!(why.contains(named), "{named} in {why}");
    }
    // Each way a sheet is or may be a plan.
    let with = |o: Value| {
        let mut sh = part.clone();
        if let (Some(a), Some(b)) = (sh.as_object_mut(), o.as_object()) {
            a.extend(b.clone());
        }
        sh
    };
    for (sheet, how) in [
        (with(json!({"type": "plan"})), "typed a plan"),
        (with(json!({"type": "rcp"})), "a ceiling plan"),
        (with(json!({"title": "PARTITION TYPES"})), "the wall legend"),
        (with(json!({"title": "LOWER LEVEL ROOF PLAN"})), "titled as a plan"),
        (with(json!({"title": ""})), "untitled: tried as a plan"),
        (with(json!({"level": "2"})), "on a level"),
        (with(json!({"plan_view": [1.0, 1.0, 20.0, 15.0]})), "a plan view marked on it"),
    ] {
        assert!(no_plan_views(&job_of(json!([sheet, schedules]), json!({}))).is_none(), "{how}");
    }
    // A view on its page titled as a plan.
    let views = json!({"part.pdf#1": {"views": [{"title": "SECTION A"}, {"title": "SECOND FLOOR PLAN"}]}});
    assert!(no_plan_views(&job_of(json!([part, schedules]), views)).is_none(), "a view titled as a plan");
    let views = json!({"part.pdf#1": {"views": [{"title": "SECTION A"}, {"title": "KEY PLAN"}]}});
    assert!(no_plan_views(&job_of(json!([part, schedules]), views)).is_some(), "a key plan is no plan view");
    // A superseded copy and a sheet of the specification have no say; no sheets, no decline
    // (classify's own finding says so).
    let old = with(json!({"type": "plan", "superseded_by": "part.pdf#2"}));
    let spec = with(json!({"type": SPEC_SHEET, "title": "LEVEL 1 PLAN"}));
    assert!(no_plan_views(&job_of(json!([old, spec, schedules]), json!({}))).is_some());
    assert!(no_plan_views(&job_of(json!([]), json!({}))).is_none());
}

/// Q6701: a luminaire schedule's row is a luminaire, whatever its description says of how it
/// is mounted or what it carries (`INSTALLED ONTO JUNCTION BOX`, a receptacle, a sensor); only
/// a lighting kind (an exit sign) names it closer. The same words in a legend's row still name
/// their device, and a plumbing fixture schedule's row is a plumbing fixture.
#[test]
fn a_luminaire_schedules_row_is_a_luminaire_whatever_its_description_mentions() {
    use cadaddy_mepfix::device_types::LegendRow;
    let row = |table: &str, description: &str| LegendRow { table: table.into(), description: description.into() };
    let lum = Some(("luminaire", "IfcLightFixture"));
    for (table, description) in [
        ("LIGHT FIXTURE SCHEDULE", "6\" LED DOWNLIGHT INSTALLED ONTO JUNCTION BOX"),
        ("LIGHT FIXTURE SCHEDULE", "4\" CYLINDER, MOUNTED TO RECESSED JUNCTION BOX"),
        ("LUMINAIRE SCHEDULE", "UNDERCABINET STRIP WITH INTEGRAL RECEPTACLE"),
        ("LIGHTING FIXTURE SCHEDULE", "2X4 TROFFER WITH INTEGRAL OCCUPANCY SENSOR"),
        ("FIXTURE SCHEDULE", "WALL PACK, PHOTOCELL AND SWITCH CONTROLLED"),
    ] {
        assert_eq!(row_kind(&row(table, description), false), lum, "{table}: {description}");
        assert_eq!(kind_of_row(&row(table, description), false).as_deref(), Some("luminaire"), "{table}: {description}");
    }
    assert_eq!(row_kind(&row("LIGHT FIXTURE SCHEDULE", "EXIT SIGN, RED LETTERS"), false), Some(("exit_sign", "IfcLightFixture")));
    assert_eq!(row_kind(&row("SYMBOL LEGEND", "JUNCTION BOX"), false), Some(("junction_box", "IfcJunctionBox")));
    assert_eq!(row_kind(&row("ELECTRICAL LEGEND", "4\" SQUARE JUNCTION BOX, CEILING"), false), Some(("junction_box", "IfcJunctionBox")));
    assert_eq!(
        row_kind(&row("PLUMBING FIXTURE SCHEDULE", "SINK WITH GARBAGE DISPOSER JUNCTION BOX"), false),
        Some(("plumbing fixture", "IfcSanitaryTerminal"))
    );
    assert_eq!(row_kind(&row("FIXTURE SCHEDULE", "MOP SINK"), true), Some(("plumbing fixture", "IfcSanitaryTerminal")), "a plumbing sheet's");
}

#[test]
fn trade_sheets_go_onto_the_plans_the_floors_were_taken_from_when_there_is_no_architecture() {
    // No architectural floor plans: the mechanical plans give the floors (two levels), and the
    // electrical plans are put onto them, as onto architecture's.
    let region = |n: &str, level: &str, disc: &str, kind: &str| SheetRegion {
        number: n.into(),
        level: level.into(),
        discipline: disc.into(),
        kind: kind.into(),
        rect: [0.0, 0.0, 1728.0, 1152.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions = vec![
        region("M-201", "2", "M", "plan"),
        region("M-301", "3", "M", "plan"),
        region("E-201", "2", "E", "enlarged_plan"),
        region("E-301", "3", "E", "enlarged_plan"),
    ];
    // Before Q6284 only an architectural plan let anything be placed.
    assert!(!job.sheet_regions.iter().any(|r| r.kind == "plan" && r.discipline.eq_ignore_ascii_case("A")));
    assert_eq!(placement_discipline(&job).as_deref(), Some("M"));
    assert_eq!(building_levels(&job).len(), 2);
    job.sheet_regions.push(region("A-201", "2", "A", "plan"));
    assert_eq!(placement_discipline(&job).as_deref(), Some("A"));
    job.sheet_regions.clear();
    assert_eq!(placement_discipline(&job), None);

    // The electrical plan E-201 prints the mechanical plan's ten room numbers 300 right and 50
    // up of where M-201 has them: onto M-201 by them.
    let mut s = crate::Session::new();
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        for i in 0..10_u32 {
            let (n, p) = ((201 + i).to_string(), [100.0 + 160.0 * f64::from(i % 5), 200.0 + 300.0 * f64::from(i / 5)]);
            d.add(&Space::Model, common(), EntityKind::Text(text(&n, p[0], p[1], 6.0))).ok();
            d.add(&Space::Model, common(), EntityKind::Text(text(&n, p[0] + 2300.0, p[1] + 50.0, 6.0))).ok();
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [
            {"name": "Level 2", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 8.0, "region": [40, 40, 1400, 1100]},
            {"name": "Level 3", "elevation_ft": 10.0, "height_ft": 10.0, "ceiling_ft": 8.0, "region": [-1.0e9, -1.0e9, -999999999.0, -999999999.0]}
        ],
        "sheets": [
            {"number": "M-201", "discipline": "M", "level": "Level 2", "rect": [0, 0, 1728, 1152]},
            {"number": "E-201", "discipline": "E", "level": "Level 2", "rect": [2000, 0, 3728, 1152]},
            {"number": "E-301", "discipline": "E", "level": "Level 3", "rect": [4000, 0, 5728, 1152]},
            {"number": "M-301", "discipline": "M", "level": "Level 3", "rect": [6000, 0, 7728, 1152]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let (place, log) =
        arch_placer(s.doc().unwrap_or_else(|e| panic!("{e}")), &sp, &[], Vec::new(), &[], "M", &SheetViews::default(), Default::default());
    let q = place([2800.0, 450.0], "Level 2").map(|m| m.apply([2800.0, 450.0]));
    assert!(q.is_some_and(|q| (q[0] - 500.0).abs() < 1.0 && (q[1] - 400.0).abs() < 1.0), "{q:?} {:#?}", log.lock().map(|l| l.clone()));
    let l = log.lock().map(|l| l.clone()).unwrap_or_default();
    assert!(l.iter().any(|v| v["sheet"] == "E-201" && v["method"] == "tags" && v["onto"] == "M-201" && v["residual_units"].is_number()), "{l:#?}");
    // Level 3 has no plan (its outline was never read): nothing lands on it, though its two
    // sheets are drawn alike.
    assert_eq!(place([4500.0, 450.0], "Level 3"), None);
}

#[test]
fn a_view_whose_linework_runs_into_its_neighbours_takes_its_titles_cell() {
    // P-7: four sanitary views in a row along the bottom, two water views over them.
    let sheet = [0.0, 0.0, 2000.0, 1400.0];
    let titles = [[100.0, 50.0], [550.0, 50.0], [1000.0, 50.0], [1450.0, 50.0], [550.0, 600.0], [1000.0, 600.0]];
    let c = title_cell([550.0, 50.0], &titles, sheet).unwrap();
    assert!((c[0] - 510.0).abs() < 1e-9 && (c[2] - 960.0).abs() < 1e-9, "to the next title of its row: {c:?}");
    assert!((c[1] - 22.0).abs() < 1e-9 && (c[3] - 572.0).abs() < 1e-9, "up to the title over it: {c:?}");
    // The last of the row stops at the title block; one with nothing over it runs to the top.
    let last = title_cell([1450.0, 50.0], &titles, sheet).unwrap();
    assert!((last[2] - 1760.0).abs() < 1e-9 && (last[3] - 1400.0).abs() < 1e-9, "{last:?}");
    assert!(title_cell([1.0, 1.0], &titles, [0.0, 0.0, f64::NAN, 1.0]).is_none());
}

#[test]
fn a_plumbing_fixture_sits_on_the_fixture_the_architectural_plan_draws_not_at_its_tag() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let rect = |s: &mut crate::Session, x0: f64, y0: f64, x1: f64, y1: f64| {
        let v = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].iter().map(|p| cadaddy_geom::PolyVertex::new(cadaddy_geom::Vec2::new(p[0], p[1]))).collect();
        let pl = cadaddy_doc::LwPolyline { vertices: v, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false };
        s.doc_mut().unwrap().add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::LwPolyline(pl)).unwrap();
    };
    // A-9, the bath as the architectural plan draws it (inches): a tub across the top, a
    // water closet (its tank against the wall, its bowl), a vanity and its basin with its drain.
    let a_lo = s.doc().unwrap().handseed;
    rect(&mut s, 0.0, 66.0, 60.0, 98.0);
    rect(&mut s, 8.0, 0.0, 28.0, 9.5);
    rect(&mut s, 10.5, 11.0, 25.5, 29.0);
    rect(&mut s, 36.0, 0.0, 84.0, 20.0);
    rect(&mut s, 51.0, 5.0, 69.0, 17.0);
    s.execute("circle", &json!({"center": [60.0, 11.0], "radius": 0.75})).unwrap();
    let a_hi = s.doc().unwrap().handseed;
    // P-9, the plumbing plan over it: its tags set clear of the fixtures, the water
    // closet's over the tub, the lavatory's in the door swing.
    let t = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 4.6})).unwrap();
    };
    t(&mut s, [20.0, 80.0], "WC-7");
    t(&mut s, [40.0, 45.0], "LV-7");
    let p_hi = s.doc().unwrap().handseed;
    let region = |n: &str, discipline: &str| SheetRegion {
        number: n.into(),
        level: "1".into(),
        discipline: discipline.into(),
        kind: "plan".into(),
        rect: [-100.0, -100.0, 200.0, 200.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("A-9", "A"), region("P-9", "P")];
    job.sheet_spans = vec![SheetSpan { sheet: "A-9".into(), lo: a_lo, hi: a_hi }, SheetSpan { sheet: "P-9".into(), lo: a_hi, hi: p_hi }];
    let row = |tag: &str, fixture: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        ..Default::default()
    };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
        rows: vec![row("WC-7", "WATER CLOSET"), row("LV-7", "LAVATORY")],
        extent: [0.0; 4],
        ..Default::default()
    };
    let mut found = plumbing_fixtures(s.doc().unwrap(), &job, &schedule);
    assert_eq!(found.len(), 2, "{found:?}");
    let names: BTreeMap<String, String> = schedule.rows.iter().map(|r| (r.tag.clone(), r.fixture.clone())).collect();
    let rep =
        super::super::fixturefit::fit_fixtures(s.doc().unwrap(), &arch_plan_spans(&job), &names, &mut found, 12.0, super::super::fixturefit::rules());
    let at = |tag: &str| found.iter().find(|f| f.tag == tag).map(|f| f.at).unwrap_or_default();
    let off = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    assert!(off(at("WC-7"), [18.0, 14.5]) <= 6.0, "the water closet on its bowl and tank, not in the tub: {:?}", at("WC-7"));
    assert!(off(at("LV-7"), [60.0, 11.0]) <= 6.0, "the lavatory on its basin, not in the door swing: {:?}", at("LV-7"));
    assert!(rep.fits.iter().all(|f| f.provenance == "drawn" && f.basis.contains("A-9")), "{rep:?}");
}

#[test]
fn a_two_plan_sheet_gives_each_level_its_own_view() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = two_views("A-1A", "A", 0.0);
    job.sheet_regions.extend(two_views("M-1A", "M", 200.0));
    job.sheet_regions.push(region("A-103", "3", "A", "plan", 400.0));
    // What is read on the sheet carries the level of the view it is in.
    let level = |at: [f64; 2]| job.level_at(at).map(|r| r.level.clone());
    assert_eq!(level([50.0, 10.0]).as_deref(), Some("1"));
    assert_eq!(level([50.0, 70.0]).as_deref(), Some("2"));
    assert_eq!(level([250.0, 70.0]).as_deref(), Some("2"));
    assert_eq!(level([450.0, 70.0]).as_deref(), Some("3"));
    // Each level's plan region is its view, not the whole sheet.
    let levels = building_levels(&job);
    let names: Vec<&str> = levels.iter().filter_map(|l| l["name"].as_str()).collect();
    assert_eq!(names, ["Level 1", "Level 2", "Level 3"], "{levels:?}");
    let region_of = |i: usize| [0, 1, 2, 3].map(|k| levels[i]["region"][k].as_f64().unwrap_or(f64::NAN));
    assert_eq!(region_of(0), [0.0, 0.0, 100.0, 40.0]);
    assert_eq!(region_of(1), [0.0, 40.0, 100.0, 80.0]);
    // The readers read each view on its own level, sharing the sheet's imported objects.
    job.sheet_spans = vec![SheetSpan { sheet: "A-1A".into(), lo: 1, hi: 10 }, SheetSpan { sheet: "M-1A".into(), lo: 10, hi: 20 }];
    let refs = job_sheet_refs(&job);
    let m: Vec<_> = refs.iter().filter(|r| r.number == "M-1A").collect();
    assert_eq!(m.len(), 2);
    assert!(m.iter().all(|r| r.span == Some((10, 20)) && r.levels.is_empty()), "{m:?}");
    assert_eq!(m.iter().map(|r| r.view.map(|v| v[1])).collect::<Vec<_>>(), [Some(0.0), Some(40.0)]);
    // The spec's sheet links: one per view, each on its level with its view.
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    add_sheet_links(&mut sp, &job.sheet_regions);
    let links: Vec<_> = sp.sheets.iter().filter(|l| l.number == "M-1A").collect();
    assert_eq!(links.len(), 2, "{:?}", sp.sheets);
    assert_eq!(links.iter().map(|l| l.level.clone().unwrap_or_default()).collect::<Vec<_>>(), ["Level 1", "Level 2"]);
    assert!(links.iter().all(|l| l.view.is_some()));
    // A typical plan (one view of several levels) stays one region feeding each level.
    let typical = SheetRegion { levels: vec!["2".into(), "3".into()], ..region("M-201", "2", "M", "plan", 600.0) };
    let kept = split_view_regions(&cadaddy_doc::Drawing::new_imperial(), vec![typical.clone()], &[true]);
    assert_eq!(kept, vec![typical]);
}

#[test]
fn a_plan_of_uncertain_level_is_asked_never_put_on_level_1() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let sheet = json!({"number": "P-201", "title": "PLUMBING PLAN", "level": "", "level_source": "ask"});
    job.index = Some(json!({"sheets": [sheet.clone()]}));
    job.sheets = Some(json!({"sheets": [sheet.clone()]}));
    let mut r = region("P-201", "", "P", "plan", 0.0);
    r.not_built = not_built_reason("P", "PLUMBING PLAN", "", "ask").to_string();
    assert_eq!(r.not_built, "no level");
    job.sheet_regions = vec![r];
    let codes: Vec<String> = ["1", "2", "R"].iter().map(|c| c.to_string()).collect();
    let mut q = plan_level_question(&mut job, &sheet, &codes);
    assert!(q.question.contains("which level"), "{}", q.question);
    assert_eq!(q.choices, ["Level 1", "Level 2", "Roof", "Not a level plan"]);
    assert_eq!(q.default.as_deref(), Some("Not a level plan"), "auto mode keeps it off every level");
    // Auto mode takes the default: the sheet stays a reference sheet, read as nothing.
    q.answer = Some(json!("Not a level plan"));
    answer_effect(&mut job, &q).unwrap();
    assert_eq!((job.sheet_regions[0].level.as_str(), job.sheet_regions[0].not_built.as_str()), ("", "no level"));
    assert!(job_sheet_refs(&job).iter().all(|r| !r.builds()));
    // The site is no level a plan can be put on.
    q.answer = Some(json!("Level SITE"));
    assert!(answer_effect(&mut job, &q).is_err(), "no level a plan is put on: refused");
    assert_eq!(job.sheet_regions[0].level, "");
    // An answer puts it on that level, and it is built.
    q.answer = Some(json!("Level 2"));
    let (rerun, said) = answer_effect(&mut job, &q).unwrap();
    assert_eq!((rerun, said.as_str()), (Some(StageName::Rooms), "sheet P-201 is level 2"));
    assert_eq!((job.sheet_regions[0].level.as_str(), job.sheet_regions[0].not_built.as_str()), ("2", ""));
    assert_eq!(job.index.as_ref().and_then(|i| i.pointer("/sheets/0/level_source")).and_then(Value::as_str), Some("answer"));
    // In a one-level building it was given that level, to confirm.
    let one = json!({"number": "P-101", "title": "PLUMBING PLAN", "level": "1", "level_source": "default"});
    let q = plan_level_question(&mut job, &one, &codes[..1]);
    assert_eq!(q.default.as_deref(), Some("Level 1"));
    // Its default taken, by a person or by auto mode, is that floor: the plan is built on it.
    for auto in [false, true] {
        let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
        job.sheets = Some(json!({"sheets": [one.clone()]}));
        let mut r = region("P-101", "1", "P", "plan", 0.0);
        r.not_built = not_built_reason("P", "PLUMBING PLAN", "1", "default").to_string();
        assert_eq!(r.not_built, "no level");
        job.sheet_regions = vec![r];
        let mut q = plan_level_question(&mut job, &one, &codes[..1]);
        if auto {
            job.auto = true;
            if let Some(st) = job.stage_mut(StageName::Classify) {
                st.questions.push(q);
            }
            assert_eq!(auto_answer(&mut job, StageName::Classify), 1);
        } else {
            q.answer = Some(json!("Level 1"));
            let (rerun, said) = answer_effect(&mut job, &q).unwrap();
            assert_eq!((rerun, said.as_str()), (Some(StageName::Rooms), "sheet P-101 is level 1"));
        }
        assert_eq!((job.sheet_regions[0].level.as_str(), job.sheet_regions[0].not_built.as_str()), ("1", ""), "auto {auto}");
        assert!(job_sheet_refs(&job).iter().all(|r| r.builds()), "auto {auto}");
    }
}

#[test]
fn a_designator_dotted_to_its_number_is_a_sheet_number() {
    for n in ["S.0", "S.1", "A.2.1", "E-6", "A122", "FP-1.1"] {
        assert!(set_sheet_number(n), "{n}");
    }
    for n in ["", "S.", ".1", "S.X", "drawings.pdf#8", "ABCD.1", "S.123456"] {
        assert!(!set_sheet_number(n), "{n}");
    }
}

#[test]
fn level_name_uses_canonical_names() {
    assert_eq!(level_name("R"), "Roof");
    assert_eq!(level_name("1"), "Level 1");
    assert_eq!(level_name("2"), "Level 2");
    assert_eq!(level_name("B"), "Basement");
    assert_eq!(level_name("B1"), "Basement");
    assert_eq!(level_name("B2"), "Basement 2");
    assert_eq!(level_name("PH"), "Penthouse");
    assert_eq!(level_name("M"), "Mezzanine");
    // Unknown codes pass through.
    assert_eq!(level_name("X"), "X");
}

/// Q6396: a level's plan is the one titled as its floor plan, then the one drawn for it alone,
/// and only then the largest: a plan of two levels read at its 1/8" scale is bigger
/// than the mezzanine's 1/4" floor plan, and is neither it nor the roof plan.
#[test]
fn a_levels_plan_is_its_own_before_the_biggest() {
    let small = [0.0, 0.0, 1500.0, 1000.0];
    let big = [5000.0, 0.0, 8000.0, 2000.0];
    // The mezzanine: its floor plan (titled, one level) over the bigger two-level sheet.
    assert_eq!(level_plan_rect(vec![(big, false, true, 2), (small, true, true, 1)]), Some(small));
    // The roof: its own roof plan over the two-level sheet, however big.
    assert_eq!(level_plan_rect(vec![(big, false, true, 2), (small, false, true, 1)]), Some(small));
    // Plans alike: the largest (a several-view sheet's plan, not its enlarged plans).
    assert_eq!(level_plan_rect(vec![(small, true, true, 1), (big, true, true, 1)]), Some(big));
    assert_eq!(level_plan_rect(Vec::new()), None);
}

#[test]
fn devices_on_a_sheet_of_no_level_or_the_site_are_not_model_elements() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions =
        vec![region("E-101", "1", "E", "plan", 0.0), region("E-201", "", "E", "plan", 200.0), region("E-001", "SITE", "E", "plan", 400.0)];
    let refs = job_sheet_refs(&job);
    assert_eq!(refs.iter().map(|r| r.builds()).collect::<Vec<_>>(), [true, false, false]);
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    add_sheet_links(&mut sp, &job.sheet_regions);
    assert_eq!(sp.sheets.iter().map(|x| x.level.clone()).collect::<Vec<_>>(), [Some("Level 1".to_string()), None, None]);
}

#[test]
fn a_levels_floor_plan_is_its_building_not_its_finish_or_slab_plan() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![
        region("A-11", "1", "A", "plan", 0.0),
        region("A-14", "1", "A", "plan", 200.0),
        region("A-12", "1", "A", "plan", 400.0),
        region("A-21", "2", "A", "plan", 600.0),
        region("A-22", "2", "A", "plan", 800.0),
    ];
    job.index = Some(json!({"sheets": [
        {"number": "A-11", "title": "SLAB PLAN"},
        {"number": "A-14", "title": "FLOOR FINISH PLAN"},
        {"number": "A-12", "title": "FLOOR PLANS - TENANT INTERIORS"},
        {"number": "A-21", "title": "LEVEL 2 PLAN"},
        {"number": "A-22", "title": "LEVEL 2 FURNITURE PLAN"}
    ]}));
    let levels = building_levels(&job);
    let x0: Vec<f64> = levels.iter().filter_map(|l| l["region"][0].as_f64()).collect();
    // Level 1 from the sheet titled its floor plan; level 2, with none so titled, as before
    // (its first plan).
    assert_eq!(x0, [400.0, 600.0], "{levels:?}");
    let kept: Vec<&str> = floor_plans_first(&job, job.sheet_regions.iter().collect()).iter().map(|r| r.number.as_str()).collect();
    assert_eq!(kept, ["A-12", "A-21", "A-22"]);
}

/// Q6676: a storey printed twice as a floor plan (the shell building and its slab on one sheet,
/// the tenant's floor plan on the next) is drafted and built from one plan: its floor plan
/// with no part of the building in its title. The draft took the first plan of the level, the
/// level's region the largest: the wall layers were typed off the shell plan (no face pairs
/// on its wall layer, so every line of it a centreline wall) and built on the floor plan's
/// revision clouds and slab lines.
#[test]
fn a_storey_is_drafted_and_built_from_one_plan_its_floor_plan_not_its_shell_plan() {
    let viewed = |number: &str, x: f64, w: f64, title: &str| {
        let mut r = region(number, "1", "A", "plan", x);
        r.view = Some(SheetView { title: title.into(), rect: [x + 5.0, 5.0, x + 5.0 + w, 75.0] });
        r
    };
    // What the region step chooses among the level's architectural plans.
    let region_of = |job: &GuidedJob| {
        let arch: Vec<&SheetRegion> = job.sheet_regions.iter().filter(|r| r.discipline == "A").collect();
        level_plan_rect(floor_plans_first(job, arch).into_iter().map(|r| plan_rank(job, r)).collect())
    };
    let drafted = |job: &GuidedJob| building_levels(job).first().and_then(|l| l["region"][0].as_f64());
    for (shell_w, plan_w) in [(60.0, 90.0), (90.0, 60.0)] {
        let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
        job.sheet_regions = vec![
            viewed("A-201", 0.0, shell_w, "First Floor Plan- Shell Bldg. and Interior Slab"),
            viewed("A-204", 200.0, plan_w, "First Floor Plan"),
            viewed("A-207", 400.0, 95.0, "First Floor Plan - Finishes"),
        ];
        assert_eq!(drafted(&job), Some(205.0), "drafted from the floor plan (shell {shell_w} wide, plan {plan_w})");
        assert_eq!(region_of(&job).map(|r| r[0]), Some(205.0), "built from the same plan (shell {shell_w} wide, plan {plan_w})");
    }
    // A level whose one floor plan is the shell's is still built from it.
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![viewed("A-201", 0.0, 60.0, "First Floor Plan- Shell Bldg. and Interior Slab")];
    assert_eq!(drafted(&job), Some(5.0));
    assert_eq!(region_of(&job).map(|r| r[0]), Some(5.0));
    // Plans alike: the first, for the draft and the region both.
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![viewed("A-201", 0.0, 60.0, "First Floor Plan"), viewed("A-202", 200.0, 60.0, "First Floor Plan")];
    assert_eq!((drafted(&job), region_of(&job).map(|r| r[0])), (Some(5.0), Some(5.0)));
}

#[test]
fn site_civil_and_levelless_plans_are_never_a_storey() {
    assert_eq!(not_built_reason("C", "DIMENSION CONTROL PLAN", "1", "default"), "site/civil");
    assert_eq!(not_built_reason("L", "PLANTING PLAN", "1", "title"), "site/civil");
    assert_eq!(not_built_reason("A", "ARCHITECTURAL SITE PLAN", "1", "default"), "site/civil");
    assert_eq!(not_built_reason("A", "OVERALL PLAN", "SITE", "title"), "site/civil");
    assert_eq!(not_built_reason("A", "ENLARGED STAIR PLAN", "1", "default"), "no level");
    assert_eq!(not_built_reason("A", "FIRST FLOOR PLAN", "1", "title"), "");

    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let mut site = region("A010", "1", "A", "plan", 0.0);
    site.not_built = "site/civil".into();
    let mut civil = region("C101", "1", "C", "plan", 200.0);
    civil.not_built = "site/civil".into();
    let mut nolevel = region("A100", "1", "A", "plan", 400.0);
    nolevel.not_built = "no level".into();
    job.sheet_regions = vec![site, civil, nolevel, region("A111", "1", "A", "plan", 600.0), region("A112", "2", "A", "plan", 800.0)];
    let levels = building_levels(&job);
    let x0: Vec<f64> = levels.iter().filter_map(|l| l["region"][0].as_f64()).collect();
    assert_eq!(x0, [600.0, 800.0], "Level 1 is A111's, never the site plan's: {levels:?}");
    let report = not_built_sheets(&job);
    assert_eq!(report, ["A010: not built: site/civil", "C101: not built: site/civil", "A100: not built: no level"]);
}

/// Q6383: an answer that is neither one of its question's choices nor a value of the
/// question's kind (a level, an elevation in range, a height, a discipline, a name) is refused
/// with the reason; the question stays open and nothing in the job changes.
#[test]
fn a_junk_answer_is_refused_and_its_question_stays_open() {
    let mut s = Session::new();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let sheet = json!({"number": "P-201", "title": "PLUMBING PLAN", "level": "", "level_source": "ask"});
    job.index = Some(json!({"sheets": [sheet.clone()]}));
    job.sheets = Some(json!({"sheets": [sheet.clone()]}));
    job.sheet_regions = vec![region("P-201", "", "P", "plan", 0.0)];
    let codes: Vec<String> = ["1", "2", "R"].iter().map(|c| c.to_string()).collect();
    let plan = plan_level_question(&mut job, &sheet, &codes);
    let plan_id = plan.id.clone();
    let discipline = ask(&mut job, StageName::Classify, QuestionKind::Doubt, "Sheet P-201: which discipline is it?", None);
    if let Some(st) = job.stage_mut(StageName::Classify) {
        st.questions.push(plan);
    }
    let level = level_question(&mut job, "2", Some(10.0)).id;
    let storey = ask(&mut job, StageName::Levels, QuestionKind::Doubt, "What is the floor-to-floor height for levels 1, 2?", None);
    let room = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 101 'OFFICE' right?", Some("Correct"));
    let symbol = ask(&mut job, StageName::Devices, QuestionKind::Completeness, "Unknown symbol tag 'XQ' printed by 4 symbols", None);
    for st in &mut job.stages {
        st.status = StageStatus::Paused;
        for q in st.questions.iter_mut().chain(st.verify.iter_mut()).filter(|q| q.id == level) {
            q.choices = vec!["Correct".into(), "Wrong name".into(), "Wrong elevation".into()];
        }
    }
    save_job(&mut s, &job).unwrap();
    let long = "\u{e9}".repeat(500);
    let junk = [
        (&plan_id, json!("-99999 ft"), "level"),
        (&plan_id, json!("-9 ft"), "level"),
        (&plan_id, json!(long), "level"),
        (&level, json!({"elevation_ft": -1e9, "name": ""}), "elevation"),
        (&level, json!({"elevation_ft": -1e9, "name": "Mezzanine"}), "elevation"),
        (&level, json!("Wrong elevation: -99999 ft"), "elevation"),
        (&storey, json!("tall"), "height"),
        (&storey, json!("-5 ft"), "height"),
        (&discipline, json!("Electrical engineering"), "discipline"),
        (&room, json!(long), "name"),
        (&symbol, json!({"device_type": long}), "symbol"),
    ];
    for (id, answer, why) in junk {
        let r = cmd_answer(&mut s, &json!({"id": id, "answer": answer}));
        let Err(e) = r else { panic!("{id} {answer} taken: {r:?}") };
        let e = e.to_string();
        assert!(e.contains(why) && e.contains("stays open"), "{id} {answer}: {e}");
        // Refused within a batch too: a warning, the question open.
        let r = cmd_answer(&mut s, &json!({"answers": [{"id": id, "answer": answer}]}));
        assert!(r.is_err(), "{id} {answer}: {r:?}");
    }
    let saved = load_job(&s).unwrap().unwrap();
    let answered: Vec<&str> = saved
        .stages
        .iter()
        .flat_map(|st| st.questions.iter().chain(&st.verify).chain(&st.completeness))
        .filter(|q| q.answer.is_some())
        .map(|q| q.id.as_str())
        .collect();
    assert!(answered.is_empty(), "{answered:?}");
    assert!(saved.level_answers.is_empty() && saved.storey_ft.is_none() && saved.rules.is_empty(), "{:?}", saved.rules);
    assert_eq!(saved.sheet_regions[0].level, "");
    assert!(!saved.audit.iter().any(|a| a.event == "answer"), "nothing recorded");

    // A choice is always taken, and a value of the question's kind is (the level a typed
    // name, an elevation in range, a height).
    let take = |job: &mut GuidedJob, id: &str, answer: Value| {
        let mut q =
            job.stages.iter().flat_map(|st| st.questions.iter().chain(&st.verify).chain(&st.completeness)).find(|q| q.id == id).cloned().unwrap();
        q.answer = Some(answer);
        answer_effect(job, &q)
    };
    assert!(take(&mut job, &level, json!("Wrong elevation")).is_ok());
    assert_eq!(take(&mut job, &plan_id, json!("Not a level plan")).map(|e| e.0), Ok(None));
    assert_eq!(take(&mut job, &plan_id, json!("B1")).map(|e| e.0), Ok(Some(StageName::Rooms)));
    assert_eq!(take(&mut job, &level, json!({"elevation_ft": 14})).map(|e| e.0), Ok(Some(StageName::BimBuild)));
    assert_eq!(take(&mut job, &storey, json!("12'-0\"")).map(|e| e.0), Ok(Some(StageName::BimBuild)));
    assert_eq!(take(&mut job, &discipline, json!("E")).map(|e| e.0), Ok(Some(StageName::Rooms)));
    assert_eq!(take(&mut job, &room, json!("Not a room")).map(|e| e.0), Ok(Some(StageName::Rooms)));
}

/// B7-005: the levels question's answer makes the levels; an answer that doesn't fit its
/// question (a number for text, an empty one, an unknown id) is refused and the job is as
/// it was.
#[test]
fn a_levels_answer_makes_the_levels_and_answers_must_fit_their_question() {
    let mut s = Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let q = Question {
        id: job.next_qid(StageName::Levels),
        stage: StageName::Levels,
        question: "No levels detected. What are the building levels? (e.g. \"1, 2, 3, R\")".into(),
        why: String::new(),
        choices: Vec::new(),
        evidence: None,
        default: Some("1".into()),
        answer_schema: Some(json!({"type": "string"})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Doubt,
    };
    let qid = q.id.clone();
    if let Some(st) = job.stage_mut(StageName::Levels) {
        st.status = StageStatus::Paused;
        st.questions.push(q);
    }
    save_job(&mut s, &job).unwrap();
    for bad_answer in [json!(12345), json!({}), json!(""), json!("   "), json!("<>!")] {
        let e = s.execute("job.answer", &json!({"id": qid, "answer": bad_answer})).expect_err("refused");
        assert!(e.to_string().contains(&qid), "{bad_answer}: {e}");
    }
    let e = s.execute("job.answer", &json!({"id": "Q-levels-999", "answer": "1, 2"})).expect_err("unknown id");
    assert!(e.to_string().contains("not found"), "{e}");
    let job = load_job(&s).unwrap().unwrap();
    assert!(job.stage(StageName::Levels).is_some_and(|st| st.questions.iter().all(|q| q.answer.is_none())), "nothing taken");

    assert_eq!(parse_level_list("1, 2, 3, R"), Some(vec!["Level 1".into(), "Level 2".into(), "Level 3".into(), "Roof".into()]));
    assert_eq!(parse_level_list("Basement; Level 1;Level 1"), Some(vec!["Basement".into(), "Level 1".into()]));
    assert_eq!(parse_level_list(" , "), None);
    let mut job = load_job(&s).unwrap().unwrap();
    let a = apply_answer(&mut job, &qid, json!("1, 2, R"), "agent").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(a.rerun_from, Some(StageName::Levels), "{}", a.effect);
    assert_eq!(job.levels_given, vec!["Level 1", "Level 2", "Roof"]);
    job.storey_ft = Some(12.0);
    let made = levels_from_answer(&mut s, &job).unwrap();
    assert_eq!(made.len(), 3);
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let levels: Vec<(String, f64)> = sp.levels.iter().map(|l| (l.name.clone(), l.elevation_ft)).collect();
    assert_eq!(levels, vec![("Level 1".into(), 0.0), ("Level 2".into(), 12.0), ("Roof".into(), 24.0)]);
}
