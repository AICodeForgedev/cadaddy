//! Door and window schedules: `schedules.read` finds them on the sheets — TABLE objects, or grids
//! of text under a header row with a MARK column — and reads each row's mark, width and height
//! (or a size: `3'-0" x 7'-0"`, `36x84`, the door code `3070`), type, frame, fire rating,
//! hardware set, sill and head. It finds the tags on the plans (a mark inside a small circle or
//! outline) and flags tags with no schedule row and rows with no tag. `apply: true` keeps the rows
//! and tags in the building spec, where WALLGEN sizes each tagged opening (its width, its head
//! and sill) from its row.
//!
//! What a sheet's frame holds is never a schedule or a tag: the title block and the border strip
//! (the job's sheets, else the drawing's own frame) are left out before tables are found. A
//! column of marks is headed by a mark heading (`MARK`, `DOOR NO.`), never by a title-block
//! field (`PROJECT NO.`); a row needs a mark in that column that fits the schedule's marks (one
//! short code) and something read beside it; a table titled as another schedule (finishes,
//! columns, fixtures) is not a door or window schedule.

use cadaddy_doc::{Drawing, Entity, EntityKind, Handle};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::key;
use cadaddy_walk3d::{FamilyKind, OpeningTag, ScheduleRow};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

use super::bspec::{current, plan_objects};
use super::perceive::{feet_inches, texts, units_per_inch};
use super::*;
use crate::{Result, Session};
use cadaddy_mepfix::wordrules;

/// Rows and tags read, at most (hostile drawings).
const MAX_ROWS: usize = 5_000;
/// Sheets read from the parameters or the job, at most.
const MAX_SHEETS: usize = 5_000;
/// The longest mark (characters): a mark is a short code (`12A`, `D-12`, `W1`).
const MAX_MARK_LEN: usize = 8;
/// A mark of letters alone has at most this many (`A`, `SF`, `ST1` has a digit).
const MAX_LETTER_MARK: usize = 3;
/// Texts turned within this of a header's angle (radians) are on its rows.
const SAME_ANGLE: f64 = 0.05;
/// The smallest and largest door or window a schedule row may give, inches.
const MIN_OPENING_IN: f64 = 12.0;
const MAX_OPENING_IN: f64 = 600.0;
/// How far above a schedule's header row its title may be, in text heights.
const TITLE_REACH_LINES: f64 = 10.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new("schedules.read", "Read Door and Window Schedules", run).params(
        "{apply?: bool (keep the rows and tags in the building spec: WALLGEN sizes the tagged openings from them), elevations?: bool (also the window types drawn as elevations: a graphical schedule's or storefront elevations' marks with their overall width and height dimensions; default false), title?: the sheet's title (a storefront sheet's types are storefront), sheets?: [{rect: [x0,y0,x1,y1], area?: [x0,y0,x1,y1], title_block?: [x0,y0,x1,y1]}] (the sheets' frames: what lies in a title block or outside a sheet's drawing area is never read; default the guided job's sheets, else the drawing's own frame)} → {schedules: [{kind, title, from: table|text, rows: [{mark, width_in?, height_in?, sill_ft?, head_ft?, type?, frame?, fire_rating?, hardware?}]}], tags: [{mark, at, handle, row}], flags: {tags_without_row: [{mark, handle}], rows_without_tag: [{kind, mark}]}}",
    )]
}

/// What a header names.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Col {
    Mark,
    Width,
    Height,
    Size,
    Type,
    Frame,
    Fire,
    Hardware,
    Sill,
    Head,
    /// How many of the row (`QTY`, `QUANTITY`).
    Qty,
}

/// A heading of a column of opening marks: a mark word (`MARK`, `NO.`, `#`) after nothing but
/// words naming the opening (`DOOR NO.`, `WINDOW MARK`). A title-block field (`PROJECT NO.`,
/// `SHEET NO.`) names something else, so it heads no column of marks.
fn mark_heading(u: &str) -> bool {
    let words: Vec<&str> = u.split(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).filter(|w| !w.is_empty()).collect();
    let marks = wordrules::words("schedules.opening_mark_words");
    let qualifiers = wordrules::words("schedules.opening_mark_qualifiers");
    words.split_last().is_some_and(|(last, rest)| marks.contains(last) && rest.iter().all(|w| qualifiers.contains(w) || marks.contains(w)))
}

fn column(h: &str) -> Option<Col> {
    let u = h.trim().to_ascii_uppercase();
    let has = |w: &str| u.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x == w);
    // A sill's or head's height (`SILL HEIGHT`, `HEAD HT`) is that column, not the opening's
    // height (Q6711).
    // A detail's column (`FRAME DETAIL` over `HEAD`, `JAMB`, `SILL`) holds callouts to detail
    // drawings (`13/A501`), never the opening's frame or heights (Q6874).
    Some(if mark_heading(&u) {
        Col::Mark
    } else if has("DETAIL") || has("DETAILS") {
        return None;
    } else if has("SILL") {
        Col::Sill
    } else if has("HEAD") {
        Col::Head
    } else if has("WIDTH") || u == "W" {
        Col::Width
    } else if has("HEIGHT") || u == "H" || has("HT") {
        Col::Height
    } else if has("SIZE") {
        Col::Size
    } else if has("FRAME") {
        Col::Frame
    } else if has("FIRE") || has("RATING") || has("LABEL") {
        Col::Fire
    } else if has("HARDWARE") || has("HDW") || has("HW") {
        Col::Hardware
    } else if wordrules::words("openings.quantity_words").iter().any(|w| has(w)) {
        Col::Qty
    } else if has("TYPE") {
        Col::Type
    } else {
        return None;
    })
}

/// A schedule's quantity: a whole count (`2`, `(2)`), at most [`MAX_QTY`].
pub(crate) fn quantity(t: &str) -> Option<u32> {
    let t = t.trim().trim_start_matches('(').trim_end_matches(')').trim();
    t.parse::<u32>().ok().filter(|q| (1..=MAX_QTY).contains(q))
}

/// A row's quantity, at most (a figure past it is no count of openings).
pub(crate) const MAX_QTY: u32 = 999;

/// A length in inches: `3'-0"`, `36"`, `36`, `3'`.
fn inches(t: &str) -> Option<f64> {
    let t = t.trim();
    t.parse::<f64>().ok().or_else(|| feet_inches(t)).filter(|v| v.is_finite() && *v > 0.0 && *v <= 1200.0)
}

/// A size: `3'-0" x 7'-0"`, `36x84`, `36 X 84`, or the door code `3070` (3'-0" × 7'-0").
pub(crate) fn size(t: &str) -> Option<(f64, f64)> {
    let u = t.trim().to_ascii_uppercase().replace('×', "X");
    if let Some((a, b)) = u.split_once('X') {
        return Some((inches(a)?, inches(b)?));
    }
    let digits: String = u.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() == 4 && digits.chars().all(|c| c.is_ascii_digit()) {
        let d = |i: usize| digits.get(i..=i).and_then(|c| c.parse::<f64>().ok());
        return Some((d(0)? * 12.0 + d(1)?, d(2)? * 12.0 + d(3)?));
    }
    None
}

fn kind_of(title: &str) -> Option<FamilyKind> {
    let u = title.to_ascii_uppercase();
    if u.contains("WINDOW") || u.contains("GLAZING") || u.contains("STOREFRONT") {
        Some(FamilyKind::Window)
    } else if u.contains("DOOR") || u.contains("OPENING") {
        Some(FamilyKind::Door)
    } else {
        None
    }
}

/// The kind of openings a schedule under `title` lists: its title's, a door schedule when it has
/// none; `None` for a schedule titled as another one (finishes, columns, fixtures).
fn schedule_kind(title: &str) -> Option<FamilyKind> {
    match kind_of(title) {
        Some(k) => Some(k),
        None if title.to_ascii_uppercase().contains("SCHEDULE") => None,
        None => Some(FamilyKind::Door),
    }
}

/// A mark: one short code (`12`, `12A`, `D-12`, `W1`, `A`), never words, a phrase or a
/// title-block field's label (`DATE`, `NO.`, `BY`).
pub(crate) fn mark_like(m: &str) -> bool {
    let m = m.trim();
    let n = m.chars().count();
    if n == 0 || n > MAX_MARK_LEN || !m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '/')) {
        return false;
    }
    let letters = m.chars().filter(char::is_ascii_alphabetic).count();
    let digits = m.chars().filter(char::is_ascii_digit).count();
    if letters + digits == 0 || (digits == 0 && letters > MAX_LETTER_MARK) {
        return false;
    }
    let word: String = m.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
    !wordrules::words("schedules.not_marks").contains(&word.as_str())
}

