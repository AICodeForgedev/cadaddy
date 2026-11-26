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
    let mut receptacles: Vec<&str> = census.placed.iter().filter(|d| d.kind == "receptacle").map(|d| d.circuit.as_str()).collect();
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
    assert!(a.iter().all(|d| d.kind == "luminaire" && d.ifc_class == "IfcLightFixture"), "{a:?}");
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
    let kinds: Vec<(String, String, String)> = census.placed.iter().map(|d| (d.tag.clone(), d.kind.clone(), d.kind_source.clone())).collect();
    assert!(of("A").is_empty() && of("C").is_empty(), "marks typed by another trade's legend: {kinds:?} ({:?})", census.not_device);
    assert!(census.placed.iter().all(|d| !d.kind_source.starts_with("QA-0 SYMBOLS LEGEND: A") && !d.kind_source.starts_with("QS-0")), "{kinds:?}");
    // Unlisted: `A`, printed three times, a question; `C`, printed twice, stray lettering.
    assert!(census.unlisted.contains_key("A") && census.stray.contains("C"), "{:?} {:?} ({:?})", census.unlisted, census.stray, census.not_device);
    assert!(of("D").len() == 2 && of("D").iter().all(|d| d.kind == "receptacle"), "a row naming a device: {kinds:?}");
    assert!(of("Q").len() == 2 && of("Q").iter().all(|d| d.kind == "legend:night glow marker 24v"), "an electrical legend: {kinds:?}");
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
            assert_eq!(dv.kind, "receptacle", "{dv:?}");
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
        .filter(|d| d.kind.contains("luminaire"))
        .map(|d| (d.tag.clone(), d.leg.clone(), [d.at[0].round() as i64, d.at[1].round() as i64]))
        .collect();
    got.sort();
    let want: Vec<(String, String, [i64; 2])> = [("D", "", [695, 507]), ("DX-3", "a", [310, 510]), ("G4", "", [120, 499])]
        .iter()
        .map(|(t, l, p)| (t.to_string(), l.to_string(), *p))
        .collect();
    assert_eq!(got, want, "{r:#}");
    assert_eq!(r["luminaires_by_bare_mark"], json!(3), "{r:#}");
    assert!(job.devices.iter().all(|d| d.kind.contains("luminaire") || d.tag != "D"), "{:?}", job.devices);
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
        .filter(|d| d.kind.contains("luminaire") && !second_strip(d))
        .map(|d| {
            let unsure = d.notes.iter().any(|(k, v)| k == "confidence" && v == "unsure");
            (d.tag.clone(), d.kind.clone(), [d.at[0].round() as i64, d.at[1].round() as i64], unsure)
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
            .filter(|d| d.sheet == sheet && d.tag == "QZ-5" && d.kind.contains("luminaire"))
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
    let lums: Vec<&super::super::readers::ReadDevice> = job.devices.iter().filter(|d| d.kind.contains("luminaire")).collect();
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
    assert!(!on_e1.iter().any(|d| d.tag == "J" || d.kind.contains("junction")), "{on_e1:#?}");
    let recs: Vec<&str> = on_e1.iter().filter(|d| d.kind == "receptacle").map(|d| d.circuit.as_str()).collect();
    assert_eq!(recs, ["K-8"], "{on_e1:#?}");
    for d in on_e1.iter().filter(|d| d.tag == "X3") {
        assert_eq!(d.kind, "luminaire", "{d:?}");
        assert!(d.kind_source.contains("LIGHT FIXTURE SCHEDULE") && d.kind_source.contains("MILLWORK"), "{d:?}");
        assert!(d.connection.contains("junction box") && d.connection.contains("X3") && d.connection.contains("E-1"), "{d:?}");
    }
    let h = on_e1.iter().find(|d| d.tag == "H").unwrap_or_else(|| panic!("{on_e1:#?}"));
    assert!(h.connection.is_empty() && h.kind == "luminaire", "{h:?}");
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
        job.devices.iter().filter(|d| d.kind == "receptacle").map(|d| (d.tag.clone(), d.circuit.clone())).collect();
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
    let mut luminaires: Vec<String> = job.devices.iter().filter(|d| d.kind.contains("luminaire")).map(|d| d.tag.clone()).collect();
    luminaires.sort();
    assert_eq!(luminaires, ["W7-3", "W7-5", "W7-5"], "{r:#}");
    let mut receptacles: Vec<String> = job.devices.iter().filter(|d| d.kind == "receptacle").map(|d| d.circuit.clone()).collect();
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
        job.devices.iter().filter(|d| d.kind.contains("luminaire")).map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    luminaires.sort();
    assert_eq!(luminaires, [("EM-2".to_string(), "L2-8".to_string()), ("XT-3".to_string(), "L2-8".to_string())], "{r:#}");
    let receptacles: Vec<String> = job.devices.iter().filter(|d| d.kind == "receptacle").map(|d| d.circuit.clone()).collect();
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
        job.devices.iter().filter(|d| d.kind == "receptacle").map(|d| (d.sheet.clone(), d.tag.clone(), d.circuit.clone())).collect();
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

/// A lone fixture mark is printed as the schedule prints its type, in its label's lettering: a
/// lower-case leg letter over a circuit (`d` over `Q-11`) is a switch leg, and a letter read
/// from linework at another size is no mark: neither is a luminaire of type D.
#[test]
fn a_lone_leg_letter_over_a_circuit_is_no_luminaire() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan"}]}));
    job.sheets_loaded = true;
    job.luminaire_types = vec!["D".into()];
    // And a `D` read from linework, lettered two and a half times the label's height, over a
    // feeder's tag.
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("D", 300.0, 506.0, 4.0),
        ("Q-2", 300.0, 494.0, 4.0),
        ("d", 700.0, 506.0, 4.0),
        ("Q-11", 700.0, 494.0, 4.0),
        ("D", 1100.0, 508.0, 10.0),
        ("QP1-5", 1110.0, 494.0, 4.0),
    ];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &[]);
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
    let luminaires: Vec<(String, String)> =
        job.devices.iter().filter(|d| d.kind.contains("luminaire")).map(|d| (d.tag.clone(), d.circuit.clone())).collect();
    assert_eq!(luminaires, [("D".to_string(), "Q-2".to_string())], "{r:#}");
}

/// A unit's PTAC no plan connects (its feed only a keynote) takes its connection on the circuit
/// the typical panel's schedule names it on; a fan the plans connect gets no second one.
#[test]
fn a_unit_ptac_is_connected_on_its_panel_schedules_circuit() {
    let mut sp = cadaddy_walk3d::BuildingSpec::default();
    sp.mep.panel_schedules = vec![cadaddy_walk3d::PanelSchedule {
        panel: "G".into(),
        typical_of: Some(124),
        source: "E-2".into(),
        circuits: vec![
            cadaddy_walk3d::PanelCircuit { number: "11".into(), description: "RANGE EXHAUST (ADA ONLY)".into(), poles: 1, ..Default::default() },
            cadaddy_walk3d::PanelCircuit { number: "13".into(), description: "GUESTROOM PTAC-1".into(), poles: 2, ..Default::default() },
        ],
        ..Default::default()
    }];
    let unit = |kind: &str, at: f64| {
        let mut e =
            cadaddy_walk3d::MepEquipment { kind: kind.into(), level: "Level 2".into(), min: [at, 0.0], max: [at + 40.0, 12.0], ..Default::default() };
        e.properties.insert("room".into(), "202".into());
        e
    };
    sp.mep.equipment = vec![unit("ptac", 100.0), unit("exhaust_fan", 300.0)];
    let fan = super::super::readers::ReadDevice { tag: "EF".into(), room: "202".into(), ..Default::default() };
    let got = scheduled_connections(&sp.mep.panel_schedules, &sp.mep.equipment, &[fan]);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].tag.as_str(), got[0].circuit.as_str(), got[0].room.as_str(), got[0].at), ("PTAC", "G-13,15", "202", [120.0, 6.0]));
    assert!(got[0].kind_source.contains("GUESTROOM PTAC-1"));
}

/// A water closet in no room but inside a unit's footprint (its bath: the unit's label's room
/// leaves it out) is the unit's; one outside every footprint, or on another floor, stays out.
#[test]
fn a_device_in_a_units_bath_is_booked_to_the_unit() {
    let v = |x: f64, y: f64| cadaddy_geom::Vec2::new(x, y);
    let quad = |x0: f64, y0: f64, x1: f64, y1: f64| vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)];
    // Two units back to back at x = 144: their footprints overlap 12 past the shared wall; their
    // bedrooms (the label-traced rooms) north of the baths.
    let foot = vec![
        ("2".to_string(), "202".to_string(), quad(0.0, 0.0, 156.0, 348.0), quad(0.0, 100.0, 144.0, 348.0)),
        ("2".to_string(), "204".to_string(), quad(132.0, 0.0, 300.0, 348.0), quad(144.0, 100.0, 300.0, 348.0)),
    ];
    let wc = |x: f64, y: f64, level: &str| super::super::readers::ReadDevice {
        tag: "P-1".into(),
        kind: "plumbing fixture".into(),
        sheet: "P-2".into(),
        at: [x, y],
        level: level.into(),
        ..Default::default()
    };
    let mut devices = vec![
        wc(40.0, 30.0, "Level 2"),
        wc(400.0, 30.0, "Level 2"),
        wc(40.0, 30.0, "Level 3"),
        wc(150.0, 60.0, "Level 2"),
        wc(138.0, 60.0, "Level 2"),
    ];
    let own: BTreeMap<String, BTreeSet<String>> =
        [("202".to_string(), ["P-1@P".to_string()].into()), ("204".to_string(), ["P-1@P".to_string()].into())].into();
    let none = BTreeMap::new();
    assert_eq!(book_into_units(&mut devices, &foot, &own, &none, &BTreeMap::new(), 0.0), 3);
    // Read before the unit's own (only in its footprint): a water closet at the shared wall
    // still goes to the unit that has none, whatever order the plans list them in.
    let mut order = vec![wc(138.0, 60.0, "Level 2"), wc(40.0, 30.0, "Level 2")];
    assert_eq!(book_into_units(&mut order, &foot, &own, &none, &BTreeMap::new(), 0.0), 2);
    assert_eq!(order.iter().map(|d| d.room.as_str()).collect::<Vec<_>>(), vec!["204", "202"]);
    // The second unit's footprint fitted short of its own bath (from 160): its water closet at
    // 150, only in the first's footprint, is still its own, not the first's second.
    let short = vec![foot[0].clone(), ("2".to_string(), "204".to_string(), quad(160.0, 0.0, 300.0, 348.0), quad(160.0, 100.0, 300.0, 348.0))];
    let mut back = vec![wc(150.0, 60.0, "Level 2"), wc(138.0, 60.0, "Level 2")];
    let same: BTreeMap<String, BTreeSet<String>> =
        [("202".to_string(), ["Q".to_string()].into()), ("204".to_string(), ["Q".to_string()].into())].into();
    assert_eq!(book_into_units(&mut back, &short, &own, &none, &same, 36.0), 2);
    assert_eq!(back.iter().map(|d| d.room.as_str()).collect::<Vec<_>>(), vec!["204", "202"]);
    // Out of reach it stays where it was booked.
    let mut far = vec![wc(150.0, 60.0, "Level 2"), wc(138.0, 60.0, "Level 2")];
    assert_eq!(book_into_units(&mut far, &short, &own, &none, &same, 6.0), 2);
    assert_eq!(far.iter().map(|d| d.room.as_str()).collect::<Vec<_>>(), vec!["202", "202"]);
    // Nor to a unit of another type, none of whose kind has that fixture (the accessible
    // unit's second sink is its own).
    let other: BTreeMap<String, BTreeSet<String>> =
        [("202".to_string(), ["ADA".to_string(), "Q".to_string()].into()), ("204".to_string(), ["Q".to_string()].into())].into();
    let mut ada = vec![wc(150.0, 60.0, "Level 2"), wc(138.0, 60.0, "Level 2")];
    assert_eq!(book_into_units(&mut ada, &short, &own, &none, &other, 36.0), 2);
    assert_eq!(ada.iter().map(|d| d.room.as_str()).collect::<Vec<_>>(), vec!["202", "202"]);
    // A smoke detector off the fire alarm plan is the unit's; a corridor's sconce by the door,
    // no tag the unit's plans show, stays out.
    let mut fa = vec![super::super::readers::ReadDevice {
        tag: "S".into(),
        kind: "fire alarm device".into(),
        at: [40.0, 30.0],
        level: "Level 2".into(),
        ..Default::default()
    }];
    assert_eq!(book_into_units(&mut fa, &foot, &own, &none, &BTreeMap::new(), 0.0), 1);
    let mut g = vec![super::super::readers::ReadDevice { tag: "G".into(), at: [40.0, 30.0], level: "Level 2".into(), ..Default::default() }];
    assert_eq!(book_into_units(&mut g, &foot, &own, &none, &BTreeMap::new(), 0.0), 0);
    // A receptacle on the unit's panel is the unit's; one on a house panel's circuit (the
    // corridor's, across the entry wall) is not.
    let own: BTreeMap<String, BTreeSet<String>> = [("202".to_string(), ["REC@E".to_string(), "F@E".to_string()].into())].into();
    let fed: BTreeMap<String, BTreeSet<String>> = [("202".to_string(), ["G".to_string()].into())].into();
    let rec = |circuit: &str| super::super::readers::ReadDevice {
        tag: "REC".into(),
        circuit: circuit.into(),
        sheet: "E-3".into(),
        at: [40.0, 30.0],
        level: "Level 2".into(),
        ..Default::default()
    };
    // An `F` off a mechanical plan isn't the unit's electrical wall light.
    let f_on = |sheet: &str| super::super::readers::ReadDevice {
        tag: "F".into(),
        sheet: sheet.into(),
        at: [40.0, 30.0],
        level: "Level 2".into(),
        ..Default::default()
    };
    let mut recs = vec![rec("G-9"), rec("A-3"), rec(""), f_on("M-2"), f_on("E-3")];
    assert_eq!(book_into_units(&mut recs, &foot, &own, &fed, &BTreeMap::new(), 0.0), 3);
    assert_eq!(recs.iter().map(|d| d.room.as_str()).collect::<Vec<_>>(), vec!["202", "", "202", "", "202"]);
    assert_eq!(devices.iter().map(|d| d.room.as_str()).collect::<Vec<_>>(), vec!["202", "", "", "204", "202"]);
}

/// A room's two copies of a tag at one spot are one; the same tag a foot away, another room's
/// at that spot, or one on another circuit, stay.
#[test]
fn one_device_per_room_tag_and_spot() {
    let dv = |tag: &str, room: &str, x: f64| super::super::readers::ReadDevice {
        tag: tag.into(),
        room: room.into(),
        at: [x, 0.0],
        level: "Level 2".into(),
        ..Default::default()
    };
    let mut d = vec![dv("S", "219", 10.0), dv("S", "219", 10.5), dv("S", "219", 22.0), dv("S", "221", 10.0), dv("SD", "219", 10.0)];
    assert_eq!(one_per_spot(&mut d, 3.0, 12.0), 1);
    assert_eq!(d.len(), 4);
    // Two receptacles side by side on two circuits are two.
    let on = |mut d: super::super::readers::ReadDevice, c: &str| {
        d.circuit = c.into();
        d
    };
    let mut r = vec![on(dv("REC", "219", 10.0), "G-5"), on(dv("REC", "219", 10.2), "G-6"), on(dv("REC", "219", 10.1), "G-5")];
    assert_eq!(one_per_spot(&mut r, 3.0, 12.0), 1);
    assert_eq!(r.iter().map(|d| d.circuit.as_str()).collect::<Vec<_>>(), vec!["G-5", "G-6"]);
    // Test finding (fix-box-collisions): one fixture read twice 3.6 in apart (its symbol on
    // `LP1-3` and its mark over its circuit label `LP1-3,a`) got two luminaires with overlapping
    // boxes. Within a foot it is one (the leg letter is no other circuit), and it keeps the
    // switch leg the other copy read; two receptacles that near stay two, and two of one
    // fixture type 3 ft apart are two.
    let lum = |x: f64, leg: &str| {
        let mut d = on(dv("F7", "A1", x), if leg.is_empty() { "LP1-3" } else { "LP1-3,a" });
        d.kind = "luminaire".into();
        d.leg = leg.into();
        d
    };
    let mut l = vec![lum(30.0, ""), lum(33.6, "a"), lum(66.0, ""), on(dv("REC", "A1", 40.0), "LP1-5"), on(dv("REC", "A1", 43.6), "LP1-5")];
    assert_eq!(one_per_spot(&mut l, 3.0, 12.0), 1);
    assert_eq!(
        l.iter().map(|d| (d.tag.as_str(), d.at[0], d.leg.as_str())).collect::<Vec<_>>(),
        vec![("F7", 30.0, "a"), ("F7", 66.0, ""), ("REC", 40.0, ""), ("REC", 43.6, "")]
    );
    let cl = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(circuit_and_leg("LP1-3,a"), cl("LP1-3", "A"));
    assert_eq!(
        (circuit_and_leg("lp2-9,11,13"), circuit_and_leg("LP1-7, d"), circuit_and_leg("")),
        (cl("LP2-9,11,13", ""), cl("LP1-7", "D"), cl("", ""))
    );
    // Two switches side by side on legs a and b of one circuit are two.
    let sw = |x: f64, c: &str| on(dv("S", "A1", x), c);
    let mut w = vec![sw(50.0, "LP1-3,a"), sw(51.0, "LP1-3,b"), sw(52.0, "LP1-3")];
    assert_eq!(one_per_spot(&mut w, 3.0, 12.0), 1);
    assert_eq!(w.iter().map(|d| d.circuit.as_str()).collect::<Vec<_>>(), vec!["LP1-3,a", "LP1-3,b"]);
}

