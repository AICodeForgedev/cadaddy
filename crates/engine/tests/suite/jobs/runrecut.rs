//! Q6926 fix-run-recut-remakes-erased-legs: a run cut again lays only its current sticks. A
//! stick erased by hand stays erased when the pieces are cut again from the stored routing
//! (another run laid again by name, a run added, the whole model routed again): no conduit,
//! strap or fitting comes back on its line, under a new handle or any other. A stick put back
//! on the line (a copy, OOPS) makes the leg the run's again; a run laid again by name is laid
//! whole.

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

use crate::boxfollow::routed_room;

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn text(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn run_base(run: &str) -> &str {
    run.rsplit_once('#').map_or(run, |(b, _)| b)
}

/// A body of 8-sided tubes as its centreline legs (each tube's two ring centres).
fn legs(e: &Entity) -> Vec<(Vec3, Vec3)> {
    let EntityKind::Mesh(m) = &e.kind else { return Vec::new() };
    let ring = |vs: &[Vec3]| vs.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, v| a + *v) * (1.0 / vs.len().max(1) as f64);
    m.vertices.chunks(16).filter(|c| c.len() == 16).map(|c| (ring(&c[..8]), ring(&c[8..]))).collect()
}

fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 1e-18 { ((p - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + d * t)).len()
}

/// A stick: its handle and its centreline's legs.
type Stick = (Handle, Vec<(Vec3, Vec3)>);

/// The home run's three sticks in order from the room's box to the panel, and the run's name.
fn home_sticks(d: &Drawing) -> (Vec<Stick>, String) {
    let (sticks, run) = home_sticks_or_two(d);
    assert_eq!(sticks.len(), 3, "the home run is three sticks: {sticks:?}");
    (sticks, run)
}

/// The home run's sticks as they stand (two after an erase), in handle order.
fn home_sticks_or_two(d: &Drawing) -> (Vec<Stick>, String) {
    let mut sticks: Vec<(Handle, Vec<(Vec3, Vec3)>, String)> = d
        .model
        .iter()
        .filter(|e| text(&ps(e), "atom") == "conduit" && text(&ps(e), "run").contains("home"))
        .map(|e| (e.handle, legs(e), text(&ps(e), "run")))
        .filter(|s| !s.1.is_empty())
        .collect();
    sticks.sort_by_key(|s| s.0);
    let run = sticks.first().map(|s| run_base(&s.2).to_string()).unwrap_or_default();
    (sticks.into_iter().map(|(h, l, _)| (h, l)).collect(), run)
}

fn moved(line: &[(Vec3, Vec3)], by: Vec3) -> Vec<(Vec3, Vec3)> {
    line.iter().map(|(a, b)| (*a + by, *b + by)).collect()
}

fn to_line(p: Vec3, line: &[(Vec3, Vec3)]) -> f64 {
    line.iter().map(|(a, b)| to_segment(p, *a, *b)).fold(f64::INFINITY, f64::min)
}

/// The pieces of the electrical model lying along `line` (every point of their centreline, or
/// their middle, within an inch of it): `kind handle` each.
fn on_line(d: &Drawing, line: &[(Vec3, Vec3)]) -> Vec<String> {
    let (Some(a), Some(b)) = (line.first().map(|l| l.0), line.last().map(|l| l.1)) else { return Vec::new() };
    d.model
        .iter()
        .filter_map(|e| {
            let p = ps(e);
            let kind = text(&p, "atom");
            if kind.is_empty() || kind == "wire" {
                return None;
            }
            let l = legs(e);
            let along = if !l.is_empty() && matches!(kind.as_str(), "conduit" | "cable") {
                l.iter().all(|(x, y)| to_line(*x, line) < 1.0 && to_line(*y, line) < 1.0)
            } else {
                let EntityKind::Mesh(m) = &e.kind else { return None };
                if m.vertices.is_empty() {
                    return None;
                }
                let c = m.vertices.iter().fold(Vec3::new(0.0, 0.0, 0.0), |s, v| s + *v) * (1.0 / m.vertices.len() as f64);
                // Inside the leg, away from its ends (a coupling at a joint belongs to both).
                to_line(c, line) < 1.0 && (c - a).len() > 2.0 && (c - b).len() > 2.0
            };
            along.then(|| format!("{kind} {}", e.handle.hex()))
        })
        .collect()
}

