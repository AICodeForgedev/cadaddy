//! A framed floor ends at its storey's exterior walls (Q6845): a made-up two-storey wood-frame
//! building whose plan does not fill its extents (an L; a body with an entry projection whose
//! storefront has no wall drawn across it). Level 2's floor element, its subfloor panels and the
//! underlayment over them lie inside the exterior walls' outside faces; a panel the outline cuts
//! is the part of its sheet inside it (before: the floor was the level's extents and every panel
//! a whole 4x8 sheet, up to 4' past the facade).

use cadaddy_engine::Session;
use cadaddy_geom::Vec2;
use serde_json::json;

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

/// 7 1/4" exterior walls, inches.
const T: f64 = 7.25;
const FRAMED_NOTE: &str = "3/4\" GYPSUM CONCRETE ON 3/4\" SHEATHING ON 11 7/8\" I-JOISTS";

/// A closed pline through `pts` (inches), offset by `ox`.
fn pline(s: &mut Session, ox: f64, pts: &[[f64; 2]], closed: bool) {
    let v: Vec<[f64; 2]> = pts.iter().map(|p| [p[0] + ox, p[1]]).collect();
    s.execute("pline", &json!({"vertices": v, "closed": closed})).unwrap();
}

/// Two storeys of the plan `faces` (each storey's walls as face lines: outside then inside, as
/// plines through feet), its framed floor notes, built and its framing laid out.
fn build(faces: &[(Vec<[f64; 2]>, bool)]) -> Session {
    build_with(faces, None)
}

/// [`build`] with `stair` (a building spec stair) on the lower storey when given.
fn build_with(faces: &[(Vec<[f64; 2]>, bool)], stair: Option<serde_json::Value>) -> Session {
    build_spec(faces, stair, None)
}

/// [`build_with`], with the spec's `circulation` (each level's drawn stairs and hoistways) when
/// given.
fn build_spec(faces: &[(Vec<[f64; 2]>, bool)], stair: Option<serde_json::Value>, circulation: Option<serde_json::Value>) -> Session {
    let mut s = Session::new();
    let mut levels = Vec::new();
    for i in 0..2 {
        let ox = f64::from(i) * 3000.0;
        layer(&mut s, "A-WALL");
        for (pts, closed) in faces {
            let inches: Vec<[f64; 2]> = pts.iter().map(|p| [p[0] * 12.0, p[1] * 12.0]).collect();
            pline(&mut s, ox, &inches, *closed);
        }
        layer(&mut s, "A-ANNO");
        s.execute("text", &json!({"at": [ox, -120.0], "text": FRAMED_NOTE, "height": 6.0})).unwrap();
        levels.push(json!({"name": format!("{}", i + 1), "elevation_ft": f64::from(i) * 10.0, "height_ft": 10, "ceiling_ft": 9,
            "region": [ox - 200.0, -200, ox + 2000.0, 1200]}));
    }
    let mut spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "stack": true,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": T, "from": "pairs"}],
    });
    if let Some(st) = stair {
        spec["stairs"] = json!([st]);
    }
    if let Some(c) = circulation {
        spec["circulation"] = c;
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s.execute("bim.atoms.build", &json!({"trades": ["framing", "concrete"]})).unwrap();
    s
}

fn level_of(e: &cadaddy_doc::Entity) -> Option<&str> {
    e.common.xdata.get(2).map(|t| t.value.as_str())
}

fn item_of(e: &cadaddy_doc::Entity) -> String {
    cadaddy_doc::props::read(&e.common.xdata).get("item").map(|p| p.text().to_ascii_lowercase()).unwrap_or_default()
}

/// The plan points of a mesh element (inches), relative to its storey (level 2's are drawn
/// 3000" east; the stack moves them back onto level 1's).
fn points(e: &cadaddy_doc::Entity) -> Vec<Vec2> {
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return Vec::new() };
    m.vertices.iter().map(|v| Vec2::new(v.x, v.y)).collect()
}