/// A fan two plans tag (the electrical plan's EF and the mechanical plan's) is one connection
/// per room; two rooms' fans are two.
#[test]
fn one_connection_per_rooms_equipment() {
    let dv = |tag: &str, room: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        room: room.into(),
        level: "Level 1".into(),
        ..Default::default()
    };
    let mut stamped = vec![dv("EF", "103"), dv("EF", "105"), dv("REC", "103"), dv("REC", "103")];
    let mut placed = vec![dv("EF", "103"), dv("PTAC", "103")];
    assert_eq!(one_connection_each(&mut stamped, &mut placed, 12.0), 1);
    assert_eq!((stamped.len(), placed.len()), (4, 1));
    // The floor plans' tags of a unit's fan, put at it (in no room), are its one; a corridor's
    // fan elsewhere stays.
    let at = |mut d: super::super::readers::ReadDevice, x: f64| {
        d.at = [x, 0.0];
        d
    };
    let mut stamped = vec![at(dv("EF", "103"), 100.0)];
    let mut placed = vec![at(dv("EF", ""), 100.0), at(dv("EF", ""), 104.0), at(dv("EF", ""), 400.0)];
    assert_eq!(one_connection_each(&mut stamped, &mut placed, 12.0), 2);
    assert_eq!(placed.iter().map(|d| d.at[0]).collect::<Vec<_>>(), vec![400.0]);
}

/// A detector's subscript `R` the import hung on no symbol (a lone letter among the sheet's
/// texts at its `S`'s lower right) still makes it `SR`; a letter at its left (`P` by a pull
/// station) or one already used does not.
#[test]
fn a_subscript_left_as_free_text_still_joins_its_mark() {
    use cadaddy_geom::Vec2;
    use cadaddy_mepfix::sheet_facts::TextItem;
    let sym = |t: &str, x: f64, n: u64| (t.to_string(), Vec2::new(x, 0.0), cadaddy_doc::Handle(n), Some((Vec2::new(x, 0.0), 1.0)));
    let syms = vec![sym("S", 0.0, 1), sym("S", 10.0, 2), sym("S", 20.0, 3), sym("S", 30.0, 4), sym("R", 30.9, 5)];
    let text = |v: &str, x: f64, y: f64| TextItem { value: v.into(), at: Vec2::new(x, y), height: 1.0, rotation: 0.0 };
    // An R at the first S, a P at the left of the second, nothing by the third; the fourth's R
    // is a symbol's tag (at its lower right).
    let free = vec![text("R", 0.9, -0.8), text("P", 8.5, -0.8)];
    let syms = {
        let mut v = syms;
        v[4].3 = Some((Vec2::new(30.9, -0.8), 1.0));
        v
    };
    let (subs, compound) = fire_alarm_subscripts(&syms, &free);
    assert_eq!(compound.get(&cadaddy_doc::Handle(1)).map(String::as_str), Some("SR"));
    assert_eq!(compound.get(&cadaddy_doc::Handle(4)).map(String::as_str), Some("SR"));
    assert!(!compound.contains_key(&cadaddy_doc::Handle(2)) && !compound.contains_key(&cadaddy_doc::Handle(3)));
    assert_eq!(subs.into_iter().collect::<Vec<_>>(), vec![cadaddy_doc::Handle(5)]);
}

/// A made-up two-sheet job: sheet Q-1 has a fixture schedule (types A, B) beside its plan;
/// sheet Q-2 lies over the same paper area with no legend. Its symbols over Q-1's schedule
/// are devices; Q-1's own sample symbol in the schedule isn't.
#[test]
fn device_types_come_from_the_legend_and_schedules() {
    let tmp = std::env::temp_dir();
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(
        json!({"sheets": [{"number": "Q-1", "sheet_type": "plan"}, {"number": "Q-2", "sheet_type": "plan"}, {"number": "E1", "sheet_type": "schedule"}]}),
    );
    job.sheets_loaded = true;
    let schedule: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("A", 1000.0, 772.0, 5.0),
        ("2X4 LED TROFFER", 1030.0, 772.0, 5.0),
        ("B", 1000.0, 760.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 760.0, 5.0),
    ];
    let mut q1: Vec<(&str, f64, f64)> = vec![("A", 990.0, 772.0)]; // the schedule's sample symbol
    q1.extend((0..5).map(|i| ("A", 100.0 + 40.0 * f64::from(i), 300.0)));
    q1.extend((0..3).map(|i| ("B", 100.0 + 40.0 * f64::from(i), 200.0)));
    q1.extend((0..4).map(|i| ("ZZ", 100.0 + 40.0 * f64::from(i), 100.0))); // unlisted, repeated
    q1.extend([("QQ", 500.0, 100.0), ("s", 520.0, 100.0), ("s", 540.0, 100.0), ("12", 560.0, 100.0)]); // stray, switch legs, keynote
    q1.extend([("D-1", 600.0, 100.0), ("E1", 620.0, 100.0), ("", 640.0, 100.0), ("OS", 660.0, 100.0)]); // circuit, sheet number, untagged, known mark
    for (i, (texts, syms, name)) in
        [(schedule, q1, "Q-1"), (Vec::new(), vec![("A", 1000.0, 772.0), ("A", 1010.0, 760.0)], "Q-2")].into_iter().enumerate()
    {
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(&mut s, &texts, &syms);
        let hi = s.doc().map_or(0, |d| d.handseed);
        assert!(hi > lo, "sheet {i}");
        job.sheet_spans.push(SheetSpan { sheet: name.into(), lo, hi });
    }
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let dev = &r["devices"];
    assert_eq!(dev["by_type"], json!({"A": 7, "B": 3, "OS": 1}), "{r:#}");
    assert_eq!(dev["count"], json!(11));
    let dt = &r["device_types"];
    assert_eq!(dt["legend_types"], json!(["A", "B"]));
    assert_eq!(dt["legend_samples"], json!(1));
    assert_eq!(dt["untagged_symbols"], json!(1));
    assert_eq!(dt["not_devices"], json!({"lettering": 3, "sheet number": 1, "unlisted, printed once or twice": 1}), "{dt:#}");
    assert_eq!(r["circuit_tagged_symbols"], json!(1));
    // ZZ: a question with a crop of the first symbol printing it.
    let unk = dev["unknowns"].as_array().cloned().unwrap_or_default();
    assert_eq!(unk.len(), 1, "{unk:?}");
    assert_eq!(unk[0]["tag"], json!("ZZ"));
    assert_eq!(unk[0]["count"], json!(4));
    assert_eq!(unk[0]["sheet"], json!("Q-1"));
    let crop = unk[0]["crop_path"].as_str().unwrap_or_else(|| panic!("no crop: {unk:?}"));
    assert!(std::path::Path::new(crop).starts_with(&tmp), "{crop}");
    let png = std::fs::read(crop).unwrap_or_else(|e| panic!("{crop}: {e}"));
    assert!(png.starts_with(b"\x89PNG"), "{crop}");
    // Q6031: crop is >= 800 px.
    assert!(png.len() >= 24, "PNG too short for IHDR");
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    assert!(w >= 800 && h >= 800, "crop too small: {w}x{h}");
    // Q6031: crop filename includes sheet info.
    assert!(crop.contains("Q_1") || crop.contains("Q-1"), "crop should mention sheet: {crop}");
    let stage = job.stage_mut(StageName::Devices).map(|st| st.completeness.clone()).unwrap_or_default();
    let q = stage.iter().find(|q| q.question.contains("'ZZ'")).unwrap_or_else(|| panic!("no ZZ question"));
    assert!(q.question.contains("no legend or schedule lists it"), "{}", q.question);
    assert_eq!(q.evidence.as_ref().and_then(|e| e.crop_png_path.as_deref()), Some(crop));
    assert_eq!(q.evidence.as_ref().map_or(0, |e| e.handles.len()), 4);
    // Q6031: unknown-tag questions always have choices.
    assert!(!q.choices.is_empty(), "unknown-tag question must have choices");
    assert!(q.choices.iter().any(|c| c == "skip"), "must offer 'skip'");
    assert!(q.choices.iter().any(|c| c.contains("not a device")), "must offer 'not a device'");
    // Q6031: unknown-tag evidence includes sheet info.
    assert_eq!(q.evidence.as_ref().and_then(|e| e.sheet.as_deref()), Some("Q-1"));
    // Answering it makes ZZ a device type on the recount.
    let mut answered = q.clone();
    answered.answer = Some(json!({"device_type": "wall_sconce"}));
    learn_from_answer(&mut job, &answered);
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r["devices"]["by_type"]["ZZ"], json!(4), "{r:#}");
    assert_eq!(r["devices"]["count"], json!(15));
    assert_eq!(r["devices"]["unknowns"], json!([]));
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("cadaddy-{}", job.id)));
}

#[test]
fn no_switch_is_built_where_a_keynote_says_sensors_only_no_manual_control() {
    let (mut s, mut job, mut devices) = no_manual_control_set();
    let corridor = |dv: &super::super::readers::ReadDevice| dv.at[0] > 100.0 && dv.at[0] < 900.0 && dv.at[1] > 300.0 && dv.at[1] < 360.0;
    let is_switch = |dv: &super::super::readers::ReadDevice| read_kind(dv).contains("switch");
    assert_eq!(devices.iter().filter(|dv| is_switch(dv) && corridor(dv)).count(), 4, "{devices:?}");
    // The keynotes (Q6720).
    let pages = discipline_pages_upto(s.doc().unwrap_or_else(|e| panic!("{e}")), &job, "E", MAX_EXCLUSION_PAGES);
    let rooms = job_rooms(&job);
    let place = |at: [f64; 2], _: &str| Some([at[0] - 4000.0, at[1]]);
    let ex = keynote_exclusions(&pages, &job, &rooms, &place, &mut devices);
    let report = exclusions_record(&mut job, &ex);
    // No switch in the corridor, whatever made it: the lettering's, the mechanical sheet's, the
    // check's, and the one the plan draws (a conflict, listed); the room's switch, the
    // corridor's sensor, lights and receptacle (a limited note's) stay; the room's receptacle
    // went by note 2's marker.
    assert_eq!(devices.iter().filter(|dv| is_switch(dv) && corridor(dv)).count(), 0, "{devices:?}");
    assert_eq!(devices.iter().filter(|dv| is_switch(dv)).count(), 1, "{devices:?}");
    assert_eq!(devices.iter().filter(|dv| read_kind(dv) == "occupancy sensor").count(), 1, "{devices:?}");
    assert_eq!(devices.iter().filter(|dv| dv.kind == "luminaire").count(), 4, "{devices:?}");
    let recs: Vec<_> = devices.iter().filter(|dv| dv.kind == "receptacle").map(|dv| dv.at).collect();
    assert_eq!(recs, vec![[450.0, 302.0]], "{devices:?}");
    assert_eq!((report["left_out"].clone(), report["drawn_left_out"].clone()), (json!(5), json!(2)), "{report:#}");
    assert_eq!(
        report["by_note"]["E-101 keynote 1: CORRIDOR LIGHTING CONTROLLED BY OCCUPANCY SENSORS ONLY, NO MANUAL CONTROL."],
        json!(4),
        "{report:#}"
    );
    let notes = report["notes"].as_array().cloned().unwrap_or_default();
    assert_eq!(notes.len(), 3, "{report:#}");
    assert_eq!(
        (notes[0]["rooms"].clone(), notes[0]["rooms_by"].clone()),
        (json!(["CORRIDOR 100 (Level 1)"]), json!("the rooms its words name")),
        "{report:#}"
    );
    assert_eq!(
        (notes[1]["rooms"].clone(), notes[1]["rooms_by"].clone()),
        (json!(["SNACK ALCOVE 112 (Level 1)"]), json!("its markers")),
        "{report:#}"
    );
    assert_eq!(notes[2]["limited_by"], json!("WITHIN"), "{report:#}");
    // The job says what went and why; the drawn ones are a conflict to confirm.
    let finding = |w: &str| job.findings.iter().find(|f| f.description.contains(w)).map(|f| (f.description.clone(), f.why.clone()));
    let (d, why) = finding("a keynote forbids in its area left out").unwrap_or_else(|| panic!("{:?}", job.findings));
    assert!(
        d.starts_with("3 ")
            && why.contains("inferred from A-601")
            && why.contains("made from its lettering on E-101")
            && why.contains("read off M-101"),
        "{d} {why}"
    );
    let (d, why) = finding("an electrical plan draws where its keynote forbids").unwrap_or_else(|| panic!("{:?}", job.findings));
    assert!(d.starts_with("2 ") && why.contains("drawn on E-101") && why.contains("CORRIDOR 100"), "{d} {why}");
    assert!(finding("not applied").is_some_and(|(_, w)| w.contains("keynote 3") && w.contains("WITHIN")), "{:?}", job.findings);
    let fate_of = |h: &str| job.mark_fates.iter().find(|(k, _)| k.eq_ignore_ascii_case(h)).map(|(_, f)| f.clone());
    assert!(
        fate_of("7706").is_some_and(|f| f.status == super::super::inventory::NOT_BUILT && f.reason.contains("keynote 1")),
        "{:?}",
        job.mark_fates
    );
    // Built: no switch in the corridor; the room keeps its own.
    super::super::readers::place_devices(&mut s, &devices, "test").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(switch_tags(&s), (0, 1));
    // Rebuilt from the same reading: the same.
    let mut again = devices.clone();
    let ex = keynote_exclusions(&pages, &job, &rooms, &place, &mut again);
    assert!(ex.removed.is_empty() && again.len() == devices.len(), "{:?}", ex.removed);
}

