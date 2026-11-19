//! The BIM view (Q5241): the built model drawn as BIM tools draw a building — every trade in the
//! colour of one editable table, the shell ghosted so the MEP reads, the sheet's own linework
//! (title block, plan lines) left out of 3D; the model tree (Level ▸ Trade ▸ Category ▸ Type ▸
//! element) with branches hidden, selected and zoomed to; an element's properties (type, size,
//! level, system, circuit, quantity, source sheet and spot, linked issues); golden renders of a
//! made-up three-level building with every trade (an ISO view ghosted, an interior view lit
//! solid); and a 60 000-element model composed quickly.

use std::path::{Path, PathBuf};

use cadaddy_engine::Session;
use cadaddy_engine::cmd::bimlook::{self, GHOST_MATERIAL, Look};
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::color::Color;
use cadaddy_engine::doc::{Drawing, Entity};
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

/// Feet → inches.
fn ft(p: [f64; 2]) -> [f64; 2] {
    [p[0] * 12.0, p[1] * 12.0]
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [ft(a), ft([b[0], a[1]]), ft(b), ft([a[0], b[1]])], "closed": true})).unwrap();
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [ft(a), ft(b)]})).unwrap();
}

fn text(s: &mut Session, at: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": ft(at), "text": t, "height": 6})).unwrap();
}

/// A block `name` of one line `width` inches long (a door or window symbol) at `at` (feet).
fn opening(s: &mut Session, name: &str, width: f64, at: [f64; 2], on: &str) {
    if !s.doc().unwrap().blocks.contains_key(name) {
        layer(s, "0");
        s.execute("line", &json!({"points": [[-width / 2.0, 0], [width / 2.0, 0]]})).unwrap();
        let h = s.doc().unwrap().model.iter().last().unwrap().handle.hex();
        s.execute("block", &json!({"name": name, "base": [0, 0], "handles": [h], "keep": "delete"})).unwrap();
    }
    layer(s, on);
    s.execute("insert", &json!({"name": name, "at": ft(at)})).unwrap();
}

/// Where each level's plan is drawn on the sheet (feet east).
const LEVELS: [(&str, f64, f64); 3] = [("Level 1", 0.0, 0.0), ("Level 2", 200.0, 12.0), ("Level 3", 400.0, 24.0)];

fn system(name: &str, kind: &str, size: [f64; 2], bottom: f64, duct_type: Option<&str>) -> Value {
    let mut v = json!({"name": name, "layer": format!("M-{name}"), "kind": kind, "size_in": size, "bottom_ft": bottom});
    if let Some(t) = duct_type {
        v["duct_type"] = json!(t);
    }
    v
}

/// "Sample Building": three storeys of 40' × 24' with 6" walls, 12' floor to floor (each plan
/// drawn 200' east of the one below), an office and a lobby split by a partition, a door and a
/// window in the south wall, a column; the roof over level 3 with a parapet and a rooftop unit;
/// on every level supply, return and exhaust duct, cold and hot water, sanitary, vent, gas and
/// sprinkler pipe, conduit and cable tray under the 9' ceiling. A title block and a north arrow
/// on the sheet (linework 3D never shows).
fn building() -> Session {
    let mut s = Session::new();
    let mut runs: Vec<Value> = Vec::new();
    let mut levels: Vec<Value> = Vec::new();
    for (name, x0, elev) in LEVELS {
        layer(&mut s, "A-WALL");
        rect(&mut s, [x0, 0.0], [x0 + 40.0, 24.0]);
        rect(&mut s, [x0 + 0.5, 0.5], [x0 + 39.5, 23.5]);
        layer(&mut s, "A-WALL-CL");
        line(&mut s, [x0 + 16.0, 0.5], [x0 + 16.0, 23.5]);
        layer(&mut s, "A-ROOM-TAG");
        text(&mut s, [x0 + 8.0, 12.0], "OFFICE");
        text(&mut s, [x0 + 28.0, 12.0], "LOBBY");
        opening(&mut s, "D36", 36.0, [x0 + 6.0, 0.25], "A-DOOR");
        opening(&mut s, "W48", 48.0, [x0 + 26.0, 0.25], "A-GLAZ");
        layer(&mut s, "S-COLS");
        s.execute("circle", &json!({"center": ft([x0 + 24.0, 18.0]), "radius": 9.0})).unwrap();
        levels.push(json!({"name": name, "elevation_ft": elev, "height_ft": 12, "ceiling_ft": 9,
            "region": [(x0 - 10.0) * 12.0, -120.0, (x0 + 60.0) * 12.0, 600.0], "base": [x0 * 12.0, 0.0]}));
        let r = |sys: &str, a: [f64; 2], b: [f64; 2], size: [f64; 2], bottom: f64| json!({"system": sys, "level": name, "points": [ft([x0 + a[0], a[1]]), ft([x0 + b[0], b[1]])], "size_in": size, "bottoms_ft": [bottom]});
        runs.extend([
            r("SUPPLY AIR", [2.0, 4.0], [38.0, 4.0], [16.0, 10.0], 9.6),
            r("RETURN AIR", [2.0, 8.0], [38.0, 8.0], [14.0, 10.0], 9.6),
            r("EXHAUST", [4.0, 20.0], [36.0, 20.0], [10.0, 8.0], 9.8),
            r("CW", [2.0, 11.0], [38.0, 11.0], [1.5, 0.0], 10.4),
            r("HW", [2.0, 12.0], [38.0, 12.0], [1.0, 0.0], 10.4),
            r("SAN", [2.0, 14.0], [38.0, 14.0], [4.0, 0.0], 9.4),
            r("VENT", [2.0, 15.5], [38.0, 15.5], [2.0, 0.0], 10.2),
            r("GAS", [2.0, 17.0], [30.0, 17.0], [1.0, 0.0], 10.6),
            r("FP", [2.0, 22.0], [38.0, 22.0], [2.5, 0.0], 10.8),
            r("E-COND", [2.0, 2.0], [38.0, 2.0], [0.75, 0.0], 11.0),
            r("E-TRAY", [10.0, 6.0], [10.0, 22.0], [12.0, 4.0], 10.9),
        ]);
    }
    // The roof plan, 600' east.
    levels.push(json!({"name": "Roof", "elevation_ft": 36, "height_ft": 4, "ceiling_ft": 4, "region": [590.0 * 12.0, -120.0, 660.0 * 12.0, 600.0], "base": [600.0 * 12.0, 0.0]}));
    // The sheet: a title block and a north arrow (never part of the model).
    layer(&mut s, "A-ANNO-TTLB");
    rect(&mut s, [-20.0, -40.0], [680.0, 60.0]);
    text(&mut s, [620.0, -30.0], "SAMPLE BUILDING");
    line(&mut s, [670.0, 40.0], [670.0, 50.0]);
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": levels,
        "layers": [
            {"layer": "A-WALL", "role": "wall", "wall_type": "Exterior"},
            {"layer": "A-WALL-CL", "role": "wall", "wall_type": "Partition"},
            {"layer": "A-DOOR", "role": "door"},
            {"layer": "A-GLAZ", "role": "window"},
            {"layer": "S-COLS", "role": "column"},
            {"layer": "A-ROOM-TAG", "role": "room_tag"}
        ],
        "wall_types": [
            {"name": "Exterior", "thickness_in": 6, "from": "pairs"},
            {"name": "Partition", "height_ft": 9, "thickness_in": 4.875, "from": "centerline"}
        ],
        "families": [
            {"name": "Door 3'", "kind": "door", "block": "D*", "width_in": 36, "head_ft": 7},
            {"name": "Window 4'", "kind": "window", "block": "W*", "width_in": 48, "sill_ft": 3, "head_ft": 7}
        ],
        "exterior": {
            "roofs": [{"name": "Main Roof", "level": "Roof", "outline": [ft([600.0, 0.0]), ft([640.0, 0.0]), ft([640.0, 24.0]), ft([600.0, 24.0])], "parapet_ft": 3}],
            "equipment": [{"name": "RTU-1", "level": "Roof", "outline": [ft([620.0, 8.0]), ft([628.0, 8.0]), ft([628.0, 14.0]), ft([620.0, 14.0])], "height_ft": 4}]
        },
        "mep": {
            "systems": [
                system("SUPPLY AIR", "duct", [16.0, 10.0], 9.6, Some("supply")),
                system("RETURN AIR", "duct", [14.0, 10.0], 9.6, Some("return")),
                system("EXHAUST", "duct", [10.0, 8.0], 9.8, Some("exhaust")),
                system("CW", "pipe", [1.5, 0.0], 10.4, None),
                system("HW", "pipe", [1.0, 0.0], 10.4, None),
                system("SAN", "pipe", [4.0, 0.0], 9.4, None),
                system("VENT", "pipe", [2.0, 0.0], 10.2, None),
                system("GAS", "pipe", [1.0, 0.0], 10.6, None),
                system("FP", "pipe", [2.5, 0.0], 10.8, None),
                system("E-COND", "conduit", [0.75, 0.0], 11.0, None),
                system("E-TRAY", "tray", [12.0, 4.0], 10.9, None)
            ],
            "runs": runs
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

/// Built elements of trade `key` in `d`.
fn of_trade<'a>(d: &'a Drawing, key: &str) -> Vec<&'a Entity> {
    d.model.iter().filter(|e| bimlook::classify(d, e).is_some_and(|c| c.key == key)).map(|e| &**e).collect()
}

