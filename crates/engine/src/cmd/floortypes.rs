//! Floor/ceiling and roof/ceiling assemblies from the type legend (Q6779).
//!
//! A type legend draws each assembly as a section: its tag (`F2`) and title (`TYPICAL SUITE
//! FLOOR ASSEMBLY`) under it, its layers called out beside it top to bottom (`1" GYPSUM
//! CONCRETE`, `FLOOR JOISTS`, `3 1/2" SOUND BATT`, `TWO LAYERS 5/8" TYPE X GYPSUM BOARD ON 1/2"
//! RESILIENT CHANNEL`) and a note with its rating. [`read_legend`] reads each one as a
//! [`FloorType`]: the callouts are the column of left-aligned lines over its title (up to the
//! title above it), run-on lines joined by the column's line pitch; each callout split at `ON` /
//! `OVER` into the layers it names.
//!
//! [`pick`] says which assembly is over a ceiling: one of the kind over its storey (a roof/ceiling
//! assembly over the top storey, a floor/ceiling one over the others) whose title names the
//! room's use (`UNIT` a guest room or dwelling unit, `CORRIDOR` a corridor), else one naming no
//! use, else the first the legend lists (inferred, the others named as the alternative); among
//! several, the one framed as the structure over it is (`TRUSSES`, `JOISTS`).
//!
//! The words and limits are rule data ([`RULE`] in `tradepractice.json`); nothing here is one
//! job's.

use cadaddy_doc::Drawing;
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{AssemblyLayer, BuildingSpec, FloorType, FloorTypeKind, LayerSide};
use serde::Deserialize;

/// The rule the legend is read and an assembly picked by.
pub(crate) const RULE: &str = "A-FLOOR-TYPES";
/// Most texts read, assemblies kept, lines per assembly and layers per callout.
const MAX_TEXTS: usize = 50_000;
const MAX_TYPES: usize = 64;
const MAX_LINES: usize = 80;
const MAX_LAYERS: usize = 24;
/// Longest callout kept as a layer's words.
const MAX_WORDS: usize = 120;

/// The rule's words and limits.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Words {
    pub assembly_words: Vec<String>,
    pub floor_words: Vec<String>,
    pub roof_words: Vec<String>,
    pub title_skip: Vec<String>,
    pub max_title_words: usize,
    /// How far (title heights) a title's tag may stand to its left, the callouts to its right.
    pub tag_reach: f64,
    pub callout_reach: f64,
    /// How far over its title (title heights) the topmost assembly's callouts may go.
    pub top_reach: f64,
    pub not_layer: Vec<String>,
    pub separators: Vec<String>,
    /// Words a callout's line ends with when the next line goes on with it (`… GYP. BD. ON`).
    pub connectors: Vec<String>,
    pub finish_words: Vec<String>,
    pub topping_words: Vec<String>,
    pub deck_words: Vec<String>,
    pub roofing_words: Vec<String>,
    pub framing_words: Vec<String>,
    pub truss_words: Vec<String>,
    pub fill_words: Vec<String>,
    pub fill_depth_words: Vec<String>,
    pub batt_words: Vec<String>,
    pub board_words: Vec<String>,
    pub type_x_words: Vec<String>,
    pub channel_words: Vec<String>,
    pub resilient_words: Vec<String>,
    pub channel_in: f64,
    pub furring_in: f64,
    pub rating_words: Vec<String>,
    /// Groups of words naming one use; the first is the dwelling units' (a guest room).
    pub use_groups: Vec<Vec<String>>,
}

pub(crate) fn words() -> Words {
    serde_json::from_value(super::provenance::rule_data(RULE)).unwrap_or_default()
}

/// The rule's words, read once.
static WORDS: std::sync::LazyLock<Words> = std::sync::LazyLock::new(words);