/// Level 2's floor, subfloor panels and underlayment: each element's points outside the
/// building (`inside(p)`, inches, an inch of slack), as (what, handle, the point).
fn outside(s: &Session, inside: &dyn Fn(Vec2) -> bool) -> (Vec<String>, usize, f64) {
    let d = s.doc().unwrap();
    let mut bad = Vec::new();
    let mut panels = 0;
    let mut floor_sf = 0.0;
    for e in d.model.iter().filter(|e| level_of(e) == Some("2")) {
        let floor = cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("floor");
        let item = item_of(e);
        let panel = item.contains("subfloor panel");
        if !(floor || panel || item.contains("underlayment")) {
            continue;
        }
        panels += usize::from(panel);
        let pts = points(e);
        if floor {
            let lo = pts.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)));
            let hi = pts.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| Vec2::new(a.x.max(p.x), a.y.max(p.y)));
            floor_sf = (hi.x - lo.x) * (hi.y - lo.y) / 144.0;
        }
        if let Some(p) = pts.iter().find(|p| !inside(**p)) {
            bad.push(format!("{} {} at ({:.1}, {:.1})", if floor { "floor" } else { item.as_str() }, e.handle.hex(), p.x, p.y));
        }
    }
    (bad, panels, floor_sf)
}

/// What level 2 holds (for a failure's message): each element's part tag and item.
fn holds(s: &Session) -> std::collections::BTreeMap<String, usize> {
    let d = s.doc().unwrap();
    let mut m = std::collections::BTreeMap::new();
    for e in d.model.iter() {
        let part = e.common.xdata.iter().find(|t| t.value.starts_with("part:")).map(|t| t.value.clone()).unwrap_or_default();
        let key = format!("{:?} {part} {}", level_of(e), item_of(e));
        *m.entry(key).or_insert(0) += 1;
    }
    m
}

/// The plan's origin on level 2 after stacking: its floor's lowest corner.
fn origin(s: &Session) -> Vec2 {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| level_of(e) == Some("2") && cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("floor"))
        .flat_map(|e| points(e))
        .fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)))
}

#[test]
fn an_l_plans_framed_floor_and_its_panels_end_at_the_walls() {
    // An L, outside faces: 60' × 24' with a 24' × 36' leg up its west end (extents 60' × 60').
    let out = vec![[0.0, 0.0], [60.0, 0.0], [60.0, 24.0], [24.0, 24.0], [24.0, 60.0], [0.0, 60.0]];
    let t = T / 12.0;
    let ins = vec![[t, t], [60.0 - t, t], [60.0 - t, 24.0 - t], [24.0 - t, 24.0 - t], [24.0 - t, 60.0 - t], [t, 60.0 - t]];
    let s = build(&[(out, true), (ins, true)]);
    let o = origin(&s);
    let slack = 1.0;
    let inside = |p: Vec2| {
        let (x, y) = ((p.x - o.x) / 12.0, (p.y - o.y) / 12.0);
        let k = slack / 12.0;
        (x >= -k && y >= -k) && ((x <= 60.0 + k && y <= 24.0 + k) || (x <= 24.0 + k && y <= 60.0 + k))
    };
    let (bad, panels, _) = outside(&s, &inside);
    assert!(panels > 0, "level 2's subfloor laid out: {:?}", holds(&s));
    assert!(bad.is_empty(), "{} piece(s) past the exterior walls: {:?}", bad.len(), &bad[..bad.len().min(8)]);
    // The panels' area is the L's (60×24 + 24×36 = 2304 sf less the walls), not the extents'.
    let d = s.doc().unwrap();
    let area: f64 = d
        .model
        .iter()
        .filter(|e| level_of(e) == Some("2") && item_of(e).contains("subfloor panel"))
        .filter_map(|e| cadaddy_doc::props::read(&e.common.xdata).get("area_sf").and_then(|p| p.text().trim().parse::<f64>().ok()))
        .sum();
    assert!(area > 2100.0 && area < 2320.0, "subfloor area {area} sf (extents 3600)");
}

