use super::*;

/// fix-equipment-submittal-ratings-not-compared (Q6646): the job compared an equipment
/// submittal with the drawings only on its controller's SCCR, and only for tags of three
/// letters or more whose submittal's file name had them. A made-up set: panel QP feeds an
/// exhaust fan EF-9 on 20A/1P and a heat pump HP-9 on 25A/2P (and HP-8 beside it on 20A/2P,
/// which no submittal names); the fans' submittal names EF-9 in a list on its cover and on its
/// own page (MCA 4, MOP 15), the split systems' names HP-9 (MCA 19, MOPA 20); a disconnect
/// drawn for EF-9, and one for HP-8 beside HP-8 (none for HP-9). The RFI list must raise: EF-9
/// breaker above MOP, HP-9 breaker above MOPA, HP-9 no disconnect within sight; each with both
/// documents; HP-8 is asked nothing.
#[test]
fn equipment_submittals_are_checked_on_protection_and_disconnect_not_only_sccr() {
    use super::*;
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "Roof", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}
        ],
        "mep": {
            "panel_schedules": [{"panel": "QP", "source": "X-601", "circuits": [
                {"number": "9", "description": "EF-9", "breaker": "20", "poles": 1, "wire": "12", "source": "X-601"},
                {"number": "10", "description": "HP-9", "breaker": "25", "poles": 2, "wire": "10", "source": "X-601"},
                {"number": "14", "description": "HP-8", "breaker": "20", "poles": 2, "wire": "12", "source": "X-601"}
            ]}],
            "equipment": [
                {"tag": "EF-9", "kind": "exhaust_fan", "level": "L1", "min": [120, 120], "max": [132, 132], "height_ft": 1, "title": "FAN SCHEDULE"},
                {"tag": "HP-9", "kind": "heat_pump", "level": "Roof", "min": [600, 240], "max": [636, 276], "height_ft": 3, "title": "HEAT PUMP SCHEDULE"},
                {"tag": "HP-8", "kind": "heat_pump", "level": "Roof", "min": [672, 240], "max": [708, 276], "height_ft": 3, "title": "HEAT PUMP SCHEDULE"}
            ]
        },
        "tags": [
            {"id": "device:L1:11.5,10.5", "kind": "equipment_connection", "level": "L1", "at_ft": [11.5, 10.5],
             "fields": {"equipment": {"value": "EF-9", "source": "plan"}, "device_type": {"value": "disconnect", "source": "plan"}}},
            {"id": "device:Roof:60.0,21.5", "kind": "equipment_connection", "level": "Roof", "at_ft": [60.0, 21.5],
             "fields": {"device_type": {"value": "disconnect", "source": "plan"}}}
        ]
    });
    let mut s = Session::new();
    let r = s.execute("bspec.set", &json!({"spec": spec, "replace": true})).unwrap();
    assert!(r["errors"].as_array().is_none_or(|e| e.is_empty()), "{r}");
    // The submittals folder (its files' text given to the step).
    let dir = std::env::temp_dir().join(format!("cadaddy-q6646-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["Exhaust Fans.pdf", "Split Systems.pdf", "Plumbing Fixtures.pdf"] {
        std::fs::write(dir.join(f), b"%PDF-1.4").unwrap();
    }
    let texts = [
        (
            "Exhaust Fans.pdf",
            "--- page 1 of 3 ---\nSUBMITTAL - PROJECT A\nX NO EXCEPTIONS TAKEN\nUnit Tags: EF-12, 9\n\
                 --- page 2 of 3 ---\nMark: EF-9\nVoltage/Cycle/Phase   115/60/1\nFLA (Amps)   2.85\nMin. Circuit Ampacity (MCA)   4\nMax. Overcurrent Protection (MOP)   15\n\
                 --- page 3 of 3 ---\nMark: EF-12\nMin. Circuit Ampacity (MCA)   9\nMax. Overcurrent Protection (MOP)   30\n",
        ),
        (
            "Split Systems.pdf",
            "--- page 1 of 1 ---\nOutdoor Unit Heat Pump   HP-9\nVoltage, Phase, Cycle   V/Ph/Hz   208-230/1/60\nMCA   A.   19\nMOPA   A.   20\n",
        ),
        ("Plumbing Fixtures.pdf", "--- page 1 of 1 ---\nWC-1 water closet\n"),
    ];
    let read = |f: &str| texts.iter().find(|(n, _)| f.ends_with(n)).map(|(_, t)| t.to_string());
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    job.submittals = vec![dir.to_string_lossy().to_string()];
    let mut result = json!({});
    equipment_step_reading(&mut s, &mut job, &[], &[], &[], &mut result, &read).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap();
    let raised: Vec<&str> =
        sp.rfis.iter().filter(|r| r.kind == Some(cadaddy_walk3d::RfiKind::EquipmentElectrical)).map(|r| r.about.as_str()).collect();
    for want in ["EF-9 (protection)", "HP-9 (protection)", "HP-9 (disconnect)"] {
        assert!(raised.contains(&want), "{want} raised: {raised:?} ({result})");
    }
    assert!(!raised.iter().any(|a| a.starts_with("HP-8") || a.starts_with("EF-9 (disconnect)")), "{raised:?}");
    for r in sp.rfis.iter().filter(|r| r.kind == Some(cadaddy_walk3d::RfiKind::EquipmentElectrical)) {
        assert_eq!(r.sides.len(), 2, "both documents cited: {r:?}");
        assert!(r.sides.iter().any(|x| x.document.contains("Split Systems.pdf") || x.document.contains("Exhaust Fans.pdf")), "{r:?}");
    }
    let hp = sp.rfis.iter().find(|r| r.about == "HP-9 (protection)").unwrap();
    assert!(hp.issue.contains("25A/2P") && hp.issue.contains("20 A"), "{hp:?}");
    assert!(hp.sides.iter().any(|x| x.document == "panel QP schedule" && x.says.starts_with("25A/2P")), "{hp:?}");
    // Corrected, the drawings' value beside it: the breakers, and a disconnect built for HP-9.
    let row = |t: &str| sp.mep.equipment_electrical.iter().find(|e| e.tag == t).unwrap_or_else(|| panic!("{t} row"));
    assert_eq!(row("EF-9").corrected_ocpd, "15A/1P");
    assert_eq!(row("HP-9").corrected_ocpd, "20A/2P");
    assert!(sp.mep.equipment_electrical.iter().all(|e| e.tag != "HP-8"), "no submittal names HP-8");
    let built: Vec<&cadaddy_walk3d::tags::ElementTag> =
        sp.tags.iter().filter(|t| t.fields.get("design_value").is_some_and(|f| f.value == "not on the drawings")).collect();
    assert_eq!(built.len(), 1, "{built:?}");
    assert_eq!((built[0].level.as_str(), built[0].fields["equipment"].value.as_str()), ("Roof", "HP-9"));
    assert_eq!(built[0].fields["circuit"].value, "QP-10,12");
    assert!(job.stages.iter().all(|st| st.questions.is_empty()), "nothing asked of the units no submittal page names");
    // rfi.read {apply: true} lists them.
    let r = s.execute("rfi.read", &json!({"apply": true})).unwrap();
    assert!(r["counts"]["by_kind"]["equipment_electrical"].as_u64().is_some_and(|n| n >= 3), "{}", r["counts"]);
}

