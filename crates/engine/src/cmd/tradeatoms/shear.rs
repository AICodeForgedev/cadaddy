//! Shear walls and their hold-downs as the structural documents give them (Q6790).
//!
//! - The shear wall schedule (`SHEARWALL SCHEDULE`): a row per wall mark (and per level, when it
//!   has a level column): the sheathing panel and its sides, the edge nailing, the stud pack at
//!   each hold-down, the hold-down and the sill plate's fastener and spacing. Its columns are read
//!   by their headings; a group heading over several columns (`SILL PLATE` over `FASTENER` and
//!   `SPACING`) is part of each one's name.
//! - The anchor schedule (the hold-down anchors by mark) and a general note's wall sheathing
//!   (`WALL SHEATHING: NOMINAL 1/2" THICK ...`), the panel where the schedule gives no thickness.
//! - The framing plans' tags: a text that is a schedule's mark tags the wall it stands beside; one
//!   that is an anchor schedule's mark (or a hold-down the schedule names), the hold-down there.
//!
//! The build ([`lay_out`]) takes each tag's wall line (the built walls along the tagged one, end
//! to end), sheaths it full length on the scheduled faces, sets a hold-down at each one tagged on
//! it, else at each end of the line (a shear wall's overturning is taken at its ends), the
//! scheduled stud pack at each, a hold-down rod assembly in each storey, and the sill fasteners at
//! the scheduled spacing. A storey whose plans tag no shear wall takes the lines of the storey
//! under it (shear walls and their rods stack), inferred. The words are rules data
//! (`tradeatoms.json` `framing.shear_*`); nothing here names a job.

use super::walls::{Wall, minus_holes, place_layers, read_wall, with_unit_openings};
use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::{Deserialize, Serialize};

/// Most texts of one sheet looked at, rows of a schedule, tags kept (hostile sheets).
const MAX_TEXTS: usize = 50_000;
const MAX_ROWS: usize = 200;
const MAX_TAGS: usize = 20_000;
/// Most walls looked at, lines and hold-downs laid per level, sill fasteners per line.
const MAX_WALLS: usize = 200_000;
const MAX_LINES: usize = 2_000;
const MAX_ANCHORS_PER_LINE: usize = 2_000;
/// Most lines a level's report lists one by one.
const MAX_DETAIL: usize = 200;
/// How far (in heights of the title's lettering) a schedule's columns reach across from its
/// title, and its rows down.
const TABLE_REACH_H: f64 = 80.0;
const TABLE_DEPTH_H: f64 = 120.0;
/// The mark column's heading is at most this many title heights under the title.
const HEAD_H: f64 = 10.0;
/// A group heading names the columns under it it is nearest, at most this many of their
/// lettering's heights past its own and their half widths (it is centred over them).
const GROUP_REACH_H: f64 = 8.0;
/// A text this long in a schedule's body is a note under it: the rows end there.
const NOTE_CHARS: usize = 40;

/// A shear wall schedule's row: a wall mark (on a level, when the schedule lists levels).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Row {
    pub mark: String,
    /// The level the row is for, as printed (`1`, `2ND`); none: every level.
    #[serde(default)]
    pub level: Option<String>,
    /// The sheathing cell as printed, and the panel's thickness (inches) and sides it gives.
    #[serde(default)]
    pub sheathing: Option<String>,
    #[serde(default)]
    pub thickness_in: Option<f64>,
    #[serde(default)]
    pub sides: Option<u32>,
    /// The edge nail spacing (inches) and the nail.
    #[serde(default)]
    pub edge_nail_in: Option<f64>,
    #[serde(default)]
    pub nail: Option<String>,
    /// The stud pack at each hold-down (`(3) 2X6`): its plies and lumber.
    #[serde(default)]
    pub posts: Option<u32>,
    #[serde(default)]
    pub post_lumber: Option<String>,
    /// The hold-down as printed.
    #[serde(default)]
    pub holdown: Option<String>,
    /// The sill plate's fastener and its spacing (inches).
    #[serde(default)]
    pub sill: Option<String>,
    #[serde(default)]
    pub sill_spacing_in: Option<f64>,
}

/// A shear wall schedule read off a sheet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Schedule {
    /// The sheet and the schedule's title.
    pub source: String,
    pub rows: Vec<Row>,
}

/// An anchor (hold-down) schedule's row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Anchor {
    pub mark: String,
    /// Its first cell after the mark (the product), and the whole row.
    pub product: String,
    pub text: String,
}

/// A tag on a framing plan: a shear wall's or a hold-down's mark where it stands on its level's
/// plan (sheet units of the level's plan, before the storeys are stacked).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Tag {
    pub level: String,
    pub mark: String,
    pub at: [f64; 2],
    pub sheet: String,
}

/// What the structural documents say of the shear walls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Docs {
    #[serde(default)]
    pub schedule: Option<Schedule>,
    #[serde(default)]
    pub anchors: Vec<Anchor>,
    #[serde(default)]
    pub anchor_source: String,
    /// The wall sheathing a general note gives: its thickness (inches) and the note.
    #[serde(default)]
    pub panel: Option<(f64, String)>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub holdowns: Vec<Tag>,
}

impl Docs {
    /// The documents' shear walls a spec keeps (`trades.shear`).
    pub fn of(sp: &BuildingSpec) -> Docs {
        sp.trades.get("shear").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.is_empty() {
            o.remove("shear");
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert("shear".into(), v);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.schedule.is_none() && self.anchors.is_empty() && self.panel.is_none() && self.tags.is_empty() && self.holdowns.is_empty()
    }

    /// The marks a plan's text tags a shear wall by: the schedule's.
    pub fn wall_marks(&self) -> BTreeSet<String> {
        self.schedule.iter().flat_map(|s| &s.rows).map(|r| r.mark.to_ascii_uppercase()).collect()
    }

    /// The marks a plan's text tags a hold-down by: the anchor schedule's, and the hold-downs the
    /// shear wall schedule names that read as marks.
    pub fn holdown_marks(&self) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = self.anchors.iter().map(|a| a.mark.to_ascii_uppercase()).collect();
        for r in self.schedule.iter().flat_map(|s| &s.rows) {
            if let Some(h) = r.holdown.as_deref().map(str::trim).filter(|h| mark_like(h)) {
                out.insert(h.to_ascii_uppercase());
            }
        }
        out.retain(|m| !self.wall_marks().contains(m));
        out
    }

    /// The schedule's row for a wall mark on a level: the row of that level, else the mark's row
    /// for every level, else its first.
    pub fn row(&self, mark: &str, level: &str) -> Option<&Row> {
        let rows: Vec<&Row> = self.schedule.iter().flat_map(|s| &s.rows).filter(|r| r.mark.eq_ignore_ascii_case(mark)).collect();
        rows.iter()
            .find(|r| r.level.as_deref().is_some_and(|l| same_level(l, level)))
            .or_else(|| rows.iter().find(|r| r.level.is_none()))
            .or_else(|| rows.first())
            .copied()
    }
}

/// Two level names or codes are one level: the same digits (`1`, `Level 1`, `1ST`), else the same
/// words.
pub(crate) fn same_level(a: &str, b: &str) -> bool {
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let (da, db) = (digits(a), digits(b));
    if !da.is_empty() || !db.is_empty() {
        return da == db;
    }
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// A text that reads as a mark (`SW2`, `A-1`, `HD5`): short, one or two tokens, a digit in it.
fn mark_like(t: &str) -> bool {
    let t = t.trim();
    let n = t.chars().count();
    (1..=10).contains(&n)
        && t.split_whitespace().count() <= 2
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ' ' | '/'))
}