#[test]
fn an_entry_with_no_wall_across_it_is_floored_round_the_walls_not_the_extents() {
    // A 100' × 40' body with a 30' × 12' entry projection off its south side (x 35–65'); the
    // storefront across the projection's south side has no wall drawn: the walls close round the
    // building only across that 30' gap.
    let t = T / 12.0;
    let out = vec![[35.0, 0.0], [35.0, 12.0], [0.0, 12.0], [0.0, 52.0], [100.0, 52.0], [100.0, 12.0], [65.0, 12.0], [65.0, 0.0]];
    let ins = vec![
        [35.0 + t, 0.0],
        [35.0 + t, 12.0 + t],
        [t, 12.0 + t],
        [t, 52.0 - t],
        [100.0 - t, 52.0 - t],
        [100.0 - t, 12.0 + t],
        [65.0 - t, 12.0 + t],
        [65.0 - t, 0.0],
    ];
    let s = build(&[(out, false), (ins, false)]);
    let o = origin(&s);
    let inside = |p: Vec2| {
        let (x, y) = ((p.x - o.x) / 12.0, (p.y - o.y) / 12.0);
        let k = 1.0 / 12.0;
        (x >= -k && x <= 100.0 + k && y >= 12.0 - k && y <= 52.0 + k) || (x >= 35.0 - k && x <= 65.0 + k && y >= -k && y <= 12.0 + k)
    };
    let (bad, panels, floor_sf) = outside(&s, &inside);
    assert!(panels > 0, "level 2's subfloor laid out: {:?}", holds(&s));
    // The floor reaches the storefront line (its extents take in the projection) and leaves out
    // the strips beside it (above: every point of it inside the building).
    assert!((floor_sf - 100.0 * 52.0).abs() < 2.0, "level 2's floor round the body and the projection: {floor_sf} sf of extents");
    assert!(bad.is_empty(), "{} piece(s) past the exterior walls: {:?}", bad.len(), &bad[..bad.len().min(8)]);
}

// ─── Q6974: a stair well through a framed floor ─────────────────────────────
//
// A made-up 60' x 40' box, its upper floor framed by its note (3/4" gypsum concrete on 3/4"
// sheathing on I-joists, laid by the rule: no framing layout). A switchback stair on the lower
// storey rises to the upper floor: two 8-tread runs of 11" side by side, 44" wide, a 44" landing
// between. The upper floor's joists, its subfloor panels and its topping are all left open over
// the stair's well, cut at its edges (before: the joists ran across it and the 4x8 panels and the
// topping covered it whole).

/// The stair, drawing inches on the lower storey's plan: the well 92" x 132" from (242, 120).
const WELL_STAIR: &str = r#"{"name": "STAIR A", "level": "1", "width_in": 44, "confirmed": true,
    "runs": [{"from": [264, 120], "to": [264, 208], "treads": 8}, {"from": [312, 208], "to": [312, 120], "treads": 8}]}"#;

/// `poly` clipped to the box `lo`-`hi` (Sutherland-Hodgman), and its area.
fn clipped_area(poly: &[Vec2], lo: Vec2, hi: Vec2) -> f64 {
    let mut pts = poly.to_vec();
    for (n, c) in [(Vec2::new(1.0, 0.0), lo.x), (Vec2::new(-1.0, 0.0), -hi.x), (Vec2::new(0.0, 1.0), lo.y), (Vec2::new(0.0, -1.0), -hi.y)] {
        let input = std::mem::take(&mut pts);
        for i in 0..input.len() {
            let (cur, prev) = (input[i], input[(i + input.len() - 1) % input.len()]);
            let (dc, dp) = (cur.dot(n) - c, prev.dot(n) - c);
            if (dc >= 0.0) != (dp >= 0.0) {
                pts.push(prev + (cur - prev) * (dp / (dp - dc)));
            }
            if dc >= 0.0 {
                pts.push(cur);
            }
        }
    }
    let n = pts.len();
    (0..n).map(|i| pts[i].cross(pts[(i + 1) % n])).sum::<f64>().abs() / 2.0
}

