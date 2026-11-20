//! Q6772: every storey is roofed. A lower storey's floor past the storeys above it (a mezzanine,
//! an upper floor over part of it) gets a low roof at the floor of the storey above, and a roof
//! level with no roof plan of its own roofs every building on the plan under it, pitched as its
//! sheet notes (a gable with its eaves past the walls). Each such roof is derived, never drawn.
//! Made-up buildings only.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::bspec::made_level;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Entity, EntityKind};
use cadaddy_geom::Bounds2;
use serde_json::json;

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// A box of 6" walls `w` × `h` inches with its lower-left outside corner at `at`.
fn walls(s: &mut Session, at: [f64; 2], w: f64, h: f64) {
    layer(s, "A-WALL");
    rect(s, at, [at[0] + w, at[1] + h]);
    rect(s, [at[0] + 6.0, at[1] + 6.0], [at[0] + w - 6.0, at[1] + h - 6.0]);
}

fn made<'a>(s: &'a Session, part: &str, level: &str) -> Vec<&'a Entity> {
    s.doc().unwrap().model.iter().filter(|e| made_as(e).as_deref() == Some(part) && made_level(e).as_deref() == Some(level)).map(|e| &**e).collect()
}

fn bounds(s: &Session, es: &[&Entity]) -> Bounds2 {
    let d = s.doc().unwrap();
    es.iter().fold(Bounds2::EMPTY, |b, e| b.union(&cadaddy_engine::doc::entity_bounds(d, e, 0)))
}

fn z_range(es: &[&Entity]) -> (f64, f64) {
    let mut z = (f64::INFINITY, f64::NEG_INFINITY);
    for e in es {
        if let EntityKind::Mesh(m) = &e.kind {
            for v in &m.vertices {
                z = (z.0.min(v.z), z.1.max(v.z));
            }
        }
    }
    z
}

/// The xdata values of an object.
fn tags(e: &Entity) -> Vec<String> {
    e.common.xdata.iter().map(|t| t.value.clone()).collect()
}

/// The model takeoff's roof area, sq ft.
fn roof_area(s: &mut Session) -> f64 {
    let t = s.execute("bim.bom", &json!({})).unwrap();
    t["lines"].as_array().unwrap().iter().filter(|l| l["category"] == "roofs" && l["item"] == "Roof area").filter_map(|l| l["net"].as_f64()).sum()
}

#[test]
fn the_floor_past_the_storey_above_gets_a_low_roof_at_that_storeys_floor() {
    // Level 1 is 40' x 30'; Level 2 is 20' x 30' over its west half (the plans' corners stack);
    // the roof plan's sheet draws no roof, so the roof is Level 2's plate. Level 1's east half
    // has no storey and no roof over it.
    let mut s = Session::new();
    walls(&mut s, [100.0, 100.0], 480.0, 360.0);
    walls(&mut s, [1500.0, 100.0], 240.0, 360.0);
    layer(&mut s, "A-ANNO");
    rect(&mut s, [2810.0, 10.0], [3990.0, 890.0]);
    let region = |x: f64| json!([x, 0, x + 1200.0, 900]);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "version": 1, "units_per_foot": 12, "stack": true,
            "levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": region(0.0)},
                {"name": "Level 2", "elevation_ft": 12, "height_ft": 12, "ceiling_ft": 9, "region": region(1400.0)},
                {"name": "Roof", "elevation_ft": 24, "height_ft": 4, "ceiling_ft": 4, "region": region(2800.0)}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(r["roofs"], json!(2), "{r}");
    let notes = r["notes"].to_string();
    assert!(notes.contains("Level 2: Low Roof 1 over Level 1's floor past Level 2"), "{notes}");
    // The low roof: over Level 1's east half as stacked, its top at Level 2's floor.
    let low = made(&s, "roof", "Level 2");
    assert_eq!(low.len(), 1, "{r}");
    let b = bounds(&s, &low);
    assert!((b.min.x - 340.0).abs() <= 6.0 && (b.max.x - 580.0).abs() <= 6.0, "{b:?}");
    assert!((b.min.y - 100.0).abs() <= 6.0 && (b.max.y - 460.0).abs() <= 6.0, "{b:?}");
    assert!((z_range(&low).1 - 144.0).abs() < 1e-6, "{:?}", z_range(&low));
    // Derived from the plates, with its basis; the main roof stays over Level 2.
    let t = tags(low[0]);
    assert!(t.iter().any(|v| v == "status:derived"), "{t:?}");
    assert!(t.iter().any(|v| v.starts_with("basis:A-ROOF-OVER-EVERY-STOREY")), "{t:?}");
    let main = bounds(&s, &made(&s, "roof", "Roof"));
    assert!((main.min.x - 100.0).abs() <= 6.0 && (main.max.x - 340.0).abs() <= 6.0, "{main:?}");
    // The takeoff: both roofs, the whole of Level 1 roofed once.
    let area = roof_area(&mut s);
    assert!((area - 1200.0).abs() <= 30.0, "roof area {area}");
}

