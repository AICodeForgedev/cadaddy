//! A box's circuit is its devices' circuits (Q6807).
//!
//! The router and `bim.atoms.build` tag each outlet box and its plaster ring with the circuit
//! and panel of the device the box was made for. Nothing tagged them again: a device's circuit
//! corrected afterwards (`bim.props.set`, an override), a device set into another box, a device
//! erased or a gang split left the box on the old circuit, and a gang of devices on two circuits
//! carried only its first device's. The raceway's fill, the panel tracing and the takeoff by
//! circuit read the box's tag. After every command:
//!
//! - **The devices in a box** are the devices that name it (`box`); its `devices` list (a gang)
//!   and `box_of` (its main device) follow them.
//! - **Its circuit and panel are theirs**: the set of its devices' circuits, each label once,
//!   joined by a comma and a space (`LP1-1, LP1-3`; a label's own poles keep their bare comma)
//!   and, for more than one, the same list in `circuits` (each its own label, as a homerun's
//!   pieces carry theirs). A device the prints give no circuit (a switch) is on the circuit of
//!   what it controls, as the build reads it.
//! - **A ring takes its box's.**
//! - **Nothing changes silently**: a tag that changes says what it was and why in its note.
//!
//! Only the boxes the command could have changed are looked at (the boxes of the devices it
//! changed, made or erased, and the boxes it changed itself): the cost follows the change.

use cadaddy_mepfix::key;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Entity, Handle};

use super::super::propfill::WithNote;
use super::ATOM_KEY;
use crate::Session;

/// The rule every change here cites.
pub(crate) const RULE: &str = "a box's circuit and panel tags are the circuits and panels of the devices in it; a ring takes its box's (Q6807)";
/// Most boxes looked at in one command, devices per box, labels per list.
const MAX_BOXES: usize = 200_000;
const MAX_MEMBERS: usize = 64;
const MAX_LABELS: usize = 64;

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

fn handles(t: &str) -> Vec<Handle> {
    t.split([',', ' ']).filter_map(|x| Handle::parse_hex(x.trim())).take(MAX_MEMBERS).collect()
}

fn hexes(hs: &[Handle]) -> String {
    hs.iter().map(|h| h.hex()).collect::<Vec<_>>().join(",")
}

fn is_box(ps: &Props) -> bool {
    text(ps, ATOM_KEY) == "box"
}

/// The box an element names as the one it is set in.
fn named_box(ps: &Props) -> Option<Handle> {
    Handle::parse_hex(text(ps, "box").trim())
}

/// The devices a box lists: its gang's (`devices`), else its own (`box_of`).
fn listed(ps: &Props) -> Vec<Handle> {
    let list = handles(&text(ps, "devices"));
    if list.is_empty() { handles(&text(ps, key::BOX_OF)) } else { list }
}

/// A label's sort key: its text with each run of digits as a number (`LP1-3` before `LP1-10`).
fn natural(s: &str) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut word = String::new();
    let mut num: Option<u64> = None;
    for ch in s.trim().chars().take(200) {
        match ch.to_digit(10) {
            Some(v) => num = Some(num.unwrap_or(0).saturating_mul(10).saturating_add(u64::from(v))),
            None => {
                if let Some(n) = num.take() {
                    out.push((std::mem::take(&mut word), n));
                }
                word.extend(ch.to_lowercase());
            }
        }
    }
    out.push((word, num.unwrap_or(0)));
    out
}

/// Labels as one list: each once (case aside), in natural order, joined by a comma and a space.
fn joined(labels: impl IntoIterator<Item = String>) -> (String, usize) {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut list: Vec<String> = Vec::new();
    for l in labels {
        let l = l.trim().to_string();
        if l.is_empty() || list.len() >= MAX_LABELS || !seen.insert(l.to_ascii_uppercase()) {
            continue;
        }
        list.push(l);
    }
    list.sort_by_key(|l| natural(l));
    (list.join(", "), list.len())
}

/// A device's circuit: its own, else the circuit most of what it controls is on (a switch's
/// leg, as the build reads it).
fn circuit_of(d: &Drawing, ps: &Props) -> String {
    let own = text(ps, key::CIRCUIT);
    if !own.trim().is_empty() {
        return own.trim().to_string();
    }
    let controls = super::super::conduitroute::controls_of(ps);
    let circuits: HashMap<Handle, String> = controls
        .iter()
        .filter_map(|h| Some((*h, text(&props::read(&d.model.get(*h)?.common.xdata), key::CIRCUIT))))
        .filter(|(_, c)| !c.trim().is_empty())
        .collect();
    super::super::conduitroute::controlled_circuit(&controls, &circuits).unwrap_or_default()
}

