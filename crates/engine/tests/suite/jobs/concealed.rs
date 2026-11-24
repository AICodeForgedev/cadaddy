//! Q6867 fix-concealed-branch-work-laid-exposed: in rooms not marked exposed, the routed branch
//! work is concealed — a drop to a wall device runs in that wall's stud cavity, never down the
//! wall's face in the room; horizontal branches run above the ceiling or in a wall, never across
//! a room below its ceiling.

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use serde_json::{Value, json};

use crate::conduitroute::storey_walls;

/// The storey's walls' thickness (feet): `storey_walls` draws them 7.25" apart.
const T: f64 = 7.25 / 12.0;
/// A ceiling of 9 ft.
const CEILING: f64 = 9.0;

fn device(id: &str, kind: &str, x: f64, y: f64, circuit: &str, mount_in: Option<f64>) -> Value {
    let mut f = json!({
        "type": {"value": "A", "source": "plan"},
        "symbol": {"value": id, "source": "plan"},
        "sheet": {"value": "E-101", "source": "plan"},
    });
    if !circuit.is_empty() {
        f["circuit"] = json!({"value": circuit, "source": "plan"});
    }
    if let Some(m) = mount_in {
        f["mount_height_in"] = json!({"value": m.to_string(), "source": "note"});
    }
    json!({"id": format!("device:L1:{id}"), "kind": kind, "level": "L1", "at_ft": [x, y], "fields": f})
}

/// A wall-mounted luminaire (a sconce) at 72" on `circuit`: its body stands on its wall's face.
fn sconce(id: &str, x: f64, y: f64, circuit: &str) -> Value {
    let mut t = device(id, "luminaire", x, y, circuit, Some(72.0));
    t["fields"]["mount"] = json!({"value": "wall", "source": "plan"});
    t
}

/// `t` a luminaire whose type carries its own junction box: no outlet box, its run ends on it.
fn own_box(mut t: Value) -> Value {
    t["fields"]["description"] = json!({"value": "WALL SCONCE, INTEGRAL JUNCTION BOX", "source": "schedule"});
    t
}

fn circuit(label: &str, conduit: &str) -> Value {
    json!({"id": format!("circuit:L1:E-101:{label}"), "kind": "circuit", "level": "L1", "at_ft": [0.0, 0.0], "fields": {
        "circuit": {"value": label, "source": "plan"},
        "panel": {"value": "LP1", "source": "plan"},
        "sheet": {"value": "E-101", "source": "plan"},
        "conductors": {"value": "2#12 + 1#12G", "source": "default"},
        "conduit": {"value": conduit, "source": "default"},
        "route": {"value": "estimated route", "source": "rule"}
    }})
}

/// One storey (10' floor to floor, 9' ceiling) inside a 40' x 24' ring of 7.25" walls; the panel
/// against the west wall; receptacles on the east and north walls, a switch on the west wall and
/// two ceiling lights.
fn building(tags: Vec<Value>) -> Session {
    building_in(tags, "101")
}

/// [`building`] with its room named `room` on the plan.
fn building_in(tags: Vec<Value>, room: &str) -> Session {
    let mut d = Drawing::new_imperial();
    storey_walls(&mut d, 0.0);
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    if s.execute("layer.new", &json!({"name": "A-ROOM-NAME", "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": "A-ROOM-NAME"})).expect("layer");
    }
    s.execute("text", &json!({"at": [240.0, 144.0], "text": room, "height": 6.0})).expect("room tag");
    let exterior = json!({
        "tag": "X1", "description": "EXTERIOR WALL", "source": "sample legend, mark X1",
        "layers": [
            {"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing", "side": "side1"},
            {"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "category": "framing", "side": "core"},
            {"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": "side2"}
        ]
    });
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": CEILING, "region": [-100, -100, 1000, 1000], "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": 7.25, "from": "pairs", "assembly": exterior}],
        "tags": tags,
        "mep": {"systems": [], "runs": [], "equipment": [
            {"tag": "LP1", "kind": "panel", "level": "L1", "min": [12, 120], "max": [32, 124], "height_ft": 4, "bottom_ft": 2.5,
             "enclosure": {"top_entry_in": [10.0, 4.0], "bottom_entry_in": [10.0, 4.0], "gutter_in": [0.0, 0.0]}}
        ]}
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    // The devices take their rooms, and the circuits are routed again by them.
    s.execute("bim.props.fill", &json!({})).expect("fill");
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    s
}