/// Whether the row says anything beside its mark (a size, a type, a frame…).
fn has_detail(r: &ScheduleRow) -> bool {
    r.width_in.is_some()
        || r.height_in.is_some()
        || r.sill_ft.is_some()
        || r.head_ft.is_some()
        || r.kind_type.is_some()
        || r.frame.is_some()
        || r.fire_rating.is_some()
        || r.hardware.is_some()
        || r.qty.is_some()
}

/// The rows whose marks fit the schedule's: each mark one code with something beside it; where
/// most marks (three in four, of three or more) carry a number (`12`, `D-2`), a mark of letters
/// alone is a stray word, not a row.
fn fitting(rows: Vec<ScheduleRow>) -> Vec<ScheduleRow> {
    // An opening under a foot wide or high is no door or window (a note's figure read into a
    // size column, Q6711).
    let plausible = |v: Option<f64>| v.is_none_or(|v| (MIN_OPENING_IN..=MAX_OPENING_IN).contains(&v));
    let mut rows: Vec<ScheduleRow> =
        rows.into_iter().filter(|r| mark_like(&r.mark) && has_detail(r) && plausible(r.width_in) && plausible(r.height_in)).collect();
    let numbered = rows.iter().filter(|r| r.mark.chars().any(|c| c.is_ascii_digit())).count();
    if rows.len() >= 3 && numbered * 4 >= rows.len() * 3 {
        rows.retain(|r| r.mark.chars().any(|c| c.is_ascii_digit()));
    }
    rows
}

/// The marks a mark cell names: one, or each of a row shared by several types (`1 & 2`, `W5,
/// W6`, `3 AND 4`, Q6711) when every part is a mark.
fn marks_of(cell: &str) -> Vec<String> {
    let u = cell.trim();
    let parts: Vec<String> =
        u.replace(" AND ", "&").replace(" and ", "&").split(['&', ',']).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 && parts.len() <= MAX_SHARED_MARKS && parts.iter().all(|p| mark_like(p)) { parts } else { vec![u.to_string()] }
}

/// Marks one schedule row may stand for, at most (`1 & 2`).
const MAX_SHARED_MARKS: usize = 8;

