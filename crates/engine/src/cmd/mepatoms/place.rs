//! The raceway by where it runs (Q6748).
//!
//! - [`spec_places`]: the specification's raceway-applications table (MasterFormat 26 05 33 Part
//!   3, `RACEWAY APPLICATION`), read by place and use: the raceway outdoors (exposed, above
//!   grade) and the final connection to motors and vibrating equipment (dry, damp or wet), with
//!   the longest whip a paragraph allows.
//! - [`Where`]: whether a point of a run is outdoors: on a roof level outside its rooms, above the
//!   roof deck over the top storey, or more than the rules' distance outside its level's
//!   footprint, above grade.
//! - [`lay`]: a run's pieces stretch by stretch: each outdoor stretch in the outdoor raceway, each
//!   equipment end's whip flexible (FMC dry, LFMC outdoors), joined by a combination coupling
//!   where the material changes (or each ending in its connector at the device between).
//!
//! The words, the defaults and their sources are rules data (`mepatoms.json` `place`).

use cadaddy_doc::props::{Source, SourceKind};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::BuildingSpec;
use serde::{Deserialize, Serialize};

use super::{AtomRules, Pieces, has_word, path_ft, raceway_pieces_ending, sub_path};

/// Lines of a raceway-applications article read, at most.
const MAX_LINES: usize = 400;
/// Stretches one run is cut into, at most.
const MAX_STRETCHES: usize = 64;
/// Halvings when finding where a leg goes out of doors.
const BISECT: usize = 24;
/// Elements looked at for the levels' stacking moves, at most.
const MAX_ELEMENTS: usize = 2_000_000;

/// The whip's rules (`place.whip`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WhipRules {
    pub dry: String,
    pub wet: String,
    pub length_ft: f64,
    pub max_ft: f64,
    /// Equipment that takes no whip (a box, a cabinet, a control panel), by its words.
    pub no_whip_words: Vec<String>,
    pub no_whip_source: String,
    pub source: String,
    pub length_source: String,
}

/// The rules' words and defaults (`mepatoms.json` `place`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct PlaceRules {
    pub heading_words: Vec<String>,
    pub outdoor_words: Vec<String>,
    pub indoor_words: Vec<String>,
    pub exposed_words: Vec<String>,
    pub damage_words: Vec<String>,
    pub whip_words: Vec<String>,
    pub wet_words: Vec<String>,
    pub except_words: Vec<String>,
    pub length_words: Vec<String>,
    pub flex_words: Vec<String>,
    /// Raceways a run named that stay as named outdoors.
    pub outdoor_ok: Vec<String>,
    pub outdoor_ok_source: String,
    pub outdoor_raceway: String,
    pub outdoor_source: String,
    pub outside_source: String,
    pub roof_source: String,
    pub joint_item: String,
    pub joint_source: String,
    pub whip: WhipRules,
}

/// What the specification says of the raceway by place, as the job read it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Places {
    /// Outdoors above grade, exposed: its raceways (the rules' names, the first preferred).
    pub outdoor: Vec<String>,
    pub outdoor_source: String,
    /// The final connection to motors and vibrating equipment in a dry place (indoors).
    pub whip_dry: Vec<String>,
    /// … in a damp or wet place, and outdoors.
    pub whip_wet: Vec<String>,
    pub whip_source: String,
    /// The longest flexible connection a paragraph allows, feet.
    pub whip_max_ft: Option<f64>,
    pub whip_max_source: String,
}

impl Places {
    /// Fills what `other` read and this has not.
    pub(crate) fn merge(&mut self, other: Places) {
        if self.outdoor.is_empty() && !other.outdoor.is_empty() {
            self.outdoor = other.outdoor;
            self.outdoor_source = other.outdoor_source;
        }
        if self.whip_dry.is_empty() && self.whip_wet.is_empty() && !(other.whip_dry.is_empty() && other.whip_wet.is_empty()) {
            self.whip_dry = other.whip_dry;
            self.whip_wet = other.whip_wet;
            self.whip_source = other.whip_source;
        }
        if self.whip_max_ft.is_none() && other.whip_max_ft.is_some() {
            self.whip_max_ft = other.whip_max_ft;
            self.whip_max_source = other.whip_max_source;
        }
    }
}