/// The plan area (sq in) of an element's top faces inside the box `lo`-`hi`.
fn top_area_in(e: &cadaddy_doc::Entity, lo: Vec2, hi: Vec2) -> f64 {
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return 0.0 };
    let top = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    m.faces
        .iter()
        .map(|f| f.v.iter().filter_map(|i| m.vertices.get(*i as usize)).collect::<Vec<_>>())
        .filter(|v| v.len() >= 3 && v.iter().all(|p| (p.z - top).abs() < 1e-6))
        .map(|v| clipped_area(&v.iter().map(|p| Vec2::new(p.x, p.y)).collect::<Vec<_>>(), lo, hi))
        .sum()
}

/// The built stair's plan box (its body's extents).
fn stair_box(s: &Session) -> (Vec2, Vec2) {
    let d = s.doc().unwrap();
    let e = d.model.iter().find(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("stair")).expect("the stair is built");
    let pts = points(e);
    let lo = pts.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)));
    let hi = pts.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| Vec2::new(a.x.max(p.x), a.y.max(p.y)));
    (lo, hi)
}

#[test]
fn a_stair_well_is_left_open_in_the_floors_joists_subfloor_and_topping() {
    let out = vec![[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0]];
    let t = T / 12.0;
    let ins = vec![[t, t], [60.0 - t, t], [60.0 - t, 40.0 - t], [t, 40.0 - t]];
    let s = build_with(&[(out, true), (ins, true)], Some(serde_json::from_str(WELL_STAIR).unwrap()));
    let (lo, hi) = stair_box(&s);
    // The well as the stair's plan draws it: 92" x 132" (its flights and mid landing).
    assert!((hi.x - lo.x - 92.0).abs() < 2.0 && (hi.y - lo.y - 132.0).abs() < 2.0, "the stair's box {lo:?}-{hi:?}");
    // Inside the well by a quarter inch (a piece cut at its edge may touch it).
    let (wlo, whi) = (lo + Vec2::new(0.25, 0.25), hi - Vec2::new(0.25, 0.25));
    let d = s.doc().unwrap();
    let (mut over, mut panels, mut topping, mut joists) = (Vec::new(), 0, 0, 0);
    let mut panel_sf = 0.0;
    for e in d.model.iter().filter(|e| level_of(e) == Some("2")) {
        let item = item_of(e);
        let joist = e.common.xdata.iter().any(|t| t.value == "part:atom:joist");
        let (panel, top) = (item.contains("subfloor panel"), item.contains("underlayment"));
        if !(panel || top || joist) {
            continue;
        }
        panels += usize::from(panel);
        topping += usize::from(top);
        joists += usize::from(joist);
        if panel {
            panel_sf += top_area_in(e, Vec2::new(-1e9, -1e9), Vec2::new(1e9, 1e9)) / 144.0;
        }
        let a = top_area_in(e, wlo, whi);
        if a > 1.0 {
            over.push(format!("{} {} ({:.0} sq in)", if joist { "joist" } else { item.as_str() }, e.handle.hex(), a));
        }
    }
    assert!(
        panels > 0 && topping > 0 && joists > 0,
        "level 2's floor laid out ({panels} panels, {topping} topping, {joists} joists): {:?}",
        holds(&s)
    );
    assert!(over.is_empty(), "{} piece(s) over the stair's well: {:?}", over.len(), &over[..over.len().min(8)]);
    // The rest of the floor is still covered: its panels are the floor element less the well.
    let floor = d
        .model
        .iter()
        .find(|e| level_of(e) == Some("2") && cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("floor"))
        .expect("level 2's floor");
    let big = (Vec2::new(-1e9, -1e9), Vec2::new(1e9, 1e9));
    let floor_sf = (top_area_in(floor, big.0, big.1) - top_area_in(floor, lo, hi)) / 144.0;
    assert!((panel_sf - floor_sf).abs() < 0.02 * floor_sf, "the panels cover {panel_sf:.0} sf of the {floor_sf:.0} sf floor less its well");
}

