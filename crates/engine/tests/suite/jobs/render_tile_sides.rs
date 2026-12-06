//! Q6969 (rework of Q6959): a lay-in ceiling's tile field, a thin horizontal finish piece, must
//! render from below (the room) and from above (the plenum), in every style and at every fidelity
//! tier that draws a room's surfaces. Three causes kept it out:
//! (a) the plain ceiling element sits on the tile's top face (one plane): it won the depth tie and
//!     hid the tile from above. A finish piece built from an element stands in for it where it
//!     covers it; the plain element is not drawn under its own pieces.
//! (b) the 3D model's simplified level of detail merged the corners of a long thin mesh into one
//!     cell and dropped every triangle: the tile field vanished at a distance.
//! (c) the fidelity rules put finish pieces (tile, paint, board, flooring) at the detail tier, so
//!     a room's (or auto's) view drew the bare ceiling, not its finish.
//! A made-up storey: two rooms, one with a gypsum ceiling, one with a 2x2 lay-in ceiling.

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop};
use serde_json::{Value, json};

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

const FT: f64 = 12.0;

/// A 40' x 24' storey (inches), a gypsum ceiling over the west room and a lay-in ceiling over the
/// east room, both at 8 ft; every layer on (the trade pieces' layers are made off).
fn building() -> Session {
    let mut s = Session::new();
    if s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": "A-WALL"})).unwrap();
    }
    let t = 7.25;
    rect(&mut s, [0.0, 0.0], [480.0, 288.0]);
    rect(&mut s, [t, t], [480.0 - t, 288.0 - t]);
    let board = json!({"material": "5/8\" gypsum board", "thickness_in": 0.625, "category": "board"});
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 10}],
        "layers": [{"layer": "A-WALL", "role": "wall"}],
        "ceiling_types": [
            {"name": "A", "kind": "gypsum", "layers": [board]},
            {"name": "D", "kind": "grid", "grid_in": [24, 24],
             "layers": [{"material": "5/8\" acoustical ceiling tile", "thickness_in": 0.625, "category": "tile"},
                        {"material": "exposed tee grid", "thickness_in": 1.5, "category": "grid"}]}],
        "rooms": [{"name": "A", "number": "1", "level": "1"}, {"name": "B", "number": "2", "level": "1"}],
        "rcp": {"ceilings": [
            {"level": "1", "room": "1", "outline": sq(t, t, 240.0, 288.0 - t), "height_ft": 8, "ceiling_type": "A", "source": "t"},
            {"level": "1", "room": "2", "outline": sq(240.0, t, 480.0 - t, 288.0 - t), "height_ft": 8, "ceiling_type": "D",
             "grid": {"spacing_in": [24, 24], "origin": [240, t]}, "source": "t"}]}
    });
    let r = s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    assert!(r["errors"].as_array().is_none_or(|e| e.is_empty()), "{r}");
    s.execute("model.build", &json!({})).unwrap();
    s.execute("bim.atoms.build", &json!({"trades": ["finishes"]})).unwrap();
    let layers: Vec<String> = s.doc().unwrap().layers.iter().map(|l| l.name.clone()).collect();
    for l in &layers {
        let _ = s.execute("layer.set", &json!({"name": l, "on": true, "frozen": false}));
    }
    s
}

/// The handles of the finish pieces of `kind`.
fn pieces(s: &Session, kind: &str) -> Vec<String> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| {
            let ps = props::read(&e.common.xdata);
            ps.get("atom").map(Prop::text).as_deref() == Some(kind) && ps.get("trade").map(Prop::text).as_deref() == Some("finishes")
        })
        .map(|e| e.handle.hex())
        .collect()
}

fn render(s: &mut Session, q: &Value) -> Vec<u8> {
    render_r(s, q).1
}

fn render_r(s: &mut Session, q: &Value) -> (Value, Vec<u8>) {
    let r = s.execute("model.render", q).unwrap_or_else(|e| panic!("model.render {q}: {e}"));
    let b = cadaddy_engine::cmd::file::base64_decode(r["png"].as_str().expect("a png")).expect("base64");
    (r.clone(), image::load_from_memory(&b).expect("a png").to_rgba8().into_raw())
}

fn differ(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count()
}

/// Pixels that change when `without` is erased, with `both` erased in both renders; and the
/// first render's answer.
fn px(s: &mut Session, both: &[String], without: &[String], q: &Value) -> (usize, Value) {
    if !both.is_empty() {
        s.execute("erase", &json!({"handles": both})).unwrap();
    }
    let (r, with) = render_r(s, q);
    s.execute("erase", &json!({"handles": without})).unwrap();
    // Nothing left in view: a blank picture (the background is white).
    let less = match s.execute("model.render", q) {
        Ok(_) => render(s, q),
        Err(e) if e.to_string().contains("nothing of the model is in view") => vec![255; with.len()],
        Err(e) => panic!("model.render {q}: {e}"),
    };
    s.execute("undo", &json!({})).unwrap();
    if !both.is_empty() {
        s.execute("undo", &json!({})).unwrap();
    }
    (differ(&with, &less), r)
}

/// The handles of the elements made as `part` and of the pieces on them.
fn with_pieces(s: &Session, part: &str) -> Vec<String> {
    let d = s.doc().unwrap();
    let own: Vec<String> =
        d.model.iter().filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some(part)).map(|e| e.handle.hex()).collect();
    let mut all = own.clone();
    all.extend(
        d.model.iter().filter(|e| props::read(&e.common.xdata).get("host").map(Prop::text).is_some_and(|h| own.contains(&h))).map(|e| e.handle.hex()),
    );
    all
}

