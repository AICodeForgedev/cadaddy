//! Which tags printed beside device symbols are device types: the ones the sheet's legend and
//! fixture/device schedules list, plus the marks every electrical set uses (`S3`, `OS`, `EF`).
//! Notes, sheet numbers, keynote numbers, lowercase switch legs and dimension text never are;
//! a tag the legend doesn't list is an unknown, for the caller to ask about when it repeats.

use crate::sheet_facts::{TextItem, is_type_tag};
use cadaddy_geom::Vec2;
use cadaddy_walk3d::marks::bare_mark;
use std::collections::{BTreeMap, BTreeSet};

/// Most legend/schedule headings read on one sheet.
const MAX_TABLES: usize = 40;
/// Most rows read from one table.
const MAX_ROWS: usize = 400;
/// A table's rows reach at most this many heading heights below the heading.
const MAX_DEPTH: f64 = 220.0;
/// A table's text starts at most this many heading heights left of the heading, and ends
/// at most this many right of it.
const LEFT_REACH: f64 = 12.0;
const RIGHT_REACH: f64 = 140.0;
/// A blank band this many text heights tall ends a table.
const ROW_GAP: f64 = 7.0;
/// A table must list at least this many type tags to count (a lone "SEE LEGEND" note doesn't).
const MIN_TAG_ROWS: usize = 2;

/// The device types a sheet lists, and where its legends and schedules sit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Legend {
    /// Type tags from the legends' and schedules' first column (`A`, `B2`, `OS`).
    pub types: BTreeSet<String>,
    /// Each table's extent `[x0, y0, x1, y1]`: symbols drawn there are samples, not devices.
    pub regions: Vec<[f64; 4]>,
    /// Each type's row: its table and what the row says after the type (a type's first row wins).
    pub rows: BTreeMap<String, LegendRow>,
    /// The other marks a table's type column lists that are no device type (an equipment or
    /// fixture mark with its number, `WH-4` in a casework and plumbing fixture schedule): that
    /// table names them, so a plan's tag of one is that row's (Q6916). Never a device type.
    pub marks: BTreeSet<String>,
}

/// One legend or schedule row: the table's heading and the row's other texts, left to right
/// (`LIGHT FIXTURE SCHEDULE`, `2X4 LED TROFFER 120`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LegendRow {
    pub table: String,
    pub description: String,
}

/// A row's type sits within this many heading heights of the table's first column.
const TYPE_COLUMN_H: f64 = 3.0;
/// Longest description kept from one row.
const MAX_DESCRIPTION: usize = 200;

impl Legend {
    /// Whether `p` lies inside one of the legends or schedules.
    pub fn covers(&self, p: Vec2) -> bool {
        self.regions.iter().any(|r| r[0] <= p.x && p.x <= r[2] && r[1] <= p.y && p.y <= r[3])
    }

    /// Adds another sheet's legend.
    pub fn merge(&mut self, other: Legend) {
        self.types.extend(other.types);
        self.regions.extend(other.regions);
        for (k, v) in other.rows {
            self.rows.entry(k).or_insert(v);
        }
        self.marks.extend(other.marks);
    }
}

/// What a symbol's tag says about the symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagVerdict {
    /// A device of this type.
    Device(String),
    /// Not a device mark; the reason (`lettering`, `sheet number`).
    NotDevice(&'static str),
    /// Shaped like a type tag but not in the legend: ask when it repeats.
    Unlisted(String),
}

/// Whether a heading names a table of device types: a symbol/electrical legend or a
/// fixture/luminaire/device/equipment schedule. Panel, door, room and wall tables don't.
pub fn is_device_table_heading(t: &str) -> bool {
    let u = t.trim().to_ascii_uppercase();
    if u.len() > 60 || crate::wordrules::words("devices.not_device_heading_words").iter().any(|w| u.contains(w)) {
        return false;
    }
    if u.contains("LEGEND") {
        return true;
    }
    u.contains("SCHEDULE") && crate::wordrules::words("devices.device_heading_words").iter().any(|w| u.contains(w))
}

/// Whether a heading's table lists device types ([`read_legend`]): a device table
/// ([`is_device_table_heading`]) that isn't another trade's ([`NOT_DEVICE_TYPES`]).
pub fn lists_device_types(t: &str) -> bool {
    let u = t.trim().to_ascii_uppercase();
    is_device_table_heading(&u) && !crate::wordrules::words("devices.not_device_table_words").iter().any(|w| u.contains(w))
}

/// Most designations kept from one set.
const MAX_DESIGNATIONS: usize = 200;

/// A legend's designations: its `KEY=MEANING` lines (`3=3-WAY`, `D=DIMMER- REFER TO LIGHTING
/// CONTROLS SCHEDULE`, `OS2=WALL MOUNTED OCCUPANCY SENSOR WSXA-PDT-D`), the meaning by its key
/// (one to three capitals or digits). A key's first line wins.
pub fn designations(texts: &[TextItem]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for t in texts {
        if out.len() >= MAX_DESIGNATIONS {
            break;
        }
        let Some((k, v)) = t.value.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        let key = (1..=3).contains(&k.len()) && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if key && v.len() <= 80 && v.chars().filter(char::is_ascii_alphabetic).count() >= 3 {
            out.entry(k.to_string()).or_insert_with(|| v.to_string());
        }
    }
    out
}

