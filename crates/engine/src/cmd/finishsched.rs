//! Room finishes read from a PDF set (Q6773): the room finish schedule (a row per room: its
//! floor, base, wall and ceiling finishes and its ceiling height), the finish legends and
//! material legends that key each finish mark to its product (`SC-01  SEALED CONCRETE`,
//! `EB-1  EPOXY BASE  6" HIGH BASE`), and, where a set has no schedule by room, the finish marks a
//! finish floor plan prints stacked under each room's tag. Each spec room gets what its row (or
//! its tag) gives: its floor, wall and ceiling finish in `materials`, its base in `base`, its
//! ceiling height when the row prints one. What a cell says of no finish (`N/A`, `OPEN TO
//! STRUCTURE`) is kept as printed: the takeoff lays no base and the build no ceiling there.
//!
//! The words are rule data ([`cadaddy_mepfix::wordrules`]): the tables' titles, the column
//! headings of each surface, the room key headings, the words of no finish and of an open
//! ceiling, the paint words. No job's marks or names are here.

use std::collections::{BTreeMap, BTreeSet};

use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_mepfix::wordrules;
use cadaddy_walk3d::BuildingSpec;

use super::gridtable::{self, GridTable};

/// Finish tables read from one sheet, at most (hostile files).
const MAX_TABLES: usize = 16;
/// Rows kept from one table, codes kept from a set, at most.
const MAX_ROWS: usize = 2_000;
/// A title naming a finish table has at most this many words (a note that mentions the finish
/// schedule is no title).
const MAX_TITLE_WORDS: usize = 6;
/// Room tags looked at on one sheet, at most.
const MAX_TAGS: usize = 5_000;
/// A finish mark stacked under a room's tag starts within this many of its letter heights of the
/// line over it, and its middle within this many letter heights of the tag's middle.
const STACK_GAP_H: f64 = 4.0;
const STACK_ALIGN_H: f64 = 1.6;
/// A capital's width in its height (a PDF's text height is its letters', not its line's).
const LETTER_WIDTH: f64 = 0.72;
/// Marks stacked under one room's tag, at most.
const MAX_STACK: usize = 6;
/// A mark is at most this many characters (`FRP-1`, `SC-01`, `QT-B`).
const MAX_MARK_CHARS: usize = 8;

/// Which surface a finish is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Surface {
    Floor,
    Base,
    Wall,
    Ceiling,
}

impl Surface {
    fn of_value(v: &str) -> Option<Surface> {
        match v {
            "floor" => Some(Surface::Floor),
            "base" => Some(Surface::Base),
            "wall" => Some(Surface::Wall),
            "ceiling" => Some(Surface::Ceiling),
            _ => None,
        }
    }
}

/// The surface a heading (or a legend's section word, its finish type) names, by the rule data's
/// words for each (`FLOOR`, `FLR`; `BASE`; `WALL`, `WALLS`, a wall's compass side; `CEILING`,
/// `CLG`): a whole word of it, the first surface whose word it has. None for a ceiling HEIGHT
/// heading (that column is a height, no finish).
fn surface_of(heading: &str) -> Option<Surface> {
    let u = heading.to_ascii_uppercase();
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if height_heading(&u) {
        return None;
    }
    wordrules::groups("finishes.surface_headings")
        .iter()
        .find(|(_, ws)| ws.iter().any(|w| words.iter().any(|x| x.eq_ignore_ascii_case(w))))
        .and_then(|(v, _)| Surface::of_value(v))
}

/// Whether a heading is a ceiling height's (`CLG. HT.`, `CEILING HEIGHT`).
fn height_heading(u: &str) -> bool {
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| wordrules::words("finishes.height_headings").iter().any(|h| w.eq_ignore_ascii_case(h)))
}

/// Whether a heading is a room's key (`NO.`, `ROOM NO.`, `ROOM #`, `NUMBER`).
fn room_key_heading(u: &str) -> bool {
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric() && c != '#').filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| wordrules::words("finishes.room_key_headings").iter().any(|h| w.eq_ignore_ascii_case(h)))
}

/// Whether a heading is a room's name (`ROOM NAME`, `NAME`, `ROOM`).
fn room_name_heading(u: &str) -> bool {
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| w.eq_ignore_ascii_case("NAME")) || u.trim().eq_ignore_ascii_case("ROOM")
}

/// Whether a heading is a legend's mark column (`MARK`, `TAG`, `CODE`, `KEY`, `SYMBOL`).
fn mark_heading(u: &str) -> bool {
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| wordrules::words("finishes.mark_headings").iter().any(|h| w.eq_ignore_ascii_case(h)))
}

/// Whether a heading is a legend's product column (`PRODUCT`, `MATERIAL`), and its description's
/// (`DESCRIPTION`, `FIN. DESCRIPTION`).
fn product_heading(u: &str) -> bool {
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| wordrules::words("finishes.product_headings").iter().any(|h| w.eq_ignore_ascii_case(h)))
}
fn description_heading(u: &str) -> bool {
    u.contains("DESC")
}

/// Whether a cell says the surface has no finish (`N/A`, `NONE`, `-`).
pub(crate) fn no_finish(v: &str) -> bool {
    let u = v.trim().to_ascii_uppercase();
    !u.is_empty() && wordrules::words("finishes.none_words").iter().any(|w| u == *w)
}

