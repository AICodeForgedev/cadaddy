//! Q6686: one building element placed by hand, of any family. A one-level model with walls and
//! two rooms; a 2x10 joist from (0, 5) to (14, 5) ft at 9'-1", a 36 in base cabinet run along a
//! wall, a bed in a room and a door in a wall are each added with one command (`element.add`).
//! Each is a normal model element — `bim.element`, the count index, the BOM, `bim.clash` and the
//! AR export take it — and every build keeps it: `model.build {force}`, a build of OTHER parts,
//! `bim.atoms.build`. It is edited, moved and deleted with its own commands, a generated element
//! moved or deleted by an override, and bad input is refused with an error.

use crate::helper::{scratch, serial};
use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line, props};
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

fn entity(s: &Session, h: &str) -> Option<Entity> {
    let d = s.doc().ok()?;
    d.model.get(Handle::parse_hex(h)?).map(|e| (**e).clone())
}

fn prop(s: &Session, h: &str, k: &str) -> String {
    entity(s, h).map(|e| props::read(&e.common.xdata).get(k).map(props::Prop::text).unwrap_or_default()).unwrap_or_default()
}

/// (lowest, highest) corner of an element's body, feet.
fn body_ft(s: &Session, h: &str) -> ([f64; 3], [f64; 3]) {
    let e = entity(s, h).unwrap_or_else(|| panic!("{h} is in the model"));
    let EntityKind::Mesh(m) = &e.kind else { panic!("{h} is a mesh") };
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in &m.vertices {
        for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[k] = lo[k].min(c / 12.0);
            hi[k] = hi[k].max(c / 12.0);
        }
    }
    (lo, hi)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.02
}

/// The four elements of the finding, each one call; their handles.
fn place_four(s: &mut Session) -> [String; 4] {
    let joist = s
        .execute(
            "element.add",
            &json!({"family": "joist", "level": "L1", "start": [0, 5], "end": [14, 5], "unit": "ft", "size": "2x10", "bottom_ft": 9.0 + 1.0 / 12.0, "sheet": "SX-1", "by": "agent"}),
        )
        .expect("joist");
    let cab = s
        .execute(
            "element.add",
            &json!({"family": "base cabinet", "level": "L1", "start": [2, 0.5], "end": [5, 0.5], "unit": "ft", "justify": "left", "tag": "B36", "spec_section": "06 41 00", "sheet": "AX-5"}),
        )
        .expect("cabinet");
    let bed = s.execute("element.add", &json!({"family": "bed", "level": "L1", "at": [10, 5], "unit": "ft", "rotation_deg": 90, "made": "inferred", "basis": "furniture plan note", "unsure": true})).expect("bed");
    let door = s
        .execute(
            "element.add",
            &json!({"family": "door", "level": "L1", "at": [8, 0.3], "unit": "ft", "size_in": [36, 84], "tag": "D1", "sheet": "AX-1"}),
        )
        .expect("door");
    let h = |v: &Value| v["element"]["handle"].as_str().unwrap_or_default().to_string();
    [h(&joist), h(&cab), h(&bed), h(&door)]
}

