//! Sheet facts read from a plotted sheet's own text: which sheet it is (the title block's sheet
//! number, title and discipline), the views drawn on it (each view title's number, title and
//! scale, and the region of the sheet the view occupies) and a tag census of a region (how many
//! of each device/fixture type tag and circuit label it holds).
//!
//! What it does comes from reading a real plotted construction set:
//! - A PDF named for one discipline can hold others: an "electrical" set carried architectural
//!   enlarged plans, low-voltage and mechanical sheets. The sheet says what it is in its title
//!   block ("DRAWING TITLE:" over the title lines, the sheet number in the largest lettering
//!   below), so the discipline comes from the sheet number, never from the file name.
//! - A sheet holds several views (an enlarged plan, unit plans, details), each labelled at its
//!   bottom left: a number bubble, the view title and a "SCALE:" line under it. The view's
//!   drawing is the block of linework the title sits in or just below. Blocks are found as
//!   connected areas of an occupancy grid over the sheet (borders and title-block rules, which
//!   span the sheet, are left out).
//! - Devices on electrical plans carry a type tag (`A`, `E`, `OS`, `XA`) and a circuit label
//!   (`A-1,f`, `B-14`) as real text, so counting the type tags in a view counts its devices by
//!   type; circuit labels without a type tag beside them are mostly receptacles (they also catch
//!   disconnects and equipment feeds, so that number is a cross-check, not a count).
//!
//! Sheets whose lettering was plotted as strokes (SHX) have no text to read here.

use cadaddy_doc::{Drawing, EntityKind, entity_bounds};
use cadaddy_geom::Vec2;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

/// Text objects read per sheet (a guard against hostile files).
const MAX_TEXTS: usize = 200_000;
/// Objects measured for the view regions.
const MAX_OBJECTS: usize = 400_000;
/// Occupancy grid cells across the sheet's width (about 0.2 in on a 42 in sheet).
const GRID_CELLS: f64 = 210.0;
/// Most grid cells in all (caps a hostile aspect ratio).
const MAX_GRID: usize = 200_000;
/// Objects wider or taller than this share of the sheet are borders and title-block rules.
const SPAN_LIMIT: f64 = 0.35;
/// Smallest block of linework (in grid cells) that can be a view.
const MIN_REGION_CELLS: usize = 20;

/// One line of text on the sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct TextItem {
    pub value: String,
    pub at: Vec2,
    pub height: f64,
    /// Rotation in radians (view titles and title blocks read horizontally).
    pub rotation: f64,
}

/// The sheet as its title block names it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SheetIdent {
    /// `E-6`, `A122`, `M-2`.
    pub number: String,
    /// The title lines joined (`ELECTRICAL ENLARGED PLANS`); empty when only the number was found.
    pub title: String,
    /// The sheet number's letters (`E`, `A`, `FP`).
    pub discipline: String,
    /// `title_block` (under a "DRAWING TITLE" label) or `largest_number` (the largest
    /// sheet-number lettering on the sheet).
    pub source: String,
    /// The title was read by the looser rules of a title block lettered in strokes
    /// ([`identify_sheet_in`]).
    #[serde(skip)]
    pub loose: bool,
}

/// A view drawn on the sheet, from its title.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ViewTitle {
    /// The number in the view's bubble (`1`), when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    pub title: String,
    /// The scale as printed (`1/4" = 1'-0"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_text: Option<String>,
    pub not_to_scale: bool,
    /// Where the title is.
    pub at: [f64; 2],
    /// The block of linework the view occupies `[x0, y0, x1, y1]`, when one was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<[f64; 4]>,
}

/// Device/fixture type tags and circuit labels in a region.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TagCensus {
    /// Count of each short type tag (`A`: 37, `OS`: 9).
    pub by_type: BTreeMap<String, usize>,
    /// Circuit labels (`A-1,f`, `B-14`, `C-23,25`).
    pub circuit_labels: usize,
    /// Circuit labels by panel letter.
    pub by_panel: BTreeMap<String, usize>,
    /// Circuit labels with no type tag beside them: mostly receptacles, plus disconnects and
    /// equipment feeds. An upper-bound cross-check, not a count.
    pub untyped_circuit_labels: usize,
}

/// Everything read from one sheet.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SheetFacts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<SheetIdent>,
    pub views: Vec<ViewTitle>,
}

/// The model-space text of a drawing, one item per line of text.
pub fn texts(d: &Drawing) -> Vec<TextItem> {
    texts_where(d, &|_| true)
}

/// [`texts`] of the objects `keep` takes.
fn texts_where(d: &Drawing, keep: &dyn Fn(&cadaddy_doc::Entity) -> bool) -> Vec<TextItem> {
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| keep(e)) {
        if out.len() >= MAX_TEXTS {
            break;
        }
        let (value, at, height, rotation) = match &e.kind {
            EntityKind::Text(t) => (t.value.clone(), t.insert.xy(), t.height, t.rotation),
            EntityKind::MText(t) => (t.contents.clone(), t.insert.xy(), t.height, t.rotation),
            _ => continue,
        };
        let value = value.trim().to_string();
        if value.is_empty() || !at.is_finite() || !height.is_finite() || height <= 0.0 {
            continue;
        }
        out.push(TextItem { value, at, height, rotation: if rotation.is_finite() { rotation } else { 0.0 } });
    }
    out
}

/// [`texts_with_tags`] without the OCR's readings the PDF import kept for review (a lone letter
/// misread off a hatch or a corner, a person's to check): the lettering a reader may take for a
/// mark, a tag or a label (Q6881). (A scale or dimension reader keeps them: an unsure figure
/// there is still a figure.)
pub fn mark_texts(d: &Drawing) -> Vec<TextItem> {
    texts_with_tags_where(d, &|e| !e.common.layer.eq_ignore_ascii_case(cadaddy_io::pdf_read::OCR_REVIEW_LAYER))
}

/// [`texts`] and the visible attribute lettering of the drawing's block references (a PDF
/// import keeps a symbol's tag, such as a one-line's feeder tag, as its attribute): what a table
/// or diagram reader sees printed on the sheet.
pub fn texts_with_tags(d: &Drawing) -> Vec<TextItem> {
    texts_with_tags_where(d, &|_| true)
}

/// [`texts_with_tags`] of the objects `keep` takes.
fn texts_with_tags_where(d: &Drawing, keep: &dyn Fn(&cadaddy_doc::Entity) -> bool) -> Vec<TextItem> {
    let mut out = texts_where(d, keep);
    for e in d.model.iter().filter(|e| keep(e)) {
        if out.len() >= MAX_TEXTS {
            break;
        }
        let EntityKind::Insert(ins) = &e.kind else { continue };
        for a in ins.attribs.iter().filter(|a| !a.invisible) {
            let t = &a.text;
            let value = t.value.trim().to_string();
            let at = t.insert.xy();
            if value.is_empty() || !at.is_finite() || !t.height.is_finite() || t.height <= 0.0 || out.len() >= MAX_TEXTS {
                continue;
            }
            out.push(TextItem { value, at, height: t.height, rotation: if t.rotation.is_finite() { t.rotation } else { 0.0 } });
        }
    }
    out
}

fn horizontal(t: &TextItem) -> bool {
    t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0
}

/// A text's lettering as a sheet number would be written: without the marks lettering read off
/// the page can carry at either end (a box's edge read as `)` or `#`, a speck as `.`). A
/// number starts with a letter and ends with a letter or digit.
pub fn number_text(v: &str) -> &str {
    v.trim().trim_matches(|c: char| !c.is_ascii_alphanumeric())
}

/// A sheet number: one to three letters, maybe a dash, then digits with maybe a dotted part
/// (`E-6`, `A122`, `FP-1.1`, `M2.01`).
pub fn is_sheet_number(t: &str) -> bool {
    let t = t.trim();
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    let rest = t.get(letters..).unwrap_or("").trim_start_matches('-');
    (1..=3).contains(&letters)
        && !rest.is_empty()
        && rest.len() <= 6
        && rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// The discipline letters of a sheet number (`E-6` → `E`, `FP101` → `FP`).
pub fn discipline_of(number: &str) -> String {
    let letters = designator_letters(number);
    // A trade's two-letter sub-discipline (`EP` power, `EL` lighting, `AS` architectural shell,
    // `MH` HVAC, `PL` plumbing) is that trade's sheet: the readers ask for `E`, `A`, `M`, `P`.
    if crate::wordrules::words("sheets.subdiscipline_codes").contains(&letters.as_str()) {
        return letters.chars().take(1).collect();
    }
    letters
}

/// A sheet number's leading capitals as printed (`EP` of `EP101`).
pub fn designator_letters(number: &str) -> String {
    number.trim().chars().take_while(char::is_ascii_uppercase).collect()
}

/// Whether a sheet title names the combined trades (`sheets.combined_mep_title_words`: `MEP ROOF
/// PLAN`, `MECHANICAL & PLUMBING PLAN`), each designation matched as whole words (`MEP`, not a
/// word's start).
pub fn title_names_combined_trades(title: &str) -> bool {
    let words: Vec<String> = title
        .to_ascii_uppercase()
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '/' || ch == '&' || ch == '.'))
        .filter(|w| !w.is_empty())
        .take(MAX_TITLE_WORDS)
        .map(str::to_string)
        .collect();
    let spaced = format!(" {} ", words.join(" "));
    crate::wordrules::words("sheets.combined_mep_title_words").iter().any(|w| spaced.contains(&format!(" {w} ")))
}

/// Words of a sheet title looked at (a guard against hostile text).
const MAX_TITLE_WORDS: usize = 64;

/// Whether a sheet is a combined mechanical and plumbing sheet (Q6947): its number's letters
/// name both trades (`sheets.combined_mech_plumbing_codes`: `ME-4`, `MP-101`) or its title does
/// ([`title_names_combined_trades`]). Such a plan draws ductwork and piping on one sheet, so both
/// trades' readers read it.
pub fn combined_mech_plumbing(number: &str, title: &str) -> bool {
    let letters = designator_letters(number);
    (!letters.is_empty() && crate::wordrules::words("sheets.combined_mech_plumbing_codes").contains(&letters.as_str()))
        || title_names_combined_trades(title)
}

/// Whether a sheet number's letters are a discipline designator a set numbers its sheets by (rule
/// data `sheets.number_prefixes`: the national CAD standard's designators and the two-letter ones
/// sets use). Other letters (`RTU-1`, `EF-12`, `WH-1`) are an equipment or schedule tag in the
/// drawing area: such a number is suspect, and a number at the title block's sheet-number spot
/// wins over it.
pub fn designator_prefix(number: &str) -> bool {
    let letters = designator_letters(number);
    crate::wordrules::words("sheets.number_prefixes").contains(&letters.as_str())
}

/// A text on the page that reads as a sheet number, with where it sits.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberCandidate {
    pub value: String,
    /// Where it is across the page's extents (its linework and text): 0 = the left or bottom
    /// edge, 1 = the right or top edge.
    pub at: [f64; 2],
    /// Its lettering height over the page's median text height.
    pub size: f64,
}

/// Sheet-number candidates kept per page (a guard against hostile files).
const MAX_CANDIDATES: usize = 2_000;

/// Every text on the page that reads as a sheet number, where it sits across the page and how
/// large it is beside the page's other lettering: what a set-wide reading compares page to page
/// (a set prints each sheet's number at one spot of its title block).
pub fn number_candidates(d: &Drawing, texts: &[TextItem]) -> Vec<NumberCandidate> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut grow = |p: Vec2| {
        if p.is_finite() {
            lo = [lo[0].min(p.x), lo[1].min(p.y)];
            hi = [hi[0].max(p.x), hi[1].max(p.y)];
        }
    };
    for e in d.model.iter().take(MAX_OBJECTS) {
        match &e.kind {
            EntityKind::Line(l) => {
                grow(l.a.xy());
                grow(l.b.xy());
            }
            EntityKind::LwPolyline(pl) => pl.vertices.iter().take(MAX_OBJECTS).for_each(|v| grow(v.p)),
            _ => {}
        }
    }
    texts.iter().for_each(|t| grow(t.at));
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    if !(size[0] > 0.0 && size[1] > 0.0) {
        return Vec::new();
    }
    let mut heights: Vec<f64> = texts.iter().map(|t| t.height).collect();
    heights.sort_by(f64::total_cmp);
    let median = heights.get(heights.len() / 2).copied().filter(|h| *h > 0.0).unwrap_or(1.0);
    texts
        .iter()
        .filter(|t| is_sheet_number(number_text(&t.value)) || crate::sheet_reader::looks_like_sheet_number(number_text(&t.value)))
        .take(MAX_CANDIDATES)
        .map(|t| NumberCandidate {
            value: number_text(&t.value).to_string(),
            at: [(t.at.x - lo[0]) / size[0], (t.at.y - lo[1]) / size[1]],
            size: t.height / median,
        })
        .collect()
}

/// The sheet's number, title and discipline from its title block.
pub fn identify_sheet(texts: &[TextItem]) -> Option<SheetIdent> {
    identify_sheet_in(texts, &HashSet::new())
}

/// Where the page's OCR lettering stands (texts read off strokes or outlines, in
/// [`cadaddy_io::pdf_read::is_ocr_style`] styles): for [`identify_sheet_in`].
pub fn ocr_lettering(d: &Drawing) -> HashSet<(i64, i64)> {
    d.model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) if cadaddy_io::pdf_read::is_ocr_style(&t.style) => Some(spot(t.insert.xy())),
            _ => None,
        })
        .take(MAX_TEXTS)
        .collect()
}

/// A text's insertion point as a key of [`ocr_lettering`].
fn spot(p: Vec2) -> (i64, i64) {
    ((p.x * 1000.0).round() as i64, (p.y * 1000.0).round() as i64)
}

/// [`identify_sheet`]; `ocr`: where the page's OCR lettering stands ([`ocr_lettering`]). A title
/// block whose label the OCR read is lettered in strokes: where the plain rules find no title
/// under its label, the looser ones read it ([`title_lines`]) and the ident says so
/// ([`SheetIdent::loose`]), Q6905.
pub fn identify_sheet_in(texts: &[TextItem], ocr: &HashSet<(i64, i64)>) -> Option<SheetIdent> {
    let mut id = labelled_sheet(texts, ocr)?;
    // A title block that labels its title SHEET NAME (the number found as before): the lines
    // under that label are the title, where none was read; a title so read is a looser one
    // (the sheet reader's whole title stays over a part of it, Q6905).
    if id.title.is_empty()
        && let Some(l) = texts.iter().filter(|t| horizontal(t)).find(|t| t.value.to_ascii_uppercase().starts_with("SHEET NAME"))
    {
        let mut title = title_lines(texts, l, false);
        if title.is_empty() && ocr.contains(&spot(l.at)) {
            title = title_lines(texts, l, true);
        }
        if !title.is_empty() {
            id.title = title.join(" ");
            id.loose = true;
        }
    }
    Some(id)
}

/// [`identify_sheet_in`] by the title block's DRAWING TITLE / SHEET TITLE label, its number
/// label, else the largest sheet number.
fn labelled_sheet(texts: &[TextItem], ocr: &HashSet<(i64, i64)>) -> Option<SheetIdent> {
    let label = texts.iter().filter(|t| horizontal(t)).find(|t| {
        let u = t.value.to_ascii_uppercase();
        u.starts_with("DRAWING TITLE") || u.starts_with("SHEET TITLE")
    });
    if let Some(l) = label {
        let h = l.height;
        let stroked = ocr.contains(&spot(l.at));
        // The sheet number: the largest sheet-number lettering below the label, near it.
        let number = texts
            .iter()
            .filter(|t| is_sheet_number(number_text(&t.value)) && t.at.y < l.at.y && t.at.x >= l.at.x - 5.0 * h && t.at.dist(l.at) <= 60.0 * h)
            .max_by(|a, b| {
                designator_prefix(number_text(&a.value)).cmp(&designator_prefix(number_text(&b.value))).then(a.height.total_cmp(&b.height))
            });
        // The title: the lines right under the label, top down, until a gap or the number; a
        // title block lettered in strokes whose lines the plain rules find none of, by the looser
        // ones.
        let mut title = title_lines(texts, l, false);
        let loose = stroked && title.is_empty();
        if loose {
            title = title_lines(texts, l, true);
        }
        if let Some(n) = number {
            return Some(SheetIdent {
                number: number_text(&n.value).to_string(),
                title: title.join(" "),
                discipline: discipline_of(number_text(&n.value)),
                source: "title_block".into(),
                loose,
            });
        }
    }
    // A consultant's title block labels the number instead ("SHEET NO.", "DWG NO."): the
    // sheet-number lettering nearest the label.
    if let Some(l) = texts.iter().filter(|t| horizontal(t)).find(|t| is_number_label(&t.value)) {
        let h = l.height;
        if let Some(n) =
            texts.iter().filter(|t| is_sheet_number(number_text(&t.value)) && t.height >= h && t.at.dist(l.at) <= 25.0 * h).min_by(|a, b| {
                designator_prefix(number_text(&b.value))
                    .cmp(&designator_prefix(number_text(&a.value)))
                    .then(a.at.dist(l.at).total_cmp(&b.at.dist(l.at)))
            })
        {
            return Some(SheetIdent {
                number: number_text(&n.value).to_string(),
                title: String::new(),
                discipline: discipline_of(number_text(&n.value)),
                source: "number_label".into(),
                loose: false,
            });
        }
    }
    // No labelled title block: the largest sheet-number lettering, if it stands out and sits
    // where title blocks go (the right or bottom edge). Mid-sheet lettering is a note or a tag,
    // and so is lettering whose letters name no discipline (an equipment tag in a schedule).
    let mut heights: Vec<f64> = texts.iter().map(|t| t.height).collect();
    heights.sort_by(f64::total_cmp);
    let median = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
    let (x0, x1) = texts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), t| (a.min(t.at.x), b.max(t.at.x)));
    let (y0, y1) = texts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), t| (a.min(t.at.y), b.max(t.at.y)));
    let near_edge = |t: &TextItem| t.at.x >= x1 - 0.2 * (x1 - x0) || t.at.y <= y0 + 0.2 * (y1 - y0);
    texts
        .iter()
        .filter(|t| {
            let v = number_text(&t.value);
            is_sheet_number(v) && designator_letters(v).len() <= 2 && designator_prefix(v) && t.height >= 2.0 * median && near_edge(t)
        })
        .max_by(|a, b| a.height.total_cmp(&b.height))
        .map(|n| SheetIdent {
            number: number_text(&n.value).to_string(),
            title: String::new(),
            discipline: discipline_of(number_text(&n.value)),
            source: "largest_number".into(),
            loose: false,
        })
}

