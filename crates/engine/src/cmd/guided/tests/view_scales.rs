use super::*;

/// Q6442: the sheets' views read together are each sheet's read on its own, and a drawing
/// changed since is read afresh, never answered from the views of the drawing before.
#[test]
fn sheets_views_read_together_match_each_sheet_alone_and_a_changed_drawing_is_reread() {
    let (mut s, sp) = many_level_set(4, 20);
    let rects: Vec<[f64; 4]> = sp.sheets.iter().filter_map(|l| l.rect).collect();
    let views = SheetViews::default();
    {
        let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
        let together = views.of(d, &rects);
        for (r, v) in rects.iter().zip(&together) {
            let alone = read_sheet_views(d, std::slice::from_ref(r));
            assert_eq!(alone.first(), Some(&**v), "sheet at {r:?}");
            // Each sheet: its floor plan and its elevation, told apart.
            let (plans, others) = own_views_titled(&views, d, r);
            assert_eq!((plans.len(), others.len()), (1, 1), "sheet at {r:?}: {v:?}");
        }
        assert!(together.iter().all(|v| v.iter().any(|(t, _)| t.contains("FLOOR PLAN"))));
    }
    // A section added to the second sheet: read again, not the views from before.
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let v = [2000.0 + 400.0, 470.0];
        let v3 = |x: f64, y: f64| cadaddy_geom::Vec3::new(x, y, 0.0);
        for k in 0..4 {
            let (y, x) = (v[1] + 40.0 + 60.0 * f64::from(k), v[0] + 50.0 * f64::from(k));
            d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a: v3(v[0], y), b: v3(v[0] + 200.0, y) })).ok();
            d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a: v3(x, v[1] + 40.0), b: v3(x, v[1] + 220.0) })).ok();
        }
        d.add(&Space::Model, common(), EntityKind::Text(text("BUILDING SECTION", v[0], v[1] - 19.0, 7.4))).ok();
        d.add(&Space::Model, common(), EntityKind::Text(text("SCALE: 1/4\" = 1'-0\"", v[0], v[1] - 28.0, 4.6))).ok();
    }
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let second = rects.get(1).copied().unwrap_or_default();
    let fresh = read_sheet_views(d, &[second]);
    let kept = views.of(d, &[second]);
    assert_eq!(fresh.first(), kept.first().map(|v| &**v));
    assert!(kept.iter().flat_map(|v| v.iter()).any(|(t, _)| t.contains("SECTION")), "{kept:?}");
}

#[test]
fn a_plans_scale_is_read_whole_or_split_in_two_texts() {
    let t = |x: f64, y: f64, v: &str| cadaddy_mepfix::sheet_facts::TextItem {
        value: v.into(),
        at: cadaddy_geom::Vec2::new(x, y),
        height: 6.0,
        rotation: 0.0,
    };
    // Whole, twice; a detail's once: the plans' scale.
    let whole = vec![t(0.0, 0.0, "SCALE: 1/16\" = 1'-0\""), t(0.0, 100.0, "SCALE: 1/16\"=1'-0\""), t(0.0, 200.0, "SCALE: 1/4\" = 1'-0\"")];
    assert_eq!(plan_scale(&whole).as_deref(), Some("1/16\" = 1'-0\""));
    // Split: the fraction the text just left of it on its line.
    let split = vec![t(0.0, 0.0, "SCALE: 3/32\""), t(40.0, 1.0, "= 1'-0\""), t(500.0, 0.0, "1/2\"")];
    assert_eq!(plan_scale(&split).as_deref(), Some("3/32\" = 1'-0\""));
    // In three pieces.
    let three = vec![t(0.0, 0.0, "1/8\""), t(20.0, 0.0, "="), t(30.0, 0.0, "1'-0\"")];
    assert_eq!(plan_scale(&three).as_deref(), Some("1/8\" = 1'-0\""));
    // Nothing to read; a stray text.
    assert_eq!(plan_scale(&[t(0.0, 0.0, "= 1'-0\""), t(0.0, 50.0, "NOT TO SCALE")]), None);
}

#[test]
fn a_trades_site_plan_is_built_as_site_work_and_a_civil_one_is_not() {
    // A site plan an electrical or MEP set issues is that trade's plan of the site (Q6358);
    // a civil, landscape or architectural site plan stays out of the build.
    assert_eq!(not_built_reason("MEP", "SITE PLAN - MEP", "1", "default"), "site work");
    assert_eq!(not_built_reason("E", "ELECTRICAL SITE PLAN", "SITE", "title"), "site work");
    assert_eq!(not_built_reason("C", "SITE LIGHTING PLAN", "1", "default"), "site work");
    assert_eq!(not_built_reason("C", "SITE PLAN", "1", "default"), "site/civil");
    assert_eq!(not_built_reason("L", "PLANTING PLAN", "1", "title"), "site/civil");
    assert_eq!(not_built_reason("E", "FIRST FLOOR POWER PLAN", "1", "title"), "");
}

#[test]
fn each_plan_sheet_reports_its_plan_view_and_an_untold_one_is_a_finding() {
    let mut d = cadaddy_doc::Drawing::new_imperial();
    // Each sheet's border.
    for x in [0.0, 3000.0, 6000.0] {
        use cadaddy_doc::{Common, EntityKind, Line, Space, geom::Vec3};
        for w in [[0.0, 0.0], [2016.0, 0.0], [2016.0, 1440.0], [0.0, 1440.0], [0.0, 0.0]].windows(2) {
            if let [a, b] = w {
                let l = Line { a: Vec3::new(x + a[0], a[1], 0.0), b: Vec3::new(x + b[0], b[1], 0.0) };
                let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
            }
        }
    }
    // A-101: its floor plan beside a wall section, both titled.
    drawn_view(&mut d, 100.0, 100.0, Some("FLOOR PLAN"));
    drawn_view(&mut d, 700.0, 100.0, Some("WALL SECTION"));
    // A-102: two views, neither titled.
    drawn_view(&mut d, 3100.0, 100.0, None);
    drawn_view(&mut d, 3700.0, 100.0, None);
    // A-103: one plan alone.
    drawn_view(&mut d, 6100.0, 100.0, None);
    let sheet = |n: &str, x: f64| SheetRegion { rect: [x, 0.0, x + 2016.0, 1440.0], ..region(n, "1", "A", "plan", x) };
    let regions = split_view_regions(&d, vec![sheet("A-101", 0.0), sheet("A-102", 3000.0), sheet("A-103", 6000.0)], &[false, false, false]);
    let a101 = regions.iter().find(|r| r.number == "A-101").and_then(|r| r.view.clone()).expect("A-101 read in its plan's view");
    assert_eq!(a101.title, "FLOOR PLAN");
    assert!(a101.rect[2] <= 420.0, "{:?}", a101.rect);
    let scales = vec![SheetScale {
        sheet: "A-101".into(),
        kind: "plan".into(),
        scale: 48.0,
        source: "scale note 1/4\" = 1'-0\"".into(),
        plan_scale: None,
        paper: None,
    }];
    let (views, unclear) = plan_view_report(&d, &regions, &BTreeSet::new(), &scales);
    assert_eq!(views.len(), 1, "{views:?}");
    assert_eq!((views[0]["sheet"].as_str(), views[0]["plan_view"].as_str()), (Some("A-101"), Some("FLOOR PLAN")));
    assert_eq!(views[0]["scale"]["scale"].as_f64(), Some(48.0));
    let names: Vec<&str> = unclear.iter().map(|u| u.0.as_str()).collect();
    assert_eq!(names, ["A-102"], "two untitled views are asked about; a sheet of one view is not");
    assert_eq!(unclear.first().map(|u| u.2.len()), Some(2));
    // A typical plan's sheet is one view of several levels: not asked about.
    let typical: BTreeSet<String> = ["A-102".to_string()].into();
    assert!(plan_view_report(&d, &regions, &typical, &scales).1.is_empty());
}

