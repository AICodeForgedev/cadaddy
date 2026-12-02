use super::*;

#[test]
fn junk_tags_are_not_device_types() {
    assert!(is_circuit_tag("D-1") && is_circuit_tag("DP1-13"));
    let (none, sheets) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    for t in ["A", "XA", "L4", "EF", "DP2"] {
        assert_eq!(cadaddy_mepfix::device_types::tag_verdict(t, &none, &none, &sheets), TagVerdict::Device(t.into()), "{t}");
    }
    for t in ["S2004", "s", "t", "u", "GFCI", "TYP", "a1", "ABCD"] {
        assert!(matches!(cadaddy_mepfix::device_types::tag_verdict(t, &none, &none, &sheets), TagVerdict::NotDevice(_)), "{t}");
    }
}

/// Q6719 (fix-circuit-label-read-as-device): a circuit label printed by a symbol makes a
/// receptacle only where the symbol could be the legend's receptacle. The plan prints `Q-3`
/// under an exhaust fan's drawing (a row of the legend) and `Q-8 HOR` by a range's (no row of
/// the legend); the legend's duplex receptacle is drawn at the two receptacles labelled
/// `Q-1` and `Q-2`. And a fixture's tag (`X-1 K7,b`, or `Z3,b` with Z3 a scheduled luminaire
/// type) is no switch's designation, where `D,c` still is.
#[test]
fn a_circuit_label_by_an_equipment_drawing_is_its_circuit_not_a_receptacle() {
    use cadaddy_doc::Line;
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "discipline": "E", "sheet_type": "plan", "level": "1"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["Z3".into()];
    let lo = s.doc().map_or(0, |d| d.handseed);
    {
        let Ok(d) = s.doc_mut() else { panic!("no drawing") };
        let seg = |a: [f64; 2], b: [f64; 2]| EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) });
        let round = |c: [f64; 2], r: f64| EntityKind::Circle(Circle { center: Vec3::new(c[0], c[1], 0.0), radius: r });
        let blocks: [(&str, Vec<EntityKind>); 3] = [
            // A duplex receptacle: a circle with two bars in it.
            ("PDF-SYM-31", vec![round([0.0, 0.0], 3.0), seg([-1.0, -2.0], [-1.0, 2.0]), seg([1.0, -2.0], [1.0, 2.0])]),
            // An exhaust fan: a larger circle with four blades.
            (
                "PDF-SYM-32",
                vec![
                    round([0.0, 0.0], 6.0),
                    seg([0.0, 0.0], [4.0, 2.0]),
                    seg([0.0, 0.0], [-2.0, 4.0]),
                    seg([0.0, 0.0], [-4.0, -2.0]),
                    seg([0.0, 0.0], [2.0, -4.0]),
                ],
            ),
            // A range: its box and four burners.
            (
                "PDF-SYM-33",
                vec![
                    seg([-10.0, -7.0], [10.0, -7.0]),
                    seg([10.0, -7.0], [10.0, 7.0]),
                    seg([10.0, 7.0], [-10.0, 7.0]),
                    seg([-10.0, 7.0], [-10.0, -7.0]),
                    round([-5.0, -3.5], 2.5),
                    round([5.0, -3.5], 2.5),
                    round([-5.0, 3.5], 2.5),
                    round([5.0, 3.5], 2.5),
                ],
            ),
        ];
        for (name, parts) in blocks {
            let mut b = Block::new(name);
            for kind in parts {
                b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: Common::default(), kind });
            }
            d.blocks.insert(name.into(), std::sync::Arc::new(b));
        }
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let texts = [
            ("ELECTRICAL PLAN", 500.0, 900.0, 8.0),
            ("SYMBOL LEGEND", 700.0, 800.0, 4.0),
            ("SYMBOL", 700.0, 785.0, 2.0),
            ("DESCRIPTION", 730.0, 785.0, 2.0),
            ("DUPLEX RECEPTACLE", 730.0, 772.0, 2.0),
            ("EXHAUST FAN", 730.0, 752.0, 2.0),
            // The range's designation under its circuit.
            ("HOR", 200.0, 189.0, 2.0),
            // A fixture's tag: its circuit, then its type and switch leg; a scheduled type
            // with its leg; a switch's designation.
            ("X-1", 300.0, 100.0, 2.0),
            ("K7,b", 306.0, 100.0, 2.0),
            ("Z3,b", 400.0, 100.0, 2.0),
            ("D,c", 500.0, 100.0, 2.0),
        ];
        for (v, x, y, h) in texts {
            d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, h))).ok();
        }
        let symbols = [
            ("PDF-SYM-31", "", 712.0, 773.0),
            ("PDF-SYM-32", "", 712.0, 753.0),
            ("PDF-SYM-31", "Q-1", 100.0, 300.0),
            ("PDF-SYM-31", "Q-2", 160.0, 300.0),
            ("PDF-SYM-32", "Q-3", 100.0, 200.0),
            ("PDF-SYM-33", "Q-8", 200.0, 200.0),
        ];
        for (block, tag, x, y) in symbols {
            let attribs = if tag.is_empty() {
                Vec::new()
            } else {
                vec![Attrib {
                    tag: "TAG".into(),
                    text: text(tag, x, y - 8.0, 2.0),
                    invisible: false,
                    constant: false,
                    prompt: String::new(),
                    props: AttribProps::default(),
                    multiline: None,
                    modes: AttribModes::default(),
                }]
            };
            let ins = Insert {
                block: block.into(),
                insert: Vec3::new(x, y, 0.0),
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs,
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            };
            d.add(&Space::Model, common(), EntityKind::Insert(ins)).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("E-1", "1", "E", "plan", 0.0) });
    let census = device_census(&s, &job, &[], &[]);
    let mut receptacles: Vec<&str> = census.placed.iter().filter(|d| d.kind == "receptacle".into()).map(|d| d.circuit.as_str()).collect();
    receptacles.sort_unstable();
    assert_eq!(receptacles, ["Q-1", "Q-2"], "only the legend's receptacle drawings: {:#?}", census.placed);
    // Each label left out says why: the fan's legend row, the range's other drawing.
    let said: Vec<&str> = census.fates.iter().map(|(_, f)| f.reason.as_str()).collect();
    assert!(said.iter().any(|r| r.contains("the EXHAUST FAN drawing of the E-1 legend")), "{said:#?}");
    assert!(said.iter().any(|r| r.contains("not the legend's receptacle")), "{said:#?}");
    let mut switches: Vec<(&str, &str)> = census.placed.iter().filter(|d| !d.leg.is_empty()).map(|d| (d.tag.as_str(), d.leg.as_str())).collect();
    switches.sort_unstable();
    assert_eq!(switches, [("SD", "c")], "a fixture's tag is no switch: {:#?}", census.placed);
}

/// Q6165: a mark is a device type by the legends that speak for its sheet. The electrical
/// sheet's fixture schedule types its `A`s (luminaires, the row their source); a mechanical
/// sheet's `A`s (its grid bubbles, another trade's tags) are not that schedule's; a grid
/// bubble on the electrical sheet (in its row of bubbles, its line pointing through it) is no
/// device, while an `A` a wall line passes by, and a corridor's `A B A` each at a wire's end,
/// still are; a mechanical equipment's tag by its number is that equipment's connection.
#[test]
fn a_mark_is_a_device_type_by_the_legends_that_speak_for_its_sheet() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets =
        Some(json!({"sheets": [{"number": "Q-1", "sheet_type": "plan", "level": "1"}, {"number": "QM-1", "sheet_type": "plan", "level": "1"}]}));
    job.sheets_loaded = true;
    let texts = [
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("A", 1000.0, 772.0, 5.0),
        ("2X4 LED TROFFER", 1030.0, 772.0, 5.0),
        ("B", 1000.0, 760.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 760.0, 5.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    let mut texts = texts.to_vec();
    texts.push(("3", 600.0, 296.0, 2.0));
    add_sheet(&mut s, &texts, &[("A", 100.0, 300.0), ("A", 140.0, 300.0), ("B", 180.0, 300.0), ("HP", 600.0, 300.0)]);
    // The grids' column of bubbles, each its line's end; an A a wall line passes by.
    for (tag, y) in [("A", 600.0), ("B", 700.0), ("C", 800.0)] {
        add_bubble(&mut s, tag, (100.0, y), Some(0.0));
    }
    add_bubble(&mut s, "A", (400.0, 600.0), Some(9.0));
    // A corridor's fixtures, alternating marks on one line, each a wire's end: no grid row.
    for (tag, x) in [("A", 1100.0), ("B", 1200.0), ("A", 1300.0)] {
        add_bubble(&mut s, tag, (x, 900.0), None);
        let wire = cadaddy_doc::Line { a: Vec3::new(x, 910.0, 0.0), b: Vec3::new(x, 1300.0, 0.0) };
        s.doc_mut().map(|d| d.add(&Space::Model, Common::default(), EntityKind::Line(wire)).ok()).ok();
    }
    // Fixtures of stacked plans lined up floor over floor, each a wire's end: their marks are
    // not a grid's sequence.
    for (tag, y) in [("A", 600.0), ("D", 700.0), ("B", 800.0)] {
        add_bubble(&mut s, tag, (1600.0, y), Some(0.0));
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "Q-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 2000.0, 1000.0], ..region("Q-1", "1", "E", "plan", 0.0) });
    let lo = hi;
    add_sheet(&mut s, &[("MECHANICAL PLAN", 3200.0, 900.0, 8.0)], &[("A", 3100.0, 300.0), ("A", 3140.0, 300.0), ("A", 3180.0, 300.0)]);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "QM-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [3000.0, 0.0, 5000.0, 1000.0], ..region("QM-1", "1", "M", "plan", 3000.0) });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let on = |sheet: &str| job.devices.iter().filter(|d| d.sheet == sheet).collect::<Vec<_>>();
    assert!(on("QM-1").is_empty(), "another trade's A: {:?}", on("QM-1"));
    let a: Vec<_> = on("Q-1").into_iter().filter(|d| d.tag == "A").collect();
    assert_eq!(a.len(), 6, "the two plan As, the one a wall passes, the corridor's two, the stacked one: {:?}", job.devices);
    assert!(!a.iter().any(|d| d.at == [100.0, 600.0]), "the grid bubble: {a:?}");
    assert!(a.iter().all(|d| d.kind == "luminaire".into() && d.ifc_class == "IfcLightFixture"), "{a:?}");
    assert_eq!(a.first().map(|d| d.kind_source.as_str()), Some("Q-1 LIGHTING FIXTURE SCHEDULE: A 2X4 LED TROFFER"));
    assert_eq!(r["device_types"]["not_devices"]["a grid bubble"], json!(2), "the A and B bubbles: {:#}", r["device_types"]);
    let hp = on("Q-1").into_iter().find(|d| d.tag == "HP").unwrap_or_else(|| panic!("the heat pump's connection: {:?}", job.devices));
    assert_eq!((hp.kind.as_str(), hp.equipment.as_str()), ("equipment connection", "HP-3"), "{hp:?}");
    assert_eq!(r["device_types"]["unlisted_repeated"]["A"], json!(3), "the mechanical As are a question: {:#}", r["device_types"]);
}

/// Q6604: a symbol block the import made with its lettering in it (a downlight's circle and
/// the circuit number drawn as strokes beside it, the insert point between them): the device
/// stands on the circle, never on the lettering, and says why; a block with no lettering
/// beside its shape keeps its insert point.
#[test]
fn a_symbol_block_holding_its_lettering_places_its_device_on_the_shape() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "Q-1", "sheet_type": "plan", "level": "1"}]}));
    job.sheets_loaded = true;
    let texts = [
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("A", 1000.0, 772.0, 5.0),
        ("2X4 LED TROFFER", 1030.0, 772.0, 5.0),
        ("B", 1000.0, 760.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 760.0, 5.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[("A", 100.0, 300.0), ("A", 140.0, 300.0)]);
    {
        let Ok(d) = s.doc_mut() else { panic!("no drawing") };
        // The circle 6 left of the block's base point, two stroke letters to its right.
        let mut b = Block::new("PDF-SYM-2");
        let mut kinds = vec![EntityKind::Circle(Circle { center: Vec3::new(-6.0, 0.0, 0.0), radius: 4.0 })];
        for x in [1.0, 3.7] {
            kinds.push(EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(x, -1.5, 0.0), b: Vec3::new(x + 0.9, 1.5, 0.0) }));
            kinds.push(EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(x + 0.9, 1.5, 0.0), b: Vec3::new(x + 1.8, -1.5, 0.0) }));
        }
        for k in kinds {
            b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: Common::default(), kind: k });
        }
        d.blocks.insert("PDF-SYM-2".into(), std::sync::Arc::new(b));
        for x in [300.0, 400.0] {
            let ins = Insert {
                block: "PDF-SYM-2".into(),
                insert: Vec3::new(x, 300.0, 0.0),
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs: vec![Attrib {
                    tag: "TAG".into(),
                    text: text("B", x - 6.0, 306.0, 2.0),
                    invisible: false,
                    constant: false,
                    prompt: String::new(),
                    props: AttribProps::default(),
                    multiline: None,
                    modes: AttribModes::default(),
                }],
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            };
            d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Insert(ins)).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "Q-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 2000.0, 1000.0], ..region("Q-1", "1", "E", "plan", 0.0) });
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let of = |tag: &str| job.devices.iter().filter(|d| d.sheet == "Q-1" && d.tag == tag).collect::<Vec<_>>();
    let b = of("B");
    assert_eq!(b.len(), 2, "{:?}", job.devices);
    for (dv, x) in b.iter().zip([294.0, 394.0]) {
        assert!((dv.at[0] - x).abs() < 1e-6 && (dv.at[1] - 300.0).abs() < 1e-6, "on the circle, not the lettering: {dv:?}");
        assert_eq!(dv.spot, super::super::symbolshape::SHAPE_SPOT_BASIS, "{dv:?}");
    }
    let a = of("A");
    assert_eq!(a.len(), 2, "{:?}", job.devices);
    assert!(a.iter().any(|d| d.at == [100.0, 300.0]) && a.iter().all(|d| d.spot.is_empty()), "a plain symbol keeps its point: {a:?}");
}

