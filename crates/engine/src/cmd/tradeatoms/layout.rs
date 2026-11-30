//! A floor framed as its framing layout draws it (Q6688).
//!
//! An engineered-lumber layout (the supplier's shop drawing) or a framing plan draws every member
//! of a floor: each joist, beam, rim board, blocking panel and column a filled bar or square at
//! its place, length and turn, in a colour per product, and labels them (`JA1- 13 @ 24"`, `BM3`,
//! `RB1`, `PC1`) against its material table (label, description, width, depth, quantity, plies,
//! pieces, length; one table per kind under its heading: `I-Joists`, `LVL Beams`,
//! `Blocking`, `Rim Board`, `Columns`). This reads a page of one:
//! - the material table's rows, each with its kind (its heading's words, `wordrules.json`
//!   `framing.layout_member_kinds`; its columns by `framing.layout_table_columns`);
//! - each filled rectangle, its colour and centreline; a colour takes the labels printed nearest
//!   its bars, and each bar the label of those whose row fits it (a blocking row a short bar,
//!   a column row a square, the row's width times its plies the bar's width), else the nearest;
//! - the page's scale (its scale note, else the drawn widths against the table's) and the floors
//!   its heading names (`2ND FLOOR FRAMING`).
//!
//! The build ([`place`]) lays the page onto its floor by the floor's outline and the walls under
//! it (the layout's joists end on the bearing walls the plans draw): of the four turns, the one
//! whose extents match the floor's, slid onto the wall lines its joist ends vote for, kept when
//! enough of its joist ends land on a wall under it or the floor's edge. The extents and votes
//! are only a first guess (Q6740): each way, the layout is then laid on by the structure it bears
//! on, its rim and beam lines over the walls under it and its members' ends and columns on them,
//! at the slide most of them land at; the fit's residual is said, and a layout whose bearing
//! structure stays more than [`MAX_RESIDUAL_IN`] off the walls is refused. Nothing here names a
//! job.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::sheet_facts::{self, TextItem};

/// Most members, table rows and labels a page gives; most layouts a spec keeps.
const MAX_MEMBERS: usize = 20_000;
const MAX_ROWS: usize = 400;
const MAX_LABELS: usize = 5_000;
pub(crate) const MAX_LAYOUTS: usize = 64;
/// Most layout pages read from one document.
pub(crate) const MAX_PAGES: usize = 40;
/// Most entities of a page looked at.
const MAX_ENTITIES: usize = 400_000;
/// A layout page has at least this many labelled members.
const MIN_MEMBERS: usize = 4;
/// A label belongs to the bar nearest it within this many of its text heights.
const LABEL_REACH_H: f64 = 8.0;
/// The longest a blocking panel is (feet): it fills one joist bay.
const BLOCK_MAX_FT: f64 = 3.5;
/// How far the layout's extents may differ from the floor's (a share of the floor's) and still
/// be laid on it; how far (feet) the walls may slide it; how near (feet, past the wall's half
/// thickness or the member's half width) a joist end lands on its bearing.
const SIZE_TOL: f64 = 0.25;
const SLIDE_FT: f64 = 6.0;
const LAND_FT: f64 = 0.75;
/// The share of its joist ends that must land on a wall, beam or rim for a layout to be kept.
const MIN_LANDED: f64 = 0.5;
/// Registering a layout by the structure it bears on (Q6740): how far (inches) past a wall's
/// width a rim or beam line, member end or column still lands on it; the most (inches) the
/// layout's bearing structure may stay off the walls at its best fit (its weighted median gap
/// over the pieces with a wall within [`SLIDE_FT`]); the least weight (feet of line, one an end)
/// that fixes a way; the most pieces of structure weighed.
const BEAR_TOL_IN: f64 = 1.0;
pub(crate) const MAX_RESIDUAL_IN: f64 = 2.0;
const BEAR_LEAST: f64 = 2.0;
const MAX_BEARING: usize = 3000;
/// Most times a colour's label is dropped for drawing far more pieces than the table lists.
const MAX_DROPS: usize = 64;
/// The usual drawing scales (sheet inches a foot) a scale from widths snaps to.
const SCALES: [f64; 12] = [1.0 / 32.0, 1.0 / 16.0, 3.0 / 32.0, 0.125, 0.1875, 0.25, 0.375, 0.5, 0.75, 1.0, 1.5, 3.0];

/// A row of a layout's material table.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Row {
    pub label: String,
    /// `joist`, `blocking`, `rim`, `beam`, `column`, or `hardware` (hangers: not members).
    pub kind: String,
    /// The table's heading (`I-Joists`).
    pub section: String,
    pub description: String,
    pub width_in: f64,
    pub depth_in: f64,
    pub plies: f64,
    /// The pieces it lists (the plies' pieces when given).
    pub pcs: Option<f64>,
    /// The stock length (feet).
    pub length_ft: Option<f64>,
    /// A member the layout draws but leaves to others (`(2) 2X12 BY OTHERS`, Q6742): its label
    /// is the note printed by it, no row of the material table.
    pub by_others: bool,
}

/// A member the page draws: its label, centreline and width (sheet units).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Member {
    pub label: String,
    pub a: Vec2,
    pub b: Vec2,
    pub w: f64,
}

/// One layout page as read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    /// The document and page (`submittal <file> p.3`).
    pub source: String,
    /// The levels its heading names (the set's level codes); empty: none named.
    pub levels: Vec<String>,
    /// Sheet units a foot, and where that came from.
    pub per_ft: f64,
    pub scale_from: String,
    pub rows: Vec<Row>,
    pub members: Vec<Member>,
    /// Filled bars no label reached (walls drawn under the framing, a legend's swatches).
    pub unlabelled: usize,
}

impl Row {
    fn to_json(&self) -> Value {
        json!({"label": self.label, key::KIND: self.kind, "section": self.section, "description": self.description,
            "width_in": self.width_in, "depth_in": self.depth_in, "plies": self.plies, "pcs": self.pcs, "length_ft": self.length_ft,
            "by_others": self.by_others})
    }
    fn from_json(v: &Value) -> Option<Row> {
        let t = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().chars().take(120).collect::<String>();
        let n = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x >= 0.0 && *x < 1e6);
        let label = t("label");
        (!label.is_empty()).then(|| Row {
            label,
            kind: t(key::KIND),
            section: t("section"),
            description: t("description"),
            width_in: n("width_in").unwrap_or(0.0),
            depth_in: n("depth_in").unwrap_or(0.0),
            plies: n("plies").unwrap_or(1.0).max(1.0),
            pcs: n("pcs"),
            length_ft: n("length_ft"),
            by_others: v.get("by_others").and_then(Value::as_bool).unwrap_or(false),
        })
    }
    /// The member's drawn width as the table gives it (inches): its width times its plies.
    fn drawn_in(&self) -> f64 {
        self.width_in * self.plies.max(1.0)
    }
}

impl Layout {
    pub(crate) fn to_json(&self) -> Value {
        let r = |v: f64| (v * 10_000.0).round() / 10_000.0;
        json!({
            "source": self.source, "levels": self.levels, "per_ft": self.per_ft, "scale_from": self.scale_from,
            "rows": self.rows.iter().map(Row::to_json).collect::<Vec<_>>(),
            "members": self.members.iter().map(|m| json!([m.label, r(m.a.x), r(m.a.y), r(m.b.x), r(m.b.y), r(m.w)])).collect::<Vec<_>>(),
            "unlabelled": self.unlabelled,
        })
    }
    pub(crate) fn from_json(v: &Value) -> Option<Layout> {
        let per_ft = v.get("per_ft").and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 1e-6 && *x < 1e6)?;
        let rows: Vec<Row> = v.get("rows").and_then(Value::as_array)?.iter().take(MAX_ROWS).filter_map(Row::from_json).collect();
        let members: Vec<Member> = v
            .get("members")
            .and_then(Value::as_array)?
            .iter()
            .take(MAX_MEMBERS)
            .filter_map(|m| {
                let a = m.as_array()?;
                let n = |i: usize| a.get(i).and_then(Value::as_f64).filter(|x| x.is_finite());
                let label = a.first().and_then(Value::as_str)?.chars().take(40).collect::<String>();
                let w = n(5).filter(|w| *w > 0.0)?;
                Some(Member { label, a: Vec2::new(n(1)?, n(2)?), b: Vec2::new(n(3)?, n(4)?), w })
            })
            .collect();
        Some(Layout {
            source: v.get("source").and_then(Value::as_str).unwrap_or_default().chars().take(240).collect(),
            levels: v
                .get("levels")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).take(16).collect())
                .unwrap_or_default(),
            per_ft,
            scale_from: v.get("scale_from").and_then(Value::as_str).unwrap_or_default().chars().take(160).collect(),
            rows,
            members,
            unlabelled: v.get("unlabelled").and_then(Value::as_u64).map_or(0, |n| usize::try_from(n).unwrap_or(0)),
        })
    }
    /// Whether it is for `level` (its heading names it).
    pub(crate) fn for_level(&self, level: &str) -> bool {
        self.levels.iter().any(|c| docs::same_level(c, level))
    }
}

/// The layouts a spec keeps.
pub(crate) fn layouts_of(sp: &BuildingSpec) -> Vec<Layout> {
    sp.trades.get("layouts").and_then(Value::as_array).map(|a| a.iter().take(MAX_LAYOUTS).filter_map(Layout::from_json).collect()).unwrap_or_default()
}