/// The title lines under a title block's label `l`, top down, until a gap or the number. Plain
/// (`loose` false): lines lined up with the label, each within three line heights of the one
/// over it. Loose (a title block lettered in strokes, read back with its lines' spacing kept
/// and none of its alignment, Q6905): the first line may stand further below the label, each
/// next one lines up with the line over it, and pieces on one baseline run on as one line.
fn title_lines<'a>(texts: &'a [TextItem], l: &TextItem, loose: bool) -> Vec<&'a str> {
    let h = l.height;
    let reach = if loose { TITLE_COLUMN_REACH } else { 3.0 };
    let mut lines: Vec<&TextItem> = texts
        .iter()
        .filter(|t| {
            horizontal(t)
                && ((t.at.x - l.at.x).abs() <= reach * h || (centre_x(t) - centre_x(l)).abs() <= 3.0 * h)
                && t.at.y < l.at.y
                && t.at.y > l.at.y - 14.0 * h
                && t.height >= 0.9 * h
                && !is_sheet_number(number_text(&t.value))
        })
        .collect();
    let mut title: Vec<&str> = Vec::new();
    let mut last_y = l.at.y;
    if !loose {
        lines.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
        for t in lines {
            if last_y - t.at.y > 3.0 * t.height.max(h) {
                break;
            }
            title.push(&t.value);
            last_y = t.at.y;
        }
        return title;
    }
    // top down, and along each line (its baseline to half the label's height)
    let row = |t: &TextItem| -(t.at.y / (0.5 * h)).round() as i64;
    lines.sort_by(|a, b| row(a).cmp(&row(b)).then(a.at.x.total_cmp(&b.at.x)));
    let lined_up = |t: &TextItem, over: &TextItem, tol: f64| (t.at.x - over.at.x).abs() <= tol || (centre_x(t) - centre_x(over)).abs() <= tol;
    // a piece right after the line's last one on its baseline
    let runs_on = |t: &TextItem, last: &TextItem| {
        let end = last.at.x + last.value.chars().count().min(200) as f64 * AVG_LETTER_WIDTH * last.height;
        (t.at.y - last.at.y).abs() <= 0.3 * last.height && t.at.x > last.at.x && t.at.x - end <= 2.0 * last.height
    };
    let (mut first_of_line, mut last): (Option<&TextItem>, Option<&TextItem>) = (None, None);
    for t in lines {
        // (the label sits at the top of its cell, the title lower in it)
        let gap = if title.is_empty() { FIRST_TITLE_LINE_GAP } else { 3.0 };
        if last_y - t.at.y > gap * t.height.max(h) {
            break;
        }
        if last.is_some_and(|p| runs_on(t, p)) {
            title.push(&t.value);
            last = Some(t);
            continue;
        }
        let aligned = match first_of_line {
            None => lined_up(t, l, 3.0 * h),
            Some(o) => lined_up(t, o, 3.0 * t.height.max(o.height)),
        };
        if aligned {
            title.push(&t.value);
            last_y = t.at.y;
            (first_of_line, last) = (Some(t), Some(t));
        }
    }
    title
}

/// How far (label heights) to either side of a title block's label its title lines are looked for.
const TITLE_COLUMN_REACH: f64 = 30.0;

/// How many line heights below its label a title block's first title line may stand.
const FIRST_TITLE_LINE_GAP: f64 = 6.0;

/// The middle of a line's lettering, from its start and an average letter width (a title block
/// may centre its title under the label, so the lines start at other places than the label).
fn centre_x(t: &TextItem) -> f64 {
    let letters = t.value.trim_end().chars().count().min(200) as f64;
    t.at.x + 0.5 * letters * AVG_LETTER_WIDTH * t.height
}

/// An average letter's width over its height, for block lettering.
const AVG_LETTER_WIDTH: f64 = 0.6;

/// A title-block label the sheet number sits beside (`SHEET NO.`, `DWG NO:`, `SHEET NUMBER`).
fn is_number_label(t: &str) -> bool {
    let u = t.trim().to_ascii_uppercase();
    let u = u.trim_end_matches([':', '.', ' ']);
    ["SHEET NO", "SHEET NUMBER", "DWG NO", "DRAWING NO", "DRAWING NUMBER"].contains(&u)
}

/// Whether a line says `NOT TO SCALE` (or holds it, `whole: false`) however its letters are
/// spaced: lettering read off the page can split a word (`NO T TO SCALE`).
fn says_not_to_scale(u: &str, whole: bool) -> bool {
    let letters: String = u.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
    if whole { letters == "NOTTOSCALE" } else { letters.contains("NOTTOSCALE") }
}

fn is_scale_line(t: &TextItem) -> bool {
    let u = t.value.trim().to_ascii_uppercase();
    u.starts_with("SCALE") || u == "NTS" || says_not_to_scale(&u, true) || is_bare_scale(&u)
}

/// A scale printed on its own under a view title (`1/8" = 1'-0"`, `1" = 20'`).
fn is_bare_scale(u: &str) -> bool {
    u.len() <= 24 && u.chars().next().is_some_and(|c| c.is_ascii_digit()) && u.contains('=') && (u.contains("'-") || u.ends_with('\''))
}

/// The printed scale after "SCALE:" (`1/4" = 1'-0"`).
fn scale_text(t: &str) -> String {
    let u = t.trim();
    if !u.to_ascii_uppercase().starts_with("SCALE") {
        return u.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let after = u.find(':').map_or(u.get(5..).unwrap_or(""), |i| u.get(i + 1..).unwrap_or(""));
    after.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Most pieces one scale line is read from ([`pieced_scale_lines`]): `SCALE:`, `1/4"`, `=`, `1'-0"`.
const MAX_SCALE_PIECES: usize = 4;
/// Most texts weighed as pieces of scale lines on one sheet (a guard against hostile files).
const MAX_SCALE_PIECE_TEXTS: usize = 20_000;

/// A text that may be one piece of a scale line: a `SCALE` label, or a short run of a scale's
/// characters with a digit (or what lettering read from strokes takes for one: O, I, l).
fn scale_piece(v: &str) -> bool {
    let u = v.trim().to_ascii_uppercase();
    let body = u.strip_prefix("SCALE").map_or(u.as_str(), |b| b.trim_start_matches([':', ' ']));
    let label = u.starts_with("SCALE");
    u.len() <= 24
        && (body.is_empty() && label
            || body == "="
            || says_nts(body)
            || body.chars().any(|c| c.is_ascii_digit() || c == 'O')
                && body.chars().all(|c| c.is_ascii_digit() || " /\"'-=.OIL\u{2019}\u{2032}\u{201D}\u{2033}".contains(c)))
}

/// Whether lettering says "not to scale" however it is spaced or dotted (`N T S`, `N.T.S.`).
fn says_nts(v: &str) -> bool {
    let letters: String = v.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
    letters == "NTS" || letters == "NOTTOSCALE"
}

/// The scale lettering the PDF import lent into a symbol (`PDF-SYM-*`: a word the sheet prints
/// more than once, its strokes drawn once as a block, its reading the block's tag), as texts:
/// the `SCALE` label of every view titled alike is one (Q6951). Only what can be a scale line or
/// a piece of one; a symbol's mark is never a title.
fn lent_scale_lettering(d: &Drawing) -> Vec<TextItem> {
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_OBJECTS) {
        let EntityKind::Insert(ins) = &e.kind else { continue };
        if !ins.block.starts_with("PDF-SYM-") {
            continue;
        }
        for a in ins.attribs.iter().filter(|a| !a.invisible) {
            let t = &a.text;
            let value = t.value.trim().to_string();
            let at = t.insert.xy();
            if value.is_empty() || !at.is_finite() || !t.height.is_finite() || t.height <= 0.0 || out.len() >= MAX_SCALE_PIECE_TEXTS {
                continue;
            }
            let item = TextItem { value, at, height: t.height, rotation: if t.rotation.is_finite() { t.rotation } else { 0.0 } };
            if is_scale_line(&item) || scale_piece(&item.value) {
                out.push(item);
            }
        }
    }
    out
}

/// The scale a run of pieces prints, in reading order (Q6951): the paper length (the first
/// piece after a `SCALE` label: a fraction, or inches with their mark) and the real length (the
/// rest, after its `=`). Lettering read from strokes confuses O with 0 and I or l with 1, and
/// can lose a length's marks (`1 O` for `1'-0"`): taken only where the whole run then reads as
/// one of the standard scales ([`cadaddy_io::pdf_read::standard_pair_scale`]), so a word, a
/// lone length or two dimension strings never do. Gives the scale as printed (`1/4" = 1'-0"`).
fn pieced_scale_text(pieces: &[&str]) -> Option<String> {
    let fix = |s: &str| -> String {
        s.to_ascii_uppercase()
            .replace(['\u{2019}', '\u{2032}'], "'")
            .replace(['\u{201D}', '\u{2033}'], "\"")
            .chars()
            .map(|c| match c {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            })
            .collect()
    };
    let (first, rest) = pieces.split_first()?;
    let first = first.trim();
    let label = first.to_ascii_uppercase().starts_with("SCALE");
    let first = if label { first.get(5..).unwrap_or("").trim_start_matches([':', ' ']) } else { first };
    // `SCALE` and `N T S` apart: the view is drawn to no scale
    if label && first.is_empty() && !rest.is_empty() && says_nts(&rest.join(" ")) {
        return Some("NTS".to_string());
    }
    let (paper, rest) = if first.is_empty() { (*rest.first()?, rest.get(1..)?) } else { (first, rest) };
    if rest.is_empty() {
        return None;
    }
    let paper = fix(paper);
    let paper = paper.trim().trim_end_matches(['=', ' ']);
    let inches = paper.ends_with('"');
    let paper = paper.trim_end_matches(['"', ' ']);
    if paper.is_empty() || !(inches || paper.contains('/')) || !paper.chars().all(|c| c.is_ascii_digit() || " /-.".contains(c)) {
        return None;
    }
    let real = fix(&rest.join(" "));
    let real = real.trim().trim_start_matches(['=', '-', ' ']).trim();
    let real = if real.contains('\'') {
        real.to_string()
    } else {
        // a length in whole feet whose marks didn't read: feet, a gap or a dash, a zero
        let (feet, zero) = real.split_once([' ', '-'])?;
        let zero = zero.trim().trim_start_matches(['-', ' ']).trim_end_matches('"');
        if !(1..=2).contains(&feet.len()) || !feet.chars().all(|c| c.is_ascii_digit()) || zero.is_empty() || !zero.chars().all(|c| c == '0') {
            return None;
        }
        format!("{feet}'-0\"")
    };
    cadaddy_io::pdf_read::standard_pair_scale(&format!("{paper}\" {real}"))?;
    let text = format!("{paper}\" = {real}");
    note_scale(&text).is_some().then_some(text)
}

/// The scale lines printed in pieces (Q6951: `1/4` and `1 O` read apart, the "=" and the marks
/// between them not read): pieces ([`scale_piece`]) of one size on one baseline, each starting
/// within its neighbour's letters and the gap of an "=" and its spaces, joined in reading order
/// where they read as a scale ([`pieced_scale_text`]) and no piece past the first is a scale
/// line of its own. Each is a line at its first piece, reading as the scale it prints; the
/// fewest pieces that read win, and a piece is in one line only.
fn pieced_scale_lines(texts: &[TextItem], lent: &[TextItem]) -> Vec<TextItem> {
    let mut pieces: Vec<&TextItem> = texts
        .iter()
        .chain(lent)
        .filter(|t| horizontal(t) && t.height.is_finite() && t.height > 0.0 && scale_piece(&t.value))
        .take(MAX_SCALE_PIECE_TEXTS)
        .collect();
    pieces.sort_by(|a, b| a.at.x.total_cmp(&b.at.x).then(a.at.y.total_cmp(&b.at.y)));
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    for i in 0..pieces.len() {
        let Some(&a) = pieces.get(i) else { continue };
        if used.get(i).copied().unwrap_or(true) || is_scale_line(a) && note_scale(&a.value).is_some() {
            continue;
        }
        let h = a.height;
        let mut run = vec![i];
        let mut found = None;
        while run.len() < MAX_SCALE_PIECES {
            let Some(&last) = run.last().and_then(|&k| pieces.get(k)) else { break };
            let reach = (last.value.chars().count() as f64 + 6.0) * last.height;
            let next = (0..pieces.len())
                .filter(|&k| !run.contains(&k) && !used.get(k).copied().unwrap_or(true))
                .filter_map(|k| pieces.get(k).map(|t| (k, *t)))
                .filter(|(_, t)| {
                    let along = t.at.x - last.at.x;
                    t.height >= 0.7 * h && t.height <= 1.4 * h && (t.at.y - a.at.y).abs() <= 0.35 * h && along > 0.0 && along <= reach
                })
                .min_by(|x, y| x.1.at.x.total_cmp(&y.1.at.x));
            let Some((k, t)) = next else { break };
            if is_scale_line(t) {
                break;
            }
            run.push(k);
            let values: Vec<&str> = run.iter().filter_map(|&k| pieces.get(k).map(|t| t.value.as_str())).collect();
            if let Some(text) = pieced_scale_text(&values) {
                found = Some(text);
                break;
            }
        }
        let Some(value) = found else { continue };
        for &k in &run {
            if let Some(u) = used.get_mut(k) {
                *u = true;
            }
        }
        out.push(TextItem { value, ..a.clone() });
    }
    out
}

/// How far beside its designator a boxed view title's name starts, in the designator's heights.
const MAX_BOXED_TITLE_REACH: f64 = 8.0;

/// A view's designator on a sheet: `A1`, `D12`, `4`; no word.
fn is_view_designator(t: &str) -> bool {
    let t = t.trim();
    let letters = t.chars().take_while(char::is_ascii_alphabetic).count();
    let digits = t.len().saturating_sub(letters);
    letters <= 2 && (1..=2).contains(&digits) && t.chars().skip(letters).all(|c| c.is_ascii_digit())
}

/// Most horizontal rules gathered for the title bars of one sheet (a guard against hostile files).
const MAX_TITLE_RULES: usize = 100_000;
/// A title bar's rule is at least this many scale-note heights long...
const MIN_TITLE_RULE: f64 = 8.0;
/// ...and no thicker than this share of its length.
const TITLE_RULE_THINNESS: f64 = 0.02;

/// The sheet's horizontal rules `[x0, x1, y]`: straight lines and thin polylines (a title bar is
/// often a long filled strip).
fn title_rules(d: &Drawing) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_OBJECTS) {
        if !matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)) {
            continue;
        }
        let b = entity_bounds(d, e, 0);
        if b.is_empty() || !(b.min.is_finite() && b.max.is_finite()) {
            continue;
        }
        let w = b.max.x - b.min.x;
        if w > 0.0 && b.max.y - b.min.y <= TITLE_RULE_THINNESS * w {
            out.push([b.min.x, b.max.x, (b.min.y + b.max.y) / 2.0]);
            if out.len() >= MAX_TITLE_RULES {
                break;
            }
        }
    }
    out
}

/// An underlined view title (a title bar): the view's number bubble and title stand on a rule,
/// the scale note under the rule anywhere along it (often at its far end, beside a graphic
/// scale). The title is the larger lettering of words nearest above the rule the scale note
/// hangs under.
fn bar_title<'a>(texts: &'a [TextItem], s: &TextItem, rules: &[[f64; 3]]) -> Option<&'a TextItem> {
    let h = s.height;
    let rule = rules
        .iter()
        .filter(|r| r[1] - r[0] >= MIN_TITLE_RULE * h && r[0] - h <= s.at.x && s.at.x <= r[1] && r[2] > s.at.y && r[2] - s.at.y <= 3.0 * h)
        .min_by(|a, b| (a[2] - s.at.y).total_cmp(&(b[2] - s.at.y)))?;
    texts
        .iter()
        .filter(|t| {
            horizontal(t)
                && !is_scale_line(t)
                && !is_view_designator(&t.value)
                && t.value.chars().filter(char::is_ascii_alphabetic).count() >= 2
                && t.height > 1.2 * h
                && rule[0] - h <= t.at.x
                && t.at.x <= rule[1]
                && t.at.y > rule[2]
                && t.at.y - rule[2] <= 2.0 * t.height
        })
        .min_by(|a, b| (a.at.y - rule[2]).total_cmp(&(b.at.y - rule[2])).then(a.at.x.total_cmp(&b.at.x)))
}

/// The views on the sheet: a title is the larger line right above a "SCALE:" line, or the name
/// beside the designator that stands above it, or the title standing on the rule the "SCALE:"
/// line hangs under (a title bar). A scale line printed in pieces reads joined
/// ([`pieced_scale_lines`]).
pub fn view_titles(d: &Drawing, texts: &[TextItem]) -> Vec<ViewTitle> {
    views_and_notes(d, texts).0
}

/// Most diagram titles looked for on one sheet, and most large lettering weighed as titles (a
/// guard on hostile files).
const MAX_DIAGRAM_TITLES: usize = 40;
const MAX_TITLE_CANDIDATES: usize = 2_000;
/// Most rounds a diagram's region grows by the blocks reaching into it (a guard on hostile files).
const MAX_DIAGRAM_GROWTH: usize = 64;
/// A diagram's title is at least this many times its sheet's usual lettering.
const DIAGRAM_TITLE_SIZE: f64 = 1.2;