/// A text's upper case with its runs of spaces made one.
fn up(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

/// Half a text's lettering's width (estimated from its height).
fn half_width(t: &TextItem) -> f64 {
    0.3 * t.height * t.value.chars().count() as f64
}

/// A text's centre along the sheet's x.
fn cx(t: &TextItem) -> f64 {
    t.at.x + half_width(t)
}

fn horizontal(t: &TextItem) -> bool {
    t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0
}

/// An empty cell as printed (`-`, `N/A`).
fn blank(t: &str) -> bool {
    let t = t.trim();
    t.is_empty() || t.chars().all(|c| matches!(c, '-' | '–' | '—' | '.')) || t.eq_ignore_ascii_case("N/A") || t.eq_ignore_ascii_case("NA")
}

/// A schedule as read: its columns' headings (with the group headings over them, upper case) and
/// rows, each a mark and a cell per column.
#[derive(Clone, Debug)]
struct Table {
    title: String,
    heads: Vec<String>,
    mark_col: usize,
    rows: Vec<(String, Vec<String>)>,
    /// The sheet box it covers (its title down to its last row).
    lo: Vec2,
    hi: Vec2,
}

/// The table under `title`: its mark column's heading (one of `mark_words`, the nearest under the
/// title), the headings on that line and the group headings over them, then the rows under them
/// while they keep their spacing (a note line ends them). A row with no mark of its own takes the
/// mark printed nearest it in the mark column (a mark centred over its levels' rows).
fn read_table(texts: &[&TextItem], title: &TextItem, mark_words: &[String], table_words: &[String]) -> Option<Table> {
    let h = title.height.max(1e-6);
    let tcx = cx(title);
    // It ends where a table titled to its right on its row begins (its title's left edge); it
    // begins at its mark column (a schedule's first: what is left of it is another table's).
    let right = texts
        .iter()
        .filter(|t| !std::ptr::eq(**t, title) && (t.at.y - title.at.y).abs() < 3.0 * h && cx(t) > tcx)
        .filter(|t| {
            let u = up(&t.value);
            table_words.iter().any(|w| !w.is_empty() && u.contains(w.as_str()))
        })
        .map(|t| t.at.x)
        .fold(tcx + TABLE_REACH_H * h, f64::min);
    let cand: Vec<&TextItem> = texts
        .iter()
        .copied()
        .filter(|t| {
            !std::ptr::eq(*t, title)
                && cx(t) > tcx - TABLE_REACH_H * h
                && cx(t) < right
                && t.at.y < title.at.y - 0.3 * h
                && t.at.y > title.at.y - TABLE_DEPTH_H * h
        })
        .collect();
    let words_of = |t: &TextItem| up(&t.value);
    let has = |u: &str, w: &str| u.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x == w) || (w.contains(' ') && u.contains(w));
    let mh = cand
        .iter()
        .copied()
        .filter(|t| t.at.y > title.at.y - HEAD_H * h && mark_words.iter().any(|w| has(&words_of(t), w)))
        .max_by(|a, b| a.at.y.total_cmp(&b.at.y))?;
    let th = mh.height.max(1e-6);
    let first = mh.at.x - 2.0 * th;
    let cand: Vec<&TextItem> = cand.into_iter().filter(|t| t.at.x + 2.0 * half_width(t) >= first).collect();
    let mut heads: Vec<&TextItem> = cand.iter().copied().filter(|t| (t.at.y - mh.at.y).abs() <= 0.6 * th).collect();
    heads.sort_by(|a, b| cx(a).total_cmp(&cx(b)));
    let groups: Vec<&TextItem> = cand.iter().copied().filter(|t| t.at.y > mh.at.y + 0.6 * th).collect();
    // Each heading's name: the group headings over it, top down (per line of them the nearest,
    // when it reaches it), then its own.
    let mut lines: Vec<f64> = Vec::new();
    for g in &groups {
        if !lines.iter().any(|y| (y - g.at.y).abs() <= 0.6 * th) {
            lines.push(g.at.y);
        }
    }
    lines.sort_by(|a, b| b.total_cmp(a));
    let names: Vec<String> = heads
        .iter()
        .map(|hd| {
            let mut parts: Vec<String> = Vec::new();
            for y in &lines {
                let over = groups
                    .iter()
                    .filter(|g| (g.at.y - y).abs() <= 0.6 * th)
                    .min_by(|a, b| (cx(a) - cx(hd)).abs().total_cmp(&(cx(b) - cx(hd)).abs()))
                    .filter(|g| (cx(g) - cx(hd)).abs() <= half_width(g) + half_width(hd) + GROUP_REACH_H * th);
                if let Some(g) = over {
                    parts.push(words_of(g));
                }
            }
            parts.push(words_of(hd));
            parts.join(" ")
        })
        .collect();
    let mark_col = heads.iter().position(|t| std::ptr::eq(*t, mh))?;
    let x_lo = heads.first().map_or(f64::NEG_INFINITY, |t| t.at.x) - 2.0 * th;
    let x_hi = heads.last().map_or(f64::INFINITY, |t| t.at.x + 2.0 * half_width(t)) + 6.0 * th;
    let mut body: Vec<&TextItem> = cand.iter().copied().filter(|t| t.at.y < mh.at.y - 0.5 * th && cx(t) >= x_lo && cx(t) <= x_hi).collect();
    body.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
    // The body's lines, top down, while they keep their spacing.
    let mut rows_t: Vec<Vec<&TextItem>> = Vec::new();
    let mut last_y = mh.at.y;
    let mut first_gap: Option<f64> = None;
    for t in body {
        if let Some(line) = rows_t.last_mut()
            && line.first().is_some_and(|f| (f.at.y - t.at.y).abs() <= 0.5 * th)
        {
            line.push(t);
            continue;
        }
        let gap = last_y - t.at.y;
        if gap > (3.0 * th).max(first_gap.map_or(4.0 * th, |g| 2.5 * g)) || rows_t.len() >= MAX_ROWS {
            break;
        }
        if t.value.chars().count() > NOTE_CHARS {
            break;
        }
        first_gap.get_or_insert(gap);
        last_y = t.at.y;
        rows_t.push(vec![t]);
    }
    // A line holding a note ends the table.
    if let Some(i) = rows_t.iter().position(|l| l.iter().any(|t| t.value.chars().count() > NOTE_CHARS)) {
        rows_t.truncate(i);
    }
    let col_of = |t: &TextItem| -> usize {
        heads.iter().enumerate().min_by(|a, b| (cx(a.1) - cx(t)).abs().total_cmp(&(cx(b.1) - cx(t)).abs())).map_or(0, |(i, _)| i)
    };
    // The marks printed in the mark column, where they stand.
    let marks: Vec<(String, f64)> =
        rows_t.iter().flatten().filter(|t| col_of(t) == mark_col && mark_like(&t.value)).map(|t| (up(&t.value), t.at.y)).collect();
    if marks.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    for line in &rows_t {
        let mut cells: Vec<Vec<&TextItem>> = vec![Vec::new(); heads.len()];
        for t in line {
            if let Some(c) = cells.get_mut(col_of(t)) {
                c.push(t);
            }
        }
        let own = cells.get(mark_col).and_then(|c| c.iter().find(|t| mark_like(&t.value))).map(|t| up(&t.value));
        let others = cells.iter().enumerate().any(|(i, c)| i != mark_col && !c.is_empty());
        if !others {
            continue;
        }
        let y = line.first().map_or(0.0, |t| t.at.y);
        let mark = own.or_else(|| marks.iter().min_by(|a, b| (a.1 - y).abs().total_cmp(&(b.1 - y).abs())).map(|m| m.0.clone()));
        let Some(mark) = mark else { continue };
        let texts: Vec<String> = cells
            .iter_mut()
            .map(|c| {
                c.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
                c.iter().map(|t| t.value.trim().to_string()).collect::<Vec<_>>().join(" ")
            })
            .collect();
        rows.push((mark, texts));
    }
    if rows.is_empty() {
        return None;
    }
    let bottom = rows_t.last().and_then(|l| l.first()).map_or(mh.at.y, |t| t.at.y) - th;
    let lo = Vec2::new(x_lo, bottom);
    let hi = Vec2::new(x_hi, title.at.y + 2.0 * h);
    Some(Table { title: title.value.trim().to_string(), heads: names, mark_col, rows, lo, hi })
}

/// The words the readers go by (`framing.shear_*` of the rules).
struct Words {
    schedule_title: Vec<String>,
    anchor_title: Vec<String>,
    mark: Vec<String>,
    /// Each column kind with its heading word groups (every word of a group in the heading),
    /// tried in order.
    columns: Vec<(String, Vec<Vec<String>>)>,
    two_sides: Vec<String>,
    one_side: Vec<String>,
    panel_note: Vec<String>,
    /// A title's words naming a table (another table titled beside one bounds it).
    table: Vec<String>,
}

impl Words {
    fn of(r: &Rules) -> Words {
        let w = |k: &str| r.words(&format!("framing.shear_{k}"));
        let columns = r
            .list("framing.shear_columns")
            .iter()
            .filter_map(|c| {
                let kind = c.get(key::KIND)?.as_str()?.to_string();
                let groups: Vec<Vec<String>> = c
                    .get("words")?
                    .as_array()?
                    .iter()
                    .filter_map(|g| g.as_array().map(|g| g.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).collect()))
                    .collect();
                Some((kind, groups))
            })
            .take(64)
            .collect();
        Words {
            schedule_title: w("schedule_title"),
            anchor_title: w("anchor_title"),
            mark: w("mark"),
            columns,
            two_sides: w("two_sides"),
            one_side: w("one_side"),
            panel_note: w("panel_note"),
            table: w("table_words"),
        }
    }

    /// A heading's column kind (`level`, `sheathing`, `edge`…), by the first kind whose words it
    /// holds.
    fn kind(&self, heading: &str) -> Option<&str> {
        self.columns
            .iter()
            .find(|(_, groups)| groups.iter().any(|g| !g.is_empty() && g.iter().all(|w| heading.contains(w.as_str()))))
            .map(|(k, _)| k.as_str())
    }
}

/// The number a cell gives in inches (`16"`, `6`, `1/2`, `8d @ 4" O.C.` after its `@`).
fn cell_inches(t: &str) -> Option<f64> {
    let t = t.trim();
    if blank(t) {
        return None;
    }
    let t = t.rsplit_once('@').map_or(t, |x| x.1).trim();
    if let Some(v) = super::walls::text_inches(t) {
        return Some(v);
    }
    let first = t.split_whitespace().next()?.trim_end_matches(['"', '”']);
    super::docs::whole_and_fraction(first).filter(|v| *v > 0.0 && *v < 200.0)
}

/// A shear wall schedule's rows from its table.
fn shear_rows(t: &Table, w: &Words) -> Vec<Row> {
    let kinds: Vec<Option<&str>> = t.heads.iter().enumerate().map(|(i, h)| if i == t.mark_col { Some("mark") } else { w.kind(h) }).collect();
    // The first column of each kind is its (a second is another thing the heading words share).
    let col = |k: &str| kinds.iter().position(|x| *x == Some(k));
    let up_has = |u: &str, words: &[String]| words.iter().any(|x| !x.is_empty() && u.contains(x.as_str()));
    let mut out: Vec<Row> = Vec::new();
    for (mark, cells) in &t.rows {
        let cell = |k: &str| col(k).and_then(|i| cells.get(i)).map(|c| c.trim().to_string()).filter(|c| !blank(c));
        let mut row = Row { mark: mark.clone(), level: cell(key::LEVEL), ..Row::default() };
        if let Some(s) = cell("sheathing") {
            row.thickness_in = super::walls::text_inches(&s).or_else(|| cell_inches(&s)).filter(|v| *v > 0.0 && *v < 2.0);
            row.sheathing = Some(s);
        }
        let sides_text = [cell("sheathing"), cell("sides")].into_iter().flatten().map(|s| up(&s)).collect::<Vec<_>>().join(" ");
        row.sides = if up_has(&sides_text, &w.two_sides) {
            Some(2)
        } else if up_has(&sides_text, &w.one_side) {
            Some(1)
        } else {
            cell("sides").and_then(|s| s.trim().parse::<u32>().ok()).filter(|n| (1..=2).contains(n))
        };
        if let Some(e) = cell("edge") {
            row.edge_nail_in = cell_inches(&e).filter(|v| *v > 0.0 && *v <= 24.0);
            if let Some((nail, _)) = e.split_once('@').filter(|x| !x.0.trim().is_empty()) {
                row.nail = Some(nail.trim().to_string());
            }
        }
        if let Some(n) = cell("nail") {
            row.nail = Some(n);
        }
        if let Some(p) = cell("posts") {
            let u = up(&p).replace('×', "X");
            if let Some((at, n)) = super::headers::two_by(&u) {
                row.posts = Some(super::headers::count_before(&u, at).unwrap_or(1));
                row.post_lumber = Some(format!("2x{n}"));
            } else if let Ok(n) = p.trim().parse::<u32>() {
                row.posts = Some(n).filter(|n| (1..=8).contains(n));
            }
        }
        row.holdown = cell("holdown");
        if let Some(sf) = cell("sill") {
            row.sill_spacing_in = sf.split_once('@').and_then(|x| cell_inches(x.1));
            row.sill = Some(sf);
        }
        if let Some(sp) = cell("sill_spacing").and_then(|s| cell_inches(&s)) {
            row.sill_spacing_in = Some(sp);
        }
        if row.sill_spacing_in.is_some_and(|v| !(1.0..=144.0).contains(&v)) {
            row.sill_spacing_in = None;
        }
        if !out.iter().any(|o| o.mark == row.mark && o.level == row.level) {
            out.push(row);
        }
    }
    out
}

/// What a set of sheets' texts give: the shear wall schedule, the anchor schedule and the wall
/// sheathing note (each the first found, in sheet order), and the boxes the schedules cover per
/// sheet (their marks are no plan's tags).
pub(crate) fn read_sheets(pages: &[(String, Vec<TextItem>)], r: &Rules) -> (Docs, Vec<(String, Vec2, Vec2)>) {
    let w = Words::of(r);
    let mut docs = Docs::default();
    let mut boxes = Vec::new();
    let titled = |t: &TextItem, words: &[String]| {
        let u = up(&t.value);
        words.iter().any(|x| !x.is_empty() && u.contains(x.as_str()))
    };
    for (sheet, texts) in pages {
        let texts: Vec<&TextItem> = texts.iter().filter(|t| horizontal(t)).take(MAX_TEXTS).collect();
        for t in texts.iter().copied().filter(|t| titled(t, &w.schedule_title)) {
            if let Some(tb) = read_table(&texts, t, &w.mark, &w.table) {
                boxes.push((sheet.clone(), tb.lo, tb.hi));
                let rows = shear_rows(&tb, &w);
                if docs.schedule.is_none() && !rows.is_empty() {
                    docs.schedule = Some(Schedule { source: format!("{sheet} {}", tb.title), rows });
                }
            }
        }
        for t in texts.iter().copied().filter(|t| titled(t, &w.anchor_title)) {
            if let Some(tb) = read_table(&texts, t, &w.mark, &w.table) {
                boxes.push((sheet.clone(), tb.lo, tb.hi));
                if docs.anchors.is_empty() {
                    for (mark, cells) in &tb.rows {
                        let rest: Vec<&String> = cells.iter().enumerate().filter(|(i, c)| *i != tb.mark_col && !blank(c)).map(|x| x.1).collect();
                        if docs.anchors.iter().any(|a| a.mark == *mark) {
                            continue;
                        }
                        docs.anchors.push(Anchor {
                            mark: mark.clone(),
                            product: rest.first().map(|s| s.to_string()).unwrap_or_default(),
                            text: rest.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ").chars().take(160).collect(),
                        });
                    }
                    if !docs.anchors.is_empty() {
                        docs.anchor_source = format!("{sheet} {}", tb.title);
                    }
                }
            }
        }
        if docs.panel.is_none()
            && let Some((t, v)) = texts
                .iter()
                .filter(|t| titled(t, &w.panel_note))
                .find_map(|t| super::walls::text_inches(&t.value).filter(|v| *v > 0.0 && *v < 2.0).map(|v| (t, v)))
        {
            docs.panel = Some((v, format!("{sheet}: {}", t.value.trim().chars().take(120).collect::<String>())));
        }
    }
    (docs, boxes)
}

