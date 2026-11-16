//! Q6696: a casework, appliance or furniture object placed with `bim.layout.object` is a model
//! element of its kind — casework (the cabinets trade) or furniture, with its tag, source, level
//! and provenance — counted in `bim.tree`, found by `bim.props.find`, a row of the BIM view's
//! Cabinets and Furniture switches, taken off, exported and kept through every build as a hand
//! copy. Layout objects an older CADaddy placed as bare boxes are promoted on opening. A made-up
//! one-level model only.

use crate::helper::{hooks, scratch, serial};
use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop, Props, Source};
use cadaddy_engine::doc::{Common, Drawing, Entity, EntityKind, Handle, Line, Mesh, MeshFace, RawTag, Space};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
}

/// Two 20' x 10' rooms of 6" walls side by side (feet; the drawing is in inches).
fn plan() -> Drawing {
    let mut d = Drawing::new_imperial();
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    for x0 in [0.0, 20.0] {
        let o = [((0., 0.), (20., 0.)), ((20., 0.), (20., 10.)), ((20., 10.), (0., 10.)), ((0., 10.), (0., 0.))];
        let i = [((0.5, 0.5), (19.5, 0.5)), ((19.5, 0.5), (19.5, 9.5)), ((19.5, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))];
        for ((ax, ay), (bx, by)) in o.into_iter().chain(i) {
            push(&mut d, "A-WALL", EntityKind::Line(Line { a: p((ax + x0, ay)), b: p((bx + x0, by)) }));
        }
    }
    d
}