/// Q6892: a mechanical sheet of level 1 prints its mechanical plan beside the mechanical roof
/// plan. The roof plan's view is a region of the roof's level (its marks are the roof's, never
/// level 1's), the sheet keeps level 1 in its mechanical plan's view. A roof hatch's plan of a
/// few feet is a detail, no level's view; an architectural sheet's roof plan beside its floor
/// plan stays out of it (a level's plan is its own sheet's).
#[test]
fn a_trade_sheets_roof_plan_beside_its_plan_is_a_region_of_the_roof() {
    let mut d = cadaddy_doc::Drawing::new_imperial();
    for x in [0.0, 3000.0, 6000.0] {
        use cadaddy_doc::{Common, EntityKind, Line, Space, geom::Vec3};
        for w in [[0.0, 0.0], [2016.0, 0.0], [2016.0, 1440.0], [0.0, 1440.0], [0.0, 0.0]].windows(2) {
            if let [a, b] = w {
                let l = Line { a: Vec3::new(x + a[0], a[1], 0.0), b: Vec3::new(x + b[0], b[1], 0.0) };
                let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
            }
        }
    }
    // M-101: the mechanical roof plan, then the mechanical plan.
    drawn_view(&mut d, 100.0, 100.0, Some("MECHANICAL ROOF PLAN"));
    drawn_view(&mut d, 700.0, 100.0, Some("MECHANICAL PLAN"));
    // M-102: the mechanical plan beside a roof hatch's plan of a few feet (a detail).
    drawn_view(&mut d, 3100.0, 100.0, Some("MECHANICAL PLAN"));
    {
        use cadaddy_doc::{Common, EntityKind, HAlign, Line, Space, Text, VAlign, geom::Vec3};
        for i in 0..4 {
            let at = 3700.0 + f64::from(i) * 20.0;
            for (a, b) in [([at, 100.0], [at, 160.0]), ([3700.0, 100.0 + f64::from(i) * 20.0], [3760.0, 100.0 + f64::from(i) * 20.0])] {
                let l = Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) };
                let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
            }
        }
        for (value, dy, h) in [("ROOF HATCH PLAN", 20.0, 8.0), ("SCALE: 1/2\" = 1'-0\"", 32.0, 4.0)] {
            let t = Text {
                insert: Vec3::new(3700.0, 100.0 - dy, 0.0),
                align_pt: None,
                height: h,
                value: value.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::Left,
                valign: VAlign::Baseline,
            };
            let _ = d.add(&Space::Model, Common::default(), EntityKind::Text(t));
        }
    }
    // A-101: the floor plan beside the roof plan.
    drawn_view(&mut d, 6100.0, 100.0, Some("FLOOR PLAN"));
    drawn_view(&mut d, 6700.0, 100.0, Some("ROOF PLAN"));
    let sheet = |n: &str, discipline: &str, x: f64| SheetRegion { rect: [x, 0.0, x + 2016.0, 1440.0], ..region(n, "1", discipline, "plan", x) };
    let regions =
        split_view_regions(&d, vec![sheet("M-101", "M", 0.0), sheet("M-102", "M", 3000.0), sheet("A-101", "A", 6000.0)], &[false, false, false]);
    let of = |n: &str| -> Vec<(String, String, [f64; 4])> {
        regions
            .iter()
            .filter(|r| r.number == n)
            .map(|r| (r.level.clone(), r.view.as_ref().map_or_else(String::new, |v| v.title.clone()), r.view.as_ref().map_or(r.rect, |v| v.rect)))
            .collect()
    };
    let m101 = of("M-101");
    let got: Vec<(&str, &str)> = m101.iter().map(|(l, t, _)| (l.as_str(), t.as_str())).collect();
    assert_eq!(got, [("1", "MECHANICAL PLAN"), ("R", "MECHANICAL ROOF PLAN")], "{m101:?}");
    assert!(m101.first().is_some_and(|(_, _, r)| r[0] >= 600.0), "level 1 in the mechanical plan's view only: {m101:?}");
    assert!(m101.get(1).is_some_and(|(_, _, r)| r[2] <= 600.0), "the roof in the roof plan's view only: {m101:?}");
    let m102 = of("M-102");
    let got: Vec<(&str, &str)> = m102.iter().map(|(l, t, _)| (l.as_str(), t.as_str())).collect();
    assert_eq!(got, [("1", "MECHANICAL PLAN")], "a roof hatch's plan is no view of the roof: {m102:?}");
    let a101 = of("A-101");
    let got: Vec<(&str, &str)> = a101.iter().map(|(l, t, _)| (l.as_str(), t.as_str())).collect();
    assert_eq!(got, [("1", "FLOOR PLAN")], "{a101:?}");
}