/// The diagrams titled on a sheet with no scale line under their title (a riser or isometric
/// diagram is drawn to no scale, so [`view_titles`] finds no view there, Q6755): a title whose
/// words name a diagram (`sheets.diagram_view_words`: RISER, ISOMETRIC, DIAGRAM), larger than the
/// sheet's usual lettering, standing on its underline or title bar. Its region is the blocks of
/// linework right above it ([`view_regions`]): those reaching over the title's or its rule's
/// span, below the next title above (a view's title sits under its view). Titles [`view_titles`]
/// already gives with a region are left out.
pub fn diagram_titles(d: &Drawing, texts: &[TextItem]) -> Vec<ViewTitle> {
    let words = crate::wordrules::words("sheets.diagram_view_words");
    let names_diagram = |v: &str| crate::sheet_reader::title_names(v, words);
    let flat: Vec<&TextItem> = texts.iter().filter(|t| horizontal(t) && t.height.is_finite() && t.height > 0.0).collect();
    let mut heights: Vec<f64> = flat.iter().map(|t| t.height).collect();
    heights.sort_by(f64::total_cmp);
    let usual = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
    let large: Vec<&&TextItem> = flat.iter().filter(|t| t.height > DIAGRAM_TITLE_SIZE * usual).take(MAX_TITLE_CANDIDATES).collect();
    if !large.iter().any(|t| names_diagram(&t.value)) {
        return Vec::new();
    }
    let scaled = view_titles(d, texts);
    let mut rules = title_rules(d);
    // An underline printed as a thin filled strip (a hatch or solid) is a rule as well.
    for e in d.model.iter().take(MAX_OBJECTS) {
        if rules.len() >= MAX_TITLE_RULES {
            break;
        }
        if !matches!(e.kind, EntityKind::Hatch(_) | EntityKind::Solid(_)) {
            continue;
        }
        let b = entity_bounds(d, e, 0);
        let w = b.max.x - b.min.x;
        if !b.is_empty() && b.min.is_finite() && b.max.is_finite() && w > 0.0 && b.max.y - b.min.y <= TITLE_RULE_THINNESS * w {
            rules.push([b.min.x, b.max.x, (b.min.y + b.max.y) / 2.0]);
        }
    }
    let width = |t: &TextItem| AVG_LETTER_WIDTH * t.height * t.value.trim().chars().count() as f64;
    // A title's underline or title bar: a rule just under its baseline, as long as half the title.
    let rule_under = |t: &TextItem| {
        let (h, x0, x1) = (t.height, t.at.x, t.at.x + width(t));
        rules
            .iter()
            .filter(|r| r[2] < t.at.y && t.at.y - r[2] <= h && r[0] <= x0 + h && r[1] >= x0 + 0.5 * (x1 - x0) && r[1] - r[0] >= 0.5 * (x1 - x0))
            .min_by(|a, b| (t.at.y - a[2]).total_cmp(&(t.at.y - b[2])))
            .copied()
    };
    // The sheet's titles standing on a rule (any view's: a plan's printed with no scale line as
    // well) with their rules.
    let underlined: Vec<(&TextItem, [f64; 3])> = large.iter().filter_map(|t| rule_under(t).map(|r| (**t, r))).collect();
    // Every view title's lettering (a scale line's, or one standing on its rule): the tops of
    // the views under one.
    let title_at: Vec<[f64; 3]> = scaled
        .iter()
        .map(|v| [v.at[0], v.at[1], v.at[0] + 20.0 * usual])
        .chain(underlined.iter().map(|(t, r)| [t.at.x.min(r[0]), t.at.y, (t.at.x + width(t)).max(r[1])]))
        .collect();
    let blocks = view_regions(d);
    let mut out = Vec::new();
    for (t, rule) in underlined.iter().filter(|(t, _)| names_diagram(&t.value)).take(MAX_DIAGRAM_TITLES) {
        let h = t.height;
        // A view the scale lines give with its region already (one they titled but found no
        // linework for is looked for here).
        if scaled.iter().any(|v| v.region.is_some() && (v.at[0] - t.at.x).abs() <= h && (v.at[1] - t.at.y).abs() <= h) {
            continue;
        }
        let (s0, s1) = (rule[0].min(t.at.x), rule[1].max(t.at.x + width(t)));
        // The next title above it reaching over its span: the view above ends under it.
        let ceiling = title_at.iter().filter(|a| a[1] > t.at.y + h && a[0] < s1 && a[2] > s0).map(|a| a[1]).fold(f64::INFINITY, f64::min);
        let mut region: Option<[f64; 4]> = None;
        for (b, _) in &blocks {
            if b[1] >= t.at.y - h && b[3] < ceiling && b[0] < s1 && b[2] > s0 {
                region = Some(region.map_or(*b, |r| [r[0].min(b[0]), r[1].min(b[1]), r[2].max(b[2]), r[3].max(b[3])]));
            }
        }
        let Some(mut region) = region else { continue };
        // The diagram's other pieces (Q6896: an isometric's far branches, cut off from its
        // trunk by dashed vents, stand out past its title's span): blocks reaching into it, under
        // the same ceiling, no scaled view's.
        let theirs: Vec<[f64; 4]> = scaled.iter().filter_map(|v| v.region).collect();
        let overlap = |a: &[f64; 4], b: &[f64; 4]| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3];
        for _ in 0..blocks.len().min(MAX_DIAGRAM_GROWTH) {
            let before = region;
            for (b, _) in &blocks {
                if b[1] >= t.at.y - h && b[3] < ceiling && overlap(b, &region) && !theirs.iter().any(|r| overlap(r, b)) {
                    region = [region[0].min(b[0]), region[1].min(b[1]), region[2].max(b[2]), region[3].max(b[3])];
                }
            }
            if region == before {
                break;
            }
        }
        out.push(ViewTitle {
            number: None,
            title: t.value.trim().to_string(),
            scale_text: None,
            not_to_scale: true,
            at: [t.at.x, t.at.y],
            region: Some(region),
        });
    }
    out
}

/// A scale note on a sheet and the title of the view it stands under (none: a note in the title
/// block, or under no title).
#[derive(Clone, Debug, PartialEq)]
pub struct ScaleNote {
    /// Sheet inches per foot, when the note reads and is not NOT TO SCALE.
    pub scale: Option<f64>,
    pub view: Option<String>,
    /// Where the note is, and its lettering's height.
    pub at: [f64; 2],
    pub height: f64,
}

/// Whether two texts stand at one spot: two readings of one line of lettering (the page's text
/// and the lettering read from its strokes, each its own height).
fn one_spot(a: &TextItem, b: &TextItem) -> bool {
    let h = a.height.min(b.height);
    (a.at.x - b.at.x).abs() <= 0.5 * h && (a.at.y - b.at.y).abs() <= 0.5 * h
}

/// [`view_titles`] and every scale line of the sheet with the view it titles.
fn views_and_notes(d: &Drawing, texts: &[TextItem]) -> (Vec<ViewTitle>, Vec<ScaleNote>) {
    let regions = view_regions(d);
    let mut out: Vec<ViewTitle> = Vec::new();
    // each view's title height, beside it
    let mut heights: Vec<f64> = Vec::new();
    let mut notes: Vec<ScaleNote> = Vec::new();
    // The sheet's horizontal rules, gathered the first time a title bar is looked for.
    let mut rules: Option<Vec<[f64; 3]>> = None;
    // a scale line printed in pieces, or lettering lent into a symbol, is a view's only under its
    // title (never a note of its own)
    let lent = lent_scale_lettering(d);
    let pieced = pieced_scale_lines(texts, &lent);
    let lines = texts.iter().filter(|t| horizontal(t) && is_scale_line(t)).map(|t| (t, false));
    let lent_lines = lent.iter().filter(|t| horizontal(t) && is_scale_line(t)).map(|t| (t, true));
    for (s, titled_only) in lines.chain(lent_lines).chain(pieced.iter().map(|t| (t, true))) {
        let h = s.height;
        let Some(title) = texts
            .iter()
            .filter(|t| {
                horizontal(t)
                    && !is_scale_line(t)
                    && (t.at.x - s.at.x).abs() <= 2.0 * h
                    && t.at.y > s.at.y
                    && t.at.y - s.at.y <= 4.0 * h
                    && t.height > 1.2 * h
            })
            .min_by(|a, b| (a.at.y - s.at.y).total_cmp(&(b.at.y - s.at.y)))
            .or_else(|| bar_title(texts, s, rules.get_or_insert_with(|| title_rules(d))))
        else {
            if !titled_only {
                notes.push(ScaleNote { scale: note_scale(&s.value), view: None, at: [s.at.x, s.at.y], height: h });
            }
            continue;
        };
        // A boxed title: the view's designator (`A1`) stands over the scale, its name beside it.
        let boxed = is_view_designator(&title.value)
            .then(|| {
                texts
                    .iter()
                    .filter(|t| {
                        horizontal(t)
                            && !is_scale_line(t)
                            && !is_view_designator(&t.value)
                            && t.at.x > title.at.x
                            && t.at.x - title.at.x <= MAX_BOXED_TITLE_REACH * title.height
                            && (t.at.y - title.at.y).abs() <= title.height
                    })
                    .min_by(|a, b| a.at.x.total_cmp(&b.at.x))
            })
            .flatten();
        let (title, designator) = boxed.map_or((title, None), |name| (name, Some(title.value.trim().to_string())));
        let th = title.height;
        let number = designator.or_else(|| {
            texts
                .iter()
                .filter(|t| {
                    t.value.len() <= 3
                        && t.value.chars().all(|c| c.is_ascii_digit())
                        && t.at.x < title.at.x
                        && title.at.x - t.at.x <= 8.0 * th
                        && (t.at.y - title.at.y).abs() <= 2.5 * th
                })
                .min_by(|a, b| (title.at.x - a.at.x).total_cmp(&(title.at.x - b.at.x)))
                .map(|t| t.value.clone())
        });
        let st = scale_text(&s.value);
        // Two readings of one note at one spot (the page's text, and its lettering read from
        // strokes, which can stop at the gap of its "="): the one that reads (Q6518: a plan
        // titled over `SCALE: 3/16"` had no scale, and its details' note scaled the sheet).
        let st = if note_scale(&st).is_none() {
            texts
                .iter()
                .filter(|o| horizontal(o) && is_scale_line(o) && one_spot(o, s))
                .map(|o| scale_text(&o.value))
                .find(|t| note_scale(t).is_some())
                .unwrap_or(st)
        } else {
            st
        };
        let nts = says_not_to_scale(&st, false) || st.eq_ignore_ascii_case("NTS");
        notes.push(ScaleNote { scale: if nts { None } else { note_scale(&st) }, view: Some(title.value.clone()), at: [s.at.x, s.at.y], height: h });
        // The same title over two readings of one note (the page's text and its lettering read
        // from strokes, which can stop at the gap of its "="): the reading whose scale reads is
        // the view's (Q6518: a plan titled over `SCALE: 3/16"` had no scale, and the details'
        // note beside it scaled the sheet).
        if let Some(v) = out.iter_mut().find(|v| v.title == title.value && v.at == [title.at.x, title.at.y]) {
            let reads = |t: &str| crate::sheet_reader::parse_scale(t).is_some_and(|k| k.is_finite() && k > 0.0);
            if !nts && !v.not_to_scale && reads(&st) && !v.scale_text.as_deref().is_some_and(reads) {
                v.scale_text = Some(st);
            } else if nts && v.scale_text.is_none() {
                // a SCALE label read apart from its N T S (Q6951)
                v.not_to_scale = true;
            }
            continue;
        }
        out.push(ViewTitle {
            number,
            title: title.value.clone(),
            scale_text: (!nts && !st.is_empty()).then_some(st),
            not_to_scale: nts,
            at: [title.at.x, title.at.y],
            region: region_for(&regions, title.at, th),
        });
        heights.push(th);
    }
    far_regions(&mut out, &heights, &regions, texts);
    out.sort_by(|a, b| a.number.as_deref().unwrap_or("~").cmp(b.number.as_deref().unwrap_or("~")).then(a.title.cmp(&b.title)));
    // A reading of a note whose title is out of its reach (the shorter lettering of two readings)
    // is the view's its other reading at that spot titles.
    let titled: Vec<([f64; 2], f64, String)> = notes.iter().filter_map(|n| Some((n.at, n.height, n.view.clone()?))).collect();
    for n in notes.iter_mut().filter(|n| n.view.is_none()) {
        let near = |at: [f64; 2], h: f64| {
            let h = h.min(n.height);
            (at[0] - n.at[0]).abs() <= 0.5 * h && (at[1] - n.at[1]).abs() <= 0.5 * h
        };
        n.view = titled.iter().find(|(at, h, _)| near(*at, *h)).map(|(_, _, v)| v.clone());
    }
    (out, notes)
}

/// The scale a scale line prints (sheet inches per foot), when it reads.
fn note_scale(line: &str) -> Option<f64> {
    crate::sheet_reader::parse_scale(&scale_text(line)).filter(|k| k.is_finite() && *k > 0.0)
}

/// The block a title labels: the largest block holding the title, else the nearest block right
/// above it that spans the title's start. A block under 8 letters thin is the title's own rule or
/// underline, never the view.
fn region_for(regions: &[([f64; 4], usize)], at: Vec2, h: f64) -> Option<[f64; 4]> {
    let drawn = |r: &[f64; 4]| r[3] - r[1] > 8.0 * h && r[2] - r[0] > 8.0 * h;
    let inside = |r: &[f64; 4]| r[0] <= at.x && at.x <= r[2] && r[1] <= at.y && at.y <= r[3];
    if let Some((r, _)) = regions.iter().filter(|(r, _)| inside(r) && drawn(r)).max_by_key(|(_, n)| *n) {
        return Some(*r);
    }
    regions
        .iter()
        .filter(|(r, _)| drawn(r) && r[1] >= at.y && r[1] - at.y <= 12.0 * h && r[0] <= at.x + 4.0 * h && at.x <= r[2])
        .min_by(|a, b| (a.0[1] - at.y).total_cmp(&(b.0[1] - at.y)))
        .map(|(r, _)| *r)
}

/// The block of a titled view whose linework stands farther above its title than
/// [`region_for`] reaches (its dimension strings, bollards and notes between): the nearest block
/// right above the title that spans its start, that no other view has and that no other view's
/// title stands under (Q6854: a 3/8" equipment plan's building was four inches over its title, so
/// the sheet's plans were weighed by its 1/2" inset alone and came in at the inset's scale). So
/// too for a view whose block is its title's own furniture ([`title_furniture`]: its bar, bubble
/// and graphic scale), never its view. Only a plan's title ([`names_a_plan`]), and only a block
/// of a view's size ([`FAR_VIEW_SHARE`] of the sheet's largest at least): a title block's rows
/// over its sheet title are no view.
fn far_regions(views: &mut [ViewTitle], heights: &[f64], regions: &[([f64; 4], usize)], texts: &[TextItem]) {
    let mut claimed: Vec<[f64; 4]> = views.iter().filter_map(|v| v.region).collect();
    let titles: Vec<[f64; 2]> = views.iter().map(|v| v.at).collect();
    let largest = regions.iter().map(|(_, n)| *n).max().unwrap_or(0);
    for (i, h) in heights.iter().enumerate() {
        let Some(at) = views.get(i).filter(|v| names_a_plan(&v.title) && v.region.is_none_or(|r| title_furniture(&r, v.at, *h, texts))).map(|v| v.at)
        else {
            continue;
        };
        let own = views.get(i).and_then(|v| v.region);
        let drawn = |r: &[f64; 4]| r[3] - r[1] > 8.0 * h && r[2] - r[0] > 8.0 * h;
        // another view's title between the block and this one: the block is that view's
        let titled_between =
            |r: &[f64; 4]| titles.iter().enumerate().any(|(j, t)| j != i && t[0] >= r[0] && t[0] <= r[2] && t[1] > at[1] && t[1] < r[1]);
        let pick = regions
            .iter()
            .filter(|(_, n)| *n as f64 >= FAR_VIEW_SHARE * largest as f64)
            .map(|(r, _)| *r)
            .filter(|r| {
                drawn(r) && r[1] > at[1] && r[0] <= at[0] + 4.0 * h && at[0] <= r[2] && Some(*r) != own && !claimed.contains(r) && !titled_between(r)
            })
            .min_by(|a, b| a[1].total_cmp(&b[1]));
        if let (Some(r), Some(v)) = (pick, views.get_mut(i)) {
            v.region = Some(r);
            claimed.push(r);
        }
    }
    beside_regions(views, heights, regions, &mut claimed);
}

/// The block of a titled plan whose title stands out to the side of it, at its lower corner
/// (Q6896: a waste and vent plan's title printed left of the building, whose sewer runs on down
/// past the title to the street; the riser diagram under it on the sheet). Neither the block
/// holding the title's start nor one right above it is the plan's, so the plan had no region and
/// its sheet was read whole, riser diagram and all. The block taken spans the title's lettering
/// across, stands beside it (holding its baseline's height) or starts right above it, is of a
/// view's size ([`FAR_VIEW_SHARE`]), is no other view's and holds no other view's title. Only
/// for a plan's title ([`names_a_plan`]) left with no region by [`region_for`] and
/// [`far_regions`].
fn beside_regions(views: &mut [ViewTitle], heights: &[f64], regions: &[([f64; 4], usize)], claimed: &mut Vec<[f64; 4]>) {
    let titles: Vec<[f64; 2]> = views.iter().map(|v| v.at).collect();
    let largest = regions.iter().map(|(_, n)| *n).max().unwrap_or(0);
    for (i, h) in heights.iter().enumerate() {
        let Some((at, letters)) =
            views.get(i).filter(|v| v.region.is_none() && names_a_plan(&v.title)).map(|v| (v.at, v.title.trim().chars().count()))
        else {
            continue;
        };
        let (h, x1) = (*h, at[0] + AVG_LETTER_WIDTH * *h * letters as f64);
        let drawn = |r: &[f64; 4]| r[3] - r[1] > 8.0 * h && r[2] - r[0] > 8.0 * h;
        let holds_other =
            |r: &[f64; 4]| titles.iter().enumerate().any(|(j, t)| j != i && t[0] >= r[0] && t[0] <= r[2] && t[1] >= r[1] && t[1] <= r[3]);
        // How far above the title the block starts (0: it stands beside it).
        let rise =
            |r: &[f64; 4]| if r[1] <= at[1] && at[1] <= r[3] { Some(0.0) } else { (r[1] > at[1] && r[1] - at[1] <= 12.0 * h).then(|| r[1] - at[1]) };
        let pick = regions
            .iter()
            .filter(|(r, n)| *n as f64 >= FAR_VIEW_SHARE * largest as f64 && drawn(r) && r[0] <= x1 && at[0] <= r[2])
            .filter(|(r, _)| !claimed.contains(r) && !holds_other(r))
            .filter_map(|(r, n)| rise(r).map(|d| (*r, *n, d)))
            .min_by(|a, b| a.2.total_cmp(&b.2).then(b.1.cmp(&a.1)))
            .map(|(r, _, _)| r);
        if let (Some(r), Some(v)) = (pick, views.get_mut(i)) {
            v.region = Some(r);
            claimed.push(r);
        }
    }
}