/// fix-drawn-gear-placed-by-schedule-text (Q6437): a made-up 12 x 26 ft electrical room whose
/// electrical plan draws four pieces of gear against its east wall, north to south, each
/// labelled beside its rectangle (`SWBD MDP`, `PNLBD'DP4'`, `PNLBD 'A'`, `PANEL B`); every
/// schedule says only LOCATION: ELECTRICAL ROOM, and B was lettered onto the south wall
/// before. A 2x4 fixture tagged `A` and a fifth panel the plans don't draw are by. Each
/// drawn piece goes at its rectangle (onto the level's plan by the sheet's registration), its
/// back on the east wall, marked drawn; B's lettered place is replaced; only the undrawn
/// panel is left to its schedule's location (proposed). Before the fix all five were laid out
/// from the schedules' location: measured here as the drawn-to-placed distances.
#[test]
fn gear_a_plan_draws_goes_at_its_symbol_not_its_schedules_location() {
    use super::*;
    use crate::cmd::gearbuild::{RoomBox, SubmittedGear, plan};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "QE-1", "discipline": "E", "sheet_type": "plan", "level": "1"}]}));
    job.sheets_loaded = true;
    // The sheet sits 3000 units right of the architectural plan the registration maps it onto.
    let dx = 3000.0;
    job.sheet_regions.push(SheetRegion { rect: [dx, -50.0, dx + 400.0, 400.0], ..region("QE-1", "1", "E", "plan", dx) });
    let pline = |s: &mut crate::Session, lo: [f64; 2], hi: [f64; 2]| {
        let v = json!([[lo[0] + dx, lo[1]], [hi[0] + dx, lo[1]], [hi[0] + dx, hi[1]], [lo[0] + dx, hi[1]]]);
        s.execute("pline", &json!({"vertices": v, "closed": true})).unwrap();
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str| {
        s.execute("text", &json!({"at": [at[0] + dx, at[1]], "text": t, "height": 4})).unwrap();
    };
    // The room (inside faces of its walls), its gear, labels, a fixture.
    pline(&mut s, [0.0, 0.0], [144.0, 312.0]);
    let drawn: [(&str, &str, [f64; 2], [f64; 2], [f64; 2]); 4] = [
        ("MDP", "SWBD MDP", [114.0, 250.0], [144.0, 298.0], [96.0, 272.0]),
        ("DP4", "PNLBD'DP4'", [138.0, 200.0], [144.0, 220.0], [120.0, 208.0]),
        ("A", "PNLBD 'A'", [138.0, 160.0], [144.0, 180.0], [120.0, 168.0]),
        ("B", "PANEL B", [138.0, 120.0], [144.0, 140.0], [120.0, 128.0]),
    ];
    for (_, label, lo, hi, at) in &drawn {
        pline(&mut s, *lo, *hi);
        text(&mut s, *at, label);
    }
    pline(&mut s, [20.0, 20.0], [44.0, 68.0]);
    text(&mut s, [30.0, 40.0], "A");
    let hdr = |loc: &str| [("location".to_string(), loc.to_string()), ("volts/phase".to_string(), "208Y/120V, 3PH, 4W".to_string())];
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    sp.levels = vec![cadaddy_walk3d::Level {
        name: "Level 1".into(),
        elevation_ft: 0.0,
        height_ft: 10.0,
        ceiling_ft: 9.0,
        region: Some([-100.0, -100.0, 500.0, 500.0]),
        base: None,
        attr: None,
        sheet: None,
    }];
    sp.mep.panel_schedules = ["MDP", "DP4", "A", "B", "C"]
        .iter()
        .map(|t| cadaddy_walk3d::PanelSchedule { panel: (*t).into(), header: hdr("ELECTRICAL ROOM").into_iter().collect(), ..Default::default() })
        .collect();
    let size =
        |h: f64, w: f64, d: f64, kind: &str| SubmittedGear { size_in: [h, w, d], kind: kind.into(), source: "sub".into(), ..Default::default() };
    let gear: BTreeMap<String, SubmittedGear> = [
        ("MDP", size(90.0, 48.0, 30.0, "switchboard")),
        ("DP4", size(72.0, 20.0, 6.0, "")),
        ("A", size(60.0, 20.0, 6.0, "")),
        ("B", size(60.0, 20.0, 6.0, "")),
        ("C", size(48.0, 20.0, 6.0, "")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let room = RoomBox {
        level: "Level 1".into(),
        number: "101".into(),
        name: "ELECTRICAL ROOM".into(),
        outline: vec![
            cadaddy_geom::Vec2::new(0.0, 0.0),
            cadaddy_geom::Vec2::new(144.0, 0.0),
            cadaddy_geom::Vec2::new(144.0, 312.0),
            cadaddy_geom::Vec2::new(0.0, 312.0),
        ],
        offset: cadaddy_geom::Vec2::ZERO,
        doors: Vec::new(),
        building: false,
    };
    let mid = |lo: [f64; 2], hi: [f64; 2]| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let far = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) / 12.0;
    // Before: every piece from its schedule's location, nothing at its drawing.
    let before = plan(&sp, &[], &BTreeMap::new(), &gear, std::slice::from_ref(&room), &BTreeMap::new());
    let off: Vec<(String, f64)> = drawn
        .iter()
        .map(|(t, _, lo, hi, _)| {
            let e = before.equipment.iter().find(|e| e.tag == *t).unwrap_or_else(|| panic!("{t} proposed: {:?}", before.unplaced));
            ((*t).to_string(), far(mid(e.min, e.max), mid(*lo, *hi)))
        })
        .collect();
    eprintln!("from the schedules' location, ft from the drawn symbol: {off:?}");
    assert!(off.iter().any(|(_, d)| *d > 2.0), "the reported misplacement: {off:?}");
    // The lettered B of an earlier step, on the south wall.
    let mut b = cadaddy_walk3d::MepEquipment { tag: "B".into(), kind: "panel".into(), level: "Level 1".into(), ..Default::default() };
    b.min = [60.0, 0.0];
    b.max = [80.0, 6.0];
    b.sources.insert("position".into(), crate::cmd::printcond::ROOM_PANEL_POSITION.into());
    sp.mep.equipment.push(b);
    let place = |p: [f64; 2], level: &str| {
        (level == "Level 1" && p[0] >= dx && p[0] <= dx + 400.0).then_some(cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [-dx, 0.0]))
    };
    let got = drawn_gear_onto_plans(s.doc().unwrap(), &job, &mut sp, Some(&place), std::slice::from_ref(&room), &gear);
    assert_eq!(got.placed.len(), 4, "{:?} not placeable {:?}", got.placed, got.not_placeable);
    assert_eq!(got.replaced, ["B".to_string()].into_iter().collect::<BTreeSet<_>>());
    for (t, _, lo, hi, _) in &drawn {
        let es: Vec<_> = sp.mep.equipment.iter().filter(|e| e.tag == *t).collect();
        assert_eq!(es.len(), 1, "{t} once: {es:?}");
        let e = es[0];
        assert_eq!((e.min, e.max, e.level.as_str()), (*lo, *hi, "Level 1"), "{t} at its rectangle");
        assert_eq!(e.sources.get("back").map(String::as_str), Some("x+"), "{t} backs on the east wall");
        assert_eq!(e.sources.get("status").map(String::as_str), Some("drawn"));
        assert!(e.properties["PLACEMENT"].contains("east wall"), "{:?}", e.properties);
    }
    let mdp = sp.mep.equipment.iter().find(|e| e.tag == "MDP").unwrap();
    assert_eq!((mdp.kind.as_str(), mdp.bottom_ft), ("switchboard", 0.0));
    // North to south as drawn.
    let ys: Vec<f64> = ["MDP", "DP4", "A", "B"].iter().map(|t| sp.mep.equipment.iter().find(|e| e.tag == *t).map_or(0.0, |e| e.min[1])).collect();
    assert!(ys.windows(2).all(|w| w[0] > w[1]), "{ys:?}");
    // Only the undrawn panel is left to its schedule's location.
    let after = plan(&sp, &[], &BTreeMap::new(), &gear, std::slice::from_ref(&room), &BTreeMap::new());
    assert_eq!(after.equipment.iter().map(|e| e.tag.as_str()).collect::<Vec<_>>(), ["C"]);
    // Its schedule's location names the room: located there by rule, not proposed (Q6513).
    assert_eq!(after.equipment[0].sources.get("status").map(String::as_str), Some(crate::cmd::gearbuild::LOCATED));
    // A rerun replaces its own and adds nothing.
    let again = drawn_gear_onto_plans(s.doc().unwrap(), &job, &mut sp, Some(&place), std::slice::from_ref(&room), &gear);
    assert_eq!(again.placed.len(), 4);
    assert_eq!(sp.mep.equipment.len(), 4, "{:?}", sp.mep.equipment.iter().map(|e| &e.tag).collect::<Vec<_>>());
    // No registration: nothing placed off the building.
    let mut sp2 = sp.clone();
    sp2.mep.equipment.clear();
    let none = |_: [f64; 2], _: &str| -> Option<cadaddy_mepfix::tagid::Sim> { None };
    let lost = drawn_gear_onto_plans(s.doc().unwrap(), &job, &mut sp2, Some(&none), std::slice::from_ref(&room), &gear);
    assert!(lost.placed.is_empty() && lost.not_placeable.len() == 4 && sp2.mep.equipment.is_empty(), "{:?}", lost.not_placeable);
}