/// The raceways a text names (the rules' names), in the order it names them; a name inside a
/// longer one (`FLEXIBLE METAL CONDUIT` in `LIQUIDTIGHT FLEXIBLE METAL CONDUIT`) is the longer's.
pub(crate) fn raceways_named(text: &str, rules: &AtomRules) -> Vec<String> {
    let up = text.to_ascii_uppercase();
    let mut hits: Vec<(usize, usize, &str)> = Vec::new();
    for (key, rw) in &rules.raceways {
        for w in &rw.words {
            let w = w.to_ascii_uppercase();
            if w.is_empty() {
                continue;
            }
            let mut from = 0;
            while let Some(i) = up.get(from..).and_then(|s| s.find(&w)).map(|i| i + from) {
                let end = i + w.len();
                if i.checked_sub(1).and_then(|j| up.as_bytes().get(j)).is_none_or(|c| !c.is_ascii_alphanumeric())
                    && up.as_bytes().get(end).is_none_or(|c| !c.is_ascii_alphanumeric())
                {
                    hits.push((i, end, key.as_str()));
                }
                from = end;
                if hits.len() > 200 {
                    break;
                }
            }
        }
    }
    let inside = |h: &(usize, usize, &str)| hits.iter().any(|o| o.2 != h.2 && o.0 <= h.0 && o.1 >= h.1 && o.1 - o.0 > h.1 - h.0);
    let mut kept: Vec<(usize, &str)> = hits.iter().filter(|h| !inside(h)).map(|h| (h.0, h.2)).collect();
    kept.sort_by_key(|k| k.0);
    let mut out: Vec<String> = Vec::new();
    for (_, k) in kept {
        if !out.iter().any(|o| o == k) {
            out.push(k.to_string());
        }
    }
    out
}

/// A paragraph marker at a line's start (`A.`, `1.`, `a.`), and the text after it.
fn marker(line: &str) -> Option<(char, &str)> {
    let t = line.trim_start();
    let (head, rest) = t.split_once('.')?;
    let kind = if head.len() == 1 && head.chars().all(|c| c.is_ascii_uppercase()) {
        'A'
    } else if (1..=2).contains(&head.len()) && head.chars().all(|c| c.is_ascii_digit()) {
        '1'
    } else if head.len() == 1 && head.chars().all(|c| c.is_ascii_lowercase()) {
        'a'
    } else {
        return None;
    };
    // `1.5 ft` is no marker: the marker stands alone or before a space.
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then_some((kind, rest.trim()))
}

/// An article heading (`3.2`, `3.2 INSTALLATION`): the end of the one being read.
fn article(line: &str) -> bool {
    let t = line.trim();
    let head = t.split_whitespace().next().unwrap_or_default();
    let mut parts = head.split('.');
    let (Some(a), Some(b)) = (parts.next(), parts.next()) else { return false };
    !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()) && parts.next().is_none()
}

fn any_word(up: &str, words: &[String]) -> bool {
    words.iter().any(|w| has_word(up, &w.to_ascii_uppercase()))
}

/// A length a phrase gives (`6 FEET`, `72 INCHES`, `6'`, `72"`), feet.
fn length_ft(up: &str) -> Option<f64> {
    let toks: Vec<&str> = up.split_whitespace().take(20).collect();
    for (i, t) in toks.iter().enumerate() {
        let num: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let Ok(v) = num.parse::<f64>() else { continue };
        let rest = t.get(num.len()..).unwrap_or_default();
        let unit = if rest.is_empty() || rest.starts_with('(') { toks.get(i + 1).copied().unwrap_or_default() } else { rest };
        let unit = unit.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '\'' && c != '"');
        let ft = if unit.starts_with("FEET") || unit.starts_with("FOOT") || unit == "FT" || unit.starts_with('\'') {
            v
        } else if unit.starts_with("INCH") || unit == "IN" || unit.starts_with('"') {
            v / 12.0
        } else {
            continue;
        };
        if ft.is_finite() && ft > 0.0 && ft <= 50.0 {
            return Some(ft);
        }
    }
    None
}