/// A block taken for a view far over its title ([`far_regions`]) has at least this share of the
/// cells of the sheet's largest block.
const FAR_VIEW_SHARE: f64 = 0.25;

/// A view title's block at most this many title heights tall, holding no more than
/// [`TITLE_FURNITURE_TEXTS`] texts, is the title's own furniture ([`title_furniture`]).
const TITLE_FURNITURE_HEIGHTS: f64 = 16.0;
const TITLE_FURNITURE_TEXTS: usize = 8;

/// Whether the block `r` holding a view's title (at `at`, `h` high) is the title's own furniture
/// (its bar, its number's bubble, its graphic scale), not the view: a thin block holding no more
/// texts than a title's (its name, number, scale and the graphic scale's figures). A view's
/// linework holds its labels and dimension strings (Q6854: a plan's title bar and graphic scale
/// were taken for the plan).
fn title_furniture(r: &[f64; 4], at: [f64; 2], h: f64, texts: &[TextItem]) -> bool {
    let holds = r[0] <= at[0] && at[0] <= r[2] && r[1] <= at[1] && at[1] <= r[3];
    holds
        && r[3] - r[1] <= TITLE_FURNITURE_HEIGHTS * h
        && texts.iter().filter(|t| t.at.x >= r[0] && t.at.x <= r[2] && t.at.y >= r[1] && t.at.y <= r[3]).take(TITLE_FURNITURE_TEXTS + 1).count()
            <= TITLE_FURNITURE_TEXTS
}

/// Blocks of linework on the sheet: connected areas of an occupancy grid, with their cell
/// counts. Borders and title-block rules (objects spanning much of the sheet) are left out, and so
/// is text: a long title line would join the views on either side of it.
pub fn view_regions(d: &Drawing) -> Vec<([f64; 4], usize)> {
    let mut boxes = Vec::new();
    for e in d.model.iter().take(MAX_OBJECTS) {
        if !matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_) | EntityKind::Circle(_) | EntityKind::Arc(_)) {
            continue;
        }
        let b = entity_bounds(d, e, 0);
        if !b.is_empty() && b.min.is_finite() && b.max.is_finite() {
            boxes.push(b);
        }
    }
    let Some(all) = boxes.iter().copied().reduce(|a, b| a.union(&b)) else { return Vec::new() };
    let (w, h) = (all.max.x - all.min.x, all.max.y - all.min.y);
    if !(w > 0.0 && h > 0.0) {
        return Vec::new();
    }
    let cell = w / GRID_CELLS;
    let nx = (w / cell).ceil() as usize + 1;
    let ny = (h / cell).ceil() as usize + 1;
    if nx.saturating_mul(ny) > MAX_GRID {
        return Vec::new();
    }
    let idx = |v: f64, lo: f64, n: usize| (((v - lo) / cell).floor().max(0.0) as usize).min(n - 1);
    let mut occ: HashSet<(usize, usize)> = HashSet::new();
    for b in &boxes {
        if b.max.x - b.min.x > SPAN_LIMIT * w || b.max.y - b.min.y > SPAN_LIMIT * h {
            continue;
        }
        for i in idx(b.min.x, all.min.x, nx)..=idx(b.max.x, all.min.x, nx) {
            for j in idx(b.min.y, all.min.y, ny)..=idx(b.max.y, all.min.y, ny) {
                occ.insert((i, j));
            }
        }
    }
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let mut out = Vec::new();
    let mut cells: Vec<(usize, usize)> = occ.iter().copied().collect();
    cells.sort_unstable();
    for c in cells {
        if !seen.insert(c) {
            continue;
        }
        let (mut stack, mut n) = (vec![c], 0usize);
        let (mut i0, mut j0, mut i1, mut j1) = (c.0, c.1, c.0, c.1);
        while let Some((i, j)) = stack.pop() {
            n += 1;
            (i0, j0, i1, j1) = (i0.min(i), j0.min(j), i1.max(i), j1.max(j));
            let next = [(i + 1, j), (i.wrapping_sub(1), j), (i, j + 1), (i, j.wrapping_sub(1))];
            for q in next {
                if occ.contains(&q) && seen.insert(q) {
                    stack.push(q);
                }
            }
        }
        if n >= MIN_REGION_CELLS {
            let at = |i: usize, lo: f64| lo + i as f64 * cell;
            out.push(([at(i0, all.min.x), at(j0, all.min.y), at(i1 + 1, all.min.x), at(j1 + 1, all.min.y)], n));
        }
    }
    out
}

/// A text this many words or fewer is a heading (`ELECTRICAL SYMBOL LEGEND`), more a sentence.
const HEADING_WORDS: usize = 6;
/// A text this many words or more is a line of notes or specification text.
const SENTENCE_WORDS: usize = 6;
/// A text with this many words of two letters or more is a line of words (`DUPLEX RECEPTACLE,
/// 20A, AFF`), not a tag or a mark.
const WORD_LINE_WORDS: usize = 3;
/// Shortest straight line weighed as a wall's face, in the page's size (about 1/2" on a 36"
/// sheet).
const WALL_FACE_MIN: f64 = 0.015;
/// The faces of a wall stand this far apart at least and at most, in the page's size (about
/// 0.03" to 0.43" on a 36" sheet: a 4" partition at 1/8" scale to a 12" wall at 1/2").
const WALL_GAP_MIN: f64 = 0.0008;
const WALL_GAP_MAX: f64 = 0.012;
/// A wall's faces have no parallel line this many of their gaps beyond them (a room on either
/// side); a table's rules and a hatch's lines are spaced evenly, each with one beside it.
const WALL_CLEAR_GAPS: f64 = 2.5;
/// Most pairs of lines compared per page (hostile files).
const MAX_FACE_PAIRS: usize = 4_000_000;

/// What a page's drawing area holds: the walls its linework draws (pairs of parallel lines a
/// wall's thickness apart, clear on both sides), its lines of notes and specification text, the
/// view titles naming a plan and the headings of legends, notes and specifications. A plan's
/// linework is walls; a sheet of legends, notes and specifications has none, only table rules
/// (spaced evenly), sample symbols and lettering (Q6361).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PageContent {
    /// Pairs of lines read as a wall's two faces.
    pub wall_faces: usize,
    /// Their length together, in the page's size (its longer side is 1).
    pub wall_length: f64,
    /// Lines of lettering of [`SENTENCE_WORDS`] words or more.
    pub sentences: usize,
    /// Lines of lettering in all.
    pub texts: usize,
    /// Lines of lettering of [`WORD_LINE_WORDS`] words or more (a word two letters or more): a
    /// legend's descriptions and the notes, where a plan's lettering is mostly tags, marks and
    /// numbers (`S3`, `A-1`, `12x8`, `200 CFM`).
    pub word_lines: usize,
    /// View titles naming a plan of some kind ([`names_a_plan`]), key plans left out.
    pub plan_views: usize,
    /// Headings of legends, notes, abbreviations and specifications (`sheets.legend_notes_heading_words`).
    pub headings: usize,
}

/// [`PageContent`] of a page: its straight linework (lines and polyline sides, screened ones too:
/// a trade's plan prints the walls grey; borders and title-block rules left out), its lettering,
/// its view titles and headings.
pub fn page_content(d: &Drawing, texts: &[TextItem], views: &[ViewTitle]) -> PageContent {
    let heading_words = crate::wordrules::words("sheets.legend_notes_heading_words");
    let words_of = |t: &TextItem| -> Vec<String> {
        t.value.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let mut out = PageContent { texts: texts.len(), ..PageContent::default() };
    for t in texts {
        let w = words_of(t);
        if !w.is_empty() && w.len() <= HEADING_WORDS && w.iter().any(|x| heading_words.contains(&x.as_str())) {
            out.headings += 1;
        }
        if w.len() >= SENTENCE_WORDS {
            out.sentences += 1;
        }
        if t.value.split(|c: char| !c.is_ascii_alphabetic()).filter(|x| x.len() >= 2).count() >= WORD_LINE_WORDS {
            out.word_lines += 1;
        }
    }
    out.plan_views = views.iter().filter(|v| names_a_plan(&v.title) && !names_key_plan(&v.title)).count();
    let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
    for e in d.model.iter().take(MAX_OBJECTS) {
        match &e.kind {
            EntityKind::Line(l) => segs.push((l.a.xy(), l.b.xy())),
            EntityKind::LwPolyline(p) => {
                let n = p.vertices.len();
                let sides = if p.closed { n } else { n.saturating_sub(1) };
                for i in 0..sides {
                    if let (Some(a), Some(b)) = (p.vertices.get(i), p.vertices.get((i + 1) % n.max(1)))
                        && a.bulge.abs() < 1e-9
                    {
                        segs.push((a.p, b.p));
                    }
                }
            }
            _ => {}
        }
    }
    segs.retain(|(a, b)| a.is_finite() && b.is_finite());
    let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
    for p in segs.iter().flat_map(|(a, b)| [*a, *b]).chain(texts.iter().map(|t| t.at)) {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    let size = w.max(h);
    if !(size.is_finite() && size > 0.0) {
        return out;
    }
    // Each straight line across or up the page: (where it stands, from, to).
    let (mut across, mut up): (Vec<(f64, f64, f64)>, Vec<(f64, f64, f64)>) = (Vec::new(), Vec::new());
    for (a, b) in &segs {
        let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
        let len = dx.max(dy);
        if len < WALL_FACE_MIN * size || dx > SPAN_LIMIT * w || dy > SPAN_LIMIT * h {
            continue;
        }
        if dy <= 0.02 * dx {
            across.push(((a.y + b.y) / 2.0, a.x.min(b.x), a.x.max(b.x)));
        } else if dx <= 0.02 * dy {
            up.push(((a.x + b.x) / 2.0, a.y.min(b.y), a.y.max(b.y)));
        }
    }
    let mut budget = MAX_FACE_PAIRS;
    for lines in [&mut across, &mut up] {
        let (n, len) = wall_faces(lines, size, &mut budget);
        out.wall_faces += n;
        out.wall_length += len / size;
    }
    out
}

/// The wall faces among parallel lines `lines` (where each stands, from, to): each pair a wall's
/// thickness apart that overlap along half the shorter, nearest to each other, with no other
/// overlapping line [`WALL_CLEAR_GAPS`] of their gap beyond either. The pairs and their overlap
/// length together.
fn wall_faces(lines: &mut [(f64, f64, f64)], size: f64, budget: &mut usize) -> (usize, f64) {
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let reach = WALL_GAP_MAX * WALL_CLEAR_GAPS * size;
    let overlap = |a: &(f64, f64, f64), b: &(f64, f64, f64)| {
        let o = a.2.min(b.2) - a.1.max(b.1);
        (o >= 0.5 * (a.2 - a.1).min(b.2 - b.1)).then_some(o)
    };
    // Each line's nearest overlapping line beyond it each way: (gap, index).
    let n = lines.len();
    let mut below: Vec<Option<(f64, usize)>> = vec![None; n];
    let mut above: Vec<Option<(f64, usize)>> = vec![None; n];
    for i in 0..n {
        let Some(a) = lines.get(i) else { continue };
        for j in i + 1..n {
            let Some(b) = lines.get(j) else { break };
            let gap = b.0 - a.0;
            if gap > reach || *budget == 0 {
                break;
            }
            *budget -= 1;
            // the same line drawn twice
            if gap < WALL_GAP_MIN * size * 0.25 || overlap(a, b).is_none() {
                continue;
            }
            if above.get(i).is_some_and(|x| x.is_none_or(|(g, _)| gap < g))
                && let Some(x) = above.get_mut(i)
            {
                *x = Some((gap, j));
            }
            if below.get(j).is_some_and(|x| x.is_none_or(|(g, _)| gap < g))
                && let Some(x) = below.get_mut(j)
            {
                *x = Some((gap, i));
            }
        }
    }
    let (mut count, mut length) = (0usize, 0.0);
    for i in 0..n {
        let Some(Some((gap, j))) = above.get(i).copied() else { continue };
        if gap < WALL_GAP_MIN * size || gap > WALL_GAP_MAX * size || below.get(j).copied().flatten().map(|(_, k)| k) != Some(i) {
            continue;
        }
        let clear = |x: Option<Option<(f64, usize)>>| x.flatten().is_none_or(|(g, _)| g > WALL_CLEAR_GAPS * gap);
        if clear(below.get(i).copied())
            && clear(above.get(j).copied())
            && let (Some(a), Some(b)) = (lines.get(i), lines.get(j))
            && let Some(o) = overlap(a, b)
        {
            count += 1;
            length += o;
        }
    }
    (count, length)
}

/// A key plan's title (the small plan marking where a view is): no plan of the sheet's own.
fn names_key_plan(title: &str) -> bool {
    let up = title.to_ascii_uppercase();
    up.contains("KEY PLAN") || up.contains("KEYPLAN") || up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "KEY")
}

/// A circuit label: panel letters, a dash, the circuit number(s), maybe a switch leg
/// (`A-1`, `B-14`, `C-23,25`, `A-1,f`, `RP-3`). A zero-padded number (`S-01`) is a room's tag:
/// circuits are never padded.
pub fn is_circuit_label(t: &str) -> bool {
    let t = t.trim();
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    let Some(rest) = t.get(letters..).and_then(|r| r.strip_prefix('-')) else { return false };
    let mut parts = rest.split(',');
    let first_ok = parts.next().is_some_and(|p| !p.is_empty() && p.len() <= 3 && !p.starts_with('0') && p.chars().all(|c| c.is_ascii_digit()));
    (1..=2).contains(&letters)
        && first_ok
        && parts.all(|p| {
            (!p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit())) || (p.len() == 1 && p.chars().all(|c| c.is_ascii_lowercase()))
        })
}

/// A device/fixture type tag: one to three capital letters and up to two digits (`A`, `A1`,
/// `XA`, `OS`, `EF`, `L4`), not a common note word.
pub fn is_type_tag(t: &str) -> bool {
    let t = t.trim();
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    let digits = t.len().saturating_sub(letters);
    (1..=3).contains(&letters)
        && digits <= 2
        && t.chars().skip(letters).all(|c| c.is_ascii_digit())
        && !crate::wordrules::words("tags.note_words").contains(&t)
}

/// Whether a schedule's mark cell holds no mark (Q6745): its key column's heading read as a row
/// (`ID`, `TYPE`, `PLAN MARK`: every word of it in `schedules.key_heading_words`), or a plain
/// word: letters alone, four or more (`LIGHT`, `CONT`), a note's word of two letters or more
/// (`tags.note_words`: `ALL`, `TYP`), or a word a form prints where a type goes
/// (`tags.not_type_tags`: `QTY`). Compared without the quotes or brackets round it.
pub fn no_schedule_mark(v: &str) -> bool {
    let t = cadaddy_walk3d::marks::bare_mark(v).to_ascii_uppercase();
    if t.is_empty() {
        return false;
    }
    let keys = crate::wordrules::words("schedules.key_heading_words");
    let mut parts = t.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).peekable();
    let heading = parts.peek().is_some() && parts.all(|w| keys.contains(&w));
    let letters = t.chars().all(|c| c.is_ascii_alphabetic());
    heading
        || (letters && t.len() >= MIN_WORD_LETTERS)
        || (t.len() >= 2 && crate::wordrules::words("tags.note_words").contains(&t.as_str()))
        || crate::wordrules::words("tags.not_type_tags").contains(&t.as_str())
}

/// A mark of letters alone this long or longer is a word ([`no_schedule_mark`]).
const MIN_WORD_LETTERS: usize = 4;

/// Type tags and circuit labels inside a region `[x0, y0, x1, y1]`.
pub fn tag_census(texts: &[TextItem], region: [f64; 4]) -> TagCensus {
    let inside = |p: Vec2| region[0] <= p.x && p.x <= region[2] && region[1] <= p.y && p.y <= region[3];
    let here: Vec<&TextItem> = texts.iter().filter(|t| inside(t.at)).collect();
    let tags: Vec<&&TextItem> = here.iter().filter(|t| is_type_tag(&t.value)).collect();
    let mut c = TagCensus::default();
    for t in &tags {
        *c.by_type.entry(t.value.trim().to_string()).or_default() += 1;
    }
    for t in here.iter().filter(|t| is_circuit_label(&t.value)) {
        c.circuit_labels += 1;
        let panel: String = t.value.trim().chars().take_while(char::is_ascii_uppercase).collect();
        *c.by_panel.entry(panel).or_default() += 1;
        let h = t.height;
        // A fixture's circuit is printed under its tag, or beside it on the same line.
        let typed = tags.iter().any(|k| {
            ((k.at.x - t.at.x).abs() <= 3.5 * h && k.at.y >= t.at.y && k.at.y - t.at.y <= 2.6 * h)
                || ((k.at.y - t.at.y).abs() <= 1.2 * h && t.at.x > k.at.x && t.at.x - k.at.x <= 6.0 * h)
        });
        if !typed {
            c.untyped_circuit_labels += 1;
        }
    }
    c
}