/// The marks on a framing plan's texts: (shear wall mark or hold-down mark, where) for each text
/// that is one, outside the schedules' boxes. `true`: a hold-down's.
pub(crate) fn plan_marks(texts: &[TextItem], docs: &Docs, boxes: &[(Vec2, Vec2)]) -> Vec<(String, bool, Vec2)> {
    let walls = docs.wall_marks();
    let hds = docs.holdown_marks();
    let mut out = Vec::new();
    for t in texts.iter().take(MAX_TEXTS) {
        let u = up(&t.value);
        let token = u.split_whitespace().next().unwrap_or_default().to_string();
        let mark = if walls.contains(&u) || hds.contains(&u) { u.clone() } else { token };
        let wall = walls.contains(&mark);
        if !(wall || hds.contains(&mark)) {
            continue;
        }
        // The text's middle (a tag set along a wall is read rotated: its middle either way).
        let hw = half_width(t);
        let mid = t.at + Vec2::new(t.rotation.cos(), t.rotation.sin()) * hw + Vec2::new(-t.rotation.sin(), t.rotation.cos()) * (0.5 * t.height);
        if boxes.iter().any(|(lo, hi)| mid.x >= lo.x && mid.x <= hi.x && mid.y >= lo.y && mid.y <= hi.y) {
            continue;
        }
        if out.len() >= MAX_TAGS {
            break;
        }
        out.push((mark, !wall, mid));
    }
    out
}

// ─── The build ───────────────────────────────────────────────────────────────

/// A shear wall line as laid: its walls, its axis (origin, direction, side 1's normal) and its
/// extent along it, the mark and how it was found.
struct Line {
    mark: String,
    level: String,
    walls: Vec<usize>,
    o: Vec2,
    u: Vec2,
    n: Vec2,
    a: f64,
    b: f64,
    /// The level whose plan tagged it (another than `level`: carried up from there).
    from: String,
    sheet: String,
    /// Where along it its tags stand (each tags the segment between the hold-downs either side).
    tags_s: Vec<f64>,
}

/// The hold-downs of a line: where along it, and from which tag (none: at its end by rule).
#[derive(Clone)]
struct HoldDown {
    s: f64,
    mark: Option<String>,
    sheet: String,
    /// The level below whose tag it is (its rod runs up through this storey); none: this level's.
    carried: Option<String>,
}

/// Each level's move from its plan to the model (how far `model.build` stacked its walls).
fn level_moves(d: &Drawing) -> BTreeMap<String, Vec2> {
    let mut out: BTreeMap<String, Vec2> = BTreeMap::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_WALLS) {
        if let Some(l) = super::super::bspec::made_level(e) {
            out.entry(l.to_ascii_uppercase()).or_insert_with(|| super::super::bspec::stacked_by(e));
        }
    }
    out
}

/// The walls of a level along the one at `i` (parallel, on its line within their half widths) and
/// touching it end to end (gaps up to `gap`): the line they make, on `i`'s axis.
fn grow_line(walls: &[Wall], mine: &[usize], i: usize, gap: f64) -> (Vec<usize>, f64, f64) {
    let Some(w) = walls.get(i) else { return (Vec::new(), 0.0, 0.0) };
    let (mut a, mut b) = (w.s0, w.s1);
    let mut members = vec![i];
    let along: Vec<(usize, f64, f64)> = mine
        .iter()
        .copied()
        .filter(|j| *j != i)
        .filter_map(|j| {
            let o = walls.get(j)?;
            let parallel = (o.u.x * w.u.y - o.u.y * w.u.x).abs() < 0.03;
            let on = ((o.o - w.o).dot(w.n)).abs() <= (w.t + o.t) / 2.0;
            if !(parallel && on) {
                return None;
            }
            let [p, q] = o.ends();
            let (sa, sb) = ((p - w.o).dot(w.u), (q - w.o).dot(w.u));
            Some((j, sa.min(sb), sa.max(sb)))
        })
        .collect();
    let mut grew = true;
    let mut guard = 0;
    while grew && guard < 1000 {
        grew = false;
        guard += 1;
        for (j, sa, sb) in &along {
            if members.contains(j) {
                continue;
            }
            if *sa <= b + gap && *sb >= a - gap {
                a = a.min(*sa);
                b = b.max(*sb);
                members.push(*j);
                grew = true;
            }
        }
    }
    (members, a, b)
}