/// The legends and device schedules among a sheet's texts: each table's type tags (the first
/// text of each row) and extent.
pub fn read_legend(texts: &[TextItem]) -> Legend {
    let mut out = Legend::default();
    let headings = texts.iter().filter(|t| lists_device_types(&t.value) && t.height > 0.0 && t.height.is_finite()).take(MAX_TABLES);
    for h in headings {
        let hh = h.height;
        let (x0, x1) = (h.at.x - LEFT_REACH * hh, h.at.x + RIGHT_REACH * hh);
        let mut below: Vec<&TextItem> = texts
            .iter()
            .filter(|t| !std::ptr::eq(*t, h) && t.at.x >= x0 && t.at.x <= x1 && t.at.y < h.at.y - 0.2 * hh && t.at.y > h.at.y - MAX_DEPTH * hh)
            .collect();
        below.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
        // Another table beside this one (an ABBREVIATIONS list, another legend or schedule)
        // headed right of this heading and no higher than it: the lettering under it and right of
        // where it starts is that table's, never words of this table's rows (Q6683).
        let others: Vec<&TextItem> = texts
            .iter()
            .filter(|o| !std::ptr::eq(*o, h) && o.height.is_finite() && o.height > 0.0 && other_table_heading(&o.value))
            .filter(|o| o.at.x > h.at.x + TYPE_COLUMN_H * hh && o.at.x <= x1 && o.at.y <= h.at.y + 2.0 * hh)
            .take(MAX_TABLES)
            .collect();
        // A schedule's columns may stand far apart; a legend's description is one run of words.
        let gap_ends = !h.value.to_ascii_uppercase().contains("SCHEDULE");
        let foreign =
            |t: &TextItem| !std::ptr::eq(t, h) && others.iter().any(|o| !std::ptr::eq(*o, t) && t.at.y < o.at.y && t.at.x >= o.at.x - 2.0 * o.height);
        // Rows, top down, until a blank band. A row is the lettering on its first text's line: a
        // text a little lower than the one before it but a whole line under the row's first is
        // the next row's (two lists' lines of other spacings never chain into one row, Q6683).
        let mut rows: Vec<Vec<&TextItem>> = Vec::new();
        let mut last_y = h.at.y;
        let mut last_h = hh;
        let mut row_line = (f64::INFINITY, hh);
        for t in below {
            let gap = last_y - t.at.y;
            if gap > ROW_GAP * last_h.max(t.height) {
                break;
            }
            match rows.last_mut() {
                Some(row) if row_line.0 - t.at.y <= 0.5 * t.height.min(row_line.1) => row.push(t),
                _ => {
                    row_line = (t.at.y, t.height);
                    if rows.len() >= MAX_ROWS {
                        break;
                    }
                    rows.push(vec![t]);
                }
            }
            last_y = t.at.y;
            last_h = t.height;
        }
        // Its type column: the first column of the rows (a neighbouring table the rows run into,
        // an ABBREVIATIONS list beside a legend, keys its own words: `C` CONDUIT is no type).
        let firsts: Vec<&TextItem> = rows.iter().filter_map(|row| row.iter().copied().min_by(|a, b| a.at.x.total_cmp(&b.at.x))).collect();
        let column = firsts.iter().map(|t| t.at.x).fold(f64::INFINITY, f64::min);
        // An ABBREVIATIONS list among the rows: the keys under its header are words, not types.
        let abbreviations: Vec<Vec2> =
            rows.iter().flatten().filter(|t| t.value.to_ascii_uppercase().contains("ABBREVIATION")).map(|t| t.at).collect();
        let abbreviated = |t: &TextItem| abbreviations.iter().any(|a| t.at.y < a.y && (t.at.x - a.x).abs() <= TYPE_COLUMN_H * hh);
        let mut tags = BTreeSet::new();
        let mut listed = BTreeSet::new();
        let mut marks = BTreeSet::new();
        let mut described: Vec<(String, LegendRow)> = Vec::new();
        let mut ext = [h.at.x, h.at.y + hh, h.at.x, h.at.y];
        // The last type-column row (a symbol's), and the last of its keyed lines with where its
        // words start: a `W/B= EXTERIOR BULLET CAMERA ...` line under a CAMERA row, and the lines
        // it runs on to.
        let mut parent: Option<(usize, String)> = None;
        let mut keyed: Option<(usize, f64)> = None;
        for (row, first) in rows.iter().zip(&firsts) {
            let in_column = first.at.x - column <= TYPE_COLUMN_H * hh;
            if !in_column && let Some((p, symbol_words)) = &parent {
                let p = *p;
                if let Some((key, words, x)) = keyed_line(row) {
                    let description = clip(&format!("{symbol_words}: {words}"));
                    let row = LegendRow { table: h.value.trim().to_string(), description };
                    tags.insert(key.clone());
                    listed.insert(key.clone());
                    // The symbol row's own key refines into its keyed line; another key is a row.
                    match described.iter().position(|(k, _)| *k == key) {
                        Some(i) if i == p => {
                            if let Some(d) = described.get_mut(i) {
                                d.1 = row;
                            }
                            keyed = Some((i, x));
                        }
                        Some(_) => keyed = None,
                        None => {
                            described.push((key, row));
                            keyed = Some((described.len() - 1, x));
                        }
                    }
                } else if let Some((i, x)) = keyed
                    && first.at.x >= x - TYPE_COLUMN_H * hh
                    && let Some(d) = described.get_mut(i)
                {
                    // A keyed line's words run on to the next line.
                    let more: Vec<&str> = sorted_values(row);
                    d.1.description = clip(&format!("{} {}", d.1.description, more.join(" ")));
                } else {
                    keyed = None;
                }
                if is_type_tag(bare_mark(&first.value)) {
                    tags.insert(bare_mark(&first.value).to_string());
                }
                for t in row {
                    ext =
                        [ext[0].min(t.at.x), ext[1].min(t.at.y), ext[2].max(t.at.x + t.height * t.value.chars().count() as f64), ext[3].max(t.at.y)];
                }
                continue;
            }
            keyed = None;
            // A mark printed in quotes or brackets is the mark inside them (Q6745).
            if is_type_tag(bare_mark(&first.value)) {
                let tag = bare_mark(&first.value).to_string();
                tags.insert(tag.clone());
                let description = (first.at.x - column <= TYPE_COLUMN_H * hh && !abbreviated(first) && !foreign(first))
                    .then(|| row_description(first, row, &foreign, gap_ends))
                    .filter(|d| abbreviation_pairs(d) < MIN_ABBREVIATION_PAIRS);
                if let Some(description) = description {
                    parent = Some((described.len(), description.clone()));
                    described.push((tag.clone(), LegendRow { table: h.value.trim().to_string(), description }));
                    listed.insert(tag);
                } else if in_column {
                    parent = None;
                }
            } else if in_column {
                parent = None;
                // A numbered mark in the type column (`WH-4`): no device type, but the table's.
                let mark = bare_mark(&first.value);
                if mark.contains(|c: char| c.is_ascii_digit()) && crate::fixture_schedule::is_fixture_tag(mark) && marks.len() < MAX_ROWS {
                    marks.insert(mark.to_string());
                }
            }
            for t in row {
                ext = [ext[0].min(t.at.x), ext[1].min(t.at.y), ext[2].max(t.at.x + t.height * t.value.chars().count() as f64), ext[3].max(t.at.y)];
            }
        }
        if tags.len() < MIN_TAG_ROWS {
            continue;
        }
        out.marks.extend(marks);
        // Room for the symbols drawn left of the first column and the last row's height.
        let pad = 2.0 * hh;
        out.regions.push([ext[0] - pad, ext[1] - pad, ext[2] + pad, ext[3] + pad]);
        out.types.extend(listed);
        for (tag, row) in described {
            out.rows.entry(tag).or_insert(row);
        }
    }
    out
}

