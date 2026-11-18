//! Q6776 fix-fix-ceiling-membrane-from-ceiling-height: a gypsum ceiling fastened to the framing
//! over it is stacked from that framing's underside down (its resilient channel, then layer 1,
//! layer 2), not hung from the room's ceiling height; the channel is laid as its own pieces
//! across the framing; only a suspended ceiling hangs at its height, its last layer's underside
//! there. A made-up stacked two-storey wood building, 10' floor to floor: 16" joists over the
//! first storey, trusses over the second; rated floor/ceiling and roof/ceiling membranes in the
//! ceiling legend; room ceiling heights a few inches off the framing (as a nominal or derived
//! height is).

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
/// The rooms' ceiling height, feet above their floor (8'-3").
const CEILING_FT: f64 = 8.25;

/// A 40' x 24' storey at `ox`: exterior walls, a partition at 20', two numbered rooms.
fn storey(s: &mut Session, ox: f64, n: u32) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + 480.0, 288.0]);
    rect(s, [ox + T, T], [ox + 480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(s, [ox + 240.0 + dx, T], [ox + 240.0 + dx, 288.0 - T]);
    }
    layer(s, "A-ROOM-NAME");
    text(s, [ox + 120.0, 144.0], &format!("{n}01"));
    text(s, [ox + 360.0, 144.0], &format!("{n}02"));
}

fn gyp(m: &str, t: f64) -> Value {
    json!({"material": m, "thickness_in": t, "category": "board"})
}

/// The building; `suspended`: room 102 takes a suspended gypsum ceiling type.
fn building(suspended: bool) -> (Session, Value) {
    let mut s = Session::new();
    storey(&mut s, 0.0, 1);
    storey(&mut s, 2000.0, 2);
    let rc = json!({"material": "1/2\" resilient channel @ 16\" o.c.", "thickness_in": 0.5, "category": "furring", "spacing_in": 16.0});
    let types = vec![
        // Listed from the room's face up, as the ceiling legend gives them.
        json!({"name": "FC-1", "description": "1 HR FLOOR/CEILING ASSEMBLY", "kind": "gypsum", "fire_rating": "1 HR",
               "layers": [gyp("5/8\" Type X gypsum board", 0.625), gyp("5/8\" Type X gypsum board", 0.625), rc.clone()]}),
        json!({"name": "RC-1", "description": "1 HR ROOF/CEILING ASSEMBLY", "kind": "gypsum", "fire_rating": "1 HR",
               "layers": [gyp("5/8\" Type C gypsum board", 0.625), gyp("5/8\" Type C gypsum board", 0.625), rc]}),
        json!({"name": "SUS-1", "description": "GYPSUM BOARD CEILING", "kind": "gypsum",
               "layers": [gyp("5/8\" gypsum board", 0.625),
                          {"material": "7/8\" furring channel @ 16\" o.c.", "thickness_in": 0.875, "category": "furring", "spacing_in": 16.0},
                          {"material": "1 1/2\" cold-rolled main runners @ 48\" o.c.", "thickness_in": 1.5, "category": "framing", "spacing_in": 48.0}]}),
    ];
    let derived = "derived: underside of the floor/ceiling assembly over the level (no height on the ceiling plan)";
    let mut r102 = json!({"name": "SUITE", "number": "102", "level": "1", "ceiling_ft": CEILING_FT, "ceiling_source": derived});
    if suspended {
        r102["ceiling_type"] = json!("SUS-1");
    }
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "stack": true,
        "levels": [
            {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": CEILING_FT, "region": [-100, -100, 1000, 1000]},
            {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": CEILING_FT, "region": [1900, -100, 3000, 1000]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall"}],
        "ceiling_types": types,
        "rooms": [
            {"name": "OFFICE", "number": "101", "level": "1", "ceiling_ft": CEILING_FT, "ceiling_source": derived},
            r102,
            {"name": "OFFICE", "number": "201", "level": "2", "ceiling_ft": CEILING_FT},
            {"name": "SUITE", "number": "202", "level": "2", "ceiling_ft": CEILING_FT}
        ],
        "floor_framing": [{"level": "2", "member": "joist", "spacing_in": 24.0, "depth_in": 16.0, "spacing_status": "read", "depth_status": "read",
                           "source": "S-2: 16\" I-JOISTS @ 24\" OC TYP."}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    // The roof trusses from their submittal.
    let dir = std::env::temp_dir().join(format!("cadaddy-ceilmembrane-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Sample Roof Trusses.txt"), "Truss: T1\nQty: 21\nSpacing: 24.0 \"\n").unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let b = s.execute("bim.atoms.build", &json!({})).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (s, b)
}

type Bx = ([f64; 3], [f64; 3]);

/// A made piece: its box and its properties as text.
struct Atom {
    bx: Bx,
    props: std::collections::BTreeMap<String, String>,
}

/// The made pieces of `kind`.
fn atoms(s: &Session, kind: &str) -> Vec<Atom> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}")))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let ps = cadaddy_doc::props::read(&e.common.xdata);
            let props = ps.iter().map(|(k, p)| (k.to_string(), p.text())).collect();
            lo[0].is_finite().then_some(Atom { bx: (lo, hi), props })
        })
        .collect()
}

