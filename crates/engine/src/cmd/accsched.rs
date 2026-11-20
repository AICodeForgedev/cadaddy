//! Toilet accessory, toilet partition, countertop and casework schedules read off a PDF set
//! (Q6798): the tables an architect prints for a restroom's accessories (`ACCESSORY SCHEDULE`,
//! `TOILET ACCESSORIES`, an interior elevation sheet's `EQUIPMENT KEY`, the accessories part of a
//! restroom fixture schedule), its partitions, and the countertops and casework (`COUNTERTOP /
//! MILLWORK SCHEDULE`). Each row is its mark and its words as printed (description, maker and
//! model, remarks), with the quantity a QTY column gives and the mounting height its words name
//! (`MOUNTED AT 48" AFF`, `BOTTOM OF REFLECTIVE SURFACE AT 40" MAX A.F.F.`).
//!
//! A table is read by where its words are printed, grid or no grid:
//! - its marks are the short codes (`XA-1`, `RQ-12`, `A`, `7`) down one column under its title,
//!   the column under its mark heading where it prints a header (`MARK`, `TAG`, `ID`), else the
//!   column most of the short codes by the title's start stand in (a key of numbers has no
//!   header);
//! - a row is the words level with its mark and the lines under it, half way to the next mark;
//! - it reaches right to its header's last heading (never into the next table's `MARK` column),
//!   or, with no header, to the first clear band down its rows (the gap between two tables);
//! - it ends at a long gap between marks or the next table's title under it.
//!
//! Which trade a row is (an accessory, a toilet partition, a countertop, casework) is told by its
//! words ([`trade_of`]); a row that says it isn't used (`NOT APPLICABLE`) is kept with `not_used`
//! so the reader can say it was read and left out. The words are rule data
//! ([`cadaddy_mepfix::wordrules`]: `accessories.*`); the accessory kinds are the trade atoms' own
//! (`specialties.accessory_kinds`). No job's marks or names are here.
//!
//! `accessories.read` reads the open sheet's tables (a PDF page imported), for a look at what a
//! set prints before a job builds it.

use super::*;
use crate::{Result, Session};
use cadaddy_mepfix::sheet_facts::{self, TextItem};
use cadaddy_mepfix::wordrules;
use serde_json::{Value, json};

/// Tables read on one sheet, at most; rows of one table, at most (hostile files).
const MAX_TABLES: usize = 24;
const MAX_ROWS: usize = 400;
/// A title has at most this many words.
const MAX_TITLE_WORDS: usize = 7;
/// A mark has at most this many characters.
const MAX_MARK_CHARS: usize = 8;
/// A heading has at most this many words.
const MAX_HEADING_WORDS: usize = 4;
/// A table's header is within this many title heights under its title.
const HEADER_UNDER_H: f64 = 6.0;
/// A header's mark heading is within this many title heights of the title's middle (a title
/// centred over a wide table).
const HEADER_REACH_H: f64 = 40.0;
/// A key heading this many letter heights or less left of another's start is the same table's
/// first column.
const KEY_STEP_H: f64 = 8.0;
/// Headings further apart than this many letter heights are two tables'.
const PAST_LAST_HEADING_H: f64 = 30.0;
/// A cell starts at most this many letter heights past its last heading's end.
const LAST_HEADING_REACH_H: f64 = 1.5;
/// A table's rows are looked for this many title heights under its title, at most.
const TABLE_DEPTH_H: f64 = 150.0;
/// With no header, its marks start this many title heights left of its title's start, or right
/// of it, at most (a title centred over its table).
const MARK_LEFT_H: f64 = 30.0;
const MARK_RIGHT_H: f64 = 10.0;
/// Marks of one column start within this many letter heights of each other.
const COLUMN_SLACK_H: f64 = 1.0;
/// Marks this many letter heights apart, nothing between, end a table.
const ROW_GAP_H: f64 = 6.0;
/// The last row's lines reach this many letter heights under its mark.
const LAST_ROW_REACH_H: f64 = 2.5;
/// With no header, a clear band this many letter heights wide down its rows ends a table (two
/// tables side by side).
const CLEAR_BAND_H: f64 = 12.0;
/// A table reaches this many title heights right of its marks, at most.
const TABLE_WIDTH_H: f64 = 120.0;
/// A letter's width, in letter heights, as the clear band is measured (a narrow letter: a row's
/// words read shorter than they print, never across the band between two tables).
const LETTER_WIDTH: f64 = 0.55;
/// A height its words name is this many inches at most (a mounting height above the floor).
const MAX_HEIGHT_IN: f64 = 120.0;