/// Q6559: a life safety plan prints each floor as a view titled by its floor, with a LIFE
/// SAFETY LEGEND of its own (pull stations, card readers). It is a reference sheet: it stays
/// whole on no storey and none of its symbols is built; a view titled as a life safety plan
/// beside a floor's plan is reference too. The electrical plan's same marks are its devices.
#[test]
fn a_life_safety_plans_symbols_build_nothing() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let life = "LIFE SAFETY PLAN - 1ST AND 2ND FLOOR";
    job.sheets = Some(json!({"sheets": [
        {"number": "QG-1", "title": life, "discipline": "G", "type": "plan"},
        {"number": "QA-1", "title": "FLOOR PLANS", "discipline": "A", "type": "plan"},
        {"number": "QE-1", "title": "POWER PLAN", "discipline": "E", "type": "plan"}
    ]}));
    job.sheets_loaded = true;
    // Each sheet 2016 x 1440, its views 300 square titled under them, its legend at its right.
    let legend: Vec<(&str, f64, f64, f64)> = vec![
        ("LIFE SAFETY LEGEND", 1500.0, 1200.0, 8.0),
        ("DPS", 1505.0, 1185.0, 5.0),
        ("DOUBLE ACTION PULL STATION", 1530.0, 1185.0, 5.0),
        ("ACR", 1505.0, 1173.0, 5.0),
        ("ACCESS CONTROL READER", 1530.0, 1173.0, 5.0),
    ];
    let sheet = |s: &mut crate::Session,
                 job: &mut GuidedJob,
                 n: &str,
                 x0: f64,
                 views: &[(f64, &str)],
                 texts: &[(&str, f64, f64, f64)],
                 syms: &[(&str, f64, f64)]| {
        let lo = s.doc().map_or(0, |d| d.handseed);
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        // Its border.
        for w in [[0.0, 0.0], [2016.0, 0.0], [2016.0, 1440.0], [0.0, 1440.0], [0.0, 0.0]].windows(2) {
            if let [a, b] = w {
                let l = cadaddy_doc::Line {
                    a: cadaddy_doc::geom::Vec3::new(x0 + a[0], a[1], 0.0),
                    b: cadaddy_doc::geom::Vec3::new(x0 + b[0], b[1], 0.0),
                };
                let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
            }
        }
        for (x, title) in views {
            drawn_view(d, *x, 100.0, Some(title));
        }
        add_sheet(s, texts, syms);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: n.into(), lo, hi });
    };
    let views = [(100.0, "LIFE SAFETY PLAN - 1ST FLOOR"), (700.0, "LIFE SAFETY PLAN - 2ND FLOOR")];
    sheet(
        &mut s,
        &mut job,
        "QG-1",
        0.0,
        &views,
        &legend,
        &[("DPS", 150.0, 150.0), ("ACR", 250.0, 250.0), ("DPS", 750.0, 150.0), ("ACR", 850.0, 250.0)],
    );
    let views = [(3100.0, "1ST FLOOR PLAN"), (3700.0, "LIFE SAFETY PLAN - 2ND FLOOR")];
    sheet(&mut s, &mut job, "QA-1", 3000.0, &views, &[], &[]);
    sheet(&mut s, &mut job, "QE-1", 6000.0, &[], &[], &[("DPS", 6150.0, 150.0)]);
    // The regions as the job loads them (the classify step left the reference sheet's level
    // and the floor plans sheet's empty), then split by their views.
    let region_of = |n: &str, d: &str, title: &str, level: &str, x: f64| {
        let (level, levels, not_built) = region_levels(n, d, title, level.to_string(), Vec::new(), "title");
        SheetRegion { rect: [x, 0.0, x + 2016.0, 1440.0], levels, not_built: not_built.to_string(), ..region(n, &level, d, "plan", x) }
    };
    let regions = vec![
        region_of("QG-1", "G", life, "", 0.0),
        region_of("QA-1", "A", "FLOOR PLANS", "", 3000.0),
        region_of("QE-1", "E", "POWER PLAN", "1", 6000.0),
    ];
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    job.sheet_regions = split_view_regions(d, regions, &[false, false, false]);
    let of = |n: &str| -> Vec<(String, String)> {
        job.sheet_regions.iter().filter(|r| r.number == n).map(|r| (r.level.clone(), r.not_built.clone())).collect()
    };
    assert_eq!(of("QG-1"), [(String::new(), REFERENCE_SHEET.to_string())], "a reference sheet stays whole, on no storey");
    assert_eq!(
        of("QA-1"),
        [("1".to_string(), String::new()), (String::new(), REFERENCE_SHEET.to_string())],
        "its floor plan view is level 1's, its life safety view reference"
    );
    assert!(job.level_at([250.0, 250.0]).is_some_and(|r| !super::super::printmep::building_level(&r.level)));
    assert!(job.level_at([3800.0, 250.0]).is_some_and(|r| !super::super::printmep::building_level(&r.level)));
    assert!(job.level_at([3200.0, 250.0]).is_some_and(|r| r.level == "1"));
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let on = |sheet: &str| -> Vec<String> { job.devices.iter().filter(|d| d.sheet == sheet).map(|d| d.tag.clone()).collect() };
    assert!(on("QG-1").is_empty(), "a life safety plan's symbols build nothing: {:?}", on("QG-1"));
    assert_eq!(on("QE-1"), vec!["DPS".to_string()], "the electrical plan's pull station is its device");
}

/// Q6360: plans left at paper size are no evidence of the set's scale: three of them made
/// "the set's 1x" and five plans read at their notes were called off it.
#[test]
fn paper_size_plans_set_no_scale_for_the_set() {
    let at = |sheet: &str, scale: f64, source: &str| SheetScale {
        sheet: sheet.into(),
        kind: "plan".into(),
        scale,
        source: source.into(),
        plan_scale: None,
        paper: Some([36.0, 24.0]),
    };
    let none = "none (the sheet in inches)";
    let set = vec![
        at("A-1", 96.0, "dimension strings: 40 of 49 measured agree on 96x"),
        at("E-1", 96.0, "scale note 1/8\" = 1'-0\""),
        at("P-1", 96.0, "scale note 1/8\" = 1'-0\""),
        at("M-1", 24.0, "scale note 1/2\" = 1'-0\""),
        at("L-1", 1.0, none),
        at("G-1", 1.0, none),
        at("A-2", 1.0, none),
    ];
    assert!(set.iter().filter(|s| s.scale == 1.0).all(SheetScale::plan_at_paper_size));
    // Only the plan off the three at 96x; never the 96x plans "against 1x on 3 other plans".
    let off: Vec<(String, f64, usize)> = plans_off_set_scale(&set).into_iter().map(|o| (o.sheet, o.set_scale, o.set_sheets)).collect();
    assert_eq!(off, vec![("M-1".to_string(), 96.0, 3)]);
    // A plan scaled from another of its floor says so.
    let derived = at("A-2", 96.0, &format!("{} E-1: 1/8\" = 1'-0\"", super::super::planscale::SAME_FLOOR_SOURCE));
    assert_eq!(derived.how(), "same floor");
    assert!(!derived.plan_at_paper_size());
}

/// Q6396: each sheet's plans in drawing units per foot, from its import scale and the scale its
/// plan views print; a sheet of one scale (none read) has none.
#[test]
fn a_sheets_plan_units_come_from_its_import() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let sc = |sheet: &str, scale: f64, plan: Option<f64>| SheetScale {
        sheet: sheet.into(),
        kind: "plan".into(),
        scale,
        source: "scale note".into(),
        plan_scale: plan,
        paper: None,
    };
    job.sheet_scales = vec![sc("A-3", 24.0, Some(0.125)), sc("P-4/1", 48.0, Some(0.25)), sc("M-4", 48.0, None), sc("X-1", 96.0, Some(f64::NAN))];
    assert_eq!(sheet_import_scales(&job), vec![("A-3".to_string(), 3.0), ("P-4".to_string(), 12.0)]);
    // A roof plan read at its plans' 1/8" among floor plans at 1/4" is no misread scale.
    let at = |sheet: &str, scale: f64, plan: Option<f64>| SheetScale { paper: Some([36.0, 24.0]), ..sc(sheet, scale, plan) };
    let set = vec![at("A-1", 48.0, None), at("A-2", 48.0, None), at("A-4", 96.0, Some(0.125)), at("A-5", 24.0, Some(0.125))];
    let off: Vec<String> = plans_off_set_scale(&set).into_iter().map(|o| o.sheet).collect();
    assert_eq!(off, ["A-5"], "a sheet its own plans disagree with is still reported");
    // The trade's plan onto the architect's at a quarter, never one to one.
    assert_eq!(super::super::sheetreg::scale_ratio(Some(3.0), Some(12.0), 12.0), 0.25);
    assert_eq!(super::super::sheetreg::scale_ratio(None, Some(12.0), 12.0), 1.0);
}