/// The colour `e` shows in `d` (its own, else its layer's).
fn shown_rgb(d: &Drawing, e: &Entity) -> Option<[u8; 3]> {
    let c = match e.common.color {
        Color::ByLayer => d.layer(&e.common.layer)?.color,
        c => c,
    };
    match c {
        Color::True(r) => Some([r.0, r.1, r.2]),
        _ => None,
    }
}

/// Every built element in the BIM view's look: no one view draws them all (Q6419), so the trade
/// colours, ghosting and switches are checked on this.
fn whole(d: &Drawing) -> Drawing {
    let look = Look::of(d);
    bimlook::compose(d, &look, bimlook::ghosting(d, &look), true, &|_, _| true)
}

fn ghosted(d: &Drawing, e: &Entity) -> bool {
    d.material_of(e, None).is_some_and(|m| m.name == GHOST_MATERIAL && m.opacity < 0.5)
}

#[test]
fn the_bim_view_draws_only_the_built_model_in_trade_colours() {
    let mut s = building();
    let d = s.doc().unwrap().clone();
    let sheet_lines = d.model.iter().filter(|e| made_as(e).is_none()).count();
    assert!(sheet_lines > 20, "the sheet has its own linework: {sheet_lines}");
    let v = bimlook::display(&d).expect("a built model: the BIM view is on by default");
    assert!(v.model.iter().all(|e| made_as(e).is_some()), "no sheet linework (title block, plan lines) in 3D");
    let built = d.model.iter().filter(|e| made_as(e).is_some()).count();
    assert!(!v.model.is_empty() && v.model.len() < built, "one view, never every built element (Q6419)");
    let v = whole(&d);
    assert_eq!(v.model.len(), built, "every built element in the look");
    // Every trade the building has, in its table colour; the shell ghosted (there is MEP).
    for key in [
        "architecture",
        "openings",
        "structure",
        "duct_supply",
        "duct_return",
        "duct_exhaust",
        "pipe_cold",
        "pipe_hot",
        "pipe_sanitary",
        "pipe_vent",
        "pipe_gas",
        "fire",
        "conduit",
        "tray",
    ] {
        let els = of_trade(&v, key);
        assert!(!els.is_empty(), "the model has {key}");
        let want = bimlook::trade(key).unwrap().rgb;
        assert!(els.iter().all(|e| shown_rgb(&v, e) == Some(want)), "{key} drawn in {want:?}");
        let ghost = bimlook::trade(key).unwrap().ghost;
        assert!(els.iter().all(|e| ghosted(&v, e) == ghost), "{key} ghosted: {ghost}");
    }
    // The drawing itself is untouched: layers keep their colours, nothing gets the ghost.
    assert!(d.model.iter().all(|e| !ghosted(&d, e)));
    assert!(s.doc().unwrap().materials.iter().all(|m| m.name != GHOST_MATERIAL));
    // The sheet's lines on request; ghosting off; the view off.
    let r = s.execute("bim.look", &json!({"sheet": true, "ghost": false})).unwrap();
    assert_eq!((r["sheet"].clone(), r["ghost"].clone()), (json!(true), json!(false)), "{r}");
    let v = whole(s.doc().unwrap());
    assert_eq!(v.model.len(), s.doc().unwrap().model.len());
    assert!(v.model.iter().all(|e| !ghosted(&v, e)));
    s.execute("bim.look", &json!({"on": false})).unwrap();
    assert!(bimlook::display(s.doc().unwrap()).is_none(), "off: 3D draws the drawing as it is");
    let r = s.execute("bim.look", &json!({"on": true, "ghost": "auto", "sheet": false, "ghost_opacity": 5})).unwrap();
    assert_eq!((r["on"].clone(), r["ghost"].clone(), r["ghost_opacity"].clone()), (json!(true), json!(true), json!(1.0)), "{r}");
    assert_eq!(r["style"], json!("Shaded with Edges"), "turning it on sets shaded with edges: {r}");
    // The settings live in the building spec and survive a spec rewrite and a rebuild.
    s.execute("bim.trades", &json!({"colors": {"duct_supply": "#102030"}})).unwrap();
    let levels = s.execute("bspec.get", &json!({})).unwrap()["spec"]["levels"].clone();
    s.execute("bspec.set", &json!({"spec": {"levels": levels}})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    assert_eq!(Look::of(s.doc().unwrap()).rgb("duct_supply"), [16, 32, 48]);
    // A drawing with nothing built: no BIM view.
    assert!(bimlook::display(&Drawing::new_imperial()).is_none());
}

#[test]
fn the_trade_table_is_one_editable_list() {
    let mut s = building();
    let r = s.execute("bim.trades", &json!({})).unwrap();
    let rows = r["trades"].as_array().unwrap();
    assert_eq!(rows.len(), bimlook::TRADES.len());
    let row = |r: &Value, k: &str| r["trades"].as_array().unwrap().iter().find(|t| t["trade"] == k).cloned().unwrap();
    assert!(row(&r, "fire")["count"].as_u64().unwrap() > 0);
    assert_eq!(row(&r, "architecture")["ghosted"], json!(true));
    // Colours as [r, g, b] or #rrggbb; a trade hidden.
    let r = s.execute("bim.trades", &json!({"colors": {"pipe_hot": [250, 0, 0], "conduit": "#00ff7f"}, "visible": {"fire": false}})).unwrap();
    assert_eq!(row(&r, "pipe_hot")["color"], json!([250, 0, 0]));
    assert_eq!(row(&r, "conduit")["color"], json!([0, 255, 127]));
    assert_eq!(row(&r, "fire")["visible"], json!(false));
    let v = whole(s.doc().unwrap());
    assert!(of_trade(&v, "fire").is_empty(), "a hidden trade leaves the view");
    assert!(of_trade(&v, "pipe_hot").iter().all(|e| shown_rgb(&v, e) == Some([250, 0, 0])));
    assert!(!of_trade(s.doc().unwrap(), "fire").is_empty(), "…not the drawing");
    // Undo puts the table back; reset of one trade, then all.
    s.undo().unwrap();
    assert_eq!(Look::of(s.doc().unwrap()).rgb("pipe_hot"), bimlook::trade("pipe_hot").unwrap().rgb);
    s.redo().unwrap();
    let r = s.execute("bim.trades", &json!({"reset": ["pipe_hot"]})).unwrap();
    assert_eq!(row(&r, "pipe_hot")["color"], json!(bimlook::trade("pipe_hot").unwrap().rgb));
    assert_eq!(row(&r, "conduit")["color"], json!([0, 255, 127]));
    let r = s.execute("bim.trades", &json!({"reset": true})).unwrap();
    assert_eq!(row(&r, "conduit")["color"], json!(bimlook::trade("conduit").unwrap().rgb));
    assert_eq!(row(&r, "fire")["visible"], json!(true));
    assert!(s.execute("bim.trades", &json!({"colors": {"plasma": [1, 2, 3]}})).is_err());
    assert!(s.execute("bim.trades", &json!({"colors": {"duct": [1, 2, 300]}})).is_err());
    assert!(s.execute("bim.trades", &json!({"colors": {"duct": "#12345"}})).is_err());
    assert!(s.execute("bim.trades", &json!({"visible": {"duct": "yes"}})).is_err());
}

/// Refrigerant, condensate and hydronic piping (Q6492) are the mechanical trade's: their own
/// rows under Mechanical, by the system's name or its mechanical (`M-`) layer, in the model tree,
/// the trade table, the takeoff and the clash trades; domestic water stays Plumbing.
#[test]
fn refrigerant_condensate_and_hydronic_pipe_are_mechanical() {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [40.0, 30.0]);
    rect(&mut s, [0.5, 0.5], [39.5, 29.5]);
    // (system, its layer, its trade row): by the name, by the name on a plumbing layer, by the
    // mechanical layer when the name says nothing.
    let pipes = [
        ("RS-HP-1", "M-REFR", "pipe_refrigerant"),
        ("REFRIGERANT SUCTION", "P-PIPE", "pipe_refrigerant"),
        ("CD", "P-PIPE", "pipe_condensate"),
        ("HHW", "P-PIPE", "pipe_hydronic"),
        ("CHWS", "P-PIPE", "pipe_hydronic"),
        ("PIPE-7", "M-HYDR", "pipe_hydronic"),
        ("PIPE-9", "M-PIPE", "pipe_mechanical"),
        ("CW", "P-DOMW-CW", "pipe_cold"),
    ];
    let mut systems: Vec<Value> =
        pipes.iter().map(|(n, l, _)| json!({"name": n, "layer": l, "kind": "pipe", "size_in": [1.0, 0.0], "bottom_ft": 9.0})).collect();
    systems.push(system("SA", "duct", [12.0, 8.0], 8.6, Some("supply")));
    let mut runs: Vec<Value> = pipes
        .iter()
        .enumerate()
        .map(|(i, (n, ..))| {
            let y = 3.0 + 3.0 * i as f64;
            json!({"system": n, "level": "Level 1", "points": [ft([4.0, y]), ft([36.0, y])], "size_in": [1.0, 0.0], "bottoms_ft": [9.0]})
        })
        .collect();
    // A supply duct across the refrigerant line at its height.
    runs.push(json!({"system": "SA", "level": "Level 1", "points": [ft([20.0, 1.0]), ft([20.0, 5.0])], "size_in": [12.0, 8.0], "bottoms_ft": [8.6]}));
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 10}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Exterior"}],
        "wall_types": [{"name": "Exterior", "thickness_in": 6, "from": "pairs"}],
        "mep": {"systems": systems, "runs": runs}
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();

    // Every built piece of each pipe in its row and group.
    let d = s.doc().unwrap();
    for (name, _, want) in pipes {
        let classes: Vec<bimlook::Class> = d
            .model
            .iter()
            .filter(|e| bimlook::made_tag(e, "kind") == Some("pipe") && bimlook::made_tag(e, "system") == Some(name))
            .filter_map(|e| bimlook::classify(d, e))
            .collect();
        assert!(!classes.is_empty(), "{name} is built");
        let group = if want == "pipe_cold" { "Plumbing" } else { "Mechanical" };
        assert!(classes.iter().all(|c| c.key == want && c.group == group), "{name}: {:?}", classes.first());
    }
    // The model tree: under Mechanical, not Plumbing.
    let tree = s.execute("bim.tree", &json!({"limit": 1000})).unwrap();
    let lv = tree["levels"].as_array().unwrap().iter().find(|l| l["name"] == "Level 1").unwrap();
    let types_of = |group: &str| -> Vec<String> {
        lv["trades"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["name"] == group)
            .flat_map(|t| t["categories"].as_array().unwrap().iter())
            .filter(|c| c["name"] == "Pipe")
            .flat_map(|c| c["types"].as_array().unwrap().iter())
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect()
    };
    let (mech, plumb) = (types_of("Mechanical"), types_of("Plumbing"));
    for (name, _, want) in pipes {
        let (here, there) = if want == "pipe_cold" { (&plumb, &mech) } else { (&mech, &plumb) };
        assert!(here.iter().any(|t| t.starts_with(&format!("{name} "))), "{name} in {here:?}");
        assert!(!there.iter().any(|t| t.starts_with(&format!("{name} "))), "{name} not in {there:?}");
    }
    // The trade table: the mechanical trade's own rows, each with its pipe.
    let trades = s.execute("bim.trades", &json!({})).unwrap();
    for key in ["pipe_refrigerant", "pipe_condensate", "pipe_hydronic", "pipe_mechanical"] {
        let row = trades["trades"].as_array().unwrap().iter().find(|t| t["trade"] == key).unwrap_or_else(|| panic!("{key}: {trades}"));
        assert!(row["count"].as_u64().unwrap() > 0, "{row}");
        assert_eq!(bimlook::trade(key).unwrap().group, "Mechanical");
    }
    // The takeoff: mechanical lines, not plumbing ones.
    let t = s.execute("bim.takeoff", &json!({"group_by": "trade", "keep": false})).unwrap();
    let pipe_lines: Vec<&Value> = t["lines"].as_array().unwrap().iter().filter(|l| l["category"] == "pipe").collect();
    for (name, _, want) in pipes {
        let trade = if want == "pipe_cold" { "plumbing" } else { "mechanical" };
        let lines: Vec<&&Value> = pipe_lines.iter().filter(|l| l["item"].as_str().is_some_and(|i| i.starts_with(&format!("{name} ")))).collect();
        assert!(!lines.is_empty() && lines.iter().all(|l| l["trade"] == trade), "{name}: {lines:?}");
    }
    // The clash trades: the refrigerant line across the duct is a mechanical pipe, and still a
    // clash when every trade is checked against the others (a pipe and a duct never meet).
    for p in [json!({"a": "pipe", "b": "duct"}), json!({})] {
        let c = s.execute("bim.clash", &p).unwrap();
        let clashes = c["clashes"].as_array().unwrap();
        assert_eq!(clashes.len(), 1, "{p}: {c}");
        for k in clashes {
            let pipe = if k["a"]["category"] == "pipe" { &k["a"] } else { &k["b"] };
            assert_eq!(pipe["system"], "RS-HP-1", "{k}");
            assert_eq!(pipe["trade"], "mechanical", "{k}");
        }
    }
}

