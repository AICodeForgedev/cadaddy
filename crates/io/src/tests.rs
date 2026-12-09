use cadaddy_color::Color;
use cadaddy_doc::*;
use cadaddy_geom::{PolyVertex, Vec2, Vec3};

use crate::*;

fn sample() -> Drawing {
    let mut d = Drawing::new_imperial();
    d.layers.push(Layer { name: "Walls".into(), color: Color::Index(1), ..Layer::default() });
    let c = |l: &str| Common { layer: l.into(), ..Common::default() };
    d.add(&Space::Model, c("Walls"), EntityKind::Line(Line { a: Vec3::new(0.0, 0.0, 0.0), b: Vec3::new(10.0, 5.0, 0.0) })).unwrap();
    d.add(&Space::Model, c("0"), EntityKind::Circle(Circle { center: Vec3::new(3.0, 4.0, 0.0), radius: 2.5 })).unwrap();
    d.add(&Space::Model, c("0"), EntityKind::Arc(Arc { center: Vec3::ZERO, radius: 1.0, start: 0.5, end: 2.0 })).unwrap();
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::LwPolyline(LwPolyline {
            vertices: vec![PolyVertex::new(Vec2::ZERO), PolyVertex::with_bulge(Vec2::new(4.0, 0.0), 0.5), PolyVertex::new(Vec2::new(4.0, 3.0))],
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        }),
    )
    .unwrap();
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::Text(Text {
            insert: Vec3::new(1.0, 1.0, 0.0),
            align_pt: None,
            height: 0.25,
            value: "Hello Café".into(),
            rotation: 0.3,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        }),
    )
    .unwrap();
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::MText(MText {
            background: None,
            insert: Vec3::new(5.0, 5.0, 0.0),
            height: 0.2,
            width: 3.0,
            attach: 1,
            rotation: 0.0,
            style: "Standard".into(),
            contents: "line one\\Pline two".into(),
            line_spacing: 1.0,
            line_spacing_exact: false,
            columns: None,
        }),
    )
    .unwrap();
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::Ellipse(Ellipse {
            center: Vec3::new(8.0, 8.0, 0.0),
            major: Vec3::new(3.0, 0.0, 0.0),
            ratio: 0.5,
            start: 0.0,
            end: std::f64::consts::TAU,
        }),
    )
    .unwrap();
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::Spline(Box::new(cadaddy_geom::Spline::from_fit_points(&[
            Vec2::ZERO,
            Vec2::new(1.0, 2.0),
            Vec2::new(3.0, 1.0),
            Vec2::new(4.0, 3.0),
        ]))),
    )
    .unwrap();
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::Dimension(Box::new(Dimension {
            insertion_point: Default::default(),
            kind: DimKind::Linear { rotation: 0.0 },
            defpt: Vec3::new(0.0, -1.0, 0.0),
            text_mid: Vec3::ZERO,
            p13: Vec3::ZERO,
            p14: Vec3::new(10.0, 0.0, 0.0),
            p15: Vec3::ZERO,
            p16: Vec3::ZERO,
            text: String::new(),
            style: "Standard".into(),
            measurement: 10.0,
            text_rotation: 0.0,
            user_text_pos: false,
            block: None,
            overrides: Default::default(),
            assoc: Vec::new(),
            marks: Default::default(),
        })),
    )
    .unwrap();
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::Hatch(Box::new(Hatch {
            pattern: "ANSI31".into(),
            solid: false,
            loops: vec![HatchLoop {
                curves: Vec::new(),
                vertices: vec![PolyVertex::new(Vec2::ZERO), PolyVertex::new(Vec2::new(2.0, 0.0)), PolyVertex::new(Vec2::new(2.0, 2.0))],
                outer: true,
                sources: Vec::new(),
            }],
            scale: 1.0,
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: None,
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        })),
    )
    .unwrap();
    let mut b = Block::new("Bolt");
    b.entities.push(Entity::new(Handle(0x50), EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 0.25 })));
    d.blocks.insert("Bolt".into(), std::sync::Arc::new(b));
    d.add(
        &Space::Model,
        c("0"),
        EntityKind::Insert(Insert {
            block: "Bolt".into(),
            insert: Vec3::new(2.0, 2.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        }),
    )
    .unwrap();
    d.add(&Space::Paper("Layout1".into()), c("0"), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(1.0, 1.0, 0.0) })).unwrap();
    d
}

#[test]
fn dxf_roundtrip_preserves_entities() {
    let d = sample();
    let text = write_dxf(&d);
    let back = read_dxf(text.as_bytes()).unwrap();
    let kinds = |d: &Drawing| d.model.iter().map(|e| e.kind.type_name()).collect::<Vec<_>>();
    assert_eq!(kinds(&back), kinds(&d));
    assert_eq!(back.layer("Walls").unwrap().color, Color::Index(1));
    assert!(back.block("Bolt").is_some());
    assert_eq!(back.layout("Layout1").unwrap().entities.len(), 1);
    // Geometry survives.
    for (a, b) in d.model.iter().zip(back.model.iter()) {
        match (&a.kind, &b.kind) {
            (EntityKind::Line(x), EntityKind::Line(y)) => assert_eq!(x, y),
            (EntityKind::Circle(x), EntityKind::Circle(y)) => assert_eq!(x, y),
            (EntityKind::LwPolyline(x), EntityKind::LwPolyline(y)) => assert_eq!(x.vertices, y.vertices),
            (EntityKind::Text(x), EntityKind::Text(y)) => {
                assert_eq!(x.value, y.value);
                assert!((x.rotation - y.rotation).abs() < 1e-9);
            }
            (EntityKind::MText(x), EntityKind::MText(y)) => assert_eq!(x.contents, y.contents),
            (EntityKind::Hatch(x), EntityKind::Hatch(y)) => assert_eq!(x.loops, y.loops),
            _ => {}
        }
        assert_eq!(a.handle, b.handle);
        assert_eq!(a.common.layer, b.common.layer);
    }
    // Handles stay unique after reading.
    let mut back = back;
    let h = back.new_handle();
    assert!(back.entity(h).is_none());
}

#[test]
fn lwpolyline_elevation_roundtrips() {
    for elevation in [5.0, -2.5, 0.0] {
        let mut d = Drawing::new_metric();
        d.add(
            &Space::Model,
            Common::default(),
            EntityKind::LwPolyline(LwPolyline {
                vertices: vec![PolyVertex::new(Vec2::ZERO), PolyVertex::new(Vec2::new(10.0, 0.0)), PolyVertex::new(Vec2::new(10.0, 10.0))],
                closed: true,
                const_width: 0.0,
                elevation,
                plinegen: false,
            }),
        )
        .unwrap();
        let back = roundtrip(&d);
        let again = roundtrip(&back);
        for doc in [&back, &again] {
            let p = first(doc, |k| if let EntityKind::LwPolyline(p) = k { Some(p.clone()) } else { None });
            assert_eq!(p.elevation, elevation);
            assert_eq!(p.vertices.len(), 3);
        }
    }
}

#[test]
fn second_roundtrip_is_stable() {
    let d = sample();
    let t1 = write_dxf(&d);
    let d2 = read_dxf(t1.as_bytes()).unwrap();
    let d3 = read_dxf(write_dxf(&d2).as_bytes()).unwrap();
    assert_eq!(d2.model.len(), d3.model.len());
}

#[test]
fn layer_transparency_and_description_roundtrip() {
    // Issues #96 and #97: both are LAYER xdata (AcCmTransparency, AcAecLayerStandard).
    let layers = [("T0", 0, ""), ("T1", 1, "One"), ("T40", 40, "Existing brick walls to remain"), ("T90", 90, "Ångström – ünïcode")];
    let mut d = Drawing::new_imperial();
    for (name, transparency, description) in layers {
        d.layers.push(Layer {
            name: name.into(),
            transparency,
            description: description.into(),
            color: Color::Index(1),
            plot: false,
            ..Layer::default()
        });
    }
    let long = "é".repeat(200);
    d.layers.push(Layer { name: "Long".into(), description: long.clone(), ..Layer::default() });
    let text = write_dxf(&d);
    let back = read_dxf(text.as_bytes()).unwrap();
    for (name, transparency, description) in layers {
        let l = back.layer(name).unwrap();
        assert_eq!((l.transparency, l.description.as_str(), l.color, l.plot), (transparency, description, Color::Index(1), false), "{name}");
    }
    // An xdata string holds at most 255 bytes; the cut falls on a character boundary.
    assert_eq!(back.layer("Long").unwrap().description, long[..254]);
    // AutoCAD's encoding: the alpha with the "by alpha" flag, under registered applications.
    assert!(text.contains("AcCmTransparency\r\n1071\r\n33554585\r\n"), "40% is alpha 153");
    assert_eq!(text.matches("AcDbRegAppTableRecord\r\n  2\r\nAcCmTransparency").count(), 1);
    assert!(text.contains("AcDbRegAppTableRecord\r\n  2\r\nAcAecLayerStandard"));
    // Values that aren't "by alpha" (ByLayer, ByBlock, junk) leave the layer opaque.
    for v in [0, 0x0100_0000, -1, i64::MAX] {
        assert_eq!(crate::dxf_ext::transparency_from_dxf(v), None, "{v:#x}");
    }
    assert_eq!(crate::dxf_ext::transparency_from_dxf(0x0200_00ff), Some(0));
    assert_eq!(crate::dxf_ext::transparency_from_dxf(0x0200_0000), Some(90));
}

#[test]
fn block_definition_properties_and_constant_attdefs_roundtrip() {
    let mut d = Drawing::new_metric();
    let mut b = Block::new("Title");
    (b.description, b.units, b.explodable) = ("Drawing title block".into(), 4, false);
    let text = Text {
        insert: Vec3::ZERO,
        align_pt: None,
        height: 2.5,
        value: "ACME".into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::Left,
        valign: VAlign::Baseline,
    };
    let attdef = |tag: &str, invisible: bool, constant: bool| Attrib {
        tag: tag.into(),
        text: text.clone(),
        invisible,
        constant,
        prompt: String::new(),
        props: Default::default(),
        multiline: None,
        modes: Default::default(),
    };
    for (i, a) in [attdef("COMPANY", false, true), attdef("SECRET", true, true), attdef("SHEET", false, false)].into_iter().enumerate() {
        b.entities.push(Entity::new(Handle(0x500 + i as u64), EntityKind::AttDef(Box::new(a))));
    }
    d.blocks.insert("Title".into(), std::sync::Arc::new(b));
    d.blocks.insert("Plain".into(), std::sync::Arc::new(Block::new("Plain")));
    d.bump_handseed(Handle(0x510));
    let back = roundtrip(&d);
    let t = back.block("Title").unwrap();
    assert_eq!((t.description.as_str(), t.units, t.explodable), ("Drawing title block", 4, false));
    let flags: Vec<(String, bool, bool)> = t
        .entities
        .iter()
        .filter_map(|e| if let EntityKind::AttDef(a) = &e.kind { Some((a.tag.clone(), a.invisible, a.constant)) } else { None })
        .collect();
    assert_eq!(flags, [("COMPANY".into(), false, true), ("SECRET".into(), true, true), ("SHEET".into(), false, false)]);
    let p = back.block("Plain").unwrap();
    assert_eq!((p.description.as_str(), p.units, p.explodable), ("", 0, true));
}

#[test]
fn reads_r12_style_polyline_and_paper_flag() {
    let text = "0\nSECTION\n2\nENTITIES\n0\nPOLYLINE\n8\n0\n66\n1\n70\n1\n0\nVERTEX\n8\n0\n10\n0\n20\n0\n0\nVERTEX\n8\n0\n10\n5\n20\n0\n42\n1\n0\nVERTEX\n8\n0\n10\n5\n20\n5\n0\nSEQEND\n0\nLINE\n67\n1\n8\n0\n10\n0\n20\n0\n11\n1\n21\n1\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "a.dxf").unwrap();
    assert_eq!(d.model.len(), 1);
    match &d.model.iter().next().unwrap().kind {
        EntityKind::LwPolyline(p) => {
            assert_eq!(p.vertices.len(), 3);
            assert!(p.closed);
            assert_eq!(p.vertices[1].bulge, 1.0);
        }
        _ => panic!(),
    }
    assert_eq!(d.layouts[0].entities.len(), 1);
}

#[test]
fn entity_transparency_roundtrips_as_group_440() {
    // Issue #132: ByLayer writes nothing, ByBlock 0x01000000, a percentage its alpha | 0x02000000.
    let ts = [Transparency::ByLayer, Transparency::ByBlock, Transparency::Percent(0), Transparency::Percent(40), Transparency::Percent(90)];
    let mut d = Drawing::new_imperial();
    for (i, t) in ts.iter().enumerate() {
        let y = i as f64;
        let line = EntityKind::Line(Line { a: Vec3::new(0.0, y, 0.0), b: Vec3::new(1.0, y, 0.0) });
        d.add(&Space::Model, Common { transparency: *t, ..Common::default() }, line).unwrap();
    }
    let text = write_dxf(&d);
    assert_eq!(text.matches("\r\n440\r\n").count(), 4, "ByLayer writes no 440");
    assert!(text.contains("\r\n440\r\n16777216\r\n"), "ByBlock");
    assert!(text.contains("\r\n440\r\n33554585\r\n"), "40% is alpha 153");
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.model.iter().map(|e| e.common.transparency).collect::<Vec<_>>(), ts);
    // Values that are neither ByBlock nor "by alpha" read as ByLayer.
    let text = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n440\n-1\n10\n0\n20\n0\n11\n1\n21\n1\n0\nLINE\n8\n0\n440\n33554432\n10\n0\n20\n0\n11\n1\n21\n1\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "a.dxf").unwrap();
    assert_eq!(d.model.iter().map(|e| e.common.transparency).collect::<Vec<_>>(), [Transparency::ByLayer, Transparency::Percent(90)]);
}

/// Several SORTENTSTABLEs for one space sort it once, in the last table's order.
#[test]
fn repeated_sortents_tables_use_the_last() {
    let table =
        |a: u32, b: u32| format!("0\nSORTENTSTABLE\n5\n{:X}\n100\nAcDbSortentsTable\n330\n1F\n331\nA\n5\n{a:X}\n331\nB\n5\n{b:X}\n", 0x100 + a);
    let mut t = String::from(
        "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nBLOCK_RECORD\n0\nBLOCK_RECORD\n5\n1F\n2\n*Model_Space\n0\nENDTAB\n0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n0\nLINE\n5\nA\n330\n1F\n10\n0\n20\n0\n11\n1\n21\n1\n0\nLINE\n5\nB\n330\n1F\n10\n0\n20\n0\n11\n2\n21\n2\n0\nENDSEC\n\
         0\nSECTION\n2\nOBJECTS\n0\nDICTIONARY\n5\nC\n",
    );
    for _ in 0..1000 {
        t.push_str(&table(2, 1));
    }
    t.push_str(&table(1, 2));
    t.push_str("0\nENDSEC\n0\nEOF\n");
    let d = read(t.as_bytes(), "s.dxf").unwrap();
    assert_eq!(d.model.iter().map(|e| e.handle.0).collect::<Vec<_>>(), [0xA, 0xB]);
    let reversed = t.replacen(&table(1, 2), &table(2, 1), 1);
    let d = read(reversed.as_bytes(), "s.dxf").unwrap();
    assert_eq!(d.model.iter().map(|e| e.handle.0).collect::<Vec<_>>(), [0xB, 0xA]);
}

/// A table declaring 10 000 rows and no columns (or the reverse) is read as an empty table.
#[test]
fn table_with_an_empty_dimension_allocates_nothing() {
    for (rows, cols) in [(10_000, 0), (0, 10_000)] {
        let t = format!("0\nSECTION\n2\nENTITIES\n0\nACAD_TABLE\n100\nAcDbTable\n91\n{rows}\n92\n{cols}\n0\nENDSEC\n0\nEOF\n");
        let d = read(t.as_bytes(), "t.dxf").unwrap();
        let tables: Vec<_> = d.model.iter().filter_map(|e| if let EntityKind::Table(t) = &e.kind { Some(t) } else { None }).collect();
        assert_eq!(tables.len(), 1, "the table is read");
        for t in tables {
            assert!(t.row_heights.is_empty() && t.col_widths.is_empty() && t.cells.is_empty());
        }
    }
}

/// Many distinct layer, linetype and style names (in the tables and on entities) read in linear
/// time, with the duplicate rules kept: first LTYPE wins, last STYLE wins, layers case-insensitive.
#[test]
fn many_distinct_symbol_names_read_quickly() {
    const N: usize = 40_000;
    let mut t = String::from("0\nSECTION\n2\nTABLES\n");
    for i in 0..N {
        t.push_str(&format!("0\nLTYPE\n2\nLT{i}\n3\nfirst\n0\nSTYLE\n2\nST{i}\n40\n1\n"));
    }
    t.push_str("0\nLTYPE\n2\nlt0\n3\nsecond\n0\nSTYLE\n2\nst0\n40\n2\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    for i in 0..N {
        t.push_str(&format!("0\nLINE\n8\nL{i}\n10\n0\n20\n0\n11\n1\n21\n1\n"));
    }
    t.push_str("0\nLINE\n8\nl0\n10\n0\n20\n0\n11\n1\n21\n1\n0\nENDSEC\n0\nEOF\n");
    let started = std::time::Instant::now();
    let d = read(t.as_bytes(), "many.dxf").unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
    assert!(d.layers.len() > N && d.layers.len() < N + 3, "{}", d.layers.len());
    assert_eq!(d.linetype("LT0").map(|l| l.description.as_str()), Some("first"));
    assert_eq!(d.text_style("ST0").map(|s| s.height), Some(2.0));
}

/// Elements with many duplicate attributes are read in bounded time.
#[test]
fn svg_duplicate_attributes_are_not_rescanned() {
    let dup = " x=\"1\"".repeat(20_000);
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{}</svg>", format!("<rect{dup} width=\"1\" height=\"1\"/>").repeat(20));
    let started = std::time::Instant::now();
    let _ = read(svg.as_bytes(), "dup.svg");
    assert!(started.elapsed() < std::time::Duration::from_secs(10), "took {:?}", started.elapsed());
}

#[test]
fn hostile_dxf_does_not_panic() {
    for t in [
        "0\nSECTION\n2\nENTITIES\n0\nHATCH\n91\n999999999\n92\n2\n93\n99999\n0\nENDSEC\n0\nEOF\n",
        "0\nSECTION\n2\nENTITIES\n0\nSPLINE\n71\n99\n40\n1\n10\n0\n20\n0\n0\nENDSEC\n0\nEOF\n",
        "0\nSECTION\n2\nENTITIES\n0\nINSERT\n66\n1\n2\nX\n0\nATTRIB\n0\nENDSEC\n",
        "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nA\n0\nINSERT\n2\nA\n0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nA\n0\nENDSEC\n0\nEOF\n",
        "0\nSECTION\n2\nENTITIES\n0\nLWPOLYLINE\n42\n5\n20\n1\n0\nENDSEC\n0\nEOF\n",
    ] {
        if let Ok(d) = read(t.as_bytes(), "x.dxf") {
            let _ = cadaddy_render::build(&d, &Space::Model, &cadaddy_render::Options::default());
            let _ = d.extents(&Space::Model);
        }
    }
}

#[test]
fn svg_and_png_export() {
    let d = sample();
    let svg = String::from_utf8(write(&d, "a.svg").unwrap()).unwrap();
    assert!(svg.starts_with("<svg") && svg.contains("polyline"));
    let png = write(&d, "a.png").unwrap();
    assert_eq!(&png[1..4], b"PNG");
}

fn view_box(svg: &str) -> String {
    let i = svg.find("viewBox=\"").map(|i| i + 9).unwrap_or(0);
    svg[i..].split('"').next().unwrap_or("").to_string()
}

#[test]
fn image_export_frames_window() {
    use cadaddy_geom::Bounds2;
    let d = sample();
    let win = Bounds2::new(Vec2::new(1.0, 2.0), Vec2::new(31.0, 22.0));
    // SVG: the viewBox is exactly the window (no margin); the default still fits the extents.
    let framed = String::from_utf8(write_framed(&d, "a.svg", Some(win)).unwrap()).unwrap();
    let plain = String::from_utf8(write(&d, "a.svg").unwrap()).unwrap();
    assert_eq!(view_box(&framed), "0 0 30.000000 20.000000");
    assert_ne!(view_box(&framed), view_box(&plain));
    assert_eq!(plain, String::from_utf8(write_framed(&d, "a.svg", None).unwrap()).unwrap());
    let ext = cadaddy_render::build(&d, &Space::Model, &cadaddy_render::Options::default()).bounds;
    let m = ext.width().max(ext.height()) * 0.02;
    assert_eq!(view_box(&plain), format!("0 0 {:.6} {:.6}", ext.width() + 2.0 * m, ext.height() + 2.0 * m));
    // PNG: the window fills the 3:2 image exactly, centred.
    let v = png_view(&ext, 2400, 1600, Some(win));
    assert_eq!(v.center, Vec2::new(16.0, 12.0));
    assert!((v.scale - 80.0).abs() < 1e-9);
    assert_eq!(png_view(&ext, 2400, 1600, None), cadaddy_render::raster::View::fit(&ext, 2400, 1600, 0.05));
    let png_framed = write_framed(&d, "a.png", Some(win)).unwrap();
    assert_eq!(&png_framed[1..4], b"PNG");
    assert_ne!(png_framed, write(&d, "a.png").unwrap());
    // PDF: the window is fitted to the sheet instead of the extents.
    let pdf_framed = write_framed(&d, "a.pdf", Some(win)).unwrap();
    check_pdf(&pdf_framed);
    assert_ne!(pdf_framed, write(&d, "a.pdf").unwrap());
    // Non-image formats ignore the window.
    assert_eq!(write_framed(&d, "a.dxf", Some(win)).unwrap(), write(&d, "a.dxf").unwrap());
}

#[test]
fn hostile_export_window_is_an_error() {
    use cadaddy_geom::Bounds2;
    let d = sample();
    let raw = |x0: f64, y0: f64, x1: f64, y1: f64| Bounds2 { min: Vec2::new(x0, y0), max: Vec2::new(x1, y1) };
    let bad = [
        raw(f64::NAN, 0.0, 1.0, 1.0),
        raw(0.0, 0.0, f64::INFINITY, 1.0),
        raw(0.0, 0.0, 0.0, 1.0),                   // zero width
        raw(0.0, 0.0, 1.0, 0.0),                   // zero height
        raw(5.0, 0.0, 1.0, 1.0),                   // inverted
        raw(-1e300, -1e300, 1e300, 1e300),         // huge
        raw(1e11, 1e11, 1e11 + 1e-6, 1e11 + 1e-6), // vanishingly small next to its coordinates
        Bounds2::EMPTY,
    ];
    for w in bad {
        assert!(check_window(&w).is_err(), "{w:?}");
        for name in ["a.png", "a.svg", "a.pdf"] {
            assert!(write_framed(&d, name, Some(w)).is_err(), "{name} {w:?}");
        }
    }
    assert!(check_window(&raw(-1e6, -1e6, 1e6, 1e6)).is_ok());
    assert!(check_window(&raw(0.0, 0.0, 1e-3, 1e-3)).is_ok());
}

/// Structural sanity check of a PDF: header, object count, xref offsets pointing at `n 0 obj`.
fn check_pdf(bytes: &[u8]) -> String {
    assert!(bytes.starts_with(b"%PDF-1.4"));
    let find = |pat: &[u8]| bytes.windows(pat.len()).position(|w| w == pat);
    let rfind = |pat: &[u8]| bytes.windows(pat.len()).rposition(|w| w == pat);
    let tail = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(64)..]).to_string();
    assert!(tail.trim_end().ends_with("%%EOF"));
    let sx = rfind(b"startxref\n").unwrap();
    let after = String::from_utf8_lossy(&bytes[sx + 10..]).to_string();
    let xref_off: usize = after.lines().next().unwrap().trim().parse().unwrap();
    assert!(bytes[xref_off..].starts_with(b"xref\n"));
    let xref = String::from_utf8_lossy(&bytes[xref_off..]).to_string();
    let mut lines = xref.lines().skip(1);
    let count: usize = lines.next().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
    let objs = bytes.windows(7).filter(|w| w == b" 0 obj\n").count();
    assert_eq!(count, objs + 1, "xref size = objects + free entry");
    assert_eq!(bytes.windows(6).filter(|w| w == b"endobj").count(), objs);
    let entries: Vec<&str> = lines.take(count).collect();
    assert!(entries[0].starts_with("0000000000 65535 f"));
    for (i, e) in entries.iter().enumerate().skip(1) {
        let off: usize = e[..10].parse().unwrap();
        assert!(bytes[off..].starts_with(format!("{i} 0 obj").as_bytes()), "object {i} offset");
    }
    assert!(xref.contains(&format!("/Size {count}")));
    // The content stream's /Length matches its data.
    let sp = find(b"/Length ").unwrap();
    let after = String::from_utf8_lossy(&bytes[sp + 8..sp + 30]).to_string();
    let len: usize = after.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap();
    let start = find(b"stream\n").unwrap() + 7;
    assert!(bytes[start + len..].starts_with(b"\nendstream"));
    let compressed = find(b"/FlateDecode").is_some();
    let data = &bytes[start..start + len];
    if compressed {
        String::from_utf8(miniz_oxide::inflate::decompress_to_vec_zlib(data).unwrap()).unwrap()
    } else {
        String::from_utf8(data.to_vec()).unwrap()
    }
}

fn media_box(bytes: &[u8]) -> (f64, f64) {
    let text = String::from_utf8_lossy(bytes).to_string();
    let i = text.find("/MediaBox [0 0 ").unwrap() + 15;
    let v: Vec<f64> = text[i..].split(']').next().unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();
    (v[0], v[1])
}

#[test]
fn pdf_model_fitted_to_sheet() {
    let d = sample();
    let bytes = plot(&d, &Space::Model, &serde_json::json!({"paper": "A4", "landscape": true})).unwrap();
    let content = check_pdf(&bytes);
    let (w, h) = media_box(&bytes);
    assert!((w - 841.89).abs() < 0.01 && (h - 595.276).abs() < 0.01, "A4 landscape in points: {w} x {h}");
    assert!(content.contains(" m\n") && content.contains(" l\n") && content.contains("S\n"));
    // Walls layer is red; colour 7 prints black.
    assert!(content.contains("1 0 0 RG"));
    assert!(content.contains("0 0 0 RG"));
    // Uncompressed output is plain text and also valid.
    let raw = plot(&d, &Space::Model, &serde_json::json!({"paper": "Letter", "compress": false, "landscape": false})).unwrap();
    let c2 = check_pdf(&raw);
    assert!(!String::from_utf8_lossy(&raw).contains("FlateDecode"));
    assert_eq!(media_box(&raw), (612.0, 792.0));
    assert!(c2.contains("re W n"));
    // write() picks PDF by extension.
    assert!(write(&d, "x.pdf").unwrap().starts_with(b"%PDF"));
}