/// Q6323: a plan imported at paper size (no scale note, none in its lettering, no dimension
/// strings) is a warning in the report, never silent; the report counts how each sheet's
/// scale was read.
#[test]
fn plans_left_at_paper_size_are_reported() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let sc = |sheet: &str, kind: &str, scale: f64, source: &str| SheetScale {
        sheet: sheet.into(),
        kind: kind.into(),
        scale,
        source: source.into(),
        plan_scale: None,
        paper: None,
    };
    job.sheet_scales = vec![
        sc("P-1", "plan", 96.0, "scale note 1/8\" = 1'-0\""),
        sc("P-2", "plan", 96.0, "scale note 1/8\" 1'-0\" (read from lettering drawn as shapes)"),
        sc("P-3", "enlarged_plan", 48.0, "dimension strings: 4 of 5 measured agree on 48x (1/4\" = 1'-0\"); no scale note read"),
        sc("P-4", "plan", 1.0, "none (the sheet in inches)"),
        sc("X-1", "schedule", 1.0, "none (the sheet in inches)"),
        sc("Q-1", "plan", 1.0, "DO NOT SCALE (the sheet in inches)"),
    ];
    let hows: Vec<&str> = job.sheet_scales.iter().map(SheetScale::how).collect();
    assert_eq!(hows, ["note", "lettering", "dimensions", "none", "none", "do not scale"]);
    let warnings = job_warnings(&job, None);
    let w = warnings.iter().find(|w| w["warning"] == "plans at paper size").expect("a plan at paper size is a warning");
    let detail = w["detail"].as_str().unwrap_or("");
    // Q6518: a DO NOT SCALE plan left at sheet size is a plan at paper size too
    assert!(detail.contains("P-4") && !detail.contains("X-1") && detail.contains("Q-1"), "{detail}");
    let r = sheet_scales_report(&job);
    assert_eq!(r["at_real_scale"], json!(3));
    assert_eq!(r["plans_at_paper_size"], json!(["P-4", "Q-1"]));
    assert_eq!(r["by"]["lettering"], json!(1));
    // every plan read at a scale: no warning
    job.sheet_scales.retain(|sc| sc.sheet != "P-4" && sc.sheet != "Q-1");
    assert!(job_warnings(&job, None).iter().all(|w| w["warning"] != "plans at paper size"));
}

/// Q6395: a floor plan read at another scale than the set's other floor plans of its paper
/// size (a misread scale note: 25x where the rest are 96x) is a warning and in the report;
/// plans of another paper size, enlarged plans, a scale the job was given and a set with no
/// agreeing majority are not.
#[test]
fn a_plan_off_the_sets_scale_is_reported() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let sc = |sheet: &str, kind: &str, scale: f64, source: &str, paper: [f64; 2]| SheetScale {
        sheet: sheet.into(),
        kind: kind.into(),
        scale,
        source: source.into(),
        plan_scale: None,
        paper: Some(paper),
    };
    let big = [42.0, 30.0];
    job.sheet_scales = vec![
        sc("P-1", "plan", 96.0, "scale note 1/8\" = 1'-0\"", big),
        sc("P-2", "plan", 96.0, "scale note 1/8\" = 1'-0\"", [30.0, 42.0]),
        sc("P-3", "plan", 25.0, "scale note 8\" 16'-8\"", big),
        sc("P-4", "plan", 96.0, "dimension strings: 4 of 5 measured agree on 96x", big),
        sc("P-5", "plan", 48.0, "option", big),
        sc("P-6", "plan", 48.0, "scale note 1/4\" = 1'-0\"", [17.0, 11.0]),
        sc("P-7", "enlarged_plan", 48.0, "scale note 1/4\" = 1'-0\"", big),
    ];
    let off = plans_off_set_scale(&job.sheet_scales);
    assert_eq!(off.len(), 1, "{off:?}");
    let o = off.first().expect("one plan off the set's scale");
    assert_eq!((o.sheet.as_str(), o.scale, o.how, o.set_scale, o.set_sheets), ("P-3", 25.0, "note", 96.0, 3));
    let warnings = job_warnings(&job, None);
    let w = warnings.iter().find(|w| w["warning"] == "plan scale differs from the set").expect("a warning");
    let detail = w["detail"].as_str().unwrap_or("");
    assert!(detail.contains("P-3 at 25x") && detail.contains("against 96x"), "{detail}");
    assert_eq!(sheet_scales_report(&job)["plans_off_set_scale"][0]["sheet"], json!("P-3"));
    // two plans at two scales: no majority, no finding
    job.sheet_scales.retain(|sc| sc.sheet == "P-1" || sc.sheet == "P-3");
    assert!(plans_off_set_scale(&job.sheet_scales).is_empty());
    assert!(job_warnings(&job, None).iter().all(|w| w["warning"] != "plan scale differs from the set"));
}

/// Q6441: a sheet whose own plan views confirm its scale is exempt from being reported, but it
/// still votes on the set's scale: a misread plan among five such sheets is reported.
#[test]
fn verified_plans_still_vote_on_the_sets_scale() {
    let sc = |sheet: &str, scale: f64, source: &str, plan: Option<f64>, paper: [f64; 2]| SheetScale {
        sheet: sheet.into(),
        kind: "plan".into(),
        scale,
        source: source.into(),
        plan_scale: plan,
        paper: Some(paper),
    };
    let paper = [36.0, 24.0];
    // Five sheets of a 1/8" plan and a 1/4" enlarged view (imported at the plan's 96x, the
    // plan's scale recorded), one misread note.
    let mut set: Vec<SheetScale> = (1..=5).map(|i| sc(&format!("S-{i}"), 96.0, "scale note 1/8\" = 1'-0\"", Some(0.125), paper)).collect();
    set.push(sc("S-6", 25.0, "scale note 8\" 16'-8\"", None, paper));
    let off: Vec<(String, f64, f64, usize)> = plans_off_set_scale(&set).into_iter().map(|o| (o.sheet, o.scale, o.set_scale, o.set_sheets)).collect();
    assert_eq!(off, vec![("S-6".to_string(), 25.0, 96.0, 5)], "the misread plan is reported against its verified peers");
    // Mixed: two verified and one unverified peer at 96x still outvote the misread plan.
    set[0].plan_scale = None;
    set.truncate(3);
    set.push(sc("S-6", 25.0, "scale note 8\" 16'-8\"", None, paper));
    let off: Vec<(String, usize)> = plans_off_set_scale(&set).into_iter().map(|o| (o.sheet, o.set_sheets)).collect();
    assert_eq!(off, vec![("S-6".to_string(), 3)]);
    // A verified sheet off the set's scale (a 1/8" roof plan among 1/4" floor plans) votes but
    // is never reported itself.
    let set = vec![
        sc("R-1", 96.0, "scale note 1/8\" = 1'-0\"", Some(0.125), paper),
        sc("F-1", 48.0, "scale note 1/4\" = 1'-0\"", None, paper),
        sc("F-2", 48.0, "scale note 1/4\" = 1'-0\"", Some(0.25), paper),
        sc("F-3", 48.0, "scale note 1/4\" = 1'-0\"", None, paper),
    ];
    assert!(plans_off_set_scale(&set).is_empty(), "{:?}", plans_off_set_scale(&set));
}

