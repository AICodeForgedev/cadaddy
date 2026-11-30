//! Layer values the set's legends and typical details state (Q6780).
//!
//! A wall or floor type's layers name their products, and what they leave open the sheets that
//! aren't plans often state for a kind of layer or for a condition:
//! - an R-value legend (`WALLS: R-20 (BATT INSULATION)`, `ROOF/CEILING: R-38`): the cavity
//!   insulation of the exterior walls is that R-value where the wall type's own layer names none
//!   (not the rules' batt for the cavity's depth);
//! - a typical detail that changes a layer at a condition: the board behind a tub or shower
//!   enclosure (`5/8" TYPE X MOISTURE RESISTANT GYP. BD. BEHIND TUB/SHOWER ENCLOSURE`) is that
//!   board on the face a tub or shower stands against, wherever one does, whichever face that is
//!   (a mirrored unit's on its other face); mineral wool filling the web of the floor blocking
//!   over demising walls is laid in each such blocking panel;
//! - an assembly's rating (`FLOOR/CEILING ASSEMBLY: 1 HR`): a penetration firestop takes the
//!   rating of the floor or roof it passes through (the floor's own note first, then the sheets'
//!   assembly ratings, then the rated ceiling type that is its membrane).
//!
//! The order of authority: the type's own layer, then these, then the specification, then a
//! rule default marked as one. Every piece changed keeps what it would have been beside what it
//! is, and the sheet and words it was changed by. The words are rules data (`tradeatoms.json`
//! `layer_docs`); nothing here names a job.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::{Deserialize, Serialize};

/// Most texts of one sheet looked at, statements kept (hostile sheets).
const MAX_TEXTS: usize = 50_000;
const MAX_SAID: usize = 64;
/// Most characters of a product or quote kept.
const MAX_TEXT: usize = 160;
/// Most walls, fixtures and pieces looked at.
const MAX_WALLS: usize = 200_000;
const MAX_FIXTURES: usize = 100_000;

/// One thing a legend or detail states.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Said {
    /// What it is for: an R-value's or a rating's assembly (`walls`, `roof`, `floor`) or a
    /// detail's condition (`wet_fixture`, `joist_blocking`).
    pub scope: String,
    /// The value: `R-20`, `1 HR`, or the product as the detail names it.
    pub value: String,
    /// The product word it was known by (`MINERAL WOOL`), for a condition.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub product: String,
    /// The words narrowing where a condition applies (`DEMISING`); none: everywhere it occurs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<String>,
    /// The sheet.
    pub source: String,
    /// The words it was read from.
    pub quote: String,
}

impl Said {
    /// Its source as a property source: the legend or detail, with its words.
    fn prop_source(&self, legend: bool) -> Source {
        let doc = format!("{}: {}", self.source, self.quote);
        Source::from_doc(if legend { SourceKind::Legend } else { SourceKind::Print }, &doc)
    }
}

/// What the legends and details say of the layers (`trades.layer_docs`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct LayerDocs {
    #[serde(default)]
    pub r_values: Vec<Said>,
    #[serde(default)]
    pub conditions: Vec<Said>,
    #[serde(default)]
    pub ratings: Vec<Said>,
}

impl LayerDocs {
    /// What a spec keeps.
    pub fn of(sp: &BuildingSpec) -> LayerDocs {
        sp.trades.get("layer_docs").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.is_empty() {
            o.remove("layer_docs");
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert("layer_docs".into(), v);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.r_values.is_empty() && self.conditions.is_empty() && self.ratings.is_empty()
    }

    /// Add another sheet's (the first sheet's value for a scope stays first; a repeat is kept
    /// once).
    pub fn extend(&mut self, other: LayerDocs) {
        for (mine, theirs) in [(&mut self.r_values, other.r_values), (&mut self.conditions, other.conditions), (&mut self.ratings, other.ratings)] {
            for s in theirs {
                if mine.len() < MAX_SAID && !mine.iter().any(|m| m.scope == s.scope && m.value == s.value && m.at == s.at) {
                    mine.push(s);
                }
            }
        }
    }

    /// The first R-value the legends give for `scope`.
    pub fn r_value(&self, scope: &str) -> Option<&Said> {
        self.r_values.iter().find(|s| s.scope == scope)
    }

    /// The first rating the sheets give for `scope` (`floor`, `roof`).
    pub fn rating(&self, scope: &str) -> Option<&Said> {
        self.ratings.iter().find(|s| s.scope == scope)
    }

    /// The details of a condition.
    pub fn condition(&self, condition: &str) -> impl Iterator<Item = &Said> {
        self.conditions.iter().filter(move |s| s.scope == condition)
    }

    /// One line on what was read, for the job's progress.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for s in &self.r_values {
            parts.push(format!("{} {} ({})", s.scope, s.value, s.source));
        }
        for s in &self.conditions {
            parts.push(format!("{}: {} ({})", s.scope.replace('_', " "), s.value, s.source));
        }
        for s in &self.ratings {
            parts.push(format!("{} assembly {} ({})", s.scope, s.value, s.source));
        }
        if parts.is_empty() { "none".into() } else { parts.join("; ") }
    }
}

// ─── Reading ─────────────────────────────────────────────────────────────────

/// Upper case, runs of white space one space.
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

fn cut(s: &str) -> String {
    s.trim().chars().take(MAX_TEXT).collect()
}