/// Set (or take off) one derived tag; true when it changed. A changed tag's note says what it
/// was and why.
fn retag(ps: &mut Props, key: &str, value: &str, why: &str) -> bool {
    let old = text(ps, key);
    if old.trim() == value.trim() {
        return false;
    }
    if value.trim().is_empty() {
        return ps.remove(key).is_some();
    }
    let was = if old.trim().is_empty() { String::new() } else { format!(" (was {})", old.trim()) };
    ps.set(key, Prop::new(value, Source::computed()).with_note(&format!("{why}{was}: {RULE}")))
}

/// What one box's tags are, from its devices: (circuit, panel, how many circuits).
fn tags_of(d: &Drawing, members: &[Handle]) -> (String, String, usize) {
    let stores: Vec<Props> = members.iter().filter_map(|h| d.model.get(*h)).map(|e| props::read(&e.common.xdata)).collect();
    let (circuit, n) = joined(stores.iter().map(|p| circuit_of(d, p)));
    let (panel, _) = joined(stores.iter().map(|p| text(p, key::PANEL)));
    (circuit, panel, n)
}

/// The new stores of box `bh` and its rings, its devices being `members` (none: left alone).
fn derive(d: &Drawing, bh: Handle, be: &Entity, members: &[Handle], out: &mut Vec<(Handle, Props)>) -> bool {
    let before = props::read(&be.common.xdata);
    let mut ps = before.clone();
    // Its list follows the devices that name it.
    if listed(&ps) != members {
        let main = handles(&text(&ps, key::BOX_OF)).first().copied().filter(|h| members.contains(h)).or_else(|| members.first().copied());
        if let Some(m) = main {
            ps.set(key::BOX_OF, Prop::new(m.hex(), Source::computed()));
        }
        if members.len() > 1 {
            ps.set("devices", Prop::new(hexes(members), Source::computed()).with_note(&format!("the devices that name it: {RULE}")));
        } else {
            ps.remove("devices");
        }
    }
    let (circuit, panel, n) = tags_of(d, members);
    let why = "the circuits of the devices in it";
    retag(&mut ps, key::CIRCUIT, &circuit, why);
    retag(&mut ps, "circuits", if n > 1 { &circuit } else { "" }, why);
    retag(&mut ps, key::PANEL, &panel, "the panels of the devices in it");
    let changed = ps != before;
    // Its rings: the pieces it connects to that are rings (and name it).
    for rh in super::connects_of(be) {
        let Some(re) = d.model.get(rh) else { continue };
        let rp0 = props::read(&re.common.xdata);
        if text(&rp0, ATOM_KEY) != "ring" || !super::connects_of(re).contains(&bh) {
            continue;
        }
        let mut rp = rp0.clone();
        let why = "its box's";
        for k in ["circuit", "circuits", "panel"] {
            retag(&mut rp, k, &text(&ps, k), why);
        }
        if rp != rp0 {
            out.push((rh, rp));
        }
    }
    if changed {
        out.push((bh, ps));
    }
    changed
}

/// The boxes a command could have changed the tags of: the boxes the devices it made, changed or
/// erased name (before and after), and the boxes it made or changed itself.
fn boxes_touched(before: &Drawing, d: &Drawing) -> (BTreeSet<Handle>, BTreeSet<Handle>) {
    let (added, modified, erased) = before.model.changes(&d.model);
    let mut boxes: BTreeSet<Handle> = BTreeSet::new();
    // Elements that may have newly come to name a box.
    let mut namers: BTreeSet<Handle> = BTreeSet::new();
    let mut look = |e: &Entity, now: bool, boxes: &mut BTreeSet<Handle>| {
        let ps = props::read(&e.common.xdata);
        if is_box(&ps) {
            if now {
                boxes.insert(e.handle);
            }
            return;
        }
        match text(&ps, ATOM_KEY).as_str() {
            // A ring: its box (a person retagged the ring).
            "ring" => boxes.extend(super::connects_of(e).into_iter().take(4)),
            "" => {
                if let Some(b) = named_box(&ps) {
                    boxes.insert(b);
                    if now {
                        namers.insert(e.handle);
                    }
                }
            }
            _ => {}
        }
    };
    for h in added.iter().chain(&modified) {
        if boxes.len() >= MAX_BOXES {
            break;
        }
        if let Some(e) = d.model.get(*h) {
            look(e, true, &mut boxes);
        }
    }
    for h in modified.iter().chain(&erased) {
        if boxes.len() >= MAX_BOXES {
            break;
        }
        if let Some(e) = before.model.get(*h) {
            look(e, false, &mut boxes);
        }
    }
    (boxes, namers)
}