/// Whether a ceiling cell says the room has no ceiling (`OPEN TO STRUCTURE`, `EXPOSED`).
pub(crate) fn open_ceiling(v: &str) -> bool {
    let u = v.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    !u.is_empty() && wordrules::words("finishes.open_ceiling_words").iter().any(|w| u.contains(w))
}

/// Whether a finish is a paint (its product or description: `PAINT`, `PAINTED`, `EPOXY COATING`).
pub(crate) fn paint_finish(v: &str) -> bool {
    let u = v.to_ascii_uppercase();
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| wordrules::words("finishes.paint_words").iter().any(|p| w.eq_ignore_ascii_case(p)))
}

/// Whether a text is a finish table's title (for finding the sheets that print one).
pub(crate) fn is_table_title(v: &str) -> bool {
    finish_title(v)
}

/// Whether a text is a finish table's title: a few words, one of the rule data's titles in it.
fn finish_title(v: &str) -> bool {
    let u = v.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    u.split_whitespace().count() <= MAX_TITLE_WORDS && wordrules::words("finishes.table_titles").iter().any(|t| u.contains(t))
}

/// A finish mark: a short word of letters then digits (or a letter) joined by a dash, or letters
/// and digits run together (`SC-01`, `PT-4`, `QT-B`, `FRP-1`, `ACT1`).
pub(crate) fn mark_like(v: &str) -> bool {
    let v = v.trim();
    if v.is_empty() || v.chars().count() > MAX_MARK_CHARS || v.contains(char::is_whitespace) {
        return false;
    }
    let letters = v.chars().take_while(char::is_ascii_alphabetic).count();
    let rest: String = v.chars().skip(letters).collect();
    let rest = rest.trim_start_matches(['-', '.']);
    (1..=4).contains(&letters) && !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()) && rest.chars().count() <= 3
}

/// A finish mark a legend keys to its product.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FinishCode {
    pub code: String,
    /// Its surface: the legend's (its title, a section row, a finish type column), else none.
    pub surface: Option<Surface>,
    /// The product (`SEALED CONCRETE`), else its description's first words.
    pub product: String,
    /// The rest of its row (manufacturer, colour, notes, description).
    pub description: String,
    /// `<sheet> <table title>`.
    pub source: String,
}

/// A room's row of a room finish schedule.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct RoomRow {
    pub number: String,
    pub name: String,
    pub floor: String,
    pub base: String,
    /// The wall cells (one, or one per side), each once.
    pub walls: Vec<String>,
    pub ceiling: String,
    pub ceiling_ft: Option<f64>,
    pub source: String,
}

/// The finish marks a finish plan prints under a room's tag.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TagMarks {
    pub number: String,
    pub marks: Vec<String>,
    pub source: String,
}

/// What a set's sheets say of its rooms' finishes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Finishes {
    pub rows: Vec<RoomRow>,
    pub codes: Vec<FinishCode>,
    pub tags: Vec<TagMarks>,
}

impl Finishes {
    fn code(&self, mark: &str) -> Option<&FinishCode> {
        let m = mark.trim();
        self.codes.iter().find(|c| c.code.eq_ignore_ascii_case(m))
    }

    /// Each code's surface where its legend gives none: the column of the room finish schedule
    /// that uses it.
    fn settle_surfaces(&mut self) {
        let mut used: BTreeMap<String, Surface> = BTreeMap::new();
        for r in &self.rows {
            let cells = [(Surface::Floor, &r.floor), (Surface::Base, &r.base), (Surface::Ceiling, &r.ceiling)];
            for (s, v) in cells.into_iter().chain(r.walls.iter().map(|w| (Surface::Wall, w))) {
                for m in marks_in(v) {
                    used.entry(m.to_ascii_uppercase()).or_insert(s);
                }
            }
        }
        for c in &mut self.codes {
            if let Some(s) = used.get(&c.code.to_ascii_uppercase()) {
                c.surface = Some(*s);
            }
        }
    }