#[test]
fn circuits_come_out_of_the_job_as_conduit_and_wire() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan", "level": "1", "discipline": "E"}]}));
    job.sheets_loaded = true;
    let mut texts: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHTING FIXTURE SCHEDULE", 1400.0, 800.0, 8.0),
        ("TYPE", 1400.0, 785.0, 5.0),
        ("DESCRIPTION", 1430.0, 785.0, 5.0),
        ("A", 1400.0, 772.0, 5.0),
        ("2X4 LED TROFFER", 1430.0, 772.0, 5.0),
        ("B", 1400.0, 760.0, 5.0),
        ("LED DOWNLIGHT", 1430.0, 760.0, 5.0),
        // The homerun's label, and panel D's lettering above its box.
        ("D-7", 532.0, 328.0, 6.0),
        ("D", 996.0, 110.0, 6.0),
    ];
    let mut syms: Vec<(&str, f64, f64)> = vec![("A", 1390.0, 772.0)];
    for x in [100.0, 300.0, 500.0] {
        syms.push(("A", x, 300.0));
        texts.push(("D-7", x + 8.0, 296.0, 2.0));
    }
    for x in [100.0, 300.0] {
        syms.push(("B", x, 600.0));
        texts.push(("D-9", x + 8.0, 596.0, 2.0));
    }
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &syms);
    s.execute("line", &json!({"points": [[500, 300], [530, 330]]})).unwrap_or_else(|e| panic!("{e}"));
    s.execute("pline", &json!({"points": [[988, 94], [1012, 94], [1012, 106], [988, 106]], "closed": true})).unwrap_or_else(|e| panic!("{e}"));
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
    assert_eq!(r["devices"]["count"], json!(5), "{r:#}");
    assert_eq!(job.devices.iter().filter(|d| d.circuit == "D-7").count(), 3, "{:?}", job.devices);

    let m = run_mep_read_stage(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let c = &m["conduit"];
    assert_eq!((c["circuits"].clone(), c["homeruns"].clone(), c["sheets"][0]["panels"].clone()), (json!(2), json!(1), json!(["D"])), "{c:#}");
    assert!(m["trade_summary"].as_str().unwrap_or_default().contains("2 circuit(s) on 1 electrical plan(s)"), "{m:#}");
    // D-7: 400 units of chain + 700 of home run; D-9: 200 + 1200 (12 units a foot).
    assert!((c["estimated_ft"].as_f64().unwrap_or(0.0) - 2500.0 / 12.0).abs() < 0.1, "{c:#}");

    // The estimate as Q6007 reads it (routing it through the model is Q6152's, switched off
    // here; tests/conduitroute.rs routes).
    super::super::conduitroute::set_enabled(s.doc_mut().unwrap_or_else(|e| panic!("{e}")), false);
    let built = run_bim_build(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(built["circuits"], json!(2), "{built:#}");
    // Q6172: the build took the print inventory of the sheet and kept it.
    assert!(built["inventory"]["coverage"]["marks"].as_u64().is_some_and(|n| n > 0), "{built:#}");
    let inv = s.doc().ok().and_then(super::super::inventory::stored).unwrap_or_else(|| panic!("no inventory kept"));
    let fixtures: Vec<&super::super::inventory::Mark> = inv.marks.iter().filter(|m| m.what == "symbol" && m.object).collect();
    assert_eq!(fixtures.len(), 5, "{fixtures:#?}");
    assert!(inv.marks.iter().any(|m| m.what == "legend_row"), "the schedule's rows");
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(d.building_spec.as_deref().unwrap_or("")).unwrap_or_else(|e| panic!("{e}"));
    let tags: Vec<&cadaddy_walk3d::tags::ElementTag> = sp.tags.iter().filter(|t| t.kind == "circuit").collect();
    assert_eq!(tags.len(), 2);
    assert!(tags.iter().all(|t| t.fields["route"].value == super::super::printcond::ESTIMATED && t.fields["panel_at"].value == "E-1"));
    let runs: Vec<&cadaddy_walk3d::MepRun> = sp.mep.runs.iter().filter(|r| r.system == super::super::printcond::CIRCUIT_SYSTEM).collect();
    assert_eq!(runs.len(), 5, "two home runs and three legs: {runs:#?}");
    let ceiling = sp.level("Level 1").map_or(0.0, |l| l.ceiling_ft);
    assert!(runs.iter().all(|r| r.bottoms_ft.iter().all(|b| (b - ceiling - 0.25).abs() < 1e-9)), "just above the ceiling: {runs:#?}");

    // The BOM by circuit: conduit (an estimated route, marked), wire, boxes.
    let bom = s.execute("bim.bom", &json!({"group_by": "circuit"})).unwrap_or_else(|e| panic!("{e}"));
    let lines: Vec<&Value> = bom["lines"].as_array().into_iter().flatten().filter(|l| l["circuit"] == "D-7").collect();
    let get = |item: &str| lines.iter().find(|l| l["item"] == item).copied().unwrap_or(&Value::Null);
    let conduit = get("EMT conduit");
    // The route's 91.67', each end landing on its fixture's box (Q6157 mepatoms: an inch or
    // so to the box's top at each; Q6806: a ceiling box stands on its ring over the fixture,
    // its top a little higher than the box that hung through the ceiling did).
    let ft = conduit["net"].as_f64().unwrap_or(0.0);
    assert!((1100.0 / 12.0 - 0.2..1100.0 / 12.0 + 0.5).contains(&ft), "{lines:#?}");
    assert_eq!(conduit["status"], json!("rule"));
    assert!(conduit["rule"].as_str().unwrap_or_default().contains("estimated route"));
    // 2#12 + 1#12G (the default) over the conduit plus the box makeup (rules data: 300.14's
    // 6" and the field allowance) at each end of 3 pulls.
    let wire = lines.iter().find(|l| l["item"] == "THHN copper" && l["size"] == "#12").copied().unwrap_or(&Value::Null);
    let mk = super::super::mepatoms::rules().makeup_ft;
    assert!((wire["net"].as_f64().unwrap_or(0.0) - 2.0 * (ft + 6.0 * mk)).abs() < 0.02, "{lines:#?}");
    // On EMT the box is the trade's 4" square with a round ring (fix-box-count-high).
    assert_eq!(get("Box, 4\" square")["net"], json!(3.0), "one box per fixture on the circuit: {lines:#?}");
    assert!(get("Box, 4\" octagon").is_null(), "{lines:#?}");
    assert!(get("EMT connector")["net"].as_f64().unwrap_or(0.0) >= 6.0);

    // The takeoff stage: by level and circuit.
    let t = run_takeoff(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let d9 = t["circuits"].as_array().into_iter().flatten().find(|c| c["circuit"] == "D-9").unwrap_or(&Value::Null);
    assert_eq!(d9["level"], json!("Level 1"), "{t:#}");
    // The routes' feet, plus the landings on the boxes (Q6157 mepatoms; Q6806: on the top of
    // a ceiling box standing on its ring).
    assert!((1400.0 / 12.0 - 0.3..1400.0 / 12.0 + 0.5).contains(&d9["conduit_ft"].as_f64().unwrap_or(0.0)), "{d9:#}");
    // Its two fixtures' boxes and their round rings (the boxes category; on EMT a 4" square).
    assert!(d9["wire_ft"]["#12"].as_f64().unwrap_or(0.0) > 0.0 && d9["boxes"] == json!(4.0), "{d9:#}");
    assert!((2500.0 / 12.0 - 0.4..2500.0 / 12.0 + 1.0).contains(&t["summary"]["conduit_ft"].as_f64().unwrap_or(0.0)), "{:#}", t["summary"]);
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("cadaddy-{}", job.id)));
}

#[test]
fn a_receptacles_designations_are_the_words_printed_by_it() {
    assert_eq!(receptacle_designations(&["G-3", "GFCI"]), ["GFCI"]);
    assert_eq!(receptacle_designations(&["WP/GFI"]), ["GFCI", "WP"], "in a fixed order");
    assert_eq!(receptacle_designations(&["USB", "TR", "A-1"]), ["TR", "USB"]);
    assert!(receptacle_designations(&["WPT", "TRUCK", "A-1"]).is_empty(), "whole words only");
}

#[test]
fn a_fire_alarm_plan_read_as_drawn_finds_its_unmarked_symbols_by_their_parts() {
    use cadaddy_doc::{Entity, EntityKind, Line, LwPolyline, Text};
    use cadaddy_geom::{PolyVertex, Vec2, Vec3};
    fn push(d: &mut cadaddy_doc::Drawing, k: EntityKind) {
        let h = cadaddy_doc::Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        d.model.push(Entity::new(h, k));
    }
    fn text(d: &mut cadaddy_doc::Drawing, at: [f64; 2], v: &str) {
        push(
            d,
            EntityKind::Text(Text {
                insert: Vec3::new(at[0], at[1], 0.0),
                align_pt: None,
                height: 2.0,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: Default::default(),
                valign: Default::default(),
            }),
        );
    }
    fn poly(d: &mut cadaddy_doc::Drawing, pts: &[Vec2], closed: bool) {
        let vertices = pts.iter().map(|p| PolyVertex { p: *p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
        push(d, EntityKind::LwPolyline(LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false }));
    }
    // A made-up horn/strobe: a box with an X and a ring in it, a flag at its side; `q` quarter turns.
    fn horn_strobe(d: &mut cadaddy_doc::Drawing, c: Vec2, s: f64, r: f64, q: u8) {
        let p = |x: f64, y: f64| {
            let mut v = Vec2::new(x, y);
            for _ in 0..q {
                v = Vec2::new(-v.y, v.x);
            }
            v + c
        };
        let h = s / 2.0;
        poly(d, &[p(-h, -h), p(h, -h), p(h, h), p(-h, h)], true);
        for (a, b) in [((-h, -h), (-0.25, -0.25)), ((h, h), (0.25, 0.25)), ((-h, h), (-0.25, 0.25)), ((h, -h), (0.25, -0.25))] {
            let (a, b) = (p(a.0, a.1), p(b.0 * s, b.1 * s));
            push(d, EntityKind::Line(Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) }));
        }
        let ring: Vec<Vec2> = (0..10).map(|i| p(r * (f64::from(i) * 0.628).cos(), r * (f64::from(i) * 0.628).sin())).collect();
        poly(d, &ring, true);
        poly(d, &[p(h, 0.0), p(h + 0.87 * s, h), p(h + 0.87 * s, -h)], true);
    }
    // The page as drawn: a symbol list (a lettered pull station row, a horn/strobe row), the
    // plan's two horn/strobes (one turned, its ring bigger) and lettering.
    let mut page = cadaddy_doc::Drawing::new_imperial();
    text(&mut page, [500.0, 530.0], "SYMBOL");
    // (The DESCRIPTION header centred over its column, the rows flush left.)
    text(&mut page, [545.0, 530.0], "DESCRIPTION");
    text(&mut page, [530.0, 524.0], "FIRE ALARM PULL STATION");
    poly(&mut page, &[Vec2::new(502.0, 523.0), Vec2::new(506.0, 523.0), Vec2::new(506.0, 527.0), Vec2::new(502.0, 527.0)], true);
    text(&mut page, [503.0, 524.0], "P");
    text(&mut page, [530.0, 519.0], "COMBINATION F.A. HORN & STROBE");
    horn_strobe(&mut page, Vec2::new(504.0, 520.0), 4.0, 1.0, 0);
    horn_strobe(&mut page, Vec2::new(100.0, 100.0), 4.0, 1.0, 0);
    horn_strobe(&mut page, Vec2::new(200.0, 150.0), 4.0, 1.3, 1);
    for (at, v) in [([100.0, 50.0], "FIRE ALARM - FIRST FLOOR"), ([400.0, 300.0], "FIRE ALARM GENERAL NOTES"), ([800.0, 40.0], "SHEET TITLE BLOCK")] {
        text(&mut page, at, v);
    }
    // The model's copy of the sheet: its lettering 1000 to the right, its symbols lost.
    let mut s = crate::Session::new();
    let lo = s.doc().unwrap().handseed;
    for (at, v) in
        [([1100.0, 50.0], "FIRE ALARM - FIRST FLOOR"), ([1400.0, 300.0], "FIRE ALARM GENERAL NOTES"), ([1800.0, 40.0], "SHEET TITLE BLOCK")]
    {
        s.execute("text", &json!({"at": at, "text": v, "height": 2.0})).unwrap();
    }
    let marks = s.doc().unwrap().handseed;
    for x in [1150.0, 1160.0, 1170.0] {
        s.execute("text", &json!({"at": [x, 400.0], "text": "S", "height": 2.0})).unwrap();
    }
    let hi = s.doc().unwrap().handseed;
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions = vec![SheetRegion {
        number: "E-313".into(),
        level: "6".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [1000.0, 0.0, 2000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-313".into(), lo, hi }];
    job.sheets = Some(json!({"sheets": [{"number": "E-313", "title": "FIRE ALARM PLAN"}]}));
    let mut pages = BTreeMap::new();
    pages.insert("E-313".to_string(), page);
    // The sheet's registration onto its level's plan: 1000 back to the left.
    let onto_plan = |p: [f64; 2], level: &str| (level == "6").then_some([p[0] - 1000.0, p[1]]);
    let (found, st) = fa_loose_devices(s.doc().unwrap(), &job, &BTreeMap::new(), &[], &pages, &onto_plan);
    let mut at: Vec<(i64, i64)> = found.iter().map(|d| (d.at[0].round() as i64, d.at[1].round() as i64)).collect();
    at.sort_unstable();
    assert_eq!(at.len(), 2, "{found:?} {st:?}");
    assert!((at[0].0 - 101).abs() <= 2 && (at[1].0 - 200).abs() <= 2, "on the plan: {at:?}");
    // A sheet no registration places: none.
    let (none, st) = fa_loose_devices(s.doc().unwrap(), &job, &BTreeMap::new(), &[], &pages, &|_, _| None);
    assert!(none.is_empty() && st.unplaceable == 2, "{st:?}");
    assert!(
        found.iter().all(|d| d.tag == "HORN/STROBE" && d.kind_source == "E-313 legend: COMBINATION F.A. HORN & STROBE" && d.level == "6"),
        "{found:?}"
    );
    assert_eq!((st.as_drawn.len(), st.rows), (1, 1), "the horn/strobe row only (the pull station's is lettered): {st:?}");
    // Lettering that can't place the page: nothing read off it.
    job.sheet_spans = vec![SheetSpan { sheet: "E-313".into(), lo: marks, hi }];
    let (none, st) = fa_loose_devices(s.doc().unwrap(), &job, &BTreeMap::new(), &[], &pages, &|p, _| Some(p));
    assert!(none.is_empty() && st.unplaced == ["E-313: 0 words written once on both (3 needed)"], "{st:?}");
}

#[test]
fn a_fire_alarm_plans_symbols_with_no_mark_are_their_legend_rows() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lo = s.doc().unwrap().handseed;
    // A made-up strobe: a circle with an X and a stem, at `c` (6 units across).
    let strobe = |s: &mut crate::Session, c: [f64; 2]| {
        s.execute("circle", &json!({"center": c, "radius": 1.8})).unwrap();
        s.execute("line", &json!({"points": [[c[0] - 1.2, c[1] - 1.2], [c[0] + 1.2, c[1] + 1.2]]})).unwrap();
        s.execute("line", &json!({"points": [[c[0] - 1.2, c[1] + 1.2], [c[0] + 1.2, c[1] - 1.2]]})).unwrap();
        s.execute("line", &json!({"points": [[c[0] - 3.0, c[1] - 1.5], [c[0] - 3.0, c[1] + 1.5]]})).unwrap();
        s.execute("line", &json!({"points": [[c[0] - 3.0, c[1]], [c[0] - 1.8, c[1]]]})).unwrap();
    };
    let text = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 2.0})).unwrap();
    };
    // The symbol list: its strobe row's sample, and the plan's two copies and a pull station's mark.
    text(&mut s, [500.0, 530.0], "SYMBOL");
    text(&mut s, [530.0, 530.0], "DESCRIPTION");
    strobe(&mut s, [503.0, 520.0]);
    text(&mut s, [530.0, 519.0], "WALL STROBE");
    strobe(&mut s, [100.0, 100.0]);
    strobe(&mut s, [200.0, 100.0]);
    text(&mut s, [300.0, 100.0], "P");
    let hi = s.doc().unwrap().handseed;
    let sample: Vec<cadaddy_doc::EntityKind> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| e.handle.0 >= lo && e.handle.0 < hi && !matches!(e.kind, cadaddy_doc::EntityKind::Text(_)))
        .take(5)
        .map(|e| e.kind.clone())
        .collect();
    let mut legend = BTreeMap::new();
    legend.insert(shape_of(sample.iter()).unwrap(), ("WALL STROBE".to_string(), "E-313".to_string()));
    // The same shape in another legend, a low voltage row: not a fire alarm device.
    let mut av = BTreeMap::new();
    av.insert(shape_of(sample.iter()).unwrap(), ("AUDIO/VISUAL OUTLET".to_string(), "E-314".to_string()));
    job.sheet_regions = vec![SheetRegion {
        number: "E-313".into(),
        level: "6".into(),
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [0.0, 0.0, 1000.0, 1000.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-313".into(), lo, hi }];
    job.sheets = Some(json!({"sheets": [{"number": "E-313", "title": "FIRE ALARM PLAN"}]}));
    let (found, st) = fa_loose_devices(s.doc().unwrap(), &job, &legend, &[], &BTreeMap::new(), &|p, _| Some(p));
    assert_eq!((st.sheets.len(), st.rows, st.found), (1, 1, 2), "{st:?}");
    let mut at: Vec<f64> = found.iter().map(|d| d.at[0].round()).collect();
    at.sort_by(f64::total_cmp);
    assert_eq!(at, [99.0, 199.0], "the plan's two copies, not the legend's sample: {found:?}");
    assert!(
        found.iter().all(|d| d.tag == "STROBE" && d.kind == "fire alarm device" && d.kind_source == "E-313 legend: WALL STROBE" && d.level == "6"),
        "{found:?}"
    );
    // One read there with no mark is not read twice; a device another mark names there is
    // another device; a sheet that isn't a fire alarm plan has none.
    let have = vec![super::super::readers::ReadDevice { at: [100.0, 100.0], ..Default::default() }];
    assert_eq!(fa_loose_devices(s.doc().unwrap(), &job, &legend, &have, &BTreeMap::new(), &|p, _| Some(p)).0.len(), 1);
    let have = vec![super::super::readers::ReadDevice { tag: "P".into(), at: [100.0, 100.0], ..Default::default() }];
    assert_eq!(fa_loose_devices(s.doc().unwrap(), &job, &legend, &have, &BTreeMap::new(), &|p, _| Some(p)).0.len(), 2);
    assert!(
        fa_loose_devices(s.doc().unwrap(), &job, &av, &[], &BTreeMap::new(), &|p, _| Some(p)).0.is_empty(),
        "an electrical legend's audio/visual outlet"
    );
    job.sheets = Some(json!({"sheets": [{"number": "E-313", "title": "POWER PLAN"}]}));
    assert!(fa_loose_devices(s.doc().unwrap(), &job, &legend, &[], &BTreeMap::new(), &|p, _| Some(p)).0.is_empty());
}

#[test]
fn a_note_limiting_a_typical_rooms_device_to_one_floor_keeps_it_off_the_others() {
    assert_eq!(floor_only("ICE MAKER (FIRST FLOOR ONLY)").as_deref(), Some("1"));
    assert_eq!(floor_only("5. RANGES ARE PROVIDED ON 1ST FLOOR ONLY.").as_deref(), Some("1"));
    assert_eq!(floor_only("WET BAR - THIRD FLOOR ONLY").as_deref(), Some("3"));
    assert_eq!(floor_only("COFFEE MAKER, LEVEL 2 ONLY").as_deref(), Some("2"));
    for none in ["ICE MAKER", "FLOOR BOX ONLY", "ONLY ONE PER FLOOR", "ROOF ONLY", "EACH FLOOR ONLY", ""] {
        assert_eq!(floor_only(none), None, "{none}");
    }
    let schedule: cadaddy_walk3d::PanelSchedule = serde_json::from_value(json!({
        "panel": "U", "typical_of": 40, "source": "E-9",
        "circuits": [
            {"number": "5", "description": "KITCHENETTE RECEPTACLE", "poles": 1},
            {"number": "7", "description": "ICE MAKER (SECOND FLOOR ONLY)", "poles": 1},
            {"number": "9,11", "description": "RANGE - 2ND FLOOR ONLY", "poles": 2}
        ]
    }))
    .unwrap();
    let dv = |circuit: &str, level: &str, room: &str| super::super::readers::ReadDevice {
        tag: "WP".into(),
        circuit: circuit.into(),
        level: level.into(),
        room: room.into(),
        ..Default::default()
    };
    let mut stamped = vec![
        dv("U-7", "Level 1", "171"),
        dv("U-7", "Level 2", "271"),
        dv("U-7,a", "Level 3", "371"),
        dv("U-9,11", "Level 3", "371"),
        dv("U-5", "Level 3", "371"),
        // Not a stamped room's (a floor plan's own), or another panel's line: kept.
        dv("U-7", "Level 4", ""),
        dv("H-7", "Level 4", "471"),
    ];
    let gone = floor_limited(&[schedule], &mut stamped);
    let kept: Vec<(&str, &str)> = stamped.iter().map(|d| (d.circuit.as_str(), d.level.as_str())).collect();
    assert_eq!(kept, vec![("U-7", "Level 2"), ("U-5", "Level 3"), ("U-7", "Level 4"), ("H-7", "Level 4")]);
    assert_eq!(gone.values().sum::<usize>(), 3, "{gone:?}");
    assert!(gone.keys().any(|k| k.starts_with("U-7 ICE MAKER")), "{gone:?}");
    // No schedules: nothing goes.
    let mut all = vec![dv("U-7", "Level 1", "171")];
    assert!(floor_limited(&[], &mut all).is_empty());
    assert_eq!(all.len(), 1);
}

#[test]
fn a_fire_alarm_plans_marks_are_fire_alarm_devices() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "Q-7", "sheet_type": "plan", "level": "1", "title": "FIRE ALARM - 1ST FLOOR"}]}));
    job.sheets_loaded = true;
    let texts: Vec<(&str, f64, f64, f64)> = vec![
        ("DEVICE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("S", 1000.0, 772.0, 5.0),
        ("SMOKE DETECTOR", 1030.0, 772.0, 5.0),
        // A lone letter on a fire alarm plan is no switch's leg.
        ("c", 400.0, 100.0, 2.0),
    ];
    let syms: Vec<(&str, f64, f64)> = (0..3).map(|k| ("S", 100.0 + 40.0 * f64::from(k), 300.0)).collect();
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &texts, &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "Q-7".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "Q-7".into(),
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
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(job.devices.len(), 3, "{:?}", job.devices);
    assert!(job.devices.iter().all(|d| d.tag == "S" && d.kind == "fire alarm device" && d.leg.is_empty()), "{:?}", job.devices);
}