/// The rows of one line of cells under their columns: one per mark its mark cell names.
fn row(kind: FamilyKind, cols: &[Option<Col>], cells: &[String]) -> Vec<ScheduleRow> {
    let get = |c: Col| cols.iter().position(|x| *x == Some(c)).and_then(|i| cells.get(i)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let Some(mark) = get(Col::Mark) else { return Vec::new() };
    let (mut w, mut h) = (get(Col::Width).and_then(|v| inches(&v)), get(Col::Height).and_then(|v| inches(&v)));
    if let Some((sw, sh)) = get(Col::Size).and_then(|v| size(&v)) {
        w = w.or(Some(sw));
        h = h.or(Some(sh));
    }
    let one = ScheduleRow {
        kind,
        mark: String::new(),
        width_in: w,
        height_in: h,
        sill_ft: get(Col::Sill).and_then(|v| inches(&v)).map(|i| i / 12.0),
        head_ft: get(Col::Head).and_then(|v| inches(&v)).map(|i| i / 12.0),
        kind_type: get(Col::Type),
        frame: get(Col::Frame),
        fire_rating: get(Col::Fire),
        hardware: get(Col::Hardware),
        qty: get(Col::Qty).and_then(|v| quantity(&v)),
    };
    marks_of(&mark).into_iter().map(|mark| ScheduleRow { mark, ..one.clone() }).collect()
}

struct Found {
    kind: FamilyKind,
    title: String,
    from: &'static str,
    rows: Vec<ScheduleRow>,
    /// The texts and objects it is made of (not tags).
    used: Vec<Handle>,
}

/// Schedules drawn as TABLE objects.
fn tables(ents: &[&Arc<Entity>]) -> Vec<Found> {
    let mut out = Vec::new();
    for e in ents {
        let EntityKind::Table(t) = &e.kind else { continue };
        let text = |r: &Vec<cadaddy_doc::TableCell>| r.iter().map(|c| cadaddy_fonts::plain_text(&c.text)).collect::<Vec<String>>();
        let rows: Vec<Vec<String>> = t.cells.iter().take(MAX_ROWS).map(text).collect();
        let Some(hi) = rows.iter().position(|r| r.iter().any(|c| column(c) == Some(Col::Mark))) else { continue };
        let cols: Vec<Option<Col>> = rows.get(hi).map(|r| r.iter().map(|c| column(c)).collect()).unwrap_or_default();
        if !cols.iter().any(|c| matches!(c, Some(Col::Width | Col::Height | Col::Size))) {
            continue;
        }
        let title = rows.iter().take(hi).flatten().find(|c| !c.trim().is_empty()).cloned().unwrap_or_default();
        let Some(kind) = schedule_kind(&title) else { continue };
        let found = fitting(rows.iter().skip(hi + 1).flat_map(|r| row(kind, &cols, r)).collect());
        out.push(Found { kind, title, from: "table", rows: found, used: vec![e.handle] });
    }
    out
}

/// A text: handle, text as shown, where, height, angle (radians).
type Turned = (Handle, String, Vec2, f64, f64);

/// The texts with their angles.
fn turned_texts(ents: &[&Arc<Entity>]) -> Vec<Turned> {
    let mut out = Vec::new();
    for e in ents {
        match &e.kind {
            EntityKind::Text(t) => out.push((e.handle, t.value.trim().to_string(), t.justify_point(), t.height, t.rotation)),
            EntityKind::MText(t) => out.push((
                e.handle,
                cadaddy_fonts::plain_text(&t.contents).split_whitespace().collect::<Vec<_>>().join(" "),
                t.insert.xy(),
                t.height,
                t.rotation,
            )),
            _ => {}
        }
    }
    out
}

/// `p` seen along a text turned `a`: its baseline along x, its lines going down in y.
fn unturn(p: Vec2, a: f64) -> Vec2 {
    let (sn, cs) = a.sin_cos();
    Vec2::new(p.x * cs + p.y * sn, -p.x * sn + p.y * cs)
}

fn same_angle(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(std::f64::consts::TAU);
    d.is_finite() && d.min(std::f64::consts::TAU - d) <= SAME_ANGLE
}

/// Schedules drawn as text in rows and columns under a header with a MARK: the texts of the
/// header's sheet turned as it is, read along its baseline.
fn text_grids(ents: &[&Arc<Entity>], sheets: &[Frame]) -> Vec<Found> {
    let raw = turned_texts(ents);
    let homes: Vec<Option<usize>> = raw.iter().map(|x| sheets.iter().position(|f| inside(&f.rect, x.2))).collect();
    let mut out = Vec::new();
    let mut used_headers: std::collections::HashSet<Handle> = std::collections::HashSet::new();
    for (i, (h, t, at, ht, angle)) in raw.iter().enumerate() {
        if column(t) != Some(Col::Mark) || used_headers.contains(h) {
            continue;
        }
        let home = homes.get(i).copied().flatten();
        let all: Vec<(Handle, String, Vec2, f64)> = raw
            .iter()
            .zip(&homes)
            .filter(|(x, hm)| **hm == home && same_angle(x.4, *angle))
            .map(|(x, _)| (x.0, x.1.clone(), unturn(x.2, *angle), x.3))
            .collect();
        let (at, ht) = (unturn(*at, *angle), *ht);
        let tol = ht.max(1e-9) * 0.6;
        // The header: the texts on the mark heading's line naming columns, and the header's
        // other lines (a heading of two or three lines: `DOOR` over `NO.`, `SIZE` over `WIDTH` and
        // `HEIGHT`, a `DOOR SIZE` centred between them, Q6699).
        let band = header_band(&all, (*h, t.as_str(), at, ht));
        let header = band_columns(&band, ht);
        if !header.iter().any(|c| matches!(c.1, Some(Col::Width | Col::Height | Col::Size))) {
            continue;
        }
        used_headers.extend(band.iter().map(|b| b.0));
        let bottom = band.iter().map(|b| b.2.y).fold(at.y, f64::min);
        let (x0, x1) = (first_cell_left(&header, ht).unwrap_or(at.x - 2.0 * ht), header.last().map_or(at.x, |c| c.0) + 20.0 * ht);
        // The rows below, line by line, until a gap of more than three lines.
        let mut below: Vec<&(Handle, String, Vec2, f64)> = all.iter().filter(|(_, _, p, _)| p.y < bottom - tol && p.x >= x0 && p.x <= x1).collect();
        below.sort_by(|a, b| b.2.y.total_cmp(&a.2.y));
        let mut lines: Vec<Vec<&(Handle, String, Vec2, f64)>> = Vec::new();
        let mut last_y = bottom;
        let mut step: Option<f64> = None;
        for t in below {
            match lines.last_mut() {
                Some(l) if l.first().is_some_and(|f| (f.2.y - t.2.y).abs() <= tol) => l.push(t),
                _ => {
                    let gap = last_y - t.2.y;
                    // A row's cell may wrap onto lines of its own (a comment, a frame), so the
                    // first step can be a wrapped line's: a gap of six text heights is still in
                    // the table (Q6711: a window schedule ended after its first row).
                    if step.is_some_and(|s| gap > (3.0 * s).max(6.0 * ht)) || (step.is_none() && gap > 6.0 * ht) || lines.len() >= MAX_ROWS {
                        break;
                    }
                    if !lines.is_empty() {
                        step.get_or_insert(gap);
                    }
                    last_y = t.2.y;
                    lines.push(vec![t]);
                }
            }
        }
        // The title above: a SCHEDULE text within a few lines (a two-line header and the gap
        // under the title take up to ten text heights, Q6711); else the header's own words over
        // its mark column (`WINDOW` over `MARK`).
        let title = all
            .iter()
            .filter(|(_, tt, p, _)| {
                p.y > at.y
                    && p.y <= at.y + TITLE_REACH_LINES * ht
                    && p.x >= x0 - 10.0 * ht
                    && p.x <= x1
                    && tt.to_ascii_uppercase().contains("SCHEDULE")
            })
            .min_by(|a, b| a.2.y.total_cmp(&b.2.y))
            .map(|(_, tt, _, _)| tt.clone())
            .or_else(|| {
                all.iter()
                    .find(|(_, tt, p, _)| p.y > at.y + tol && p.y <= at.y + 3.0 * ht && (p.x - at.x).abs() <= 4.0 * ht && kind_of(tt).is_some())
                    .map(|(_, tt, _, _)| tt.clone())
            })
            .unwrap_or_default();
        let Some(kind) = schedule_kind(&title) else { continue };
        let cols: Vec<Option<Col>> = header.iter().map(|c| c.1).collect();
        // Each text under the column that starts at or before it (the nearest header to its left);
        // else, the headings centred over their cells, in the cell most of it lies in, the cells
        // parted halfway between the headings (a room name written from its cell's left edge
        // under a centred heading, Q6699): the reading that makes the more rows.
        let by_left = rows_of(kind, &cols, &lines, ht, |x, _, _| header.iter().rposition(|c| c.0 <= x + ht).unwrap_or(0));
        // The cells' edges halfway between one heading's end and the next one's start.
        let edges: Vec<f64> = header.windows(2).filter_map(|w| Some((w.first()?.3 + w.get(1)?.0) / 2.0)).collect();
        let by_middle = rows_of(kind, &cols, &lines, ht, |x, n, h| {
            let (s0, s1) = (x, x + text_width(n, h));
            (0..header.len())
                .map(|i| {
                    let lo = if i == 0 { f64::NEG_INFINITY } else { edges.get(i - 1).copied().unwrap_or(f64::NEG_INFINITY) };
                    let hi = edges.get(i).copied().unwrap_or(f64::INFINITY);
                    (i, s1.min(hi) - s0.max(lo))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(0, |(i, _)| i)
        });
        let rows = if by_middle.len() > by_left.len() { by_middle } else { by_left };
        // An untitled table whose rows give nothing but a height (equipment's mounting heights) is
        // no door or window schedule: an opening's row gives its width, type, frame or hardware.
        let says_opening =
            |r: &ScheduleRow| r.width_in.is_some() || r.kind_type.is_some() || r.frame.is_some() || r.hardware.is_some() || r.fire_rating.is_some();
        if title.trim().is_empty() && !rows.iter().any(says_opening) {
            continue;
        }
        let mut used: Vec<Handle> = band.iter().map(|b| b.0).collect();
        used.extend(lines.iter().flatten().map(|t| t.0));
        out.push(Found { kind, title, from: "text", rows, used });
    }
    out
}

/// The most lines a schedule's header takes beside its mark heading's, each way, and how far
/// apart its lines stand at most (text heights).
const HEADER_EXTRA_LINES: usize = 3;
const HEADER_LINE_STEP: f64 = 1.8;
/// How far before the mark heading, and past the last heading naming a column, a header's
/// texts lie at most (text heights).
const HEADER_LEAD: f64 = 4.0;
const HEADER_REACH: f64 = 20.0;
/// A text's width per character, in text heights (a print's capitals).
const CHAR_WIDTH: f64 = 0.6;

/// Where a schedule's first cells may start, along its header's baseline: the first heading's
/// cell reaches as far before the heading's middle as it reaches after it, up to halfway to the
/// next heading (a heading is centred over its cell, Q6874: `DOOR #` centred over a wide mark
/// cell whose marks start at its left edge), and at least two text heights before the heading
/// (a heading written from its cell's edge). Never more than [`HEADER_REACH`] text heights
/// before it. `None` for a header with no column.
fn first_cell_left(header: &[(f64, Option<Col>, Handle, f64)], ht: f64) -> Option<f64> {
    let first = header.first()?;
    let (start, end) = (first.0, first.3.max(first.0));
    let middle = (start + end) / 2.0;
    let edge = header.get(1).map_or(end + 2.0 * ht, |next| (end + next.0) / 2.0);
    // The mirrored edge, with half a text height of slack for a mark set right at it.
    let mirrored = 2.0 * middle - edge.max(end) - 0.5 * ht;
    Some(mirrored.min(start - 2.0 * ht).max(start - HEADER_REACH * ht))
}

/// A text's width at `ht` high, estimated from its characters.
fn text_width(t: &str, ht: f64) -> f64 {
    CHAR_WIDTH * ht * t.chars().count() as f64
}

/// A text's span along its baseline: from where it starts to its estimated end.
fn span_of(t: &(Handle, String, Vec2, f64)) -> (f64, f64) {
    (t.2.x, t.2.x + text_width(&t.1, t.3))
}

/// Whether two spans overlap by more than a sliver (`slack`).
fn overlaps(a: (f64, f64), b: (f64, f64), slack: f64) -> bool {
    a.0 < b.1 - slack && b.0 < a.1 - slack
}

/// A schedule header's texts: the mark heading's line (`mark`: handle, text, where, height,
/// all as seen along its baseline) and its lines above (up to the schedule's title) and below
/// (a line naming a column with nothing under the mark heading: the heading is centred on two
/// lines), each within a line step of the last. Only the table's: from just before the mark
/// heading (the first column) to past the last heading naming a column on its line, and on past
/// each further heading of the header's lines within that reach (a note printed beside the table,
/// farther off, is none of its header).
fn header_band(all: &[(Handle, String, Vec2, f64)], mark: (Handle, &str, Vec2, f64)) -> Vec<(Handle, String, Vec2, f64)> {
    let (_, _, at, ht) = mark;
    let tol = ht.max(1e-9) * 0.6;
    let mut hi = all
        .iter()
        .filter(|t| (t.2.y - at.y).abs() <= tol && t.2.x >= at.x - HEADER_LEAD * ht && column(&t.1).is_some())
        .map(|t| t.2.x)
        .fold(at.x, f64::max)
        + HEADER_REACH * ht;
    // The header reaches on past its last heading's reach while its lines hold more headings
    // within it (Q6874: a `NOTES` heading on a line above, past the reach of the mark line's
    // last heading, still heads its column).
    let mut band = header_band_to(all, mark, hi);
    for _ in 0..MAX_HEADER_REACHES {
        let next = band.iter().map(|t| t.2.x).fold(f64::NEG_INFINITY, f64::max) + HEADER_REACH * ht;
        if next.is_nan() || next <= hi + tol {
            break;
        }
        hi = next;
        band = header_band_to(all, mark, hi);
    }
    band
}

/// How many times a header's reach goes on past its last heading, at most.
const MAX_HEADER_REACHES: usize = 8;

/// [`header_band`] reaching to `hi` along the baseline.
fn header_band_to(all: &[(Handle, String, Vec2, f64)], mark: (Handle, &str, Vec2, f64), hi: f64) -> Vec<(Handle, String, Vec2, f64)> {
    let (_, text, at, ht) = mark;
    let tol = ht.max(1e-9) * 0.6;
    let lo = at.x - HEADER_LEAD * ht;
    let within = |p: Vec2| p.x >= lo && p.x <= hi;
    let line = |y: f64| -> Vec<&(Handle, String, Vec2, f64)> { all.iter().filter(|t| (t.2.y - y).abs() <= tol && within(t.2)).collect() };
    let mut band: Vec<(Handle, String, Vec2, f64)> = line(at.y).into_iter().cloned().collect();
    let mark_span = (at.x, at.x + text_width(text, ht));
    // Up: each next line above, until the title.
    let mut y = at.y;
    for _ in 0..HEADER_EXTRA_LINES {
        let next = all.iter().filter(|t| t.2.y > y + tol && t.2.y <= y + HEADER_LINE_STEP * ht && within(t.2)).map(|t| t.2.y).reduce(f64::min);
        let Some(ny) = next else { break };
        let l = line(ny);
        if l.iter().any(|t| t.1.to_ascii_uppercase().contains("SCHEDULE")) {
            break;
        }
        band.extend(l.into_iter().cloned());
        y = ny;
    }
    // Down: a line of headings under a mark heading centred on the header's lines.
    let mut y = at.y;
    for _ in 0..HEADER_EXTRA_LINES {
        let next = all.iter().filter(|t| t.2.y < y - tol && t.2.y >= y - HEADER_LINE_STEP * ht && within(t.2)).map(|t| t.2.y).reduce(f64::max);
        let Some(ny) = next else { break };
        let l = line(ny);
        let under_mark = l.iter().any(|t| overlaps(span_of(t), mark_span, 0.1 * ht));
        if under_mark || !l.iter().any(|t| column(&t.1).is_some()) {
            break;
        }
        band.extend(l.into_iter().cloned());
        y = ny;
    }
    band.sort_by_key(|a| a.0.0);
    band.dedup_by(|a, b| a.0 == b.0);
    band
}

/// A header's columns from its texts (`band`, several lines): each text with nothing of the
/// header under it heads a column, named by its words with those of the one text stacked over
/// it (`FRAME` over `TYPE`, `HARD-` over `WARE`); a heading over several columns (`SIZE` over
/// `WIDTH` and `HEIGHT`) names none. Each column: where its heading starts, what it names, the
/// heading's handle, and where it ends; in order across.
fn band_columns(band: &[(Handle, String, Vec2, f64)], ht: f64) -> Vec<(f64, Option<Col>, Handle, f64)> {
    let tol = ht.max(1e-9) * 0.6;
    let slack = 0.1 * ht;
    let leaves: Vec<&(Handle, String, Vec2, f64)> =
        band.iter().filter(|t| !band.iter().any(|o| o.2.y < t.2.y - tol && overlaps(span_of(o), span_of(t), slack))).collect();
    let mut out: Vec<(f64, Option<Col>, Handle, f64)> = leaves
        .iter()
        .map(|leaf| {
            // The texts stacked over it alone, top down.
            let mut over: Vec<&(Handle, String, Vec2, f64)> = band
                .iter()
                .filter(|o| {
                    o.2.y > leaf.2.y + tol
                        && overlaps(span_of(o), span_of(leaf), slack)
                        && leaves.iter().filter(|l| overlaps(span_of(o), span_of(l), slack)).count() == 1
                })
                .collect();
            over.sort_by(|a, b| b.2.y.total_cmp(&a.2.y));
            let mut label = String::new();
            for w in over.iter().map(|o| o.1.trim()).chain(std::iter::once(leaf.1.trim())) {
                if label.ends_with('-') {
                    label.pop();
                } else if !label.is_empty() {
                    label.push(' ');
                }
                label.push_str(w);
            }
            (leaf.2.x, column(&label).or_else(|| column(&leaf.1)), leaf.0, span_of(leaf).1)
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The rows a schedule's lines make (`lines`, top down), each text in the cell `cell_at` puts
/// it in (by where it starts, what it says and its height): a line with no mark is a cell wrapped onto lines
/// of its own (a two-line sill, a long comment), the row's mark centred between them, joined to
/// the marked line nearest it within two and a half lines (Q6711), the upper line's words first.
fn rows_of(
    kind: FamilyKind,
    cols: &[Option<Col>],
    lines: &[Vec<&(Handle, String, Vec2, f64)>],
    ht: f64,
    cell_at: impl Fn(f64, &str, f64) -> usize,
) -> Vec<ScheduleRow> {
    let mark_col = cols.iter().position(|c| *c == Some(Col::Mark));
    let cells_of = |l: &Vec<&(Handle, String, Vec2, f64)>| {
        let mut cells = vec![String::new(); cols.len()];
        for t in l {
            if let Some(c) = cells.get_mut(cell_at(t.2.x, &t.1, t.3)) {
                if !c.is_empty() {
                    c.push(' ');
                }
                c.push_str(&t.1);
            }
        }
        cells
    };
    let mut cells: Vec<(f64, Vec<String>, bool)> = lines
        .iter()
        .map(|l| {
            let c = cells_of(l);
            let marked = mark_col.and_then(|i| c.get(i)).is_some_and(|m| !m.trim().is_empty());
            (l.first().map_or(0.0, |t| t.2.y), c, marked)
        })
        .collect();
    let wrapped: Vec<(f64, Vec<String>)> = cells.iter().filter(|c| !c.2).map(|c| (c.0, c.1.clone())).collect();
    cells.retain(|c| c.2);
    for (y, extra) in wrapped {
        let Some(host) = cells.iter_mut().filter(|c| (c.0 - y).abs() <= 2.5 * ht).min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs())) else {
            continue;
        };
        for (cell, more) in host.1.iter_mut().zip(extra) {
            if more.is_empty() {
                continue;
            }
            *cell = match (cell.is_empty(), y > host.0) {
                (true, _) => more,
                (false, true) => format!("{more} {cell}"),
                (false, false) => format!("{cell} {more}"),
            };
        }
    }
    fitting(cells.iter().flat_map(|c| row(kind, cols, &c.1)).collect())
}

/// A sheet's frame: its rectangle, the part its views are drawn in, and its title block.
#[derive(Clone, Copy, Debug)]
struct Frame {
    rect: [f64; 4],
    area: Option<[f64; 4]>,
    title_block: Option<[f64; 4]>,
}

fn inside(r: &[f64; 4], p: Vec2) -> bool {
    p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3])
}

/// Whether `p` is on a sheet's frame: in its title block, or off its drawing area (the border
/// strip and the margin).
fn on_frame(sheets: &[Frame], p: Vec2) -> bool {
    sheets.iter().any(|f| inside(&f.rect, p) && (f.title_block.is_some_and(|t| inside(&t, p)) || f.area.is_some_and(|a| !inside(&a, p))))
}

/// Where an object is read: a text's or a block's insertion point, a circle's centre, an
/// outline's first corner. `None` for objects the reader never reads.
fn anchor(e: &Entity) -> Option<Vec2> {
    match &e.kind {
        EntityKind::Text(t) => Some(t.justify_point()),
        EntityKind::MText(t) => Some(t.insert.xy()),
        EntityKind::Table(t) => Some(t.insert.xy()),
        EntityKind::Insert(i) => Some(i.insert.xy()),
        EntityKind::Circle(c) => Some(c.center.xy()),
        EntityKind::LwPolyline(p) => p.vertices.first().map(|v| v.p),
        _ => None,
    }
}

/// The sheets' frames: the `sheets` parameter, else the guided job's sheets, else the
/// drawing's own frame (one sheet: its border and title block, when its lines show them).
fn frames(s: &Session, p: &Value) -> Result<Vec<Frame>> {
    let rect = |v: Option<&Value>| -> Option<[f64; 4]> {
        let a: Vec<f64> = v?.as_array()?.iter().filter_map(Value::as_f64).filter(|x| x.is_finite()).collect();
        <[f64; 4]>::try_from(a).ok()
    };
    if let Some(a) = p.get("sheets").and_then(Value::as_array) {
        return Ok(a
            .iter()
            .take(MAX_SHEETS)
            .filter_map(|x| Some(Frame { rect: rect(x.get("rect"))?, area: rect(x.get("area")), title_block: rect(x.get("title_block")) }))
            .collect());
    }
    if let Some(job) = super::guided::load_job(s).ok().flatten().filter(|j| !j.sheet_regions.is_empty()) {
        return Ok(job.sheet_regions.iter().take(MAX_SHEETS).map(|r| Frame { rect: r.rect, area: r.area, title_block: r.title_block }).collect());
    }
    let d = s.doc()?;
    let b = d.extents(&cadaddy_doc::Space::Model);
    if b.is_empty() || !(b.min.x.is_finite() && b.min.y.is_finite() && b.max.x.is_finite() && b.max.y.is_finite()) {
        return Ok(Vec::new());
    }
    let r = [b.min.x, b.min.y, b.max.x, b.max.y];
    Ok(super::guided::sheet_frames(d, &[r]).into_iter().map(|f| Frame { rect: r, area: Some(f.area), title_block: f.title_block }).collect())
}

/// A room label's name: at least this many letters.
const MIN_NAME_LETTERS: usize = 3;
/// How far above or below its number a room label's name stands at most, in text heights; and
/// how far after it on its line.
const ROOM_LABEL_LINES: f64 = 2.5;
const ROOM_LABEL_GAP: f64 = 2.5;

/// The vertices of a tag's outline read, at most.
const MAX_TAG_VERTICES: usize = 512;

/// Whether an open outline of three or more vertices ends where it starts (within a
/// hundredth of an inch): a closed shape drawn without its closed flag.
fn closes_on_itself(vs: &[cadaddy_geom::PolyVertex], k: f64) -> bool {
    match (vs.first(), vs.last()) {
        (Some(a), Some(b)) if vs.len() >= 4 => a.p.dist(b.p) <= 0.01 * k.max(1e-9),
        _ => false,
    }
}

/// The small open pieces (lines and open polylines) read for outlines drawn in pieces, at most.
const MAX_OUTLINE_PIECES: usize = 200_000;
/// How near two pieces' ends meet to join, inches.
const PIECE_JOIN_IN: f64 = 0.05;

/// Small outlines drawn in pieces (Q6903): open polylines and lines, each within `size` across,
/// whose ends meet end to end round a closed loop (a tag's rounded box drawn as its arc ends and
/// the line closing them). Each as its bounds. A chain left open, or one where three pieces meet
/// at a point (a mark, a cross), is no outline.
fn pieced_outlines(ents: &[&Arc<Entity>], size: f64, join: f64) -> Vec<cadaddy_geom::Bounds2> {
    let small = |b: &cadaddy_geom::Bounds2| !b.is_empty() && b.width().max(b.height()) <= size;
    let mut pieces: Vec<(Vec2, Vec2, cadaddy_geom::Bounds2)> = Vec::new();
    for e in ents {
        if pieces.len() >= MAX_OUTLINE_PIECES {
            break;
        }
        let (a, b, bounds) = match &e.kind {
            EntityKind::Line(l) => (l.a.xy(), l.b.xy(), cadaddy_geom::Bounds2::from_points([l.a.xy(), l.b.xy()])),
            EntityKind::LwPolyline(p) if !p.closed && p.vertices.len() >= 2 && p.vertices.len() <= MAX_TAG_VERTICES => {
                let (Some(a), Some(b)) = (p.vertices.first(), p.vertices.last()) else { continue };
                (a.p, b.p, cadaddy_geom::Bounds2::from_points(p.vertices.iter().map(|v| v.p)))
            }
            _ => continue,
        };
        if small(&bounds) && a.dist(b) > join && a.is_finite() && b.is_finite() {
            pieces.push((a, b, bounds));
        }
    }
    // The pieces' ends as points joined within `join`: a grid of `join` cells.
    let cell = |p: Vec2| ((p.x / join).floor() as i64, (p.y / join).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut points: Vec<Vec2> = Vec::new();
    let mut point_of = |p: Vec2, points: &mut Vec<Vec2>| -> usize {
        let (cx, cy) = cell(p);
        let found = (cx - 1..=cx + 1)
            .flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y)))
            .flat_map(|c| grid.get(&c).into_iter().flatten().copied())
            .find(|&i| points.get(i).is_some_and(|q| q.dist(p) <= join));
        found.unwrap_or_else(|| {
            points.push(p);
            grid.entry((cx, cy)).or_default().push(points.len() - 1);
            points.len() - 1
        })
    };
    let ends: Vec<(usize, usize)> = pieces.iter().map(|(a, b, _)| (point_of(*a, &mut points), point_of(*b, &mut points))).collect();
    // The loops: pieces joined at their ends, each point the end of exactly two of them.
    let mut degree = vec![0usize; points.len()];
    let mut parent: Vec<usize> = (0..points.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = parent.get(i) {
            if p == i {
                break;
            }
            let up = parent.get(p).copied().unwrap_or(p);
            if let Some(x) = parent.get_mut(i) {
                *x = up;
            }
            i = p;
        }
        i
    }
    for &(a, b) in &ends {
        for x in [a, b] {
            if let Some(n) = degree.get_mut(x) {
                *n += 1;
            }
        }
        let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
        if let Some(x) = parent.get_mut(ra) {
            *x = rb;
        }
    }
    let mut loops: HashMap<usize, (cadaddy_geom::Bounds2, usize, bool)> = HashMap::new();
    for (&(a, b), (_, _, bounds)) in ends.iter().zip(&pieces) {
        let r = root(&mut parent, a);
        let ok = degree.get(a) == Some(&2) && degree.get(b) == Some(&2);
        let entry = loops.entry(r).or_insert((cadaddy_geom::Bounds2::EMPTY, 0, true));
        entry.0 = entry.0.union(bounds);
        entry.1 += 1;
        entry.2 &= ok;
    }
    loops.into_values().filter(|(b, n, ok)| *ok && *n >= 2 && small(b)).map(|(b, ..)| b).collect()
}