/// The element a piece is on.
fn host_of(s: &Session, piece: &str) -> String {
    let d = s.doc().unwrap();
    let e = d.model.iter().find(|e| e.handle.hex() == piece).expect("the piece");
    props::read(&e.common.xdata).get("host").map(Prop::text).expect("its host")
}

/// From the lay-in room's centre at 5 ft looking up; 1 ft over the tile looking down.
fn views() -> [(&'static str, [f64; 3], [f64; 3]); 2] {
    let x = 356.0;
    [("below", [x, 144.0, 5.0 * FT], [x + 30.0, 144.0, 5.0 * FT + 60.0]), ("above", [x, 144.0, 9.0 * FT], [x + 30.0, 144.0, 9.0 * FT - 60.0])]
}

fn query(eye: [f64; 3], target: [f64; 3], style: &str, extra: &Value) -> Value {
    let mut q = json!({"eye": eye, "target": target, "style": style, "width": 160, "height": 120});
    for (k, v) in extra.as_object().into_iter().flatten() {
        q[k] = v.clone();
    }
    q
}

#[test]
fn a_lay_in_tile_field_renders_from_below_and_above_at_every_tier() {
    let _g = crate::helper::serial();
    let mut s = building();
    let tiles = pieces(&s, "tile");
    assert!(!tiles.is_empty(), "the fixture lays a tile field");
    // In the BIM look a trade has one colour: the tile, its ceiling panel and the floor are the
    // same, so there the measure is the lay-in ceiling (tile and panel) against nothing, the floor
    // out of both pictures; `as_pieces` says the panel was drawn as its pieces.
    let panel = host_of(&s, &tiles[0]);
    let floor = with_pieces(&s, "floor");
    let mut ceiling = tiles.clone();
    ceiling.push(panel);
    let mut rows = Vec::new();
    let mut failed = Vec::new();
    // (A level's view leaves its ceilings and their pieces out to see in, Q6961: no row.)
    for extra in [json!({}), json!({"fidelity": "auto"}), json!({"fidelity": "floor"}), json!({"fidelity": "room"}), json!({"fidelity": "detail"})] {
        for (side, eye, target) in views() {
            for style in ["realistic", "bim"] {
                let q = query(eye, target, style, &extra);
                let (n, r) = if style == "bim" { px(&mut s, &floor, &ceiling, &q) } else { px(&mut s, &[], &tiles, &q) };
                let as_pieces = r["as_pieces"].as_u64().unwrap_or(0);
                rows.push(format!("{extra} {side} {style}: {n} (as_pieces {as_pieces})"));
                // The tile fills most of the view either way (19,200 pixels); a few hundred
                // would be its edges past a plane that hides it.
                if n < 4_000 || as_pieces == 0 {
                    failed.push(format!("{extra} {side} {style}: {n} (as_pieces {as_pieces})"));
                }
            }
        }
    }
    eprintln!("tile pixels:\n{}", rows.join("\n"));
    assert!(failed.is_empty(), "the tile field must show from below and above at every tier: {failed:?}\nall: {rows:#?}");
}

#[test]
fn a_ceiling_drawn_as_its_pieces_never_vanishes_at_a_tier() {
    // Under the gypsum ceiling looking up: whatever the tier, a ceiling is seen (its pieces where
    // they are drawn there, else its own panel): erasing the ceiling and every piece on it
    // changes the picture.
    let _g = crate::helper::serial();
    let mut s = building();
    let ceiling: Vec<String> = {
        let d = s.doc().unwrap();
        // The gypsum ceiling: the panel the ceiling paint is on.
        let panel = d.model.iter().find_map(|e| {
            let ps = props::read(&e.common.xdata);
            (ps.get("atom").map(Prop::text).as_deref() == Some("paint") && ps.get("face").map(Prop::text).as_deref() == Some("ceiling"))
                .then(|| ps.get("host").map(Prop::text))
                .flatten()
        });
        let panel = panel.expect("a ceiling panel");
        let mut all = vec![panel.clone()];
        all.extend(
            d.model
                .iter()
                .filter(|e| props::read(&e.common.xdata).get("host").map(Prop::text).as_deref() == Some(panel.as_str()))
                .map(|e| e.handle.hex()),
        );
        all
    };
    assert!(ceiling.len() > 1, "the gypsum ceiling has its pieces");
    // The whole building: the two ceilings and the slab (its pour fills it) are drawn as their
    // pieces; no wall is (only its board and paint are built, its body stays).
    let (r, _) = render_r(&mut s, &json!({"style": "realistic", "width": 160, "height": 120}));
    assert_eq!(r["as_pieces"], 3, "{}", r["as_pieces"]);
    let mut rows = Vec::new();
    for extra in [json!({}), json!({"fidelity": "auto"}), json!({"fidelity": "floor"}), json!({"fidelity": "room"}), json!({"fidelity": "detail"})] {
        let q = query([40.0, 144.0, 5.0 * FT], [200.0, 144.0, 5.0 * FT + 40.0], "realistic", &extra);
        let with = render(&mut s, &q);
        s.execute("erase", &json!({"handles": ceiling})).unwrap();
        let without = render(&mut s, &q);
        s.execute("undo", &json!({})).unwrap();
        rows.push((extra.to_string(), differ(&with, &without)));
    }
    eprintln!("gypsum ceiling from below: {rows:?}");
    assert!(rows.iter().all(|(_, px)| *px > 4_000), "the ceiling shows from below at every tier: {rows:?}");
}