#[test]
fn pdf_layout_one_to_one_with_viewport() {
    let mut d = sample();
    let paper = Space::Paper("Layout1".into());
    d.layouts[0].page.lineweights = true;
    d.add(
        &paper,
        Common::default(),
        EntityKind::Viewport(Box::new(Viewport {
            center: Vec3::new(5.0, 4.0, 0.0),
            width: 8.0,
            height: 6.0,
            view_center: Vec2::new(5.0, 2.5),
            view_height: 12.0,
            id: 2,
            locked: false,
            frozen_layers: Vec::new(),
            layer_colors: Vec::new(),
            layer_linetypes: Vec::new(),
            layer_lineweights: Vec::new(),
            clip: None,
            on: true,
            twist: 0.0,
            anno_scale: None,
        })),
    )
    .unwrap();
    let bytes = plot(&d, &paper, &serde_json::json!({})).unwrap();
    let content = check_pdf(&bytes);
    // ANSI A landscape (inches → points).
    assert_eq!(media_box(&bytes), (792.0, 612.0));
    // Viewport border at 1:1: x from 1in to 9in = 72pt..648pt.
    assert!(content.contains("72 72 m") || content.contains("72 72 l"), "{content}");
    // Lineweights on: default 0.25 mm = 0.709 pt.
    assert!(content.contains("0.709 w"));
    let off = plot(&d, &paper, &serde_json::json!({"lineweights": false})).unwrap();
    assert!(check_pdf(&off).contains("0 w"));
    assert!(plot(&d, &Space::Paper("Nope".into()), &serde_json::json!({})).is_err());
    assert!(plot(&d, &paper, &serde_json::json!({"paper": "Z9"})).is_err());
}

#[test]
fn pdf_hostile_options_and_empty() {
    let d = Drawing::new_metric();
    let bytes = plot(&d, &Space::Model, &serde_json::json!({})).unwrap();
    check_pdf(&bytes);
    let (w, h) = media_box(&bytes);
    assert!((w - 841.89).abs() < 0.01 && (h - 595.276).abs() < 0.01, "metric default is A4 landscape");
    let s = sample();
    for o in [
        serde_json::json!({"width": 1e308, "height": -5}),
        serde_json::json!({"width": 1e308, "height": 1e308, "scale": 1e308, "fit": false}),
        serde_json::json!({"scale": -1, "fit": false, "title": "a(b)\\c\u{e9}"}),
        serde_json::json!(null),
        serde_json::json!([1, 2]),
    ] {
        check_pdf(&plot(&s, &Space::Model, &o).unwrap());
    }
}

#[test]
fn dxf_roundtrips_page_setup() {
    let mut d = sample();
    let a3 = cadaddy_render::paper_size("A3").unwrap();
    {
        let p = &mut d.layouts[0].page;
        p.paper = a3.name.into();
        p.width_mm = a3.width_mm;
        p.height_mm = a3.height_mm;
        p.landscape = false;
        p.margins_mm = [5.0, 6.0, 7.0, 8.0];
    }
    let back = read_dxf(write_dxf(&d).as_bytes()).unwrap();
    let p = &back.layout("Layout1").unwrap().page;
    assert_eq!((p.width_mm, p.height_mm, p.landscape), (297.0, 420.0, false));
    assert_eq!(p.margins_mm, [5.0, 6.0, 7.0, 8.0]);
    assert_eq!(p.paper, a3.name);
}

// ---------------------------------------------------------------------------------------------
// Round trips of styles, overrides, associativity, constraints and tables.

fn dim(kind: DimKind, p13: Vec3, p14: Vec3) -> Dimension {
    Dimension {
        insertion_point: Default::default(),
        kind,
        defpt: Vec3::new(p13.x, p13.y - 2.0, 0.0),
        text_mid: Vec3::ZERO,
        p13,
        p14,
        p15: Vec3::ZERO,
        p16: Vec3::ZERO,
        text: String::new(),
        style: "Standard".into(),
        measurement: 0.0,
        text_rotation: 0.0,
        user_text_pos: false,
        block: None,
        overrides: Default::default(),
        assoc: Vec::new(),
        marks: Default::default(),
    }
}

fn first<T>(d: &Drawing, f: impl Fn(&EntityKind) -> Option<T>) -> T {
    d.model.iter().find_map(|e| f(&e.kind)).expect("entity")
}

fn roundtrip(d: &Drawing) -> Drawing {
    read_dxf(write_dxf(d).as_bytes()).unwrap()
}

#[test]
fn viewport_frozen_layers_roundtrip() {
    let mut d = sample();
    let paper = Space::Paper("Layout1".into());
    let vp = |id: u32, frozen: Vec<String>| {
        EntityKind::Viewport(Box::new(Viewport {
            center: Vec3::new(5.0, 4.0, 0.0),
            width: 8.0,
            height: 6.0,
            view_center: Vec2::new(5.0, 2.5),
            view_height: 12.0,
            id,
            locked: true,
            frozen_layers: frozen,
            layer_colors: Vec::new(),
            layer_linetypes: Vec::new(),
            layer_lineweights: Vec::new(),
            clip: None,
            on: true,
            twist: 0.0,
            anno_scale: None,
        }))
    };
    d.add(&paper, Common::default(), vp(2, vec!["Walls".into(), "A B".into()])).unwrap();
    d.add(&paper, Common::default(), vp(3, Vec::new())).unwrap();
    let back = roundtrip(&d);
    let frozen: Vec<(u32, Vec<String>)> = back
        .layouts
        .iter()
        .flat_map(|l| l.entities.iter())
        .filter_map(|e| match &e.kind {
            EntityKind::Viewport(v) => Some((v.id, v.frozen_layers.clone())),
            _ => None,
        })
        .collect();
    assert!(frozen.contains(&(2, vec!["Walls".to_string(), "A B".to_string()])), "{frozen:?}");
    assert!(frozen.contains(&(3, Vec::new())), "{frozen:?}");
}

#[test]
fn viewport_layer_linetypes_and_lineweights_roundtrip() {
    let mut d = sample();
    let paper = Space::Paper("Layout1".into());
    let mk = |id: u32, lt: Vec<(String, String)>, lw: Vec<(String, Lineweight)>| {
        EntityKind::Viewport(Box::new(Viewport {
            center: Vec3::new(5.0, 4.0, 0.0),
            width: 8.0,
            height: 6.0,
            view_center: Vec2::new(5.0, 2.5),
            view_height: 12.0,
            id,
            locked: false,
            frozen_layers: Vec::new(),
            layer_colors: Vec::new(),
            layer_linetypes: lt,
            layer_lineweights: lw,
            clip: None,
            on: true,
            twist: 0.0,
            anno_scale: None,
        }))
    };
    let lt = vec![("Walls".to_string(), "DASHED".to_string()), ("A B".to_string(), "Center Line".to_string())];
    let lw = vec![("A B".to_string(), Lineweight::Mm100(50)), ("Walls".to_string(), Lineweight::Mm100(0))];
    d.add(&paper, Common::default(), mk(2, lt.clone(), lw.clone())).unwrap();
    d.add(&paper, Common::default(), mk(3, Vec::new(), Vec::new())).unwrap();
    let back = roundtrip(&d);
    let found: Vec<(u32, Vec<(String, String)>, Vec<(String, Lineweight)>)> = back
        .layouts
        .iter()
        .flat_map(|l| l.entities.iter())
        .filter_map(|e| match &e.kind {
            EntityKind::Viewport(v) => Some((v.id, v.layer_linetypes.clone(), v.layer_lineweights.clone())),
            _ => None,
        })
        .collect();
    assert!(found.contains(&(2, lt, lw)), "{found:?}");
    assert!(found.contains(&(3, Vec::new(), Vec::new())), "{found:?}");
}

/// Group 69 is a 16-bit code: a VIEWPORT id outside 1..=32767 reads as unknown (0), never truncated
/// into a real id (4294967297 would become a second id 1, a second sheet; -1 a huge id).
#[test]
fn viewport_ids_out_of_range_read_as_unknown() {
    let mut d = sample();
    let paper = Space::Paper("Layout1".into());
    let vp = |id: u32| {
        EntityKind::Viewport(Box::new(Viewport {
            center: Vec3::new(5.0, 4.0, 0.0),
            width: 8.0,
            height: 6.0,
            view_center: Vec2::new(5.0, 2.5),
            view_height: 12.0,
            id,
            locked: false,
            frozen_layers: Vec::new(),
            layer_colors: Vec::new(),
            layer_linetypes: Vec::new(),
            layer_lineweights: Vec::new(),
            clip: None,
            on: true,
            twist: 0.0,
            anno_scale: None,
        }))
    };
    d.add(&paper, Common::default(), vp(2)).unwrap();
    let text = write_dxf(&d);
    for (bad, want) in [("4294967297", 0), ("65537", 0), ("32768", 0), ("-1", 0), ("32767", 32767)] {
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        for i in (0..lines.len() - 1).step_by(2) {
            if lines[i].trim() == "69" && lines[i + 1].trim() == "2" {
                lines[i + 1] = bad.into();
            }
        }
        let back = read_dxf(lines.join("\n").as_bytes()).unwrap();
        let ids: Vec<u32> = back
            .layouts
            .iter()
            .flat_map(|l| l.entities.iter())
            .filter_map(|e| match &e.kind {
                EntityKind::Viewport(v) if (v.width - 8.0).abs() < 1e-9 => Some(v.id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, [want], "69 = {bad}");
    }
}

/// `d` as an R2018 DXF (frozen viewport layers in group 331).
fn dxf_2018(d: &Drawing) -> String {
    let opts = SaveOptions { version: Some(Version::R2018), binary: false };
    String::from_utf8(write_with(d, "t.dxf", &opts).unwrap()).unwrap()
}

/// A layout with viewport 2 frozen on `Walls` and `A B` (both real layers), and its written DXF as
/// (code, value) pairs.
fn frozen_vp_dxf() -> (Drawing, Vec<(String, String)>) {
    let mut d = sample();
    d.layers.push(Layer { name: "A B".into(), ..Layer::default() });
    let paper = Space::Paper("Layout1".into());
    let vp = EntityKind::Viewport(Box::new(Viewport {
        center: Vec3::new(5.0, 4.0, 0.0),
        width: 8.0,
        height: 6.0,
        view_center: Vec2::new(5.0, 2.5),
        view_height: 12.0,
        id: 2,
        locked: false,
        frozen_layers: vec!["Walls".into(), "A B".into()],
        layer_colors: Vec::new(),
        layer_linetypes: Vec::new(),
        layer_lineweights: Vec::new(),
        clip: None,
        on: true,
        twist: 0.0,
        anno_scale: None,
    }));
    d.add(&paper, Common::default(), vp).unwrap();
    let text = dxf_2018(&d);
    (d, pairs(&text))
}

/// The (code, value) pairs of DXF text.
fn pairs(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    lines.chunks(2).map(|c| (c[0].trim().to_string(), c.get(1).copied().unwrap_or("").to_string())).collect()
}

/// The pair range of the VIEWPORT record whose group 69 is `id`.
fn vp_record(p: &[(String, String)], id: &str) -> std::ops::Range<usize> {
    let starts: Vec<usize> = (0..p.len()).filter(|&i| p[i].0 == "0").collect();
    for w in starts.windows(2) {
        let r = w[0]..w[1];
        if p[w[0]].1 == "VIEWPORT" && p[r.clone()].iter().any(|(c, v)| c == "69" && v.trim() == id) {
            return r;
        }
    }
    panic!("no VIEWPORT {id}");
}

fn layer_handle(p: &[(String, String)], name: &str) -> String {
    let starts: Vec<usize> = (0..p.len()).filter(|&i| p[i].0 == "0").collect();
    for w in starts.windows(2) {
        let rec = &p[w[0]..w[1]];
        if rec[0].1 == "LAYER" && rec.iter().any(|(c, v)| c == "2" && v == name) {
            return rec.iter().find(|(c, _)| c == "5").unwrap().1.clone();
        }
    }
    panic!("no LAYER {name}");
}

fn viewport_frozen(d: &Drawing, id: u32) -> Vec<String> {
    d.layouts
        .iter()
        .flat_map(|l| l.entities.iter())
        .find_map(|e| match &e.kind {
            EntityKind::Viewport(v) if v.id == id => Some(v.frozen_layers.clone()),
            _ => None,
        })
        .expect("viewport")
}

fn join(p: &[(String, String)]) -> String {
    p.iter()
        .map(|(c, v)| {
            format!(
                "{c}
{v}
"
            )
        })
        .collect()
}

/// The group 331 values of viewport 2's record.
fn frozen_331(p: &[(String, String)]) -> Vec<String> {
    p[vp_record(p, "2")].iter().filter(|(c, _)| c == "331").map(|(_, v)| v.trim().to_string()).collect()
}

#[test]
fn viewport_frozen_layers_written_as_331_handles() {
    // Real layers go out as handles only, before group 90.
    let (_, p) = frozen_vp_dxf();
    assert_eq!(frozen_331(&p), [layer_handle(&p, "Walls"), layer_handle(&p, "A B")]);
    let rec = &p[vp_record(&p, "2")];
    assert!(!rec.iter().any(|(c, v)| c == "1000" && v == "VPFROZEN"), "no xdata for layers with a handle");
    assert!(rec.iter().position(|(c, _)| c == "331") < rec.iter().position(|(c, _)| c == "90"));
    // An R2000 DXF holds them in group 341, as the DXF 2000 Reference has them.
    let (d, _) = frozen_vp_dxf();
    let p = pairs(&write_dxf(&d));
    let h341: Vec<String> = p[vp_record(&p, "2")].iter().filter(|(c, _)| c == "341").map(|(_, v)| v.clone()).collect();
    assert_eq!(h341, [layer_handle(&p, "Walls"), layer_handle(&p, "A B")]);
    assert!(frozen_331(&p).is_empty());
}

#[test]
fn viewport_frozen_layers_read_from_331_or_341_once_each() {
    let (_, p) = frozen_vp_dxf();
    let r = vp_record(&p, "2");
    // 341 instead of 331, then Walls again in 331 and a handle that names no layer.
    let mut q = p.clone();
    for t in &mut q[r.clone()] {
        if t.0 == "331" {
            t.0 = "341".into();
        }
    }
    q.splice(r.end..r.end, [("331".into(), "FFFFF".into()), ("331".into(), layer_handle(&p, "Walls"))]);
    // A 331 inside another application's `102 {…}` group isn't a frozen layer.
    let app = [("102".into(), "{ACAD_OTHER".into()), ("331".into(), layer_handle(&p, "0")), ("102".into(), "}".into())];
    q.splice(r.start + 2..r.start + 2, app);
    let back = read_dxf(join(&q).as_bytes()).unwrap();
    assert_eq!(viewport_frozen(&back, 2), ["Walls", "A B"]);
}

#[test]
fn viewport_freeze_edited_in_autocad_is_read_as_edited() {
    // Every layer thawed in AutoCAD (no 331 left) stays thawed; a layer it froze instead is read.
    let (_, p) = frozen_vp_dxf();
    let r = vp_record(&p, "2");
    let thawed: Vec<(String, String)> = p.iter().enumerate().filter(|(i, (c, _))| !(r.contains(i) && c == "331")).map(|(_, t)| t.clone()).collect();
    assert!(viewport_frozen(&read_dxf(join(&thawed).as_bytes()).unwrap(), 2).is_empty());
    let mut zero = p.clone();
    for t in &mut zero[r] {
        if t.0 == "331" {
            t.1 = layer_handle(&p, "0");
        }
    }
    assert_eq!(viewport_frozen(&read_dxf(join(&zero).as_bytes()).unwrap(), 2), ["0"]);
}

#[test]
fn viewport_frozen_layers_survive_dwg() {
    let (d, _) = frozen_vp_dxf();
    let dwg = write(&d, "t.dwg").unwrap();
    let back = read(&dwg, "t.dwg").unwrap();
    assert_eq!(viewport_frozen(&back, 2), vec!["Walls".to_string(), "A B".to_string()]);
    // The DWG holds them in group 331, what AutoCAD reads.
    let p = pairs(&String::from_utf8(cadaddy_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap());
    assert_eq!(frozen_331(&p), [layer_handle(&p, "Walls"), layer_handle(&p, "A B")]);
}

#[test]
fn viewport_layer_colors_roundtrip() {
    let mut d = sample();
    let paper = Space::Paper("Layout1".into());
    let vp = |id: u32, frozen: Vec<String>, colors: Vec<(String, Color)>| {
        EntityKind::Viewport(Box::new(Viewport {
            center: Vec3::new(5.0, 4.0, 0.0),
            width: 8.0,
            height: 6.0,
            view_center: Vec2::new(5.0, 2.5),
            view_height: 12.0,
            id,
            locked: false,
            frozen_layers: frozen,
            layer_colors: colors,
            layer_linetypes: Vec::new(),
            layer_lineweights: Vec::new(),
            clip: None,
            on: true,
            twist: 0.0,
            anno_scale: None,
        }))
    };
    let colors = vec![("Walls".to_string(), Color::Index(5)), ("A B".to_string(), Color::True(cadaddy_color::Rgb(255, 128, 0)))];
    d.add(&paper, Common::default(), vp(2, Vec::new(), colors.clone())).unwrap();
    d.add(&paper, Common::default(), vp(3, Vec::new(), Vec::new())).unwrap();
    // Frozen layers and colour overrides share one CADaddy xdata group.
    d.add(&paper, Common::default(), vp(4, vec!["Walls".into()], colors.clone())).unwrap();
    let back = roundtrip(&d);
    let found: Vec<(u32, Vec<String>, Vec<(String, Color)>)> = back
        .layouts
        .iter()
        .flat_map(|l| l.entities.iter())
        .filter_map(|e| match &e.kind {
            EntityKind::Viewport(v) => Some((v.id, v.frozen_layers.clone(), v.layer_colors.clone())),
            _ => None,
        })
        .collect();
    assert!(found.contains(&(2, Vec::new(), colors.clone())), "{found:?}");
    assert!(found.contains(&(3, Vec::new(), Vec::new())), "{found:?}");
    assert!(found.contains(&(4, vec!["Walls".to_string()], colors)), "{found:?}");
}

fn full_dim_style() -> DimStyle {
    DimStyle {
        name: "Mech".into(),
        scale: 2.5,
        arrow_size: 0.25,
        ext_offset: 0.1,
        ext_extend: 0.2,
        text_height: 0.3,
        text_gap: 0.05,
        decimals: 3,
        angular_decimals: 2,
        linear_factor: 0.5,
        text_above: 1,
        text_inside_horizontal: false,
        text_outside_horizontal: false,
        arrow_block: "_ArchTick".into(),
        tick_size: 0.15,
        dim_line_color: Color::Index(1),
        ext_line_color: Color::ByLayer,
        text_color: Color::Index(5),
        text_style: "Romans".into(),
        post: "<> mm".into(),
        center_mark: -0.1,
        zero_suppression: 12,
        linear_unit: 4,
        tolerance: true,
        tol_plus: 0.02,
        tol_minus: 0.01,
        baseline_spacing: 0.5,
        annotative: true,
        arrow_block1: "_DOT".into(),
        arrow_block2: "_Open".into(),
        dim_line_extend: 0.125,
        text_just: 2,
        round: 0.25,
        decimal_separator: ",".into(),
        fraction_format: 1,
        limits: true,
        tol_decimals: 2,
        tol_scale: 0.75,
        tol_zero_suppression: 8,
        alt: true,
        alt_factor: 0.03937,
        alt_decimals: 3,
        alt_post: "[<>]".into(),
        alt_round: 0.005,
        alt_unit: 6,
        alt_zero_suppression: 4,
        angular_unit: 1,
        suppress_ext1: true,
        suppress_ext2: true,
        ..DimStyle::default()
    }
}

#[test]
fn dimstyle_roundtrips_every_field() {
    let mut d = Drawing::new_imperial();
    d.text_styles.push(TextStyle { name: "Romans".into(), font: "romans.shx".into(), ..TextStyle::default() });
    d.dim_styles.push(full_dim_style());
    let text = write_dxf(&d);
    // Arrowheads are blocks referenced by handle (342/343/344) with DIMSAH set.
    assert!(text.contains("_ArchTick") && text.contains("_DOT") && text.contains("_Open"));
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.dim_style("Mech").unwrap(), &full_dim_style());
    assert_eq!(back.dim_style("Standard").unwrap(), &DimStyle::default());
    // Generated arrowhead blocks are not imported as user blocks, so they never pile up.
    assert!(back.blocks.keys().all(|k| !k.starts_with('_')), "{:?}", back.blocks.keys().collect::<Vec<_>>());
    let again = roundtrip(&back);
    assert_eq!(again.dim_styles, back.dim_styles);
    assert_eq!(write_dxf(&again).matches("AcDbBlockBegin").count(), write_dxf(&back).matches("AcDbBlockBegin").count());
}

#[test]
fn user_block_arrowheads_are_referenced_not_regenerated() {
    let mut d = Drawing::new_imperial();
    let mut b = Block::new("MyArrow");
    b.entities.push(Entity::new(Handle(0x60), EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 0.5 })));
    d.blocks.insert("MyArrow".into(), std::sync::Arc::new(b));
    d.dim_styles.push(DimStyle { name: "U".into(), arrow_block: "MyArrow".into(), ..DimStyle::default() });
    let back = roundtrip(&d);
    assert_eq!(back.dim_style("U").unwrap().arrow_block, "MyArrow");
    assert!(back.block("MyArrow").is_some());
    assert_eq!(back.blocks.len(), d.blocks.len());
}

#[test]
fn dimension_overrides_roundtrip_as_dstyle_xdata() {
    let mut d = Drawing::new_imperial();
    d.text_styles.push(TextStyle { name: "Romans".into(), font: "romans.shx".into(), ..TextStyle::default() });
    let mut dm = dim(DimKind::Linear { rotation: 0.0 }, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
    let raw = serde_json::json!({
        "arrowSize": 0.5,
        "dimLineColor": 3,
        "textStyle": "Romans",
        "arrowBlock1": "_Dot",
        "arrowBlock": "",
        "decimalSeparator": ",",
        "suppressExt1": true,
        "post": "<> mm",
        "decimals": 2,
        "textJust": 1,
        "altFactor": 25.4,
    });
    dm.overrides = raw.as_object().unwrap().clone();
    d.add(&Space::Model, Common::default(), EntityKind::Dimension(Box::new(dm.clone()))).unwrap();
    let text = write_dxf(&d);
    assert!(text.contains("DSTYLE"));
    let back = read_dxf(text.as_bytes()).unwrap();
    let got = first(&back, |k| if let EntityKind::Dimension(x) = k { Some(x.clone()) } else { None });
    // Values come back canonical (colours as colour objects); the effective style is identical.
    assert_eq!(got.overrides.len(), dm.overrides.len(), "{:?}", got.overrides);
    let base = DimStyle::default();
    assert_eq!(base.with_overrides(&got.overrides), base.with_overrides(&dm.overrides));
    assert_eq!(got.overrides.get("dimLineColor"), Some(&serde_json::to_value(Color::Index(3)).unwrap()));
    // Canonical values round-trip exactly.
    let again = first(&roundtrip(&back), |k| if let EntityKind::Dimension(x) = k { Some(x.clone()) } else { None });
    assert_eq!(again.overrides, got.overrides);
}

/// A drawing with `n` lines, circles and polylines on a grid (issue #57's tests).
fn many_entities(n: usize) -> Drawing {
    many_entities_on(n, &Common::default())
}

/// [`many_entities`], each with `common` (its layer, say).
fn many_entities_on(n: usize, common: &Common) -> Drawing {
    let mut d = Drawing::new_imperial();
    d.ensure_layer(&common.layer);
    for i in 0..n {
        let (x, y) = ((i % 300) as f64 * 10.0, (i / 300) as f64 * 10.0);
        let kind = match i % 3 {
            0 => EntityKind::Line(Line { a: Vec3::new(x, y, 0.0), b: Vec3::new(x + 4.0, y + (i % 7) as f64, 0.0) }),
            1 => EntityKind::Circle(Circle { center: Vec3::new(x, y, 0.0), radius: 1.0 + (i % 5) as f64 }),
            _ => EntityKind::LwPolyline(LwPolyline {
                vertices: (0..8).map(|k| PolyVertex::new(Vec2::new(x + f64::from(k), y + (k % 3) as f64))).collect(),
                closed: false,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }),
        };
        d.add(&Space::Model, common.clone(), kind).unwrap();
    }
    d
}

/// An AutoCAD 2010 (AC1024) DWG of `n` entities, made through the DWG bridge.
#[cfg(not(target_arch = "wasm32"))]
fn ac1024_dwg(n: usize) -> Vec<u8> {
    let dxf = write_dxf(&many_entities(n)).replacen("AC1015", "AC1024", 1);
    let dwg = cadaddy_dwg::dxf_to_dwg(dxf.as_bytes()).unwrap();
    assert_eq!(cadaddy_dwg::version(&dwg).as_deref(), Some("AC1024"));
    dwg
}

/// Issue #57: an AutoCAD 2010 DWG with tens of thousands of entities opens completely, and its
/// DXF rendition stays far inside the limits (about 6 bytes of DXF and 0.4 group codes per DWG
/// byte), so a 10 MB file is nowhere near them.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn ac1024_dwg_with_many_entities_opens() {
    let n = 30_000;
    let dwg = ac1024_dwg(n);
    let dxf = cadaddy_dwg::dwg_to_dxf(&dwg).unwrap();
    let tags = cadaddy_dxf::parse(&dxf).unwrap().len();
    assert!(dxf.len() < dwg.len() * 20, "DXF {} bytes from {} DWG bytes", dxf.len(), dwg.len());
    assert!(tags < dwg.len(), "{tags} group codes from {} DWG bytes", dwg.len());
    let d = read(&dwg, "big.dwg").unwrap();
    assert_eq!(d.entity_count(), n);
}

