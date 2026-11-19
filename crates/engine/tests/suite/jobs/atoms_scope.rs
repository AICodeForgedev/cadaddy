//! A scoped trade layout (Q6820): `bim.atoms.build` takes a scope (elements by handle, rooms,
//! levels, a surface kind) and replaces only the pieces in it. Every other piece, and the edits
//! made to it, stays as it is. A made-up two-storey building with board walls and ceilings.

use cadaddy_engine::Session;
use serde_json::json;
use std::collections::BTreeMap;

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

fn building() -> Session {
    let mut s = Session::new();
    storey(&mut s, 0.0, 1);
    storey(&mut s, 2000.0, 2);
    let gyp = |m: &str, t: f64| json!({"material": m, "thickness_in": t, "category": "board"});
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [
            {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]},
            {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [1900, -100, 3000, 1000]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "P1"}],
        "wall_types": [{"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": {
            "tag": "P1", "height": "full",
            "layers": [
                {"material": "5/8\" gypsum board", "thickness_in": 0.625, "side": "side1", "category": "board"},
                {"material": "3 5/8\" metal studs @ 16\" o.c.", "thickness_in": 3.625, "side": "core", "category": "framing", "spacing_in": 16},
                {"material": "5/8\" gypsum board", "thickness_in": 0.625, "side": "side2", "category": "board"}]}}],
        "ceiling_types": [{"name": "GB-1", "description": "GYPSUM BOARD CEILING", "kind": "gypsum", "layers": [gyp("1/2\" gypsum board", 0.5)]}],
        "rooms": [
            {"name": "OFFICE", "number": "101", "level": "1", "ceiling_type": "GB-1"},
            {"name": "SUITE", "number": "102", "level": "1", "ceiling_type": "GB-1"},
            {"name": "OFFICE", "number": "201", "level": "2", "ceiling_type": "GB-1"},
            {"name": "SUITE", "number": "202", "level": "2", "ceiling_type": "GB-1"}
        ]
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

/// One trade piece as it is now.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    trade: String,
    kind: String,
    level: String,
    room: String,
    face: String,
    host: String,
    /// Its xdata and colour, whole: an untouched piece keeps both.
    xdata: String,
    color: String,
}

fn pieces(s: &Session) -> BTreeMap<String, Piece> {
    let d = s.doc().unwrap();
    let mut out = BTreeMap::new();
    for e in d.model.iter() {
        if cadaddy_engine::cmd::wallgen::made_as(e).as_deref() != Some("atom") {
            continue;
        }
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let get = |k: &str| ps.get(k).map(|p| p.text().trim().to_string()).unwrap_or_default();
        let tag = |k: &str| e.common.xdata.iter().find_map(|t| t.value.strip_prefix(&format!("{k}:")).map(str::to_string)).unwrap_or_default();
        let level = cadaddy_engine::cmd::bspec::made_level(e).unwrap_or_default();
        out.insert(
            e.handle.hex(),
            Piece {
                trade: tag("trade"),
                kind: tag("part").trim_start_matches("atom:").to_string(),
                level,
                room: get("room"),
                face: get("face"),
                host: get("host"),
                xdata: format!("{:?}", e.common.xdata),
                color: format!("{:?}", e.common.color),
            },
        );
    }
    out
}

fn built(s: &Session, part: &str) -> BTreeMap<String, (String, String)> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some(part))
        .map(|e| {
            let room = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("room:").map(str::to_string)).unwrap_or_default();
            (e.handle.hex(), (cadaddy_engine::cmd::bspec::made_level(e).unwrap_or_default(), room))
        })
        .collect()
}

/// The pieces of `before` that are not in `after` (replaced or removed) and the ones of `after`
/// not in `before` (laid).
fn changed(before: &BTreeMap<String, Piece>, after: &BTreeMap<String, Piece>) -> (Vec<Piece>, Vec<Piece>) {
    let gone = before.iter().filter(|(h, p)| after.get(*h) != Some(p)).map(|(_, p)| p.clone()).collect();
    let new = after.iter().filter(|(h, p)| before.get(*h) != Some(p)).map(|(_, p)| p.clone()).collect();
    (gone, new)
}