/// Upper case, single spaces.
fn norm(s: &str) -> String {
    s.to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has(u: &str, ws: &[String]) -> bool {
    ws.iter().any(|w| !w.is_empty() && u.contains(w.as_str()))
}

/// A word of `u` (split at anything but letters, digits and `-`) is one of `ws`.
fn has_word(u: &str, ws: &[String]) -> bool {
    u.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').any(|w| !w.is_empty() && ws.iter().any(|x| x == w))
}

/// A tag: one to three letters, an optional dash, one or two digits, an optional letter (`F2`,
/// `RC4`, `FC-1`, `F3A`).
fn is_tag(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.len() > 6 {
        return false;
    }
    let b = t.as_bytes();
    let letters = b.iter().take_while(|c| c.is_ascii_uppercase()).count();
    if !(1..=3).contains(&letters) {
        return false;
    }
    let rest = b.get(letters..).unwrap_or(&[]);
    let rest = rest.strip_prefix(b"-").unwrap_or(rest);
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    let tail = rest.get(digits..).unwrap_or(&[]);
    (1..=2).contains(&digits) && (tail.is_empty() || (tail.len() == 1 && tail.iter().all(u8::is_ascii_uppercase)))
}

/// A number token's inches: `5/8`, `5/8"`, `3-1/2"`, `0.75`, `16"` (not `(2)`, `2X`, `R-30`).
fn token_inches(tok: &str) -> Option<f64> {
    let t = tok.trim_end_matches([',', ';']).trim_end_matches(['"', '\u{2033}']);
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '/' || c == '-' || c == '.') {
        return None;
    }
    let frac = |f: &str| -> Option<f64> {
        let (a, b) = f.split_once('/')?;
        let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
        (b > 0.0).then(|| a / b)
    };
    let v = match t.split_once('-') {
        Some((w, f)) => w.parse::<f64>().ok()? + frac(f)?,
        None if t.contains('/') => frac(t)?,
        None => t.parse::<f64>().ok()?,
    };
    (v.is_finite() && v > 0.0 && v <= 48.0).then_some(v)
}

/// The thicknesses a part names, in order: `1 1/2"` read as one; a count (`(2)`, `2 LAYERS`)
/// and a spacing (`@ 16" O.C.`) are not thicknesses.
fn thicknesses(u: &str) -> Vec<f64> {
    let toks: Vec<&str> = u.split_whitespace().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(t) = toks.get(i) {
        let next = toks.get(i + 1).copied().unwrap_or("");
        let before = i.checked_sub(1).and_then(|j| toks.get(j)).copied().unwrap_or("");
        if before == "@" || next.starts_with("LAYER") || next.starts_with("O.C") {
            i += 1;
            continue;
        }
        if let Some(v) = token_inches(t) {
            // A whole number then a fraction: one value (`1 1/2"`).
            if !t.contains('/')
                && !t.contains('-')
                && next.contains('/')
                && !next.contains('-')
                && let Some(f) = token_inches(next).filter(|f| *f < 1.0)
            {
                out.push(v + f);
                i += 2;
                continue;
            }
            out.push(v);
        }
        i += 1;
    }
    out
}

/// A board count: `(2)`, `2 LAYERS`, `TWO LAYERS`, `DOUBLE`.
fn board_count(u: &str) -> usize {
    for (n, ws) in [(3, ["(3)", "3 LAYERS", "THREE LAYERS", "TRIPLE"]), (2, ["(2)", "2 LAYERS", "TWO LAYERS", "DOUBLE"])] {
        if ws.iter().any(|w| u.contains(w)) {
            return n;
        }
    }
    1
}

/// A spacing: the inches after `@`.
fn spacing(u: &str) -> Option<f64> {
    let at = u.find('@')?;
    u.get(at + 1..)?.split_whitespace().next().and_then(token_inches)
}

/// A layer as the legend writes it, in its own words (lower case, `RE: STRUCTURAL` dropped).
fn plain(text: &str, w: &Words) -> String {
    let mut s = norm(text);
    for n in &w.not_layer {
        if let Some(at) = s.find(n.as_str()) {
            s.truncate(at);
        }
    }
    s.trim().trim_end_matches([',', ';', '.']).trim().to_ascii_lowercase().chars().take(MAX_WORDS).collect()
}

fn layer(material: String, thickness_in: f64, category: &str) -> AssemblyLayer {
    AssemblyLayer { material, thickness_in, side: LayerSide::Core, category: category.into(), in_cavity: false, spacing_in: None }
}