/// The changes for the boxes `boxes` of drawing `d`: the devices in each are the ones it lists
/// and the elements in `namers` that name it, of those the ones that name it now.
fn plan(d: &Drawing, boxes: &BTreeSet<Handle>, namers: &BTreeSet<Handle>) -> (Vec<(Handle, Props)>, usize) {
    let mut naming: HashMap<Handle, Vec<Handle>> = HashMap::new();
    for h in namers {
        if let Some(b) = d.model.get(*h).and_then(|e| named_box(&props::read(&e.common.xdata))) {
            naming.entry(b).or_default().push(*h);
        }
    }
    let mut out = Vec::new();
    let mut n = 0;
    for bh in boxes.iter().take(MAX_BOXES) {
        let Some(be) = d.model.get(*bh) else { continue };
        let bps = props::read(&be.common.xdata);
        if !is_box(&bps) {
            continue;
        }
        let mut members: Vec<Handle> = Vec::new();
        for h in listed(&bps).into_iter().chain(naming.get(bh).into_iter().flatten().copied()) {
            if members.len() >= MAX_MEMBERS || members.contains(&h) {
                continue;
            }
            let names_it = d.model.get(h).is_some_and(|e| named_box(&props::read(&e.common.xdata)) == Some(*bh));
            if names_it {
                members.push(h);
            }
        }
        // A box no device names (a junction box, a copy's box the routing has not given its
        // device yet, one whose devices were all erased): left as it is.
        if members.is_empty() {
            continue;
        }
        if derive(d, *bh, be, &members, &mut out) {
            n += 1;
        }
    }
    (out, n)
}

fn apply(d: &mut Drawing, changes: Vec<(Handle, Props)>) {
    for (h, ps) in changes {
        let _ = d.modify_entity(h, |e| e.common.xdata = props::write(&e.common.xdata, &ps).into());
    }
}

/// After a command: the boxes it could have changed take their devices' tags (module doc).
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    let mid = st.doc.clone();
    let (boxes, namers) = boxes_touched(before, &mid);
    if boxes.is_empty() {
        return;
    }
    let (changes, n) = plan(&mid, &boxes, &namers);
    if changes.is_empty() {
        return;
    }
    // A command that wrote the count index itself (a build) is not followed by the index's
    // update by what changed: the retagged boxes are taken into it here.
    let wrote_index = match (before.embedded.get(super::INDEX_FILE), mid.embedded.get(super::INDEX_FILE)) {
        (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
        (None, Some(_)) => true,
        _ => false,
    };
    let Ok(d) = s.doc_mut() else { return };
    apply(d, changes);
    if wrote_index && let Some(ix) = super::changed_index(&mid, d) {
        super::store_live(d, ix);
    }
    if n > 0 {
        s.echo(format!("{n} box(es) took the circuits of the devices in them"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_join_once_in_natural_order() {
        let (t, n) = joined(["LP1-10".to_string(), "LP1-3".into(), "lp1-3".into(), " ".into(), "LP1-1,3".into()]);
        assert_eq!(t, "LP1-1,3, LP1-3, LP1-10");
        assert_eq!(n, 3);
    }

    #[test]
    fn a_retag_says_what_it_was() {
        let mut ps = Props::default();
        assert!(retag(&mut ps, "circuit", "LP1-1", "why"));
        assert!(!retag(&mut ps, "circuit", "LP1-1", "why"));
        assert!(retag(&mut ps, "circuit", "LP1-1, LP1-3", "why"));
        let p = ps.get("circuit").cloned().unwrap_or_else(|| Prop::new("", Source::computed()));
        assert!(p.note.as_deref().is_some_and(|n| n.contains("was LP1-1")), "{p:?}");
        assert!(retag(&mut ps, "circuit", "", "why"));
        assert!(ps.get("circuit").is_none());
    }
}