fn built() -> Session {
    let mut s = Session::empty();
    s.open_drawing(plan(), "Sample Floor Plan", None);
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// `bim.tree`'s total and the count of each category (all levels).
fn tree(s: &mut Session) -> (u64, std::collections::BTreeMap<String, u64>) {
    let t = s.execute("bim.tree", &json!({})).expect("tree");
    let mut cats = std::collections::BTreeMap::new();
    for lv in t["levels"].as_array().into_iter().flatten() {
        for tr in lv["trades"].as_array().into_iter().flatten() {
            for c in tr["categories"].as_array().into_iter().flatten() {
                *cats.entry(c["name"].as_str().unwrap_or_default().to_string()).or_insert(0) += c["count"].as_u64().unwrap_or(0);
            }
        }
    }
    (t["total"].as_u64().unwrap_or(0), cats)
}

fn cat(c: &std::collections::BTreeMap<String, u64>, name: &str) -> u64 {
    c.get(name).copied().unwrap_or(0)
}

fn found(s: &mut Session, p: Value) -> usize {
    let r = s.execute("bim.props.find", &p).unwrap_or_else(|e| panic!("find {p}: {e}"));
    r["handles"].as_array().map_or(0, Vec::len)
}

/// Objects tagged as layout objects (their `CADADDY_CASEWORK` data), wherever they are.
fn layout_objects(s: &Session) -> usize {
    let d = s.doc().expect("doc");
    d.model.iter().filter(|e| e.common.xdata.iter().any(|t| t.code == 1001 && t.value == "CADADDY_CASEWORK")).count()
}

#[test]
fn a_layout_object_is_a_model_element_counted_viewed_taken_off_exported_and_kept() {
    let _g = serial();
    let mut s = built();
    let (total0, cats0) = tree(&mut s);
    assert_eq!((cat(&cats0, "Casework"), cat(&cats0, "Furniture")), (0, 0), "{cats0:?}");
    // Two cabinets-trade objects (a base cabinet and an appliance) and two pieces of furniture
    // (a bed and a TV, a furniture word of the rules data).
    let objects = [
        ("base_cabinet", "BX-3", [24.0, 6.0, 0.0, 42.0, 30.0, 34.5], "casework"),
        ("refrigerator", "REF-1", [60.0, 6.0, 0.0, 90.0, 36.0, 70.0], "casework"),
        ("bed", "BED-1", [120.0, 40.0, 0.0, 180.0, 120.0, 24.0], "furniture"),
        ("tv", "TV-1", [300.0, 6.0, 30.0, 340.0, 10.0, 60.0], "furniture"),
    ];
    let mut handles = Vec::new();
    for (kind, tag, b, part) in objects {
        let r = s
            .execute("bim.layout.object", &json!({"kind": kind, "tag": tag, "level": "L1", "box": b, "source": "made-up elevation"}))
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!(r["part"], part, "{kind}: {r}");
        assert_eq!(r["level"], "L1", "{r}");
        assert_eq!(r["kept"], true, "kept through builds as a hand copy: {r}");
        handles.push(r["handle"].as_str().unwrap_or_default().to_string());
    }

    // bim.tree counts every one, under its own trade.
    let (total, cats) = tree(&mut s);
    assert_eq!(total, total0 + 4, "{cats:?}");
    assert_eq!((cat(&cats, "Casework"), cat(&cats, "Furniture")), (2, 2), "{cats:?}");
    // bim.props.find finds them by their element kind and by their own kind.
    assert_eq!(found(&mut s, json!({"kind": "casework"})), 2);
    assert_eq!(found(&mut s, json!({"kind": "furniture"})), 2);
    assert_eq!(found(&mut s, json!({"kind": "casework", "where": {"kind": "base_cabinet"}})), 1);
    // Each carries its tag, source, level, size and provenance.
    let p = s.execute("bim.props.get", &json!({"handle": handles[0]})).expect("props");
    let pr = &p["elements"][0]["props"];
    assert_eq!(pr["type_mark"]["value"], "BX-3", "{pr}");
    assert_eq!(pr["level"]["value"], "L1", "{pr}");
    assert_eq!(pr["width"]["value"].as_f64(), Some(18.0), "{pr}");
    assert_eq!(pr["top_height"]["value"].as_f64(), Some(34.5), "{pr}");
    assert_eq!(pr["source_document"]["value"], "made-up elevation", "{pr}");
    let el = s.execute("bim.element", &json!({"handle": handles[2]})).expect("element");
    assert_eq!(el["trade"], "furniture", "{el}");
    {
        let d = s.doc().expect("doc");
        let e = d.model.get(Handle::parse_hex(&handles[1]).expect("hex")).expect("fridge");
        assert!(e.common.xdata.iter().any(|t| t.value == "status:drawn"), "provenance: {:?}", e.common.xdata);
    }
    // The BIM view's switches show them.
    let t = s.execute("bim.trades", &json!({})).expect("trades");
    let row = |k: &str| t["trades"].as_array().into_iter().flatten().find(|r| r["trade"] == json!(k)).map(|r| r["count"].clone());
    assert_eq!((row("cabinets"), row("furniture")), (Some(json!(2)), Some(json!(2))), "{t}");
    // The takeoff takes them off, each on its own trade's lines.
    let tk = s.execute("bim.takeoff", &json!({"keep": false})).expect("takeoff");
    let lines = tk["lines"].as_array().cloned().unwrap_or_default();
    let qty = |trade: &str| lines.iter().filter(|l| l["trade"] == json!(trade)).map(|l| l["qty"].as_f64().unwrap_or(0.0)).sum::<f64>();
    assert_eq!((qty("cabinets"), qty("furniture")), (2.0, 2.0), "{tk}");
    // The level's AR export carries the cabinets.
    let dir = scratch("layout-objects-ar");
    let ar = s
        .execute("bim.export.ar", &json!({"level": "L1", "formats": ["glb"], "path": dir.join("l1").to_string_lossy(), "anchor": {"name": "origin", "at": [0, 0]}, "small": true}))
        .unwrap_or_else(|e| panic!("ar: {e}"));
    assert!(ar["kinds"].to_string().to_ascii_lowercase().contains("casework"), "{}", ar["kinds"]);

    // Every build keeps them, once each, still elements.
    for p in [json!({"force": true}), json!({"parts": ["walls"]}), json!({"force": true})] {
        s.execute("model.build", &p).unwrap_or_else(|e| panic!("model.build {p}: {e}"));
        assert_eq!(layout_objects(&s), 4, "after model.build {p}");
        let (total, cats) = tree(&mut s);
        assert_eq!((cat(&cats, "Casework"), cat(&cats, "Furniture")), (2, 2), "after model.build {p}: {cats:?}");
        assert_eq!(total, total0 + 4, "after model.build {p}");
    }
}

/// A box mesh, inches.
fn box_mesh(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let v = |x: f64, y: f64, z: f64| Vec3 { x, y, z };
    let vertices = vec![
        v(lo[0], lo[1], lo[2]),
        v(hi[0], lo[1], lo[2]),
        v(hi[0], hi[1], lo[2]),
        v(lo[0], hi[1], lo[2]),
        v(lo[0], lo[1], hi[2]),
        v(hi[0], lo[1], hi[2]),
        v(hi[0], hi[1], hi[2]),
        v(lo[0], hi[1], hi[2]),
    ];
    let f = |a: [u32; 4]| MeshFace { v: a.to_vec(), hidden: 0 };
    Mesh {
        vertices,
        faces: vec![f([0, 3, 2, 1]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])],
        ..Mesh::default()
    }
}

