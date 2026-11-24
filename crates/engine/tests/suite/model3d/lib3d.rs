//! The 3D furniture and fixture library: every model has a 3D body with extents, standing at its
//! mounting height, and a 2D plan view; placing one defines its block at the drawing's units, and
//! placed 2D symbols get their 3D twins at mounting height, once.

use cadaddy_engine::Session;
use cadaddy_engine::doc::library::models3d;
use cadaddy_engine::doc::{EntityKind, Handle};
use serde_json::{Value, json};

/// Z range and plan extents of a list of 3DFACEs.
fn body_extents(es: &[cadaddy_engine::doc::Entity]) -> (f64, f64, f64, f64) {
    let (mut z0, mut z1, mut w, mut d) = (f64::INFINITY, f64::NEG_INFINITY, (f64::INFINITY, f64::NEG_INFINITY), (f64::INFINITY, f64::NEG_INFINITY));
    for e in es {
        let EntityKind::Face3d(f) = &e.kind else { panic!("the body is 3DFACEs: {:?}", e.kind) };
        for c in f.corners {
            z0 = z0.min(c.z);
            z1 = z1.max(c.z);
            w = (w.0.min(c.x), w.1.max(c.x));
            d = (d.0.min(c.y), d.1.max(c.y));
        }
    }
    (z0, z1, w.1 - w.0, d.1 - d.0)
}

#[test]
fn every_model_has_a_body_with_extents_a_mounting_height_and_a_plan_view() {
    let all = models3d::models();
    assert!(all.len() >= 30, "{}", all.len());
    for cat in ["Furniture", "Plumbing fixtures", "Doors and windows", "Lighting", "Power and devices"] {
        assert!(all.iter().any(|m| m.category == cat), "{cat}");
    }
    for m in all {
        let body = m.body();
        assert!(!body.is_empty(), "{}: no body", m.name);
        let (z0, z1, w, d) = body_extents(&body);
        assert!(m.mount_in >= 0.0 && m.mount_in < 120.0, "{}: mounting height {}", m.name, m.mount_in);
        // The body stands on its mounting height.
        assert!((z0 - m.mount_in).abs() < 1e-9, "{}: bottom {z0} vs mount {}", m.name, m.mount_in);
        assert!(z1 > z0 && w > 0.0 && d > 0.0, "{}: flat body", m.name);
        assert!(w < 120.0 && d < 120.0 && z1 - z0 < 100.0, "{}: implausible size {w}×{d}×{}", m.name, z1 - z0);
        let plan = m.plan();
        assert!(!plan.is_empty(), "{}: no plan view", m.name);
        for e in &plan {
            let b = cadaddy_engine::doc::entity_bounds(&cadaddy_engine::doc::Drawing::default(), e, 0);
            assert!(!b.is_empty(), "{}: empty plan object", m.name);
            assert!(!matches!(e.kind, EntityKind::Face3d(_)), "{}: plan view is 2D", m.name);
        }
    }
}

fn h(v: &Value) -> Handle {
    Handle(u64::from_str_radix(v["handle"].as_str().unwrap(), 16).unwrap())
}

#[test]
fn placing_defines_the_block_at_the_drawing_units() {
    let mut s = Session::new();
    let r = s.execute("models3d.place", &json!({"name": "m3_desk", "at": [100, 50], "rotation": 90})).unwrap();
    assert_eq!(r["block"], "M3_DESK");
    let d = s.doc().unwrap();
    let EntityKind::Insert(i) = &d.entity(h(&r)).unwrap().kind else { panic!() };
    assert_eq!((i.scale.x, i.rotation.to_degrees().round()), (1.0, 90.0));
    let blk = d.block("M3_DESK").unwrap();
    assert!(blk.entities.iter().any(|e| matches!(e.kind, EntityKind::Face3d(_))));
    assert!(blk.entities.iter().any(|e| matches!(e.kind, EntityKind::LwPolyline(_))));
    // A metric drawing places it in millimetres.
    let mut m = Session::new();
    m.execute("setvar", &json!({"name": "INSUNITS", "value": 4})).unwrap();
    let r = m.execute("models3d.place", &json!({"name": "M3_BED_QUEEN", "at": [0, 0, 3000]})).unwrap();
    let EntityKind::Insert(i) = &m.doc().unwrap().entity(h(&r)).unwrap().kind else { panic!() };
    assert_eq!((i.scale.x, i.insert.z), (25.4, 3000.0));
    // The list.
    let l = s.execute("models3d.list", &json!({"query": "toilet"})).unwrap();
    assert_eq!(l["models"][0]["name"], "M3_WATER_CLOSET");
    assert_eq!(l["models"][0]["twinOf"], "PL_WATER_CLOSET");
    assert_eq!(s.execute("models3d.list", &json!({"category": "Lighting"})).unwrap()["models"].as_array().unwrap().len(), 6);
    // Hostile.
    for bad in [json!({"name": "NOPE", "at": [0, 0]}), json!({"name": "M3_DESK"}), json!({"name": "M3_DESK", "at": ["x", 0]})] {
        assert!(s.execute("models3d.place", &bad).is_err(), "{bad}");
    }
}