#[test]
fn system_names_find_their_trade() {
    for (name, want) in [
        ("CW", "pipe_cold"),
        ("Domestic Cold Water", "pipe_cold"),
        ("HWR", "pipe_hot"),
        ("Domestic Hot Water", "pipe_hot"),
        ("SAN", "pipe_sanitary"),
        ("Sanitary Waste", "pipe_sanitary"),
        ("VTR", "pipe_vent"),
        ("Storm Drain", "pipe_storm"),
        ("NG", "pipe_gas"),
        ("Fire Sprinkler Main", "fire"),
        ("FP", "fire"),
        ("Chilled Glycol", "pipe_hydronic"),
        ("RS-HP-1", "pipe_refrigerant"),
        ("Condensate Drain", "pipe_condensate"),
        ("Process Line 4", "pipe"),
    ] {
        assert_eq!(bimlook::pipe_trade(name), want, "{name}");
    }
    assert_eq!(bimlook::duct_trade(Some("return"), "Anything"), "duct_return");
    assert_eq!(bimlook::duct_trade(None, "SA-1"), "duct_supply");
    assert_eq!(bimlook::duct_trade(None, "Toilet Exhaust"), "duct_exhaust");
    assert_eq!(bimlook::duct_trade(None, "OA"), "duct_outside");
    assert_eq!(bimlook::duct_trade(None, "Transfer"), "duct");
}

