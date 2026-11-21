//! Q6847: raceway run inside a framed wall is held by the studs it is bored through, never by a
//! strut trapeze and rods inside the wall's body. A made-up two-storey building (10 ft floor to
//! floor): a 20 ft 2x6 stud wall on the lower storey, two 1/2" EMT runs bored through its studs
//! 24" over the floor, side by side in its cavity; and the same two runs laid out in the room,
//! exposed, which hang on trapezes as before. The support check finds no trapeze piece inside a
//! wall and no rod through the floor over its storey.

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use serde_json::{Value, json};

/// The building and the build's report. `exposed`: a second pair of runs out in the room.
fn building(exposed: bool) -> (Session, Value) {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    // The wall's two faces on the lower storey's plan, 6 3/4" apart about y = 100.
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).expect("layer");
    for y in [96.625, 103.375] {
        s.execute("line", &json!({"points": [[0.0, y], [240.0, y]]})).expect("face");
    }
    let stud = json!({
        "tag": "W6", "description": "2X6 WOOD STUD WALL", "height": "full",
        "layers": [
            {"material": "5/8\" gypsum board", "thickness_in": 0.625, "side": "side1", "category": "board"},
            {"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "side": "core", "category": "framing", "spacing_in": 16},
            {"material": "5/8\" gypsum board", "thickness_in": 0.625, "side": "side2", "category": "board"}
        ]
    });
    let run = |y: f64, x0: f64| json!({"system": "E-COND", "level": "L1", "points": [[x0, y], [x0 + 240.0, y]], "size_in": [0.5, 0], "bottoms_ft": [2], "size_source": "tag", "height_source": "tag"});
    // In the wall's cavity, 1 1/4" either side of its centreline (y = 100).
    let mut runs = vec![run(98.75, 0.0), run(101.25, 0.0)];
    if exposed {
        runs.push(run(300.0, 0.0));
        runs.push(run(303.0, 0.0));
    }
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0], "region": [-100, -100, 600, 600]},
            {"name": "L2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0], "region": [2000, -100, 2700, 600]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "W6"}],
        "wall_types": [{"name": "W6", "thickness_in": 6.75, "from": "pairs", "assembly": stud}],
        "walls": [{"level": "L1", "a": [0.0, 100.0], "b": [240.0, 100.0], "wall_type": "W6", "height_ft": 9}],
        "mep": {
            "systems": [{"name": "E-COND", "layer": "E-COND", "kind": "conduit", "size_in": [0.5, 0], "bottom_ft": 2}],
            "runs": runs
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let built = s.execute("model.build", &json!({"route": false})).expect("build");
    assert!(built["atoms"].as_u64().unwrap_or(0) > 0, "{built}");
    assert_eq!(built["walls"].as_u64(), Some(1), "the wall is built: {built}");
    (s, built)
}

fn check(s: &Session) -> Value {
    cadaddy_engine::cmd::mepatoms::support_check(s.doc().expect("doc"))
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

/// The finding's case: the runs in the wall get no trapeze, no rod, no strut there; their own
/// straps (on the studs) hold them.
#[test]
fn raceway_inside_a_stud_wall_gets_no_trapeze() {
    let (s, built) = building(false);
    let sup = &built["supports"];
    let tops = &sup["rodTops"];
    let c = check(&s);
    let p = &c["placement"];
    assert_eq!(
        (n(&sup["trapezes"]), n(&sup["byKind"]["rod"]), n(&p["supportsInWall"]), n(&p["rodsThroughFloor"])),
        (0, 0, 0, 0),
        "no trapeze, rod or strut in the wall: {sup} {c}"
    );
    assert!(n(&tops["legsInWall"]) >= 2, "the runs lie in the wall: {sup}");
    assert!(n(&tops["stretchesInWall"]) >= 1, "{sup}");
    assert!(n(&sup["byKind"]["strap"]) > 0, "the straps stay: {sup}");
}

/// The same runs out in the room still hang on trapezes, their rods ending under the floor over
/// the storey (10 ft); none of them inside the wall.
#[test]
fn exposed_runs_beside_still_hang_on_trapezes_within_their_storey() {
    let (s, built) = building(true);
    let sup = &built["supports"];
    assert!(n(&sup["trapezes"]) >= 2, "{sup}");
    assert!(n(&sup["byKind"]["rod"]) >= 4, "{sup}");
    let c = check(&s);
    let p = &c["placement"];
    assert!(n(&p["rods"]) >= 4 && n(&p["trapezePieces"]) > 0, "{c}");
    assert_eq!((n(&p["supportsInWall"]), n(&p["rodsThroughFloor"])), (0, 0), "{c}");
}
