//! A print's plumbing fixture schedule, read from its lettering: the table whose header row names
//! a tag column (`TAG`, `MARK`, `SYMBOL`) and a fixture column (`FIXTURE`, or `TYPE` / `ITEM` under
//! a `… FIXTURE SCHEDULE` title), with its maker and model columns in any order and under any of
//! their usual names (`MANUFACTURER`, `MFR`, `MAKE`; `MODEL NO.`, `CATALOG NO.`). Each row starts at
//! a tag in the tag column (`P-1`, `P-2H`, `WH-1,2,3`); its cells are the texts on the tag's
//! baseline under each header. A fixture's parts listed on the lines under it (a toilet's seat, a
//! shower's trim: `SEAT: MAKER` with its model) stay with it as its parts: its first line names it.
//! Columns giving connection sizes (`CW`, `HW`, `WASTE`, `VENT`, `TRAP`) or electrical data
//! (`VOLTS`, `PHASE`, `AMPS`, `HP`, `WATTS`) are kept per row. Two schedules side by side (a
//! two-sided sheet) are two tables: a header row ends at the next tag header. A legend or another
//! table lettered on the header's line is none of its columns: a ruled schedule's columns are
//! inside its frame (the rules over and under its header row), and an unruled one ends at a header
//! repeating one it already has, so a row's cells are always its own table's.
//!
//! The rough-in table beside it ([`read_connections`]): a table keyed by fixture name (`LAVATORY`,
//! `WATER CLOSET (TANK)`) whose columns give each fixture's trap, waste, vent, cold and hot water
//! sizes, its headers on one or more lines (`COLD` over `WATER`, `WASTE` over `ABOVE GRADE` and
//! `BELOW GRADE`).

use std::collections::{BTreeMap, BTreeSet};

use crate::sheet_facts::TextItem;
use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_walk3d::marks::bare_mark;

/// Most rows read from one schedule.
const MAX_ROWS: usize = 400;
/// The rows reach at most this many header heights below the header.
const MAX_DEPTH_H: f64 = 400.0;
/// Header cells lie this far right of the tag header at most, in its heights.
const MAX_WIDTH_H: f64 = 400.0;
/// An Arial-like letter's width, in text heights (a cell's middle from its start).
const CHAR_EM: f64 = 0.6;
/// How far the last column's cells reach right of its header's middle, in text heights.
const DESCRIPTION_H: f64 = 40.0;
/// The lines of a fixture's parts reach this many heights below its last row at most.
const LAST_ROW_PARTS_H: f64 = 12.0;
/// A cell's lines wrapped about its row's tag stand at most this many text heights above or
/// below it (a fixture name on two or three lines).
const WRAPPED_CELL_H: f64 = 1.6;
/// Words of one column header, at most (a longer text on the header's line is a note).
const MAX_HEADER_WORDS: usize = 5;
/// Rows of one rough-in table, at most.
const MAX_CONNECTION_ROWS: usize = 80;
/// A rough-in table's header lines lie within this many heights of its fixture header.
const CONNECTION_BAND_H: f64 = 2.5;
/// Its columns reach this far right of its fixture header, in heights.
const CONNECTION_WIDTH_H: f64 = 80.0;
/// Its rows reach this far below its header, in heights.
const CONNECTION_DEPTH_H: f64 = 60.0;

/// One part listed under a fixture's row: what part (`SEAT`, `FAUCET/DRAIN`, empty when the line
/// names none), its maker, model and description.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub part: String,
    pub manufacturer: String,
    pub model: String,
    pub description: String,
}

/// One fixture the schedule lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledFixture {
    pub tag: String,
    /// `LAVATORY`, `KITCHEN SINK`, `ADA WATER CLOSET`.
    pub fixture: String,
    /// The maker, without the part it makes (`BOWL: SIGNATURE HARDWARE` → `SIGNATURE HARDWARE`).
    pub manufacturer: String,
    pub model: String,
    pub description: String,
    /// Its remarks column, its lines joined.
    pub remarks: String,
    /// The parts on the lines under its row.
    pub parts: Vec<Part>,
    /// Connection sizes its own columns give: `cw`, `hw`, `waste`, `vent`, `trap` → `1/2"`.
    pub connections: BTreeMap<String, String>,
    /// Electrical data its columns give: `volts`, `phase`, `amps`, `hp`, `watts`, `electrical`.
    pub electrical: BTreeMap<String, String>,
}

/// A plumbing fixture schedule: its rows, its extent `[x0, y0, x1, y1]` and its column headers
/// as read (left to right).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FixtureSchedule {
    pub rows: Vec<ScheduledFixture>,
    pub extent: [f64; 4],
    pub headers: Vec<String>,
}

impl ScheduledFixture {
    /// Whether its row fills connection column `col` (`cw`, `waste`): a size or other mark in the
    /// cell, not a blank one (`-`, `—`, `N/A`, nothing) nor a zero size (`0"`: none).
    pub fn fills(&self, col: &str) -> bool {
        self.connections.get(col).is_some_and(|v| !blank(v) && !zero_size(v))
    }
}

impl FixtureSchedule {
    /// The connection columns (`cw`, `hw`, `waste`, `vent`, `trap`) the schedule has: the ones its
    /// headers name, and any one of its rows fills (a schedule put together from rows keeps no
    /// headers). A blank cell in one of these is no connection of that service (Q6877).
    pub fn connection_columns(&self) -> BTreeSet<String> {
        connection_columns(&self.headers, &self.rows)
    }
}

/// [`FixtureSchedule::connection_columns`] of a schedule's headers and rows.
pub fn connection_columns(headers: &[String], rows: &[ScheduledFixture]) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = headers
        .iter()
        .filter_map(|h| match col_of(h) {
            Col::Conn(k) => Some(k.to_string()),
            _ => None,
        })
        .collect();
    for r in rows.iter().take(100_000) {
        out.extend(r.connections.keys().filter(|k| r.fills(k)).cloned());
    }
    out
}

/// One row of a rough-in table: the fixture it names and its connection sizes (`trap`, `waste`,
/// `waste_below`, `vent`, `cw`, `hw` → `1-1/2"`; a `--` cell is no connection and left out).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectionRow {
    pub fixture: String,
    pub sizes: BTreeMap<String, String>,
}

