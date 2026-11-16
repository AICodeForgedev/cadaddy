//! A roof plan's drainage and access items (Q6731): scuppers and overflow scuppers through the
//! parapet, the conductor heads and downspouts under the primary ones, roof hatches (and the
//! ladder under each) and crickets of tapered insulation.
//!
//! Where each one is comes from the plan as the trades read it:
//!
//! - **What a note names.** A note on the plan names the item in words (`OVERFLOW SCUPPER`,
//!   `ROOF HATCH`), or it is a keynote's number and the sheet's keynote list says what it is
//!   (`0760.36  … SCUPPER, CONDUCTOR HEAD AND DOWNSPOUT …`, or a numbered list `3. ROOF HATCH`).
//! - **Where it points.** The far end of the note's leader (else the note's own spot): a scupper
//!   is at the roof's edge there, as wide as the opening's drawn jambs round it; a hatch is the
//!   box there (its curb's outer line).
//! - **Crickets.** An area the plan hatches the way its legend hatches crickets or tapered
//!   insulation (the legend row's sample: its line spacing and angle, or its hatch pattern),
//!   bounded by its outline or the lines round it; two such areas sharing a side (a ridge, each
//!   slope hatched its own way) are one cricket. An outline a note names `CRICKET` is one too
//!   (read by the roof readers).
//!
//! The numbers (words, sizes, reaches, the code's overflow height) are the rules data's
//! (`tradepractice.json` rules `A-ROOF-DRAINAGE` and `A-ROOF-ACCESS`); no sheet, keynote number
//! or job value is in the code.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use cadaddy_doc::{Drawing, Entity, EntityKind};
use cadaddy_geom::{Bounds2, Vec2};
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{Cricket, RoofHatch, Scupper, ValueStatus};
use serde::Deserialize;

/// The drainage rule's id (tradepractice.json).
pub(crate) const DRAINAGE_RULE: &str = "A-ROOF-DRAINAGE";
/// The access rule's id (tradepractice.json).
pub(crate) const ACCESS_RULE: &str = "A-ROOF-ACCESS";

/// Items of one kind one roof plan gives, at most (hostile drawings).
const MAX_ITEMS: usize = 500;
/// Notes looked at on one plan, at most.
const MAX_NOTES: usize = 20_000;
/// Hatch lines grouped on one plan, at most.
const MAX_HATCH_LINES: usize = 50_000;
/// Hatched areas looked for an outline round, at most (each a boundary search).
const MAX_HATCH_AREAS: usize = 200;
/// Keynote list rows read, at most.
const MAX_KEYNOTES: usize = 2_000;
/// A keynote code is at most this long (`0760.36`, `22-4`, `A12`).
const MAX_CODE: usize = 10;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ItemWords {
    item: String,
    words: Vec<String>,
}

/// `A-ROOF-DRAINAGE`'s numbers and words.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct DrainageRule {
    pub basis: String,
    item_words: Vec<ItemWords>,
    conductor_words: Vec<String>,
    cricket_words: Vec<String>,
    keynote_headings: Vec<String>,
    pub scupper_in: [f64; 2],
    opening_in: [f64; 2],
    parapet_band_in: f64,
    tip_reach_ft: f64,
    note_reach_ft: f64,
    pub overflow_above_in: f64,
    pub overflow_basis: String,
    pub conductor_head_in: [f64; 3],
    pub conductor_basis: String,
    pub downspout_in: [f64; 2],
    pub downspout_off_wall_in: f64,
    pub downspout_basis: String,
    hatch_spacing_tolerance: f64,
    hatch_angle_deg: f64,
    legend_reach_h: f64,
}

/// `A-ROOF-ACCESS`'s numbers.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AccessRule {
    pub basis: String,
    pub hatch_in: [f64; 2],
    pub curb_in: f64,
    box_ft: [f64; 2],
    pub ladder_in: [f64; 2],
    pub ladder_basis: String,
}

pub(crate) fn drainage() -> &'static DrainageRule {
    static R: OnceLock<DrainageRule> = OnceLock::new();
    R.get_or_init(|| serde_json::from_value(super::provenance::rule_data(DRAINAGE_RULE)).unwrap_or_default())
}

pub(crate) fn access() -> &'static AccessRule {
    static R: OnceLock<AccessRule> = OnceLock::new();
    R.get_or_init(|| serde_json::from_value(super::provenance::rule_data(ACCESS_RULE)).unwrap_or_default())
}

/// What a note names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Overflow,
    Scupper,
    Hatch,
    Cricket,
}

