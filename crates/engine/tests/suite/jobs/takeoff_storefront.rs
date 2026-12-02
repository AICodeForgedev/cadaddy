//! Storefront openings (Q6904): an opening in an outside wall that the plan spans with glazing
//! linework is a window or a storefront however wide, never an open hole. A storefront's pane
//! lines stop at each of its mullions (a tick drawn across the frame there), so a wide one is
//! drawn as many short pieces; and a storefront run may be wider than the widest door or window
//! opening. Wider than 8' it is a storefront assembly, taken off as such: its count, its glazing
//! area and its frame's length (perimeter and mullions).

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

fn line(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
    e.common.layer = layer.into();
    d.model.push(e);
}

/// The glazing across the opening `x0`–`x1` (feet) of the south wall (6", y 0 to 0.5): a line
/// at each of `ys`, broken 2" at each of `mullions` evenly spaced mullions, with a tick across
/// the frame (y `tick.0` to `tick.1`) at each.
fn storefront(d: &mut Drawing, x0: f64, x1: f64, mullions: usize, ys: &[f64], tick: (f64, f64)) {
    let bay = (x1 - x0) / (mullions + 1) as f64;
    let half = 1.0 / 12.0;
    for &y in ys {
        let mut from = x0;
        for m in 1..=mullions {
            let at = x0 + bay * m as f64;
            line(d, "A-GLAZ", (from, y), (at - half, y));
            from = at + half;
        }
        line(d, "A-GLAZ", (from, y), (x1, y));
    }
    for m in 1..=mullions {
        let at = x0 + bay * m as f64;
        line(d, "A-GLAZ", (at, tick.0), (at, tick.1));
    }
}

/// A `w`' × 12' floor of 6" walls, its south wall broken at `gaps` (x from–to, feet), each with
/// its jambs; `glaze` draws the glazing.
fn building(w: f64, gaps: &[(f64, f64)], glaze: &dyn Fn(&mut Drawing)) -> (Session, Value) {
    let mut d = Drawing::new_imperial();
    for (y, x0, x1) in [(0.0, 0.0, w), (0.5, 0.5, w - 0.5)] {
        let mut at = x0;
        for (a, b) in gaps {
            line(&mut d, "A-WALL", (at, y), (*a, y));
            at = *b;
        }
        line(&mut d, "A-WALL", (at, y), (x1, y));
    }
    for (a, b) in gaps {
        for x in [*a, *b] {
            line(&mut d, "A-WALL", (x, 0.0), (x, 0.5));
        }
    }
    for (a, b) in [((w, 0.), (w, 12.)), ((w, 12.), (0., 12.)), ((0., 12.), (0., 0.))] {
        line(&mut d, "A-WALL", a, b);
    }
    for (a, b) in [((w - 0.5, 0.5), (w - 0.5, 11.5)), ((w - 0.5, 11.5), (0.5, 11.5)), ((0.5, 11.5), (0.5, 0.5))] {
        line(&mut d, "A-WALL", a, b);
    }
    glaze(&mut d);
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 10, "region": [-120.0, -120.0, w * 12.0 + 120.0, 264.0], "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Exterior"}, {"layer": "A-GLAZ", "role": "window"}],
        "wall_types": [{"name": "Exterior", "thickness_in": 6}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let built = s.execute("model.build", &json!({})).expect("build");
    s.execute("bim.props.fill", &json!({})).expect("fill");
    (s, built)
}

fn lines(v: &Value) -> Vec<&Value> {
    v["lines"].as_array().map(|a| a.iter().collect()).unwrap_or_default()
}

/// The built windows' properties.
fn windows(s: &mut Session) -> Vec<Value> {
    let hs: Vec<String> = s
        .doc()
        .expect("doc")
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("window"))
        .map(|e| e.handle.hex())
        .collect();
    hs.into_iter().map(|h| s.execute("bim.props.get", &json!({"handle": h})).expect("get")["elements"][0]["props"].clone()).collect()
}

/// The built windows' widths (feet, to a tenth), narrowest first.
fn widths(s: &mut Session) -> Vec<f64> {
    let mut out: Vec<f64> = windows(s).iter().filter_map(|p| p["width"]["value"].as_f64()).map(|w| (w / 12.0 * 10.0).round() / 10.0).collect();
    out.sort_by(f64::total_cmp);
    out
}