impl Atom {
    fn get(&self, k: &str) -> &str {
        self.props.get(k).map(String::as_str).unwrap_or_default()
    }
}

/// A room's ceiling sheets of board layer `n`.
fn sheets<'a>(all: &'a [Atom], room: &str, n: u32) -> Vec<&'a Atom> {
    all.iter().filter(|a| a.get("face") == "ceiling" && a.get("room").contains(room) && a.get("layer") == n.to_string()).collect()
}

/// The lowest bottom of the members over a sheet in plan (overlapping it by more than 0.1"),
/// among those whose bottom is within 3' over `from`.
fn under_over(members: &[Atom], sheet: &Bx, from: f64) -> Option<f64> {
    members
        .iter()
        .filter(|m| (0..2).all(|i| m.bx.1[i].min(sheet.1[i]) - m.bx.0[i].max(sheet.0[i]) > 0.1))
        .map(|m| m.bx.0[2])
        .filter(|z| *z > from - 6.0 && *z < from + 36.0)
        .reduce(f64::min)
}

#[test]
fn a_rated_ceiling_is_stacked_from_the_underside_of_the_framing_on_its_channel() {
    let (s, b) = building(false);
    let all_sheets = atoms(&s, "sheet");
    let joists = atoms(&s, "joist");
    let trusses = atoms(&s, "truss");
    assert!(!joists.is_empty() && !trusses.is_empty(), "the floor and roof are framed: {b}");
    let ceiling = CEILING_FT * 12.0;
    for (room, members, floor) in [("101", &joists, 0.0), ("102", &joists, 0.0), ("201", &trusses, 120.0), ("202", &trusses, 120.0)] {
        let one = sheets(&all_sheets, room, 1);
        let two = sheets(&all_sheets, room, 2);
        assert!(!one.is_empty() && !two.is_empty(), "room {room}: two board layers: {b}");
        // Every sheet of layer 1: its top under the framing over it less the 1/2" channel; layer
        // 2's underside under that by both layers (within 1/16").
        let mut off = Vec::new();
        for (n, layer) in [(1, &one), (2, &two)] {
            for sh in layer {
                let Some(under) = under_over(members, &sh.bx, floor + ceiling) else { continue };
                let (want_top, want_bottom) = if n == 1 { (under - 0.5, under - 1.125) } else { (under - 1.125, under - 1.75) };
                if (sh.bx.1[2] - want_top).abs() > 1.0 / 16.0 || (sh.bx.0[2] - want_bottom).abs() > 1.0 / 16.0 {
                    off.push((n, sh.bx.0[2], sh.bx.1[2], under));
                }
            }
        }
        assert!(off.is_empty(), "room {room}: {} sheets not stacked under the framing (layer, bottom, top, framing): {:?}", off.len(), off.first());
        // Sheets with framing over them: most of them.
        let framed = one.iter().filter(|sh| under_over(members, &sh.bx, floor + ceiling).is_some()).count();
        assert!(framed * 2 >= one.len(), "room {room}: {framed} of {} sheets under framing", one.len());
        // The room's height and the finish as stacked differ: both kept, with why.
        let sh = one.first().unwrap();
        assert_eq!(sh.get("ceiling_height_design"), "8'-3\"", "room {room}: {:?}", sh.props);
        assert!(!sh.get("ceiling_height_built").is_empty() && sh.get("ceiling_height_change_in").parse::<f64>().is_ok(), "{:?}", sh.props);
        assert!(sh.get("hung_from").contains("underside of the") && sh.get("hung_from").contains("resilient channel"), "{:?}", sh.props);
    }
    // The finish under the joists: 16" joists' bottom less channel and boards.
    let jb = joists.iter().map(|j| j.bx.0[2]).fold(f64::INFINITY, f64::min);
    let built = sheets(&all_sheets, "101", 2).iter().map(|sh| sh.bx.0[2]).fold(f64::INFINITY, f64::min);
    assert!((built - (jb - 1.75)).abs() < 1.0 / 16.0, "{built} vs joists at {jb}");

    // The resilient channel laid as its own pieces, across the joists (the joists run along y:
    // the rows along x), under them, about one row per 16" of the room's depth.
    let channel: Vec<Atom> = atoms(&s, "furring").into_iter().filter(|a| a.get("face") == "ceiling").collect();
    for room in ["101", "102", "201", "202"] {
        let rows: Vec<&Atom> = channel.iter().filter(|a| a.get("room").contains(room)).collect();
        assert!(!rows.is_empty(), "room {room}: channel laid");
        let len: f64 = rows.iter().map(|a| a.get("length_ft").parse::<f64>().unwrap_or(0.0)).sum();
        // A 19'-6" x 22'-10" room: 17 rows of about 19.5'.
        assert!(len > 15.0 * 19.0 && len < 19.0 * 20.0, "room {room}: {len} ft of channel");
        assert!(rows.iter().all(|a| a.get("spacing_in") == "16"), "the type's spacing");
    }
    let rows101: Vec<&Atom> = channel.iter().filter(|a| a.get("room").contains("101")).collect();
    for a in &rows101 {
        assert!(a.bx.1[0] - a.bx.0[0] > a.bx.1[1] - a.bx.0[1], "a row along x, across the joists: {:?}", a.bx);
        assert!((a.bx.1[2] - jb).abs() < 1.0 / 16.0, "under the joists: {:?} vs {jb}", a.bx);
    }
    // The build reports it.
    let c = &b["checks"]["ceilingMembranes"];
    assert!(c["stackedUnderFraming"].as_u64().unwrap_or(0) >= 4, "{c}");
    assert!(c["heightChanged"].as_u64().unwrap_or(0) >= 4, "{c}");
    assert!(c["changed"].as_array().is_some_and(|l| l.iter().any(|x| x["design"] == json!("8'-3\""))), "{c}");
}

#[test]
fn a_suspended_ceiling_hangs_at_its_height_its_last_layer_under_it() {
    let (s, b) = building(true);
    let all_sheets = atoms(&s, "sheet");
    let one = sheets(&all_sheets, "102", 1);
    assert!(!one.is_empty(), "{b}");
    assert!(sheets(&all_sheets, "102", 2).is_empty(), "one layer");
    let ceiling = CEILING_FT * 12.0;
    for sh in &one {
        assert!((sh.bx.0[2] - ceiling).abs() < 1.0 / 16.0 && (sh.bx.1[2] - (ceiling + 0.625)).abs() < 1.0 / 16.0, "{:?}", sh.bx);
        assert!(sh.get("hung_from").contains("suspended"), "{:?}", sh.props);
        assert!(sh.get("ceiling_height_design").is_empty(), "no change to its height: {:?}", sh.props);
    }
    // Its neighbour under the same joists is still stacked under them.
    assert!(sheets(&all_sheets, "101", 1).iter().all(|sh| sh.bx.1[2] > ceiling + 2.0), "room 101 under the joists");
}