/// The sheet's rows: texts on one baseline joined left to right, across a legend's columns
/// (a gap up to a dozen letters wide).
fn rows(texts: &[TextItem]) -> Vec<String> {
    let mut items: Vec<&TextItem> = texts
        .iter()
        .take(MAX_TEXTS)
        .filter(|t| t.at.is_finite() && t.height.is_finite() && t.height > 0.0 && t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0)
        .collect();
    items.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < items.len() {
        let Some(first) = items.get(i) else { break };
        let h = first.height;
        let mut j = i;
        while items.get(j).is_some_and(|t| (first.at.y - t.at.y).abs() <= 0.3 * h) {
            j += 1;
        }
        let mut row: Vec<&TextItem> = items.get(i..j).map(<[_]>::to_vec).unwrap_or_default();
        row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        let mut cur = String::new();
        let mut end = f64::NEG_INFINITY;
        for t in row {
            if !cur.is_empty() && t.at.x - end > 12.0 * h {
                out.push(squash(&cur));
                cur.clear();
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(t.value.trim());
            end = end.max(t.at.x + t.value.chars().count() as f64 * 0.75 * t.height);
        }
        if !cur.trim().is_empty() {
            out.push(squash(&cur));
        }
        i = j.max(i + 1);
    }
    out
}

/// A word without the marks around it.
fn bare(w: &str) -> &str {
    w.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '(' | ')' | '[' | ']' | '*' | '='))
}

/// The R-value a word is (`R-20`, `R20`, `R=19`, `R-13.5`): `R-20`.
fn r_word(w: &str) -> Option<String> {
    let w = bare(w);
    let rest = w.strip_prefix('R').or_else(|| w.strip_prefix('r'))?;
    let num = rest.trim_start_matches(['-', '=']);
    let v = num.trim_end_matches('.').parse::<f64>().ok().filter(|v| *v >= 1.0 && *v < 100.0)?;
    Some(format!("R-{}", num_text(v)))
}

/// A phrase as compared: upper case, no periods, runs of space one space, no marks at its ends.
fn phrase(s: &str) -> String {
    squash(&s.replace('.', "")).trim_matches(|c: char| matches!(c, ':' | '-' | '=' | ',' | ';' | ' ' | '(' | ')')).to_string()
}

/// An R-value legend's row: the assembly it names (one of the scopes' phrases, the whole of the
/// text before the value) and the value.
fn r_value_row(row: &str, scopes: &[(String, Vec<String>)]) -> Option<(String, String)> {
    let words: Vec<&str> = row.split_whitespace().collect();
    let i = words.iter().position(|w| r_word(w).is_some())?;
    let value = words.get(i).and_then(|w| r_word(w))?;
    let before = phrase(&words.get(..i)?.join(" "));
    if before.is_empty() {
        return None;
    }
    scopes.iter().find(|(_, ps)| ps.iter().any(|p| phrase(p) == before)).map(|(s, _)| (s.clone(), value))
}

/// The words a rating is read by.
pub(super) struct RatingWords {
    units: Vec<String>,
    numbers: Vec<String>,
}

impl RatingWords {
    pub(super) fn of(r: &Rules) -> RatingWords {
        RatingWords { units: r.words("layer_docs.rating_unit_words"), numbers: r.words("layer_docs.rating_number_words") }
    }
}

/// The words of a text as a rating is looked for in them: upper case, hyphens and brackets as
/// spaces (`1-HR`, `(1) HOUR`).
fn rating_tokens(text: &str) -> Vec<String> {
    text.to_ascii_uppercase().replace(['-', '(', ')', ',', ';', ':'], " ").split_whitespace().map(str::to_string).collect()
}

/// The fire rating in `tokens` (`1 HR`, `1HR`, `ONE HOUR`, `2 HOURS`) and the token it starts
/// at; a zero rating is none.
fn rating_at(tokens: &[String], rw: &RatingWords) -> Option<(String, usize)> {
    let unit = |w: &str| rw.units.iter().any(|u| u == w);
    let number =
        |w: &str| -> Option<u32> { w.parse::<u32>().ok().or_else(|| rw.numbers.iter().position(|n| n == w).and_then(|i| u32::try_from(i).ok())) };
    for (i, w) in tokens.iter().enumerate() {
        let n = if let Some(n) = number(w).filter(|_| tokens.get(i + 1).is_some_and(|x| unit(x))) {
            Some(n)
        } else {
            let digits: String = w.chars().take_while(char::is_ascii_digit).collect();
            let tail = w.get(digits.len()..).unwrap_or_default();
            (!digits.is_empty() && unit(tail)).then(|| digits.parse::<u32>().ok()).flatten()
        };
        if let Some(n) = n {
            return (1..=4).contains(&n).then(|| (format!("{n} HR"), i));
        }
    }
    None
}

/// The fire rating a text gives (`1 HR`), if any.
pub(super) fn rating_in(text: &str, rw: &RatingWords) -> Option<String> {
    rating_at(&rating_tokens(text), rw).map(|(v, _)| v)
}

/// A floor's or roof's assembly rating a row or note states: its assembly words with the rating
/// within a few words of them and no wall, door or shaft word between.
fn assembly_rating(text: &str, scopes: &[(&str, Vec<String>)], not: &[String], reach: usize, rw: &RatingWords) -> Option<(String, String)> {
    let tokens = rating_tokens(text);
    let (value, at) = rating_at(&tokens, rw)?;
    let joined = format!(" {} ", tokens.join(" "));
    for (scope, words) in scopes {
        for w in words {
            let wt = rating_tokens(w);
            let needle = format!(" {} ", wt.join(" "));
            let Some(byte) = joined.find(&needle) else { continue };
            let start = joined.get(..byte).map_or(0, |s| s.split_whitespace().count());
            let end = start + wt.len();
            let (lo, hi) = if at < start { (at + 1, start) } else { (end, at) };
            if hi.saturating_sub(lo) > reach {
                continue;
            }
            let between = tokens.get(lo..hi).unwrap_or(&[]);
            if between.iter().any(|t| not.iter().any(|n| n == t)) {
                continue;
            }
            return Some((scope.to_string(), value));
        }
    }
    None
}

