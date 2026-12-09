//! Overrides: the edits made to generated elements, kept as a layer of their own.
//!
//! A build (WALLGEN, `model.build`, a rule re-run after a new revision) generates elements from
//! the plan. What a person, an agent or an import then changes about them — a device moved, a
//! type changed, a stud verified in the field, a false detection deleted, a missing item added —
//! is not written into the generated geometry. It is an [`Override`] keyed to the element's stable
//! identity ([`ElementKey`]: what it was made as, on which level, from which plan object, and
//! where it stood), with the source area it was made in and a signature of that area's content.
//!
//! After every re-run the engine re-applies the overrides to the regenerated elements: kept where
//! the source area is unchanged ([`Status::Active`]), flagged where the new revision touches it
//! ([`Status::Review`]), and listed as [`Status::Orphaned`] when their element is gone. An
//! override is never dropped except by reverting it.
//!
//! The applied overrides of an element are marked in its XDATA ([`OVERRIDE_APP`], one `1000`
//! string per override id), so re-applying twice changes nothing.

use serde::{Deserialize, Serialize};

use crate::{Entity, Handle, RawTag};

/// The XDATA application name marking an element an override has been applied to.
pub const OVERRIDE_APP: &str = "CADADDY_OVERRIDE";
/// Most overrides one drawing keeps (hostile files: a bound on what a file makes the engine
/// walk, not on hand work). A large building finished by hand holds a record for every element a
/// person placed, moved, retyped or gave a property: 100,000 was reached by a four-storey model
/// with thousands of objects still to place (Q6844). This is far above the element count of any
/// one building model, so hand work never meets it; the file's own text caps (a part read is at
/// most 1 GiB) bound the memory a hostile store can take before this cap applies.
pub const MAX_OVERRIDES: usize = 4_000_000;
/// Longest note kept on an override, in characters.
pub const MAX_NOTE: usize = 2000;
/// The format version written; newer ones are refused.
pub const VERSION: u32 = 1;

/// Who made an override.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    /// A person, in CADaddy.
    #[default]
    User,
    /// An agent (MCP, the control channel, a script).
    Agent,
    /// An import (markups, a field package, shop drawings).
    Import,
}

impl Author {
    pub fn as_str(self) -> &'static str {
        match self {
            Author::User => "user",
            Author::Agent => "agent",
            Author::Import => "import",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "user" | "person" | "manual" => Some(Author::User),
            "agent" => Some(Author::Agent),
            "import" => Some(Author::Import),
            _ => None,
        }
    }
}

/// Where an override stands after the last re-run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Applied; its source area is as it was when the override was made.
    #[default]
    Active,
    /// Applied, but the drawing changed in its source area: someone should look at it.
    Review,
    /// Its element is gone from the regenerated model: listed, not applied.
    Orphaned,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::Review => "review",
            Status::Orphaned => "orphaned",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "active" | "kept" => Some(Status::Active),
            "review" | "flagged" => Some(Status::Review),
            "orphaned" | "orphan" => Some(Status::Orphaned),
            _ => None,
        }
    }
}

/// What an override does to its element.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Change {
    /// Moved by `delta` (drawing units).
    Move { delta: [f64; 3] },
    /// Given another BIM type mark (`before`: the mark it was generated with).
    Type { mark: String, before: Option<String> },
    /// Verified in the field (a stud, a device): the generated element stands as built.
    Verify,
    /// A false detection, deleted. `removed`: the element as it was when last deleted (to put it
    /// back on revert or hide).
    Delete { removed: Option<Box<Entity>> },
    /// A missing item, added: this object (drawn by hand, or imported).
    Add { entity: Box<Entity> },
    /// Properties set by a person ([`crate::props`], source `user`): put back on the element
    /// after every rebuild. `before`: what each key held when first set (none: no value), to put
    /// back on revert. `unset`: keys a person took off the element (Q6936), taken off again
    /// after every rebuild.
    Props {
        props: Vec<crate::props::Entry>,
        #[serde(default)]
        before: Vec<(String, Option<crate::props::Prop>)>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unset: Vec<String>,
    },
}

