//! Q6806 fix-ceiling-devices-not-on-finished-ceiling: one finished ceiling per ceiling, the
//! underside of its last board layer as the trades lay it. A rated gypsum ceiling (two layers of
//! 5/8" on 1/2" resilient channel) is stacked under the 12" joists of the floor over it, so its
//! finished face is not the room's nominal ceiling height. The ceiling element, the boards'
//! underside and the tops of the ceiling devices (a luminaire, a smoke detector) must agree, the
//! boxes' rings go through the boards with their face flush with it; and a later edit of the
//! boards or of the ceiling takes all of them along. A made-up two-storey building.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle};
use serde_json::{Value, json};

const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;
/// The rooms' nominal ceiling height, feet (8'-3").
const CEILING_FT: f64 = 8.25;
/// Board layers' depth (two layers of 5/8"), inches.
const BOARDS_IN: f64 = 1.25;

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

/// A 40' x 24' storey at `ox`: exterior walls, a partition at 20', two numbered rooms.
fn storey(s: &mut Session, ox: f64, n: u32) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + 480.0, 288.0]);
    rect(s, [ox + T, T], [ox + 480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(s, [ox + 240.0 + dx, T], [ox + 240.0 + dx, 288.0 - T]);
    }
    layer(s, "A-ROOM-NAME");
    text(s, [ox + 120.0, 200.0], &format!("{n}01"));
    text(s, [ox + 360.0, 200.0], &format!("{n}02"));
}

fn gyp(m: &str, t: f64) -> Value {
    json!({"material": m, "thickness_in": t, "category": "board"})
}

/// The building with a luminaire and a smoke detector in room 101's ceiling (clear of the walls:
/// they hang from the ceiling), on a circuit.
fn building() -> (Session, Value) {
    let mut s = Session::new();
    storey(&mut s, 0.0, 1);
    storey(&mut s, 2000.0, 2);
    let rc = json!({"material": "1/2\" resilient channel @ 16\" o.c.", "thickness_in": 0.5, "category": "furring", "spacing_in": 16.0});
    let types = vec![json!({"name": "FC-1", "description": "1 HR FLOOR/CEILING ASSEMBLY", "kind": "gypsum", "fire_rating": "1 HR",
        "layers": [gyp("5/8\" Type X gypsum board", 0.625), gyp("5/8\" Type X gypsum board", 0.625), rc]})];
    let device = |id: &str, kind: &str, at: [f64; 2]| {
        json!({"id": format!("device:1:{id}"), "kind": kind, "level": "1", "at_ft": at, "fields": {
            "symbol": {"value": id, "source": "plan"}, "sheet": {"value": "E-101", "source": "plan"},
            "circuit": {"value": "LP1-3", "source": "plan"}
        }})
    };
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
            {"name": "OFFICE", "number": "101", "level": "1", "ceiling_ft": CEILING_FT},
            {"name": "OFFICE", "number": "102", "level": "1", "ceiling_ft": CEILING_FT},
            {"name": "OFFICE", "number": "201", "level": "2", "ceiling_ft": CEILING_FT},
            {"name": "OFFICE", "number": "202", "level": "2", "ceiling_ft": CEILING_FT}
        ],
        "floor_framing": [{"level": "2", "member": "joist", "spacing_in": 16.0, "depth_in": 12.0, "spacing_status": "read", "depth_status": "read",
                           "source": "S-2: 12\" JOISTS @ 16\" OC TYP."}],
        "tags": [device("A1", "luminaire", [10.0, 10.0]), device("SD", "smoke_detector", [6.0, 6.0])],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    // The trades laid out again on the stacked building (the floor framing over each storey).
    let b = s.execute("bim.atoms.build", &json!({})).unwrap();
    (s, b)
}

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn get(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn bx(e: &Entity) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    if let EntityKind::Mesh(m) = &e.kind {
        for v in &m.vertices {
            for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                lo[i] = lo[i].min(c);
                hi[i] = hi[i].max(c);
            }
        }
    }
    (lo, hi)
}

fn inside(p: [f64; 2], b: &([f64; 3], [f64; 3])) -> bool {
    p[0] > b.0[0] && p[0] < b.1[0] && p[1] > b.0[1] && p[1] < b.1[1]
}

/// Room 101's ceiling board sheets (all layers).
fn sheets(d: &Drawing) -> Vec<Handle> {
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:sheet"))
        .filter(|e| {
            let p = ps(e);
            get(&p, "face") == "ceiling" && get(&p, "room").contains("101")
        })
        .map(|e| e.handle)
        .collect()
}

