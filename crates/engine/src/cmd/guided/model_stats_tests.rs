use super::*;

/// `n` lines of print linework, then one built element per kind in `parts`.
fn drawing(n: usize, parts: &[&str]) -> cadaddy_doc::Drawing {
    let mut d = cadaddy_doc::Drawing::new_imperial();
    let line = |d: &mut cadaddy_doc::Drawing, i: usize| {
        let a = cadaddy_geom::Vec3 { x: (i % 1000) as f64, y: (i / 1000) as f64, z: 0.0 };
        cadaddy_doc::Entity::new(d.new_handle(), cadaddy_doc::EntityKind::Line(cadaddy_doc::Line { a, b: cadaddy_geom::Vec3 { x: a.x + 0.5, ..a } }))
    };
    let linework: Vec<_> = (0..n).map(|i| line(&mut d, i)).collect();
    d.model.push_many(linework);
    for (i, part) in parts.iter().enumerate() {
        let mut e = line(&mut d, i);
        e.common.xdata = vec![
            cadaddy_doc::RawTag { code: 1001, value: crate::cmd::wallgen::APP.into() },
            cadaddy_doc::RawTag { code: 1000, value: (*part).into() },
            cadaddy_doc::RawTag { code: 1000, value: "L1".into() },
        ]
        .into();
        d.model.push(e);
    }
    d.building_spec = Some(cadaddy_walk3d::BuildingSpec::default().to_json()).into();
    d
}

fn warnings(r: &Value) -> Vec<String> {
    r["warnings"].as_array().into_iter().flatten().filter_map(|w| w["warning"].as_str().map(str::to_string)).collect()
}

/// Q6583: a storey built with several times the walls it can hold is a high finding and a
/// question always asked before the takeoff; one with a building's walls is neither.
#[test]
fn a_storey_with_more_walls_than_it_can_hold_is_asked_before_the_takeoff() {
    use cadaddy_geom::Vec2;
    // A 46' x 19' storey (inches): its outside walls, then `inside` feet of walls across it.
    let built = |inside: f64| {
        let mut d = cadaddy_doc::Drawing::new_imperial();
        let wall = |d: &mut cadaddy_doc::Drawing, a: (f64, f64), b: (f64, f64)| {
            let mut m = crate::cmd::wallgen::empty_mesh();
            crate::cmd::wallgen::add_box(&mut m, Vec2::new(a.0, a.1), Vec2::new(b.0, b.1), 6.0, 0.0, 108.0);
            let mut e = cadaddy_doc::Entity::new(d.new_handle(), cadaddy_doc::EntityKind::Mesh(m));
            e.common.xdata = crate::cmd::wallgen::tag(cadaddy_walk3d::Part::Wall, "Level 1", cadaddy_doc::Handle(0)).into();
            d.model.push(e);
        };
        let (w, h) = (46.0 * 12.0, 19.0 * 12.0);
        for (a, b) in [((0.0, 0.0), (w, 0.0)), ((w, 0.0), (w, h)), ((w, h), (0.0, h)), ((0.0, h), (0.0, 0.0))] {
            wall(&mut d, a, b);
        }
        let (mut left, mut x) = (inside * 12.0, 12.0);
        while left > 0.0 {
            let l = left.min(h - 12.0);
            wall(&mut d, (x, 6.0), (x, 6.0 + l));
            left -= l;
            x = (x + 7.0).min(w - 12.0);
        }
        d
    };
    for (inside, over) in [(460.0, true), (60.0, false)] {
        let mut s = Session::new();
        s.open_drawing(built(inside), "Sample Building", None);
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
        let mut result = json!({});
        overbuilt_walls_check(&s, &mut job, &mut result).unwrap();
        let asked: Vec<&Question> = job
            .stages
            .iter()
            .flat_map(|st| st.completeness.iter())
            .filter(|q| q.question.starts_with(crate::cmd::wallcheck::OVERBUILT_QUESTION))
            .collect();
        assert_eq!(asked.len(), usize::from(over), "{inside} ft inside: {result}");
        assert_eq!(result.get("levels_overbuilt").is_some(), over, "{result}");
        if over {
            assert!(job.always_ask.contains(&asked[0].id));
            assert_eq!(result["levels_overbuilt"][0]["level"], "Level 1");
            assert!(job.findings.iter().any(|f| f.severity >= 4 && f.description.starts_with(crate::cmd::wallcheck::OVERBUILT_QUESTION)));
        }
    }
}