/// What a schedule column holds, from its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Col {
    Tag,
    /// The fixture's name: `strong` when its header says FIXTURE (`TYPE` and `ITEM` are weak).
    Fixture {
        strong: bool,
    },
    Maker,
    Model,
    Description,
    Remarks,
    Conn(&'static str),
    Elec(&'static str),
    Other,
}

/// A header's words: capitals, dots and `#` dropped, one space between.
fn header_words(h: &str) -> String {
    h.to_ascii_uppercase().replace(['.', '#', ':'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The column a header names.
fn col_of(header: &str) -> Col {
    let h = header_words(header);
    let first = h.split(' ').next().unwrap_or_default();
    let is = |ws: &[&str]| ws.contains(&h.as_str());
    let starts = |ws: &[&str]| ws.iter().any(|w| h == *w || h.starts_with(&format!("{w} ")));
    if is(&["TAG", "MARK", "SYMBOL", "TAG NO", "MARK NO", "FIXTURE TAG", "FIXTURE MARK"]) || key_tag_heading(&h) {
        Col::Tag
    } else if h.contains("FIXTURE") {
        Col::Fixture { strong: true }
    } else if is(&["TYPE", "ITEM", "FIXTURE TYPE"]) {
        Col::Fixture { strong: false }
    } else if starts(&["MANUFACTURER", "MANUFACTURERS", "MFR", "MFG", "MFGR", "MAKER", "MAKE", "BRAND", "MANUF"]) {
        Col::Maker
    } else if starts(&["MODEL", "CATALOG", "CAT", "PART NO", "PRODUCT", "SERIES"]) {
        Col::Model
    } else if starts(&["DESCRIPTION", "DESC"]) {
        Col::Description
    } else if starts(&["REMARKS", "NOTES", "NOTE", "COMMENTS"]) {
        Col::Remarks
    } else if is(&["CW", "C W", "COLD", "COLD WATER", "DCW"]) {
        Col::Conn("cw")
    } else if is(&["HW", "H W", "HOT", "HOT WATER", "DHW"]) {
        Col::Conn("hw")
    } else if is(&["WASTE", "W", "SAN", "SANITARY", "SOIL"]) {
        Col::Conn("waste")
    } else if is(&["VENT", "V"]) {
        Col::Conn("vent")
    } else if is(&["TRAP"]) {
        Col::Conn("trap")
    } else if starts(&["VOLTS", "VOLTAGE", "VOLT"]) {
        Col::Elec("volts")
    } else if is(&["PHASE", "PH"]) {
        Col::Elec("phase")
    } else if starts(&["AMPS", "AMP", "FLA", "MCA"]) {
        Col::Elec("amps")
    } else if is(&["HP"]) {
        Col::Elec("hp")
    } else if starts(&["WATTS", "WATT", "KW"]) {
        Col::Elec("watts")
    } else if starts(&["ELECTRICAL", "ELEC", "POWER"]) || first == "ELECTRICAL" {
        Col::Elec("electrical")
    } else {
        Col::Other
    }
}

/// Whether a heading's words (as [`header_words`] gives them) are a key heading that names the
/// tags (`PLAN MARK`, `FIXTURE ID`, `MARK NUMBER`): only words of `schedules.key_heading_words`, one
/// of them a word of `schedules.key_tag_words` (fix-schedule-plan-mark-header-unread).
fn key_tag_heading(h: &str) -> bool {
    let words: Vec<&str> = h.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    !words.is_empty()
        && words.iter().all(|w| crate::wordrules::words("schedules.key_heading_words").contains(w))
        && words.iter().any(|w| crate::wordrules::words("schedules.key_tag_words").contains(w))
}

/// Whether a text is a line of a key heading ([`key_tag_heading`]'s words: `PLAN`, `MARK`), that
/// may be stacked in its cell with the heading's other lines.
fn key_heading_line(v: &str) -> bool {
    let h = header_words(v);
    let mut words = h.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).peekable();
    words.peek().is_some() && words.all(|w| crate::wordrules::words("schedules.key_heading_words").contains(&w))
}

/// Lines of a heading stacked in one cell, at most.
const MAX_STACK: usize = 3;
/// A stacked heading's next line is at most this many heights under the one above it.
const STACK_GAP_H: f64 = 1.8;

/// Whether `upper` is the line of a stacked heading right over `lower` (one cell: their letters
/// overlap across, about one line apart, of one size).
fn stacked_over(upper: &TextItem, lower: &TextItem) -> bool {
    let h = lower.height;
    let dy = upper.at.y - lower.at.y;
    let span = |t: &TextItem| (t.at.x, t.at.x + CHAR_EM * t.height * t.value.trim().chars().count() as f64);
    let ((a0, a1), (b0, b1)) = (span(upper), span(lower));
    let overlap = a1.min(b1) - a0.max(b0);
    dy > 0.5 * h && dy <= STACK_GAP_H * h && (0.7 * h..=1.4 * h).contains(&upper.height) && overlap > 0.5 * (a1 - a0).min(b1 - b0)
}

/// A schedule's header cells lettered on more than one line (`PLAN` over `MARK`, `MOUNTING` over
/// `TYPE`), each made one text: the lines of one cell (their letters overlapping across) joined top
/// down, starting where its leftmost line starts, on the lowest line's baseline. A group heading over
/// several cells (`CONNECTION SIZES` over `CW | HW | W | V`) is no column of its own and is left
/// out. Texts on one line are kept as they are.
fn header_cells(band: &[&TextItem]) -> Vec<TextItem> {
    let span = |t: &TextItem| (t.at.x, t.at.x + CHAR_EM * t.height * t.value.trim().chars().count() as f64);
    let lower_than = |a: &TextItem, b: &TextItem| b.at.y - a.at.y > 0.5 * a.height.min(b.height);
    let covers = |g: &TextItem, t: &TextItem| {
        let ((g0, g1), (t0, t1)) = (span(g), span(t));
        let mid = (t0 + t1) / 2.0;
        mid >= g0 - g.height && mid <= g1 + g.height
    };
    // A group heading: two cells or more under it, side by side.
    let group = |g: &TextItem| {
        let under: Vec<&&TextItem> = band.iter().filter(|t| lower_than(t, g) && covers(g, t)).collect();
        under.iter().enumerate().any(|(i, a)| {
            under.iter().skip(i + 1).any(|b| {
                let ((a0, a1), (b0, b1)) = (span(a), span(b));
                a1.min(b1) < a0.max(b0)
            })
        })
    };
    let mut kept: Vec<&TextItem> = band.iter().copied().filter(|t| !group(t)).collect();
    kept.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
    let mut cells: Vec<Vec<&TextItem>> = Vec::new();
    for t in kept {
        match cells.iter_mut().find(|c| c.last().is_some_and(|l| stacked_over(l, t))) {
            Some(c) => c.push(t),
            None => cells.push(vec![t]),
        }
    }
    cells
        .into_iter()
        .filter_map(|c| {
            let low = c.last()?;
            let value = c.iter().map(|t| t.value.trim()).collect::<Vec<_>>().join(" ");
            let x = c.iter().map(|t| t.at.x).fold(f64::INFINITY, f64::min);
            Some(TextItem { value, at: cadaddy_geom::Vec2::new(x, low.at.y), height: low.height, rotation: low.rotation })
        })
        .collect()
}

/// Whether a cell says no value (`--`, `-`, `N/A`).
/// Whether a cell is a size of zero (`0"`, `0`, `0.0 IN`): a schedule's way to say no connection.
fn zero_size(v: &str) -> bool {
    let t = v.trim().trim_end_matches(['"', '”', '″']).trim();
    let t = t.strip_suffix("IN").or_else(|| t.strip_suffix("in")).unwrap_or(t).trim();
    !t.is_empty() && t.contains('0') && t.chars().all(|c| c == '0' || c == '.')
}

fn blank(v: &str) -> bool {
    let t = v.trim();
    t.is_empty() || t.chars().all(|c| matches!(c, '-' | '–' | '—')) || t.eq_ignore_ascii_case("N/A") || t.eq_ignore_ascii_case("NA")
}

/// Whether a text is a pipe size cell (`1/2"`, `1-1/2"`, `3"`, `2 IN`) or a blank one (`--`).
pub fn is_size(t: &str) -> bool {
    let v = t.trim().trim_end_matches(['"', '”', '″']).trim_end_matches(" IN").trim();
    if blank(t) {
        return !t.trim().is_empty();
    }
    let mut parts = v.splitn(2, '-');
    let whole = parts.next().unwrap_or_default();
    let frac_ok = |f: &str| {
        let mut ab = f.splitn(2, '/');
        matches!((ab.next(), ab.next()), (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()))
    };
    let num_ok =
        |n: &str| !n.is_empty() && n.len() <= 5 && n.chars().all(|c| c.is_ascii_digit() || c == '.') && n.chars().any(|c| c.is_ascii_digit());
    match parts.next() {
        Some(frac) => num_ok(whole) && frac_ok(frac),
        None => num_ok(whole) || frac_ok(whole),
    }
}

/// A schedule's numbered mark: one to three digits alone (`1`, `12`), when the plans tag the
/// fixtures with numbers (fix-schedule-plan-mark-header-unread).
pub fn is_numbered_tag(t: &str) -> bool {
    let t = t.trim();
    (1..=MAX_NUMBER_DIGITS).contains(&t.len()) && t.chars().all(|c| c.is_ascii_digit())
}

/// A numbered mark's most digits.
const MAX_NUMBER_DIGITS: usize = 3;

/// Whether a text is shaped like a schedule's tag: one to four capitals, then maybe a dash and a
/// number, a suffix letter, more numbers after commas (`EEW`, `P-1H`, `TP-1`, `WH-1,2,3`).
pub fn is_fixture_tag(t: &str) -> bool {
    let t = bare_mark(t);
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    (1..=4).contains(&letters)
        // (a list of the type's numbers, `WH-2,3,4,5,6`, is longer)
        && (t.len() <= 12 || (t.contains(',') && t.len() <= MAX_LIST_TAG))
        && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-' || c == ',')
        && !t.ends_with(['-', ','])
}

/// Longest tag that lists several numbers of one type (`WH-1,2,3`).
const MAX_LIST_TAG: usize = 32;

/// A tag column's marks top down with a mark wrapped onto two lines joined: a line ending in `-`
/// (`WH-`) and the line right under it that goes on with its number or list of numbers
/// (`2,3,4,5,6`) are one mark, `WH-2,3,4,5,6`, where the first line is.
fn join_wrapped_marks(below: Vec<&TextItem>, h: f64) -> Vec<TextItem> {
    let mut out: Vec<TextItem> = Vec::with_capacity(below.len());
    let mut i = 0usize;
    while let Some(t) = below.get(i) {
        let v = t.value.trim();
        let next = below.get(i + 1).filter(|n| {
            let nv = n.value.trim();
            v.ends_with('-')
                && t.at.y - n.at.y > 0.5 * h
                && t.at.y - n.at.y <= WRAPPED_MARK_H * h
                && nv.starts_with(|c: char| c.is_ascii_digit())
                && nv.chars().all(|c| c.is_ascii_digit() || c == ',' || c == ' ')
        });
        match next {
            Some(n) => {
                out.push(TextItem { value: format!("{v}{}", n.value.trim().replace(' ', "")), ..(*t).clone() });
                i += 2;
            }
            None => {
                out.push((*t).clone());
                i += 1;
            }
        }
    }
    out
}

/// A mark wrapped onto a second line lies within this many heights under its first.
const WRAPPED_MARK_H: f64 = 3.0;

/// The tags a schedule tag stands for: itself, and each number of a list (`WH-1,2,3` → `WH-1`,
/// `WH-2`, `WH-3`).
pub fn tags_of(tag: &str) -> Vec<String> {
    let t = tag.trim();
    let mut out = vec![t.to_string()];
    if let Some((stem, list)) = t.rsplit_once('-')
        && list.contains(',')
    {
        for n in list.split(',').map(str::trim).filter(|n| !n.is_empty()).take(40) {
            out.push(format!("{stem}-{n}"));
        }
    }
    out
}

/// Most line pieces looked at for a schedule's column rules.
const MAX_SEGMENTS: usize = 200_000;

/// A sheet's ruling: its vertical line pieces (x, y0, y1) and its horizontal ones (y, x0, x1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub verticals: Vec<(f64, f64, f64)>,
    pub horizontals: Vec<(f64, f64, f64)>,
}

/// A sheet's vertical and horizontal line pieces.
fn rules_of(d: &Drawing) -> Rules {
    let mut out = Rules::default();
    let mut push = |a: [f64; 2], b: [f64; 2]| {
        if (a[0] - b[0]).abs() <= 1e-3 * (a[1] - b[1]).abs() && out.verticals.len() < MAX_SEGMENTS {
            out.verticals.push((a[0], a[1].min(b[1]), a[1].max(b[1])));
        } else if (a[1] - b[1]).abs() <= 1e-3 * (a[0] - b[0]).abs() && out.horizontals.len() < MAX_SEGMENTS {
            out.horizontals.push((a[1], a[0].min(b[0]), a[0].max(b[0])));
        }
    };
    for e in d.model.iter() {
        match &e.kind {
            EntityKind::Line(l) => push([l.a.x, l.a.y], [l.b.x, l.b.y]),
            EntityKind::LwPolyline(p) => {
                for w in p.vertices.windows(2) {
                    if let [a, b] = w {
                        push([a.p.x, a.p.y], [b.p.x, b.p.y]);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The plumbing fixture schedule on a sheet, if it has one: its lettering, in the columns its
/// vertical rules make.
pub fn read(d: &Drawing) -> Option<FixtureSchedule> {
    read_ruled(&crate::sheet_facts::texts(d), &rules_of(d))
}

/// Schedule titles on one sheet looked under, at most.
const MAX_TITLES: usize = 8;
/// A schedule's marks reach this many title heights left of its title (a title centred over a
/// wide table).
const TITLE_LEFT_H: f64 = 200.0;
/// Longest text that can be a schedule's title.
const MAX_TITLE_LEN: usize = 80;

/// Whether a text is a plumbing fixture schedule's title (`schedules.plumbing_fixture_titles`),
/// not a note sending the reader to one (`SEE PLUMBING FIXTURE SCHEDULE.`).
pub fn is_plumbing_title(text: &str) -> bool {
    let u = text.trim().to_ascii_uppercase();
    u.len() <= MAX_TITLE_LEN
        && !u.ends_with('.')
        && !u.split_whitespace().next().is_some_and(|w| crate::wordrules::words("schedules.title_reference_words").contains(&w))
        && crate::wordrules::words("schedules.plumbing_fixture_titles").iter().any(|w| u.contains(w))
}

/// The plumbing fixture schedule under a plumbing fixture schedule's title on a sheet
/// ([`is_plumbing_title`]): a schedule printed on another trade's sheet beside that trade's
/// tables. Only the lettering under the title is read, and only a table the title is over is
/// taken, so another table on the sheet (a luminaire schedule with a FIXTURE column) is never
/// read as the plumbing one.
pub fn read_under_title(d: &Drawing) -> Option<FixtureSchedule> {
    let texts = crate::sheet_facts::texts(d);
    let titles: Vec<&TextItem> =
        texts.iter().filter(|t| t.height.is_finite() && t.height > 0.0 && t.at.is_finite() && is_plumbing_title(&t.value)).take(MAX_TITLES).collect();
    if titles.is_empty() {
        return None;
    }
    let rules = rules_of(d);
    titles.iter().find_map(|title| {
        let h = title.height;
        let under: Vec<TextItem> = texts
            .iter()
            .filter(|t| {
                t.at.y <= title.at.y + 0.5 * h
                    && t.at.y >= title.at.y - MAX_DEPTH_H * h
                    && t.at.x >= title.at.x - TITLE_LEFT_H * h
                    && t.at.x <= title.at.x + MAX_WIDTH_H * h
            })
            .cloned()
            .collect();
        read_lettering_where(&under, &rules, true, &|s| s.extent[0] - 2.0 * h <= title.at.x && title.at.x <= s.extent[2])
    })
}

/// The plumbing fixture schedule on a sheet titled as one (its title block's sheet title is a
/// [`is_plumbing_title`] title): the whole sheet read as a fixture schedule's, so a table whose
/// own title is missing, set apart from it or lettered as linework is still read with the headers
/// a titled schedule may use (`TYPE`, a `DESCRIPTION` alone, a `FIXTURE` column holding the tags).
pub fn read_titled(d: &Drawing) -> Option<FixtureSchedule> {
    read_lettering_where(&crate::sheet_facts::texts(d), &rules_of(d), true, &|_| true)
}

/// The rough-in table on a sheet ([`read_connections`]).
pub fn read_connections_on(d: &Drawing) -> Vec<ConnectionRow> {
    read_connections(&crate::sheet_facts::texts(d))
}

/// A cell's middle from where its text starts (an Arial-like letter's width).
fn middle_of(t: &TextItem) -> f64 {
    t.at.x + 0.5 * CHAR_EM * t.height * t.value.trim().chars().count() as f64
}

/// The plumbing fixture schedule among a sheet's texts, if it has one; `verticals` (x, y0, y1)
/// are the sheet's vertical line pieces: the ones crossing the header row are the columns'
/// rules (without them a column reaches halfway to the next header).
pub fn read_lettering(texts: &[TextItem], verticals: &[(f64, f64, f64)]) -> Option<FixtureSchedule> {
    read_ruled(texts, &Rules { verticals: verticals.to_vec(), horizontals: Vec::new() })
}

/// The plumbing fixture schedule among a sheet's texts ([`read_lettering`]), with the sheet's
/// horizontal rules as well: the rules over and under its header row are its frame, and a column
/// headed outside the frame (a legend or another table beside it on the same line) is none of its.
pub fn read_ruled(texts: &[TextItem], rules: &Rules) -> Option<FixtureSchedule> {
    read_lettering_where(texts, rules, false, &|_| true)
}

/// A header's top and bottom rules lie within this many of its heights from its baseline.
const FRAME_BAND_H: f64 = 3.0;
/// Pieces of one rule (a rule drawn cell by cell) meet within this many heights.
const RULE_JOIN_H: f64 = 0.5;
/// Rules at one height lie within this many heights of each other.
const RULE_SAME_Y_H: f64 = 0.1;
/// A table's frame is at least this many heights wide (a shorter rule is an underline).
const MIN_FRAME_H: f64 = 6.0;

/// The ruled table a header heads, as its x extent `(x0, x1)`: the nearest horizontal rule above
/// its line and the nearest below that pass over it (pieces joined end to end), as wide as both
/// reach. None when no rule near the header passes over it.
fn frame_of(head: &TextItem, horizontals: &[(f64, f64, f64)]) -> Option<(f64, f64)> {
    let h = head.height;
    let x = head.at.x;
    // The run of one rule (all pieces at height `y`) that passes over `x`.
    let run_at = |y: f64| -> Option<(f64, f64)> {
        let mut pieces: Vec<(f64, f64)> =
            horizontals.iter().filter(|(py, _, _)| (py - y).abs() <= RULE_SAME_Y_H * h).map(|(_, a, b)| (*a, *b)).collect();
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut runs: Vec<(f64, f64)> = Vec::new();
        for (a, b) in pieces {
            match runs.last_mut() {
                Some(last) if a <= last.1 + RULE_JOIN_H * h => last.1 = last.1.max(b),
                _ => runs.push((a, b)),
            }
        }
        runs.into_iter().find(|(a, b)| *a <= x + 0.5 * h && *b >= x && b - a >= MIN_FRAME_H * h)
    };
    // The nearest rule on one side (`above`: over the baseline) that passes over the header.
    let side = |above: bool| -> Option<(f64, f64)> {
        let mut ys: Vec<f64> = horizontals
            .iter()
            .map(|(y, _, _)| *y)
            .filter(
                |y| if above { *y > head.at.y && *y <= head.at.y + FRAME_BAND_H * h } else { *y < head.at.y && *y >= head.at.y - FRAME_BAND_H * h },
            )
            .collect();
        ys.sort_by(|a, b| (a - head.at.y).abs().total_cmp(&(b - head.at.y).abs()));
        ys.dedup_by(|a, b| (*a - *b).abs() <= RULE_SAME_Y_H * h);
        ys.into_iter().take(MAX_ROWS).find_map(run_at)
    };
    match (side(true), side(false)) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    }
}

/// The header cells of the tag header's own table, `on_row` sorted left to right: from the tag
/// header outwards (right, then left), each side up to a header that repeats one already taken
/// word for word (a second `DESCRIPTION`: another table lettered on the same line).
fn own_table<'a>(on_row: Vec<&'a TextItem>, tag_head: &TextItem) -> Vec<&'a TextItem> {
    let Some(at) = on_row.iter().position(|t| std::ptr::eq(*t, tag_head)) else { return on_row };
    let mut seen: Vec<String> = vec![header_words(&tag_head.value)];
    let mut keep = vec![false; on_row.len()];
    if let Some(k) = keep.get_mut(at) {
        *k = true;
    }
    let mut walk = |idx: &mut dyn Iterator<Item = usize>| {
        for i in idx {
            let Some(t) = on_row.get(i) else { break };
            let w = header_words(&t.value);
            if seen.contains(&w) {
                break;
            }
            seen.push(w);
            if let Some(k) = keep.get_mut(i) {
                *k = true;
            }
        }
    };
    walk(&mut (at + 1..on_row.len()));
    walk(&mut (0..at).rev());
    on_row.into_iter().zip(keep).filter_map(|(t, k)| k.then_some(t)).collect()
}

/// The lines of a header text's cell, top down, `low` the last: the key heading's lines stacked
/// over it (`PLAN` over `MARK`, [`key_heading_line`]), or `low` alone. None when `low` is itself
/// a line over another of the heading (that lowest line stands for them).
fn heading_stack<'a>(texts: &'a [TextItem], low: &'a TextItem) -> Option<Vec<&'a TextItem>> {
    if !key_heading_line(&low.value) {
        return Some(vec![low]);
    }
    if texts.iter().any(|t| !std::ptr::eq(t, low) && key_heading_line(&t.value) && stacked_over(low, t)) {
        return None;
    }
    let mut stack = vec![low];
    while stack.len() < MAX_STACK {
        let Some(cur) = stack.last().copied() else { break };
        let over = texts
            .iter()
            .filter(|t| !std::ptr::eq(*t, cur) && key_heading_line(&t.value) && stacked_over(t, cur))
            .min_by(|a, b| (a.at.y - cur.at.y).total_cmp(&(b.at.y - cur.at.y)));
        match over {
            Some(t) => stack.push(t),
            None => break,
        }
    }
    stack.reverse();
    Some(stack)
}

/// A heading's column holds tags when this many of the texts under it, top down, are shaped as
/// tags.
const TAGS_UNDER_HEAD: usize = 2;

/// Columns of a group heading's at most, read off a header's second line.
const MAX_SUB_COLUMNS: usize = 24;

/// A schedule's second header line's connection columns (`W`, `V`, `CW`, `HW` under a `ROUGH IN`
/// heading, Q6877): its connection labels in no column of the header's first line, or two or more
/// in one unruled column (a group heading's sub-columns its neighbour's halfway bounds reach
/// over). Each is `(header, lo, hi, ruled, label)`: between the rules crossing its label's line beside it,
/// else halfway to its neighbours (the outer ones as wide each side), and whether ruled.
fn sub_columns<'a>(
    second_line: &[&'a TextItem],
    bounds: &[(String, f64, f64, bool)],
    inside: &dyn Fn(&TextItem, (f64, f64, bool)) -> bool,
    verticals: &[(f64, f64, f64)],
    h: f64,
) -> Vec<(String, f64, f64, bool, &'a TextItem)> {
    let in_bound = |t: &TextItem| bounds.iter().position(|b| inside(t, (b.1, b.2, b.3)));
    let labels: Vec<&TextItem> = second_line.iter().copied().filter(|t| matches!(col_of(&t.value), Col::Conn(_))).collect();
    let mut picked: Vec<&TextItem> = labels
        .iter()
        .copied()
        .filter(|t| match in_bound(t) {
            None => true,
            Some(i) => {
                bounds.get(i).is_some_and(|b| !b.3 && !matches!(col_of(&b.0), Col::Conn(_)))
                    && labels.iter().filter(|o| in_bound(o) == Some(i)).count() >= 2
            }
        })
        .take(MAX_SUB_COLUMNS)
        .collect();
    picked.sort_by(|a, b| middle_of(a).total_cmp(&middle_of(b)));
    let xs: Vec<f64> = picked.iter().map(|t| middle_of(t)).collect();
    picked
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let x = xs.get(i).copied().unwrap_or(t.at.x);
            let prev = i.checked_sub(1).and_then(|j| xs.get(j)).copied();
            let next = xs.get(i + 1).copied();
            let half = match (prev, next) {
                (Some(p), _) => (x - p) / 2.0,
                (None, Some(n)) => (n - x) / 2.0,
                (None, None) => 2.0 * h,
            };
            let lo_half = prev.map_or(x - half, |p| (p + x) / 2.0);
            let hi_half = next.map_or(x + half, |n| (x + n) / 2.0);
            let crossing = |r: &&(f64, f64, f64)| r.1 <= t.at.y && r.2 >= t.at.y;
            let lo = verticals
                .iter()
                .filter(crossing)
                .map(|r| r.0)
                .filter(|rx| *rx < x && *rx >= lo_half - 0.5 * h)
                .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))));
            let hi = verticals
                .iter()
                .filter(crossing)
                .map(|r| r.0)
                .filter(|rx| *rx > x && *rx <= hi_half + 0.5 * h)
                .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.min(v))));
            match (lo, hi) {
                (Some(lo), Some(hi)) => (t.value.trim().to_ascii_uppercase(), lo, hi, true, *t),
                _ => (t.value.trim().to_ascii_uppercase(), lo_half, hi_half, false, *t),
            }
        })
        .collect()
}

