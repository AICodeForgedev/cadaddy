//! Q6784 fix-fix-act-qty-from-room-not-zone: each ceiling zone of the reflected ceiling plan is
//! its own ceiling with its own area and edges. A made-up storey: a corridor whose plan draws 2x2
//! lay-in tile over most of it and a gypsum zone at one end (a landing at another height); the
//! tile, grid and wall angle come from the lay-in zone (the wall angle along the walls only, not
//! the edge where it meets the gypsum), never from the room. A ceiling drawn twice is counted
//! once; a zone split out of a room's ceiling by hand takes its area out of the room's.

use cadaddy_engine::Session;
use cadaddy_engine::doc::props;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

fn text(s: &mut Session, at: [f64; 2], value: &str) {
    s.execute("text", &json!({"at": at, "text": value, "height": 6.0})).unwrap();
}

const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;
/// The corridor's inside faces: x from the partition to the exterior wall, y wall to wall.
const X0: f64 = 240.0 + HALF;
const X1: f64 = 480.0 - T;
const Y0: f64 = T;
const Y1: f64 = 288.0 - T;
/// Where the plan's gypsum zone at the corridor's end starts.
const ZONE_X: f64 = 400.0;

/// A 40' x 24' storey at `ox`: exterior walls, a partition at 20', two numbered rooms.
fn storey(s: &mut Session, ox: f64, n: u32) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + 480.0, 288.0]);
    rect(s, [ox + T, T], [ox + 480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(s, [ox + 240.0 + dx, T], [ox + 240.0 + dx, 288.0 - T]);
    }
    layer(s, "A-ROOM-NAME");
    text(s, [ox + 120.0, 144.0], &format!("{n}01"));
    text(s, [ox + 300.0, 144.0], &format!("{n}02"));
}

fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

/// Two storeys; `ceilings` the reflected ceiling plan's areas.
fn building(ceilings: Value) -> (Session, Value) {
    let mut s = Session::new();
    storey(&mut s, 0.0, 1);
    storey(&mut s, 2000.0, 2);
    let board = |m: &str| json!({"material": m, "thickness_in": 0.625, "category": "board"});
    let partition = json!({
        "tag": "P1", "description": "PARTITION", "source": "sample legend, mark P1",
        "layers": [
            {"material": "5/8\" gypsum board", "thickness_in": 0.625, "category": "board", "side": "side1"},
            {"material": "3 5/8\" metal studs", "thickness_in": 3.625, "category": "framing", "spacing_in": 16.0, "side": "core"},
            {"material": "5/8\" gypsum board", "thickness_in": 0.625, "category": "board", "side": "side2"}
        ]
    });
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [
            {"name": "1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]},
            {"name": "2", "elevation_ft": 12, "height_ft": 12, "ceiling_ft": 9, "region": [1900, -100, 3000, 1000]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "P1"}],
        "wall_types": [{"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": partition}],
        "ceiling_types": [
            {"name": "G1", "description": "GYPSUM BOARD CEILING", "kind": "gypsum", "layers": [board("5/8\" gypsum board")]},
            {"name": "T1", "description": "2X2 ACOUSTICAL TILE IN EXPOSED GRID", "kind": "grid", "grid_in": [24, 24],
             "layers": [{"material": "5/8\" acoustical ceiling tile", "thickness_in": 0.625, "category": "tile"}]}
        ],
        "rooms": [
            {"name": "OFFICE", "number": "101", "level": "1"},
            {"name": "CORRIDOR", "number": "102", "level": "1"},
            {"name": "OFFICE", "number": "201", "level": "2"},
            {"name": "CORRIDOR", "number": "202", "level": "2"}
        ],
        "rcp": {"ceilings": ceilings}
    });
    let r = s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    assert!(r["errors"].as_array().is_none_or(|e| e.is_empty()), "{r}");
    let b = s.execute("model.build", &json!({})).unwrap();
    (s, b)
}

/// The trade pieces of a kind: their properties.
fn pieces(s: &Session, kind: &str) -> Vec<props::Props> {
    let tag = format!("part:atom:{kind}");
    s.doc().unwrap().model.iter().filter(|e| e.common.xdata.iter().any(|t| t.value == tag)).map(|e| props::read(&e.common.xdata)).collect()
}