/// Whether `text` has `phrase` as whole words.
fn has_phrase(text: &str, phrase: &str) -> bool {
    let norm = |s: &str| {
        let s: String = s.to_ascii_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
        format!(" {} ", s.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let p = norm(phrase);
    !p.trim().is_empty() && norm(text).contains(&p)
}

/// The item a note's words name (the rules' first that matches), and whether it names the
/// conductor head and downspout too.
fn named(rule: &DrainageRule, text: &str) -> Option<(Item, bool)> {
    let conductor = rule.conductor_words.iter().any(|w| has_phrase(text, w));
    for iw in &rule.item_words {
        if iw.words.iter().any(|w| has_phrase(text, w)) {
            let item = match iw.item.as_str() {
                "overflow" => Item::Overflow,
                "scupper" => Item::Scupper,
                "hatch" => Item::Hatch,
                _ => continue,
            };
            return Some((item, conductor));
        }
    }
    rule.cricket_words.iter().any(|w| has_phrase(text, w)).then_some((Item::Cricket, false))
}

/// The lettering of objects as the leader reader takes it: each line's baseline start, height and
/// turn.
pub(crate) fn text_items(d: &Drawing, ents: &[&Arc<Entity>]) -> Vec<TextItem> {
    let mut out = Vec::new();
    for e in ents {
        let (value, rotation, height) = match &e.kind {
            EntityKind::Text(t) => (t.value.trim().to_string(), t.rotation, t.height),
            EntityKind::MText(t) => (cadaddy_fonts::plain_text(&t.contents).split_whitespace().collect::<Vec<_>>().join(" "), t.rotation, t.height),
            _ => continue,
        };
        if value.is_empty() || !height.is_finite() || height <= 0.0 {
            continue;
        }
        // Unturned: the lower left of what it covers (wherever it is justified); turned: its point.
        let at = match &e.kind {
            EntityKind::Text(t) if rotation.abs() > 0.05 => t.justify_point(),
            EntityKind::MText(t) if rotation.abs() > 0.05 => t.insert.xy(),
            _ => {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                if b.is_empty() {
                    continue;
                }
                b.min
            }
        };
        if at.is_finite() {
            out.push(TextItem { value, at, height, rotation });
        }
    }
    out
}

/// One keynote of a sheet's list: its code, its text, and where the list is (its own codes there
/// are no markers).
#[derive(Clone, Debug, Default, PartialEq)]
struct Keynote {
    code: String,
    text: String,
    area: [f64; 4],
}

/// A keynote's code: one short word with a digit (`0760.36`, `12`, `4A`), no sentence.
fn code_like(v: &str) -> bool {
    let v = v.trim().trim_end_matches('.');
    !v.is_empty()
        && v.len() <= MAX_CODE
        && v.chars().any(|c| c.is_ascii_digit())
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// A sheet's keynote lists: under a heading the rule names, either `N. TEXT` lines (the numbered
/// lists [`super::keynotes::lists_under`] reads) or a column of codes with each one's text in a
/// column beside it, its next lines under that text.
fn keynote_lists(rule: &DrainageRule, texts: &[TextItem]) -> Vec<Keynote> {
    let heading = |u: &str| rule.keynote_headings.iter().any(|w| u.contains(&w.to_ascii_uppercase()));
    let mut out: Vec<Keynote> = Vec::new();
    for l in super::keynotes::lists_under(texts, heading) {
        for n in &l.notes {
            out.push(Keynote { code: n.number.clone(), text: n.text.clone(), area: l.area });
        }
    }
    let flat: Vec<&TextItem> = texts.iter().filter(|t| t.rotation.abs() < 0.05).collect();
    for head in flat.iter().filter(|t| t.value.len() <= 60 && heading(&t.value.to_ascii_uppercase())) {
        let h = head.height;
        // Codes: below the heading, starting near its left edge, each with words on its line.
        let below = |t: &&&TextItem| t.at.y < head.at.y - 0.3 * h && t.at.y > head.at.y - 150.0 * h;
        let mut rows: Vec<(&TextItem, &TextItem)> = Vec::new();
        for c in flat.iter().filter(below).filter(|t| (t.at.x - head.at.x).abs() < 3.0 * h && code_like(&t.value)) {
            let ch = c.height;
            let beside = flat
                .iter()
                .filter(|t| {
                    !std::ptr::eq(**t, *c)
                        && (t.at.y - c.at.y).abs() < 0.4 * ch
                        && t.at.x > c.at.x + 0.5 * ch
                        && t.at.x < c.at.x + 15.0 * ch
                        && t.value.chars().filter(char::is_ascii_alphabetic).count() >= 3
                })
                .min_by(|a, b| a.at.x.total_cmp(&b.at.x));
            if let Some(t) = beside {
                rows.push((c, t));
            }
        }
        if rows.len() < 2 {
            continue;
        }
        rows.sort_by(|a, b| b.0.at.y.total_cmp(&a.0.at.y));
        let col = rows.iter().map(|(_, t)| t.at.x).fold(f64::INFINITY, f64::min);
        let ch = rows.iter().map(|(c, _)| c.height).fold(f64::INFINITY, f64::min);
        let y_min = rows.last().map_or(head.at.y, |(c, _)| c.at.y) - 6.0 * ch;
        let x1 = col + 60.0 * ch;
        let x0 = rows.iter().map(|(c, _)| c.at.x).fold(head.at.x, f64::min) - ch;
        let area = [x0, y_min, x1, head.at.y + h];
        for (i, (c, t)) in rows.iter().enumerate() {
            let next_y = rows.get(i + 1).map_or(y_min, |(n, _)| n.at.y);
            // Its next lines: in the text's column, down to the next code (a gap ends it).
            let mut more: Vec<&&TextItem> =
                flat.iter().filter(|o| (o.at.x - col).abs() < 1.5 * ch && o.at.y < t.at.y - 0.3 * ch && o.at.y > next_y + 0.3 * ch).collect();
            more.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            let mut text = t.value.trim().to_string();
            let mut last = t.at.y;
            for o in more {
                if last - o.at.y > 2.5 * ch {
                    break;
                }
                text.push(' ');
                text.push_str(o.value.trim());
                last = o.at.y;
            }
            if out.len() < MAX_KEYNOTES {
                out.push(Keynote { code: c.value.trim().trim_end_matches('.').to_string(), text, area });
            }
        }
    }
    out
}

/// The nearest point on the roofs' edges to `p`: the point, its edge's direction, its distance.
fn on_edge(roofs: &[Vec<Vec2>], p: Vec2) -> Option<(Vec2, Vec2, f64)> {
    let mut best: Option<(Vec2, Vec2, f64)> = None;
    for r in roofs {
        for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
            let ab = *b - *a;
            let l2 = ab.dot(ab);
            if l2 <= 1e-12 {
                continue;
            }
            let t = ((p - *a).dot(ab) / l2).clamp(0.0, 1.0);
            let q = *a + ab * t;
            let dist = q.dist(p);
            if best.is_none_or(|(_, _, d)| dist < d) {
                best = Some((q, ab * (1.0 / l2.sqrt()), dist));
            }
        }
    }
    best
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + ab * t)
}

fn inside_any(roofs: &[Vec<Vec2>], p: Vec2) -> bool {
    roofs.iter().any(|r| cadaddy_geom::point_in_polygon(r, p))
}

/// What one roof plan gives.
#[derive(Clone, Debug, Default)]
pub(crate) struct Items {
    pub scuppers: Vec<Scupper>,
    pub hatches: Vec<RoofHatch>,
    pub crickets: Vec<Cricket>,
    /// What was read, and what was looked for and not found.
    pub notes: Vec<String>,
}

/// One roof plan to read.
pub(crate) struct Plan<'a> {
    pub level: &'a str,
    pub upf: f64,
    /// The roof plan's objects.
    pub plan: &'a [&'a Arc<Entity>],
    /// The whole sheet's objects (its keynote list and legend are often beside the plan).
    pub sheet: &'a [&'a Arc<Entity>],
    /// The roofs' outlines: their outside edges (the parapet's outside face).
    pub roofs: &'a [Vec<Vec2>],
    /// The crickets already read (by their notes): none made twice.
    pub known: &'a [Cricket],
}

/// A note on the plan, what it names, and its text (a keynote: `code: text`).
struct Note<'a> {
    t: &'a TextItem,
    item: Item,
    conductor: bool,
    text: String,
}

