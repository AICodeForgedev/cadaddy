//! Structural grids: two floors drawn at different origins of the sheet align exactly from their
//! grid intersections (a third drawn at half size is reported, not moved), and the columns drawn
//! at the intersections become columns through the storey.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::EntityKind;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn text(s: &mut Session, at: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": at, "text": t, "height": 8})).unwrap();
}

/// A floor at `o`, scaled `k`: grids A and B (x 0 and 300) bubbled below, 1 and 2 (y 0 and
/// 240) bubbled at the left; a wall line along grid 1; 12" columns at the four intersections.
fn floor(s: &mut Session, o: [f64; 2], k: f64) {
    let p = |x: f64, y: f64| [o[0] + x * k, o[1] + y * k];
    layer(s, "S-GRID");
    for (x, label) in [(0.0, "A"), (300.0, "B")] {
        line(s, p(x, -96.0 + 18.0), p(x, 300.0));
        s.execute("circle", &json!({"center": p(x, -96.0), "radius": 18.0 * k})).unwrap();
        text(s, p(x - 4.0, -100.0), label);
    }
    for (y, label) in [(0.0, "1"), (240.0, "2")] {
        line(s, p(-96.0 + 18.0, y), p(360.0, y));
        s.execute("circle", &json!({"center": p(-96.0, y), "radius": 18.0 * k})).unwrap();
        text(s, p(-100.0, y - 4.0), label);
    }
    layer(s, "S-COLS");
    for (x, y) in [(0.0, 0.0), (300.0, 0.0), (0.0, 240.0), (300.0, 240.0)] {
        let (a, b) = (p(x - 6.0, y - 6.0), p(x + 6.0, y + 6.0));
        s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
    }
    layer(s, "A-WALL");
    line(s, p(0.0, 0.0), p(300.0, 0.0));
}

fn drawing() -> Session {
    let mut s = Session::new();
    floor(&mut s, [0.0, 0.0], 1.0);
    floor(&mut s, [2100.0, 50.0], 1.0);
    floor(&mut s, [5000.0, 0.0], 0.5);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [
                {"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-200, -200, 1000, 1000]},
                {"name": "L2", "elevation_ft": 12, "height_ft": 12, "region": [1800, -200, 3000, 1000]},
                {"name": "L3", "elevation_ft": 24, "height_ft": 12, "region": [4800, -200, 6000, 1000]}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    s
}

fn level<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["levels"].as_array().unwrap().iter().find(|l| l["level"] == name).unwrap_or_else(|| panic!("{name}: {r}"))
}

#[test]
fn grids_are_found_with_their_intersections() {
    let mut s = drawing();
    let r = s.execute("grids.detect", &json!({"level": "L2"})).unwrap();
    let l2 = level(&r, "L2");
    let labels: Vec<&str> = l2["grids"].as_array().unwrap().iter().map(|g| g["label"].as_str().unwrap()).collect();
    assert_eq!(labels.len(), 4, "{r}");
    let xs: Vec<(String, Value)> =
        l2["intersections"].as_array().unwrap().iter().map(|x| (x["label"].as_str().unwrap().to_string(), x["at"].clone())).collect();
    assert_eq!(
        xs,
        vec![
            ("A-1".to_string(), json!([2100.0, 50.0])),
            ("A-2".to_string(), json!([2100.0, 290.0])),
            ("B-1".to_string(), json!([2400.0, 50.0])),
            ("B-2".to_string(), json!([2400.0, 290.0]))
        ]
    );
    assert!(s.execute("grids.detect", &json!({"level": "L9"})).is_err());
}

#[test]
fn two_floors_at_different_origins_align_exactly() {
    let mut s = drawing();
    let r = s.execute("levels.align", &json!({})).unwrap();
    assert_eq!(r["reference"], json!("L1"));
    let l2 = level(&r, "L2");
    assert_eq!(
        (l2["matched"].clone(), l2["scale"].clone(), l2["offset"].clone(), l2["residual"].clone()),
        (json!(4), json!(1.0), json!([-2100.0, -50.0]), json!(0.0))
    );
    assert_eq!(l2["base"], json!([2100.0, 50.0]));
    // The half-size floor is found at its scale and left alone.
    let l3 = level(&r, "L3");
    assert_eq!(l3["scale"], json!(2.0));
    assert!(l3["note"].as_str().unwrap().contains("scale"), "{l3}");
    assert!(l3.get("base").is_none());
    s.execute("levels.align", &json!({"apply": true})).unwrap();
    let sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    assert_eq!((sp["levels"][0]["base"].clone(), sp["levels"][1]["base"].clone()), (json!([0.0, 0.0]), json!([2100.0, 50.0])));
    assert!(sp["levels"][2]["base"].is_null());
    // Stacked: Walk mode's wall along grid 1 is in the same place on both floors.
    let spec = cadaddy_engine::walk3d::BuildingSpec::from_json(&sp.to_string()).unwrap();
    let scene = cadaddy_engine::walk3d::derive(s.doc().unwrap(), &spec.to_rules());
    let wall = |lv: usize| scene.walls.iter().find(|w| w.level == lv).map(|w| (w.a.x, w.a.y, w.b.x, w.b.y)).unwrap();
    assert_eq!(wall(0), wall(1));
    assert!(s.execute("levels.align", &json!({"reference": "L9"})).is_err());
}

#[test]
fn columns_at_the_intersections() {
    let mut s = drawing();
    let r = s.execute("grids.columns", &json!({"level": "L1", "to_level": "L2", "apply": true})).unwrap();
    let cols = r["columns"].as_array().unwrap();
    assert_eq!(cols.len(), 4, "{r}");
    assert!(cols.iter().all(|c| c["size_in"] == json!([12.0, 12.0]) && c["round"] == json!(false)));
    assert_eq!(cols[0]["grid"], json!("A-1"));
    let b = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(b["gridColumns"], json!(4), "{b}");
    let heights: Vec<(f64, f64)> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("column"))
        .filter_map(|e| {
            if let EntityKind::Mesh(m) = &e.kind {
                Some(m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v.z), hi.max(v.z))))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(heights, vec![(0.0, 288.0); 4], "through L1 and L2");
    assert!(s.execute("grids.columns", &json!({"level": "L1", "to_level": "L9"})).is_err());
}

fn circle(s: &mut Session, at: [f64; 2], r: f64) {
    s.execute("circle", &json!({"center": at, "radius": r})).unwrap();
}

