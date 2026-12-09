//! Trade atoms (Q6162): a made-up two-storey building's walls, slab, floors, roof, rooms and
//! doors built as their trades' pieces, counted from the index, laid out from synthetic trade
//! documents, scored to the numbers the geometry gives.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

fn text(s: &mut Session, at: [f64; 2], value: &str) {
    s.execute("text", &json!({"at": at, "text": value, "height": 6.0})).unwrap();
}

const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;

/// A 40' x 24' storey at `ox`: exterior walls, a partition at 20' (with a 3' gap from 100" to
/// 136" on level 1: a door), two numbered rooms.
fn storey(s: &mut Session, ox: f64, door: bool, n: u32) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + 480.0, 288.0]);
    rect(s, [ox + T, T], [ox + 480.0 - T, 288.0 - T]);
    let x = ox + 240.0;
    for dx in [-HALF, HALF] {
        if door {
            line(s, [x + dx, T], [x + dx, 100.0]);
            line(s, [x + dx, 136.0], [x + dx, 288.0 - T]);
            if dx > 0.0 {
                // Its swing: hinged at the gap's start, a 3' leaf.
                s.execute("arc", &json!({"center": [x, 100.0], "radius": 36.0, "start": 0.0, "end": 90.0})).unwrap();
            }
        } else {
            line(s, [x + dx, T], [x + dx, 288.0 - T]);
        }
    }
    layer(s, "A-ROOM-NAME");
    text(s, [ox + 120.0, 144.0], &format!("{}01", n));
    text(s, [ox + 360.0, 144.0], &format!("{}02", n));
}

fn layers(side1: Value, core: Value, side2: Value) -> Value {
    let mut v: Vec<Value> = Vec::new();
    for (side, list) in [("side1", side1), ("core", core), ("side2", side2)] {
        for l in list.as_array().cloned().unwrap_or_default() {
            let mut l = l;
            l["side"] = json!(side);
            v.push(l);
        }
    }
    json!(v)
}

fn building() -> Session {
    building_with(|_| {})
}

/// [`building`] with its spec changed by `edit` before the build.
fn building_with(edit: impl Fn(&mut Value)) -> Session {
    building_drawn(|_| {}, edit)
}

/// [`building_with`], `draw` adding to its plans before the build.
fn building_drawn(draw: impl Fn(&mut Session), edit: impl Fn(&mut Value)) -> Session {
    let mut s = Session::new();
    storey(&mut s, 0.0, true, 1);
    storey(&mut s, 2000.0, false, 2);
    draw(&mut s);
    let exterior = json!({
        "tag": "X1", "description": "EXTERIOR WALL", "external": true, "source": "sample legend, mark X1",
        "layers": layers(
            json!([{"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing"}]),
            json!([{"material": "2x6 wood studs @ 24\" o.c.", "thickness_in": 5.5, "category": "framing"},
                   {"material": "R-21 batt insulation", "thickness_in": 5.5, "category": "insulation", "in_cavity": true}]),
            json!([{"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board"}]))
    });
    let partition = json!({
        "tag": "P1", "description": "RATED PARTITION", "fire_rating": "1 HR", "source": "sample legend, mark P1",
        "layers": layers(
            json!([{"material": "5/8\" Type C gypsum board", "thickness_in": 0.625, "category": "board"}]),
            json!([{"material": "3 5/8\" 20 ga metal studs", "thickness_in": 3.625, "category": "framing", "spacing_in": 16.0},
                   {"material": "sound batt insulation", "thickness_in": 3.5, "category": "insulation", "in_cavity": true}]),
            json!([{"material": "5/8\" Type C gypsum board", "thickness_in": 0.625, "category": "board"}]))
    });
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [
            {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]},
            {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [1900, -100, 3000, 1000]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [
            {"name": "X1", "thickness_in": 7.25, "from": "pairs", "assembly": exterior},
            {"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": partition}
        ],
        "walls": [
            {"level": "1", "a": [240.0, T], "b": [240.0, 288.0 - T], "wall_type": "P1"},
            {"level": "2", "a": [2240.0, T], "b": [2240.0, 288.0 - T], "wall_type": "P1"}
        ],
        "rooms": [
            {"name": "OFFICE", "number": "101", "level": "1", "materials": {"floor": "LVT-1"}},
            {"name": "KING", "number": "102", "level": "1", "materials": {"floor": "LVT-1"}},
            {"name": "OFFICE", "number": "201", "level": "2", "materials": {"floor": "LVT-1"}},
            {"name": "KING", "number": "202", "level": "2", "materials": {"floor": "LVT-1"}}
        ],
        "unit_instances": [
            {"number": "201", "level": "2", "type": "KING-A"},
            {"number": "202", "level": "2", "type": "KING-ADA"}
        ]
    });
    let mut spec = spec;
    edit(&mut spec);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert!(r["tradePieces"].as_u64().unwrap_or(0) > 0, "the build lays out trade pieces: {r}");
    s
}

fn count(s: &mut Session, q: Value) -> Value {
    s.execute("bim.count", &q).unwrap()
}

fn n(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

/// The built element extents of a part (and type tag) on a level: (dx, dy, dz) in feet.
fn extents(s: &Session, part: &str, ty: Option<&str>, level: &str) -> Vec<[f64; 3]> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some(part))
        .filter(|e| {
            let tags: Vec<String> = e.common.xdata.iter().map(|t| t.value.to_string()).collect();
            tags.get(2).is_some_and(|l| l == level) && ty.is_none_or(|t| tags.iter().any(|x| x == &format!("type:{t}")))
        })
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            Some([(hi[0] - lo[0]) / 12.0, (hi[1] - lo[1]) / 12.0, (hi[2] - lo[2]) / 12.0])
        })
        .collect()
}

#[test]
fn the_build_lays_out_every_trade_and_the_index_counts_it() {
    let mut s = building();
    // Every count is a lookup that equals a full recount.
    let all = count(&mut s, json!({"group_by": "trade", "verify": true}));
    assert_eq!(all["from"], json!("index"));
    assert_eq!(all["verify"]["matches"], json!(true), "{all}");
    let trades: Vec<&str> = all["rows"].as_array().unwrap().iter().filter_map(|r| r["trade"].as_str()).collect();
    for t in ["framing", "drywall", "insulation", "finishes", "concrete", "openings"] {
        assert!(trades.contains(&t), "trade {t} counted: {trades:?}");
    }
    // The partition on level 2 (no door): its Type C board covers both faces between the
    // exterior walls' inside faces. It is built on into the exterior walls; none of its board is
    // inside them (Q6970).
    let p2 = extents(&s, "wall", Some("P1"), "2");
    assert_eq!(p2.len(), 1, "one P1 wall on level 2: {p2:?}");
    let [dx, dy, dz] = p2[0];
    let clear = dx.max(dy) - 2.0 * T / 12.0;
    let face = clear * dz;
    let c2 = count(&mut s, json!({"trade": "drywall", "kind": "sheet", "type": "Type C", "level": "2"}));
    assert!((n(&c2, "area_sf") - 2.0 * face).abs() < 0.05, "Type C on level 2: {c2} vs 2 x {face}");
    // Its sheets: 4' columns of one 10' sheet (the wall is 10' high) on each face.
    let cols = (clear / 4.0).ceil();
    assert_eq!(n(&c2, "count"), 2.0 * cols, "{c2}");
    // On level 1 the door takes its rough opening out of both faces (Q6826): the leaf and the
    // frame allowance the trade rules give an assumed hollow metal frame (1 1/8" each side, 2"
    // over the leaf).
    let c1 = count(&mut s, json!({"trade": "drywall", "kind": "sheet", "type": "Type C", "level": "1"}));
    let doors = extents(&s, "door", None, "1");
    assert_eq!(doors.len(), 1, "the gap is a door: {doors:?}");
    // Level 1's partition is two walls either side of the door (one with the header over it).
    let p1 = extents(&s, "wall", Some("P1"), "1");
    let face1: f64 = (p1.iter().map(|e| e[0].max(e[1])).sum::<f64>() - 2.0 * T / 12.0) * p1[0][2];
    let opening = (36.0 + 2.0 * 1.125) * (84.0 + 2.0) / 144.0;
    assert!((n(&c1, "area_sf") - 2.0 * (face1 - opening)).abs() < 0.6, "Type C on level 1: {c1} vs 2 x ({face1} - {opening})");
    // Studs: the partition's at 16" (steel), the exterior's at 24" (wood, from its text).
    let steel = count(&mut s, json!({"trade": "framing", "kind": "studs", "type": "steel 20 ga", "level": "2"}));
    let len2 = dx.max(dy) * 12.0;
    let layout = ((len2 - 1.25 - 0.625) / 16.0).floor() + 1.0 + 1.0;
    assert_eq!(n(&steel, "count"), layout, "{steel} for a {len2}\" wall");
    let wood = count(&mut s, json!({"trade": "framing", "kind": "stud", "type": "wood 2x6", "group_by": "item"}));
    assert_eq!(wood["rows"][0]["item"], json!("2x6 wood stud"), "{wood}");
    // A wood wall's double top plate and single bottom plate; a steel wall's tracks.
    assert!(n(&count(&mut s, json!({"trade": "framing", "kind": "plate"})), "count") > 0.0);
    let tracks = count(&mut s, json!({"trade": "framing", "kind": "track", "level": "2"}));
    assert!((n(&tracks, "length_ft") - 2.0 * dx.max(dy)).abs() < 0.01, "{tracks}");
    // One header over the door (steel track header) on level 1, none on level 2.
    assert_eq!(n(&count(&mut s, json!({"trade": "framing", "kind": "header", "level": "1", "type": "steel"})), "count"), 1.0);
    assert_eq!(n(&count(&mut s, json!({"trade": "framing", "kind": "header", "level": "2", "type": "steel"})), "count"), 0.0);
    // The slab on grade under level 1: its volume is its area by the default 4".
    let pour = count(&mut s, json!({"trade": "concrete", "kind": "pour"}));
    assert_eq!(n(&pour, "count"), 1.0, "{pour}");
    assert!((n(&pour, "volume_cf") - n(&pour, "area_sf") * 4.0 / 12.0).abs() < 1e-6, "{pour}");
    assert!((n(&pour, "area_sf") - 960.0).abs() < 10.0, "{pour}");
    assert!((n(&pour, "volume_cy") - n(&pour, "volume_cf") / 27.0).abs() < 0.01);
    // Its vapor barrier covers it (rule: 10 mil, 12' rolls lapped 6").
    let vb = count(&mut s, json!({"trade": "concrete", "kind": "vapor_barrier"}));
    assert!(n(&vb, "area_sf") >= n(&pour, "area_sf") - 1.0, "{vb} {pour}");
    // No documents: no upper floor framing, no roof framing, no PT; the report says so.
    assert_eq!(n(&count(&mut s, json!({"trade": "framing", "kind": "joist"})), "count"), 0.0);
    assert_eq!(n(&count(&mut s, json!({"trade": "concrete", "kind": "tendon"})), "count"), 0.0);
    // The rooms' flooring by their finish, paint on the faces that face them.
    let floor = count(&mut s, json!({"trade": "finishes", "kind": "flooring", "group_by": "item"}));
    assert!(floor["rows"].as_array().unwrap().iter().any(|r| r["item"] == json!("flooring LVT-1")), "{floor}");
    let paint = count(&mut s, json!({"trade": "finishes", "kind": "paint", "level": "2", "group_by": "type"}));
    assert!(n(&paint, "area_sf") > 0.0, "{paint}");
    // Doors and windows are counted as themselves; each door has a frame and a hardware set.
    let d = count(&mut s, json!({"trade": "openings", "kind": "door"}));
    let frames = count(&mut s, json!({"trade": "openings", "kind": "frame"}));
    let sets = count(&mut s, json!({"trade": "openings", "kind": "hardware_set"}));
    assert_eq!(n(&d, "count"), n(&frames, "count"));
    assert_eq!(n(&d, "count"), n(&sets, "count"));
    // Pieces are clickable with their properties and source.
    let h = {
        let doc = s.doc().unwrap();
        doc.model
            .iter()
            .find(|e| {
                cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom") && e.common.xdata.iter().any(|t| t.value == "part:atom:stud")
            })
            .map(|e| e.handle.hex())
            .unwrap()
    };
    let el = s.execute("bim.element", &json!({"handle": h})).unwrap();
    assert_eq!(el["piece"]["kind"], json!("stud"), "{el}");
    assert!(el["piece"]["connects"].as_array().is_some_and(|c| !c.is_empty()), "a stud stands on its plate or track: {el}");
    // The pieces' layers start off: the shell stays the view.
    let off = s.doc().unwrap().layers.iter().filter(|l| l.name.starts_with("3D-Atoms-")).all(|l| !l.on);
    assert!(off);
    // The pieces are never clashed (they are the walls' insides).
    let clash = s.execute("bim.clash", &json!({"a": "architecture", "b": "structure"})).unwrap();
    assert!(clash.to_string().len() < 1_000_000);
}

/// The synthetic trade documents of a made-up job, in both formats the readers know.
fn docs_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadaddy-tradeatoms-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let files = [
        (
            "Sample Building Concrete Mix.txt",
            "--- page 1 of 1 ---\nCONCRETE MIX DESIGN\nMIX NUMBER:\n3500 - 5SK 3500PSI - Slab on Grade\n3500 psi at 28 days\n",
        ),
        (
            "Sample PT Slab Design.txt",
            "--- page 1 of 2 ---\nPOST-TENSIONING STEEL SHALL BE 1/2\" DIAMETER, SEVEN WIRE, 270 KSI STRAND\n--- page 2 of 2 ---\nTENDONS @ 6'-0\" O.C. EACH WAY\nTENDON SUPPORT CHAIRS @ 3'-0\" O.C.\n5\" SLAB ON 15 MIL VAPOR RETARDER\n",
        ),
        ("Sample I-Joist Layout.txt", "J1 - 12 @ 16\"\nJ1 - 8 @ 16\"\n11 7/8\" TJI\n"),
        ("Sample Roof Trusses.txt", "Truss: T1\nQty: 6\nSpacing: 24.0 \"\nTruss: T2\nQty: 4\nSpacing: 24.0 \"\n"),
        ("Sample Doors Frames and Hardware.txt", "Hardware Set#: 1\n1 Single\nSize:\n3-0 X 7-0 X 1 3/4\nWood Door X HM Frame\nTot Qty\n3\n"),
        ("Sample Guest Toilet Accessories.txt", "Robe Hook\nAC-1:  RH100   QTY-2\n1 EACH - AC-2: GB36\n"),
        ("Sample Interior Painting.txt", "Interior Primer: latex\nAll areas to receive two (2) coats of latex\n"),
        ("Sample Flooring.txt", "LUXURY VINYL PLANK LVT-1 6\" X 36\"\n"),
        ("Sample Electrical Gear.txt", "PANEL LP1 225A\n"),
    ];
    for (name, body) in files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    dir
}