#[test]
fn a_joist_a_cabinet_run_a_bed_and_a_door_are_each_placed_by_one_command_as_normal_elements() {
    let mut s = built();
    let [joist, cab, bed, door] = place_four(&mut s);
    for h in [&joist, &cab, &bed, &door] {
        assert!(entity(&s, h).is_some(), "{h} placed");
    }
    // What the model calls each: the build part every reader takes.
    let parts: Vec<Option<String>> = [&joist, &cab, &bed, &door].iter().map(|h| entity(&s, h).and_then(|e| made_as(&e))).collect();
    assert_eq!(parts, vec![Some("atom".into()), Some("casework".into()), Some("furniture".into()), Some("door".into())]);

    // The joist: 2x10 (1 1/2 x 9 1/4), 14 ft long, its underside at 9'-1", a framing piece.
    let (lo, hi) = body_ft(&s, &joist);
    assert!(near(lo[0], 0.0) && near(hi[0], 14.0), "{lo:?} {hi:?}");
    assert!(near(hi[1] - lo[1], 1.5 / 12.0) && near(lo[2], 9.0 + 1.0 / 12.0) && near(hi[2] - lo[2], 9.25 / 12.0), "{lo:?} {hi:?}");
    assert_eq!(prop(&s, &joist, "trade"), "framing");
    assert_eq!(prop(&s, &joist, "size"), "2x10");
    assert_eq!(prop(&s, &joist, "length_ft"), "14");
    assert_eq!(prop(&s, &joist, "source_sheet"), "SX-1");
    assert_eq!(prop(&s, &joist, "placed_by"), "agent");
    // The cabinet run: 36 in long, 24 in deep off the wall face (justify left), 34 1/2 in high.
    let (lo, hi) = body_ft(&s, &cab);
    assert!(
        near(lo[0], 2.0) && near(hi[0], 5.0) && near(lo[1], 0.5) && near(hi[1], 2.5) && near(lo[2], 0.0) && near(hi[2], 34.5 / 12.0),
        "{lo:?} {hi:?}"
    );
    assert_eq!(prop(&s, &cab, "spec_section"), "06 41 00");
    // The bed: turned 90 degrees (80 in along x is now along y), on the floor, inferred and unsure.
    let (lo, hi) = body_ft(&s, &bed);
    assert!(near(hi[0] - lo[0], 80.0 / 12.0) && near(hi[1] - lo[1], 60.0 / 12.0) && near(lo[2], 0.0), "{lo:?} {hi:?}");
    let bed_e = entity(&s, &bed).unwrap();
    let tags: Vec<String> = bed_e.common.xdata.iter().map(|t| t.value.clone()).collect();
    assert!(tags.iter().any(|t| t == "status:inferred") && tags.iter().any(|t| t == "unsure:yes"), "{tags:?}");
    assert_eq!(prop(&s, &bed, "unsure"), "true");
    // The door: found its wall (the bottom wall, 6" thick, its centreline at y = 3"), set in it
    // along it, from the floor to 7'-0", jambs on the plan.
    let (lo, hi) = body_ft(&s, &door);
    assert!(near(hi[0] - lo[0], 3.0) && near((lo[1] + hi[1]) / 2.0, 0.25) && near(lo[2], 0.0) && near(hi[2], 7.0), "{lo:?} {hi:?}");
    let door_e = entity(&s, &door).unwrap();
    assert!(door_e.common.xdata.iter().any(|t| t.value.starts_with("opening:")), "{:?}", door_e.common.xdata);

    // bim.element reads each like the builders' own.
    for (h, trade) in [(&joist, "structure"), (&cab, "cabinets"), (&bed, "furniture"), (&door, "openings")] {
        let el = s.execute("bim.element", &json!({"handle": h})).unwrap_or_else(|e| panic!("bim.element {h}: {e}"));
        assert_eq!(el["trade"], trade, "{h}: {el}");
    }
    // Counted: the joist in the count index, the cabinet, bed and door in the BOM.
    let c = s.execute("bim.count", &json!({"trade": "framing", "kind": "joist"})).expect("count");
    assert_eq!(c["count"].as_u64(), Some(1), "{c}");
    let bom = s.execute("bim.bom", &json!({})).expect("bom");
    let lines = bom["lines"].as_array().cloned().unwrap_or_default();
    let has = |h: &str| lines.iter().any(|l| l["elements"].as_array().is_some_and(|e| e.iter().any(|x| x == h)));
    for h in [&cab, &bed, &door] {
        assert!(has(h), "{h} in a BOM line: {}", Value::Array(lines.clone()));
    }
    // Clash detection tests them.
    // Clash detection tests them: a unit placed through a wall clashes with it (furniture is the
    // architecture's, as the builders' own: it never clashes with a wall).
    let unit = s
        .execute("element.add", &json!({"family": "equipment", "kind": "fan_coil", "level": "L1", "at": [12, 0.25], "unit": "ft", "bottom_ft": 2}))
        .expect("unit");
    let ch = unit["element"]["handle"].as_str().unwrap().to_string();
    let clash = s.execute("bim.clash", &json!({})).expect("clash");
    let hit = clash["clashes"].as_array().into_iter().flatten().any(|c| c.to_string().contains(&format!("\"{ch}\"")));
    assert!(hit, "the unit through the wall clashes: {clash}");
}

#[test]
fn every_build_keeps_what_was_placed_by_hand() {
    let mut s = built();
    let four = place_four(&mut s);
    let listed = s.execute("override.list", &json!({"kind": "add"})).expect("list");
    assert_eq!(listed["overrides"].as_array().map(Vec::len), Some(4), "{listed}");
    let present = |s: &Session| -> usize {
        let d = s.doc().unwrap();
        d.model.iter().filter(|e| e.common.xdata.iter().any(|t| t.value == "hand:placed")).count()
    };
    for (cmd, p) in [
        ("model.build", json!({"force": true})),
        ("model.build", json!({"parts": ["walls"]})),
        ("model.build", json!({"parts": ["ceiling"]})),
        ("bim.atoms.build", json!({"trades": ["framing"]})),
        ("bim.atoms.build", json!({})),
        ("model.build", json!({"force": true})),
    ] {
        s.execute(cmd, &p).unwrap_or_else(|e| panic!("{cmd} {p}: {e}"));
        assert_eq!(present(&s), 4, "after {cmd} {p}");
    }
    // The same four (by their placement), still where they were placed.
    let l = s.execute("element.list", &json!({})).expect("list");
    assert_eq!(l["total"].as_u64(), Some(4), "{l}");
    let fams: Vec<&str> = l["elements"].as_array().unwrap().iter().filter_map(|e| e["family"].as_str()).collect();
    for f in ["joist", "base_cabinet", "bed", "door"] {
        assert!(fams.contains(&f), "{f}: {l}");
    }
    let _ = four;
    let joist = l["elements"].as_array().unwrap().iter().find(|e| e["family"] == "joist").unwrap()["handle"].as_str().unwrap().to_string();
    let (lo, hi) = body_ft(&s, &joist);
    assert!(near(lo[0], 0.0) && near(hi[0], 14.0) && near(lo[2], 9.0 + 1.0 / 12.0), "{lo:?} {hi:?}");
}