/// A tree node's children under `key`, by name.
fn child<'a>(n: &'a Value, key: &str, name: &str) -> &'a Value {
    n[key].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap_or_else(|| panic!("no {name} under {key} in {n}"))
}

#[test]
fn the_model_tree_is_level_trade_category_type_element() {
    let mut s = building();
    let r = s.execute("bim.tree", &json!({})).unwrap();
    let levels: Vec<&str> = r["levels"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap()).collect();
    for (name, _, _) in LEVELS {
        assert!(levels.contains(&name), "{levels:?}");
    }
    let l2 = child(&r, "levels", "Level 2");
    for g in ["Architecture", "Structure", "Mechanical", "Plumbing", "Fire Protection", "Electrical"] {
        assert!(child(l2, "trades", g)["count"].as_u64().unwrap() > 0, "{g}");
    }
    let arch = child(l2, "trades", "Architecture");
    for c in ["Walls", "Floors", "Ceilings", "Doors", "Windows"] {
        let _ = child(arch, "categories", c);
    }
    let duct = child(child(l2, "trades", "Mechanical"), "categories", "Duct");
    let supply = duct["types"].as_array().unwrap().iter().find(|t| t["name"].as_str().unwrap().starts_with("SUPPLY AIR")).unwrap();
    assert!(supply["name"].as_str().unwrap().contains("16"), "the type names its size: {supply}");
    let el = &supply["elements"][0];
    assert!(el["handle"].as_str().is_some(), "{supply}");
    // Counts add up.
    let total: u64 = r["levels"].as_array().unwrap().iter().map(|l| l["count"].as_u64().unwrap()).sum();
    assert_eq!(total, r["total"].as_u64().unwrap());
    // Hide a branch: it leaves the view and shows unticked; show it again.
    let r = s.execute("bim.tree", &json!({"path": ["Level 2", "Mechanical"], "visible": false})).unwrap();
    assert_eq!(child(child(&r, "levels", "Level 2"), "trades", "Mechanical")["visible"], json!(false));
    let v = whole(s.doc().unwrap());
    let hidden =
        |v: &Drawing| v.model.iter().filter(|e| bimlook::classify(v, e).is_some_and(|c| c.level == "Level 2" && c.group == "Mechanical")).count();
    assert_eq!(hidden(&v), 0);
    assert!(v.model.iter().any(|e| bimlook::classify(&v, e).is_some_and(|c| c.level == "Level 1" && c.group == "Mechanical")));
    s.execute("bim.tree", &json!({"path": ["level 2"], "visible": true})).unwrap();
    assert!(hidden(&whole(s.doc().unwrap())) > 0, "showing the level shows what is under it");
    // One call hides a trade on every level, and one shows it again.
    let r = s.execute("bim.tree", &json!({"group": "Mechanical", "visible": false})).unwrap();
    for lv in r["levels"].as_array().unwrap() {
        if let Some(t) = lv["trades"].as_array().unwrap().iter().find(|t| t["name"] == json!("Mechanical")) {
            assert_eq!(t["visible"], json!(false), "{lv}");
        }
    }
    let v = whole(s.doc().unwrap());
    assert!(!v.model.iter().any(|e| bimlook::classify(&v, e).is_some_and(|c| c.group == "Mechanical")));
    assert!(v.model.iter().any(|e| bimlook::classify(&v, e).is_some_and(|c| c.group == "Plumbing")));
    s.execute("bim.tree", &json!({"group": "mechanical", "visible": true})).unwrap();
    assert!(hidden(&whole(s.doc().unwrap())) > 0, "showing the trade shows it on every level");
    // Select and zoom: the branch's elements the view draws are selected (Level 1's Floor view
    // draws all its pipe).
    s.execute("bim.view", &json!({"level": "Level 1"})).unwrap();
    let r = s.execute("bim.tree", &json!({"path": ["Level 1", "Plumbing", "Pipe"], "select": true, "zoom": true})).unwrap();
    let n = r["selected"].as_u64().unwrap() as usize;
    assert!(n >= 5, "cold, hot, sanitary, vent and gas (sprinkler pipe is fire protection): {n}");
    assert_eq!(s.selection().len(), n);
    // Filters.
    let r = s.execute("bim.tree", &json!({"level": "Level 3", "group": "Electrical"})).unwrap();
    assert_eq!(r["levels"].as_array().unwrap().len(), 1);
    assert!(s.execute("bim.tree", &json!({"path": ["Level 9"], "select": true})).is_err());
    assert!(s.execute("bim.tree", &json!({"path": "Level 1"})).is_err());
    // Level isolate in the view.
    s.execute("bim.look", &json!({"level": "level 3"})).unwrap();
    let v = bimlook::display(s.doc().unwrap()).unwrap();
    assert!(v.model.iter().all(|e| bimlook::classify(&v, e).is_some_and(|c| c.level == "Level 3")));
    assert!(s.execute("bim.look", &json!({"level": "Level 9"})).is_err());
    s.execute("bim.look", &json!({"level": null})).unwrap();
    assert!(Look::of(s.doc().unwrap()).level.is_none());
}

