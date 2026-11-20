//! Lights and the sun of rendered views: LIGHT and its kinds, light.set, LIGHTLIST,
//! SUNPROPERTIES, RENDEREXPOSURE (and SUNSTATUS), and what the drawing file keeps.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::lights::lights_of;
use cadaddy_engine::doc::lighting::LightKind;
use cadaddy_engine::doc::{EntityKind, Handle};
use serde_json::json;

fn handle(v: &serde_json::Value) -> Handle {
    Handle::parse_hex(v["handle"].as_str().unwrap()).unwrap()
}

#[test]
fn lights_by_json_and_at_the_command_line() {
    let mut s = Session::new();
    let p = handle(&s.execute("light", &json!({"position": [10, 20, 96], "intensity": 800, "color": 2})).unwrap());
    let l = lights_of(&s, &[p]).pop().unwrap();
    assert_eq!((l.kind, l.intensity, l.position.z), (LightKind::Point, 800.0, 96.0));
    assert_eq!(l.name, "Pointlight1");
    let spot = handle(&s.execute("spotlight", &json!({"position": [0, 0, 100], "target": [0, 0, 0], "hotspot": 30, "falloff": 40})).unwrap());
    let sl = lights_of(&s, &[spot]).pop().unwrap();
    assert_eq!((sl.kind, sl.hotspot, sl.falloff), (LightKind::Spot, 30.0, 40.0));
    // Typed: the kind, then where it is and where it points.
    s.script("light\nspot\n5,5\n5,0\n").unwrap();
    let last = s.doc().unwrap().model.iter().last().unwrap().clone();
    let EntityKind::Light(t) = &last.kind else { panic!("not a light") };
    assert_eq!((t.kind, t.position.x, t.target.y), (LightKind::Spot, 5.0, 0.0));
    // Changed through light.set; listed.
    s.execute("light.set", &json!({"handles": [p.hex()], "on": false, "intensity": 50})).unwrap();
    let l = lights_of(&s, &[p]).pop().unwrap();
    assert_eq!((l.on, l.intensity), (false, 50.0));
    let list = s.execute("lightlist", &json!({})).unwrap();
    assert_eq!(list["lights"].as_array().map(Vec::len), Some(3));
    // Bad input.
    assert!(s.execute("light", &json!({})).is_err(), "no position");
    assert!(s.execute("light", &json!({"position": [0, 0], "kind": "laser"})).is_err());
    assert!(s.execute("light", &json!({"position": [0, "x"]})).is_err());
    assert!(s.execute("light", &json!({"position": [0, 0], "color": 999})).is_err());
    assert!(s.execute("pointlight", &json!({"position": [0, 0], "kind": "spot"})).is_err());
    // Hostile numbers are made safe.
    let odd = handle(&s.execute("light", &json!({"position": [0, 0], "intensity": 1e300, "hotspot": -5})).unwrap());
    let o = lights_of(&s, &[odd]).pop().unwrap();
    assert!(o.intensity <= 1e9 && o.hotspot >= 0.0);
}

#[test]
fn the_sun_and_exposure() {
    let mut s = Session::new();
    let r = s.execute("sunproperties", &json!({"date": "2026-09-22", "time": "12:00", "latitude": 40, "longitude": 0, "timezone": 0})).unwrap();
    let el = r["elevation"].as_f64().unwrap();
    assert!((el - 50.0).abs() < 1.5, "{r}");
    assert_eq!((r["date"].clone(), r["time"].clone()), (json!("2026-09-22"), json!("12:00")));
    assert!(s.execute("sunproperties", &json!({"date": "2026-13-01"})).is_err());
    assert!(s.execute("sunproperties", &json!({"time": "25:00"})).is_err());
    assert!(s.execute("sunproperties", &json!({"latitude": 91})).is_err());
    // SUNSTATUS and RENDEREXPOSURE as variables and commands.
    s.execute("setvar", &json!({"name": "SUNSTATUS", "value": 0})).unwrap();
    assert!(!s.doc().unwrap().sun.on);
    assert_eq!(s.execute("renderexposure", &json!({"exposure": 1.5})).unwrap()["exposure"], json!(1.5));
    assert_eq!(s.execute("getvar", &json!({"name": "RENDEREXPOSURE"})).unwrap()["value"], json!(1.5));
    assert!(s.execute("renderexposure", &json!({"exposure": 99})).is_err());
    // Kept with the drawing, as are the lights.
    s.execute("light", &json!({"position": [1, 2, 3], "kind": "spot", "target": [1, 2, 0], "name": "Desk"})).unwrap();
    let d = s.doc().unwrap().clone();
    for name in ["x.dxf", "x.dwg"] {
        let back = cadaddy_io::read(&cadaddy_io::write(&d, name).unwrap(), name).unwrap();
        if name == "x.dxf" {
            assert_eq!(back.sun, d.sun, "{name}");
        }
        let lights: Vec<_> = back.model.iter().filter_map(|e| if let EntityKind::Light(l) = &e.kind { Some(l.clone()) } else { None }).collect();
        assert_eq!(lights.len(), 1, "{name}");
        assert_eq!((lights[0].name.as_str(), lights[0].kind), ("Desk", LightKind::Spot), "{name}");
    }
}