fn sticks_on(d: &Drawing, line: &[(Vec3, Vec3)]) -> usize {
    on_line(d, line).iter().filter(|s| s.starts_with("conduit ") || s.starts_with("cable ")).count()
}

/// The receptacles' own link (the other run of the room).
fn link_stick(d: &Drawing) -> String {
    d.model
        .iter()
        .find(|e| text(&ps(e), "atom") == "conduit" && !text(&ps(e), "run").contains("home"))
        .map(|e| e.handle.hex())
        .expect("the receptacles' link")
}

fn room() -> Session {
    routed_room(&[("receptacle", 8.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0)])
}

fn count(s: &mut Session) -> Value {
    s.execute("bim.count", &json!({"verify": true})).expect("count")
}

#[test]
fn an_erased_leg_stays_erased_when_another_run_is_laid_again() {
    // The finding's repro: a run A-B-C, B erased, A copied to a new leg D and given the run's
    // name, then another run laid again by name: the pieces are cut again from the stored
    // routing, and B's leg came back (a stick, its strap, with new handles).
    let mut s = room();
    let (sticks, run) = home_sticks(s.doc().expect("doc"));
    let (a, b, c) = (sticks[0].clone(), sticks[1].clone(), sticks[2].clone());
    assert!(!on_line(s.doc().expect("doc"), &b.1).is_empty(), "as built B's leg has its stick");
    s.execute("erase", &json!({"handles": [b.0.hex()]})).expect("erase");
    assert_eq!(sticks_on(s.doc().expect("doc"), &b.1), 0);
    let copy = s.execute("copy", &json!({"handles": [a.0.hex()], "delta": [0, -24, 0]})).expect("copy")["handles"][0]
        .as_str()
        .unwrap_or_default()
        .to_string();
    s.execute("bim.props.set", &json!({"handles": [copy], "key": "run", "value": format!("{run}#0")})).expect("run id");
    let link = link_stick(s.doc().expect("doc"));
    let r = s.execute("conduit.reroute_run", &json!({"handle": link, "reason": "test: the other run laid again"})).expect("reroute");
    let d = s.doc().expect("doc");
    // Nothing of the leg is laid again: no stick, strap or bend (the bend ERASE left on it goes
    // with the cut).
    assert_eq!(on_line(d, &b.1), Vec::<String>::new(), "nothing laid again on the erased leg: {r}");
    assert_eq!(r["erased_legs_left_out"]["sticks"], json!(1), "{r}");
    assert!(d.model.get(b.0).is_none(), "the erased stick is still gone");
    // A and C are the run's still, laid again where they were; the copy D stands as it was.
    assert_eq!(sticks_on(d, &a.1), 1, "A");
    assert_eq!(sticks_on(d, &c.1), 1, "C");
    let down = Vec3::new(0.0, -24.0, 0.0);
    assert_eq!(sticks_on(d, &moved(&a.1, down)), 1, "D");
    assert_eq!(count(&mut s)["verify"]["matches"], json!(true), "the count index is the model's");
}

#[test]
fn an_erased_leg_stays_erased_when_another_leg_is_edited_and_through_a_whole_reroute() {
    let mut s = room();
    let (sticks, _) = home_sticks(s.doc().expect("doc"));
    let b = sticks[1].clone();
    s.execute("erase", &json!({"handles": [b.0.hex()]})).expect("erase");
    // Another leg edited (moved and back): nothing is laid on B's line.
    let c = sticks[2].0.hex();
    s.execute("move", &json!({"handles": [c], "delta": [6, 0, 0]})).expect("move");
    s.execute("move", &json!({"handles": [c], "delta": [-6, 0, 0]})).expect("move back");
    assert_eq!(sticks_on(s.doc().expect("doc"), &b.1), 0);
    // The whole model routed again: the run comes out on the same path, its erased leg left out.
    let r = s.execute("conduit.reroute", &json!({})).expect("reroute");
    assert_eq!(on_line(s.doc().expect("doc"), &b.1), Vec::<String>::new(), "{r}");
    assert_eq!(r["erased_legs_left_out"]["sticks"], json!(1), "{r}");
    assert_eq!(count(&mut s)["verify"]["matches"], json!(true));
}