/// A made-up schedules sheet (Q6359), no gear submittal: a single-line diagram (a meter socket,
/// a fused service-rated disconnect, panel PX, two ground rods, a lighting contactor fed by an
/// unsized tag), a feeder schedule (FDR-A sized, FDR-B printed `XX`) and PX's schedule (a 225 A,
/// 1-phase panel whose location no room of the model is). The panel is boxed by its rating and
/// circuits and set along the building's walls; its rows are breakers, its spare a spare; the
/// one-line's pieces stand beside it with the FDR-A feeders between them; the takeoff carries
/// every one; the unsized feeder is built by code for the contactor's rating (inferred) and a
/// review finding, never a silent zero.
/// Q6513: a riser or one-line label and a sheet's note on the electrical sheets call the
/// rooms of the panels the plans don't draw; a drawn or typical panel is not looked for.
#[test]
fn electrical_sheets_call_the_rooms_of_undrawn_panels() {
    use crate::cmd::gearbuild::CalledAt;
    use cadaddy_walk3d::{BuildingSpec, MepEquipment, PanelSchedule};
    let mut sp = BuildingSpec::default();
    for t in ["LP3", "LP9", "SB1"] {
        sp.mep.panel_schedules.push(PanelSchedule { panel: t.into(), ..Default::default() });
    }
    sp.mep.panel_schedules.push(PanelSchedule { panel: "LPT".into(), typical_of: Some(4), ..Default::default() });
    sp.mep.equipment.push(MepEquipment { tag: "SB1".into(), kind: "switchboard".into(), ..Default::default() });
    let page = |texts: &[(&str, f64, f64)]| {
        let mut d = cadaddy_doc::Drawing::default();
        for (v, x, y) in texts {
            d.add(&Space::Model, Common::default(), EntityKind::Text(text(v, *x, *y, 1.0))).ok();
        }
        d
    };
    let riser = page(&[
        ("SINGLE LINE DIAGRAM", 10.0, 90.0),
        ("PANEL 'LP3' LOCATED IN STORAGE 1104", 10.0, 50.0),
        ("PANEL 'SB1' LOCATED IN ELEC 1120", 10.0, 40.0),
        ("PANEL 'LPT' LOCATED IN UNIT", 10.0, 30.0),
    ]);
    let notes = page(&[("PNLBD 'LP9'", 5.0, 20.0), ("MOUNTED IN CORRIDOR 1110", 5.0, 18.8), ("PANEL 'LP3' LOCATED IN ELEC 1120", 60.0, 5.0)]);
    let called = called_gear_locations(&sp, &[("EX-6".to_string(), riser), ("EX-2".to_string(), notes)]);
    let at = |place: &str, source: &str| CalledAt { place: place.into(), source: source.into() };
    // In page order: the riser's first, the note's after it (plan picks the first naming a room).
    assert_eq!(called.get("LP3"), Some(&vec![at("STORAGE 1104", "EX-6 riser or one-line label"), at("ELEC 1120", "EX-2 sheet note")]), "{called:?}");
    assert_eq!(called.get("LP9"), Some(&vec![at("CORRIDOR 1110", "EX-2 sheet note")]), "{called:?}");
    assert!(!called.contains_key("SB1") && !called.contains_key("LPT"), "{called:?}");
}