#[test]
fn a_placed_element_is_edited_moved_and_deleted_and_the_rebuild_follows() {
    let mut s = built();
    let [joist, cab, bed, _door] = place_four(&mut s);
    // Edit: the joist is a 2x12 of another type; a property added by bim.props.set stays.
    s.execute("bim.props.set", &json!({"handle": joist, "key": "grade", "value": "No. 2"})).expect("props.set");
    let e = s
        .execute("element.edit", &json!({"handle": joist, "size": "2x12", "type": "2x12 SPF joist", "properties": {"material": "SPF"}}))
        .expect("edit");
    assert_eq!(e["element"]["size"], "2x12", "{e}");
    let (lo, hi) = body_ft(&s, &joist);
    assert!(near(hi[2] - lo[2], 11.25 / 12.0) && near(lo[2], 9.0 + 1.0 / 12.0), "{lo:?} {hi:?}");
    assert_eq!(prop(&s, &joist, "material"), "SPF");
    assert_eq!(prop(&s, &joist, "grade"), "No. 2", "a property set since stays");
    // Move: the bed 2 ft east and turned back.
    s.execute("element.move", &json!({"handle": bed, "delta_ft": [2, 0], "rotate_deg": -90})).expect("move");
    let (lo, hi) = body_ft(&s, &bed);
    assert!(near((lo[0] + hi[0]) / 2.0, 12.0) && near(hi[0] - lo[0], 60.0 / 12.0), "{lo:?} {hi:?}");
    // Delete: the cabinet run, its override with it.
    let d = s.execute("element.delete", &json!({"handle": cab})).expect("delete");
    assert_eq!(d["overrides_removed"], json!(1), "{d}");
    assert!(entity(&s, &cab).is_none());
    // The rebuild keeps the edit and the move and doesn't bring the cabinet back.
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let l = s.execute("element.list", &json!({})).expect("list");
    assert_eq!(l["total"].as_u64(), Some(3), "{l}");
    let els = l["elements"].as_array().unwrap();
    let j = els.iter().find(|e| e["family"] == "joist").unwrap();
    assert_eq!(j["size"], "2x12", "{j}");
    let b = els.iter().find(|e| e["family"] == "bed").unwrap();
    let (lo, hi) = body_ft(&s, b["handle"].as_str().unwrap());
    assert!(near((lo[0] + hi[0]) / 2.0, 12.0), "{lo:?} {hi:?}");
    // Undo takes back the last placement.
    let n = s.execute("element.list", &json!({})).unwrap()["total"].as_u64();
    s.execute("element.add", &json!({"family": "chair", "level": "L1", "at": [30, 5], "unit": "ft"})).expect("chair");
    s.execute("undo", &json!({})).expect("undo");
    assert_eq!(s.execute("element.list", &json!({})).unwrap()["total"].as_u64(), n);
}

#[test]
fn a_generated_element_is_moved_and_deleted_by_an_override_kept_through_rebuilds() {
    let mut s = built();
    let d = s.doc().unwrap();
    let wall = d.model.iter().find(|e| made_as(e).as_deref() == Some("wall")).map(|e| e.handle.hex()).expect("a built wall");
    let r = s.execute("element.delete", &json!({"handle": wall, "by": "agent"})).expect("delete generated");
    assert_eq!(r["override"]["kind"], "delete", "{r}");
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let l = s.execute("override.list", &json!({"kind": "delete"})).expect("list");
    assert_eq!(l["counts"]["active"].as_u64(), Some(1), "{l}");
    // Edit of a generated element points to its own commands.
    let d = s.doc().unwrap();
    let other = d.model.iter().find(|e| made_as(e).as_deref() == Some("wall")).map(|e| e.handle.hex()).expect("a built wall");
    let e = s.execute("element.edit", &json!({"handle": other, "size_in": [8, 0]})).unwrap_err().to_string();
    assert!(e.contains("bim.props.set"), "{e}");
}

