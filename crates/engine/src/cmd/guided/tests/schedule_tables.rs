use super::*;

/// Q6703: a raster in the sheet's title-block strip (the seal, a logo; upright or turned) is
/// never a schedule's picture; one over the drawing area may be (a schedule pasted as an image,
/// sliced into strips).
#[test]
fn a_seal_in_the_title_strip_is_no_schedule_picture() {
    use cadaddy_geom::{Bounds2, Vec2, Vec3};
    let sheet = Bounds2::new(Vec2::new(0.0, 0.0), Vec2::new(36.0, 24.0));
    let image = |at: (f64, f64), u: (f64, f64), v: (f64, f64), px: (f64, f64)| cadaddy_doc::Image {
        insert: Vec3::new(at.0, at.1, 0.0),
        u: Vec3::new(u.0, u.1, 0.0),
        v: Vec3::new(v.0, v.1, 0.0),
        size: Vec2::new(px.0, px.1),
        ..Default::default()
    };
    // A seal 2 in square in the right strip, upright and turned a quarter (its u up the sheet).
    assert!(super::in_title_strip(&image((33.0, 14.0), (0.004, 0.0), (0.0, 0.004), (500.0, 500.0)), &sheet));
    assert!(super::in_title_strip(&image((35.1, 14.8), (0.0, 0.0038), (-0.0038, 0.0), (541.0, 544.0)), &sheet));
    // A logo along the bottom edge.
    assert!(super::in_title_strip(&image((20.0, 0.5), (0.0025, 0.0), (0.0, 0.0025), (800.0, 300.0)), &sheet));
    // A strip of a schedule pasted over the drawing area, turned: not the title block's.
    assert!(!super::in_title_strip(&image((13.7, 7.5), (0.0, 0.0033), (-0.0033, 0.0), (4587.0, 394.0)), &sheet));
    // Reaching out of the strip: not wholly the title block's.
    assert!(!super::in_title_strip(&image((25.0, 10.0), (0.004, 0.0), (0.0, 0.004), (2500.0, 500.0)), &sheet));
    // Hostile numbers: no.
    assert!(!super::in_title_strip(&image((f64::NAN, 1.0), (0.004, 0.0), (0.0, 0.004), (10.0, 10.0)), &sheet));
}

#[test]
fn no_panel_schedule_read_is_a_finding_and_gear_read_says_where_it_looked() {
    use super::*;
    let mut s = Session::new();
    s.open_drawing(cadaddy_doc::Drawing::default(), "Sample Building", None);
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "E-501", "discipline": "E", "type": "schedule", "title": "PANEL SCHEDULES", "file": "sample.pdf", "page": 9},
        {"number": "A-101", "discipline": "A", "type": "plan", "title": "FLOOR PLAN", "file": "sample.pdf", "page": 1}
    ]}));
    save_job(&mut s, &job).unwrap();
    // gear.read reads the job's sheets: what it found and where it looked, never an unwired
    // path reported as "0 tables".
    let g = s.execute("gear.read", &json!({})).unwrap();
    assert_eq!((g["tables_found"].as_u64(), g["source"].as_str()), (Some(0), Some("the job's sheets")), "{g}");
    assert!(!g.to_string().contains("integration pending"), "{g}");
    assert!(g["warnings"][0].as_str().is_some_and(|w| w.contains("none read")), "{g}");
    // No schedule read while devices name circuits: a job finding.
    let mut result = json!({});
    no_panel_schedules(&mut job, &[], &mut result);
    assert!(job.findings.is_empty(), "nothing electrical: no finding");
    job.devices.push(super::super::readers::ReadDevice { tag: "a".into(), circuit: "L1-3".into(), ..Default::default() });
    no_panel_schedules(&mut job, &[], &mut result);
    let f = job.findings.iter().find(|f| f.description.starts_with("No panel schedule read")).unwrap_or_else(|| panic!("{:#?}", job.findings));
    assert!(f.description.contains("1 devices name a circuit"), "{}", f.description);
    assert_eq!(result["panel_schedules_missing"]["devices_on_circuits"], 1, "{result}");
}

/// fix-lum-fixture-schedule-not-read: a made-up set whose luminaire types are given only by
/// a fixture schedule printed on the architectural floor plan (A-1): drawn with row rules
/// but no border lines, its column of marks headed FIXTURE, its last row with no rule under
/// it, its title centred far right of the marks, a wall of the plan crossing its header's
/// height, and a note naming emergency variants of two types. The electrical plan (E-1) tags its fixtures with the schedule's marks: they
/// are luminaires of those types with the schedule row their source, not questions; a mark
/// listed nowhere is still asked about; and the model's fixture schedule is read off A-1.
#[test]
fn a_fixture_schedule_on_another_trades_sheet_types_the_plans_luminaires() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "A-1", "discipline": "A", "sheet_type": "plan", "level": "1"},
        {"number": "E-1", "discipline": "E", "sheet_type": "plan", "level": "1"}
    ]}));
    job.sheets_loaded = true;
    let schedule: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHT FIXTURE SCHEDULE", 2250.0, 800.0, 8.0),
        ("FIXTURE", 2005.0, 780.0, 5.0),
        ("DESCRIPTION", 2045.0, 780.0, 5.0),
        ("MANUFACTURER", 2125.0, 780.0, 5.0),
        ("REMARKS", 2205.0, 780.0, 5.0),
        ("A", 2005.0, 765.0, 4.0),
        ("2X4 LED TROFFER", 2045.0, 765.0, 4.0),
        ("MAKER ONE", 2125.0, 765.0, 4.0),
        ("B", 2005.0, 753.0, 4.0),
        ("LED DOWNLIGHT", 2045.0, 753.0, 4.0),
        ("WET LOCATION", 2205.0, 753.0, 4.0),
        ("C", 2005.0, 741.0, 4.0),
        ("WALL PACK", 2045.0, 741.0, 4.0),
        ("NOTES:", 2002.0, 728.0, 3.0),
        ("1. FIXTURES AE AND BE ARE ON EMERGENCY BATTERY BACKUP", 2002.0, 723.0, 3.0),
        ("2. ALL FIXTURES TO BE LED", 2002.0, 718.0, 3.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    // The schedule's sample symbol, drawn in its first row's mark cell.
    add_sheet(&mut s, &schedule, &[("A", 2030.0, 765.0)]);
    let line = |a: (f64, f64), b: (f64, f64)| cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) };
    let mut lines = vec![line((1900.0, 0.0), (1900.0, 1000.0)), line((1500.0, 700.0), (2600.0, 700.0))]; // the plan's walls
    lines.extend([790.0, 772.0, 760.0, 748.0].map(|y| line((2000.0, y), (2600.0, y))));
    for x in [2040.0, 2120.0, 2200.0] {
        // A column line drawn a piece per row.
        lines.extend([(790.0, 772.0), (772.0, 760.0), (760.0, 748.0), (748.0, 736.0)].map(|(a, b)| line((x, a), (x, b))));
    }
    if let Ok(d) = s.doc_mut() {
        for l in lines {
            d.add(&Space::Model, Common::default(), EntityKind::Line(l)).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "A-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 3000.0, 1000.0], ..region("A-1", "1", "A", "plan", 0.0) });
    let lo = hi;
    let mut marks: Vec<(&str, f64, f64)> = (0..4).map(|i| ("A", 3100.0 + 40.0 * f64::from(i), 300.0)).collect();
    marks.extend((0..3).map(|i| ("BE", 3100.0 + 40.0 * f64::from(i), 200.0)));
    marks.extend((0..4).map(|i| ("ZZ", 3100.0 + 40.0 * f64::from(i), 100.0))); // listed nowhere
    add_sheet(&mut s, &[("ELECTRICAL PLAN", 3500.0, 900.0, 8.0)], &marks);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [3000.0, 0.0, 6000.0, 1000.0], ..region("E-1", "1", "E", "plan", 3000.0) });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let dt = &r["device_types"];
    assert_eq!(dt["legend_types"], json!(["A", "AE", "B", "BE", "C"]), "{dt:#}");
    assert_eq!(dt["legend_samples"], json!(1), "{dt:#}");
    assert_eq!(r["devices"]["by_type"], json!({"A": 4, "BE": 3}), "{r:#}");
    let on_e: Vec<_> = job.devices.iter().filter(|d| d.sheet == "E-1").collect();
    assert!(on_e.iter().all(|d| d.kind == "luminaire".into() && d.ifc_class == "IfcLightFixture"), "{on_e:?}");
    let a = on_e.iter().find(|d| d.tag == "A").unwrap_or_else(|| panic!("{on_e:?}"));
    assert_eq!(a.kind_source, "A-1 LIGHT FIXTURE SCHEDULE: A 2X4 LED TROFFER MAKER ONE");
    let be = on_e.iter().find(|d| d.tag == "BE").unwrap_or_else(|| panic!("{on_e:?}"));
    assert!(be.kind_source.contains("LED DOWNLIGHT") && be.kind_source.contains("EMERGENCY"), "{be:?}");
    // The mark listed nowhere is still a question; the schedule's marks are not.
    let unk = r["devices"]["unknowns"].as_array().cloned().unwrap_or_default();
    assert_eq!(unk.iter().map(|u| u["tag"].clone()).collect::<Vec<_>>(), vec![json!("ZZ")], "{unk:?}");
    // The model's fixture schedule: read off the architectural sheet, its variants beside.
    let (pages, electrical) = s.doc().map(|d| fixture_schedule_pages(d, &job)).unwrap_or_else(|e| panic!("{e}"));
    let (types, _) = fixture_schedule(&pages, &|n| electrical.contains(n), &BTreeSet::new());
    let tags: Vec<&str> = types.iter().map(|t| t.tag.as_str()).collect();
    assert_eq!(tags, ["A", "B", "C", "AE", "BE"], "{types:#?}");
    let b = types.iter().find(|t| t.tag == "BE").unwrap_or_else(|| panic!("{types:#?}"));
    assert_eq!((b.description.as_str(), b.source.as_str()), ("LED DOWNLIGHT", "A-1 LIGHT FIXTURE SCHEDULE"));
    assert!(b.notes.starts_with("WET LOCATION; 1. FIXTURES AE AND BE"), "{b:?}");
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("cadaddy-{}", job.id)));
}

/// fix-fixture-schedule-wrong-table: a set's LIGHT FIXTURE SCHEDULE (MARK | MANUFACTURER |
/// MODEL | VOLTAGE | REF. NOTE | MOUNTING | WATTS | LAMP TYPE | REMARKS, marks with a trailing
/// letter among them) is the source of its types. A lighting calculation's own luminaire table
/// (on a photometric plan beside its statistics, or headed with a light loss factor) adds none,
/// even when its page comes first and one of its labels is a scheduled type; a calculation
/// table on its own still types the set, its source saying what it is; and a designer's LIGHT
/// FIXTURE SCHEDULE printed on a calculation's sheet is still the schedule.
#[test]
fn a_lighting_calculations_luminaire_table_adds_no_types_to_the_sets_schedule() {
    let schedule: [(&str, &str, &[&str]); 9] = [
        ("", "MARK", &["A", "AE", "B", "F2", "F2E"]),
        ("", "MANUFACTURER", &["MAKER ONE", "MAKER ONE", "MAKER TWO", "MAKER TWO", "MAKER TWO"]),
        ("", "MODEL", &["DL6-LED", "DL6-LED-EM", "SC-20", "PL-40", "PL-40-EM"]),
        ("", "VOLTAGE", &["120", "120", "MVOLT", "277", "277"]),
        ("", "REF. NOTE", &["1", "1,2", "", "3", "2,3"]),
        ("", "MOUNTING", &["RECESSED", "RECESSED", "WALL", "POLE", "POLE"]),
        ("", "WATTS", &["12", "12", "20", "40", "40"]),
        ("", "LAMP TYPE", &["LED", "LED", "LED", "LED", "LED"]),
        ("", "REMARKS", &["", "BATTERY PACK", "", "", "BATTERY PACK"]),
    ];
    // The calculation's table on its photometric plan, its headings an ordinary schedule's:
    // its labels (P1, WP) are the calculation's names, and its `A` is the program's row, not
    // the schedule's.
    let calc: [(&str, &str, &[&str]); 4] = [
        ("", "LABEL", &["P1", "WP", "A"]),
        ("", "QTY", &["3", "6", "4"]),
        ("", "DESCRIPTION", &["POLE HEAD TYPE 4", "WALL PACK", "DOWNLIGHT"]),
        ("", "WATTS", &["40", "20", "12"]),
    ];
    let headed_llf: [(&str, &str, &[&str]); 4] = [
        ("", "SYMBOL", &["Q9", "Q9E"]),
        ("", "QTY", &["2", "1"]),
        ("", "LLF", &["0.900", "0.900"]),
        ("", "DESCRIPTION", &["CANOPY LIGHT", "CANOPY LIGHT EM"]),
    ];
    let stats = [("CALCULATION SUMMARY", 30.0, 10.0), ("Avg / Min", 30.0, 9.5), ("Max/Min", 32.0, 9.5)];
    let photometric = || ("E-3".to_string(), schedule_page("LUMINAIRE SCHEDULE", &calc, &stats));
    let llf = || ("E-4".to_string(), schedule_page("LUMINAIRE SCHEDULE", &headed_llf, &[]));
    let designed = || ("E-6".to_string(), schedule_page("LIGHT FIXTURE SCHEDULE", &schedule, &[]));
    let tags = |types: &[cadaddy_walk3d::FixtureType]| types.iter().map(|t| t.tag.clone()).collect::<Vec<_>>();
    let none = BTreeSet::new();
    let (types, _) = fixture_schedule(&[photometric(), llf(), designed()], &|_| true, &none);
    assert_eq!(tags(&types), ["A", "AE", "B", "F2", "F2E"], "{types:#?}");
    let a = types.iter().find(|t| t.tag == "A").unwrap_or_else(|| panic!("{types:#?}"));
    assert_eq!((a.manufacturer.as_str(), a.source.as_str()), ("MAKER ONE", "E-6 LIGHT FIXTURE SCHEDULE"));
    let f2e = types.iter().find(|t| t.tag == "F2E").unwrap_or_else(|| panic!("{types:#?}"));
    assert_eq!((f2e.model.as_str(), f2e.notes.as_str()), ("PL-40-EM", "BATTERY PACK"));
    // A calculation's tables alone: their rows, said to be a calculation's.
    let (types, _) = fixture_schedule(&[photometric(), llf()], &|_| true, &none);
    assert_eq!(tags(&types), ["P1", "WP", "A", "Q9", "Q9E"], "{types:#?}");
    assert!(types.iter().all(|t| t.source.ends_with("LUMINAIRE SCHEDULE (lighting calculation table)")), "{types:#?}");
    // The designer's schedule printed on the calculation's sheet is still the schedule.
    let on_calc = ("E-3".to_string(), schedule_page("LIGHT FIXTURE SCHEDULE", &schedule, &stats));
    let (types, _) = fixture_schedule(&[on_calc, llf()], &|_| true, &none);
    assert_eq!(tags(&types), ["A", "AE", "B", "F2", "F2E"], "{types:#?}");
}