/// The roof plan's scuppers, hatches and crickets ([module docs](self)).
pub(crate) fn read(d: &Drawing, p: &Plan) -> Items {
    let rule = drainage();
    let acc = access();
    let upf = if p.upf.is_finite() && p.upf > 0.0 { p.upf } else { 12.0 };
    let mut out = Items::default();
    if p.roofs.is_empty() {
        return out;
    }
    let plan_texts = text_items(d, p.plan);
    let sheet_texts = text_items(d, p.sheet);
    let keys = keynote_lists(rule, &sheet_texts);
    let in_list = |t: &TextItem| keys.iter().any(|k| t.at.x >= k.area[0] && t.at.x <= k.area[2] && t.at.y >= k.area[1] && t.at.y <= k.area[3]);
    // The notes: words on the plan, or a keynote's code printed there about as tall as its list's.
    let mut notes: Vec<Note> = Vec::new();
    for t in plan_texts.iter().take(MAX_NOTES) {
        if in_list(t) {
            continue;
        }
        let v = t.value.trim();
        let keyed = keys.iter().find(|k| k.code == v.trim_end_matches('.') && (v.len() > 2 || v.contains('.') || k.code.len() > 2));
        let (text, words) = match keyed {
            Some(k) => (format!("keynote {}: {}", k.code, k.text), k.text.as_str()),
            None => (v.to_string(), v),
        };
        if let Some((item, conductor)) = named(rule, words) {
            notes.push(Note { t, item, conductor, text });
        }
    }
    // Numbered keynotes (`3`) only where the keynote reader takes the number for a marker.
    let segs: Vec<(Vec2, Vec2)> = super::exterior::segments(p.plan).into_iter().map(|(a, b, _)| (a, b)).collect();
    let heading = |u: &str| rule.keynote_headings.iter().any(|w| u.contains(&w.to_ascii_uppercase()));
    for l in super::keynotes::lists_under(&sheet_texts, heading) {
        for (number, at) in super::keynotes::tags(&plan_texts, &segs, &[], &[], &[], &l) {
            let Some(n) = l.notes.iter().find(|n| n.number == number) else { continue };
            let Some((item, conductor)) = named(rule, &n.text) else { continue };
            let at = Vec2::new(at[0], at[1]);
            let Some(t) = plan_texts.iter().find(|t| t.value.trim() == number && t.at.dist(at) < 2.0 * t.height) else { continue };
            if !notes.iter().any(|x| std::ptr::eq(x.t, t)) {
                notes.push(Note { t, item, conductor, text: format!("keynote {number}: {}", n.text) });
            }
        }
    }
    let h = {
        let mut hs: Vec<f64> = plan_texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
        hs.sort_by(f64::total_cmp);
        hs.get(hs.len() / 2).copied().unwrap_or(upf / 2.0)
    };
    let leaders = NoteLeaders::of(p.plan.iter().map(|e| &e.kind), h).with_texts(&plan_texts);
    let outlines: Vec<Vec<Vec2>> = super::exterior::outlines(p.plan).into_iter().map(|(q, _)| q).collect();
    for n in &notes {
        let tips = leaders.tips(n.t);
        let led = !tips.is_empty();
        let points: Vec<Vec2> = if led { tips } else { vec![n.t.at + Vec2::new(0.4 * n.t.height * n.t.value.len() as f64, 0.5 * n.t.height)] };
        for tip in points {
            match n.item {
                Item::Scupper | Item::Overflow => {
                    let reach = if led { rule.tip_reach_ft } else { rule.note_reach_ft } * upf;
                    if let Some(s) = scupper_at(p, rule, &segs, tip, reach, n) {
                        let gap = (s.width_in / 12.0 * upf).max(upf);
                        if out.scuppers.len() < MAX_ITEMS
                            && !out
                                .scuppers
                                .iter()
                                .any(|o| o.overflow == s.overflow && Vec2::new(o.at[0], o.at[1]).dist(Vec2::new(s.at[0], s.at[1])) < gap)
                        {
                            out.scuppers.push(s);
                        }
                    } else {
                        out.notes.push(format!("{}: points at no roof edge within {:.0} ft", n.text, reach / upf));
                    }
                }
                Item::Hatch => {
                    let hatch = hatch_at(&outlines, acc, tip, upf, p.level, &n.text);
                    let c = cadaddy_geom::Bounds2::from_points(hatch.outline.iter().map(|q| Vec2::new(q[0], q[1]))).center();
                    if out.hatches.len() < MAX_ITEMS
                        && !out
                            .hatches
                            .iter()
                            .any(|o| cadaddy_geom::point_in_polygon(&o.outline.iter().map(|q| Vec2::new(q[0], q[1])).collect::<Vec<_>>(), c))
                    {
                        out.hatches.push(hatch);
                    }
                }
                Item::Cricket => {
                    // A note pointing into an outline names it (one holding the note itself is
                    // the roof readers').
                    if !led {
                        continue;
                    }
                    let roof_area: f64 = p.roofs.iter().map(|r| cadaddy_geom::shoelace(r).abs()).fold(0.0, f64::max);
                    let q = outlines
                        .iter()
                        .filter(|q| cadaddy_geom::point_in_polygon(q, tip))
                        .filter(|q| cadaddy_geom::shoelace(q).abs() < 0.5 * roof_area && cadaddy_geom::shoelace(q).abs() >= upf * upf)
                        .min_by(|a, b| cadaddy_geom::shoelace(a).abs().total_cmp(&cadaddy_geom::shoelace(b).abs()));
                    if let Some(q) = q {
                        out.crickets.push(cricket(p.level, q, None, upf));
                    }
                }
            }
        }
    }
    hatched_crickets(d, p, rule, &sheet_texts, &mut out);
    let mut all: Vec<Cricket> = Vec::new();
    for c in std::mem::take(&mut out.crickets) {
        let q: Vec<Vec2> = c.outline.iter().map(|v| Vec2::new(v[0], v[1])).collect();
        let mid = centroid(&q);
        let known = |k: &Cricket| {
            let kq: Vec<Vec2> = k.outline.iter().map(|v| Vec2::new(v[0], v[1])).collect();
            cadaddy_geom::point_in_polygon(&kq, mid) || cadaddy_geom::point_in_polygon(&q, centroid(&kq))
        };
        if !p.known.iter().any(known) && !all.iter().any(known) && all.len() < MAX_ITEMS {
            all.push(c);
        }
    }
    out.crickets = merge_ridges(all, upf);
    out.notes.insert(
        0,
        format!(
            "{}: {} scupper(s) ({} overflow), {} roof hatch(es), {} cricket(s) from the roof plan's notes, keynotes and legend",
            p.level,
            out.scuppers.len(),
            out.scuppers.iter().filter(|s| s.overflow).count(),
            out.hatches.len(),
            out.crickets.len()
        ),
    );
    out
}

/// A leader starts within this many text heights of its note's lettering (a keynote's box round
/// it), its pieces meet within this share of one, it has at most this many pieces and is at
/// least and at most this long (a shorter one is a tick); an arrowhead at its tip is at most this big and this near it.
const LEADER_START_H: f64 = 2.0;
const LEADER_JOIN_H: f64 = 0.3;
const LEADER_PIECES: usize = 4;
const LEADER_SHORT_H: f64 = 1.5;
const LEADER_LONG_H: f64 = 40.0;
const ARROW_SIZE_H: f64 = 2.5;
const ARROW_AT_H: f64 = 1.5;
/// A leader's piece this far off level and plumb (radians) is slanted.
const LEADER_SLANT: f64 = 0.17;
/// Runs (lines, open polylines of a few corners) of one plan looked at, at most, and the corners
/// of one.
const MAX_RUNS: usize = 200_000;
const MAX_RUN_CORNERS: usize = 8;

/// A roof plan's leaders: its short open runs filed by their ends, and its arrowheads. A note's
/// leader leaves its lettering (or the box round a keynote) and ends away from it, at an
/// arrowhead or after a slanted run; notes stacked one over another have their leaders side by
/// side, so a run with another alongside is a leader too (unlike a wall's face).
struct NoteLeaders {
    /// Every note's lettering box: a run starting by two notes is the nearer one's.
    boxes: Vec<[f64; 4]>,
    runs: Vec<Vec<Vec2>>,
    heads: Vec<(Vec2, f64)>,
    cell: f64,
    ends: std::collections::HashMap<(i64, i64), Vec<usize>>,
}

