//! Q6848: a piece re-typed is bought as its new type. `bim.atoms.edit {type}` (and
//! `bim.props.set` of `type`) gives a piece its new type's item, item source and stock length, as
//! if it had been laid with that type; a stick re-typed takes its own fittings with it, a
//! coupling to a piece still of the old type becoming a combination coupling. The count index,
//! the takeoff and the BOM (all by item) follow.

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Props};
use serde_json::{Value, json};

use super::mepatoms::building;

fn count(s: &mut Session, q: Value) -> Value {
    s.execute("bim.count", &q).expect("count")
}

fn props_of(s: &Session, h: &str) -> Props {
    let d = s.doc().expect("doc");
    let e = d.model.iter().find(|e| e.handle.hex() == h).expect("the piece");
    props::read(&e.common.xdata)
}

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(|p| p.text()).unwrap_or_default()
}

/// The 1" run's sticks, from its start along it.
fn sticks(s: &Session) -> Vec<String> {
    let d = s.doc().expect("doc");
    let mut v: Vec<(f64, String)> = d
        .model
        .iter()
        .filter_map(|e| {
            let ps = props::read(&e.common.xdata);
            (text(&ps, "atom") == "conduit" && text(&ps, "size") == "1\"").then(|| {
                let x = text(&ps, "start").split(',').next().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
                (x, e.handle.hex())
            })
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, h)| h).collect()
}

fn items(s: &mut Session, kind: &str, size: &str) -> Vec<(String, u64)> {
    let r = count(s, json!({"kind": kind, "size": size, "group_by": "item"}));
    let mut v: Vec<(String, u64)> = r["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| (g["item"].as_str().unwrap_or_default().to_string(), g["count"].as_u64().unwrap_or(0)))
        .collect();
    v.sort();
    v
}

#[test]
fn a_stick_re_typed_takes_its_new_types_item_and_its_fittings_follow() {
    let mut s = building(None);
    let run = sticks(&s);
    assert_eq!(run.len(), 4, "the 37' run of 1\" EMT is four sticks");
    assert_eq!(count(&mut s, json!({"kind": "conduit", "size": "1\"", "item": "EMT conduit"}))["count"], json!(4));
    let laid_source = props_of(&s, &run[0]).get("item").map(|p| p.source.clone());

    // Every stick re-typed to PVC: each is a PVC conduit, cited to the PVC rule.
    for (i, h) in run.iter().enumerate() {
        let e = s.execute("bim.atoms.edit", &json!({"handle": h, "type": "PVC"})).expect("re-type");
        assert_eq!(e["before"]["item"], json!("EMT conduit"), "{e}");
        assert_eq!(e["after"]["item"], json!("PVC conduit"), "{e}");
        assert_eq!(e["after"]["type"], json!("PVC"), "{e}");
        assert!(e["followed"].as_array().is_some_and(|f| !f.is_empty()), "stick {i}'s fittings follow it: {e}");
    }
    let ps = props_of(&s, &run[0]);
    assert_eq!(text(&ps, "item"), "PVC conduit");
    assert_ne!(ps.get("item").map(|p| p.source.clone()), laid_source, "the item cites its new type's rule, not the old one's source");
    assert!(ps.get("item").and_then(|p| p.note.clone()).is_some_and(|n| n.contains("EMT")), "the note says what it was");
    // The index (and so the takeoff and BOM) buy PVC now, and agree with a recount.
    let pvc = count(&mut s, json!({"kind": "conduit", "size": "1\"", "item": "PVC conduit", "verify": true}));
    assert_eq!(pvc["count"], json!(4), "{pvc}");
    assert_eq!(pvc["length_ft"], json!(37.0), "{pvc}");
    assert_eq!(pvc["verify"]["matches"], json!(true), "{pvc}");
    assert_eq!(count(&mut s, json!({"kind": "conduit", "size": "1\"", "item": "EMT conduit"}))["count"], json!(0));
    assert_eq!(items(&mut s, "coupling", "1\""), vec![("PVC coupling".to_string(), 3)], "the joints between PVC sticks");
    assert_eq!(items(&mut s, "connector", "1\""), vec![("PVC terminal adapter".to_string(), 2)], "the ends");
    assert_eq!(count(&mut s, json!({"verify": true}))["verify"]["matches"], json!(true));

    // The second stick back to EMT: its two couplings to PVC sticks are transitions.
    let e = s.execute("bim.atoms.edit", &json!({"handle": run[1], "type": "emt"})).expect("re-type back");
    assert_eq!(e["after"]["type"], json!("EMT"), "written as the rules name it: {e}");
    assert_eq!(e["after"]["item"], json!("EMT conduit"), "{e}");
    assert_eq!(items(&mut s, "coupling", "1\""), vec![("PVC coupling".to_string(), 1), ("PVC to EMT combination coupling".to_string(), 2)], "{e}");
    // And to PVC again: plain couplings again.
    s.execute("bim.atoms.edit", &json!({"handle": run[1], "type": "PVC"})).expect("re-type again");
    assert_eq!(items(&mut s, "coupling", "1\""), vec![("PVC coupling".to_string(), 3)]);
    assert_eq!(count(&mut s, json!({"verify": true}))["verify"]["matches"], json!(true));

    // The takeoff lists what is bought now.
    let t = s.execute("bim.takeoff", &json!({})).expect("takeoff");
    let has = |item: &str| t.to_string().contains(&format!("\"{item}\""));
    assert!(has("PVC conduit") && has("PVC coupling") && has("PVC terminal adapter"), "{t}");

    // A type the rules know no raceway or cable of is refused, nothing changed.
    assert!(s.execute("bim.atoms.edit", &json!({"handle": run[0], "type": "Unobtainium"})).is_err());
    assert_eq!(text(&props_of(&s, &run[0]), "item"), "PVC conduit");
}

#[test]
fn a_piece_re_typed_by_its_properties_takes_its_new_types_item() {
    let mut s = building(None);
    let run = sticks(&s);
    let h = run.first().expect("a stick").clone();
    s.execute("bim.props.set", &json!({"handle": h, "key": "type", "value": "RMC"})).expect("set type");
    let ps = props_of(&s, &h);
    assert_eq!((text(&ps, "type").as_str(), text(&ps, "item").as_str()), ("RMC", "RMC conduit"));
    let r = count(&mut s, json!({"kind": "conduit", "item": "RMC conduit", "verify": true}));
    assert_eq!(r["count"], json!(1), "{r}");
    assert_eq!(r["verify"]["matches"], json!(true), "{r}");
}