/// Issue #57: oversized input is rejected early, with a message naming the limit, never a panic.
/// A conversion that runs away (a damaged or misread DWG can make the reader produce a drawing
/// thousands of times larger than the file) stops at the DXF size limit instead of filling memory
/// and failing later with "file too large"; the DWG size is checked before reading; the DXF
/// group-code count before parsing.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn oversized_dwg_and_dxf_are_rejected_early() {
    let dwg = ac1024_dwg(3000);
    let full = cadaddy_dwg::dwg_to_dxf(&dwg).unwrap().len();
    assert!(full > 400_000, "{full}");
    let limits = cadaddy_dwg::Limits { max_dxf_bytes: 300_000, ..cadaddy_dwg::Limits::DEFAULT };
    let e = cadaddy_dwg::dwg_to_dxf_with(&dwg, limits).unwrap_err();
    assert!(e.starts_with("DWG: converting this 0."), "{e}");
    assert!(e.contains("MB file produced more than 0.3 MB of drawing data (the limit)"), "{e}");

    let limits = cadaddy_dwg::Limits { max_dwg_bytes: 100_000, ..cadaddy_dwg::Limits::DEFAULT };
    let e = cadaddy_dwg::dwg_to_dxf_with(&dwg, limits).unwrap_err();
    assert!(e.starts_with("DWG: the file is 0.") && e.ends_with("MB, larger than the 0.1 MB CADaddy opens"), "{e}");

    // Lines that aren't even group codes: the size is reported before anything is parsed.
    let text = "not a group code\nx\n".repeat(60);
    let e = cadaddy_dxf::parse_with_limit(text.as_bytes(), 50).unwrap_err();
    assert_eq!(e.to_string(), "drawing too large: 60 DXF group codes, more than the 50 CADaddy reads (set CADADDY_MAX_DXF_TAGS to read more)");
}

/// Issue #800: one unreadable object record doesn't fail the whole DWG. The reader skips it, the
/// rest opens, and the drawing's read notes say how many records were left out and of which
/// types, so a partial read never passes for a complete one. A complete read has no notes.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn damaged_dwg_opens_partially_and_says_what_it_left_out() {
    let mut dxf = String::from("0\nSECTION\n2\nENTITIES\n");
    for i in 0..200 {
        dxf += &format!("0\nLINE\n8\n0\n10\n{i}\n20\n0\n11\n{i}\n21\n10\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    let d = read(dxf.as_bytes(), "lines.dxf").unwrap();
    let dwg = crate::write_with(&d, "lines.dwg", &crate::SaveOptions { version: Some(crate::Version::R2000), binary: false }).unwrap();
    let whole = read(&dwg, "lines.dwg").unwrap();
    assert_eq!((whole.entity_count(), whole.read_notes.len()), (200, 0));

    // Damage a few bytes at a time across the objects area: every damaged copy that still reads
    // as a DWG either reads whole or notes what it left out.
    let mut partial = 0;
    for at in (dwg.len() / 4..dwg.len() * 3 / 5).step_by(97) {
        let mut b = dwg.clone();
        b[at..at + 6].iter_mut().for_each(|x| *x ^= 0xA5);
        let Ok(d) = read(&b, "damaged.dwg") else { continue };
        if d.entity_count() < 200 {
            assert!(!d.read_notes.is_empty(), "{} lines read, no note", d.entity_count());
        }
        // A line the damage threw beyond ±1e12 is dropped by the DXF reader, with its own note.
        if let [note] = d.read_notes.iter().filter(|n| !n.contains("beyond \u{b1}1e12")).collect::<Vec<_>>().as_slice() {
            assert!(note.starts_with("DWG: ") && note.contains(" couldn't be read and "), "{note}");
            assert!(note.ends_with("saving over the original file would lose it") || note.ends_with("would lose them"), "{note}");
            partial += 1;
        }
    }
    assert!(partial > 0, "no damaged copy read partially");
}

/// A dimension's standard DIMASSOC objects carry the same associations as CADaddy's xdata, so
/// a file from another writer (xdata stripped) still follows its geometry; since #1651 a radial
/// dimension's circle comes back as a `Center` link and its rim point as `OnCircle`.
#[test]
fn dimension_associativity_roundtrips() {
    let mut d = Drawing::new_imperial();
    let c = Common::default;
    let l1 = d.add(&Space::Model, c(), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(0.0, 5.0, 0.0) })).unwrap();
    let l2 = d.add(&Space::Model, c(), EntityKind::Line(Line { a: Vec3::new(10.0, 0.0, 0.0), b: Vec3::new(10.0, 5.0, 0.0) })).unwrap();
    let ci = d.add(&Space::Model, c(), EntityKind::Circle(Circle { center: Vec3::new(20.0, 0.0, 0.0), radius: 2.0 })).unwrap();
    let pl = d
        .add(
            &Space::Model,
            c(),
            EntityKind::LwPolyline(LwPolyline {
                vertices: vec![PolyVertex::new(Vec2::new(30.0, 0.0)), PolyVertex::new(Vec2::new(32.0, 0.0)), PolyVertex::new(Vec2::new(32.0, 3.0))],
                closed: false,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }),
        )
        .unwrap();
    let mut lin = dim(DimKind::Linear { rotation: 0.0 }, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
    lin.assoc = vec![
        DimAssoc { point: "p13".into(), handle: l1, snap: AssocSnap::Start },
        DimAssoc { point: "p14".into(), handle: l2, snap: AssocSnap::Start },
    ];
    let mut ali = dim(DimKind::Aligned, Vec3::new(22.0, 0.0, 0.0), Vec3::new(32.0, 3.0, 0.0));
    ali.assoc = vec![
        DimAssoc { point: "p13".into(), handle: ci, snap: AssocSnap::OnCircle { angle: 0.0 } },
        DimAssoc { point: "p14".into(), handle: pl, snap: AssocSnap::Vertex { index: 2 } },
        DimAssoc { point: "defpt".into(), handle: l1, snap: AssocSnap::Intersection { other: l2 } },
    ];
    let mut rad = dim(DimKind::Radius, Vec3::new(20.0, 0.0, 0.0), Vec3::ZERO);
    rad.assoc = vec![DimAssoc { point: "defpt".into(), handle: ci, snap: AssocSnap::Center }];
    let hl = d.add(&Space::Model, c(), EntityKind::Dimension(Box::new(lin.clone()))).unwrap();
    let ha = d.add(&Space::Model, c(), EntityKind::Dimension(Box::new(ali.clone()))).unwrap();
    let hr = d.add(&Space::Model, c(), EntityKind::Dimension(Box::new(rad.clone()))).unwrap();
    let text = write_dxf(&d);
    assert!(text.contains("DIMASSOC") && text.contains("ACAD_DIMASSOC") && text.contains("AcDbOsnapPointRef"));
    let back = read_dxf(text.as_bytes()).unwrap();
    let assoc_of = |d: &Drawing, h: Handle| match &d.entity(h).unwrap().kind {
        EntityKind::Dimension(x) => x.assoc.clone(),
        _ => panic!(),
    };
    assert_eq!(assoc_of(&back, hl), lin.assoc);
    assert_eq!(assoc_of(&back, ha), ali.assoc);
    assert_eq!(assoc_of(&back, hr), rad.assoc);
    // Entities owning reactors still land in model space.
    assert_eq!(back.model.len(), d.model.len());
    assert!(back.layouts.iter().all(|l| l.entities.is_empty()));

    // Without CADaddy's xdata (a file from another writer), the standard DIMASSOC objects
    // still give the extension-line links.
    let tags = cadaddy_dxf::parse(text.as_bytes()).unwrap();
    let mut stripped = Vec::new();
    let mut skipping = false;
    for t in tags {
        if t.code == 1001 {
            skipping = t.str() == "CADADDY";
        } else if t.code < 1000 {
            skipping = false;
        }
        if !skipping {
            stripped.push(t);
        }
    }
    let foreign = read_dxf(cadaddy_dxf::write_ascii(&stripped).as_bytes()).unwrap();
    assert_eq!(assoc_of(&foreign, hl), lin.assoc);
    let fa = assoc_of(&foreign, ha);
    assert_eq!(fa.len(), 2);
    assert_eq!(fa[1], ali.assoc[1], "the polyline vertex, named by its segment (#1049)");
    assert!(matches!(fa[0].snap, AssocSnap::OnCircle { angle } if angle.abs() < 1e-9));
    let fr = assoc_of(&foreign, hr);
    assert_eq!(fr.len(), 2, "a radial dimension's circle comes from the standard DIMASSOC");
    assert_eq!(fr[0], rad.assoc[0], "the centre");
    assert!(matches!(fr[1].snap, AssocSnap::OnCircle { angle } if angle.is_finite()));
}

/// #1049: a polyline vertex is referenced as AutoCAD does: an end of one of its segments,
/// numbered from 1 (subentity type 73 = 2, segment in 91, osnap 1 end / 13 start, parameter 1 /
/// 0), preferring a straight segment. The cases are the ones observed in AutoCAD 2026 (black box)
/// in the PR review.
#[test]
fn polyline_vertex_references_name_the_segment() {
    let poly = |pts: &[(f64, f64)], closed: bool, bulges: &[(usize, f64)]| LwPolyline {
        vertices: pts
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                let b = bulges.iter().find(|(j, _)| *j == i).map_or(0.0, |(_, b)| *b);
                PolyVertex::with_bulge(Vec2::new(*x, *y), b)
            })
            .collect(),
        closed,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    };
    let refs = |p: &LwPolyline| (0..p.vertices.len()).map(|i| crate::dxf_write::polyline_vertex_ref(p, i)).collect::<Vec<_>>();
    // Open: vertex 0 is the start of segment 1, vertex k the end of segment k.
    let open = poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (40.0, 60.0)], false, &[]);
    assert_eq!(refs(&open), [Some((13, 0.0, 1)), Some((1, 1.0, 1)), Some((1, 1.0, 2)), Some((1, 1.0, 3))]);
    // Closed (clockwise): the same; the closing segment is the 4th.
    let closed = poly(&[(0.0, 0.0), (0.0, 60.0), (100.0, 60.0), (100.0, 0.0)], true, &[]);
    assert_eq!(refs(&closed), [Some((13, 0.0, 1)), Some((1, 1.0, 1)), Some((1, 1.0, 2)), Some((1, 1.0, 3))]);
    // An arc as segment 3: its end, vertex 3, is the start of the straight segment 4 instead.
    let arc = poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (40.0, 60.0), (0.0, 30.0)], true, &[(2, 0.5)]);
    assert_eq!(refs(&arc)[3], Some((13, 0.0, 4)));
    assert_eq!(refs(&arc)[2], Some((1, 1.0, 2)));
    // Between two arcs there is no straight segment: no reference.
    let arcs = poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0)], false, &[(0, 0.5), (1, 0.5)]);
    assert_eq!(refs(&arcs)[1], None);
}

/// #1049: dimensions on the vertices of a polyline are written with segment references, and a
/// file with only those (another writer's, whose reference points AutoCAD leaves at 0,0) is read
/// back to the same vertices.
#[test]
fn polyline_vertex_dimensions_round_trip_by_segment() {
    let mut d = Drawing::new_metric();
    let c = Common::default;
    let pts = [(0.0, 0.0), (160.0, 0.0), (160.0, 210.0), (0.0, 210.0)];
    let pl = d
        .add(
            &Space::Model,
            c(),
            EntityKind::LwPolyline(LwPolyline {
                vertices: pts.iter().map(|(x, y)| PolyVertex::new(Vec2::new(*x, *y))).collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }),
        )
        .unwrap();
    let mut on_pl = dim(DimKind::Linear { rotation: std::f64::consts::FRAC_PI_2 }, Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 210.0, 0.0));
    on_pl.assoc = vec![
        DimAssoc { point: "p13".into(), handle: pl, snap: AssocSnap::Vertex { index: 0 } },
        DimAssoc { point: "p14".into(), handle: pl, snap: AssocSnap::Vertex { index: 3 } },
    ];
    let hp = d.add(&Space::Model, c(), EntityKind::Dimension(Box::new(on_pl.clone()))).unwrap();
    let text = write_dxf(&d);
    let tags = cadaddy_dxf::parse(text.as_bytes()).unwrap();
    // Each reference to the polyline: (72, 73, 91).
    let refs: Vec<(i64, i64, i64)> = tags
        .iter()
        .enumerate()
        .filter(|(_, t)| t.code == 331 && t.str() == pl.hex())
        .map(|(i, _)| {
            let back = |code: i32| tags[..i].iter().rev().find(|t| t.code == code).and_then(|t| t.str().parse().ok()).unwrap_or(-1);
            let fwd = |code: i32| tags[i..].iter().find(|t| t.code == code).and_then(|t| t.str().parse().ok()).unwrap_or(-1);
            (back(72), fwd(73), fwd(91))
        })
        .collect();
    assert_eq!(refs, [(13, 2, 1), (1, 2, 3)]);

    // Without CADaddy's xdata and with the reference points at 0,0 (as AutoCAD writes them),
    // the segments still give the vertices.
    let mut stripped = Vec::new();
    let mut skipping = false;
    let mut in_ref = false;
    for mut t in tags {
        if t.code == 1001 {
            skipping = t.str() == "CADADDY";
        } else if t.code < 1000 {
            skipping = false;
        }
        if t.code == 1 {
            in_ref = t.str() == "AcDbOsnapPointRef";
        }
        if in_ref && matches!(t.code, 10 | 20) {
            t = cadaddy_dxf::Tag::new(t.code, cadaddy_dxf::Value::Real(0.0));
        }
        if !skipping {
            stripped.push(t);
        }
    }
    let foreign = read_dxf(cadaddy_dxf::write_ascii(&stripped).as_bytes()).unwrap();
    match &foreign.entity(hp).unwrap().kind {
        EntityKind::Dimension(x) => assert_eq!(x.assoc, on_pl.assoc),
        _ => panic!(),
    }
}

fn parametric_sample(d: &mut Drawing) -> (Vec<Constraint>, Parametric) {
    let l1 = d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(4.0, 0.0, 0.0) })).unwrap();
    let l2 = d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(4.0, 0.0, 0.0), b: Vec3::new(4.0, 3.0, 0.0) })).unwrap();
    let constraints = vec![
        Constraint { id: 1, kind: ConstraintKind::Horizontal, refs: vec![GeomRef::whole(l1)], name: String::new(), expr: String::new() },
        Constraint {
            id: 2,
            kind: ConstraintKind::Coincident,
            refs: vec![GeomRef::new(l1, Sub::End), GeomRef::new(l2, Sub::Start)],
            name: String::new(),
            expr: String::new(),
        },
        Constraint {
            id: 3,
            kind: ConstraintKind::Distance(DistAxis::Vertical),
            refs: vec![GeomRef::new(l2, Sub::Start), GeomRef::new(l2, Sub::End)],
            name: "d1".into(),
            expr: "width/2 + 1".into(),
        },
        Constraint {
            id: 4,
            kind: ConstraintKind::Angular,
            refs: vec![GeomRef::whole(l1), GeomRef::whole(l2)],
            name: "ang1".into(),
            expr: "90".into(),
        },
        Constraint {
            id: 5,
            kind: ConstraintKind::Fix,
            refs: vec![GeomRef::new(l2, Sub::Vertex(7)), GeomRef::new(l2, Sub::Segment(3))],
            name: String::new(),
            expr: String::new(),
        },
    ];
    // Long text (chunk boundaries inside strings, spaces at the edges), backslashes that
    // would look like DXF `\U+` escapes, and non-ASCII text.
    let long = format!("  {}  \\U+0041 \\\\ \"quoted\" Ünïcødé ✓ {}  ", "word ".repeat(80), "x".repeat(300));
    let parametric = Parametric {
        parameters: vec![
            Parameter { name: "width".into(), expr: "12.5".into(), description: long },
            Parameter { name: "h".into(), expr: "width*0.4".into(), description: String::new() },
        ],
        settings: ParametricSettings {
            infer: true,
            distance_tolerance: 0.125,
            angle_tolerance: 2.5,
            auto_types: vec!["Parallel".into(), "Tangent".into()],
            bars_visible: false,
            bar_exceptions: vec![l1],
            dims_visible: false,
            dim_exceptions: vec![l2],
            bar_transparency: 30,
            tangent_intersect: false,
            perpendicular_intersect: false,
            name_format: 1,
        },
    };
    d.constraints = constraints.clone().into();
    d.parametric = parametric.clone();
    (constraints, parametric)
}

#[test]
fn constraints_and_parameters_roundtrip_exactly() {
    let mut d = Drawing::new_imperial();
    let (constraints, parametric) = parametric_sample(&mut d);
    let text = write_dxf(&d);
    assert!(text.contains("CADADDY_CONSTRAINTS") && text.contains("XRECORD"));
    assert!(!text.contains("\\U+0041"), "no DXF unicode escape may appear in the payload");
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.constraints, constraints);
    assert_eq!(back.parametric, parametric);
    let again = roundtrip(&back);
    assert_eq!(again.constraints, constraints);
    assert_eq!(again.parametric, parametric);
    // Drawings without parametric data carry no record.
    assert!(!write_dxf(&Drawing::new_imperial()).contains("CADADDY_CONSTRAINTS"));
}

#[test]
fn layer_states_roundtrip_next_to_constraints() {
    let mut d = Drawing::new_imperial();
    let (constraints, _) = parametric_sample(&mut d);
    d.layers.push(Layer {
        name: "Wände".into(),
        color: Color::True(cadaddy_color::Rgb(200, 10, 40)),
        transparency: 30,
        description: "walls \\ hidden".into(),
        ..Layer::default()
    });
    d.layer_states.push(LayerState::new("Plot", d.layers.clone()));
    let mut off = d.layers.clone();
    for l in &mut off {
        (l.on, l.frozen, l.locked, l.plot) = (false, true, true, false);
    }
    d.layer_states.push(LayerState::new("All off", off));
    let text = write_dxf(&d);
    assert!(text.contains("CADADDY_LAYERSTATES"));
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.layer_states, d.layer_states);
    assert_eq!(back.constraints, constraints);
    assert_eq!(roundtrip(&back).layer_states, d.layer_states);
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(read(&write(&d, "x.dwg").unwrap(), "x.dwg").unwrap().layer_states, d.layer_states);
    // Drawings without saved layer states carry no record.
    assert!(!write_dxf(&Drawing::new_imperial()).contains("CADADDY_LAYERSTATES"));
}

#[test]
fn building_spec_roundtrips_in_dxf_and_dwg() {
    let mut d = Drawing::new_imperial();
    let spec = format!(
        r#"{{"version":1,"levels":[{{"name":"Erdgeschoß","elevation_ft":0,"height_ft":10}}],"layers":[{{"layer":"A-WALL","role":"wall"}}],"note":"a \\ b {}"}}"#,
        "x".repeat(600)
    );
    d.building_spec = Some(spec.clone()).into();
    let same = |text: Option<String>| text.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let text = write_dxf(&d);
    assert!(text.contains("CADADDY_BSPEC"));
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(same(back.building_spec.as_ref().cloned()), same(Some(spec.clone())));
    assert_eq!(same(roundtrip(&back).building_spec.into_inner()), same(Some(spec.clone())));
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(same(read(&write(&d, "x.dwg").unwrap(), "x.dwg").unwrap().building_spec.into_inner()), same(Some(spec)));
    // No spec, no record; a record that isn't a JSON object is dropped.
    assert!(!write_dxf(&Drawing::new_imperial()).contains("CADADDY_BSPEC"));
    d.building_spec = Some("[1, 2".into()).into();
    assert_eq!(read_dxf(write_dxf(&d).as_bytes()).unwrap().building_spec, None);
}

#[test]
fn bim_types_roundtrip_in_dxf() {
    use cadaddy_doc::bimspec::{BimType, Confidence, SpecField};
    let mut d = Drawing::new_imperial();
    let mut ty = BimType::new("H");
    ty.category = "luminaire".into();
    ty.set_field("description", SpecField::new("recessed 2x4 LED troffer").with_source("E-1 schedule row 3"));
    ty.set_field("manufacturer", SpecField::new("Lithonia"));
    ty.set_field("volts", SpecField::new("120/277").with_confidence(Confidence::Inferred));
    d.bim_types.set(ty);
    let mut c1 = BimType::new("C1");
    c1.category = "conduit".into();
    c1.set_field("racewayMaterial", SpecField::new("PVC Sch 40"));
    c1.set_field("tradeSize", SpecField::new("3/4\""));
    c1.set_field("insulation", SpecField::new("THHN"));
    d.bim_types.set(c1);
    let text = write_dxf(&d);
    assert!(text.contains("CADADDY_BIMTYPES"));
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.bim_types.len(), 2);
    let h = back.bim_types.get("H").unwrap();
    assert_eq!(h.category, "luminaire");
    assert_eq!(h.get_field("description").map(|f| f.value.as_str()), Some("recessed 2x4 LED troffer"));
    assert_eq!(h.get_field("description").map(|f| f.source.as_str()), Some("E-1 schedule row 3"));
    assert_eq!(h.get_field("volts").map(|f| f.confidence), Some(Confidence::Inferred));
    let c = back.bim_types.get("C1").unwrap();
    assert_eq!(c.get_field("insulation").map(|f| f.value.as_str()), Some("THHN"));
    // No types → no record written.
    assert!(!write_dxf(&Drawing::new_imperial()).contains("CADADDY_BIMTYPES"));
    // DXF → DXF round-trip.
    let rt = roundtrip(&back);
    assert_eq!(rt.bim_types.len(), 2);
    assert_eq!(rt.bim_types.get("H").map(|t| t.category.as_str()), Some("luminaire"));
}

#[test]
fn bim_spec_xdata_survives_dxf_roundtrip() {
    use cadaddy_doc::{Circle, Common, EntityKind, Space, bimspec};
    use cadaddy_geom::Vec3;
    let mut d = Drawing::new_imperial();
    let mut ty = cadaddy_doc::bimspec::BimType::new("A");
    ty.category = "receptacle".into();
    ty.set_field("amps", bimspec::SpecField::new("20"));
    d.bim_types.set(ty);
    let xdata = bimspec::type_mark_xdata("A");
    let c = Common { xdata: xdata.into(), ..Common::default() };
    let h = d.add(&Space::Model, c, EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 1.0 })).unwrap();
    let text = write_dxf(&d);
    let back = read_dxf(text.as_bytes()).unwrap();
    let ent = back.entity(h).unwrap();
    assert_eq!(bimspec::entity_type_mark(&ent.common.xdata), Some("A"));
    assert_eq!(back.bim_types.get("A").map(|t| t.category.as_str()), Some("receptacle"));
}