/// A fire alarm plan's resident room detector (`S` with a subscript `R` at its lower right) is
/// one device marked `SR`; the corridor's plain `S` stays an `S`.
#[test]
fn a_fire_alarm_marks_subscript_is_part_of_its_mark() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "Q-7", "sheet_type": "plan", "level": "1", "title": "FIRE ALARM - 1ST FLOOR"}]}));
    job.sheets_loaded = true;
    let syms: Vec<(&str, f64, f64)> = vec![("S", 100.0, 300.0), ("R", 102.4, 297.6), ("S", 200.0, 300.0)];
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &[], &syms);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "Q-7".into(), lo, hi });
    job.sheet_regions.push(SheetRegion {
        number: "Q-7".into(),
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
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let mut tags: Vec<&str> = job.devices.iter().map(|d| d.tag.as_str()).collect();
    tags.sort_unstable();
    assert_eq!(tags, vec!["S", "SR"], "{:?}", job.devices);
}

#[test]
fn devices_read_reach_the_model_and_the_bom() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets =
        Some(json!({"sheets": [{"number": "Q-1", "sheet_type": "plan", "level": "1"}, {"number": "Q-2", "sheet_type": "plan", "level": "2"}]}));
    job.sheets_loaded = true;
    let mut want_by_level = BTreeMap::new();
    for (i, (name, level, a, b)) in [("Q-1", "1", 5, 3), ("Q-2", "2", 4, 2)].into_iter().enumerate() {
        let x0 = 3000.0 * i as f64;
        let texts: Vec<(&str, f64, f64, f64)> = vec![
            ("LIGHTING FIXTURE SCHEDULE", x0 + 1000.0, 800.0, 8.0),
            ("TYPE", x0 + 1000.0, 785.0, 5.0),
            ("DESCRIPTION", x0 + 1030.0, 785.0, 5.0),
            ("A", x0 + 1000.0, 772.0, 5.0),
            ("2X4 LED TROFFER", x0 + 1030.0, 772.0, 5.0),
            ("B", x0 + 1000.0, 760.0, 5.0),
            ("LED DOWNLIGHT", x0 + 1030.0, 760.0, 5.0),
            // The circuit printed beside the first A.
            ("D-7", x0 + 108.0, 296.0, 2.0),
        ];
        let mut syms: Vec<(&str, f64, f64)> = vec![("A", x0 + 990.0, 772.0)]; // the schedule's sample
        syms.extend((0..a).map(|k| ("A", x0 + 100.0 + 40.0 * f64::from(k), 300.0)));
        syms.extend((0..b).map(|k| ("B", x0 + 100.0 + 40.0 * f64::from(k), 200.0)));
        // Junk: the sheet's own number, a keynote, an untagged symbol; a receptacle, its
        // circuit printed by its symbol; and a switch, its leg letter printed by its symbol.
        syms.extend([
            ("D-1", x0 + 600.0, 100.0),
            (name, x0 + 620.0, 100.0),
            ("s", x0 + 640.0, 100.0),
            ("12", x0 + 660.0, 100.0),
            ("", x0 + 680.0, 100.0),
        ]);
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(&mut s, &texts, &syms);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: name.into(), lo, hi });
        job.sheet_regions.push(SheetRegion {
            number: name.into(),
            level: level.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: [x0, 0.0, x0 + 2000.0, 1000.0],
            area: None,
            title_block: None,
            not_built: String::new(),
            levels: Vec::new(),
            view: None,
        });
        want_by_level.insert(format!("Level {level}"), a + b + 2);
    }
    let n: i32 = want_by_level.values().sum();
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r["devices"]["count"], json!(n), "{r:#}");
    assert_eq!(r["devices"]["by_type"], json!({"A": 9, "B": 5, "REC": 2, "S": 2}));
    assert_eq!(job.devices.iter().filter(|d| d.kind == "receptacle" && d.circuit == "D-1").count(), 2, "a receptacle on D-1 a sheet");
    assert_eq!(job.devices.iter().filter(|d| d.tag == "S" && d.leg == "s").count(), 2, "a switch on leg s a sheet");
    // No building model yet: the bim_build stage puts them in.
    assert_eq!(r["model"]["pending"], json!(n), "{:#}", r["model"]);
    assert_eq!(job.devices.len(), n as usize);
    let first = job.devices.iter().find(|d| d.sheet == "Q-1" && d.at == [100.0, 300.0]).unwrap_or_else(|| panic!("{:?}", job.devices));
    assert_eq!((first.level.as_str(), first.circuit.as_str()), ("1", "D-7"));
    assert_eq!(job.devices.iter().filter(|d| !d.circuit.is_empty() && d.kind != "receptacle").count(), 2, "one circuit is printed by an A a sheet");

    let built = run_bim_build(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(built["devices"]["inserted"], json!(n), "{:#}", built["devices"]);
    assert_eq!(built["devices"]["by_level"], json!(want_by_level));
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(d.building_spec.as_deref().unwrap_or("")).unwrap_or_else(|e| panic!("{e}"));
    let devs: Vec<&cadaddy_walk3d::tags::ElementTag> = sp.tags.iter().filter(|t| t.id.starts_with("device:")).collect();
    assert_eq!(devs.len(), n as usize);
    let e = devs.iter().find(|t| t.fields.contains_key("circuit")).unwrap_or_else(|| panic!("no circuit on any device"));
    assert_eq!((e.fields["circuit"].value.as_str(), e.fields["type"].value.as_str()), ("D-7", "A"));
    assert!(e.level.starts_with("Level ") && e.fields["sheet"].value.starts_with("Q-"), "{e:?}");
    assert_eq!(crate::cmd::readers::model_device_counts(d)["count"], json!(n));

    // The BOM: one electrical device line per type and level, with as many units.
    let bom = s.execute("bim.bom", &json!({"group_by": "level"})).unwrap_or_else(|e| panic!("{e}"));
    let lines: Vec<&Value> = bom["lines"].as_array().into_iter().flatten().filter(|l| l["category"] == "devices").collect();
    let units = |lv: &str| lines.iter().filter(|l| l["level"] == lv).filter_map(|l| l["net"].as_f64()).sum::<f64>();
    // The draft spec has one level, `Level 1`; sheet level 2 is named alike.
    assert_eq!((units("Level 1"), units("Level 2")), (10.0, 8.0), "{lines:#?}");
    assert!(lines.iter().any(|l| l["item"] == "duplex receptacle"), "{lines:#?}");
    assert!(lines.iter().all(|l| l["trade"] == "electrical"));
    // A and B are the lighting fixture schedule's rows: luminaires, the row their source.
    assert!(lines.iter().any(|l| l["item"] == "luminaire A" && l["level"] == "Level 2" && l["net"] == json!(4.0)), "{lines:#?}");
    assert!(!lines.iter().any(|l| l["item"].as_str().is_some_and(|i| i.starts_with("device type") || i.starts_with("UNRESOLVED"))), "{lines:#?}");
    let a = devs.iter().find(|t| t.fields.get("type").is_some_and(|f| f.value == "A")).unwrap_or_else(|| panic!("no A"));
    assert_eq!(a.fields["kind_source"].value, "Q-1 LIGHTING FIXTURE SCHEDULE: A 2X4 LED TROFFER", "{a:?}");
    // The takeoff stage uses the model takeoff (bim.takeoff) and reports a summary.
    let t = run_takeoff(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let summary = &t["summary"];
    assert!(summary["line_count"].as_u64().unwrap_or(0) > 0, "takeoff should have lines: {t:#}");
    assert!(summary["trades"].as_array().is_some_and(|a| a.iter().any(|v| v == "electrical")), "trades should include electrical: {summary:#}");
    assert!(summary["levels"].as_array().is_some_and(|a| !a.is_empty()), "levels should be reported: {summary:#}");
    // The device lines in bim.takeoff should account for at least the device count.
    let device_count: f64 =
        t["lines"].as_array().into_iter().flatten().filter(|l| l["category"] == "devices").filter_map(|l| l["qty"].as_f64()).sum();
    assert!(device_count >= f64::from(n), "device count {device_count} should be >= {n}: {:#}", t["lines"]);
    // Built again: the same devices, not twice as many.
    let again = run_bim_build(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again["devices"]["inserted"], json!(n));
    assert_eq!(s.doc().map(crate::cmd::readers::model_device_counts).unwrap_or_default()["count"], json!(n));
}

/// Q6292: one set of plans for two buildings. The titles name them: a plan naming one goes to
/// that building only, a plan naming both is built in each, and the BOM counts both.
/// (Through the job's JSON only: on a build that makes one building, it fails.)
#[test]
fn a_plan_for_two_buildings_is_built_once_per_building() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    // (sheet, its title, luminaires on it)
    let plans =
        [("Q-11", "LIGHTING PLAN - BUILDING A", 3), ("Q-12", "LIGHTING PLAN - BUILDING B", 2), ("Q-13", "LIGHTING PLAN - BUILDINGS A & B", 4)];
    job.sheets = Some(
        json!({"sheets": plans.iter().map(|(n, t, _)| json!({"number": n, "sheet_type": "plan", "level": "1", "discipline": "E", "title": t})).collect::<Vec<_>>()}),
    );
    job.sheets_loaded = true;
    for (i, (name, _, n)) in plans.iter().enumerate() {
        let x0 = 3000.0 * i as f64;
        let texts: Vec<(&str, f64, f64, f64)> = vec![
            ("LIGHTING FIXTURE SCHEDULE", x0 + 1000.0, 800.0, 8.0),
            ("TYPE", x0 + 1000.0, 785.0, 5.0),
            ("DESCRIPTION", x0 + 1030.0, 785.0, 5.0),
            ("A", x0 + 1000.0, 772.0, 5.0),
            ("2X4 LED TROFFER", x0 + 1030.0, 772.0, 5.0),
        ];
        let syms: Vec<(&str, f64, f64)> = (0..*n).map(|k| ("A", x0 + 100.0 + 40.0 * f64::from(k), 300.0)).collect();
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(&mut s, &texts, &syms);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: (*name).into(), lo, hi });
        job.sheet_regions.push(SheetRegion {
            number: (*name).into(),
            level: "1".into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: [x0, 0.0, x0 + 2000.0, 1000.0],
            area: None,
            title_block: None,
            not_built: String::new(),
            levels: Vec::new(),
            view: None,
        });
    }
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r["devices"]["count"], json!(9), "{r:#}");
    let built = run_bim_build(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    // Two buildings: A where the plans draw it, B beside it (no site plan: inferred).
    let b = &built["buildings"]["buildings"];
    assert_eq!((b[0]["name"].clone(), b[1]["name"].clone()), (json!("A"), json!("B")), "{:#}", built["buildings"]);
    assert_eq!((b[0]["place"].clone(), b[1]["place"].clone()), (json!("drawn"), json!("inferred")));
    assert!(b[1]["offset_ft"][0].as_f64().is_some_and(|x| x > 0.0), "{b:#}");
    // A: its own 3 and the shared 4; B: its own 2 and a copy of the shared 4.
    let in_building = |s: &mut crate::Session, name: &str| {
        s.execute("bim.props.find", &json!({"kind": "light_fixture", "where": {"building": name}, "limit": 1000}))
            .map_or(0, |v| v["count"].as_u64().unwrap_or(0))
            + s.execute("bim.props.find", &json!({"kind": "device", "where": {"building": name}, "limit": 1000}))
                .map_or(0, |v| v["count"].as_u64().unwrap_or(0))
    };
    assert_eq!((in_building(&mut s, "A"), in_building(&mut s, "B")), (7, 6));
    assert!(job.findings.iter().any(|f| f.description.contains("2 buildings")), "a finding says what was assumed");
    // The BOM counts each building's: 3 + 2 + 4 twice.
    let bom = s.execute("bim.bom", &json!({"group_by": "level"})).unwrap_or_else(|e| panic!("{e}"));
    let units: f64 = bom["lines"].as_array().into_iter().flatten().filter(|l| l["category"] == "devices").filter_map(|l| l["net"].as_f64()).sum();
    assert_eq!(units, 13.0, "{:#}", bom["lines"]);
    // Placed again: the same.
    s.execute("model.buildings", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((in_building(&mut s, "A"), in_building(&mut s, "B")), (7, 6));
}

#[test]
fn a_device_takes_the_circuit_stacked_under_its_own_tag() {
    use cadaddy_geom::Vec2;
    use cadaddy_mepfix::sheet_facts::TextItem;
    let text = |v: &str, x: f64, y: f64| TextItem { value: v.into(), at: Vec2::new(x, y), height: 1.0, rotation: 0.0 };
    // Another device's pair above the symbol, this one's tag and circuit below it.
    let texts = vec![text("A", 0.0, 4.0), text("A-3,e", 0.0, 2.6), text("L4", 1.0, -2.0), text("A-2", 1.0, -3.4)];
    let circuits: Vec<&TextItem> = texts.iter().filter(|t| circuit_text(&t.value, &BTreeSet::new())).collect();
    let symbol = Vec2::new(1.5, 0.8);
    assert_eq!(super::super::readers::circuit_of(&texts, &circuits, "L4", None, symbol), "A-2");
    // The import keeps the tag on the symbol, where it was printed.
    let kept: Vec<TextItem> = texts.iter().filter(|t| t.value != "L4").cloned().collect();
    let circuits: Vec<&TextItem> = kept.iter().filter(|t| circuit_text(&t.value, &BTreeSet::new())).collect();
    assert_eq!(super::super::readers::circuit_of(&kept, &circuits, "L4", Some((Vec2::new(1.0, -2.0), 1.0)), symbol), "A-2");
    // No tag text found: the circuit nearest the symbol.
    assert_eq!(super::super::readers::circuit_of(&kept, &circuits, "L4", None, symbol), "A-3,e");
}

#[test]
fn circuit_tags_are_not_device_types() {
    for t in ["D-1", "DP1-13", "DP2-4", "B-12", "A-2"] {
        assert!(super::is_circuit_tag(t), "{t}");
    }
    for t in ["A", "OS", "EF", "L4", "XA", "DH", "REC", "-1", "A-", "D-1A"] {
        assert!(!super::is_circuit_tag(t), "{t}");
    }
}

/// Q6031: question payloads always have choices, crops are >= 800 px, and completeness
/// questions offer "drawn as" alternatives from unlisted tags.
#[test]
fn askcrops_questions_have_choices_and_readable_crops() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/askcrops-test", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [{"number": "E-1", "sheet_type": "plan", "discipline": "E"}]}));
    job.sheets_loaded = true;
    // A legend with types A (lights) and B, then 3 x A, 3 x B, plus 4 x unlisted "W1"
    // and 4 x unlisted "JL".
    let schedule: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("A", 1000.0, 772.0, 5.0),
        ("2X4 LED TROFFER", 1030.0, 772.0, 5.0),
        ("B", 1000.0, 760.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 760.0, 5.0),
    ];
    let mut syms: Vec<(&str, f64, f64)> = vec![("A", 990.0, 772.0)]; // legend sample
    // 3 x A and 3 x B on the plan
    for i in 0..3 {
        syms.push(("A", 100.0 + 40.0 * f64::from(i), 300.0));
    }
    for i in 0..3 {
        syms.push(("B", 100.0 + 40.0 * f64::from(i), 200.0));
    }
    // 4 x unlisted "W1" and 4 x "JL"
    for i in 0..4 {
        syms.push(("W1", 100.0 + 40.0 * f64::from(i), 500.0));
    }
    for i in 0..4 {
        syms.push(("JL", 100.0 + 40.0 * f64::from(i), 600.0));
    }
    let lo = s.doc().map_or(0, |d| d.handseed);
    add_sheet(&mut s, &schedule, &syms);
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
    let _r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let completeness = job.stage(StageName::Devices).map(|st| st.completeness.clone()).unwrap_or_default();

    // ── Unknown-tag questions: every one must have choices ──
    let unkn_qs: Vec<&Question> = completeness.iter().filter(|q| q.question.contains("Unknown")).collect();
    assert!(unkn_qs.len() >= 2, "expected questions for W1 and JL: {}", unkn_qs.len());
    for q in &unkn_qs {
        assert!(!q.choices.is_empty(), "unknown-tag question must have choices: {}", q.question);
        assert!(q.choices.iter().any(|c| c == "skip"), "missing 'skip' in: {:?}", q.choices);
        assert!(q.choices.iter().any(|c| c.contains("not a device")), "missing 'not a device' in: {:?}", q.choices);
        // Should include legend types as choices.
        assert!(q.choices.iter().any(|c| c == "A" || c == "B"), "missing legend types in choices: {:?}", q.choices);
        // Crop evidence: sheet info present.
        let ev = q.evidence.as_ref().expect("evidence");
        assert_eq!(ev.sheet.as_deref(), Some("E-1"), "evidence should name the sheet");
    }

    // ── Completeness questions: must have choices ──
    let comp_qs: Vec<&Question> = completeness.iter().filter(|q| q.question.starts_with("I counted")).collect();
    assert!(!comp_qs.is_empty(), "no completeness questions");
    for q in &comp_qs {
        assert!(q.choices.len() >= 2, "completeness question needs choices: {} -> {:?}", q.question, q.choices);
        // Should offer "drawn as" alternatives for the unlisted tags.
        let has_drawn_as = q.choices.iter().any(|c| c.starts_with("They are drawn as"));
        assert!(has_drawn_as, "completeness question should offer 'drawn as' alternatives from unlisted tags: {:?}", q.choices);
    }

    // ── Crop size check for unknown tags ──
    for q in &unkn_qs {
        if let Some(ev) = &q.evidence
            && let Some(path) = &ev.crop_png_path
        {
            let png = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert!(png.starts_with(b"\x89PNG"), "not PNG: {path}");
            assert!(png.len() >= 24, "PNG too short");
            let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
            let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
            assert!(w >= 800 && h >= 800, "crop {path} too small: {w}x{h}");
        }
    }

    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("cadaddy-{}", job.id)));
}

