//! Equipment from schedules (Q262): the schedules read off the schedule sheets, each tagged item
//! placed as a sized box at its tag on the plans and joined to the runs that end at it, scored
//! against the fixtures' truth; plus hand-made sheets for kinds the fixtures don't draw (a rooftop
//! unit, fans, pumps) and hostile drawings.

use cadaddy_doc::{Common, Drawing, EntityKind, HAlign, Line, LwPolyline, Space, Text, VAlign};
use cadaddy_geom::{PolyVertex, Vec2, Vec3};
use cadaddy_mepfix::equip_reader::{
    self, EquipmentRead, SheetIn, kind_from_tag, kind_from_title, parse_height_note, parse_length_ft, parse_size, read_tables, scheduled, score,
    size_depth_in,
};
use cadaddy_mepfix::generate;
use cadaddy_mepfix::truth::{Level, Sheet, Truth};

const SEEDS: std::ops::RangeInclusive<u64> = 1..=8;

fn read(seed: u64) -> (Truth, EquipmentRead) {
    let set = generate(seed).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    let r = equip_reader::read_fixture_set(&set);
    (set.truth, r)
}

#[test]
fn schedules_are_read_cell_for_cell() {
    for seed in SEEDS {
        let (t, r) = read(seed);
        let sc = score(&r, &t);
        assert_eq!(sc.scheduled_found, sc.truth_tags, "seed {seed}: every scheduled tag");
        assert!(sc.kind_wrong.is_empty(), "seed {seed}: kinds {:?}", sc.kind_wrong);
        assert!(sc.cell_accuracy >= 0.99, "seed {seed}: cells {:.3}", sc.cell_accuracy);
        // Tables of things that aren't equipment are read but give no equipment.
        assert!(r.tables.iter().any(|t| t.title.contains("AIR DEVICE")), "seed {seed}: the air device schedule is a table");
        assert!(
            !r.scheduled.iter().any(|s| s.tag.starts_with("CD-") || s.tag.starts_with("WC-")),
            "seed {seed}: devices and fixtures aren't equipment"
        );
        // Every kind the set has, from its schedule's title.
        for k in ["ahu", "vav", "exhaust_fan", "condensing_unit", "water_heater", "gas_meter"] {
            assert!(r.scheduled.iter().any(|s| s.kind == k && s.kind_from == "title"), "seed {seed}: no {k}");
        }
        let ahu = r.scheduled.iter().find(|s| s.tag == "AHU-1").unwrap();
        let truth = t.equipment.iter().find(|e| e.tag == "AHU-1").unwrap();
        let [l, w, h] = ahu.size_ft.unwrap();
        let size = [truth.max_ft[0] - truth.min_ft[0], truth.max_ft[1] - truth.min_ft[1], truth.max_ft[2] - truth.min_ft[2]];
        assert!(
            (l - size[0]).abs() < 0.05 && (w - size[1]).abs() < 0.05 && (h - size[2]).abs() < 0.05,
            "seed {seed}: AHU size {l} {w} {h} vs {size:?}"
        );
        assert_eq!(ahu.cfm, truth.cfm, "seed {seed}: AHU CFM");
        let wh = r.scheduled.iter().find(|s| s.kind == "water_heater").unwrap();
        assert!(wh.round && wh.size_ft.is_some_and(|s| (s[2] - 5.0).abs() < 1e-9), "seed {seed}: the heater is a 5' tall cylinder");
    }
}

#[test]
fn equipment_is_placed_at_its_tag_at_size() {
    for seed in SEEDS {
        let (t, r) = read(seed);
        let sc = score(&r, &t);
        assert_eq!(sc.placed, sc.expected_placed, "seed {seed}: placed {} of {} (unplaced {:?})", sc.placed, sc.expected_placed, r.unplaced);
        assert!(sc.placed_wrong.is_empty(), "seed {seed}: wrong {:?}", sc.placed_wrong);
        assert!(sc.centre_err_max_ft < 0.25, "seed {seed}: centre off by {:.2} ft", sc.centre_err_max_ft);
        assert!(sc.footprint_iou_mean > 0.97, "seed {seed}: footprints {:.3}", sc.footprint_iou_mean);
        assert!(sc.z_err_mean_ft < 0.5, "seed {seed}: heights off by {:.2} ft on average", sc.z_err_mean_ft);
        // Standing kinds stand on their level, at their printed height.
        for p in r.placed.iter().filter(|p| ["ahu", "water_heater", "condensing_unit"].contains(&p.kind.as_str())) {
            let e = t.equipment.iter().find(|e| e.tag == p.tag).unwrap();
            assert!(
                (p.min_ft[2] - e.min_ft[2]).abs() < 1e-6 && (p.max_ft[2] - e.max_ft[2]).abs() < 0.05,
                "seed {seed}: {} z {:?} vs {:?}",
                p.tag,
                p.min_ft,
                e.min_ft
            );
            assert_eq!(
                (p.footprint_from.as_str(), p.height_from.as_str(), p.elevation_from.as_str()),
                ("outline", "schedule", "floor"),
                "seed {seed}: {}",
                p.tag
            );
        }
        // The roof fan has no plan in the set: it is reported, not guessed.
        assert!(r.unplaced.iter().any(|(tag, why)| tag == "EF-1" && why.contains("plan")), "seed {seed}: {:?}", r.unplaced);
    }
}

#[test]
fn equipment_is_joined_to_its_runs() {
    let (mut recall, mut precision) = (0.0, 0.0);
    for seed in SEEDS {
        let (t, r) = read(seed);
        let sc = score(&r, &t);
        eprintln!("seed {seed}: systems recall {:.2} precision {:.2}", sc.system_recall, sc.system_precision);
        assert!(sc.system_recall >= 0.75 && sc.system_precision >= 0.85, "seed {seed}: {:.2} / {:.2}", sc.system_recall, sc.system_precision);
        recall += sc.system_recall;
        precision += sc.system_precision;
        // Every terminal box is on supply air.
        let vavs: Vec<_> = r.placed.iter().filter(|p| p.kind == "vav").collect();
        let on_supply = vavs.iter().filter(|p| p.systems() == ["SA"]).count();
        assert!(on_supply * 10 >= vavs.len() * 9, "seed {seed}: {on_supply} of {} VAV boxes on SA only", vavs.len());
        // The air handlers take supply and return air.
        for p in r.placed.iter().filter(|p| p.kind == "ahu") {
            assert!(p.systems().contains(&"SA".to_string()), "seed {seed}: {} {:?}", p.tag, p.systems());
        }
        // The gas meter feeds gas; the condensing unit's refrigerant lines aren't drawn.
        assert_eq!(r.placed.iter().find(|p| p.kind == "gas_meter").map(|p| p.systems()), Some(vec!["G".to_string()]), "seed {seed}");
        assert_eq!(r.placed.iter().find(|p| p.kind == "condensing_unit").map(|p| p.connections.len()), Some(0), "seed {seed}");
    }
    let n = SEEDS.count() as f64;
    assert!(recall / n >= 0.85 && precision / n >= 0.93, "mean systems recall {:.2}, precision {:.2}", recall / n, precision / n);
}

#[test]
fn every_guess_is_flagged() {
    for seed in SEEDS {
        let (_, r) = read(seed);
        for p in &r.placed {
            assert!(["outline", "tag", "rule"].contains(&p.footprint_from.as_str()), "{}", p.tag);
            assert!(["schedule", "rule"].contains(&p.height_from.as_str()), "{}", p.tag);
            assert!(["floor", "run", "rule"].contains(&p.elevation_from.as_str()), "{}", p.tag);
            assert!((0.0..=1.0).contains(&p.confidence), "{}", p.tag);
            if p.height_from == "rule" {
                assert!(p.flags.iter().any(|f| f.contains("height not printed")), "seed {seed}: {} {:?}", p.tag, p.flags);
                assert!(p.confidence < 0.9, "seed {seed}: {}", p.tag);
            }
            if p.elevation_from == "rule" {
                assert!(p.flags.iter().any(|f| f.contains("hung")), "seed {seed}: {}", p.tag);
            }
        }
        let gm = r.placed.iter().find(|p| p.kind == "gas_meter").unwrap();
        assert_eq!(gm.height_from, "rule", "the meter's schedule prints no size");
        let vav = r.placed.iter().find(|p| p.kind == "vav").unwrap();
        assert!(vav.flags.iter().any(|f| f.contains("inlet")), "a VAV box's height comes from its inlet: {:?}", vav.flags);
        // The model's spec form carries the sources and the schedule.
        let v = gm.spec_json(0.0);
        assert_eq!(v["sources"]["height"], "rule");
        assert_eq!(v["properties"]["TAG"], "GM-1");
        assert_eq!(v["systems"][0], "G");
    }
}