#[test]
fn placed_symbols_get_their_3d_twins_once() {
    let mut s = Session::new();
    s.execute("symbol", &json!({"name": "PL_WATER_CLOSET", "at": [0, 0]})).unwrap();
    s.execute("symbol", &json!({"name": "EL_RECEPTACLE_DUPLEX", "at": [50, 0], "rotation": 180})).unwrap();
    s.execute("symbol", &json!({"name": "PL_GATE_VALVE", "at": [90, 0]})).unwrap();
    let r = s.execute("models3d.twins", &json!({})).unwrap();
    assert_eq!(r["added"], 2, "{r}");
    let d = s.doc().unwrap();
    let twins: Vec<_> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.ends_with("_BODY") => Some(i.clone()),
            _ => None,
        })
        .collect();
    let rec = twins.iter().find(|i| i.block == "M3_RECEPTACLE_BODY").unwrap();
    assert_eq!((rec.insert.x, rec.rotation.to_degrees().round()), (50.0, 180.0));
    // The plate is centred 18" above the floor.
    let body = d.block("M3_RECEPTACLE_BODY").unwrap();
    assert!(body.entities.iter().all(|e| matches!(e.kind, EntityKind::Face3d(_))), "the twin is the body only");
    let (z0, z1, _, _) = body_extents(&body.entities.iter().map(|e| (**e).clone()).collect::<Vec<_>>());
    assert!(((z0 + z1) / 2.0 - 18.0).abs() < 1e-9, "{z0}..{z1}");
    // Again: nothing more.
    assert_eq!(s.execute("models3d.twins", &json!({})).unwrap()["added"], 0);
    // Undo removes the twins in one step.
    s.execute("undo", &json!({})).unwrap();
    s.execute("undo", &json!({})).unwrap();
    assert!(!s.doc().unwrap().model.iter().any(|e| matches!(&e.kind, EntityKind::Insert(i) if i.block.ends_with("_BODY"))));
}