/// The layout a level is framed by: the one whose heading names it, else the only one naming no
/// level when none names any.
pub(crate) fn layout_for<'a>(all: &'a [Layout], level: &str) -> Option<&'a Layout> {
    all.iter().find(|l| l.for_level(level)).or_else(|| {
        let none: Vec<&Layout> = all.iter().filter(|l| l.levels.is_empty()).collect();
        (none.len() == 1 && all.iter().all(|l| l.levels.is_empty())).then(|| none.first().copied()).flatten()
    })
}

// ─── Reading a page ─────────────────────────────────────────────────────────

/// Feet as a layout table writes a length: `16-0-0` (feet, inches, sixteenths), `16'-0"`, `16`.
fn length_ft(s: &str) -> Option<f64> {
    let t = s.trim();
    let parts: Vec<&str> = t.split('-').collect();
    if parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        let n = |i: usize| parts.get(i).and_then(|p| p.parse::<f64>().ok()).unwrap_or(0.0);
        return Some(n(0) + n(1) / 12.0 + n(2) / 16.0 / 12.0).filter(|v| *v > 0.0 && *v < 1000.0);
    }
    if t.contains('\'') || t.contains('"') {
        return docs::feet_inches(t).filter(|v| *v > 0.0 && *v < 1000.0);
    }
    t.parse::<f64>().ok().filter(|v| *v > 0.0 && *v < 1000.0)
}

fn number(s: &str) -> Option<f64> {
    let t = s.trim().trim_end_matches('"');
    t.parse::<f64>().ok().or_else(|| docs::whole_and_fraction(t)).filter(|v| v.is_finite() && *v >= 0.0 && *v < 1e6)
}

/// The kind a table heading's (or a row's description's) words make.
fn kind_of(text: &str) -> Option<&'static str> {
    let u = text.to_ascii_uppercase();
    cadaddy_mepfix::wordrules::pairs("framing.layout_member_kinds").iter().find(|(w, _)| u.contains(w)).map(|(_, k)| *k)
}

/// The table column a header word names (`label`, `description`, `width`, `depth`, `qty`, `plies`,
/// `pcs`, `length`).
fn column_of(text: &str) -> Option<&'static str> {
    let u = text.trim().trim_end_matches(['.', ':']).to_ascii_uppercase();
    cadaddy_mepfix::wordrules::groups("framing.layout_table_columns").iter().find(|(_, ws)| ws.iter().any(|w| u == *w)).map(|(c, _)| *c)
}

/// Sawn lumber a label names (`2X12`, `(2) 2X10`, `2X`): the size as printed, its dressed width
/// and depth (inches; no depth when it gives only the thickness, `2X`) and the plies.
pub(crate) fn sawn(text: &str) -> Option<(String, f64, Option<f64>, f64)> {
    let u = text.to_ascii_uppercase();
    let toks: Vec<&str> = u.split_whitespace().take(40).collect();
    for (i, tok) in toks.iter().enumerate() {
        let w = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let Some((a, b)) = w.split_once('X') else { continue };
        let Ok(thick) = a.parse::<u32>() else { continue };
        if !(1..=8).contains(&thick) || !b.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let size = if b.is_empty() {
            super::super::elementadd::lumber_sizes(thick).first().map(|s| (s[0], None))
        } else {
            super::super::elementadd::lumber_size(&format!("{thick}x{b}")).map(|s| (s[0], Some(s[1])))
        };
        let Some((width, depth)) = size else { continue };
        // `(2) 2X10`: the plies printed before it.
        let plies = i
            .checked_sub(1)
            .and_then(|k| toks.get(k))
            .and_then(|t| t.strip_prefix('(')?.strip_suffix(')')?.parse::<f64>().ok())
            .filter(|n| (1.0..=6.0).contains(n));
        return Some((w.to_string(), width, depth, plies.unwrap_or(1.0)));
    }
    None
}

/// The row a label for members left to others makes (`(2) 2X12 BY OTHERS`, Q6742): its words
/// (`framing.by_others_words`) and the sawn lumber it names; its kind from its words, else a beam
/// (the ledgers and headers a supplier's layout leaves to the framer). None for any other text, a
/// hardware note (`HANGERS BY OTHERS`) or a sentence.
fn by_others_row(text: &str) -> Option<Row> {
    let u = text.trim().to_ascii_uppercase().replace(['”', '″'], "\"");
    if u.split_whitespace().count() > 8 {
        return None;
    }
    let padded = format!(" {} ", u.split(|c: char| !c.is_ascii_alphanumeric() && c != '.').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    if !cadaddy_mepfix::wordrules::words("framing.by_others_words").iter().any(|w| padded.contains(&format!(" {w} "))) {
        return None;
    }
    let kind = kind_of(&u).unwrap_or("beam");
    if kind == "hardware" {
        return None;
    }
    let (size, width, depth, plies) = sawn(&u)?;
    let label: String = u.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    Some(Row {
        label,
        kind: kind.to_string(),
        section: "by others".into(),
        description: format!("{size} by others"),
        width_in: width,
        depth_in: depth.unwrap_or(0.0),
        plies,
        pcs: None,
        length_ft: None,
        by_others: true,
    })
}

fn horizontal(t: &TextItem) -> bool {
    let r = t.rotation.rem_euclid(std::f64::consts::TAU);
    !(0.05..=std::f64::consts::TAU - 0.05).contains(&r)
}

/// The middle of a text's lettering (its run turned by its rotation).
fn text_mid(t: &TextItem) -> Vec2 {
    let n = t.value.chars().count() as f64;
    let half = Vec2::new(0.3 * t.height * n, 0.5 * t.height);
    t.at + half.rotate(t.rotation)
}

/// The material table's rows, and which texts are the table's (not plan labels).
fn table_rows(texts: &[TextItem]) -> (Vec<Row>, Vec<bool>) {
    let mut used = vec![false; texts.len()];
    // Lines of horizontal text, top down.
    let mut idx: Vec<usize> = (0..texts.len()).filter(|i| texts.get(*i).is_some_and(horizontal)).collect();
    idx.sort_by(|a, b| {
        let (ta, tb) = (texts.get(*a), texts.get(*b));
        tb.map_or(0.0, |t| t.at.y).total_cmp(&ta.map_or(0.0, |t| t.at.y)).then(ta.map_or(0.0, |t| t.at.x).total_cmp(&tb.map_or(0.0, |t| t.at.x)))
    });
    let mut lines: Vec<(f64, f64, Vec<usize>)> = Vec::new();
    for i in idx {
        let Some(t) = texts.get(i) else { continue };
        match lines.last_mut() {
            // Lettering of one row can sit a little off one baseline (descenders, a reader's
            // glyph boxes): within 0.6 of a text height is one line.
            Some((y, h, v)) if (t.at.y - *y).abs() <= 0.6 * h.max(t.height) => v.push(i),
            _ => lines.push((t.at.y, t.height, vec![i])),
        }
    }
    for l in &mut lines {
        l.2.sort_by(|a, b| texts.get(*a).map_or(0.0, |t| t.at.x).total_cmp(&texts.get(*b).map_or(0.0, |t| t.at.x)));
    }
    let header = |l: &(f64, f64, Vec<usize>)| -> Option<Vec<(&'static str, f64)>> {
        let cols: Vec<(&'static str, f64)> =
            l.2.iter().filter_map(|i| texts.get(*i)).filter_map(|t| column_of(&t.value).map(|c| (c, t.at.x))).collect();
        let has = |c: &str| cols.iter().any(|x| x.0 == c);
        (cols.len() >= 3 && has("label") && (has("depth") || has("width"))).then_some(cols)
    };
    let mut rows = Vec::new();
    let mut k = 0usize;
    while k < lines.len() && rows.len() < MAX_ROWS {
        let Some(cols) = lines.get(k).and_then(header) else {
            k += 1;
            continue;
        };
        let (hy, hh) = lines.get(k).map_or((0.0, 0.0), |l| (l.0, l.1));
        // The table's span across the sheet: other lettering at the same height (a sheet's general
        // notes beside the table, a plan's labels) is not its.
        let (c0, c1) = cols.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(c.1), hi.max(c.1)));
        let (x_lo, x_hi) = (c0 - 6.0 * hh, c1 + 20.0 * hh);
        let mine = |l: &(f64, f64, Vec<usize>)| -> Vec<usize> {
            l.2.iter().copied().filter(|i| texts.get(*i).is_some_and(|t| t.at.x >= x_lo && t.at.x <= x_hi)).collect()
        };
        // Its heading: the nearest line over it with lettering in its span.
        let above = (0..k)
            .rev()
            .filter_map(|j| lines.get(j))
            .take_while(|l| l.0 - hy <= 3.0 * hh && header(l).is_none())
            .map(mine)
            .find(|m| !m.is_empty())
            .unwrap_or_default();
        let section = above.iter().filter_map(|i| texts.get(*i)).map(|t| t.value.trim()).collect::<Vec<_>>().join(" ");
        for i in above.iter().copied().chain(lines.get(k).map(mine).unwrap_or_default()) {
            if let Some(u) = used.get_mut(i) {
                *u = true;
            }
        }
        let mut prev_y = hy;
        let mut j = k + 1;
        while let Some(l) = lines.get(j) {
            if prev_y - l.0 > 3.0 * hh || header(l).is_some() {
                break;
            }
            // A row: each text in the column whose header starts at or left of it.
            let row_texts = mine(l);
            if row_texts.is_empty() {
                // A line of other lettering only (the notes beside the table).
                j += 1;
                continue;
            }
            let mut cells: BTreeMap<&'static str, String> = BTreeMap::new();
            for i in &row_texts {
                let Some(t) = texts.get(*i) else { continue };
                let col = cols.iter().filter(|c| c.1 <= t.at.x + 0.5 * t.height).max_by(|a, b| a.1.total_cmp(&b.1)).or_else(|| cols.first());
                if let Some((c, _)) = col {
                    let cell = cells.entry(c).or_default();
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(t.value.trim());
                }
            }
            let cell = |c: &str| cells.get(c).map(String::as_str).unwrap_or_default();
            let label = cell("label").trim().to_string();
            let mark = (1..=12).contains(&label.chars().count())
                && label.chars().any(|c| c.is_ascii_alphabetic())
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            let (width, depth) = (number(cell("width")), number(cell("depth")));
            if !mark || (width.is_none() && depth.is_none() && kind_of(&section) != Some("hardware")) {
                // A heading line between tables ends this one.
                break;
            }
            for i in &row_texts {
                if let Some(u) = used.get_mut(*i) {
                    *u = true;
                }
            }
            let description = cell("description").trim().to_string();
            let kind = kind_of(&section).or_else(|| kind_of(&description)).unwrap_or("joist");
            rows.push(Row {
                label,
                kind: kind.to_string(),
                section: section.chars().take(80).collect(),
                description: description.chars().take(80).collect(),
                width_in: width.unwrap_or(0.0),
                depth_in: depth.unwrap_or(0.0),
                plies: number(cell("plies")).filter(|p| *p >= 1.0 && *p <= 12.0).unwrap_or(1.0),
                pcs: number(cell("pcs")).or_else(|| number(cell("qty"))),
                length_ft: length_ft(cell("length")),
                by_others: false,
            });
            prev_y = l.0;
            j += 1;
        }
        k = j;
    }
    (rows, used)
}

