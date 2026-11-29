//! Scheduled equipment the plans place (Q6313): the equipment a mechanical schedule lists
//! (`HEAT PUMP SCHEDULE`, `OUTDOOR AIR UNIT SCHEDULE`) and a plan of a level tags, built on that
//! level, a roof's on its curb or stand, each unit's refrigerant line set to the indoor unit its
//! schedule row pairs it with, and each electrical connection whose mark names a unit moved to
//! that unit (on its level, never in the room under it).
//!
//! The schedules are read off the mechanical sheets that aren't plans
//! ([`cadaddy_mepfix::equip_reader::read_tables`]); a row's tag is found on the mechanical plans
//! as its text (`OAU-2`), as its letters with its number printed by them (`HP` over `7`, a block
//! attribute or a text), and as each tag of a shared row (`FC/CU-2`: `FC-2` and `CU-2`). The
//! unit's footprint is the plan's outline within reach of its tag whose size agrees with the
//! schedule's size (else the usual size of its kind, rules data), never the tag's own bubble;
//! with no such outline a box of that size goes at the tag, said so. What it is by the documents
//! is on it (`STATUS` drawn / derived / inferred, `BASIS`): a curb or stand the documents don't
//! give is inferred from the trade practice rules (`M-ROOF-CURB`, `M-ROOF-STAND`), a line set
//! no plan routes from `M-REFRIG-LINESET`. Equipment already built (a typical room's stamped
//! unit, an exhaust fan) is never built twice. A scheduled tag no plan places is listed.
//!
//! A kind the schedule lists once for many units (a relief hood: one row, a hood over every
//! chase; rules data `equipment.every_tag_kinds`) is built at every place its tag is printed.

use super::printmep::SheetRef;
use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_mepfix::equip_reader::{self, Scheduled};
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, Made, MepEquipment, MepRun};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// Texts and outlines looked at on one plan, at most (hostile drawings).
const MAX_ITEMS: usize = 200_000;
/// Scheduled tags looked for, at most.
const MAX_SCHEDULED: usize = 2_000;
/// How far round its letters a tag's number may be printed, in text heights.
const NUMBER_REACH_H: f64 = 3.0;
/// How far from its tag a unit's outline may be: text heights, plus feet.
const OUTLINE_REACH_H: f64 = 6.0;
const OUTLINE_REACH_FT: f64 = 2.0;
/// An outline this many times the expected size either way (or less than its inverse) is not
/// the unit.
const SIZE_RATIO: f64 = 2.0;
/// An outline holding the tag and no bigger than this many text heights is the tag's bubble.
const BUBBLE_H: f64 = 8.0;
/// The system a line set is put on.
pub(crate) const REFRIGERANT: &str = "REFRIGERANT";
/// A line set's liquid line, beside its suction line (`REFRIGERANT`) (Q6751).
pub(crate) const REFRIGERANT_LIQUID: &str = "REFRIGERANT LIQUID";
/// The clear gap between a line set's two lines, inches.
const LINE_GAP_IN: f64 = 1.0;

/// One plan of a level to look for tags on: its sheet and its objects.
pub(crate) struct PlanIn<'a> {
    pub sheet: &'a SheetRef,
    pub drawing: &'a Drawing,
    /// Drawing units per foot the sheet's objects are in (a sheet left at paper size: its
    /// printed scale's), and the job's (what the reading is scaled to).
    pub sheet_upf: f64,
    pub upf: f64,
}

/// What [`read`] found.
#[derive(Default)]
pub(crate) struct Read {
    /// Each unit (and a roof unit's curb or stand), on its sheet's place in the drawing (the
    /// build registers it onto its level's plan with the rest of the sheet's reading): filled
    /// by [`Read::choose`].
    pub equipment: Vec<MepEquipment>,
    /// Each scheduled tag the plans print, with every place they print it, best first: a place
    /// with a unit's outline by the tag before one without (a duct's unit label on a floor
    /// plan is no unit), one whose outline agrees with the unit's size before one only a narrow
    /// unit's loose size allows (Q6752), then in plan order. Each place: the unit and its support.
    pub candidates: Vec<(String, Vec<Vec<MepEquipment>>)>,
    /// A kind built at every place its tag is printed (`equipment.every_tag_kinds`): each place's
    /// pieces, on its sheet's place in the drawing; [`Read::choose`] keeps those that fit.
    pub every: Vec<Vec<MepEquipment>>,
    /// Places of [`Read::every`] that fit no plan.
    pub every_not_placed: usize,
    /// Scheduled tags the plans print but no place of which fits a plan (with where).
    pub not_placeable: Vec<String>,
    /// Tables and scheduled rows read.
    pub tables: usize,
    pub scheduled: usize,
    /// Scheduled tags already built (left as they are).
    pub already: usize,
    /// Scheduled tags no plan places, with why.
    pub unplaced: Vec<(String, String)>,
    /// The schedules' rows (for [`type_built`]: the equipment built some other way that a row
    /// names).
    pub rows: Vec<Scheduled>,
    /// Equipment tags the plans print that no schedule row lists (letters a schedule uses, a
    /// number it doesn't), with the sheets.
    pub unscheduled: Vec<(String, String)>,
    /// The air device schedule's types ([`air_device_types`]).
    pub air_devices: Vec<cadaddy_walk3d::AirDeviceType>,
}

impl Read {
    /// Each tag's first place `fits` takes (it may move the pieces onto their level's plan; all
    /// of a place's pieces must fit), into [`Read::equipment`]; a tag none of whose places fits
    /// into [`Read::not_placeable`].
    pub(crate) fn choose(&mut self, mut fits: impl FnMut(&mut MepEquipment) -> bool) {
        for (tag, places) in std::mem::take(&mut self.candidates) {
            let mut sheets: Vec<String> = Vec::new();
            let mut done = false;
            for mut place in places {
                if place.iter_mut().all(&mut fits) {
                    self.equipment.extend(place);
                    done = true;
                    break;
                }
                if let Some(s) = place.first().and_then(|e| e.sources.get("sheet")) {
                    sheets.push(s.clone());
                }
            }
            if !done {
                self.not_placeable.push(format!("{tag} ({})", sheets.join(", ")));
            }
        }
        for mut place in std::mem::take(&mut self.every) {
            if place.iter_mut().all(&mut fits) {
                self.equipment.extend(place);
            } else {
                self.every_not_placed += 1;
            }
        }
    }

    pub(crate) fn report(&self) -> serde_json::Value {
        let mut by: BTreeMap<(String, String), usize> = BTreeMap::new();
        for e in &self.equipment {
            *by.entry((e.level.clone(), e.kind.clone())).or_default() += 1;
        }
        json!({
            "tables": self.tables,
            "scheduled": self.scheduled,
            "already_built": self.already,
            "built": by.iter().map(|((l, k), n)| json!({key::LEVEL: l, key::KIND: k, "count": n})).collect::<Vec<_>>(),
            "unplaced": self.unplaced.iter().take(50).map(|(t, why)| json!({"tag": t, "why": why})).collect::<Vec<_>>(),
            "not_placeable": self.not_placeable.iter().take(50).collect::<Vec<_>>(),
            "every_tag_not_placed": self.every_not_placed,
        })
    }
}

/// The tags one schedule row names: its tag, and each tag of a row two units share
/// (`FC/CU-2` → `FC-2`, `CU-2`: the indoor and outdoor sections of one split system).
pub(crate) fn tag_variants(tag: &str) -> Vec<String> {
    let t = cadaddy_walk3d::marks::bare_mark(tag).to_ascii_uppercase();
    if !t.contains('/') {
        return vec![t];
    }
    let parts: Vec<&str> = t.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
    let Some(last) = parts.last() else { return vec![t] };
    // The number the last part ends with (`-1`), which the parts with letters only share.
    let letters: String = last.chars().take_while(char::is_ascii_alphabetic).collect();
    let number = last.get(letters.len()..).unwrap_or("").to_string();
    let mut out: Vec<String> = parts
        .iter()
        .map(|p| if !number.is_empty() && p.chars().all(|c| c.is_ascii_alphabetic()) { format!("{p}{number}") } else { (*p).to_string() })
        .collect();
    out.dedup();
    out
}

/// A tag's letters and its number (`HP-7` → `HP`, `7`); none for a tag with no number.
fn split_tag(tag: &str) -> Option<(String, String)> {
    let letters: String = tag.chars().take_while(char::is_ascii_alphabetic).collect();
    let number = tag.get(letters.len()..)?.trim_start_matches(['-', ' ']).to_string();
    (!letters.is_empty() && !number.is_empty() && number.chars().all(|c| c.is_ascii_alphanumeric())).then_some((letters, number))
}

/// A text on a plan: its words, point and height.
pub(crate) struct Txt {
    pub value: String,
    pub at: [f64; 2],
    pub h: f64,
}

/// The plan's texts, block attributes too (a mark's tag is often its symbol's attribute).
pub(crate) fn plan_texts(d: &Drawing) -> Vec<Txt> {
    let mut out = Vec::new();
    let mut push = |v: &str, at: cadaddy_geom::Vec2, h: f64| {
        // A tag lettered in quotes or brackets is the mark inside them (Q6745).
        let v = cadaddy_walk3d::marks::bare_mark(v);
        if !v.is_empty() && at.is_finite() && h.is_finite() && h > 0.0 && out.len() < MAX_ITEMS {
            out.push(Txt { value: v.to_ascii_uppercase(), at: [at.x, at.y], h });
        }
    };
    for e in d.model.iter().take(MAX_ITEMS) {
        match &e.kind {
            EntityKind::Text(t) => push(&t.value, t.insert.xy(), t.height),
            EntityKind::MText(t) => push(&t.contents, t.insert.xy(), t.height),
            EntityKind::Insert(ins) => {
                for a in ins.attribs.iter().take(16) {
                    push(&a.text.value, a.text.insert.xy(), a.text.height);
                }
            }
            _ => {}
        }
    }
    out
}

/// The plan's outlines: the boxes of its closed polylines and of open ones of four corners or
/// more (a PDF's rectangle often comes unclosed).
pub(crate) fn plan_outlines(d: &Drawing) -> Vec<([f64; 2], [f64; 2])> {
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_ITEMS) {
        let EntityKind::LwPolyline(pl) = &e.kind else { continue };
        if pl.vertices.len() < 3 || (!pl.closed && pl.vertices.len() < 4) {
            continue;
        }
        let b = pl.vertices.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, v| {
            [b[0].min(v.p.x), b[1].min(v.p.y), b[2].max(v.p.x), b[3].max(v.p.y)]
        });
        if b.iter().all(|v| v.is_finite()) && b[2] > b[0] && b[3] > b[1] {
            out.push(([b[0], b[1]], [b[2], b[3]]));
        }
    }
    out
}

/// Where a tag is printed on a plan: its point (between its letters and number when they are
/// apart) and its text height. Its text whole first, else its letters with its number by them.
fn find_tag(texts: &[Txt], tag: &str) -> Option<([f64; 2], f64)> {
    find_tags(texts, tag).into_iter().next()
}

/// Every place a tag is printed ([`find_tag`]'s order: its text whole, then its letters with its
/// number by them).
pub(crate) fn find_tags(texts: &[Txt], tag: &str) -> Vec<([f64; 2], f64)> {
    let mut out: Vec<([f64; 2], f64)> = texts.iter().filter(|t| t.value == tag).map(|t| (t.at, t.h)).collect();
    // Then written with its separator another way (`RTU1`, `RTU 1` for the schedule's `RTU-1`,
    // and back, Q6702).
    let flat = squash(tag);
    if flat.chars().any(|c| c.is_ascii_alphabetic()) && flat.chars().any(|c| c.is_ascii_digit()) {
        out.extend(
            texts.iter().filter(|t| t.value != tag && t.value.split_whitespace().count() <= 2 && squash(&t.value) == flat).map(|t| (t.at, t.h)),
        );
    }
    let Some((letters, number)) = split_tag(tag) else { return out };
    out.extend(texts.iter().filter(|t| t.value == letters).filter_map(|t| {
        let reach = NUMBER_REACH_H * t.h;
        let n = texts
            .iter()
            .filter(|n| n.value == number)
            .map(|n| (((n.at[0] - t.at[0]).hypot(n.at[1] - t.at[1])), n))
            .filter(|(d, _)| *d <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))?
            .1;
        // The number nearest these letters, not another tag's letters.
        let nearer_other = texts
            .iter()
            .filter(|o| o.value == letters && !std::ptr::eq(*o, t))
            .any(|o| (o.at[0] - n.at[0]).hypot(o.at[1] - n.at[1]) < (t.at[0] - n.at[0]).hypot(t.at[1] - n.at[1]));
        (!nearer_other).then_some(([(t.at[0] + n.at[0]) / 2.0, (t.at[1] + n.at[1]) / 2.0], t.h))
    }));
    out
}

/// How far an outline's size is from `want` (feet, plan, either way round): the larger log
/// ratio of its sides; none past [`SIZE_RATIO`].
fn size_error(w: f64, h: f64, want: [f64; 2]) -> Option<f64> {
    if !(w > 0.0 && h > 0.0 && want[0] > 0.0 && want[1] > 0.0) {
        return None;
    }
    let err = |a: f64, b: f64| (a / b).ln().abs();
    let e = err(w, want[0]).max(err(h, want[1])).min(err(w, want[1]).max(err(h, want[0])));
    (e.is_finite() && e <= SIZE_RATIO.ln()).then_some(e)
}

/// How far an outline's short side may be from its kind's usual short side, either way, measured
/// against only that usual size.
const USUAL_SHORT_RATIO: f64 = 4.0;

/// [`size_error`] against a kind's usual size (rules data), which says how big a unit of that kind
/// runs more than its shape: its long side against the usual long side (within [`SIZE_RATIO`]),
/// its short side within [`USUAL_SHORT_RATIO`] of the usual short one and counted at half (a
/// side-discharge heat pump is a third as deep as it is wide where a top-discharge one is square,
/// Q6752); a sliver (a pipe's, a label's box) is still no unit.
fn usual_size_error(w: f64, h: f64, usual: [f64; 2]) -> Option<f64> {
    let (long, short) = (w.max(h), w.min(h));
    let (want_long, want_short) = (usual[0].max(usual[1]), usual[0].min(usual[1]));
    if !(short > 0.0 && want_short > 0.0) {
        return None;
    }
    let (el, es) = ((long / want_long).ln().abs(), (short / want_short).ln().abs());
    (el.is_finite() && es.is_finite() && el <= SIZE_RATIO.ln() && es <= USUAL_SHORT_RATIO.ln()).then_some(el.max(es / 2.0))
}

/// A unit's box of `size` (its two plan sides, drawing units) at the centre of its drawn outline,
/// its long side along the outline's long side (a square outline: the first side along x).
fn laid_in(lo: [f64; 2], hi: [f64; 2], size: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let (long, short) = (size[0].max(size[1]), size[0].min(size[1]));
    let (wx, wy) = if hi[0] - lo[0] >= hi[1] - lo[1] { (long, short) } else { (short, long) };
    ([c[0] - wx / 2.0, c[1] - wy / 2.0], [c[0] + wx / 2.0, c[1] + wy / 2.0])
}

/// Passes of [`swap_for_unmatched`], at most.
const SWAP_PASSES: usize = 4;

/// Two units side by side, each tag about as near the other's outline (Q6752): the best pairs
/// first leave one tag no outline when the other took its unit's. A tag left without one takes
/// an outline another tag holds when that tag has another free one (one it may take, overlapping
/// no other taken), so every unit drawn by its tag gets its outline. `cands` are (score, tag,
/// outline), best first; `outline_of` tag → outline and `taken` are the pairs so far.
fn swap_for_unmatched(
    cands: &[(f64, usize, usize)],
    outline_of: &mut BTreeMap<usize, usize>,
    taken: &mut BTreeSet<usize>,
    overlaps: &dyn Fn(usize, usize) -> bool,
) {
    let mut of_tag: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (_, fi, oi) in cands {
        of_tag.entry(*fi).or_default().push(*oi);
    }
    for _ in 0..SWAP_PASSES {
        let mut moved = false;
        for (fi, mine) in &of_tag {
            if outline_of.contains_key(fi) {
                continue;
            }
            for oi in mine {
                let Some(fj) = outline_of.iter().find(|(_, o)| *o == oi).map(|(f, _)| *f) else { continue };
                let free = |o: usize| o != *oi && !taken.contains(&o) && !overlaps(o, *oi) && !taken.iter().any(|t| t != oi && overlaps(*t, o));
                let Some(alt) = of_tag.get(&fj).and_then(|theirs| theirs.iter().copied().find(|o| free(*o))) else { continue };
                outline_of.insert(fj, alt);
                taken.insert(alt);
                outline_of.insert(*fi, *oi);
                moved = true;
                break;
            }
        }
        if !moved {
            break;
        }
    }
}

fn box_dist(p: [f64; 2], lo: [f64; 2], hi: [f64; 2]) -> f64 {
    let dx = (lo[0] - p[0]).max(0.0).max(p[0] - hi[0]);
    let dy = (lo[1] - p[1]).max(0.0).max(p[1] - hi[1]);
    dx.hypot(dy)
}

/// Whether a level is a roof (`Roof`, `R`, `HIGH ROOF`).
pub(crate) fn is_roof(level: &str) -> bool {
    let l = level.trim();
    l.eq_ignore_ascii_case("R") || cadaddy_walk3d::levels::canonical_level(l).is_some_and(|(_, k)| k == cadaddy_walk3d::levels::DatumKind::Roof)
}

/// The trade practice rule a unit's mounting comes from when the documents give none (Q6494).
pub(crate) const MOUNT_RULE: &str = "M-EQUIP-MOUNT";
/// The ceiling a ceiling-hung unit goes to when its level has none, feet.
const CEILING_FT: f64 = 8.0;

/// One mounting row of [`MOUNT_RULE`]: the kinds (and schedule words) it is for and where they go.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
struct MountRow {
    kinds: Vec<String>,
    words: Vec<String>,
    /// `above_ceiling` (bottom `gap_in` over the ceiling) or `floor` (bottom `bottom_in` over it).
    at: String,
    gap_in: f64,
    bottom_in: f64,
    height_in: f64,
    basis: String,
}

/// Where a unit sits by [`mounting`]: its bottom over its level's floor, its height when the
/// row gives one, and why (the rule, its row's reason and the numbers).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mount {
    pub bottom_ft: f64,
    pub height_ft: Option<f64>,
    pub basis: String,
}