#[test]
fn tours_roundtrip_in_dxf_dwg_and_cdy() {
    let mut d = Drawing::new_imperial();
    let tours = r#"{"version":1,"views":[{"name":"Lobby","room":"Lobby","level":0,"eye":[10.5,20,5.5],"yaw":90,"pitch":-5}],"tours":[{"name":"In","stops":["Lobby"],"speed":4.5,"look":"path","pause":1}]}"#;
    d.tours = Some(tours.into()).into();
    d.building_spec = Some(r#"{"version":1,"levels":[]}"#.into()).into();
    let same = |text: Option<String>| text.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let text = write_dxf(&d);
    assert!(text.contains("CADADDY_TOURS"));
    assert_eq!(same(read_dxf(text.as_bytes()).unwrap().tours.into_inner()), same(Some(tours.into())));
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(same(read(&write(&d, "x.dwg").unwrap(), "x.dwg").unwrap().tours.into_inner()), same(Some(tours.into())));
    let cdy = read(&write(&d, "x.cdy").unwrap(), "x.cdy").unwrap();
    assert_eq!(same(cdy.tours.into_inner()), same(Some(tours.into())));
    assert_eq!(same(cdy.building_spec.into_inner()), same(d.building_spec.as_ref().cloned()), "the building spec is kept in .cdy too");
    assert!(!write_dxf(&Drawing::new_imperial()).contains("CADADDY_TOURS"));
}

#[test]
fn schedule4d_roundtrips_in_dxf_dwg_and_cdy() {
    let mut d = Drawing::new_imperial();
    let sched = r#"{"version":1,"tasks":[{"id":"A10","name":"Level 1 supply duct","start":"2026-03-02","finish":"2026-03-06","filter":{"level":"Level 1","class":"Duct*"},"add":["2F"]}]}"#;
    d.schedule4d = Some(sched.into()).into();
    let same = |text: Option<String>| text.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let text = write_dxf(&d);
    assert!(text.contains("CADADDY_4D"));
    assert_eq!(same(read_dxf(text.as_bytes()).unwrap().schedule4d.into_inner()), same(Some(sched.into())));
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(same(read(&write(&d, "x.dwg").unwrap(), "x.dwg").unwrap().schedule4d.into_inner()), same(Some(sched.into())));
    let cdy = read(&write(&d, "x.cdy").unwrap(), "x.cdy").unwrap();
    assert_eq!(same(cdy.schedule4d.into_inner()), same(Some(sched.into())));
    assert!(!write_dxf(&Drawing::new_imperial()).contains("CADADDY_4D"));
    // A schedule from a newer CADaddy, or a broken one, is left out rather than failing the file.
    d.schedule4d = Some(r#"{"version":99,"tasks":[]}"#.into()).into();
    assert_eq!(read_dxf(write_dxf(&d).as_bytes()).unwrap().schedule4d, None);
}

fn table_sample() -> Table {
    let cell = |t: &str| TableCell { text: t.into(), ..Default::default() };
    let mut rows = vec![
        vec![cell("Door schedule"), cell(""), cell("")],
        vec![cell("Mark"), cell("Size"), cell("Notes")],
        vec![cell("D1"), cell("900 x 2100"), cell(&"long note ".repeat(40))],
        vec![cell("D2"), cell("800 x 2100"), cell("")],
    ];
    rows[0][0].merged = Some((1, 3));
    rows[2][0].merged = Some((2, 1));
    Table {
        insert: Vec3::new(5.0, 20.0, 0.0),
        col_widths: vec![1.5, 2.5, 4.0],
        row_heights: vec![0.5, 0.4, 0.4, 0.4],
        cells: rows,
        style: "Schedule".into(),
        text_height: 0.2,
        title: true,
        header: true,
        ..Table::default()
    }
}

#[test]
fn tables_roundtrip_with_title_header_and_merges() {
    let mut d = Drawing::new_imperial();
    d.table_styles.push(TableStyle { name: "Schedule".into(), text_height: 0.25, margin: 0.1, title: false, header: true, ..TableStyle::default() });
    let t = table_sample();
    d.add(&Space::Model, Common::default(), EntityKind::Table(Box::new(t.clone()))).unwrap();
    let text = write_dxf(&d);
    assert!(text.contains("ACAD_TABLE") && text.contains("TABLESTYLE") && text.contains("*T1"));
    let back = read_dxf(text.as_bytes()).unwrap();
    let got = first(&back, |k| if let EntityKind::Table(x) = k { Some((**x).clone()) } else { None });
    assert_eq!(got, t);
    assert_eq!(back.table_styles, d.table_styles);
    assert!(back.block("*T1").is_none(), "table blocks are regenerated, not imported");
    let again = roundtrip(&back);
    assert_eq!(first(&again, |k| if let EntityKind::Table(x) = k { Some((**x).clone()) } else { None }), t);
    assert_eq!(again.blocks.len(), back.blocks.len());
}

#[test]
fn table_block_is_relative_to_the_insertion_point() {
    let d = Drawing::new_imperial();
    let t = table_sample();
    let ents = crate::dxf_write::table_block_entities(&d, &t, "0");
    let mut xs = Vec::new();
    for e in &ents {
        if let EntityKind::Line(l) = &e.kind {
            xs.extend([l.a.x, l.b.x]);
        }
    }
    assert!(!xs.is_empty());
    let (min, max) = xs.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    // Columns total 8 wide; the block starts at its own origin, not at the insert x of 5.
    assert!(min.abs() < 1e-9 && (max - 8.0).abs() < 1e-9, "block x range {min}..{max}");
}

#[test]
fn text_style_flags_roundtrip() {
    let mut d = Drawing::new_imperial();
    let st = TextStyle {
        name: "Mirror".into(),
        font: "romans.shx".into(),
        big_font: "bigfont.shx".into(),
        height: 0.0,
        width_factor: 0.8,
        oblique: 15f64.to_radians(),
        backwards: true,
        upside_down: true,
        vertical: true,
        annotative: true,
    };
    d.text_styles.push(st.clone());
    d.text_styles.push(TextStyle { name: "Plain".into(), font: "arial.ttf".into(), backwards: true, ..TextStyle::default() });
    let back = roundtrip(&d);
    let got = back.text_style("Mirror").unwrap();
    assert_eq!((got.backwards, got.upside_down, got.vertical, got.annotative), (true, true, true, true));
    assert_eq!(got.big_font, "bigfont.shx");
    assert!((got.oblique - st.oblique).abs() < 1e-12);
    let plain = back.text_style("Plain").unwrap();
    assert_eq!((plain.backwards, plain.upside_down, plain.vertical, plain.annotative), (true, false, false, false));
}

/// Non-ASCII text in every kind of string the writer emits: CJK, Latin-1 and an astral
/// character (issue #164).
const INTL: &str = "图号 Ä°ø Ø 😀";

fn intl_text(value: &str) -> Text {
    Text {
        insert: Vec3::new(1.0, 1.0, 0.0),
        align_pt: None,
        height: 2.5,
        value: value.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::Left,
        valign: VAlign::Baseline,
    }
}

fn intl_sample() -> Drawing {
    let mut d = Drawing::new_metric();
    let layer = format!("层 {INTL}");
    let block = format!("块 {INTL}");
    d.layers.push(Layer { name: layer.clone(), color: Color::Index(3), ..Layer::default() });
    let on = Common { layer: layer.as_str().into(), ..Common::default() };
    d.add(&Space::Model, on.clone(), EntityKind::Text(intl_text(INTL))).unwrap();
    d.add(
        &Space::Model,
        on.clone(),
        EntityKind::MText(MText {
            background: None,
            insert: Vec3::new(5.0, 5.0, 0.0),
            height: 2.5,
            width: 30.0,
            attach: 1,
            rotation: 0.0,
            style: "Standard".into(),
            contents: format!("{INTL}\\P第二行 Ünïcødé"),
            line_spacing: 1.0,
            line_spacing_exact: false,
            columns: None,
        }),
    )
    .unwrap();
    let def = Attrib {
        tag: "图号".into(),
        text: intl_text("默认"),
        invisible: false,
        constant: false,
        prompt: String::new(),
        props: Default::default(),
        multiline: None,
        modes: Default::default(),
    };
    let mut b = Block::new(&block);
    b.entities.push(Entity::new(Handle(0x50), EntityKind::AttDef(Box::new(def))));
    d.blocks.insert(block.clone(), std::sync::Arc::new(b));
    let att = Attrib {
        tag: "图号".into(),
        text: intl_text(INTL),
        invisible: false,
        constant: false,
        prompt: String::new(),
        props: Default::default(),
        multiline: None,
        modes: Default::default(),
    };
    d.add(
        &Space::Model,
        on,
        EntityKind::Insert(Insert {
            block,
            insert: Vec3::new(2.0, 2.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![att],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        }),
    )
    .unwrap();
    d
}

fn assert_intl(back: &Drawing) {
    let layer = format!("层 {INTL}");
    let block = format!("块 {INTL}");
    assert_eq!(back.layer(&layer).map(|l| l.color), Some(Color::Index(3)));
    let text = first(back, |k| if let EntityKind::Text(t) = k { Some(t.value.clone()) } else { None });
    assert_eq!(text, INTL);
    let mtext = first(back, |k| if let EntityKind::MText(t) = k { Some(t.contents.clone()) } else { None });
    assert_eq!(mtext, format!("{INTL}\\P第二行 Ünïcødé"));
    let ins = first(back, |k| if let EntityKind::Insert(i) = k { Some(i.clone()) } else { None });
    assert_eq!(ins.block, block);
    assert_eq!(ins.attribs.len(), 1);
    assert_eq!(ins.attribs[0].tag, "图号");
    assert_eq!(ins.attribs[0].text.value, INTL);
    let b = back.block(&block).unwrap();
    let def = b.entities.iter().find_map(|e| if let EntityKind::AttDef(a) = &e.kind { Some(a.clone()) } else { None }).unwrap();
    assert_eq!(def.tag, "图号");
    assert_eq!(def.text.value, "默认");
    assert!(back.model.iter().all(|e| e.common.layer == layer));
}

/// The writer declares R2000 (`AC1015`, `ANSI_1252`), where text is in the code page and not
/// UTF-8, so every non-ASCII character must be a `\U+XXXX` escape and the file pure ASCII.
#[test]
fn non_ascii_text_is_escaped_for_r2000_and_roundtrips() {
    let d = intl_sample();
    let text = write_dxf(&d);
    assert!(text.is_ascii(), "an AC1015 DXF must not contain UTF-8 bytes");
    let tags = cadaddy_dxf::parse(text.as_bytes()).unwrap();
    let header = |name: &str| tags.windows(2).find(|w| w[0].code == 9 && w[0].str() == name).map(|w| w[1].str());
    assert_eq!(header("$ACADVER").as_deref(), Some("AC1015"));
    assert_eq!(header("$DWGCODEPAGE").as_deref(), Some("ANSI_1252"));
    // CJK, Latin-1 and a surrogate pair for the astral character.
    assert!(text.contains("\\U+56FE\\U+53F7 \\U+00C4\\U+00B0\\U+00F8 \\U+00D8 \\U+D83D\\U+DE00"));
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_intl(&back);
    // A second save writes the same text.
    assert_eq!(write_dxf(&back).matches("\\U+").count(), text.matches("\\U+").count());
}

/// Real R2007+ files are UTF-8 and older ones are in their code page; both still read.
#[test]
fn reads_utf8_and_code_page_text() {
    let file = |ver: &str, value: &[u8]| {
        let mut b =
            format!("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\n{ver}\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nTEXT\n8\n0\n10\n0\n20\n0\n40\n1\n1\n")
                .into_bytes();
        b.extend_from_slice(value);
        b.extend_from_slice(b"\n0\nENDSEC\n0\nEOF\n");
        b
    };
    let value = |bytes: &[u8]| first(&read_dxf(bytes).unwrap(), |k| if let EntityKind::Text(t) = k { Some(t.value.clone()) } else { None });
    assert_eq!(value(&file("AC1032", INTL.as_bytes())), INTL);
    assert_eq!(value(&file("AC1015", b"Caf\xe9 \xd8 \\U+56FE\\U+53F7")), "Café Ø 图号");
}

/// Saving as DWG goes through this DXF and acadrust, which decodes the escapes.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dwg_roundtrip_keeps_non_ascii_text() {
    let back = read(&write(&intl_sample(), "x.dwg").unwrap(), "x.dwg").unwrap();
    assert_intl(&back);
}

#[test]
fn hostile_extension_data_never_panics() {
    let ent = |body: &str| format!("0\nSECTION\n2\nENTITIES\n{body}0\nENDSEC\n0\nEOF\n");
    let obj = |body: &str| format!("0\nSECTION\n2\nOBJECTS\n{body}0\nENDSEC\n0\nEOF\n");
    let cases = [
        // DSTYLE: unbalanced, odd counts, unknown codes, huge values, bad handles.
        ent("0\nDIMENSION\n5\nA0\n70\n0\n1001\nACAD\n1000\nDSTYLE\n1002\n{\n1070\n"),
        ent("0\nDIMENSION\n70\n0\n1001\nACAD\n1000\nDSTYLE\n1002\n{\n1070\n40\n1000\nnot a number\n1070\n271\n1070\n32767\n1070\n342\n1005\nZZZZ\n1070\n278\n1070\n-5\n1070\n176\n1070\n-32000\n1070\n9999\n1040\n1e308\n1002\n}\n"),
        ent("0\nDIMENSION\n70\n0\n1001\nACAD\n1000\nDSTYLE\n1002\n}\n1002\n{\n1002\n{\n"),
        // ASSOC: malformed links, missing handles, huge vertex index, nested braces.
        ent("0\nDIMENSION\n70\n1\n1001\nCADADDY\n1000\nASSOC\n1002\n{\n1002\n{\n1000\np13\n1070\n6\n1071\n-1\n1002\n}\n1002\n{\n1000\nbogus\n1005\n1\n1070\n0\n1002\n}\n1002\n{\n1000\np14\n1005\nFFFFFFFFFFFFFFFFFFFF\n1070\n4\n1002\n}\n1002\n{\n1000\np14\n1005\n2A\n1070\n6\n1071\n2147483647\n1002\n}\n"),
        ent("0\nDIMENSION\n70\n0\n1001\nCADADDY\n1000\nASSOC\n1002\n{\n1002\n{\n1002\n{\n1002\n{\n"),
        // Tables: enormous or negative counts, cells without bodies, spans past the edge.
        ent("0\nACAD_TABLE\n2\n*T1\n100\nAcDbTable\n91\n999999999\n92\n999999999\n171\n1\n0\nACAD_TABLE\n100\nAcDbTable\n91\n-4\n92\n3\n171\n"),
        ent("0\nACAD_TABLE\n100\nAcDbTable\n91\n2\n92\n2\n141\nnan\n142\n-1\n171\n1\n173\n1\n175\n99999\n176\n-3\n1\nx\n171\n171\n171\n171\n171\n2\nzzz\n1001\nCADADDY\n1000\nTABLE\n1040\n-1\n"),
        // Cell text heights (140): junk, huge, unbalanced value block.
        ent("0\nACAD_TABLE\n100\nAcDbTable\n91\n1\n92\n3\n171\n1\n140\nnan\n171\n1\n140\n-5\n301\nCELL_VALUE\n140\n1e308\n171\n1\n304\nACVALUE_END\n140\n1e999\n1\nx\n"),
        // DIMASSOC pointing at nothing, or at a non-dimension.
        format!(
            "{}{}",
            "0\nSECTION\n2\nENTITIES\n0\nLINE\n5\n10\n10\n0\n20\n0\n11\n1\n21\n0\n0\nDIMENSION\n5\n11\n70\n0\n0\nENDSEC\n",
            "0\nSECTION\n2\nOBJECTS\n0\nDIMASSOC\n100\nAcDbDimAssoc\n330\n11\n90\n-1\n1\nAcDbOsnapPointRef\n72\n1\n331\n10\n1\nAcDbOsnapPointRef\n72\n6\n331\n10\n332\n99\n1\n1\n1\n0\nDIMASSOC\n100\nAcDbDimAssoc\n330\n10\n90\n3\n0\nDIMASSOC\n0\nENDSEC\n0\nEOF\n"
        ),
        // Constraint record: garbage, wrong version, deep nesting, unterminated.
        obj("0\nDICTIONARY\n5\nC\n3\nCADADDY_CONSTRAINTS\n350\nD\n0\nXRECORD\n5\nD\n1\n{\"version\":1,\"constraints\":[{\"id\":1,\"kind\":\"nope\"}]}\n"),
        obj(&format!("0\nDICTIONARY\n3\nCADADDY_CONSTRAINTS\n350\nD\n0\nXRECORD\n5\nD\n1\n{}\n", "[".repeat(5000))),
        obj("0\nDICTIONARY\n3\nCADADDY_CONSTRAINTS\n350\nD\n3\nX\n0\nXRECORD\n5\nD\n1\n{\"version\":99}\n"),
        obj("0\nDICTIONARY\n3\nCADADDY_CONSTRAINTS\n0\nXRECORD\n1\n{\"version\":1,\n"),
        // Table styles with junk numbers; DIMSTYLE with junk and dangling handles.
        obj("0\nDICTIONARY\n3\nS\n350\nE\n0\nTABLESTYLE\n5\nE\n40\n-7\n140\n0\n280\n9\n"),
        "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nDIMSTYLE\n0\nDIMSTYLE\n2\nX\n271\n99999\n340\nBAD\n342\n0\n343\nFFFF\n176\n70000\n278\n0\n278\n1114112\n77\n-1\n1001\nAcadAnnotative\n1000\nAnnotativeData\n1002\n{\n0\nSTYLE\n2\nS\n70\n-1\n71\n99999\n0\nENDTAB\n0\nENDSEC\n0\nEOF\n".to_string(),
    ];
    for t in &cases {
        if let Ok(d) = read(t.as_bytes(), "x.dxf") {
            let _ = cadaddy_render::build(&d, &Space::Model, &cadaddy_render::Options::default());
            let _ = write_dxf(&d);
        }
    }
    // Huge but well-formed override lists are capped, not trusted.
    let mut big = String::from("0\nSECTION\n2\nENTITIES\n0\nDIMENSION\n70\n0\n1001\nACAD\n1000\nDSTYLE\n1002\n{\n");
    for _ in 0..50_000 {
        big.push_str("1070\n41\n1040\n0.5\n");
    }
    big.push_str("1002\n}\n0\nENDSEC\n0\nEOF\n");
    let d = read(big.as_bytes(), "x.dxf").unwrap();
    let dm = first(&d, |k| if let EntityKind::Dimension(x) = k { Some(x.clone()) } else { None });
    assert_eq!(dm.overrides.len(), 1);
}

/// Everything above in one drawing (also used for external validation).
fn extension_sample() -> Drawing {
    let mut d = sample();
    d.text_styles.push(TextStyle { name: "Romans".into(), font: "romans.shx".into(), backwards: true, annotative: true, ..TextStyle::default() });
    d.dim_styles.push(full_dim_style());
    d.table_styles.push(TableStyle { name: "Schedule".into(), text_height: 0.25, margin: 0.1, title: true, header: true, ..TableStyle::default() });
    d.add(&Space::Model, Common::default(), EntityKind::Table(Box::new(table_sample()))).unwrap();
    let l1 = d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(0.0, 30.0, 0.0), b: Vec3::new(0.0, 35.0, 0.0) })).unwrap();
    let l2 = d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(8.0, 30.0, 0.0), b: Vec3::new(8.0, 35.0, 0.0) })).unwrap();
    let mut dm = dim(DimKind::Linear { rotation: 0.0 }, Vec3::new(0.0, 30.0, 0.0), Vec3::new(8.0, 30.0, 0.0));
    dm.style = "Mech".into();
    dm.assoc = vec![
        DimAssoc { point: "p13".into(), handle: l1, snap: AssocSnap::Start },
        DimAssoc { point: "p14".into(), handle: l2, snap: AssocSnap::Start },
    ];
    dm.overrides = serde_json::json!({"arrowBlock2": "_BoxFilled", "textColor": 2, "decimals": 1}).as_object().unwrap().clone();
    d.add(&Space::Model, Common::default(), EntityKind::Dimension(Box::new(dm))).unwrap();
    let ci = d.add(&Space::Model, Common::default(), EntityKind::Circle(Circle { center: Vec3::new(20.0, 30.0, 0.0), radius: 2.0 })).unwrap();
    let mut al = dim(DimKind::Aligned, Vec3::new(22.0, 30.0, 0.0), Vec3::new(8.0, 35.0, 0.0));
    al.assoc = vec![
        DimAssoc { point: "p13".into(), handle: ci, snap: AssocSnap::OnCircle { angle: 0.0 } },
        DimAssoc { point: "p14".into(), handle: l2, snap: AssocSnap::Intersection { other: l1 } },
    ];
    d.add(&Space::Model, Common::default(), EntityKind::Dimension(Box::new(al))).unwrap();
    parametric_sample(&mut d);
    d
}

#[test]
fn extension_sample_roundtrips_and_can_be_exported() {
    let d = extension_sample();
    let text = write_dxf(&d);
    if let Ok(path) = std::env::var("CADADDY_DXF_OUT") {
        std::fs::write(path, &text).unwrap();
    }
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.model.len(), d.model.len());
    assert_eq!(back.constraints, d.constraints);
    assert_eq!(back.dim_style("Mech"), d.dim_style("Mech"));
    let kinds = |d: &Drawing| d.model.iter().map(|e| e.kind.type_name()).collect::<Vec<_>>();
    assert_eq!(kinds(&back), kinds(&d));
}

/// DXF → DWG (acadrust) → DXF keeps what the DWG bridge supports: dimension styles with
/// arrow blocks, override and associativity xdata, the constraint XRECORD, tables and text
/// style flags. (TABLESTYLE objects do not survive the bridge.)
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dwg_roundtrip_keeps_extension_data() {
    let d = extension_sample();
    let back = read(&write(&d, "x.dwg").unwrap(), "x.dwg").unwrap();
    // The bridge loses DIMFXL and DIMJOGANG (0 and its 5° minimum come back).
    let norm = |s: Option<&DimStyle>| s.cloned().map(|s| DimStyle { fixed_ext_length: 1.0, jog_angle: 45.0, ..s });
    assert_eq!(norm(back.dim_style("Mech")), norm(d.dim_style("Mech")));
    assert_eq!(back.constraints, d.constraints);
    assert_eq!(back.parametric, d.parametric);
    let dims = |d: &Drawing| {
        d.model.iter().filter_map(|e| if let EntityKind::Dimension(x) = &e.kind { Some((**x).clone()) } else { None }).collect::<Vec<_>>()
    };
    let (a, b) = (dims(&d), dims(&back));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.assoc, y.assoc);
        let st = DimStyle::default();
        assert_eq!(st.with_overrides(&x.overrides), st.with_overrides(&y.overrides));
    }
    assert_eq!(first(&back, |k| if let EntityKind::Table(x) = k { Some(x.clone()) } else { None }), Box::new(table_sample()));
    let r = back.text_style("Romans").unwrap();
    assert!(r.backwards && r.annotative);
}

#[test]
fn mleader_is_written_as_multileader() {
    let mut d = Drawing::new_metric();
    let text = cadaddy_doc::MText {
        background: None,
        insert: Vec3::new(12.0, 5.0, 0.0),
        height: 2.5,
        width: 0.0,
        attach: 1,
        rotation: 0.0,
        contents: "Note".into(),
        style: "Standard".into(),
        line_spacing: 1.0,
        line_spacing_exact: false,
        columns: None,
    };
    let m = cadaddy_doc::MLeader {
        leaders: vec![vec![Vec3::new(0.0, 0.0, 0.0)]],
        landing: Vec3::new(10.0, 5.0, 0.0),
        dogleg: 2.0,
        text: Some(text),
        style: "Standard".into(),
        arrow_size: 2.5,
        spline: false,
        block: None,
        roots: Vec::new(),
        leader_color: None,
        leader_linetype: None,
        arrow: None,
        text_frame: false,
    };
    d.add(&Space::Model, Default::default(), EntityKind::MLeader(Box::new(m.clone()))).unwrap();
    // MULTILEADER is a 2007 entity (R2000/2004 files get LEADER + MTEXT).
    let back =
        crate::read(&crate::write_with(&d, "x.dxf", &crate::SaveOptions { version: Some(crate::Version::R2007), binary: false }).unwrap(), "x.dxf")
            .unwrap();
    assert!(back.model.iter().any(|e| matches!(&e.kind, EntityKind::MLeader(x) if **x == m)));
    assert!(!back.model.iter().any(|e| matches!(e.kind, EntityKind::Leader(_) | EntityKind::MText(_))));
}

#[test]
fn attdef_prompt_survives_dxf_roundtrip() {
    let mut d = Drawing::new_metric();
    let text = Text {
        insert: Vec3::ZERO,
        align_pt: None,
        height: 2.0,
        value: "X".into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::Left,
        valign: VAlign::Baseline,
    };
    let attdef = |prompt: &str| {
        EntityKind::AttDef(Box::new(Attrib {
            tag: "TAG1".into(),
            text: text.clone(),
            invisible: false,
            constant: false,
            prompt: prompt.into(),
            props: Default::default(),
            multiline: None,
            modes: Default::default(),
        }))
    };
    d.add(&Space::Model, Default::default(), attdef("Enter value")).unwrap();
    d.add(&Space::Model, Default::default(), attdef("")).unwrap();
    let back = roundtrip(&d);
    let prompts: Vec<&str> =
        back.model.iter().filter_map(|e| if let EntityKind::AttDef(a) = &e.kind { Some(a.prompt.as_str()) } else { None }).collect();
    assert_eq!(prompts, vec!["Enter value", ""]);
}

#[test]
fn dimension_text_rotation_roundtrips() {
    let mut d = Drawing::new_imperial();
    let mut dm = dim(DimKind::Linear { rotation: 0.0 }, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
    dm.text_rotation = 30.0_f64.to_radians();
    let h = d.add(&Space::Model, Common::default(), EntityKind::Dimension(Box::new(dm.clone()))).unwrap();
    let back = roundtrip(&d);
    let EntityKind::Dimension(x) = &back.entity(h).unwrap().kind else { panic!("dimension expected") };
    assert!((x.text_rotation - dm.text_rotation).abs() < 1e-9, "got {}", x.text_rotation);
    // The anonymous block that renders the reopened dimension carries the same text angle.
    let b = x.block.as_deref().and_then(|n| back.block(n)).expect("dimension block");
    let rot = b.entities.iter().find_map(|e| if let EntityKind::MText(t) = &e.kind { Some(t.rotation) } else { None });
    assert!(rot.is_some_and(|r| (r - dm.text_rotation).abs() < 1e-9), "block text rotation {rot:?}");
}

/// Wipeout clip vertices are in image pixel space (origin top-left, y down): an asymmetric
/// boundary must keep its orientation, both through our reader and in the file itself.
#[test]
fn wipeout_boundary_keeps_its_orientation() {
    let mut d = Drawing::new_imperial();
    // A triangle with its apex at the top.
    let boundary = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(0.0, 4.0)];
    d.add(&Space::Model, Common::default(), EntityKind::Wipeout(Wipeout { boundary: boundary.clone() })).unwrap();
    let text = write_dxf(&d);
    // The apex (0, 4) is at the top-left corner of the image: pixel (-0.5, -0.5).
    let pts: Vec<(f64, f64)> = {
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let mut v = Vec::new();
        for i in 0..lines.len().saturating_sub(3) {
            if lines[i] == "14" && lines[i + 2] == "24" {
                v.push((lines[i + 1].parse().unwrap(), lines[i + 3].parse().unwrap()));
            }
        }
        v
    };
    assert!(pts.iter().any(|&(x, y)| (x + 0.5).abs() < 1e-9 && (y + 0.5).abs() < 1e-9), "{pts:?}");
    let back = roundtrip(&d);
    let got = first(&back, |k| if let EntityKind::Wipeout(w) = k { Some(w.boundary.clone()) } else { None });
    assert_eq!(&got[..3], &boundary[..]);
}

#[test]
fn arc_length_dimension_keeps_its_kind_and_centre_on_roundtrip() {
    let mut d = Drawing::new_metric();
    // Arc of radius 10 centred off the origin, so a missing centre would read back as zero.
    let mut al = dim(DimKind::ArcLength, Vec3::new(15.0, 5.0, 0.0), Vec3::new(5.0, 15.0, 0.0));
    al.p15 = Vec3::new(5.0, 5.0, 0.0);
    let h = d.add(&Space::Model, Default::default(), EntityKind::Dimension(Box::new(al))).unwrap();
    let text = write_dxf(&d);
    // A standard aligned DIMENSION record (type 1 | 32), so other programs can read it.
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    assert!(lines.windows(2).any(|w| w == ["70", "33"]) && !lines.windows(2).any(|w| w == ["70", "40"]), "{text}");
    let back = read_dxf(text.as_bytes()).unwrap();
    match &back.entity(h).unwrap().kind {
        EntityKind::Dimension(x) => {
            assert!(matches!(x.kind, DimKind::ArcLength));
            assert_eq!(x.p15, Vec3::new(5.0, 5.0, 0.0));
        }
        _ => panic!("not a dimension"),
    }
    // And through DWG.
    let dwg = cadaddy_dwg::dxf_to_dwg(text.as_bytes()).unwrap();
    let back = read_dxf(&cadaddy_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
    let dims: Vec<_> = back.model.iter().filter_map(|e| if let EntityKind::Dimension(x) = &e.kind { Some((**x).clone()) } else { None }).collect();
    assert_eq!(dims.len(), 1);
    assert!(matches!(dims[0].kind, DimKind::ArcLength), "{:?}", dims[0].kind);
    assert!((dims[0].p15 - Vec3::new(5.0, 5.0, 0.0)).len() < 1e-9);
}

/// Two gradient hatches (true colours, shifted, rotated; index colours, centered) and a plain
/// solid hatch over the same square.
fn gradient_sample() -> (Drawing, Vec<Option<Gradient>>) {
    let mut d = Drawing::new_metric();
    let square = vec![
        PolyVertex::new(Vec2::ZERO),
        PolyVertex::new(Vec2::new(10.0, 0.0)),
        PolyVertex::new(Vec2::new(10.0, 10.0)),
        PolyVertex::new(Vec2::new(0.0, 10.0)),
    ];
    let gradients = vec![
        Some(Gradient {
            name: "LINEAR".into(),
            color1: Color::True(cadaddy_color::Rgb(255, 0, 0)),
            color2: Color::True(cadaddy_color::Rgb(0, 0, 255)),
            angle: 30f64.to_radians(),
            centered: false,
        }),
        Some(Gradient { name: "CURVED".into(), color1: Color::Index(5), color2: Color::ByLayer, angle: 0.0, centered: true }),
        None,
    ];
    for g in &gradients {
        let h = Hatch {
            pattern: "SOLID".into(),
            solid: true,
            loops: vec![HatchLoop { curves: Vec::new(), vertices: square.clone(), outer: true, sources: Vec::new() }],
            scale: 1.0,
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: g.clone(),
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        };
        d.add(&Space::Model, Common::default(), EntityKind::Hatch(Box::new(h))).unwrap();
    }
    (d, gradients)
}

fn hatches(d: &Drawing) -> Vec<Hatch> {
    d.model.iter().filter_map(|e| if let EntityKind::Hatch(h) = &e.kind { Some(h.as_ref().clone()) } else { None }).collect()
}

/// Issue #80: a DXF save/reopen keeps each hatch's gradient (name, both colours, angle and
/// centered setting) as native HATCH groups 450–470, and a plain solid stays plain.
#[test]
fn gradient_hatch_roundtrips_through_dxf() {
    let (d, gradients) = gradient_sample();
    let text = write_dxf(&d);
    for code in ["450", "451", "452", "453", "460", "461", "462", "463", "421", "470"] {
        assert!(text.lines().any(|l| l.trim() == code), "missing group {code}");
    }
    let back = read_dxf(text.as_bytes()).unwrap();
    let (a, b) = (hatches(&d), hatches(&back));
    assert_eq!(b.len(), gradients.len());
    for ((x, y), g) in a.iter().zip(&b).zip(&gradients) {
        assert_eq!(&y.gradient, g);
        assert_eq!(x.loops, y.loops);
    }
    assert_eq!(roundtrip(&back).model.iter().map(|e| &e.kind).collect::<Vec<_>>(), back.model.iter().map(|e| &e.kind).collect::<Vec<_>>());
}

/// R2000 readers and DWG conversions drop the native groups; CADaddy's xdata copy restores the
/// gradient. When native groups are present (another program may have edited them) they win.
#[test]
fn gradient_falls_back_to_xdata_and_native_groups_win() {
    let (d, gradients) = gradient_sample();
    let text = write_dxf(&d);
    // Strip groups 450–470 and 63/421 (pairs of lines) from every entity.
    let lines: Vec<&str> = text.lines().collect();
    let mut stripped = String::new();
    for pair in lines.chunks(2) {
        let code = pair.first().map(|c| c.trim().parse::<i32>().unwrap_or(-1)).unwrap_or(-1);
        if (450..=470).contains(&code) || code == 63 || code == 421 {
            continue;
        }
        for l in pair {
            stripped.push_str(l);
            stripped.push('\n');
        }
    }
    assert!(!stripped.lines().any(|l| l.trim() == "450"));
    let back = read_dxf(stripped.as_bytes()).unwrap();
    assert_eq!(hatches(&back).into_iter().map(|h| h.gradient).collect::<Vec<_>>(), gradients);

    // Native groups edited elsewhere (new angle, colour, name) take precedence over stale xdata.
    let edited = text.replacen("470\r\nLINEAR", "470\r\nSPHERICAL", 1).replacen("421\r\n16711680", "421\r\n65280", 1);
    assert_ne!(edited, text);
    let back = read_dxf(edited.as_bytes()).unwrap();
    let g = hatches(&back).into_iter().next().and_then(|h| h.gradient).unwrap();
    assert_eq!(g.name, "SPHERICAL");
    assert_eq!(g.color1, Color::True(cadaddy_color::Rgb(0, 255, 0)));
}

/// Issue #80: DWG saves (R2000, which has no native gradient fields) keep the gradient too.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn gradient_hatch_roundtrips_through_dwg() {
    let (d, gradients) = gradient_sample();
    let back = read(&write(&d, "x.dwg").unwrap(), "x.dwg").unwrap();
    let hs = hatches(&back);
    assert_eq!(hs.iter().map(|h| h.gradient.clone()).collect::<Vec<_>>(), gradients);
    assert_eq!(hs.iter().map(|h| h.loops.clone()).collect::<Vec<_>>(), hatches(&d).into_iter().map(|h| h.loops).collect::<Vec<_>>());
}