#[test]
fn printed_values_parse() {
    let ft = |s: &str| parse_length_ft(s, false).unwrap();
    assert!((ft("12'-0\"") - 12.0).abs() < 1e-9);
    assert!((ft("8'-7 1/2\"") - (8.0 + 7.5 / 12.0)).abs() < 1e-9);
    assert!((ft("0'-6\"") - 0.5).abs() < 1e-9);
    assert!((ft("30\"") - 2.5).abs() < 1e-9);
    assert!((ft("2'") - 2.0).abs() < 1e-9);
    assert!((parse_length_ft("36", true).unwrap() - 3.0).abs() < 1e-9);
    for bad in ["", "x", "1/0\"", "-3'", "99999'", "NaN", "inf"] {
        assert_eq!(parse_length_ft(bad, false), None, "{bad}");
    }
    assert_eq!(parse_size("SIZE (L x W x H)", "14'-0\" x 5'-6\" x 7'-0\""), Some(([14.0, 5.5, 7.0], false)));
    assert_eq!(parse_size("SIZE (DIA x H)", "2'-0\" x 5'-0\""), Some(([2.0, 2.0, 5.0], true)));
    assert_eq!(parse_size("DIMENSIONS (IN)", "36 x 30 x 33"), Some(([3.0, 2.5, 2.75], false)));
    assert_eq!(parse_size("SIZE", "LARGE"), None);
    assert_eq!(parse_height_note("BOD @ 10'-6\""), Some(('B', 10.5)));
    assert_eq!(parse_height_note("B.O.D. 9'-0\" AFF"), Some(('B', 9.0)));
    assert_eq!(parse_height_note("TOD @ 11'-8\""), Some(('T', 11.0 + 8.0 / 12.0)));
    assert_eq!(parse_height_note("CL @ 8'-7 1/2\""), Some(('C', 8.0 + 7.5 / 12.0)));
    assert_eq!(parse_height_note("BOP @ 9'-6\""), Some(('B', 9.5)));
    assert_eq!(parse_height_note("24x14"), None);
    assert_eq!(size_depth_in("24x14"), Some(14.0));
    assert_eq!(size_depth_in("24\"x14\""), Some(14.0));
    assert_eq!(size_depth_in("12\"Ø"), Some(12.0));
    assert_eq!(size_depth_in("3/4\" HWR"), Some(0.75));
    for (tag, kind) in [
        ("AHU-1", "ahu"),
        ("RTU-2", "rtu"),
        ("VAV-1-03", "vav"),
        ("FPB-4", "vav"),
        ("EF-1", "exhaust_fan"),
        ("SF-2", "fan"),
        ("P-1", "pump"),
        ("HWP-2", "pump"),
        ("CP-1", "pump"),
        ("WH-1", "water_heater"),
        ("CU-1", "condensing_unit"),
        ("ACCU-3", "condensing_unit"),
        ("GM-1", "gas_meter"),
    ] {
        assert_eq!(kind_from_tag(tag), Some(kind), "{tag}");
    }
    assert_eq!(kind_from_tag("CD-2"), None);
    assert_eq!(kind_from_title("ROOFTOP UNIT SCHEDULE"), Some("rtu"));
    assert_eq!(kind_from_title("PACKAGED ROOFTOP AIR CONDITIONING UNITS"), Some("rtu"));
    assert_eq!(kind_from_title("PUMP SCHEDULE"), Some("pump"));
    assert_eq!(kind_from_title("FAN SCHEDULE"), Some("fan"));
    assert_eq!(kind_from_title("AIR DEVICE SCHEDULE"), Some(""));
    assert_eq!(kind_from_title("PLUMBING FIXTURE SCHEDULE"), Some(""));
    assert_eq!(kind_from_title("EQUIPMENT SCHEDULE"), None);
    // A heat pump is no pump, a fan coil unit no fan, a packaged terminal unit no rooftop unit
    // (the rules data's title words, before the reader's own).
    assert_eq!(kind_from_title("HEAT PUMP SCHEDULE"), Some("heat_pump"));
    assert_eq!(kind_from_title("FAN COIL UNIT SCHEDULE"), Some("fan_coil_unit"));
    assert_eq!(kind_from_title("PACKAGED TERMINAL AIR CONDITIONER SCHEDULE"), Some("ptac"));
    assert_eq!(kind_from_title("DEDICATED OUTDOOR AIR UNIT SCHEDULE"), Some("outdoor_air_unit"));
    // The `DOOR` of `OUTDOOR` is no door schedule's; a door or window schedule still is none.
    assert_eq!(kind_from_title("OUTDOOR AIR UNIT SCHEDULE"), Some("outdoor_air_unit"));
    assert_eq!(kind_from_title("DOOR SCHEDULE"), Some(""));
    assert_eq!(kind_from_title("DOORS AND FRAMES"), Some(""));
    assert_eq!(kind_from_title("WINDOW SCHEDULE"), Some(""));
    assert_eq!(kind_from_tag("HP-7"), Some("heat_pump"));
    assert_eq!(kind_from_tag("OAU-2"), Some("outdoor_air_unit"));
}

// ---- Hand-made sheets ---------------------------------------------------------------------------

fn add(d: &mut Drawing, layer: &str, kind: EntityKind) {
    d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, kind).unwrap();
}

fn text(d: &mut Drawing, layer: &str, at: [f64; 2], h: f64, s: &str) {
    let t = Text {
        insert: Vec3::new(at[0], at[1], 0.0),
        align_pt: None,
        height: h,
        value: s.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "STANDARD".into(),
        halign: HAlign::Left,
        valign: VAlign::Baseline,
    };
    add(d, layer, EntityKind::Text(t));
}

fn rect(d: &mut Drawing, layer: &str, a: [f64; 2], b: [f64; 2]) {
    let pts = [a, [b[0], a[1]], b, [a[0], b[1]]];
    let vertices = pts.iter().map(|p| PolyVertex { p: Vec2::new(p[0], p[1]), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
    add(d, layer, EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }));
}