impl NoteLeaders {
    fn of<'a>(kinds: impl Iterator<Item = &'a EntityKind>, h: f64) -> NoteLeaders {
        let mut runs: Vec<Vec<Vec2>> = Vec::new();
        let mut heads: Vec<(Vec2, f64)> = Vec::new();
        for k in kinds {
            if runs.len() >= MAX_RUNS {
                break;
            }
            match k {
                EntityKind::Line(l) => runs.push(vec![l.a.xy(), l.b.xy()]),
                EntityKind::LwPolyline(pl) => {
                    let mut pts: Vec<Vec2> = pl.vertices.iter().map(|v| v.p).collect();
                    pts.dedup_by(|a, b| a.dist(*b) <= 1e-9);
                    let closes = pl.closed || pts.len() > 2 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9);
                    if closes {
                        if pts.len() > 3 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9) {
                            pts.pop();
                        }
                        if pts.len() == 3 {
                            let c = centroid(&pts);
                            let size = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).fold(0.0, f64::max);
                            heads.push((c, size));
                        }
                    } else if (2..=MAX_RUN_CORNERS).contains(&pts.len()) {
                        runs.push(pts);
                    }
                }
                EntityKind::Solid(so) => {
                    let pts: Vec<Vec2> = so.corners.iter().map(|c| Vec2::new(c.x, c.y)).collect();
                    let size = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).fold(0.0, f64::max);
                    heads.push((centroid(&pts), size));
                }
                _ => {}
            }
        }
        runs.retain(|r| r.iter().all(|p| p.is_finite()));
        let cell = if h.is_finite() && h > 0.0 { 4.0 * h } else { 1.0 };
        let mut ends: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        for (i, r) in runs.iter().enumerate() {
            for p in [r.first(), r.last()].into_iter().flatten() {
                let v = ends.entry(Self::key(*p, cell)).or_default();
                if v.last() != Some(&i) {
                    v.push(i);
                }
            }
        }
        NoteLeaders { boxes: Vec::new(), runs, heads, cell, ends }
    }

    /// The same, knowing every note's lettering on the plan.
    fn with_texts(mut self, texts: &[TextItem]) -> NoteLeaders {
        self.boxes = texts.iter().take(MAX_NOTES).map(text_box).collect();
        self
    }

    fn key(p: Vec2, cell: f64) -> (i64, i64) {
        ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
    }

    /// The runs with an end within `r` of the box `b` (min x, min y, max x, max y).
    fn ending_by(&self, b: [f64; 4], r: f64) -> Vec<usize> {
        let (x0, y0) = Self::key(Vec2::new(b[0] - r, b[1] - r), self.cell);
        let (x1, y1) = Self::key(Vec2::new(b[2] + r, b[3] + r), self.cell);
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 2_500 {
            return Vec::new();
        }
        let mut out: Vec<usize> = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for i in self.ends.get(&(x, y)).into_iter().flatten() {
                    if !out.contains(i)
                        && self.runs.get(*i).is_some_and(|run| [run.first(), run.last()].into_iter().flatten().any(|p| box_dist(b, *p) <= r))
                    {
                        out.push(*i);
                    }
                }
            }
        }
        out
    }

    /// The far ends of the leaders from a note's lettering.
    fn tips(&self, t: &TextItem) -> Vec<Vec2> {
        let h = t.height;
        if !(h.is_finite() && h > 0.0) {
            return Vec::new();
        }
        let b = text_box(t);
        let start = LEADER_START_H * h;
        let slanted = |a: Vec2, c: Vec2| {
            let ang = angle_of(a, c);
            angle_gap(ang, 0.0) > LEADER_SLANT && angle_gap(ang, std::f64::consts::FRAC_PI_2) > LEADER_SLANT
        };
        let mut tips: Vec<Vec2> = Vec::new();
        for i in self.ending_by(b, start) {
            let Some(run) = self.runs.get(i) else { continue };
            let (Some(&f), Some(&l)) = (run.first(), run.last()) else { continue };
            let pts: Vec<Vec2> = if box_dist(b, f) <= box_dist(b, l) { run.clone() } else { run.iter().rev().copied().collect() };
            let (Some(&near), Some(&far)) = (pts.first(), pts.last()) else { continue };
            if box_dist(b, near) > start || box_dist(b, far) <= start {
                continue;
            }
            // Another note's lettering nearer its start: that note's leader.
            let mine = box_dist(b, near);
            if self.boxes.iter().any(|o| *o != b && box_dist(*o, near) < mine - 1e-9) {
                continue;
            }
            let mut length: f64 = pts.windows(2).filter_map(|w| Some(w.first()?.dist(*w.get(1)?))).sum();
            let mut slant = pts.windows(2).any(|w| w.first().zip(w.get(1)).is_some_and(|(a, c)| slanted(*a, *c)));
            let mut tip = far;
            let mut dir = pts.len().checked_sub(2).and_then(|k| pts.get(k)).map_or(Vec2::ZERO, |p| far - *p);
            let mut used = vec![i];
            for _ in 0..LEADER_PIECES {
                let tb = [tip.x, tip.y, tip.x, tip.y];
                let next = self.ending_by(tb, LEADER_JOIN_H * h).into_iter().filter(|j| !used.contains(j)).find_map(|j| {
                    let r = self.runs.get(j)?;
                    let (rf, rl) = (*r.first()?, *r.last()?);
                    let seq: Vec<Vec2> = if rf.dist(tip) <= rl.dist(tip) { r.clone() } else { r.iter().rev().copied().collect() };
                    let to = *seq.last()?;
                    let second = *seq.get(1)?;
                    let go = second - tip;
                    (go.dot(dir) > -0.2 * go.len() * dir.len() && box_dist(b, to) > start).then_some((j, seq))
                });
                let Some((j, seq)) = next else { break };
                used.push(j);
                length += seq.windows(2).filter_map(|w| Some(w.first()?.dist(*w.get(1)?))).sum::<f64>();
                slant |= seq.windows(2).any(|w| w.first().zip(w.get(1)).is_some_and(|(a, c)| slanted(*a, *c)));
                dir = seq.len().checked_sub(2).and_then(|k| seq.get(k)).zip(seq.last()).map_or(dir, |(a, c)| *c - *a);
                tip = seq.last().copied().unwrap_or(tip);
            }
            let headed = self.heads.iter().any(|(c, size)| *size <= ARROW_SIZE_H * h && c.dist(tip) <= ARROW_AT_H * h);
            if (LEADER_SHORT_H * h..=LEADER_LONG_H * h).contains(&length) && (headed || slant) && !tips.iter().any(|x| x.dist(tip) <= h) {
                tips.push(tip);
            }
        }
        tips
    }
}

/// A note's lettering as a box (min x, min y, max x, max y): its letters about 0.8 of its height
/// wide; turned, a square round its point.
fn text_box(t: &TextItem) -> [f64; 4] {
    let h = t.height;
    let n = t.value.trim().chars().count().min(64) as f64;
    if t.rotation.abs() < 0.05 {
        [t.at.x, t.at.y, t.at.x + 0.8 * h * n.max(1.0), t.at.y + h]
    } else {
        [t.at.x - h, t.at.y - h, t.at.x + h, t.at.y + h]
    }
}

/// How far a point is from a box (min x, min y, max x, max y); 0 inside it.
fn box_dist(b: [f64; 4], p: Vec2) -> f64 {
    let dx = (b[0] - p.x).max(p.x - b[2]).max(0.0);
    let dy = (b[1] - p.y).max(p.y - b[3]).max(0.0);
    dx.hypot(dy)
}

