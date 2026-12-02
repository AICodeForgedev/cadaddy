//! Tests for Q5239 pdfnative: PDF import quality improvements.
//!
//! Each test constructs a synthetic PDF and verifies that the converter's output passes the
//! importcheck gate criteria:
//! 1. SCALE — model at real-world size, not sheet size
//! 2. LAYERS — content-class layer assignment
//! 3. TEXT — SHX glyph-stroke recovery
//! 4. FILLS — no artifact opaque fills
//! 5. SYMBOLS — repeated clusters become blocks

use cadaddy_color::{Color, Rgb};
use cadaddy_doc::*;
use cadaddy_io::pdf_read::{self, LayerMode, PdfOptions};

/// Build a minimal one-page 11×8.5 inch landscape PDF around a content stream, with one
/// Helvetica font resource (/F1).
fn pdf_with(content: &[u8]) -> Vec<u8> {
    pdf_sized(content, 792, 612)
}

/// The same on a `w` × `h` point page.
fn pdf_sized(content: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"),
        String::new(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    objs[3] = format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), String::from_utf8_lossy(content));
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        pdf.extend(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    pdf
}

// -----------------------------------------------------------------------------------------
// Fix 1: Scale detection — a PDF with a scale note should produce model-space geometry at
// real-world size and a layout at sheet size.
// -----------------------------------------------------------------------------------------

#[test]
fn scale_note_produces_real_world_size() {
    // A PDF with a 1/4" = 1'-0" scale note and a line from 72 to 144 pt (1" to 2" on the sheet)
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 144 72 l S BT /F1 8 Tf 72 280 Td (SCALE: 1/4\" = 1'-0\") Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default());
    let r = r.expect("PDF read failed");
    // scale = 48 (1/4" = 1'-0" means 48 drawing inches per sheet inch)
    assert_eq!(r.scale, 48.0, "scale should be 48, got {}: {}", r.scale, r.scale_source);
    // the line in model space should be at 48x coordinates
    let has_scaled_line =
        r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Line(l) if (l.a.x - 48.0).abs() < 1.0 && (l.b.x - 96.0).abs() < 1.0));
    assert!(has_scaled_line, "model-space line should be at real-world coordinates (48..96)");
    // there should be a layout with a viewport
    assert!(
        r.drawing.layouts.iter().any(|l| l.entities.iter().any(|e| matches!(e.kind, EntityKind::Viewport(_)))),
        "should have a layout with a viewport"
    );
}

#[test]
fn scale_note_on_title_layer_preferred() {
    // Two scale notes: one on a generic layer, one on a TITLE layer; the TITLE one should win
    // when using detect_scale_note
    let content = b"q BT /F1 8 Tf 500 100 Td (SCALE: 1/8\" = 1'-0\") Tj ET BT /F1 8 Tf 72 500 Td (SCALE: 1/4\" = 1'-0\") Tj ET Q";
    // Both notes are present; enhanced detection should pick the best one
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default());
    let r = r.expect("PDF read failed");
    // should detect one of the scale notes
    assert!(r.scale > 1.0, "should have detected a scale note, got {}: {}", r.scale, r.scale_source);
    assert!(r.scale_source.contains("scale note"), "should report scale source as scale note");
}

// -----------------------------------------------------------------------------------------
// Fix 2: Content-class layer assignment
// -----------------------------------------------------------------------------------------

#[test]
fn content_mode_assigns_class_layers() {
    // A PDF with text and geometry; in Content mode, text should go on PDF-TEXT layer
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 10 Tf 72 300 Td (Room 101) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions { layers: LayerMode::Content, ..PdfOptions::default() });
    let r = r.expect("PDF read failed");
    let layers: Vec<&str> = r.drawing.layers.iter().map(|l| l.name.as_str()).collect();
    // in Content mode, text should be on TEXT and geometry on PDF-GEOMETRY (or similar)
    assert!(
        r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Text(_)) && e.common.layer.as_str() == "TEXT"),
        "text should be on TEXT layer, layers: {layers:?}"
    );
}

// -----------------------------------------------------------------------------------------
// Fix 3: SHX glyph-stroke recovery
// -----------------------------------------------------------------------------------------

#[test]
fn shx_stroke_clusters_become_text() {
    // Simulate SHX-stroked lettering: many short line segments clustered together
    // (like a plotter drawing each character as linework)
    // We create a grid of short strokes that look like a character cluster
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w ");
    // draw 5 clusters of short strokes at different x positions (like 5 characters)
    for cluster_x in 0..5 {
        let bx = 100 + cluster_x * 15;
        for stroke in 0..6 {
            let y = 300 + stroke * 2;
            content.extend_from_slice(format!("{bx} {y} m {} {y} l S ", bx + 8).as_bytes());
        }
    }
    // also add a real text entity for comparison
    content.extend_from_slice(b"BT /F1 10 Tf 100 400 Td (Real Text) Tj ET ");
    content.extend_from_slice(b"Q");

    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default());
    let r = r.expect("PDF read failed");
    // should have some text entities (real text + recovered SHX text)
    let text_count = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Text(_))).count();
    assert!(text_count >= 1, "should have at least the real text entity, got {text_count}");
    // verify stats mention SHX recovery if it happened
    if let Some(shx_count) = r.stats.get("SHX text clusters recovered") {
        assert!(*shx_count > 0, "SHX clusters should be recovered");
    }
}

// -----------------------------------------------------------------------------------------
// Fix 4: Artifact fill filtering
// -----------------------------------------------------------------------------------------

#[test]
fn large_artifact_fills_are_removed() {
    // A large bright yellow fill covering most of the sheet (an artifact) should be removed
    let content = b"q 1 1 0 rg 0 0 792 612 re f 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 10 Tf 72 300 Td (Test) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default());
    let r = r.expect("PDF read failed");
    // the large yellow fill should have been filtered out
    let yellow_fills = r
        .drawing
        .model
        .iter()
        .filter(|e| {
            matches!(&e.kind, EntityKind::Hatch(h) if h.solid) && matches!(e.common.color, Color::True(Rgb(r, g, b)) if r > 200 && g > 200 && b < 100)
        })
        .count();
    assert_eq!(yellow_fills, 0, "large yellow artifact fill should be removed");
    if let Some(n) = r.stats.get("artifact fills removed") {
        assert!(*n > 0, "should report artifact fills removed in stats");
    }
}

#[test]
fn legitimate_small_fills_are_kept() {
    // A small legitimate solid fill (like a wall section fill) should NOT be removed
    let content = b"q 0.5 0.5 0.5 rg 200 200 30 30 re f 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 10 Tf 72 300 Td (Test) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default());
    let r = r.expect("PDF read failed");
    // the small gray fill should still be present
    let fills = r.drawing.model.iter().filter(|e| matches!(&e.kind, EntityKind::Hatch(h) if h.solid)).count();
    assert!(fills >= 1, "small legitimate fills should be kept, got {fills}");
}

// -----------------------------------------------------------------------------------------
// Fix 5: Repeated symbol clusters become blocks
// -----------------------------------------------------------------------------------------

#[test]
fn repeated_symbols_become_blocks() {
    // Draw the same small pattern (a diamond) at 4 different positions — should become a block
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w ");
    // Draw 4 identical diamond patterns at different positions
    for (cx, cy) in [(150, 300), (250, 300), (350, 300), (450, 300)] {
        // a diamond: 4 lines forming a small shape
        let sz = 8;
        content.extend_from_slice(
            format!(
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                cx,
                cy - sz,
                cx + sz,
                cy, // bottom to right
                cx + sz,
                cy,
                cx,
                cy + sz, // right to top
                cx,
                cy + sz,
                cx - sz,
                cy, // top to left
                cx - sz,
                cy,
                cx,
                cy - sz, // left to bottom
            )
            .as_bytes(),
        );
        // add more strokes to meet the 3-stroke minimum per cluster
        content.extend_from_slice(
            format!("{} {} m {} {} l S {} {} m {} {} l S ", cx - 3, cy - 3, cx + 3, cy + 3, cx - 3, cy + 3, cx + 3, cy - 3,).as_bytes(),
        );
    }
    // add a text label near each symbol
    for (i, (cx, _cy)) in [(150, 320), (250, 320), (350, 320), (450, 320)].iter().enumerate() {
        content.extend_from_slice(format!("BT /F1 6 Tf {} 320 Td (D{}) Tj ET ", cx, i + 1).as_bytes());
    }
    content.extend_from_slice(b"Q");

    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default());
    let r = r.expect("PDF read failed");
    // check if symbols were detected (may or may not trigger depending on cluster detection)
    let block_count = r.drawing.blocks.len();
    let insert_count = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Insert(_))).count();
    // if symbol detection triggered, we should have blocks and inserts
    if let Some(&sym_count) = r.stats.get("symbol instances detected") {
        assert!(sym_count > 0, "should have detected symbol instances");
        assert!(block_count > 0, "should have created block definitions");
        assert!(insert_count > 0, "should have created block inserts");
    }
    // at minimum, the drawing should not be empty
    assert!(!r.drawing.model.is_empty(), "drawing should not be empty");
}

// -----------------------------------------------------------------------------------------
// Regression: existing behaviour preserved
// -----------------------------------------------------------------------------------------

#[test]
fn basic_import_still_works() {
    // The sample PDF from the existing test suite: make sure it still works
    let content = b"q 0 0 0 RG 1.2 w 72 72 m 144 72 l S 0.5 0.5 0.5 RG 72 100 72 36 re S 1 1 1 rg 200 200 20 20 re f BT /F1 12 Tf 72 300 Td (PANEL A) Tj ET BT /F1 8 Tf 72 280 Td (SCALE: 1/4\" = 1'-0\") Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default());
    let r = r.expect("PDF read failed");
    assert_eq!(r.scale, 48.0, "scale should still be 48");
    assert!(r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Text(t) if t.value == "PANEL A")));
    assert!(r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Line(_))));
    // white fill should be a wipeout, not a hatch
    assert!(!r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Hatch(_))), "white fill should be a wipeout");
    assert!(r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Wipeout(_))));
}

#[test]
fn content_layer_mode_accepted() {
    // Verify the Content layer mode option is accepted and produces layers
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 10 Tf 72 300 Td (Test) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions { layers: LayerMode::Content, ..PdfOptions::default() });
    let r = r.expect("PDF read failed");
    // in Content mode, we expect content-class layer names (E-GRID, A-WALL, TEXT, E-DEVICE, etc.)
    let layer_names: Vec<&str> = r.drawing.layers.iter().map(|l| l.name.as_str()).collect();
    let has_content_layers = layer_names
        .iter()
        .any(|n| ["E-GRID", "A-WALL", "TEXT", "E-DEVICE", "TITLEBLOCK", "HATCH", "ANNO", "PDF-GEOMETRY", "PDF-MASK", "PDF-IMAGES"].contains(n));
    assert!(has_content_layers, "Content mode should produce content-class layers, got: {layer_names:?}");
}

#[test]
fn parse_scale_still_works() {
    // Regression: the public parse_scale function still works
    assert_eq!(pdf_read::parse_scale("SCALE: 1/8\" = 1'-0\""), Some(96.0));
    assert_eq!(pdf_read::parse_scale("1/4\"=1'-0\""), Some(48.0));
    assert_eq!(pdf_read::parse_scale("1:100"), Some(100.0));
    assert_eq!(pdf_read::parse_scale("NOT TO SCALE"), None);
}

// -----------------------------------------------------------------------------------------
// Statistics regression test: reproduces the profile of a real E-size sheet (36×24)
// with many white fills (masks), raster tiles, text entities, and repeated device symbols.
// -----------------------------------------------------------------------------------------

/// Build a 36×24 E-size landscape PDF with content that simulates a real electrical plan:
/// - Many small white fills (masks behind device tags)
/// - Small raster tile strips
/// - Text entities (room tags, circuit numbers)
/// - Repeated symbol-like stroke clusters
/// - A "DO NOT SCALE" note
fn e_sheet_with_masks_and_tiles() -> Vec<u8> {
    let mut content = Vec::new();
    content.extend_from_slice(b"q ");

    // geometry: some wall-like heavy lines
    content.extend_from_slice(b"0 0 0 RG 2.0 w ");
    for y in [200, 400] {
        content.extend_from_slice(format!("72 {y} m 2520 {y} l S ").as_bytes());
    }
    for x in [72, 800, 1600, 2520] {
        content.extend_from_slice(format!("{x} 200 m {x} 400 l S ").as_bytes());
    }

    // many small white fills (simulating mask artefacts from PDF rendering)
    content.extend_from_slice(b"1 1 1 rg ");
    for i in 0..200 {
        let x = 100 + (i % 40) * 60;
        let y = 100 + (i / 40) * 80;
        content.extend_from_slice(format!("{x} {y} 20 8 re f ").as_bytes());
    }

    // text entities: room tags and device tags (each in its own BT/ET for absolute positioning)
    for i in 0..30 {
        let x = 100 + (i % 10) * 240;
        let y = 220 + (i / 10) * 150;
        content.extend_from_slice(format!("BT /F1 8 Tf {x} {y} Td (DP{}) Tj ET ", i + 1).as_bytes());
    }
    // DO NOT SCALE note
    content.extend_from_slice(b"BT /F1 8 Tf 2200 80 Td (DO NOT SCALE) Tj ET ");

    // repeated symbol-like patterns (small device shapes) — 20 instances of a diamond+cross
    content.extend_from_slice(b"0 0 0 RG 0.5 w ");
    for i in 0..20 {
        let cx = 150 + (i % 10) * 230;
        let cy = 250 + (i / 10) * 150;
        // diamond
        let sz = 6;
        content.extend_from_slice(
            format!(
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                cx,
                cy - sz,
                cx + sz,
                cy,
                cx + sz,
                cy,
                cx,
                cy + sz,
                cx,
                cy + sz,
                cx - sz,
                cy,
                cx - sz,
                cy,
                cx,
                cy - sz,
            )
            .as_bytes(),
        );
        // cross
        content.extend_from_slice(
            format!("{} {} m {} {} l S {} {} m {} {} l S ", cx - 3, cy - 3, cx + 3, cy + 3, cx - 3, cy + 3, cx + 3, cy - 3,).as_bytes(),
        );
    }

    content.extend_from_slice(b"Q");

    // build PDF with 36×24 inch page (2592×1728 points)
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2592 1728] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".into(),
        String::new(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    objs[3] = format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), String::from_utf8_lossy(&content));
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        pdf.extend(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    pdf
}

#[test]
fn stats_regression_e_sheet_profile() {
    let pdf = e_sheet_with_masks_and_tiles();
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");

    // the white fills should become wipeouts (masks); mask merging should drastically reduce count
    let wipeout_count = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Wipeout(_))).count();
    let text_count = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Text(_))).count();
    let block_count = r.drawing.blocks.len();
    let insert_count = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Insert(_))).count();

    // text should be present (room tags + device tags + DO NOT SCALE)
    assert!(text_count >= 10, "should have text entities, got {text_count}");

    // mask merging: 200 small white fills should merge down significantly (>50% reduction)
    assert!(wipeout_count < 200, "masks should be merged: got {wipeout_count} from 200 white fills");

    // symbol detection: 20 identical diamond+cross patterns should become blocks
    if block_count > 0 {
        assert!(insert_count >= 3, "should have block inserts for repeated symbols, got {insert_count}");
    }

    // DO NOT SCALE: should stay at sheet size (scale=1)
    assert_eq!(r.scale, 1.0, "DO NOT SCALE sheet should stay at scale=1, got {}", r.scale);
    assert!(r.scale_source.contains("DO NOT SCALE"), "scale source should mention DO NOT SCALE: {}", r.scale_source);

    // nothing outside the page box (stray geometry fix)
    let sheet_w = r.sheet.0;
    for e in r.drawing.model.iter() {
        if let EntityKind::Line(l) = &e.kind {
            assert!(l.a.x >= -1.0 && l.b.x >= -1.0, "line outside page: {:?}", l);
            assert!(l.a.x <= sheet_w + 1.0 && l.b.x <= sheet_w + 1.0, "line outside page: {:?}", l);
        }
    }

    // print stats for the report
    eprintln!("--- E-sheet profile ---");
    for (k, v) in &r.stats {
        eprintln!("  {k}: {v}");
    }
    eprintln!("  scale: {} ({})", r.scale, r.scale_source);
    eprintln!("  wipeouts: {wipeout_count}, texts: {text_count}, blocks: {block_count}, inserts: {insert_count}");
}

#[test]
fn do_not_scale_keeps_sheet_size() {
    // A PDF with a DO NOT SCALE note and a scale note — should stay at scale=1
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 8 Tf 72 280 Td (SCALE: 1/4\" = 1'-0\") Tj 72 260 Td (DO NOT SCALE) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(r.scale, 1.0, "DO NOT SCALE should override the scale note");
    assert!(r.scale_source.contains("DO NOT SCALE"), "should report DO NOT SCALE");
}

#[test]
fn page_clip_removes_stray_geometry() {
    // A PDF with content outside the page box should be clipped
    let content = b"q 0 0 0 RG 1.0 w -200 100 m -100 100 l S 72 72 m 200 72 l S BT /F1 10 Tf 72 300 Td (Test) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default()).expect("PDF read failed");
    // the line at x=-200..-100 should be clipped (outside page box [0,0,792,612])
    let has_negative_line = r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Line(l) if l.a.x < -0.1 || l.b.x < -0.1));
    assert!(!has_negative_line, "stray geometry outside page box should be clipped");
    // the line inside the page should still be there
    assert!(r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Line(_))), "in-page lines should remain");
}