#[test]
fn an_unruled_sheets_title_block_is_where_every_sheet_prints_the_same_words() {
    // Four sheets 1000 x 600 side by side, no title-block rule (two with a border, two
    // without): each prints the project's name, address and stamp down its right edge, and
    // its own plan with its own rooms; the last two also a note at the same place.
    let mut s = crate::Session::new();
    let rects: Vec<[f64; 4]> = (0..4).map(|i| [f64::from(i) * 1200.0, 0.0, f64::from(i) * 1200.0 + 1000.0, 600.0]).collect();
    for (i, r) in rects.iter().enumerate() {
        let x0 = r[0];
        rect(&mut s, x0 + 100.0, 100.0, x0 + 700.0, 500.0);
        if i % 2 == 0 {
            rect(&mut s, x0 + 10.0, 10.0, x0 + 990.0, 590.0);
        }
        let mut texts = vec![
            ("SAMPLE INN".to_string(), 900.0, 500.0),
            ("12 MAIN ST".to_string(), 900.0, 450.0),
            ("JANE ROE".to_string(), 910.0, 300.0),
            (format!("ROOM {i}"), 300.0 + 40.0 * i as f64, 300.0),
            // The plan's own label, at one place on every sheet: left of the strip's band.
            ("OFFICE".to_string(), 400.0, 200.0),
        ];
        if i >= 2 {
            texts.push(("SEE NOTE".to_string(), 800.0, 100.0));
        }
        for (t, x, y) in texts {
            s.execute("text", &json!({"at": [x0 + x, y], "text": t, "height": 8.0})).unwrap();
        }
    }
    let frames = sheet_frames(s.doc().unwrap(), &rects);
    assert_eq!(frames.iter().map(|f| f.border).collect::<Vec<_>>(), [true, false, true, false]);
    for (f, r) in frames.iter().zip(&rects) {
        let tb = f.title_block.expect("title block found");
        // The strip starts just left of the repeated texts; the plan stays whole.
        assert!(tb[0] > r[0] + 890.0 && tb[0] < r[0] + 900.0, "{f:?}");
        assert!(f.area[2] <= tb[0] && f.area[2] > r[0] + 700.0, "{f:?}");
    }
    // One sheet alone: nothing repeats, nothing is taken.
    let one = sheet_frames(s.doc().unwrap(), &rects[..1]);
    assert!(one.first().is_some_and(|f| f.title_block.is_none()), "{one:?}");
}

#[test]
fn the_sheet_frame_is_found_and_the_plan_is_inside_it() {
    let s = furnished_sheet();
    let frames = sheet_frames(s.doc().unwrap(), &[SHEET]);
    let f = frames.first().copied().unwrap();
    assert!(f.border, "{f:?}");
    let tb = f.title_block.unwrap();
    assert!((tb[0] - 880.0).abs() < 1.0, "the strip starts at its first full-height rule: {f:?}");
    // Inside the border, left of the title block, and the whole floor in it.
    let a = f.area;
    assert!(a[0] > -179.0 && a[1] > -179.0 && a[2] < 880.0 && a[3] < 679.0, "{f:?}");
    assert!(a[0] < 0.0 && a[1] < 0.0 && a[2] > 480.0 && a[3] > 360.0, "{f:?}");
    // A region with nothing drawn: the frame is the whole region.
    let none = sheet_frames(s.doc().unwrap(), &[[5000.0, 5000.0, 6000.0, 6000.0]]);
    assert_eq!(none.first().map(|f| (f.area, f.border, f.title_block)), Some(([5000.0, 5000.0, 6000.0, 6000.0], false, None)));
}