impl Change {
    pub fn kind(&self) -> &'static str {
        match self {
            Change::Move { .. } => "move",
            Change::Type { .. } => "type",
            Change::Verify => "verify",
            Change::Delete { .. } => "delete",
            Change::Add { .. } => "add",
            Change::Props { .. } => "props",
        }
    }
}

/// The stable identity of a generated element: what the build made it as, on which level, from
/// which plan object, and where it stood. The plan object's handle survives edits in place; a new
/// revision from another file gives new handles, and then the element is the nearest of its part
/// on its level.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementKey {
    pub part: String,
    pub level: String,
    /// The plan object's handle (hex).
    pub source: String,
    /// The element's centre in plan, as generated.
    pub at: [f64; 2],
}

/// One override.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Override {
    pub id: u32,
    pub author: Author,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub change: Change,
    /// The element it applies to; none for an added item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ElementKey>,
    /// The source area: `[min x, min y, max x, max y]` in plan.
    pub area: [f64; 4],
    /// A signature of the plan content in the source area when the override was made (or last
    /// accepted).
    pub area_sig: u64,
    #[serde(default)]
    pub status: Status,
    /// The element it is applied to now, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied: Option<Handle>,
}

impl Override {
    /// The display id, `OV-0001`.
    pub fn label(&self) -> String {
        label(self.id)
    }
}

/// The display id of override `id`.
pub fn label(id: u32) -> String {
    format!("OV-{id:04}")
}

/// Parse `OV-0001`, `ov-1` or `1`.
pub fn parse_label(s: &str) -> Option<u32> {
    let t = s.trim();
    let n = t.get(..3).filter(|p| p.eq_ignore_ascii_case("OV-")).map_or(t, |_| t.get(3..).unwrap_or(""));
    n.parse().ok()
}

/// A drawing's overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overrides {
    pub version: u32,
    /// The next id handed out (ids are never reused, so a revert can't be confused with a later
    /// override).
    pub next_id: u32,
    /// Hidden: not applied, so the model shows what the rules generate.
    #[serde(default)]
    pub hidden: bool,
    pub items: Vec<Override>,
}

impl Default for Overrides {
    fn default() -> Self {
        Overrides { version: VERSION, next_id: 1, hidden: false, items: Vec::new() }
    }
}

impl Overrides {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn get(&self, id: u32) -> Option<&Override> {
        self.items.iter().find(|o| o.id == id)
    }
    pub fn get_mut(&mut self, id: u32) -> Option<&mut Override> {
        self.items.iter_mut().find(|o| o.id == id)
    }
    /// Hand out the next id (`None` when the drawing holds too many overrides).
    pub fn take_id(&mut self) -> Option<u32> {
        if self.items.len() >= MAX_OVERRIDES {
            return None;
        }
        let id = self.next_id.max(1);
        self.next_id = id.checked_add(1)?;
        Some(id)
    }
    pub fn remove(&mut self, id: u32) -> Option<Override> {
        let at = self.items.iter().position(|o| o.id == id)?;
        Some(self.items.remove(at))
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Parse, refusing a newer version and capping what a hostile file holds: at most
    /// [`MAX_OVERRIDES`], notes cut to [`MAX_NOTE`], non-finite numbers cleared.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut o: Overrides = serde_json::from_str(text).map_err(|e| format!("overrides: {e}"))?;
        if o.version > VERSION {
            return Err(format!("overrides: version {} is newer than this CADaddy reads ({VERSION})", o.version));
        }
        o.items.truncate(MAX_OVERRIDES);
        let finite = |v: &mut f64| {
            if !v.is_finite() {
                *v = 0.0;
            }
        };
        for i in &mut o.items {
            if let Some(n) = &mut i.note {
                *n = n.chars().take(MAX_NOTE).collect();
            }
            i.area.iter_mut().for_each(finite);
            if let Some(t) = &mut i.target {
                t.at.iter_mut().for_each(finite);
            }
            if let Change::Move { delta } = &mut i.change {
                delta.iter_mut().for_each(finite);
            }
        }
        let top = o.items.iter().map(|i| i.id).max().unwrap_or(0);
        o.next_id = o.next_id.max(top.saturating_add(1)).max(1);
        Ok(o)
    }

