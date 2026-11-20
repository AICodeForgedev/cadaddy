use super::*;

/// Q6003 MUST 4: the job's report lists the property coverage per kind.
#[test]
fn job_report_lists_property_coverage_per_kind() {
    use cadaddy_doc::props::{Prop, Props, Source};
    let mut s = Session::new();
    let mut d = cadaddy_doc::Drawing::new_imperial();
    for (i, number) in [Some("101A"), None].into_iter().enumerate() {
        let h = d.new_handle();
        let a = cadaddy_geom::Vec3 { x: i as f64 * 48.0, y: 0.0, z: 0.0 };
        let mut e = cadaddy_doc::Entity::new(h, EntityKind::Line(cadaddy_doc::Line { a, b: cadaddy_geom::Vec3 { x: a.x + 36.0, ..a } }));
        let tag = vec![
            cadaddy_doc::RawTag { code: 1001, value: crate::cmd::wallgen::APP.into() },
            cadaddy_doc::RawTag { code: 1000, value: "door".into() },
            cadaddy_doc::RawTag { code: 1000, value: "L1".into() },
        ];
        let mut store = Props::default();
        if let Some(n) = number {
            store.set("number", Prop::new(n, Source::print("Sample Sheet A-101", None)));
        }
        e.common.xdata = cadaddy_doc::props::write(&tag, &store).into();
        d.model.push(e);
    }
    s.open_drawing(d, "Sample Building", None);
    save_job(&mut s, &GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff)).unwrap();
    let r = s.execute("job.report", &json!({})).unwrap();
    let doors = &r["property_coverage"]["door"];
    assert_eq!(doors["elements"], 2, "{r}");
    // 10 standard door keys each: one number and two levels are filled.
    assert_eq!(doors["filled"], 3, "{doors}");
    assert_eq!(doors["possible"], 20);
    assert_eq!(doors["percent"], 15.0);
    assert!(doors["keys_with_no_value"].as_array().unwrap().iter().any(|k| k == "fire_rating"));
}