/// A scupper where a note points at the roof's edge: on the roof's edge by the point (the
/// parapet the build stands there), as wide as the drawn opening round the point (the jambs
/// across the drawn parapet each side of it: short lines square to it between its faces), at its
/// middle; no opening drawn, the rule's width at the point.
fn scupper_at(p: &Plan, rule: &DrainageRule, segs: &[(Vec2, Vec2)], tip: Vec2, reach: f64, n: &Note) -> Option<Scupper> {
    let upf = p.upf;
    let inch = upf / 12.0;
    let (at, u, dist) = on_edge(p.roofs, tip)?;
    if dist > reach {
        return None;
    }
    let normal = u.perp();
    let out = if inside_any(p.roofs, at + normal * inch) && !inside_any(p.roofs, at - normal * inch) { normal * -1.0 } else { normal };
    // Offsets from the point: along the parapet (`s`) and across it (`o`, outward).
    let s_of = |q: Vec2| (q - tip).dot(u);
    let o_of = |q: Vec2| (q - tip).dot(out);
    let near = 2.0 * rule.parapet_band_in * inch;
    // The drawn parapet's faces: long lines along it, past the point, near it across the parapet.
    let faces: Vec<f64> = segs
        .iter()
        .filter(|(a, b)| {
            let l = a.dist(*b);
            l >= 4.0 * upf
                && ((*b - *a) * (1.0 / l)).dot(u).abs() >= 0.98
                && s_of(*a).min(s_of(*b)) <= upf
                && s_of(*a).max(s_of(*b)) >= -upf
                && o_of((*a + *b) * 0.5).abs() <= near
        })
        .map(|(a, b)| o_of((*a + *b) * 0.5))
        .collect();
    let lo = faces.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = faces.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (lo, hi) = if hi - lo >= 2.0 * inch && hi - lo <= 2.0 * upf {
        (lo - 0.5 * inch, hi + 0.5 * inch)
    } else {
        // No faces to tell by: a band either side of the roof's edge.
        let e = o_of(at);
        (e - rule.parapet_band_in * inch, e + rule.parapet_band_in * inch)
    };
    let mut jambs: Vec<f64> = segs
        .iter()
        .filter(|(a, b)| {
            let l = a.dist(*b);
            l > 1e-9 && l <= hi - lo && ((*b - *a) * (1.0 / l)).dot(u).abs() <= 0.2
        })
        .filter(|(a, b)| [*a, *b].iter().all(|q| (lo..=hi).contains(&o_of(*q)) && s_of(*q).abs() <= 4.0 * upf))
        .map(|(a, b)| s_of((*a + *b) * 0.5))
        .collect();
    jambs.sort_by(f64::total_cmp);
    jambs.dedup_by(|a, b| (*a - *b).abs() < 0.5 * inch);
    let left = jambs.iter().copied().filter(|x| *x < 0.0).fold(f64::NEG_INFINITY, f64::max);
    let right = jambs.iter().copied().filter(|x| *x > 0.0).fold(f64::INFINITY, f64::min);
    let [w_min, w_max] = rule.opening_in;
    let width = (right - left) / inch;
    let s_at = s_of(at);
    let (mid, width_in, width_status) = if width.is_finite() && width >= w_min && width <= w_max {
        (at + u * ((left + right) / 2.0 - s_at), width, ValueStatus::Read)
    } else {
        (at, rule.scupper_in[0], ValueStatus::Default)
    };
    Some(Scupper {
        level: p.level.to_string(),
        at: [mid.x, mid.y],
        out: [out.x, out.y],
        width_in: (width_in * 100.0).round() / 100.0,
        width_status: Some(width_status),
        height_in: rule.scupper_in[1],
        overflow: n.item == Item::Overflow,
        conductor: n.conductor,
        note: n.text.chars().take(240).collect(),
    })
}

/// A roof hatch where a note points: the smallest box (a closed outline of a hatch's size) round
/// the point, widened to the outermost line of its curb drawn round it; none drawn, the rule's
/// size at the point.
fn hatch_at(outlines: &[Vec<Vec2>], acc: &AccessRule, tip: Vec2, upf: f64, level: &str, note: &str) -> RoofHatch {
    let [lo, hi] = acc.box_ft;
    let sized = |q: &Vec<Vec2>| {
        let b = Bounds2::from_points(q.iter().copied());
        !b.is_empty() && b.width().min(b.height()) >= lo * upf && b.width().max(b.height()) <= hi * upf
    };
    let near = |q: &Vec<Vec2>| {
        let b = Bounds2::from_points(q.iter().copied());
        let dx = (b.min.x - tip.x).max(tip.x - b.max.x).max(0.0);
        let dy = (b.min.y - tip.y).max(tip.y - b.max.y).max(0.0);
        dx.hypot(dy) <= upf
    };
    let area = |q: &Vec<Vec2>| cadaddy_geom::shoelace(q).abs();
    let first = outlines.iter().filter(|q| sized(q) && near(q)).min_by(|a, b| {
        let ina = cadaddy_geom::point_in_polygon(a, tip);
        let inb = cadaddy_geom::point_in_polygon(b, tip);
        inb.cmp(&ina).then(area(a).total_cmp(&area(b)))
    });
    match first {
        Some(q) => {
            let c = Bounds2::from_points(q.iter().copied()).center();
            let a0 = area(q);
            let outer = outlines
                .iter()
                .filter(|o| sized(o) && cadaddy_geom::point_in_polygon(o, c) && area(o) >= a0 && area(o) <= 1.5 * a0)
                .max_by(|a, b| area(a).total_cmp(&area(b)))
                .unwrap_or(q);
            RoofHatch {
                level: level.to_string(),
                outline: outer.iter().map(|v| [v.x, v.y]).collect(),
                size_status: Some(ValueStatus::Read),
                note: note.chars().take(240).collect(),
            }
        }
        None => {
            let (w, l) = (acc.hatch_in[0] / 24.0 * upf, acc.hatch_in[1] / 24.0 * upf);
            RoofHatch {
                level: level.to_string(),
                outline: vec![[tip.x - w, tip.y - l], [tip.x + w, tip.y - l], [tip.x + w, tip.y + l], [tip.x - w, tip.y + l]],
                size_status: Some(ValueStatus::Default),
                note: note.chars().take(240).collect(),
            }
        }
    }
}

fn centroid(q: &[Vec2]) -> Vec2 {
    let n = q.len().max(1) as f64;
    q.iter().fold(Vec2::ZERO, |a, p| a + *p) * (1.0 / n)
}

/// A cricket over `q`: its height from the tapered insulation's slope (`rise` per foot) over half
/// its longest side, else the roof readers' default.
fn cricket(level: &str, q: &[Vec2], rise: Option<f64>, upf: f64) -> Cricket {
    let q = &simplify(q, upf / 48.0);
    let longest = q.iter().zip(q.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).fold(0.0, f64::max) / upf;
    let (height_ft, status) = match rise {
        Some(r) if r > 0.0 && longest.is_finite() => ((r * longest / 2.0).clamp(1.0 / 12.0, 2.0), ValueStatus::Read),
        _ => (0.5, ValueStatus::Default),
    };
    Cricket { level: level.to_string(), outline: q.iter().map(|v| [v.x, v.y]).collect(), height_ft, height_status: Some(status) }
}