/// What a specification's text says of the raceway by place (see the module docs). `section`:
/// its number, for the citations.
pub(crate) fn spec_places(text: &str, section: &str, rules: &AtomRules) -> Places {
    let pr = &rules.place;
    let mut out = Places::default();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    // The flexible connection's longest allowed length, anywhere in the section.
    let flat = lines.join(" ").to_ascii_uppercase();
    for sentence in flat.split(". ").take(5_000) {
        if !any_word(sentence, &pr.flex_words) {
            continue;
        }
        for w in &pr.length_words {
            let Some(i) = sentence.find(&w.to_ascii_uppercase()) else { continue };
            // `MAXIMUM 6 FEET` or `72 INCHES MAXIMUM`: the length after the word, else just before.
            let before =
                sentence.get(..i).map(|b| b.split_whitespace().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" "));
            if let Some(ft) = sentence.get(i + w.len()..).and_then(length_ft).or_else(|| before.as_deref().and_then(length_ft)) {
                out.whip_max_ft = Some(ft);
                out.whip_max_source = format!("spec {}: {}", section.trim(), sentence.trim().chars().take(240).collect::<String>());
                break;
            }
        }
        if out.whip_max_ft.is_some() {
            break;
        }
    }
    let up_lines: Vec<String> = lines.iter().map(|l| l.to_ascii_uppercase()).collect();
    let Some(start) = up_lines.iter().position(|l| pr.heading_words.iter().any(|w| l.contains(&w.to_ascii_uppercase()))) else { return out };
    // Its paragraphs: (marker kind, marker, text), continuation lines joined.
    let mut items: Vec<(char, String, String)> = Vec::new();
    for (l, up) in lines.iter().zip(&up_lines).skip(start + 1).take(MAX_LINES) {
        if article(l) {
            break;
        }
        // A page's running header or footer (the section's title in capitals) is not text.
        if up.contains(&section.replace(' ', "")) && !up.contains(':') {
            continue;
        }
        match marker(l) {
            Some((k, rest)) => {
                let m = l.trim_start().split('.').next().unwrap_or_default().to_string();
                items.push((k, m, rest.to_string()));
            }
            None => {
                if let Some(last) = items.last_mut() {
                    if !last.2.is_empty() {
                        last.2.push(' ');
                    }
                    last.2.push_str(l);
                }
            }
        }
    }
    // Each lettered paragraph a place (`Outdoors:`), its numbered ones the uses there.
    let mut place: Option<(bool, String)> = None;
    for (k, m, body) in &items {
        let up = body.to_ascii_uppercase();
        if *k == 'A' {
            let head = up.split(':').next().unwrap_or_default();
            place = if any_word(head, &pr.outdoor_words) {
                Some((true, m.clone()))
            } else if any_word(head, &pr.indoor_words) {
                Some((false, m.clone()))
            } else {
                None
            };
            continue;
        }
        let Some((outdoors, letter)) = place.as_ref() else { continue };
        let Some((what, said)) = up.split_once(':') else { continue };
        let cite = format!("spec {} {}.{}: {}", section.trim(), letter, m, body.split_whitespace().collect::<Vec<_>>().join(" "));
        if any_word(what, &pr.whip_words) {
            // `FMC, except use LFMC in damp or wet locations`: the dry one, then the wet one.
            let split = pr.except_words.iter().filter_map(|w| said.find(&format!(" {}", w.to_ascii_uppercase()))).min();
            let (first, then) = split.map_or((said, ""), |i| (said.get(..i).unwrap_or(said), said.get(i..).unwrap_or_default()));
            let main = raceways_named(first, rules);
            let wet = if any_word(then, &pr.wet_words) { raceways_named(then, rules) } else { Vec::new() };
            if *outdoors {
                if out.whip_wet.is_empty() {
                    out.whip_wet = main;
                }
            } else {
                if out.whip_dry.is_empty() {
                    out.whip_dry = main;
                }
                if !wet.is_empty() {
                    out.whip_wet = wet;
                }
            }
            if out.whip_source.is_empty() || !*outdoors {
                out.whip_source = cite;
            }
            continue;
        }
        if *outdoors && out.outdoor.is_empty() && any_word(what, &pr.exposed_words) && !any_word(what, &pr.damage_words) {
            out.outdoor = raceways_named(said, rules);
            out.outdoor_source = cite;
        }
    }
    out
}

/// Where a point of a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Indoors,
    Outdoors,
}

/// Whether points of the runs are outdoors (see the module docs).
pub(crate) struct Where {
    /// Each level: its name (lower case), floor (sheet units), whether a roof level.
    levels: Vec<(String, f64, bool)>,
    /// The roof deck over the top storey (sheet units).
    deck: Option<f64>,
    fps: super::super::propfill::Footprints,
    /// Each level's stacking move (lower case name): the runs are laid where the stacked
    /// building has them, the footprints on the levels' own plans.
    moves: std::collections::HashMap<String, Vec2>,
    outside: f64,
    tol: f64,
}