#[test]
fn a_storey_the_floor_above_covers_gets_no_low_roof() {
    // Two equal storeys: nothing is past the storey above, so the roof plan's roof is all.
    let mut s = Session::new();
    walls(&mut s, [100.0, 100.0], 480.0, 360.0);
    walls(&mut s, [1500.0, 100.0], 480.0, 360.0);
    let region = |x: f64| json!([x, 0, x + 1200.0, 900]);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "version": 1, "units_per_foot": 12, "stack": true,
            "levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": region(0.0)},
                {"name": "Level 2", "elevation_ft": 12, "height_ft": 12, "ceiling_ft": 9, "region": region(1400.0)},
                {"name": "Roof", "elevation_ft": 24, "height_ft": 4, "ceiling_ft": 4, "region": region(2800.0)}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(r["roofs"], json!(1), "{r}");
    assert!(made(&s, "roof", "Level 2").is_empty(), "{r}");
    assert!(!r["notes"].to_string().contains("Low Roof"), "{r}");
}

#[test]
fn a_roof_level_with_no_plan_of_its_own_roofs_each_building_as_a_gable_its_sheet_notes() {
    // One storey, two 20' x 30' buildings on its plan; the roof level borrows the floor plan's
    // region (its roof plan shares the sheet), whose roof plan notes a 2/12 slope.
    let mut s = Session::new();
    walls(&mut s, [100.0, 100.0], 240.0, 360.0);
    walls(&mut s, [700.0, 100.0], 240.0, 360.0);
    layer(&mut s, "A-ANNO");
    s.execute("text", &json!({"at": [500.0, 700.0], "text": "2 / 12 SLOPE", "height": 6})).unwrap();
    s.execute("text", &json!({"at": [500.0, 760.0], "text": "1:12 RAMP", "height": 6})).unwrap();
    let region = json!([0, 0, 1200, 900]);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "version": 1, "units_per_foot": 12, "stack": true,
            "levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": region},
                {"name": "Roof", "elevation_ft": 10, "height_ft": 4, "ceiling_ft": 4, "region": region}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    // Two gables: a roof each way off each building's ridge.
    assert_eq!(r["roofs"], json!(4), "{r}");
    let notes = r["notes"].to_string();
    assert!(notes.contains("a gable at the 2.00:12 the sheet notes (2 / 12 SLOPE), overhanging 1 ft"), "{notes}");
    let roofs = made(&s, "roof", "Roof");
    assert_eq!(roofs.len(), 4, "{r}");
    // Each building's roof 1' past its walls all round (to a cell of the plate's grid, 6").
    let d = s.doc().unwrap();
    let mut boxes: Vec<Bounds2> = roofs.iter().map(|e| cadaddy_engine::doc::entity_bounds(d, e, 0)).collect();
    boxes.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    let west = boxes.iter().take(2).fold(Bounds2::EMPTY, |a, b| a.union(b));
    let east = boxes.iter().skip(2).fold(Bounds2::EMPTY, |a, b| a.union(b));
    for (b, x0) in [(west, 100.0), (east, 700.0)] {
        assert!((b.min.x - (x0 - 12.0)).abs() <= 6.5 && (b.max.x - (x0 + 252.0)).abs() <= 6.5, "{b:?}");
        assert!((b.min.y - 88.0).abs() <= 1.0 && (b.max.y - 472.0).abs() <= 1.0, "{b:?}");
    }
    // The ridge along each building's long way, 11' (half its 22' width) of 2/12 over the eaves.
    let (lo, hi) = z_range(&roofs);
    assert!((hi - (120.0 + 22.0)).abs() <= 1.0, "ridge at {hi}");
    // Both sides of a gable meet at one ridge.
    let d = s.doc().unwrap();
    let mut tops: Vec<(f64, f64)> = roofs.iter().map(|e| (cadaddy_engine::doc::entity_bounds(d, e, 0).min.x, z_range(&[*e]).1)).collect();
    tops.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!((tops[0].1 - tops[1].1).abs() < 1e-6 && (tops[2].1 - tops[3].1).abs() < 1e-6, "{tops:?}");
    assert!(lo < 120.0, "eaves {lo}");
    for e in &roofs {
        assert!(tags(e).iter().any(|v| v == "status:derived"), "{:?}", tags(e));
    }
    // The takeoff measures each roof's plan area: 22' x 32' a building, a derived line.
    let t = s.execute("bim.bom", &json!({})).unwrap();
    let made: Vec<&str> =
        t["lines"].as_array().unwrap().iter().filter(|l| l["item"] == "Roof area").map(|l| l["made"].as_str().unwrap_or("")).collect();
    assert_eq!(made, ["derived"], "{t}");
    let area = roof_area(&mut s);
    assert!((area - 2.0 * 22.0 * 32.0).abs() <= 20.0, "roof area {area}");
}
