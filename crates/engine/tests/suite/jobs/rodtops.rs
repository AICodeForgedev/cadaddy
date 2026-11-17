//! Q6747: a trapeze's rods hang from the structure over the level, never end inside its framing.
//! A made-up two-storey building, 10 ft floor to floor, whose upper floor is 3/4" gypsum concrete
//! on 3/4" sheathing on 16" I-joists at 16" (its plan's note: the joists are built as members).
//! Two banks of three 1" EMT runs hang at 8 ft in the lower storey, one across the joists, one
//! along them. Every rod's top is at the bottom of a joist over it (10 ft less 17 1/2"), never
//! 6" under the floor above (inside the joists' depth, fastened to nothing).

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// The plate, inches: 60' by 40', 7 1/4" exterior walls; the storeys' plans 2000" apart.
const LEN: f64 = 720.0;
const WID: f64 = 480.0;
const T: f64 = 7.25;
const STEP: f64 = 2000.0;
/// Floor to floor, inches.
const STOREY: f64 = 120.0;

const SLAB_NOTE: &str = "4\" THICK SLAB ON GRADE";
const FRAMED_NOTE: &str = "3/4\" GYPSUM CONCRETE ON 3/4\" SHEATHING ON 16\" I-JOISTS @ 16\" O.C.";

/// The building and the build's report. `framed`: the upper floors' notes name their joists
/// (else nothing says what the floor above is); `storeys` of them, the banks on storey `on` (from
/// 0, drawn on its own plan).
fn building(framed: bool) -> (Session, Value) {
    building_of(framed, 2, 0)
}

fn building_of(framed: bool, storeys: i32, on: i32) -> (Session, Value) {
    let mut s = Session::new();
    let mut levels = Vec::new();
    for i in 0..storeys {
        let ox = f64::from(i) * STEP;
        layer(&mut s, "A-WALL");
        rect(&mut s, [ox, 0.0], [ox + LEN, WID]);
        rect(&mut s, [ox + T, T], [ox + LEN - T, WID - T]);
        let note = if i == 0 { Some(SLAB_NOTE) } else { framed.then_some(FRAMED_NOTE) };
        if let Some(text) = note {
            layer(&mut s, "A-ANNO");
            s.execute("text", &json!({"at": [ox, -60.0], "text": text, "height": 6.0})).unwrap();
        }
        levels.push(json!({"name": format!("{}", i + 1), "elevation_ft": f64::from(i) * STOREY / 12.0, "height_ft": STOREY / 12.0, "ceiling_ft": 8.5,
            "region": [ox - 100.0, -100, ox + 1000.0, 700]}));
    }
    // Bank A along x (across the joists, which span the plate's short way), bank B along y.
    let ox = f64::from(on) * STEP;
    let level = format!("{}", on + 1);
    let run = |a: [f64; 2], b: [f64; 2]| {
        json!({"system": "E-COND", "level": level, "points": [[a[0] + ox, a[1]], [b[0] + ox, b[1]]], "size_in": [1, 0], "bottoms_ft": [8], "size_source": "tag", "height_source": "tag"})
    };
    let mut runs = Vec::new();
    for k in 0..3 {
        let d = f64::from(k) * 4.0;
        runs.push(run([60.0, 100.0 + d], [420.0, 100.0 + d]));
        runs.push(run([600.0 + d, 120.0], [600.0 + d, 420.0]));
    }
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "stack": true,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": T, "from": "pairs"}],
        "mep": {
            "systems": [{"name": "E-COND", "layer": "E-COND", "kind": "conduit", "size_in": [1, 0], "bottom_ft": 8}],
            "runs": runs
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({"route": false})).unwrap();
    (s, r)
}

/// A mesh element's box: (lo, hi), drawing units.
fn bbox(e: &cadaddy_doc::Entity) -> Option<([f64; 3], [f64; 3])> {
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &m.vertices {
        for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[i] = lo[i].min(c);
            hi[i] = hi[i].max(c);
        }
    }
    lo[0].is_finite().then_some((lo, hi))
}

fn part(e: &cadaddy_doc::Entity, p: &str) -> bool {
    e.common.xdata.iter().any(|t| t.value == format!("part:atom:{p}"))
}