impl Where {
    pub(crate) fn of(d: &cadaddy_doc::Drawing, sp: &BuildingSpec, upf: f64) -> Self {
        let levels: Vec<(String, f64, bool)> = sp
            .levels
            .iter()
            .map(|l| (l.name.to_ascii_lowercase(), l.elevation_ft * upf, super::super::wallgen::roof_level(&sp.levels, &l.name)))
            .collect();
        let top_storey = levels.iter().filter(|l| !l.2).map(|l| l.1).fold(f64::NEG_INFINITY, f64::max);
        let deck = levels.iter().filter(|l| l.2 && l.1 > top_storey).map(|l| l.1).reduce(f64::min);
        // A level's floor's move (what its footprint is taken back by), else any element's
        // stacked with it (the raceway's own pieces are laid stacked, untagged).
        let mut moves: std::collections::HashMap<String, (Vec2, bool)> = std::collections::HashMap::new();
        for e in d.model.iter().take(MAX_ELEMENTS) {
            let Some(made) = super::super::wallgen::made_as(e) else { continue };
            let Some(l) = super::super::bspec::made_level(e) else { continue };
            let floor = made == "floor";
            let off = super::super::bspec::stacked_by(e);
            let have = moves.get(&l.to_ascii_lowercase()).copied();
            if have.is_none_or(|(_, f)| !f && (floor || have.is_some_and(|(v, _)| v.len() <= 1e-9) && off.len() > 1e-9)) {
                moves.insert(l.to_ascii_lowercase(), (off, floor));
            }
        }
        let moves = moves.into_iter().map(|(k, (v, _))| (k, v)).collect();
        Where {
            levels,
            deck,
            fps: super::super::propfill::Footprints::of(d, sp),
            moves,
            outside: super::super::conduitroute::rules().site.wall_ft.max(0.0) * upf,
            tol: upf / 4.0,
        }
    }

    /// Where `p` (on `level`'s plan) is; `in_room`: whether a room of a level holds a plan point.
    pub(crate) fn at(&self, level: &str, p: Vec3, in_room: &dyn Fn(&str, Vec2) -> bool) -> Place {
        let lname = level.to_ascii_lowercase();
        let Some((_, floor, roof)) = self.levels.iter().find(|l| l.0 == lname) else { return Place::Indoors };
        let q = Vec2::new(p.x, p.y);
        if *roof {
            return if p.z >= floor - self.tol && !in_room(level, q) { Place::Outdoors } else { Place::Indoors };
        }
        if self.deck.is_some_and(|z| p.z > z + self.tol) {
            return Place::Outdoors;
        }
        let on_plan = q - self.moves.get(&lname).copied().unwrap_or(Vec2::new(0.0, 0.0));
        let out = self.fps.outside(level, on_plan).is_some_and(|o| o.is_finite() && o > self.outside);
        if out && p.z >= floor - self.tol { Place::Outdoors } else { Place::Indoors }
    }
}

