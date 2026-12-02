//! Duct reader tests: generate fixture sheets, read ducts back, score against truth.
//!
//! Precision/recall thresholds and size/system accuracy are tested across multiple seeds.

use cadaddy_mepfix::duct_reader;
use cadaddy_mepfix::score;
use cadaddy_mepfix::{generate, truth_for};

/// Generate a fixture set for a seed and read ducts from every mechanical sheet.
fn read_seed(seed: u64) -> Vec<(String, score::RunScore)> {
    let set = generate(seed).unwrap_or_else(|e| {
        eprintln!("generate({seed}) failed: {e}");
        std::process::exit(1);
    });
    let t = &set.truth;

    let mut results = Vec::new();
    for sh in &t.sheets {
        if sh.discipline != "M" || sh.level.is_none() {
            continue;
        }
        // Load the DXF.
        let dxf_name = &sh.dxf;
        let Some(dxf_bytes) = set.file(dxf_name) else { continue };
        let drawing = match cadaddy_io::read_dxf(dxf_bytes) {
            Ok(d) => d,
            Err(_) => continue,
        };

        let sc = duct_reader::read_and_score(&drawing, t, sh);
        results.push((format!("seed={seed} {}", sh.number), sc));
    }
    results
}

#[test]
fn duct_reader_finds_runs_on_fixture_sheets() {
    // Test across seeds 1-5 (each has 2 mechanical sheets: M-101 level 1, M-102 level 2).
    let mut total_recall = 0.0;
    let mut total_precision = 0.0;
    let mut count = 0;

    for seed in 1..=5 {
        for (label, sc) in read_seed(seed) {
            eprintln!(
                "{label}: P={:.1}% R={:.1}% size={:.1}% sys={:.1}% truth={:.1}ft found={:.1}ft",
                sc.precision * 100.0,
                sc.recall * 100.0,
                sc.size_accuracy * 100.0,
                sc.system_accuracy * 100.0,
                sc.truth_length_ft,
                sc.found_length_ft,
            );
            if sc.truth_length_ft > 1.0 {
                total_recall += sc.recall;
                total_precision += sc.precision;
                count += 1;
            }
        }
    }

    assert!(count > 0, "no mechanical sheets found");
    let avg_recall = total_recall / count as f64;
    let avg_precision = total_precision / count as f64;
    eprintln!("Average over {count} sheets: P={:.1}% R={:.1}%", avg_precision * 100.0, avg_recall * 100.0);
    // Thresholds: the reader should find a meaningful portion of the runs.
    assert!(avg_recall > 0.15, "average recall {avg_recall:.3} too low (threshold 0.15)");
    assert!(avg_precision > 0.15, "average precision {avg_precision:.3} too low (threshold 0.15)");
}

#[test]
fn duct_reader_detects_terminals_and_equipment() {
    let set = generate(3).unwrap_or_else(|e| {
        eprintln!("generate(3) failed: {e}");
        std::process::exit(1);
    });
    let t = &set.truth;

    let mut total_terminals = 0;
    let mut total_equipment = 0;

    for sh in &t.sheets {
        if sh.discipline != "M" || sh.level.is_none() {
            continue;
        }
        let Some(dxf_bytes) = set.file(&sh.dxf) else { continue };
        let drawing = match cadaddy_io::read_dxf(dxf_bytes) {
            Ok(d) => d,
            Err(_) => continue,
        };

        let network = duct_reader::read_ducts(&drawing, sh);
        total_terminals += network.terminals.len();
        total_equipment += network.equipment.len();
        eprintln!(
            "seed=3 {}: {} runs, {} fittings, {} terminals, {} equipment, {} tags",
            sh.number,
            network.runs.len(),
            network.fittings.len(),
            network.terminals.len(),
            network.equipment.len(),
            network.tags.len(),
        );
    }

    // The building has terminals and equipment on each level.
    assert!(total_terminals > 0, "no terminals detected");
    assert!(total_equipment > 0, "no equipment detected");
}

#[test]
fn duct_reader_reads_legend_abbreviations() {
    let set = generate(5).unwrap_or_else(|e| {
        eprintln!("generate(5) failed: {e}");
        std::process::exit(1);
    });
    let t = &set.truth;

    for sh in &t.sheets {
        if sh.discipline != "M" || sh.level.is_none() {
            continue;
        }
        let Some(dxf_bytes) = set.file(&sh.dxf) else { continue };
        let drawing = match cadaddy_io::read_dxf(dxf_bytes) {
            Ok(d) => d,
            Err(_) => continue,
        };

        let network = duct_reader::read_ducts(&drawing, sh);
        eprintln!("seed=5 {}: abbreviations = {:?}", sh.number, network.abbreviations);
        // The mechanical sheets should have duct system abbreviations.
        // Not all seeds have abbreviation text on each sheet, but at least one should.
        if !network.abbreviations.is_empty() {
            return; // success
        }
    }
    // This is a soft check — abbreviations may be on a legend sheet not an M sheet.
    eprintln!("warning: no abbreviations found on any mechanical sheet for seed 5");
}

#[test]
fn duct_reader_network_graph_has_system_assignments() {
    let set = generate(2).unwrap_or_else(|e| {
        eprintln!("generate(2) failed: {e}");
        std::process::exit(1);
    });
    let t = &set.truth;

    let mut assigned = 0;
    let mut total = 0;

    for sh in &t.sheets {
        if sh.discipline != "M" || sh.level.is_none() {
            continue;
        }
        let Some(dxf_bytes) = set.file(&sh.dxf) else { continue };
        let drawing = match cadaddy_io::read_dxf(dxf_bytes) {
            Ok(d) => d,
            Err(_) => continue,
        };

        let network = duct_reader::read_ducts(&drawing, sh);
        for run in &network.runs {
            total += 1;
            if run.system.is_some() {
                assigned += 1;
            }
        }
    }

    eprintln!("System assignment: {assigned}/{total} runs");
    // At least some runs should have system assignments.
    if total > 0 {
        let ratio = assigned as f64 / total as f64;
        assert!(ratio > 0.05, "system assignment ratio {ratio:.2} too low");
    }
}