/// What one sheet's legends and details say of the layers.
pub(crate) fn read(texts: &[TextItem], sheet: &str, r: &Rules) -> LayerDocs {
    let mut out = LayerDocs::default();
    let scopes: Vec<(String, Vec<String>)> = r
        .list("layer_docs.r_value_scopes")
        .iter()
        .filter_map(|s| {
            let scope = s.get("scope")?.as_str()?.to_string();
            let ps = s.get("phrases")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(64).collect();
            Some((scope, ps))
        })
        .take(16)
        .collect();
    let rw = RatingWords::of(r);
    let rating_scopes = [("floor", r.words("layer_docs.rating_floor_words")), ("roof", r.words("layer_docs.rating_roof_words"))];
    let not = r.words("layer_docs.rating_not_words");
    let reach = r.num("layer_docs.rating_reach_words", 5.0).clamp(0.0, 20.0) as usize;
    let said =
        |scope: &str, value: String, quote: &str| Said { scope: scope.to_string(), value, source: cut(sheet), quote: cut(quote), ..Said::default() };
    let rows = rows(texts);
    for row in &rows {
        if let Some((scope, value)) = r_value_row(row, &scopes) {
            out.extend(LayerDocs { r_values: vec![said(&scope, value, row)], ..LayerDocs::default() });
        }
        if let Some((scope, value)) = assembly_rating(row, &rating_scopes, &not, reach, &rw) {
            out.extend(LayerDocs { ratings: vec![said(&scope, value, row)], ..LayerDocs::default() });
        }
    }
    // The details' callouts: a note's lines joined.
    let blocks = super::super::doccheck::blocks(&texts.iter().take(MAX_TEXTS).cloned().collect::<Vec<_>>());
    for b in &blocks {
        for c in r.list("layer_docs.conditions").iter().take(16) {
            let words = |k: &str| -> Vec<String> {
                c.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(64).collect()
            };
            let Some(name) = c.get("condition").and_then(Value::as_str) else { continue };
            let text = &b.text;
            let Some((ci, cw)) = words("words").into_iter().filter_map(|w| text.find(w.as_str()).map(|i| (i, w))).min_by_key(|x| x.0) else {
                continue;
            };
            let Some((pi, pw)) = words("product_words").into_iter().filter_map(|w| text.find(w.as_str()).map(|i| (i, w))).min_by_key(|x| x.0) else {
                continue;
            };
            // The product: the callout's words on the product's side of the condition.
            let value = if pi < ci { text.get(..ci).unwrap_or_default() } else { text.get(ci + cw.len()..).unwrap_or_default() };
            let value = value.trim().trim_end_matches([',', ';', ':', '-', '@', ' ']).trim_end_matches(" AT").trim();
            let at: Vec<String> = words("wall_words").into_iter().filter(|w| text.contains(w.as_str())).collect();
            let s = Said { product: pw, at, ..said(name, cut(value), text) };
            out.extend(LayerDocs { conditions: vec![s], ..LayerDocs::default() });
        }
        if let Some((scope, value)) = assembly_rating(&b.text, &rating_scopes, &not, reach, &rw) {
            out.extend(LayerDocs { ratings: vec![said(&scope, value, &b.text)], ..LayerDocs::default() });
        }
    }
    out
}

// ─── Applying ────────────────────────────────────────────────────────────────

/// A plumbing fixture as the conditions look at it: its level, words and plan box.
struct Fixture {
    level: String,
    words: Vec<String>,
    lo: Vec2,
    hi: Vec2,
    handle: Handle,
}

/// The built plumbing fixtures.
fn fixtures(d: &Drawing) -> Vec<Fixture> {
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("device")) {
        if out.len() >= MAX_FIXTURES {
            break;
        }
        let ps = props::read(&e.common.xdata);
        let text = |k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
        let kind = text(key::KIND);
        if super::super::fixturebody::class_of_kind(&kind) != Some(super::super::fixturebody::Class::Plumbing) {
            continue;
        }
        let Some((lo, hi)) = super::super::fieldview::mesh_box(e) else { continue };
        let all = format!("{kind} {} {}", text("type"), text("body_basis")).to_ascii_uppercase();
        let words = all.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
        out.push(Fixture {
            level: super::super::bspec::made_level(e).unwrap_or_default(),
            words,
            lo: Vec2::new(lo[0], lo[1]),
            hi: Vec2::new(hi[0], hi[1]),
            handle: e.handle,
        });
    }
    out
}

/// The text a wall type is known by: its name, legend tag, description and notes.
fn type_text(wt: &cadaddy_walk3d::WallType) -> String {
    let mut t = wt.name.clone();
    if let Some(a) = &wt.assembly {
        t.push(' ');
        t.push_str(&a.tag);
        t.push(' ');
        t.push_str(&a.description);
        for n in a.notes.iter().take(16) {
            t.push(' ');
            t.push_str(n);
        }
    }
    t.to_ascii_uppercase()
}

fn extra_mut<'a>(p: &'a mut Piece, key: &str) -> Option<&'a mut (&'static str, String, Source)> {
    p.extra.iter_mut().find(|x| x.0 == key)
}

fn extra_of<'a>(p: &'a Piece, key: &str) -> Option<&'a str> {
    p.extra.iter().find(|x| x.0 == key).map(|x| x.1.as_str())
}

/// The piece's part across its wall: its blocks' offset from the centreline (side 1 positive)
/// and their span along it.
fn across(w: &walls::Wall, p: &Piece) -> Option<(f64, f64, f64)> {
    let mut off = 0.0;
    let (mut s0, mut s1) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut n = 0.0;
    for b in p.blocks.iter().take(64) {
        let mid = Vec2::new((b.a.x + b.b.x) / 2.0, (b.a.y + b.b.y) / 2.0);
        off += (mid - w.o).dot(w.n);
        n += 1.0;
        for q in [b.a, b.b] {
            let s = (q - w.o).dot(w.u);
            s0 = s0.min(s);
            s1 = s1.max(s);
        }
    }
    (n > 0.0 && s0.is_finite() && s1.is_finite()).then(|| (off / n, s0, s1))
}