/// Q6787: a photometric plan's luminaire table with an arrangement, a mounting height and a
/// pole column, beside the set's LIGHT FIXTURE SCHEDULE: its labels add no fixture types, but
/// they are the site's pole lights (heads, angle, height above grade, pole and base from the
/// plan's note), read by the same step.
#[test]
fn a_photometric_tables_arrangement_gives_the_sites_pole_lights_not_types() {
    let schedule: [(&str, &str, &[&str]); 4] = [
        ("", "MARK", &["A", "B"]),
        ("", "MANUFACTURER", &["MAKER ONE", "MAKER TWO"]),
        ("", "MODEL", &["DL6-LED", "SC-20"]),
        ("", "MOUNTING", &["RECESSED", "WALL"]),
    ];
    let calc: [(&str, &str, &[&str]); 7] = [
        ("", "QTY", &["3", "1"]),
        ("", "LABEL", &["SA 2@180", "SA"]),
        ("", "ARRANGEMENT", &["BACK-BACK", "SINGLE"]),
        ("", "DESCRIPTION", &["AREA LIGHT TYPE 4", "AREA LIGHT TYPE 4"]),
        ("", "LUM. WATTS", &["110", "110"]),
        ("", "MTG HEIGHT", &["22", "22"]),
        ("", "POLE TYPE", &["SQ-20", "SQ-20"]),
    ];
    let stats = [("CALCULATION SUMMARY", 30.0, 10.0), ("Avg / Min", 30.0, 9.5), ("(20' Pole + 2' Base)", 30.0, 12.0)];
    let pages = [
        ("E-7".to_string(), schedule_page("LUMINAIRE SCHEDULE", &calc, &stats)),
        ("E-2".to_string(), schedule_page("LIGHT FIXTURE SCHEDULE", &schedule, &[])),
    ];
    let (types, _, poles) = fixture_and_pole_schedules(&pages, &|_| true, &BTreeSet::new());
    assert_eq!(types.iter().map(|t| t.tag.as_str()).collect::<Vec<_>>(), ["A", "B"], "{types:#?}");
    let got: Vec<(&str, u32, Option<f64>, Option<f64>, Option<f64>, Option<f64>)> =
        poles.iter().map(|p| (p.label.as_str(), p.heads, p.spread_deg, p.mounting_height_ft, p.pole_ft, p.base_ft)).collect();
    assert_eq!(
        got,
        [("SA 2@180", 2, Some(180.0), Some(22.0), Some(20.0), Some(2.0)), ("SA", 1, None, Some(22.0), Some(20.0), Some(2.0))],
        "{poles:#?}"
    );
    assert!(poles.iter().all(|p| p.source == "E-7 LUMINAIRE SCHEDULE" && p.watts == Some(110.0)), "{poles:#?}");
}

/// fix-lum-schedule-type-column-wrong: the set's luminaire schedule is only on a sheet the
/// job's drawing doesn't hold (its electrical schedules sheet, read again off its file), headed
/// TYPE | QTY | DESCRIPTION | MANUFACTURER | LAMPS (TYPE | COLOR) | VOLTAGE with voltages MVOLT,
/// 120 and UNV. Its marks are the first TYPE column's, never the voltages; the electrical
/// plan's tags of those marks are luminaires of their rows with that sheet as their source,
/// not questions; a mark it doesn't list is still asked about. The rows the devices stage
/// keeps read back the same (the census again, for the marks' fates).
#[test]
fn a_schedule_on_a_sheet_not_loaded_types_the_plans_luminaires_by_its_first_type_column() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "E-1", "discipline": "E", "sheet_type": "plan", "level": "1"},
        {"number": "X-602", "discipline": "E", "sheet_type": "schedule"}
    ]}));
    job.sheets_loaded = true;
    let lo = s.doc().map_or(0, |d| d.handseed);
    let mut marks: Vec<(&str, f64, f64)> = (0..4).map(|i| ("A", 100.0 + 40.0 * f64::from(i), 300.0)).collect();
    marks.extend((0..3).map(|i| ("B", 100.0 + 40.0 * f64::from(i), 200.0)));
    marks.extend((0..4).map(|i| ("ZZ", 100.0 + 40.0 * f64::from(i), 100.0))); // listed nowhere
    // A mark every set uses for a switch, scheduled here as a strip light.
    marks.extend((0..2).map(|i| ("S", 300.0 + 40.0 * f64::from(i), 400.0)));
    // The plan's own symbol legend lists its junction box and time clock only.
    let legend = [
        ("ELECTRICAL PLAN", 500.0, 900.0, 8.0),
        ("SYMBOL LEGEND", 700.0, 800.0, 8.0),
        ("SYMBOL", 700.0, 785.0, 5.0),
        ("DESCRIPTION", 730.0, 785.0, 5.0),
        ("J", 700.0, 772.0, 5.0),
        ("JUNCTION BOX", 730.0, 772.0, 5.0),
        ("TC", 700.0, 760.0, 5.0),
        ("TIME CLOCK", 730.0, 760.0, 5.0),
    ];
    add_sheet(&mut s, &legend, &marks);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("E-1", "1", "E", "plan", 0.0) });
    // Before: no legend lists A or B, so both are questions.
    let before = device_census(&s, &job, &[], &[]);
    assert!(
        before.unlisted.contains_key("A") && before.unlisted.contains_key("B"),
        "{:?} {:?} {:?}",
        before.unlisted.keys(),
        before.by_type,
        before.legend_types
    );
    // The schedules sheet as the job reads it off its file: a page of its own.
    let cols: [(&str, &str, &[&str]); 7] = [
        ("", "TYPE", &["A", "B", "S"]),
        ("", "QTY", &["4", "2", "2"]),
        ("", "DESCRIPTION", &["RECESSED DOWNLIGHT", "SCONCE", "LINEAR STRIP"]),
        ("", "MANUFACTURER", &["MAKER ONE", "MAKER TWO", "MAKER ONE"]),
        ("LAMPS", "TYPE", &["LED", "LED", "LED"]),
        ("LAMPS", "COLOR", &["3000K", "-", "4000K"]),
        ("", "VOLTAGE", &["MVOLT", "120", "UNV"]),
    ];
    let (texts, segs) = super::super::lightsched::drawn_schedule(0.2, &cols);
    let mut page = cadaddy_doc::Drawing::new_imperial();
    for t in &texts {
        page.add(&Space::Model, Common::default(), EntityKind::Text(text(&t.value, t.at.x, t.at.y, t.height))).ok();
    }
    for (a, b) in &segs {
        let l = cadaddy_doc::Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) };
        page.add(&Space::Model, Common::default(), EntityKind::Line(l)).ok();
    }
    let tags: BTreeSet<String> = ["A", "B", "ZZ"].iter().map(|t| t.to_string()).collect();
    let legends = schedule_legends_on(&[("X-602".to_string(), page, true)], &tags);
    let types: Vec<&String> = legends.iter().flat_map(|(_, l)| l.types.iter()).collect();
    assert_eq!(types, ["A", "B", "S"], "{legends:#?}");
    assert!(legends.iter().all(|(n, l)| n == "X-602" && l.regions.is_empty()), "another page's extents: {legends:?}");
    let census = device_census(&s, &job, &[], &legends);
    let of = |tag: &str| census.placed.iter().filter(|d| d.tag == tag).collect::<Vec<_>>();
    assert!(before.placed.iter().filter(|d| d.tag == "S").all(|d| d.kind != "luminaire".into()), "S: a switch by its mark alone");
    assert_eq!((of("A").len(), of("B").len(), of("S").len()), (4, 3, 2), "{:?}", census.placed);
    assert!(
        of("A").iter().chain(of("B").iter()).chain(of("S").iter()).all(|d| d.kind == "luminaire".into() && d.ifc_class == "IfcLightFixture"),
        "{:?}",
        census.placed
    );
    assert!(of("S").iter().all(|d| d.kind_source.starts_with("X-602 LIGHTING FIXTURE SCHEDULE: S LINEAR STRIP")), "{:?}", of("S"));
    let a = of("A");
    assert!(a.first().is_some_and(|d| d.kind_source.starts_with("X-602 LIGHTING FIXTURE SCHEDULE: A RECESSED DOWNLIGHT")), "{a:?}");
    assert_eq!(census.unlisted.keys().collect::<Vec<_>>(), ["ZZ"], "the mark listed nowhere is still a question");
    // Kept in the stage's result and read back: the same legends.
    assert_eq!(schedule_legends_from(Some(&schedule_legends_json(&legends))), legends);
}

/// Q6638: the set's legend sheet, no plan the job loads, still speaks for the plans: its
/// device schedule's rows of the marks the plans print are read off its page; the rows of
/// marks no plan prints are not.
#[test]
fn a_legend_sheets_device_schedule_speaks_for_the_plans_it_is_not_one_of() {
    let mut page = cadaddy_doc::Drawing::new_imperial();
    let rows = [
        ("DEVICE SCHEDULE", 100.0, 500.0, 8.0),
        ("MARK", 100.0, 485.0, 5.0),
        ("DESCRIPTION", 130.0, 485.0, 5.0),
        ("OS1", 100.0, 472.0, 5.0),
        ("CEILING OCCUPANCY SENSOR, DUAL TECHNOLOGY", 130.0, 472.0, 5.0),
        ("VS1", 100.0, 460.0, 5.0),
        ("WALL VACANCY SENSOR SWITCH", 130.0, 460.0, 5.0),
        ("XQ", 100.0, 448.0, 5.0),
        ("SAMPLE DEVICE NO PLAN PRINTS", 130.0, 448.0, 5.0),
    ];
    for (v, x, y, h) in rows {
        page.add(&Space::Model, Common::default(), EntityKind::Text(text(v, x, y, h))).ok();
    }
    let tags: BTreeSet<String> = ["OS1", "VS1", "ZZ"].iter().map(|t| t.to_string()).collect();
    let legends = schedule_legends_on(&[("X-005".to_string(), page, false)], &tags);
    let types: Vec<&String> = legends.iter().flat_map(|(_, l)| l.types.iter()).collect();
    assert_eq!(types, ["OS1", "VS1"], "{legends:#?}");
    let (sheet, l) = legends.first().expect("the legend sheet's rows");
    assert_eq!(sheet, "X-005");
    assert!(l.regions.is_empty(), "another page's extents");
    assert!(l.rows.get("OS1").is_some_and(|r| r.description.contains("OCCUPANCY SENSOR")), "{l:?}");
    assert!(!l.rows.contains_key("XQ"), "a row no plan prints: {l:?}");
}