/// The finished face: the lowest underside of room 101's board sheets.
fn board_face(d: &Drawing) -> f64 {
    sheets(d).iter().filter_map(|h| d.model.get(*h)).map(|e| bx(e).0[2]).fold(f64::INFINITY, f64::min)
}

/// The built ceiling over plan point `p` on level 1 (not a grid or soffit).
fn ceiling_at(d: &Drawing, p: [f64; 2]) -> Handle {
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("ceiling") && bx(e).0[2] < 120.0)
        .find(|e| inside(p, &bx(e)))
        .map(|e| e.handle)
        .expect("a ceiling over it")
}

/// The ceiling devices of level 1 (the luminaire and the detector).
fn devices(d: &Drawing) -> Vec<Handle> {
    d.model.iter().filter(|e| made_as(e).as_deref() == Some("device")).map(|e| e.handle).collect()
}

/// A device's box and its rings (a device wired in its own housing has none).
fn box_and_rings(d: &Drawing, dev: Handle) -> Option<(Handle, Vec<Handle>)> {
    let p = ps(d.model.get(dev).unwrap());
    let b = Handle::parse_hex(get(&p, "box").trim())?;
    let bp = ps(d.model.get(b).unwrap());
    let rings = get(&bp, "connects")
        .split([',', ' '])
        .filter_map(|t| Handle::parse_hex(t.trim()))
        .filter(|h| d.model.get(*h).is_some_and(|e| get(&ps(e), "atom") == "ring"))
        .collect();
    Some((b, rings))
}

/// Every check of the rule at finished face `face`: the ceiling, each device's top (< 0.1"), its
/// ring's face (within 1/8") and the box on the boards.
fn agree(d: &Drawing, face: f64, why: &str) {
    let c = ceiling_at(d, [120.0, 120.0]);
    let cz = bx(d.model.get(c).unwrap()).0[2];
    assert!((cz - face).abs() < 1.0 / 64.0, "{why}: the ceiling element at {cz}, its boards' face at {face}");
    let devs = devices(d);
    assert_eq!(devs.len(), 2, "{why}");
    let boxed = devs.iter().filter(|h| box_and_rings(d, **h).is_some()).count();
    assert!(boxed >= 1, "{why}: the luminaire's outlet box");
    for h in devs {
        let e = d.model.get(h).unwrap();
        let top = bx(e).1[2];
        assert!((top - face).abs() < 0.1, "{why}: device {} top at {top}, the boards' face at {face}", get(&ps(e), "kind"));
        let Some((b, rings)) = box_and_rings(d, h) else { continue };
        assert_eq!(rings.len(), 1, "{why}: a ring on the ceiling box");
        let r = bx(d.model.get(rings[0]).unwrap());
        assert!((r.0[2] - face).abs() <= 0.125, "{why}: the ring's face at {} (the boards' face {face})", r.0[2]);
        assert!((r.1[2] - (face + BOARDS_IN)).abs() <= 0.125, "{why}: the ring through the boards: top {} vs {}", r.1[2], face + BOARDS_IN);
        let bb = bx(d.model.get(b).unwrap());
        assert!((bb.0[2] - (face + BOARDS_IN)).abs() <= 0.125, "{why}: the box on the boards: {} vs {}", bb.0[2], face + BOARDS_IN);
        assert!(bb.1[2] - bb.0[2] < 3.0, "{why}: the box's depth is up: {bb:?}");
    }
}