/// Q6172: on one sheet a device, a dimension, a keynote marker and a detail bubble are one
/// object and three not-objects, each with its reason; the device's mark links to the element
/// it became. A device the enlarged plan shows and the overall plan shows too is one object
/// with two marks: the overall plan's copy says which mark it is.
#[test]
fn the_inventory_says_what_each_mark_is_and_what_became_of_it() {
    let (mut s, mut job, (lo, hi)) = inventory_job();
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    assert!(!job.devices.is_empty());
    let handles: Vec<String> = job.devices.iter().map(|dv| dv.handle.clone()).filter(|h| !h.is_empty()).collect();
    for h in &handles {
        built_device(&mut s, h);
    }
    let inv = job_inventory(&s, &job);
    let on_e1: Vec<&super::super::inventory::Mark> = inv.marks.iter().filter(|m| m.sheet == "E-1").collect();
    let handle_in = |m: &super::super::inventory::Mark| u64::from_str_radix(&m.handle, 16).is_ok_and(|h| (lo..hi).contains(&h));
    assert!(on_e1.iter().all(|m| m.handle.is_empty() || handle_in(m)), "E-1's marks are its own objects");
    let find = |text: &str, near: [f64; 2]| {
        on_e1
            .iter()
            .copied()
            .filter(|m| m.text == text)
            .min_by(|a, b| (a.at[0] - near[0]).hypot(a.at[1] - near[1]).total_cmp(&(b.at[0] - near[0]).hypot(b.at[1] - near[1])))
            .unwrap_or_else(|| panic!("no {text} on E-1: {on_e1:#?}"))
    };
    // The device (an F receptacle outside the enlarged core): an object, built.
    let device = find("F", [13.0, 15.5]);
    assert_eq!((device.what.as_str(), device.object, device.status.as_str()), ("symbol", true, super::super::inventory::BUILT), "{device:?}");
    assert_eq!(device.elements.len(), 1, "{device:?}");
    assert_eq!((device.level.as_str(), device.trade.as_str()), ("1", "E"));
    // The dimension, the keynote and the detail bubble 2/E-4: not objects, and why.
    let dim = find("12'-6\"", [2.0, 20.0]);
    assert_eq!((dim.object, dim.status.as_str(), dim.reason.as_str()), (false, super::super::inventory::NOT_OBJECT, "dimension"), "{dim:?}");
    let keynote = find("3", [25.0, 10.0]);
    assert_eq!((keynote.object, keynote.reason.as_str()), (false, "keynote or view number"), "{keynote:?}");
    for text in ["2", "E-4"] {
        let b = find(text, [14.2, 16.6]);
        assert_eq!((b.what.as_str(), b.object), ("callout", false), "{b:?}");
        assert!(b.reason.starts_with("view bubble (detail_bubble"), "{b:?}");
    }
    // The core's devices: the enlarged plan E-3's marks are the objects; the overall plan's
    // copies are duplicates of them, and the kept mark lists its copy.
    let copies: Vec<&super::super::inventory::Mark> =
        on_e1.iter().copied().filter(|m| m.what == "symbol" && m.status == super::super::inventory::DUPLICATE).collect();
    assert_eq!(copies.len(), 3, "{on_e1:#?}");
    for c in &copies {
        let kept = c.same_as.and_then(|i| inv.marks.get(i)).unwrap_or_else(|| panic!("no kept mark: {c:?}"));
        assert_eq!((kept.sheet.as_str(), kept.text.as_str(), kept.status.as_str()), ("E-3", "A", super::super::inventory::BUILT), "{kept:?}");
        assert!(kept.also_on.contains(&c.id), "{kept:?}");
        assert!(c.object && c.elements.is_empty(), "{c:?}");
    }
    // Every object mark is built or says why not; the summary counts the core once.
    let s2 = inv.summary(true);
    let c = &s2["coverage"];
    assert_eq!(c["objects"].as_u64().map(|n| n + 3), c["object_marks"].as_u64(), "{s2:#}");
    assert!(
        inv.marks.iter().filter(|m| m.object).all(|m| m.status != super::super::inventory::UNEXPLAINED),
        "{:#?}",
        inv.marks.iter().filter(|m| m.object && m.status == "unexplained").collect::<Vec<_>>()
    );
    // E-0 and A-101 are listed, not drawn: sheets not read.
    let unread: Vec<&str> = inv.sheets_not_read.iter().map(|x| x.number.as_str()).collect();
    assert_eq!(unread, vec!["E-0", "E-2", "A-101"]);
}