/// Q6165: what a mark resolves to. A row's description (`legend_kind`), else its table (a
/// light fixture schedule's type is a luminaire, not on a plumbing sheet; an equipment
/// schedule's an equipment connection); a mechanical equipment tag is its equipment's
/// connection, numbered by the number printed under it; nothing: the text printed round it,
/// for the question.
#[test]
fn a_mark_resolves_to_its_rows_kind_its_equipment_or_a_question() {
    use cadaddy_mepfix::device_types::LegendRow;
    use cadaddy_mepfix::sheet_facts::TextItem;
    let row = |table: &str, description: &str| LegendRow { table: table.into(), description: description.into() };
    assert_eq!(row_kind(&row("SYMBOL LEGEND", "DUPLEX RECEPTACLE"), false), Some(("receptacle", "IfcOutlet")));
    assert_eq!(row_kind(&row("LIGHT FIXTURE SCHEDULE", "2X2 FLAT PANEL 120V"), false), Some(("luminaire", "IfcLightFixture")));
    assert_eq!(
        row_kind(&row("FIXTURE SCHEDULE", "WALL HUNG LAVATORY"), true),
        Some(("plumbing fixture", "IfcSanitaryTerminal")),
        "a plumbing sheet's"
    );
    assert_eq!(
        row_kind(&row("CASEWORK AND PLUMBING FIXTURE SCHEDULE", "WATER CLOSET 22 40 00"), false),
        Some(("plumbing fixture", "IfcSanitaryTerminal"))
    );
    assert_eq!(row_kind(&row("LEGEND", "6\" LED DOWNLIGHT"), false), Some(("luminaire", "IfcLightFixture")));
    assert_eq!(row_kind(&row("MECHANICAL EQUIPMENT SCHEDULE", "SPLIT SYSTEM 3 TON"), false), Some(("equipment connection", "")));
    assert_eq!(row_kind(&row("LEGEND", "CONDUIT"), false), None);

    let t = |v: &str, x: f64, y: f64| TextItem { value: v.into(), at: cadaddy_geom::Vec2::new(x, y), height: 2.0, rotation: 0.0 };
    let texts = [t("HP", 100.0, 100.0), t("3", 100.0, 96.0), t("E-12,14", 110.0, 100.0), t("7", 300.0, 300.0), t("SAMPLE NOTE", 104.0, 104.0)];
    let at = Some((cadaddy_geom::Vec2::new(100.0, 100.0), 2.0));
    assert_eq!(equipment_of("HP", &texts, at).as_deref(), Some("HP-3"));
    assert_eq!(equipment_of("AHU2", &texts, at).as_deref(), Some("AHU-2"));
    assert_eq!(equipment_of("HP", &texts, Some((cadaddy_geom::Vec2::new(500.0, 500.0), 2.0))).as_deref(), Some("HP"), "no number by it");
    assert_eq!(equipment_of("C", &texts, at), None);

    let mut dv = super::super::readers::ReadDevice { tag: "HP".into(), sheet: "QE-5".into(), at: [100.0, 100.0], ..Default::default() };
    resolve_mark(&mut dv, None, false, &texts, at);
    assert_eq!(
        (dv.kind.as_str(), dv.equipment.as_str(), dv.kind_source.as_str()),
        ("equipment connection", "HP-3", "QE-5 mechanical equipment tag HP-3")
    );
    let mut dv = super::super::readers::ReadDevice { tag: "C".into(), sheet: "QE-5".into(), at: [100.0, 100.0], ..Default::default() };
    let r = row("LIGHTING FIXTURE SCHEDULE", "LINEAR LED 4FT");
    resolve_mark(&mut dv, Some(("QE-1", &r)), false, &texts, at);
    assert_eq!((dv.kind.as_str(), dv.kind_source.as_str()), ("luminaire", "QE-1 LIGHTING FIXTURE SCHEDULE: C LINEAR LED 4FT"));
    assert!(!unresolved_mark(&dv));
    let mut dv = super::super::readers::ReadDevice { tag: "QZ".into(), sheet: "QE-5".into(), at: [100.0, 100.0], ..Default::default() };
    resolve_mark(&mut dv, None, false, &texts, at);
    assert!(unresolved_mark(&dv) && dv.kind.is_empty(), "{dv:?}");
    assert_eq!(dv.near, "HP | 3 | SAMPLE NOTE | E-12,14", "nearest first, the far 7 left out");
    let report = designation_report(&[dv]);
    assert_eq!(report, vec!["QZ: UNRESOLVED from QE-5, 1".to_string()]);
}

/// A power plan's keynote markers (Q6672): the `2` over the `AC` tag is keynote 2's marker,
/// the note naming a receptacle; the `1` right under the tag is the air curtain's number, no
/// marker of note 1.
#[test]
fn a_power_plans_keynote_markers_leave_an_equipment_number_alone() {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let ti = |v: &str, x: f64, y: f64, h: f64| TextItem { value: v.into(), at: cadaddy_geom::Vec2::new(x, y), height: h, rotation: 0.0 };
    let texts = vec![
        ti("1", 100.3, 296.2, 2.0),
        ti("2", 100.0, 307.0, 2.0),
        ti("P1-7", 106.0, 300.0, 2.0),
        ti("ELECTRICAL KEY NOTES", 900.0, 600.0, 4.0),
        ti("1", 884.0, 590.0, 2.0),
        ti("RUN 3/4 INCH CONDUIT TO ACCESSIBLE JUNCTION BOX", 891.6, 590.0, 2.0),
        ti("2", 884.0, 581.0, 2.0),
        ti("AIR CURTAIN RECEPTACLE COORDINATE MAGNETIC SWITCH", 891.6, 581.0, 2.0),
    ];
    let tags = vec![ti("AC", 100.0, 300.0, 2.0)];
    let d = cadaddy_doc::Drawing::default();
    let lists = super::super::keynotes::any_lists(&texts);
    let got = sheet_keynotes(&d, "E-1", &[], &texts, &tags);
    let found: Vec<(String, Option<&str>)> = got.iter().map(|k| (k.number.clone(), k.kind.map(|x| x.0))).collect();
    assert_eq!(found, vec![("2".to_string(), Some("receptacle"))], "{got:?} lists {lists:?}");
    // The symbol drawn round its middle, 3 across: the marker 2.5 heights off its edge.
    let near = keyed_note(
        &got,
        cadaddy_geom::Vec2::new(100.0, 300.0),
        Some([97.0, 297.0, 103.0, 303.0]),
        Some((cadaddy_geom::Vec2::new(100.0, 300.0), 2.0)),
    );
    assert!(near.is_some_and(|k| k.cite.starts_with("E-1 keynote 2: AIR CURTAIN")), "{near:?}");
    // A marker in the middle of the room, 5 heights off the symbol's drawing: the room's note.
    let room = keyed_note(&got, cadaddy_geom::Vec2::new(100.0, 296.0), Some([99.0, 295.0, 101.0, 297.0]), None);
    assert!(room.is_none(), "{room:?}");
    // By the edge of a symbol 5 heights across, 4.5 heights from its middle: still its note.
    let edge = keyed_note(&got, cadaddy_geom::Vec2::new(100.0, 299.0), Some([95.0, 294.0, 105.0, 304.0]), None);
    // A block the import drew round a room's fixtures (24 heights across): its middle counts.
    let block = keyed_note(&got, cadaddy_geom::Vec2::new(100.0, 290.0), Some([76.0, 266.0, 124.0, 314.0]), None);
    assert!(block.is_none(), "{block:?}");
    assert!(edge.is_some_and(|k| k.number == "2"), "{edge:?}");
}

/// The device a keynote names first, by the legend rows' words (rules data); a note naming
/// none names none. A note naming an exhaust fan names equipment another trade provides: the
/// mark by it is the fan's connection; a receptacle is a device of its own.
#[test]
fn a_keynote_names_its_first_device() {
    let fan = keynote_kind("EXHAUST FAN TIED TO HOOD CONTROLS CONNECTED BY ELECTRICAL CONTRACTOR.");
    assert_eq!(fan.map(|k| k.0), Some("exhaust_fan"));
    assert!(served_equipment_kind("exhaust_fan") && !served_equipment_kind("receptacle") && !served_equipment_kind("switch"));
    assert_eq!(keynote_kind("AIR CURTAIN RECEPTACLE COORDINATE MAGNETIC SWITCH INSTALLATION").map(|k| k.0), Some("receptacle"));
    assert_eq!(keynote_kind("RUN 3/4 INCH CONDUIT TO ACCESSIBLE JUNCTION BOX WITH PULL STRING").map(|k| k.0), Some("junction_box"));
    assert_eq!(keynote_kind("COORDINATE OUTLET TO BE MOUNTED IN TOP OF CABINET."), None);
    // Past its first sentence a note names nothing more.
    assert_eq!(keynote_kind("VERIFY LOCATION WITH OWNER. PROVIDE RECEPTACLE"), None);
    assert_eq!(keynote_kind(""), None);
}

/// Q6711: a window schedule sheet the job's drawing doesn't hold (it is no plan) is read
/// again, before the set's other architectural schedule sheets, and its window table's rows
/// come back as a schedule the build types the windows from; a plan, a loaded sheet or
/// another trade's schedule sheet is not read for window types.
#[test]
fn a_window_schedule_sheet_the_drawing_lacks_gives_the_window_types() {
    let loaded: BTreeSet<String> = ["QA-101".to_string(), "QA-103".to_string()].into();
    // QA-103: a loaded floor plan sheet that prints a window schedule's title (Q6910).
    let heads: BTreeSet<String> = ["QA-103".to_string()].into();
    let rank = |n: &str, disc: &str, kind: &str, title: &str| window_type_sheet_rank(&loaded, &heads, n, disc, kind, title);
    assert_eq!(rank("QA-601", "a", "schedule", "WINDOW SCHEDULE"), Some(0));
    assert_eq!(rank("QA-602", "a", "elevation", "STOREFRONT ELEVATIONS"), Some(0));
    assert_eq!(rank("QA-603", "a", "schedule", "SCHEDULES"), Some(1));
    assert_eq!(rank("QA-101", "a", "schedule", "WINDOW SCHEDULE"), None);
    assert_eq!(rank("QA-102", "a", "plan", "WINDOW PLAN"), None);
    assert_eq!(rank("QM-601", "m", "schedule", "SCHEDULES"), None);
    assert_eq!(rank("QA-103", "a", "plan", "FLOOR PLAN / SCHEDULES"), Some(0));
    let mut d = cadaddy_doc::Drawing::default();
    let mut put = |v: &str, x: f64, y: f64| {
        let t = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(x, y, 0.0),
            align_pt: None,
            height: 0.1,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::default(),
            valign: cadaddy_doc::VAlign::default(),
        };
        d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Text(t)).ok();
    };
    put("WINDOW SCHEDULE", 21.5, 19.0);
    for (v, x) in [("MARK", 21.0), ("WIDTH", 22.0), ("HEIGHT", 23.0), ("SILL", 24.0)] {
        put(v, x, 18.3);
    }
    for (i, row) in
        [["W5", "4'-0\"", "5'-0\"", "3'-0\""], ["W6", "6'-0\"", "3'-0\"", "4'-0\""], ["W7", "12'-0\"", "10'-0\"", "0'-0\""]].iter().enumerate()
    {
        for (v, x) in row.iter().zip([21.0, 22.0, 23.0, 24.0]) {
            put(v, x, 18.0 - 0.3 * i as f64);
        }
    }
    let typed = window_types_on(&[("QA-601".into(), "WINDOW SCHEDULE".into(), &d)]);
    assert_eq!(typed.len(), 1, "{typed:#?}");
    let sc = super::super::schedules::read_back(&json!({"schedules": typed, "tags": []})).unwrap_or_default();
    let got: Vec<(&str, Option<f64>, Option<f64>)> = sc.rows.iter().map(|r| (r.mark.as_str(), r.width_in, r.height_in)).collect();
    assert_eq!(got, [("W5", Some(48.0), Some(60.0)), ("W6", Some(72.0), Some(36.0)), ("W7", Some(144.0), Some(120.0))]);
    assert!(sc.rows.iter().all(|r| r.kind == cadaddy_walk3d::FamilyKind::Window));
}

