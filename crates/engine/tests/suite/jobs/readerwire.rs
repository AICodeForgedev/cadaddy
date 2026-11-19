//! Q5128: end-to-end pipeline test — verifies that every reader command is reachable and
//! returns structured results through the engine's execute path.

use cadaddy_engine::Session;
use cadaddy_mepfix::printset as mep_printset;
use serde_json::json;

/// Every reader command is registered and findable.
#[test]
fn all_reader_commands_are_registered() {
    let expected = [
        "conduit.read",
        "gear.read",
        "prints.read_scan",
        "site.read",
        "mep.heights",
        "ducts.read",
        "pipes.read",
        "structure.read",
        "ceilings.read",
        "sprinklers.read",
        "trays.read",
        "walls.read",
        "ceilings.assemblies",
        "rfi.read",
        "mep.equipment.read",
        "mep.read_devices",
        "casework.read",
    ];
    for cmd in &expected {
        assert!(cadaddy_engine::cmd::find_by_id_or_alias(cmd).is_some(), "missing command: {cmd}",);
    }
}

/// The printset pipeline uses mepfix's project types (Phase 1 check).
#[test]
fn printset_uses_mepfix_types() {
    // create_from_truth needs a truth with sheets (from generate, not truth_for).
    let set = cadaddy_mepfix::generate(1).unwrap();
    let project = mep_printset::create_from_truth(&set.truth);
    assert!(!project.sheets.is_empty(), "project from generated truth has sheets");
    assert_eq!(project.schema, mep_printset::SCHEMA);
    // Verify the schema tag is the mepfix one, confirming Phase 1 delegation.
    assert_eq!(project.schema, "cadaddy-printset/1");
}

/// A reader command without an open project warns and guides; it never errors, so the rest
/// of a `run` goes on (Q5272).
#[test]
fn reader_without_project_warns_and_guides() {
    let mut s = Session::new();
    for cmd in [
        "conduit.read",
        "gear.read",
        "site.read",
        "structure.read",
        "ceilings.read",
        "sprinklers.read",
        "trays.read",
        "walls.read",
        "rfi.read",
        "mep.equipment.read",
    ] {
        let out = s.execute(cmd, &json!({})).unwrap_or_else(|e| panic!("{cmd} errored: {e}"));
        let w = out["warnings"][0].as_str().unwrap_or("");
        assert!(w.contains("printset.open") && w.contains("bim_job"), "{cmd} should guide: {out}");
        assert_eq!(out["sheets_read"], json!(0), "{cmd}");
    }
}

/// Q6797: `mep.read_devices` reads a seal's ring lettered one glyph per text, each glyph written
/// three times at its point (the PDF's hidden text and its copies), as no marks: the plan's two
/// switch marks are the only `S` devices, and the ring's `T` is none.
#[test]
fn read_devices_takes_no_mark_from_a_seals_letters() {
    use cadaddy_engine::doc::{EntityKind, Text};
    use cadaddy_engine::geom::Vec3;
    let mut s = Session::new();
    let mut add = |v: &str, x: f64, y: f64, rotation: f64| {
        s.add_entity(EntityKind::Text(Text {
            insert: Vec3::new(x, y, 0.0),
            align_pt: None,
            height: 4.0,
            value: v.into(),
            rotation,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        }))
        .unwrap();
    };
    add("S", 100.0, 100.0, 0.0);
    add("S", 300.0, 100.0, 0.0);
    let words = "REGISTERED DESIGNER";
    let n = words.chars().count();
    for (i, ch) in words.chars().enumerate().filter(|(_, c)| *c != ' ') {
        let a = std::f64::consts::PI * 0.9 - (i as f64) * (std::f64::consts::PI * 1.8 / n as f64);
        let (x, y) = (900.0 + 14.8 * a.cos(), 150.0 + 14.8 * a.sin());
        for rotation in [a - std::f64::consts::FRAC_PI_2, 0.0, 0.0] {
            add(&ch.to_string(), x, y, rotation);
        }
    }
    let out = s.execute("mep.read_devices", &json!({})).unwrap();
    assert_eq!(out["by_type"]["S"], json!(2), "{}", out["by_type"]);
    assert!(out["by_type"].get("T").is_none(), "{}", out["by_type"]);
}