#[test]
fn relaying_one_rooms_ceiling_leaves_every_other_piece_and_its_edits() {
    let mut s = building();
    let before = pieces(&s);
    let ceilings = built(&s, "ceiling");
    let in_101 = |p: &Piece| ceilings.get(&p.host).is_some_and(|(_, room)| room.contains("101"));
    assert!(before.values().any(|p| p.trade == "drywall" && in_101(p) && p.kind == "sheet"), "room 101 has ceiling board");
    // A person's edit on a wall's board in the other room: its colour.
    let (edited, _) =
        before.iter().find(|(_, p)| p.trade == "drywall" && p.kind == "sheet" && p.face.starts_with("side") && p.room.contains("102")).unwrap();
    s.execute("properties.set", &json!({"handles": [edited], "color": 3})).unwrap();
    let before = pieces(&s);
    let r = s.execute("bim.atoms.build", &json!({"trades": ["drywall"], "rooms": ["101"], "surface": "ceilings"})).unwrap();
    let after = pieces(&s);
    let (gone, new) = changed(&before, &after);
    // CHECK: nothing outside room 101's ceiling changed; the edited wall sheet is as it was.
    assert_eq!(after.get(edited.as_str()), before.get(edited.as_str()), "the edited wall sheet stays: {r}");
    for p in gone.iter().chain(new.iter()) {
        assert!(p.trade == "drywall" && in_101(p), "only room 101's ceiling board changes, not {p:?}: {r}");
    }
    // The ceiling was re-laid: its pieces replaced by as many of the same kinds.
    assert!(!gone.is_empty(), "{r}");
    let kinds = |v: &[Piece]| {
        let mut k: Vec<String> = v.iter().map(|p| p.kind.clone()).collect();
        k.sort();
        k
    };
    assert_eq!(kinds(&gone), kinds(&new), "{r}");
    // Reported per scope.
    assert_eq!(r["removed"].as_u64(), Some(gone.len() as u64), "{r}");
    assert_eq!(r["laid"].as_u64(), Some(new.len() as u64), "{r}");
    assert_eq!(r["scope"]["surface"], json!("ceilings"), "{r}");
    assert_eq!(r["scope"]["rooms"], json!(["101"]), "{r}");
    assert!(r["kept"].as_u64().unwrap_or(0) > 100, "the drywall pieces outside the scope, left as they were: {r}");
    assert!(r["removedByTrade"]["drywall"].as_u64().unwrap_or(0) > 0, "{r}");
}

#[test]
fn a_scope_by_element_level_or_surface_replaces_only_its_pieces() {
    let mut s = building();
    // One wall, every trade: only that wall's pieces change.
    let before = pieces(&s);
    let walls = built(&s, "wall");
    let on = |h: &str, trade: &str| before.values().filter(|p| p.host == h && p.trade == trade).count();
    let (wall, _) = walls.iter().find(|(h, _)| on(h, "framing") > 5 && on(h, "drywall") > 0).unwrap();
    let r = s.execute("bim.atoms.build", &json!({"elements": [wall]})).unwrap();
    let after = pieces(&s);
    let (gone, new) = changed(&before, &after);
    assert!(!gone.is_empty() && !new.is_empty(), "{r}");
    for p in gone.iter().chain(new.iter()) {
        assert_eq!(&p.host, wall, "only the wall's pieces: {p:?}");
    }
    let trades: std::collections::BTreeSet<&str> = new.iter().map(|p| p.trade.as_str()).collect();
    assert!(trades.contains("framing") && trades.contains("drywall"), "every trade of the wall: {trades:?}");

    // One level's wall faces of one trade: nothing on the other level, no ceiling.
    let before = after;
    let r = s.execute("bim.atoms.build", &json!({"trades": "drywall", "levels": ["2"], "surface": "wall faces"})).unwrap();
    let after = pieces(&s);
    let (gone, new) = changed(&before, &after);
    assert!(!gone.is_empty(), "{r}");
    for p in gone.iter().chain(new.iter()) {
        assert!(p.trade == "drywall" && p.level == "2" && walls.contains_key(&p.host), "level 2's wall board only: {p:?}");
    }
    assert_eq!(r["laid"].as_u64(), Some(new.len() as u64), "{r}");

    // A whole room by its element: its floor, base, wall faces and ceiling, and nothing else.
    let before = after;
    let rooms = built(&s, "room");
    let ceilings = built(&s, "ceiling");
    let room_el = before.values().find(|p| p.kind == "flooring" && p.room.contains("102") && p.level == "1").map(|p| p.host.clone()).unwrap();
    assert!(rooms.contains_key(&room_el), "the flooring is the room element's");
    let room_el = &room_el;
    let r = s.execute("bim.atoms.build", &json!({"rooms": [room_el], "trades": ["drywall", "finishes"]})).unwrap();
    let after = pieces(&s);
    let (gone, new) = changed(&before, &after);
    assert!(!gone.is_empty(), "{r}");
    for p in gone.iter().chain(new.iter()) {
        let ceiling_of_102 = ceilings.get(&p.host).is_some_and(|(_, room)| room.contains("102"));
        assert!(p.room.contains("102") || ceiling_of_102 || &p.host == room_el, "room 102's pieces only: {p:?}");
        assert!(p.level == "1", "{p:?}");
    }
    assert!(new.iter().any(|p| p.kind == "flooring"), "its floor: {r}");
}

#[test]
fn a_scope_that_matches_nothing_changes_nothing_and_bad_scopes_are_refused() {
    let mut s = building();
    let before = pieces(&s);
    let r = s.execute("bim.atoms.build", &json!({"rooms": ["999"]})).unwrap();
    assert_eq!(pieces(&s), before, "{r}");
    assert_eq!(r["removed"].as_u64(), Some(0), "{r}");
    assert_eq!(r["laid"].as_u64(), Some(0), "{r}");
    assert!(r["notes"].to_string().contains("999"), "says what it did not find: {r}");
    for p in [
        json!({"surface": "roofline"}),
        json!({"elements": ["not a handle"]}),
        json!({"elements": "zz"}),
        json!({"levels": 3}),
        json!({"rooms": [{"a": 1}]}),
    ] {
        assert!(s.execute("bim.atoms.build", &p).is_err(), "{p}");
    }
    assert_eq!(pieces(&s), before);
}
