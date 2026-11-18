//! Q6792 fix-stud-layout-restarts-generic-packs: the stud layout runs on one module along each
//! wall line from its start (the wall pieces a crossing wall parts it into keep the module), adds
//! studs at crossings and openings and never drops a module stud, so no bay is wider than the
//! spacing; corners, intersections and the jambs of engineered headers take the packs the
//! documents' typical details and notes give for that condition and level.

use cadaddy_engine::Session;
use cadaddy_engine::doc::props;
use serde_json::{Value, json};

/// The exterior walls' thickness and half the partition's, inches.
const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;
/// The crossing partition's centre (9'-4"), the door's rough gap (36" at 20').
const PART_X: f64 = 112.0;
const DOOR: (f64, f64) = (222.0, 258.0);
/// The storeys' plan origins (each storey drawn 1000" east of the one under it).
const OX: [f64; 3] = [0.0, 1000.0, 2000.0];

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

/// A 30' x 20' storey at `ox`: 2x4 exterior walls, a 2x4 partition crossing it at 9'-4" (a tee
/// into the south and the north wall; each room's face drawn to it, so the inside faces break
/// there), on the first storey a 3' door in the south wall at 20'.
fn storey(s: &mut Session, ox: f64, door: bool) {
    layer(s, "A-WALL");
    let (w, h) = (360.0, 240.0);
    // A face from `x0` to `x1` at `y`, broken at the xs given (pairs: a gap from .0 to .1).
    let face = |s: &mut Session, y: f64, x0: f64, x1: f64, gaps: &[(f64, f64)]| {
        let mut at = x0;
        for (a, b) in gaps {
            line(s, [at, y], [*a, y]);
            at = *b;
        }
        line(s, [at, y], [x1, y]);
    };
    let tee = (ox + PART_X - HALF, ox + PART_X + HALF);
    let door_gap = (ox + DOOR.0, ox + DOOR.1);
    let south_out: Vec<(f64, f64)> = if door { vec![door_gap] } else { Vec::new() };
    let south_in: Vec<(f64, f64)> = if door { vec![tee, door_gap] } else { vec![tee] };
    face(s, 0.0, ox, ox + w, &south_out);
    face(s, T, ox + T, ox + w - T, &south_in);
    face(s, h, ox, ox + w, &[]);
    face(s, h - T, ox + T, ox + w - T, &[tee]);
    for (x, y0, y1) in [(ox, 0.0, h), (ox + w, 0.0, h), (ox + T, T, h - T), (ox + w - T, T, h - T)] {
        line(s, [x, y0], [x, y1]);
    }
    if door {
        s.execute("arc", &json!({"center": [ox + DOOR.0, T], "radius": 36.0, "start": 0.0, "end": 90.0})).unwrap();
    }
    for dx in [-HALF, HALF] {
        line(s, [ox + PART_X + dx, T], [ox + PART_X + dx, h - T]);
    }
    layer(s, "A-ROOM-NAME");
    for (i, x) in [56.0, 236.0].into_iter().enumerate() {
        s.execute("text", &json!({"at": [ox + x, 120.0], "text": format!("1{i}"), "height": 6.0})).unwrap();
    }
}

fn building() -> Session {
    let mut s = Session::new();
    for (i, ox) in OX.iter().enumerate() {
        storey(&mut s, *ox, i == 0);
    }
    let stud = |side: &str| json!([{"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": side}]);
    let wall = |tag: &str, external: bool| {
        let mut l = stud("side1").as_array().cloned().unwrap();
        l.push(json!({"material": "2x4 wood studs @ 16\" o.c.", "thickness_in": 3.5, "category": "framing", "side": "core"}));
        l.extend(stud("side2").as_array().cloned().unwrap());
        json!({"tag": tag, "description": if external { "EXTERIOR WALL" } else { "PARTITION" }, "external": external,
               "source": format!("sample legend, mark {tag}"), "layers": l})
    };
    let levels: Vec<Value> = OX
        .iter()
        .enumerate()
        .map(|(i, ox)| {
            json!({"name": format!("{}", i + 1), "elevation_ft": 10 * i, "height_ft": 10, "ceiling_ft": 9,
                   "region": [ox - 100.0, -100.0, ox + 600.0, 500.0]})
        })
        .collect();
    let walls: Vec<Value> = OX
        .iter()
        .enumerate()
        .map(|(i, ox)| json!({"level": format!("{}", i + 1), "a": [ox + PART_X, T], "b": [ox + PART_X, 240.0 - T], "wall_type": "P1"}))
        .collect();
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [
            {"name": "X1", "thickness_in": 7.25, "from": "pairs", "assembly": wall("X1", true)},
            {"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": wall("P1", false)}
        ],
        "walls": walls,
        // The structural header schedule: openings to 6' get an LVL (jacks not given there).
        "trades": {"headers": {"schedule": {"source": "S-9 HEADER SCHEDULE", "columns": [{"wall": null, "rows": [
            {"span_in": 72.0, "beam": {"text": "1 3/4x9 1/4 LVL", "plies": 1, "lumber": null, "width_in": 1.75, "depth_in": 9.25, "engineered": "LVL"}, "jacks": null}
        ]}]}}}
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s
}