#[test]
fn more_families_hosts_repeats_and_the_ar_export() {
    let _g = serial();
    let mut s = built();
    // Five joists at 16 in, square to their run.
    let r = s
        .execute(
            "element.add",
            &json!({"family": "joist", "level": "L1", "start": [1, 1], "end": [1, 9], "unit": "ft", "repeat": {"count": 5, "spacing_in": 16}}),
        )
        .expect("repeat");
    assert_eq!(r["count"], json!(5), "{r}");
    let last = r["elements"][4].as_str().unwrap().to_string();
    let (lo, _) = body_ft(&s, &last);
    assert!(near(lo[0], 1.0 - 4.0 * 16.0 / 12.0 - 0.75 / 12.0), "to the run's left (-x going +y): {lo:?}");
    // A default joist: its top under the floor above (10 ft), a 2x10 by rule.
    let (lo, hi) = body_ft(&s, r["elements"][0].as_str().unwrap());
    assert!(near(hi[2], 10.0) && near(hi[2] - lo[2], 9.25 / 12.0), "{lo:?} {hi:?}");
    assert_eq!(r["element"]["defaulted"], json!(["size", "height"]), "{r}");
    // A wall cabinet against a wall named as its host, a column, a beam, a slab outline, a light in
    // the ceiling, a window found in its wall and a family no rule lists.
    let d = s.doc().unwrap();
    let top_wall = d
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("wall"))
        .find(|e| {
            let b = cadaddy_engine::doc::entity_bounds(d, e, 0);
            b.min.y > 9.0 * 12.0 && b.max.x < 20.5 * 12.0
        })
        .map(|e| e.handle.hex())
        .expect("the first room's top wall");
    let wc = s
        .execute(
            "element.add",
            &json!({"family": "wall cabinet", "host": top_wall, "start": [4, 9.5], "end": [8, 9.5], "unit": "ft", "justify": "right"}),
        )
        .expect("wall cabinet");
    assert_eq!(wc["element"]["level"], "L1", "the host's level: {wc}");
    let (lo, hi) = body_ft(&s, wc["element"]["handle"].as_str().unwrap());
    assert!(hi[1] <= 9.5 + 0.02 && near(hi[1] - lo[1], 1.0) && near(lo[2], 4.5), "against the wall's room face: {lo:?} {hi:?}");
    let col = s.execute("element.add", &json!({"family": "post", "level": "L1", "at": [10, 2], "unit": "ft"})).expect("column");
    let (lo, hi) = body_ft(&s, col["element"]["handle"].as_str().unwrap());
    assert!(near(lo[2], 0.0) && near(hi[2], 10.0), "floor to the level above: {lo:?} {hi:?}");
    s.execute("element.add", &json!({"family": "beam", "level": "L1", "start": [0, 7], "end": [20, 7], "unit": "ft", "size_in": [3.5, 11.875]}))
        .expect("beam");
    let slab = s
        .execute(
            "element.add",
            &json!({"family": "slab", "level": "L1", "points": [[0, 0], [20, 0], [20, 10], [0, 10]], "unit": "ft", "size_in": [5]}),
        )
        .expect("slab");
    assert_eq!(prop(&s, slab["element"]["handle"].as_str().unwrap(), "area_sf"), "200");
    let lt = s
        .execute("element.add", &json!({"family": "luminaire", "level": "L1", "at": [5, 5], "unit": "ft", "tag": "A1", "circuit": "LP-2"}))
        .expect("light");
    let (_, hi) = body_ft(&s, lt["element"]["handle"].as_str().unwrap());
    assert!(near(hi[2], 9.0), "in the ceiling: {hi:?}");
    let lh = lt["element"]["handle"].as_str().unwrap().to_string();
    let el = s.execute("bim.element", &json!({"handle": lh})).expect("light element");
    assert_eq!(el["trade"], "lights", "{el}");
    let win = s.execute("element.add", &json!({"family": "window", "level": "L1", "at": [15, 10], "unit": "ft"})).expect("window");
    let (lo, hi) = body_ft(&s, win["element"]["handle"].as_str().unwrap());
    assert!(near(lo[2], 3.0) && near(hi[2], 7.0), "sill 3 ft, head 7 ft: {lo:?} {hi:?}");
    let g = s
        .execute("element.add", &json!({"family": "Planter Box", "level": "L1", "at": [25, 5], "unit": "ft", "size_in": [48, 24, 30]}))
        .expect("generic");
    assert_eq!(g["element"]["part"], "planter_box", "{g}");
    // The AR export of the level carries the placed elements.
    let dir = scratch("element-add-ar");
    let ar = s
        .execute("bim.export.ar", &json!({"level": "L1", "formats": ["glb"], "path": dir.join("l1").to_string_lossy(), "anchor": {"name": "origin", "at": [0, 0]}, "small": true}))
        .unwrap_or_else(|e| panic!("ar: {e}"));
    let kinds = ar["kinds"].to_string().to_ascii_lowercase();
    for k in ["joist", "beam", "column", "luminaire", "casework", "window", "planter_box"] {
        assert!(kinds.contains(k), "{k} in the AR export: {}", ar["kinds"]);
    }
}