/// Whether a text heads another table than a device legend's own rows: a legend's, a
/// schedule's or an abbreviation list's heading (`ABBREVIATIONS`, `MARKS AND SYMBOLS LEGEND`).
/// A column's header (`SYMBOL`, `DESCRIPTION`, `NOTES`) is none.
fn other_table_heading(t: &str) -> bool {
    let u = t.trim().to_ascii_uppercase();
    u.len() <= 60 && (is_device_table_heading(&u) || u.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.starts_with(ABBREVIATION)))
}

/// The word an abbreviation list's heading starts with.
const ABBREVIATION: &str = "ABBREVIATION";

/// A type row's description: its other texts left to right, leaving out another table's
/// (`foreign`); in a legend (`gap_ends`) up to the first gap wider than [`DESCRIPTION_GAP_H`]
/// text heights (a title block's or a far table's lettering on the same line is no part of it);
/// cut to [`MAX_DESCRIPTION`].
fn row_description(first: &TextItem, row: &[&TextItem], foreign: &dyn Fn(&TextItem) -> bool, gap_ends: bool) -> String {
    let mut rest: Vec<&TextItem> = row.iter().copied().filter(|t| !std::ptr::eq(*t, first) && !foreign(t)).collect();
    rest.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let mut words: Vec<&str> = Vec::new();
    let mut end = first.at.x + LETTER_W * first.height * first.value.chars().count() as f64;
    for t in rest {
        if gap_ends && t.at.x - end > DESCRIPTION_GAP_H * t.height.max(first.height) {
            break;
        }
        end = end.max(t.at.x + LETTER_W * t.height * t.value.chars().count() as f64);
        let v = t.value.trim();
        if !v.is_empty() {
            words.push(v);
        }
    }
    clip(&words.join(" "))
}

/// A gap wider than this many text heights between a row's texts ends its description.
const DESCRIPTION_GAP_H: f64 = 30.0;

/// How many abbreviations a description spells out (`DR - DOOR OD - OUTSIDE DIAMETER`: two): a
/// key of one to four capitals, a dash or `=` on its own, then a word.
fn abbreviation_pairs(description: &str) -> usize {
    let words: Vec<&str> = description.split_whitespace().collect();
    words
        .windows(3)
        .filter(|w| match w {
            [k, sep, word] => {
                (1..=4).contains(&k.len())
                    && k.chars().all(|c| c.is_ascii_uppercase())
                    && matches!(*sep, "-" | "=" | "\u{2013}")
                    && word.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            }
            _ => false,
        })
        .count()
}

/// A description spelling out this many abbreviations is an abbreviation list's lines, never a
/// device type's row.
const MIN_ABBREVIATION_PAIRS: usize = 2;

/// A legend line that keys a mark under a symbol's row (`C = CEILING MOUNTED DOME`, `W/B=
/// EXTERIOR BULLET`, `CA = ...`): its first text a mark ([`is_type_tag`], or capitals with a `/`:
/// [`slashed_mark`]) followed by `=` (in the same text or the next), then words. The mark, the
/// words after the `=`, and where the words start. None for any other line (`+60" = MOUNT AT 60"`
/// starts with no mark).
pub fn keyed_line(row: &[&TextItem]) -> Option<(String, String, f64)> {
    let texts = run_of(row);
    let first = texts.first()?;
    let (key, after, rest_from) = match first.value.split_once('=') {
        Some((k, a)) => (k.trim().to_string(), a.trim().to_string(), 1),
        None => {
            let next = texts.get(1)?;
            let a = next.value.trim().strip_prefix('=')?;
            (first.value.trim().to_string(), a.trim().to_string(), 2)
        }
    };
    if !(is_type_tag(&key) || keyed_mark(&key)) {
        return None;
    }
    let mut words: Vec<&str> = Vec::new();
    if !after.is_empty() {
        words.push(after.as_str());
    }
    words.extend(texts.iter().skip(rest_from).map(|t| t.value.trim()).filter(|v| !v.is_empty()));
    if words.iter().map(|w| w.chars().filter(char::is_ascii_alphabetic).count()).sum::<usize>() < 3 {
        return None;
    }
    let x = texts.get(rest_from).map_or(first.at.x, |t| t.at.x);
    Some((key, words.join(" "), x))
}