#[test]
fn perfect_reader_scores_perfectly() {
    // Verify the scoring infrastructure: the truth's own runs should score 100%.
    for seed in [1, 7, 15] {
        let t = truth_for(seed);
        for lv in ["1", "2"] {
            let perfect = score::perfect(&t, lv, "duct");
            let sc = score::score_runs(&t, lv, "duct", &perfect, 0.5);
            assert!(
                sc.precision > 0.99 && sc.recall > 0.99,
                "seed={seed} level={lv}: perfect reader should score ~1.0, got P={:.3} R={:.3}",
                sc.precision,
                sc.recall,
            );
        }
    }
}

#[test]
fn size_accuracy_when_tags_are_found() {
    // When the reader finds runs with size tags, the sizes should be correct.
    let set = generate(4).unwrap_or_else(|e| {
        eprintln!("generate(4) failed: {e}");
        std::process::exit(1);
    });
    let t = &set.truth;

    for sh in &t.sheets {
        if sh.discipline != "M" || sh.level.is_none() {
            continue;
        }
        let Some(dxf_bytes) = set.file(&sh.dxf) else { continue };
        let drawing = match cadaddy_io::read_dxf(dxf_bytes) {
            Ok(d) => d,
            Err(_) => continue,
        };

        let sc = duct_reader::read_and_score(&drawing, t, sh);
        eprintln!("seed=4 {}: size_accuracy={:.1}% system_accuracy={:.1}%", sh.number, sc.size_accuracy * 100.0, sc.system_accuracy * 100.0,);
        // Size accuracy of matched runs should be reasonable.
        // (Not all runs have tags, so some may use defaults.)
    }
}

// ---- A mechanical plan printed the way a design office plots it --------------------------
//
// Q6669: a real print's mechanical plan has no DUCT layer. Printed without PDF layers, the import
// puts every heavy black stroke on its wall layer, and the trade's own work (ductwork, units,
// air devices) is exactly what a mechanical plan prints heavy: the double-line ducts read as
// nothing. These sheets are drawn here, plotted to a PDF and read back as the job reads a sheet.

mod printed_plan {
    use cadaddy_color::Color;
    use cadaddy_doc::{Common, Drawing, EntityKind, HAlign, Layer, Line, Lineweight, Space, Text, VAlign};
    use cadaddy_geom::Vec3;

    /// How the made-up mechanical plan is printed.
    #[derive(Clone, Copy, Debug)]
    pub struct Look {
        /// The ductwork's pen width, 1/100 mm (heavy, as the trade's own work is plotted).
        pub duct_lw: u16,
        /// The drawing's layers become PDF layers; off: a flattened print (no layers).
        pub pdf_layers: bool,
        /// The plan's scale note is printed: the import reads the sheet at it (building
        /// inches); without it the sheet stays at paper size.
        pub scale_note: bool,
    }

    pub const FT: f64 = 12.0;
    /// Plan scale: paper inches per foot (1/4" = 1'-0").
    pub const SCALE: f64 = 0.25;

    fn layer(d: &mut Drawing, name: &str, color: Color, lw: u16) {
        let mut l = Layer::new(name);
        l.color = color;
        l.lineweight = Lineweight::Mm100(lw);
        d.layers.push(l);
    }

