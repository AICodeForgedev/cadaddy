//! Q6979: the company rule "a backing strip along the top and bottom of wall-hung casework" took
//! a window sill piece (a countertop-like top set on the window's rough sill) for wall-hung
//! casework and laid its strip across the window, in the glass. Backing is for what hangs on a
//! wall face: a piece bearing on an opening's rough sill (a sill, a stool, its apron) gets none, a
//! strip beside an opening is cut back to the studs at its edge, and no strip stands under the top
//! of the bottom plate.
//! A made-up 20' x 10' room of 2x6 walls; a 6'-0" window in its north wall, sill 2'-6".

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::json;

/// The walls' thickness (inches): 1/2" board, 2x6 studs, 1/2" board.
const T: f64 = 6.5;
/// The window: its centre along the north wall, its width, its sill and its height (inches).
const WIN_X: f64 = 120.0;
const WIN_W: f64 = 72.0;
const SILL: f64 = 30.0;
const WIN_H: f64 = 48.0;

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
}

/// One 20' x 10' room drawn as the two faces of its walls (inches).
fn plan() -> Drawing {
    let mut d = Drawing::new_imperial();
    let p = |(x, y): (f64, f64)| Vec3 { x, y, z: 0.0 };
    let (w, h) = (240.0, 120.0);
    let o = [((0., 0.), (w, 0.)), ((w, 0.), (w, h)), ((w, h), (0., h)), ((0., h), (0., 0.))];
    let i = [((T, T), (w - T, T)), ((w - T, T), (w - T, h - T)), ((w - T, h - T), (T, h - T)), ((T, h - T), (T, T))];
    for (a, b) in o.into_iter().chain(i) {
        push(&mut d, "A-WALL", EntityKind::Line(Line { a: p(a), b: p(b) }));
    }
    d
}

fn add(s: &mut Session, v: serde_json::Value) -> String {
    let r = s.execute("element.add", &v).unwrap_or_else(|e| panic!("{v}: {e}"));
    r["element"]["handle"].as_str().unwrap_or_default().to_string()
}

/// The room, its window, the pieces of casework round it, framed.
fn built(sill_type: &str) -> Session {
    let mut s = Session::empty();
    s.open_drawing(plan(), "Sample Floor Plan", None);
    let board = |side: &str| json!({"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": side});
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "W6"}],
        "wall_types": [{"name": "W6", "thickness_in": T, "from": "pairs", "assembly": {
            "tag": "W6", "description": "WALL", "external": false, "source": "sample legend, mark W6",
            "layers": [board("side1"), {"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "category": "framing", "side": "core"}, board("side2")]}}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    let ft = |v: f64| v / 12.0;
    let north = 120.0 - T / 2.0;
    add(
        &mut s,
        json!({"family": "window", "level": "L1", "at": [ft(WIN_X), ft(north)], "unit": "ft", "size_in": [WIN_W, WIN_H], "bottom_ft": ft(SILL), "tag": "W1"}),
    );
    // The sill piece: 6" deep, 1 1/2" thick, on the rough sill, 5" of it in the wall and 1" proud
    // of the room face, the window's width.
    let face = 120.0 - T;
    add(
        &mut s,
        json!({"family": "countertop", "level": "L1", "start": [ft(WIN_X - WIN_W / 2.0), ft(face + 5.0)], "end": [ft(WIN_X + WIN_W / 2.0), ft(face + 5.0)],
               "unit": "ft", "justify": "right", "size_in": [6.0, 1.5], "bottom_ft": ft(SILL), "type": sill_type}),
    );
    // Two wall cabinets on the same wall: one well away from the window, one right beside it.
    add(&mut s, json!({"family": "wall cabinet", "level": "L1", "start": [1.0, ft(face)], "end": [4.0, ft(face)], "unit": "ft", "justify": "right"}));
    let beside = WIN_X + WIN_W / 2.0 + 2.0;
    add(
        &mut s,
        json!({"family": "wall cabinet", "level": "L1", "start": [ft(beside), ft(face)], "end": [ft(beside + 12.0), ft(face)], "unit": "ft", "justify": "right"}),
    );
    // A stool named as one on the south wall (no window drawn there) and a shelf at the floor on
    // the east wall.
    add(
        &mut s,
        json!({"family": "shelving", "level": "L1", "start": [12.0, ft(T)], "end": [15.0, ft(T)], "unit": "ft", "justify": "left", "size_in": [6.0, 1.0], "bottom_ft": 2.5, "type": "SOLID SURFACE WINDOW STOOL"}),
    );
    let east = 240.0 - T;
    add(
        &mut s,
        json!({"family": "shelving", "level": "L1", "start": [ft(east), 3.0], "end": [ft(east), 5.0], "unit": "ft", "justify": "left", "size_in": [12.0, 1.0], "bottom_ft": 0.0}),
    );
    s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).expect("atoms");
    s
}

/// The body boxes (lo, hi) of the trade pieces of `kind`, inches.
fn boxes(s: &Session, kind: &str) -> Vec<([f64; 3], [f64; 3])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}")))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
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

fn check(sill_type: &str) {
    let s = built(sill_type);
    let backing = boxes(&s, "backing");
    let studs = boxes(&s, "stud");
    assert!(!studs.is_empty(), "the walls are framed");
    let north: Vec<_> = backing.iter().filter(|(lo, _)| lo[1] > 120.0 - T - 1.0).collect();
    // The window's clear opening: nothing of the backing stands in it.
    let (w0, w1) = (WIN_X - WIN_W / 2.0, WIN_X + WIN_W / 2.0);
    for (lo, hi) in &north {
        let inside = lo[0] < w1 - 0.25 && hi[0] > w0 + 0.25 && lo[2] < SILL + WIN_H - 0.25 && hi[2] > SILL + 0.25;
        assert!(!inside, "backing {lo:?}-{hi:?} stands in the window {w0}-{w1} x {SILL}-{}", SILL + WIN_H);
        let over = (lo[0] + hi[0]) / 2.0 > w0 && (lo[0] + hi[0]) / 2.0 < w1;
        assert!(!over, "backing {lo:?}-{hi:?} behind the window's sill piece");
    }
    // The two wall cabinets keep theirs: one strip each, the one beside the window cut back to it.
    assert_eq!(north.len(), 2, "one strip behind each wall cabinet: {north:?}");
    assert!(north.iter().any(|(lo, _)| lo[0] >= w1 - 0.25), "the cabinet beside the window keeps its strip: {north:?}");
    // The stool named as one gets none.
    let south: Vec<_> = backing.iter().filter(|(_, hi)| hi[1] < T + 1.0).collect();
    assert!(south.is_empty(), "no backing behind a window stool: {south:?}");
    // The shelf at the floor: its strip stands on the bottom plate, never under its top.
    let plate_top = boxes(&s, "plate").iter().filter(|(lo, _)| lo[2] < 1.0).map(|(_, hi)| hi[2]).fold(0.0, f64::max);
    assert!(plate_top > 0.0, "the bottom plates are laid");
    let east: Vec<_> = backing.iter().filter(|(lo, _)| lo[0] > 240.0 - T - 1.0).collect();
    assert_eq!(east.len(), 1, "one strip behind the shelf: {east:?}");
    for (lo, hi) in &east {
        assert!(lo[2] >= plate_top - 0.01, "backing {lo:?}-{hi:?} under the bottom plate's top {plate_top}");
    }
}

#[test]
fn a_window_sill_piece_on_the_rough_sill_gets_no_casework_backing() {
    check("QZ-1");
}

#[test]
fn a_sill_named_as_one_gets_none_either() {
    check("QUARTZ WINDOW SILL");
}