/// Tags: short marks inside a small circle or closed outline (a tag symbol, a masking wipeout),
/// or attributes of a block named like a tag.
pub(crate) fn tags(d: &Drawing, ents: &[&Arc<Entity>], skip: &[Handle]) -> Vec<(String, Vec2, Handle)> {
    let k = units_per_inch(d);
    // A tag's outline: a small closed shape round its mark (its centre and half its size).
    let outline = |pts: &mut dyn Iterator<Item = Vec2>| {
        let b = cadaddy_geom::Bounds2::from_points(pts.take(MAX_TAG_VERTICES));
        (!b.is_empty() && b.width().max(b.height()) <= 24.0 * k).then(|| (b.center(), b.width().max(b.height()) / 2.0))
    };
    let shapes: Vec<(Vec2, f64)> = ents
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) if c.radius <= 12.0 * k => Some((c.center.xy(), c.radius)),
            // Closed by its flag, or by its last vertex back on its first (Q6874: a tag's rounded
            // box drawn as an open outline that comes round to its start).
            EntityKind::LwPolyline(p) if p.closed || closes_on_itself(&p.vertices, k) => outline(&mut p.vertices.iter().map(|v| v.p)),
            // A tag drawn as a masking outline (a wipeout's boundary is its frame, Q6874).
            EntityKind::Wipeout(w) if w.vertices().len() >= 3 => outline(&mut w.vertices().iter().copied()),
            _ => None,
        })
        .collect();
    let short = |t: &str| {
        let t = t.trim();
        !t.is_empty() && t.len() <= 6 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    };
    let all = texts(ents);
    // Outlines drawn in pieces (Q6903): a tag's text inside one, not over its line (a glyph's
    // strokes close loops too, smaller than the text they spell).
    let pieced = pieced_outlines(ents, 24.0 * k, PIECE_JOIN_IN * k);
    let in_pieced = |at: Vec2, t: &str, ht: f64| {
        let (w, m) = (text_width(t, ht), 0.25 * ht);
        pieced.iter().any(|b| at.x >= b.min.x - m && at.x + w <= b.max.x + m && at.y >= b.min.y - m && at.y + ht <= b.max.y + m)
    };
    // A room's label: its name printed over or under its number, or after it on its line, the
    // number often boxed like a tag (Q6874). The names: texts of words, no mark.
    let names: Vec<(Vec2, f64, f64)> = all
        .iter()
        .filter(|(_, t, _, _)| t.chars().filter(char::is_ascii_alphabetic).count() >= MIN_NAME_LETTERS && !mark_like(t))
        .map(|(_, t, at, ht)| (*at, *ht, text_width(t.trim(), *ht)))
        .collect();
    let under_a_name = |at: Vec2, t: &str, ht: f64| {
        let span = (at.x, at.x + text_width(t, ht));
        names.iter().any(|(p, nht, nw)| {
            let rise = (p.y - at.y).abs();
            // Over or under it, or on its line just after it (`12 STORAGE`).
            let stacked = rise > 0.3 * ht && rise <= ROOM_LABEL_LINES * ht.max(*nht) && overlaps(span, (p.x, p.x + nw), -ht);
            let beside = rise <= 0.3 * ht && p.x >= span.1 - 0.5 * ht && p.x <= span.1 + ROOM_LABEL_GAP * ht.max(*nht);
            stacked || beside
        })
    };
    // The OCR's readings kept for review (a lone letter misread off a hatch or a corner) are a
    // person's to check, never an opening's or a device's tag (Q6881).
    let review: std::collections::HashSet<Handle> =
        ents.iter().filter(|e| e.common.layer.eq_ignore_ascii_case(cadaddy_io::pdf_read::OCR_REVIEW_LAYER)).map(|e| e.handle).collect();
    let mut out = Vec::new();
    for (h, t, at, ht) in all.iter().cloned() {
        if skip.contains(&h) || review.contains(&h) || !short(&t) {
            continue;
        }
        if (shapes.iter().any(|(c, r)| c.dist(at) <= r + ht) || in_pieced(at, t.trim(), ht)) && !under_a_name(at, t.trim(), ht) {
            out.push((t.trim().to_string(), at, h));
        }
    }
    for e in ents {
        let EntityKind::Insert(i) = &e.kind else { continue };
        if !i.block.to_ascii_uppercase().contains("TAG") {
            continue;
        }
        if let Some(a) = i.attribs.iter().find(|a| short(&a.text.value)) {
            out.push((a.text.value.trim().to_string(), i.insert.xy(), e.handle));
        }
    }
    out.truncate(MAX_ROWS);
    out
}