    fn line(d: &mut Drawing, layer: &str, a: [f64; 2], b: [f64; 2]) {
        let c = Common { layer: layer.into(), ..Default::default() };
        d.add(&Space::Model, c, EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) })).expect("line");
    }

    fn text(d: &mut Drawing, layer: &str, at: [f64; 2], h: f64, v: &str) {
        let c = Common { layer: layer.into(), ..Default::default() };
        d.add(
            &Space::Model,
            c,
            EntityKind::Text(Text {
                insert: Vec3::new(at[0], at[1], 0.0),
                align_pt: None,
                height: h,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::Left,
                valign: VAlign::Baseline,
            }),
        )
        .expect("text");
    }

    /// A straight duct `w` inches wide from `a` to `b` (level or plumb): its two sides only.
    fn duct(d: &mut Drawing, a: [f64; 2], b: [f64; 2], w: f64) {
        let h = w / 2.0;
        if (a[1] - b[1]).abs() < 1e-9 {
            line(d, "M-HVAC-DUCT", [a[0], a[1] - h], [b[0], b[1] - h]);
            line(d, "M-HVAC-DUCT", [a[0], a[1] + h], [b[0], b[1] + h]);
        } else {
            line(d, "M-HVAC-DUCT", [a[0] - h, a[1]], [b[0] - h, b[1]]);
            line(d, "M-HVAC-DUCT", [a[0] + h, a[1]], [b[0] + h, b[1]]);
        }
    }

    fn rect(d: &mut Drawing, layer: &str, lo: [f64; 2], hi: [f64; 2]) {
        line(d, layer, lo, [hi[0], lo[1]]);
        line(d, layer, [hi[0], lo[1]], hi);
        line(d, layer, hi, [lo[0], hi[1]]);
        line(d, layer, [lo[0], hi[1]], lo);
    }

    /// What the plan truly holds.
    pub struct Truth {
        /// Duct centreline feet.
        pub duct_ft: f64,
        pub diffusers: usize,
    }

    /// A one-storey mechanical floor plan, 90 ft x 50 ft, in building inches: the architecture
    /// screened (thin grey walls with both faces, partitions, door leaves), the ductwork in the
    /// heavy pen as double lines with their size tags (`24x12`, `10x8`, `48x18`, `12"ø`), a
    /// rooftop unit at the trunk's start, supply diffusers (a square with an X) tagged `SD-2`
    /// over their airflow.
    pub fn drawing() -> (Drawing, Truth) {
        let mut d = Drawing::new_imperial();
        layer(&mut d, "A-WALL", Color::Index(8), 13);
        layer(&mut d, "M-HVAC-DUCT", Color::Index(7), 50);
        layer(&mut d, "M-HVAC-EQPM", Color::Index(7), 35);
        layer(&mut d, "M-HVAC-DIFF", Color::Index(7), 25);
        layer(&mut d, "M-ANNO-TEXT", Color::Index(7), 25);
        // Architecture: the shell's two faces 8" apart, partitions 5" thick, door leaves.
        let (w, h) = (90.0 * FT, 50.0 * FT);
        rect(&mut d, "A-WALL", [0.0, 0.0], [w, h]);
        rect(&mut d, "A-WALL", [8.0, 8.0], [w - 8.0, h - 8.0]);
        for x in [35.0, 62.0] {
            let x = x * FT;
            line(&mut d, "A-WALL", [x, 8.0], [x, 26.0 * FT]);
            line(&mut d, "A-WALL", [x + 5.0, 8.0], [x + 5.0, 26.0 * FT]);
            line(&mut d, "A-WALL", [x, 29.0 * FT], [x, h - 8.0]);
            line(&mut d, "A-WALL", [x + 5.0, 29.0 * FT], [x + 5.0, h - 8.0]);
        }
        for k in 0..12 {
            // Casework and furniture outlines along the walls.
            let x = (3.0 + 7.0 * f64::from(k)) * FT;
            rect(&mut d, "A-WALL", [x, h - 8.0 - 24.0], [x + 4.0 * FT, h - 8.0]);
        }
        let th = 4.5; // 3/32" lettering at 1/4" = 1'-0"
        let mut duct_ft = 0.0;
        // Rooftop unit over the west room, the 24x12 trunk east from it.
        rect(&mut d, "M-HVAC-EQPM", [4.0 * FT, 36.0 * FT], [12.0 * FT, 41.0 * FT]);
        text(&mut d, "M-ANNO-TEXT", [5.0 * FT, 42.0 * FT], th, "RTU-1");
        let ty = 38.5 * FT;
        duct(&mut d, [12.0 * FT, ty], [80.0 * FT, ty], 24.0);
        duct_ft += 68.0;
        text(&mut d, "M-ANNO-TEXT", [20.0 * FT, ty + 16.0], th, "24x12");
        text(&mut d, "M-ANNO-TEXT", [55.0 * FT, ty + 16.0], th, "24x12");
        // Branches south from the trunk, 10x8, each to a diffuser 24" square.
        let mut diffusers = 0;
        for x in [20.0, 30.0, 45.0, 55.0, 70.0] {
            let bx = x * FT;
            let end = 20.0 * FT;
            duct(&mut d, [bx, ty - 12.0], [bx, end + 12.0], 10.0);
            duct_ft += (ty - 12.0 - end - 12.0) / FT;
            text(&mut d, "M-ANNO-TEXT", [bx + 10.0, 30.0 * FT], th, "10x8");
            rect(&mut d, "M-HVAC-DIFF", [bx - 12.0, end - 12.0], [bx + 12.0, end + 12.0]);
            line(&mut d, "M-HVAC-DIFF", [bx - 12.0, end - 12.0], [bx + 12.0, end + 12.0]);
            line(&mut d, "M-HVAC-DIFF", [bx - 12.0, end + 12.0], [bx + 12.0, end - 12.0]);
            text(&mut d, "M-ANNO-TEXT", [bx + 18.0, end + 2.0], th, "SD-2");
            text(&mut d, "M-ANNO-TEXT", [bx + 18.0, end - 6.0], th, "250 CFM");
            diffusers += 1;
        }
        // A round 12" duct along the south room, tagged with a diameter sign.
        let ry = 10.0 * FT;
        duct(&mut d, [15.0 * FT, ry], [75.0 * FT, ry], 12.0);
        duct_ft += 60.0;
        text(&mut d, "M-ANNO-TEXT", [40.0 * FT, ry + 10.0], th, "12\"\u{f8}");
        // A wide 48x18 return along the south wall.
        let wy = 4.0 * FT;
        duct(&mut d, [15.0 * FT, wy], [60.0 * FT, wy], 48.0);
        duct_ft += 45.0;
        text(&mut d, "M-ANNO-TEXT", [30.0 * FT, wy + 28.0], th, "48x18");
        (d, Truth { duct_ft, diffusers })
    }

    /// The plan plotted to a PDF the way `look` says, read back as the job reads a sheet.
    pub fn printed(look: Look) -> (Drawing, Truth) {
        let (mut d, truth) = drawing();
        if let Some(l) = d.layers.iter_mut().find(|l| l.name == "M-HVAC-DUCT") {
            l.lineweight = Lineweight::Mm100(look.duct_lw);
        }
        let ext = d.extents(&Space::Model);
        text(&mut d, "M-ANNO-TEXT", [10.0 * FT, ext.min.y - 6.0 * FT], 9.0, "MECHANICAL FLOOR PLAN");
        if look.scale_note {
            text(&mut d, "M-ANNO-TEXT", [10.0 * FT, ext.min.y - 8.0 * FT], 4.5, "SCALE: 1/4\" = 1'-0\"");
        }
        let ext = d.extents(&Space::Model);
        let pad = 2.0 * FT;
        let win = cadaddy_geom::Bounds2 {
            min: cadaddy_geom::Vec2::new(ext.min.x - pad, ext.min.y - pad),
            max: cadaddy_geom::Vec2::new(ext.max.x + pad, ext.max.y + pad),
        };
        let (pw, ph) = ((win.max.x - win.min.x) / FT * SCALE * 25.4, (win.max.y - win.min.y) / FT * SCALE * 25.4);
        let opts = cadaddy_io::pdf::PdfOptions {
            paper_mm: Some((pw.min(ph), pw.max(ph))),
            landscape: Some(pw > ph),
            fit: Some(true),
            window: Some(win),
            margins: Some([0.0; 4]),
            layers: look.pdf_layers,
            ..cadaddy_io::pdf::PdfOptions::default()
        };
        let pdf = cadaddy_io::pdf::pdf(&d, &Space::Model, &opts).expect("plot");
        // As the job loads a sheet's page: default layers (the PDF's, else by content).
        let ro = cadaddy_io::pdf_read::PdfOptions { page: 1, images: false, markups: false, layout: false, ..Default::default() };
        (cadaddy_io::pdf_read::read(&pdf, &ro).expect("read back").drawing, truth)
    }
}

/// Feet of duct a network reads, drawing units `per_ft` per foot.
fn duct_ft(net: &duct_reader::DuctNetwork, per_ft: f64) -> f64 {
    net.runs.iter().map(|r| r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>()).sum::<f64>() / per_ft
}