/// A mark only a legend's keyed line makes one ([`keyed_line`]): capitals split by one `/`
/// ([`slashed_mark`]), or one to three capitals that plan notes also use (`W`: with), where the
/// legend says `W = ...`.
pub fn keyed_mark(t: &str) -> bool {
    let t = t.trim();
    slashed_mark(t) || ((1..=3).contains(&t.len()) && t.chars().all(|c| c.is_ascii_uppercase()))
}

/// A mark of capitals split by one `/` (`W/B`, `F/S`): three to six characters.
pub fn slashed_mark(t: &str) -> bool {
    let t = t.trim();
    let n = t.chars().count();
    (3..=6).contains(&n)
        && t.matches('/').count() == 1
        && !t.starts_with('/')
        && !t.ends_with('/')
        && t.chars().all(|c| c.is_ascii_uppercase() || c == '/')
}

/// A row's texts left to right while they run on (each starts within [`RUN_GAP_H`] heights of
/// where the one before it ends, a letter taken as [`LETTER_W`] of its height wide): the next
/// table across the sheet (an ABBREVIATIONS list beside the legend) is no part of the line.
fn run_of<'a>(row: &[&'a TextItem]) -> Vec<&'a TextItem> {
    let mut texts: Vec<&TextItem> = row.to_vec();
    texts.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let mut out: Vec<&TextItem> = Vec::new();
    for t in texts {
        if let Some(last) = out.last() {
            let end = last.at.x + LETTER_W * last.height * last.value.chars().count() as f64;
            if t.at.x - end > RUN_GAP_H * last.height.max(t.height) {
                break;
            }
        }
        out.push(t);
    }
    out
}

/// [`run_of`]'s texts, blanks left out.
fn sorted_values<'a>(row: &[&'a TextItem]) -> Vec<&'a str> {
    run_of(row).into_iter().map(|t| t.value.trim()).filter(|v| !v.is_empty()).collect()
}

/// A letter's width over its height, for where a line of lettering ends.
const LETTER_W: f64 = 0.75;
/// A gap wider than this many text heights ends a line of lettering.
const RUN_GAP_H: f64 = 3.0;

/// A description cut to [`MAX_DESCRIPTION`] at a character boundary.
fn clip(text: &str) -> String {
    let mut out = text.trim().to_string();
    if out.len() > MAX_DESCRIPTION {
        let cut = (0..=MAX_DESCRIPTION).rev().find(|i| out.is_char_boundary(*i)).unwrap_or(0);
        out.truncate(cut);
    }
    out
}

/// Whether `tag` is a mark electrical sets use without listing it.
pub fn is_known_mark(tag: &str) -> bool {
    crate::wordrules::words("devices.known_marks").contains(&tag.trim())
}

/// A sheet number in the forms a tag could print it (`E-1` and `E1`).
pub fn sheet_number_forms(number: &str) -> Vec<String> {
    let n = number.trim();
    if n.is_empty() {
        return Vec::new();
    }
    let plain: String = n.chars().filter(|c| *c != '-').collect();
    if plain == n { vec![n.to_string()] } else { vec![n.to_string(), plain] }
}

/// What `tag` printed by a symbol is. `legend` is every type the loaded legends and schedules
/// list (empty when none was found: then any tag-shaped mark counts); `learned` are tags an
/// answer made device types; `sheet_numbers` are the set's sheet numbers.
pub fn tag_verdict(tag: &str, legend: &BTreeSet<String>, learned: &BTreeSet<String>, sheet_numbers: &BTreeSet<String>) -> TagVerdict {
    tag_verdict_listed(tag, legend, !legend.is_empty(), learned, sheet_numbers)
}