/// Where a unit of `kind` goes when no schedule, submittal or plan note gives its height: the
/// first row of [`MOUNT_RULE`] naming its kind whose words (if it has any) `words` has (its
/// schedule's title, type and mounting words), with its level's (or room's) ceiling and its
/// printed height (feet, when the schedule gives one). None when no row names it: it stands on
/// the floor.
pub(crate) fn mounting(kind: &str, words: &str, ceiling_ft: f64, printed_ft: Option<f64>) -> Option<Mount> {
    let row = mount_row(kind, words)?;
    let inches = |v: f64| (v.is_finite() && v > 0.0).then_some(v / 12.0);
    let height_ft = printed_ft.filter(|h| h.is_finite() && *h > 0.0).or_else(|| inches(row.height_in));
    let ceiling = if ceiling_ft.is_finite() && ceiling_ft > 0.0 { ceiling_ft } else { CEILING_FT };
    let (bottom_ft, said) = match row.at.as_str() {
        "above_ceiling" => {
            let b = ceiling + inches(row.gap_in).unwrap_or(0.0);
            (b, format!("bottom {b:.2} ft, in the {ceiling:.2} ft ceiling"))
        }
        "floor" => match inches(row.bottom_in) {
            Some(b) => {
                // Raised off the floor, its top at the ceiling at most.
                let b = height_ft.map_or(b, |h| b.min(ceiling - h)).max(0.0);
                (b, format!("bottom {b:.2} ft over the floor"))
            }
            None => (0.0, "on the floor".to_string()),
        },
        _ => return None,
    };
    let rule = super::provenance::rule(MOUNT_RULE);
    let basis = format!("{}: trade practice: {} ({kind}: {said})", rule.id, row.basis);
    Some(Mount { bottom_ft, height_ft, basis })
}

/// The first row of [`MOUNT_RULE`] naming `kind` whose words (if it has any) `words` has.
fn mount_row(kind: &str, words: &str) -> Option<MountRow> {
    let data = super::provenance::rule_data(MOUNT_RULE);
    let rows: Vec<MountRow> = data.get("mountings").and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or_default();
    let spaced =
        |s: &str| format!(" {} ", s.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric() && c != '-').collect::<Vec<_>>().join(" "));
    let up = spaced(words);
    rows.into_iter().take(200).find(|r| {
        r.kinds.iter().any(|k| k.eq_ignore_ascii_case(kind))
            && (r.words.is_empty() || r.words.iter().any(|w| !w.trim().is_empty() && up.contains(&spaced(w.trim()))))
    })
}

/// Whether a unit of `kind` (its schedule's or title's `words`) hangs above the ceiling by
/// [`MOUNT_RULE`] (a ceiling exhaust fan's housing, a damper in its duct), the same row its
/// mounting comes from.
pub(crate) fn hangs_above_ceiling(kind: &str, words: &str) -> bool {
    mount_row(kind, words).is_some_and(|r| r.at == "above_ceiling")
}

/// The schedule columns whose words say how a unit is mounted (`TYPE: CEILING`, `MOUNTING: WALL`).
const MOUNT_COLUMNS: [&str; 8] = ["TYPE", "DESCRIPTION", "MOUNTING", "MOUNT", "ARRANGEMENT", "CONFIGURATION", "STYLE", "LOCATION"];

/// The words a unit's mounting row is matched with: its kind, its schedule's title and its row's
/// type and mounting words.
fn mount_words(x: &Scheduled) -> String {
    let said: Vec<&str> = x
        .properties
        .iter()
        .filter(|(c, _)| {
            let c = c.to_ascii_uppercase();
            MOUNT_COLUMNS.iter().any(|m| c.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w == *m))
        })
        .map(|(_, v)| v.as_str())
        .take(16)
        .collect();
    format!("{} {}", words_of(x), said.join(" "))
}

/// The bottom over the floor (feet) a schedule row prints for its unit, with its column: a
/// mounting height or AFF column (`MTG HT`, `MOUNTING HEIGHT`, `BOTTOM AFF`: `8'-0"`), or a
/// mounting column giving a height AFF (`MOUNTING`: `WALL @ 7'-0" AFF`). A remark's height is
/// some other part's (`THERMOSTAT AT 48" AFF`), never the unit's.
pub(crate) fn schedule_bottom_ft(x: &Scheduled) -> Option<(f64, String)> {
    let height_column = |c: &str| ["AFF", "A.F.F", "MOUNTING HEIGHT", "MOUNTING HT", "MTG HT", "MTG. HT", "MTG HEIGHT"].iter().any(|w| c.contains(w));
    x.properties.iter().take(64).find_map(|(c, v)| {
        let c = c.to_ascii_uppercase();
        let v = v.to_ascii_uppercase().replace("A.F.F.", "AFF");
        if !(height_column(&c) || (c.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w == "MOUNTING") && v.contains("AFF"))) {
            return None;
        }
        // The length just before its `AFF` (or the cell's last): `7'-0"`, `84"`, `8'`.
        let toks: Vec<&str> = v.split("AFF").next().unwrap_or("").split_whitespace().collect();
        let last = toks.last()?.trim_matches([',', ';', '@', '(', ')']);
        let f = equip_reader::parse_length_ft(last, c.contains("(IN") || c.contains("INCH")).filter(|f| *f < 60.0)?;
        Some((f, c.trim().to_string()))
    })
}

/// The kind words a rule's size rows are matched with: the kind and its schedule's title.
fn words_of(x: &Scheduled) -> String {
    format!("{} {}", x.kind.replace('_', " "), x.title).to_ascii_uppercase()
}

/// The rule row a unit's words fall under, if any (a stand's kinds).
fn rule_names(rule: &super::provenance::PracticeRule, words: &str) -> bool {
    let up = format!(" {} ", words.to_ascii_uppercase());
    rule.sizes
        .iter()
        .any(|r| r.words.iter().any(|w| up.contains(&format!(" {} ", w.trim().to_ascii_uppercase())) || up.contains(&w.trim().to_ascii_uppercase())))
}

/// What a roof unit stands on: (`roof_curb` or `equipment_stand`, height in feet, made, basis).
/// A plan note naming the unit and a curb (`SET OAU-2 ON ITS ROOF CURB`) says it is a curb; the
/// height is the trade practice rule's unless the documents give one.
fn roof_support(x: &Scheduled, tag: &str, notes: &[Txt]) -> (&'static str, f64, Made, String) {
    let noted = notes.iter().find(|t| t.value.contains("CURB") && t.value.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').any(|w| w == tag));
    let stand = super::provenance::rule("M-ROOF-STAND");
    let curb = super::provenance::rule("M-ROOF-CURB");
    let words = words_of(x);
    let on_stand = noted.is_none() && rule_names(&stand, &words);
    let (kind, rule) = if on_stand { ("equipment_stand", stand) } else { ("roof_curb", curb) };
    let inches = if rule.sizes.is_empty() { rule.default_size_in } else { rule.size_for(&words) };
    let inches = if inches.is_finite() && inches > 0.0 { inches } else { 14.0 };
    match noted {
        Some(n) => {
            (kind, inches / 12.0, Made::Derived, format!("the plan's note: {}; its height {}", n.value, rule.basis_for(&format!("{inches} in"))))
        }
        None => (kind, inches / 12.0, Made::Inferred, rule.basis_for(&format!("{inches} in"))),
    }
}

/// The scheduled equipment the plans tag, built where they tag it (see the module doc).
/// `schedules`: the mechanical sheets that aren't plans, and the plans of no level (number,
/// objects); `plans`: the mechanical plans of the levels; `have`: what is built already;
/// `levels`: the spec's.
///
/// A plan's own schedules are read too (Q6702: a small set prints its rooftop unit and fan
/// schedules beside the plan, on the same sheet), after the schedule sheets' (a tag both list
/// is the schedule sheet's); the tags in a plan's schedule cells are its rows, never the units'
/// places on the plan.
pub(crate) fn read(schedules: &[(&str, &Drawing)], plans: &[PlanIn], have: &[MepEquipment], levels: &[cadaddy_walk3d::Level]) -> Read {
    let mut tables = Vec::new();
    for (number, page) in schedules {
        tables.extend(equip_reader::read_tables(page, number));
    }
    let mut areas: Vec<Vec<[f64; 4]>> = Vec::with_capacity(plans.len());
    for plan in plans {
        let own = equip_reader::read_tables_placed(plan.drawing, &plan.sheet.number);
        areas.push(own.iter().map(|(_, b)| *b).collect());
        tables.extend(own.into_iter().map(|(t, _)| t));
    }
    let mut sched: Vec<Scheduled> = equip_reader::scheduled(&tables).into_iter().take(MAX_SCHEDULED).collect();
    qualify_numbers(&mut sched, plans, have);
    let mut out = place_off(&sched, plans, have, levels, &areas);
    out.tables = tables.len();
    out.air_devices = air_device_types(&tables);
    out.unscheduled = unscheduled_tags(&sched, plans);
    out.rows = sched;
    out
}

/// A bare number, as a schedule's tag column may print a unit's (`1` in an air handling unit
/// schedule): no equipment mark by itself.
pub(crate) fn bare_number(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && t.len() <= 4 && t.chars().all(|c| c.is_ascii_digit())
}

/// A tag with its separators out (`AHU-1`, `AHU 1`, `AHU1` → `AHU1`).
fn squash(t: &str) -> String {
    t.trim().to_ascii_uppercase().chars().filter(char::is_ascii_alphanumeric).collect()
}

/// A tag in the one spelling every reading of it is matched by (Q6876): the mark without the
/// quotes, brackets or sub-tag round it ([`cadaddy_walk3d::marks::bare_mark`]), its spaces and
/// dashes out, upper case: `WH-1`, `WH1`, `"WH1"`, `(WH1)` and `wh 1` are one tag, one unit
/// unless its row's quantity says more.
pub(crate) fn tag_key(t: &str) -> String {
    squash(cadaddy_walk3d::marks::bare_mark(t))
}

/// A tag's letters (`AHU-1` → `AHU`).
fn letters_of(t: &str) -> String {
    t.trim().to_ascii_uppercase().chars().take_while(char::is_ascii_alphabetic).collect()
}

/// Each row whose tag column prints a bare number (`1` in an AIR HANDLING UNIT SCHEDULE) given
/// its kind's letters (Q6579), as the job finds them, in this order: a unit of its kind built
/// already with those letters and that number (`AHU-1`); a plan printing them (`AHU-1`, `AHU1`,
/// `AHU` with `1` by it); the one unit of its kind the plans tag with its letters alone (`AHU`),
/// when the row is its schedule's only bare number of that kind. The letters are its kind's in
/// the rules data (`equipment.kind_by_tag_prefix`) and those the built units of its kind use. A
/// row none of these tells keeps its bare number, and no plan's bare number is taken for it
/// ([`place`]: a `1` on a plan is a keynote, a grid or a detail as often as a unit).
fn qualify_numbers(sched: &mut [Scheduled], plans: &[PlanIn], have: &[MepEquipment]) {
    if !sched.iter().any(|x| bare_number(&x.tag)) {
        return;
    }
    let texts: Vec<Vec<Txt>> = plans.iter().map(|p| plan_texts(p.drawing)).collect();
    let prefixes = cadaddy_mepfix::wordrules::pairs("equipment.kind_by_tag_prefix");
    let bare_of_kind = |kind: &str| sched.iter().filter(|x| x.kind == kind && bare_number(&x.tag)).count();
    let counts: Vec<usize> = sched.iter().map(|x| bare_of_kind(&x.kind)).collect();
    for (x, bare_rows) in sched.iter_mut().zip(counts) {
        if !bare_number(&x.tag) {
            continue;
        }
        let n = x.tag.trim().to_string();
        let mut letters: Vec<String> = prefixes.iter().filter(|(_, k)| *k == x.kind).map(|(w, _)| w.to_ascii_uppercase()).collect();
        for e in have.iter().filter(|e| e.kind == x.kind).take(MAX_ITEMS) {
            let l = letters_of(&e.tag);
            if !l.is_empty() && !letters.contains(&l) {
                letters.push(l);
            }
        }
        if letters.is_empty() {
            continue;
        }
        let want: Vec<String> = letters.iter().map(|l| format!("{l}{n}")).collect();
        let built = have.iter().filter(|e| e.kind == x.kind).take(MAX_ITEMS).find(|e| want.contains(&squash(&e.tag)));
        let printed = || texts.iter().flatten().find(|t| want.contains(&squash(&t.value)));
        let near = || letters.iter().find(|l| texts.iter().any(|ts| !find_tags(ts, &format!("{l}-{n}")).is_empty()));
        // The units of its kind built with its letters alone.
        let alone: BTreeSet<String> = have
            .iter()
            .filter(|e| e.kind == x.kind && !e.tag.trim().is_empty() && e.tag.trim().chars().all(|c| c.is_ascii_alphabetic()))
            .map(|e| e.tag.trim().to_ascii_uppercase())
            .collect();
        let (tag, why) = if let Some(e) = built {
            let t = e.tag.trim().to_ascii_uppercase();
            (t.clone(), format!("the unit of its kind built as {t} is it"))
        } else if let Some(t) = printed() {
            (t.value.clone(), format!("a plan prints {}", t.value))
        } else if let Some(l) = near() {
            (format!("{l}-{n}"), format!("a plan prints {l} with {n} by it"))
        } else if bare_rows == 1
            && alone.len() == 1
            && let Some(l) = alone.iter().next()
        {
            (format!("{l}-{n}"), format!("its only bare number, and the plans tag one {} as {l} alone", x.kind.replace('_', " ")))
        } else {
            continue;
        };
        x.tag_basis = format!("{} {} prints {n} in its tag column; {why}", x.sheet, x.title).trim().to_string();
        x.tag = tag;
    }
}

/// Most unscheduled tags listed.
const MAX_UNSCHEDULED: usize = 200;

/// The equipment tags the plans print (`EF-9`: letters a schedule's tags use, then a number)
/// that no schedule row lists, each with the sheets printing it: drawn equipment with no row
/// to say what it is.
fn unscheduled_tags(sched: &[Scheduled], plans: &[PlanIn]) -> Vec<(String, String)> {
    let head = |t: &str| -> Option<(String, String)> {
        let t = t.trim().to_ascii_uppercase();
        let i = t.char_indices().rev().take_while(|(_, c)| c.is_ascii_digit()).last().map(|(i, _)| i)?;
        let (h, n) = t.split_at(i);
        let letters = h.trim_end_matches('-');
        (letters.len() >= 2 && letters.len() <= 5 && letters.chars().all(|c| c.is_ascii_alphabetic()) && n.len() <= 3)
            .then(|| (letters.to_string(), t.clone()))
    };
    let listed: BTreeSet<String> = sched.iter().flat_map(|x| tag_variants(&x.tag)).collect();
    // The letters the schedules' tags use, and how (`EF-1`, `EF1`).
    let letters: BTreeSet<String> = listed.iter().filter_map(|t| head(t).map(|(l, _)| l)).collect();
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for plan in plans {
        for t in plan_texts(plan.drawing) {
            let Some((l, tag)) = head(&t.value) else { continue };
            if !letters.contains(&l) || listed.contains(&tag) || t.value.trim().len() != tag.len() {
                continue;
            }
            // Written as the schedules write theirs (`EF-9` beside `EF-1`).
            if !listed.iter().any(|x| head(x).is_some_and(|(xl, _)| xl == l) && x.contains('-') == tag.contains('-')) {
                continue;
            }
            if out.len() < MAX_UNSCHEDULED || out.contains_key(&tag) {
                out.entry(tag).or_default().insert(plan.sheet.number.clone());
            }
        }
    }
    out.into_iter().map(|(t, s)| (t, s.into_iter().collect::<Vec<_>>().join(", "))).collect()
}

/// How far past a unit's footprint a drawn run's end may stop and still be joined to it, feet.
const JOIN_REACH_FT: f64 = 1.5;

/// Each unit built from a schedule (`equipment[from..]`) joined to the drawn runs on its level
/// that end at it (a water heater's hot and cold water and gas, within [`JOIN_REACH_FT`] of its
/// footprint): their systems on it, said so. How many units got one.
pub(crate) fn join_runs(sp: &mut BuildingSpec, from: usize) -> usize {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let reach = JOIN_REACH_FT * upf;
    let runs = &sp.mep.runs;
    let mut joined = 0usize;
    for e in sp.mep.equipment.iter_mut().skip(from) {
        if !e.sources.contains_key("schedule") || e.kind == "roof_curb" || e.kind == "equipment_stand" {
            continue;
        }
        let near = |p: &[f64; 2]| p[0] >= e.min[0] - reach && p[0] <= e.max[0] + reach && p[1] >= e.min[1] - reach && p[1] <= e.max[1] + reach;
        let mut systems: BTreeSet<String> = BTreeSet::new();
        for r in runs.iter().filter(|r| r.level == e.level).take(MAX_ITEMS) {
            let ends = [r.points.first(), r.points.last()];
            if ends.iter().flatten().any(|p| near(p)) && !r.system.trim().is_empty() {
                systems.insert(r.system.clone());
            }
        }
        if systems.is_empty() {
            continue;
        }
        let new: Vec<String> = systems.into_iter().filter(|s| !e.systems.contains(s)).collect();
        if new.is_empty() {
            continue;
        }
        e.sources.insert("systems".to_string(), format!("the drawn runs ending at it ({})", new.join(", ")));
        e.systems.extend(new);
        joined += 1;
    }
    joined
}

/// What [`own_systems`] did.
#[derive(Default, Debug, Clone, PartialEq)]
pub(crate) struct Owned {
    /// Units whose systems changed: their own put first, the ones they are no part of taken off.
    pub changed: usize,
    /// What changed, unit by unit (`WH1 (Level 1): HW; off RA, SA`).
    pub list: Vec<String>,
    /// Systems added to the spec for a unit's own (none had it).
    pub added: Vec<String>,
}

/// Most changes [`own_systems`] lists.
const MAX_OWNED_LIST: usize = 50;

/// A unit's own system code, the codes it may be part of, and why (Q6876): its schedule row's
/// system column (`equipment.system_column_words`: `FLUID PUMPED: DHW` → `HW`) when its words
/// name one system and its kind may be part of it, the row's system alone then for a kind the
/// rules data doesn't name; else its kind's own (`equipment.systems_by_kind`: a water heater
/// `HW`, joining `CW`, `HWR` and `G` too). None when neither tells.
fn own_code(e: &MepEquipment) -> Option<(&'static str, Vec<&'static str>, String)> {
    let joins = cadaddy_mepfix::wordrules::group("equipment.systems_by_kind", &e.kind);
    let cols = cadaddy_mepfix::wordrules::words("equipment.system_column_words");
    let heading = |k: &str| {
        let up = k.to_ascii_uppercase();
        up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| cols.iter().any(|c| c.eq_ignore_ascii_case(w)))
    };
    let row = e
        .properties
        .iter()
        .take(MAX_ITEMS)
        .filter(|(k, _)| heading(k))
        .find_map(|(k, v)| equip_reader::system_code_named(v).map(|c| (c, k.clone(), v.clone())))
        .filter(|(c, ..)| joins.is_empty() || joins.iter().any(|j| j.eq_ignore_ascii_case(c)));
    if let Some((c, k, v)) = row {
        let allowed = if joins.is_empty() { vec![c] } else { joins.to_vec() };
        return Some((c, allowed, format!("its schedule's {} reads {}", k.trim(), v.trim())));
    }
    let own = *joins.first()?;
    Some((own, joins.to_vec(), format!("a {} is part of {} (rules data equipment.systems_by_kind)", e.kind.replace('_', " "), joins.join(", "))))
}