#[test]
fn hostile_gradient_groups_never_panic() {
    let hatch = |tail: &str| {
        format!(
            "0\nSECTION\n2\nENTITIES\n0\nHATCH\n2\nSOLID\n70\n1\n91\n1\n92\n2\n72\n0\n73\n1\n93\n3\n10\n0\n20\n0\n10\n1\n20\n0\n10\n1\n20\n1\n98\n0\n{tail}0\nENDSEC\n0\nEOF\n"
        )
    };
    let cases = [
        // Native: absurd counts, colour records past two, out-of-range ACI/true colours, NaN.
        hatch(
            "450\n1\n453\n2147483647\n460\nnan\n461\ninf\n463\n0\n63\n99999\n421\n-1\n463\n1\n63\n-32768\n421\n99999999999\n463\n2\n63\n3\n463\n7\n470\n\n",
        ),
        // Native flag only, or a non-gradient flag, or groups out of order.
        hatch("450\n1\n"),
        hatch("450\n-7\n470\nX\n"),
        hatch("421\n255\n63\n1\n463\n0\n450\n1\n470\nLINEAR\n"),
        // Xdata: missing values, junk colour names, huge numbers.
        hatch("1001\nCADADDY\n1000\nGRADIENT\n"),
        hatch("1001\nCADADDY\n1000\nGRADIENT\n1000\nX\n1040\n1e308\n1070\n-1\n1000\nnot a colour\n1000\n999,999,999\n"),
        hatch("1001\nCADADDY\n1000\nGRADIENT\n1040\nnan\n1001\nACAD\n1000\n\n"),
    ];
    for t in &cases {
        let d = read(t.as_bytes(), "x.dxf").unwrap();
        for h in hatches(&d) {
            if let Some(g) = &h.gradient {
                assert!(g.angle.is_finite());
            }
        }
        let _ = cadaddy_render::build(&d, &Space::Model, &cadaddy_render::Options::default());
        let back = read_dxf(write_dxf(&d).as_bytes()).unwrap();
        assert_eq!(
            hatches(&back).into_iter().map(|h| h.gradient).collect::<Vec<_>>(),
            hatches(&d).into_iter().map(|h| h.gradient).collect::<Vec<_>>()
        );
    }
}

/// The native 470 group keeps a long name whole; the xdata copy is cut to 255 bytes at a
/// character boundary.
#[test]
fn long_gradient_name_is_cut_only_in_xdata() {
    let name = "Ä".repeat(200);
    let mut d = Drawing::new_metric();
    let mut h = hatches(&gradient_sample().0).into_iter().next().unwrap();
    if let Some(g) = &mut h.gradient {
        g.name = name.clone();
    }
    d.add(&Space::Model, Common::default(), EntityKind::Hatch(Box::new(h))).unwrap();
    let text = write_dxf(&d);
    let lines: Vec<&str> = text.lines().collect();
    // Non-ASCII text is written as \U+ escapes (R2000 files are ANSI).
    assert!(lines.contains(&"\\U+00C4".repeat(200).as_str()));
    assert!(lines.contains(&"\\U+00C4".repeat(127).as_str()));
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(hatches(&back).into_iter().next().and_then(|h| h.gradient).unwrap().name, name);
}

#[test]
fn wipeout_survives_dxf_roundtrip() {
    let mut d = Drawing::new_imperial();
    let boundary = vec![Vec2::new(2.0, 3.0), Vec2::new(12.0, 3.0), Vec2::new(12.0, 13.0), Vec2::new(2.0, 13.0)];
    d.add(&Space::Model, Common::default(), EntityKind::Wipeout(Wipeout { boundary: boundary.clone() })).unwrap();
    let back = roundtrip(&d);
    let got = first(&back, |k| if let EntityKind::Wipeout(w) = k { Some(w.boundary.clone()) } else { None });
    // The DXF polygon is closed (the first vertex repeated at the end); reading drops the
    // repeat, so the boundary comes back as it was.
    assert_eq!(got, boundary);
}

#[test]
fn autocad_header_dim_variables_are_not_overrides() {
    // AutoCAD writes the current style's values as $DIM* header variables; reading them back must
    // not turn them into style overrides for new dimensions (issue #66).
    use crate::dxf_ext::{K, dim_code};
    let mut d = Drawing::new_imperial();
    d.text_styles.push(TextStyle { name: "Romans".into(), font: "romans.shx".into(), ..TextStyle::default() });
    d.dim_styles.push(full_dim_style());
    d.header.set_str("DIMSTYLE", "Mech");
    d.header.set_f64("DIMSCALE", full_dim_style().scale);
    let st = serde_json::to_value(full_dim_style()).unwrap();
    let mut vars = String::new();
    for (var, field) in DIMVARS {
        let Some((_, kind)) = dim_code(field) else { continue };
        let v = &st[*field];
        let (code, val) = match kind {
            K::Real => (40, v.as_f64().unwrap().to_string()),
            K::Int => (70, v.as_i64().unwrap().to_string()),
            K::Bool => (70, i64::from(v.as_bool().unwrap()).to_string()),
            K::Color => (70, serde_json::from_value::<Color>(v.clone()).unwrap().to_aci().to_string()),
            K::Char => (70, u32::from(v.as_str().unwrap().chars().next().unwrap()).to_string()),
            K::Str => (1, v.as_str().unwrap().to_string()),
            // Names as AutoCAD may spell them.
            K::Block => (1, v.as_str().unwrap().to_ascii_uppercase()),
            K::TextStyle => (7, v.as_str().unwrap().to_ascii_uppercase()),
            K::Linetype => (6, v.as_str().unwrap().to_string()),
            K::Angle => (40, v.as_f64().unwrap().to_radians().to_string()),
        };
        vars.push_str(&format!("  9\r\n${var}\r\n{code}\r\n{val}\r\n"));
    }
    let text = write_dxf(&d).replacen("HEADER\r\n", &format!("HEADER\r\n{vars}"), 1);
    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.header.str("DIMDSEP", ""), ",");
    assert!(back.header.get("DIMTXT").is_some() && back.header.get("DIMCLRD").is_some());
    assert_eq!(back.dim_overrides(), serde_json::Map::new());
    // A variable that really differs from the style is an override (and survives a save: the
    // writer now writes every DIM* variable itself, from the header or else the style).
    let mut over = back.clone();
    over.header.set_i64("DIMDEC", 5);
    assert_eq!(read_dxf(write_dxf(&over).as_bytes()).unwrap().dim_overrides().get("decimals"), Some(&serde_json::json!(5)));
}

#[test]
fn mirrored_insert_extrusion_maps_to_negative_x_scale() {
    // A block reference mirrored in AutoCAD is stored with extrusion (0,0,-1); its insertion point,
    // scale and rotation are in that OCS, where x runs the other way: OCS (-10,5) is WCS (10,5).
    let text = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n2\n21\n0\n0\nENDBLK\n0\nENDSEC\n\
                0\nSECTION\n2\nENTITIES\n0\nINSERT\n8\n0\n2\nB\n10\n-10\n20\n5\n50\n90\n210\n0\n220\n0\n230\n-1\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "m.dxf").unwrap();
    let ins = first(&d, |k| if let EntityKind::Insert(i) = k { Some(i.clone()) } else { None });
    assert!((ins.insert.x - 10.0).abs() < 1e-9 && (ins.insert.y - 5.0).abs() < 1e-9, "{:?}", ins.insert);
    assert_eq!((ins.scale.x, ins.scale.y), (-1.0, 1.0));
    assert!((ins.rotation + std::f64::consts::FRAC_PI_2).abs() < 1e-12, "{}", ins.rotation);
    // In the OCS the line (0,0)-(2,0) turned by 90° runs from (-10,5) to (-10,7); mirrored into the WCS
    // that is (10,5)-(10,7). The same follows from T(10,5)·R(-90°)·S(-1,1): (2,0) → (-2,0) → (0,2) → (10,7).
    let b = d.extents(&Space::Model);
    for (got, want) in [(b.min.x, 10.0), (b.min.y, 5.0), (b.max.x, 10.0), (b.max.y, 7.0)] {
        assert!((got - want).abs() < 1e-9, "extents {b:?}");
    }
    // Written back in the WCS (negative x scale, no extrusion), it reads back in the same place.
    let b2 = roundtrip(&d).extents(&Space::Model);
    assert!((b2.min - b.min).len() < 1e-9 && (b2.max - b.max).len() < 1e-9, "{b2:?} vs {b:?}");
}

#[test]
fn mirrored_ellipse_extrusion_reverses_parameters() {
    // Extrusion (0,0,-1) flips the minor axis (extrusion × major): parameters 0..90° of the ellipse
    // centred at the origin with major (2,0) and ratio 0.5 run from (2,0) to (0,-1), not (0,1).
    let text = "0\nSECTION\n2\nENTITIES\n0\nELLIPSE\n8\n0\n10\n0\n20\n0\n11\n2\n21\n0\n40\n0.5\n41\n0\n42\n1.5707963267948966\n\
                210\n0\n220\n0\n230\n-1\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "e.dxf").unwrap();
    let b = d.extents(&Space::Model);
    for (got, want) in [(b.min.x, 0.0), (b.min.y, -1.0), (b.max.x, 2.0), (b.max.y, 0.0)] {
        assert!((got - want).abs() < 1e-6, "extents {b:?}");
    }
}

#[test]
fn mirrored_2d_polyline_extrusion_flips_x_and_bulge() {
    // R12-style 2D POLYLINE vertices are OCS like LWPOLYLINE: with extrusion (0,0,-1), OCS (1,0) is WCS
    // (-1,0) and a counter-clockwise bulge turns clockwise.
    let text = "0\nSECTION\n2\nENTITIES\n0\nPOLYLINE\n8\n0\n66\n1\n70\n0\n210\n0\n220\n0\n230\n-1\n\
                0\nVERTEX\n8\n0\n10\n1\n20\n0\n42\n1\n0\nVERTEX\n8\n0\n10\n3\n20\n0\n0\nSEQEND\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "p.dxf").unwrap();
    let p = first(&d, |k| if let EntityKind::LwPolyline(p) = k { Some(p.clone()) } else { None });
    let got: Vec<(f64, f64, f64)> = p.vertices.iter().map(|v| (v.p.x, v.p.y, v.bulge)).collect();
    assert_eq!(got, vec![(-1.0, 0.0, -1.0), (-3.0, 0.0, 0.0)]);
}

#[test]
fn mirrored_hatch_extrusion_flips_boundary() {
    // HATCH boundaries are OCS: the square (1,0)..(3,2) under extrusion (0,0,-1) lies at (-3,0)..(-1,2).
    let text = "0\nSECTION\n2\nENTITIES\n0\nHATCH\n8\n0\n10\n0\n20\n0\n30\n0\n210\n0\n220\n0\n230\n-1\n2\nSOLID\n70\n1\n71\n0\n91\n1\n\
                92\n2\n72\n0\n73\n1\n93\n4\n10\n1\n20\n0\n10\n3\n20\n0\n10\n3\n20\n2\n10\n1\n20\n2\n97\n0\n75\n0\n76\n1\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "h.dxf").unwrap();
    let b = d.extents(&Space::Model);
    for (got, want) in [(b.min.x, -3.0), (b.min.y, 0.0), (b.max.x, -1.0), (b.max.y, 2.0)] {
        assert!((got - want).abs() < 1e-9, "extents {b:?}");
    }
}

/// The model extents of a one-loop solid HATCH whose edge boundary is `edges` (group 72 onwards).
fn hatch_edge_extents(edges: &str) -> Bounds2 {
    let n = edges.matches("72\n").count();
    let text = format!(
        "0\nSECTION\n2\nENTITIES\n0\nHATCH\n8\n0\n10\n0\n20\n0\n30\n0\n210\n0\n220\n0\n230\n1\n2\nSOLID\n70\n1\n71\n0\n\
         91\n1\n92\n1\n93\n{n}\n{edges}97\n0\n75\n0\n76\n1\n98\n0\n0\nENDSEC\n0\nEOF\n"
    );
    read(text.as_bytes(), "h.dxf").unwrap().extents(&Space::Model)
}

/// Issues #492, #493, #494: a full-circle arc edge, spline edges (knots come before the control
/// points) and clockwise ellipse edges all keep their curve.
#[test]
fn hatch_edges_keep_full_circles_splines_and_clockwise_ellipses() {
    let near = |b: Bounds2, want: [f64; 4]| {
        let got = [b.min.x, b.min.y, b.max.x, b.max.y];
        assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-3), "extents {got:?}, want {want:?}");
    };
    // #492: one arc edge from 0 to 360.
    near(hatch_edge_extents("72\n2\n10\n0\n20\n0\n40\n5\n50\n0\n51\n360\n73\n1\n"), [-5.0, -5.0, 5.0, 5.0]);
    // #493: a cubic Bezier through (0,0)..(4,0) peaking at y = 3, closed by a line.
    let spline = "72\n4\n94\n3\n73\n0\n74\n0\n95\n8\n96\n4\n40\n0\n40\n0\n40\n0\n40\n0\n40\n1\n40\n1\n40\n1\n40\n1\n\
                  10\n0\n20\n0\n10\n0\n20\n4\n10\n4\n20\n4\n10\n4\n20\n0\n97\n0\n";
    near(hatch_edge_extents(&format!("{spline}72\n1\n10\n4\n20\n0\n11\n0\n21\n0\n")), [0.0, 0.0, 4.0, 3.0]);
    // #494: the clockwise half-ellipse from 0 to 180 is the lower half, closed by its diameter.
    let ellipse = |ccw| format!("72\n3\n10\n0\n20\n0\n11\n5\n21\n0\n40\n0.5\n50\n0\n51\n180\n73\n{ccw}\n72\n1\n10\n-5\n20\n0\n11\n5\n21\n0\n");
    near(hatch_edge_extents(&ellipse(0)), [-5.0, -2.5, 5.0, 0.0]);
    near(hatch_edge_extents(&ellipse(1)), [-5.0, 0.0, 5.0, 2.5]);
}

/// Issue #923: a HATCH spline edge caps its degree at 10 like the SPLINE reader does, both when the
/// knots are valid for the stated degree and when the reader falls back to the control polygon.
#[test]
fn hatch_spline_edge_caps_degree_like_spline() {
    let control: Vec<Vec2> = (0..13).map(|i| Vec2::new(f64::from(i), f64::from(i % 2) * 10.0)).collect();
    let points: String = control.iter().map(|c| format!("10\n{}\n20\n{}\n", c.x, c.y)).collect();
    let close = "72\n1\n10\n12\n20\n0\n11\n0\n21\n0\n";
    // The degree-10 curve over the same controls, which is what the capped edge must produce.
    let want = cadaddy_geom::Spline::from_control(control, 10).tessellate(1e-3);
    let (mut lo, mut hi) = (Vec2::new(f64::MAX, f64::MAX), Vec2::new(f64::MIN, f64::MIN));
    for p in &want {
        (lo, hi) = (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y)));
    }
    // Degree 12 with 13 controls: a valid knot vector has 26 knots; the second edge gives none.
    let knots = format!("{}{}", "40\n0\n".repeat(13), "40\n1\n".repeat(13));
    for (nk, knots) in [(26, knots.as_str()), (0, "")] {
        let edge = format!("72\n4\n94\n12\n73\n0\n74\n0\n95\n{nk}\n96\n13\n{knots}{points}97\n0\n{close}");
        let b = hatch_edge_extents(&edge);
        for (got, want) in [(b.min.x, lo.x), (b.min.y, lo.y), (b.max.x, hi.x), (b.max.y, hi.y)] {
            assert!((got - want).abs() < 1e-6, "extents {b:?}, want {lo:?} {hi:?} (knots {nk})");
        }
    }
}

#[test]
fn mirrored_text_extrusion_keeps_its_footprint() {
    // TEXT at OCS (-10,5) under extrusion (0,0,-1) starts at WCS (10,5) and runs towards -x (with
    // mirrored glyphs). Drawn readable, it becomes right-justified at (10,5) with the same footprint.
    let text = "0\nSECTION\n2\nENTITIES\n0\nTEXT\n8\n0\n10\n-10\n20\n5\n40\n1\n1\nAB\n210\n0\n220\n0\n230\n-1\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "t.dxf").unwrap();
    let t = first(&d, |k| if let EntityKind::Text(t) = k { Some(t.clone()) } else { None });
    assert_eq!(t.halign, HAlign::Right);
    assert!(t.rotation.abs() < 1e-12, "{}", t.rotation);
    let a = t.align_pt.expect("right-justified text has an alignment point");
    assert!((a.x - 10.0).abs() < 1e-9 && (a.y - 5.0).abs() < 1e-9, "{a:?}");
    let list = cadaddy_render::build(&d, &Space::Model, &cadaddy_render::Options::default());
    assert!((list.bounds.max.x - 10.0).abs() < 1e-6 && list.bounds.min.x < 9.5, "drawn left of (10,5): {:?}", list.bounds);
}

#[test]
fn mirrored_mtext_extrusion_keeps_its_footprint() {
    // MTEXT at (0,0) with direction (1,0), top-left attachment and extrusion (0,0,-1): the line height
    // runs along extrusion × direction = (0,-1), so the text box lies above the insertion point
    // (glyphs upside down). Drawn readable: turned round, top-right attachment, same box.
    let text =
        "0\nSECTION\n2\nENTITIES\n0\nMTEXT\n8\n0\n10\n0\n20\n0\n40\n1\n71\n1\n1\nAB\n11\n1\n21\n0\n210\n0\n220\n0\n230\n-1\n0\nENDSEC\n0\nEOF\n";
    let d = read(text.as_bytes(), "mt.dxf").unwrap();
    let t = first(&d, |k| if let EntityKind::MText(t) = k { Some(t.clone()) } else { None });
    assert_eq!(t.attach, 3);
    assert!((t.rotation - std::f64::consts::PI).abs() < 1e-12, "{}", t.rotation);
    let b = cadaddy_render::build(&d, &Space::Model, &cadaddy_render::Options::default()).bounds;
    assert!(b.min.x > -0.2 && b.max.x > 0.5 && b.min.y > -0.2 && b.max.y > 0.5, "box right of and above (0,0): {b:?}");
}

// --- SVG import ---

/// One 20mm×10mm page whose user units are millimetres; the reader flips Y, so a point at
/// SVG y lands at `10 - y` in the drawing.
const SVG_PAGE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">"#;

fn kinds(d: &Drawing) -> Vec<&'static str> {
    d.model.iter().map(|e| e.kind.type_name()).collect()
}

fn gzip_of(data: &[u8]) -> Vec<u8> {
    let mut crc: u32 = 0xffff_ffff;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320u32 & 0u32.wrapping_sub(crc & 1));
        }
    }
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    out.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(data, 6));
    out.extend_from_slice(&(!crc).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

#[test]
fn svg_shapes_become_entities_in_millimetres() {
    let svg = format!(
        "{SVG_PAGE}<rect x=\"1\" y=\"1\" width=\"4\" height=\"3\"/><circle cx=\"10\" cy=\"5\" r=\"2\"/>\
         <ellipse cx=\"10\" cy=\"5\" rx=\"4\" ry=\"2\"/><line x1=\"0\" y1=\"0\" x2=\"20\" y2=\"10\"/>\
         <polyline points=\"0,0 5,0 5,5\"/><polygon points=\"0,0 2,0 1,1\"/></svg>"
    );
    let d = read(svg.as_bytes(), "shapes.svg").unwrap();
    assert_eq!(kinds(&d), ["Polyline", "Circle", "Ellipse", "Line", "Polyline", "Polyline"]);
    let r = first(&d, |k| if let EntityKind::LwPolyline(p) = k { Some(p.clone()) } else { None });
    assert!(r.closed);
    let got: Vec<Vec2> = r.vertices.iter().map(|v| v.p).collect();
    let want = [Vec2::new(1.0, 9.0), Vec2::new(5.0, 9.0), Vec2::new(5.0, 6.0), Vec2::new(1.0, 6.0)];
    for (g, w) in got.iter().zip(want.iter()) {
        assert!((*g - *w).len() < 1e-9, "{g:?} vs {w:?}");
    }
    let c = first(&d, |k| if let EntityKind::Circle(c) = k { Some(c.clone()) } else { None });
    assert!((c.radius - 2.0).abs() < 1e-9 && (c.center.x - 10.0).abs() < 1e-9 && (c.center.y - 5.0).abs() < 1e-9, "{c:?}");
    let e = first(&d, |k| if let EntityKind::Ellipse(e) = k { Some(e.clone()) } else { None });
    let major = Vec2::new(e.major.x - e.center.x, e.major.y - e.center.y);
    assert!((major.len() - 4.0).abs() < 1e-9 && (e.ratio - 0.5).abs() < 1e-9, "{e:?}");
    let l = first(&d, |k| if let EntityKind::Line(l) = k { Some(l.clone()) } else { None });
    assert!((l.a.y - 10.0).abs() < 1e-9 && (l.b.y).abs() < 1e-9, "{l:?}");
}

#[test]
fn svg_path_lines_curves_and_arcs() {
    let svg = format!("{SVG_PAGE}<path d=\"M1 1 L5 1 C6 1 7 2 8 3\"/><path d=\"M0 0 A5 5 0 0 1 10 0 Z\"/></svg>");
    let d = read(svg.as_bytes(), "paths.svg").unwrap();
    assert_eq!(kinds(&d), ["Polyline", "Spline", "Polyline"]);
    let line_run = first(&d, |k| if let EntityKind::LwPolyline(p) = k { Some(p.clone()) } else { None });
    assert!(!line_run.closed && line_run.vertices.len() == 2, "{line_run:?}");
    let spline = first(&d, |k| if let EntityKind::Spline(s) = k { Some(s.clone()) } else { None });
    assert!(spline.is_valid(), "{spline:?}");
    let arc = d
        .model
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) if p.vertices.first().is_some_and(|v| v.bulge != 0.0) => Some(p.clone()),
            _ => None,
        })
        .expect("an arc becomes a bulge vertex");
    assert!(arc.closed && arc.vertices.len() == 2, "{arc:?}");
    let bulge = arc.vertices[0].bulge;
    assert!((bulge.abs() - 1.0).abs() < 1e-6, "semicircle bulge is ±1, got {bulge}");
}

#[test]
fn svg_group_transforms_apply() {
    let svg = format!("{SVG_PAGE}<g transform=\"translate(5,2)\"><line x1=\"0\" y1=\"0\" x2=\"10\" y2=\"0\"/></g></svg>");
    let d = read(svg.as_bytes(), "t.svg").unwrap();
    let l = first(&d, |k| if let EntityKind::Line(l) = k { Some(l.clone()) } else { None });
    assert!((l.a - Vec3::new(5.0, 8.0, 0.0)).len() < 1e-9, "{l:?}");
    assert!((l.b - Vec3::new(15.0, 8.0, 0.0)).len() < 1e-9, "{l:?}");
}

/// The geometry of everything read, for comparing two readings of one drawing.
fn geometry(d: &Drawing) -> String {
    format!("{:?}", d.model.iter().map(|e| &e.kind).collect::<Vec<_>>())
}

