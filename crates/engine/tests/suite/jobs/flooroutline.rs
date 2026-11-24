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
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "stack": true,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": T, "from": "pairs"}],
    });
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