/// The attribute name a print's tag symbol holds its mark in: an imported page's repeated
/// symbol arrives as a block whose visible `TAG` attribute is the lettering drawn in it (Q6311).
const SYMBOL_TAG_ATTRIBUTE: &str = "TAG";

/// Marks drawn in a print's tag symbols (Q6931): the short visible `TAG` attribute of each block
/// [`tags`] does not read already (its name names no tag), with where the block stands. A
/// window tag drawn so (a diamond or hexagon symbol) is as much the window's tag as one drawn
/// as text in an outline; [`read_back`] keeps those of window rows.
pub(crate) fn symbol_tags(ents: &[&Arc<Entity>], skip: &[Handle]) -> Vec<(String, Vec2, Handle)> {
    let short = |t: &str| {
        let t = t.trim();
        !t.is_empty() && t.len() <= 6 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    };
    ents.iter()
        .filter(|e| !skip.contains(&e.handle))
        .filter_map(|e| {
            let EntityKind::Insert(i) = &e.kind else { return None };
            if i.block.to_ascii_uppercase().contains("TAG") {
                return None;
            }
            let a = i.attribs.iter().find(|a| !a.invisible && a.tag.eq_ignore_ascii_case(SYMBOL_TAG_ATTRIBUTE) && short(&a.text.value))?;
            let at = i.insert.xy();
            at.is_finite().then(|| (a.text.value.trim().to_string(), at, e.handle))
        })
        .take(MAX_ROWS)
        .collect()
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "schedules.read")?;
    let sheets = frames(s, p)?;
    let d = s.doc()?;
    // The title block and the border strip are left out before tables are found.
    let ents: Vec<&Arc<Entity>> = plan_objects(d).into_iter().filter(|e| anchor(e).is_none_or(|a| !on_frame(&sheets, a))).collect();
    let mut found = tables(&ents);
    found.extend(text_grids(&ents, &sheets));
    // Window types drawn as elevations (Q6711), when asked: a graphical schedule's or a
    // storefront elevation sheet's types, each mark's overall width and height.
    if bool_or(p, "elevations", false) {
        let rows: Vec<ScheduleRow> = super::windowtypes::elevation_types(d, str_param(p, "title").unwrap_or_default())
            .into_iter()
            .filter(|r| !found.iter().any(|f| f.kind == FamilyKind::Window && f.rows.iter().any(|x| x.mark.eq_ignore_ascii_case(&r.mark))))
            .collect();
        if !rows.is_empty() {
            found.push(Found {
                kind: FamilyKind::Window,
                title: "window types drawn as elevations".into(),
                from: "elevations",
                rows,
                used: Vec::new(),
            });
        }
    }
    let used: Vec<Handle> = found.iter().flat_map(|f| f.used.iter().copied()).collect();
    let tag_list = tags(d, &ents, &used);
    let rows: Vec<&ScheduleRow> = found.iter().flat_map(|f| f.rows.iter()).collect();
    let has_row = |m: &str| rows.iter().any(|r| r.mark.trim().eq_ignore_ascii_case(m));
    let tags_json: Vec<Value> =
        tag_list.iter().map(|(m, at, h)| json!({"mark": m, "at": [at.x, at.y], "handle": h.hex(), "row": has_row(m)})).collect();
    // Marks drawn in tag symbol blocks (Q6931): a window's tags, once the window types (read
    // later, some off other sheets) give their marks.
    let symbol_json: Vec<Value> =
        symbol_tags(&ents, &used).iter().map(|(m, at, h)| json!({"mark": m, "at": [at.x, at.y], "handle": h.hex()})).collect();
    let tags_without_row: Vec<Value> =
        tag_list.iter().filter(|(m, _, _)| !has_row(m)).map(|(m, _, h)| json!({"mark": m, "handle": h.hex()})).collect();
    let rows_without_tag: Vec<Value> = rows
        .iter()
        .filter(|r| !tag_list.iter().any(|(m, _, _)| m.eq_ignore_ascii_case(r.mark.trim())))
        .map(|r| json!({key::KIND: if r.kind == FamilyKind::Door { "door" } else { "window" }, "mark": r.mark}))
        .collect();
    // Schedule rows with a TYPE that has no matching spec family.
    let types_without_family: Vec<Value> = rows
        .iter()
        .filter_map(|r| {
            let ty = r.kind_type.as_ref()?;
            if sp.family_by_type(r.kind, ty).is_some() {
                return None;
            }
            Some(json!({key::KIND: if r.kind == FamilyKind::Door { "door" } else { "window" }, "mark": &r.mark, "type": ty}))
        })
        .collect();
    let schedules: Vec<Value> = found
        .iter()
        .map(|f| json!({key::KIND: if f.kind == FamilyKind::Door { "door" } else { "window" }, "title": f.title, "from": f.from, "rows": serde_json::to_value(&f.rows).unwrap_or(Value::Null)}))
        .collect();
    let apply = bool_or(p, "apply", false);
    if apply {
        sp.schedule.rows = found.into_iter().flat_map(|f| f.rows).collect();
        sp.schedule.tags = tag_list.iter().map(|(m, at, _)| OpeningTag { mark: m.clone(), at: [at.x, at.y], ..OpeningTag::default() }).collect();
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(json!({
        "schedules": schedules,
        "tags": tags_json,
        "symbol_tags": symbol_json,
        "flags": {
            "tags_without_row": tags_without_row,
            "rows_without_tag": rows_without_tag,
            "types_without_family": types_without_family,
        },
        "applied": apply,
    }))
}