/// The trade a row belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Trade {
    /// A toilet accessory (a grab bar, a dispenser, a mirror, a hook): the trade atoms' kinds.
    Accessory,
    /// Toilet partitions and urinal screens.
    Partition,
    Countertop,
    Casework,
}

impl Trade {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Trade::Accessory => "accessory",
            Trade::Partition => "partition",
            Trade::Countertop => "countertop",
            Trade::Casework => "casework",
        }
    }
}

/// One row of a schedule as printed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Row {
    pub mark: String,
    /// Its words beside the mark, top down and left to right, one space between.
    pub words: String,
    /// What its QTY column gives.
    pub qty: Option<f64>,
    /// A mounting height its words name, inches above the floor.
    pub height_in: Option<f64>,
    /// Its words say it isn't used (`NOT APPLICABLE`).
    pub not_used: bool,
    pub sheet: String,
    /// The table's title as printed.
    pub title: String,
    /// The room its sheet's titles name (`INTERIOR ELEVATIONS (KITCHEN)`), for a countertop's or
    /// casework's row: the caller's ([`room_named`]).
    pub room: String,
}

impl Row {
    /// Where it was read: `<sheet> <title>`.
    pub(crate) fn source(&self) -> String {
        format!("{} {}", self.sheet, self.title).trim().to_string()
    }
}

fn norm(v: &str) -> String {
    v.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

/// Its words padded with spaces, punctuation as spaces: whole words and phrases are found with
/// `contains(" WORD ")`.
fn padded(t: &str) -> String {
    format!(" {} ", t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
}

fn names(p: &str, words: &[&str]) -> bool {
    words.iter().any(|w| {
        let w = padded(w);
        !w.trim().is_empty() && p.contains(&w)
    })
}

/// Whether a text is one of these tables' titles: a few words holding one of the rule data's.
pub(crate) fn is_title(v: &str) -> bool {
    let u = norm(v);
    u.split_whitespace().count() <= MAX_TITLE_WORDS
        && wordrules::words("accessories.table_titles").iter().any(|t| u.contains(t))
        && !names(&padded(&u), wordrules::words("accessories.not_title_words"))
}

/// Whether a text is another table's or note block's title.
fn other_title(v: &str) -> bool {
    let u = norm(v);
    u.split_whitespace().count() <= MAX_TITLE_WORDS
        && (is_title(v) || wordrules::words("accessories.other_title_words").iter().any(|w| u.split_whitespace().any(|x| x == *w)))
}

/// Whether a heading is one of `list` (as printed, or with its `:` dropped: `#:`, `TAG:`).
fn heading_of(v: &str, list: &[&str]) -> bool {
    let u = norm(v);
    let bare = u.trim_end_matches(':').trim_end();
    list.iter().any(|w| u == *w || bare == *w)
}

fn mark_heading(v: &str) -> bool {
    heading_of(v, wordrules::words("accessories.mark_headings"))
}

fn qty_heading(v: &str) -> bool {
    heading_of(v, wordrules::words("accessories.qty_headings"))
}

/// A mark: one short word, a letter or digit in it, no measure (`XA-1`, `RQ-12`, `ZP-03`, `A`,
/// `7`), and no heading's word.
pub(crate) fn mark_like(v: &str) -> bool {
    let v = v.trim();
    let n = v.chars().count();
    (1..=MAX_MARK_CHARS).contains(&n)
        && !v.contains(char::is_whitespace)
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '/'))
        && v.chars().any(|c| c.is_ascii_alphanumeric())
        && (n <= 2 || v.chars().any(|c| c.is_ascii_digit()))
        && !mark_heading(v)
        && !qty_heading(v)
}