/// Long rules gathered per sheet for [`sheet_frame`] (a guard against hostile files).
const MAX_FRAME_SEGMENTS: usize = 50_000;

/// Where a sheet's drawing is: inside its border and off its title-block strip. Everything
/// outside `area` (the border, the title block with its firm names, stamps, revisions and key
/// plan) is sheet furniture, never building.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SheetFrame {
    /// `[x0, y0, x1, y1]`: the part of the sheet the views are drawn in.
    pub area: [f64; 4],
    /// The title-block strip along the right or bottom edge, when one was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_block: Option<[f64; 4]>,
    /// A ruled border was found (else the area starts at the sheet's edge, a little inset).
    pub border: bool,
}

/// How much of `[lo, hi]` the intervals cover, and whether they reach both ends (within `near`).
fn coverage(mut spans: Vec<(f64, f64)>, lo: f64, hi: f64, near: f64) -> (f64, bool) {
    spans.retain(|(a, b)| a.is_finite() && b.is_finite());
    for s in &mut spans {
        *s = (s.0.min(s.1).max(lo), s.0.max(s.1).min(hi));
    }
    spans.retain(|(a, b)| b > a);
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut total, mut cur): (f64, Option<(f64, f64)>) = (0.0, None);
    let (mut first, mut last) = (f64::INFINITY, f64::NEG_INFINITY);
    for (a, b) in spans {
        first = first.min(a);
        last = last.max(b);
        cur = match cur {
            Some((c0, c1)) if a <= c1 => Some((c0, c1.max(b))),
            Some((c0, c1)) => {
                total += c1 - c0;
                Some((a, b))
            }
            None => Some((a, b)),
        };
    }
    if let Some((c0, c1)) = cur {
        total += c1 - c0;
    }
    (total, first <= lo + near && last >= hi - near)
}

/// Rules along one axis: positions (within `tol` of each other) with the intervals drawn there.
fn rules(segs: &[(Vec2, Vec2)], vertical: bool, tol: f64) -> Vec<(f64, Vec<(f64, f64)>)> {
    let mut out: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
    for (a, b) in segs {
        let (along, across) = if vertical { ((a.y, b.y), (a.x + b.x) / 2.0) } else { ((a.x, b.x), (a.y + b.y) / 2.0) };
        let straight = if vertical { (a.x - b.x).abs() <= tol } else { (a.y - b.y).abs() <= tol };
        if !straight || !across.is_finite() {
            continue;
        }
        match out.iter_mut().find(|(at, _)| (at - across).abs() <= tol) {
            Some((_, spans)) => spans.push(along),
            None => out.push((across, vec![along])),
        }
    }
    out
}

/// The sheet's frame from its straight lines (`segs`, sheet units) on the sheet's rectangle
/// `rect` (`[x0, y0, x1, y1]`). The border: lines most of the sheet long near its edges. The
/// title block: a rule the full height of the border (or its full width, along the bottom) in
/// the outer third of the sheet; the leftmost (topmost) one starts the strip. A plan's walls
/// never run the full height of the border from edge to edge, so they are never taken for it.
pub fn sheet_frame(segs: &[(Vec2, Vec2)], rect: [f64; 4]) -> SheetFrame {
    let (x0, y0, x1, y1) = (rect[0].min(rect[2]), rect[1].min(rect[3]), rect[0].max(rect[2]), rect[1].max(rect[3]));
    let (w, h) = (x1 - x0, y1 - y0);
    let whole = SheetFrame { area: [x0, y0, x1, y1], title_block: None, border: false };
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return whole;
    }
    let segs: Vec<(Vec2, Vec2)> = segs.iter().take(MAX_FRAME_SEGMENTS).copied().collect();
    let tol = 0.002 * w.min(h);
    let verticals = rules(&segs, true, tol);
    let horizontals = rules(&segs, false, tol);
    // The border: the innermost long rule near each edge.
    let long = |spans: &[(f64, f64)], lo: f64, hi: f64| coverage(spans.to_vec(), lo, hi, 0.05 * (hi - lo)).0 >= 0.7 * (hi - lo);
    let edge = 0.06;
    let left = verticals.iter().filter(|(x, s)| *x <= x0 + edge * w && long(s, y0, y1)).map(|(x, _)| *x).fold(f64::NAN, f64::max);
    let right = verticals.iter().filter(|(x, s)| *x >= x1 - edge * w && long(s, y0, y1)).map(|(x, _)| *x).fold(f64::NAN, f64::min);
    let bottom = horizontals.iter().filter(|(y, s)| *y <= y0 + edge * h && long(s, x0, x1)).map(|(y, _)| *y).fold(f64::NAN, f64::max);
    let top = horizontals.iter().filter(|(y, s)| *y >= y1 - edge * h && long(s, x0, x1)).map(|(y, _)| *y).fold(f64::NAN, f64::min);
    let border = [left, right, bottom, top].iter().any(|v| v.is_finite());
    let pad = 0.003 * w.min(h);
    let (l, mut r, mut b, t) =
        (left.max(x0) + pad, if right.is_finite() { right } else { x1 } - pad, bottom.max(y0) + pad, if top.is_finite() { top } else { y1 } - pad);
    if !(r > l && t > b) {
        return whole;
    }
    let (iw, ih) = (r - l, t - b);
    // A title-block rule runs from the border's bottom to its top (or side to side).
    let full = |spans: &[(f64, f64)], lo: f64, hi: f64| {
        let (got, ends) = coverage(spans.to_vec(), lo, hi, 0.03 * (hi - lo));
        ends && got >= 0.85 * (hi - lo)
    };
    let strip_x = verticals.iter().filter(|(x, s)| *x > r - 0.35 * iw && *x < r - pad && full(s, b, t)).map(|(x, _)| *x).fold(f64::NAN, f64::min);
    let strip_y = horizontals
        .iter()
        .filter(|(y, s)| *y < b + 0.3 * ih && *y > b + pad && full(s, l, if strip_x.is_finite() { strip_x } else { r }))
        .map(|(y, _)| *y)
        .fold(f64::NAN, f64::max);
    let mut title_block = None;
    if strip_x.is_finite() {
        title_block = Some([strip_x, b, r, t]);
        r = strip_x - pad;
    }
    if strip_y.is_finite() && !strip_x.is_finite() {
        title_block = Some([l, b, r, strip_y]);
        b = strip_y + pad;
    }
    if !(r > l && t > b) || (!border && title_block.is_none()) {
        return whole;
    }
    SheetFrame { area: [l, b, r, t], title_block, border }
}

/// A reference sheet that mentions a floor in its title but should not be assigned a building
/// level: life safety, occupancy load, code analysis, accessibility guidelines and similar
/// code-compliance documents. These overlay existing floor plans for review but do not
/// contain the architectural geometry that drives the BIM model.
pub fn is_reference_sheet(title: &str) -> bool {
    let up = title.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // Two-word phrases checked as consecutive pairs.
    for pair in words.windows(2) {
        let phrase = format!("{} {}", pair[0], pair[1]);
        if matches!(phrase.as_str(), "LIFE SAFETY" | "OCCUPANCY LOAD" | "CODE ANALYSIS" | "CODE COMPLIANCE") {
            return true;
        }
    }
    false
}

/// A site sheet: civil, landscape and site plans (what is outside the building), by the sheet
/// number's discipline (`C`, `L`, `CS`, `LS`, `V`) or the title's words.
pub fn is_site_sheet(discipline: &str, title: &str) -> bool {
    let d = discipline.trim().to_ascii_uppercase();
    if crate::wordrules::words("sheets.site_disciplines").contains(&d.as_str()) {
        return true;
    }
    let up = title.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| crate::wordrules::words("sheets.site_title_words").contains(w))
}

/// Whether a line read as a sheet's title is a street address or a phone number (Q6582): a
/// title block's firm or project address line (`1234 MAIN ST, SUITE 200`, `(555) 555-0100`)
/// read where the title is. It is no sheet title: nothing files the sheet by it. An address: a
/// street number (1 to 6 digits) first and a street-type word of the rules data
/// (`sheets.address_words`) after the street's name; a phone: ten digits grouped 3, 3, 4.
pub fn is_address_line(text: &str) -> bool {
    let up = text.to_ascii_uppercase();
    let digits: Vec<&str> = up.split(|c: char| !c.is_ascii_digit()).filter(|g| !g.is_empty()).collect();
    if digits.windows(3).any(|w| matches!(w, [a, b, c] if a.len() == 3 && b.len() == 3 && c.len() == 4)) {
        return true;
    }
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let numbered = words.first().is_some_and(|w| w.len() <= 6 && w.chars().all(|c| c.is_ascii_digit()));
    let street = crate::wordrules::words("sheets.address_words");
    numbered && words.iter().skip(2).any(|w| street.contains(w))
}

/// Whether a view's title names a plan of some kind (`ROOF PLAN`, `FIRST FLOOR PLAN`, `RCP`): a
/// word of the rules data's `sheets.plan_view_words`, and none of `sheets.not_plan_view_words`
/// (`KEY PLAN`, `PLAN DETAIL`).
pub fn names_a_plan(title: &str) -> bool {
    let up = title.to_uppercase();
    if crate::sheet_reader::names_no_plan(&up) {
        return false;
    }
    let words = crate::wordrules::words("sheets.plan_view_words");
    up.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w))
}

/// Most views weighed for a sheet's plan scale.
const MAX_SCALE_VIEWS: usize = 500;

/// The scale a sheet's plans print at (sheet inches per foot: 0.125 for `1/8" = 1'-0"`) and the
/// biggest plan view printing it. Where every plan view's region was found: the scale of the
/// sheet's biggest plan view ([`names_a_plan`]), unless the plan views of another scale draw
/// [`OVERVIEW_DRAWN`] times as much of the building or more, each view's area on the sheet over
/// its scale squared (a 1/4" power plan draws the whole floor, the two 1/2" enlarged plans beside
/// it a room each, however many there are and however much of the sheet they take, Q6498; a
/// 1/8" life safety plan in the corner of a 3/8" plan draws the same floor again, Q6854). Else
/// the scale more of its plan views print, then the one whose views cover more of the sheet. A
/// view not to scale or whose note doesn't read has no say. `None` without a plan view at a
/// scale.
pub fn plan_print_scale(views: &[ViewTitle]) -> Option<(f64, &ViewTitle)> {
    // (scale, views, their area, the biggest of them and its area, the building they draw)
    let mut by: Vec<(f64, usize, f64, &ViewTitle, f64, f64)> = Vec::new();
    let mut all_regions = true;
    for v in views.iter().take(MAX_SCALE_VIEWS) {
        let Some(k) = plan_view_scale(v) else { continue };
        all_regions &= v.region.is_some();
        let a = v.region.map_or(0.0, |r| ((r[2] - r[0]) * (r[3] - r[1])).abs()).max(0.0);
        let a = if a.is_finite() { a } else { 0.0 };
        // the building the view draws (square feet, in the sheet's units)
        let drawn = a / (k * k);
        let drawn = if drawn.is_finite() { drawn } else { 0.0 };
        match by.iter_mut().find(|e| (e.0 - k).abs() <= 1e-6 * k) {
            Some(e) => {
                e.1 += 1;
                e.2 += a;
                e.5 += drawn;
                if a > e.4 {
                    e.3 = v;
                    e.4 = a;
                }
            }
            None => by.push((k, 1, a, v, a, drawn)),
        }
    }
    let drawn = |e: &(f64, usize, f64, &ViewTitle, f64, f64)| if all_regions { e.5 } else { 0.0 };
    let most = by.iter().max_by(|a, b| drawn(a).total_cmp(&drawn(b)).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)))?;
    // The scale of the sheet's biggest plan view, unless another scale's views draw far more of
    // the building: a plan drawn again smaller in a corner (a life safety or code plan of the
    // same floor) is an overview of the sheet's plan, never its scale (Q6854: a 3/8" equipment
    // plan's sheet came in at its 1/8" life safety plan's scale, whose region reached a little
    // past its building); an enlarged plan draws a part of the floor however big it is (Q6498).
    let biggest = by.iter().filter(|_| all_regions).max_by(|a, b| a.4.total_cmp(&b.4));
    let pick = match biggest {
        Some(b) if drawn(most) < OVERVIEW_DRAWN * drawn(b) => b,
        _ => most,
    };
    Some((pick.0, pick.3))
}

/// The views of another scale than a sheet's biggest plan view draw at least this many times as
/// much of the building before theirs is the sheet's plans' scale ([`plan_print_scale`]): the
/// same building drawn twice (a plan and its overview) draws about as much at either scale.
const OVERVIEW_DRAWN: f64 = 2.0;

/// The scale a view prints (sheet inches per foot), when it is to scale and its note reads.
fn view_scale(v: &ViewTitle) -> Option<f64> {
    if v.not_to_scale {
        return None;
    }
    v.scale_text.as_deref().and_then(crate::sheet_reader::parse_scale).filter(|k| k.is_finite() && *k > 0.0)
}

/// [`view_scale`] of a plan view ([`names_a_plan`]).
fn plan_view_scale(v: &ViewTitle) -> Option<f64> {
    if names_a_plan(&v.title) { view_scale(v) } else { None }
}

/// The scales a sheet of several scale notes prints (sheet inches per foot): its plans'
/// ([`plan_print_scale`]) and the view that gave it, and every scale its plan views print and its
/// other views (elevations, sections, details, key plans) print, each once.
#[derive(Clone, Debug)]
pub struct SheetScales {
    pub plans: f64,
    pub view: ViewTitle,
    pub plan_views: Vec<f64>,
    pub other_views: Vec<f64>,
    /// Every plan view's block on the sheet was found, so `plans` is its biggest plan view's
    /// scale (or the one whose views draw far more of the building), never a guess by count: a
    /// reading at another plan view's scale is that view's, not the sheet's plans' (Q6854).
    pub weighed: bool,
}

impl SheetScales {
    /// Whether one of the sheet's plan views (`plans: true`) or its other views prints `k` sheet
    /// inches per foot, within `tolerance` (relative).
    pub fn prints(&self, k: f64, plans: bool, tolerance: f64) -> bool {
        let list = if plans { &self.plan_views } else { &self.other_views };
        k.is_finite() && k > 0.0 && list.iter().any(|s| (s / k - 1.0).abs() <= tolerance)
    }
}

/// [`plan_print_scale`] of a drawing of one sheet, read only when the sheet prints more than one
/// scale note (with one, the sheet's note is its plans'): the scale and the view (cloned).
pub fn sheet_plan_print_scale(d: &Drawing) -> Option<(f64, ViewTitle)> {
    sheet_scales(d).map(|s| (s.plans, s.view))
}

/// [`SheetScales`] of a drawing of one sheet, read only when the sheet prints more than one scale
/// note (with one, the sheet's note is its plans'), and only with a plan view at a scale.
pub fn sheet_scales(d: &Drawing) -> Option<SheetScales> {
    let t = texts(d);
    // By the notes' lettering (a note the scale reader can't read is another scale all the same).
    let mut seen: Vec<String> = Vec::new();
    for note in t.iter().filter(|x| is_scale_line(x)).map(|x| scale_text(&x.value).to_ascii_uppercase().replace(char::is_whitespace, "")) {
        if !note.is_empty() && !seen.contains(&note) {
            seen.push(note);
        }
        if seen.len() > 1 {
            break;
        }
    }
    if seen.len() < 2 {
        return None;
    }
    let views = view_titles(d, &t);
    let (plans, view) = plan_print_scale(&views).map(|(k, v)| (k, v.clone()))?;
    let (mut plan_views, mut other_views): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    for v in views.iter().take(MAX_SCALE_VIEWS) {
        let (Some(k), list) = (view_scale(v), if names_a_plan(&v.title) { &mut plan_views } else { &mut other_views }) else { continue };
        if !list.iter().any(|x| (x - k).abs() <= 1e-6 * k) {
            list.push(k);
        }
    }
    let weighed = views.iter().take(MAX_SCALE_VIEWS).filter(|v| plan_view_scale(v).is_some()).all(|v| v.region.is_some());
    Some(SheetScales { plans, view, plan_views, other_views, weighed })
}

/// The title of a view that is no plan (a detail, a section, an elevation) printing `k` sheet
/// inches per foot, when only such views print it on a drawing of one sheet: every scale note
/// giving `k` (within `tolerance`, relative) stands under a view title that says it is no plan
/// (a word of `sheets.not_plan_view_words`, [`crate::sheet_reader::names_no_plan`]); none
/// stands alone (in the title block, under no title) or under any other title. A title that names
/// neither may be the plan's (`PLUMBING 1ST FLOOR - SANITARY`, `LOW VOLTAGE - 3RD FLOOR` title
/// plans with no PLAN in them). `None` otherwise: the reading may be the plans' (Q6518: a
/// ceiling plan whose own note didn't read came in at its three details' 3" = 1'-0").
pub fn only_other_views_print(d: &Drawing, k: f64, tolerance: f64) -> Option<String> {
    if !(k.is_finite() && k > 0.0) {
        return None;
    }
    let t = texts(d);
    let (_, notes) = views_and_notes(d, &t);
    let giving: Vec<&ScaleNote> = notes.iter().filter(|n| n.scale.is_some_and(|s| (s / k - 1.0).abs() <= tolerance)).collect();
    if giving.iter().any(|n| n.view.as_deref().is_none_or(|v| !crate::sheet_reader::names_no_plan(v))) {
        return None;
    }
    giving.first().and_then(|n| n.view.clone())
}