/// Q6172 (answers 11-02): the sheets the job didn't load are read again at the end and their
/// marks inventoried: a legend row of a type the model has links to its devices, a row of a
/// kind nothing knows mints `legend:<its words>`, a note is a note; a page that can't be read
/// says why; the coverage counts the loaded and the end-read sheets apart.
#[test]
fn the_sheets_not_loaded_are_read_at_the_end() {
    use super::super::inventory::{self, NOT_OBJECT};
    let (mut s, mut job, _) = inventory_job();
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-1000, -1000, 1000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    super::super::readers::place_devices(&mut s, &job.devices, "test").unwrap_or_else(|e| panic!("{e}"));
    for h in job.devices.iter().map(|dv| dv.handle.clone()).filter(|h| !h.is_empty()).collect::<Vec<_>>() {
        built_device(&mut s, &h);
    }
    let receptacles = job.devices.iter().filter(|dv| dv.tag == "F").count();
    assert!(receptacles > 0);
    // A made-up symbol legend page (heading, F and an unknown QG row), a note and a dimension.
    let mut page = cadaddy_doc::Drawing::default();
    let lettering = [
        ("ELECTRICAL SYMBOL LEGEND", 1500.0, 1000.0, 8.0),
        ("F", 1505.0, 985.0, 5.0),
        ("DUPLEX RECEPTACLE", 1530.0, 985.0, 5.0),
        ("QG", 1505.0, 973.0, 5.0),
        ("NIGHT GLOW MARKER, 24V", 1530.0, 973.0, 5.0),
        ("ALL WORK SHALL MEET THE ADOPTED CODE", 200.0, 300.0, 5.0),
        ("3'-0\"", 600.0, 200.0, 5.0),
    ];
    for (v, x, y, h) in lettering {
        page.add(&Space::Model, Common::default(), EntityKind::Text(text(v, x, y, h))).unwrap_or_else(|e| panic!("{e}"));
    }
    // Two fills on one layer: one mark of two pieces.
    for x in [0.0, 50.0] {
        let corners = [Vec3::new(x, 0.0, 0.0), Vec3::new(x + 10.0, 0.0, 0.0), Vec3::new(x, 10.0, 0.0), Vec3::new(x + 10.0, 10.0, 0.0)];
        let common = Common { layer: "SHADE".into(), ..Common::default() };
        page.add(&Space::Model, common, EntityKind::Solid(cadaddy_doc::Solid { corners })).unwrap_or_else(|e| panic!("{e}"));
    }
    // Its frame: a border and a title-block rule; lettering in the title block is the block's.
    let border = cadaddy_doc::LwPolyline {
        vertices: [(0.0, -50.0), (2000.0, -50.0), (2000.0, 1200.0), (0.0, 1200.0)]
            .iter()
            .map(|(x, y)| cadaddy_geom::PolyVertex { p: cadaddy_geom::Vec2::new(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
            .collect(),
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    };
    page.add(&Space::Model, Common::default(), EntityKind::LwPolyline(border)).unwrap_or_else(|e| panic!("{e}"));
    let rule = cadaddy_doc::Line { a: Vec3::new(1800.0, -50.0, 0.0), b: Vec3::new(1800.0, 1200.0, 0.0) };
    page.add(&Space::Model, Common::default(), EntityKind::Line(rule)).unwrap_or_else(|e| panic!("{e}"));
    page.add(&Space::Model, Common::default(), EntityKind::Text(text("JOB REF:", 1850.0, 100.0, 5.0))).unwrap_or_else(|e| panic!("{e}"));
    // A schedule's cell (a box) holding lettering no other rule explains.
    let cell = cadaddy_doc::LwPolyline {
        vertices: [(100.0, 500.0), (200.0, 500.0), (200.0, 510.0), (100.0, 510.0)]
            .iter()
            .map(|(x, y)| cadaddy_geom::PolyVertex { p: cadaddy_geom::Vec2::new(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
            .collect(),
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    };
    page.add(&Space::Model, Common::default(), EntityKind::LwPolyline(cell)).unwrap_or_else(|e| panic!("{e}"));
    page.add(&Space::Model, Common::default(), EntityKind::Text(text("VACANT ROW", 110.0, 503.0, 5.0))).unwrap_or_else(|e| panic!("{e}"));
    // The same words outside any cell: nothing explains them.
    page.add(&Space::Model, Common::default(), EntityKind::Text(text("UNUSED ROW", 110.0, 700.0, 5.0))).unwrap_or_else(|e| panic!("{e}"));
    // The lettering, the fills, the frame's and the cell's line work, the title block's and
    // the two cells' lettering.
    let n = lettering.len() + 5;
    // The index lists a view of a loaded sheet by its own number: that sheet is read already.
    if let Some(list) = job.sheets.as_mut().and_then(|v| v.get_mut("sheets")).and_then(Value::as_array_mut) {
        list.push(json!({"number": "E-1/2", "title": "A VIEW OF E-1", "discipline": "E", "type": "plan"}));
    }
    let (fates, pages) = mark_fates(&s, &job);
    let mut asked: Vec<String> = Vec::new();
    let mut reader = |sh: &Value| {
        let number = sh.get("number").and_then(Value::as_str).unwrap_or("").to_string();
        asked.push(number.clone());
        match number.as_str() {
            "E-0" => Ok(page.clone()),
            "E-2" => Ok(cadaddy_doc::Drawing::default()),
            _ => Err("a made-up page that can't be read".to_string()),
        }
    };
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let inv = inventory::take(d, &job, &pages, &fates, Some(&mut reader));
    assert_eq!(asked, vec!["E-0", "E-2", "A-101"]);
    let sheet = |n: &str| inv.sheets_not_read.iter().find(|x| x.number == n).unwrap_or_else(|| panic!("{n}: {:?}", inv.sheets_not_read));
    assert!(sheet("E-0").read && sheet("E-0").marks == n, "{:?}", sheet("E-0"));
    assert!(inv.sheets_not_read.iter().all(|x| x.number != "E-1/2"), "a view of a loaded sheet is no sheet not read");
    assert!(sheet("E-2").read && sheet("E-2").marks == 0);
    assert_eq!((sheet("A-101").read, sheet("A-101").why.as_str()), (false, "a made-up page that can't be read"));
    let on_e0: Vec<&inventory::Mark> = inv.marks.iter().filter(|m| m.sheet == "E-0").collect();
    assert_eq!(on_e0.len(), n);
    assert_eq!(on_e0.iter().find(|m| m.text == "JOB REF:").map(|m| m.reason.as_str()), Some("title block"), "{on_e0:#?}");
    let said = |t: &str| on_e0.iter().find(|m| m.text == t).map(|m| (m.status.clone(), m.reason.clone())).unwrap_or_default();
    assert_eq!(said("VACANT ROW"), (NOT_OBJECT.to_string(), "a table's cell (a schedule's or a diagram's lettering)".to_string()));
    assert_eq!(said("UNUSED ROW").0, inventory::UNEXPLAINED);
    let fills = on_e0.iter().find(|m| m.what == "hatch").unwrap_or_else(|| panic!("no fills: {on_e0:#?}"));
    assert_eq!((fills.count, fills.status.as_str(), fills.text.as_str()), (2, NOT_OBJECT, "fills on layer SHADE"), "{fills:?}");
    assert!(on_e0.iter().all(|m| m.end_read && m.handle.is_empty() && m.trade == "E"), "{on_e0:#?}");
    assert!(inv.marks.iter().filter(|m| m.sheet != "E-0").all(|m| !m.end_read));
    let mark = |t: &str| on_e0.iter().copied().find(|m| m.text == t).unwrap_or_else(|| panic!("no {t}: {on_e0:#?}"));
    // The F row: receptacles, the model's F devices linked.
    let f = mark("F");
    assert_eq!((f.what.as_str(), f.object, f.status.as_str(), f.kind.as_str()), ("legend_row", false, NOT_OBJECT, "receptacle"), "{f:?}");
    assert_eq!(f.count, receptacles, "{f:?}");
    assert!(!f.elements.is_empty() && f.elements.len() <= receptacles, "{f:?}");
    assert_eq!(f.source, "E-0 ELECTRICAL SYMBOL LEGEND: F DUPLEX RECEPTACLE");
    // The QG row: a kind of its own words, no device of it in the model.
    let qg = mark("QG");
    assert_eq!(qg.kind, "legend:night glow marker 24v", "{qg:?}");
    assert!(qg.elements.is_empty() && qg.reason.contains("no device in the model"), "{qg:?}");
    assert_eq!((mark("ALL WORK SHALL MEET THE ADOPTED CODE").reason.as_str(), mark("3'-0\"").reason.as_str()), ("note", "dimension"));
    // Coverage: the loaded sheets and the end-read ones apart; the unreadable page named.
    let v = inv.summary(true);
    let n = n as u64;
    assert_eq!(v["coverage_by_read"]["end_read"]["marks"].as_u64(), Some(n), "{v:#}");
    let loaded = v["coverage_by_read"]["loaded"]["marks"].as_u64().unwrap_or(0);
    assert_eq!(Some(loaded + n), v["coverage"]["marks"].as_u64());
    assert_eq!(v["sheets_end_read"], 2);
    assert_eq!(v["sheets_unreadable"][0]["sheet"], "A-101");
    assert_eq!(v["by_sheet"]["E-0"]["marks"].as_u64(), Some(n));
}

/// Q6172: `bim.inventory` lists marks by sheet and status, pages within the answer size, and
/// keeps what it took in the drawing.
#[test]
fn bim_inventory_lists_and_filters_marks() {
    let (mut s, mut job, _) = inventory_job();
    run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    save_job(&mut s, &job).unwrap_or_else(|e| panic!("{e}"));
    let v = s.execute("bim.inventory", &json!({"sheet": "E-1", "status": "not_object", "limit": 200})).unwrap_or_else(|e| panic!("{e}"));
    assert!(v.to_string().len() <= super::super::agentready::ANSWER_MAX, "{}", v.to_string().len());
    let marks = v["marks"].as_array().cloned().unwrap_or_default();
    assert!(!marks.is_empty());
    assert!(marks.iter().all(|m| m["sheet"] == "E-1" && m["status"] == "not_object" && m["reason"].as_str().is_some_and(|r| !r.is_empty())), "{v:#}");
    assert!(v["total"].as_u64() >= Some(marks.len() as u64));
    assert!(s.doc().is_ok_and(|d| super::super::inventory::stored(d).is_some()), "kept in the drawing");
    // The job's report gives its coverage by trade and sheet.
    let report = s.execute("job.report", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    let inv = &report["inventory"];
    assert!(inv["coverage"]["marks"].as_u64().is_some_and(|n| n > 0), "{report:#}");
    assert!(inv["by_sheet"]["E-1"]["marks"].as_u64().is_some_and(|n| n > 0) && inv["by_trade"]["E"].is_object(), "{inv:#}");
    let objects = s.execute("bim.inventory", &json!({"object": true, "kind": "luminaire"})).unwrap_or_else(|e| panic!("{e}"));
    assert!(objects["marks"].as_array().is_some_and(|a| a.iter().all(|m| m["object"] == true && m["kind"] == "luminaire")), "{objects:#}");
    // No job: an error that says what to do.
    let mut empty = Session::new();
    let e = empty.execute("bim.inventory", &json!({})).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(e.contains("job.start"), "{e}");
}

#[test]
fn the_lighting_step_gives_luminaires_their_documents_fields_links_controls_and_queues_each_conflict() {
    use cadaddy_doc::props::{self, SourceKind};
    let mut s = crate::Session::new();
    s.execute("new", &json!({})).unwrap();
    let row = |tag: &str, model: &str, lamp: &str, install: &str, desc: &str| cadaddy_walk3d::FixtureType {
        tag: tag.into(),
        manufacturer: "MAKER ONE".into(),
        model: model.into(),
        lamp: lamp.into(),
        va: super::super::lighting::watts_of(lamp),
        voltage: "120".into(),
        installation: install.into(),
        description: desc.into(),
        source: "E-9 LIGHT FIXTURE SCHEDULE".into(),
        ..Default::default()
    };
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    sp.mep.fixture_schedule = vec![
        row("Q1", "AB12 L48 3500LM MVOLT 35K", "LED 30VA", "RECESSED", "OFFICE TROFFER"),
        row("Q8", "EM2", "LED 1VA", "7'-6\" AFF", "EMERGENCY LIGHT"),
        row("Q5", "X1", "LED 5VA", "SURFACE", "DECORATIVE WALL LIGHT"),
    ];
    sp.unit_instances = json!([{"number": "C1", "type": "TYPE 7A"}]);
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let sub = [("manufacturer", "Maker One Lighting"), ("catalog_number", "AB12 L48 4000LM MVOLT 40K")];
    let l1 = lit_device(&mut s, "luminaire", "Q1", "A1", "a", [0.0, 0.0], &sub);
    let l2 = lit_device(&mut s, "luminaire", "Q1", "A1", "a", [10.0, 0.0], &sub);
    let w1 = lit_device(&mut s, "3way_switch", "S3", "A1", "a", [2.0, 0.0], &[]);
    let w2 = lit_device(&mut s, "3way_switch", "S3", "A1", "a", [30.0, 0.0], &[]);
    let em = lit_device(&mut s, "luminaire", "Q8", "A1", "", [8.0, 8.0], &[]);
    lit_device(&mut s, "luminaire", "Q9", "A2", "b", [200.0, 0.0], &[]);
    lit_device(&mut s, "luminaire", "Q1", "C1", "c", [400.0, 0.0], &sub);
    lit_device(&mut s, "switch", "S", "C1", "c", [402.0, 0.0], &[]);
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [{"name": "TYPE 7A", "level": "1", "number": "C1", "outline": [[0, 0], [10, 0], [10, 10]]}]}));
    }
    let mut result = json!({
        "submittal_products": {
            "Q1": {"manufacturer": "Maker One Lighting", "catalog_number": "AB12 L48 4000LM MVOLT 40K", "category": "luminaire", "doc": "Package p.4"},
            "Q7": {"manufacturer": "Maker Three", "catalog_number": "ZZ1", "category": "luminaire", "doc": "Package p.12"},
            "QTY": {"manufacturer": "", "catalog_number": "VX-1", "category": "", "doc": "Other Package p.2"},
        }
    });
    lighting_step(&mut s, &mut job, &[], &mut result).unwrap();
    let d = s.doc().unwrap();
    let get = |h: cadaddy_doc::Handle, k: &str| {
        d.model.get(h).and_then(|e| props::read(&e.common.xdata).get(k).cloned()).map(|p| (p.text(), p.source.kind, p.source.doc.unwrap_or_default()))
    };
    // Each field from the first document that gives it, with its source.
    assert_eq!(get(l1, "cct").map(|x| (x.0, x.1)), Some(("4000K".to_string(), SourceKind::Submittal)), "decoded from the submitted catalog number");
    // Corrected for the field (Q6216): the submittal's value installed, the schedule's kept
    // beside it as the design value, with the rule.
    assert_eq!(get(l1, "design:cct").map(|x| (x.0, x.1)), Some(("3500K".to_string(), SourceKind::Schedule)), "the schedule's CCT kept");
    assert!(get(l1, "correction:cct").is_some_and(|x| x.0.starts_with("G-DOC-ORDER")), "{:?}", get(l1, "correction:cct"));
    let cf = job.conflicts();
    assert!(cf["corrected"].as_u64().is_some_and(|n| n >= 1), "{cf}");
    assert!(
        job.findings.iter().any(|f| f.description.starts_with("Lighting conflicts, CCT") && f.corrected.is_some_and(|c| c[0] == c[1] && c[0] > 0)),
        "the CCT conflict is corrected"
    );
    assert_eq!(get(l1, "lamp").map(|x| x.1), Some(SourceKind::Schedule), "the submittal says nothing of it");
    assert_eq!(get(l1, "mounting_type").map(|x| x.0), Some("RECESSED".to_string()));
    assert_eq!(get(em, "manufacturer").map(|x| (x.0, x.1)), Some(("MAKER ONE".to_string(), SourceKind::Schedule)), "no submittal: the schedule's");
    // The controls, both ways; the 3-way pair; the emergency light unswitched.
    assert_eq!(get(l1, "controlled_by").map(|x| x.0), Some(format!("{}, {}", w1.hex(), w2.hex())));
    assert_eq!(get(w1, "controls").map(|x| x.0), Some(format!("{}, {}", l1.hex(), l2.hex())));
    assert_eq!(get(w1, "three_way_with").map(|x| x.0), Some(w2.hex()));
    assert_eq!(get(em, "unswitched").map(|x| x.0), Some("yes".to_string()));
    assert!(get(em, "emergency").is_some_and(|x| x.2.contains("EMERGENCY LIGHT")));
    // Every disagreement a review item of kind conflict, both sides cited.
    let rfis = s.execute("rfi.list", &json!({"kind": "conflict"})).unwrap();
    let items = rfis["items"].as_array().unwrap();
    let topics: Vec<&str> = items.iter().filter_map(|r| r["topic"].as_str()).collect();
    for want in [
        "lighting: CCT",
        "lighting: lumens",
        "lighting: plan type with no schedule row",
        "lighting: scheduled type on no plan",
        "lighting: submitted type with no schedule row",
        "lighting: fixture leg with no switch",
        "lighting: guest room master control",
    ] {
        assert!(topics.contains(&want), "{want} in {topics:?}");
    }
    assert!(!items.iter().any(|r| r["issue"].as_str().is_some_and(|i| i.contains("QTY"))), "a header word is no type");
    assert!(items.iter().all(|r| r["sides"].as_array().is_some_and(|a| a.len() >= 2)), "{items:?}");
    let review = s.execute("review.list", &json!({"kind": "conflict", "limit": 50})).unwrap();
    let listed = review["items"].as_array().unwrap();
    assert_eq!(listed.len(), items.len(), "{review}");
    assert!(listed.iter().all(|i| i["kind"] == "conflict"));
    assert_eq!(result["lighting"]["controls"]["leg"], json!(3), "{}", result["lighting"]);
    // A second build replaces the open items (no doubles).
    lighting_step(&mut s, &mut job, &[], &mut result).unwrap();
    let again = s.execute("rfi.list", &json!({"kind": "conflict"})).unwrap();
    assert_eq!(again["total"], rfis["total"]);
}

/// fix-tagged-luminaires-dropped-ex1-regression (Q6906): an exit sign built by its own kind (a
/// symbol read as an exit sign) whose mark the fixture schedule lists is one of the schedule's
/// luminaires: on the plans, unswitched by its row, never a scheduled type on no plan. Before
/// the fix the lighting step looked at luminaire kinds only, so the type was asked about.
#[test]
fn a_scheduled_exit_sign_built_as_its_kind_is_on_the_plans() {
    use cadaddy_doc::props;
    let mut s = crate::Session::new();
    s.execute("new", &json!({})).unwrap();
    let row = |tag: &str, desc: &str| cadaddy_walk3d::FixtureType {
        tag: tag.into(),
        description: desc.into(),
        source: "E-9 LIGHT FIXTURE SCHEDULE".into(),
        ..Default::default()
    };
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    sp.mep.fixture_schedule = vec![row("Q1", "OFFICE TROFFER"), row("W4", "LED EXIT SIGN, SINGLE FACE, BATTERY")];
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    lit_device(&mut s, "luminaire", "Q1", "A1", "", [0.0, 0.0], &[]);
    let exit = lit_device(&mut s, "exit_sign", "W4", "A1", "", [6.0, 0.0], &[]);
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let mut result = json!({});
    lighting_step(&mut s, &mut job, &[], &mut result).unwrap();
    let rfis = s.execute("rfi.list", &json!({"kind": "conflict"})).unwrap();
    let no_plan: Vec<&Value> =
        rfis["items"].as_array().into_iter().flatten().filter(|r| r["topic"] == "lighting: scheduled type on no plan").collect();
    assert!(no_plan.is_empty(), "{no_plan:?}");
    let d = s.doc().unwrap();
    let unswitched = d.model.get(exit).and_then(|e| props::read(&e.common.xdata).get("unswitched").map(|p| p.text()));
    assert_eq!(unswitched.as_deref(), Some("yes"), "{}", result["lighting"]);
}

/// fix-lum-schedule-type-column-wrong: a schedule with a QTY column: the takeoff shows each
/// type's luminaires in the model beside the schedule's quantity (neither replaces the other)
/// and a difference is a review item.
#[test]
fn the_takeoff_shows_the_schedules_quantity_beside_the_models_count() {
    let mut s = crate::Session::new();
    s.execute("new", &json!({})).unwrap();
    let row = |tag: &str, q: Option<u32>| cadaddy_walk3d::FixtureType {
        tag: tag.into(),
        description: "DOWNLIGHT".into(),
        source: "E-9 LIGHTING FIXTURE SCHEDULE".into(),
        quantity: q,
        ..Default::default()
    };
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    sp.mep.fixture_schedule = vec![row("Q1", Some(3)), row("Q8", Some(1)), row("Q5", None)];
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    lit_device(&mut s, "luminaire", "Q1", "A1", "", [0.0, 0.0], &[]);
    lit_device(&mut s, "luminaire", "Q1", "A1", "", [10.0, 0.0], &[]);
    lit_device(&mut s, "luminaire", "Q8", "A1", "", [20.0, 0.0], &[]);
    lit_device(&mut s, "luminaire", "Q5", "A1", "", [30.0, 0.0], &[]);
    let t = s.execute("bim.takeoff", &json!({"group_by": "type", "keep": false})).unwrap();
    assert_eq!(
        t["luminaire_schedule_quantities"],
        json!([
            {"type": "Q1", "plans": 2, "model": 2, "schedule": 3, "differ": true, "source": "E-9 LIGHTING FIXTURE SCHEDULE"},
            {"type": "Q8", "plans": 1, "model": 1, "schedule": 1, "differ": false, "source": "E-9 LIGHTING FIXTURE SCHEDULE"}
        ]),
        "{t:#}"
    );
    // The job read three Q8s off the plans (two on a sheet placed on no level): the plans'
    // count is the read one, the model's beside it.
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let lum = |x: f64| super::super::readers::ReadDevice { tag: "Q8".into(), at: [x, 0.0], kind: "luminaire".into(), ..Default::default() };
    job.devices = vec![lum(0.0), lum(1.0), lum(2.0)];
    save_job(&mut s, &job).unwrap();
    let t = s.execute("bim.takeoff", &json!({"group_by": "type", "keep": false})).unwrap();
    assert_eq!(t["luminaire_schedule_quantities"][1]["plans"], json!(3), "{t:#}");
    assert_eq!(
        (t["luminaire_schedule_quantities"][1]["model"].clone(), t["luminaire_schedule_quantities"][1]["differ"].clone()),
        (json!(1), json!(true))
    );
    job.devices.clear();
    let mut result = json!({});
    lighting_step(&mut s, &mut job, &[], &mut result).unwrap();
    let rfis = s.execute("rfi.list", &json!({"kind": "conflict"})).unwrap();
    let qty: Vec<&Value> = rfis["items"].as_array().into_iter().flatten().filter(|r| r["topic"] == "lighting: plan count vs quantity").collect();
    assert_eq!(qty.len(), 1, "Q1 only: {rfis:#}");
    assert!(qty[0]["issue"].as_str().is_some_and(|i| i.contains("show 2") && i.contains("quantity is 3")), "{:?}", qty[0]);
}

/// Q6336: a luminaire whose submittal page header names a product its own cut sheet doesn't
/// show (`bim.submittals` said it as `submittal_header`, no catalog number) is built as its
/// schedule row, not corrected to the header. Q6653: the header is one copied from another
/// product's page, so it is a record citing both, never a conflict RFI.
#[test]
fn a_submittal_header_its_cut_sheet_contradicts_is_recorded_not_a_correction() {
    use cadaddy_doc::props::{self, SourceKind};
    let mut s = crate::Session::new();
    s.execute("new", &json!({})).unwrap();
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    sp.mep.fixture_schedule = vec![cadaddy_walk3d::FixtureType {
        tag: "Q4".into(),
        manufacturer: "MAKER ONE".into(),
        model: "EU2-B-K-4M".into(),
        lamp: "LED 2VA".into(),
        voltage: "120".into(),
        installation: "WALL".into(),
        description: "EMERGENCY UNIT".into(),
        source: "E-9 LIGHT FIXTURE SCHEDULE".into(),
        ..Default::default()
    }];
    s.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let sub = [("submittal_header", "OTHERCO LIGHTING ZQ50RB")];
    let a = lit_device(&mut s, "luminaire", "Q4", "A1", "", [0.0, 0.0], &sub);
    let b = lit_device(&mut s, "luminaire", "Q4", "A1", "", [10.0, 0.0], &sub);
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let mut result = json!({"submittal_products": {"Q4": {"manufacturer": "", "catalog_number": "", "category": "luminaire", "doc": "Package p.4"}}});
    lighting_step(&mut s, &mut job, &[], &mut result).unwrap();
    let d = s.doc().unwrap();
    let get = |h: cadaddy_doc::Handle, k: &str| {
        d.model.get(h).and_then(|e| props::read(&e.common.xdata).get(k).cloned()).map(|p| (p.text(), p.source.kind))
    };
    for h in [a, b] {
        assert_eq!(get(h, "catalog_number"), Some(("EU2-B-K-4M".to_string(), SourceKind::Schedule)), "the schedule's, the cut sheet's");
        assert_eq!(get(h, "manufacturer"), Some(("MAKER ONE".to_string(), SourceKind::Schedule)));
        assert!(get(h, "correction:catalog_number").is_none() && get(h, "design:catalog_number").is_none(), "no correction from the header");
    }
    let rfis = s.execute("rfi.list", &json!({"kind": "conflict"})).unwrap();
    let mine: Vec<&Value> =
        rfis["items"].as_array().into_iter().flatten().filter(|r| r["topic"] == "lighting: submittal header vs its cut sheet").collect();
    assert!(mine.is_empty(), "a record, not an RFI: {rfis}");
    let rec = job.findings.iter().find(|f| f.description.starts_with("Lighting records, submittal header vs its cut sheet: 1")).expect("recorded");
    assert!(rec.description.contains("OTHERCO LIGHTING ZQ50RB") && rec.description.contains("MAKER ONE EU2-B-K-4M"), "{}", rec.description);
    assert!(rec.severity == 1 && rec.corrected.is_none(), "information, not a conflict finding");
    assert_eq!(result["lighting"]["records"]["submittal header vs its cut sheet"], 1, "{result}");
}

/// fix-lv-plan-devices-not-read: a set numbers its low-voltage sheets in the landscape series:
/// `QL-1 LOW VOLTAGE LEGEND AND NOTES` (its legend: CAMERA with its keyed lines `C =` ceiling dome, `W =`
/// wall dome 8' to 10' AFF, `W/B=` exterior bullet 12' to 18' from the ground; CARD READER `CR`;
/// DOOR POWER SUPPLY `PS`) and `QL-2 LOW VOLTAGE PLAN - LEVELS 1 & 2` (two floor
/// views). On each view two of each mark and two data outlets marked `2D`. Filed as the
/// low-voltage trade's by their titles (the classifier's rule), each mark is a device of its
/// legend row on its view's floor: the cameras of their keyed lines with the row's mounting,
/// `CR` and `PS` the legend's (not the electrical plan's usual occupancy sensor or outlet),
/// `2D` a data outlet of two drops. Filed by their number alone (landscape), none is.
#[test]
fn a_low_voltage_set_numbered_in_the_landscape_series_reads_its_devices_on_each_floor_view() {
    let build = |classified: bool| {
        let mut s = crate::Session::new();
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let discipline = |title: &str| if classified { cadaddy_mepfix::printset::title_trade_discipline("L", title) } else { "L".to_string() };
        let (notes, plans) = ("LOW VOLTAGE LEGEND AND NOTES", "LOW VOLTAGE PLAN - LEVELS 1 & 2");
        job.sheets = Some(json!({"sheets": [
            {"number": "QL-1", "title": notes, "discipline": discipline(notes), "type": "general"},
            {"number": "QL-2", "title": plans, "discipline": discipline(plans), "type": "plan", "level": "1"}
        ]}));
        job.sheets_loaded = true;
        let lo = s.doc().map_or(0, |d| d.handseed);
        let h = 5.0;
        let legend = [
            ("ELECTRICAL LEGEND", 100.0, 900.0, 8.0),
            ("SYMBOL", 100.0, 880.0, h),
            ("DESCRIPTION- LOW VOLTAGE DEVICES", 140.0, 880.0, h),
            ("TV", 104.0, 860.0, h),
            ("TELEVISION OUTLET", 140.0, 860.0, h),
            ("C", 110.0, 845.0, h),
            ("CAMERA", 140.0, 845.0, h),
            ("C", 150.0, 838.0, h),
            ("=", 160.0, 838.0, h),
            ("CEILING MOUNTED DOME. ONE DROP RUN TO THE HEAD END.", 172.0, 838.0, h),
            ("W =", 150.0, 831.0, h),
            ("ONE DROP RUN TO THE HEAD END. DOME CAMERA WALL", 172.0, 831.0, h),
            ("MOUNTED 8' TO 10' AFF. PROVIDE A RECESSED BOX.", 172.0, 824.0, h),
            ("W/B=", 150.0, 817.0, h),
            ("EXTERIOR BULLET CAMERA, MOUNTED 12' TO18'", 172.0, 817.0, h),
            ("ABOVE GRADE.", 172.0, 810.0, h),
            ("WIRELESS ACCESS POINT", 140.0, 800.0, h),
            ("CR", 104.0, 790.0, h),
            ("CARD READER", 140.0, 790.0, h),
            ("PS", 104.0, 780.0, h),
            ("DOOR POWER SUPPLY", 140.0, 780.0, h),
        ];
        add_sheet(&mut s, &legend, &[]);
        let mid = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: "QL-1".into(), lo, hi: mid });
        // The plan sheet: its two floor views side by side, each with two of every mark.
        let titles = [("LEVEL 1 - LOW VOLTAGE", 1000.0), ("LEVEL 2 - LOW VOLTAGE", 1500.0)];
        let texts: Vec<(&str, f64, f64, f64)> = titles.iter().map(|(t, x)| (*t, x + 100.0, 120.0, 8.0)).collect();
        let mut marks: Vec<(&str, f64, f64)> = Vec::new();
        for (_, x) in titles {
            for (i, m) in ["C", "W", "W/B", "CR", "PS", "2D"].iter().enumerate() {
                for k in 0..2 {
                    marks.push((m, x + 40.0 + 50.0 * i as f64, 200.0 + 60.0 * f64::from(k)));
                }
            }
        }
        add_sheet(&mut s, &texts, &marks);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: "QL-2".into(), lo: mid, hi });
        job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 950.0, 1000.0], ..region("QL-1", "", &discipline(notes), "general", 0.0) });
        for ((_, x), level) in titles.iter().zip(["1", "2"]) {
            job.sheet_regions.push(SheetRegion { rect: [*x, 0.0, x + 450.0, 1000.0], ..region("QL-2", level, &discipline(plans), "plan", 0.0) });
        }
        device_census(&s, &job, &[], &[])
    };
    let census = build(true);
    let mut by: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for dv in &census.placed {
        *by.entry((dv.level.clone(), dv.tag.clone(), dv.kind.clone())).or_default() += 1;
    }
    let want: BTreeMap<(String, String, String), usize> = ["1", "2"]
        .iter()
        .flat_map(|l| {
            [("C", "camera"), ("W", "camera"), ("W/B", "camera"), ("CR", "low_voltage_device"), ("PS", "low_voltage_device"), ("2D", "data_outlet")]
                .map(|(t, k)| ((l.to_string(), t.to_string(), k.to_string()), 2))
        })
        .collect();
    assert_eq!(by, want, "{:#?}", census.placed);
    let of = |tag: &str| census.placed.iter().filter(|d| d.tag == tag).collect::<Vec<_>>();
    // The cameras' mountings by their keyed lines: the ceiling dome at the ceiling, the wall
    // dome and the bullet at the middle of their ranges, the range kept in the note.
    assert!(of("C").iter().all(|d| d.notes.contains(&("mounting".into(), "ceiling".into())) && d.aff_in.is_none()), "{:?}", of("C"));
    assert!(of("W").iter().all(|d| d.aff_in == Some(108.0) && d.aff_note.contains("8' to 10'")), "{:?}", of("W"));
    assert!(of("W/B").iter().all(|d| d.aff_in == Some(180.0) && d.aff_note.contains("12' to 18'")), "{:?}", of("W/B"));
    assert!(of("W").iter().all(|d| d.kind_source.starts_with("QL-1 ELECTRICAL LEGEND: W CAMERA: ")), "{:?}", of("W"));
    assert!(of("PS").iter().all(|d| d.kind_source.contains("DOOR POWER SUPPLY")), "{:?}", of("PS"));
    assert!(of("2D").iter().all(|d| d.notes.contains(&("drops".into(), "2".into())) && d.ifc_class == "IfcOutlet"), "{:?}", of("2D"));
    // Filed as landscape sheets by their number alone: nothing on them is a device.
    let before = build(false);
    assert!(before.placed.is_empty(), "{:#?}", before.placed);
}

