use super::*;

/// Q6547 fix-note-range-asked-not-built-per-unit: a keynote on a typical unit's enlarged plan
/// calling for an appliance's receptacle (`PROVIDE 30A 120V RECEPTACLE FOR RANGE`) builds the
/// appliance in every room of that unit type, at the keynote's marker, with the note's
/// receptacle (its rating and mounting, inferred, the note its basis); the rooms of the other
/// type the sheet shows get none, and nothing is asked. The load calculation's per-unit line
/// counts the same.
#[test]
fn a_typical_unit_plans_appliance_keynote_is_built_in_every_room_of_its_type() {
    // `marker`: where keynote 1's marker is lettered, from the studio view's corner.
    let run = |marker: Option<[f64; 2]>, suites_kva: f64| {
        let mut s = crate::Session::new();
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("line", &json!({"points": [a, b]})).unwrap();
        };
        let unit = |s: &mut crate::Session, o: [f64; 2]| {
            let mut segs =
                vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
            for k in 1..6 {
                segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
            }
            segs.push(((0.0, 100.0), (60.0, 100.0)));
            segs.push(((100.0, 210.0), (144.0, 210.0)));
            for ((ax, ay), (bx, by)) in segs {
                line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
            }
        };
        let x0 = 4234.0;
        let lo = s.doc().unwrap().handseed;
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        // Two unit types' enlarged plans on one sheet; the keynote's marker in the first.
        let (va, vb) = ([x0 + 300.0, 200.0], [x0 + 800.0, 200.0]);
        for (v, title) in [(va, "ENLARGED STUDIO"), (vb, "ENLARGED LOFT")] {
            unit(&mut s, v);
            s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": title, "height": 7.4})).unwrap();
            s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
        }
        if let Some(m) = marker {
            s.execute("text", &json!({"at": [va[0] + m[0], va[1] + m[1]], "text": "1", "height": 4.0})).unwrap();
        }
        for (y, x, text) in [
            (1300.0, 1500.0, "ELECTRICAL KEYNOTES:"),
            (1290.0, 1500.0, "1."),
            (1290.0, 1512.0, "PROVIDE 30A 120V RECEPTACLE FOR RANGE. MOUNT ABOVE THE COUNTER."),
        ] {
            s.execute("text", &json!({"at": [x0 + x, y], "text": text, "height": 4.0})).unwrap();
        }
        let hi = s.doc().unwrap().handseed;
        // (room number, its name, level, x)
        let rooms = [
            ("201", "STUDIO", "Level 2", 10_000.0),
            ("202", "LOFT", "Level 2", 10_400.0),
            ("301", "STUDIO", "Level 3", 10_800.0),
            ("302", "LOFT", "Level 3", 11_200.0),
        ];
        for (_, _, _, x) in rooms {
            unit(&mut s, [x, 0.0]);
        }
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
        let room = |(n, name, level, x): (&str, &str, &str, f64)| json!({"name": name, "number": n, "level": level, "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
        if let Some(st) = job.stage_mut(StageName::Rooms) {
            st.result = Some(json!({"rooms": rooms.iter().map(|r| room(*r)).collect::<Vec<_>>()}));
        }
        let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        for (name, elevation) in [("Level 2", 12.0), ("Level 3", 24.0)] {
            let level: cadaddy_walk3d::Level = serde_json::from_value(
                json!({"name": name, "elevation_ft": elevation, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [9_900.0, -100.0, 11_500.0, 400.0]}),
            )
            .unwrap();
            sp.levels.push(level);
        }
        let line_of = |label: &str, kva: f64| cadaddy_walk3d::LoadSummaryLine {
            label: label.into(),
            values: vec![kva],
            text: format!("{label} {kva:.2} KVA"),
            corrections: Vec::new(),
        };
        sp.mep.load_summaries = vec![cadaddy_walk3d::LoadSummary {
            title: "UNIT FEEDER DEMAND CALCULATION".into(),
            source: "E-2".into(),
            lines: vec![line_of("SMALL APPLIANCE RECEPTACLES (3,000VA/SUITE):", 6.0), line_of("RANGE CONNECTION (2,400VA/SUITE):", suites_kva)],
            ..Default::default()
        }];
        s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
        let mut result = json!({});
        site_then_documented_objects(&mut s, &mut job, &[], None, &mut result);
        assert!(result.get("doc_objects_error").is_none(), "{result:#}");
        let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
        (sp, result, job)
    };
    let inside = Some([27.0, 12.0]);
    let (sp, result, _) = run(inside, 4.8);
    let doc = &result["doc_objects"];
    let ranges: Vec<&cadaddy_walk3d::MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind == "range").collect();
    // One in each studio (201 on Level 2 at x 10,000, 301 on Level 3 at x 10,800), none in a loft.
    let mut at: Vec<(String, f64)> = ranges.iter().map(|e| (e.level.clone(), (e.min[0] + e.max[0]) / 2.0)).collect();
    at.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(at.len(), 2, "{doc:#}");
    assert!(at[0].0 == "Level 2" && (10_000.0..=10_144.0).contains(&at[0].1), "{at:?}");
    assert!(at[1].0 == "Level 3" && (10_800.0..=10_944.0).contains(&at[1].1), "{at:?}");
    for e in &ranges {
        let p = |k: &str| e.properties.get(k).cloned().unwrap_or_default();
        assert_eq!(p("STATUS"), "derived", "{:?}", e.properties);
        assert!(p("TYPICAL_VIEW").contains("E-9 ENLARGED STUDIO"), "{:?}", e.properties);
        assert!(p("BASIS").contains("E-9 keynote 1"), "{:?}", e.properties);
        assert!(["201", "301"].contains(&p("ROOM").as_str()), "{:?}", e.properties);
        // Its receptacle: the note's, beside it, of the note's rating and mounting.
        let rec: Vec<&cadaddy_walk3d::MepEquipment> =
            sp.mep.equipment.iter().filter(|b| b.properties.get("FOR") == Some(&e.tag) && b.kind == "appliance_receptacle").collect();
        assert_eq!(rec.len(), 1, "{:#?}", sp.mep.equipment);
        let r = |k: &str| rec[0].properties.get(k).cloned().unwrap_or_default();
        assert_eq!(r("RATING"), "30 A, 120 V");
        assert!(r("MOUNTING").contains("ABOVE THE COUNTER"), "{:?}", rec[0].properties);
        assert_eq!(r("PROVENANCE"), "inferred");
        assert!(r("BASIS").contains("E-9 keynote 1: PROVIDE 30A 120V RECEPTACLE FOR RANGE"), "{}", r("BASIS"));
        assert_eq!(rec[0].level, e.level);
    }
    // Nothing asked about; the load calculation's 2 suites agree.
    assert!(doc["proposed_not_placed"].as_array().is_some_and(Vec::is_empty), "{doc:#}");
    let check = &doc["typical_room_keynotes"]["load_calculation"][0];
    assert_eq!((check["kind"].as_str(), check["built"].as_u64(), check["load_calculation"].as_u64()), (Some("range"), Some(2), Some(2)), "{doc:#}");
    assert_eq!(check["agrees"], json!(true));
    // A calculation counting 3 suites: the 2 built, the difference a finding.
    let (sp, result, job) = run(inside, 7.2);
    assert_eq!(sp.mep.equipment.iter().filter(|e| e.kind == "range").count(), 2);
    assert_eq!(result["doc_objects"]["typical_room_keynotes"]["load_calculation"][0]["agrees"], json!(false));
    assert!(
        job.findings.iter().any(|f| f.description.contains("range: 2 built in the typical rooms, the load calculation counts 3")),
        "{:?}",
        job.findings
    );
    // No marker in any view: no room is its type's; the note is asked about, never a stand-in.
    // A marker lettered on the unit's wall line, just past the view's edge: the view's still.
    let (sp, _, _) = run(Some([-6.0, 150.0]), 4.8);
    let mut at: Vec<(String, f64)> =
        sp.mep.equipment.iter().filter(|e| e.kind == "range").map(|e| (e.level.clone(), (e.min[0] + e.max[0]) / 2.0)).collect();
    at.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(at.len(), 2, "{at:?}");
    assert!((10_000.0..10_012.0).contains(&at[0].1) && (10_800.0..10_812.0).contains(&at[1].1), "just inside the studios' wall: {at:?}");
    let (sp, result, _) = run(None, 4.8);
    assert_eq!(sp.mep.equipment.iter().filter(|e| e.kind == "range").count(), 0);
    let unplaced = result["doc_objects"]["proposed_not_placed"].as_array().cloned().unwrap_or_default();
    assert!(unplaced.iter().any(|u| u["kind"] == json!("range")), "{:#}", result["doc_objects"]);
}