/// Apply what the legends and details say to the laid-out pieces (after every layout).
pub(super) fn apply(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    let docs = &r.layer_docs;
    let floors_named = sp.floor_notes.iter().any(|n| rating_in(&n.text, &RatingWords::of(r)).is_some());
    let rated_types = sp.ceiling_types.iter().any(|t| t.fire_rating.is_some());
    if docs.is_empty() && !floors_named && !rated_types {
        return;
    }
    let walls: HashMap<Handle, walls::Wall> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| walls::read_wall(e))
        .take(MAX_WALLS)
        .map(|w| (w.handle, w))
        .collect();
    let type_of = |w: &walls::Wall| sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type));
    let mut checks = serde_json::Map::new();
    // ── Exterior walls' cavity insulation by the R-value legend ──
    if want("insulation")
        && let Some(legend) = docs.r_value("walls")
    {
        let src = legend.prop_source(true);
        let mut n = 0usize;
        for p in batch.pieces.iter_mut().filter(|p| p.trade == "insulation" && p.kind == "batt") {
            let Some(w) = p.host.and_then(|h| walls.get(&h)) else { continue };
            let Some(asm) = type_of(w).and_then(|t| t.assembly.as_ref()) else { continue };
            // The type's own layer naming an R-value is the more specific document.
            if !asm.external || asm.layers.iter().any(|l| l.in_cavity && walls::named_r_value(&l.material).is_some()) {
                continue;
            }
            if p.ty == legend.value {
                continue;
            }
            let was = std::mem::replace(&mut p.ty, legend.value.clone());
            let default_src = r.source("insulation.r_by_cavity_in");
            p.item = match p.item.strip_suffix(&format!(", {was}")) {
                Some(m) if !was.is_empty() => format!("{m}, {}", legend.value),
                _ => format!("{}, {}", p.item, legend.value),
            };
            match extra_mut(p, "r_value") {
                Some(x) => {
                    x.1 = legend.value.clone();
                    x.2 = src.clone();
                }
                None => p.extra.push(("r_value", legend.value.clone(), src.clone())),
            }
            // Its type is the legend's (the type property says where it came from).
            p.extra.push(("type", legend.value.clone(), src.clone()));
            if !was.is_empty() {
                p.extra.push(("r_value_default", was, default_src));
            }
            n += 1;
        }
        if n > 0 {
            batch.notes.push(format!(
                "{n} exterior wall batts {} by the R-value legend ({}: {}), not the rules' batt for the cavity",
                legend.value, legend.source, legend.quote
            ));
        }
        checks.insert("exteriorBattsByLegend".into(), json!(n));
    }
    // ── The board on the face a tub or shower stands against ──
    let wet_rules = r.list("layer_docs.conditions");
    let rule_of = |name: &str| wet_rules.iter().find(|c| c.get("condition").and_then(Value::as_str) == Some(name)).cloned().unwrap_or(Value::Null);
    if want("drywall")
        && let Some(detail) = docs.condition("wet_fixture").next()
    {
        let rule = rule_of("wet_fixture");
        let fixture_words: Vec<String> = rule
            .get("fixture_words")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_ascii_uppercase)
            .collect();
        let reach = rule.get("reach_in").and_then(Value::as_f64).unwrap_or(6.0).clamp(0.0, 48.0) * ctx.upf / 12.0;
        let wet: Vec<Fixture> = fixtures(d).into_iter().filter(|f| f.words.iter().any(|w| fixture_words.contains(w))).collect();
        // Each wall's faces a wet fixture stands against: (side sign, span along it, fixture).
        let mut against: HashMap<Handle, Vec<(f64, f64, f64, Handle)>> = HashMap::new();
        for w in walls.values() {
            for f in wet.iter().filter(|f| f.level.eq_ignore_ascii_case(&w.level)) {
                let corners = [f.lo, Vec2::new(f.hi.x, f.lo.y), f.hi, Vec2::new(f.lo.x, f.hi.y)];
                let ss: Vec<f64> = corners.iter().map(|c| (*c - w.o).dot(w.u)).collect();
                let ns: Vec<f64> = corners.iter().map(|c| (*c - w.o).dot(w.n)).collect();
                let (s0, s1) = (ss.iter().copied().fold(f64::INFINITY, f64::min), ss.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                let (n0, n1) = (ns.iter().copied().fold(f64::INFINITY, f64::min), ns.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                if s1 <= w.s0 || s0 >= w.s1 || s1 - s0 <= 1e-6 {
                    continue;
                }
                let half = w.t / 2.0;
                let sign = if n0 >= half - reach && n0 <= half + reach {
                    1.0
                } else if n1 <= -half + reach && n1 >= -half - reach {
                    -1.0
                } else {
                    continue;
                };
                against.entry(w.handle).or_default().push((sign, s0.max(w.s0), s1.min(w.s1), f.handle));
            }
        }
        let ty = walls::board_type(r, &detail.value);
        let src = detail.prop_source(false);
        let (mut sheets, mut faces) = (0usize, BTreeSet::new());
        for p in batch.pieces.iter_mut().filter(|p| p.trade == "drywall" && p.kind == "sheet" && extra_of(p, "layer") == Some("1")) {
            let Some(w) = p.host.and_then(|h| walls.get(&h)) else { continue };
            let Some(list) = against.get(&w.handle) else { continue };
            let Some((off, a, b)) = across(w, p) else { continue };
            let Some(&(sign, _, _, fh)) = list.iter().find(|(sign, s0, s1, _)| off * sign > 0.0 && a < *s1 - 1e-6 && b > *s0 + 1e-6) else {
                continue;
            };
            if p.ty == ty {
                continue;
            }
            let size = p.item.rsplit_once(", ").map(|(_, s)| s.to_string()).unwrap_or_default();
            let was_item = p.item.clone();
            let was_ty = std::mem::replace(&mut p.ty, ty.clone());
            p.item = if size.is_empty() { detail.value.clone() } else { format!("{}, {size}", detail.value) };
            let type_src = p.source.clone();
            p.extra.push(("type_board", format!("{was_ty}: {was_item}"), type_src));
            p.extra.push(("board_by", format!("behind a tub or shower: {}", detail.value), src.clone()));
            p.extra.push(("type", ty.clone(), src.clone()));
            if !p.touches.contains(&fh) {
                p.touches.push(fh);
            }
            sheets += 1;
            faces.insert((w.handle, sign > 0.0));
        }
        if sheets > 0 {
            batch.notes.push(format!(
                "{sheets} face sheets on {} wall faces behind tubs and showers are {} by the typical detail ({}: {}), on the face the fixture stands against",
                faces.len(),
                detail.value,
                detail.source,
                detail.quote
            ));
        }
        checks.insert("wetFixtureFaces".into(), json!(faces.len()));
        checks.insert("wetFixtureSheets".into(), json!(sheets));
        checks.insert("wetFixtures".into(), json!(wet.len()));
    }
    // ── Mineral wool in the web of the floor blocking over demising walls ──
    if want("insulation")
        && let Some(detail) = docs.condition("joist_blocking").next()
    {
        let made = blocking_fill(detail, sp, r, ctx, &walls, batch);
        checks.insert("blockingFill".into(), json!(made));
    }
    // ── Floor and roof firestops rated as the assembly they pass ──
    if want("firestopping") {
        let (rated, left) = floor_firestops(sp, r, batch);
        checks.insert("floorFirestopsRated".into(), json!(rated));
        checks.insert("floorFirestopsNotRated".into(), json!(left));
    }
    if !checks.is_empty() {
        batch.checks.insert("layerDocs".into(), Value::Object(checks));
    }
}