/// The plain floor's grids, columns and wall at `o`, its grids labelled `labels` (the grids at
/// x 0 and 300, then y 0 and 240) and, with `far`, a second bubble at the far end of each line.
fn grid_floor(s: &mut Session, o: [f64; 2], labels: [&str; 4], far: bool) {
    let p = |x: f64, y: f64| [o[0] + x, o[1] + y];
    layer(s, "S-GRID");
    for (x, label) in [(0.0, labels[0]), (300.0, labels[1])] {
        line(s, p(x, -78.0), p(x, 300.0));
        circle(s, p(x, -96.0), 18.0);
        text(s, p(x - 4.0, -100.0), label);
        if far {
            circle(s, p(x, 318.0), 18.0);
            text(s, p(x - 4.0, 314.0), label);
        }
    }
    for (y, label) in [(0.0, labels[2]), (240.0, labels[3])] {
        line(s, p(-78.0, y), p(360.0, y));
        circle(s, p(-96.0, y), 18.0);
        text(s, p(-100.0, y - 4.0), label);
        if far {
            circle(s, p(378.0, y), 18.0);
            text(s, p(374.0, y - 4.0), label);
        }
    }
    layer(s, "S-COLS");
    for (x, y) in [(0.0, 0.0), (300.0, 0.0), (0.0, 240.0), (300.0, 240.0)] {
        let (a, b) = (p(x - 6.0, y - 6.0), p(x + 6.0, y + 6.0));
        s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
    }
    layer(s, "A-WALL");
    line(s, p(0.0, 0.0), p(300.0, 0.0));
}

/// Two levels side by side: `L1` drawn by `first` at the origin, `L2` by `second` at (2100, 50).
fn two_levels(first: impl Fn(&mut Session, [f64; 2]), second: impl Fn(&mut Session, [f64; 2])) -> Session {
    let mut s = Session::new();
    first(&mut s, [0.0, 0.0]);
    second(&mut s, [2100.0, 50.0]);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [
                {"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-200, -200, 1000, 1000]},
                {"name": "L2", "elevation_ft": 12, "height_ft": 12, "region": [1800, -200, 3000, 1000]}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    s
}

fn labels(l: &Value) -> Vec<String> {
    let mut v: Vec<String> = l["grids"].as_array().unwrap().iter().map(|g| g["label"].as_str().unwrap().to_string()).collect();
    v.sort();
    v
}

#[test]
fn bubbles_at_both_ends_are_one_grid() {
    let mut s = two_levels(|s, o| grid_floor(s, o, ["A", "B", "1", "2"], true), |s, o| grid_floor(s, o, ["A", "B", "1", "2"], true));
    let r = s.execute("grids.detect", &json!({})).unwrap();
    for (name, o) in [("L1", [0.0, 0.0]), ("L2", [2100.0, 50.0])] {
        let l = level(&r, name);
        assert_eq!(labels(l), vec!["1", "2", "A", "B"], "{l}");
        // Each grid runs the whole line, from its first bubble's end.
        let a = l["grids"].as_array().unwrap().iter().find(|g| g["label"] == "A").unwrap();
        assert_eq!((a["from"].clone(), a["to"].clone()), (json!([o[0], o[1] - 78.0]), json!([o[0], o[1] + 300.0])), "{l}");
        let xs: Vec<(String, Value)> =
            l["intersections"].as_array().unwrap().iter().map(|x| (x["label"].as_str().unwrap().to_string(), x["at"].clone())).collect();
        assert_eq!(
            xs,
            vec![
                ("A-1".to_string(), json!([o[0], o[1]])),
                ("A-2".to_string(), json!([o[0], o[1] + 240.0])),
                ("B-1".to_string(), json!([o[0] + 300.0, o[1]])),
                ("B-2".to_string(), json!([o[0] + 300.0, o[1] + 240.0]))
            ],
            "{l}"
        );
        let cols = s.execute("grids.columns", &json!({"level": name})).unwrap();
        let grids: Vec<&str> = cols["columns"].as_array().unwrap().iter().map(|c| c["grid"].as_str().unwrap()).collect();
        assert_eq!(grids, vec!["A-1", "A-2", "B-1", "B-2"], "{cols}");
    }
    s.execute("grids.columns", &json!({"level": "L1", "apply": true})).unwrap();
    let b = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(b["gridColumns"], json!(4), "{b}");
}

/// The plain floor drawn the way exported plans often are: bubbles as the parts library's
/// G_GRID_BUBBLE_050 (lettered grids) and G_GRID_BUBBLE_HEX (numbered) blocks labelled by their
/// attribute, grid lines as polylines of two collinear segments.
fn block_floor(s: &mut Session, o: [f64; 2]) {
    let p = |x: f64, y: f64| [o[0] + x, o[1] + y];
    layer(s, "S-GRID");
    let bubble = |s: &mut Session, part: &str, at: [f64; 2], label: &str| {
        // 72× the part's ½" bubble: 18" across the radius, as the plain floor's circles.
        s.execute("part", &json!({"name": part, "at": at, "scale": 72.0, "attribs": {"GRID": label}, "layer": "current"})).unwrap();
    };
    for (x, label) in [(0.0, "A"), (300.0, "B")] {
        s.execute("pline", &json!({"vertices": [p(x, -78.0), p(x, 100.0), p(x, 300.0)]})).unwrap();
        bubble(s, "G_GRID_BUBBLE_050", p(x, -96.0), label);
    }
    for (y, label) in [(0.0, "1"), (240.0, "2")] {
        s.execute("pline", &json!({"vertices": [p(-78.0, y), p(150.0, y), p(360.0, y)]})).unwrap();
        bubble(s, "G_GRID_BUBBLE_HEX", p(-96.0, y), label);
    }
    layer(s, "S-COLS");
    for (x, y) in [(0.0, 0.0), (300.0, 0.0), (0.0, 240.0), (300.0, 240.0)] {
        let (a, b) = (p(x - 6.0, y - 6.0), p(x + 6.0, y + 6.0));
        s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
    }
}

#[test]
fn block_bubbles_and_polyline_grids_read_as_the_plain_ones() {
    let mut plain = drawing();
    let mut blocks = two_levels(block_floor, block_floor);
    let inserts = blocks.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Insert(_))).count();
    assert_eq!(inserts, 8, "two floors of four bubble blocks");
    let want = plain.execute("grids.detect", &json!({"level": "L1"})).unwrap();
    let got = blocks.execute("grids.detect", &json!({"level": "L1"})).unwrap();
    let (want, got) = (level(&want, "L1"), level(&got, "L1"));
    assert_eq!(got["intersections"], want["intersections"], "{got}");
    let by_label = |l: &Value| {
        let mut v: Vec<Value> = l["grids"].as_array().unwrap().clone();
        v.sort_by_key(|g| g["label"].as_str().unwrap().to_string());
        v
    };
    assert_eq!(by_label(got), by_label(want), "{got}");
    assert_eq!(
        by_label(got)[2],
        json!({"label": "A", "from": [0.0, -78.0], "to": [0.0, 300.0], "bubble": [0.0, -96.0]}),
        "the block's centre is the bubble"
    );
    // The second floor's too, and both line up by them.
    let r = blocks.execute("levels.align", &json!({})).unwrap();
    let l2 = level(&r, "L2");
    assert_eq!(
        (l2["matched"].clone(), l2["offset"].clone(), l2["residual"].clone(), l2["base"].clone()),
        (json!(4), json!([-2100.0, -50.0]), json!(0.0), json!([2100.0, 50.0]))
    );
}

