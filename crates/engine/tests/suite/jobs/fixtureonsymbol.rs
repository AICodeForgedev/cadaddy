//! Q6808 fixtureonsymbol: a plumbing fixture's body stands on its drawn symbol. Its centre is the
//! symbol's (a lavatory's bowl), or, where the symbol draws its back (a water closet's tank), its
//! back stays on the drawn back and its centre line on the symbol's, so an accessible water
//! closet keeps its drawn clearances. It faces the way it is drawn, never turned by the nearest
//! wall (a corner water closet is as near its side wall as its back wall), and it is the approved
//! product's size. Made-up plans only.

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// One made-up bath, 6" walls: inner faces at x 6 and 474 in, y 6 and 234 in.
fn bath() -> Drawing {
    let mut d = Drawing::new_imperial();
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let sides = [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)];
    let inner = [(0.5, 0.5), (39.5, 0.5), (39.5, 19.5), (0.5, 19.5)];
    for ring in [sides, inner] {
        for i in 0..4 {
            let h = Handle(d.handseed.max(0x100));
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, EntityKind::Line(Line { a: p(ring[i]), b: p(ring[(i + 1) % 4]) }));
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        }
    }
    d
}

/// A plumbing fixture its fit put on its drawn symbol at `at` (inches), with more fields.
fn fixture(n: usize, mark: &str, name: &str, at: [f64; 2], fields: &[(&str, &str, &str)]) -> Value {
    let at = [at[0] / 12.0, at[1] / 12.0];
    let mut f = json!({
        "type": {"value": mark, "source": "plan"},
        "fixture": {"value": name, "source": "schedule"},
        "sheet": {"value": "X-1", "source": "plan"},
        "symbol": {"value": format!("{:X}", 0x900 + n), "source": "plan"},
        "position_provenance": {"value": "drawn", "source": "plan"},
    });
    for (k, v, src) in fields {
        f[*k] = json!({"value": v, "source": src});
    }
    json!({"id": format!("device:L1:{:.1},{:.1}:{mark}-{n}", at[0], at[1]), "kind": "plumbing_fixture", "level": "L1", "at_ft": at, "fields": f})
}