/// The sheet and its views.
pub fn read_sheet_facts(d: &Drawing) -> SheetFacts {
    let t = texts(d);
    SheetFacts { sheet: identify_sheet_in(&t, &ocr_lettering(d)), views: view_titles(d, &t) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, HAlign, Line, Space, Text, VAlign};
    use cadaddy_geom::Vec3;

    /// Q6881: the OCR's readings the PDF import kept for review (a lone letter misread off a
    /// hatch or a corner) are no mark; the same letter on a drawing layer is one. (The sheet's
    /// texts keep them: a scale reader weighs an unsure dimension figure too.)
    #[test]
    fn ocr_readings_kept_for_review_are_no_marks() {
        let mut d = Drawing::default();
        for (layer, x) in [("TEXT", 10.0), (cadaddy_io::pdf_read::OCR_REVIEW_LAYER, 50.0)] {
            let t = Text {
                insert: Vec3::new(x, 10.0, 0.0),
                align_pt: None,
                height: 3.0,
                value: "J".into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::default(),
                valign: VAlign::default(),
            };
            d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, EntityKind::Text(t)).ok();
        }
        let at = |v: Vec<TextItem>| v.into_iter().map(|t| (t.value, t.at.x)).collect::<Vec<_>>();
        assert_eq!(at(mark_texts(&d)), [("J".to_string(), 10.0)]);
        assert_eq!(at(texts_with_tags(&d)).len(), 2);
    }

    /// Q6582: a title block's address or phone line read as the title is no sheet title; a
    /// sheet title with numbers in it (a level, a building, a sheet count) is one.
    #[test]
    fn an_address_or_phone_line_is_no_sheet_title() {
        for line in
            ["1234 Sample Avenue, Suite 200", "88 N. Example Rd.", "(555) 555-0100", "TEL 555.555.0199  FAX 555.555.0198", "4500 W Made Up Blvd"]
        {
            assert!(is_address_line(line), "{line}");
        }
        for title in [
            "FLOOR PLAN",
            "2ND FLOOR PLAN",
            "LEVEL 3 POWER PLAN",
            "BUILDING 2 - ROOF PLAN",
            "ROOF TRUSS FRAMING PLAN",
            "100 SERIES DETAILS",
            "1/4\" = 1'-0\"",
        ] {
            assert!(!is_address_line(title), "{title}");
        }
    }

    fn view(title: &str, scale: Option<&str>, area: f64) -> ViewTitle {
        ViewTitle {
            number: None,
            title: title.into(),
            scale_text: scale.map(str::to_string),
            not_to_scale: false,
            at: [0.0, 0.0],
            region: (area > 0.0).then_some([0.0, 0.0, area, 1.0]),
        }
    }

    /// Q6396: a sheet's plans print the scale of its plan views (a detail's or an elevation's note
    /// is none of theirs, nor a key plan's) that draw the most of the building (Q6498), the bigger
    /// between scales that draw as much.
    #[test]
    fn a_sheets_plans_print_the_scale_of_its_plan_views() {
        let roof = [
            view("ROOF PLAN", Some("1/8\" = 1'-0\""), 900.0),
            view("ELEVATION - EQUIPMENT SCREEN", Some("1/2\" = 1'-0\""), 200.0),
            view("KEY PLAN", Some("1\" = 100'-0\""), 10.0),
            view("PLAN DETAIL", Some("1 1/2\" = 1'-0\""), 30.0),
        ];
        let (k, v) = plan_print_scale(&roof).expect("a plan at a scale");
        assert_eq!((k, v.title.as_str()), (0.125, "ROOF PLAN"));
        // Q6498: a floor's plan at 1/4" with two enlarged plans at 1/2" beside it prints 1/4", the
        // scale of the plan that draws the floor, even where the two take more of the sheet.
        let enlarged = [
            view("ENLARGED PLAN - ROOM A", Some("1/2\" = 1'-0\""), 50.0),
            view("ENLARGED PLAN - ROOM B", Some("1/2\" = 1'-0\""), 60.0),
            view("PARTIAL FLOOR PLAN", Some("1/4\" = 1'-0\""), 500.0),
            view("SECTION", Some("3/4\" = 1'-0\""), 80.0),
        ];
        assert_eq!(plan_print_scale(&enlarged).map(|(k, v)| (k, v.title.clone())), Some((0.25, "PARTIAL FLOOR PLAN".to_string())));
        let big_enlarged = [
            view("POWER PLAN", Some("1/4\" = 1'-0\""), 400.0),
            view("ENLARGED KITCHEN PLAN", Some("1/2\" = 1'-0\""), 300.0),
            view("ENLARGED RESTROOM PLAN", Some("1/2\" = 1'-0\""), 250.0),
        ];
        assert_eq!(plan_print_scale(&big_enlarged).map(|(k, v)| (k, v.title.clone())), Some((0.25, "POWER PLAN".to_string())));
        // A sheet of enlarged plans only (each a room) prints theirs; with no view's region found,
        // the scale more of them print.
        let rooms = [view("ENLARGED PLAN - ROOM A", Some("1/2\" = 1'-0\""), 50.0), view("ENLARGED PLAN - ROOM B", Some("1/2\" = 1'-0\""), 60.0)];
        assert_eq!(plan_print_scale(&rooms).map(|(k, _)| k), Some(0.5));
        let no_regions = [
            view("ENLARGED PLAN - ROOM A", Some("1/2\" = 1'-0\""), 0.0),
            view("ENLARGED PLAN - ROOM B", Some("1/2\" = 1'-0\""), 0.0),
            view("PARTIAL FLOOR PLAN", Some("1/4\" = 1'-0\""), 0.0),
        ];
        assert_eq!(plan_print_scale(&no_regions).map(|(k, _)| k), Some(0.5));
        // As often: the bigger.
        let tie = [view("FLOOR PLAN", Some("1/4\" = 1'-0\""), 500.0), view("ENLARGED PLAN", Some("1/2\" = 1'-0\""), 300.0)];
        assert_eq!(plan_print_scale(&tie).map(|(k, _)| k), Some(0.25));
        // Q6854: a 3/8" plan with its floor drawn again at 1/8" in a corner (a life safety plan,
        // its block reaching a little past the building) prints 3/8": the overview draws about as
        // much of the building, not twice as much.
        let overview = [
            view("EQUIPMENT PLAN", Some("3/8\" = 1'-0\""), 1000.0),
            view("LIFE SAFETY PLAN", Some("1/8\" = 1'-0\""), 170.0),
            view("ENLARGED COOLER PLAN", Some("1/2\" = 1'-0\""), 240.0),
        ];
        assert_eq!(plan_print_scale(&overview).map(|(k, v)| (k, v.title.clone())), Some((0.375, "EQUIPMENT PLAN".to_string())));
        // None to scale, or none a plan: nothing.
        let mut nts = view("FLOOR PLAN", None, 100.0);
        nts.not_to_scale = true;
        assert!(plan_print_scale(&[nts, view("ELEVATION", Some("1/4\" = 1'-0\""), 10.0)]).is_none());
        assert!(names_a_plan("Upper Level and Canopy Plan") && names_a_plan("RCP - LEVEL 2") && !names_a_plan("Planting Notes"));
    }

    /// A sheet that prints one scale note is never weighed (its note is its plans').
    #[test]
    fn a_sheet_of_one_scale_is_not_weighed() {
        let mut d = Drawing::default();
        text(&mut d, "ROOF PLAN", 0.0, 2.0, 0.25);
        text(&mut d, "1/8\" = 1'-0\"", 0.0, 1.6, 0.12);
        assert!(sheet_plan_print_scale(&d).is_none());
        text(&mut d, "ELEVATION", 10.0, 2.0, 0.25);
        text(&mut d, "1/2\" = 1'-0\"", 10.0, 1.6, 0.12);
        assert_eq!(sheet_plan_print_scale(&d).map(|(k, v)| (k, v.title)), Some((0.125, "ROOF PLAN".to_string())));
        // What its plan views and its other views print (Q6498: a reading at the elevation's
        // scale is no plan's; one at the roof plan's is).
        let sc = sheet_scales(&d).expect("two scales");
        assert_eq!((sc.plan_views.clone(), sc.other_views.clone()), (vec![0.125], vec![0.5]));
        assert!(sc.prints(0.5, false, 0.02) && !sc.prints(0.5, true, 0.02) && sc.prints(0.126, true, 0.02));
        assert!(!sc.prints(f64::NAN, true, 0.02) && !sc.prints(0.0, false, 0.02));
    }

    /// Q6518: a plan's note read twice (the page's text, and its lettering read only up to the
    /// gap of its "=") is the plan's scale whichever reading comes first; the details' note
    /// beside it is theirs.
    #[test]
    fn a_plans_note_read_twice_is_its_scale_whichever_reading_comes_first() {
        for cut_first in [true, false] {
            let mut d = Drawing::default();
            text(&mut d, "CEILING PLAN", 0.0, 2.0, 0.25);
            // the page's text at its letters' height (its title out of its reach), the reading of
            // its strokes at their em, cut at the "="
            let (full, cut) = (("SCALE: 1/4\" = 1'-0\"", 0.086), ("SCALE: 1/4\"", 0.12));
            let (a, b) = if cut_first { (cut, full) } else { (full, cut) };
            text(&mut d, a.0, 0.0, 1.6, a.1);
            text(&mut d, b.0, 0.0, 1.6, b.1);
            for x in [20.0, 30.0] {
                text(&mut d, "CEILING DETAIL", x, 2.0, 0.25);
                text(&mut d, "SCALE: 3\" = 1'-0\"", x, 1.6, 0.12);
            }
            let sc = sheet_scales(&d).unwrap_or_else(|| panic!("the plan prints its scale (cut reading first: {cut_first})"));
            assert_eq!((sc.plans, sc.view.title.as_str()), (0.25, "CEILING PLAN"), "cut reading first: {cut_first}");
            assert_eq!((sc.plan_views.clone(), sc.other_views.clone()), (vec![0.25], vec![3.0]));
            // the 1/4" is the plan's, 3" only the details'
            assert_eq!(only_other_views_print(&d, 0.25, 0.02), None);
            assert_eq!(only_other_views_print(&d, 3.0, 0.02).as_deref(), Some("CEILING DETAIL"));
        }
    }

    /// Q6518: a scale only the sheet's details print (each of its notes under a detail's title)
    /// is theirs; one that also stands alone (the title block's) or under a plan's title is not.
    #[test]
    fn a_scale_only_details_print_is_theirs() {
        let details = |d: &mut Drawing| {
            for x in [20.0, 30.0, 40.0] {
                text(d, "CEILING DETAIL", x, 2.0, 0.25);
                text(d, "SCALE: 3\" = 1'-0\"", x, 1.6, 0.12);
            }
        };
        // the plan's title over no note of its own
        let mut d = Drawing::default();
        text(&mut d, "CEILING PLAN", 0.0, 2.0, 0.25);
        details(&mut d);
        assert_eq!(only_other_views_print(&d, 3.0, 0.02).as_deref(), Some("CEILING DETAIL"));
        assert_eq!(only_other_views_print(&d, 0.25, 0.02), None, "nothing prints 1/4\"");
        assert_eq!(only_other_views_print(&d, f64::NAN, 0.02), None);
        // the same note in the title block (under no title): the sheet's, not only the details'
        let mut alone = d.clone();
        text(&mut alone, "SCALE: 3\" = 1'-0\"", 80.0, 0.5, 0.12);
        assert_eq!(only_other_views_print(&alone, 3.0, 0.02), None);
        // a view titled with no word of either (a trade's plan of a floor titled by its trade and
        // floor): it may be the plan's
        let mut untold = d.clone();
        text(&mut untold, "PLUMBING 1ST FLOOR - SANITARY", 60.0, 2.0, 0.25);
        text(&mut untold, "SCALE: 3\" = 1'-0\"", 60.0, 1.6, 0.12);
        assert_eq!(only_other_views_print(&untold, 3.0, 0.02), None);
        // a plan view printing it: the plans'
        let mut plan = Drawing::default();
        text(&mut plan, "ENLARGED PLAN", 0.0, 2.0, 0.25);
        text(&mut plan, "SCALE: 3\" = 1'-0\"", 0.0, 1.6, 0.12);
        details(&mut plan);
        assert_eq!(only_other_views_print(&plan, 3.0, 0.02), None);
    }

    #[test]
    fn a_trades_sub_discipline_sheet_is_that_trades() {
        // Power, lighting and HVAC sheets are E and M sheets; fire alarm and life safety keep
        // their own designators; the letters as printed still check as a set's prefix.
        let got: Vec<String> =
            ["EP101", "EL101", "MH102", "PL103", "AS112", "E-101", "FA101", "LS-1", "SL111"].iter().map(|n| discipline_of(n)).collect();
        assert_eq!(got, ["E", "E", "M", "P", "A", "E", "FA", "LS", "SL"]);
        assert_eq!(designator_letters("EP101"), "EP");
        assert!(designator_prefix("EP101") && !designator_prefix("RTU-1"));
    }

    fn add(d: &mut Drawing, kind: EntityKind) {
        let _ = d.add(&Space::Model, Common { layer: "0".into(), ..Common::default() }, kind);
    }
    fn text(d: &mut Drawing, s: &str, x: f64, y: f64, h: f64) {
        let p = Vec3::new(x, y, 0.0);
        add(
            d,
            EntityKind::Text(Text {
                insert: p,
                align_pt: None,
                height: h,
                value: s.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::Left,
                valign: VAlign::Baseline,
            }),
        );
    }
    #[test]
    fn a_symbols_visible_tag_is_read_with_the_sheets_text() {
        // A PDF import keeps a one-line's feeder tag as its symbol's attribute.
        let mut d = Drawing::default();
        text(&mut d, "FEEDER SCHEDULE", 0.0, 10.0, 0.1);
        let lettering = |v: &str, x: f64| Text {
            insert: Vec3::new(x, 5.0, 0.0),
            align_pt: None,
            height: 0.1,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        };
        let attrib = |v: &str, x: f64, invisible: bool| cadaddy_doc::Attrib {
            tag: "TAG".into(),
            text: lettering(v, x),
            invisible,
            constant: false,
            prompt: String::new(),
            props: Default::default(),
            multiline: None,
            modes: Default::default(),
        };
        add(
            &mut d,
            EntityKind::Insert(cadaddy_doc::Insert {
                block: "SYM".into(),
                insert: Vec3::new(1.0, 5.0, 0.0),
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs: vec![attrib("SE-1", 1.0, false), attrib("HIDDEN", 2.0, true)],
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            }),
        );
        let plain: Vec<String> = texts(&d).into_iter().map(|t| t.value).collect();
        assert_eq!(plain, ["FEEDER SCHEDULE"]);
        let all: Vec<String> = texts_with_tags(&d).into_iter().map(|t| t.value).collect();
        assert_eq!(all, ["FEEDER SCHEDULE", "SE-1"], "the visible tag, not the hidden one");
    }

    fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
        add(d, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
    }
    /// A plan's worth of linework: a box with rooms (walls both ways every 40 units) inside.
    fn plan(d: &mut Drawing, x0: f64, y0: f64, w: f64, h: f64) {
        line(d, (x0, y0), (x0 + w, y0));
        line(d, (x0 + w, y0), (x0 + w, y0 + h));
        line(d, (x0 + w, y0 + h), (x0, y0 + h));
        line(d, (x0, y0 + h), (x0, y0));
        let mut x = x0 + 40.0;
        while x < x0 + w {
            line(d, (x, y0), (x, y0 + h));
            x += 40.0;
        }
        let mut y = y0 + 40.0;
        while y < y0 + h {
            line(d, (x0, y), (x0 + w, y));
            y += 40.0;
        }
    }

    /// A made-up 42x30 sheet: border, title block, one enlarged plan with tagged devices, one
    /// detail; lettering at the sizes a plotted sheet uses.
    fn sheet() -> Drawing {
        let mut d = Drawing::default();
        // border and title-block rule (span the sheet: not a view)
        line(&mut d, (0.0, 0.0), (2016.0, 0.0));
        line(&mut d, (2016.0, 0.0), (2016.0, 1440.0));
        line(&mut d, (2016.0, 1440.0), (0.0, 1440.0));
        line(&mut d, (0.0, 1440.0), (0.0, 0.0));
        line(&mut d, (1860.0, 0.0), (1860.0, 1440.0));
        text(&mut d, "DRAWING TITLE:", 1879.0, 131.0, 4.6);
        text(&mut d, "POWER ENLARGED", 1879.0, 116.0, 6.0);
        text(&mut d, "PLANS", 1879.0, 106.0, 6.0);
        text(&mut d, "Q-7", 1900.0, 40.0, 18.0);
        // view 1: enlarged plan
        plan(&mut d, 100.0, 90.0, 600.0, 420.0);
        text(&mut d, "1", 93.0, 63.0, 7.4);
        text(&mut d, "POWER - LEVEL 1 - LOBBY", 113.0, 71.0, 7.4);
        text(&mut d, "SCALE:  1/4\" = 1'-0\"", 113.0, 62.0, 4.6);
        // devices: 3 type-A fixtures (tag over circuit), 2 OS, 1 EF beside its circuit, 4 receptacles
        for (i, x) in [200.0, 300.0, 400.0].iter().enumerate() {
            text(&mut d, "A", *x, 500.0, 4.6);
            text(&mut d, &format!("A-1,{}", ["a", "b", "c"].get(i).copied().unwrap_or("a")), *x, 491.0, 4.6);
        }
        text(&mut d, "OS", 250.0, 400.0, 4.6);
        text(&mut d, "OS", 350.0, 400.0, 4.6);
        text(&mut d, "EF", 450.0, 300.0, 4.6);
        text(&mut d, "A-3", 465.0, 300.0, 4.6);
        for (k, x) in [150.0, 250.0, 350.0, 550.0].iter().enumerate() {
            text(&mut d, &format!("B-{}", k + 1), *x, 200.0, 4.6);
        }
        text(&mut d, "TYP", 600.0, 200.0, 4.6);
        // view 2: a detail, not to scale
        plan(&mut d, 900.0, 600.0, 200.0, 200.0);
        text(&mut d, "2", 893.0, 573.0, 7.4);
        text(&mut d, "DAMPER DETAIL", 913.0, 581.0, 7.4);
        text(&mut d, "SCALE: NOT TO SCALE", 913.0, 572.0, 4.6);
        d
    }

    #[test]
    fn title_block_names_the_sheet_and_its_discipline() {
        let d = sheet();
        let s = identify_sheet(&texts(&d)).expect("title block");
        assert_eq!(
            (s.number.as_str(), s.title.as_str(), s.discipline.as_str(), s.source.as_str()),
            ("Q-7", "POWER ENLARGED PLANS", "Q", "title_block")
        );
    }

    /// Every text of `d` as read by the OCR (a title block lettered in strokes).
    fn stroked_label(d: &Drawing) -> HashSet<(i64, i64)> {
        d.model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Text(t) => Some(spot(t.insert.xy())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_sheet_name_label_names_the_sheet_too() {
        // Q6905: a title block labelled SHEET NAME (its number under SHEET NUMBER below): the
        // lines under the label are the title, as under DRAWING TITLE.
        let mut d = Drawing::default();
        for i in 0..20 {
            text(&mut d, "NOTE", 10.0, f64::from(i) * 10.0, 4.0);
        }
        text(&mut d, "SHEET NAME:", 900.0, 92.0, 4.0);
        text(&mut d, "MECHANICAL", 902.0, 82.0, 5.6);
        text(&mut d, "PLAN", 902.0, 75.0, 5.6);
        text(&mut d, "SHEET NUMBER:", 900.0, 50.0, 4.0);
        text(&mut d, "Q1.0", 905.0, 30.0, 14.0);
        let s = identify_sheet(&texts(&d)).expect("title block");
        // the number as the title block's number label gives it; the title a looser read
        assert_eq!((s.number.as_str(), s.title.as_str(), s.source.as_str(), s.loose), ("Q1.0", "MECHANICAL PLAN", "number_label", true));
        assert!(ocr_lettering(&d).is_empty(), "lettered in text");
        // the lines centred in the cell under a label at its left, the first further below it
        // than the lines stand apart; a note in the next cell over is no line of it
        let mut d = Drawing::default();
        for i in 0..20 {
            text(&mut d, "NOTE", 10.0, f64::from(i) * 10.0, 4.0);
        }
        text(&mut d, "SHEET TITLE", 900.0, 100.0, 3.0);
        text(&mut d, "SANITARY WASTE AND", 906.0, 80.0, 6.0);
        text(&mut d, "VENT PLAN", 920.0, 71.0, 6.0);
        text(&mut d, "PROJECT NO. 12", 1000.0, 76.0, 6.0);
        text(&mut d, "SHEET NUMBER", 900.0, 50.0, 3.0);
        text(&mut d, "Q1.3", 905.0, 30.0, 14.0);
        // read back off strokes, its lines' spacing kept, none of its alignment
        let s = identify_sheet_in(&texts(&d), &stroked_label(&d)).expect("title block");
        assert_eq!((s.number.as_str(), s.title.as_str()), ("Q1.3", "SANITARY WASTE AND VENT PLAN"));
        // lettered in text: the plain rules (the sheet reader reads such a title)
        let s = identify_sheet_in(&texts(&d), &HashSet::new()).expect("title block");
        assert_eq!((s.number.as_str(), s.title.as_str()), ("Q1.3", ""));
        // two pieces on one baseline run on as one line
        let mut d = Drawing::default();
        for i in 0..20 {
            text(&mut d, "NOTE", 10.0, f64::from(i) * 10.0, 4.0);
        }
        text(&mut d, "SHEET NAME:", 900.0, 100.0, 3.0);
        text(&mut d, "DETAILS", 931.0, 78.0, 6.0);
        text(&mut d, "TYPICAL", 902.0, 78.0, 6.0);
        text(&mut d, "SHEET NUMBER:", 900.0, 50.0, 3.0);
        text(&mut d, "Q5.1", 905.0, 30.0, 14.0);
        let s = identify_sheet_in(&texts(&d), &stroked_label(&d)).expect("title block");
        assert_eq!(s.title, "TYPICAL DETAILS");
    }

    #[test]
    fn without_a_label_the_largest_sheet_number_wins() {
        let mut d = Drawing::default();
        for i in 0..20 {
            text(&mut d, "NOTE", 10.0, f64::from(i) * 10.0, 4.0);
        }
        text(&mut d, "B-12", 500.0, 10.0, 4.0); // small: a circuit-like label, not the sheet
        text(&mut d, "M2.01", 900.0, 10.0, 16.0);
        let s = identify_sheet(&texts(&d)).expect("number");
        assert_eq!((s.number.as_str(), s.discipline.as_str(), s.source.as_str()), ("M2.01", "M", "largest_number"));
    }

    #[test]
    fn a_number_read_with_marks_at_its_ends_is_still_the_number() {
        // lettering read off the page (outlines, strokes) can carry a box edge or a speck
        let mut d = Drawing::default();
        for i in 0..20 {
            text(&mut d, "NOTE", 10.0, f64::from(i) * 10.0, 4.0);
        }
        text(&mut d, ".)M2.01", 900.0, 10.0, 16.0);
        let s = identify_sheet(&texts(&d)).expect("number");
        assert_eq!((s.number.as_str(), s.discipline.as_str()), ("M2.01", "M"));
        let c = number_candidates(&d, &texts(&d));
        assert_eq!(c.iter().map(|c| c.value.as_str()).collect::<Vec<_>>(), ["M2.01"]);
        assert_eq!((number_text("# XA411 "), number_text("(A)"), number_text("..."), number_text("")), ("XA411", "A", "", ""));
    }

    /// Q6755: a riser diagram above its sheet's plan, titled on an underline with no scale line
    /// (drawn to no scale): a diagram view whose region is its own linework, not the plan's under
    /// its title nor the view above it whose title (also with no scale line) stands over it. A
    /// note naming the riser diagram in the sheet's usual lettering is no title.
    #[test]
    fn a_riser_diagram_titled_on_an_underline_with_no_scale_line_is_a_diagram_view() {
        let mut d = bordered();
        // The plan, titled over its scale line.
        plan(&mut d, 200.0, 140.0, 600.0, 300.0);
        text(&mut d, "LEVEL 1 PLUMBING PLAN", 200.0, 110.0, 7.4);
        text(&mut d, "SCALE: 1/4\" = 1'-0\"", 200.0, 100.0, 4.6);
        // The riser diagram above it, titled on an underline, no scale line.
        plan(&mut d, 260.0, 560.0, 400.0, 200.0);
        text(&mut d, "WASTE AND VENT RISER DIAGRAM", 200.0, 520.0, 7.4);
        line(&mut d, (195.0, 518.0), (900.0, 518.0));
        // The view above it (an enlarged plan titled on its underline alone).
        plan(&mut d, 220.0, 900.0, 300.0, 200.0);
        text(&mut d, "ENLARGED TOILET ROOM PLAN", 200.0, 860.0, 7.4);
        line(&mut d, (195.0, 858.0), (600.0, 858.0));
        // Notes in the sheet's usual lettering, one naming the riser diagram.
        for (k, note) in ["1. SEE RISER DIAGRAM FOR SIZES.", "2. VENT THROUGH ROOF.", "3. CLEANOUT AT BASE.", "4. TRAP PRIMER."].iter().enumerate() {
            text(&mut d, note, 1500.0, 1200.0 - 10.0 * k as f64, 4.6);
        }
        let got = diagram_titles(&d, &texts(&d));
        assert_eq!(got.len(), 1, "{got:?}");
        let riser = &got[0];
        assert_eq!(riser.title, "WASTE AND VENT RISER DIAGRAM");
        let r = riser.region.expect("region");
        assert!(r[0] <= 260.0 && r[2] >= 660.0 && r[1] <= 560.0 && r[3] >= 760.0, "the riser's linework: {r:?}");
        assert!(r[1] > 440.0 && r[3] < 900.0, "neither the plan under its title nor the view above it: {r:?}");
        // The plan's title has its scale line: a view of its own, not a diagram.
        assert!(view_titles(&d, &texts(&d)).iter().any(|v| v.title == "LEVEL 1 PLUMBING PLAN"));
    }

    /// Q6896: a waste and vent plan whose title stands left of the building, at its lower
    /// corner, its sewer running on down past the title to a box outside; under it the sheet's
    /// riser diagram (NOT TO SCALE, on its underline), one branch of which stands apart, past the
    /// title's span. The plan's title has its block, the plan view is the plan alone (not grown
    /// over the diagram), and the diagram's region takes its far branch.
    #[test]
    fn a_plan_titled_beside_its_lower_corner_is_its_view_and_never_grows_over_the_riser_diagram() {
        let mut d = bordered();
        // The plan: the building, and its sewer down past the title to a box.
        plan(&mut d, 260.0, 600.0, 640.0, 460.0);
        line(&mut d, (600.0, 600.0), (600.0, 430.0));
        plan(&mut d, 560.0, 380.0, 80.0, 50.0);
        text(&mut d, "WASTE AND VENT PLAN", 200.0, 560.0, 7.4);
        text(&mut d, "SCALE: 1/2\" = 1'-0\"", 200.0, 550.0, 4.6);
        // The riser diagram under it: its trunk with a pipe out to the right, a branch apart.
        plan(&mut d, 300.0, 200.0, 200.0, 200.0);
        line(&mut d, (500.0, 300.0), (700.0, 340.0));
        plan(&mut d, 650.0, 120.0, 120.0, 100.0);
        text(&mut d, "WASTE AND VENT RISER DIAGRAM", 200.0, 110.0, 7.4);
        text(&mut d, "NOT TO SCALE", 200.0, 100.0, 4.6);
        line(&mut d, (195.0, 108.0), (560.0, 108.0));
        for (k, note) in ["1. SEE CIVIL FOR CONTINUATION.", "2. VENT THROUGH ROOF.", "3. CLEANOUT AT BASE.", "4. TRAP PRIMER."].iter().enumerate() {
            text(&mut d, note, 1500.0, 1200.0 - 10.0 * k as f64, 4.6);
        }
        let tx = texts(&d);
        let views = view_titles(&d, &tx);
        let plan_view = views.iter().find(|v| v.title == "WASTE AND VENT PLAN").expect("the plan's title");
        let r = plan_view.region.expect("the plan's block (its title beside it, not under it)");
        assert!(r[0] <= 260.0 && r[2] >= 900.0 && r[3] >= 1060.0 && r[1] >= 370.0, "{r:?}");
        let (v, rect) = crate::sheet_reader::floor_plan_view_in(&d, None).expect("the sheet's plan view");
        assert_eq!(v.title, "WASTE AND VENT PLAN");
        assert!(rect[1] >= 370.0 && rect[0] >= 250.0, "the plan alone, not grown over the riser diagram: {rect:?}");
        let diagrams = diagram_titles(&d, &tx);
        let riser = diagrams.iter().find(|v| v.title == "WASTE AND VENT RISER DIAGRAM").expect("the riser diagram");
        let g = riser.region.expect("its region");
        assert!(g[0] <= 300.0 && g[2] >= 770.0 && g[1] <= 125.0 && g[3] < 560.0, "trunk and far branch, under the plan's title: {g:?}");
    }

    #[test]
    fn view_titles_carry_number_scale_and_region() {
        let d = sheet();
        let v = view_titles(&d, &texts(&d));
        assert_eq!(v.len(), 2, "{v:?}");
        let lobby = v.iter().find(|x| x.number.as_deref() == Some("1")).expect("view 1");
        assert_eq!(lobby.title, "POWER - LEVEL 1 - LOBBY");
        assert_eq!(lobby.scale_text.as_deref(), Some("1/4\" = 1'-0\""));
        assert!(!lobby.not_to_scale);
        let r = lobby.region.expect("region");
        assert!(r[0] <= 100.0 && r[2] >= 700.0 && r[1] <= 90.0 && r[3] >= 510.0 && r[2] < 900.0, "{r:?}");
        let det = v.iter().find(|x| x.number.as_deref() == Some("2")).expect("view 2");
        assert!(det.not_to_scale && det.scale_text.is_none());
        let r2 = det.region.expect("detail region");
        assert!(r2[0] >= 850.0 && r2[2] <= 1110.0 && r2[3] >= 800.0 && r2[1] >= 550.0, "{r2:?}");
    }

    /// Q6854: a sheet whose plan stands far over its boxed title (bollards and dimension strings
    /// between), with a 1/2" enlarged plan and a 1/8" overview of the floor beside it: the plan's
    /// title takes the block above it that no other view has (not its own box), and the sheet's
    /// plans print its 3/8".
    #[test]
    fn a_plan_far_over_its_title_is_its_view_and_gives_the_sheets_scale() {
        let mut d = bordered();
        // the plan, 180 units over its title (24 title heights), bollards between
        plan(&mut d, 600.0, 300.0, 700.0, 500.0);
        for x in [700.0, 900.0, 1100.0] {
            line(&mut d, (x, 200.0), (x + 10.0, 200.0));
            line(&mut d, (x + 10.0, 200.0), (x + 10.0, 210.0));
            line(&mut d, (x + 10.0, 210.0), (x, 210.0));
            line(&mut d, (x, 210.0), (x, 200.0));
        }
        text(&mut d, "EQUIPMENT PLAN", 900.0, 120.0, 7.4);
        text(&mut d, "SCALE: 3/8\" = 1'-0\"", 900.0, 111.0, 4.6);
        // its title boxed with its graphic scale: a block of its own holding the title, ten title
        // heights tall, no view
        line(&mut d, (860.0, 90.0), (1060.0, 90.0));
        line(&mut d, (1060.0, 90.0), (1060.0, 165.0));
        line(&mut d, (1060.0, 165.0), (860.0, 165.0));
        line(&mut d, (860.0, 165.0), (860.0, 90.0));
        text(&mut d, "0", 1000.0, 95.0, 3.0);
        text(&mut d, "8'", 1040.0, 95.0, 3.0);
        // the enlarged plan, its block right over its title
        plan(&mut d, 100.0, 300.0, 200.0, 200.0);
        text(&mut d, "ENLARGED COOLER PLAN", 100.0, 270.0, 7.4);
        text(&mut d, "SCALE: 1/2\" = 1'-0\"", 100.0, 261.0, 4.6);
        // the floor again at 1/8", its block a little past a third of the plan's each way
        plan(&mut d, 100.0, 1050.0, 260.0, 180.0);
        text(&mut d, "LIFE SAFETY PLAN", 100.0, 1020.0, 7.4);
        text(&mut d, "SCALE: 1/8\" = 1'-0\"", 100.0, 1011.0, 4.6);
        let v = view_titles(&d, &texts(&d));
        let region = |t: &str| v.iter().find(|x| x.title == t).and_then(|x| x.region);
        let r = region("EQUIPMENT PLAN").expect("the plan's block");
        assert!(r[0] <= 600.0 && r[2] >= 1300.0 && r[1] <= 300.0 && r[1] > 250.0 && r[3] >= 800.0, "{r:?}");
        let cooler = region("ENLARGED COOLER PLAN").expect("the enlarged plan's block");
        assert!(cooler[2] <= 310.0 && cooler[3] <= 510.0, "{cooler:?}");
        assert_eq!(sheet_plan_print_scale(&d).map(|(k, v)| (k, v.title)), Some((0.375, "EQUIPMENT PLAN".to_string())));
        let sc = sheet_scales(&d).expect("three scales");
        assert!(sc.weighed);
    }

    /// A made-up 42x30 sheet's border (spans the sheet: not a view).
    fn bordered() -> Drawing {
        let mut d = Drawing::default();
        line(&mut d, (0.0, 0.0), (2016.0, 0.0));
        line(&mut d, (2016.0, 0.0), (2016.0, 1440.0));
        line(&mut d, (2016.0, 1440.0), (0.0, 1440.0));
        line(&mut d, (0.0, 1440.0), (0.0, 0.0));
        d
    }

    /// A view titled on a title bar: its number bubble and title stand on a long rule (here a
    /// thin filled strip), the scale note under the rule at its far end beside a graphic scale.
    fn bar_view(d: &mut Drawing, x: f64, y: f64, number: &str, title: &str, scale: &str) {
        plan(d, x, y + 40.0, 360.0, 240.0);
        add(
            d,
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: [(x, y), (x + 300.0, y), (x + 300.0, y + 1.2), (x, y + 1.2)]
                    .iter()
                    .map(|&(a, b)| cadaddy_geom::PolyVertex { p: Vec2::new(a, b), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }),
        );
        text(d, number, x + 12.0, y + 3.5, 6.5);
        text(d, title, x + 30.0, y + 5.0, 6.5);
        text(d, scale, x + 230.0, y - 10.0, 4.9);
        for (i, mark) in ["0'", "2'", "4'"].iter().enumerate() {
            text(d, mark, x + 310.0 + 24.0 * i as f64, y - 13.0, 4.5);
        }
    }

    #[test]
    fn a_title_bar_titles_its_view_with_the_scale_at_its_far_end() {
        let mut d = bordered();
        bar_view(&mut d, 100.0, 60.0, "1", "FLOOR PLAN", "SCALE: 1/4\" = 1'-0\"");
        bar_view(&mut d, 700.0, 60.0, "2", "INTERIOR WALL TYPES", "NO T TO SCALE");
        let v = view_titles(&d, &texts(&d));
        let plan = v.iter().find(|x| x.title == "FLOOR PLAN").unwrap_or_else(|| panic!("the floor plan's title: {v:?}"));
        assert_eq!((plan.number.as_deref(), plan.scale_text.as_deref()), (Some("1"), Some("1/4\" = 1'-0\"")));
        let r = plan.region.expect("its block");
        assert!(r[0] <= 100.0 && r[2] >= 460.0 && r[2] < 700.0, "{r:?}");
        let types = v.iter().find(|x| x.title == "INTERIOR WALL TYPES").expect("the detail's title");
        assert!(types.not_to_scale && types.region.is_some_and(|r| r[0] >= 690.0), "{types:?}");
        assert_eq!(v.len(), 2, "{v:?}");
    }

    #[test]
    fn a_note_beside_a_rule_is_no_title_bar() {
        // A scale note under a short rule (a dimension's tick, a table's rule), or under no rule:
        // no title.
        let mut d = bordered();
        plan(&mut d, 100.0, 100.0, 360.0, 240.0);
        line(&mut d, (90.0, 60.0), (120.0, 60.0));
        text(&mut d, "GENERAL NOTES APPLY", 125.0, 65.0, 6.5);
        text(&mut d, "SCALE: 1/4\" = 1'-0\"", 100.0, 50.0, 4.9);
        text(&mut d, "DOOR NOTES", 400.0, 30.0, 6.5);
        text(&mut d, "SCALE: 1/8\" = 1'-0\"", 560.0, 20.0, 4.9);
        assert!(view_titles(&d, &texts(&d)).is_empty());
    }

    #[test]
    fn census_counts_type_tags_and_untyped_circuits() {
        let d = sheet();
        let t = texts(&d);
        let v = view_titles(&d, &t);
        let r = v.iter().find(|x| x.number.as_deref() == Some("1")).and_then(|x| x.region).expect("region");
        let c = tag_census(&t, r);
        assert_eq!(c.by_type.get("A"), Some(&3));
        assert_eq!(c.by_type.get("OS"), Some(&2));
        assert_eq!(c.by_type.get("EF"), Some(&1));
        assert!(!c.by_type.contains_key("TYP"), "{:?}", c.by_type);
        assert_eq!(c.circuit_labels, 8);
        assert_eq!(c.by_panel.get("B"), Some(&4));
        assert_eq!(c.untyped_circuit_labels, 4, "the receptacles");
    }

    #[test]
    fn a_consultant_title_block_names_the_sheet_by_its_number_label() {
        let mut d = Drawing::default();
        for i in 0..30 {
            text(&mut d, "PAVING NOTE", 100.0, 100.0 + f64::from(i) * 10.0, 4.0);
        }
        text(&mut d, "SHEET NO.", 1800.0, 60.0, 4.0);
        text(&mut d, "C-3.1", 1810.0, 30.0, 12.0);
        let s = identify_sheet(&texts(&d)).expect("number label");
        assert_eq!((s.number.as_str(), s.discipline.as_str(), s.source.as_str()), ("C-3.1", "C", "number_label"));
    }

    /// A title block that centres its title lines under the label (they start left of it, each
    /// at its own place), the number under its own label: the title is read either way.
    #[test]
    fn a_centred_title_under_its_label_is_the_sheets_title() {
        for (label_x, first_x, second_x) in [(1800.0, 1789.0, 1806.0), (1800.0, 1800.0, 1800.0), (1700.0, 1691.0, 1704.0)] {
            let mut d = Drawing::default();
            text(&mut d, "SHEET TITLE:", label_x, 120.0, 4.0);
            text(&mut d, "LIFE SAFETY STANDARDS", first_x, 110.0, 4.0);
            text(&mut d, "(LOCAL)", second_x, 104.0, 4.0);
            text(&mut d, "SHEET NO.:", label_x, 60.0, 4.0);
            text(&mut d, "G9.02", label_x - 10.0, 30.0, 12.0);
            // A consultant's lines higher up the strip are no title.
            text(&mut d, "CONSULTING ENGINEERS", label_x - 30.0, 300.0, 3.0);
            let s = identify_sheet(&texts(&d)).expect("title block");
            assert_eq!((s.number.as_str(), s.title.as_str()), ("G9.02", "LIFE SAFETY STANDARDS (LOCAL)"), "label at {label_x}");
        }
    }

    #[test]
    fn mid_sheet_lettering_is_not_a_sheet_number() {
        let mut d = Drawing::default();
        for i in 0..30 {
            text(&mut d, "NOTE", f64::from(i) * 60.0, f64::from(i) * 40.0, 4.0);
        }
        text(&mut d, "RON22", 900.0, 700.0, 20.0); // big, but in the middle of the sheet
        assert!(identify_sheet(&texts(&d)).is_none());
        text(&mut d, "ABC12", 1700.0, 20.0, 20.0); // at the edge, but three letters and no label
        assert!(identify_sheet(&texts(&d)).is_none());
    }

    /// Q6281: lettering whose letters name no discipline (an equipment tag in a schedule at the
    /// sheet's edge) is no sheet number, however large; a designator's number there is.
    #[test]
    fn an_equipment_tag_at_the_edge_is_no_sheet_number() {
        let mut d = Drawing::default();
        for i in 0..30 {
            text(&mut d, "NOTE", f64::from(i) * 60.0, f64::from(i) * 40.0, 4.0);
        }
        for tag in ["EF-12", "WH-1", "UH-3", "RTU-2"] {
            text(&mut d, tag, 1700.0, 20.0, 20.0);
            assert!(identify_sheet(&texts(&d)).is_none(), "{tag}");
            assert!(!designator_prefix(tag), "{tag}");
        }
        text(&mut d, "E-12", 1750.0, 10.0, 16.0);
        assert_eq!(identify_sheet(&texts(&d)).map(|s| s.number), Some("E-12".to_string()));
        for n in ["E-12", "FP-1.1", "M2.01", "LV-3", "Q-7"] {
            assert!(designator_prefix(n), "{n}");
        }
    }

    /// Q6951: a view whose scale line lettering read off strokes gives in pieces (`1/4` and
    /// `1 O`: the "=", the inch and foot marks lost, the 0 read as O), or whose page prints it in
    /// pieces (`SCALE:`, `3/8"`, `=`, `1'-0"`), is found with its scale; pieces that read as no
    /// standard scale (two dimension strings, a ten, a word), or stand apart, are no scale line.
    #[test]
    fn a_scale_line_in_pieces_marks_its_view_title() {
        let mut d = bordered();
        bar_view(&mut d, 100.0, 60.0, "1", "ELECTRICAL LIGHTING PLAN", "1/4");
        text(&mut d, "1 O", 348.2, 49.9, 4.9);
        plan(&mut d, 700.0, 100.0, 400.0, 260.0);
        text(&mut d, "ENLARGED PLAN", 700.0, 75.0, 7.4);
        text(&mut d, "SCALE:", 700.0, 66.0, 4.6);
        text(&mut d, "3/8\"", 730.0, 66.0, 4.6);
        text(&mut d, "=", 750.0, 66.0, 4.6);
        text(&mut d, "1'-0\"", 760.0, 66.0, 4.6);
        // not scales: two dimension strings, a ten, a lone fraction with its piece far off, a word
        for (i, (a, b)) in [("8\"", "16'-8\""), ("1/4", "10"), ("1/4", "IOLA"), ("1/8", "")].iter().enumerate() {
            let y = 700.0 + 200.0 * i as f64;
            plan(&mut d, 1300.0, y + 30.0, 300.0, 150.0);
            text(&mut d, &format!("DETAIL PLAN {i}"), 1300.0, y + 9.0, 7.4);
            text(&mut d, a, 1300.0, y, 4.6);
            if !b.is_empty() {
                text(&mut d, b, 1320.0, y, 4.6);
            }
        }
        text(&mut d, "1 O", 1500.0, 1300.0, 4.6);
        let v = view_titles(&d, &texts(&d));
        let lighting = v.iter().find(|x| x.title == "ELECTRICAL LIGHTING PLAN").unwrap_or_else(|| panic!("the lighting plan: {v:?}"));
        assert_eq!((lighting.number.as_deref(), lighting.scale_text.as_deref()), (Some("1"), Some("1/4\" = 1'-0\"")));
        assert!(lighting.region.is_some_and(|r| r[0] <= 100.0 && r[2] >= 460.0), "{lighting:?}");
        let enlarged = v.iter().find(|x| x.title == "ENLARGED PLAN").unwrap_or_else(|| panic!("the enlarged plan: {v:?}"));
        assert_eq!(enlarged.scale_text.as_deref(), Some("3/8\" = 1'-0\""));
        assert_eq!(v.len(), 2, "{v:?}");
        for (pieces, reads) in [
            (vec!["1/4", "1 O"], Some("1/4\" = 1'-0\"")),
            (vec!["l/8\"", "=", "l'-O\""], Some("1/8\" = 1'-0\"")),
            (vec!["SCALE", "3/16\"", "1-0"], Some("3/16\" = 1'-0\"")),
            (vec!["1\"", "= 20'"], Some("1\" = 20'")),
            (vec!["1/4", "10"], None),
            (vec!["8\"", "16'-8\""], None),
            (vec!["1/4"], None),
            (vec!["SCALE:", "1/4"], None),
            (vec!["4", "1 O"], None),
            (vec!["SCALE", "N T S"], Some("NTS")),
            (vec!["SCALE:", "N.T.S."], Some("NTS")),
            (vec!["N T S", "1/4"], None),
        ] {
            assert_eq!(pieced_scale_text(&pieces).as_deref(), reads, "{pieces:?}");
        }
    }

    /// Q6951: a diagram's `SCALE` label the PDF import lent into a symbol (the word repeats under
    /// each diagram) with its `N T S` read apart marks the diagram's title, drawn to no scale; the
    /// same label in a symbol under no title is no view, nor a symbol's label of another block.
    #[test]
    fn a_scale_label_lent_into_a_symbol_marks_its_view_title() {
        let mut d = bordered();
        let lent = |d: &mut Drawing, block: &str, v: &str, x: f64, y: f64| {
            let attrib = cadaddy_doc::Attrib {
                tag: "TAG".into(),
                text: Text {
                    insert: Vec3::new(x, y, 0.0),
                    align_pt: None,
                    height: 5.0,
                    value: v.into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: HAlign::Left,
                    valign: VAlign::Baseline,
                },
                invisible: false,
                constant: false,
                prompt: String::new(),
                props: Default::default(),
                multiline: None,
                modes: Default::default(),
            };
            add(
                d,
                EntityKind::Insert(cadaddy_doc::Insert {
                    block: block.into(),
                    insert: Vec3::new(x, y, 0.0),
                    scale: Vec3::new(1.0, 1.0, 1.0),
                    rotation: 0.0,
                    attribs: vec![attrib],
                    cols: 1,
                    rows: 1,
                    col_spacing: 0.0,
                    row_spacing: 0.0,
                    clip: None,
                }),
            );
        };
        for (i, title) in ["LIGHTING CONTROL DIAGRAM", "WIRING DIAGRAM"].iter().enumerate() {
            let x = 100.0 + 500.0 * i as f64;
            plan(&mut d, x, 330.0, 300.0, 200.0);
            text(&mut d, title, x + 1.5, 314.0, 7.5);
            lent(&mut d, "PDF-SYM-4", "SCALE", x, 300.0);
            text(&mut d, "N T S", x + 31.5, 300.0, 5.0);
        }
        // the label lent under no title, and a drawing's own block's label under one
        lent(&mut d, "PDF-SYM-4", "SCALE", 1200.0, 900.0);
        text(&mut d, "MOTOR CONTROL", 1200.0, 614.0, 7.5);
        lent(&mut d, "STARTER", "SCALE", 1200.0, 600.0);
        let v = view_titles(&d, &texts(&d));
        assert_eq!(v.len(), 2, "{v:?}");
        for title in ["LIGHTING CONTROL DIAGRAM", "WIRING DIAGRAM"] {
            let view = v.iter().find(|x| x.title == title).unwrap_or_else(|| panic!("{title}: {v:?}"));
            assert!(view.not_to_scale && view.scale_text.is_none() && view.region.is_some(), "{view:?}");
        }
    }

    #[test]
    fn a_bare_scale_line_marks_a_view_title() {
        let mut d = Drawing::default();
        plan(&mut d, 100.0, 90.0, 400.0, 300.0);
        text(&mut d, "3", 93.0, 63.0, 7.4);
        text(&mut d, "OVERALL LEVEL 2 PLAN", 113.0, 71.0, 7.4);
        text(&mut d, "1/8\" = 1'-0\"", 113.0, 62.0, 4.6);
        let v = view_titles(&d, &texts(&d));
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v.first().map(|x| (x.number.as_deref(), x.scale_text.as_deref())), Some((Some("3"), Some("1/8\" = 1'-0\""))));
    }

    #[test]
    fn label_shapes() {
        for s in ["E-6", "A122", "FP-1.1", "M2.01", "L-1"] {
            assert!(is_sheet_number(s), "{s}");
        }
        for s in ["E", "6", "ELEV.", "A-", "ABCD-1"] {
            assert!(!is_sheet_number(s), "{s}");
        }
        for s in ["A-1", "B-14", "C-23,25", "A-1,f", "RP-3", "A-37,39,41"] {
            assert!(is_circuit_label(s), "{s}");
        }
        for s in ["A-", "A-1,F", "AB-", "-1", "A1-2x", "ABC-1", "S-01"] {
            assert!(!is_circuit_label(s), "{s}");
        }
        for s in ["A", "A1", "XA", "OS", "EF", "L4", "FCU"] {
            assert!(is_type_tag(s), "{s}");
        }
        for s in ["TYP", "EQ", "A123", "ABCD", "a", "GFCI"] {
            assert!(!is_type_tag(s), "{s}");
        }
        for s in ["SHEET NO.", "Sheet No:", "DWG NO", "SHEET NUMBER"] {
            assert!(is_number_label(s), "{s}");
        }
        for s in ["1/8\" = 1'-0\"", "1\" = 20'", "3/16\" = 1'-0\""] {
            assert!(is_bare_scale(s), "{s}");
        }
        for s in ["12'-0\"", "A = B", "1/8 INCH", "=1'-0\""] {
            assert!(!is_bare_scale(s), "{s}");
        }
    }

    #[test]
    fn reference_sheets_detected() {
        // Life safety and occupancy load plans mention floors but are reference docs.
        assert!(is_reference_sheet("LIFE SAFETY - FIRST FLOOR PLAN"));
        assert!(is_reference_sheet("OCCUPANCY LOAD PLAN - 1ST FLOOR"));
        assert!(is_reference_sheet("Life Safety Plan - Third Floor"));
        assert!(is_reference_sheet("Code Analysis - Second Floor"));
        assert!(is_reference_sheet("CODE COMPLIANCE OVERLAY"));
        // Regular floor plans are NOT reference sheets.
        assert!(!is_reference_sheet("OVERALL FIRST FLOOR PLAN"));
        assert!(!is_reference_sheet("ELECTRICAL - 1ST FLOOR"));
        assert!(!is_reference_sheet("MECHANICAL FIRST & SECOND FLOOR PLANS"));
        assert!(!is_reference_sheet("FOUNDATION & FIRST FLOOR PLAN"));
        assert!(!is_reference_sheet(""));
    }

    #[test]
    fn hostile_text_never_panics() {
        let mut d = Drawing::default();
        text(&mut d, "DRAWING TITLE:", f64::NAN, 1.0, 4.0);
        text(&mut d, "SCALE:", 1.0, 1.0, f64::INFINITY);
        text(&mut d, "SCALE", 0.0, 0.0, 1e-300);
        text(&mut d, "\u{0}\u{FFFF}-", 1e300, -1e300, 4.0);
        line(&mut d, (0.0, 0.0), (1e300, 1e-300));
        let f = read_sheet_facts(&d);
        let _ = tag_census(&texts(&d), [f64::NEG_INFINITY, f64::NAN, 0.0, 1.0]);
        assert!(f.views.len() <= 2);
    }

    /// Q6361: a plan's walls are pairs of parallel faces a wall's thickness apart with rooms on
    /// both sides; a legend table's rules are spaced evenly (none is a wall), its lettering is
    /// notes and headings.
    #[test]
    fn page_content_tells_walls_from_table_rules() {
        // A 36" x 24" sheet in sheet inches: rooms 4" wide, walls 0.06" thick.
        let mut plan = Drawing::default();
        line(&mut plan, (0.0, 0.0), (36.0, 24.0));
        for k in 0..6 {
            let x = 4.0 + 4.0 * f64::from(k);
            line(&mut plan, (x, 4.0), (x, 12.0));
            line(&mut plan, (x + 0.06, 4.0), (x + 0.06, 12.0));
        }
        text(&mut plan, "FIRST FLOOR PLAN", 4.0, 2.0, 0.2);
        let c = page_content(&plan, &texts(&plan), &[view("FIRST FLOOR PLAN", Some("1/8\" = 1'-0\""), 0.0)]);
        assert_eq!(c.wall_faces, 6, "{c:?}");
        assert!((c.wall_length - 6.0 * 8.0 / 36.0).abs() < 0.05, "{c:?}");
        assert_eq!(c.plan_views, 1);
        // A legend: 20 rows ruled every 0.3", a symbol column, headings and notes.
        let mut legend = Drawing::default();
        line(&mut legend, (0.0, 0.0), (36.0, 24.0));
        for k in 0..=20 {
            let y = 20.0 - 0.3 * f64::from(k);
            line(&mut legend, (1.0, y), (6.0, y));
        }
        for x in [1.0, 1.8, 6.0] {
            line(&mut legend, (x, 14.0), (x, 20.0));
        }
        text(&mut legend, "ELECTRICAL SYMBOL LEGEND", 1.0, 20.4, 0.2);
        text(&mut legend, "GENERAL NOTES", 8.0, 20.4, 0.2);
        for k in 0..8 {
            text(&mut legend, "1. COORDINATE THE DEVICE LOCATIONS WITH THE FURNITURE LAYOUT.", 8.0, 20.0 - 0.3 * f64::from(k), 0.1);
        }
        let c = page_content(&legend, &texts(&legend), &[]);
        assert_eq!(c.wall_faces, 0, "evenly spaced rules are no walls: {c:?}");
        assert_eq!((c.headings, c.sentences, c.plan_views), (2, 8, 0), "{c:?}");
        // Its headings and notes are lines of words; a plan's tags and marks are not.
        assert_eq!(c.word_lines, 9, "{c:?}");
        let mut tags = Drawing::default();
        for (k, t) in ["S3", "A-1,3", "12x8", "200 CFM", "SD-1", "EF-2 ABOVE", "12'-0\""].iter().enumerate() {
            text(&mut tags, t, 1.0, f64::from(u8::try_from(k).unwrap_or(0)), 0.1);
        }
        text(&mut tags, "SUPPLY AIR DIFFUSER", 1.0, 9.0, 0.1);
        let c = page_content(&tags, &texts(&tags), &[]);
        assert_eq!((c.texts, c.word_lines), (8, 1), "{c:?}");
        // A key plan's title is no plan view.
        assert_eq!(page_content(&legend, &texts(&legend), &[view("KEY PLAN", None, 0.0)]).plan_views, 0);
    }
}