fn num(p: &props::Props, k: &str) -> f64 {
    p.get(k).map(|v| v.text()).and_then(|t| t.parse().ok()).unwrap_or(0.0)
}

fn of_room<'a>(ps: &'a [props::Props], room: &str) -> Vec<&'a props::Props> {
    ps.iter().filter(|p| p.get("room").is_some_and(|r| r.text().contains(room))).collect()
}

fn corridor_zones(level: &str, oy: f64) -> Vec<Value> {
    let room = format!("{level}02");
    vec![
        json!({"level": level, "room": room, "outline": sq(X0 + oy, Y0, X1 + oy, Y1), "height_ft": 8, "ceiling_type": "T1", "source": "sample RCP"}),
        json!({"level": level, "room": room, "outline": sq(ZONE_X + oy, Y0, X1 + oy, Y1), "height_ft": 9, "ceiling_type": "G1", "source": "sample RCP"}),
    ]
}

#[test]
fn lay_in_quantities_come_from_the_lay_in_zone_not_the_room() {
    let mut zones = corridor_zones("1", 0.0);
    zones.extend(corridor_zones("2", 2000.0));
    let (s, b) = building(json!(zones));
    let tiles = pieces(&s, "tile");
    let zone_sf = (ZONE_X - X0) * (Y1 - Y0) / 144.0;
    let room_sf = (X1 - X0) * (Y1 - Y0) / 144.0;
    for room in ["102", "202"] {
        let t = of_room(&tiles, room);
        assert_eq!(t.len(), 1, "room {room}: one lay-in ceiling: {t:?}");
        let area = num(t[0], "area_sf");
        assert!((area - zone_sf).abs() < 0.5, "room {room}: tile area is the lay-in zone's {zone_sf:.1} sf, not the room's {room_sf:.1}: {area}");
        assert_eq!(num(t[0], "qty"), (zone_sf / 4.0).ceil(), "room {room}: tiles = zone area / 4 sf");
        assert!((num(t[0], "zone_area_sf") - zone_sf).abs() < 0.5, "its zone's area, said: {:?}", t[0]);
        // The wall angle: the lay-in zone's edges along the walls (both long walls to the
        // gypsum zone and the partition), not its edge against the gypsum, nor the room's.
        // A stick run per edge along a wall (Q6870): the two long walls and the partition.
        let wa = of_room(&pieces(&s, "wall_angle"), room).into_iter().map(|p| num(p, "length_ft")).collect::<Vec<_>>();
        let want = (2.0 * (ZONE_X - X0) + (Y1 - Y0)) / 12.0;
        assert_eq!(wa.len(), 3, "{wa:?}");
        let got: f64 = wa.iter().sum();
        assert!((got - want).abs() < 0.6, "room {room}: wall angle {want:.2} ft along the walls: {got}");
        // Grid by the zone too: each main runner its length (the long way, y), 4' o.c. across
        // its 13' width (3 lines).
        let mains = of_room(&pieces(&s, "grid_main"), room).into_iter().map(|p| num(p, "length_ft")).collect::<Vec<_>>();
        assert_eq!(mains.len(), 3, "main runners 4' o.c. across the zone: {mains:?}");
        assert!(mains.iter().all(|m| (m - (Y1 - Y0) / 12.0).abs() < 0.1), "each the zone's length: {mains:?}");
    }
    // The check: every ceiling counted once against its room.
    let c = &b["tradeChecks"]["ceilingZones"];
    assert_eq!(c["roomsOverCounted"], json!(0), "{c}");
    assert!(c["roomsChecked"].as_u64().unwrap_or(0) >= 2, "{c}");
}