#[test]
fn the_documents_set_the_pieces_and_their_quantities_are_compared() {
    let mut s = building();
    let dir = docs_dir();
    let r = s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let facts = r["facts"].as_array().unwrap();
    let has = |k: &str| facts.iter().any(|f| f["key"] == json!(k));
    for k in [
        "concrete.strength_psi",
        "concrete.pt",
        "concrete.strand_in",
        "concrete.tendon_spacing_ft",
        "concrete.chair_spacing_ft",
        "concrete.slab_thickness_in",
        "concrete.vapor_mil",
        "framing.floor_framing",
        "framing.joists_listed",
        "framing.joist_spacing_in",
        "framing.roof_framing",
        "framing.trusses_listed",
        "framing.truss_spacing_in",
        "openings.hardware_set",
        "specialties.accessory",
        "finishes.paint_coats",
        "finishes.flooring_piece_sf",
    ] {
        assert!(has(k), "fact {k} read: {r}");
    }
    // The electrical file is not a trade document here.
    assert!(r["files"].as_array().unwrap().iter().all(|f| !f["file"].as_str().unwrap_or("").contains("Electrical")));
    // Each fact cites its file and page.
    let strand = facts.iter().find(|f| f["key"] == json!("concrete.strand_in")).unwrap();
    assert!(strand["source"].as_str().unwrap().contains("Sample PT Slab Design.txt p.1"), "{strand}");
    let b = s.execute("bim.atoms.build", &json!({})).unwrap();
    assert!(b["pieces"].as_u64().unwrap() > 0, "{b}");
    // The PT slab: 5", tendons 6' o.c. each way 1' in from the edges over 40' x 24': 4 the long
    // way (38') and 7 the short way (22'), an anchor at each end, chairs at 3'.
    let pour = count(&mut s, json!({"trade": "concrete", "kind": "pour"}));
    assert!((n(&pour, "volume_cf") - n(&pour, "area_sf") * 5.0 / 12.0).abs() < 1e-6, "{pour}");
    let tendons = count(&mut s, json!({"trade": "concrete", "kind": "tendon"}));
    assert_eq!(n(&tendons, "count"), 11.0, "{tendons}");
    assert!((n(&tendons, "length_ft") - (4.0 * 38.0 + 7.0 * 22.0)).abs() < 0.5, "{tendons}");
    assert!((n(&tendons, "weight_lb") - n(&tendons, "length_ft") * 0.52).abs() < 0.01);
    assert_eq!(n(&count(&mut s, json!({"trade": "concrete", "kind": "anchor"})), "count"), 22.0);
    let chairs = count(&mut s, json!({"trade": "concrete", "kind": "chair"}));
    assert_eq!(n(&chairs, "pieces"), 4.0 * (38.0f64 / 3.0).ceil() + 7.0 * (22.0f64 / 3.0).ceil(), "{chairs}");
    let vb = count(&mut s, json!({"trade": "concrete", "kind": "vapor_barrier", "group_by": "size"}));
    assert_eq!(vb["rows"][0]["size"], json!("15 mil"), "{vb}");
    // The mix on the pour, from the mix submittal.
    let h = {
        let doc = s.doc().unwrap();
        doc.model.iter().find(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:pour")).map(|e| e.handle.hex()).unwrap()
    };
    let el = s.execute("bim.element", &json!({"handle": h})).unwrap();
    assert!(el.to_string().contains("3500 psi"), "{el}");
    // Level 2's floor framed with I-joists at the document's 16" across its 24' span: 30 joists.
    let joists = count(&mut s, json!({"trade": "framing", "kind": "joist", "level": "2"}));
    assert_eq!(n(&joists, "count"), 30.0, "{joists}");
    assert!((n(&joists, "length_ft") - 30.0 * 24.0).abs() < 0.5, "{joists}");
    assert_eq!(n(&count(&mut s, json!({"trade": "framing", "kind": "rim", "level": "2"})), "count"), 4.0);
    // Trusses at 24" over the top storey: 20; roof and subfloor panels 4x8: 30 each.
    let trusses = count(&mut s, json!({"trade": "framing", "kind": "truss"}));
    assert_eq!(n(&trusses, "count"), 20.0, "{trusses}");
    for item in ["subfloor", "roof sheathing"] {
        let panels = count(&mut s, json!({"trade": "framing", "kind": "sheathing", "item": item}));
        assert_eq!(n(&panels, "count"), 30.0, "{item}: {panels}");
        assert!((n(&panels, "area_sf") - 960.0).abs() < 0.01, "{item}: {panels}");
    }
    // The door takes hardware set 1 (its size) and the set's frame.
    let set = count(&mut s, json!({"trade": "openings", "kind": "hardware_set", "group_by": "item"}));
    assert_eq!(set["rows"][0]["item"], json!("door hardware set 1"), "{set}");
    let frame = count(&mut s, json!({"trade": "openings", "kind": "frame", "group_by": "item"}));
    assert_eq!(frame["rows"][0]["item"], json!("hm frame"), "{frame}");
    // Accessories in the unit rooms (level 2's two): AC-1 one in each, AC-2's one in the
    // accessible unit.
    let ta1 = count(&mut s, json!({"trade": "specialties", "kind": "accessory", "item": "AC-1", "group_by": "room"}));
    assert_eq!(n(&ta1, "count"), 2.0, "{ta1}");
    assert_eq!(ta1["rows"].as_array().unwrap().len(), 2, "one in each unit room: {ta1}");
    let ta2 = count(&mut s, json!({"trade": "specialties", "kind": "accessory", "item": "AC-2", "group_by": "room"}));
    assert_eq!(ta2["rows"].as_array().unwrap().len(), 1);
    assert_eq!(ta2["rows"][0]["room"], json!("KING 202"), "the accessible unit: {ta2}");
    // Paint: a primer and two finish coats; flooring pieces by the 6" x 36" plank.
    let coats = count(&mut s, json!({"trade": "finishes", "kind": "paint", "level": "2", "group_by": "type"}));
    let primer = coats["rows"].as_array().unwrap().iter().find(|r| r["type"] == json!("primer")).map(|r| n(r, "area_sf")).unwrap();
    let finish = coats["rows"].as_array().unwrap().iter().find(|r| r["type"] == json!("finish coat")).map(|r| n(r, "area_sf")).unwrap();
    // (each total rounded to the hundredth: up to 0.015 apart)
    assert!((finish - 2.0 * primer).abs() < 0.02, "{coats}");
    let fl = count(&mut s, json!({"trade": "finishes", "kind": "flooring", "level": "1"}));
    assert!(n(&fl, "pieces") >= n(&fl, "area_sf") / 1.5, "{fl}");
    // The report: per level and trade, and the documents' quantities beside the model's.
    let rep = s.execute("bim.atoms.report", &json!({})).unwrap();
    let cmp = rep["compare"].as_array().unwrap();
    let row = |what: &str| cmp.iter().find(|c| c["what"] == json!(what)).cloned().unwrap_or(Value::Null);
    assert_eq!(row("floor joists")["documents"], json!(20.0), "{rep}");
    assert_eq!(row("floor joists")["model"], json!(30.0));
    assert_eq!(row("roof trusses")["documents"], json!(10.0));
    assert_eq!(row("roof trusses")["model"], json!(20.0));
    assert_eq!(row("doors (hardware sets' openings)")["documents"], json!(1.0));
    assert!(rep["answer_ms"]["studs"].as_f64().is_some());
    assert!(rep["levels"].as_array().unwrap().len() >= 2);
    assert!(rep["totals"]["concrete"]["pour"]["volume_cy"].as_f64().unwrap() > 0.0);
    assert!(
        rep["totals"]["drywall"]["sheet"]["with_waste"]["area_sf"].as_f64().unwrap() > rep["totals"]["drywall"]["sheet"]["area_sf"].as_f64().unwrap()
    );
    // The rules say where each value came from.
    let rules = s.execute("bim.atoms.rules", &json!({"section": "concrete"})).unwrap();
    assert_eq!(rules["rules"]["concrete"]["chair_spacing_ft"]["from"], json!("documents"), "{rules}");
    assert_eq!(rules["rules"]["concrete"]["rebar_stock_ft"]["from"], json!("defaults"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn project_rules_and_penetrations_change_the_pieces() {
    let mut s = building();
    let before = n(&count(&mut s, json!({"trade": "framing", "kind": "stud", "type": "steel", "level": "2"})), "count");
    // A person sets the partition's studs to 24" o.c.: fewer studs.
    s.execute("project.rules.set", &json!({"domain": "stud_layout", "key": "P1", "value": "24", "reason": "value engineering"})).unwrap();
    s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let after = n(&count(&mut s, json!({"trade": "framing", "kind": "stud", "type": "steel", "level": "2"})), "count");
    assert!(after < before, "{after} < {before}");
    // Only the framing was laid out again: the drywall is as it was.
    assert_eq!(count(&mut s, json!({"trade": "drywall", "verify": true}))["verify"]["matches"], json!(true));
    // A duct run through the rated partition: one firestop where it passes, linked to both.
    {
        let d = s.doc_mut().unwrap();
        let mut m = cadaddy_doc::Mesh { vertices: Vec::new(), faces: Vec::new(), kind: cadaddy_doc::MeshKind::Polyface };
        // 12" x 12" duct at y=200, 9' up, from x=100 to x=400 on level 1.
        let (y0, y1, z0, z1) = (194.0, 206.0, 102.0, 114.0);
        for (x, y, z) in
            [(100.0, y0, z0), (400.0, y0, z0), (400.0, y1, z0), (100.0, y1, z0), (100.0, y0, z1), (400.0, y0, z1), (400.0, y1, z1), (100.0, y1, z1)]
        {
            m.vertices.push(cadaddy_geom::Vec3::new(x, y, z));
        }
        for f in [[3u32, 2, 1, 0], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
            m.faces.push(cadaddy_doc::MeshFace { v: f.to_vec(), hidden: 0 });
        }
        let t = |v: &str| cadaddy_doc::RawTag { code: 1000, value: v.into() };
        let xdata = vec![
            cadaddy_doc::RawTag { code: 1001, value: "CADADDY_WALLGEN".into() },
            t("mep"),
            t("1"),
            t("0"),
            t("system:SA"),
            t("kind:duct"),
            t("part:segment"),
            t("size:12x12"),
        ];
        d.add(
            &cadaddy_doc::Space::Model,
            cadaddy_doc::Common { layer: "M-DUCT".into(), xdata: xdata.into(), ..Default::default() },
            cadaddy_doc::EntityKind::Mesh(m),
        )
        .unwrap();
    }
    s.execute("bim.atoms.build", &json!({"trades": ["firestopping"]})).unwrap();
    let fs = count(&mut s, json!({"trade": "firestopping", "kind": "firestop", "group_by": "type"}));
    assert_eq!(n(&fs, "count"), 1.0, "{fs}");
    assert_eq!(fs["rows"][0]["type"], json!("1 HR"));
}

/// A wall type set again with a corrected build-up (Q6506: steel studs read from a legend,
/// then wood studs): the walls are laid out with the new layers only, never both; the drywall and
/// insulation stay one layer each. An assembly given two framing layers of the same depth on the
/// same side is laid out as given and flagged.
#[test]
fn a_wall_type_set_again_is_framed_once() {
    let mut s = building();
    let sheets_sf = |s: &mut Session| n(&count(s, json!({"trade": "drywall", "kind": "sheet", "type": "Type C", "level": "2"})), "area_sf");
    let batt_sf = |s: &mut Session| n(&count(s, json!({"trade": "insulation", "level": "2"})), "area_sf");
    let (board0, batt0) = (sheets_sf(&mut s), batt_sf(&mut s));
    assert!(board0 > 0.0 && batt0 > 0.0);
    let steel0 = n(&count(&mut s, json!({"trade": "framing", "kind": "stud", "type": "steel", "level": "2"})), "count");
    assert!(steel0 > 0.0);
    let wood = json!({"tag": "P1", "description": "RATED PARTITION", "fire_rating": "1 HR", "layers": layers(
        json!([{"material": "5/8\" Type C gypsum board", "thickness_in": 0.625, "category": "board"}]),
        json!([{"material": "2x4 wood studs @ 16\" o.c.", "thickness_in": 3.625, "category": "framing"},
               {"material": "sound batt insulation", "thickness_in": 3.5, "category": "insulation", "in_cavity": true}]),
        json!([{"material": "5/8\" Type C gypsum board", "thickness_in": 0.625, "category": "board"}]))});
    let set = s.execute("bspec.set", &json!({"spec": {"wall_types": [{"name": "P1", "assembly": wood}]}})).unwrap();
    let p1 = set["spec"]["wall_types"].as_array().and_then(|t| t.iter().find(|t| t["name"] == json!("P1"))).cloned().unwrap();
    assert_eq!(p1["assembly"]["layers"].as_array().map(Vec::len), Some(4), "the new build-up only: {p1}");
    let r = s.execute("model.build", &json!({"force": true})).unwrap();
    assert!(r["tradesMissing"].get("wall types framed twice").is_none(), "{}", r["tradesMissing"]);
    let steel = n(&count(&mut s, json!({"trade": "framing", "kind": "stud", "type": "steel", "level": "2"})), "count");
    let wood_studs = n(&count(&mut s, json!({"trade": "framing", "kind": "stud", "type": "wood", "level": "2"})), "count");
    assert_eq!(steel, 0.0, "no steel studs left beside the wood ones");
    assert!(wood_studs > 0.0, "the wall is framed in wood");
    assert!((sheets_sf(&mut s) - board0).abs() < 0.05, "one board layer per face: {} vs {board0}", sheets_sf(&mut s));
    // One batt per bay (wood studs are wider than steel, so the bays are a little narrower; a
    // second framing layer would double it).
    let batt = batt_sf(&mut s);
    assert!(batt > 0.95 * batt0 && batt <= batt0 + 0.05, "one batt per bay: {batt} vs {batt0}");

    // A legend that really gives two framing layers of the same depth on the core: laid out as
    // given, flagged as a likely duplicate.
    let twice = json!({"tag": "P1", "layers": layers(json!([]),
        json!([{"material": "3 5/8\" 20 ga metal studs", "thickness_in": 3.625, "category": "framing"},
               {"material": "2x4 wood studs", "thickness_in": 3.625, "category": "framing"}]), json!([]))});
    let set = s.execute("bspec.set", &json!({"spec": {"wall_types": [{"name": "P1", "assembly": twice}]}})).unwrap();
    assert!(set["warnings"].to_string().contains("framed twice"), "{}", set["warnings"]);
    let r = s.execute("model.build", &json!({"force": true})).unwrap();
    let flag = r["tradesMissing"]["wall types framed twice"].as_str().unwrap_or_default().to_string();
    assert!(flag.contains("P1"), "{}", r["tradesMissing"]);
}

/// Q6519: an exterior wall type's finish layers (stucco on its lath and barrier) are laid out as
/// pieces and counted in the takeoff; what the assembly leaves out is laid in by rule, marked
/// inferred with the rule as its basis.
#[test]
fn exterior_finish_layers_are_pieces_in_the_takeoff() {
    let mut s = building();
    let stucco = json!({"tag": "X1", "description": "EXTERIOR WALL", "external": true, "source": "sample legend, mark X1", "layers": layers(
        json!([{"material": "7/8\" portland cement stucco", "thickness_in": 0.875, "category": "finish"},
               {"material": "3/4\" rigid insulation", "thickness_in": 0.75, "category": "insulation"},
               {"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing"}]),
        json!([{"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "category": "framing"}]),
        json!([{"material": "5/8\" gypsum board", "thickness_in": 0.625, "category": "board"}]))});
    s.execute("bspec.set", &json!({"spec": {"wall_types": [{"name": "X1", "assembly": stucco}]}})).unwrap();
    let r = s.execute("model.build", &json!({"force": true})).unwrap();
    let by = &r["tradePiecesByTrade"]["cladding"];
    for kind in ["plaster", "lath", "weather_barrier", "screed", "control_joint"] {
        assert!(by[kind].as_u64().unwrap_or(0) > 0, "{kind} laid out: {by}");
    }
    // The takeoff: the plaster covers the exterior walls' outer faces; the lath the same area,
    // the barrier twice it (two layers over wood-based sheathing), each with its waste.
    let rep = s.execute("bim.atoms.report", &json!({"trade": "cladding"})).unwrap();
    let t = &rep["totals"]["cladding"];
    let plaster = n(&t["plaster"], "area_sf");
    assert!(plaster > 1000.0, "{t}");
    assert!((n(&t["lath"], "area_sf") - plaster).abs() < 0.5, "{t}");
    assert!((n(&t["weather_barrier"], "area_sf") - 2.0 * plaster).abs() < 1.0, "{t}");
    assert!((n(&t["plaster"]["with_waste"], "area_sf") - plaster * 1.1).abs() < 0.05, "{t}");
    assert!(n(&t["plaster"], "volume_cy") > 0.0 && n(&t["screed"], "length_ft") > 0.0, "{t}");
    assert!(rep["levels"].as_array().is_some_and(|l| l.len() == 2), "both storeys: {rep}");
    let lath = count(&mut s, json!({"trade": "cladding", "kind": "lath"}));
    assert_eq!(n(&lath, "count"), n(&t["lath"], "count"), "{lath}");
    // What it is by the documents: the plaster drawn, the lath and barrier laid in by rule.
    let pv = s.execute("bim.provenance", &json!({})).unwrap();
    let bases = pv["bases"].to_string();
    assert!(bases.contains("ASTM C1063") && bases.contains("2510.6"), "{bases}");
}

#[test]
fn hostile_params_never_panic() {
    let mut s = Session::new();
    assert!(s.execute("bim.atoms.build", &json!({})).is_err(), "no walls built yet");
    assert!(s.execute("bim.atoms.build", &json!({"trades": ["nonsense"]})).is_err());
    assert!(s.execute("bim.atoms.build", &json!({"trades": 7})).is_err());
    assert!(s.execute("bim.atoms.docs", &json!({})).is_err());
    assert!(s.execute("bim.atoms.docs", &json!({"paths": []})).is_err());
    assert!(s.execute("bim.atoms.docs", &json!({"paths": ["/no/such/folder/anywhere"]})).is_err());
    assert!(s.execute("bim.atoms.report", &json!({"group_by": "colour"})).is_err());
    assert!(s.execute("bim.atoms.rules", &json!({"section": "nothing"})).is_err());
    assert!(s.execute("bim.count", &json!({"group_by": "trade"})).is_ok());
    assert!(s.execute("bim.count", &json!({"group_by": "nonsense"})).is_err());
    let r = s.execute("bim.atoms.report", &json!({"level": 5, "trade": null})).unwrap();
    assert!(r["levels"].as_array().unwrap().is_empty());
}

/// The plan box (min, max; x, y, z, sheet units) of each piece of `kind`.
fn piece_boxes(s: &Session, kind: &str) -> Vec<([f64; 3], [f64; 3])> {
    let tag = format!("part:atom:{kind}");
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom") && e.common.xdata.iter().any(|t| t.value == tag))
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            Some((lo, hi))
        })
        .collect()
}

/// Q6508: each item of a door's hardware set is its own piece on the door (not one "set"
/// piece): its kind, item, finish and maker from the schedule, as many as the set lists per
/// door, where trade practice puts it, sided by the door's drawn swing.
#[test]
fn each_hardware_item_of_a_doors_set_is_its_own_piece() {
    let mut s = building();
    let dir = std::env::temp_dir().join(format!("cadaddy-hwitems-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let schedule = "--- page 1 of 1 ---\nFinish Hardware Schedule\nHardware Set#: 4\nQty Units   Door#   Door Location   Hand   Label\n\
1 Single   D1   Office To Unit   RH\n--------------------------\n1 Single   Size: 3-0 X 7-0 X 1 3/4   Wood Door X HM Frame\n\
Tot Qty Qty   UOM   Manf   Item Type   Item Series/Description   Finish\n\
3   3   EA   MK1   Hinge - 4-1/2 x 4-1/2   H-100 4.5x4.5   F1\n\
1   1   EA   MK2   Lever Lockset (office)   L-20   F1\n\
1   1   EA   MK3   Closer   C-300   ALUM\n\
1   1   EA   MK4   Wall Stop   S-5   F2\n\
1   1   EA   MK4   Door Viewer   V-2   F1\n\
3   3   EA   MK4   Silencer   SL-1   GREY\n\
___________________________\n";
    std::fs::write(dir.join("Sample Doors Frames and Hardware.txt"), schedule).unwrap();
    let r = s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let items = r["facts"].as_array().unwrap().iter().filter(|f| f["key"] == json!("openings.hardware_item")).count();
    assert_eq!(items, 6, "each schedule item read: {r}");
    s.execute("bim.atoms.build", &json!({"trades": ["openings"]})).unwrap();
    // One door (level 1): the set's counts per door.
    assert_eq!(n(&count(&mut s, json!({"trade": "openings", "kind": "door"})), "count"), 1.0);
    for (kind, want) in [("hinge", 3.0), ("lockset", 1.0), ("closer", 1.0), ("stop", 1.0), ("viewer", 1.0), ("silencer", 3.0)] {
        let c = count(&mut s, json!({"trade": "openings", "kind": kind}));
        assert_eq!(n(&c, "count"), want, "{kind}: {c}");
    }
    // The set itself stays (what is bought as a set), its items linked to it.
    assert_eq!(n(&count(&mut s, json!({"trade": "openings", "kind": "hardware_set"})), "count"), 1.0);
    let hinge = count(&mut s, json!({"trade": "openings", "kind": "hinge", "group_by": "item"}));
    assert_eq!(hinge["rows"][0]["item"], json!("Hinge - 4-1/2 x 4-1/2 H-100 4.5x4.5"), "{hinge}");
    // A hinge's properties: finish and maker from the schedule, its set, its door's hand.
    let ps = {
        let doc = s.doc().unwrap();
        let e = doc.model.iter().find(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:hinge")).unwrap();
        cadaddy_doc::props::read(&e.common.xdata)
    };
    let prop = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
    assert_eq!((prop("finish"), prop("manufacturer"), prop("model"), prop("set")), ("F1".into(), "MK1".into(), "H-100 4.5x4.5".into(), "4".into()));
    assert_eq!(prop("hand"), "RH (the door's drawn swing)");
    assert!(prop("source_rule").contains("Sample Doors Frames and Hardware.txt p.1"), "{}", prop("source_rule"));
    assert!(prop("position").contains("10\" from the floor"), "{}", prop("position"));
    // Where trade practice puts them: the door's opening runs along x = 240 from y = 100 (its
    // hinge, the swing's centre) to y = 136, 84" high. Hinges on the hinge jamb, the top one's
    // top 5" below the head, the bottom one's bottom 10" above the floor; the lever by the
    // latch edge with its centre 38" up; the closer at the head; the viewer 58" up.
    let hinges = piece_boxes(&s, "hinge");
    assert_eq!(hinges.len(), 3);
    assert!(hinges.iter().all(|(lo, hi)| (lo[1] + hi[1]) / 2.0 < 106.0), "hinges on the hinge side: {hinges:?}");
    let top = hinges.iter().map(|(_, hi)| hi[2]).fold(f64::NEG_INFINITY, f64::max);
    let bottom = hinges.iter().map(|(lo, _)| lo[2]).fold(f64::INFINITY, f64::min);
    let door = piece_boxes(&s, "frame");
    let head = door.iter().map(|(_, hi)| hi[2]).fold(f64::NEG_INFINITY, f64::max);
    assert!((head - top - 5.0).abs() < 0.01, "top hinge 5\" below the head ({head}): {top}");
    assert!((bottom - 10.0).abs() < 0.01, "bottom hinge 10\" up: {bottom}");
    let lever = piece_boxes(&s, "lockset");
    let (lo, hi) = lever[0];
    assert!((lo[1] + hi[1]) / 2.0 > 125.0, "the lever on the latch side: {lever:?}");
    assert!(((lo[2] + hi[2]) / 2.0 - 38.0).abs() < 0.01, "lever 38\" up: {lever:?}");
    let closer = piece_boxes(&s, "closer");
    assert!(closer[0].1[2] > head - 5.0, "closer at the head: {closer:?}");
    let viewer = piece_boxes(&s, "viewer");
    assert!(((viewer[0].0[2] + viewer[0].1[2]) / 2.0 - 58.0).abs() < 0.01, "{viewer:?}");
    // The stop behind the swing (the leaf opens toward +x), on the floor.
    let stop = piece_boxes(&s, "stop");
    assert!(stop[0].0[0] > 250.0 && stop[0].0[2] < 4.0, "{stop:?}");
    // The door carries its hand; the report sets the schedule's totals beside the model's.
    let rep = s.execute("bim.atoms.report", &json!({})).unwrap();
    let cmp = rep["compare"].as_array().unwrap();
    let row = |what: &str| cmp.iter().find(|c| c["what"] == json!(what)).cloned().unwrap_or(Value::Null);
    assert_eq!((row("door hardware: hinge")["documents"].clone(), row("door hardware: hinge")["model"].clone()), (json!(3.0), json!(3.0)), "{rep}");
    assert_eq!(row("door hardware: silencer")["model"], json!(3.0), "{rep}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q6913: the mounting heights the set's notes list for door hardware (a door hardware list's
/// items: levers, the panic bar's centreline, pulls) are the items' heights, each saying the note;
/// with no note, the kind's default, said to be one. The strike meets the lever. Another list's
/// pull station is no door pull.
#[test]
fn door_hardware_takes_the_heights_the_notes_list() {
    let set = |with_notes: bool| -> Session {
        let mut s = building_with(|spec| {
            if with_notes {
                let note = |subject: &str, inches: f64, text: &str| json!({"sheet": "G-9", "subject": subject, "inches": inches, "datum": "centre", "text": text});
                spec["mount_notes"] = json!([
                    note("FIRE ALARM DEVICES: PULL STATIONS", 48.0, "FIRE ALARM DEVICES: PULL STATIONS = 48\""),
                    note("DOOR HARDWARE: PUSH PLATES", 44.0, "DOOR HARDWARE (TO C.L.): PUSH PLATES = 44\""),
                    note("DOOR HARDWARE: PULL HANDLES", 43.0, "DOOR HARDWARE (TO C.L.): PULL HANDLES = 43\""),
                    note("DOOR HARDWARE: KNOBS/ LEVERS", 41.0, "DOOR HARDWARE (TO C.L.): KNOBS/ LEVERS = 41\""),
                    note("DOOR HARDWARE: PANIC EXIT", 39.5, "DOOR HARDWARE (TO C.L.): PANIC EXIT = 39.5\", CENTERLINE OF BAR"),
                ]);
            }
        });
        let dir = std::env::temp_dir().join(format!("cadaddy-hwnotes-{with_notes}-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let schedule = "--- page 1 of 1 ---\nFinish Hardware Schedule\nHardware Set#: 7\nQty Units   Door#   Door Location   Hand   Label\n\
1 Single   D1   Office To Unit   RH\n--------------------------\n1 Single   Size: 3-0 X 7-0 X 1 3/4   Wood Door X HM Frame\n\
Tot Qty Qty   UOM   Manf   Item Type   Item Series/Description   Finish\n\
3   3   EA   MK1   Hinge - 4-1/2 x 4-1/2   H-100 4.5x4.5   F1\n\
1   1   EA   MK2   Lever Lockset (office)   L-20   F1\n\
1   1   EA   MK5   Exit Device   X-90   F1\n\
1   1   EA   MK6   Door Pull   P-12   F1\n\
1   1   EA   MK6   Strike   ST-4   F1\n\
___________________________\n";
        std::fs::write(dir.join("Sample Doors Frames and Hardware.txt"), schedule).unwrap();
        s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
        let r = s.execute("bim.atoms.build", &json!({"trades": ["openings"]})).unwrap();
        eprintln!("door hardware (notes {with_notes}): {}", r["checks"]["doorHardware"]);
        let _ = std::fs::remove_dir_all(&dir);
        s
    };
    let centre = |s: &Session, kind: &str| -> f64 {
        let b = piece_boxes(s, kind);
        assert_eq!(b.len(), 1, "{kind}: {b:?}");
        (b[0].0[2] + b[0].1[2]) / 2.0
    };
    let said = |s: &Session, kind: &str| -> String {
        let doc = s.doc().unwrap();
        let e = doc.model.iter().find(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}"))).unwrap();
        cadaddy_doc::props::read(&e.common.xdata).get("mount_height").map(|p| p.text()).unwrap_or_default()
    };

    let s = set(true);
    for (kind, want, note) in [
        ("lockset", 41.0, "KNOBS/ LEVERS = 41"),
        ("exit_device", 39.5, "PANIC EXIT = 39.5"),
        ("push_pull", 43.0, "PULL HANDLES = 43"),
        ("strike", 41.0, "KNOBS/ LEVERS = 41"),
    ] {
        let z = centre(&s, kind);
        eprintln!("{kind}: centre {z:.2}\" ({})", said(&s, kind));
        assert!((z - want).abs() < 0.01, "{kind} centre {want}\" by the note: {z}");
        let m = said(&s, kind);
        assert!(m.contains("sheet G-9") && m.contains(note) && m.contains("to its centre"), "{kind}: {m}");
    }

    // No notes: the kinds' defaults, said to be.
    let s = set(false);
    assert!((centre(&s, "lockset") - 38.0).abs() < 0.01);
    assert!((centre(&s, "push_pull") - 42.0).abs() < 0.01);
    assert!((centre(&s, "strike") - 38.0).abs() < 0.01, "the strike meets the lever");
    let m = said(&s, "lockset");
    assert!(m.contains("default") && m.contains("no note"), "{m}");
}

/// Q6626: reading more documents adds to what the spec keeps. A joist layout read after the
/// toilet accessories leaves the accessories (and the build keeps their pieces); a fact gives way
/// only to one of the same key and scope, a document read again replaces its own facts, and
/// clearing is asked for.
#[test]
fn documents_read_later_add_to_the_kept_facts() {
    let mut s = building();
    let root = std::env::temp_dir().join(format!("cadaddy-docsadd-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&root);
    let put = |dir: &str, name: &str, body: &str| -> String {
        let d = root.join(dir);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(name);
        std::fs::write(&f, body).unwrap();
        f.to_string_lossy().to_string()
    };
    let acc = put("a", "Sample Guest Toilet Accessories.txt", "Robe Hook\nAC-1:  RH100   QTY-2\n1 EACH - AC-2: GB36\n");
    let hw =
        put("b", "Sample Doors Frames and Hardware.txt", "Hardware Set#: 1\n1 Single\nSize:\n3-0 X 7-0 X 1 3/4\nWood Door X HM Frame\nTot Qty\n3\n");
    let joists = put("c", "Sample I-Joist Layout.txt", "J1 - 12 @ 16\"\nJ1 - 8 @ 16\"\n11 7/8\" TJI\n");
    let paint1 = put("d", "Sample Interior Painting.txt", "Interior Primer: latex\nAll areas to receive two (2) coats of latex\n");
    let paint2 = put("e", "Sample Exterior Painting.txt", "All areas to receive two (2) coats of latex\n");
    let kept = |s: &mut Session| -> Vec<Value> { s.execute("bim.atoms.rules", &json!({})).unwrap()["facts"].as_array().unwrap().clone() };
    let keys = |f: &[Value], trade: &str| f.iter().filter(|x| x["trade"] == json!(trade)).count();
    let docs = |s: &mut Session, p: Value| s.execute("bim.atoms.docs", &p).unwrap();

    docs(&mut s, json!({"paths": [acc, hw]}));
    s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).unwrap();
    let accessories = n(&count(&mut s, json!({"trade": "specialties", "kind": "accessory"})), "count");
    assert!(accessories > 0.0, "the accessories are built");
    let before = kept(&mut s);
    let (spec_n, open_n) = (keys(&before, "specialties"), keys(&before, "openings"));
    assert!(spec_n > 0 && open_n > 0, "{before:?}");

    // The joist layout: its facts added, every other trade's kept.
    let r = docs(&mut s, json!({"paths": [joists]}));
    let after = kept(&mut s);
    eprintln!("kept facts before the joist read {}, after {}", before.len(), after.len());
    assert!(after.iter().any(|f| f["source"].as_str().unwrap_or("").contains("I-Joist")), "{after:?}");
    assert_eq!((keys(&after, "specialties"), keys(&after, "openings")), (spec_n, open_n), "kept: {after:?}");
    assert_eq!(r["kept"].as_u64().unwrap() as usize, after.len(), "{r}");
    s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).unwrap();
    assert_eq!(n(&count(&mut s, json!({"trade": "specialties", "kind": "accessory"})), "count"), accessories, "the accessories stay");

    // The same key and scope from another document: the one read last.
    docs(&mut s, json!({"paths": [paint1]}));
    docs(&mut s, json!({"paths": [paint2]}));
    let coats: Vec<Value> = kept(&mut s).into_iter().filter(|f| f["key"] == json!("finishes.paint_coats")).collect();
    assert_eq!(coats.len(), 1, "{coats:?}");
    assert_eq!(coats[0]["number"], json!(2.0), "{coats:?}");
    assert!(coats[0]["source"].as_str().unwrap().contains("Exterior Painting"), "{coats:?}");

    // A document read again replaces its own facts whole: AC-2 left out of the new copy is gone.
    std::fs::write(&acc, "Robe Hook\nAC-1:  RH100   QTY-2\n").unwrap();
    docs(&mut s, json!({"paths": [acc.clone()]}));
    let now = kept(&mut s);
    let scopes: Vec<String> =
        now.iter().filter(|f| f["key"] == json!("specialties.accessory")).map(|f| f["scope"].as_str().unwrap_or("").to_string()).collect();
    assert!(scopes.iter().any(|x| x.contains("AC-1")) && !scopes.iter().any(|x| x.contains("AC-2")), "{scopes:?}");
    assert!(now.iter().any(|f| f["source"].as_str().unwrap_or("").contains("I-Joist")) && keys(&now, "openings") == open_n, "{now:?}");
    // The read list keeps each document once.
    let spec: Value = serde_json::from_str(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let files: Vec<&str> = spec["trades"]["read"].as_array().unwrap().iter().map(|f| f["file"].as_str().unwrap()).collect();
    assert_eq!(files.len(), 5, "accessories, hardware, joists and the two painting files, each once: {files:?}");

    // Clearing is an explicit request.
    docs(&mut s, json!({"paths": [joists], "replace": true}));
    let cleared = kept(&mut s);
    assert!(cleared.iter().all(|f| f["trade"] == json!("framing")) && !cleared.is_empty(), "{cleared:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// A built MEP run piece as a box body: from `x0` to `x1` at `y`, 2" square, 8'6" up, on level 1.
fn add_run(s: &mut Session, x0: f64, x1: f64, y: f64) -> cadaddy_doc::Handle {
    let d = s.doc_mut().unwrap();
    let mut m = cadaddy_doc::Mesh { vertices: Vec::new(), faces: Vec::new(), kind: cadaddy_doc::MeshKind::Polyface };
    let (y0, y1, z0, z1) = (y - 1.0, y + 1.0, 101.0, 103.0);
    for (x, y, z) in [(x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0), (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)] {
        m.vertices.push(cadaddy_geom::Vec3::new(x, y, z));
    }
    for f in [[3u32, 2, 1, 0], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
        m.faces.push(cadaddy_doc::MeshFace { v: f.to_vec(), hidden: 0 });
    }
    let t = |v: &str| cadaddy_doc::RawTag { code: 1000, value: v.into() };
    let xdata = vec![
        cadaddy_doc::RawTag { code: 1001, value: "CADADDY_WALLGEN".into() },
        t("mep"),
        t("1"),
        t("0"),
        t("system:E-POWER"),
        t("kind:conduit"),
        t("part:segment"),
        t("size:1\""),
    ];
    d.add(
        &cadaddy_doc::Space::Model,
        cadaddy_doc::Common { layer: "E-CONDUIT".into(), xdata: xdata.into(), ..Default::default() },
        cadaddy_doc::EntityKind::Mesh(m),
    )
    .unwrap()
}

/// The firestops' plan centres (sheet units), sorted by y.
fn firestop_spots(s: &Session) -> Vec<[f64; 2]> {
    let mut v: Vec<[f64; 2]> = piece_boxes(s, "firestop").iter().map(|(lo, hi)| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]).collect();
    v.sort_by(|a, b| a[1].total_cmp(&b[1]));
    v
}

/// Q6781: a firestop exists exactly where a penetrant crosses a rated wall and follows that
/// crossing. Three conduits through the rated partition get three firestops; one moved 3 ft
/// along the wall takes its firestop to the new crossing, one cut back short of the wall loses
/// its firestop, and the partition moved over takes the remaining firestops with it. The index
/// counts what is there.
#[test]
fn firestops_follow_their_crossings_after_edits() {
    let mut s = building();
    let a = add_run(&mut s, 100.0, 400.0, 50.0);
    let b = add_run(&mut s, 100.0, 400.0, 180.0);
    let c = add_run(&mut s, 100.0, 400.0, 240.0);
    s.execute("bim.atoms.build", &json!({"trades": ["firestopping"]})).unwrap();
    let spots = firestop_spots(&s);
    assert_eq!(spots.len(), 3, "{spots:?}");
    for (p, y) in spots.iter().zip([50.0, 180.0, 240.0]) {
        assert!((p[0] - 240.0).abs() < 1.0 && (p[1] - y).abs() < 1.0, "{p:?} at the crossing (240, {y})");
    }
    let untouched = firestop_at(&s, 240.0);
    // One conduit moved 3 ft along the wall: its firestop goes to the new crossing.
    s.execute("move", &json!({"handles": [a.hex()], "delta": [0.0, 36.0]})).unwrap();
    // Another cut back short of the wall (it now ends at x = 190).
    s.execute("scale", &json!({"handles": [b.hex()], "base": [100.0, 180.0], "factor": 0.3})).unwrap();
    let spots = firestop_spots(&s);
    assert_eq!(spots.len(), 2, "one firestop per crossing, none where no run passes: {spots:?}");
    assert!((spots[0][0] - 240.0).abs() < 1.0 && (spots[0][1] - 86.0).abs() < 1.0, "the moved run's firestop: {spots:?}");
    assert!((spots[1][0] - 240.0).abs() < 1.0 && (spots[1][1] - 240.0).abs() < 1.0, "the untouched run's firestop: {spots:?}");
    assert_eq!(firestop_at(&s, 240.0), untouched, "the crossing nothing moved keeps its firestop");
    let fs = count(&mut s, json!({"trade": "firestopping", "kind": "firestop", "verify": true}));
    assert_eq!(n(&fs, "count"), 2.0, "{fs}");
    assert_eq!(fs["verify"]["matches"], json!(true), "{fs}");
    // The rated partition (its two pieces either side of the door) moved 2 ft over: its
    // firestops stand at the runs' new crossings.
    let walls = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "type:P1") && e.common.xdata.get(2).is_some_and(|t| t.value == "1"))
        .map(|e| e.handle)
        .collect::<Vec<_>>();
    assert_eq!(walls.len(), 2, "{walls:?}");
    s.execute("move", &json!({"handles": walls.iter().map(|h| h.hex()).collect::<Vec<_>>(), "delta": [24.0, 0.0]})).unwrap();
    let spots = firestop_spots(&s);
    assert_eq!(spots.len(), 2, "{spots:?}");
    assert!(spots.iter().all(|p| (p[0] - 264.0).abs() < 1.0), "at the moved wall: {spots:?}");
    // Undo puts back the firestops with the wall.
    s.execute("undo", &json!({})).unwrap();
    assert!(firestop_spots(&s).iter().all(|p| (p[0] - 240.0).abs() < 1.0));
    // A firestop a person moved stays where they put it, and still stands for its crossing: the
    // run edited again gets no second one.
    let c_stop = firestop_at(&s, 240.0).unwrap();
    s.execute("move", &json!({"handles": [c_stop.hex()], "delta": [0.0, 6.0]})).unwrap();
    s.execute("move", &json!({"handles": [c.hex()], "delta": [10.0, 0.0]})).unwrap();
    let spots = firestop_spots(&s);
    assert_eq!(spots.len(), 2, "{spots:?}");
    assert!((spots[1][1] - 246.0).abs() < 1.0, "the person's spot kept: {spots:?}");
    // A riser through level 2's floor: its floor firestop (on level 2's plan) moves with it.
    let riser = {
        let d = s.doc_mut().unwrap();
        let mut m = cadaddy_doc::Mesh { vertices: Vec::new(), faces: Vec::new(), kind: cadaddy_doc::MeshKind::Polyface };
        for (x, y, z) in [(59.0, 59.0, 60.0), (61.0, 59.0, 60.0), (61.0, 61.0, 60.0), (59.0, 61.0, 60.0)].into_iter().chain([
            (59.0, 59.0, 180.0),
            (61.0, 59.0, 180.0),
            (61.0, 61.0, 180.0),
            (59.0, 61.0, 180.0),
        ]) {
            m.vertices.push(cadaddy_geom::Vec3::new(x, y, z));
        }
        for f in [[3u32, 2, 1, 0], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
            m.faces.push(cadaddy_doc::MeshFace { v: f.to_vec(), hidden: 0 });
        }
        let t = |v: &str| cadaddy_doc::RawTag { code: 1000, value: v.into() };
        let xdata = vec![
            cadaddy_doc::RawTag { code: 1001, value: "CADADDY_WALLGEN".into() },
            t("mep"),
            t("1"),
            t("0"),
            t("kind:pipe"),
            t("part:segment"),
            t("size:2\""),
        ];
        let c = cadaddy_doc::Common { layer: "P-PIPE".into(), xdata: xdata.into(), ..Default::default() };
        d.add(&cadaddy_doc::Space::Model, c, cadaddy_doc::EntityKind::Mesh(m)).unwrap()
    };
    s.execute("bim.atoms.build", &json!({"trades": ["firestopping"]})).unwrap();
    let floor = |s: &Session| piece_boxes(s, "firestop").into_iter().filter(|(lo, _)| lo[0] > 1000.0).collect::<Vec<_>>();
    let was = floor(&s);
    assert_eq!(was.len(), 1, "{was:?}");
    s.execute("move", &json!({"handles": [riser.hex()], "delta": [24.0, 12.0]})).unwrap();
    let now = floor(&s);
    assert_eq!(now.len(), 1, "{now:?}");
    assert!((now[0].0[0] - was[0].0[0] - 24.0).abs() < 0.5 && (now[0].0[1] - was[0].0[1] - 12.0).abs() < 0.5, "{was:?} → {now:?}");
}

/// The firestop element at the crossing at `y`.
fn firestop_at(s: &Session, y: f64) -> Option<cadaddy_doc::Handle> {
    let tag = "part:atom:firestop";
    s.doc().unwrap().model.iter().filter(|e| e.common.xdata.iter().any(|t| t.value == tag)).find_map(|e| {
        let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
        let n = m.vertices.len().max(1) as f64;
        let cy = m.vertices.iter().map(|v| v.y).sum::<f64>() / n;
        ((cy - y).abs() < 1.0).then_some(e.handle)
    })
}

/// Q6775: wall paint is laid to the room's finished ceiling, not the wall's top. Level 2's walls
/// stand 10' (to the floor over them), its rooms' ceilings are at 9': every wall paint piece
/// stands from the floor to the ceiling, never above it.
#[test]
fn wall_paint_stops_at_the_rooms_ceiling() {
    let s = building();
    let ceilings: Vec<f64> = {
        let d = s.doc().unwrap();
        d.model
            .iter()
            .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("ceiling"))
            .filter_map(|e| match &e.kind {
                cadaddy_doc::EntityKind::Mesh(m) => m.vertices.iter().map(|v| v.z).reduce(f64::min),
                _ => None,
            })
            .collect()
    };
    // Level 2 (its floor at 10'): its rooms' ceilings at 9' over it.
    let l2 = ceilings.iter().copied().filter(|z| *z > 120.0).reduce(f64::min).expect("level 2 has a ceiling");
    assert!((l2 - 228.0).abs() < 1.0, "{ceilings:?}");
    // The wall paint (standing pieces; a ceiling's paint is a flat plate) on level 2.
    let paint: Vec<([f64; 3], [f64; 3])> =
        piece_boxes(&s, "paint").into_iter().filter(|(lo, hi)| lo[2] >= 120.0 - 1e-6 && hi[2] - lo[2] > 12.0).collect();
    assert!(paint.len() >= 4, "{paint:?}");
    for (lo, hi) in &paint {
        assert!(hi[2] <= l2 + 0.5, "a wall paint piece above the ceiling: {lo:?} {hi:?} (ceiling at {l2})");
        assert!((lo[2] - 120.0).abs() < 0.5 && (hi[2] - l2).abs() < 0.5, "floor to ceiling: {lo:?} {hi:?}");
    }
}

/// A box mesh element of the build: `tags` after the app id (made-as, level, index, more).
fn add_box(s: &mut Session, lo: [f64; 3], hi: [f64; 3], tags: &[&str], props: &[(&str, &str)]) {
    use cadaddy_engine::doc::props::{self, Prop, Props, Source};
    let d = s.doc_mut().unwrap();
    let mut m = cadaddy_doc::Mesh { vertices: Vec::new(), faces: Vec::new(), kind: cadaddy_doc::MeshKind::Polyface };
    for (x, y, z) in [
        (lo[0], lo[1], lo[2]),
        (hi[0], lo[1], lo[2]),
        (hi[0], hi[1], lo[2]),
        (lo[0], hi[1], lo[2]),
        (lo[0], lo[1], hi[2]),
        (hi[0], lo[1], hi[2]),
        (hi[0], hi[1], hi[2]),
        (lo[0], hi[1], hi[2]),
    ] {
        m.vertices.push(cadaddy_geom::Vec3::new(x, y, z));
    }
    for f in [[3u32, 2, 1, 0], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
        m.faces.push(cadaddy_doc::MeshFace { v: f.to_vec(), hidden: 0 });
    }
    let mut xdata = vec![cadaddy_doc::RawTag { code: 1001, value: "CADADDY_WALLGEN".into() }];
    xdata.extend(tags.iter().map(|t| cadaddy_doc::RawTag { code: 1000, value: (*t).into() }));
    let mut store = Props::default();
    for (k, v) in props {
        store.set(k, Prop::new(json!(v), Source::print("Sample Sheet P-201", None)));
    }
    let xdata = if props.is_empty() { xdata } else { props::write(&xdata, &store) };
    d.add(
        &cadaddy_doc::Space::Model,
        cadaddy_doc::Common { layer: "0".into(), xdata: xdata.into(), ..Default::default() },
        cadaddy_doc::EntityKind::Mesh(m),
    )
    .unwrap();
}

/// Q6780: the layer values the legends and typical details state are applied over the type's
/// defaults: the exterior batts take the R-value legend's value (not the rules' R-19 for a 5½"
/// cavity), the face board behind a tub is the detail's moisture resistant board on the face the
/// tub stands against only, and a riser's floor firestop takes the floor/ceiling assembly's
/// rating. Without the legends nothing changes (the defaults, as before).
#[test]
fn legend_and_detail_layer_values_replace_the_defaults() {
    let unnamed_batt = |spec: &mut Value| {
        for l in spec["wall_types"][0]["assembly"]["layers"].as_array_mut().unwrap() {
            if l["category"] == json!("insulation") {
                l["material"] = json!("5 1/2\" batt insulation");
            }
        }
    };
    let layer_docs = json!({
        "r_values": [{"scope": "walls", "value": "R-20", "source": "X-501", "quote": "WALLS: R-20 (BATT INSULATION)"}],
        "conditions": [{"scope": "wet_fixture", "value": "5/8\" TYPE X MOISTURE RESISTANT GYP. BD.", "product": "MOISTURE",
            "source": "X-601", "quote": "5/8\" TYPE X MOISTURE RESISTANT GYP. BD. BEHIND TUB/SHOWER ENCLOSURE"}],
        "ratings": [{"scope": "floor", "value": "1 HR", "source": "X-001", "quote": "FLOOR/CEILING ASSEMBLY: 1 HR"}]
    });
    let fixtures = |s: &mut Session| {
        // A tub on level 2 against the partition's face towards room 202; a riser through level
        // 2's floor.
        add_box(
            s,
            [2240.0 + HALF + 0.5, 150.0, 120.0],
            [2240.0 + HALF + 30.5, 210.0, 140.0],
            &["device", "2", "0"],
            &[("kind", "plumbing_fixture"), ("type", "BATHTUB")],
        );
        add_box(s, [100.0, 50.0, 100.0], [104.0, 54.0, 130.0], &["mep", "1", "0", "system:EA", "kind:duct", "part:segment", "size:4x4"], &[]);
        s.execute("bim.atoms.build", &json!({})).unwrap();
    };
    // Without the legends and details: the rules' defaults.
    let mut plain = building_with(unnamed_batt);
    fixtures(&mut plain);
    let batts = count(&mut plain, json!({"trade": "insulation", "kind": "batt", "group_by": "type"}));
    let types: Vec<&str> = batts["rows"].as_array().unwrap().iter().filter_map(|r| r["type"].as_str()).collect();
    assert!(types.contains(&"R-19") && !types.contains(&"R-20"), "{batts}");
    assert_eq!(n(&count(&mut plain, json!({"trade": "drywall", "kind": "sheet", "type": "Moisture resistant"})), "count"), 0.0);
    let fs = count(&mut plain, json!({"trade": "firestopping", "kind": "firestop", "group_by": "type"}));
    assert!(fs["rows"].as_array().unwrap().iter().any(|r| r["type"] == json!("floor (its rating not read)")), "{fs}");
    let type_c = n(&count(&mut plain, json!({"trade": "drywall", "kind": "sheet", "type": "Type C", "level": "2"})), "count");

    // With them.
    let mut s = building_with(|spec| {
        unnamed_batt(spec);
        spec["trades"] = json!({"layer_docs": layer_docs.clone()});
    });
    fixtures(&mut s);
    let ext = count(&mut s, json!({"trade": "insulation", "kind": "batt", "group_by": "type"}));
    let rows = ext["rows"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["type"] == json!("R-20")), "{ext}");
    assert!(!rows.iter().any(|r| r["type"] == json!("R-19")), "no exterior batt keeps the default: {ext}");
    // The partition's sound batts (an interior type) are not the envelope's.
    assert!(rows.iter().any(|r| r["type"] == json!("R-13")), "{ext}");
    // A batt says where its R-value came from and what the default was.
    let batt = piece_props(&s, "batt", "R-20");
    assert_eq!(batt.get("r_value_default").map(|p| p.text()).as_deref(), Some("R-19"), "{batt:?}");
    for k in ["r_value", "type"] {
        assert!(batt.get(k).and_then(|p| p.source.doc.as_deref()).is_some_and(|d| d.contains("X-501")), "{k}: {batt:?}");
    }
    // The tub's face: moisture resistant sheets where the tub stands, on that face only.
    let mr = count(&mut s, json!({"trade": "drywall", "kind": "sheet", "type": "Moisture resistant", "level": "2", "group_by": "item"}));
    let mr_n = n(&mr, "count");
    assert!((2.0..=3.0).contains(&mr_n), "the sheet columns behind the 60\" tub: {mr}");
    assert!(mr["rows"][0]["item"].as_str().unwrap_or_default().starts_with("5/8\" TYPE X MOISTURE RESISTANT"), "{mr}");
    let left = n(&count(&mut s, json!({"trade": "drywall", "kind": "sheet", "type": "Type C", "level": "2"})), "count");
    assert_eq!(left + mr_n, type_c, "the other sheets stay the type's");
    let sheet = piece_props(&s, "sheet", "Moisture resistant");
    assert!(sheet.get("type_board").is_some_and(|p| p.text().starts_with("Type C")), "{sheet:?}");
    assert!(sheet.get("type").and_then(|p| p.source.doc.as_deref()).is_some_and(|d| d.contains("X-601")), "{sheet:?}");
    let faces: std::collections::BTreeSet<String> = {
        let d = s.doc().unwrap();
        d.model
            .iter()
            .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:sheet") && prop(e, "type") == "Moisture resistant")
            .map(|e| prop(e, "face"))
            .collect()
    };
    assert_eq!(faces.len(), 1, "one face: {faces:?}");
    // The riser's floor firestop is rated as the floor/ceiling assembly.
    let fs = count(&mut s, json!({"trade": "firestopping", "kind": "firestop", "group_by": "type"}));
    let fsr = fs["rows"].as_array().unwrap();
    assert!(fsr.iter().any(|r| r["type"] == json!("1 HR")), "{fs}");
    assert!(!fsr.iter().any(|r| r["type"] == json!("floor (its rating not read)")), "{fs}");
    eprintln!("layer values: without the legends {batts} / {type_c} Type C sheets on level 2; with them {ext} / {mr} / {fs}");
}

/// A property of an element as text (empty: none).
fn prop(e: &cadaddy_doc::Entity, key: &str) -> String {
    cadaddy_engine::doc::props::read(&e.common.xdata).get(key).map(|p| p.text()).unwrap_or_default()
}

/// The properties of a trade piece of `kind` whose type is `ty`.
fn piece_props(s: &Session, kind: &str, ty: &str) -> cadaddy_engine::doc::props::Props {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .find(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}")) && prop(e, "type") == ty)
        .map(|e| cadaddy_engine::doc::props::read(&e.common.xdata))
        .unwrap_or_else(|| panic!("a {kind} of type {ty}"))
}

/// Q6777: a made-up two-storey building (two 40' x 24' storeys, 10' floor to floor, 11 7/8"
/// joists under level 2): on level 1 a full-height partition at 20' between a guest room with a
/// rated gypsum ceiling (two layers of 5/8" Type X on 1/2" resilient channel under the joists,
/// drawn on the reflected ceiling plan at `room_ceiling_in`) and a corridor with a lay-in tile
/// ceiling at 8'-0".
fn membrane_building(room_ceiling_in: f64) -> Session {
    let mut s = Session::new();
    storey(&mut s, 0.0, false, 1);
    storey(&mut s, 2000.0, false, 2);
    let partition = json!({
        "tag": "P1", "description": "RATED PARTITION", "fire_rating": "1 HR", "source": "sample legend, mark P1",
        "layers": layers(
            json!([{"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board"}]),
            json!([{"material": "3 5/8\" 20 ga metal studs", "thickness_in": 3.625, "category": "framing", "spacing_in": 16.0}]),
            json!([{"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board"}]))
    });
    let board = |m: &str| json!({"material": m, "thickness_in": 0.625, "category": "board"});
    let sq = |x0: f64, y0: f64, x1: f64, y1: f64| json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [
            {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]},
            {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [1900, -100, 3000, 1000]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "P1"}],
        "wall_types": [{"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": partition}],
        "stack": true,
        "floor_framing": [{"level": "2", "member": "joist", "depth_in": 11.875, "spacing_in": 24.0, "source": "sample framing plan"}],
        "ceiling_types": [
            {"name": "R1", "description": "RATED GYPSUM CEILING", "kind": "gypsum", "fire_rating": "1 HR",
             "layers": [board("5/8\" Type X gypsum board"), board("5/8\" Type X gypsum board"),
                        {"material": "1/2\" resilient channel @ 16\" o.c.", "thickness_in": 0.5, "category": "furring", "spacing_in": 16}]},
            {"name": "D", "description": "2X2 ACOUSTICAL TILE IN EXPOSED GRID", "kind": "grid", "grid_in": [24, 24],
             "layers": [{"material": "5/8\" acoustical ceiling tile", "thickness_in": 0.625, "category": "tile"}]}
        ],
        "rooms": [
            {"name": "GUEST", "number": "101", "level": "1"},
            {"name": "CORRIDOR", "number": "102", "level": "1"},
            {"name": "GUEST", "number": "201", "level": "2"},
            {"name": "CORRIDOR", "number": "202", "level": "2"}
        ],
        "rcp": {"ceilings": [
            {"level": "1", "room": "101", "outline": sq(T, T, 240.0 - HALF, 288.0 - T), "height_ft": room_ceiling_in / 12.0, "ceiling_type": "R1", "source": "sample RCP"},
            {"level": "1", "room": "102", "outline": sq(240.0 + HALF, T, 480.0 - T, 288.0 - T), "height_ft": 8, "ceiling_type": "D", "source": "sample RCP"}
        ]}
    });
    let r = s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    assert!(r["errors"].as_array().is_none_or(|e| e.is_empty()), "{r}");
    s.execute("model.build", &json!({})).unwrap();
    s
}

/// The level 1 wall board sheets (standing pieces from the floor) of the partition at 20': its
/// face towards the guest room (x < 20') and towards the corridor, their tops; and the bottom of
/// the joists over level 1.
fn partition_board_tops(s: &Session) -> (Vec<f64>, Vec<f64>, f64) {
    let joists = piece_boxes(s, "joist").into_iter().map(|(lo, _)| lo[2]).filter(|z| *z < 120.0).reduce(f64::min).expect("joists under level 2");
    let (mut room, mut corridor) = (Vec::new(), Vec::new());
    for (lo, hi) in piece_boxes(s, "sheet") {
        if lo[2] > 1.0 || hi[2] - lo[2] < 24.0 || hi[0] - lo[0] > 1.0 {
            continue;
        }
        let x = (lo[0] + hi[0]) / 2.0;
        if (236.0..240.0).contains(&x) {
            room.push(hi[2]);
        } else if (240.0..244.0).contains(&x) {
            corridor.push(hi[2]);
        }
    }
    (room, corridor, joists)
}

/// Q6777: each face of a wall is boarded up to what is over that face. A full-height partition
/// between a guest room with a rated gypsum ceiling under the joists and a corridor with a lay-in
/// ceiling: the room's face stops at the underside of the membrane as it is built (stacked under
/// the joists: their bottom less the 1/2" channel and two 5/8" layers), not at the 8'-10" the
/// ceiling plan draws, and not at the framing; the corridor's face runs past the lay-in ceiling
/// to the wall's head under the joists. The paint stops where the board does.
#[test]
fn wall_board_stops_at_the_ceiling_membrane_on_each_face() {
    let s = membrane_building(106.0);
    let (room, corridor, joists) = partition_board_tops(&s);
    assert!((joists - 107.375).abs() < 0.01, "11 7/8\" joists under level 2's floor: {joists}");
    let membrane = joists - 1.75;
    assert!(room.len() >= 6 && corridor.len() >= 6, "{room:?} {corridor:?}");
    for z in &room {
        assert!((z - membrane).abs() < 0.01, "the room's face stops at the membrane's underside {membrane}: {room:?}");
    }
    for z in &corridor {
        assert!((z - joists).abs() < 0.01, "the corridor's face runs past the lay-in ceiling to the joists {joists}: {corridor:?}");
    }
    // Every level 1 wall sheet facing the guest room stays under its membrane, and says why.
    let d = s.doc().unwrap();
    let mut lowered = 0;
    for e in d.model.iter().filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:sheet")) {
        let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { continue };
        let (x0, x1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(v.x), a.1.max(v.x)));
        let z1 = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        let props = cadaddy_doc::props::read(&e.common.xdata);
        let face_room = props.get("room").map(|p| p.text()).unwrap_or_default();
        let wall_face = props.get("face").is_some_and(|f| f.text().starts_with("side"));
        if wall_face && face_room.contains("101") && x1 < 240.0 && z1 < 120.0 && x0 > 1.0 {
            assert!(z1 <= membrane + 0.01, "a sheet in the guest room above its membrane: top {z1}");
            if props.get("top_by").is_some() {
                lowered += 1;
                assert!(props.get("design_top_in").is_some() && props.get("top_in").is_some());
            }
        }
    }
    assert!(lowered >= 6, "the lowered sheets keep their design top beside the one built: {lowered}");
    // The wall paint on the guest room's side stops at the membrane too; the corridor's at its tile.
    let paint: Vec<([f64; 3], [f64; 3])> = piece_boxes(&s, "paint").into_iter().filter(|(lo, hi)| lo[2] < 1.0 && hi[2] > 24.0).collect();
    let tops =
        |x0: f64, x1: f64| paint.iter().filter(|(lo, hi)| (x0..x1).contains(&((lo[0] + hi[0]) / 2.0))).map(|(_, hi)| hi[2]).collect::<Vec<_>>();
    assert!(tops(236.0, 240.0).iter().all(|z| (z - membrane).abs() < 0.01) && !tops(236.0, 240.0).is_empty(), "{paint:?}");
    assert!(tops(240.0, 244.0).iter().all(|z| (z - 96.0).abs() < 0.01) && !tops(240.0, 244.0).is_empty(), "{paint:?}");
}

/// Q6777: a gypsum ceiling the plan draws under the membrane's place on the framing (within the
/// rule's 3") is still fastened to it: the board stops at the lower of the two, the ceiling as
/// built.
#[test]
fn wall_board_stops_at_a_ceiling_drawn_under_its_membrane() {
    let s = membrane_building(104.5);
    let (room, corridor, joists) = partition_board_tops(&s);
    assert!(!room.is_empty() && room.iter().all(|z| (z - 104.5).abs() < 0.01), "{room:?}");
    assert!(!corridor.is_empty() && corridor.iter().all(|z| (z - joists).abs() < 0.01), "{corridor:?}");
}

/// The trade pieces laid on a wall (their `host`): their handles and properties.
fn on_wall(s: &Session, wall: &str) -> Vec<(cadaddy_doc::Handle, cadaddy_doc::props::Props)> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom"))
        .map(|e| (e.handle, cadaddy_doc::props::read(&e.common.xdata)))
        .filter(|(_, ps)| ps.get("host").is_some_and(|h| h.text() == wall))
        .collect()
}

fn text_of(ps: &cadaddy_doc::props::Props, key: &str) -> String {
    ps.get(key).map(|p| p.text()).unwrap_or_default()
}

/// The built wall of a type tag on a level (the type it was built as: a retype moves its
/// `type:` tag and keeps the built one as `built_type:`, Q6842).
fn wall_of(s: &Session, ty: &str, level: &str) -> String {
    let d = s.doc().unwrap();
    let built = format!("built_type:{ty}");
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall"))
        .find(|e| {
            let tags: Vec<String> = e.common.xdata.iter().map(|t| t.value.to_string()).collect();
            let as_built = tags.iter().find(|x| x.starts_with("built_type:")).map_or(format!("type:{ty}"), |b| b.replace("built_", ""));
            tags.get(2).is_some_and(|l| l == level)
                && (tags.iter().any(|x| x == &built) || (as_built == format!("type:{ty}") && tags.iter().any(|x| x == &as_built)))
        })
        .map(|e| e.handle.hex())
        .unwrap_or_else(|| panic!("a {ty} wall on level {level}"))
}

/// Every piece on a wall is its type's: laid out for it, none of the old type's materials left,
/// no board on the stucco face; the new type's rigid insulation, faced batts and stucco are there.
fn assert_laid_as_exterior(pieces: &[(cadaddy_doc::Handle, cadaddy_doc::props::Props)], what: &str) {
    assert!(!pieces.is_empty(), "{what}: pieces on the wall");
    let summary: Vec<String> = pieces
        .iter()
        .map(|(_, ps)| format!("{}/{}/{}/{}", text_of(ps, "trade"), text_of(ps, "item"), text_of(ps, "wall_type"), text_of(ps, "face")))
        .collect();
    for (_, ps) in pieces {
        let wt = text_of(ps, "wall_type");
        assert!(wt.is_empty() || wt == "X2", "{what}: a piece laid out for {wt}: {summary:?}");
        assert!(!text_of(ps, "item").to_ascii_lowercase().contains("sound batt"), "{what}: the old acoustic batts stayed: {summary:?}");
        assert!(!(text_of(ps, "trade") == "drywall" && text_of(ps, "face") == "side 1"), "{what}: gypsum board on the stucco face: {summary:?}");
    }
    let has = |trade: &str, word: &str| {
        pieces.iter().any(|(_, ps)| text_of(ps, "trade") == trade && text_of(ps, "item").to_ascii_lowercase().contains(word))
    };
    assert!(has("insulation", "rigid"), "{what}: the continuous rigid insulation: {summary:?}");
    assert!(has("insulation", "thermal batt"), "{what}: the faced thermal batts: {summary:?}");
    assert!(pieces.iter().any(|(_, ps)| text_of(ps, "trade") == "cladding"), "{what}: the stucco: {summary:?}");
    assert!(has("drywall", "type c"), "{what}: the inside face's board: {summary:?}");
}

/// Q6782: a wall's layers belong to its type. Setting its type (interior partition → exterior
/// wall) re-lays its layer pieces from the new type on that wall only; a hand-edited piece the new
/// type also has stays, one it hasn't goes; a rebuild keeps it so.
#[test]
fn a_wall_retyped_takes_its_new_types_layers() {
    let mut s = building();
    let exterior = json!({"tag": "X2", "description": "EXTERIOR WALL", "external": true, "source": "sample legend, mark X2", "layers": layers(
        json!([{"material": "7/8\" portland cement stucco", "thickness_in": 0.875, "category": "finish"},
               {"material": "1\" continuous rigid insulation", "thickness_in": 1.0, "category": "insulation"},
               {"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing"}]),
        json!([{"material": "3 5/8\" 20 ga metal studs", "thickness_in": 3.625, "category": "framing", "spacing_in": 16.0},
               {"material": "kraft-faced thermal batt insulation", "thickness_in": 3.5, "category": "insulation", "in_cavity": true}]),
        json!([{"material": "5/8\" Type C gypsum board", "thickness_in": 0.625, "category": "board"}]))});
    s.execute("bspec.set", &json!({"spec": {"wall_types": [{"name": "X2", "thickness_in": 4.875, "from": "pairs", "assembly": exterior}]}})).unwrap();
    let wall = wall_of(&s, "P1", "1");
    let other = wall_of(&s, "P1", "2");
    let before = on_wall(&s, &wall);
    let other_before = on_wall(&s, &other).len();
    assert!(before.iter().any(|(_, ps)| text_of(ps, "item").to_ascii_lowercase().contains("sound batt")), "the partition's batts");
    // Two pieces edited by hand: a stud (the new type has the same studs) and a board on side 1
    // (the new type's side 1 is stucco).
    let stud = before.iter().find(|(_, ps)| text_of(ps, "kind") == "stud" || text_of(ps, "atom") == "stud").map(|(h, _)| h.hex());
    let stud = stud.unwrap_or_else(|| {
        before.iter().find(|(_, ps)| text_of(ps, "item").contains("metal studs")).map(|(h, _)| h.hex()).expect("a stud on the partition")
    });
    let board1 = before
        .iter()
        .find(|(_, ps)| text_of(ps, "trade") == "drywall" && text_of(ps, "face") == "side 1" && text_of(ps, "item").contains("Type C"))
        .map(|(h, _)| h.hex())
        .expect("a side 1 board");
    for h in [&stud, &board1] {
        s.execute("bim.props.set", &json!({"handle": h, "key": "field_note", "value": "checked on site"})).unwrap();
    }
    // The retype.
    let r = s.execute("bim.props.set", &json!({"handle": wall, "key": "type", "value": "X2"})).unwrap();
    assert!(r["relaid"]["walls"] == 1, "the wall's pieces re-laid: {r}");
    let after = on_wall(&s, &wall);
    assert_laid_as_exterior(&after, "after the retype");
    let kept: Vec<String> = after.iter().map(|(h, _)| h.hex()).collect();
    assert!(kept.contains(&stud), "the hand-edited stud the new type also has stays");
    assert!(!kept.contains(&board1), "the hand-edited board the new type hasn't on that face goes");
    let stud_ps = after.iter().find(|(h, _)| h.hex() == stud).map(|(_, ps)| ps.clone()).unwrap();
    assert_eq!(text_of(&stud_ps, "wall_type"), "X2");
    assert_eq!(text_of(&stud_ps, "field_note"), "checked on site", "its edit stays");
    assert!(stud_ps.get("fire_rating").is_none(), "the old type's rating goes: {stud_ps:?}");
    // That wall only.
    let o = on_wall(&s, &other);
    assert_eq!(o.len(), other_before, "the other partition is untouched");
    assert!(o.iter().all(|(_, ps)| {
        let t = text_of(ps, "wall_type");
        t.is_empty() || t == "P1"
    }));
    // Setting it again changes nothing more.
    let again = s.execute("bim.props.set", &json!({"handle": wall, "key": "type", "value": "X2"})).unwrap();
    assert!(again.get("relaid").is_none(), "laid out as its type already: {again}");
    // A rebuild from the prints keeps the retype (an override) and its layers.
    s.execute("model.build", &json!({"force": true})).unwrap();
    let wall = wall_of(&s, "P1", "1");
    let rebuilt = on_wall(&s, &wall);
    assert_laid_as_exterior(&rebuilt, "after a rebuild");
    let props = s.execute("bim.props.get", &json!({"handle": wall})).unwrap();
    assert_eq!(props["elements"][0]["props"]["type"]["value"], "X2", "{props}");
    // The takeoff counts the new type's layers.
    let rep = s.execute("bim.atoms.report", &json!({"trade": "insulation"})).unwrap();
    // (the rigid boards are the new type's: the partitions have none)
    assert!(rep["levels"][0]["level"] == "1" && n(&rep["totals"]["insulation"]["board"], "count") > 0.0, "{rep}");
}

/// A room element's floor outline (plan, sheet units) by its number.
fn room_outline(s: &Session, number: &str) -> Vec<[f64; 2]> {
    let d = s.doc().unwrap();
    let e = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room"))
        .find(|e| e.common.xdata.iter().any(|t| t.value == format!("number:{number}")))
        .unwrap_or_else(|| panic!("room {number}"));
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { panic!("room {number} is a mesh") };
    m.vertices.iter().map(|v| [v.x, v.y]).collect()
}

fn span(pts: &[[f64; 2]], i: usize) -> (f64, f64) {
    pts.iter().map(|p| p[i]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// The finishes pieces of `kind` whose room property names `number`: their properties and plan
/// boxes.
fn finishes_of(s: &Session, kind: &str, number: &str) -> Vec<(cadaddy_doc::props::Props, [f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}")))
        .filter(|e| prop(e, "room").contains(number))
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            Some((cadaddy_doc::props::read(&e.common.xdata), lo, hi))
        })
        .collect()
}

/// The ceiling element of a room (its `room:` tag names the number): handle, plan box, underside.
fn ceiling_of(s: &Session, number: &str) -> (cadaddy_doc::Handle, [f64; 2], [f64; 2], f64) {
    let d = s.doc().unwrap();
    let e = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("ceiling"))
        .find(|e| e.common.xdata.iter().any(|t| t.value.starts_with("room:") && t.value.contains(number)))
        .unwrap_or_else(|| panic!("the ceiling of room {number}"));
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { panic!("a mesh ceiling") };
    let pts: Vec<[f64; 2]> = m.vertices.iter().map(|v| [v.x, v.y]).collect();
    let (x, y) = (span(&pts, 0), span(&pts, 1));
    let z = m.vertices.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
    (e.handle, [x.0, y.0], [x.1, y.1], z)
}

/// Q6816: rooms, flooring, base, paint and ceilings are derived from the walls and ceilings and
/// follow them. Level 2's two rooms either side of a 4 7/8" partition at 20', gypsum ceilings at
/// 9'. The partition moved 1" and thickened to 5 1/2", the first room's ceiling lowered 3/4":
/// both room outlines lie on the partition's new faces, their flooring is the new outline, their
/// base its perimeter, the wall paint on each face stops at the finished ceiling of the room it
/// faces, the lowered ceiling's outline is on the new face and its paint on its underside. Undo
/// puts it all back.
#[test]
fn rooms_and_finishes_follow_their_walls_and_ceilings() {
    let mut s = building();
    let (lo, hi) = (T, 288.0 - T);
    let before_a = room_outline(&s, "201");
    let before_b = room_outline(&s, "202");
    assert!((span(&before_a, 0).1 - (2240.0 - HALF)).abs() < 0.05, "{before_a:?}");
    assert!((span(&before_b, 0).0 - (2240.0 + HALF)).abs() < 0.05, "{before_b:?}");
    let wall = cadaddy_doc::Handle::parse_hex(&wall_of(&s, "P1", "2")).unwrap();
    let (ceil_a, ..) = ceiling_of(&s, "201");
    // Moved 1" and thickened to 5 1/2" about its new centreline, the ceiling lowered 3/4".
    s.execute("3dmove", &json!({"handles": [wall.hex()], "delta": [1.0, 0.0, 0.0]})).unwrap();
    s.execute("3dscale", &json!({"handles": [wall.hex()], "base": [2241.0, 0.0, 0.0], "factor": 5.5 / 4.875, "axis": "x"})).unwrap();
    s.execute("3dmove", &json!({"handles": [ceil_a.hex()], "delta": [0.0, 0.0, -0.75]})).unwrap();
    let (face_a, face_b) = (2241.0 - 2.75, 2241.0 + 2.75);
    let tol = 1.0 / 16.0;
    // The room outlines on the partition's faces now.
    let a = room_outline(&s, "201");
    let b = room_outline(&s, "202");
    assert!((span(&a, 0).1 - face_a).abs() < tol, "room 201 to the partition's new face {face_a}: {a:?}");
    assert!((span(&b, 0).0 - face_b).abs() < tol, "room 202 from the partition's new face {face_b}: {b:?}");
    assert!((span(&a, 0).0 - (2000.0 + T)).abs() < tol && (span(&a, 1).0 - lo).abs() < tol && (span(&a, 1).1 - hi).abs() < tol, "{a:?}");
    // Flooring = the outline; base = its perimeter (no doors on level 2).
    let (wa, wb) = (face_a - (2000.0 + T), (2480.0 - T) - face_b);
    for (number, w) in [("201", wa), ("202", wb)] {
        let floor = finishes_of(&s, "flooring", number);
        assert_eq!(floor.len(), 1, "one flooring piece in {number}");
        let area: f64 = text_of(&floor[0].0, "area_sf").parse().unwrap();
        assert!((area - w * (hi - lo) / 144.0).abs() < 0.05, "{number} flooring {area} sf");
        // (its runs on the faces, Q6866)
        let base = finishes_of(&s, "base", number);
        assert!(base.len() >= 4, "a run on each face of {number}: {}", base.len());
        let len: f64 = base.iter().map(|b| text_of(&b.0, "length_ft").parse::<f64>().unwrap()).sum();
        assert!((len - 2.0 * (w + hi - lo) / 12.0).abs() < 0.05, "{number} base {len} ft");
    }
    // The partition's paint: on each new face, up to the ceiling of the room it faces.
    let (_, c_lo, c_hi, c_z) = ceiling_of(&s, "201");
    assert!((c_z - (228.0 - 0.75)).abs() < 1e-6, "{c_z}");
    assert!((c_hi[0] - face_a).abs() < tol && (c_lo[0] - (2000.0 + T)).abs() < tol, "ceiling 201 outline on the new face: {c_lo:?} {c_hi:?}");
    let paint: Vec<(cadaddy_doc::props::Props, [f64; 3], [f64; 3])> =
        finishes_of(&s, "paint", "20").into_iter().filter(|(ps, ..)| text_of(ps, "host") == wall.hex()).collect();
    assert_eq!(paint.len(), 4, "two coats a face: {:?}", paint.iter().map(|p| (p.1, p.2)).collect::<Vec<_>>());
    for (ps, plo, phi) in &paint {
        let x = (plo[0] + phi[0]) / 2.0;
        let (face, top) = if x < 2241.0 { (face_a, 228.0 - 0.75) } else { (face_b, 228.0) };
        assert!((x - face).abs() < 0.2, "paint on the face {face}: {plo:?} {phi:?}");
        assert!((phi[2] - top).abs() < tol, "paint top {} at the ceiling {top} ({})", phi[2], text_of(ps, "room"));
    }
    // The ceiling's paint under the lowered board, the whole new outline.
    let cpaint: Vec<_> = finishes_of(&s, "paint", "201").into_iter().filter(|(ps, ..)| text_of(ps, "face") == "ceiling").collect();
    assert!(!cpaint.is_empty());
    for (_, plo, phi) in &cpaint {
        assert!(phi[2] <= 228.0 - 0.75 + 1e-6 && phi[2] > 228.0 - 1.0, "ceiling paint on the board: {plo:?} {phi:?}");
        assert!((phi[0] - face_a).abs() < tol, "ceiling paint to the new face: {plo:?} {phi:?}");
    }
    // Undo: the walls, rooms and finishes as before.
    for _ in 0..3 {
        s.execute("undo", &json!({})).unwrap();
    }
    assert_eq!(room_outline(&s, "201"), before_a);
    assert_eq!(room_outline(&s, "202"), before_b);
    // Rebuilt with the partition 7 1/4" thick (retyped by an edit the spec keeps): the rooms are traced on
    // the plan's lines and fitted to the wall as built, their flooring the fitted outline.
    let r =
        s.execute("wall.edit", &json!({"op": "resize", "handle": wall.hex(), "to": [[2240.0, T], [2240.0, 288.0 - T]], "wall_type": "X1"})).unwrap();
    assert_eq!(r["rebuilt"], json!(true), "{r}");
    let a = room_outline(&s, "201");
    let b = room_outline(&s, "202");
    assert!((span(&a, 0).1 - (2240.0 - T / 2.0)).abs() < tol, "{a:?}");
    assert!((span(&b, 0).0 - (2240.0 + T / 2.0)).abs() < tol, "{b:?}");
    let floor = finishes_of(&s, "flooring", "201");
    let area: f64 = text_of(&floor[0].0, "area_sf").parse().unwrap();
    assert!((area - (2240.0 - T / 2.0 - 2000.0 - T) * (hi - lo) / 144.0).abs() < 0.05, "{area}");
}

/// Every finishes piece: handle, kind, item, face, host and box.
type FinishPiece = (cadaddy_doc::Handle, String, String, String, String, [f64; 3], [f64; 3]);

fn finish_pieces(s: &Session) -> Vec<FinishPiece> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom") && prop(e, "trade") == "finishes")
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let kind = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("part:atom:").map(str::to_string)).unwrap_or_default();
            Some((e.handle, kind, prop(e, "item").to_ascii_lowercase(), prop(e, "face"), prop(e, "host"), lo, hi))
        })
        .collect()
}