/// Q6309: a level switched off in the tree takes everything of it out of the 3D view, and with it
/// the grips and highlight of what was selected there (clicking a level's name selects it, so its
/// points stayed drawn once its tick was off). Every level in turn, the elements no level holds
/// too; a trade switched off and a level shown alone do the same.
#[test]
fn a_hidden_level_leaves_nothing_of_it_drawn_or_selected() {
    let mut s = building();
    // One element no level holds: the tree lists it under its own branch, which switches too.
    let loose = {
        let d = s.doc().unwrap();
        d.model.iter().find(|e| bimlook::classify(d, e).is_some_and(|c| c.level == "Level 1" && c.category == "Walls")).unwrap().handle
    };
    s.doc_mut().unwrap().model.modify(loose, |e| {
        let at = e.common.xdata.iter().position(|t| t.code == 1001 && t.value.eq_ignore_ascii_case(cadaddy_engine::cmd::wallgen::APP)).unwrap();
        e.common.xdata[at + 2].value = String::new();
    });
    // The Architectural view draws something of every level (walls, the roof).
    s.execute("bim.view", &json!({"view": "architectural"})).unwrap();
    let r = s.execute("bim.tree", &json!({})).unwrap();
    let levels: Vec<String> = r["levels"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap().to_string()).collect();
    assert!(levels.iter().any(|l| l == bimlook::NO_LEVEL), "{levels:?}");
    assert!(levels.len() > LEVELS.len(), "{levels:?}");
    for lv in &levels {
        let of = |d: &Drawing, e: &Entity| bimlook::classify(d, e).is_some_and(|c| c.tree_level().eq_ignore_ascii_case(lv));
        // Its name clicked (selected), then its tick off.
        let r = s.execute("bim.tree", &json!({"path": [lv], "select": true})).unwrap();
        let n = r["selected"].as_u64().unwrap();
        assert!(n > 0, "{lv}");
        let r = s.execute("bim.tree", &json!({"path": [lv], "visible": false})).unwrap();
        assert_eq!(child(&r, "levels", lv)["visible"], json!(false), "{lv}");
        let d = s.doc().unwrap();
        let v = bimlook::display(d).unwrap();
        assert_eq!(v.model.iter().filter(|e| of(d, e)).count(), 0, "{lv}: nothing of it is drawn");
        assert!(v.model.iter().any(|e| bimlook::classify(d, e).is_some()), "{lv}: the other levels still are");
        let look = Look::of(d);
        let grips: usize =
            s.selection().iter().filter_map(|h| d.model.get(*h)).filter(|e| !bimlook::draws(d, &look, e)).map(|e| e.kind.grips().len()).sum();
        assert_eq!(grips, 0, "{lv}: no grips of a hidden element");
        assert_eq!(r["deselected"], json!(n), "{lv}: what it hid leaves the selection");
        // A hidden level selects nothing: its grips would stand over an empty view.
        let e = s.execute("bim.tree", &json!({"path": [lv], "select": true})).unwrap_err().to_string();
        assert!(e.contains("hidden"), "{e}");
        assert!(s.selection().is_empty(), "{lv}");
        s.execute("bim.tree", &json!({"path": [lv], "visible": true})).unwrap();
        let d = s.doc().unwrap();
        assert!(bimlook::display(d).unwrap().model.iter().any(|e| of(d, e)), "{lv} shows again");
    }
    // A trade switched off in the colour table drops its selected elements, and only those (in
    // Level 2's Floor view: its walls and its MEP).
    s.execute("bim.view", &json!({"level": "Level 2"})).unwrap();
    let r = s.execute("bim.tree", &json!({"path": ["Level 2"], "select": true})).unwrap();
    let n = r["selected"].as_u64().unwrap() as usize;
    let r = s.execute("bim.trades", &json!({"visible": {"duct_supply": false}})).unwrap();
    let dropped = r["deselected"].as_u64().unwrap() as usize;
    assert!(dropped > 0 && dropped < n, "{dropped} of {n}");
    let d = s.doc().unwrap();
    assert!(s.selection().iter().filter_map(|h| d.model.get(*h)).all(|e| bimlook::classify(d, e).is_some_and(|c| c.key != "duct_supply")));
    s.execute("bim.trades", &json!({"visible": {"duct_supply": true}})).unwrap();
    // A level shown alone drops what is selected on the others.
    let r = s.execute("bim.look", &json!({"level": "Level 3"})).unwrap();
    assert_eq!(r["deselected"].as_u64().unwrap() as usize, n - dropped);
    assert!(s.selection().is_empty());
    s.execute("bim.look", &json!({"level": null})).unwrap();
    // With the view off nothing is hidden, so nothing leaves the selection.
    s.execute("bim.look", &json!({"on": false})).unwrap();
    s.execute("bim.tree", &json!({"path": ["Level 1"], "select": true})).unwrap();
    let r = s.execute("bim.tree", &json!({"path": ["Level 1"], "visible": false})).unwrap();
    assert!(r.get("deselected").is_none(), "{r}");
    assert!(!s.selection().is_empty());
}

#[test]
fn the_building_shell_is_complete() {
    let s = building();
    let d = s.doc().unwrap();
    let count = |level: &str, part: &str| {
        d.model
            .iter()
            .filter(|e| made_as(e).as_deref() == Some(part) && cadaddy_engine::cmd::bimlook::classify(d, e).is_some_and(|c| c.level == level))
            .count()
    };
    for (name, _, _) in LEVELS {
        for part in ["wall", "ceiling", "door", "window", "column"] {
            assert!(count(name, part) > 0, "{name} has a {part}");
        }
    }
    // A slab at every level's floor (the build tags a slab with the level under it).
    let floor_z: Vec<f64> = d
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("floor"))
        .filter_map(|e| match &e.kind {
            cadaddy_engine::doc::EntityKind::Mesh(m) => m.vertices.iter().map(|v| v.z).reduce(f64::max),
            _ => None,
        })
        .collect();
    for (name, _, elev) in LEVELS {
        assert!(floor_z.iter().any(|z| (z - elev * 12.0).abs() < 12.0), "{name}'s floor at {elev}': {floor_z:?}");
    }
    assert!(count("Roof", "roof") > 0 && count("Roof", "parapet") > 0, "the roof over the top level, with its parapet");
}