#[test]
fn an_object_only_a_note_names_goes_in_a_room_of_its_own_never_a_stand_in_place() {
    // A level only the MEP plans give takes a unit square far off every sheet; an empty
    // extent is inverted or infinite. None of them is a place (Q6290).
    let no_plan = [-1.0e9, -1.0e9, -1.0e9 + 1.0, -1.0e9 + 1.0];
    let empty = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let level = [100.0, 200.0, 1300.0, 1000.0];
    // Made-up rooms (level, name, outline): a range goes in a kitchen or a break room of the
    // note's level, never in another room (fix-objects-far-outside-building: a range stood
    // at its plan's middle, outside the walls).
    let rooms: Vec<(String, String, ())> =
        ["Level 1|OFFICE 101", "Level 1|BREAK ROOM 102", "Level 2|KITCHEN 201", "Level 1|CORRIDOR", "Level 2|STORAGE 202"]
            .iter()
            .map(|v| {
                let (l, n) = v.split_once('|').unwrap_or_default();
                (l.to_string(), n.to_string(), ())
            })
            .collect();
    let class = |k: &str| super::super::doc_objects::class_by_kind(k).unwrap_or_else(|| panic!("no class {k}"));
    let place = |k: &str, l: Option<&str>| super::super::doc_objects::place_rooms(class(k), &rooms, l);
    assert_eq!(place("range", Some("Level 1")), vec![1]);
    assert_eq!(place("range", Some("level 2")), vec![2]);
    assert_eq!(place("range", None), vec![1, 2], "a general note: any level's");
    // A class with no room of its own (an exit sign goes at an exit, an EV charger on the
    // site): no room is its place, whatever the rooms are called.
    assert!(place("exit_sign", None).is_empty());
    assert!(place("ev_charging_station", None).is_empty());
    // The region check itself.
    assert_eq!(plan_region_of(Some(no_plan)), None);
    assert_eq!(plan_region_of(Some(empty)), None);
    assert_eq!(plan_region_of(None), None);
    assert_eq!(plan_region_of(Some(level)), Some(level));
}