/// Pairs of finishes pieces of one kind and item on one host face whose boxes overlap by more
/// than 1 sq in (the two largest sides of their common box; coats laid one on the other only
/// touch).
fn doubled(pieces: &[FinishPiece]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in pieces.iter().enumerate() {
        for b in pieces.iter().skip(i + 1) {
            if (&a.1, &a.2, &a.3, &a.4) != (&b.1, &b.2, &b.3, &b.4) {
                continue;
            }
            let mut sides: Vec<f64> = (0..3).map(|k| a.6[k].min(b.6[k]) - a.5[k].max(b.5[k])).collect();
            if sides.iter().any(|x| *x < 0.005) {
                continue;
            }
            sides.sort_by(|x, y| y.total_cmp(x));
            if sides[0] * sides[1] > 1.0 {
                out.push(format!("{} {} {} on {} face {:?}: {:?}-{:?} and {:?}-{:?}", a.1, a.2, a.0.hex(), a.4, a.3, a.5, a.6, b.5, b.6));
            }
        }
    }
    out
}

/// Q6821: a follow re-lay replaces, it never adds. Level 2's partition between rooms 201 and
/// 202, one coat of paint on its face in 201 moved 0.1" by hand; then the partition moved 1/2"
/// and back, two commands. No finish piece is added, none of one item on one face overlaps
/// another, the hand-edited coat stays where the person put it, and the rooms, their areas and
/// their ceilings are where they were.
#[test]
fn a_net_zero_wall_edit_relays_finishes_without_doubling_kept_pieces() {
    let mut s = building();
    let wall = wall_of(&s, "P1", "2");
    let before = finish_pieces(&s);
    assert!(doubled(&before).is_empty(), "as built: {:?}", doubled(&before));
    let (rooms_a, rooms_b) = (room_outline(&s, "201"), room_outline(&s, "202"));
    let (ceil_a, ceil_b) = (ceiling_of(&s, "201"), ceiling_of(&s, "202"));
    // A coat of paint on the partition's face in room 201, moved 0.1" off the face by hand.
    let coat = before
        .iter()
        .filter(|p| p.1 == "paint" && p.4 == wall && p.6[0] < 2240.0)
        .min_by(|a, b| a.0.hex().cmp(&b.0.hex()))
        .unwrap_or_else(|| panic!("paint on the partition in 201: {before:?}"))
        .clone();
    s.execute("3dmove", &json!({"handles": [coat.0.hex()], "delta": [-0.1, 0.0, 0.0]})).unwrap();
    let edited = finish_pieces(&s);
    assert_eq!(edited.len(), before.len());
    for dx in [0.5, -0.5] {
        s.execute("3dmove", &json!({"handles": [wall], "delta": [dx, 0.0, 0.0]})).unwrap();
        let now = finish_pieces(&s);
        assert!(doubled(&now).is_empty(), "after moving the partition {dx}\": {:#?}", doubled(&now));
        assert_eq!(now.len(), before.len(), "after moving the partition {dx}\": as many finish pieces as before");
        let kept = now.iter().find(|p| p.0 == coat.0).unwrap_or_else(|| panic!("the hand-edited coat kept after {dx}\""));
        assert!((kept.5[0] - (coat.5[0] - 0.1)).abs() < 1e-6, "the hand-edited coat where the person put it: {kept:?}");
    }
    // Back where they were: rooms, ceilings, finishes.
    let close =
        |a: &[[f64; 2]], b: &[[f64; 2]]| a.len() == b.len() && a.iter().zip(b).all(|(p, q)| (p[0] - q[0]).abs() < 1e-3 && (p[1] - q[1]).abs() < 1e-3);
    assert!(close(&room_outline(&s, "201"), &rooms_a), "201 back: {:?} was {rooms_a:?}", room_outline(&s, "201"));
    assert!(close(&room_outline(&s, "202"), &rooms_b), "202 back: {:?} was {rooms_b:?}", room_outline(&s, "202"));
    for (was, number) in [(ceil_a, "201"), (ceil_b, "202")] {
        let now = ceiling_of(&s, number);
        assert!(close(&[now.1, now.2], &[was.1, was.2]) && (now.3 - was.3).abs() < 1e-6, "ceiling {number} back: {now:?} was {was:?}");
    }
    let now = finish_pieces(&s);
    for p in &edited {
        let same = now.iter().any(|q| {
            (&q.1, &q.2, &q.3, &q.4) == (&p.1, &p.2, &p.3, &p.4) && (0..3).all(|k| (q.5[k] - p.5[k]).abs() < 1e-3 && (q.6[k] - p.6[k]).abs() < 1e-3)
        });
        assert!(same, "{} {} on {} face {:?} back where it was: {:?}-{:?}", p.1, p.2, p.4, p.3, p.5, p.6);
    }
}