#[test]
fn the_title_block_border_and_stamp_build_no_walls_or_rooms() {
    // Without the frame (the whole sheet a level), the title block's boxes are traced around
    // its texts, but no room is built from them: they run along no built wall (Q5291).
    let mut s = furnished_sheet();
    // A title block's line with a room's word in it: the draft takes it for a room's name
    // (its words alone - the firm, the project, the stamp - name none: Q6324).
    s.execute("text", &json!({"at": [895.0, 350.0], "text": "ACME OFFICE PARK", "height": 6.0})).unwrap();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![a_plan(None, None)];
    let r = build_job(&mut s, &job);
    let spec: cadaddy_walk3d::BuildingSpec = serde_json::from_str(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let spec_names: Vec<String> = spec.rooms.iter().map(|r| r.name.to_ascii_uppercase()).collect();
    assert!(spec_names.iter().any(|n| n == "ACME OFFICE PARK"), "the test sheet's title block must name a room: {spec_names:?}");
    for plain in ["ACME DESIGN GROUP", "SAMPLE INN", "OWNER COPY"] {
        assert!(!spec_names.iter().any(|n| n == plain), "no room word, no number: no room's name: {spec_names:?}");
    }
    assert!(r["notes"].to_string().contains("not inside built walls"), "the title block's boxes trace: {r}");
    assert_eq!(r["rooms"].as_u64(), Some(1), "the floor's room only: {r}");

    // With it: only the floor's walls, its door and its two rooms.
    let mut s = furnished_sheet();
    let f = sheet_frames(s.doc().unwrap(), &[SHEET]).first().copied().unwrap();
    job.sheet_regions = vec![a_plan(Some(f.area), f.title_block)];
    let r = build_job(&mut s, &job);
    let (n, off) = walls_built(&s);
    assert!(n >= 4, "{r}");
    assert_eq!(off, 0, "no wall from the border, title block or stamp: {r}");
    // (OFFICE and LOBBY trace as one space through the door's gap: one room.)
    assert_eq!(r["rooms"].as_u64(), Some(1), "the floor's room only: {r}");
    assert_eq!(r["doors"].as_u64(), Some(1), "{r}");
    let spec: cadaddy_walk3d::BuildingSpec = serde_json::from_str(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let names: Vec<String> = spec.rooms.iter().map(|r| r.name.to_ascii_uppercase()).collect();
    assert!(!names.is_empty() && names.iter().all(|n| n == "OFFICE" || n == "LOBBY"), "{names:?}");
}

#[test]
fn the_jobs_rooms_are_the_reading_and_what_only_the_model_traced() {
    // The partition's jambs drawn and its door shut, so OFFICE and LOBBY are two rooms
    // inside the floor's walls.
    let mut s = furnished_sheet();
    s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    line(&mut s, [238.0, 150.0], [242.0, 150.0]);
    line(&mut s, [238.0, 186.0], [242.0, 186.0]);
    s.execute("layer.current", &json!({"name": "A-DOOR"})).unwrap();
    line(&mut s, [240.0, 150.0], [240.0, 186.0]);
    let f = sheet_frames(s.doc().unwrap(), &[SHEET]).first().copied().unwrap();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![a_plan(Some(f.area), f.title_block)];
    let r = build_job(&mut s, &job);
    assert_eq!(r["rooms"].as_u64(), Some(2), "{r}");
    // The rooms stage read OFFICE 101 and LAB 103 (its door not built, so the model traced
    // no lab) on level 1, and STORAGE on level 2 (no plan built); not the lobby.
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"count": 3, "rooms": [
            {"name": "OFFICE", "number": "101", "level": "1"},
            {"name": "LAB", "number": "103", "level": "1"},
            {"name": "STORAGE", "number": "201", "level": "2"}
        ]}));
    }
    let by_level = rooms_from_model(&mut s, &mut job).expect("the model's rooms");
    assert_eq!(by_level, json!({"Level 1": 2}));
    let names_of = |job: &GuidedJob| {
        let result = job.stage(StageName::Rooms).and_then(|st| st.result.clone()).unwrap_or_default();
        let mut names: Vec<(String, String, String)> = result["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["name"].as_str().unwrap_or("").into(), r["number"].as_str().unwrap_or("").into(), r["level"].as_str().unwrap_or("").into()))
            .collect();
        names.sort_unstable();
        (names, result)
    };
    let (names, result) = names_of(&job);
    // The model's Office is the OFFICE read (its number); its Lobby, not read, is added.
    let want = [("LAB", "103", "1"), ("Lobby", "102", "Level 1"), ("OFFICE", "101", "1"), ("STORAGE", "201", "2")];
    assert_eq!(names, want.map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())), "{result}");
    assert_eq!((result["count"].as_u64(), result["read_count"].as_u64(), result["from_model"].as_u64()), (Some(4), Some(3), Some(1)));
    // Run again (a re-run of the build): the same rooms, none twice.
    rooms_from_model(&mut s, &mut job).expect("the model's rooms");
    let (again, result) = names_of(&job);
    assert_eq!(again, names, "{result}");
    assert_eq!(result["read_count"].as_u64(), Some(3));

    // A model with no rooms leaves the reading as it was.
    let mut empty = crate::Session::new();
    let mut job2 = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    if let Some(st) = job2.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"count": 1, "rooms": [{"name": "OFFICE", "level": "1"}]}));
    }
    assert!(rooms_from_model(&mut empty, &mut job2).is_none());
    assert_eq!(job2.stage(StageName::Rooms).and_then(|st| st.result.clone()), Some(json!({"count": 1, "rooms": [{"name": "OFFICE", "level": "1"}]})));
}

/// Q6582: a plan left at paper size that is no storey's floor plan (a general sheet, a
/// structural framing plan, a sheet whose stroke-lettered number and title read unsure, a
/// "title" that is an address) is left out with one finding and never asked for its scale;
/// a floor plan and a trade's plan read sure are asked, always.
#[test]
fn a_plan_with_no_scale_that_is_no_storeys_floor_plan_is_left_out_not_asked() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    job.auto = true;
    let mut regions = vec![
        region("A-101", "1", "A", "plan", 0.0),
        region("G-002", "1", "G", "plan", 200.0),
        region("S-201", "R", "S", "plan", 400.0),
        region("E-9", "R", "E", "plan", 600.0),
        region("A-102", "2", "A", "plan", 800.0),
        region("E-102", "2", "E", "plan", 1000.0),
        region("A-301", "R", "A", "plan", 1200.0),
    ];
    let strokes = |c: f64| json!({"stroke_share": 1.0, "ocr_share": 1.0, "words": 60, "confidence": c});
    let sheets = [
        json!({"number": "A-101", "title": "FIRST FLOOR PLAN", "type": "plan", "discipline": "A"}),
        json!({"number": "G-002", "title": "FIRST FLOOR CODE PLAN", "type": "plan", "discipline": "G"}),
        json!({"number": "S-201", "title": "ROOF FRAMING PLAN", "type": "plan", "discipline": "S"}),
        json!({"number": "E-9", "title": "ROOF TRUSS=QXK FRZVNO PLAN", "type": "plan", "discipline": "E", "lettering": strokes(0.58)}),
        json!({"number": "A-102", "title": "4500 Sample Avenue, Suite 200", "type": "plan", "discipline": "A"}),
        json!({"number": "E-102", "title": "SECOND FLOOR POWER PLAN", "type": "plan", "discipline": "E", "lettering": strokes(0.95)}),
        json!({"number": "A-301", "title": "ROOF FRAMING AND TRUSS LAYOUT PLAN", "type": "plan", "discipline": "A"}),
    ];
    let all: Vec<&Value> = sheets.iter().collect();
    let paper: Vec<String> = sheets.iter().filter_map(|sh| sh["number"].as_str().map(str::to_string)).collect();
    scale_questions(&mut job, StageName::Rooms, &mut regions, &paper, &all, 1.0);
    let asked: Vec<String> = job
        .stage(StageName::Rooms)
        .map(|st| st.completeness.iter().map(|q| q.question.clone()).filter(|q| q.starts_with(super::super::planscale::NO_SCALE_QUESTION)).collect())
        .unwrap_or_default();
    assert_eq!(asked.len(), 2, "only the floor plan and the trade's plan read sure are asked: {asked:#?}");
    assert!(asked.iter().any(|q| q.contains("A-101")) && asked.iter().any(|q| q.contains("E-102")), "{asked:#?}");
    for n in ["G-002", "S-201", "E-9", "A-102", "A-301"] {
        let r = regions.iter().find(|r| r.number == n).expect("region");
        assert!(r.not_built.starts_with(super::super::planscale::NOT_STOREY_PLAN), "{n} left out: {r:?}");
    }
    for n in ["A-101", "E-102"] {
        assert!(regions.iter().any(|r| r.number == n && r.not_built.is_empty()), "{n} kept");
    }
    let said: Vec<&JobFinding> = job.findings.iter().filter(|f| f.description.contains("left out of the building, not asked")).collect();
    assert_eq!(said.len(), 1, "{:#?}", job.findings);
    let d = &said[0].description;
    assert!(d.starts_with("5 plan sheet(s) with no scale"), "{d}");
    assert!(d.contains("E-9 \"ROOF TRUSS=QXK FRZVNO PLAN\": its number and title were read off strokes by the OCR alone, 58% sure"), "{d}");
    assert!(d.contains("G-002 \"FIRST FLOOR CODE PLAN\": a general sheet") && d.contains("S-201 \"ROOF FRAMING PLAN\": a structural sheet"), "{d}");
    assert!(d.contains("A-102") && d.contains("address or phone line") && d.contains("A-301") && d.contains("structural plan by its title"), "{d}");
    assert!(!said[0].blocking, "a finding, never a stop");
}