#[test]
fn ceiling_devices_and_boxes_sit_on_the_finished_face_of_the_boards() {
    let (s, b) = building();
    let d = s.doc().unwrap();
    assert!(!sheets(d).is_empty(), "boards laid: {}", b["ceiling_finish"]);
    let face = board_face(d);
    // The boards are stacked under the joists, not at the room's 8'-3".
    assert!((face - CEILING_FT * 12.0).abs() > 0.25, "the stack differs from the nominal height: {face}");
    agree(d, face, "after the build");
    // The ceiling keeps its design height beside the finished one, with the rule; its boards' depth.
    let c = ps(d.model.get(ceiling_at(d, [120.0, 120.0])).unwrap());
    assert!((get(&c, "design:height").parse::<f64>().unwrap() - CEILING_FT).abs() < 1e-6, "{c:?}");
    assert!((get(&c, "height").parse::<f64>().unwrap() - face / 12.0).abs() < 1e-3, "{c:?}");
    assert!(c.get("height").and_then(|p| p.source.doc.clone()).is_some_and(|t| t.contains("Q6806")), "{c:?}");
    assert!((get(&c, "boards_in").parse::<f64>().unwrap() - BOARDS_IN).abs() < 1e-6, "{c:?}");
    // Each device keeps the height it was built at beside the finished one.
    for h in devices(d) {
        let p = ps(d.model.get(h).unwrap());
        assert!(p.get("design:mount_height").is_some(), "{p:?}");
        assert!(p.get("mount_height").and_then(|m| m.source.doc.clone()).is_some_and(|t| t.contains("flush")), "{p:?}");
    }
    let r = &b["ceiling_finish"];
    assert!(r["devicesFlush"].as_u64().unwrap_or(0) >= 2 && r["boxesFollowed"].as_u64().unwrap_or(0) >= 1, "{r}");
}

#[test]
fn laying_the_pieces_again_keeps_them_on_the_finished_face() {
    let (mut s, _) = building();
    let face = board_face(s.doc().unwrap());
    s.execute("bim.atoms.build", &json!({})).unwrap();
    let d = s.doc().unwrap();
    assert!((board_face(d) - face).abs() < 1.0 / 64.0);
    agree(d, face, "after bim.atoms.build again");
}

#[test]
fn the_boards_moved_by_hand_take_the_ceiling_its_devices_and_their_boxes() {
    let (mut s, _) = building();
    let face = board_face(s.doc().unwrap());
    let hs: Vec<String> = sheets(s.doc().unwrap()).iter().map(|h| h.hex()).collect();
    s.execute("3dmove", &json!({"handles": hs, "delta": [0.0, 0.0, 0.5]})).expect("3dmove");
    let d = s.doc().unwrap();
    assert!((board_face(d) - (face + 0.5)).abs() < 1e-6);
    agree(d, face + 0.5, "the boards moved up 1/2\"");
    let c = ps(d.model.get(ceiling_at(d, [120.0, 120.0])).unwrap());
    assert!((get(&c, "height").parse::<f64>().unwrap() - (face + 0.5) / 12.0).abs() < 1e-3, "{c:?}");
    // Undone: all of it back.
    s.execute("undo", &json!({})).expect("undo");
    agree(s.doc().unwrap(), face, "undone");
}

#[test]
fn the_ceiling_moved_by_hand_takes_its_boards_and_devices() {
    let (mut s, _) = building();
    let face = board_face(s.doc().unwrap());
    let c = ceiling_at(s.doc().unwrap(), [120.0, 120.0]);
    s.execute("3dmove", &json!({"handles": [c.hex()], "delta": [0.0, 0.0, -2.0]})).expect("3dmove");
    let d = s.doc().unwrap();
    assert!((board_face(d) - (face - 2.0)).abs() < 1e-6, "the boards went with it");
    agree(d, face - 2.0, "the ceiling moved down 2\"");
}

/// Q6852 fix-ceiling-move-reseated-on-stale-boards: every piece laid on room 101's ceiling is left
/// `stale` inches off it (an earlier lay, set straight into the drawing so no edit follow-up sees
/// it), then the ceiling is moved by `dz`. The ceiling keeps the height it was moved to, its pieces
/// are laid again at its face (not their old offset carried along), its devices flush with it, and
/// the stale offset is reported.
fn moved_over_stale_boards(stale: f64, dz: f64) {
    let (mut s, _) = building();
    let c = ceiling_at(s.doc().unwrap(), [120.0, 120.0]);
    let face = board_face(s.doc().unwrap());
    let cz0 = bx(s.doc().unwrap().model.get(c).unwrap()).0[2];
    assert!((cz0 - face).abs() < 1.0 / 64.0, "built: the ceiling on its boards' face");
    let hex = c.hex();
    let d = s.doc_mut().unwrap();
    let laid: Vec<Handle> =
        d.model.iter().filter(|e| made_as(e).as_deref() == Some("atom") && get(&ps(e), "host").trim() == hex).map(|e| e.handle).collect();
    assert!(!laid.is_empty(), "pieces laid on the ceiling");
    for h in &laid {
        d.modify_entity(*h, |e| {
            if let EntityKind::Mesh(m) = &mut e.kind {
                for v in &mut m.vertices {
                    v.z += stale;
                }
            }
        })
        .unwrap();
    }
    assert!((board_face(s.doc().unwrap()) - (face + stale)).abs() < 1e-6, "the boards left {stale}\" off the ceiling");
    s.log.clear();
    s.execute("3dmove", &json!({"handles": [hex], "delta": [0.0, 0.0, dz]})).expect("3dmove");
    let d = s.doc().unwrap();
    let cz = bx(d.model.get(c).unwrap()).0[2];
    assert!((cz - (cz0 + dz)).abs() < 1e-6, "the ceiling keeps the height it was moved to: {cz} (asked {}), its boards were {stale}\" off", cz0 + dz);
    assert!((board_face(d) - (cz0 + dz)).abs() < 1.0 / 64.0, "its boards laid again at its face: {} vs {}", board_face(d), cz0 + dz);
    agree(d, cz0 + dz, &format!("the ceiling moved {dz}\" over boards {stale}\" off it"));
    let log = s.log.join("\n");
    assert!(log.contains("off their ceiling before the edit"), "the stale pieces are reported: {log}");
}