/// A polygon without the points that lie on the line between their neighbours.
fn corners(pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let n = pts.len();
    (0..n)
        .filter_map(|i| {
            let (a, p, b) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let cross = (p[0] - a[0]) * (b[1] - p[1]) - (p[1] - a[1]) * (b[0] - p[0]);
            (cross.abs() > 1e-6).then_some(p)
        })
        .collect()
}

/// Q6821, as a hand-corrected model has it: the partition's face in room 201 painted by one piece
/// a person placed for both coats (a copy of the first thickened across the second, the coats
/// erased),
/// room 202 moved 3" east by hand, so its west edge stands off the partition's face and its
/// east edge inside the exterior wall, and 201's base length and item corrected as properties. The partition moved 1/2" and back: no coat is laid inside the
/// person's piece, the finishes and both rooms end as they started (the corrected base kept), and
/// the edges along walls the edits left alone never moved.
#[test]
fn a_piece_drawn_for_every_coat_and_a_room_off_its_faces_survive_a_net_zero_edit() {
    let mut s = building();
    let wall = wall_of(&s, "P1", "2");
    let coats: Vec<FinishPiece> = finish_pieces(&s).into_iter().filter(|p| p.1 == "paint" && p.4 == wall && p.6[0] < 2240.0).collect();
    assert_eq!(coats.len(), 2, "two coats on the face in 201: {coats:?}");
    let (outer, inner) = if coats[0].5[0] < coats[1].5[0] { (&coats[0], &coats[1]) } else { (&coats[1], &coats[0]) };
    // A copy of the coat on the board (a piece placed by hand), thickened across the coat over
    // it; both coats go.
    let r = s.execute("copy", &json!({"handles": [inner.0.hex()], "delta": [0.0, 0.0, 1.0]})).unwrap();
    let mine = cadaddy_doc::Handle::parse_hex(r["handles"][0].as_str().unwrap_or_else(|| panic!("the copy: {r}"))).unwrap();
    s.execute("3dmove", &json!({"handles": [mine.hex()], "delta": [0.0, 0.0, -1.0]})).unwrap();
    let factor = (inner.6[0] - outer.5[0]) / (inner.6[0] - inner.5[0]);
    s.execute("3dscale", &json!({"handles": [mine.hex()], "base": [inner.6[0], 0.0, 0.0], "factor": factor, "axis": "x"})).unwrap();
    s.execute("erase", &json!({"handles": [outer.0.hex(), inner.0.hex()]})).unwrap();
    let room = |s: &Session, number: &str| -> cadaddy_doc::Handle {
        let d = s.doc().unwrap();
        d.model
            .iter()
            .find(|e| {
                cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("room")
                    && e.common.xdata.iter().any(|t| t.value == format!("number:{number}"))
            })
            .map(|e| e.handle)
            .unwrap()
    };
    let r202 = room(&s, "202");
    s.execute("3dmove", &json!({"handles": [r202.hex()], "delta": [3.0, 0.0, 0.0]})).unwrap();
    // A person's correction of 201's base: its length and its item, as properties.
    let base_of = |s: &Session| -> (cadaddy_doc::Handle, cadaddy_doc::props::Props) {
        let d = s.doc().unwrap();
        d.model
            .iter()
            .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:base") && prop(e, "room").contains("201"))
            .map(|e| (e.handle, cadaddy_doc::props::read(&e.common.xdata)))
            .next()
            .unwrap_or_else(|| panic!("the base in 201"))
    };
    let (b201, _) = base_of(&s);
    s.execute("bim.props.set", &json!({"handles": [b201.hex()], "key": "length_ft", "value": 61.25})).unwrap();
    s.execute("bim.props.set", &json!({"handles": [b201.hex()], "key": "item", "value": "RB-1 rubber base"})).unwrap();
    let start = finish_pieces(&s);
    let (rooms_a, rooms_b) = (corners(&room_outline(&s, "201")), corners(&room_outline(&s, "202")));
    assert!((span(&rooms_b, 0).0 - (2240.0 + HALF + 3.0)).abs() < 1e-6, "202 moved by hand: {rooms_b:?}");
    for dx in [0.5, -0.5] {
        s.execute("3dmove", &json!({"handles": [wall], "delta": [dx, 0.0, 0.0]})).unwrap();
        let now = finish_pieces(&s);
        assert!(doubled(&now).is_empty(), "after moving the partition {dx}\": {:#?}", doubled(&now));
        // The person's piece stays where they put it (and stands in for its own coat while the
        // face is away from it); back on the face, it paints it alone.
        let on: Vec<&FinishPiece> = now.iter().filter(|p| p.1 == "paint" && p.4 == wall && p.6[0] < 2240.0).collect();
        assert!(on.iter().any(|p| p.0 == mine), "the person's piece kept after {dx}\": {on:?}");
        if dx < 0.0 {
            assert_eq!(on.len(), 1, "the person's piece paints the face alone: {on:?}");
        }
        // 202's east edge (along the exterior wall, left alone) never moved.
        assert!(
            (span(&room_outline(&s, "202"), 0).1 - span(&rooms_b, 0).1).abs() < 1e-6,
            "202's east edge after {dx}\": {:?}",
            room_outline(&s, "202")
        );
    }
    let close = |a: &[[f64; 2]], b: &[[f64; 2]]| {
        a.len() == b.len() && a.iter().all(|p| b.iter().any(|q| (p[0] - q[0]).abs() < 1e-3 && (p[1] - q[1]).abs() < 1e-3))
    };
    let (a, b) = (corners(&room_outline(&s, "201")), corners(&room_outline(&s, "202")));
    assert!(close(&a, &rooms_a), "201 back: {a:?} was {rooms_a:?}");
    assert!(close(&b, &rooms_b), "202 back: {b:?} was {rooms_b:?}");
    // The base a person corrected is theirs now (an override): kept with their length.
    let (h, ps) = base_of(&s);
    assert_eq!((h, text_of(&ps, "length_ft").as_str()), (b201, "61.25"), "the person's base: {ps:?}");
    let now = finish_pieces(&s);
    assert_eq!(now.len(), start.len(), "as many finish pieces as before the edits");
    for p in &start {
        let same = now.iter().any(|q| {
            (&q.1, &q.2, &q.3, &q.4) == (&p.1, &p.2, &p.3, &p.4) && (0..3).all(|k| (q.5[k] - p.5[k]).abs() < 1e-3 && (q.6[k] - p.6[k]).abs() < 1e-3)
        });
        assert!(same, "{} {} on {} face {:?} back where it was: {:?}-{:?}", p.1, p.2, p.4, p.3, p.5, p.6);
    }
}