fn built() -> Session {
    let mut s = Session::empty();
    s.open_drawing(bath(), "Made-up Bath", None);
    let cut = "submittal Sample Fixtures p.3";
    let tags = vec![
        // A lavatory's bowl 11 in off its wall, its bowl drawn 17 by 14 in; the product bought
        // is 20 by 17 in.
        fixture(
            1,
            "PL-1",
            "LAVATORY, COUNTER MOUNTED",
            [120.0, 17.0],
            &[("drawn_size_in", "17.0, 14.0", "plan"), ("product_size_in", "20 x 17 x 7", "submittal"), ("product_size_doc", cut, "submittal")],
        ),
        // A lavatory's bowl 11 in off its wall, where the fit kept no outline size.
        fixture(2, "PL-2", "LAVATORY", [180.0, 17.0], &[]),
        // An accessible water closet in the corner: its centre line 18 in from the side wall,
        // its tank's back 3 in off the back wall, drawn 20 by 30 in; the product is 19.5 by 28.5.
        fixture(
            3,
            "PW-1",
            "WATER CLOSET, ACCESSIBLE, FLOOR MOUNTED",
            [24.0, 24.0],
            &[
                ("drawn_size_in", "20.0, 30.0", "plan"),
                ("drawn_facing", "0.000, 1.000", "plan"),
                ("product_size_in", "19.5 x 28.5 x 31", "submittal"),
                ("product_size_doc", cut, "submittal"),
            ],
        ),
        // The same in the opposite corner, its back on the far wall, no outline size kept.
        fixture(4, "PW-2", "WATER CLOSET, ACCESSIBLE", [24.0, 216.0], &[("drawn_facing", "0.000, -1.000", "plan")]),
        // One drawn turned, its back on the right wall.
        fixture(5, "PW-3", "WATER CLOSET", [456.0, 120.0], &[("drawn_size_in", "30.0, 20.0", "plan"), ("drawn_facing", "-1.000, 0.000", "plan")]),
        // One drawn as its bowl's outline only (no facing drawn), 18 in off the back wall and 24
        // in off the right one: it backs onto the wall along its depth.
        fixture(6, "PW-4", "WATER CLOSET", [450.0, 24.0], &[("drawn_size_in", "20.0, 30.0", "plan")]),
        // One drawn with its back on the right wall, facing along plan x, no outline size kept.
        fixture(7, "PW-5", "WATER CLOSET", [456.0, 200.0], &[("drawn_facing", "-1.000, 0.000", "plan")]),
    ];
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "tags": tags,
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// The built plumbing fixture of `mark`: its handle.
fn of(s: &mut Session, mark: &str) -> String {
    let r = s.execute("bim.props.find", &json!({"kind": "plumbing_fixture", "limit": 1000})).unwrap();
    let hs: Vec<String> = r["handles"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_string()).collect();
    hs.into_iter()
        .find(|h| {
            let g = s.execute("bim.props.get", &json!({"handle": h})).unwrap();
            g["elements"][0]["props"]["type_mark"]["value"] == mark
        })
        .unwrap_or_else(|| panic!("no {mark}"))
}

fn props(s: &mut Session, h: &str) -> Value {
    s.execute("bim.props.get", &json!({"handle": h})).unwrap()["elements"][0]["props"].clone()
}

/// An element's body in plan, inches: [x0, y0, x1, y1].
fn plan(s: &Session, h: &str) -> [f64; 4] {
    let d = s.doc().unwrap();
    let e = d.entity(Handle::parse_hex(h).unwrap()).unwrap();
    let EntityKind::Mesh(m) = &e.kind else { panic!("{h} is no mesh") };
    m.vertices.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, v| {
        [b[0].min(v.x), b[1].min(v.y), b[2].max(v.x), b[3].max(v.y)]
    })
}

/// The plan box of the built plumbing fixture of `mark`.
fn body_of(s: &mut Session, mark: &str) -> [f64; 4] {
    let h = of(s, mark);
    plan(s, &h)
}

/// What one fixture's body is, against what it should be: (what, have, want, tolerance).
type Check = (String, f64, f64, f64);