/// Q6165: a device whose mark nothing resolved is UNRESOLVED in the BOM (not "device type")
/// and a review question naming its sheet, symbols and the text round it; the answer gives
/// the devices their kind, or takes them out of the model.
#[test]
fn an_unresolved_mark_is_a_review_question_and_an_unresolved_bom_line() {
    let mut s = crate::Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 3000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let dv = |tag: &str, x: f64, sheet: &str, near: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        at: [x, 120.0],
        sheet: sheet.into(),
        level: "Level 1".into(),
        handle: format!("{:X}", 0x100 + x as u64),
        near: near.into(),
        ..Default::default()
    };
    let devices = [dv("QZ", 120.0, "QE-3", "W/B | 44\" AFF"), dv("QZ", 240.0, "QE-3", ""), dv("QY", 360.0, "QE-4", ""), dv("S3", 480.0, "QE-3", "")];
    super::super::readers::place_devices(&mut s, &devices, "test").unwrap_or_else(|e| panic!("{e}"));
    let bom = s.execute("bim.bom", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    let items: Vec<&str> = bom["lines"].as_array().into_iter().flatten().filter_map(|l| l["item"].as_str()).collect();
    assert!(items.contains(&"UNRESOLVED device mark QZ") && items.contains(&"UNRESOLVED device mark QY"), "{items:?}");
    assert!(!items.iter().any(|i| i.starts_with("device type")), "{items:?}");

    let list = s.execute("review.list", &json!({"kind": "question"})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(list["total"], json!(2), "one per mark and sheet: {list:#}");
    let id = list["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["title"].as_str().is_some_and(|t| t.contains("mark QZ on QE-3")))
        .and_then(|i| i["id"].as_str())
        .unwrap_or_else(|| panic!("{list:#}"))
        .to_string();
    let next = s.execute("review.next", &json!({"id": id})).unwrap_or_else(|e| panic!("{e}"));
    let detail = &next["item"]["detail"];
    assert_eq!((detail["mark"].as_str(), detail["sheet"].as_str(), detail["count"].as_u64()), (Some("QZ"), Some("QE-3"), Some(2)), "{next:#}");
    assert_eq!(detail["symbols"], json!(["178", "1F0"]), "{next:#}");
    assert!(detail["near_text"].as_array().is_some_and(|a| a.iter().any(|v| v == "W/B | 44\" AFF")), "{next:#}");

    s.execute(
        "review.resolve",
        &json!({"id": id, "answer": "luminaire", "citation": {"kind": "schedule", "document": "QE-1", "ref": "light fixture schedule"}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(d.building_spec.as_deref().unwrap_or("")).unwrap_or_else(|e| panic!("{e}"));
    let qz: Vec<_> = sp.tags.iter().filter(|t| t.fields.get("type").is_some_and(|f| f.value == "QZ")).collect();
    assert_eq!(qz.len(), 2);
    assert!(
        qz.iter().all(|t| t.kind == "luminaire" && !t.fields.contains_key("unresolved") && t.fields["device_type"].value == "luminaire QZ"),
        "{qz:?}"
    );
    assert!(qz.iter().all(|t| t.fields["kind_source"].value.contains("QE-1")), "{qz:?}");
    let list = s.execute("review.list", &json!({"kind": "question"})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(list["total"], json!(1), "{list:#}");
    let qy = list["items"][0]["id"].as_str().unwrap_or_default().to_string();
    s.execute(
        "review.resolve",
        &json!({"id": qy, "answer": "not a device", "citation": {"kind": "drawing", "document": "QE-4", "ref": "a grid bubble"}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(d.building_spec.as_deref().unwrap_or("")).unwrap_or_else(|e| panic!("{e}"));
    assert!(!sp.tags.iter().any(|t| t.fields.get("type").is_some_and(|f| f.value == "QY")));
    assert_eq!(sp.tags.iter().filter(|t| t.id.starts_with("device:")).count(), 3, "the S3 and the two QZ stay");
    assert!(s.execute("review.resolve", &json!({"id": "RV-Qnothing", "answer": 5})).is_err());
}

/// fix-lum-schedule-type-column-wrong: a luminaire whose mark is one every set uses for another
/// device (`S`, a switch) is put in the model as a luminaire, like any other mark's.
#[test]
fn a_scheduled_luminaire_with_a_switch_mark_is_put_in_as_a_luminaire() {
    let mut s = crate::Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 3000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let dv = |x: f64, tag: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: "luminaire".into(),
        ifc_class: "IfcLightFixture".into(),
        kind_source: format!("X-602 LIGHTING FIXTURE SCHEDULE: {tag} LINEAR STRIP"),
        at: [x, 120.0],
        sheet: "E-9".into(),
        level: "Level 1".into(),
        handle: format!("{:X}", 0x100 + x as u64),
        ..Default::default()
    };
    super::super::readers::place_devices(&mut s, &[dv(120.0, "S"), dv(480.0, "A")], "test").unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    for (h, mark) in [("178", "S"), ("2E0", "A")] {
        let t = sp.tags.iter().find(|t| t.fields.get("symbol").is_some_and(|f| f.value == h)).unwrap_or_else(|| panic!("{h}: {:?}", sp.tags));
        assert_eq!(t.kind, "device", "{mark}: {t:?}");
        assert_eq!(t.fields.get("device_kind").map(|f| f.value.as_str()), Some("luminaire"), "{mark}: {t:?}");
        assert_eq!(t.fields.get("device_type").map(|f| f.value.clone()), Some(format!("luminaire {mark}")), "{mark}");
    }
}

/// Q6247: the model's receptacle of a unit carries its keynote's rating, configuration,
/// poles, orientation and place, the keynote their source; one no unit took is asked about.
#[test]
fn a_units_receptacle_carries_its_keynotes_rating_and_place() {
    let mut s = crate::Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 3000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let note = "E-9 keynote 4: 30A/2P RECEPTACLE FOR PTAC. MOUNT HORIZONTALLY UNDER THE UNIT IN ITS SUB-BASE.";
    let dv = |x: f64, equipment: &str| super::super::readers::ReadDevice {
        tag: "REC".into(),
        kind: "receptacle".into(),
        at: [x, 120.0],
        sheet: "E-9".into(),
        level: "Level 1".into(),
        handle: format!("{:X}", 0x100 + x as u64),
        keynote: note.into(),
        equipment: equipment.into(),
        ..Default::default()
    };
    super::super::readers::place_devices(&mut s, &[dv(120.0, "PTAC-2"), dv(480.0, "")], "test").unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let f = |h: &str, k: &str| {
        sp.tags
            .iter()
            .find(|t| t.fields.get("symbol").is_some_and(|f| f.value == h))
            .and_then(|t| t.fields.get(k))
            .map(|f| (f.value.clone(), f.source.clone()))
    };
    let note_of = |v: &str| Some((v.to_string(), "note".to_string()));
    assert_eq!(f("178", "rating"), note_of("30 A, 250 V, 2-pole (NEMA 6-30R)"));
    assert_eq!(f("178", "configuration"), note_of("NEMA 6-30R"));
    assert_eq!(f("178", "poles"), note_of("2"));
    assert_eq!(f("178", "orientation"), note_of("horizontal"));
    assert_eq!(f("178", "placement"), note_of("under the unit, in its sub-base"));
    assert_eq!(f("178", "receptacle_for"), note_of("PTAC-2"));
    assert_eq!(f("178", "keynote"), note_of(note));
    assert!(f("178", "device_type").is_some_and(|d| d.0.starts_with("receptacle 30 A, 250 V")), "{:?}", f("178", "device_type"));
    assert_eq!(f("178", "review"), None);
    // No unit took it: no place under one, a question instead.
    assert_eq!(f("2E0", "placement"), None);
    assert!(f("2E0", "review").is_some_and(|r| r.0.contains("which is right is asked")), "{:?}", f("2E0", "review"));
}

/// Q6433: a job that finishes with nothing open leaves no folder in the temporary folder.
#[test]
fn a_finished_job_leaves_no_temporary_folder() {
    let (mut s, mut job, crop) = unlisted_tag_job("/nonexistent/q6433-finished");
    let folder = super::super::jobtemp::dir(&job.id);
    // While its question is open, the picture is there to show.
    assert!(std::path::Path::new(&crop).is_file());
    for st in &mut job.stages {
        if st.status != StageStatus::Skipped {
            st.status = StageStatus::Done;
        }
        for q in st.questions.iter_mut().chain(st.verify.iter_mut()).chain(st.completeness.iter_mut()) {
            q.answer = Some(json!("skip"));
        }
    }
    assert!(job.is_done() && job.next_question().is_none());
    advance_pipeline(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert!(!folder.exists(), "the finished job left {}", folder.display());
}

/// A typical room's plan's pipe no registration placed goes into each room of its type, at
/// its place in the room; a room the floor's own plans already run that system through gets
/// none (no second count); a run outside every typical view stays unplaced.
#[test]
fn a_typical_rooms_pipe_goes_into_each_room_of_its_type() {
    typical_rooms_pipe_into_each_room("Level 2");
}

/// A rooms stage that names a room's level another way than the spec (`2` for `Level 2`):
/// the stamped copy is on the spec's level (a takeoff would show a phantom level `2`
/// otherwise, Q6271), and the floor's own run through a room is still found.
#[test]
fn a_typical_rooms_pipe_is_on_the_specs_level_when_the_rooms_stage_names_it_otherwise() {
    typical_rooms_pipe_into_each_room("2");
}

/// A fixture copied from the room it stacks with is a derived element with its basis; one
/// its own floor's plan shows has neither.
#[test]
fn a_fixture_derived_from_the_room_below_is_marked_so_on_its_element() {
    let mut s = crate::Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 3000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let dv = |x: f64, derived: &str| super::super::readers::ReadDevice {
        tag: "WC-1".into(),
        at: [x, 120.0],
        sheet: "P-201/1".into(),
        level: "Level 2".into(),
        kind: "plumbing fixture".into(),
        handle: format!("{:X}", 0x100 + x as u64),
        derived: derived.into(),
        ..Default::default()
    };
    let devices = [dv(120.0, "derived from 1: room 171 there is of its type at the same place; trade practice"), dv(600.0, "")];
    super::super::readers::place_devices(&mut s, &devices, "test").unwrap_or_else(|e| panic!("{e}"));
    super::super::propfill::rebuild_devices(&mut s, "test").unwrap_or_else(|e| panic!("{e}"));
    super::super::propfill::fill(&mut s, false).unwrap_or_else(|e| panic!("{e}"));
    // (A water closet is a plumbing fixture element, Q6315.)
    let found = s.execute("bim.props.find", &json!({"kind": "plumbing_fixture"})).unwrap_or_else(|e| panic!("{e}"));
    let got = s.execute("bim.props.get", &json!({"handles": found["handles"]})).unwrap_or_else(|e| panic!("{e}"));
    let els = got["elements"].as_array().cloned().unwrap_or_default();
    assert_eq!(els.len(), 2, "{got:#}");
    let derived: Vec<&Value> = els.iter().filter(|e| e["props"]["status"]["value"] == "derived").collect();
    assert_eq!(derived.len(), 1, "{got:#}");
    let basis = derived[0]["props"]["basis"]["value"].as_str().unwrap_or_default();
    assert!(basis.starts_with("derived from 1: room 171"), "{basis}");
    assert_eq!(derived[0]["props"]["status"]["source"]["kind"], "rule", "{:#}", derived[0]);
    assert!(els.iter().any(|e| e["props"].get("status").is_none()), "the drawn one says nothing: {got:#}");
}

/// `mep.read_devices` on an open drawing: a preview by default, says why it can't insert
/// without a model, and with one inserts the devices but never the junk (Q5271 MUSTS 3, 4).
#[test]
fn read_devices_inserts_into_the_open_model() {
    let mut s = crate::Session::new();
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("A", 1000.0, 772.0, 5.0),
        ("2X4 LED TROFFER", 1030.0, 772.0, 5.0),
        ("B", 1000.0, 760.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 760.0, 5.0),
    ];
    let mut syms: Vec<(&str, f64, f64)> = vec![("A", 990.0, 772.0)]; // the schedule's sample
    syms.extend((0..3).map(|k| ("A", 100.0 + 40.0 * f64::from(k), 300.0)));
    syms.extend((0..2).map(|k| ("B", 100.0 + 40.0 * f64::from(k), 200.0)));
    syms.extend([("ZZ", 600.0, 100.0), ("D-1", 620.0, 100.0), ("s", 640.0, 100.0)]);
    add_sheet(&mut s, &texts, &syms);
    let read = |s: &mut crate::Session, p: Value| s.execute("mep.read_devices", &p).unwrap_or_else(|e| panic!("{e}"));
    let r = read(&mut s, json!({}));
    assert_eq!((&r["model"]["inserted"], &r["model"]["would_insert"]), (&json!(0), &json!(5)), "{:#}", r["model"]);
    let r = read(&mut s, json!({"preview": false}));
    assert_eq!(r["model"]["inserted"], json!(0));
    let why = r["model"]["why_not"].as_str().unwrap_or_default();
    assert!(why.contains("no building model") && why.contains("bspec.draft"), "{why}");
    s.execute("bspec.draft", &json!({"store": true})).unwrap_or_else(|e| panic!("{e}"));
    let r = read(&mut s, json!({"preview": false}));
    assert_eq!(r["model"]["inserted"], json!(5), "{:#}", r["model"]);
    assert_eq!(r["model"]["by_type"], json!({"A": 3, "B": 2}));
    assert_eq!(r["model"]["not_inserted"]["legend or schedule sample"], json!(2), "{:#}", r["model"]);
    assert_eq!(r["model"]["not_inserted"]["not in the legend (the guided job asks about it)"], json!(1));
    // Read again: the same five, not ten; the BOM has five units.
    let r = read(&mut s, json!({"preview": false}));
    assert_eq!((&r["model"]["inserted"], &r["model"]["replaced"]), (&json!(5), &json!(5)));
    let bom = s.execute("bim.bom", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    let units: f64 = bom["lines"].as_array().into_iter().flatten().filter(|l| l["category"] == "devices").filter_map(|l| l["net"].as_f64()).sum();
    assert_eq!(units, 5.0, "{:#}", bom["lines"]);
}

#[test]
fn guided_job_new_sets_stages() {
    let job = GuidedJob::new("/tmp/prints", JobGoal::Estimate);
    assert_eq!(job.stages.len(), StageName::ALL.len());
    // Clash should be skipped for estimate goal.
    let clash = job.stages.iter().find(|s| s.name == StageName::Clash).unwrap();
    assert_eq!(clash.status, StageStatus::Skipped);
    // Import should be pending.
    let import = job.stages.iter().find(|s| s.name == StageName::Import).unwrap();
    assert_eq!(import.status, StageStatus::Pending);
}

#[test]
fn guided_job_new_bim_skips_late_stages() {
    let job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let takeoff = job.stages.iter().find(|s| s.name == StageName::Takeoff).unwrap();
    assert_eq!(takeoff.status, StageStatus::Skipped);
    let estimate = job.stages.iter().find(|s| s.name == StageName::Estimate).unwrap();
    assert_eq!(estimate.status, StageStatus::Skipped);
    let bim = job.stages.iter().find(|s| s.name == StageName::BimBuild).unwrap();
    assert_eq!(bim.status, StageStatus::Pending);
}

#[test]
fn guided_job_progress() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    assert!(job.progress() < 0.01); // Nothing done.
    // Mark import and classify done.
    if let Some(st) = job.stage_mut(StageName::Import) {
        st.status = StageStatus::Done;
    }
    if let Some(st) = job.stage_mut(StageName::Classify) {
        st.status = StageStatus::Done;
    }
    let p = job.progress();
    assert!(p > 0.1 && p < 0.9);
}

#[test]
fn guided_job_question_lifecycle() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Estimate);
    let qid = job.next_qid(StageName::Levels);
    assert_eq!(qid, "Q-levels-1");
    let q = Question {
        id: qid.clone(),
        stage: StageName::Levels,
        question: "Scale reads 1/8\"=1'-0\" — confirm?".into(),
        why: "Low confidence".into(),
        choices: vec!["Yes".into(), "No".into()],
        evidence: None,
        default: Some("Yes".into()),
        answer_schema: None,
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Doubt,
    };
    if let Some(st) = job.stage_mut(StageName::Levels) {
        st.questions.push(q);
        st.status = StageStatus::Paused;
    }
    // Should find the unanswered question.
    assert!(job.next_question().is_some());
    assert_eq!(job.next_question().unwrap().id, qid);

    // Answer it.
    if let Some(st) = job.stage_mut(StageName::Levels)
        && let Some(q) = st.questions.first_mut()
    {
        q.answer = Some(json!("Yes"));
        q.answered_by = Some("agent".into());
    }
    // No more questions from that stage.
    assert!(job.stage_mut(StageName::Levels).unwrap().unanswered().is_empty());
}

#[test]
fn guided_job_learn_rule() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Estimate);
    job.learn_rule("symbol:HEXAGON_WP", "device:weatherproof_receptacle", "Q-devices-1", StageName::Devices);
    assert_eq!(job.rules.len(), 1);
    assert_eq!(job.rules[0].key, "symbol:HEXAGON_WP");
    // Update same key.
    job.learn_rule("symbol:HEXAGON_WP", "device:wet_location_receptacle", "Q-devices-2", StageName::Devices);
    assert_eq!(job.rules.len(), 1);
    assert_eq!(job.rules[0].value, "device:wet_location_receptacle");
}

#[test]
fn guided_job_audit_trim() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Estimate);
    for i in 0..MAX_AUDIT + 100 {
        job.audit("test", "test", None, None, Some(json!({"i": i})));
    }
    assert!(job.audit.len() <= MAX_AUDIT);
}

#[test]
fn days_to_ymd_epoch() {
    let (y, m, d) = days_to_ymd(0);
    assert_eq!((y, m, d), (1970, 1, 1));
}

#[test]
fn days_to_ymd_known_date() {
    // 2026-10-23 = day 20749 since epoch.
    let (y, m, d) = days_to_ymd(20749);
    assert_eq!((y, m, d), (2026, 10, 23));
}

#[test]
fn stage_name_ordering() {
    assert!(StageName::Import < StageName::Classify);
    assert!(StageName::Classify < StageName::Levels);
    assert!(StageName::Levels < StageName::BimBuild);
    assert!(StageName::BimBuild < StageName::Takeoff);
}

#[test]
fn job_goal_last_stage() {
    assert_eq!(JobGoal::Bim.last_stage(), StageName::BimBuild);
    assert_eq!(JobGoal::Takeoff.last_stage(), StageName::Takeoff);
    assert_eq!(JobGoal::Estimate.last_stage(), StageName::Estimate);
    assert_eq!(JobGoal::Clash.last_stage(), StageName::Clash);
    assert_eq!(JobGoal::Sequence.last_stage(), StageName::Clash);
    assert_eq!(JobGoal::from_str("sequence"), Some(JobGoal::Sequence));
}

#[test]
fn guided_job_serialization() {
    let job = GuidedJob::new("/tmp/test-prints", JobGoal::Estimate);
    let json = serde_json::to_string(&job).unwrap();
    let back: GuidedJob = serde_json::from_str(&json).unwrap();
    assert_eq!(back.id, job.id);
    assert_eq!(back.goal, job.goal);
    assert_eq!(back.stages.len(), job.stages.len());
}

#[test]
fn question_evidence_serialization() {
    let ev = QuestionEvidence {
        crop_png_path: Some("/tmp/crop.png".into()),
        sheet: Some("E-4".into()),
        at: Some([100.0, 200.0]),
        values: Some(json!({"scale": "1/8\"=1'-0\""})),
        handles: vec!["10A".into()],
        tiled_crops: None,
        leftovers: vec![LeftoverCandidate {
            description: "hexagon with WP".into(),
            crop_path: None,
            at: Some([50.0, 60.0]),
            sheet: Some("E-4".into()),
            count: 6,
        }],
    };
    let json = serde_json::to_value(&ev).unwrap();
    assert_eq!(json["sheet"], "E-4");
    assert_eq!(json["leftovers"][0]["count"], 6);
}

/// One unknown id among good answers is a warning: the good ones are set and saved.
#[test]
fn an_unknown_id_in_a_batch_is_a_warning_and_the_rest_are_kept() {
    let mut s = Session::new();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Cdy);
    let a = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 101 'OFFICE' right?", Some("Correct"));
    let b = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 102 'LOBBY' right?", Some("Correct"));
    // An earlier answer's re-run dropped this one: it is in the audit, not in a stage.
    job.audit("answer", "agent", Some("Q-rooms-99"), Some(StageName::Rooms), None);
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.status = StageStatus::Paused;
    }
    save_job(&mut s, &job).unwrap();
    let r = cmd_answer(
        &mut s,
        &json!({"answers": [{"id": a, "answer": "Correct"}, {"id": "Q-rooms-99", "answer": "Correct"}, {"id": "Q-bogus-1", "answer": "x"}, {"id": b, "answer": "Correct"}]}),
    )
    .unwrap();
    assert_eq!(r["answered"], json!([a, b]), "{r}");
    let w = r["warnings"].as_array().expect("warnings");
    assert_eq!(w.len(), 2, "{r}");
    assert!(w[0]["warning"].as_str().is_some_and(|t| t.contains("no longer open")), "{r}");
    assert!(w[1]["warning"].as_str().is_some_and(|t| t.contains("not found")), "{r}");
    let saved = load_job(&s).unwrap().unwrap();
    let answered: Vec<&str> = saved.stages.iter().flat_map(|st| st.verify.iter()).filter(|q| q.answer.is_some()).map(|q| q.id.as_str()).collect();
    assert_eq!(answered, vec![a.as_str(), b.as_str()]);
    // One id alone that is gone: a warning too, not an error (a script's later lines and its
    // --save still run).
    let r = cmd_answer(&mut s, &json!({"id": "Q-rooms-99", "answer": "Correct"})).unwrap();
    assert!(r["answered"].is_null() && r["warnings"].as_array().is_some_and(|w| w.len() == 1), "{r}");
    // Bad shapes are errors.
    assert!(cmd_answer(&mut s, &json!({"answers": "x"})).is_err());
    assert!(cmd_answer(&mut s, &json!({"answers": []})).is_err());
    assert!(cmd_answer(&mut s, &json!({"id": a})).is_err());
    let many: Vec<Value> = (0..=MAX_ANSWERS_PER_CALL).map(|i| json!({"id": format!("Q-x-{i}"), "answer": "y"})).collect();
    assert!(cmd_answer(&mut s, &json!({"answers": many})).is_err());
}