/// Q6987: layered pieces made in one repeated add (primer, coat 2, coat 3) each carry their own
/// value: `repeat.properties` gives a property one value per copy, in order, over `properties`.
#[test]
fn a_repeated_add_gives_each_copy_its_own_value() {
    let _g = serial();
    let mut s = built();
    let r = s
        .execute(
            "element.add",
            &json!({"family": "interior paint", "level": "L1", "start": [1, 1], "end": [3, 1], "unit": "ft", "size_in": [0.02, 84],
                    "properties": {"coat": 1, "finish": "eggshell"},
                    "repeat": {"count": 3, "spacing_in": 0.02, "direction": [0, 1], "properties": {"coat": [1, 2, 3], "film": ["primer", "finish", "finish"]}}}),
        )
        .expect("repeat with values per copy");
    let hs: Vec<String> = r["elements"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_string()).collect();
    assert_eq!(hs.len(), 3, "{r}");
    let coats: Vec<String> = hs.iter().map(|h| prop(&s, h, "coat")).collect();
    assert_eq!(coats, ["1", "2", "3"], "each copy its own coat: {r}");
    let films: Vec<String> = hs.iter().map(|h| prop(&s, h, "film")).collect();
    assert_eq!(films, ["primer", "finish", "finish"]);
    assert!(hs.iter().all(|h| prop(&s, h, "finish") == "eggshell"), "the add's own properties stay on every copy");
    // The copies step along the direction: the last one is the farthest out.
    let (lo0, _) = body_ft(&s, &hs[0]);
    let (lo2, _) = body_ft(&s, &hs[2]);
    assert!(lo2[1] > lo0[1], "{lo0:?} {lo2:?}");
    // A list that does not give every copy one value, a nested value or a reserved name is
    // refused before anything is placed.
    let before = s.doc().unwrap().model.iter().count();
    for rp in [
        json!({"count": 3, "spacing_in": 1, "properties": {"coat": [1, 2]}}),
        json!({"count": 2, "spacing_in": 1, "properties": {"coat": 1}}),
        json!({"count": 2, "spacing_in": 1, "properties": {"coat": [1, {"x": 1}]}}),
        json!({"count": 2, "spacing_in": 1, "properties": {"_upf": [1, 2]}}),
        json!({"count": 2, "spacing_in": 1, "properties": [1, 2]}),
    ] {
        let p = json!({"family": "interior paint", "level": "L1", "start": [1, 1], "end": [3, 1], "unit": "ft", "size_in": [0.02, 84], "repeat": rp});
        assert!(s.execute("element.add", &p).is_err(), "refused: {p}");
    }
    assert_eq!(s.doc().unwrap().model.iter().count(), before, "nothing placed by a refused add");
}

#[test]
fn bad_input_is_refused_with_an_error() {
    let mut s = built();
    for p in [
        json!({}),
        json!({"family": "joist"}),
        json!({"family": "joist", "level": "L9", "start": [0, 0], "end": [1, 0]}),
        json!({"family": "joist", "level": "L1", "start": [0, 0], "end": [0, 0]}),
        json!({"family": "joist", "level": "L1", "start": [0, 0]}),
        json!({"family": "joist", "level": "L1", "start": [0, 0], "end": [1e300, 0]}),
        json!({"family": "joist", "level": "L1", "start": [0, 0], "end": [10, 0], "size": "0x9"}),
        json!({"family": "joist", "level": "L1", "start": [0, 0], "end": [10, 0], "size_in": [-1, 9]}),
        json!({"family": "joist", "level": "L1", "start": [0, 0], "end": [10, 0], "bottom_ft": 1e9}),
        json!({"family": "joist", "level": "L1", "start": [0, 0], "end": [10, 0], "bottom_ft": 1, "top_ft": 2}),
        json!({"family": "joist", "level": "L1", "start": [0, 0], "end": [10, 0], "repeat": {"count": 1_000_000, "spacing_in": 16}}),
        json!({"family": "duct", "level": "L1", "start": [0, 0], "end": [10, 0]}),
        json!({"family": "bed", "level": "L1", "at": [1, 1], "made": "guessed"}),
        json!({"family": "bed", "level": "L1", "at": [1, 1], "properties": {"x": {"nested": 1}}}),
        json!({"family": "slab", "level": "L1", "points": [[0, 0], [10, 0], [20, 0]]}),
        json!({"family": "door", "level": "L1", "at": [500, 500], "unit": "ft"}),
        json!({"family": "bed", "level": "L1", "at": [1, 1], "host": "ZZZ"}),
        json!({"family": "bed", "level": "L1", "at": [1, 1], "unit": "parsecs"}),
        json!({"family": "column", "level": "L1", "at": [1, 1], "bottom_ft": 12}),
    ] {
        assert!(s.execute("element.add", &p).is_err(), "refused: {p}");
    }
    for (cmd, p) in [
        ("element.edit", json!({})),
        ("element.edit", json!({"handle": "FFFFFF"})),
        ("element.move", json!({"handle": "FFFFFF", "delta_ft": [1, 1]})),
        ("element.delete", json!({"handle": "nothex"})),
        ("element.move", json!({"handle": "FFFFFF", "delta_ft": [1e308, 1]})),
    ] {
        assert!(s.execute(cmd, &p).is_err(), "{cmd} refused: {p}");
    }
}