/// The layers one part of a callout names (a part: the words between `ON` / `OVER`), top to
/// bottom; none when it names no layer.
fn part_layers(part: &str, w: &Words) -> Vec<AssemblyLayer> {
    let u = norm(part);
    if u.is_empty() || w.not_layer.iter().any(|n| u.starts_with(n.as_str())) {
        return Vec::new();
    }
    let th = thicknesses(&u);
    let first = th.first().copied();
    let words = plain(part, w);
    if has(&u, &w.finish_words) {
        return vec![layer(words, first.unwrap_or(0.0), "finish")];
    }
    if has(&u, &w.topping_words) {
        return vec![layer(words, first.unwrap_or(0.0), "topping")];
    }
    if has(&u, &w.roofing_words) {
        return vec![layer(words, first.unwrap_or(0.0), "roofing")];
    }
    if has(&u, &w.fill_words) {
        // A fill to the framing's depth takes no thickness of its own.
        let depth = if has(&u, &w.fill_depth_words) { 0.0 } else { first.unwrap_or(0.0) };
        let mut l = layer(words, depth, "fill");
        l.in_cavity = true;
        return vec![l];
    }
    if has(&u, &w.batt_words) {
        let mut l = layer(words, first.unwrap_or(0.0), "insulation");
        l.in_cavity = true;
        return vec![l];
    }
    if has(&u, &w.framing_words) {
        let mut l = layer(words, first.filter(|v| *v >= 3.0).unwrap_or(0.0), "framing");
        l.spacing_in = spacing(&u);
        return vec![l];
    }
    if has(&u, &w.deck_words) {
        return vec![layer(words, first.unwrap_or(0.0), "sheathing")];
    }
    let channel = has(&u, &w.channel_words);
    let resilient = has(&u, &w.resilient_words) || has_word(&u, &["RC".to_string()]);
    if has(&u, &w.board_words) {
        // The board's thickness: the first one written (the channel's comes after its words).
        let board_th = first.filter(|v| *v <= 2.0).unwrap_or(0.625);
        let kind = if has(&u, &w.type_x_words) { "Type X gypsum board" } else { "gypsum board" };
        let n = board_count(&u);
        let mut out: Vec<AssemblyLayer> = Vec::new();
        if channel || resilient {
            let ch = th.get(1).copied().filter(|v| *v <= 2.0).unwrap_or(if resilient { w.channel_in } else { w.furring_in });
            let what = if resilient { "resilient channel" } else { "furring channel" };
            let mut c = layer(format!("{} {what}", super::walltypes::frac(ch)), ch, "furring");
            c.spacing_in = spacing(&u);
            out.push(c);
        }
        out.extend((0..n).map(|_| layer(format!("{} {kind}", super::walltypes::frac(board_th)), board_th, "board")));
        return out;
    }
    if channel || resilient {
        let ch = first.filter(|v| *v <= 2.0).unwrap_or(if resilient { w.channel_in } else { w.furring_in });
        let what = if resilient { "resilient channel" } else { "furring channel" };
        let mut c = layer(format!("{} {what}", super::walltypes::frac(ch)), ch, "furring");
        c.spacing_in = spacing(&u);
        return vec![c];
    }
    Vec::new()
}

/// The layers a callout names, top to bottom: its parts (split at `ON` / `OVER`) each read; a
/// ceiling's layers hang on what is over them (`BOARD ON CHANNEL`: the channel is over the
/// board), a floor's stand on what is under them (`GYPSUM CONCRETE OVER PLYWOOD`).
pub(crate) fn callout_layers(text: &str, w: &Words) -> Vec<AssemblyLayer> {
    let u = format!(" {} ", norm(text));
    // A board callout reads as one part: its channel is read with it.
    if has(&u, &w.board_words) && !has(&u, &w.topping_words) {
        return part_layers(&u, w);
    }
    let mut parts = vec![u.clone()];
    for sep in &w.separators {
        parts = parts.iter().flat_map(|p| p.split(sep.as_str()).map(str::to_string).collect::<Vec<_>>()).collect();
    }
    let mut out: Vec<AssemblyLayer> = parts.iter().flat_map(|p| part_layers(p, w)).collect();
    if out.iter().all(|l| matches!(l.category.as_str(), "board" | "furring")) {
        out.reverse();
    }
    out.truncate(MAX_LAYERS);
    out
}

/// A line of the legend.
#[derive(Clone, Debug)]
struct Line {
    s: String,
    u: String,
    at: Vec2,
    h: f64,
}

/// What a legend sheet gave.
#[derive(Clone, Debug, Default)]
pub(crate) struct Read {
    pub types: Vec<FloorType>,
    pub report: Vec<String>,
}

/// An assembly's title: `[TYP.] [USE] FLOOR|ROOF [/CEILING] ASSEMBLY` (not a heading over
/// several: `ASSEMBLIES`), and its kind.
fn title_kind(u: &str, w: &Words) -> Option<FloorTypeKind> {
    let n = u.split_whitespace().count();
    if n == 0 || n > w.max_title_words.max(1) || !has_word(u, &w.assembly_words) {
        return None;
    }
    if has_word(u, &w.roof_words) {
        Some(FloorTypeKind::Roof)
    } else if has_word(u, &w.floor_words) {
        Some(FloorTypeKind::Floor)
    } else {
        None
    }
}

/// The words of a title naming what it is for (`UNIT`, `CORRIDOR`).
fn uses_of(title: &str, w: &Words) -> Vec<String> {
    title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3 && t.chars().all(|c| c.is_ascii_alphabetic()))
        .filter(|t| ![&w.assembly_words, &w.floor_words, &w.roof_words, &w.title_skip].iter().any(|ws| ws.iter().any(|x| x == t)))
        .map(str::to_string)
        .take(6)
        .collect()
}