/// Q6638: a plan with no scale whose storey is built from another sheet's floor plan, read at
/// a scale (a trade's plan, a legend sheet filed as a plan), never stops an unattended job: it
/// is left out by default and listed for review. A floor plan that is its storey's only one
/// is still always asked; attended, the others are asked with leaving them out the default.
#[test]
fn a_plan_with_no_scale_beside_its_storeys_scaled_floor_plan_is_left_out_by_default_unattended() {
    let regions = || {
        vec![
            region("A-101", "1", "A", "plan", 0.0),
            region("M-105", "1", "M", "plan", 200.0),
            region("A-107", "1", "A", "plan", 400.0),
            region("A-102", "2", "A", "plan", 600.0),
            region("E-102", "2", "E", "plan", 800.0),
        ]
    };
    let sheets = [
        json!({"number": "A-101", "title": "FIRST FLOOR PLAN", "type": "plan", "discipline": "A"}),
        json!({"number": "M-105", "title": "SAMPLE NOTE REFERENCE", "type": "plan", "discipline": "M"}),
        json!({"number": "A-107", "title": "FIRST FLOOR DIMENSION PLAN", "type": "plan", "discipline": "A"}),
        json!({"number": "A-102", "title": "SECOND FLOOR PLAN", "type": "plan", "discipline": "A"}),
        json!({"number": "E-102", "title": "SECOND FLOOR POWER PLAN", "type": "plan", "discipline": "E"}),
    ];
    let all: Vec<&Value> = sheets.iter().collect();
    // A-101 is read at its scale; the others are at paper size.
    let paper: Vec<String> = ["M-105", "A-107", "A-102", "E-102"].iter().map(|s| s.to_string()).collect();
    let asked = |job: &GuidedJob| -> Vec<Question> {
        job.stage(StageName::Rooms)
            .map(|st| st.completeness.iter().filter(|q| q.question.starts_with(super::super::planscale::NO_SCALE_QUESTION)).cloned().collect())
            .unwrap_or_default()
    };
    // Unattended.
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    job.auto = true;
    let mut rs = regions();
    scale_questions(&mut job, StageName::Rooms, &mut rs, &paper, &all, 1.0);
    let qs = asked(&job);
    let names: Vec<&str> = qs.iter().map(|q| q.question.as_str()).collect();
    assert_eq!(qs.len(), 2, "level 2 has no floor plan read at a scale, so its plans are asked: {names:#?}");
    assert!(qs.iter().all(|q| job.always_ask.contains(&q.id)), "always asked: {names:#?}");
    assert!(names.iter().any(|q| q.contains("A-102")) && names.iter().any(|q| q.contains("E-102")), "{names:#?}");
    for n in ["M-105", "A-107"] {
        let r = rs.iter().find(|r| r.number == n).expect("region");
        assert!(r.not_built.starts_with(super::super::planscale::NOT_STOREY_PLAN) && r.not_built.contains("A-101"), "{n} left out: {r:?}");
    }
    assert!(rs.iter().any(|r| r.number == "A-101" && r.not_built.is_empty()), "the floor plan is built");
    let said: Vec<&JobFinding> = job.findings.iter().filter(|f| f.description.contains("left out of the building by default, for review")).collect();
    assert_eq!(said.len(), 1, "{:#?}", job.findings);
    let d = &said[0].description;
    assert!(d.starts_with("2 plan sheet(s)") && d.contains("M-105 \"SAMPLE NOTE REFERENCE\": its storey's floor plan is A-101"), "{d}");
    assert!(d.contains("A-107"), "{d}");
    assert!(!said[0].blocking, "a finding, never a stop");
    // Attended: asked, leaving them out the default; the storeys' own floor plans always.
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let mut rs = regions();
    scale_questions(&mut job, StageName::Rooms, &mut rs, &paper, &all, 1.0);
    let qs = asked(&job);
    assert_eq!(qs.len(), 4, "{qs:#?}");
    for q in &qs {
        let trade = q.question.contains("M-105") || q.question.contains("A-107");
        assert_eq!(job.always_ask.contains(&q.id), !trade, "{}", q.question);
        assert_eq!(q.default.as_deref(), trade.then_some(super::super::planscale::LEAVE_OUT), "{}", q.question);
    }
    assert!(rs.iter().all(|r| r.not_built.is_empty()), "nothing left out before the answers");
}