/// Q6874: a door schedule printed on a sheet the job's drawing doesn't hold is the set's door
/// schedule: its rows come back with the window types, a mark an earlier sheet gave once; a
/// sheet titled for doors is read first.
#[test]
fn a_door_schedule_sheet_the_drawing_lacks_gives_the_door_rows() {
    let loaded: BTreeSet<String> = ["QA-101".to_string()].into();
    assert_eq!(window_type_sheet_rank(&loaded, &BTreeSet::new(), "QA-611", "a", "detail", "DOOR SCHEDULE AND DETAILS"), Some(0));
    // A sheet of no type (its title misread off a note) is read after the typed ones.
    assert_eq!(window_type_sheet_rank(&loaded, &BTreeSet::new(), "QA-002", "a", "unknown", "BOTTOM OF SOFFIT"), Some(2));
    assert_eq!(window_type_sheet_rank(&loaded, &BTreeSet::new(), "QM-002", "m", "unknown", "BOTTOM OF SOFFIT"), None);
    let page = |marks: &[(&str, &str, &str)]| {
        let mut d = cadaddy_doc::Drawing::default();
        let mut put = |v: &str, x: f64, y: f64| {
            let t = cadaddy_doc::Text {
                insert: cadaddy_geom::Vec3::new(x, y, 0.0),
                align_pt: None,
                height: 0.1,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::default(),
                valign: cadaddy_doc::VAlign::default(),
            };
            d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Text(t)).ok();
        };
        put("DOOR SCHEDULE", 21.5, 19.0);
        for (v, x) in [("DOOR NO.", 21.0), ("WIDTH", 22.0), ("HEIGHT", 23.0)] {
            put(v, x, 18.3);
        }
        for (i, (m, w, h)) in marks.iter().enumerate() {
            for (v, x) in [(*m, 21.0), (*w, 22.0), (*h, 23.0)] {
                put(v, x, 18.0 - 0.3 * i as f64);
            }
        }
        d
    };
    let a = page(&[("101", "3'-0\"", "8'-0\""), ("102", "3'-0\"", "7'-0\"")]);
    let b = page(&[("102", "2'-8\"", "7'-0\""), ("103", "6'-0\"", "7'-0\"")]);
    let typed = window_types_on(&[("QA-611".into(), "DOOR SCHEDULE".into(), &a), ("QA-612".into(), "SCHEDULES".into(), &b)]);
    assert!(typed.iter().all(|t| t["kind"] == "door"), "{typed:#?}");
    let sc = super::super::schedules::read_back(&json!({"schedules": typed, "tags": []})).unwrap_or_default();
    let got: Vec<(&str, Option<f64>, Option<f64>)> = sc.rows.iter().map(|r| (r.mark.as_str(), r.width_in, r.height_in)).collect();
    assert_eq!(got, [("101", Some(36.0), Some(96.0)), ("102", Some(36.0), Some(84.0)), ("103", Some(72.0), Some(84.0))]);
}

/// A fire alarm symbol list as E-7 prints it: each row's letters (an `S` with its subscript
/// `R`), description and mounting; a mark two rows give is left out.
#[test]
fn a_fire_alarm_symbol_list_names_marks_and_mounts() {
    let mut d = cadaddy_doc::Drawing::default();
    let h = 18.3;
    let rows: Vec<(&str, f64, f64, f64)> = vec![
        ("MOUNTING HEIGHTS TO BOTTOM OF ITEM UNLESS NOTED OTHERWISE.", 30000.0, 3500.0, h),
        ("SYMBOL", 34300.8, 2958.7, h),
        ("DESCRIPTION", 34677.8, 2958.7, h),
        ("MOUNTING", 35303.0, 2958.7, h),
        ("P", 34343.4, 2889.6, h),
        ("FIRE ALARM MANUAL PULL STATION", 34454.7, 2890.2, h),
        ("4'-0\" TO TOP", 35281.0, 2890.2, h),
        ("COMBINATION F.A. HORN & STROBE SIGNAL", 34454.7, 2836.5, h),
        ("WALL 80\" A.F.F.", 35281.0, 2836.5, h),
        ("S", 34343.4, 2727.4, h),
        ("AREA SMOKE DETECTOR", 34454.7, 2728.3, h),
        ("CEIL./WALL", 35281.0, 2728.3, h),
        ("S", 34340.5, 2619.5, h),
        ("R", 34372.8, 2613.1, h),
        ("RESIDENT ROOM SMOKE DETECTOR AND SOUNDER BASE", 34454.7, 2620.5, h),
        ("CEIL./WALL", 35281.0, 2620.5, h),
        ("H", 34338.6, 2566.4, h),
        ("AREA HEAT DETECTOR", 34454.7, 2566.4, h),
        ("CEIL./WALL", 35281.0, 2566.4, h),
        ("H", 34342.4, 2511.4, h),
        ("HEARING IMPAIRED HORN & STROBE SIGNAL", 34454.7, 2512.3, h),
        ("WALL 80\" A.F.F.", 35281.0, 2512.3, h),
        ("WS", 34343.4, 2457.0, h),
        ("WEATHERPROOF STROBE", 34454.7, 2458.0, h),
        ("WALL 80\" A.F.F.", 35281.0, 2458.0, h),
    ];
    for (v, x, y, ht) in rows {
        let t = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(x, y, 0.0),
            align_pt: None,
            height: ht,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::default(),
            valign: cadaddy_doc::VAlign::default(),
        };
        d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Text(t)).ok();
    }
    let rows = symbol_list_rows(&[("E-7".into(), d)]);
    let got: Vec<(&str, bool, Option<f64>)> = rows.iter().map(|r| (r.mark.as_str(), r.ceiling, r.inches)).collect();
    assert_eq!(got, vec![("P", false, Some(45.75)), ("S", true, None), ("SR", true, None), ("WS", false, Some(82.25))], "{rows:#?}");
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    let tag = |id: &str, mark: &str| {
        let mut t = cadaddy_walk3d::tags::ElementTag { id: id.into(), kind: "fire_alarm_device".into(), ..Default::default() };
        t.set("type", mark, "plan");
        t
    };
    sp.tags = vec![tag("device:p", "P"), tag("device:r", "SR"), tag("device:h", "H")];
    assert_eq!(apply_symbol_list(&mut sp, &rows), 2, "H is either of two rows");
    let f = |id: &str, k: &str| sp.tags.iter().find(|t| t.id == id).and_then(|t| t.fields.get(k)).map(|f| f.value.clone());
    // Stored as written (its note says to its top: the build puts its top there); the row
    // itself keeps its middle.
    assert_eq!(f("device:p", "mount_height_in").as_deref(), Some("48"));
    assert_eq!(f("device:r", "mount").as_deref(), Some("ceiling"));
    assert_eq!(f("device:r", "device_type").as_deref(), Some("resident room smoke detector and sounder base SR"));
    assert!(f("device:h", "device_type").is_none());
    // A shop drawing's appliance keeps its own legend's row; a detector that took only its
    // loop address from the shop drawing still takes the design's row (Q6495).
    let mut appliance = tag("device:ws", "WS");
    appliance.set("nac_circuit", "N9", "submittal");
    appliance.set("shop_drawing", "a shop drawing", "submittal");
    appliance.set("device_type", "ceiling mount strobe", "submittal");
    let mut detector = tag("device:r2", "SR");
    detector.set("slc_circuit", "L9", "submittal");
    detector.set("shop_drawing", "a shop drawing", "submittal");
    sp.tags = vec![appliance, detector];
    assert_eq!(apply_symbol_list(&mut sp, &rows), 1);
    let f = |id: &str, k: &str| sp.tags.iter().find(|t| t.id == id).and_then(|t| t.fields.get(k)).map(|f| f.value.clone());
    assert_eq!(f("device:ws", "device_type").as_deref(), Some("ceiling mount strobe"));
    assert_eq!(f("device:r2", "device_type").as_deref(), Some("resident room smoke detector and sounder base SR"));
}

#[test]
fn a_symbol_is_known_by_its_shape_not_its_size_or_name() {
    let mut s = crate::Session::new();
    // A duplex receptacle (a circle, two short lines through it) at two sizes, and a keynote
    // box (a square), each made a block.
    let block = |s: &mut crate::Session, name: &str, k: f64, square: bool| {
        let lo = s.doc().unwrap().handseed;
        if square {
            s.execute("pline", &json!({"vertices": [[0, 0], [k * 6.0, 0], [k * 6.0, k * 6.0], [0, k * 6.0]], "closed": true})).unwrap();
        } else {
            s.execute("circle", &json!({"center": [0, 0], "radius": k * 3.0})).unwrap();
            s.execute("line", &json!({"points": [[-k * 4.5, k], [k * 4.5, k]]})).unwrap();
            s.execute("line", &json!({"points": [[-k * 4.5, -k], [k * 4.5, -k]]})).unwrap();
        }
        let handles: Vec<String> = s.doc().unwrap().model.iter().filter(|e| e.handle.0 >= lo).map(|e| e.handle.hex()).collect();
        s.execute("block", &json!({"name": name, "base": [0, 0], "handles": handles})).unwrap();
    };
    block(&mut s, "PDF-SYM-12", 1.0, false);
    block(&mut s, "PDF-SYM-301", 4.0, false);
    block(&mut s, "PDF-SYM-7", 1.0, true);
    let d = s.doc().unwrap();
    let (a, b, c) = (symbol_shape(d, "PDF-SYM-12"), symbol_shape(d, "PDF-SYM-301"), symbol_shape(d, "PDF-SYM-7"));
    assert!(a.is_some() && a == b, "{a:?} {b:?}");
    assert_ne!(a, c);
    assert_eq!(symbol_shape(d, "NO-SUCH-BLOCK"), None);
    // An empty box is no keynote (furniture by a receptacle); the receptacle isn't one either.
    assert!(!plain_box(&c.unwrap()) && !plain_box(&a.unwrap()));
    let keynote: Shape = vec![(3, 0, 0, 0), (3, 16, 0, 0), (3, 16, 16, 0), (3, 0, 16, 0), (0, 8, 4, 0), (0, 8, 12, 0)];
    assert!(plain_box(&keynote));
    let round: Shape = vec![
        (3, 8, 0, 0),
        (3, 16, 8, 0),
        (3, 8, 16, 0),
        (3, 0, 8, 0),
        (3, 3, 2, 0),
        (3, 13, 2, 0),
        (3, 3, 14, 0),
        (3, 13, 14, 0),
        (0, 2, 6, 0),
        (0, 14, 6, 0),
    ];
    assert!(!plain_box(&round), "a circle drawn as a polygon is round");
    // A box with rounded corners, quantized onto its edges.
    let rounded: Shape = vec![(3, 0, 1, 0), (3, 0, 11, 0), (3, 1, 0, 0), (3, 1, 12, 0), (3, 15, 0, 0), (3, 15, 12, 0), (3, 16, 1, 0), (3, 16, 11, 0)];
    assert!(!plain_box(&rounded), "an eased box with nothing in it");
    // PDF-SYM-108 itself: an eased box with its "1" drawn inside.
    let keynote_1: Shape = vec![
        (0, 4, 11, 0),
        (0, 6, 0, 0),
        (3, 0, 0, 0),
        (3, 0, 1, 0),
        (3, 0, 10, 0),
        (3, 0, 11, 0),
        (3, 1, 0, 0),
        (3, 1, 11, 0),
        (3, 12, 2, 0),
        (3, 12, 7, 0),
        (3, 14, 0, 0),
        (3, 14, 11, 0),
    ];
    assert!(plain_box(&keynote_1));
}

#[test]
fn a_legend_rows_description_names_its_devices_kind_and_ifc_class() {
    // The hotel's E-1 legend rows, as printed.
    for (row, want) in [
        ("DUPLEX RECEPTACLE - NEMA 5-20R, UNO", Some(("receptacle", "IfcOutlet"))),
        ("CEILING MOUNTED DUPLEX RECEPTACLE", Some(("ceiling_receptacle", "IfcOutlet"))),
        ("QUAD RECEPTACLE - NEMA 5-20R, UNO", Some(("quad_receptacle", "IfcOutlet"))),
        ("SINGLE POLE WALL SWITCH", Some(("switch", "IfcSwitchingDevice"))),
        ("SMOKE SENSOR", Some(("smoke_detector", "IfcSensor"))),
        ("FIRE ALARM HORN/STROBE", Some(("fire_alarm_notification", "IfcAlarm"))),
        ("TELEVISION OUTLET", Some(("tv_outlet", "IfcOutlet"))),
        ("TELEPHONE/DATA OUTLET", Some(("data_outlet", "IfcOutlet"))),
        ("OCCUPANCY SENSOR", Some(("occupancy_sensor", "IfcSensor"))),
        ("JUNCTION BOX", Some(("junction_box", "IfcJunctionBox"))),
        ("DISCONNECT SWITCH", Some(("disconnect", "IfcSwitchingDevice"))),
        ("ELECTRICAL PANELBOARD", Some(("panel", "IfcElectricDistributionBoard"))),
        ("INSTALL DEVICE AT HEIGHT INDICATED (+60\" = MOUNT AT 60\"AFF)", None),
        ("RECEPTACLE DESIGNATION - REFER TO ABBREVIATIONS ON THIS SHEET", None),
        ("LIGHTING FIXTURE - REFER TO LIGHT FIXTURE SCHEDULE", None),
    ] {
        assert_eq!(legend_kind(row), want, "{row}");
    }
}