/// A filled rectangle's centreline and width: a solid hatch whose loops (one four-cornered loop,
/// or pieces such as the two triangles a plotter fills it with) together fill a rectangle.
fn rectangle(e: &cadaddy_doc::Entity) -> Option<(Vec2, Vec2, f64)> {
    let EntityKind::Hatch(h) = &e.kind else { return None };
    if !h.solid || h.loops.is_empty() || h.loops.len() > 8 {
        return None;
    }
    let mut all: Vec<Vec2> = Vec::new();
    let mut area = 0.0;
    for lp in &h.loops {
        if lp.vertices.len() > 16 || lp.vertices.iter().any(|v| v.bulge.abs() > 1e-9 || !v.p.is_finite()) {
            return None;
        }
        let pts: Vec<Vec2> = lp.vertices.iter().map(|v| v.p).collect();
        area += cadaddy_geom::shoelace(&pts).abs();
        all.extend(pts);
    }
    let hull = convex_hull(all);
    let [p0, p1, p2, p3] = <[Vec2; 4]>::try_from(hull).ok()?;
    let (e0, e1, e2, e3) = (p1 - p0, p2 - p1, p3 - p2, p0 - p3);
    let (l0, l1) = (e0.len(), e1.len());
    if !(l0 > 1e-9 && l1 > 1e-9) {
        return None;
    }
    let tol = 0.02 * l0.max(l1);
    if (e0 + e2).len() > tol || (e1 + e3).len() > tol || e0.dot(e1).abs() > 0.05 * l0 * l1 {
        return None;
    }
    // Its pieces fill it (not an outline of thin strokes round it, nor overlapping pieces).
    if (area - l0 * l1).abs() > 0.03 * l0 * l1 {
        return None;
    }
    Some(if l0 >= l1 { (p0.mid(p3), p1.mid(p2), l1) } else { (p0.mid(p1), p3.mid(p2), l0) })
}