/// fix-note-proposal-beside-drawn-devices: an electrical site plan (made up, 1" = 20') that
/// draws and labels two EV chargers, and a general note on it calling for their power. The
/// plan's count is built: two chargers where they are drawn, none proposed from the note
/// (before the fix the note step ran first and proposed its own beside them: 3, and 7 with a
/// note saying five). A note giving another count is a review item, not more chargers. With
/// the symbols gone no plan says where the note's charger goes and none of the building's
/// rooms is its place (it goes on the site): asked about, never built at a stand-in place
/// (fix-objects-far-outside-building: before it was set at the plan's middle).
#[test]
fn a_note_proposes_no_objects_of_a_class_the_plan_draws() {
    use cadaddy_doc::LwPolyline;
    use cadaddy_geom::PolyVertex;
    let page = |s: &mut crate::Session, chargers: bool, note: &str| {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let mut add = |layer: &str, kind: EntityKind| {
            let _ = d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, kind);
        };
        let rect = |c: [f64; 2], hw: f64, hh: f64| {
            let v = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]];
            EntityKind::LwPolyline(LwPolyline {
                vertices: v.iter().map(|p| PolyVertex::new(cadaddy_geom::Vec2::new(c[0] + p[0], c[1] + p[1]))).collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        // The building's outline, as large as the model's walls (80 x 50 ft).
        add("-BASEC-BUILD", rect([10_480.0, 2_300.0], 480.0, 300.0));
        if chargers {
            for x in [10_200.0, 10_500.0] {
                add("E-POWR", rect([x, 3_400.0], 24.0, 18.0));
                add("E-TEXT", EntityKind::Text(text("EV CHARGER", x + 40.0, 3_395.0, 18.0)));
            }
        }
        add("E-TEXT", EntityKind::Text(text("GENERAL NOTES", 12_600.0, 4_600.0, 24.0)));
        add("E-TEXT", EntityKind::Text(text(&format!("1. {note}"), 12_600.0, 4_550.0, 18.0)));
    };
    let spec = || {
        let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        let level: cadaddy_walk3d::Level = serde_json::from_value(
            json!({"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [0.0, 0.0, 2_000.0, 1_500.0]}),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        sp.levels = vec![level];
        sp.shells.insert(
            "Level 1".into(),
            vec![[100.0, 100.0, 1_060.0, 106.0], [100.0, 694.0, 1_060.0, 700.0], [100.0, 100.0, 106.0, 700.0], [1_054.0, 100.0, 1_060.0, 700.0]],
        );
        sp
    };
    // (site chargers, note-proposed chargers, review items, the job's result)
    let run = |chargers: bool, note: &str| {
        let mut s = crate::Session::new();
        page(&mut s, chargers, note);
        s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(spec().to_json()).into();
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheet_regions = vec![SheetRegion {
            number: "E-001".into(),
            level: super::super::sitework::SITE_LEVEL.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: [9_000.0, 1_000.0, 14_000.0, 5_000.0],
            area: Some([9_000.0, 1_000.0, 14_000.0, 5_000.0]),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        }];
        let mut result = json!({});
        site_then_documented_objects(&mut s, &mut job, &[], None, &mut result);
        assert!(result.get("site_work_error").is_none() && result.get("doc_objects_error").is_none(), "{result:#}");
        let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
        let site: Vec<cadaddy_walk3d::MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind == "ev_charger").cloned().collect();
        let noted: Vec<cadaddy_walk3d::MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind == "ev_charging_station").cloned().collect();
        let asked: Vec<cadaddy_walk3d::Rfi> = sp.rfis.iter().filter(|r| r.topic.starts_with("documented objects: note count")).cloned().collect();
        (site, noted, asked, result)
    };
    // The plan draws two; the note gives no count: two, as drawn, none from the note.
    let (site, noted, asked, result) = run(true, "PROVIDE POWER FOR EV CHARGING STATIONS.");
    eprintln!("drawn + uncounted note: {} site, {} from the note", site.len(), noted.len());
    assert_eq!(site.len(), 2, "{:#}", result["site_work"]);
    assert!(noted.is_empty(), "{noted:#?} {:#}", result["doc_objects"]);
    assert!(asked.is_empty(), "{asked:?}");
    assert!(result["doc_objects"]["proposed"].as_array().is_some_and(Vec::is_empty), "{:#}", result["doc_objects"]);
    // The same in the documents' other words for them.
    let (site, noted, _, _) = run(true, "PROVIDE POWER FOR ELECTRIC VEHICLE CHARGERS.");
    assert_eq!((site.len(), noted.len()), (2, 0));
    // A note saying five: still the two drawn, and one review item with both counts.
    let (site, noted, asked, result) = run(true, "PROVIDE (5) 50A CIRCUITS FOR EV CHARGING STATIONS.");
    eprintln!("drawn + note of five: {} site, {} from the note, {} asked", site.len(), noted.len(), asked.len());
    assert_eq!((site.len(), noted.len()), (2, 0), "{:#}", result["doc_objects"]);
    assert_eq!(asked.len(), 1, "{:#}", result["doc_objects"]["note_counts_differ"]);
    let q = asked.first().unwrap_or_else(|| panic!("no review item"));
    assert_eq!(q.kind, Some(cadaddy_walk3d::RfiKind::Conflict));
    assert!(q.issue.contains("calls for 5") && q.issue.contains("draw 2"), "{}", q.issue);
    assert_eq!(q.sides.len(), 2, "{:?}", q.sides);
    assert_eq!(result["doc_objects"]["note_counts_differ"][0]["drawn"], json!(2), "{:#}", result["doc_objects"]);
    // Nothing drawn: the note's one (its count not given) has no place: listed, not built.
    let (site, noted, asked, result) = run(false, "PROVIDE POWER FOR ELECTRIC VEHICLE CHARGERS.");
    eprintln!("note only: {} site, {} from the note", site.len(), noted.len());
    assert!(site.is_empty() && asked.is_empty());
    assert!(noted.is_empty(), "{noted:#?}");
    let unplaced = result["doc_objects"]["proposed_not_placed"].as_array().cloned().unwrap_or_default();
    assert_eq!(unplaced.len(), 1, "{:#}", result["doc_objects"]);
    let u = &unplaced[0];
    assert_eq!((u["kind"].as_str(), u["count"].as_u64()), (Some("ev_charging_station"), Some(1)), "{u:#}");
    assert!(u["note"].as_str().is_some_and(|n| n.contains("E-001 note")) && u["why"].as_str().is_some_and(|w| w.contains("asked")), "{u:#}");
}

/// Q6967: a plumbing plan's two `CP` tags, its legend calling `CP` a recirculation pump; the
/// fixture schedule already placed one pump at the first tag (its kind only `pump`, its row
/// naming it RECIRCULATION PUMP). That tag is that pump: one more is built, for the second tag,
/// not two (before: the scheduled pump's words were its kind and title only, so both tags were
/// built beside it, three pumps for two drawn). The one built is in-line: set into the
/// recirculating pipe it is drawn on, centred on its axis at its centreline, not hung by its
/// class's mount; its drawn place kept beside the corrected one.
#[test]
fn a_tag_the_schedule_placed_is_not_built_twice_and_its_pump_goes_into_its_pipe() {
    let mut s = crate::Session::new();
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let mut add = |kind: EntityKind| {
            let _ = d.add(&Space::Model, Common { layer: "P-TEXT".into(), ..Common::default() }, kind);
        };
        add(EntityKind::Text(text("HOT WATER RECIRCULATION PUMP (CP)", 12_600.0, 4_600.0, 9.0)));
        for x in [10_200.0, 10_500.0] {
            add(EntityKind::Text(text("CP", x, 3_418.0, 9.0)));
        }
    }
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    let level: cadaddy_walk3d::Level = serde_json::from_value(
        json!({"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [9_000.0, 1_000.0, 14_000.0, 5_000.0]}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    sp.levels = vec![level];
    for name in ["HWR", "CW"] {
        sp.mep.systems.push(cadaddy_walk3d::MepSystem {
            name: name.into(),
            layer: name.into(),
            kind: cadaddy_walk3d::MepKind::Pipe,
            size_in: [1.0, 0.0],
            bottom_ft: 9.0,
            show: true,
            duct_type: None,
            color_index: 0,
        });
    }
    let run: cadaddy_walk3d::MepRun = serde_json::from_value(json!({
        "system": "HWR", "level": "Level 1", "points": [[10_000.0, 3_400.0], [10_700.0, 3_400.0]],
        "size_in": [0.75, 0.0], "bottoms_ft": [9.5], "size_source": "tag", "height_source": "default", "source_sheet": "P-401"
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    sp.mep.runs.push(run);
    let mut cp = cadaddy_walk3d::MepEquipment {
        tag: "CP".into(),
        kind: "pump".into(),
        level: "Level 1".into(),
        min: [10_197.0, 3_398.5],
        max: [10_203.0, 3_401.5],
        bottom_ft: 9.5,
        height_ft: 0.5,
        title: "PLUMBING FIXTURE SCHEDULE".into(),
        confidence: 0.8,
        ..Default::default()
    };
    cp.properties.insert("FIXTURE".into(), "RECIRCULATION PUMP".into());
    cp.properties.insert("TAG".into(), "CP".into());
    sp.mep.equipment.push(cp);
    s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
    s.execute("model.build", &json!({"echo": false})).unwrap_or_else(|e| panic!("{e}"));
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions = vec![SheetRegion {
        number: "P-401".into(),
        level: "Level 1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [9_000.0, 1_000.0, 14_000.0, 5_000.0],
        area: Some([9_000.0, 1_000.0, 14_000.0, 5_000.0]),
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    let place = |_: [f64; 2], _: &str| Some(cadaddy_mepfix::tagid::Sim::IDENTITY);
    let mut result = json!({});
    site_then_documented_objects(&mut s, &mut job, &[], Some(&place), &mut result);
    assert!(result.get("doc_objects_error").is_none(), "{result:#}");
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    let pumps: Vec<&cadaddy_walk3d::MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind == "recirculation_pump").collect();
    eprintln!("pumps built from the tags: {:?}", pumps.iter().map(|e| (&e.tag, e.min, e.max, e.bottom_ft)).collect::<Vec<_>>());
    assert_eq!(pumps.len(), 1, "{:#}", result["doc_objects"]);
    let p = pumps[0];
    let (cx, cy) = ((p.min[0] + p.max[0]) / 2.0, (p.min[1] + p.max[1]) / 2.0);
    assert!((cx - 10_500.0).abs() < 12.0 && (cy - 3_400.0).abs() < 1e-6, "on its pipe's axis: {cx}, {cy}");
    let mid = p.bottom_ft + p.height_ft / 2.0;
    assert!((mid - (9.5 + 0.75 / 24.0)).abs() < 1e-6, "at its pipe's centreline: {mid}");
    assert!(p.systems.iter().any(|y| y == "HWR"), "{:?}", p.systems);
    assert!(p.corrections.iter().any(|c| c.key == "position"), "its drawn place kept: {:?}", p.corrections);
    assert_eq!(result["doc_objects_inline"]["on_pipe"], json!(1), "{:#}", result["doc_objects_inline"]);
}

/// Q6983: the plan's `SP` tag, the legend calling `SP` a sump pump; the fixture schedule's
/// `SUMP PUMP` row already built that pump by the tag, 5 1/2 ft from where this step reads it
/// (each reader puts a tag's unit within its reach of the tag). The tag is that unit: no second
/// pump is built (before: none was built only while a plumbing fixture of the same row stood
/// within 4 ft of the tag; with the row equipment only, a second pump and its power box were).
#[test]
fn a_tag_the_schedule_built_apart_from_its_mark_is_not_built_twice() {
    let mut s = crate::Session::new();
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let mut add = |kind: EntityKind| {
            let _ = d.add(&Space::Model, Common { layer: "P-TEXT".into(), ..Common::default() }, kind);
        };
        add(EntityKind::Text(text("ELEVATOR PIT SUMP PUMP (SP)", 12_600.0, 4_600.0, 9.0)));
        add(EntityKind::Text(text("SP", 10_200.0, 3_418.0, 9.0)));
    }
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    let level: cadaddy_walk3d::Level = serde_json::from_value(
        json!({"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [9_000.0, 1_000.0, 14_000.0, 5_000.0]}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    sp.levels = vec![level];
    let mut pump = cadaddy_walk3d::MepEquipment {
        tag: "SP".into(),
        kind: "pump".into(),
        level: "Level 1".into(),
        min: [10_257.0, 3_415.0],
        max: [10_265.0, 3_423.0],
        bottom_ft: 0.0,
        height_ft: 1.0,
        title: "PLUMBING FIXTURE SCHEDULE".into(),
        confidence: 0.8,
        ..Default::default()
    };
    pump.properties.insert("FIXTURE".into(), "SUMP PUMP".into());
    pump.properties.insert("TAG".into(), "SP".into());
    sp.mep.equipment.push(pump);
    s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
    s.execute("model.build", &json!({"echo": false})).unwrap_or_else(|e| panic!("{e}"));
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions = vec![SheetRegion {
        number: "P-401".into(),
        level: "Level 1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [9_000.0, 1_000.0, 14_000.0, 5_000.0],
        area: Some([9_000.0, 1_000.0, 14_000.0, 5_000.0]),
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    let place = |_: [f64; 2], _: &str| Some(cadaddy_mepfix::tagid::Sim::IDENTITY);
    let mut result = json!({});
    site_then_documented_objects(&mut s, &mut job, &[], Some(&place), &mut result);
    assert!(result.get("doc_objects_error").is_none(), "{result:#}");
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    let pumps: Vec<(&str, &str)> = sp.mep.equipment.iter().filter(|e| e.kind.contains("pump")).map(|e| (e.tag.as_str(), e.kind.as_str())).collect();
    assert_eq!(pumps, [("SP", "pump")], "{:#}", result["doc_objects"]);
}

/// fix-note-device-per-instance: a general note on a low-voltage page placing a device at each
/// host (`WIRELESS ACCESS POINT MOUNTED OVER THE LOW VOLTAGE OUTLET BEHIND THE TV IN EACH GUEST
/// ROOM`) builds one at each host it names, where the host stands and at its height, the note
/// its basis: two made-up guest rooms with a TV outlet and a data outlet each, an office with a
/// TV outlet. Before the fix the note built none (0 of 2). The same note in the finding's
/// words (`WILL BE MOUNTED OVER … IN GUEST ROOMS BEHIND THE TV LOCATION`) builds the same two;
/// with no TV outlet in the rooms the note matches no host: listed, and one goes in each guest
/// room as a note calling for one there does.
#[test]
fn a_note_placing_a_device_at_each_host_builds_one_at_each() {
    use cadaddy_geom::Vec2;
    // (TV outlets drawn in the guest rooms, data outlets there, the note) → (the access points,
    // the connection boxes, the doc objects report, the job)
    let run = |tv_in_rooms: bool, data_in_rooms: bool, note: &str| {
        let mut s = crate::Session::new();
        s.execute(
            "bspec.set",
            &json!({"replace": true, "spec": {"units_per_foot": 12, "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 600], "base": [0, 0]}]}}),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        // (room, its x): two guest rooms, an office.
        let rooms = [("GUEST ROOM 7A", 0.0), ("GUEST ROOM 7B", 200.0), ("OFFICE 7C", 400.0)];
        let dv = |tag: &str, kind: &str, at: [f64; 2], aff: f64| super::super::readers::ReadDevice {
            tag: tag.into(),
            kind: kind.into(),
            at,
            sheet: "QT-1".into(),
            level: "Level 1".into(),
            aff_in: Some(aff),
            ..Default::default()
        };
        let mut devices = Vec::new();
        for (name, x) in rooms {
            let office = name.starts_with("OFFICE");
            if tv_in_rooms || office {
                // (in the wall, just outside the room's outline)
                devices.push(dv("TV", "low_voltage_outlet", [x + 70.0, -2.0], 60.0));
            }
            if data_in_rooms || office {
                devices.push(dv("D", "data_outlet", [x + 130.0, 90.0], 18.0));
            }
        }
        super::super::readers::place_devices(&mut s, &devices, "test").unwrap_or_else(|e| panic!("{e}"));
        let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        super::super::propfill::build_devices(d, &sp);
        for (name, x) in rooms {
            let outline = [Vec2::new(x, 0.0), Vec2::new(x + 144.0, 0.0), Vec2::new(x + 144.0, 180.0), Vec2::new(x, 180.0)];
            super::super::bspec::add_room_element(d, &sp, "Level 1", &outline, name, Vec2::ZERO, &[]).unwrap_or_else(|| panic!("room {name}"));
        }
        // The low-voltage legend page's general notes.
        let mut page = cadaddy_doc::Drawing::default();
        for (v, y, h) in [("GENERAL NOTES", 4_600.0, 24.0), (format!("1. {note}").as_str(), 4_550.0, 18.0)] {
            let _ = page.add(&Space::Model, Common { layer: "T-TEXT".into(), ..Common::default() }, EntityKind::Text(text(v, 12_600.0, y, h)));
        }
        let pages = vec![("QT-0".to_string(), page)];
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let mut result = json!({});
        site_then_documented_objects(&mut s, &mut job, &pages, None, &mut result);
        assert!(result.get("doc_objects_error").is_none(), "{result:#}");
        let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
        let waps: Vec<cadaddy_walk3d::MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind == "wireless_access_point").cloned().collect();
        let boxes = sp.mep.equipment.iter().filter(|e| e.properties.get("DOC_OBJECT").is_some_and(|v| v == "connection")).count();
        (waps, boxes, result["doc_objects"].clone(), job)
    };
    let mid = |e: &cadaddy_walk3d::MepEquipment| Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
    let each_at_tv = |waps: &[cadaddy_walk3d::MepEquipment], doc: &Value| {
        assert_eq!(waps.len(), 2, "one in each guest room, none in the office: {doc:#}");
        let xs: Vec<f64> = waps.iter().map(|e| mid(e).x).collect();
        for want in [70.0, 270.0] {
            assert!(xs.iter().any(|x| (x - want).abs() <= 12.0), "at the TV outlet ({want}): {xs:?}");
        }
        for e in waps {
            let p = |k: &str| e.properties.get(k).cloned().unwrap_or_default();
            assert!((mid(e).y + 2.0).abs() <= 12.0, "at its outlet: {:?}", mid(e));
            assert_eq!((p("STATUS").as_str(), p("PROVENANCE").as_str()), ("derived", "derived"), "{:?}", e.properties);
            assert!(p("BASIS").contains("QT-0 note"), "{}", p("BASIS"));
            assert!(p("HOST").contains("low voltage outlet"), "{}", p("HOST"));
            assert!(p("ROOM").starts_with("GUEST ROOM"), "{:?}", e.properties);
            // Over the outlet: its middle at the outlet's 60" (its 1.5" body).
            let centre_in = (e.bottom_ft + e.height_ft / 2.0) * 12.0;
            assert!((centre_in - 60.0).abs() <= 1.0, "at the outlet's height: {centre_in}");
        }
    };
    let (waps, boxes, doc, job) = run(true, true, "WIRELESS ACCESS POINT MOUNTED OVER THE LOW VOLTAGE OUTLET BEHIND THE TV IN EACH GUEST ROOM.");
    eprintln!("note in each guest room: {} access points", waps.len());
    each_at_tv(&waps, &doc);
    // The outlet it is set over is its data connection: no box of its own.
    assert_eq!(boxes, 0, "{doc:#}");
    let call = &doc["host_calls"][0];
    assert_eq!((call["hosts_matched"].as_u64(), call["placed"].as_u64(), call["rooms"].as_u64()), (Some(2), Some(2), Some(2)), "{doc:#}");
    assert!(job.findings.iter().any(|f| f.description.contains("2 object(s) a note puts at each of its hosts")), "{:?}", job.findings);
    // The finding's own wording: no PROVIDE, no EACH; the rooms plural, the TV after them.
    let (waps, _, doc, _) =
        run(true, true, "THE WIRELESS ACCESS POINT WILL BE MOUNTED OVER THE SINGLE GANG LOW VOLTAGE OUTLET IN GUEST ROOMS BEHIND THE TV LOCATION.");
    each_at_tv(&waps, &doc);
    // A guest room whose only low-voltage outlet is a data outlet: that one is the room's
    // (nothing there tells another apart), at its height.
    let note = "WIRELESS ACCESS POINT MOUNTED OVER THE LOW VOLTAGE OUTLET BEHIND THE TV IN EACH GUEST ROOM.";
    let (waps, _, doc, _) = run(false, true, note);
    assert_eq!(waps.len(), 2, "{doc:#}");
    for e in &waps {
        assert!((mid(e).x - 130.0).rem_euclid(200.0) <= 12.0 && ((e.bottom_ft + e.height_ft / 2.0) * 12.0 - 18.0).abs() <= 1.0, "{e:?}");
    }
    // No low-voltage outlet in the guest rooms: no host; listed, and one in each guest room
    // (its place there not drawn), none in the office.
    let (waps, _, doc, _) = run(false, false, note);
    assert_eq!(waps.len(), 2, "{doc:#}");
    assert!(waps.iter().all(|e| e.properties.get("DOC_OBJECT").is_some_and(|v| v == "note_rooms")), "{waps:#?}");
    assert!(waps.iter().all(|e| (0.0..=144.0).contains(&mid(e).x.rem_euclid(200.0))), "{waps:#?}");
    let none = &doc["notes_matching_no_host"][0];
    assert_eq!(none["kind"].as_str(), Some("wireless_access_point"), "{doc:#}");
    assert!(none["why_none"].as_str().is_some_and(|w| w.contains("no low voltage outlet")), "{none:#}");
}

/// fix-note-device-per-instance: `ABOVE EACH DOOR WITH A CARD READER`: the doors with a card
/// reader beside them are the hosts (what tells a host apart may be another object by it),
/// each box 6" over its door's head; a door that already has one gets none.
#[test]
fn a_device_above_each_door_with_a_card_reader_goes_over_those_doors() {
    use super::super::doc_objects as dob;
    use cadaddy_geom::Vec2;
    let host = |what: &str, x: f64, top: Option<f64>| HostEl {
        have: dob::words(what),
        label: what.to_ascii_lowercase(),
        level: "Level 1".into(),
        at: Vec2::new(x, 0.0),
        centre_in: top.map(|t| t / 2.0),
        top_in: top,
        normal: None,
        outlet: false,
        room_at: None,
    };
    // Three doors; card readers by the first and the third (2 ft off), none by the second.
    let hosts = vec![
        host("door", 0.0, Some(84.0)),
        host("door", 240.0, Some(84.0)),
        host("door", 480.0, Some(96.0)),
        host("card reader CR", 24.0, None),
        host("card reader CR", 504.0, None),
    ];
    let n = dob::note_objects("PROVIDE A DOOR-AJAR JUNCTION BOX ABOVE EACH DOOR WITH A CARD READER.")
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("no class"));
    let h = n.host.clone().unwrap_or_else(|| panic!("no host"));
    let call = HostCall { class: n.class, n: 1, host: &h, level: "", number: "QT-0", cite: "QT-0 note: …", via: "" };
    let mut found = Vec::new();
    let row = place_at_hosts(&call, &hosts, &[], &[], &mut found, 12.0);
    assert_eq!((row["hosts_named"].as_u64(), row["hosts_matched"].as_u64(), row["placed"].as_u64()), (Some(3), Some(2), Some(2)), "{row:#}");
    let at: Vec<(f64, f64)> = found.iter().map(|f| (f.at.x, f.bottom_ft.unwrap_or(f64::NAN) * 12.0)).collect();
    assert_eq!(at, vec![(0.0, 90.0), (480.0, 102.0)], "over each door's head by the rules' 6 in: {found:?}");
    assert!(found.iter().all(|f| f.how == dob::How::Host && f.source.contains("above each door / card reader")), "{found:?}");
    // One already over the first door: only the third gets one.
    let existing = vec![("door_ajar_box".to_string(), String::new(), "Level 1".to_string(), Vec2::new(0.0, 6.0), String::new())];
    let mut found = Vec::new();
    let row = place_at_hosts(&call, &hosts, &[], &existing, &mut found, 12.0);
    assert_eq!((row["placed"].as_u64(), row["already_there"].as_u64(), found.len()), (Some(1), Some(1), 1), "{row:#}");
}

/// fix-note-device-per-instance: a keynote `… ACCESS POINT MOUNTED OVER OUTLET` laid into two
/// rooms: each one over the outlet in its own room by its marker (never the next room's
/// nearer one, never two over one), at the outlet's height; one with no outlet in reach stays
/// at its marker.
#[test]
fn a_keynote_object_goes_over_the_host_its_note_names_in_its_own_room() {
    use super::super::doc_objects::{Found, How};
    use cadaddy_geom::Vec2;
    let note = "PROVIDE DUAL DATA OUTLET WITH WIRELESS ACCESS POINT MOUNTED OVER OUTLET.";
    let wap = |x: f64, y: f64| Found {
        kind: "wireless_access_point".into(),
        how: How::Keynote,
        level: "Level 1".into(),
        at: Vec2::new(x, y),
        keynote: Some(("16".into(), note.into())),
        ..Found::default()
    };
    // Three rooms side by side (12 ft wide, 3 in apart: the walls between them).
    let room = |x: f64| {
        let o = vec![Vec2::new(x, 0.0), Vec2::new(x + 141.0, 0.0), Vec2::new(x + 141.0, 144.0), Vec2::new(x, 144.0)];
        ("Level 1".to_string(), format!("UNIT {x}"), o)
    };
    let rooms = vec![room(0.0), room(144.0), room(288.0)];
    let outlet = |x: f64, y: f64| {
        let at = Vec2::new(x, y);
        HostEl {
            have: super::super::doc_objects::words("low voltage outlet TV"),
            label: format!("outlet at {x}"),
            level: "Level 1".into(),
            at,
            centre_in: Some(44.0),
            top_in: Some(46.25),
            normal: None,
            outlet: true,
            room_at: host_room("Level 1", at, "", &rooms, 12.0),
        }
    };
    // An outlet in the first two rooms' walls (just outside their outlines): the second's in
    // the wall it shares with the first, on its side.
    let hosts = vec![outlet(30.0, -2.0), outlet(145.0, 20.0)];
    assert_eq!(hosts.iter().map(|h| h.room_at).collect::<Vec<_>>(), vec![Some(0), Some(1)]);
    // A room property naming its room wins over the place.
    assert_eq!(host_room("Level 1", Vec2::new(145.0, 20.0), "UNIT 0", &rooms, 12.0), Some(0));
    assert_eq!(host_room("Level 1", Vec2::new(145.0, 200.0), "", &rooms, 12.0), None, "far outside every room");
    // The first room's marker is nearer the second room's outlet; the third room has none.
    let mut found = vec![wap(130.0, 10.0), wap(170.0, 10.0), wap(300.0, 10.0)];
    let moved = keynote_objects_to_hosts(&mut found, &hosts, &rooms, 120.0, 12.0);
    assert_eq!(moved, 2);
    assert_eq!(found.iter().map(|f| f.at.x).collect::<Vec<_>>(), vec![30.0, 145.0, 300.0], "{found:?}");
    assert_eq!(found[0].host, "outlet at 30");
    // Over it: the access point's middle at the outlet's 44 in.
    let centre = found[0].bottom_ft.map(|b| b * 12.0 + 0.75);
    assert!(centre.is_some_and(|c| (c - 44.0).abs() < 1e-6), "{centre:?}");
    assert!(found[2].host.is_empty() && found[2].bottom_ft.is_none());
}

/// Q6037: level_name canonicalises aliases to one name per real level.
/// Q6314: the roof level's framing comes from the notes on its sheets (here a structural
/// roof plan), and its parapet from the index's lowest top of parapet above the bearing, as a
/// height over the framed roof's deck; the higher tops are reported, not built.
#[test]
fn roof_documents_frame_the_roof_and_give_it_its_parapet() {
    let mut s = Session::new();
    // The structural roof plan's notes, on its sheet (x 1000–1100).
    s.execute("text", &json!({"at": [1010, 20], "text": "PRE-MANUFACTURED ROOF TRUSSES @ 16\" OC. MAX.", "height": 2})).unwrap();
    s.execute("text", &json!({"at": [1010, 30], "text": "MIN. 30\" DEEP TRUSS", "height": 2})).unwrap();
    // A truss note on another floor's sheet is not the roof's.
    s.execute("text", &json!({"at": [10, 20], "text": "FLOOR TRUSSES @ 19.2\" OC", "height": 2})).unwrap();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 10, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![region("A-1", "1", "A", "plan", 0.0), region("S-4", "R", "S", "plan", 1000.0)];
    job.index = Some(json!({"levels": [{"name": "1", "elevation_ft": 0.0}, {"name": "R", "elevation_ft": 10.0, "parapets_ft": [5.0, 7.0]}]}));
    let out = roof_documents(&mut s, &job).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let f = sp.exterior.level_framing("Roof").expect("framed");
    assert_eq!((f.member.as_str(), f.spacing_in, f.depth_in), ("truss", 16.0, 30.0), "{out}");
    assert!(f.source.starts_with("S-4: PRE-MANUFACTURED ROOF TRUSSES"), "{}", f.source);
    // It bears at the level's elevation; the level is now the roof's surface, 30" + 1.5" up.
    assert_eq!(f.bearing_ft, Some(10.0));
    assert!((sp.level("Roof").unwrap().elevation_ft - (10.0 + 31.5 / 12.0)).abs() < 1e-9);
    assert_eq!(sp.level("Level 1").unwrap().height_ft, 10.0);
    // 5' over the bearing less the 30" trusses and 1.5" deck: 2'-4.5" over the deck.
    let h = sp.exterior.level_parapet("Roof").unwrap();
    assert!((h - (5.0 - 31.5 / 12.0)).abs() < 1e-9, "{h}");
    assert!(out["roofs"][0]["parapet"]["note"].as_str().unwrap().contains("7'-0\""), "{out}");
    // A roof no sheet frames: no framing, and the parapet as high over the roof as the
    // sections mark it over the bearing.
    let mut s2 = Session::new();
    s2.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 10, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    roof_documents(&mut s2, &job).unwrap();
    let (sp2, _) = super::super::bspec::current(&s2, "test").unwrap();
    assert!(sp2.exterior.level_framing("Roof").is_none());
    assert_eq!(sp2.exterior.level_parapet("Roof"), Some(5.0));
    assert_eq!(sp2.level("Roof").unwrap().elevation_ft, 10.0);
}

/// fix-roof-deck-thickness-fixed: the roof deck is as thick as the roof plans' sheathing or
/// deck note says (here 5/8"), so the roof's surface stands the members and that deck over
/// the bearing; with no note, a project rule sets it; with neither, the rule's usual deck,
/// marked as a default.
#[test]
fn roof_documents_take_the_deck_from_the_sheathing_note_else_a_project_rule() {
    let setup = |notes: &[&str]| {
        let mut s = Session::new();
        for (i, t) in notes.iter().enumerate() {
            s.execute("text", &json!({"at": [1010, 20 + 10 * i], "text": t, "height": 2})).unwrap();
        }
        s.execute(
            "bspec.set",
            &json!({"replace": true, "spec": {"levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 30, "ceiling_ft": 9},
                {"name": "Roof", "elevation_ft": 30, "height_ft": 4, "ceiling_ft": 4}
            ]}}),
        )
        .unwrap();
        s
    };
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![region("A-1", "1", "A", "plan", 0.0), region("S-4", "R", "S", "plan", 1000.0)];
    job.index = Some(json!({"levels": [{"name": "1", "elevation_ft": 0.0}, {"name": "R", "elevation_ft": 30.0}]}));
    let framed = |s: &Session| {
        let (sp, _) = super::super::bspec::current(s, "test").unwrap();
        let f = sp.exterior.level_framing("Roof").cloned().expect("framed");
        (f, sp.level("Roof").unwrap().elevation_ft)
    };
    // The note: 24" trusses bearing at 30', a 5/8" deck on them: the surface at 32'-0 5/8".
    let mut s = setup(&["ROOF TRUSSES @ 24\" OC, 24\" DEEP", "ROOF SHEATHING: NOMINAL 5/8\" APA RATED"]);
    roof_documents(&mut s, &job).unwrap();
    let (f, el) = framed(&s);
    assert_eq!((f.deck_in, f.deck_status), (Some(0.625), Some(cadaddy_walk3d::ValueStatus::Read)), "{}", f.source);
    assert!(f.source.contains("ROOF SHEATHING"), "{}", f.source);
    assert!((el - (32.0 + 0.625 / 12.0)).abs() < 1e-9, "{el}");
    // No note: the usual deck, marked as a default.
    let mut s = setup(&["ROOF TRUSSES @ 24\" OC, 24\" DEEP"]);
    roof_documents(&mut s, &job).unwrap();
    let (f, el) = framed(&s);
    assert_eq!((f.deck_in, f.deck_status), (Some(1.5), Some(cadaddy_walk3d::ValueStatus::Default)));
    assert!((el - (32.0 + 1.5 / 12.0)).abs() < 1e-9, "{el}");
    // A project rule sets it (over the note too: the project's choice).
    for notes in [&["ROOF TRUSSES @ 24\" OC, 24\" DEEP"][..], &["ROOF TRUSSES @ 24\" OC, 24\" DEEP", "ROOF SHEATHING: NOMINAL 5/8\" APA RATED"][..]] {
        let mut s = setup(notes);
        s.execute(
            "project.rules.set",
            &json!({"domain": "custom", "key": "trade:framing.roof_sheathing_in", "value": "0.75", "reason": "test setup"}),
        )
        .unwrap();
        roof_documents(&mut s, &job).unwrap();
        let (f, el) = framed(&s);
        assert_eq!((f.deck_in, f.deck_status), (Some(0.75), Some(cadaddy_walk3d::ValueStatus::Read)), "{notes:?}");
        assert!(f.source.contains("project rule"), "{}", f.source);
        assert!((el - (32.0 + 0.75 / 12.0)).abs() < 1e-9, "{el}");
    }
}

/// fix-parapet-one-height-per-roof: an index whose tops of parapet carry the facade of the
/// elevation marking each gives the roof one top per facade (all kept); the build stands each
/// facade's parapet at its own top.
#[test]
fn roof_documents_keep_a_top_of_parapet_per_facade() {
    let mut s = Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 10, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![region("A-1", "1", "A", "plan", 0.0)];
    job.index = Some(json!({"levels": [{"name": "1", "elevation_ft": 0.0}, {"name": "R", "elevation_ft": 10.0, "parapets_ft": [5.0, 7.0],
        "parapet_tops": [{"height_ft": 5.0, "facade": "east"}, {"height_ft": 5.0, "facade": "west"}, {"height_ft": 7.0, "facade": "north"}, {"height_ft": 7.0, "facade": "south"}]}]}));
    let out = roof_documents(&mut s, &job).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let mut kept: Vec<(String, f64)> =
        sp.exterior.level_parapets("Roof").map(|p| (p.facade.map_or(String::new(), |f| f.name().to_string()), p.height_ft)).collect();
    kept.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(kept, [("East".to_string(), 5.0), ("North".into(), 7.0), ("South".into(), 7.0), ("West".into(), 5.0)], "{out}");
    assert_eq!(out["roofs"][0]["parapet"]["by_facade"].as_array().map(Vec::len), Some(4), "{out}");
    // Without the facades, the lowest stands all round and the others are named.
    job.index = Some(json!({"levels": [{"name": "1", "elevation_ft": 0.0}, {"name": "R", "elevation_ft": 10.0, "parapets_ft": [5.0, 7.0]}]}));
    let mut s2 = Session::new();
    s2.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 10, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    let out2 = roof_documents(&mut s2, &job).unwrap();
    let (sp2, _) = super::super::bspec::current(&s2, "test").unwrap();
    assert_eq!(sp2.exterior.level_parapets("Roof").count(), 1);
    assert!(out2["roofs"][0]["parapet"]["note"].as_str().unwrap().contains("7'-0\""), "{out2}");
}

/// Q6400: each framed floor's framing comes from the notes on its own framing plans (its
/// structural sheets; a sheet of two floors frames both), never another trade's sheet; the
/// lowest storey and a floor no note frames get none.
#[test]
fn floor_documents_frame_each_floor_from_its_own_framing_plan() {
    let mut s = Session::new();
    let t = |s: &mut Session, at: [f64; 2], text: &str| {
        s.execute("text", &json!({"at": at, "text": text, "height": 2})).unwrap();
    };
    // S-2 (level 2, x 1000–1100): the typical note and a local doubled member.
    t(&mut s, [1010.0, 20.0], "FLOOR DECK ON 16\" DEEP PREFABRICATED WOOD JOISTS @ 24\" OC, U.N.O.");
    t(&mut s, [1010.0, 40.0], "DBL. 16\" LVL @ 24\" OC.");
    t(&mut s, [1010.0, 50.0], "2X8 JOISTS");
    // Q6742: members labelled over an area (a corridor's), twice; blocking is none.
    t(&mut s, [1010.0, 60.0], "2X8 @ 16\" O.C.");
    t(&mut s, [1050.0, 60.0], "2X8 @ 16\" O.C.");
    t(&mut s, [1010.0, 70.0], "2X4 BLOCKING @ 48\" O.C.");
    // S-3 (levels 3 and 4, x 2000–2100).
    t(&mut s, [2010.0, 20.0], "11 7/8\" I-JOISTS @ 19.2\" OC TYP.");
    // A mechanical sheet of level 2 (x 3000–3100) names other joists: not the floor's.
    t(&mut s, [3010.0, 20.0], "RUN DUCT BETWEEN 9 1/2\" DEEP JOISTS @ 12\" OC TYP.");
    // A foundation plan's note (level 1, on grade).
    t(&mut s, [10.0, 20.0], "14\" I-JOISTS @ 16\" OC TYP.");
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 3", "elevation_ft": 20, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 4", "elevation_ft": 30, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 5", "elevation_ft": 40, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 50, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let mut s3 = region("S-3", "3", "S", "plan", 2000.0);
    s3.levels = vec!["4".into()];
    job.sheet_regions =
        vec![region("S-1", "1", "S", "plan", 0.0), region("S-2", "2", "S", "plan", 1000.0), s3, region("M-2", "2", "M", "plan", 3000.0)];
    let out = floor_documents(&mut s, &job).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let f2 = sp.floor_framing_of("Level 2").expect("level 2 framed");
    assert_eq!((f2.member.as_str(), f2.depth_in, f2.spacing_in), ("joist", 16.0, 24.0), "{out}");
    assert!(f2.source.starts_with("S-2: FLOOR DECK"), "{}", f2.source);
    let areas: Vec<(&str, f64, f64)> = f2.area_members.iter().map(|m| (m.size.as_str(), m.depth_in, m.spacing_in)).collect();
    assert_eq!(areas, vec![("2X8", 7.25, 16.0)], "{out}");
    assert!(f2.area_members.first().is_some_and(|m| m.source == "S-2: 2X8 @ 16\" O.C."), "{:?}", f2.area_members);
    for l in ["Level 3", "Level 4"] {
        let f = sp.floor_framing_of(l).expect("framed");
        assert_eq!((f.depth_in, f.spacing_in), (11.875, 19.2), "{l}");
        assert_eq!(f.depth_status, Some(cadaddy_walk3d::ValueStatus::Read));
        assert!(f.area_members.is_empty(), "{l}");
    }
    assert!(sp.floor_framing_of("Level 1").is_none() && sp.floor_framing_of("Level 5").is_none() && sp.floor_framing_of("Roof").is_none());
    assert_eq!(out["floors"].as_array().map(Vec::len), Some(3), "{out}");
    // The spec keeps them through a save.
    let back = cadaddy_walk3d::BuildingSpec::from_json(&sp.to_json()).unwrap();
    assert_eq!(back.floor_framing, sp.floor_framing);
}

/// Q6822: a framing plan labels a corridor's members over two lines, the member over its
/// spacing (`2X8 JOISTS` / `@16" OC.`, left-aligned or set off); that is the floor's area
/// member. The members an enlarged plan of a stair on the same sheet labels (more often) are
/// that view's, not the floor's. A spacing line with no member near over it, a member line too
/// far over one or of another height joins none.
#[test]
fn a_member_labelled_over_two_lines_on_the_floors_own_view_is_its_area_member() {
    let mut s = Session::new();
    let t = |s: &mut Session, at: [f64; 2], text: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": text, "height": h})).unwrap();
    };
    // Sheet S-2 (x 1000–1100): the floor's plan (x 1000–1060) and an enlarged stair plan
    // (x 1060–1100), the typical note under them.
    t(&mut s, [1010.0, 20.0], "FLOOR DECK ON 16\" DEEP PREFABRICATED WOOD JOISTS @ 24\" OC, U.N.O.", 2.0);
    // The corridor: two lines nearly three heights apart, the upper one set a little left.
    t(&mut s, [1009.0, 55.8], "2X8 JOISTS", 2.0);
    t(&mut s, [1010.0, 50.0], "@16\" OC.", 2.0);
    // Joins none: a spacing alone, a member five heights over its spacing, one twice as tall.
    t(&mut s, [1030.0, 35.0], "@24\" OC.", 2.0);
    t(&mut s, [1040.0, 72.0], "2X10", 2.0);
    t(&mut s, [1040.0, 62.0], "@12\" OC.", 2.0);
    t(&mut s, [1025.0, 76.0], "2X6", 4.0);
    t(&mut s, [1025.0, 72.0], "@16\" OC.", 2.0);
    // The stair's own members, printed twice, the member set off left of its spacing.
    for y in [50.0, 65.0] {
        t(&mut s, [1066.0, y + 3.0], "2X12", 2.0);
        t(&mut s, [1072.0, y], "@16\" OC.", 2.0);
    }
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 20, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    let view = |title: &str, x0: f64, x1: f64| Some(SheetView { title: title.into(), rect: [x0, 30.0, x1, 80.0] });
    let mut plan = region("S-2", "2", "S", "plan", 1000.0);
    plan.view = view("SECOND FLOOR FRAMING PLAN", 1000.0, 1060.0);
    let mut stair = region("S-2", "T", "S", "enlarged_plan", 1000.0);
    stair.view = view("ENLARGED STAIR FRAMING PLAN", 1060.0, 1100.0);
    let areas = |s: &mut Session, regions: Vec<SheetRegion>| {
        let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
        job.sheet_regions = regions;
        let out = floor_documents(s, &job).unwrap();
        let (sp, _) = super::super::bspec::current(s, "test").unwrap();
        let f = sp.floor_framing_of("Level 2").cloned().unwrap_or_else(|| panic!("level 2 framed: {out}"));
        f.area_members.iter().map(|m| (m.size.clone(), m.depth_in, m.spacing_in, m.source.clone())).collect::<Vec<_>>()
    };
    let got = areas(&mut s, vec![plan.clone(), stair]);
    assert_eq!(got, vec![("2X8".to_string(), 7.25, 16.0, "S-2: 2X8 JOISTS @16\" OC.".to_string())]);
    // Without the stair's view known, its labels count on the sheet (the more printed first).
    let got = areas(&mut s, vec![plan]);
    let sizes: Vec<&str> = got.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(sizes, vec!["2X12", "2X8"]);
}

/// Q6408: each storey's notes that say what its floor is built of (the lowest's slab among
/// them) come from its structural sheets, else its architectural ones, never another trade's;
/// the storey on grade's slab notes from every structural sheet that prints one (Q6771).
#[test]
fn floor_documents_read_each_storeys_floor_notes_from_its_own_sheets() {
    let mut s = Session::new();
    let t = |s: &mut Session, at: [f64; 2], text: &str| {
        s.execute("text", &json!({"at": at, "text": text, "height": 2})).unwrap();
    };
    t(&mut s, [10.0, 20.0], "4\" POST-TENSIONED SLAB ON GRADE");
    t(&mut s, [10.0, 40.0], "SEE ARCHITECTURAL FOR FINISHES");
    // A structural general notes sheet (no level): its slab notes are the storey on grade's
    // too (the floor picks between them when it is built, Q6771), not its topping note.
    t(&mut s, [7010.0, 20.0], "5\" CONCRETE SLAB ON GRADE");
    t(&mut s, [7010.0, 40.0], "3/4\" GYPSUM CONCRETE TOPPING AT CORRIDORS");
    t(&mut s, [1010.0, 20.0], "3/4\" GYPSUM CONCRETE ON 3/4\" SHEATHING ON 11 7/8\" I-JOISTS");
    // Level 2's architectural sheet: its structural sheet said it first.
    t(&mut s, [4010.0, 20.0], "1 1/2\" GYPCRETE TOPPING");
    // Level 3: only its architectural sheet says it.
    t(&mut s, [5010.0, 20.0], "3/4\" GYPSUM CONCRETE TOPPING");
    // A plumbing sheet of level 3: not the floor's.
    t(&mut s, [6010.0, 20.0], "6\" CONCRETE SLAB AT EQUIPMENT");
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 3", "elevation_ft": 20, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 30, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.sheet_regions = vec![
        region("S-1", "1", "S", "plan", 0.0),
        region("S-2", "2", "S", "plan", 1000.0),
        region("A-2", "2", "A", "plan", 4000.0),
        region("A-3", "3", "A", "plan", 5000.0),
        region("P-3", "3", "P", "plan", 6000.0),
        region("S-0", "", "S", "notes", 7000.0),
    ];
    let out = floor_documents(&mut s, &job).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let notes = |l: &str| sp.floor_notes_of(l).iter().map(|n| (n.source.clone(), n.text.clone())).collect::<Vec<_>>();
    assert_eq!(
        notes("Level 1"),
        vec![("S-1".to_string(), "4\" POST-TENSIONED SLAB ON GRADE".to_string()), ("S-0".to_string(), "5\" CONCRETE SLAB ON GRADE".to_string())],
        "{out}"
    );
    assert_eq!(notes("Level 2"), vec![("S-2".to_string(), "3/4\" GYPSUM CONCRETE ON 3/4\" SHEATHING ON 11 7/8\" I-JOISTS".to_string())]);
    assert_eq!(notes("Level 3"), vec![("A-3".to_string(), "3/4\" GYPSUM CONCRETE TOPPING".to_string())]);
    assert!(notes("Roof").is_empty());
    let back = cadaddy_walk3d::BuildingSpec::from_json(&sp.to_json()).unwrap();
    assert_eq!(back.floor_notes, sp.floor_notes);
    // Without level 1's own sheet, its slab is the general notes' (their slab notes only).
    job.sheet_regions.retain(|r| r.number != "S-1");
    let mut s2 = Session::new();
    for (at, text) in [([7010.0, 20.0], "5\" CONCRETE SLAB ON GRADE"), ([7010.0, 40.0], "3/4\" GYPSUM CONCRETE TOPPING AT CORRIDORS")] {
        t(&mut s2, at, text);
    }
    s2.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9}
        ]}}),
    )
    .unwrap();
    floor_documents(&mut s2, &job).unwrap();
    let (sp2, _) = super::super::bspec::current(&s2, "test").unwrap();
    let n1: Vec<String> = sp2.floor_notes_of("Level 1").iter().map(|n| format!("{}: {}", n.source, n.text)).collect();
    assert_eq!(n1, vec!["S-0: 5\" CONCRETE SLAB ON GRADE".to_string()]);
    assert!(sp2.floor_notes_of("Level 2").is_empty());
}

/// Q6914: a finish plan's general note `BUMPER ON WALLS IN CORRIDOR, RE: MANUF.` (its number
/// printed on its own, the note over two lines) is kept for the specialties: on its plan's level
/// and on each floor no finish plan is drawn for (level 2 has only a floor plan), not on a floor
/// with its own finish plan (level 3).
#[test]
fn a_finish_plans_rail_note_covers_the_floors_drawn_by_no_finish_plan() {
    let mut s = Session::new();
    let t = |s: &mut Session, at: [f64; 2], text: &str| {
        s.execute("text", &json!({"at": at, "text": text, "height": 2})).unwrap();
    };
    t(&mut s, [10.0, 60.0], "GENERAL NOTES - FINISH FLOOR PLAN");
    t(&mut s, [10.0, 50.0], "3.");
    t(&mut s, [16.0, 50.0], "ALL WALL FINISH FLAT.");
    t(&mut s, [10.0, 44.0], "4.");
    t(&mut s, [16.0, 44.0], "BUMPER ON WALLS IN CORRIDOR, RE:");
    t(&mut s, [16.0, 40.0], "MANUF.");
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [
            {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Level 3", "elevation_ft": 20, "height_ft": 10, "ceiling_ft": 9},
            {"name": "Roof", "elevation_ft": 30, "height_ft": 4, "ceiling_ft": 4}
        ]}}),
    )
    .unwrap();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    job.sheet_regions =
        vec![region("A-123", "1", "A", "plan", 0.0), region("A-112", "2", "A", "plan", 1000.0), region("A-133", "3", "A", "plan", 2000.0)];
    job.sheets = Some(json!({"sheets": [
        {"number": "A-123", "title": "OVERALL FINISH PLAN", "type": "plan", "discipline": "A"},
        {"number": "A-112", "title": "SECOND FLOOR PLAN", "type": "plan", "discipline": "A"},
        {"number": "A-133", "title": "THIRD FLOOR FINISH PLAN", "type": "plan", "discipline": "A"}
    ]}));
    corner_documents_step(&mut s, &job).unwrap();
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let notes = sp.trades["wall_notes"]["notes"].as_array().cloned().unwrap_or_default();
    assert_eq!(notes.len(), 1, "{}", sp.trades);
    let n = &notes[0];
    assert_eq!(n["note"], json!("4. BUMPER ON WALLS IN CORRIDOR, RE: MANUF."), "{n}");
    assert_eq!((n["kind"].as_str(), n["rooms"].clone(), n["by_maker"].clone()), (Some("bumper rail"), json!(["CORRIDOR"]), json!(true)), "{n}");
    assert_eq!(n["levels"], json!(["Level 1", "Level 2"]), "{n}");
    assert!(n["levels_by"].as_str().is_some_and(|t| t.contains("Level 2") && t.contains("no finish plan")), "{n}");
}

/// The hotel probe (Q6869): `Q6869_CDY=<built job .cdy>` (`Q6869_SAVE=<out .cdy>` to keep it):
/// the corner notes the job's sheets give, then the specialties laid again and their corner
/// guards counted by level and room.
#[test]
#[ignore]
fn probe_corner_notes_of_a_built_job() {
    let Ok(path) = std::env::var("Q6869_CDY") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks {
        read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
        read_pdf: Some(cadaddy_io::pdf_read::read_json),
        read_dwf: None,
        write_dwfx: None,
    });
    let mut s = crate::Session::new();
    let t = web_time::Instant::now();
    let o = s.execute("open", &json!({"path": path}));
    eprintln!(
        "open: {} ({:.1} s)",
        o.map(|v| v.to_string().chars().take(120).collect::<String>()).unwrap_or_else(|e| e.to_string()),
        t.elapsed().as_secs_f64()
    );
    let Ok(Some(job)) = load_job(&s) else {
        eprintln!("no job in the model");
        return;
    };
    let t = web_time::Instant::now();
    let r = corner_documents_step(&mut s, &job);
    eprintln!("step: {r:?} ({:.1} s)", t.elapsed().as_secs_f64());
    if let Ok((sp, _)) = super::bspec::current(&s, "bim_build") {
        eprintln!("notes: {}", serde_json::to_string_pretty(&sp.trades["corner_notes"]).unwrap_or_default());
    }
    let t = web_time::Instant::now();
    match s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})) {
        Ok(v) => {
            eprintln!("checks: {}", serde_json::to_string_pretty(&v["checks"]["corner_guards"]).unwrap_or_default());
            for n in v["notes"].as_array().into_iter().flatten().filter(|n| n.as_str().is_some_and(|t| t.contains("corner"))) {
                eprintln!("note: {n}");
            }
        }
        Err(e) => eprintln!("atoms: {e}"),
    }
    eprintln!("atoms ({:.1} s)", t.elapsed().as_secs_f64());
    // Every guard: its level, room, corner and height (`Q6869_OUT`: a JSON file of them).
    if let (Ok(out), Ok(d)) = (std::env::var("Q6869_OUT"), s.doc()) {
        let mut rows = Vec::new();
        for e in d.model.iter() {
            let ps = cadaddy_doc::props::read(&e.common.xdata);
            if ps.get("at").map(cadaddy_doc::props::Prop::text).as_deref() != Some("exposed outside corner") {
                continue;
            }
            let g = |k: &str| ps.get(k).map(cadaddy_doc::props::Prop::text).unwrap_or_default();
            rows.push(json!({"level": super::bspec::made_level(e), "room": g("room"), "corner": g("corner"), "length_ft": g("length_ft"), "top": g("top"), "bottom": g("bottom"), "wall_type": g("wall_type"), "box": super::fieldview::mesh_box(e)}));
        }
        let _ = std::fs::write(&out, serde_json::to_string_pretty(&rows).unwrap_or_default());
        eprintln!("{} guards written", rows.len());
    }
}