/// fix-grid-bubble-as-fixture: an electrical plan showing one lettered grid, D, past the
/// numbered grids it crosses (no row of three letters), its schedule listing a type D
/// luminaire: the D bubble is a grid's, never a luminaire; a type D fixture among the grids,
/// its wire ending at it, still is one.
#[test]
fn a_lone_grid_bubble_past_the_sheets_grids_is_no_luminaire() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "Q-1", "sheet_type": "plan", "level": "1"}]}));
    job.sheets_loaded = true;
    let texts = [
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("D", 1000.0, 772.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 772.0, 5.0),
        ("E", 1000.0, 760.0, 5.0),
        ("2X4 LED TROFFER", 1030.0, 760.0, 5.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[]);
    // The numbered grids' column of bubbles, each its line's end.
    for (tag, y) in [("1", 200.0), ("2", 300.0), ("3", 400.0)] {
        add_bubble(&mut s, tag, (100.0, y), Some(0.0));
    }
    // Grid D, square to them, bubbled below the first; a type D fixture among them.
    let line = |s: &mut crate::Session, a: (f64, f64), b: (f64, f64)| {
        let l = cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) };
        s.doc_mut().map(|d| d.add(&Space::Model, Common::default(), EntityKind::Line(l)).ok()).ok();
    };
    add_bubble(&mut s, "D", (300.0, 100.0), None);
    line(&mut s, (300.0, 110.0), (300.0, 500.0));
    add_bubble(&mut s, "D", (450.0, 350.0), None);
    line(&mut s, (450.0, 360.0), (450.0, 700.0));
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "Q-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 2000.0, 1000.0], ..region("Q-1", "1", "E", "plan", 0.0) });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let d: Vec<_> = job.devices.iter().filter(|d| d.tag == "D").collect();
    assert!(!d.iter().any(|d| d.at == [300.0, 100.0]), "the grid bubble: {d:?}");
    assert_eq!(d.iter().map(|d| (d.at, d.kind.as_str())).collect::<Vec<_>>(), [([450.0, 350.0], "luminaire")], "{:?}", job.devices);
    assert_eq!(r["device_types"]["not_devices"]["a grid bubble"], json!(1), "{:#}", r["device_types"]);
}

/// fix-gate-regress-99b7e9788: a grid bubble the PDF import folded into a symbol with the
/// drawing beside it (the bubble left of the block's point, its grid line's stub, a cabinet's
/// outline bigger than the bubble, two stroke letters), its schedule listing a type D
/// luminaire. The block's drawn shape is the cabinet, so the device spot (Q6604) is off the
/// bubble; the bubble still holds the symbol's tag and point: a grid's, never a luminaire
/// (before the fix it was one, and typical rooms copied it into every room of their type).
#[test]
fn a_grid_bubble_whose_symbol_holds_the_drawing_beside_it_is_no_luminaire() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "Q-1", "sheet_type": "plan", "level": "1"}]}));
    job.sheets_loaded = true;
    let texts = [
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("D", 1000.0, 772.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 772.0, 5.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[]);
    for (tag, y) in [("1", 200.0), ("2", 300.0), ("3", 400.0)] {
        add_bubble(&mut s, tag, (100.0, y), Some(0.0));
    }
    {
        let Ok(d) = s.doc_mut() else { panic!("no drawing") };
        let mut b = Block::new("PDF-SYM-78");
        let line = |a: (f64, f64), z: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(z.0, z.1, 0.0) });
        let cabinet = [(18.0, -12.0), (42.0, -12.0), (42.0, 12.0), (18.0, 12.0)];
        let kinds = vec![
            EntityKind::Circle(Circle { center: Vec3::new(-12.0, 0.0, 0.0), radius: 10.0 }),
            line((-2.0, 0.0), (18.0, 0.0)),
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: cabinet.iter().map(|p| cadaddy_geom::PolyVertex::new(cadaddy_geom::Vec2::new(p.0, p.1))).collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }),
            line((-15.0, -2.0), (-13.0, 2.0)),
            line((-13.0, 2.0), (-11.0, -2.0)),
        ];
        for k in kinds {
            b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: Common::default(), kind: k });
        }
        assert!(
            super::super::symbolshape::lettered_shape(&b).is_some_and(|p| p.dist(cadaddy_geom::Vec2::new(-12.0, 0.0)) > 13.0),
            "the shape spot is off the bubble"
        );
        d.blocks.insert("PDF-SYM-78".into(), std::sync::Arc::new(b));
        let ins = Insert {
            block: "PDF-SYM-78".into(),
            insert: Vec3::new(312.0, 100.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![Attrib {
                tag: "TAG".into(),
                text: text("D", 300.0, 100.0, 2.0),
                invisible: false,
                constant: false,
                prompt: String::new(),
                props: AttribProps::default(),
                multiline: None,
                modes: AttribModes::default(),
            }],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Insert(ins)).ok();
        let grid = cadaddy_doc::Line { a: Vec3::new(300.0, 110.0, 0.0), b: Vec3::new(300.0, 500.0, 0.0) };
        d.add(&Space::Model, Common::default(), EntityKind::Line(grid)).ok();
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "Q-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 2000.0, 1000.0], ..region("Q-1", "1", "E", "plan", 0.0) });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert!(!job.devices.iter().any(|d| d.tag == "D"), "the grid bubble: {:?}", job.devices);
    assert_eq!(r["device_types"]["not_devices"]["a grid bubble"], json!(1), "{:#}", r["device_types"]);
}

/// Q6707: a plumbing sheet's legend the drawing doesn't hold keys its own trade's marks (its
/// `G` is natural gas): an electrical plan's `G` (a GFCI's, by its receptacle) is not typed
/// by it. The same row on an electrical sheet not loaded still speaks for the plan.
#[test]
fn a_plumbing_legend_not_loaded_does_not_type_an_electrical_plans_marks() {
    use cadaddy_mepfix::device_types::{Legend, LegendRow};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-901", "discipline": "E", "sheet_type": "plan", "level": "1"}]}));
    job.sheets_loaded = true;
    let lo = s.doc().map_or(0, |d| d.handseed);
    let marks: Vec<(&str, f64, f64)> = (0..3).map(|i| ("G", 100.0 + 60.0 * f64::from(i), 300.0)).collect();
    add_sheet(&mut s, &[("ELECTRICAL PLAN", 500.0, 900.0, 8.0)], &marks);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-901".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("E-901", "1", "E", "plan", 0.0) });
    let legend = |sheet: &str| {
        let rows: BTreeMap<String, LegendRow> =
            [("G".to_string(), LegendRow { table: "PIPING LEGEND".into(), description: "NATURAL GAS".into() })].into_iter().collect();
        (sheet.to_string(), Legend { types: rows.keys().cloned().collect(), regions: Vec::new(), rows, ..Default::default() })
    };
    let gas = |c: &DeviceCensus| {
        c.placed.iter().filter(|d| d.tag == "G" && format!("{} {}", d.kind, d.kind_source).to_ascii_uppercase().contains("GAS")).count()
    };
    let plumbing = device_census(&s, &job, &[], &[legend("P-001")]);
    assert_eq!(gas(&plumbing), 0, "{:?}", plumbing.placed);
    let electrical = device_census(&s, &job, &[], &[legend("E-601")]);
    assert_eq!(gas(&electrical), 3, "{:?}", electrical.placed);
}

/// Q6683: an electrical plan's one-letter marks (`A`, `C`) its own legend doesn't list. The
/// architectural legend sheet's SYMBOLS LEGEND letters `A` (a wall type) beside its
/// abbreviations; the structural sheet's MARKS AND SYMBOLS LEGEND has a `C` row with no words
/// of its own, the title block's copyright line on its line. Neither types a device mark:
/// the marks stay unlisted (a question, or stray lettering when printed once or twice), none
/// placed with a kind of those words. A row of that sheet that
/// names a device (`D` DUPLEX RECEPTACLE), and a general sheet's ELECTRICAL LEGEND (`Q`, a
/// kind of its own words), still type theirs; the plan's own legend's `J` is a junction box.
#[test]
fn another_trades_legend_types_no_device_mark() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "E-1", "discipline": "E", "sheet_type": "plan", "level": "1"},
        {"number": "QA-0", "discipline": "A", "sheet_type": "schedule"},
        {"number": "QS-0", "discipline": "S", "sheet_type": "schedule"},
        {"number": "QG-0", "discipline": "G", "sheet_type": "schedule"}
    ]}));
    job.sheets_loaded = true;
    let span = |s: &mut crate::Session, job: &mut GuidedJob, number: &str, texts: &[(&str, f64, f64, f64)], marks: &[(&str, f64, f64)]| {
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(s, texts, marks);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: number.into(), lo, hi });
    };
    let mut marks: Vec<(&str, f64, f64)> = (0..3).map(|i| ("A", 100.0 + 40.0 * f64::from(i), 300.0)).collect();
    marks.extend((0..2).map(|i| ("C", 100.0 + 40.0 * f64::from(i), 200.0)));
    marks.extend((0..2).map(|i| ("D", 100.0 + 40.0 * f64::from(i), 100.0)));
    marks.extend((0..2).map(|i| ("Q", 300.0 + 40.0 * f64::from(i), 100.0)));
    marks.extend((0..2).map(|i| ("J", 300.0 + 40.0 * f64::from(i), 200.0)));
    let plan = [
        ("ELECTRICAL PLAN", 500.0, 900.0, 8.0),
        ("SYMBOL LEGEND", 700.0, 800.0, 8.0),
        ("J", 700.0, 772.0, 5.0),
        ("JUNCTION BOX", 730.0, 772.0, 5.0),
        ("TC", 700.0, 760.0, 5.0),
        ("TIME CLOCK", 730.0, 760.0, 5.0),
    ];
    span(&mut s, &mut job, "E-1", &plan, &marks);
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("E-1", "1", "E", "plan", 0.0) });
    // The architectural legend sheet: its symbols legend beside its abbreviations.
    let arch = [
        ("SYMBOLS LEGEND", 2100.0, 800.0, 8.0),
        ("A", 2100.0, 780.0, 5.0),
        ("WALL TYPE, SEE THE PARTITION TYPES", 2130.0, 780.0, 5.0),
        ("1", 2100.0, 768.0, 5.0),
        ("KEYED NOTE, SEE THE NOTES ON THE SHEET", 2130.0, 768.0, 5.0),
        ("D", 2100.0, 756.0, 5.0),
        ("DUPLEX RECEPTACLE", 2130.0, 756.0, 5.0),
        ("ABBREVIATIONS", 2400.0, 800.0, 8.0),
        ("DR - DOOR", 2400.0, 779.0, 5.0),
        ("OD - OUTSIDE DIAMETER", 2400.0, 767.0, 5.0),
    ];
    span(&mut s, &mut job, "QA-0", &arch, &[]);
    job.sheet_regions.push(SheetRegion { rect: [2000.0, 0.0, 3000.0, 1000.0], ..region("QA-0", "", "A", "schedule", 2000.0) });
    // The structural sheet: a `C` row of no words, the title block's line on its line.
    let structural = [
        ("MARKS AND SYMBOLS LEGEND", 4100.0, 800.0, 8.0),
        ("C", 4100.0, 780.0, 5.0),
        ("B", 4100.0, 768.0, 5.0),
        ("BEAM MARK, SEE THE FRAMING PLAN", 4130.0, 768.0, 5.0),
        ("NO USE WITHOUT THE WRITTEN CONSENT OF THE DESIGNER", 4800.0, 780.0, 5.0),
    ];
    span(&mut s, &mut job, "QS-0", &structural, &[]);
    job.sheet_regions.push(SheetRegion {
        rect: [4000.0, 0.0, 5000.0, 1000.0],
        title_block: Some([4780.0, 0.0, 5000.0, 1000.0]),
        ..region("QS-0", "", "S", "schedule", 4000.0)
    });
    // A general sheet's electrical legend: its rows still type the plans' marks.
    let general = [
        ("ELECTRICAL LEGEND", 6100.0, 800.0, 8.0),
        ("Q", 6100.0, 780.0, 5.0),
        ("NIGHT GLOW MARKER, 24V", 6130.0, 780.0, 5.0),
        ("TC2", 6100.0, 768.0, 5.0),
        ("TIME CLOCK", 6130.0, 768.0, 5.0),
    ];
    span(&mut s, &mut job, "QG-0", &general, &[]);
    job.sheet_regions.push(SheetRegion { rect: [6000.0, 0.0, 7000.0, 1000.0], ..region("QG-0", "", "G", "schedule", 6000.0) });
    let census = device_census(&s, &job, &[], &[]);
    let of = |tag: &str| census.placed.iter().filter(|d| d.tag == tag).collect::<Vec<_>>();
    let kinds: Vec<(String, String, String)> = census.placed.iter().map(|d| (d.tag.clone(), d.kind.to_string(), d.kind_source.clone())).collect();
    assert!(of("A").is_empty() && of("C").is_empty(), "marks typed by another trade's legend: {kinds:?} ({:?})", census.not_device);
    assert!(census.placed.iter().all(|d| !d.kind_source.starts_with("QA-0 SYMBOLS LEGEND: A") && !d.kind_source.starts_with("QS-0")), "{kinds:?}");
    // Unlisted: `A`, printed three times, a question; `C`, printed twice, stray lettering.
    assert!(census.unlisted.contains_key("A") && census.stray.contains("C"), "{:?} {:?} ({:?})", census.unlisted, census.stray, census.not_device);
    assert!(of("D").len() == 2 && of("D").iter().all(|d| d.kind == "receptacle".into()), "a row naming a device: {kinds:?}");
    assert!(of("Q").len() == 2 && of("Q").iter().all(|d| d.kind == "legend:night glow marker 24v".into()), "an electrical legend: {kinds:?}");
    assert!(of("J").len() == 2 && of("J").iter().all(|d| d.kind_source.is_empty() || d.kind_source.contains("JUNCTION")), "{kinds:?}");
}

