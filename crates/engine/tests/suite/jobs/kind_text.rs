//! Q6211: kinds are a fixed list in the code (`cadaddy_mepfix::kind::Kind`), but what a model
//! stores and shows is unchanged. A named kind, a kind a legend row defines (`legend:<desc>`)
//! and a kind no code names, set on made-up elements, read back as the same text; a `.cdy` save of
//! the model opens and saves back byte for byte, its kinds unchanged; a device read with an
//! unknown kind is carried in its record and written back as it was.

use crate::helper::serial;
use cadaddy_engine::Session;
use cadaddy_engine::cmd::readers::ReadDevice;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use cadaddy_mepfix::kind::Kind;
use serde_json::{Value, json};

fn push(d: &mut Drawing, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = "A-WALL".into();
    d.model.push(e);
}

/// One 20' x 12' room of 6" walls (feet; the drawing is in inches).
fn built() -> Session {
    let mut d = Drawing::new_imperial();
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let o = [((0., 0.), (20., 0.)), ((20., 0.), (20., 12.)), ((20., 12.), (0., 12.)), ((0., 12.), (0., 0.))];
    let i = [((0.5, 0.5), (19.5, 0.5)), ((19.5, 0.5), (19.5, 11.5)), ((19.5, 11.5), (0.5, 11.5)), ((0.5, 11.5), (0.5, 0.5))];
    for (a, b) in o.into_iter().chain(i) {
        push(&mut d, EntityKind::Line(Line { a: p(a), b: p(b) }));
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Kind Text", None);
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// The three kinds: one the code names, one a legend row defines, one nothing names.
const KINDS: [&str; 3] = ["smoke_detector", "legend:night glow marker 24v", "Zz Unlisted Widget"];

/// A device holding `kind` as it is written (`element.add` tidies the kind it is given; a
/// property set keeps the text).
fn add(s: &mut Session, kind: &str, x: f64) -> String {
    let p = json!({"family": "device", "level": "L1", "at": [x * 12.0, 6.0 * 12.0], "kind": "device", "tag": "Q9"});
    let r = s.execute("element.add", &p).unwrap_or_else(|e| panic!("element.add {p}: {e}"));
    let h = r["element"]["handle"].as_str().expect("a handle").to_string();
    s.execute("bim.props.set", &json!({"handle": h, "key": "kind", "value": kind})).unwrap_or_else(|e| panic!("kind {kind}: {e}"));
    h
}

fn kinds_of(s: &mut Session, hs: &[String]) -> Vec<String> {
    let r = s.execute("bim.props.get", &json!({"handles": hs})).expect("props");
    let els = r["elements"].as_array().cloned().unwrap_or_default();
    hs.iter()
        .map(|h| {
            let e = els.iter().find(|e| e["handle"] == json!(h)).unwrap_or_else(|| panic!("{h} in {r}"));
            let k = &e["props"]["kind"];
            k.get("value").unwrap_or(k).as_str().unwrap_or_default().to_string()
        })
        .collect()
}

#[test]
fn kinds_named_legend_and_unknown_are_stored_and_shown_unchanged() {
    let _g = serial();
    let mut s = built();
    let hs: Vec<String> = KINDS.iter().enumerate().map(|(i, k)| add(&mut s, k, 3.0 + 4.0 * i as f64)).collect();
    assert_eq!(kinds_of(&mut s, &hs), KINDS);
    // Typed, each is the kind it should be.
    let typed: Vec<Kind> = KINDS.iter().map(|k| Kind::parse(k)).collect();
    assert_eq!(typed[0], Kind::SmokeDetector);
    assert_eq!(typed[1].legend_desc(), Some("night glow marker 24v"));
    assert!(matches!(typed[2], Kind::Other(_)) && typed[2].as_str() == KINDS[2]);
    // The finder sees all three as devices, and each one's own kind as it is.
    let f = s.execute("bim.props.find", &json!({"kind": "device", "limit": 100})).expect("find");
    let found: Vec<&Value> = f["elements"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    for h in &hs {
        assert!(found.iter().any(|e| e["handle"] == json!(h) && e["kind"] == json!("device")), "{h} in {f}");
    }

    // A .cdy save opens and saves back byte for byte, its kinds unchanged.
    let first = cadaddy_io::cdy::write_cdy(s.doc().expect("doc")).expect("save");
    let reopened = cadaddy_io::cdy::read_cdy(&first).expect("open");
    let second = cadaddy_io::cdy::write_cdy(&reopened).expect("save again");
    assert!(first == second, "a reopened model saves back as it was ({} vs {} bytes)", first.len(), second.len());
    let mut t = Session::empty();
    t.open_drawing(reopened, "Kind Text", None);
    assert_eq!(kinds_of(&mut t, &hs), KINDS);
}

#[test]
fn a_device_read_with_an_unknown_kind_is_written_back_as_it_was() {
    for kind in KINDS.iter().copied().chain(["", "plumbing fixture", "plumbing_fixture"]) {
        let j = json!({"tag": "Q9", "at": [1.0, 2.0], "kind": kind});
        let dv: ReadDevice = serde_json::from_value(j.clone()).expect("a device");
        assert_eq!(dv.kind.as_str(), kind);
        let back = serde_json::to_value(&dv).expect("json");
        if kind.is_empty() {
            assert!(back.get("kind").is_none(), "no kind is not written: {back}");
        } else {
            assert_eq!(back["kind"], json!(kind), "{back}");
        }
    }
    // Both spellings of a plumbing fixture stay apart (a finding, not merged here).
    assert_ne!(Kind::parse("plumbing fixture"), Kind::parse("plumbing_fixture"));
}