/// Lay out the documents' shear walls (see the module): sheathing, stud packs, hold-downs and
/// sill fasteners as framing pieces; what it laid per level, for the build's result.
pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch) -> Value {
    let docs = &r.shear;
    if docs.tags.is_empty() {
        if docs.schedule.is_some() {
            batch.missing.insert(
                "shear walls".into(),
                "the shear wall schedule was read but no framing plan's tag could be put onto a level's plan: no shear wall laid".into(),
            );
        }
        return Value::Null;
    }
    let upf = ctx.upf;
    let k = upf / 12.0;
    let walls: Vec<Wall> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| read_wall(e))
        .take(MAX_WALLS)
        .collect();
    let moves = level_moves(d);
    let mv = |level: &str| moves.get(&level.to_ascii_uppercase()).copied().unwrap_or(Vec2::ZERO);
    let mut by_level: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, w) in walls.iter().enumerate() {
        by_level.entry(w.level.clone()).or_default().push(i);
    }
    // The levels bottom up (by their walls' floors).
    let mut levels: Vec<(String, f64)> =
        by_level.iter().map(|(l, idx)| (l.clone(), idx.iter().filter_map(|i| walls.get(*i)).map(|w| w.zf).fold(f64::INFINITY, f64::min))).collect();
    levels.sort_by(|a, b| a.1.total_cmp(&b.1));
    let ground_z = levels.first().map_or(0.0, |l| l.1);
    let reach = r.num("framing.shear_tag_reach_ft", 4.0) * upf;
    let gap = r.num("framing.shear_line_gap_ft", 1.0) * upf;
    let snap = r.num("framing.shear_holdown_snap_ft", 3.0) * upf;
    let min_len = r.num("framing.shear_min_ft", 2.5) * upf;
    // Each level's tags in the model (stacked) frame: its own plans', else the nearest level's
    // under it that has some (the lines and rods stack).
    let tags_on = |level: &str, list: &[Tag]| -> Vec<(String, Vec2, String)> {
        list.iter()
            .filter(|t| same_name(&t.level, level))
            .map(|t| (t.mark.clone(), Vec2::new(t.at[0], t.at[1]) + mv(level), t.sheet.clone()))
            .collect()
    };
    let mut report: Vec<Value> = Vec::new();
    let mut src_level: Option<String> = None;
    let mut hd_level: Option<String> = None;
    let mut unmatched = 0usize;
    for (level, zf) in &levels {
        let own = tags_on(level, &docs.tags);
        let from = if own.is_empty() {
            match src_level.clone() {
                Some(s) => s,
                None => continue,
            }
        } else {
            src_level = Some(level.clone());
            level.clone()
        };
        let tags = if own.is_empty() { tags_on(&from, &docs.tags) } else { own };
        // Its hold-down tags: its own plans', else the nearest level's under it that has some
        // (a continuous rod tie-down runs up through the storeys over its tag).
        let own_hd = tags_on(level, &docs.holdowns);
        let (hd_tags, hd_carried) = if own_hd.is_empty() {
            match hd_level.clone() {
                Some(below) => (tags_on(&below, &docs.holdowns), Some(below)),
                None => (Vec::new(), None),
            }
        } else {
            hd_level = Some(from.clone());
            (own_hd, None)
        };
        let Some(mine) = by_level.get(level) else { continue };
        // Each tag's wall: the nearest of the level's walls it stands beside (within reach across
        // it, along its length).
        let mut lines: Vec<Line> = Vec::new();
        for (mark, p, sheet) in &tags {
            // The walls beside it, nearest first; the first whose line is a shear wall's length
            // (a stub crossing near the tag is none).
            let mut near: Vec<(usize, f64)> = mine
                .iter()
                .copied()
                .filter_map(|i| {
                    let w = walls.get(i)?;
                    let s = (*p - w.o).dot(w.u);
                    let off = ((*p - w.o).dot(w.n)).abs();
                    (s >= w.s0 - upf && s <= w.s1 + upf && off <= reach).then_some((i, off))
                })
                .collect();
            near.sort_by(|a, b| a.1.total_cmp(&b.1));
            let grown = near.iter().take(8).find_map(|(i, _)| {
                let (members, a, b) = grow_line(&walls, mine, *i, gap);
                (b - a >= min_len).then_some((*i, members, a, b))
            });
            let Some((i, members, a, b)) = grown else {
                unmatched += 1;
                continue;
            };
            // A wall already on a line of this mark is that line (a tag printed twice).
            if let Some(l) = lines.iter_mut().find(|l| l.walls.contains(&i)) {
                let ts = (*p - l.o).dot(l.u);
                if l.tags_s.len() < 64 {
                    l.tags_s.push(ts);
                }
                continue;
            }
            let Some(w) = walls.get(i) else { continue };
            // Each end of the line butting a wall stops at that wall's face.
            let inset = |end: Vec2| -> f64 {
                mine.iter()
                    .filter_map(|j| walls.get(*j))
                    .filter(|o| (o.u.x * w.u.y - o.u.y * w.u.x).abs() > 0.97)
                    .filter(|o| {
                        let t = (end - o.o).dot(o.u);
                        t >= o.s0 - o.t && t <= o.s1 + o.t && ((end - o.o).dot(o.n)).abs() <= o.t / 2.0 + k
                    })
                    .map(|o| o.t / 2.0)
                    .fold(0.0, f64::max)
            };
            let (ia, ib) = (inset(w.at(a, 0.0)), inset(w.at(b, 0.0)));
            let (a, b) = if b - a - ia - ib >= min_len { (a + ia, b - ib) } else { (a, b) };
            if lines.len() >= MAX_LINES {
                break;
            }
            lines.push(Line {
                mark: mark.clone(),
                level: level.clone(),
                walls: members,
                o: w.o,
                u: w.u,
                n: w.n,
                a,
                b,
                from: from.clone(),
                sheet: sheet.clone(),
                tags_s: vec![(*p - w.o).dot(w.u)],
            });
        }
        // The hold-downs tagged on each line (each tag on the line nearest it).
        let mut hds: Vec<Vec<HoldDown>> = (0..lines.len()).map(|_| Vec::new()).collect();
        // A hold-down is set at a shear wall's end: each tag takes the nearest line end no other
        // tag has (two lines meeting at a corner each have their own), else the line it stands
        // beside (across it, along its length), where it is along it.
        let mut pairs: Vec<(usize, usize, usize, f64)> = Vec::new();
        for (ti, (_, p, _)) in hd_tags.iter().enumerate() {
            for (li, l) in lines.iter().enumerate() {
                for (ei, s) in [l.a, l.b].into_iter().enumerate() {
                    let d = (l.o + l.u * s - *p).len();
                    if d <= reach {
                        pairs.push((ti, li, ei, d));
                    }
                }
            }
        }
        pairs.sort_by(|a, b| a.3.total_cmp(&b.3));
        let mut taken_tag = vec![false; hd_tags.len()];
        let mut taken_end: BTreeSet<(usize, usize)> = BTreeSet::new();
        for (ti, li, ei, _) in pairs {
            if taken_tag.get(ti).copied().unwrap_or(true) || taken_end.contains(&(li, ei)) {
                continue;
            }
            let (Some(l), Some((mark, _, sheet))) = (lines.get(li), hd_tags.get(ti)) else { continue };
            let s = if ei == 0 { l.a } else { l.b };
            if let Some(v) = hds.get_mut(li) {
                v.push(HoldDown { s, mark: Some(mark.clone()), sheet: sheet.clone(), carried: hd_carried.clone() });
            }
            if let Some(t) = taken_tag.get_mut(ti) {
                *t = true;
            }
            taken_end.insert((li, ei));
        }
        for (ti, (mark, p, sheet)) in hd_tags.iter().enumerate() {
            if taken_tag.get(ti).copied().unwrap_or(true) {
                continue;
            }
            let beside = lines
                .iter()
                .enumerate()
                .filter_map(|(li, l)| {
                    let s = (*p - l.o).dot(l.u);
                    let off = ((*p - l.o).dot(l.n)).abs();
                    (s >= l.a - snap && s <= l.b + snap && off <= reach).then_some((li, s.clamp(l.a, l.b), off))
                })
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((li, s, _)) = beside
                && let Some(v) = hds.get_mut(li)
                && !v.iter().any(|h| (h.s - s).abs() < snap)
            {
                v.push(HoldDown { s, mark: Some(mark.clone()), sheet: sheet.clone(), carried: hd_carried.clone() });
            }
        }
        let mut tally = Tally::default();
        let mut detail: Vec<Value> = Vec::new();
        for (li, l) in lines.iter().enumerate() {
            let mut hs = hds.get_mut(li).map(std::mem::take).unwrap_or_default();
            hs.sort_by(|a, b| a.s.total_cmp(&b.s));
            // Each tag's segment: between the hold-downs either side of it, else to the line's end
            // (two segments of one long wall each tagged keep the stretch between them unsheathed).
            let mut segs: Vec<(f64, f64)> = Vec::new();
            for t in &l.tags_s {
                let t = t.clamp(l.a, l.b);
                let lo = hs.iter().map(|h| h.s).filter(|s| *s <= t + 1e-6).fold(f64::NEG_INFINITY, f64::max);
                let hi = hs.iter().map(|h| h.s).filter(|s| *s >= t - 1e-6).fold(f64::INFINITY, f64::min);
                let (lo, hi) = (if lo.is_finite() { lo } else { l.a }, if hi.is_finite() { hi } else { l.b });
                let (lo, hi) = if hi - lo > 2.0 * upf { (lo, hi) } else { (l.a, l.b) };
                if !segs.iter().any(|(a, b)| (a - lo).abs() < 0.5 * k && (b - hi).abs() < 0.5 * k) {
                    segs.push((lo, hi));
                }
            }
            if segs.is_empty() {
                segs.push((l.a, l.b));
            }
            segs.sort_by(|a, b| a.0.total_cmp(&b.0));
            // A tagged hold-down on no tag's segment stretches the nearest segment to it (each
            // symbol is built).
            for h in &hs {
                if segs.iter().any(|(a, b)| h.s >= a - 0.5 * k && h.s <= b + 0.5 * k) {
                    continue;
                }
                if let Some(sg) = segs.iter_mut().min_by(|x, y| {
                    let d = |g: &(f64, f64)| (h.s - h.s.clamp(g.0, g.1)).abs();
                    d(x).total_cmp(&d(y))
                }) {
                    *sg = (sg.0.min(h.s), sg.1.max(h.s));
                }
            }
            for (sa, sb) in segs {
                let mut seg_hs: Vec<HoldDown> = hs.iter().filter(|h| h.s >= sa - 0.5 * k && h.s <= sb + 0.5 * k).cloned().collect();
                // A segment's end with no hold-down tagged gets one by the rule.
                for end in [sa, sb] {
                    if !seg_hs.iter().any(|h| (h.s - end).abs() < 0.5 * k) {
                        seg_hs.push(HoldDown { s: end, mark: None, sheet: String::new(), carried: None });
                    }
                }
                seg_hs.sort_by(|a, b| a.s.total_cmp(&b.s));
                let rods = lay_line(l, &seg_hs, sa, sb, &walls, sp, r, ctx, batch, &mut tally, *zf <= ground_z + upf, k);
                if detail.len() < MAX_DETAIL {
                    let at = |s: f64| {
                        let p = l.o + l.u * s;
                        json!([(p.x * 10.0).round() / 10.0, (p.y * 10.0).round() / 10.0])
                    };
                    detail.push(json!({
                        "mark": l.mark,
                        "sheet": l.sheet,
                        "from": at(sa),
                        "to": at(sb),
                        "length_ft": ((sb - sa) / upf * 10.0).round() / 10.0,
                        "walls": l.walls.len(),
                        "holdowns": seg_hs
                            .iter()
                            .zip(&rods)
                            .map(|(h, s)| json!({"at": at(*s), "by": h.mark.clone().unwrap_or_else(|| "rule".into())}))
                            .collect::<Vec<_>>(),
                    }));
                }
            }
        }
        report.push(json!({
            key::LEVEL: level,
            "from": if from == *level { Value::Null } else { json!(from) },
            "lines": lines.len(),
            "segments": detail.len(),
            "tagged_ft": (tally.tagged / upf * 10.0).round() / 10.0,
            "sheathed_ft": (tally.sheathed / upf * 10.0).round() / 10.0,
            "panels": tally.panels,
            "panels_of_the_wall_type": tally.typed_panels,
            "holdowns": tally.holdowns,
            "holdowns_tagged": tally.holdowns_tagged,
            "holdowns_carried_up": tally.holdowns_carried,
            "stud_packs": tally.packs,
            "pack_studs": tally.pack_studs,
            "sill_fasteners": tally.fasteners,
            "lines_detail": detail,
        }));
        let carried = if from == *level { String::new() } else { format!(" (carried up from {from}: its plans tag none)") };
        batch.notes.push(format!(
            "shear walls on {level}{carried}: {} lines, {:.0} ft tagged, {:.0} ft sheathed; {} hold-downs ({} tagged, the rest at the lines' ends by rule), {} stud packs, {} sill fasteners",
            lines.len(),
            tally.tagged / upf,
            tally.sheathed / upf,
            tally.holdowns,
            tally.holdowns_tagged,
            tally.packs,
            tally.fasteners
        ));
    }
    if unmatched > 0 {
        batch.missing.insert("shear wall tags".into(), format!("{unmatched} shear wall tags with no wall within reach on their level: not laid"));
    }
    json!(report)
}

/// What one level's lines laid.
#[derive(Default)]
struct Tally {
    tagged: f64,
    sheathed: f64,
    panels: usize,
    typed_panels: usize,
    holdowns: usize,
    holdowns_tagged: usize,
    holdowns_carried: usize,
    packs: usize,
    pack_studs: usize,
    fasteners: usize,
}

/// Two level names are one: the same, else the same digits.
fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim()) || same_level(a, b)
}

/// The count a text begins with in parentheses (`(2)0.162X3 1/2" NAILS` → 2).
fn leading_count(t: &str) -> Option<u32> {
    let rest = t.trim().strip_prefix('(')?;
    let (n, _) = rest.split_once(')')?;
    n.trim().parse::<u32>().ok().filter(|n| (1..=12).contains(n))
}

/// The parts of `a`..`b` none of the `covered` spans cover.
fn free_parts(covered: &[(f64, f64)], a: f64, b: f64) -> Vec<(f64, f64)> {
    let mut parts = vec![(a, b)];
    for (c0, c1) in covered {
        let mut next = Vec::new();
        for (p0, p1) in parts {
            if *c1 <= p0 || *c0 >= p1 {
                next.push((p0, p1));
                continue;
            }
            if *c0 > p0 {
                next.push((p0, *c0));
            }
            if *c1 < p1 {
                next.push((*c1, p1));
            }
        }
        parts = next;
    }
    parts
}

/// The face of a wall's stud core on side `sign` (offset from its centreline), from its wall
/// type's layers; the wall's face when it has none.
fn core_face(w: &Wall, sp: &BuildingSpec, k: f64, sign: f64) -> f64 {
    let asm = sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type)).and_then(|t| t.assembly.as_ref());
    asm.and_then(|a| {
        place_layers(a, k).into_iter().find(|p| p.layer.category == "framing" && !p.layer.in_cavity).map(|p| sign * (p.off * sign + p.depth / 2.0))
    })
    .unwrap_or(sign * w.t / 2.0)
}