/// Every trade piece hosted on a wall other than its finishes (they follow by Q6816): handle,
/// trade, kind, plan-and-height box.
type WallPiece = (cadaddy_doc::Handle, String, String, [f64; 3], [f64; 3]);

fn wall_pieces(s: &Session, wall: &str) -> Vec<WallPiece> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom"))
        .filter(|e| prop(e, "host") == wall && prop(e, "trade") != "finishes")
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let kind = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("part:atom:").map(str::to_string)).unwrap_or_default();
            Some((e.handle, prop(e, "trade"), kind, lo, hi))
        })
        .collect()
}

/// A built element's plan-and-height box.
fn element_box(s: &Session, h: &str) -> ([f64; 3], [f64; 3]) {
    let d = s.doc().unwrap();
    let e = d.model.get(cadaddy_doc::Handle::parse_hex(h).unwrap()).unwrap();
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { panic!("a mesh") };
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &m.vertices {
        for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[i] = lo[i].min(c);
            hi[i] = hi[i].max(c);
        }
    }
    (lo, hi)
}

/// The pieces of a wall standing outside its body (its plan box now): a tape, compound or screw
/// marker stands up to 1" off its face.
fn outside_body(s: &Session, wall: &str, pieces: &[WallPiece]) -> Vec<String> {
    let (lo, hi) = element_box(s, wall);
    let tol = 1.0 / 32.0;
    pieces
        .iter()
        .filter(|p| {
            let m = if matches!(p.2.as_str(), "tape" | "compound" | "screws") { 1.0 + tol } else { tol };
            (0..2).any(|k| p.3[k] < lo[k] - m || p.4[k] > hi[k] + m)
        })
        .map(|p| {
            format!(
                "{} {} x {:.3}..{:.3} y {:.3}..{:.3} (wall x {:.3}..{:.3} y {:.3}..{:.3})",
                p.1, p.2, p.3[0], p.4[0], p.3[1], p.4[1], lo[0], hi[0], lo[1], hi[1]
            )
        })
        .collect()
}

