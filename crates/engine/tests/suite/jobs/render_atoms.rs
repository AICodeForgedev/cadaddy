//! Q6961: `model.render` in a realistic (or any non-BIM) style draws the trades' pieces. They sit
//! on `3D-Atoms-*` layers created off (the shell is the BIM view until a person turns a trade on),
//! and the render took the drawing's layers as they were: a finished room rendered as its bare
//! wall bodies and slab, and a paint piece's colour never reached the picture. The rule: the
//! outermost finish (paint, flooring) is what the camera sees, in its own colour. A made-up
//! one-storey building with board walls, a board ceiling, paint and flooring.

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop};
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

/// A 40' x 24' storey (inches): exterior walls, a partition at 20', two numbered rooms.
fn building() -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [480.0, 288.0]);
    rect(&mut s, [T, T], [480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(&mut s, [240.0 + dx, T], [240.0 + dx, 288.0 - T]);
    }
    layer(&mut s, "A-ROOM-NAME");
    for (x, n) in [(120.0, "101"), (360.0, "102")] {
        s.execute("text", &json!({"at": [x, 144.0], "text": n, "height": 6.0})).unwrap();
    }
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "P1"}],
        "wall_types": [{"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": {
            "tag": "P1", "height": "full",
            "layers": [
                {"material": "5/8\" gypsum board", "thickness_in": 0.625, "side": "side1", "category": "board"},
                {"material": "3 5/8\" metal studs @ 16\" o.c.", "thickness_in": 3.625, "side": "core", "category": "framing", "spacing_in": 16},
                {"material": "5/8\" gypsum board", "thickness_in": 0.625, "side": "side2", "category": "board"}]}}],
        "ceiling_types": [{"name": "GB-1", "description": "GYPSUM BOARD CEILING", "kind": "gypsum",
            "layers": [{"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board"}]}],
        "rooms": [
            {"name": "OFFICE", "number": "101", "level": "1", "ceiling_type": "GB-1"},
            {"name": "SUITE", "number": "102", "level": "1", "ceiling_type": "GB-1"}
        ]
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

/// The handles of the trade pieces of `kind` (`face` = the face they finish, when given).
fn pieces(s: &Session, kind: &str, face: Option<&str>) -> Vec<String> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| {
            let ps = props::read(&e.common.xdata);
            let text = |k: &str| ps.get(k).map(Prop::text);
            text("atom").as_deref() == Some(kind)
                && face.is_none_or(|f| text("face").as_deref() == Some(f))
                && text("trade").as_deref() == Some("finishes")
        })
        .map(|e| e.handle.hex())
        .collect()
}

fn paint(s: &mut Session, handles: &[String], color: &str) {
    s.execute("chprop", &json!({"handles": handles, "color": color})).unwrap_or_else(|e| panic!("chprop: {e}"));
}

fn render(s: &mut Session, p: Value) -> (Value, image::RgbaImage) {
    let r = s.execute("model.render", &p).unwrap_or_else(|e| panic!("model.render {p}: {e}"));
    let b = cadaddy_engine::cmd::file::base64_decode(r["png"].as_str().expect("a png")).expect("base64");
    (r, image::load_from_memory(&b).expect("a png").to_rgba8())
}

fn differ(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    a.pixels().zip(b.pixels()).filter(|(p, q)| p.0.iter().zip(q.0).any(|(x, y)| x.abs_diff(y) > 6)).count()
}

/// Pixels of one hue: its channel well over the other two (shaded, so not the exact colour).
fn of_hue(img: &image::RgbaImage, channel: usize) -> usize {
    img.pixels()
        .filter(|p| {
            let c = p.0;
            let v = c[channel];
            (0..3).filter(|i| *i != channel).all(|i| v > c[i].saturating_add(50))
        })
        .count()
}

/// From inside room 101, looking at the partition: what is seen is the paint on it.
fn inside(style: &str) -> Value {
    json!({"style": style, "width": 320, "height": 240, "eye": [40, 144, 60], "target": [240, 144, 50]})
}

#[test]
fn a_realistic_render_shows_the_paint_on_the_walls() {
    let _g = crate::helper::serial();
    let mut s = building();
    let walls = pieces(&s, "paint", None).into_iter().filter(|h| !pieces(&s, "paint", Some("ceiling")).contains(h)).collect::<Vec<_>>();
    assert!(!walls.is_empty(), "the fixture paints its walls");
    let (_, before) = render(&mut s, inside("realistic"));
    paint(&mut s, &walls, "255,0,0");
    let (_, after) = render(&mut s, inside("realistic"));
    let changed = differ(&before, &after);
    let red = of_hue(&after, 0);
    assert!(changed > 2_000, "recolouring the wall paint changes the render: {changed} pixels changed");
    assert!(red > 2_000, "the walls render in their paint's colour: {red} red pixels");
    // Any other non-BIM style too: the pieces are the model's.
    let (_, shaded) = render(&mut s, inside("shaded"));
    assert!(of_hue(&shaded, 0) > 2_000, "a shaded render shows the paint too: {} red pixels", of_hue(&shaded, 0));
}

#[test]
fn a_realistic_render_shows_the_flooring_and_a_levels_view_leaves_its_ceiling_out() {
    let _g = crate::helper::serial();
    let mut s = building();
    let floors = pieces(&s, "flooring", None);
    let ceilings = pieces(&s, "paint", Some("ceiling"));
    assert!(!floors.is_empty() && !ceilings.is_empty(), "the fixture lays flooring and ceiling paint");
    paint(&mut s, &floors, "0,0,255");
    paint(&mut s, &ceilings, "0,255,0");
    // Looking down at the floor from inside the room: the flooring's colour.
    let (_, down) = render(&mut s, json!({"style": "realistic", "width": 320, "height": 240, "eye": [120, 144, 70], "target": [121, 145, 0]}));
    assert!(of_hue(&down, 2) > 10_000, "the floor renders in its flooring's colour: {} blue pixels", of_hue(&down, 2));
    // The level seen from above: its floors finished, its ceilings (and their paint) left out to
    // see in, as the ceiling elements are.
    let (_, level) = render(&mut s, json!({"style": "realistic", "width": 400, "height": 300, "level": "1"}));
    assert!(of_hue(&level, 2) > 2_000, "the level's floors show their flooring: {} blue pixels", of_hue(&level, 2));
    assert_eq!(of_hue(&level, 1), 0, "no ceiling paint covers a level's view");
}

#[test]
fn the_bim_look_still_keeps_the_shell() {
    // The BIM view's trade layers stay as the person left them: off, the shell is the view.
    let _g = crate::helper::serial();
    let mut s = building();
    let walls = pieces(&s, "paint", None);
    let (_, before) = render(&mut s, inside("bim"));
    paint(&mut s, &walls, "255,0,0");
    let (_, after) = render(&mut s, inside("bim"));
    assert_eq!(differ(&before, &after), 0, "the BIM look draws the shell, not the off trade layers");
    // And the drawing's layers are untouched by a render.
    let d = s.doc().unwrap();
    assert!(d.layers.iter().filter(|l| l.name.as_str().starts_with("3D-Atoms-")).all(|l| !l.on), "the trade layers stay off");
}