/// A schedule read off one sheet: its kind, title, how it was drawn (`table`, `text`) and rows.
pub(crate) type SheetSchedule = (FamilyKind, String, &'static str, Vec<ScheduleRow>);

/// The door and window schedules printed on one sheet's drawing `d` (a sheet the job's drawing
/// doesn't hold, read again off its file, Q6711), its own frame (title block, border) left out.
pub(crate) fn sheet_schedules(d: &Drawing) -> Vec<SheetSchedule> {
    let b = d.extents(&cadaddy_doc::Space::Model);
    let sheets: Vec<Frame> = if b.is_empty() || !(b.min.x.is_finite() && b.min.y.is_finite() && b.max.x.is_finite() && b.max.y.is_finite()) {
        Vec::new()
    } else {
        let r = [b.min.x, b.min.y, b.max.x, b.max.y];
        super::guided::sheet_frames(d, &[r]).into_iter().map(|f| Frame { rect: r, area: Some(f.area), title_block: f.title_block }).collect()
    };
    let ents: Vec<&Arc<Entity>> = plan_objects(d).into_iter().filter(|e| anchor(e).is_none_or(|a| !on_frame(&sheets, a))).collect();
    let mut found = tables(&ents);
    found.extend(text_grids(&ents, &sheets));
    found.into_iter().filter(|f| !f.rows.is_empty()).map(|f| (f.kind, f.title, f.from, f.rows)).collect()
}

/// The door and window schedules a `schedules.read` answer holds (`v`): its rows, and the tags
/// whose mark has a row. None when it read no row (a set with no schedule: its tags name
/// nothing).
pub(crate) fn read_back(v: &Value) -> Option<cadaddy_walk3d::Schedule> {
    let rows: Vec<ScheduleRow> = v
        .get("schedules")?
        .as_array()?
        .iter()
        .filter_map(|f| f.get("rows")?.as_array().cloned())
        .flatten()
        .filter_map(|r| serde_json::from_value::<ScheduleRow>(r).ok())
        .take(MAX_ROWS)
        .collect();
    if rows.is_empty() {
        return None;
    }
    let has_row = |m: &str| rows.iter().any(|r| r.mark.trim().eq_ignore_ascii_case(m.trim()));
    let tags: Vec<OpeningTag> = v
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let mark = t.get("mark")?.as_str()?.to_string();
            let at = t.get("at")?.as_array()?;
            let at = [at.first()?.as_f64()?, at.get(1)?.as_f64()?];
            (has_row(&mark) && at.iter().all(|c| c.is_finite())).then(|| OpeningTag { mark, at, ..OpeningTag::default() })
        })
        .take(MAX_ROWS)
        .collect();
    // The marks drawn in tag symbol blocks that are window types' (Q6931): those windows' tags.
    let window_row = |m: &str| rows.iter().any(|r| r.kind == FamilyKind::Window && r.mark.trim().eq_ignore_ascii_case(m.trim()));
    let mut tags = tags;
    let symbol: Vec<OpeningTag> = v
        .get("symbol_tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let mark = t.get("mark")?.as_str()?.trim().to_string();
            let at = t.get("at")?.as_array()?;
            let at = [at.first()?.as_f64()?, at.get(1)?.as_f64()?];
            (window_row(&mark) && at.iter().all(|c| c.is_finite())).then(|| OpeningTag { mark, at, ..OpeningTag::default() })
        })
        .take(MAX_ROWS)
        .collect();
    for t in symbol {
        if tags.len() >= MAX_ROWS {
            break;
        }
        if !tags.iter().any(|o| o.mark.eq_ignore_ascii_case(&t.mark) && o.at == t.at) {
            tags.push(t);
        }
    }
    // The set's window tag symbol, as its window types' marks are drawn (Q6910).
    let window_tag = v
        .get("schedules")?
        .as_array()?
        .iter()
        .filter(|f| f.get(key::KIND).and_then(Value::as_str) == Some("window"))
        .find_map(|f| f.get("tag_symbol").and_then(Value::as_str).map(str::to_string));
    Some(cadaddy_walk3d::Schedule { rows, tags, window_tag })
}