/// Q6797 (fix-seal-letters-read-as-switches): a seal's ring lettered one glyph per text, each
/// glyph written three times at its point (the PDF's hidden text with its real rotation, the
/// recovered text and a device-layer copy), and symbols the import made round its `S` and `T`
/// letters with the ring's arcs, makes no switch and no device on any sheet: the electrical
/// plan keeps its three switches, the mechanical plan its two diffusers, and a switch mark on
/// the mechanical plan its own legend doesn't list is no switch. On a sheet whose title block
/// was found, a mark in the title block is none either.
/// Q6829: a level's plumbing plan speaks for its plumbing fixtures. The architectural plan's
/// tubs on a level whose plumbing plan shows tubs are copies of those, left out as duplicates
/// of a plumbing plan's fixture; its lavatories on that level stay where the plumbing plan
/// shows none, and so do its tubs on a level with no plumbing plan; devices of other kinds
/// are never touched.
#[test]
fn a_plumbing_plan_speaks_for_its_levels_fixtures() {
    let dv = |sheet: &str, level: &str, tag: &str, kind: &str, handle: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        sheet: sheet.into(),
        level: level.into(),
        kind: kind.into(),
        handle: handle.into(),
        ..Default::default()
    };
    let fx = "plumbing fixture";
    let placed = vec![
        dv("P-91", "Level 1", "TUB", fx, "a1"),
        dv("P-91", "Level 1", "TUB", fx, "a2"),
        dv("A-91", "Level 1", "TUB", fx, "b1"),
        dv("A-91", "Level 1", "TUB", fx, "b2"),
        dv("A-91", "Level 1", "LAV", fx, "b3"),
        dv("A-92", "Level 2", "TUB", fx, "c1"),
        dv("A-91", "Level 1", "TUB", "receptacle", "b4"),
    ];
    let mut c = DeviceCensus { placed, ..DeviceCensus::default() };
    for d in &c.placed {
        *c.by_type.entry(d.tag.clone()).or_default() += 1;
    }
    let plumbing: BTreeSet<String> = ["P-91".to_string()].into();
    let left_out = plumbing_plan_authority(&plumbing, &mut c);
    let kept: Vec<&str> = c.placed.iter().map(|d| d.handle.as_str()).collect();
    assert_eq!(left_out, 2, "{kept:?}");
    assert_eq!(kept, ["a1", "a2", "b3", "c1", "b4"]);
    assert_eq!(c.by_type.get("TUB"), Some(&4), "{:?}", c.by_type);
    assert_eq!(c.by_type.get("LAV"), Some(&1), "{:?}", c.by_type);
    let dup: Vec<(u64, &str, &str)> = c.fates.iter().map(|(h, f)| (*h, f.status.as_str(), f.same_as.as_str())).collect();
    assert_eq!(dup, [(0xb1, super::super::inventory::DUPLICATE, "a1"), (0xb2, super::super::inventory::DUPLICATE, "a1")]);
    // No plumbing plan: nothing is left out.
    let mut c2 = DeviceCensus { placed: vec![dv("A-91", "Level 1", "TUB", fx, "b1")], ..DeviceCensus::default() };
    assert_eq!(plumbing_plan_authority(&BTreeSet::new(), &mut c2), 0);
    assert_eq!(c2.placed.len(), 1);
}

#[test]
fn a_seals_letters_and_title_block_marks_are_no_switches() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "E-91", "discipline": "E", "sheet_type": "plan", "level": "1"},
        {"number": "M-91", "discipline": "M", "sheet_type": "plan", "level": "1"},
        {"number": "E-92", "discipline": "E", "sheet_type": "plan", "level": "1"}
    ]}));
    job.sheets_loaded = true;
    // The seal: words round a ring, a glyph per text; every glyph three times at its point,
    // and a symbol tagged with each `S` and `T` (the import's block round the letter).
    let seal = |s: &mut crate::Session, cx: f64, cy: f64| {
        let Ok(d) = s.doc_mut() else { panic!("no drawing") };
        let words = "REGISTERED DESIGNER";
        let (r, h) = (14.8, 4.0);
        let n = words.chars().count();
        for (i, ch) in words.chars().enumerate().filter(|(_, c)| *c != ' ') {
            let a = std::f64::consts::PI * 0.9 - (i as f64) * (std::f64::consts::PI * 1.8 / n as f64);
            let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
            for (layer, rotation) in [("PDF-HIDDEN-TEXT", a - std::f64::consts::FRAC_PI_2), ("TEXT", 0.0), ("E-DEVICE", 0.0)] {
                let t = Text { rotation, ..text(&ch.to_string(), x, y, h) };
                d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, EntityKind::Text(t)).ok();
            }
            if ch == 'S' || ch == 'T' {
                let attribs = vec![Attrib {
                    tag: "TAG".into(),
                    text: text(&ch.to_string(), x, y, h),
                    invisible: false,
                    constant: false,
                    prompt: String::new(),
                    props: AttribProps::default(),
                    multiline: None,
                    modes: AttribModes::default(),
                }];
                let ins = Insert {
                    block: "PDF-SYM-1".into(),
                    insert: Vec3::new(x + 2.0, y - 2.0, 0.0),
                    scale: Vec3::new(1.0, 1.0, 1.0),
                    rotation: 0.0,
                    attribs,
                    cols: 1,
                    rows: 1,
                    col_spacing: 0.0,
                    row_spacing: 0.0,
                    clip: None,
                };
                d.add(&Space::Model, Common { layer: "E-DEVICE".into(), ..Common::default() }, EntityKind::Insert(ins)).ok();
            }
        }
    };
    let mut span = |s: &mut crate::Session, number: &str, texts: &[(&str, f64, f64, f64)], marks: &[(&str, f64, f64)], ring: Option<(f64, f64)>| {
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(s, texts, marks);
        if let Some((cx, cy)) = ring {
            seal(s, cx, cy);
        }
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: number.into(), lo, hi });
    };
    // The electrical plan: three switches, the seal by the sheet's edge (no title block found).
    let switches = [("S", 200.0, 300.0), ("S", 400.0, 300.0), ("S", 600.0, 300.0)];
    span(&mut s, "E-91", &[("ELECTRICAL PLAN", 500.0, 900.0, 8.0)], &switches, Some((900.0, 150.0)));
    // The mechanical plan: its legend's diffusers, a stray `S`, and the same seal.
    let legend = [
        ("MECHANICAL PLAN", 2500.0, 900.0, 8.0),
        ("SYMBOL LEGEND", 2100.0, 800.0, 8.0),
        ("CD", 2100.0, 772.0, 5.0),
        ("CEILING DIFFUSER", 2130.0, 772.0, 5.0),
        ("RG", 2100.0, 760.0, 5.0),
        ("RETURN GRILLE", 2130.0, 760.0, 5.0),
    ];
    span(&mut s, "M-91", &legend, &[("CD", 2200.0, 300.0), ("CD", 2400.0, 300.0), ("S", 2600.0, 300.0)], Some((2900.0, 150.0)));
    // A plan with its title block found: a switch on the plan, an `S` in the title block.
    span(&mut s, "E-92", &[("ELECTRICAL PLAN", 4500.0, 900.0, 8.0)], &[("S", 4200.0, 300.0), ("S", 4900.0, 500.0)], None);
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("E-91", "1", "E", "plan", 0.0) });
    job.sheet_regions.push(SheetRegion { rect: [2000.0, 0.0, 3000.0, 1000.0], ..region("M-91", "1", "M", "plan", 2000.0) });
    job.sheet_regions.push(SheetRegion {
        rect: [4000.0, 0.0, 5000.0, 1000.0],
        area: Some([4000.0, 0.0, 4780.0, 1000.0]),
        title_block: Some([4780.0, 0.0, 5000.0, 1000.0]),
        ..region("E-92", "1", "E", "plan", 4000.0)
    });
    let census = device_census(&s, &job, &[], &[]);
    let on = |sheet: &str, tag: &str| census.placed.iter().filter(|d| d.sheet == sheet && d.tag == tag).count();
    let all: Vec<(String, String, [f64; 2])> = census.placed.iter().map(|d| (d.sheet.clone(), d.tag.clone(), d.at)).collect();
    assert_eq!(on("E-91", "S"), 3, "the electrical plan's switches, none from its seal: {all:?} ({:?})", census.not_device);
    assert_eq!(on("M-91", "S"), 0, "no switch on the mechanical plan: {all:?} ({:?})", census.not_device);
    assert_eq!(on("M-91", "CD"), 2, "the mechanical plan's own legend marks: {all:?}");
    assert_eq!(on("E-92", "S"), 1, "no switch in the title block: {all:?}");
    assert!(census.placed.iter().all(|d| d.tag != "T"), "a seal's T is no device: {all:?}");
    assert!(census.not_device.keys().any(|k| k.contains("one glyph per text")), "{:?}", census.not_device);
}

/// An enlarged guest-room plan as the hotel's E-6 prints it: a downlight's symbol the import
/// tagged with its circuit label (`H` printed over it), a downlight the import made no symbol
/// of (its `H` over `G-1,a` alone), a receptacle with only its circuit, one with `HOR` by it;
/// and a plumbing sheet's fixture tag (`P-3`, like a circuit) by a grid letter.
#[test]
fn a_luminaires_type_mark_by_its_circuit_tagged_symbol_or_alone_is_read() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan"}, {"number": "P-1", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["H".into()];
    let region = |n: &str, d: &str, x0: f64| SheetRegion {
        number: n.into(),
        level: "1".into(),
        discipline: d.into(),
        kind: "plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    // E-1: texts 4 high. The downlight at (100, 500): `H` over it, `G-1` its tag. The lone
    // downlight: `H` at (300, 506), `G-1,a` at (300, 494). Receptacles at (500, 500) and
    // (700, 500), `HOR` by the second.
    let texts: Vec<(&str, f64, f64, f64)> =
        vec![("H", 98.0, 507.0, 4.0), ("H", 300.0, 506.0, 4.0), ("G-1,a", 300.0, 494.0, 4.0), ("HOR", 704.0, 506.0, 4.0)];
    // A GFCI receptacle beside the lone downlight (13 off where its symbol would be): another
    // device, not the downlight's symbol.
    let syms: Vec<(&str, f64, f64)> = vec![("G-1", 100.0, 500.0), ("G-9", 500.0, 500.0), ("G-9", 700.0, 500.0), ("GFCI", 313.0, 497.0)];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(region("E-1", "E", 0.0));
    // P-1: a fixture tag `P-3` by grid letter `C`.
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &[("C", 3002.0, 506.0, 4.0)], &[("P-3", 3000.0, 500.0)]);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "P-1".into(), lo, hi });
    job.sheet_regions.push(region("P-1", "P", 3000.0));
    // L-1: a landscape plan's key `H` by a symbol (no device legend of its own): no device.
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &[], &[("H", 6000.0, 500.0)]);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "L-1".into(), lo, hi });
    job.sheet_regions.push(region("L-1", "L", 6000.0));
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let on = |sheet: &str| -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> =
            job.devices.iter().filter(|d| d.sheet == sheet && d.tag != "GFCI").map(|d| (d.tag.clone(), d.circuit.clone())).collect();
        v.sort();
        v
    };
    assert_eq!(
        on("E-1"),
        vec![
            ("H".to_string(), "G-1".to_string()),
            ("H".to_string(), "G-1,a".to_string()),
            ("REC".into(), "G-9".into()),
            ("REC".into(), "G-9".into())
        ],
        "{r:#}"
    );
    assert_eq!((r["circuit_tagged_retyped"].clone(), r["luminaires_by_mark_alone"].clone()), (json!(1), json!(1)), "{r:#}");
    assert!(on("P-1").iter().all(|(t, _)| t != "C"), "a plumbing tag isn't retyped: {:?}", on("P-1"));
    assert!(on("L-1").is_empty(), "another trade's sheet: {:?}", on("L-1"));
}