/// Whether wall `w` is one the condition's wall words name: its type's text says one, else
/// (its type says none and the words are demising words) a rated wall with a different unit on
/// each face.
fn wall_named(w: &walls::Wall, at: &[String], sp: &BuildingSpec, ctx: &Ctx, any_type_names: bool) -> bool {
    if at.is_empty() {
        return true;
    }
    let Some(wt) = sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type)) else { return false };
    let text = type_text(wt);
    if at.iter().any(|a| text.contains(a.as_str())) {
        return true;
    }
    if any_type_names {
        return false;
    }
    let rated = wt.assembly.as_ref().and_then(|a| a.fire_rating.as_deref()).is_some_and(|f| f.chars().any(|c| ('1'..='9').contains(&c)));
    if !rated {
        return false;
    }
    let probe = |sign: f64| {
        let mid = (w.s0 + w.s1) / 2.0;
        ctx.room_at(&w.level, w.at(mid, sign * (w.t / 2.0 + 1.5 * ctx.upf)))
    };
    match (probe(1.0), probe(-1.0)) {
        (Some(a), Some(b)) => a.guest && b.guest && a.handle != b.handle,
        _ => false,
    }
}

/// The mineral wool the blocking detail lays in each floor blocking panel over the walls it
/// names; how many.
fn blocking_fill(detail: &Said, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, walls: &HashMap<Handle, walls::Wall>, batch: &mut Batch) -> usize {
    let k = ctx.upf / 12.0;
    let any_type_names = !detail.at.is_empty() && sp.wall_types.iter().any(|t| detail.at.iter().any(|a| type_text(t).contains(a.as_str())));
    let named: Vec<&walls::Wall> = walls.values().filter(|w| wall_named(w, &detail.at, sp, ctx, any_type_names)).collect();
    let src = detail.prop_source(false);
    let product = {
        let p = detail.product.to_ascii_lowercase();
        if p.is_empty() { "mineral wool".to_string() } else { p }
    };
    let blocking: Vec<usize> = batch
        .pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| p.trade == "framing" && p.kind == "blocking" && p.host.is_some_and(|h| !walls.contains_key(&h)))
        .map(|(i, _)| i)
        .collect();
    let mut made = 0usize;
    let mut over_none = 0usize;
    for bi in blocking {
        let Some(p) = batch.pieces.get(bi) else { continue };
        let Some(b) = p.blocks.first().copied() else { continue };
        let len = b.a.dist(b.b);
        if len <= 1e-6 {
            continue;
        }
        let dir = (b.b - b.a) / len;
        let mid = Vec2::new((b.a.x + b.b.x) / 2.0, (b.a.y + b.b.y) / 2.0);
        let over = named.iter().find(|w| {
            let s = (mid - w.o).dot(w.u);
            w.u.dot(dir).abs() > 0.9
                && ((mid - w.o).dot(w.n)).abs() <= w.t / 2.0 + b.t / 2.0 + 1.0 * k
                && s >= w.s0 - 1e-6
                && s <= w.s1 + 1e-6
                && w.zt >= b.z0 - 24.0 * k
                && w.zt <= b.z0 + 2.0 * k
        });
        let Some(w) = over else {
            over_none += 1;
            continue;
        };
        let depth = b.z1 - b.z0;
        let mut f = Piece::new("insulation", "batt", format!("{product} fill, web of the floor blocking"), &p.level, src.clone());
        f.host = p.host;
        f.ty = detail.product.clone();
        f.size = inches_text(depth / k);
        f.area_sf = len * depth / (ctx.upf * ctx.upf);
        f.length_ft = len / ctx.upf;
        f = f.computed("at", format!("the web of the floor blocking over wall {} ({})", w.wall_type, detail.at.join(", ").to_ascii_lowercase()));
        f.touches = vec![w.handle];
        f.blocks.push(Block::new(b.a, b.b, (b.t * 0.9).max(0.25 * k), b.z0, b.z1));
        let fi = batch.push(f);
        batch.link(fi, bi);
        made += 1;
    }
    if made > 0 {
        batch.notes.push(format!(
            "{made} floor blocking panels over {} walls filled with {product} by the typical detail ({}: {})",
            if detail.at.is_empty() { "all".to_string() } else { detail.at.join("/").to_ascii_lowercase() },
            detail.source,
            detail.quote
        ));
    } else if over_none > 0 || r.layer_docs.condition("joist_blocking").next().is_some() {
        batch.missing.insert(
            "blocking fill".into(),
            format!(
                "the typical detail ({}) fills the floor blocking over {} walls with {product}, but no floor blocking panel was laid over such a wall",
                detail.source,
                if detail.at.is_empty() { "the".to_string() } else { detail.at.join("/").to_ascii_lowercase() }
            ),
        );
    }
    made
}