/// How far a pair's other drawn leaf's hinge may stand from the row's width off the tagged
/// leaf's, and how much wider or narrower its leaf may be (fractions).
const PAIR_HINGE_SLACK: f64 = 0.15;
const PAIR_LEAF_SLACK: f64 = 0.25;

/// WALLGEN: each opening nearest a tag (within 6 feet) takes its schedule row's kind, width and
/// heights (sheet units above the floor), and its mark (`marks`). `keep` says which tags are the
/// rows' (Q6910: a window row's mark printed in another trade's tag symbol is none of its). A pair
/// whose two leaves the plan draws gives both leaves the row's heights and mark. A door row no
/// plan tags goes to the one untagged drawn door of its width (`by_size`, Q6874).
pub(crate) fn size_openings(
    sp: &cadaddy_walk3d::BuildingSpec,
    ops: &mut [super::perceive::geometry::Opening],
    fitted: &mut std::collections::HashMap<Handle, (Option<f64>, Option<f64>)>,
    marks: &mut std::collections::HashMap<Handle, String>,
    by_size: &mut std::collections::HashSet<Handle>,
    upf: f64,
    keep: &dyn Fn(&cadaddy_walk3d::OpeningTag, &ScheduleRow) -> bool,
) {
    if sp.schedule.rows.is_empty() {
        return;
    }
    let k = upf / 12.0;
    for tag in &sp.schedule.tags {
        let Some(r) = sp.schedule.row(&tag.mark).filter(|r| keep(tag, r)) else { continue };
        let at = Vec2::new(tag.at[0], tag.at[1]);
        let Some(oi) = ops
            .iter()
            .enumerate()
            .filter(|(_, o)| o.at.dist(at) <= 72.0 * k)
            .min_by(|a, b| a.1.at.dist(at).total_cmp(&b.1.at.dist(at)))
            .map(|(i, _)| i)
        else {
            continue;
        };
        // A pair drawn with both its leaves (Q6874): the row's width is twice the tagged leaf's
        // and the plan draws the other leaf's swing at the far jamb. Both leaves are the row's
        // door at their drawn widths (the build makes them one door of two leaves), never a
        // second leaf hung over the drawn one.
        let partner = ops.get(oi).and_then(|o| {
            let w =
                r.width_in.map(|w| w * k).filter(|w| r.kind == FamilyKind::Door && o.swing.is_some() && super::wallgen::pair_of_leaf(*w, o.width))?;
            ops.iter().position(|p| {
                p.handle != o.handle
                    && p.kind == "door"
                    && p.swing.is_some()
                    && (p.at.dist(o.at) - w).abs() <= PAIR_HINGE_SLACK * w
                    && (p.width - o.width).abs() <= PAIR_LEAF_SLACK * o.width
            })
        });
        let mark: String = r.mark.trim().chars().take(40).collect();
        // A schedule row's TYPE selects the spec family whose name matches: its width (when the
        // row has none), head and sill override the defaults.
        let family = r.kind_type.as_ref().and_then(|ty| sp.family_by_type(r.kind, ty));
        let (mut head, mut sill) = r.heights(sp.openings.window_sill_ft);
        if let Some(f) = family {
            if let Some(fh) = f.head_ft {
                head = Some(fh);
            }
            if f.sill_ft.is_some() {
                sill = f.sill_ft;
            }
        }
        if let Some(j) = partner {
            if let Some(o) = ops.get_mut(oi) {
                o.kind = "door";
                marks.insert(o.handle, mark.clone());
                fitted.insert(o.handle, (head.map(|h| h * upf), sill.map(|s| s * upf)));
            }
            if let Some(p) = ops.get_mut(j) {
                marks.insert(p.handle, mark);
                fitted.insert(p.handle, (head.map(|h| h * upf), sill.map(|s| s * upf)));
            }
            continue;
        }
        let Some(o) = ops.get_mut(oi) else { continue };
        o.kind = if r.kind == FamilyKind::Door { "door" } else { "window" };
        marks.insert(o.handle, mark);
        if let Some(w) = r.width_in {
            let new_w = w * k;
            // When the opening has a swing (arc endpoints), scale the endpoints to the schedule
            // width so the wall cut and door leaf use the schedule width, not the drawn radius.
            // A pair's width over one drawn leaf (about twice its swing) keeps the leaf as drawn:
            // the build hangs the other leaf at the far jamb (Q6729).
            if let Some((_, ref mut ends)) = o.swing {
                let ratio = if o.width > 1e-9 { new_w / o.width } else { 1.0 };
                if (ratio - 1.0).abs() > 1e-9 && !super::wallgen::pair_of_leaf(new_w, o.width) {
                    for e in ends.iter_mut() {
                        *e = o.at + (*e - o.at) * ratio;
                    }
                }
            }
            o.width = new_w;
        }
        if r.width_in.is_none()
            && let Some(fw) = family.and_then(|f| f.width_in)
        {
            o.width = fw * k;
        }
        fitted.insert(o.handle, (head.map(|h| h * upf), sill.map(|s| s * upf)));
    }
    // A door row no plan tags (Q6874) is the one drawn swing no tag names whose leaf is the row's
    // width: the sizes agree, and no other untagged swing could be it. Two or more such swings,
    // or none, and the row stays unbuilt (reported missing) and the swings unsure.
    let tagged: std::collections::HashSet<String> = sp.schedule.tags.iter().map(|t| t.mark.trim().to_ascii_uppercase()).collect();
    let mut taken: std::collections::HashSet<String> = std::collections::HashSet::new();
    for r in sp.schedule.rows.iter().filter(|r| r.kind == FamilyKind::Door) {
        let key = r.mark.trim().to_ascii_uppercase();
        let Some(w) = r.width_in.map(|w| w * k) else { continue };
        if key.is_empty() || tagged.contains(&key) || !taken.insert(key) {
            continue;
        }
        let fits: Vec<usize> = ops
            .iter()
            .enumerate()
            .filter(|(_, o)| o.kind == "door" && o.swing.is_some() && !marks.contains_key(&o.handle) && (o.width - w).abs() <= SAME_SIZE_IN * k)
            .map(|(i, _)| i)
            .take(2)
            .collect();
        let [only] = fits.as_slice() else { continue };
        let Some(o) = ops.get(*only) else { continue };
        let (head, sill) = r.heights(sp.openings.window_sill_ft);
        marks.insert(o.handle, r.mark.trim().chars().take(40).collect());
        by_size.insert(o.handle);
        fitted.insert(o.handle, (head.map(|h| h * upf), sill.map(|s| s * upf)));
    }
}