#[test]
fn light_colours_take_every_colour_form() {
    use cadaddy_doc::color::{Color, Rgb};
    let mut s = Session::new();
    let r = s.execute("light", &json!({"position": [0, 0, 10], "color": "255,200,150"})).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();
    let col = |s: &Session| s.doc().unwrap().entity(cadaddy_doc::Handle::parse_hex(&h).unwrap()).unwrap().common.color;
    assert_eq!(col(&s), Color::True(Rgb(255, 200, 150)));
    for (given, want) in [
        (json!(3), Color::Index(3)),
        (json!("red"), Color::Index(1)),
        (json!("#102030"), Color::True(Rgb(16, 32, 48))),
        (json!("40,50,60"), Color::True(Rgb(40, 50, 60))),
    ] {
        s.execute("light.set", &json!({"handles": [h], "color": given})).unwrap();
        assert_eq!(col(&s), want, "{given}");
    }
    assert!(s.execute("light.set", &json!({"handles": [h], "color": "not a colour"})).is_err());
    assert!(s.execute("light.set", &json!({"handles": [h], "color": 300})).is_err());
}

/// Area lights: placed by `light {kind:"area"}` and AREALIGHT (by JSON and typed), a 2 × 4 ft
/// panel by default, changed by light.set, listed with their size; kept with their kind, size,
/// intensity and twist by DXF, DWG and .cdy files; sizes that aren't a size are refused with a
/// message (or, read from a file, made safe).
#[test]
fn area_lights_are_placed_changed_listed_and_kept() {
    let mut s = Session::new();
    s.execute("setvar", &json!({"name": "INSUNITS", "value": 6})).unwrap();
    let a = handle(
        &s.execute("light", &json!({"kind": "area", "position": [1, 2, 2.7], "target": [1, 2, 0], "width": 0.6, "length": 1.2, "intensity": 1500}))
            .unwrap(),
    );
    let l = lights_of(&s, &[a]).pop().unwrap();
    assert_eq!((l.kind, l.width, l.length, l.intensity, l.name.as_str()), (LightKind::Area, 0.6, 1.2, 1500.0, "Arealight1"));
    // AREALIGHT with no size: a 2 × 4 ft panel in the drawing's units (metres here).
    let b = handle(&s.execute("arealight", &json!({"position": [5, 5, 3], "twist": 90})).unwrap());
    let l = lights_of(&s, &[b]).pop().unwrap();
    assert_eq!(l.kind, LightKind::Area);
    assert!((l.width - 0.6096).abs() < 1e-9 && (l.length - 1.2192).abs() < 1e-9, "{} × {}", l.width, l.length);
    assert!((l.direction().z + 1.0).abs() < 1e-12, "faces down by default");
    assert!((l.area_axes().0.y.abs() - 1.0).abs() < 1e-9, "twisted a quarter turn: width along Y");
    // Typed: the kind, the panel's centre and where it looks.
    s.script("light\narea\n3,3\n3,8\n").unwrap();
    let last = s.doc().unwrap().model.iter().last().unwrap().clone();
    let EntityKind::Light(t) = &last.kind else { panic!("not a light") };
    assert_eq!((t.kind, t.position.x, t.target.y), (LightKind::Area, 3.0, 8.0));
    s.script("arealight\n7,7\n7,0\n").unwrap();
    let last = s.doc().unwrap().model.iter().last().unwrap().clone();
    assert!(matches!(&last.kind, EntityKind::Light(t) if t.kind == LightKind::Area));
    // Changed and listed.
    s.execute("light.set", &json!({"handles": [a.hex()], "width": 0.3, "length": 2.4})).unwrap();
    let l = lights_of(&s, &[a]).pop().unwrap();
    assert_eq!((l.width, l.length), (0.3, 2.4));
    let list = s.execute("lightlist", &json!({})).unwrap();
    let first = &list["lights"][0];
    assert_eq!((first["kind"].clone(), first["width"].clone(), first["length"].clone()), (json!("area"), json!(0.3), json!(2.4)));
    // Sizes that aren't sizes: refused, saying why; nothing changes.
    for bad in [json!(0), json!(-1), json!(1e300), json!("wide")] {
        for key in ["width", "length"] {
            let e = s.execute("light", &json!({"kind": "area", "position": [0, 0, 3], key: bad.clone()})).unwrap_err();
            assert!(e.to_string().contains(key), "{key} {bad}: {e}");
            assert!(s.execute("light.set", &json!({"handles": [a.hex()], key: bad.clone()})).is_err());
        }
    }
    assert_eq!(lights_of(&s, &[a]).pop().map(|l| (l.width, l.length)), Some((0.3, 2.4)));
    // Rotated with the drawing: the panel turns with it.
    s.execute("rotate", &json!({"handles": [a.hex()], "base": [1, 2], "angle": 90})).unwrap();
    let turned = lights_of(&s, &[a]).pop().unwrap();
    assert!((turned.area_axes().0.y.abs() - 1.0).abs() < 1e-9, "{:?}", turned.area_axes());
    // Kept by every file format.
    let want = lights_of(&s, &[a]).pop().unwrap();
    let d = s.doc().unwrap().clone();
    for name in ["x.dxf", "x.dwg", "x.cdy"] {
        let back = cadaddy_io::read(&cadaddy_io::write(&d, name).unwrap(), name).unwrap();
        let got: Vec<_> = back.model.iter().filter_map(|e| if let EntityKind::Light(l) = &e.kind { Some(l.clone()) } else { None }).collect();
        assert_eq!(got.len(), 4, "{name}");
        let l = &got[0];
        assert_eq!((l.kind, l.width, l.length, l.intensity), (LightKind::Area, want.width, want.length, want.intensity), "{name}");
        assert!((l.twist - want.twist).abs() < 1e-9, "{name}: twist {} vs {}", l.twist, want.twist);
        assert!((l.position - want.position).len() < 1e-9 && (l.target - want.target).len() < 1e-9, "{name}");
    }
}