/// Q6670: an L-shaped slab (2,966 sq ft in an 88' x 39' box) is weighed on its own area: a
/// storey with its kitchen read as walls (about 1,080 ft) is asked, though its box would hold
/// them; the same storey with its real walls is not.
#[test]
fn an_l_shaped_slab_holds_its_own_area_of_walls() {
    use cadaddy_geom::Vec2;
    let built = |inside: f64| {
        let mut d = cadaddy_doc::Drawing::new_imperial();
        let add = |d: &mut cadaddy_doc::Drawing, m: cadaddy_doc::Mesh, part: cadaddy_walk3d::Part| {
            let mut e = cadaddy_doc::Entity::new(d.new_handle(), cadaddy_doc::EntityKind::Mesh(m));
            e.common.xdata = crate::cmd::wallgen::tag(part, "Level 1", cadaddy_doc::Handle(0)).into();
            d.model.push(e);
        };
        let (w, h) = (88.0 * 12.0, 39.0 * 12.0);
        // The slab: 68' x 39' and a 20' x 15.7' wing (2,652 + 314 sq ft).
        let mut slab = crate::cmd::wallgen::empty_mesh();
        crate::cmd::wallgen::add_box(&mut slab, Vec2::new(0.0, h / 2.0), Vec2::new(68.0 * 12.0, h / 2.0), h, -4.0, 0.0);
        let wing = 15.7 * 12.0;
        crate::cmd::wallgen::add_box(&mut slab, Vec2::new(68.0 * 12.0, wing / 2.0), Vec2::new(w, wing / 2.0), wing, -4.0, 0.0);
        add(&mut d, slab, cadaddy_walk3d::Part::Floor);
        let wall = |d: &mut cadaddy_doc::Drawing, a: (f64, f64), b: (f64, f64)| {
            let mut m = crate::cmd::wallgen::empty_mesh();
            crate::cmd::wallgen::add_box(&mut m, Vec2::new(a.0, a.1), Vec2::new(b.0, b.1), 6.0, 0.0, 108.0);
            add(d, m, cadaddy_walk3d::Part::Wall);
        };
        for (a, b) in [((0.0, 0.0), (w, 0.0)), ((w, 0.0), (w, h)), ((w, h), (0.0, h)), ((0.0, h), (0.0, 0.0))] {
            wall(&mut d, a, b);
        }
        let (mut left, mut x) = (inside * 12.0, 12.0);
        while left > 0.0 {
            let l = left.min(h - 12.0);
            wall(&mut d, (x, 6.0), (x, 6.0 + l));
            left -= l;
            x = (x + 7.0).min(w - 12.0);
        }
        d
    };
    for (inside, over) in [(800.0, true), (250.0, false)] {
        let mut s = Session::new();
        s.open_drawing(built(inside), "Sample Building", None);
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
        let mut result = json!({});
        overbuilt_walls_check(&s, &mut job, &mut result).unwrap();
        assert_eq!(result.get("levels_overbuilt").is_some(), over, "{inside} ft inside: {result}");
        if over {
            let q =
                job.stages.iter().flat_map(|st| st.completeness.iter()).find(|q| q.question.starts_with(crate::cmd::wallcheck::OVERBUILT_QUESTION));
            let q = q.map(|q| q.question.clone()).unwrap_or_default();
            // Its floor's own 2,966 sq ft, not its box's 3,432.
            assert!(q.contains("2966 sq ft"), "{q}");
        }
    }
}

/// Q6270: a model whose built elements come after more than 500,000 objects of print
/// linework is counted in full; job.report and job.status give its elements, never "0".
#[test]
fn elements_after_a_large_print_import_are_counted() {
    let mut s = Session::new();
    s.open_drawing(drawing(600_000, &["wall", "wall", "door"]), "Sample Building", None);
    save_job(&mut s, &GuidedJob::new("/nonexistent/prints", JobGoal::Bim)).unwrap();
    let r = s.execute("job.report", &json!({})).unwrap();
    assert!(!warnings(&r).iter().any(|w| w == "0 elements in model"), "{:?}", warnings(&r));
    assert!(!warnings(&r).iter().any(|w| w == "element count incomplete"), "{:?}", warnings(&r));
    let st = s.execute("job.status", &json!({})).unwrap();
    assert_eq!(st["elements"]["total"], 3, "{}", st["elements"]);
    assert_eq!(st["elements"]["by_kind"], json!({"door": 1, "wall": 2}));
    assert_eq!(st["elements"]["count"], json!({"complete": true, "scanned": 600_003}));
}

/// A level whose outside walls keep gaps with no door or window in them raises one finding
/// for review, saying where (Q6435); a level with none raises nothing.
#[test]
fn open_holes_in_outside_walls_are_a_finding_for_review() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let rows = json!([
        {"level": "L1", "no_host_count": 0, "open_hole_count": 2,
         "open_holes": [{"from": [0.0, 0.0], "to": [60.0, 0.0], "width": 60.0}, {"from": [100.0, 0.0], "to": [148.0, 0.0], "width": 48.0}]},
        {"level": "L2", "no_host_count": 0, "open_hole_count": 0, "open_holes": []}
    ]);
    window_tag_findings(&mut job, &rows);
    let holes: Vec<&JobFinding> = job.findings.iter().filter(|f| f.description.contains("open holes")).collect();
    assert_eq!(holes.len(), 1, "{:?}", job.findings.iter().map(|f| &f.description).collect::<Vec<_>>());
    assert!(holes.iter().all(|f| f.description.contains("2 gaps") && f.description.contains("L1") && f.why.contains("0,0 to 60,0")));
}