/// The handle of the closed outline centred on `at`.
fn outline_at(s: &Session, at: [f64; 2]) -> String {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .find(|e| {
            let EntityKind::LwPolyline(pl) = &e.kind else { return false };
            let n = pl.vertices.len() as f64;
            let c = pl.vertices.iter().fold((0.0, 0.0), |a, v| (a.0 + v.p.x / n, a.1 + v.p.y / n));
            pl.closed && (c.0 - at[0]).abs() < 1e-9 && (c.1 - at[1]).abs() < 1e-9
        })
        .map(|e| e.handle.hex())
        .unwrap_or_else(|| panic!("no outline at {at:?}"))
}

#[test]
fn built_columns_name_their_drawn_outlines() {
    let mut s = drawing();
    let r = s.execute("grids.columns", &json!({"level": "L1", "apply": true})).unwrap();
    let want: Vec<(String, String)> = [("A-1", [0.0, 0.0]), ("A-2", [0.0, 240.0]), ("B-1", [300.0, 0.0]), ("B-2", [300.0, 240.0])]
        .iter()
        .map(|(g, at)| (g.to_string(), outline_at(&s, *at)))
        .collect();
    let cols: Vec<(String, String, String)> = r["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["grid"].as_str().unwrap().to_string(), c["source"].as_str().unwrap().to_string(), c["status"].as_str().unwrap().to_string()))
        .collect();
    assert_eq!(cols, want.iter().map(|(g, h)| (g.clone(), h.clone(), "rule".to_string())).collect::<Vec<_>>());
    // Kept in the spec.
    let sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    assert_eq!((sp["columns"][0]["source"].clone(), sp["columns"][0]["status"].clone()), (json!(want[0].1), json!("rule")));
    let b = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(b["gridColumns"], json!(4), "{b}");
    // Each built column's build tags: [column, level, source handle, grid:…, status:inferred]
    // (a column at a grid crossing is laid in by rule, Q6216), and the rule as its basis.
    let mut built: Vec<(String, String, String)> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("column"))
        .map(|e| {
            let x = &e.common.xdata;
            let at = x.iter().position(|t| t.code == 1000 && t.value == "column").unwrap();
            let v = |i: usize| x.get(at + i).map(|t| t.value.clone()).unwrap_or_default();
            (v(3).trim_start_matches("grid:").to_string(), v(2), v(4))
        })
        .collect();
    built.sort();
    assert_eq!(built, want.iter().map(|(g, h)| (g.clone(), h.clone(), "status:inferred".to_string())).collect::<Vec<_>>());
    let based = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("column"))
        .all(|e| e.common.xdata.iter().any(|t| t.value.starts_with("basis:A-GRID-COLUMN")));
    assert!(based, "each says why: the grid column rule");
}

#[test]
fn a_fit_that_does_not_hold_is_not_applied() {
    // L2's grid B is labelled A (two grids named A), L3's grids share only A-2 with L1's.
    let mut s = two_levels(|s, o| grid_floor(s, o, ["A", "B", "1", "2"], false), |s, o| grid_floor(s, o, ["A", "A", "1", "2"], false));
    grid_floor(&mut s, [4000.0, 0.0], ["A", "C", "3", "2"], false);
    let mut sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    sp["levels"].as_array_mut().unwrap().push(json!({"name": "L3", "elevation_ft": 24, "height_ft": 12, "region": [3800, -200, 5000, 1000]}));
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).unwrap();
    let r = s.execute("levels.align", &json!({"apply": true})).unwrap();
    assert_eq!(r["reference"], json!("L1"));
    let l2 = level(&r, "L2");
    assert_eq!(l2["matched"], json!(4), "{l2}");
    assert!(l2["residual"].as_f64().unwrap() > 1.0, "{l2}");
    assert!(l2.get("base").is_none(), "{l2}");
    assert!(l2["note"].as_str().unwrap().starts_with("its grids don't line up with L1's: an intersection misses by"), "{l2}");
    assert!(l2["note"].as_str().unwrap().contains("check its grid labels with grids.detect"), "{l2}");
    let l3 = level(&r, "L3");
    assert_eq!((l3["matched"].clone(), l3.get("base")), (json!(1), None), "{l3}");
    assert_eq!(
        l3["note"],
        json!(
            "only grid intersection A-2 is in common with L1: not aligned (two or more are needed to check the fit); check its grid labels with grids.detect, or set its base by hand"
        )
    );
    // Applied: L1 has its base, L2 and L3 are left as they were.
    let sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    assert_eq!(
        (sp["levels"][0]["base"].clone(), sp["levels"][1]["base"].clone(), sp["levels"][2]["base"].clone()),
        (json!([0.0, 0.0]), Value::Null, Value::Null)
    );
}

fn io_hooks() {
    cadaddy_engine::cmd::file::set_io(cadaddy_engine::cmd::file::IoHooks {
        read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
        read_pdf: None,
        read_dwf: None,
        write_dwfx: None,
    });
}