/// `transform` on a shape element (SVG 1.1 §7.5, every graphics element takes one) maps it as
/// the same transform on a group around it would: for every shape kind, composed after the
/// parent group's, and not passed on to the next sibling.
#[test]
fn svg_element_transforms_apply_like_a_group_around_the_element() {
    let read_svg = |body: &str| read(format!("{SVG_PAGE}{body}</svg>").as_bytes(), "t.svg").unwrap();
    let shapes = [
        r#"<rect x="1" y="1" width="4" height="3"/>"#,
        r#"<circle cx="5" cy="5" r="2"/>"#,
        r#"<ellipse cx="5" cy="5" rx="3" ry="1"/>"#,
        r#"<line x1="0" y1="0" x2="4" y2="2"/>"#,
        r#"<polyline points="0,0 2,0 2,2"/>"#,
        r#"<polygon points="0,0 2,0 1,1"/>"#,
        r#"<path d="M1 1 L4 1 A2 2 0 0 1 6 3 C7 3 8 4 8 5"/>"#,
    ];
    for t in ["translate(5,2)", "rotate(30 5 5)", "scale(2,1)", "skewX(20)", "matrix(1 0.2 0 1 3 -1)"] {
        for shape in shapes {
            let on_element = shape.replacen("/>", &format!(r#" transform="{t}"/>"#), 1);
            let in_group = format!(r#"<g transform="{t}">{shape}</g>"#);
            assert_eq!(geometry(&read_svg(&on_element)), geometry(&read_svg(&in_group)), "{t} on {shape}");
        }
    }
    // A rotated circle stays a circle; a skewed one is an ellipse.
    assert_eq!(kinds(&read_svg(r#"<circle cx="5" cy="5" r="2" transform="rotate(30)"/>"#)), ["Circle"]);
    assert_eq!(kinds(&read_svg(r#"<circle cx="5" cy="5" r="2" transform="skewX(20)"/>"#)), ["Ellipse"]);
    // Inside a group: the group's transform, then the element's.
    let nested = read_svg(r#"<g transform="scale(2)"><line x1="0" y1="0" x2="1" y2="0" transform="translate(1,0)"/></g>"#);
    let both = read_svg(r#"<g transform="scale(2)"><g transform="translate(1,0)"><line x1="0" y1="0" x2="1" y2="0"/></g></g>"#);
    assert_eq!(geometry(&nested), geometry(&both));
    // Written with an end tag too, and the next sibling keeps its own place.
    let d = read_svg(r#"<line x1="0" y1="0" x2="1" y2="0" transform="translate(5,0)"></line><line x1="0" y1="0" x2="1" y2="0"/>"#);
    let lines: Vec<Line> = d.model.iter().filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some(l.clone()) } else { None }).collect();
    assert_eq!(lines.len(), 2);
    assert!((lines[0].a - Vec3::new(5.0, 10.0, 0.0)).len() < 1e-9, "{:?}", lines[0]);
    assert!((lines[1].a - Vec3::new(0.0, 10.0, 0.0)).len() < 1e-9, "{:?}", lines[1]);
}

#[test]
fn svg_viewbox_scaling_and_mm_units() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 200 100"><circle cx="100" cy="50" r="50"/></svg>"#;
    let d = read(svg.as_bytes(), "vb.svg").unwrap();
    let c = first(&d, |k| if let EntityKind::Circle(c) = k { Some(c.clone()) } else { None });
    assert!((c.radius - 5.0).abs() < 1e-9, "{c:?}");
    assert!((c.center.x - 10.0).abs() < 1e-9 && (c.center.y - 5.0).abs() < 1e-9, "{c:?}");
}

#[test]
fn svg_viewbox_with_px_or_unitless_root_size_uses_reference_pixel() {
    for w in ["800", "800px"] {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="600" viewBox="0 0 400 300"><line x1="0" y1="0" x2="400" y2="0"/></svg>"#
        );
        let d = read(svg.as_bytes(), "vb.svg").unwrap();
        let l = first(&d, |k| if let EntityKind::Line(l) = k { Some(l.clone()) } else { None });
        assert!((l.b.x - 800.0 * 25.4 / 96.0).abs() < 1e-9, "{w}: {l:?}");
    }
}

#[test]
fn svg_inkscape_layers_are_kept() {
    let svg = format!(
        "{SVG_PAGE}<g inkscape:groupmode=\"layer\" inkscape:label=\"Cut\"><rect x=\"0\" y=\"0\" width=\"2\" height=\"2\"/></g>\
         <g inkscape:groupmode=\"layer\" inkscape:label=\"Engrave\"><circle cx=\"5\" cy=\"5\" r=\"1\"/></g></svg>",
        SVG_PAGE = SVG_PAGE.replace("<svg ", "<svg xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" ")
    );
    let d = read(svg.as_bytes(), "layers.svg").unwrap();
    let layers: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
    assert!(layers.contains(&"Cut") && layers.contains(&"Engrave"), "{layers:?}");
    let per_layer = |name: &str| d.model.iter().filter(|e| e.common.layer == name).count();
    assert_eq!(per_layer("Cut"), 1);
    assert_eq!(per_layer("Engrave"), 1);
}

#[test]
fn svg_hidden_and_defs_subtrees_are_skipped() {
    let svg = format!(
        "{SVG_PAGE}<defs><rect x=\"0\" y=\"0\" width=\"9\" height=\"9\"/></defs><text x=\"0\" y=\"0\">hi</text>\
         <rect x=\"0\" y=\"0\" width=\"1\" height=\"1\" display=\"none\"/><rect x=\"0\" y=\"0\" width=\"1\" height=\"1\" style=\"fill:red;display:none\"/>\
         <rect x=\"1\" y=\"1\" width=\"2\" height=\"2\"/></svg>"
    );
    let d = read(svg.as_bytes(), "skip.svg").unwrap();
    assert_eq!(kinds(&d), ["Text", "Polyline"]);
}

#[test]
fn svgz_gunzips_to_the_same_drawing() {
    let svg = format!("{SVG_PAGE}<rect x=\"1\" y=\"1\" width=\"4\" height=\"3\"/></svg>");
    let plain = read(svg.as_bytes(), "a.svg").unwrap();
    let packed = read(&gzip_of(svg.as_bytes()), "a.svgz").unwrap();
    assert_eq!(kinds(&plain), kinds(&packed));
    assert_eq!(plain.model.iter().map(|e| &e.kind).collect::<Vec<_>>(), packed.model.iter().map(|e| &e.kind).collect::<Vec<_>>());
}

#[test]
fn svg_read_dispatches_by_extension() {
    let svg = format!("{SVG_PAGE}<circle cx=\"5\" cy=\"5\" r=\"1\"/></svg>");
    assert!(read(svg.as_bytes(), "a.svg").is_ok());
    assert!(read(&gzip_of(svg.as_bytes()), "a.svgz").is_ok());
}

#[test]
fn svg_hostile_input_errors_without_panicking() {
    let deep = format!("{SVG_PAGE}{}<line x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"/>{}</svg>", "<g>".repeat(200), "</g>".repeat(200));
    for (bytes, name) in [
        (b"not xml at all".to_vec(), "a.svg"),
        (Vec::new(), "a.svg"),
        (b"<svg><rect x=\"1e309\" width=\"NaN\" height=\"inf\"/></svg>".to_vec(), "a.svg"),
        (deep.clone().into_bytes(), "a.svg"),
        (b"<svg><path d=\"M0 0 X5 5\"/></svg>".to_vec(), "a.svg"),
        (b"<svg><path d=\"M0 0 L\"/></svg>".to_vec(), "a.svg"),
        (b"<svg><path d=\"M0 0 A1 1 0 5 1 2 2\"/></svg>".to_vec(), "a.svg"),
        (b"<svg><polyline points=\"1 2 3\"/></svg>".to_vec(), "a.svg"),
        (b"<svg><g transform=\"bogus(1)\"><rect width=\"1\" height=\"1\"/></g></svg>".to_vec(), "a.svg"),
        (vec![0x1f, 0x8b, 8, 0, b'j', b'u', b'n', b'k', 0, 0, 0, 0, 0, 0, 0, 0], "a.svgz"),
        (vec![0xff, 0xfe, 0x00, 0x01, 0x02, 0x03], "a.svg"),
    ] {
        let _ = read(&bytes, name);
    }
    let deep = read(deep.as_bytes(), "a.svg");
    assert!(deep.is_err(), "200 nested groups are refused, not walked");
}

#[test]
fn svg_no_geometry_yields_an_empty_drawing() {
    let svg = format!("{SVG_PAGE}</svg>");
    let d = read(svg.as_bytes(), "empty.svg").unwrap();
    assert!(kinds(&d).is_empty());
}

/// An application data group inside a kept XRECORD — the AcDs thumbnail schema's
/// `{ATTRRECORD 341 h 2 name 280 1 291 1 ATTRRECORD}` — is written back as read. It used to be
/// collapsed into a handle list: the handle came out under group 291 (a bool) and the name and
/// flags were dropped, which strict DXF readers (ezdxf) reject outright.
#[test]
fn kept_xrecord_application_group_roundtrips_as_read() {
    let dxf = "0\nSECTION\n2\nOBJECTS\n\
0\nDICTIONARY\n5\nC\n330\n0\n100\nAcDbDictionary\n3\nTD_SCHEMA\n350\n20\n\
0\nXRECORD\n5\n20\n330\nC\n100\nAcDbXrecord\n280\n1\n1\nAcDb_Thumbnail_Schema\n\
102\n{ATTRRECORD\n341\n21\n2\nAcDbDs::TreatedAsObjectData\n280\n1\n291\n1\n102\nATTRRECORD}\n\
0\nXRECORD\n5\n21\n330\n20\n100\nAcDbXrecord\n280\n1\n1\nTarget\n\
0\nENDSEC\n0\nEOF\n";
    let d = read_dxf(dxf.as_bytes()).expect("read");
    let out = write_dxf(&d);
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let at = lines.iter().position(|l| *l == "{ATTRRECORD").expect("group kept");
    // The group keeps its own shape: a reference under 341, then the name, flag and bool.
    assert_eq!(lines[at + 1], "341", "reference group code: {:?}", &lines[at..at + 12]);
    assert!(lines[at + 2] != "0" && !lines[at + 2].is_empty());
    assert_eq!(&lines[at + 3..at + 5], &["2", "AcDbDs::TreatedAsObjectData"]);
    assert_eq!(&lines[at + 5..at + 7], &["280", "1"]);
    assert_eq!(&lines[at + 7..at + 9], &["291", "1"]);
    assert_eq!(&lines[at + 9..at + 11], &["102", "ATTRRECORD}"]);
    // And no handle is written under a bool code anywhere.
    assert!(!out.contains("291\n2"), "no handle may be written under a bool code");
}

// ---------- plot transparency ----------

/// A black line under a red solid at `percent` transparency (drawn after it, so on top).
fn transparent_over_line(percent: u8) -> Drawing {
    let mut d = Drawing::new_metric();
    d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(-10.0, 30.0, 0.0), b: Vec3::new(110.0, 30.0, 0.0) })).unwrap();
    let corners = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 0.0, 0.0), Vec3::new(0.0, 60.0, 0.0), Vec3::new(100.0, 60.0, 0.0)];
    let red = Common { color: Color::Index(1), transparency: Transparency::Percent(percent), ..Common::default() };
    d.add(&Space::Model, red, EntityKind::Solid(Solid { corners })).unwrap();
    d
}

#[test]
fn pdf_plots_transparency_only_when_asked() {
    let d = transparent_over_line(50);
    let opts = |extra: serde_json::Value| {
        let mut o = serde_json::json!({"paper": "A4", "compress": false});
        if let (Some(o), Some(e)) = (o.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        o
    };
    let on = plot(&d, &Space::Model, &opts(serde_json::json!({"plotTransparency": true}))).unwrap();
    let content = check_pdf(&on);
    let text = String::from_utf8_lossy(&on).to_string();
    assert!(text.contains("/ExtGState << /T50 << /Type /ExtGState /CA 0.5 /ca 0.5 >> >>"), "{text}");
    // The line is opaque, the solid at half alpha.
    assert!(content.contains("/T50 gs\n1 0 0 rg"), "{content}");
    // Off (the default, and explicitly): no graphics states, and the same bytes either way.
    let off = plot(&d, &Space::Model, &opts(serde_json::json!({}))).unwrap();
    assert_eq!(off, plot(&d, &Space::Model, &opts(serde_json::json!({"plotTransparency": false}))).unwrap());
    let off_text = String::from_utf8_lossy(&off).to_string();
    assert!(!off_text.contains("ExtGState") && !off_text.contains(" gs\n"));
    // On, but nothing transparent: the same bytes as off.
    let opaque = transparent_over_line(0);
    assert_eq!(
        plot(&opaque, &Space::Model, &opts(serde_json::json!({"plotTransparency": true}))).unwrap(),
        plot(&opaque, &Space::Model, &opts(serde_json::json!({}))).unwrap()
    );
    // A hostile flag is ignored (off).
    assert_eq!(plot(&d, &Space::Model, &opts(serde_json::json!({"plotTransparency": "yes"}))).unwrap(), off);
}

#[test]
fn layout_page_setup_plot_transparency_is_used() {
    let mut d = transparent_over_line(90);
    let paper = Space::Paper(d.layouts[0].name.clone());
    let corners = [Vec3::new(1.0, 1.0, 0.0), Vec3::new(5.0, 1.0, 0.0), Vec3::new(1.0, 4.0, 0.0), Vec3::new(5.0, 4.0, 0.0)];
    let faint = Common { color: Color::Index(5), transparency: Transparency::Percent(90), ..Common::default() };
    d.add(&paper, faint, EntityKind::Solid(Solid { corners })).unwrap();
    let raw = serde_json::json!({"compress": false});
    assert!(!String::from_utf8_lossy(&plot(&d, &paper, &raw).unwrap()).contains("ExtGState"));
    d.layouts[0].page.plot_transparency = true;
    let text = String::from_utf8_lossy(&plot(&d, &paper, &raw).unwrap()).to_string();
    assert!(text.contains("/T90 << /Type /ExtGState /CA 0.1 /ca 0.1 >>"), "{text}");
    // The plot's own option wins over the page setup.
    let off = serde_json::json!({"compress": false, "plotTransparency": false});
    assert!(!String::from_utf8_lossy(&plot(&d, &paper, &off).unwrap()).contains("ExtGState"));
}

#[test]
fn png_and_svg_plots_blend_transparency_when_asked() {
    let d = transparent_over_line(50);
    let png = |on: Option<bool>| {
        let mut o = serde_json::json!({"output": "png", "resolution": 50, "width": 210, "height": 297, "landscape": true});
        if let (Some(on), Some(o)) = (on, o.as_object_mut()) {
            o.insert("plotTransparency".into(), serde_json::json!(on));
        }
        plotter::plot(&d, &Space::Model, &o).unwrap()
    };
    let decode = |bytes: &[u8]| tiny_skia::Pixmap::decode_png(bytes).unwrap();
    // The centre of the sheet is inside the solid (the drawing is fitted to the paper).
    let centre = |pm: &tiny_skia::Pixmap| {
        let c = pm.pixel(pm.width() / 2, pm.height() / 2 + 20).unwrap();
        (c.red(), c.green(), c.blue())
    };
    assert_eq!(centre(&decode(&png(None))), (255, 0, 0), "off: opaque red");
    assert_eq!(png(None), png(Some(false)));
    let (r, g, b) = centre(&decode(&png(Some(true))));
    assert!(r == 255 && g.abs_diff(127) <= 2 && b.abs_diff(127) <= 2, "half red on white paper: {:?}", (r, g, b));
    let svg = |on: bool| {
        let o = serde_json::json!({"output": "svg", "plotTransparency": on});
        String::from_utf8(plotter::plot(&d, &Space::Model, &o).unwrap()).unwrap()
    };
    assert!(svg(true).contains(r##"fill="#ff0000" opacity="0.50""##), "{}", svg(true));
    assert!(!svg(false).contains("opacity"));
}

#[test]
fn view_exports_draw_transparency() {
    let d = transparent_over_line(50);
    let svg = String::from_utf8(write(&d, "a.svg").unwrap()).unwrap();
    assert!(svg.contains(r#"opacity="0.50""#));
    assert_ne!(write(&d, "a.png").unwrap(), write(&transparent_over_line(0), "a.png").unwrap());
}

#[test]
fn pdf_strokes_overlapping_transparent_objects_one_by_one() {
    // Two crossing lines, ByLayer on layer `layer_t` percent transparent.
    let crossing = |layer_t: u8| {
        let mut d = Drawing::new_metric();
        d.layers.push(Layer { name: "Glass".into(), color: Color::Index(5), transparency: layer_t, ..Layer::default() });
        let on = || Common { layer: "Glass".into(), ..Common::default() };
        d.add(&Space::Model, on(), EntityKind::Line(Line { a: Vec3::new(0.0, 0.0, 0.0), b: Vec3::new(100.0, 100.0, 0.0) })).unwrap();
        d.add(&Space::Model, on(), EntityKind::Line(Line { a: Vec3::new(0.0, 100.0, 0.0), b: Vec3::new(100.0, 0.0, 0.0) })).unwrap();
        d
    };
    let content = |d: &Drawing, on: bool| {
        check_pdf(&plot(d, &Space::Model, &serde_json::json!({"paper": "A4", "compress": false, "plotTransparency": on})).unwrap())
    };
    // 50 %: each line is its own stroke, so they build up where they cross.
    let glass = content(&crossing(50), true);
    assert!(glass.contains("/T50 gs"), "{glass}");
    assert_eq!(glass.matches("S\n").count(), 2, "{glass}");
    // Opaque: one path as before, whether the option is on or off.
    let opaque = content(&crossing(0), true);
    assert_eq!(opaque.matches("S\n").count(), 1, "{opaque}");
    assert_eq!(opaque, content(&crossing(0), false));
    // Transparency off: the transparent layer plots as before too.
    assert_eq!(content(&crossing(50), false), opaque);
}

#[test]
fn pdf_strokes_each_transparent_primitive_inside_a_block() {
    // One block reference whose two children cross: they share the reference's handle.
    let crossing_block = |t: u8| {
        let mut d = Drawing::new_metric();
        let mut blk = Block::new("X");
        for (i, (a, b)) in [((0.0, 0.0), (100.0, 100.0)), ((0.0, 100.0), (100.0, 0.0))].into_iter().enumerate() {
            let line = Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) };
            let mut e = Entity::new(Handle(i as u64 + 1), EntityKind::Line(line));
            e.common = Common { color: Color::Index(1), transparency: Transparency::ByBlock, ..Common::default() };
            blk.entities.push(e);
        }
        d.blocks.insert("X".into(), std::sync::Arc::new(blk));
        let ins = Insert {
            block: "X".into(),
            insert: Vec3::ZERO,
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, Common { transparency: Transparency::Percent(t), ..Common::default() }, EntityKind::Insert(ins)).unwrap();
        d
    };
    let content = |d: &Drawing, on: bool| {
        check_pdf(&plot(d, &Space::Model, &serde_json::json!({"paper": "A4", "compress": false, "plotTransparency": on})).unwrap())
    };
    let half = content(&crossing_block(50), true);
    assert!(half.contains("/T50 gs"), "{half}");
    assert_eq!(half.matches("S\n").count(), 2, "{half}");
    // Opaque: one path, the same with the option on or off.
    let opaque = content(&crossing_block(0), true);
    assert_eq!(opaque.matches("S\n").count(), 1, "{opaque}");
    assert_eq!(opaque, content(&crossing_block(0), false));
    assert_eq!(content(&crossing_block(50), false), opaque);
}

#[test]
fn foreign_table_reads_cell_text_height_and_keeps_style_scale() {
    // A table from another writer: no CADaddy xdata; cell 1 sets 140 before its value block
    // (the cell's text height), cell 2 only has a 140 inside the value block (a number).
    let dxf = "0\nSECTION\n2\nENTITIES\n0\nACAD_TABLE\n100\nAcDbTable\n91\n1\n92\n2\n141\n300\n142\n900\n142\n900\n\
        171\n1\n140\n150\n301\nCELL_VALUE\n1\nA\n304\nACVALUE_END\n\
        171\n1\n301\nCELL_VALUE\n140\n42\n1\nB\n304\nACVALUE_END\n0\nENDSEC\n0\nEOF\n";
    let d = read_dxf(dxf.as_bytes()).unwrap();
    let t = first(&d, |k| if let EntityKind::Table(x) = k { Some(x.clone()) } else { None });
    assert_eq!(t.cells[0][0].text_height, Some(150.0));
    assert_eq!(t.cells[0][1].text_height, None);
    // No scale of its own: the table takes its style's height.
    assert_eq!(t.text_height, TableStyle::default().text_height);
    // Written back and read again.
    let back = roundtrip(&d);
    let t2 = first(&back, |k| if let EntityKind::Table(x) = k { Some(x.clone()) } else { None });
    assert_eq!(t2.cells[0][0].text_height, Some(150.0));
    assert_eq!(t2.cells[0][1].text_height, None);
}

/// MTEXT's searchable copy reads as the text does: no paragraph or formatting codes
/// (REPORT-0.7.8-battle #15).
#[test]
fn mtext_plots_with_a_hidden_copy_without_its_codes() {
    let mut d = Drawing::new_imperial();
    let m = MText {
        background: None,
        insert: Vec3::new(10.0, 40.0, 0.0),
        height: 2.5,
        width: 80.0,
        attach: 1,
        rotation: 0.0,
        style: "Standard".into(),
        contents: "GENERAL NOTES:\\P1. ALL {\\LRECEPTACLES\\l} \\H1.5x;20%%d\\PSEE \\S1/2;".into(),
        line_spacing: 1.0,
        line_spacing_exact: false,
        columns: None,
    };
    let _ = d.add(&Space::Model, Common::default(), EntityKind::MText(m));
    let bytes = crate::pdf::plot(&d, &Space::Model, &serde_json::json!({"compress": false})).unwrap();
    let (back, _) = crate::pdf_read::read_json(&bytes, &serde_json::json!({})).unwrap();
    let words: Vec<String> = back
        .model
        .iter()
        .filter(|e| e.common.layer == crate::pdf_read::HIDDEN_TEXT_LAYER)
        .filter_map(|e| if let EntityKind::Text(t) = &e.kind { Some(t.value.clone()) } else { None })
        .collect();
    // A hidden copy per line, each where its line is drawn (a reader finds the words there).
    assert_eq!(words, vec!["GENERAL NOTES:".to_string(), "1. ALL RECEPTACLES 20°".to_string(), "SEE 1/2".to_string()]);
}

#[test]
fn stroke_font_text_plots_with_a_hidden_searchable_copy() {
    let mut d = Drawing::new_imperial();
    let text = Text {
        insert: Vec3::new(10.0, 10.0, 0.0),
        align_pt: None,
        height: 2.5,
        value: "ROOM (101) \\ ÉTÉ".into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::Left,
        valign: VAlign::Baseline,
    };
    let _ = d.add(&Space::Model, Common::default(), EntityKind::Text(text));
    let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(0.0, 0.0, 0.0), b: Vec3::new(40.0, 20.0, 0.0) }));
    let bytes = crate::pdf::plot(&d, &Space::Model, &serde_json::json!({"compress": false})).unwrap();
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("3 Tr /FW") && raw.contains("/BaseFont /Helvetica"), "a hidden copy in the standard font");
    let (back, _) = crate::pdf_read::read_json(&bytes, &serde_json::json!({})).unwrap();
    let words: Vec<String> = back
        .model
        .iter()
        .filter(|e| e.common.layer == crate::pdf_read::HIDDEN_TEXT_LAYER)
        .filter_map(|e| if let EntityKind::Text(t) = &e.kind { Some(t.value.clone()) } else { None })
        .collect();
    assert_eq!(words, vec!["ROOM (101) \\ ÉTÉ".to_string()], "read back, escapes and Latin-1 intact");
}

#[test]
fn walkthrough_packages_open_as_their_drawing() {
    let mut d = Drawing::new_imperial();
    d.model.push(Entity::new(Handle(0x200), EntityKind::Line(Line { a: Vec3::default(), b: Vec3 { x: 10.0, y: 0.0, z: 0.0 } })));
    d.building_spec = Some(r#"{"version":1,"levels":[{"name":"L1","elevation_ft":0,"height_ft":10}]}"#.into()).into();
    let bytes = write(&d, "tour.cdywalk").unwrap();
    assert!(cadaddy_walk3d::package::is_package(&bytes));
    let p = cadaddy_walk3d::package::Package::decode(&bytes).unwrap();
    assert_eq!(p.files.first().map(|f| f.0.as_str()), Some("manifest.json"));
    assert!(p.get("model.glb").is_some_and(|g| g.starts_with(b"glTF")));
    assert!(p.get("spec.json").is_some());
    let back = read(&bytes, "anything").unwrap();
    assert_eq!(back.model.len(), 1);
    assert!(back.building_spec.as_deref().is_some_and(|s| s.contains("\"L1\"")), "the spec comes back");
    // Damage is an error, not a guess.
    assert!(read(&bytes[..bytes.len() - 3], "x.cdywalk").is_err());
}

/// A large DXF's objects are parsed on all cores (Q112): the result is the same as reading them
/// one by one — every object, in order, with POLYLINE vertices merged into their polyline.
#[test]
fn a_large_dxf_reads_every_object_in_order() {
    let mut d = Drawing::new_metric();
    for i in 0..3000 {
        let x = f64::from(i);
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(x, 5.0, 0.0) })).unwrap();
        let points = vec![Vec3::new(x, 0.0, 1.0), Vec3::new(x, 1.0, 2.0), Vec3::new(x, 2.0, x)];
        d.add(&Space::Model, Common::default(), EntityKind::Polyline3d(Polyline3d { points, closed: i % 2 == 0 })).unwrap();
        d.add(
            &Space::Model,
            Common { layer: format!("L{}", i % 7).into(), ..Common::default() },
            EntityKind::Circle(Circle { center: Vec3::new(x, 9.0, 0.0), radius: 1.0 + x }),
        )
        .unwrap();
    }
    let back = read_dxf(write_dxf(&d).as_bytes()).unwrap();
    let kinds = |d: &Drawing| d.model.iter().map(|e| (e.kind.clone(), e.common.layer.clone())).collect::<Vec<_>>();
    assert_eq!(back.model.len(), 9000);
    assert_eq!(kinds(&back), kinds(&d));
}

/// The drawing's spelling dictionary (DCTMAIN) survives DXF, .cdy and DWG (Q146).
#[test]
fn the_spelling_dictionary_choice_survives_saving() {
    let mut d = Drawing::new_metric();
    d.header.set_str("DCTMAIN", "de");
    for name in ["x.dxf", "x.cdy", "x.dwg"] {
        let back = read(&write(&d, name).unwrap(), name).unwrap();
        assert_eq!(back.header.get("DCTMAIN").and_then(HVal::as_str), Some("de"), "{name}");
    }
    // None chosen: nothing written.
    assert!(!write_dxf(&Drawing::new_metric()).contains("CADADDY_DCTMAIN"));
}

#[test]
fn project_rules_roundtrip_in_dxf() {
    use cadaddy_doc::projrules::{RuleDomain, RuleValue, SourceTier};
    let mut d = Drawing::new_imperial();

    d.project_rules.label = "Sample Tower".to_string();
    d.project_rules.set(
        RuleDomain::MountingHeight,
        "receptacle/general",
        RuleValue::new("18\"").with_source("NEC 210.52").with_tier(SourceTier::Spec),
        "standard height",
    );
    d.project_rules.set(RuleDomain::WiringMethod, "general", RuleValue::new("MC cable").with_tier(SourceTier::ProjectRule), "project default");
    d.project_rules.set(RuleDomain::Clearance, "panel_front", RuleValue::new("36\"").with_source("NEC 110.26").with_tier(SourceTier::Spec), "");

    let text = write_dxf(&d);
    assert!(text.contains("CADADDY_PROJRULES"));

    let back = read_dxf(text.as_bytes()).unwrap();
    assert_eq!(back.project_rules.label, "Sample Tower");
    assert_eq!(back.project_rules.rules.len(), 3);

    let resolved = back.project_rules.resolve(RuleDomain::MountingHeight, "receptacle/general");
    assert!(resolved.is_some());
    let r = resolved.unwrap();
    assert_eq!(r.value, "18\"");
    assert_eq!(r.tier, SourceTier::Spec);
    assert_eq!(r.source, "NEC 210.52");

    let wiring = back.project_rules.resolve(RuleDomain::WiringMethod, "general").unwrap();
    assert_eq!(wiring.value, "MC cable");

    // No rules → no record written.
    assert!(!write_dxf(&Drawing::new_imperial()).contains("CADADDY_PROJRULES"));

    // DXF → DXF round-trip.
    let rt = roundtrip(&back);
    assert_eq!(rt.project_rules.rules.len(), 3);
    assert_eq!(rt.project_rules.label, "Sample Tower");
}

/// MUST 4: IFC export writes CaDaddy_Spec, Pset_ManufacturerTypeInformation and source/confidence.
#[test]
fn bim_spec_ifc_psets() {
    use cadaddy_doc::bimspec::{self, BimType, Confidence, SpecField};
    let mut d = Drawing::new_imperial();
    // Set building spec so IFC export can write.
    d.building_spec = Some(r#"{"version":1,"levels":[{"name":"Level 1","elevation":0}]}"#.into()).into();
    // Create a type with manufacturer + catalog + sourced field.
    let mut h = BimType::new("H");
    h.category = "luminaire".into();
    h.set_field("manufacturer", SpecField::new("Lithonia").with_source("spec 26 51 13 p.4"));
    h.set_field("catalogNumber", SpecField::new("2GTL4 4400LM").with_source("submittal p.2").with_confidence(Confidence::Stated));
    h.set_field("volts", SpecField::new("120/277").with_confidence(Confidence::Inferred));
    d.bim_types.set(h);
    // Create two simple box meshes and assign them BIM type H.
    let box_mesh = |x: f64| Mesh {
        vertices: vec![
            Vec3::new(x, 0.0, 0.0),
            Vec3::new(x + 2.0, 0.0, 0.0),
            Vec3::new(x + 2.0, 2.0, 0.0),
            Vec3::new(x, 2.0, 0.0),
            Vec3::new(x, 0.0, 2.0),
            Vec3::new(x + 2.0, 0.0, 2.0),
            Vec3::new(x + 2.0, 2.0, 2.0),
            Vec3::new(x, 2.0, 2.0),
        ],
        faces: vec![
            MeshFace { v: vec![0, 1, 2, 3], hidden: 0 },
            MeshFace { v: vec![4, 5, 6, 7], hidden: 0 },
            MeshFace { v: vec![0, 1, 5, 4], hidden: 0 },
            MeshFace { v: vec![2, 3, 7, 6], hidden: 0 },
            MeshFace { v: vec![0, 3, 7, 4], hidden: 0 },
            MeshFace { v: vec![1, 2, 6, 5], hidden: 0 },
        ],
        kind: MeshKind::default(),
    };
    let xdata = bimspec::type_mark_xdata("H");
    let c1 = Common { xdata: xdata.clone().into(), ..Common::default() };
    let c2 = Common { xdata: xdata.into(), ..Common::default() };
    d.add(&Space::Model, c1, EntityKind::Mesh(box_mesh(0.0))).unwrap();
    d.add(&Space::Model, c2, EntityKind::Mesh(box_mesh(10.0))).unwrap();
    // Write IFC.
    let ifc_bytes = crate::ifc::write_ifc(&d, "test").unwrap();
    let ifc_text = std::str::from_utf8(&ifc_bytes).unwrap();
    // Exactly 2 CaDaddy_Spec psets.
    let spec_count = ifc_text.matches("'CaDaddy_Spec'").count();
    assert_eq!(spec_count, 2, "expected 2 CaDaddy_Spec psets, got {spec_count}");
    // Pset_ManufacturerTypeInformation present (at least 2 — one per entity with the type).
    let mfr_count = ifc_text.matches("'Pset_ManufacturerTypeInformation'").count();
    assert_eq!(mfr_count, 2, "expected 2 Pset_ManufacturerTypeInformation psets, got {mfr_count}");
    // Manufacturer value appears.
    assert!(ifc_text.contains("'Manufacturer'"), "Manufacturer property missing");
    assert!(ifc_text.contains("'Lithonia'"), "Lithonia value missing");
    // ModelReference from catalogNumber.
    assert!(ifc_text.contains("'ModelReference'"), "ModelReference property missing");
    assert!(ifc_text.contains("'2GTL4 4400LM'"), "catalog number value missing");
    // CaDaddy_SpecSource with source and confidence info.
    let src_count = ifc_text.matches("'CaDaddy_SpecSource'").count();
    assert_eq!(src_count, 2, "expected 2 CaDaddy_SpecSource psets, got {src_count}");
    assert!(ifc_text.contains("'manufacturer.source'"), "manufacturer.source property missing");
    assert!(ifc_text.contains("'spec 26 51 13 p.4'"), "manufacturer source value missing");
    assert!(ifc_text.contains("'volts.confidence'"), "volts.confidence property missing");
    assert!(ifc_text.contains("'inferred'"), "inferred confidence value missing");
}

/// MUST 5: BIM types and entity marks survive DWG round-trip.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn bim_types_roundtrip_in_dwg() {
    use cadaddy_doc::bimspec::{self, BimType, Confidence, SpecField};
    let mut d = Drawing::new_imperial();
    let mut h = BimType::new("H");
    h.category = "luminaire".into();
    h.set_field("description", SpecField::new("recessed 2x4 LED troffer").with_source("E-1 schedule row 3"));
    h.set_field("manufacturer", SpecField::new("Lithonia"));
    h.set_field("volts", SpecField::new("120/277").with_confidence(Confidence::Inferred));
    d.bim_types.set(h);
    let mut c1 = BimType::new("C1");
    c1.category = "conduit".into();
    c1.set_field("racewayMaterial", SpecField::new("PVC Sch 40"));
    d.bim_types.set(c1);
    // Add an entity with a BIM mark.
    let xdata = bimspec::type_mark_xdata("H");
    let common = Common { xdata: xdata.into(), ..Common::default() };
    let entity_h = d.add(&Space::Model, common, EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 1.0 })).unwrap();
    // DWG round-trip.
    let back = read(&write(&d, "x.dwg").unwrap(), "x.dwg").unwrap();
    assert_eq!(back.bim_types.len(), 2, "both BIM types survive DWG round-trip");
    let ht = back.bim_types.get("H").unwrap();
    assert_eq!(ht.category, "luminaire");
    assert_eq!(ht.get_field("description").map(|f| f.value.as_str()), Some("recessed 2x4 LED troffer"));
    assert_eq!(ht.get_field("description").map(|f| f.source.as_str()), Some("E-1 schedule row 3"));
    assert_eq!(ht.get_field("volts").map(|f| f.confidence), Some(Confidence::Inferred));
    let ct = back.bim_types.get("C1").unwrap();
    assert_eq!(ct.get_field("racewayMaterial").map(|f| f.value.as_str()), Some("PVC Sch 40"));
    // Entity mark survives.
    let ent = back.entity(entity_h).unwrap();
    assert_eq!(bimspec::entity_type_mark(&ent.common.xdata), Some("H"));
}