/// A text in a mark column as its mark and the words run on after it: a mark alone, or a mark
/// with a digit in it followed by words (a print's import runs a row's mark and its first cell
/// together: `XA-10 SOAP DISPENSER`).
fn mark_of(v: &str) -> Option<(String, String)> {
    let v = v.trim();
    if mark_like(v) {
        return Some((v.to_string(), String::new()));
    }
    let (first, rest) = v.split_once(char::is_whitespace)?;
    (mark_like(first) && first.chars().any(|c| c.is_ascii_digit()) && first.chars().any(|c| c.is_ascii_alphabetic()) && !rest.trim().is_empty())
        .then(|| (first.to_string(), rest.trim().to_string()))
}

/// The trade a row's words name (the accessory kinds' words `accessory_words`, the trade atoms'):
/// a toilet partition, a countertop, casework, else an accessory; none when they name none.
pub(crate) fn trade_of(words: &str, accessory_words: &[String]) -> Option<Trade> {
    // Its words, and each one's plural's `S` dropped (`HAND DRYERS` names a hand dryer).
    let p = padded(words);
    let p = format!("{p}{}", singular(&p));
    if names(&p, wordrules::words("accessories.partition_words")) {
        return Some(Trade::Partition);
    }
    let acc: Vec<&str> = accessory_words.iter().map(String::as_str).collect();
    if names(&p, &acc) {
        return Some(Trade::Accessory);
    }
    if names(&p, wordrules::words("accessories.countertop_words")) {
        return Some(Trade::Countertop);
    }
    if names(&p, wordrules::words("accessories.casework_words")) {
        return Some(Trade::Casework);
    }
    None
}

/// Padded words with each plural's `S` dropped (`DRYERS` → `DRYER`; short words and `SS` kept).
pub(crate) fn singular(padded: &str) -> String {
    let w: Vec<&str> = padded
        .split_whitespace()
        .map(|w| if w.len() > 3 && w.ends_with('S') && !w.ends_with("SS") { w.get(..w.len() - 1).unwrap_or(w) } else { w })
        .collect();
    format!("{} ", w.join(" "))
}

/// Whether a row's words say it isn't used.
fn not_used(words: &str) -> bool {
    names(&padded(words), wordrules::words("accessories.not_used_words"))
}

/// A mounting height its words name, inches above the floor: a measure in inches (`48"`,
/// `3'-4"`) with the floor words after it within a few words (`AT 48" AFF`, `40" MAX A.F.F.`) or
/// the part of it it is measured to (`36" TO TOP`, `40" TO BOTTOM`).
pub(crate) fn height_in(words: &str) -> Option<f64> {
    mounting(words).map(|(h, _)| h)
}

/// [`height_in`] and the part of the piece it is measured to (`top`, `bottom`, `centre`), when
/// its words say.
pub(crate) fn mounting(words: &str) -> Option<(f64, Option<&'static str>)> {
    let toks: Vec<String> = words.split_whitespace().map(|w| w.to_ascii_uppercase()).collect();
    let letters = |t: &str| t.chars().filter(char::is_ascii_alphabetic).collect::<String>();
    let floor = |t: &str| {
        let s = letters(t);
        matches!(s.as_str(), "AFF" | "AFG" | "ABOVE") || s.starts_with("AFF")
    };
    let datum = |t: &str| match letters(t).as_str() {
        "TOP" => Some("top"),
        "BOTTOM" | "BOT" => Some("bottom"),
        "CENTER" | "CENTRE" | "CL" => Some("centre"),
        _ => None,
    };
    for (i, t) in toks.iter().enumerate() {
        let Some(v) = inches(t) else { continue };
        if !(v > 0.0 && v <= MAX_HEIGHT_IN) {
            continue;
        }
        let after: Vec<&String> = toks.iter().skip(i + 1).take(5).collect();
        let to = after.windows(2).find_map(|w| (letters(w.first()?.as_str()) == "TO").then(|| datum(w.get(1)?.as_str())).flatten());
        if after.iter().take(4).any(|x| floor(x)) || to.is_some() {
            return Some((v, to));
        }
    }
    None
}