fn tags(conduit: &str) -> Vec<Value> {
    vec![
        device("L1", "luminaire", 30.0, 12.0, "LP1-1", None),
        device("L2", "luminaire", 10.0, 12.0, "LP1-1", None),
        device("S1", "switch", 1.0, 12.0, "", Some(48.0)),
        device("R1", "receptacle", 39.0, 6.0, "LP1-3", Some(18.0)),
        device("R2", "receptacle", 39.0, 18.0, "LP1-3", Some(18.0)),
        device("R3", "receptacle", 20.0, 23.0, "LP1-3", Some(18.0)),
        sconce("W1", 39.2, 12.0, "LP1-5"),
        sconce("W2", 30.0, 23.2, "LP1-5"),
        own_box(sconce("W3", 39.2, 3.0, "LP1-5")),
        own_box(sconce("W4", 12.0, 23.2, "LP1-5")),
        circuit("LP1-5", conduit),
        circuit("LP1-1", conduit),
        circuit("LP1-3", conduit),
    ]
}

/// Inside the ring of walls' body (feet, with a hair of slack).
fn in_wall(x: f64, y: f64) -> bool {
    let e = 0.06;
    let outer = x > -e && x < 40.0 + e && y > -e && y < 24.0 + e;
    let inner = x > T + e && x < 40.0 - T - e && y > T + e && y < 24.0 - T - e;
    outer && !inner
}

/// Over the panel against the west wall (its homeruns rise out of its top entry there).
fn at_panel(x: f64, y: f64) -> bool {
    x < T + 8.0 / 12.0 && (8.5..=11.5).contains(&y)
}

/// How far a plan point is inside the room from the nearest wall face (feet; ≤ 0 in a wall).
fn into_room(x: f64, y: f64) -> f64 {
    [x - T, 40.0 - T - x, y - T, 24.0 - T - y].into_iter().fold(f64::INFINITY, f64::min)
}

/// Every routed branch piece (a conduit stick, a cable) and its body's corners (feet): a bent
/// stick's body follows its bend.
fn pieces(s: &Session) -> Vec<(String, String, Vec<[f64; 3]>)> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter_map(|e| {
            let p = cadaddy_engine::doc::props::read(&e.common.xdata);
            let atom = p.get("atom").map(|x| x.text())?;
            if !matches!(atom.as_str(), "conduit" | "cable") {
                return None;
            }
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let vs = m.vertices.iter().map(|v| [v.x / 12.0, v.y / 12.0, v.z / 12.0]).collect();
            Some((atom, p.get("circuit").map(|x| x.text()).unwrap_or_default(), vs))
        })
        .collect()
}

/// The pieces laid in the open: any part of a piece's body below the ceiling and not in a wall
/// body (a hair of slack for the tube's own radius).
fn exposed(s: &Session) -> Vec<String> {
    let mut out = Vec::new();
    let all = pieces(s);
    assert!(!all.is_empty(), "the circuits are routed");
    for (atom, circuit, vs) in all {
        let open: Vec<&[f64; 3]> = vs.iter().filter(|v| v[2] < CEILING - 0.1 && !in_wall(v[0], v[1]) && !at_panel(v[0], v[1])).collect();
        let Some(worst) = open.iter().max_by(|a, b| into_room(a[0], a[1]).total_cmp(&into_room(b[0], b[1]))) else { continue };
        let (lo, hi) = vs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v[2]), h.max(v[2])));
        out.push(format!(
            "{atom} {circuit} from {lo:.2} to {hi:.2} ft up: {:.2} in into the room at [{:.3}, {:.3}, {:.3}]",
            into_room(worst[0], worst[1]) * 12.0,
            worst[0],
            worst[1],
            worst[2]
        ));
    }
    out
}