/// The fire rating a note gives (`1 HR`, `2 HOUR`).
fn rating(u: &str, w: &Words) -> Option<String> {
    let toks: Vec<&str> = u.split_whitespace().collect();
    toks.windows(2).find_map(|p| {
        let [n, unit] = p else { return None };
        let n: u32 = n.parse().ok().filter(|v| (1..=4).contains(v))?;
        w.rating_words.iter().any(|r| unit.trim_end_matches(['.', ',']) == r.as_str()).then(|| format!("{n} HR"))
    })
}

/// The floor/ceiling and roof/ceiling assemblies of a legend (`region`: its part of the drawing;
/// `sheet`: its number, for the source).
pub(crate) fn read_legend(d: &Drawing, region: Option<[f64; 4]>, sheet: &str) -> Read {
    let w = &*WORDS;
    let inside = |p: Vec2| region.is_none_or(|[x0, y0, x1, y1]| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1));
    let lines: Vec<Line> = cadaddy_mepfix::sheet_facts::texts(d)
        .into_iter()
        .filter(|t| t.at.is_finite() && t.height.is_finite() && t.height > 0.0)
        .filter(|t| t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0 && inside(t.at))
        .take(MAX_TEXTS)
        .map(|t| Line { u: norm(&t.value), s: t.value.trim().to_string(), at: t.at, h: t.height })
        .collect();
    read_lines(&lines, sheet, w)
}

fn read_lines(lines: &[Line], sheet: &str, w: &Words) -> Read {
    let mut out = Read::default();
    // Titles with their tag beside them (on the title's line, to its left) or over them.
    let mut titles: Vec<(&Line, String, FloorTypeKind)> = Vec::new();
    for t in lines {
        let Some(kind) = title_kind(&t.u, w) else { continue };
        let reach = w.tag_reach.max(1.0) * t.h;
        let tag = lines
            .iter()
            .filter(|g| is_tag(&g.u))
            .filter(|g| {
                let beside = (g.at.y - t.at.y).abs() <= 0.6 * t.h && g.at.x < t.at.x && t.at.x - g.at.x <= reach;
                let over = g.at.y > t.at.y && g.at.y - t.at.y <= 3.0 * t.h && (g.at.x - t.at.x).abs() <= reach;
                beside || over
            })
            .min_by(|a, b| a.at.dist(t.at).total_cmp(&b.at.dist(t.at)));
        if let Some(g) = tag {
            titles.push((t, g.u.clone(), kind));
        }
    }
    // Top first, as the legend reads.
    titles.sort_by(|a, b| b.0.at.y.total_cmp(&a.0.at.y));
    for (t, tag, kind) in titles.iter().take(MAX_TYPES) {
        if out.types.iter().any(|x| x.name.eq_ignore_ascii_case(tag)) {
            continue;
        }
        let reach = w.callout_reach.max(1.0) * t.h;
        let same_column = |o: &Line| (o.at.x - t.at.x).abs() <= 3.0 * t.h;
        // Its band: up to the next title over it in its column.
        let top = titles
            .iter()
            .filter(|(o, _, _)| o.at.y > t.at.y + 0.5 * t.h && same_column(o))
            .map(|(o, _, _)| o.at.y)
            .fold(t.at.y + w.top_reach.max(1.0) * t.h, f64::min);
        let band: Vec<&Line> = lines
            .iter()
            .filter(|l| l.at.y > t.at.y + 0.3 * t.h && l.at.y < top - 0.3 * l.h && !std::ptr::eq(*l, *t))
            .filter(|l| l.at.x >= t.at.x - reach && l.at.x <= t.at.x + reach)
            .take(MAX_TEXTS)
            .collect();
        let fire_rating = band.iter().find_map(|l| rating(&l.u, w));
        // The callouts: the column of left-aligned lines right of the title that names the most
        // layers.
        let right: Vec<&Line> = band.iter().copied().filter(|l| l.at.x >= t.at.x - 0.5 * t.h && !is_tag(&l.u)).collect();
        let mut columns: Vec<(f64, Vec<&Line>)> = Vec::new();
        for l in &right {
            match columns.iter_mut().find(|(x, _)| (l.at.x - *x).abs() <= 0.8 * l.h) {
                Some((_, ls)) => ls.push(l),
                None => columns.push((l.at.x, vec![*l])),
            }
        }
        let score = |ls: &[&Line]| ls.iter().filter(|l| !callout_layers(&l.s, w).is_empty()).count();
        let Some((_, mut col)) =
            columns.into_iter().filter(|(_, ls)| score(ls) > 0).max_by(|a, b| score(&a.1).cmp(&score(&b.1)).then(b.0.total_cmp(&a.0)))
        else {
            out.report.push(format!("{tag}: no layers called out over its title"));
            continue;
        };
        col.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
        col.truncate(MAX_LINES);
        // Run-on lines: the column's line pitch apart; a wider gap, or a line that starts with
        // a count or thickness under a callout that already names a layer (and does not end
        // with `ON`, `OF`…), starts the next.
        let gaps: Vec<f64> = col.windows(2).filter_map(|p| Some(p.first()?.at.y - p.get(1)?.at.y)).collect();
        let pitch = gaps.iter().copied().filter(|g| *g > 0.3 * t.h.min(col.first().map_or(t.h, |l| l.h))).fold(f64::INFINITY, f64::min);
        let mut callouts: Vec<String> = Vec::new();
        let mut prev: Option<&Line> = None;
        for l in &col {
            let gap = prev.map_or(f64::INFINITY, |p| p.at.y - l.at.y);
            let starts_with_size = l.u.starts_with('(') || l.u.chars().next().is_some_and(|c| c.is_ascii_digit());
            let goes_on = prev.is_some_and(|p| {
                let last = p.u.split_whitespace().last().unwrap_or("");
                w.connectors.iter().any(|c| c == last) || p.u.ends_with(',')
            });
            let run_on = match callouts.last() {
                // Lines of one callout are at most 1.8 text heights apart (when every callout is
                // one line, the pitch is the callouts').
                Some(c) => gap <= (1.12 * pitch).min(1.8 * l.h) && (goes_on || !starts_with_size || callout_layers(c, w).is_empty()),
                None => false,
            };
            match callouts.last_mut() {
                Some(c) if run_on => {
                    c.push(' ');
                    c.push_str(&l.s);
                }
                _ => callouts.push(l.s.clone()),
            }
            prev = Some(l);
        }
        let mut layers: Vec<AssemblyLayer> = Vec::new();
        let mut unread = 0;
        for c in &callouts {
            let ls = callout_layers(c, w);
            if ls.is_empty() {
                unread += 1;
            }
            layers.extend(ls);
        }
        layers.truncate(MAX_LAYERS);
        let description = norm(&t.s);
        let ft =
            FloorType { name: tag.clone(), uses: uses_of(&description, w), description, kind: *kind, layers, fire_rating, source: sheet.to_string() };
        out.report.push(format!(
            "{}: {} ({} layers{}{})",
            ft.name,
            ft.description,
            ft.layers.len(),
            ft.fire_rating.as_deref().map(|r| format!(", {r}")).unwrap_or_default(),
            if unread > 0 { format!(", {unread} callouts naming no layer") } else { String::new() }
        ));
        out.types.push(ft);
    }
    out
}