/// The elements `bim.tree` files under each category, and the takeoff's lines' elements.
fn tree_and_takeoff(s: &mut Session) -> (std::collections::BTreeMap<String, String>, std::collections::BTreeSet<String>, Value) {
    let tree = s.execute("bim.tree", &json!({"limit": 1000})).expect("tree");
    let mut cat = std::collections::BTreeMap::new();
    for lv in tree["levels"].as_array().into_iter().flatten() {
        for tr in lv["trades"].as_array().into_iter().flatten() {
            for c in tr["categories"].as_array().into_iter().flatten() {
                for ty in c["types"].as_array().into_iter().flatten() {
                    for e in ty["elements"].as_array().into_iter().flatten() {
                        cat.insert(e["handle"].as_str().unwrap_or_default().to_string(), c["name"].as_str().unwrap_or_default().to_string());
                    }
                }
            }
        }
    }
    assert_eq!(cat.len() as u64, tree["total"].as_u64().unwrap_or(0), "every element listed: {tree}");
    let takeoff = s.execute("bim.takeoff", &json!({"group_by": "level", "keep": false})).expect("takeoff");
    let on: std::collections::BTreeSet<String> = takeoff["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|l| l["elements"].as_array().into_iter().flatten())
        .filter_map(|h| h.as_str().map(str::to_string))
        .collect();
    (cat, on, takeoff)
}

#[test]
fn every_element_the_tree_counts_is_on_a_takeoff_and_bom_line() {
    // Q6724: elements placed under a family the rules data lists only as a generic name, or as
    // door hardware on a door, were in the tree and the AR export but on no takeoff or BOM line.
    let mut s = built();
    let [_, _, _, door] = place_four(&mut s);
    let mut hinges = Vec::new();
    for _ in 0..3 {
        let h =
            s.execute("element.add", &json!({"family": "door hardware", "host": door, "kind": "hinge", "type": "Hinge 4-1/2 BB"})).expect("hinge");
        hinges.push(h["element"]["handle"].as_str().unwrap().to_string());
    }
    let closer = s.execute("element.add", &json!({"family": "closer", "host": door, "bottom_ft": 6.5})).expect("closer");
    let closer = closer["element"]["handle"].as_str().unwrap().to_string();
    let mut planters = Vec::new();
    for x in [25.0, 30.0] {
        let g = s
            .execute("element.add", &json!({"family": "Planter Box", "level": "L1", "at": [x, 5], "unit": "ft", "size_in": [48, 24, 30]}))
            .expect("generic");
        planters.push(g["element"]["handle"].as_str().unwrap().to_string());
    }
    // The hinges: an item of the door's hardware on it (its level, at its middle, about the
    // lever's height), each a hinge piece of the openings trade.
    let (lo, hi) = body_ft(&s, &hinges[0]);
    assert!(near((lo[0] + hi[0]) / 2.0, 8.0) && near(lo[2], 3.0), "on the door at its middle: {lo:?} {hi:?}");
    let (lo, _) = body_ft(&s, &closer);
    assert!(near(lo[2], 6.5), "{lo:?}");
    assert_eq!(prop(&s, &hinges[0], "trade"), "openings");
    let c = s.execute("bim.count", &json!({"trade": "openings", "kind": "hinge"})).expect("count");
    assert_eq!(c["count"].as_u64(), Some(3), "{c}");

    // The check: every element the tree counts is on a takeoff line, category by category.
    let (cat, on, takeoff) = tree_and_takeoff(&mut s);
    let mut off: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for (h, c) in &cat {
        if !on.contains(h) {
            *off.entry(c.as_str()).or_default() += 1;
        }
    }
    assert!(off.is_empty(), "tree elements on no takeoff line, by category: {off:?}\n{}", takeoff["csv"]);
    let line_of = |h: &str| {
        takeoff["lines"].as_array().into_iter().flatten().find(|l| l["elements"].as_array().is_some_and(|e| e.iter().any(|x| x == h))).cloned()
    };
    let hinge_line = line_of(&hinges[0]).expect("a hinge line");
    assert_eq!(hinge_line["count"], json!(3.0), "{hinge_line}");
    assert_eq!(hinge_line["unit"], "each", "{hinge_line}");
    assert!(hinge_line.to_string().contains("Hinge 4-1/2 BB"), "{hinge_line}");
    let planter_line = line_of(&planters[0]).expect("a planter line");
    assert_eq!(planter_line["count"], json!(2.0), "{planter_line}");
    assert_eq!(planter_line["category"], "planter box", "{planter_line}");
    assert_eq!(planter_line["level"], "L1", "{planter_line}");
    // The BOM has them too.
    let bom = s.execute("bim.bom", &json!({})).expect("bom");
    let in_bom = |h: &str| bom["lines"].as_array().into_iter().flatten().any(|l| l["elements"].as_array().is_some_and(|e| e.iter().any(|x| x == h)));
    for h in hinges.iter().chain(&planters).chain([&closer]) {
        assert!(in_bom(h), "{h} in a BOM line");
    }
}

#[test]
fn built_walls_of_a_type_no_wall_mark_names_are_taken_off() {
    // Q6724: the spec's wall marks name the partitions of L1; a wall of another type built there
    // (a shaft wall placed by hand) was counted on no line: its length and its element nowhere.
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}, {"name": "Shaft", "thickness_in": 8}],
        "walls": [{"level": "L1", "a": [0, 0], "b": [240, 0], "wall_type": "Partition"}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    let wall = |s: &mut Session, ty: &str, y: f64| {
        let w = s
            .execute("element.add", &json!({"family": "wall", "level": "L1", "start": [0, y], "end": [20, y], "unit": "ft", "type": ty}))
            .expect("wall");
        w["element"]["handle"].as_str().unwrap().to_string()
    };
    let partition = wall(&mut s, "Partition", 0.0);
    let shaft = wall(&mut s, "Shaft", 12.0);
    let (cat, on, takeoff) = tree_and_takeoff(&mut s);
    assert_eq!(cat.get(&shaft).map(String::as_str), Some("Walls"));
    for h in [&partition, &shaft] {
        assert!(on.contains(h), "{h} on a takeoff line: {}", takeoff["csv"]);
    }
    let shaft_lf = takeoff["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| l["unit"] == "lf" && l["elements"].as_array().is_some_and(|e| e.iter().any(|x| x == shaft.as_str())))
        .expect("the shaft wall's line");
    assert!((shaft_lf["qty"].as_f64().unwrap_or(0.0) - 20.0).abs() < 0.5, "{shaft_lf}");
    assert!(shaft_lf["item"].as_str().unwrap_or_default().contains("Shaft"), "{shaft_lf}");
}

/// Q6921: an alias family (`fixture`, the light's) never outranks the kind or type a call names.
/// A cleanout, drain or sump asked for as a `fixture` is a plumbing fixture; an air terminal named
/// by its kind or type is refused like `family: air_terminal` (it goes in with mep.add); a family
/// named by its own name with a kind of another family is an error, never a silent light.
#[test]
fn an_alias_family_never_overrides_the_kind_or_type_named() {
    let mut s = built();
    let base = |extra: Value| {
        let mut p = json!({"family": "fixture", "level": "L1", "unit": "in", "at": [60, 60], "size_in": [4, 2, 4], "elevation_ft": 1.33});
        if let (Some(o), Some(x)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(x.clone());
        }
        p
    };
    for (extra, kind) in [
        (json!({"type": "Cleanout C-1", "kind": "cleanout"}), "cleanout"),
        (json!({"kind": "trench_drain"}), "trench_drain"),
        (json!({"kind": "Sump Basin"}), "sump_basin"),
        (json!({"type": "Floor Drain FD-3"}), "floor_drain"),
    ] {
        let r = s.execute("element.add", &base(extra.clone())).unwrap_or_else(|e| panic!("{extra}: {e}"));
        let el = &r["element"];
        assert_eq!(el["family"], "plumbing_fixture", "{extra}: {el}");
        assert_eq!(el["kind"], kind, "{extra}: {el}");
        let h = el["handle"].as_str().unwrap_or_default().to_string();
        let e = entity(&s, &h).expect("placed");
        assert_ne!(e.common.layer.as_str(), "3D-Lights", "{extra}");
        assert_ne!(prop(&s, &h, "kind"), "light_fixture", "{extra}");
    }
    // Air terminals: by kind or by type, through the alias, refused with the mep.add pointer.
    for extra in [json!({"kind": "air_terminal", "type": "Register R-2"}), json!({"type": "Register R-2"}), json!({"kind": "diffuser"})] {
        let e = s.execute("element.add", &base(extra.clone())).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("mep.add"), "{extra}: {e:?}");
    }
    // A family by its own name and a kind of another family: an error that names the right one.
    let mut p = base(json!({"kind": "cleanout"}));
    p["family"] = json!("light");
    let e = s.execute("element.add", &p).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(e.contains("plumbing_fixture"), "{e:?}");
    // A light asked for as a fixture is still a light; a light's own kind keeps it one.
    for extra in [json!({}), json!({"kind": "luminaire", "type": "Type A 2x2"}), json!({"type": "Fixture B"})] {
        let r = s.execute("element.add", &base(extra.clone())).unwrap_or_else(|e| panic!("{extra}: {e}"));
        assert_eq!(r["element"]["family"], "light", "{extra}");
    }
    // An edit can't turn a placed light into a cleanout by its kind.
    let r = s.execute("element.add", &base(json!({}))).expect("light");
    let h = r["element"]["handle"].as_str().unwrap_or_default().to_string();
    assert!(s.execute("element.edit", &json!({"handle": h, "kind": "cleanout"})).is_err());
}