#[test]
fn a_detail_callouts_bubble_is_no_plumbing_fixture() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    let t = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 4.6})).unwrap();
    };
    // P-4: a mop sink tagged P-7, and the bubble of detail 7 on sheet P-7 (its view number over it).
    t(&mut s, [100.0, 100.0], "P-7");
    t(&mut s, [300.0, 100.0], "P-7");
    t(&mut s, [301.0, 108.0], "7");
    t(&mut s, [500.0, 100.0], "P-1");
    let hi = s.doc().unwrap().handseed;
    let region = |n: &str, x: f64| SheetRegion {
        number: n.into(),
        level: "3".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [x, 0.0, x + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("P-4", 0.0), region("P-7", 5000.0)];
    job.sheet_spans = vec![SheetSpan { sheet: "P-4".into(), lo, hi }];
    let row = |tag: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: tag.into(), ..Default::default() };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: vec![row("P-1"), row("P-7")], extent: [0.0; 4], ..Default::default() };
    let found = plumbing_fixtures(s.doc().unwrap(), &job, &schedule);
    let mut tags: Vec<(&str, f64)> = found.iter().map(|f| (f.tag.as_str(), f.at[0])).collect();
    tags.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(tags, [("P-7", 100.0), ("P-1", 500.0)], "{found:?}");
}

/// Q6761: a lavatory's schedule row prints its waste (1-1/2 in, the size above grade) and the
/// rough-in table prints the same fixture's waste above grade 1-1/2 in and below grade 2 in.
/// Below the slab its waste stub is the table's below-grade 2 in; above grade the row's
/// 1-1/2 in stands. Before: the row's plain waste was taken first and the table's below-grade
/// column never looked at (every below-slab lavatory stub at 1-1/2 in).
#[test]
fn below_grade_the_rough_in_tables_below_grade_column_outranks_the_rows_plain_waste() {
    use cadaddy_mepfix::fixture_schedule::{ConnectionRow, ScheduledFixture};
    let cells = |v: &[(&str, &str)]| v.iter().map(|(k, x)| ((*k).to_string(), (*x).to_string())).collect::<BTreeMap<String, String>>();
    let row = ScheduledFixture {
        tag: "P-3".into(),
        fixture: "LAVATORY".into(),
        description: "WALL HUNG".into(),
        connections: cells(&[("waste", "1-1/2\""), ("vent", "1-1/4\"")]),
        ..Default::default()
    };
    let table =
        vec![ConnectionRow { fixture: "LAVATORY".into(), sizes: cells(&[("waste", "1-1/2\""), ("waste_below", "2\""), ("vent", "1-1/2\"")]) }];
    let fill = super::super::waterfill::rules();
    let products = super::super::plumbproducts::rules();
    let below = fixture_doc_sizes(&fill, &products, Some(&row), &table, true);
    let san = below.get("SAN").unwrap_or_else(|| panic!("{below:?}"));
    assert!((san.0 - 2.0).abs() < 1e-9, "below grade: the table's below-grade 2 in: {below:?}");
    assert!(san.1.contains("rough-in table") && san.1.contains("waste_below"), "{below:?}");
    // The vent has no below-grade column: the row's own size stands.
    assert!(below.get("V").is_some_and(|v| (v.0 - 1.25).abs() < 1e-9 && v.1.contains("schedule")), "{below:?}");
    let above = fixture_doc_sizes(&fill, &products, Some(&row), &table, false);
    assert!(above.get("SAN").is_some_and(|v| (v.0 - 1.5).abs() < 1e-9 && v.1.contains("schedule")), "{above:?}");
    // A row that prints its own below-grade size keeps it.
    let own = ScheduledFixture { connections: cells(&[("waste", "1-1/2\""), ("waste_below", "3\"")]), ..row.clone() };
    let z = fixture_doc_sizes(&fill, &products, Some(&own), &table, true);
    assert!(z.get("SAN").is_some_and(|v| (v.0 - 3.0).abs() < 1e-9 && v.1.contains("schedule")), "{z:?}");
}

/// Q6761: one tag lettered between two washer boxes with a leader to each names two
/// fixtures, one at each leader's end; a tag with one leader, and one with none, stay one
/// fixture where they are lettered (the fit carries them onto the drawn fixture). Before: the
/// two-leader tag made one fixture.
#[test]
fn a_fixture_tag_with_two_leaders_is_two_fixtures_at_their_ends() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let seg = |d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]| {
            let (a, b) = (cadaddy_geom::Vec3::new(a[0], a[1], 0.0), cadaddy_geom::Vec3::new(b[0], b[1], 0.0));
            d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a, b })).ok();
        };
        // A box's symbol (drawn round: no piece of it reads as a leader).
        let square = |d: &mut cadaddy_doc::Drawing, c: [f64; 2], r: f64| {
            let center = cadaddy_geom::Vec3::new(c[0], c[1], 0.0);
            d.add(&Space::Model, common(), EntityKind::Circle(cadaddy_doc::Circle { center, radius: r })).ok();
        };
        // The sheet's border.
        for (a, b) in [([0.0, 0.0], [1000.0, 0.0]), ([1000.0, 0.0], [1000.0, 800.0]), ([1000.0, 800.0], [0.0, 800.0]), ([0.0, 800.0], [0.0, 0.0])] {
            seg(d, a, b);
        }
        // Two washer boxes, the tag between and above them, a slanted leader to each.
        square(d, [262.0, 258.0], 4.0);
        square(d, [352.0, 258.0], 4.0);
        d.add(&Space::Model, common(), EntityKind::Text(text("ZZ-8", 300.0, 300.0, 4.6))).ok();
        seg(d, [299.0, 299.0], [264.0, 262.0]);
        seg(d, [316.0, 299.0], [350.0, 262.0]);
        // A tag with one leader to its box, and a tag with none beside its box.
        square(d, [560.0, 258.0], 4.0);
        d.add(&Space::Model, common(), EntityKind::Text(text("ZZ-8", 600.0, 300.0, 4.6))).ok();
        seg(d, [599.0, 299.0], [562.0, 262.0]);
        d.add(&Space::Model, common(), EntityKind::Text(text("ZZ-8", 800.0, 300.0, 4.6))).ok();
        square(d, [810.0, 290.0], 4.0);
    }
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-102".into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 1000.0, 800.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-102".into(), lo, hi }];
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
        rows: vec![cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: "ZZ-8".into(), fixture: "WASHER BOX".into(), ..Default::default() }],
        extent: [0.0; 4],
        ..Default::default()
    };
    let (found, left) = plumbing_fixtures_in(s.doc().unwrap(), &job, &schedule, &SheetViews::default(), None);
    let mut got: Vec<[i64; 2]> = found.iter().map(|f| [f.at[0].round() as i64, f.at[1].round() as i64]).collect();
    got.sort();
    assert_eq!(got, [[264, 262], [350, 262], [600, 300], [800, 300]], "left out: {left:?}");
    assert!(found.iter().all(|f| f.tag == "ZZ-8" && f.kind == "plumbing fixture".into()), "{found:?}");
}

/// Q6705: a plumbing sheet with a floor plan and a riser diagram beside it, and a keynote
/// list: the riser diagram's tags tag the plan's fixtures again (no more fixtures), and a bare
/// number printed as a keynote's marker is the note's, unless its row's fixture is one the
/// architectural plans draw (the fit judges those). Tags in the plan stay.
#[test]
fn riser_diagram_tags_and_keynote_markers_are_no_more_plumbing_fixtures() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let seg = |d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]| {
            let (a, b) = (cadaddy_geom::Vec3::new(a[0], a[1], 0.0), cadaddy_geom::Vec3::new(b[0], b[1], 0.0));
            d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a, b })).ok();
        };
        for (a, b) in [([0.0, 0.0], [1000.0, 0.0]), ([1000.0, 0.0], [1000.0, 800.0]), ([1000.0, 800.0], [0.0, 800.0]), ([0.0, 800.0], [0.0, 0.0])] {
            seg(d, a, b);
        }
        for (v, title) in [([100.0, 120.0], "LEVEL 1 PLUMBING PLAN"), ([500.0, 120.0], "WASTE AND VENT RISER DIAGRAM")] {
            for k in 0..4 {
                let y = v[1] + 40.0 + 60.0 * f64::from(k);
                seg(d, [v[0], y], [v[0] + 200.0, y]);
                seg(d, [v[0] + 50.0 * f64::from(k), v[1] + 40.0], [v[0] + 50.0 * f64::from(k), v[1] + 220.0]);
            }
            d.add(&Space::Model, common(), EntityKind::Text(text(title, v[0], v[1] - 19.0, 7.4))).ok();
            d.add(&Space::Model, common(), EntityKind::Text(text("SCALE: 1/4\" = 1'-0\"", v[0], v[1] - 28.0, 4.6))).ok();
        }
        let mut put = |v: &str, x: f64, y: f64, h: f64| {
            d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, h))).ok();
        };
        // The plan: a water closet's tag, a floor drain's 4, keynote 1's marker, a water
        // closet numbered 2 (keynote 2's number as well).
        put("ZZ-1", 125.0, 245.0, 4.6);
        put("4", 175.0, 245.0, 4.6);
        put("1", 135.0, 305.0, 4.6);
        put("2", 225.0, 305.0, 4.6);
        // The riser diagram tags the same water closet and the floor drain again.
        put("ZZ-1", 525.0, 245.0, 4.6);
        put("4", 575.0, 305.0, 4.6);
        // The sheet's keynotes.
        put("KEYNOTES:", 800.0, 600.0, 7.4);
        put("1. CONNECT TO THE MAIN BELOW THE SLAB.", 800.0, 590.0, 4.6);
        put("2. ROUTE THE VENT UP IN THE WALL.", 800.0, 582.0, 4.6);
    }
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-101".into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 1000.0, 800.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-101".into(), lo, hi }];
    let row = |tag: &str, fixture: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        ..Default::default()
    };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
        rows: vec![row("ZZ-1", "WATER CLOSET"), row("1", "FLOOR DRAIN"), row("2", "WATER CLOSET"), row("4", "FLOOR DRAIN")],
        extent: [0.0; 4],
        ..Default::default()
    };
    let (found, left) = plumbing_fixtures_in(s.doc().unwrap(), &job, &schedule, &SheetViews::default(), None);
    let mut got: Vec<(&str, [i64; 2])> = found.iter().map(|f| (f.tag.as_str(), [f.at[0].round() as i64, f.at[1].round() as i64])).collect();
    got.sort();
    assert_eq!(got, [("2", [225, 305]), ("4", [175, 245]), ("ZZ-1", [125, 245])], "left out: {left:?}");
    assert_eq!(left.len(), 3, "{left:?}");
    assert_eq!(left.iter().filter(|(_, why)| why.contains("no plan")).count(), 2, "{left:?}");
    assert!(left.iter().any(|(_, why)| why.contains("keynote 1")), "{left:?}");
}

/// Q6984: a plumbing sheet whose isometrics are titled as plans (`... ISOMETRIC PLAN`) over a
/// printed scale, beside its floor plan: they tag the plan's fixtures again, no more fixtures,
/// though their titles say PLAN. The floor plan's tags stay.
#[test]
fn isometric_views_titled_as_plans_tag_no_more_plumbing_fixtures() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let seg = |d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]| {
            let (a, b) = (cadaddy_geom::Vec3::new(a[0], a[1], 0.0), cadaddy_geom::Vec3::new(b[0], b[1], 0.0));
            d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a, b })).ok();
        };
        for (a, b) in [([0.0, 0.0], [1400.0, 0.0]), ([1400.0, 0.0], [1400.0, 800.0]), ([1400.0, 800.0], [0.0, 800.0]), ([0.0, 800.0], [0.0, 0.0])] {
            seg(d, a, b);
        }
        for (v, title) in
            [([100.0, 120.0], "LEVEL 1 PLUMBING PLAN"), ([500.0, 120.0], "SANITARY ISOMETRIC PLAN"), ([900.0, 120.0], "DOMESTIC WATER ISO PLAN")]
        {
            for k in 0..4 {
                let y = v[1] + 40.0 + 60.0 * f64::from(k);
                seg(d, [v[0], y], [v[0] + 200.0, y]);
                seg(d, [v[0] + 50.0 * f64::from(k), v[1] + 40.0], [v[0] + 50.0 * f64::from(k), v[1] + 220.0]);
            }
            d.add(&Space::Model, common(), EntityKind::Text(text(title, v[0], v[1] - 19.0, 7.4))).ok();
            d.add(&Space::Model, common(), EntityKind::Text(text("SCALE: 1/4\" = 1'-0\"", v[0], v[1] - 28.0, 4.6))).ok();
        }
        let mut put = |v: &str, x: f64, y: f64| {
            d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, 4.6))).ok();
        };
        // The plan: a water closet and a wall hydrant.
        put("ZZ-1", 125.0, 245.0);
        put("ZZ-15", 175.0, 305.0);
        // The isometrics tag them again, the water closet twice.
        put("ZZ-1", 525.0, 245.0);
        put("ZZ-1", 535.0, 250.0);
        put("ZZ-15", 925.0, 305.0);
    }
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-201".into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 1400.0, 800.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-201".into(), lo, hi }];
    let row = |tag: &str, fixture: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        ..Default::default()
    };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
        rows: vec![row("ZZ-1", "WATER CLOSET"), row("ZZ-15", "WALL HYDRANT")],
        extent: [0.0; 4],
        ..Default::default()
    };
    let (found, left) = plumbing_fixtures_in(s.doc().unwrap(), &job, &schedule, &SheetViews::default(), None);
    let mut got: Vec<(&str, [i64; 2])> = found.iter().map(|f| (f.tag.as_str(), [f.at[0].round() as i64, f.at[1].round() as i64])).collect();
    got.sort();
    assert_eq!(got, [("ZZ-1", [125, 245]), ("ZZ-15", [175, 305])], "left out: {left:?}");
    assert_eq!(left.iter().filter(|(_, why)| why.contains("no plan")).count(), 3, "{left:?}");
}