fn line(d: &mut Drawing, layer: &str, a: [f64; 2], b: [f64; 2]) {
    add(d, layer, EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
}

/// A schedule table as drafters draw one: title, header cells on BORDER, body cells on TEXT.
fn table(d: &mut Drawing, at: [f64; 2], title: &str, rows: &[&[&str]]) {
    let (row_h, col_w, h) = (3.0, 14.0, 1.0);
    text(d, "TEXT", [at[0], at[1] + 1.0], 1.3, title);
    let mut y = at[1];
    for (i, r) in rows.iter().enumerate() {
        for (c, s) in r.iter().enumerate() {
            let x = at[0] + c as f64 * col_w;
            rect(d, if i == 0 { "BORDER" } else { "TEXT" }, [x, y - row_h], [x + col_w, y]);
            if !s.is_empty() {
                text(d, "TEXT", [x + 1.0, y - row_h + 1.0], h, s);
            }
        }
        y -= row_h;
    }
}

fn sheet(number: &str, discipline: &str, level: Option<&str>) -> Sheet {
    Sheet { number: number.into(), discipline: discipline.into(), level: level.map(str::to_string), scale: 0.125, ..Sheet::default() }
}

#[test]
fn a_rooftop_unit_fans_and_pumps_from_hand_made_sheets() {
    let mut sch = Drawing::default();
    table(
        &mut sch,
        [0.0, 100.0],
        "PACKAGED ROOFTOP UNIT SCHEDULE",
        &[
            &["MARK", "CFM", "TONS", "DIMENSIONS (IN)", "WEIGHT (LB)"],
            &["RTU-1", "4,000", "10", "120 x 72 x 54", "1850"],
            &["RTU-2", "2000", "5", "", "900"],
        ],
    );
    table(&mut sch, [0.0, 70.0], "FAN SCHEDULE", &[&["TAG", "TYPE", "CFM"], &["SF-1", "IN-LINE CABINET", "800"], &["EF-3", "ROOF UPBLAST", "350"]]);
    table(
        &mut sch,
        [0.0, 45.0],
        "PUMP SCHEDULE",
        &[&["TAG", "TYPE", "GPM", "SIZE (L x W x H)"], &["HWP-1", "BASE MOUNTED END SUCTION", "40", "3'-0\" x 1'-6\" x 2'-0\""]],
    );
    table(&mut sch, [80.0, 100.0], "AIR DEVICE SCHEDULE", &[&["TAG", "TYPE"], &["CD-1", "SQUARE DIFFUSER"]]);
    // Something that looks like a table but has no tag column.
    table(&mut sch, [80.0, 70.0], "NOTES", &[&["NO.", "NOTE"], &["1", "SEE SPECIFICATIONS"]]);
    let tables = read_tables(&sch, "M-602");
    assert_eq!(tables.len(), 4, "{tables:#?}");
    let items = scheduled(&tables);
    let kinds: Vec<(&str, &str)> = items.iter().map(|s| (s.tag.as_str(), s.kind.as_str())).collect();
    assert_eq!(kinds, [("RTU-1", "rtu"), ("RTU-2", "rtu"), ("SF-1", "fan"), ("EF-3", "exhaust_fan"), ("HWP-1", "pump")]);
    let rtu = items.first().unwrap();
    assert_eq!(rtu.cfm, Some(4000.0));
    assert_eq!(rtu.size_ft, Some([10.0, 6.0, 4.5]));
    assert_eq!(rtu.properties.get("WEIGHT (LB)").map(String::as_str), Some("1850"));

    // The roof plan: RTU-1 drawn, RTU-2 only tagged, SF-1 nowhere; a supply duct off RTU-1.
    let mut roof = Drawing::default();
    rect(&mut roof, "EQUIP", [120.0, 120.0], [240.0, 192.0]); // 10' x 6' in model inches
    text(&mut roof, "TEXT", [150.0, 150.0], 9.0, "RTU-1");
    text(&mut roof, "TEXT", [600.0, 600.0], 9.0, "RTU-2");
    line(&mut roof, "TEXT", [600.0, 600.0], [600.0, 640.0]);
    text(&mut roof, "TEXT", [300.0, 300.0], 9.0, "EF-3");
    let sh_sched = sheet("M-602", "M", None);
    let sh_roof = sheet("M-103", "M", Some("R"));
    let levels = [Level { name: "ROOF".into(), code: "R".into(), elevation_ft: 28.0 }];
    let r = equip_reader::read_equipment(&[SheetIn { sheet: &sh_sched, drawing: &sch }, SheetIn { sheet: &sh_roof, drawing: &roof }], &levels);
    let p = r.placed.iter().find(|p| p.tag == "RTU-1").unwrap();
    assert_eq!((p.kind.as_str(), p.level.as_str(), p.footprint_from.as_str(), p.height_from.as_str()), ("rtu", "R", "outline", "schedule"));
    assert!((p.min_ft[0] - 10.0).abs() < 1e-9 && (p.max_ft[1] - 16.0).abs() < 1e-9, "{:?} {:?}", p.min_ft, p.max_ft);
    assert!((p.min_ft[2] - 28.0).abs() < 1e-9 && (p.max_ft[2] - 32.5).abs() < 1e-9, "on the roof, 4'-6\" tall: {:?}", p.max_ft);
    assert!(p.flags.is_empty(), "{:?}", p.flags);
    // No outline at RTU-2's tag and no printed size: the usual size at the tag, flagged.
    let q = r.placed.iter().find(|p| p.tag == "RTU-2").unwrap();
    assert_eq!((q.footprint_from.as_str(), q.height_from.as_str()), ("rule", "rule"));
    assert!(q.confidence < 0.5 && q.flags.iter().any(|f| f.contains("no outline")) && q.flags.iter().any(|f| f.contains("no size")), "{q:?}");
    // EF-3 is tagged with nothing drawn near: placed at its tag.
    assert!(r.placed.iter().any(|p| p.tag == "EF-3" && p.footprint_from == "rule"));
    let unplaced: Vec<&str> = r.unplaced.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(unplaced, ["SF-1", "HWP-1"]);
}

/// A schedule as most offices draw one: grid lines on an annotation layer (each rule one long
/// line, the column rules stopping under a merged title row), body text on another layer, some
/// cells empty, columns of different widths.
fn grid_table(d: &mut Drawing, layer: &str, at: [f64; 2], title: &str, widths: &[f64], rows: &[&[&str]]) {
    let row_h = 3.0;
    let right = at[0] + widths.iter().sum::<f64>();
    let bottom = at[1] - row_h * rows.len() as f64;
    // The title row above the header, one merged cell.
    line(d, layer, [at[0], at[1] + row_h], [right, at[1] + row_h]);
    text(d, "M-ANNO-TEXT", [at[0] + 10.0, at[1] + 1.0], 1.3, title);
    for k in 0..=rows.len() {
        let y = at[1] - row_h * k as f64;
        line(d, layer, [at[0], y], [right, y]);
    }
    let mut x = at[0];
    for (c, w) in widths.iter().enumerate() {
        // The outer rules run up through the title row; the others stop at the header's top.
        line(d, layer, [x, bottom], [x, if c == 0 { at[1] + row_h } else { at[1] }]);
        for (i, r) in rows.iter().enumerate() {
            if let Some(s) = r.get(c).filter(|s| !s.is_empty()) {
                text(d, "M-ANNO-TEXT", [x + 0.5, at[1] - row_h * (i + 1) as f64 + 1.0], 1.0, s);
            }
        }
        x += w;
    }
    line(d, layer, [right, bottom], [right, at[1] + row_h]);
}

#[test]
fn line_grid_schedules_and_outlines_on_any_layer() {
    let mut sch = Drawing::default();
    let header: &[&str] = &["MARK", "SERVES", "CFM", "SIZE (L x W x H)", "WEIGHT (LB)"];
    let rows: &[&[&str]] =
        &[header, &["AHU-1", "LEVEL 1 WEST", "3,200", "9'-0\" x 5'-6\" x 6'-0\"", "1450"], &["AHU-2", "", "2,000", "7'-0\" x 4'-0\" x 5'-0\"", ""]];
    grid_table(&mut sch, "M-ANNO-SCHD", [0.0, 100.0], "AIR HANDLING UNIT SCHEDULE", &[8.0, 16.0, 7.0, 24.0, 10.0], rows);
    // A second grid table beside it whose rules are drawn cell by cell (short pieces).
    let pump_rows: &[&[&str]] = &[&["TAG", "TYPE", "GPM"], &["P-1", "BASE MOUNTED", "40"]];
    let (x0, y0, w, rh) = (90.0, 100.0, 12.0, 3.0);
    for k in 0..=2 {
        for c in 0..3 {
            let x = x0 + w * c as f64;
            line(&mut sch, "G-ANNO-TABL", [x, y0 - rh * k as f64], [x + w, y0 - rh * k as f64]);
        }
    }
    for c in 0..=3 {
        for k in 0..2 {
            let x = x0 + w * c as f64;
            line(&mut sch, "G-ANNO-TABL", [x, y0 - rh * k as f64], [x, y0 - rh * (k + 1) as f64]);
        }
    }
    text(&mut sch, "G-ANNO-TEXT", [x0, y0 + 1.0], 1.3, "PUMP SCHEDULE");
    for (k, r) in pump_rows.iter().enumerate() {
        for (c, s) in r.iter().enumerate() {
            text(&mut sch, "G-ANNO-TEXT", [x0 + w * c as f64 + 0.5, y0 - rh * (k + 1) as f64 + 1.0], 1.0, s);
        }
    }
    // A sheet border and title block lines around it all: not tables.
    rect(&mut sch, "G-ANNO-TTLB", [-20.0, -20.0], [200.0, 140.0]);
    line(&mut sch, "G-ANNO-TTLB", [160.0, -20.0], [160.0, 140.0]);
    text(&mut sch, "G-ANNO-TTLB", [165.0, 0.0], 2.0, "M-601");

    let tables = read_tables(&sch, "M-601");
    assert_eq!(tables.len(), 2, "{tables:#?}");
    let ahu = &tables[0];
    assert_eq!(ahu.title, "AIR HANDLING UNIT SCHEDULE");
    assert_eq!(ahu.columns, header);
    assert_eq!(ahu.rows.len(), 2, "{ahu:#?}");
    // Cell for cell, empty cells left out.
    for (row, want) in ahu.rows.iter().zip(&rows[1..]) {
        let want: std::collections::BTreeMap<String, String> =
            header.iter().zip(want.iter()).filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(row, &want);
    }
    let pumps = &tables[1];
    assert_eq!((pumps.title.as_str(), pumps.columns.len(), pumps.rows.len()), ("PUMP SCHEDULE", 3, 1), "{pumps:#?}");
    assert_eq!(pumps.rows[0].get("TYPE").map(String::as_str), Some("BASE MOUNTED"));
    let items = scheduled(&tables);
    let tags: Vec<(&str, &str)> = items.iter().map(|s| (s.tag.as_str(), s.kind.as_str())).collect();
    assert_eq!(tags, [("AHU-1", "ahu"), ("AHU-2", "ahu"), ("P-1", "pump")]);
    assert_eq!(items[0].size_ft, Some([9.0, 5.5, 6.0]));
    assert_eq!(items[0].cfm, Some(3200.0));

    // The plan: AHU-1's outline on M-EQPM with its tag beside it; AHU-2's outline on a layer that
    // says nothing (A-FLOR-OVHD), its printed 7' x 4' — taken, flagged; a 3' x 3' box on that layer
    // by P-1's tag isn't its (it has no printed size and the tag is outside it).
    let mut plan = Drawing::default();
    rect(&mut plan, "M-EQPM", [120.0, 120.0], [228.0, 186.0]); // 9' x 5'-6"
    text(&mut plan, "M-ANNO-TEXT", [240.0, 150.0], 9.0, "AHU-1");
    rect(&mut plan, "A-FLOR-OVHD", [600.0, 120.0], [648.0, 204.0]); // 4' x 7'
    text(&mut plan, "M-ANNO-TEXT", [660.0, 150.0], 9.0, "AHU-2");
    rect(&mut plan, "A-FLOR-OVHD", [900.0, 120.0], [936.0, 156.0]);
    text(&mut plan, "P-ANNO-TEXT", [960.0, 130.0], 9.0, "P-1");
    let sh_sched = sheet("M-601", "M", None);
    let sh_plan = sheet("M-101", "M", Some("1"));
    let levels = [Level { name: "LEVEL 1".into(), code: "1".into(), elevation_ft: 0.0 }];
    let r = equip_reader::read_equipment(&[SheetIn { sheet: &sh_sched, drawing: &sch }, SheetIn { sheet: &sh_plan, drawing: &plan }], &levels);
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    let p = r.placed.iter().find(|p| p.tag == "AHU-1").unwrap();
    assert_eq!((p.footprint_from.as_str(), p.height_from.as_str()), ("outline", "schedule"));
    assert!(
        (p.min_ft[0] - 10.0).abs() < 1e-9 && (p.max_ft[0] - 19.0).abs() < 1e-9 && (p.max_ft[1] - 15.5).abs() < 1e-9,
        "{:?} {:?}",
        p.min_ft,
        p.max_ft
    );
    assert!((p.max_ft[2] - 6.0).abs() < 1e-9 && p.flags.is_empty(), "{p:?}");
    let q = r.placed.iter().find(|p| p.tag == "AHU-2").unwrap();
    assert_eq!(q.footprint_from, "outline");
    assert!((q.min_ft[0] - 50.0).abs() < 1e-9 && (q.max_ft[1] - 17.0).abs() < 1e-9, "{:?} {:?}", q.min_ft, q.max_ft);
    assert!(q.flags.iter().any(|f| f.contains("A-FLOR-OVHD") && f.contains("printed size")), "{:?}", q.flags);
    assert!(q.confidence < p.confidence);
    let pump = r.placed.iter().find(|p| p.tag == "P-1").unwrap();
    assert_ne!(pump.footprint_from, "outline", "a box that isn't its size isn't its outline: {pump:?}");

    // No schedule on a sheet: said, not silent.
    let mut blank = Drawing::default();
    text(&mut blank, "G-ANNO-TEXT", [0.0, 0.0], 1.0, "GENERAL NOTES");
    let none = equip_reader::read_equipment(&[SheetIn { sheet: &sh_sched, drawing: &blank }], &levels);
    assert!(none.tables.is_empty() && none.notes.iter().any(|n| n.contains("no schedule found") && n.contains("TAG")), "{:?}", none.notes);
}

/// The spec form names levels and systems as the building spec does, not with the reader's codes.
#[test]
fn spec_form_uses_the_specs_level_and_system_names() {
    use equip_reader::spec_system_name;
    let systems =
        [("M-DUCT-SUPP", "duct"), ("M-DUCT-RETN", "duct"), ("P-DOMW-HW", "pipe"), ("P-DOMW-HWR", "pipe"), ("P-DOMW-CW", "pipe"), ("Gas", "pipe")];
    assert_eq!(spec_system_name("SA", "duct", &systems).as_deref(), Some("M-DUCT-SUPP"));
    assert_eq!(spec_system_name("RA", "duct", &systems).as_deref(), Some("M-DUCT-RETN"));
    assert_eq!(spec_system_name("HW", "pipe", &systems).as_deref(), Some("P-DOMW-HW"));
    assert_eq!(spec_system_name("HWR", "pipe", &systems).as_deref(), Some("P-DOMW-HWR"));
    assert_eq!(spec_system_name("CW", "pipe", &systems).as_deref(), Some("P-DOMW-CW"));
    assert_eq!(spec_system_name("G", "pipe", &systems).as_deref(), Some("Gas"));
    assert_eq!(spec_system_name("SA", "pipe", &systems), None, "a duct code isn't a pipe system");
    assert_eq!(spec_system_name("EA", "duct", &systems), None);
    // A spec system already named with the code is that one.
    assert_eq!(spec_system_name("sa", "duct", &[("SA", "duct"), ("M-DUCT-SUPP", "duct")]).as_deref(), Some("SA"));

    let (t, r) = read(1);
    let names: Vec<(String, String)> = t.building.levels.iter().map(|l| (l.code.clone(), format!("Level {}", l.code))).collect();
    let level_names: Vec<(&str, &str)> = names.iter().map(|(c, n)| (c.as_str(), n.as_str())).collect();
    let (items, notes) = equip_reader::spec_equipment(&r, &t.building.levels, &level_names, &systems);
    assert_eq!(items.len(), r.placed.len());
    for (v, p) in items.iter().zip(&r.placed) {
        assert_eq!(v["level"], format!("Level {}", p.level));
        for sy in v["systems"].as_array().unwrap() {
            assert!(systems.iter().any(|(n, _)| sy == n) || notes.iter().any(|n| n.contains(&format!("{} joins", p.tag))), "{} {sy}", p.tag);
        }
    }
    let ahu = items.iter().find(|v| v["kind"] == "ahu").unwrap();
    assert!(ahu["systems"].as_array().unwrap().iter().any(|s| s == "M-DUCT-SUPP"), "{ahu}");
    // A system the spec lacks keeps its code and says so; a level it lacks leaves the item out.
    let _ = notes;
    let (items, notes) = equip_reader::spec_equipment(&r, &t.building.levels, &level_names, &systems[1..]);
    let ahu = items.iter().find(|v| v["kind"] == "ahu").unwrap();
    assert!(ahu["systems"].as_array().unwrap().iter().any(|s| s == "SA"), "{ahu}");
    assert!(notes.iter().any(|n| n.contains("joins duct SA") && n.contains("isn't a system of the building spec")), "{notes:?}");
    let (some, notes) = equip_reader::spec_equipment(&r, &t.building.levels, &[], &systems);
    assert!(some.is_empty() && notes.iter().any(|n| n.contains("left out")));
}

#[test]
fn hostile_drawings_dont_panic() {
    let mut d = Drawing::default();
    // Degenerate and enormous cells, NaN text, a table of one header cell, overlapping headers.
    rect(&mut d, "BORDER", [0.0, 0.0], [0.0, 0.0]);
    rect(&mut d, "BORDER", [-1e300, -1e300], [1e300, 1e300]);
    text(&mut d, "TEXT", [f64::NAN, 1.0], 1.0, "TAG");
    text(&mut d, "TEXT", [1.0, 1.0], f64::INFINITY, "TAG");
    text(&mut d, "TEXT", [1.0, 1.0], 0.0, "TAG");
    for i in 0..50 {
        let x = i as f64 * 0.5;
        rect(&mut d, "BORDER", [x, 0.0], [x + 10.0, 3.0]);
        text(&mut d, "TEXT", [x + 0.1, 1.0], 1.0, if i % 2 == 0 { "TAG" } else { "SIZE (L x W x H)" });
        rect(&mut d, "TEXT", [x, -3.0], [x + 10.0, 0.0]);
        text(&mut d, "TEXT", [x + 0.1, -2.0], 1.0, "AHU-9");
        text(&mut d, "TEXT", [x + 0.2, -2.0], 1.0, "1e308' x -0\" x 1/0\"");
    }
    line(&mut d, "TEXT", [f64::NAN, 0.0], [1.0, f64::INFINITY]);
    line(&mut d, "PIPE", [0.0, 0.0], [0.0, 0.0]);
    let _ = read_tables(&d, "X");
    let _ = scheduled(&read_tables(&d, "X"));
    let sh = sheet("M-1", "M", None);
    let plan = sheet("P-1", "P", Some("1"));
    let r = equip_reader::read_equipment(&[SheetIn { sheet: &sh, drawing: &d }, SheetIn { sheet: &plan, drawing: &d }], &[]);
    for p in &r.placed {
        assert!(p.min_ft.iter().chain(&p.max_ft).all(|v| !v.is_nan()), "{p:?}");
    }
    let empty = equip_reader::read_equipment(&[], &[]);
    assert!(empty.placed.is_empty() && empty.scheduled.is_empty());
}

/// Q6172: the cells of a drawing's tables, keyed or not (a panel schedule has no MARK column):
/// each grid cell comes out, holding its lettering; a page of no lettering has none.
#[test]
fn table_cells_are_every_grid_cell() {
    let mut d = Drawing::default();
    let rows: &[&[&str]] = &[&["CKT", "LOAD", "VA"], &["1", "VACANT", ""], &["3", "RECEPT", "180"]];
    grid_table(&mut d, "E-ANNO-SCHD", [0.0, 50.0], "PANEL QP", &[5.0, 20.0, 8.0], rows);
    let cells = equip_reader::table_cells(&d);
    // Three rows of three columns, and the merged title row above them.
    assert!(cells.len() >= 9, "{cells:?}");
    let holds = |x: f64, y: f64| cells.iter().filter(|c| x >= c[0] && x <= c[2] && y >= c[1] && y <= c[3] && c[3] - c[1] <= 3.5).count();
    // "VACANT" at row 2, column 2.
    assert_eq!(holds(5.5, 50.0 - 6.0 + 1.0), 1);
    assert_eq!(holds(-10.0, 0.0), 0, "outside the table");
    let mut blank = Drawing::default();
    line(&mut blank, "0", [0.0, 0.0], [10.0, 0.0]);
    assert!(equip_reader::table_cells(&blank).is_empty());
}

/// Q6316: a row's tag cell may name several units: a list (its numbers alone take the first
/// tag's letters) or a range; anything else is one tag as printed.
#[test]
fn a_rows_tag_cell_names_each_unit_of_a_list_or_range() {
    use cadaddy_mepfix::equip_reader::row_tags;
    let v = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(row_tags("WH-4,5,6"), v(&["WH-4", "WH-5", "WH-6"]));
    assert_eq!(row_tags("wh-4, WH-5 & WH-6"), v(&["WH-4", "WH-5", "WH-6"]));
    assert_eq!(row_tags("P-01 THRU 04"), v(&["P-01", "P-02", "P-03", "P-04"]));
    assert_eq!(row_tags("EF-2 THROUGH EF-4"), v(&["EF-2", "EF-3", "EF-4"]));
    assert_eq!(row_tags("EF-1"), v(&["EF-1"]));
    assert_eq!(row_tags("SEE NOTE 3, TYP"), v(&["SEE NOTE 3, TYP"]));
    assert_eq!(row_tags("EF-1 TO ROOF"), v(&["EF-1 TO ROOF"]));
}

/// Q6316: equipment rows in a fixture schedule (by the words of the row's name or, with no name
/// column, its description) are equipment; its fixtures, and a light fixture schedule's rows,
/// are not.
#[test]
fn a_fixture_schedules_equipment_rows_are_equipment() {
    use cadaddy_mepfix::equip_reader::{Table, scheduled};
    let table = |title: &str, columns: &[&str], rows: &[&[&str]]| Table {
        sheet: "P-0".into(),
        title: title.into(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows: rows.iter().map(|r| columns.iter().zip(r.iter()).map(|(c, v)| (c.to_string(), v.to_string())).collect()).collect(),
    };
    let tables = vec![
        table(
            "PLUMBING FIXTURE SCHEDULE",
            &["MARK", "DESCRIPTION", "MANUFACTURER"],
            &[
                &["L-1", "LAVATORY, VITREOUS CHINA", "MAKER A"],
                &["BP-3", "DUPLEX BOOSTER PUMP SYSTEM", "MAKER B"],
                &["WH-8 & 9", "100 GALLON GAS WATER HEATER", "MAKER C"],
            ],
        ),
        table("LIGHT FIXTURE SCHEDULE", &["TYPE", "DESCRIPTION"], &[&["A", "WATER HEATER ROOM STRIP"]]),
        table(
            "FIXTURE SCHEDULE",
            &["TAG", "FIXTURE", "DESCRIPTION"],
            &[&["ET-2", "EXPANSION TANK", "20 GALLON, FOR THE WATER HEATER"], &["S-1", "SINK", "FOR THE WATER HEATER ROOM"]],
        ),
    ];
    let got: Vec<(String, String, String)> = scheduled(&tables).into_iter().map(|x| (x.tag, x.kind, x.kind_from)).collect();
    let want: Vec<(String, String, String)> = [("BP-3", "pump"), ("WH-8", "water_heater"), ("WH-9", "water_heater"), ("ET-2", "expansion_tank")]
        .iter()
        .map(|(t, k)| (t.to_string(), k.to_string(), "row".to_string()))
        .collect();
    assert_eq!(got, want);
}

/// Q6894: a plumbing fixture's tag is a fixture wherever a table lists it. A table of no
/// equipment title whose rows a `FIXTURE` column names (a sanitary sizing table) is fixtures, not
/// equipment by its tags' prefix (`P-` is the plumbing schedule's, never `pump`); nor is a tag
/// the fixture schedule lists when another table prints it. An equipment row of the fixture
/// schedule, named in its model column, is still that equipment by its words.
#[test]
fn a_plumbing_fixtures_tag_is_no_equipment_by_its_prefix() {
    use cadaddy_mepfix::equip_reader::{Table, fixture_names, fixture_tags, scheduled};
    let table = |title: &str, columns: &[&str], rows: &[&[&str]]| Table {
        sheet: "Q-0".into(),
        title: title.into(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows: rows.iter().map(|r| columns.iter().zip(r.iter()).map(|(c, v)| (c.to_string(), v.to_string())).collect()).collect(),
    };
    let fixtures = table(
        "SCHEDULE OF FIXTURES",
        &["MARK", "MODEL NUMBER", "REMARKS"],
        &[
            &["P-1", "WATER CLOSET WC-100 ELONGATED", "WITH THE WATER HEATER SHUT-OFF"],
            &["P-4", "TWO BOWL SINK BY OWNER", ""],
            &["P-6", "WATER HEATER - TANK MODEL-W", ""],
            &["P-9", "BOOSTER PUMP MODEL-B", ""],
            // A row naming only who supplies it names no fixture.
            &["P-20", "BY OTHERS", ""],
        ],
    );
    // A table naming its rows' fixtures, under a title that names no kind.
    let sizing = table(
        "DRAINAGE LOAD TABULATION",
        &["FIXTURE", "DESIGNATION", "DFU", "QUANTITY"],
        &[&["WATER CLOSET", "P-1", "4", "1"], &["TWO BOWL SINK", "P-4", "3", "1"], &["FLOOR DRAIN", "P-7", "2", "3"]],
    );
    // A table with no title kind and no fixture column, that only prints the tags.
    let other = table("CONNECTION LIST", &["TAG", "SUPPLY"], &[&["P-4", "1/2"], &["P-12", "3/4"]]);
    assert_eq!(fixture_tags(std::slice::from_ref(&fixtures)).into_iter().collect::<Vec<_>>(), ["P-1", "P-20", "P-4"].map(String::from).to_vec());
    // Before the fix the sizing table's P-1, P-4 and P-7 and the list's P-4 were pumps by the `P`.
    for order in [vec![sizing.clone(), fixtures.clone(), other.clone()], vec![fixtures, other, sizing]] {
        let got: Vec<(String, String)> = scheduled(&order).into_iter().map(|x| (x.tag, x.kind)).collect();
        assert!(!got.iter().any(|(t, _)| ["P-1", "P-4", "P-7"].contains(&t.as_str())), "{got:?}");
        // A tag no fixture table lists keeps what its letters say.
        assert!(got.contains(&("P-12".to_string(), "pump".to_string())), "{got:?}");
        // Each fixture named as its schedule names it (its model column's words before the
        // model number), else as the other table does; the equipment rows are none.
        let names: Vec<(String, String, String)> = fixture_names(&order).into_iter().map(|f| (f.tag, f.fixture, f.title)).collect();
        let want = [
            ("P-1", "WATER CLOSET", "SCHEDULE OF FIXTURES"),
            ("P-4", "TWO BOWL SINK", "SCHEDULE OF FIXTURES"),
            ("P-7", "FLOOR DRAIN", "DRAINAGE LOAD TABULATION"),
        ];
        assert_eq!(names, want.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect::<Vec<_>>());
        assert!(fixture_names(&order).iter().any(|f| f.tag == "P-4" && f.remarks == "BY OWNER"), "the supplier kept with its remarks");
    }
}

/// Q6928: a P- tag is told by its schedule's columns as well as its title. A table under a title
/// naming no equipment whose columns are a fixture's rough-ins (`CW | HW | W | V`) is a fixture
/// schedule: its P- tags are fixtures, not pumps by their letters, wherever else they are printed;
/// its row naming a pump is still a pump. A table printing a pump's duty (`GPM | HEAD | HP`, `FLUID
/// PUMPED`) is a pump schedule, rough-in columns or not, and its P- tag stays a pump.
#[test]
fn a_p_tag_is_a_fixture_or_a_pump_by_its_schedules_columns() {
    use cadaddy_mepfix::equip_reader::{Table, fixture_names, fixture_tags};
    let table = |title: &str, columns: &[&str], rows: &[&[&str]]| Table {
        sheet: "Q-1".into(),
        title: title.into(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows: rows.iter().map(|r| columns.iter().zip(r.iter()).map(|(c, v)| (c.to_string(), v.to_string())).collect()).collect(),
    };
    // Each layout: the column order and the rough-in names vary, the title never says FIXTURE.
    let layouts: [(&str, &[&str]); 3] = [
        ("PLUMBING SCHEDULE", &["MARK", "DESCRIPTION", "MANUFACTURER", "MODEL", "CW", "HW", "W", "V"]),
        ("SCHEDULE - PLUMBING", &["TAG NO.", "COLD WATER", "HOT WATER", "WASTE", "VENT", "DESCRIPTION", "FLOW (GPM)"]),
        ("PLUMBING SCHEDULE", &["DESCRIPTION", "SYMBOL", "TRAP", "SAN", "MANUFACTURER"]),
    ];
    for (title, columns) in layouts {
        let row = |tag: &str, name: &str| -> Vec<String> {
            columns
                .iter()
                .map(|c| match *c {
                    "MARK" | "TAG NO." | "SYMBOL" => tag.to_string(),
                    "DESCRIPTION" => name.to_string(),
                    "MANUFACTURER" => "MAKER-A".to_string(),
                    "MODEL" => "M-100".to_string(),
                    "FLOW (GPM)" => "0.5".to_string(),
                    _ => "1/2\"".to_string(),
                })
                .collect()
        };
        let rows = [row("P-1", "WATER CLOSET"), row("P-2", "LAVATORY"), row("P-7", "HAND SINK"), row("P-9", "RECIRCULATION PUMP")];
        let rows: Vec<Vec<&str>> = rows.iter().map(|r| r.iter().map(String::as_str).collect()).collect();
        let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
        let fixtures = table(title, columns, &rows);
        // A list printing the same tags with nothing to say what they are.
        let other = table("CONNECTION LIST", &["TAG", "SUPPLY"], &[&["P-2", "1/2"], &["P-12", "3/4"]]);
        let tables = vec![other, fixtures];
        // Before the fix: no fixture tags, and P-1, P-2 and P-7 pumps by the `P`.
        assert_eq!(fixture_tags(&tables).into_iter().collect::<Vec<_>>(), ["P-1", "P-2", "P-7"].map(String::from).to_vec(), "{title} {columns:?}");
        let got: Vec<(String, String)> = scheduled(&tables).into_iter().map(|x| (x.tag, x.kind)).collect();
        assert!(!got.iter().any(|(t, _)| ["P-1", "P-2", "P-7"].contains(&t.as_str())), "{columns:?}: {got:?}");
        assert!(got.contains(&("P-9".to_string(), "pump".to_string())), "the row naming a pump: {columns:?}: {got:?}");
        assert!(got.contains(&("P-12".to_string(), "pump".to_string())), "a tag no fixture table lists: {columns:?}: {got:?}");
        let names: Vec<(String, String)> = fixture_names(&tables).into_iter().map(|f| (f.tag, f.fixture)).collect();
        assert!(names.contains(&("P-7".to_string(), "HAND SINK".to_string())), "{columns:?}: {names:?}");
    }
    // A pump schedule under a title naming no kind, with rough-in sizes beside its duty: a pump.
    let pumps = [
        table(
            "PLUMBING SCHEDULE",
            &["MARK", "FLUID PUMPED", "GPM", "HEAD (FT)", "HP", "CW", "HW"],
            &[&["P-1", "DHW", "5", "10", "1/12", "", "3/4\""]],
        ),
        table("SCHEDULE", &["TAG", "SERVICE", "RPM", "HW", "VENT"], &[&["P-1", "DHW", "1750", "3/4\"", ""]]),
    ];
    for t in pumps {
        let got: Vec<(String, String)> = scheduled(std::slice::from_ref(&t)).into_iter().map(|x| (x.tag, x.kind)).collect();
        assert_eq!(got, vec![("P-1".to_string(), "pump".to_string())], "{:?}", t.columns);
        assert!(fixture_tags(std::slice::from_ref(&t)).is_empty(), "{:?}", t.columns);
    }
    // One rough-in column is no fixture schedule (an equipment list giving one connection size).
    let one = table("EQUIPMENT CONNECTIONS", &["TAG", "CW", "REMARKS"], &[&["P-3", "1/2\"", ""]]);
    assert!(fixture_tags(std::slice::from_ref(&one)).is_empty());
}

/// fix-r02-fixtures-dropped-regression: a drainage specialty schedule printed beside the fixture
/// schedule lists the floor drains, floor sinks and roof drains under their own letter marks
/// (`A`, `B`, `C`), with no rough-in columns and no `FIXTURE` in its title. Its drains are
/// plumbing fixtures (code: a floor drain or floor sink receives waste, IPC Table 709.1); a
/// cleanout or a trap primer listed in it is not. Titles and column orders vary.
#[test]
fn a_drainage_specialty_schedules_drains_are_plumbing_fixtures() {
    use cadaddy_mepfix::equip_reader::{Table, fixture_names, fixture_tags, is_drain_specialty_title, scheduled};
    let table = |title: &str, columns: &[&str], rows: &[[&str; 3]]| Table {
        sheet: "Q-3".into(),
        title: title.into(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows: rows
            .iter()
            .map(|[tag, name, model]| {
                columns
                    .iter()
                    .filter_map(|c| match *c {
                        "PLAN MARK" | "MARK" | "TAG" => Some((c.to_string(), tag.to_string())),
                        "DESCRIPTION" | "ITEM" => Some((c.to_string(), name.to_string())),
                        "MODEL" => Some((c.to_string(), model.to_string())),
                        "NOTES" => Some((c.to_string(), "SIZE PER PLANS".to_string())),
                        _ => None,
                    })
                    .collect()
            })
            .collect(),
    };
    let rows = [
        ["A", "6\" SQUARE FLOOR DRAIN", "FD-20"],
        ["B", "FLOOR SINK", "FS-12"],
        ["C", "ROOF DRAIN, LOW DOME", "RD-10"],
        ["D", "FLOOR CLEANOUT", "CO-4"],
        ["E", "TRAP PRIMER", "TP-1"],
    ];
    let layouts: [(&str, &[&str]); 3] = [
        ("DRAINAGE PIPE SPECIALTY SCHEDULE", &["PLAN MARK", "DESCRIPTION", "MANUFACTURER", "MODEL", "TRIM", "NOTES"]),
        ("FLOOR DRAIN  SCHEDULE", &["MODEL", "TAG", "ITEM", "NOTES"]),
        ("plumbing specialty schedule", &["DESCRIPTION", "MARK", "MODEL"]),
    ];
    for (title, columns) in layouts {
        assert!(is_drain_specialty_title(title), "{title}");
        let t = table(title, columns, &rows);
        // Before the fix: none of its tags a fixture's.
        assert_eq!(fixture_tags(std::slice::from_ref(&t)).into_iter().collect::<Vec<_>>(), ["A", "B", "C"].map(String::from).to_vec(), "{title}");
        let names: Vec<(String, String)> = fixture_names(std::slice::from_ref(&t)).into_iter().map(|f| (f.tag, f.fixture)).collect();
        assert_eq!(
            names,
            [("A", "6\" SQUARE FLOOR DRAIN"), ("B", "FLOOR SINK"), ("C", "ROOF DRAIN, LOW DOME")]
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .to_vec(),
            "{title}"
        );
        let units: Vec<String> = scheduled(std::slice::from_ref(&t)).into_iter().map(|x| x.tag).collect();
        assert!(!units.iter().any(|u| ["A", "B", "C"].contains(&u.as_str())), "a drain is no equipment: {title}: {units:?}");
    }
    // Other schedules' titles are no drainage specialty schedule.
    for title in ["PLUMBING FIXTURE SCHEDULE", "LIGHT FIXTURE SCHEDULE", "PUMP SCHEDULE", "DOOR SCHEDULE"] {
        assert!(!is_drain_specialty_title(title), "{title}");
    }
}

/// Q6579: two schedules each printing a bare `1` in their tag columns (an air handling unit's,
/// an exhaust fan's) are two units, each of its own table's kind; a tag with letters printed
/// twice is still one.
#[test]
fn a_bare_number_in_two_schedules_is_two_units_of_their_kinds() {
    use cadaddy_mepfix::equip_reader::{Table, scheduled};
    let table = |title: &str, rows: &[&[&str]]| Table {
        sheet: "M-0".into(),
        title: title.into(),
        columns: vec!["TAG".to_string(), "MODEL".to_string()],
        rows: rows.iter().map(|r| ["TAG", "MODEL"].iter().zip(r.iter()).map(|(c, v)| (c.to_string(), v.to_string())).collect()).collect(),
    };
    let tables = vec![
        table("AIR HANDLING UNIT SCHEDULE", &[&["1", "MODEL-A"], &["RTU-1", "MODEL-R"]]),
        table("EXHAUST FAN SCHEDULE", &[&["1", "MODEL-E"], &["RTU-1", "MODEL-S"]]),
    ];
    let got: Vec<(String, String, String)> =
        scheduled(&tables).into_iter().map(|x| (x.tag, x.kind, x.properties.get("MODEL").cloned().unwrap_or_default())).collect();
    let want: Vec<(String, String, String)> = [("1", "ahu", "MODEL-A"), ("RTU-1", "ahu", "MODEL-R"), ("1", "exhaust_fan", "MODEL-E")]
        .iter()
        .map(|(t, k, m)| (t.to_string(), k.to_string(), m.to_string()))
        .collect();
    assert_eq!(got, want);
}

/// Q6702: a schedule whose header has two tiers (a tag cell spanning both, beside group headings
/// `COOLING` and `ELECTRICAL` over their columns) and whose tag column's name is printed on two
/// lines (`UNIT` over `TAG`) is read by its lower tier: its title is the one over the table, not
/// the `ELECTRICAL` group heading (which would make it no equipment), and its units carry their
/// electrical columns.
#[test]
fn a_two_tier_header_is_read_by_its_lower_tier_under_the_tables_title() {
    let mut d = Drawing::default();
    let (w, rh) = (12.0, 3.0);
    // Title over the whole table.
    text(&mut d, "TEXT", [2.0, 108.0], 1.3, "ROOFTOP UNIT SCHEDULE");
    // Tag cell spanning both tiers, its name on two lines.
    rect(&mut d, "BORDER", [0.0, 100.0], [w, 106.0]);
    text(&mut d, "TEXT", [1.0, 103.5], 1.0, "UNIT");
    text(&mut d, "TEXT", [1.0, 101.0], 1.0, "TAG");
    // Group headings over their columns.
    rect(&mut d, "BORDER", [w, 103.0], [2.0 * w, 106.0]);
    text(&mut d, "TEXT", [w + 1.0, 104.0], 1.0, "COOLING");
    rect(&mut d, "BORDER", [2.0 * w, 103.0], [5.0 * w, 106.0]);
    text(&mut d, "TEXT", [2.0 * w + 1.0, 104.0], 1.0, "ELECTRICAL");
    let lower = ["TONS", "VOLTS", "MCA", "MOCP"];
    for (i, name) in lower.iter().enumerate() {
        let x = w * (i + 1) as f64;
        rect(&mut d, "BORDER", [x, 100.0], [x + w, 103.0]);
        text(&mut d, "TEXT", [x + 1.0, 101.0], 1.0, name);
    }
    let rows = [["RTU-1", "5", "208/3", "32", "40"], ["RTU-2", "10", "460/3", "21", "25"]];
    for (r, row) in rows.iter().enumerate() {
        let y = 100.0 - rh * r as f64;
        for (c, v) in row.iter().enumerate() {
            let x = w * c as f64;
            rect(&mut d, "TEXT", [x, y - rh], [x + w, y]);
            text(&mut d, "TEXT", [x + 1.0, y - rh + 1.0], 1.0, v);
        }
    }
    let tables = read_tables(&d, "M-601");
    assert_eq!(tables.len(), 1, "{tables:#?}");
    let t = tables.first().unwrap();
    assert_eq!(t.title, "ROOFTOP UNIT SCHEDULE");
    assert_eq!(t.columns, ["UNIT TAG", "TONS", "VOLTS", "MCA", "MOCP"]);
    let items = scheduled(&tables);
    let got: Vec<(&str, &str, Option<&str>)> =
        items.iter().map(|x| (x.tag.as_str(), x.kind.as_str(), x.properties.get("MCA").map(String::as_str))).collect();
    assert_eq!(got, [("RTU-1", "rtu", Some("32")), ("RTU-2", "rtu", Some("21"))]);
    // Where the table is drawn: its header's top to its last row's bottom.
    let placed = equip_reader::read_tables_placed(&d, "M-601");
    let b = placed.first().map(|(_, b)| *b).unwrap();
    assert_eq!(b, [0.0, 94.0, 60.0, 106.0]);
}

/// Q6702: a schedule printed on its side (the units' tags across the top, a property to a row)
/// is a unit to a column: each unit with its properties; a table whose tag column holds tags is
/// left as it is.
#[test]
fn a_schedule_printed_on_its_side_is_a_unit_to_a_column() {
    use cadaddy_mepfix::equip_reader::{Table, transposed};
    let mut d = Drawing::default();
    table(
        &mut d,
        [0.0, 100.0],
        "ROOFTOP UNIT SCHEDULE",
        &[
            &["MARK", "RTU-1", "RTU-2"],
            &["SERVES", "DINING", "KITCHEN"],
            &["NOMINAL TONS", "7.5", "5"],
            &["VOLTS/PHASE", "208/3", "208/3"],
            &["MCA", "38", "28"],
        ],
    );
    let tables = read_tables(&d, "M-601");
    let items = scheduled(&tables);
    let got: Vec<(&str, &str, Option<&str>, Option<&str>)> = items
        .iter()
        .map(|x| (x.tag.as_str(), x.kind.as_str(), x.properties.get("MCA").map(String::as_str), x.properties.get("SERVES").map(String::as_str)))
        .collect();
    assert_eq!(got, [("RTU-1", "rtu", Some("38"), Some("DINING")), ("RTU-2", "rtu", Some("28"), Some("KITCHEN"))]);
    // A table printed the usual way stays.
    let usual = Table {
        sheet: "M-601".into(),
        title: "FAN SCHEDULE".into(),
        columns: vec!["TAG".into(), "CFM".into()],
        rows: vec![[("TAG".to_string(), "EF-1".to_string()), ("CFM".to_string(), "300".to_string())].into_iter().collect()],
    };
    assert_eq!(transposed(&usual), None);
}

/// Q6702: the kinds a small building's mechanical schedules list besides air handlers and fans
/// (make-up air units, kitchen hoods, duct and wall heaters, air curtains, air conditioning
/// units) are told by their schedules' titles and their tags' letters; a mechanical equipment
/// schedule's row is told by its description, else is a unit of mechanical equipment; the tag
/// column is found however its name is qualified.
#[test]
fn the_small_building_kinds_are_told_by_title_tag_or_description() {
    use cadaddy_mepfix::equip_reader::{MECHANICAL_EQUIPMENT, Table, is_tag_column};
    for (title, kind) in [
        ("MAKE-UP AIR UNIT SCHEDULE", "make_up_air_unit"),
        ("KITCHEN HOOD SCHEDULE", "kitchen_hood"),
        ("KITCHEN HOOD EXHAUST FAN SCHEDULE", "exhaust_fan"),
        ("RELIEF HOOD SCHEDULE", "relief_hood"),
        ("ELECTRIC DUCT HEATER SCHEDULE", "duct_heater"),
        ("ELECTRIC WALL HEATER SCHEDULE", "electric_heater"),
        ("WATER HEATER SCHEDULE", "water_heater"),
        ("AIR CURTAIN SCHEDULE", "air_curtain"),
        ("SPLIT SYSTEM AIR CONDITIONING UNIT SCHEDULE", "split_system"),
        ("AIR CONDITIONING UNIT SCHEDULE", "air_conditioning_unit"),
        ("PACKAGED ROOFTOP AIR CONDITIONING UNITS", "rtu"),
    ] {
        assert_eq!(kind_from_title(title), Some(kind), "{title}");
    }
    for (tag, kind) in [
        ("MAU-1", "make_up_air_unit"),
        ("KH-2", "kitchen_hood"),
        ("EH-1", "electric_heater"),
        ("DH-1", "duct_heater"),
        ("AC-2", "air_conditioning_unit"),
        ("KEF-1", "exhaust_fan"),
    ] {
        assert_eq!(kind_from_tag(tag), Some(kind), "{tag}");
    }
    for n in ["TAG", "MARK", "UNIT TAG", "EQUIP. TAG", "EQUIPMENT TAG", "FAN MARK", "TAG NO.", "UNIT", "UNIT NO.", "DESIGNATION", "SYMBOL"] {
        assert!(is_tag_column(n), "{n}");
    }
    for n in ["UNIT SIZE", "EQUIPMENT", "DESCRIPTION", "NO.", "ITEM", "UNIT WEIGHT (LBS)", "TAGGED LOCATION"] {
        assert!(!is_tag_column(n), "{n}");
    }
    let columns: Vec<String> = ["TAG", "DESCRIPTION", "MCA"].iter().map(|c| c.to_string()).collect();
    let row = |v: [&str; 3]| columns.iter().cloned().zip(v.iter().map(|s| s.to_string())).collect();
    let tables = vec![Table {
        sheet: "M-501".into(),
        title: "MECHANICAL EQUIPMENT SCHEDULE".into(),
        columns: columns.clone(),
        rows: vec![row(["X-1", "GAS-FIRED MAKE-UP AIR UNIT", "18"]), row(["X-2", "ROOFTOP UNIT", "30"]), row(["Q-7", "CONDENSATE NEUTRALIZER", ""])],
    }];
    let got: Vec<(String, String)> = scheduled(&tables).into_iter().map(|x| (x.tag, x.kind)).collect();
    assert_eq!(
        got,
        [
            ("X-1".to_string(), "make_up_air_unit".to_string()),
            ("X-2".to_string(), "rtu".to_string()),
            ("Q-7".to_string(), MECHANICAL_EQUIPMENT.to_string())
        ]
    );
}

/// Q6983: a plumbing fixture schedule's rows naming in-line devices (a water valve, a
/// thermostatic mixing valve, a backflow preventer, a water meter) are equipment of their kind,
/// not fixtures: hung in their pipe, sized as the device, joined to pipes only. A row naming a
/// fixture with such a device as its part (`HOSE BIBB WITH BACKFLOW PREVENTER`) and a fixture's own
/// valve (a trap primer's) stay fixtures. Before the fix all six were fixtures.
#[test]
fn a_fixture_schedules_in_line_device_rows_are_equipment_in_their_pipe() {
    use cadaddy_mepfix::equip_reader::{Table, fixture_tags, hangs, in_line_kind, rule_size};
    let table = |title: &str, columns: &[&str], rows: &[&[&str]]| Table {
        sheet: "Q-0".into(),
        title: title.into(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows: rows.iter().map(|r| columns.iter().zip(r.iter()).map(|(c, v)| (c.to_string(), v.to_string())).collect()).collect(),
    };
    let named = table(
        "PLUMBING FIXTURE SCHEDULE",
        &["MARK", "FIXTURE", "DESCRIPTION"],
        &[
            &["XV", "WATER VALVE", "BALL VALVE, FULL PORT"],
            &["MV-2", "THERMOSTATIC MIXING VALVE", "DIGITAL MIXING VALVE WITH CHECK STOPS"],
            &["TQ", "TRAP PRIMER", "PRIMER VALVE, TWO DRAINS"],
            &["C-1", "WATER CLOSET", "FLOOR MOUNTED, FLUSH VALVE"],
        ],
    );
    // No name column: the description names each row.
    let described = table(
        "PLUMBING FIXTURE SCHEDULE",
        &["TAG", "DESCRIPTION"],
        &[
            &["RPZ-1", "REDUCED PRESSURE BACKFLOW PREVENTER, 3 IN."],
            &["M-9", "WATER METER BY UTILITY"],
            &["H-2", "WALL HYDRANT WITH BACKFLOW PREVENTER"],
        ],
    );
    let tables = vec![named, described];
    let got: Vec<(String, String)> = scheduled(&tables).into_iter().map(|x| (x.tag, x.kind)).collect();
    let want = [("XV", "water_valve"), ("MV-2", "mixing_valve"), ("RPZ-1", "backflow_preventer"), ("M-9", "water_meter")];
    assert_eq!(got, want.iter().map(|(t, k)| (t.to_string(), k.to_string())).collect::<Vec<_>>());
    let fixtures: Vec<String> = fixture_tags(&tables).into_iter().collect();
    assert_eq!(fixtures, ["C-1", "H-2", "TQ"].map(String::from).to_vec());
    for x in scheduled(&tables) {
        assert!(in_line_kind(&x.kind) && hangs(&x), "{} hangs in its pipe", x.tag);
        let size = rule_size(&x.kind);
        assert!(size.iter().all(|v| *v > 0.0 && *v <= 2.0) && size != [2.0, 2.0, 2.0], "{} sized as its device: {size:?}", x.tag);
    }
    // Equipment that stands on its own is none.
    assert!(!in_line_kind("water_heater") && !in_line_kind("pump"));
}
