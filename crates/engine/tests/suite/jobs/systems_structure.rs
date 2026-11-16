//! Structure is a system (Q6689): a made-up two-storey box whose second floor is framed with
//! joists. The Systems view draws every joist (in the structure palette row's colour, under the
//! structure switch), never the trades' other pieces (sheathing, sheets); the field export keeps the joists by
//! their size, not drops them as the trades' loose pieces.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::bimlook;
use cadaddy_engine::cmd::bimviews::{self, Paint, Role, What};
use cadaddy_engine::doc::{Drawing, Entity};
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// A 40' x 24' box per storey, the second floor framed with 11 7/8" joists at 16".
fn building() -> Session {
    let mut s = Session::new();
    let mut levels = Vec::new();
    for (i, name) in ["1", "2"].iter().enumerate() {
        let ox = i as f64 * 1000.0;
        layer(&mut s, "A-WALL");
        rect(&mut s, [ox, 0.0], [ox + 480.0, 288.0]);
        rect(&mut s, [ox + 7.25, 7.25], [ox + 480.0 - 7.25, 288.0 - 7.25]);
        levels.push(
            json!({"name": name, "elevation_ft": i as f64 * 10.0, "height_ft": 10, "ceiling_ft": 9, "region": [ox - 100.0, -100, ox + 600.0, 400]}),
        );
    }
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "stack": true,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": 7.25, "from": "pairs"}],
        "floor_framing": [{"level": "2", "member": "joist", "spacing_in": 16.0, "depth_in": 11.875, "spacing_status": "read", "depth_status": "read", "source": "S-2: 11 7/8\" JOISTS @ 16\" OC"}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    s
}

fn atom(e: &Entity) -> Option<String> {
    bimlook::made_tag(e, "part").and_then(|p| p.strip_prefix("atom:")).map(str::to_string)
}

fn atoms(d: &Drawing, kind: &str) -> usize {
    d.model.iter().filter(|e| atom(e).as_deref() == Some(kind)).count()
}

fn count(s: &mut Session, kind: &str) -> u64 {
    let c = s.execute("bim.count", &json!({"trade": "framing", "kind": kind})).unwrap();
    c["count"].as_f64().unwrap_or(0.0) as u64
}

fn view(s: &mut Session, p: Value) -> Value {
    s.execute("bim.view", &p).unwrap_or_else(|e| panic!("bim.view {p}: {e}"))
}

#[test]
fn systems_view_draws_every_structural_member() {
    let _g = crate::helper::serial();
    let mut s = building();
    let joists = count(&mut s, "joist");
    let sheathing = count(&mut s, "sheathing");
    assert!(joists > 0 && sheathing > 0, "the floor is framed and sheathed: {joists} joists, {sheathing} panels");

    let v = view(&mut s, json!({"view": "systems"}));
    assert_eq!(v["view"], json!("systems"));
    assert_eq!(v["switches"]["structure"], json!(true), "structure is on by default: {v}");
    for k in ["structure", "cabinets", "furniture"] {
        assert!(v["offered"].as_array().unwrap().iter().any(|o| o == k), "the Systems view offers `{k}`: {v}");
    }
    let shown = bimlook::display(s.doc().unwrap()).expect("the BIM view of a built model");
    assert_eq!(atoms(&shown, "joist") as u64, joists, "the Systems view draws as many joists as bim.count counts");
    assert_eq!(atoms(&shown, "sheathing"), 0, "the trades' other pieces (sheathing, sheets) stay out");
    let brown = {
        let (r, _) = bimviews::Rules::of(s.doc().unwrap());
        r.systems_palette.iter().find(|r| r.key == "structure").map(|r| r.rgb).expect("a structure palette row")
    };
    let painted: Vec<String> = shown
        .model
        .iter()
        .filter(|e| atom(e).as_deref() == Some("joist"))
        .map(|e| format!("{:?} {:?}", e.common.color, e.common.material))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(painted.len(), 1, "every joist painted alike: {painted:?}");
    assert!(painted[0].contains(&format!("Rgb({}, {}, {})", brown[0], brown[1], brown[2])), "the joists in the structure colour: {painted:?}");
    let joist = shown.model.iter().find(|e| atom(e).as_deref() == Some("joist")).expect("a joist");
    assert!(shown.material_of(joist, None).is_none(), "plain, never the ghost of the structure layer: {painted:?}");
    // In the structure palette row's colour, at the branch weight (11 7/8" is under the 18" main).
    let legend = v["legend"].as_array().cloned().unwrap_or_default();
    let row = legend.iter().find(|l| l["key"] == json!("structure")).unwrap_or_else(|| panic!("structure in the legend: {v}"));
    assert_eq!(row["count"].as_u64(), Some(joists + count(&mut s, "rim") + count(&mut s, "header")), "{row}");
    {
        let d = s.doc().unwrap();
        let look = bimlook::Look::of(d);
        let scope = bimviews::Scope::of(d, &look);
        let structure = scope.rules.systems_palette.iter().position(|r| r.key == "structure").expect("a structure palette row");
        let e = d.model.iter().find(|e| atom(e).as_deref() == Some("joist")).expect("a joist");
        let c = bimlook::classify(d, e).expect("a built element");
        let w = scope.what(d, e, &c);
        assert_eq!(w, What::Member { main: false }, "an 11 7/8\" joist is a branch member");
        assert_eq!(scope.paint_what(e, &c, w), Paint::System(structure));
        assert_eq!(scope.role(e, &c, w), Some(Role::Branch));
    }

    // The structure switch hides them, as the trades' switches do.
    view(&mut s, json!({"switches": {"structure": false}}));
    let off = bimlook::display(s.doc().unwrap()).expect("the BIM view");
    assert_eq!(atoms(&off, "joist"), 0, "the structure switch off hides the members");

    // model.render draws them: the picture with the structure differs from the one without.
    let render = |s: &mut Session| {
        let r = s
            .execute("model.render", &json!({"width": 400, "height": 300, "dir": [-1.0, -1.4, 0.9], "view": "systems"}))
            .unwrap_or_else(|e| panic!("model.render: {e}"));
        let b = cadaddy_engine::cmd::file::base64_decode(r["png"].as_str().expect("a png")).expect("base64");
        (r["drawn"].as_u64().unwrap_or(0), image::load_from_memory(&b).expect("a png").to_rgba8())
    };
    let (drawn_off, pic_off) = render(&mut s);
    view(&mut s, json!({"switches": {"structure": true}}));
    let (drawn_on, pic_on) = render(&mut s);
    assert!(drawn_on >= drawn_off + joists, "model.render draws the joists: {drawn_off} → {drawn_on}");
    let differ = pic_on.pixels().zip(pic_off.pixels()).filter(|(p, q)| p.0.iter().zip(q.0).any(|(x, y)| x.abs_diff(y) > 6)).count();
    assert!(differ > 50, "the members show in the picture: {differ} pixels differ");
    // ... in the structure colour (shaded, so near it: the warm brown, red well over blue).
    let warm = |p: &image::Rgba<u8>| {
        let [r, g, b, _] = p.0;
        r > b.saturating_add(40) && r > g.saturating_add(20) && r < 230
    };
    let (w_on, w_off) = (pic_on.pixels().filter(|p| warm(p)).count(), pic_off.pixels().filter(|p| warm(p)).count());
    assert!(w_on > w_off + 50, "the members drawn in the structure colour: {w_off} → {w_on} warm pixels");
}

#[test]
fn field_export_keeps_members_by_size() {
    let _g = crate::helper::serial();
    let mut s = building();
    let joists = count(&mut s, "joist");
    let dir = crate::helper::scratch("ar-structure");
    let path = dir.join("level-2").to_string_lossy().into_owned();
    let r = s.execute("bim.export.ar", &json!({"level": "2", "formats": ["glb"], "path": path})).unwrap_or_else(|e| panic!("bim.export.ar: {e}"));
    let small = &r["dropped"]["small_parts"];
    assert!(small.get("atom:joist").is_none(), "no joist dropped as a small piece: {small}");
    assert!(small.get("atom:sheathing").and_then(Value::as_u64).unwrap_or(0) > 0, "sheathing is still the trades' loose pieces: {small}");
    let kept =
        r["kinds"].as_object().map(|k| k.iter().filter(|(n, _)| n.contains("joist")).filter_map(|(_, v)| v.as_u64()).sum::<u64>()).unwrap_or(0);
    assert_eq!(kept, joists, "every joist in the field export: {}", r["kinds"]);
    // The members are structure: context like the shell (see-through, the first thing a cap gives
    // up), so the framing never pushes the trades' own work out of a capped export.
    s.execute("element.add", &json!({"family": "equipment", "kind": "fan_coil", "level": "2", "at": [12, 6], "unit": "ft", "bottom_ft": 2}))
        .unwrap_or_else(|e| panic!("element.add: {e}"));
    let path = dir.join("level-2-bare").to_string_lossy().into_owned();
    let r = s
        .execute("bim.export.ar", &json!({"level": "2", "formats": ["glb"], "path": path, "context": "off"}))
        .unwrap_or_else(|e| panic!("bim.export.ar: {e}"));
    let left = r["kinds"].as_object().map(|k| k.keys().filter(|n| n.contains("joist")).count()).unwrap_or(0);
    assert_eq!(left, 0, "with the context off no joist is drawn: {}", r["kinds"]);
    assert!(r["dropped"]["context_off"].as_u64().unwrap_or(0) >= joists, "the joists left out as context: {}", r["dropped"]);
    let _ = std::fs::remove_dir_all(&dir);
}