#[test]
fn a_ceiling_drawn_twice_or_split_by_hand_is_counted_once() {
    // Level 1: the corridor's lay-in ceiling drawn twice over the same area.
    let whole = json!({"level": "1", "room": "102", "outline": sq(X0, Y0, X1, Y1), "height_ft": 8, "ceiling_type": "T1", "source": "sample RCP"});
    let other = json!({"level": "2", "room": "202", "outline": sq(X0 + 2000.0, Y0, X1 + 2000.0, Y1), "height_ft": 8, "ceiling_type": "T1", "source": "sample RCP"});
    let (mut s, _) = building(json!([whole.clone(), whole, other]));
    let room_sf = (X1 - X0) * (Y1 - Y0) / 144.0;
    let t1: f64 = of_room(&pieces(&s, "tile"), "102").into_iter().map(|p| num(p, "area_sf")).sum();
    assert!((t1 - room_sf).abs() < 0.5, "drawn twice, tiled once: {t1} vs {room_sf}");
    // Level 2: a gypsum ceiling over the corridor's end placed by hand (split out of it).
    let r = s
        .execute(
            "element.add",
            &json!({"family": "ceiling", "level": "2", "points": [[ZONE_X + 2000.0, Y0], [X1 + 2000.0, Y0], [X1 + 2000.0, Y1], [ZONE_X + 2000.0, Y1]], "bottom_ft": 9}),
        )
        .unwrap();
    assert!(r.to_string().contains("ceiling"), "{r}");
    let b = s.execute("bim.atoms.build", &json!({"trades": ["finishes"]})).unwrap();
    let t2: Vec<f64> = of_room(&pieces(&s, "tile"), "202").into_iter().map(|p| num(p, "area_sf")).collect();
    let zone_sf = (ZONE_X - X0) * (Y1 - Y0) / 144.0;
    assert_eq!(t2.len(), 1, "{t2:?} {b}");
    assert!((t2[0] - zone_sf).abs() < 0.5, "the split-out part no longer tiled: {} vs {zone_sf}", t2[0]);
}

/// A trade piece's body: its properties, its plan bounds and the area of its top faces
/// (sheet units).
struct Body {
    props: props::Props,
    lo: [f64; 2],
    hi: [f64; 2],
    top: f64,
}

impl Body {
    fn length(&self) -> f64 {
        (self.hi[0] - self.lo[0]).max(self.hi[1] - self.lo[1])
    }
    fn centre(&self) -> [f64; 2] {
        [(self.lo[0] + self.hi[0]) / 2.0, (self.lo[1] + self.hi[1]) / 2.0]
    }
}

fn bodies(s: &Session, kind: &str, room: &str) -> Vec<Body> {
    use cadaddy_engine::doc::EntityKind;
    let tag = format!("part:atom:{kind}");
    let mut out = Vec::new();
    for e in s.doc().unwrap().model.iter().filter(|e| e.common.xdata.iter().any(|t| t.value == tag)) {
        let p = props::read(&e.common.xdata);
        if !p.get("room").is_some_and(|r| r.text().contains(room)) {
            continue;
        }
        let EntityKind::Mesh(m) = &e.kind else { panic!("a trade piece is a mesh") };
        let zmax = m.vertices.iter().map(|v| v.z).fold(f64::MIN, f64::max);
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for v in &m.vertices {
            lo = [lo[0].min(v.x), lo[1].min(v.y)];
            hi = [hi[0].max(v.x), hi[1].max(v.y)];
        }
        let mut top = 0.0;
        for f in &m.faces {
            let pts: Vec<_> = f.v.iter().map(|i| m.vertices[*i as usize]).collect();
            if pts.len() >= 3 && pts.iter().all(|q| (q.z - zmax).abs() < 1e-6) {
                let n = pts.len();
                top += ((0..n).map(|i| pts[i].x * pts[(i + 1) % n].y - pts[(i + 1) % n].x * pts[i].y).sum::<f64>() / 2.0).abs();
            }
        }
        out.push(Body { props: p, lo, hi, top });
    }
    out
}