#[test]
fn the_ceiling_moved_by_hand_keeps_its_height_over_stale_boards() {
    // Boards 20" under the ceiling, the ceiling moved down 10": it ends 10" down, not 30".
    moved_over_stale_boards(-20.0, -10.0);
}

#[test]
fn the_ceiling_moved_up_keeps_its_height_over_boards_a_little_off() {
    // Boards 0.6" under it, the ceiling moved up 1.5" (still under the floor framing over it):
    // it ends 1.5" up, not 0.9".
    moved_over_stale_boards(-0.6, 1.5);
}

/// The suspended ceiling's height (inches): well under the rated membrane on the joists.
const SUSPENDED_IN: f64 = 95.0;

/// Q6862 fix-board-move-drags-ceiling: room 101's ceiling suspended at 95" under the rated
/// membrane (two layers stacked under the joists, as built), with its own board hung `gap` inches
/// under it (0: on it), numbered layer 1 the way a board hung by hand is (so the membrane's layer
/// 2 is the highest number). Set straight into the drawing so no edit follow-up sees it. The
/// ceiling, its membrane sheets and its suspended boards.
fn suspended_under_membrane(gap: f64) -> (Session, Handle, Vec<Handle>, Vec<Handle>) {
    let (mut s, _) = building();
    let c = ceiling_at(s.doc().unwrap(), [120.0, 120.0]);
    let membrane = sheets(s.doc().unwrap());
    let face = board_face(s.doc().unwrap());
    let d = s.doc_mut().unwrap();
    let cz = bx(d.model.get(c).unwrap()).0[2];
    d.modify_entity(c, |e| {
        if let EntityKind::Mesh(m) = &mut e.kind {
            for v in &mut m.vertices {
                v.z += SUSPENDED_IN - cz;
            }
        }
    })
    .unwrap();
    // Its board: a copy of each membrane sheet of the last layer, each plate a little smaller (so
    // the membrane's layer 1 weighs most, as where a ceiling's own boards are fewer than the
    // membrane's sheets), hung at the ceiling.
    let last: Vec<Entity> = membrane.iter().map(|h| Entity::clone(d.model.get(*h).unwrap())).filter(|e| get(&ps(e), "layer") == "2").collect();
    assert!(!last.is_empty(), "the membrane's last layer");
    let mut boards = Vec::new();
    for mut e in last {
        let mut p = ps(&e);
        p.set("layer", props::Prop::new("1", props::Source::computed()));
        e.common.xdata = props::write(&e.common.xdata, &p).into();
        if let EntityKind::Mesh(m) = &mut e.kind {
            shrink_plates(m, 0.9);
            for v in &mut m.vertices {
                v.z += SUSPENDED_IN - gap - face;
            }
        }
        boards.push(d.add(&cadaddy_engine::doc::Space::Model, e.common.clone(), e.kind.clone()).unwrap());
    }
    (s, c, membrane, boards)
}