/// Q6880 (fix-foodservice-rows-without-power-connected): an architectural food-service plan's
/// equipment schedule lists a dishwasher, a work table and a sink with no electrical data (their
/// category, size, maker and model) and a fryer with its voltage and load. Its marks are on the
/// plan. Only an electrical sheet makes a no-data row's mark a connection: the electrical plan
/// draws the dishwasher's mark on the level (that copy is the connection, the architectural
/// copy none), a panel schedule names the sink's (the architectural copy is its connection), and
/// the work table's mark is on no electrical sheet (the equipment, no connection). The fryer's
/// row carries its electrical data: its mark is a connection where the architecture draws it.
#[test]
fn an_equipment_rows_mark_is_a_connection_only_with_electrical_data_or_an_electrical_sheet() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "QA-1", "discipline": "A", "sheet_type": "plan", "level": "1"},
        {"number": "QE-1", "discipline": "E", "sheet_type": "plan", "level": "1"},
        {"number": "QE-2", "discipline": "E", "sheet_type": "schedule"}
    ]}));
    job.sheets_loaded = true;
    let span = |s: &mut crate::Session, job: &mut GuidedJob, number: &str, texts: &[(&str, f64, f64, f64)], marks: &[(&str, f64, f64)]| {
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(s, texts, marks);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: number.into(), lo, hi });
    };
    let arch = [
        ("KITCHEN EQUIPMENT PLAN", 300.0, 900.0, 8.0),
        ("FOOD SERVICE EQUIPMENT SCHEDULE", 600.0, 800.0, 8.0),
        ("K10", 600.0, 780.0, 5.0),
        ("DISHWASHER, UNDERCOUNTER", 640.0, 780.0, 5.0),
        ("MAKER ONE", 760.0, 780.0, 5.0),
        ("K20", 600.0, 768.0, 5.0),
        ("TABLE, WORK; 30 X 72", 640.0, 768.0, 5.0),
        ("MAKER TWO", 760.0, 768.0, 5.0),
        ("K30", 600.0, 756.0, 5.0),
        ("FRYER, COUNTERTOP", 640.0, 756.0, 5.0),
        ("208V 1PH", 760.0, 756.0, 5.0),
        ("5.6 KW", 820.0, 756.0, 5.0),
        ("K40", 600.0, 744.0, 5.0),
        ("SINK, SCULLERY, 3 COMPARTMENTS", 640.0, 744.0, 5.0),
        ("MAKER TWO", 760.0, 744.0, 5.0),
    ];
    let arch_marks = [("K10", 100.0, 300.0), ("K20", 160.0, 300.0), ("K20", 220.0, 300.0), ("K30", 280.0, 300.0), ("K40", 340.0, 300.0)];
    span(&mut s, &mut job, "QA-1", &arch, &arch_marks);
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("QA-1", "1", "A", "plan", 0.0) });
    // The electrical plan draws the dishwasher's mark; its schedules sheet's panel schedule names
    // the sink's load.
    // It also tags three items of its own kitchen schedule by their numbers (`K51` for item 51),
    // and the dishwasher's (`K10`, item 10, its volts there).
    let e1_marks = [("K10", 2100.0, 300.0), ("K51", 2200.0, 300.0), ("K52", 2260.0, 300.0), ("K53", 2320.0, 300.0)];
    span(&mut s, &mut job, "QE-1", &[("POWER PLAN", 2300.0, 900.0, 8.0)], &e1_marks);
    job.sheet_regions.push(SheetRegion { rect: [2000.0, 0.0, 3000.0, 1000.0], ..region("QE-1", "1", "E", "plan", 2000.0) });
    let mut e2 = vec![("PANEL Q1", 4100.0, 600.0, 5.0), ("K40 - BOOSTER SINK HEATER", 4100.0, 580.0, 5.0)];
    e2.extend([("KITCHEN ELECTRICAL SCHEDULE", 4400.0, 900.0, 10.0), ("ITEM", 4300.0, 880.0, 4.0)]);
    for (i, (k, d)) in
        [("10", "DISHWASHER 30 120/208 1"), ("51", "HOT WELL 1.2 120 1 5-15P"), ("52", "MIXER 2.1 115 1 5-15P"), ("53", "COOLER 5 115 1 5-15P")]
            .into_iter()
            .enumerate()
    {
        let y = 860.0 - 20.0 * i as f64;
        e2.push((k, 4300.0, y, 4.0));
        e2.push((d, 4330.0, y, 4.0));
    }
    span(&mut s, &mut job, "QE-2", &e2, &[]);
    job.sheet_regions.push(SheetRegion { rect: [4000.0, 0.0, 5000.0, 1000.0], ..region("QE-2", "", "E", "schedule", 4000.0) });
    let census = device_census(&s, &job, &[], &[]);
    let of = |tag: &str, sheet: &str| census.placed.iter().filter(|d| d.tag == tag && d.sheet == sheet).collect::<Vec<_>>();
    let kinds: Vec<(String, String, String)> = census.placed.iter().map(|d| (d.tag.clone(), d.sheet.clone(), d.kind.clone())).collect();
    assert!(of("K20", "QA-1").is_empty(), "a work table's mark on no electrical sheet is no connection: {kinds:?}");
    assert!(of("K10", "QA-1").is_empty(), "the electrical plan's copy is the connection: {kinds:?}");
    assert!(of("K10", "QE-1").len() == 1 && of("K10", "QE-1").iter().all(|d| d.kind == "equipment connection"), "{kinds:?}");
    assert!(
        of("K40", "QA-1").len() == 1 && of("K40", "QA-1").iter().all(|d| d.kind == "equipment connection"),
        "listed on an electrical sheet: {kinds:?}"
    );
    assert!(
        of("K30", "QA-1").len() == 1 && of("K30", "QA-1").iter().all(|d| d.kind == "equipment connection"),
        "its row's electrical data: {kinds:?}"
    );
    for m in ["K51", "K52", "K53"] {
        assert!(
            of(m, "QE-1").len() == 1
                && of(m, "QE-1").iter().all(|d| d.kind == "equipment connection" && d.kind_source.starts_with("QE-2 KITCHEN ELECTRICAL SCHEDULE")),
            "an item of the electrical schedule by its number: {kinds:?}"
        );
    }
    assert!(
        of("K10", "QE-1").iter().all(|d| d.kind_source.starts_with("QE-2 KITCHEN ELECTRICAL SCHEDULE: K10 DISHWASHER 30")),
        "{:?}",
        of("K10", "QE-1")
    );
    assert_eq!(census.not_device.get(UNPOWERED_ROW_WHY), Some(&2), "{:?}", census.not_device);
    assert_eq!(census.not_device.get(UNPOWERED_ROW_DRAWN_WHY), Some(&1), "{:?}", census.not_device);
}

/// Q6880: two sheets' copies of one equipment connection within 3 ft are one, the electrical
/// sheet's kept with its place (a circuit only the other carried taken over); a copy farther off,
/// another mark, or two copies on one sheet (a schedule's quantity of 2) stay.
#[test]
fn one_equipment_connection_per_mark_and_spot_across_sheets() {
    let dv = |sheet: &str, tag: &str, at: [f64; 2], circuit: &str, handle: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: sheet.into(),
        level: "1".into(),
        circuit: circuit.into(),
        handle: handle.into(),
        kind: "equipment connection".into(),
        ..super::super::readers::ReadDevice::default()
    };
    let mut devices = vec![
        dv("QA-1", "K10", [100.0, 100.0], "Q1-3", "a1"),
        dv("QE-1", "K10", [106.0, 100.0], "", "e1"),
        dv("QA-1", "K23", [300.0, 100.0], "", "a2"),
        dv("QA-1", "K23", [310.0, 100.0], "", "a3"),
        dv("QE-1", "K23", [302.0, 100.0], "", "e2"),
        dv("QA-1", "K31", [500.0, 100.0], "", "a4"),
        dv("QE-1", "K31", [600.0, 100.0], "", "e3"),
    ];
    let electrical = |sheet: &str| sheet.starts_with("QE");
    let gone = one_connection_across_sheets(&mut devices, 3.0 * 12.0, &electrical);
    let left: Vec<&str> = devices.iter().map(|d| d.handle.as_str()).collect();
    assert_eq!(left, ["e1", "a3", "e2", "a4", "e3"], "{gone:?}");
    assert!(gone.iter().any(|(g, k, sh)| g == "a1" && k == "e1" && sh == "QE-1") && gone.iter().any(|(g, k, _)| g == "a2" && k == "e2"), "{gone:?}");
    assert_eq!(
        devices.first().map(|d| (d.at, d.circuit.as_str())),
        Some(([106.0, 100.0], "Q1-3")),
        "the electrical copy's place, the other's circuit"
    );
}

