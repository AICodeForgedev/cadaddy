//! The storey on grade's floor from the right notes (Q6771): a made-up one-storey building on a
//! slab whose sheets print a wall's backing note, a lone sheathing note, a slab-width dimension,
//! an architectural section's 4" slab and the structural general notes' 5" slab on grade with
//! its welded wire, vapor barrier and granular base. The floor is the structural 5" slab on grade
//! (the notes' disagreement listed for review), and its pour, mesh, vapor barrier and base take
//! the notes' values (before: a 3/4" framed floor from the backing note, its pour the trade's
//! default 4").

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

/// The plate, inches: 40' by 30', 7 1/4" exterior walls.
const LEN: f64 = 480.0;
const WID: f64 = 360.0;
const T: f64 = 7.25;

/// The building; `notes`: the sheets' notes in the spec (else none).
fn building(notes: bool) -> (Session, Value) {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [LEN, WID]);
    rect(&mut s, [T, T], [LEN - T, WID - T]);
    // A slab-edge dimension printed on the plan: a width, never a thickness.
    layer(&mut s, "A-ANNO");
    s.execute("text", &json!({"at": [0.0, -60.0], "text": "21' - 5\" SLAB WIDTH", "height": 6.0})).unwrap();
    let floor_notes = if notes {
        json!([
            {"level": "1", "text": "3/4\" PLYWOOD BACKING IN WALL AT TV MOUNT", "source": "A-610"},
            {"level": "1", "text": "1/2\" SHEATHING,", "source": "A-620"},
            {"level": "1", "text": "4\" CONC. SLAB ON GRADE OVER VAPOR BARRIER", "source": "A-720"},
            {"level": "1", "text": "1. SLABS ON GRADE SHALL BE 5\" THICK, REINFORCED WITH 6x6 W2.9xW2.9 WWR, OVER 15-MIL VAPOR BARRIER.", "source": "S-910"},
            {"level": "1", "text": "2. SLAB SUPPORT: MINIMUM 4\" LAYER OF GRANULAR BASE CONSISTING OF WASHED STONE", "source": "S-910"}
        ])
    } else {
        json!([])
    };
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 10, "region": [-100, -100, 1000, 700]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": T, "from": "pairs"}],
        "floor_notes": floor_notes,
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    (s, r)
}

fn floor(s: &Session) -> Option<cadaddy_doc::Handle> {
    let d = s.doc().unwrap();
    d.model.iter().find(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("floor")).map(|e| e.handle)
}

fn props(s: &mut Session, h: cadaddy_doc::Handle) -> Value {
    s.execute("bim.props.get", &json!({"handle": h.hex()})).unwrap()["elements"][0]["props"].clone()
}

fn count(s: &mut Session, q: Value) -> Value {
    s.execute("bim.count", &q).unwrap()
}

fn n(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

#[test]
fn the_storey_on_grade_is_the_structural_slab_its_notes_give() {
    let (mut s, r) = building(true);
    let h = floor(&s).expect("a floor element");
    let p = props(&mut s, h);
    // A slab on grade, not a framed floor from the wall's backing note; 5" from the structural
    // general notes, not the section's 4" nor the plan's 7" slab width.
    assert_eq!(p["type"]["value"], json!("slab"), "{p}");
    assert_eq!(p["thickness"]["value"], json!(5.0), "{p}");
    assert_eq!(p["thickness"]["source"]["kind"], json!("note"), "documented: {p}");
    let src = p["thickness"]["source"]["doc"].as_str().unwrap_or_default();
    assert!(src.contains("S-910"), "from the structural sheet: {src}");
    assert!(p["assembly"]["value"].as_str().unwrap_or_default().contains("slab on grade"), "{p}");
    // The disagreement and the notes not used are listed for review.
    let report = r["floor_assemblies"].to_string();
    assert!(report.contains("disagree") && report.contains("A-720") && report.contains("S-910"), "{report}");
    assert!(report.contains("not the floor of a storey on grade"), "{report}");
    // The pour takes the floor's 5", its vapor barrier the notes' 15 mil, its welded wire and
    // granular base the notes' too.
    s.execute("bim.atoms.build", &json!({})).unwrap();
    let pour = count(&mut s, json!({"trade": "concrete", "kind": "pour"}));
    assert_eq!(n(&pour, "count"), 1.0, "{pour}");
    assert!((n(&pour, "volume_cf") - n(&pour, "area_sf") * 5.0 / 12.0).abs() < 1e-6, "{pour}");
    let vb = count(&mut s, json!({"trade": "concrete", "kind": "vapor_barrier", "group_by": "size"}));
    assert_eq!(vb["rows"][0]["size"], json!("15 mil"), "{vb}");
    let mesh = count(&mut s, json!({"trade": "concrete", "kind": "mesh", "group_by": "item"}));
    assert!(mesh["rows"][0]["item"].as_str().unwrap_or_default().contains("6x6-W2.9xW2.9"), "{mesh}");
    let base = count(&mut s, json!({"trade": "concrete", "kind": "base", "group_by": "item"}));
    assert!((n(&base, "volume_cf") - n(&pour, "area_sf") * 4.0 / 12.0).abs() < 1e-3, "{base} {pour}");
    assert!(base["rows"][0]["item"].as_str().unwrap_or_default().contains("granular base"), "{base}");
}

#[test]
fn a_slab_width_dimension_is_no_thickness_and_nothing_else_is_a_marked_default() {
    // Only the plan's slab-width dimension: the storey on grade is the trade's slab on grade,
    // marked a default (before: a 7" slab "documented" by the dimension).
    let (mut s, _) = building(false);
    let h = floor(&s).expect("a floor element");
    let p = props(&mut s, h);
    assert_eq!(p["type"]["value"], json!("slab"), "{p}");
    assert_eq!(p["thickness"]["value"], json!(4.0), "{p}");
    assert_eq!(p["thickness"]["source"]["kind"], json!("default"), "{p}");
    // No base where no note gives one.
    s.execute("bim.atoms.build", &json!({})).unwrap();
    assert_eq!(n(&count(&mut s, json!({"trade": "concrete", "kind": "base"})), "count"), 0.0);
}