/// An outline's corners without those on a straight run between their neighbours (where other
/// lines met its sides), at the end of a spike out and back, or repeated.
fn simplify(q: &[Vec2], tol: f64) -> Vec<Vec2> {
    let mut u: Vec<Vec2> = q.to_vec();
    let mut k = 0;
    let mut guard = 0;
    while u.len() > 3 && k < u.len() && guard < 100_000 {
        guard += 1;
        let n = u.len();
        let (Some(p), Some(c), Some(x)) = (u.get((k + n - 1) % n).copied(), u.get(k).copied(), u.get((k + 1) % n).copied()) else { break };
        // On a straight run, or a spike out and back.
        let straight = (c - p).cross(x - c).abs() <= tol * (c - p).len().max((x - c).len()).max(tol);
        if straight || c.dist(p) <= tol {
            u.remove(k);
            k = k.saturating_sub(1);
        } else {
            k += 1;
        }
    }
    u
}

/// A legend's sample of a hatch: drawn lines (their angle, radians in [0, π), and spacing) or a
/// hatch pattern's name.
#[derive(Clone, Debug, PartialEq)]
enum Sample {
    Lines { angle: f64, spacing: f64 },
    Pattern(String),
}

/// The angle (radians in [0, π)) of a line.
fn angle_of(a: Vec2, b: Vec2) -> f64 {
    let t = (b.y - a.y).atan2(b.x - a.x);
    t.rem_euclid(std::f64::consts::PI)
}

/// How far apart two angles in [0, π) are as line directions.
fn angle_gap(a: f64, b: f64) -> f64 {
    let d = (a - b).abs() % std::f64::consts::PI;
    d.min(std::f64::consts::PI - d)
}

/// The usual gap between parallel lines (`lines` at `angle`): the median of their offsets' steps
/// (pieces of one line, offsets within `tol`, once).
fn spacing(lines: &[(Vec2, Vec2)], angle: f64, tol: f64) -> Option<f64> {
    let n = Vec2::new(-angle.sin(), angle.cos());
    let mut offs: Vec<f64> = lines.iter().map(|(a, b)| ((*a + *b) * 0.5).dot(n)).collect();
    offs.sort_by(f64::total_cmp);
    offs.dedup_by(|a, b| (*a - *b).abs() <= tol);
    let mut steps: Vec<f64> = offs.windows(2).filter_map(|w| Some(w.get(1)? - w.first()?)).filter(|s| *s > 1e-6).collect();
    steps.sort_by(f64::total_cmp);
    steps.get(steps.len() / 2).copied()
}

/// The legend rows naming crickets or tapered insulation: each one's sample (the box drawn beside
/// its words and how it is hatched) and the slope its words give.
fn legend_samples(d: &Drawing, sheet: &[&Arc<Entity>], rule: &DrainageRule, texts: &[TextItem]) -> Vec<(Sample, Bounds2, Option<f64>)> {
    let boxes: Vec<Vec<Vec2>> = super::exterior::outlines(sheet).into_iter().map(|(q, _)| q).collect();
    let segs: Vec<(Vec2, Vec2)> = super::exterior::segments(sheet).into_iter().map(|(a, b, _)| (a, b)).collect();
    let mut out: Vec<(Sample, Bounds2, Option<f64>)> = Vec::new();
    for t in texts.iter().filter(|t| t.rotation.abs() < 0.05 && rule.cricket_words.iter().any(|w| has_phrase(&t.value, w))) {
        let h = t.height;
        let reach = rule.legend_reach_h * h;
        // The sample: a box ending just left of the words, on their line.
        let sample = boxes
            .iter()
            .map(|q| Bounds2::from_points(q.iter().copied()))
            .filter(|b| {
                !b.is_empty()
                    && b.max.x <= t.at.x + 0.5 * h
                    && b.max.x >= t.at.x - reach
                    && b.min.y <= t.at.y + 2.0 * h
                    && b.max.y >= t.at.y - h
                    && b.width().max(b.height()) <= 2.0 * reach
                    && b.width().min(b.height()) >= 0.5 * h
            })
            .min_by(|a, b| (t.at.x - a.max.x).total_cmp(&(t.at.x - b.max.x)));
        let Some(bx) = sample else { continue };
        // Its words' slope: on its line or the lines under it.
        let rise = texts
            .iter()
            .filter(|o| (o.at.x - t.at.x).abs() < 2.0 * h && o.at.y <= t.at.y + 0.3 * h && o.at.y >= t.at.y - 3.5 * h)
            .find_map(|o| super::exterior::pitch(&o.value));
        // A hatch object in it, else the lines drawn across it.
        let pattern = sheet.iter().find_map(|e| match &e.kind {
            EntityKind::Hatch(hh) if !hh.solid && !hh.pattern.trim().is_empty() && !hh.pattern.eq_ignore_ascii_case("SOLID") => {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                (!b.is_empty() && bx.contains(b.center())).then(|| hh.pattern.trim().to_ascii_uppercase())
            }
            _ => None,
        });
        if let Some(name) = pattern {
            out.push((Sample::Pattern(name), bx, rise));
            continue;
        }
        let tol = 0.05 * h;
        let inner: Vec<(Vec2, Vec2)> = segs
            .iter()
            .copied()
            .filter(|(a, b)| {
                let m = (*a + *b) * 0.5;
                [*a, *b, m].iter().all(|q| q.x >= bx.min.x - tol && q.x <= bx.max.x + tol && q.y >= bx.min.y - tol && q.y <= bx.max.y + tol)
                    && (m.x - bx.min.x).min(bx.max.x - m.x).min(m.y - bx.min.y).min(bx.max.y - m.y) > tol
                    && a.dist(*b) > 0.2 * h
            })
            .collect();
        let mut best: Option<(f64, Vec<(Vec2, Vec2)>)> = None;
        for (a, b) in &inner {
            let ang = angle_of(*a, *b);
            let same: Vec<(Vec2, Vec2)> = inner.iter().copied().filter(|(c, e)| angle_gap(angle_of(*c, *e), ang) < 0.03).collect();
            if best.as_ref().is_none_or(|(_, v)| same.len() > v.len()) {
                best = Some((ang, same));
            }
        }
        if let Some((angle, lines)) = best.filter(|(_, v)| v.len() >= 3)
            && let Some(sp) = spacing(&lines, angle, tol).filter(|s| *s > 0.0)
        {
            out.push((Sample::Lines { angle, spacing: sp }, bx, rise));
        }
    }
    out
}