/// A layout object as an older CADaddy placed it: a bare box with its casework data.
fn old_object(d: &mut Drawing, kind: &str, tag: &str, lo: [f64; 3], hi: [f64; 3]) {
    let mut x = vec![RawTag { code: 1001, value: "CADADDY_CASEWORK".into() }];
    for v in [format!("object:{kind}:{tag}"), tag.into(), kind.into(), "document".into(), "made-up submittal".into()] {
        x.push(RawTag { code: 1000, value: v });
    }
    let mut store = Props::default();
    store.set("kind", Prop::new(kind.to_string(), Source::user()));
    store.set("level", Prop::new("L1".to_string(), Source::user()));
    store.set("tag", Prop::new(tag.to_string(), Source::user()));
    let xdata = props::write(&x, &store);
    d.add(&Space::Model, Common { layer: "A-FURN-CASEWORK".into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(box_mesh(lo, hi)))
        .expect("old object");
}

#[test]
fn layout_objects_an_older_cadaddy_placed_are_promoted_on_opening() {
    let _g = serial();
    hooks();
    let mut s = built();
    {
        let d = s.doc_mut().expect("doc");
        old_object(d, "vanity", "V-1", [24.0, 6.0, 0.0], [54.0, 27.0, 34.0]);
        old_object(d, "dresser", "DR-1", [120.0, 6.0, 0.0], [180.0, 26.0, 36.0]);
    }
    // As they were: boxes the model doesn't count.
    let (total0, cats0) = tree(&mut s);
    assert_eq!((cat(&cats0, "Casework"), cat(&cats0, "Furniture")), (0, 0), "{cats0:?}");
    let path = scratch("layout-objects-open").join("Older Model.cdy");
    let bytes = cadaddy_io::write(s.doc().expect("doc"), "Older Model.cdy").expect("write");
    std::fs::write(&path, bytes).expect("save");

    let mut s2 = Session::empty();
    s2.execute("open", &json!({"path": path.to_string_lossy()})).expect("open");
    let (total, cats) = tree(&mut s2);
    assert_eq!((cat(&cats, "Casework"), cat(&cats, "Furniture")), (1, 1), "{cats:?}");
    assert_eq!(total, total0 + 2);
    assert_eq!(found(&mut s2, json!({"kind": "casework", "where": {"type_mark": "V-1"}})), 1);
    // Kept through builds as a hand copy: recorded as added items.
    let listed = s2.execute("override.list", &json!({"kind": "add"})).expect("overrides");
    assert_eq!(listed["overrides"].as_array().map(Vec::len), Some(2), "{listed}");
    s2.execute("model.build", &json!({"force": true})).expect("rebuild");
    assert_eq!(layout_objects(&s2), 2);
    let (_, cats) = tree(&mut s2);
    assert_eq!((cat(&cats, "Casework"), cat(&cats, "Furniture")), (1, 1), "after the rebuild: {cats:?}");

    // A spec changed since (a second level, 10 ft up): an object on it stands on its floor (the
    // levels are read again, never an older copy's).
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "L2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]},
        ],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
    });
    s2.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    let r = s2
        .execute("bim.layout.object", &json!({"kind": "vanity", "tag": "V-2", "level": "L2", "box": [24.0, 6.0, 120.0, 54.0, 27.0, 154.0]}))
        .expect("object on L2");
    let p = s2.execute("bim.props.get", &json!({"handle": r["handle"]})).expect("props");
    let pr = &p["elements"][0]["props"];
    assert_eq!((pr["mount_height"]["value"].as_f64(), pr["top_height"]["value"].as_f64()), (Some(0.0), Some(34.0)), "{pr}");
}

#[test]
fn many_objects_are_placed_in_one_call_and_one_bad_object_places_none() {
    let _g = serial();
    let mut s = built();
    let (total0, _) = tree(&mut s);
    let objects: Vec<Value> = (0..30)
        .map(|k| {
            let x = 24.0 + f64::from(k) * 6.0;
            let kind = ["upper_cabinet", "dishwasher", "nightstand"][usize::try_from(k).unwrap_or(0) % 3];
            json!({"kind": kind, "tag": format!("M{k}"), "level": "L1", "box": [x, 40.0, 0.0, x + 5.0, 60.0, 30.0]})
        })
        .collect();
    let r = s.execute("bim.layout.object", &json!({"objects": objects})).expect("batch");
    assert_eq!(r["count"], 30, "{r}");
    assert_eq!(r["kept"], 30, "{r}");
    assert_eq!((r["by_part"]["casework"].as_u64(), r["by_part"]["furniture"].as_u64()), (Some(20), Some(10)), "{r}");
    let (total, cats) = tree(&mut s);
    assert_eq!(total, total0 + 30);
    assert_eq!((cat(&cats, "Casework"), cat(&cats, "Furniture")), (20, 10), "{cats:?}");
    // Read whole before any is placed: a bad box in the list places nothing; hostile lists are refused.
    let bad = json!({"objects": [{"kind": "vanity", "box": [0, 0, 0, 10, 10, 10]}, {"kind": "vanity", "box": [0, 0, 0, -1, 1, 1]}]});
    let e = s.execute("bim.layout.object", &bad).unwrap_err().to_string();
    assert!(e.contains("objects[1]"), "{e}");
    let too_many = json!({"objects": vec![json!({"kind": "vanity", "box": [0, 0, 0, 1, 1, 1]}); 5001]});
    for p in [json!({"objects": []}), json!({"objects": "vanity"}), too_many] {
        assert!(s.execute("bim.layout.object", &p).is_err(), "refused");
    }
    assert_eq!(tree(&mut s).0, total0 + 30, "nothing more placed");
}