/// One shear wall line's pieces between `sa` and `sb` along it.
#[allow(clippy::too_many_arguments)]
fn lay_line(
    l: &Line,
    hs: &[HoldDown],
    sa: f64,
    sb: f64,
    walls: &[Wall],
    sp: &BuildingSpec,
    r: &Rules,
    ctx: &Ctx,
    batch: &mut Batch,
    tally: &mut Tally,
    ground: bool,
    k: f64,
) -> Vec<f64> {
    let docs = &r.shear;
    let upf = ctx.upf;
    let row = docs.row(&l.mark, &l.level);
    let sched_src = |what: &str| -> Source {
        let s = docs.schedule.as_ref().map_or_else(String::new, |s| s.source.clone());
        Source::from_doc(SourceKind::Schedule, &format!("{s}: {} {what}", l.mark))
    };
    let inferred_from = (l.from != l.level).then(|| {
        format!(
            "{}: shear walls and their hold-down rods stack; this storey's plans tag none, so the line tagged on {} continues ({})",
            r.text("framing.shear_stack_rule"),
            l.from,
            l.sheet
        )
    });
    tally.tagged += sb - sa;
    // ── Sheathing ──
    let (th_in, th_src) = match (row.and_then(|r| r.thickness_in), &docs.panel) {
        (Some(t), _) => (t, sched_src("sheathing")),
        (None, Some((t, note))) => (*t, Source::from_doc(SourceKind::Note, note)),
        (None, None) => (r.num("framing.shear_panel_in", 0.5), r.source("framing.shear_panel_in")),
    };
    let sides = row.and_then(|r| r.sides).unwrap_or(1);
    let sides_src = if row.and_then(|r| r.sides).is_some() { sched_src("sheathing") } else { r.source("framing.shear_sides") };
    let panel = r.nums("framing.panel_ft");
    let (pw, ph) = (panel.first().copied().unwrap_or(4.0) * upf, panel.get(1).copied().unwrap_or(8.0) * upf);
    let edge =
        row.and_then(|r| r.edge_nail_in.map(|e| format!("{}{}", r.nail.as_deref().map(|n| format!("{n} @ ")).unwrap_or_default(), inches_text(e))));
    // The line's walls, the thickest first (a wall read twice stands a sliver beside the wall):
    // each sheathes only the part of the segment no wall before it has.
    let mut order: Vec<usize> = l.walls.clone();
    order.sort_by(|a, b| walls.get(*b).map_or(0.0, |w| w.t).total_cmp(&walls.get(*a).map_or(0.0, |w| w.t)));
    let mut covered: Vec<(f64, f64)> = Vec::new();
    for wi in &order {
        let Some(w) = walls.get(*wi) else { continue };
        let to_w = |s: f64| (l.o + l.u * s - w.o).dot(w.u);
        let to_l = |s: f64| (w.o + w.u * s - l.o).dot(l.u);
        let (la, lb) = {
            let (p, q) = (to_l(w.s0), to_l(w.s1));
            (p.min(q).max(sa), p.max(q).min(sb))
        };
        if lb - la <= 0.5 * k {
            continue;
        }
        let parts: Vec<(f64, f64)> = free_parts(&covered, la, lb).into_iter().filter(|(a, b)| b - a > 0.5 * k).collect();
        covered.push((la, lb));
        if parts.is_empty() {
            continue;
        }
        // The faces its own type already sheathes are the shear wall's panels.
        let typed: Vec<f64> = batch
            .pieces
            .iter()
            .filter(|x| x.kind == "sheathing" && x.trade == "framing" && x.host == Some(w.handle))
            .filter_map(|x| x.blocks.first().map(|b| ((b.a + b.b) * 0.5 - w.o).dot(w.n).signum()))
            .fold(Vec::new(), |mut v, s| {
                if !v.contains(&s) {
                    v.push(s);
                }
                v
            });
        for x in batch.pieces.iter_mut().filter(|x| x.kind == "sheathing" && x.trade == "framing" && x.host == Some(w.handle)) {
            x.extra.push(("shear_wall", l.mark.clone(), sched_src("")));
            if let Some(e) = &edge {
                x.extra.push(("edge_nailing", e.clone(), sched_src("edge nailing")));
            }
            tally.typed_panels += 1;
        }
        let want_faces: Vec<f64> = if sides >= 2 { vec![1.0, -1.0] } else { vec![typed.first().copied().unwrap_or(1.0)] };
        // Its panels stop at each door's and window's rough opening, as the wall's own layers do
        // (Q6826).
        let holes = with_unit_openings(w, &ctx.units, r, k, false).holes;
        tally.sheathed += parts.iter().map(|(a, b)| b - a).sum::<f64>();
        for sign in want_faces {
            if typed.contains(&sign) {
                continue;
            }
            let face = core_face(w, sp, k, sign);
            let off = face + sign * th_in * k / 2.0;
            for (pa, pb) in &parts {
                let (p, q) = (to_w(*pa), to_w(*pb));
                let (s0, s1) = (p.min(q).max(w.s0), p.max(q).min(w.s1));
                let mut s = s0;
                let mut n = 0;
                while s < s1 - 1e-6 && n < 5_000 {
                    let e = (s + pw).min(s1);
                    let mut z = w.zf;
                    while z < w.zt - 1e-6 && n < 5_000 {
                        let zt = (z + ph).min(w.zt);
                        let rects = minus_holes(s, e, z, zt, &holes);
                        let net: f64 = rects.iter().map(|(a, b, c, d)| (b - a) * (d - c)).sum();
                        if net > 1e-6 {
                            let mut pc = Piece::new(
                                "framing",
                                "sheathing",
                                format!("{} structural panel, shear wall, {}x{}", inches_text(th_in), num_text(pw / upf), num_text(ph / upf)),
                                &w.level,
                                th_src.clone(),
                            );
                            pc.host = Some(w.handle);
                            pc.size = inches_text(th_in);
                            pc.area_sf = net / (upf * upf);
                            pc = pc
                                .with("shear_wall", l.mark.clone(), sched_src(""))
                                .with("sides", sides.to_string(), sides_src.clone())
                                .computed("face", if sign > 0.0 { "side 1" } else { "side 2" })
                                .computed("cut", if (e - s) < pw - 1e-6 || (zt - z) < ph - 1e-6 { "true" } else { "false" });
                            if let Some(e) = &edge {
                                pc = pc.with("edge_nailing", e.clone(), sched_src("edge nailing"));
                            }
                            if sides < 2 && row.and_then(|r| r.sides).is_none() {
                                pc = pc.computed(
                                    "face_note",
                                    "the schedule gives no face: laid on side 1 (either face carries the wall; check the details)",
                                );
                            }
                            if let Some(b) = &inferred_from {
                                pc.inferred = Some(b.clone());
                            }
                            for (ra, rb, rc, rd) in rects {
                                pc.blocks.push(Block::new(w.at(ra, off), w.at(rb, off), th_in * k, rc, rd));
                            }
                            batch.push(pc);
                            tally.panels += 1;
                        }
                        z = zt;
                        n += 1;
                    }
                    s = e;
                }
            }
        }
    }
    // ── Hold-downs, their stud packs and rods ──
    let anchor = |m: &Option<String>| m.as_deref().and_then(|m| docs.anchors.iter().find(|a| a.mark.eq_ignore_ascii_case(m)));
    let plies = row.and_then(|r| r.posts).unwrap_or_else(|| r.num("framing.shear_pack_plies", 2.0).round().clamp(1.0, 8.0) as u32);
    let plies_src = if row.and_then(|r| r.posts).is_some() { sched_src("stud pack") } else { r.source("framing.shear_pack_plies") };
    let mut rods = Vec::new();
    for h in hs {
        // The rod at its pack's middle: the pack stands inside the segment, from its end.
        let width = f64::from(plies) * 1.5 * k + r.num("framing.shear_rod_gap_in", 1.5) * k;
        let s_rod = h.s.clamp(sa + width / 2.0, (sb - width / 2.0).max(sa + width / 2.0));
        rods.push(s_rod);
        let p = l.o + l.u * s_rod;
        // The wall it stands in: the line's wall holding the spot, else the nearest.
        let Some(w) = l.walls.iter().filter_map(|i| walls.get(*i)).min_by(|a, b| {
            let d = |w: &Wall| {
                let s = (p - w.o).dot(w.u);
                (s - s.clamp(w.s0, w.s1)).abs()
            };
            d(a).total_cmp(&d(b))
        }) else {
            continue;
        };
        let s = (p - w.o).dot(w.u);
        let lumber = row.and_then(|r| r.post_lumber.clone()).unwrap_or_else(|| super::walls::studs_of_wall(sp, r, w).unwrap_or_else(|| "2x6".into()));
        let depth_in =
            lumber.to_ascii_lowercase().strip_prefix("2x").and_then(|n| n.parse::<u32>().ok()).map_or(w.t / k, super::headers::lumber_depth);
        let ply = 1.5 * k;
        let rod_gap = r.num("framing.shear_rod_gap_in", 1.5) * k;
        let width = f64::from(plies) * ply + rod_gap;
        // The pack centred on the rod, inside the wall.
        let c = s.clamp(w.s0 + width / 2.0, (w.s1 - width / 2.0).max(w.s0 + width / 2.0));
        let (z0, z1) = (w.zf + 1.5 * k, w.zt - 3.0 * k);
        let src_hd = match &h.mark {
            Some(m) => Source::from_doc(SourceKind::Print, &format!("{}: hold-down {m}", h.sheet)),
            None => r.source("framing.shear_holdown_ends"),
        };
        // What places a hold-down that no tag of this storey does: the rule's line end, the line
        // carried up from the storey under it, or the rod of the hold-down tagged under it.
        let basis = match (&h.mark, &h.carried, &inferred_from) {
            (None, _, _) => Some(inferred_from.clone().unwrap_or_else(|| r.source_text("framing.shear_holdown_ends"))),
            (Some(m), Some(below), _) => Some(format!(
                "{}: hold-down {m} is tagged on {below} ({}); its continuous rod runs up through this storey over it",
                r.text("framing.shear_stack_rule"),
                h.sheet
            )),
            (Some(_), None, Some(b)) => Some(b.clone()),
            (Some(_), None, None) => None,
        };
        let left = plies / 2;
        let mut pack_idx = Vec::new();
        for i in 0..plies {
            let x =
                if i < left { c - rod_gap / 2.0 - ply * (f64::from(left - i) - 0.5) } else { c + rod_gap / 2.0 + ply * (f64::from(i - left) + 0.5) };
            let mut pc = Piece::new("framing", "stud", format!("{lumber} stud, shear wall stud pack"), &w.level, plies_src.clone());
            pc.host = Some(w.handle);
            pc.size = lumber.clone();
            pc.length_ft = (z1 - z0) / upf;
            pc = pc.with("shear_wall", l.mark.clone(), sched_src("")).computed("pack", format!("({plies}) {lumber} at the hold-down"));
            if let Some(b) = &basis {
                pc.inferred = Some(b.clone());
            }
            pc.blocks.push(Block::new(w.at(x - ply / 2.0, 0.0), w.at(x + ply / 2.0, 0.0), depth_in * k, z0, z1));
            pack_idx.push(batch.push(pc));
            tally.pack_studs += 1;
        }
        tally.packs += 1;
        let a = anchor(&h.mark).or_else(|| anchor(&row.and_then(|r| r.holdown.clone())));
        let item = match (a, row.and_then(|r| r.holdown.clone())) {
            // A storey over its anchor: the rod run through it, not the anchor again.
            (Some(a), _) if h.carried.is_some() => format!("{} over hold-down {}", r.text("framing.shear_holdown_item"), a.mark),
            (Some(a), _) => format!("hold-down {}: {}", a.mark, if a.product.is_empty() { a.text.clone() } else { a.product.clone() }),
            (None, Some(hd)) => format!("hold-down {hd}"),
            (None, None) => r.text("framing.shear_holdown_item"),
        };
        let item_src = match a {
            Some(_) if h.carried.is_some() => r.source("framing.shear_holdown_item"),
            Some(_) => Source::from_doc(SourceKind::Schedule, &format!("{}: {}", docs.anchor_source, a.map(|a| a.text.as_str()).unwrap_or_default())),
            None if row.and_then(|r| r.holdown.as_ref()).is_some() => sched_src("hold-down"),
            None => r.source("framing.shear_holdown_item"),
        };
        let mut hd = Piece::new("framing", "holdown", item, &w.level, item_src);
        hd.host = Some(w.handle);
        hd.length_ft = (w.zt - w.zf) / upf;
        hd = hd.with("shear_wall", l.mark.clone(), sched_src("")).with(
            "located_by",
            h.mark.clone().unwrap_or_else(|| "the line's end".into()),
            src_hd.clone(),
        );
        if let Some(a) = a {
            hd = hd.with("anchor", a.text.clone(), Source::from_doc(SourceKind::Schedule, &docs.anchor_source));
        }
        if let Some(b) = &basis {
            hd.inferred = Some(b.clone());
        }
        let rod = r.num("framing.shear_rod_in", 1.0) * k;
        hd.blocks.push(Block::new(w.at(c - rod / 2.0, 0.0), w.at(c + rod / 2.0, 0.0), rod, w.zf, w.zt));
        let hi = batch.push(hd);
        for pi in pack_idx {
            batch.link(hi, pi);
        }
        tally.holdowns += 1;
        if h.mark.is_some() && h.carried.is_none() {
            tally.holdowns_tagged += 1;
        }
        if h.carried.is_some() {
            tally.holdowns_carried += 1;
        }
    }
    // ── Sill plate fasteners ──
    let Some(row) = row else { return rods };
    let (Some(sill), Some(spacing)) = (row.sill.clone(), row.sill_spacing_in) else { return rods };
    let anchor_words = r.words("framing.shear_anchor_words");
    let is_anchor = anchor_words.iter().any(|x| up(&sill).contains(x.as_str()));
    // An anchor into the concrete only where the wall stands on it.
    if is_anchor && !ground {
        return rods;
    }
    let end = r.num("framing.shear_anchor_end_in", 12.0) * k;
    let sp_u = spacing * k;
    let (from, to) = (sa + end.min((sb - sa) / 2.0), sb - end.min((sb - sa) / 2.0));
    let n = (((to - from) / sp_u).floor() as usize + 1).min(MAX_ANCHORS_PER_LINE);
    let step = if n > 1 { (to - from) / (n - 1) as f64 } else { 0.0 };
    for i in 0..n {
        let s = from + step * i as f64;
        let p = l.o + l.u * s;
        let Some(w) = l.walls.iter().filter_map(|i| walls.get(*i)).find(|w| {
            let t = (p - w.o).dot(w.u);
            t >= w.s0 - 1e-6 && t <= w.s1 + 1e-6
        }) else {
            continue;
        };
        let t = (p - w.o).dot(w.u);
        let mut pc =
            Piece::new("framing", if is_anchor { "anchor" } else { "sill_fastener" }, sill.clone(), &w.level, sched_src("sill plate fastener"));
        pc.host = Some(w.handle);
        // `(2)0.162X3 1/2" NAILS`: two at each spot.
        pc.qty = f64::from(leading_count(&sill).unwrap_or(1));
        pc = pc.with("shear_wall", l.mark.clone(), sched_src("")).with("spacing_in", num_text(spacing), sched_src("sill plate fastener spacing"));
        if let Some(b) = &inferred_from {
            pc.inferred = Some(b.clone());
        }
        let (z0, z1) = if is_anchor { (w.zf - r.num("framing.shear_anchor_embed_in", 7.0) * k, w.zf + 3.0 * k) } else { (w.zf, w.zf + 3.0 * k) };
        pc.blocks.push(Block::new(w.at(t - 0.25 * k, 0.0), w.at(t + 0.25 * k, 0.0), 0.5 * k, z0, z1));
        batch.push(pc);
        tally.fasteners += 1;
    }
    rods
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 6.0, rotation: 0.0 }
    }

    /// A shear wall schedule as a framing plan's sheet prints it (made-up rows): a row per mark.
    pub(crate) fn schedule_texts() -> Vec<TextItem> {
        let mut v = vec![
            t("SHEAR WALL SCHEDULE", 100.0, 300.0),
            t("MARK", 0.0, 280.0),
            t("SHEATHING", 60.0, 280.0),
            t("EDGE NAILING", 200.0, 280.0),
            t("END POSTS", 300.0, 280.0),
            t("HOLD DOWN", 380.0, 280.0),
            t("SILL ANCHORS", 460.0, 280.0),
        ];
        let rows = [
            ("SW1", "15/32\" APA RATED, ONE SIDE", "8d @ 6\" O.C.", "(2) 2X6", "Q-3", "1/2\" ANCHOR BOLT @ 32\""),
            ("SW2", "1/2\" APA RATED, ONE SIDE", "8d @ 4\" O.C.", "(3) 2X6", "Q-3", "5/8\" ANCHOR BOLT @ 16\""),
            ("SW5", "1/2\" APA RATED, BOTH SIDES", "10d @ 3\" O.C.", "(4) 2X6", "Q-3", "5/8\" ANCHOR BOLT @ 12\""),
        ];
        for (i, (m, sh, e, p, h, s)) in rows.iter().enumerate() {
            let y = 268.0 - 10.0 * i as f64;
            for (x, c) in [(0.0, *m), (60.0, *sh), (200.0, *e), (300.0, *p), (380.0, *h), (460.0, *s)] {
                v.push(t(c, x, y));
            }
        }
        v.push(t("NOTES: SEE THE GENERAL NOTES FOR THE PANEL NAILING AND THE BLOCKING AT PANEL EDGES.", 0.0, 230.0));
        // An anchor schedule beside it.
        v.extend([
            t("ANCHOR SCHEDULE", 700.0, 300.0),
            t("DESIGNATION", 640.0, 280.0),
            t("ANCHOR", 720.0, 280.0),
            t("EMBED", 800.0, 280.0),
            t("Q-3", 640.0, 268.0),
            t("RODTIE 7", 720.0, 268.0),
            t("8\"", 800.0, 268.0),
        ]);
        v
    }

    #[test]
    fn a_shear_wall_schedule_reads_its_rows_by_their_headings() {
        let r = Rules::default();
        let (docs, boxes) = read_sheets(&[("S-7".into(), schedule_texts())], &r);
        let s = docs.schedule.as_ref().unwrap();
        assert_eq!(s.rows.len(), 3, "{s:?}");
        let sw2 = docs.row("SW2", "Level 1").unwrap();
        assert_eq!(sw2.thickness_in, Some(0.5));
        assert_eq!(sw2.sides, Some(1));
        assert_eq!(sw2.edge_nail_in, Some(4.0));
        assert_eq!(sw2.nail.as_deref(), Some("8d"));
        assert_eq!((sw2.posts, sw2.post_lumber.as_deref()), (Some(3), Some("2x6")));
        assert_eq!(sw2.holdown.as_deref(), Some("Q-3"));
        assert_eq!(sw2.sill_spacing_in, Some(16.0));
        assert_eq!(docs.row("SW1", "2").unwrap().thickness_in, Some(15.0 / 32.0));
        assert_eq!(docs.row("SW5", "2").unwrap().sides, Some(2));
        assert!(s.source.starts_with("S-7 SHEAR WALL SCHEDULE"));
        assert_eq!(docs.anchors.len(), 1, "{:?}", docs.anchors);
        assert_eq!((docs.anchors[0].mark.as_str(), docs.anchors[0].product.as_str()), ("Q-3", "RODTIE 7"));
        assert!(docs.holdown_marks().contains("Q-3"));
        assert_eq!(boxes.len(), 2);
        // The schedule's own marks are no plan tags; one on the plan is.
        let b: Vec<(Vec2, Vec2)> = boxes.iter().map(|x| (x.1, x.2)).collect();
        let mut plan = schedule_texts();
        plan.push(t("SW2", 2000.0, 900.0));
        plan.push(t("Q-3", 2100.0, 950.0));
        let m = plan_marks(&plan, &docs, &b);
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(m.iter().any(|x| x.0 == "SW2" && !x.1) && m.iter().any(|x| x.0 == "Q-3" && x.1));
    }

    /// A schedule listing each mark per level, the mark centred over its levels' rows, its columns
    /// under group headings (two columns named SPACING), as a structural sheet prints it.
    #[test]
    fn a_schedule_by_level_reads_each_levels_row_under_its_group_headings() {
        let r = Rules::default();
        let mut v = vec![
            t("WALL SHEATHING: NOMINAL 1/2\" THICK APA RATED PANELS", 0.0, 600.0),
            t("SHEARWALL SCHEDULE", 150.0, 400.0),
            t("SHEARWALL", 0.0, 385.0),
            t("PANEL", 110.0, 385.0),
            t("EDGE NAIL", 160.0, 385.0),
            t("ANCHOR ROD DESIGN", 250.0, 385.0),
            t("SILL PLATE", 360.0, 385.0),
            t("DESIGNATION", 0.0, 376.0),
            t("LEVEL", 60.0, 376.0),
            t("THICKNESS (IN)", 100.0, 376.0),
            t("SPACING (IN)", 160.0, 376.0),
            t("STUD PACK", 250.0, 376.0),
            t("T/C FORCE (K)", 300.0, 376.0),
            t("FASTENER", 345.0, 376.0),
            t("SPACING", 400.0, 376.0),
        ];
        for (mi, mark) in ["SW7", "SW8"].iter().enumerate() {
            let y0 = 364.0 - 40.0 * mi as f64;
            v.push(t(mark, 0.0, y0 - 15.0));
            for lv in 0..4 {
                let y = y0 - 10.0 * lv as f64;
                let pack = if lv < 2 { "(3) 2X6" } else { "(2) 2X6" };
                let (fast, sp) = if lv == 0 { ("1/2\" ANCHOR BOLT", "16\"") } else { ("(2)0.162X3 1/2\" NAILS", "12\"") };
                for (x, c) in [
                    (62.0, (lv + 1).to_string()),
                    (110.0, "-".to_string()),
                    (165.0, ["6", "4", "3", "3"][lv].to_string()),
                    (255.0, pack.into()),
                    (305.0, "9".into()),
                    (345.0, fast.into()),
                    (402.0, sp.into()),
                ] {
                    v.push(t(&c, x, y));
                }
            }
        }
        v.push(t("NOTES: ALL SHEARWALL FASTENERS MUST BE DRIVEN FLUSH WITH THE SHEATHING.", 0.0, 270.0));
        let (docs, _) = read_sheets(&[("S-9".into(), v)], &r);
        let s = docs.schedule.as_ref().unwrap();
        assert_eq!(s.rows.len(), 8, "{s:?}");
        let l1 = docs.row("SW8", "Level 1").unwrap();
        assert_eq!((l1.level.as_deref(), l1.posts, l1.edge_nail_in, l1.sill_spacing_in), (Some("1"), Some(3), Some(6.0), Some(16.0)));
        assert!(l1.sill.as_deref().unwrap().contains("ANCHOR BOLT"));
        let l3 = docs.row("SW8", "Level 3").unwrap();
        assert_eq!((l3.posts, l3.edge_nail_in, l3.sill_spacing_in), (Some(2), Some(3.0), Some(12.0)));
        assert!(l3.sill.as_deref().unwrap().contains("NAILS"));
        // The schedule gives no thickness: the general note's panel.
        assert_eq!(l3.thickness_in, None);
        assert_eq!(docs.panel.as_ref().map(|p| p.0), Some(0.5));
        assert_eq!((leading_count("(2)0.162X3 1/2\" NAILS"), leading_count("1/2\" ANCHOR BOLT")), (Some(2), None));
    }

    /// A wall element as `model.build` makes it: a box along `a`-`b`, 6 3/4" thick, of type P9.
    fn wall_el(d: &mut Drawing, level: &str, a: Vec2, b: Vec2, z0: f64) -> Handle {
        wall_t(d, level, a, b, z0, 6.5)
    }

    fn wall_t(d: &mut Drawing, level: &str, a: Vec2, b: Vec2, z0: f64, t: f64) -> Handle {
        let mut m = super::super::super::wallgen::empty_mesh();
        super::super::super::wallgen::add_box(&mut m, a, b, t, z0, z0 + 120.0);
        let mut tags = super::super::super::wallgen::tag(cadaddy_walk3d::Part::Wall, level, Handle(0x77));
        tags.push(RawTag { code: 1000, value: "type:P9".into() });
        d.add(&Space::Model, Common { xdata: tags.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap_or_default()
    }

    fn wood_2x6() -> cadaddy_walk3d::WallType {
        let layer = |m: &str, th: f64, side: cadaddy_walk3d::LayerSide, cat: &str| cadaddy_walk3d::AssemblyLayer {
            material: m.into(),
            thickness_in: th,
            side,
            category: cat.into(),
            in_cavity: false,
            spacing_in: None,
        };
        cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 6.5,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(cadaddy_walk3d::Assembly {
                tag: "P9".into(),
                source: "sample legend, mark P9".into(),
                layers: vec![
                    layer("1/2\" gypsum board", 0.5, cadaddy_walk3d::LayerSide::Side1, "board"),
                    layer("2x6 wood studs @ 16\" o.c.", 5.5, cadaddy_walk3d::LayerSide::Core, "framing"),
                    layer("1/2\" gypsum board", 0.5, cadaddy_walk3d::LayerSide::Side2, "board"),
                ],
                ..cadaddy_walk3d::Assembly::default()
            }),
        }
    }

    fn pieces<'a>(d: &'a Drawing, kind: &str, level: &str) -> Vec<&'a cadaddy_doc::Entity> {
        d.model
            .iter()
            .filter(|e| super::super::super::bimlook::made_tag(e, "part") == Some(&format!("atom:{kind}")[..]))
            .filter(|e| super::super::super::bspec::made_level(e).as_deref() == Some(level))
            .map(|e| e.as_ref())
            .collect()
    }

    fn prop(e: &cadaddy_doc::Entity, key: &str) -> Option<String> {
        props::read(&e.common.xdata).get(key).map(|v| v.text().trim().to_string())
    }

    /// Q6790: one storey with two interior walls tagged SW2 on the framing plan (one of them built
    /// in two pieces), the shear wall schedule's SW2 row (1/2" panel one side, 8d @ 4", (3) 2x6,
    /// hold-down Q-3, anchor bolts @ 16"), hold-down tags at the first wall's ends and the anchor
    /// schedule's Q-3; a storey over it the plans tag nothing on. Each wall is sheathed full length,
    /// a hold-down rod assembly with its (3) 2x6 pack stands at each end (the second wall's by the
    /// rule), the anchor bolts at 16" on the slab; the storey over takes the lines up.
    #[test]
    fn tagged_shear_walls_get_their_sheathing_packs_hold_downs_and_anchors() {
        let r = Rules::default();
        let (mut docs, boxes) = read_sheets(&[("S-7".into(), schedule_texts())], &r);
        // The framing plan's tags (the plan drawn where the model is: no stacking move).
        let mut plan = schedule_texts();
        plan.extend([t("SW2", 110.0, 14.0), t("SW2", 110.0, 132.0), t("Q-3", 2.0, -16.0), t("Q-3", 230.0, -16.0), t("SW9", 60.0, 300.0)]);
        let b: Vec<(Vec2, Vec2)> = boxes.iter().map(|x| (x.1, x.2)).collect();
        for (mark, holdown, at) in plan_marks(&plan, &docs, &b) {
            let tag = Tag { level: "Level 1".into(), mark, at: [at.x, at.y], sheet: "S-2".into() };
            if holdown { docs.holdowns.push(tag) } else { docs.tags.push(tag) }
        }
        assert_eq!((docs.tags.len(), docs.holdowns.len()), (2, 2));
        let mut d = Drawing::default();
        // Wall A in two pieces along y = 0, wall B along y = 150, a cross wall nobody tagged.
        for (a, b) in [((0.0, 0.0), (120.0, 0.0)), ((120.0, 0.0), (240.0, 0.0)), ((0.0, 150.0), (240.0, 150.0)), ((260.0, -40.0), (260.0, 190.0))] {
            wall_el(&mut d, "Level 1", Vec2::new(a.0, a.1), Vec2::new(b.0, b.1), 0.0);
            wall_el(&mut d, "Level 2", Vec2::new(a.0, a.1), Vec2::new(b.0, b.1), 130.0);
        }
        // The second wall read twice: a sliver on its line (its panels are the wall's, once).
        wall_t(&mut d, "Level 1", Vec2::new(0.0, 151.0), Vec2::new(240.0, 151.0), 0.0, 2.9);
        let mut sp = BuildingSpec { units_per_foot: 12.0, wall_types: vec![wood_2x6()], ..BuildingSpec::default() };
        docs.store(&mut sp);
        let only: BTreeSet<String> = ["framing".to_string()].into();
        let out = build(&mut d, &sp, Some(&only));
        let rep = out["shearWalls"].as_array().cloned().unwrap_or_default();
        assert_eq!(rep.len(), 2, "{out}");
        let l1 = &rep[0];
        assert_eq!((l1["lines"].as_u64(), l1["tagged_ft"].as_f64(), l1["sheathed_ft"].as_f64()), (Some(2), Some(40.0), Some(40.0)), "{l1}");
        assert_eq!(
            (l1["holdowns"].as_u64(), l1["holdowns_tagged"].as_u64(), l1["stud_packs"].as_u64(), l1["pack_studs"].as_u64()),
            (Some(4), Some(2), Some(4), Some(12))
        );
        // (240 - 2 x 12) / 16 → 14 bolts a line, from 12" in.
        assert_eq!(l1["sill_fasteners"].as_u64(), Some(28));
        let sheets = pieces(&d, "sheathing", "Level 1");
        assert_eq!(sheets.len(), 22, "3 + 3 columns over the two-piece wall, 5 over the other, two rows each");
        assert!(sheets.iter().all(|e| prop(e, "shear_wall").as_deref() == Some("SW2") && prop(e, "edge_nailing").as_deref() == Some("8d @ 4\"")));
        let hds = pieces(&d, "holdown", "Level 1");
        assert_eq!(hds.len(), 4);
        let made = |e: &cadaddy_doc::Entity, k: &str| super::super::super::bimlook::made_tag(e, k).unwrap_or_default().to_string();
        assert!(hds.iter().all(|e| made(e, "type") == "hold-down Q-3: RODTIE 7"), "{:?}", hds.iter().map(|e| made(e, "type")).collect::<Vec<_>>());
        // The untagged wall's hold-downs are the rule's: inferred.
        let inferred = hds.iter().filter(|e| made(e, super::super::super::provenance::STATUS_TAG) == "inferred").count();
        assert_eq!(inferred, 2);
        assert_eq!(pieces(&d, "anchor", "Level 1").len(), 28);
        // The storey over: carried up, its hold-downs (rods) at the same ends; no anchor bolts off
        // the slab.
        let l2 = &rep[1];
        assert_eq!(
            (l2["from"].as_str(), l2["lines"].as_u64(), l2["sheathed_ft"].as_f64(), l2["holdowns"].as_u64()),
            (Some("Level 1"), Some(2), Some(40.0), Some(4)),
            "{l2}"
        );
        assert_eq!(l2["sill_fasteners"].as_u64(), Some(0));
        // Its hold-downs over the tagged ones below are their rods carried up, inferred.
        assert_eq!((l2["holdowns_tagged"].as_u64(), l2["holdowns_carried_up"].as_u64()), (Some(0), Some(2)), "{l2}");
        let hds2 = pieces(&d, "holdown", "Level 2");
        assert_eq!(hds2.iter().filter(|e| made(e, super::super::super::provenance::STATUS_TAG) == "inferred").count(), 4);
        assert!(
            hds2.iter().any(|e| made(e, "type").contains("over hold-down Q-3")),
            "{:?}",
            hds2.iter().map(|e| made(e, "type")).collect::<Vec<_>>()
        );
        // The cross wall is no shear wall.
        assert!(pieces(&d, "sheathing", "Level 1").iter().all(|e| prop(e, "shear_wall").is_some()));
    }

    /// Two shear wall segments of one long wall, each tagged, each with hold-downs at its ends: the
    /// stretch of wall between them is no shear wall (its own tag says where each one is).
    #[test]
    fn two_tagged_segments_of_one_wall_leave_the_stretch_between_them() {
        let r = Rules::default();
        let (mut docs, _) = read_sheets(&[("S-7".into(), schedule_texts())], &r);
        let tag = |mark: &str, x: f64, y: f64| Tag { level: "Level 1".into(), mark: mark.into(), at: [x, y], sheet: "S-2".into() };
        docs.tags.extend([tag("SW2", 60.0, 20.0), tag("SW2", 420.0, 20.0)]);
        docs.holdowns.extend([tag("Q-3", 4.0, -20.0), tag("Q-3", 120.0, -20.0), tag("Q-3", 360.0, -20.0), tag("Q-3", 476.0, -20.0)]);
        let mut d = Drawing::default();
        // One 40' wall in three pieces (split at crossing partitions).
        for (a, b) in [(0.0, 160.0), (160.0, 320.0), (320.0, 480.0)] {
            wall_el(&mut d, "Level 1", Vec2::new(a, 0.0), Vec2::new(b, 0.0), 0.0);
        }
        let mut sp = BuildingSpec { units_per_foot: 12.0, wall_types: vec![wood_2x6()], ..BuildingSpec::default() };
        docs.store(&mut sp);
        let only: BTreeSet<String> = ["framing".to_string()].into();
        let out = build(&mut d, &sp, Some(&only));
        let l1 = &out["shearWalls"][0];
        assert_eq!((l1["lines"].as_u64(), l1["segments"].as_u64()), (Some(1), Some(2)), "{l1}");
        assert_eq!(
            (l1["tagged_ft"].as_f64(), l1["sheathed_ft"].as_f64(), l1["holdowns"].as_u64(), l1["holdowns_tagged"].as_u64()),
            (Some(20.0), Some(20.0), Some(4), Some(4))
        );
    }

    /// A body's box: least and most x, y, z.
    fn box_of(e: &cadaddy_doc::Entity) -> Option<([f64; 3], [f64; 3])> {
        let EntityKind::Mesh(m) = &e.kind else { return None };
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for v in &m.vertices {
            for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                lo[i] = lo[i].min(c);
                hi[i] = hi[i].max(c);
            }
        }
        lo[0].is_finite().then_some((lo, hi))
    }

    /// What a level's shear wall on the line y = 0 is built with: its panels' handles and their
    /// area (sq ft, along x by up z), the pack studs at each hold-down (by the rod's x), the
    /// hold-downs' handles, and the field studs' centres along x (no pack), each once.
    struct ShearSet {
        panels: BTreeSet<Handle>,
        panel_sf: f64,
        packs: BTreeSet<Handle>,
        per_rod: Vec<usize>,
        holdowns: BTreeSet<Handle>,
        field: Vec<f64>,
    }

    fn shear_set(d: &Drawing, level: &str) -> ShearSet {
        let on_line = |e: &cadaddy_doc::Entity| box_of(e).is_some_and(|(lo, hi)| ((lo[1] + hi[1]) / 2.0).abs() < 8.0 && hi[0] - lo[0] < 200.0);
        let panels: Vec<&cadaddy_doc::Entity> = pieces(d, "sheathing", level).into_iter().filter(|e| prop(e, "shear_wall").is_some()).collect();
        let panel_sf = panels.iter().filter_map(|e| box_of(e)).map(|(lo, hi)| (hi[0] - lo[0]) * (hi[2] - lo[2]) / 144.0).sum::<f64>();
        let studs = pieces(d, "stud", level);
        let packs: Vec<&&cadaddy_doc::Entity> = studs.iter().filter(|e| prop(e, "pack").is_some()).collect();
        let hds: Vec<&cadaddy_doc::Entity> = pieces(d, "holdown", level).into_iter().filter(|e| on_line(e)).collect();
        let cx = |e: &cadaddy_doc::Entity| box_of(e).map(|(lo, hi)| (lo[0] + hi[0]) / 2.0);
        let per_rod: Vec<usize> =
            hds.iter().filter_map(|h| cx(h)).map(|x| packs.iter().filter(|p| cx(p).is_some_and(|px| (px - x).abs() < 4.0)).count()).collect();
        let mut field: Vec<f64> = studs
            .iter()
            .filter(|e| prop(e, "pack").is_none())
            .filter_map(|e| box_of(e).filter(|(lo, hi)| ((lo[1] + hi[1]) / 2.0).abs() < 6.0 && hi[0] - lo[0] < 3.0 && hi[1] - lo[1] > 3.0))
            .map(|(lo, hi)| (lo[0] + hi[0]) / 2.0)
            .collect();
        field.sort_by(f64::total_cmp);
        field.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        ShearSet {
            panels: panels.iter().map(|e| e.handle).collect(),
            panel_sf,
            packs: packs.iter().map(|e| e.handle).collect(),
            per_rod,
            holdowns: hds.iter().map(|e| e.handle).collect(),
            field,
        }
    }

    fn widest_bay(xs: &[f64]) -> f64 {
        xs.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max)
    }

    /// A 20' shear wall line SW2 on two storeys (the schedule's row: 1/2" panel one side, (3) 2x6
    /// at each hold-down, Q-3), tagged on level 1 and carried up: one wall on level 1, two 10'
    /// pieces in line on level 2; a cross wall at each end. Types P9 (2x6, a board each side),
    /// P10 (P9 and a 5/8" type X board more on side 1) and P11 (P9 with structural sheathing on
    /// side 1). Built; the walls: level 1's, level 2's first and second piece.
    fn retype_building() -> (Drawing, BuildingSpec, [Handle; 3]) {
        let r = Rules::default();
        let (mut docs, _) = read_sheets(&[("S-7".into(), schedule_texts())], &r);
        let tag = |level: &str, mark: &str, x: f64, y: f64| Tag { level: level.into(), mark: mark.into(), at: [x, y], sheet: "S-2".into() };
        docs.tags.push(tag("Level 1", "SW2", 110.0, 14.0));
        docs.holdowns.extend([tag("Level 1", "Q-3", 2.0, -16.0), tag("Level 1", "Q-3", 238.0, -16.0)]);
        let mut d = Drawing::default();
        let one = wall_el(&mut d, "Level 1", Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0), 0.0);
        let two_a = wall_el(&mut d, "Level 2", Vec2::new(0.0, 0.0), Vec2::new(120.0, 0.0), 130.0);
        let two_b = wall_el(&mut d, "Level 2", Vec2::new(120.0, 0.0), Vec2::new(240.0, 0.0), 130.0);
        for (level, z) in [("Level 1", 0.0), ("Level 2", 130.0)] {
            wall_el(&mut d, level, Vec2::new(-3.25, -60.0), Vec2::new(-3.25, 60.0), z);
            wall_el(&mut d, level, Vec2::new(243.25, -60.0), Vec2::new(243.25, 60.0), z);
        }
        let variant = |name: &str, layer: (&str, f64, &str)| {
            let mut t = wood_2x6();
            t.name = name.into();
            t.thickness_in += layer.1;
            if let Some(a) = t.assembly.as_mut() {
                a.tag = name.into();
                a.source = format!("sample legend, mark {name}");
                let mut extra = a.layers.first().cloned().unwrap_or_default();
                extra.material = layer.0.into();
                extra.thickness_in = layer.1;
                extra.category = layer.2.into();
                a.layers.insert(0, extra);
            }
            t
        };
        let p10 = variant("P10", ("5/8\" type X gypsum board", 0.625, "board"));
        let p11 = variant("P11", ("1/2\" wood structural panel sheathing", 0.5, "sheathing"));
        let mut sp = BuildingSpec { units_per_foot: 12.0, wall_types: vec![wood_2x6(), p10, p11], ..BuildingSpec::default() };
        docs.store(&mut sp);
        build(&mut d, &sp, None);
        (d, sp, [one, two_a, two_b])
    }

    /// The walls' type set as a property (as `bim.props.set` stores it); the walls to re-lay.
    fn retype(d: &mut Drawing, walls: &[Handle], ty: &str) -> BTreeMap<Handle, String> {
        let mut out = BTreeMap::new();
        for h in walls {
            let _ = d.modify_entity(*h, |e| {
                let mut ps = props::read(&e.common.xdata);
                ps.set("type", Prop::new(ty, Source::user()));
                e.common.xdata = props::write(&e.common.xdata, &ps).into();
            });
            out.insert(*h, ty.to_string());
        }
        out
    }

    /// Q6925: a shear wall retyped (its type property set) to another 2x6 type with one more
    /// board layer keeps the shear wall schedule's pieces as they are: the same sheathing panels
    /// (handles, area), the (3) 2x6 pack at each hold-down, the hold-downs. Only the old type's
    /// layers are laid again: the new board is there. The piece of the level 2 line beside the
    /// retyped one is laid again with it (the joint is framed by both), so no stud bay at the
    /// boundary is wider than the type's 16" o.c. plus 3".
    #[test]
    fn a_retyped_shear_wall_keeps_its_schedule_pieces() {
        let (mut d, sp, [one, two_a, _]) = retype_building();
        let before = [shear_set(&d, "Level 1"), shear_set(&d, "Level 2")];
        for b in &before {
            assert!(b.panels.len() >= 10 && b.per_rod == vec![3, 3] && b.holdowns.len() == 2, "{:?} {:?}", b.per_rod, b.holdowns);
        }
        let walls = retype(&mut d, &[one, two_a], "P10");
        let out = super::super::relay_walls(&mut d, &sp, &walls);
        eprintln!("{out}");
        let after = [shear_set(&d, "Level 1"), shear_set(&d, "Level 2")];
        for (b, a) in before.iter().zip(&after) {
            assert_eq!(a.panels, b.panels, "the same shear panels stay: {out}");
            assert!((a.panel_sf - b.panel_sf).abs() < 0.01, "their area: {} vs {}", a.panel_sf, b.panel_sf);
            assert_eq!((&a.packs, &a.per_rod), (&b.packs, &b.per_rod), "the stud packs at each rod stay: {out}");
            assert_eq!(a.holdowns, b.holdowns, "the hold-downs stay");
            assert!(widest_bay(&a.field) <= 16.0 + 3.0 + 0.01, "no stud bay wider than the o.c. plus 3\": {:?}", a.field);
        }
        assert_eq!(out["wallsBeside"], 1, "level 2's other piece is laid again with the retyped one: {out}");
        assert_eq!(out["otherSources"]["conflicts"], 0, "{out}");
        assert!(out["otherSources"]["kept"].as_u64().unwrap_or(0) >= 30, "{out}");
        // The board layers are the new type's.
        let items: Vec<String> =
            d.model.iter().filter(|e| prop(e, "host").as_deref() == Some(&one.hex()[..])).filter_map(|e| prop(e, "item")).collect();
        assert!(items.iter().any(|i| i.to_ascii_lowercase().contains("type x")), "{items:?}");
        // Retyped back: as built again.
        let walls = retype(&mut d, &[one, two_a], "P9");
        super::super::relay_walls(&mut d, &sp, &walls);
        let back = [shear_set(&d, "Level 1"), shear_set(&d, "Level 2")];
        for (b, a) in before.iter().zip(&back) {
            assert_eq!((&a.panels, &a.packs, &a.holdowns), (&b.panels, &b.packs, &b.holdowns));
        }
    }

    /// Q6925: what the new layout can't lay again stays, reported. A piece a person placed on the
    /// wall stays as it is; the shear pieces stay when the documents' tags are gone from the spec
    /// at the retype (the layout no longer places them) and are listed as conflicts, never
    /// removed silently.
    #[test]
    fn a_retype_keeps_what_its_layout_cannot_lay_again_and_reports_it() {
        let (mut d, mut sp, [one, ..]) = retype_building();
        // A block a person placed on the wall: a copy of one of its studs, renamed.
        let stud = pieces(&d, "stud", "Level 1")
            .into_iter()
            .find(|e| prop(e, "host").as_deref() == Some(&one.hex()[..]) && prop(e, "pack").is_none())
            .cloned()
            .expect("a field stud");
        let mut x: Vec<RawTag> = stud.common.xdata.to_vec();
        let app = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::super::super::wallgen::APP)).unwrap_or(0);
        let end = x.iter().skip(app + 1).position(|t| t.code == 1001).map_or(x.len(), |n| app + 1 + n);
        x.insert(end, RawTag { code: 1000, value: "hand:copy".into() });
        let mut ps = props::read(&x);
        ps.set("item", Prop::new("2x6 flat blocking, by hand", Source::computed()));
        let xd = props::write(&x, &ps);
        let hand = d.add(&Space::Model, Common { xdata: xd.into(), ..stud.common.clone() }, stud.kind.clone()).unwrap_or_default();
        let before = shear_set(&d, "Level 1");
        Docs::default().store(&mut sp);
        let walls = retype(&mut d, &[one], "P10");
        let out = super::super::relay_walls(&mut d, &sp, &walls);
        let after = shear_set(&d, "Level 1");
        assert!(d.model.get(hand).is_some(), "the hand-placed piece stays: {out}");
        assert_eq!((&after.panels, &after.packs, &after.holdowns), (&before.panels, &before.packs, &before.holdowns), "{out}");
        let n = before.panels.len() + before.packs.len() + before.holdowns.len();
        let conflicts = out["otherSources"]["conflicts"].as_u64().unwrap_or(0) as usize;
        assert!(conflicts >= n, "every shear piece the layout no longer lays is reported: {conflicts} of {n}: {out}");
        assert!(out["otherSources"]["handPlacedKept"].as_u64() >= Some(1), "{out}");
        let listed: Vec<String> =
            out["otherSources"]["conflictHandles"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        assert!(before.panels.iter().all(|h| listed.contains(&h.hex())), "the panels are listed by handle: {out}");
    }

    /// Q6925: a new type that sheathes the shear wall's face itself truly conflicts with the
    /// schedule's panels there: they stay, reported (count and handles), and the type's own
    /// sheathing is laid.
    #[test]
    fn a_retype_that_sheathes_the_shear_face_reports_the_panels_it_meets() {
        let (mut d, sp, [one, ..]) = retype_building();
        let before = shear_set(&d, "Level 1");
        let walls = retype(&mut d, &[one], "P11");
        let out = super::super::relay_walls(&mut d, &sp, &walls);
        let after = shear_set(&d, "Level 1");
        assert!(after.panels.is_superset(&before.panels), "the schedule's panels stay: {out}");
        assert_eq!((&after.packs, &after.holdowns), (&before.packs, &before.holdowns));
        let listed: Vec<String> =
            out["otherSources"]["conflictHandles"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        assert!(!listed.is_empty() && before.panels.iter().all(|h| listed.contains(&h.hex())), "the panels the type's sheathing meets: {out}");
        assert!(listed.iter().all(|h| before.panels.iter().any(|p| p.hex() == *h)), "only them: {out}");
    }

    #[test]
    fn the_documents_shear_walls_keep_in_the_spec() {
        let r = Rules::default();
        let (mut docs, _) = read_sheets(&[("S-7".into(), schedule_texts())], &r);
        docs.tags.push(Tag { level: "Level 1".into(), mark: "SW2".into(), at: [10.0, 20.0], sheet: "S-7".into() });
        let mut sp = BuildingSpec::default();
        docs.store(&mut sp);
        assert_eq!(Docs::of(&sp), docs);
        Docs::default().store(&mut sp);
        assert!(Docs::of(&sp).is_empty() && sp.trades.get("shear").is_none());
    }
}