/// The crickets the plan hatches as its legend's cricket or tapered insulation sample: hatch
/// objects of the sample's pattern, and groups of parallel lines at its spacing and angle (or
/// the angle mirrored: each slope of a cricket hatched its own way), each over its outline (a
/// closed outline holding it, else the lines round it, else the lines' own extent).
fn hatched_crickets(d: &Drawing, p: &Plan, rule: &DrainageRule, sheet_texts: &[TextItem], out: &mut Items) {
    let upf = p.upf;
    let samples = legend_samples(d, p.sheet, rule, sheet_texts);
    if samples.is_empty() {
        return;
    }
    let roof_area: f64 = p.roofs.iter().map(|r| cadaddy_geom::shoelace(r).abs()).fold(0.0, f64::max);
    let fits = |q: &[Vec2]| {
        let a = cadaddy_geom::shoelace(q).abs();
        a >= upf * upf && a < 0.5 * roof_area && inside_any(p.roofs, centroid(q))
    };
    let in_sample = |c: Vec2| samples.iter().any(|(_, b, _)| b.contains(c));
    for (sample, _, rise) in &samples {
        match sample {
            Sample::Pattern(name) => {
                for e in p.plan.iter() {
                    let EntityKind::Hatch(hh) = &e.kind else { continue };
                    if !hh.pattern.trim().eq_ignore_ascii_case(name) {
                        continue;
                    }
                    let Some(lp) = hh.loops.iter().find(|l| l.outer).or_else(|| hh.loops.first()) else { continue };
                    let q: Vec<Vec2> = lp.vertices.iter().map(|v| Vec2::new(v.p.x, v.p.y)).collect();
                    if q.len() >= 3 && fits(&q) && !in_sample(centroid(&q)) {
                        out.crickets.push(cricket(p.level, &q, *rise, upf));
                    }
                }
            }
            Sample::Lines { angle, spacing: sp } => {
                let segs: Vec<(Vec2, Vec2)> = super::exterior::segments(p.plan).into_iter().map(|(a, b, _)| (a, b)).collect();
                let tol = rule.hatch_spacing_tolerance;
                let slant = rule.hatch_angle_deg.to_radians();
                let mirror = std::f64::consts::PI - angle;
                let families = [*angle, mirror];
                let mut groups: Vec<Vec<(Vec2, Vec2)>> = Vec::new();
                for (fi, fam) in families.iter().enumerate() {
                    // Mirrored is the same family when the sample is level or plumb.
                    if fi == 1 && angle_gap(*fam, *angle) < slant {
                        continue;
                    }
                    let n = Vec2::new(-fam.sin(), fam.cos());
                    let mut lines: Vec<(f64, Vec2, Vec2)> = segs
                        .iter()
                        .filter(|(a, b)| a.dist(*b) >= 0.5 * sp && angle_gap(angle_of(*a, *b), *fam) < slant)
                        .filter(|(a, b)| inside_any(p.roofs, (*a + *b) * 0.5) && !in_sample((*a + *b) * 0.5))
                        .map(|(a, b)| (((*a + *b) * 0.5).dot(n), *a, *b))
                        .take(MAX_HATCH_LINES)
                        .collect();
                    lines.sort_by(|x, y| x.0.total_cmp(&y.0));
                    // Neighbours: the next line over at about the spacing, alongside it.
                    let mut parent: Vec<usize> = (0..lines.len()).collect();
                    fn root(parent: &mut [usize], mut i: usize) -> usize {
                        while let Some(&p) = parent.get(i) {
                            if p == i {
                                break;
                            }
                            let gp = parent.get(p).copied().unwrap_or(p);
                            if let Some(x) = parent.get_mut(i) {
                                *x = gp;
                            }
                            i = p;
                        }
                        i
                    }
                    for i in 0..lines.len() {
                        let Some(&(oi, ai, bi)) = lines.get(i) else { continue };
                        for j in i + 1..lines.len() {
                            let Some(&(oj, aj, bj)) = lines.get(j) else { break };
                            let step = oj - oi;
                            if step > (1.0 + tol) * sp {
                                break;
                            }
                            if step < (1.0 - tol) * sp {
                                continue;
                            }
                            let near = seg_dist(aj, ai, bi).min(seg_dist(bj, ai, bi)).min(seg_dist(ai, aj, bj)).min(seg_dist(bi, aj, bj));
                            if near <= 1.6 * sp {
                                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                                if let Some(x) = parent.get_mut(ri) {
                                    *x = rj;
                                }
                            }
                        }
                    }
                    let mut by: BTreeMap<usize, Vec<(Vec2, Vec2)>> = BTreeMap::new();
                    for i in 0..lines.len() {
                        let r = root(&mut parent, i);
                        if let Some(&(_, a, b)) = lines.get(i) {
                            by.entry(r).or_default().push((a, b));
                        }
                    }
                    groups.extend(by.into_values().filter(|g| g.len() >= 3));
                }
                let outlines: Vec<Vec<Vec2>> = super::exterior::outlines(p.plan).into_iter().map(|(q, _)| q).collect();
                for g in groups.into_iter().take(MAX_HATCH_AREAS) {
                    let mids: Vec<Vec2> = g.iter().map(|(a, b)| (*a + *b) * 0.5).collect();
                    let holds = |q: &[Vec2]| 5 * mids.iter().filter(|m| cadaddy_geom::point_in_polygon(q, **m)).count() >= 4 * mids.len();
                    let closed = outlines
                        .iter()
                        .filter(|q| fits(q) && holds(q))
                        .min_by(|a, b| cadaddy_geom::shoelace(a).abs().total_cmp(&cadaddy_geom::shoelace(b).abs()))
                        .cloned();
                    let q = closed.or_else(|| {
                        // The lines round it: every other line of the plan, the hatch's own left out.
                        let pen: Vec<Vec<Vec2>> = segs
                            .iter()
                            .filter(|(a, b)| {
                                !g.iter().any(|(c, e)| (c.dist(*a) < 1e-9 && e.dist(*b) < 1e-9) || (c.dist(*b) < 1e-9 && e.dist(*a) < 1e-9))
                            })
                            .map(|(a, b)| vec![*a, *b])
                            .collect();
                        let seed = *mids.get(mids.len() / 2)?;
                        let b = cadaddy_geom::region::boundary_at(&pen, seed, upf / 48.0)?;
                        (fits(&b.outer) && holds(&b.outer)).then_some(b.outer)
                    });
                    let q = q.unwrap_or_else(|| hull(g.iter().flat_map(|(a, b)| [*a, *b]).collect()));
                    if q.len() >= 3 && fits(&q) {
                        out.crickets.push(cricket(p.level, &q, *rise, upf));
                    }
                }
            }
        }
    }
}