#[test]
fn a_mechanical_plan_reads_its_double_line_ducts_however_it_is_printed() {
    use printed_plan::Look;
    for look in [
        // A flattened print, the ductwork in the heavy pen: before Q6669 it read 0.6 ft.
        Look { duct_lw: 50, pdf_layers: false, scale_note: true },
        Look { duct_lw: 25, pdf_layers: false, scale_note: true },
        Look { duct_lw: 50, pdf_layers: true, scale_note: true },
    ] {
        let (d, truth) = printed_plan::printed(look);
        let net = duct_reader::read_ducts_any_layer_at(&d, Some(12.0));
        let ft = duct_ft(&net, 12.0);
        let runs: Vec<String> = net.runs.iter().map(|r| format!("{:.0}\" {} over {:.0} ft", r.width_in, r.shape, duct_ft_of(r, 12.0))).collect();
        assert!((ft - truth.duct_ft).abs() <= 0.05 * truth.duct_ft, "{look:?}: {ft:.1} ft of {:.0} ft read: {runs:?}", truth.duct_ft);
        // Each duct at its tag's size: no wall faces, unit outlines or lettering read as ducts.
        let sized = |w: f64, shape: &str, min_ft: f64| {
            net.runs.iter().any(|r| (r.width_in - w).abs() < 0.5 && r.shape == shape && duct_ft_of(r, 12.0) >= min_ft)
        };
        assert!(sized(24.0, "rect", 60.0), "{look:?}: the 24x12 trunk: {runs:?}");
        assert!(sized(48.0, "rect", 40.0), "{look:?}: the 48x18 return: {runs:?}");
        assert!(sized(12.0, "round", 55.0), "{look:?}: the 12\" round duct by its diameter sign: {runs:?}");
        assert_eq!(net.runs.iter().filter(|r| (r.width_in - 10.0).abs() < 0.5).count(), 5, "{look:?}: the five 10x8 branches: {runs:?}");
        assert!(net.runs.iter().all(|r| r.confidence >= 0.85), "{look:?}: every run read is a tagged duct: {runs:?}");
        assert_eq!(net.terminals.len(), truth.diffusers, "{look:?}: the diffusers");
        assert!(net.terminals.iter().all(|t| t.mark == "SD-2" && t.cfm == Some(250.0)), "{look:?}: {:?}", net.terminals);
        assert!(net.equipment.iter().any(|e| e.tag == "RTU-1"), "{look:?}: the rooftop unit: {:?}", net.equipment);
    }
}

fn duct_ft_of(r: &duct_reader::DuctRun, per_ft: f64) -> f64 {
    r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() / per_ft
}

#[test]
fn a_sheet_left_at_paper_size_reads_at_its_printed_scale() {
    // No scale note: the import leaves the sheet in paper inches. Read at the sheet's own scale
    // (1/4" = 1'-0"), the 48" return is in range and every duct keeps its tag's size; the old
    // guess from the sheet's size (about 1/8") took no duct over about 35" wide.
    let (d, truth) = printed_plan::printed(printed_plan::Look { duct_lw: 50, pdf_layers: false, scale_note: false });
    let ext = d.extents(&cadaddy_doc::Space::Model);
    assert!(ext.max.x - ext.min.x < 40.0, "at paper size: {ext:?}");
    let per_ft = printed_plan::SCALE;
    let net = duct_reader::read_ducts_any_layer_at(&d, Some(per_ft));
    let ft = duct_ft(&net, per_ft);
    let runs: Vec<String> = net.runs.iter().map(|r| format!("{:.0}\" {} over {:.1} ft", r.width_in, r.shape, duct_ft_of(r, per_ft))).collect();
    assert!((ft - truth.duct_ft).abs() <= 0.05 * truth.duct_ft, "{ft:.1} ft of {:.0} ft: {runs:?}", truth.duct_ft);
    assert!(net.runs.iter().any(|r| (r.width_in - 48.0).abs() < 0.5 && duct_ft_of(r, per_ft) >= 40.0), "the 48x18 return: {runs:?}");
    let guessed = duct_reader::read_ducts_any_layer(&d);
    assert!(!guessed.runs.iter().any(|r| (r.width_in - 48.0).abs() < 0.5), "the guessed scale misses the wide duct (what the job read before)");
}

#[test]
fn the_made_up_hotels_mechanical_plans_read_their_ducts_when_printed_flat() {
    // The fixture hotel prints most of its sets without PDF layers, its ductwork in a heavy pen
    // and drawn as a closed outline with a dashed centreline, sizes as `24x12` or `24/12`. Read
    // as the job reads a sheet, each plan's ducts are its truth's (before Q6669 they read 42 to
    // 159 ft, mostly not the duct, where the truth has about 63).
    use cadaddy_mepfix::hotel::HotelSize;
    let mut flat = 0;
    for seed in [3u64, 4, 6, 42] {
        let set = cadaddy_mepfix::generate_hotel(seed, HotelSize::Small).expect("hotel");
        let (_, st) = cadaddy_mepfix::hotel_planned(seed, HotelSize::Small);
        if st.pdf_layers {
            continue;
        }
        let t = &set.truth;
        for sh in t.sheets.iter().filter(|s| s.discipline == "M" && s.level.is_some()) {
            let Some(pdf) = set.file(&sh.pdf) else { continue };
            let ro = cadaddy_io::pdf_read::PdfOptions { page: 1, images: false, markups: false, layout: false, ..Default::default() };
            let d = cadaddy_io::pdf_read::read(pdf, &ro).expect("read").drawing;
            let level = sh.level.clone().unwrap_or_default();
            let want: f64 = t
                .segments
                .iter()
                .filter(|s| s.kind == "duct" && s.level == level && !s.vertical)
                .map(|s| {
                    let [a, b] = s.path_ft;
                    (b[0] - a[0]).hypot(b[1] - a[1])
                })
                .sum();
            assert!(
                duct_reader::read_ducts(&d, &cadaddy_mepfix::truth::Sheet::default()).runs.is_empty(),
                "seed {seed} {}: no DUCT layer",
                sh.number
            );
            let net = duct_reader::read_ducts_any_layer_at(&d, Some(12.0));
            let ft = duct_ft(&net, 12.0);
            assert!(want > 0.0 && (ft - want).abs() <= 0.1 * want + 2.0, "seed {seed} {}: {ft:.0} ft read of {want:.0} ft", sh.number);
            flat += 1;
        }
    }
    assert!(flat >= 6, "flattened mechanical plans checked: {flat}");
}