/// Q6755: a plumbing sheet with its plan (titled over a scale line) and a riser diagram above
/// it titled on an underline with no scale line (drawn to no scale): the diagram's tag is no
/// more fixture. Bare-number marks: fixture marks in boxes, the plan notes' markers in
/// hexagons numbered past the schedule's last mark too, and a detail's callout (its number
/// over a sheet number): only the boxed mark is a fixture.
#[test]
fn untitled_scale_riser_tags_hexagon_note_markers_and_callouts_are_no_plumbing_fixtures() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    let h = 4.6;
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let seg = |d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]| {
            let (a, b) = (cadaddy_geom::Vec3::new(a[0], a[1], 0.0), cadaddy_geom::Vec3::new(b[0], b[1], 0.0));
            d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a, b })).ok();
        };
        for (a, b) in [([0.0, 0.0], [1000.0, 0.0]), ([1000.0, 0.0], [1000.0, 800.0]), ([1000.0, 800.0], [0.0, 800.0]), ([0.0, 800.0], [0.0, 0.0])] {
            seg(d, a, b);
        }
        // The plan's linework and its title over its scale line.
        let grid = |d: &mut cadaddy_doc::Drawing, x: f64, y: f64| {
            for k in 0..4 {
                let yy = y + 60.0 * f64::from(k);
                seg(d, [x, yy], [x + 300.0, yy]);
                seg(d, [x + 100.0 * f64::from(k), y], [x + 100.0 * f64::from(k), y + 180.0]);
            }
        };
        grid(d, 100.0, 140.0);
        d.add(&Space::Model, common(), EntityKind::Text(text("LEVEL 1 PLUMBING PLAN", 100.0, 110.0, 7.4))).ok();
        d.add(&Space::Model, common(), EntityKind::Text(text("SCALE: 1/4\" = 1'-0\"", 100.0, 101.0, 4.6))).ok();
        // The riser diagram above it, titled on its underline, no scale line.
        grid(d, 150.0, 480.0);
        d.add(&Space::Model, common(), EntityKind::Text(text("WASTE AND VENT RISER DIAGRAM", 100.0, 450.0, 7.4))).ok();
        seg(d, [95.0, 448.0], [700.0, 448.0]);
        let put = |d: &mut cadaddy_doc::Drawing, v: &str, x: f64, y: f64| {
            d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, h))).ok();
        };
        // A lettered tag in the plan and the same tag in the riser diagram.
        put(d, "ZZ-1", 125.0, 225.0);
        put(d, "ZZ-1", 175.0, 565.0);
        // Bare numbers in the plan: a fixture mark in a box, note markers in hexagons (one of
        // the schedule's numbers, two past its last mark).
        let middle = |v: &str, x: f64, y: f64| [x + 0.3 * h * v.len() as f64, y + 0.5 * h];
        let boxed = |d: &mut cadaddy_doc::Drawing, c: [f64; 2]| {
            let (x0, y0, x1, y1) = (c[0] - h, c[1] - h, c[0] + h, c[1] + h);
            for (a, b) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0])] {
                seg(d, a, b);
            }
        };
        let hexagon = |d: &mut cadaddy_doc::Drawing, c: [f64; 2]| {
            let p = [[-1.4, 0.0], [-0.7, 1.1], [0.7, 1.1], [1.4, 0.0], [0.7, -1.1], [-0.7, -1.1]].map(|[x, y]| [c[0] + x * h, c[1] + y * h]);
            for k in 0..6 {
                seg(d, p[k], p[(k + 1) % 6]);
            }
        };
        put(d, "2", 215.0, 245.0);
        boxed(d, middle("2", 215.0, 245.0));
        for (v, x, y) in [("2", 315.0, 245.0), ("15", 215.0, 285.0), ("17", 315.0, 285.0)] {
            put(d, v, x, y);
            hexagon(d, middle(v, x, y));
        }
        // A detail's callout beside its title: its number over the sheet's number.
        put(d, "3", 620.0, 120.0);
        put(d, "P-5", 618.0, 112.0);
    }
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-5".into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 1000.0, 800.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-5".into(), lo, hi }];
    let row = |tag: &str, fixture: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        ..Default::default()
    };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
        rows: vec![row("ZZ-1", "WATER CLOSET"), row("2", "MOP BASIN"), row("3", "WALL HYDRANT"), row("4", "HAND SINK")],
        extent: [0.0; 4],
        ..Default::default()
    };
    let (found, left) = plumbing_fixtures_in(s.doc().unwrap(), &job, &schedule, &SheetViews::default(), None);
    let mut got: Vec<(&str, [i64; 2])> = found.iter().map(|f| (f.tag.as_str(), [f.at[0].round() as i64, f.at[1].round() as i64])).collect();
    got.sort();
    assert_eq!(got, [("2", [215, 245]), ("ZZ-1", [125, 225])], "left out: {left:?}");
    assert!(left.iter().any(|(_, why)| why.contains("ZZ-1") && why.contains("no plan")), "{left:?}");
    assert!(left.iter().any(|(_, why)| why.contains("hexagon")), "{left:?}");
    assert!(left.iter().any(|(_, why)| why.contains("callout")), "{left:?}");
}

/// Q6893: a schedule marking its fixtures 1 to 4, the legend's fixture tag an `X` in a square.
/// On the plan the same numbers are fixture tags in that square, plan notes in hexagons (none
/// past the schedule's last mark, so the notes' shape can't be voted), a detail's number in a
/// circle (no sheet number under it), a table's row number lettered plain and one in a cell far
/// bigger than the tag: only the squares are fixtures, and the legend on another page says so.
#[test]
fn bare_number_marks_are_fixtures_only_in_the_legends_tag_shape() {
    use crate::cmd::fixturetags::{OutlineKind, legend_tag};
    let h = 4.6;
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    let seg = |d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]| {
        let (a, b) = (cadaddy_geom::Vec3::new(a[0], a[1], 0.0), cadaddy_geom::Vec3::new(b[0], b[1], 0.0));
        d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a, b })).ok();
    };
    let put = |d: &mut cadaddy_doc::Drawing, v: &str, x: f64, y: f64, h: f64| {
        d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, h))).ok();
    };
    let middle = |v: &str, x: f64, y: f64, h: f64| [x + 0.3 * h * v.len() as f64, y + 0.5 * h];
    let rect = |d: &mut cadaddy_doc::Drawing, c: [f64; 2], hw: f64, hh: f64| {
        let (x0, y0, x1, y1) = (c[0] - hw, c[1] - hh, c[0] + hw, c[1] + hh);
        for (a, b) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0])] {
            seg(d, a, b);
        }
    };
    // The legend page: the plumbing fixtures' tag, an X in a square, beside its words (another
    // tag's square beside a drain's words, and a luminaire's on the same page, are not it).
    let mut legend = cadaddy_doc::Drawing::default();
    let lh = 0.08;
    put(&mut legend, "PLUMBING FIXTURES:", 6.4, 11.7, 0.15);
    put(&mut legend, "X", 7.02, 11.37, lh);
    rect(&mut legend, middle("X", 7.02, 11.37, lh), 1.25 * lh, 1.25 * lh);
    put(&mut legend, "PLUMBING FIXTURE PLAN MARK TAG", 7.8, 11.44, lh);
    put(&mut legend, "(REFERENCE PLUMBING FIXTURE SCHEDULE)", 7.8, 11.33, lh);
    put(&mut legend, "Y", 7.02, 9.37, lh);
    put(&mut legend, "DRAINAGE PIPE SPECIALTY TAG", 7.8, 9.40, lh);
    let tag = legend_tag("M-5", &legend, false).unwrap_or_else(|| panic!("the legend's fixture tag is read"));
    assert_eq!(tag.outline.kind, OutlineKind::Box, "{tag:?}");
    assert!((tag.outline.w - 2.5).abs() < 0.3 && (tag.outline.h - 2.5).abs() < 0.3, "{tag:?}");
    assert_eq!(tag.sheet, "M-5");
    // A luminaire tag's line is no plumbing fixture's, even on a plumbing sheet's legend.
    let mut lights = cadaddy_doc::Drawing::default();
    put(&mut lights, "A", 7.02, 11.37, lh);
    rect(&mut lights, middle("A", 7.02, 11.37, lh), 1.25 * lh, 1.25 * lh);
    put(&mut lights, "LIGHT FIXTURE TAG", 7.8, 11.40, lh);
    assert_eq!(legend_tag("P-0", &lights, true), None);

    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        for (a, b) in [([0.0, 0.0], [1000.0, 0.0]), ([1000.0, 0.0], [1000.0, 800.0]), ([1000.0, 800.0], [0.0, 800.0]), ([0.0, 800.0], [0.0, 0.0])] {
            seg(d, a, b);
        }
        d.add(&Space::Model, common(), EntityKind::Text(text("LEVEL 1 PLUMBING PLAN", 100.0, 110.0, 7.4))).ok();
        d.add(&Space::Model, common(), EntityKind::Text(text("SCALE: 1/4\" = 1'-0\"", 100.0, 101.0, 4.6))).ok();
        // Fixture tags in the legend's square: two 1s, a 4 (its square a little smaller).
        for (v, x, y, half) in [("1", 200.0, 300.0, 1.25 * h), ("1", 300.0, 300.0, 1.25 * h), ("4", 400.0, 300.0, 1.1 * h)] {
            put(d, v, x, y, h);
            rect(d, middle(v, x, y, h), half, half);
        }
        // Plan notes 1 and 2 in hexagons.
        for (v, x, y) in [("1", 200.0, 400.0), ("2", 300.0, 400.0)] {
            put(d, v, x, y, h);
            let c = middle(v, x, y, h);
            let p = [[-1.4, 0.0], [-0.7, 1.1], [0.7, 1.1], [1.4, 0.0], [0.7, -1.1], [-0.7, -1.1]].map(|[x, y]| [c[0] + x * h, c[1] + y * h]);
            for k in 0..6 {
                seg(d, p[k], p[(k + 1) % 6]);
            }
        }
        // A detail's number in a circle (a circle drawn as such, and one flattened to chords).
        put(d, "2", 500.0, 400.0, h);
        let c = middle("2", 500.0, 400.0, h);
        d.add(&Space::Model, common(), EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::new(c[0], c[1], 0.0), radius: 1.6 * h }))
            .ok();
        put(d, "3", 600.0, 400.0, h);
        let c = middle("3", 600.0, 400.0, h);
        let chords: Vec<cadaddy_geom::PolyVertex> = (0..16)
            .map(|k| {
                let a = std::f64::consts::TAU * f64::from(k) / 16.0;
                cadaddy_geom::PolyVertex { p: cadaddy_geom::Vec2::new(c[0] + 1.6 * h * a.cos(), c[1] + 1.6 * h * a.sin()), ..Default::default() }
            })
            .collect();
        d.add(
            &Space::Model,
            common(),
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices: chords, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }),
        )
        .ok();
        // A table's row number lettered plain, and one in a cell far wider than the tag.
        put(d, "3", 700.0, 300.0, h);
        put(d, "4", 800.0, 300.0, h);
        rect(d, middle("4", 800.0, 300.0, h), 5.0 * h, 1.25 * h);
    }
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-2".into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 1000.0, 800.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-2".into(), lo, hi }];
    let row = |tag: &str, fixture: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        ..Default::default()
    };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
        rows: vec![row("1", "HAND SINK"), row("2", "MOP BASIN"), row("3", "ICE MAKER BOX"), row("4", "WALL HYDRANT")],
        extent: [0.0; 4],
        ..Default::default()
    };
    // Without the legend's tag every one of them was a fixture (the R02 case: 40 for 15).
    let (all, _) = plumbing_fixtures_in(s.doc().unwrap(), &job, &schedule, &SheetViews::default(), None);
    assert_eq!(all.len(), 9, "{all:?}");
    let (found, left) = plumbing_fixtures_in(s.doc().unwrap(), &job, &schedule, &SheetViews::default(), Some(&tag));
    let mut got: Vec<(&str, [i64; 2])> = found.iter().map(|f| (f.tag.as_str(), [f.at[0].round() as i64, f.at[1].round() as i64])).collect();
    got.sort();
    assert_eq!(got, [("1", [200, 300]), ("1", [300, 300]), ("4", [400, 300])], "left out: {left:?}");
    assert_eq!(left.len(), 6, "{left:?}");
    assert_eq!(left.iter().filter(|(_, why)| why.contains("hexagon")).count(), 2, "{left:?}");
    assert_eq!(left.iter().filter(|(_, why)| why.contains("circle")).count(), 2, "{left:?}");
    // The plain number and the one in the wide cell (its sides far longer than a tag's).
    assert_eq!(left.iter().filter(|(_, why)| why.contains("no outline")).count(), 2, "{left:?}");
}

