//! Q6680: explicit per-copy feeder rows are the feed data. Two stacks of four copies of one
//! typical unit panel on four levels; source P1 (first floor, beside stack B) feeds stack A from
//! the bottom, source P2 (top floor, over stack A) feeds stack B from the top; the building spec
//! lists one feeder row per copy (each source's row into its stack's first copy, then a
//! copy-to-copy row up or down the stack). conduit.reroute {feeders: "all"} lays exactly those
//! rows: one feed into each copy. A grouped stack route laid for the typical panel before the rows
//! were written (by the nearest stacks: P1 up stack B, P2 down stack A) is not kept beside them,
//! and a typical-panel row left in the list lays no second route through copies the rows feed.
//! Made-up building only.

use std::collections::{BTreeMap, BTreeSet};

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use serde_json::{Value, json};

const LEVELS: [&str; 4] = ["L1", "L2", "L3", "L4"];

fn panel(tag: &str, level: &str, at: [f64; 2], fed_from: Option<&str>) -> Value {
    let mut p = json!({"tag": tag, "kind": "panel", "level": level, "min": [at[0] - 6.0, at[1] - 3.0], "max": [at[0] + 6.0, at[1] + 3.0],
        "height_ft": 3, "bottom_ft": 4});
    if let Some(f) = fed_from {
        p["properties"] = json!({"fed_from": f});
    }
    p
}

/// The feed as the rows give it: (from, to), sources first.
fn as_fed() -> Vec<(String, String)> {
    let mut v = vec![("P1".to_string(), "U-101".to_string()), ("P2".to_string(), "U-402".to_string())];
    for k in 1..4 {
        v.push((format!("U-{k}01"), format!("U-{}01", k + 1)));
        v.push((format!("U-{}02", 5 - k), format!("U-{}02", 4 - k)));
    }
    v
}

/// P1 beside stack B (x 3000) on the first floor, P2 over stack A (x 1000) on the top floor;
/// copies U-<level>01 (stack A) and U-<level>02 (stack B); `fed`: each copy's feed set on it.
fn equipment(fed: bool) -> Value {
    let from: BTreeMap<String, String> = as_fed().into_iter().map(|(a, b)| (b, a)).collect();
    let mut v = vec![panel("P1", "L1", [3100.0, 100.0], None), panel("P2", "L4", [900.0, 100.0], None)];
    for (k, level) in LEVELS.iter().enumerate() {
        for (stack, x) in [(1, 1000.0), (2, 3000.0)] {
            let tag = format!("U-{}0{stack}", k + 1);
            let f = if fed { from.get(&tag).map(String::as_str) } else { None };
            v.push(panel(&tag, level, [x, 600.0], f));
        }
    }
    Value::Array(v)
}

fn feeder(tag: &str, from: &str, to: &str, size: &str) -> Value {
    json!({"tag": tag, "from": from, "to": to, "sets": 1, "phases": 1, "size": size, "material": "cu", "neutrals": 1, "grounds": 1,
        "ground_size": "#8", "conduits": 1, "conduit_in": 1.25, "entry": "top", "source": format!("made-up feeder schedule; panel {from} schedule circuit 1")})
}

/// One row per copy: F6 from each source into its stack's first copy, F7 copy to copy.
fn copy_rows() -> Value {
    Value::Array(as_fed().iter().map(|(a, b)| feeder(if a.starts_with('P') { "F6" } else { "F7" }, a, b, "#2")).collect())
}

/// The typical panel's rows (one per source, `to` the typical panel).
fn typical_rows() -> Value {
    json!([feeder("F6", "P1", "U", "#2"), feeder("F6", "P2", "U", "#2")])
}

