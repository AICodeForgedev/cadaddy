use super::*;

#[test]
fn a_floor_of_walls_with_almost_no_openings_is_a_finding() {
    use super::*;
    let built = json!({"openings_by_level": [
        {"level": "Level 1", "walls": 400, "doors": 70, "windows": 30},
        {"level": "Level 2", "walls": 480, "doors": 1, "windows": 13},
        {"level": "Level 3", "walls": 30, "doors": 0, "windows": 0},
    ]});
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "X1", "type": "unknown"}, {"number": "A101", "type": "plan"}]}));
    few_openings_findings(&mut job, &built);
    let found: Vec<&JobFinding> = job.findings.iter().filter(|f| f.description.contains("walls but")).collect();
    // Only the floor with hundreds of walls and a handful of openings; not a full one, nor a
    // floor of a few walls (a penthouse, a roof structure).
    assert_eq!(found.len(), 1, "{:?}", job.findings);
    assert!(found[0].description.starts_with("Level 2: 480 walls but 1 doors and 13 windows"), "{}", found[0].description);
    assert!(found[0].why.contains("No architectural floor plan") && found[0].why.contains("1 page(s)"), "{}", found[0].why);
    // With its architectural plan read, the finding says so instead.
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions.push(SheetRegion {
        number: "A102".into(),
        level: "2".into(),
        discipline: "A".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 100.0, 100.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    few_openings_findings(&mut job, &built);
    let f = job.findings.iter().find(|f| f.description.contains("walls but")).map(|f| f.why.clone()).unwrap_or_default();
    assert!(f.contains("architectural floor plan was read"), "{f}");
    // Nothing to read: no finding, no panic.
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    few_openings_findings(&mut job, &json!({"openings_by_level": [{"level": 5, "walls": "x"}, null]}));
    few_openings_findings(&mut job, &json!(null));
    assert!(job.findings.is_empty());
}

#[test]
fn lights_on_the_architects_ceiling_plan_and_not_on_the_electrical_plan_are_flagged_and_built() {
    let (mut s, mut job, mut devices) = architect_objects_set(0);
    let before = devices.len();
    let r =
        architect_objects_step(&mut s, &mut job, &mut devices, &[], "A", &BTreeMap::new(), &SheetViews::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r["legend_rows"], json!(["A-601: RECESSED DOWN LIGHT (light)"]), "{r:#}");
    assert_eq!((r["architect_found"].clone(), r["architect_placed"].clone()), (json!(6), json!(6)), "{r:#}");
    assert_eq!(r["open_groups"], json!(1), "{r:#}");
    assert_eq!(
        r["requirements"]["lights"],
        json!({"requires": ["fixture type", "circuit", "control"], "architect": 6, "completed_by_electrical": 4, "open": 2, "electrical": 4}),
        "{r:#}"
    );
    assert_eq!(r["objects"]["lights"], json!({"architect": 6, "engineer": 4}), "{r:#}");
    assert!(r["lines"][0].as_str().is_some_and(|l| l.contains("SNACK ALCOVE 112") && l.contains("A: 2 on A-601, E: 0 on E-101")), "{r:#}");
    // The room's two lights, built as the architect draws them: inferred, unsure, no circuit,
    // completed by proposal (the nearest light's type and circuit, a switch at the door).
    let added: Vec<_> = devices.iter().skip(before).collect();
    assert_eq!(added.len(), 2, "{added:?}");
    for dv in &added {
        assert!(dv.made == "inferred" && dv.circuit.is_empty() && dv.kind == "luminaire".into() && dv.sheet == "A-601" && dv.tag == "A", "{dv:?}");
        assert!(dv.at[0] > 200.0 && dv.at[0] < 296.0 && dv.at[1] > 500.0 && dv.at[1] < 596.0, "{dv:?}");
        let note = |k: &str| dv.notes.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        assert_eq!(note("confidence"), "unsure");
        assert!(note("proposed_type").starts_with("A (the nearest light's type"), "{dv:?}");
        assert!(note("proposed_circuit").starts_with("L1-7"), "{dv:?}");
        assert!(note("proposed_control").contains("switch"), "{dv:?}");
    }
    // The job's report at the build stage.
    assert!(
        job.findings.iter().any(|f| f.description.contains("no electrical sheet completes") && f.why.contains("SNACK ALCOVE 112")),
        "{:?}",
        job.findings
    );
    // Into the model: two luminaires marked so, and the RFI list.
    super::super::readers::place_devices(&mut s, &devices, "test").unwrap_or_else(|e| panic!("{e}"));
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    let tags: Vec<_> = sp.tags.iter().filter(|t| t.fields.get("confidence").is_some_and(|f| f.value == "unsure")).collect();
    assert_eq!(tags.len(), 2, "{:?}", sp.tags);
    for t in &tags {
        let f = |k: &str| t.fields.get(k).map(|f| f.value.clone()).unwrap_or_default();
        assert_eq!(f("status"), "inferred");
        assert!(f("basis").contains("A-601") && f("basis").contains("no fixture type, circuit, control on any electrical sheet"), "{t:?}");
        assert_eq!(f("device_kind"), "luminaire");
        assert!(f("circuit").is_empty() && f("proposed_circuit").starts_with("L1-7"), "{t:?}");
    }
    // Built: the luminaires carry the mark and the proposal themselves.
    super::super::propfill::rebuild_devices(&mut s, "test").unwrap_or_else(|e| panic!("{e}"));
    let built: Vec<_> = s
        .doc()
        .map(|d| {
            d.model
                .iter()
                .map(|e| cadaddy_doc::props::read(&e.common.xdata))
                .filter(|p| p.get("confidence").is_some_and(|v| v.text() == "unsure"))
                .map(|p| (p.get("status").map(|v| v.text()).unwrap_or_default(), p.get("proposed_circuit").map(|v| v.text()).unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(built.len(), 2, "{built:?}");
    assert!(built.iter().all(|(st, c)| st == "inferred" && c.starts_with("L1-7")), "{built:?}");
    // The RFI list (`rfi.list`; `rfi.read` lists the same once it reads the model's list).
    let read = s.execute("rfi.list", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    let items = read["items"].as_array().cloned().unwrap_or_default();
    let item = items.iter().find(|i| i["about"].as_str().is_some_and(|a| a.contains("SNACK ALCOVE 112"))).unwrap_or_else(|| panic!("{read:#}"));
    assert!(item["issue"].as_str().is_some_and(|i| i.contains("A: 2, E: 0")), "{item:#}");
    assert_eq!(item["sheets"], json!(["A-601", "E-101"]));
    assert_eq!(item["severity"], json!("high"));
    assert!(item["topic"].as_str().is_some_and(|t| t.starts_with(super::super::crossdisc::COMPLETE_TOPIC)), "{item:#}");
    assert_eq!(read["byKind"]["conflict"], json!(1), "{read:#}");
    // Run again (a rebuild): the same one item, not two.
    let mut again: Vec<super::super::readers::ReadDevice> = devices.iter().take(before).cloned().collect();
    architect_objects_step(&mut s, &mut job, &mut again, &[], "A", &BTreeMap::new(), &SheetViews::default()).unwrap_or_else(|e| panic!("{e}"));
    let read = s.execute("rfi.list", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read["byKind"]["conflict"], json!(1), "{read:#}");
}

#[test]
fn an_architects_ceiling_plan_the_electrical_plan_agrees_with_gives_no_finding() {
    let (mut s, mut job, mut devices) = architect_objects_set(2);
    let before = devices.len();
    let r =
        architect_objects_step(&mut s, &mut job, &mut devices, &[], "A", &BTreeMap::new(), &SheetViews::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r["open_groups"], json!(0), "{r:#}");
    assert_eq!(r["requirements"]["lights"]["completed_by_electrical"], json!(6), "{r:#}");
    assert_eq!(r["objects"]["lights"], json!({"architect": 6, "engineer": 6}), "{r:#}");
    assert_eq!(devices.len(), before);
    let read = s.execute("rfi.list", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert!(read["items"].as_array().is_some_and(|v| v.iter().all(|i| !i["topic"].as_str().unwrap_or("").starts_with("complete:"))), "{read:#}");
}

#[test]
fn unread_duct_sizes_and_retraced_runs_are_tidied() {
    let run = |sys: &str, pts: [[f64; 2]; 2], size: [f64; 2], source: &str| cadaddy_walk3d::MepRun {
        system: sys.into(),
        level: "Level 1".into(),
        points: pts.to_vec(),
        size_in: size,
        bottoms_ft: vec![10.0],
        objects: Vec::new(),
        id: String::new(),
        encased: false,
        size_source: source.into(),
        height_source: String::new(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: None,
        source_sheet: "M-1".into(),
        slope_in_per_ft: 0.0,
        made: Default::default(),
        basis: String::new(),
        corrections: Vec::new(),
        storey_points: Default::default(),
    };
    let mut runs = vec![
        run("SA", [[0.0, 0.0], [100.0, 0.0]], [12.0, 10.0], "tag"),
        run("SA", [[0.0, 50.0], [100.0, 50.0]], [14.0, 10.0], "tag"),
        run("SA", [[0.0, 90.0], [100.0, 90.0]], [10.0, 8.0], "tag"),
        // Two unrelated lines measured as one duct, then the same segment traced back.
        run("SA", [[200.0, 0.0], [300.0, 0.0]], [60.0, 12.0], "default"),
        run("SA", [[301.0, 2.0], [199.0, -1.0]], [60.0, 12.0], "default"),
        // A sensible unread size stays.
        run("SA", [[400.0, 0.0], [500.0, 0.0]], [10.0, 8.0], "default"),
    ];
    let (sized, dropped) = tidy_runs(&mut runs, 12.0, &BTreeSet::from(["SA".to_string()]));
    assert_eq!((sized, dropped), (2, 1));
    assert_eq!(runs.len(), 5);
    assert_eq!(runs[3].size_in, [12.0, 10.0], "the median tagged size");
    assert_eq!(runs[4].size_in, [10.0, 8.0]);

    // Q6716: a waste plan's labelled branches (6" and 3") and its building drain drawn 8"
    // wide whose own label wasn't attached: the drain stays 8", never the tags' median, and
    // an unsized pipe isn't cut down to its level's tags either.
    let mut pipes = vec![
        run("SAN", [[0.0, 0.0], [100.0, 0.0]], [6.0, 0.0], "tag"),
        run("SAN", [[0.0, 50.0], [100.0, 50.0]], [6.0, 0.0], "tag"),
        run("SAN", [[0.0, 90.0], [100.0, 90.0]], [3.0, 0.0], "tag"),
        run("SAN", [[200.0, 0.0], [300.0, 0.0]], [8.0, 0.0], "drawn width"),
        run("V", [[0.0, 120.0], [100.0, 120.0]], [2.0, 0.0], "tag"),
        run("V", [[200.0, 120.0], [300.0, 120.0]], [4.0, 0.0], "default"),
    ];
    let (sized, dropped) = tidy_runs(&mut pipes, 12.0, &BTreeSet::from(["SA".to_string()]));
    assert_eq!((sized, dropped), (1, 0));
    assert_eq!(pipes[3].size_in, [8.0, 0.0], "the drawn building drain keeps its size");
    assert!(pipes[3].corrections.is_empty());
    // A pressure (or vent) pipe measured larger than every tag of its level is still two lines
    // measured as one: cut to its tags, the size it was read at kept beside it.
    assert_eq!(pipes[5].size_in, [2.0, 0.0]);
    let c = pipes[5].corrections.first().expect("the resize is recorded");
    assert_eq!((c.key.as_str(), c.design.as_str(), c.corrected.as_str()), ("size", "4\" (default)", "2\""));
    assert_eq!(runs[3].corrections.len(), 1, "a duct's resize is recorded too");
}

/// Q6172: the build notes what it left out and why, by the mark's handle.
#[test]
fn a_left_out_mark_keeps_the_builds_reason() {
    let (mut s, mut job, _) = inventory_job();
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let dv = job.devices.iter().find(|dv| dv.tag == "F").cloned().unwrap_or_else(|| panic!("no F"));
    fate(&mut job, &dv.handle, MarkFate::left_out("receptacle", super::super::inventory::NOT_PLACEABLE, "its sheet doesn't line up"));
    let inv = job_inventory(&s, &job);
    let m = inv.marks.iter().find(|m| m.handle == dv.handle).unwrap_or_else(|| panic!("no mark"));
    assert_eq!((m.object, m.status.as_str(), m.reason.as_str()), (true, super::super::inventory::NOT_PLACEABLE, "its sheet doesn't line up"));
    // The other devices built nothing and say nothing: unexplained, not hidden.
    assert!(inv.marks.iter().any(|m| m.object && m.status == super::super::inventory::UNEXPLAINED));
}

/// A panel the gear step lays out after the build, under a vent already built: the vent is
/// offset past it, its drawn route kept, its old piece replaced by the one on its new route.
#[test]
fn gear_laid_out_after_the_build_has_the_pipe_through_its_space_offset_and_built_again() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let spec = json!({
        "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "mep": {
            "systems": [{"name": "V", "layer": "P-VENT", "kind": "pipe", "size_in": [2, 0], "bottom_ft": 8.5}],
            "runs": [{"system": "V", "level": "L1", "points": [[0.0, 48.0], [200.0, 48.0]], "size_in": [2, 0], "bottoms_ft": [8.5], "id": "V1"}]
        }
    });
    s.execute("bspec.set", &json!({"spec": spec, "replace": true})).unwrap_or_else(|e| panic!("{e}"));
    s.execute("model.build", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    let segments = |s: &crate::Session| -> Vec<cadaddy_doc::props::Props> {
        let Ok(d) = s.doc() else { panic!("no drawing") };
        d.model
            .iter()
            .filter(|e| super::super::bimlook::made_tag(e, "mepid").is_some_and(|m| m.ends_with("/segment")))
            .map(|e| cadaddy_doc::props::read(&e.common.xdata))
            .collect()
    };
    assert_eq!(segments(&s).len(), 1);
    let Ok((mut sp, true)) = super::super::bspec::current(&s, "test") else { panic!("stored spec") };
    sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
        tag: "PL".into(),
        kind: "panel".into(),
        level: "L1".into(),
        min: [90.0, 44.0],
        max: [110.0, 48.0],
        bottom_ft: 4.5,
        height_ft: 2.0,
        ..Default::default()
    });
    s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
    let tags: BTreeSet<String> = ["PL".to_string()].into_iter().collect();
    gear_space_after_layout(&mut s, &mut job, &mut sp, &tags).unwrap_or_else(|e| panic!("{e}"));
    // The step's own spec holds the correction (it stores it again after).
    assert!(sp.mep.runs[0].corrections.iter().any(|c| c.key == "route"));
    let after = segments(&s);
    assert_eq!(after.len(), 1, "the old piece is gone, the run built once on its new route");
    assert!(after[0].get("design:route").is_some() && after[0].get("correction:route").is_some(), "{:?}", after[0]);
    let Ok((sp, true)) = super::super::bspec::current(&s, "test") else { panic!("stored spec") };
    let r = &sp.mep.runs[0];
    assert!(r.points.len() > 2 && r.corrections.iter().any(|c| c.key == "route"), "{r:?}");
    assert!(job.findings.iter().any(|f| f.description.contains("gear laid out or moved after the build")), "{:?}", job.findings);
}

/// Q6874: every door schedule row is one door; the report gives the rows, how many a built door
/// carries the mark of, the missing ones (and whether a plan tags them) and the doors no row
/// names (a mark of none, or no mark).
#[test]
fn the_door_schedule_is_told_against_the_doors_built() {
    let row = |m: &str, kind: cadaddy_walk3d::FamilyKind| cadaddy_walk3d::ScheduleRow {
        kind,
        mark: m.into(),
        width_in: Some(36.0),
        height_in: Some(84.0),
        sill_ft: None,
        head_ft: None,
        kind_type: None,
        frame: None,
        fire_rating: None,
        hardware: None,
        qty: None,
    };
    let door = cadaddy_walk3d::FamilyKind::Door;
    // A mark printed twice (two sheets' schedules) is one row; a window row is no door's.
    let rows =
        vec![row("100", door), row("101", door), row("103", door), row("108", door), row("101", door), row("W1", cadaddy_walk3d::FamilyKind::Window)];
    let tags = vec![cadaddy_walk3d::OpeningTag { mark: "108".into(), at: [0.0, 0.0], ..Default::default() }];
    let built = vec![Some("100".to_string()), Some(" 101 ".to_string()), Some("104".to_string()), None];
    let t = door_schedule_tally(&rows, &tags, &built);
    assert_eq!(
        t,
        DoorTally {
            rows: 4,
            built: 2,
            missing: vec![("103".into(), false), ("108".into(), true)],
            unscheduled: 2,
            unscheduled_list: vec!["104".into(), "unnumbered".into()]
        }
    );
    assert_eq!(t.line(), "door schedule rows: 4, built 2, missing [103 (no tag on the plans), 108]; built doors no row names: 2");
    assert_eq!(t.to_json()["missing"], json!([{"mark": "103", "tagged": false}, {"mark": "108", "tagged": true}]));
    let none = door_schedule_tally(&[], &[], &built);
    assert_eq!(none.line(), "door schedule rows: 0 (no door schedule read), built doors no row names: 4");
}

/// Q6888: a photometric plan's luminaires that copy the lighting plan's (the same mark a few feet
/// off, or anything inside the walls of a level a lighting plan covers) are not built again; a
/// site light only the photometric plan draws, and a level no lighting plan covers, keep theirs.
#[test]
fn photometric_plan_copies_of_lighting_plan_luminaires_are_built_once() {
    let lum = |tag: &str, sheet: &str, level: &str, x: f64, y: f64, handle: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        at: [x, y],
        sheet: sheet.into(),
        level: level.into(),
        handle: handle.into(),
        kind: "luminaire".into(),
        ..Default::default()
    };
    // Inches; the level's walls a 600 x 400 box.
    let out = vec![
        lum("A1", "E-1", "Level 1", 100.0, 100.0, "10"),
        lum("A1", "E-1", "Level 1", 300.0, 100.0, "11"),
        lum("W2", "E-1", "Level 1", 604.0, 200.0, "12"),
        // The photometric plan's copies: A1 2 ft from the plan's, W2 just outside the wall where
        // the plan draws it, a B3 inside the walls the lighting plan shows as something else.
        lum("A1", "E-9", "Level 1", 124.0, 100.0, "20"),
        lum("W2", "E-9", "Level 1", 610.0, 210.0, "21"),
        lum("B3", "E-9", "Level 1", 450.0, 300.0, "22"),
        // Only the photometric plan draws these: a wall pack on the far side, out of reach of
        // any plan W2, and a light on a level no lighting plan covers.
        lum("W2", "E-9", "Level 1", -4.0, 50.0, "23"),
        lum("A1", "E-9", "Level 2", 100.0, 100.0, "24"),
    ];
    let photometric = [false, false, false, true, true, true, true, true];
    let shells = vec![("Level 1".to_string(), vec![[cadaddy_geom::Vec2::new(0.0, 0.0), cadaddy_geom::Vec2::new(600.0, 400.0)]])];
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let mut left_out = Vec::new();
    let kept = drop_photometric_copies(&mut job, out, &photometric, &shells, 12.0, &mut left_out);
    let handles: Vec<&str> = kept.iter().map(|d| d.handle.as_str()).collect();
    assert_eq!(handles, ["10", "11", "12", "23", "24"], "{kept:?}");
    for h in ["20", "21", "22"] {
        let f = job.mark_fates.get(h).map(|f| format!("{f:?}")).unwrap_or_default();
        assert!(f.contains("photometric plan's copy"), "{h}: {f}");
    }
    assert!(job.mark_fates.get("20").is_some_and(|f| format!("{f:?}").contains("A1 2.0 ft")), "{:?}", job.mark_fates.get("20"));
    assert_eq!(left_out.first().and_then(|v| v["count"].as_u64()), Some(3), "{left_out:?}");
    // No photometric plan: nothing is dropped, nothing logged.
    let mut left_out = Vec::new();
    let plain = vec![lum("A1", "E-1", "Level 1", 100.0, 100.0, "10"), lum("A1", "E-1", "Level 1", 101.0, 100.0, "11")];
    assert_eq!(drop_photometric_copies(&mut job, plain, &[false, false], &shells, 12.0, &mut left_out).len(), 2);
    assert!(left_out.is_empty());
}