/// A measure in inches as printed (`48"`, `40"`, `3'-4"`, `3'`); none for a plain number.
fn inches(t: &str) -> Option<f64> {
    let t = t.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '"' && c != '\'' && c != '-');
    if let Some((ft, rest)) = t.split_once('\'') {
        let f: f64 = ft.parse().ok()?;
        let rest = rest.trim_start_matches('-').trim_end_matches('"');
        let i: f64 = if rest.is_empty() { 0.0 } else { rest.parse().ok()? };
        return Some(f * 12.0 + i);
    }
    let i = t.strip_suffix('"')?;
    i.parse().ok()
}

fn width(t: &TextItem, letter: f64) -> f64 {
    letter * t.height.max(0.0) * t.value.trim().chars().count() as f64
}

fn level(t: &TextItem) -> bool {
    t.rotation.abs() < 0.05 && t.height.is_finite() && t.height > 0.0 && t.at.is_finite()
}

/// A table's header: its mark heading, its right edge, the QTY column's span (if one) and the
/// end of the mark column.
struct Header<'a> {
    head: &'a TextItem,
    right: f64,
    mark_end: f64,
    qty: Option<(f64, f64)>,
}

/// The header under the title `t`: the line under it holding a mark heading, nearest the title.
fn header<'a>(texts: &'a [TextItem], t: &TextItem) -> Option<Header<'a>> {
    let h = t.height;
    let centre = |x: &TextItem| x.at.x + 0.5 * width(x, 0.72);
    let t_mid = centre(t);
    let keyed = |x: &&TextItem| x.value.split_whitespace().count() <= 3 && x.value.split_whitespace().next().is_some_and(mark_heading);
    let nearest = texts
        .iter()
        .filter(|x| level(x))
        .filter(|x| x.at.y < t.at.y - 0.2 * h && x.at.y > t.at.y - HEADER_UNDER_H * h && (centre(x) - t_mid).abs() < HEADER_REACH_H * h)
        .filter(keyed)
        .max_by(|a, b| a.at.y.total_cmp(&b.at.y).then_with(|| (centre(b) - t_mid).abs().total_cmp(&(centre(a) - t_mid).abs())))?;
    // The table's first key column: another key heading just left of it on its line (`#:` left
    // of `TYPE:`, `MARK` left of `ITEM`), never the next table's (further off).
    let mut head = nearest;
    while let Some(l) = texts
        .iter()
        .filter(|x| level(x) && keyed(x) && (x.at.y - head.at.y).abs() < 0.6 * head.height)
        .filter(|x| x.at.x < head.at.x && head.at.x - (x.at.x + width(x, 0.72)) < KEY_STEP_H * head.height)
        .max_by(|a, b| a.at.x.total_cmp(&b.at.x))
    {
        head = l;
    }
    let hh = head.height;
    let mut line: Vec<&TextItem> = texts
        .iter()
        .filter(|x| level(x))
        .filter(|x| (x.at.y - head.at.y).abs() < 0.6 * hh && x.at.x >= head.at.x - 0.5 * hh)
        .filter(|x| x.value.split_whitespace().count() <= MAX_HEADING_WORDS && (x.height - hh).abs() < 0.3 * hh)
        .collect();
    line.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let mut cols: Vec<&TextItem> = Vec::new();
    let mut right = f64::INFINITY;
    for x in line {
        if !std::ptr::eq(x, head) && mark_heading(&x.value) && x.at.x > head.at.x + width(head, 0.72) && !cols.is_empty() {
            // A second mark heading past this table's own: the next table's (two side by side),
            // unless it is this table's second key column (`ID`, `TAG`): only then is it within
            // a heading's reach of the first.
            if x.at.x > head.at.x + width(head, 0.72) + 6.0 * hh {
                right = x.at.x - hh;
                break;
            }
        }
        if let Some(last) = cols.last()
            && x.at.x > last.at.x + width(last, 0.72) + PAST_LAST_HEADING_H * hh
        {
            break;
        }
        cols.push(x);
    }
    let last = cols.last()?;
    let right = right.min(last.at.x + width(last, 0.72) + LAST_HEADING_REACH_H * hh);
    // The mark column ends where the next heading starts (cells start under their heading).
    let mark_end = cols.iter().find(|x| x.at.x > head.at.x + 0.5 * hh && !mark_heading(&x.value)).map_or(head.at.x + 6.0 * hh, |x| x.at.x - 0.3 * hh);
    let mut qty = cols.iter().position(|x| qty_heading(&x.value)).and_then(|i| {
        let q = cols.get(i)?;
        let end = cols.get(i + 1).map_or(q.at.x + width(q, 0.72) + hh, |n| n.at.x - 0.3 * hh);
        Some((q.at.x - 1.5 * hh, end))
    });
    // The mark and QTY headings run together in one text (`TAG Count`, a print's import): the
    // QTY column starts where its word does.
    let mut mark_end = mark_end;
    let words: Vec<&str> = head.value.split_whitespace().collect();
    if qty.is_none()
        && let Some(i) = words.iter().position(|w| qty_heading(w))
    {
        let before: usize = words.iter().take(i).map(|w| w.chars().count() + 1).sum();
        let start = head.at.x + 0.6 * hh * before as f64;
        let end = cols.iter().find(|x| x.at.x > head.at.x + 0.5 * hh).map_or(start + 6.0 * hh, |n| n.at.x - 0.3 * hh);
        qty = Some((start - 0.5 * hh, end));
        mark_end = mark_end.min(start - 0.5 * hh);
    }
    Some(Header { head, right, mark_end, qty })
}