/// Q6975: the body of a tree or shrub (feet): every vertex as (radius from `c` in plan, height).
fn plant_verts(s: &Session, h: &str, c: [f64; 2]) -> Vec<(f64, f64)> {
    let e = entity(s, h).unwrap_or_else(|| panic!("{h} is in the model"));
    let EntityKind::Mesh(m) = &e.kind else { panic!("{h} is a mesh") };
    m.vertices.iter().map(|v| ((v.x / 12.0 - c[0]).hypot(v.y / 12.0 - c[1]), v.z / 12.0)).collect()
}

/// The crown's plan outline is a circle of `spread` ft within 5 % (its widest ring all on it,
/// nothing outside it: a box's corners are 41 % out), its top `top` ft.
fn crown_is_round(v: &[(f64, f64)], above_ft: f64, spread: f64, top: f64) {
    let crown: Vec<_> = v.iter().filter(|(_, z)| *z > above_ft + 0.01).collect();
    let r = spread / 2.0;
    let widest = crown.iter().map(|(q, _)| *q).fold(0.0, f64::max);
    assert!((widest - r).abs() <= 0.05 * r, "widest {widest} ft vs spread/2 {r} ft");
    let at = crown.iter().max_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |(_, z)| *z);
    let ring: Vec<_> = crown.iter().filter(|(_, z)| (z - at).abs() < 0.01).collect();
    assert!(ring.len() >= 16, "a round ring at its widest: {} vertices", ring.len());
    assert!(ring.iter().all(|(q, _)| (q - r).abs() <= 0.05 * r), "every vertex of its widest ring is on the circle");
    let hi = v.iter().map(|(_, z)| *z).fold(f64::NEG_INFINITY, f64::max);
    assert!(near(hi, top), "top {hi} ft vs {top} ft");
}

