//! Q6794 fix-host-links-not-maintained: a wall device's host link, face and position are kept
//! up as the model is edited. A wall moved or thickened onto new faces takes the devices on that
//! face along (same offset to the face); a device moved by hand takes the wall it now stands in
//! as its host and that wall's face toward it as its face, or is flagged unhosted; no device keeps
//! a link to an erased wall.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle};
use serde_json::json;

use crate::mepatoms::room_with;

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn text(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn extent(e: &Entity) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    if let EntityKind::Mesh(m) = &e.kind {
        for v in &m.vertices {
            for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                lo[k] = lo[k].min(c);
                hi[k] = hi[k].max(c);
            }
        }
    }
    (lo, hi)
}

fn centre(e: &Entity) -> [f64; 3] {
    let (lo, hi) = extent(e);
    [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0]
}

fn devices(d: &Drawing) -> Vec<Handle> {
    let mut v: Vec<(f64, Handle)> = d.model.iter().filter(|e| made_as(e).as_deref() == Some("device")).map(|e| (centre(e)[0], e.handle)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|x| x.1).collect()
}

fn get(d: &Drawing, h: Handle) -> &Entity {
    d.model.get(h).expect("element")
}

fn host(d: &Drawing, h: Handle) -> Option<Handle> {
    Handle::parse_hex(text(&ps(get(d, h)), "host_wall").trim())
}

fn normal(d: &Drawing, h: Handle) -> Option<[f64; 2]> {
    let t = text(&ps(get(d, h)), "face_normal");
    let (x, y) = t.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

/// The wall whose body holds plan point `p` (inches).
fn wall_at(d: &Drawing, p: [f64; 2]) -> Handle {
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("wall"))
        .find(|e| {
            let (lo, hi) = extent(e);
            p[0] > lo[0] && p[0] < hi[0] && p[1] > lo[1] && p[1] < hi[1]
        })
        .map(|e| e.handle)
        .expect("a wall there")
}