/// Q6596: a civil utility plan letters its lines with marks a device shares (`OHE` along an
/// overhead electric line, `S`, `D` along the sewer and storm lines, a `T` no legend lists),
/// with a LEGEND of its line types beside them; a landscape plan keys its plants (`TV` in
/// bubbles) with a legend of its own; a civil sheet the job didn't load letters its line with
/// plain `OHE`s. None is a device: each is a line label or a plant key. An electrical site
/// plan whose legend keys a line (`UGE`) beside a pole light keeps the light and not the
/// line; an electrical plan's lone `S` is still a switch.
#[test]
fn civil_line_labels_and_plant_keys_are_no_devices() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "QC-1", "title": "UTILITY PLAN", "discipline": "C", "type": "plan"},
        {"number": "QL-1", "title": "PLANTING PLAN", "discipline": "L", "type": "plan"},
        {"number": "QE-0", "title": "ELECTRICAL SITE PLAN", "discipline": "E", "type": "plan"},
        {"number": "QE-1", "title": "POWER PLAN", "discipline": "E", "type": "plan"},
        {"number": "QC-2", "title": "SITE UTILITIES", "discipline": "C", "type": "plan"}
    ]}));
    job.sheets_loaded = true;
    let region = |n: &str, d: &str, level: &str, x0: f64| SheetRegion {
        number: n.into(),
        level: level.into(),
        discipline: d.into(),
        kind: "plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1300.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    // A legend in the sheet's right margin: its heading 8 high, its rows 5 high, a key and
    // what it is.
    let legend = |x0: f64, heading: &'static str, rows: &[(&'static str, &'static str)]| {
        let mut v: Vec<(&'static str, f64, f64, f64)> = vec![(heading, x0 + 1500.0, 1200.0, 8.0)];
        for (i, &(key, what)) in rows.iter().enumerate() {
            let y = 1185.0 - 12.0 * i as f64;
            v.push((key, x0 + 1505.0, y, 5.0));
            v.push((what, x0 + 1530.0, y, 5.0));
        }
        v
    };
    let sheet = |s: &mut crate::Session, job: &mut GuidedJob, n: &str, texts: &[(&str, f64, f64, f64)], syms: &[(&str, f64, f64)]| {
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(s, texts, syms);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: n.into(), lo, hi });
    };
    let civil = legend(0.0, "LEGEND", &[("OHE", "OVERHEAD ELECTRIC"), ("S", "SANITARY SEWER"), ("D", "STORM DRAIN"), ("W", "WATER LINE")]);
    let along: Vec<(&str, f64, f64)> = (0..5)
        .map(|i| ("OHE", 100.0 + 150.0 * f64::from(i), 500.0))
        .chain([("S", 100.0, 300.0), ("S", 400.0, 300.0), ("D", 100.0, 200.0), ("D", 400.0, 200.0), ("T", 900.0, 300.0)])
        .collect();
    sheet(&mut s, &mut job, "QC-1", &civil, &along);
    job.sheet_regions.push(region("QC-1", "C", "SITE", 0.0));
    let planting = legend(3000.0, "SITE LEGEND", &[("TV", "TWINING VINE"), ("QS", "QUAKING SHRUB")]);
    sheet(&mut s, &mut job, "QL-1", &planting, &[("TV", 3100.0, 500.0), ("TV", 3200.0, 500.0), ("TV", 3300.0, 520.0)]);
    job.sheet_regions.push(region("QL-1", "L", "SITE", 3000.0));
    let site_power = legend(6000.0, "ELECTRICAL SITE LEGEND", &[("SL", "POLE MOUNTED LUMINAIRE"), ("UGE", "UNDERGROUND ELECTRIC LINE")]);
    sheet(&mut s, &mut job, "QE-0", &site_power, &[("SL", 6100.0, 500.0), ("UGE", 6200.0, 500.0), ("UGE", 6400.0, 500.0)]);
    job.sheet_regions.push(region("QE-0", "E", "SITE", 6000.0));
    sheet(&mut s, &mut job, "QE-1", &[], &[("S", 9100.0, 500.0)]);
    job.sheet_regions.push(region("QE-1", "E", "1", 9000.0));
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let on = |sheet: &str| -> Vec<String> { job.devices.iter().filter(|d| d.sheet == sheet).map(|d| d.tag.clone()).collect() };
    assert!(on("QC-1").is_empty(), "a civil sheet's line labels: {:?}", on("QC-1"));
    assert!(on("QL-1").is_empty(), "a landscape sheet's plant keys: {:?}", on("QL-1"));
    assert!(!on("QE-0").iter().any(|t| t == "UGE"), "a line its legend keys: {:?}", on("QE-0"));
    assert_eq!(on("QE-1"), vec!["S".to_string()], "an electrical plan's switch");

    // The inventory: the civil and landscape marks are no objects, each says what it is.
    let mut page = cadaddy_doc::Drawing::default();
    for (v, x, y, h) in legend(0.0, "LEGEND", &[("OHE", "OVERHEAD ELECTRIC"), ("G", "GAS SERVICE")])
        .into_iter()
        .chain((0..4).map(|i| ("OHE", 100.0 + 150.0 * f64::from(i), 400.0, 5.0)))
    {
        page.add(&Space::Model, Common::default(), EntityKind::Text(text(v, x, y, h))).unwrap_or_else(|e| panic!("{e}"));
    }
    let (fates, pages) = mark_fates(&s, &job);
    let mut reader = |sh: &Value| match sh.get("number").and_then(Value::as_str) {
        Some("QC-2") => Ok(page.clone()),
        _ => Err("a made-up page that can't be read".to_string()),
    };
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let inv = super::super::inventory::take(d, &job, &pages, &fates, Some(&mut reader));
    let objects = |sheet: &str| -> Vec<String> { inv.marks.iter().filter(|m| m.sheet == sheet && m.object).map(|m| m.text.clone()).collect() };
    let why = |sheet: &str, t: &str| -> Vec<(String, String)> {
        inv.marks.iter().filter(|m| m.sheet == sheet && m.text == t && m.what != "legend_row").map(|m| (m.status.clone(), m.reason.clone())).collect()
    };
    assert!(objects("QC-1").is_empty(), "{:?}", why("QC-1", "OHE"));
    assert!(objects("QL-1").is_empty(), "{:?}", why("QL-1", "TV"));
    for (sheet, t, n) in [("QC-1", "OHE", 5), ("QC-1", "T", 1), ("QL-1", "TV", 3), ("QC-2", "OHE", 4)] {
        let w = why(sheet, t);
        assert_eq!(w.len(), n, "{sheet} {t}: {w:?}");
        assert!(w.iter().all(|(st, r)| st == super::super::inventory::NOT_OBJECT && r.contains("line label or plant key")), "{sheet} {t}: {w:?}");
    }
    assert!(why("QC-1", "OHE").iter().all(|(_, r)| r.contains("OVERHEAD ELECTRIC")), "its legend row says which line: {:?}", why("QC-1", "OHE"));
    assert!(objects("QE-0").contains(&"SL".to_string()), "{:?}", inv.marks.iter().filter(|m| m.sheet == "QE-0").collect::<Vec<_>>());
    assert!(
        why("QE-0", "UGE").iter().all(|(st, r)| st == super::super::inventory::NOT_OBJECT && r.contains("line label")),
        "{:?}",
        why("QE-0", "UGE")
    );
    assert_eq!(objects("QE-1"), vec!["S".to_string()]);
}