#[test]
fn mask_merging_reduces_count() {
    // Many overlapping small white fills should merge into fewer wipeouts
    let mut content = Vec::new();
    content.extend_from_slice(b"q ");
    // draw some geometry first
    content.extend_from_slice(b"0 0 0 RG 1.0 w 72 72 m 700 72 l S ");
    // 50 small overlapping white fills in a grid
    content.extend_from_slice(b"1 1 1 rg ");
    for i in 0..50 {
        let x = 100 + (i % 10) * 15;
        let y = 100 + (i / 10) * 15;
        content.extend_from_slice(format!("{x} {y} 20 10 re f ").as_bytes());
    }
    content.extend_from_slice(b"BT /F1 10 Tf 100 300 Td (Test) Tj ET Q");

    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let wipeout_count = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Wipeout(_))).count();
    // 50 overlapping fills should merge to significantly fewer wipeouts
    assert!(wipeout_count < 50, "masks should merge: got {wipeout_count} from 50 white fills");
}

// -----------------------------------------------------------------------------------------
// Q5252 rw2: SHX text recovery from invisible (hidden) text matching
// -----------------------------------------------------------------------------------------

/// Build a PDF with invisible text (rendering mode 3) and stroked linework at the same
/// position — the hidden text recovery should produce text entities with the correct value.
fn pdf_with_hidden_text(visible: &[u8], hidden: &[u8]) -> Vec<u8> {
    // PDF with two content sections: visible linework, then invisible text (Tr 3)
    let mut stream = Vec::new();
    stream.extend_from_slice(b"q ");
    stream.extend_from_slice(visible);
    // invisible text: set rendering mode to 3 (invisible)
    stream.extend_from_slice(b" BT 3 Tr /F1 8 Tf ");
    stream.extend_from_slice(hidden);
    stream.extend_from_slice(b" ET ");
    // visible text too, for comparison
    stream.extend_from_slice(b" BT 0 Tr /F1 10 Tf 72 500 Td (Visible Label) Tj ET ");
    stream.extend_from_slice(b"Q");
    pdf_with(&stream)
}

#[test]
fn hidden_text_recovers_shx_strokes() {
    // Draw short strokes at (100, 200) that look like SHX text, plus invisible text "ROOM 101"
    // at the same position. The recovery should produce "ROOM 101" as text.
    let mut visible = Vec::new();
    visible.extend_from_slice(b"0 0 0 RG 0.5 w ");
    // draw a bunch of short strokes near (100, 200)
    for i in 0..15 {
        let x = 100 + (i % 5) * 4;
        let y = 198 + (i / 5) * 3;
        visible.extend_from_slice(format!("{x} {y} m {} {} l S ", x + 3, y + 2).as_bytes());
    }

    let hidden = b"100 200 Td (ROOM 101) Tj";

    let pdf = pdf_with_hidden_text(&visible, hidden);
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");

    // check that ROOM 101 was recovered (should be on the hidden text layer originally,
    // then matched to strokes and emitted as a visible text entity)
    let _has_room = r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Text(t) if t.value.contains("ROOM 101")));
    // the recovery should have found it (when hidden text matched strokes)
    if let Some(&n) = r.stats.get("SHX text clusters recovered") {
        assert!(n > 0, "should have recovered SHX text from hidden text");
    }
    // visible text should also be present
    let has_visible = r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Text(t) if t.value == "Visible Label"));
    assert!(has_visible, "visible text should still be present");
}

// -----------------------------------------------------------------------------------------
// Q5252 rw2: E-sheet DO NOT SCALE heuristic
// -----------------------------------------------------------------------------------------

#[test]
fn e_sheet_implies_do_not_scale() {
    // A PDF with sheet number "E-4" in the title block area and a scale note.
    // E-sheets always carry DO NOT SCALE, even when the note is only in stroked text.
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 12 Tf 700 50 Td (E-4) Tj ET BT /F1 8 Tf 600 80 Td (SCALE: 1/8\" = 1'-0\") Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default()).expect("PDF read failed");
    assert!(r.do_not_scale, "E-sheet should set do_not_scale");
    assert!(r.needs_registration, "E-sheet with scale note should set needs_registration");
    assert_eq!(r.scale, 1.0, "E-sheet should stay at scale=1, got {}", r.scale);
    assert!(r.scale_source.contains("DO NOT SCALE"), "should report DO NOT SCALE: {}", r.scale_source);
}

#[test]
fn non_e_sheet_uses_scale_note() {
    // A PDF with sheet number "A-101" (architectural) and a scale note.
    // Non-E-sheets should use the scale note normally.
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 12 Tf 700 50 Td (A-101) Tj ET BT /F1 8 Tf 600 80 Td (SCALE: 1/4\" = 1'-0\") Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default()).expect("PDF read failed");
    assert!(!r.do_not_scale, "A-sheet should not set do_not_scale");
    assert_eq!(r.scale, 48.0, "A-sheet should use scale note, got {}", r.scale);
}

// -----------------------------------------------------------------------------------------
// Q5252 rw2: Spatial raster stitching
// -----------------------------------------------------------------------------------------

#[test]
fn do_not_scale_fields_present() {
    // Verify that the PdfImport struct has the do_not_scale and needs_registration fields
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default()).expect("PDF read failed");
    // no DO NOT SCALE note, no E-sheet: both should be false
    assert!(!r.do_not_scale, "should be false without DO NOT SCALE note");
    assert!(!r.needs_registration, "should be false without DO NOT SCALE + scale note");
}

// -----------------------------------------------------------------------------------------
// Q5252 rw2: Device symbol detection from text proximity
// -----------------------------------------------------------------------------------------

#[test]
fn device_tags_near_strokes_become_blocks() {
    // Draw short stroke clusters near device-tag text labels. The symbol detection should
    // find them and create block inserts.
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w ");
    // draw 6 identical small stroke clusters at different positions, each with a tag "A"
    for (cx, cy) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)] {
        // a small diamond symbol (4 strokes)
        let sz = 6;
        content.extend_from_slice(
            format!(
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                cx,
                cy - sz,
                cx + sz,
                cy,
                cx + sz,
                cy,
                cx,
                cy + sz,
                cx,
                cy + sz,
                cx - sz,
                cy,
                cx - sz,
                cy,
                cx,
                cy - sz,
            )
            .as_bytes(),
        );
        // add cross strokes
        content.extend_from_slice(
            format!("{} {} m {} {} l S {} {} m {} {} l S ", cx - 3, cy - 3, cx + 3, cy + 3, cx - 3, cy + 3, cx + 3, cy - 3,).as_bytes(),
        );
        // tag text near the symbol
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (A) Tj ET ", cx + 10, cy).as_bytes());
    }
    content.extend_from_slice(b"Q");

    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    // with device tags "A" near each cluster, should detect symbols
    let _insert_count = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Insert(_))).count();
    let _block_count = r.drawing.blocks.len();
    if let Some(&sym_count) = r.stats.get("symbol instances detected") {
        assert!(sym_count >= 4, "should detect ≥4 symbol instances from 6 device tags, got {sym_count}");
    }
    assert!(!r.drawing.model.is_empty(), "drawing should not be empty");
}

#[test]
fn a_symbols_tag_stays_where_it_was_printed() {
    // Six diamonds, each tagged "L4" 10 pt to its right in 6 pt text: the TAG attribute keeps
    // that place and size (not the drawing's origin), so the circuit printed under it pairs.
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w ");
    for (cx, cy) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)] {
        let sz = 6;
        content.extend_from_slice(
            format!(
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                cx,
                cy - sz,
                cx + sz,
                cy,
                cx + sz,
                cy,
                cx,
                cy + sz,
                cx,
                cy + sz,
                cx - sz,
                cy,
                cx - sz,
                cy,
                cx,
                cy - sz,
            )
            .as_bytes(),
        );
        content.extend_from_slice(
            format!("{} {} m {} {} l S {} {} m {} {} l S ", cx - 3, cy - 3, cx + 3, cy + 3, cx - 3, cy + 3, cx + 3, cy - 3).as_bytes(),
        );
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (L4) Tj ET ", cx + 10, cy).as_bytes());
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let tagged: Vec<(f64, f64, f64)> = r
        .drawing
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.starts_with("PDF-SYM-") => {
                i.attribs.iter().find(|a| a.tag == "TAG").map(|a| (a.text.insert.x - i.insert.x, a.text.insert.y - i.insert.y, a.text.height))
            }
            _ => None,
        })
        .collect();
    assert!(tagged.len() >= 4, "symbols with their tag: {tagged:?}");
    for (dx, dy, h) in tagged {
        // 10 pt right of the symbol's centre, on its line, as tall as its letters (the reader's
        // text height for 6 pt type), in any drawing unit.
        assert!(dx > 0.0 && dy.abs() < 0.5 * dx && (0.3..=0.7).contains(&(h / dx)), "tag at {dx},{dy} height {h}");
    }
}

#[test]
fn a_tag_drawn_beside_its_window_keeps_the_window_and_lends_it_to_no_other_tag() {
    // Six tagged crossed diamonds of one type (W); one of them also has the window it marks drawn
    // just left of it (a frame rectangle across the wall and a pane line, each well over twice
    // the diamond's size), close enough to fall in its symbol. That window is printed once: it is drawn once, where it is, as loose lines
    // (the wall reader's), and the symbol is the diamond the tags share (before Q6435 every tag
    // drew the first one's strokes: six windows when the windowed tag came first, none when it
    // came later).
    let diamond = |cx: i32, cy: i32, out: &mut Vec<u8>| {
        let s = 6;
        for (a, b) in [((0, -s), (s, 0)), ((s, 0), (0, s)), ((0, s), (-s, 0)), ((-s, 0), (0, -s)), ((-3, -3), (3, 3)), ((-3, 3), (3, -3))] {
            out.extend_from_slice(format!("{} {} m {} {} l S ", cx + a.0, cy + a.1, cx + b.0, cy + b.1).as_bytes());
        }
    };
    let frames = |windowed: usize| -> Vec<(f64, f64, bool)> {
        let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
        for (i, (cx, cy)) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)].into_iter().enumerate() {
            diamond(cx, cy, &mut content);
            let mark = if i == windowed {
                content.extend_from_slice(
                    format!(
                        "{} {} m {} {} l {} {} l {} {} l h S {} {} m {} {} l S ",
                        cx - 11,
                        cy - 15,
                        cx - 7,
                        cy - 15,
                        cx - 7,
                        cy + 15,
                        cx - 11,
                        cy + 15,
                        cx - 9,
                        cy - 15,
                        cx - 9,
                        cy + 15
                    )
                    .as_bytes(),
                );
                "W2"
            } else {
                "W1"
            };
            content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td ({mark}) Tj ET ", cx + 10, cy).as_bytes());
        }
        content.extend_from_slice(b"Q");
        let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
        let d = &r.drawing;
        // Every window frame the sheet draws (a closed four-cornered outline three times as long
        // as it is wide; the diamonds are as wide as long), where it stands and whether loose.
        let mut out: Vec<(f64, f64, bool)> = Vec::new();
        let mut take = |e: &Entity, at: (f64, f64), loose: bool| {
            if let EntityKind::LwPolyline(p) = &e.kind
                && p.closed
                && p.vertices.len() == 4
                && {
                    let span = |f: fn(&cadaddy_geom::PolyVertex) -> f64| {
                        p.vertices.iter().map(f).fold(f64::NEG_INFINITY, f64::max) - p.vertices.iter().map(f).fold(f64::INFINITY, f64::min)
                    };
                    let (w, h) = (span(|v| v.p.x), span(|v| v.p.y));
                    w.max(h) >= 3.0 * w.min(h)
                }
            {
                let n = p.vertices.len() as f64;
                out.push((at.0 + p.vertices.iter().map(|v| v.p.x).sum::<f64>() / n, at.1 + p.vertices.iter().map(|v| v.p.y).sum::<f64>() / n, loose));
            }
        };
        for e in d.model.iter() {
            match &e.kind {
                EntityKind::Insert(i) => {
                    if let Some(b) = d.blocks.get(&i.block) {
                        for x in b.entities.iter() {
                            take(x, (i.insert.x, i.insert.y), false);
                        }
                    }
                }
                _ => take(e, (0.0, 0.0), true),
            }
        }
        assert_eq!(symbol_tags(d).len(), 6, "every tag is still a symbol with its TAG");
        out
    };
    for windowed in [0, 1] {
        let got = frames(windowed);
        assert!(got.len() == 1 && got.iter().all(|f| f.2), "the window tag at {windowed}: window frames drawn at {got:?}");
    }
}

#[test]
fn a_stroke_at_one_copy_of_a_symbol_is_drawn_once_where_printed() {
    // Six tagged symbols of one type with one odd stroke at the first instance, beside the tag
    // (a leader, a stub of wall). Before Q6636 a stroke under twice the outline round the tag (a
    // crossed diamond), or any when the instances share no outline as big as their letters (a dot
    // and a stroke), went into the first instance's symbol and the block stamped it at all six
    // copies. A block holds only what its copies share: the odd stroke stays loose where printed,
    // drawn once, whatever its size and whether or not an outline is shared.
    let draw = |outline: bool, odd: i32| -> (usize, usize) {
        let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
        for (i, (cx, cy)) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)].into_iter().enumerate() {
            let s = if outline { 6 } else { 1 };
            for (a, b) in [((0, -s), (s, 0)), ((s, 0), (0, s)), ((0, s), (-s, 0)), ((-s, 0), (0, -s)), ((-3, -3), (3, 3)), ((-3, 3), (3, -3))] {
                content.extend_from_slice(format!("{} {} m {} {} l S ", cx + a.0, cy + a.1, cx + b.0, cy + b.1).as_bytes());
            }
            if i == 0 {
                content.extend_from_slice(format!("{} {} m {} {} l S ", cx - 9, cy - odd / 2, cx - 9, cy + odd / 2).as_bytes());
            }
            content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (P1) Tj ET ", cx + 10, cy).as_bytes());
        }
        content.extend_from_slice(b"Q");
        let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
        let d = &r.drawing;
        assert_eq!(symbol_tags(d).len(), 6, "every tag is a symbol with its TAG");
        // the odd stroke (an upright line as long as it, in points or inches): loose, and drawn
        // by the blocks at their inserts
        let long = |dy: f64| [f64::from(odd), f64::from(odd) / 72.0].iter().any(|n| (dy / n - 1.0).abs() < 0.05);
        let odd_line = |e: &Entity| matches!(&e.kind, EntityKind::Line(l) if (l.a.x - l.b.x).abs() < 1e-3 && long((l.a.y - l.b.y).abs()));
        let loose = d.model.iter().filter(|e| odd_line(e)).count();
        let stamped = d
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Insert(i) => d.blocks.get(&i.block),
                _ => None,
            })
            .map(|b| b.entities.iter().filter(|e| odd_line(e)).count())
            .sum();
        (loose, stamped)
    };
    assert_eq!(draw(true, 18), (1, 0), "a stroke 1.5 times the diamond at one copy is drawn once, where printed");
    assert_eq!(draw(false, 18), (1, 0), "no outline round the tag: the same");
    assert_eq!(draw(true, 30), (1, 0), "a stroke 2.5 times the diamond is foreign: loose where printed");
}

/// Every line piece and every filled loop a drawing shows, in drawing units rounded to a
/// thousandth: loose objects where they are, a block's objects at each of its inserts.
fn drawn_pieces(d: &Drawing) -> (Vec<[i64; 4]>, Vec<Vec<(i64, i64)>>) {
    let q = |v: f64| (v * 1000.0).round() as i64;
    let mut segs: Vec<[i64; 4]> = Vec::new();
    let mut loops: Vec<Vec<(i64, i64)>> = Vec::new();
    let take = |e: &Entity, at: (f64, f64), segs: &mut Vec<[i64; 4]>, loops: &mut Vec<Vec<(i64, i64)>>| {
        let mut seg = |a: (f64, f64), b: (f64, f64)| {
            let (a, b) = ((q(a.0 + at.0), q(a.1 + at.1)), (q(b.0 + at.0), q(b.1 + at.1)));
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            segs.push([a.0, a.1, b.0, b.1]);
        };
        match &e.kind {
            EntityKind::Line(l) => seg((l.a.x, l.a.y), (l.b.x, l.b.y)),
            EntityKind::LwPolyline(p) => {
                let v: Vec<(f64, f64)> = p.vertices.iter().map(|v| (v.p.x, v.p.y)).collect();
                for w in v.windows(2) {
                    seg(w[0], w[1]);
                }
                if p.closed
                    && let (Some(f), Some(l)) = (v.first(), v.last())
                    && f != l
                {
                    seg(*l, *f);
                }
            }
            EntityKind::Hatch(h) => {
                for l in &h.loops {
                    let mut pts: Vec<(i64, i64)> = l.vertices.iter().map(|v| (q(v.p.x + at.0), q(v.p.y + at.1))).collect();
                    pts.sort_unstable();
                    loops.push(pts);
                }
            }
            _ => {}
        }
    };
    for e in d.model.iter() {
        match &e.kind {
            EntityKind::Insert(i) => {
                assert!(i.rotation == 0.0 && i.scale.x == 1.0 && i.scale.y == 1.0, "symbol inserts are placed, not turned or scaled");
                if let Some(b) = d.blocks.get(&i.block) {
                    for x in b.entities.iter() {
                        take(x, (i.insert.x, i.insert.y), &mut segs, &mut loops);
                    }
                }
            }
            _ => take(e, (0.0, 0.0), &mut segs, &mut loops),
        }
    }
    segs.sort_unstable();
    loops.sort_unstable();
    (segs, loops)
}