/// The rating of the floor of `level` (or the roof), with where it was read: the floor's own
/// note, else the sheets' assembly rating, else the rated ceiling type that is its membrane.
fn floor_rating(sp: &BuildingSpec, r: &Rules, level: &str) -> Option<(String, Source)> {
    let rw = RatingWords::of(r);
    let roof = super::super::wallgen::roof_level(&sp.levels, level);
    if !roof {
        for n in sp.floor_notes.iter().filter(|n| n.level.eq_ignore_ascii_case(level)).take(64) {
            if let Some(v) = rating_in(&n.text, &rw) {
                let doc = format!("{}: {}", if n.source.is_empty() { "the floor's note" } else { n.source.as_str() }, cut(&n.text));
                return Some((v, Source::from_doc(SourceKind::Note, &doc)));
            }
        }
    }
    if let Some(s) = r.layer_docs.rating(if roof { "roof" } else { "floor" }) {
        return Some((s.value.clone(), s.prop_source(true)));
    }
    // The ceiling under it: the storey below's.
    let lv = sp.level(level)?;
    let below = sp
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite() && lv.elevation_ft.is_finite() && l.elevation_ft < lv.elevation_ft - 1e-6)
        .max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))?;
    let (t, why) = super::rooms::rated_membrane(sp, r, &below.name, None)?;
    let v = super::rooms::rating_of(t).map(|x| rating_in(x, &rw).unwrap_or_else(|| x.to_string()))?;
    Some((v, Source::from_doc(SourceKind::Legend, &format!("ceiling type {} under it: {}", t.name, why.chars().take(MAX_TEXT).collect::<String>()))))
}