/// Q6619: what to ask before building leads the report and the status, by the build step it
/// blocks; a built set of several storeys with nothing open is a warning, never "clean".
#[test]
fn the_inconsistencies_lead_the_report_and_a_multi_storey_build_with_none_warns() {
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    for (name, z) in [("1", 0.0), ("2", 10.0)] {
        sp.levels.push(serde_json::from_value(json!({"name": name, "elevation_ft": z, "height_ft": 10.0})).unwrap());
    }
    let mut d = cadaddy_doc::Drawing::new_imperial();
    d.building_spec = Some(sp.to_json()).into();
    let mut s = Session::new();
    s.open_drawing(d, "Sample Building", None);
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    for st in job.stages.iter_mut().filter(|st| st.status != StageStatus::Skipped) {
        st.status = StageStatus::Done;
    }
    job.requirements = Some(json!({"requirements": 8, "ran": 0, "objects_checked": 0}));
    save_job(&mut s, &job).unwrap();
    let r = s.execute("job.report", &json!({})).unwrap();
    assert_eq!(r["headline"], "0 things to ask before you build: 0 high");
    assert!(warnings(&r).iter().any(|w| w == "no inconsistencies found"), "{:?}", warnings(&r));
    assert_eq!(r["status"], "done_with_warnings");
    assert_eq!(r["inconsistencies"]["requirements"]["ran"], 0, "the measure is reported");
    let st = s.execute("job.status", &json!({})).unwrap();
    assert_eq!(st["headline"], r["headline"]);
    assert!(warnings(&st).iter().any(|w| w == "no inconsistencies found"));
    assert_eq!(st["status"], "done_with_warnings");

    // Something to ask before the slab and something at trim: the headline counts them, the
    // slab's first.
    let mut pour = cadaddy_walk3d::Rfi::new(cadaddy_walk3d::RfiKind::PourHold, "1", [0.0, 0.0], "stub-ups", "not confirmed", "");
    pour.id = "RFI-901".into();
    let mut cct = cadaddy_walk3d::Rfi::new(cadaddy_walk3d::RfiKind::Lighting, "2", [0.0, 0.0], "type A", "CCT differs", "");
    cct.id = "RFI-900".into();
    cct.topic = "lighting: CCT".into();
    sp.rfis = vec![cct, pour];
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let r = s.execute("job.report", &json!({})).unwrap();
    assert_eq!(r["headline"], "2 things to ask before you build: 1 high");
    assert!(!warnings(&r).iter().any(|w| w == "no inconsistencies found"));
    let first = &r["inconsistencies"]["items"][0];
    assert_eq!((first["id"].as_str(), first["before"].as_str()), (Some("RFI-901"), Some("underground")), "{first}");
    let steps = &r["inconsistencies"]["by_step"];
    assert_eq!(steps[0]["step"], "underground");
    assert_eq!(steps[0]["items"], 1);
    assert_eq!(steps[2]["items"], 1, "the CCT at trim");
    assert_eq!(s.execute("job.status", &json!({})).unwrap()["inconsistencies"]["open"], 2);
}

/// A count the cap cuts short says so and raises no "0 elements" warning; a complete count
/// of a model with nothing built still does.
#[test]
fn a_capped_count_says_incomplete_and_a_real_zero_still_warns() {
    let job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let cut = model_stats(&drawing(10, &["wall"]), 1, 4);
    assert!(!cut.complete && cut.scanned == 4 && cut.total() == 0);
    let w: Vec<Value> = job_warnings(&job, Some(&cut));
    assert!(!w.iter().any(|w| w["warning"] == "0 elements in model"), "{w:?}");
    let note = w.iter().find(|w| w["warning"] == "element count incomplete").map(|w| w["detail"].to_string()).unwrap_or_default();
    assert!(note.contains("counted the first 4 drawing objects; incomplete"), "{w:?}");
    assert_eq!(cut.coverage()["complete"], false);

    let empty = model_stats(&drawing(10, &[]), 1, MAX_STATS_SCAN);
    assert!(empty.complete && empty.scanned == 10);
    assert!(job_warnings(&job, Some(&empty)).iter().any(|w| w["warning"] == "0 elements in model"));
    let built = model_stats(&drawing(10, &["wall"]), 1, MAX_STATS_SCAN);
    assert_eq!((built.complete, built.total()), (true, 1));
    assert!(job_warnings(&job, Some(&built)).iter().all(|w| w["warning"] != "0 elements in model" && w["warning"] != "element count incomplete"));
}