/// Every standard arrowhead CADaddy generates reads back as its own geometry, through DXF and
/// DWG, so reopening a drawing CADaddy wrote never turns them into user blocks.
#[test]
fn generated_arrowhead_blocks_are_not_kept_as_user_blocks() {
    let mut d = Drawing::new_metric();
    for (i, (_, name)) in crate::dxf_ext::ARROWS.iter().enumerate() {
        d.dim_styles.push(DimStyle { name: format!("S{i}"), arrow_block: (*name).into(), ..DimStyle::default() });
    }
    let dxf = write_dxf(&d);
    for (_, name) in crate::dxf_ext::ARROWS.iter().filter(|(k, _)| *k != cadaddy_render::Arrowhead::ClosedFilled) {
        assert!(dxf.contains(&format!("\r\n{name}\r\n")), "{name} is written");
    }
    let dwg = cadaddy_dwg::dxf_to_dwg(dxf.as_bytes()).unwrap();
    let from_dwg = read_dxf(&cadaddy_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
    for (back, what) in [(read_dxf(dxf.as_bytes()).unwrap(), "DXF"), (from_dwg, "DWG")] {
        assert!(back.blocks.keys().all(|k| !k.starts_with('_')), "{what}: {:?}", back.blocks.keys().collect::<Vec<_>>());
        assert!(roundtrip(&back).blocks.keys().all(|k| !k.starts_with('_')), "{what}: second save");
    }
}

/// A file's own arrowhead block with a standard name (AutoCAD's `_Dot` is a closed polyline
/// with width, not CADaddy's disc of solids) is kept when only a dimension style names it, and
/// saved as it was, through DXF and DWG, instead of being replaced by CADaddy's geometry.
#[test]
fn file_arrowhead_blocks_with_standard_names_are_kept() {
    let mut d = Drawing::new_metric();
    let donut = LwPolyline {
        vertices: vec![
            PolyVertex { p: Vec2::new(-0.25, 0.0), bulge: 1.0, start_width: 0.5, end_width: 0.5 },
            PolyVertex { p: Vec2::new(0.25, 0.0), bulge: 1.0, start_width: 0.5, end_width: 0.5 },
        ],
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    };
    for (name, kind) in [("_Dot", EntityKind::LwPolyline(donut)), ("_DotSmall", EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 0.0625 }))] {
        let mut b = Block::new(name);
        b.entities.push(Entity::new(Handle(0), kind));
        d.blocks.insert(name.into(), std::sync::Arc::new(b));
    }
    d.dim_styles.push(DimStyle { name: "Dots".into(), arrow_block1: "_Dot".into(), arrow_block2: "_DotSmall".into(), ..DimStyle::default() });
    let kinds = |d: &Drawing, name: &str| d.block(name).map(|b| b.entities.iter().map(|e| e.kind.clone()).collect::<Vec<_>>()).unwrap_or_default();
    let dxf = write_dxf(&d);
    let dwg = cadaddy_dwg::dxf_to_dwg(dxf.as_bytes()).unwrap();
    let from_dwg = read_dxf(&cadaddy_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap();
    for (back, what) in [(read_dxf(dxf.as_bytes()).unwrap(), "DXF"), (from_dwg, "DWG")] {
        for name in ["_Dot", "_DotSmall"] {
            assert_eq!(kinds(&back, name), kinds(&d, name), "{what}: {name}");
        }
        let again = write_dxf(&back);
        assert!(!again.contains("\nSOLID\r"), "{what}: no arrowhead geometry of CADaddy's is written");
        assert_eq!(kinds(&roundtrip(&back), "_Dot"), kinds(&d, "_Dot"), "{what}: a second save keeps it too");
    }
}

/// Issue #1209: a file that declares no units ($INSUNITS absent or 0) stays unitless when written
/// again; only a new drawing takes its template's units.
#[test]
fn drawing_without_insunits_stays_unitless() {
    let r12 = |extra: &str| {
        format!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n{extra}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n1\n21\n1\n0\nENDSEC\n0\nEOF\n"
        )
    };
    let insunits = |text: &str| {
        text.lines().map(str::trim).collect::<Vec<_>>().windows(3).find(|w| w[0] == "$INSUNITS" && w[1] == "70").map(|w| w[2].to_string())
    };
    let rewritten = |extra: &str| insunits(&write_dxf(&read_dxf(r12(extra).as_bytes()).unwrap()));
    assert_eq!(rewritten(""), Some("0".into()), "absent");
    assert_eq!(rewritten("9\n$INSUNITS\n70\n0\n"), Some("0".into()), "declared unitless");
    assert_eq!(rewritten("9\n$INSUNITS\n70\n6\n"), Some("6".into()), "declared metres");
    assert_eq!(insunits(&write_dxf(&Drawing::new_metric())), Some("4".into()));
    assert_eq!(insunits(&write_dxf(&Drawing::new_imperial())), Some("1".into()));
}

/// DXF text as (code, value) pairs.
fn dxf_pairs(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    lines.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].trim().to_string(), c[1].trim().to_string())).collect()
}

/// The records of type `kind` in DXF pairs, each as its groups after the type.
fn dxf_records<'a>(pairs: &'a [(String, String)], kind: &str) -> Vec<&'a [(String, String)]> {
    let mut out = Vec::new();
    for (i, p) in pairs.iter().enumerate() {
        if p.0 == "0" && p.1 == kind {
            let rest = &pairs[i + 1..];
            let end = rest.iter().position(|q| q.0 == "0").unwrap_or(rest.len());
            out.push(&rest[..end]);
        }
    }
    out
}

fn group<'a>(rec: &'a [(String, String)], code: &str) -> Option<&'a str> {
    rec.iter().find(|p| p.0 == code).map(|p| p.1.as_str())
}

/// #1812: a file whose CLASSES start with VISUALSTYLE (500) and WIDGETX (501), with proxy objects
/// of both classes and of a number past its last class, and a proxy entity of WIDGETX.
fn proxy_file() -> Vec<u8> {
    let text = String::from_utf8(write(&Drawing::new_metric(), "p.dxf").unwrap()).unwrap();
    let mut pairs = dxf_pairs(&text);
    let p = |c: &str, v: &str| (c.to_string(), v.to_string());
    let class = |name: &str, cpp: &str| {
        vec![p("0", "CLASS"), p("1", name), p("2", cpp), p("3", "ObjectDBX Classes"), p("90", "4095"), p("280", "1"), p("281", "0")]
    };
    let classes = pairs.iter().position(|q| q.0 == "2" && q.1 == "CLASSES").unwrap() + 1;
    let mut injected = class("VISUALSTYLE", "AcDbVisualStyle");
    injected.extend(class("WIDGETX", "AcDbWidgetX"));
    pairs.splice(classes..classes, injected);
    let objects = pairs.iter().position(|q| q.0 == "2" && q.1 == "OBJECTS").unwrap();
    let nod = objects + 1;
    let nod_handle = pairs[nod + 1].1.clone();
    let after = nod + pairs[nod..].iter().position(|q| q.0 == "281").unwrap() + 1;
    pairs.splice(after..after, [p("3", "ACAD_VISUALSTYLE"), p("350", "AAA0")]);
    let proxy = |h: &str, class: &str, data: &str| {
        vec![
            p("0", "ACAD_PROXY_OBJECT"),
            p("5", h),
            // An application's 102 group before the proxy's own groups holds a 91 of its own.
            p("102", "{MYAPP"),
            p("91", "7"),
            p("102", "}"),
            p("330", "AAA0"),
            p("100", "AcDbProxyObject"),
            p("90", "499"),
            p("91", class),
            p("95", "0"),
            p("70", "0"),
            p("92", "8"),
            p("310", data),
            p("94", "0"),
        ]
    };
    let mut objs = vec![
        p("0", "DICTIONARY"),
        p("5", "AAA0"),
        p("330", &nod_handle),
        p("100", "AcDbDictionary"),
        p("281", "1"),
        p("3", "Realistic"),
        p("350", "AAA1"),
        p("3", "Widget"),
        p("350", "AAA2"),
        p("3", "Stray"),
        p("350", "AAA3"),
    ];
    objs.extend(proxy("AAA1", "500", "AA"));
    objs.extend(proxy("AAA2", "501", "BB"));
    objs.extend(proxy("AAA3", "537", "CC"));
    let end = objects + pairs[objects..].iter().position(|q| q.0 == "0" && q.1 == "ENDSEC").unwrap();
    pairs.splice(end..end, objs);
    let ms = {
        let recs = dxf_records(&pairs, "BLOCK_RECORD");
        group(recs.iter().find(|r| group(r, "2") == Some("*Model_Space")).unwrap(), "5").unwrap().to_string()
    };
    let ents = pairs.iter().position(|q| q.0 == "2" && q.1 == "ENTITIES").unwrap() + 1;
    pairs.splice(
        ents..ents,
        [
            p("0", "ACAD_PROXY_ENTITY"),
            p("5", "AAA4"),
            p("330", &ms),
            p("100", "AcDbEntity"),
            p("8", "0"),
            p("100", "AcDbProxyEntity"),
            p("90", "498"),
            p("91", "501"),
            p("92", "0"),
            p("93", "0"),
            p("94", "0"),
            p("95", "0"),
            p("70", "0"),
        ],
    );
    pairs.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect::<String>().into_bytes()
}

#[test]
fn proxies_keep_their_class_when_classes_are_rewritten() {
    let d = read(&proxy_file(), "p.dxf").unwrap();
    let text = String::from_utf8(write(&d, "out.dxf").unwrap()).unwrap();
    let pairs = dxf_pairs(&text);
    let classes: Vec<String> = dxf_records(&pairs, "CLASS").iter().map(|r| group(r, "1").unwrap().to_string()).collect();
    let class_of = |n: &str| classes.get(n.parse::<usize>().unwrap() - 500).cloned();
    // The proxy's own 91 (after its subclass marker); the application group's stays as it was.
    let own_91 = |r: &[(String, String)]| r.iter().skip_while(|q| q.1 != "AcDbProxyObject").find(|q| q.0 == "91").map(|q| q.1.clone()).unwrap();
    let objects: Vec<(String, Option<String>)> =
        dxf_records(&pairs, "ACAD_PROXY_OBJECT").iter().map(|r| (group(r, "310").unwrap().to_string(), class_of(&own_91(r)))).collect();
    assert!(dxf_records(&pairs, "ACAD_PROXY_OBJECT").iter().all(|r| group(r, "91") == Some("7")), "the application's 91 changed");
    assert_eq!(
        objects,
        [("AA".to_string(), Some("VISUALSTYLE".to_string())), ("BB".to_string(), Some("WIDGETX".to_string()))],
        "classes {classes:?}"
    );
    let entities: Vec<Option<String>> = dxf_records(&pairs, "ACAD_PROXY_ENTITY").iter().map(|r| class_of(group(r, "91").unwrap())).collect();
    assert_eq!(entities, [Some("WIDGETX".to_string())]);
    // The proxy whose number named no class is gone, with its dictionary entry.
    assert!(!text.contains("\nStray\n"));
    // And it stays so through another save.
    let again = String::from_utf8(write(&read(text.as_bytes(), "out.dxf").unwrap(), "again.dxf").unwrap()).unwrap();
    let pairs = dxf_pairs(&again);
    let classes: Vec<String> = dxf_records(&pairs, "CLASS").iter().map(|r| group(r, "1").unwrap().to_string()).collect();
    let names: Vec<String> =
        dxf_records(&pairs, "ACAD_PROXY_OBJECT").iter().map(|r| classes[own_91(r).parse::<usize>().unwrap() - 500].clone()).collect();
    assert_eq!(names, ["VISUALSTYLE", "WIDGETX"]);
}

/// Battle test 5 (B7-009, B7-023): damaged files say so; nothing damaged opens as a quiet drawing.
mod damaged_files {
    use super::*;

    fn notes(d: &Drawing) -> String {
        d.read_notes.join(" | ")
    }

    #[test]
    fn a_file_with_nothing_in_it_is_refused_in_every_format() {
        for name in ["a.svg", "a.svgz", "a.pdf", "a.dgn", "a.dxf", "a.dwg", "a.cdy", "a.obj", "a.stl", "a.glb", "a.ifc", "a"] {
            let e = read(b"", name).err().unwrap_or_else(|| panic!("{name}: a zero-byte file opened")).to_string();
            assert!(e.contains("empty"), "{name}: {e}");
        }
        let e = read(b" \r\n\t ", "a.svg").expect_err("blank svg").to_string();
        assert!(e.contains("no content"), "{e}");
        let e = read(b"\xEF\xBB\xBF", "a.dxf").expect_err("BOM only").to_string();
        assert!(e.contains("empty") || e.contains("no content"), "{e}");
    }

    fn plain_pdf() -> Vec<u8> {
        let svg = write(&sample(), "a.pdf").unwrap();
        let said = notes(&read(&svg, "a.pdf").unwrap());
        assert!(!said.contains("could not be decoded"), "an intact PDF opens without a decode warning: {said}");
        svg
    }

    /// Overwrites the middle of the first Flate content stream so it no longer decodes.
    fn with_damaged_stream(pdf: &[u8]) -> Vec<u8> {
        let mut out = pdf.to_vec();
        let at = out.windows(6).position(|w| w == b"stream").expect("a stream");
        let start = at + 7;
        let end = start + out[start..].windows(9).position(|w| w == b"endstream").expect("endstream");
        assert!(end - start > 40, "a stream long enough to damage");
        let mid = start + (end - start) / 3;
        for (i, b) in out[mid..mid + (end - start) / 3].iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37).wrapping_add(11);
        }
        out
    }

    #[test]
    fn a_pdf_whose_content_stream_fails_to_decode_says_so() {
        let pdf = plain_pdf();
        let hurt = with_damaged_stream(&pdf);
        let d = read(&hurt, "a.pdf").unwrap();
        let said = notes(&d);
        assert!(said.contains("content stream") && said.contains("could not be decoded"), "{said}");
    }

    fn dgn_bytes() -> Vec<u8> {
        let (bytes, _) = dgn::write(&sample()).unwrap();
        bytes
    }

    #[test]
    fn a_truncated_dgn_warns_or_is_refused() {
        let good = dgn_bytes();
        let whole = read(&good, "a.dgn").unwrap();
        assert!(!notes(&whole).contains("ended early"), "{}", notes(&whole));
        let half = read(good.get(..good.len() / 2).unwrap(), "a.dgn");
        match half {
            Ok(d) => {
                let said = notes(&d);
                assert!(said.contains("ended early") && said.contains("elements were read"), "{said}");
                assert!(d.entity_count() < whole.entity_count(), "the cut file has fewer objects");
            }
            Err(e) => assert!(e.to_string().contains("ended early"), "{e}"),
        }
        // Cut inside the first element: nothing to read, so the file is refused, not opened empty.
        let e = read(good.get(..20).unwrap(), "a.dgn").expect_err("a stump opened").to_string();
        assert!(e.contains("ended early"), "{e}");
    }

    #[test]
    fn dxf_with_undefined_numbers_drops_those_objects_and_says_so() {
        let line = |x: &str, y: &str| format!("0\nLINE\n8\n0\n10\n{x}\n20\n{y}\n30\n0\n11\n1\n21\n1\n31\n0\n");
        let text = format!(
            "0\nSECTION\n2\nENTITIES\n{}{}{}{}{}0\nENDSEC\n0\nEOF\n",
            line("nan", "nan"),
            line("inf", "0"),
            line("-inf", "1"),
            line("1e999", "0"),
            line("2", "3"),
        );
        let d = read_dxf(text.as_bytes()).unwrap();
        assert_eq!(d.entity_count(), 1, "only the finite line is kept");
        let said = notes(&d);
        assert!(said.contains("4 objects had undefined (NaN/inf) coordinates and were dropped"), "{said}");
        match d.model.iter().next().map(|e| &e.kind) {
            Some(EntityKind::Line(l)) => assert_eq!((l.a.x, l.a.y), (2.0, 3.0)),
            other => panic!("{other:?}"),
        }
        // A good file has no such note, and a large finite number within the limit is not undefined.
        let ok = format!("0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n0\nEOF\n", line("1e11", "5"));
        let d = read_dxf(ok.as_bytes()).unwrap();
        assert_eq!(d.entity_count(), 1);
        assert!(!notes(&d).contains("undefined"), "{}", notes(&d));
    }

    #[test]
    fn dxf_polyline_with_an_undefined_vertex_is_dropped_whole() {
        let text = "0\nSECTION\n2\nENTITIES\n0\nPOLYLINE\n8\n0\n66\n1\n70\n0\n0\nVERTEX\n8\n0\n10\n0\n20\n0\n0\nVERTEX\n8\n0\n10\nnan\n20\n1\n0\nVERTEX\n8\n0\n10\n5\n20\n5\n0\nSEQEND\n8\n0\n\
                    0\nLINE\n8\n0\n10\n0\n20\n0\n30\n0\n11\n1\n21\n1\n31\n0\n0\nENDSEC\n0\nEOF\n";
        let d = read_dxf(text.as_bytes()).unwrap();
        let kinds: Vec<_> = d.model.iter().map(|e| e.kind.type_name()).collect();
        assert_eq!(kinds, ["Line"], "{kinds:?}");
        assert!(notes(&d).contains("undefined"), "{}", notes(&d));
    }

    #[test]
    fn a_cdy_that_lost_its_objects_says_how_many() {
        let d = sample();
        let n = d.entity_count();
        let good = write(&d, "a.cdy").unwrap();
        assert!(cdy::read_cdy(&good).unwrap().read_notes.is_empty());
        // Cut after the manifest and header: the parts that follow are gone with the index.
        let cut = good.get(..good.len() / 2).unwrap();
        let hurt = cdy::read_cdy(cut).unwrap();
        let said = notes(&hurt);
        assert!(said.contains("index was damaged"), "{said}");
        if hurt.entity_count() < n {
            assert!(said.contains(&format!("of {n} model space objects could not be read")), "{said}");
        }
        // Parts lost along with the manifest: the count is unknown, and the note says that.
        let stump = good.get(..40).unwrap();
        if let Ok(d) = cdy::read_cdy(stump) {
            assert!(notes(&d).contains("could not be read"), "{}", notes(&d));
        }
    }

    #[test]
    fn verify_finds_a_second_copy_appended() {
        let good = write(&sample(), "a.cdy").unwrap();
        assert!(cdy::verify(&good).unwrap()["appendedCopy"].is_null());
        let mut twice = good.clone();
        twice.extend_from_slice(&good);
        let check = cdy::verify(&twice).unwrap();
        assert_eq!(check["appendedCopy"].as_u64(), Some(good.len() as u64), "{check}");
    }
}