    /// The store as one or more texts of about `budget` bytes each, for a file that caps how long
    /// one text may be (Q6774: a large hand-corrected model's store outgrew the reader's cap and
    /// every override was dropped at the next open). Each text is a whole store in the
    /// [`Overrides::to_json`] form holding a run of the items; a store that fits in `budget` is
    /// one text, exactly [`Overrides::to_json`]. An item longer than `max` on its own is an
    /// error: it couldn't be read back. [`Overrides::from_parts`] puts them together again.
    pub fn to_parts(&self, budget: usize, max: usize) -> Result<Vec<String>, String> {
        let head = |items: &str| format!(r#"{{"version":{},"next_id":{},"hidden":{},"items":[{items}]}}"#, self.version, self.next_id, self.hidden);
        // What a part costs besides its items.
        let fixed = head("").len();
        let mut parts = Vec::new();
        let mut run = String::new();
        for item in &self.items {
            let one = serde_json::to_string(item).map_err(|e| format!("overrides: {e}"))?;
            if fixed.saturating_add(one.len()) > max {
                return Err(format!(
                    "override {} is {} bytes, more than a file can hold ({max} bytes); it would be lost at the next open",
                    item.label(),
                    one.len()
                ));
            }
            if !run.is_empty() && fixed.saturating_add(run.len()).saturating_add(one.len()).saturating_add(1) > budget {
                parts.push(head(&run));
                run.clear();
            }
            if !run.is_empty() {
                run.push(',');
            }
            run.push_str(&one);
        }
        if !run.is_empty() || parts.is_empty() {
            parts.push(head(&run));
        }
        Ok(parts)
    }

    /// The store [`Overrides::to_parts`] wrote as `parts`, each read as [`Overrides::from_json`]
    /// reads it and their items put together in order (at most [`MAX_OVERRIDES`]). One part that
    /// doesn't read makes the whole store unreadable: half a store applied would look complete.
    pub fn from_parts<S: AsRef<str>>(parts: &[S]) -> Result<Self, String> {
        let mut all: Option<Overrides> = None;
        for p in parts {
            let o = Overrides::from_json(p.as_ref())?;
            match &mut all {
                None => all = Some(o),
                Some(a) => {
                    a.next_id = a.next_id.max(o.next_id);
                    a.hidden |= o.hidden;
                    let room = MAX_OVERRIDES.saturating_sub(a.items.len());
                    a.items.extend(o.items.into_iter().take(room));
                }
            }
        }
        all.ok_or_else(|| "overrides: no parts".to_string())
    }
}

/// The override ids applied to an element (from its XDATA).
pub fn applied_ids(xdata: &[RawTag]) -> Vec<u32> {
    let Some(at) = xdata.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(OVERRIDE_APP)) else {
        return Vec::new();
    };
    xdata.iter().skip(at + 1).take_while(|t| t.code != 1001).filter(|t| t.code == 1000).filter_map(|t| parse_label(&t.value)).collect()
}

/// `xdata` without the override marker.
fn strip_marker(xdata: &[RawTag]) -> Vec<RawTag> {
    let mut out = Vec::with_capacity(xdata.len());
    let mut skip = false;
    for t in xdata {
        if t.code == 1001 {
            skip = t.value.trim().eq_ignore_ascii_case(OVERRIDE_APP);
        }
        if !skip {
            out.push(t.clone());
        }
    }
    out
}