/// The boxes holding device `h` and how far its centre stands from the nearest one (inches).
fn box_gap(d: &Drawing, h: Handle) -> f64 {
    d.model
        .iter()
        .filter(|e| text(&ps(e), "atom") == "box")
        .filter(|b| {
            let p = ps(b);
            let list = text(&p, "devices");
            let list = if list.trim().is_empty() { text(&p, "box_of") } else { list };
            list.split([',', ' ']).filter_map(|t| Handle::parse_hex(t.trim())).any(|x| x == h)
        })
        .map(|b| {
            let (c, (lo, hi)) = (centre(get(d, h)), extent(b));
            (0..3).map(|k| (lo[k] - c[k]).max(c[k] - hi[k]).max(0.0).powi(2)).sum::<f64>().sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Two receptacles on the room face of the south wall (its faces at y 0 and 6 in).
fn two_on_south_wall() -> (Session, Vec<Handle>, Handle) {
    let s = room_with(&[("receptacle", 5.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0)]);
    let d = s.doc().expect("doc");
    let devs = devices(d);
    assert_eq!(devs.len(), 2);
    let south = wall_at(d, [60.0, 3.0]);
    for h in &devs {
        assert_eq!(host(d, *h), Some(south), "built in the south wall");
        assert!((extent(get(d, *h)).1[1] - 6.0).abs() <= 0.25, "front on the face: {:?}", extent(get(d, *h)));
        let n = normal(d, *h).expect("face_normal");
        assert!(n[1] > 0.99, "faces the room: {n:?}");
    }
    (s, devs, south)
}

#[test]
fn a_wall_thickened_toward_its_face_takes_its_devices_along() {
    let (mut s, devs, south) = two_on_south_wall();
    let gaps: Vec<f64> = devs.iter().map(|h| box_gap(s.doc().expect("doc"), *h)).collect();
    // 1.5 in thicker toward the room: the face moves from y 6 in to 7.5 in.
    s.execute("3dscale", &json!({"handles": [south.hex()], "base": [0.0, 0.0, 0.0], "factor": 1.25, "axis": "y"})).expect("3dscale");
    let d = s.doc().expect("doc");
    let face = extent(get(d, south)).1[1];
    assert!((face - 7.5).abs() < 1e-6, "the wall's face moved: {face}");
    for (h, gap) in devs.iter().zip(gaps) {
        let (lo, hi) = extent(get(d, *h));
        assert!((hi[1] - face).abs() <= 0.25, "device {} front {:.2} in, the face {face:.2} in (before: in the wall)", h.hex(), hi[1]);
        assert!(lo[1] > 0.0, "still in the wall");
        assert_eq!(host(d, *h), Some(south), "host kept");
        assert!(normal(d, *h).is_some_and(|n| n[1] > 0.99), "face kept");
        assert!(box_gap(d, *h) <= gap + 1.0, "its box followed it: {:.2} in", box_gap(d, *h));
        let placement = text(&ps(get(d, *h)), "placement");
        assert!(placement.contains("its wall's face"), "says why it moved: {placement}");
        assert!(ps(get(d, *h)).get("design:location").is_some(), "keeps where it was built");
    }
    // Undone: the wall and its devices are back as built, the links with them.
    s.execute("undo", &json!({})).expect("undo");
    let d = s.doc().expect("doc");
    for h in &devs {
        assert!((extent(get(d, *h)).1[1] - 6.0).abs() <= 0.25, "back on the built face");
        assert_eq!(host(d, *h), Some(south));
        assert!(normal(d, *h).is_some_and(|n| n[1] > 0.99));
    }
}

#[test]
fn a_wall_moved_by_hand_takes_its_devices_along_and_keeps_them_after_a_rebuild() {
    let (mut s, devs, south) = two_on_south_wall();
    s.execute("3dmove", &json!({"handles": [south.hex()], "delta": [0.0, 3.0, 0.0]})).expect("3dmove");
    let check = |s: &Session, why: &str| {
        let d = s.doc().expect("doc");
        let south = wall_at(d, [60.0, 6.0]);
        let face = extent(get(d, south)).1[1];
        assert!((face - 9.0).abs() < 1e-6, "{why}: the wall stands moved: {face}");
        for h in devices(d) {
            let hi = extent(get(d, h)).1[1];
            assert!((hi - face).abs() <= 0.25, "{why}: device {} front {hi:.2} in, its face {face:.2} in", h.hex());
            assert_eq!(host(d, h), Some(south), "{why}: hosted in the moved wall");
        }
    };
    check(&s, "after the move");
    assert_eq!(devices(s.doc().expect("doc")), devs);
    // A real rebuild (not the model kept): every element made again, the wall's move put back
    // by its override, the devices built on the wall's old face following it there.
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let d = s.doc().expect("doc");
    assert!(devices(d).iter().all(|h| !devs.contains(h)), "the devices were built again");
    for h in devices(d) {
        let placement = text(&ps(get(d, h)), "placement");
        assert!(placement.contains("its wall's face"), "followed the wall after the rebuild: {placement}");
    }
    check(&s, "after a rebuild");
}

#[test]
fn a_device_moved_onto_another_wall_takes_that_wall_and_face() {
    let (mut s, devs, south) = two_on_south_wall();
    let dev = devs[1];
    // From the south wall's face to the east wall's (x 19.5 ft), turned a quarter.
    let c = centre(get(s.doc().expect("doc"), dev));
    s.execute("3drotate", &json!({"handles": [dev.hex()], "base": [c[0], c[1], c[2]], "axis": "z", "angle": 90.0})).expect("rotate");
    let c2 = centre(get(s.doc().expect("doc"), dev));
    s.execute("3dmove", &json!({"handles": [dev.hex()], "delta": [234.0 + 1.0 - c2[0], 60.0 - c2[1], 0.0]})).expect("3dmove");
    let d = s.doc().expect("doc");
    let east = wall_at(d, [237.0, 60.0]);
    assert_ne!(east, south);
    assert_eq!(host(d, dev), Some(east), "its host is the wall it stands in now");
    let n = normal(d, dev).expect("face_normal");
    assert!(n[0] < -0.99, "faces the room past the east wall's inner face: {n:?}");
    // The other device is untouched.
    assert_eq!(host(d, devs[0]), Some(south));
}

#[test]
fn a_device_moved_into_the_room_is_flagged_unhosted() {
    let (mut s, devs, _) = two_on_south_wall();
    s.execute("3dmove", &json!({"handles": [devs[0].hex()], "delta": [0.0, 48.0, 0.0]})).expect("3dmove");
    let d = s.doc().expect("doc");
    let p = ps(get(d, devs[0]));
    assert!(p.get("host_wall").is_none(), "no host: it stands in no wall ({})", text(&p, "host_wall"));
    assert!(p.get("face_normal").is_none(), "no face");
    assert!(text(&p, "placement").starts_with("review"), "{}", text(&p, "placement"));
}

#[test]
fn no_device_keeps_a_link_to_an_erased_wall() {
    let (mut s, devs, south) = two_on_south_wall();
    s.execute("erase", &json!({"handles": [south.hex()]})).expect("erase");
    let d = s.doc().expect("doc");
    assert!(d.model.get(south).is_none());
    for h in devs {
        assert_ne!(host(d, h), Some(south), "device {} still names the erased wall", h.hex());
        assert!(text(&ps(get(d, h)), "placement").starts_with("review"));
    }
}

/// Q6957: a wall device moved (or copied) off its wall a short way into the room, as a shop
/// drawing's glyph centre is a few inches off the wall line, never stands in the room's air: it is
/// set back with its back on the nearest face it sees (its front flush with the face, at its
/// height, where along the wall it was put) and marked unsure with how far it went. A copy takes
/// the wall it stands in, never its original's host.
#[test]
fn a_wall_device_moved_or_copied_a_little_off_its_wall_is_set_back_on_the_face() {
    let (mut s, devs, south) = two_on_south_wall();
    let before = centre(get(s.doc().expect("doc"), devs[0]));
    s.execute("3dmove", &json!({"handles": [devs[0].hex()], "delta": [3.0, 20.0, 0.0]})).expect("3dmove");
    let d = s.doc().expect("doc");
    let (lo, hi) = extent(get(d, devs[0]));
    assert!((hi[1] - 6.0).abs() <= 0.01 && lo[1] < 6.0, "its front on the face, its back in the wall: {lo:?} {hi:?}");
    let c = centre(get(d, devs[0]));
    assert!((c[0] - before[0] - 3.0).abs() < 1e-6 && (c[2] - before[2]).abs() < 1e-6, "where along the wall it was put, at its height: {c:?}");
    assert_eq!(host(d, devs[0]), Some(south));
    assert!(normal(d, devs[0]).is_some_and(|n| n[1] > 0.99), "faces the room");
    let p = ps(get(d, devs[0]));
    assert!(text(&p, "placement").starts_with("review: a wall device moved off its wall"), "{}", text(&p, "placement"));
    assert!(text(&p, "position_unsure").contains("20\""), "{}", text(&p, "position_unsure"));

    // Moved 4 ft out into the room it stands in no wall (review); moved back to within 3 ft of the
    // face it is set back on it.
    s.execute("3dmove", &json!({"handles": [devs[0].hex()], "delta": [0.0, 48.0, 0.0]})).expect("out");
    assert!(host(s.doc().expect("doc"), devs[0]).is_none());
    s.execute("3dmove", &json!({"handles": [devs[0].hex()], "delta": [0.0, -30.0, 0.0]})).expect("back");
    let d = s.doc().expect("doc");
    assert_eq!(host(d, devs[0]), Some(south), "set back on the face it was left near");
    assert!((extent(get(d, devs[0])).1[1] - 6.0).abs() <= 0.01);

    // A copy put 15" out from the east wall's room face (x 234 in) takes that wall and face.
    let src = devs[1];
    let c = centre(get(s.doc().expect("doc"), src));
    s.execute("3drotate", &json!({"handles": [src.hex()], "base": [c[0], c[1], c[2]], "axis": "z", "angle": 90.0})).expect("rotate");
    let c = centre(get(s.doc().expect("doc"), src));
    let r = s.execute("copy", &json!({"handles": [src.hex()], "delta": [234.0 - 15.0 - 1.0 - c[0], 60.0 - c[1]]})).expect("copy");
    let d = s.doc().expect("doc");
    let copy = devices(d).into_iter().find(|h| !devs.contains(h)).unwrap_or_else(|| panic!("a copy: {r}"));
    let east = wall_at(d, [237.0, 60.0]);
    assert_eq!(host(d, copy), Some(east), "the wall it stands by, not its original's");
    let (lo, _) = extent(get(d, copy));
    assert!((lo[0] - 234.0).abs() <= 0.01, "its front on the east wall's face: {lo:?}");
    assert!(normal(d, copy).is_some_and(|n| n[0] < -0.99));
    assert_eq!(host(d, src), Some(south), "the original keeps its own");
}

/// Where a device stands, for the failure messages.
fn said(d: &Drawing, h: Handle) -> String {
    let p = ps(get(d, h));
    format!("host {:?} normal {:?} extent {:?} placement {:?}", host(d, h).map(|w| w.hex()), normal(d, h), extent(get(d, h)), text(&p, "placement"))
}

/// Q6976: the set-back rule (Q6957) is for wall devices standing in a room's air. A switch flush
/// on its wall's face, a pier added a foot along the wall from it, then nudged by hand (its back
/// still on its face) and rebuilt, stays on its own wall: never moved onto the pier's face,
/// turned or re-hosted, its ring with it.
#[test]
fn a_device_flush_on_its_wall_is_never_set_back_onto_a_pier_beside_it() {
    let mut s = room_with(&[("switch", 5.0, 0.8, 48.0)]);
    let d = s.doc().expect("doc");
    let dev = devices(d)[0];
    let south = wall_at(d, [60.0, 3.0]);
    assert_eq!(host(d, dev), Some(south), "{}", said(d, dev));
    let c0 = centre(get(d, dev));
    // A 6 in pier square off the south wall's room face, its near face 12 in along the wall from the switch.
    let x = c0[0] + 12.0 + 3.0;
    s.execute("element.add", &json!({"family": "wall", "level": "L1", "start": [x, 6.0], "end": [x, 30.0], "unit": "in", "size_in": [6.0]}))
        .expect("pier");
    // Nudged by hand along the wall, a hair proud of the face.
    s.execute("3dmove", &json!({"handles": [dev.hex()], "delta": [0.5, 0.07, 0.0]})).expect("nudge");
    let check = |s: &Session, why: &str| {
        let d = s.doc().expect("doc");
        let dev = devices(d).into_iter().next().expect("the switch");
        let south = wall_at(d, [60.0, 3.0]);
        let c = centre(get(d, dev));
        assert_eq!(host(d, dev), Some(south), "{why}: still on its own wall: {}", said(d, dev));
        assert!(normal(d, dev).is_some_and(|n| n[1] > 0.99), "{why}: still facing the room: {}", said(d, dev));
        assert!((c[0] - c0[0] - 0.5).abs() < 0.01, "{why}: where it was put along the wall: {}", said(d, dev));
        assert!(!text(&ps(get(d, dev)), "placement").contains("moved off its wall"), "{why}: {}", said(d, dev));
        assert!(box_gap(d, dev) <= 1.0, "{why}: its box with it: {:.2} in", box_gap(d, dev));
    };
    check(&s, "after the nudge");
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    check(&s, "after a rebuild");
}

/// Q6976, the case the set-back met: a wall built once for two storeys (filed under the lower
/// one, as a shaft or a two-storey wall is) with a switch of the upper storey flush on its face,
/// and a pier of the upper storey a foot along the wall from it. Nudged by hand along the wall,
/// a hair proud of its face, the switch stays on that wall: never set back onto the pier's face,
/// turned or re-hosted.
#[test]
fn a_device_flush_on_a_wall_of_another_storey_is_never_set_back_onto_a_pier() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "L2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}
        ],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    // Its faces at y 0 and 6 in, from the floor of L1 to the top of L2.
    let w = s
        .execute(
            "element.add",
            &json!({"family": "wall", "level": "L1", "start": [0, 3], "end": [240, 3], "unit": "in", "type": "Partition", "size_in": [6, 240]}),
        )
        .expect("wall");
    let wall = Handle::parse_hex(w["element"]["handle"].as_str().unwrap_or_default()).expect("wall handle");
    let sw = s
        .execute(
            "element.add",
            &json!({"family": "switch", "level": "L2", "at": [60, 7], "unit": "in", "bottom_in": 46,
            "properties": {"host_wall": wall.hex(), "face_normal": "0.000,1.000", "mounting": "wall"}}),
        )
        .expect("switch");
    let dev = Handle::parse_hex(sw["element"]["handle"].as_str().unwrap_or_default()).expect("switch handle");
    let c0 = centre(get(s.doc().expect("doc"), dev));
    let x = c0[0] + 12.0 + 3.0;
    s.execute("element.add", &json!({"family": "wall", "level": "L2", "start": [x, 6.0], "end": [x, 30.0], "unit": "in", "type": "Partition"}))
        .expect("pier");
    s.execute("3dmove", &json!({"handles": [dev.hex()], "delta": [0.5, 0.07, 0.0]})).expect("nudge");
    let d = s.doc().expect("doc");
    let c = centre(get(d, dev));
    assert!((c[0] - c0[0] - 0.5).abs() < 0.01 && (c[1] - c0[1] - 0.07).abs() < 0.01, "where it was put: {}", said(d, dev));
    assert!(!text(&ps(get(d, dev)), "placement").contains("moved off its wall"), "{}", said(d, dev));
    assert!(normal(d, dev).is_none_or(|n| n[1] > 0.99), "not turned: {}", said(d, dev));
    assert!(host(d, dev).is_none_or(|h| h == wall), "not re-hosted to the pier: {}", said(d, dev));
}

/// Q6976: a device moved a foot along its wall and off it by hand (set back on the face), then
/// rebuilt (its move put back by its override, set back again), has its box and ring with it, as
/// after a command: the build lays the boxes where the devices were built.
#[test]
fn a_device_set_back_again_after_a_rebuild_keeps_its_box() {
    let (mut s, devs, south) = two_on_south_wall();
    s.execute("3dmove", &json!({"handles": [devs[0].hex()], "delta": [12.0, 20.0, 0.0]})).expect("3dmove");
    let d = s.doc().expect("doc");
    assert_eq!(host(d, devs[0]), Some(south), "{}", said(d, devs[0]));
    assert!(box_gap(d, devs[0]) <= 1.0, "after the move its box is with it: {:.2} in", box_gap(d, devs[0]));
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    let d = s.doc().expect("doc");
    let south = wall_at(d, [60.0, 3.0]);
    for h in devices(d) {
        assert_eq!(host(d, h), Some(south), "{}", said(d, h));
        assert!((extent(get(d, h)).1[1] - 6.0).abs() <= 0.01, "on the face: {}", said(d, h));
        assert!(box_gap(d, h) <= 1.0, "its box with it after the rebuild: {:.2} in ({})", box_gap(d, h), said(d, h));
    }
}

/// Q6976: a device whose body is deeper than half its wall (a deep back box in a thin furring
/// wall: its middle stands past the wall's centreline), flush on its stored face and nudged up
/// by hand, keeps that face: it is never turned to the wall's other face.
#[test]
fn a_deep_device_flush_on_a_thin_wall_keeps_its_face_when_nudged() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "wall_types": [{"name": "Furring", "thickness_in": 2.5}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    // Its faces at y 0 and 2.5 in; the device 3.5 in deep, its front on the y 2.5 in face.
    let w = s
        .execute("element.add", &json!({"family": "wall", "level": "L1", "start": [0, 1.25], "end": [120, 1.25], "unit": "in", "type": "Furring"}))
        .expect("wall");
    let wall = Handle::parse_hex(w["element"]["handle"].as_str().unwrap_or_default()).expect("wall handle");
    let dev = s
        .execute(
            "element.add",
            &json!({"family": "device", "kind": "fire alarm device", "level": "L1", "at": [60, 0.75], "unit": "in", "size_in": [4.0, 3.5, 4.5], "bottom_in": 80,
                "properties": {"host_wall": wall.hex(), "face_normal": "0.000,1.000", "mounting": "wall"}}),
        )
        .expect("device");
    let dev = Handle::parse_hex(dev["element"]["handle"].as_str().unwrap_or_default()).expect("device handle");
    let d = s.doc().expect("doc");
    let (lo, hi) = extent(get(d, dev));
    assert!((hi[1] - 2.5).abs() < 0.01 && lo[1] < 0.0, "its front on the face, its back past the other: {}", said(d, dev));
    s.execute("3dmove", &json!({"handles": [dev.hex()], "delta": [0.0, 0.0, 0.5]})).expect("nudge");
    let d = s.doc().expect("doc");
    assert_eq!(host(d, dev), Some(wall), "{}", said(d, dev));
    assert!(normal(d, dev).is_some_and(|n| n[1] > 0.99), "not turned to the other face: {}", said(d, dev));
    assert!((extent(get(d, dev)).1[1] - 2.5).abs() < 0.01, "not moved off its face: {}", said(d, dev));
}