/// A circuit label is taken only by a device of the power system its form allows (Q6732): a
/// TV outlet 6 in from a receptacle's label, a thermostat 12 in from a grille's mark `RG-1`
/// (a mechanical mark is no circuit), a fire alarm device on a power plan by a receptacle's
/// label, and an occupancy sensor between a receptacle (`P-2`, 3 ft) and a luminaire on `L-1`
/// (8 ft): the sensor takes the luminaire's circuit, the others none, each label read kept
/// beside it with why.
#[test]
fn a_circuit_label_goes_only_to_a_device_of_the_power_system() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-31", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["H".into()];
    // Lettering 4 high, a foot about 6 units.
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("P-9", 96.0, 506.0, 4.0),
        ("RG-1", 406.0, 500.0, 4.0),
        ("P-2", 716.0, 506.0, 4.0),
        ("H", 650.0, 507.0, 4.0),
        ("P-5", 1006.0, 500.0, 4.0),
    ];
    let syms: Vec<(&str, f64, f64)> = vec![
        ("P-9", 100.0, 500.0),
        ("TV", 103.0, 500.0),
        ("T", 400.0, 500.0),
        ("OS", 700.0, 500.0),
        ("P-2", 718.0, 500.0),
        ("L-1", 652.0, 500.0),
        ("FA", 1000.0, 500.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-31".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-31".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let circuit = |tag: &str| job.devices.iter().find(|d| d.tag == tag).map(|d| d.circuit.clone());
    let got: Vec<(&str, Option<String>)> = ["TV", "T", "FA", "OS", "H"].iter().map(|t| (*t, circuit(t))).collect();
    let want: Vec<(&str, Option<String>)> = vec![
        ("TV", Some(String::new())),
        ("T", Some(String::new())),
        ("FA", Some(String::new())),
        ("OS", Some("L-1".into())),
        ("H", Some("L-1".into())),
    ];
    assert_eq!(got, want, "{:?}\n{r:#}", job.devices);
    // The power devices keep their own labels.
    let recs: BTreeSet<String> = job.devices.iter().filter(|d| d.tag != "H").map(|d| d.circuit.clone()).collect();
    assert!(recs.contains("P-9") && recs.contains("P-2"), "{:?}", job.devices);
    // What each read and why it is not its circuit, beside it.
    let note = |tag: &str, key: &str| {
        job.devices.iter().find(|d| d.tag == tag).and_then(|d| d.notes.iter().find(|(k, _)| k == key)).map(|(_, v)| v.clone()).unwrap_or_default()
    };
    assert_eq!(note("FA", "circuit_read"), "P-5", "{:?}", job.devices);
    assert_eq!(note("OS", "circuit_read"), "P-2", "{:?}", job.devices);
    assert!(note("FA", "correction").contains("no branch circuit"), "{}", note("FA", "correction"));
    assert!(note("OS", "correction").contains("luminaire"), "{}", note("OS", "correction"));
}

/// A low-voltage outlet and the receptacle beside it are two elements (Q6258): the import made
/// one symbol of a TV outlet, its receptacle and the furniture round them, tagged with the
/// outlet's mark; the receptacle's circuit label beside it is the receptacle's, built on that
/// circuit by its label, and the outlet carries no circuit. A data outlet whose label's
/// receptacle is a symbol of its own adds nothing; a power device keeps its circuit.
#[test]
fn a_tv_outlet_and_the_receptacle_fused_with_it_are_two_elements() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-4", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    // Lettering 4 high. The fused symbol's point at (500, 500): `R-7` printed left of it (the
    // receptacle a label height past its end), its `TV` mark printed under it to the right.
    // The data outlet at (800, 500) with `R-3` over it, and that label's receptacle a symbol
    // of its own (tagged `R-3`, printed there) at (812, 512). A junction box at (1100, 500)
    // with `R-5` beside it.
    let texts: Vec<(&str, f64, f64, f64)> = vec![("R-7", 486.0, 498.0, 4.0), ("R-5", 1104.0, 498.0, 4.0)];
    // Each symbol: its tag, its point, where its tag is printed.
    let syms: Vec<(&str, f64, f64, f64, f64)> = vec![
        ("TV", 500.0, 500.0, 502.0, 488.0),
        ("DA", 800.0, 500.0, 796.0, 506.0),
        ("R-3", 812.0, 512.0, 796.0, 512.0),
        ("J", 1100.0, 500.0, 1100.0, 500.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[]);
    if let Ok(d) = s.doc_mut() {
        for (tag, x, y, tx, ty) in syms {
            let attrib = Attrib {
                tag: "TAG".into(),
                text: text(tag, tx, ty, 4.0),
                invisible: false,
                constant: false,
                prompt: String::new(),
                props: AttribProps::default(),
                multiline: None,
                modes: AttribModes::default(),
            };
            let ins = Insert {
                block: "PDF-SYM-1".into(),
                insert: Vec3::new(x, y, 0.0),
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs: vec![attrib],
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            };
            d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Insert(ins)).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-4".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-4".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut got: Vec<(String, String)> = job.devices.iter().map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    got.sort();
    let want: Vec<(String, String)> =
        [("DA", ""), ("J", "R-5"), ("REC", "R-3"), ("REC", "R-7"), ("TV", "")].iter().map(|(t, c)| (t.to_string(), c.to_string())).collect();
    assert_eq!(got, want, "{r:#}");
    let at = |tag: &str, circuit: &str| job.devices.iter().find(|d| d.tag == tag && d.circuit == circuit).map(|d| d.at);
    let (Some(rec), Some(tv)) = (at("REC", "R-7"), at("TV", "")) else { panic!("{:?}", job.devices) };
    // The receptacle stands past its label's end; the outlet by its own mark, under it.
    assert!(rec[0] > 495.6 && (rec[1] - 500.0).abs() < 2.0, "receptacle at {rec:?}");
    assert!(tv[1] < 497.0 && (tv[0] - rec[0]).hypot(tv[1] - rec[1]) > 4.0, "outlet at {tv:?}, receptacle at {rec:?}");
    // Each is its own source: the outlet its symbol, the receptacle its label.
    let handle = |tag: &str| job.devices.iter().find(|d| d.tag == tag && d.at[0] < 600.0).map(|d| d.handle.clone()).unwrap_or_default();
    assert!(!handle("REC").is_empty() && handle("REC") != handle("TV"), "{:?}", job.devices);
}

/// Q6602: a switch designation with no leader whose switch symbol is plain linework (an `S`
/// the import neither made a block of nor read as a letter) makes its switch on the symbol,
/// never on the lettering: one `S` drawn as one stroke, one as two (its lower bowl drawn
/// backwards). A box by a designation is no switch's symbol, nor is a stroke that is a word's
/// own letter: those designations stay at their lettering, said so for review.
#[test]
fn a_switch_symbol_drawn_as_loose_linework_takes_its_designations_switch() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-7", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("D,b", 100.0, 500.0, 4.0),
        ("3,a", 300.0, 500.0, 4.0),
        ("c", 500.0, 500.0, 4.0),
        ("D,c", 900.0, 500.0, 4.0),
        ("BATH", 900.0, 512.0, 8.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[]);
    // An `S` about `c`, `r` its bowls' radius: its upper bowl round one way, its lower the other.
    let s_stroke = |c: [f64; 2], r: f64| -> Vec<cadaddy_geom::Vec2> {
        let (top, bottom) = (cadaddy_geom::Vec2::new(c[0], c[1] + r), cadaddy_geom::Vec2::new(c[0], c[1] - r));
        let mut pts: Vec<cadaddy_geom::Vec2> =
            (0..=10).map(|i| top + cadaddy_geom::Vec2::from_angle((20.0 + 25.0 * f64::from(i)).to_radians()) * r).collect();
        pts.extend((1..=10).map(|i| bottom + cadaddy_geom::Vec2::from_angle((90.0 - 25.0 * f64::from(i)).to_radians()) * r));
        pts
    };
    let pline = |pts: &[cadaddy_geom::Vec2], closed: bool| {
        EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
            vertices: pts.iter().map(|p| cadaddy_geom::PolyVertex { p: *p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
            closed,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        })
    };
    let two = s_stroke([290.0, 502.0], 3.5);
    let (upper, lower) = two.split_at(11);
    let mut back: Vec<cadaddy_geom::Vec2> = upper.last().into_iter().copied().chain(lower.iter().copied()).collect();
    back.reverse();
    let drawn = [
        pline(&s_stroke([90.0, 502.0], 3.5), false),
        pline(upper, false),
        pline(&back, false),
        pline(
            &[
                cadaddy_geom::Vec2::new(484.0, 496.0),
                cadaddy_geom::Vec2::new(496.0, 496.0),
                cadaddy_geom::Vec2::new(496.0, 508.0),
                cadaddy_geom::Vec2::new(484.0, 508.0),
            ],
            true,
        ),
        pline(&s_stroke([912.0, 516.0], 2.0), false),
    ];
    {
        let Ok(d) = s.doc_mut() else { panic!("no drawing") };
        for k in drawn {
            d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, k).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-7".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-7".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut got: Vec<(String, String, [i64; 2])> = job
        .devices
        .iter()
        .filter(|d| !d.leg.is_empty())
        .map(|d| (d.tag.clone(), d.leg.clone(), [d.at[0].round() as i64, d.at[1].round() as i64]))
        .collect();
    got.sort();
    let want: Vec<(String, String, [i64; 2])> = [("S", "c", [500, 500]), ("S3", "a", [290, 502]), ("SD", "b", [90, 502]), ("SD", "c", [900, 500])]
        .iter()
        .map(|(t, l, p)| (t.to_string(), l.to_string(), *p))
        .collect();
    assert_eq!(got, want, "{r:#}");
    // Each says how its spot was found: the linework symbol, else its lettering (to check).
    let spot =
        |leg: &str, x: f64| job.devices.iter().find(|d| d.leg == leg && (d.at[0] - x).abs() < 20.0).map(|d| d.spot.clone()).unwrap_or_default();
    assert!(spot("b", 90.0).starts_with("at the switch symbol drawn as linework nearest its label D,b on E-7"), "{}", spot("b", 90.0));
    assert!(spot("a", 290.0).starts_with("at the switch symbol drawn as linework"), "{}", spot("a", 290.0));
    assert!(spot("c", 500.0).contains("location to check") && spot("c", 900.0).contains("location to check"), "{:?}", job.devices);
}

/// Q6672 (fix-second-count-drops-electrical-marks): a luminaire schedule read off a sheet the
/// drawing doesn't hold makes the legends strict, and the second count used to drop every mark
/// no legend lists, real electrical work too. A power plan's `AC` (an air curtain's tag, `1`
/// under it) by keynote `2`'s marker, the note AIR CURTAIN RECEPTACLE ... (a list drawn as a
/// table: bare numbers, its column left of the title) is that receptacle on both counts, the
/// note its basis and the air curtain its equipment; the `1` under the tag is no keynote's
/// marker (note 1 names a junction box). A mark with no note by it is still unlisted, and a
/// receptacle's designation (`WP`) by the marker is no device of the note's.
#[test]
fn a_keyed_mark_on_a_power_plan_survives_the_second_count() {
    use cadaddy_mepfix::device_types::{Legend, LegendRow};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan", "discipline": "E"}]}));
    job.sheets_loaded = true;
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("POWER PLAN", 300.0, 150.0, 6.0),
        // The air curtain's number under its tag, keynote 2's marker over it.
        ("1", 100.3, 296.2, 2.0),
        ("2", 100.0, 307.0, 2.0),
        ("P1-7", 106.0, 300.0, 2.0),
        ("ELECTRICAL KEY NOTES", 900.0, 600.0, 4.0),
        ("1", 884.0, 590.0, 2.0),
        ("RUN 3/4 INCH CONDUIT TO ACCESSIBLE JUNCTION BOX", 891.6, 590.0, 2.0),
        // A blank row between the notes, as a table draws them.
        ("2", 884.0, 581.0, 2.0),
        ("AIR CURTAIN RECEPTACLE COORDINATE MAGNETIC SWITCH", 891.6, 581.0, 2.0),
        ("INSTALLATION WITH THE MECHANICAL CONTRACTOR.", 891.6, 577.5, 2.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[("AC", 100.0, 300.0), ("ZQ", 400.0, 300.0), ("WP", 92.0, 302.0)]);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-1".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    // The schedule on a sheet not loaded: one luminaire type.
    let rows: BTreeMap<String, LegendRow> =
        [("LA-1".to_string(), LegendRow { table: "LIGHTING FIXTURE SCHEDULE".into(), description: "LED STRIP 120V".into() })].into_iter().collect();
    let schedule = Legend { types: rows.keys().cloned().collect(), regions: Vec::new(), rows, ..Default::default() };
    let first = device_census(&s, &job, &[], &[]);
    let second = device_census(&s, &job, &[], &[("E-6".to_string(), schedule)]);
    for (count, c) in [("first", &first), ("second", &second)] {
        let ac: Vec<&super::super::readers::ReadDevice> = c.placed.iter().filter(|d| d.tag == "AC").collect();
        assert_eq!(ac.len(), 1, "{count} count keeps the air curtain's receptacle: {:?} unlisted {:?}", c.placed, c.unlisted.keys());
        if count == "second" {
            let Some(dv) = ac.first() else { panic!("no AC") };
            assert_eq!(dv.kind, "receptacle".into(), "{dv:?}");
            assert!(dv.kind_source.starts_with("E-1 keynote 2: AIR CURTAIN RECEPTACLE"), "{dv:?}");
            assert!(dv.keynotes.iter().any(|k| k.contains("keynote 2")), "{dv:?}");
            assert_eq!(dv.equipment, "AC-1", "{dv:?}");
            assert_eq!(dv.circuit, "P1-7", "{dv:?}");
        }
    }
    // A mark no note or legend speaks for is still unlisted on the second count (printed once:
    // stray lettering), no device.
    assert!(second.stray.contains("ZQ") && !second.placed.iter().any(|d| d.tag == "ZQ"), "{:?} {:?}", second.placed, second.stray);
    // A weatherproof designation by the same marker is no device the note names.
    assert!(!second.placed.iter().any(|d| d.tag == "WP"), "{:?}", second.placed);
}

/// A scheduled type mark printed with no circuit label under it (Q6639): a luminaire at the
/// fixture outline it labels (the troffer rectangle under `G4`, the downlight circle by
/// `(DX-3)`, not the keynote hexagon with its `1`), its switch leg from the `(a)` under it. The
/// same mark with no outline or leader by it (the schedule's copy, a note) is no fixture. The
/// mark is kept without its parentheses, a job's types listing it with them or not (Q6745).
#[test]
fn a_bare_fixture_mark_is_a_luminaire_at_its_outline() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-3", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["G4".into(), "(DX-3)".into(), "D".into()];
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("G4", 100.0, 520.0, 4.0),
        ("(DX-3)", 300.0, 500.0, 4.0),
        ("(a)", 300.0, 494.0, 4.0),
        ("1", 321.0, 499.0, 4.0),
        ("D", 500.0, 500.0, 4.0),
        ("D", 700.0, 500.0, 4.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[]);
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
        EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
            vertices: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                .iter()
                .map(|(x, y)| cadaddy_geom::PolyVertex { p: cadaddy_geom::Vec2::new(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                .collect(),
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        })
    };
    if let Ok(d) = s.doc_mut() {
        for k in [
            rect(100.0, 480.0, 140.0, 517.0),
            rect(318.0, 496.0, 328.0, 506.0),
            EntityKind::Circle(Circle { center: Vec3::new(310.0, 510.0, 0.0), radius: 3.0 }),
            EntityKind::Circle(Circle { center: Vec3::new(695.0, 507.0, 0.0), radius: 3.0 }),
        ] {
            d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, k).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-3".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-3".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut got: Vec<(String, String, [i64; 2])> = job
        .devices
        .iter()
        .filter(|d| d.kind.as_str().contains("luminaire"))
        .map(|d| (d.tag.clone(), d.leg.clone(), [d.at[0].round() as i64, d.at[1].round() as i64]))
        .collect();
    got.sort();
    let want: Vec<(String, String, [i64; 2])> = [("D", "", [695, 507]), ("DX-3", "a", [310, 510]), ("G4", "", [120, 499])]
        .iter()
        .map(|(t, l, p)| (t.to_string(), l.to_string(), *p))
        .collect();
    assert_eq!(got, want, "{r:#}");
    assert_eq!(r["luminaires_by_bare_mark"], json!(3), "{r:#}");
    assert!(job.devices.iter().all(|d| d.kind.as_str().contains("luminaire") || d.tag != "D"), "{:?}", job.devices);
}

/// fix-tagged-luminaires-dropped-ex1-regression (Q6906): every luminaire-schedule mark a lighting
/// plan prints as a fixture tag is a luminaire at its drawing, whatever the drawing. The schedule
/// is on a sheet not loaded; its marks are printed in brackets with no circuit label under them.
/// An emergency twin-head type (a row whose words read as an exit sign) is a luminaire's mark, at
/// the circle beside its tag; a strip type drawn as two long lines closed at each end (loose
/// lines, no closed outline) is at its strip; a type whose tag stands by no drawing the readers
/// know is placed at its tag, unsure, rather than left on no plan; a type found at its drawing
/// elsewhere leaves its loose copy (a note) alone; a strip whose fixture a symbol read already
/// (at the strip's end) is that one, no second. Before the fix the twin-head and the strip
/// were dropped and the third type was on no plan.
#[test]
fn every_tagged_schedule_mark_is_a_luminaire_whatever_its_drawing() {
    use cadaddy_doc::Line;
    use cadaddy_mepfix::device_types::{Legend, LegendRow};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-4", "sheet_type": "plan", "discipline": "E"}]}));
    job.sheets_loaded = true;
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHTING PLAN", 300.0, 150.0, 6.0),
        ("(EM-7)", 300.0, 500.0, 4.0),
        ("(LS-3)", 500.0, 520.0, 4.0),
        ("(QZ-5)", 700.0, 500.0, 4.0),
        ("(DN-2)", 900.0, 520.0, 4.0),
        ("(DN-2)", 1200.0, 300.0, 4.0),
        ("(LS-3)", 600.0, 520.0, 4.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[("LS-3", 605.0, 472.0)]);
    if let Ok(d) = s.doc_mut() {
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        for k in [
            // The twin-head unit's body beside its tag.
            EntityKind::Circle(Circle { center: Vec3::new(292.0, 502.0, 0.0), radius: 2.5 }),
            // The strip under its tag: two long sides and a tick across each end.
            line((502.0, 470.0), (502.0, 517.0)),
            line((508.0, 517.0), (508.0, 470.0)),
            line((500.0, 517.0), (510.0, 517.0)),
            line((510.0, 470.0), (500.0, 470.0)),
            // A second strip, its fixture read by the symbol at its lower end.
            line((602.0, 470.0), (602.0, 517.0)),
            line((608.0, 517.0), (608.0, 470.0)),
            line((600.0, 517.0), (610.0, 517.0)),
            line((610.0, 470.0), (600.0, 470.0)),
            // A downlight under the first DN-2.
            EntityKind::Circle(Circle { center: Vec3::new(905.0, 512.0, 0.0), radius: 3.0 }),
        ] {
            d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, k).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-4".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-4".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let row = |d: &str| LegendRow { table: "LIGHTING FIXTURE SCHEDULE".into(), description: d.into() };
    let rows: BTreeMap<String, LegendRow> = [
        ("EM-7", row("COMBO EMERGENCY LED EXIT SIGN, WITH 2 LED LAMPS, SINGLE FACE, BATTERY")),
        ("LS-3", row("LED STRIP; VAPOR TIGHT 4 FT")),
        ("QZ-5", row("DECORATIVE PENDANT")),
        ("DN-2", row("6 IN LED DOWNLIGHT")),
    ]
    .into_iter()
    .map(|(k, r)| (k.to_string(), r))
    .collect();
    let schedule = Legend { types: rows.keys().cloned().collect(), regions: Vec::new(), rows, ..Default::default() };
    let c = device_census(&s, &job, &[], &[("E-6".to_string(), schedule)]);
    let second_strip = |d: &&super::super::readers::ReadDevice| d.at[0] > 590.0 && d.at[0] < 620.0;
    assert_eq!(c.placed.iter().filter(second_strip).count(), 1, "{:?}", c.placed);
    let mut got: Vec<(String, String, [i64; 2], bool)> = c
        .placed
        .iter()
        .filter(|d| d.kind.as_str().contains("luminaire") && !second_strip(d))
        .map(|d| {
            let unsure = d.notes.iter().any(|(k, v)| k == "confidence" && v == "unsure");
            (d.tag.clone(), d.kind.to_string(), [d.at[0].round() as i64, d.at[1].round() as i64], unsure)
        })
        .collect();
    got.sort();
    let want: Vec<(String, String, [i64; 2], bool)> =
        [("DN-2", [905, 512], false), ("EM-7", [292, 502], false), ("LS-3", [505, 494], false), ("QZ-5", [700, 500], true)]
            .iter()
            .map(|(t, p, u)| (t.to_string(), "luminaire".to_string(), *p, *u))
            .collect();
    assert_eq!(got, want, "{:?}", c.placed);
    assert_eq!(c.by_type.get("EM-7"), Some(&1), "{:?}", c.by_type);
    assert_eq!(c.by_type.get("DN-2"), Some(&1), "{:?}", c.by_type);
}

/// fix-photometric-luminaires-duplicated (Q6888): a lighting plan's tag of a scheduled type that
/// stands by no drawing the readers know is still placed at its tag (Q6906) when the only drawing
/// of that type read anywhere is on the photometric plan: that sheet is the lighting designer's
/// copy for the light calculation, not built, so it reads no type on the plans. Before the fix
/// the photometric plan's symbol made the lighting plan's tag lettering and the type was built
/// nowhere.
#[test]
fn a_photometric_plans_reading_leaves_the_lighting_plans_tags_standing() {
    use cadaddy_mepfix::device_types::{Legend, LegendRow};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "E-4", "sheet_type": "plan", "discipline": "E", "title": "LIGHTING PLAN"},
        {"number": "E-9", "sheet_type": "plan", "discipline": "E", "title": "PHOTOMETRIC PLAN"},
    ]}));
    job.sheets_loaded = true;
    let region = |number: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    // The lighting plan: the wall sconce's tag printed clear of its (unread) drawing.
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &[("LIGHTING PLAN", 300.0, 150.0, 6.0), ("(QZ-5)", 700.0, 500.0, 4.0)], &[]);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-4".into(), lo, hi });
    job.sheet_regions.push(region("E-4", 0.0));
    // The photometric plan: the same sconce as a symbol typed by its mark.
    add_sheet(&mut s, &[("PHOTOMETRIC PLAN", 3300.0, 150.0, 6.0)], &[("QZ-5", 3700.0, 480.0)]);
    let top = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-9".into(), lo: hi, hi: top });
    job.sheet_regions.push(region("E-9", 3000.0));
    let rows: BTreeMap<String, LegendRow> =
        [("QZ-5".to_string(), LegendRow { table: "LIGHTING FIXTURE SCHEDULE".into(), description: "LED WALL SCONCE".into() })].into_iter().collect();
    let schedule = Legend { types: rows.keys().cloned().collect(), regions: Vec::new(), rows, ..Default::default() };
    let c = device_census(&s, &job, &[], &[("E-6".to_string(), schedule)]);
    let on = |sheet: &str| -> Vec<[i64; 2]> {
        c.placed
            .iter()
            .filter(|d| d.sheet == sheet && d.tag == "QZ-5" && d.kind.as_str().contains("luminaire"))
            .map(|d| [d.at[0].round() as i64, d.at[1].round() as i64])
            .collect()
    };
    assert_eq!(on("E-9").len(), 1, "the photometric plan's symbol is read: {:?}", c.placed);
    assert_eq!(on("E-4"), vec![[700, 500]], "{:?}", c.placed);
    let unsure = c.placed.iter().filter(|d| d.sheet == "E-4").all(|d| d.notes.iter().any(|(k, v)| k == "confidence" && v == "unsure"));
    assert!(unsure, "{:?}", c.placed);
}