/// The boxes and the devices' bodies, for a failure's message.
fn boxes(s: &Session) -> Vec<String> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .map(|e| cadaddy_engine::doc::props::read(&e.common.xdata))
        .filter(|p| p.get("atom").map(|x| x.text()).as_deref() == Some("box"))
        .map(|p| format!("box {:?} {:?}", p.get("start").map(|x| x.text()), p.get("box_of").map(|x| x.text())))
        .collect()
}

/// Q6867: every drop to a wall device runs inside its wall (the stud cavity), never down the
/// wall's face in the room — a sconce's body stands on the face, and one whose type carries its
/// own junction box takes no outlet box in the wall — and nothing runs level across the room
/// below its ceiling. The router's own check says so too, and every sconce is still reached.
#[test]
fn branch_drops_run_inside_their_walls_never_down_the_face() {
    let mut s = building(tags("3/4\" EMT"));
    let open = exposed(&s);
    assert!(open.is_empty(), "{} pieces laid in the open:\n{}\n{}", open.len(), open.join("\n"), boxes(&s).join("\n"));
    let rep = s.execute("conduit.route", &json!({"max": 2000})).expect("report");
    let walled = &rep["wall_drops"];
    assert!(walled["into_wall_behind_body"].as_u64().unwrap_or(0) >= 4, "the sconces' drops start in the wall behind them: {walled}");
    let c = &rep["concealment"];
    assert!(c["runs_checked"].as_u64().unwrap_or(0) > 0, "{c}");
    assert_eq!((c["exposed_drops"].as_u64(), c["exposed_level_pieces"].as_u64()), (Some(0), Some(0)), "{c}");
    // Each sconce's run still reaches it: a piece's body ends at its own body (through its back,
    // out of the wall), or at its outlet box in the wall behind it.
    let d = s.doc().expect("doc");
    let all = pieces(&s);
    let mut sconces = 0;
    for e in d.model.iter().filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device")) {
        let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { continue };
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for v in &m.vertices {
            for (k, x) in [v.x / 12.0, v.y / 12.0, v.z / 12.0].into_iter().enumerate() {
                lo[k] = lo[k].min(x);
                hi[k] = hi[k].max(x);
            }
        }
        let kind = cadaddy_engine::doc::props::read(&e.common.xdata).get("kind").map(|p| p.text()).unwrap_or_default();
        if kind != "luminaire" || hi[2] > 8.0 {
            continue;
        }
        sconces += 1;
        let gap = |v: &[f64; 3]| (0..3).map(|k| (lo[k] - v[k]).max(v[k] - hi[k]).max(0.0).powi(2)).sum::<f64>().sqrt();
        let near = all.iter().flat_map(|p| p.2.iter()).map(gap).fold(f64::INFINITY, f64::min);
        assert!(near <= 3.0 / 12.0, "a piece reaches the sconce at {lo:?}..{hi:?}: nearest {:.2} in", near * 12.0);
    }
    assert_eq!(sconces, 4, "the four sconces are built on the walls");
}

/// In a room marked exposed (an electrical room) the drops run on the wall's face as the field
/// runs exposed work there: nothing is moved into the wall.
#[test]
fn in_a_room_marked_exposed_the_drops_stay_on_the_face() {
    let mut s = building_in(tags("3/4\" EMT"), "ELEC 100");
    let rep = s.execute("conduit.route", &json!({"max": 2000})).expect("report");
    assert_eq!(rep["wall_drops"]["into_wall_behind_body"], json!(0), "{}", rep["wall_drops"]);
}