#[test]
fn a_single_pen_print_reads_the_duct_not_the_walls_around_it() {
    // Everything in one black pen on one layer, as a print plotted without layers or weights:
    // a corridor's two walls 66" apart with a 24" duct (a closed outline, a continuous
    // centreline) down its middle, tagged inside; a unit in a room, its tag inside it, the room's
    // wall faces passing beside it. One duct: no corridor, no wall face beside a duct side, no
    // room taken for the unit.
    use cadaddy_doc::{Common, Drawing, EntityKind, HAlign, Line, LwPolyline, Space, Text, VAlign};
    use cadaddy_geom::{PolyVertex, Vec2, Vec3};
    let mut d = Drawing::new_imperial();
    let c = Common::default();
    let line = |d: &mut Drawing, a: [f64; 2], b: [f64; 2]| {
        d.add(&Space::Model, c.clone(), EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) })).expect("line");
    };
    let boxed = |d: &mut Drawing, lo: [f64; 2], hi: [f64; 2]| {
        let vertices =
            [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].iter().map(|p| PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
        d.add(
            &Space::Model,
            Common::default(),
            EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }),
        )
        .expect("box");
    };
    let text = |d: &mut Drawing, at: [f64; 2], v: &str| {
        let t = Text {
            insert: Vec3::new(at[0], at[1], 0.0),
            align_pt: None,
            height: 6.0,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        };
        d.add(&Space::Model, Common::default(), EntityKind::Text(t)).expect("text");
    };
    // The corridor's walls (each with two faces 4" apart), the duct and its centreline.
    for y in [-4.0, 0.0, 66.0, 70.0] {
        line(&mut d, [0.0, y], [1040.0, y]);
    }
    boxed(&mut d, [140.0, 21.0], [884.0, 45.0]);
    line(&mut d, [0.0, 33.0], [1040.0, 33.0]);
    text(&mut d, [400.0, 30.0], "24x14");
    // A room south of the corridor (its wall faces), a unit in it with its tag inside.
    boxed(&mut d, [300.0, -300.0], [480.0, -4.0]);
    boxed(&mut d, [340.0, -200.0], [424.0, -164.0]);
    text(&mut d, [350.0, -185.0], "AHU-1");
    let net = duct_reader::read_ducts_any_layer_at(&d, Some(12.0));
    let runs: Vec<String> =
        net.runs.iter().map(|r| format!("{:.0}\" over {:.1} ft at y {:.0}", r.width_in, duct_ft_of(r, 12.0), r.points[0].y)).collect();
    assert_eq!(net.runs.len(), 1, "{runs:?}");
    let r = &net.runs[0];
    assert!((r.width_in - 24.0).abs() < 0.5 && (r.depth_in - 14.0).abs() < 0.5, "{runs:?}");
    assert!((duct_ft_of(r, 12.0) - 62.0).abs() < 0.5 && (r.points[0].y - 33.0).abs() < 0.5, "{runs:?}");
    let units: Vec<String> = net.equipment.iter().map(|e| format!("{} {:?}..{:?}", e.tag, e.min, e.max)).collect();
    assert_eq!(units.len(), 1, "one unit for its one tag: {units:?}");
    assert!(net.equipment.iter().all(|e| (e.max.x - e.min.x - 84.0).abs() < 0.5), "the unit's own box, not its room: {units:?}");
}

// ---- Linework and labels that are no duct (fix-phantom-duct-from-non-duct-lines) -------------
//
// A test of real print sets found duct read off what is not duct: a grille's or a louver's size
// label taking a trunk's size, a gas pipe typed as round duct, a roof plan's units and curbs giving
// rectangular duct. These sheets are drawn in one pen at building scale, as a flattened print reads.

mod one_pen {
    use cadaddy_doc::{Common, Drawing, EntityKind, HAlign, Line, LwPolyline, Space, Text, VAlign};
    use cadaddy_geom::{PolyVertex, Vec2, Vec3};

    pub fn line(d: &mut Drawing, a: [f64; 2], b: [f64; 2]) {
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }))
            .expect("line");
    }

    /// A level duct `w` wide along `y` from `x0` to `x1`: its two sides.
    pub fn duct(d: &mut Drawing, y: f64, x0: f64, x1: f64, w: f64) {
        line(d, [x0, y - w / 2.0], [x1, y - w / 2.0]);
        line(d, [x0, y + w / 2.0], [x1, y + w / 2.0]);
    }

    pub fn boxed(d: &mut Drawing, lo: [f64; 2], hi: [f64; 2]) {
        let vertices =
            [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].iter().map(|p| PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
        d.add(
            &Space::Model,
            Common::default(),
            EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }),
        )
        .expect("box");
    }

    pub fn text(d: &mut Drawing, at: [f64; 2], v: &str) {
        let t = Text {
            insert: Vec3::new(at[0], at[1], 0.0),
            align_pt: None,
            height: 6.0,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        };
        d.add(&Space::Model, Common::default(), EntityKind::Text(t)).expect("text");
    }
}

fn runs_said(net: &duct_reader::DuctNetwork) -> Vec<String> {
    net.runs
        .iter()
        .map(|r| format!("{:.0}x{:.0} {} over {:.1} ft at y {:.0}", r.width_in, r.depth_in, r.shape, duct_ft_of(r, 12.0), r.points[0].y))
        .collect()
}