fn building(feeders: Value, fed: bool) -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Stacked Units", None);
    let levels: Vec<Value> = LEVELS
        .iter()
        .enumerate()
        .map(|(k, n)| json!({"name": n, "elevation_ft": 10 * k, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}))
        .collect();
    let spec = json!({
        "version": 1, "units_per_foot": 12, "levels": levels,
        "mep": {
            "systems": [{"name": "E-FEEDER", "layer": "E-FEEDER", "kind": "conduit", "size_in": [1.25, 0], "bottom_ft": 9}],
            "equipment": equipment(fed),
            "panel_schedules": [
                {"panel": "P1", "circuits": [{"number": "1", "description": "PANELBOARD U (4 UNITS)"}]},
                {"panel": "P2", "circuits": [{"number": "1", "description": "PANELBOARD U (4 UNITS)"}]},
                {"panel": "U", "typical_of": 8}
            ],
            "feeders": feeders
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s
}

/// The chains the spec's feeder runs lay (`feeder F7 U-101→U-201`).
fn chains(s: &mut Session) -> BTreeSet<String> {
    let sp = s.execute("bspec.get", &json!({})).expect("get")["spec"].clone();
    sp["mep"]["runs"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r["system"] == "E-FEEDER")
        .filter_map(|r| r["source_sheet"].as_str().map(str::to_string))
        .collect()
}

/// Every gear-to-gear link the chains lay, with repeats: (from, to).
fn links(chains: &BTreeSet<String>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for c in chains {
        let names: Vec<&str> = c.split_once(' ').map_or("", |x| x.1).split_once(' ').map_or("", |x| x.1).split('→').collect();
        for w in names.windows(2) {
            out.push((w[0].to_string(), w[1].to_string()));
        }
    }
    out
}

/// The copies with more than one raceway in, and the links laid that no row gives.
fn doubled(laid: &[(String, String)]) -> (Vec<String>, Vec<(String, String)>) {
    let mut into: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, b) in laid {
        *into.entry(b.as_str()).or_default() += 1;
    }
    let rows: BTreeSet<(String, String)> = as_fed().into_iter().collect();
    (into.into_iter().filter(|(_, n)| *n > 1).map(|(t, _)| t.to_string()).collect(), laid.iter().filter(|l| !rows.contains(*l)).cloned().collect())
}

fn assert_as_rows(s: &mut Session, what: &str) {
    let laid = chains(s);
    let l = links(&laid);
    let (twice, extra) = doubled(&l);
    eprintln!("{what}: {} chains, {} links, copies fed twice {twice:?}, links no row gives {extra:?}", laid.len(), l.len());
    assert!(twice.is_empty() && extra.is_empty(), "{what}: copies fed twice {twice:?}; links no row gives {extra:?}; laid {laid:#?}");
    let rows: BTreeSet<(String, String)> = as_fed().into_iter().collect();
    assert_eq!(l.iter().cloned().collect::<BTreeSet<_>>(), rows, "{what}: every row laid once: {laid:#?}");
    assert_eq!(l.len(), 8, "{what}: {laid:#?}");
}

#[test]
fn explicit_copy_rows_are_laid_once_each_one_feed_into_each_copy() {
    let mut s = building(copy_rows(), true);
    let r = s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("route all");
    eprintln!("conduit.reroute: {}", r["feeders"]);
    assert_as_rows(&mut s, "copy rows alone");
}

#[test]
fn a_grouped_stack_route_laid_before_the_copy_rows_is_not_kept_beside_them() {
    // The typical panel's rows routed first, before any feed was recorded: by the nearest stacks.
    let mut s = building(typical_rows(), false);
    s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("route the typical rows");
    let grouped = chains(&mut s);
    assert!(grouped.iter().any(|c| c.starts_with("feeder F6 P1→U-102")), "P1 took the stack beside it: {grouped:#?}");
    // Then one row per copy written in their place (and each copy's feed on it).
    s.execute("bspec.set", &json!({"spec": {"mep": {"feeders": copy_rows(), "equipment": equipment(true)}}})).expect("copy rows");
    let r = s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("route all");
    eprintln!("conduit.reroute: {}", r["feeders"]);
    assert_as_rows(&mut s, "after the copy rows replaced the typical rows");
    // The grouped route matched no row: counted off feed, never called drawn by hand.
    let f = &r["feeders"];
    assert!(f["off_feed_before"].as_u64().unwrap_or(0) >= 2, "{f}");
    assert_eq!(f["off_feed_after"], 0, "{f}");
    let text = f.to_string();
    assert!(!text.contains("drawn or entered by hand"), "{f}");
    // Followed: a second reroute finds nothing to change.
    let again = s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("again");
    assert_eq!((again["feeders"]["rerouted"].as_u64(), again["feeders"]["dropped"].as_u64()), (Some(0), Some(0)), "{again}");
    assert_as_rows(&mut s, "a second reroute");
}

#[test]
fn a_typical_row_left_beside_the_copy_rows_lays_no_second_route_through_them() {
    // The typical rows listed first: each leg still goes to the row naming its very copy.
    let mut rows = typical_rows();
    if let (Some(v), Some(t)) = (rows.as_array_mut(), copy_rows().as_array()) {
        v.extend(t.iter().cloned());
    }
    let mut s = building(rows, true);
    let r = s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("route all");
    eprintln!("conduit.reroute: {}", r["feeders"]);
    assert_as_rows(&mut s, "copy rows beside the typical rows");
    let again = s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("again");
    assert_eq!((again["feeders"]["rerouted"].as_u64(), again["feeders"]["dropped"].as_u64()), (Some(0), Some(0)), "{again}");
    assert_as_rows(&mut s, "a second reroute");
}
