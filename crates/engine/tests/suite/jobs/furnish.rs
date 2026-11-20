//! FURNISH: 2D furniture on a synthetic plan matched to 3D library models by name and by size,
//! placed where and as turned as the plan draws them; unmatched ones reported.

use cadaddy_doc::EntityKind;
use cadaddy_engine::Session;
use cadaddy_geom::Vec2;
use serde_json::{Value, json};

fn block(s: &mut Session, name: &str, pts: &[[f64; 2]]) {
    let h = s.execute("pline", &json!({"vertices": pts, "closed": true})).unwrap()["handle"].as_str().unwrap().to_string();
    s.execute("block", &json!({"name": name, "base": [0, 0], "handles": [h], "keep": "delete"})).unwrap();
}

fn outline(s: &mut Session, layer: &str, center: [f64; 2], w: f64, d: f64, deg: f64) -> String {
    let (c, sn) = (deg.to_radians().cos(), deg.to_radians().sin());
    let p = |x: f64, y: f64| json!([center[0] + x * c - y * sn, center[1] + x * sn + y * c]);
    s.execute("layer.new", &json!({"name": layer, "current": true})).ok();
    s.execute("layer.current", &json!({"name": layer})).ok();
    s.execute("pline", &json!({"vertices": [p(-w / 2.0, -d / 2.0), p(w / 2.0, -d / 2.0), p(w / 2.0, d / 2.0), p(-w / 2.0, d / 2.0)], "closed": true}))
        .unwrap()["handle"]
        .as_str()
        .unwrap()
        .to_string()
}

fn placed<'a>(r: &'a Value, model: &str) -> &'a Value {
    r["placed"].as_array().unwrap().iter().find(|p| p["model"] == model).unwrap_or_else(|| panic!("{model} not placed: {r}"))
}

#[test]
fn blocks_match_by_name_and_outlines_by_size() {
    let mut s = Session::new();
    // A queen bed drawn as the library draws it (back at Y 0, extending down), placed turned 90°.
    block(&mut s, "BED-QUEEN", &[[-30.0, -80.0], [30.0, -80.0], [30.0, 0.0], [-30.0, 0.0]]);
    s.execute("insert", &json!({"name": "BED-QUEEN", "at": [200, 100], "rotation": 90})).unwrap();
    // A toilet block drawn centred on its own box.
    block(&mut s, "TOILET-1", &[[-10.0, -14.0], [10.0, -14.0], [10.0, 14.0], [-10.0, 14.0]]);
    s.execute("insert", &json!({"name": "TOILET-1", "at": [400, 50]})).unwrap();
    // A desk outline 60 × 30 turned 30°, and a 10 × 10 box nothing matches.
    let desk = outline(&mut s, "A-FURN", [100.0, 300.0], 60.0, 30.0, 30.0);
    let odd = outline(&mut s, "A-FURN", [300.0, 300.0], 10.0, 10.0, 0.0);
    let r = s.execute("furnish", &json!({})).unwrap();
    let bed = placed(&r, "M3_BED_QUEEN");
    assert_eq!(bed["by"], "name");
    assert!((bed["rotation"].as_f64().unwrap() - 90.0).abs() < 1e-6, "{bed}");
    // The model's plan centre (0, −40) lands on the bed's centre: (240, 100).
    let at = Vec2::new(bed["at"][0].as_f64().unwrap(), bed["at"][1].as_f64().unwrap());
    assert!((at + Vec2::new(0.0, -40.0).rotate(90f64.to_radians())).dist(Vec2::new(240.0, 100.0)) < 1e-6, "{at:?}");
    assert_eq!(placed(&r, "M3_WATER_CLOSET")["by"], "name");
    let d = placed(&r, "M3_DESK");
    assert_eq!((d["by"].clone(), d["source"].clone()), (json!("size"), json!(desk)));
    let rot = d["rotation"].as_f64().unwrap();
    assert!((rot - 30.0).abs() < 1e-6 || (rot - 210.0).abs() < 1e-6, "{rot}");
    let un = r["unmatched"].as_array().unwrap();
    assert_eq!(un.len(), 1, "{r}");
    assert_eq!(un[0]["source"], json!(odd));
    // The models are in the drawing, on their sources' layers, tagged.
    let placed_inserts: Vec<_> =
        s.doc().unwrap().model.iter().filter(|e| matches!(&e.kind, EntityKind::Insert(i) if i.block.starts_with("M3_"))).cloned().collect();
    assert_eq!(placed_inserts.len(), 3);
    assert!(placed_inserts.iter().all(|e| e.common.xdata.iter().any(|t| t.value == "CADADDY_FURNISH")));
    // Again: nothing new to place.
    let again = s.execute("furnish", &json!({})).unwrap();
    assert_eq!(again["placed"].as_array().unwrap().len(), 0, "{again}");
}