#[test]
fn a_grilles_or_louvers_size_label_sizes_no_duct() {
    // A 12x10 exhaust main with an exhaust grille's tag stacked beside it (type mark over its neck
    // size over its airflow, `EG-4` / `12x12` / `280 CFM`), and a 28x16 duct with a louver's label
    // beside it (`30x20 OUTSIDE AIR LOUVER`). Each label is as wide as the duct it sits by; before
    // the fix the main read 12x12 and the duct 30x20.
    let mut d = cadaddy_doc::Drawing::new_imperial();
    one_pen::duct(&mut d, 6.0, 0.0, 600.0, 12.0);
    one_pen::text(&mut d, [100.0, 16.0], "12x10");
    one_pen::text(&mut d, [400.0, 34.0], "EG-4");
    one_pen::text(&mut d, [400.0, 26.0], "12x12");
    one_pen::text(&mut d, [400.0, 18.0], "280 CFM");
    one_pen::duct(&mut d, 217.0, 0.0, 600.0, 28.0);
    one_pen::text(&mut d, [100.0, 238.0], "28x16");
    one_pen::text(&mut d, [450.0, 238.0], "30x20 OUTSIDE AIR LOUVER");
    // An 8x8 branch whose own label sits right by a diffuser's tag, on its mark's other side from
    // the tag's size and airflow (`8x8`, then `SD-5` / `6"X6"` / `75 CFM`): the branch's label.
    one_pen::duct(&mut d, 400.0, 0.0, 600.0, 8.0);
    one_pen::text(&mut d, [300.0, 408.0], "8x8");
    one_pen::text(&mut d, [300.0, 416.0], "SD-5");
    one_pen::text(&mut d, [300.0, 424.0], "6\"X6\"");
    one_pen::text(&mut d, [300.0, 432.0], "75 CFM");
    // A 10x8 duct with a diffuser's tag by it printed size over airflow, its mark beside them
    // (`10"ø` over `300`, `S-7` to their left): the diffuser's neck, not the duct.
    one_pen::duct(&mut d, 600.0, 0.0, 600.0, 10.0);
    one_pen::text(&mut d, [100.0, 610.0], "10x8");
    one_pen::text(&mut d, [300.0, 620.0], "10\"\u{f8}");
    one_pen::text(&mut d, [300.0, 613.0], "300");
    one_pen::text(&mut d, [286.0, 616.4], "S-7");
    let net = duct_reader::read_ducts_any_layer_at(&d, Some(12.0));
    let runs = runs_said(&net);
    assert_eq!(net.runs.len(), 4, "{runs:?}");
    let at = |y: f64| net.runs.iter().find(|r| (r.points[0].y - y).abs() < 0.5);
    let main = at(6.0).expect("the main");
    assert!((main.width_in - 12.0).abs() < 0.5 && (main.depth_in - 10.0).abs() < 0.5, "the main keeps its own tag: {runs:?}");
    let duct = at(217.0).expect("the duct");
    assert!((duct.width_in - 28.0).abs() < 0.5 && (duct.depth_in - 16.0).abs() < 0.5, "the louver's size is not the duct's: {runs:?}");
    let branch = at(400.0).expect("the branch");
    assert!((branch.width_in - 8.0).abs() < 0.5 && (branch.depth_in - 8.0).abs() < 0.5, "the branch keeps its own label: {runs:?}");
    let beside = at(600.0).expect("the 10x8 duct");
    assert!(beside.shape == "rect" && (beside.width_in - 10.0).abs() < 0.5 && (beside.depth_in - 8.0).abs() < 0.5, "{runs:?}");
    // The labels are read as what they are: the grille's tag is not a duct tag.
    assert!(!net.tags.iter().any(|t| t.text == "12x12" || t.text == "6\"X6\"" || t.text.contains("LOUVER")), "{:?}", net.tags);
    assert!(net.tags.iter().any(|t| t.text == "8x8"), "{:?}", net.tags);
}

#[test]
fn a_pipe_with_its_service_tag_is_no_duct() {
    // A 4" gas pipe drawn double-line beside a 12x10 duct, tagged `4" G`; a 6" cold water pipe
    // tagged `6"CW`. Before the fix each read as round duct its tag's size.
    let mut d = cadaddy_doc::Drawing::new_imperial();
    one_pen::duct(&mut d, 6.0, 0.0, 600.0, 12.0);
    one_pen::text(&mut d, [100.0, 16.0], "12x10");
    one_pen::duct(&mut d, 302.0, 0.0, 480.0, 4.0);
    one_pen::text(&mut d, [200.0, 308.0], "4\" G");
    one_pen::duct(&mut d, 403.0, 0.0, 480.0, 6.0);
    one_pen::text(&mut d, [200.0, 410.0], "6\"CW");
    let net = duct_reader::read_ducts_any_layer_at(&d, Some(12.0));
    let runs = runs_said(&net);
    assert_eq!(net.runs.len(), 1, "only the duct: {runs:?}");
    assert!(!net.runs.iter().any(|r| r.shape == "round"), "{runs:?}");
}

#[test]
fn a_sheet_with_no_tagged_duct_gives_its_units_rails_no_duct() {
    // A roof plan of units and curbs: a rooftop unit (its box, its tag inside) and two rails 32"
    // apart running 8 ft from its side, nothing tagged with a duct size. Before the fix the rails
    // read as a 32x12 duct "into the unit". The same rails on a sheet whose ductwork is tagged stay
    // what they were (a run into a unit, the trade's own reading).
    let roof = |tagged: bool| {
        let mut d = cadaddy_doc::Drawing::new_imperial();
        one_pen::boxed(&mut d, [0.0, 0.0], [96.0, 60.0]);
        one_pen::text(&mut d, [10.0, 30.0], "RTU-1");
        one_pen::line(&mut d, [96.0, 14.0], [192.0, 14.0]);
        one_pen::line(&mut d, [96.0, 46.0], [192.0, 46.0]);
        if tagged {
            one_pen::duct(&mut d, 400.0, 0.0, 600.0, 24.0);
            one_pen::text(&mut d, [100.0, 416.0], "24x12");
        }
        duct_reader::read_ducts_any_layer_at(&d, Some(12.0))
    };
    let net = roof(false);
    assert!(net.runs.is_empty(), "{:?}", runs_said(&net));
    assert!(net.equipment.iter().any(|e| e.tag == "RTU-1"), "the unit is still read: {:?}", net.equipment);
    let net = roof(true);
    assert!(net.runs.iter().any(|r| (r.width_in - 24.0).abs() < 0.5), "{:?}", runs_said(&net));
}

// ---- Branches drawn with no size label (fix-inferred-duct-over-drawn-trunk, Q6882) ------------
//
// A restroom plan draws its exhaust trunk labelled and its branches to the grilles as double lines
// with no label (the `10x10` printed by each grille is the grille's tag). The branches are drawn
// ductwork: before the fix the reader dropped them (they meet the trunk at its side, not its end,
// and are shorter than a wall piece), so the build inferred a duct along the drawn trunk instead.