/// The tables on one sheet (`texts` its texts, `sheet` its number), every row.
pub(crate) fn read_sheet(texts: &[TextItem], sheet: &str) -> Vec<Row> {
    let titles: Vec<&TextItem> = texts.iter().filter(|t| level(t) && is_title(&t.value)).take(MAX_TABLES).collect();
    let mut out: Vec<Row> = Vec::new();
    for t in titles {
        for r in read_table(texts, t, sheet) {
            // A table read twice (two titles over it): its rows once.
            if !out.iter().any(|o| o.sheet == r.sheet && o.mark.eq_ignore_ascii_case(&r.mark) && o.words == r.words) {
                out.push(r);
            }
        }
    }
    out
}

/// The table under the title `t`.
fn read_table(texts: &[TextItem], t: &TextItem, sheet: &str) -> Vec<Row> {
    let h = t.height;
    let hd = header(texts, t);
    let top = hd.as_ref().map_or(t.at.y - 0.3 * h, |x| x.head.at.y - 0.4 * x.head.height);
    let (left, mark_right) = match &hd {
        Some(x) => (x.head.at.x - 1.5 * x.head.height, x.mark_end),
        None => (t.at.x - MARK_LEFT_H * h, t.at.x + MARK_RIGHT_H * h),
    };
    // Under the title (or its header), down to the next title in its columns.
    let under: Vec<&TextItem> = texts
        .iter()
        .filter(|x| level(x) && !std::ptr::eq(*x, t))
        .filter(|x| x.at.y < top && x.at.y > t.at.y - TABLE_DEPTH_H * h && x.at.x >= left - 2.0 * h && x.at.x < t.at.x + TABLE_WIDTH_H * h)
        .collect();
    let floor = under
        .iter()
        .filter(|x| x.at.x < mark_right + 20.0 * h && other_title(&x.value) && !mark_like(&x.value))
        .map(|x| x.at.y)
        .max_by(f64::total_cmp)
        .unwrap_or(f64::NEG_INFINITY);
    let under: Vec<&TextItem> = under.into_iter().filter(|x| x.at.y > floor + 0.2 * h).collect();
    // The marks: in the header's mark column, else the column most short codes stand in.
    let cands: Vec<&TextItem> = under.iter().copied().filter(|x| x.at.x >= left && x.at.x < mark_right && mark_of(&x.value).is_some()).collect();
    let column: Vec<&TextItem> = if hd.is_some() {
        cands
    } else {
        let mut xs: Vec<&TextItem> = cands.clone();
        xs.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        let mut best: Vec<&TextItem> = Vec::new();
        for (i, a) in xs.iter().enumerate() {
            let group: Vec<&TextItem> = xs.iter().skip(i).copied().take_while(|b| b.at.x - a.at.x <= COLUMN_SLACK_H * a.height).collect();
            if group.len() > best.len() {
                best = group;
            }
        }
        best
    };
    let mut marks = column;
    marks.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
    let mut kept: Vec<&TextItem> = Vec::new();
    for m in marks {
        if let Some(p) = kept.last()
            && p.at.y - m.at.y > ROW_GAP_H * p.height
        {
            break;
        }
        kept.push(m);
        if kept.len() >= MAX_ROWS {
            break;
        }
    }
    let Some(first) = kept.first() else { return Vec::new() };
    let hh = first.height;
    let lowest = kept.last().map_or(first.at.y, |m| m.at.y) - LAST_ROW_REACH_H * hh;
    // The right edge: the header's, else the first clear band down the rows.
    let right = match &hd {
        Some(x) => x.right,
        None => {
            let mark_x = kept.iter().map(|m| m.at.x).fold(f64::INFINITY, f64::min);
            let mut spans: Vec<(f64, f64)> = under
                .iter()
                .filter(|x| x.at.y <= first.at.y + 0.6 * hh && x.at.y >= lowest && x.at.x >= mark_x - 0.5 * hh)
                .map(|x| (x.at.x, x.at.x + width(x, LETTER_WIDTH)))
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut end = kept.iter().map(|m| m.at.x + width(m, LETTER_WIDTH)).fold(mark_x, f64::max);
            let mut right = mark_x + TABLE_WIDTH_H * h;
            for (a, b) in spans {
                if a > end + CLEAR_BAND_H * hh {
                    right = a;
                    break;
                }
                end = end.max(b);
            }
            right
        }
    };
    let title = t.value.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = Vec::new();
    for (i, m) in kept.iter().enumerate() {
        let up = if i == 0 { m.at.y + 0.6 * hh } else { kept.get(i - 1).map_or(m.at.y + 0.6 * hh, |p| (p.at.y + m.at.y) / 2.0) };
        let down = kept.get(i + 1).map_or(m.at.y - LAST_ROW_REACH_H * hh, |n| (n.at.y + m.at.y) / 2.0);
        let mut cells: Vec<&TextItem> = under
            .iter()
            .copied()
            .filter(|x| !std::ptr::eq(*x, *m) && x.at.y < up && x.at.y > down && x.at.x >= m.at.x - 0.5 * hh && x.at.x < right)
            .filter(|x| !kept.iter().any(|k| std::ptr::eq(*k, *x)))
            .collect();
        cells.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
        // The QTY: the number a cell starting in its column begins with (a print's import may run
        // the count and the description together: `1 42" GRAB BAR`); that number is no word.
        let mut qty: Option<f64> = None;
        let mut parts: Vec<String> = Vec::new();
        for c in &cells {
            let v = c.value.trim();
            let in_qty = hd.as_ref().and_then(|x| x.qty).is_some_and(|(a, b)| c.at.x >= a && c.at.x < b);
            if in_qty && qty.is_none() {
                let (first, rest) = v.split_once(char::is_whitespace).unwrap_or((v, ""));
                if let Ok(q) = first.parse::<f64>()
                    && q.is_finite()
                    && q >= 0.0
                {
                    qty = Some(q);
                    if !rest.trim().is_empty() {
                        parts.push(rest.trim().to_string());
                    }
                    continue;
                }
            }
            if !v.is_empty() {
                parts.push(v.to_string());
            }
        }
        let words = parts.join(" ");
        // A mark run together with its row's first words (`XA-10 SOAP DISPENSER`): those first.
        let (mark, lead) = mark_of(&m.value).unwrap_or_default();
        let words = [lead, words].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            continue;
        }
        out.push(Row {
            mark,
            height_in: height_in(&words),
            not_used: not_used(&words),
            words: words.split_whitespace().collect::<Vec<_>>().join(" "),
            qty,
            sheet: sheet.to_string(),
            title: title.clone(),
            room: String::new(),
        });
    }
    out
}