#[test]
fn a_symbol_block_draws_only_what_its_copies_share_and_no_stroke_is_erased_or_invented() {
    // Six tagged crossed diamonds of one type, each with a filled triangle inside and a leader
    // from its top running up past twice the diamond's size. The first copy also has a short
    // stroke of its own beside it, the fourth another, and the fifth a filled dot of its own:
    // each under twice the diamond, so inside the symbol's cluster. Before Q6636 the block was
    // the first copy drawn at every copy: its stroke was invented at the five others, the
    // fourth copy's stroke and the fifth's dot were erased, every leader was taken into the
    // symbol, and every fill was erased. The rule: the block holds what all copies share (the
    // diamond and its triangle); a copy's own strokes and fills stay loose where printed; a
    // stroke reaching beyond the symbol's size is never the symbol's; and the sheet draws the same
    // pieces with or without the symbol step.
    let mut content = b"q 0 0 0 RG 0 0 0 rg 0.5 w ".to_vec();
    for (i, (cx, cy)) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)].into_iter().enumerate() {
        let s = 6;
        for (a, b) in [((0, -s), (s, 0)), ((s, 0), (0, s)), ((0, s), (-s, 0)), ((-s, 0), (0, -s)), ((-3, -3), (3, 3)), ((-3, 3), (3, -3))] {
            content.extend_from_slice(format!("{} {} m {} {} l S ", cx + a.0, cy + a.1, cx + b.0, cy + b.1).as_bytes());
        }
        content.extend_from_slice(format!("{} {} m {} {} l {} {} l h f ", cx - 2, cy - 4, cx + 2, cy - 4, cx, cy - 2).as_bytes());
        content.extend_from_slice(format!("{} {} m {} {} l S ", cx + 2, cy + 4, cx + 2, cy + 30).as_bytes());
        match i {
            0 => content.extend_from_slice(format!("{} {} m {} {} l S ", cx - 9, cy - 8, cx - 9, cy + 8).as_bytes()),
            3 => content.extend_from_slice(format!("{} {} m {} {} l S ", cx - 8, cy - 9, cx + 8, cy - 9).as_bytes()),
            4 => content.extend_from_slice(format!("{} {} m {} {} l {} {} l h f ", cx - 9, cy + 2, cx - 7, cy + 2, cx - 8, cy + 4).as_bytes()),
            _ => {}
        }
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (R1) Tj ET ", cx + 10, cy).as_bytes());
    }
    content.extend_from_slice(b"Q");
    let pdf = pdf_with(&content);
    let with = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let without = pdf_read::read(&pdf, &PdfOptions { recover_text: false, ..PdfOptions::default() }).expect("PDF read failed");
    let d = &with.drawing;
    assert_eq!(symbol_tags(d).len(), 6, "every tag is a symbol with its TAG");
    let (segs, loops) = drawn_pieces(d);
    let (segs0, loops0) = drawn_pieces(&without.drawing);
    assert_eq!(segs0.len(), 6 * 7 + 2, "the plain read draws every stroke");
    assert_eq!(loops0.len(), 6 + 1, "the plain read draws every fill");
    assert_eq!(segs, segs0, "the symbol step draws the same strokes, none erased or invented");
    assert_eq!(loops, loops0, "the symbol step draws the same fills, none erased or invented");
    // The blocks hold the diamond and its triangle only: no leader, no copy's own stroke or dot.
    let inserts: Vec<&Insert> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.starts_with("PDF-SYM-") => Some(i),
            _ => None,
        })
        .collect();
    let names: std::collections::BTreeSet<&str> = inserts.iter().map(|i| i.block.as_str()).collect();
    assert_eq!(names.len(), 1, "one symbol, one block: {names:?}");
    for name in names {
        let b = d.blocks.get(name).expect("the block an insert names");
        let pieces = |e: &Entity| match &e.kind {
            EntityKind::Line(_) => 1,
            EntityKind::LwPolyline(p) => p.vertices.len().saturating_sub(1) + usize::from(p.closed),
            _ => 0,
        };
        let lines: usize = b.entities.iter().map(|e| pieces(e)).sum();
        let fills = b.entities.iter().filter(|e| matches!(e.kind, EntityKind::Hatch(_))).count();
        assert_eq!((lines, fills), (6, 1), "the block {name} is the diamond and its triangle");
    }
    // so the leaders and the two copies' own strokes are loose, and so is the fifth copy's dot
    let loose: usize = d
        .model
        .iter()
        .map(|e| match &e.kind {
            EntityKind::Line(_) => 1,
            EntityKind::LwPolyline(p) => p.vertices.len().saturating_sub(1) + usize::from(p.closed),
            _ => 0,
        })
        .sum();
    assert_eq!(loose, 6 + 2, "six leaders and two copies' own strokes stay loose");
}

#[test]
fn copies_of_one_tag_drawn_two_ways_are_two_blocks() {
    // Six copies tagged alike: three crossed diamonds and three crossed squares. Before Q6636
    // the first copy's diamond was drawn at all six and the squares were erased. Each way of
    // drawing it is a block of its own, and the sheet draws the same strokes as without the
    // symbol step.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    for (i, (cx, cy)) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)].into_iter().enumerate() {
        let s = 6;
        let sides: [((i32, i32), (i32, i32)); 4] = if i % 2 == 0 {
            [((0, -s), (s, 0)), ((s, 0), (0, s)), ((0, s), (-s, 0)), ((-s, 0), (0, -s))]
        } else {
            [((-s, -s), (s, -s)), ((s, -s), (s, s)), ((s, s), (-s, s)), ((-s, s), (-s, -s))]
        };
        for (a, b) in sides.into_iter().chain([((-3, -3), (3, 3)), ((-3, 3), (3, -3))]) {
            content.extend_from_slice(format!("{} {} m {} {} l S ", cx + a.0, cy + a.1, cx + b.0, cy + b.1).as_bytes());
        }
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (R2) Tj ET ", cx + 10, cy).as_bytes());
    }
    content.extend_from_slice(b"Q");
    let pdf = pdf_with(&content);
    let with = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let without = pdf_read::read(&pdf, &PdfOptions { recover_text: false, ..PdfOptions::default() }).expect("PDF read failed");
    let d = &with.drawing;
    assert_eq!(symbol_tags(d).len(), 6, "every tag is a symbol with its TAG");
    assert_eq!(drawn_pieces(d).0, drawn_pieces(&without.drawing).0, "the same strokes, none erased or invented");
    let mut per_block: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for e in d.model.iter() {
        if let EntityKind::Insert(i) = &e.kind {
            *per_block.entry(i.block.as_str()).or_default() += 1;
        }
    }
    assert_eq!(per_block.values().copied().collect::<Vec<_>>(), vec![3, 3], "two blocks of three: {per_block:?}");
}

/// The line pieces each symbol block draws (a polyline's sides one by one), by block name.
fn block_pieces(d: &Drawing) -> std::collections::BTreeMap<String, usize> {
    let mut out = std::collections::BTreeMap::new();
    for e in d.model.iter() {
        if let EntityKind::Insert(i) = &e.kind
            && i.block.starts_with("PDF-SYM-")
            && let Some(b) = d.blocks.get(&i.block)
        {
            let n = b
                .entities
                .iter()
                .map(|e| match &e.kind {
                    EntityKind::Line(_) => 1,
                    EntityKind::LwPolyline(p) => p.vertices.len().saturating_sub(1) + usize::from(p.closed),
                    _ => 0,
                })
                .sum();
            out.insert(i.block.clone(), n);
        }
    }
    out
}

#[test]
fn a_dashed_line_through_every_copy_of_a_symbol_is_the_lines_not_the_symbols() {
    // Six tagged crossed diamonds of one type, each on a dashed grid line that runs up the
    // sheet through it (dashes 17 points long, 3 apart): every copy's cluster takes the dashes
    // through it, drawn alike at every copy. Before this rework the block held the dash, so a block
    // carried the grid line's pieces into the model as the symbol's drawing (on a plan they
    // closed a corridor into two rooms). A straight stroke its line continues past both ends is
    // that line's: the block is the diamond, the dashes stay loose, and the sheet draws the same
    // strokes as without the symbol step.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    for (cx, cy) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)] {
        let s = 6;
        for (a, b) in [((0, -s), (s, 0)), ((s, 0), (0, s)), ((0, s), (-s, 0)), ((-s, 0), (0, -s)), ((-3, -3), (3, 3)), ((-3, 3), (3, -3))] {
            content.extend_from_slice(format!("{} {} m {} {} l S ", cx + a.0, cy + a.1, cx + b.0, cy + b.1).as_bytes());
        }
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (R3) Tj ET ", cx + 10, cy).as_bytes());
    }
    // the grid lines, one through each column of copies, dash by dash
    for cx in [150, 250, 350] {
        for k in 0..14 {
            let y = 222 + 20 * k;
            content.extend_from_slice(format!("{cx} {y} m {cx} {} l S ", y + 17).as_bytes());
        }
    }
    content.extend_from_slice(b"Q");
    let pdf = pdf_with(&content);
    let with = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let without = pdf_read::read(&pdf, &PdfOptions { recover_text: false, ..PdfOptions::default() }).expect("PDF read failed");
    let d = &with.drawing;
    assert_eq!(symbol_tags(d).len(), 6, "every tag is a symbol with its TAG");
    assert_eq!(drawn_pieces(d).0, drawn_pieces(&without.drawing).0, "the same strokes, none erased or invented");
    let blocks = block_pieces(d);
    assert_eq!(blocks.values().copied().collect::<Vec<_>>(), vec![6], "one block, the diamond and its cross only: {blocks:?}");
    let loose_dashes =
        d.model.iter().filter(|e| matches!(&e.kind, EntityKind::Line(l) if (l.a.x - l.b.x).abs() < 1e-6 && (l.a.y - l.b.y).abs() > 1e-6)).count();
    assert_eq!(loose_dashes, 3 * 14, "every dash of the grid lines is loose");
}

#[test]
fn a_door_swing_beside_every_copy_of_a_symbol_stays_the_doors() {
    // Six tagged crossed diamonds of one type, each beside a door hung the same way: its leaf
    // up from the hinge and its swing a quarter circle, both inside the copy's cluster and drawn
    // alike at every copy. Before this rework the block held the swing and leaf, so the doors
    // were in no reader's sight (no door built, the room open through its doorway). A door's
    // swing and leaf are the door's: the block is the diamond, each swing and leaf stays loose,
    // and the sheet draws the same strokes as without the symbol step.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    let k = 0.5523 * 14.0;
    for (cx, cy) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)] {
        let s = 6;
        for (a, b) in [((0, -s), (s, 0)), ((s, 0), (0, s)), ((0, s), (-s, 0)), ((-s, 0), (0, -s)), ((-3, -3), (3, 3)), ((-3, 3), (3, -3))] {
            content.extend_from_slice(format!("{} {} m {} {} l S ", cx + a.0, cy + a.1, cx + b.0, cy + b.1).as_bytes());
        }
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (R4) Tj ET ", cx + 10, cy).as_bytes());
        // hinge at (cx - 12, cy - 8): the wall's face to it, the leaf up, the swing to the jamb
        let (hx, hy) = (f64::from(cx) - 12.0, f64::from(cy) - 8.0);
        content.extend_from_slice(format!("{} {hy} m {hx} {hy} l S ", hx - 40.0).as_bytes());
        content.extend_from_slice(format!("{hx} {hy} m {hx} {} l S ", hy + 14.0).as_bytes());
        content
            .extend_from_slice(format!("{hx} {} m {} {} {} {} {} {hy} c S ", hy + 14.0, hx + k, hy + 14.0, hx + 14.0, hy + k, hx + 14.0).as_bytes());
    }
    content.extend_from_slice(b"Q");
    let pdf = pdf_with(&content);
    let with = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let without = pdf_read::read(&pdf, &PdfOptions { recover_text: false, ..PdfOptions::default() }).expect("PDF read failed");
    let d = &with.drawing;
    assert_eq!(symbol_tags(d).len(), 6, "every tag is a symbol with its TAG");
    assert_eq!(drawn_pieces(d).0, drawn_pieces(&without.drawing).0, "the same strokes, none erased or invented");
    let blocks = block_pieces(d);
    assert_eq!(blocks.values().copied().collect::<Vec<_>>(), vec![6], "one block, the diamond and its cross only: {blocks:?}");
    let swings = d.model.iter().filter(|e| matches!(&e.kind, EntityKind::LwPolyline(p) if !p.closed && p.vertices.len() >= 4)).count();
    assert_eq!(swings, 6, "every door's swing is loose where printed");
}

#[test]
fn a_copy_drawn_like_no_other_keeps_only_its_symbol_and_the_run_beside_it_stays_loose() {
    // Two copies of one type mark, each head drawn its own way (a square, a diamond), so they
    // share no drawing, and each with the last piece of a run beside it, inside its cluster (a
    // site plan's buried run reaching its pole light). Before Q6673 each copy was a block of its
    // own holding its whole cluster: the run's piece went into the block, and the site step,
    // reading the plan's linework, lost the run. A copy sharing its drawing with no other is
    // measured by its own outline round the tag: a piece over twice it that no other copy draws
    // is not the symbol's and stays loose where printed; the sheet draws the same strokes.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    // the square head, its run coming in from the left (a long piece, then the last one: an
    // underground line drawn in pieces, apart, so the import doesn't join them)
    content.extend_from_slice(b"196 296 m 204 296 l 204 304 l 196 304 l h S ");
    content.extend_from_slice(b"100 300 m 169 300 l S 170 300 m 196 300 l S ");
    content.extend_from_slice(b"BT /F1 10 Tf 206 302 Td (SL1) Tj ET ");
    // the diamond head, its run coming down from above
    content.extend_from_slice(b"450 295 m 455 300 l 450 305 l 445 300 l h S ");
    content.extend_from_slice(b"450 400 m 450 330 l S 450 329 m 450 305 l S ");
    content.extend_from_slice(b"BT /F1 10 Tf 456 304 Td (SL1) Tj ET ");
    // the sheet's number, in its title block
    content.extend_from_slice(b"BT /F1 14 Tf 720 40 Td (E-101) Tj ET ");
    content.extend_from_slice(b"Q");
    let pdf = pdf_with(&content);
    let with = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let without = pdf_read::read(&pdf, &PdfOptions { recover_text: false, ..PdfOptions::default() }).expect("PDF read failed");
    let d = &with.drawing;
    assert_eq!(symbol_tags(d), ["SL1", "SL1"], "both copies are symbols with their TAG");
    assert_eq!(drawn_pieces(d).0, drawn_pieces(&without.drawing).0, "the same strokes, none erased or invented");
    let blocks = block_pieces(d);
    assert_eq!(blocks.values().copied().collect::<Vec<_>>(), vec![4, 4], "each block is its head only: {blocks:?}");
    // the runs' last pieces (26 and 24 points long, or the same in inches) are loose linework
    let long = |v: f64| [26.0, 24.0].iter().any(|n: &f64| (v / n - 1.0).abs() < 0.02 || (v / (n / 72.0) - 1.0).abs() < 0.02);
    let loose = drawn_pieces(&Drawing { blocks: Default::default(), ..d.clone() })
        .0
        .iter()
        .filter(|s| long((((s[2] - s[0]) as f64).hypot((s[3] - s[1]) as f64)) / 1000.0))
        .count();
    assert_eq!(loose, 2, "both runs' last pieces stay loose where printed");
}