#[test]
fn an_outlines_back_faces_the_wall_and_reporting_places_nothing() {
    let mut s = Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("line", &json!({"points": [[0, 112], [200, 112]]})).unwrap();
    // A bookcase 36 × 12 against the wall above it.
    outline(&mut s, "A-CASEWORK", [100.0, 105.0], 36.0, 12.0, 0.0);
    let r = s.execute("furnish", &json!({"place": false})).unwrap();
    let b = placed(&r, "M3_BOOKCASE");
    // Its back (+Y) toward the wall: not turned.
    assert!(b["rotation"].as_f64().unwrap().abs() < 1e-6 || (b["rotation"].as_f64().unwrap() - 360.0).abs() < 1e-6, "{b}");
    assert!(b.get("handle").is_none());
    assert!(s.doc().unwrap().model.iter().all(|e| !matches!(&e.kind, EntityKind::Insert(_))), "place: false places nothing");
    // The wall below instead: turned half round.
    let mut t = Session::new();
    t.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    t.execute("line", &json!({"points": [[0, 98], [200, 98]]})).unwrap();
    outline(&mut t, "A-CASEWORK", [100.0, 105.0], 36.0, 12.0, 0.0);
    let r = t.execute("furnish", &json!({"place": false})).unwrap();
    assert!((placed(&r, "M3_BOOKCASE")["rotation"].as_f64().unwrap() - 180.0).abs() < 1e-6, "{r}");
    assert!(t.execute("furnish", &json!({"tolerance": 3})).is_err());
}

/// The placed library model inserts.
fn models(s: &Session) -> Vec<std::sync::Arc<cadaddy_doc::Entity>> {
    s.doc().unwrap().model.iter().filter(|e| matches!(&e.kind, EntityKind::Insert(i) if i.block.starts_with("M3_"))).cloned().collect()
}

/// Insert block `name` on `layer` at `at`; its handle.
fn insert_on(s: &mut Session, layer: &str, name: &str, at: [f64; 2]) -> String {
    s.execute("layer.new", &json!({"name": layer, "current": true})).ok();
    s.execute("layer.current", &json!({"name": layer})).ok();
    s.execute("insert", &json!({"name": name, "at": at})).unwrap()["handle"].as_str().unwrap().to_string()
}

fn listed<'a>(r: &'a Value, list: &str, source: &str) -> &'a Value {
    r[list].as_array().unwrap().iter().find(|p| p["source"] == source).unwrap_or_else(|| panic!("{source} not in {list}: {r}"))
}