/// Each element of atom kind `p`: its box.
fn boxes(s: &Session, p: &str) -> Vec<([f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model.iter().filter(|e| part(e, p)).filter_map(|e| bbox(e)).collect()
}

#[test]
fn every_rod_hangs_from_the_bottom_of_a_joist_over_it() {
    let (s, r) = building(true);
    let joists = boxes(&s, "joist");
    assert!(joists.len() > 20, "the upper floor's joists are built: {}", joists.len());
    // The joists' bottom: 10 ft less the 1 1/2" topping and deck, less 16".
    let bottom = joists.iter().map(|j| j.0[2]).fold(f64::INFINITY, f64::min);
    assert!((bottom - (STOREY - 17.5)).abs() < 0.05, "joists' bottom {bottom}");
    // The joists' plan boxes on the lower storey's plan (the upper plan is STEP to the right).
    let over: Vec<([f64; 3], [f64; 3])> = joists
        .iter()
        .map(|(lo, hi)| {
            let k = if lo[0] >= STEP - 200.0 { STEP } else { 0.0 };
            ([lo[0] - k, lo[1], lo[2]], [hi[0] - k, hi[1], hi[2]])
        })
        .collect();
    let rods = boxes(&s, "rod");
    let sup = &r["supports"];
    assert!(rods.len() >= 8, "two banks hang on trapezes: {sup}");
    for (lo, hi) in &rods {
        let (x, y, top) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, hi[2]);
        let on = over.iter().any(|(a, b)| x >= a[0] - 0.5 && x <= b[0] + 0.5 && y >= a[1] - 0.5 && y <= b[1] + 0.5 && (top - a[2]).abs() <= 0.5);
        assert!(on, "rod at ({x:.1}, {y:.1}) tops out at {top:.2}, not at the bottom of a joist over it ({bottom:.2}): {sup}");
    }
    // The report says so: every rod on a member; the bank across the joists has its trapezes set
    // under joists, the bank along them its rods slid along the strut to joists crossing it.
    let tops = &sup["rodTops"];
    assert_eq!(tops["onMember"].as_u64(), Some(rods.len() as u64), "{sup}");
    assert_eq!((tops["besideMember"].as_u64(), tops["onStructure"].as_u64()), (Some(0), Some(0)), "{sup}");
    assert!(tops["trapezesMoved"].as_u64().unwrap_or(0) > 0 && tops["rodsSlid"].as_u64().unwrap_or(0) > 0, "{sup}");
    // No support farther apart than the code's 10 ft along either bank.
    let mut along_x: Vec<f64> = Vec::new();
    let mut along_y: Vec<f64> = Vec::new();
    for (lo, hi) in boxes(&s, "strut") {
        if hi[0] < 500.0 { along_x.push((lo[0] + hi[0]) / 2.0) } else { along_y.push((lo[1] + hi[1]) / 2.0) }
    }
    for v in [&mut along_x, &mut along_y] {
        v.sort_by(f64::total_cmp);
        assert!(v.len() >= 4 && v.windows(2).all(|w| w[1] - w[0] <= 120.0 + 1e-6), "{v:?}");
    }
    // Each rod is fixed by a hanger made for the member, and says what it hangs from.
    let d = s.doc().unwrap();
    for e in d.model.iter().filter(|e| part(e, "rod")) {
        let p = cadaddy_engine::doc::props::read(&e.common.xdata);
        let from = p.get("hangs_from").map(|x| x.text()).unwrap_or_default();
        assert!(from.contains("joist"), "{p:?}");
    }
}

/// With no framing named over the storey the rods keep the structure's height the documents
/// leave (the slab's), and say so; none rises past the floor above.
#[test]
fn with_no_framing_over_it_a_rod_hangs_from_the_structure() {
    let (s, r) = building(false);
    assert!(boxes(&s, "joist").is_empty(), "nothing names joists");
    let sup = &r["supports"];
    let rods = boxes(&s, "rod");
    assert!(rods.len() >= 8, "{sup}");
    assert_eq!(sup["rodTops"]["onStructure"].as_u64(), Some(rods.len() as u64), "{sup}");
    for (_, hi) in &rods {
        assert!(hi[2] < STOREY && hi[2] > 96.0, "under the floor above: {}", hi[2]);
    }
}

/// Each element of atom kind `p` on `level`: its box.
fn boxes_on(s: &Session, p: &str, level: &str) -> Vec<([f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| part(e, p) && cadaddy_engine::cmd::bspec::made_level(e).as_deref() == Some(level))
        .filter_map(|e| bbox(e))
        .collect()
}

/// Every rod of `level` tops out at the bottom of a joist of `above` over it.
fn rods_on_joists(s: &Session, level: &str, above: &str, what: &str) {
    let joists = boxes_on(s, "joist", above);
    assert!(joists.len() > 20, "{what}: the floor's joists over {level}: {}", joists.len());
    let rods = boxes_on(s, "rod", level);
    assert!(rods.len() >= 8, "{what}: {}", rods.len());
    for (lo, hi) in &rods {
        let (x, y, top) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, hi[2]);
        let on = joists.iter().any(|(a, b)| x >= a[0] - 0.5 && x <= b[0] + 0.5 && y >= a[1] - 0.5 && y <= b[1] + 0.5 && (top - a[2]).abs() <= 0.5);
        assert!(on, "{what}: rod at ({x:.1}, {y:.1}) tops out at {top:.2}, not at the bottom of a joist over it");
    }
}

/// Q6747: on a storey over another, in a stacked model, the rods hang from the joists over them
/// as built and again after `conduit.reroute` cuts the pieces in the stacked building (the
/// framing carried by the storey's stacking move, as the runs are).
#[test]
fn an_upper_storeys_rods_hang_from_its_joists_after_a_reroute() {
    let (mut s, r) = building_of(true, 3, 1);
    rods_on_joists(&s, "2", "3", "built");
    assert_eq!(r["supports"]["rodTops"]["besideMember"].as_u64(), Some(0), "{}", r["supports"]);
    let rr = s.execute("conduit.reroute", &json!({})).unwrap();
    rods_on_joists(&s, "2", "3", "rerouted");
    let tops = &rr["supports"]["rodTops"];
    assert!(tops["onMember"].as_u64().unwrap_or(0) >= 8, "{rr}");
    assert_eq!((tops["besideMember"].as_u64(), tops["onStructure"].as_u64()), (Some(0), Some(0)), "{rr}");
}