/// Each plate of a sheet mesh (the vertices its faces join) scaled by `f` in plan about its centre.
fn shrink_plates(m: &mut cadaddy_engine::doc::Mesh, f: f64) {
    let n = m.vertices.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            i = p[i];
        }
        i
    }
    for face in &m.faces {
        let vs: Vec<usize> = face.v.iter().map(|v| *v as usize).collect();
        for w in vs.windows(2) {
            let (a, b) = (root(&mut parent, w[0]), root(&mut parent, w[1]));
            parent[b] = a;
        }
    }
    let mut ext: std::collections::HashMap<usize, [f64; 4]> = std::collections::HashMap::new();
    for i in 0..n {
        let r = root(&mut parent, i);
        let v = m.vertices[i];
        let x = ext.entry(r).or_insert([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY]);
        *x = [x[0].min(v.x), x[1].min(v.y), x[2].max(v.x), x[3].max(v.y)];
    }
    for i in 0..n {
        let x = ext[&root(&mut parent, i)];
        let (cx, cy) = ((x[0] + x[2]) / 2.0, (x[1] + x[3]) / 2.0);
        let v = &mut m.vertices[i];
        v.x = cx + (v.x - cx) * f;
        v.y = cy + (v.y - cy) * f;
    }
}

fn ceiling_z(s: &Session, c: Handle) -> f64 {
    bx(s.doc().unwrap().model.get(c).unwrap()).0[2]
}

fn move_z(s: &mut Session, hs: &[Handle], dz: f64) {
    let hs: Vec<String> = hs.iter().map(|h| h.hex()).collect();
    s.execute("3dmove", &json!({"handles": hs, "delta": [0.0, 0.0, dz]})).expect("3dmove");
}

#[test]
fn moving_the_rated_membrane_leaves_the_suspended_ceiling_under_it() {
    let (mut s, c, membrane, _) = suspended_under_membrane(0.0);
    assert!((ceiling_z(&s, c) - SUSPENDED_IN).abs() < 1e-6);
    // The membrane down 2" and back up: the ceiling under it never moves.
    move_z(&mut s, &membrane, -2.0);
    assert!((ceiling_z(&s, c) - SUSPENDED_IN).abs() < 1.0 / 64.0, "membrane down 2\": the ceiling at {}", ceiling_z(&s, c));
    move_z(&mut s, &membrane, 2.0);
    assert!((ceiling_z(&s, c) - SUSPENDED_IN).abs() < 1.0 / 64.0, "membrane back up: the ceiling at {}", ceiling_z(&s, c));
}

#[test]
fn a_board_moved_onto_its_ceiling_leaves_the_ceiling_where_it_is() {
    // The ceiling's own board hung 2" under it, raised onto it (the membrane with it, onto the
    // joists from 2" under them): the gap is closed, the ceiling stays at 95".
    let (mut s, c, membrane, boards) = suspended_under_membrane(2.0);
    move_z(&mut s, &membrane, -2.0);
    let both: Vec<Handle> = membrane.iter().chain(boards.iter()).copied().collect();
    s.log.clear();
    move_z(&mut s, &both, 2.0);
    assert!((ceiling_z(&s, c) - SUSPENDED_IN).abs() < 1.0 / 64.0, "boards closed onto it: the ceiling at {}", ceiling_z(&s, c));
    let log = s.log.join("\n");
    assert!(log.contains("left where"), "the boards not followed are said: {log}");
    // Its board alone, closing the gap: the same.
    let (mut s, c, _, boards) = suspended_under_membrane(2.0);
    move_z(&mut s, &boards, 2.0);
    assert!((ceiling_z(&s, c) - SUSPENDED_IN).abs() < 1.0 / 64.0, "board closed onto it: the ceiling at {}", ceiling_z(&s, c));
}

#[test]
fn the_suspended_ceilings_own_board_moved_away_takes_it_along() {
    // The person moves the ceiling by its board: down 1", the ceiling with it (not up onto the
    // membrane, whose layer number is the higher).
    let (mut s, c, _, boards) = suspended_under_membrane(0.0);
    move_z(&mut s, &boards, -1.0);
    assert!((ceiling_z(&s, c) - (SUSPENDED_IN - 1.0)).abs() < 1.0 / 64.0, "the ceiling at {}", ceiling_z(&s, c));
    let p = ps(s.doc().unwrap().model.get(c).unwrap());
    assert!((get(&p, "boards_in").parse::<f64>().unwrap() - 0.625).abs() < 1e-6, "its own board's depth, not up to the membrane: {p:?}");
    for h in devices(s.doc().unwrap()) {
        let top = bx(s.doc().unwrap().model.get(h).unwrap()).1[2];
        assert!((top - (SUSPENDED_IN - 1.0)).abs() < 0.1, "device top at {top}");
    }
}