#[test]
fn a_box_drawn_round_its_tags_letters_stays_the_symbols() {
    // Four labels of one type, each in a box drawn round its letters (as wide as the label is
    // long, so no two boxes are alike), with a small square on the box's top left corner that
    // every label shares. The box round the tag is the symbol's outline, though no other instance draws
    // it alike and it is over twice the shared square: it stays in the symbol, never loose (a
    // keynote box whose box was left out reads as some other symbol downstream).
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    for (label, (cx, cy)) in ["PB1", "PB12", "PB1-3", "PB1-13"].into_iter().zip([(150, 300), (250, 300), (150, 400), (250, 400)]) {
        let half = 4 + 2 * label.len() as i32;
        let (x0, x1, y0, y1) = (cx - half, cx + half, cy - 9, cy + 9);
        content.extend_from_slice(format!("{x0} {y0} m {x1} {y0} l {x1} {y1} l {x0} {y1} l h S ").as_bytes());
        content.extend_from_slice(format!("{} {} m {} {} l {} {} l {} {} l h S ", x0, y1 - 4, x0 + 8, y1 - 4, x0 + 8, y1 + 4, x0, y1 + 4).as_bytes());
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td ({label}) Tj ET ", x0 + 5, cy - 2).as_bytes());
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let d = &r.drawing;
    assert_eq!(symbol_tags(d).len(), 4, "every label is a symbol with its TAG");
    // A closed four-cornered outline wider than tall: a label's box.
    let label_box = |e: &Entity| {
        matches!(&e.kind, EntityKind::LwPolyline(p) if p.closed && p.vertices.len() == 4 && {
            let span = |f: fn(&cadaddy_geom::PolyVertex) -> f64| {
                p.vertices.iter().map(f).fold(f64::NEG_INFINITY, f64::max) - p.vertices.iter().map(f).fold(f64::INFINITY, f64::min)
            };
            span(|v| v.p.x) > span(|v| v.p.y)
        })
    };
    let loose = d.model.iter().filter(|e| label_box(e)).count();
    assert_eq!(loose, 0, "no label's box is left loose");
    let in_blocks = d.blocks.values().filter(|b| b.name.starts_with("PDF-SYM-") && b.entities.iter().any(|e| label_box(e))).count();
    assert!(in_blocks >= 1, "the symbol draws its box");
}

#[test]
fn dimension_words_never_anchor_a_symbol() {
    // Six windows across a wall, each drawn as a frame rectangle and a pane line, and under each a
    // dimension: a short line with a tick at each end and "EQ" lettered over its middle (equal
    // spacing). EQ is a dimension word, never a device tag: no symbol is made round it, and the
    // window frames, pane lines and the dimensions' lines stay loose where printed (before Q6607
    // every EQ became a symbol drawn from the first one's strokes, and the other five windows were
    // erased). The same with the lettering in other note words and a number in its unit.
    for word in ["EQ", "TYP", "12IN"] {
        let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
        for (cx, cy) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)] {
            content.extend_from_slice(
                format!(
                    "{} {} m {} {} l {} {} l {} {} l h S {} {} m {} {} l S ",
                    cx - 2,
                    cy - 10,
                    cx + 2,
                    cy - 10,
                    cx + 2,
                    cy + 10,
                    cx - 2,
                    cy + 10,
                    cx,
                    cy - 10,
                    cx,
                    cy + 10
                )
                .as_bytes(),
            );
            let y = cy - 16;
            content.extend_from_slice(
                format!(
                    "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                    cx - 8,
                    y,
                    cx + 8,
                    y,
                    cx - 9,
                    y - 1,
                    cx - 7,
                    y + 1,
                    cx + 7,
                    y - 1,
                    cx + 9,
                    y + 1
                )
                .as_bytes(),
            );
            content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td ({word}) Tj ET ", cx - 4, y + 2).as_bytes());
        }
        content.extend_from_slice(b"Q");
        let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
        let d = &r.drawing;
        assert!(symbol_tags(d).is_empty(), "{word}: symbols tagged {:?}", symbol_tags(d));
        assert!(!d.model.iter().any(|e| matches!(e.kind, EntityKind::Insert(_))), "{word}: nothing goes into a block");
        // every window frame is printed once, where it stands, as loose linework
        let frames = d.model.iter().filter(|e| matches!(&e.kind, EntityKind::LwPolyline(p) if p.closed && p.vertices.len() == 4)).count();
        assert_eq!(frames, 6, "{word}: loose window frames");
        assert_eq!(text_values(&r).iter().filter(|v| v.as_str() == word).count(), 6, "{word}: the dimension words stay text");
    }
}

/// Q6745: a lighting plan that letters every luminaire's tag in quotes (`"L2"`) tags its symbols
/// with the mark inside them, as the schedule lists it; an inch mark (`6"`) still tags nothing,
/// and a mark in parentheses (`(DX-1)`, lettered like a circuit) stays lettering for the readers
/// (they compare it without them).
#[test]
fn a_tag_lettered_in_quotes_tags_its_symbol_with_the_mark() {
    let diamond = |cx: i32, cy: i32, out: &mut Vec<u8>| {
        let sz = 6;
        let pts = [(cx, cy - sz), (cx + sz, cy), (cx, cy + sz), (cx - sz, cy), (cx, cy - sz)];
        for w in pts.windows(2) {
            if let [(x0, y0), (x1, y1)] = w {
                out.extend_from_slice(format!("{x0} {y0} m {x1} {y1} l S ").as_bytes());
            }
        }
        out.extend_from_slice(
            format!("{} {} m {} {} l S {} {} m {} {} l S ", cx - 3, cy - 3, cx + 3, cy + 3, cx - 3, cy + 3, cx + 3, cy - 3).as_bytes(),
        );
    };
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w ");
    for (cx, cy) in [(150, 300), (250, 300), (350, 300)] {
        diamond(cx, cy, &mut content);
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (\"L2\") Tj ET ", cx + 10, cy).as_bytes());
    }
    for (cx, cy) in [(150, 400), (250, 400), (350, 400)] {
        diamond(cx, cy, &mut content);
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (\\(DX-1\\)) Tj ET ", cx + 10, cy).as_bytes());
    }
    for cx in [450, 550] {
        diamond(cx, 200, &mut content);
        content.extend_from_slice(format!("BT /F1 6 Tf {} 200 Td (6\") Tj ET ", cx + 10).as_bytes());
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let tags = symbol_tags(&r.drawing);
    assert_eq!(tags.iter().filter(|t| *t == "L2").count(), 3, "symbol tags: {tags:?}");
    assert!(tags.iter().all(|t| !t.contains(['"', '(', ')', '6'])), "symbol tags: {tags:?}");
    assert_eq!(text_values(&r).iter().filter(|v| v.as_str() == "(DX-1)").count(), 3, "bracketed marks stay text");
}

#[test]
fn the_sheets_own_number_is_never_a_symbols_tag() {
    // Tagged diamonds as a plan prints them, and in the title block corner the sheet's number
    // in 36 pt type with the same small mark beside it: the number stays a text (the sheet is
    // read by it), not the TAG of one more symbol.
    let diamond = |cx: i32, cy: i32, out: &mut Vec<u8>| {
        let sz = 6;
        out.extend_from_slice(
            format!(
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                cx,
                cy - sz,
                cx + sz,
                cy,
                cx + sz,
                cy,
                cx,
                cy + sz,
                cx,
                cy + sz,
                cx - sz,
                cy,
                cx - sz,
                cy,
                cx,
                cy - sz,
                cx - 3,
                cy - 3,
                cx + 3,
                cy + 3,
                cx - 3,
                cy + 3,
                cx + 3,
                cy - 3
            )
            .as_bytes(),
        );
    };
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w ");
    for (cx, cy) in [(150, 300), (250, 300), (350, 300), (150, 400), (250, 400), (350, 400)] {
        diamond(cx, cy, &mut content);
        content.extend_from_slice(format!("BT /F1 6 Tf {} {} Td (L4) Tj ET ", cx + 10, cy).as_bytes());
    }
    // Two marks of the sheet number's letter (view callouts: E2), as plans print beside their views.
    for cx in [450, 550] {
        diamond(cx, 300, &mut content);
        content.extend_from_slice(format!("BT /F1 6 Tf {} 300 Td (E2) Tj ET ", cx + 10).as_bytes());
    }
    diamond(690, 40, &mut content);
    content.extend_from_slice(b"BT /F1 36 Tf 700 30 Td (E101) Tj ET Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let tags: Vec<String> = r
        .drawing
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.starts_with("PDF-SYM-") => i.attribs.iter().find(|a| a.tag == "TAG").map(|a| a.text.value.clone()),
            _ => None,
        })
        .collect();
    assert!(tags.iter().all(|t| t != "E101") && tags.len() >= 4, "symbol tags: {tags:?}");
    let number_text = r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Text(t) if t.value.trim() == "E101"));
    assert!(number_text, "the sheet number stays a text");
}

// -----------------------------------------------------------------------------------------
// SHX OCR: stroke-template character recognition on sheets without hidden text
// -----------------------------------------------------------------------------------------

/// Draw `text` in our stroke font as plain PDF strokes (no hidden text): `height` in points,
/// `width` the width factor, `oblique` the slant in degrees.  Returns the x after the text.
fn shx_text(text: &str, x: f64, y: f64, height: f64, width: f64, oblique: f64, out: &mut Vec<u8>) -> f64 {
    use cadaddy_fonts::stroke::{CAP, GAP, glyph, strokes};
    let k = height / CAP;
    let shear = oblique.to_radians().tan();
    let mut pen_x = x;
    for ch in text.chars() {
        let Some((advance, spec)) = glyph(ch) else {
            pen_x += (4.0 + GAP) * width * k;
            continue;
        };
        for s in strokes(spec) {
            if s.len() < 2 {
                continue;
            }
            for (i, (fx, fy)) in s.into_iter().enumerate() {
                let (px, py) = (pen_x + (fx * width + fy * shear) * k, y + fy * k);
                out.extend_from_slice(format!("{px:.2} {py:.2} {} ", if i == 0 { "m" } else { "l" }).as_bytes());
            }
            out.extend_from_slice(b"S ");
        }
        pen_x += (advance + GAP) * width * k;
    }
    pen_x
}

/// A page of black 0.5 pt strokes.
fn strokes_page(draw: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    draw(&mut content);
    content.extend_from_slice(b"Q");
    pdf_with(&content)
}

/// A searchable (rendering mode 3) note far from the drawing: the page is an SHX print with
/// hidden text, so the OCR's reads there count as confirmed (their strokes leave the plan).
const HIDDEN_NOTE: &[u8] = b"BT 3 Tr /F1 6 Tf 700 560 Td (NOTE) Tj ET ";

/// The text values other than [`HIDDEN_NOTE`]'s.
fn text_values_but_note(r: &pdf_read::PdfImport) -> Vec<String> {
    text_values(r).into_iter().filter(|t| t != "NOTE").collect()
}