#[test]
fn a_level_on_its_own_sheet_is_aligned_from_its_grids() {
    io_hooks();
    // Level 2's plan is its own drawing, drawn at (700, 300) of that sheet.
    let mut other = Session::new();
    floor(&mut other, [700.0, 300.0], 1.0);
    let dir = std::env::temp_dir().join(format!("cadaddy-grids-sheet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Sample Level 2.dxf");
    std::fs::write(&file, cadaddy_io::write(other.doc().unwrap(), "level2.dxf").unwrap()).unwrap();
    let mut s = Session::new();
    floor(&mut s, [0.0, 0.0], 1.0);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [
                {"name": "L1", "elevation_ft": 0, "height_ft": 12},
                {"name": "L2", "elevation_ft": 12, "height_ft": 12, "sheet": file.to_string_lossy()},
                {"name": "L3", "elevation_ft": 24, "height_ft": 12, "sheet": dir.join("missing.dxf").to_string_lossy()}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    let d = s.execute("grids.detect", &json!({"level": "L2"})).unwrap();
    let l2 = level(&d, "L2");
    assert_eq!((labels(l2), l2["sheet"].clone()), (vec!["1".to_string(), "2".into(), "A".into(), "B".into()], json!(file.to_string_lossy())), "{l2}");
    assert_eq!(l2["intersections"][0], json!({"label": "A-1", "at": [700.0, 300.0]}), "{l2}");
    let r = s.execute("levels.align", &json!({"apply": true})).unwrap();
    let l2 = level(&r, "L2");
    assert_eq!(
        (l2["matched"].clone(), l2["scale"].clone(), l2["offset"].clone(), l2["residual"].clone(), l2["base"].clone()),
        (json!(4), json!(1.0), json!([-700.0, -300.0]), json!(0.0), json!([700.0, 300.0])),
        "{l2}"
    );
    let l3 = level(&r, "L3");
    assert!(l3["note"].as_str().unwrap().starts_with("its sheet ") && l3["note"].as_str().unwrap().contains("could not be read"), "{l3}");
    let sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    assert_eq!(
        (sp["levels"][0]["base"].clone(), sp["levels"][1]["base"].clone(), sp["levels"][2]["base"].clone()),
        (json!([0.0, 0.0]), json!([700.0, 300.0]), Value::Null)
    );
    // Its columns are read in its own drawing.
    let e = s.execute("grids.columns", &json!({"level": "L2"})).unwrap_err().to_string();
    assert!(e.contains("own sheet"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Grid labels of a 19 × 8 grid: numbers across, letters (no I) up.
const NUMBERS: usize = 19;
const LETTERS: [&str; 8] = ["A", "B", "C", "D", "E", "F", "G", "H"];
/// The bay, inches.
const BAY: f64 = 240.0;

/// One copy of the 19 × 8 grid at `o`, bubbled below and at the left; the grid numbered `shift.0`
/// drawn `shift.1` off its place (a label read off the neighbouring line).
fn big_grid(s: &mut Session, o: [f64; 2], shift: (usize, f64)) {
    let p = |x: f64, y: f64| [o[0] + x, o[1] + y];
    layer(s, "S-GRID");
    let (w, h) = ((NUMBERS - 1) as f64 * BAY, (LETTERS.len() - 1) as f64 * BAY);
    for n in 1..=NUMBERS {
        let x = (n - 1) as f64 * BAY + if n == shift.0 { shift.1 } else { 0.0 };
        line(s, p(x, -78.0), p(x, h + 120.0));
        circle(s, p(x, -96.0), 18.0);
        text(s, p(x - 4.0, -100.0), &n.to_string());
    }
    for (i, l) in LETTERS.iter().enumerate() {
        let y = i as f64 * BAY;
        line(s, p(-78.0, y), p(w + 120.0, y));
        circle(s, p(-96.0, y), 18.0);
        text(s, p(-100.0, y - 4.0), l);
    }
}

/// Hexagon window marks (the parts library's hexagon bubble, labelled like a mark) at `at`.
fn window_tags(s: &mut Session, o: [f64; 2], at: &[(f64, f64, &str)]) {
    layer(s, "A-TAGS");
    for &(x, y, label) in at {
        s.execute(
            "part",
            &json!({"name": "G_GRID_BUBBLE_HEX", "at": [o[0] + x, o[1] + y], "scale": 72.0, "attribs": {"GRID": label}, "layer": "current"}),
        )
        .unwrap();
    }
}

/// Four floors, each with its architectural plan (the grid, a few window marks and its
/// exterior walls: the inner face on the outer grid lines, the outer face 6" out plus `skin`,
/// different per floor) and its electrical plan (its own copy of the grid, drawn elsewhere on
/// that sheet, and window marks) side by side in one level region, the set's sheet links naming
/// which is which. Floor 4's grid 7 is read 24" off its line. The architectural plans' grid
/// origins.
fn trade_floors() -> (Session, Vec<[f64; 2]>) {
    let mut s = Session::new();
    let arch = [[0.0, 0.0], [37.0, 13.0], [11.0, 52.0], [80.0, 5.0]];
    let elec = [[0.0, 0.0], [15.0, 22.0], [40.0, 3.0], [7.0, 60.0]];
    let skin = [0.0, 1.0, 2.0, 1.5];
    let (w, h) = ((NUMBERS - 1) as f64 * BAY, (LETTERS.len() - 1) as f64 * BAY);
    let mut levels = Vec::new();
    let mut sheets = Vec::new();
    let mut origins = Vec::new();
    for i in 0..4 {
        let x0 = i as f64 * 20000.0;
        let a = [x0 + arch[i][0], arch[i][1]];
        let e = [x0 + 9000.0 + elec[i][0], elec[i][1]];
        big_grid(&mut s, a, if i == 3 { (7, 24.0) } else { (0, 0.0) });
        window_tags(&mut s, a, &[(130.0 + 40.0 * i as f64, 600.0, "W1"), (1450.0, 130.0 + 50.0 * i as f64, "W2")]);
        layer(&mut s, "A-WALL");
        let face = |s: &mut Session, d: f64| {
            let (lo, hx, hy) = ([a[0] - d, a[1] - d], a[0] + w + d, a[1] + h + d);
            s.execute("pline", &json!({"vertices": [lo, [hx, lo[1]], [hx, hy], [lo[0], hy]], "closed": true})).unwrap();
        };
        face(&mut s, 0.0);
        face(&mut s, 6.0 + skin[i]);
        big_grid(&mut s, e, (0, 0.0));
        window_tags(&mut s, e, &[(370.0 + 30.0 * i as f64, 370.0, "W1"), (2050.0, 610.0, "W3"), (3130.0 - 20.0 * i as f64, 1330.0, "W2")]);
        let name = format!("L{}", i + 1);
        levels.push(json!({"name": name, "elevation_ft": 12 * i, "height_ft": 12, "region": [x0 - 1000.0, -1000.0, x0 + 15000.0, 3000.0]}));
        sheets.push(json!({"number": format!("SA-{}", i + 1), "discipline": "A", "level": name, "rect": [x0 - 500.0, -500.0, x0 + 5500.0, 2500.0]}));
        sheets
            .push(json!({"number": format!("SE-{}", i + 1), "discipline": "E", "level": name, "rect": [x0 + 8500.0, -500.0, x0 + 14500.0, 2500.0]}));
        origins.push(a);
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": {"levels": levels, "sheets": sheets, "layers": [{"layer": "A-WALL", "role": "wall"}]}}))
        .unwrap();
    (s, origins)
}

#[test]
fn levels_align_by_their_architectural_plans_grids_only() {
    let (mut s, origins) = trade_floors();
    // Each level's grids come from its architectural plan alone: each grid once, from that plan.
    let d = s.execute("grids.detect", &json!({"level": "L2"})).unwrap();
    let l2 = level(&d, "L2");
    let real: Vec<String> = (1..=NUMBERS).map(|n| n.to_string()).chain(LETTERS.iter().map(|l| l.to_string())).collect();
    for g in &real {
        let n = l2["grids"].as_array().unwrap().iter().filter(|x| x["label"] == g.as_str()).count();
        assert_eq!(n, 1, "grid {g} once: {l2}");
    }
    assert!(l2["grids"].as_array().unwrap().iter().all(|g| g["from"][0].as_f64().unwrap() < 20000.0 + 5500.0), "none of the electrical plan's: {l2}");
    assert_eq!(l2["plan"], json!(["SA-2"]), "{l2}");
    let r = s.execute("levels.align", &json!({"apply": true})).unwrap();
    assert_eq!(r["reference"], json!("L1"));
    for (i, o) in origins.iter().enumerate().skip(1) {
        let l = level(&r, &format!("L{}", i + 1));
        assert_eq!(l["base"], json!(o), "aligned on its own grid: {l}");
        assert_eq!(l["scale"], json!(1.0), "{l}");
        assert!(l["residual"].as_f64().unwrap() <= 1e-6, "{l}");
        assert_eq!(l["offset"], json!([origins[0][0] - o[0], origins[0][1] - o[1]]), "its offset to the reference: {l}");
    }
    // Floor 4's grid 7 is read 24" off: its 8 crossings are left out of the fit, and said so.
    let l4 = level(&r, "L4");
    let left_out: Vec<&str> = l4["left_out"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    let real = |x: &str| x.split_once('-').is_some_and(|(a, n)| LETTERS.contains(&a) && n.parse::<usize>().is_ok());
    let off: Vec<String> = LETTERS.iter().map(|l| format!("{l}-7")).collect();
    assert_eq!(left_out.iter().filter(|x| real(x)).copied().collect::<Vec<_>>(), off, "{l4}");
    assert!(l4["agreeing"].as_u64().unwrap() >= (NUMBERS * LETTERS.len() - LETTERS.len()) as u64, "{l4}");
    let note = l4["note"].as_str().unwrap_or_default();
    assert!(note.contains("left out of the fit") && note.contains("A-7"), "{l4}");
    // Built, the floors stack by the fit: the inner face on grid A is in one place on every floor
    // (by the walls' corners they were up to 2" apart).
    let sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    let spec = cadaddy_engine::walk3d::BuildingSpec::from_json(&sp.to_string()).unwrap();
    let scene = cadaddy_engine::walk3d::derive(s.doc().unwrap(), &spec.to_rules());
    // The inner face is the shorter of a floor's two long horizontal faces.
    let inner = |lv: usize| {
        let long: Vec<(f64, f64, f64)> = scene
            .walls
            .iter()
            .filter(|x| x.level == lv && (x.a.y - x.b.y).abs() < 1e-9)
            .map(|x| ((x.a.x - x.b.x).abs(), x.a.x.min(x.b.x), x.a.y))
            .collect();
        let longest = long.iter().map(|x| x.0).fold(0.0, f64::max);
        let faces: Vec<&(f64, f64, f64)> = long.iter().filter(|x| x.0 > 0.9 * longest && x.0 < longest - 1e-9).collect();
        faces.iter().fold((f64::INFINITY, f64::INFINITY), |m, p| (m.0.min(p.1), m.1.min(p.2)))
    };
    let first = inner(0);
    assert!(first.0.is_finite(), "the inner face is built");
    for lv in 1..4 {
        let at = inner(lv);
        assert!((at.0 - first.0).abs() < 1e-6 && (at.1 - first.1).abs() < 1e-6, "L{} at {at:?}, L1 at {first:?}", lv + 1);
    }
}

// ─── fix-grid-detect-wrong-rows ────────────────────────────────────────────

fn text_at(s: &mut Session, at: [f64; 2], t: &str, h: f64, rotation: f64) {
    s.execute("text", &json!({"at": at, "text": t, "height": h, "rotation": rotation})).unwrap();
}

/// What else a test plan draws round its grid.
#[derive(Clone, Copy, Default)]
struct Extras<'a> {
    /// Where grid C is drawn (its line and bubble), 240" by the dimensions.
    c_x: Option<f64>,
    /// A long line (a building face, say) 18" east of grid C ending beside C's bubble.
    face_beside_c: bool,
    /// A section mark carrying the letter C, its cut line 18" east of grid C.
    section_c: bool,
    /// A second circle labelled 2 at the far end of a line 18" above grid 2.
    rival_2: bool,
    /// The values written on the stretches A–B, B–C, C–D.
    dims: Option<[&'a str; 3]>,
}

/// A plan at `o`: grids A–D 10' apart (x 0..360, bubbles below at y −96), grids 1 and 2
/// (y 0 and 120, bubbles at the left), a dimension string with ticks across A–D at y −40 and one
/// across 1–2 at x −40, all values 10'-0" unless `x.dims` says otherwise.
fn dimensioned_grid(s: &mut Session, o: [f64; 2], x: Extras) {
    let p = |px: f64, py: f64| [o[0] + px, o[1] + py];
    layer(s, "S-GRID");
    let c_x = x.c_x.unwrap_or(240.0);
    for (gx, label) in [(0.0, "A"), (120.0, "B"), (c_x, "C"), (360.0, "D")] {
        line(s, p(gx, -78.0), p(gx, 480.0));
        circle(s, p(gx, -96.0), 18.0);
        text(s, p(gx - 4.0, -100.0), label);
    }
    for (gy, label) in [(0.0, "1"), (120.0, "2")] {
        line(s, p(-78.0, gy), p(480.0, gy));
        circle(s, p(-96.0, gy), 18.0);
        text(s, p(-100.0, gy - 4.0), label);
    }
    layer(s, "A-ANNO");
    // Across A–D: the dimension line, a tick at each grid, a value over each stretch.
    let y = -40.0;
    line(s, p(-6.0, y), p(366.0, y));
    let values = x.dims.unwrap_or(["10'-0\"", "10'-0\"", "10'-0\""]);
    for gx in [0.0, 120.0, 240.0, 360.0] {
        line(s, p(gx - 2.0, y - 2.0), p(gx + 2.0, y + 2.0));
    }
    for (i, v) in values.iter().enumerate() {
        let mid = 60.0 + 120.0 * i as f64;
        text_at(s, p(mid - 8.0, y + 1.0), v, 6.0, 0.0);
    }
    // Across 1–2, reading up the sheet.
    let xl = -40.0;
    line(s, p(xl, -6.0), p(xl, 126.0));
    for gy in [0.0, 120.0] {
        line(s, p(xl - 2.0, gy - 2.0), p(xl + 2.0, gy + 2.0));
    }
    text_at(s, p(xl - 1.0, 52.0), "10'-0\"", 6.0, 90.0);
    if x.face_beside_c {
        layer(s, "A-WALL");
        line(s, p(258.0, -90.0), p(258.0, 700.0));
    }
    if x.section_c {
        layer(s, "A-ANNO");
        circle(s, p(258.0, 600.0), 18.0);
        text(s, p(254.0, 596.0), "C");
        line(s, p(258.0, 582.0), p(258.0, -60.0));
    }
    if x.rival_2 {
        layer(s, "A-ANNO");
        circle(s, p(500.0, 138.0), 18.0);
        text(s, p(496.0, 134.0), "2");
        line(s, p(482.0, 138.0), p(-60.0, 138.0));
    }
    layer(s, "A-WALL");
    line(s, p(0.0, 0.0), p(360.0, 0.0));
    line(s, p(360.0, 0.0), p(360.0, 120.0));
}

fn one_level(x: Extras) -> Session {
    let mut s = Session::new();
    dimensioned_grid(&mut s, [0.0, 0.0], x);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-600, -600, 1500, 1500]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    s
}

/// The grids of one label `grids.detect` finds on L1: from and to.
fn detected(s: &mut Session, label: &str) -> (Vec<(Value, Value)>, Value) {
    let r = s.execute("grids.detect", &json!({"level": "L1"})).unwrap();
    let l1 = level(&r, "L1").clone();
    let gs = l1["grids"].as_array().unwrap().iter().filter(|g| g["label"] == label).map(|g| (g["from"].clone(), g["to"].clone())).collect();
    (gs, l1)
}

/// The grid lines `model.build` stands up for one label: their x (vertical grids) or y.
fn built(s: &mut Session, label: &str, x: bool) -> Vec<f64> {
    s.execute("model.build", &json!({})).unwrap();
    let tag = format!("grid:{label}");
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| e.common.layer == "3D-Grids" && e.common.xdata.iter().any(|t| t.value == tag))
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some(if x { l.a.x } else { l.a.y }),
            _ => None,
        })
        .collect()
}

#[test]
fn a_long_line_ending_beside_a_bubble_is_not_its_grid() {
    // A building face 18" east of grid C, longer than C's own line, ends beside C's bubble.
    let mut s = one_level(Extras { face_beside_c: true, ..Extras::default() });
    let (c, l1) = detected(&mut s, "C");
    assert_eq!(c, vec![(json!([240.0, -78.0]), json!([240.0, 480.0]))], "grid C on its own line, where the dimensions put it: {l1}");
    assert_eq!(built(&mut s, "C", true), vec![240.0], "the model's grid C");
}

#[test]
fn a_section_mark_carrying_a_grid_letter_does_not_move_the_grid() {
    // A section mark lettered C, its cut line 18" east of grid C and longer than C's line.
    let mut s = one_level(Extras { section_c: true, ..Extras::default() });
    let (c, l1) = detected(&mut s, "C");
    assert_eq!(c, vec![(json!([240.0, -78.0]), json!([240.0, 480.0]))], "the bubble in the grid row is grid C's: {l1}");
    assert!(l1.get("dimensionChecks").is_none(), "the dimensions agree with the grid: {l1}");
    assert_eq!(built(&mut s, "C", true), vec![240.0], "the model's grid C");
}

#[test]
fn two_lines_of_a_grid_label_go_by_the_dimension_strings() {
    // Grids 1 and 2 have no row of three to go by: a second circle labelled 2, its line 18"
    // above grid 2, is settled by the dimension string from grid 1 (10'-0").
    let mut s = one_level(Extras { rival_2: true, ..Extras::default() });
    let (two, l1) = detected(&mut s, "2");
    assert_eq!(two, vec![(json!([-78.0, 120.0]), json!([480.0, 120.0]))], "grid 2 where the dimension from grid 1 puts it: {l1}");
    assert_eq!(built(&mut s, "2", false), vec![120.0], "the model's grid 2");
}

#[test]
fn grid_spacings_off_their_dimension_strings_are_reported() {
    // Grid C drawn 18" east of where the dimensions (10'-0" each) put it.
    let mut s = one_level(Extras { c_x: Some(258.0), ..Extras::default() });
    let (_, l1) = detected(&mut s, "C");
    let checks = l1["dimensionChecks"].as_array().unwrap_or_else(|| panic!("{l1}"));
    let got: Vec<(Value, f64)> = checks.iter().map(|c| (c["grids"].clone(), c["off_in"].as_f64().unwrap())).collect();
    assert_eq!(got, vec![(json!(["B", "C"]), 18.0), (json!(["C", "D"]), -18.0)], "{l1}");
    assert!(checks.iter().all(|c| c["dimension_in"] == json!(120.0) && c["text"] == json!("10'-0\"")), "{l1}");
    // The model's grid carries the same checks.
    let b = s.execute("model.build", &json!({})).unwrap();
    let text = b.to_string();
    assert!(text.contains("dimensionChecks") && text.contains("\"off_in\":18.0"), "{b}");
    // A plan that agrees with its dimensions has none.
    let mut ok = one_level(Extras::default());
    let (_, l1) = detected(&mut ok, "C");
    assert!(l1.get("dimensionChecks").is_none(), "{l1}");
}

#[test]
fn a_grid_the_other_sheets_put_elsewhere_is_reported() {
    // The level's architectural plan draws grid C 18" east; its electrical and mechanical plans
    // (drawn elsewhere, at other origins) agree with each other and the dimensions.
    let mut s = Session::new();
    dimensioned_grid(&mut s, [0.0, 0.0], Extras { c_x: Some(258.0), ..Extras::default() });
    dimensioned_grid(&mut s, [3000.0, 37.0], Extras::default());
    dimensioned_grid(&mut s, [6000.0, -11.0], Extras::default());
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-600, -600, 8000, 1500]}],
            "sheets": [
                {"number": "SA-1", "discipline": "A", "level": "L1", "rect": [-600, -600, 1500, 1500]},
                {"number": "SE-1", "discipline": "E", "level": "L1", "rect": [2400, -600, 4500, 1500]},
                {"number": "SM-1", "discipline": "M", "level": "L1", "rect": [5400, -600, 7500, 1500]}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    let (c, l1) = detected(&mut s, "C");
    assert_eq!(c.len(), 1, "{l1}");
    assert_eq!(l1["plan"], json!(["SA-1"]), "{l1}");
    let others = l1["otherSheets"].as_array().unwrap_or_else(|| panic!("{l1}"));
    assert_eq!(others.len(), 2, "{l1}");
    for o in others {
        assert_eq!(o["off"], json!([{"label": "C", "off_in": 18.0}]), "{l1}");
    }
    assert_eq!(l1["offByOtherSheets"], json!([{"label": "C", "sheets": 2, "off_in": 18.0}]), "{l1}");
}

// ─── fix-grid-bubble-jogged-leader ─────────────────────────────────────────

/// How a test plan draws its jogged grid.
#[derive(Clone, Copy, Default)]
struct Jog {
    /// Grid lines drawn as dashes (separate short lines), else one long line each.
    dashed: bool,
    /// How far grid 2's bubble stands east of its line.
    shift: f64,
    /// The leader from the displaced bubble to its line: none, two lines, or one polyline.
    leader: Leader,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Leader {
    #[default]
    None,
    Lines,
    Polyline,
}

/// Grid line from `a` up to y 480: dashes of 24" with 6" gaps, or one line.
fn grid_run(s: &mut Session, a: [f64; 2], dashed: bool) {
    if !dashed {
        line(s, a, [a[0], 480.0]);
        return;
    }
    let mut y = a[1];
    while y + 24.0 <= 480.0 {
        line(s, [a[0], y], [a[0], y + 24.0]);
        y += 30.0;
    }
}

/// A plan at `o`: vertical grids 1–3 150" apart (x 0, 150, 300) bubbled below (y −96, r 18), grid
/// 2's bubble `j.shift` east of its line and joined to it by `j.leader`; horizontal grids A and B
/// (y 0 and 240) bubbled at the left; a dimension string 12'-6" / 12'-6" across 1–3 at y −140.
fn jogged_grid(s: &mut Session, o: [f64; 2], j: Jog) {
    let p = |x: f64, y: f64| [o[0] + x, o[1] + y];
    layer(s, "S-GRID");
    for (gx, label) in [(0.0, "1"), (150.0, "2"), (300.0, "3")] {
        let bx = if label == "2" { gx + j.shift } else { gx };
        circle(s, p(bx, -96.0), 18.0);
        text(s, p(bx - 4.0, -100.0), label);
        if label == "2" && j.shift != 0.0 {
            // Up from the bubble 12", then across on a slant to the line, which starts there.
            let (a, b, c) = (p(bx, -78.0), p(bx, -66.0), p(gx, -54.0));
            match j.leader {
                Leader::None => {}
                Leader::Lines => {
                    line(s, a, b);
                    line(s, b, c);
                }
                Leader::Polyline => {
                    s.execute("pline", &json!({"vertices": [a, b, c]})).unwrap();
                }
            }
            grid_run(s, c, j.dashed);
        } else {
            grid_run(s, p(gx, -78.0), j.dashed);
        }
    }
    for (gy, label) in [(0.0, "A"), (240.0, "B")] {
        line(s, p(-78.0, gy), p(420.0, gy));
        circle(s, p(-96.0, gy), 18.0);
        text(s, p(-100.0, gy - 4.0), label);
    }
    layer(s, "A-ANNO");
    let y = -140.0;
    line(s, p(-6.0, y), p(306.0, y));
    for gx in [0.0, 150.0, 300.0] {
        line(s, p(gx - 2.0, y - 2.0), p(gx + 2.0, y + 2.0));
    }
    for mid in [75.0, 225.0] {
        text_at(s, p(mid - 10.0, y + 1.0), "12'-6\"", 6.0, 0.0);
    }
    layer(s, "A-WALL");
    line(s, p(0.0, 0.0), p(300.0, 0.0));
    line(s, p(300.0, 0.0), p(300.0, 240.0));
}

fn jogged_level(j: Jog) -> Session {
    let mut s = Session::new();
    jogged_grid(&mut s, [0.0, 0.0], j);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-600, -600, 1500, 1500]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    s
}

/// Grid 2 as detected on L1: the x of its line's two ends, and the level's row.
fn grid_2(s: &mut Session) -> (Vec<(f64, f64)>, Value) {
    let (gs, l1) = detected(s, "2");
    (gs.iter().map(|(a, b)| (a[0].as_f64().unwrap(), b[0].as_f64().unwrap())).collect(), l1)
}

#[test]
fn a_bubble_on_a_jogged_leader_marks_the_line_its_leader_reaches() {
    for (dashed, leader) in [(true, Leader::Lines), (true, Leader::Polyline), (false, Leader::Lines)] {
        let what = format!("dashed {dashed}, leader as {}", if leader == Leader::Lines { "lines" } else { "a polyline" });
        let mut s = jogged_level(Jog { dashed, shift: 24.0, leader });
        let (two, l1) = grid_2(&mut s);
        assert_eq!(two, vec![(150.0, 150.0)], "{what}: grid 2 on the line its leader reaches, not through its bubble: {l1}");
        assert!(l1.get("dimensionChecks").is_none(), "{what}: the spacings agree with 12'-6\": {l1}");
        let g = l1["grids"].as_array().unwrap().iter().find(|g| g["label"] == "2").unwrap();
        assert_eq!(g["bubble"], json!([174.0, -96.0]), "{what}: {l1}");
        assert_eq!(g["bubbleOffset_in"], json!(24.0), "{what}: the bubble reported as displaced: {l1}");
        let a2 = l1["intersections"].as_array().unwrap().iter().find(|x| x["label"] == "A-2").cloned().unwrap_or_default();
        assert_eq!(a2["at"], json!([150.0, 0.0]), "{what}: {l1}");
        assert_eq!(built(&mut s, "2", true), vec![150.0], "{what}: the model's grid 2");
    }
    // A grid whose bubble is on its line reports no offset.
    let mut s = jogged_level(Jog { dashed: true, ..Jog::default() });
    let (two, l1) = grid_2(&mut s);
    assert_eq!(two, vec![(150.0, 150.0)], "{l1}");
    let g = l1["grids"].as_array().unwrap().iter().find(|g| g["label"] == "2").unwrap();
    assert!(g.get("bubbleOffset_in").is_none(), "{l1}");
}

#[test]
fn a_displaced_bubble_without_a_leader_goes_by_the_dimensions_and_the_other_sheets() {
    // The architectural plan's grid 2 bubble stands 24" east with no leader; the dashed line is
    // drawn where the dimensions (12'-6" each side) put it, and the electrical and mechanical
    // plans draw grid 2 there with its bubble on it.
    let mut s = Session::new();
    jogged_grid(&mut s, [0.0, 0.0], Jog { dashed: true, shift: 24.0, leader: Leader::None });
    jogged_grid(&mut s, [3000.0, 37.0], Jog { dashed: true, ..Jog::default() });
    jogged_grid(&mut s, [6000.0, -11.0], Jog { dashed: true, ..Jog::default() });
    let spec = |sheets: bool| {
        let mut v = json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-600, -600, 8000, 1500]}],
            "sheets": [
                {"number": "SA-1", "discipline": "A", "level": "L1", "rect": [-600, -600, 1500, 1500]},
                {"number": "SE-1", "discipline": "E", "level": "L1", "rect": [2400, -600, 4500, 1500]},
                {"number": "SM-1", "discipline": "M", "level": "L1", "rect": [5400, -600, 7500, 1500]}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }});
        if !sheets {
            v["spec"]["sheets"] = json!([{"number": "SA-1", "discipline": "A", "level": "L1", "rect": [-600, -600, 1500, 1500]}]);
        }
        v
    };
    s.execute("bspec.set", &spec(true)).unwrap();
    let (two, l1) = grid_2(&mut s);
    assert_eq!(two, vec![(150.0, 150.0)], "grid 2 on its drawn line: {l1}");
    let g = l1["grids"].as_array().unwrap().iter().find(|g| g["label"] == "2").unwrap();
    assert_eq!(g["bubbleOffset_in"], json!(24.0), "{l1}");
    assert!(l1.get("dimensionChecks").is_none(), "{l1}");
    assert!(l1.get("offByOtherSheets").is_none(), "{l1}");
    // With no other sheet to say so, the line through the bubble is kept and the checks report it.
    s.execute("bspec.set", &spec(false)).unwrap();
    let (two, l1) = grid_2(&mut s);
    assert_eq!(two, vec![(174.0, 174.0)], "{l1}");
    let checks: Vec<f64> = l1["dimensionChecks"].as_array().unwrap_or_else(|| panic!("{l1}")).iter().map(|c| c["off_in"].as_f64().unwrap()).collect();
    assert_eq!(checks, vec![24.0, -24.0], "{l1}");
}