/// The hotel probe (Q6914): `Q6914_CDY=<built job .cdy>`: the wall-rail notes and the typical
/// units' threshold codes the job's sheets give, then the specialties laid again; `Q6914_OUT`: a
/// JSON file of the thresholds and rail runs (level, room, mark, box).
#[test]
#[ignore]
fn probe_thresholds_and_rails_of_a_built_job() {
    let Ok(path) = std::env::var("Q6914_CDY") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks {
        read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
        read_pdf: Some(cadaddy_io::pdf_read::read_json),
        read_dwf: None,
        write_dwfx: None,
    });
    let mut s = crate::Session::new();
    let t = web_time::Instant::now();
    let o = s.execute("open", &json!({"path": path}));
    eprintln!(
        "open: {} ({:.1} s)",
        o.map(|v| v.to_string().chars().take(120).collect::<String>()).unwrap_or_else(|e| e.to_string()),
        t.elapsed().as_secs_f64()
    );
    let Ok(Some(job)) = load_job(&s) else {
        eprintln!("no job in the model");
        return;
    };
    let t = web_time::Instant::now();
    let r = corner_documents_step(&mut s, &job);
    eprintln!("notes step: {r:?} ({:.1} s)", t.elapsed().as_secs_f64());
    // Where the sheets print a threshold code: their views and each code's point and leader tip
    // (`Q6914_DEBUG`).
    if std::env::var("Q6914_DEBUG").is_ok()
        && let Ok(d) = s.doc()
    {
        let rooms = job_rooms(&job);
        let (types, vocabulary) = room_types(&rooms);
        for sh in job_sheet_refs(&job).iter().filter(|x| x.view.is_none() && x.discipline == "A").take(200) {
            let sub = super::printmep::sheet_drawing(d, sh);
            let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(&sub);
            let th: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|t| t.value.trim().starts_with("TH")).collect();
            if th.is_empty() {
                continue;
            }
            let (views, _) = room_views(&sub, &cadaddy_mepfix::sheet_facts::texts(&sub), &types, &vocabulary, &rooms);
            eprintln!("sheet {} ({}): views {:?}", sh.number, sh.title, views.iter().map(|v| (v.0.clone(), v.1)).collect::<Vec<_>>());
            let h = th.iter().map(|t| t.height).fold(f64::INFINITY, f64::min);
            let all: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().collect();
            let drawn = super::labelspot::drawn_copies(&sub);
            let mut kinds: Vec<cadaddy_doc::EntityKind> = Vec::new();
            for e in sub.model.iter() {
                super::labelspot::leader_pieces(&sub, e, &drawn, &mut kinds);
            }
            let opened = super::labelspot::Leaders::of(kinds.iter(), 4.0 * h).with_lettering(&all);
            for t in th {
                eprintln!("  {:?} at {:?} h {:.2} leader tip {:?}", t.value, t.at, t.height, opened.leader_end(t, &[]));
            }
        }
    }
    let t = web_time::Instant::now();
    let r = unit_codes_step(&mut s, &job);
    eprintln!("codes step: {} ({:.1} s)", r.map(|v| v.to_string()).unwrap_or_else(|e| e.to_string()), t.elapsed().as_secs_f64());
    if let Ok((sp, _)) = super::bspec::current(&s, "bim_build") {
        eprintln!("wall notes: {}", serde_json::to_string_pretty(&sp.trades["wall_notes"]).unwrap_or_default());
        if let Ok(out) = std::env::var("Q6914_CODES") {
            let _ = std::fs::write(out, serde_json::to_string(&sp.trades["unit_codes"]).unwrap_or_default());
        }
        for c in sp.trades["unit_codes"]["plan"].as_array().into_iter().flatten() {
            eprintln!(
                "plan code {} {} by {} ({}): {} rooms laid, {} of the type; {}",
                c["code"],
                c["kind"],
                c["by"],
                c["view"],
                c["rooms"].as_array().map_or(0, Vec::len),
                c["type_rooms"].as_array().map_or(0, Vec::len),
                c["said"].as_str().unwrap_or_default().chars().take(100).collect::<String>()
            );
        }
    }
    let t = web_time::Instant::now();
    match s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})) {
        Ok(v) => {
            eprintln!("unit codes: {}", serde_json::to_string_pretty(&v["checks"]["unit_codes"]).unwrap_or_default());
            eprintln!("rails: {}", serde_json::to_string_pretty(&v["checks"]["wall_rails"]).unwrap_or_default());
        }
        Err(e) => eprintln!("atoms: {e}"),
    }
    eprintln!("atoms ({:.1} s)", t.elapsed().as_secs_f64());
    if let (Ok(out), Ok(d)) = (std::env::var("Q6914_OUT"), s.doc()) {
        let mut rows = Vec::new();
        for e in d.model.iter() {
            let atom = ["threshold", "wall_rail"].into_iter().find(|k| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{k}")));
            let Some(atom) = atom else { continue };
            let ps = cadaddy_doc::props::read(&e.common.xdata);
            let g = |k: &str| ps.get(k).map(cadaddy_doc::props::Prop::text).unwrap_or_default();
            rows.push(json!({"atom": atom, "trade": g("trade"), "level": super::bspec::made_level(e), "room": g("room"), "mark": g("mark"), "door": g("door"), "leads_to": g("leads_to"), "item": g("item"), "length_ft": g("length_ft"), "ends": g("ends"), "box": super::fieldview::mesh_box(e)}));
        }
        let _ = std::fs::write(&out, serde_json::to_string_pretty(&rows).unwrap_or_default());
        eprintln!("{} rows written", rows.len());
    }
}