/// The floor firestops whose floor's rating the documents give, rated as it; how many rated and
/// how many left unrated.
fn floor_firestops(sp: &BuildingSpec, r: &Rules, batch: &mut Batch) -> (usize, usize) {
    let mut by_level: BTreeMap<String, Option<(String, Source)>> = BTreeMap::new();
    let (mut rated, mut left) = (0usize, 0usize);
    for p in batch.pieces.iter_mut().filter(|p| p.trade == "firestopping" && p.kind == "firestop" && p.ty == super::openings::FLOOR_NOT_READ) {
        let got = by_level.entry(p.level.to_ascii_uppercase()).or_insert_with(|| floor_rating(sp, r, &p.level)).clone();
        let Some((v, src)) = got else {
            left += 1;
            continue;
        };
        let roof = super::super::wallgen::roof_level(&sp.levels, &p.level);
        let what = if roof { "roof" } else { "floor" };
        p.item = p.item.replacen(", floor,", &format!(", {v} {what},"), 1);
        p.ty = v.clone();
        p.extra.push(("assembly", format!("{what} of {}", p.level), src.clone()));
        p.extra.push(("type", v.clone(), src.clone()));
        p.extra.push(("fire_rating", v, src));
        rated += 1;
    }
    if rated > 0 {
        let levels: Vec<String> = by_level.iter().filter_map(|(l, v)| v.as_ref().map(|(r, _)| format!("{l} {r}"))).take(12).collect();
        batch.notes.push(format!("{rated} floor and roof firestops rated as the assembly they pass ({})", levels.join(", ")));
    }
    (rated, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(value: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: value.into(), at: Vec2::new(x, y), height: 2.0, rotation: 0.0 }
    }

    #[test]
    fn an_r_value_legend_names_its_assemblies() {
        let r = Rules::default();
        let texts = vec![
            t("R-VALUE LEGEND", 0.0, 100.0),
            t("WALLS:", 0.0, 90.0),
            t("R-20 (BATT INSULATION)", 30.0, 90.0),
            t("ROOF/CEILING: R-38", 0.0, 80.0),
            t("2X12 FLOOR JOISTS WITH R-19 INSULATION", 0.0, 60.0),
            t("SEE WALL TYPES FOR R-13 SOUND BATTS", 200.0, 60.0),
        ];
        let docs = read(&texts, "X-501", &r);
        assert_eq!(docs.r_value("walls").map(|s| s.value.as_str()), Some("R-20"), "{docs:?}");
        assert_eq!(docs.r_value("roof").map(|s| s.value.as_str()), Some("R-38"));
        // A sentence that only mentions an R-value is no legend row.
        assert!(docs.r_value("floor").is_none(), "{docs:?}");
        assert_eq!(docs.r_values.len(), 2);
        assert_eq!(docs.r_value("walls").map(|s| s.source.as_str()), Some("X-501"));
        // Other forms of the row.
        let scopes = vec![("walls".to_string(), vec!["EXTERIOR WALLS".to_string()])];
        assert_eq!(r_value_row("EXTERIOR WALLS - R21", &scopes), Some(("walls".into(), "R-21".into())));
        assert_eq!(r_value_row("EXT. WALLS R-21", &scopes), None);
        assert_eq!(r_value_row("R-21", &scopes), None);
    }

    #[test]
    fn ratings_are_read_in_their_forms() {
        let r = Rules::default();
        let rw = RatingWords::of(&r);
        assert_eq!(rating_in("1 HR", &rw).as_deref(), Some("1 HR"));
        assert_eq!(rating_in("1-HR RATED", &rw).as_deref(), Some("1 HR"));
        assert_eq!(rating_in("2HR", &rw).as_deref(), Some("2 HR"));
        assert_eq!(rating_in("ONE HOUR FLOOR", &rw).as_deref(), Some("1 HR"));
        assert_eq!(rating_in("(2) HOUR", &rw).as_deref(), Some("2 HR"));
        assert_eq!(rating_in("0 HR", &rw), None);
        assert_eq!(rating_in("NON-RATED", &rw), None);
        assert_eq!(rating_in("5/8\" TYPE X", &rw), None);
        let texts = vec![t("FLOOR/CEILING ASSEMBLY: 1 HR (UL L-XXX)", 0.0, 100.0), t("1 HR WALL TO UNDERSIDE OF FLOOR/CEILING", 0.0, 50.0)];
        let docs = read(&texts, "X-001", &r);
        assert_eq!(docs.ratings.len(), 1, "{docs:?}");
        assert_eq!(docs.rating("floor").map(|s| s.value.as_str()), Some("1 HR"));
        assert!(docs.rating("roof").is_none());
    }

    #[test]
    fn a_detail_callout_names_the_board_at_its_condition() {
        let r = Rules::default();
        let texts = vec![
            t("5/8\" TYPE X MOISTURE RESISTANT GYP. BD.", 0.0, 100.0),
            t("BEHIND TUB/SHOWER ENCLOSURE", 0.0, 96.0),
            t("CERAMIC TILE", 200.0, 100.0),
            t("MINERAL WOOL INSULATION TO FILL WEB", 0.0, 50.0),
            t("OF I-JOIST BLOCKING OVER DEMISING WALL", 0.0, 46.0),
        ];
        let docs = read(&texts, "X-601", &r);
        let wet: Vec<&Said> = docs.condition("wet_fixture").collect();
        assert_eq!(wet.len(), 1, "{docs:?}");
        assert_eq!(wet[0].value, "5/8\" TYPE X MOISTURE RESISTANT GYP. BD.");
        assert_eq!(walls::board_type(&r, &wet[0].value), "Moisture resistant");
        let blk: Vec<&Said> = docs.condition("joist_blocking").collect();
        assert_eq!(blk.len(), 1, "{docs:?}");
        assert_eq!(blk[0].product, "MINERAL WOOL");
        assert_eq!(blk[0].at, vec!["DEMISING".to_string()]);
        // Kept in the spec and read back.
        let mut sp = BuildingSpec::default();
        docs.store(&mut sp);
        assert_eq!(LayerDocs::of(&sp), docs);
        LayerDocs::default().store(&mut sp);
        assert!(sp.trades.get("layer_docs").is_none());
    }

    fn wall(h: u64, ty: &str, x: f64, zt: f64) -> walls::Wall {
        walls::Wall {
            handle: Handle(h),
            level: "1".into(),
            wall_type: ty.into(),
            o: Vec2::new(x, 0.0),
            u: Vec2::new(0.0, 1.0),
            n: Vec2::new(-1.0, 0.0),
            s0: 0.0,
            s1: 240.0,
            t: 4.875,
            zf: 0.0,
            zt,
            holes: Vec::new(),
        }
    }

    fn wall_type(name: &str, description: &str, rating: Option<&str>) -> cadaddy_walk3d::WallType {
        cadaddy_walk3d::WallType {
            name: name.into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(cadaddy_walk3d::Assembly {
                tag: name.into(),
                description: description.into(),
                fire_rating: rating.map(str::to_string),
                ..Default::default()
            }),
        }
    }

    fn ctx(rooms: Vec<RoomEl>) -> Ctx {
        Ctx {
            upf: 12.0,
            rooms,
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        }
    }

    fn room(h: u64, x0: f64, x1: f64) -> RoomEl {
        RoomEl {
            level: "1".into(),
            name: "GUEST ROOM".into(),
            number: format!("{h}"),
            finish: String::new(),
            outline: vec![Vec2::new(x0, 0.0), Vec2::new(x1, 0.0), Vec2::new(x1, 240.0), Vec2::new(x0, 240.0)],
            z: 0.0,
            handle: Handle(h),
            guest: true,
            bare_walls: false,
        }
    }

    /// Floor blocking panels (one bay each) along a line at `x`, under the floor at 120".
    fn blocking(batch: &mut Batch, x: f64, n: usize) {
        for i in 0..n {
            let y = 16.0 * i as f64;
            let mut p = Piece::new("framing", "blocking", "11 7/8\" I-joist blocking", "2", Source::computed());
            p.host = Some(Handle(0x900));
            p.blocks.push(Block::new(Vec2::new(x, y), Vec2::new(x, y + 16.0), 2.5, 108.125, 120.0));
            batch.push(p);
        }
    }

    fn detail(at: &[&str]) -> Said {
        Said {
            scope: "joist_blocking".into(),
            value: "MINERAL WOOL INSULATION TO FILL WEB OF I-JOIST".into(),
            product: "MINERAL WOOL".into(),
            at: at.iter().map(|a| a.to_string()).collect(),
            source: "X-601".into(),
            quote: "MINERAL WOOL ... BLOCKING OVER DEMISING WALL".into(),
        }
    }

    #[test]
    fn the_blocking_detail_fills_the_panels_over_the_walls_it_names() {
        let r = Rules::default();
        // A demising type by its words at x=100, a plain partition at x=200, a rated wall of no
        // demising words between two guest rooms at x=300.
        let mut sp = BuildingSpec {
            wall_types: vec![
                wall_type("D1", "DEMISING WALL", Some("1 HR")),
                wall_type("P1", "PARTITION", None),
                wall_type("R1", "RATED", Some("1 HR")),
            ],
            ..Default::default()
        };
        let walls: HashMap<Handle, walls::Wall> =
            [wall(1, "D1", 100.0, 108.0), wall(2, "P1", 200.0, 108.0), wall(3, "R1", 300.0, 108.0)].into_iter().map(|w| (w.handle, w)).collect();
        let mut batch = Batch::default();
        for x in [100.0, 200.0, 300.0] {
            blocking(&mut batch, x, 3);
        }
        let c = ctx(vec![room(11, 200.0, 300.0), room(12, 300.0, 400.0)]);
        let made = blocking_fill(&detail(&["DEMISING"]), &sp, &r, &c, &walls, &mut batch);
        // The type naming the words is the demising wall: only its panels are filled.
        assert_eq!(made, 3);
        let fill: Vec<&Piece> = batch.pieces.iter().filter(|p| p.trade == "insulation").collect();
        assert!(fill.iter().all(|p| p.kind == "batt" && p.ty == "MINERAL WOOL" && p.blocks[0].a.x == 100.0), "{fill:?}");
        assert!(fill.iter().all(|p| p.source.doc.as_deref().is_some_and(|d| d.contains("X-601")) && p.links.len() == 1));
        // No type names demising: the rated wall between two units is.
        sp.wall_types[0] = wall_type("D1", "CORRIDOR", Some("1 HR"));
        let mut batch2 = Batch::default();
        for x in [100.0, 200.0, 300.0] {
            blocking(&mut batch2, x, 3);
        }
        assert_eq!(blocking_fill(&detail(&["DEMISING"]), &sp, &r, &c, &walls, &mut batch2), 3);
        assert!(batch2.pieces.iter().filter(|p| p.trade == "insulation").all(|p| p.blocks[0].a.x == 300.0));
        // A detail naming no walls fills every floor blocking panel over a wall.
        let mut batch3 = Batch::default();
        for x in [100.0, 200.0, 300.0, 500.0] {
            blocking(&mut batch3, x, 2);
        }
        assert_eq!(blocking_fill(&detail(&[]), &sp, &r, &c, &walls, &mut batch3), 6);
        // A wall stopped well under the floor carries no blocking.
        let low: HashMap<Handle, walls::Wall> = [wall(1, "D1", 100.0, 60.0)].into_iter().map(|w| (w.handle, w)).collect();
        let mut batch4 = Batch::default();
        blocking(&mut batch4, 100.0, 2);
        assert_eq!(blocking_fill(&detail(&[]), &sp, &r, &c, &low, &mut batch4), 0);
        assert!(batch4.missing.contains_key("blocking fill"));
    }

    fn level(name: &str, el: f64) -> cadaddy_walk3d::Level {
        cadaddy_walk3d::Level {
            name: name.into(),
            elevation_ft: el,
            height_ft: 10.0,
            ceiling_ft: 9.0,
            region: None,
            base: None,
            attr: None,
            sheet: None,
        }
    }

    fn floor_stop(batch: &mut Batch, level: &str) {
        let mut p = Piece::new("firestopping", "firestop", "firestop system, floor, 4 pipe", level, Source::computed());
        p.ty = super::super::openings::FLOOR_NOT_READ.into();
        batch.push(p);
    }

    #[test]
    fn a_floor_firestop_takes_its_floors_rating_note_then_legend_then_ceiling_type() {
        let mut r = Rules::default();
        let mut sp = BuildingSpec { levels: vec![level("Level 1", 0.0), level("Level 2", 10.0), level("Level 3", 20.0)], ..Default::default() };
        // Nothing rates them: left as not read.
        let mut b = Batch::default();
        floor_stop(&mut b, "Level 2");
        assert_eq!(floor_firestops(&sp, &r, &mut b), (0, 1));
        // The rated ceiling type that is the floor/ceiling assembly's membrane.
        sp.ceiling_types.push(cadaddy_walk3d::CeilingType {
            name: "C1".into(),
            description: "FLOOR/CEILING MEMBRANE".into(),
            kind: cadaddy_walk3d::CeilingKind::Gypsum,
            layers: vec![cadaddy_walk3d::AssemblyLayer {
                material: "5/8\" Type C gypsum board".into(),
                thickness_in: 0.625,
                category: "board".into(),
                ..Default::default()
            }],
            grid_in: None,
            fire_rating: Some("2-HOUR".into()),
            height_ft: None,
        });
        let mut b = Batch::default();
        floor_stop(&mut b, "Level 2");
        assert_eq!(floor_firestops(&sp, &r, &mut b), (1, 0));
        assert_eq!(b.pieces[0].ty, "2 HR");
        assert!(b.pieces[0].item.contains("2 HR floor"), "{}", b.pieces[0].item);
        // The sheets' floor/ceiling rating comes before it.
        r.layer_docs.ratings.push(Said { scope: "floor".into(), value: "1 HR".into(), source: "X-001".into(), ..Said::default() });
        let mut b = Batch::default();
        floor_stop(&mut b, "Level 2");
        floor_firestops(&sp, &r, &mut b);
        assert_eq!(b.pieces[0].ty, "1 HR");
        // The floor's own note before both.
        sp.floor_notes.push(cadaddy_walk3d::FloorNote {
            level: "Level 3".into(),
            text: "TWO HOUR FLOOR/CEILING ASSEMBLY".into(),
            source: "X-203".into(),
        });
        let mut b = Batch::default();
        floor_stop(&mut b, "Level 2");
        floor_stop(&mut b, "Level 3");
        assert_eq!(floor_firestops(&sp, &r, &mut b), (2, 0));
        assert_eq!(b.pieces[0].ty, "1 HR");
        assert_eq!(b.pieces[1].ty, "2 HR");
        assert!(b.pieces[1].extra.iter().any(|x| x.0 == "fire_rating" && x.2.doc.as_deref().is_some_and(|d| d.contains("X-203"))));
    }
}