/// Q6839: a wall edit is a scoped re-layout of that wall. Moved across its length, thickened about
/// its room face and shortened at one end, every trade piece hosted on it (studs, tracks, board,
/// batts) stands in its body and between its ends after each edit, the type's build-up on its
/// centreline now; a stud a person edited moves with it; the other partition is untouched; undo
/// puts every piece back.
#[test]
fn a_wall_edit_carries_its_trade_pieces() {
    let mut s = building();
    let wall = wall_of(&s, "P1", "2");
    let other = wall_of(&s, "P1", "1");
    let start = wall_pieces(&s, &wall);
    let other_start = wall_pieces(&s, &other);
    assert!(start.iter().any(|p| p.1 == "framing") && start.iter().any(|p| p.1 == "drywall"), "{start:?}");
    let bad = outside_body(&s, &wall, &start);
    assert!(bad.is_empty(), "as built: {bad:#?}");
    // A stud a person edited (an override on it).
    let stud = start.iter().filter(|p| p.1 == "framing" && p.2 == "stud" && p.3[1] > 100.0).map(|p| p.0).min().expect("a stud");
    let stud_x = start.iter().find(|p| p.0 == stud).map(|p| p.3[0]).unwrap();
    s.execute("bim.props.set", &json!({"handle": stud.hex(), "key": "field_note", "value": "checked on site"})).unwrap();

    // Moved 1" across its length.
    s.execute("3dmove", &json!({"handles": [wall], "delta": [1.0, 0.0, 0.0]})).unwrap();
    let now = wall_pieces(&s, &wall);
    let bad = outside_body(&s, &wall, &now);
    assert!(bad.is_empty(), "after the move, {} of {} pieces off the wall: {bad:#?}", bad.len(), now.len());
    let st = now.iter().find(|p| p.0 == stud).unwrap_or_else(|| panic!("the edited stud kept: {now:?}"));
    assert!((st.3[0] - (stud_x + 1.0)).abs() < 1e-6, "the edited stud moved with its wall: {st:?} was {stud_x}");

    // Thickened from 4 7/8" to 5 1/2" about its face in room 201.
    let face = 2241.0 - HALF;
    s.execute("3dscale", &json!({"handles": [wall], "base": [face, 0.0, 0.0], "factor": 5.5 / 4.875, "axis": "x"})).unwrap();
    let (lo, hi) = element_box(&s, &wall);
    assert!((lo[0] - face).abs() < 1e-6 && (hi[0] - (face + 5.5)).abs() < 1e-6, "{lo:?} {hi:?}");
    let now = wall_pieces(&s, &wall);
    let bad = outside_body(&s, &wall, &now);
    assert!(bad.is_empty(), "after the re-face, {} of {} pieces off the wall: {bad:#?}", bad.len(), now.len());
    // The type's build-up (4 7/8") centred on the new centreline, each layer its own size (Q6764).
    let centre = face + 2.75;
    let sheets: Vec<&WallPiece> = now.iter().filter(|p| p.2 == "sheet").collect();
    assert!(
        sheets.iter().all(|p| p.3[0] >= centre - HALF - 1e-6 && p.4[0] <= centre + HALF + 1e-6),
        "board in the build-up about {centre}: {sheets:?}"
    );
    assert!(sheets.iter().any(|p| (p.4[0] - (centre + HALF)).abs() < 1e-6), "side 2 board moved with the centreline: {sheets:?}");
    assert!(sheets.iter().any(|p| (p.3[0] - (centre - HALF)).abs() < 1e-6), "side 1 board moved with the centreline: {sheets:?}");
    let studs: Vec<&WallPiece> = now.iter().filter(|p| p.2 == "stud").collect();
    assert!(studs.iter().all(|p| ((p.3[0] + p.4[0]) / 2.0 - centre).abs() < 1e-6), "studs on the centreline {centre}: {studs:?}");

    // Its north end pulled back 12".
    let (y0, y1) = (lo[1], hi[1]);
    s.execute("3dscale", &json!({"handles": [wall], "base": [0.0, y0, 0.0], "factor": (y1 - 12.0 - y0) / (y1 - y0), "axis": "y"})).unwrap();
    let (_, hi2) = element_box(&s, &wall);
    assert!((hi2[1] - (y1 - 12.0)).abs() < 1e-6, "{hi2:?}");
    let now = wall_pieces(&s, &wall);
    let bad = outside_body(&s, &wall, &now);
    assert!(bad.is_empty(), "after the end moved, {} of {} pieces past the wall: {bad:#?}", bad.len(), now.len());

    // That wall only.
    let o = wall_pieces(&s, &other);
    assert_eq!(o.len(), other_start.len(), "the other partition's pieces untouched");
    // Undo puts every piece back.
    for _ in 0..4 {
        s.execute("undo", &json!({})).unwrap();
    }
    let back = wall_pieces(&s, &wall);
    assert_eq!(back.len(), start.len(), "undone: as many pieces");
    for p in &start {
        assert!(
            back.iter().any(|q| q.1 == p.1 && q.2 == p.2 && (0..3).all(|k| (q.3[k] - p.3[k]).abs() < 1e-6 && (q.4[k] - p.4[k]).abs() < 1e-6)),
            "{p:?} back"
        );
    }
}