/// The convex hull of some points, counter-clockwise, its corners only (no point on a side's run).
fn convex_hull(mut pts: Vec<Vec2>) -> Vec<Vec2> {
    pts.retain(|p| p.is_finite());
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let size = pts.first().zip(pts.last()).map_or(0.0, |(a, b)| a.dist(*b)).max(1e-12);
    pts.dedup_by(|a, b| a.dist(*b) <= 1e-9 * size);
    if pts.len() < 3 {
        return pts;
    }
    let turn = |o: Vec2, a: Vec2, b: Vec2| (a - o).cross(b - o);
    // A turn this small (relative to the run) is a straight side.
    let flat = |o: Vec2, a: Vec2, b: Vec2| turn(o, a, b) <= 1e-6 * (a - o).len().max(1e-12) * (b - o).len().max(1e-12);
    let mut lower: Vec<Vec2> = Vec::new();
    for p in &pts {
        while lower.len() >= 2 && lower.get(lower.len() - 2).zip(lower.last()).is_some_and(|(o, a)| flat(*o, *a, *p)) {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for p in pts.iter().rev() {
        while upper.len() >= 2 && upper.get(upper.len() - 2).zip(upper.last()).is_some_and(|(o, a)| flat(*o, *a, *p)) {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The scale a page's scale note gives (sheet inches a foot, the page read in inches):
/// `1/8" = 1'-0"`, `Scale 1/8 inch : 1 ft.`.
fn note_scale(texts: &[TextItem]) -> Option<(f64, String)> {
    for t in texts.iter().filter(|t| t.value.to_ascii_uppercase().contains("SCALE")).take(200) {
        let u = t.value.to_ascii_uppercase();
        let plain =
            u.replace("INCHES", "\"").replace("INCH", "\"").replace(" IN.", "\"").replace("FEET", "'").replace("FOOT", "'").replace("FT.", "'");
        let plain = plain.replace("FT", "'").replace(" \"", "\"").replace(" '", "'").replace(':', "=");
        for cand in [u.as_str(), plain.as_str()] {
            if let Some(k) = cadaddy_io::pdf_read::parse_scale(cand).filter(|k| (4.0..=2000.0).contains(k)) {
                return Some((12.0 / k, format!("the page's scale note \"{}\"", t.value.trim().chars().take(60).collect::<String>())));
            }
        }
    }
    None
}

/// The usual scale nearest `v` (sheet units a foot), when within a fifth of it.
fn snap_scale(v: f64) -> f64 {
    SCALES.iter().copied().min_by(|a, b| (a / v).ln().abs().total_cmp(&(b / v).ln().abs())).filter(|s| (s / v - 1.0).abs() <= 0.2).unwrap_or(v)
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.len2();
    if l2 <= 1e-18 {
        return p.dist(a);
    }
    let t = ((p - a).dot(d) / l2).clamp(0.0, 1.0);
    p.dist(a + d * t)
}

/// Read one page (in sheet inches) as a framing layout: None when it is none (no material table
/// or too few labelled bars).
pub(crate) fn read_page(d: &Drawing, source: &str) -> Option<Layout> {
    let texts = sheet_facts::texts(d);
    let (mut rows, used) = table_rows(&texts);
    if !rows.iter().any(|r| r.kind != "hardware") {
        return None;
    }
    // The labels of members it leaves to others, each a row of its own (Q6742).
    for (i, t) in texts.iter().enumerate() {
        if used.get(i).copied().unwrap_or(true) || rows.len() >= MAX_ROWS {
            continue;
        }
        if let Some(r) = by_others_row(&t.value).filter(|r| !rows.iter().any(|x| x.label == r.label)) {
            rows.push(r);
        }
    }
    let members_rows: Vec<&Row> = rows.iter().filter(|r| r.kind != "hardware").collect();
    // The bars, by colour.
    let mut bars: Vec<(String, Vec2, Vec2, f64)> = Vec::new();
    for e in d.model.iter().take(MAX_ENTITIES) {
        if bars.len() >= MAX_MEMBERS * 2 {
            break;
        }
        let Some((a, b, w)) = rectangle(e) else { continue };
        let colour = match &e.common.color {
            cadaddy_doc::color::Color::ByLayer => format!("layer {}", e.common.layer),
            c => format!("{c:?}"),
        };
        bars.push((colour, a, b, w));
    }
    // The labels on the plan: a row's label printed alone or leading a count (`JA1- 13 @ 24"`).
    let mut labels: Vec<(String, Vec2, f64)> = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        if used.get(i).copied().unwrap_or(true) || labels.len() >= MAX_LABELS {
            continue;
        }
        let u = t.value.trim().to_ascii_uppercase().replace(['”', '″'], "\"");
        let mark = match (by_others_row(&u), docs::layout_labels(&u).into_iter().next()) {
            (Some(r), _) => r.label,
            (None, Some(l)) => l.0,
            (None, None) => u.split_whitespace().next().unwrap_or_default().trim_end_matches([',', ':', ';']).to_string(),
        };
        let Some(row) = members_rows.iter().find(|r| r.label.eq_ignore_ascii_case(&mark)) else { continue };
        labels.push((row.label.clone(), text_mid(t), t.height));
    }
    let row_of = |l: &str| members_rows.iter().find(|r| r.label == l).copied();
    // Each label votes for the colour of the bar nearest it; with the page's scale known, of the
    // bars near it one as wide as its row's member (a rim board's label on a partition line is the
    // rim's, not the wall's drawn under it).
    let vote = |per_ft: Option<f64>| -> BTreeMap<(String, String), usize> {
        let mut votes: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (label, at, h) in &labels {
            let reach = LABEL_REACH_H * h;
            let want = per_ft.and_then(|k| row_of(label).map(|r| r.drawn_in() / 12.0 * k)).filter(|w| *w > 0.0);
            let near = bars
                .iter()
                .map(|(c, a, b, w)| {
                    let dist = (seg_dist(*at, *a, *b) - w / 2.0).max(0.0);
                    let off = want.map_or(0.0, |x| if ((w - x) / x).abs() > 0.35 { 1.0 } else { 0.0 });
                    (c, dist, off + dist / reach.max(1e-12))
                })
                .filter(|(_, dist, _)| *dist <= reach)
                .min_by(|x, y| x.2.total_cmp(&y.2));
            if let Some((c, _, _)) = near {
                *votes.entry((c.clone(), label.clone())).or_default() += 1;
            }
        }
        votes
    };
    // A colour's labels; a label for members left to others only takes a colour it is most of
    // the votes of (a note by a joist doesn't take the joists).
    let colour_votes = |votes: &BTreeMap<(String, String), usize>, c: &str| -> Vec<(String, usize)> {
        let all: Vec<(String, usize)> = votes.iter().filter(|((vc, _), _)| vc == c).map(|((_, l), n)| (l.clone(), *n)).collect();
        let others = |l: &str| row_of(l).is_some_and(|r| r.by_others);
        let (theirs, ours): (usize, usize) = all.iter().fold((0, 0), |(t, o), (l, n)| if others(l) { (t + n, o) } else { (t, o + n) });
        if theirs > ours { all } else { all.into_iter().filter(|(l, _)| !others(l)).collect() }
    };
    // The scale: the note, else the bars' widths against their rows' (the colour's most voted).
    let note = note_scale(&texts);
    let first = vote(note.as_ref().map(|n| n.0));
    let (per_ft, scale_from, votes) = match note {
        Some((k, from)) => (k, from, first),
        None => {
            let mut ks: Vec<f64> = Vec::new();
            for (c, _, _, w) in &bars {
                let top = colour_votes(&first, c).into_iter().max_by_key(|x| x.1).and_then(|(l, _)| row_of(&l));
                if let Some(r) = top.filter(|r| r.drawn_in() > 0.0) {
                    ks.push(w / r.drawn_in() * 12.0);
                }
            }
            ks.sort_by(f64::total_cmp);
            let mid = ks.get(ks.len() / 2).copied().filter(|k| k.is_finite() && *k > 0.0)?;
            let k = snap_scale(mid);
            (k, format!("the bars' widths against the table's ({} bars)", ks.len()), vote(Some(k)))
        }
    };
    // Each bar the label (of those its colour took) whose row fits it best. A colour that would
    // make far more pieces than its labels' rows list is not their product (a wall drawn under
    // the framing as wide as a beam): its least voted label is dropped from it, and again.
    let assign = |dropped: &BTreeSet<(String, String)>| -> (Vec<(Member, String)>, usize) {
        let mut members: Vec<(Member, String)> = Vec::new();
        let mut unlabelled = 0usize;
        for (c, a, b, w) in &bars {
            let cands: Vec<(String, usize)> =
                colour_votes(&votes, c).into_iter().filter(|(l, _)| !dropped.contains(&(c.clone(), l.clone()))).collect();
            if cands.is_empty() {
                unlabelled += 1;
                continue;
            }
            let len_ft = a.dist(*b) / per_ft;
            let w_in = w / per_ft * 12.0;
            let short = len_ft <= BLOCK_MAX_FT;
            let square = a.dist(*b) <= 2.0 * w;
            let has = |k: &str| cands.iter().any(|(l, _)| row_of(l).is_some_and(|r| r.kind == k));
            let pick = cands
                .iter()
                .filter_map(|(l, _)| row_of(l))
                .map(|r| {
                    let mut pen = 0.0;
                    if (r.kind == "blocking") != short && (r.kind == "blocking" || has("blocking")) {
                        pen += 5.0;
                    }
                    if (r.kind == "column") != square && (r.kind == "column" || has("column")) {
                        pen += 5.0;
                    }
                    let want = r.drawn_in();
                    let werr = if want > 0.0 { ((w_in - want) / want).abs().min(2.0) } else { 0.5 };
                    let near = labels
                        .iter()
                        .filter(|x| x.0 == r.label)
                        .map(|x| (seg_dist(x.1, *a, *b) / (x.2 * LABEL_REACH_H * 10.0)).min(1.0))
                        .fold(1.0f64, f64::min);
                    (r, pen + werr + 0.5 * near)
                })
                .min_by(|x, y| x.1.total_cmp(&y.1));
            match pick {
                Some((r, _)) if members.len() < MAX_MEMBERS => members.push((Member { label: r.label.clone(), a: *a, b: *b, w: *w }, c.clone())),
                _ => unlabelled += 1,
            }
        }
        (members, unlabelled)
    };
    let mut dropped: BTreeSet<(String, String)> = BTreeSet::new();
    let (mut members, mut unlabelled) = assign(&dropped);
    for _ in 0..MAX_DROPS {
        let mut drawn: BTreeMap<&str, (f64, BTreeSet<&str>)> = BTreeMap::new();
        for (m, c) in &members {
            let e = drawn.entry(c.as_str()).or_default();
            e.0 += row_of(&m.label).map_or(1.0, |r| r.plies.max(1.0));
            e.1.insert(m.label.as_str());
        }
        let over = drawn.iter().find_map(|(c, (n, ls))| {
            let listed: Option<f64> = ls.iter().map(|l| row_of(l).and_then(|r| r.pcs)).sum();
            listed.filter(|l| *n > 2.0 * l + 4.0).and_then(|_| {
                ls.iter()
                    .min_by_key(|l| votes.get(&((*c).to_string(), (**l).to_string())).copied().unwrap_or(0))
                    .map(|l| ((*c).to_string(), (*l).to_string()))
            })
        });
        let Some(drop) = over else { break };
        dropped.insert(drop);
        (members, unlabelled) = assign(&dropped);
    }
    let members: Vec<Member> = members.into_iter().map(|(m, _)| m).collect();
    if members.len() < MIN_MEMBERS {
        return None;
    }
    // The floors its heading names: the tallest heading that names one.
    let mut heads: Vec<&TextItem> = texts.iter().filter(|t| horizontal(t)).collect();
    heads.sort_by(|a, b| b.height.total_cmp(&a.height));
    let levels = heads.iter().take(400).find_map(|t| docs::heading_levels(&t.value)).unwrap_or_default();
    Some(Layout { source: source.chars().take(240).collect(), levels, per_ft, scale_from, rows, members, unlabelled })
}

/// The pages of a joist document whose text labels members (`JA1- 13 @ 24"`, three or more).
pub(crate) fn layout_pages(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for chunk in text.split("--- page ").skip(1) {
        let Some(page) = chunk.split_whitespace().next().and_then(|w| w.parse::<u32>().ok()) else { continue };
        let n: usize = chunk.lines().take(20_000).map(|l| docs::layout_labels(&l.to_ascii_uppercase()).len()).sum();
        if n >= 3 && out.len() < MAX_PAGES {
            out.push(page);
        }
    }
    out
}

/// Read a document's layout pages (its PDF, each page in sheet inches), each labelled
/// `<src(page)>`; and why a page couldn't be read.
pub(crate) fn read_pages(path: &str, pages: &[u32], src: &dyn Fn(u32) -> String) -> (Vec<Layout>, Vec<String>) {
    let mut out = Vec::new();
    let mut errs = Vec::new();
    if pages.is_empty() || !path.to_ascii_lowercase().ends_with(".pdf") {
        return (out, errs);
    }
    let Some(read_pdf) = super::super::file::io().and_then(|h| h.read_pdf) else {
        errs.push("PDF import is not available in this build".to_string());
        return (out, errs);
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            errs.push(e.to_string());
            return (out, errs);
        }
    };
    for p in pages.iter().take(MAX_PAGES) {
        let opts = json!({"page": p, "scale": 1, "layout": false, "images": false, "markups": false, "recoverText": false});
        match (read_pdf)(&bytes, &opts) {
            Ok((d, _)) => {
                if let Some(l) = read_page(&d, &src(*p)) {
                    out.push(l);
                }
            }
            Err(e) => errs.push(format!("page {p}: {e}")),
        }
    }
    (out, errs)
}

// ─── Laying a layout onto its floor ─────────────────────────────────────────

/// A member laid onto the floor: its row's index, centreline and width (drawing units).
#[derive(Clone, Debug)]
pub(crate) struct PlacedMember {
    pub row: usize,
    pub a: Vec2,
    pub b: Vec2,
    pub w: f64,
}

/// A layout laid onto its floor, and how.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub members: Vec<PlacedMember>,
    /// How it was laid on (the turn, the slide, what its joist ends land on).
    pub how: String,
    pub landed: usize,
    pub ends: usize,
    /// How far (inches) its bearing structure stays off the walls under it, the worse way; None
    /// when nothing it draws bears on a wall.
    pub residual_in: Option<f64>,
}

/// A piece of a layout's structure that bears on the walls under it (Q6740).
#[derive(Clone, Copy, Debug)]
enum Bearing {
    /// A rim board or beam: its centreline and half width; it lands on a wall parallel to it.
    Line { a: Vec2, b: Vec2, hw: f64 },
    /// A member's end (it fixes the way the member runs) or a column (both ways): it lands on a
    /// wall across that way.
    Point { p: Vec2, ways: [bool; 2] },
}

/// The bearing structure of a layout's members (turned and scaled, `kinds` their rows' kinds):
/// rim and beam lines, joist, rim and beam ends, columns.
fn bearings(pts: &[(Vec2, Vec2, f64)], kinds: &[Option<&str>], upf: f64) -> Vec<Bearing> {
    let mut lines = Vec::new();
    let mut points = Vec::new();
    for ((a, b, w), k) in pts.iter().zip(kinds) {
        let Some(k) = k else { continue };
        let len = (*b - *a).len();
        if !(len.is_finite() && len > 0.0) {
            continue;
        }
        let d = (*b - *a) * (1.0 / len);
        let ways = [d.x.abs() > 0.9, d.y.abs() > 0.9];
        match *k {
            "column" => points.push(Bearing::Point { p: (*a + *b) * 0.5, ways: [true, true] }),
            "rim" | "beam" | "joist" => {
                if *k != "joist" && len >= 2.0 * upf && len >= 2.0 * w {
                    lines.push(Bearing::Line { a: *a, b: *b, hw: w / 2.0 });
                }
                if len >= upf && (ways[0] || ways[1]) {
                    points.push(Bearing::Point { p: *a, ways });
                    points.push(Bearing::Point { p: *b, ways });
                }
            }
            _ => {}
        }
    }
    // The lines first (fewest, longest); the ends spread evenly when there are too many.
    let room = MAX_BEARING.saturating_sub(lines.len().min(MAX_BEARING));
    let step = points.len().div_ceil(room.max(1)).max(1);
    lines.truncate(MAX_BEARING);
    lines.extend(points.into_iter().step_by(step).take(room));
    lines
}

/// A way's unit vector (0: x, 1: y).
fn way_dir(way: usize) -> Vec2 {
    if way == 0 { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) }
}

/// Where a piece of bearing structure, slid by `t`, lands on the walls across `way`: for each wall
/// it may land on, the slides along `way` (from `t`) that put it on that wall (`tol` past its
/// width), its gap to the wall now (past its width), and its weight (feet of line along the wall;
/// one for an end or column).
fn landings(b: &Bearing, t: Vec2, way: usize, walls: &[&super::walls::Wall], tol: f64, upf: f64) -> Vec<(f64, f64, f64, f64)> {
    let e = way_dir(way);
    let mut out = Vec::new();
    for w in walls {
        let sigma = w.n.dot(e);
        if sigma.abs() <= 0.9 {
            continue;
        }
        let sigma = sigma.signum();
        let (dist, r, weight) = match *b {
            Bearing::Point { p, ways } => {
                if !ways.get(way).copied().unwrap_or(false) {
                    return Vec::new();
                }
                let p = p + t;
                let s = (p - w.o).dot(w.u);
                if s < w.s0 - LAND_FT * upf || s > w.s1 + LAND_FT * upf {
                    continue;
                }
                ((p - w.o).dot(w.n), w.t / 2.0, 1.0)
            }
            Bearing::Line { a, b: bb, hw } => {
                let len = (bb - a).len();
                if len <= 0.0 || ((bb - a) * (1.0 / len)).dot(e).abs() >= 0.1 {
                    return Vec::new();
                }
                let (pa, pb) = (a + t, bb + t);
                let (sa, sb) = ((pa - w.o).dot(w.u), (pb - w.o).dot(w.u));
                let ov = sa.max(sb).min(w.s1) - sa.min(sb).max(w.s0);
                if ov < upf || ov < 0.5 * len.min(w.s1 - w.s0) {
                    continue;
                }
                (((pa + pb) * 0.5 - w.o).dot(w.n), (w.t / 2.0 - hw).max(0.0), ov / upf)
            }
        };
        if !dist.is_finite() {
            continue;
        }
        // |dist + s·sigma| <= r + tol.
        let (lo, hi) = ((-dist - r - tol) * sigma, (-dist + r + tol) * sigma);
        out.push((lo.min(hi), lo.max(hi), (dist.abs() - r).max(0.0), weight));
    }
    out
}

/// The slide (within `lo..=hi`) most of the weight lands at: the middle of the most weighed run
/// of slides, the one nearest no slide when two weigh alike; None under `least`.
fn best_slide(spans: &[(f64, f64, f64)], lo: f64, hi: f64, least: f64) -> Option<f64> {
    let mut events: Vec<(f64, f64)> = Vec::new();
    for (a, b, w) in spans {
        if !(a.is_finite() && b.is_finite()) {
            continue;
        }
        let (a, b) = (a.max(lo), b.min(hi));
        if a <= b && w.is_finite() && *w > 0.0 {
            events.push((a, *w));
            events.push((b, -*w));
        }
    }
    // Opening before closing at one place: spans that only touch still meet.
    events.sort_by(|x, y| x.0.total_cmp(&y.0).then(y.1.total_cmp(&x.1)));
    let mut runs: Vec<(f64, f64, f64)> = Vec::new();
    let mut sum = 0.0;
    for (i, (x, dw)) in events.iter().enumerate() {
        sum += dw;
        if let Some((nx, _)) = events.get(i + 1) {
            runs.push((*x, *nx, sum));
        }
    }
    let top = runs.iter().map(|r| r.2).fold(0.0, f64::max);
    if top < least {
        return None;
    }
    let eps = 1e-6 * top.max(1.0);
    // The most weighed runs, joined where they meet.
    let mut best: Vec<(f64, f64)> = Vec::new();
    for (a, b, _) in runs.iter().filter(|r| r.2 >= top - eps) {
        match best.last_mut() {
            Some(last) if (*a - last.1).abs() <= 1e-9 => last.1 = *b,
            _ => best.push((*a, *b)),
        }
    }
    best.iter().map(|(a, b)| (a + b) * 0.5).min_by(|x, y| x.abs().total_cmp(&y.abs()))
}

/// The weighted median of `(value, weight)`.
fn weighted_median(mut v: Vec<(f64, f64)>) -> Option<f64> {
    v.retain(|(x, w)| x.is_finite() && w.is_finite() && *w > 0.0);
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = v.iter().map(|x| x.1).sum();
    let mut acc = 0.0;
    for (x, w) in &v {
        acc += w;
        if acc >= total / 2.0 {
            return Some(*x);
        }
    }
    None
}

/// How a layout was registered one way: the pieces of its bearing structure with a wall within
/// [`SLIDE_FT`], how many land (within [`BEAR_TOL_IN`]), and their weighted median gap (inches).
#[derive(Clone, Copy, Debug, Default)]
struct WayFit {
    near: usize,
    landed: usize,
    residual_in: Option<f64>,
}

/// Lays a layout's bearing structure onto the walls under it (Q6740): from the first guess `t`,
/// each way in turn (twice, as each way's slide moves what lands the other way) slid to where most
/// of it lands, never more than [`SLIDE_FT`] from `guess` (where its extents put it). Returns the
/// slide and each way's fit.
fn register(bs: &[Bearing], walls: &[&super::walls::Wall], mut t: Vec2, guess: Vec2, upf: f64) -> (Vec2, [WayFit; 2]) {
    let tol = BEAR_TOL_IN / 12.0 * upf;
    let reach = SLIDE_FT * upf;
    for _ in 0..2 {
        for way in 0..2 {
            let e = way_dir(way);
            let mut spans = Vec::new();
            for b in bs {
                let ls = landings(b, t, way, walls, tol, upf);
                if let Bearing::Point { .. } = b {
                    // An end or column counts once, however many walls it could land on.
                    let mut iv: Vec<(f64, f64)> = ls.iter().map(|l| (l.0, l.1)).collect();
                    iv.sort_by(|x, y| x.0.total_cmp(&y.0));
                    let mut merged: Vec<(f64, f64)> = Vec::new();
                    for (a, z) in iv {
                        match merged.last_mut() {
                            Some(m) if a <= m.1 => m.1 = m.1.max(z),
                            _ => merged.push((a, z)),
                        }
                    }
                    spans.extend(merged.into_iter().map(|(a, z)| (a, z, 1.0)));
                } else {
                    spans.extend(ls.iter().map(|l| (l.0, l.1, l.3)));
                }
            }
            let now = (t - guess).dot(e);
            if let Some(s) = best_slide(&spans, -reach - now, reach - now, BEAR_LEAST) {
                t += e * s;
            }
        }
    }
    let mut fits = [WayFit::default(); 2];
    for (way, fit) in fits.iter_mut().enumerate() {
        let mut gaps = Vec::new();
        for b in bs {
            let ls = landings(b, t, way, walls, tol, upf);
            let Some(best) = ls.iter().min_by(|x, y| x.2.total_cmp(&y.2)) else { continue };
            if best.2 <= reach {
                gaps.push((best.2 / upf * 12.0, best.3));
            }
        }
        fit.near = gaps.len();
        fit.landed = gaps.iter().filter(|g| g.0 <= BEAR_TOL_IN).count();
        fit.residual_in = weighted_median(gaps);
    }
    (t, fits)
}

fn rot(p: Vec2, k: usize) -> Vec2 {
    match k % 4 {
        1 => Vec2::new(-p.y, p.x),
        2 => Vec2::new(-p.x, -p.y),
        3 => Vec2::new(p.y, -p.x),
        _ => p,
    }
}

fn bbox(pts: impl Iterator<Item = Vec2>) -> Option<(Vec2, Vec2)> {
    let b = cadaddy_geom::Bounds2::from_points(pts);
    (!b.is_empty() && b.max.x > b.min.x && b.max.y > b.min.y).then_some((b.min, b.max))
}

/// The most voted slide (drawing units) of a list, binned at `bin`: the votes' mean in the most
/// voted bin and its neighbours; None with fewer than `least` votes.
fn mode(votes: &[f64], bin: f64, least: usize) -> Option<f64> {
    if votes.len() < least || bin.is_nan() || bin <= 0.0 {
        return None;
    }
    let mut bins: BTreeMap<i64, usize> = BTreeMap::new();
    for v in votes {
        *bins.entry((v / bin).round() as i64).or_default() += 1;
    }
    let (best, _) = bins.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.abs().cmp(&a.0.abs())))?;
    let near: Vec<f64> = votes.iter().copied().filter(|v| ((v / bin).round() as i64 - best).abs() <= 1).collect();
    (!near.is_empty()).then(|| near.iter().sum::<f64>() / near.len() as f64)
}