/// The box of a list of 3DFACEs: (min, max) of x, y and z.
fn body_box(es: &[cadaddy_engine::doc::Entity]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for e in es {
        let EntityKind::Face3d(f) = &e.kind else { continue };
        for c in f.corners {
            for (i, v) in [c.x, c.y, c.z].into_iter().enumerate() {
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
    }
    (lo, hi)
}

/// The plan view's footprint: (min x, min y, max x, max y) of the 2D objects.
fn plan_box(es: &[cadaddy_engine::doc::Entity]) -> [f64; 4] {
    let d = cadaddy_engine::doc::Drawing::default();
    let mut b = cadaddy_geom::Bounds2::EMPTY;
    for e in es.iter().filter(|e| !matches!(e.kind, EntityKind::Face3d(_))) {
        b = b.union(&cadaddy_engine::doc::entity_bounds(&d, e, 0));
    }
    [b.min.x, b.min.y, b.max.x, b.max.y]
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// The plan footprint equals the body's footprint.
fn same_footprint(es: &[cadaddy_engine::doc::Entity]) -> bool {
    let (lo, hi) = body_box(es);
    let p = plan_box(es);
    close(p[0], lo[0]) && close(p[1], lo[1]) && close(p[2], hi[0]) && close(p[3], hi[1])
}

#[test]
fn sized_models_are_their_own_blocks_at_the_exact_size() {
    let mut s = Session::new();
    // (model, size asked, block, body width × depth × height, bottom = mounting height).
    let cases = [
        ("M3_DOOR_36", json!({"size": {"width": 30, "height": 80}}), "M3_DOOR_36_30X80", [30.0, 31.0, 80.0], 0.0),
        ("M3_WINDOW_36", json!({"width": 48, "height": 60}), "M3_WINDOW_36_48X60", [48.0, 4.0, 60.0], 36.0),
        ("M3_DESK", json!({"size": {"width": 72, "depth": 30}}), "M3_DESK_72X30X30", [72.0, 30.0, 30.0], 0.0),
    ];
    for (name, size, block, [w, dp, ht], mount) in cases {
        let mut p = json!({"name": name, "at": [0, 0]});
        for (k, v) in size.as_object().unwrap() {
            p[k] = v.clone();
        }
        let r = s.execute("models3d.place", &p).unwrap();
        assert_eq!(r["block"], block, "{r}");
        assert!(r.get("warnings").is_none(), "the sizes are its parameters: {r}");
        let d = s.doc().unwrap();
        let EntityKind::Insert(i) = &d.entity(h(&r)).unwrap().kind else { panic!() };
        assert_eq!(i.block, block);
        let es: Vec<_> = d.block(block).unwrap().entities.iter().map(|e| (**e).clone()).collect();
        let (lo, hi) = body_box(&es);
        let ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        assert!(close(ext[0], w) && close(ext[1], dp) && close(ext[2], ht), "{block}: body {ext:?}, asked {w}×{dp}×{ht}");
        assert!(close(lo[2], mount), "{block}: bottom {} vs mount {mount}", lo[2]);
        assert!(same_footprint(&es), "{block}: plan {:?} vs body {lo:?}..{hi:?}", plan_box(&es));
        // The model's own size names, as asked.
        let asked = size.get("size").unwrap_or(&size);
        for (k, v) in asked.as_object().unwrap() {
            assert_eq!(r["size"][k].as_f64(), v.as_f64(), "{r}");
        }
    }
    // The 30×80 door's leaf is 26 wide and 78 tall inside its frame.
    let door = s.doc().unwrap().block("M3_DOOR_36_30X80").unwrap();
    let leaf = door.entities.iter().find_map(|e| match &e.kind {
        EntityKind::Arc(a) => Some(a.radius),
        _ => None,
    });
    assert_eq!(leaf, Some(26.0));
    // The default size is still today's block, and a sized placement never changes it.
    let r = s.execute("models3d.place", &json!({"name": "M3_DESK", "at": [200, 0]})).unwrap();
    assert_eq!((r["block"].as_str(), r["size"].clone()), (Some("M3_DESK"), json!({"width": 60.0, "depth": 30.0, "height": 30.0})));
    let desk = s.doc().unwrap().block("M3_DESK").unwrap().entities.iter().map(|e| (**e).clone()).collect::<Vec<_>>();
    assert_eq!(desk.len(), models3d::model("M3_DESK").unwrap().entities().len());
    let (lo, hi) = body_box(&desk);
    assert!(close(hi[0] - lo[0], 60.0) && close(hi[1] - lo[1], 30.0) && close(hi[2] - lo[2], 30.0), "{lo:?}..{hi:?}");
    // The same size again shares its block; another size is another block.
    assert_eq!(s.execute("models3d.place", &json!({"name": "M3_DESK", "at": [0, 100], "width": 72})).unwrap()["block"], "M3_DESK_72X30X30");
    assert_eq!(s.execute("models3d.place", &json!({"name": "M3_DESK", "at": [0, 200], "width": 66})).unwrap()["block"], "M3_DESK_66X30X30");
    let blocks: Vec<String> = s.doc().unwrap().blocks.keys().filter(|b| b.starts_with("M3_DESK")).cloned().collect();
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    // Out of range, not a number, not one of its sizes, a fixed-size model: guiding errors.
    for (bad, says) in [
        (json!({"name": "M3_DESK", "at": [0, 0], "width": 500}), "from 36 to 96 inches"),
        (json!({"name": "M3_DESK", "at": [0, 0], "size": {"width": "wide"}}), "a size in inches"),
        (json!({"name": "M3_DESK", "at": [0, 0], "size": {"colour": 3}}), "its sizes are width, depth, height"),
        (json!({"name": "M3_DESK", "at": [0, 0], "size": 72}), "`size` is"),
        (json!({"name": "M3_RECEPTACLE", "at": [0, 0], "size": {"width": 3}}), "one fixed size"),
    ] {
        let e = s.execute("models3d.place", &bad).unwrap_err().to_string();
        assert!(e.contains(says), "{bad}: {e}");
    }
    // The list names each model's sizes with their defaults and ranges.
    let l = s.execute("models3d.list", &json!({"query": "desk"})).unwrap();
    assert_eq!(l["models"][0]["sizes"][0], json!({"name": "width", "default": 60.0, "min": 36.0, "max": 96.0}));
    let l = s.execute("models3d.list", &json!({"query": "door"})).unwrap();
    assert_eq!(l["models"][0]["sizes"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["width", "height"]);
    assert!(l["models"][0]["sizes"][0]["about"].as_str().unwrap().contains("frame"));
    let l = s.execute("models3d.list", &json!({"query": "troffer 2x4"})).unwrap();
    assert_eq!(l["models"][0]["sizes"][1]["name"], "length");
    let l = s.execute("models3d.list", &json!({"query": "duplex"})).unwrap();
    assert_eq!(l["models"][0]["sizes"], json!([]));
}

#[test]
fn every_model_plan_matches_its_body_at_every_size() {
    for m in models3d::models() {
        let lo: Vec<(&str, f64)> = m.params.iter().map(|p| (p.name, p.min)).collect();
        let hi: Vec<(&str, f64)> = m.params.iter().map(|p| (p.name, p.max)).collect();
        for size in [m.default_size(), m.size(&lo).unwrap(), m.size(&hi).unwrap()] {
            let es = m.entities_sized(size);
            assert!(same_footprint(&es), "{} at {size:?}: plan {:?} vs body {:?}", m.name, plan_box(&es), body_box(&es));
            let (b0, b1) = body_box(&es);
            assert!(close(b0[2], m.mount_in), "{} at {size:?}: bottom {}", m.name, b0[2]);
            // Each size sets its own axis of the body exactly.
            for p in m.params {
                let ext = match p.axis {
                    models3d::Axis::Width => b1[0] - b0[0],
                    models3d::Axis::Depth if m.name == "M3_DOOR_36" => continue,
                    models3d::Axis::Depth => b1[1] - b0[1],
                    models3d::Axis::Height => b1[2] - b0[2],
                };
                let want = match p.axis {
                    models3d::Axis::Width => size.w,
                    models3d::Axis::Depth => size.d,
                    models3d::Axis::Height => size.h,
                };
                assert!(close(ext, want), "{} {} at {size:?}: body {ext}", m.name, p.name);
            }
        }
    }
}

#[test]
fn stacked_floor_symbols_each_get_their_twin() {
    let mut s = Session::new();
    // The same receptacle symbol on two stacked floors: at (50, 0, 0) and (50, 0, 120).
    s.execute("symbol", &json!({"name": "EL_RECEPTACLE_DUPLEX", "at": [50, 0]})).unwrap();
    let up = h(&s.execute("symbol", &json!({"name": "EL_RECEPTACLE_DUPLEX", "at": [50, 0]})).unwrap());
    s.doc_mut()
        .unwrap()
        .modify_entity(up, |e| {
            if let EntityKind::Insert(i) = &mut e.kind {
                i.insert.z = 120.0;
            }
        })
        .unwrap();
    let r = s.execute("models3d.twins", &json!({})).unwrap();
    assert_eq!(r["added"], 2, "{r}");
    let d = s.doc().unwrap();
    let body = d.block("M3_RECEPTACLE_BODY").unwrap().entities.iter().map(|e| (**e).clone()).collect::<Vec<_>>();
    let (lo, _) = body_box(&body);
    let mut lowest: Vec<f64> = r["twins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let EntityKind::Insert(i) = &d.entity(Handle(u64::from_str_radix(t.as_str().unwrap(), 16).unwrap())).unwrap().kind else { panic!() };
            assert_eq!((i.block.as_str(), i.insert.x, i.insert.y), ("M3_RECEPTACLE_BODY", 50.0, 0.0));
            i.insert.z + lo[2] * i.scale.z
        })
        .collect();
    lowest.sort_by(f64::total_cmp);
    assert_eq!(lowest, [15.75, 120.0 + 15.75]);
    // Again: each floor already has its twin.
    assert_eq!(s.execute("models3d.twins", &json!({})).unwrap()["added"], 0);
}