/// Each unit's systems from what it is, never from the runs passing it (Q6876): its own system
/// ([`own_code`]) first, the spec's system of that code (a new one, `P-<code>` or `M-<code>`,
/// when the spec has none), and a system it is no part of (a return duct or a drain ending by a
/// water heater, the duct reader's `M-DUCT` for any unit it reads) taken off, said on it
/// (`sources.systems`). Units neither their row nor their kind tells are left as they are.
pub(crate) fn own_systems(sp: &mut BuildingSpec) -> Owned {
    use cadaddy_walk3d::MepKind;
    let trade = |k: MepKind| match k {
        MepKind::Duct => "duct",
        MepKind::Pipe => "pipe",
        _ => "",
    };
    let mut have: Vec<(String, &'static str)> = sp.mep.systems.iter().map(|s| (s.name.clone(), trade(s.kind))).collect();
    let mut out = Owned::default();
    for e in sp.mep.equipment.iter_mut().take(MAX_ITEMS) {
        if matches!(e.kind.as_str(), "roof_curb" | "equipment_stand") {
            continue;
        }
        let Some((own, allowed, why)) = own_code(e) else { continue };
        let Some(own_trade) = equip_reader::system_code_trade(own) else { continue };
        let code_of = |name: &str, have: &[(String, &'static str)]| {
            let k = have.iter().find(|(n, _)| n == name).map(|(_, k)| *k)?;
            equip_reader::system_code_of_name(name, k)
        };
        let own_name = have
            .iter()
            .find(|(n, k)| *k == own_trade && equip_reader::system_code_of_name(n, k) == Some(own))
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| own.to_string());
        if !have.iter().any(|(n, _)| *n == own_name) {
            sp.mep.systems.push(cadaddy_walk3d::MepSystem {
                name: own_name.clone(),
                layer: format!("{}-{own_name}", if own_trade == "duct" { "M" } else { "P" }),
                kind: if own_trade == "duct" { MepKind::Duct } else { MepKind::Pipe },
                size_in: [1.0, 0.0],
                bottom_ft: 0.0,
                show: true,
                duct_type: None,
                color_index: 0,
            });
            have.push((own_name.clone(), own_trade));
            out.added.push(own_name.clone());
        }
        let mut systems = vec![own_name.clone()];
        let mut off: Vec<String> = Vec::new();
        for s in e.systems.iter().take(MAX_ITEMS) {
            if systems.contains(s) {
                continue;
            }
            if code_of(s, &have).is_some_and(|c| allowed.contains(&c)) {
                systems.push(s.clone());
            } else if !off.contains(s) {
                off.push(s.clone());
            }
        }
        if systems == e.systems {
            continue;
        }
        let mut basis = format!("its own system {own_name}: {why}");
        if !off.is_empty() {
            basis.push_str(&format!(
                "; {} taken off: no system a {} is part of (a run of it ending by the unit is passing it)",
                off.join(", "),
                e.kind.replace('_', " ")
            ));
        }
        if let Some(was) = e.sources.get("systems").filter(|w| !w.trim().is_empty()) {
            basis.push_str(&format!(" (was {was})"));
        }
        e.sources.insert("systems".to_string(), basis);
        if out.list.len() < MAX_OWNED_LIST {
            let off_s = if off.is_empty() { String::new() } else { format!("; off {}", off.join(", ")) };
            out.list.push(format!("{} ({}): {}{off_s}", e.tag.trim(), e.level, systems.join(", ")));
        }
        e.systems = systems;
        out.changed += 1;
    }
    out
}

/// What [`type_built`] did.
#[derive(Default, Debug, Clone, PartialEq)]
pub(crate) struct Typed {
    /// Equipment whose own tag a row lists, its row's data put on it.
    pub by_tag: usize,
    /// Equipment tagged only with its kind's letters (a typical room's `EF`) given the one row
    /// of that kind that serves its room (or the only row of its kind).
    pub by_room: usize,
    /// Equipment tagged only with its kind's letters that no one row could be told for, with
    /// the rows it could be.
    pub untold: Vec<(String, String)>,
}

/// A row's own data put on equipment already built some other way (a typical room's stamped
/// fan): every column it doesn't have yet, sourced to the schedule.
fn put_row(e: &mut MepEquipment, x: &Scheduled) {
    for (k, v) in &x.properties {
        e.properties.entry(k.clone()).or_insert_with(|| v.clone());
    }
    e.sources.entry("schedule".to_string()).or_insert_with(|| format!("{} {}", x.sheet, x.title).trim().to_string());
    if !x.tag_basis.is_empty() {
        e.sources.entry("tag".to_string()).or_insert_with(|| x.tag_basis.clone());
    }
}

/// The words of a text, upper case, a plural's `S` off (`BATHROOMS` → `BATHROOM`).
fn stem_words(t: &str) -> BTreeSet<String> {
    t.to_ascii_uppercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
        .map(|w| if w.len() > 3 && w.ends_with('S') && !w.ends_with("SS") { w.trim_end_matches('S').to_string() } else { w.to_string() })
        .collect()
}

/// A row that serves many rooms: its `SERVES` in the plural (`GUEST TOILET ROOMS`) or said typical.
fn serves_many(serves: &str) -> bool {
    let u = serves.to_ascii_uppercase();
    let last = u.split(|c: char| !c.is_ascii_alphanumeric()).rfind(|w| !w.is_empty()).unwrap_or("");
    u.contains("TYP") || (last.len() > 3 && last.ends_with('S') && !last.ends_with("SS"))
}

/// The schedules' rows put on the equipment built some other way (a typical room's stamped
/// unit, an exhaust fan the plans draw): equipment whose tag a row lists takes that row's data;
/// equipment tagged only with its kind's letters (a typical room's `EF`) takes the one row of
/// its kind that serves its room: the row whose `SERVES` shares the most words with the room's
/// name and the view it came from, a row serving many rooms (plural, typical) before one that
/// serves one; the only row of its kind; else none, listed. Its tag becomes that row's, its
/// type said derived with the reason. `room_name` gives a room's name from its level and number.
pub(crate) fn type_built(rows: &[Scheduled], equipment: &mut [MepEquipment], room_name: &dyn Fn(&str, &str) -> String) -> Typed {
    let mut out = Typed::default();
    let by_tag: BTreeMap<String, &Scheduled> = rows.iter().flat_map(|x| tag_variants(&x.tag).into_iter().map(move |t| (tag_key(&t), x))).collect();
    for e in equipment.iter_mut() {
        // Built from its row already.
        if e.sources.contains_key("schedule") {
            continue;
        }
        let tag = cadaddy_walk3d::marks::bare_mark(&e.tag).to_ascii_uppercase();
        if tag.is_empty() {
            continue;
        }
        if let Some(x) = by_tag.get(&tag_key(&tag)) {
            put_row(e, x);
            out.by_tag += 1;
            continue;
        }
        // Only letters: the kind's mark, no type.
        if !tag.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let letters = |t: &str| -> String { t.chars().take_while(|c| c.is_ascii_alphabetic()).collect() };
        let same: Vec<&Scheduled> = rows.iter().filter(|x| x.kind == e.kind && letters(&x.tag) == tag).collect();
        if same.is_empty() {
            continue;
        }
        let room = e.properties.get(key::ROOM).cloned().unwrap_or_default();
        // The room's name and its view's title (less the words naming the drawing), less the
        // words that say nothing about the room.
        let stem = |w: &str| stem_words(w).into_iter().next().unwrap_or_default();
        let generic: BTreeSet<String> = cadaddy_mepfix::wordrules::words("equipment.serves_generic_words").iter().map(|w| stem(w)).collect();
        let drafting: BTreeSet<String> = cadaddy_mepfix::wordrules::words("equipment.view_title_drafting_words").iter().map(|w| stem(w)).collect();
        let mut words = stem_words(&room_name(&e.level, &room));
        words.extend(stem_words(&e.title).into_iter().filter(|w| !drafting.contains(w)));
        words.retain(|w| !generic.contains(w));
        // What a row serves: its `SERVES` / `AREA SERVED` column, else its `SERVICE`.
        let serves = |x: &Scheduled| {
            let col = |w: &str| x.properties.iter().find(|(k, _)| k.to_ascii_uppercase().contains(w)).map(|(_, v)| v.clone());
            col("SERVE").or_else(|| col("SERVICE"))
        };
        let score = |x: &Scheduled| {
            let s = serves(x).unwrap_or_default();
            let shared = stem_words(&s).intersection(&words).count();
            (shared, usize::from(serves_many(&s)))
        };
        let mut ranked: Vec<((usize, usize), &Scheduled)> = same.iter().map(|x| (score(x), *x)).collect();
        ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
        let pick = match ranked.as_slice() {
            [only] => Some((only.1, "the only row of its kind".to_string())),
            [first, second, ..] if first.0 > second.0 && (first.0.0 > 0 || first.0.1 > 0) => {
                let s = serves(first.1).unwrap_or_default();
                let why = if first.0.0 > 0 && first.0.0 > second.0.0 {
                    format!("its row serves {s}, the room's use")
                } else {
                    format!("its row serves {s}, the one row of its kind for many rooms")
                };
                Some((first.1, why))
            }
            _ => None,
        };
        match pick {
            Some((x, why)) => {
                let new_tag = tag_variants(&x.tag).into_iter().next().unwrap_or_else(|| x.tag.clone());
                put_row(e, x);
                e.properties.insert("TYPE".to_string(), new_tag.clone());
                let basis = format!("drawn tagged {tag} with no number; {} {} lists {new_tag}: {why}", x.sheet, x.title);
                e.sources.insert("type".to_string(), basis.trim().to_string());
                e.tag = new_tag;
                out.by_room += 1;
            }
            None => {
                if out.untold.len() < MAX_UNSCHEDULED {
                    let can: Vec<String> = same.iter().map(|x| x.tag.clone()).collect();
                    out.untold.push((format!("{tag} ({} {room})", e.level), can.join(", ")));
                }
            }
        }
    }
    out
}

/// Most units [`merge_tag_variants`] compares pairwise (hostile specs).
const MAX_MERGE: usize = 5_000;
/// How far apart two readings of one unit's tag may be, feet: a symbol's size, never the gap
/// between two units back to back across a wall (two fans 2 ft apart are two).
const MERGE_GAP_FT: f64 = 0.5;

/// Whether two tags may be one unit's read twice: its letters alone beside its letters and number
/// (`AHU`, `AHU-1`); `Some(true)` when the first is the fuller. The same tag twice is never one
/// unit by its tag (`EF-1` is a type a dozen fans carry, back to back in two rooms).
fn variant_pair(a: &str, b: &str) -> Option<bool> {
    let (sa, sb) = (squash(a), squash(b));
    let (la, lb) = (letters_of(a), letters_of(b));
    if la.is_empty() || la != lb {
        return None;
    }
    let numbered = |s: &str, l: &str| s.len() > l.len() && s.chars().skip(l.len()).any(|c| c.is_ascii_digit());
    match (sa == la, sb == lb) {
        // `AHU` and `AHU-1`: the numbered one is fuller.
        (true, false) if numbered(&sb, &lb) => Some(false),
        (false, true) if numbered(&sa, &la) => Some(true),
        _ => None,
    }
}

/// How well a box's size agrees with its kind's usual one (rules data), feet: the
/// [`size_error`], none for a kind with no usual size or a box past [`SIZE_RATIO`].
fn fit_error(e: &MepEquipment, upf: f64) -> Option<f64> {
    let want = equip_reader::rule_size_of(&e.kind)?;
    size_error((e.max[0] - e.min[0]) / upf, (e.max[1] - e.min[1]) / upf, [want[0], want[1]])
}

/// One unit read twice (Q6579): two pieces of equipment of one kind on one level, read off one
/// sheet, whose tags are the same mark with and without its number (`AHU` and `AHU-1`) and
/// whose boxes touch or overlap (within [`MERGE_GAP_FT`]), are one, unless they stand in two
/// rooms (each its own `room`). The
/// fuller tag stays; its footprint is the box whose size agrees best with its kind's usual one
/// (the unit's outline, not a room's box its letters were read by), else the smaller; what
/// the other carried that it has not is added. Each merge said on it (`sources.merged`).
/// Returns what was merged (`AHU into AHU-1 (Level 1)`).
pub(crate) fn merge_tag_variants(equipment: &mut Vec<MepEquipment>, upf: f64) -> Vec<String> {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let mut merged: Vec<String> = Vec::new();
    let mut gone: BTreeSet<usize> = BTreeSet::new();
    let n = equipment.len().min(MAX_MERGE);
    for i in 0..n {
        for j in i + 1..n {
            if gone.contains(&i) || gone.contains(&j) {
                continue;
            }
            let (Some(a), Some(b)) = (equipment.get(i), equipment.get(j)) else { continue };
            let blank = |k: &str| k.is_empty() || k == "unknown";
            if !a.level.eq_ignore_ascii_case(&b.level) || !(a.kind == b.kind || blank(&a.kind) || blank(&b.kind)) {
                continue;
            }
            let Some(a_fuller) = variant_pair(&a.tag, &b.tag) else { continue };
            // Off two sheets, or in two rooms: two readings of two units.
            let differ = |x: Option<&String>, y: Option<&String>| match (x, y) {
                (Some(x), Some(y)) => !x.trim().is_empty() && !y.trim().is_empty() && !x.trim().eq_ignore_ascii_case(y.trim()),
                _ => false,
            };
            if differ(a.sources.get("sheet"), b.sources.get("sheet")) || differ(a.properties.get(key::ROOM), b.properties.get(key::ROOM)) {
                continue;
            }
            let reach = MERGE_GAP_FT * upf;
            let gap_x = (a.min[0] - b.max[0]).max(b.min[0] - a.max[0]).max(0.0);
            let gap_y = (a.min[1] - b.max[1]).max(b.min[1] - a.max[1]).max(0.0);
            let gap = gap_x.hypot(gap_y);
            if !gap.is_finite() || gap > reach {
                continue;
            }
            let (keep, drop) = if a_fuller { (i, j) } else { (j, i) };
            let Some(other) = equipment.get(drop).cloned() else { continue };
            let Some(e) = equipment.get_mut(keep) else { continue };
            if blank(&e.kind) {
                e.kind = other.kind.clone();
            }
            // The footprint: the box that agrees with its kind's size, else the smaller.
            let area = |x: &MepEquipment| (x.max[0] - x.min[0]) * (x.max[1] - x.min[1]);
            let (fe, fo) = (fit_error(e, upf), fit_error(&other, upf));
            let take_other = match (fe, fo) {
                (Some(a), Some(b)) => b < a,
                (None, Some(_)) => true,
                (Some(_), None) => false,
                (None, None) => area(&other) < area(e),
            };
            if take_other {
                e.min = other.min;
                e.max = other.max;
                if let Some(o) = other.sources.get("outline").or_else(|| other.sources.get("sheet")) {
                    e.sources.insert("outline".to_string(), format!("the box read with {} ({o})", other.tag.trim()));
                }
            }
            for s in &other.systems {
                if !e.systems.contains(s) {
                    e.systems.push(s.clone());
                }
            }
            for (k, v) in &other.properties {
                e.properties.entry(k.clone()).or_insert_with(|| v.clone());
            }
            for (k, v) in &other.sources {
                e.sources.entry(k.clone()).or_insert_with(|| v.clone());
            }
            e.confidence = e.confidence.max(other.confidence);
            let note = format!(
                "read twice as {} and {}, {:.1} ft apart: one unit, its fuller tag kept",
                e.tag.trim(),
                other.tag.trim(),
                gap_x.hypot(gap_y) / upf
            );
            e.sources.insert("merged".to_string(), note);
            merged.push(format!("{} into {} ({})", other.tag.trim(), e.tag.trim(), e.level));
            gone.insert(drop);
        }
    }
    if !gone.is_empty() {
        let mut k = 0usize;
        equipment.retain(|_| {
            let keep = !gone.contains(&k);
            k += 1;
            keep
        });
    }
    merged
}

/// Equipment whose box is far bigger than it can be (Q6579): a box longer than [`SIZE_RATIO`]
/// times its schedule row's size (by its tag), else its kind's usual size (rules data), or
/// bigger than that in area by its square, is the box of something else its tag was read by (a
/// room's, a building's); it
/// takes that size at the box's centre, said so (`sources.outline`, `STATUS` inferred or
/// derived). Units the scheduled-equipment step placed (their outline already sized against
/// the schedule) and kinds with no usual size (electrical gear) are left. Returns how many.
pub(crate) fn fit_oversized(rows: &[Scheduled], equipment: &mut [MepEquipment], upf: f64) -> usize {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let by_tag: BTreeMap<String, &Scheduled> = rows.iter().flat_map(|x| tag_variants(&x.tag).into_iter().map(move |t| (tag_key(&t), x))).collect();
    let mut n = 0usize;
    for e in equipment.iter_mut() {
        if e.sources.contains_key("position") && e.sources.contains_key("outline") {
            continue;
        }
        let row = by_tag.get(&tag_key(&e.tag)).copied();
        let (want, from, made) = match row.and_then(|x| x.size_ft).filter(|s| s[0] > 0.0 && s[1] > 0.0) {
            Some(s) => {
                (s, format!("the schedule's size ({})", row.map(|x| format!("{} {}", x.sheet, x.title)).unwrap_or_default().trim()), Made::Derived)
            }
            None => match equip_reader::rule_size_of(&e.kind) {
                Some(s) => (s, "the usual size of its kind (rules data)".to_string(), Made::Inferred),
                None => continue,
            },
        };
        let (w, d) = ((e.max[0] - e.min[0]) / upf, (e.max[1] - e.min[1]) / upf);
        if !(w.is_finite() && d.is_finite()) {
            continue;
        }
        let (long, short) = (want[0].max(want[1]), want[0].min(want[1]));
        // Far bigger: longer than twice the unit, or more than twice it each way in area (a
        // box squarer than the unit, its tag's, is no error).
        if w.max(d) <= SIZE_RATIO * long && w * d <= SIZE_RATIO * SIZE_RATIO * long * short {
            continue;
        }
        let c = [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
        // Its long side along the box's.
        let (hx, hy) = if w >= d { (long * upf / 2.0, short * upf / 2.0) } else { (short * upf / 2.0, long * upf / 2.0) };
        e.min = [c[0] - hx, c[1] - hy];
        e.max = [c[0] + hx, c[1] + hy];
        let basis = format!("the box read for it ({w:.1} x {d:.1} ft) is more than {SIZE_RATIO} times {from}: that size at the box's centre");
        e.sources.insert("outline".to_string(), basis.clone());
        e.properties.insert("STATUS".to_string(), made.as_str().to_string());
        e.properties.entry("BASIS".to_string()).or_insert(basis);
        n += 1;
    }
    n
}

/// The air device schedule's rows (Q6318): each table whose title is an air device schedule's
/// (`schedules.air_device_titles`), one type per row by its mark column (`MARK`, `TAG`, `TYPE`,
/// `SYMBOL`), the rest of the row as printed. A mark listed twice keeps its first row.
pub(crate) fn air_device_types(tables: &[equip_reader::Table]) -> Vec<cadaddy_walk3d::AirDeviceType> {
    let titles = cadaddy_mepfix::wordrules::words("schedules.air_device_titles");
    let mut out: Vec<cadaddy_walk3d::AirDeviceType> = Vec::new();
    for t in tables {
        let title = t.title.to_ascii_uppercase();
        if !titles.iter().any(|w| title.contains(w)) {
            continue;
        }
        let Some(key) = t.columns.iter().find(|c| equip_reader::is_tag_column(c)).or_else(|| t.columns.iter().find(|c| is_type_column(c))) else {
            continue;
        };
        for row in &t.rows {
            let Some(mark) = row.get(key).map(|m| m.trim().to_ascii_uppercase()).filter(|m| looks_like_mark(m)) else { continue };
            if out.len() >= MAX_SCHEDULED || out.iter().any(|x| x.tag == mark) {
                continue;
            }
            let properties = row.iter().filter(|(k, _)| *k != key).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
            out.push(cadaddy_walk3d::AirDeviceType { tag: mark, properties, source: t.sheet.clone() });
        }
    }
    out
}

/// A schedule column holding each row's type mark (`TYPE MARK`, `TYPE`), where it has no tag
/// column.
fn is_type_column(name: &str) -> bool {
    let n = name.trim().to_ascii_uppercase();
    n == "TYPE" || n == "TYPE MARK"
}

/// A mark: letters then a number (`SD-1`, `RG2`, `A1`), short.
fn looks_like_mark(m: &str) -> bool {
    let letters = m.chars().take_while(char::is_ascii_alphabetic).count();
    (1..=4).contains(&letters) && m.len() <= 8 && m.chars().any(|c| c.is_ascii_digit()) && !m.contains(' ')
}

/// [`read`] for rows already read off their schedules.
#[cfg(test)]
pub(crate) fn read_scheduled(sched: &[Scheduled], plans: &[PlanIn], have: &[MepEquipment], levels: &[cadaddy_walk3d::Level]) -> Read {
    place(sched, plans, have, levels)
}

/// [`read`] once the schedules are read: each scheduled row's tags found on the plans and built.
#[cfg(test)]
fn place(sched: &[Scheduled], plans: &[PlanIn], have: &[MepEquipment], levels: &[cadaddy_walk3d::Level]) -> Read {
    place_off(sched, plans, have, levels, &[])
}

/// [`read`] once the schedules are read: each scheduled row's tags found on the plans and built,
/// the texts in each plan's `off` areas (`[x0, y0, x1, y1]`, by plan: the schedules it prints)
/// not looked at for tags.
fn place_off(sched: &[Scheduled], plans: &[PlanIn], have: &[MepEquipment], levels: &[cadaddy_walk3d::Level], off: &[Vec<[f64; 4]>]) -> Read {
    let mut out = Read { scheduled: sched.len(), ..Read::default() };
    // What is built, by its tag in one spelling (Q6876: `"WH1"` on one plan is the `WH1` its
    // schedule lists, built already).
    let built: BTreeSet<String> = have.iter().map(|e| tag_key(&e.tag)).filter(|k| !k.is_empty()).collect();
    let built_marks = have.iter().map(|e| cadaddy_walk3d::marks::bare_mark(&e.tag).to_ascii_uppercase());
    let all_tags: BTreeSet<String> = sched.iter().flat_map(|x| tag_variants(&x.tag)).chain(built_marks).collect();
    // A mark's texts: a tag, a tag's letters, a bare number (a keynote's, a tag's number).
    let tag_letters: BTreeSet<String> = all_tags.iter().map(|t| letters_of(t)).filter(|l| !l.is_empty()).collect();
    let is_mark = |v: &str| bare_number(v) || all_tags.contains(v) || tag_letters.contains(v);
    let every_kinds = cadaddy_mepfix::wordrules::words("equipment.every_tag_kinds");
    let every = |x: &Scheduled| every_kinds.iter().any(|k| x.kind.eq_ignore_ascii_case(k));
    // (tag, its row) still to place.
    let mut todo: Vec<(String, &Scheduled)> = Vec::new();
    // A row told by the one unit of its kind tagged with its letters alone ([`qualify_numbers`])
    // is that unit, built already.
    let alone = |t: &str, x: &Scheduled| {
        !x.tag_basis.is_empty() && have.iter().any(|e| e.kind == x.kind && !tag_key(&e.tag).is_empty() && tag_key(&e.tag) == letters_of(t))
    };
    for x in sched {
        for t in tag_variants(&x.tag) {
            if built.contains(&tag_key(&t)) || alone(&t, x) {
                out.already += 1;
            } else if !todo.iter().any(|(o, _)| tag_key(o) == tag_key(&t)) {
                todo.push((t, x));
            }
        }
    }
    // Each todo tag's places: (0 its outline agrees, 1 only loosely, 2 none; plan order; its pieces).
    let mut places: BTreeMap<usize, Vec<(u8, usize, Vec<MepEquipment>)>> = BTreeMap::new();
    // The kinds built at every tag that some plan prints.
    let mut typed_found: BTreeSet<usize> = BTreeSet::new();
    for (plan_i, plan) in plans.iter().enumerate() {
        let mut texts = plan_texts(plan.drawing);
        if let Some(areas) = off.get(plan_i).filter(|a| !a.is_empty()) {
            texts.retain(|t| !areas.iter().any(|b| t.at[0] >= b[0] && t.at[0] <= b[2] && t.at[1] >= b[1] && t.at[1] <= b[3]));
        }
        let outlines = plan_outlines(plan.drawing);
        let marks: Vec<([f64; 2], f64)> = texts.iter().filter(|t| is_mark(&t.value)).map(|t| (t.at, t.h)).collect();
        let su = if plan.sheet_upf.is_finite() && plan.sheet_upf > 0.0 { plan.sheet_upf } else { 12.0 };
        let k = if plan.upf.is_finite() && plan.upf > 0.0 { plan.upf / su } else { 1.0 };
        let corner = plan.sheet.view.unwrap_or(plan.sheet.rect);
        let to_drawing = |p: [f64; 2]| [corner[0] + (p[0] - corner[0]) * k, corner[1] + (p[1] - corner[1]) * k];
        let level = super::printmep::level_name(&plan.sheet.level);
        let lv = levels.iter().find(|l| l.name.eq_ignore_ascii_case(&level));
        let roof = is_roof(&plan.sheet.level) || is_roof(&level);
        // Each tag found here: (todo index, its point, its text height); a kind built at every
        // tag, each place.
        let found: Vec<(usize, [f64; 2], f64)> = todo
            .iter()
            .enumerate()
            // A bare number is no mark on a plan (a keynote, a grid, a detail prints one too).
            .filter(|(_, (t, _))| !bare_number(t))
            .flat_map(|(i, (t, x))| {
                let at: Vec<([f64; 2], f64)> = if every(x) { find_tags(&texts, t) } else { find_tag(&texts, t).into_iter().collect() };
                at.into_iter().map(move |(at, h)| (i, at, h))
            })
            .collect();
        // Candidate outlines, scored: nearness to the tag (as a share of the reach) plus how far
        // its size is from the expected one; the best pairs first, each outline and tag once.
        // `loose`: outlines only a kind's usual size by its long side allows (a narrow unit,
        // [`usual_size_error`]), a second choice for a tag no outline agrees with otherwise.
        let mut cands: Vec<(f64, usize, usize)> = Vec::new();
        let mut loose: Vec<(f64, usize, usize)> = Vec::new();
        for (fi, (ti, at, h)) in found.iter().enumerate() {
            let Some((_, x)) = todo.get(*ti) else { continue };
            let documented = x.size_ft.filter(|s| s[0] > 0.0 && s[1] > 0.0);
            let usual = equip_reader::rule_size(&x.kind);
            let reach = OUTLINE_REACH_H * h + OUTLINE_REACH_FT * su;
            for (oi, (lo, hi)) in outlines.iter().enumerate() {
                let d = box_dist(*at, *lo, *hi);
                if d > reach {
                    continue;
                }
                let (w, ht) = (hi[0] - lo[0], hi[1] - lo[1]);
                // The tag's own bubble: holds the tag, a few text heights across.
                if d <= 0.0 && w.max(ht) <= BUBBLE_H * h {
                    continue;
                }
                // Another mark's bubble (a keynote's hexagon with its leader, the next unit's tag
                // box): holds a mark's text, a few of its text heights across (Q6752).
                if marks.iter().any(|(m, mh)| m[0] >= lo[0] && m[0] <= hi[0] && m[1] >= lo[1] && m[1] <= hi[1] && w.max(ht) <= BUBBLE_H * mh) {
                    continue;
                }
                let near = d / reach.max(1e-9);
                let want = documented.map_or([usual[0], usual[1]], |s| [s[0], s[1]]);
                let e = size_error(w / su, ht / su, want);
                if let Some(e) = e {
                    cands.push((near + e, fi, oi));
                } else if documented.is_none()
                    && let Some(e) = usual_size_error(w / su, ht / su, want)
                {
                    loose.push((near + e, fi, oi));
                }
            }
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        loose.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut outline_of: BTreeMap<usize, usize> = BTreeMap::new();
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        let overlaps = |a: usize, b: usize| match (outlines.get(a), outlines.get(b)) {
            (Some((alo, ahi)), Some((blo, bhi))) => alo[0] < bhi[0] && blo[0] < ahi[0] && alo[1] < bhi[1] && blo[1] < ahi[1],
            _ => false,
        };
        // The agreeing outlines first, then the loose ones for the tags left.
        for (_, fi, oi) in cands.iter().chain(&loose) {
            // One outline per unit, and no two units in one place.
            if outline_of.contains_key(fi) || taken.contains(oi) || taken.iter().any(|t| overlaps(*t, *oi)) {
                continue;
            }
            outline_of.insert(*fi, *oi);
            taken.insert(*oi);
        }
        let all: Vec<(f64, usize, usize)> = cands.iter().chain(&loose).copied().collect();
        swap_for_unmatched(&all, &mut outline_of, &mut taken, &overlaps);
        // The tags whose outline only the loose size allows.
        let loosely = |fi: usize| outline_of.get(&fi).is_some_and(|oi| !cands.iter().any(|c| c.1 == fi && c.2 == *oi));
        for (fi, (ti, at, _)) in found.iter().enumerate() {
            let Some((tag, x)) = todo.get(*ti) else { continue };
            let size = x.size_ft.filter(|s| s[0] > 0.0 && s[1] > 0.0);
            let rule = equip_reader::rule_size(&x.kind);
            let outlined = outline_of.get(&fi).and_then(|oi| outlines.get(*oi));
            let mut pieces: Vec<MepEquipment> = Vec::new();
            let (lo, hi, footprint, made) = match outlined {
                // The documents' size, laid the way the plan draws the unit, at its centre.
                Some((lo, hi)) => match size {
                    Some(s) => {
                        let (dw, dd) = ((hi[0] - lo[0]) / su * 12.0, (hi[1] - lo[1]) / su * 12.0);
                        let (lo, hi) = laid_in(*lo, *hi, [s[0] * su, s[1] * su]);
                        let basis = format!(
                            "the schedule's size laid along the long side of the plan's outline by its tag ({dw:.1} x {dd:.1} in drawn), at its centre"
                        );
                        (lo, hi, basis, Made::Drawn)
                    }
                    None => (*lo, *hi, "outline: the plan's outline by its tag, its size as drawn".to_string(), Made::Drawn),
                },
                None => {
                    let s = size.unwrap_or(rule);
                    let (w, d) = (s[0] * su / 2.0, s[1] * su / 2.0);
                    let from = if size.is_some() { "the schedule's size" } else { "the usual size of its kind (rules data)" };
                    (
                        [at[0] - w, at[1] - d],
                        [at[0] + w, at[1] + d],
                        format!("no outline by its tag: {from} at its tag, which way it faces a guess"),
                        if size.is_some() { Made::Derived } else { Made::Inferred },
                    )
                }
            };
            let printed = size.map(|s| s[2]).filter(|h| *h > 0.0);
            let (mut h_ft, mut height_from) = match printed {
                Some(h) => (h, "schedule".to_string()),
                None => (rule[2], "rule: the usual height of its kind".to_string()),
            };
            let hung = equip_reader::hangs(x);
            let ceiling = lv.map_or(CEILING_FT, |l| l.ceiling_ft);
            // Where it sits off a roof: the schedule's mounting height, else its kind's mounting
            // (M-EQUIP-MOUNT), else on the floor (Q6494).
            let mut elevation: Option<(f64, String)> = None;
            if !hung && !roof {
                if let Some((b, column)) = schedule_bottom_ft(x) {
                    elevation = Some((b, format!("schedule: its {column} {b:.2} ft")));
                } else if let Some(m) = mounting(&x.kind, &mount_words(x), ceiling, printed) {
                    if printed.is_none()
                        && let Some(h) = m.height_ft
                    {
                        h_ft = h;
                        height_from = m.basis.clone();
                    }
                    elevation = Some((m.bottom_ft, m.basis));
                }
            }
            let (a, b) = (to_drawing(lo), to_drawing(hi));
            let (min, max) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
            let mut sources = BTreeMap::new();
            sources.insert("sheet".to_string(), plan.sheet.number.clone());
            sources.insert("schedule".to_string(), format!("{} {}", x.sheet, x.title).trim().to_string());
            if !x.tag_basis.is_empty() {
                sources.insert("tag".to_string(), x.tag_basis.clone());
            }
            sources.insert("position".to_string(), format!("its tag {tag} on {}", plan.sheet.number));
            sources.insert("outline".to_string(), footprint.clone());
            sources.insert("height".to_string(), height_from);
            if let Some((_, how)) = &elevation {
                sources.insert("elevation".to_string(), how.clone());
            }
            let mut properties: BTreeMap<String, String> = x.properties.clone();
            properties.insert("STATUS".to_string(), made.as_str().to_string());
            if !made.is_drawn() {
                properties.insert("BASIS".to_string(), format!("{} {} lists {tag}; {footprint}", x.sheet, x.title).trim().to_string());
            }
            // The other unit its row names (a heat pump's fan coil unit): what it serves.
            // A shared row's other unit (`FC/CU-2`: the outdoor unit serves the indoor one), else
            // another unit its row names.
            let variants = tag_variants(&x.tag);
            let other = variants.iter().find(|v| *v != tag).cloned();
            let named =
                || x.properties.values().map(|v| v.trim().to_ascii_uppercase()).find(|v| *v != *tag && !variants.contains(v) && all_tags.contains(v));
            if let Some(o) = other {
                properties.insert("PAIRED".to_string(), o);
            } else if let Some(serves) = named() {
                properties.insert("SERVES".to_string(), serves);
            }
            let mut bottom = if hung { ceiling } else { elevation.as_ref().map_or(0.0, |(b, _)| *b) };
            if roof && !hung {
                let (part, ft, smade, basis) = roof_support(x, tag, &texts);
                bottom = ft;
                properties.insert("SUPPORT".to_string(), format!("{} {ft:.2} ft", part.replace('_', " ")));
                let mut sp = BTreeMap::new();
                sp.insert("STATUS".to_string(), smade.as_str().to_string());
                sp.insert("BASIS".to_string(), basis.clone());
                sp.insert("UNIT".to_string(), tag.clone());
                let mut ss = BTreeMap::new();
                ss.insert("sheet".to_string(), plan.sheet.number.clone());
                ss.insert("height".to_string(), basis);
                pieces.push(MepEquipment {
                    tag: format!("{tag} {}", if part == "roof_curb" { "CURB" } else { "STAND" }),
                    kind: part.to_string(),
                    level: level.clone(),
                    min,
                    max,
                    bottom_ft: 0.0,
                    height_ft: ft,
                    title: x.title.clone(),
                    properties: sp,
                    sources: ss,
                    confidence: 0.5,
                    ..Default::default()
                });
            }
            pieces.push(MepEquipment {
                tag: tag.clone(),
                kind: x.kind.clone(),
                level: level.clone(),
                min,
                max,
                bottom_ft: bottom,
                height_ft: h_ft,
                round: x.round,
                title: x.title.clone(),
                properties,
                sources,
                confidence: if made.is_drawn() { 0.8 } else { 0.5 },
                ..Default::default()
            });
            if every(x) {
                out.every.push(pieces);
                typed_found.insert(*ti);
            } else {
                // An agreeing outline before a loose one before none.
                let rank = match outlined {
                    Some(_) if loosely(fi) => 1u8,
                    Some(_) => 0,
                    None => 2,
                };
                places.entry(*ti).or_default().push((rank, plan_i, pieces));
            }
        }
    }
    for (ti, (tag, _)) in todo.iter().enumerate() {
        if let Some(mut p) = places.remove(&ti) {
            p.sort_by_key(|(rank, plan_i, _)| (*rank, *plan_i));
            out.candidates.push((tag.clone(), p.into_iter().map(|(_, _, pieces)| pieces).collect()));
        }
    }
    let placed: BTreeSet<&String> = out.candidates.iter().map(|(t, _)| t).collect();
    out.unplaced = todo
        .iter()
        .enumerate()
        .filter(|(i, (t, _))| !placed.contains(t) && !typed_found.contains(i))
        .map(|(_, tx)| tx)
        .map(|(t, x)| {
            let why = if bare_number(t) {
                format!(
                    "{} {} lists it by a bare number; no plan prints it with its kind's letters, and a bare number on a plan is no equipment mark",
                    x.sheet, x.title
                )
            } else {
                format!("{} {} lists it; no mechanical or plumbing plan of a level tags it", x.sheet, x.title)
            };
            (t.clone(), why.trim().to_string())
        })
        .collect();
    out
}

/// A level's own value of `get` (its plan's base point, its plan region's corner), else (a
/// roof with no plan of its own, on the plan of the storey under it) the nearest one's below.
fn own_or_below(sp: &BuildingSpec, level: &str, get: &dyn Fn(&cadaddy_walk3d::Level) -> Option<[f64; 2]>) -> Option<[f64; 2]> {
    let l = sp.level(level)?;
    if let Some(v) = get(l) {
        return Some(v);
    }
    sp.levels
        .iter()
        .filter(|o| o.elevation_ft < l.elevation_ft && get(o).is_some())
        .max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
        .and_then(get)
}

/// Two levels' plan origins, measured the same way: their plans' base points when both have
/// one, else their plan regions' corners (each level's plan is drawn in its own place).
pub(crate) fn origins(sp: &BuildingSpec, a: &str, b: &str) -> Option<([f64; 2], [f64; 2])> {
    let base = |l: &cadaddy_walk3d::Level| l.base.filter(|p| p.iter().all(|v| v.is_finite()));
    let corner = |l: &cadaddy_walk3d::Level| l.region.filter(|r| r.iter().all(|v| v.is_finite())).map(|r| [r[0].min(r[2]), r[1].min(r[3])]);
    match (own_or_below(sp, a, &base), own_or_below(sp, b, &base)) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => Some((own_or_below(sp, a, &corner)?, own_or_below(sp, b, &corner)?)),
    }
}

fn centre(e: &MepEquipment) -> [f64; 2] {
    [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]
}

/// Each built roof unit's refrigerant line set to the unit its schedule row pairs it with
/// (`SERVES`, or the other unit of a shared row: `PAIRED`), when that unit is built: over the roof from the unit to above it, then down to it
/// (`M-REFRIG-LINESET`, inferred): its suction line (`REFRIGERANT`) and its liquid line beside it
/// (`REFRIGERANT LIQUID`), each at the size the drawings print, else the approved submittal's
/// connection size, else the capacity table's, marked as assumed ([`super::refrigsize`]); each
/// line names its size's basis. Units on the plans already (`have`): none twice. How many sets.
pub(crate) fn line_sets(sp: &mut BuildingSpec) -> usize {
    let rule = super::provenance::rule(super::refrigsize::RULE);
    let words = super::refrigsize::Words::load();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut runs: Vec<MepRun> = Vec::new();
    let mut first_sizes: Option<(f64, f64)> = None;
    for e in sp.mep.equipment.iter().filter(|e| is_roof(&e.level)) {
        let Some(serves) = e.properties.get("SERVES").or_else(|| e.properties.get("PAIRED")) else { continue };
        let Some(to) =
            sp.mep.equipment.iter().find(|o| o.tag.eq_ignore_ascii_case(serves) && !matches!(o.kind.as_str(), "roof_curb" | "equipment_stand"))
        else {
            continue;
        };
        if sp.mep.runs.iter().any(|r| r.system == REFRIGERANT && r.id == format!("{}>{}", e.tag, to.tag)) {
            continue;
        }
        let (Some(roof), Some(below), Some((b_roof, b_to))) = (sp.level(&e.level), sp.level(&to.level), origins(sp, &e.level, &to.level)) else {
            continue;
        };
        let from = centre(e);
        let at_to = centre(to);
        // The served unit's spot on the roof's plan, by the two plans' origins.
        let over = [at_to[0] - b_to[0] + b_roof[0], at_to[1] - b_to[1] + b_roof[1]];
        let (suction, liquid) = super::refrigsize::line_sizes(e, to, &words);
        first_sizes.get_or_insert((suction.size_in, liquid.size_in));
        let id = format!("{}>{}", e.tag, to.tag);
        let up = roof.elevation_ft - below.elevation_ft + e.bottom_ft;
        let top_of_to = to.bottom_ft + to.height_ft;
        let sheet = e.sources.get("sheet").cloned().unwrap_or_default();
        let mut pieces: Vec<serde_json::Value> = vec![json!({
            key::SYSTEM: REFRIGERANT, key::LEVEL: e.level, "points": [from, over], "size_in": [suction.size_in, 0.0], "bottoms_ft": [e.bottom_ft],
            "height_source": "rule: at the unit's connections, on its support", "source_sheet": sheet, "id": id,
        })];
        if (roof.name != below.name) && up.is_finite() && up > top_of_to {
            pieces.push(json!({
                key::SYSTEM: REFRIGERANT, key::LEVEL: to.level, "points": [at_to], "size_in": [suction.size_in, 0.0], "bottoms_ft": [top_of_to], "top_ft": up,
                "height_source": "rule: down to the unit it serves", "source_sheet": sheet, "id": id,
            }));
        }
        let mut set: Vec<MepRun> = pieces.into_iter().filter_map(|p| serde_json::from_value::<MepRun>(p).ok()).collect();
        for r in &mut set {
            sized(r, &suction, &rule, &e.tag, &to.tag);
        }
        let mut beside = liquid_beside(&set, &liquid, upf);
        for r in &mut beside {
            sized(r, &liquid, &rule, &e.tag, &to.tag);
        }
        runs.extend(set);
        runs.extend(beside);
    }
    if runs.is_empty() {
        return 0;
    }
    add_line_systems(sp, first_sizes.unwrap_or((rule.default_size_in, rule.default_size_in)));
    let n = runs.iter().filter(|r| r.system == REFRIGERANT && r.top_ft.is_none()).count();
    sp.mep.runs.extend(runs);
    n
}

/// A line set's piece at a line's size, named by what that size is by (inferred, `M-REFRIG-LINESET`).
fn sized(r: &mut MepRun, line: &super::refrigsize::Sized, rule: &super::provenance::PracticeRule, from: &str, to: &str) {
    r.size_in = [line.size_in, 0.0];
    r.size_source = line.source.to_string();
    super::provenance::set_run(r, Made::Inferred, rule.basis_for(&format!("{from} to {to}; {}", line.basis)));
}

/// The liquid line's pieces beside a set's suction pieces (`REFRIGERANT LIQUID`, id `<set> liquid`):
/// the same route moved clear of the suction line, on the roof run's right.
fn liquid_beside(suction: &[MepRun], liquid: &super::refrigsize::Sized, upf: f64) -> Vec<MepRun> {
    let dir = suction.iter().find(|r| r.top_ft.is_none() && r.points.len() >= 2).and_then(|r| {
        let (a, b) = (r.points.first()?, r.points.last()?);
        Some([b[0] - a[0], b[1] - a[1]])
    });
    let side = match dir.map(|[dx, dy]| (dx, dy, dx.hypot(dy))) {
        Some((dx, dy, len)) if len.is_finite() && len > 1e-9 => [dy / len, -dx / len],
        _ => [1.0, 0.0],
    };
    suction
        .iter()
        .map(|r| {
            let apart = ((r.size_in[0] + liquid.size_in) / 2.0 + LINE_GAP_IN) * upf / 12.0;
            let mut l = r.clone();
            l.system = REFRIGERANT_LIQUID.into();
            l.id = format!("{} liquid", r.id);
            l.points = r.points.iter().map(|p| [p[0] + side[0] * apart, p[1] + side[1] * apart]).collect();
            l.storey_points.clear();
            l.objects.clear();
            l.corrections.clear();
            l
        })
        .collect()
}

/// The line set systems, when the spec has none yet: the suction line's and the liquid line's.
fn add_line_systems(sp: &mut BuildingSpec, (suction, liquid): (f64, f64)) {
    for (name, size) in [(REFRIGERANT, suction), (REFRIGERANT_LIQUID, liquid)] {
        if !sp.mep.systems.iter().any(|s| s.name == name) {
            sp.mep.systems.push(cadaddy_walk3d::MepSystem {
                name: name.into(),
                layer: "M-REFR".into(),
                kind: cadaddy_walk3d::MepKind::Pipe,
                size_in: [size, 0.0],
                bottom_ft: 0.0,
                show: true,
                duct_type: None,
                color_index: 0,
            });
        }
    }
}

/// The line sets sized again (Q6751: after the units took their submittals' connection sizes):
/// each set [`line_sets`] laid that no one has edited since keeps its route and takes the sizes
/// the units now give; its liquid line is laid beside it again (added where an older build laid
/// none). A set one of whose pieces someone edited stays as it is. How many sets.
pub(crate) fn relay_line_sets(sp: &mut BuildingSpec) -> usize {
    let rule = super::provenance::rule(super::refrigsize::RULE);
    let words = super::refrigsize::Words::load();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let ours = |r: &MepRun| r.made == Made::Inferred && r.basis.starts_with(super::refrigsize::RULE) && r.edited_by.trim().is_empty() && !r.reviewed;
    let set_of = |r: &MepRun| r.id.trim_end_matches(" liquid").to_string();
    // Each set: whether every piece of it is ours.
    let mut sets: BTreeMap<String, bool> = BTreeMap::new();
    for r in sp.mep.runs.iter().filter(|r| r.system == REFRIGERANT || r.system == REFRIGERANT_LIQUID) {
        let all = sets.entry(set_of(r)).or_insert(true);
        *all = *all && ours(r);
    }
    let unit =
        |tag: &str| sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(tag) && !matches!(e.kind.as_str(), "roof_curb" | "equipment_stand"));
    let mut todo: Vec<(String, String, String, super::refrigsize::Sized, super::refrigsize::Sized)> = Vec::new();
    for (id, all) in &sets {
        let Some((a, b)) = id.split_once('>') else { continue };
        if let (true, Some(e), Some(to)) = (*all, unit(a), unit(b)) {
            let (s, l) = super::refrigsize::line_sizes(e, to, &words);
            todo.push((id.clone(), e.tag.clone(), to.tag.clone(), s, l));
        }
    }
    let mut n = 0usize;
    let mut first: Option<(f64, f64)> = None;
    for (id, from, to, s, l) in todo {
        let mut suction: Vec<MepRun> = Vec::new();
        for r in sp.mep.runs.iter_mut().filter(|r| r.system == REFRIGERANT && r.id == id) {
            sized(r, &s, &rule, &from, &to);
            suction.push(r.clone());
        }
        if suction.is_empty() {
            continue;
        }
        sp.mep.runs.retain(|r| !(r.system == REFRIGERANT_LIQUID && set_of(r) == id));
        let mut beside = liquid_beside(&suction, &l, upf);
        for r in &mut beside {
            sized(r, &l, &rule, &from, &to);
        }
        sp.mep.runs.extend(beside);
        first.get_or_insert((s.size_in, l.size_in));
        n += 1;
    }
    if let Some(f) = first {
        add_line_systems(sp, f);
    }
    n
}

/// Each device whose mark names a built unit (`HP` over `3` on an electrical plan: heat pump 3)
/// moved to that unit: its level, the unit's side nearest where its plan drew it, half way up
/// the unit (`E-CONN-AT-UNIT`). A mark on the plan of the storey under a roof unit follows the
/// unit onto the roof. Devices a room's own unit takes (`connect_to_equipment`) are left alone.
/// How many moved.
pub(crate) fn follow_units(equipment: &[MepEquipment], devices: &mut [super::readers::ReadDevice]) -> usize {
    let rule = super::provenance::rule("E-CONN-AT-UNIT");
    let mut n = 0usize;
    for dv in devices.iter_mut() {
        let tag = dv.equipment.trim();
        if tag.is_empty() || dv.aff_note.starts_with("connection") {
            continue;
        }
        let Some(e) = equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(tag) && !matches!(e.kind.as_str(), "roof_curb" | "equipment_stand"))
        else {
            continue;
        };
        // Only a unit built from a schedule row (one a plan placed); a typical room's stamped
        // unit has its own connection rules.
        if !e.sources.contains_key("schedule") {
            continue;
        }
        let (x0, x1) = (e.min[0].min(e.max[0]), e.min[0].max(e.max[0]));
        let (y0, y1) = (e.min[1].min(e.max[1]), e.min[1].max(e.max[1]));
        if !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) {
            continue;
        }
        // The side nearest its drawn spot, else (drawn over it) the nearest edge.
        let p = [dv.at[0].clamp(x0, x1), dv.at[1].clamp(y0, y1)];
        let to_edge = [(p[0] - x0, [x0, p[1]]), (x1 - p[0], [x1, p[1]]), (p[1] - y0, [p[0], y0]), (y1 - p[1], [p[0], y1])];
        let at = to_edge.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(p, |(_, q)| *q);
        let sheet = e.sources.get("sheet").cloned().unwrap_or_default();
        let from = if dv.level.is_empty() { String::from("?") } else { dv.level.clone() };
        dv.at = at;
        dv.level.clone_from(&e.level);
        let mid = e.bottom_ft + e.height_ft / 2.0;
        dv.aff_in = Some((mid * 12.0).clamp(1.0, 239.0));
        dv.aff_note = format!("connection to {} at the unit ({sheet}; its mark drawn on {} level {from}); {}", e.tag, dv.sheet, rule.basis_for(""));
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, Space};

    fn chosen(mut r: Read) -> Read {
        r.choose(|_| true);
        r
    }

    #[test]
    fn a_shared_row_names_both_units() {
        assert_eq!(tag_variants("FC/CU-2"), vec!["FC-2".to_string(), "CU-2".to_string()]);
        assert_eq!(tag_variants("hp-7"), vec!["HP-7".to_string()]);
        assert_eq!(tag_variants("CU-1/CU-2"), vec!["CU-1".to_string(), "CU-2".to_string()]);
    }

    #[test]
    fn the_air_device_schedule_gives_each_type_by_its_mark() {
        let table = |title: &str, columns: &[&str], rows: &[&[&str]]| equip_reader::Table {
            sheet: "M-0".into(),
            title: title.into(),
            columns: columns.iter().map(|c| (*c).to_string()).collect(),
            rows: rows
                .iter()
                .map(|r| columns.iter().zip(r.iter()).filter(|(_, v)| !v.is_empty()).map(|(c, v)| ((*c).to_string(), (*v).to_string())).collect())
                .collect(),
        };
        let tables = [
            // A mark column first, its title naming grilles, registers and diffusers.
            table(
                "GRILLE, REGISTER, AND DIFFUSER SCHEDULE",
                &["MARK", "MANUFACTURER", "MODEL", "FACE SIZE (IN)"],
                &[&["SD-1", "MAKER A", "SQUARE CONE", "12\"x12\""], &["RG-1", "MAKER A", "BAR GRILLE", "SEE PLAN"], &["NOTES:", "", "", ""]],
            ),
            // Another office's: its type column last, another title; a mark already read keeps
            // its first row.
            table("AIR DEVICE SCHEDULE", &["DESCRIPTION", "NECK", "TYPE"], &[&["LINEAR SLOT", "8", "LD-2"], &["OTHER", "6", "SD-1"]]),
            // Not an air device schedule.
            table("EXHAUST FAN SCHEDULE", &["MARK", "CFM"], &[&["EF-1", "75"]]),
        ];
        let got = air_device_types(&tables);
        let marks: Vec<&str> = got.iter().map(|t| t.tag.as_str()).collect();
        assert_eq!(marks, ["SD-1", "RG-1", "LD-2"]);
        assert_eq!(got[0].properties.get("MODEL").map(String::as_str), Some("SQUARE CONE"));
        assert!(!got[0].properties.contains_key("MARK"));
        assert_eq!(got[2].properties.get("DESCRIPTION").map(String::as_str), Some("LINEAR SLOT"));
        assert_eq!(got[2].source, "M-0");
    }

    #[test]
    fn a_roof_is_known_by_its_name_or_code() {
        assert!(is_roof("Roof"));
        assert!(is_roof("R"));
        assert!(is_roof("HIGH ROOF"));
        assert!(!is_roof("Level 4"));
        assert!(!is_roof("4"));
    }

    fn text(d: &mut Drawing, v: &str, x: f64, y: f64) {
        let t = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(x, y, 0.0),
            align_pt: None,
            height: 9.0,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::Left,
            valign: cadaddy_doc::VAlign::Baseline,
        };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::Text(t));
    }

    fn rect(d: &mut Drawing, lo: [f64; 2], hi: [f64; 2]) {
        let vertices = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]]
            .iter()
            .map(|p| cadaddy_geom::PolyVertex::with_bulge(cadaddy_geom::Vec2::new(p[0], p[1]), 0.0))
            .collect();
        let pl = cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::LwPolyline(pl));
    }

    #[test]
    fn a_split_tag_is_found_by_its_letters_and_number() {
        let mut d = Drawing::default();
        // Two tags side by side, each number under its letters.
        text(&mut d, "HP", 100.0, 100.0);
        text(&mut d, "8", 102.0, 82.0);
        text(&mut d, "HP", 172.0, 100.0);
        text(&mut d, "9", 174.0, 82.0);
        let t = plan_texts(&d);
        let (a, _) = find_tag(&t, "HP-8").unwrap_or_else(|| panic!("HP-8"));
        let (b, _) = find_tag(&t, "HP-9").unwrap_or_else(|| panic!("HP-9"));
        assert!(a[0] < 110.0 && b[0] > 160.0, "{a:?} {b:?}");
        assert!(find_tag(&t, "HP-5").is_none());
    }

    #[test]
    fn the_units_outline_is_the_one_its_size_agrees_with_not_the_tag_bubble() {
        let mut d = Drawing::default();
        // Tag box round `OAU` / `2`, a 2 ft square nearer, and the 8 x 7 ft unit (inches).
        text(&mut d, "OAU", 100.0, 100.0);
        text(&mut d, "2", 110.0, 82.0);
        rect(&mut d, [94.0, 76.0], [144.0, 114.0]);
        rect(&mut d, [150.0, 60.0], [174.0, 84.0]);
        rect(&mut d, [160.0, 0.0], [256.0, 84.0]);
        let sheet = SheetRef {
            number: "M-9".into(),
            level: "R".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 1000.0, 500.0],
            ..Default::default()
        };
        let x = Scheduled {
            tag: "OAU-2".into(),
            kind: "outdoor_air_unit".into(),
            kind_from: "title".into(),
            sheet: "M-0".into(),
            title: "OUTDOOR AIR UNIT SCHEDULE".into(),
            ..Default::default()
        };
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let r = chosen(place(std::slice::from_ref(&x), std::slice::from_ref(&plan), &[], &[])).equipment;
        let unit = r.iter().find(|e| e.tag == "OAU-2").unwrap_or_else(|| panic!("no unit: {:?}", r.iter().map(|e| &e.tag).collect::<Vec<_>>()));
        assert_eq!(unit.level, "Roof");
        assert_eq!((unit.min, unit.max), ([160.0, 0.0], [256.0, 84.0]), "the 8 x 7 ft outline");
        assert_eq!(unit.properties.get("STATUS").map(String::as_str), Some("drawn"));
        // On the roof, on a curb (a ducted unit), its bottom the curb's top, the curb inferred.
        let curb = r.iter().find(|e| e.kind == "roof_curb").unwrap_or_else(|| panic!("no curb"));
        assert!(unit.bottom_ft > 0.9 && (unit.bottom_ft - curb.height_ft).abs() < 1e-9, "{} {}", unit.bottom_ft, curb.height_ft);
        assert_eq!(curb.properties.get("STATUS").map(String::as_str), Some("inferred"));
        assert!(curb.properties.get("BASIS").is_some_and(|b| b.starts_with("M-ROOF-CURB")));
    }

    #[test]
    fn a_heat_pump_on_the_roof_goes_on_a_stand_and_its_connection_follows_it() {
        let mut d = Drawing::default();
        text(&mut d, "HP", 100.0, 100.0);
        text(&mut d, "7", 102.0, 82.0);
        // The 3 ft unit below its tag.
        rect(&mut d, [90.0, 20.0], [126.0, 56.0]);
        let sheet = SheetRef {
            number: "M-9".into(),
            level: "R".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 1000.0, 500.0],
            ..Default::default()
        };
        let x = Scheduled {
            tag: "HP-7".into(),
            kind: "heat_pump".into(),
            kind_from: "title".into(),
            sheet: "M-0".into(),
            title: "HEAT PUMP SCHEDULE".into(),
            ..Default::default()
        };
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let r = chosen(place(std::slice::from_ref(&x), std::slice::from_ref(&plan), &[], &[]));
        let unit = r.equipment.iter().find(|e| e.tag == "HP-7").unwrap_or_else(|| panic!("no unit"));
        assert_eq!((unit.min, unit.max), ([90.0, 20.0], [126.0, 56.0]));
        assert!(r.equipment.iter().any(|e| e.kind == "equipment_stand" && e.tag == "HP-7 STAND"));
        // Its electrical mark, read on the plan of the storey under the roof.
        let mut dv = vec![super::super::readers::ReadDevice {
            tag: "HP".into(),
            at: [300.0, 40.0],
            sheet: "E-9".into(),
            level: "4".into(),
            equipment: "HP-7".into(),
            ..Default::default()
        }];
        assert_eq!(follow_units(&r.equipment, &mut dv), 1);
        let dv = dv.first().unwrap_or_else(|| panic!("device"));
        assert_eq!(dv.level, "Roof");
        assert_eq!(dv.at, [126.0, 40.0], "at the unit's side nearest where it was drawn");
        let mid = (unit.bottom_ft + unit.height_ft / 2.0) * 12.0;
        assert!(dv.aff_in.is_some_and(|h| (h - mid).abs() < 1e-6), "{:?} vs {mid}", dv.aff_in);
        assert!(dv.aff_note.starts_with("connection to HP-7 at the unit"));
    }

    fn pline(d: &mut Drawing, pts: &[[f64; 2]], closed: bool) {
        let vertices = pts.iter().map(|p| cadaddy_geom::PolyVertex::with_bulge(cadaddy_geom::Vec2::new(p[0], p[1]), 0.0)).collect();
        let pl = cadaddy_doc::LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::LwPolyline(pl));
    }

    fn roof_sheet() -> SheetRef {
        SheetRef {
            number: "M-9".into(),
            level: "R".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 1000.0, 500.0],
            ..Default::default()
        }
    }

    fn roof_unit(tag: &str, kind: &str, size_ft: Option<[f64; 3]>) -> Scheduled {
        Scheduled {
            tag: tag.into(),
            kind: kind.into(),
            kind_from: "title".into(),
            sheet: "M-0".into(),
            title: "HEAT PUMP SCHEDULE".into(),
            size_ft,
            ..Default::default()
        }
    }

    /// Share of `a`'s area inside `b`.
    fn overlap(a: &MepEquipment, lo: [f64; 2], hi: [f64; 2]) -> f64 {
        let w = (a.max[0].min(hi[0]) - a.min[0].max(lo[0])).max(0.0);
        let h = (a.max[1].min(hi[1]) - a.min[1].max(lo[1])).max(0.0);
        w * h / ((a.max[0] - a.min[0]) * (a.max[1] - a.min[1]))
    }

    /// Q6752: a unit drawn with its long side north-south is built that way, at the drawn
    /// outline's centre, its plan size the schedule's (W 33 D 13 in) whichever way the schedule
    /// lists it, never the schedule's width laid along x.
    #[test]
    fn a_unit_drawn_long_side_north_south_is_built_that_way_at_its_outline() {
        let mut d = Drawing::default();
        text(&mut d, "HP", 160.0, 120.0);
        text(&mut d, "3", 163.0, 102.0);
        // Drawn a little over its size (14 x 34 in), long side vertical.
        rect(&mut d, [200.0, 100.0], [214.0, 134.0]);
        let sheet = roof_sheet();
        let x = roof_unit("HP-3", "heat_pump", Some([33.0 / 12.0, 13.0 / 12.0, 2.5]));
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let r = chosen(place(std::slice::from_ref(&x), std::slice::from_ref(&plan), &[], &[]));
        let unit = r.equipment.iter().find(|e| e.tag == "HP-3").unwrap_or_else(|| panic!("no unit: {:?}", r.unplaced));
        let (w, dp) = (unit.max[0] - unit.min[0], unit.max[1] - unit.min[1]);
        assert!((w - 13.0).abs() < 1e-6 && (dp - 33.0).abs() < 1e-6, "13 (x) by 33 (y): {:?} {:?}", unit.min, unit.max);
        let c = [(unit.min[0] + unit.max[0]) / 2.0, (unit.min[1] + unit.max[1]) / 2.0];
        assert!((c[0] - 207.0).abs() < 1e-6 && (c[1] - 117.0).abs() < 1e-6, "at the outline's centre: {c:?}");
        assert!(overlap(unit, [200.0, 100.0], [214.0, 134.0]) >= 0.9);
        assert_eq!(unit.properties.get("STATUS").map(String::as_str), Some("drawn"));
        assert!(unit.sources.get("outline").is_some_and(|o| o.contains("14.0 x 34.0 in drawn")), "{:?}", unit.sources);
    }

    /// Q6752: two roof units side by side with no schedule size, each tag about as near the
    /// other's unit (a square heat pump with its tag left of it, a narrow split-system unit
    /// with its tag below between them) and a keynote's hexagon with its leader by the first
    /// tag: each unit takes its own drawn outline, the narrow one north-south, and the keynote's
    /// bubble is no unit.
    #[test]
    fn side_by_side_units_each_take_their_own_outline_not_a_keynote_bubble() {
        let mut d = Drawing::default();
        text(&mut d, "HP", 161.0, 494.0);
        text(&mut d, "9", 166.0, 475.0);
        text(&mut d, "AHP", 271.0, 424.0);
        text(&mut d, "2", 281.0, 405.0);
        // The heat pump: a 35 in square right of its tag.
        rect(&mut d, [216.0, 459.0], [251.0, 494.0]);
        // The split system's outdoor unit: 10 x 30 in, drawn open (three sides).
        pline(&mut d, &[[303.0, 459.0], [313.0, 459.0], [313.0, 489.0], [303.0, 489.0]], false);
        // Keynote 2: its hexagon and leader in one stroke, its number inside.
        pline(
            &mut d,
            &[
                [174.0, 402.0],
                [157.0, 429.0],
                [150.0, 429.0],
                [144.0, 418.0],
                [132.0, 418.0],
                [126.0, 429.0],
                [132.0, 439.0],
                [144.0, 439.0],
                [150.0, 429.0],
            ],
            false,
        );
        text(&mut d, "2", 135.0, 425.0);
        let sheet = roof_sheet();
        let rows = [roof_unit("HP-9", "heat_pump", None), roof_unit("AHP-2", "split_system", None)];
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let r = chosen(place(&rows, std::slice::from_ref(&plan), &[], &[]));
        let unit = |t: &str| r.equipment.iter().find(|e| e.tag == t).unwrap_or_else(|| panic!("{t}: {:?}", r.unplaced));
        let hp = unit("HP-9");
        assert_eq!((hp.min, hp.max), ([216.0, 459.0], [251.0, 494.0]), "the heat pump at its square");
        let ahp = unit("AHP-2");
        assert_eq!((ahp.min, ahp.max), ([303.0, 459.0], [313.0, 489.0]), "the narrow unit as drawn, north-south");
        assert!(r.equipment.iter().all(|e| e.min[0] >= 200.0), "nothing at the keynote's bubble: {:?}", r.equipment);
    }

    #[test]
    fn a_kinds_usual_size_takes_a_narrow_unit_never_a_sliver() {
        // A 3 ft square usual size: a side-discharge unit 10 x 30 in is one, a 12 x 3.8 in box
        // (a pipe's, a label's) or a 9 ft box is not.
        assert!(usual_size_error(10.0 / 12.0, 30.0 / 12.0, [3.0, 3.0]).is_some());
        assert!(usual_size_error(35.0 / 12.0, 35.0 / 12.0, [3.0, 3.0]).is_some_and(|e| e < 0.05));
        assert!(usual_size_error(12.0 / 12.0, 3.8 / 12.0, [2.0, 2.0]).is_none());
        assert!(usual_size_error(9.0, 7.0, [3.0, 3.0]).is_none());
        // The square fits its usual size better than the narrow unit does.
        assert!(usual_size_error(35.0 / 12.0, 35.0 / 12.0, [3.0, 3.0]) < usual_size_error(10.0 / 12.0, 30.0 / 12.0, [3.0, 3.0]));
    }

    /// Q6702: a plan that prints its set's schedule beside its drawing (a small set's roof
    /// plan) is read for that schedule: each unit is built where the plan tags it (RTU-1 by its
    /// outline, its tag written `RTU1`), never at the schedule's own tag cell.
    #[test]
    fn a_plans_own_schedule_is_read_and_its_tag_cells_are_no_units() {
        let mut d = Drawing::default();
        // The schedule at the sheet's right, cells 10 ft x 2.5 ft at the plan's scale.
        let (x0, y0, w, h) = (2000.0, 900.0, 120.0, 30.0);
        text(&mut d, "ROOFTOP UNIT SCHEDULE", x0 + 10.0, y0 + 10.0);
        for (r, row) in [["TAG", "TONS", "MCA"], ["RTU-1", "5", "32"], ["RTU-2", "3", "21"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                let (x, y) = (x0 + w * c as f64, y0 - h * r as f64);
                rect(&mut d, [x, y - h], [x + w, y]);
                text(&mut d, v, x + 10.0, y - h + 10.0);
            }
        }
        // The plan: RTU-1's 10 x 6 ft outline with its tag written RTU1 by it; RTU-2 tagged alone.
        rect(&mut d, [100.0, 100.0], [220.0, 172.0]);
        text(&mut d, "RTU1", 120.0, 190.0);
        text(&mut d, "RTU-2", 600.0, 300.0);
        let sheet = SheetRef {
            number: "M-2".into(),
            level: "R".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 3000.0, 1500.0],
            ..Default::default()
        };
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let r = chosen(read(&[], std::slice::from_ref(&plan), &[], &[]));
        assert_eq!((r.tables, r.scheduled), (1, 2), "the plan's own schedule is read");
        let unit = |t: &str| r.equipment.iter().find(|e| e.tag == t).unwrap_or_else(|| panic!("{t} built: {:?}", r.unplaced));
        let one = unit("RTU-1");
        assert_eq!((one.kind.as_str(), one.min, one.max), ("rtu", [100.0, 100.0], [220.0, 172.0]), "RTU-1 at its outline by its tag");
        assert_eq!(one.properties.get("MCA").map(String::as_str), Some("32"), "its electrical data on it");
        let two = unit("RTU-2");
        assert!(two.min[0] < 600.0 && two.max[0] > 600.0 && two.min[1] < 300.0 && two.max[1] > 300.0, "RTU-2 at its tag: {two:?}");
        assert!(r.equipment.iter().all(|e| e.max[0] < x0), "nothing built on the schedule: {:?}", r.equipment);
    }

    #[test]
    fn built_equipment_is_not_built_twice_and_an_untagged_row_is_listed() {
        let d = Drawing::default();
        let sheet = SheetRef {
            number: "M-9".into(),
            level: "2".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, 0.0, 10.0, 10.0],
            ..Default::default()
        };
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let rows = vec![
            Scheduled { tag: "PTAC-1".into(), kind: "ptac".into(), sheet: "M-0".into(), title: "PTAC SCHEDULE".into(), ..Default::default() },
            Scheduled {
                tag: "WH-9".into(),
                kind: "water_heater".into(),
                sheet: "M-0".into(),
                title: "WATER HEATER SCHEDULE".into(),
                ..Default::default()
            },
        ];
        let have = vec![MepEquipment { tag: "PTAC-1".into(), kind: "ptac".into(), level: "Level 2".into(), ..Default::default() }];
        let r = chosen(place(&rows, std::slice::from_ref(&plan), &have, &[]));
        assert_eq!(r.already, 1);
        assert!(r.equipment.is_empty());
        assert_eq!(r.unplaced.len(), 1);
        assert_eq!(r.unplaced.first().map(|u| u.0.as_str()), Some("WH-9"));
    }

    fn unit(tag: &str, kind: &str, lo: [f64; 2], hi: [f64; 2], sheet: &str) -> MepEquipment {
        let mut sources = BTreeMap::new();
        sources.insert("sheet".to_string(), sheet.to_string());
        MepEquipment { tag: tag.into(), kind: kind.into(), level: "Level 1".into(), min: lo, max: hi, sources, confidence: 0.7, ..Default::default() }
    }

    /// Q6579: one air handler read twice off one sheet, by a room-sized box its letters alone
    /// were read by (`AHU`, 40 x 20 ft) and by its whole tag (`AHU-1`, its own 6 x 4 ft box
    /// inside it), is one unit `AHU-1` in its own box; a fan's `EF` touching `EF-1` is one. Two
    /// units stay two: one type tag twice (back to back 2 ft apart), letters alone 2 ft from a
    /// numbered tag, touching but off two sheets or in two rooms, another kind, another level,
    /// two numbers.
    #[test]
    fn one_unit_read_by_its_tag_with_and_without_its_number_is_one() {
        let upf = 12.0;
        let ft = |x: f64| x * upf;
        let mut eq = vec![
            unit("AHU", "ahu", [ft(0.0), ft(0.0)], [ft(40.0), ft(20.0)], "A-1"),
            unit("AHU-1", "ahu", [ft(10.0), ft(5.0)], [ft(16.0), ft(9.0)], "A-1"),
            unit("EF-1", "exhaust_fan", [ft(100.0), ft(0.0)], [ft(102.0), ft(2.0)], "M-1"),
            unit("EF", "exhaust_fan", [ft(102.2), ft(0.0)], [ft(104.0), ft(2.0)], "M-1"),
            // A type tag two fans share, back to back 2 ft apart; letters alone and the type
            // 2 ft apart (a typical room's stamped fan beside its neighbour's).
            unit("EF-2", "exhaust_fan", [ft(110.0), ft(0.0)], [ft(112.0), ft(2.0)], "M-1"),
            unit("EF-2", "exhaust_fan", [ft(114.0), ft(0.0)], [ft(116.0), ft(2.0)], "M-1"),
            unit("EF", "exhaust_fan", [ft(118.0), ft(0.0)], [ft(120.0), ft(2.0)], "M-1"),
            // Touching but off another sheet.
            unit("EF-3", "exhaust_fan", [ft(130.0), ft(0.0)], [ft(132.0), ft(2.0)], "M-1"),
            unit("EF", "exhaust_fan", [ft(132.0), ft(0.0)], [ft(134.0), ft(2.0)], "M-2"),
            unit("RTU", "rtu", [ft(200.0), ft(0.0)], [ft(210.0), ft(6.0)], "M-1"),
            unit("AHU-2", "ahu", [ft(200.0), ft(0.0)], [ft(208.0), ft(5.0)], "M-1"),
            unit("VAV-1", "vav", [ft(300.0), ft(0.0)], [ft(302.0), ft(1.0)], "M-1"),
            unit("VAV-2", "vav", [ft(302.5), ft(0.0)], [ft(305.0), ft(1.0)], "M-1"),
        ];
        let mut upper = unit("AHU", "ahu", [ft(10.0), ft(5.0)], [ft(16.0), ft(9.0)], "A-2");
        upper.level = "Level 2".into();
        eq.push(upper);
        for (tag, x, room) in [("EF-4", 140.0, "103"), ("EF", 142.0, "105")] {
            let mut e = unit(tag, "exhaust_fan", [ft(x), ft(50.0)], [ft(x + 2.0), ft(52.0)], "M-1");
            e.properties.insert("room".into(), room.into());
            eq.push(e);
        }
        let merged = merge_tag_variants(&mut eq, upf);
        assert_eq!(merged, vec!["AHU into AHU-1 (Level 1)".to_string(), "EF into EF-1 (Level 1)".to_string()]);
        let tags: Vec<&str> = eq.iter().map(|e| e.tag.as_str()).collect();
        assert_eq!(tags, ["AHU-1", "EF-1", "EF-2", "EF-2", "EF", "EF-3", "EF", "RTU", "AHU-2", "VAV-1", "VAV-2", "AHU", "EF-4", "EF"]);
        assert_eq!(eq.get(11).map(|e| e.level.as_str()), Some("Level 2"));
        let ahu = eq.first().expect("AHU-1");
        // Its own box, not the room-sized one.
        assert_eq!((ahu.min, ahu.max), ([ft(10.0), ft(5.0)], [ft(16.0), ft(9.0)]));
        assert!(ahu.sources.get("merged").is_some_and(|m| m.contains("AHU-1 and AHU")), "{:?}", ahu.sources);
        // Two kinds' tags never merge, whatever their letters.
        assert_eq!(variant_pair("AHU", "AHU-1"), Some(false));
        assert_eq!(variant_pair("AHU-1", "AHU-1"), None);
        assert_eq!(variant_pair("AHU-1", "AHU 1"), None);
        assert_eq!(variant_pair("AHU-1", "AHU-2"), None);
        assert_eq!(variant_pair("EF", "EF"), None);
        assert_eq!(variant_pair("1", "1"), None);
    }

    fn ahu_schedule_row(tag: &str) -> Scheduled {
        let mut properties = BTreeMap::new();
        properties.insert("TAG".to_string(), tag.to_string());
        properties.insert("MODEL".to_string(), "MODEL-X".to_string());
        Scheduled {
            tag: tag.into(),
            kind: "ahu".into(),
            kind_from: "title".into(),
            sheet: "M-0".into(),
            title: "AIR HANDLING UNIT SCHEDULE".into(),
            properties,
            ..Default::default()
        }
    }

    /// Q6579: an air handling unit schedule printing a bare `1` in its tag column. Its row is the
    /// unit the job built as `AHU-1` (by its kind's letters), never a stray `1` on a plan with an
    /// outline by it; with no such unit and no plan printing `AHU-1`, the row is listed (a bare
    /// number is no equipment mark), not built at the `1`; with only a unit tagged `AHU` alone,
    /// it is that unit's row.
    #[test]
    fn a_bare_number_in_a_schedule_is_its_kinds_tag_and_no_stray_number_on_a_plan() {
        let sheet = SheetRef {
            number: "M-1".into(),
            level: "1".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, 0.0, 2000.0, 2000.0],
            ..Default::default()
        };
        // A keynote `1` with an outline the size of an air handler beside it.
        let mut d = Drawing::default();
        text(&mut d, "1", 500.0, 500.0);
        rect(&mut d, [520.0, 480.0], [616.0, 540.0]);
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let plans = std::slice::from_ref(&plan);

        // Built as AHU-1 (and read again as AHU) already.
        let have = vec![unit("AHU", "ahu", [0.0, 0.0], [96.0, 60.0], "A-1"), unit("AHU-1", "ahu", [5.0, 5.0], [101.0, 65.0], "A-1")];
        let mut rows = vec![ahu_schedule_row("1")];
        qualify_numbers(&mut rows, plans, &have);
        assert_eq!(rows.first().map(|x| x.tag.as_str()), Some("AHU-1"));
        assert!(rows.first().is_some_and(|x| x.tag_basis.contains("prints 1 in its tag column")), "{:?}", rows.first());
        let r = chosen(place(&rows, plans, &have, &[]));
        assert!(r.equipment.is_empty(), "nothing is built at the stray 1: {:?}", r.equipment);
        assert_eq!(r.already, 1);
        let mut eq = have.clone();
        merge_tag_variants(&mut eq, 12.0);
        let typed = type_built(&rows, &mut eq, &|_, r| r.to_string());
        assert_eq!(typed.by_tag, 1);
        assert_eq!(eq.len(), 1);
        let e = eq.first().expect("AHU-1");
        assert_eq!((e.tag.as_str(), e.properties.get("MODEL").map(String::as_str)), ("AHU-1", Some("MODEL-X")));
        assert!(e.sources.get("tag").is_some_and(|t| t.contains("built as AHU-1")), "{:?}", e.sources);

        // Nothing of its kind built, no plan printing AHU-1: listed, not built at the `1`.
        let mut rows = vec![ahu_schedule_row("1")];
        qualify_numbers(&mut rows, plans, &[]);
        assert_eq!(rows.first().map(|x| x.tag.as_str()), Some("1"));
        let r = chosen(place(&rows, plans, &[], &[]));
        assert!(r.equipment.is_empty(), "{:?}", r.equipment);
        assert!(r.unplaced.first().is_some_and(|(t, why)| t == "1" && why.contains("bare number")), "{:?}", r.unplaced);

        // A plan printing `AHU` with `1` by it: that is its tag, built there.
        let mut d2 = Drawing::default();
        text(&mut d2, "AHU", 1000.0, 1000.0);
        text(&mut d2, "1", 1003.0, 985.0);
        let plan2 = PlanIn { sheet: &sheet, drawing: &d2, sheet_upf: 12.0, upf: 12.0 };
        let mut rows = vec![ahu_schedule_row("1")];
        qualify_numbers(&mut rows, std::slice::from_ref(&plan2), &[]);
        assert_eq!(rows.first().map(|x| x.tag.as_str()), Some("AHU-1"));
        let r = chosen(place(&rows, std::slice::from_ref(&plan2), &[], &[]));
        assert_eq!(r.equipment.iter().map(|e| e.tag.as_str()).collect::<Vec<_>>(), ["AHU-1"]);

        // Only a unit tagged `AHU` alone: the row is its.
        let have = vec![unit("AHU", "ahu", [0.0, 0.0], [96.0, 60.0], "A-1")];
        let mut rows = vec![ahu_schedule_row("1")];
        qualify_numbers(&mut rows, plans, &have);
        assert_eq!(rows.first().map(|x| x.tag.as_str()), Some("AHU-1"));
        let r = chosen(place(&rows, plans, &have, &[]));
        assert!(r.equipment.is_empty() && r.unplaced.is_empty(), "{:?} {:?}", r.equipment, r.unplaced);
        let mut eq = have.clone();
        let typed = type_built(&rows, &mut eq, &|_, r| r.to_string());
        assert_eq!(typed.by_room, 1);
        assert_eq!(eq.first().map(|e| (e.tag.as_str(), e.properties.get("MODEL").cloned())), Some(("AHU-1", Some("MODEL-X".to_string()))));
    }

    /// Q6579: a unit's box far bigger than it can be (a third of the building) takes its
    /// schedule's size, else its kind's usual size, at its centre, said so; a box that agrees,
    /// a unit placed from its schedule and a kind with no usual size (a panel) stay.
    #[test]
    fn an_equipment_box_far_bigger_than_the_unit_takes_its_size() {
        let upf = 12.0;
        let ft = |x: f64| x * upf;
        let mut sized = ahu_schedule_row("AHU-1");
        sized.size_ft = Some([10.0, 6.0, 5.0]);
        let mut placed = unit("AHU-3", "ahu", [0.0, 0.0], [ft(40.0), ft(20.0)], "M-1");
        placed.sources.insert("position".into(), "its tag".into());
        placed.sources.insert("outline".into(), "outline".into());
        let mut eq = vec![
            unit("AHU-1", "ahu", [0.0, 0.0], [ft(40.0), ft(20.0)], "A-1"),
            unit("AHU-2", "ahu", [0.0, 0.0], [ft(30.0), ft(20.0)], "A-1"),
            unit("AHU-4", "ahu", [0.0, 0.0], [ft(9.0), ft(6.0)], "A-1"),
            // A box squarer than its unit (its tag's box), no bigger than twice it each way.
            unit("FCU-9", "fan_coil_unit", [0.0, 0.0], [ft(4.3), ft(4.3)], "M-1"),
            placed,
            unit("P1", "panel", [0.0, 0.0], [ft(40.0), ft(20.0)], "E-1"),
        ];
        assert_eq!(fit_oversized(&[sized], &mut eq, upf), 2);
        let size = |e: &MepEquipment| [(e.max[0] - e.min[0]) / upf, (e.max[1] - e.min[1]) / upf];
        let got: Vec<[f64; 2]> = eq.iter().map(size).collect();
        let got: Vec<[f64; 2]> = got.iter().map(|g| g.map(|v| (v * 10.0).round() / 10.0)).collect();
        assert_eq!(got, [[10.0, 6.0], [8.0, 5.0], [9.0, 6.0], [4.3, 4.3], [40.0, 20.0], [40.0, 20.0]]);
        let first = eq.first().expect("AHU-1");
        assert_eq!(first.min, [ft(15.0), ft(7.0)], "at the box's centre");
        assert!(first.sources.get("outline").is_some_and(|o| o.contains("schedule's size")), "{:?}", first.sources);
        assert_eq!(first.properties.get("STATUS").map(String::as_str), Some("derived"));
        assert_eq!(eq.get(1).and_then(|e| e.properties.get("STATUS")).map(String::as_str), Some("inferred"));
    }

    #[test]
    fn a_line_set_runs_over_the_roof_and_down_to_the_unit_it_serves() {
        let lv = |name: &str, el: f64, base: Option<[f64; 2]>| cadaddy_walk3d::Level {
            name: name.into(),
            elevation_ft: el,
            height_ft: 10.0,
            ceiling_ft: 8.0,
            region: None,
            base,
            attr: None,
            sheet: None,
        };
        let mut sp = BuildingSpec {
            units_per_foot: 12.0,
            levels: vec![lv("Level 4", 30.0, Some([1000.0, 0.0])), lv("Roof", 40.0, None)],
            ..Default::default()
        };
        let mut props = BTreeMap::new();
        props.insert("SERVES".to_string(), "FCU-7".to_string());
        let mut src = BTreeMap::new();
        src.insert("sheet".to_string(), "M-9".to_string());
        sp.mep.equipment.push(MepEquipment {
            tag: "HP-7".into(),
            kind: "heat_pump".into(),
            level: "Roof".into(),
            min: [1000.0, 0.0],
            max: [1036.0, 36.0],
            bottom_ft: 1.5,
            height_ft: 3.0,
            properties: props,
            sources: src,
            ..Default::default()
        });
        sp.mep.equipment.push(MepEquipment {
            tag: "FCU-7".into(),
            kind: "fan_coil_unit".into(),
            level: "Level 4".into(),
            min: [1200.0, 100.0],
            max: [1248.0, 124.0],
            bottom_ft: 8.0,
            height_ft: 1.5,
            ..Default::default()
        });
        assert_eq!(line_sets(&mut sp), 1);
        let runs: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.system == REFRIGERANT).collect();
        assert_eq!(runs.len(), 2, "over the roof, then down");
        let roof = runs.iter().find(|r| r.level == "Roof").unwrap_or_else(|| panic!("roof run"));
        assert_eq!(roof.points, vec![[1018.0, 18.0], [1224.0, 112.0]]);
        let riser = runs.iter().find(|r| r.top_ft.is_some()).unwrap_or_else(|| panic!("riser"));
        assert_eq!(riser.level, "Level 4");
        assert!(riser.top_ft.is_some_and(|t| (t - 11.5).abs() < 1e-9), "{:?}", riser.top_ft);
        assert_eq!(super::super::provenance::made_of_run(roof), Made::Inferred);
        assert!(sp.mep.systems.iter().any(|s| s.name == REFRIGERANT));
        // Not twice.
        assert_eq!(line_sets(&mut sp), 0);
        // Levels with no base point yet (early in a build): their plan regions' corners (the roof
        // shares the plan region of the storey under it).
        let mut sp2 = sp.clone();
        sp2.mep.runs.clear();
        for l in &mut sp2.levels {
            l.base = None;
            l.region = Some([1000.0, 0.0, 2000.0, 900.0]);
        }
        assert_eq!(line_sets(&mut sp2), 1);
        let roof2 = sp2.mep.runs.iter().find(|r| r.level == "Roof").unwrap_or_else(|| panic!("roof run"));
        assert_eq!(roof2.points.last(), Some(&[1224.0, 112.0]));
    }

    /// Q6751: a line set's two lines take the approved submittal's connection sizes (the unit
    /// bought, a substitution's), not a capacity rule of thumb for the scheduled unit; with no
    /// submittal they take the capacity table's, marked as assumed. Laid again when the units
    /// take their sizes later, a line set someone edited stays.
    #[test]
    fn a_line_sets_lines_take_the_approved_submittals_connection_sizes() {
        use super::super::refrigsize::{FROM_KEY, LIQUID_KEY, SUCTION_KEY};
        let lv = |name: &str, el: f64| cadaddy_walk3d::Level {
            name: name.into(),
            elevation_ft: el,
            height_ft: 10.0,
            ceiling_ft: 8.0,
            region: None,
            base: Some([0.0, 0.0]),
            attr: None,
            sheet: None,
        };
        let unit = |tag: &str, kind: &str, level: &str, at: [f64; 2], props: &[(&str, &str)]| MepEquipment {
            tag: tag.into(),
            kind: kind.into(),
            level: level.into(),
            min: at,
            max: [at[0] + 36.0, at[1] + 36.0],
            bottom_ft: 1.5,
            height_ft: 3.0,
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        let mut sp = BuildingSpec { units_per_foot: 12.0, levels: vec![lv("Level 1", 0.0), lv("Roof", 12.0)], ..Default::default() };
        // A 3-ton unit scheduled "per manufacturer"; its approved substitute's sheet gives 3/4 and 3/8.
        sp.mep.equipment.push(unit(
            "CU-1",
            "heat_pump",
            "Roof",
            [0.0, 0.0],
            &[
                ("SERVES", "AHU-1"),
                ("NOMINAL", "3"),
                ("REFRIGERANT PIPING", "PER MANUFACTURER"),
                (SUCTION_KEY, "0.75"),
                (LIQUID_KEY, "0.375"),
                (FROM_KEY, "submittal made-up.pdf p.4"),
            ],
        ));
        sp.mep.equipment.push(unit("AHU-1", "fan_coil_unit", "Level 1", [600.0, 0.0], &[]));
        // A 1-ton unit no submittal sizes: the capacity table's, assumed.
        sp.mep.equipment.push(unit("CU-2", "heat_pump", "Roof", [0.0, 300.0], &[("SERVES", "AHU-2"), ("NOMINAL", "1")]));
        sp.mep.equipment.push(unit("AHU-2", "fan_coil_unit", "Level 1", [600.0, 300.0], &[]));
        assert_eq!(line_sets(&mut sp), 2);
        let pieces = |sp: &BuildingSpec, set: &str, system: &str| -> Vec<MepRun> {
            sp.mep.runs.iter().filter(|r| r.system == system && r.id.trim_end_matches(" liquid") == set).cloned().collect()
        };
        let suction = pieces(&sp, "CU-1>AHU-1", REFRIGERANT);
        let liquid = pieces(&sp, "CU-1>AHU-1", REFRIGERANT_LIQUID);
        assert_eq!((suction.len(), liquid.len()), (2, 2), "each line over the roof and down");
        for r in &suction {
            assert_eq!((r.size_in[0], r.size_source.as_str()), (0.75, "submittal"), "{r:?}");
            assert!(r.basis.contains("made-up.pdf p.4") && r.basis.contains("suction 3/4"), "{}", r.basis);
        }
        for r in &liquid {
            assert_eq!((r.size_in[0], r.size_source.as_str()), (0.375, "submittal"), "{r:?}");
            assert!(r.basis.contains("liquid 3/8"), "{}", r.basis);
        }
        // The liquid line runs beside the suction line, clear of it.
        let (s0, l0) = (suction.iter().find(|r| r.top_ft.is_none()), liquid.iter().find(|r| r.top_ft.is_none()));
        let (Some(s0), Some(l0)) = (s0, l0) else { panic!("roof runs") };
        let apart = (s0.points[0][1] - l0.points[0][1]).abs();
        assert!((apart - (0.75 + 0.375) / 2.0 - LINE_GAP_IN).abs() < 1e-9, "{apart}");
        for r in pieces(&sp, "CU-2>AHU-2", REFRIGERANT).iter().chain(pieces(&sp, "CU-2>AHU-2", REFRIGERANT_LIQUID).iter()) {
            assert_eq!(r.size_source, "rule", "{r:?}");
            assert!(r.basis.contains("assumed") && r.basis.contains("12000 Btu/h"), "{}", r.basis);
        }
        assert_eq!(pieces(&sp, "CU-2>AHU-2", REFRIGERANT)[0].size_in[0], 0.375);
        assert_eq!(pieces(&sp, "CU-2>AHU-2", REFRIGERANT_LIQUID)[0].size_in[0], 0.25);
        assert!(sp.mep.systems.iter().any(|s| s.name == REFRIGERANT_LIQUID));
        // CU-2's submittal read later: its set is laid again at its sizes; CU-1's set, edited by
        // hand, stays as it is.
        if let Some(e) = sp.mep.equipment.iter_mut().find(|e| e.tag == "CU-2") {
            e.properties.insert(SUCTION_KEY.into(), "0.5".into());
            e.properties.insert(LIQUID_KEY.into(), "0.25".into());
            e.properties.insert(FROM_KEY.into(), "submittal other.pdf p.2".into());
        }
        if let Some(r) = sp.mep.runs.iter_mut().find(|r| r.id == "CU-1>AHU-1 liquid") {
            r.edited_by = "a reviewer".into();
        }
        // An older build laid CU-2's set with no liquid line, and its route was moved since.
        let before = sp.mep.runs.len();
        sp.mep.runs.retain(|r| r.id != "CU-2>AHU-2 liquid");
        for r in sp.mep.runs.iter_mut().filter(|r| r.id == "CU-2>AHU-2") {
            for p in &mut r.points {
                p[1] += 100.0;
            }
        }
        let route: Vec<Vec<[f64; 2]>> = pieces(&sp, "CU-2>AHU-2", REFRIGERANT).iter().map(|r| r.points.clone()).collect();
        assert_eq!(relay_line_sets(&mut sp), 1);
        assert_eq!(sp.mep.runs.len(), before, "its liquid line laid beside it again");
        let now = pieces(&sp, "CU-2>AHU-2", REFRIGERANT);
        assert!(now.iter().all(|r| r.size_in[0] == 0.5 && r.size_source == "submittal" && r.basis.contains("other.pdf p.2")), "{now:?}");
        assert_eq!(now.iter().map(|r| r.points.clone()).collect::<Vec<_>>(), route, "its route kept");
        let liq = pieces(&sp, "CU-2>AHU-2", REFRIGERANT_LIQUID);
        assert_eq!(liq.len(), 2);
        assert!(liq.iter().all(|r| r.size_in[0] == 0.25 && r.points[0][1] < route[0][0][1]), "{liq:?}");
        assert_eq!(pieces(&sp, "CU-1>AHU-1", REFRIGERANT).len(), 2);
        assert_eq!(pieces(&sp, "CU-1>AHU-1", REFRIGERANT_LIQUID).len(), 2);
    }

    /// A floor plan's duct label naming the unit (`S OAU-2`, no unit by it) is no place for it:
    /// the roof plan's tag with the unit's outline is, whatever order the plans come in; its
    /// curb, which the roof plan's note names, is derived from that note. A place whose sheet
    /// doesn't line up with a plan is passed over for the next.
    #[test]
    fn a_duct_label_on_a_floor_plan_does_not_take_the_roof_units_place() {
        let mut floor = Drawing::default();
        text(&mut floor, "S", 90.0, 300.0);
        text(&mut floor, "OAU-2", 100.0, 300.0);
        let mut roof = Drawing::default();
        text(&mut roof, "OAU", 100.0, 100.0);
        text(&mut roof, "2", 110.0, 82.0);
        rect(&mut roof, [160.0, 0.0], [256.0, 72.0]);
        text(&mut roof, "HORIZONTAL PLENUM CURB TO OAU-2 UNIT", 400.0, 400.0);
        let sheet = |n: &str, level: &str| SheetRef {
            number: n.into(),
            level: level.into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 1000.0, 500.0],
            ..Default::default()
        };
        let (s1, s9) = (sheet("M-1", "1"), sheet("M-9", "R"));
        let x = Scheduled {
            tag: "OAU-2".into(),
            kind: "outdoor_air_unit".into(),
            sheet: "M-0".into(),
            title: "OUTDOOR AIR UNIT SCHEDULE".into(),
            ..Default::default()
        };
        let plans =
            [PlanIn { sheet: &s1, drawing: &floor, sheet_upf: 12.0, upf: 12.0 }, PlanIn { sheet: &s9, drawing: &roof, sheet_upf: 12.0, upf: 12.0 }];
        let r = chosen(place(std::slice::from_ref(&x), &plans, &[], &[]));
        let unit = r.equipment.iter().find(|e| e.tag == "OAU-2").unwrap_or_else(|| panic!("no unit"));
        assert_eq!(unit.level, "Roof");
        assert_eq!(unit.sources.get("sheet").map(String::as_str), Some("M-9"));
        assert_eq!((unit.min, unit.max), ([160.0, 0.0], [256.0, 72.0]));
        let curb = r.equipment.iter().find(|e| e.kind == "roof_curb").unwrap_or_else(|| panic!("no curb"));
        assert_eq!(curb.properties.get("STATUS").map(String::as_str), Some("derived"));
        assert_eq!(r.equipment.iter().filter(|e| e.tag == "OAU-2").count(), 1, "built once");
        // The roof sheet doesn't line up with a plan: the floor plan's place is the one left.
        let mut r = place(std::slice::from_ref(&x), &plans, &[], &[]);
        r.choose(|e| e.sources.get("sheet").map(String::as_str) != Some("M-9"));
        assert_eq!(r.equipment.iter().map(|e| e.level.as_str()).collect::<Vec<_>>(), vec!["Level 1"]);
        // Neither lines up: not placeable, with both sheets named.
        let mut r = place(std::slice::from_ref(&x), &plans, &[], &[]);
        r.choose(|_| false);
        assert!(r.equipment.is_empty());
        assert_eq!(r.not_placeable, vec!["OAU-2 (M-9, M-1)".to_string()]);
    }

    /// Q6494: a fan schedule's ceiling exhaust fan, a PTAC schedule's unit, a unit heater whose
    /// schedule prints its mounting height, a roof fan tagged on a floor plan and a water heater,
    /// none with a printed height, each tagged on a Level 2 plan with a 9 ft ceiling.
    #[test]
    fn equipment_with_no_printed_height_is_mounted_where_its_kind_goes() {
        let mut d = Drawing::default();
        for (i, tag) in ["EF-1", "PTAC-1", "UH-1", "EF-9", "WH-1"].iter().enumerate() {
            text(&mut d, tag, 100.0 + 200.0 * i as f64, 100.0);
        }
        let sheet = SheetRef {
            number: "M-2".into(),
            level: "2".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 2000.0, 500.0],
            ..Default::default()
        };
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let row = |tag: &str, kind: &str, title: &str, props: &[(&str, &str)]| Scheduled {
            tag: tag.into(),
            kind: kind.into(),
            kind_from: "title".into(),
            sheet: "M-0".into(),
            title: title.into(),
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        let rows = vec![
            row("EF-1", "exhaust_fan", "FAN SCHEDULE", &[("CFM", "80"), ("REMARKS", "THERMOSTAT AT 48\" AFF")]),
            row("PTAC-1", "ptac", "PACKAGED TERMINAL AIR CONDITIONER SCHEDULE", &[]),
            row("UH-1", "unit_heater", "UNIT HEATER SCHEDULE", &[("MTG HT", "7'-6\"")]),
            row("EF-9", "exhaust_fan", "FAN SCHEDULE", &[("TYPE", "ROOF UPBLAST")]),
            row("WH-1", "water_heater", "WATER HEATER SCHEDULE", &[]),
        ];
        let levels = vec![cadaddy_walk3d::Level {
            name: "Level 2".into(),
            elevation_ft: 10.0,
            height_ft: 10.0,
            ceiling_ft: 9.0,
            region: None,
            base: None,
            attr: None,
            sheet: None,
        }];
        let r = chosen(place(&rows, std::slice::from_ref(&plan), &[], &levels)).equipment;
        let got = |tag: &str| r.iter().find(|e| e.tag == tag).unwrap_or_else(|| panic!("{tag}: {r:?}"));
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        // Its housing above the ceiling, its grille in it; never a box on the floor.
        let ef = got("EF-1");
        assert!(near(ef.bottom_ft, 9.0) && near(ef.height_ft, 10.0 / 12.0), "{ef:?}");
        assert!(ef.sources.get("elevation").is_some_and(|s| s.starts_with("M-EQUIP-MOUNT")), "the rule named: {:?}", ef.sources);
        // On its 4 in sub-base, 16 in high.
        let ptac = got("PTAC-1");
        assert!(near(ptac.bottom_ft, 4.0 / 12.0) && near(ptac.height_ft, 16.0 / 12.0), "{ptac:?}");
        // The schedule's mounting height governs.
        let uh = got("UH-1");
        assert!(near(uh.bottom_ft, 7.5), "{uh:?}");
        assert!(uh.sources.get("elevation").is_some_and(|s| s.contains("MTG HT")), "{:?}", uh.sources);
        // A roof fan tagged on a floor plan, and a kind no row names, stand on the floor.
        assert!(near(got("EF-9").bottom_ft, 0.0));
        let wh = got("WH-1");
        assert!(near(wh.bottom_ft, 0.0) && near(wh.height_ft, equip_reader::rule_size("water_heater")[2]), "{wh:?}");
    }

    #[test]
    fn a_mounting_rule_reads_its_kind_and_words_and_keeps_a_raised_unit_under_the_ceiling() {
        let m = |kind: &str, words: &str, ceiling: f64, h: Option<f64>| mounting(kind, words, ceiling, h);
        // A unit heater 18 in high under an 8 ft ceiling: its top at the ceiling, not at 8'-6".
        let uh = m("unit_heater", "unit heater", 8.0, Some(1.5)).unwrap_or_else(|| panic!("unit heater"));
        assert!((uh.bottom_ft - 6.5).abs() < 1e-9, "{uh:?}");
        // Its words pick the row: a cabinet unit heater stands on the floor.
        assert_eq!(m("unit_heater", "UNIT HEATER CABINET", 8.0, None).map(|x| x.bottom_ft), Some(0.0));
        // A word inside another word is not it (`WALL` in `DRYWALL`).
        let fan = m("exhaust_fan", "EXHAUST FAN DRYWALL CEILING", 9.0, None).unwrap_or_else(|| panic!("fan"));
        assert!((fan.bottom_ft - 9.0).abs() < 1e-9, "{fan:?}");
        // A damper sits in its duct just above the ceiling; a printed height is kept.
        let fd = m("fire_damper", "", 9.0, Some(0.5)).unwrap_or_else(|| panic!("damper"));
        assert!((fd.bottom_ft - (9.0 + 2.0 / 12.0)).abs() < 1e-9 && fd.height_ft == Some(0.5), "{fd:?}");
        // No ceiling known: the usual one.
        assert_eq!(m("vav", "", f64::NAN, None).map(|x| x.bottom_ft), Some(8.5));
        assert_eq!(m("water_heater", "", 9.0, None), None);
        assert_eq!(m("", "", 9.0, None), None);
    }

    #[test]
    fn a_schedule_mounting_height_is_read_from_its_column_never_a_remark() {
        let row = |props: &[(&str, &str)]| Scheduled {
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        assert_eq!(schedule_bottom_ft(&row(&[("MOUNTING HEIGHT", "8'-0\" AFF")])).map(|x| x.0), Some(8.0));
        assert_eq!(schedule_bottom_ft(&row(&[("BOTTOM AFF (IN)", "84")])).map(|x| x.0), Some(7.0));
        assert_eq!(schedule_bottom_ft(&row(&[("MOUNTING", "WALL @ 7'-0\" A.F.F.")])).map(|x| x.0), Some(7.0));
        assert_eq!(schedule_bottom_ft(&row(&[("MOUNTING", "CEILING")])), None);
        assert_eq!(schedule_bottom_ft(&row(&[("REMARKS", "THERMOSTAT AT 48\" AFF")])), None);
        assert_eq!(schedule_bottom_ft(&row(&[("MTG HT", "")])), None);
    }

    fn plumbing_plan() -> SheetRef {
        SheetRef {
            number: "P-9".into(),
            level: "1".into(),
            discipline: "P".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 2000.0, 500.0],
            ..Default::default()
        }
    }

    fn table(title: &str, columns: &[&str], rows: &[&[&str]]) -> equip_reader::Table {
        equip_reader::Table {
            sheet: "P-0".into(),
            title: title.into(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            rows: rows.iter().map(|r| columns.iter().zip(r.iter()).map(|(c, v)| (c.to_string(), v.to_string())).collect()).collect(),
        }
    }

    /// Q6316: a plumbing fixture schedule lists the water heaters (one row for three) and the
    /// expansion tank among its fixtures; the plumbing plan tags each: each one is built, of its
    /// kind, with its row's data; the fixtures stay fixtures.
    #[test]
    fn a_plumbing_schedules_equipment_rows_are_built_where_the_plumbing_plan_tags_them() {
        let t = table(
            "PLUMBING FIXTURE SCHEDULE",
            &["TAG", "FIXTURE", "MANUFACTURER", "MODEL NO."],
            &[
                &["P-1", "WATER CLOSET", "MAKER A", "WC-10"],
                &["WH-4,5,6", "GAS WATER HEATER", "MAKER B", "TANK-100"],
                &["ET-2", "EXPANSION TANK", "MAKER C", "XT-20"],
            ],
        );
        let sched = equip_reader::scheduled(std::slice::from_ref(&t));
        let tags: Vec<(&str, &str)> = sched.iter().map(|x| (x.tag.as_str(), x.kind.as_str())).collect();
        assert_eq!(tags, vec![("WH-4", "water_heater"), ("WH-5", "water_heater"), ("WH-6", "water_heater"), ("ET-2", "expansion_tank")]);
        let mut d = Drawing::default();
        for (i, tag) in ["WH-4", "WH-5", "WH-6", "ET-2", "P-1"].iter().enumerate() {
            text(&mut d, tag, 100.0 + 200.0 * i as f64, 100.0);
        }
        let sheet = plumbing_plan();
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let r = chosen(place(&sched, std::slice::from_ref(&plan), &[], &[]));
        let built: Vec<(&str, &str, &str)> =
            r.equipment.iter().map(|e| (e.tag.as_str(), e.kind.as_str(), e.properties.get("MODEL NO.").map_or("", String::as_str))).collect();
        assert_eq!(
            built,
            vec![
                ("WH-4", "water_heater", "TANK-100"),
                ("WH-5", "water_heater", "TANK-100"),
                ("WH-6", "water_heater", "TANK-100"),
                ("ET-2", "expansion_tank", "XT-20")
            ]
        );
        assert!(r.unplaced.is_empty(), "{:?}", r.unplaced);
        assert!(r.equipment.iter().all(|e| e.level == "Level 1"));
    }

    fn row(tag: &str, kind: &str, serves: &str) -> Scheduled {
        let mut properties = BTreeMap::new();
        properties.insert("MARK".to_string(), tag.to_string());
        properties.insert(if tag.ends_with('8') { "AREA SERVED" } else { "SERVES" }.to_string(), serves.to_string());
        properties.insert("MODEL".to_string(), format!("M-{tag}"));
        Scheduled { tag: tag.into(), kind: kind.into(), sheet: "M-0".into(), title: "FAN SCHEDULE".into(), properties, ..Default::default() }
    }

    fn fan(tag: &str, room: &str, title: &str) -> MepEquipment {
        let mut properties = BTreeMap::new();
        properties.insert("room".to_string(), room.to_string());
        MepEquipment { tag: tag.into(), kind: "exhaust_fan".into(), level: "Level 2".into(), title: title.into(), properties, ..Default::default() }
    }

    /// Q6316: exhaust fans built from the plans (a typical room's stamped fan marked only `EF`, a
    /// fan tagged with its number) take their schedule row: by their tag, else the one row of
    /// their kind that serves their room (its use named, else the row for many rooms); a fan
    /// two rows could equally be is left untyped and listed.
    #[test]
    fn built_fans_take_their_schedule_rows_type_by_tag_or_by_the_room_they_serve() {
        let rows = vec![
            row("EF-1", "exhaust_fan", "GUEST TOILET ROOMS"),
            row("EF-2", "exhaust_fan", "PUBLIC RESTROOM"),
            row("EF-3", "exhaust_fan", "MECH ROOM"),
            row("EF-8", "exhaust_fan", "CORRIDOR"),
        ];
        let mut built =
            vec![fan("EF", "201", "ENLARGED GUEST ROOM PLAN"), fan("EF", "202", "MECH ENLARGED TYPE B"), fan("EF", "210", ""), fan("EF-3", "", "")];
        let names = |_: &str, room: &str| match room {
            "210" => "CORRIDOR".to_string(),
            // A room named with ROOM, a view title with MECH: neither makes it the mechanical
            // room's fan.
            _ => "SUITE ROOM".to_string(),
        };
        let typed = type_built(&rows, &mut built, &names);
        assert_eq!((typed.by_tag, typed.by_room), (1, 3), "{typed:?}");
        let tags: Vec<&str> = built.iter().map(|e| e.tag.as_str()).collect();
        assert_eq!(tags, vec!["EF-1", "EF-1", "EF-8", "EF-3"]);
        assert_eq!(built.first().and_then(|e| e.properties.get("MODEL")).map(String::as_str), Some("M-EF-1"));
        assert!(built.first().and_then(|e| e.sources.get("type")).is_some_and(|b| b.contains("GUEST TOILET ROOMS")), "{:?}", built.first());
        assert_eq!(built.get(3).and_then(|e| e.properties.get("MODEL")).map(String::as_str), Some("M-EF-3"));
        assert_eq!(built.get(3).and_then(|e| e.properties.get("room")).map(String::as_str), Some(""), "its own data kept");

        // Two rows for one room each, neither its use: no type, listed.
        let rows = vec![row("EF-5", "exhaust_fan", "FITNESS"), row("EF-6", "exhaust_fan", "STAFF LAUNDRY")];
        let mut built = vec![fan("EF", "105", "")];
        let typed = type_built(&rows, &mut built, &|_: &str, _: &str| "OFFICE".to_string());
        assert_eq!((typed.by_tag, typed.by_room, typed.untold.len()), (0, 0, 1), "{typed:?}");
        assert_eq!(built.first().map(|e| e.tag.as_str()), Some("EF"));
    }

    /// Q6316: a plan's equipment tag no schedule row lists (letters the schedule uses, a number
    /// it doesn't) is listed; other plan text is not.
    #[test]
    fn a_plan_tag_no_schedule_row_lists_is_found() {
        let sched = vec![row("EF-1", "exhaust_fan", "GUEST TOILET ROOMS"), row("WH-2", "water_heater", "")];
        let mut d = Drawing::default();
        for (i, tag) in ["EF-1", "EF-9", "WH-7", "P-3", "AB-2", "EF-9 ABOVE", "12"].iter().enumerate() {
            text(&mut d, tag, 100.0 + 200.0 * i as f64, 100.0);
        }
        let sheet = plumbing_plan();
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let found = unscheduled_tags(&sched, std::slice::from_ref(&plan));
        assert_eq!(found, vec![("EF-9".to_string(), "P-9".to_string()), ("WH-7".to_string(), "P-9".to_string())]);
    }

    /// Q6316: a unit built from its schedule is joined to the drawn runs that end at it on its
    /// level; a run elsewhere, or on another level, is not its.
    #[test]
    fn a_scheduled_unit_takes_the_systems_of_the_runs_ending_at_it() {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        let mut sources = BTreeMap::new();
        sources.insert("schedule".to_string(), "P-0 PLUMBING FIXTURE SCHEDULE".to_string());
        sp.mep.equipment.push(MepEquipment {
            tag: "WH-4".into(),
            kind: "water_heater".into(),
            level: "Level 1".into(),
            min: [0.0, 0.0],
            max: [24.0, 24.0],
            sources,
            ..Default::default()
        });
        let pipe = |system: &str, level: &str, a: [f64; 2], b: [f64; 2]| super::super::printcond::run(system, level, "P-9", vec![a, b], 0.75, 8.0);
        sp.mep.runs = vec![
            pipe("HW", "Level 1", [30.0, 12.0], [300.0, 12.0]),
            pipe("CW", "Level 1", [300.0, 0.0], [10.0, -8.0]),
            pipe("G", "Level 1", [500.0, 0.0], [900.0, 0.0]),
            pipe("SAN", "Level 2", [12.0, 12.0], [200.0, 12.0]),
        ];
        assert_eq!(join_runs(&mut sp, 0), 1);
        let wh = sp.mep.equipment.first().unwrap_or_else(|| panic!("no unit"));
        assert_eq!(wh.systems, vec!["CW".to_string(), "HW".to_string()]);
        assert!(wh.sources.get("systems").is_some_and(|s| s.contains("drawn runs")));
    }

    #[test]
    fn a_tag_is_one_tag_however_it_is_lettered() {
        for t in ["WH1", "WH-1", "\"WH1\"", "“WH-1”", "(WH1)", "[WH 1]", " wh1 "] {
            assert_eq!(tag_key(t), "WH1", "{t}");
        }
        assert_ne!(tag_key("WH1"), tag_key("WH2"));
        assert_ne!(tag_key("EF1"), tag_key("EF"));
    }

    fn built(tag: &str, kind: &str, systems: &[&str]) -> MepEquipment {
        MepEquipment {
            tag: tag.into(),
            kind: kind.into(),
            level: "Level 1".into(),
            min: [0.0, 0.0],
            max: [24.0, 24.0],
            height_ft: 5.0,
            systems: systems.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_unit_built_from_its_quoted_or_bracketed_tag_is_the_scheduled_one_not_a_second() {
        // The plan letters the water heaters in quotes and the fan in brackets with a dash; the
        // schedule lists them plain. Each is built already: none twice.
        let mut d = Drawing::default();
        text(&mut d, "\"WH1\"", 100.0, 100.0);
        text(&mut d, "WH1", 300.0, 100.0);
        rect(&mut d, [290.0, 60.0], [320.0, 90.0]);
        text(&mut d, "(EF-2)", 500.0, 100.0);
        text(&mut d, "EF2", 700.0, 100.0);
        rect(&mut d, [690.0, 60.0], [710.0, 80.0]);
        let sheet = SheetRef {
            number: "M-1".into(),
            level: "1".into(),
            discipline: "M".into(),
            kind: "plan".into(),
            rect: [0.0, -500.0, 1000.0, 500.0],
            ..Default::default()
        };
        let row = |tag: &str, kind: &str, title: &str| Scheduled {
            tag: tag.into(),
            kind: kind.into(),
            kind_from: "title".into(),
            sheet: "P-0".into(),
            title: title.into(),
            ..Default::default()
        };
        let rows = [row("WH1", "water_heater", "WATER HEATER SCHEDULE"), row("EF-2", "exhaust_fan", "FAN SCHEDULE")];
        let have = [built("\"WH1\"", "water_heater", &["M-DUCT"]), built("(EF2)", "exhaust_fan", &["EA"])];
        let plan = PlanIn { sheet: &sheet, drawing: &d, sheet_upf: 12.0, upf: 12.0 };
        let r = chosen(place(&rows, std::slice::from_ref(&plan), &have, &[]));
        assert_eq!(r.already, 2, "both built already");
        assert!(r.equipment.is_empty(), "built again: {:?}", r.equipment.iter().map(|e| &e.tag).collect::<Vec<_>>());
        // Their rows' data go on them, matched by the one spelling.
        let mut eq = have.to_vec();
        let typed = type_built(&rows, &mut eq, &|_, r| r.to_string());
        assert_eq!(typed.by_tag, 2);
        assert!(eq.iter().all(|e| e.sources.get("schedule").is_some_and(|s| s.contains("SCHEDULE"))));
    }

    fn system(name: &str, kind: cadaddy_walk3d::MepKind) -> cadaddy_walk3d::MepSystem {
        cadaddy_walk3d::MepSystem {
            name: name.into(),
            layer: format!("X-{name}"),
            kind,
            size_in: [1.0, 0.0],
            bottom_ft: 0.0,
            show: true,
            duct_type: None,
            color_index: 0,
        }
    }

    #[test]
    fn a_unit_takes_its_own_system_from_its_row_or_kind_never_a_run_passing_it() {
        use cadaddy_walk3d::MepKind::{Duct, Pipe};
        let mut sp = BuildingSpec::default();
        sp.mep.systems = vec![
            system("RA", Duct),
            system("M-DUCT-SUPP", Duct),
            system("M-EXH", Duct),
            system("SAN", Pipe),
            system("P-DOMW-CW", Pipe),
            system("GAS", Pipe),
        ];
        let mut wh = built("WH1", "water_heater", &["RA", "M-DUCT-SUPP", "SAN", "P-DOMW-CW", "GAS"]);
        wh.sources.insert("systems".into(), "the drawn runs ending at it (RA, SAN)".into());
        let mut pump = built("P-1", "pump", &["SAN"]);
        pump.properties.insert("FLUID PUMPED".into(), "DHW".into());
        let mut fan = built("EF-1", "exhaust_fan", &["SAN", "M-DUCT-SUPP"]);
        fan.properties.insert("SERVICE".into(), "TOILET EXHAUST".into());
        let unknown = built("XU-1", "rtu", &["M-DUCT-SUPP", "GAS"]);
        // The duct reader's default for a unit it reads, on a water heater.
        let read = built("WH2", "water_heater", &["M-DUCT"]);
        sp.mep.equipment = vec![wh, pump, fan, unknown, read];
        let o = own_systems(&mut sp);
        let sys = |i: usize| sp.mep.equipment.get(i).map(|e| e.systems.clone()).unwrap_or_default();
        // Hot water first (a new system, the spec had none), its cold water and gas kept.
        assert_eq!(sys(0), ["HW", "P-DOMW-CW", "GAS"]);
        let why = sp.mep.equipment.first().and_then(|e| e.sources.get("systems")).cloned().unwrap_or_default();
        assert!(why.contains("RA, M-DUCT-SUPP, SAN taken off") && why.contains("equipment.systems_by_kind"), "{why}");
        // The row's fluid names its system (no rules data for its kind): it alone.
        assert_eq!(sys(1), ["HW"]);
        // The row's service names exhaust: the spec's exhaust system by its words.
        assert_eq!(sys(2), ["M-EXH"]);
        // A kind neither its row nor the data tells is left.
        assert_eq!(sys(3), ["M-DUCT-SUPP", "GAS"]);
        assert_eq!(sys(4), ["HW"]);
        assert_eq!(o.changed, 4);
        assert_eq!(o.added, ["HW"]);
        assert!(sp.mep.systems.iter().any(|s| s.name == "HW" && s.layer == "P-HW" && s.kind == Pipe));
        // Again: nothing more to change.
        assert_eq!(own_systems(&mut sp).changed, 0);
    }
}