/// fix-leader-symbol-at-tag (Q6718): a wall fixture's type tag printed clear of its symbol with
/// a leader to it names the symbol at the leader's far end. A corridor (each wall's two
/// faces) with a wall sconce drawn as an arc on the lower wall's corridor face at four places,
/// its mark `W7` over its circuit label 5 ft along the corridor, a leader from the mark to the
/// arc (straight, or with a level shoulder first); at the last place two units back to back,
/// an arc on each face of the wall. Plotted and read back as a PDF, the import makes the
/// block round the tag (its lettering), and the arcs stay loose linework. Each luminaire goes
/// on its arc (within 6 in), the back-to-back pair is two, and no second one is made at the
/// tag. Before the fix every one was at its tag, 60-70 in from its arc, and the pair was one.
#[test]
fn a_tag_on_a_leader_names_the_symbol_at_the_leaders_far_end() {
    use cadaddy_doc::{Arc, Drawing, Line};
    let mut d = Drawing::default();
    let add = |d: &mut Drawing, k: EntityKind| {
        d.add(&Space::Model, Common { layer: "E-LITE".into(), ..Common::default() }, k).ok();
    };
    let line = |d: &mut Drawing, a: (f64, f64), b: (f64, f64)| {
        add(d, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
    };
    for y in [995.0, 1000.0, 1072.0, 1077.0] {
        line(&mut d, (200.0, y), (3200.0, y));
    }
    let arc = |d: &mut Drawing, x: f64, y: f64, start: f64| {
        add(d, EntityKind::Arc(Arc { center: Vec3::new(x, y, 0.0), radius: 6.0, start, end: start + std::f64::consts::PI }));
    };
    let xs = [600.0, 1400.0, 2200.0, 2900.0];
    for (i, x) in xs.iter().enumerate() {
        arc(&mut d, *x, 1000.0, 0.0);
        let (tx, ty) = (x + 60.0, 1040.0);
        add(&mut d, EntityKind::Text(text("W7", tx, ty, 9.0)));
        add(&mut d, EntityKind::Text(text("Q-14", tx, ty - 12.0, 9.0)));
        if i % 2 == 0 {
            line(&mut d, (tx - 2.0, ty + 3.0), (x + 3.0, 1005.0));
        } else {
            line(&mut d, (tx - 2.0, ty + 3.0), (tx - 14.0, ty + 3.0));
            line(&mut d, (tx - 14.0, ty + 3.0), (x + 3.0, 1005.0));
        }
    }
    // The last one's twin on the wall's other face.
    arc(&mut d, 2900.0, 995.0, std::f64::consts::PI);
    // 36 x 24 in sheet at 1/8 in = 1 ft (model in inches).
    let opts = cadaddy_io::pdf::PdfOptions {
        paper_mm: Some((24.0 * 25.4, 36.0 * 25.4)),
        landscape: Some(true),
        fit: Some(true),
        window: Some(cadaddy_geom::Bounds2::new(cadaddy_geom::Vec2::new(0.0, 0.0), cadaddy_geom::Vec2::new(36.0 * 96.0, 24.0 * 96.0))),
        margins: Some([0.0; 4]),
        compress: true,
        stamp: Some(false),
        hyperlinks: false,
        ..cadaddy_io::pdf::PdfOptions::default()
    };
    let pdf = cadaddy_io::pdf::pdf(&d, &Space::Model, &opts).unwrap_or_else(|e| panic!("{e}"));
    let imp =
        cadaddy_io::pdf_read::read(&pdf, &cadaddy_io::pdf_read::PdfOptions { scale: Some(96.0), ..cadaddy_io::pdf_read::PdfOptions::default() })
            .unwrap_or_else(|e| panic!("{e}"));
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-901", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.wall_luminaire_types = vec!["W7".into()];
    let lo = s.doc().map_or(0, |d| d.handseed);
    {
        let Ok(sd) = s.doc_mut() else { panic!("no drawing") };
        for (name, b) in imp.drawing.blocks.iter() {
            sd.blocks.insert(name.clone(), b.clone());
        }
        for e in imp.drawing.model.iter() {
            sd.add(&Space::Model, e.common.clone(), e.kind.clone()).ok();
        }
    }
    // The import made a symbol block round each tag: its point is at the tag, off the arc.
    let inserts: Vec<cadaddy_geom::Vec2> = s
        .doc()
        .map(|d| {
            d.model
                .iter()
                .filter_map(|e| match &e.kind {
                    EntityKind::Insert(i) if i.attribs.iter().any(|a| a.tag == "TAG" && a.text.value == "W7") => Some(i.insert.xy()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(inserts.len(), 4, "the import's symbol blocks at the tags");
    assert!(inserts.iter().all(|p| xs.iter().all(|x| cadaddy_geom::Vec2::new(*x, 1003.0).dist(*p) > 40.0)), "{inserts:?}");
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-901".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-901".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 3456.0, 2304.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let lums: Vec<&super::super::readers::ReadDevice> = job.devices.iter().filter(|d| d.kind.as_str().contains("luminaire")).collect();
    let at = |dv: &super::super::readers::ReadDevice| cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]);
    // Each arc drawn (four on the corridor face, the twin on the other face) has its luminaire.
    let arcs: Vec<cadaddy_geom::Vec2> =
        xs.iter().map(|x| cadaddy_geom::Vec2::new(*x, 1003.0)).chain([cadaddy_geom::Vec2::new(2900.0, 992.0)]).collect();
    let got: Vec<[i64; 2]> = lums.iter().map(|dv| [dv.at[0].round() as i64, dv.at[1].round() as i64]).collect();
    assert_eq!(lums.len(), 5, "one luminaire per symbol, none at a tag: {got:?} {r:#}");
    for a in &arcs {
        assert!(lums.iter().any(|dv| at(dv).dist(*a) <= 6.0), "no luminaire within 6 in of the arc at {a:?}: {got:?}");
    }
    for dv in &lums {
        assert!(arcs.iter().any(|a| at(dv).dist(*a) <= 6.0), "a luminaire off every arc: {:?} {got:?}", dv.at);
        assert!(dv.spot.starts_with("at the end of the leader from its label W7 on E-901"), "{}", dv.spot);
        assert_eq!(dv.tag, "W7");
    }
}

#[test]
fn type_mark_shapes_and_leg_letters() {
    for v in ["D", "G4E", "LA-1", "(DX-2)", "OC-32", "\"L2\"", "\u{201C}RF14\u{201D}"] {
        assert!(type_mark_shaped(v), "{v}");
    }
    for v in ["P1-6 x", "la-1", "-A", "123", "(a)", "ABCDEFGHI", ""] {
        assert!(!type_mark_shaped(v), "{v}");
    }
    assert_eq!(leg_letter("(a)"), Some("a".into()));
    assert_eq!(leg_letter(" b "), Some("b".into()));
    assert_eq!(leg_letter("ab"), None);
    assert_eq!(leg_letter("A"), None);
}

/// A type mark lettered like a circuit (`LA-1`, `OC-32`) printed over its circuit label
/// (`P1-6`) is still counted as a mark for the schedules not loaded (Q6639, a set whose every
/// fixture type reads as a panel-circuit). Alone, or over lettering of another size or too
/// far below, it stays a circuit label.
#[test]
fn a_circuit_shaped_mark_over_its_circuit_label_is_a_mark() {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let t = |v: &str, x: f64, y: f64, h: f64| TextItem { value: v.into(), at: cadaddy_geom::Vec2::new(x, y), height: h, rotation: 0.0 };
    let none = BTreeSet::new();
    for mark in ["LA-1", "EX-1", "OC-32"] {
        assert!(circuit_text(mark, &none), "{mark} reads as a circuit");
        let m = t(mark, 100.0, 506.0, 4.0);
        assert!(over_circuit_label(&m, &[m.clone(), t("P1-6", 100.0, 500.0, 4.0)], &none), "{mark}");
        assert!(!over_circuit_label(&m, std::slice::from_ref(&m), &none), "{mark} alone");
        assert!(!over_circuit_label(&m, &[m.clone(), t("P1-6", 100.0, 512.0, 4.0)], &none), "{mark} under a label");
        assert!(!over_circuit_label(&m, &[m.clone(), t("P1-6", 100.0, 470.0, 4.0)], &none), "{mark} label far below");
        assert!(!over_circuit_label(&m, &[m.clone(), t("P1-6", 100.0, 500.0, 12.0)], &none), "{mark} over a title");
        assert!(!over_circuit_label(&m, &[m.clone(), t("NOTE", 100.0, 500.0, 4.0)], &none), "{mark} over a word");
    }
    let nan = t("LA-1", 100.0, 506.0, f64::NAN);
    assert!(!over_circuit_label(&nan, &[t("P1-6", 100.0, 500.0, 4.0)], &none));
}

/// A luminaire read from its mark alone carries its whole circuit label (Q6256): the switch
/// leg after the circuit (`K-1,a`, a two-letter panel's `RP-14,c`) and every circuit number
/// (`M-23,25`), never only the part before the first comma. The typical-room reader then finds
/// the label taken by it and adds no second fixture there.
#[test]
fn a_lone_fixture_mark_keeps_its_labels_switch_leg() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-2", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["W3".into(), "Y2".into()];
    // Lettering 4 high; each mark over its label, no symbol made of the fixture.
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("W3", 100.0, 506.0, 4.0),
        ("K-1,a", 100.0, 494.0, 4.0),
        ("W3", 300.0, 506.0, 4.0),
        ("RP-14,c", 300.0, 494.0, 4.0),
        ("Y2", 500.0, 506.0, 4.0),
        ("M-23,25", 500.0, 494.0, 4.0),
        ("Y2", 700.0, 506.0, 4.0),
        ("N-5", 700.0, 494.0, 4.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[]);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-2".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-2".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut got: Vec<(String, String)> = job.devices.iter().map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    got.sort();
    let want: Vec<(String, String)> =
        [("W3", "K-1,a"), ("W3", "RP-14,c"), ("Y2", "M-23,25"), ("Y2", "N-5")].iter().map(|(t, c)| (t.to_string(), c.to_string())).collect();
    assert_eq!(got, want, "{r:#}");
    assert_eq!(r["luminaires_by_mark_alone"], json!(4), "{r:#}");
    // As the build fills the fixture's properties: its circuit, and its leg apart.
    let legs: Vec<(String, Option<String>)> = job.devices.iter().map(|d| super::super::propfill::split_switch_leg(&d.circuit)).collect();
    assert!(legs.contains(&("K-1".to_string(), Some("a".to_string()))), "{legs:?}");
    assert!(legs.contains(&("RP-14".to_string(), Some("c".to_string()))), "{legs:?}");
    // The same marks in a typical room's view: each label is the read fixture's, no second one.
    let items: Vec<cadaddy_mepfix::sheet_facts::TextItem> = texts
        .iter()
        .map(|(v, x, y, h)| cadaddy_mepfix::sheet_facts::TextItem {
            value: (*v).into(),
            at: cadaddy_geom::Vec2::new(*x, *y),
            height: *h,
            rotation: 0.0,
        })
        .collect();
    let view = super::super::unitmarks::View {
        sheet: "E-2",
        level: "1",
        rect: [0.0, 0.0, 2000.0, 1000.0],
        texts: items.iter().collect(),
        read: job.devices.iter().collect(),
        leaders: None,
        strokes: None,
    };
    let marks = super::super::unitmarks::Marks {
        luminaires: ["W3".to_string(), "Y2".to_string()].into(),
        wall_luminaires: BTreeSet::new(),
        leg_rule: None,
        sheet_numbers: BTreeSet::new(),
    };
    let again = super::super::unitmarks::read_view(&view, &[], &marks);
    assert!(again.is_empty(), "a second fixture on a label the mark's fixture took: {again:?}");
}

/// Every receptacle drawn on a plan is read, whatever lettering lies near it (Q6246): one in a
/// round table's outline that holds a keynote number and its circuit lettered small (no
/// callout bubble to sheet K-3: a bubble's lettering fills it), one beside a letter the
/// lettering reader made of furniture strokes (`H` five times its label's height: no type
/// mark), one by a fixture's mark printed over that fixture's own circuit label (`H` over
/// `K-1,a`: the mark is the label's, the receptacle's is `K-1`), and one by a fixture's mark
/// over its circuit with no divider between them (`X` over `S-1`: no bubble to sheet S-1).
#[test]
fn receptacles_by_a_round_table_or_a_giant_letter_are_read() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan"}]}));
    // General sheets numbered like panel K's circuits: `K-3` in a round reads as a callout to
    // one of them.
    job.index = Some(json!({"sheets": [
        {"number": "E-1", "title": "FIRST FLOOR POWER PLAN", "discipline": "E", "type": "plan", "level": "1"},
        {"number": "K-1", "title": "COVER SHEET", "discipline": "K", "type": "general", "level": ""},
        {"number": "K-3", "title": "CODE PLAN", "discipline": "K", "type": "general", "level": ""},
        {"number": "S-1", "title": "FOUNDATION PLAN", "discipline": "S", "type": "plan", "level": "1"},
        {"number": "E-5", "title": "ELECTRICAL DETAILS", "discipline": "E", "type": "detail", "level": ""}
    ]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["H".into()];
    // Lettering 2 high. The table: a round 40 across at (200, 500), keynote `12` and circuit
    // `K-3` lettered inside it, its receptacle at (185, 490). The giant `H` (10 high) 12 off
    // the receptacle at (600, 500). A real downlight `H` (2 high) over its `K-1` at (900, 500).
    // The receptacle tagged `K-1` whose symbol the import put between `H` and `K-1,a`.
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("12", 195.0, 506.0, 2.0),
        ("K-3", 194.0, 492.0, 2.0),
        ("H", 608.0, 506.0, 10.0),
        ("H", 899.0, 504.0, 2.0),
        ("H", 1202.0, 505.0, 2.0),
        ("K-1,a", 1202.0, 502.0, 2.0),
        ("X", 1500.0, 506.0, 2.0),
        ("S-1", 1500.0, 502.0, 2.0),
    ];
    // And a receptacle at (1504, 503) beside a fixture's mark `X` over its circuit `S-1`
    // (no divider between them: no bubble to sheet S-1).
    let syms: Vec<(&str, f64, f64)> =
        vec![("K-3", 185.0, 490.0), ("K-9", 600.0, 500.0), ("K-1", 900.0, 500.0), ("K-1", 1202.0, 503.3), ("K-5", 1504.0, 503.0)];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &syms);
    if let Ok(d) = s.doc_mut() {
        let common = Common { layer: "PDF".into(), ..Common::default() };
        d.add(&Space::Model, common.clone(), EntityKind::Circle(Circle { center: Vec3::new(200.0, 500.0, 0.0), radius: 20.0 })).ok();
        // A callout bubble the import made a symbol of (its circle and divider), its sheet
        // number `E-5` its tag, its detail `2` lettered over it: no receptacle on "E-5".
        let mut b = Block::new("PDF-SYM-9");
        for kind in [
            EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 6.0 }),
            EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(-6.0, 0.0, 0.0), b: Vec3::new(6.0, 0.0, 0.0) }),
        ] {
            b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: Common::default(), kind });
        }
        d.blocks.insert("PDF-SYM-9".into(), std::sync::Arc::new(b));
        let attrib = Attrib {
            tag: "TAG".into(),
            text: text("E-5", 1797.0, 496.0, 2.0),
            invisible: false,
            constant: false,
            prompt: String::new(),
            props: AttribProps::default(),
            multiline: None,
            modes: AttribModes::default(),
        };
        let ins = Insert {
            block: "PDF-SYM-9".into(),
            insert: Vec3::new(1800.0, 500.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![attrib],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, common.clone(), EntityKind::Insert(ins)).ok();
        d.add(&Space::Model, common, EntityKind::Text(text("2", 1799.0, 502.0, 2.0))).ok();
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-1".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut got: Vec<(String, String)> = job.devices.iter().map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    got.sort();
    let want: Vec<(String, String)> = [("H", "K-1"), ("H", "K-1,a"), ("REC", "K-1"), ("REC", "K-3"), ("REC", "K-5"), ("REC", "K-9")]
        .iter()
        .map(|(t, c)| (t.to_string(), c.to_string()))
        .collect();
    assert_eq!(got, want, "{r:#}");
    assert!(job.devices.iter().all(|d| d.circuit != "E-5"), "the bubble: {:?}", job.devices);
    // The `H` over `K-1,a` is a fixture of its own beside the receptacle.
    let by_mark = job.devices.iter().filter(|d| d.tag == "H" && d.at[0] > 1100.0).count();
    assert_eq!(by_mark, 1, "{:?}", job.devices);
}