/// The legend sheets' floor/ceiling and roof/ceiling assemblies into the spec (`legends`: each
/// sheet's region and number), replacing those of the same tag. What was read.
pub(crate) fn apply(d: &Drawing, sp: &mut BuildingSpec, legends: &[([f64; 4], String)]) -> Vec<String> {
    let mut report = Vec::new();
    let mut found: Vec<FloorType> = Vec::new();
    for (rect, sheet) in legends.iter().take(200) {
        let r = read_legend(d, Some(*rect), sheet);
        if !r.types.is_empty() || !r.report.is_empty() {
            report.push(format!("{sheet}: {}", r.report.join("; ")));
        }
        for t in r.types {
            if !found.iter().any(|x| x.name.eq_ignore_ascii_case(&t.name)) && found.len() < MAX_TYPES {
                found.push(t);
            }
        }
    }
    if !found.is_empty() {
        sp.floor_types.retain(|x| !found.iter().any(|t| t.name.eq_ignore_ascii_case(&x.name)));
        sp.floor_types.extend(found);
    }
    report
}

// ─── Which assembly is over a ceiling ────────────────────────────────────────

/// The assembly over a ceiling and why; `inferred` when no title names it for the room.
#[derive(Clone, Debug)]
pub(crate) struct Pick<'a> {
    pub t: &'a FloorType,
    pub why: String,
    pub inferred: bool,
}

/// Whether `level` is the top storey (a roof/ceiling assembly over it): no storey over it.
pub(crate) fn under_roof(sp: &BuildingSpec, level: &str) -> bool {
    let Some(lv) = sp.level(level) else { return false };
    let storey = |name: &str| !super::wallgen::roof_level(&sp.levels, name);
    !sp.levels.iter().any(|o| storey(&o.name) && o.elevation_ft.is_finite() && lv.elevation_ft.is_finite() && o.elevation_ft > lv.elevation_ft + 1e-6)
}