    /// A cell as the room takes it: each mark in it with its legend's product (`SC-01 SEALED
    /// CONCRETE`), else the cell as printed (`OPEN TO STRUCTURE`, `N/A`, a product written out).
    fn described(&self, cell: &str) -> String {
        let cell = cell.split_whitespace().collect::<Vec<_>>().join(" ");
        let marks = marks_in(&cell);
        if marks.is_empty() || marks.iter().all(|m| self.code(m).is_none()) {
            return cell;
        }
        marks
            .iter()
            .map(|m| match self.code(m) {
                Some(c) if !c.product.is_empty() => format!("{} {}", c.code, c.product),
                _ => m.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// A base cell as the room takes it: its height first when its legend row prints one (`6"
    /// EB-1 EPOXY BASE`), so the base is taken off at it.
    fn base_described(&self, cell: &str) -> String {
        let d = self.described(cell);
        let height = marks_in(cell).iter().filter_map(|m| self.code(m)).find_map(|c| base_height_in(&format!("{} {}", c.product, c.description)));
        match height {
            Some(h) if !d.contains('"') => format!("{} {d}", super::tradeatoms::inches_text(h)),
            _ => d,
        }
    }
}

/// A base's height in a legend row's words (`6" HIGH BASE`, `4" COVE BASE`, `5x6 COVE BASE`
/// is no height): the first inch dimension, between 2" and 12".
pub(crate) fn base_height_in(text: &str) -> Option<f64> {
    super::walltypes::inches_in(text).into_iter().find(|h| (2.0..=12.0).contains(h))
}

/// The marks in a cell (`PT-04`, `SC-01 / PT-1`), each once.
fn marks_in(cell: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in cell.split(|c: char| c.is_whitespace() || c == ',' || c == '/' || c == ';' || c == '(' || c == ')') {
        if mark_like(w) && !out.iter().any(|o| o.eq_ignore_ascii_case(w)) {
            out.push(w.trim().to_string());
        }
    }
    out
}

/// The finish tables on one sheet (`texts` and `segs` its texts and line segments, `sheet` its
/// number): each table under a finish title read by its grid (or its words), a room finish
/// schedule's rows and a legend's codes.
pub(crate) fn read_sheet(texts: &[TextItem], segs: &[(Vec2, Vec2)], sheet: &str) -> Finishes {
    let mut out = Finishes::default();
    let titles: Vec<&TextItem> = texts.iter().filter(|t| t.rotation.abs() < 0.05 && finish_title(&t.value)).take(MAX_TABLES).collect();
    for t in titles {
        let tb = gridtable::read_at(texts, segs, t, sheet).or_else(|| gridtable::read_past_legend(texts, segs, t, sheet));
        let rows = tb.as_ref().map(room_rows).unwrap_or_default();
        if !rows.is_empty() {
            out.rows.extend(rows);
            continue;
        }
        // A legend: read by where its words are printed (a grid's reading runs on into the
        // notes and the legends beside it), else by its grid.
        let mut codes = legend_by_words(texts, t, sheet);
        if codes.is_empty() {
            codes = tb.as_ref().map(legend_codes).unwrap_or_default();
        }
        for c in codes {
            if !out.codes.iter().any(|o| o.code.eq_ignore_ascii_case(&c.code)) && out.codes.len() < MAX_ROWS {
                out.codes.push(c);
            }
        }
    }
    out
}

/// A finish legend's header is this many title heights under its title, at most.
const HEADER_UNDER_H: f64 = 6.0;
/// A row's words lie within this many letter heights of its mark (a cell's lines are centred on
/// it), and never past half way to the next mark.
const ROW_REACH_H: f64 = 3.0;
/// Marks this many letter heights apart, with nothing between, end a legend.
const ROW_GAP_H: f64 = 8.0;
/// A legend's column heading has at most this many words.
const MAX_HEADING_WORDS: usize = 4;
/// A legend's words start at most this many letter heights past its last heading's end.
const LAST_HEADING_REACH_H: f64 = 1.5;
/// Headings further apart than this many letter heights are two tables'.
const PAST_LAST_HEADING_H: f64 = 30.0;

/// A legend under the title `t` read by where its words are printed: its header the line under
/// the title holding a mark heading (`MARK`, `KEY`; the one nearest the title when legends stand
/// side by side), its columns its headings (up to the next legend's mark heading on that line),
/// a row at each mark in the mark column with the words round it (a cell's lines centred on its
/// mark) in the columns their middles are under; a line of one word or two by the mark column is a
/// section (`FLOOR`, `CEILING`: the surface of the rows under it), the header printed again is no
/// row. The legend ends at the next title under it or a long gap.
fn legend_by_words(texts: &[TextItem], t: &TextItem, sheet: &str) -> Vec<FinishCode> {
    let h = t.height.max(1e-9);
    let level = |x: &&TextItem| x.rotation.abs() < 0.05 && x.height.is_finite() && x.height > 0.0;
    let centre = |x: &TextItem| x.at.x + 0.5 * width(x);
    let t_mid = centre(t);
    let heading =
        |x: &TextItem| x.value.split_whitespace().count() <= 2 && mark_heading(&x.value.to_ascii_uppercase()) && marks_in(&x.value).is_empty();
    let Some(head) = texts
        .iter()
        .filter(level)
        .filter(|x| x.at.y < t.at.y - 0.2 * h && x.at.y > t.at.y - HEADER_UNDER_H * h && (centre(x) - t_mid).abs() < 20.0 * h && heading(x))
        .max_by(|a, b| a.at.y.total_cmp(&b.at.y).then_with(|| (centre(b) - t_mid).abs().total_cmp(&(centre(a) - t_mid).abs())))
    else {
        return Vec::new();
    };
    let hh = head.height.max(1e-9);
    // The header line: its headings from the mark's on, up to another legend's mark heading.
    // (a heading is a word or a few, lettered as the mark's: a note's line beside it is none)
    let mut line: Vec<&TextItem> = texts
        .iter()
        .filter(level)
        .filter(|x| (x.at.y - head.at.y).abs() < 0.6 * hh && x.at.x >= head.at.x - 0.5 * hh)
        .filter(|x| x.value.split_whitespace().count() <= MAX_HEADING_WORDS && (x.height - hh).abs() < 0.25 * hh)
        .collect();
    line.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let mut cols: Vec<(&TextItem, f64)> = Vec::new();
    let mut right = f64::INFINITY;
    for x in line {
        if !std::ptr::eq(x, head) && heading(x) && x.at.x > head.at.x {
            right = x.at.x - hh;
            break;
        }
        if let Some((last, _)) = cols.last()
            && x.at.x > last.at.x + width(last) + PAST_LAST_HEADING_H * hh
        {
            break;
        }
        cols.push((x, centre(x)));
    }
    let Some(&(last, _)) = cols.last() else { return Vec::new() };
    // A column's words start under its heading (left of its end, a heading centred over them):
    // a note block beside the legend starts further on.
    let right = right.min(last.at.x + width(last) + LAST_HEADING_REACH_H * hh);
    let left = head.at.x - 1.5 * hh;
    // A cell's column: the first whose heading ends past where the cell starts (a column's
    // words start under its heading or left of it, a heading centred over them).
    let ends: Vec<f64> = cols.iter().map(|(x, _)| x.at.x + width(x)).collect();
    let col_of = |x: &TextItem| ends.iter().position(|e| *e + 0.3 * hh >= x.at.x).unwrap_or(ends.len().saturating_sub(1));
    let headings: Vec<String> = cols.iter().map(|(x, _)| x.value.to_ascii_uppercase()).collect();
    let mark_col = 0usize;
    let mark_mid = cols.first().map_or(head.at.x, |c| c.1);
    let product = headings.iter().position(|v| product_heading(v));
    let desc = headings.iter().enumerate().position(|(c, v)| Some(c) != product && description_heading(v));
    if product.is_none() && desc.is_none() {
        return Vec::new();
    }
    // The words under the header in the legend's columns, down to the next title.
    let under: Vec<&TextItem> = texts
        .iter()
        .filter(level)
        .filter(|x| x.at.y < head.at.y - 0.4 * hh && x.at.x >= left - 2.0 * hh && x.at.x < right && x.at.y > head.at.y - 400.0 * hh)
        .collect();
    let floor = under
        .iter()
        .filter(|x| {
            let words = x.value.split_whitespace().count();
            words <= MAX_TITLE_WORDS && (finish_title(&x.value) || (x.height >= 1.2 * hh && another_title(&x.value)))
        })
        .map(|x| x.at.y)
        .max_by(f64::total_cmp)
        .unwrap_or(f64::NEG_INFINITY);
    let under: Vec<&TextItem> = under.into_iter().filter(|x| x.at.y > floor + 0.2 * hh).collect();
    // Sections and repeated headings: a line's lone short word at the mark column.
    let alone = |x: &TextItem| !under.iter().any(|o| !std::ptr::eq(*o, x) && (o.at.y - x.at.y).abs() < 0.5 * hh);
    let mut breaks: Vec<(f64, Option<Option<Surface>>)> = Vec::new();
    for x in &under {
        if heading(x) && col_of(x) == mark_col {
            breaks.push((x.at.y, None));
        } else if x.value.split_whitespace().count() <= 2 && marks_in(&x.value).is_empty() && x.at.x < mark_mid && alone(x) {
            breaks.push((x.at.y, Some(surface_of(&x.value))));
        }
    }
    let mut marks: Vec<&TextItem> = under.iter().copied().filter(|x| col_of(x) == mark_col && x.at.x >= left && mark_like(&x.value)).collect();
    marks.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
    // A long gap with nothing between ends the legend: a row whose cell runs on over many lines
    // (a tile's grout, bond coat and sealant under it, Q6712) is no gap.
    let mut ys: Vec<f64> = under.iter().map(|x| x.at.y).filter(|y| y.is_finite()).collect();
    ys.sort_by(f64::total_cmp);
    let empty_band = |hi: f64, lo: f64| {
        let mut last = lo;
        for y in ys.iter().copied().filter(|y| *y > lo && *y < hi).chain([hi]) {
            if y - last > ROW_GAP_H * hh {
                return true;
            }
            last = y;
        }
        false
    };
    let mut kept: Vec<&TextItem> = Vec::new();
    for m in marks {
        if let Some(p) = kept.last()
            && p.at.y - m.at.y > ROW_GAP_H * hh
            && !breaks.iter().any(|(y, _)| *y < p.at.y && *y > m.at.y)
            && empty_band(p.at.y, m.at.y)
        {
            break;
        }
        kept.push(m);
    }
    let title_surfaces: BTreeSet<Surface> = t.value.split_whitespace().filter_map(surface_of).collect();
    let titled = (title_surfaces.len() == 1).then(|| title_surfaces.iter().next().copied()).flatten();
    let source = format!("{sheet} {}", t.value.trim());
    let mut out = Vec::new();
    for (i, m) in kept.iter().enumerate() {
        let prev = if i > 0 { kept.get(i - 1) } else { None };
        let up_to = prev.map_or(m.at.y + ROW_REACH_H * hh, |p| (p.at.y + m.at.y) / 2.0);
        let down_to = kept.get(i + 1).map_or(m.at.y - ROW_REACH_H * hh, |n| (n.at.y + m.at.y) / 2.0);
        // Not past a section or the header printed again.
        let top = breaks.iter().map(|(y, _)| *y).filter(|y| *y > m.at.y + 0.3 * hh).fold(up_to.min(m.at.y + ROW_REACH_H * hh), f64::min);
        let bottom = breaks.iter().map(|(y, _)| *y).filter(|y| *y < m.at.y - 0.3 * hh).fold(down_to.max(m.at.y - ROW_REACH_H * hh), f64::max);
        let section = breaks.iter().filter(|(y, _)| *y > m.at.y).min_by(|a, b| a.0.total_cmp(&b.0)).and_then(|(_, s)| *s).flatten();
        let mut cells: Vec<Vec<&TextItem>> = vec![Vec::new(); cols.len()];
        for x in &under {
            if std::ptr::eq(*x, *m) || x.at.y >= top || x.at.y <= bottom || breaks.iter().any(|(y, _)| (*y - x.at.y).abs() < 1e-9) {
                continue;
            }
            if let Some(c) = cells.get_mut(col_of(x)) {
                c.push(x);
            }
        }
        let text_of = |c: Option<usize>| {
            let mut v: Vec<&TextItem> = c.and_then(|c| cells.get(c)).cloned().unwrap_or_default();
            v.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
            v.iter().map(|x| x.value.trim()).collect::<Vec<_>>().join(" ")
        };
        let p = text_of(product);
        let d = text_of(desc);
        let typed = (0..cols.len())
            .filter(|c| *c != mark_col && Some(*c) != product && Some(*c) != desc)
            .find_map(|c| cells.get(c).filter(|v| v.len() == 1).and_then(|v| v.first()).and_then(|x| surface_of(&x.value)));
        let others: Vec<String> =
            (0..cols.len()).filter(|c| *c != mark_col && Some(*c) != product).map(|c| text_of(Some(c))).filter(|v| !v.is_empty()).collect();
        let product_text = if p.is_empty() { d.split(',').next().unwrap_or("").trim().to_string() } else { p };
        out.push(FinishCode {
            code: m.value.trim().to_string(),
            surface: titled.or(section).or(typed),
            product: product_text.split_whitespace().collect::<Vec<_>>().join(" "),
            description: others.join("; "),
            source: source.clone(),
        });
        if out.len() >= MAX_ROWS {
            break;
        }
    }
    out
}

/// Whether a text is another table's or note block's title (`... SCHEDULE`, `... LEGEND`,
/// `... NOTES`).
fn another_title(v: &str) -> bool {
    let u = v.to_ascii_uppercase();
    ["SCHEDULE", "LEGEND", "NOTES", "KEYNOTES"].iter().any(|w| u.split_whitespace().any(|x| x == *w))
}

/// A room finish schedule's rows: a table with a room key column and two surfaces' columns or
/// more. None for any other table.
fn room_rows(tb: &GridTable) -> Vec<RoomRow> {
    let up: Vec<String> = tb.headers.iter().map(|h| h.to_ascii_uppercase()).collect();
    let key = up.iter().position(|h| room_key_heading(h));
    let name = up.iter().enumerate().position(|(c, h)| Some(c) != key && room_name_heading(h));
    let surf: Vec<Option<Surface>> = up.iter().map(|h| surface_of(h)).collect();
    let height = up.iter().position(|h| height_heading(h));
    let kinds: BTreeSet<Surface> = surf.iter().flatten().copied().collect();
    let Some(key) = key.or(name) else { return Vec::new() };
    if kinds.len() < 2 {
        return Vec::new();
    }
    let source = format!("{} {}", tb.sheet, tb.title.trim());
    let mut out = Vec::new();
    for row in tb.rows.iter().take(MAX_ROWS) {
        let number = tb.cell(row, Some(key)).to_string();
        let name = name.map_or(String::new(), |c| tb.cell(row, Some(c)).to_string());
        if number.is_empty() || surface_of(&number).is_some() {
            continue;
        }
        let first = |s: Surface| surf.iter().position(|x| *x == Some(s)).map_or(String::new(), |c| tb.cell(row, Some(c)).to_string());
        let mut walls: Vec<String> = Vec::new();
        for (c, s) in surf.iter().enumerate() {
            let v = tb.cell(row, Some(c));
            if *s == Some(Surface::Wall) && !v.is_empty() && !walls.iter().any(|w| w.eq_ignore_ascii_case(v)) {
                walls.push(v.to_string());
            }
        }
        let ceiling_ft = height.and_then(|c| cadaddy_mepfix::heights::parse_feet_inches(tb.cell(row, Some(c)))).filter(|f| (6.0..=40.0).contains(f));
        let r = RoomRow {
            number,
            name,
            floor: first(Surface::Floor),
            base: first(Surface::Base),
            walls,
            ceiling: first(Surface::Ceiling),
            ceiling_ft,
            source: source.clone(),
        };
        if [&r.floor, &r.base, &r.ceiling].iter().any(|v| !v.is_empty()) || !r.walls.is_empty() {
            out.push(r);
        }
    }
    out
}

/// A legend's codes: a table with a mark column and a product or description column. The surface
/// of each: the one its title names (`FLOOR FINISH SCHEDULE`), else the section row over it (a
/// row of one cell, `FLOOR`), else its row's finish type cell.
fn legend_codes(tb: &GridTable) -> Vec<FinishCode> {
    let (headers, rows) = legend_grid(tb);
    let up: Vec<String> = headers.iter().map(|h| h.to_ascii_uppercase()).collect();
    let Some(mark) = up.iter().position(|h| mark_heading(h)) else { return Vec::new() };
    let product = up.iter().position(|h| product_heading(h));
    let desc = up.iter().enumerate().position(|(c, h)| Some(c) != product && description_heading(h));
    if product.is_none() && desc.is_none() {
        return Vec::new();
    }
    let title_surfaces: BTreeSet<Surface> = tb.title.split_whitespace().filter_map(surface_of).collect();
    let titled = (title_surfaces.len() == 1).then(|| title_surfaces.iter().next().copied()).flatten();
    let source = format!("{} {}", tb.sheet, tb.title.trim());
    let mut section: Option<Surface> = None;
    let mut out = Vec::new();
    for row in rows.iter().take(MAX_ROWS) {
        let filled: Vec<&str> = row.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).collect();
        // A section row: one cell of a word or two and no mark, naming the surface of the rows
        // under it (`FLOOR`), or none (`MISC.`).
        if let [one] = filled.as_slice()
            && one.split_whitespace().count() <= 2
            && marks_in(one).is_empty()
        {
            section = surface_of(one);
            continue;
        }
        // The mark: its cell's mark, else a mark in a cell of its row (a mark printed under
        // its product in a cell of its own line).
        let cell = tb.cell(row, Some(mark));
        let Some(code) = marks_in(cell).into_iter().next().or_else(|| row.iter().flat_map(|c| marks_in(c)).next()) else { continue };
        let typed = row
            .iter()
            .enumerate()
            .filter(|(c, _)| *c != mark && Some(*c) != product && Some(*c) != desc)
            .find_map(|(_, v)| (v.split_whitespace().count() <= 2).then(|| surface_of(v)).flatten());
        let p = product.map_or("", |c| tb.cell(row, Some(c)));
        let d = desc.map_or("", |c| tb.cell(row, Some(c)));
        let product_text = if p.is_empty() { d.split(',').next().unwrap_or("").trim().to_string() } else { p.to_string() };
        let others: Vec<&str> = row
            .iter()
            .enumerate()
            .filter(|(c, v)| *c != mark && Some(*c) != product && !v.trim().is_empty() && !v.trim().eq_ignore_ascii_case(&code))
            .map(|(_, v)| v.trim())
            .collect();
        out.push(FinishCode {
            code: code.clone(),
            surface: titled.or(section).or(typed),
            product: product_text.split_whitespace().collect::<Vec<_>>().join(" "),
            description: others.join("; "),
            source: source.clone(),
        });
    }
    out
}

/// A legend's headings and rows, its header row printed again over each section of it (`MARK`
/// `PRODUCT` over the floor rows, again over the ceiling rows): the headings that row's, and a
/// first header line the table's reading joined to its first row (`MARK SC-01`) split back into
/// its headings and that row.
fn legend_grid(tb: &GridTable) -> (Vec<String>, Vec<Vec<String>>) {
    let is_header = |r: &[String]| {
        r.iter().any(|c| mark_heading(&c.to_ascii_uppercase()) && c.split_whitespace().count() <= 2)
            && r.iter().any(|c| {
                let u = c.to_ascii_uppercase();
                product_heading(&u) || description_heading(&u)
            })
            && r.iter().all(|c| marks_in(c).is_empty())
    };
    let Some(again) = tb.rows.iter().find(|r| is_header(r)) else { return (tb.headers.clone(), tb.rows.clone()) };
    let mut first: Vec<String> = Vec::new();
    let mut joined = false;
    for (c, h) in tb.headers.iter().enumerate() {
        let k = again.get(c).map_or("", |v| v.trim());
        let rest = if !k.is_empty() && h.trim().len() > k.len() && h.trim().to_ascii_uppercase().starts_with(&k.to_ascii_uppercase()) {
            joined = true;
            h.trim().get(k.len()..).unwrap_or("").trim().to_string()
        } else if k.is_empty() {
            h.trim().to_string()
        } else {
            String::new()
        };
        first.push(rest);
    }
    let mut rows = Vec::with_capacity(tb.rows.len() + 1);
    if joined {
        rows.push(first);
    }
    rows.extend(tb.rows.iter().cloned());
    (again.clone(), rows)
}

/// The finish marks a finish plan prints stacked under each room's tag (`texts` the sheet's
/// texts, `numbers` the rooms' numbers upper case, `codes` the legends' marks upper case): the
/// marks in a column under the number, each line within a few letter heights of the one over it.
pub(crate) fn tag_marks(texts: &[TextItem], numbers: &BTreeSet<String>, codes: &BTreeSet<String>, sheet: &str) -> Vec<TagMarks> {
    let level = |t: &&TextItem| t.rotation.abs() < 0.05 && t.height.is_finite() && t.height > 0.0;
    let marks: Vec<&TextItem> = texts.iter().filter(level).filter(|t| codes.contains(&t.value.trim().to_ascii_uppercase())).collect();
    if marks.is_empty() {
        return Vec::new();
    }
    let mid = |t: &TextItem| t.at.x + 0.5 * width(t);
    let mut out = Vec::new();
    for n in texts.iter().filter(level).filter(|t| numbers.contains(&t.value.trim().to_ascii_uppercase())).take(MAX_TAGS) {
        let mut stack: Vec<String> = Vec::new();
        let mut over = n;
        loop {
            let h = over.height;
            let next = marks
                .iter()
                .filter(|m| m.at.y < over.at.y - 0.3 * h && m.at.y > over.at.y - STACK_GAP_H * h && (mid(m) - mid(n)).abs() < STACK_ALIGN_H * h)
                .max_by(|a, b| a.at.y.total_cmp(&b.at.y));
            let Some(m) = next else { break };
            let v = m.value.trim().to_string();
            if !stack.iter().any(|s| s.eq_ignore_ascii_case(&v)) {
                stack.push(v);
            }
            over = m;
            if stack.len() >= MAX_STACK {
                break;
            }
        }
        if !stack.is_empty() {
            out.push(TagMarks { number: n.value.trim().to_string(), marks: stack, source: format!("{sheet} finish plan room tag") });
        }
    }
    out
}

/// A text's printed width: a sheet's sans capitals are about this share of their height wide,
/// a letter.
fn width(t: &TextItem) -> f64 {
    LETTER_WIDTH * t.height * t.value.trim().chars().count() as f64
}

/// What applying a set's finishes to its spec rooms did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Applied {
    /// Rooms given finishes by a schedule row, by a finish plan's tag.
    pub by_row: usize,
    pub by_tag: usize,
    /// Rows no spec room has (their numbers): kept in the spec's `room_finishes`.
    pub unmatched: Vec<String>,
    /// Rooms whose ceiling is open to the structure.
    pub open_ceilings: usize,
}

/// Each text once, in order.
fn dedup(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// The rooms' key: a number or a name, trimmed, upper case, inner spaces one.
fn key(v: &str) -> String {
    v.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

/// Each spec room's finishes from its schedule row (by number, else by name), else from the marks
/// its finish plan's tag prints (each mark's surface its legend's): its floor, wall and ceiling
/// finish into `materials`, its base into `base`, its ceiling height where the row prints one and
/// nothing else gives it. A room's finish someone gave already stays.
pub(crate) fn apply(sp: &mut BuildingSpec, mut f: Finishes) -> Applied {
    f.settle_surfaces();
    let mut out = Applied::default();
    let mut matched: BTreeSet<usize> = BTreeSet::new();
    let mut unmatched: Vec<cadaddy_walk3d::SpecRoom> = Vec::new();
    for row in &f.rows {
        let by_number = !row.number.trim().is_empty() && sp.rooms.iter().any(|r| r.number.as_deref().is_some_and(|n| key(n) == key(&row.number)));
        let hits: Vec<usize> = sp
            .rooms
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if by_number {
                    r.number.as_deref().is_some_and(|n| key(n) == key(&row.number))
                } else {
                    !row.name.trim().is_empty() && key(&r.name) == key(&row.name) || key(&r.name) == key(&row.number)
                }
            })
            .map(|(j, _)| j)
            .collect();
        if hits.is_empty() {
            if out.unmatched.len() < 50 {
                out.unmatched.push(if row.number.is_empty() { row.name.clone() } else { row.number.clone() });
            }
            // Kept for a room the build traces from the plan's labels alone.
            if unmatched.len() < MAX_ROWS {
                let walls: Vec<String> = row.walls.iter().map(|w| f.described(w)).collect();
                let mut kept = cadaddy_walk3d::SpecRoom {
                    name: row.name.clone(),
                    number: Some(row.number.clone()).filter(|n| !n.trim().is_empty()),
                    base: Some(f.base_described(&row.base)).filter(|b| !b.trim().is_empty()),
                    ceiling_ft: row.ceiling_ft,
                    finishes_source: Some(row.source.clone()),
                    ..Default::default()
                };
                kept.materials.floor = Some(f.described(&row.floor)).filter(|v| !v.trim().is_empty());
                kept.materials.wall = Some(dedup(walls).join("; ")).filter(|v| !v.trim().is_empty());
                kept.materials.ceiling = Some(f.described(&row.ceiling)).filter(|v| !v.trim().is_empty());
                if kept.materials.ceiling.as_deref().is_some_and(open_ceiling) {
                    out.open_ceilings += 1;
                }
                unmatched.push(kept);
            }
            continue;
        }
        for j in hits {
            let Some(r) = sp.rooms.get_mut(j) else { continue };
            let set = |slot: &mut Option<String>, v: String| {
                if slot.as_deref().is_none_or(|s| s.trim().is_empty()) && !v.trim().is_empty() {
                    *slot = Some(v);
                }
            };
            set(&mut r.materials.floor, f.described(&row.floor));
            set(&mut r.base, f.base_described(&row.base));
            let walls: Vec<String> = row.walls.iter().map(|w| f.described(w)).collect::<Vec<_>>();
            set(&mut r.materials.wall, dedup(walls).join("; "));
            set(&mut r.materials.ceiling, f.described(&row.ceiling));
            if r.ceiling_ft.is_none()
                && let Some(ft) = row.ceiling_ft
            {
                r.ceiling_ft = Some(ft);
                r.ceiling_source = Some(format!("{} (room {})", row.source, row.number));
            }
            if r.materials.ceiling.as_deref().is_some_and(open_ceiling) {
                out.open_ceilings += 1;
            }
            if r.finishes_source.is_none() {
                r.finishes_source = Some(row.source.clone());
            }
            if matched.insert(j) {
                out.by_row += 1;
            }
        }
    }
    if !f.rows.is_empty() {
        sp.room_finishes = unmatched;
    }
    // A finish plan's tags, for the rooms no row gave finishes.
    for t in &f.tags {
        for (j, r) in sp.rooms.iter_mut().enumerate() {
            if matched.contains(&j) || r.number.as_deref().is_none_or(|n| key(n) != key(&t.number)) {
                continue;
            }
            let mut any = false;
            for m in &t.marks {
                let Some(c) = f.code(m) else { continue };
                let v = if c.product.is_empty() { c.code.clone() } else { format!("{} {}", c.code, c.product) };
                let slot = match c.surface {
                    Some(Surface::Floor) => &mut r.materials.floor,
                    Some(Surface::Wall) => &mut r.materials.wall,
                    Some(Surface::Ceiling) => &mut r.materials.ceiling,
                    Some(Surface::Base) => {
                        if r.base.is_none() {
                            r.base = Some(f.base_described(m));
                            any = true;
                        }
                        continue;
                    }
                    None => continue,
                };
                if slot.is_none() {
                    *slot = Some(v);
                    any = true;
                }
            }
            if any {
                if r.finishes_source.is_none() {
                    r.finishes_source = Some(t.source.clone());
                }
                if matched.insert(j) {
                    out.by_tag += 1;
                }
            }
        }
    }
    out
}

/// The spec room of a room element on `level` named `name` numbered `number`: by its number when
/// it has one, else by its name.
/// Else the room finish schedule's row of that number or name no spec room is
/// (`room_finishes`).
pub(crate) fn spec_room<'a>(sp: &'a BuildingSpec, level: &str, name: &str, number: &str) -> Option<&'a cadaddy_walk3d::SpecRoom> {
    let on_level = |r: &&cadaddy_walk3d::SpecRoom| r.level.as_deref().is_none_or(|l| l.trim().eq_ignore_ascii_case(level.trim()));
    let find = |list: &'a [cadaddy_walk3d::SpecRoom]| {
        if number.trim().is_empty() {
            list.iter().filter(on_level).find(|r| r.number.as_deref().is_none_or(|n| n.trim().is_empty()) && key(&r.name) == key(name))
        } else {
            list.iter().filter(on_level).find(|r| r.number.as_deref().is_some_and(|n| key(n) == key(number)))
        }
    };
    find(&sp.rooms).or_else(|| find(&sp.room_finishes))
}