/// The framing notes (a rough carpentry section): the intersection and corner packs by storey
/// and the jacks under engineered headers.
fn notes_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadaddy-studpacks-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("Sample Rough Carpentry.txt"),
        "--- page 1 of 1 ---\nFRAMING NOTES\n\
         1. PROVIDE (3) 2X JACK STUDS EACH END OF LVL HEADERS.\n\
         2. TYPICAL WALL INTERSECTION AND CORNER: (4) 2X STUDS AT THE LOWER TWO FLOORS, (2) 2X STUDS ABOVE.\n",
    )
    .unwrap();
    dir
}

/// A stud piece: its plan centre, its plan box, its level and its props.
struct Stud {
    c: [f64; 2],
    lo: [f64; 3],
    hi: [f64; 3],
    level: String,
    role: String,
    pack: String,
}

fn studs(s: &Session) -> Vec<Stud> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:stud"))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let ps = props::read(&e.common.xdata);
            let get = |k: &str| ps.get(k).map(props::Prop::text).unwrap_or_default();
            let level = OX.iter().position(|ox| lo[0] > ox - 50.0 && hi[0] < ox + 450.0).map_or_else(String::new, |i| format!("{}", i + 1));
            Some(Stud { c: [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], lo, hi, level, role: get("role"), pack: get("pack_studs") })
        })
        .collect()
}

/// The stud centres (along x, relative to the storey) of the south (`north`: north) wall of a
/// level, full height or cripples: every stud standing in that wall line.
fn line_studs(all: &[Stud], level: usize, north: bool) -> Vec<f64> {
    let ox = OX[level - 1];
    let (y0, y1) = if north { (240.0 - T, 240.0) } else { (0.0, T) };
    let mut v: Vec<f64> = all
        .iter()
        .filter(|st| st.level == format!("{level}") && st.lo[1] >= y0 - 0.05 && st.hi[1] <= y1 + 0.05 && st.hi[0] - st.lo[0] < 2.0)
        .map(|st| st.c[0] - ox)
        .collect();
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    v
}

/// The widest bay between neighbouring studs of a line (its centres), leaving out the door's
/// rough opening on the first storey's south wall; and where it is.
fn widest_bay(v: &[f64], skip: Option<(f64, f64)>) -> (f64, f64) {
    v.windows(2)
        .filter(|p| skip.is_none_or(|(a, b)| !((p[0] + p[1]) / 2.0 > a && (p[0] + p[1]) / 2.0 < b)))
        .map(|p| (p[1] - p[0], p[0]))
        .fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a })
}

fn short(v: &Value) -> String {
    v.to_string().chars().take(3_000).collect()
}