/// What frames the structure over `level` as its documents say (`joist`, `truss`): the next
/// storey's floor framing, or the roof's.
pub(crate) fn framing_over(sp: &BuildingSpec, level: &str) -> Option<String> {
    let lv = sp.level(level)?;
    if under_roof(sp, level) {
        return sp.exterior.framing.iter().map(|f| f.member.to_ascii_lowercase()).find(|m| !m.trim().is_empty());
    }
    let above = sp
        .levels
        .iter()
        .filter(|o| o.elevation_ft.is_finite() && lv.elevation_ft.is_finite() && o.elevation_ft > lv.elevation_ft + 1e-6)
        .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))?;
    sp.floor_framing_of(&above.name).map(|f| f.member.to_ascii_lowercase()).filter(|m| !m.trim().is_empty())
}

/// Whether a room (its name; `guest`: a guest room or dwelling unit) is one a use word names.
fn room_is(word: &str, name: &str, guest: bool, w: &Words) -> bool {
    let room = norm(name);
    let group: Vec<String> = w.use_groups.iter().find(|g| g.iter().any(|x| x == word)).cloned().unwrap_or_else(|| vec![word.to_string()]);
    let units = w.use_groups.first().is_some_and(|g| g.iter().any(|x| x == word));
    (units && guest) || has_word(&room, &group)
}