/// Whether a scheduled finish (read off the set: `finishes_source`) is no paint: a surface
/// finished with something else (FRP, tile, `N/A`, open to the structure) gets no paint.
fn scheduled_unpainted(r: &cadaddy_walk3d::SpecRoom, finish: Option<&str>) -> bool {
    r.finishes_source.is_some() && finish.map(str::trim).is_some_and(|f| !f.is_empty() && !paint_finish(f))
}

/// Whether a room element's walls get no paint: its spec room's scheduled wall finish is none.
pub(crate) fn bare_walls(sp: &BuildingSpec, level: &str, name: &str, number: &str) -> bool {
    spec_room(sp, level, name, number).is_some_and(|r| scheduled_unpainted(r, r.materials.wall.as_deref()))
}

/// Whether a spec room's ceiling gets no paint: its scheduled ceiling finish is none.
pub(crate) fn bare_ceiling(r: &cadaddy_walk3d::SpecRoom) -> bool {
    scheduled_unpainted(r, r.materials.ceiling.as_deref())
}

/// Whether a spec room has no ceiling: its ceiling finish says it is open to the structure.
pub(crate) fn no_ceiling(r: &cadaddy_walk3d::SpecRoom) -> bool {
    r.materials.ceiling.as_deref().is_some_and(open_ceiling)
}