/// `xdata` with the override marker listing `ids` (none: no marker).
pub fn with_ids(xdata: &[RawTag], ids: &[u32]) -> Vec<RawTag> {
    let mut out = strip_marker(xdata);
    if !ids.is_empty() {
        out.push(RawTag { code: 1001, value: OVERRIDE_APP.into() });
        out.extend(ids.iter().map(|&i| RawTag { code: 1000, value: label(i) }));
    }
    out
}

/// `xdata` marked with override `id` too.
pub fn mark(xdata: &[RawTag], id: u32) -> Vec<RawTag> {
    let mut ids = applied_ids(xdata);
    if !ids.contains(&id) {
        ids.push(id);
    }
    with_ids(xdata, &ids)
}

/// `xdata` with override `id` taken off the marker.
pub fn unmark(xdata: &[RawTag], id: u32) -> Vec<RawTag> {
    let ids: Vec<u32> = applied_ids(xdata).into_iter().filter(|&i| i != id).collect();
    with_ids(xdata, &ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntityKind, Line};
    use cadaddy_geom::Vec3;

    fn sample() -> Overrides {
        let mut o = Overrides::default();
        let e = Entity::new(Handle(0x2A), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3 { x: 1.0, y: 0.0, z: 0.0 } }));
        for change in [
            Change::Move { delta: [12.0, 0.0, 0.0] },
            Change::Type { mark: "H".into(), before: Some("A".into()) },
            Change::Verify,
            Change::Delete { removed: None },
            Change::Add { entity: Box::new(e) },
        ] {
            let id = o.take_id().unwrap_or_default();
            o.items.push(Override {
                id,
                author: Author::Agent,
                note: Some("checked on the sample sheet".into()),
                target: Some(ElementKey { part: "device".into(), level: "L1".into(), source: "1F".into(), at: [1.0, 2.0] }),
                change,
                area: [0.0, 0.0, 10.0, 10.0],
                area_sig: 7,
                status: Status::Review,
                applied: Some(Handle(0x30)),
            });
        }
        o
    }

    #[test]
    fn json_round_trips_every_change() {
        let o = sample();
        let text = o.to_json().unwrap_or_default();
        assert!(text.contains("\"kind\":\"move\"") && text.contains("\"kind\":\"add\""), "{text}");
        let back = Overrides::from_json(&text).unwrap_or_default();
        assert_eq!(back, o);
        assert_eq!(back.items.iter().map(|i| i.change.kind()).collect::<Vec<_>>(), ["move", "type", "verify", "delete", "add"]);
    }

    #[test]
    fn hostile_json_is_capped_and_newer_versions_refused() {
        assert!(Overrides::from_json(r#"{"version":99,"next_id":1,"items":[]}"#).is_err());
        assert!(Overrides::from_json("not json").is_err());
        let mut o = sample();
        o.next_id = 0;
        if let Some(i) = o.items.first_mut() {
            i.note = Some("x".repeat(MAX_NOTE * 3));
        }
        let back = Overrides::from_json(&o.to_json().unwrap_or_default()).unwrap_or_default();
        assert_eq!(back.items.first().and_then(|i| i.note.as_ref()).map(|n| n.chars().count()), Some(MAX_NOTE));
        // Ids are never reused even when the file's counter is stale.
        assert_eq!(back.next_id, 6);
    }

    /// A store of `n` overrides, each carrying a note of `note` characters.
    fn many(n: usize, note: usize) -> Overrides {
        let mut o = Overrides::default();
        for k in 0..n {
            let id = o.take_id().unwrap_or_default();
            o.items.push(Override {
                id,
                author: Author::User,
                note: Some(format!("{k}:{}", "n".repeat(note))),
                change: Change::Move { delta: [k as f64 * 0.5, 1.0, 0.0] },
                target: Some(ElementKey { part: "wall".into(), level: "Level 2".into(), source: format!("{k:X}"), at: [k as f64, 3.25] }),
                area: [0.0, 0.0, 1.0, 1.0],
                area_sig: k as u64,
                status: Status::Active,
                applied: Some(Handle(k as u64 + 0x100)),
            });
        }
        o
    }

    #[test]
    fn a_store_that_fits_is_one_part_exactly_as_its_json() {
        for o in [Overrides::default(), sample(), Overrides { hidden: true, ..sample() }] {
            let parts = o.to_parts(1 << 20, 1 << 20).unwrap_or_default();
            assert_eq!(parts, [o.to_json().unwrap_or_default()]);
            assert_eq!(Overrides::from_parts(&parts).ok(), Some(o));
        }
    }

    #[test]
    fn a_large_store_splits_under_the_budget_and_reads_back_whole() {
        let o = many(500, 300);
        let whole = o.to_json().unwrap_or_default().len();
        let budget = 16 * 1024;
        let parts = o.to_parts(budget, 4 * budget).unwrap_or_default();
        assert!(parts.len() > 1 && parts.len() >= whole / budget, "{} parts for {whole} bytes", parts.len());
        assert!(parts.iter().all(|p| p.len() <= budget), "{:?}", parts.iter().map(String::len).max());
        // Each part is a store of its own, read the usual way.
        assert!(parts.iter().all(|p| Overrides::from_json(p).is_ok_and(|s| !s.items.is_empty())));
        let back = Overrides::from_parts(&parts).unwrap_or_default();
        assert_eq!(back, o);
        // The same store splits the same way every time (an unchanged part is the same bytes).
        assert_eq!(back.to_parts(budget, 4 * budget).unwrap_or_default(), parts);
    }

    #[test]
    fn an_item_too_long_for_one_part_is_refused_and_a_bad_part_spoils_the_store() {
        let o = many(3, 5000);
        // Longer than the budget: a part of its own.
        assert_eq!(o.to_parts(1000, 10_000).map(|p| p.len()), Ok(3));
        // Longer than a part may be at all: an error, not a part the reader would refuse.
        let e = o.to_parts(1000, 2000).err().unwrap_or_default();
        assert!(e.contains("OV-0001") && e.contains("lost"), "{e}");
        let mut parts = o.to_parts(1000, 10_000).unwrap_or_default();
        if let Some(p) = parts.get_mut(1) {
            p.truncate(p.len() / 2);
        }
        assert!(Overrides::from_parts(&parts).is_err());
        assert!(Overrides::from_parts::<String>(&[]).is_err());
    }

    #[test]
    fn a_store_past_a_hundred_thousand_reads_back_whole_and_hands_out_ids() {
        // Q6844: hand work on a large model stopped at 100,000 overrides.
        let mut o = many(150_000, 0);
        assert!(o.take_id().is_some_and(|id| id == 150_001), "an id past the old cap");
        let back = Overrides::from_json(&o.to_json().unwrap_or_default()).unwrap_or_default();
        assert_eq!(back.items.len(), 150_000);
        assert_eq!(back.next_id, 150_002);
    }

    #[test]
    fn merged_parts_keep_the_highest_counter_and_the_cap() {
        let a = many(2, 1);
        let mut b = many(4, 1);
        b.items.drain(..2);
        b.next_id = 40;
        let both = Overrides::from_parts(&[a.to_json().unwrap_or_default(), b.to_json().unwrap_or_default()]).unwrap_or_default();
        assert_eq!(both.items.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(both.next_id, 40);
    }

    #[test]
    fn markers_list_each_id_once_and_leave_other_xdata_alone() {
        let other = vec![RawTag { code: 1001, value: "OTHER_APP".into() }, RawTag { code: 1000, value: "keep".into() }];
        let x = mark(&mark(&mark(&other, 3), 9), 3);
        assert_eq!(applied_ids(&x), [3, 9]);
        assert_eq!(x.get(..2), Some(other.as_slice()));
        let x = unmark(&x, 3);
        assert_eq!(applied_ids(&x), [9]);
        assert_eq!(unmark(&x, 9), other);
        assert_eq!(parse_label("ov-0012"), Some(12));
        assert_eq!(parse_label("12"), Some(12));
        assert_eq!(parse_label("OV-x"), None);
        assert_eq!(label(12), "OV-0012");
    }
}