#[test]
fn a_tree_from_the_planting_schedule_is_a_trunk_under_a_round_crown_and_a_shrub_a_round_mass() {
    let mut s = built();
    // The finding: spread 6 ft, height 12 ft, caliper 3 in, at a point.
    let r = s
        .execute(
            "element.add",
            &json!({"family": "tree", "level": "L1", "at": [30, 20], "unit": "ft", "size_in": [72, 72, 144], "plant": {"caliper_in": 3}, "sheet": "L1.1", "tag": "T1"}),
        )
        .expect("tree");
    let tree = r["element"]["handle"].as_str().expect("handle").to_string();
    let v = plant_verts(&s, &tree, [30.0, 20.0]);
    let lo = v.iter().map(|(_, z)| *z).fold(f64::INFINITY, f64::min);
    assert!(near(lo, 0.0), "on its grade: {lo}");
    // The trunk: the scheduled caliper up to a third of its height.
    let trunk: Vec<_> = v.iter().filter(|(_, z)| *z < 4.0 - 0.01).collect();
    assert!(trunk.len() >= 6 && trunk.iter().all(|(q, _)| (q - 0.125).abs() < 0.005), "a 3 in trunk: {trunk:?}");
    crown_is_round(&v, 4.0, 6.0, 12.0);
    assert!(near(prop(&s, &tree, "caliper").parse::<f64>().unwrap_or(0.0), 3.0), "caliper");
    assert!(near(prop(&s, &tree, "spread").parse::<f64>().unwrap_or(0.0), 72.0), "spread");
    assert!((prop(&s, &tree, "clear_trunk_height").parse::<f64>().unwrap_or(0.0) - 48.0).abs() < 0.1, "a third of its height");
    // The branching height as scheduled, and an edit lays it out again.
    s.execute("element.edit", &json!({"handle": tree, "plant": {"clear_trunk_ft": 6, "caliper_in": 4}})).expect("edit");
    let v = plant_verts(&s, &tree, [30.0, 20.0]);
    assert!(v.iter().filter(|(_, z)| *z < 6.0 - 0.01).all(|(q, _)| (q - 2.0 / 12.0).abs() < 0.005), "a 4 in trunk up to 6 ft");
    crown_is_round(&v, 6.0, 6.0, 12.0);
    // A shrub: a round mass of its spread, no trunk.
    let r =
        s.execute("element.add", &json!({"family": "shrub", "level": "L1", "at": [35, 20], "unit": "ft", "size_in": [48, 48, 36]})).expect("shrub");
    let shrub = r["element"]["handle"].as_str().expect("handle").to_string();
    let v = plant_verts(&s, &shrub, [35.0, 20.0]);
    assert!(near(v.iter().map(|(_, z)| *z).fold(f64::INFINITY, f64::min), 0.0));
    crown_is_round(&v, -1.0, 4.0, 3.0);
    // A tree drawn as its crown's outline stands at its middle, its spread the outline's.
    let r = s
        .execute("element.add", &json!({"family": "Shade Tree", "level": "L1", "points": [[40, 0], [50, 0], [50, 10], [40, 10]], "unit": "ft"}))
        .expect("outline tree");
    let drawn = r["element"]["handle"].as_str().expect("handle").to_string();
    let v = plant_verts(&s, &drawn, [45.0, 5.0]);
    crown_is_round(&v, 20.0 / 3.0, 10.0, 20.0);
    // A family the rules data does not list as a plant stays a box; bad plant values are refused.
    for p in [
        json!({"family": "bed", "level": "L1", "at": [1, 1], "plant": {"caliper_in": 3}}),
        json!({"family": "tree", "level": "L1", "at": [1, 1], "plant": {"caliper_in": -3}}),
        json!({"family": "tree", "level": "L1", "at": [1, 1], "size_in": [72, 72, 144], "plant": {"clear_trunk_ft": 12}}),
        json!({"family": "tree", "level": "L1", "points": [[0, 0], [0, 5], [0, 9]], "unit": "ft"}),
    ] {
        assert!(s.execute("element.add", &p).is_err(), "refused: {p}");
    }
}