#[test]
fn a_one_lines_gear_and_a_schedule_only_panel_are_built_and_taken_off_without_a_submittal() {
    use cadaddy_walk3d::{BuildingSpec, PanelCircuit, PanelSchedule};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let ckt = |n: &str, what: &str, amps: &str| PanelCircuit {
        number: n.into(),
        description: what.into(),
        breaker: amps.into(),
        poles: 1,
        ..Default::default()
    };
    let mut px = PanelSchedule {
        panel: "PX".into(),
        source: "EX-5".into(),
        circuits: vec![
            ckt("1", "LIGHTING", "20"),
            ckt("2", "RECEPTACLES", "20"),
            ckt("3", "EXTERIOR LIGHTING PHOTOCELL", "20"),
            ckt("4", "SPARE", "20"),
            ckt("5", "SPACE", ""),
        ],
        ..Default::default()
    };
    for (k, v) in [("bus amps", "225A"), ("volts/phase", "120/240V, 1PH, 3W"), ("location", "SERVICE CLOSET")] {
        px.header.insert(k.into(), v.into());
    }
    let sp = BuildingSpec {
        units_per_foot: 12.0,
        levels: serde_json::from_value(json!([
            {"name": "1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 10.0, "region": [0.0, 0.0, 600.0, 400.0]}
        ]))
        .unwrap_or_else(|e| panic!("{e}")),
        mep: cadaddy_walk3d::Mep { panel_schedules: vec![px], ..Default::default() },
        ..Default::default()
    };
    if let Ok(d) = s.doc_mut() {
        d.building_spec = Some(sp.to_json()).into();
    }
    let mut page = cadaddy_doc::Drawing::default();
    let texts: Vec<(&str, f64, f64)> = vec![
        ("SINGLE LINE DIAGRAM", 10.0, 20.0),
        ("FDR-A", 9.0, 61.0),
        ("200A METER SOCKET", 10.0, 58.0),
        ("120/240V, 1PH, 3W", 10.0, 56.8),
        ("FDR-A", 9.0, 51.0),
        ("200A/2P FUSED DISCONNECT", 10.0, 48.0),
        ("175A FUSES, NEMA 3R, SE RATED", 10.0, 46.8),
        ("FDR-A", 9.0, 41.0),
        ("PX", 10.0, 38.0),
        ("(2) GROUND RODS, #6 CU", 30.0, 38.0),
        ("FDR-B", 9.0, 31.0),
        ("30A LIGHTING CONTACTOR", 10.0, 28.0),
        ("FEEDER SCHEDULE", 102.0, 70.0),
        ("TAG", 100.0, 68.5),
        ("CONDUIT SIZE", 106.0, 68.5),
        ("CONDUCTORS", 114.0, 68.5),
        ("GROUND", 124.0, 68.5),
        ("FDR-A", 100.2, 67.0),
        ("(1) 2\"C", 106.0, 67.0),
        ("(3) #3/0 (CU)", 114.0, 67.0),
        ("#6G (CU)", 124.0, 67.0),
        ("FDR-B", 100.2, 65.5),
        ("(1) 3/4\"C", 106.0, 65.5),
        ("XX", 114.0, 65.5),
        ("XX", 124.0, 65.5),
        // The panel schedule's own cell, not one-line gear.
        ("EXTERIOR LIGHTING PHOTOCELL", 150.0, 20.0),
    ];
    for (v, x, y) in texts {
        page.add(&Space::Model, Common::default(), EntityKind::Text(text(v, x, y, 1.0))).ok();
    }
    let pages = vec![("EX-5".to_string(), page)];
    let mut result = json!({});
    gear_step(&mut s, &mut job, &pages, None, &mut result).unwrap_or_else(|e| panic!("{e}"));
    let g = &result["gear"];
    // The panel: built, its box inferred from its rating and circuits.
    assert_eq!(g["inferred_boxes"], json!(["PX"]), "{g:#}");
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    let px = sp.mep.equipment.iter().find(|e| e.tag == "PX").unwrap_or_else(|| panic!("PX not built: {g:#}"));
    assert!(px.sources.get("size").is_some_and(|v| v.starts_with("inferred")), "{:?}", px.sources);
    assert!(px.properties.get("BOX").is_some_and(|b| b.starts_with("44 H x 20 W x 5.75 D")), "{:?}", px.properties);
    // The one-line's pieces, beside it.
    let ol = &g["oneline"];
    assert_eq!(ol["by_kind"], json!({"meter_socket": 1, "disconnect": 1, "lighting_contactor": 1, "grounding_electrode": 1}), "{ol:#}");
    let disc = sp.mep.equipment.iter().find(|e| e.kind == "disconnect").unwrap_or_else(|| panic!("{ol:#}"));
    assert_eq!(disc.properties.get("SERVICE ENTRANCE RATED").map(String::as_str), Some("yes (the one-line's label)"));
    assert_eq!(disc.level, "1");
    let rods = sp.mep.grounding.as_ref().map(|g| g.electrodes.clone()).unwrap_or_default();
    assert_eq!(rods.len(), 1);
    assert_eq!((rods[0].kind.as_str(), rods[0].count, rods[0].gec_size.as_str()), ("ground_rod", 2, "#6"));
    // The coded feeders: FDR-A between the meter, the disconnect and the panel, single-phase.
    let f1: Vec<&cadaddy_walk3d::Feeder> = sp.mep.feeders.iter().filter(|f| f.tag == "FDR-A").collect();
    let ends: Vec<(&str, &str)> = f1.iter().map(|f| (f.from.as_str(), f.to.as_str())).collect();
    assert_eq!(ends, [("MTR-1", "DISC-1"), ("DISC-1", "PX")], "{:#?}", sp.mep.feeders);
    assert!(f1.iter().all(|f| f.size == "3/0" && f.phases == 2 && f.neutrals == 1 && f.ground_size == "6"), "{f1:#?}");
    // FDR-B is printed unsized: still built, the way the field sizes it for the contactor's
    // 30 A on PX's single-phase system (inferred), and a finding to confirm it.
    let fb: Vec<&cadaddy_walk3d::Feeder> = sp.mep.feeders.iter().filter(|f| f.tag == "FDR-B").collect();
    assert_eq!(fb.len(), 1, "{:#?}", sp.mep.feeders);
    assert_eq!(
        (fb[0].from.as_str(), fb[0].to.as_str(), fb[0].size.as_str(), fb[0].phases, fb[0].neutrals, fb[0].ground_size.as_str()),
        ("PX", "LC-1", "10", 2, 1, "10")
    );
    assert!(fb[0].source.starts_with("inferred (code)"), "{}", fb[0].source);
    assert_eq!(ol["unsized"], json!([{"from": "PX", "to": "LC-1", "tag": "FDR-B"}]), "{ol:#}");
    assert_eq!(
        ol["sized_by_code"],
        json!([{"from": "PX", "to": "LC-1", "tag": "FDR-B", "makeup": "3#10 + 1#10G in 0.5\" EMT", "provenance": "inferred"}]),
        "{ol:#}"
    );
    assert!(
        job.findings.iter().any(|f| f.description.contains("unsized")
            && f.description.contains("PX to LC-1 (tagged FDR-B), built by code as 3#10 + 1#10G in 0.5\" EMT (inferred)")),
        "{:#?}",
        job.findings
    );
    // The schedule's photocell row is not one-line gear.
    assert!(!sp.mep.equipment.iter().any(|e| e.kind == "photocell"));
    // Built: the feeders' conduit, the breakers, and all of it in the takeoff.
    feeder_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
    // As the job does next: the circuits routed again with the gear placed (its pieces built).
    s.execute("conduit.reroute", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    let b = s.execute("bim.breakers", &json!({"limit": 20})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((b["breakers"].as_u64(), b["spares"].as_u64(), b["spaces"].as_u64()), (Some(3), Some(1), Some(1)), "{b:#}");
    let t = s.execute("bim.takeoff", &json!({"group_by": "type", "keep": false})).unwrap_or_else(|e| panic!("{e}"));
    let lines = t["lines"].as_array().cloned().unwrap_or_default();
    let has = |what: &dyn Fn(&Value) -> bool| lines.iter().any(what);
    let item = |l: &Value| l["item"].as_str().unwrap_or_default().to_string();
    for want in ["panel PX", "Meter socket MTR-1", "Disconnect switch DISC-1", "Lighting contactor LC-1"] {
        assert!(has(&|l: &Value| item(l) == want), "{want} not in the takeoff: {:#?}", lines.iter().map(item).collect::<Vec<_>>());
    }
    assert!(has(&|l: &Value| l["category"] == "breakers" || item(l).to_ascii_lowercase().contains("breaker")), "{lines:#?}");
    assert!(has(&|l: &Value| item(l).starts_with("Ground rod")), "{lines:#?}");
    assert!(
        has(&|l: &Value| l["size"].as_str().is_some_and(|z| z.contains("3/0")) && l["length_ft"].as_f64().is_some_and(|f| f > 0.0)),
        "{lines:#?}"
    );
    // Each coded feeder's own ground from its schedule row (FDR-A's #6), and the unsized one's
    // ground by code (FDR-B's #10).
    for g in ["#6", "#10"] {
        assert!(
            has(&|l: &Value| item(l) == "Copper ground, green" && l["size"] == g && l["qty"].as_f64().is_some_and(|q| q > 0.0)),
            "no {g} ground in the takeoff: {:#?}",
            lines.iter().filter(|l| l["category"] == "wire").collect::<Vec<_>>()
        );
    }
}

/// fix-objects-far-outside-building: after the build, an element farther off its level's
/// footprint than the building is wide (a view laid at its page position, ~2,000 ft away) is
/// taken out of the model and the spec, its view named in a finding; one just outside is
/// flagged `misplaced` as before; site work (an EV charger on the site) is neither. Before the
/// fix the far one stayed in the model, only flagged.
#[test]
fn elements_far_off_the_building_are_taken_out_and_their_view_named() {
    let eq = |tag: &str, at: [f64; 2], sheet: &str, site: bool| {
        let mut sources = json!({"position": "made up"});
        if site {
            sources[super::super::sitework::MARK] = json!("site work: made up");
        }
        json!({
            "tag": tag, "kind": "fan", "level": "Level 1", "min": at, "max": [at[0] + 24.0, at[1] + 24.0],
            "bottom_ft": 0.0, "height_ft": 2.0, "properties": {"TAG_SHEET": sheet}, "sources": sources,
        })
    };
    // An 80 x 60 ft storey.
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1, "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0}],
        "shells": {"Level 1": [[0.0, 0.0, 960.0, 720.0]]},
        "mep": {"equipment": [
            eq("EQ-1", [100.0, 100.0], "Z-1", false),
            eq("EQ-2", [1_000.0, 100.0], "Z-1", false),
            eq("EQ-3", [24_000.0, 20_000.0], "Z-9", false),
            eq("EVC-1", [1_200.0, 100.0], "Z-1", true),
        ]},
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let mut s = crate::Session::new();
    s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
    let tags: BTreeSet<String> = ["EQ-1", "EQ-2", "EQ-3", "EVC-1"].iter().map(|t| t.to_string()).collect();
    build_new_mep(&mut s, sp, Vec::new(), &tags).unwrap_or_else(|e| panic!("{e}"));
    let built = |s: &crate::Session| -> BTreeMap<String, bool> {
        let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
        d.model
            .iter()
            .filter_map(|e| {
                let t = super::super::bimlook::made_tag(e, "tag")?.to_string();
                Some((t, cadaddy_doc::props::read(&e.common.xdata).get("misplaced").is_some()))
            })
            .collect()
    };
    assert_eq!(built(&s).len(), 4, "{:?}", built(&s));
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let mut result = json!({});
    misplaced_step(&mut s, &mut job, &mut result);
    let now = built(&s);
    let m = &result["misplaced"];
    assert!(!now.contains_key("EQ-3"), "the far one stays: {now:?} {m:#}");
    assert_eq!((now.get("EQ-1"), now.get("EQ-2"), now.get("EVC-1")), (Some(&false), Some(&true), Some(&false)), "{now:?} {m:#}");
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    assert!(!sp.mep.equipment.iter().any(|e| e.tag == "EQ-3") && sp.mep.equipment.len() == 3, "out of the spec too");
    assert_eq!((m["count"].as_u64(), m["unregistered_dropped"].as_u64()), (Some(1), Some(1)), "{m:#}");
    let v = &m["unregistered_views"][0];
    assert_eq!((v["sheet"].as_str(), v["level"].as_str(), v["elements"].as_u64()), (Some("Z-9"), Some("Level 1"), Some(1)), "{m:#}");
    assert!(v["nearest_ft"].as_f64().is_some_and(|f| f > 1_500.0), "{v:#}");
    let f = job.findings.iter().find(|f| f.description.contains("did not register")).unwrap_or_else(|| panic!("no finding: {:#?}", job.findings));
    assert!(f.why.contains("Z-9 for Level 1"), "{}", f.why);
}

/// fix-unplaced-equipment-parked-outside: scheduled equipment no plan draws, which build steps
/// had set at a stand-in place 176 in outside the building (a range a note proposed, a camera
/// set at a level's corner for review, the connection box beside the range) or at no place at
/// all, is taken out of the model and the spec and listed as unplaced with its schedule row and
/// an RFI each. Drawn equipment stays wherever it is drawn (one outside on its pad flagged as
/// before), so do proposed equipment inside the building and site gear a rule sets outside on
/// purpose. Before the fix the four stood in the model, only flagged `misplaced`.
#[test]
fn equipment_no_plan_places_is_listed_unplaced_not_parked_outside() {
    let eq = |tag: &str, kind: &str, lo: [f64; 2], hi: [f64; 2], props: Value, sources: Value| {
        json!({
            "tag": tag, "kind": kind, "level": "Level 1", "min": lo, "max": hi, "bottom_ft": 0.0, "height_ft": 3.0,
            "title": format!("{} SCHEDULE ROW", kind.to_ascii_uppercase()), "properties": props, "sources": sources,
        })
    };
    // An 80 x 60 ft storey; the stand-in place 176 in past its east wall.
    let x = 960.0 + 176.0;
    let site = super::super::utilityxfmr::SITE_SOURCE;
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1, "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0}],
        "shells": {"Level 1": [[0.0, 0.0, 960.0, 720.0]]},
        "mep": {"equipment": [
            eq("EQ-1", "fan", [100.0, 100.0], [124.0, 124.0], json!({"TAG_SHEET": "Z-1"}), json!({"position": "Z-1 tag EQ-1"})),
            eq("WH-2", "condensing_unit", [1_000.0, 100.0], [1_036.0, 136.0], json!({"TAG_SHEET": "Z-1"}), json!({"position": "Z-1 tag WH-2"})),
            eq("R-1", "range", [x, 300.0], [x + 30.0, 326.0],
               json!({"TAG_SHEET": "Z-2", "STATUS": "proposed", "PROVENANCE": "inferred", "VOLTS": "208"}),
               json!({"position": "proposed: a note names it but no plan draws where"})),
            eq("CAM-1", "site_camera", [x, 330.0], [x + 6.0, 336.0],
               json!({"PLACEMENT": "review: no plan draws it; set at a level's corner"}), json!({"status": "proposed"})),
            eq("POWER_BOX-1", "power_box", [x + 34.0, 300.0], [x + 38.0, 304.0],
               json!({"FOR": "R-1", "STATUS": "proposed"}), json!({"position": "beside R-1 (rules data)"})),
            eq("Q-1", "pump", [0.0, 0.0], [0.0, 0.0], json!({}), json!({})),
            eq("PNL-9", "panel", [500.0, 500.0], [520.0, 506.0], json!({"PLACEMENT": "proposed: along a wall of its room"}), json!({"status": "proposed"})),
            eq("UX-1", "transformer", [1_300.0, 500.0], [1_360.0, 560.0], json!({"PLACEMENT": "proposed: clearance rule"}),
               json!({"status": "proposed", "site": "outside the building"})),
        ]},
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let mut s = crate::Session::new();
    s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
    let tags: BTreeSet<String> = sp.mep.equipment.iter().map(|e| e.tag.clone()).collect();
    build_new_mep(&mut s, sp, Vec::new(), &tags).unwrap_or_else(|e| panic!("{e}"));
    let built = |s: &crate::Session| -> BTreeMap<String, bool> {
        let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
        d.model
            .iter()
            .filter_map(|e| {
                let t = super::super::bimlook::made_tag(e, "tag")?.to_string();
                Some((t, cadaddy_doc::props::read(&e.common.xdata).get("misplaced").is_some()))
            })
            .collect()
    };
    let before = built(&s);
    for t in ["R-1", "CAM-1", "POWER_BOX-1", "EQ-1", "WH-2"] {
        assert!(before.contains_key(t), "{t} not built: {before:?}");
    }
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let mut result = json!({});
    misplaced_step(&mut s, &mut job, &mut result);
    let now = built(&s);
    let u = &result["unplaced_equipment"];
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    let left: BTreeSet<&str> = sp.mep.equipment.iter().map(|e| e.tag.as_str()).collect();
    eprintln!("unplaced: {u:#}\nleft in the spec: {left:?}\nbuilt: {now:?}");
    assert_eq!(left, ["EQ-1", "PNL-9", "UX-1", "WH-2"].into_iter().collect::<BTreeSet<_>>(), "{u:#}");
    for t in ["R-1", "CAM-1", "POWER_BOX-1", "Q-1"] {
        assert!(!now.contains_key(t), "{t} still stands in the model: {now:?}");
    }
    // Drawn equipment stays where it is drawn; the one outside on its pad flagged as before.
    assert_eq!((now.get("EQ-1"), now.get("WH-2"), now.get("PNL-9")), (Some(&false), Some(&true), Some(&false)), "{now:?}");
    assert!(now.contains_key("UX-1"), "site gear set outside on purpose stays: {now:?}");
    // Listed with why, the schedule row and an RFI each.
    assert_eq!(u["count"].as_u64(), Some(4), "{u:#}");
    let item = |t: &str| u["items"].as_array().and_then(|a| a.iter().find(|i| i["tag"] == t)).cloned().unwrap_or_else(|| panic!("{t}: {u:#}"));
    let r = item("R-1");
    assert!(r["why"].as_str().is_some_and(|w| w.contains("no plan draws") && w.contains("outside")), "{r:#}");
    assert!(r["outside_ft"].as_f64().is_some_and(|f| f > 14.0 && f < 17.0), "{r:#}");
    assert_eq!((r["row"]["VOLTS"].as_str(), r["sheet"].as_str()), (Some("208"), Some("Z-2")), "{r:#}");
    assert!(item("POWER_BOX-1")["why"].as_str().is_some_and(|w| w.starts_with("set beside R-1")), "{u:#}");
    assert!(item("Q-1")["outside_ft"].is_null(), "{u:#}");
    let asked: Vec<&cadaddy_walk3d::Rfi> = sp.rfis.iter().filter(|r| r.topic == super::super::unplacedequip::TOPIC).collect();
    assert_eq!(asked.len(), 4, "{asked:#?}");
    assert!(asked.iter().any(|q| q.about.contains("R-1") && q.issue.contains("no plan draws") && q.sheets == ["Z-2"]), "{asked:#?}");
    assert!(job.findings.iter().any(|f| f.description.contains("no drawn position")), "{:#?}", job.findings);
    // The check: no equipment element outside its footprint without a drawn place.
    for e in &sp.mep.equipment {
        let c = [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
        let outside = c[0] < -24.0 || c[0] > 984.0 || c[1] < -24.0 || c[1] > 744.0;
        let proposed = e.sources.get("status").is_some_and(|v| v == "proposed") || e.properties.get("STATUS").is_some_and(|v| v == "proposed");
        assert!(!(outside && proposed) || e.sources.contains_key(site), "{} stands outside with no drawn place", e.tag);
    }
    // Run again: nothing more to take out, the RFIs not doubled.
    let mut again = json!({});
    misplaced_step(&mut s, &mut job, &mut again);
    assert!(again.get("unplaced_equipment").is_none(), "{again:#}");
    let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sp.rfis.iter().filter(|r| r.topic == super::super::unplacedequip::TOPIC).count(), 4);
}

/// A made-up one-line (Q6307): the utility's transformer over the service switchboard `MSB-1`,
/// the service feeder's tag `SV1` kept as its symbols' attribute (as a PDF import keeps a
/// symbol's tag), in the feeder schedule too, and a site note's cover. The gear step's service:
/// the transformer outside the building on its pad, its service feeder from the schedule's row.
#[test]
fn the_one_lines_utility_transformer_and_its_service_feeder_go_into_the_model() {
    use super::*;
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    let tag_at = |d: &mut cadaddy_doc::Drawing, v: &str, x: f64, y: f64| {
        let a = Attrib {
            tag: "TAG".into(),
            text: text(v, x, y, 0.1),
            invisible: false,
            constant: false,
            prompt: String::new(),
            props: AttribProps::default(),
            multiline: None,
            modes: AttribModes::default(),
        };
        let ins = Insert {
            block: "PDF-SYM-9".into(),
            insert: Vec3::new(x, y, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![a],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, common(), EntityKind::Insert(ins)).ok();
    };
    let mut e1 = cadaddy_doc::Drawing::default();
    for (v, x, y) in [
        ("UTILITY TRANSFORMER", 10.0, 20.0),
        ("480Y/277V, 3PH SECONDARY", 10.0, 19.85),
        ("MSB-1", 10.0, 18.0),
        ("FEEDER SCHEDULE", 2.0, 8.0),
        ("FEEDER", 1.7, 7.4),
        ("TAG", 1.7, 7.3),
        ("CONDUIT SIZE", 2.3, 7.3),
        ("CONDUCTOR SIZE", 3.4, 7.3),
        ("GROUND", 4.6, 7.3),
        ("F2", 1.7, 7.0),
        ("(1) 2\"C", 2.3, 7.0),
        ("(4) #2", 3.4, 7.0),
        ("#6G", 4.6, 7.0),
        ("(4) 4\"C", 2.3, 6.75),
        ("(4) #500kcmil", 3.4, 6.75),
        ("SEE NOTE", 4.6, 6.75),
    ] {
        e1.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, 0.1))).ok();
    }
    tag_at(&mut e1, "SV1", 1.65, 6.75);
    tag_at(&mut e1, "SV1", 9.4, 18.2);
    let mut e2 = cadaddy_doc::Drawing::default();
    e2.add(&Space::Model, common(), EntityKind::Text(text("SECONDARY CONDUITS MIN. 30\" BELOW GRADE", 0.0, 0.0, 0.1))).ok();
    let pages = vec![("E-001".to_string(), e1), ("E-002".to_string(), e2)];
    let mut types = Vec::new();
    for (number, d) in &pages {
        types.extend(crate::cmd::gearbuild::feeder_types(&cadaddy_mepfix::sheet_facts::texts_with_tags(d), number));
    }
    assert!(types.iter().any(|t| t.tag == "SV1" && t.conduits == 4), "the schedule row whose tag is an attribute: {types:?}");
    let mut sp = cadaddy_walk3d::BuildingSpec::from_json(
        &json!({
            "units_per_foot": 12.0,
            "levels": [{"name": "First", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 10, "region": [0, 0, 1200, 600]}],
            "mep": {"equipment": [{"tag": "MSB-1", "kind": "switchboard", "level": "First", "min": [40, 280], "max": [70, 320], "bottom_ft": 0, "height_ft": 7.5,
                "properties": {"BUS AMPS": "800A", "VOLTS/PHASE": "480Y/277V, 3PH, 4W"}}]}
        })
        .to_string(),
    )
    .expect("spec");
    let p = utility_service(&mut sp, &pages, &types).expect("placed");
    let x = sp.mep.equipment.iter().find(|e| e.kind == "transformer").expect("transformer in the model");
    assert!(crate::cmd::utilityxfmr::is_site(x) && x.level == "First");
    // West of the slab (the switchboard is by the west edge), outside it.
    assert!(x.max[0] < 0.0, "{:?}", x.max);
    // 800 A at 480 V three-phase = 665 kVA: 750 kVA.
    assert!(x.properties.get("KVA").is_some_and(|v| v.starts_with("750 kVA")), "{:?}", x.properties.get("KVA"));
    assert!(x.properties.get(crate::cmd::utilityxfmr::COVER_PROPERTY).is_some_and(|v| v.starts_with("30 in") && v.contains("E-002")));
    assert!(sp.concrete.pads.iter().any(|d| d.equipment == x.tag && d.required == Some(true)));
    let f = sp.mep.feeders.iter().find(|f| f.to == "MSB-1").expect("service feeder");
    assert_eq!((f.tag.as_str(), f.from.as_str(), f.conduits, f.conduit_in, f.size.as_str()), ("SV1", x.tag.as_str(), 4, 4.0, "500 kcmil"));
    assert!(p.no_feeder.is_none());
    // The service gear is still the switchboard (the transformer feeds it).
    assert_eq!(crate::cmd::ugplan::service_gear(&sp, "First").map(|g| g.tag.as_str()), Some("MSB-1"));
    // A set with no one-line naming one: nothing is made.
    let mut bare = sp.clone();
    bare.mep.equipment.retain(|e| !crate::cmd::utilityxfmr::is_site(e));
    let none: Vec<(String, cadaddy_doc::Drawing)> = vec![("E-009".into(), cadaddy_doc::Drawing::default())];
    assert!(matches!(utility_service(&mut bare, &none, &types), Err(None)));
}