/// The first plumbing fixture schedule among a sheet's texts ([`read_lettering`]) that `accept`
/// takes: a table it turns down is passed over for the next one. `titled`: the texts are a
/// fixture schedule's (under its title, or its sheet's title names it), so every header is read
/// as a titled schedule's however far the title is from it (a legend or notes set between).
fn read_lettering_where(texts: &[TextItem], sheet_rules: &Rules, titled: bool, accept: &dyn Fn(&FixtureSchedule) -> bool) -> Option<FixtureSchedule> {
    let middle = middle_of;
    let verticals = &sheet_rules.verticals;
    // A fixture schedule's title over a header at `head` (height `h`): a few heights above it.
    let titled_over = |head: &TextItem| {
        let h = head.height;
        titled
            || texts.iter().any(|t| {
                let u = t.value.to_ascii_uppercase();
                u.contains("FIXTURE") && u.contains("SCHEDULE") && t.at.y > head.at.y && t.at.y - head.at.y <= 8.0 * h.max(t.height)
            })
    };
    // Whether the texts in a header's column right under it are tags (`WC-1` under `FIXTURE`):
    // the first [`TAGS_UNDER_HEAD`] of them, top down, past a second header line (`NO.`).
    let tags_under = |head: &TextItem| {
        let h = head.height;
        let (x0, x1) = (head.at.x - h, head.at.x + CHAR_EM * h * head.value.trim().chars().count() as f64 + h);
        let mut under: Vec<&TextItem> = texts
            .iter()
            .filter(|t| t.at.y < head.at.y - 0.5 * h && t.at.y > head.at.y - LAST_ROW_PARTS_H * h && middle(t) >= x0 && middle(t) <= x1)
            .collect();
        under.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
        let first = under.iter().position(|t| is_fixture_tag(&t.value) || is_numbered_tag(&t.value)).unwrap_or(under.len());
        // Only a header's own second line may come before the first tag.
        if under.get(..first).is_some_and(|over| over.iter().any(|t| head.at.y - t.at.y > 2.0 * h)) {
            return false;
        }
        let rows: Vec<&&TextItem> = under.iter().skip(first).take(TAGS_UNDER_HEAD).collect();
        let numbered = rows.first().is_some_and(|t| is_numbered_tag(&t.value));
        rows.len() == TAGS_UNDER_HEAD && rows.iter().all(|t| if numbered { is_numbered_tag(&t.value) } else { is_fixture_tag(&t.value) })
    };
    // The marks' column is headed TAG, MARK or SYMBOL; under a fixture schedule's title a column
    // headed TYPE holds them as well (`TYPE | DESCRIPTION | MANUFACTURER`), when no TAG header
    // is on its row.
    let tag_head_of = |t: &TextItem| {
        if !(t.height.is_finite() && t.height > 0.0) {
            return false;
        }
        let h = t.height;
        let no_tag_header = || {
            !texts.iter().any(|o| (o.at.y - t.at.y).abs() <= 0.5 * h && (o.at.x - t.at.x).abs() <= MAX_WIDTH_H * h && col_of(&o.value) == Col::Tag)
        };
        match col_of(&t.value) {
            Col::Tag => true,
            Col::Fixture { strong: false } if header_words(&t.value) == "TYPE" => titled_over(t) && no_tag_header(),
            // A titled schedule keyed by its FIXTURE column (`FIXTURE`, `FIXTURE NO.` over `WC-1`,
            // `LAV-1`): the tags are under it, and no TAG header is on its row.
            Col::Fixture { strong: true } => titled_over(t) && no_tag_header() && tags_under(t),
            _ => false,
        }
    };
    // Each header candidate: a text with the lines of a key heading stacked over it in its cell
    // (`PLAN` over `MARK`; the lowest line stands for them), the header row the band they span.
    for low in texts.iter().filter(|t| t.height.is_finite() && t.height > 0.0) {
        let Some(stack) = heading_stack(texts, low) else { continue };
        let head = match stack.as_slice() {
            [one] => (*one).clone(),
            more => match header_cells(more).pop() {
                Some(joined) => joined,
                None => continue,
            },
        };
        if !tag_head_of(&head) {
            continue;
        }
        let h = head.height;
        let top = stack.first().map_or(head.at.y, |t| t.at.y);
        let row_of = |t: &TextItem| t.at.y >= head.at.y - 0.5 * h && t.at.y <= top + 0.5 * h && (t.at.x - head.at.x).abs() <= MAX_WIDTH_H * h;
        // The header's cells: its texts as they are on one line; lettered on several lines, each
        // cell's lines joined (a group heading over several left out), the heading's own one.
        let mut cells: Vec<TextItem> = if stack.len() == 1 {
            texts.iter().filter(|t| row_of(t) && !std::ptr::eq(*t, low)).cloned().collect()
        } else {
            let band: Vec<&TextItem> = texts.iter().filter(|t| row_of(t) && !stack.iter().any(|s| std::ptr::eq(*s, *t))).collect();
            header_cells(&band)
        };
        cells.push(head);
        let Some(tag_head) = cells.last() else { continue };
        let mut on_row: Vec<&TextItem> = cells.iter().collect();
        on_row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        // Schedules side by side (a two-sided sheet): each starts at its tag header (the columns
        // left of the first one are the first's), so this one's row runs from its own tag header
        // (from the row's start when it is the first) to the next.
        let tag_xs: Vec<f64> = on_row.iter().filter(|t| std::ptr::eq(**t, tag_head) || col_of(&t.value) == Col::Tag).map(|t| t.at.x).collect();
        let lo = tag_xs.iter().copied().filter(|x| *x < tag_head.at.x - h).fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))));
        let lo = if lo.is_some() { tag_head.at.x - h } else { f64::NEG_INFINITY };
        let hi = tag_xs.iter().copied().filter(|x| *x > tag_head.at.x + h).fold(f64::INFINITY, f64::min) - h;
        // A ruled table's columns are inside its frame: a legend or another table lettered on
        // the same line (its own headers maybe drawn as shapes, so no tag header ends it) is not.
        let frame = frame_of(tag_head, &sheet_rules.horizontals);
        let (lo, hi) = match frame {
            Some((x0, x1)) => (lo.max(x0 - 0.5 * h), hi.min(x1)),
            None => (lo, hi),
        };
        // A header is a few words: a note lettered on the header's line is no column.
        on_row.retain(|t| t.at.x >= lo && t.at.x < hi && t.value.split_whitespace().count() <= MAX_HEADER_WORDS);
        let on_row = own_table(on_row, tag_head);
        let mut heads: Vec<(String, f64)> = on_row.iter().map(|t| (t.value.trim().to_string(), middle(t))).collect();
        // The columns besides the marks' own (a TYPE header holding the marks names no fixture).
        let cols: Vec<Col> = on_row.iter().filter(|t| !std::ptr::eq(**t, tag_head)).map(|t| col_of(&t.value)).collect();
        let strong = cols.contains(&Col::Fixture { strong: true });
        let weak = cols.contains(&Col::Fixture { strong: false });
        let maker_or_model = cols.iter().any(|c| matches!(c, Col::Maker | Col::Model));
        let described = cols.contains(&Col::Description);
        // A weak fixture column (`TYPE`), or only a DESCRIPTION naming each fixture, only under a
        // fixture schedule's title.
        if !(strong || (((weak && maker_or_model) || described) && titled_over(tag_head))) {
            continue;
        }
        // The rules crossing the header row.
        let mut rules: Vec<f64> = verticals
            .iter()
            .filter(|(x, y0, y1)| {
                *y0 <= tag_head.at.y && *y1 >= tag_head.at.y && *x >= tag_head.at.x - 20.0 * h && *x <= tag_head.at.x + MAX_WIDTH_H * h
            })
            .map(|(x, _, _)| *x)
            .filter(|x| frame.is_none_or(|(x0, x1)| *x >= x0 - 0.5 * h && *x <= x1 + 0.5 * h))
            .collect();
        // The frame's sides are its first and last columns' outer rules.
        if let Some((x0, x1)) = frame {
            rules.extend([x0, x1]);
        }
        rules.sort_by(f64::total_cmp);
        rules.dedup_by(|a, b| (*a - *b).abs() <= 0.05 * h);
        heads.sort_by(|a, b| a.1.total_cmp(&b.1));
        // Each column between the rules either side of its header (a cell's text starts there),
        // else from halfway to the header before it to halfway to the one after (the outer ones
        // as wide each side of their header; a cell's text centred there).
        let mut bounds: Vec<(String, f64, f64, bool)> = heads
            .iter()
            .enumerate()
            .map(|(i, (v, x))| {
                let ruled = (rules.iter().rev().find(|r| *r < x).copied(), rules.iter().find(|r| *r > x).copied());
                if let (Some(lo), Some(hi)) = ruled {
                    return (v.to_ascii_uppercase(), lo, hi, true);
                }
                let lo = i.checked_sub(1).and_then(|j| heads.get(j)).map(|p| (p.1 + x) / 2.0);
                let hi = heads.get(i + 1).map(|n| (n.1 + x) / 2.0);
                let (lo, hi) = match (lo, hi) {
                    (Some(lo), Some(hi)) => (lo, hi),
                    (None, Some(hi)) => (x - (hi - x), hi),
                    (Some(lo), None) => (lo, x + (x - lo)),
                    (None, None) => (f64::NEG_INFINITY, f64::INFINITY),
                };
                (v.to_ascii_uppercase(), lo, hi, false)
            })
            .collect();
        let inside = |t: &TextItem, (lo, hi, ruled): (f64, f64, bool)| {
            let x = if ruled { t.at.x } else { middle(t) };
            x >= lo && x < hi
        };
        // The marks' column: the one its header is in.
        let Some(tag_col) = bounds.iter().find(|b| inside(tag_head, (b.1, b.2, b.3))).map(|(_, lo, hi, r)| (*lo, *hi, *r)) else { continue };
        // The tag column top down, to the first text in it that is no tag (the notes under it).
        let mut below: Vec<&TextItem> =
            texts.iter().filter(|t| inside(t, tag_col) && t.at.y < tag_head.at.y - 0.5 * h && t.at.y > tag_head.at.y - MAX_DEPTH_H * h).collect();
        below.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
        let below = join_wrapped_marks(below, h);
        // Its marks are lettered (`P-1`) or numbered (`1`, the plans tagging fixtures so), as its
        // first one is: a list of numbered notes under lettered marks is no more rows.
        let numbered = below.first().is_some_and(|t| is_numbered_tag(&t.value));
        // A key column's heading (`TYPE`, `MARK`, `ID`: the next table's header under this one,
        // Q6755) ends the column: it is no tag, though it is lettered like one.
        let tag_like =
            |v: &str| (if numbered { is_numbered_tag(v) } else { is_fixture_tag(v) }) && !matches!(col_of(v), Col::Tag | Col::Fixture { .. });
        let stop_y = below.iter().find(|t| !tag_like(&t.value)).map(|t| t.at.y);
        let tags: Vec<&TextItem> = below.iter().take_while(|t| tag_like(&t.value)).take(MAX_ROWS).collect();
        // A header's second line (`MODEL` over `NO.`), between the header row and the first row:
        // its column's name goes on.
        let first_row = tags.first().map_or(tag_head.at.y - 2.0 * h, |t| t.at.y);
        let second_line: Vec<&TextItem> = texts
            .iter()
            .filter(|t| {
                let dy = tag_head.at.y - t.at.y;
                dy > 0.5 * h
                    && dy <= 1.6 * h
                    && t.at.y > first_row + 0.5 * h
                    && (0.7 * h..=1.4 * h).contains(&t.height)
                    // (A connection label is lettered like a tag: `CW`, `V`.)
                    && (!is_fixture_tag(&t.value) || matches!(col_of(&t.value), Col::Conn(_)))
                    && t.at.x >= lo
                    && t.at.x < hi
            })
            .take(MAX_SUB_COLUMNS * 4)
            .collect();
        // A group heading's columns (`ROUGH IN` over `W`, `V`, `CW`, `HW`, the header's other
        // cells centred on both lines, Q6877): connection labels on the second line in no
        // column of the first, or two or more in one unruled column, are columns of their own.
        let subs = sub_columns(&second_line, &bounds, &inside, verticals, h);
        for t in second_line.iter().filter(|t| !is_fixture_tag(&t.value) && !subs.iter().any(|(.., from)| std::ptr::eq(*from, **t))) {
            if let Some(b) = bounds.iter_mut().find(|b| inside(t, (b.1, b.2, b.3))) {
                b.0 = format!("{} {}", b.0, t.value.trim().to_ascii_uppercase());
            }
        }
        if let (Some(g0), Some(g1)) = (subs.iter().map(|s| s.1).reduce(f64::min), subs.iter().map(|s| s.2).reduce(f64::max)) {
            // The first line's unruled columns either side stop at the group.
            for b in bounds.iter_mut().filter(|b| !b.3) {
                let mid = (b.1 + b.2) / 2.0;
                if b.1 < g0 && b.2 > g0 && mid < g0 {
                    b.2 = g0;
                } else if b.1 < g1 && b.2 > g1 && mid > g1 {
                    b.1 = g1;
                }
            }
            bounds.extend(subs.iter().map(|(name, lo, hi, ruled, _)| (name.clone(), *lo, *hi, *ruled)));
            bounds.sort_by(|a, b| a.1.total_cmp(&b.1));
        }
        let headers: Vec<String> = bounds.iter().map(|b| b.0.clone()).collect();
        // A column besides the tags' own (a FIXTURE column holding the tags names no fixture).
        let column = |want: &dyn Fn(Col) -> bool| {
            bounds.iter().filter(|b| (b.1, b.2, b.3) != tag_col).find(|b| want(col_of(&b.0))).map(|(_, lo, hi, ruled)| (*lo, *hi, *ruled))
        };
        let (x_lo, x_hi) = (
            bounds.first().map_or(tag_head.at.x - h, |b| b.1.max(tag_head.at.x - 20.0 * h)),
            bounds.last().map_or(tag_head.at.x, |b| b.2.min(tag_head.at.x + MAX_WIDTH_H * h)),
        );
        let cell_in = |col: Option<(f64, f64, bool)>, y: f64| -> String {
            let Some(col) = col else { return String::new() };
            let mut on: Vec<&TextItem> = texts.iter().filter(|t| (t.at.y - y).abs() <= 0.5 * h && inside(t, col)).collect();
            on.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
            on.iter().map(|t| t.value.trim()).collect::<Vec<_>>().join(" ")
        };
        let maker_col = column(&|c| c == Col::Maker);
        let model_col = column(&|c| c == Col::Model);
        let desc_col = column(&|c| c == Col::Description);
        // The fixture's name: its FIXTURE column, else its TYPE or ITEM one, else (a schedule that
        // names its fixtures only by description) the description.
        let fixture_col = column(&|c| c == Col::Fixture { strong: true }).or_else(|| column(&|c| matches!(c, Col::Fixture { .. }))).or(desc_col);
        let remarks_col = column(&|c| c == Col::Remarks);
        let keyed: Vec<(Col, (f64, f64, bool))> = bounds
            .iter()
            .filter_map(|b| {
                let c = col_of(&b.0);
                matches!(c, Col::Conn(_) | Col::Elec(_)).then_some((c, (b.1, b.2, b.3)))
            })
            .collect();
        let maker_of = |m: &str| m.split_once(':').map_or(m, |(_, m)| m).trim().to_string();
        let mut rows: Vec<ScheduledFixture> = Vec::new();
        // A cell lettered on two or more lines (`WATER` over `CLOSET`) centred on its row: nothing
        // of it on the tag's own line, its lines above and below it, within the row (halfway to
        // the rows either side, at most [`WRAPPED_CELL_H`] heights off), joined top down (Q6755).
        let wrapped_in = |col: Option<(f64, f64, bool)>, i: usize, y: f64| -> String {
            let Some(col) = col else { return String::new() };
            let up = i.checked_sub(1).and_then(|j| tags.get(j)).map_or(WRAPPED_CELL_H * h, |p| ((p.at.y - y) / 2.0).min(WRAPPED_CELL_H * h));
            let down = tags.get(i + 1).map_or(WRAPPED_CELL_H * h, |n| ((y - n.at.y) / 2.0).min(WRAPPED_CELL_H * h));
            let mut on: Vec<&TextItem> = texts.iter().filter(|t| t.at.y < y + up && t.at.y > y - down && inside(t, col)).collect();
            on.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
            on.iter().map(|t| t.value.trim()).collect::<Vec<_>>().join(" ")
        };
        for (i, t) in tags.iter().enumerate() {
            let y = t.at.y;
            let maker = cell_in(maker_col, y);
            let fixture = cell_in(fixture_col, y);
            let fixture = if fixture.is_empty() { wrapped_in(fixture_col, i, y) } else { fixture };
            let mut row = ScheduledFixture {
                // The mark without the quotes or brackets it may be printed in (Q6745).
                tag: bare_mark(&t.value).to_string(),
                fixture,
                manufacturer: maker_of(&maker),
                model: cell_in(model_col, y),
                description: cell_in(desc_col, y),
                remarks: cell_in(remarks_col, y),
                ..ScheduledFixture::default()
            };
            for (c, col) in &keyed {
                let v = cell_in(Some(*col), y);
                if blank(&v) {
                    continue;
                }
                match c {
                    Col::Conn(k) => {
                        row.connections.insert((*k).to_string(), v);
                    }
                    Col::Elec(k) => {
                        row.electrical.insert((*k).to_string(), v);
                    }
                    _ => {}
                }
            }
            // The lines under it, to the next row (the last row's to the notes, or a few lines).
            let next_y = tags.get(i + 1).map(|n| n.at.y).or(stop_y).unwrap_or(y - LAST_ROW_PARTS_H * h).max(y - LAST_ROW_PARTS_H * h);
            let mut lines: Vec<f64> = texts
                .iter()
                .filter(|x| x.at.y < y - 0.5 * h && x.at.y > next_y + 0.5 * h && middle(x) >= x_lo && x.at.x <= x_hi)
                .map(|x| x.at.y)
                .collect();
            lines.sort_by(|a, b| b.total_cmp(a));
            lines.dedup_by(|a, b| (*a - *b).abs() <= 0.5 * h);
            for ly in lines.into_iter().take(40) {
                // A part's line giving a connection the tag's line leaves blank (a toilet's supply
                // stop the cold water, a sink's faucet the hot): the fixture's connection (Q6877).
                for (c, col) in &keyed {
                    if let Col::Conn(k) = c
                        && !row.fills(k)
                    {
                        let v = cell_in(Some(*col), ly);
                        if !blank(&v) && !zero_size(&v) {
                            row.connections.insert((*k).to_string(), v);
                        }
                    }
                }
                let (m, model, desc, rem) = (cell_in(maker_col, ly), cell_in(model_col, ly), cell_in(desc_col, ly), cell_in(remarks_col, ly));
                if !rem.is_empty() {
                    row.remarks = format!("{} {rem}", row.remarks).trim().to_string();
                }
                if !m.is_empty() || !model.is_empty() {
                    let part = m.split_once(':').map_or("", |(p, _)| p).trim().to_string();
                    row.parts.push(Part { part, manufacturer: maker_of(&m), model, description: desc });
                } else if !desc.is_empty() {
                    // A description's next line: the part's above it, else the row's.
                    match row.parts.last_mut() {
                        Some(p) => p.description = format!("{} {desc}", p.description).trim().to_string(),
                        None => row.description = format!("{} {desc}", row.description).trim().to_string(),
                    }
                }
            }
            if !row.fixture.is_empty() {
                rows.push(row);
            }
        }
        if rows.len() < 2 {
            continue;
        }
        let low = tags.last().map_or(tag_head.at.y, |t| t.at.y);
        let right = heads.last().map_or(tag_head.at.x, |(_, x)| *x);
        let found = FixtureSchedule { rows, extent: [tag_head.at.x - h, low - h, right + DESCRIPTION_H * h, tag_head.at.y + 2.0 * h], headers };
        if accept(&found) {
            return Some(found);
        }
    }
    None
}