/// Q6870 fix-act-corridor-grid-stubs: a lay-in zone that a gypsum landing cuts in two is still
/// one tile field over all of its zone (both parts), and its grid is laid at the module: main
/// runners 4' o.c. the zone's full length, cross tees between them at the tile module, the wall
/// angle along the walls, each piece a body of its own length (never a stub at one spot).
#[test]
fn lay_in_zone_gets_its_whole_tile_field_and_grid_at_the_module() {
    const GAP0: f64 = 330.0;
    const GAP1: f64 = 380.0;
    let zones = json!([
        {"level": "1", "room": "102", "outline": sq(X0, Y0, X1, Y1), "height_ft": 8, "ceiling_type": "T1", "source": "sample RCP"},
        {"level": "1", "room": "102", "outline": sq(GAP0, Y0, GAP1, Y1), "height_ft": 9, "ceiling_type": "G1", "source": "sample RCP"},
    ]);
    let (s, _) = building(zones);
    let zone_sf = ((X1 - X0) - (GAP1 - GAP0)) * (Y1 - Y0) / 144.0;
    let in_gap = |x: f64| x > GAP0 + 1.0 && x < GAP1 - 1.0;
    // The tiles: one field over both parts of the zone, its body's area the zone's.
    let tiles = bodies(&s, "tile", "102");
    assert_eq!(tiles.len(), 1, "one lay-in ceiling");
    let t = &tiles[0];
    assert!((num(&t.props, "area_sf") - zone_sf).abs() < 0.5, "tile area = zone area {zone_sf:.1}: {:?}", t.props);
    assert!(
        (t.top / 144.0 - zone_sf).abs() < 0.5,
        "the tile field covers the whole zone ({zone_sf:.1} sf), not one strip of it: {:.1} sf",
        t.top / 144.0
    );
    assert!(t.lo[0] < X0 + 0.5 && t.hi[0] > X1 - 0.5, "both parts tiled: x {:.1}..{:.1}", t.lo[0], t.hi[0]);
    // Main runners: the zone's full length (along its long side, y), 4' o.c., in both parts.
    let mains = bodies(&s, "grid_main", "102");
    assert!(mains.len() >= 4, "mains in both parts at 4' o.c.: {}", mains.len());
    for m in &mains {
        assert!((m.length() - (Y1 - Y0)).abs() < 1.0, "a main runs the zone's length {:.1}\": {:.1}\" at {:?}", Y1 - Y0, m.length(), m.centre());
        assert!((num(&m.props, "length_ft") * 12.0 - m.length()).abs() < 1.0, "its length is its body's: {:?}", m.props);
        assert!(!in_gap(m.centre()[0]), "no main over the gypsum landing: {:?}", m.centre());
    }
    for part in [(X0, GAP0), (GAP1, X1)] {
        let mut xs: Vec<f64> = mains.iter().map(|m| m.centre()[0]).filter(|x| *x > part.0 && *x < part.1).collect();
        xs.sort_by(f64::total_cmp);
        assert!(!xs.is_empty(), "mains in part {part:?}");
        for w in xs.windows(2) {
            assert!((w[1] - w[0] - 48.0).abs() < 0.5, "mains 4' o.c.: {xs:?}");
        }
    }
    let main_ft: f64 = mains.iter().map(|m| num(&m.props, "length_ft")).sum();
    // Cross tees: pieces at most 4' long, inside the zone, between the mains.
    let tees = bodies(&s, "grid_tee", "102");
    assert!(tees.len() > 20, "cross tees at the 2' module: {}", tees.len());
    for c in &tees {
        assert!(c.length() <= 48.5 && c.length() > 0.5, "a cross tee is at most 4': {:.1}\"", c.length());
        assert!((num(&c.props, "length_ft") * 12.0 - c.length()).abs() < 1.0, "its length is its body's: {:?}", c.props);
        let [x, y] = c.centre();
        assert!(!in_gap(x) && x > X0 - 0.5 && x < X1 + 0.5 && y > Y0 - 0.5 && y < Y1 + 0.5, "inside the zone: {:?}", c.centre());
    }
    // A 2x2 grid: about 1 ft of grid per sq ft (the border rows decide the rest).
    let tee_ft: f64 = tees.iter().map(|c| num(&c.props, "length_ft")).sum();
    let grid = main_ft + tee_ft;
    assert!(grid > 0.8 * zone_sf && grid < 1.2 * zone_sf, "grid {grid:.1} ft over {zone_sf:.1} sf (mains {main_ft:.1}, tees {tee_ft:.1})");
    // Wall angle: along the walls only (not the edges against the landing), each run a body.
    let wa = bodies(&s, "wall_angle", "102");
    let want = (2.0 * (GAP0 - X0) + 2.0 * (X1 - GAP1) + 2.0 * (Y1 - Y0)) / 12.0;
    let got: f64 = wa.iter().map(|w| num(&w.props, "length_ft")).sum();
    assert!((got - want).abs() < 0.6, "wall angle {want:.2} ft along the walls: {got:.2}");
    for w in &wa {
        assert!((num(&w.props, "length_ft") * 12.0 - w.length()).abs() < 1.0, "its length is its body's: {:?}", w.props);
    }
}