/// A title's most words (a sheet's or a view's: `INTERIOR ELEVATIONS (KITCHEN)`, `ELEVATION AT
/// SINK`) where a room's name is looked for.
const MAX_ROOM_TITLE_WORDS: usize = 4;

/// The room of `names` a sheet's short titles name most often (its sheet title's `(KITCHEN)`, its
/// views' `KITCHEN NORTH`), the first on a tie; none when no title names one. A name is a whole
/// word or words of the title.
pub(crate) fn room_named(texts: &[TextItem], names: &[String]) -> Option<String> {
    let titles: Vec<String> = texts.iter().filter(|t| t.value.split_whitespace().count() <= MAX_ROOM_TITLE_WORDS).map(|t| padded(&t.value)).collect();
    let mut best: Option<(usize, &String)> = None;
    for n in names {
        let p = padded(n);
        if p.trim().chars().count() < 3 {
            continue;
        }
        let hits = titles.iter().filter(|t| t.contains(&p)).count();
        if hits > 0 && best.is_none_or(|(b, _)| hits > b) {
            best = Some((hits, n));
        }
    }
    best.map(|(_, n)| n.clone())
}

/// What [`keep`] read and kept.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub rows: Vec<(Row, Trade)>,
    /// Rows of no trade here (a lavatory in a restroom fixture schedule), as printed.
    pub other: Vec<String>,
    pub not_used: Vec<String>,
    /// Rows printed again on another sheet (one table on two sheets): kept once.
    pub twice: usize,
    pub kept: usize,
}