/// A DXF LIGHT with hostile area sizes reads as a safe area light, and a light type DXF doesn't
/// define reads as a point light that says what it was.
#[test]
fn hostile_light_files_read_safely() {
    let mut s = Session::new();
    s.execute("arealight", &json!({"position": [0, 0, 3], "name": "Panel"})).unwrap();
    s.execute("pointlight", &json!({"position": [1, 0, 3], "name": "Bulb"})).unwrap();
    let text = String::from_utf8(cadaddy_io::write(s.doc().unwrap(), "x.dxf").unwrap()).unwrap();
    // The panel's xdata sizes: none, negative, not a number, huge.
    for (w, l) in [("0.0", "-5.0"), ("nan", "1e300"), ("inf", "-inf")] {
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let at = lines.iter().position(|x| x.trim() == "AREALIGHT").unwrap();
        lines[at + 2] = w.into();
        lines[at + 4] = l.into();
        let back = cadaddy_io::read(lines.join("\n").as_bytes(), "x.dxf").unwrap();
        let panel =
            back.model.iter().find_map(|e| if let EntityKind::Light(l) = &e.kind { (l.name == "Panel").then(|| l.clone()) } else { None }).unwrap();
        assert_eq!(panel.kind, LightKind::Area);
        for v in [panel.width, panel.length] {
            assert!(v.is_finite() && v > 0.0 && v <= cadaddy_engine::doc::lighting::Light::MAX_SIZE, "{w} {l}: {v}");
        }
    }
    // Light type 7: a point light named for it.
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let bulb = lines.iter().position(|x| x.trim() == "Bulb").unwrap();
    let ty = lines.iter().skip(bulb).position(|x| x.trim() == "70").unwrap() + bulb;
    lines[ty + 1] = "7".into();
    let back = cadaddy_io::read(lines.join("\n").as_bytes(), "x.dxf").unwrap();
    let odd = back
        .model
        .iter()
        .find_map(|e| if let EntityKind::Light(l) = &e.kind { l.name.starts_with("Bulb").then(|| l.clone()) } else { None })
        .unwrap();
    assert_eq!((odd.kind, odd.name.as_str()), (LightKind::Point, "Bulb (light type 7)"));
}