/// The convex hull of points, counter-clockwise.
fn hull(mut pts: Vec<Vec2>) -> Vec<Vec2> {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).cross(b - o);
    let mut lower: Vec<Vec2> = Vec::new();
    for p in &pts {
        while lower.len() >= 2 && lower.get(lower.len() - 2).zip(lower.last()).is_some_and(|(o, a)| cross(*o, *a, *p) <= 0.0) {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for p in pts.iter().rev() {
        while upper.len() >= 2 && upper.get(upper.len() - 2).zip(upper.last()).is_some_and(|(o, a)| cross(*o, *a, *p) <= 0.0) {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Crickets that overlap or share a side (a ridge between two slopes hatched each its own way)
/// joined into one.
fn merge_ridges(crickets: Vec<Cricket>, upf: f64) -> Vec<Cricket> {
    let ring = |c: &Cricket| c.outline.iter().map(|v| Vec2::new(v[0], v[1])).collect::<Vec<_>>();
    let mut out: Vec<Cricket> = Vec::new();
    for c in crickets.into_iter().take(MAX_ITEMS) {
        let mut q = ring(&c);
        let mut cur = c;
        for _ in 0..MAX_ITEMS {
            let hit = out.iter().enumerate().find_map(|(i, o)| joined(&ring(o), &q, upf).map(|u| (i, u)));
            let Some((i, u)) = hit else { break };
            if i >= out.len() {
                break;
            }
            let o = out.remove(i);
            q = u;
            cur = Cricket {
                level: cur.level.clone(),
                outline: q.iter().map(|v| [v.x, v.y]).collect(),
                height_ft: cur.height_ft.max(o.height_ft),
                height_status: if cur.height_status == Some(ValueStatus::Read) || o.height_status == Some(ValueStatus::Read) {
                    Some(ValueStatus::Read)
                } else {
                    cur.height_status
                },
            };
        }
        out.push(cur);
    }
    out
}

/// How long two outlines run along one another (their sides on one line, overlapping).
fn shared_side(a: &[Vec2], b: &[Vec2], tol: f64) -> f64 {
    let mut total = 0.0;
    for (a0, a1) in a.iter().zip(a.iter().cycle().skip(1)) {
        let l = a0.dist(*a1);
        if l <= tol {
            continue;
        }
        let u = (*a1 - *a0) * (1.0 / l);
        for (b0, b1) in b.iter().zip(b.iter().cycle().skip(1)) {
            if (*b0 - *a0).cross(u).abs() > tol || (*b1 - *a0).cross(u).abs() > tol {
                continue;
            }
            let (t0, t1) = ((*b0 - *a0).dot(u), (*b1 - *a0).dot(u));
            total += (t0.max(t1).min(l) - t0.min(t1).max(0.0)).max(0.0);
        }
    }
    total
}

/// Two outlines as one, when they overlap or share a side at least two feet long: the outline
/// round both.
fn joined(a: &[Vec2], b: &[Vec2], upf: f64) -> Option<Vec<Vec2>> {
    use cadaddy_geom::boolean::{BoolOp, boolean};
    let tol = upf / 12.0;
    let pv = |q: &[Vec2]| q.iter().map(|p| cadaddy_geom::PolyVertex { p: *p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect::<Vec<_>>();
    let (ba, bb) = (Bounds2::from_points(a.iter().copied()), Bounds2::from_points(b.iter().copied()));
    if ba.is_empty()
        || bb.is_empty()
        || ba.min.x > bb.max.x + tol
        || bb.min.x > ba.max.x + tol
        || ba.min.y > bb.max.y + tol
        || bb.min.y > ba.max.y + tol
    {
        return None;
    }
    let area = |loops: &[Vec<cadaddy_geom::PolyVertex>]| {
        loops.iter().map(|l| cadaddy_geom::shoelace(&l.iter().map(|v| v.p).collect::<Vec<_>>())).sum::<f64>().abs()
    };
    let overlap = boolean(&[pv(a)], &[pv(b)], BoolOp::Intersection, tol).map(|l| area(&l)).unwrap_or(0.0);
    if overlap < upf * upf && shared_side(a, b, tol) < 2.0 * upf {
        return None;
    }
    let u = boolean(&[pv(a)], &[pv(b)], BoolOp::Union, tol).ok()?;
    let best = u
        .iter()
        .map(|l| l.iter().map(|v| v.p).collect::<Vec<_>>())
        .max_by(|x, y| cadaddy_geom::shoelace(x).abs().total_cmp(&cadaddy_geom::shoelace(y).abs()))?;
    let q = simplify(&best, tol);
    (q.len() >= 3).then_some(q)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &str, x: f64, y: f64, h: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    /// A keynote list printed as a code column with its text beside it (its next lines under the
    /// text) reads each code's whole text; a numbered list reads too.
    #[test]
    fn keynote_lists_read_code_columns_and_numbered_notes() {
        let rule = drainage();
        let texts = vec![
            t("KEYNOTES", 0.0, 100.0, 4.0),
            t("1100.01", 0.0, 90.0, 2.0),
            t("SHEET METAL COPING", 10.0, 90.0, 2.0),
            t("1100.02", 0.0, 84.0, 2.0),
            t("GALVANIZED THRU-WALL SCUPPER,", 10.0, 84.0, 2.0),
            t("LEADER HEAD AND DOWNSPOUT", 10.0, 81.0, 2.0),
            t("1100.03", 0.0, 75.0, 2.0),
            t("ROOF ACCESS HATCH", 10.0, 75.0, 2.0),
        ];
        let keys = keynote_lists(rule, &texts);
        let get = |c: &str| keys.iter().find(|k| k.code == c).map(|k| k.text.clone());
        assert_eq!(get("1100.02").as_deref(), Some("GALVANIZED THRU-WALL SCUPPER, LEADER HEAD AND DOWNSPOUT"));
        assert_eq!(get("1100.03").as_deref(), Some("ROOF ACCESS HATCH"));
        assert_eq!(named(rule, &get("1100.02").unwrap_or_default()), Some((Item::Scupper, true)));
        assert_eq!(named(rule, "OVERFLOW SCUPPER W/ FACING"), Some((Item::Overflow, false)));
        assert_eq!(named(rule, "SHEET METAL COPING"), None);
        assert_eq!(named(rule, "TAPERED INSULATION CRICKET"), Some((Item::Cricket, false)));
        let numbered = vec![t("SHEET NOTES:", 0.0, 100.0, 4.0), t("1. ROOF HATCH, 30\" X 36\"", 0.0, 92.0, 2.0)];
        assert!(keynote_lists(rule, &numbered).iter().any(|k| k.code == "1" && k.text.contains("ROOF HATCH")));
        // Hostile lists never panic.
        let junk: Vec<TextItem> = (0..500).map(|i| t(&"9".repeat(i % 12 + 1), 0.0, -(i as f64), 2.0)).collect();
        let _ = keynote_lists(rule, &[vec![t("KEYNOTES", 0.0, 10.0, 4.0)], junk].concat());
    }

    /// Two hatched halves of a cricket sharing their ridge are one outline round both.
    #[test]
    fn halves_sharing_a_ridge_are_one_cricket() {
        let a = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 5.0)];
        let b = vec![Vec2::new(10.0, 0.0), Vec2::new(20.0, 0.0), Vec2::new(10.0, 5.0)];
        let u = joined(&a, &b, 1.0).unwrap_or_default();
        assert_eq!(u.len(), 3, "{u:?}");
        assert!((cadaddy_geom::shoelace(&u).abs() - 50.0).abs() < 1e-9);
        let c = |q: &[Vec2]| Cricket { level: "R".into(), outline: q.iter().map(|v| [v.x, v.y]).collect(), height_ft: 0.5, height_status: None };
        let far = vec![Vec2::new(50.0, 0.0), Vec2::new(60.0, 0.0), Vec2::new(55.0, 5.0)];
        assert_eq!(merge_ridges(vec![c(&a), c(&far), c(&b)], 1.0).len(), 2);
        assert_eq!(hull(vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.5, 0.2), Vec2::new(0.5, 1.0)]).len(), 3);
    }
}