/// How far along `path` from its end `end` (0 its start, 1 its end), feet, the path first passes
/// within `touch` of `q`: where a device on the way (a disconnect) stands on it.
pub(crate) fn station_from_end(path: &[Vec3], end: usize, q: Vec3, touch: f64, upf: f64) -> Option<f64> {
    let pts: Vec<Vec3> = if end == 0 { path.to_vec() } else { path.iter().rev().copied().collect() };
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let [a, b] = w else { continue };
        let ab = *b - *a;
        let l2 = ab.dot(ab);
        let t = if l2 > 1e-12 { ((q - *a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let c = *a + ab * t;
        if super::dist(c, q) <= touch {
            return Some((acc + t * l2.sqrt()) / upf);
        }
        acc += l2.sqrt();
    }
    None
}

/// A stretch of a run and what it is laid in.
#[derive(Clone, Debug)]
pub(crate) struct Stretch {
    pub pts: Vec<Vec3>,
    /// Its raceway (a key of the rules' raceways).
    pub name: String,
    pub source: Source,
    /// `indoors` / `outdoors`, and a whip's equipment (empty: none).
    pub place: Place,
    pub whip: String,
    /// It ends (its end 1) at a device the next stretch starts from (a disconnect): each ends
    /// in its own connector there, no coupling between.
    pub at_device: bool,
}

/// The point `s` (sheet units) along `path` from its start, and the part before and after it.
fn cut_at(path: &[Vec3], upf: f64, s_ft: f64) -> (Vec<Vec3>, Vec<Vec3>) {
    let total = path_ft(path, upf);
    let s = s_ft.clamp(0.0, total);
    (sub_path(path, upf, 0.0, s), sub_path(path, upf, s, total))
}

/// A run's path cut where it goes out of doors or comes back in: each part and its place.
pub(crate) fn by_place(path: &[Vec3], at: &dyn Fn(Vec3) -> Place) -> Vec<(Vec<Vec3>, Place)> {
    let mut out: Vec<(Vec<Vec3>, Place)> = Vec::new();
    let Some(first) = path.first().copied() else { return out };
    let mut cur = vec![first];
    let mut here = at(first);
    for w in path.windows(2) {
        let [a, b] = w else { continue };
        let pb = at(*b);
        if pb != here && out.len() < MAX_STRETCHES {
            // Where along the leg it changes.
            let (mut lo, mut hi) = (0.0f64, 1.0f64);
            for _ in 0..BISECT {
                let mid = (lo + hi) / 2.0;
                if at(*a + (*b - *a) * mid) == here {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let x = *a + (*b - *a) * hi;
            cur.push(x);
            out.push((std::mem::take(&mut cur), here));
            cur = vec![x];
            here = pb;
        }
        cur.push(*b);
    }
    out.push((cur, here));
    out.retain(|(p, _)| p.len() >= 2);
    out
}

/// The stretches in the other direction (each one's path reversed; a device joint stays between
/// the same two stretches).
fn reversed(mut stretches: Vec<Stretch>) -> Vec<Stretch> {
    let n = stretches.len();
    let flags: Vec<bool> = stretches.iter().map(|s| s.at_device).collect();
    stretches.reverse();
    for (i, s) in stretches.iter_mut().enumerate() {
        s.pts.reverse();
        // Forward, stretch `j`'s flag is the joint after it; reversed, that joint follows
        // stretch `n - 2 - j`.
        s.at_device = (n >= 2 && i + 1 < n).then(|| flags.get(n - 2 - i).copied()).flatten().unwrap_or(false);
    }
    stretches
}

/// The last `len` feet of the stretches as one more stretch (`whip`), the rest kept.
fn cut_tail(stretches: Vec<Stretch>, upf: f64, len: f64, from_device: bool, whip: &str, raceway: &dyn Fn(Place) -> (String, Source)) -> Vec<Stretch> {
    let mut left = len;
    let mut tail: Vec<Vec<Vec3>> = Vec::new();
    let mut tail_place: Option<Place> = None;
    let mut kept: Vec<Stretch> = Vec::new();
    for s in stretches.into_iter().rev() {
        if left <= 1e-6 {
            kept.push(s);
            continue;
        }
        tail_place.get_or_insert(s.place);
        let l = path_ft(&s.pts, upf);
        if l <= left + 1e-6 {
            left -= l;
            tail.push(s.pts);
        } else {
            let (before, after) = cut_at(&s.pts, upf, l - left);
            left = 0.0;
            tail.push(after);
            kept.push(Stretch { pts: before, ..s });
        }
    }
    kept.reverse();
    let mut path: Vec<Vec3> = Vec::new();
    for q in tail.into_iter().rev().flatten() {
        if path.last().is_none_or(|l: &Vec3| super::dist(*l, q) > 1e-9) {
            path.push(q);
        }
    }
    if path.len() < 2 {
        return kept;
    }
    if let Some(last) = kept.last_mut() {
        last.at_device = from_device;
    }
    let place = tail_place.unwrap_or(Place::Indoors);
    let (name, source) = raceway(place);
    kept.push(Stretch { pts: path, name, source, place, whip: whip.to_string(), at_device: false });
    kept
}

/// The whips at a run's ends: `ends[e]` names the equipment end `e` is the connection of (empty:
/// none) and the arc length from that end (feet) to a device on the way (a disconnect) where the
/// whip starts. Each named end's last stretch becomes its whip: from the device when one stands
/// within the most a whip may be (`max_ft`), the whole run when it is no longer, else the rules'
/// `length_ft`. `raceway`: the whip's raceway by its place (LFMC outdoors, FMC indoors).
pub(crate) fn whips(
    mut stretches: Vec<Stretch>,
    ends: &[(String, Option<f64>); 2],
    upf: f64,
    length_ft: f64,
    max_ft: f64,
    raceway: &dyn Fn(Place) -> (String, Source),
) -> Vec<Stretch> {
    for end in [1usize, 0] {
        let Some((what, device_at)) = ends.get(end).filter(|e| !e.0.is_empty()) else { continue };
        let total: f64 = stretches.iter().map(|s| path_ft(&s.pts, upf)).sum();
        if !(total.is_finite() && total > 1e-3) {
            break;
        }
        let (len, from_device) = match device_at.filter(|s| *s > 1e-3 && *s <= max_ft && *s < total - 1e-3) {
            Some(s) => (s, true),
            None if total <= max_ft => (total, false),
            None => (length_ft.max(0.0).min(total), false),
        };
        if len <= 1e-3 {
            continue;
        }
        if end == 0 {
            stretches = reversed(stretches);
        }
        stretches = cut_tail(stretches, upf, len, from_device, what, raceway);
        if end == 0 {
            stretches = reversed(stretches);
        }
    }
    stretches
}

/// A run's pieces laid stretch by stretch (see [`by_place`], [`whips`]): each stretch's own
/// raceway pieces; where two meet, one combination coupling (the rules' `joint_item`) in place of
/// the two connectors, or both connectors kept where they meet at a device. Returns the pieces
/// and, per piece, the stretch it is of.
pub(crate) fn lay(stretches: &[Stretch], upf: f64, size_in: f64, large: bool, open: [bool; 2], rules: &AtomRules) -> (Pieces, Vec<usize>) {
    let mut out = Pieces::default();
    let mut of: Vec<usize> = Vec::new();
    let n = stretches.len();
    // Per stretch: its pieces' range and its two end connectors (indices in `out`).
    let mut ends: Vec<[Option<usize>; 2]> = Vec::new();
    for (k, s) in stretches.iter().enumerate() {
        let Some(rw) = rules.raceways.get(&s.name) else {
            ends.push([None, None]);
            continue;
        };
        let op = [k == 0 && open[0], k + 1 == n && open[1]];
        let p = raceway_pieces_ending(&s.pts, upf, size_in, &s.name, rw, large, op, rules);
        let base = out.atoms.len();
        for mut a in p.atoms {
            for c in &mut a.connects {
                *c += base;
            }
            out.atoms.push(a);
            of.push(k);
        }
        ends.push(p.ends.map(|e| e.map(|i| i + base)));
        out.length_ft += p.length_ft;
        out.bend_deg += p.bend_deg;
    }
    out.ends = [ends.first().and_then(|e| e[0]), ends.last().and_then(|e| e[1])];
    // The joints between stretches.
    let mut drop: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    for k in 0..n.saturating_sub(1) {
        let (Some(s0), Some(s1)) = (stretches.get(k), stretches.get(k + 1)) else { continue };
        let (Some(c0), Some(c1)) = (ends.get(k).and_then(|e| e[1]), ends.get(k + 1).and_then(|e| e[0])) else { continue };
        if s0.at_device {
            continue;
        }
        // The stick each connector is on, and the connectors' locknuts and bushings.
        let on = |c: usize| {
            out.atoms
                .get(c)
                .and_then(|a| a.connects.iter().copied().find(|j| out.atoms.get(*j).is_some_and(|x| x.kind != "locknut" && x.kind != "bushing")))
        };
        let (Some(p0), Some(p1)) = (on(c0), on(c1)) else { continue };
        for (j, x) in out.atoms.iter().enumerate() {
            if matches!(x.kind, "locknut" | "bushing") && (x.connects == [c0] || x.connects == [c1]) {
                drop.insert(j);
            }
        }
        drop.insert(c1);
        let item = if s0.name == s1.name {
            rules.raceways.get(&s0.name).map(|r| r.coupling.clone()).unwrap_or_default()
        } else {
            rules.place.joint_item.replace("{from}", &s0.name).replace("{to}", &s1.name)
        };
        if let Some(c) = out.atoms.get_mut(c0) {
            c.kind = "coupling";
            c.item = item;
            c.source = rules.place.joint_source.clone();
            c.extra.push(("joint", format!("{} to {}", s0.name, s1.name), rules.place.joint_source.clone()));
            c.connects = vec![p0, p1];
        }
        if let Some(a) = out.atoms.get_mut(p1) {
            for x in &mut a.connects {
                if *x == c1 {
                    *x = c0;
                }
            }
        }
    }
    if !drop.is_empty() {
        let keep: Vec<bool> = (0..out.atoms.len()).map(|i| !drop.contains(&i)).collect();
        let mut kept_of = Vec::with_capacity(of.len());
        for (i, k) in of.iter().enumerate() {
            if keep.get(i).copied().unwrap_or(false) {
                kept_of.push(*k);
            }
        }
        out.retain(|i, _| keep.get(i).copied().unwrap_or(false));
        of = kept_of;
    }
    (out, of)
}

impl WhipRules {
    /// Whether equipment described by `words` (its kind, tag, what it serves) takes no whip.
    pub(crate) fn none_for(&self, words: &str) -> bool {
        let up = words.to_ascii_uppercase();
        self.no_whip_words.iter().any(|w| has_word(&up, &w.to_ascii_uppercase()))
    }
}

/// The raceway the rules or the spec give for a place: the first of `named` the rules know, else
/// `fallback`; its source (the spec's citation, else the rules').
pub(crate) fn pick(named: &[String], cite: &str, fallback: &str, fallback_source: &str, rules: &AtomRules) -> Option<(String, Source)> {
    if let Some(k) = named.iter().find(|k| rules.raceways.contains_key(k.as_str())) {
        return Some((k.clone(), Source::from_doc(SourceKind::Print, cite)));
    }
    rules.raceways.contains_key(fallback).then(|| (fallback.to_string(), Source::from_doc(SourceKind::Rule, fallback_source)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::rules;
    use super::*;

    const UPF: f64 = 12.0;

    /// A made-up specification's raceway article, one paragraph a line.
    const SPEC: &str = "PART 3 - EXECUTION\n\
3.1 RACEWAY APPLICATION\n\
A. Outdoors: Apply raceway products as specified below unless otherwise indicated:\n\
1. Exposed Conduit: IMC.\n\
2. Underground Conduit: RNC, Type EPC-40-PVC.\n\
3. Connection to Vibrating Equipment (Including Transformers and Motor-Driven Equipment): Liquidtight flexible metal conduit.\n\
B. Indoors: Apply raceway products as specified below unless otherwise indicated:\n\
1. Exposed, Not Subject to Physical Damage: EMT.\n\
2. Exposed and Subject to Severe Physical Damage: GRC.\n\
3. Connection to Vibrating Equipment: FMC, except use LFMC in damp or wet locations.\n\
3.2 INSTALLATION OF RACEWAYS\n\
A. Connect motors and equipment with flexible conduit, 48 inches maximum length.\n";

    #[test]
    fn the_spec_table_gives_the_raceway_by_place_and_the_whips() {
        let p = spec_places(SPEC, "26 05 33", rules());
        assert_eq!(p.outdoor, ["IMC"], "{p:?}");
        assert!(p.outdoor_source.starts_with("spec 26 05 33 A.1") && p.outdoor_source.contains("Exposed Conduit"), "{}", p.outdoor_source);
        assert_eq!((p.whip_dry.as_slice(), p.whip_wet.as_slice()), (&["FMC".to_string()][..], &["LFMC".to_string()][..]), "{p:?}");
        assert!(p.whip_source.contains("B.3"), "{}", p.whip_source);
        assert_eq!(p.whip_max_ft, Some(4.0), "{p:?}");
        // A PDF's text: each marker on a line of its own, items broken over lines.
        let broken = SPEC.replace(". ", ".\n").replace("Equipment (Including", "Equipment\n(Including");
        let q = spec_places(&broken, "26 05 33", rules());
        assert_eq!((q.outdoor.clone(), q.whip_dry.clone(), q.whip_wet.clone()), (p.outdoor.clone(), p.whip_dry.clone(), p.whip_wet.clone()), "{q:?}");
        // A section with no such article says nothing.
        let none = spec_places("2.1 EMT\nA. Comply with UL 797.", "26 05 33", rules());
        assert_eq!(none, Places::default());
    }

    #[test]
    fn the_longer_raceway_name_wins() {
        let r = rules();
        assert_eq!(raceways_named("Liquidtight flexible metal conduit", r), ["LFMC"]);
        assert_eq!(raceways_named("GRC or IMC", r), ["RMC", "IMC"]);
        assert_eq!(raceways_named("FMC, except use LFMC", r), ["FMC", "LFMC"]);
        assert_eq!(r.raceway_named("3/4\" LIQUIDTIGHT FLEXIBLE METAL CONDUIT").map(|x| x.0), Some("LFMC"));
        assert_eq!(r.raceway_named("FLEXIBLE METAL CONDUIT").map(|x| x.0), Some("FMC"));
        assert_eq!(r.raceway_named("3/4\" EMT").map(|x| x.0), Some("EMT"));
    }

    fn stretch(pts: &[[f64; 3]], name: &str, place: Place) -> Stretch {
        Stretch {
            pts: pts.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect(),
            name: name.into(),
            source: Source::from_doc(SourceKind::Default, "test"),
            place,
            whip: String::new(),
            at_device: false,
        }
    }

    fn by(place: Place) -> (String, Source) {
        (if place == Place::Outdoors { "LFMC" } else { "FMC" }.to_string(), Source::from_doc(SourceKind::Rule, "whip"))
    }

    #[test]
    fn a_whip_is_the_last_few_feet_or_the_whole_short_run_or_from_the_disconnect() {
        // 20 ft, the equipment at its end: the last 3 ft.
        let run = vec![stretch(&[[0.0, 0.0, 0.0], [240.0, 0.0, 0.0]], "EMT", Place::Indoors)];
        let w = whips(run.clone(), &[(String::new(), None), ("FCU-1".into(), None)], UPF, 3.0, 6.0, &by);
        assert_eq!(w.len(), 2, "{w:?}");
        assert_eq!((w[1].name.as_str(), w[1].whip.as_str()), ("FMC", "FCU-1"));
        assert!((path_ft(&w[1].pts, UPF) - 3.0).abs() < 1e-6 && (path_ft(&w[0].pts, UPF) - 17.0).abs() < 1e-6);
        assert_eq!(w[1].pts.last().copied(), Some(Vec3::new(240.0, 0.0, 0.0)), "the whip ends at the equipment");
        // The equipment at its start: the first 3 ft, the stretches in order.
        let w = whips(run.clone(), &[("FCU-1".into(), None), (String::new(), None)], UPF, 3.0, 6.0, &by);
        assert_eq!((w[0].whip.as_str(), w[1].whip.as_str()), ("FCU-1", ""));
        assert_eq!(w[0].pts.first().copied(), Some(Vec3::new(0.0, 0.0, 0.0)));
        // 5 ft from a disconnect to the unit: whole.
        let short = vec![stretch(&[[0.0, 0.0, 0.0], [60.0, 0.0, 0.0]], "RMC", Place::Outdoors)];
        let w = whips(short, &[(String::new(), None), ("CU-1".into(), None)], UPF, 3.0, 6.0, &by);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].name, "LFMC");
        // A disconnect 4.5 ft from the unit on a long run: the whip from it, a device joint there.
        let w = whips(run, &[(String::new(), None), ("CU-1".into(), Some(4.5))], UPF, 3.0, 6.0, &by);
        assert!((path_ft(&w[1].pts, UPF) - 4.5).abs() < 1e-6, "{w:?}");
        assert!(w[0].at_device && !w[1].at_device, "{w:?}");
    }

    #[test]
    fn a_riser_through_the_roof_deck_changes_place_at_the_deck() {
        // Up from 9 ft to 14 ft and across the roof; outdoors above 12 ft.
        let path = [Vec3::new(0.0, 0.0, 108.0), Vec3::new(0.0, 0.0, 168.0), Vec3::new(120.0, 0.0, 168.0)];
        let parts = by_place(&path, &|p: Vec3| if p.z > 144.0 { Place::Outdoors } else { Place::Indoors });
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert_eq!(parts[0].1, Place::Indoors);
        assert_eq!(parts[1].1, Place::Outdoors);
        assert!((parts[0].0.last().unwrap().z - 144.0).abs() < 0.01, "{parts:?}");
        assert!((path_ft(&parts[0].0, UPF) + path_ft(&parts[1].0, UPF) - 15.0).abs() < 1e-6);
    }

    #[test]
    fn stretches_of_two_raceways_meet_in_one_combination_coupling() {
        let r = rules();
        let st = vec![
            stretch(&[[0.0, 0.0, 0.0], [120.0, 0.0, 0.0]], "EMT", Place::Indoors),
            stretch(&[[120.0, 0.0, 0.0], [240.0, 0.0, 0.0]], "RMC", Place::Outdoors),
        ];
        let (p, of) = lay(&st, UPF, 0.75, false, [false, false], r);
        assert_eq!(p.atoms.len(), of.len());
        let couplings: Vec<&super::super::Atom> = p.atoms.iter().filter(|a| a.item.contains("combination coupling")).collect();
        assert_eq!(couplings.len(), 1, "{:#?}", p.atoms);
        assert_eq!(couplings[0].item, "EMT to RMC combination coupling");
        assert_eq!(couplings[0].connects.len(), 2);
        // A connector at each end only, of its own raceway.
        let conns: Vec<&super::super::Atom> = p.atoms.iter().filter(|a| a.kind == "connector").collect();
        assert_eq!(conns.len(), 2, "{conns:#?}");
        assert!(p.ends.iter().all(Option::is_some));
        assert_eq!(p.atoms.get(p.ends[0].unwrap()).map(|a| a.ty.as_str()), Some("EMT"));
        assert_eq!(p.atoms.get(p.ends[1].unwrap()).map(|a| a.ty.as_str()), Some("RMC"));
        assert!((p.length_ft - 20.0).abs() < 1e-6);
        // Met at a device: each ends in its own connector there.
        let mut at = st.clone();
        at[0].at_device = true;
        let (p, _) = lay(&at, UPF, 0.75, false, [false, false], r);
        assert_eq!(p.atoms.iter().filter(|a| a.kind == "connector").count(), 4);
        assert!(!p.atoms.iter().any(|a| a.item.contains("combination")));
        // A 3 ft whip hangs free: no strap on it.
        let whip = vec![stretch(&[[0.0, 0.0, 0.0], [36.0, 0.0, 0.0]], "LFMC", Place::Outdoors)];
        let (p, _) = lay(&whip, UPF, 0.75, false, [false, false], r);
        assert!(!p.atoms.iter().any(|a| a.kind == "strap"), "{:#?}", p.atoms);
    }
}