#[test]
fn another_sheet_is_checked_against_the_nearest_copy_of_each_grid() {
    // The level's plan is two architectural views (the floor plan and a partial plan repeating
    // grids 1, 3, A and B 3000" away); its electrical plan agrees with the floor plan. No grid is
    // off: the partial plan's copies are not where the electrical plan puts the grids.
    let mut s = Session::new();
    jogged_grid(&mut s, [0.0, 0.0], Jog { dashed: true, ..Jog::default() });
    grid_floor(&mut s, [3000.0, 0.0], ["1", "3", "A", "B"], false);
    jogged_grid(&mut s, [6000.0, 37.0], Jog { dashed: true, ..Jog::default() });
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-600, -600, 8000, 1500]}],
            "sheets": [
                {"number": "SA-1", "discipline": "A", "level": "L1", "rect": [-600, -600, 1500, 1500]},
                {"number": "SA-2", "discipline": "A", "level": "L1", "rect": [2400, -600, 4500, 1500]},
                {"number": "SE-1", "discipline": "E", "level": "L1", "rect": [5400, -600, 7500, 1500]}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    let (_, l1) = detected(&mut s, "1");
    assert_eq!(l1["plan"], json!(["SA-1", "SA-2"]), "{l1}");
    let others = l1["otherSheets"].as_array().unwrap_or_else(|| panic!("{l1}"));
    assert_eq!(others.len(), 1, "{l1}");
    assert!(others[0].get("note").is_none(), "the electrical plan fits: {l1}");
    assert_eq!(others[0]["off"], json!([]), "{l1}");
}

#[test]
fn the_same_grid_on_two_views_is_no_rival() {
    // Two views side by side on the level's plan, the second 8" higher, so its grids A and B run
    // 8" off the first view's but over its own view only. The first view dimensions A–B; both
    // views keep their grid A.
    let mut s = Session::new();
    jogged_grid(&mut s, [0.0, 0.0], Jog::default());
    jogged_grid(&mut s, [1000.0, 8.0], Jog::default());
    layer(&mut s, "A-ANNO");
    line(&mut s, [-40.0, -6.0], [-40.0, 246.0]);
    for gy in [0.0, 240.0] {
        line(&mut s, [-42.0, gy - 2.0], [-38.0, gy + 2.0]);
    }
    text_at(&mut s, [-41.0, 110.0], "20'-0\"", 6.0, 90.0);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "region": [-600, -600, 2500, 1500]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}]
        }}),
    )
    .unwrap();
    let (a, l1) = detected(&mut s, "A");
    let ys: Vec<f64> = a.iter().map(|(f, _)| f[1].as_f64().unwrap()).collect();
    assert_eq!(ys, vec![0.0, 8.0], "{l1}");
}