/// fix-r02-fixtures-dropped-regression: the legend draws two fixture tags, the fixtures' `X` in
/// a small square and the drainage specialties' `X` over its size in a larger square cut by a
/// diagonal. The drainage specialty schedule's rows (`A` a floor drain, `B` a floor sink) join the
/// fixture schedule; on the plan a letter in the larger square is a drain (its size lettered under
/// the diagonal), the same letter in a hexagon or a circle is a note's or a detail's. Before the
/// fix only the small square was the legend's tag: every drain was left out as another symbol's.
#[test]
fn drain_marks_in_the_legends_specialty_tag_are_fixtures() {
    use crate::cmd::fixturetags::{OutlineKind, legend_tag};
    let h = 4.6;
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    let seg = |d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]| {
        let (a, b) = (cadaddy_geom::Vec3::new(a[0], a[1], 0.0), cadaddy_geom::Vec3::new(b[0], b[1], 0.0));
        d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a, b })).ok();
    };
    let put = |d: &mut cadaddy_doc::Drawing, v: &str, x: f64, y: f64, h: f64| {
        d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, h))).ok();
    };
    let middle = |v: &str, x: f64, y: f64, h: f64| [x + 0.3 * h * v.len() as f64, y + 0.5 * h];
    let rect = |d: &mut cadaddy_doc::Drawing, c: [f64; 2], hw: f64, hh: f64| {
        let (x0, y0, x1, y1) = (c[0] - hw, c[1] - hh, c[0] + hw, c[1] + hh);
        for (a, b) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0])] {
            seg(d, a, b);
        }
    };
    // The drainage specialty tag: the mark at its upper left, its size at its lower right, a box
    // 2.7 letters square cut corner to corner (as the mark's middle sees it: 0.8 above, 1.9 below,
    // 0.55 left, 2.15 right).
    let specialty = |d: &mut cadaddy_doc::Drawing, v: &str, size: &str, x: f64, y: f64, h: f64| {
        put(d, v, x, y, h);
        let c = middle(v, x, y, h);
        let (x0, y0, x1, y1) = (c[0] - 0.55 * h, c[1] - 1.9 * h, c[0] + 2.15 * h, c[1] + 0.8 * h);
        for (a, b) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0]), ([x0, y0], [x1, y1])] {
            seg(d, a, b);
        }
        put(d, size, x + 1.2 * h, y - 1.3 * h, h);
    };
    let mut legend = cadaddy_doc::Drawing::default();
    let lh = 0.08;
    put(&mut legend, "X", 7.02, 11.37, lh);
    rect(&mut legend, middle("X", 7.02, 11.37, lh), 0.75 * lh, 0.75 * lh);
    put(&mut legend, "PLUMBING FIXTURE PLAN MARK TAG", 7.8, 11.44, lh);
    specialty(&mut legend, "X", "x\"", 6.9, 4.2, lh);
    put(&mut legend, "DRAINAGE PIPE SPECIALTY TAG", 7.8, 4.23, lh);
    put(&mut legend, "(SEE SPECIALTY SCHEDULE FOR TYPES)", 7.8, 3.85, lh);
    let tag = legend_tag("M-5", &legend, false).unwrap_or_else(|| panic!("the legend's fixture tag is read"));
    assert_eq!(tag.outline.kind, OutlineKind::Box, "{tag:?}");
    assert!((tag.outline.w - 1.5).abs() < 0.2, "{tag:?}");
    assert_eq!(tag.others.len(), 1, "the drainage specialty tag beside it: {tag:?}");
    let (other, label) = tag.others.first().cloned().unwrap_or_else(|| panic!("{tag:?}"));
    assert!(other.kind == OutlineKind::Box && (other.w - 2.7).abs() < 0.2 && (other.h - 2.7).abs() < 0.2, "{other:?}");
    assert!(label.contains("SPECIALTY"), "{label}");

    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        for (a, b) in [([0.0, 0.0], [1000.0, 0.0]), ([1000.0, 0.0], [1000.0, 800.0]), ([1000.0, 800.0], [0.0, 800.0]), ([0.0, 800.0], [0.0, 0.0])] {
            seg(d, a, b);
        }
        d.add(&Space::Model, common(), EntityKind::Text(text("LEVEL 1 PLUMBING PLAN", 100.0, 110.0, 7.4))).ok();
        d.add(&Space::Model, common(), EntityKind::Text(text("SCALE: 1/4\" = 1'-0\"", 100.0, 101.0, 4.6))).ok();
        // A fixture's tag in the small square.
        put(d, "1", 200.0, 300.0, h);
        rect(d, middle("1", 200.0, 300.0, h), 0.75 * h, 0.75 * h);
        // Two floor drains and a floor sink in the specialty tag.
        specialty(d, "A", "3\"", 300.0, 300.0, h);
        specialty(d, "A", "2\"", 400.0, 300.0, h);
        specialty(d, "B", "3\"", 500.0, 300.0, h);
        // A note `A` in a hexagon, a detail `B` in a circle.
        put(d, "A", 300.0, 500.0, h);
        let c = middle("A", 300.0, 500.0, h);
        let p = [[-1.4, 0.0], [-0.7, 1.1], [0.7, 1.1], [1.4, 0.0], [0.7, -1.1], [-0.7, -1.1]].map(|[x, y]| [c[0] + x * h, c[1] + y * h]);
        for k in 0..6 {
            seg(d, p[k], p[(k + 1) % 6]);
        }
        put(d, "B", 500.0, 500.0, h);
        let c = middle("B", 500.0, 500.0, h);
        d.add(&Space::Model, common(), EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::new(c[0], c[1], 0.0), radius: 1.6 * h }))
            .ok();
    }
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-2".into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 1000.0, 800.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-2".into(), lo, hi }];
    let row = |tag: &str, fixture: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        ..Default::default()
    };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
        rows: vec![row("1", "HAND SINK"), row("A", "6\" SQUARE FLOOR DRAIN"), row("B", "FLOOR SINK")],
        extent: [0.0; 4],
        ..Default::default()
    };
    let (found, left) = plumbing_fixtures_in(s.doc().unwrap(), &job, &schedule, &SheetViews::default(), Some(&tag));
    let mut got: Vec<(&str, [i64; 2])> = found.iter().map(|f| (f.tag.as_str(), [f.at[0].round() as i64, f.at[1].round() as i64])).collect();
    got.sort();
    assert_eq!(got, [("1", [200, 300]), ("A", [300, 300]), ("A", [400, 300]), ("B", [500, 300])], "left out: {left:?}");
    assert_eq!(left.iter().filter(|(_, why)| why.contains("hexagon")).count(), 1, "{left:?}");
    assert_eq!(left.iter().filter(|(_, why)| why.contains("circle")).count(), 1, "{left:?}");
    assert_eq!(left.len(), 2, "{left:?}");
}

#[test]
fn a_plumbing_plan_under_another_trades_number_is_read_for_its_fixtures_by_its_title() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    for x in [100.0, 300.0] {
        s.execute("text", &json!({"at": [x, 100.0], "text": "WC-1", "height": 2.0})).unwrap();
    }
    let mid = s.doc().unwrap().handseed;
    s.execute("text", &json!({"at": [5100.0, 100.0], "text": "WC-1", "height": 2.0})).unwrap();
    let hi = s.doc().unwrap().handseed;
    // Classify read the plumbing plan's number as a mechanical one; its title says what it is.
    // The mechanical plan beside it letters the same mark (an equipment tag) and is not read.
    job.sheets = Some(json!({"sheets": [
        {"number": "M-201", "title": "SECOND FLOOR PLUMBING PLAN", "discipline": "M", "type": "plan"},
        {"number": "M-202", "title": "SECOND FLOOR MECHANICAL PLAN", "discipline": "M", "type": "plan"}
    ]}));
    job.sheet_spans = vec![SheetSpan { sheet: "M-201".into(), lo, hi: mid }, SheetSpan { sheet: "M-202".into(), lo: mid, hi }];
    let row =
        |tag: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: tag.into(), fixture: "WATER CLOSET".into(), ..Default::default() };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: vec![row("WC-1")], extent: [0.0; 4], ..Default::default() };
    let found = plumbing_fixtures(s.doc().unwrap(), &job, &schedule);
    let sheets: Vec<&str> = found.iter().map(|f| f.sheet.as_str()).collect();
    assert_eq!(sheets, ["M-201", "M-201"], "{found:?}");
}

/// Q6893: fixture tags are read on the plumbing plans and a combined MEP plan (by its title), not
/// on an architectural sheet titled for plumbing (an architect's dimensioned plumbing plan, its
/// own notes numbered like the fixtures).
#[test]
fn fixture_tags_are_read_on_plumbing_and_mep_plans_not_an_architects_plumbing_plan() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let mut spans = Vec::new();
    for (i, n) in ["P-2", "A-103", "ME-3", "M-1"].into_iter().enumerate() {
        let lo = s.doc().unwrap().handseed;
        s.execute("text", &json!({"at": [5000.0 * i as f64 + 100.0, 100.0], "text": "WC-1", "height": 2.0})).unwrap();
        spans.push(SheetSpan { sheet: n.into(), lo, hi: s.doc().unwrap().handseed });
    }
    job.sheets = Some(json!({"sheets": [
        {"number": "P-2", "title": "FIRST FLOOR PLUMBING PLAN", "discipline": "P", "type": "plan"},
        {"number": "A-103", "title": "DIMENSIONED PLUMBING PLAN", "discipline": "A", "type": "plan"},
        {"number": "ME-3", "title": "MEP ROOF PLAN", "discipline": "M", "type": "plan"},
        {"number": "M-1", "title": "FIRST FLOOR HVAC PLAN", "discipline": "M", "type": "plan"}
    ]}));
    job.sheet_spans = spans;
    let sheets = fixture_tag_sheets(&job);
    assert!(sheets.contains("P-2") && sheets.contains("ME-3"), "{sheets:?}");
    assert!(!sheets.contains("A-103") && !sheets.contains("M-1"), "{sheets:?}");
    let row =
        |tag: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: tag.into(), fixture: "WATER CLOSET".into(), ..Default::default() };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: vec![row("WC-1")], extent: [0.0; 4], ..Default::default() };
    let found = plumbing_fixtures(s.doc().unwrap(), &job, &schedule);
    let mut got: Vec<&str> = found.iter().map(|f| f.sheet.as_str()).collect();
    got.sort_unstable();
    assert_eq!(got, ["ME-3", "P-2"], "{found:?}");
}

/// Q6893: a rough-in table printed on the plumbing plan (MARK | CW | HW | WASTE | VENT) lists each
/// mark once, one under another, a row the plans don't tag leaving a gap: its column is no
/// fixtures. A row of water closets tagged alike, or two different tags one over the other, are.
#[test]
fn a_tables_column_of_marks_on_the_plan_is_no_fixtures() {
    let h = 7.3;
    let tag = |m: &str, x: f64, y: f64, n: u64| (m.to_string(), [x, y], h, "P-102".to_string(), cadaddy_doc::Handle(n));
    let mut found: Vec<FixtureTag> = Vec::new();
    // The table's column, centred: rows 2h apart, two rows not in the schedule skipped.
    for (k, (m, row)) in [("L-1", 0.0), ("U-1", 1.0), ("WC-1", 2.0), ("JS-1", 3.0), ("FS-1", 5.0), ("FD-1", 8.0)].into_iter().enumerate() {
        found.push(tag(m, 2170.0 - 0.3 * h * m.len() as f64, 1500.0 - 2.0 * h * row, k as u64 + 1));
    }
    // A row of water closets tagged alike, one over another; a lavatory's tag over a water
    // closet's beside them.
    for k in 0..4u64 {
        found.push(tag("WC-1", 600.0, 900.0 - 2.0 * h * k as f64, 20 + k));
    }
    found.push(tag("L-1", 800.0, 900.0, 30));
    found.push(tag("WC-1", 800.0, 900.0 - 2.0 * h, 31));
    let column = table_key_columns(&found);
    assert_eq!(column, (0..6).collect::<BTreeSet<usize>>());
}