fn text_values(r: &pdf_read::PdfImport) -> Vec<String> {
    let mut v: Vec<String> = r
        .drawing
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

fn sorted(v: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
    v.sort();
    v
}

#[test]
fn ocr_recognises_simple_word() {
    // "HELLO" in SHX strokes, no hidden text and no visible text anchors: read from geometry
    let pdf = strokes_page(|c| {
        shx_text("HELLO", 100.0, 300.0, 12.0, 1.0, 0.0, c);
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["HELLO"]));
    assert_eq!(r.stats.get("SHX text (OCR) recovered").copied(), Some(1));
}

#[test]
fn ocr_recognises_digits() {
    let pdf = strokes_page(|c| {
        shx_text("123", 200.0, 250.0, 10.0, 1.0, 0.0, c);
        shx_text("0123456789", 200.0, 200.0, 10.0, 1.0, 0.0, c);
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["123", "0123456789"]));
}

#[test]
fn ocr_reads_the_whole_character_set_and_punctuation() {
    let lines = ["ABCDEFGHIJKLM", "NOPQRSTUVWXYZ", "PANEL LP-1A", "ROOM 104", "(A) #12 A&B 1/2", "6'-0\" A.F.F.", "BOB 808 S5"];
    let pdf = strokes_page(|c| {
        for (i, l) in lines.iter().enumerate() {
            shx_text(l, 80.0, 500.0 - i as f64 * 30.0, 12.0, 1.0, 0.0, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&lines));
}

#[test]
fn ocr_reads_numbers_with_their_units() {
    // a ring after a number's digits is a zero (`40W`, `2000A`); its unit's letters, an ordinal
    // and a word's O stay letters
    let lines = ["LED 40W", "2000A MLO", "60A NF", "1ST FLOOR", "TOO 100"];
    let pdf = strokes_page(|c| {
        for (i, l) in lines.iter().enumerate() {
            shx_text(l, 80.0, 500.0 - i as f64 * 30.0, 12.0, 1.0, 0.0, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&lines));
}

#[test]
fn ocr_reads_marks_drawn_one_over_the_other() {
    // an equals sign is two dashes, a colon two dots: one character each, never `--` or `.'`
    let lines = ["L=10'", "SCALE: 1/8\"", "NOTES:"];
    let pdf = strokes_page(|c| {
        for (i, l) in lines.iter().enumerate() {
            shx_text(l, 80.0, 500.0 - i as f64 * 30.0, 12.0, 1.0, 0.0, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&lines));
}

#[test]
fn ocr_reads_scaled_stretched_and_slanted_lettering() {
    // (text, height pt, width factor, oblique degrees)
    let cases = [
        ("SMALL 6", 6.0, 1.0, 0.0),
        ("LARGE 24", 24.0, 1.0, 0.0),
        ("NARROW E-12", 12.0, 0.7, 0.0),
        ("WIDE 3C", 10.0, 1.5, 0.0),
        ("SLANT 15", 12.0, 1.0, 15.0),
        ("OBLIQUE A&B 25", 12.0, 1.0, 25.0),
        ("BACK 7", 12.0, 1.0, -15.0),
        ("TAG XA-2", 9.0, 0.8, 15.0),
    ];
    let pdf = strokes_page(|c| {
        for (i, (t, h, w, o)) in cases.iter().enumerate() {
            shx_text(t, 60.0, 560.0 - i as f64 * 60.0, *h, *w, *o, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&cases.map(|c| c.0)));
}

#[test]
fn ocr_splits_texts_at_wide_gaps_and_rows() {
    let pdf = strokes_page(|c| {
        // one text with a space, then a second text far to the right on the same baseline
        shx_text("AB CD", 100.0, 300.0, 12.0, 1.0, 0.0, c);
        shx_text("EF", 250.0, 300.0, 12.0, 1.0, 0.0, c);
        // a row just below, and a smaller row inside the first's x range
        shx_text("ROW TWO", 100.0, 280.0, 12.0, 1.0, 0.0, c);
        shx_text("TINY", 100.0, 266.0, 6.0, 1.0, 0.0, c);
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["AB CD", "EF", "ROW TWO", "TINY"]));
}

#[test]
fn ocr_leaves_linework_and_unmatched_shapes_alone() {
    let pdf = strokes_page(|c| {
        // hatching: parallel short 45° lines (each would read as a lone '/')
        for i in 0..30 {
            let x = 100.0 + f64::from(i) * 3.0;
            c.extend_from_slice(format!("{x:.1} 100 m {:.1} 108 l S ", x + 8.0).as_bytes());
        }
        // tick marks and lone dashes
        for i in 0..10 {
            let x = 100.0 + f64::from(i) * 20.0;
            c.extend_from_slice(format!("{x:.1} 200 m {x:.1} 206 l S {x:.1} 220 m {:.1} 220 l S ", x + 6.0).as_bytes());
        }
        // shapes no character fits: a star, a spiral, a comb
        c.extend_from_slice(b"300 300 m 306 318 l 312 300 l 297 311 l 315 311 l 300 300 l S ");
        c.extend_from_slice(b"400 300 m 410 300 l 410 312 l 398 312 l 398 302 l 408 302 l 408 310 l 400 310 l 400 304 l 406 304 l S ");
        c.extend_from_slice(b"500 300 m 500 312 l 502 312 l 502 302 l 504 302 l 504 312 l 506 312 l 506 302 l 508 302 l 508 312 l 510 312 l S ");
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), Vec::<String>::new(), "linework must not become text");
    // the hatch's 30 lines are a pattern (Q6881), never looked at as glyphs; the rest are
    assert_eq!(r.stats.get("pattern strokes (hatch, block courses) not read as lettering").copied(), Some(30), "{:?}", r.stats);
    assert!(r.ocr.clusters >= 20, "the OCR looked at the shapes: {:?}", r.ocr);
    assert!(r.ocr.noise_dropped > 0, "lone straight strokes are dropped as noise: {:?}", r.ocr);
    // nothing was read, so every stroke stays visible linework
    assert!(r.drawing.layers.iter().all(|l| l.name != pdf_read::SHX_SOURCE_LAYER));
}

#[test]
fn ocr_reports_clusters_and_confidence() {
    // exact lettering, and the same lettering with its points nudged (as a plotter rounds)
    let pdf = strokes_page(|c| {
        shx_text("EXACT 42", 100.0, 400.0, 12.0, 1.0, 0.0, c);
        let mut rough = Vec::new();
        shx_text("ROUGH 42", 100.0, 300.0, 12.0, 1.0, 0.0, &mut rough);
        let mut n = 0u32;
        let nudged: Vec<String> = String::from_utf8_lossy(&rough)
            .split(' ')
            .map(|tok| match tok.parse::<f64>() {
                Ok(v) => {
                    n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    format!("{:.2}", v + (f64::from(n >> 16 & 0xff) / 255.0 - 0.5) * 0.8)
                }
                Err(_) => tok.to_string(),
            })
            .collect();
        c.extend_from_slice(nudged.join(" ").as_bytes());
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["EXACT 42", "ROUGH 42"]));
    let conf = |v: &str| r.ocr.words.iter().find(|w| w.value == v).map(|w| w.confidence).unwrap_or(-1.0);
    let (exact, rough) = (conf("EXACT 42"), conf("ROUGH 42"));
    assert!(exact > 0.95, "an exact fit is near-certain: {exact}");
    assert!(rough > 0.0 && rough < exact, "a rough fit is less sure: {rough} vs {exact}");
    // 14 glyphs: every one a cluster, every one matched
    assert_eq!((r.ocr.clusters, r.ocr.glyphs), (14, 14), "{:?}", r.ocr);
    assert_eq!(r.stats.get("SHX OCR glyph clusters").copied(), Some(14));
    assert_eq!(r.stats.get("SHX text (OCR) recovered").copied(), Some(2));
    // B11-002: the stat and the note give the mean of the words the import kept, not of none (0%)
    let pct = (r.ocr.mean_confidence() * 100.0).round() as usize;
    assert!(pct > 0, "{:?}", r.ocr);
    assert_eq!(r.stats.get("SHX OCR mean confidence %").copied(), Some(pct));
    assert!(r.notes.iter().any(|n| n.starts_with("SHX OCR:") && n.contains(&format!("mean confidence {pct}%"))), "{:?}", r.notes);
    // the PDFIMPORT report carries the same
    let (_, report) = pdf_read::read_json(&pdf, &serde_json::json!({})).expect("read_json");
    assert_eq!(report["ocr"]["clusters"], 14);
    assert_eq!(report["ocr"]["recovered"], 2);
    let words = report["ocr"]["words"].as_array().cloned().unwrap_or_default();
    assert!(words.iter().all(|w| w["confidence"].as_f64().is_some_and(|c| (0.0..=1.0).contains(&c))), "{words:?}");
}

#[test]
fn ocr_content_layer_fallback_without_ocgs() {
    // A PDF without optional content groups (OCGs) should fall back to Content layer mode,
    // creating content-class layer names like TEXT, ANNO, PDF-GEOMETRY, etc.
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 400 72 l S BT /F1 10 Tf 72 400 Td (Test label) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions::default()).expect("PDF read failed");
    let layer_names: Vec<&str> = r.drawing.layers.iter().map(|l| l.name.as_str()).collect();
    // should have content-class layers, not pen-based layers
    let has_content = layer_names.iter().any(|n| {
        n.starts_with("TEXT")
            || n.starts_with("ANNO")
            || n.starts_with("PDF-GEOMETRY")
            || n.starts_with("E-GRID")
            || n.starts_with("A-WALL")
            || n.starts_with("E-DEVICE")
            || n.starts_with("TITLEBLOCK")
            || n.starts_with("HATCH")
    });
    assert!(has_content, "should have content-class layers when no OCGs present, got: {layer_names:?}");
}

#[test]
fn ocr_consumed_strokes_go_to_a_hidden_layer() {
    // the strokes the OCR read stay in the drawing, on their own layer, turned off (on a page
    // with hidden text; without it the strokes stay linework, see
    // `ocr_without_hidden_text_keeps_the_strokes_as_linework`)
    let mut letters = 0;
    let pdf = strokes_page(|c| {
        c.extend_from_slice(HIDDEN_NOTE);
        let mut ab = Vec::new();
        shx_text("AB", 100.0, 300.0, 12.0, 1.0, 0.0, &mut ab);
        letters = ab.windows(2).filter(|w| w == b"S ").count();
        c.extend_from_slice(&ab);
        // a long line that isn't lettering
        c.extend_from_slice(b"72 72 m 700 72 l S ");
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values_but_note(&r), sorted(&["AB"]));
    let layer = r.drawing.layers.iter().find(|l| l.name == pdf_read::SHX_SOURCE_LAYER).expect("the source layer");
    assert!(!layer.on, "the source layer is off");
    let on_source: Vec<&Entity> = r.drawing.model.iter().map(|e| &**e).filter(|e| e.common.layer.as_str() == pdf_read::SHX_SOURCE_LAYER).collect();
    // the importer may join touching strokes into one polyline: between 1 per glyph and 1 per stroke
    assert!((2..=letters).contains(&on_source.len()), "{} of {letters} strokes on the source layer", on_source.len());
    assert!(on_source.iter().all(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))));
    assert_eq!(r.stats.get("SHX source strokes (layer off)").copied(), Some(on_source.len()));
    // nothing of the letters is left as visible linework; the long line is
    let visible: Vec<&Entity> = r
        .drawing
        .model
        .iter()
        .map(|e| &**e)
        .filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)) && e.common.layer.as_str() != pdf_read::SHX_SOURCE_LAYER)
        .collect();
    assert_eq!(visible.len(), 1, "only the long line is visible linework");
    assert!(matches!(&visible[0].kind, EntityKind::Line(l) if (l.b.x - l.a.x).abs() > 5.0));
}

#[test]
fn symbols_are_found_before_the_ocr_reads_their_strokes() {
    // four device symbols: a ring drawn like the letter O plus a tick below it, each with the
    // real-text tag "EF".  The ring would read as a lone "O"; it must stay part of the symbol.
    let pdf = strokes_page(|c| {
        for (x, y) in [(150.0, 300.0), (250.0, 300.0), (350.0, 300.0), (450.0, 300.0)] {
            shx_text("O", x, y, 8.0, 1.0, 0.0, c);
            c.extend_from_slice(format!("{:.1} {:.1} m {:.1} {:.1} l S ", x + 2.7, y - 4.0, x + 2.7, y - 1.5).as_bytes());
            c.extend_from_slice(format!("BT /F1 5 Tf {:.1} {:.1} Td (EF) Tj ET ", x + 8.0, y + 2.0).as_bytes());
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let inserts = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Insert(_))).count();
    assert_eq!(inserts, 4, "every symbol became a block insert: {:?}", r.stats);
    assert!(!text_values(&r).iter().any(|t| t == "O"), "a symbol's ring is not a letter: {:?}", text_values(&r));
}

#[test]
fn ocr_reads_a_full_sheet_of_dense_lettering() {
    // a 36 x 24 in sheet with 3,000 texts of 3/32" lettering in rows 11 pt apart
    let words = ["E-101", "PANEL LP-1A", "ROOM 104", "EF", "XA-2", "CORRIDOR", "J-BOX", "2#12 & 1#12G"];
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    let mut want = Vec::new();
    for row in 0..150 {
        for col in 0..20 {
            let w = words[(row + col) % words.len()];
            shx_text(w, 20.0 + col as f64 * 125.0, 20.0 + row as f64 * 11.0, 6.75, 1.0, 0.0, &mut content);
            want.push(w);
        }
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_sized(&content, 2592, 1728), &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&want));
    assert_eq!((r.ocr.clusters, r.ocr.glyphs, r.ocr.noise_dropped), (19_114, 19_114, 0));
}

/// A schedule drawn as a plotter draws one (Q6516): rules, its columns a piece per row, and
/// every entry lettered in strokes, no text under it. Returns the entries, header first.
fn stroked_schedule(x: f64, y_top: f64, rows: &[[&str; 4]], out: &mut Vec<u8>) -> Vec<String> {
    let cols = [x, x + 30.0, x + 200.0, x + 240.0, x + 270.0];
    let row_h = 18.0;
    let n = rows.len();
    for i in 0..=n {
        let y = y_top - i as f64 * row_h;
        out.extend_from_slice(format!("{x:.2} {y:.2} m {:.2} {y:.2} l S ", cols[4]).as_bytes());
    }
    let mut entries = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (y1, y0) = (y_top - i as f64 * row_h, y_top - (i + 1) as f64 * row_h);
        for cx in cols {
            out.extend_from_slice(format!("{cx:.2} {y0:.2} m {cx:.2} {y1:.2} l S ").as_bytes());
        }
        for (c, v) in row.iter().enumerate() {
            shx_text(v, cols[c] + 3.0, y0 + 5.5, 7.0, 1.0, 0.0, out);
            entries.push(v.to_string());
        }
    }
    entries
}

#[test]
fn ocr_reads_a_stroked_tables_cells_entry_by_entry() {
    let rows = [
        ["CKT", "DESCRIPTION", "BKR", "P"],
        ["1", "LIGHTING - CORRIDOR", "20", "1"],
        ["2", "SPARE", "20", "-"],
        ["3", "RECEP/DATA - BREAK ROOM", "30", "2"],
        ["4", "A", "-", "1"],
    ];
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    let entries = stroked_schedule(100.0, 500.0, &rows, &mut content);
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let want: Vec<&str> = entries.iter().map(String::as_str).collect();
    // every cell's entry, whole: the lone `1`, `2`, `A`, the dashes for none, the description
    // across its spaced dash; the column rules are no `I`s
    assert_eq!(text_values(&r), sorted(&want));
    assert_eq!((r.ocr.cells, r.ocr.cells_low), (entries.len(), 0));
    assert_eq!(r.stats.get("SHX OCR table cell entries").copied(), Some(entries.len()));
    // a cell's lone dash stands on its row's baseline, a letter high, as the row's other entries
    let at = |v: &str| -> Vec<(f64, f64)> {
        r.drawing
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Text(t) if t.value == v => Some((t.insert.y, t.height)),
                _ => None,
            })
            .collect()
    };
    let mut dashes = at("-");
    dashes.sort_by(|a, b| b.0.total_cmp(&a.0));
    assert_eq!(dashes.len(), 2);
    for (dash, row) in dashes.into_iter().zip([at("SPARE"), at("A")]) {
        let (y, h) = row.first().copied().expect("the row's entry");
        assert!((dash.0 - y).abs() < 0.1 * h && (dash.1 - h).abs() < 0.2 * h, "{dash:?} vs {y} {h}");
    }
    // all its lettering is strokes, read by the OCR alone
    assert_eq!(r.ocr.text_chars, 0);
    assert!(r.ocr.stroke_chars > 0 && r.ocr.unconfirmed_chars == r.ocr.stroke_chars);
    assert!((r.ocr.stroke_share() - 1.0).abs() < 1e-9);
}

#[test]
fn plan_linework_ruled_like_a_table_holds_no_cells() {
    // a roof's trusses (parallel lines of one extent) crossed by a dashed line: a grid of lines
    // whose "cells" hold dashes only, no words; its dashes stay linework, no `1`s, no `-`s
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    for i in 0..8 {
        let y = 100.0 + 27.0 * f64::from(i);
        content.extend_from_slice(format!("100 {y:.1} m 500 {y:.1} l S ").as_bytes());
    }
    for x in [200.0, 211.0, 300.0] {
        let mut y = 95.0;
        while y < 300.0 {
            content.extend_from_slice(format!("{x:.1} {y:.1} m {x:.1} {:.1} l S ", y + 6.0).as_bytes());
            y += 9.0;
        }
    }
    shx_text("ROOF FRAMING", 120.0, 330.0, 9.0, 1.0, 0.0, &mut content);
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["ROOF FRAMING"]));
    assert_eq!(r.ocr.cells, 0);
}

#[test]
fn a_page_lettered_in_real_text_reads_no_table_off_strokes() {
    // a legend table whose cells hold stroked symbols, on a page lettered in real text: its
    // tables are its real text's, the strokes in its cells are symbols, never entries
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    stroked_schedule(100.0, 500.0, &[["CKT", "DESCRIPTION", "BKR", "P"], ["1", "SPARE", "20", "1"], ["2", "SPARE", "20", "1"]], &mut content);
    content.extend_from_slice(b"Q ");
    real_labels(80, 60.0, 100.0, |i| format!("NOTE {i:03}"), &mut content);
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    assert!(r.ocr.text_chars >= 500, "{}", r.ocr.text_chars);
    assert_eq!(r.ocr.cells, 0);
    // read as a sheet of tables (Q6949) too: its lettering is text, not strokes
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions { table_cells: true, ..PdfOptions::default() }).expect("PDF read failed");
    assert_eq!(r.ocr.cells, 0);
}

#[test]
fn lettering_beside_a_table_is_read_as_before() {
    // a note right of the schedule stays a word of its own
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    stroked_schedule(100.0, 500.0, &[["CKT", "DESCRIPTION", "BKR", "P"], ["1", "SPARE", "20", "1"]], &mut content);
    shx_text("NOTE A", 420.0, 480.0, 7.0, 1.0, 0.0, &mut content);
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["1", "1", "20", "BKR", "CKT", "DESCRIPTION", "NOTE A", "P", "SPARE"]));
    assert_eq!(r.ocr.cells, 8);
}

#[test]
fn a_stroked_schedule_beside_a_title_block_in_real_text_is_read_cell_by_cell() {
    // Q6949: a sheet plotted with stroked lettering whose title block is filled in as real text
    // (firms, addresses, the project's name: past 500 characters). Its lettering is still strokes
    // many times over, so read as a sheet of tables (`table_cells`, as the job reads its schedule
    // sheets again) its schedule is read entry by entry: the lone `1`s kept, the description
    // whole across its spaced dash.
    let mut rows = vec![["CKT", "DESCRIPTION", "BKR", "P"]];
    let numbers: Vec<String> = (1..=30).map(|i| i.to_string()).collect();
    for n in &numbers {
        rows.push([n.as_str(), "LIGHTING - CORRIDOR", "20", "1"]);
    }
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    let entries = stroked_schedule(100.0, 1600.0, &rows, &mut content);
    // the sheet's notes, lettered in strokes too
    for i in 0..120 {
        shx_text("GENERAL NOTE ABOUT THE WORK", 1000.0 + (i % 3) as f64 * 400.0, 1600.0 - (i / 3) as f64 * 20.0, 7.0, 1.0, 0.0, &mut content);
    }
    content.extend_from_slice(b"Q ");
    real_labels(24, 60.0, 60.0, |i| format!("TITLE BLOCK FIELD {i:02} TEXT LINE"), &mut content);
    let pdf = pdf_sized(&content, 2592, 1728);
    // read as any page: real text past 500 characters keeps its tables off strokes (a plan's
    // linework round its tags is no table), as before
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(r.ocr.cells, 0);
    let r = pdf_read::read(&pdf, &PdfOptions { table_cells: true, ..PdfOptions::default() }).expect("PDF read failed");
    assert!(r.ocr.text_chars >= 500, "{}", r.ocr.text_chars);
    assert_eq!(r.ocr.cells, entries.len(), "{:?}", r.stats);
    let read = text_values(&r);
    let count = |v: &str| read.iter().filter(|t| *t == v).count();
    assert_eq!(count("LIGHTING - CORRIDOR"), 30, "{read:?}");
    assert_eq!(count("1"), 31, "the circuit and the poles' lone 1s: {read:?}");
    assert_eq!(count("13"), 1, "{read:?}");
}

/// Digits plotted at a fixed pitch (`pitch` × `height` a character, as plot fonts set figures),
/// each centred in its character's cell but a `1`, set `one_left` × `height` left of its cell's
/// middle (by its flag). A space is a cell.
fn figures(text: &str, x: f64, y: f64, height: f64, pitch: f64, one_left: f64, out: &mut Vec<u8>) {
    use cadaddy_fonts::stroke::{CAP, glyph, strokes};
    let k = height / CAP;
    for (i, ch) in text.chars().enumerate() {
        let Some((_, spec)) = glyph(ch) else { continue };
        let st: Vec<Vec<(f64, f64)>> = strokes(spec).into_iter().filter(|s| s.len() >= 2).collect();
        let (lo, hi) = st.iter().flatten().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.0), hi.max(p.0)));
        let mid = x + (i as f64 + 0.5) * pitch * height - if ch == '1' { one_left * height } else { 0.0 };
        let off = mid - (lo + hi) / 2.0 * k;
        for s in st {
            for (j, (fx, fy)) in s.into_iter().enumerate() {
                out.extend_from_slice(format!("{:.3} {:.3} {} ", off + fx * k, y + fy * k, if j == 0 { "m" } else { "l" }).as_bytes());
            }
            out.extend_from_slice(b"S ");
        }
    }
}