#[test]
fn dxf_objects_beyond_the_coordinate_limit_are_dropped_with_one_note() {
    let line = |x: &str| format!("0\nLINE\n8\n0\n10\n0\n20\n0\n11\n{x}\n21\n5\n");
    let dxf = format!("0\nSECTION\n2\nENTITIES\n{}{}{}{}0\nENDSEC\n0\nEOF\n", line("10"), line("1e308"), line("-2e12"), line("1e12"));
    let d = read(dxf.as_bytes(), "far.dxf").unwrap();
    assert_eq!(d.entity_count(), 2, "the two lines within ±1e12 stay");
    let notes: Vec<&String> = d.read_notes.iter().filter(|n| n.contains("beyond")).collect();
    assert_eq!(notes.len(), 1, "{:?}", d.read_notes);
    assert!(notes[0].starts_with("DXF: 2 objects had coordinates or a size beyond \u{b1}1e12"), "{}", notes[0]);
}

#[test]
fn dxf_objects_whose_size_is_beyond_the_limit_are_dropped_with_the_same_note() {
    let block = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n8\n0\n2\nU\n70\n0\n10\n0\n20\n0\n3\nU\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n8\n0\n0\nENDSEC\n";
    let far = [
        "0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n1e300\n",
        "0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n1e13\n",
        "0\nARC\n8\n0\n10\n0\n20\n0\n40\n1e300\n50\n0\n51\n90\n",
        "0\nTEXT\n8\n0\n10\n0\n20\n0\n40\n1e300\n1\nbig\n",
        "0\nINSERT\n8\n0\n2\nU\n10\n0\n20\n0\n41\n1e13\n",
        "0\nINSERT\n8\n0\n2\nU\n10\n0\n20\n0\n41\n1e300\n42\n1e300\n",
        "0\nLWPOLYLINE\n8\n0\n90\n2\n70\n0\n10\n0\n20\n0\n42\n1e300\n10\n10\n20\n0\n",
    ];
    let kept = [
        "0\nLINE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n",
        "0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n5\n",
        "0\nPOINT\n8\n0\n10\n1e11\n20\n1e11\n",
        "0\nINSERT\n8\n0\n2\nU\n10\n0\n20\n0\n41\n1e9\n",
        "0\nLWPOLYLINE\n8\n0\n90\n2\n70\n0\n10\n0\n20\n0\n42\n0.5\n10\n10\n20\n0\n",
        // A segment barely bent: a huge radius, but it stays by its chord.
        "0\nLWPOLYLINE\n8\n0\n90\n2\n70\n0\n10\n0\n20\n0\n42\n1e-9\n10\n10000\n20\n0\n",
        // A garbage wrap width only narrows an MTEXT's box (#2465): its box is its text.
        "0\nMTEXT\n8\n0\n10\n0\n20\n0\n40\n1\n41\n1e300\n1\nwide text\n",
    ];
    let dxf = format!("{block}0\nSECTION\n2\nENTITIES\n{}{}0\nENDSEC\n0\nEOF\n", far.concat(), kept.concat());
    let d = read(dxf.as_bytes(), "sizes.dxf").unwrap();
    assert_eq!(d.entity_count(), kept.len(), "{:?}", d.model.iter().map(|e| e.kind.type_name()).collect::<Vec<_>>());
    let notes: Vec<&String> = d.read_notes.iter().filter(|n| n.contains("beyond")).collect();
    assert_eq!(notes.len(), 1, "{:?}", d.read_notes);
    let want = format!("DXF: {} objects had coordinates or a size beyond \u{b1}1e12", far.len());
    assert!(notes[0].starts_with(&want), "{}", notes[0]);
    // The block keeps its line: only references that blow it up go.
    assert_eq!(d.block("U").map(|b| b.entities.len()), Some(1));
}

#[test]
fn dwg_objects_whose_size_is_beyond_the_limit_are_dropped_with_the_note() {
    let mut d = Drawing::new_imperial();
    d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(10.0, 0.0, 0.0) })).unwrap();
    d.add(&Space::Model, Common::default(), EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 1e300 })).unwrap();
    let bytes = write_dwg(&d, Version::R2018, DwgEngine::Bridge).unwrap();
    for engine in [DwgEngine::Bridge, DwgEngine::Native] {
        let back = read_dwg(&bytes, engine).unwrap();
        assert_eq!(back.entity_count(), 1, "{engine:?}");
        assert!(
            back.read_notes.iter().any(|n| n.contains("1 object had coordinates or a size beyond \u{b1}1e12")),
            "{engine:?}: {:?}",
            back.read_notes
        );
    }
}

thread_local! {
    /// The group-code limits [`tag_caps`](super::tag_caps) gives in this test, when lowered.
    pub(super) static TAG_CAPS: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
    /// The DWG size limits [`dwg_byte_caps`](super::dwg_byte_caps) gives in this test, when lowered.
    pub(super) static DWG_BYTE_CAPS: std::cell::Cell<Option<(usize, (usize, usize))>> = const { std::cell::Cell::new(None) };
    /// DXFs this test's thread handed the DWG bridge to convert (the costly step of a DWG save).
    pub(super) static BRIDGE_CONVERSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// DWGs this test's thread saved whose group codes on reopening were counted.
    pub(super) static REOPEN_COUNTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The fewest group codes the DXF a `version` DWG of `d` converts back to can hold, as the save
/// works it out before converting (Q6364).
fn reopen_floor(d: &Drawing, version: Version) -> usize {
    let views = dxf_write::Views::of(d);
    crate::dxf_post::Plan::new(&views, dxf_write::bridge_job(version)).reopen_floor()
}

/// Q6280: a DWG save is held to what opening the DWG reads, the group codes of the DXF it
/// converts back to, which are more than the bridge DXF's (the reader writes a polyline vertex's
/// widths and bulge): a DWG passed on the bridge's count could fail to reopen. Within the limit
/// the file reopens under the same limits; over it the save is refused, naming the count opening
/// would read; small saves aren't converted back at all. Between the least the save works out
/// before converting (Q6364) and the real count, the file is converted and counted.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_dwg_save_is_held_to_the_group_codes_reopening_reads() {
    let d = many_entities(500);
    let save = || write_dwg(&d, Version::R2004, DwgEngine::Bridge);
    let (_, _, bridge) = dxf_write::dwg_bridge(&d, Version::R2004);
    let reopened = cadaddy_dxf::count_tags(&dwg_rendition(&save().unwrap()).unwrap().0).unwrap();
    let floor = reopen_floor(&d, Version::R2004);
    assert!(reopened > floor && floor > bridge, "{reopened} reopening, at least {floor}, {bridge} in the bridge DXF");
    // Small saves: not converted back.
    let before = REOPEN_COUNTS.get();
    assert!(save().is_ok());
    assert_eq!(REOPEN_COUNTS.get(), before);
    // The least is within the limit, but what reopening reads isn't: converted, counted, refused.
    let e = with_tag_caps(floor, floor, save).unwrap_err().to_string();
    assert_eq!(REOPEN_COUNTS.get(), before + 1);
    assert!(e.contains(&format!("would hold {reopened} group codes")) && e.contains(".cdy") && e.contains("force:true"), "{e}");
    assert!(cadaddy_dxf::with_oversize_allowed(true, || with_tag_caps(floor, floor, save)).is_ok());
    // At exactly what reopening reads it saves, and reopens under the same limits.
    let dwg = with_tag_caps(reopened, reopened, save).unwrap();
    assert_eq!(with_tag_caps(reopened, reopened, || read(&dwg, "a.dwg")).unwrap().entity_count(), 500);
    assert!(with_tag_caps(reopened - 1, reopened - 1, || read(&dwg, "a.dwg")).is_err());
}

/// Run `f` with DWG files read up to `dwg` bytes and their DXF rendition's limit between `floor`
/// and `ceil`.
fn with_dwg_byte_caps<T>(dwg: usize, floor: usize, ceil: usize, f: impl FnOnce() -> T) -> T {
    let before = DWG_BYTE_CAPS.replace(Some((dwg, (floor, ceil))));
    let r = f();
    DWG_BYTE_CAPS.set(before);
    r
}

/// Q6280: a DWG save too big to reopen is refused on the bridge DXF's real group-code count
/// (binary DXF: counting its line breaks counted bytes that happen to be 10), before the DXF is
/// handed to the converter, with the message about the DWG, naming .cdy and force.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_dwg_save_too_big_to_reopen_is_refused_on_its_real_count_before_converting() {
    let d = many_entities(500);
    let (dxf, _, tags) = dxf_write::dwg_bridge(&d, Version::R2004);
    let save = || write_dwg(&d, Version::R2004, DwgEngine::Bridge);
    assert!(dxf.starts_with(b"AutoCAD Binary DXF"), "the bridge DXF is binary");
    assert_eq!(tags, cadaddy_dxf::parse_with_limit(&dxf, usize::MAX).unwrap().len());
    // One under the bridge's own count, it is refused without being converted (what reopening
    // reads, more still, is the next test's).
    let before = BRIDGE_CONVERSIONS.get();
    let e = with_tag_caps(tags - 1, tags - 1, save).unwrap_err().to_string();
    assert_eq!(BRIDGE_CONVERSIONS.get(), before, "refused before converting");
    assert!(e.contains("too large to save as DWG") && e.contains(".cdy") && e.contains("force:true") && !e.contains("DXF"), "{e}");
    // force writes it.
    assert!(cadaddy_dxf::with_oversize_allowed(true, || with_tag_caps(tags - 1, tags - 1, save)).is_ok());
}

/// Q6280: a DWG CADaddy writes whose DXF rendition is over the bridge's default (1 GB) reopens:
/// the rendition's limit scales with the DWG, between that default and a ceiling, so a small file
/// still can't expand past the default. Here the default is lowered under the file's rendition.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_dwg_whose_dxf_form_is_over_the_default_reopens() {
    let dwg = ac1024_dwg(3000);
    let rendition = cadaddy_dwg::dwg_to_dxf(&dwg).unwrap().len();
    let max_dwg = cadaddy_dwg::Limits::DEFAULT.max_dwg_bytes;
    // A fixed limit under the rendition refuses the file (the unfixed DWG open)...
    let fixed = cadaddy_dwg::Limits { max_dwg_bytes: max_dwg, max_dxf_bytes: rendition / 2 };
    assert!(cadaddy_dwg::dwg_to_dxf_with(&dwg, fixed).is_err());
    // ...scaled to the file it opens, every entity.
    let d = with_dwg_byte_caps(max_dwg, rendition / 2, usize::MAX, || read(&dwg, "big.dwg")).unwrap();
    assert_eq!(d.entity_count(), 3000);
    // A ceiling under the rendition still refuses it cleanly.
    let e = with_dwg_byte_caps(max_dwg, rendition / 4, rendition / 2, || read(&dwg, "big.dwg")).unwrap_err().to_string();
    assert!(e.contains("more than") && e.contains("the limit"), "{e}");
    // The limit: 64 bytes per DWG byte, between the floor and the ceiling.
    let caps = |len| with_dwg_byte_caps(max_dwg, 1000, 1_000_000, || dwg_limits(len).max_dxf_bytes);
    assert_eq!((caps(10), caps(100), caps(1 << 20)), (1000, 6400, 1_000_000));
    // The real ones: a small file at 1 GB as before; the ceiling leaves the group-code limit to decide.
    assert_eq!(dwg_limits(1 << 20).max_dxf_bytes, 1 << 30);
    assert_eq!(dwg_limits(1 << 30).max_dxf_bytes, MAX_DWG_DXF_BYTES);
}

/// Q156: the web build reads DWG within the browser's limits: no larger a file than it opens at
/// all (the web app's 256 MB) and no larger a DXF rendition than that, however big the file
/// (wasm32 memory ends at 4 GB); the desktop keeps its limits. A file over the browser's
/// rendition limit is refused in plain words, not run out of memory.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_browser_reads_dwg_within_its_open_limit() {
    let (max_dwg, (floor, ceil)) = dwg_byte_caps_of(true);
    assert_eq!((max_dwg, floor, ceil), (256 << 20, 256 << 20, 256 << 20));
    assert_eq!(dwg_byte_caps_of(false), (512 << 20, (1 << 30, MAX_DWG_DXF_BYTES)));
    assert_eq!(cadaddy_dwg::Limits::HERE, cadaddy_dwg::Limits::DEFAULT);
    // The browser's rule (rendition limit = ceiling), shrunk under a small file's rendition.
    let dwg = ac1024_dwg(200);
    let rendition = cadaddy_dwg::dwg_to_dxf(&dwg).unwrap().len();
    let d = with_dwg_byte_caps(max_dwg, rendition * 2, rendition * 2, || read(&dwg, "plan.dwg")).unwrap();
    assert_eq!(d.entity_count(), 200);
    let e = with_dwg_byte_caps(max_dwg, rendition / 2, rendition / 2, || read(&dwg, "plan.dwg")).unwrap_err().to_string();
    assert!(e.contains("more than") && e.contains("the limit"), "{e}");
}

/// Q6280: a DWG larger than CADaddy opens is refused, as with the group codes (both engines),
/// unless force; within the limit nothing changes.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_dwg_larger_than_cadaddy_opens_is_refused_without_force() {
    let d = many_entities(500);
    let (_, (floor, ceil)) = dwg_byte_caps();
    for engine in [DwgEngine::Bridge, DwgEngine::Native] {
        let len = write_dwg(&d, Version::R2004, engine).unwrap().len();
        let e = with_dwg_byte_caps(len - 1, floor, ceil, || write_dwg(&d, Version::R2004, engine)).unwrap_err().to_string();
        assert!(e.contains("too large to save as DWG") && e.contains("MB") && e.contains(".cdy") && e.contains("force:true"), "{engine:?}: {e}");
        let forced = cadaddy_dxf::with_oversize_allowed(true, || with_dwg_byte_caps(len - 1, floor, ceil, || write_dwg(&d, Version::R2004, engine)));
        assert_eq!(forced.unwrap().len(), len, "{engine:?}");
        assert!(with_dwg_byte_caps(len, floor, ceil, || write_dwg(&d, Version::R2004, engine)).is_ok());
    }
}

/// Run `f` with the DXF group-code limit at `dxf` and the DWG's ceiling at `dwg`.
fn with_tag_caps<T>(dxf: usize, dwg: usize, f: impl FnOnce() -> T) -> T {
    let before = TAG_CAPS.replace(Some((dxf, dwg)));
    let r = f();
    TAG_CAPS.set(before);
    r
}

/// A DWG CADaddy writes reopens even when its DXF rendition is over the cap that guards DXF
/// files (a 98 MB DWG of 1.13 M objects converts to 60 M group codes, over 50 M): the cap for
/// the intermediate scales with the DWG, and a runaway expansion is still refused.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dwg_over_the_dxf_cap_reopens_and_a_runaway_one_is_refused() {
    let dwg = ac1024_dwg(3000);
    let tags = cadaddy_dxf::parse(&cadaddy_dwg::dwg_to_dxf(&dwg).unwrap()).unwrap().len();
    assert!(tags > 1000, "{tags}");
    // The DXF reader's own cap would refuse it, as the unfixed DWG path did.
    assert!(cadaddy_dxf::parse_with_limit(&cadaddy_dwg::dwg_to_dxf(&dwg).unwrap(), tags / 2).is_err());
    // The cap for DXF files is half the file's groups; the DWG still opens, with every entity.
    let d = with_tag_caps(tags / 2, 100 * tags, || read(&dwg, "big.dwg")).unwrap();
    assert_eq!(d.entity_count(), 3000);
    // A ceiling under what the file converts to refuses it cleanly (a hostile expansion).
    let e = with_tag_caps(10, 10, || read(&dwg, "big.dwg")).unwrap_err().to_string();
    assert!(e.contains("drawing too large") && e.contains("DXF converted from this DWG"), "{e}");
    // The limit scales with the file and stays between floor and ceiling.
    assert_eq!(dwg_tag_limit(1000, 50, 10_000_000), 2000);
    assert_eq!(dwg_tag_limit(10, 50, 10_000_000), 50);
    assert_eq!(dwg_tag_limit(1 << 30, 50, 1000), 1000);
}

/// Saving a drawing CADaddy would not reopen is refused, naming the limit and the way out; with
/// `force` it is written; a drawing within the limit saves as before.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn saving_a_file_too_big_to_reopen_is_refused_without_force() {
    let d = many_entities(500);
    for name in ["big.dwg", "big.dxf"] {
        let e = with_tag_caps(100, 100, || write(&d, name)).unwrap_err().to_string();
        let what = if name.ends_with("dwg") { "DWG" } else { "DXF" };
        assert!(e.contains(&format!("too large to save as {what}")) && e.contains("force:true") && e.contains(".cdy"), "{e}");
        let forced = cadaddy_dxf::with_oversize_allowed(true, || with_tag_caps(100, 100, || write(&d, name))).unwrap();
        assert!(forced.len() > 1000);
        // Within the limit nothing changes.
        assert!(write(&d, name).is_ok());
    }
    // Binary DXF is held to the same limit.
    let opts = SaveOptions { binary: true, ..SaveOptions::default() };
    assert!(with_tag_caps(100, 100, || write_with(&d, "big.dxf", &opts)).is_err());
    // .cdy has no such limit.
    assert!(with_tag_caps(100, 100, || write(&d, "big.cdy")).is_ok());
}

/// A drawing whose DWG bridge DXF is over the 1 GB the DWG converter accepts from outside
/// (Q6280: a 1.35 M-object model's 1643 MB bridge DXF made every DWG save fail), but within what
/// CADaddy reopens (under 120 M group codes: a long layer name makes each about 13 bytes, as in
/// that model), saves as DWG, and the DWG reopens with every entity. Real size: several GB of
/// memory and minutes, so run by hand:
/// `cargo test -p cadaddy-io --lib -- --ignored bridge_dxf_is_over_1_gb`.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "real size: a bridge DXF over 1 GB (several GB of memory, minutes); run by hand"]
fn a_drawing_whose_bridge_dxf_is_over_1_gb_saves_as_dwg_and_reopens() {
    let t = std::time::Instant::now();
    // About 25 groups per entity reopening, so 120 M allows 4.8 M entities: over 1 GB of bridge
    // DXF needs more than 220 bytes each, which a long layer name gives.
    let layer = format!("Synthetic layer {}", "with a long descriptive name for size tests ".repeat(3));
    let common = Common { layer: layer.trim_end().into(), ..Common::default() };
    // Entities per bridge byte from a sample, then enough for just over 1 GB.
    let sample = 30_000;
    let per = dxf_write::dwg_bridge(&many_entities_on(sample, &common), Version::R2004).0.len() as f64 / sample as f64;
    let n = ((1100u64 << 20) as f64 / per) as usize;
    let d = many_entities_on(n, &common);
    let (bridge, _, tags) = dxf_write::dwg_bridge(&d, Version::R2004);
    let bridge = bridge.len();
    assert!(bridge > 1 << 30, "the bridge DXF is {bridge} bytes, not over 1 GB");
    assert!(tags < MAX_DWG_TAGS, "{tags} group codes: more than a DWG reopens with");
    eprintln!("{n} entities, bridge DXF {} MB, {tags} group codes, built in {:.1} s", bridge >> 20, t.elapsed().as_secs_f64());
    let t = std::time::Instant::now();
    let dwg = write(&d, "big.dwg").unwrap();
    eprintln!("saved as DWG: {} MB in {:.1} s", dwg.len() >> 20, t.elapsed().as_secs_f64());
    drop(d);
    let t = std::time::Instant::now();
    let back = read(&dwg, "big.dwg").unwrap();
    eprintln!("reopened in {:.1} s", t.elapsed().as_secs_f64());
    assert_eq!(back.entity_count(), n);
}

/// A SOLID hatch keeps its angle (52), scale (41) and double flag (77) through a save: the writer
/// wrote them for pattern fills only.
#[test]
fn solid_hatch_keeps_angle_scale_and_double_flag() {
    let src = "0\nSECTION\n2\nENTITIES\n0\nHATCH\n5\n40\n8\n0\n100\nAcDbHatch\n10\n0\n20\n0\n30\n0\n2\nSOLID\n70\n1\n71\n0\n\
91\n1\n92\n2\n72\n0\n73\n1\n93\n4\n10\n0\n20\n0\n10\n40\n20\n0\n10\n40\n20\n40\n10\n0\n20\n40\n97\n0\n\
75\n0\n76\n1\n52\n30\n41\n2\n77\n0\n98\n0\n0\nENDSEC\n0\nEOF\n";
    let out = write_dxf(&read_dxf(src.as_bytes()).unwrap());
    let pairs = dxf_pairs(&out);
    let h = dxf_records(&pairs, "HATCH")[0];
    let f = |code: &str| group(h, code).and_then(|v| v.parse::<f64>().ok());
    assert!(f("52").is_some_and(|a| (a - 30.0).abs() < 1e-9), "{h:?}");
    assert!(f("41").is_some_and(|s| (s - 2.0).abs() < 1e-12), "{h:?}");
    assert_eq!(group(h, "77"), Some("0"), "{h:?}");
}

/// Lightweight polylines of `vertices` vertices each, no widths or bulges: the DXF the DWG bridge
/// writes has two groups a vertex, the DXF the DWG converts back to five.
fn plain_polylines(n: usize, vertices: usize) -> Drawing {
    let mut d = Drawing::new_imperial();
    for i in 0..n {
        let y = i as f64 * 2.0;
        let vertices = (0..vertices).map(|k| PolyVertex::new(Vec2::new(k as f64, y + (k % 2) as f64))).collect();
        let pl = LwPolyline { vertices, closed: false, const_width: 0.0, elevation: 0.0, plinegen: false };
        d.add(&Space::Model, Common::default(), EntityKind::LwPolyline(pl)).unwrap();
    }
    d
}

/// Q6364: a DWG save opening couldn't read is refused before the conversion (the costly step)
/// when the bridge's own count is within the limit but the DXF the DWG converts back to is over
/// it: a built model of 117.7 M bridge groups that converts back to 128.8 M was refused after
/// 78-100 s instead of in the time the DXF check takes. With force it is written as before, and
/// at what reopening reads it saves and reopens.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_dwg_save_over_the_reopen_limit_is_refused_before_converting() {
    let d = plain_polylines(200, 20);
    let save = || write_dwg(&d, Version::R2018, DwgEngine::Bridge);
    let (_, _, bridge) = dxf_write::dwg_bridge(&d, Version::R2018);
    let reopened = cadaddy_dxf::count_tags(&dwg_rendition(&save().unwrap()).unwrap().0).unwrap();
    assert!(reopened > bridge + 200 * 20 * 3, "{reopened} reopening, {bridge} in the bridge DXF");
    let before = BRIDGE_CONVERSIONS.get();
    let e = with_tag_caps(bridge, bridge, save).unwrap_err().to_string();
    assert_eq!(BRIDGE_CONVERSIONS.get(), before, "refused before converting: {e}");
    assert!(e.contains("too large to save as DWG") && e.contains("at least") && e.contains(".cdy") && e.contains("force:true"), "{e}");
    let least: usize = e.split("at least ").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).unwrap();
    assert!(least > bridge && least <= reopened, "{bridge} < {least} <= {reopened}");
    assert!(cadaddy_dxf::with_oversize_allowed(true, || with_tag_caps(bridge, bridge, save)).is_ok());
    let dwg = with_tag_caps(reopened, reopened, save).unwrap();
    assert_eq!(with_tag_caps(reopened, reopened, || read(&dwg, "a.dwg")).unwrap().entity_count(), 200);
}

/// Q6364: the least the save works out is never more than what opening the DWG reads, for every
/// kind of record CADaddy writes (lightweight polylines with and without widths, bulges, a constant
/// width or an elevation; extended data; another program's object) and every DWG version: a save
/// that would reopen is never refused on it.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_least_a_dwg_reopens_with_is_never_over_what_it_reads() {
    let src: String = include_str!("cdy/every_kind.dxf.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (c, v) = l.split_once(' ').unwrap_or((l, ""));
            format!("{c}\n{v}\n")
        })
        .collect();
    let mut d = read_dxf(src.as_bytes()).unwrap();
    for (width, bulge, cw, elevation) in [(0.0, 0.0, 0.0, 0.0), (0.5, 0.0, 0.0, 1.0), (0.0, 0.3, 0.2, 0.0), (0.2, 0.4, 0.0, 2.5)] {
        let mut vertices: Vec<PolyVertex> = (0..10).map(|k| PolyVertex::new(Vec2::new(f64::from(k), 0.0))).collect();
        for v in vertices.iter_mut().step_by(2) {
            (v.start_width, v.end_width, v.bulge) = (width, width, bulge);
        }
        let pl = LwPolyline { vertices, closed: cw > 0.0, const_width: cw, elevation, plinegen: cw > 0.0 };
        d.add(&Space::Model, Common::default(), EntityKind::LwPolyline(pl)).unwrap();
    }
    for (i, e) in many_entities(30).model.iter().enumerate() {
        let mut common = e.common.clone();
        if i % 2 == 0 {
            let tag = |code: i32, value: &str| cadaddy_doc::RawTag { code, value: value.into() };
            common.xdata = vec![tag(1001, "ACME"), tag(1000, "note"), tag(1040, "2.5")].into();
        }
        d.add(&Space::Model, common, e.kind.clone()).unwrap();
    }
    for version in [Version::R2004, Version::R2007, Version::R2010, Version::R2013, Version::R2018] {
        let reopened = cadaddy_dxf::count_tags(&dwg_rendition(&write_dwg(&d, version, DwgEngine::Bridge).unwrap()).unwrap().0).unwrap();
        let floor = reopen_floor(&d, version);
        assert!(floor <= reopened, "{version:?}: at least {floor}, reopening reads {reopened}");
    }
}

/// Q6364: opening a DWG whose DXF form is over the group limit stops the conversion at the limit
/// (the converter is given it) instead of refusing after the whole file is converted; the error
/// names the limit, and a file within it opens whole.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn opening_a_dwg_over_the_group_limit_stops_at_the_limit() {
    let dwg = ac1024_dwg(3000);
    let tags = cadaddy_dxf::count_tags(&dwg_rendition(&dwg).unwrap().0).unwrap();
    let e = with_tag_caps(tags / 4, tags / 4, || read(&dwg, "big.dwg")).unwrap_err().to_string();
    assert!(
        e.contains("drawing too large")
            && e.contains(&format!("more than {} DXF group codes", tags / 4))
            && e.contains("DXF converted from this DWG"),
        "{e}"
    );
    assert!(!e.contains(&tags.to_string()), "the whole file wasn't counted: {e}");
    assert_eq!(with_tag_caps(tags, tags, || read(&dwg, "big.dwg")).unwrap().entity_count(), 3000);
}