/// Level 2's floor pieces (subfloor panels, topping, joists) over the box `lo`-`hi` (model
/// inches, a quarter inch in), as (what, handle, sq in), and how many of each there are.
fn over_box(s: &Session, lo: Vec2, hi: Vec2) -> (Vec<String>, [usize; 3]) {
    let (wlo, whi) = (lo + Vec2::new(0.25, 0.25), hi - Vec2::new(0.25, 0.25));
    let d = s.doc().unwrap();
    let (mut over, mut n) = (Vec::new(), [0; 3]);
    for e in d.model.iter().filter(|e| level_of(e) == Some("2")) {
        let item = item_of(e);
        let joist = e.common.xdata.iter().any(|t| t.value == "part:atom:joist");
        let (panel, top) = (item.contains("subfloor panel"), item.contains("underlayment"));
        if !(panel || top || joist) {
            continue;
        }
        n[0] += usize::from(panel);
        n[1] += usize::from(top);
        n[2] += usize::from(joist);
        let a = top_area_in(e, wlo, whi);
        if a > 1.0 {
            over.push(format!("{} {} ({:.0} sq in)", if joist { "joist" } else { item.as_str() }, e.handle.hex(), a));
        }
    }
    (over, n)
}

#[test]
fn a_stair_and_a_hoistway_the_plans_draw_are_left_open_with_no_stair_built() {
    // The plans draw a stair on both storeys and a hoistway on the upper one (each plan's own
    // coordinates: level 2's is drawn 3000" east), but no stair or hoistway is built: the upper
    // floor is open over both all the same.
    let out = vec![[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0]];
    let t = T / 12.0;
    let ins = vec![[t, t], [60.0 - t, t], [60.0 - t, 40.0 - t], [t, 40.0 - t]];
    let (stair, shaft) = ([[242.0, 120.0], [334.0, 252.0]], [[480.0, 120.0], [567.0, 201.0]]);
    let on = |r: [[f64; 2]; 2], ox: f64| json!([[r[0][0] + ox, r[0][1]], [r[1][0] + ox, r[1][1]]]);
    let circ = json!([
        {"kind": "stair", "level": "1", "name": "STAIR A", "at": [288, 186], "rects": [on(stair, 0.0)]},
        {"kind": "stair", "level": "2", "name": "STAIR A", "at": [3288, 186], "rects": [on(stair, 3000.0)]},
        {"kind": "hoistway", "level": "2", "name": "ELEV", "at": [3523, 160], "rects": [on(shaft, 3000.0)]},
    ]);
    let s = build_spec(&[(out, true), (ins, true)], None, Some(circ));
    // Level 2's plan stacked onto level 1's: its floor's lowest corner on level 1's.
    let o = origin(&s);
    let d = s.doc().unwrap();
    let o1 = d
        .model
        .iter()
        .filter(|e| level_of(e) == Some("1") && cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("floor"))
        .flat_map(|e| points(e))
        .fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)));
    let off = o - o1;
    let mut boxes: Vec<(&str, Vec2, Vec2)> = [("stair", stair), ("hoistway", shaft)]
        .iter()
        .map(|(w, r)| (*w, Vec2::new(r[0][0], r[0][1]) + off, Vec2::new(r[1][0], r[1][1]) + off))
        .collect();
    // The hoistway's shaft as built (its pit's plan: the shaft's clear size, wider than the
    // plan's trace) is open too.
    let pit = {
        let d = s.doc().unwrap();
        d.model.iter().find(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("hoistway-pit")).map(|e| {
            let pts = points(e);
            let lo = pts.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)));
            let hi = pts.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| Vec2::new(a.x.max(p.x), a.y.max(p.y)));
            (lo, hi)
        })
    };
    let (plo, phi) = pit.expect("the hoistway's pit is built");
    boxes.push(("hoistway's pit", plo, phi));
    for (what, lo, hi) in boxes {
        let (over, n) = over_box(&s, lo, hi);
        assert!(n.iter().all(|k| *k > 0), "level 2's floor laid out {n:?}: {:?}", holds(&s));
        assert!(over.is_empty(), "{} piece(s) over the {what}: {:?}", over.len(), &over[..over.len().min(8)]);
    }
}
