//! The submittal size reader and the boxes it sizes, on made-up data sheets (Q6655).

use super::*;

fn vocab() -> Vocab {
    Vocab::load()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

fn sizes(text: &str) -> Vec<[f64; 3]> {
    dims_in(text, &vocab()).iter().filter_map(Dims::size_in).collect()
}

#[test]
fn the_rules_data_holds_the_word_lists() {
    let v = vocab();
    assert!(v.not_unit.contains("SHIPPING") && v.not_unit.contains("CURB"), "{v:?}");
    assert!(v.accessory.iter().any(|w| w == "CONTROLLER"), "{v:?}");
    assert!(v.generic.contains("UNIT"), "{v:?}");
    assert!(super::super::provenance::rule(RULE).basis.contains("approved submittal"));
}

#[test]
fn labelled_sizes_are_read_in_every_usual_form() {
    // Labels before their values, on one line.
    assert_eq!(sizes("HEIGHT 31.89 WIDTH 37.24 DEPTH 16.14"), vec![[31.89, 37.24, 16.14]]);
    // With colons, units and the metric echo.
    assert_eq!(sizes("Height: 31.89 in (810)   Width: 37.24 in (946)   Depth: 16.14 in (410)"), vec![[31.89, 37.24, 16.14]]);
    assert_eq!(sizes("Height (in)   31.89(810)\nWidth (in)   37.24(946)\nDepth (in)   16.14(410)"), vec![[31.89, 37.24, 16.14]]);
    // Letters after the values.
    assert_eq!(sizes("Dimensions   4.72\" H x 3.39\" W x 1.06\" D"), vec![[4.72, 3.39, 1.06]]);
    assert_eq!(sizes("CABINET 31-7/8\"H X 37-1/4\"W X 16\"D"), vec![[31.875, 37.25, 16.0]]);
    // An order the line gives, then the values.
    assert_eq!(sizes("Dimensions (W x D x H): 37.24 x 16.14 x 31.89"), vec![[31.89, 37.24, 16.14]]);
    assert_eq!(sizes("UNIT SIZE (HxWxD)\n31.89x37.24x16.14 in."), vec![[31.89, 37.24, 16.14]]);
    // A header row over its values.
    assert_eq!(sizes("WIDTH   DEPTH   HEIGHT\n37.24   16.14   31.89"), vec![[31.89, 37.24, 16.14]]);
    // Values before their labels; a length and a width are the long and short sides.
    assert_eq!(sizes("81.75\" LENGTH, 54\" WIDTH, 48\" HEIGHT"), vec![[48.0, 81.75, 54.0]]);
    // Millimetres and feet-inches.
    let mm = sizes("Height 810 mm  Width 946 mm  Depth 410 mm");
    assert!(mm.len() == 1 && close(mm[0][0], 31.89) && close(mm[0][1], 37.244) && close(mm[0][2], 16.142), "{mm:?}");
    assert_eq!(sizes("HEIGHT 2'-8\" WIDTH 3'-1\" DEPTH 1'-4\""), vec![[32.0, 37.0, 16.0]]);
}

#[test]
fn what_is_not_the_units_size_is_not_read() {
    // A shipping carton's, a piping length, an unlabelled triple, watts, a size with no height.
    assert!(sizes("Shipping Height 36 Shipping Width 40 Shipping Depth 19").is_empty());
    assert!(sizes("Min. Piping Length 25 ft   Total Piping Length 98 ft").is_empty());
    assert!(sizes("Dimensions (in) 19-11/16 x 19-11/16 x 7-15/16").is_empty());
    assert!(sizes("HEATER 1500 W x 240 V").is_empty());
    assert!(sizes("WIDTH 37.24 DEPTH 16.14").is_empty());
    // A curb's line is the curb's.
    assert!(sizes("ROOF CURB - 49.5\" Width, 75\" Length, 30\" Supply Height").is_empty());
}

#[test]
fn a_curbs_height_is_read_and_a_weight_is_not() {
    let v = vocab();
    let c = curb_in("CURB & SUPPORTS\n  ROOF CURB - 49.5\" Width, 75\" Length, 30\" Supply Height, Insulated.", &v).unwrap();
    assert!(close(c.height_in, 30.0) && c.plan_in == Some([75.0, 49.5]), "{c:?}");
    assert!(close(curb_in("SET ON A 14\" HIGH ROOF CURB", &v).unwrap().height_in, 14.0));
    assert!(close(curb_in("CURB HEIGHT: 18", &v).unwrap().height_in, 18.0));
    assert_eq!(curb_in("Weight: 2110 lbs./146 curb", &v), None);
    assert_eq!(curb_in("NO CURB BY THIS SUPPLIER", &v), None);
}

#[test]
fn tags_are_matched_as_pages_write_them() {
    assert_eq!(canon("hp 9").as_deref(), Some("HP-9"));
    assert_eq!(canon("HP9").as_deref(), Some("HP-9"));
    assert_eq!(canon("MAU-4A").as_deref(), Some("MAU-4A"));
    assert_eq!(canon("12"), None);
    let t = tags_named("Unit Tags:   CU/AHU-6\nTag #: QH 9, ERV-2\nMOTOR: 3/4 HP 7 PH", &vocab().not_tag);
    assert!(!t.contains("HP-7") && !t.contains("PH-7"), "a horsepower is no tag: {t:?}");
    for want in ["CU-6", "AHU-6", "QH-9", "ERV-2"] {
        assert!(t.contains(want), "{want}: {t:?}");
    }
}

fn unit(tag: &str, words: &[&str]) -> Unit {
    Unit { tag: tag.into(), words: words.iter().map(|w| w.to_string()).collect(), ..Unit::default() }
}

const PAGE: &str = "\n";

#[test]
fn a_tags_pages_give_it_their_size_and_an_accessorys_is_not_taken() {
    let text = [
        "--- page 1 of 3 ---\nSUBMITTAL COVER - PROJECT A\nX NO EXCEPTIONS TAKEN\nUnit Tags: HP-9",
        "--- page 2 of 3 ---\nOUTDOOR UNIT DATA\nHeight 31.89 Width 37.24 Depth 16.14",
        "--- page 3 of 3 ---\nWIRELESS CONTROLLER (OPTIONAL)\nDimensions   4.72\" H x 3.39\" W x 1.06\" D",
    ]
    .join(PAGE);
    let got = from_text(&text, "Made-up Heat Pumps.pdf", &[unit("HP-9", &["HEAT", "PUMP"])], &vocab());
    let s = got.get("HP-9").unwrap();
    assert_eq!(s.size_in, Some([31.89, 37.24, 16.14]));
    assert_eq!(s.source, "submittal Made-up Heat Pumps.pdf p.2 (no exceptions taken)");
    // A page naming another unit is that unit's.
    let text = format!("{text}\n--- page 4 of 4 ---\nTAG: CU-8\nHeight 50 Width 50 Depth 50");
    let got = from_text(&text, "x.pdf", &[unit("HP-9", &[]), unit("CU-8", &[])], &vocab());
    assert_eq!(got.get("HP-9").unwrap().size_in, Some([31.89, 37.24, 16.14]));
    assert_eq!(got.get("CU-8").unwrap().size_in, Some([50.0, 50.0, 50.0]));
}

#[test]
fn a_unit_named_by_its_model_number_and_one_of_two_on_a_page_by_its_words() {
    let mut u = unit("MAU-4", &["MAKEUP", "AIR"]);
    u.models.insert("QX-7200".into());
    let text = "--- page 1 of 1 ---\nMODEL QX-7200\nHeight 40 Width 90 Depth 60";
    assert_eq!(from_text(text, "a.pdf", &[u], &vocab()).get("MAU-4").unwrap().size_in, Some([40.0, 90.0, 60.0]));
    // A split system's two sections on one sheet: each unit by the words its schedule gives.
    let text = "--- page 1 of 1 ---\nTag: CU/AHU-6\nOUTDOOR CONDENSING SECTION\nHeight 31 Width 37 Depth 16\n\n\n\nINDOOR AIR HANDLER SECTION\nHeight 49 Width 21 Depth 22";
    let got = from_text(text, "a.pdf", &[unit("CU-6", &["CONDENSING", "OUTDOOR"]), unit("AHU-6", &["AIR", "HANDLER"])], &vocab());
    assert_eq!(got.get("CU-6").unwrap().size_in, Some([31.0, 37.0, 16.0]));
    assert_eq!(got.get("AHU-6").unwrap().size_in, Some([49.0, 21.0, 22.0]));
}

#[test]
fn a_submittal_sent_back_gives_nothing() {
    let text = "--- page 1 of 1 ---\nX REVISE AND RESUBMIT\nTAG HP-9\nHeight 31.89 Width 37.24 Depth 16.14";
    assert!(from_text(text, "a.pdf", &[unit("HP-9", &[])], &vocab()).is_empty());
}

fn equipment(tag: &str, kind: &str, min: [f64; 2], max: [f64; 2], h_ft: f64, outline: &str, height: &str) -> MepEquipment {
    let mut e = MepEquipment { tag: tag.into(), kind: kind.into(), level: "Roof".into(), min, max, height_ft: h_ft, ..MepEquipment::default() };
    e.sources.insert("outline".into(), outline.into());
    e.sources.insert("height".into(), height.into());
    e.properties.insert("STATUS".into(), "inferred".into());
    e
}

#[test]
fn a_box_takes_its_submittals_size_and_its_curb_and_keeps_the_schedules_beside_it() {
    // A rule-sized heat pump on its stand, a schedule-sized unit on its curb (12 units a foot).
    let mut hp = equipment(
        "HP-9",
        "heat_pump",
        [0.0, 0.0],
        [36.0, 36.0],
        3.0,
        "no outline by its tag: the usual size of its kind (rules data) at its tag",
        "rule: the usual height of its kind",
    );
    hp.bottom_ft = 1.5;
    hp.properties.insert("SUPPORT".into(), "equipment stand 1.50 ft".into());
    let mut stand = equipment("HP-9 STAND", "equipment_stand", [0.0, 0.0], [36.0, 36.0], 1.5, "", "M-ROOF-STAND");
    stand.properties.insert("UNIT".into(), "HP-9".into());
    let mut mau = equipment("MAU-4", "rtu", [100.0, 0.0], [210.7, 96.0], 4.5, "no outline by its tag: the schedule's size at its tag", "schedule");
    mau.bottom_ft = 14.0 / 12.0;
    mau.properties.insert("STATUS".into(), "derived".into());
    let mut curb = equipment("MAU-4 CURB", "roof_curb", [100.0, 0.0], [210.7, 96.0], 14.0 / 12.0, "", "M-ROOF-CURB");
    curb.properties.insert("UNIT".into(), "MAU-4".into());
    let mut eq = vec![hp, stand, mau, curb];
    let before = basis_counts(&eq);
    assert_eq!((before.get("rule"), before.get("schedule")), (Some(&1), Some(&1)));
    let mut got = BTreeMap::new();
    got.insert(
        "HP-9".to_string(),
        Submitted { size_in: Some([31.89, 37.24, 16.14]), curb: None, source: "submittal a.pdf p.2".into(), conn: None, row: String::new() },
    );
    got.insert(
        "MAU-4".to_string(),
        Submitted {
            size_in: Some([48.0, 81.75, 54.0]),
            curb: Some(Curb { height_in: 30.0, plan_in: None }),
            source: "submittal b.pdf p.3 (no exceptions taken)".into(),
            conn: None,
            row: String::new(),
        },
    );
    let a = apply(&mut eq, &got, 12.0);
    assert_eq!((a.resized.len(), a.curbs, a.changed.len()), (2, 1, 4), "{a:?}");
    let [hp, stand, mau, curb] = [&eq[0], &eq[1], &eq[2], &eq[3]];
    // The heat pump: 37.24 x 16.14 x 31.89 in about its centre, derived, its basis the page.
    assert!(close(hp.max[0] - hp.min[0], 37.24) && close(hp.max[1] - hp.min[1], 16.14) && close(hp.height_ft * 12.0, 31.89), "{hp:?}");
    assert!(close((hp.min[0] + hp.max[0]) / 2.0, 18.0) && close((hp.min[1] + hp.max[1]) / 2.0, 18.0));
    assert_eq!(hp.properties.get("SIZE_BASIS").map(String::as_str), Some("submittal a.pdf p.2"));
    assert_eq!(hp.properties.get("STATUS").map(String::as_str), Some("derived"));
    assert!(hp.properties.get("BASIS").is_some_and(|b| b.starts_with(RULE)), "{hp:?}");
    assert!(hp.corrections.is_empty(), "a rule's size is no design value: {:?}", hp.corrections);
    assert_eq!(size_basis(hp), "submittal");
    // Its stand follows it, at its own height (the submittal gives none).
    assert_eq!((stand.min, stand.max), (hp.min, hp.max));
    assert!(close(hp.bottom_ft, 1.5));
    // The unit: the substitution's size on a 30 in curb; the schedule's size kept as the design value.
    assert!(close(mau.max[0] - mau.min[0], 81.75) && close(mau.max[1] - mau.min[1], 54.0) && close(mau.height_ft, 4.0), "{mau:?}");
    assert!(close(curb.height_ft, 2.5) && close(mau.bottom_ft, 2.5), "{curb:?} {mau:?}");
    assert_eq!(curb.properties.get("STATUS").map(String::as_str), Some("derived"));
    let c = mau.corrections.iter().find(|c| c.key == "size").unwrap();
    assert!(c.design.starts_with("110.7 W x 96 D x 54 H in (the schedule's size)") && c.corrected == "81.75 W x 54 D x 48 H in", "{c:?}");
    assert!(c.reason.contains("b.pdf p.3") && c.rule.starts_with(RULE), "{c:?}");
    assert_eq!(mau.properties.get("SIZE_WAS").map(String::as_str), Some("110.7 W x 96 D x 54 H in (schedule)"));
    let after = basis_counts(&eq);
    assert_eq!(after.get("submittal"), Some(&2));
    // Again: nothing more changes; the boxes are their submittal's size.
    let again = apply(&mut eq, &got, 12.0);
    assert_eq!((again.resized.len(), again.confirmed), (0, 2));
}

#[test]
fn hostile_text_does_not_panic() {
    let v = vocab();
    for t in ["", "x", "X X X", "HEIGHT", "HEIGHT 1e999 WIDTH NaN DEPTH -4", "1/0 x 0/0 x 3", "(((", "''\"\"", "H:", "--- page ", "--- page x\n"] {
        let _ = dims_in(t, &v);
        let _ = curb_in(t, &v);
        let _ = from_text(t, "a.pdf", &[unit("HP-9", &[])], &v);
        let _ = tags_named(t, &v.not_tag);
    }
    let long = "HEIGHT 1 ".repeat(10_000);
    let _ = dims_in(&long, &v);
}

#[test]
fn a_file_is_read_when_its_name_calls_the_units_kind_or_its_pages_name_it() {
    let v = vocab();
    let eq = vec![MepEquipment { tag: "HP-9".into(), kind: "heat_pump".into(), title: "HEAT PUMP SCHEDULE".into(), ..MepEquipment::default() }];
    let us = units(&eq, &v);
    assert!(relevant("/subs/Split Systems/Rev 1-0/Submittal 0101.pdf", &us));
    assert!(relevant("/subs/Mechanical/Heat Pumps.pdf", &us));
    assert!(!relevant("/subs/Concrete Mix/Rev 1-0/Submittal 0101.pdf", &us));
    assert!(names_a_unit("--- page 1 of 2 ---\nUnit Tags: HP-9", &us, &v));
    assert!(!names_a_unit("--- page 1 of 2 ---\nUnit Tags: HP-19", &us, &v));
    assert!(!names_a_unit("--- page 1 of 2 ---\nFAN MOTOR 1/2 HP 9 AMPS", &us, &v), "a horsepower is no tag");
}

#[test]
fn a_split_systems_sheet_gives_each_section_to_its_unit_through_the_pairing() {
    // The schedule: QH-5 (another maker's model than the sheet's: a substitution) serves FC-9;
    // the sheet names only the fan coils (`FC 9,10,&12`) and its two sections side by side.
    let mut hp = MepEquipment { tag: "QH-5".into(), kind: "heat_pump".into(), ..MepEquipment::default() };
    hp.properties.insert("SERVES".into(), "FC-9".into());
    hp.properties.insert("MODEL".into(), "OLD-1234".into());
    let fc = MepEquipment { tag: "FC-9".into(), kind: "fan_coil_unit".into(), ..MepEquipment::default() };
    let us = units(&[hp, fc], &vocab());
    let text = [
        "--- page 1 of 2 ---
SUBMITTAL COVER - PROJECT A
X NO EXCEPTIONS TAKEN",
        "--- page 2 of 2 ---
Single Zone Heat Pump System   FC 9,10,&12
Outdoor Model: NEW-777
Indoor Model: NEW-778
Job Data:





         Outdoor - Heat Pump   Indoor - Heat Pump
         Pipe Size   in (mm)   3/8in(9.52mm)   Indoor Unit   Airflow   CFM   900
         Refrigerant Type   R-1   Height   in (mm)   44.5(1130)
         Charge   lbs (kg)   7(3)   Width   in (mm)   20.5(521)
         Face Area   Sq. Ft.   4
         0.7(65)   Depth   in (mm)   19.5(495)
         Shipping Height   in (mm)   23(584)
         Fins per inch   19
Circuits   6
Model   ABC123



         Sound Pressure   dB(A)   60   SEER2   16
         Height   in (mm)   30.5(775)   EER2   10
         Width   in (mm)   36.5(927)   Heating Capacity   36000
         Depth   in (mm)   15.5(394)   Heating Range   6700~41300
         Shipping Height   in (mm)   34(864)",
    ]
    .join(
        "
",
    );
    let got = from_text(&text, "Made-up Split Systems.pdf", &us, &vocab());
    assert_eq!(got.get("FC-9").and_then(|s| s.size_in), Some([44.5, 20.5, 19.5]), "{got:?}");
    assert_eq!(got.get("QH-5").and_then(|s| s.size_in), Some([30.5, 36.5, 15.5]), "{got:?}");
    // A sheet headed as the outdoor section's: not the indoor unit's.
    let text = "--- page 1 of 1 ---
Outdoor Unit Heat Pump System
FC-9/QH-5




Height 21 Width 31 Depth 13";
    let got = from_text(text, "a.pdf", &us, &vocab());
    assert_eq!((got.get("QH-5").and_then(|s| s.size_in), got.get("FC-9")), (Some([21.0, 31.0, 13.0]), None), "{got:?}");
}

#[test]
fn a_through_wall_units_sheet_its_overall_size_and_not_its_cut_out_or_carton() {
    // Curly inch marks, a fraction after its whole number, an order in brackets; the cut-out and
    // the packed carton are not the unit.
    let text = "Sleeve Dimensions (H x W x D)   15\u{201D} x 40\u{201D} x 12 3/4\u{201D} (all models)\n\
                Dimensions with Front (H x W x D)   15\u{201D} x 40\u{201D} x 20 1/2\u{201D} (all models)\n\
                Cut Out Dimensions (H x W x D)   15 1/4\u{201D} x 40 1/4\u{201D} x 30\u{201D}\n\
                Dimensions with Packaging (H x W x D)   17\" x 43\" x 24\"";
    let s = sizes(text);
    assert_eq!(s, vec![[15.0, 40.0, 12.75], [15.0, 40.0, 20.5]], "{s:?}");
    let got = from_text(&format!("--- page 1 of 1 ---\nPLAN DESIGNATION   QX-1\n{text}"), "a.pdf", &[unit("QX-1", &[])], &vocab());
    assert_eq!(got.get("QX-1").and_then(|s| s.size_in), Some([15.0, 40.0, 20.5]), "the largest: the unit with its front");
    // A list of a tag's numbers.
    let t = tags_named("Unit Tags: QF-1, 2, 3, RV-1, 2", &vocab().not_tag);
    for want in ["QF-1", "QF-2", "QF-3", "RV-1", "RV-2"] {
        assert!(t.contains(want), "{want}: {t:?}");
    }
}

#[test]
fn a_submittal_giving_only_the_curb_sets_the_curb_and_keeps_the_unit() {
    let mut unit_box =
        equipment("MAU-4", "rtu", [0.0, 0.0], [96.0, 60.0], 4.5, "outline: the plan's outline by its tag", "rule: the usual height of its kind");
    unit_box.bottom_ft = 14.0 / 12.0;
    let mut curb = equipment("MAU-4 CURB", "roof_curb", [0.0, 0.0], [96.0, 60.0], 14.0 / 12.0, "", "M-ROOF-CURB");
    curb.properties.insert("UNIT".into(), "MAU-4".into());
    let mut eq = vec![unit_box, curb];
    let text = "--- page 1 of 1 ---\nUnit Tags: MAU-4\nROOF CURB - 49.5\" Width, 75\" Length, 30\" Supply Height, Insulated.";
    let got = from_text(text, "a.pdf", &[unit("MAU-4", &[])], &vocab());
    let s = got.get("MAU-4").unwrap();
    assert_eq!((s.size_in, s.curb.map(|c| c.height_in)), (None, Some(30.0)));
    let a = apply(&mut eq, &got, 12.0);
    assert_eq!((a.resized.len(), a.curbs), (0, 1));
    assert!(close(eq[0].max[0] - eq[0].min[0], 96.0) && close(eq[0].height_ft, 4.5), "the unit as it was: {:?}", eq[0]);
    assert!(close(eq[0].bottom_ft, 2.5) && close(eq[1].height_ft, 2.5), "{eq:?}");
    assert!(close(eq[1].max[0] - eq[1].min[0], 75.0) && close(eq[1].max[1] - eq[1].min[1], 49.5), "the curb's own plan size: {:?}", eq[1]);
}

#[test]
fn a_size_far_off_the_box_is_another_products_and_not_taken() {
    // A page naming the tag gives a part's size (a breaker's, 7 in tall) for a 30 x 26 x 36 in unit.
    let mut eq = vec![equipment("QR-1", "range", [0.0, 0.0], [30.0, 26.0], 3.0, "rules data: its kind's usual box", "rules data")];
    let mut got = BTreeMap::new();
    got.insert(
        "QR-1".to_string(),
        Submitted { size_in: Some([7.39, 4.18, 3.86]), curb: None, source: "submittal x.pdf p.67".into(), conn: None, row: String::new() },
    );
    let a = apply(&mut eq, &got, 12.0);
    assert_eq!((a.resized.len(), a.refused.len(), a.changed.len()), (0, 1, 0), "{a:?}");
    assert!(a.refused[0].source.contains("not taken"), "{a:?}");
    assert!(close(eq[0].max[0] - eq[0].min[0], 30.0) && close(eq[0].height_ft, 3.0), "{:?}", eq[0]);
}

#[test]
fn a_page_labelled_for_other_units_is_not_the_unit_befores() {
    let text = [
        "--- page 1 of 3 ---\nX NO EXCEPTIONS TAKEN\nUnit Tags: QF-1, 2, RV-1, 2",
        "--- page 2 of 3 ---\nMark: QF-1, 2\nHeight 14 Width 15 Depth 16",
        "--- page 3 of 3 ---\nMark: RV-1, 2\nHood Height 16 Width 28 Length 36",
    ]
    .join("\n");
    let got = from_text(&text, "a.pdf", &[unit("QF-1", &[]), unit("QF-2", &[])], &vocab());
    assert_eq!(got.get("QF-1").and_then(|s| s.size_in), Some([14.0, 15.0, 16.0]), "{got:?}");
    assert_eq!(got.get("QF-2").and_then(|s| s.size_in), Some([14.0, 15.0, 16.0]), "{got:?}");
    let l = labelled_tags("Job: Project A\nMark: RV-1, 2\nTag #:", &vocab().not_tag).unwrap();
    assert!(l.contains("RV-1") && l.contains("RV-2") && l.len() == 2, "{l:?}");
    assert_eq!(labelled_tags("Tag #:\nMarket data 12", &vocab().not_tag), None);
}

/// Q6751: a split system's approved submittal gives its refrigerant connections' sizes to both
/// sections (the sheet names one, its pair is on it too); a page that only follows the unit's
/// (an indoor sheet with a misprinted size) doesn't override the page naming it. A submittal
/// sent back gives nothing.
#[test]
fn a_split_systems_submittal_gives_its_line_sets_connection_sizes() {
    let mut cu = MepEquipment { tag: "CU-7".into(), kind: "heat_pump".into(), ..MepEquipment::default() };
    cu.properties.insert("SERVES".into(), "FC-7".into());
    cu.properties.insert("NOMINAL".into(), "3".into());
    let fc = MepEquipment { tag: "FC-7".into(), kind: "fan_coil_unit".into(), ..MepEquipment::default() };
    let us = units(&[cu.clone(), fc.clone()], &vocab());
    let text = "--- page 1 of 3 ---
SUBMITTAL COVER - PROJECT A
X NO EXCEPTIONS TAKEN
--- page 2 of 3 ---
Outdoor - Heat Pump   CU-7
Piping Lift   ft (m)   98.42(30)   Number of Fan Speeds   4
Pipe Connection Size - Liquid   in (mm)   3/8in(9.52mm)   Indoor Unit   Airflow   CFM   1100~800
Pipe Connection Size - Suction   in (mm)   3/4in(19mm)   Sound Pressure   dB(A)   25
--- page 3 of 3 ---
Indoor features
•Pipe Connection Size - Liquid: 1/4in (6.35mm)
•Pipe Connection Size - Suction: 1/2in (9.52mm)";
    let got = from_text(text, "Made-up Split Systems.pdf", &us, &vocab());
    for tag in ["CU-7", "FC-7"] {
        let c = got.get(tag).and_then(|s| s.conn.clone());
        let Some((c, from)) = c else { panic!("{tag}: {got:?}") };
        assert_eq!((c.liquid_in, c.suction_in), (Some(0.375), Some(0.75)), "{tag}");
        assert!(from.contains("Made-up Split Systems.pdf p.2") && from.contains("no exceptions taken"), "{from}");
        assert_eq!(got.get(tag).and_then(|s| s.size_in), None, "no box size on these pages");
    }
    // Onto the units, then the line set's sizes: the submittal's, not the capacity table's.
    let mut eq = vec![cu, fc];
    let conns: BTreeMap<String, (super::super::refrigsize::Conn, String)> =
        got.iter().filter_map(|(t, s)| s.conn.clone().map(|c| (t.clone(), c))).collect();
    assert_eq!(super::super::refrigsize::apply(&mut eq, &conns), 2);
    // Nothing to resize: the boxes stay as they are.
    let a = apply(&mut eq, &got, 12.0);
    assert_eq!((a.resized.len(), a.changed.len()), (0, 0), "{a:?}");
    let words = super::super::refrigsize::Words::load();
    let (s, l) = super::super::refrigsize::line_sizes(&eq[0], &eq[1], &words);
    assert_eq!((s.size_in, s.source, l.size_in, l.source), (0.75, "submittal", 0.375, "submittal"));
    // Sent back: nothing.
    let back = text.replace("X NO EXCEPTIONS TAKEN", "X REVISE AND RESUBMIT");
    assert!(from_text(&back, "a.pdf", &us, &vocab()).is_empty());
}

/// Q6751: a heat pump the build has put on an estimated power circuit (a conduit system) is
/// still mechanical equipment, so its submittal sizes it; a panel stays electrical, and a unit on
/// a pipe system keeps that system's trade.
#[test]
fn a_units_power_circuit_does_not_make_it_electrical_equipment() {
    use cadaddy_walk3d::{MepKind, MepSystem};
    let system = |name: &str, kind: MepKind| MepSystem {
        name: name.into(),
        layer: String::new(),
        kind,
        size_in: [1.0, 0.0],
        bottom_ft: 0.0,
        show: true,
        duct_type: None,
        color_index: 0,
    };
    let mut sp = BuildingSpec::default();
    sp.mep.systems.push(system("E-CIRCUIT", MepKind::Conduit));
    sp.mep.systems.push(system("DOMESTIC HOT WATER", MepKind::Pipe));
    let on = |tag: &str, kind: &str, systems: &[&str]| MepEquipment {
        tag: tag.into(),
        kind: kind.into(),
        systems: systems.iter().map(|s| s.to_string()).collect(),
        ..MepEquipment::default()
    };
    assert_eq!(own_trade(&sp, &on("QH-4", "heat_pump", &["E-CIRCUIT"])), super::super::elemtrade::MECHANICAL);
    assert_eq!(own_trade(&sp, &on("QS-1", "split_system", &["E-CIRCUIT"])), super::super::elemtrade::MECHANICAL);
    assert_eq!(own_trade(&sp, &on("PNL-1", "panelboard", &["E-CIRCUIT"])), super::super::elemtrade::ELECTRICAL);
    assert_eq!(own_trade(&sp, &on("QW-1", "tank", &["DOMESTIC HOT WATER", "E-CIRCUIT"])), super::super::elemtrade::PLUMBING);
}

/// A unit as the spec's equipment gives it (its kind, its schedule's title, its row).
fn spec_unit(tag: &str, kind: &str, title: &str, props: &[(&str, &str)]) -> MepEquipment {
    let mut e = MepEquipment { tag: tag.into(), kind: kind.into(), title: title.into(), ..MepEquipment::default() };
    for (k, v) in props {
        e.properties.insert((*k).into(), (*v).into());
    }
    e
}

/// Q6814: a through-wall unit's data table gives its wall sleeve's size and the unit's own. The
/// sleeve's row is the sleeve's, even where the words round it tie it to the unit (here the
/// schedule's `THROUGH WALL` meets the row's `WALL SLEEVE`): the unit takes its own row, and
/// says which. A unit that is itself a sleeve takes the sleeve's row.
#[test]
fn a_sleeve_or_grille_row_is_the_parts_size_not_the_units() {
    let v = vocab();
    let ptac = spec_unit("QT-1", "ptac", "PACKAGED TERMINAL AIR CONDITIONER SCHEDULE", &[("TYPE", "THROUGH WALL")]);
    let us = units(&[ptac], &v);
    for (table, row) in [
        // Each row labelled, the unit's first.
        (
            "Net Weight (lbs.)   96\nUnit Dimensions (H x W x D)   15\u{201D} x 40\u{201D} x 20\u{201D}\nWall Sleeve Dimensions (H x W x D)   15\u{201D} x 40\u{201D} x 12 1/2\u{201D}",
            "UNIT DIMENSIONS (H X W X D)",
        ),
        // The sleeve's first, then the unit's with its front, then the outdoor grille's.
        (
            "Net Weight (lbs.)   96\nWall Sleeve Dimensions (H x W x D)   15\" x 40\" x 12 1/2\"\nDimensions with Front (H x W x D)   15\" x 40\" x 20\"\nOutdoor Grille Size (H x W x D)   15 x 40 x 28",
            "DIMENSIONS WITH FRONT (H X W X D)",
        ),
    ] {
        let text = format!("--- page 1 of 1 ---\nPLAN DESIGNATION   QT-1\nPHYSICAL DATA\n{table}");
        let got = from_text(&text, "Made-up PTACs.pdf", &us, &v);
        let s = got.get("QT-1").unwrap_or_else(|| panic!("{got:?}"));
        assert_eq!(s.size_in, Some([15.0, 40.0, 20.0]), "the unit's row, not the sleeve's or the grille's: {table}");
        assert_eq!(s.row, row);
    }
    // A sleeve scheduled as its own piece takes the sleeve's row.
    let sleeve = units(&[spec_unit("WS-1", "wall_sleeve", "WALL SLEEVE SCHEDULE", &[])], &v);
    let text = "--- page 1 of 1 ---\nTAG: WS-1\nUnit Dimensions (H x W x D)   15 x 40 x 20\nWall Sleeve Dimensions (H x W x D)   15 x 40 x 12.5";
    assert_eq!(from_text(text, "a.pdf", &sleeve, &v).get("WS-1").and_then(|s| s.size_in), Some([15.0, 40.0, 12.5]));
    // The row it was sized from is on the box and in the listing.
    let mut eq = vec![MepEquipment {
        tag: "QT-1".into(),
        kind: "ptac".into(),
        level: "L1".into(),
        min: [0.0, 0.0],
        max: [40.0, 12.5],
        height_ft: 15.0 / 12.0,
        ..MepEquipment::default()
    }];
    let got = from_text("--- page 1 of 1 ---\nTAG: QT-1\nDimensions with Front (H x W x D)   15 x 40 x 20", "Made-up PTACs.pdf", &us, &v);
    let a = apply(&mut eq, &got, 12.0);
    assert_eq!(a.resized.first().map(|r| r.row.as_str()), Some("DIMENSIONS WITH FRONT (H X W X D)"), "{a:?}");
    assert_eq!(eq[0].properties.get("SIZE_ROW").map(String::as_str), Some("DIMENSIONS WITH FRONT (H X W X D)"));
    assert_eq!(listed(&a)[0]["row"], "DIMENSIONS WITH FRONT (H X W X D)");
}

/// Q6814: a louver's tag (`L-5`) read off a split system's dimension table (its `L5` column) is
/// not the louver's: the file is about other products (its name ties it to the heat pumps) and its
/// pages don't name a louver. It is listed as refused; the heat pump keeps its size, and the
/// louver takes its own submittal's.
#[test]
fn a_tag_in_another_products_submittal_does_not_size_the_unit() {
    let v = vocab();
    let us = units(
        &[
            spec_unit("QH-1", "heat_pump", "HEAT PUMP SCHEDULE", &[]),
            spec_unit("L-5", "louver", "LOUVER SCHEDULE", &[("SIZE", "12 x 8")]),
            spec_unit("L-6", "louver", "LOUVER SCHEDULE", &[]),
        ],
        &v,
    );
    let split = [
        "--- page 1 of 2 ---\nSUBMITTAL COVER - PROJECT A\nX NO EXCEPTIONS TAKEN\nUnit Tags: QH-1",
        "--- page 2 of 2 ---\nTag: QH-1\nOUTDOOR UNIT DIMENSIONS\nW   D   H   L5   L6\nHeight 22.5 Width 33.5 Depth 13.25",
    ]
    .join(PAGE);
    // Its folder ties it to the heat pumps; the file's own name says nothing.
    let (got, refused) = read_text(&split, "Submittal 0101.pdf", "/subs/Split Systems/Rev 1-0/Submittal 0101.pdf", &us, &v);
    assert_eq!(got.get("QH-1").and_then(|s| s.size_in), Some([22.5, 33.5, 13.25]), "{got:?}");
    assert!(!got.contains_key("L-5") && !got.contains_key("L-6"), "{got:?}");
    let why: Vec<&str> = refused.iter().map(|r| r.tag.as_str()).collect();
    assert_eq!(why, ["L-5", "L-6"], "{refused:?}");
    assert!(refused[0].source.contains("another product's") && refused[0].source.contains("p.2"), "{refused:?}");
    // The same page naming a louver is the louver's (a combined submittal).
    let named = split.replace("OUTDOOR UNIT DIMENSIONS", "LOUVER L-5 DIMENSIONS");
    let (got, _) = read_text(&named, "Submittal 0101.pdf", "/subs/Split Systems/Rev 1-0/Submittal 0101.pdf", &us, &v);
    assert!(got.contains_key("L-5"), "{got:?}");
    // The louvers' own submittal sizes them.
    let louvers = "--- page 1 of 1 ---\nX NO EXCEPTIONS TAKEN\nMark: L-5\nHeight 8 Width 12 Depth 4";
    let (got, refused) = read_text(louvers, "Submittal 0102.pdf", "/subs/Louvers/Rev 1-0/Submittal 0102.pdf", &us, &v);
    assert_eq!((got.get("L-5").and_then(|s| s.size_in), refused.len()), (Some([8.0, 12.0, 4.0]), 0), "{got:?}");
    // A file whose name ties it to no unit (a light fixtures submittal whose fixture type is
    // `L-5`): the tag alone doesn't make its size the louver's, the page naming it must name a
    // louver; a heat pump its page calls one is still sized from it.
    let fixtures = "--- page 1 of 1 ---\nX NO EXCEPTIONS TAKEN\nTYPE L-5   LINEAR PENDANT\nHeight 3 Width 48 Depth 2";
    let (got, refused) = read_text(fixtures, "Submittal 0103.pdf", "/subs/Submittal 0103.pdf", &us, &v);
    assert!(got.is_empty() && refused.first().is_some_and(|r| r.tag == "L-5" && r.source.contains("no unit's product")), "{got:?} {refused:?}");
    let generic = "--- page 1 of 1 ---\nX NO EXCEPTIONS TAKEN\nUnit Tags: QH-1   HEAT PUMP\nHeight 22.5 Width 33.5 Depth 13.25";
    let (got, _) = read_text(generic, "Submittal 0104.pdf", "/subs/Submittal 0104.pdf", &us, &v);
    assert!(got.contains_key("QH-1"), "{got:?}");
}

/// Q6814: what the build wrote on a unit (where its size and line sizes came from, the size it
/// had) is not its schedule's row: a built model's louver whose basis names a split systems
/// submittal is not tied by it to every split systems (or `Submittal`) file.
#[test]
fn the_builds_own_notes_are_not_the_units_words() {
    let v = vocab();
    let built = spec_unit(
        "L-5",
        "louver",
        "LOUVER SCHEDULE",
        &[
            ("SIZE_BASIS", "submittal Made-up Split Systems.pdf p.8"),
            ("LINE_SIZES_FROM", "submittal Made-up Split Systems.pdf p.8"),
            ("SIZE_WAS", "30 W x 4 D x 18 H in (schedule)"),
            ("SIZE_ROW", "OUTDOOR UNIT DIMENSIONS"),
            ("BOX", "18 H x 30 W x 4 D in"),
            ("FINISH", "ANODIZED"),
        ],
    );
    let us = units(&[built], &v);
    let words = &us[0].words;
    assert!(words.contains("LOUVER") && words.contains("ANODIZED"), "{words:?}");
    for w in ["SUBMITTAL", "SPLIT", "OUTDOOR", "SCHEDULE"] {
        assert!(!words.contains(w), "{w} in {words:?}");
    }
    assert!(!relevant("/subs/Split Systems/Rev 1-0/Submittal 0101.pdf", &us));
}