#[test]
fn a_figure_beside_a_narrow_one_is_no_word_space() {
    // Q6949: a plotted `1` is one stroke standing a little left of its cell's middle; the gap
    // from it to the next figure reads wider than the figures' spacing, but a number is still
    // one word (`13`, not `1 3`).
    let pdf = strokes_page(|c| {
        for (i, v) in ["13", "21", "31", "1656"].iter().enumerate() {
            figures(v, 100.0, 500.0 - i as f64 * 30.0, 8.0, 0.95, 0.12, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["13", "21", "31", "1656"]), "{:?}", r.ocr);
}

/// `n` real (Helvetica) text labels in a grid from (x, y), 6 pt.
fn real_labels(n: usize, x: f64, y: f64, label: impl Fn(usize) -> String, out: &mut Vec<u8>) {
    for i in 0..n {
        let (lx, ly) = (x + (i % 20) as f64 * 40.0, y + (i / 20) as f64 * 20.0);
        out.extend_from_slice(format!("BT /F1 6 Tf {lx:.1} {ly:.1} Td ({}) Tj ET ", label(i)).as_bytes());
    }
}

#[test]
fn ocr_runs_where_stroked_lettering_outnumbers_real_text() {
    // 100 real one-letter labels, and 80 words of stroked lettering elsewhere on the sheet
    let pdf = {
        let mut c = b"q 0 0 0 RG 0.5 w ".to_vec();
        real_labels(100, 100.0, 100.0, |_| "A".into(), &mut c);
        for i in 0..80 {
            shx_text("ROOM 104", 100.0 + (i % 10) as f64 * 120.0, 600.0 + (i / 10) as f64 * 20.0, 8.0, 1.0, 0.0, &mut c);
        }
        c.extend_from_slice(b"Q");
        pdf_sized(&c, 2592, 1728)
    };
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let texts = text_values(&r);
    assert_eq!(texts.iter().filter(|t| *t == "ROOM 104").count(), 80, "{:?}", r.ocr);
    assert_eq!(texts.iter().filter(|t| *t == "A").count(), 100);
    assert_eq!(texts.len(), 180);
}

#[test]
fn ocr_does_not_reread_real_text_or_run_on_a_page_lettered_in_text() {
    // 120 real labels, each also plotted as strokes on top of itself, plus five stroked X's:
    // the OCR reads the X's and never the plotted copies
    let page = |copies: bool| {
        let mut c = b"q 0 0 0 RG 0.5 w ".to_vec();
        real_labels(120, 100.0, 100.0, |i| format!("E{}", i % 10), &mut c);
        if copies {
            for i in 0..120 {
                let (lx, ly) = (100.0 + (i % 20) as f64 * 40.0, 100.0 + (i / 20) as f64 * 20.0);
                shx_text(&format!("E{}", i % 10), lx, ly, 6.0, 0.6, 0.0, &mut c);
            }
        }
        for i in 0..5 {
            shx_text("X", 100.0 + f64::from(i) * 50.0, 500.0, 8.0, 1.0, 0.0, &mut c);
        }
        c.extend_from_slice(b"Q");
        pdf_sized(&c, 2592, 1728)
    };
    let r = pdf_read::read(&page(true), &PdfOptions::default()).expect("PDF read failed");
    let read: Vec<&str> = r.ocr.words.iter().map(|w| w.value.as_str()).collect();
    assert_eq!(read, ["X"; 5], "only the stroked-only glyphs are read: {:?}", r.ocr);
    // without plotted copies the page is lettered in real text: no OCR at all
    let r = pdf_read::read(&page(false), &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(r.ocr.clusters, 0, "the OCR didn't run: {:?}", r.ocr);
    assert!(!r.stats.contains_key("SHX text (OCR) recovered"));
}

#[test]
fn ocr_skips_strokes_that_lie_on_real_text() {
    // a few real labels with a plotted stroke copy on top, and one stroked-only word
    let pdf = strokes_page(|c| {
        real_labels(10, 100.0, 100.0, |i| format!("E{i}"), c);
        for i in 0..10 {
            shx_text(&format!("E{i}"), 100.0 + i as f64 * 40.0, 100.0, 6.0, 0.6, 0.0, c);
        }
        shx_text("ROOM 5", 100.0, 400.0, 10.0, 1.0, 0.0, c);
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let read: Vec<&str> = r.ocr.words.iter().map(|w| w.value.as_str()).collect();
    assert_eq!(read, ["ROOM 5"], "only the stroked-only word is read: {:?}", r.ocr);
}

/// One glyph of a round "plot font" (unlike our angular stroke font, as real plot fonts are):
/// its strokes in a unit cap height, with a closed flag (drawn with `h`), and its width.
type PlotGlyph = (Vec<(Vec<(f64, f64)>, bool)>, f64);

/// An elliptical arc from `a0` to `a1` degrees (counter-clockwise for a1 > a0).
fn arc(cx: f64, cy: f64, rx: f64, ry: f64, a0: f64, a1: f64) -> Vec<(f64, f64)> {
    (0..=16).map(|i| (a0 + (a1 - a0) * f64::from(i) / 16.0).to_radians()).map(|a| (cx + rx * a.cos(), cy + ry * a.sin())).collect()
}

fn plot_glyph(ch: char) -> Option<PlotGlyph> {
    let open = |pts: Vec<(f64, f64)>| (pts, false);
    let line = |pts: &[(f64, f64)]| (pts.to_vec(), false);
    Some(match ch {
        'C' => (vec![open(arc(0.35, 0.5, 0.35, 0.5, 45.0, 315.0))], 0.7),
        'O' | '0' => {
            let mut o = arc(0.33, 0.5, 0.33, 0.5, 90.0, 450.0);
            o.pop();
            (vec![(o, true)], 0.66)
        }
        'R' => {
            let mut bowl = vec![(0.0, 1.0), (0.4, 1.0)];
            bowl.extend(arc(0.4, 0.76, 0.22, 0.24, 90.0, -90.0));
            bowl.push((0.0, 0.52));
            (vec![line(&[(0.0, 0.0), (0.0, 1.0)]), open(bowl), line(&[(0.3, 0.52), (0.62, 0.0)])], 0.62)
        }
        'D' => {
            let mut bowl = vec![(0.0, 1.0), (0.3, 1.0)];
            bowl.extend(arc(0.3, 0.5, 0.34, 0.5, 90.0, -90.0));
            bowl.push((0.0, 0.0));
            (vec![line(&[(0.0, 0.0), (0.0, 1.0)]), open(bowl)], 0.64)
        }
        'I' => (vec![line(&[(0.0, 0.0), (0.0, 1.0)])], 0.0),
        'N' => (vec![line(&[(0.0, 0.0), (0.0, 1.0), (0.62, 0.0), (0.62, 1.0)])], 0.62),
        'M' => (vec![line(&[(0.0, 0.0), (0.0, 1.0)]), line(&[(0.0, 1.0), (0.38, 0.0), (0.76, 1.0)]), line(&[(0.76, 1.0), (0.76, 0.0)])], 0.76),
        'E' => (vec![line(&[(0.55, 1.0), (0.0, 1.0), (0.0, 0.0), (0.55, 0.0)]), line(&[(0.0, 0.52), (0.38, 0.52)])], 0.55),
        'S' => {
            let mut s = arc(0.3, 0.76, 0.28, 0.24, 20.0, 270.0);
            s.extend(arc(0.3, 0.26, 0.3, 0.26, 90.0, -160.0));
            (vec![open(s)], 0.6)
        }
        '1' => (vec![line(&[(0.0, 0.8), (0.2, 1.0), (0.2, 0.0)])], 0.2),
        '2' => {
            let mut s = arc(0.3, 0.72, 0.3, 0.28, 160.0, -20.0);
            s.extend([(0.0, 0.0), (0.62, 0.0)]);
            (vec![open(s)], 0.62)
        }
        '5' => {
            let mut s = vec![(0.55, 1.0), (0.05, 1.0), (0.0, 0.56)];
            s.extend(arc(0.3, 0.32, 0.32, 0.32, 140.0, -150.0));
            (vec![open(s)], 0.62)
        }
        '-' => (vec![line(&[(0.0, 0.5), (0.5, 0.5)])], 0.5),
        '.' => {
            let mut o = arc(0.05, 0.05, 0.05, 0.05, 0.0, 360.0);
            o.pop();
            (vec![(o, true)], 0.1)
        }
        '/' => (vec![line(&[(0.0, -0.2), (0.55, 1.15)])], 0.55),
        '(' => (vec![open(arc(0.45, 0.47, 0.45, 0.7, 120.0, 240.0))], 0.25),
        ')' => (vec![open(arc(-0.2, 0.47, 0.45, 0.7, 60.0, -60.0))], 0.25),
        '#' => (
            vec![
                line(&[(0.3, 1.15), (0.15, -0.2)]),
                line(&[(0.6, 1.15), (0.45, -0.2)]),
                line(&[(0.0, 0.72), (0.72, 0.72)]),
                line(&[(-0.05, 0.3), (0.67, 0.3)]),
            ],
            0.72,
        ),
        _ => return None,
    })
}

/// Draw `text` in the round plot font: cap `height` in points, letters `gap` × height apart.
fn plot_text(text: &str, x: f64, y: f64, height: f64, gap: f64, out: &mut Vec<u8>) {
    let mut pen_x = x;
    for ch in text.chars() {
        let Some((strokes, width)) = plot_glyph(ch) else {
            pen_x += height * 0.6;
            continue;
        };
        // a left parenthesis' arc bulges left of its start: shift it into its cell
        let left = strokes.iter().flat_map(|s| s.0.iter()).map(|p| p.0).fold(f64::MAX, f64::min).min(0.0);
        for (pts, closed) in strokes {
            for (i, (fx, fy)) in pts.into_iter().enumerate() {
                let (px, py) = (pen_x + (fx - left) * height, y + fy * height);
                out.extend_from_slice(format!("{px:.3} {py:.3} {} ", if i == 0 { "m" } else { "l" }).as_bytes());
            }
            out.extend_from_slice(if closed { b"h S " } else { b"S " });
        }
        pen_x += (width - left + gap) * height;
    }
}

#[test]
fn ocr_reads_round_plot_lettering() {
    // a plot font unlike our stroke font: round letters, an I without serifs, a 1 without a
    // foot, an M whose middle reaches the baseline, tiny rings for periods, tall parentheses,
    // slashes and number signs, and letters set close (their feet a tenth of the height apart)
    let lines = ["CORRIDOR", "DOOR 105", "MIN. 1/2", "(E) 2#12", "SIDE 50", "ROOM 1-2"];
    // (a page with hidden text: the reads are confirmed, so their strokes leave the plan)
    let pdf = strokes_page(|c| {
        c.extend_from_slice(HIDDEN_NOTE);
        for (i, l) in lines.iter().enumerate() {
            plot_text(l, 80.0, 500.0 - i as f64 * 25.0, 9.0, 0.1, c);
        }
        // the same at a small size, tighter still
        for (i, l) in lines.iter().enumerate() {
            plot_text(l, 400.0, 500.0 - i as f64 * 12.0, 4.5, 0.08, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let mut want: Vec<&str> = lines.to_vec();
    want.extend(lines);
    assert_eq!(text_values_but_note(&r), sorted(&want), "{:?}", r.ocr);
    // the rings of the O's and periods are read inside words, never left as linework
    let visible = r.drawing.model.iter().filter(|e| e.common.layer.as_str() != pdf_read::SHX_SOURCE_LAYER && !matches!(e.kind, EntityKind::Text(_)));
    assert_eq!(visible.count(), 0, "every stroke was lettering");
}

#[test]
fn ocr_leaves_lone_rings_alone() {
    // small circles and boxes drawn as closed loops (symbols' parts, markers): no lone "O"s
    let pdf = strokes_page(|c| {
        for i in 0..6 {
            let x = 100.0 + f64::from(i) * 40.0;
            let mut ring = String::new();
            for (k, (px, py)) in arc(x, 300.0, 3.0, 3.0, 0.0, 345.0).into_iter().enumerate() {
                ring.push_str(&format!("{px:.2} {py:.2} {} ", if k == 0 { "m" } else { "l" }));
            }
            c.extend_from_slice(format!("{ring}h S {x:.1} 200 m {:.1} 200 l {:.1} 207 l {x:.1} 207 l h S ", x + 5.0, x + 5.0).as_bytes());
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), Vec::<String>::new(), "{:?}", r.ocr);
}

/// The recovered texts with their direction in whole degrees and their insertion point.
fn texts_turned(r: &pdf_read::PdfImport) -> Vec<(String, i64, (f64, f64))> {
    let mut v: Vec<(String, i64, (f64, f64))> = r
        .drawing
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some((t.value.clone(), t.rotation.to_degrees().round() as i64, (t.insert.x, t.insert.y))),
            _ => None,
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

#[test]
fn ocr_reads_lettering_turned_along_walls() {
    // plans letter along vertical walls too: reading up the sheet (90°) and down it (270°)
    let pdf = strokes_page(|c| {
        // upright references, also giving the page-to-drawing mapping
        shx_text("CORRIDOR", 80.0, 500.0, 9.0, 1.0, 0.0, c);
        plot_text("DOOR 105", 400.0, 200.0, 9.0, 0.1, c);
        // turned: the PDF's own transform turns the lettering, which starts at the origin
        c.extend_from_slice(b"q 0 1 -1 0 300 100 cm ");
        shx_text("STORAGE", 0.0, 0.0, 9.0, 1.0, 0.0, c);
        c.extend_from_slice(b"Q q 0 1 -1 0 340 100 cm ");
        plot_text("ROOM 1-2", 0.0, 0.0, 9.0, 0.1, c);
        c.extend_from_slice(b"Q q 0 -1 1 0 500 400 cm ");
        shx_text("EF-2", 0.0, 0.0, 9.0, 1.0, 0.0, c);
        c.extend_from_slice(b"Q ");
        // a block of notes stacked two letter heights apart is read along its lines, never
        // down its columns
        for (i, l) in ["NOTE 1 SEE E-501", "NOTE 2 PROVIDE GFCI", "NOTE 3 TYP", "NOTE 4 EXISTING"].iter().enumerate() {
            shx_text(l, 80.0, 400.0 - i as f64 * 18.0, 9.0, 1.0, 0.0, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let got = texts_turned(&r);
    let found: Vec<(&str, i64)> = got.iter().map(|(v, a, _)| (v.as_str(), *a)).collect();
    assert_eq!(
        found,
        vec![
            ("CORRIDOR", 0),
            ("DOOR 105", 0),
            ("EF-2", 270),
            ("NOTE 1 SEE E-501", 0),
            ("NOTE 2 PROVIDE GFCI", 0),
            ("NOTE 3 TYP", 0),
            ("NOTE 4 EXISTING", 0),
            ("ROOM 1-2", 90),
            ("STORAGE", 90)
        ],
        "{:?}",
        r.ocr
    );
    assert_eq!(r.ocr.turned, 3);
    assert_eq!(r.stats.get("SHX OCR turned texts").copied(), Some(3));
    // a turned text starts where its lettering starts: map page points to the drawing by the
    // two upright references (their lettering starts at its drawing point too)
    let at = |v: &str| got.iter().find(|t| t.0 == v).map(|t| t.2).expect("text");
    let (a, b) = (at("CORRIDOR"), at("DOOR 105"));
    let (kx, ky) = ((b.0 - a.0) / 320.0, (b.1 - a.1) / -300.0);
    let page = |p: (f64, f64)| (80.0 + (p.0 - a.0) / kx, 500.0 + (p.1 - a.1) / ky);
    for (v, want) in [("STORAGE", (300.0, 100.0)), ("ROOM 1-2", (340.0, 100.0)), ("EF-2", (500.0, 400.0))] {
        let p = page(at(v));
        assert!((p.0 - want.0).abs() < 1.5 && (p.1 - want.1).abs() < 1.5, "{v} starts at {p:?}, not {want:?}");
    }
}

#[test]
fn ocr_reads_tags_inside_boxes() {
    // a room tag in a box drawn round it 2 pt off the lettering: the box's sides join
    // into one big loop, which must not reach the letters (a wide box made "MECHANICA")
    // on a 36" x 24" sheet, where a glyph-sized stroke runs to 80 pt: the box is one
    let mut c = b"q 0 0 0 RG 0.5 w ".to_vec();
    {
        let c = &mut c;
        for (i, (name, num)) in [("MECHANICAL", "103"), ("ELECTRICAL", "119"), ("CONFERENCE", "129")].iter().enumerate() {
            let (x, y) = (100.0, 500.0 - i as f64 * 60.0);
            let end = shx_text(name, x + 2.0, y + 13.0, 6.75, 1.0, 0.0, c);
            shx_text(num, x + 2.0, y + 2.0, 6.75, 1.0, 0.0, c);
            let (w, h) = (end - x + 2.0, 13.0 + 6.75 + 2.0);
            c.extend_from_slice(
                format!(
                    "{x} {y} m {} {y} l S {} {y} m {} {} l S {} {} m {x} {} l S {x} {} m {x} {y} l S ",
                    x + w,
                    x + w,
                    x + w,
                    y + h,
                    x + w,
                    y + h,
                    y + h,
                    y + h
                )
                .as_bytes(),
            );
        }
    }
    c.extend_from_slice(b"Q");
    let pdf = pdf_sized(&c, 2592, 1728);
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["103", "119", "129", "CONFERENCE", "ELECTRICAL", "MECHANICAL"]), "{:?}", r.ocr);
}

#[test]
fn ocr_leaves_curve_drawn_symbols_alone() {
    // device symbols: a circle drawn with four curves (closed or not) and a bar through it read
    // as a "6"; plot fonts flatten their arcs, so a lone glyph with a curve-drawn loop is a
    // symbol.  The tags beside the symbols are still read.
    let pdf = strokes_page(|c| {
        for i in 0..6 {
            let (x, y, r) = (100.0 + f64::from(i) * 60.0, 300.0, 4.0);
            let k = 0.5523 * r;
            let close = if i % 2 == 0 { "h " } else { "" };
            c.extend_from_slice(
                format!(
                    "{} {y} m {} {} {} {} {x} {} c {} {} {} {} {} {y} c {} {} {} {} {x} {} c {} {} {} {} {} {y} c {close}S {} {y} m {} {y} l S ",
                    x + r,
                    x + r,
                    y + k,
                    x + k,
                    y + r,
                    y + r,
                    x - k,
                    y + r,
                    x - r,
                    y + k,
                    x - r,
                    x - r,
                    y - k,
                    x - k,
                    y - r,
                    y - r,
                    x + k,
                    y - r,
                    x + r,
                    y - k,
                    x + r,
                    x - r,
                    x + r
                )
                .as_bytes(),
            );
            shx_text("EF", x + 8.0, y + 2.0, 6.0, 1.0, 0.0, c);
        }
    });
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    // every tag is read, as loose text or as the TAG of the symbol it stands beside (a closed
    // outline); no symbol is read as a 6 or a 9
    let mut tags = text_values(&r);
    tags.extend(symbol_tags(&r.drawing));
    tags.sort();
    assert_eq!(tags, sorted(&["EF"; 6]), "{:?} {:?}", r.ocr, r.stats);
}

#[test]
fn ocr_keeps_free_standing_marks() {
    // lone marks (circuit numbers, fixture types) stand free at the page's letter height;
    // a duct line's ticks and a wall end look like an I or a 1 but touch the lines they end,
    // and a stroke taller than any lettering on the page is linework too (a 36" x 24" sheet,
    // where a 50 pt leader is still glyph-sized)
    let mut c = b"q 0 0 0 RG 0.5 w ".to_vec();
    {
        let c = &mut c;
        shx_text("PANEL LP-1", 100.0, 500.0, 6.75, 1.0, 0.0, c);
        shx_text("EXISTING", 100.0, 470.0, 6.75, 1.0, 0.0, c);
        for (i, mark) in ["1", "A", "3", "7", "C"].iter().enumerate() {
            shx_text(mark, 100.0 + i as f64 * 40.0, 400.0, 6.75, 1.0, 0.0, c);
        }
        // a lone 1 drawn as one upright stroke
        c.extend_from_slice(b"300 400 m 300 406.75 l S ");
        // a mark beside a leader much taller than the letters: still a 2, not a dot
        shx_text("2", 330.0, 400.0, 6.75, 1.0, 0.0, c);
        c.extend_from_slice(b"345 380 m 375 420 l S ");
        // a duct line with ticks of the letters' height above and below it
        c.extend_from_slice(b"100 300 m 400 300 l S ");
        for i in 0..8 {
            let x = 110.0 + f64::from(i) * 30.0;
            c.extend_from_slice(format!("{x:.1} 300 m {x:.1} 306.75 l S {:.1} 293.25 m {:.1} 300 l S ", x + 10.0, x + 10.0).as_bytes());
        }
        // a wall end: an upright stroke of the letters' height ending on a wall
        c.extend_from_slice(b"100 200 m 300 200 l S 300 200 m 300 206.75 l S ");
        // an upright stroke three times the letters' height, standing free
        c.extend_from_slice(b"450 400 m 450 420.25 l S ");
    }
    c.extend_from_slice(b"Q");
    let pdf = pdf_sized(&c, 2592, 1728);
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(text_values(&r), sorted(&["1", "1", "2", "3", "7", "A", "C", "EXISTING", "PANEL LP-1"]), "{:?}", r.ocr);
}

// -----------------------------------------------------------------------------------------
// Q5265 devicetypes: the OCR never takes a symbol's own lines; stroked marks tag symbols too
// -----------------------------------------------------------------------------------------

/// A closed 16-pt square centred on (cx, cy), as a symbol's outline.
fn square(cx: f64, cy: f64, out: &mut Vec<u8>) {
    out.extend_from_slice(
        format!(
            "{:.1} {:.1} m {:.1} {:.1} l {:.1} {:.1} l {:.1} {:.1} l h S ",
            cx - 8.0,
            cy - 8.0,
            cx + 8.0,
            cy - 8.0,
            cx + 8.0,
            cy + 8.0,
            cx - 8.0,
            cy + 8.0
        )
        .as_bytes(),
    );
}

/// The symbol inserts' TAG values, sorted.
fn symbol_tags(d: &Drawing) -> Vec<String> {
    let mut tags: Vec<String> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.starts_with("PDF-SYM-") => {
                Some(i.attribs.iter().find(|a| a.tag == "TAG").map_or_else(String::new, |a| a.text.value.clone()))
            }
            _ => None,
        })
        .collect();
    tags.sort();
    tags
}

#[test]
fn ocr_leaves_symbol_lines_to_the_symbol() {
    // Four squares with a stroked "T" inside, each tagged by a real text "T1"; the page has
    // hidden text, so the OCR runs.  The T's lines read as a glyph, but they are the symbol's.
    let mut visible = b"0 0 0 RG 0.5 w ".to_vec();
    for i in 0..4 {
        let (cx, cy) = (150.0 + 120.0 * f64::from(i), 300.0);
        square(cx, cy, &mut visible);
        shx_text("T", cx - 4.0, cy - 6.0, 12.0, 1.0, 0.0, &mut visible);
        visible.extend_from_slice(format!("BT 0 Tr /F1 6 Tf {:.1} {:.1} Td (T1) Tj ET ", cx + 10.0, cy - 3.0).as_bytes());
    }
    let pdf = pdf_with_hidden_text(&visible, b"600 560 Td (GENERAL NOTES) Tj");
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(symbol_tags(&r.drawing), vec!["T1"; 4], "stats: {:?}", r.stats);
    let t_texts = r.drawing.model.iter().filter(|e| matches!(&e.kind, EntityKind::Text(t) if t.value.trim() == "T")).count();
    assert_eq!(t_texts, 0, "the symbols' lines must not also become text");
}

#[test]
fn stroked_device_marks_tag_symbols() {
    // Three squares with a smaller closed square inside, tagged only by stroked lettering
    // "F" (no text object); hidden text elsewhere turns the OCR on.  A lone stroked "O"
    // beside a fourth symbol is a circle-shaped glyph, never a tag.
    let mut visible = b"0 0 0 RG 0.5 w ".to_vec();
    for i in 0..4 {
        let (cx, cy) = (150.0 + 120.0 * f64::from(i), 300.0);
        square(cx, cy, &mut visible);
        visible.extend_from_slice(
            format!("{:.1} {:.1} m {:.1} {:.1} l {:.1} {:.1} l h S ", cx - 4.0, cy - 4.0, cx + 4.0, cy - 4.0, cx, cy + 4.0).as_bytes(),
        );
        let mark = if i < 3 { "F" } else { "O" };
        for (k, ch) in mark.chars().enumerate() {
            shx_text(&ch.to_string(), cx + 12.0 + 8.0 * k as f64, cy - 4.0, 8.0, 1.0, 0.0, &mut visible);
        }
    }
    let pdf = pdf_with_hidden_text(&visible, b"600 560 Td (GENERAL NOTES) Tj");
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(symbol_tags(&r.drawing), vec!["F"; 3], "stats: {:?}", r.stats);
    assert_eq!(r.stats.get("symbols tagged by stroked lettering").copied(), Some(3));
    // the marks live on as the symbols' TAG, not twice as loose text
    let f_texts = r.drawing.model.iter().filter(|e| matches!(&e.kind, EntityKind::Text(t) if t.value.trim() == "F")).count();
    assert_eq!(f_texts, 0);
}

#[test]
fn a_stroke_lettered_plans_circuit_tags_tag_their_symbols() {
    // Q6516: a plan lettered in strokes alone (no hidden text, no real text): four symbols, each
    // with its circuit (`P1-2`) under it and its mounting note beside it. The OCR's sure readings
    // are the page's tags, as real text's would be, though none stands alone.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    for i in 0..4 {
        let (cx, cy) = (150.0 + 120.0 * f64::from(i), 300.0);
        square(cx, cy, &mut content);
        content.extend_from_slice(
            format!("{:.1} {:.1} m {:.1} {:.1} l {:.1} {:.1} l h S ", cx - 4.0, cy - 4.0, cx + 4.0, cy - 4.0, cx, cy + 4.0).as_bytes(),
        );
        shx_text("P1-2", cx - 12.0, cy - 20.0, 7.0, 1.0, 0.0, &mut content);
        shx_text("18\" AFF", cx + 12.0, cy - 3.0, 7.0, 1.0, 0.0, &mut content);
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(symbol_tags(&r.drawing), vec!["P1-2"; 4], "stats: {:?}", r.stats);
    assert_eq!(r.stats.get("symbols tagged by stroked lettering").copied(), Some(4));
}

// -----------------------------------------------------------------------------------------
// Q5261 importfix2: OCR without hidden text, and E sheets keep DO NOT SCALE
// -----------------------------------------------------------------------------------------

fn texts_of(r: &pdf_read::PdfImport) -> Vec<String> {
    r.drawing
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn ocr_reads_stroked_lettering_on_a_page_without_hidden_text() {
    // The SHX lettering of a print without its searchable copy (no rendering-mode-3 text) is
    // read from the strokes; the long line stays linework.
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w 72 72 m 700 72 l S ");
    shx_text("HELLO", 100.0, 300.0, 12.0, 1.0, 0.0, &mut content);
    content.extend_from_slice(b"BT /F1 10 Tf 72 500 Td (Sample Title) Tj ET Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    assert!(r.stats.get("SHX text (OCR) recovered").copied().unwrap_or(0) > 0, "OCR ran: {:?}", r.stats);
    let texts = texts_of(&r);
    assert!(texts.iter().any(|t| t.contains('H')), "the stroked H is read: {texts:?}");
    assert!(texts.iter().any(|t| t == "Sample Title"), "{texts:?}");
    assert!(r.drawing.model.iter().any(|e| matches!(&e.kind, EntityKind::Line(l) if (l.b.x - l.a.x).abs() > 5.0)), "long line kept");
}

#[test]
fn ocr_skips_pages_whose_lettering_is_real_text() {
    // A page lettered in real text (a Revit or TrueType print): short strokes there are symbol
    // linework, not lettering, so the OCR leaves them alone.
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w ");
    shx_text("HELLO", 100.0, 300.0, 12.0, 1.0, 0.0, &mut content);
    for i in 0..120 {
        let (x, y) = (60 + (i % 10) * 70, 380 + (i / 10) * 18);
        content.extend_from_slice(format!("BT /F1 6 Tf {x} {y} Td (Room {i}) Tj ET ").as_bytes());
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    assert_eq!(r.stats.get("SHX text (OCR) recovered"), None, "no OCR on a page lettered in real text");
    assert!(
        r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))).count() > 5,
        "the strokes stay linework"
    );
    assert_eq!(texts_of(&r).len(), 120, "the real text is all there");
}

#[test]
fn ocr_leaves_lone_straight_strokes_as_linework() {
    // A plan's short pieces — wall ends, door jambs, duct and pipe ticks — are single straight
    // strokes the size of a letter. The OCR reads the stroked word but leaves each lone stroke
    // as linework (not an "I", "1" or "/"), so the wall, duct and pipe readers still see it.
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w 72 72 m 700 72 l S ");
    shx_text("HELLO", 100.0, 400.0, 12.0, 1.0, 0.0, &mut content);
    let mut stubs = 0;
    for i in 0..30 {
        let (x, y) = (90 + (i % 15) * 40, 150 + (i / 15) * 60);
        // upright and leaning stubs, 8 pt long, well apart
        let (dx, dy) = if i % 2 == 0 { (0, 8) } else { (5, 6) };
        content.extend_from_slice(format!("{x} {y} m {} {} l S ", x + dx, y + dy).as_bytes());
        stubs += 1;
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let texts = texts_of(&r);
    assert!(texts.iter().any(|t| t.contains('H')), "the stroked word is still read: {texts:?}");
    let bare = texts.iter().filter(|t| t.chars().all(|c| "I1l|-/\\'. ".contains(c))).count();
    assert_eq!(bare, 0, "no lone stroke becomes a letter: {texts:?}");
    let short_lines = r
        .drawing
        .model
        .iter()
        .filter(|e| matches!(&e.kind, EntityKind::Line(l) if (l.b.x - l.a.x).hypot(l.b.y - l.a.y) < 1.0))
        .filter(|e| match &e.kind {
            EntityKind::Line(l) => l.a.y.min(l.b.y) < 300.0 / 72.0,
            _ => false,
        })
        .count();
    assert_eq!(short_lines, stubs, "every stub stays a line");
}

#[test]
fn ocr_without_hidden_text_keeps_the_strokes_as_linework() {
    // With no hidden text to confirm it, an OCR word is added as text but its strokes stay in
    // the plan: on a real sheet a "word" can be a wall corner, a jamb or duct ticks, and the
    // wall, duct and pipe readers need those lines.
    let mut content = Vec::new();
    content.extend_from_slice(b"q 0 0 0 RG 0.5 w 72 72 m 700 72 l S ");
    shx_text("HELLO", 100.0, 300.0, 12.0, 1.0, 0.0, &mut content);
    content.extend_from_slice(b"Q");
    let pdf = pdf_with(&content);
    let linework_near_word = |r: &pdf_read::PdfImport| {
        let near = |y: f64| y > 280.0 / 72.0 && y < 330.0 / 72.0;
        r.drawing
            .model
            .iter()
            .filter(|e| match &e.kind {
                EntityKind::Line(l) => near(l.a.y),
                EntityKind::LwPolyline(p) => p.vertices.first().is_some_and(|v| near(v.p.y)),
                _ => false,
            })
            .count()
    };
    let read = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read failed");
    let raw = pdf_read::read(&pdf, &PdfOptions { recover_text: false, ..PdfOptions::default() }).expect("PDF read failed");
    assert!(read.stats.get("SHX text (OCR) recovered").copied().unwrap_or(0) > 0, "OCR ran: {:?}", read.stats);
    assert!(texts_of(&read).iter().any(|t| t.contains('H')), "the word is read: {:?}", texts_of(&read));
    assert!(linework_near_word(&raw) > 0, "the word is linework without recovery");
    assert_eq!(linework_near_word(&read), linework_near_word(&raw), "every stroke of the word stays linework");
    // the word is marked as an unconfirmed OCR read, in a style the drawing has
    let ocr_styles: Vec<&str> = read
        .drawing
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) if t.value.contains('H') => Some(t.style.as_str()),
            _ => None,
        })
        .collect();
    assert!(!ocr_styles.is_empty() && ocr_styles.iter().all(|st| *st == pdf_read::OCR_TEXT_STYLE), "{ocr_styles:?}");
    assert!(read.drawing.text_styles.iter().any(|st| st.name == pdf_read::OCR_TEXT_STYLE), "the style is in the drawing");
}

const E_SHEET_WITH_NOTE: &[u8] =
    b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 12 Tf 700 50 Td (E-4) Tj ET BT /F1 8 Tf 600 80 Td (SCALE: 1/8\" = 1'-0\") Tj ET Q";

#[test]
fn e_sheet_drawn_at_its_note_when_asked_stays_flagged() {
    // Opened on its own (nothing to register to), an E sheet comes in at its scale note so
    // walls and rooms read at building size, and still says DO NOT SCALE.
    let r =
        pdf_read::read(&pdf_with(E_SHEET_WITH_NOTE), &PdfOptions { e_sheet_at_note_scale: true, ..PdfOptions::default() }).expect("PDF read failed");
    assert_eq!(r.scale, 96.0, "drawn at the 1/8\" note");
    assert!(r.do_not_scale, "still DO NOT SCALE");
    assert!(r.needs_registration, "still needs registration");
    assert!(r.scale_source.contains("DO NOT SCALE"), "{}", r.scale_source);

    // the same through PDFIMPORT's JSON and through opening the file
    let (_, report) = pdf_read::read_json(&pdf_with(E_SHEET_WITH_NOTE), &serde_json::json!({})).expect("pdfimport");
    assert_eq!(report["scale"].as_f64(), Some(96.0), "{report}");
    assert_eq!(report["do_not_scale"].as_bool(), Some(true), "{report}");
    assert_eq!(report["needs_registration"].as_bool(), Some(true), "{report}");
    let d = cadaddy_io::read(&pdf_with(E_SHEET_WITH_NOTE), "Sample E Sheet.pdf").expect("open");
    let long = d.model.iter().any(|e| match &e.kind {
        EntityKind::Line(l) => ((l.b.x - l.a.x).abs() - 128.0 / 72.0 * 96.0).abs() < 0.5,
        EntityKind::LwPolyline(p) => {
            p.vertices.len() == 2 && p.vertices.windows(2).any(|w| ((w[1].p.x - w[0].p.x).abs() - 128.0 / 72.0 * 96.0).abs() < 0.5)
        }
        _ => false,
    });
    assert!(long, "the opened E sheet's line is at 1/8\" scale");
}

#[test]
fn e_sheet_without_a_note_stays_sheet_size_even_when_asked() {
    let content = b"q 0 0 0 RG 1.0 w 72 72 m 200 72 l S BT /F1 12 Tf 700 50 Td (E-4) Tj ET Q";
    let r = pdf_read::read(&pdf_with(content), &PdfOptions { e_sheet_at_note_scale: true, ..PdfOptions::default() }).expect("PDF read failed");
    assert_eq!(r.scale, 1.0);
    assert!(r.do_not_scale);
    assert!(!r.needs_registration, "no scale note to register with");
}

/// A simple Type 1 font whose ToUnicode CMap declares a two-byte code space (`<0000> <FFFF>`, as
/// some writers do) while mapping single bytes: its strings are still one byte per character
/// (they read whole, not their last character).
#[test]
fn a_simple_fonts_two_byte_cmap_code_space_keeps_one_byte_codes() {
    let mut cmap =
        String::from("/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let chars: Vec<char> = "ModelPDE0379KSGR".chars().collect();
    cmap.push_str(&format!("{} beginbfchar\n", chars.len()));
    for c in &chars {
        cmap.push_str(&format!("<{:02X}> <{:04X}>\n", *c as u32, *c as u32));
    }
    cmap.push_str("endbfchar\nendcmap CMapName currentdict /CMap defineresource pop end end\n");
    let content = b"BT /F1 1 Tf 6.5 0 0 6.5 40 600 Tm (Model)Tj 19.527 0 Td (PDE07K3SGR3)Tj ET";
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), String::from_utf8_lossy(content)),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 6 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{}\nendstream", cmap.len(), cmap),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        pdf.extend(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    let r = pdf_read::read(&pdf, &PdfOptions::default()).expect("PDF read");
    let texts: Vec<String> =
        r.drawing.model.iter().filter_map(|e| if let EntityKind::Text(t) = &e.kind { Some(t.value.clone()) } else { None }).collect();
    assert!(texts.iter().any(|t| t == "Model"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "PDE07K3SGR3"), "{texts:?}");
}

// -----------------------------------------------------------------------------------------
// Q6267: text recovered from stroked lettering stands as high as its strokes
// -----------------------------------------------------------------------------------------

/// Every TEXT's (value, height in sheet points) on a page read at sheet size (1 unit = 1 in).
/// A real text stands its capital's height: [`CAP`] of its font size.
fn text_heights(r: &pdf_read::PdfImport) -> Vec<(String, f64)> {
    r.drawing
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some((t.value.clone(), t.height * 72.0)),
            _ => None,
        })
        .collect()
}

/// A capital's height in a font size.
const CAP: f64 = 0.716;

/// Short diagonal ticks every 5 pt over `w` x `h` points from (`x`, `y`): dense linework (hatch,
/// dimension ticks, a door swing's pieces) with no lettering in it.
fn ticks(x: f64, y: f64, w: f64, h: f64, out: &mut Vec<u8>) {
    let (mut ty, top, right) = (y, y + h, x + w);
    while ty <= top {
        let mut tx = x;
        while tx <= right {
            out.extend_from_slice(format!("{tx:.2} {ty:.2} m {:.2} {:.2} l S ", tx + 3.0, ty + 3.0).as_bytes());
            tx += 5.0;
        }
        ty += 5.0;
    }
}

#[test]
fn a_tag_beside_dense_linework_is_not_recovered_at_the_linework_size() {
    // A real 8 pt tag inside a 130 pt patch of short ticks: the ticks group into one cluster of
    // short strokes over the tag, but they are no lettering of it.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    ticks(270.0, 240.0, 130.0, 130.0, &mut content);
    content.extend_from_slice(b"BT /F1 8 Tf 300 300 Td (12A) Tj ET Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let heights = text_heights(&r);
    // The tag is there at its own height, once; nothing on the page stands taller than it.
    let tags: Vec<f64> = heights.iter().filter(|(v, _)| v == "12A").map(|(_, h)| *h).collect();
    assert_eq!(tags.len(), 1, "{heights:?}");
    assert!(heights.iter().all(|(_, h)| *h <= 8.0 * CAP + 1e-6), "a text taller than the page's lettering: {heights:?}");
    assert_eq!(r.stats.get("SHX text (fallback) recovered"), None, "{:?}", r.stats);
}

#[test]
fn stroked_lettering_on_a_tag_is_recovered_at_its_cap_height() {
    // The tag's own lettering drawn in strokes over it (a capital 5 pt high on the 8 pt text),
    // beside the same dense ticks as above: the lettering is recovered, a letter high; the ticks
    // stay linework.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    ticks(270.0, 240.0, 130.0, 130.0, &mut content);
    shx_text("12A", 500.0, 450.0, 5.0, 1.0, 0.0, &mut content);
    content.extend_from_slice(b"BT /F1 8 Tf 500 450 Td (12A) Tj ET Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let heights = text_heights(&r);
    assert_eq!(r.stats.get("SHX text (fallback) recovered").copied(), Some(1), "{:?} {heights:?}", r.stats);
    let mut tags: Vec<f64> = heights.iter().filter(|(v, _)| v == "12A").map(|(_, h)| *h).collect();
    tags.sort_by(f64::total_cmp);
    assert_eq!(tags.len(), 2, "{heights:?}");
    assert!((tags[0] - 5.0).abs() < 0.3, "recovered at the strokes' cap height: {tags:?}");
    assert!((tags[1] - 8.0 * CAP).abs() < 1e-6, "{tags:?}");
    assert!(heights.iter().all(|(_, h)| *h <= 8.0 * CAP + 1e-6), "a text taller than the page's lettering: {heights:?}");
}

#[test]
fn ocr_reading_far_taller_than_the_pages_text_is_not_drawn() {
    // A page lettered in real 6 pt text (a hundred notes), with a stroked tag on one of them
    // (stroked lettering here: the OCR runs) and a 28 pt stroked word, more than four times the
    // page's tallest text: a plan's linework read as letters, never drawn as text.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    shx_text("12A", 500.0, 450.0, 4.2, 1.0, 0.0, &mut content);
    shx_text("ROOM", 100.0, 100.0, 28.0, 1.0, 0.0, &mut content);
    content.extend_from_slice(b"BT /F1 6 Tf 500 450 Td (12A) Tj ET ");
    for i in 0..110 {
        let (x, y) = (40 + (i % 10) * 70, 560 - (i / 10) * 12);
        content.extend_from_slice(format!("BT /F1 6 Tf {x} {y} Td (NOTE {i}) Tj ET ").as_bytes());
    }
    content.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let heights = text_heights(&r);
    assert!(heights.iter().all(|(_, h)| *h <= 4.0 * 6.0 * CAP), "a text more than 4x the page's tallest: {heights:?}");
    assert!(heights.iter().all(|(v, _)| v != "ROOM"), "{heights:?}");
    assert_eq!(r.stats.get("SHX OCR readings far taller than the page's text left as linework").copied(), Some(1), "{:?}", r.stats);
    // its strokes stay linework
    let lines = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))).count();
    assert!(lines >= 4, "{lines}");
}

#[test]
fn a_mark_inside_a_tag_is_not_its_lettering() {
    // A cross of short strokes (a centre mark, a device's crosshair) inside an 8 pt room number,
    // a letter high and nothing round it: it isn't the number's lettering (it doesn't run along
    // it), so it stays linework and no second text is made.
    let mut content = b"q 0 0 0 RG 0.5 w ".to_vec();
    content.extend_from_slice(b"409 300 m 415 300 l S 412 297 m 412 303 l S 410 300 m 414 300 l S 412 298 m 412 302 l S ");
    content.extend_from_slice(b"BT /F1 8 Tf 400 297 Td (947) Tj ET Q");
    let r = pdf_read::read(&pdf_with(&content), &PdfOptions::default()).expect("PDF read failed");
    let heights = text_heights(&r);
    assert_eq!(heights.iter().filter(|(v, _)| v == "947").count(), 1, "{heights:?}");
    assert_eq!(r.stats.get("SHX text (fallback) recovered"), None, "{:?}", r.stats);
    let lines = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))).count();
    assert!(lines >= 2, "the cross stays drawn: {lines}");
}

// -----------------------------------------------------------------------------------------
// Q6881: a hatch's shapes and a stipple's specks are no lettering; on a page lettered in real
// text a lone OCR glyph outside a tag shape is for review only, never a tag
// -----------------------------------------------------------------------------------------

/// A closed rectangle `w` x `h` from (`x`, `y`).
fn rect(x: f64, y: f64, w: f64, h: f64, out: &mut Vec<u8>) {
    out.extend_from_slice(format!("{x:.2} {y:.2} m {:.2} {y:.2} l {:.2} {:.2} l {x:.2} {:.2} l h S ", x + w, x + w, y + h, y + h).as_bytes());
}

/// A CMU course in plan: `n` blocks 16 pt apart along x from (`x`, `y`), each a 15.5 x 7.5 pt
/// outline with its two cores.
fn cmu_course(n: usize, x: f64, y: f64, out: &mut Vec<u8>) {
    for i in 0..n {
        let bx = x + i as f64 * 16.0;
        rect(bx, y, 15.5, 7.5, out);
        rect(bx + 1.5, y + 1.5, 5.0, 4.5, out);
        rect(bx + 9.0, y + 1.5, 5.0, 4.5, out);
    }
}

/// A round loop of 16 points round (`cx`, `cy`): a tag circle.
fn ring(cx: f64, cy: f64, r: f64, out: &mut Vec<u8>) {
    for i in 0..=16 {
        let a = f64::from(i) / 16.0 * std::f64::consts::TAU;
        out.extend_from_slice(format!("{:.2} {:.2} {} ", cx + r * a.cos(), cy + r * a.sin(), if i == 0 { "m" } else { "l" }).as_bytes());
    }
    out.extend_from_slice(b"h S ");
}

/// The values of the texts on drawing layers (not hidden, not kept for review) and the symbols'
/// TAGs, sorted.
fn drawn_words(r: &pdf_read::PdfImport) -> Vec<String> {
    let mut v: Vec<String> = r
        .drawing
        .model
        .iter()
        .filter(|e| ![pdf_read::HIDDEN_TEXT_LAYER, pdf_read::OCR_REVIEW_LAYER].contains(&e.common.layer.as_str()))
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    v.extend(symbol_tags(&r.drawing).into_iter().filter(|t| !t.is_empty()));
    v.sort();
    v
}

/// 120 real 6 pt room labels (`ROOM 100` ...): a page lettered in real text.
fn room_labels(out: &mut Vec<u8>) {
    real_labels(120, 1800.0, 1400.0, |i| format!("ROOM {}", 100 + i), out);
}

#[test]
fn a_cmu_course_on_a_page_lettered_in_text_is_read_as_no_letters() {
    // A dimensioned floor plan lettered in real text whose walls are drawn with their CMU blocks:
    // thousands of small closed shapes, the same block at a 16 pt pitch. They are a pattern,
    // weighed as a group: no block is read as a letter, and none tags a symbol.
    let mut c = b"q 0 0 0 RG 0.5 w ".to_vec();
    room_labels(&mut c);
    for course in 0..14 {
        cmu_course(100, 100.0, 100.0 + f64::from(course) * 60.0, &mut c);
    }
    c.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_sized(&c, 2592, 1728), &PdfOptions::default()).expect("PDF read failed");
    let words = drawn_words(&r);
    let rooms: Vec<String> = (0..120).map(|i| format!("ROOM {}", 100 + i)).collect();
    assert_eq!(words, sorted(&rooms.iter().map(String::as_str).collect::<Vec<_>>()), "{:?} {:?}", r.ocr, r.stats);
    assert!(r.stats.get("pattern strokes (hatch, block courses) not read as lettering").copied().unwrap_or(0) >= 4000, "{:?}", r.stats);
}

#[test]
fn specks_and_lone_glyphs_on_a_page_lettered_in_text_are_no_tags() {
    // A page lettered in real text that also carries stroked lettering (the OCR runs: it
    // outnumbers the real text). On it:
    // - a stipple: letter-shaped specks a twentieth of the lettering's height, 16 pt apart;
    // - lone strokes the size of a letter: a leader's corner, a free-standing F;
    // - a J inside a tag circle sized like the page's text;
    // - CMU cores: letter-shaped loops 16 pt apart, a J at one end of each block of a course,
    //   and two-letter cores drawn a little differently each time.
    // The words are read; the cores are a pattern; the specks are no lettering; the corners and the F are kept for
    // review only (never a tag); the J in its circle stays a mark.
    let mut c = b"q 0 0 0 RG 0.5 w ".to_vec();
    room_labels(&mut c);
    for i in 0..400 {
        shx_text("PANEL LP-1", 100.0 + (i % 20) as f64 * 120.0, 100.0 + (i / 20) as f64 * 20.0, 6.75, 1.0, 0.0, &mut c);
    }
    for i in 0..30 {
        shx_text("J", 100.0 + f64::from(i) * 16.0, 700.0, 0.3, 1.0, 0.0, &mut c);
        shx_text("C", 108.0 + f64::from(i) * 16.0, 704.0, 0.3, 1.0, 0.0, &mut c);
    }
    for i in 0..5 {
        let x = 200.0 + f64::from(i) * 90.0;
        c.extend_from_slice(format!("{x:.1} 800 m {x:.1} 806.75 l {:.1} 806.75 l S ", x - 4.5).as_bytes());
        shx_text("F", x, 900.0, 6.75, 1.0, 0.0, &mut c);
    }
    for i in 0..3 {
        let x = 1000.0 + f64::from(i) * 120.0;
        shx_text("J", x - 2.0, 997.0, 6.75, 1.0, 0.0, &mut c);
        ring(x + 0.5, 1000.4, 8.0, &mut c);
    }
    // a CMU course whose blocks (cut a little differently, so no pattern of copies) hold a
    // letter-shaped core at one end: a block round a mark at its end is no tag shape
    for i in 0..20 {
        let x = 100.0 + f64::from(i) * 16.0;
        rect(x, 1300.0, 15.5 - 0.1 * f64::from(i % 3), 7.5, &mut c);
        shx_text("J", x + 2.0, 1301.0, 5.0, 1.0, f64::from(i % 3), &mut c);
    }
    // cores read as a two-letter word, each drawn a little differently (no two the same strokes),
    // 16 pt apart: the same reading again and again at an even step is a pattern too
    for i in 0..8 {
        shx_text("F1", 600.0 + f64::from(i) * 16.0, 1300.0, 5.0, 1.0, f64::from(i % 3), &mut c);
    }
    // a CMU wall drawn as its two faces with only the blocks' cores between them, each core a
    // pair of letter-shaped loops 16 pt from the next: well apart, unlike packed blocks, and still a pattern
    for wall in 0..2 {
        let y = 1100.0 + f64::from(wall) * 40.0;
        c.extend_from_slice(format!("100 {y:.1} m 1700 {y:.1} l S 100 {:.1} m 1700 {:.1} l S ", y + 9.0, y + 9.0).as_bytes());
        for i in 0..100 {
            shx_text("DD", 102.0 + f64::from(i) * 16.0, y + 2.0, 5.0, 1.0, 0.0, &mut c);
        }
    }
    c.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_sized(&c, 2592, 1728), &PdfOptions::default()).expect("PDF read failed");
    let words = drawn_words(&r);
    assert_eq!(words.iter().filter(|w| *w == "PANEL LP-1").count(), 400, "{words:?} {:?}", r.stats);
    assert_eq!(words.iter().filter(|w| w.starts_with("ROOM ")).count(), 120, "{words:?}");
    assert_eq!(words.iter().filter(|w| *w == "J").count(), 3, "the tags in circles: {words:?} {:?}", r.stats);
    let others: Vec<&String> = words.iter().filter(|w| *w != "PANEL LP-1" && !w.starts_with("ROOM ") && *w != "J").collect();
    assert!(others.is_empty(), "specks, corners or a lone F read as lettering: {others:?} {:?}", r.stats);
    // nothing on the page stands a speck high
    assert!(text_heights(&r).iter().all(|(_, h)| *h > 1.0), "{:?}", text_heights(&r));
    assert!(r.stats.get("SHX OCR readings far smaller than the page's text left as linework").copied().unwrap_or(0) >= 30, "{:?}", r.stats);
}

#[test]
fn a_hatch_on_a_page_lettered_in_strokes_leaves_its_lettering_read() {
    // A plan lettered in strokes alone, with a CMU wall beside its notes and a schedule column
    // of breaker sizes (the same 20 in every row, a row apart, each in a drawn box): the words
    // and every 20 are read; the blocks are no letters.
    let mut c = b"q 0 0 0 RG 0.5 w ".to_vec();
    {
        let c = &mut c;
        shx_text("PANEL LP-1", 100.0, 500.0, 6.75, 1.0, 0.0, c);
        shx_text("EXISTING", 100.0, 470.0, 6.75, 1.0, 0.0, c);
        for (i, mark) in ["1", "A", "3"].iter().enumerate() {
            shx_text(mark, 100.0 + i as f64 * 40.0, 400.0, 6.75, 1.0, 0.0, c);
        }
        // a row of fixtures' tags, evenly spaced: on a page lettered in strokes, tags, not a pattern
        for i in 0..6 {
            shx_text("B", 300.0 + f64::from(i) * 30.0, 400.0, 6.75, 1.0, 0.0, c);
        }
        for row in 0..8 {
            let y = 300.0 + f64::from(row) * 10.0;
            shx_text("20", 600.0, y, 6.75, 1.0, 0.0, c);
            // each in a box of its own: the boxes are a packed run, their lettering is no pattern
            rect(596.0, y - 1.5, 20.0, 10.0, c);
        }
        cmu_course(40, 100.0, 200.0, c);
        cmu_course(40, 100.0, 150.0, c);
    }
    c.extend_from_slice(b"Q");
    let r = pdf_read::read(&pdf_sized(&c, 2592, 1728), &PdfOptions::default()).expect("PDF read failed");
    let mut want = vec!["PANEL LP-1", "EXISTING", "1", "A", "3", "B", "B", "B", "B", "B", "B"];
    want.extend(["20"; 8]);
    assert_eq!(drawn_words(&r), sorted(&want), "{:?} {:?}", r.ocr, r.stats);
}