/// The build tags a room element takes of its spec room's scheduled finishes (`finish:` its
/// floor's, `wall_finish:`, `ceiling_finish:`), those of them `has` says it lacks: what
/// `bim.props` and the room finish schedule list as its finishes.
pub(crate) fn element_tags(r: &cadaddy_walk3d::SpecRoom, has: &dyn Fn(&str) -> bool) -> Vec<String> {
    if r.finishes_source.is_none() {
        return Vec::new();
    }
    let clip = |v: &str| v.trim().chars().take(240).collect::<String>();
    [("finish:", r.materials.floor.as_deref()), ("wall_finish:", r.materials.wall.as_deref()), ("ceiling_finish:", r.materials.ceiling.as_deref())]
        .into_iter()
        .filter_map(|(k, v)| v.map(str::trim).filter(|v| !v.is_empty() && !has(k)).map(|v| format!("{k}{}", clip(v))))
        .collect()
}

/// The legends' marks of a set (upper case), for finding them under the rooms' tags.
pub(crate) fn code_set(f: &Finishes) -> BTreeSet<String> {
    f.codes.iter().map(|c| c.code.trim().to_ascii_uppercase()).filter(|c| !c.is_empty()).collect()
}

#[cfg(test)]
#[path = "finishsched_tests.rs"]
mod tests;
