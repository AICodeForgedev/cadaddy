//! A room finish schedule's finishes reach the model and the takeoff (Q6773): the rooms a
//! schedule (or a finish plan's tags) gives finishes are floored with them, a base marked `N/A`
//! is not laid and a scheduled base comes in at the legend's height, a room left open to the
//! structure gets no ceiling, and paint goes only on the surfaces the schedule paints. The spec
//! rooms here hold what the guided job's finish step reads off the sheets
//! (`cmd::finishsched`, tested on its own). Made-up plan and marks only.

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

const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;

/// A 40' x 24' storey: masonry-like exterior walls, a partition at 20', rooms 301 and 302; the
/// spec rooms as the finish step leaves them (`rooms`).
fn building(rooms: Value) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [480.0, 288.0]);
    rect(&mut s, [T, T], [480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(&mut s, [240.0 + dx, T], [240.0 + dx, 288.0 - T]);
    }
    layer(&mut s, "A-ROOM-NAME");
    s.execute("text", &json!({"at": [120.0, 144.0], "text": "301", "height": 6.0})).unwrap();
    s.execute("text", &json!({"at": [360.0, 144.0], "text": "302", "height": 6.0})).unwrap();
    let board = |side: &str| json!({"material": "5/8\" gypsum board", "thickness_in": 0.625, "category": "board", "side": side});
    let partition = json!({
        "tag": "P1", "description": "PARTITION", "source": "sample legend, mark P1",
        "layers": [board("side1"), {"material": "3 5/8\" metal studs", "thickness_in": 3.625, "category": "framing", "spacing_in": 16.0, "side": "core"}, board("side2")]
    });
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "P1"}],
        "wall_types": [{"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": partition}],
        "rooms": rooms
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert!(r["tradePieces"].as_u64().unwrap_or(0) > 0, "the build lays out trade pieces: {r}");
    s
}

/// The model's trade pieces of a kind: each one's properties.
fn pieces(s: &Session, kind: &str) -> Vec<cadaddy_doc::props::Props> {
    let d = s.doc().unwrap();
    let k = format!("part:atom:{kind}");
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom"))
        .filter(|e| e.common.xdata.iter().any(|x| x.value == k.as_str()))
        .map(|e| cadaddy_doc::props::read(&e.common.xdata))
        .collect()
}

fn text(p: &cadaddy_doc::props::Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

/// The model's built ceilings: each one's room tag.
fn ceiling_rooms(s: &Session) -> Vec<String> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("ceiling"))
        .map(|e| e.common.xdata.iter().find_map(|x| x.value.strip_prefix("room:").map(str::to_string)).unwrap_or_default())
        .collect()
}

fn scheduled() -> Value {
    let src = "A-9 ROOM FINISH SCHEDULE";
    json!([
        {"name": "WORKSHOP", "number": "301", "level": "1", "finishes_source": src, "base": "N/A",
         "materials": {"floor": "XC-1 SEALED CONCRETE", "wall": "XF-1 FRP PANELS", "ceiling": "QP-1 PAINT"}},
        {"name": "PUMP ROOM", "number": "302", "level": "1", "finishes_source": src, "base": "6\" XB-6 RUBBER BASE",
         "materials": {"floor": "XC-1 SEALED CONCRETE", "wall": "QP-2 PAINT", "ceiling": "OPEN TO STRUCTURE"}}
    ])
}

#[test]
fn a_room_finish_schedules_finishes_are_laid() {
    let s = building(scheduled());
    // Flooring: the schedule's finish, with the schedule as its source.
    let floors = pieces(&s, "flooring");
    assert_eq!(floors.len(), 2, "both rooms floored");
    for f in &floors {
        assert_eq!(text(f, "item"), "flooring XC-1 SEALED CONCRETE");
        let src = f.get("item").map(|p| p.source.clone()).unwrap();
        assert_eq!(src.kind.as_str(), "schedule", "{src:?}");
        assert_eq!(src.doc.as_deref(), Some("A-9 ROOM FINISH SCHEDULE"));
    }
    // Base: none where the schedule says N/A, the scheduled base (at its legend's height) elsewhere.
    let bases = pieces(&s, "base");
    let items: Vec<String> = bases.iter().map(|b| format!("{} @ {}", text(b, "item"), text(b, "room"))).collect();
    // (runs on its faces, Q6866: every one the pump room's, 6" high)
    assert!(!bases.is_empty(), "{items:?}");
    assert!(items.iter().all(|i| i.starts_with("6\" XB-6 RUBBER BASE @ ") && i.contains("302")), "{items:?}");
    assert!(bases.iter().all(|b| text(b, "height_in") == "6"), "{items:?}");
    // Ceilings: none in the room open to the structure.
    let ceilings = ceiling_rooms(&s);
    assert!(!ceilings.is_empty() && ceilings.iter().all(|r| !r.contains("302")), "{ceilings:?}");
    // Paint: the workshop's painted ceiling, the pump room's painted walls; not the workshop's
    // FRP walls, nor a ceiling the pump room has none of.
    let paint = pieces(&s, "paint");
    let at = |room: &str, ceiling: bool| paint.iter().filter(|p| text(p, "room").contains(room) && (text(p, "face") == "ceiling") == ceiling).count();
    assert!(at("301", true) > 0, "the workshop's ceiling is painted");
    assert_eq!(at("301", false), 0, "the workshop's FRP walls get no paint");
    assert!(at("302", false) > 0, "the pump room's walls are painted");
    assert_eq!(at("302", true), 0, "no ceiling, no ceiling paint");
    // The rooms list their scheduled finishes.
    let mut s = s;
    let sched = s.execute("bim.schedule", &json!({"kind": "room_finish"})).unwrap();
    let row = |n: &str| sched["rows"].as_array().into_iter().flatten().find(|r| r["number"] == n).cloned().unwrap_or_default();
    assert_eq!(row("301")["floor_finish"], "XC-1 SEALED CONCRETE", "{sched}");
    assert_eq!(row("301")["wall_finish"], "XF-1 FRP PANELS", "{sched}");
    assert_eq!(row("302")["ceiling_finish"], "OPEN TO STRUCTURE", "{sched}");
}

/// Rooms with no finishes read keep the defaults: flooring with no finish, the rules' base, a
/// ceiling with its paint, painted walls.
#[test]
fn rooms_with_no_schedule_keep_the_defaults() {
    let s = building(json!([{"name": "WORKSHOP", "number": "301", "level": "1"}, {"name": "PUMP ROOM", "number": "302", "level": "1"}]));
    let floors = pieces(&s, "flooring");
    assert!(
        floors.iter().all(|f| text(f, "item") == "flooring (no finish given)"),
        "{:?}",
        floors.iter().map(|f| text(f, "item")).collect::<Vec<_>>()
    );
    let rooms: std::collections::BTreeSet<String> = pieces(&s, "base").iter().map(|b| text(b, "room")).collect();
    assert_eq!(rooms.len(), 2, "base in both rooms: {rooms:?}");
    assert_eq!(ceiling_rooms(&s).len(), 2);
    let paint = pieces(&s, "paint");
    for room in ["301", "302"] {
        assert!(paint.iter().any(|p| text(p, "room").contains(room) && text(p, "face") == "ceiling"), "{room} ceiling paint");
        assert!(paint.iter().any(|p| text(p, "room").contains(room) && text(p, "face") != "ceiling"), "{room} wall paint");
    }
}