/// [`tag_verdict`] for a tag on one sheet: `listed` are the types the legends that speak for
/// that sheet list (its own, its trade's); `any_listed`, whether the set has a legend at all
/// (with none, any tag-shaped mark counts; with some, a sheet whose legends list nothing has
/// only the known and learned marks).
pub fn tag_verdict_listed(
    tag: &str,
    listed: &BTreeSet<String>,
    any_listed: bool,
    learned: &BTreeSet<String>,
    sheet_numbers: &BTreeSet<String>,
) -> TagVerdict {
    // A mark printed in quotes or brackets (`"L2"`, `(DX-1)`) is the mark inside them (Q6745).
    let t = bare_mark(tag);
    // A mark with a `/` (`W/B`), or a note's word (`W`), is a device's only where a legend that
    // speaks for the sheet keys it; so is a mark of another shape its legends or schedules list
    // (`L1E`, `DX-1`: a scheduled type with a letter after its number or a dash, Q6745).
    let listed_mark = listed.contains(t) && t.chars().any(|c| c.is_ascii_alphabetic());
    if !is_type_tag(t) && !listed_mark {
        // Lowercase switch legs, keynote numbers, dimensions, notes, long sheet numbers.
        return TagVerdict::NotDevice("lettering");
    }
    if sheet_numbers.contains(t) {
        return TagVerdict::NotDevice("sheet number");
    }
    if learned.contains(t) || !any_listed || listed.contains(t) || is_known_mark(t) {
        return TagVerdict::Device(t.to_string());
    }
    TagVerdict::Unlisted(t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(value: &str, x: f64, y: f64, h: f64) -> TextItem {
        TextItem { value: value.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    /// Q6745: a plan's tag printed in quotes or brackets is the mark inside them, the device of
    /// the type its legend or schedule lists; an inch mark is lettering.
    #[test]
    fn a_tag_in_quotes_or_brackets_is_the_listed_mark_inside_them() {
        let listed: BTreeSet<String> = ["L2", "RF14", "L1E", "DX-1", "7"].iter().map(|t| t.to_string()).collect();
        let none = BTreeSet::new();
        for (printed, mark) in
            [("\"L2\"", "L2"), ("\u{201C}L2\u{201D}", "L2"), ("(RF14)", "RF14"), ("[RF14](a)", "RF14"), ("\"L1E\"", "L1E"), ("(DX-1)", "DX-1")]
        {
            assert_eq!(tag_verdict(printed, &listed, &none, &none), TagVerdict::Device(mark.into()), "{printed}");
        }
        // An inch mark, a number (a numbered schedule's `7` by a symbol is a keynote's), and a
        // mark of that shape no legend lists are lettering.
        for printed in ["6\"", "7", "(7)", "L2E", "DX-2"] {
            assert!(matches!(tag_verdict(printed, &listed, &none, &none), TagVerdict::NotDevice(_)), "{printed}");
        }
        // The legend's own marks so printed are listed without them.
        let texts = [
            t("LEGEND", 0.0, 100.0, 1.5),
            t("\"L2\"", 0.0, 97.0, 1.0),
            t("RECESSED DOWNLIGHT", 6.0, 97.0, 1.0),
            t("(DX-1)", 0.0, 95.0, 1.0),
            t("LINEAR PENDANT", 6.0, 95.0, 1.0),
            t("[F1]", 0.0, 93.0, 1.0),
            t("STRIP LIGHT", 6.0, 93.0, 1.0),
        ];
        let l = read_legend(&texts);
        assert!(l.types.contains("L2") && l.types.contains("F1") && !l.types.iter().any(|t| t.contains(['"', '('])), "{:?}", l.types);
    }

    /// fix-lv-plan-devices-not-read: a low-voltage legend keys its camera types on lines under
    /// the CAMERA row (`C = CEILING MOUNTED DOME ...`, `W/B= EXTERIOR BULLET ...` running on to the
    /// next line), beside an ABBREVIATIONS list on the same lines. Each key is a type with its
    /// line's words (and the lines it runs on to, not the abbreviations); the symbol row's own key
    /// takes its line; a `+60" = MOUNT AT 60"` line keys nothing; the rows after are rows again.
    #[test]
    fn a_legends_keyed_lines_under_a_symbol_row_are_types_of_it() {
        let h = 1.0;
        let texts = [
            t("LEGEND", 0.0, 100.0, 1.5),
            t("SYMBOL", 0.0, 98.0, h),
            t("DESCRIPTION - LOW VOLTAGE DEVICES", 8.0, 98.0, h),
            t("ABBREVIATIONS", 70.0, 98.0, h),
            t("+xx\"", 2.0, 95.0, h),
            t("INSTALL DEVICE AT HEIGHT INDICATED (+60\" = MOUNT AT 60\" AFF)", 8.0, 95.0, h),
            t("TV", 2.0, 92.0, h),
            t("TELEVISION OUTLET", 8.0, 92.0, h),
            t("C", 3.5, 89.0, h),
            t("CAMERA", 8.0, 89.0, h),
            t("C", 10.0, 87.5, h),
            t("=", 12.0, 87.5, h),
            t("CEILING MOUNTED DOME. ONE DROP TO THE HEAD END.", 14.0, 87.5, h),
            t("W =", 10.0, 86.0, h),
            t("DOME CAMERA WALL MOUNTED 8' TO 10' AFF.", 14.0, 86.0, h),
            t("C", 70.0, 86.0, h),
            t("CONDUIT", 76.0, 86.0, h),
            t("W/B=", 10.0, 84.5, h),
            t("EXTERIOR BULLET CAMERA MOUNTED AT 12' TO 18'", 14.0, 84.5, h),
            t("EMT", 70.0, 84.5, h),
            t("FROM GROUND LEVEL.", 14.0, 83.0, h),
            t("WIRELESS ACCESS POINT", 8.0, 81.5, h),
            t("CR", 2.0, 80.0, h),
            t("CARD READER", 8.0, 80.0, h),
            t("PS", 2.0, 78.5, h),
            t("DOOR POWER SUPPLY", 8.0, 78.5, h),
        ];
        let l = read_legend(&texts);
        let types: Vec<&str> = l.types.iter().map(String::as_str).collect();
        assert_eq!(types, ["C", "CR", "PS", "TV", "W", "W/B"], "{l:#?}");
        let row = |k: &str| l.rows.get(k).map(|r| r.description.clone()).unwrap_or_default();
        assert_eq!(row("C"), "CAMERA: CEILING MOUNTED DOME. ONE DROP TO THE HEAD END.");
        assert_eq!(row("W"), "CAMERA: DOME CAMERA WALL MOUNTED 8' TO 10' AFF.");
        assert_eq!(row("W/B"), "CAMERA: EXTERIOR BULLET CAMERA MOUNTED AT 12' TO 18' FROM GROUND LEVEL.");
        assert_eq!(row("CR"), "CARD READER");
        assert_eq!(row("PS"), "DOOR POWER SUPPLY");
        // On a plan the slashed mark is a device where a legend keys it, lettering elsewhere.
        let none = BTreeSet::new();
        assert_eq!(tag_verdict("W/B", &l.types, &none, &none), TagVerdict::Device("W/B".into()));
        let other: BTreeSet<String> = ["A".to_string()].into();
        assert_eq!(tag_verdict("W/B", &other, &none, &none), TagVerdict::NotDevice("lettering"));
        assert_eq!(tag_verdict("W", &l.types, &none, &none), TagVerdict::Device("W".into()));
        assert_eq!(tag_verdict("W", &other, &none, &none), TagVerdict::NotDevice("lettering"));
        assert!(!slashed_mark("/B") && !slashed_mark("W/") && !slashed_mark("A/B/C") && slashed_mark("F/S"));
    }

    #[test]
    fn a_legends_designations_are_its_key_equals_meaning_lines() {
        let texts = [
            t("2=2 POLE", 0.0, 10.0, 1.0),
            t("3=3-WAY", 0.0, 9.0, 1.0),
            t("OS2=WALL MOUNTED OCCUPANCY SENSOR WSXA-PDT-D", 0.0, 8.0, 1.0),
            t("3=SOMETHING ELSE", 0.0, 7.0, 1.0),
            t("1/4\" = 1'-0\"", 0.0, 6.0, 1.0),
            t("+60\" = MOUNT AT 60\"AFF", 0.0, 5.0, 1.0),
            t("X=1", 0.0, 4.0, 1.0),
        ];
        let d = designations(&texts);
        assert_eq!(d.len(), 3, "{d:?}");
        assert_eq!(d["3"], "3-WAY", "a key's first line wins");
        assert_eq!(d["OS2"], "WALL MOUNTED OCCUPANCY SENSOR WSXA-PDT-D");
    }

    /// A made-up lighting fixture schedule and symbol legend in a sheet's right margin, a note
    /// that mentions the legend, and plan lettering below a blank band.
    fn sheet() -> Vec<TextItem> {
        let mut v = vec![
            t("LIGHTING FIXTURE SCHEDULE", 1500.0, 1200.0, 8.0),
            t("TYPE", 1500.0, 1185.0, 5.0),
            t("DESCRIPTION", 1530.0, 1185.0, 5.0),
            t("VOLTS", 1700.0, 1185.0, 5.0),
        ];
        for (i, (ty, d)) in
            [("A", "2X4 LED TROFFER"), ("B2", "6\" LED DOWNLIGHT"), ("XA", "EXIT SIGN, EDGE LIT"), ("L4", "LINEAR LED")].iter().enumerate()
        {
            let y = 1172.0 - 12.0 * i as f64;
            v.push(t(ty, 1500.0, y, 5.0));
            v.push(t(d, 1530.0, y, 5.0));
            v.push(t("120", 1700.0, y, 5.0));
        }
        v.push(t("ELECTRICAL SYMBOL LEGEND", 1500.0, 1000.0, 8.0));
        for (i, (sym, d)) in [("OS", "OCCUPANCY SENSOR"), ("S3", "THREE-WAY SWITCH"), ("WP", "WEATHERPROOF RECEPTACLE")].iter().enumerate() {
            let y = 985.0 - 12.0 * i as f64;
            v.push(t(sym, 1505.0, y, 5.0));
            v.push(t(d, 1530.0, y, 5.0));
        }
        // a note naming the legend, and plan lettering far below the tables
        v.push(t("SEE LEGEND ON SHEET Q-0.1", 200.0, 1300.0, 5.0));
        v.push(t("Q", 1505.0, 600.0, 5.0));
        v.push(t("ZZ", 1510.0, 590.0, 5.0));
        v
    }

    /// Q6916: a schedule's numbered equipment or fixture mark in its type column (`WH-4`, a water
    /// heater in a casework and plumbing fixture schedule) is no device type, but the table lists
    /// it: kept apart in `marks`, so a plan's tag of it is that row's, never a fixture its letters
    /// name. A table too small to count lists none.
    #[test]
    fn a_schedules_numbered_marks_are_listed_but_are_no_device_types() {
        let texts = [
            t("CASEWORK AND PLUMBING FIXTURE SCHEDULE", 0.0, 100.0, 1.5),
            t("LAV", 0.0, 97.0, 1.0),
            t("LAVATORY", 6.0, 97.0, 1.0),
            t("WC", 0.0, 95.0, 1.0),
            t("WATER CLOSET", 6.0, 95.0, 1.0),
            t("WH-4", 0.0, 93.0, 1.0),
            t("WATER HEATER", 6.0, 93.0, 1.0),
            t("FD-12", 0.0, 91.0, 1.0),
            t("FLOOR DRAIN", 6.0, 91.0, 1.0),
            t("2\" CW", 0.0, 89.0, 1.0),
            t("SEE SPEC", 6.0, 89.0, 1.0),
        ];
        let l = read_legend(&texts);
        assert!(l.types.contains("LAV") && l.types.contains("WC"), "{:?}", l.types);
        assert!(!l.types.contains("WH-4") && !l.types.contains("FD-12"), "no device types: {:?}", l.types);
        let want: BTreeSet<String> = ["FD-12", "WH-4"].iter().map(|s| s.to_string()).collect();
        assert_eq!(l.marks, want);
        let mut merged = Legend::default();
        merged.merge(l);
        assert_eq!(merged.marks, want, "a merge keeps them");
        // One type row only: no table, so it lists no marks either.
        let lone = read_legend(&[t("FIXTURE SCHEDULE", 0.0, 100.0, 1.5), t("LAV", 0.0, 97.0, 1.0), t("WH-4", 0.0, 95.0, 1.0)]);
        assert!(lone.types.is_empty() && lone.marks.is_empty(), "{lone:?}");
    }

    #[test]
    fn the_legend_and_schedule_list_the_types() {
        let l = read_legend(&sheet());
        let want: BTreeSet<String> = ["A", "B2", "XA", "L4", "OS", "S3", "WP"].iter().map(|s| s.to_string()).collect();
        assert_eq!(l.types, want);
        assert_eq!(l.regions.len(), 2, "{:?}", l.regions);
        assert!(l.covers(Vec2::new(1495.0, 1160.0)), "a sample symbol beside the schedule");
        assert!(!l.covers(Vec2::new(1505.0, 600.0)), "plan below the blank band");
        assert!(!l.covers(Vec2::new(200.0, 1300.0)), "the note");
    }

    #[test]
    fn notes_and_other_tables_are_not_legends() {
        for h in ["SEE LEGEND ON SHEET E-0.1", "PANEL SCHEDULE LP1", "DOOR SCHEDULE", "WALL LEGEND", "GENERAL NOTES", "KEYNOTES"] {
            assert!(!is_device_table_heading(h), "{h}");
        }
        for h in ["LIGHTING FIXTURE SCHEDULE", "LUMINAIRE SCHEDULE", "ELECTRICAL SYMBOL LEGEND", "Legend", "FAN SCHEDULE"] {
            assert!(is_device_table_heading(h), "{h}");
        }
        // A heading with only one tag row below it is a note, not a table.
        let l = read_legend(&[t("LEGEND", 0.0, 100.0, 5.0), t("A", 0.0, 90.0, 5.0), t("FIXTURE", 20.0, 90.0, 5.0)]);
        assert!(l.types.is_empty() && l.regions.is_empty());
    }

    #[test]
    fn a_row_keeps_its_table_and_description() {
        let l = read_legend(&sheet());
        let a = l.rows.get("A").unwrap_or_else(|| panic!("{:?}", l.rows));
        assert_eq!((a.table.as_str(), a.description.as_str()), ("LIGHTING FIXTURE SCHEDULE", "2X4 LED TROFFER 120"));
        assert_eq!(l.rows.get("OS").map(|r| r.description.as_str()), Some("OCCUPANCY SENSOR"));
        let mut merged = Legend::default();
        merged.merge(l.clone());
        merged.merge(read_legend(&[t("LEGEND", 0.0, 100.0, 5.0), t("A", 0.0, 90.0, 5.0), t("OTHER", 20.0, 90.0, 5.0), t("Q", 0.0, 80.0, 5.0)]));
        assert_eq!(merged.rows["A"].description, "2X4 LED TROFFER 120", "a type's first row wins");
    }

    /// Q6165: a legend whose rows run into the ABBREVIATIONS list beside it (`C` CONDUIT, `P`
    /// POLE) lists only its own types; site, planting and structural tables list none.
    #[test]
    fn abbreviations_and_other_trades_tables_are_not_device_types() {
        let mut v = vec![
            t("ELECTRICAL LEGEND", 1000.0, 1400.0, 7.0),
            t("DESCRIPTION- LOW VOLTAGE DEVICES", 970.0, 1387.0, 5.0),
            t("ABBREVIATIONS", 1230.0, 1387.0, 5.0),
        ];
        for (i, (d, k, m)) in [("TELEPHONE OUTLET", "A", "AMPERE"), ("", "C", "CONDUIT"), ("WIRELESS ACCESS POINT", "G", "GROUND"), ("", "P", "POLE")]
            .iter()
            .enumerate()
        {
            let y = 1373.0 - 7.0 * i as f64;
            if !d.is_empty() {
                v.push(t(d, 970.0, y, 5.0));
            }
            v.push(t(k, 1235.0, y, 5.0));
            v.push(t(m, 1267.0, y, 5.0));
        }
        let l = read_legend(&v);
        assert!(l.types.is_empty() && l.rows.is_empty(), "{:?}", l.types);
        assert_eq!(l.regions.len(), 1, "its symbols are still samples");
        // Its descriptions printed left of where the heading's table reaches: the list's own
        // header says what its keys are.
        let far: Vec<TextItem> = v.iter().map(|x| if x.at.x < 1000.0 { t(&x.value, 850.0, x.at.y, x.height) } else { x.clone() }).collect();
        let l = read_legend(&far);
        assert!(l.types.is_empty() && l.rows.is_empty(), "{:?}", l.types);
        // A legend with its ABBREVIATIONS list under it, in its own column: its types stay its.
        let mut stacked = vec![t("LEGEND", 1000.0, 1400.0, 7.0)];
        for (i, (k, d)) in [("A", "2X4 LED TROFFER"), ("B", "LED DOWNLIGHT"), ("EM", "EMERGENCY BATTERY UNIT")].iter().enumerate() {
            let y = 1386.0 - 9.0 * i as f64;
            stacked.extend([t(k, 1000.0, y, 5.0), t(d, 1030.0, y, 5.0)]);
        }
        stacked.extend([
            t("ABBREVIATIONS", 1000.0, 1350.0, 7.0),
            t("AFF", 1000.0, 1338.0, 5.0),
            t("ABOVE FINISHED FLOOR", 1030.0, 1338.0, 5.0),
            t("GYP", 1000.0, 1329.0, 5.0),
            t("GYPSUM BOARD", 1030.0, 1329.0, 5.0),
        ]);
        let l = read_legend(&stacked);
        let want: BTreeSet<String> = ["A", "B", "EM"].iter().map(|s| s.to_string()).collect();
        assert_eq!(l.types, want, "{:?}", l.rows);
        for h in [
            "PLANT LEGEND",
            "EROSION CONTROL LEGEND",
            "COLUMN FOUNDATION SCHEDULE",
            "WOOD COLUMN SCHEDULE",
            "OCCUPANT LOAD FACTOR LEGEND",
            "MATERIAL LEGEND",
        ] {
            assert!(!lists_device_types(h), "{h}");
        }
        assert!(lists_device_types("LIFE SAFETY LEGEND"), "its pull stations and extinguishers are");
        assert!(is_device_table_heading("PLANT LEGEND"), "still a legend (its rows aren't notes), of no device types");
    }

    /// Q6683: a symbols legend beside an abbreviation list. Its `A` row has no words of its own
    /// on its line; the list's two columns, of other line spacings, print `DR - DOOR` and `OD -
    /// OUTSIDE DIAMETER` a little under it. Those are the list's lines: never words of `A`'s row,
    /// never one row of two lines. A row whose words are abbreviations spelled out is no type;
    /// lettering far along the row's line (a title block's) is no part of its description.
    #[test]
    fn a_rows_words_are_never_another_tables_or_the_next_line() {
        let h = 1.0;
        let mut v = vec![
            t("SYMBOLS LEGEND", 0.0, 100.0, 2.0),
            t("ABBREVIATIONS", 20.0, 100.0, 2.0),
            t("A", 0.0, 90.0, h),
            t("DR - DOOR", 20.0, 89.7, h),
            t("OD - OUTSIDE DIAMETER", 40.0, 89.4, h),
            t("B", 0.0, 87.0, h),
            t("DOOR TAG", 6.0, 87.0, h),
            t("EL - ELEVATION", 20.0, 86.4, h),
        ];
        let l = read_legend(&v);
        let row = |l: &Legend, k: &str| l.rows.get(k).map(|r| r.description.clone());
        assert_eq!(row(&l, "A").as_deref(), Some(""), "{:?}", l.rows);
        assert_eq!(row(&l, "B").as_deref(), Some("DOOR TAG"), "{:?}", l.rows);
        // The same lines with no heading over the list: the two lines still never chain, and a
        // row spelling out abbreviations is none.
        v.retain(|x| x.value != "ABBREVIATIONS");
        let l = read_legend(&v);
        assert_eq!(row(&l, "A").as_deref(), Some("DR - DOOR"), "the line's own text, never the next line's: {:?}", l.rows);
        let joined = vec![
            t("SYMBOLS LEGEND", 0.0, 100.0, 2.0),
            t("A", 0.0, 90.0, h),
            t("DR - DOOR", 6.0, 90.0, h),
            t("OD - OUTSIDE DIAMETER", 20.0, 90.0, h),
            t("C", 0.0, 87.0, h),
            t("CEILING FAN", 6.0, 87.0, h),
            t("WRITTEN CONSENT OF THE DESIGNER", 150.0, 87.0, h),
            t("D", 0.0, 84.0, h),
            t("DUPLEX RECEPTACLE - 20A", 6.0, 84.0, h),
        ];
        let l = read_legend(&joined);
        assert!(!l.types.contains("A") && !l.rows.contains_key("A"), "an abbreviation list's line: {:?}", l.rows);
        assert_eq!(row(&l, "C").as_deref(), Some("CEILING FAN"), "{:?}", l.rows);
        assert_eq!(row(&l, "D").as_deref(), Some("DUPLEX RECEPTACLE - 20A"), "{:?}", l.rows);
        assert_eq!(abbreviation_pairs("DR - DOOR OD - OUTSIDE DIAMETER"), 2);
        assert_eq!(abbreviation_pairs("NIGHT LIGHT - 120V"), 0);
        assert_eq!(abbreviation_pairs("EF-1 EXHAUST FAN"), 0);
    }

    /// Q6165: a sheet's tags are its own legends' types: with a legend in the set, a sheet whose
    /// legends list nothing has only the known and learned marks.
    #[test]
    fn a_sheet_lists_its_own_types() {
        let none = BTreeSet::new();
        let sheets = BTreeSet::new();
        let listed: BTreeSet<String> = ["A".to_string()].into();
        assert_eq!(tag_verdict_listed("A", &listed, true, &none, &sheets), TagVerdict::Device("A".into()));
        assert_eq!(tag_verdict_listed("A", &none, true, &none, &sheets), TagVerdict::Unlisted("A".into()));
        assert_eq!(tag_verdict_listed("EF", &none, true, &none, &sheets), TagVerdict::Device("EF".into()), "a known mark");
        assert_eq!(tag_verdict_listed("A", &none, false, &none, &sheets), TagVerdict::Device("A".into()), "no legend in the set");
    }

    #[test]
    fn verdicts() {
        let legend: BTreeSet<String> = ["A", "B2", "XA"].iter().map(|s| s.to_string()).collect();
        let none = BTreeSet::new();
        let sheets: BTreeSet<String> = sheet_number_forms("Q-7").into_iter().chain(sheet_number_forms("E1")).collect();
        assert_eq!(sheets, ["E1", "Q-7", "Q7"].iter().map(|s| s.to_string()).collect());
        // listed, known and learned marks are devices
        for tag in ["A", "B2", "XA", "OS", "S3", "EF"] {
            assert_eq!(tag_verdict(tag, &legend, &none, &sheets), TagVerdict::Device(tag.into()), "{tag}");
        }
        let learned: BTreeSet<String> = ["QQ".to_string()].into();
        assert_eq!(tag_verdict("QQ", &legend, &learned, &sheets), TagVerdict::Device("QQ".into()));
        // never devices: lowercase switch legs, keynote numbers, dimensions, notes, sheet numbers
        for tag in ["s", "t", "a1", "12", "3A", "4'-0\"", "TYP", "GFCI", "S2004", "E-4", "X"] {
            assert_eq!(tag_verdict(tag, &legend, &none, &sheets), TagVerdict::NotDevice("lettering"), "{tag}");
        }
        assert_eq!(tag_verdict("Q7", &legend, &none, &sheets), TagVerdict::NotDevice("sheet number"));
        assert_eq!(tag_verdict("E1", &none, &none, &sheets), TagVerdict::NotDevice("sheet number"));
        // shaped like a tag but unlisted
        assert_eq!(tag_verdict("ZZ", &legend, &none, &sheets), TagVerdict::Unlisted("ZZ".into()));
        // with no legend loaded, the tag's shape is all there is to go on
        assert_eq!(tag_verdict("ZZ", &none, &none, &sheets), TagVerdict::Device("ZZ".into()));
    }
}