fn holes(built: &Value) -> u64 {
    built["window_tags"].as_array().into_iter().flatten().filter_map(|r| r["open_hole_count"].as_u64()).sum()
}

#[test]
fn storefronts_parted_at_mullions_are_built_however_wide_and_taken_off() {
    // A 15' storefront (2'–17': five 3' bays, its pane lines broken at each mullion, each piece
    // under a quarter of the opening) and a 19' one (19'–38', wider than the widest door or
    // window opening, 16').
    let (mut s, built) = building(40.0, &[(2.0, 17.0), (19.0, 38.0)], &|d| {
        storefront(d, 2.0, 17.0, 4, &[0.2, 0.3], (0.15, 0.35));
        storefront(d, 19.0, 38.0, 4, &[0.2, 0.3], (0.15, 0.35));
    });
    assert_eq!(widths(&mut s), [15.0, 19.0], "both storefronts built at their plan widths: {built}");
    assert_eq!(holes(&built), 0, "no open hole: {built}");
    let row = &built["window_tags"][0];
    assert_eq!(row["storefront"], json!(2), "{row}");

    // The takeoff: two storefront assemblies, their glazing and their frames (perimeter and the
    // four mullions each plan draws, rule data).
    let t = s.execute("bim.takeoff", &json!({"filter": {"category": "storefront"}, "keep": false})).expect("takeoff");
    let sum = |unit: &str| -> f64 { lines(&t).into_iter().filter(|l| l["unit"] == unit).filter_map(|l| l["qty"].as_f64()).sum() };
    assert_eq!(sum("each"), 2.0, "{t}");
    let sf = sum("sq ft");
    let h = sf / 34.0;
    assert!((6.0..=12.0).contains(&h), "glazing {sf} sf over 34' of width: {t}");
    let lf = sum("lf");
    assert!((lf - (2.0 * 34.0 + 4.0 * h + 8.0 * h)).abs() < 1.0, "frame {lf} lf (perimeters + 8 mullions at {h}'): {t}");
    let bom = s.execute("bim.bom", &json!({})).expect("bom");
    let frames: Vec<&Value> = lines(&bom).into_iter().filter(|l| l["category"] == "storefront" && l["unit"] == "lf").collect();
    assert!(
        !frames.is_empty() && frames.iter().all(|l| l["item"] == "Storefront frame" && l["rule"].to_string().contains("mullion")),
        "the frame line says how it is measured: {frames:?}"
    );
    // Its properties say it is a storefront, and by which rule.
    for p in windows(&mut s) {
        assert_eq!(p["assembly"]["value"], json!("storefront"), "{p}");
        assert!(p["assembly"]["source"].to_string().contains("storefront assembly"), "by the rule: {p}");
        assert_eq!(p["mullions"]["value"], json!(4.0), "{p}");
    }
}

#[test]
fn a_storefront_frame_drawn_as_a_pair_parted_at_mullions_is_no_wall() {
    // The frame's outline (4 1/2" deep, in the wall's middle) and its glass line, each broken at
    // the five mullions of an 18' storefront, the mullions drawn across the frame: the frame's
    // pieces are no thin walls bridging the opening.
    let (mut s, built) = building(24.0, &[(3.0, 21.0)], &|d| storefront(d, 3.0, 21.0, 5, &[0.0625, 0.25, 0.4375], (0.0625, 0.4375)));
    assert_eq!(widths(&mut s), [18.0], "{built}");
    assert_eq!(holes(&built), 0, "{built}");
    assert_eq!(built["window_tags"][0]["storefront"], json!(1), "{built}");
}

#[test]
fn dashes_across_a_gap_are_no_glazing() {
    // A dashed line (12" dashes, 6" breaks, no ticks: an overhead line, a hidden edge) across a
    // 12' gap is no storefront: the gap stays an open hole, listed.
    let (mut s, built) = building(20.0, &[(4.0, 16.0)], &|d| {
        let mut x = 4.0;
        while x + 1.0 <= 16.0 {
            line(d, "A-GLAZ", (x, 0.25), (x + 1.0, 0.25));
            x += 1.5;
        }
    });
    assert!(widths(&mut s).is_empty(), "{built}");
    assert_eq!(holes(&built), 1, "{built}");
}