/// How near a drawn leaf's width and an untagged door row's width agree, inches.
const SAME_SIZE_IN: f64 = 1.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_columns() {
        assert_eq!(size("3'-0\" x 7'-0\""), Some((36.0, 84.0)));
        assert_eq!(size("36X84"), Some((36.0, 84.0)));
        assert_eq!(size("3070"), Some((36.0, 84.0)));
        assert_eq!(size("2868"), Some((32.0, 80.0)));
        assert_eq!(size("door"), None);
        assert_eq!(column("MARK"), Some(Col::Mark));
        assert_eq!(column("DOOR NO."), Some(Col::Mark));
        assert_eq!(column("WIDTH"), Some(Col::Width));
        assert_eq!(column("FIRE RATING"), Some(Col::Fire));
        assert_eq!(column("HDW SET"), Some(Col::Hardware));
        assert_eq!(column("REMARKS"), None);
        assert_eq!(kind_of("WINDOW SCHEDULE"), Some(FamilyKind::Window));
        // Q6955: a quantity column, its counts whole numbers up to `MAX_QTY`.
        for h in ["QTY", "QTY.", "QUANTITY", "WINDOW QTY"] {
            assert_eq!(column(h), Some(Col::Qty), "{h}");
        }
        assert_eq!(
            (quantity("2"), quantity(" (3) "), quantity("0"), quantity("1.5"), quantity("1000"), quantity("")),
            (Some(2), Some(3), None, None, None, None)
        );
    }

    #[test]
    fn title_block_fields_are_no_mark_headings_or_marks() {
        for h in ["MARK", "NO.", "DOOR NO.", "DOOR #", "WINDOW MARK", "TAG", "NUMBER", "OPENING NO"] {
            assert_eq!(column(h), Some(Col::Mark), "{h}");
        }
        for h in ["PROJECT NO.", "SHEET NO.", "JOB NUMBER", "DRAWING NO", "EQUIPMENT TAG"] {
            assert_ne!(column(h), Some(Col::Mark), "{h}");
        }
        for m in ["12", "12A", "D-12", "W1", "A", "SF", "1.01"] {
            assert!(mark_like(m), "{m}");
        }
        for m in ["DRAWN BY", "DATE", "ISSUED", "NO.", "BY", "REV", "D1 D3", "SEE NOTE 4", "WALL/FLOOR", ""] {
            assert!(!mark_like(m), "{m}");
        }
        assert_eq!(schedule_kind("FINISH SCHEDULE"), None);
        assert_eq!(schedule_kind("DOOR AND FRAME SCHEDULE"), Some(FamilyKind::Door));
        assert_eq!(schedule_kind(""), Some(FamilyKind::Door));
    }

    #[test]
    fn rows_fit_the_schedules_marks() {
        let r = |m: &str, w: Option<f64>| ScheduleRow {
            kind: FamilyKind::Door,
            mark: m.into(),
            width_in: w,
            height_in: None,
            sill_ft: None,
            head_ft: None,
            kind_type: None,
            frame: None,
            fire_rating: None,
            hardware: None,
            qty: None,
        };
        let rows = vec![r("D1", Some(36.0)), r("D2", Some(36.0)), r("D3", Some(36.0)), r("L", Some(36.0)), r("D4", None)];
        let kept: Vec<String> = fitting(rows).into_iter().map(|x| x.mark).collect();
        assert_eq!(kept, vec!["D1", "D2", "D3"]);
        // Window types of letters alone keep theirs.
        let rows = vec![r("A", Some(48.0)), r("B", Some(36.0)), r("C", Some(24.0))];
        assert_eq!(fitting(rows).len(), 3);
        // A 9" "door" is a note's figure read into a size column (Q6711), not an opening.
        let kept: Vec<String> = fitting(vec![r("1", Some(9.0)), r("2", Some(36.0))]).into_iter().map(|x| x.mark).collect();
        assert_eq!(kept, vec!["2"]);
    }

    /// A `schedules.read` answer's rows go back as the spec's schedule with the tags that name a
    /// row; an answer with no row (a set with no door schedule) gives none.
    #[test]
    fn read_back_keeps_rows_and_the_tags_naming_them() {
        let v = json!({
            "schedules": [{"kind": "door", "rows": [
                {"kind": "door", "mark": "101", "width_in": 36.0, "fire_rating": "20 MIN", "hardware": "3"}
            ]}],
            "tags": [
                {"mark": "101", "at": [10.0, 20.0], "handle": "1A", "row": true},
                {"mark": "Q", "at": [5.0, 5.0], "handle": "1B", "row": false}
            ]
        });
        let sc = read_back(&v).unwrap_or_default();
        assert_eq!(sc.rows.len(), 1);
        assert_eq!(sc.rows.first().and_then(|r| r.fire_rating.as_deref()), Some("20 MIN"));
        assert_eq!(sc.tags.iter().map(|t| (t.mark.as_str(), t.at)).collect::<Vec<_>>(), vec![("101", [10.0, 20.0])]);
        assert!(read_back(&json!({"schedules": [], "tags": [{"mark": "101", "at": [0.0, 0.0]}]})).is_none());
    }

    /// A print's tag symbol arrives as a block whose visible `TAG` attribute holds the mark
    /// (Q6931: a window type's diamond on a shell plan): its mark and where the symbol stands
    /// are read, as is a mark drawn as text in an outline; an invisible one, a long one, and a
    /// block named for a tag (read by [`tags`]) are not read again.
    #[test]
    fn marks_in_tag_symbol_blocks_are_read() {
        use cadaddy_doc::{Attrib, AttribModes, AttribProps, Common, HAlign, Insert, VAlign};
        use cadaddy_geom::Vec3;
        let mut d = Drawing::default();
        let attr = |v: &str, invisible: bool| Attrib {
            tag: "TAG".into(),
            text: cadaddy_doc::Text {
                insert: Vec3::new(0.0, 0.0, 0.0),
                align_pt: None,
                height: 4.0,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: String::new(),
                halign: HAlign::default(),
                valign: VAlign::default(),
            },
            invisible,
            constant: false,
            prompt: String::new(),
            props: AttribProps::default(),
            multiline: None,
            modes: AttribModes::default(),
        };
        for (block, x, v, invisible) in [
            ("SYM-7", 10.0, "W-2", false),
            ("SYM-7", 50.0, "W-3", false),
            ("SYM-7", 90.0, "W-4", true),
            ("SYM-7", 130.0, "A NOTE TOO LONG", false),
            ("WINTAG", 170.0, "W-5", false),
        ] {
            let ins = Insert {
                block: block.into(),
                insert: Vec3::new(x, 20.0, 0.0),
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs: vec![attr(v, invisible)],
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            };
            d.add(&cadaddy_doc::Space::Model, Common::default(), EntityKind::Insert(ins)).ok();
        }
        let ents = plan_objects(&d);
        let got: Vec<(String, f64)> = symbol_tags(&ents, &[]).into_iter().map(|(m, at, _)| (m, at.x)).collect();
        assert_eq!(got, vec![("W-2".to_string(), 10.0), ("W-3".to_string(), 50.0)]);
    }

    /// The symbol tags of an answer go back as the window types' tags (Q6931), never as a
    /// door's (a door tag's own reader is [`tags`]), and one already read as text is not two.
    #[test]
    fn read_back_keeps_symbol_tags_of_window_rows() {
        let v = json!({
            "schedules": [
                {"kind": "door", "rows": [{"kind": "door", "mark": "101", "width_in": 36.0}]},
                {"kind": "window", "rows": [{"kind": "window", "mark": "W-2", "width_in": 120.0}, {"kind": "window", "mark": "W-3", "width_in": 96.0}]}
            ],
            "tags": [{"mark": "W-3", "at": [50.0, 20.0], "handle": "1A", "row": true}],
            "symbol_tags": [
                {"mark": "W-2", "at": [10.0, 20.0], "handle": "1B"},
                {"mark": "W-3", "at": [50.0, 20.0], "handle": "1C"},
                {"mark": "101", "at": [90.0, 20.0], "handle": "1D"},
                {"mark": "W-9", "at": [130.0, 20.0], "handle": "1E"}
            ]
        });
        let sc = read_back(&v).unwrap_or_default();
        let mut got: Vec<(&str, [f64; 2])> = sc.tags.iter().map(|t| (t.mark.as_str(), t.at)).collect();
        got.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(got, vec![("W-2", [10.0, 20.0]), ("W-3", [50.0, 20.0])]);
    }
}