/// Q6892: a trade sheet's titled plan view with the sheet's air device schedule and notes
/// printed over it, their linework touching the plan's. Each point of the sheet went to the
/// nearest view, so the plan view took in the notes and the schedule: its linework ran the
/// sheet's full height, wider than the plan it is laid on, and its fit had nothing to weigh. A
/// titled view keeps what lies in its region and within 8' of it; a ruled table beside it is
/// a view of its own, a table inside the plan's region the plan's.
#[test]
fn a_titled_views_linework_stops_short_of_the_notes_and_schedules_beyond_it() {
    use cadaddy_doc::{Common, EntityKind, Line, Space, geom::Vec3};
    let mut d = cadaddy_doc::Drawing::default();
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        let l = Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
    };
    // Four sheets of one title block (its border, strip and rows: the template left out of the
    // sheets' linework), the first printing the plan, a run of notes over it and a schedule.
    for i in 0..4 {
        let x0 = 2000.0 * f64::from(i);
        for (a, b) in [
            ([20.0, 20.0], [1708.0, 20.0]),
            ([1708.0, 20.0], [1708.0, 1132.0]),
            ([1708.0, 1132.0], [20.0, 1132.0]),
            ([20.0, 1132.0], [20.0, 20.0]),
            ([1550.0, 20.0], [1550.0, 1132.0]),
            ([1550.0, 200.0], [1708.0, 200.0]),
            ([1550.0, 400.0], [1708.0, 400.0]),
        ] {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    }
    // The plan: rooms in [100, 100] - [700, 500].
    for k in 0..7 {
        let x = 100.0 + 100.0 * f64::from(k);
        line([x, 100.0], [x, 500.0]);
    }
    for k in 0..5 {
        let y = 100.0 + 100.0 * f64::from(k);
        line([100.0, y], [700.0, y]);
    }
    // Notes from the plan's top up to the sheet's (strokes a few inches apart, touching).
    for k in 0..30 {
        let y = 520.0 + 20.0 * f64::from(k);
        line([120.0, y], [680.0, y]);
    }
    // A schedule to the right: a ruled table.
    for k in 0..8 {
        line([900.0, 600.0 + 40.0 * f64::from(k)], [1400.0, 600.0 + 40.0 * f64::from(k)]);
    }
    for x in [900.0, 1000.0, 1200.0, 1400.0] {
        line([x, 600.0], [x, 880.0]);
    }
    let rects: Vec<[f64; 4]> = (0..4).map(|i| [2000.0 * f64::from(i), 0.0, 2000.0 * f64::from(i) + 1728.0, 1152.0]).collect();
    let lines = crate::cmd::sheetreg::SheetLines::new(&d, &rects, 1.0, &[]);
    let plan = [100.0, 100.0, 700.0, 500.0];
    let table = [900.0, 600.0, 1400.0, 880.0];
    let views: TitledViews = (vec![(plan, "MECHANICAL PLAN".to_string())], bounding_tables(&[(plan, "MECHANICAL PLAN".to_string())], &[table]));
    assert_eq!(views.1, vec![table], "a table off the plan bounds it");
    let cut = sheet_cut(&lines, 0, &views);
    let view = cut.iter().find(|c| c.title.as_deref() == Some("MECHANICAL PLAN")).expect("the plan view");
    let b = cadaddy_geom::Bounds2::from_points(view.pts.iter().copied());
    // 8' (96 units at 1" a unit) past the region at most.
    assert!(!view.pts.is_empty() && b.max.y <= 500.0 + 96.0 + 1.0 && b.max.x <= 700.0 + 96.0 + 1.0, "the plan's linework only: {b:?}");
    assert!(view.pts.iter().any(|p| p.y > 500.0), "what stands just past it (the notes' first rows, 8' or less) stays");
    assert!(view.pts.iter().all(|p| p.y <= 597.0), "never the notes beyond: {b:?}");
    // A table drawn in the plan's region is the plan's (an equipment list in its corner).
    assert!(bounding_tables(&[(plan, "MECHANICAL PLAN".to_string())], &[[500.0, 120.0, 690.0, 200.0]]).is_empty());
}

/// Q6934: a trade sheet's titled plan view whose title's region is the plan's first row of
/// rooms, a corridor apart from the next, with a schedule 40" to its right that is read as no
/// ruled table (its lines hold no tags) and holds most of the sheet's linework. The view grew
/// by every block within its reach, the schedule too: it took in most of the sheet, so it was
/// no view and the plan was never fitted on its own. It grows by the next row of rooms, stops
/// at the schedule, and the schedule bounds it: none of the schedule's linework is the view's,
/// though it stands within the view's reach.
#[test]
fn a_titled_view_never_grows_into_most_of_its_sheet_and_the_block_it_stops_at_bounds_it() {
    use cadaddy_doc::{Common, EntityKind, Line, Space, geom::Vec3};
    let mut d = cadaddy_doc::Drawing::default();
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        let l = Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
    };
    // Four sheets of one title block (left out of the sheets' linework); the first prints the plan.
    for i in 0..4 {
        let x0 = 2000.0 * f64::from(i);
        for (a, b) in [
            ([20.0, 20.0], [1708.0, 20.0]),
            ([1708.0, 20.0], [1708.0, 1132.0]),
            ([1708.0, 1132.0], [20.0, 1132.0]),
            ([20.0, 1132.0], [20.0, 20.0]),
            ([1550.0, 20.0], [1550.0, 1132.0]),
            ([1550.0, 200.0], [1708.0, 200.0]),
            ([1550.0, 400.0], [1708.0, 400.0]),
        ] {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    }
    // Two rows of rooms a corridor apart: [100, 100] - [700, 300] and [100, 330] - [700, 530].
    for (y0, y1) in [(100.0, 300.0), (330.0, 530.0)] {
        line([100.0, y0], [700.0, y0]);
        line([100.0, y1], [700.0, y1]);
        for k in 0..7 {
            let x = 100.0 + 100.0 * f64::from(k);
            line([x, y0], [x, y1]);
        }
    }
    // The schedule, 40" right of the plan: rows 6" apart.
    for k in 0..72 {
        line([740.0, 100.0 + 6.0 * f64::from(k)], [1500.0, 100.0 + 6.0 * f64::from(k)]);
    }
    for x in [740.0, 900.0, 1100.0, 1300.0, 1500.0] {
        line([x, 100.0], [x, 526.0]);
    }
    let rects: Vec<[f64; 4]> = (0..4).map(|i| [2000.0 * f64::from(i), 0.0, 2000.0 * f64::from(i) + 1728.0, 1152.0]).collect();
    let lines = crate::cmd::sheetreg::SheetLines::new(&d, &rects, 1.0, &[]);
    let (first_row, second_row, schedule) = ([100.0, 100.0, 700.0, 300.0], [100.0, 330.0, 700.0, 530.0], [740.0, 100.0, 1500.0, 526.0]);
    let all = lines.count(0, None) as f64;
    assert!(lines.count(0, Some(&schedule)) as f64 >= VIEW_OF_ITS_SHEET * all, "the schedule is most of the sheet");
    let keeps = |r: &[f64; 4]| (lines.count(0, Some(r)) as f64) < VIEW_OF_ITS_SHEET * all;
    let mut plans = vec![(first_row, "MECHANICAL PLAN".to_string())];
    let reach = VIEW_REACH_CELLS * lines.block_cell();
    let stopped = grown_views(&mut plans, &[], &[first_row, second_row, schedule], reach, &keeps);
    assert_eq!(plans.first().map(|(r, _)| *r), Some([100.0, 100.0, 700.0, 530.0]), "grown by the next row, never the schedule");
    assert_eq!(stopped, vec![schedule], "the schedule it stopped at bounds it");
    // Without the rule's refusal it would have grown over the schedule.
    let mut free = vec![(first_row, "MECHANICAL PLAN".to_string())];
    assert!(grown_views(&mut free, &[], &[first_row, second_row, schedule], reach, &|_| true).is_empty());
    assert_eq!(free.first().map(|(r, _)| r[2]), Some(1500.0));
    let cut = sheet_cut(&lines, 0, &(plans, stopped));
    let view = cut.iter().find(|c| c.title.as_deref() == Some("MECHANICAL PLAN")).expect("the plan view is kept");
    assert!(!view.whole && view.plan, "a view of its own, not the whole sheet");
    assert!(view.pts.len() >= crate::cmd::sheetreg::MIN_POINTS, "{}", view.pts.len());
    let b = cadaddy_geom::Bounds2::from_points(view.pts.iter().copied());
    assert!(b.max.x <= 701.0 && b.max.y <= 531.0 && b.min.y >= 99.0, "the plan's linework only, none of the schedule's: {b:?}");
}