/// Q6354: an enlarged electrical plan draws the luminaires built into casework only as their
/// junction boxes, each tagged with its luminaire type, circuit and switch leg; the type is
/// in the set's fixture schedule but has no cut sheet among the submittals (the millwork
/// maker supplies it). Each box is that luminaire, on that circuit, its connection said: the
/// box symbol tagged `J` with the type over its label beside it, a box symbol the import
/// tagged with its circuit (`J` lettered in it, the type over it), and a box with the type
/// and label in one text. A receptacle stays one; a ceiling luminaire is no casework's.
#[test]
fn a_junction_box_tagged_with_a_luminaire_type_is_that_luminaire_built_into_casework() {
    let mut s = crate::Session::new();
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 9000, 2000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "E-0", "discipline": "E", "sheet_type": "legend", "level": ""},
        {"number": "E-1", "discipline": "E", "sheet_type": "plan", "level": "1"}
    ]}));
    job.sheets_loaded = true;
    // The submittals' luminaires: the downlight only.
    job.luminaire_types = vec!["H".into()];
    // The fixture schedule (E-0): the downlight and the strip light in the millwork.
    let schedule: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHT FIXTURE SCHEDULE", 2250.0, 800.0, 8.0),
        ("FIXTURE", 2005.0, 780.0, 5.0),
        ("DESCRIPTION", 2045.0, 780.0, 5.0),
        ("MANUFACTURER", 2125.0, 780.0, 5.0),
        ("H", 2005.0, 765.0, 4.0),
        ("LED DOWNLIGHT", 2045.0, 765.0, 4.0),
        ("MAKER ONE", 2125.0, 765.0, 4.0),
        ("X3", 2005.0, 753.0, 4.0),
        ("LED STRIP IN MILLWORK", 2045.0, 753.0, 4.0),
        ("MAKER TWO", 2125.0, 753.0, 4.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &schedule, &[]);
    let line = |a: (f64, f64), b: (f64, f64)| cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) };
    let mut lines: Vec<cadaddy_doc::Line> = [790.0, 772.0, 760.0, 748.0].map(|y| line((2000.0, y), (2200.0, y))).to_vec();
    lines.extend([2000.0, 2040.0, 2120.0, 2200.0].map(|x| line((x, 790.0), (x, 748.0))));
    if let Ok(d) = s.doc_mut() {
        for l in lines {
            d.add(&Space::Model, Common::default(), EntityKind::Line(l)).ok();
        }
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-0".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [1900.0, 600.0, 2700.0, 1000.0], ..region("E-0", "", "E", "legend", 1900.0) });
    // The enlarged plan (E-1), lettering 2 high. Box 1: a `J` symbol at (3300, 500), `X3` over
    // `K-4,b` beside it. Box 2: a symbol the import tagged `K-6,b` at (3700, 500), `J` lettered
    // in it, `X3` over it. Box 3: a `J` symbol at (4100, 500), `X3 K-12,b` beside it. A
    // receptacle `K-8` at (4500, 500); a downlight `H` over `K-2,a` at (4900, 500).
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("X3", 3306.0, 504.5, 2.0),
        ("K-4,b", 3306.0, 502.0, 2.0),
        ("J", 3700.0, 500.0, 2.0),
        ("X3", 3700.0, 506.0, 2.0),
        ("X3 K-12,b", 4106.0, 503.0, 2.0),
        ("H", 4900.0, 504.5, 2.0),
    ];
    let syms: Vec<(&str, f64, f64)> =
        vec![("J", 3300.0, 500.0), ("K-6,b", 3700.0, 500.0), ("J", 4100.0, 500.0), ("K-8", 4500.0, 500.0), ("K-2,a", 4900.0, 500.0)];
    let lo = hi;
    add_sheet(&mut s, &texts, &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [3000.0, 0.0, 6000.0, 1000.0], ..region("E-1", "1", "E", "plan", 3000.0) });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let on_e1: Vec<_> = job.devices.iter().filter(|d| d.sheet == "E-1").collect();
    let mut x3: Vec<(f64, String)> = on_e1.iter().filter(|d| d.tag == "X3").map(|d| (d.at[0], d.circuit.clone())).collect();
    x3.sort_by(|a, b| a.0.total_cmp(&b.0));
    let circuits: Vec<&str> = x3.iter().map(|(_, c)| c.as_str()).collect();
    assert_eq!(circuits, ["K-4,b", "K-6,b", "K-12,b"], "{on_e1:#?} {r:#}");
    // At their boxes, one object each: no junction box beside, no receptacle on the label.
    let xs: Vec<f64> = x3.iter().map(|(x, _)| *x).collect();
    assert_eq!(xs, [3300.0, 3700.0, 4100.0], "{on_e1:#?}");
    assert!(!on_e1.iter().any(|d| d.tag == "J" || d.kind.as_str().contains("junction")), "{on_e1:#?}");
    let recs: Vec<&str> = on_e1.iter().filter(|d| d.kind == "receptacle".into()).map(|d| d.circuit.as_str()).collect();
    assert_eq!(recs, ["K-8"], "{on_e1:#?}");
    for d in on_e1.iter().filter(|d| d.tag == "X3") {
        assert_eq!(d.kind, "luminaire".into(), "{d:?}");
        assert!(d.kind_source.contains("LIGHT FIXTURE SCHEDULE") && d.kind_source.contains("MILLWORK"), "{d:?}");
        assert!(d.connection.contains("junction box") && d.connection.contains("X3") && d.connection.contains("E-1"), "{d:?}");
    }
    let h = on_e1.iter().find(|d| d.tag == "H").unwrap_or_else(|| panic!("{on_e1:#?}"));
    assert!(h.connection.is_empty() && h.kind == "luminaire".into(), "{h:?}");
    // In the model: mounted in the casework (not at the ceiling), the connection and where it
    // stands said.
    super::super::readers::place_devices(&mut s, &job.devices, "test").unwrap_or_else(|e| panic!("{e}"));
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(d.building_spec.as_deref().unwrap_or("")).unwrap_or_else(|e| panic!("{e}"));
    let f = |t: &cadaddy_walk3d::tags::ElementTag, k: &str| t.fields.get(k).map(|v| v.value.clone()).unwrap_or_default();
    let tags: Vec<_> = sp.tags.iter().filter(|t| f(t, "type") == "X3").collect();
    assert_eq!(tags.len(), 3, "{:?}", sp.tags);
    for t in &tags {
        assert_eq!(f(t, "mount"), "casework", "{t:?}");
        assert_eq!(f(t, "device_kind"), "luminaire", "{t:?}");
        assert!(f(t, "connection").contains("junction box"), "{t:?}");
        assert_eq!(f(t, "position_provenance"), "drawn", "{t:?}");
    }
    let h = sp.tags.iter().find(|t| f(t, "type") == "H").unwrap_or_else(|| panic!("{:?}", sp.tags));
    assert_eq!(f(h, "mount"), "ceiling");
}

/// Q6354: the build lays the casework luminaires out by the casework detail an architectural
/// sheet draws (a counter's elevation: its dimension string from the end through each
/// fixture, a height note by the type's tag), the electrical plan's boxes diagrammatic; the
/// same detail on an electrical sheet is not the architect's and lays out nothing.
#[test]
fn the_build_lays_casework_luminaires_out_by_the_architectures_detail() {
    let elevation = |s: &mut crate::Session, x0: f64| {
        let Ok(d) = s.doc_mut() else { panic!("no drawing") };
        let mut lines = Vec::new();
        let y = -10.0;
        lines.push(((x0 - 1.0, y), (x0 + 61.0, y)));
        for x in [0.0, 6.0, 30.0, 54.0, 60.0] {
            lines.push(((x0 + x - 0.5, y - 0.5), (x0 + x + 0.5, y + 0.5)));
            lines.push(((x0 + x, y + 1.0), (x0 + x, 18.0)));
        }
        lines.push(((x0 + 30.5, 37.0), (x0 + 30.0, 21.0)));
        for (a, b) in lines {
            let l = cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) };
            d.add(&Space::Model, Common::default(), EntityKind::Line(l)).ok();
        }
        for (v, x, yy) in [
            ("6\"", 2.0, y + 0.4),
            ("2'-0\"", 16.0, y + 0.4),
            ("2'-0\"", 40.0, y + 0.4),
            ("6\"", 55.5, y + 0.4),
            ("X3", 30.0, 38.0),
            ("42\" AFF", 33.0, 30.0),
        ] {
            d.add(&Space::Model, Common::default(), EntityKind::Text(text(v, x0 + x, yy, 1.5))).ok();
        }
    };
    let casework = |x: f64| super::super::readers::ReadDevice {
        tag: "X3".into(),
        at: [x, 500.0],
        kind: "luminaire".into(),
        level: "Level 1".into(),
        connection: "E-1 draws a junction box (J) tagged with luminaire type X3".into(),
        ..Default::default()
    };
    for (discipline, laid_out) in [("A", true), ("E", false)] {
        let mut s = crate::Session::new();
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let lo = s.doc().map_or(0, |d| d.handseed);
        elevation(&mut s, 0.0);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: "A-50".into(), lo, hi });
        job.sheet_regions.push(SheetRegion { rect: [-100.0, -100.0, 200.0, 200.0], ..region("A-50", "", discipline, "detail", -100.0) });
        // Three boxes drawn unevenly along a counter (1 unit = 1 inch), and a ceiling light.
        let mut devices = vec![
            casework(1000.0),
            casework(1050.0),
            casework(1070.0),
            super::super::readers::ReadDevice { tag: "H".into(), at: [1030.0, 500.0], kind: "luminaire".into(), ..Default::default() },
        ];
        let laid = s.doc().map(|d| casework_luminaires(d, &job, &mut [&mut devices[..]], 1.0)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(laid.luminaires, 3, "{laid:?}");
        if !laid_out {
            assert_eq!((laid.heights, laid.moved), (0, 0), "an electrical sheet's detail: {laid:?}");
            assert_eq!(laid.undimensioned, vec!["X3".to_string()]);
            assert!(devices.iter().all(|d| d.drawn_at.is_none() && d.aff_in.is_none()), "{devices:?}");
            continue;
        }
        assert_eq!((laid.heights, laid.moved), (3, 3), "{laid:?}");
        let mut xs: Vec<f64> = devices.iter().take(3).map(|d| (d.at[0] * 10.0).round() / 10.0).collect();
        xs.sort_by(f64::total_cmp);
        assert_eq!(xs.windows(2).map(|w| ((w[1] - w[0]) * 10.0).round() / 10.0).collect::<Vec<_>>(), vec![24.0, 24.0], "{xs:?}");
        for d in devices.iter().take(3) {
            assert_eq!(d.aff_in, Some(42.0), "{d:?}");
            assert!(d.aff_note.contains("A-50"), "{d:?}");
            assert!(d.moved.contains("A-50") && d.moved.contains("from the casework's end") && d.drawn_at.is_some(), "{d:?}");
        }
        assert_eq!(devices[3].at, [1030.0, 500.0], "the ceiling light stays");
    }
}