#[test]
fn doors_and_windows_are_framed() {
    let s = building();
    let d = s.doc().unwrap();
    let meshes = |part: &str| -> Vec<cadaddy_engine::doc::Mesh> {
        d.model
            .iter()
            .filter(|e| made_as(e).as_deref() == Some(part))
            .filter_map(|e| match &e.kind {
                cadaddy_engine::doc::EntityKind::Mesh(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    };
    let span = |m: &cadaddy_engine::doc::Mesh, k: usize| {
        let v: Vec<f64> = m.vertices.iter().map(|p| [p.x, p.y, p.z][k]).collect();
        v.iter().copied().fold(f64::MIN, f64::max) - v.iter().copied().fold(f64::MAX, f64::min)
    };
    let (doors, windows) = (meshes("door"), meshes("window"));
    assert!(!doors.is_empty() && !windows.is_empty());
    // The 6" exterior wall: a door frame's casings stand proud of both faces (6" + 2 x 3/4"),
    // the leaf alone is 1 3/4"; a window is its frame, 3 1/4" deep with no window detail or
    // product saying otherwise (Q6828), not the wall's depth; leaf + two jambs + head (+ a
    // window's sill).
    for (part, ms, boxes, deep) in [("door", &doors, 4, 7.5), ("window", &windows, 5, 3.25)] {
        for m in ms {
            assert!(m.vertices.len() >= 8 * boxes, "a {part} with its frame: {} vertices", m.vertices.len());
            let across = span(m, 0).min(span(m, 1));
            assert!((across - deep).abs() < 1e-6, "a {part}'s frame is {deep}\" deep: {across}\"");
        }
    }
    // The window frame runs from its sill (3') to its head (7').
    assert!(windows.iter().any(|m| (span(m, 2) - 48.0).abs() < 1e-6), "{:?}", windows.iter().map(|m| span(m, 2)).collect::<Vec<_>>());
}

#[test]
fn an_element_shows_its_properties_and_its_source() {
    let mut s = building();
    let d = s.doc().unwrap();
    let duct = of_trade(d, "duct_supply")
        .into_iter()
        .find(|e| bimlook::classify(d, e).is_some_and(|c| c.category == "Duct" && c.level == "Level 1"))
        .map(|e| e.handle.hex())
        .unwrap();
    let r = s.execute("bim.element", &json!({"handle": duct})).unwrap();
    assert_eq!((r["trade"].clone(), r["group"].clone(), r["category"].clone()), (json!("duct_supply"), json!("Mechanical"), json!("Duct")), "{r}");
    assert_eq!(r["system"], json!("SUPPLY AIR"));
    assert_eq!(r["level"], json!("Level 1"));
    assert!(r["size"].as_str().is_some_and(|z| z.contains("16")), "{r}");
    let len = r["quantity"]["length_ft"].as_f64().unwrap();
    assert!(len > 30.0 && len < 40.0, "the 36' run: {len}");
    // A wall: its length and height; a door: its category.
    let d = s.doc().unwrap();
    let wall = d.model.iter().find(|e| bimlook::classify(d, e).is_some_and(|c| c.category == "Walls" && c.level == "Level 2")).unwrap().handle.hex();
    let door = d.model.iter().find(|e| bimlook::classify(d, e).is_some_and(|c| c.category == "Doors")).unwrap().handle.hex();
    let r = s.execute("bim.element", &json!({"handle": wall})).unwrap();
    assert!(r["quantity"]["length_ft"].as_f64().unwrap() > 1.0 && r["quantity"]["height_ft"].as_f64().unwrap() > 8.0, "{r}");
    assert!(r["source"]["handle"].as_str().is_some(), "a wall's source line on the sheet: {r}");
    let r = s.execute("bim.element", &json!({"handle": door})).unwrap();
    assert_eq!((r["trade"].clone(), r["category"].clone()), (json!("openings"), json!("Doors")), "{r}");
    // Linked issues: an RFI placed on it.
    let rfi = json!([{"id": "RFI-001", "level": "Level 1", "at": ft([20.0, 4.0]), "about": "supply duct", "issue": "Duct low over the door"}]);
    s.execute("bspec.set", &json!({"spec": {"rfis": rfi}})).unwrap();
    let r = s.execute("bim.element", &json!({"handle": duct})).unwrap();
    let issue = r["issues"].as_array().unwrap().iter().find(|i| i["kind"] == "rfi").cloned().unwrap_or(Value::Null);
    assert_eq!((issue["id"].clone(), issue["title"].clone()), (json!("RFI-001"), json!("Duct low over the door")), "{r}");
    // Open its source: the plan view, zoomed to it, the source selected.
    let r = s.execute("bim.element", &json!({"handle": wall, "open_source": true})).unwrap();
    assert_eq!(r["opened"], json!(true));
    let src = r["source"]["handle"].as_str().unwrap();
    assert_eq!(s.selection().iter().map(|h| h.hex()).collect::<Vec<_>>(), vec![src.to_string()]);
    let st = s.state().unwrap();
    assert!((st.view_dir.z - 1.0).abs() < 1e-9, "plan view");
    // Not an element; nothing selected; many selected.
    let sheet_line = s.doc().unwrap().model.iter().find(|e| made_as(e).is_none()).unwrap().handle.hex();
    assert!(s.execute("bim.element", &json!({"handle": sheet_line})).is_err());
    s.set_selection(Vec::new());
    assert!(s.execute("bim.element", &json!({})).is_err());
    assert!(s.execute("bim.element", &json!({"handle": "FFFFFF"})).is_err());
}

// ─── Golden renders ──────────────────────────────────────────────────────────

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/bimlook")
}

fn out_dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("cadaddy-bimlook-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn render(s: &mut Session, name: &str, p: Value) -> image::RgbaImage {
    let path = out_dir().join(format!("{name}.png"));
    let mut p = p;
    p["path"] = json!(path.display().to_string());
    let r = s.execute("model.render", &p).unwrap();
    assert_eq!(r["style"], json!("bim"), "{r}");
    image::open(&path).unwrap().to_rgba8()
}

/// Pixels within `tol` of colour `c`.
fn near(img: &image::RgbaImage, c: [u8; 3], tol: i32) -> usize {
    img.pixels().filter(|p| (0..3).all(|k| (i32::from(p[k]) - i32::from(c[k])).abs() <= tol)).count()
}

/// Pixels that are strongly coloured with the hue of `c` (any shade: lit faces vary).
fn hue_like(img: &image::RgbaImage, c: [u8; 3]) -> usize {
    let norm = |v: [f64; 3]| {
        let m = v.iter().copied().fold(0.0, f64::max).max(1.0);
        v.map(|x| x / m)
    };
    let want = norm(c.map(f64::from));
    img.pixels()
        .filter(|p| {
            let v = [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
            let sat = v.iter().copied().fold(0.0, f64::max) - v.iter().copied().fold(255.0, f64::min);
            sat > 60.0 && norm(v).iter().zip(want).all(|(a, b)| (a - b).abs() < 0.18)
        })
        .count()
}

/// The render matches the golden within a tolerance (mean channel difference), or becomes the
/// golden when there is none (or `UPDATE_BIM_GOLDEN=1`).
fn golden(name: &str, img: &image::RgbaImage) {
    let path = golden_dir().join(format!("{name}.png"));
    if std::env::var_os("UPDATE_BIM_GOLDEN").is_some() || !path.exists() {
        std::fs::create_dir_all(golden_dir()).unwrap();
        img.save(&path).unwrap();
        eprintln!("bimlook golden written: {}", path.display());
        return;
    }
    let g = image::open(&path).unwrap().to_rgba8();
    assert_eq!(g.dimensions(), img.dimensions(), "{name}: size");
    let diff: u64 = g.as_raw().iter().zip(img.as_raw()).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    let mean = diff as f64 / g.as_raw().len() as f64;
    assert!(mean < 3.0, "{name}: mean difference {mean:.2} from the golden (see {})", out_dir().display());
}

#[test]
fn golden_iso_view_is_ghosted_shell_and_saturated_mep() {
    let mut s = building();
    // The trade colours' look: the MEP view at full density (the Systems view paints by system,
    // `bimsystems`); model.render draws the view the drawing has (Q6617).
    s.execute("bim.view", &json!({"view": "mep", "full": true})).unwrap();
    let img = render(&mut s, "iso-ghosted", json!({"width": 640, "height": 480, "dir": [-1, -1, 0.9]}));
    // Every MEP trade shows in its own colour.
    // The ducts and the tray read from across the building.
    for key in ["duct_supply", "duct_return", "duct_exhaust", "tray"] {
        let n = hue_like(&img, bimlook::trade(key).unwrap().rgb);
        assert!(n > 300, "{key}: {n} pixels in its colour");
    }
    // The shell is pale (ghosted), not a grey maze: most of the building's pixels are light.
    let building: Vec<&image::Rgba<u8>> = img.pixels().filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250).collect();
    let pale = building.iter().filter(|p| p[0] > 180 && p[1] > 180 && p[2] > 180).count();
    assert!(pale * 2 > building.len(), "{pale} of {} pixels pale", building.len());
    // No sheet linework: the title block's corner (far from the building) stays white.
    assert!(near(&img, [255, 255, 255], 0) > img.pixels().len() / 4, "the background stays white round the building");
    golden("iso-ghosted", &img);
    // The same with the shell solid: the walls cover most of the MEP from outside.
    let solid = render(&mut s, "iso-solid", json!({"width": 640, "height": 480, "dir": [-1, -1, 0.9], "ghost": false}));
    let mep =
        |img: &image::RgbaImage| ["duct_supply", "pipe_hot", "fire"].iter().map(|k| hue_like(img, bimlook::trade(k).unwrap().rgb)).sum::<usize>();
    assert!(mep(&solid) < mep(&img), "ghosting lets the MEP show: {} vs {}", mep(&solid), mep(&img));
}

#[test]
fn golden_closeup_shows_every_pipe_in_its_colour() {
    let mut s = building();
    // Level 3's ceiling space, close up (the sheet's coordinates: level 3 is drawn 400' east).
    let img = render(
        &mut s,
        "closeup",
        json!({"width": 640, "height": 480, "level": "Level 3", "dir": [-0.5, -1, 0.7], "around": [ft([404.0, 2.0])[0], ft([404.0, 2.0])[1], ft([416.0, 18.0])[0], ft([416.0, 18.0])[1]]}),
    );
    let keys = ["duct_supply", "duct_return", "pipe_cold", "pipe_hot", "pipe_sanitary", "pipe_vent", "pipe_gas", "tray"];
    let counts: Vec<(&str, usize)> = keys.iter().map(|k| (*k, hue_like(&img, bimlook::trade(k).unwrap().rgb))).collect();
    // The level's floor is in the frame too, so the thinnest pipe (vent) is a few dozen pixels.
    for (key, n) in &counts {
        assert!(*n > 20, "{key}: {n} pixels in its colour ({counts:?})");
    }
    golden("closeup", &img);
}

#[test]
fn golden_interior_view_is_lit_solid() {
    let mut s = building();
    // Level 1 seen into from above the south-east, its ceilings off: the rooms and the ceiling
    // space's runs.
    let img = render(&mut s, "interior", json!({"width": 640, "height": 480, "level": "Level 1", "dir": [0.6, -1, 0.8], "ghost": false}));
    // Solid surfaces (not ghosted): few pure-white pixels, walls lit in several shades.
    let white = near(&img, [255, 255, 255], 0);
    assert!(white < img.pixels().len() / 2, "{white} white pixels");
    assert!(hue_like(&img, bimlook::trade("duct_supply").unwrap().rgb) > 30, "the supply duct overhead");
    golden("interior", &img);
}

// ─── Scale ───────────────────────────────────────────────────────────────────

#[test]
fn a_60k_element_model_composes_quickly() {
    let mut s = building();
    let d = s.doc_mut().unwrap();
    let protos: Vec<Entity> = d.model.iter().filter(|e| made_as(e).is_some()).map(|e| (**e).clone()).collect();
    let mut items = Vec::new();
    while items.len() + protos.len() < 60_000 {
        for p in &protos {
            let mut e = p.clone();
            e.handle = d.new_handle();
            items.push(e);
            if items.len() + protos.len() >= 60_000 {
                break;
            }
        }
    }
    d.model.push_many(items);
    let d = s.doc().unwrap().clone();
    let t = std::time::Instant::now();
    let v = bimlook::display(&d).unwrap();
    let took = t.elapsed();
    assert!(!v.model.is_empty() && v.model.len() < 60_000, "the opening view, not all of it: {}", v.model.len());
    assert!(whole(&d).model.len() >= 60_000);
    assert!(took.as_millis() < 3_000, "the BIM view of 60k elements in {took:?}");
    let t = std::time::Instant::now();
    let r = s.execute("bim.tree", &json!({"limit": 5})).unwrap();
    assert!(r["total"].as_u64().unwrap() >= 60_000);
    assert!(t.elapsed().as_millis() < 5_000, "the tree of 60k elements in {:?}", t.elapsed());
    eprintln!("60k: view {took:?}, tree {:?}", t.elapsed());
}

#[test]
fn hostile_params_never_panic() {
    let mut s = building();
    let bad = [
        json!({"ghost_opacity": "x"}),
        json!({"ghost_opacity": f64::MAX}),
        json!({"ghost": 3}),
        json!({"level": 7}),
        json!({"style": "plaid"}),
        json!({"sheet": "yes"}),
    ];
    for p in &bad {
        let _ = s.execute("bim.look", p);
    }
    for p in [
        json!({"colors": 5}),
        json!({"colors": {"duct": [f64::NAN, 1, 2]}}),
        json!({"reset": [1, 2]}),
        json!({"visible": []}),
        json!({"colors": {"duct": "#ééé"}}),
    ] {
        let _ = s.execute("bim.trades", &p);
    }
    let long: Vec<String> = (0..10).map(|k| "x".repeat(k * 1000)).collect();
    for p in [
        json!({"path": []}),
        json!({"path": long}),
        json!({"path": [1, 2]}),
        json!({"limit": u64::MAX}),
        json!({"limit": -1}),
        json!({"path": ["Level 1"], "visible": "no"}),
    ] {
        let _ = s.execute("bim.tree", &p);
    }
    for p in [json!({"handle": "zz"}), json!({"handle": -1}), json!({"handles": ["1", "2"]}), json!({"handle": u64::MAX})] {
        let _ = s.execute("bim.element", &p);
    }
    for p in [
        json!({"style": "bim", "width": 0, "height": 0}),
        json!({"style": "bim", "dir": [0, 0, 0]}),
        json!({"ghost": "x", "width": 16, "height": 16}),
    ] {
        let _ = s.execute("model.render", &p);
    }
    // A hand-written spec value of the wrong shape reads as the defaults.
    let d = s.doc_mut().unwrap();
    d.building_spec = Some(r#"{"bim_view": {"colors": {"duct": "red"}, "hidden": 4}}"#.into()).into();
    assert_eq!(Look::of(s.doc().unwrap()), Look::default());
    let _ = bimlook::display(s.doc().unwrap());
}

#[test]
fn every_parameter_the_view_takes_is_documented() {
    let specs = cadaddy_engine::command_specs();
    let spec = |id: &str| specs.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id}"));
    for (id, p) in [
        ("bim.look", json!({"on": true, "ghost": true, "ghost_opacity": 0.2, "sheet": false, "level": null, "style": "shadededges"})),
        ("bim.trades", json!({"colors": {}, "visible": {}, "reset": false})),
        (
            "bim.tree",
            json!({"level": "a", "group": "b", "category": "c", "type": "d", "path": ["a"], "visible": true, "select": true, "zoom": true, "limit": 5}),
        ),
        ("bim.element", json!({"handle": "1", "open_source": false})),
        ("model.render", json!({"style": "bim", "ghost": true, "level": "a", "width": 1, "height": 1})),
    ] {
        assert!(!cadaddy_engine::takes_open_params(spec(id)), "{id} is strict");
        assert_eq!(cadaddy_engine::unknown_params(spec(id), &p), Vec::<String>::new(), "{id}");
    }
}

/// Zoom extents in 3D frames what 3D draws: the built model, not a print set's sheets spread
/// far off (their lines aren't drawn in the BIM view, so the building was a speck in a corner).
#[test]
fn zoom_extents_in_3d_frames_the_built_model_not_the_sheets() {
    let mut s = building();
    s.execute("line", &json!({"points": [[200_000.0, 200_000.0], [201_000.0, 200_000.0]]})).unwrap();
    s.execute("view.swiso", &json!({})).unwrap();
    let bim = s.view_extents().unwrap();
    assert!(bim.max.x - bim.min.x < 50_000.0 && bim.max.y - bim.min.y < 50_000.0, "the building only: {bim:?}");
    // The BIM view off: 3D draws the drawing as it is, the far line too.
    s.execute("bim.look", &json!({"on": false})).unwrap();
    let all = s.view_extents().unwrap();
    assert!(all.max.x - all.min.x > 100_000.0 || all.max.y - all.min.y > 100_000.0, "everything: {all:?}");
}

/// Whether the active drawing reads as having unsaved changes (the title's `*`, the close
/// prompt, an agent's quit held for the person).
fn modified(s: &Session) -> bool {
    s.state().unwrap().is_dirty()
}

/// The file formats, as the apps install them (a .cdy saves and opens).
fn file_hooks() {
    use cadaddy_engine::cmd::file::{CdyHooks, CdyState, CdyWrite, IoHooks, set_cdy_hooks, set_io};
    set_io(IoHooks {
        read: |b, name| cadaddy_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| cadaddy_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
        read_pdf: None,
        read_dwf: None,
        write_dwfx: None,
    });
    set_cdy_hooks(CdyHooks {
        save: |d, prev| {
            let prev = prev.and_then(|p| p.as_ref().downcast_ref::<cadaddy_io::cdy::SaveState>());
            let (out, state) = cadaddy_io::cdy::save(d, prev, &|| None)?;
            let out = match out {
                cadaddy_io::cdy::Output::Full(bytes) => CdyWrite::Full(bytes),
                cadaddy_io::cdy::Output::Append { from, bytes, index_at } => CdyWrite::Append { from, bytes, index_at },
            };
            Ok((out, std::sync::Arc::new(state)))
        },
        seed: |d, bytes| cadaddy_io::cdy::seed(d, bytes).map(|s| std::sync::Arc::new(s) as CdyState),
    });
}

/// The built building, saved and opened again: a drawing with nothing unsaved.
fn opened_clean(tag: &str) -> (Session, PathBuf) {
    let dir = std::env::temp_dir().join(format!("cadaddy-bimlook-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    file_hooks();
    let p = dir.join("Sample Building.cdy");
    let mut b = building();
    b.execute("saveas", &json!({"path": p.to_string_lossy()})).unwrap();
    let mut s = Session::new();
    s.execute("open", &json!({"path": p.to_string_lossy()})).unwrap();
    assert!(!modified(&s), "a drawing just opened has nothing unsaved");
    (s, p)
}

/// Q6575: looking at the built model is not an edit. The BIM look, its trades, ghosting, the
/// level shown, the view, the visual style and the fidelity tier leave a saved drawing
/// unmodified (as zoom and pan do), undoing and redoing them too; the look is still kept with
/// the drawing when it is next saved; a real edit still counts.
#[test]
fn looking_at_the_model_leaves_a_saved_drawing_unmodified() {
    let (mut s, p) = opened_clean("look");
    let steps: Vec<(&str, Value)> = vec![
        ("bim.look", json!({})),
        ("view.bim3d", json!({})),
        ("bim.look", json!({"on": true})),
        ("bim.look", json!({"ghost": false})),
        ("bim.look", json!({"ghost": "auto", "ghost_opacity": 0.4})),
        ("bim.look", json!({"level": "Level 2"})),
        ("bim.look", json!({"level": null})),
        ("bim.look", json!({"apart": true, "presentation": true})),
        ("bim.look", json!({"style": "realistic"})),
        ("bim.trades", json!({"visible": {"pipe": false}})),
        ("bim.trades", json!({"colors": {"duct": "#ff0000"}})),
        ("bim.tree", json!({"path": ["Level 1"], "visible": false})),
        ("bim.view", json!({"view": "architectural"})),
        ("view.fidelity", json!({"level": "floor"})),
    ];
    for (cmd, p) in &steps {
        s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd} {p}: {e}"));
        assert!(!modified(&s), "{cmd} {p} marked an unchanged drawing modified");
    }
    // What was set is what the view shows.
    let look = Look::of(s.doc().unwrap());
    assert!(look.hidden.contains("pipe") && look.apart && look.colors.get("duct") == Some(&[255, 0, 0]), "{look:?}");
    // Stepping back and forth through the view changes leaves it unmodified too.
    for _ in 0..3 {
        s.execute("u", &json!({})).unwrap();
        assert!(!modified(&s), "undoing a view change marked the drawing modified");
    }
    s.execute("redo", &json!({})).unwrap();
    assert!(!modified(&s), "redoing a view change marked the drawing modified");

    // A real edit still counts, the view changes around it don't hide it, and undoing it is
    // clean again.
    s.execute("line", &json!({"points": [[0, -120], [120, -120]]})).unwrap();
    assert!(modified(&s), "a drawn line is an unsaved change");
    s.execute("bim.look", &json!({"ghost": true})).unwrap();
    assert!(modified(&s), "a view change after an edit keeps the edit unsaved");
    s.execute("u", &json!({})).unwrap();
    assert!(modified(&s), "undoing the view change leaves the edit unsaved");
    s.execute("u", &json!({})).unwrap();
    assert!(!modified(&s), "undoing the edit is the drawing as saved");

    // The look is kept with the drawing when it is saved.
    s.execute("bim.trades", &json!({"visible": {"conduit": false}})).unwrap();
    assert!(!modified(&s));
    s.execute("qsave", &json!({})).unwrap();
    let mut t = Session::new();
    t.execute("open", &json!({"path": p.to_string_lossy()})).unwrap();
    assert!(Look::of(t.doc().unwrap()).hidden.contains("conduit"), "the saved look comes back with the drawing");
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

/// The view's settings at their defaults are no setting at all: asking for the look writes
/// nothing into the drawing and leaves no undo step.
#[test]
fn asking_for_the_look_writes_nothing() {
    let mut s = building();
    let before: Option<String> = s.doc().unwrap().building_spec.as_deref().map(str::to_string);
    let steps = s.state().unwrap().undo.len();
    s.execute("bim.look", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().building_spec.as_deref().map(str::to_string), before, "bim.look {{}} wrote into the building spec");
    assert_eq!(s.state().unwrap().undo.len(), steps, "bim.look {{}} left an undo step");
}