/// The assembly over a ceiling of `level` in a room (`room_name`, `guest`).
pub(crate) fn pick<'a>(sp: &'a BuildingSpec, level: &str, room_name: &str, guest: bool) -> Option<Pick<'a>> {
    if sp.floor_types.is_empty() {
        return None;
    }
    let w = &*WORDS;
    let kind = if under_roof(sp, level) { FloorTypeKind::Roof } else { FloorTypeKind::Floor };
    let of_kind: Vec<&FloorType> = sp.floor_types.iter().filter(|t| t.kind == kind).take(MAX_TYPES).collect();
    if of_kind.is_empty() {
        return None;
    }
    let kind_word = if kind == FloorTypeKind::Roof { "roof" } else { "floor" };
    // Among several: the one framed as the structure over it is.
    let framing = framing_over(sp, level);
    let framed = |ts: Vec<&'a FloorType>| -> Vec<&'a FloorType> {
        let Some(f) = framing.as_deref() else { return ts };
        let truss = has(&norm(f), &w.truss_words);
        let same: Vec<&FloorType> = ts
            .iter()
            .copied()
            .filter(|t| t.layers.iter().any(|l| l.category == "framing" && has(&norm(&l.material), &w.truss_words) == truss))
            .collect();
        if same.is_empty() { ts } else { same }
    };
    let named: Vec<&FloorType> = of_kind.iter().copied().filter(|t| t.uses.iter().any(|u| room_is(u, room_name, guest, w))).collect();
    if let Some(t) = framed(named).first().copied() {
        return Some(Pick {
            t,
            why: format!("{kind_word}/ceiling type {} ({}): its title names the room's use", t.name, t.description),
            inferred: false,
        });
    }
    let any: Vec<&FloorType> = of_kind.iter().copied().filter(|t| t.uses.is_empty()).collect();
    if let Some(t) = framed(any).first().copied() {
        let more = of_kind.iter().filter(|x| x.uses.is_empty()).count() > 1;
        return Some(Pick {
            t,
            why: format!(
                "{kind_word}/ceiling type {} ({}): the legend's {kind_word} assembly for any space{}",
                t.name,
                t.description,
                if more { ", framed as the structure over it is" } else { "" }
            ),
            inferred: false,
        });
    }
    // No title names the room: the first the legend lists, the others the alternative.
    let t = framed(of_kind.clone()).first().copied()?;
    let others: Vec<&str> = of_kind.iter().filter(|x| x.name != t.name).map(|x| x.name.as_str()).take(6).collect();
    Some(Pick {
        t,
        why: format!(
            "inferred: no {kind_word}/ceiling type is named for this room; the legend's first, {} ({}){}",
            t.name,
            t.description,
            if others.is_empty() { String::new() } else { format!("; alternative: {}", others.join(", ")) }
        ),
        inferred: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w() -> Words {
        words()
    }

    fn cats(ls: &[AssemblyLayer]) -> Vec<(&str, f64)> {
        ls.iter().map(|l| (l.category.as_str(), l.thickness_in)).collect()
    }

    #[test]
    fn the_rule_data_loads() {
        let w = w();
        assert!(!w.assembly_words.is_empty() && !w.board_words.is_empty() && !w.use_groups.is_empty(), "{w:?}");
        assert!(w.max_title_words > 0 && w.tag_reach > 0.0 && w.callout_reach > 0.0);
    }

    #[test]
    fn tags_and_titles() {
        let w = w();
        for t in ["K7", "M2", "FC-1", "F3A"] {
            assert!(is_tag(t), "{t}");
        }
        for t in ["ASSEMBLY", "1", "L", "LONG12", "R-300"] {
            assert!(!is_tag(t), "{t}");
        }
        assert_eq!(title_kind("TYPICAL SUITE FLOOR ASSEMBLY", &w), Some(FloorTypeKind::Floor));
        assert_eq!(title_kind("ROOF/CEILING ASSEMBLY", &w), Some(FloorTypeKind::Roof));
        assert_eq!(title_kind("FLOOR AND ROOF ASSEMBLIES", &w), None);
        assert_eq!(uses_of("TYPICAL SUITE FLOOR ASSEMBLY", &w), vec!["SUITE"]);
        assert_eq!(uses_of("TYP. HALL FLOOR/CEILING ASSEMBLY", &w), vec!["HALL"]);
        assert!(uses_of("ROOF ASSEMBLY", &w).is_empty());
        assert_eq!(rating("ONE ASSEMBLY 1 HR RATED", &w).as_deref(), Some("1 HR"));
        assert_eq!(rating("2 HOUR RATED", &w).as_deref(), Some("2 HR"));
    }

    #[test]
    fn callouts_read_as_their_layers() {
        let w = w();
        let l = callout_layers("TWO LAYERS 5/8\" TYPE X GYPSUM BOARD ON 1/2\" RESILIENT CHANNEL", &w);
        assert_eq!(cats(&l), vec![("furring", 0.5), ("board", 0.625), ("board", 0.625)]);
        assert!(l.iter().skip(1).all(|x| x.material.contains("Type X")), "{l:?}");
        // No inch marks on the board, the channel abbreviated.
        let l = callout_layers("(2) 5/8 TYPE 'X' GYP BD ON 1/2\" RES. CHANNEL @ 16\" O.C.", &w);
        assert_eq!(cats(&l), vec![("furring", 0.5), ("board", 0.625), ("board", 0.625)]);
        assert_eq!(l.first().and_then(|c| c.spacing_in), Some(16.0));
        let l = callout_layers("3-1/2\" MINERAL WOOL BATT", &w);
        assert_eq!(cats(&l), vec![("insulation", 3.5)]);
        assert!(l.iter().all(|x| x.in_cavity));
        let l = callout_layers("BLOWN LOOSE FILL, FULL DEPTH OF TRUSSES", &w);
        assert_eq!(cats(&l), vec![("fill", 0.0)]);
        assert!(l.iter().all(|x| x.in_cavity));
        assert_eq!(cats(&callout_layers("1\" GYPSUM CONCRETE OVER PLYWOOD DECK PER STRUCT.", &w)), vec![("topping", 1.0), ("sheathing", 0.0)]);
        assert_eq!(cats(&callout_layers("WOOD FLOOR JOISTS RE: STRUCTURAL", &w)), vec![("framing", 0.0)]);
        assert_eq!(cats(&callout_layers("11 7/8\" I-JOISTS @ 24\" O.C.", &w)), vec![("framing", 11.875)]);
        assert_eq!(cats(&callout_layers("VINYL PLANK W/ 1/8\" PAD", &w)), vec![("finish", 0.125)]);
        assert_eq!(cats(&callout_layers("SINGLE-PLY ROOF MEMBRANE ON COVER BOARD", &w)), vec![("roofing", 0.0), ("roofing", 0.0)]);
        assert!(callout_layers("RE: STRUCTURAL", &w).is_empty());
        assert!(callout_layers("T.O. DECK", &w).is_empty());
    }

    fn line(s: &str, x: f64, y: f64, h: f64) -> Line {
        Line { s: s.into(), u: norm(s), at: Vec2::new(x, y), h }
    }

    /// Two assemblies one over the other, callouts in a column right of the titles, a note
    /// with the rating left of the tags, a partition section's callouts further right.
    fn sample() -> Vec<Line> {
        let (th, ch) = (0.25, 0.125);
        let mut v = vec![
            line("C2", 0.0, 0.0, th),
            line("TYP. HALLWAY FLOOR ASSEMBLY", 0.7, 0.0, th),
            line("F1", 0.0, 6.0, th),
            line("TYP. SUITE FLOOR/CEILING ASSEMBLY", 0.7, 6.0, th),
            line("RATED 1 HR (NOTE)", -1.0, 9.0, 0.1),
            line("T.O. TOPPING", 7.0, 11.0, ch),
            // A partition's callouts, beside them.
            line("5/8\" GYP. BD. EACH SIDE", 22.0, 10.0, ch),
            line("METAL STUDS", 22.0, 9.8, ch),
        ];
        // The suite floor, top to bottom (run-on lines 0.2 apart, callouts 0.3 apart).
        let mut y = 11.0;
        for c in [
            vec!["CARPET AND PAD"],
            vec!["1 1/2\" GYPSUM CONCRETE OVER", "3/4\" SHEATHING"],
            vec!["WOOD FLOOR JOISTS", "RE: STRUCTURAL"],
            vec!["3 1/2\" SOUND", "ATTENUATION BATT"],
            vec!["(2) LAYERS 5/8\" TYPE X GYP.", "BD. ON 1/2\" RESILIENT", "CHANNELS"],
        ] {
            for s in c {
                v.push(line(s, 5.0, y, ch));
                y -= 0.2;
            }
            y -= 0.1;
        }
        // The hallway floor: its membrane under the joists.
        let mut y = 4.0;
        for c in [vec!["CARPET"], vec!["WOOD FLOOR JOISTS"], vec!["(2) 5/8\" TYPE X GYP. BD."]] {
            for s in c {
                v.push(line(s, 5.0, y, ch));
                y -= 0.2;
            }
            y -= 0.1;
        }
        v
    }

    #[test]
    fn a_legend_reads_each_assembly_with_its_layers_and_rating() {
        let r = read_lines(&sample(), "X-1", &w());
        let names: Vec<&str> = r.types.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["F1", "C2"], "{:?}", r.report);
        let f1 = r.types.iter().find(|t| t.name == "F1").unwrap();
        assert_eq!(f1.kind, FloorTypeKind::Floor);
        assert_eq!(f1.uses, vec!["SUITE"]);
        assert_eq!(f1.fire_rating.as_deref(), Some("1 HR"));
        assert_eq!(f1.source, "X-1");
        assert_eq!(
            cats(&f1.layers),
            vec![
                ("finish", 0.0),
                ("topping", 1.5),
                ("sheathing", 0.75),
                ("framing", 0.0),
                ("insulation", 3.5),
                ("furring", 0.5),
                ("board", 0.625),
                ("board", 0.625)
            ],
            "{:?}",
            f1.layers
        );
        let c2 = r.types.iter().find(|t| t.name == "C2").unwrap();
        assert_eq!(c2.uses, vec!["HALLWAY"]);
        assert_eq!(cats(&c2.layers), vec![("finish", 0.0), ("framing", 0.0), ("board", 0.625), ("board", 0.625)]);
        // Nothing of the partition beside them.
        assert!(r.types.iter().all(|t| t.layers.iter().all(|l| !l.material.contains("stud"))));
    }

    fn spec() -> BuildingSpec {
        let mut sp: BuildingSpec = serde_json::from_value(serde_json::json!({
            "version": 1,
            "levels": [
                {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
                {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9}
            ],
            "exterior": {"framing": [{"level": "R", "member": "truss", "spacing_in": 24, "depth_in": 30}]},
        }))
        .unwrap();
        let r = read_lines(&sample(), "X-1", &w());
        sp.floor_types = r.types;
        sp.floor_types.push(FloorType {
            name: "RF3".into(),
            description: "ROOF ASSEMBLY".into(),
            kind: FloorTypeKind::Roof,
            layers: vec![layer("2x10 rafters".into(), 0.0, "framing")],
            ..FloorType::default()
        });
        sp.floor_types.push(FloorType {
            name: "RF4".into(),
            description: "ROOF ASSEMBLY".into(),
            kind: FloorTypeKind::Roof,
            layers: vec![layer("wood roof trusses".into(), 0.0, "framing")],
            ..FloorType::default()
        });
        sp
    }

    #[test]
    fn each_ceiling_takes_the_assembly_its_room_and_storey_name() {
        let sp = spec();
        let p = pick(&sp, "1", "GUEST ROOM", true).unwrap();
        assert_eq!((p.t.name.as_str(), p.inferred), ("F1", false), "{}", p.why);
        let p = pick(&sp, "1", "HALLWAY", false).unwrap();
        assert_eq!((p.t.name.as_str(), p.inferred), ("C2", false), "{}", p.why);
        // A room no title names: the legend's first floor type, inferred, the other named.
        let p = pick(&sp, "1", "LOBBY", false).unwrap();
        assert!(p.inferred && p.why.contains("alternative"), "{}", p.why);
        // The top storey: the roof assembly framed as its roof is (trusses).
        let p = pick(&sp, "2", "GUEST ROOM", true).unwrap();
        assert_eq!(p.t.name, "RF4", "{}", p.why);
    }
}