#[test]
fn devices_lights_and_doors_are_not_furnished() {
    let mut s = Session::new();
    // A receptacle block on the power layer, the library's duplex receptacle symbol (it has a 3D
    // twin) on a furniture layer, a 24 × 48 light on the lighting layer, a 36" door (leaf and swing
    // box, 36 × 36 like a shower) on the door layer, and an exit sign named like the library's
    // exit model on a furniture layer.
    block(&mut s, "RECEPTACLE-DUPLEX", &[[-3.0, 0.0], [3.0, 0.0], [3.0, 2.0], [-3.0, 2.0]]);
    let recep = insert_on(&mut s, "E-POWR", "RECEPTACLE-DUPLEX", [10.0, 10.0]);
    s.execute("layer.new", &json!({"name": "A-FURN"})).ok();
    let sym = s.execute("symbol", &json!({"name": "EL_RECEPTACLE_DUPLEX", "at": [40, 10], "layer": "A-FURN"})).unwrap()["handle"]
        .as_str()
        .unwrap()
        .to_string();
    block(&mut s, "LIGHT-2X4", &[[-12.0, -24.0], [12.0, -24.0], [12.0, 24.0], [-12.0, 24.0]]);
    let light = insert_on(&mut s, "E-LITE", "LIGHT-2X4", [100.0, 100.0]);
    block(&mut s, "DOOR-36", &[[0.0, 0.0], [36.0, 0.0], [36.0, 36.0], [0.0, 36.0]]);
    let door = insert_on(&mut s, "A-DOOR", "DOOR-36", [200.0, 0.0]);
    block(&mut s, "EXIT-SIGN", &[[-6.0, -1.5], [6.0, -1.5], [6.0, 0.0], [-6.0, 0.0]]);
    let exit = insert_on(&mut s, "A-FURN", "EXIT-SIGN", [300.0, 0.0]);
    let r = s.execute("furnish", &json!({})).unwrap();
    assert_eq!(r["placed"].as_array().unwrap().len(), 0, "{r}");
    assert!(models(&s).is_empty());
    assert!(listed(&r, "skipped", &recep)["reason"].as_str().unwrap().contains("electrical layer E-POWR"), "{r}");
    assert!(listed(&r, "skipped", &sym)["reason"].as_str().unwrap().contains("3D twin (M3_RECEPTACLE)"), "{r}");
    assert!(listed(&r, "skipped", &light)["reason"].as_str().unwrap().contains("electrical layer E-LITE"), "{r}");
    assert_eq!(r["skipped"].as_array().unwrap().len(), 3, "{r}");
    // The door is no furniture name and not on a furniture layer; the exit sign names only a
    // lighting model, which FURNISH does not place.
    assert_eq!(listed(&r, "unmatched", &door)["name"], "DOOR-36");
    assert_eq!(listed(&r, "unmatched", &exit)["name"], "EXIT-SIGN");
    assert_eq!(r["unmatched"].as_array().unwrap().len(), 2, "{r}");
}