#[test]
fn a_lavatory_tagged_with_its_sheets_number_is_a_fixture_and_the_sheets_number_is_not() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    // Sheet P-12: two lavatories' tag symbols (P-12), a water closet's (WC-1), and the sheet's
    // number lettered loose (a reference to it, as tall as a tag).
    add_bubble(&mut s, "P-12", (100.0, 100.0), None);
    add_bubble(&mut s, "P-12", (300.0, 100.0), None);
    add_bubble(&mut s, "WC-1", (500.0, 100.0), None);
    s.execute("text", &json!({"at": [700.0, 100.0], "text": "P-12", "height": 2.0})).unwrap();
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-12".into(),
        level: "1".into(),
        discipline: "P".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-12/1".into(), lo, hi }];
    let row = |tag: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: tag.into(), ..Default::default() };
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: vec![row("WC-1"), row("P-12")], extent: [0.0; 4], ..Default::default() };
    let found = plumbing_fixtures(s.doc().unwrap(), &job, &schedule);
    let mut tags: Vec<(&str, f64)> = found.iter().map(|f| (f.tag.as_str(), f.at[0])).collect();
    tags.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(tags, [("P-12", 100.0), ("P-12", 300.0), ("WC-1", 500.0)], "{found:?}");
}

/// Q6172 (answer 2): a mark whose legend row names no known kind takes the row's words as its
/// kind, the row as its source; a known kind and an equipment tag still win.
#[test]
fn a_legend_row_of_no_known_kind_mints_its_kind() {
    use cadaddy_mepfix::device_types::LegendRow;
    let dv = |tag: &str| super::super::readers::ReadDevice { tag: tag.into(), sheet: "QE-1".into(), ..Default::default() };
    let row = |table: &str, description: &str| LegendRow { table: table.into(), description: description.into() };
    let mut a = dv("QG");
    resolve_mark(&mut a, Some(("QE-0", &row("SYMBOL LEGEND", "NIGHT GLOW MARKER, 24V"))), false, &[], None);
    assert_eq!((a.kind.as_str(), a.kind_source.as_str()), ("legend:night glow marker 24v", "QE-0 SYMBOL LEGEND: QG NIGHT GLOW MARKER, 24V"));
    assert!(!unresolved_mark(&a), "a minted kind is a kind");
    let mut b = dv("QG");
    resolve_mark(&mut b, Some(("QE-0", &row("SYMBOL LEGEND", "DUPLEX RECEPTACLE"))), false, &[], None);
    assert_eq!(b.kind, "receptacle".into());
    // Words of no letter mint nothing: still unresolved, a question.
    let mut c = dv("QG");
    resolve_mark(&mut c, Some(("QE-0", &row("SYMBOL LEGEND", "-- 24 --"))), false, &[], None);
    assert!(unresolved_mark(&c), "{c:?}");
    // No row: nothing minted.
    let mut e = dv("QG");
    resolve_mark(&mut e, None, false, &[], None);
    assert!(e.kind.is_empty());
    assert_eq!(kind_of_row(&row("LIGHTING FIXTURE SCHEDULE", "2X4 LED TROFFER"), false).as_deref(), Some("luminaire"));
    assert_eq!(kind_of_row(&row("LEGEND", "Glow   Marker / Wall"), false).as_deref(), Some("legend:glow marker wall"));
}

/// Q6880: a schedule row's words carry electrical data by a voltage, a load, a plug or wiring
/// words; a food-service row's category, size, maker, model and a title block's address on its
/// line carry none.
#[test]
fn a_schedule_rows_electrical_data_is_read_from_its_words() {
    for with in [
        "ICE MACHINE 6.0 115 1 5-15P",
        "OVEN, CONVECTION, ELECTRIC 22.0 4.6 208V 1",
        "DISHWASHER 30 AMPS 120/208 1",
        "MIXER 1/2 HP",
        "GRIDDLE 12 KW 3PH",
        "DISPLAY CASE, HARDWIRED",
        "PANINI PRESS PROVIDE POWER FOR 2 PRESSES",
        "HOT WELL L14-30R",
    ] {
        assert!(row_has_electrical_data(with), "{with}");
    }
    for without in [
        "TABLE, WORK; 30 X 72 W/ CASTERS MAKER ONE WT-3072 KITCHEN EQUIPMENT SUPPLIER",
        "SHELVING, WIRE; 18 X 48 WALL SHELF WS-1848",
        "SINK, SCULLERY, 3 COMPARTMENTS 318-24-3-20 1200 W ELM STREET P: 555-010-0199",
        "CO2 TANK OWNER",
        "LID W/ PUMP (FITS #10 CAN) LP-10 12000",
        "RACK, DUNNAGE; 18 X 48 CUSTOM",
    ] {
        assert!(!row_has_electrical_data(without), "{without}");
    }
    let row = |table: &str, description: &str| cadaddy_mepfix::device_types::LegendRow { table: table.into(), description: description.into() };
    let r = |d: &str| row("FOOD SERVICE EQUIPMENT SCHEDULE", d);
    assert!(unpowered_equipment_row(&r("TABLE, WORK; 24 X 60")));
    assert!(!unpowered_equipment_row(&r("FRYER, COUNTERTOP 208V 1PH 5.6 KW")));
    assert!(!unpowered_equipment_row(&r("DUPLEX RECEPTACLE")), "a row naming a device is that device");
    assert!(!unpowered_equipment_row(&row("SYMBOL LEGEND", "TABLE")), "not an equipment table");
}

/// Q6880: an electrical sheet's kitchen schedule numbers its items under an `ITEM` header, two
/// sides of it side by side, rows a few blank lines apart: each item's row by its number with
/// its words left to right. The plan's marks of one letter prefix that name three or more of the
/// numbers are those items' tags; a prefix only one or two marks share is not, and a mark another
/// electrical row lists keeps its own.
#[test]
fn an_item_numbered_equipment_schedule_types_the_plans_prefixed_marks() {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let t = |v: &str, x: f64, y: f64, h: f64| TextItem { value: v.into(), at: cadaddy_geom::Vec2::new(x, y), height: h, rotation: 0.0 };
    let mut texts = vec![t("KITCHEN ELECTRICAL SCHEDULE", 300.0, 1000.0, 12.0), t("PLAN NOTES", 1500.0, 1000.0, 6.0)];
    for (x0, items) in [
        (100.0, [("3", "ICE MACHINE", "X"), ("6", "STEAMER", "208"), ("12", "DISHWASHER", "120/208")]),
        (600.0, [("21B", "SOUP WELL", "120"), ("30", "REACH-IN FREEZER", "115"), ("36", "BEVERAGE COOLER", "115")]),
    ] {
        texts.push(t("ITEM", x0, 970.0, 4.0));
        texts.push(t("NO", x0, 964.0, 4.0));
        for (i, (k, d, v)) in items.iter().enumerate() {
            let y = 940.0 - 50.0 * i as f64;
            texts.push(t(k, x0, y, 4.0));
            texts.push(t(d, x0 + 30.0, y, 4.0));
            texts.push(t(v, x0 + 300.0, y, 4.0));
        }
    }
    // A keyed note list's numbers far off the table's columns are no items.
    texts.push(t("7", 1500.0, 940.0, 4.0));
    texts.push(t("ROUTE CABLE TO THE NETWORK BOX", 1520.0, 940.0, 4.0));
    let rows = item_schedule_rows(&texts);
    assert_eq!(rows.keys().map(String::as_str).collect::<Vec<_>>(), ["12", "21B", "3", "30", "36", "6"], "{rows:?}");
    assert!(rows.get("30").is_some_and(|r| r.table == "KITCHEN ELECTRICAL SCHEDULE" && r.description == "REACH-IN FREEZER 115"), "{rows:?}");
    let items: BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)> =
        rows.into_iter().map(|(k, r)| (k, ("QE-2".to_string(), r))).collect();
    let marks = ["K12", "K21B", "K30", "K36", "K30", "P3", "P6", "Q7"];
    let got = item_marks(marks.iter().copied(), &items, &|m| m == "K36");
    assert_eq!(got.keys().map(String::as_str).collect::<Vec<_>>(), ["K12", "K21B", "K30"], "{got:?}");
    assert!(got.get("K21B").is_some_and(|(sh, r)| sh == "QE-2" && r.description.starts_with("SOUP WELL")), "{got:?}");
}

/// Q6895: a schedule whose lettering was read off its picture (a raster table, read by the PDF
/// import into texts of the picture style) carries how it was read: derived, read off a
/// picture, on its sheet; one lettered as text carries nothing of the kind.
#[test]
fn a_panel_schedule_read_off_a_picture_says_so() {
    let page = |style: &str| {
        let mut d = cadaddy_doc::Drawing::default();
        for t in crate::cmd::panelsched::tests::designated_panel() {
            let text = cadaddy_doc::Text {
                insert: cadaddy_geom::Vec3::new(t.at.x, t.at.y, 0.0),
                align_pt: None,
                height: t.height,
                value: t.value.clone(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: style.into(),
                halign: cadaddy_doc::HAlign::default(),
                valign: cadaddy_doc::VAlign::default(),
            };
            d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Text(text)).expect("text");
        }
        d
    };
    let read = super::super::schedule_tables::panel_schedules(&[("E-6".to_string(), page(cadaddy_io::pdf_pictures::PICTURE_TEXT_STYLE))]);
    let bg = read.iter().find(|p| p.panel == "LP3").expect("LP3 read");
    let how = bg.header.get(super::super::schedule_tables::PICTURE_READ).expect("read off a picture");
    assert!(how.starts_with("derived: read off a picture") && how.contains("E-6"), "{how}");
    let text = super::super::schedule_tables::panel_schedules(&[("E-6".to_string(), page("Standard"))]);
    assert!(text.iter().all(|p| !p.header.contains_key(super::super::schedule_tables::PICTURE_READ)), "{text:#?}");
    // the share and sureness of a page's picture lettering
    let (all, picture, sure, values) = super::super::schedule_tables::picture_texts(&page(cadaddy_io::pdf_pictures::PICTURE_UNSURE_STYLE), None);
    assert_eq!((picture, sure), (all, 0));
    assert!(values.contains("WATER HEATER WH-2"));
}

/// Q6983: a plumbing fixture schedule's row naming equipment (`equipment.kind_by_row_words`: a
/// water valve) whose tag the scheduled equipment built is that equipment, set in its pipe: no
/// plumbing fixture besides it where the plumbing plan letters its tag (before: a fixture too,
/// hung on a wall with a fixture's waste and vent). A row naming equipment no plan placed (none
/// built by its tag) keeps its fixture, all the model has of it; a fixture's row is a fixture.
#[test]
fn a_schedule_row_naming_built_equipment_is_no_plumbing_fixture() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    for (tag, x) in [("XV", 100.0), ("C-1", 300.0), ("BQ-1", 500.0)] {
        s.execute("text", &json!({"at": [x, 100.0], "text": tag, "height": 2.0})).unwrap();
    }
    let hi = s.doc().unwrap().handseed;
    job.sheet_spans = vec![SheetSpan { sheet: "P-2".into(), lo, hi }];
    job.sheets = Some(json!({"sheets": [{"number": "P-2", "title": "FIRST FLOOR PLUMBING PLAN", "discipline": "P", "type": "plan"}]}));
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
        tag: "XV".into(),
        kind: "water_valve".into(),
        level: "Level 1".into(),
        min: [99.0, 99.0],
        max: [105.0, 103.0],
        title: "PLUMBING FIXTURE SCHEDULE".into(),
        ..Default::default()
    });
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let row = |tag: &str, fixture: &str| cadaddy_mepfix::fixture_schedule::ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        ..Default::default()
    };
    let rows = vec![row("XV", "WATER VALVE"), row("C-1", "WATER CLOSET"), row("BQ-1", "BOOSTER PUMP")];
    let sch = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows, extent: [0.0; 4], ..Default::default() };
    assert_eq!(equipment_rows_built(&s, &sch), BTreeMap::from([("XV".to_string(), "water_valve")]));
    let mut schedule = Some(sch);
    let (mut all, mut by_mark, mut read) = (Vec::new(), BTreeMap::new(), String::new());
    plumbing_fixtures_from_schedule(
        &mut s,
        &mut job,
        &mut schedule,
        &mut all,
        &mut by_mark,
        &mut read,
        true,
        &SheetViews::default(),
        &None,
        &TagPrefixRows::default(),
        1,
    )
    .unwrap();
    let mut fixtures: Vec<&str> = all.iter().filter(|d| d.kind == cadaddy_mepfix::kind::Kind::PlumbingFixtureWords).map(|d| d.tag.as_str()).collect();
    fixtures.sort_unstable();
    assert_eq!(fixtures, ["BQ-1", "C-1"], "{all:?}");
}