#[test]
fn plumbing_fixture_bodies_stand_on_their_drawn_symbols_at_the_products_size() {
    let mut s = built();
    let mut checks: Vec<Check> = Vec::new();
    let mut check = |what: &str, have: f64, want: f64, tol: f64| checks.push((what.to_string(), have, want, tol));
    // The lavatories: centred on the drawn bowl, 11 in off the wall's face (y 6).
    let b = body_of(&mut s, "PL-1");
    check("PL-1 centre x", (b[0] + b[2]) / 2.0, 120.0, 1.0);
    check("PL-1 centre y (bowl 11 in off the wall)", (b[1] + b[3]) / 2.0, 17.0, 1.0);
    check("PL-1 width (product 20)", b[2] - b[0], 20.0, 0.25);
    check("PL-1 depth (product 17)", b[3] - b[1], 17.0, 0.25);
    let b = body_of(&mut s, "PL-2");
    check("PL-2 centre x", (b[0] + b[2]) / 2.0, 180.0, 1.0);
    check("PL-2 centre y (bowl 11 in off the wall)", (b[1] + b[3]) / 2.0, 17.0, 1.0);
    // The accessible water closet: tank 3 in off the back wall, centre line 18 in off the side
    // wall, the product's size, facing out from its back wall.
    let b = body_of(&mut s, "PW-1");
    check("PW-1 tank back off the back wall", b[1] - 6.0, 3.0, 1.0);
    check("PW-1 centre line off the side wall", (b[0] + b[2]) / 2.0 - 6.0, 18.0, 1.0);
    check("PW-1 width (product 19.5)", b[2] - b[0], 19.5, 0.25);
    check("PW-1 depth (product 28.5)", b[3] - b[1], 28.5, 0.25);
    // The one in the far corner: facing down the room, as drawn, not turned to its side wall.
    let b = body_of(&mut s, "PW-2");
    check("PW-2 centre line off the side wall", (b[0] + b[2]) / 2.0 - 6.0, 18.0, 1.0);
    check("PW-2 centre y", (b[1] + b[3]) / 2.0, 216.0, 1.0);
    check("PW-2 depth runs out from the far wall (y extent)", b[3] - b[1], 28.0, 0.25);
    check("PW-2 width along the far wall (x extent)", b[2] - b[0], 20.0, 0.25);
    // Drawn turned: its depth along x, its back 3 in off the right wall (x 474).
    let b = body_of(&mut s, "PW-3");
    check("PW-3 depth along x", b[2] - b[0], 30.0, 0.25);
    check("PW-3 back off the right wall", 474.0 - b[2], 3.0, 1.0);
    check("PW-3 centre y", (b[1] + b[3]) / 2.0, 120.0, 1.0);
    // Its bowl alone drawn: deep along its drawn depth, centred on it.
    let b = body_of(&mut s, "PW-4");
    check("PW-4 depth along y", b[3] - b[1], 30.0, 0.25);
    check("PW-4 centre x", (b[0] + b[2]) / 2.0, 450.0, 1.0);
    check("PW-4 centre y", (b[1] + b[3]) / 2.0, 24.0, 1.0);
    // Facing along plan x as drawn: its depth along x, not turned to plan y.
    let b = body_of(&mut s, "PW-5");
    check("PW-5 depth along x", b[2] - b[0], 28.0, 0.25);
    check("PW-5 width along the right wall (y extent)", b[3] - b[1], 20.0, 0.25);
    check("PW-5 centre x", (b[0] + b[2]) / 2.0, 456.0, 1.0);
    for (what, have, want, tol) in &checks {
        eprintln!("{what}: {have:.2} (want {want:.2} ± {tol})");
    }
    let off: Vec<&Check> = checks.iter().filter(|(_, have, want, tol)| (have - want).is_nan() || (have - want).abs() > *tol).collect();
    assert!(off.is_empty(), "{} of {} checks off: {off:#?}", off.len(), checks.len());
    // Each says how it stands: which way it faces and why, what keeps the symbol's place, its
    // size's source.
    let wc = of(&mut s, "PW-1");
    let p = props(&mut s, &wc);
    assert_eq!(p["body_facing"]["value"], "0.000,1.000", "{p:#}");
    assert!(p["body_facing_basis"]["value"].as_str().unwrap().contains("as its symbol draws it"), "{p:#}");
    assert!(p["body_anchor"]["value"].as_str().unwrap().starts_with("back"), "{p:#}");
    assert!(p["body_basis"]["value"].as_str().unwrap().contains("cut sheet"), "{p:#}");
    assert_eq!(p["body_provenance"]["value"], "derived", "{p:#}");
    // Hosted by the wall behind it, not its side wall.
    assert_eq!(p["face_normal"]["value"], "0.000,1.000", "{p:#}");
    let lav = of(&mut s, "PL-2");
    let p = props(&mut s, &lav);
    assert!(p["body_anchor"]["value"].as_str().unwrap().starts_with("centre"), "{p:#}");
    assert!(p["body_facing_basis"]["value"].as_str().unwrap().contains("backs onto"), "{p:#}");
    // Its place in the model is its body's.
    let loc = p["location"]["value"].as_str().unwrap().to_string();
    let xy: Vec<f64> = loc.split(',').take(2).map(|v| v.trim().parse::<f64>().unwrap()).collect();
    assert!((xy[0] * 12.0 - 180.0).abs() < 1.0 && (xy[1] * 12.0 - 17.0).abs() < 1.0, "{loc}");
}