/// Q6866: base is laid as runs along each wall face of a room at the floor, at its height and
/// thickness, broken where fixed casework or a tub stands against the wall; never one stub in the
/// middle of the room carrying the length. Level 2's two rooms: a 3' base cabinet run against the
/// east wall of 202, a 60" x 30" tub in the north-west corner of 201 (against the north and west
/// walls), a 20" x 24" water closet off the south wall of 201 (base runs on behind it).
#[test]
fn base_is_runs_on_the_wall_faces_broken_at_casework_and_tubs() {
    let mut s = building();
    let (lo, hi) = (T, 288.0 - T);
    let (west, east) = (2000.0 + T, 2480.0 - T);
    let add = |s: &mut Session, v: Value| s.execute("element.add", &v).unwrap_or_else(|e| panic!("{v}: {e}"));
    add(
        &mut s,
        json!({"family": "base_cabinet", "level": "2", "start": [east, 100.0], "end": [east, 136.0], "justify": "left", "size_in": [24.0, 34.5]}),
    );
    add(
        &mut s,
        json!({"family": "plumbing_fixture", "level": "2", "at": [west + 30.0, hi - 15.0], "size_in": [60.0, 30.0, 16.0], "type": "tub shower"}),
    );
    add(
        &mut s,
        json!({"family": "plumbing_fixture", "level": "2", "at": [2100.0, lo + 13.0], "size_in": [20.0, 24.0, 16.0], "type": "water closet"}),
    );
    s.execute("bim.atoms.build", &json!({"trades": ["finishes"]})).unwrap();
    let walls: Vec<([f64; 3], [f64; 3])> = {
        let d = s.doc().unwrap();
        d.model
            .iter()
            .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall"))
            .filter(|e| e.common.xdata.iter().map(|t| t.value.to_string()).nth(2).is_some_and(|l| l == "2"))
            .filter_map(|e| {
                let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
                let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
                for v in &m.vertices {
                    for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                        lo[i] = lo[i].min(c);
                        hi[i] = hi[i].max(c);
                    }
                }
                Some((lo, hi))
            })
            .collect()
    };
    let ext = |a: &[f64; 3], b: &[f64; 3]| [b[0] - a[0], b[1] - a[1]];
    // (201: the tub takes the ends of its north and west runs; 202: the cabinet splits its east run)
    for (number, x0, x1, cut_in, n_runs) in [("201", west, 2240.0 - HALF, 90.0, 4), ("202", 2240.0 + HALF, east, 36.0, 5)] {
        let runs = finishes_of(&s, "base", number);
        assert_eq!(runs.len(), n_runs, "{number}: runs {:?}", runs.iter().map(|r| (r.1, r.2)).collect::<Vec<_>>());
        let perimeter = 2.0 * ((x1 - x0) + (hi - lo));
        let len: f64 = runs.iter().map(|r| text_of(&r.0, "length_ft").parse::<f64>().unwrap()).sum();
        assert!((len * 12.0 - (perimeter - cut_in)).abs() < 1.0, "{number}: base {:.2} in, perimeter {perimeter} less {cut_in}", len * 12.0);
        for (ps, rlo, rhi) in &runs {
            // At the floor, 4" high, 1/8" thick, as long as it says.
            assert!((rlo[2] - 120.0).abs() < 1e-6 && (rhi[2] - 124.0).abs() < 1e-6, "{number}: {rlo:?} {rhi:?}");
            let [dx, dy] = ext(rlo, rhi);
            assert!((dx.min(dy) - 0.125).abs() < 1e-6, "{number}: 1/8\" thick: {rlo:?} {rhi:?}");
            let l: f64 = text_of(ps, "length_ft").parse().unwrap();
            assert!((dx.max(dy) - l * 12.0).abs() < 0.01, "{number}: {l} ft vs {rlo:?} {rhi:?}");
            // Its back on a wall's face, along it.
            let on_face = walls.iter().any(|(wlo, whi)| {
                let thin_x = dx < dy;
                let back_on = |c: f64, f0: f64, f1: f64| (c - f0).abs() < 0.01 || (c - f1).abs() < 0.01;
                if thin_x {
                    (back_on(rlo[0], wlo[0], whi[0]) || back_on(rhi[0], wlo[0], whi[0])) && rlo[1] >= wlo[1] - 0.01 && rhi[1] <= whi[1] + 0.01
                } else {
                    (back_on(rlo[1], wlo[1], whi[1]) || back_on(rhi[1], wlo[1], whi[1])) && rlo[0] >= wlo[0] - 0.01 && rhi[0] <= whi[0] + 0.01
                }
            });
            assert!(on_face, "{number}: a run on a wall face: {rlo:?} {rhi:?}");
            assert!(!text_of(ps, "connects").is_empty(), "{number}: the run names its wall");
        }
        // Nothing stands in the middle of the room.
        let mid = [(x0 + x1) / 2.0, (lo + hi) / 2.0];
        assert!(runs.iter().all(|(_, a, b)| !(a[0] < mid[0] && b[0] > mid[0] && a[1] < mid[1] && b[1] > mid[1])), "{number}: a stub mid-room");
    }
    // What a run stops at says so.
    let r201 = finishes_of(&s, "base", "201");
    assert!(
        r201.iter().any(|r| text_of(&r.0, "ends").contains("tub shower")),
        "{:?}",
        r201.iter().map(|r| text_of(&r.0, "ends")).collect::<Vec<_>>()
    );
    assert!(r201.iter().all(|r| text_of(&r.0, "behind").contains("tub shower")));
}

/// The corner guards of the model: each one's properties, tags and box.
fn guards(s: &Session) -> Vec<(cadaddy_engine::doc::props::Props, Vec<String>, [f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:corner_guard"))
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let tags = e.common.xdata.iter().map(|t| t.value.to_string()).collect();
            Some((cadaddy_engine::doc::props::read(&e.common.xdata), tags, lo, hi))
        })
        .collect()
}

/// Q6869: a plan's general note `PROVIDE … CORNER GUARDS AT ALL EXPOSED CORNERS` builds one
/// guard at each exposed outside corner of the rooms it covers: the free end of a full-height
/// partition in an office gets one at each of its two corners, on the base and up to the
/// ceiling, its wings the note's size, derived from the note; the jambs of a door's opening, the
/// building's outside corners (in no room) and the corners where walls meet get none; and a
/// typical unit's room follows its own sheets, which don't repeat the note: its partition end
/// gets none, and the alternative is said.
#[test]
fn a_general_notes_corner_guards_are_built_at_the_exposed_corners_it_covers() {
    let note = "9. PROVIDE 1 1/2\" X 1 1/2\" FULL HEIGHT MECHANICALLY FASTENED PLASTIC CORNER GUARDS AT ALL EXPOSED CORNERS.";
    // A partition from each storey's north wall stopping 7' 4" short of the south wall, in its
    // west room (on level 2 a typical unit's).
    let mut s = building_drawn(
        |s| {
            layer(s, "A-WALL");
            for ox in [0.0, 2000.0] {
                for dx in [-HALF, HALF] {
                    line(s, [ox + 120.0 + dx, 200.0], [ox + 120.0 + dx, 288.0 - T]);
                }
            }
        },
        |sp| {
            sp["walls"].as_array_mut().unwrap().extend([
                json!({"level": "1", "a": [120.0, 200.0], "b": [120.0, 288.0 - T], "wall_type": "P1"}),
                json!({"level": "2", "a": [2120.0, 200.0], "b": [2120.0, 288.0 - T], "wall_type": "P1"}),
            ]);
            sp["unit_types"] = json!([{"id": "KING-A", "name": "KING", "views": [{"sheet": "A701", "title": "ENLARGED UNIT PLAN"}]}]);
            sp["trades"] = json!({"corner_notes": {"notes": [{
                "sheet": "A101, A102", "levels": ["1", "2"], "note": note,
                "item": "1 1/2\" X 1 1/2\" FULL HEIGHT MECHANICALLY FASTENED PLASTIC CORNER GUARDS", "wing_in": 1.5
            }]}});
        },
    );
    let r = s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).unwrap();
    let g = guards(&s);
    let at: Vec<(f64, f64)> = g.iter().map(|(_, _, lo, hi)| ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0)).collect();
    assert_eq!(g.len(), 2, "two guards, at the office partition's free end: {at:?}; {}", r["checks"]["corner_guards"]);
    for (ps, tags, lo, hi) in &g {
        let p = |k: &str| ps.get(k).map(|v| v.text()).unwrap_or_default();
        // At the partition's end on level 1, one each side of it.
        assert!((lo[1] - 200.0).abs() < 0.2, "at the end (y 200): {lo:?} {hi:?}");
        assert!((lo[0] - (120.0 - HALF)).abs() < 0.2 || (hi[0] - (120.0 + HALF)).abs() < 0.2, "at a corner: {lo:?} {hi:?}");
        // Its wings 1 1/2" along both faces, 1/8" thick round the corner.
        assert!((hi[0] - lo[0] - 1.625).abs() < 0.01 && (hi[1] - lo[1] - 1.625).abs() < 0.01, "{lo:?} {hi:?}");
        // On the 4" base, up to the ceiling (or the wall's top).
        assert!((lo[2] - 4.0).abs() < 1e-6, "on the base: {lo:?}");
        assert!(hi[2] > 96.0 && hi[2] <= 120.0 + 1e-6, "full height: {hi:?}");
        assert!(p("room").contains("101"), "the office: {}", p("room"));
        assert_eq!(p("at"), "exposed outside corner");
        assert!(tags.iter().any(|t| t.contains("CORNER GUARDS")), "{tags:?}");
        // Derived from the note, its basis on it.
        assert!(tags.iter().any(|t| t == "status:derived"), "{tags:?}");
        assert!(tags.iter().any(|t| t.starts_with("basis:") && t.contains("A101") && t.contains("AT ALL EXPOSED CORNERS")), "{tags:?}");
    }
    // The unit's partition end left to its own sheets, and said so.
    let notes = r["notes"].to_string();
    assert!(notes.contains("typical units") && notes.contains("KING-A"), "{notes}");
    assert_eq!(r["checks"]["corner_guards"]["corners"]["in typical units their sheets leave out"], json!(2), "{}", r["checks"]["corner_guards"]);
}