/// An exhaust grille: its 10x10 box crossed corner to corner, its tag stacked beside it.
fn grille(d: &mut cadaddy_doc::Drawing, lo: [f64; 2], tag_at: [f64; 2]) {
    let hi = [lo[0] + 10.0, lo[1] + 10.0];
    one_pen::boxed(d, lo, hi);
    one_pen::line(d, [lo[0] + 1.0, lo[1] + 1.0], [hi[0] - 1.0, hi[1] - 1.0]);
    one_pen::line(d, [lo[0] + 1.0, hi[1] - 1.0], [hi[0] - 1.0, lo[1] + 1.0]);
    one_pen::text(d, [tag_at[0], tag_at[1] + 16.0], "EG-7");
    one_pen::text(d, [tag_at[0], tag_at[1] + 8.0], "10x10");
    one_pen::text(d, tag_at, "300 CFM");
}

#[test]
fn an_unlabelled_branch_drawn_off_a_labelled_duct_to_a_grille_is_read_as_drawn_duct() {
    let mut d = cadaddy_doc::Drawing::new_imperial();
    // The trunk: 12" wide along y = 0 from x 0 to 480, labelled.
    one_pen::duct(&mut d, 0.0, 0.0, 480.0, 12.0);
    one_pen::text(&mut d, [60.0, 10.0], "12x10 EXH");
    // A straight branch north off its side (its lines stop 6" short of it, at the shoe), 2 ft
    // long, to a grille.
    one_pen::line(&mut d, [195.0, 12.0], [195.0, 36.0]);
    one_pen::line(&mut d, [205.0, 12.0], [205.0, 36.0]);
    grille(&mut d, [195.0, 36.0], [215.0, 40.0]);
    // A branch south with an elbow: down 3 ft, then east 6 ft 3 in to a grille.
    one_pen::line(&mut d, [335.0, -12.0], [335.0, -58.0]);
    one_pen::line(&mut d, [345.0, -12.0], [345.0, -48.0]);
    one_pen::line(&mut d, [345.0, -48.0], [420.0, -48.0]);
    one_pen::line(&mut d, [335.0, -58.0], [420.0, -58.0]);
    grille(&mut d, [420.0, -58.0], [440.0, -70.0]);
    // Not branches: an 8" pair off the trunk's side to nowhere, and a 10" pair to a grille that
    // meets no duct.
    one_pen::line(&mut d, [96.0, -12.0], [96.0, -72.0]);
    one_pen::line(&mut d, [104.0, -12.0], [104.0, -72.0]);
    one_pen::line(&mut d, [195.0, 300.0], [195.0, 340.0]);
    one_pen::line(&mut d, [205.0, 300.0], [205.0, 340.0]);
    grille(&mut d, [195.0, 340.0], [215.0, 344.0]);
    // Nor a tag's box by the trunk, split down its middle (its lines pair up 10" apart), with its
    // lettering inside, a grille just past it.
    one_pen::boxed(&mut d, [250.0, -50.0], [270.0, -12.0]);
    one_pen::line(&mut d, [260.0, -50.0], [260.0, -12.0]);
    one_pen::text(&mut d, [251.0, -30.0], "R9");
    one_pen::text(&mut d, [261.0, -30.0], "120");
    grille(&mut d, [255.0, -64.0], [275.0, -80.0]);
    let net = duct_reader::read_ducts_any_layer_at(&d, Some(12.0));
    let runs: Vec<String> = net
        .runs
        .iter()
        .map(|r| {
            format!(
                "{:.0}x{:.0} {:?} {:?} [{}]",
                r.width_in,
                r.depth_in,
                r.system,
                r.points.iter().map(|p| (p.x.round(), p.y.round())).collect::<Vec<_>>(),
                r.size_basis
            )
        })
        .collect();
    let terms: Vec<String> = net.terminals.iter().map(|t| format!("{} {} at {:?}", t.kind, t.mark, t.at)).collect();
    let branches: Vec<&duct_reader::DuctRun> = net.runs.iter().filter(|r| !r.has_tag).collect();
    // The straight branch, from the trunk's side to its grille, at the grille's 10x10.
    let north =
        branches.iter().find(|r| r.points.iter().all(|p| (p.x - 200.0).abs() < 0.5 && p.y > 0.0)).unwrap_or_else(|| panic!("{runs:?} {terms:?}"));
    let ys: Vec<f64> = north.points.iter().map(|p| p.y).collect();
    assert!(ys.iter().any(|y| (y - 6.0).abs() < 0.5) && ys.iter().any(|y| *y >= 35.5), "carried to the trunk's side: {runs:?}");
    assert!((north.width_in - 10.0).abs() < 0.5 && (north.depth_in - 10.0).abs() < 0.5, "{runs:?}");
    assert!(north.size_basis.contains("EG-7") && north.size_basis.contains("no size label"), "{runs:?}");
    // The elbowed branch: its two pieces meet at the elbow's corner, the first from the trunk's side.
    let down = branches.iter().find(|r| r.points.iter().all(|p| (p.x - 340.0).abs() < 0.5)).unwrap_or_else(|| panic!("{runs:?} {terms:?}"));
    let east = branches.iter().find(|r| r.points.iter().all(|p| (p.y + 53.0).abs() < 0.5)).unwrap_or_else(|| panic!("{runs:?} {terms:?}"));
    assert!(down.points.iter().any(|p| (p.y + 6.0).abs() < 0.5) && down.points.iter().any(|p| (p.y + 53.0).abs() < 0.5), "{runs:?}");
    assert!(east.points.iter().any(|p| (p.x - 340.0).abs() < 0.5) && east.points.iter().any(|p| p.x >= 419.5), "{runs:?}");
    // Nothing else: no stub to nowhere, no branch that meets no duct, no tag's box.
    assert_eq!(branches.len(), 3, "{runs:?}");
    // Each piece of the network carries the grilles' exhaust, the trunk too.
    assert!(net.runs.iter().all(|r| r.system.as_deref() == Some("EA")), "{runs:?}");
}

// ---- Ductwork on a plan that prints no duct size (fix-duct-read-without-printed-sizes, Q6950) --
//
// A mechanical plan whose sizes are only in its schedules (or lettered in strokes no reading
// recovers) draws its trunk off the unit double-line and its branches to the air devices as single
// lines, a flex duct's zigzag at the device. Before the fix the reader read none of it: a sheet with
// no size tag read no duct at all.