/// Lay `l` onto a floor (its plan polygons) by the walls under it; why not when it doesn't fit.
pub(crate) fn place(l: &Layout, polys: &[Vec<Vec2>], walls: &[&super::walls::Wall], upf: f64) -> std::result::Result<Placed, String> {
    let (flo, fhi) = bbox(polys.iter().flatten().copied()).ok_or("the floor has no outline")?;
    let f = upf / l.per_ft;
    if !(f.is_finite() && f > 0.0) {
        return Err("the layout has no scale".into());
    }
    let rows: Vec<Option<usize>> = l.members.iter().map(|m| l.rows.iter().position(|r| r.label == m.label)).collect();
    let is_joist = |i: usize| rows.get(i).copied().flatten().and_then(|r| l.rows.get(r)).is_some_and(|r| r.kind == "joist");
    let (fw, fh) = (fhi.x - flo.x, fhi.y - flo.y);
    let fc = (flo + fhi) * 0.5;
    let tol = LAND_FT * upf;
    let walls: Vec<&super::walls::Wall> = walls.iter().copied().take(20_000).collect();
    // The floor's edges: a joist end there is on the rim over the outside wall.
    let edges: Vec<(Vec2, Vec2)> = polys
        .iter()
        .take(2000)
        .flat_map(|p| p.iter().copied().zip(p.iter().copied().cycle().skip(1)).take(p.len()).collect::<Vec<_>>())
        .take(20_000)
        .collect();
    // The best fit: the most joist ends landed, then the shortest slide.
    let mut best: Option<(f64, f64, f64, Placed)> = None;
    let mut sizes = Vec::new();
    for k in 0..4 {
        let pts: Vec<(Vec2, Vec2, f64)> = l.members.iter().map(|m| (rot(m.a * f, k), rot(m.b * f, k), m.w * f)).collect();
        let Some((lo, hi)) = bbox(pts.iter().flat_map(|p| [p.0, p.1])) else { continue };
        let err = ((hi.x - lo.x) / fw - 1.0).abs().max(((hi.y - lo.y) / fh - 1.0).abs());
        sizes.push(format!("{}x{} ft turned {}°", ((hi.x - lo.x) / upf).round(), ((hi.y - lo.y) / upf).round(), k * 90));
        if err.is_nan() || err > SIZE_TOL {
            continue;
        }
        let mut t = fc - (lo + hi) * 0.5;
        // The joist ends vote for the slide that puts them on the wall lines across them.
        let ends: Vec<(Vec2, Vec2)> = pts
            .iter()
            .enumerate()
            .filter(|(i, _)| is_joist(*i))
            .flat_map(|(_, p)| {
                let d = (p.1 - p.0).normalized();
                [(p.0, d), (p.1, d)]
            })
            .collect();
        let step = (ends.len() / 4000).max(1);
        for _ in 0..2 {
            let (mut vx, mut vy) = (Vec::new(), Vec::new());
            for (e, d) in ends.iter().step_by(step) {
                let e = *e + t;
                for w in &walls {
                    if w.u.dot(*d).abs() > 0.3 {
                        continue;
                    }
                    let s = (e - w.o).dot(w.u);
                    let dist = (e - w.o).dot(w.n);
                    if s < w.s0 - tol || s > w.s1 + tol || dist.abs() > SLIDE_FT * upf {
                        continue;
                    }
                    let shift = w.n * -dist;
                    if w.n.x.abs() > 0.9 {
                        vx.push(shift.x);
                    } else if w.n.y.abs() > 0.9 {
                        vy.push(shift.y);
                    }
                }
            }
            let (dx, dy) = (mode(&vx, 0.25 * upf, 5).unwrap_or(0.0), mode(&vy, 0.25 * upf, 5).unwrap_or(0.0));
            t += Vec2::new(dx, dy);
        }
        // The votes and the extents are only a first guess (Q6740): laid on by the structure it
        // bears on, each way.
        let kinds: Vec<Option<&str>> = rows.iter().map(|r| r.and_then(|r| l.rows.get(r)).map(|r| r.kind.as_str())).collect();
        let bs = bearings(&pts, &kinds, upf);
        let (t, fits) = if walls.is_empty() { (t, [WayFit::default(); 2]) } else { register(&bs, &walls, t, fc - (lo + hi) * 0.5, upf) };
        let placed: Vec<(Vec2, Vec2, f64)> = pts.iter().map(|(a, b, w)| (*a + t, *b + t, *w)).collect();
        // Each joist end's gap to the nearest bearing the model has (a wall's face under the floor,
        // the floor's edge; never the layout's own beams and rims, which move with it): landed
        // within the tolerance; the mean gap tells two fits apart that land alike (a
        // near-symmetric building turned a half turn).
        let mut landed = 0usize;
        let mut n_ends = 0usize;
        let mut gaps = 0.0;
        for (i, (a, b, _)) in placed.iter().enumerate() {
            if !is_joist(i) {
                continue;
            }
            for e in [*a, *b] {
                n_ends += 1;
                let on_wall = walls.iter().map(|w| {
                    let [p, q] = w.ends();
                    (seg_dist(e, p, q) - w.t / 2.0).max(0.0)
                });
                let on_edge = edges.iter().map(|(p, q)| seg_dist(e, *p, *q));
                let gap = on_wall.chain(on_edge).fold(f64::INFINITY, f64::min);
                if gap <= tol {
                    landed += 1;
                }
                gaps += gap.min(tol);
            }
        }
        let share = if n_ends == 0 { 0.0 } else { landed as f64 / n_ends as f64 };
        let mean_gap = if n_ends == 0 { tol } else { gaps / n_ends as f64 };
        let members: Vec<PlacedMember> =
            placed.iter().zip(&rows).filter_map(|((a, b, w), r)| r.map(|row| PlacedMember { row, a: *a, b: *b, w: *w })).collect();
        let slide = t - (fc - (lo + hi) * 0.5);
        let ft = |v: f64| (v / upf * 10.0).round() / 10.0;
        let how = format!(
            "turned {}°, slid {:.1} ft x {:.1} ft from the floor's middle, its members over ({}, {})-({}, {}) ft; {landed} of its {n_ends} joist ends on a wall under it or the floor's edge",
            k * 90,
            slide.x / upf,
            slide.y / upf,
            ft(lo.x + t.x),
            ft(lo.y + t.y),
            ft(hi.x + t.x),
            ft(hi.y + t.y)
        );
        let ways: Vec<String> = fits
            .iter()
            .zip(["x", "y"])
            .map(|(f, w)| match f.residual_in {
                Some(r) => format!("{w} by {} of the {} rim and beam lines, member ends and columns near a wall under it landing within {BEAR_TOL_IN} in (residual {r:.1} in)", f.landed, f.near),
                None => format!("{w} by its extents only (nothing it draws bears on a wall across {w})"),
            })
            .collect();
        let how = format!("{how}; registered by the structure it bears on: {}", ways.join(", "));
        let residual_in = fits.iter().filter_map(|f| f.residual_in).reduce(f64::max);
        let cand = Placed { members, how, landed, ends: n_ends, residual_in };
        let moved = slide.len() + err * upf;
        // More ends landed (by more than one in a hundred), else the closer, else the shorter slide.
        let better = |(s, g, m): (f64, f64, f64)| {
            if (share - s).abs() > 0.01 {
                share > s
            } else if (mean_gap - g).abs() > 0.01 * upf {
                mean_gap < g
            } else {
                moved < m
            }
        };
        if best.as_ref().is_none_or(|(s, g, m, _)| better((*s, *g, *m))) {
            best = Some((share, mean_gap, moved, cand));
        }
    }
    let Some((share, _, _, p)) = best else {
        return Err(format!(
            "its extents ({}) don't match the floor's ({}x{} ft)",
            sizes.first().cloned().unwrap_or_default(),
            (fw / upf).round(),
            (fh / upf).round()
        ));
    };
    if !walls.is_empty() && p.ends > 0 && share < MIN_LANDED {
        return Err(format!("only {} of its {} joist ends land on a wall under it or the floor's edge at the best fit", p.landed, p.ends));
    }
    // Its rims, beams and bearing ends must sit on the walls under it (Q6740).
    if let Some(r) = p.residual_in.filter(|r| *r > MAX_RESIDUAL_IN) {
        return Err(format!(
            "its rim and beam lines and bearing ends stay off the walls under it: a residual of {r:.1} in at its best fit, over the {MAX_RESIDUAL_IN} in a layout may be off"
        ));
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, Hatch, HatchLoop, Space, Text};
    use cadaddy_geom::{PolyVertex, Vec3};

    fn text(d: &mut Drawing, at: [f64; 2], v: &str, h: f64, rot: f64) {
        let t = Text {
            insert: Vec3::new(at[0], at[1], 0.0),
            align_pt: None,
            height: h,
            value: v.into(),
            rotation: rot,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        };
        d.add(&Space::Model, Common::default(), EntityKind::Text(t)).ok();
    }

    fn bar(d: &mut Drawing, colour: u8, a: [f64; 2], b: [f64; 2], w: f64) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        let (nx, ny) = (-dy / l * w / 2.0, dx / l * w / 2.0);
        let pts = [[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny], [b[0] - nx, b[1] - ny], [a[0] - nx, a[1] - ny]];
        let vertices = pts.iter().map(|p| PolyVertex { p: Vec2::new(p[0], p[1]), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
        let h = Hatch {
            pattern: "SOLID".into(),
            solid: true,
            loops: vec![HatchLoop { vertices, outer: true, sources: Vec::new(), curves: Vec::new() }],
            scale: 1.0,
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: None,
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        };
        let c = Common { color: cadaddy_doc::color::Color::Index(colour), ..Common::default() };
        d.add(&Space::Model, c, EntityKind::Hatch(Box::new(h))).ok();
    }

    /// A table at (x, y): heading, header, rows (label, description, width, depth, plies, pcs,
    /// length), the columns in `order`.
    fn table(d: &mut Drawing, x: f64, y: f64, heading: &str, rows: &[[&str; 7]]) {
        let h = 0.07;
        let cols = [0.0, 0.5, 2.6, 3.3, 4.0, 4.6, 5.3];
        text(d, [x, y], heading, h, 0.0);
        for (c, name) in cols.iter().zip(["Label", "Description", "Width", "Depth", "Plies", "Pcs", "Length"]) {
            text(d, [x + c, y - 0.13], name, h, 0.0);
        }
        for (i, r) in rows.iter().enumerate() {
            let ry = y - 0.26 - 0.13 * i as f64;
            for (c, v) in cols.iter().zip(r.iter()) {
                if !v.is_empty() {
                    text(d, [x + c + 0.02, ry], v, h, 0.0);
                }
            }
        }
    }

    #[test]
    fn a_table_s_rows_are_read_by_their_headings_and_a_length_in_feet_inches_sixteenths() {
        let mut d = Drawing::new_imperial();
        table(
            &mut d,
            20.0,
            20.0,
            "Floor I-Joists",
            &[["JA1", "XJ 40", "2.5", "16", "", "300", "14-0-0"], ["JA2", "XJ 80", "3.5", "16", "2", "40", "18-6-8"]],
        );
        table(&mut d, 20.0, 19.0, "Rim Board", &[["RB1", "RIM 1 1/4", "1.25", "16", "", "30", "16-0-0"]]);
        table(&mut d, 20.0, 18.4, "Column", &[["PC1", "GLULAM COLUMN", "5.25", "5.25", "", "4", "9-0-0"]]);
        let texts = sheet_facts::texts(&d);
        let (rows, used) = table_rows(&texts);
        let got: Vec<(&str, &str, f64, f64)> = rows.iter().map(|r| (r.label.as_str(), r.kind.as_str(), r.drawn_in(), r.pcs.unwrap_or(0.0))).collect();
        assert_eq!(got, vec![("JA1", "joist", 2.5, 300.0), ("JA2", "joist", 7.0, 40.0), ("RB1", "rim", 1.25, 30.0), ("PC1", "column", 5.25, 4.0)]);
        assert!((rows.get(1).and_then(|r| r.length_ft).unwrap_or(0.0) - (18.5 + 8.0 / 16.0 / 12.0)).abs() < 1e-9);
        assert!(used.iter().all(|u| *u), "every text is the table's");
    }

    #[test]
    fn bars_take_their_colour_s_labels_blocking_the_short_ones_and_the_scale_from_the_note() {
        let mut d = Drawing::new_imperial();
        table(
            &mut d,
            20.0,
            20.0,
            "I-Joists",
            &[["JA1", "XJ 40", "2.5", "16", "", "10", "14-0-0"], ["JA2", "XJ 80", "3.5", "16", "2", "4", "14-0-0"]],
        );
        table(&mut d, 20.0, 19.2, "Blocking", &[["BK1", "XJ 40", "2.5", "16", "", "", "Varies"]]);
        text(&mut d, [1.0, 9.0], "Scale 1/8 inch : 1 ft.", 0.09, 0.0);
        text(&mut d, [1.0, 9.5], "2ND FLOOR FRAMING", 0.27, 0.0);
        // Ten 12.5 ft joists at 24" (1/8" scale: 1.5625" long, 0.25" apart, 2.5" = 0.026").
        for i in 0..10 {
            let y = 5.0 + 0.25 * i as f64;
            bar(&mut d, 3, [2.0, y], [3.5625, y], 2.5 / 96.0);
        }
        // Two 2-ply joists in another colour, and blocking between the first joists.
        for i in 0..2 {
            let y = 8.0 + 0.25 * i as f64;
            bar(&mut d, 5, [2.0, y], [3.5625, y], 7.0 / 96.0);
        }
        for i in 0..3 {
            let y = 5.125 + 0.25 * i as f64;
            bar(&mut d, 3, [2.8, y - 0.11], [2.8, y + 0.11], 2.5 / 96.0);
        }
        text(&mut d, [2.6, 5.3], "JA1- 10 @ 24\"", 0.045, 0.0);
        text(&mut d, [2.82, 5.6], "BK1", 0.045, std::f64::consts::FRAC_PI_2);
        text(&mut d, [2.6, 8.05], "JA2- 2 @ 24\"", 0.045, 0.0);
        // A wall under the framing in grey, unlabelled.
        bar(&mut d, 8, [2.0, 4.8], [3.5625, 4.8], 5.5 / 96.0);
        let l = read_page(&d, "submittal Sample Layout p.3").expect("a layout");
        assert!((l.per_ft - 0.125).abs() < 1e-9 && l.scale_from.contains("scale note"), "{}", l.scale_from);
        assert_eq!(l.levels, vec!["2".to_string()]);
        let count = |lab: &str| l.members.iter().filter(|m| m.label == lab).count();
        assert_eq!((count("JA1"), count("JA2"), count("BK1")), (10, 2, 3), "{:?}", l.members);
        assert_eq!(l.unlabelled, 1, "the wall");
        // Round trip.
        assert_eq!(Layout::from_json(&l.to_json()).map(|x| x.members.len()), Some(15));
    }

    #[test]
    fn with_no_scale_note_the_widths_give_the_usual_scale() {
        let mut d = Drawing::new_imperial();
        table(&mut d, 20.0, 20.0, "I-Joists", &[["JA1", "XJ 40", "2.5", "16", "", "6", "14-0-0"]]);
        for i in 0..6 {
            let y = 5.0 + 0.5 * i as f64;
            bar(&mut d, 3, [2.0, y], [5.125, y], 2.5 / 48.0 * 1.04);
        }
        text(&mut d, [3.0, 5.2], "JA1- 6 @ 24\"", 0.06, 0.0);
        let l = read_page(&d, "x").expect("layout");
        assert!((l.per_ft - 0.25).abs() < 1e-9, "1/4\" scale: {} ({})", l.per_ft, l.scale_from);
    }

    /// Q6742: sawn lumber a label names, with its plies; a label of members left to others is a
    /// row of its own (its kind from its words, else a beam); a hardware note or a sentence is not.
    #[test]
    fn labels_by_others_are_rows_of_their_own() {
        assert_eq!(sawn("(2) 2X12 BY OTHERS"), Some(("2X12".into(), 1.5, Some(11.25), 2.0)));
        assert_eq!(sawn("2X BY OTHERS"), Some(("2X".into(), 1.5, None, 1.0)));
        assert_eq!(sawn("JA1- 13 @ 24\""), None);
        let r = by_others_row("(2) 2X12 BY OTHERS").expect("a row");
        assert_eq!((r.kind.as_str(), r.width_in, r.depth_in, r.plies, r.by_others), ("beam", 1.5, 11.25, 2.0, true));
        assert_eq!(r.drawn_in(), 3.0);
        assert_eq!(by_others_row("2X10 RIM N.I.C.").map(|r| r.kind), Some("rim".to_string()));
        assert!(by_others_row("HANGERS 2X BY OTHERS").is_none());
        assert!(by_others_row("2X12 LEDGER").is_none(), "supplied: a row of its table");
        assert!(by_others_row("ALL 2X BLOCKING AND BRIDGING SHALL BE FURNISHED AND INSTALLED BY OTHERS").is_none());
        let back = Row::from_json(&r.to_json()).expect("back");
        assert_eq!(back, r);
    }

    #[test]
    fn a_page_with_no_material_table_is_no_layout() {
        let mut d = Drawing::new_imperial();
        for i in 0..6 {
            let y = 5.0 + 0.5 * i as f64;
            bar(&mut d, 3, [2.0, y], [5.0, y], 0.05);
        }
        text(&mut d, [3.0, 5.2], "JA1- 6 @ 24\"", 0.06, 0.0);
        assert!(read_page(&d, "x").is_none());
        assert_eq!(layout_pages("--- page 1 of 2 ---\nCOVER\n--- page 2 of 2 ---\nJ1- 6 @ 24\" JA1- 4 @ 24\"\nJ2- 3 @ 16\"\n"), vec![2]);
    }

    #[test]
    fn notes_beside_the_table_at_its_rows_heights_are_not_its_cells() {
        let mut d = Drawing::new_imperial();
        table(
            &mut d,
            20.0,
            20.0,
            "Floor I-Joists",
            &[["JA1", "XJ 40", "2.5", "16", "", "300", "14-0-0"], ["JA2", "XJ 80", "3.5", "16", "2", "40", "18-0-0"]],
        );
        // General notes far to the left, some lines at the table's rows, some between them.
        for i in 0..8 {
            text(&mut d, [1.0, 20.0 - 0.065 * i as f64], "Glue and nail the floor sheathing to the joists.", 0.07, 0.0);
        }
        let (rows, used) = table_rows(&sheet_facts::texts(&d));
        assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), vec!["JA1", "JA2"], "{rows:?}");
        assert_eq!(rows.first().map(|r| (r.description.as_str(), r.section.as_str())), Some(("XJ 40", "Floor I-Joists")));
        assert_eq!(used.iter().filter(|u| !**u).count(), 8, "the notes are not the table's");
    }

    #[test]
    fn a_fill_written_with_extra_points_is_still_a_rectangle() {
        let mut d = Drawing::new_imperial();
        // Corners, a point midway on a side, the first corner again.
        let pts = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [2.0, 0.1], [0.0, 0.1], [0.0, 0.0]];
        let vertices = pts.iter().map(|p| PolyVertex { p: Vec2::new(p[0], p[1]), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
        let h = Hatch {
            pattern: "SOLID".into(),
            solid: true,
            loops: vec![HatchLoop { vertices, outer: true, sources: Vec::new(), curves: Vec::new() }],
            scale: 1.0,
            angle: 0.0,
            associative: false,
            style: 0,
            elevation: 0.0,
            gradient: None,
            origin: Vec2::ZERO,
            background: None,
            pattern_lines: Vec::new(),
        };
        d.add(&Space::Model, Common::default(), EntityKind::Hatch(Box::new(h.clone()))).ok();
        let r = d.model.iter().find_map(|e| rectangle(e)).expect("a rectangle");
        assert!((r.0.dist(r.1) - 2.0).abs() < 1e-9 && (r.2 - 0.1).abs() < 1e-9, "{r:?}");
        // The same as a plotter fills it: two triangles.
        let tri = |pts: [[f64; 2]; 3]| HatchLoop {
            vertices: pts.iter().map(|p| PolyVertex { p: Vec2::new(p[0], p[1]), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
            outer: true,
            sources: Vec::new(),
            curves: Vec::new(),
        };
        let mut d = Drawing::new_imperial();
        let mut h2 = h.clone();
        h2.loops = vec![tri([[0.0, 0.0], [2.0, 0.0], [2.0, 0.1]]), tri([[0.0, 0.0], [2.0, 0.1], [0.0, 0.1]])];
        d.add(&Space::Model, Common::default(), EntityKind::Hatch(Box::new(h2))).ok();
        let r = d.model.iter().find_map(|e| rectangle(e)).expect("two triangles make a rectangle");
        assert!((r.0.dist(r.1) - 2.0).abs() < 1e-9 && (r.2 - 0.1).abs() < 1e-9, "{r:?}");
    }

    #[test]
    fn the_slide_most_weight_lands_at_is_the_middle_of_its_run() {
        // Two spans meet on 1..2; a lighter one elsewhere.
        assert_eq!(best_slide(&[(0.0, 2.0, 1.0), (1.0, 3.0, 1.0), (5.0, 6.0, 1.5)], -10.0, 10.0, 1.0), Some(1.5));
        // Two runs weigh alike: the one nearer no slide.
        assert_eq!(best_slide(&[(-4.0, -2.0, 1.0), (1.0, 3.0, 1.0)], -10.0, 10.0, 0.5), Some(2.0));
        // Spans that only touch still meet.
        assert_eq!(best_slide(&[(0.0, 1.0, 1.0), (1.0, 2.0, 1.0)], -10.0, 10.0, 1.0), Some(1.0));
        // Never past the reach; too little weight fixes nothing.
        assert_eq!(best_slide(&[(5.0, 9.0, 3.0)], -2.0, 6.0, 1.0), Some(5.5));
        assert_eq!(best_slide(&[(0.0, 1.0, 1.0)], -2.0, 2.0, 2.0), None);
        assert_eq!(best_slide(&[(f64::NAN, 1.0, 1.0), (0.0, 1.0, f64::INFINITY)], -2.0, 2.0, 0.5), None);
        assert_eq!(weighted_median(vec![(0.0, 3.0), (9.0, 1.0), (4.0, 1.0)]), Some(0.0));
        assert_eq!(weighted_median(vec![(0.0, 1.0), (9.0, 2.0), (4.0, 1.0)]), Some(4.0));
        assert_eq!(weighted_median(Vec::new()), None);
    }

    /// A wall under the floor from `a` to `b` (inches), `t` thick.
    fn wall(a: [f64; 2], b: [f64; 2], t: f64) -> super::super::walls::Wall {
        let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
        let u = (b - a).normalized();
        super::super::walls::Wall {
            handle: cadaddy_doc::Handle(1),
            level: "1".into(),
            wall_type: String::new(),
            o: a,
            u,
            n: Vec2::new(-u.y, u.x),
            s0: 0.0,
            s1: (b - a).len(),
            t,
            zf: 0.0,
            zt: 120.0,
            holes: Vec::new(),
        }
    }

    /// A 30' x 20' box (inches) with a bearing wall at 15', and a layout (feet on its sheet) of
    /// two bays `bay_ft` long: I-joists at 16" o.c. from the south, rim boards on the bearing line
    /// and flush with the end walls. The floor's outline takes in a 5' x 6' tower out of the north
    /// wall that the layout does not frame.
    fn boxed(bay_ft: f64) -> (Layout, Vec<Vec<Vec2>>, Vec<super::super::walls::Wall>, Vec<f64>) {
        let row = |label: &str, kind: &str, w: f64| Row {
            label: label.into(),
            kind: kind.into(),
            width_in: w,
            depth_in: 11.875,
            plies: 1.0,
            ..Row::default()
        };
        let mut members = Vec::new();
        let mut ys = Vec::new();
        for x in [0.0, bay_ft] {
            let mut y = 16.0;
            while y <= 240.0 - 16.0 {
                members.push(Member {
                    label: "JB1".into(),
                    a: Vec2::new(x + 0.05, y / 12.0),
                    b: Vec2::new(x + bay_ft - 0.05, y / 12.0),
                    w: 2.5 / 12.0,
                });
                ys.push(y);
                y += 16.0;
            }
        }
        for x in [0.875 / 12.0, bay_ft, 2.0 * bay_ft - 0.875 / 12.0] {
            members.push(Member { label: "RB2".into(), a: Vec2::new(x, 0.0), b: Vec2::new(x, 20.0), w: 1.75 / 12.0 });
        }
        let l = Layout { per_ft: 1.0, rows: vec![row("JB1", "joist", 2.5), row("RB2", "rim", 1.75)], members, ..Layout::default() };
        let outline = [[0.0, 0.0], [360.0, 0.0], [360.0, 240.0], [210.0, 240.0], [210.0, 312.0], [150.0, 312.0], [150.0, 240.0], [0.0, 240.0]];
        let polys = vec![outline.iter().map(|p| Vec2::new(p[0], p[1])).collect()];
        let (t, h) = (7.25, 3.625);
        let walls = vec![
            wall([0.0, h], [360.0, h], t),
            wall([0.0, 240.0 - h], [360.0, 240.0 - h], t),
            wall([h, 0.0], [h, 240.0], t),
            wall([360.0 - h, 0.0], [360.0 - h, 240.0], t),
            wall([180.0, t], [180.0, 240.0 - t], 5.5),
        ];
        (l, polys, walls, ys)
    }

    #[test]
    fn a_layout_is_laid_on_by_the_structure_it_bears_on_not_by_its_extents() {
        let (l, polys, walls, ys) = boxed(15.0);
        let under: Vec<&super::super::walls::Wall> = walls.iter().collect();
        let p = place(&l, &polys, &under, 12.0).expect("laid on");
        let joists: Vec<&PlacedMember> = p.members.iter().filter(|m| m.row == 0).collect();
        assert_eq!(joists.len(), ys.len());
        // Centred by its extents it sat 3' north (half the tower); laid on by its rims and joist
        // ends, each joist is on its drawn line.
        for m in &joists {
            let y = (m.a.y + m.b.y) / 2.0;
            assert!(ys.iter().any(|d| (y - d).abs() <= 1.0), "a joist at y {y:.2} is on no drawn line: {}", p.how);
            let (x0, x1) = (m.a.x.min(m.b.x), m.a.x.max(m.b.x));
            assert!(
                [0.6, 180.6].iter().any(|d| (x0 - d).abs() <= 1.0) && [179.4, 359.4].iter().any(|d| (x1 - d).abs() <= 1.0),
                "{x0} {x1}: {}",
                p.how
            );
        }
        assert!(p.residual_in.is_some_and(|r| r <= 1.0), "{:?}: {}", p.residual_in, p.how);
        assert!(p.how.contains("registered by the structure it bears on") && p.how.contains("residual"), "{}", p.how);
        // With no walls under it, its extents are all it has (as before).
        let q = place(&l, &polys, &[], 12.0).expect("laid on by its extents");
        assert!(q.residual_in.is_none() && q.how.contains("by its extents only"), "{}", q.how);
    }

    #[test]
    fn a_layout_whose_bearing_lines_miss_the_walls_by_inches_is_refused_with_its_residual() {
        // Its bays drawn 15'-6" over walls 15' apart: its joist ends still land within the old
        // 9" (so the extents and votes alone kept it), but no slide puts its end rims and its
        // middle on the walls together.
        let (l, polys, walls, _) = boxed(15.5);
        let under: Vec<&super::super::walls::Wall> = walls.iter().collect();
        let why = place(&l, &polys, &under, 12.0).expect_err("refused");
        assert!(why.contains("residual"), "{why}");
    }

    #[test]
    fn mode_takes_the_most_voted_bin() {
        assert_eq!(mode(&[1.0, 1.1, 0.9, 7.0], 0.5, 3).map(|v| (v * 100.0).round()), Some(100.0));
        assert_eq!(mode(&[1.0], 0.5, 3), None);
        assert_eq!(rot(Vec2::new(1.0, 0.0), 1), Vec2::new(0.0, 1.0));
    }
}