/// The pieces of `kind` (an atom): each one's properties, tags and box.
fn atoms_of(s: &Session, kind: &str) -> Vec<(cadaddy_engine::doc::props::Props, Vec<String>, [f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    let tag = format!("part:atom:{kind}");
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == tag))
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let tags = e.common.xdata.iter().map(|t| t.value.to_string()).collect();
            Some((cadaddy_engine::doc::props::read(&e.common.xdata), tags, lo, hi))
        })
        .collect()
}

/// Level 2's east room split by a cross partition at y = 150 with a 3' door from x = 2320 to 2356
/// (its leaf swinging south, into 202): room 203 north of it, a corridor.
fn with_cross_door(edit: impl Fn(&mut Value)) -> Session {
    building_drawn(
        |s| {
            layer(s, "A-WALL");
            for dy in [-HALF, HALF] {
                line(s, [2240.0 + HALF, 150.0 + dy], [2320.0, 150.0 + dy]);
                line(s, [2356.0, 150.0 + dy], [2480.0 - T, 150.0 + dy]);
            }
            // Its leaf drawn open and its swing.
            line(s, [2320.0, 150.0], [2320.0, 114.0]);
            s.execute("arc", &json!({"center": [2320.0, 150.0], "radius": 36.0, "start": 270.0, "end": 360.0})).unwrap();
            // The threshold's line across the opening (where the rooms' floors meet).
            layer(s, "A-FLOR-THRS");
            line(s, [2320.0, 150.0], [2356.0, 150.0]);
            layer(s, "A-ROOM-NAME");
            text(s, [2360.0, 220.0], "203");
        },
        |sp| {
            sp["walls"].as_array_mut().unwrap().push(json!({"level": "2", "a": [2240.0 + HALF, 150.0], "b": [2480.0 - T, 150.0], "wall_type": "P1"}));
            sp["rooms"].as_array_mut().unwrap().push(json!({"name": "CORRIDOR", "number": "203", "level": "2", "materials": {"floor": "LVT-1"}}));
            sp["circulation"] = json!([{"kind": "corridor", "level": "2", "name": "CORRIDOR", "at": [2360.0, 220.0],
                "rects": [[[2240.0 + HALF, 150.0 + HALF], [2480.0 - T, 288.0 - T]]]}]);
            edit(sp);
        },
    )
}

/// A typical unit's finish plan tags `TH-1` with its leader's tip in a door's opening (the job's
/// reader lays the tip into the room, Q6850), its legend row a marble threshold: the code as the
/// spec keeps it for the build (room 203's door).
fn threshold_code(sp: &mut Value) {
    sp["trades"] = json!({"unit_codes": {"plan": [{
        "code": "TH-1", "kind": "threshold", "at": "door", "by": "legend", "said": "A-77 legend: TH-1 MARBLE THRESHOLD AT UNIT ENTRY",
        "material": "MARBLE", "sheet": "A-77", "view": "UNIT FINISH PLAN - KING",
        "rooms": [{"room": "203", "level": "2", "plan_at": [2338.0, 151.0]}],
        "type_rooms": [{"room": "203", "level": "2"}]
    }], "elevation": []}});
}

/// Q6914: a finish code whose leader ends in a door's opening is a threshold in that opening: the
/// opening's width jamb to jamb, through the wall's depth, on the finished floor, with the legend
/// row's product and the code, derived from the plan.
#[test]
fn a_finish_tag_at_a_door_opening_is_a_threshold_in_it() {
    let mut s = with_cross_door(threshold_code);
    let r = s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).unwrap();
    let th = atoms_of(&s, "threshold");
    assert_eq!(th.len(), 1, "one threshold in the tagged opening: {}", r["checks"]["unit_codes"]);
    let (ps, tags, lo, hi) = &th[0];
    let p = |k: &str| ps.get(k).map(|v| v.text()).unwrap_or_default();
    // The cross partition's door: its opening along y = 150 from x = 2320 to 2356, the partition
    // 4 7/8" thick, on level 2's floor (10').
    assert!((lo[0] - 2320.0).abs() < 0.5 && (hi[0] - 2356.0).abs() < 0.5, "jamb to jamb: {lo:?} {hi:?}");
    assert!((lo[1] - (150.0 - HALF)).abs() < 0.2 && (hi[1] - (150.0 + HALF)).abs() < 0.2, "through the wall: {lo:?} {hi:?}");
    assert!((lo[2] - 120.0).abs() < 1e-6 && (hi[2] - 120.5).abs() < 1e-6, "on the floor, 1/2\" high: {lo:?} {hi:?}");
    assert!(p("room").contains("203"), "{}", p("room"));
    assert_eq!(p("mark"), "TH-1");
    assert!(p("item").contains("marble") && p("item").contains("threshold"), "{}", p("item"));
    assert_eq!(p("trade"), "specialties");
    assert!(tags.iter().any(|t| t == "status:derived"), "{tags:?}");
    assert!(tags.iter().any(|t| t.starts_with("basis:") && t.contains("TH-1")), "{tags:?}");
    assert_eq!(r["checks"]["unit_codes"]["thresholds"], json!(1), "{}", r["checks"]["unit_codes"]);
    // Built again: still one.
    s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).unwrap();
    assert_eq!(atoms_of(&s, "threshold").len(), 1);
}

/// Q6914: where the door's hardware set already holds a threshold, that is the opening's one
/// threshold: the finish code marks it and lays no second one (also when the specialties are laid
/// again on their own).
#[test]
fn a_door_whose_hardware_set_has_a_threshold_gets_no_second_one() {
    let mut s = with_cross_door(threshold_code);
    let dir = std::env::temp_dir().join(format!("cadaddy-q6914-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let schedule = "--- page 1 of 1 ---\nFinish Hardware Schedule\nHardware Set#: 4\nQty Units   Door#   Door Location   Hand   Label\n\
2 Single   D1   Office To Unit   RH\n--------------------------\n2 Single   Size: 3-0 X 7-0 X 1 3/4   Wood Door X HM Frame\n\
Tot Qty Qty   UOM   Manf   Item Type   Item Series/Description   Finish\n\
6   3   EA   MK1   Hinge - 4-1/2 x 4-1/2   H-100 4.5x4.5   F1\n\
2   1   EA   MK5   Threshold   T-50   ALUM\n\
___________________________\n";
    std::fs::write(dir.join("Sample Doors Frames and Hardware.txt"), schedule).unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    s.execute("bim.atoms.build", &json!({"trades": ["openings", "specialties"]})).unwrap();
    // (the one in the tagged door's opening, on level 2)
    let at_door = |s: &Session| -> Vec<(cadaddy_engine::doc::props::Props, Vec<String>, [f64; 3], [f64; 3])> {
        atoms_of(s, "threshold").into_iter().filter(|t| t.2[2] > 100.0).collect()
    };
    let th = at_door(&s);
    assert_eq!(th.len(), 1, "one threshold: {:?}", th.iter().map(|t| (t.0.get("trade").map(|v| v.text()), t.2, t.3)).collect::<Vec<_>>());
    let p = |k: &str| th[0].0.get(k).map(|v| v.text()).unwrap_or_default();
    assert_eq!((p("trade"), p("mark")), ("openings".to_string(), "TH-1".to_string()));
    assert!(p("finish_code").contains("hardware set"), "{}", p("finish_code"));
    let r = s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).unwrap();
    assert_eq!(at_door(&s).len(), 1, "{}", r["checks"]["unit_codes"]);
    assert_eq!(r["checks"]["unit_codes"]["thresholds_in_hardware_sets"], json!(1), "{}", r["checks"]["unit_codes"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q6914: a general finish note `BUMPER ON WALLS IN CORRIDOR, RE: MANUF.` builds a bumper rail
/// along every wall face of the corridor, continuous, broken at the door's frame (2" past its
/// opening each side), at the rules' height (8" to 12", 1" off the wall: unsure, none given), its
/// product undefined; derived from the note. Other rooms get none.
#[test]
fn a_general_notes_corridor_bumper_runs_on_every_wall_face_broken_at_doors() {
    let mut s = with_cross_door(|sp| {
        sp["trades"] = json!({"wall_notes": {"notes": [{
            "sheet": "A-123", "levels": [], "note": "4. BUMPER ON WALLS IN CORRIDOR, RE: MANUF.", "item": "BUMPER", "kind": "bumper rail",
            "rooms": ["CORRIDOR"], "by_maker": true, "finish_plan": true
        }]}});
    });
    let r = s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})).unwrap();
    let runs = atoms_of(&s, "wall_rail");
    let boxes: Vec<([f64; 3], [f64; 3])> = runs.iter().map(|r| (r.2, r.3)).collect();
    assert_eq!(runs.len(), 5, "four walls, the partition's broken at its door: {boxes:?}; {}", r["checks"]["wall_rails"]);
    let (x0, x1, y0, y1) = (2240.0 + HALF, 2480.0 - T, 150.0 + HALF, 288.0 - T);
    let mut len = 0.0;
    for (ps, tags, lo, hi) in &runs {
        let p = |k: &str| ps.get(k).map(|v| v.text()).unwrap_or_default();
        assert!(p("room").contains("203"), "the corridor's: {}", p("room"));
        assert!((lo[2] - 128.0).abs() < 1e-6 && (hi[2] - 132.0).abs() < 1e-6, "8\" to 12\" up: {lo:?} {hi:?}");
        let (dx, dy) = (hi[0] - lo[0], hi[1] - lo[1]);
        assert!((dx.min(dy) - 1.0).abs() < 1e-6, "1\" off the wall: {lo:?} {hi:?}");
        // On a wall face of the corridor.
        let on = (lo[0] - x0).abs() < 0.01 || (hi[0] - x1).abs() < 0.01 || (lo[1] - y0).abs() < 0.01 || (hi[1] - y1).abs() < 0.01;
        assert!(on, "on a face: {lo:?} {hi:?}");
        len += dx.max(dy);
        assert!(p("product").starts_with("undefined"), "{}", p("product"));
        assert!(!p("unsure").is_empty(), "its height is the rules': unsure");
        assert!(tags.iter().any(|t| t == "status:derived"), "{tags:?}");
        assert!(tags.iter().any(|t| t.starts_with("basis:") && t.contains("BUMPER ON WALLS IN CORRIDOR")), "{tags:?}");
    }
    // Broken at the door: its frame 2" past the opening (2320" to 2356") each side.
    let south: Vec<&([f64; 3], [f64; 3])> = boxes.iter().filter(|(lo, hi)| (lo[1] - y0).abs() < 0.01 && hi[1] - lo[1] < 2.0).collect();
    assert_eq!(south.len(), 2, "{boxes:?}");
    assert!(south.iter().any(|(_, hi)| (hi[0] - 2318.0).abs() < 1.0) && south.iter().any(|(lo, _)| (lo[0] - 2358.0).abs() < 1.0), "{south:?}");
    // The perimeter less the opening, its frames and the butt joints at the corners.
    let perimeter = 2.0 * ((x1 - x0) + (y1 - y0));
    assert!((len - (perimeter - 36.0 - 4.0)).abs() < 6.0, "{len} of {perimeter}");
    assert!(boxes.iter().all(|(lo, _)| lo[1] > 140.0 && lo[0] > 2000.0), "none in the other rooms");
    assert_eq!(r["checks"]["wall_rails"]["runs"], json!(5), "{}", r["checks"]["wall_rails"]);
}

/// Every finishes piece with its render colour: kind, item, type (a ceiling's marked), host,
/// colour (None: by layer).
type ColouredPiece = (cadaddy_doc::Handle, String, String, String, String, Option<cadaddy_color::Rgb>);

fn coloured_finishes(s: &Session) -> Vec<ColouredPiece> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom") && prop(e, "trade") == "finishes")
        .map(|e| {
            let kind = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("part:atom:").map(str::to_string)).unwrap_or_default();
            let rgb = match e.common.color {
                cadaddy_doc::color::Color::True(c) => Some(c),
                cadaddy_doc::color::Color::ByLayer => None,
                other => Some(other.resolve(cadaddy_doc::color::Color::Index(7), cadaddy_doc::color::Color::Index(7))),
            };
            // A ceiling's paint is another finish than the walls' (the schedule names each).
            let ty = if prop(e, "face") == "ceiling" { format!("{} (ceiling)", prop(e, "type")) } else { prop(e, "type") };
            (e.handle, kind, prop(e, "item").to_ascii_lowercase(), ty, prop(e, "host"), rgb)
        })
        .collect()
}

/// Pieces of one finish type (kind, item and type) whose render colours differ.
fn mixed_colours(pieces: &[ColouredPiece]) -> Vec<String> {
    let mut by: std::collections::BTreeMap<(String, String, String), std::collections::BTreeMap<String, usize>> = Default::default();
    for p in pieces {
        *by.entry((p.1.clone(), p.2.clone(), p.3.clone())).or_default().entry(format!("{:?}", p.5)).or_default() += 1;
    }
    by.into_iter().filter(|(_, c)| c.len() > 1).map(|(k, c)| format!("{k:?}: {c:?}")).collect()
}

/// Q6980: every finish piece takes its finish's colour when it is made. The rooms' schedule names
/// their floor and wall finish by colour; as built, each piece has a colour of its own (the
/// scheduled one: the flooring brown, the wall paint white), and every piece of a finish type the
/// same.
#[test]
fn finish_pieces_take_their_finish_colour_when_laid() {
    let s = building_with(|sp| {
        for r in sp["rooms"].as_array_mut().unwrap() {
            r["materials"] = json!({"floor": "LVT-1 BROWN", "wall": "PT-1 EGGSHELL WHITE"});
        }
    });
    let built = coloured_finishes(&s);
    assert!(!built.is_empty());
    let bylayer: Vec<_> = built.iter().filter(|p| p.5.is_none()).map(|p| format!("{} {} {}", p.1, p.2, p.3)).collect();
    assert!(
        bylayer.is_empty(),
        "finish pieces made in the layer colour, not their finish's: {} of {}: {:?}",
        bylayer.len(),
        built.len(),
        &bylayer[..bylayer.len().min(8)]
    );
    assert!(mixed_colours(&built).is_empty(), "as built: {:#?}", mixed_colours(&built));
    let colour_of =
        |kind: &str, ty: &str| built.iter().find(|p| p.1 == kind && p.3 == ty).and_then(|p| p.5).unwrap_or_else(|| panic!("a {kind} {ty}"));
    let paint = colour_of("paint", "finish coat");
    assert!(paint.0 > 230 && paint.1 > 230 && paint.2 > 220, "the scheduled white paint: {paint:?}");
    let floor = built.iter().find(|p| p.1 == "flooring").and_then(|p| p.5).unwrap();
    assert!(floor.0 > floor.2 + 30 && floor.0 < 200, "the scheduled brown flooring: {floor:?}");
    // Where nothing names a colour: the base in its material's or kind's.
    assert!(built.iter().filter(|p| p.1 == "base").all(|p| p.5.is_some()), "the base in its own colour");
}

/// Q6980, the field's case: a person (or an agent) sets the paint, flooring and base to a colour
/// of their choosing; the partition moved 1/2" re-lays the paint on it and both rooms' flooring
/// and base: the pieces laid again have the colour of the pieces they replace, the same as the
/// untouched pieces of their finish type.
#[test]
fn a_follow_relay_keeps_the_colour_of_the_pieces_it_replaces() {
    let mut s = building_with(|sp| {
        for r in sp["rooms"].as_array_mut().unwrap() {
            r["materials"] = json!({"floor": "LVT-1 BROWN", "wall": "PT-1 EGGSHELL WHITE"});
        }
    });
    let built = coloured_finishes(&s);
    // A person's colour on every paint, flooring and base piece.
    let mine = cadaddy_color::Rgb(250, 249, 246);
    let picked: Vec<String> = built.iter().filter(|p| matches!(p.1.as_str(), "paint" | "flooring" | "base")).map(|p| p.0.hex()).collect();
    s.execute("properties.set", &json!({"handles": picked, "color": "250,249,246"})).unwrap();
    let wall = wall_of(&s, "P1", "2");
    let before: Vec<cadaddy_doc::Handle> = coloured_finishes(&s).iter().map(|p| p.0).collect();
    s.execute("3dmove", &json!({"handles": [wall.clone()], "delta": [0.5, 0.0, 0.0]})).unwrap();
    let now = coloured_finishes(&s);
    let relaid: Vec<&ColouredPiece> = now.iter().filter(|p| !before.contains(&p.0)).collect();
    assert!(relaid.iter().any(|p| p.1 == "paint" && p.4 == wall), "the partition's paint laid again: {}", relaid.len());
    assert!(relaid.iter().any(|p| p.1 == "flooring"), "the rooms' flooring laid again");
    let off: Vec<String> = relaid
        .iter()
        .filter(|p| matches!(p.1.as_str(), "paint" | "flooring" | "base") && p.5 != Some(mine))
        .map(|p| format!("{} {} {} on {}: {:?}", p.1, p.2, p.3, p.4, p.5))
        .collect();
    assert!(
        off.is_empty(),
        "laid again without the colour of the piece it replaced: {} of {}: {:#?}",
        off.len(),
        relaid.len(),
        &off[..off.len().min(8)]
    );
    assert!(mixed_colours(&now).is_empty(), "after the follow: {:#?}", mixed_colours(&now));
}