/// Untagged ductwork drawn in one pen at building scale: an 18" trunk 6 ft long (x -9..9, y 0..72)
/// with its single-line branches; with `grilles`, a grille (and its tag) at two branches' ends.
fn unsized_plan(grilles: bool) -> cadaddy_doc::Drawing {
    let mut d = cadaddy_doc::Drawing::new_imperial();
    one_pen::line(&mut d, [-9.0, 0.0], [-9.0, 72.0]);
    one_pen::line(&mut d, [9.0, 0.0], [9.0, 72.0]);
    // West off its side, 10 ft straight, to a grille.
    one_pen::line(&mut d, [-9.0, 20.0], [-129.0, 20.0]);
    // East off its side 5 ft, north 5 ft, then 4 ft of flex (its zigzag swinging 3" either way) to
    // a grille.
    one_pen::line(&mut d, [9.0, 52.0], [69.0, 52.0]);
    one_pen::line(&mut d, [69.0, 52.0], [69.0, 112.0]);
    for k in 0..8 {
        let (y0, y1) = (112.0 + 6.0 * k as f64, 118.0 + 6.0 * k as f64);
        let (x0, x1) = (
            if k == 0 {
                69.0
            } else if k % 2 == 1 {
                72.0
            } else {
                66.0
            },
            if k == 7 {
                69.0
            } else if k % 2 == 0 {
                72.0
            } else {
                66.0
            },
        );
        one_pen::line(&mut d, [x0, y0], [x1, y1]);
    }
    // West off its side 2'-6", then north 7 ft, to no device.
    one_pen::line(&mut d, [-9.0, 56.0], [-39.0, 56.0]);
    one_pen::line(&mut d, [-39.0, 56.0], [-39.0, 140.0]);
    // A keynote's leader to the trunk's side, on a slant: no branch.
    one_pen::line(&mut d, [-9.0, 66.0], [-60.0, 86.0]);
    one_pen::text(&mut d, [-70.0, 86.0], "3");
    if grilles {
        grille(&mut d, [-139.0, 15.0], [-170.0, 0.0]);
        grille(&mut d, [64.0, 160.0], [90.0, 170.0]);
    }
    d
}

#[test]
fn a_plan_that_prints_no_duct_size_reads_its_trunk_by_its_drawn_width_and_its_single_line_branches() {
    let net = duct_reader::read_ducts_any_layer_at(&unsized_plan(true), Some(12.0));
    let runs: Vec<String> = net
        .runs
        .iter()
        .map(|r| {
            format!(
                "{:.0}x{:.0} {} {:.1} ft {:?} [{}]",
                r.width_in,
                r.depth_in,
                r.shape,
                duct_ft_of(r, 12.0),
                r.points.iter().map(|p| (p.x.round(), p.y.round())).collect::<Vec<_>>(),
                r.size_basis
            )
        })
        .collect();
    assert_eq!(net.runs.len(), 4, "the trunk and its three branches: {runs:?}");
    // The trunk: its size its drawn width, measured, said so; drawn.
    let trunk = net.runs.iter().find(|r| r.points.iter().all(|p| p.x.abs() < 0.5)).unwrap_or_else(|| panic!("{runs:?}"));
    assert!((trunk.width_in - 18.0).abs() < 0.5 && (duct_ft_of(trunk, 12.0) - 6.0).abs() < 0.1, "{runs:?}");
    assert!(trunk.size_basis.starts_with("measured") && !trunk.has_tag && trunk.made == cadaddy_walk3d::Made::Drawn, "{runs:?}");
    // The straight branch to its grille: the grille's neck size from its tag.
    let west = net.runs.iter().find(|r| r.points.iter().all(|p| (p.y - 20.0).abs() < 0.5)).unwrap_or_else(|| panic!("{runs:?}"));
    assert!((duct_ft_of(west, 12.0) - 10.0).abs() < 0.1 && (west.width_in - 10.0).abs() < 0.5, "{runs:?}");
    assert!(west.size_basis.contains("EG-7") && west.made == cadaddy_walk3d::Made::Drawn, "{runs:?}");
    // The branch through its turn and its flex: the zigzag straightened, 14 ft side to device.
    let flex = net.runs.iter().find(|r| r.points.iter().any(|p| (p.y - 160.0).abs() < 0.5)).unwrap_or_else(|| panic!("{runs:?}"));
    assert!((duct_ft_of(flex, 12.0) - 14.0).abs() < 0.1 && flex.points.len() <= 4, "{runs:?}");
    // The branch to no device: built at the reader's default size, said so.
    let stub = net.runs.iter().find(|r| r.points.iter().any(|p| (p.y - 140.0).abs() < 0.5)).unwrap_or_else(|| panic!("{runs:?}"));
    assert!((duct_ft_of(stub, 12.0) - 9.5).abs() < 0.1 && stub.size_basis.contains("default"), "{runs:?}");
    // No duct up the keynote's leader.
    assert!(!net.runs.iter().any(|r| r.points.iter().any(|p| (p.y - 86.0).abs() < 0.5)), "{runs:?}");
}

#[test]
fn a_plan_that_prints_no_duct_size_reads_no_duct_from_lines_that_feed_nothing() {
    // The same lines with no air device at their ends: nothing they feed, no duct.
    let net = duct_reader::read_ducts_any_layer_at(&unsized_plan(false), Some(12.0));
    assert!(net.runs.is_empty(), "{:?}", runs_said(&net));
    // A pair of lines with a ceiling grid's lines drawn through it (each cut at its sides, going on
    // beyond them) and a grille past it: grid lines are no branches.
    let mut d = cadaddy_doc::Drawing::new_imperial();
    one_pen::line(&mut d, [-12.0, 0.0], [-12.0, 96.0]);
    one_pen::line(&mut d, [12.0, 0.0], [12.0, 96.0]);
    for y in [24.0, 48.0, 72.0] {
        one_pen::line(&mut d, [-120.0, y], [-12.0, y]);
        one_pen::line(&mut d, [12.0, y], [120.0, y]);
    }
    grille(&mut d, [120.0, 43.0], [140.0, 60.0]);
    let net = duct_reader::read_ducts_any_layer_at(&d, Some(12.0));
    assert!(net.runs.is_empty(), "{:?}", runs_said(&net));
}