#[test]
fn a_block_no_name_matches_is_sized_only_on_a_furniture_layer() {
    let mut s = Session::new();
    block(&mut s, "NOTE-TAG", &[[-30.0, -15.0], [30.0, -15.0], [30.0, 15.0], [-30.0, 15.0]]);
    let note = insert_on(&mut s, "A-ANNO", "NOTE-TAG", [0.0, 0.0]);
    let r = s.execute("furnish", &json!({})).unwrap();
    assert_eq!(r["placed"].as_array().unwrap().len(), 0, "{r}");
    assert_eq!(listed(&r, "unmatched", &note)["layer"], "A-ANNO");
    assert!(models(&s).is_empty());
    // The same block on the furniture layer is a desk by its size.
    let desk = insert_on(&mut s, "A-FURN", "NOTE-TAG", [200.0, 0.0]);
    let r = s.execute("furnish", &json!({})).unwrap();
    let d = placed(&r, "M3_DESK");
    assert_eq!((d["by"].clone(), d["source"].clone()), (json!("size"), json!(desk)));
    assert_eq!(r["placed"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["unmatched"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(listed(&r, "unmatched", &note)["layer"], "A-ANNO");
}

/// The `key=value` strings and source handle of a placed model's FURNISH xdata.
fn furnish_tags(e: &cadaddy_doc::Entity) -> (String, Vec<String>) {
    let x = &e.common.xdata;
    let i = x.iter().position(|t| t.code == 1001 && t.value == "CADADDY_FURNISH").expect("FURNISH xdata");
    let source = x.get(i + 1).filter(|t| t.code == 1005).map(|t| t.value.clone()).expect("source handle");
    let strings = x.iter().skip(i + 2).take_while(|t| t.code != 1001).filter(|t| t.code == 1000).map(|t| t.value.clone()).collect();
    (source, strings)
}

#[test]
fn placed_models_carry_source_layer_match_error_and_status() {
    let mut s = Session::new();
    block(&mut s, "BED-QUEEN", &[[-30.0, -80.0], [30.0, -80.0], [30.0, 0.0], [-30.0, 0.0]]);
    let bed = insert_on(&mut s, "A-FURN-BEDS", "BED-QUEEN", [0.0, 0.0]);
    // A desk outline 62 × 30: 2" longer than the library's 60 × 30.
    let desk = outline(&mut s, "A-FURN", [200.0, 0.0], 62.0, 30.0, 0.0);
    let r = s.execute("furnish", &json!({})).unwrap();
    let (b, d) = (placed(&r, "M3_BED_QUEEN"), placed(&r, "M3_DESK"));
    assert_eq!(
        (b["source"].clone(), b["layer"].clone(), b["by"].clone(), b["error"].clone(), b["status"].clone()),
        (json!(bed), json!("A-FURN-BEDS"), json!("name"), json!(0.0), json!("rule"))
    );
    assert_eq!(
        (d["source"].clone(), d["layer"].clone(), d["by"].clone(), d["error"].clone(), d["status"].clone()),
        (json!(desk), json!("A-FURN"), json!("size"), json!(0.033), json!("rule"))
    );
    // The same on the placed models themselves.
    let doc = s.doc().unwrap();
    let tags = |h: &Value| furnish_tags(doc.entity(cadaddy_doc::Handle::parse_hex(h.as_str().unwrap()).unwrap()).unwrap());
    assert_eq!(tags(&b["handle"]), (bed.clone(), vec!["layer=A-FURN-BEDS".into(), "by=name".into(), "error=0".into(), "status=rule".into()]));
    assert_eq!(tags(&d["handle"]), (desk.clone(), vec!["layer=A-FURN".into(), "by=size".into(), "error=0.033".into(), "status=rule".into()]));
    // Re-running places nothing new: the source handle still marks them furnished.
    let again = s.execute("furnish", &json!({})).unwrap();
    assert_eq!(again["placed"].as_array().unwrap().len(), 0, "{again}");
}

#[test]
fn metric_drawings_size_and_place_at_their_units() {
    // Millimetres (INSUNITS 4) and decimetres (INSUNITS 14): a 60 × 30 inch desk outline.
    for (units, per_inch) in [(4, 25.4), (14, 0.254)] {
        let mut s = Session::new();
        s.execute("setvar", &json!({"name": "INSUNITS", "value": units})).unwrap();
        let c = [1000.0 * per_inch, 500.0 * per_inch];
        let desk = outline(&mut s, "A-FURN", c, 60.0 * per_inch, 30.0 * per_inch, 0.0);
        let r = s.execute("furnish", &json!({})).unwrap();
        let d = placed(&r, "M3_DESK");
        assert_eq!((d["by"].clone(), d["source"].clone(), d["error"].clone()), (json!("size"), json!(desk), json!(0.0)), "{r}");
        // The model's plan centre (inches, scaled to the drawing) lands on the outline's centre.
        let plan = cadaddy_doc::library::models3d::model("M3_DESK").unwrap().plan();
        let imperial = cadaddy_doc::Drawing::new_imperial();
        let mut pb = cadaddy_geom::Bounds2::EMPTY;
        for e in &plan {
            pb = pb.union(&cadaddy_doc::entity_bounds(&imperial, e, 0));
        }
        let at = Vec2::new(d["at"][0].as_f64().unwrap(), d["at"][1].as_f64().unwrap());
        let rot = d["rotation"].as_f64().unwrap().to_radians();
        let centre = at + (pb.center() * per_inch).rotate(rot);
        assert!(centre.dist(Vec2::new(c[0], c[1])) <= 1e-6, "INSUNITS {units}: {centre:?}");
        let m = models(&s);
        assert_eq!(m.len(), 1);
        let EntityKind::Insert(i) = &m[0].kind else { unreachable!() };
        assert!((i.scale.x - per_inch).abs() < 1e-12, "INSUNITS {units}: scale {}", i.scale.x);
    }
}