#[test]
fn a_leg_put_back_by_hand_is_the_runs_again() {
    // OOPS brings the erased stick back: the leg has its stick, so the next cut lays it.
    let mut s = room();
    let (sticks, _) = home_sticks(s.doc().expect("doc"));
    let b = sticks[1].clone();
    s.execute("erase", &json!({"handles": [b.0.hex()]})).expect("erase");
    s.execute("oops", &json!({})).expect("oops");
    assert!(s.doc().expect("doc").model.get(b.0).is_some(), "OOPS brought it back");
    let link = link_stick(s.doc().expect("doc"));
    let r = s.execute("conduit.reroute_run", &json!({"handle": link})).expect("reroute run");
    assert!(r.get("erased_legs_left_out").is_none(), "nothing is left out once a stick stands there: {r}");
    assert_eq!(sticks_on(s.doc().expect("doc"), &b.1), 1);
    assert!(!s.doc().expect("doc").embedded.contains_key("route/erased-legs.json"), "no leg is kept erased");
}

#[test]
fn a_run_laid_again_by_name_is_laid_whole() {
    // The person asked for this run: its old erasures go with its old path.
    let mut s = room();
    let (sticks, _) = home_sticks(s.doc().expect("doc"));
    let b = sticks[1].clone();
    s.execute("erase", &json!({"handles": [b.0.hex()]})).expect("erase");
    let r = s.execute("conduit.reroute_run", &json!({"handle": sticks[0].0.hex()})).expect("reroute run");
    assert!(r.get("erased_legs_left_out").is_none(), "{r}");
    let (now, _) = home_sticks_or_two(s.doc().expect("doc"));
    assert_eq!(now.len(), 3, "the run is whole again: {r}");
    assert!(!s.doc().expect("doc").embedded.contains_key("route/erased-legs.json"));
}

#[test]
fn a_recut_that_lays_the_runs_itself_keeps_no_leg_erased() {
    // A routing takes every stick away and lays it again: none of that is an erasure by hand.
    let mut s = room();
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    assert!(!s.doc().expect("doc").embedded.contains_key("route/erased-legs.json"));
    // And an erase undone takes its record back with it.
    let (sticks, _) = home_sticks(s.doc().expect("doc"));
    s.execute("erase", &json!({"handles": [sticks[1].0.hex()]})).expect("erase");
    assert!(s.doc().expect("doc").embedded.contains_key("route/erased-legs.json"), "the erased leg is kept");
    s.execute("undo", &json!({})).expect("undo");
    assert!(!s.doc().expect("doc").embedded.contains_key("route/erased-legs.json"));
    let r = s.execute("conduit.reroute", &json!({})).expect("reroute");
    let (now, _) = home_sticks_or_two(s.doc().expect("doc"));
    assert_eq!(now.len(), 3, "{r}");
}

#[test]
fn a_stick_copied_in_place_by_hand_stays_and_the_cut_lays_no_second_one_there() {
    // B copied where it stands and the original erased: the hand copy is the run's stick on that
    // leg; a re-cut keeps it and lays no build stick beside it.
    let mut s = room();
    let (sticks, _) = home_sticks(s.doc().expect("doc"));
    let b = sticks[1].clone();
    let copy =
        s.execute("copy", &json!({"handles": [b.0.hex()], "delta": [0, 0, 0]})).expect("copy")["handles"][0].as_str().unwrap_or_default().to_string();
    s.execute("erase", &json!({"handles": [b.0.hex()]})).expect("erase");
    let link = link_stick(s.doc().expect("doc"));
    let r = s.execute("conduit.reroute_run", &json!({"handle": link})).expect("reroute run");
    let d = s.doc().expect("doc");
    assert_eq!(sticks_on(d, &b.1), 1, "one stick on the leg: {r}");
    assert!(d.model.get(Handle::parse_hex(&copy).expect("hex")).is_some(), "the hand copy is kept");
    assert_eq!(count(&mut s)["verify"]["matches"], json!(true));
}