/// Q6886 (fix-luminaire-type-from-inner-label): a luminaire's type is the schedule mark that tags
/// it. An emergency unit's drawing lettered `EB` inside (smaller than the plan's type marks) with
/// the schedule's `E` or `E2` printed by it is that type, the `EB` an attribute; a symbol the
/// import made round the `E` over the same drawing is that fixture again, not a second one. An
/// `EB` unit with no mark by it keeps what its lettering says, and an `E` fixture drawn apart (its
/// own symbol, not over the unit's) stays its own fixture, its tag no other's. Run with the
/// `EB` row a legend on a sheet not loaded lists, and with no legend listing it. Before the fix
/// the units were `EB` luminaires and the import's symbol round an `E` one more `E`.
#[test]
fn a_luminaires_type_is_the_schedule_mark_by_it_not_the_lettering_inside_it() {
    use cadaddy_doc::Line;
    use cadaddy_mepfix::device_types::{Legend, LegendRow};
    // Each unit at (x, 100): the mark beside it, and whether the import made a symbol of the mark.
    let units: [(f64, Option<(&str, bool)>); 5] =
        [(100.0, Some(("E", true))), (200.0, Some(("E", false))), (300.0, Some(("E2", false))), (400.0, None), (630.0, None)];
    for listed in [true, false] {
        let mut s = crate::Session::new();
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheets = Some(json!({"sheets": [{"number": "E-1", "discipline": "E", "sheet_type": "plan", "level": "1"}]}));
        job.sheets_loaded = true;
        let lo = s.doc().map_or(0, |d| d.handseed);
        let mut copy_handle = String::new();
        let own_e: String;
        {
            let Ok(d) = s.doc_mut() else { panic!("no drawing") };
            let seg = |a: [f64; 2], b: [f64; 2]| EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) });
            let round = |c: [f64; 2], r: f64| EntityKind::Circle(Circle { center: Vec3::new(c[0], c[1], 0.0), radius: r });
            let blocks: [(&str, Vec<EntityKind>); 3] = [
                // An emergency unit: its box and two heads.
                (
                    "PDF-SYM-40",
                    vec![
                        seg([-8.0, -5.0], [8.0, -5.0]),
                        seg([8.0, -5.0], [8.0, 5.0]),
                        seg([8.0, 5.0], [-8.0, 5.0]),
                        seg([-8.0, 5.0], [-8.0, -5.0]),
                        round([-5.0, 3.0], 1.5),
                        round([5.0, 3.0], 1.5),
                    ],
                ),
                // The import's symbol round a mark: pieces of the unit's box under it.
                ("PDF-SYM-41", vec![seg([-4.0, -4.0], [4.0, -4.0]), seg([-4.0, -4.0], [-4.0, 2.0]), seg([4.0, -4.0], [4.0, 2.0])]),
                // A downlight.
                ("PDF-SYM-42", vec![round([0.0, 0.0], 5.0), round([0.0, 0.0], 3.0)]),
            ];
            for (name, parts) in blocks {
                let mut b = Block::new(name);
                for kind in parts {
                    b.entities.push(cadaddy_doc::Entity { handle: d.new_handle(), common: Common::default(), kind });
                }
                d.blocks.insert(name.into(), std::sync::Arc::new(b));
            }
            let common = || Common { layer: "PDF".into(), ..Common::default() };
            let insert = |d: &mut cadaddy_doc::Drawing, block: &str, x: f64, y: f64, tag: &str, tag_at: [f64; 2], h: f64| {
                let attribs = vec![Attrib {
                    tag: "TAG".into(),
                    text: text(tag, tag_at[0], tag_at[1], h),
                    invisible: false,
                    constant: false,
                    prompt: String::new(),
                    props: AttribProps::default(),
                    multiline: None,
                    modes: AttribModes::default(),
                }];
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
                d.add(&Space::Model, common(), EntityKind::Insert(ins)).map(|h| h.hex()).unwrap_or_default()
            };
            let mut texts: Vec<(String, f64, f64, f64)> = vec![("LIGHTING PLAN".into(), 300.0, 400.0, 8.0)];
            // The sheet's luminaire schedule: E, E2 and A1, no EB.
            for (v, x, y, h) in [
                ("LIGHTING FIXTURE SCHEDULE", 800.0, 800.0, 8.0),
                ("TYPE", 800.0, 785.0, 5.0),
                ("DESCRIPTION", 830.0, 785.0, 5.0),
                ("A1", 800.0, 772.0, 5.0),
                ("LED DOWNLIGHT", 830.0, 772.0, 5.0),
                ("E", 800.0, 760.0, 5.0),
                ("EMERGENCY LIGHT, BATTERY UNIT", 830.0, 760.0, 5.0),
                ("E2", 800.0, 748.0, 5.0),
                ("EMERGENCY LIGHT, REMOTE HEADS", 830.0, 748.0, 5.0),
            ] {
                texts.push((v.into(), x, y, h));
            }
            for (x, mark) in units {
                insert(d, "PDF-SYM-40", x, 100.0, "EB", [x - 3.0, 98.5], 3.0);
                // The device layer's copy of the lettering.
                texts.push(("EB".into(), x - 3.0, 98.5, 3.0));
                match mark {
                    Some((m, true)) => {
                        copy_handle = insert(d, "PDF-SYM-41", x + 6.0, 109.0, m, [x + 4.0, 107.0], 4.5);
                        texts.push((m.into(), x + 4.0, 107.0, 4.5));
                    }
                    Some((m, false)) => texts.push((m.into(), x + 9.0, 106.0, 4.5)),
                    None => {}
                }
            }
            // A downlight typed A1, and an E fixture of its own 22 units from the last unit.
            insert(d, "PDF-SYM-42", 500.0, 100.0, "A1", [506.0, 106.0], 4.5);
            own_e = insert(d, "PDF-SYM-42", 600.0, 100.0, "E", [605.0, 103.0], 4.5);
            texts.push(("A1".into(), 506.0, 106.0, 4.5));
            texts.push(("E".into(), 605.0, 103.0, 4.5));
            for (v, x, y, h) in texts {
                d.add(&Space::Model, common(), EntityKind::Text(text(&v, x, y, h))).ok();
            }
        }
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
        job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("E-1", "1", "E", "plan", 0.0) });
        let unloaded = if listed {
            let row = LegendRow { table: "FIXTURE SCHEDULE".into(), description: "WALL MOUNTED EMERGENCY LIGHT FIXTURE".into() };
            vec![(
                "E-6".to_string(),
                Legend {
                    types: ["EB".to_string()].into(),
                    rows: [("EB".to_string(), row)].into(),
                    regions: Vec::new(),
                    marks: std::collections::BTreeSet::new(),
                },
            )]
        } else {
            Vec::new()
        };
        let census = device_census(&s, &job, &[], &unloaded);
        let at = |x: f64| census.placed.iter().find(|dv| (dv.at[0] - x).abs() < 9.0 && (dv.at[1] - 100.0).abs() < 9.0);
        let tag_at = |x: f64| at(x).map(|dv| dv.tag.as_str());
        assert_eq!((tag_at(100.0), tag_at(200.0), tag_at(300.0)), (Some("E"), Some("E"), Some("E2")), "listed {listed}: {:#?}", census.placed);
        for x in [100.0, 200.0, 300.0] {
            let Some(dv) = at(x) else { panic!("no fixture at {x}") };
            assert!(dv.kind.contains("luminaire") && dv.ifc_class == "IfcLightFixture", "{dv:#?}");
            assert!(dv.notes.contains(&("symbol_label".to_string(), "EB".to_string())), "the lettering kept as an attribute: {dv:#?}");
            let basis = dv.notes.iter().find(|(k, _)| k == "symbol_label_basis").map_or("", |(_, v)| v.as_str());
            assert!(basis.contains("an attribute, not its type") && basis.contains(&format!("mark {}", dv.tag)), "{basis}");
            assert_eq!(dv.level, "1", "{dv:#?}");
        }
        if listed {
            assert!(at(100.0).is_some_and(|dv| dv.notes.iter().any(|(_, v)| v.contains("WALL MOUNTED EMERGENCY LIGHT FIXTURE"))), "{:#?}", at(100.0));
        }
        // One symbol, one fixture: the import's symbol round the first unit's E is that unit.
        assert!(!copy_handle.is_empty() && census.placed.iter().all(|dv| dv.handle != copy_handle), "{:#?}", census.placed);
        let copy_fate = census.fates.iter().rev().find(|(h, _)| cadaddy_doc::Handle(*h).hex() == copy_handle).map(|(_, f)| f);
        assert!(copy_fate.is_some_and(|f| f.status == crate::cmd::inventory::DUPLICATE), "{copy_fate:?}");
        assert_eq!(census.inner_label_copies, 1);
        assert_eq!(census.inner_labels.get("EB"), Some(&3), "{:?}", census.inner_labels);
        // The E fixture drawn apart stays its own, and the unit by it keeps its lettering.
        let own = census.placed.iter().filter(|dv| dv.handle == own_e).collect::<Vec<_>>();
        assert_eq!(own.iter().map(|dv| dv.tag.as_str()).collect::<Vec<_>>(), ["E"], "{:#?}", census.placed);
        assert_eq!(census.placed.iter().filter(|dv| dv.tag == "A1").count(), 1, "{:#?}", census.placed);
        let count = |t: &str| census.by_type.get(t).copied().unwrap_or(0);
        assert_eq!((count("E"), count("E2"), count("A1")), (3, 1, 1), "{:?}", census.by_type);
        if listed {
            // The units with no mark by them: what their lettering's row says they are.
            assert_eq!(count("EB"), 2, "{:?} {:#?}", census.by_type, census.placed);
            assert!(tag_at(400.0) == Some("EB") && tag_at(630.0) == Some("EB"), "{:#?}", census.placed);
        } else {
            // Nothing lists EB: the units with no mark by them are no fixture of a known type.
            assert_eq!(count("EB"), 0, "{:?}", census.by_type);
            assert!(census.unlisted.get("EB").is_none_or(|u| u.count == 2), "{:?}", census.unlisted.keys());
        }
    }
}

/// Q6886: the matcher alone. Lettering as tall as the plan's marks is a tag, not lettering inside
/// a drawing; a mark of the same list as the lettering (two rows of one schedule) types nothing;
/// a mark nearer an untagged symbol is that symbol's; a symbol's own tag over another drawing is
/// that fixture's; one mark types one symbol, the nearer.
#[test]
fn inner_label_marks_pick_the_mark_by_the_drawing() {
    use cadaddy_geom::Vec2;
    let h = cadaddy_doc::Handle;
    let cand = |i: u64, x: f64, lh: f64| InnerLabelSymbol {
        handle: h(i),
        label: "EB".into(),
        label_at: Vec2::new(x - 3.0, 98.5),
        label_h: lh,
        extent: [x - 8.0, 95.0, x + 8.0, 105.0],
    };
    let mark = |v: &str, x: f64, y: f64, block: Option<(u64, [f64; 4])>| PrintedMark {
        value: v.into(),
        at: Vec2::new(x, y),
        height: 4.5,
        block: block.map(|(i, e)| (h(i), e)),
    };
    let never = |_: &str, _: &str| false;
    // A mark beside the drawing types it; tall lettering is no inner lettering.
    assert_eq!(inner_label_marks(&[cand(1, 100.0, 3.0)], &[mark("E", 109.0, 106.0, None)], &[], 4.5, &never), [(0, 0)]);
    assert!(inner_label_marks(&[cand(1, 100.0, 4.5)], &[mark("E", 109.0, 106.0, None)], &[], 4.5, &never).is_empty());
    // Too far, or the same list.
    assert!(inner_label_marks(&[cand(1, 100.0, 3.0)], &[mark("E", 130.0, 106.0, None)], &[], 4.5, &never).is_empty());
    assert!(inner_label_marks(&[cand(1, 100.0, 3.0)], &[mark("E", 109.0, 106.0, None)], &[], 4.5, &|_, _| true).is_empty());
    // Nearer an untagged symbol: that one's.
    let untagged = (h(9), [109.0, 104.0, 118.0, 113.0]);
    assert!(inner_label_marks(&[cand(1, 100.0, 3.0)], &[mark("E", 109.0, 106.0, None)], &[untagged], 4.5, &never).is_empty());
    // A symbol's own tag: over the drawing it is the import's copy (taken), apart it is its own.
    let over = mark("E", 104.0, 107.0, Some((5, [102.0, 105.0, 110.0, 111.0])));
    let apart = mark("E", 109.0, 106.0, Some((6, [109.5, 101.0, 120.0, 112.0])));
    assert_eq!(inner_label_marks(&[cand(1, 100.0, 3.0)], &[over], &[], 4.5, &never), [(0, 0)]);
    assert!(inner_label_marks(&[cand(1, 100.0, 3.0)], &[apart], &[], 4.5, &never).is_empty());
    // Two units by one mark: the nearer takes it.
    let found = inner_label_marks(&[cand(1, 100.0, 3.0), cand(2, 125.0, 3.0)], &[mark("E", 115.0, 106.0, None)], &[], 4.5, &never);
    assert_eq!(found, [(1, 0)]);
    assert_eq!(rect_gap(&[0.0, 0.0, 1.0, 1.0], &[4.0, 5.0, 6.0, 6.0]), 5.0);
}

/// Q6894: a plumbing plan's pipe line labels (`FW` in a filtered water line's breaks, `GW` along a
/// grease waste line) are no fixtures, though the plumbing legend lists them (`FW  FILTERED WATER
/// PIPING`, `GW  GREASE WASTE`) and that legend's rows otherwise type plumbing fixtures. A mark the
/// legend makes a fixture (`EWF`) still is one; an electrical plan's same letters are not judged
/// by the pipe codes.
#[test]
fn a_plumbing_plans_pipe_line_labels_are_no_fixtures() {
    use cadaddy_mepfix::device_types::{Legend, LegendRow};
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "QP-1", "discipline": "P", "sheet_type": "plan", "level": "1"},
        {"number": "QP-0", "discipline": "P", "sheet_type": "schedule", "title": "PLUMBING LEGEND AND SCHEDULES"}
    ]}));
    job.sheets_loaded = true;
    let lo = s.doc().map_or(0, |d| d.handseed);
    let mut marks: Vec<(&str, f64, f64)> = (0..4).map(|i| ("FW", 100.0 + 80.0 * f64::from(i), 300.0)).collect();
    marks.extend((0..2).map(|i| ("GW", 100.0 + 80.0 * f64::from(i), 500.0)));
    marks.push(("EWF", 700.0, 700.0));
    add_sheet(&mut s, &[("PLUMBING SUPPLY PLAN", 500.0, 900.0, 8.0)], &marks);
    let hi = s.doc().map_or(0, |d| d.handseed);
    job.sheet_spans.push(SheetSpan { sheet: "QP-1".into(), lo, hi });
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 1000.0], ..region("QP-1", "1", "P", "plan", 0.0) });
    // `GW` listed in words that name no line type: its letters are a pipe system's.
    let rows: BTreeMap<String, LegendRow> = [("FW", "FILTERED WATER PIPING"), ("GW", "GREASE WASTE"), ("EWF", "ELECTRIC WATER FOUNTAIN")]
        .iter()
        .map(|(k, v)| (k.to_string(), LegendRow { table: "PLUMBING SYMBOLS LEGEND".into(), description: v.to_string() }))
        .collect();
    let legend = ("QP-0".to_string(), Legend { types: rows.keys().cloned().collect(), regions: Vec::new(), rows, ..Default::default() });
    let census = device_census(&s, &job, &[], &[legend]);
    let placed = |tag: &str| census.placed.iter().filter(|d| d.tag == tag).count();
    assert_eq!((placed("FW"), placed("GW")), (0, 0), "line labels built as devices: {:?}", census.placed);
    assert_eq!(placed("EWF"), 1, "the legend's fixture: {:?}", census.placed);
    assert_eq!(census.not_device.get(PIPE_LINE_LABEL_WHY).copied(), Some(6), "{:?}", census.not_device);
    // The predicate alone: a legend row naming a line type, or a plumbing plan's pipe code with
    // no row making it a device; never another plan's letters with no line row.
    let row = |d: &str| LegendRow { table: "PLUMBING SYMBOLS LEGEND".into(), description: d.into() };
    assert!(pipe_line_label("FW", Some(&row("FILTERED WATER PIPING")), false));
    assert!(pipe_line_label("GW", None, true));
    assert!(!pipe_line_label("GW", None, false));
    assert!(!pipe_line_label("EWF", Some(&row("ELECTRIC WATER FOUNTAIN")), true));
    assert!(!pipe_line_label("CO", Some(&row("CLEAN OUT")), true));
}