impl Kept {
    pub(crate) fn count(&self, t: Trade) -> usize {
        self.rows.iter().filter(|(_, x)| *x == t).count()
    }

    pub(crate) fn report(&self, sheets: &[&str]) -> Value {
        json!({
            "sheets": sheets,
            "accessories": self.count(Trade::Accessory),
            "partitions": self.count(Trade::Partition),
            "countertops": self.count(Trade::Countertop),
            "casework": self.count(Trade::Casework),
            "kept": self.kept,
            "not_used": self.not_used,
            "other_rows": self.other.len(),
            "printed_twice": self.twice,
            "rows": self
                .rows
                .iter()
                .map(|(r, t)| {
                    let room = if r.room.is_empty() { String::new() } else { format!(" (room {})", r.room) };
                    format!("{} {}: {} {}{room}", r.sheet, t.as_str(), r.mark, r.words.chars().take(60).collect::<String>())
                })
                .collect::<Vec<_>>(),
        })
    }
}

/// Read the tables on `sheets` (each its number and texts) and keep their rows in the spec as the
/// trades' facts ([`super::tradeatoms::store_scheduled`], the rows read before replaced): each
/// row's trade by its own words, else its table's title; a countertop's and casework's room the
/// one its sheet's titles name ([`room_named`], of the spec's rooms). A table printed on two
/// sheets is one table (its rows once); rows not used and rows of no trade here are listed.
pub(crate) fn keep(sp: &mut cadaddy_walk3d::BuildingSpec, sheets: &[(String, Vec<TextItem>)]) -> Kept {
    let acc = super::tradeatoms::accessory_words();
    let mut names: Vec<String> = sp.rooms.iter().map(|r| r.name.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty()).collect();
    names.sort();
    names.dedup();
    let mut out = Kept::default();
    for (number, texts) in sheets {
        let room = room_named(texts, &names).unwrap_or_default();
        for mut r in read_sheet(texts, number) {
            let Some(trade) = trade_of(&r.words, &acc).or_else(|| trade_of(&r.title, &acc)) else {
                out.other.push(format!("{} {}", r.mark, r.words));
                continue;
            };
            if r.not_used {
                out.not_used.push(format!("{} {}", r.mark, r.words));
                continue;
            }
            if matches!(trade, Trade::Countertop | Trade::Casework) {
                r.room = room.clone();
            }
            let same = |o: &Row| o.mark.eq_ignore_ascii_case(&r.mark) && o.words.eq_ignore_ascii_case(&r.words);
            if out.rows.iter().any(|(o, _)| same(o)) {
                out.twice += 1;
                continue;
            }
            out.rows.push((r, trade));
        }
    }
    out.kept = super::tradeatoms::store_scheduled(sp, &out.rows);
    out
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("accessories.read", "Read Accessory and Casework Schedules", run)
            .params("{sheet?: sheet number for the source (default: the title block's), apply?: bool (default false; true keeps the rows in the building spec as the specialties' facts, the rows kept before replaced: bim.atoms.build lays the accessories in the toilet rooms by their fixtures, the partitions by their stall layout, the countertops and casework in the room the sheet names)} → {sheet, rows: [{mark, words, trade: accessory|partition|countertop|casework|null, qty?, height_in?, not_used, title}], by_trade, kept?}: the toilet accessory, toilet partition, countertop and casework schedules on the open sheet (a PDF page imported), read by where their words are printed"),
    ]
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let d = s.doc()?;
    let texts = sheet_facts::texts_with_tags(d);
    let sheet = p
        .get("sheet")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .or_else(|| sheet_facts::identify_sheet(&texts).map(|i| i.number).filter(|n| !n.is_empty()))
        .unwrap_or_default();
    let rows = read_sheet(&texts, &sheet);
    let acc = super::tradeatoms::accessory_words();
    let mut by: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let list: Vec<Value> = rows
        .iter()
        .map(|r| {
            let trade = trade_of(&r.words, &acc).or_else(|| trade_of(&r.title, &acc));
            *by.entry(trade.map_or("none", Trade::as_str)).or_insert(0) += 1;
            let mut j = json!({"mark": r.mark, "words": r.words, "trade": trade.map(Trade::as_str), "not_used": r.not_used, "title": r.title});
            if let Some(q) = r.qty {
                j["qty"] = json!(q);
            }
            if let Some(h) = r.height_in {
                j["height_in"] = json!(h);
            }
            j
        })
        .collect();
    let mut out = json!({"sheet": sheet, "rows": list, "by_trade": by});
    if p.get("apply").and_then(Value::as_bool).unwrap_or(false) {
        let (mut sp, _) = super::bspec::current(s, "accessories.read")?;
        let kept = keep(&mut sp, &[(sheet.clone(), texts)]);
        out["kept"] = kept.report(&[sheet.as_str()]);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(out)
}

#[cfg(test)]
#[path = "accsched_tests.rs"]
mod tests;