/// A luminaire's label (its type mark over its circuit, `F` over `Q-3`) set clear of the light,
/// over a tub with a leader to the wall light, labels whatever symbol the import found beside
/// it (the tub's drain): that symbol is no receptacle on the luminaire's circuit, whether the
/// mark is lettering or another symbol's tag. A receptacle by its circuit alone, or with its
/// designation over it (`GFCI`), stays one.
#[test]
fn a_circuit_label_under_a_luminaires_type_mark_is_no_receptacle() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.wall_luminaire_types = vec!["F".into()];
    job.luminaire_types = vec!["XB".into()];
    // Lettering 2 high. `F` over `Q-3` (the label's circuit is the drain symbol's tag) at
    // x 300; an exit sign's `XB` over `Q-2`, its mark a symbol's tag, at x 1100; a plain
    // receptacle `Q-5` at x 700; a GFCI one, `GFCI` over `Q-7`, at x 1500.
    let texts: Vec<(&str, f64, f64, f64)> = vec![("F", 300.0, 504.5, 2.0), ("GFCI", 1500.0, 504.5, 2.0)];
    let syms: Vec<(&str, f64, f64)> =
        vec![("Q-3", 300.0, 502.0), ("Q-5", 700.0, 502.0), ("XB", 1100.0, 504.5), ("Q-2", 1100.0, 502.0), ("Q-7", 1500.0, 502.0)];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-1".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut receptacles: Vec<(String, String)> =
        job.devices.iter().filter(|d| d.kind == "receptacle".into()).map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    receptacles.sort();
    assert_eq!(receptacles, [("GFCI".to_string(), "Q-7".to_string()), ("REC".to_string(), "Q-5".to_string())], "{r:#}");
}

/// Q6887: a luminaire type the set schedules in a circuit's shape (`W7-3`, `W7-5`: a family of
/// wall lights) is that luminaire's mark where no electrical sheet letters another circuit of
/// panel `W7`: the symbol it tags is that luminaire, not a receptacle on circuit 5. Where the
/// plans do letter that panel's circuits (`Q-5`, a receptacle's), a scheduled `Q-4` stays a
/// circuit label, as before.
#[test]
fn a_scheduled_type_shaped_like_a_circuit_is_that_luminaire() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["W7-3".into(), "W7-5".into(), "Q-4".into()];
    let syms: Vec<(&str, f64, f64)> =
        vec![("W7-3", 300.0, 502.0), ("W7-5", 500.0, 502.0), ("W7-5", 700.0, 502.0), ("Q-5", 900.0, 502.0), ("Q-4", 1100.0, 502.0)];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &[], &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-1".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut luminaires: Vec<String> = job.devices.iter().filter(|d| d.kind.as_str().contains("luminaire")).map(|d| d.tag.clone()).collect();
    luminaires.sort();
    assert_eq!(luminaires, ["W7-3", "W7-5", "W7-5"], "{r:#}");
    let mut receptacles: Vec<String> = job.devices.iter().filter(|d| d.kind == "receptacle".into()).map(|d| d.circuit.clone()).collect();
    receptacles.sort();
    assert_eq!(receptacles, ["Q-4", "Q-5"], "{r:#}");
}

/// An electrical plan's region for these tests: sheet `number` over `x0..x1` on level 1.
fn plan_region(number: &str, x0: f64, x1: f64) -> SheetRegion {
    SheetRegion {
        number: number.into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [x0, 0.0, x1, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }
}

/// Q6885: a luminaire schedule's mark in a circuit's shape (`EM-2`, `XT-3`) printed over the
/// circuit label the import tagged a symbol with (`EM-2` over `L2-8`) is that symbol's type: the
/// symbol is that luminaire on circuit L2-8, never a receptacle on it, and the mark outranks what
/// its drawing resembles. A symbol its circuit alone labels stays a receptacle.
#[test]
fn a_scheduled_mark_shaped_like_a_circuit_over_its_label_is_that_luminaire() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["EM-2".into(), "XT-3".into()];
    // Lettering 2 high: each mark printed just over its symbol's circuit label.
    let texts: Vec<(&str, f64, f64, f64)> = vec![("EM-2", 300.0, 505.2, 2.0), ("XT-3", 700.0, 505.2, 2.0)];
    let syms: Vec<(&str, f64, f64)> = vec![("L2-8", 300.0, 502.0), ("L2-8", 700.0, 502.0), ("L2-9", 1100.0, 502.0)];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(plan_region("E-1", 0.0, 2000.0));
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut luminaires: Vec<(String, String)> =
        job.devices.iter().filter(|d| d.kind.as_str().contains("luminaire")).map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    luminaires.sort();
    assert_eq!(luminaires, [("EM-2".to_string(), "L2-8".to_string()), ("XT-3".to_string(), "L2-8".to_string())], "{r:#}");
    let receptacles: Vec<String> = job.devices.iter().filter(|d| d.kind == "receptacle".into()).map(|d| d.circuit.clone()).collect();
    assert_eq!(receptacles, ["L2-9"], "{r:#}");
}

/// Q6885: on a lighting plan (its title names lighting and no power) a circuit label at a symbol
/// no legend drawing makes a receptacle (a homerun's arrow labelled `L2-14`) is wiring
/// annotation: the circuit of the fixtures on that run, never a receptacle. A receptacle mark
/// printed by it (`GFCI`) still makes one, and a power plan's, or a combined lighting and power
/// plan's, circuit label by a symbol is a receptacle as before. The devices are reported per
/// sheet by kind.
#[test]
fn a_circuit_label_on_a_lighting_plan_is_no_receptacle() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "E-2", "sheet_type": "plan", "title": "LEVEL 1 LIGHTING PLAN"},
        {"number": "E-3", "sheet_type": "plan", "title": "LEVEL 1 POWER PLAN"},
        {"number": "E-4", "sheet_type": "plan", "title": "LIGHTING AND POWER PLAN"}
    ]}));
    job.sheets_loaded = true;
    for (sheet, x0, texts, syms) in [
        ("E-2", 0.0, vec![("GFCI", 1100.0, 504.5, 2.0)], vec![("L2-14", 300.0, 502.0), ("L2-15", 700.0, 502.0), ("L2-3", 1100.0, 502.0)]),
        ("E-3", 2000.0, vec![], vec![("L2-5", 2300.0, 502.0)]),
        ("E-4", 4000.0, vec![], vec![("L2-11", 4300.0, 502.0)]),
    ] {
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(&mut s, &texts, &syms);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: sheet.into(), lo, hi });
        job.sheet_regions.push(plan_region(sheet, x0, x0 + 2000.0));
    }
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut receptacles: Vec<(String, String, String)> =
        job.devices.iter().filter(|d| d.kind == "receptacle".into()).map(|d| (d.sheet.clone(), d.tag.clone(), d.circuit.clone())).collect();
    receptacles.sort();
    let want: Vec<(String, String, String)> = [("E-2", "GFCI", "L2-3"), ("E-3", "REC", "L2-5"), ("E-4", "REC", "L2-11")]
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
    assert_eq!(receptacles, want, "{r:#}");
    let by_sheet = &r["devices_by_sheet"];
    assert_eq!(by_sheet["E-2"]["receptacle"], 1, "{r:#}");
    assert_eq!(by_sheet["E-3"]["receptacle"], 1, "{r:#}");
}

/// Q6881: an OCR reading the PDF import kept for review (a lone letter misread off a hatch or a
/// corner) is no device mark. Two lone downlight marks `H` over their circuits: the one drawn is
/// a luminaire, the one on the review layer is none.
#[test]
fn an_ocr_reading_kept_for_review_is_no_devices_mark() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["H".into()];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &[("H", 300.0, 506.0, 4.0), ("G-1,a", 300.0, 494.0, 4.0), ("G-2,a", 700.0, 494.0, 4.0)], &[]);
    if let Ok(d) = s.doc_mut() {
        let common = Common { layer: cadaddy_io::pdf_read::OCR_REVIEW_LAYER.into(), ..Common::default() };
        d.add(&Space::Model, common, EntityKind::Text(text("H", 700.0, 506.0, 4.0))).ok();
    }
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "E-1".into(),
        level: "1".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    });
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let lights: Vec<(String, String)> = job.devices.iter().filter(|d| d.tag == "H").map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    assert_eq!(lights, [("H".to_string(), "G-1,a".to_string())], "{r:#}");
}

/// Q6952: a plan drawn once for each of two buildings built alike (`POWER PLAN S. BLDG`, `POWER
/// PLAN N. BLDG`) shows two places, however alike: the junction box each draws at the same spot
/// is two boxes. Untitled, the two plans are one place shown twice, and the box is one.
#[test]
fn alike_plans_of_two_named_buildings_keep_each_ones_devices() {
    let count = |titles: [&str; 2]| {
        let mut s = crate::Session::new();
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheets = Some(json!({"sheets": [
            {"number": "A-1", "discipline": "A", "sheet_type": "plan", "level": "1", "title": "FLOOR PLAN"},
            {"number": "E-1", "discipline": "E", "sheet_type": "plan", "level": "1", "title": titles[0]},
            {"number": "E-2", "discipline": "E", "sheet_type": "plan", "level": "1", "title": titles[1]},
        ]}));
        job.sheets_loaded = true;
        let rooms = [("101", 100.0, 100.0), ("102", 300.0, 100.0), ("103", 300.0, 300.0), ("104", 100.0, 300.0), ("105", 200.0, 420.0)];
        for (i, sheet) in ["A-1", "E-1", "E-2"].into_iter().enumerate() {
            let dx = 2000.0 * i as f64;
            let lo = s.doc().map_or(0, |d| d.handseed);
            let texts: Vec<(&str, f64, f64, f64)> = rooms.iter().map(|(n, x, y)| (*n, x + dx, *y, 6.0)).collect();
            let symbols: Vec<(&str, f64, f64)> = if i == 0 { Vec::new() } else { vec![("J", 180.0 + dx, 220.0)] };
            add_sheet(&mut s, &texts, &symbols);
            let hi = s.doc().map_or(0, |d| d.handseed);
            job.sheet_spans.push(SheetSpan { sheet: sheet.into(), lo, hi });
            job.sheet_regions.push(SheetRegion {
                number: sheet.into(),
                level: "1".into(),
                discipline: if i == 0 { "A" } else { "E" }.into(),
                kind: "plan".into(),
                rect: [dx, 0.0, dx + 1000.0, 600.0],
                area: None,
                title_block: None,
                not_built: String::new(),
                levels: Vec::new(),
                view: None,
            });
        }
        let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
        let mut sheets: Vec<String> = job.devices.iter().filter(|d| d.tag == "J").map(|d| d.sheet.clone()).collect();
        sheets.sort();
        (sheets, r)
    };
    let (one, r) = count(["POWER PLAN", "POWER PLAN"]);
    assert_eq!(one.len(), 1, "one place shown twice: {one:?} {r:#}");
    let (two, r) = count(["POWER PLAN S. BLDG", "POWER PLAN N. BLDG"]);
    assert_eq!(two, ["E-1", "E-2"], "{r:#}");
}

/// Q6952: the legends on the sheets not loaded are read for every mark the plans print that no
/// loaded legend or schedule lists, a mark counted already (a plumbing plan's `FW` read by its
/// symbol) as much as an unlisted one; a mark a loaded legend lists asks for nothing. Before,
/// only an unlisted, stray or unread mark asked, so `FW` waited on a junk mark to send for it.
#[test]
fn a_counted_mark_no_loaded_legend_lists_sends_for_the_unloaded_legends() {
    let mut c = DeviceCensus::default();
    c.by_type.insert("FW".into(), 12);
    c.by_type.insert("j".into(), 7);
    c.legend_types.insert("J".into());
    let (plan_tags, asking) = marks_asking_unloaded(&c);
    assert_eq!(plan_tags.into_iter().collect::<Vec<_>>(), ["FW", "J"]);
    assert_eq!(asking.into_iter().collect::<Vec<_>>(), ["FW"]);
    // A mark the loaded sheets list as no device (a casework schedule's row) asks for nothing.
    c.listed_marks.insert("FW".into());
    assert!(marks_asking_unloaded(&c).1.is_empty());
    // Unread lettering asks once printed often enough.
    c.unread_marks.insert("LA-1".into(), MIN_UNREAD_MARK_REPEATS);
    c.unread_marks.insert("X9".into(), 1);
    assert_eq!(marks_asking_unloaded(&c).1.into_iter().collect::<Vec<_>>(), ["LA-1"]);
}