/// The connection a rough-in header's words name (`COLD WATER` → `cw`, `WASTE BELOW GRADE`,
/// `WASTE BELOW SLAB`, `WASTE UNDERGROUND`, `WASTE B.G.` → `waste_below`), if one.
fn connection_key(label: &str) -> Option<&'static str> {
    let w: Vec<String> = header_words(label).split(' ').map(str::to_string).collect();
    let has = |x: &str| w.iter().any(|y| y == x);
    Some(if has("TRAP") {
        "trap"
    } else if (has("WASTE") || has("SANITARY") || has("SOIL") || has("SAN"))
        && (has("BELOW") || has("UNDERGROUND") || has("BG") || w.windows(2).any(|p| p == ["B", "G"]))
    {
        "waste_below"
    } else if has("WASTE") || has("SANITARY") || has("SOIL") || has("DRAIN") || has("SAN") || w == ["W"] {
        "waste"
    } else if has("VENT") || w == ["V"] {
        "vent"
    } else if has("COLD") || has("CW") || has("DCW") {
        "cw"
    } else if has("HOT") || has("HW") || has("DHW") {
        "hw"
    } else {
        return None;
    })
}

/// The rough-in tables among a sheet's texts: each table keyed by fixture name whose header
/// (one or more lines within a few heights of its `FIXTURE` header, a word stacked over the
/// columns it spans) names at least two connections; its rows the fixture names under it with
/// the size cells on their lines, each cell in the column whose header it is under. A table whose
/// header has a tag column is the fixture schedule, not this.
pub fn read_connections(texts: &[TextItem]) -> Vec<ConnectionRow> {
    let width = |t: &TextItem| CHAR_EM * t.height * t.value.trim().chars().count() as f64;
    let mut out: Vec<ConnectionRow> = Vec::new();
    let mut seen_anchor: Vec<(f64, f64)> = Vec::new();
    for a in texts.iter().filter(|t| {
        let u = header_words(&t.value);
        u.contains("FIXTURE") && u.split(' ').count() <= 4 && !u.contains("SCHEDULE") && t.height.is_finite() && t.height > 0.0
    }) {
        let h = a.height;
        if seen_anchor.iter().any(|(x, y)| (x - a.at.x).abs() < h && (y - a.at.y).abs() < h) {
            continue;
        }
        let band: Vec<&TextItem> = texts
            .iter()
            .filter(|t| {
                (t.at.y - a.at.y).abs() <= CONNECTION_BAND_H * h
                    && t.at.x >= a.at.x - 2.0 * h
                    && t.at.x <= a.at.x + CONNECTION_WIDTH_H * h
                    && (0.6 * h..=1.6 * h).contains(&t.height)
                    && !is_size(&t.value)
            })
            .collect();
        // A tag column on its header's line: the fixture schedule, not this.
        if texts
            .iter()
            .any(|t| (t.at.y - a.at.y).abs() <= CONNECTION_BAND_H * h && (t.at.x - a.at.x).abs() <= 40.0 * h && col_of(&t.value) == Col::Tag)
        {
            continue;
        }
        let range = |t: &TextItem| (t.at.x, t.at.x + width(t));
        let overlaps = |p: (f64, f64), q: (f64, f64)| p.0 < q.1 && q.0 < p.1;
        // The lowest text of each stack is its column; the texts over it name it, top down.
        let leaves: Vec<&TextItem> =
            band.iter().copied().filter(|t| !band.iter().any(|o| o.at.y < t.at.y - 0.3 * h && overlaps(range(o), range(t)))).collect();
        let mut columns: Vec<(Option<&'static str>, f64, f64, f64)> = leaves
            .iter()
            .map(|l| {
                let mut over: Vec<&&TextItem> = band.iter().filter(|o| overlaps(range(o), range(l))).collect();
                over.sort_by(|p, q| q.at.y.total_cmp(&p.at.y));
                let label = over.iter().map(|o| o.value.trim()).collect::<Vec<_>>().join(" ");
                let (x0, x1) = range(l);
                let key = if header_words(&label).contains("FIXTURE") { Some("fixture") } else { connection_key(&label) };
                (key, (x0 + x1) / 2.0, x0, x1)
            })
            .collect();
        columns.sort_by(|p, q| p.1.total_cmp(&q.1));
        let values: Vec<(&'static str, f64)> = columns.iter().filter_map(|c| c.0.filter(|k| *k != "fixture").map(|k| (k, c.1))).collect();
        let distinct: std::collections::BTreeSet<&str> = values.iter().map(|v| v.0).collect();
        if distinct.len() < 2 {
            continue;
        }
        seen_anchor.push((a.at.x, a.at.y));
        let spacing = values.windows(2).filter_map(|w| w.get(1).zip(w.first()).map(|(b, a)| b.1 - a.1)).fold(f64::INFINITY, f64::min);
        let spacing = if spacing.is_finite() && spacing > 0.0 { spacing } else { 6.0 * h };
        let first_x = values.first().map_or(a.at.x, |v| v.1) - 0.6 * spacing;
        let last_x = values.last().map_or(a.at.x, |v| v.1) + 0.6 * spacing;
        let bottom = band.iter().map(|t| t.at.y).fold(a.at.y, f64::min);
        // The fixture names under it, top down, left of its first size column.
        let mut names: Vec<&TextItem> = texts
            .iter()
            .filter(|t| {
                t.at.y < bottom - 0.5 * h
                    && t.at.y > bottom - CONNECTION_DEPTH_H * h
                    && t.at.x >= a.at.x - 12.0 * h
                    && t.at.x < first_x
                    && !is_size(&t.value)
                    && (0.6 * h..=1.6 * h).contains(&t.height)
            })
            .collect();
        names.sort_by(|p, q| q.at.y.total_cmp(&p.at.y).then(p.at.x.total_cmp(&q.at.x)));
        let mut lines: Vec<(f64, String)> = Vec::new();
        for n in names {
            match lines.last_mut() {
                Some((y, s)) if (*y - n.at.y).abs() <= 0.5 * h => {
                    s.push(' ');
                    s.push_str(n.value.trim());
                }
                _ => lines.push((n.at.y, n.value.trim().to_string())),
            }
        }
        let mut last_y = bottom;
        let mut pitch: Option<f64> = None;
        for (y, name) in lines.into_iter().take(MAX_CONNECTION_ROWS) {
            let gap = last_y - y;
            if pitch.is_some_and(|p| gap > 4.0 * p) {
                break;
            }
            let mut sizes: BTreeMap<String, String> = BTreeMap::new();
            for t in texts.iter().filter(|t| (t.at.y - y).abs() <= 0.5 * h && is_size(&t.value)) {
                let m = t.at.x + width(t) / 2.0;
                if m < first_x || m > last_x || blank(&t.value) {
                    continue;
                }
                if let Some((k, _)) =
                    values.iter().filter(|v| (v.1 - m).abs() <= 0.6 * spacing).min_by(|p, q| (p.1 - m).abs().total_cmp(&(q.1 - m).abs()))
                {
                    sizes.entry((*k).to_string()).or_insert_with(|| t.value.trim().to_string());
                }
            }
            if sizes.is_empty() {
                // A line with no size (a note under the table) ends it.
                if pitch.is_some() {
                    break;
                }
                continue;
            }
            if out.iter().any(|r| r.fixture == name) {
                continue;
            }
            if y < bottom - 0.5 * h {
                pitch = Some(pitch.map_or(gap, |p: f64| p.min(gap)));
            }
            last_y = y;
            out.push(ConnectionRow { fixture: name, sizes });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;

    fn t(value: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: value.into(), at: Vec2::new(x, y), height: 0.1, rotation: 0.0 }
    }

    #[test]
    fn a_schedules_rows_are_its_tags_with_the_cells_on_their_line() {
        let texts = [
            t("PLUMBING FIXTURE SCHEDULE", 12.0, 29.0),
            t("TAG", 11.46, 28.7),
            t("FIXTURE", 13.05, 28.7),
            t("MANUFACTURER", 15.6, 28.7),
            t("MODEL NO.", 18.5, 28.7),
            t("DESCRIPTION", 23.5, 28.7),
            t("P-1", 11.5, 25.95),
            t("WATER CLOSET", 12.7, 25.95),
            t("TANK/BOWL: PROFLO", 15.4, 25.95),
            t("PF6112WH/PF1501WH", 18.2, 25.95),
            t("1.28 GPF TWO-PIECE ELONGATED TOILET", 20.5, 25.95),
            // The toilet's seat, on the line under it.
            t("SEAT: PROFLO", 15.9, 25.75),
            t("PFTSHC2000W", 18.4, 25.75),
            t("P-2", 11.5, 24.9),
            t("LAVATORY", 12.9, 24.9),
            t("BOWL: SIGNATURE HARDWARE", 14.9, 24.9),
            t("447961", 18.7, 24.9),
            t("P-5", 11.5, 20.18),
            t("KITCHEN SINK", 12.7, 20.18),
            t("GENERAL NOTES:", 11.03, 11.94),
            t("P-9", 11.5, 11.0),
        ];
        let s = read_lettering(&texts, &[]).expect("schedule");
        let tags: Vec<&str> = s.rows.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["P-1", "P-2", "P-5"], "the notes under it end it");
        let wc = &s.rows[0];
        assert_eq!((wc.fixture.as_str(), wc.manufacturer.as_str(), wc.model.as_str()), ("WATER CLOSET", "PROFLO", "PF6112WH/PF1501WH"));
        assert_eq!(s.rows[1].manufacturer, "SIGNATURE HARDWARE");
        // The seat on the line under the toilet is its part, not a row.
        assert_eq!(wc.parts, [Part { part: "SEAT".into(), manufacturer: "PROFLO".into(), model: "PFTSHC2000W".into(), description: String::new() }]);
        assert!(s.extent[1] < 20.18 && s.extent[3] > 28.7);
        // A header without a FIXTURE column (a door schedule's TAG) is no plumbing schedule.
        assert!(read_lettering(&[t("TAG", 0.0, 10.0), t("WIDTH", 2.0, 10.0), t("D1", 0.0, 9.0), t("D2", 0.0, 8.0)], &[]).is_none());
    }

    /// Q6895: a mark wrapped onto two lines in its cell (`WH-` over `2,3,4,5,6`, a schedule read
    /// off a picture prints it so) is one row's mark, the list of its numbers; the rows under it
    /// are still read.
    #[test]
    fn a_mark_wrapped_onto_two_lines_is_one_rows_list_of_marks() {
        let texts = [
            t("PLUMBING FIXTURE SCHEDULE", 12.0, 29.0),
            t("TAG", 11.46, 28.7),
            t("DESCRIPTION", 13.05, 28.7),
            t("MANUF.", 17.4, 28.7),
            t("MODEL", 18.5, 28.7),
            t("WH-1", 11.47, 28.4),
            t("TANKLESS WATER HEATER", 12.9, 28.4),
            t("MAKERA", 17.4, 28.4),
            t("WH16", 18.5, 28.4),
            t("WH-", 11.47, 28.1),
            t("POINT OF USE WATER HEATER", 12.9, 28.1),
            t("MAKERA", 17.4, 28.1),
            t("WH3", 18.5, 28.1),
            t("2,3,4,5,6", 11.42, 27.85),
            t("FD-1", 11.47, 27.5),
            t("FLOOR DRAIN", 12.9, 27.5),
            t("MAKERB", 17.4, 27.5),
            t("FD200", 18.5, 27.5),
        ];
        let rules: Vec<(f64, f64, f64)> = [11.3, 12.18, 17.2, 18.3, 19.86].iter().map(|x| (*x, 27.3, 28.86)).collect();
        // (before Q6895 the column stopped at `WH-`: no mark, the end of the tags)
        let s = read_lettering(&texts, &rules).expect("schedule");
        let tags: Vec<&str> = s.rows.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["WH-1", "WH-2,3,4,5,6", "FD-1"], "{s:#?}");
        assert_eq!(s.rows[1].model, "WH3");
        assert_eq!(tags_of(&s.rows[1].tag)[1..], ["WH-2", "WH-3", "WH-4", "WH-5", "WH-6"]);
        // a line ending in a dash with words under it is no wrapped mark
        assert!(is_fixture_tag("WH-2,3,4,5,6") && !is_fixture_tag("WH-"));
    }

    #[test]
    fn a_ruled_schedules_cells_are_between_its_rules() {
        // A maker set against its column's right rule, a description from its left one.
        let texts = [
            t("TAG", 11.46, 28.7),
            t("FIXTURE", 13.05, 28.7),
            t("MANUFACTURER", 15.6, 28.7),
            t("MODEL NO.", 18.5, 28.7),
            t("DESCRIPTION", 23.5, 28.7),
            t("ET-1", 11.47, 27.99),
            t("EXPANSION TANK", 12.78, 27.99),
            t("AMTROL", 17.33, 27.99),
            t("ST-42V", 18.67, 27.99),
            t("20 GALLON TANK VOLUME.", 19.9, 27.99),
            t("FD", 11.5, 26.96),
            t("FLOOR DRAIN", 12.9, 26.96),
            t("ZURN", 17.4, 26.96),
            t("ZN4153NHBP", 18.4, 26.96),
        ];
        let rules: Vec<(f64, f64, f64)> = [11.3, 12.18, 14.52, 17.93, 19.86, 28.08].iter().map(|x| (*x, 26.0, 28.86)).collect();
        let s = read_lettering(&texts, &rules).expect("schedule");
        let tank = &s.rows[0];
        assert_eq!((tank.manufacturer.as_str(), tank.model.as_str(), tank.description.as_str()), ("AMTROL", "ST-42V", "20 GALLON TANK VOLUME."));
    }

    /// Q6755: a schedule keyed by a LABEL column, whose fixture names are lettered on two lines
    /// centred on their row (nothing of them on the tag's own line), with an equipment schedule
    /// under it whose key column is headed TYPE: every row is read with its whole name, and the
    /// next table's TYPE header is no row.
    #[test]
    fn a_label_keyed_schedule_reads_names_wrapped_on_two_lines_and_stops_at_the_next_tables_header() {
        let mut texts = vec![
            t("PLUMBING FIXTURE SCHEDULE", 12.0, 29.0),
            t("LABEL", 11.4, 28.7),
            t("FIXTURE TYPE", 12.6, 28.7),
            t("MANUFACTURER", 15.6, 28.7),
            t("MODEL", 18.5, 28.7),
            t("CW", 20.0, 28.7),
            t("WASTE", 21.0, 28.7),
        ];
        // Each row: its tag, its name on one line or two around the tag's line, its maker.
        let rows: [(&str, &[&str], &str, f64); 4] = [
            ("QA", &["FLOOR DRAIN"], "MAKERA", 28.2),
            ("QB", &["GREASE", "INTERCEPTOR"], "MAKERB", 27.6),
            ("QC", &["WATER", "CLOSET"], "MAKERC", 27.0),
            ("QD-1", &["MOP SINK"], "MAKERD", 26.4),
        ];
        for (tag, name, maker, y) in rows {
            texts.push(t(tag, 11.45, y));
            match name {
                [one] => texts.push(t(one, 12.6, y)),
                lines => {
                    for (k, l) in lines.iter().enumerate() {
                        texts.push(t(l, 12.6, y + 0.07 - 0.14 * k as f64));
                    }
                }
            }
            texts.push(t(maker, 15.6, y));
            texts.push(t("3\"", 21.0, y));
        }
        // The equipment schedule under it, its key column headed TYPE.
        texts.extend([
            t("PLUMBING EQUIPMENT SCHEDULE", 12.0, 25.6),
            t("TYPE", 11.45, 25.3),
            t("FIXTURE TYPE", 12.6, 25.3),
            t("QW", 11.45, 24.9),
            t("WATER HEATER", 12.6, 24.9),
        ]);
        let s = read_lettering(&texts, &[]).expect("schedule");
        let got: Vec<(&str, &str)> = s.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str())).collect();
        assert_eq!(got, [("QA", "FLOOR DRAIN"), ("QB", "GREASE INTERCEPTOR"), ("QC", "WATER CLOSET"), ("QD-1", "MOP SINK")]);
        assert_eq!(s.rows[2].manufacturer, "MAKERC");
    }

    #[test]
    fn fixture_tags_are_short_capitals_and_numbers() {
        for ok in ["P-1", "P-2H", "EEW", "WH-1,2,3", "TP-1"] {
            assert!(is_fixture_tag(ok), "{ok}");
        }
        for no in ["GENERAL NOTES:", "1.", "P-", "lav", "A VERY LONG TAG"] {
            assert!(!is_fixture_tag(no), "{no}");
        }
    }
    fn th(value: &str, x: f64, y: f64, h: f64) -> TextItem {
        TextItem { value: value.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    #[test]
    fn a_schedules_columns_go_by_their_names_in_any_order() {
        // Makers first, `MARK` for the tag, `MFR` and a two-line `CATALOG` / `NO.` header, the
        // connection sizes and the electrical data in columns of their own.
        let texts = [
            t("MFR", 10.0, 30.0),
            t("CATALOG", 12.0, 30.0),
            t("NO.", 12.1, 29.85),
            t("MARK", 14.0, 30.0),
            t("FIXTURE", 15.5, 30.0),
            t("CW", 18.0, 30.0),
            t("HW", 19.0, 30.0),
            t("W", 20.0, 30.0),
            t("V", 21.0, 30.0),
            t("VOLTS", 22.0, 30.0),
            t("REMARKS", 23.5, 30.0),
            t("NOTE: A SENTENCE LETTERED ON THE HEADER LINE", 26.0, 30.0),
            t("MAKER TWO", 9.8, 29.5),
            t("AB-100", 12.0, 29.5),
            t("WC-1", 14.0, 29.5),
            t("WATER CLOSET", 15.2, 29.5),
            t("1/2\"", 18.0, 29.5),
            t("--", 19.0, 29.5),
            t("3\"", 20.0, 29.5),
            t("2\"", 21.0, 29.5),
            t("PROVIDE SEAT", 23.4, 29.5),
            t("AND STOP.", 23.4, 29.35),
            t("MAKER THREE", 9.8, 29.0),
            t("CP-9", 12.0, 29.0),
            t("RP-1", 14.0, 29.0),
            t("CIRCULATING PUMP", 15.0, 29.0),
            t("120", 22.0, 29.0),
        ];
        let s = read_lettering(&texts, &[]).expect("schedule");
        assert_eq!(s.rows.len(), 2);
        let wc = &s.rows[0];
        assert_eq!((wc.tag.as_str(), wc.manufacturer.as_str(), wc.model.as_str()), ("WC-1", "MAKER TWO", "AB-100"));
        assert_eq!(wc.connections.get("cw").map(String::as_str), Some("1/2\""));
        assert_eq!(wc.connections.get("waste").map(String::as_str), Some("3\""));
        assert!(!wc.connections.contains_key("hw"), "a `--` cell is no connection");
        assert_eq!(wc.remarks, "PROVIDE SEAT AND STOP.", "the remarks' second line stays with its row");
        assert!(s.headers.iter().any(|h| h == "CATALOG NO."), "{:?}", s.headers);
        assert_eq!(s.headers.last().map(String::as_str), Some("REMARKS"), "a note on the header's line is no column: {:?}", s.headers);
        let pump = &s.rows[1];
        assert_eq!(pump.electrical.get("volts").map(String::as_str), Some("120"));
        assert_eq!(pump.model, "CP-9");
    }

    #[test]
    fn two_schedules_side_by_side_are_two_tables_and_a_type_column_needs_a_fixture_title() {
        // A two-sided sheet: the left table's header row ends at the right table's TAG.
        let texts = [
            t("TAG", 10.0, 20.0),
            t("FIXTURE", 11.0, 20.0),
            t("MANUFACTURER", 13.0, 20.0),
            t("TAG", 20.0, 20.0),
            t("FIXTURE", 21.0, 20.0),
            t("MANUFACTURER", 23.0, 20.0),
            t("L-1", 10.0, 19.5),
            t("LAVATORY", 10.9, 19.5),
            t("MAKER ONE", 12.9, 19.5),
            t("L-2", 10.0, 19.0),
            t("SINK", 10.9, 19.0),
            t("MAKER ONE", 12.9, 19.0),
            t("S-1", 20.0, 19.5),
            t("SHOWER", 20.9, 19.5),
            t("MAKER FOUR", 22.9, 19.5),
        ];
        let s = read_lettering(&texts, &[]).expect("schedule");
        let tags: Vec<&str> = s.rows.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["L-1", "L-2"]);
        assert_eq!(s.headers.len(), 3, "the right table's columns are not this one's: {:?}", s.headers);
        // `TYPE` names the fixture only under a fixture schedule's title.
        let typed = |title: &str| {
            let mut v = vec![t("MARK", 0.0, 10.0), t("TYPE", 1.5, 10.0), t("MAKE", 4.0, 10.0)];
            v.push(t(title, 0.0, 10.4));
            v.extend([t("A-1", 0.0, 9.5), t("FLOOR DRAIN", 1.4, 9.5), t("MAKER", 4.0, 9.5), t("A-2", 0.0, 9.0), t("CLEANOUT", 1.4, 9.0)]);
            read_lettering(&v, &[])
        };
        assert_eq!(typed("PLUMBING FIXTURE SCHEDULE").map(|s| s.rows.len()), Some(2));
        assert!(typed("DOOR SCHEDULE").is_none(), "a door schedule's MARK and TYPE are no fixture schedule");
    }

    #[test]
    fn under_a_fixture_title_a_type_column_holds_the_marks_and_a_description_names_the_fixture() {
        // `TYPE | DESCRIPTION | MANUFACTURER | MODEL`: no TAG or MARK header, no FIXTURE column.
        let table = |title: &str, head: &str| {
            let mut v =
                vec![t(title, 0.0, 10.4), t(head, 0.0, 10.0), t("DESCRIPTION", 1.5, 10.0), t("MANUFACTURER", 5.0, 10.0), t("MODEL", 7.0, 10.0)];
            v.extend([
                t("P-1", 0.0, 9.5),
                t("WATER CLOSET, FLOOR MOUNTED", 1.4, 9.5),
                t("MAKER ONE", 4.9, 9.5),
                t("AB-1", 7.0, 9.5),
                t("P-2", 0.0, 9.0),
                t("LAVATORY, WALL HUNG", 1.4, 9.0),
                t("MAKER ONE", 4.9, 9.0),
                t("AB-2", 7.0, 9.0),
            ]);
            read_lettering(&v, &[])
        };
        let s = table("PLUMBING FIXTURE SCHEDULE", "TYPE").expect("schedule");
        let rows: Vec<(&str, &str, &str)> = s.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str(), r.model.as_str())).collect();
        assert_eq!(rows, [("P-1", "WATER CLOSET, FLOOR MOUNTED", "AB-1"), ("P-2", "LAVATORY, WALL HUNG", "AB-2")]);
        assert_eq!(table("PLUMBING FIXTURE SCHEDULE", "MARK").map(|s| s.rows.len()), Some(2), "a MARK column and a description");
        assert!(table("DOOR SCHEDULE", "MARK").is_none(), "a door schedule's marks and descriptions are no fixtures");
        assert!(table("ROOM FINISH SCHEDULE", "TYPE").is_none());
    }

    #[test]
    fn a_rough_in_tables_columns_take_their_stacked_headers() {
        // `WASTE` over `ABOVE GRADE` and `BELOW GRADE`, `COLD` over `WATER`: drawn y up.
        let h = 9.5;
        let texts = [
            th("WASTE", 1271.7, 461.3, h),
            th("COLD", 1380.9, 453.3, h),
            th("HOT", 1428.9, 453.3, h),
            th("PLUMBING FIXTURE", 1037.0, 447.9, h),
            th("TRAP", 1208.5, 447.9, h),
            th("VENT", 1340.6, 447.9, h),
            th("ABOVE", 1249.8, 445.1, h),
            th("BELOW", 1293.1, 445.1, h),
            th("WATER", 1377.1, 442.7, h),
            th("WATER", 1422.0, 442.7, h),
            th("GRADE", 1249.3, 434.6, h),
            th("GRADE", 1293.5, 434.6, h),
            th("WATER CLOSET (TANK)", 1015.3, 415.7, h),
            th("--", 1218.0, 415.7, h),
            th("3\"", 1261.7, 415.7, h),
            th("3\"", 1305.8, 415.7, h),
            th("2\"", 1348.9, 415.7, h),
            th("1/2\"", 1385.9, 415.7, h),
            th("--", 1435.8, 415.7, h),
            th("LAVATORY", 1057.9, 395.0, h),
            th("1-1/2\"", 1208.7, 395.0, h),
            th("1-1/2\"", 1253.5, 395.0, h),
            th("2\"", 1305.8, 395.0, h),
            th("1-1/2\"", 1340.7, 395.0, h),
            th("1/2\"", 1385.9, 395.0, h),
            th("1/2\"", 1430.7, 395.0, h),
            th("GENERAL NOTES:", 1015.3, 261.3, h),
        ];
        let rows = read_connections(&texts);
        assert_eq!(rows.len(), 2, "{rows:?}");
        let wc = &rows[0];
        assert_eq!(wc.fixture, "WATER CLOSET (TANK)");
        assert_eq!(wc.sizes.get("waste").map(String::as_str), Some("3\""));
        assert_eq!(wc.sizes.get("vent").map(String::as_str), Some("2\""));
        assert_eq!(wc.sizes.get("cw").map(String::as_str), Some("1/2\""));
        assert!(!wc.sizes.contains_key("trap") && !wc.sizes.contains_key("hw"), "`--` cells: {wc:?}");
        let lav = &rows[1];
        assert_eq!(lav.sizes.get("trap").map(String::as_str), Some("1-1/2\""));
        assert_eq!(lav.sizes.get("waste_below").map(String::as_str), Some("2\""));
        assert_eq!(lav.sizes.get("hw").map(String::as_str), Some("1/2\""));
        // Q6761: the below-grade column under any of its usual names.
        for below in ["WASTE BELOW SLAB", "WASTE UNDERGROUND", "SAN B.G."] {
            assert_eq!(connection_key(below), Some("waste_below"), "{below}");
        }
        assert_eq!(connection_key("WASTE ABOVE GRADE"), Some("waste"));
        // Another layout: one header line, the water columns first, abbreviated.
        let texts = [
            t("FIXTURE", 0.0, 10.0),
            t("CW", 3.0, 10.0),
            t("HW", 4.0, 10.0),
            t("SAN", 5.0, 10.0),
            t("VENT", 6.0, 10.0),
            t("SHOWER", 0.0, 9.6),
            t("1/2\"", 3.0, 9.6),
            t("1/2\"", 4.0, 9.6),
            t("2\"", 5.0, 9.6),
            t("1-1/2\"", 6.0, 9.6),
            t("HOSE BIBB", 0.0, 9.3),
            t("3/4\"", 3.0, 9.3),
        ];
        let rows = read_connections(&texts);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].sizes.get("waste").map(String::as_str), Some("2\""), "SAN is the waste");
        assert_eq!(rows[1].fixture, "HOSE BIBB");
        assert_eq!(rows[1].sizes.len(), 1, "{rows:?}");
        // The fixture schedule's header (a tag column) is not a rough-in table.
        let sched = [t("TAG", 0.0, 10.0), t("FIXTURE", 1.0, 10.0), t("CW", 3.0, 10.0), t("HW", 4.0, 10.0), t("P-1", 0.0, 9.5), t("1/2\"", 3.0, 9.5)];
        assert!(read_connections(&sched).is_empty());
    }

    #[test]
    fn sizes_and_tag_lists_read() {
        for ok in ["1/2\"", "1-1/2\"", "3\"", "2", "--", "3/4"] {
            assert!(is_size(ok), "{ok}");
        }
        for no in ["P-1", "LAVATORY", "1/2 TURN STOP", ""] {
            assert!(!is_size(no), "{no}");
        }
        assert_eq!(tags_of("WH-1,2,3"), ["WH-1,2,3", "WH-1", "WH-2", "WH-3"]);
        assert_eq!(tags_of("P-1H"), ["P-1H"]);
    }

    /// A legend lettered left of a schedule on its header line (its own symbol headers drawn as
    /// shapes, so no tag header ends it): `DESCRIPTION | ABBREVIATIONS`, its rows' words on the
    /// schedule's row lines. `at` shifts the whole sheet off the origin.
    fn legend_beside(at: f64) -> Vec<TextItem> {
        vec![
            t("DESCRIPTION", at + 2.3, 28.73),
            t("ABBREVIATIONS", at + 7.6, 28.73),
            t("FCO", at + 1.6, 25.95),
            t("FLOOR CLEAN OUT", at + 2.3, 25.95),
            t("HB", at + 7.6, 25.95),
            t("HOSE BIBB", at + 2.3, 24.9),
            t("STRAINER", at + 2.3, 23.9),
        ]
    }

    #[test]
    fn a_legend_beside_a_ruled_schedule_lends_it_no_column() {
        for at in [0.0, 40.0] {
            let mut texts = legend_beside(at);
            texts.extend([
                t("TAG", at + 11.46, 28.71),
                t("FIXTURE", at + 13.05, 28.71),
                t("MANUFACTURER", at + 15.6, 28.71),
                t("MODEL NO.", at + 18.5, 28.71),
                t("DESCRIPTION", at + 23.5, 28.71),
                t("PF-1A", at + 11.5, 25.95),
                t("ACCESSIBLE WATER CLOSET", at + 12.7, 25.95),
                t("MAKER ONE", at + 15.4, 25.95),
                t("WC-100", at + 18.2, 25.95),
                t("ELONGATED TOILET", at + 20.5, 25.95),
                t("PF-2A", at + 11.5, 24.9),
                t("ACCESSIBLE LAVATORY", at + 12.9, 24.9),
                t("MAKER TWO", at + 14.9, 24.9),
                t("LV-200", at + 18.6, 24.9),
                t("UNDERMOUNT SINK", at + 20.5, 24.9),
                t("PF-3A", at + 11.5, 23.9),
                t("ACCESSIBLE TUB SHOWER", at + 12.7, 23.9),
                t("MAKER THREE", at + 15.4, 23.9),
                t("TS-300", at + 18.2, 23.9),
                t("TUB AND SHOWER UNIT", at + 20.5, 23.9),
            ]);
            // Each table's frame: its rules over and under the header line, the legend's drawn
            // cell by cell; the column rules cross the header line, the schedule's left side not
            // among them (its tag column's nearest rule on the left is the legend's right side).
            let rules = Rules {
                verticals: [1.52, 2.24, 7.52, 10.59, 12.18, 14.52, 17.93, 19.86, 34.35].iter().map(|x| (at + x, 21.0, 28.87)).collect(),
                horizontals: vec![
                    (28.87, at + 1.52, at + 7.52),
                    (28.87, at + 7.52, at + 10.59),
                    (28.66, at + 1.52, at + 10.59),
                    (28.86, at + 11.04, at + 34.35),
                    (28.45, at + 11.04, at + 34.35),
                ],
            };
            let s = read_ruled(&texts, &rules).expect("schedule");
            assert_eq!(s.headers, ["TAG", "FIXTURE", "MANUFACTURER", "MODEL NO.", "DESCRIPTION"], "at {at}");
            let got: Vec<(&str, &str, &str)> = s.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str(), r.description.as_str())).collect();
            assert_eq!(
                got,
                [
                    ("PF-1A", "ACCESSIBLE WATER CLOSET", "ELONGATED TOILET"),
                    ("PF-2A", "ACCESSIBLE LAVATORY", "UNDERMOUNT SINK"),
                    ("PF-3A", "ACCESSIBLE TUB SHOWER", "TUB AND SHOWER UNIT")
                ],
                "at {at}"
            );

            // A schedule with no description column of its own and a ruled legend right of it:
            // the legend's descriptions are none of its rows'.
            let mut right: Vec<TextItem> = texts.iter().filter(|x| x.at.x < at + 20.0 && x.at.x > at + 11.0).cloned().collect();
            right.extend(legend_beside(at + 24.0));
            let rules = Rules {
                verticals: [12.18, 14.52, 17.93, 20.5, 25.52, 26.24, 31.52, 34.59].iter().map(|x| (at + x, 21.0, 28.87)).collect(),
                horizontals: vec![
                    (28.86, at + 11.04, at + 20.5),
                    (28.45, at + 11.04, at + 20.5),
                    (28.87, at + 25.52, at + 34.59),
                    (28.66, at + 25.52, at + 34.59),
                ],
            };
            let s = read_ruled(&right, &rules).expect("schedule");
            assert_eq!(s.headers, ["TAG", "FIXTURE", "MANUFACTURER", "MODEL NO."], "at {at}");
            assert!(s.rows.iter().all(|r| r.description.is_empty()), "at {at}: {:?}", s.rows);
        }
    }

    #[test]
    fn an_unruled_schedule_ends_at_a_header_it_already_has() {
        // No rules at all, the schedule's description column next to its tags: the legend's
        // `DESCRIPTION` left of it repeats a header the schedule has, so the legend is another table.
        let mut texts = legend_beside(0.0);
        texts.extend([
            t("PLUMBING FIXTURE SCHEDULE", 16.0, 29.2),
            t("TAG", 11.46, 28.71),
            t("DESCRIPTION", 13.0, 28.71),
            t("FIXTURE", 17.0, 28.71),
            t("MFR", 20.0, 28.71),
            t("MODEL", 22.0, 28.71),
            t("PF-1A", 11.5, 25.95),
            t("ELONGATED TOILET", 12.6, 25.95),
            t("ACCESSIBLE WATER CLOSET", 16.5, 25.95),
            t("MAKER ONE", 19.8, 25.95),
            t("WC-100", 21.8, 25.95),
            t("PF-2A", 11.5, 24.9),
            t("UNDERMOUNT SINK", 12.6, 24.9),
            t("ACCESSIBLE LAVATORY", 16.6, 24.9),
            t("MAKER TWO", 19.6, 24.9),
            t("LV-200", 21.9, 24.9),
        ]);
        let s = read_lettering(&texts, &[]).expect("schedule");
        assert_eq!(s.headers, ["ABBREVIATIONS", "TAG", "DESCRIPTION", "FIXTURE", "MFR", "MODEL"]);
        let got: Vec<(&str, &str)> = s.rows.iter().map(|r| (r.tag.as_str(), r.description.as_str())).collect();
        assert_eq!(got, [("PF-1A", "ELONGATED TOILET"), ("PF-2A", "UNDERMOUNT SINK")]);
    }

    /// fix-schedule-plan-mark-header-unread: a plumbing fixture schedule whose tag column is
    /// headed `PLAN` over `MARK` (two lines in one cell), its other headings centred on the
    /// header's height, a `CONNECTION SIZES` group heading over `CW | HW | W | V`, and marks that
    /// are bare numbers. Unruled and ruled; and the same with `FIXTURE` over `TAG`, its headings
    /// on the top line and lettered tags.
    #[test]
    fn a_tag_heading_stacked_on_two_lines_heads_numbered_marks() {
        let schedule = |top: (&str, &str), single_y: f64, marks: [&str; 3]| {
            let mut v = vec![
                t("PLUMBING FIXTURE SCHEDULE", 4.0, 10.6),
                t(top.0, 0.05, 10.15),
                t(top.1, 0.05, 10.0),
                t("DESCRIPTION", 1.0, single_y),
                t("MANUFACTURER", 3.5, single_y),
                t("MODEL", 5.5, single_y),
                t("TRIM", 7.0, single_y),
                t("CONNECTION SIZES (IN)", 8.0, 10.15),
                t("CW", 8.0, 10.0),
                t("HW", 8.5, 10.0),
                t("W", 9.0, 10.0),
                t("V", 9.5, 10.0),
                t("NOTES", 10.5, single_y),
            ];
            let rows = [
                (9.6, "WALL HUNG LAVATORY", "MAKER ONE", "AB-100", "1/2\"", "1/2\"", "1-1/2\"", "1-1/4\""),
                (9.2, "WATER CLOSET, ADA", "MAKER ONE", "AB-200", "1\"", "--", "4\"", "2\""),
                (8.8, "SERVICE SINK", "MAKER TWO", "CD-300", "3/4\"", "3/4\"", "3\"", "1-1/2\""),
            ];
            for (mark, (y, fixture, maker, model, cw, hw, w, vent)) in marks.into_iter().zip(rows) {
                v.extend([
                    t(mark, 0.05, y),
                    t(fixture, 1.0, y),
                    t(maker, 3.5, y),
                    t(model, 5.5, y),
                    t(cw, 8.0, y),
                    t(hw, 8.5, y),
                    t(w, 9.0, y),
                    t(vent, 9.5, y),
                ]);
            }
            v
        };
        // Its rules: columns, the sub-columns from the group's rule down, the rules over and under
        // the header.
        let mut verticals: Vec<(f64, f64, f64)> = [0.0, 0.9, 3.4, 5.4, 6.9, 7.9, 9.9, 11.5].iter().map(|x| (*x, 8.6, 10.35)).collect();
        verticals.extend([8.4, 8.9, 9.4].iter().map(|x| (*x, 8.6, 10.1)));
        let rules = Rules { verticals, horizontals: vec![(10.35, 0.0, 11.5), (10.1, 7.9, 9.9), (9.85, 0.0, 11.5), (8.6, 0.0, 11.5)] };
        for (top, single_y, marks) in [(("PLAN", "MARK"), 10.075, ["1", "2", "3"]), (("FIXTURE", "TAG"), 10.15, ["P-1", "P-2", "P-3"])] {
            let v = schedule(top, single_y, marks);
            for (name, s) in [("unruled", read_lettering(&v, &[])), ("ruled", read_ruled(&v, &rules))] {
                let s = s.unwrap_or_else(|| panic!("{top:?} {name}: no schedule"));
                let got: Vec<(&str, &str, &str, &str)> =
                    s.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str(), r.manufacturer.as_str(), r.model.as_str())).collect();
                assert_eq!(
                    got,
                    [
                        (marks[0], "WALL HUNG LAVATORY", "MAKER ONE", "AB-100"),
                        (marks[1], "WATER CLOSET, ADA", "MAKER ONE", "AB-200"),
                        (marks[2], "SERVICE SINK", "MAKER TWO", "CD-300"),
                    ],
                    "{top:?} {name}: {s:?}"
                );
                assert_eq!(s.headers.first().map(String::as_str), Some(format!("{} {}", top.0, top.1).as_str()), "{top:?} {name}: {:?}", s.headers);
                let first = s.rows.first().unwrap_or_else(|| panic!("rows"));
                assert_eq!(first.connections.get("cw").map(String::as_str), Some("1/2\""), "{top:?} {name}: {:?}", s.headers);
                assert_eq!(first.connections.get("vent").map(String::as_str), Some("1-1/4\""), "{top:?} {name}: {:?}", s.headers);
            }
        }
        // Numbered notes under lettered marks are no more rows; a key heading alone over numbers
        // with nothing naming fixtures is no schedule.
        let mut v = schedule(("FIXTURE", "TAG"), 10.15, ["P-1", "P-2", "P-3"]);
        v.extend([t("1", 0.05, 8.4), t("PROVIDE STOPS", 1.0, 8.4)]);
        assert_eq!(read_lettering(&v, &[]).map(|s| s.rows.len()), Some(3));
        let bare = [t("PLAN", 0.0, 10.15), t("MARK", 0.0, 10.0), t("QTY", 2.0, 10.075), t("1", 0.0, 9.5), t("2", 0.0, 9.0)];
        assert!(read_lettering(&bare, &[]).is_none());
        assert!(is_numbered_tag("12") && !is_numbered_tag("1.") && !is_numbered_tag("1234") && !is_fixture_tag("1"));
    }

    /// Q6705: a schedule under its title whose key column is headed FIXTURE (or FIXTURE over NO.)
    /// with the tags in it, an abbreviations list between the title and the header: read on a
    /// sheet titled for it; untitled, such a column is no tag column.
    #[test]
    fn a_titled_schedule_keyed_by_its_fixture_column_is_read_past_a_legend() {
        let rows = |head: &[TextItem]| {
            let mut v = vec![
                t("PLUMBING FIXTURE SCHEDULE", 2.0, 14.0),
                // The abbreviations under the title: no rows of it, no header.
                t("ABBREVIATIONS", 2.0, 13.6),
                t("AFF - ABOVE FINISHED FLOOR", 2.0, 13.4),
                t("CW - COLD WATER", 2.0, 13.25),
                t("HW - HOT WATER", 2.0, 13.1),
            ];
            v.extend_from_slice(head);
            v.extend([
                t("DESCRIPTION", 2.0, 10.0),
                t("MANUFACTURER", 6.0, 10.0),
                t("MODEL", 8.5, 10.0),
                t("CW", 10.0, 10.0),
                t("ZZ-1", 0.0, 9.5),
                t("WATER CLOSET, FLOOR MOUNTED", 2.0, 9.5),
                t("MAKER ONE", 6.0, 9.5),
                t("AB-1", 8.5, 9.5),
                t("1/2\"", 10.0, 9.5),
                t("YY-1", 0.0, 9.0),
                t("LAVATORY, WALL HUNG", 2.0, 9.0),
                // A description's second line between rows joins the row above.
                t("WITH TRAP GUARD", 2.0, 8.85),
                t("MAKER ONE", 6.0, 9.0),
                t("AB-2", 8.5, 9.0),
                t("XX-2", 0.0, 8.5),
                t("FLOOR SINK", 2.0, 8.5),
                t("MAKER TWO", 6.0, 8.5),
                t("AB-3", 8.5, 8.5),
            ]);
            v
        };
        let one_line = rows(&[t("FIXTURE", 0.0, 10.0)]);
        let stacked = rows(&[t("FIXTURE", 0.0, 10.14), t("NO.", 0.05, 10.0)]);
        for (what, texts) in [("FIXTURE", &one_line), ("FIXTURE over NO.", &stacked)] {
            let s = read_lettering_where(texts, &Rules::default(), true, &|_| true).unwrap_or_else(|| panic!("{what}: schedule"));
            let got: Vec<(&str, &str, &str)> = s.rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str(), r.model.as_str())).collect();
            assert_eq!(
                got,
                [("ZZ-1", "WATER CLOSET, FLOOR MOUNTED", "AB-1"), ("YY-1", "LAVATORY, WALL HUNG", "AB-2"), ("XX-2", "FLOOR SINK", "AB-3")],
                "{what}"
            );
            assert_eq!(s.rows[0].connections.get("cw").map(String::as_str), Some("1/2\""), "{what}");
            assert!(s.rows[1].description.ends_with("WITH TRAP GUARD"), "{what}: {:?}", s.rows[1].description);
            // The title is set far above the header (the abbreviations between): read as an
            // untitled sheet's lettering, a FIXTURE column holding the tags is none.
            assert!(read_lettering(texts, &[]).is_none(), "{what}: untitled");
        }
        // A rough-in table's PLUMBING FIXTURE column names fixtures, never tags.
        let rough = [
            t("PLUMBING FIXTURE", 0.0, 10.0),
            t("DESCRIPTION", 3.0, 10.0),
            t("WATER CLOSET", 0.0, 9.5),
            t("FLOOR MOUNTED", 3.0, 9.5),
            t("LAVATORY", 0.0, 9.0),
            t("WALL HUNG", 3.0, 9.0),
        ];
        assert!(read_lettering_where(&rough, &Rules::default(), true, &|_| true).is_none());
    }

    /// A schedule's connection columns are the ones its headers name and any its rows fill; a
    /// dash of either kind is a blank cell, no connection (Q6877).
    #[test]
    fn a_schedules_connection_columns_are_its_headers_and_filled_cells() {
        let row = |tag: &str, cells: &[(&str, &str)]| ScheduledFixture {
            tag: tag.into(),
            connections: cells.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect(),
            ..ScheduledFixture::default()
        };
        let sink = row("S-9", &[("waste", "—"), ("cw", "1/2\""), ("hw", "–"), ("vent", "N/A")]);
        assert!(sink.fills("cw"));
        assert!(!sink.fills("waste") && !sink.fills("hw") && !sink.fills("vent") && !sink.fills("trap"));
        // A zero size is no connection either (`0"` in a column the schedule has).
        let drain = row("D-9", &[("waste", "4\""), ("vent", "0\""), ("cw", "0"), ("hw", "0.0 IN")]);
        assert!(drain.fills("waste") && !drain.fills("vent") && !drain.fills("cw") && !drain.fills("hw"));
        assert!(row("X-9", &[("cw", "10\"")]).fills("cw"), "a size with a zero in it is a size");
        let s = FixtureSchedule {
            rows: vec![sink, row("Q-2", &[("waste", "3\""), ("vent", "2\"")])],
            extent: [0.0; 4],
            headers: vec!["MARK".into(), "FIXTURE".into(), "H.W.".into()],
        };
        let cols: Vec<String> = s.connection_columns().into_iter().collect();
        assert_eq!(cols, ["cw", "hw", "vent", "waste"]);
        // A schedule put together from rows only (no headers): the columns its rows fill.
        let bare = FixtureSchedule { headers: Vec::new(), ..s };
        assert_eq!(bare.connection_columns().into_iter().collect::<Vec<_>>(), ["cw", "vent", "waste"]);
    }

    /// A group heading over its columns (`ROUGH IN` over `W`, `V`, `CW`, `HW`, the other headers
    /// centred on both lines) reads each as a connection column, ruled or not, and a part's line
    /// under a row (its supply stop, its faucet) gives the connections its tag's line leaves
    /// blank (Q6877).
    #[test]
    fn a_group_headings_columns_and_the_part_lines_give_the_connections() {
        let mut texts = vec![
            t("PLUMBING FIXTURE SCHEDULE", 3.0, 10.5),
            t("MARK", 0.0, 10.0),
            t("DESCRIPTION", 1.0, 10.0),
            t("ROUGH IN", 5.9, 10.085),
            t("MANUFACTURER", 8.0, 10.0),
        ];
        for (v, x) in [("W", 5.45), ("V", 5.95), ("CW", 6.4), ("HW", 6.9)] {
            texts.push(t(v, x, 9.915));
        }
        // Rows: tag, description, W, V, CW, HW, maker; a part line: description, cells, maker.
        let lines: [(&str, &str, [&str; 4], &str, f64); 6] = [
            ("Q-1", "WATER CLOSET", ["4\"", "2\"", "-", "-"], "MAKER A", 9.7),
            ("", "SUPPLY AND STOP", ["-", "-", "1/2\"", "-"], "MAKER B", 9.55),
            ("Q-2", "LAVATORY", ["2\"", "1-1/2\"", "-", "-"], "MAKER C", 9.3),
            ("", "FAUCET", ["-", "-", "1/2\"", "1/2\""], "MAKER D", 9.15),
            ("Q-3", "FLOOR SINK", ["-", "-", "1/2\"", "—"], "MAKER E", 8.9),
            ("Q-4", "CLEANOUT", ["-", "-", "-", "-"], "MAKER F", 8.6),
        ];
        for (tag, desc, cells, maker, y) in lines {
            if !tag.is_empty() {
                texts.push(t(tag, 0.0, y));
            }
            texts.push(t(desc, 1.0, y));
            for (v, x) in cells.iter().zip([5.45, 5.95, 6.4, 6.9]) {
                texts.push(t(v, x, y));
            }
            texts.push(t(maker, 8.0, y));
        }
        // Unruled, and ruled: the group's sides and the outer columns' rules through the header
        // row, the group's own rules from under its heading down.
        let ruled = vec![
            (-0.2, 8.4, 10.2),
            (0.8, 8.4, 10.2),
            (5.3, 8.4, 10.2),
            (7.3, 8.4, 10.2),
            (11.0, 8.4, 10.2),
            (5.8, 8.4, 9.98),
            (6.3, 8.4, 9.98),
            (6.8, 8.4, 9.98),
        ];
        for verticals in [Vec::new(), ruled] {
            let s = read_lettering(&texts, &verticals).unwrap_or_else(|| panic!("read with {verticals:?}"));
            assert_eq!(s.connection_columns().into_iter().collect::<Vec<_>>(), ["cw", "hw", "vent", "waste"], "{:?}", s.headers);
            let conn = |tag: &str| {
                s.rows
                    .iter()
                    .find(|r| r.tag == tag)
                    .map(|r| r.connections.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "))
                    .unwrap_or_else(|| panic!("{tag}: {:?}", s.rows))
            };
            assert_eq!(conn("Q-1"), "cw 1/2\", vent 2\", waste 4\"", "{verticals:?}");
            assert_eq!(conn("Q-2"), "cw 1/2\", hw 1/2\", vent 1-1/2\", waste 2\"", "{verticals:?}");
            assert_eq!(conn("Q-3"), "cw 1/2\"", "{verticals:?}");
            assert_eq!(conn("Q-4"), "", "{verticals:?}");
            let q1 = s.rows.iter().find(|r| r.tag == "Q-1").map(|r| (r.manufacturer.clone(), r.parts.len()));
            assert_eq!(q1, Some(("MAKER A".to_string(), 1)), "the maker column still its own: {verticals:?}");
        }
    }
}