#[test]
fn the_layout_keeps_one_module_along_a_wall_a_crossing_wall_parts() {
    let mut s = building();
    let built = s.execute("model.build", &json!({})).unwrap();
    assert!(built["tradePieces"].as_u64().unwrap_or(0) > 0, "{}", short(&built));
    let all = studs(&s);
    let mut report = Vec::new();
    for level in 1..=3 {
        for north in [false, true] {
            let v = line_studs(&all, level, north);
            let skip = (level == 1 && !north).then_some((DOOR.0 - 2.0, DOOR.1 + 2.0));
            let (bay, at) = widest_bay(&v, skip);
            eprintln!("level {level} {} wall: {} studs, widest bay {bay:.2}\" at {at:.2}: {v:?}", if north { "north" } else { "south" }, v.len());
            report.push((level, north, bay, at));
        }
    }
    let over: Vec<_> = report.iter().filter(|r| r.2 > 16.5 + 1e-6).collect();
    // The module runs from the line's start (either end, as the wall was drawn) through the
    // crossing and past the door: a stud on every 16" mark of the south and the north wall (the
    // layout's marks from the line's end, 3/4" in), but in the door's rough opening.
    let mut off_module = Vec::new();
    for level in 1..=3 {
        for north in [false, true] {
            let v = line_studs(&all, level, north);
            let missing = |from_west: bool| -> Vec<f64> {
                (0..23)
                    .map(|n| if from_west { 0.75 + 16.0 * n as f64 } else { 359.25 - 16.0 * n as f64 })
                    .filter(|m| !(level == 1 && !north && *m > DOOR.0 - 2.0 && *m < DOOR.1 + 2.0))
                    .filter(|m| !v.iter().any(|x| (x - m).abs() < 0.6))
                    .collect()
            };
            let (w, e) = (missing(true), missing(false));
            if !w.is_empty() && !e.is_empty() {
                off_module.push((level, north, if w.len() <= e.len() { w } else { e }));
            }
        }
    }
    // The door's jambs: a king and a jack each side (no stud in its rough opening).
    let v = line_studs(&all, 1, false);
    let (ro0, ro1) = (DOOR.0 - 1.125, DOOR.1 + 1.125);
    let west = v.iter().filter(|x| **x < ro0 && **x > ro0 - 3.5).count();
    let east = v.iter().filter(|x| **x > ro1 && **x < ro1 + 3.5).count();
    let inside: Vec<f64> = v.iter().copied().filter(|x| *x > ro0 + 0.1 && *x < ro1 - 0.1).collect();
    eprintln!("over {over:?}; off the module {off_module:?}; door jambs west {west} east {east}; in the opening {inside:?}");
    assert!(over.is_empty(), "bays wider than 16\" + 1/2\": {over:?}");
    assert!(off_module.is_empty(), "layout marks with no stud (the layout restarted): {off_module:?}");
    assert_eq!((west, east), (2, 2), "a king and a jack each side of the door: {v:?}");
    let _ = inside;
}

#[test]
fn intersections_corners_and_engineered_jambs_take_the_documents_packs() {
    let mut s = building();
    let dir = notes_dir();
    let r = s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let facts = r["facts"].as_array().cloned().unwrap_or_default();
    eprintln!("facts: {}", short(&json!(facts)));
    let built = s.execute("model.build", &json!({})).unwrap();
    assert!(built["tradePieces"].as_u64().unwrap_or(0) > 0, "{}", short(&built));
    let all = studs(&s);
    // The door's jacks: three each side under its LVL header (the note), on the first storey.
    let jacks: Vec<f64> = all.iter().filter(|st| st.level == "1" && st.role == "jack" && st.hi[1] <= T + 0.05).map(|st| st.c[0]).collect();
    eprintln!("jacks: {jacks:?}");
    assert_eq!(jacks.iter().filter(|x| **x < 240.0).count(), 3, "three jacks west of the door: {jacks:?}");
    assert_eq!(jacks.iter().filter(|x| **x > 240.0).count(), 3, "three jacks east of the door: {jacks:?}");
    // The partition's tee into the north wall: four studs in the north wall there on the lower two
    // storeys, two above.
    for (level, want) in [(1usize, 4usize), (2, 4), (3, 2)] {
        let ox = OX[level - 1];
        let at: Vec<&Stud> = all
            .iter()
            .filter(|st| st.level == format!("{level}") && st.lo[1] >= 240.0 - T - 0.05 && (st.c[0] - ox - PART_X).abs() < HALF + 3.0 * 1.5)
            .collect();
        let roles: Vec<(f64, &str, &str)> = at.iter().map(|st| (st.c[0] - ox, st.role.as_str(), st.pack.as_str())).collect();
        eprintln!("level {level} intersection: {roles:?}");
        // The partition's own end there stands against the wall's face: an end stud, no corner.
        let tee_corner = all
            .iter()
            .filter(|st| st.level == format!("{level}") && st.role == "corner" && (st.c[0] - ox - PART_X).abs() < 12.0 && st.c[1] > 180.0)
            .count();
        assert_eq!(tee_corner, 0, "level {level}: corner studs at the tee: {roles:?}");
        let pack: Vec<&&Stud> = at.iter().filter(|st| st.role == "intersection").collect();
        assert_eq!(pack.len(), want, "level {level}: the intersection pack's studs: {roles:?}");
        assert!(pack.iter().all(|st| st.pack == want.to_string()), "{roles:?}");
        // A building corner: the pack too (its studs in the two walls meeting there).
        let corner: Vec<&Stud> =
            all.iter().filter(|st| st.level == format!("{level}") && st.role == "corner" && st.c[0] - ox > 330.0 && st.c[1] > 200.0).collect();
        assert_eq!(corner.len(), want, "level {level}: the north-east corner's studs: {:?}", corner.iter().map(|c| c.c).collect::<Vec<_>>());
    }
    let notes = built["tradeNotes"].as_array().cloned().unwrap_or_default();
    eprintln!("notes: {}", short(&json!(notes)));
}
